# Álbum de evolución visual

Una entrada por hito completado: **imagen** si el hito es un estado visual
estático, **vídeo** si es movimiento o comportamiento. Con el tiempo, el
índice forma la memoria visual del proyecto.

## Convención

- Nombre: `AAAA-MM-DD-<tarea>-<slug>.<ext>`, en minúsculas. Los ficheros son
  inmutables: nunca se sobrescriben ni se regeneran con el mismo nombre; una
  captura nueva lleva un nombre nuevo.
- Imagen: PNG de `frame_screenshot`. Vídeo: APNG en bucle de `frame_record`
  (extensión `.png`; los visores sin animación muestran el primer fotograma).
- Cada entrada añade una fila al índice con fecha, tarea, tipo, escena,
  comando o ruta de control, y commit de origen. Si el árbol tenía cambios sin
  confirmar, indícalo.
- Si no se puede capturar (sin Vulkan o sin ventana), añade la fila como
  *pendiente* sin fichero; nunca se inventa una captura.

## Cómo capturar

1. `cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene <escena> --agent-pipe flex-album`
2. Con `flex-mcp --agent-pipe flex-album`: `sim_pause({"paused":true})` y
   `sim_reset({})`.
3. Imagen: `frame_screenshot({"path":"docs\\album\\<nombre>.png"})`.
4. Vídeo: `frame_record({"action":"start","path":"docs\\album\\<nombre>.png"})`,
   la secuencia de `sim_control`/`sim_step` del hito y
   `frame_record({"action":"stop"})`.
5. Comprueba con `ffprobe` y revisa algunos fotogramas antes de añadir la
   fila. Contrato y límites en [`crates/agent/README.md`](../../crates/agent/README.md).

## Índice

| Fecha | Tarea | Tipo | Fichero | Contenido | Captura | Commit |
|-------|-------|------|---------|-----------|---------|--------|
| 2026-11-29 | TASK-032 | Imagen | [bounce-pad](2026-11-29-task-032-bounce-pad.png) | `prototype-level` en el paso 0: jugador (amarillo), caja dinámica (azul), plataformas (lila), plataforma elástica `step_two` (naranja), suelo (verde) y meta (contorno). 1280×720. | `frame_screenshot` tras `sim_pause` y `sim_reset` | `ae904ab` + cambios sin confirmar de TASK-032/AG-15 |
| 2026-11-29 | TASK-032 | Vídeo (APNG) | [bounce-route](2026-11-29-task-032-bounce-route.png) | Ruta completa con rebote: saltos en los pasos 48, 115 y 180 hasta la meta; pasos 0–240, 121 fotogramas a 30 fps, 640×360. | `frame_record` con `every_steps` 2 y `max_side` 640; `move_x` 1 en los pasos 30–77, 110–154 y desde 180 | `ae904ab` + cambios sin confirmar de TASK-032/AG-15 |
| 2026-11-30 | TASK-033 | Imagen | [blender-model](2026-11-30-task-033-blender-model.png) | `blender-model.scene.json`: valle estático importado (morado), roca dinámica (naranja) y caja (azul); 1264×681 (área cliente), paso 0. | `--scene schemas\examples\blender-model.scene.json --agent-pipe flex-shot-<pid>`: `sim_pause(true)`, `sim_reset`, `frame_screenshot`; estado físico idéntico antes y después | `78d9e04` |
| 2026-11-30 | TASK-034 | Imagen | [polyhaven](2026-11-30-task-034-polyhaven.png) | `polyhaven.scene.json`: pato jugador amarillo, caja azul y dos tablas estáticas moradas; geometría importada sin texturas visibles. 1280×720, paso 0. | `--scene schemas\examples\polyhaven.scene.json --agent-pipe flex-polyhaven-66b9d18c`; `sim_pause(true)`, `sim_reset`, `frame_screenshot`; estado físico idéntico antes/después | `354d630` + cambios sin confirmar de TASK-034 |
| 2026-11-30 | TASK-034, precisión de impacto | Vídeo (APNG) | [polyhaven-fall](2026-11-30-task-034-polyhaven-fall.png) | Caída y reposo del pato y la caja de `polyhaven.scene.json` (texturas e iluminación, soft CCD 0,1 m y contactos estáticos a 240 Hz); pasos 0–600, 301 fotogramas a 30 fps, 640×345. Sin `fault`; `max_penetration_m` de las respuestas de `sim_step` ≤ 2,661 mm. | `--scene schemas\examples\polyhaven.scene.json --agent-pipe flex-record-<pid>`: `sim_pause(true)`, `sim_reset`, `frame_record` (`every_steps` 2, `max_side` 640), 10 × `sim_step(60)`, `stop`; `ffprobe` lee 301 fotogramas APNG | `78d9e04` |
| 2026-11-30 | TASK-038 | Imagen | [polyhaven-lit](2026-11-30-task-038-polyhaven-lit.png) | `polyhaven.scene.json` con texturas Poly Haven (pato, caja de madera y tablas) e iluminación direccional más ambiente; 1280×720, paso 0. Sin `lighting` la misma escena difiere en 16.686 píxeles (≥8/255). | `--scene schemas\examples\polyhaven.scene.json --agent-pipe flex-shot-<pid>`: `sim_pause(true)`, `sim_reset`, `frame_screenshot`; estado físico idéntico antes y después | `a5c8a1f` |
| 2026-11-30 | TASK-039 | Vídeo (APNG) | [showcase-route](2026-11-30-task-039-showcase-route.png) | Ruta del showcase: jugador glTF, bisagras, plataforma rebotadora y meta; 236 pasos, 119 fotogramas a 30 fps, 640×360. Vulkan confirma `Won` y tres saltos. | `--scene schemas\examples\showcase.scene.json --agent-pipe flex-showcase`; `sim_pause(true)`, `sim_reset`, `frame_record` con `every_steps=2`, controles del test y `stop`; `ffprobe` confirma APNG | `cd36c9e` + cambios locales del showcase |
| 2026-11-30 | TASK-020 | Vídeo (APNG) | [game-prototype-campaign](2026-11-30-game-prototype-campaign.png) | Campaña completa en live: niveles 1–3 con las rutas guionizadas de `crates\scene\tests\campaign.rs`; `Won` en los pasos 174, 292 y 196 (iguales a headless), con 2, 2 y 1 saltos, más 30 pasos de cola por nivel. 377 fotogramas a 30 fps, 640×345. | `--scene schemas\examples\campaign\level-1.scene.json --agent-pipe flex-campaign-<pid>`: `sim_pause(true)`, `sim_reset`, `frame_record` (`every_steps` 2, `max_side` 640); por tramo `sim_control` + `sim_step`; niveles 2 y 3 con `sim_load_scene`; `Won` leído del título de la ventana, que vuelve al objetivo tras cada carga; `ffprobe` lee 377 fotogramas | `78d9e04` |
| 2026-11-30 | TASK-024 | Vídeo (APNG) | Pendiente | Experimento aislado 2D de partículas acopladas a un cuboide de Rapier; no dispone de vista integrada. | Pendiente: visualización y captura real del experimento. | `ab6cb45` |
| 2026-11-30 | TASK-018, TASK-020 | Vídeo (APNG) | Pendiente | Barrido headless de ganancias del hombro; el experimento no dispone de vista integrada. | Pendiente: visualización y captura real del experimento. | `80923f6` |
| 2026-11-30 | TASK-022, TASK-023 | Vídeo (APNG) | Pendiente | Impacto contra un deformable y rotura de fragmentos unidos; experimentos headless sin vista integrada. | Pendiente: visualización y captura real de ambos ensayos. | `35cffe5` |
| 2026-11-30 | AG-32 | Vídeo (APNG) | Pendiente | Controlador semiactivo de amortiguamiento evaluado headless; no está integrado en la aplicación. | Pendiente: visualización y captura real del ensayo. | `e45b9bb` |
| 2026-11-30 | AG-24 | Vídeo (APNG) | [live-scene-load-chain](2026-11-30-ag-24-live-scene-load-chain.png) | Carga live por MCP de `two-link-chain` y oscilación de la cadena articulada; pasos 0–240, 121 fotogramas a 30 fps, 640×360. Sin `fault`; deriva Z ≤ 1,2e-16 m. | `project-flex-rabbit --agent-pipe flex-ag24-album2` + `flex-mcp --agent-pipe flex-ag24-album2`: `sim_pause(true)`, `sim_load_scene({"example":"two-link-chain"})`, `frame_record` (`every_steps` 2, `max_side` 640), 4 × `sim_step(60)`, `stop`; `ffprobe` lee 121 fotogramas APNG | `29fd349` + catálogo y test sin confirmar |
| 2026-11-30 | AG-31 | Vídeo (APNG) | Pendiente | Agotamiento de fuel y aislamiento de fallos de un plugin WASM. El host solo está disponible headless. | Pendiente de integración en la aplicación para capturar el comportamiento live. | `c5b4349` + cambios de AG-31 |
| 2026-11-30 | AG-30 | Vídeo (APNG) | [live-plugin-gravity](2026-11-30-ag-30-live-plugin-gravity.png) | Plugin nativo de ejemplo en la aplicación live: `two-link-chain` oscila con la gravedad `[0, -4, 0]` que el plugin fija antes de cada paso (la escena carga con -9,81); pasos 0–240, 121 fotogramas a 30 fps, 640×360. Sin `fault`; `plugin_events` vacío. | `project-flex-rabbit --agent-pipe flex-record-<pid> --plugin-demo-gravity`: `sim_pause(true)`, `sim_load_scene({"example":"two-link-chain"})`, `frame_record` (`every_steps` 2, `max_side` 640), 4 × `sim_step(60)`, `stop`; `ffprobe` lee 121 fotogramas APNG | `d5c7bbd` |
