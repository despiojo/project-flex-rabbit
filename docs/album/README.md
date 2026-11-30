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
| 2026-11-30 | TASK-033 | Imagen | Pendiente | `blender-model.scene.json`: importación del valle y la roca; la observación live anterior no quedó guardada como imagen del álbum. | Pendiente: `frame_screenshot` con la escena pausada | `f2a46cb` |
| 2026-11-30 | TASK-034 | Imagen | [polyhaven](2026-11-30-task-034-polyhaven.png) | `polyhaven.scene.json`: pato jugador amarillo, caja azul y dos tablas estáticas moradas; geometría importada sin texturas visibles. 1280×720, paso 0. | `--scene schemas\examples\polyhaven.scene.json --agent-pipe flex-polyhaven-66b9d18c`; `sim_pause(true)`, `sim_reset`, `frame_screenshot`; estado físico idéntico antes/después | `354d630` + cambios sin confirmar de TASK-034 |
| 2026-11-30 | TASK-034, precisión de impacto | Vídeo (APNG) | Pendiente | Caída y reposo de los cuerpos de `polyhaven.scene.json` con la corrección opt-in; solo se validó headless. | Pendiente: `frame_record` de la caída en una ventana live, sin sobrescribir capturas. | `c5b4349` + cambios de precisión de impacto |
| 2026-11-30 | TASK-038 | Imagen | [polyhaven-lit](2026-11-30-task-038-polyhaven-lit.png) | `polyhaven.scene.json` con texturas Poly Haven (pato, caja de madera y tablas) e iluminación direccional más ambiente; 1280×720, paso 0. Sin `lighting` la misma escena difiere en 16.686 píxeles (≥8/255). | `--scene schemas\examples\polyhaven.scene.json --agent-pipe flex-shot-<pid>`: `sim_pause(true)`, `sim_reset`, `frame_screenshot`; estado físico idéntico antes y después | `a5c8a1f` |
| 2026-11-30 | TASK-039 | Vídeo (APNG) | [showcase-route](2026-11-30-task-039-showcase-route.png) | Ruta del showcase: jugador glTF, bisagras, plataforma rebotadora y meta; 236 pasos, 119 fotogramas a 30 fps, 640×360. Vulkan confirma `Won` y tres saltos. | `--scene schemas\examples\showcase.scene.json --agent-pipe flex-showcase`; `sim_pause(true)`, `sim_reset`, `frame_record` con `every_steps=2`, controles del test y `stop`; `ffprobe` confirma APNG | `cd36c9e` + cambios locales del showcase |
| 2026-11-30 | TASK-020 | Vídeo (APNG) | Pendiente | Campaña de tres niveles: rutas ganadoras headless y victoria observada por la persona que jugó en Vulkan; sin grabación conservada. | Pendiente: capturar la campaña completa en un archivo nuevo sin sobrescribir. | `1a3bce0` + cambios locales de la campaña |
| 2026-11-30 | TASK-024 | Vídeo (APNG) | Pendiente | Experimento aislado 2D de partículas acopladas a un cuboide de Rapier; no dispone de vista integrada. | Pendiente: visualización y captura real del experimento. | `ab6cb45` |
| 2026-11-30 | TASK-018, TASK-020 | Vídeo (APNG) | Pendiente | Barrido headless de ganancias del hombro; el experimento no dispone de vista integrada. | Pendiente: visualización y captura real del experimento. | `80923f6` |
| 2026-11-30 | TASK-022, TASK-023 | Vídeo (APNG) | Pendiente | Impacto contra un deformable y rotura de fragmentos unidos; experimentos headless sin vista integrada. | Pendiente: visualización y captura real de ambos ensayos. | `35cffe5` |
| 2026-11-30 | AG-32 | Vídeo (APNG) | Pendiente | Controlador semiactivo de amortiguamiento evaluado headless; no está integrado en la aplicación. | Pendiente: visualización y captura real del ensayo. | `e45b9bb` |
| 2026-11-30 | AG-24 | Vídeo (APNG) | [live-scene-load-chain](2026-11-30-ag-24-live-scene-load-chain.png) | Carga live por MCP de `two-link-chain` y oscilación de la cadena articulada; pasos 0–240, 121 fotogramas a 30 fps, 640×360. Sin `fault`; deriva Z ≤ 1,2e-16 m. | `project-flex-rabbit --agent-pipe flex-ag24-album2` + `flex-mcp --agent-pipe flex-ag24-album2`: `sim_pause(true)`, `sim_load_scene({"example":"two-link-chain"})`, `frame_record` (`every_steps` 2, `max_side` 640), 4 × `sim_step(60)`, `stop`; `ffprobe` lee 121 fotogramas APNG | `29fd349` + catálogo y test sin confirmar |
| 2026-11-30 | AG-31 | Vídeo (APNG) | Pendiente | Agotamiento de fuel y aislamiento de fallos de un plugin WASM. El host solo está disponible headless. | Pendiente de integración en la aplicación para capturar el comportamiento live. | `c5b4349` + cambios de AG-31 |
| 2026-11-30 | AG-30 | Vídeo (APNG) | [live-plugin-gravity](2026-11-30-ag-30-live-plugin-gravity.png) | Plugin nativo de ejemplo en la aplicación live: `two-link-chain` oscila con la gravedad `[0, -4, 0]` que el plugin fija antes de cada paso (la escena carga con -9,81); pasos 0–240, 121 fotogramas a 30 fps, 640×360. Sin `fault`; `plugin_events` vacío. | `project-flex-rabbit --agent-pipe flex-record-<pid> --plugin-demo-gravity`: `sim_pause(true)`, `sim_load_scene({"example":"two-link-chain"})`, `frame_record` (`every_steps` 2, `max_side` 640), 4 × `sim_step(60)`, `stop`; `ffprobe` lee 121 fotogramas APNG | `d5c7bbd` |
