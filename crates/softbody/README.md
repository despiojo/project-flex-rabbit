# `flex-softbody` — Criatura deformable 3D XPBD a 240 Hz

Experimento y núcleo de simulación de cuerpo blando volumétrico 3D acoplado de
forma bidireccional con cuerpos rígidos y articulaciones **Rapier 3D** en un
circuito de ocho zonas (`--soft-playground`) y una campaña guiada en tres fases
(`--soft-campaign`).

No existe caja rígida oculta ni intercambio de *colliders*: la criatura está
definida por una membrana cerrada de **42 nodos** y **80 triángulos** (esfera
subdividida geodésicamente), **120 aristas** de membrana (1-ring), aristas de
flexión (2-ring) y **21 fibras musculares** diametrales internas resueltas con
restricciones XPBD de distancia, presión de gas por volumen con signo 3D, ondas
peristálticas de locomoción y enlaces adhesivos rompibles (`sticky`).

## Malla visual y ojos físicos 3D

- Cada paso interpolado (`alpha` a 60 Hz) aplica un esténcil lineal precomputado
  de **2 pasadas de subdivisión Loop** (`642` vértices compartidos, `1.280`
  triángulos = `3.840` vértices con normales suaves por cara) para el sombreado
  translúcido Beer-Lambert en `diorama.wgsl`.
- Los dos ojos se proyectan mediante *ray-cast* desde el centro de masa sobre la
  malla subdividida deformada y se dibujan como esferas PBR independientes
  (`EyeSclera` y `EyePupil`) adheridas a la superficie real de la criatura.

## Uso y controles (`--soft-playground`)

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked -- --soft-playground
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked -- --soft-campaign
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked -- --soft-playground --capture-dir F:\Temp\Gemini\soft_playground_v3
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked -- --soft-playground --record docs/album/2026-12-12-softbody-v3-campaign-vortex-bridge.png
```

| Tecla | Acción |
|-------|--------|
| `A` / `D` o `←` / `→` | Rodar (torque superficial) y onda peristáltica inferior |
| `W` / `S` o `↑` / `↓` | Impulso vertical al trepar con `sticky` activo o nadar |
| `Espacio` | Salto inmediato de altura variable (*coyote* 110 ms, *buffer* 140 ms), salto de pared con supresión adhesiva (160 ms) y salto desde superficie del agua |
| `E` o `Shift` | Mantener para activar enlaces adhesivos en paredes, techo y péndulo |
| `C` o `Ctrl` | Ablandar presión (`soften`) para túnel de `0,48 m`, buceo bajo compuerta y deriva en el vórtice |
| `X` o `F` | Inflar (`inflate`) con mayor presión y masa efectiva para balancín, muro de ladrillos y rasgado del puente |
| `1` / `2` / `3` (`--soft-campaign`) | Saltar directamente a cualquiera de las tres fases de campaña |
| `Enter` (`--soft-campaign`) | Avanzar a la siguiente fase al alcanzar la meta dorada |
| `B` | Mostrar / ocultar fibras musculares y enlaces de adhesión |
| `Q` o `V` | Alternar entre vista perspectiva 3/4 general y primer plano |
| `P` / `R` / `Esc` | Pausa / Reinicio determinista / Salir |

## Resultados medidos y límites

Pruebas headless (`cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\softbody\Cargo.toml` — 18/18 correctas):

- **Conservación de volumen y abombamiento 3D**: tras caída libre desde
  `[-2,0, 2,6, 0,0]` durante 300 pasos, `volume_ratio` permanece en `[0,80, 1,20]`
  con expansión lateral máxima `z_half_span > 0,620 m`. En captura real Vulkan
  (`01_landing_bulge`, paso 42): `vol = 1,035`, `z_span = 0,619`.
- **Balancín y contrapeso dinámico**: rodar e inflar sobre el puente basculante
  supera `seesaw_angle.abs() > 0,05 rad` y desplaza el contrapeso `> 0,05 m`
  (captura `02_seesaw_tilt`: `vol = 1,332`, `z_span = 0,629`).
- **Túnel estrecho (`0,48 m`) sin cambio de *collider***: sin `soften` queda
  bloqueado antes de `x = 21,0 m`; con `soften = true` supera `x > 21,8 m`
  (captura `03_funnel_squeeze`: `vol = 0,224`, `z_span = 0,681`).
- **Adhesión rompible y tendones 3D (`adhesion_tendrils`)**: contra el muro
  vertical forma `>= 2` enlaces simultáneos (`8` enlaces con cilindros y
  meniscos luminosos `StickyGel` medidos en `05_sticky_climb_pendulum`,
  `vol = 1,034`) y los suelta al liberar la tecla cayendo por gravedad.
- **Muro de ladrillos con fractura calibrada (Zona 6a, `x ≈ 44,5 m`)**: en
  reposo conserva `0` juntas rotas; al impactar en `inflate = true` fractura
  `>= 2` enlaces `FixedJoint` (umbral `0,24 N·s`) y desplaza ladrillos más
  allá de `x = 45,2 m` (captura `06_brick_wall_shatter`: `vol = 1,330`, `z_span = 0,640`).
- **Estanque interactivo con flotabilidad y compuerta sumergida (Zona 6b, `x = 48..56 m`, `y <= 1,55 m`)**:
  en `inflate` flota sobre `com.y > 1,15 m` con `submerged_nodes > 0`; al activar
  `soften` reduce su flotabilidad, bucea por debajo de `y = 0,80 m` y cruza bajo
  la compuerta sumergida (`y = 0,88 m`) superando `x = 53,0 m` (captura
  `07_water_basin_dive`: `vol = 0,171`, `z_span = 0,687`).
- **Determinismo**: dos ejecuciones de 120 pasos tras `reset()` producen nodos y
  cuerpos bit a bit idénticos.
- **Émbolo de olas cinemático y flotabilidad de tres densidades (Zona 6b)**: el
  émbolo `Wavemaker` oscila `> 0,45 m` acoplado con olas superficiales y separa
  verticalmente tres cuerpos dinámicos en el estanque (`WoodFloat.y > RubberBuoy.y`
  y `RubberBuoy.y > IronAnchor.y + 0,35 m`).
- **Puente colgante rasgable de 6 tablones (Zona 7, `x = 56,85..65,89 m`)**:
  doble fila de `SpringJoint` (`stiffness = 2.200`, `damping = 22`, umbral de
  rotura `55 N`); soporta `0` roturas tras 120 pasos en reposo y rompe `>= 1`
  cables (`4` medidos en la captura `09_tearable_bridge`) dejando caer un
  tablón bajo `y < 0,8 m` al impactar con `inflate = true`.
- **Vórtice eólico procedural, compañero autónomo y campaña en 3 fases (Zona 8)**:
  en Fase 3 (`load_stage(2)`), el vórtice en `[71,8, 3,35, 0,0]` (`r = 4,4 m`)
  actúa sobre `>= 10` nodos suavizados y escombros `VortexDebris`; la segunda
  criatura autónoma de 42 nodos (`companion_render_mesh`, renderizado multi-blob)
  se mantiene finita sobre la plataforma generando su malla de `3.840` vértices,
  y entrar en `goal_bounds()` activa `stage_won()`.
- **Respuesta de control (*gameplay feel*)**: salto inmediato al pulsar con
  corte al soltar (arco corto vs. sostenido), *coyote time* (110 ms) y *jump
  buffer* (140 ms), frenado activo en suelo con inversión rápida de marcha,
  salto lateral desde muro adhesivo y salida por salto sobre el agua en Zona 6b.
- **Contacto viscoso y rastro en el entorno**: aterrizaje con absorción de
  rebote (*splat* con velocidad residual `< 1,35 m/s` tras caída desde
  `y = 2,4 m`), amortiguación Rayleigh interna de membrana, filamentos pasivos
  de despegue, gotitas balísticas al impactar/saltar y charcos anclados en el
  sistema local de suelo y cuerpos dinámicos (balancín y cajas).
- **Montículo reptante pesado sin giro de pelota y sin tembleque**:
  en modo normal el par rodante se anula (`base_torque = 0,0`), la masa se
  aplana en cúpula ancha (`y_half_span < z_half_span * 0,92`) bajo mayor peso
  (`grav_scale = 1,14`, `max_vx = 3,9 m/s`, `base_drive = 13,0`, arrastre en
  suelo `1,5`) y desliza sobre su capa mucosa (`friction_mu = 0,0` al avanzar,
  `1,15` al frenar) con transición continua de verticalidad muscular, anclaje
  inferior, faldón, succión de despegue y onda peristáltica suave (`0,035`,
  frecuencia `4,5`) más amortiguamiento de giro en Z en suelo (`0,35`),
  verificado en `ground_braking_stops_rolling_and_turnaround_reverses_quickly`
  (`vx_cruise` en `(2,2, 4,1)`) y
  `viscous_mound_slumps_wide_and_oozes_without_beach_ball_spin`
  (`max_vy_jitter < 0,25`, `max_vx < 4,2`), mientras las gotas que chocan
  contra paredes verticales se adhieren y escurren hacia abajo dejando rastro
  con mallas 3D `HourglassStrand` y `Teardrop`.
- **Succión asimétrica en suelo, recorte de decales por cara y cero pinchos en túnel**:
  al contraer la cúpula en el suelo los nodos inferiores se anclan
  asimétricamente (`0,14 * NODE_INV_MASS`) manteniendo la piel (`NODE_RADIUS * 0,95`)
  asentada sin hueco de aire; `soften` suprime `peel_strands` para evitar
  esquirlas en túneles estrechos, y `push_slime_decal` recorta cada mancha a los
  semiejes de la cara del *collider* en contacto.

**Límites conocidos**:

- Es un playground aislado; todavía no sustituye al controlador clásico de
  `campaign` / `campaign-2`.
- Pendiente de aceptación humana por teclado en juego continuo.
- Las caras de la membrana no calculan autocolisión triángulo-triángulo entre sí;
  el volumen interno y las fibras antipodales evitan el colapso en condiciones
  normales, aunque compresiones extremas (`soften` + empuje intenso) reducen el
  volumen temporalmente hasta recuperar la presión.
