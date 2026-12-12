# flex-scene

> TASK-036–038, 2026-11-30: 29 pruebas ok y raíz 58 ok; las 6 pruebas Vulkan ignoradas pasan.
> Comparación live manual en Vulkan (binario debug, 1280×720, paso 0 en pausa
> tras `sim_reset`) de `polyhaven.scene.json` con y sin `lighting`: 16.686
> píxeles difieren en ≥8/255 en algún canal; el estado físico no cambió.
> Captura en `docs\album\2026-11-30-task-038-polyhaven-lit.png`. No se midió
> rendimiento. (Una nota anterior atribuía 3–6 s por llamada a la iluminación:
> era el cliente PowerShell, que no enviaba el byte de confirmación del
> protocolo de la pipe; con él, cada llamada tarda milisegundos.) La prueba Vulkan ignorada de TEST-013
> (`cargo +1.99.1-x86_64-pc-windows-msvc test --locked --bin project-flex-rabbit
> paused_vulkan_checker_lighting_and_arm_channels -- --ignored`) pasó en una
> RTX 4090 (driver NVIDIA 621.40). Píxeles que difieren en ≥8/255 a 640×360:
> textura 15.552, luz 15.552, ARM R/G/B 15.552/14.936/14.106 (umbral 100).

Formato declarativo de escena (AG-20). Un archivo `*.scene.json` describe el
mundo, el suelo, las cajas, las plataformas y las uniones, y se convierte de forma explícita
en `flex_physics::Scenario` y `Articulation`. La física conserva la
autoridad: el crate solo lee, valida y construye; no abre archivos por su
cuenta, no recarga en caliente y no requiere GPU.

- Esquema publicado: [`schemas/scene.schema.json`](../../schemas/scene.schema.json)
  (JSON Schema 2020-12, también disponible como `flex_scene::SCHEMA`).
- Galería incorporada: `flex_scene::EXAMPLES`, con id, etiqueta, descripción y
  JSON fuente en [`schemas/examples`](../../schemas/examples). La aplicación
  la expone en el inspector F1, mediante **Declarative scenes → Load example**.
  La aplicación también acepta `--scene PATH` y `--watch-scene` (AG-21);
  el crate conserva su contrato sin I/O ni watcher.

## Ejemplos visuales

| Archivo | Qué observar |
|---|---|
| `default.scene.json` | Una caja, referencia de caída y reposo. |
| `stack.scene.json` | Ocho cajas, contactos y reposo; overlays colliders/sleeping. |
| `bounce.scene.json` | Restitución 0, 0.5 y 0.9 de izquierda a derecha; CCD activo. |
| `friction.scene.json` | Izquierda rugosa, derecha sin fricción, ambas a 2 m/s; overlay velocities. |
| `two-link-chain.scene.json` | Dos bisagras con anclajes reales; overlay joints. |
| `box-rain.scene.json` | 48 cajas, carga comparativa de contactos/solver, dentro del límite live de 64. |
| `prototype-level.scene.json` | Jugador, caja empujable y cuatro plataformas; `step_two` tiene restitución 0.7 y sirve de plataforma rebotadora. |

`blender-model.scene.json` y `polyhaven.scene.json` no forman parte de la
galería porque referencian modelos externos; se cargan con `--scene` o
`flex-scene validate`.

Los ejemplos no cambian el arranque. La carga se valida y construye antes
de sustituir el mundo, fuera del render y los pasos físicos; conserva pausa
y renueva los IDs del inspector. R/**Restart example** reconstruye el JSON
completo, incluso tras añadir cajas o editar parámetros. Record/Save y
Reset to draft conservan el formato anterior de configuración de una caja;
no exportan estos mundos y sustituyen su base de reinicio. `sim_reset` live
usa la reconstrucción de la física, no el selector.

El suelo sin fricción/restitución evita aplicar el mismo coeficiente a todas
las cajas de las comparaciones. Rapier combina ambos materiales mediante
promedio: los valores indicados son los de cada caja, no el coeficiente
efectivo de contacto. La caja sin fricción sale de cámara: reinicia para
repetir la comparación. No hay aleatoriedad ni autoencuadre;
los JSON de la galería se incorporan al compilar. La recarga opcional de
archivos externos no modifica la galería incorporada.

### Carga y recarga en la aplicación (AG-21)

`cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene PATH --watch-scene --tools`
carga la ruta explícita y observa su contenido cada 250 ms con debounce de
250 ms. Sin `--watch-scene` solo se carga al arrancar. La aplicación limita
las escenas a 64 cajas, mantiene la pausa y conserva el último mundo válido
ante errores; R reconstruye el último documento válido en memoria.
Los informes JSON de stderr y los avisos del inspector contienen `file`,
`errors[].code`, `errors[].path` y `errors[].message`. Además de los códigos
del crate, `io_error` indica fallo de lectura con el puntero raíz `""`;
`limit_exceeded` en `/bodies` indica el límite del host o IDs agotados.
No se repite un rechazo sin cambios de contenido; la siguiente carga válida
limpia el informe. No hay dependencia nueva ni garantía de latencia en disco
lento: el sondeo es síncrono y lee como máximo 1 MiB más un byte.

Validación del 2026-11-29, sobre la implementación AG-21 y la base
`51584efe9aa1a972d86ddf10c1f14d4dcdb4feb5`, toolchain
`+1.99.1-x86_64-pc-windows-msvc` y fork parcheado indicado arriba:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --all-targets -- -D warnings
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --test live_capture scene_file_startup_and_paused_hot_reload_are_transactional -- --ignored --nocapture
```

31 pruebas unitarias de la aplicación pasan, incluidas cuatro nuevas sin GPU:
argumentos opt-in, debounce/recuperación/errores únicos, lectura acotada y
sustitución transaccional con reinicio de geometría/uniones y pausa.
La regresión live Vulkan pasa: carga inicial de dos cajas, recarga a tres
en pausa, versión inválida rechazada una vez con `/version` sin cambiar el
estado, recuperación a cuatro cajas y cero pasos tras las recargas pausadas.
Una segunda ejecución sin watcher conserva cuatro cajas aunque el archivo
pase a cinco. Ambos procesos se cierran al finalizar. Clippy no informa
warnings. No se midió rendimiento GPU ni latencia máxima de recarga.

### Medidas headless — 2026-11-29

Base `3a74aa6335edf34ebc8e6f217d6c4d788d647335` más cambios de galería.
Toolchain `+1.99.1-x86_64-pc-windows-msvc`, Rapier `3406750a…` y
`friction-harness/solver-final.patch`. Comando:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml gallery_examples -- --nocapture
```

Máximos sobre 600 pasos de 1/60 s, muestreados después de cada paso:

| Ejemplo | Solape con suelo (mm, AABB) | Velocidad lineal (m/s) |
|---|---:|---:|
| default | 0.042886 | 5.395512 |
| stack | 0.342071 | 1.144501 |
| bounce | 52.557051 | 8.338535 |
| friction | 0.016898 | 2.000000 |
| two-link-chain | 0 | 5.730654 |
| box-rain | 0.718206 | 6.703518 |

Deriva Z máxima 0 m y ningún fallo en los seis ejemplos. **El rebote es una
demostración visual, no una prueba de precisión de contacto**: su solape
transitorio de 52.56 mm, incluso con CCD, supera el límite de 5 mm de
TEST-004. La regresión admite 60 mm solo para ese ejemplo; los demás
exigen ≤5 mm, todos ≤1 mm en Z y ≤50 m/s. No se midió coste GPU,
rendimiento comparativo ni estabilidad prolongada. F2 permite obtener
medidas CPU en el equipo real; no se infiere rendimiento del número de cajas.

## Formato v1

```json
{
  "format": "flex-scene",
  "version": 1,
  "name": "ejemplo",
  "world": { "gravity": [0, -9.81, 0], "solver_iterations": 8 },
  "floor": { "half_extents": [20, 0.5, 2], "friction": 0.8, "restitution": 0 },
  "bodies": [{ "id": "caja", "shape": { "type": "box", "half_extents": [0.5, 0.5, 0.5] } }],
  "joints": []
}
```

- `format` y `version` son obligatorios y se comprueban antes que el resto:
  un archivo de otra versión devuelve `unsupported_version` aunque tenga
  campos nuevos. No se admiten campos desconocidos.
- `lighting` es opcional y contiene `directional` (`direction`, `color`,
  `intensity`) y `ambient` (`color`, `intensity`), todos obligatorios. La
  dirección de mundo apunta de la luz hacia la escena y debe ser no nula;
  componentes RGB e intensidades deben ser finitas y no negativas,
  representables en f32. Solo afecta al render: omitirlo conserva el aspecto
  y los colores de diagnóstico anteriores, sin cambiar el mundo físico.
- Los campos omitidos toman los valores por defecto de `flex-physics`
  (`Scenario::default()`, `BoxSpec::default()`, `AxisLocks::default()`). Si
  se omite `bodies`, la escena no tiene cajas; a diferencia de `sim_create`,
  no se añade una caja implícita.
- `world.static_contact_frequency_hz` permite ajustar la frecuencia natural
  de los contactos con cuerpos fijos; debe ser finita y positiva. Si se omite,
  se conserva la configuración predeterminada de Rapier.
- Cuerpos dinámicos: cajas (`shape.type = "box"`) o mallas
  (`shape.type = "mesh"`). `id` es obligatorio, cumple
  `^[a-z][a-z0-9_-]{0,63}$` y no puede ser `world`. El cuerpo `i` del array
  se convierte en `BoxId::from_index(i)`; `Scene::box_id` resuelve la
  correspondencia. La componente Z de `linear_velocity` debe ser 0.
  `soft_ccd_prediction` es una distancia finita no negativa en metros para
  contactos predictivos por cuerpo; 0 (por defecto) los desactiva. Es
  independiente de `ccd` y distancias grandes pueden aumentar el coste de
  detección; no garantiza precisión para velocidades o escenas no ensayadas.
- `locks` es opcional. Si se omite, la caja usa los bloqueos por defecto de
  la física (traslación Z, rotación X/Y) y no se añade a `box_locks`; si se
  indica, sus campos omitidos también toman esos valores.
- Uniones: `revolute` (exige `axis1` y `axis2`, longitud ≥ 1e-6) y
  `spherical` (sin ejes). `body1`/`body2` son ids de cuerpo o `world`, el
  marco fijo en el origen; deben ser distintos. `id` es opcional y comparte
  espacio de nombres con los cuerpos. `contacts_enabled` vale `true` por
  defecto. Se insertan en el orden del archivo.
- `platforms` es un array opcional de cajas estáticas: `center`,
  `half_extents`, `angle_z`, `friction`, `restitution`, `permeable`
  (predeterminado `false`) e `id` opcional.
  Los valores omitidos usan `PlatformSpec::default()`; los ids comparten
  espacio de nombres con cuerpos y uniones, pero no son cuerpos dinámicos
  ni extremos válidos de uniones. Si `permeable: true`, la plataforma actúa
  como rejilla: bloquea al jugador sólido y a las cajas dinámicas, pero el
  jugador licuado (`melt`) la atraviesa y la aplicación la dibuja como
  barrotes 3D de color cian sin añadir más colisionadores.
- `player` es opcional y exige `body`, el id de una caja en `bodies`.
  Los parámetros opcionales usan `ControllerSpec::default()`: `max_speed`
  5 m/s, `acceleration` 40 m/s², `air_acceleration` 15 m/s², `jump_speed`
  6 m/s, `ground_normal_min_y` 0.7, `coyote_steps` 0,
  `jump_buffer_steps` 0 y `jump_release_scale` 1. Los dos contadores admiten
  0–30 pasos fijos; la escala debe ser finita y estar en [0, 1]. Velocidades
  y aceleraciones deben ser finitas y no negativas; el umbral de normal está
  en [0, 1]. La física bloquea las rotaciones del jugador y aplica los controles
  por paso fijo. Con los valores por defecto, el salto solo requiere el flanco
  de pulsación estando apoyado; los contadores opt-in habilitan coyote time y
  buffer de salto, y soltarlo reduce la velocidad ascendente según la escala.
  Ajustes de habilidades: `squeeze_height_scale` 0.5 (0.2–1),
  `squeeze_width_scale` 1.3 (1–2), `wall_normal_min_x` 0.7 (0–1),
  `wall_slide_speed` 1 m/s y `wall_jump_speed_x` 4 m/s (≥ 0),
  `heavy_mass_scale` 4 (1–20), `melt_height_scale` 0.25 (0.15–1),
  `melt_width_scale` 1 (0.5–2), `melt_speed_scale` 0.65 (0.1–1) y
  `melt_mass_scale` 0.1 (0.01–1). `start_abilities` (predeterminado `[]`) es
  una lista sin repetir de `squeeze`, `stick`, `heavy` y `melt` que
  `Scene::build` concede al cargar la escena sola. Ver
  [habilidades del jugador](#habilidades-del-jugador-2026-12-01).
- `player.appearance` admite `box` (predeterminado), `blob`, `sponge` o
  `jelly`. `sponge` usa una superelipse tridimensional y un muelle visual de 5 Hz:
  se estira en el aire, rebota al aterrizar y mantiene el pie anclado en
  reposo. Al encogerse, la malla queda dentro de las semiextensiones del
  collider actual incluso entre pasos. `blob` conserva la apariencia
  anterior. Ambas mallas son solo de render: el cuerpo rígido del jugador
  conserva la autoridad de colisiones y gameplay.
  `jelly` sí es física: añade `ControllerSpec::soft_body` y Rapier simula una
  piel de partículas alrededor de la misma caja (ver
  [piel Rapier](#piel-rapier-jelly--2026-12-11)). Requiere un jugador caja con
  semiextensiones X e Y mayores que 0,06 m.
- `camera` es opcional: `{ "follow": true, "bounds_x": [min, max],
  "dead_zone_x": 1.5 }`. Los límites deben ser finitos y crecientes; la zona
  muerta está entre 0 y 4 m. El seguimiento horizontal usa la pose interpolada
  de render y se limita a esos bordes; sin `camera` no cambia el encuadre.
- `gameplay` es opcional, requiere un jugador válido y contiene `goal`
  (`center`, `half_extents` positivos) y `kill_y` finito. Todos los vectores
  tienen tres componentes y los números deben ser representables en f32.
  `detection` acepta `center` (predeterminado, conserva la evaluación actual)
  o `swept_bounds`; este último barre el segmento entre centros consecutivos
  contra la meta y el plano de caída, usando las semiextensiones actuales del
  jugador. Si ambos se alcanzan en un paso, gana el evento de entrada
  anterior; en empate pierde. `pickups` es opcional (máximo 16) y cada elemento
  declara `id`, `ability` (`squeeze`, `stick`, `heavy` o `melt`), `center` y
  `half_extents` positivos. Las recogidas se prueban antes que la meta, se
  conceden una sola vez por partida y se aplican mediante el comando explícito
  de habilidades. `GameplayState` evalúa estos eventos sin mutar la física.
- Mallas (compatible hacia atrás): una caja puede usar `"shape": {"type":
  "mesh", ...}` y colisiona con la envolvente convexa de sus triángulos
  (no hay descomposición convexa); `meshes` es un array opcional de mallas
  estáticas (trimesh, cóncavas permitidas) con `id`, `center`, `angle_z`,
  `friction` y `restitution`. Ambas aceptan datos en línea (`positions`,
  `triangles`) o un modelo glTF de Blender (`model`, ruta relativa `.glb` o
  `.gltf` sin `..` ni rutas absolutas; `object` opcional, nombre del objeto
  de Blender; sin él se fusionan todas las mallas). Solo
  `parse_with_models(bytes, loader)` resuelve modelos, cada ruta una vez y
  como máximo 16; `parse`, el MCP, `sim_load_scene` y la galería rechazan
  referencias con `model_unavailable`. Errores de importación o de malla
  (índices fuera de rango, degenerada, sin volumen para un cuerpo) producen
  `invalid_model`. La aplicación resuelve rutas respecto al archivo de
  `--scene` con `crates/model`; `sim_state` no informa de las mallas
  estáticas y `--watch-scene` solo observa el JSON.
- Los modelos de archivo conservan sus atributos de render y primitivas con
  asignación de material, separados de `MeshShape`, que sigue conteniendo solo
  posiciones y triángulos físicos. `Scene::body_render_mesh`,
  `Scene::static_render_meshes` y `src/scene.rs` los exponen a las poses de
  render. Con iluminación explícita, el renderer aplica metal-roughness,
  mapas base-color/emissive sRGB y normal/occlusion/metallic-roughness lineales;
  la oclusión usa R, la rugosidad G y el metal B. Solo la contribución
  ambiental se atenúa con oclusión. Las cajas y mallas en línea mantienen
  sus colores de diagnóstico. Sin `lighting`, también los modelos usan el
  renderer plano anterior.
- La iluminación usa una luz direccional, relleno ambiental difuso constante
  y normales de mundo con inversa-transpuesta. No incluye sombras, HDRI/IBL,
  transparencia, animación ni soporte de las extensiones opcionales de
  materiales glTF; las primitivas se dibujan por ambas caras.
- No hay paso de tiempo ni extensiones de escena en v1.
- Tema visual y materiales opt-in (solo render, nunca alteran la física ni los pasos de Replay): `"theme"` acepta `"classic"` (predeterminado, conserva el render plano diagnóstico) o `"diorama"` (PBR procedural HDR con sombras, bloom, ACES, cristales/portal 3D, ruinas parallax 2.5D y `jelly` translúcido). Dentro de `bodies[]` y `platforms[]`, `"material"` acepta opcionalmente `"stone"`, `"moss_stone"`, `"wood_crate"`, `"iron_crate"`, `"brass"` o `"grate"`; los valores inválidos fallan la validación con JSON Pointer y omitirlo conserva la heurística del tema. La prueba `material_presets_round_trip_validate_and_leave_physics_unchanged` verifica el estado físico idéntico tras 60 pasos frente a la escena sin `material`.

Ejemplo de iluminación opt-in:

```json
"lighting": {
  "directional": { "direction": [-0.4, -0.8, -1.0], "color": [1.0, 0.96, 0.9], "intensity": 2.0 },
  "ambient": { "color": [0.35, 0.35, 0.4], "intensity": 0.7 }
}
```

### API de gameplay (TASK-028)

`Scene::player() -> Option<BoxId>` resuelve el jugador;
`Scene::gameplay() -> Option<&Gameplay>` devuelve las reglas opcionales.
`Gameplay` expone `goal: Goal` (con `center` y `half_extents`) y `kill_y`.
`Gameplay::evaluate(&Simulation) -> Outcome` solo lee el centro físico
actual: devuelve `Lost` si Y < `kill_y`, `Won` si el centro está dentro
del AABB de la meta (fronteras incluidas en X/Y/Z), o `Playing` en otro
caso. La derrota tiene prioridad si ambas regiones se solapan.
No se comprueba el volumen de la caja ni se conserva un estado terminal:
el host decide cuándo detener el nivel o reiniciarlo. Debe usarse con una
simulación que contenga el jugador de la escena, normalmente creada por
`Scene::build`; una caja ausente produce un fallo explícito (`panic`).
La aplicación evalúa estas reglas tras cada paso físico y conserva el primer
resultado hasta reiniciar. Como se muestrea el centro y no se barre el
recorrido entre pasos, una meta suficientemente estrecha puede pasarse por alto.
Las escenas anteriores siguen sin jugador, gameplay ni plataformas.

### Detección barrida (TASK-007)

`Gameplay::detection` expone `Detection::Center` (predeterminado) o
`Detection::SweptBounds`. `swept_entry(prev, curr, player_half, trigger)`
calcula con slabs la primera fracción del segmento del centro que intersecta
el `Goal` expandido por las semiextensiones actuales del jugador. La fracción
está en `[0, 1]`; un solapamiento inicial devuelve `Some(0.0)` y tocar el
borde cuenta como intersección. `GameplayState::observe` usa la consulta para
recogidas, meta y plano de caída cuando la escena selecciona `swept_bounds`;
si meta y caída se cruzan en el mismo paso, compara sus fracciones y prioriza
la caída en empate. La detección predeterminada `center` sigue reproduciendo
la evaluación histórica. La consulta y la observación no avanzan ni mutan la
física; la aplicación concede las habilidades devueltas mediante
`Simulation::set_abilities`.

### Campaña v1 (TASK-010–014)

`load_campaign(path)` carga un documento `flex-campaign` v1 con 1–16 escenas.
Las rutas de nivel se resuelven desde el archivo de campaña; deben ser
relativas y no pueden contener componentes `..`. El archivo y cada escena se
limitan a 1 MiB; cada nivel debe declarar un jugador y gameplay. Valida el
ejemplo con:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\scene\Cargo.toml -- validate-campaign schemas\examples\campaign\campaign.json
```

La aplicación inicia esta secuencia solo con `--campaign PATH`; no modifica
el arranque predeterminado ni la galería. R reinicia el nivel actual y Enter
avanza después de `Won`; tras ganar el último nivel, Enter vuelve al primero.

### Campaña: resultados headless (2026-11-30)

Comando: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked
--manifest-path crates\scene\Cargo.toml --test campaign -- --nocapture`.
Toolchain `rustc 1.99.1` (`58cf8f9c3`), host `x86_64-pc-windows-msvc`;
Windows 11 Pro `10.0.26300`, AMD Ryzen 9 5950X; perfil `test` (debug), sin
features y sin GPU. Revisión base `1a3bce0e39ab576cd202f704dd75c46094400a32`
más los cambios locales de esta campaña. Rapier
`3406750a38286a0d3c7d0f4be2f9d53153e81d90` con el parche local
`friction-harness\solver-final.patch`; huella de `git diff --binary HEAD |
git hash-object --stdin`: `20b183b1edfa643ef73a43d3eee29fcb5c0eac06`.

| Nivel | Mecánica | Victoria | Saltos del controlador |
|-------|----------|----------|-------------------------|
| 1 | Correr y saltar entre plataformas | Paso 174 | 2 |
| 2 | Empujar la caja de 0,8 m y usarla como escalón | Paso 292 | 2 |
| 3 | Rebotar en la plataforma y cruzar un hueco de 4,1 m | Paso 196 | 1 |

El ensayo ejecuta una ruta por nivel, un control idle por nivel y controles
negativos sin la caja (nivel 2) y sin rebote (nivel 3). Las rutas ganadoras
usan contacto con la caja y un rebote observado en la zona de la plataforma;
todos los estados comprobados son finitos y `|z| == 0`. Estos resultados son
de scripts deterministas headless, no validan control humano, respuesta
visual, Vulkan, capturas ni estabilidad fuera de esos 600 pasos máximos.
La comprobación del rebote usa posición y velocidad del jugador, no mide la
fuerza del contacto. El APNG y la aceptación interactiva completa siguen pendientes; la observación
live posterior se registra a continuación.

### Campaña: observación live — 2026-11-30

Se ejecutó `cargo +1.99.1-x86_64-pc-windows-msvc run --locked --
--campaign schemas\examples\campaign\campaign.json` sobre la revisión base
`1a3bce0e39ab576cd202f704dd75c46094400a32` con los cambios locales de la
campaña. El arranque informó Vulkan con NVIDIA GeForce RTX 4090 y controlador
621.40. Según la persona que jugó, el juego marcaba victoria al llegar a la
meta. La salida registró la carga sucesiva de los tres niveles, reinicios en
los niveles 1 y 3 y la vuelta al nivel 1; no registró resultados ni pasos.

No se han confirmado una caída deliberada y reinicio en cada nivel, los
tiempos o pasos live, los posibles bloqueos ni las sensaciones del control.
En esa sesión tampoco se capturó un APNG.

### Campaña: grabación live — 2026-11-30

Sobre `78d9e04` (binario debug, Vulkan, RTX 4090, driver 621.40), un script
por la pipe cargó `level-1.scene.json` con `--scene`, pausó, reinició y grabó
con `frame_record` (`every_steps` 2, `max_side` 640). Aplicó las rutas de
`campaign_levels_win_by_script_idle_never_wins_and_states_stay_finite` con
`sim_control` y `sim_step`, y cargó los niveles 2 y 3 con `sim_load_scene`.
El título de la ventana marcó `¡Meta alcanzada!` en los pasos 174, 292 y 196,
idénticos a headless, con 2, 2 y 1 saltos y sin `fault`. Tras cada carga, el
título volvió al objetivo. Dos ejecuciones produjeron el mismo APNG (2.853.535
bytes, 377 fotogramas): `docs\album\2026-11-30-game-prototype-campaign.png`.
Cierra TASK-020. No usa `--campaign` ni el teclado (Enter, R, pérdidas), así que
TASK-019 sigue pendiente.

### Campaña: prueba con teclado — 2026-12-01

El jugador ejecutó `--campaign schemas\examples\campaign\campaign.json` en
Vulkan, jugó con teclado y resumió el resultado como «todo correcto» con los
valores de controlador actuales de los niveles. El informe no detalla cada
comprobación de TASK-019 (caída y reinicio por nivel, Enter, contador de
caídas, sensación del controlador) ni se anotaron los pasos de victoria; los
medidos siguen siendo 174, 292 y 196 (headless y grabación live). Ese día
volvieron a pasar las pruebas de `crates\physics` y `crates\scene`; no se
repitieron las de `crates\agent`, la raíz ni clippy. Cierra TASK-019 a partir
de ese informe.

### Habilidades del jugador (2026-12-01)

Fase 1 del [segundo plan del prototipo](../../plan/feature-game-prototype-2.md).
`flex_physics::Abilities {squeeze, stick, heavy}` se concede con
`Simulation::set_abilities` (o `player.start_abilities`, o la herramienta MCP
`sim_set_abilities`); el controlador la aplica al inicio de cada paso fijo,
así que se reproduce exactamente desde un guion de entradas. `reset` conserva
las habilidades concedidas y devuelve al jugador a su tamaño y masa iniciales.

- **Aplastarse (`squeeze`)**: mientras se mantiene `ControlInput::squeeze`,
  el colisionador cuboide pasa a `alto × squeeze_height_scale` y
  `ancho × squeeze_width_scale`, con la cara inferior a la misma altura y la
  velocidad intacta. Al soltar, solo recupera el tamaño si una caja de
  prueba del tamaño completo (cada semieje reducido 0,02 m) no solapa ningún
  otro colisionador; si no, sigue aplastado y reintenta en cada paso. No se
  aplica a jugadores con malla convexa.
- **Pegarse (`stick`)**: en el aire, si hay un contacto con normal
  `|x| ≥ wall_normal_min_x` a ≤ 0,02 m y `move_x` empuja hacia esa pared, la
  velocidad vertical se limita a `-wall_slide_speed` antes de integrar. Un
  flanco de salto (o un salto en buffer) mientras se está pegado da
  `wall_jump_speed_x` alejándose de la pared y `jump_speed` hacia arriba,
  cuenta como salto y no habilita el coyote time.
- **Peso (`heavy`)**: mientras se mantiene `ControlInput::heavy`, la masa del
  colisionador es `masa × heavy_mass_scale`; se restaura al soltar.

Sin habilidades, o concedidas sin su entrada, el recorrido de regresión de
300 pasos da el mismo hash bit a bit (`0x2b2c18b815bdb0ea`). Medidas de
`cargo test --manifest-path crates\physics\Cargo.toml --test abilities --
--nocapture` (jugador 1 × 1 × 1 m, 1 kg, valores por defecto, 60 Hz):

| Ensayo | Sin habilidad | Con habilidad |
|--------|---------------|---------------|
| Hueco de 0,6 m de alto, avanzar 181 pasos | se detiene en x = 1,500 m | aplastado, llega a x = 14,583 m |
| Empujar una caja de 4 kg 120 pasos | caja en x = 7,698 m | `heavy`: caja en x = 10,156 m |
| Caja de 4 kg a 8 m/s contra el jugador quieto, 60 pasos | jugador en x = 1,669 m | `heavy`: jugador en x = 0,336 m |
| Caer junto a una pared empujando hacia ella, 50 pasos | v_y = −1,925 m/s y acelerando | pegado 30 pasos; v_y mínima −1,039 m/s |

Límites medidos:

- Sin `stick`, empujar contra una pared ya frena la caída por fricción de
  contacto (−1,925 m/s tras 50 pasos), aunque no la limita ni permite el salto
  de pared.
- Al aplastarse, el ensanchamiento no comprueba espacio. Pegado a una pared,
  el solver lo separa 0,150 m con velocidad máxima 0,981 m/s. En un pozo de
  1,1 m (cabe el jugador de 1 m, no el aplastado de 1,3 m) queda incrustado
  0,1 m en cada pared, quieto y con la base a 0,025 m del suelo, sin fallo
  ni estado no finito durante 120 pasos. Los niveles deben evitar pozos más
  estrechos que el ancho aplastado.
- Las habilidades no forman parte del escenario. Al empezar una grabación
  MCP con habilidades concedidas, la grabación incluye un `sim_set_abilities`
  inicial para que el replay sea idéntico.
- En la aplicación, R recarga el documento de escena y vuelve a
  `start_abilities`; el `sim_reset` de MCP conserva las habilidades
  concedidas. En la aplicación, Abajo/C mantiene `squeeze`, Mayús izquierda/X
  mantiene `heavy`, Espacio salta y A/D o flechas mueven. `stick` se activa al
  empujar hacia una pared y puede usarse para saltar desde ella. La campaña 2
  integra las recogidas y la progresión; su validación headless está registrada
  más abajo.

### Campaña de habilidades (TASK-018–019) — 2026-12-11

`schemas\examples\campaign-2\campaign.json` es una campaña opt-in de tres
niveles. Cada escena usa `swept_bounds`, cámara horizontal con límites y
`appearance: "jelly"` (antes `"sponge"`; ver la sección siguiente); no se añade a la galería ni sustituye la campaña
existente. Ejecuta la campaña con `--campaign
schemas\examples\campaign-2\campaign.json`. Las rutas de prueba usan controles
fijos, verifican estados finitos y que una partida idle o sin la habilidad
requerida no gane en 900 pasos.

La ruta de la pared también se reprodujo en `PhysicalScene`, con caja y
esponja en paralelo (la prueba sustituye `jelly` por `sponge` y `box`): ambas ganaron en el paso 458 con los mismos estados
físicos en cada paso. En una escena Vulkan separada, `frame_capture` a
256 píxeles de lado máximo contó 32 filas con píxeles lila en reposo y
15 con `squeeze`, sin diferencias físicas respecto a la caja. La captura
guiada verifica un salto, su fase aérea, el aterrizaje y la compresión.
Windows 11 Pro 10.0.26300, RTX 4090, NVIDIA 621.47, debug MSVC 1.99.1;
base `a8cf69c` más cambios locales. No equivale a jugar la campaña por
teclado ni mide rendimiento.

```powershell
New-Item -ItemType Directory -Force target\traces
$env:FLEX_SPONGE_RECORD = 'target\traces\sponge-vulkan-nuevo.png'
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --test live_capture sponge_changes_paused_vulkan_pixels_without_changing_physics -- --ignored --nocapture
ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=codec_name,width,height,nb_read_frames $env:FLEX_SPONGE_RECORD
```

La grabación no sobrescribe: elige un nombre nuevo. Se toman 67 fotogramas
a 640×360, uno cada dos pasos de física. La prueba funciona también sin
`FLEX_SPONGE_RECORD`, sin guardar archivos.

Comando comprobado: `cargo +1.99.1-x86_64-pc-windows-msvc test --locked
--manifest-path crates\scene\Cargo.toml --test campaign_2 -- --nocapture`.
Toolchain Rust 1.99.1 (`58cf8f9c3`), Windows 11 Pro 10.0.26300, Ryzen 9 5950X;
perfil test (debug), sin GPU. Base `81287ff1396b46faf3d7bdfeeb4767946e71f10c`
más cambios locales; Rapier `3406750a38286a0d3c7d0f4be2f9d53153e81d90`
con `friction-harness\solver-final.patch`.

| Nivel | Mecánica requerida | Victoria | Saltos | Habilidades al ganar | Caja pesada X |
|---|---|---:|---:|---|---:|
| 1 | Aplastarse para pasar el túnel | Paso 342 | 0 | squeeze | — |
| 2 | Adherirse y saltar desde la pared | Paso 458 | 5 | squeeze, stick | — |
| 3 | Empujar la caja pesada bajo el techo y usarla como escalón | Paso 532 | 4 | squeeze, stick, heavy | 18,750 m |

La ruta nivel 3 deja la caja más allá de X=17 m; retirar `heavy` del inicio y
de su recogida impide ganar en el límite de 900 pasos. También fallan las rutas
idle y las rutas sin la habilidad principal de cada nivel. Son rutas
headless deterministas, no evidencia de control humano ni de que el nivel
resulte divertido. La cámara y el blob tienen pruebas de lógica/unidad, pero
la apariencia, las animaciones de habilidades, el teclado y los límites
visuales de cámara no se han aceptado en una sesión Vulkan. El APNG guionizado
de esta campaña sigue pendiente.

La tabla anterior es de la apariencia `sponge` (física idéntica a la caja).
Con `jelly`, la piel aplica fuerzas reales al núcleo y las mismas rutas ganan
en los pasos **342, 514 y 529** (nivel 2: 6 saltos; nivel 3: caja en
X=18,750 m).

#### Nivel 4 (`melt` y rejillas permeables) — 2026-12-12

`schemas\examples\campaign-2\campaign.json` añade un cuarto nivel
(`level-4.scene.json`, «La rejilla fluida») que comienza con `squeeze`, `stick`
y `heavy`, concede el pickup `melt` y combina una pared de rejilla vertical
(`permeable: true`), una caja de 40 kg apoyada sobre una rejilla de suelo
(`permeable: true`) que debe empujarse con `heavy` antes de licuarse y caer a
la planta inferior, una rendija sólida de 0,38 m (bloquea `squeeze` de 0,5 m)
y una pared final para escalar con `stick`.

- En `campaign_2`, el nivel 4 gana en el **paso 678** (4 saltos, las cuatro
  habilidades concedidas, `heavy_box` empujada a X=17,226 m) y no gana en
  espera (`idle`) ni al retirar `melt`, `heavy` o `stick`. Los niveles 1–3
  conservan sus victorias en **342, 514 y 529** pasos.
- En live Vulkan (RTX 4090, `--scene schemas\examples\campaign-2\level-4.scene.json`,
  `sim_step(2)` por pipe), el nivel 4 alcanzó la meta en el paso **682**
  (`heavy_box` en X=17,306 m) y quedó grabado en
  `docs\album\2026-12-12-melt-grates-level-4.png` (354 fotogramas a 640×360).
- Límite observado durante la prueba live: al retroceder sólido (sin `melt`)
  sobre una unión enrasada entre una plataforma sólida y una rejilla de suelo
  (`x = 14,4`), el colisionador sólido del jugador y las partículas pueden
  engancharse en el borde si no se mantiene `melt` al cruzar la junta; activar
  `melt` antes de retroceder sobre la rejilla evita el enganche porque el
  jugador licuado ignora `GRATE_GROUP`. La aceptación humana por teclado de los
  cuatro niveles sigue pendiente.

### Piel Rapier (`jelly`) — 2026-12-11

`appearance: "jelly"` activa `ControllerSpec::soft_body`
(`flex_physics::SoftBodySpec`, módulo `crates\physics\src\soft_body.rs`).
La caja del jugador conserva su collider, el controlador, `grounded`,
`squeeze`, `stick` y `heavy`. Alrededor, Rapier simula 20 bolas dinámicas
(radio 0,06 m, 5 g, Z y rotaciones bloqueadas, CCD):

- Cada bola está unida al núcleo por una junta genérica con motores X/Y
  `ForceBased` (4 N/m, 0,03 N·s/m) hacia un punto de una superelipse dentro
  de la caja, y a su vecina por un `SpringJoint` (1,5 N/m). Con `squeeze`, los
  anclajes se escalan a las semiextensiones actuales.
- Las bolas chocan con suelo, plataformas, mallas y otras cajas, pero no con
  el núcleo ni entre sí (grupo de colisión 32). La sonda de expansión de
  `squeeze` ignora ese grupo.
- **Líquido**: mientras `Abilities::melt` está concedida y `ControlInput::melt`
  está activo (tecla F, `melt` en `sim_control`), el controlador licúa también
  al jugador rígido (`melt_height_scale` 0,25; `melt_speed_scale` 0,65;
  `melt_mass_scale` 0,1; sin salto, `stick` ni `heavy` e ignorando rejillas
  `permeable`) y las partículas pasan a fase líquida: anclaje débil al pie de
  la caja con 0,015 N/m, sin muelles vecinos, colisiones entre partículas con
  fricción 0,02, paso libre por rejillas y fuerza hacia la velocidad objetivo
  del controlador cuando hay entrada horizontal. Al soltar F, el núcleo espera
  a tener hueco libre (incluidas rejillas) antes de re-solidificarse, y cada
  partícula rezagada mantiene el paso libre a través de rejillas hasta
  acercarse a su punto de reposo fuera de ellas.
- `Simulation::soft_body_state()` y `sim_state.soft_body` exponen posiciones,
  posiciones previas, velocidades, puntos de reposo y contacto por partícula.
  `PhysicalScene::poses` construye la malla desde esas posiciones
  interpoladas: contorno inflado en elástico y una gota por partícula en
  líquido. El render no escribe en la física.

Medidas (`cargo +1.99.1-x86_64-pc-windows-msvc test --locked
--manifest-path crates\physics\Cargo.toml --test soft_body -- --nocapture`,
60 Hz, iteraciones de solver por defecto, núcleo 0,6×1,0 m):

| Ensayo | Resultado |
|---|---|
| Caída desde Y=2,5 m | Primer contacto en el paso 39; altura de la piel 1,000 → 0,753 m (−25 %) en los 30 pasos siguientes; 0,988 m a los 240 pasos |
| Contacto con el suelo | Penetración máxima de partículas 5,42 mm; 3 partículas apoyadas en reposo; `grounded` sigue activo |
| Licuado 150 pasos | 0,600×0,988 m → charco 1,125×0,239 m; penetración 0,15 mm |
| Líquido con `move_x=1` 60 pasos | Núcleo +4,649 m; centroide del charco a 0,013 m del núcleo |
| Recomposición 120 pasos | 0,600×0,988 m; error máximo respecto al reposo 12,5 mm |
| Túnel con `squeeze` (techo a 0,96 m) | Cruza hasta X=11,99 m; partícula más alta 0,52 m; vuelve a expandirse |
| Repetición y `reset` | Trazas idénticas en dos simulaciones y tras `reset` |

Vulkan (`jelly_skin_lands_and_melts_in_vulkan_from_rapier_particles`,
`frame_capture` a 256 px): 36 filas verdes en reposo, 27 en el aplastamiento
tras aterrizar y 13 filas azules con 44 columnas en el charco (22 en
reposo); la caja sin piel no pinta verde. Con `FLEX_JELLY_RECORD` graba 228
fotogramas a 640×360: caída, carrera, salto, licuado, flujo y recomposición
([álbum](../../docs/album/README.md)).

```powershell
New-Item -ItemType Directory -Force target\traces
$env:FLEX_JELLY_RECORD = 'target\traces\jelly-nuevo.png'
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --test live_capture jelly_skin_lands_and_melts_in_vulkan_from_rapier_particles -- --ignored --nocapture
```

Windows 11 Pro 10.0.26300, RTX 4090, NVIDIA 621.47, debug MSVC 1.99.1; base
`a8cf69c` más cambios locales; Rapier `3406750a` con el parche del fork.

Límites: la piel es una capa 2D en el plano XY (la profundidad Z del render
es un inflado visual); el líquido es un conjunto de bolas con cohesión, no
SPH ni un fluido general; la caja sigue decidiendo gameplay y las partículas
que queden atrapadas tras una pared solo vuelven por sus juntas. Las masas son
pequeñas pero no nulas: la piel cambia la trayectoria del núcleo (véanse los
pasos de victoria). No se ha aceptado por teclado ni medido rendimiento.

### Nivel jugable: medidas headless — 2026-11-29

Base `d3f78b3c3b0a23c8b703f746c6228219941ae625` más los cambios
de escena de TASK-028 de esta revisión; perfil `test` (debug), sin features
adicionales. Toolchain `+1.99.1-x86_64-pc-windows-msvc` (rustc
`58cf8f9c3`), Windows 11 Pro `10.0.26300`, Ryzen 9 5950X.
Rapier `3406750a38286a0d3c7d0f4be2f9d53153e81d90` con
`friction-harness/solver-final.patch`; huella del diff local
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06` (`git diff --binary HEAD |
git hash-object --stdin`). Sin GPU. Comandos:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml -- --nocapture
cargo +1.99.1-x86_64-pc-windows-msvc check --locked --all-targets --manifest-path crates\agent\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc check --locked --all-targets
```

`prototype-level` usa semilla 0, gravedad -9.81 m/s², pasos de 1/60 s,
dos cajas y cuatro plataformas, con superficies a Y=0, 1, 2 y 3 m.
La plataforma `step_two` tiene restitución 0.7 y se dibuja naranja; las
demás plataformas conservan su color morado. La prueba headless comprueba
un máximo de velocidad ascendente de 2.460685 m/s al dejar caer al jugador
sobre ella.
El suelo central solo cubre X=[-1, 1]; los huecos permiten caer bajo
`kill_y=-3`. El inicio y la meta, incluidos los semiextensos del jugador,
quedan dentro de la cámara fija de 1280×720: X≈[-7.11, 7.11], Y=[-2, 6].

La secuencia usa índices de paso desde cero: `move_x=1` en [30, 78),
[110, 155) y desde 180; cero en los demás. `jump=true` únicamente en
48, 115 y 180. **Alcanza `Won` tras 233 pasos (3.8833 s), con tres
saltos**, en el centro [5.66347, 4.0204597, 0] m. El último salto se
aplica al aterrizar en la plataforma rebotadora. La meta se alcanza
en el aire: es una región, no exige aterrizar. Se comprueba el encuadre
de la caja del jugador tras cada paso hasta ganar. La velocidad lineal
máxima muestreada de ambas cajas es 7.444939 m/s (límite ≤50);
Z absoluto máximo 0 m (límite ≤1 mm), todos los estados finitos y sin
fallos físicos. El control sigue interactuando con la caja empujable.

En otro mundo recién construido, sin controles, permanece `Playing`
en los 600 pasos (10 s). El ensayo de galería mide un solape AABB
respecto a Y=0 de 0.042826 mm y velocidad máxima 0.000071 m/s en ese
reposo; no son mediciones de contactos de las plataformas. Caminar a
la izquierda sin saltar produce `Lost` tras 66 pasos (1.1 s).
Las 14 pruebas del crate pasan, incluidos esquema, compatibilidad,
referencias, límites y fronteras de gameplay. Una ejecución por ensayo;
no se midieron precisión de contactos durante los saltos, coste CPU/GPU,
facilidad de control humano, otras relaciones de aspecto ni estabilidad
prolongada. Los tests de gameplay no sustituyen la validación visual del host.

### Validación del rebote (TASK-032, 2026-11-29)

Comando reproducible:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml --test scene prototype_bounce_pad_rebounds_the_player -- --nocapture
```

En una ejecución (`debug`, features por defecto), se construyó
`prototype-level` con `step_two` a restitución 0.7; el jugador se colocó en
[1, 5, 0] m, con control neutral, gravedad -9.81 m/s² y pasos de 1/60 s.
Durante 120 pasos (2 s), la mayor componente vertical ascendente fue
2.460685 m/s; el test también confirma que no apareció un fallo físico.
La prueba de ruta usa saltos en los pasos 48, 115 y 180: alcanza `Won` tras
233 pasos y el test MCP confirma replay exacto. Es una muestra por ensayo;
no mide fuerza de contacto, latencia, ni rendimiento GPU, y el recorrido live
Vulkan no se volvió a probar después de añadir el pad.

Procedencia: base `ae904ab81236e2b6b60f95e1db63d2f819feba7b` más los cambios
TASK-032 del árbol de trabajo; `rustc 1.99.1` (`58cf8f9c3`),
`x86_64-pc-windows-msvc`. Windows 11 Pro 10.0.26300, AMD Ryzen 9 5950X,
NVIDIA GeForce RTX 4090, driver 32.0.16.2140. Rapier está en
`3406750a38286a0d3c7d0f4be2f9d53153e81d90`; la huella
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06` corresponde a
`git diff --binary HEAD | git hash-object --stdin` del fork parcheado.

### Limitación de bloqueos y uniones

La física documenta que las uniones entre cajas con el bloqueo Z por
defecto divergen (medido hasta 1.466 m y 345 m/s). El formato no lo
rechaza para conservar los valores por defecto de la física, pero una cadena
estable debe desbloquear la traslación Z y bloquear solo la rotación X/Y,
como hace `two-link-chain.scene.json`. La prueba del crate solo comprueba 60
pasos sin fallo en ese ejemplo; la estabilidad medida de la cadena está en
`crates/physics/tests/joints.rs`.

## Errores y límites

`flex_scene::parse` devuelve `Scene` o una lista de `SceneError` con
`code`, `path` (JSON Pointer) y `message` (en inglés, para máquinas).

| Código | Significado |
|---|---|
| `too_large` | Más de 1 MiB. |
| `invalid_json` | JSON mal formado, tipo incorrecto o campo desconocido; se informa solo, con línea y columna. |
| `unsupported_format`, `unsupported_version` | Cabecera distinta de `flex-scene` v1. |
| `invalid_value` | Valor fuera de rango, no finito o no representable en f32, o campo obligatorio ausente. |
| `invalid_id`, `reserved_id`, `duplicate_id` | Identificador inválido, `world` o repetido. |
| `unknown_body`, `self_joint` | Referencia a un cuerpo inexistente o unión de un cuerpo consigo mismo. |
| `limit_exceeded` | Más de 1000 cuerpos, 1000 uniones, 1000 plataformas, 1000 mallas o 16 modelos distintos. |
| `model_unavailable` | Ruta de modelo no válida, o host sin cargador de modelos (`parse`, MCP, galería). |
| `invalid_model` | El modelo no se puede importar, no tiene el objeto pedido o la malla no es válida. |
| `physics_rejected` | `Scene::build` falló al crear la simulación. |

Los errores semánticos se acumulan (hasta 100) en orden de documento. El
esquema y el parser coinciden en estructura y rangos; los ids duplicados,
las referencias desconocidas, las uniones a sí mismas y el desbordamiento de
f32 solo los detecta el parser.

## Uso

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\scene\Cargo.toml -- validate schemas\examples\two-link-chain.scene.json
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml
```

`validate` resuelve los modelos respecto al directorio del archivo e imprime
`{"valid":true,"name":...,"bodies":n,"joints":m,...}` con el número de
`meshes` estáticas (salida 0) o `{"valid":false,"errors":[...]}` (salida 1); un error de uso o de
lectura sale con 2. Las pruebas validan los ejemplos con el esquema
(`jsonschema` fijado como dependencia de desarrollo) y el parser.

El esquema y los ejemplos se publican como recursos MCP
(`flex://schemas/scene`, `flex://scenes/examples/{id}`) y `sim_load_scene`
carga escenas headless o live, con los límites y restricciones de modelos
descritos en [`crates/agent/README.md`](../agent/README.md#escenas-declarativas-sim_load_scene-ag-24).
La aplicación admite `--scene PATH` y `--watch-scene` opt-in, con sustitución
transaccional documentada arriba; la galería del inspector es finita y explícita.

### Modelos de Blender: medidas — 2026-11-29

Base `ae904ab81236e2b6b60f95e1db63d2f819feba7b` más los cambios de mallas de
esta revisión; perfil `test` (debug), Windows 11 Pro, Ryzen 9 5950X, Rapier
`3406750a…` con `friction-harness/solver-final.patch`. Sin GPU salvo la
captura live.

El recurso `schemas/examples/models/blender-demo.glb` (4568 bytes) lo genera
Blender 5.3.0 con
`blender --background --factory-startup --python schemas\examples\models\blender-demo.py -- schemas\examples\models`:
`Rock` (icosfera de radio 0.4, origen en el centro) y `Valley` (prisma
cerrado de 8 × 2 m, fondo a 0.25 m entre x = ±1.2 y bordes a 1.45 m).

- `crates\physics\tests\mesh.rs`: una pirámide convexa reposa con
  `bottom_y = -0.000066`; una caja en un valle trimesh cóncavo queda en
  x = 0.000000, `bottom_y = 1.197154` (no atraviesa ni se convierte en
  envolvente convexa).
- `blender_example_loads_each_model_once_and_settles_in_the_valley` (600
  pasos): la roca queda en x = -2.9973, `bottom_y = 0.994795` sobre la
  ladera izquierda, `min_bottom_y = 0.994795`, |x| máx. 3.0014, velocidad
  0.0000. Con la versión anterior del valle (tres caras abiertas) rodaba
  hasta x = -0.8436, `bottom_y = 0.009933`; ambas medidas se conservan.
- Captura live (`--scene` + `--agent-pipe`, `frame_capture` 256 px, Vulkan):
  valle, roca y caja visibles y en reposo sobre las laderas. Con el valle
  abierto la malla no se veía, porque la cámara lateral ortográfica ve sus
  caras de canto.

Límites de aquella medición: solo envolvente convexa para cuerpos; se usaron
normales planas sin materiales ni texturas. No se midió rendimiento con
mallas grandes ni se implementó animación.

### Assets Poly Haven: medidas — 2026-11-30

Base `354d6308b35b2a7007b0e90ec3bd0c5d706695d0` más los cambios sin confirmar
de TASK-034. Windows 11 Pro `10.0.26300`, Ryzen 9 5950X; toolchain
`+1.99.1-x86_64-pc-windows-msvc` (rustc `58cf8f9c3`), perfil debug, sin features
adicionales para las pruebas de escena. Rapier
`3406750a38286a0d3c7d0f4be2f9d53153e81d90` más el parche local, huella de
`git diff --binary HEAD | git hash-object --stdin`:
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`.

Los recursos de `schemas\examples\models\polyhaven` son
[CC0](https://polyhaven.com/license), incluidos los JPEG a 1k. Cada directorio
contiene el glTF original, buffers,
texturas, `model.gltf` centrado en su AABB y `provenance.json` con autores,
URL, fecha, dimensiones y checksums. Los 21 archivos suman 4.955.941 bytes.
No se ejecutó Blender: el glTF oficial también se puede importar desde su
interfaz. Comandos desde la raíz; las salidas deben ser directorios nuevos:

```powershell
& .\.github\skills\flex-polyhaven-import\scripts\import-polyhaven.ps1 -Asset rubber_duck_toy -OutputDirectory schemas\examples\models\polyhaven\player -Size 0.8,0.8,0.6 -YawDegrees 90
& .\.github\skills\flex-polyhaven-import\scripts\import-polyhaven.ps1 -Asset wooden_crate_02 -OutputDirectory schemas\examples\models\polyhaven\obstacle -Size 0.9,0.65,0.6 -YawDegrees 90
& .\.github\skills\flex-polyhaven-import\scripts\import-polyhaven.ps1 -Asset wooden_cutting_board -OutputDirectory schemas\examples\models\polyhaven\platform -Size 2.4,0.25,1.2
& .\.github\skills\flex-polyhaven-import\scripts\test-import-polyhaven.ps1
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\scene\Cargo.toml -- validate schemas\examples\polyhaven.scene.json
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml --test scene polyhaven_assets -- --nocapture
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --manifest-path crates\scene\Cargo.toml --all-targets -- -D warnings
```

| Recurso | Vértices | Triángulos | Dimensiones X/Y/Z (m) |
|---|---:|---:|---|
| [Rubber Duck Toy](https://polyhaven.com/a/rubber_duck_toy) | 2489 | 4288 | 0,8 / 0,8 / 0,6 |
| [Wooden Crate 02](https://polyhaven.com/a/wooden_crate_02), cuerpo y tapa fusionados | 3719 | 5176 | 0,9 / 0,65 / 0,6 |
| [Wooden Cutting Board](https://polyhaven.com/a/wooden_cutting_board) | 2299 | 3520 | 2,4 / 0,25 / 1,2 |

El validador devuelve `valid:true`, dos cuerpos, dos mallas estáticas y cero
uniones. La regresión verifica dimensiones y centrado con tolerancia de
0,00001 m y carga cada uno de los tres modelos una sola vez. Las 19 pruebas
de escena pasan; clippy sin warnings. La prueba offline cubre jerarquía,
normalización, preservación de materiales/texturas, hashes, errores de red,
integridad, rutas inseguras, compresión no soportada y rechazo de sobrescritura.

En 600 pasos de 1/60 s, gravedad -9,81 m/s², semilla predeterminada 0, entrada
neutra y dos cuerpos inicialmente en Y=1,5 m, CCD activo: velocidad máxima
4,905006 m/s, Z absoluto máximo 0 m, estados finitos y ningún fallo.
**La penetración transitoria máxima es 56,359082 mm**, tanto en la AABB como
en los vértices transformados: supera los 5 mm de TEST-004. El ensayo previo
sin CCD dio el mismo máximo. Una variante con centros iniciales Y=0,41 m
(pato) e Y=0,335 m (caja) todavía dio 7,398223 mm; no se conserva como escena
final ni se usa para ocultar el límite. La prueba certifica importación e
invariantes acotadas, no precisión de contactos ni una ruta jugable.
No se cambió la física para este hito.
Estos valores corresponden a la configuración original; los sondeos posteriores
se documentan en la sección siguiente.

Captura real de la escena en Vulkan, NVIDIA GeForce RTX 4090, driver
`32.0.16.2140` (NVIDIA 621.40), 1280×720:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene schemas\examples\polyhaven.scene.json --agent-pipe flex-polyhaven-66b9d18c
```

Mediante `flex-mcp --agent-pipe flex-polyhaven-66b9d18c`: `sim_pause(true)`,
`sim_reset`, `frame_screenshot` a
`docs\album\2026-11-30-task-034-polyhaven.png`. La captura está pausada en el
paso 0 y no cambia `sim_state`; `ffprobe` confirma PNG de 1280×720. La
aplicación se cerró al terminar. Véase el [álbum](../../docs/album/README.md).
Se observan geometría y colores de diagnóstico, no materiales/texturas.
No se midió rendimiento GPU, aceptación del recorrido ni estabilidad prolongada.

### Investigación del impacto Poly Haven — 2026-11-30

Ensayos headless sobre la base `c5b4349f3f65686aa482587fb6fe235de00de3c7`
con instrumentación temporal, perfil `test` sin features adicionales,
Windows 11 Pro `10.0.26300`, Ryzen 9 5950X y toolchain
`+1.99.1-x86_64-pc-windows-msvc` (rustc `58cf8f9c3`). Rapier parte de
`3406750a38286a0d3c7d0f4be2f9d53153e81d90` con el parche local; la huella
de `git diff --binary HEAD | git hash-object --stdin` es
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. No se utilizó GPU.

El parche opt-in [`polyhaven-impact-diagnostics.patch`](polyhaven-impact-diagnostics.patch)
conserva la instrumentación, la aserción roja de 5 mm y las variantes de
diagnóstico; no modifica el comportamiento normal mientras no se aplique.
SHA-256 del parche:
`fdb86880ac8e7c4290419577718be0f26b5a1dc45254a14959e66087e1e6332c`.
El parche no incluye líneas de contexto; aplícalo solo sobre la revisión
indicada, con los dos archivos afectados sin modificaciones y el parche
copiado desde esta revisión. `.gitattributes` conserva sus finales LF para que
se aplique en Windows. Desde la raíz:

```powershell
git apply --unidiff-zero --check crates\scene\polyhaven-impact-diagnostics.patch
git apply --unidiff-zero crates\scene\polyhaven-impact-diagnostics.patch
Remove-Item Env:FLEX_DIAG_CASES,Env:FLEX_DIAG_GLOBAL_PREDICTION,Env:FLEX_DIAG_SOFT_CCD_PREDICTION,Env:FLEX_DIAG_CONTACT_SKIN,Env:FLEX_DIAG_STATIC_HZ,Env:FLEX_DIAG_STATIC_DAMPING,Env:FLEX_DIAG_PGS,Env:FLEX_DIAG_WARMSTART -ErrorAction SilentlyContinue
$env:FLEX_DIAG_CCD_TRACE = '1'
cargo +1.99.1-x86_64-pc-windows-msvc test --locked -j 1 --manifest-path crates\scene\Cargo.toml --test scene polyhaven_assets -- --nocapture
Remove-Item Env:FLEX_DIAG_CCD_TRACE
cargo +1.99.1-x86_64-pc-windows-msvc test --locked -j 1 --manifest-path crates\scene\Cargo.toml --test scene debug_polyhaven_minimize -- --ignored --nocapture
$env:FLEX_DIAG_SOFT_CCD_PREDICTION = '0.1'
cargo +1.99.1-x86_64-pc-windows-msvc test --locked -j 1 --manifest-path crates\scene\Cargo.toml --test scene polyhaven_assets -- --nocapture
$env:FLEX_DIAG_STATIC_HZ = '240'
cargo +1.99.1-x86_64-pc-windows-msvc test --locked -j 1 --manifest-path crates\scene\Cargo.toml --test scene polyhaven_assets -- --nocapture
Remove-Item Env:FLEX_DIAG_STATIC_HZ
Remove-Item Env:FLEX_DIAG_SOFT_CCD_PREDICTION
```

La aserción falla con los valores originales y también con solo soft CCD;
la combinación con 240 Hz pasó dos veces. Para este último sondeo se ejecutó
dos veces el binario generado
`crates\scene\target\debug\deps\scene-74309a9bff669986.exe` con el test
`polyhaven_assets_are_centered_scaled_and_load_as_a_scene --exact --nocapture`
y ambas variables de entorno indicadas. Los comandos anteriores permiten
reproducir el experimento sin depender del nombre del binario.

| Ensayo | Máxima penetración geométrica |
|---|---:|
| Escena original, al menos dos repeticiones, 600 pasos a 1/60 s | 56,359082 mm |
| Caja convexa y suelo, sin pato ni plataformas | 56,359082 mm (paso 30) |
| Pato convexo y suelo, sin caja ni plataformas | 50,802201 mm (paso 29) |
| Caja y suelo, `ccd: false` | 56,359082 mm |
| Caja y suelo, 128 iteraciones del solver | 51,598161 mm |
| Caja y suelo, masa 0,01 kg | 56,359082 mm |
| Cuboide con la misma AABB que la caja | 56,359142 mm (AABB) |
| Caja y suelo, 1200 pasos a 1/120 s | 50,134424 mm |
| Caja y suelo, 2400 pasos a 1/240 s | 11,969775 mm |
| Escena original, predicción soft CCD experimental de 0,1 m en ambos cuerpos | 7,398204 mm |
| Escena original, 240 Hz en contactos estáticos sin soft CCD | 56,359082 mm |
| Escena original, soft CCD de 0,1 m y contactos estáticos a 120 Hz | 4,126908 mm |
| Escena original, soft CCD de 0,1 m y contactos estáticos a 240 Hz, dos repeticiones | 2,741128 mm |

Salvo el cuboide, se mide el mínimo Y de los vértices transformados respecto
al suelo Y=0, no solo el AABB. Los ensayos duran 10 s simulados, con semilla 0,
gravedad -9,81 m/s² y entrada neutra. En la escena original se observaron
velocidad máxima 4,905006 m/s, Z absoluto máximo 0 m y ningún estado no
finito; esto no acredita estabilidad más allá del ensayo.

En el caso mínimo de la caja, al terminar el paso 29 quedaban 24,198830 mm
hasta el suelo; en el paso 30 el cuerpo recorrió 80,557912 mm y terminó
56,359082 mm dentro del suelo, sin contacto activo reportado hasta el paso
siguiente. El margen predictivo predeterminado de Rapier es 20 mm. La
instrumentación observó `ccd_enabled=true` pero `ccd_active=false` en ambos
cuerpos durante los pasos 27–32. Esto identifica una detección tardía para
este impacto: activar `ccd` no garantiza que el barrido se active a esa
velocidad y escala. Aumentar solo las iteraciones, cambiar la masa o sustituir
la envolvente convexa por un cuboide no eliminó el exceso.

La predicción soft CCD por sí sola evita el impacto tardío pero deja un
máximo de 7,398204 mm durante el reposo. Aumentar la frecuencia de contacto
estático por sí solo no evita el impacto; combinando ambos ajustes, el máximo
medido es 2,741128 mm. No se han medido otras alturas, velocidades, escenas,
coste de detección ni estabilidad prolongada, ni se ha probado visualmente.

#### Caída live — 2026-11-30

Sobre `78d9e04` (binario debug, Vulkan), `polyhaven.scene.json` con soft CCD
de 0,1 m, contactos estáticos a 240 Hz, texturas e iluminación: tras
`sim_pause` y `sim_reset`, 10 × `sim_step(60)` sin `fault`. El
`max_penetration_m` de cada respuesta fue como máximo 2,661 mm (headless: 2,741
mm). APNG en `docs\album\2026-11-30-task-034-polyhaven-fall.png` (301
fotogramas). No se midió rendimiento.

### Corrección opt-in del impacto Poly Haven — 2026-11-30

La escena ahora especifica `static_contact_frequency_hz: 240` en el mundo y
`soft_ccd_prediction: 0.1` m en ambos cuerpos, además de conservar el CCD de
barrido. Las opciones omitidas mantienen los valores predeterminados anteriores
de la física; la frecuencia afecta a los contactos estáticos de toda la escena.
La regresión usa la escena y la implementación reales, sin el parche diagnóstico:

```powershell
$env:CARGO_TARGET_DIR = (Resolve-Path 'crates\scene\target').Path
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --offline -j 1 --manifest-path crates\scene\Cargo.toml --test scene polyhaven_assets -- --nocapture
```

En 600 pasos a 1/60 s, con gravedad -9,81 m/s², semilla 0, control neutro y
los cuerpos en Y=1,5 m, el máximo fue **2,741128 mm** tanto para los vértices
transformados como para el solape AABB con Y=0, por debajo de los 5 mm de
TEST-004. La velocidad máxima fue 4,741505 m/s y el |Z| máximo 0,000000063 m;
no hubo estados no finitos ni fallos físicos. El test también verifica esos
límites y la carga y construcción de la escena.

Procedencia: base `c5b4349f3f65686aa482587fb6fe235de00de3c7` más estos cambios,
perfil `test` sin features adicionales, el mismo equipo, toolchain y fork
parcheado indicados en la investigación anterior. La huella
`ebc1a1e42a2247cfc5ec860ab60d665bb1b1925b` corresponde a
`git diff --binary HEAD -- crates\physics\src\lib.rs crates\scene\src\lib.rs crates\scene\tests\scene.rs schemas\scene.schema.json schemas\examples\polyhaven.scene.json | git hash-object --stdin`
tras formatear el código. Los ajustes no garantizan precisión en otras alturas,
velocidades, escenas o duraciones; no se ha medido su coste ni validado el
resultado visual.

### Variantes Poly Haven con oclusión ARM

Los `model.gltf` preparados y sus `provenance.json` se conservan sin cambios.
Los glTF originales asignan el JPEG ARM a metallic-roughness, pero no declaran
`occlusionTexture`; glTF no permite asumir que R sea oclusión. Las variantes
`model-lit.gltf` añaden esa referencia explícitamente al mismo índice de
textura, sin modificar geometría, imágenes ni archivos originales. La escena
`polyhaven.scene.json` usa las variantes y añade `lighting` opt-in.

| Recurso | SHA-256 de `model.gltf` | SHA-256 de `model-lit.gltf` |
|---|---|---|
| player | `7bb92ca74a7d749c488aa712f0e772bb78f02039a71df0c1f997ff60041e6a97` | `b8c655fc3c96d39baee1f5ca41c3dbebacd7d4da19b944a29607f5709f9456cb` |
| obstacle | `c6d6d25c6f5d1936e065c42cdb2cf387429a396c5dfa26b96499f3b7e8c385de` | `38e57e1bb480e80168dc4a22d89e6301e91e223036e10813510f27db40b68ef0` |
| platform | `adcc42dde271b81733ab69e72070b87a6d60e5a891d49cb185e15b9bf59cca7a` | `2fdf1abbfe435fd2f93c52eac0a865858b1984f2e066a85ea307636184fc6fed` |

Para reproducir las variantes con Node desde la raíz en una copia que aún no
las contenga (el comando rechaza sobrescrituras):

```powershell
@'
const fs = require('fs'), path = require('path');
const root = path.join('schemas','examples','models','polyhaven');
const assets = ['player','obstacle','platform'];
for (const name of assets) {
  const target = path.join(root, name, 'model-lit.gltf');
  if (fs.existsSync(target)) throw new Error(`Already exists: ${target}`);
}
for (const name of assets) {
  const dir = path.join(root, name);
  const doc = JSON.parse(fs.readFileSync(path.join(dir, 'model.gltf'), 'utf8').replace(/^\uFEFF/, ''));
  for (const material of doc.materials) {
    const ref = material.pbrMetallicRoughness?.metallicRoughnessTexture;
    const uri = ref && doc.images[doc.textures[ref.index].source]?.uri;
    if (!uri || !/_arm_.*\.(jpg|png)$/i.test(uri) || material.occlusionTexture)
      throw new Error(`Unexpected material: ${name}`);
    material.occlusionTexture = {...ref};
  }
  fs.writeFileSync(path.join(dir, 'model-lit.gltf'), JSON.stringify(doc, null, 2) + '\n', {flag: 'wx'});
}
'@ | node -
```

### Showcase de hito (TASK-039, 2026-11-30)

`schemas\examples\showcase.scene.json` combina cuatro modelos glTF (jugador,
caja, tabla estática y roca), dos bisagras revolutas, controles del jugador,
una plataforma con restitución y una meta. Se carga solo mediante la ruta
explícita `--scene`; no forma parte de la galería incorporada ni se carga por
defecto. La prueba `crates\scene\tests\showcase.rs` usa los modelos desde el
disco, simula la ruta del jugador y verifica que los cuerpos dinámicos
permanezcan dentro del encuadre y sin estados inválidos.

Validación y reproducción headless:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\scene\Cargo.toml -- validate schemas\examples\showcase.scene.json
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml --test showcase -- --nocapture
```

La validación informa `valid:true`, cinco cuerpos, dos uniones y una malla
estática. En una ejecución `test` (debug), ruta fijada por el test, el jugador
alcanza `Won` tras 236 pasos (3,933 s), con tres saltos y centro
[5,644995, 3,774397, 0] m. La velocidad máxima de los cuerpos dinámicos es
7,685357 m/s; el |Z| absoluto máximo es 0,000000134 m. La prueba del brazo
articulado, durante 600 pasos (10 s) sin entrada, mide para `arm_lower` un
rango X de -6,4997 a -3,5000 m. Pasaron ambas pruebas.

El máximo de `-bottom_y` respecto al plano Y=0 durante la ruta fue 36,181 mm.
Es una estimación AABB que no comprueba la huella del suelo ni mide contactos,
y supera el límite de 5 mm de TEST-004; el showcase no es evidencia de
aceptación de precisión.
El ensayo es headless y no mide render, materiales, rendimiento CPU/GPU,
control humano ni estabilidad prolongada.

Procedencia: base `cd36c9e331efb1089c66ee01d97e600870631e64` más los cambios
locales del showcase (escena y prueba sin seguimiento al validar); `rustc
1.99.1` (`58cf8f9c3`), Windows 11 Pro `10.0.26300`, AMD Ryzen 9 5950X.
Rapier `3406750a38286a0d3c7d0f4be2f9d53153e81d90`, parche local con huella
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. El proceso Vulkan real, con
NVIDIA GeForce RTX 4090 y driver NVIDIA 621.40, recorrió 236 pasos (3,933 s),
alcanzó el centro de meta y registró tres saltos sin fallo físico. La captura
APNG [del recorrido](../../docs/album/2026-11-30-task-039-showcase-route.png)
se hizo con `frame_record`, `every_steps=2` y `max_side=640`; `ffprobe`
confirma 119 fotogramas de 640×360. Muestra geometría y colores de diagnóstico,
no materiales ni texturas. Estado en el [álbum](../../docs/album/README.md).
