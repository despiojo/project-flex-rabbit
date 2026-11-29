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

## Protocolo

Implementa `initialize` (revisiones 2025-06-18, 2025-03-26 y 2024-11-05),
`ping`, `tools/list`, `tools/call`, `resources/list`, `resources/read`,
`resources/templates/list`, `prompts/list` y `prompts/get`. No admite lotes,
suscripciones ni notificaciones del servidor. Recursos y prompts anuncian
`listChanged: false`; recursos también `subscribe: false`.

| Herramienta | Efecto |
|-------------|--------|
| `sim_create` | Sustituye la simulación por un escenario nuevo. |
| `sim_load_scene` | Valida una escena `flex-scene` v1 (`scene`) o un ejemplo incorporado (`example`) y sustituye la simulación por su `Scenario` y sus uniones. |
| `sim_reset` | Reconstruye el escenario (o la escena cargada, con sus uniones) y elimina cajas añadidas y fallos. |
| `sim_step` | Avanza N pasos fijos (máx. 36.000) y devuelve penetración máxima, \|Z\| máximo, velocidad máxima y diagnósticos. |
| `sim_state` | Diagnósticos, suelo y estado de cada caja. |
| `sim_add_box` | Añade una caja dinámica restringida al plano XY (máx. 1.000 cajas). |
| `sim_configure` | Cambia gravedad, paso fijo o iteraciones; valida todo antes de aplicar. |
| `sim_set_box_properties` | Cambia material, amortiguación o CCD de una caja. |
| `sim_contacts` | Contactos reales de Rapier del último paso (máx. 4.096). |
| `sim_record` | Inicia o finaliza una grabación de comandos; empezar reconstruye el escenario base vigente. |
| `sim_replay` | Reproduce una grabación compatible y devuelve estado final y hash FNV-1a de 64 bits. |
| `sim_evaluate` | Evalúa candidatos en simulaciones aisladas y los clasifica por un objetivo explícito (solo headless). |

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
`unsupported_objective`).
Si `sim_step` falla, el error incluye en `data` las métricas hasta el paso
fallido. Los errores de protocolo usan códigos JSON-RPC (-32700, -32600,
-32601, -32602).

Unidades: metros, segundos y radianes; cuaterniones `[x, y, z, w]`; la cara
superior del suelo está en Y=0. Los ids de caja son índices en orden de
creación. Las herramientas no hacen E/S de ficheros ni red.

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

Grabación: si la base vigente es una escena, `sim_record` guarda
`initial_scene` (documento) en lugar de `initial_scenario`; el esquema sigue
siendo 1 y las grabaciones previas siguen siendo válidas. Un
`sim_load_scene` dentro de la grabación se registra como
`{"scene": <documento>}`, nunca por id de ejemplo, y su error la invalida.
`sim_replay` exige exactamente una de las dos bases (`invalid_recording` si no).
Live no lo admite (`unsupported_live_tool`): la aplicación todavía no renueva
los IDs del inspector ni la galería para escenas recibidas por MCP.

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
  `index`, `label`, `bodies`, `metrics` y `diagnostics`.

Límites: 1–16 candidatos, 1–3.600 pasos, 256 cuerpos por candidato y
Σ cuerpos×pasos ≤ 1.000.000. Antes de simular se validan y construyen todos
los candidatos; cualquier rechazo cancela la llamada entera sin trabajo:
`limit_exceeded`, `invalid_arguments` (campos desconocidos, tipos, uno y solo
uno de los orígenes), `unsupported_objective`, `invalid_configuration`
(p. ej. gravedad `1e39`, que desborda f32 a infinito), `unknown_example` o
`invalid_scene` (errores en `data.details.errors`). Los errores de un
candidato llevan `data.candidate_index`.

Aislamiento: cada candidato usa una `Simulation` nueva; el mundo del
servidor, su escena base y la grabación activa no cambian, y la llamada no se
graba ni la invalida. Live responde `unsupported_live_tool` y no la anuncia,
porque bloquearía el bucle de frames.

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
`sim_create` y `sim_reset` preservan la pausa. Los índices MCP se revalidan
contra las cajas existentes al ejecutar, pero se reutilizan tras reset/create:
consulte de nuevo `sim_state` antes de editar. Los IDs estables del inspector
se renuevan para rechazar selecciones obsoletas. `sim_record`, `sim_replay` y
`sim_load_scene` no se anuncian en live y devuelven `unsupported_live_tool` si
se invocan, sin tocar el mundo de la ventana.
Un fallo físico se informa como `invalid_state`, pausa el mundo y permite
recuperarlo con reset/create sin sustituir el proceso.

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
caja; `sim_reset` reconstruye el escenario físico completo de `sim_create`.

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
| `flex://scenes/examples/{id}` | Los seis ejemplos declarativos de la galería del inspector (`default`, `stack`, `bounce`, `friction`, `two-link-chain`, `box-rain`), como `application/json`; se cargan con `sim_load_scene`. |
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

Los escenarios guardados versionados son los seis ejemplos `flex-scene`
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
- Solo cajas y suelo; joints, ragdoll y deformables no están expuestos.
- El modo live requiere Windows y una aplicación Vulkan activa; no hay HTTP,
  replay live ni modificación de joints/deformables.
