# ADR 0006: Plugins nativos con capacidades declaradas

- **Estado:** Aceptada para AG-30 y AG-34 (host opt-in en `flex-mcp` headless y en la aplicación gráfica; herramientas MCP de plugins solo en headless)
- **Fecha:** 2026-11-29

## Contexto

La etapa 3 de [`../agentic.md`](../agentic.md) pide extender el motor con
plugins: primero nativos (AG-30), después en sandbox WASM (AG-31),
controladores evaluables (AG-32) y herramientas MCP aportadas por plugins
(AG-34). La regla del proyecto es que la física tiene la autoridad del estado
y que nadie la muta salvo con comandos explícitos y validados en una frontera
segura, como ya hacen `flex-tools` y el servidor MCP del
[ADR 0005](0005-interfaz-agentic.md).

## Decisión

- Crear el crate independiente `crates/plugin-api` (`flex-plugin-api`), con
  su propio workspace y lockfile, que depende de `flex-physics` y `serde_json`
  y no de la ventana, GPU, egui ni `flex-agent`.
- **Registro:** un plugin implementa el trait `Plugin` y declara un
  `PluginManifest` con nombre, versión del contrato (`API_VERSION = 1`) y
  capacidades. Los nombres son segmentos `[a-z][a-z0-9-]*` separados por
  puntos (máx. 64 bytes), preparados para el espacio de nombres de AG-34.
  El host rechaza nombres inválidos, duplicados, versiones distintas y más de
  64 plugins con códigos estables (`invalid_name`, `duplicate_name`,
  `unsupported_api_version`, `too_many_plugins`).
- **Ciclo de vida explícito:** `manifest` (al registrar) → `init` (una vez,
  en `start`, en orden de registro) → `on_step` (una vez por paso fijo) →
  `shutdown` (una vez, en orden inverso; también al soltar el host). Solo se
  registra antes de `start`; las operaciones fuera de fase devuelven
  `invalid_phase`.
- **Capacidades, denegadas por defecto:** `read_world`, `read_bodies`,
  `read_contacts`, `read_diagnostics`, `command_world`, `command_bodies` y
  `spawn_bodies`. Cada lectura o envío no declarado devuelve
  `capability_denied` sin efecto.
- **Frontera de comandos:** los hooks reciben un `WorldView` de solo lectura,
  nunca `&mut Simulation`. Los comandos (`SetGravity`, `SetBoxProperties`,
  `SetBoxLocks`, `AddBox`) se encolan —máximo 64 por plugin y paso— y el host
  los aplica después de ejecutar todos los hooks del tick, en orden de
  registro y de envío, mediante la API pública de `Simulation`, que los
  valida. Un rechazo se informa en `StepReport` y no cambia el mundo; un
  `InvalidState` de la física detiene la aplicación y se devuelve como error
  del host. `pre_step` no avanza el tiempo; `step` añade exactamente un paso.
- **Aislamiento de fallos:** cada hook de ciclo de vida se ejecuta bajo
  `catch_unwind`. Si devuelve error o entra en pánico, el plugin queda
  `Faulted`, sus comandos de ese tick se descartan y no recibe más llamadas;
  el resto continúa. Los errores recuperables de una herramienta no fallan
  el plugin; `PluginError::Failed` y los pánicos sí.
- **Herramientas MCP (AG-34):** `mcp_tools` declara herramientas locales
  bajo `plugin.<nombre-del-plugin>.<nombre-local>`. Se consulta tras `init`
  y cuando un hook o una llamada marca `tools_changed`; la validación es
  transaccional por plugin. El host retira las herramientas de un plugin
  fallido o detenido. `flex-mcp` anuncia `listChanged` y emite
  `notifications/tools/list_changed` tras la inicialización del cliente
  cuando cambia el catálogo. Las llamadas usan la misma vista y capacidades,
  con hasta 64 comandos validados y sin paso implícito de física.

## Límites

- Es código nativo de confianza en el mismo proceso: el aislamiento de pánicos
  no protege frente a `unsafe`, bucles infinitos, consumo de memoria, E/S,
  `process::exit`, abortos ni compilaciones con `panic = "abort"`. El hook
  global de pánico sigue imprimiendo el mensaje en stderr. El sandbox con
  límites de CPU y memoria es AG-31.
- No hay carga dinámica (`dylib`/`cdylib`): los plugins se enlazan al
  compilar. La ABI de Rust no es estable y no se promete compatibilidad
  binaria.
- El servidor `flex-mcp` headless integra el host opt-in, con límite de cajas
  y errores de hooks y comandos visibles en `sim_step`. Los plugins siguen
  siendo enlazados estáticamente; las herramientas pueden cambiar durante
  la sesión. Las demostraciones se activan con `--plugin-demo-gravity` o
  `--plugin-demo-tools`. Con plugins, grabación y replay se rechazan porque
  no capturan su estado.
  Los resets y sustituciones de escena no reinician el ciclo de vida ni los
  ticks. `sim_evaluate` ejecuta simulaciones aisladas sin plugins.
- La aplicación activa plugins enlazados solo de forma explícita. Los hooks
  preceden cada paso de frame, manual o live, después de los comandos ya
  recibidos; sus comandos se aplican antes del solver. La aplicación sincroniza
  los IDs estables del inspector y la gravedad mostrada, limita a 64 cajas y
  rechaza adiciones cuando no quedan IDs. Los eventos se muestran en stderr,
  inspector y en la respuesta de `sim_step` live. Reset y cambios de escena
  conservan el estado y ticks del host; el inspector solo guarda parámetros,
  no estado de plugins.
- El catálogo limita a 16 herramientas por plugin y 128 en total; también
  acota nombres, descripciones, esquemas, argumentos y resultados. El host
  comprueba que el esquema y el resultado sean objetos, pero el plugin debe
  validar el contenido de los argumentos. Si un comando de una llamada se
  rechaza, los comandos anteriores ya aplicados no se revierten y el error
  informa de cuántos fueron; los posteriores no se ejecutan.
- Las herramientas MCP de plugins solo se publican en `flex-mcp` headless; la
  aplicación no las expone. No hay impulsos/fuerzas, porque la física aún no
  expone esos comandos. `flex-tools` solo emite comandos: no hospeda plugins.
- Los hooks corren en el hilo del host y su coste no está medido; tampoco hay
  presupuesto de tiempo por hook.

## Alternativas

- **Dar `&mut Simulation` a los plugins:** más simple, pero rompe la
  autoridad de la física y hace imposible auditar o rechazar cambios.
- **Carga dinámica de DLL:** permite plugins sin recompilar, pero exige una
  ABI C estable y añade riesgos de seguridad; se pospone en favor de WASM.
- **Empezar directamente por WASM:** aislamiento real, pero mayor coste y
  dependencias; el contrato nativo fija primero capacidades y ciclo de vida
  que el host WASM podrá reutilizar.

## Consecuencias

- Los tests de `crates/plugin-api` fijan el contrato: denegación por
  defecto, orden de la frontera, aislamiento de pánicos y errores,
  presupuesto de comandos y fases del ciclo de vida.
- La frontera `advance_frame_with_hooks` permite aplicar comandos validados
  antes de cada paso sin cambiar el acumulador ni la observación posterior;
  el llamador debe respetar sus restricciones sobre timestep, pausa y reset.
