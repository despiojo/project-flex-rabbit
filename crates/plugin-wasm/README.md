# flex-plugin-wasm

Sandbox WebAssembly opt-in para plugins (AG-31). `WasmPlugin` adapta un
módulo Wasm al trait nativo `Plugin` de
[`flex-plugin-api`](../plugin-api/README.md). El `PluginHost` existente
mantiene el ciclo de vida, las capacidades, la frontera de comandos y el
aislamiento de fallos. Este crate añade límites de CPU y memoria, y elimina la
E/S implícita. La decisión está en
[ADR 0007](../../docs/adr/0007-plugins-wasm.md).

La aplicación gráfica y `flex-mcp` headless lo integran de forma opt-in con
`--plugin-wasm PATH` (véase *Aplicación* más abajo y
[`crates/agent/README.md`](../agent/README.md#plugins-wasm-opt-in-ag-31));
`flex-tools` no lo usa. Sin esas opciones, el comportamiento del motor no
cambia.

```rust
use flex_plugin_api::{Capabilities, Capability, PluginHost};
use flex_plugin_wasm::{SandboxLimits, WasmPlugin};

let allowed = Capabilities::of(&[Capability::ReadWorld]);
let plugin = WasmPlugin::load(&wasm_bytes, SandboxLimits::default(), allowed)?;
let stats = plugin.stats(); // fuel y memoria por llamada
let mut host = PluginHost::new();
host.register(Box::new(plugin))?;
host.start(&sim)?;
host.step(&mut sim)?;
```

## Aplicación (2026-11-30)

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --start-paused --plugin-wasm schemas\examples\plugins\wasm-rain.wasm --plugin-wasm schemas\examples\plugins\wasm-spin.wasm --plugin-wasm-allow spawn_bodies --agent-pipe flex-wasm
```

- `wasm-rain` (solo `spawn_bodies`) deja caer una caja cada 30 ticks durante
  600 ticks. `wasm-spin` no pide capacidades y entra en un bucle infinito
  desde el tick 120.
- Sin `--plugin-wasm-allow spawn_bodies`, `wasm-rain` no carga y la aplicación
  termina con `capability_not_allowed`. Un archivo que no es Wasm termina con
  `invalid_module`.
- Medido en live (Vulkan, binario debug, `--start-paused`, 10 × `sim_step(60)`
  grabados): `wasm-spin` se agota en el tick 120 con un único evento
  `plugin_failed` (`wasm_trap: out_of_fuel`). `wasm-rain` sigue creando cajas
  hasta el tick 570 y la física no registra ningún `fault`. Hay APNG en
  `docs\album\2026-11-30-ag-31-wasm-fuel-isolation.png`.
- La misma secuencia se comprueba sin GPU con
  `wasm_plugins_run_in_the_app_host_and_fault_in_isolation`: un único fallo en
  el tick 120 y 6 cajas en 180 pasos.
- `--start-paused` evita que se ejecuten pasos automáticos, y con ellos hooks,
  antes de que el agente tome el control. Sin esa opción, los ticks del plugin
  avanzan con los pasos automáticos y ni `sim_reset` ni las cargas de escena
  los reinician.
- `flex-mcp` headless acepta las mismas opciones (salvo `--start-paused`,
  porque no da pasos automáticos) con el mismo cargador, `flex_agent::wasm`.

## Carga

`WasmPlugin::load` no registra nada si falla y devuelve un `LoadError` con
código estable:

| Comprobación | Código |
|---|---|
| Límites incoherentes (fuel 0, recursión 0, pila < 1000 bytes) | `invalid_limits` |
| Binario mayor que `max_module_bytes` | `module_too_large` |
| Validación Wasm, función `start`, límites estructurales estrictos de `wasmi` | `invalid_module` |
| Importación fuera de la lista `flex` (WASI, `env`, memorias, nombres desconocidos) | `forbidden_import` |
| Tipo o firma de importación incorrectos; memoria o tabla inicial por encima del límite | `instantiation_failed` |
| Falta `memory`, `flex_api_version`, `flex_name`, `flex_capabilities` o `flex_on_step`, o tienen otra firma | `missing_export` |
| Una exportación del manifiesto atrapa (por ejemplo, `out_of_fuel`) | `plugin_trapped` |
| Nombre fuera de memoria, > 1024 bytes o no UTF-8; bits de capacidad desconocidos | `invalid_manifest` |
| El invitado solicita una capacidad no autorizada por el anfitrión | `capability_not_allowed` |

Después, `PluginHost::register` valida el nombre y la versión como con
cualquier plugin nativo (`invalid_name`, `unsupported_api_version`, …).
El tercer argumento de `load` es la lista de capacidades que autoriza el
anfitrión: `Capabilities::NONE` no permite ninguna. La carga rechaza el
manifiesto completo si solicita alguna capacidad no autorizada; el invitado
no puede ampliarlas después. Autorizar comandos de escritura permite cambiar
la simulación mediante la frontera de comandos, por lo que debe ser una
decisión explícita del integrador.

## ABI del invitado, versión 1

Definida en [`src/abi.rs`](src/abi.rs). Todas las importaciones están en el
módulo `flex`; no hay reloj, aleatoriedad, archivos, red ni registro.

| Exportación | Firma | |
|---|---|---|
| `memory` | memoria | Obligatoria. |
| `flex_api_version` | `() -> i32` | Obligatoria; debe ser `1`. |
| `flex_name` | `() -> i64` | Obligatoria; `ptr \| len << 32` del nombre UTF-8. |
| `flex_capabilities` | `() -> i32` | Obligatoria; máscara de capacidades. |
| `flex_init` | `() -> i32` | Opcional; distinto de 0 = fallo. |
| `flex_on_step` | `(tick: i64) -> i32` | Obligatoria; distinto de 0 = fallo. |
| `flex_shutdown` | `() -> ()` | Opcional. |

Bits de capacidad: `read_world` 1, `read_bodies` 2, `read_contacts` 4,
`read_diagnostics` 8, `command_world` 16, `command_bodies` 32,
`spawn_bodies` 64.

| Importación | Firma | Capacidad |
|---|---|---|
| `gravity` | `(out) -> i32`, escribe 3 × f32 | `read_world` |
| `timestep` | `(out) -> i32`, escribe f64 en segundos | `read_world` |
| `is_paused` | `() -> i32` (1/0) | `read_world` |
| `box_count` | `() -> i32` | `read_bodies` |
| `box_state` | `(index, out) -> i32`, escribe 13 × f32: posición, rotación XYZW, velocidad lineal y angular | `read_bodies` |
| `contact_count` | `() -> i32` | `read_contacts` |
| `set_gravity` | `(x, y, z: f32) -> i32` | `command_world` |
| `add_box` | `(cx, cy, cz, hx, hy, hz, masa, vx, vy, vz: f32) -> i32`; resto de `BoxSpec::default()` | `spawn_bodies` |
| `set_box_locks` | `(index, máscara) -> i32`; bits 0-2 traslación XYZ, 3-5 rotación XYZ | `command_bodies` |
| `set_box_properties` | `(index, fricción, restitución, amort. lineal, amort. angular: f32, ccd: 0/1) -> i32` | `command_bodies` |

Las funciones del host nunca atrapan por errores del invitado. Devuelven un
estado: `0` correcto, `-1` capacidad denegada, `-2` presupuesto de 64
comandos agotado, `-3` caja desconocida, `-4` puntero o argumento inválido
y `-5` fuera de fase. Se puede leer en `flex_init` y `flex_on_step`, pero solo
se pueden enviar comandos en `flex_on_step`.

Las lecturas salen de una copia tomada antes de cada hook a través del
`WorldView` nativo, que comprueba las capacidades. Los comandos se encolan en
el sandbox y, si el paso termina con `0`, pasan por `StepContext::submit`,
que vuelve a comprobarlos. Después los aplica el host, y la física los valida
con su API pública. El `0` de una importación de escritura confirma solo
que el comando se encoló: un rechazo posterior de la física, como una caja
desconocida, aparece en `StepReport::outcomes`. Un paso que atrapa o devuelve
un estado distinto de 0 descarta sus comandos y deja el plugin `Faulted` con
`plugin_failed: wasm_trap: <código>` o `guest_status: <n>`. Un `trap` en
`flex_shutdown` se informa como `Panicked { hook: Shutdown }` sin imprimir
nada en stderr.

## Límites

`SandboxLimits` es por plugin; cada llamada al invitado recibe fuel nuevo.

| Límite | Predeterminado | Mecanismo |
|---|---|---|
| `max_module_bytes` | 1 MiB | Antes de compilar. |
| `max_memory_bytes` | 16 MiB | `StoreLimits` de `wasmi`, incluida la memoria inicial; `memory.grow` devuelve -1. |
| `max_table_elements` | 10 000 | `StoreLimits`, incluida la tabla inicial; `table.grow` devuelve -1. |
| `fuel_per_call` | 1 000 000 | Fuel del intérprete; al agotarse atrapa `out_of_fuel`. |
| `max_recursion_depth` | 256 | Atrapa `stack_overflow`. |
| `max_stack_bytes` | 1 MiB | Pila de valores del intérprete. |

También son fijos: una instancia, una memoria y una tabla por plugin;
`EnforcedLimits::strict()` de `wasmi`, que limita funciones, globales,
segmentos y parámetros; validación completa; compilación ansiosa
(`CompilationMode::Eager`); sin función `start`.

## Qué garantiza y qué no

- **CPU:** el límite es de fuel, no de tiempo. `wasmi` cobra 1 unidad por
  instrucción aproximadamente, y 1 por cada 64 bytes en `memory.fill`,
  `memory.copy`, `memory.grow`, tablas y paso de parámetros. El tiempo real de
  un paso depende de la máquina. Las funciones del host y la copia del mundo
  no consumen fuel: la copia recorre todas las cajas si se declara
  `read_bodies` y todos los contactos si se declara `read_contacts`, aunque
  el invitado no los lea.
- **Memoria:** se limita la memoria lineal y las tablas del invitado. No se
  contabilizan las estructuras internas de `wasmi` (código traducido y pila),
  la copia del mundo ni la cola de comandos (máximo 64). La compilación
  ansiosa traduce todo el módulo, hasta 1 MiB, en la carga.
- **E/S:** el invitado solo ve las 10 funciones de la ABI. No hay WASI ni
  importaciones arbitrarias. Las únicas salidas son los comandos validados
  cuyas capacidades haya autorizado expresamente el anfitrión.
- **Aislamiento:** cada plugin tiene su propio `Engine`, `Store` e instancia.
  En el perfil probado, un `trap` o un estado de error deja `Faulted` solo a
  ese plugin. Para informar un `trap` de `shutdown` se usa `resume_unwind`:
  el aislamiento de ese hook requiere `panic=unwind`; con `panic=abort` el
  proceso puede terminar. El host y `wasmi` corren en el mismo proceso: un
  fallo del intérprete o una asignación imposible del host no está aislado
  por proceso, y no hay límite de tiempo real.
- **Determinismo:** el mismo módulo con el mismo mundo produjo los mismos
  comandos, estados y fuel en la prueba. No se activa la feature
  `deterministic` de `wasmi` (perfil determinista de Wasm 3.0): el
  determinismo de NaN en coma flotante entre plataformas no está garantizado.
- **Sin exponer:** `read_diagnostics` se acepta en la máscara, pero la ABI
  no tiene función de diagnósticos. Tampoco hay lectura de propiedades,
  bloqueos ni suelo.

## Validación

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test -j 1 --locked --manifest-path crates\plugin-wasm\Cargo.toml -- --nocapture
cargo +1.99.1-x86_64-pc-windows-msvc clippy -j 1 --locked --manifest-path crates\plugin-wasm\Cargo.toml --all-targets -- -D warnings
```

[`tests/sandbox.rs`](tests/sandbox.rs) ejecuta módulos WAT adversariales
siempre a través de `PluginHost`. Cubre bucles infinitos en el paso y en el
manifiesto; recursión sin fin; `memory.grow`, `table.grow` y memoria o tabla
iniciales por encima del límite; `memory.fill` cobrado por bytes;
importaciones WASI, `env`, memorias y firmas incorrectas; módulos inválidos,
demasiado grandes o con `start`; autorización de capacidades por el anfitrión;
presupuesto de comandos; punteros fuera de rango; gravedad NaN rechazada por la física;
comandos descartados tras un `trap` o un error; aislamiento de memoria entre
instancias; fallos de `init` y `shutdown`; y repetibilidad.

## Resultados medidos — 2026-11-30

Ejecución headless en Windows 11 Pro 10.0.26300, AMD Ryzen 9 5950X,
`rustc 1.99.1 (58cf8f9c3 2026-10-13)`, perfil de pruebas sin optimizar y
features del manifiesto. Revisión base `c5b4349f3f65686aa482587fb6fe235de00de3c7`
más los cambios AG-31 de esta revisión. Fork Rapier `3406750a38286a0d3c7d0f4be2f9d53153e81d90`,
con los tres archivos del parche modificados y hash de objeto del diff
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. La simulación usa
`Scenario::default()` (semilla 0, una caja, gravedad −9,81 m/s² y paso
1/60 s). El comando de pruebas fue el de la sección anterior con
`--test-threads=1` añadido tras `--nocapture`.

| Ensayo | Resultado observado |
|---|---|
| Conjunto del sandbox | 1 prueba unitaria y 27 adversariales superadas; 0 fallos o ignoradas. |
| Bucle infinito | Agotó 1 000 000 de fuel. La primera llamada a `host.step` tardó 139,8914 ms en una muestra; incluye otro plugin y un paso de física. |
| `memory.fill` de 16 MiB | Consumió 262 150 unidades de fuel; con presupuesto de 100 000 atrapó. |
| Memoria lineal | Se aceptaron 256 páginas (16 MiB) iniciales y se rechazaron 257; con límite de 2 páginas, crecer de 1 a 2 tuvo éxito y el siguiente crecimiento devolvió −1. |
| Tabla | Con límite de 8 elementos, creció de 4 a 8; otro crecimiento devolvió −1 y una tabla inicial de 9 fue rechazada. |
| Recursión y pila | El límite de 16 llamadas atrapó una recursión finita de profundidad 64 que terminó con el valor predeterminado; una pila de 1000 bytes atrapó profundidad 200, que terminó con 1 MiB y el mismo límite de 512 llamadas. |
| Fuel por hook | Se renovó en diez pasos; bucles infinitos en `init`, `on_step`, un export del manifiesto y `shutdown` agotaron su presupuesto. |

También se ejecutaron las 8 pruebas de `crates/plugin-api` y Clippy del
sandbox con `--all-targets -- -D warnings`, sin fallos. La ejecución de la
API reutilizó `crates\plugin-wasm\target` mediante `CARGO_TARGET_DIR`.

La muestra de tiempo no es un límite de latencia ni un benchmark. No se
midieron el tiempo de carga, el coste de las funciones del host o de copiar el
mundo, el consumo total del proceso, el perfil optimizado ni la ejecución en
otras máquinas. El fuel y los límites por plugin no acotan el tiempo total de
un paso con varios plugins.
