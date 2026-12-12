# `flex-softbody` — Criatura deformable 3D XPBD a 240 Hz

Experimento y núcleo de simulación de cuerpo blando volumétrico 3D acoplado de
forma bidireccional con cuerpos rígidos y articulaciones **Rapier 3D** en un
circuito de cinco zonas (`--soft-playground`).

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
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked -- --soft-playground --capture-dir F:\Temp\Gemini\soft_playground
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked -- --soft-playground --record docs/album/2026-12-12-softbody-xpbd-playground.png
```

| Tecla | Acción |
|-------|--------|
| `A` / `D` o `←` / `→` | Rodar (torque superficial) y onda peristáltica inferior |
| `W` / `S` o `↑` / `↓` | Impulso vertical al trepar con `sticky` activo |
| `Espacio` | Mantener para contraer músculos y soltar para saltar (impulso Newton 3ª ley a cajas dinámicas) |
| `E` o `Shift` | Mantener para activar enlaces adhesivos en paredes, techo y péndulo |
| `C` o `Ctrl` | Ablandar presión (`soften`) para aplastarse y pasar por el túnel de `0,48 m` |
| `X` o `F` | Inflar (`inflate`) con mayor presión y masa efectiva para balancín y cajas |
| `B` | Mostrar / ocultar fibras musculares y enlaces de adhesión |
| `Q` o `V` | Alternar entre vista perspectiva 3/4 general y primer plano |
| `P` / `R` / `Esc` | Pausa / Reinicio determinista / Salir |

## Resultados medidos y límites

Pruebas headless (`cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\softbody\Cargo.toml` — 7/7 correctas):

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

**Límites conocidos**:

- Es un playground aislado; todavía no sustituye al controlador clásico de
  `campaign` / `campaign-2`.
- Pendiente de aceptación humana por teclado en juego continuo.
- Las caras de la membrana no calculan autocolisión triángulo-triángulo entre sí;
  el volumen interno y las fibras antipodales evitan el colapso en condiciones
  normales, aunque compresiones extremas (`soften` + empuje intenso) reducen el
  volumen temporalmente hasta recuperar la presión.
