# flex-agent

Servidor MCP por stdio (`flex-mcp`) que expone la simulación headless de
`flex-physics` a agentes. No necesita GPU ni ventana. Contexto y etapas en
[`docs/agentic.md`](../../docs/agentic.md) y
[ADR 0005](../../docs/adr/0005-interfaz-agentic.md).

## Ejecución

Requiere el fork parcheado en `third_party\rapier` (ver `README.md`).

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\agent\Cargo.toml --bin flex-mcp
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml
```

`.mcp.json` en la raíz registra el servidor como `flex-motor`. stdout solo
contiene mensajes JSON-RPC, uno por línea; los diagnósticos van a stderr.

## Barrido headless de parámetros (opt-in)

`flex_agent::sweep::evaluate(&scene, &grid, steps)` evalúa el producto
cartesiano de `Grid` sobre una escena `flex_scene::Scene` existente. No
modifica la escena ni el mundo del servidor, plugins o grabaciones; no
añade herramientas MCP. Cada candidato reconstruye su propia simulación
con articulación, bloqueos y habilidades iniciales conservados.

Los ejes son gravedad vectorial, damping común lineal/angular, restitución
de todos los cuerpos dinámicos y substeps. No cambia los materiales del
suelo, plataformas o mallas estáticas. Cada paso externo dura 1/60 s;
substeps divide ese intervalo, no alarga la duración del ensayo. El ejemplo
usa la escena incorporada `default` y escribe el informe JSON completo:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\agent\Cargo.toml --example parameter_sweep -j 2
```

Límites validados antes de construir o avanzar física: cuatro ejes no
vacíos, hasta 64 combinaciones, 1–3.600 pasos externos, 1–16 substeps,
256 cuerpos por candidato y 1.000.000 body-substeps en total. El recuento
incluye cuerpos dinámicos, plataformas, mallas estáticas y suelo. Una
escena sin cuerpos dinámicos se rechaza porque no tiene COM definido.
Gravedad debe ser finita, damping finito y no negativo, restitución en
0..=1. Los duplicados se conservan.

El informe versión 1 incluye `candidates` en orden de enumeración
(gravedad, damping, restitución, substeps, con substeps como eje interno),
`ranking` con sus índices de mejor a peor y `rank` de base 1 por candidato.
Los candidatos completos, finitos y sin fallo preceden a los fallidos;
se ordenan por menor penetración máxima, menor norma del desplazamiento
final del COM y finalmente índice. Los fallidos se ordenan por índice.
`wall_clock_microseconds` nunca participa en el ranking: mide construcción,
configuración, avance y observaciones, sin serialización ni ordenación, y
varía entre ejecuciones. Determinismo se refiere a parámetros, métricas y
ranking en el mismo entorno, no a tiempos ni a igualdad entre plataformas.

La penetración máxima combina la AABB inferior respecto al plano superior
del suelo y distancias negativas de contactos Rapier, observando el estado
inicial y cada substep. La medida de suelo es una referencia de plano, no
una prueba de solape horizontal con su caja finita. Los contactos pueden
reflejar el reciclado de manifolds del solver. También se informa deriva Z
máxima y velocidad lineal máxima. El desplazamiento vectorial y su norma
usan COM ponderado por las masas **iniciales**; esa ponderación se mantiene
si el controlador cambia masa durante el ensayo.

`status: "ok"` significa ejecución completa, métricas finitas y ausencia
de fallo físico, no reposo ni garantía universal de estabilidad.
`within_stability_limits` comprueba separadamente penetración ≤ 5 mm,
deriva Z ≤ 1 mm y velocidad ≤ 50 m/s. En fallo es `null`; `fault` explica
el error y `metrics` conserva la última observación finita, o `null` si
ninguna fue válida. Los contadores de pasos/substeps y tiempo simulado
permiten distinguir un ensayo parcial de uno completo.

Validación enfocada:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml -j 2
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --manifest-path crates\agent\Cargo.toml --all-targets -j 2 -- -D warnings
```

### Mediciones del barrido (2026-12-12)

Toolchain `1.99.1-x86_64-pc-windows-msvc`, perfil `dev` sin optimizar,
Rapier `v0.36.1` con el parche local verificado; revisión base
`6e93f4baab70d7b35ea669e5fd8303d9fe7d6717` más la implementación de este
apartado. Comando: el ejemplo anterior, ejecutado dos veces, con memoria
física libre ≥ 3 GiB antes de cada ejecución. Ambas ejecuciones dieron
campos idénticos excepto `wall_clock_microseconds`.

Cuadrícula: gravedad `[0,-9.81,0]` y `[0,-4,0]`, damping `[0,0.5]`,
restitución `[0,0.5]`, substeps `[1,2]`; 600 pasos externos (10 s), 16
candidatos, 2 cuerpos contabilizados por candidato y 28.800 body-substeps.
Los 16 completaron sin fallo; 12 cumplieron los tres límites medidos.
Ranking: `[7,3,5,1,2,0,13,15,9,11,12,14,8,10,4,6]`.
Los tiempos siguientes corresponden solo a la primera ejecución; no son
un benchmark ni una garantía de rendimiento.

| Índice | Rank | Penetración máx. (mm) | Desplazamiento COM (m) | Tiempo (µs) | Dentro de límites |
|---|---|---|---|---|---|
| 0 | 6 | 0.042886 | 1.500086981 | 51245 | Sí |
| 1 | 4 | 0.042558 | 1.500123345 | 101099 | Sí |
| 2 | 5 | 0.042856 | 1.500743534 | 49623 | Sí |
| 3 | 2 | 0.042498 | 1.500769579 | 98005 | Sí |
| 4 | 15 | 24.633169 | 1.500047018 | 43002 | No |
| 5 | 3 | 0.042558 | 1.500077604 | 83279 | Sí |
| 6 | 16 | 24.633169 | 1.500410942 | 47750 | No |
| 7 | 1 | 0.042409 | 1.500352814 | 103098 | Sí |
| 8 | 13 | 5.836248 | 1.500019514 | 41175 | No |
| 9 | 9 | 4.029781 | 1.500018842 | 79202 | Sí |
| 10 | 14 | 5.836248 | 1.500301455 | 52652 | No |
| 11 | 10 | 4.029781 | 1.500112907 | 100898 | Sí |
| 12 | 11 | 4.954606 | 1.500019237 | 40543 | Sí |
| 13 | 7 | 2.503663 | 1.500018532 | 75403 | Sí |
| 14 | 12 | 4.954606 | 1.500075083 | 50259 | Sí |
| 15 | 8 | 2.503663 | 1.500179993 | 100651 | Sí |

Ganador por el ranking declarado: índice 7, gravedad `[0,-9.81,0]`,
damping 0.5, restitución 0.5 y 2 substeps. Desplazamiento COM
`[-0.030529549,-1.500042170,0]` m, deriva Z máxima 0 m y velocidad
máxima 4.893523 m/s. No demuestra que sea la mejor configuración fuera
de esta cuadrícula, escena y duración.

Validación: 82 pruebas del crate aprobadas (7 nuevas del barrido) y
`clippy --all-targets -- -D warnings` sin advertencias. Las pruebas cubren
orden y desempates independientes del tiempo, duración común, límites,
COM ponderado, métricas no finitas, penetración inicial y preservación de
la escena/base y de la evolución de un mundo preexistente.

## Plugins nativos opt-in

Por defecto no se registra ningún plugin. Para probar uno enlazado al
binario, `flex-mcp --plugin-demo-gravity` aplica gravedad `[0, -4, 0]` antes
de cada paso. Este argumento es exclusivo del modo headless y no se combina
con `--agent-pipe`. El servidor normal y `.mcp.json` no lo activan.

Un integrador Rust puede registrar implementaciones de `Plugin` de confianza
con `Server::with_plugins`. Se inicializan sobre el escenario predeterminado,
reciben un hook antes de cada paso de `sim_step` y se detienen en orden inverso
con `shutdown_plugins` o al destruir el servidor. `sim_create`, `sim_reset` y
`sim_load_scene` sustituyen el mundo, pero no reinician los plugins ni su
contador de ticks: no deben conservar ids de cuerpos entre esos comandos.
Cada comando se valida por la física y las adiciones respetan el máximo
headless de 1.000 cajas.

`sim_step` añade `plugin_events` con fallos de hooks y comandos rechazados
(hasta 128; `plugin_events_omitted` cuenta el resto). Los plugins fallidos no
reciben más hooks. Los fallos de inicialización impiden crear el servidor;
los de cierre explícito se devuelven al integrador y el binario los informa
en stderr. `sim_record` y `sim_replay` devuelven `plugins_incompatible` con
el host de plugins habilitado: no registran estado interno ni comandos y no
serían reproducibles. `sim_evaluate` sigue ejecutándose aisladamente, sin
plugins. No hay carga dinámica de bibliotecas: el código nativo no está
aislado y puede realizar E/S o bloquear el proceso.

La aplicación gráfica también admite `--plugin-demo-gravity`, incluida su
combinación con `--agent-pipe`. El proxy `flex-mcp` usa solo `--agent-pipe`:
el host pertenece al proceso gráfico. Los hooks preceden cada paso automático,
manual o live. Con plugins, `sim_step` live incluye los mismos campos de
eventos, con el límite de 64 cajas; los rechazos también se notifican en el
inspector y stderr. Durante `frame_record`, los eventos se agregan entre los
fragmentos de cada llamada. Reset y cambios de escena conservan estado y ticks
del plugin; las grabaciones de parámetros del inspector no capturan ese estado.

`--plugin-demo-balance-damper`, solo en la aplicación gráfica y combinable con
`--agent-pipe`, activa el controlador AG-32 de
`crates\plugin-api\examples\balance_damper.rs` (el mismo código que su
evaluación headless) sobre la primera caja del escenario, con banda muerta
0,02 rad y amortiguamiento activo 80. Está pensado para
`schemas\examples\balance-damper.scene.json`: caja amortiguada a la izquierda y
control sin plugin a la derecha. Como el plugin sobrevive al reset, lee del
mundo si el amortiguamiento ya está activo en lugar de guardarlo.

## Plugins WASM opt-in (AG-31)

`flex-mcp` headless carga módulos del sandbox `crates\plugin-wasm` con las
mismas opciones que la aplicación gráfica y el mismo cargador
(`flex_agent::wasm`):

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\agent\Cargo.toml --bin flex-mcp -- --plugin-wasm schemas\examples\plugins\wasm-rain.wasm --plugin-wasm schemas\examples\plugins\wasm-spin.wasm --plugin-wasm-allow spawn_bodies
```

- `--plugin-wasm PATH` es repetible (como máximo 8 módulos) y el tamaño se
  comprueba antes de leer el archivo. `--plugin-wasm-allow` recibe códigos de
  capacidad separados por comas (`read_world`, `spawn_bodies`…); por defecto
  la lista está vacía y un módulo que declare una capacidad no permitida
  impide arrancar con `capability_not_allowed`. `--plugin-wasm-fuel N` cambia
  el fuel por llamada. Ambas exigen `--plugin-wasm` y no se pueden repetir.
- Se combinan con un `--plugin-demo-*` en el mismo `PluginHost`, pero no con
  `--agent-pipe`: en modo live los plugins los carga la aplicación gráfica.
- Solo quien arranca el proceso concede capacidades. Ninguna herramienta MCP
  carga módulos ni amplía la lista, y `.mcp.json` no activa ninguno.
- Los errores de carga van a stderr y el proceso termina antes de escribir
  nada en stdout. Cada módulo cargado se anuncia en stderr con su nombre,
  capacidades y fuel.
- El resto del contrato es el de los plugins nativos: `plugin_events` en
  `sim_step`, `plugins_incompatible` en `sim_record` y `sim_replay`, y ticks
  que no reinician `sim_reset` ni las cargas de escena.

Validación del 2026-11-30 (toolchain 1.99.1, `--locked -j 1`): 70 pruebas de
`crates\agent` y 66 de la raíz. `wasm_plugins_run_headless_and_fault_in_isolation`
reproduce sin GPU la captura live de la aplicación: `wasm-spin` falla una sola
vez en el tick 120 (`plugin_failed`, `wasm_trap: out_of_fuel`) y `wasm-rain`
añade 6 cajas en 180 pasos sin `fault`.
`binary_loads_wasm_only_with_the_granted_capabilities` ejecuta el binario:
con `spawn_bodies` y fuel 100.000, 31 pasos añaden 2 cajas; sin la lista
permitida termina con error y stdout vacío.

## Reproducción de trazas (`--trace`)

La aplicación gráfica acepta `--trace PATH` (opt-in, incompatible con
`--renderer-probe`) para ver experimentos aislados que usan su propio Rapier
(`crates\deformables`, `crates\fluids`, `crates\ragdoll`). La traza es JSON
`flex-trace` versión 1: `frames[n]` contiene cajas
(`center`, `rotation` opcional, `half_extents`, `color` en 0..=1) y grupos de
segmentos (`color`, `segments` como `[ax, ay, az, bx, by, bz]`). El fotograma
`n` se dibuja tras `n` pasos de la física live y el último se mantiene; se
añade a la ventana y a las capturas, pero no lee ni modifica la física.
Límites: 64 MiB, 20.000 fotogramas, 256 cajas y 20.000 segmentos por
fotograma. `schemas\examples\trace-replay.scene.json` deja el mundo vacío. Es
una reproducción de datos headless, no una simulación live.

## Herramientas MCP dinámicas

Un plugin enlazado puede aportar herramientas propias mediante `mcp_tools` y
`call_mcp_tool`; el host las publica como `plugin.<plugin>.<herramienta>`.
Las herramientas incorporadas y el modo sin plugins no cambian. Solo `flex-mcp` headless las publica; la aplicación gráfica no. Tras un
cambio de catálogo, `flex-mcp` envía una notificación JSON-RPC sin `id`:

```json
{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}
```

Se envía después de la respuesta que causó el cambio y solo tras recibir
`notifications/initialized`. Varios cambios en una llamada se agrupan en
una notificación; el cliente vuelve a consultar `tools/list`. Una caída del
plugin y `shutdown_plugins` retiran sus herramientas. Los integradores que
usan `Server` directamente deben consumir `take_notification()` después de
cada mensaje o llamada; como máximo hay una notificación pendiente.

Demostración headless, independiente de la de gravedad:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\agent\Cargo.toml --bin flex-mcp -- --plugin-demo-tools
```

Tras `initialize` y `notifications/initialized`, llamar a
`plugin.examples.tools.toggle-read` con `{"enabled":true}` registra
`plugin.examples.tools.read-gravity` y genera la notificación; con `false`
la retira. `plugin.examples.tools.set-gravity` recibe
`{"gravity":[0,-4,0]}` y aplica un comando validado sin avanzar el reloj.
`read-gravity` usa la capacidad de lectura declarada.

Validación del 2026-11-30 (toolchain 1.99.1, `--locked -j 1`): `crates\plugin-api`
18 pruebas ok y `crates\agent` 65 ok, tanto con `--test-threads=1` como en
paralelo. No se ha probado en la aplicación live.

Las capacidades y límites, incluida la obligación del plugin de validar los
argumentos contra su esquema, se describen en
[`crates/plugin-api/README.md`](../plugin-api/README.md#herramientas-mcp-de-plugins-ag-34).
Los fallos del callback descartan sus comandos; si la física rechaza un
comando después de aplicar otros, el resultado es un error con
`data.command` y `data.applied_commands`, sin revertir los anteriores.
Los errores propios incluyen `capability_denied`, `command_budget_exceeded`,
`invalid_tool_output`, `invalid_tool_definition`, `plugin_failed` y
`plugin_panicked`; un nombre retirado devuelve el error JSON-RPC habitual
de herramienta desconocida.
Los límites no convierten los plugins nativos en un sandbox.

## Protocolo

Implementa `initialize` (revisiones 2025-06-18, 2025-03-26 y 2024-11-05),
`ping`, `tools/list`, `tools/call`, `resources/list`, `resources/read`,
`resources/templates/list`, `prompts/list` y `prompts/get`. No admite lotes ni
suscripciones. Solo el modo headless con plugins anuncia
`tools.listChanged: true` y emite cambios de catálogo; el servidor
predeterminado y live anuncian `false`. Recursos y prompts anuncian
`listChanged: false`; recursos también `subscribe: false`.

| Herramienta | Efecto |
|-------------|--------|
| `sim_create` | Sustituye la simulación por un escenario nuevo. |
| `sim_load_scene` | Valida una escena `flex-scene` v1 (`scene`) o un ejemplo incorporado (`example`) y sustituye la simulación por su `Scenario` y sus uniones, también en live. |
| `sim_reset` | Reconstruye el escenario (o la escena cargada, con sus uniones) y elimina cajas añadidas y fallos. |
| `sim_step` | Avanza N pasos fijos (máx. 36.000) y devuelve penetración máxima, \|Z\| máximo, velocidad máxima y diagnósticos. |
| `sim_control` | Fija la entrada horizontal, salto, aplastarse (`squeeze`), peso (`heavy`) y licuado (`melt`) del jugador, sin avanzar física (headless y live). |
| `sim_set_abilities` | Sustituye las habilidades concedidas al jugador (`squeeze`, `stick`, `heavy`, `melt`), sin avanzar física (headless y live). |
| `sim_state` | Diagnósticos, suelo, plataformas, controlador y estado de cada caja. |
| `sim_add_box` | Añade una caja dinámica restringida al plano XY (máx. 1.000 cajas). |
| `sim_configure` | Cambia gravedad, paso fijo o iteraciones; valida todo antes de aplicar. |
| `sim_set_box_properties` | Cambia material, amortiguación o CCD de una caja. |
| `sim_contacts` | Contactos reales de Rapier del último paso (máx. 4.096). |
| `sim_record` | Inicia o finaliza una grabación de comandos; empezar reconstruye el escenario base vigente. |
| `sim_replay` | Reproduce una grabación compatible y devuelve estado final y hash FNV-1a de 64 bits. |
| `sim_evaluate` | Evalúa candidatos en simulaciones aisladas y los clasifica por un objetivo explícito (solo headless). |

`sim_create` admite `static_contact_frequency_hz` opcional y
`soft_ccd_prediction` por caja; `sim_add_box` también admite este último.
Son ajustes iniciales opt-in, independientes del CCD de barrido, y se
conservan en grabación y replay.

`sim_state` informa pasos y segundos simulados en `diagnostics`. Las
grabaciones incluyen la versión de `flex-physics`, limitan la secuencia a
10.000 comandos y 8 MiB, y se invalidan si falla un comando de mutación.
El replay valida en una simulación aislada y solo sustituye el estado actual
si termina por completo; el hash es una comparación local, no una promesa de
determinismo entre plataformas o versiones.

Los fallos de herramienta devuelven `isError: true` y
`structuredContent.error.code`: `invalid_arguments`, `invalid_configuration`,
`unknown_box`, `limit_exceeded`, `recording_invalidated`, `invalid_state`,
`invalid_scene` o `unknown_example` (`sim_evaluate` añade
`unsupported_objective`). `sim_control`, `sim_set_abilities` y los scripts
de evaluación sin controlador devuelven `no_controller`.
Si `sim_step` falla, el error incluye en `data` las métricas hasta el paso
fallido. Los errores de protocolo usan códigos JSON-RPC (-32700, -32600,
-32601, -32602).

Unidades: metros, segundos y radianes; cuaterniones `[x, y, z, w]`; la cara
superior del suelo está en Y=0. Los ids de caja son índices en orden de
creación. Las herramientas incorporadas headless no hacen E/S de ficheros ni
red, pero los plugins nativos de confianza pueden hacerlo.

## Plataformas y control del jugador (TASK-031)

`sim_create` admite `platforms` (predeterminado `[]`) y `controller`
(predeterminado `null`, opt-in). Ejemplo:

```json
{
  "boxes": [{ "center": [0, 0.5, 0], "friction": 0 }],
  "floor_friction": 0,
  "platforms": [{ "center": [8, 1, 0] }],
  "controller": { "body": 0 }
}
```

Cada plataforma es una caja estática: `center` (predeterminado `[0,1,0]`),
`half_extents` (`[1,0.25,0.5]`, componentes > 0), `angle_z` (0 rad),
`friction` (0.5, ≥ 0), `restitution` (0, entre 0 y 1) y `permeable`
(booleano, `false` por defecto; si es `true`, el jugador licuado la atraviesa).
Máximo 1.000 plataformas headless, 64 live; el límite de cajas dinámicas sigue
siendo 1.000/64 respectivamente.

El controlador referencia `body`, índice de una caja del escenario
(predeterminado 0, no una plataforma). Parámetros predeterminados:
`max_speed: 5` m/s, `acceleration: 40` y `air_acceleration: 15` m/s²,
`jump_speed: 6` m/s, `ground_normal_min_y: 0.7`, `coyote_steps: 0`,
`jump_buffer_steps: 0` y `jump_release_scale: 1`. Los contadores son pasos
fijos (sin límite adicional en `sim_create`); la escala debe ser finita y
estar entre 0 y 1. Velocidades y aceleraciones deben ser finitas y ≥ 0; el
umbral de normal debe estar entre 0 y 1. La física bloquea la rotación de esa
caja. Valores inválidos devuelven `invalid_configuration` sin sustituir el
mundo; campos desconocidos/tipos incorrectos, `invalid_arguments`.

`sim_control` exige ambos campos: `{"move_x": 1, "jump": false}`.
`move_x` debe ser finito y estar entre -1 y 1: MCP rechaza valores fuera
de rango (`invalid_arguments`), no los recorta ni los neutraliza. Sin
controlador devuelve `no_controller`; los errores de la física se propagan.
La entrada permanece hasta el siguiente comando y se aplica en cada paso
fijo. `jump` es estado mantenido y solo responde a su flanco de pulsación;
mantenerlo no repite el salto. Con la configuración predeterminada debe haber
apoyo en ese paso y la pulsación no se encola. Los contadores opt-in permiten
una ventana de coyote tras dejar el apoyo y recordar la pulsación antes de
aterrizar. En el flanco de liberación, `jump_release_scale` multiplica la
velocidad ascendente positiva.

`sim_control` admite además `squeeze`, `heavy` y `melt` (mantenidos, `false`
por defecto); cada uno solo actúa si la habilidad correspondiente está
concedida (`melt` también licúa la piel `jelly` si existe).
`sim_set_abilities` recibe `{squeeze, stick, heavy, melt}` (booleanos, `false`
por defecto) y sustituye el conjunto completo; `sim_reset` lo conserva, y se
graba y reproduce como los demás comandos de mutación. El controlador admite
los ajustes `squeeze_height_scale` (0.5, 0.2–1), `squeeze_width_scale` (1.3, 1–2),
`wall_normal_min_x` (0.7, 0–1), `wall_slide_speed` (1 m/s, ≥ 0),
`wall_jump_speed_x` (4 m/s, ≥ 0), `heavy_mass_scale` (4, 1–20),
`melt_height_scale` (0.25, 0.15–1), `melt_width_scale` (1, 0.5–2),
`melt_speed_scale` (0.65, 0.1–1) y `melt_mass_scale` (0.1, 0.01–1). La mecánica
y sus medidas están en [`crates/scene/README.md`](../scene/README.md#habilidades-del-jugador-2026-12-01).

`sim_state`, los comandos que devuelven estado y el informe de `sim_step`
incluyen `platforms: [{id, pose, half_extents, collider, permeable}]` y
`controller: {spec, input: {move_x, jump, squeeze, heavy, melt}, grounded, jumps,
abilities: {squeeze, stick, heavy, melt}, squeezed, clinging, heavy, liquid}` (o `null`)
y `soft_body: {liquid, particle_radius, particles: [{position, home,
touching}]}` (o `null` sin piel).
`include_boxes: false` solo omite las cajas, no estas dos propiedades.
`grounded` describe los contactos del último paso, no una predicción.
Los índices de plataformas son independientes de los de cajas; ambos
siguen el orden del escenario. `sim_reset` restaura plataformas, entrada
neutral, cero saltos y `grounded: false` hasta avanzar física.

Live usa el mismo comando a través de la pipe existente y lo aplica en el
límite seguro del host; no requiere pausa para fijar entrada. Para ensayos
reproducibles, pausa y avanza con `sim_step`. Record/replay siguen siendo
solo headless: `sim_control` se registra en orden con los pasos, y la base
`initial_scenario` conserva plataformas y controlador. El esquema sigue
siendo 1; grabaciones antiguas sin estos campos usan los valores neutros.
El estado/hash final ahora incluye plataformas y controlador.

## Escenas declarativas (`sim_load_scene`, AG-24)

`sim_load_scene` recibe exactamente uno de `{"scene": <documento flex-scene v1>}`
o `{"example": "<id>"}` y lo valida con `crates/scene`: máximo 1 MiB
(serialización compacta del objeto recibido), 1.000 cuerpos y 1.000 uniones.
Un documento inválido devuelve `invalid_scene` con
`data.errors: [{code, path, message}]` acumulados (puntero JSON y códigos
estables de `flex-scene`, p. ej. `invalid_value`, `duplicate_id`,
`reserved_id`, `unknown_body`, `unsupported_version`, `too_large`,
`limit_exceeded`; un rechazo de la física es `physics_rejected`). Las
posiciones de `invalid_json` se refieren a esa serialización compacta. Un id
desconocido es `unknown_example`, y combinar o faltar ambos campos es
`invalid_arguments`. Si falla, la simulación anterior no cambia.

Al aceptar, construye `Scenario` y `Articulation` (uniones revolute/spherical)
y responde el estado más `scene: {name, body_ids, joint_ids, joint_count}`;
los índices de caja siguen el orden de `body_ids`. `sim_reset` reconstruye la
escena con sus uniones; `sim_create` la descarta. Las cajas añadidas después
con `sim_add_box` no tienen id de escena.

El parser también valida los campos declarativos opcionales de jugador y
gameplay, incluidos `appearance`, `camera`, `detection` y `pickups`. El
controlador físico y `sim_set_abilities` sí se pueden ensayar por MCP; el
protocolo no evalúa metas, recoge habilidades ni ejecuta la progresión de una
campaña. `appearance` y `camera` son propiedades del render de la aplicación.

Grabación: si la base vigente es una escena, `sim_record` guarda
`initial_scene` (documento) en lugar de `initial_scenario`; el esquema sigue
siendo 1 y las grabaciones previas siguen siendo válidas. Un
`sim_load_scene` dentro de la grabación se registra como
`{"scene": <documento>}`, nunca por id de ejemplo, y su error la invalida.
`sim_replay` exige exactamente una de las dos bases (`invalid_recording` si no).

En live, `sim_load_scene` se anuncia y ejecuta en el hilo de la aplicación:
construye la escena antes de sustituir el mundo, conserva la pausa y renueva
los IDs del inspector. También actualiza la geometría, el estado de juego y
la selección de la galería cuando se usa un ejemplo; con `scene`, la galería
queda sin selección. `sim_reset` reconstruye la escena y sus uniones;
`sim_create` la descarta. La carga no necesita pausa, pero para observar o
avanzar determinísticamente conviene pausarla antes.

Tras validar el formato, live limita la escena a 64 cuerpos y 64 plataformas
(`limit_exceeded`); los errores del formato, incluidos sus límites de 1.000
cuerpos, plataformas o uniones, devuelven primero `invalid_scene`. El frame de
la pipe, **incluida la envoltura JSON-RPC**, no puede superar 1 MiB. Tanto en
headless como en live se admiten mallas definidas en línea, pero no se abren
rutas de modelos: una referencia a un archivo devuelve `invalid_scene` con
`model_unavailable` en `data.errors`. La carga MCP no concede acceso a
archivos ni red. Un watcher de `--scene` activo puede reemplazar más tarde
la escena MCP cuando cambie el archivo vigilado.

### Validación medida (2026-11-30)

Revisión `29fd349` + catálogo y test sin confirmar; toolchain 1.99.1 MSVC,
debug; Windows 11 Pro 26300, Ryzen 9 5950X, RTX 4090 (Vulkan, NVIDIA
621.40); Rapier `3406750a` + diff `20b183b1…`. Se ejecutó con `-j 1` y
`--test-threads=1`.

- `crates\agent`: 10 + 12 + 25 pruebas OK. Raíz: 49 OK.
- Prueba ignorada `live_scene_load_updates_render_and_rebuilds_joints_over_the_pipe`
  (Vulkan, por la pipe): OK. Cambian 117 píxeles de una captura de 128×72
  tras cargar `two-link-chain`, y se rechaza una escena inválida sin mutar el
  mundo. En 60 pasos no hay `fault`, `max_abs_z_m` es 5,6e-17,
  `max_penetration_m` es 0 y `max_speed_mps` es 5,73.
- `flex-mcp --agent-pipe` con `sim_pause(true)`, `sim_load_scene`
  (`two-link-chain`), `frame_record` y 4 × `sim_step(60)`: 240 pasos sin
  `fault`; `max_abs_z_m` ≤ 1,2e-16. La deriva máxima se tomó de las
  respuestas de cada `sim_step`.
- Límite observado: durante un intento, la ventana se notificó como ocluida
  (`window_not_visible`) tras unos 2 s y la grabación terminó en el paso 124,
  aunque la llamada indicaba que la física no había avanzado. No se investigó
  esa discrepancia del avance parcial. Repetir la grabación con la ventana
  visible funcionó. Causa identificada después: el error de captura a mitad
  de un `sim_step` grabado reutilizaba el mensaje «physics was not advanced»;
  el contrato corregido se describe en *Capturas de hitos*.
- Reproducción live de la corrección (2026-11-30, Vulkan, binario debug,
  `two-link-chain`, `frame_record` con `every_steps` 1): un `sim_step(60)`
  con la ventana visible tardó 5,8–6,2 s y dejó 61 fotogramas. En el
  siguiente `sim_step(60)` se ocultó la ventana (`ShowWindow(SW_HIDE)`) a
  unos 2,4 s. En las dos repeticiones respondió `window_not_visible` a los
  5,0 s con `partial: true` y `steps_applied` 1, igual que el avance del
  reloj de física (60 → 61). `frame_due` quedó `true` con `pending_steps` 1.
  Tras restaurar la ventana, `sim_step(10)` capturó el fotograma pendiente
  antes de avanzar (61 → 72 fotogramas) y `stop` cerró el APNG con
  `end_steps` 71 y `unfilmed_steps` 0. Causa del fallo tras un solo paso,
  identificada el 2026-11-30: el cliente PowerShell no enviaba el byte de
  confirmación que exige la pipe, así que cada conexión esperaba los 5 s de
  `REQUEST_TIMEOUT` del servidor. Los tiempos anteriores incluyen esa espera
  (los 60 pasos visibles tardaron bastante menos de 1 s) y la ocultación llegó
  antes de que empezara el `sim_step`. Los resultados de progreso parcial y de
  recuperación del fotograma siguen siendo válidos.
- No se midieron el rendimiento ni escenas con más de dos cuerpos en live.

## Evaluación de candidatos (`sim_evaluate`, AG-33)

Puntúa candidatos propuestos por el agente; no busca ni optimiza por sí
mismo. Entrada:

```json
{
  "candidates": [
    { "label": "alta", "scenario": { "boxes": [{ "center": [0, 5, 0] }] } },
    { "example": "stack" }
  ],
  "steps": 600,
  "objective": { "metric": "max_penetration_m", "goal": "minimize" }
}
```

- Cada candidato tiene exactamente uno de `scenario` (argumentos de
  `sim_create`), `scene` (documento flex-scene v1) o `example`, y un `label`
  opcional (≤ 64 caracteres). `steps` (predeterminado 600) es común.
- `input_script` opcional contiene cambios completos
  `{step, move_x, jump}`: hasta 3.600 entradas, pasos base cero estrictamente
  crecientes y menores que `steps`, aplicados antes de avanzar ese paso.
  Los valores siguen el contrato de `sim_control` y permanecen hasta el
  siguiente cambio; sin script la entrada es neutral. Un script no vacío
  requiere controlador (`no_controller`, con `data.candidate_index`).
- Métricas: `max_penetration_m`, `max_abs_z_m` y `max_speed_mps` (las de
  `sim_step` sobre toda la ejecución), `final_max_speed_mps` (velocidad
  lineal máxima tras el último paso) y `final_max_center_y_m` (Y máxima de
  los centros tras el último paso). `goal` es `minimize` o `maximize`.
- `score` es el valor de la métrica elegida, o `null` si el candidato falla
  (`status: "fault"`, con `error` y métricas hasta el fallo) o la métrica no
  es finita (`status: "nonfinite_metric"`). `ranking` lista índices: primero
  los puntuados por `score` (ascendente al minimizar, descendente al
  maximizar), empates por índice; después los no puntuados por índice. Cada
  candidato incluye `rank`; `best` es el primero puntuado o `null`.
- La respuesta repite el objetivo y su regla, `steps`, `body_steps`
  (Σ cuerpos×pasos), los límites y, por candidato (en el orden de entrada),
  `index`, `label`, `bodies`, `metrics`, `diagnostics` y `final_state`
  (cajas, plataformas y controlador). El estado final permite inspeccionar
  la posición del jugador y sus saltos; no añade objetivos de victoria.

Límites: 1–16 candidatos, 1–3.600 pasos, 256 cajas más plataformas por
candidato y Σ (cajas+plataformas)×pasos ≤ 1.000.000 (el suelo no cuenta).
Antes de simular se validan los scripts y se construyen todos
los candidatos; cualquier rechazo cancela la llamada entera sin trabajo:
`limit_exceeded`, `invalid_arguments` (campos desconocidos, tipos, uno y solo
uno de los orígenes), `unsupported_objective`, `invalid_configuration`
(p. ej. gravedad `1e39`, que desborda f32 a infinito), `unknown_example` o
`invalid_scene` (errores en `data.details.errors`). Los errores de un
candidato llevan `data.candidate_index`.

Ejemplo de playtest: después de crear un candidato con controlador,
`"input_script": [{"step":0,"move_x":0,"jump":false},
{"step":60,"move_x":1,"jump":true},
{"step":61,"move_x":1,"jump":false}]`, con `steps: 120`, deja reposar un
segundo, salta mientras avanza y libera salto en el siguiente paso.
No se registra este script en la grabación activa: la evaluación es
aislada; para grabar el ensayo usa `sim_control`/`sim_step`.

Aislamiento: cada candidato usa una `Simulation` nueva; el mundo del
servidor, su escena base y la grabación activa no cambian, y la llamada no se
graba ni la invalida. Live responde `unsupported_live_tool` y no la anuncia,
porque bloquearía el bucle de frames.

### Evidencia del control y replay — 2026-11-29

Revisión base `d3f78b3c3b0a23c8b703f746c6228219941ae625` más los cambios MCP
TASK-031 de este commit. Perfil debug, sin features adicionales,
Rust `1.99.1` (`58cf8f9c3`), host `x86_64-pc-windows-msvc`, Windows 11 Pro
10.0.26300 (build 26300), AMD Ryzen 9 5950X. Rapier base
`3406750a38286a0d3c7d0f4be2f9d53153e81d90` con
`friction-harness\solver-final.patch`; huella Git del diff binario
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. Ensayos headless sin GPU;
no se midieron tiempos ni rendimiento.

Comandos reproducibles:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml --test protocol player_control_moves_jumps_on_edges_and_replays_exactly -- --nocapture
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml --test protocol evaluate_player_script_matches_commands_without_touching_world_or_recording -- --nocapture
```

Ambos usan el escenario del ejemplo anterior, semilla 0, gravedad
`[0,-9.81,0]`, 8 iteraciones, paso 1/60 s y controlador predeterminado.
El primer ensayo deja reposar 60 pasos y mantiene avance+salto otros 120:
X tras 180 pasos (3 s) = 6.500006 m, apoyado y detenido contra el lateral
de la plataforma (umbral del test: X entre 6.49 y 6.51 m,
|velocidad X| < 0.001 m/s), un solo salto mientras se mantiene pulsado.
Tras liberar/avanzar/pulsar/avanzar suma dos saltos. Dos replays de la
grabación igualan exactamente el estado y el hash `6726676f39e5d615`.

El segundo ensayo usa el script de 120 pasos descrito arriba (2 s):
penetración máxima del suelo 0.0000168681 m, deriva Z máxima 0 m,
velocidad máxima 6.2861924 m/s y un salto. Dos evaluaciones coinciden;
el estado final coincide con ejecutar los mismos comandos manualmente,
sin alterar mundo ni grabación del servidor.

Límites: la penetración informada mide únicamente el suelo, no las
plataformas ni pares caja-caja; no certifica la geometría de un nivel.
No se validaron victoria/derrota, cámara, teclado, render ni determinismo
entre máquinas/versiones. El test live valida el ejecutor autoritativo
sin ventana; no constituye un playtest gráfico. La conversión de
plataformas/jugador de escenas corresponde a `flex-scene`; esta evidencia
usa `sim_create`, no certifica la integración paralela de ese formato.

### Mediciones anteriores

Medición (base `daed9c4` más este cambio, toolchain
`1.99.1-x86_64-pc-windows-msvc`, `flex-mcp` release por stdio, tiempo total
del proceso incluido el arranque, una ejecución en este equipo):

| Caso | Σ cuerpos×pasos | Tiempo | Resultado |
|------|-----------------|--------|-----------|
| 1 candidato, rejilla de 256 cajas separadas, 3.600 pasos | 921.600 | 0,19 s | penetración 1,71e-3 m, se duerme |
| 16 × `box-rain`, 1.300 pasos | 998.400 | 0,27 s | penetración 7,18e-4 m, idénticos |
| 1 candidato, 256 cajas solapadas al inicio (restitución 0,9, sin fricción), 3.600 pasos | 921.600 | 1,32 s | `status: ok`, penetración 15.062 m y velocidad 400 m/s: el escenario explota y la métrica lo refleja |

El peor caso medido está acotado en torno a 1,3 s; no se ha medido en otras
máquinas ni con depuración.

Medición (commit base `51584ef` más este cambio, toolchain
`1.99.1-x86_64-pc-windows-msvc`, binario `flex-mcp` por stdio,
`sim_load_scene {"example": id}` y `sim_step {"steps": 600}`; valores de
`sim_step`, sin fallo en ningún caso):

| Ejemplo | Cajas | Uniones | Penetración máx. (m) | \|Z\| máx. (m) | Velocidad máx. (m/s) |
|---------|-------|---------|----------------------|----------------|----------------------|
| `default` | 1 | 0 | 4,29e-5 | 0 | 5,40 |
| `stack` | 8 | 0 | 3,42e-4 | 0 | 1,14 |
| `bounce` | 3 | 0 | 5,26e-2 | 0 | 8,34 |
| `friction` | 2 | 0 | 1,69e-5 | 0 | 2,00 |
| `two-link-chain` | 2 | 2 | 0 | 1,15e-16 | 5,73 |
| `box-rain` | 48 | 0 | 7,18e-4 | 0 | 6,70 |

El rebote supera 5 mm de solape transitorio, como ya documenta
`crates/scene/README.md`; no es evidencia de TEST-004.

## Conexión live (AG-10/11)

Sin argumentos, `flex-mcp` mantiene el comportamiento headless anterior.
En Windows, inicie la aplicación con `--agent-pipe flex-demo` y este servidor
con `--agent-pipe flex-demo` (ambos después de `--` al usar `cargo run`).
No se crea una simulación headless en este modo: incluso `initialize`,
`tools/list`, recursos y prompts se resuelven por el proceso gráfico.
Una pipe ausente, ocupada hasta el timeout o desconectada devuelve un error
JSON-RPC -32001, nunca un resultado de otra simulación.

`sim_pause({"paused":true})` detiene el reloj; `sim_step` exige pausa y admite
1–60 pasos, y `sim_create`/`sim_add_box` admiten hasta 64 cajas.
Los pasos en pausa sincronizan las poses del render con la física. Las
mutaciones que no cambian la pausa ni reconstruyen la escena conservan el
tiempo de reloj pendiente.
`sim_create`, `sim_reset` y `sim_load_scene` preservan la pausa. Los índices
MCP se revalidan contra las cajas existentes al ejecutar, pero se reutilizan
tras reset/create/load: consulte de nuevo `sim_state` antes de editar. Los
IDs estables del inspector se renuevan para rechazar selecciones obsoletas.
`sim_record`, `sim_replay` y `sim_evaluate` no se anuncian en live y
devuelven `unsupported_live_tool` si se invocan, sin tocar el mundo de la
ventana.
Un fallo físico se informa como `invalid_state`, pausa el mundo y permite
recuperarlo con reset/create/load sin sustituir el proceso.

La pipe `\\.\pipe\NOMBRE` acepta nombres ASCII de 1–80 letras, dígitos,
guiones, puntos o guiones bajos. Su DACL permite al propietario y SYSTEM;
rechaza clientes remotos y un segundo servidor con el mismo nombre.
El transporte usa longitud u32 little-endian y JSON UTF-8, con frames de
hasta 1 MiB, una solicitud pendiente y timeout de 5 segundos. El hilo IPC
no posee física: entrega un evento y espera la respuesta del hilo de
simulación. Las solicitudes caducadas antes de ejecutar no mutan el mundo;
un timeout posterior al envío puede tener resultado desconocido: observe el
estado antes de repetir una mutación. No se reintentan comandos.

El hilo se detiene y libera la pipe al salir, incluso con lecturas parciales.
No hay E/S de archivos desde herramientas, ni acceso al checkout principal.
Los resets/grabaciones del inspector siguen siendo configuraciones de una
caja; `sim_reset` reconstruye el escenario físico completo de `sim_create` o
la escena cargada por `sim_load_scene`.

## Captura de frame (AG-12)

`frame_capture` solo se anuncia en live. En headless devuelve `isError` con
`live_required`: nunca sustituye la ventana por otra simulación. Argumentos:
`max_side` (16–256, predeterminado 256) e `include_depth` (predeterminado
`true`); campos desconocidos o fuera de rango dan `invalid_arguments`.

La aplicación renderiza en texturas offscreen las poses interpoladas actuales,
el suelo y las líneas de debug con la cámara lateral, sin overlay egui ni
presentación, y copia color y profundidad a buffers temporales. El tamaño
conserva la proporción de la ventana sin ampliar (1280×720 → 256×144). No
avanza la física ni el reloj y no hay readback continuo.

Requiere la simulación pausada: la espera a la GPU ocurre en el hilo de la
simulación y, en marcha, el siguiente frame recortaría ese tiempo a 8 pasos y
descartaría el resto. Con la simulación en marcha responde
`simulation_running` antes de tocar ventana, GPU o reloj. Secuencia:
`sim_pause({"paused":true})`, `frame_capture`, `sim_pause({"paused":false})`.

Resultado:

- `content[0]`: imagen MCP `image/png`, RGBA8 codificado sRGB, origen arriba a
  la izquierda, alfa 255, sin compresión.
- `content[1]`: JSON de texto con el resultado completo, incluido
  `depth.data`; es la vía para todas las versiones negociadas (2024-11-05,
  2025-03-26 y 2025-06-18).
- `structuredContent` (solo lo usan clientes 2025-06-18): el mismo JSON sin
  datos binarios; `depth.data_in` apunta a `content[1].text`. Ningún dato se
  duplica. Campos: `source:"live"`, `width`, `height`, `window_size`,
  `physics{steps, simulated_seconds, paused}`, `camera` (ortográfica, `eye`,
  `target`, `half_height_m`, `near_m`, `far_m`), `color.content_index` y
  `depth`.
- `depth` (o `null`): `f32le` en base64, fila a fila desde arriba,
  `width*height` valores de profundidad normalizada 0..=1. El fondo vale 1.
  Al ser ortográfica es lineal: `distancia_m = near_m + d*(far_m - near_m)`
  sobre el eje de la cámara. Incluye `covered_pixels`, `min` y `max`.

Errores: `simulation_running` (pause y repita), `window_not_visible`
(minimizada, oculta, tamaño cero u oclusión notificada por winit o por la
surface de wgpu; restaure y repita), `live_unavailable`, `capture_timeout`
(GPU > 2 s) y
`capture_failed` (formato de surface sin readback o error de validación/memoria
de wgpu). La captura más grande cabe en el frame de 1 MiB y en el timeout de
5 s de la pipe; bloquea el hilo de la aplicación (sin avanzar la física)
mientras espera a la GPU.

Windows no notifica cuándo otra ventana tapa la del motor, así que una ventana
cubierta no se rechaza. La captura es offscreen y sigue mostrando la escena.

Prueba real en Vulkan (abre una ventana; ignorada en `cargo test` normal):
`cargo +1.99.1-x86_64-pc-windows-msvc test --locked --test live_capture -- --ignored`
desde la raíz del repositorio.

## Capturas de hitos (`frame_screenshot`, `frame_record`, AG-15)

Ambas herramientas solo se anuncian en live; en headless devuelven `isError`
con `live_required` y `call_live_tool` las rechaza con `capture_unavailable`.
Escriben un **fichero nuevo** desde el proceso gráfico, así que no pasan por el
límite de 1 MiB de la pipe. `path` es relativo al directorio de trabajo de la
aplicación, termina en `.png` y no admite raíz, unidad, `..`, `.` ni `:`
(`invalid_arguments`); si existe, `file_exists`: nunca se sobrescribe. Las
carpetas intermedias se crean. Exigen la simulación pausada y la ventana
visible, igual que `frame_capture`.

- `frame_screenshot({"path", "max_side"?})`: PNG RGBA8 sRGB comprimido
  (LZ77 + Huffman fijo, sin dependencias). `max_side` 16–4096, por defecto
  4096: el tamaño de la ventana, sin ampliar. Devuelve `path`, `width`,
  `height`, `bytes`, `window_size` y `physics`. No avanza la física.
- `frame_record({"action": "start", "path", "max_side"?, "every_steps"?})`:
  captura el fotograma inicial y, mientras dure, cada `sim_step` del agente
  avanza por tramos y añade un fotograma cada `every_steps` pasos (1–60, por
  defecto 2). `max_side` 16–1920, por defecto 640. Límites: 1800 fotogramas
  o 256 MiB comprimidos; al llegar, `sim_step` responde `limit_exceeded` sin
  avanzar. `sim_step` añade `recording` con el estado.
- `{"action": "status"}` informa sin cambiar nada; `{"action": "cancel"}`
  descarta; `{"action": "stop"}` escribe un APNG en bucle (fotograma 0 como
  `IDAT`, visible en visores PNG sin animación) con retardo exacto
  `every_steps/60` s si el paso es de 1/60 s. `start` repetido:
  `already_recording`; `stop`, `status` o `cancel` con argumentos de `start`:
  `invalid_arguments`; sin grabación: `not_recording`.

Solo se graban los pasos pedidos por el agente, no el juego en tiempo real.
Si un tramo o una captura falla a mitad de `sim_step`, los pasos ya aplicados
se conservan (no hay rollback) y el error mantiene su código (`window_not_visible`,
`capture_timeout`, `capture_failed`, `invalid_state`…) con `data`:
`partial`, `steps_requested`, `steps_applied` (diferencia del reloj de
física), `physics`, `recording` y, si existía, `cause_data`. Solo cuando
`steps_applied` es 0 el mensaje dice que la física no avanzó. La grabación
contabiliza también los pasos de un tramo que termina con fallo físico,
no solo los de tramos completados con éxito. El fotograma
pendiente no se pierde: `recording.frame_due` y `pending_steps` lo indican y
el siguiente `sim_step` lo captura del estado actual antes de avanzar (si
entre medias hubo reset o carga, refleja ese estado). `stop` intenta
capturarlo; si no puede, `unfilmed_steps` informa de los pasos finales que
no aparecen en el vídeo. La
grabación vive en memoria y se pierde si la aplicación termina antes de
`stop`. Un vídeo MP4 se obtiene fuera del motor, p. ej.
`ffmpeg -i ruta.png -pix_fmt yuv420p ruta.mp4`. Medición en
[`docs/agentic.md`](../../docs/agentic.md); álbum en
[`docs/album/`](../../docs/album/README.md).

## Recursos y prompts (AG-22)

El catálogo se incorpora al compilar mediante una lista cerrada; no lee el
directorio de trabajo, grabaciones locales ni rutas proporcionadas por el
cliente. Leer recursos u obtener prompts no avanza, reinicia ni modifica la
simulación, ni altera una grabación activa. Los documentos corresponden al
checkout de compilación, no necesariamente al árbol de trabajo actual.

| URI | Contenido |
|-----|-----------|
| `flex://schemas/tool-inputs` | Objeto JSON indexado por nombre de herramienta con los `inputSchema` de `tools/list` headless. No es un esquema general de escena ni los límites reducidos de live. |
| `flex://scenarios/default` | Argumentos JSON completos del escenario predeterminado de `flex-physics` para `sim_create`, independientes del estado vivo. No es un escenario guardado. |
| `flex://schemas/scene` | `schemas/scene.schema.json` (AG-20, `application/schema+json`), idéntico a `flex_scene::SCHEMA`. |
| `flex://scenes/examples/{id}` | Los siete ejemplos declarativos de la galería del inspector (`default`, `stack`, `bounce`, `friction`, `two-link-chain`, `box-rain`, `prototype-level`), como `application/json`; se cargan con `sim_load_scene`. |
| `flex://adr/0001` a `flex://adr/0006` | Los seis ADR del repositorio, incluidos los plugins nativos, como `text/markdown`. |
| `flex://experiments/ragdoll`, `flex://experiments/deformables` | README de los experimentos Rust aislados, no escenas ejecutables por MCP. |
| `flex://catalog/availability` | Disponibilidad y límites explícitos de los formatos y activos. |

`resources/read` requiere `{"uri":"flex://adr/0005"}` y devuelve
`contents: [{uri, mimeType, text}]`. Las URI se comparan literalmente, sin
interpretar rutas, decodificar ni acceder al sistema de ficheros. Una URI
desconocida devuelve -32002 e indica consultar `resources/list`.

`prompts/get` devuelve mensajes MCP de rol `user` con contenido de texto:

- `headless-experiment`: plantilla de instrucciones para diseñar, medir y
  documentar un experimento con los contratos existentes. Argumento opcional
  `steps`, cadena decimal de 1 a 36.000 (predeterminado `"600"`).
- `review-architecture`: revisión guiada contra un ADR incorporado. Argumento
  obligatorio `adr`, una de las cadenas `"0001"` a `"0006"`.

Ejemplo: `{"name":"headless-experiment","arguments":{"steps":"10000"}}`.
Los prompts no ejecutan herramientas. Los argumentos tienen un máximo de
128 bytes por nombre y valor; nombres desconocidos, argumentos extra, tipos
incorrectos y valores fuera de rango devuelven -32602 con una corrección
accionable. Las listas completas caben en una respuesta, sin `nextCursor`;
un cursor suministrado se rechaza con -32602. `resources/templates/list`
devuelve una lista vacía: no se anuncian plantillas de URI.

Los escenarios guardados versionados son los siete ejemplos `flex-scene`
incorporados; `{id}` se compara literalmente con esa lista cerrada (sin
rutas). El inspector guarda configuraciones locales
`ScenarioFile` versión 1 (`name`, `seed`, `parameters`); no son argumentos de
`sim_create` ni grabaciones de comandos `sim_record`. No se descubren ni
convierten implícitamente. Tampoco existe un formato declarativo de experimento
publicado: el prompt es una plantilla textual, y los README son guías de
reproducción. Añadir activos requiere cambiar el catálogo y recompilar.

El mismo catálogo está disponible en live sin tocar física ni grabaciones.
El escenario predeterminado y los esquemas siguen siendo contratos headless;
el prompt `headless-experiment` no es una secuencia ejecutable en live.
Consulte `tools/list` para los límites y herramientas efectivos del proceso.

### Mediciones live (AG-13)

La aplicación y el proxy requieren `--agent-pipe NAME`. Solo live añade dos
recursos `application/json` a `resources/list`; se leen con
`{"uri":"measurements://live/pacing"}` o
`{"uri":"measurements://live/memory"}`. El JSON está en
`result.contents[0].text`, con `source: "live"`, `scope: "graphical_process"`
y `process_id` de la aplicación, no del proxy.

`pacing` reutiliza exclusivamente F2: `status` es `not_started`, `measuring`
o `finished`. `active` contiene los contadores ya recogidos y duraciones
proyectadas al instante de lectura, hasta el límite de 300 s; no vacía
colas, calcula percentiles ni termina una medición vencida. `last_report`
retiene el último informe F2 completado **o interrumpido**, incluso si ya se
guardó en disco; incluye su propio `status` y percentiles. Al iniciar otra
medición el informe anterior permanece hasta que termina la nueva. Sin F2,
ambos campos son `null`, no mediciones ficticias. No hay historial ni
persistencia tras cerrar el proceso. Los tiempos son CPU, no GPU/pantalla.

`memory` llama a `K32GetProcessMemoryInfo` con
`PROCESS_MEMORY_COUNTERS_EX` en el proceso gráfico Windows: `units: "bytes"`,
`working_set_bytes` (memoria residente), `peak_working_set_bytes` (máximo
desde el arranque) y `private_commit_bytes` (commit privado, no residente).
Es un snapshot OS bajo demanda, no una estimación por número de cuerpos,
serie temporal ni memoria GPU; incluye todo el proceso y las asignaciones
del driver dentro de él.

Las lecturas se resuelven en el límite EventLoop mediante un callback
separado de las herramientas: no modifican física, clocks, contadores ni
redraws, no inician F2 y no leen ficheros. El trabajo de IPC/serialización
sí consume CPU; no se ha cuantificado su impacto sostenido.
Cada texto de medición está limitado a 64 KiB (además del frame IPC de 1 MiB).
Una aplicación no inicializada devuelve JSON-RPC -32003 con
`live_unavailable`; fallo del contador OS: `memory_unavailable`; tamaño
excesivo: `measurement_limit_exceeded`. Headless no anuncia las URI y una
lectura explícita devuelve -32003 `live_required`, nunca un sustituto
headless. Una pipe ausente sigue devolviendo -32001. URI desconocidas o
rutas: -32002; parámetros inválidos: -32602. No hay suscripciones ni
notificaciones.

## Límites

- Una simulación por proceso; no hay persistencia entre sesiones.
- Las escenas permiten cajas, plataformas, mallas en línea y joints revolute
  o spherical; ragdoll y deformables no están integrados en el protocolo.
- El modo live requiere Windows y una aplicación Vulkan activa; no hay HTTP,
  replay live ni modificación individual de joints/deformables.
