# ADR 0007: Plugins en sandbox WASM

- **Estado:** Aceptada para AG-31 (host WASM opt-in en la aplicación gráfica y en `flex-mcp` headless desde el 2026-11-30; no en `flex-tools`)
- **Fecha:** 2026-11-29

## Contexto

El [ADR 0006](0006-plugins-nativos.md) fija el contrato de plugins nativos:
capacidades declaradas, ciclo de vida, frontera de comandos y aislamiento de
pánicos. Ese aislamiento no protege frente a bucles infinitos, consumo de
memoria ni E/S. AG-31 pide plugins en sandbox con límites de CPU y memoria y
sin E/S implícita, sin cambiar el comportamiento predeterminado ni la
autoridad de la física.

## Decisión

- Crear el crate independiente `crates/plugin-wasm` (`flex-plugin-wasm`), con
  su propio workspace y lockfile, que depende de `flex-plugin-api`,
  `flex-physics` y `wasmi 2.0.4`.
- **Reutilizar el contrato nativo:** `WasmPlugin` implementa el trait
  `Plugin`. Lo registra y lo ejecuta el `PluginHost` existente, que aplica el
  ciclo de vida, las capacidades, el presupuesto de 64 comandos, la frontera
  de comandos y el aislamiento de fallos. No se duplica ningún host.
- **Autorizar capacidades:** el anfitrión debe proporcionar explícitamente la
  lista permitida al cargar; se rechaza el manifiesto si solicita cualquier
  capacidad ajena a ella. Un invitado no puede concederse por sí mismo
  permisos de lectura ni escritura.
- **Intérprete `wasmi`:** cada plugin tiene su propio `Engine`, `Store` e
  instancia, con validación completa, `EnforcedLimits::strict()`,
  compilación ansiosa y sin función `start`.
- **CPU:** fuel por llamada al invitado (por defecto 1 000 000), más
  profundidad de recursión (256) y pila de valores (1 MiB). Al agotarse,
  atrapa y el plugin queda `Faulted`.
- **Memoria:** `StoreLimits` limita la memoria lineal (16 MiB por defecto) y
  las tablas (10 000 elementos), incluidas las iniciales. Además, como
  máximo una instancia, una memoria y una tabla. El módulo tiene un límite
  de 1 MiB.
- **Sin E/S implícita:** solo se resuelven las 10 importaciones del módulo
  `flex`. Cualquier otra, incluidas WASI, `env` y memorias importadas, se
  rechaza antes de instanciar. Las lecturas salen de una copia hecha con el
  `WorldView` nativo. Las escrituras son comandos que pasan por
  `StepContext::submit` y por la API pública de `Simulation`.
- **Fallos como datos:** las funciones del host devuelven códigos de estado y
  no atrapan. Un `trap` o un estado distinto de 0 descarta los comandos de
  ese paso y se informa como `PluginError::Failed` con un código estable. La
  carga falla con `LoadError` y códigos estables.

## Límites

- El fuel cuenta instrucciones interpretadas, no tiempo. No hay límite de
  tiempo real ni interrupción por época, y el coste por unidad depende de la
  máquina. Las funciones del host y la copia del mundo no consumen fuel. La
  copia recorre todas las cajas y contactos declarados en cada hook.
- Solo se limitan la memoria lineal y las tablas del invitado; las
  estructuras internas de `wasmi` y del host no se contabilizan.
- El intérprete corre en el proceso del host: un defecto de `wasmi` o una
  asignación del host que falle no está aislado por proceso.
- El trait nativo no devuelve errores en `shutdown`: un `trap` se comunica
  mediante `resume_unwind` y solo lo captura el host con `panic=unwind`.
  Con `panic=abort` puede terminar el proceso.
- No se activa la feature `deterministic` de `wasmi`, así que los bits de NaN
  pueden variar entre plataformas.
- `read_diagnostics` no tiene función en la ABI; no se pueden leer
  propiedades, bloqueos ni el suelo.
- La aplicación gráfica y `flex-mcp` headless lo integran de forma opt-in
  (`--plugin-wasm PATH`); `flex-tools` no lo usa.

## Alternativas

- **`wasmtime`:** JIT más rápido y con interrupción por época, pero muchas
  más dependencias, generación de código en tiempo de ejecución y más tiempo
  de compilación. Se puede reconsiderar si el rendimiento medido lo exige.
- **Procesos separados para cada plugin:** aislamiento del SO y límite de
  tiempo real, pero requiere IPC, serialización y gestión de procesos.
- **Solo plugins nativos:** no cumplen los límites de CPU, memoria ni E/S.

## Consecuencias

- Las pruebas adversariales de `crates/plugin-wasm/tests/sandbox.rs` fijan
  los límites y los códigos de error. Los valores medidos están en el
  [README del crate](../../crates/plugin-wasm/README.md).
- **Integración en la aplicación (2026-11-30):** los módulos se cargan solo
  desde archivos locales indicados con `--plugin-wasm PATH` (repetible, como
  máximo 8; el tamaño se comprueba antes de leerlos). La lista de capacidades
  permitidas la da `--plugin-wasm-allow` (códigos como `spawn_bodies`,
  separados por comas) y por defecto está vacía. `--plugin-wasm-fuel N`
  cambia el fuel por llamada. Se registran en el mismo `PluginHost` que los
  plugins nativos, así que sus fallos llegan a stderr, al inspector y a
  `plugin_events` de `sim_step` live. Los ejemplos están en
  `schemas\examples\plugins\` (fuente WAT y binario verificado por una prueba).
- **Integración en `flex-mcp` (2026-11-30):** el servidor headless acepta las
  mismas opciones y reglas con un cargador compartido (`flex_agent::wasm`).
  Solo quien arranca el proceso concede capacidades: ninguna herramienta MCP
  carga módulos ni amplía la lista. `--agent-pipe` rechaza estas opciones
  porque en live los plugins los carga la aplicación gráfica.
