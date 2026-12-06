# Campaña 2: habilidades del blob

TASK-018/019 del [segundo plan del prototipo](../../../plan/feature-game-prototype-2.md).
Tres niveles de 31 m (x −1 a 30) con `detection: swept_bounds`,
`camera.follow` (`bounds_x` [−1, 31], zona muerta 1,5), `appearance: blob` y
los valores del controlador de la primera campaña (`max_speed` 5,
`acceleration` 40, `air_acceleration` 15, `jump_speed` 6, coyote y buffer 6,
`jump_release_scale` 0,5). El jugador mide 0,6 × 1 m y la meta está en x = 30.
Cada pickup está en x = 2, y cada nivel empieza con las habilidades que dan los
anteriores.

| Nivel | Habilidades al empezar | Pickup | Obstáculos |
|-------|------------------------|--------|------------|
| 1 `level-1.scene.json` | ninguna | `squeeze` | túnel bajo x 22–29, hueco 0,7 m |
| 2 `level-2.scene.json` | `squeeze` | `stick` | muro x 12–31 de 3,4 m; túnel de 0,7 m encima |
| 3 `level-3.scene.json` | `squeeze`, `stick` | `heavy` | techo bajo x 3,5–6,3 a 1,4 m; caja de 4 kg en x = 5,85; rampa de 15° (fricción por defecto, 0,5) hasta una repisa a 0,6 m (x 8,739–13); muro x 13–31 de 4,2 m; túnel de 0,7 m encima |

En el nivel 3, sin `heavy` la caja no sube la rampa. Además, mientras sigue
bajo el techo, el jugador no cabe encima (1 + 1 m, o 1 + 0,5 m aplastado, frente
a 1,4 m). Con la caja sobre la repisa, contra el muro, sirve de escalón para
saltar al muro y trepar con `stick`.

## Rutas

Las rutas de `crates\scene\tests\campaign_2.rs` son guiones fijos de entradas,
no controladores con realimentación. Cada tramo se mantiene desde su paso hasta
el siguiente tramo, siempre con `move_x = 1`. Los pasos van a 60 Hz.

- **Nivel 1**: andar de 0 a 29; desde 30, `squeeze`.
- **Nivel 2**: andar de 0 a 124; pulsación de salto en 125–142; nuevas
  pulsaciones desde 144, 183 y 222, cada una tras soltar el salto un paso
  (143, 182 y 221); andar de 260 a 279; desde 280, `squeeze`.
- **Nivel 3**: `heavy` de 0 a 239; pulsación de salto en 240–269; andar de 270
  a 299; pulsación en 300–317; nuevas pulsaciones desde 319, 358, 397 y 436,
  cada una tras soltar el salto un paso (318, 357, 396 y 435); andar de 474 a
  493; desde 494, `squeeze`.

## Resultados headless (2026-12-06)

Medido con `cargo +1.99.1-x86_64-pc-windows-msvc test -j 1 --locked
--manifest-path crates\scene\Cargo.toml --test campaign_2 -- --nocapture`.
La validación final del mismo día pasó la suite de `crates\scene` (42
pruebas: 3 de la primera campaña, 3 de esta, 34 de escenas y 2 de showcase),
`flex-scene validate` de los tres niveles (válidos, con 1, 1 y 2 cuerpos),
`validate-campaign` (válida, 3 niveles), clippy de la prueba con
`-D warnings`, rustfmt y `git diff --check` sin avisos.

Procedencia: base `60476b11421e9418ed33a6ecce6e1b921b548aae` más los archivos
locales de campaña sin confirmar al validar; perfil debug, Rust 1.99.1
(`58cf8f9c3`), Windows 11 Pro 10.0.26300 y AMD Ryzen 9 5950X. Rapier:
`3406750a38286a0d3c7d0f4be2f9d53153e81d90`, parche de fricción con huella
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. Paso fijo 1/60 s, sin inputs
aleatorios ni uso de GPU en estas pruebas.

| Nivel | Paso de victoria | Saltos | Comprobaciones de la ruta |
|-------|------------------|--------|---------------------------|
| 1 | 359 | 0 | se aplasta |
| 2 | 430 | 3 | se aplasta y se pega |
| 3 | 639 | 5 | se aplasta, se pega y usa `heavy`; la caja llega a la repisa (borde izquierdo x = 10,745, base y = 0,6) y el jugador se apoya en ella |

Controles negativos, todos sin victoria tras 1200 pasos:

- Sin ninguna entrada (`idle`), en los tres niveles.
- La misma ruta sin la habilidad, quitándola de `start_abilities` y quitando
  su pickup: nivel 1 sin `squeeze`; nivel 2 sin `squeeze` y sin `stick`; nivel
  3 sin `squeeze`, sin `stick` y sin `heavy`.

En cada paso de todas las ejecuciones, la simulación no informa de fallos y
todas las poses, velocidades y aceleraciones comprobadas son finitas.

## Capturas live (2026-12-06)

Replay controlado por el pipe de agente, no juego con teclado: se cargó cada
escena con `sim_load_scene` y se aplicaron los tramos exactos de `ROUTES` con
`sim_control` + `sim_step` en bloques de ≤60 pasos, grabando con
`frame_record` (`every_steps` 2, dt 1/60). Visor debug `60476b1`, escenas y
rutas `c2325ef`; Windows 11, RTX 4090, Vulkan (NVIDIA 621.47). `ffprobe`
confirma los APNG y su número de fotogramas.

| Nivel | Fichero | Pasos | Fotogramas | Resultado |
|-------|---------|-------|------------|-----------|
| 1 | [level-1-route](../../../docs/album/2026-12-06-campaign-2-level-1-route.png) | 0–360 | 181, 640×360 | estado del paso 359 igual al test, 0 saltos |
| 2 | [level-2-route](../../../docs/album/2026-12-06-campaign-2-level-2-route.png) | 0–430 | 216 | igual a headless, 3 saltos; fotogramas revisados |
| 3 | [level-3-route-03](../../../docs/album/2026-12-06-campaign-2-level-3-route-03.png) | 0–640 | 321, 640×360, 10,7 s | paso 639: jugador en `[29.217626571655273, 4.449976444244385, 0]`, 5 saltos, igual al test; revisados los fotogramas 40, 160 y 310 (empuje, subida por la caja y tramo final) |
| 1–3 | [ability-campaign](../../../docs/album/2026-12-06-ability-campaign.png) | las tres rutas | 718 (181 + 216 + 321), 640×360, 30 fps, 23,9333 s, 991.325 bytes | APNG único de TASK-024: montaje sin pérdida de los tres ficheros anteriores, en orden |

El APNG único se generó con ffmpeg a partir de los tres anteriores
(`setpts=PTS-STARTPTS` en cada entrada, `concat=n=3:v=1:a=0`,
`-fps_mode passthrough -plays 0 -f apng`). `ffprobe` confirma el APNG, y
`framemd5` sobre los fotogramas decodificados a RGBA confirma que los 718
coinciden en orden con las fuentes, sin pérdidas ni duplicados. SHA-256:
`948FBCEB69E90202E93D59AB993FF2314915619F94FA31CA1C5F80661252F95B`. Es un
montaje de tres replays independientes, no una grabación continua con cambios
de nivel. Se conservan las tres fuentes y los intentos anteriores.

En el nivel 3 se reaplicó el control antes de cada bloque y se comprobó que
el contador de pasos crecía siempre y que `fault` era nulo. Intentos
anteriores del nivel 3, que no son capturas válidas:

- El primero terminó en x = 28.8873348236084 con 4 saltos; se conserva fuera del álbum
  en `target\failed-captures\2026-12-06-campaign-2-level-3-route.png`.
- En el segundo, la simulación volvió del paso 318 al 1 y la aplicación se
  cerró sin fichero final. No se ha demostrado el origen del reinicio ni del
  cierre.

Entre esos intentos y el válido se corrigió el cliente temporal del
coordinador, al que le faltaba el ACK `[1]` tras leer cada respuesta (causaba
timeouts IPC). No está demostrado que ese defecto causara el reinicio o la
divergencia.

Límites:

- No se ha jugado con teclado (TASK-023): las capturas live son replays
  guionizados de cada nivel por separado, no la campaña interactiva completa.
- El APNG único de TASK-024 es un montaje de tres replays independientes: no
  muestra transiciones live entre niveles ni el arrastre de habilidades de la
  campaña.
- Las rutas tienen holgura de pasos sin medir; con otro ritmo de pulsaciones
  pueden fallar.
- Una versión anterior del nivel 3, con rampa de 30° y fricción 1,0, no se
  ganó: con todas las habilidades, la caja no llegó a la repisa y el jugador
  acabó en x = 5,41. La rampa actual tiene 15° y la fricción por defecto (0,5),
  así que no se ha medido cuál de los dos cambios eliminó el bloqueo. El
  control sin `heavy` sigue sin ganar.
- Solo se probó que cada nivel no se gana sin su habilidad con esta ruta, no
  con cualquier ruta.
