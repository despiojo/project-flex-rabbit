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

Límites:

- Es una prueba headless: no se ha jugado con teclado ni se ha comprobado en
  Vulkan (TASK-023). La rama visual (2cc81ab) tiene una captura parcial del
  nivel 1, pero falta el álbum de la campaña completa (TASK-024).
- Las rutas tienen holgura de pasos sin medir; con otro ritmo de pulsaciones
  pueden fallar.
- Una versión anterior del nivel 3, con rampa de 30° y fricción 1,0, no se
  ganó: con todas las habilidades, la caja no llegó a la repisa y el jugador
  acabó en x = 5,41. La rampa actual tiene 15° y la fricción por defecto (0,5),
  así que no se ha medido cuál de los dos cambios eliminó el bloqueo. El
  control sin `heavy` sigue sin ganar.
- Solo se probó que cada nivel no se gana sin su habilidad con esta ruta, no
  con cualquier ruta.
