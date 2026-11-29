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
