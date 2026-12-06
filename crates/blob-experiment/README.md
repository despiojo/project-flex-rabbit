# Blob mediante muelles (Approach B, TASK-020–022)

Experimento headless aislado; no reemplaza el cuerpo del jugador ni modifica
el arranque, el controlador, las escenas o las herramientas del motor.
Pregunta: ¿un nucleo con un anillo de cuerpos unidos por muelles permite
desplazamiento, salto, compresion y apoyo deformable sin perder estabilidad?

## Escenario y supuestos

- Nucleo esferico de radio 0.18 m y masa 0.5 kg; 8 o 12 bolas perifericas
  de radio 0.12 m repartiendo otros 0.5 kg. Anillo de radio 0.8 m:
  ancho y alto geometricos de reposo 1.84 m.
- Muelles `SpringJoint` del fork local, del nucleo a cada bola y entre
  vecinos. Rigideces 40 y 120 N/m; amortiguamiento 4 N s/m, modelo de fuerza.
  `squeeze` reduce **ambas** familias de longitudes a 0.6 de su valor
  original; no mueve posiciones ni reduce radios.
- Traslacion Z y todas las rotaciones bloqueadas. Friccion 0.7, CCD activo,
  sin dormir. Sin autocolisiones: todos los cuerpos colisionan solamente con
  el entorno. Esto permite solapamientos entre bolas; no representa fluido
  ni conserva volumen y no prueba una superficie continua impermeable.
- Fuerza horizontal por cuerpo proporcional a su masa: objetivo ±3 m/s,
  respuesta 8/s, aceleracion limitada a ±20 m/s². Al soltar se frena hacia
  cero (no es distancia de rodadura libre). Salto por flanco de pulsacion:
  impulso equivalente a +5 m/s sobre **todos** los cuerpos, solo con apoyo
  de alguna bola periferica. Normal hacia arriba ≥0.7 y separacion ≤2 mm,
  usando los contactos del paso anterior. No hay salto por apoyo del nucleo.
- No hay aleatoriedad: semilla no aplicable; mismo orden de creacion e inputs.
  Timestep 1/60 s, gravedad predeterminada de `PhysicsWorld` del fork:
  (0, -9.81, 0) m/s².

Cada una de las cuatro configuraciones se mide en **cuatro mundos nuevos**,
cada uno durante 3.600 pasos (60 s); 16 ensayos, 57.600 pasos en total.
El paso inicial observado para trazas es el estado de construccion, antes
de gravedad. Los intervalos siguientes usan indices de input desde cero.

| Ensayo | Guion |
|---|---|
| Locomocion | Reposo 0–179; derecha 180–359; freno 360–479; izquierda 480–659; reposo; salto en 720. Repite derecha 1800–1979, izquierda 2100–2279 y salto 2400. Compresion 1800–2399. |
| Hueco sin compresion | Techo entre X=2 y X=4; abertura vertical de 1.288 m (0.7 del ancho de reposo). Reposo 0–179, derecha 180–1199 o hasta que todo el blob cruce, despues freno. |
| Hueco con compresion | Mismo mundo y guion, compresion desde el primer input hasta el ultimo. |
| Borde de escalon | Escalon X=0–2, altura 0.5 m. Nucleo inicialmente X=-0.08, Y=1.9; sin input, cae sobre el borde. Evalua los ultimos 600 pasos. |

El hueco es un tunel **bajo**: compara su altura con el ancho/alto de reposo
del anillo circular. No es un ensayo de paso por una ranura lateral vertical.
El freno tras el primer cruce es una decision determinista basada en el estado
observado, y mantiene el resultado cerca del tunel para el visor lateral.

## Metricas, unidades y limites

El CSV guarda una fila por ensayo, sin inferir resultados de otros mundos.
Campos no aplicables o no alcanzados quedan vacios; `gap_crossed=false` es
una observacion negativa, no un error. El sample 1 es el primer paso completado.

- `max_stretch_error`, `mean_stretch_error`: `abs(distancia(rim,nucleo) /
  longitud_radial_activa - 1)`, sin unidades; maximo sobre bolas y tiempo,
  media sobre todas las bolas y pasos. Incluye compresion y expansion;
  no mide estiramiento de los muelles entre vecinos.
- `max_abs_z_m`: maxima deriva absoluta Z de todos los cuerpos del blob.
- `speed_right_mps`, `speed_left_mps`: velocidad horizontal media entre
  cuerpos, maxima en la primera fase de cada direccion (izquierda como
  magnitud positiva). No es media ponderada por masa.
- `stopping_distance_m`: desplazamiento absoluto del nucleo desde el inicio
  del primer freno hasta que **cada** cuerpo tiene |Vx|≤0.05 m/s, antes de
  iniciar la fase izquierda. Si no frena en ese intervalo, queda vacio.
- `jump_count`, `jump_apex_m`: saltos realmente aceptados; mayor altura del
  nucleo sobre su altura previa al impulso hasta recuperar apoyo descendiendo.
  Un input de salto rechazado no produce una altura ficticia.
- `gap_crossed`: todos los cuerpos, incluidos sus radios, pasan completamente
  X=4. No basta que cruce el nucleo. Sample del primer cruce.
- `edge_drape_fraction`: fraccion de los ultimos 600 pasos con periferia en
  ambos lados del borde, contacto de apoyo periferico a ambos lados y altura
  media derecha al menos 0.1 m mayor. `edge_height_difference_m`: diferencia
  media solo en samples con bolas a ambos lados. `edge_final_speed_mps`:
  maxima velocidad total de una bola al terminar. Es un indicador geometrico
  de caida sobre el borde, no una evaluacion visual ni de superficie continua.
- `physics_mean_us`, `physics_p95_us`: reloj monotono alrededor de
  `PhysicsWorld::step()` exclusivamente, sin control, validacion, observacion,
  serializacion ni E/S. Incluye los primeros pasos: no hay calentamiento
  excluido. Una muestra por paso; p95 por rango mas cercano. No mide GPU
  ni el coste total de un frame y depende del hardware/carga concurrente.
- `controlled_mean_us`, `controlled_p95_us`: reloj alrededor del paso
  completo del experimento: control, consultas de apoyo, actualizacion de
  muelles, solver y validacion finita/cuarentena. Excluye calculo de metricas,
  observer de traza y E/S. Misma muestra/p95 que el solver. Tampoco mide GPU.

Cada paso comprueba posiciones, rotaciones y velocidades finitas y cuarentena
vacia, antes y despues de avanzar. Un fallo detiene ese ensayo y queda
registrado con su sample; el ejecutable termina con codigo no cero si hubo
ensayos invalidos. El mundo bloquea avances posteriores hasta reconstruirlo.

Gate **experimental**, no gate del motor: error radial maximo ≤2.0 durante
todo el ensayo (incluye contraccion: se acepta hasta 3× la longitud activa).
La seleccion exige cuatro ensayos completos y acotados por configuracion.
Ranking: numero de comportamientos observados (derecha/izquierda ≥1 m/s,
freno alcanzado, salto ≥0.2 m, hueco comprimido cruzado, drape ≥0.5 con
velocidad final ≤0.1 m/s); despues menor error maximo, menor numero de bolas
y menor rigidez. Los tiempos no deciden el ganador. El hueco sin compresion
es el control y no aporta puntos: puede cruzar por deformacion pasiva.
Incluso el mejor candidato no autoriza integracion; hacen falta mas ensayos.

## Reproduccion y exportacion

Desde la raiz, cuando el coordinador disponga de turno exclusivo:

```powershell
& .\.github\skills\motor-flex\scripts\prepare-rapier.ps1
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\blob-experiment\Cargo.toml -j 1
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --manifest-path crates\blob-experiment\Cargo.toml --all-targets -j 1 -- -D warnings
# El binario no crea directorios: sin target\ falla al guardar.
New-Item -ItemType Directory -Force target | Out-Null
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked --manifest-path crates\blob-experiment\Cargo.toml -j 1 -- target\blob-AAAA-MM-DD-run-NN.csv target\blob-AAAA-MM-DD-run-NN.trace.json
```

El `Cargo.lock` se derivo sin Cargo del de `crates\deformables`, cuyo
manifiesto declara exactamente la misma dependencia (`rapier3d` del fork, sin
features): el grafo resuelto es identico y solo cambia el nombre del paquete
raiz, reubicado en su orden alfabetico. Si `--locked` lo rechazara, el fallo
es del lock y no del experimento: regenerarlo con
`cargo +1.99.1-x86_64-pc-windows-msvc generate-lockfile --manifest-path crates\blob-experiment\Cargo.toml`
y versionar el resultado.

Ambas rutas deben ser nuevas y distintas. Se usa `create_new` y se sincroniza
cada archivo; nunca se sobrescribe. Un error de E/S puede dejar un archivo
parcial: conservarlo como fallo y usar nombres nuevos. El CSV se guarda aunque
no exista candidato acotado; en ese caso no se genera una traza.

La traza `flex-trace` v1 reproduce el **ensayo de hueco comprimido** de la
configuracion seleccionada, repetido y comprobado contra el resultado medido.
Incluye 3.601 frames (estado inicial y cada paso), plataformas, circulos de
las bolas y segmentos de los muelles. Los circulos representan radios reales,
no cajas fisicas. Se respetan los limites del visor (64 MiB, 20.000 frames).
El soporte de exportacion no modifica el visor del motor.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene schemas\examples\trace-replay.scene.json --trace target\blob-2026-12-06-run-02.trace.json --agent-pipe flex-blob-replay
```

Este ultimo comando requiere Vulkan/escritorio. Captura y album corresponden
al coordinador, con etiqueta **replay de datos headless**, no simulacion live.
No se ha creado ni modificado ningun archivo del album en esta entrega.

## Registro 2026-12-06: implementacion, medicion pendiente

Base de codigo: `81287ff1396b46faf3d7bdfeeb4767946e71f10c`, con los archivos
nuevos de este workspace aun sin commit. No se ha usado Cargo, build, Clippy,
GPU ni escritorio: el coordinador reserva la validacion secuencial.
El fork local se preparo con `prepare-rapier.ps1` (solo git) y las APIs usadas
(`PhysicsWorld`, `SpringJointBuilder`, `set_motor_position`, `quarantine`,
`contact_pairs_with`) se contrastaron con su codigo fuente; no se compilo.

**Datos observados: ninguno.** Tests escritos pero no ejecutados; no se
declara estabilidad, ausencia de cuarentena en un ensayo, velocidades, salto,
paso del hueco, drape, tiempos ni un ganador. No existe traza medida todavia.
Recomendacion provisional: **necesita mas trabajo/validacion; conservar A**.

Al ejecutar, anexar un nuevo registro sin reemplazar este: comando completo,
SHA y diff de este workspace, base y huella del fork (incluidos archivos no
versionados relevantes), lock, `rustc -Vv`, Windows/CPU, perfil release,
features predeterminadas, carga concurrente, CSV y traza exclusivos, fallos,
valores observados y recomendacion fundada. La evidencia visual y el estado
de tareas compartido se registran despues por el coordinador.

## Registro 2026-12-06: run-02 validado

Validacion ejecutada por el coordinador en turno exclusivo. Codigo: base
`81287ff1396b46faf3d7bdfeeb4767946e71f10c` mas los archivos nuevos de este
crate sin commit. `rustc 1.99.1 (58cf8f9c3)`, perfil release, features
predeterminadas, `-j 1`; Windows 11 Pro 10.0.26300, AMD Ryzen 9 5950X.
Fork Rapier: base `3406750a38286a0d3c7d0f4be2f9d53153e81d90`, hash del diff
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. El `Cargo.lock` derivado paso
`--locked` sin regenerarse.

- 12 tests, `clippy --all-targets -D warnings` y `fmt --check` pasan.
- **Run-01** calculo los 16 ensayos acotados pero fallo al guardar porque no
  existia `target\` en la raiz; no dejo archivos. El comando de reproduccion
  ahora crea el directorio primero.
- **Run-02** termino con codigo 0:
  `cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked --manifest-path crates\blob-experiment\Cargo.toml -j 1 -- target\blob-2026-12-06-run-02.csv target\blob-2026-12-06-run-02.trace.json`
- CSV (2.612 bytes, SHA256
  `F67748E943CBDE949A7E763C757605E0A2011AC3CB5A6287DF0FD6181CC74C56`): copia
  exacta versionada en [`results/2026-12-06-run-02.csv`](results/2026-12-06-run-02.csv).
- Traza (25.650.709 bytes, 3.601 frames, SHA256
  `93E09E0A5C74CCE931F49CBFE9CA0E21D140A09A658E5A51EE091AD611F5A12A`): queda
  en `target\` sin versionar por su tamano.

### Resultados observados

Los 16 ensayos (4 configuraciones × 4 ensayos) son acotados: 3.600 muestras,
0 cuarentenas y |Z| maximo 0. Estiramiento = error maximo relativo a la
longitud de reposo, rango entre ensayos.

| Bolas / k (N/m) | Estiramiento max | Velocidad der / izq (m/s) | Frenada | Saltos / apice | Hueco sin squeeze | Hueco con squeeze | Borde de 0,5 m | Paso fisico medio / p95 (µs) |
|---|---|---|---|---|---|---|---|---|
| 8 / 40 | 0,42–0,70 | 2,223 / 2,218 | 0,222 m (muestra 400) | 2 / 1,277 m | cruza (771) | cruza (316) | sin apoyo a ambos lados (drape 0; v final 0,0205 m/s) | ~14,8–15,8 / hasta 21,2 |
| **8 / 120** | 0,278–0,521 | 2,418 / 2,419 | 0,284 m (419) | 1 / 1,273 m | no cruza | cruza (309) | **drape 1,0**; desnivel 0,1145 m; v final 0,0320 m/s | 14,6–16,3 / hasta 23,3 |
| 12 / 40 | 0,33–0,67 | 2,205 / 2,204 | 0,226 m (390) | 2 / 1,273 m | no cruza | cruza (317) | sin apoyo a ambos lados (drape 0; v final 0,0646 m/s) | ~20,8–21,8 / hasta 30,1 |
| 12 / 120 | 0,232–0,504 | 2,352 / 2,344 | 0,306 m (394) | 1 / 1,266 m | no cruza | cruza (310) | sin apoyo a ambos lados (drape 0; v final 0,0518 m/s) | ~20,2–20,8 / hasta 24,0 |

Puntuacion de comportamiento: **8 / 120 = 6/6** (ganador, traza exportada);
las otras tres = 5/6, todas sin drape. Valores exactos, incluido el tiempo
del bucle controlado, en el CSV.

### Observaciones y limites

- Con 120 N/m solo se acepta 1 de los 2 saltos guionizados. El segundo
  corresponde al input 2400, inmediatamente despues de la fase de squeeze
  (1800–2399); la causa **no se ha verificado**.
- 8 / 40 cruza el hueco 0,7× incluso sin squeeze, por deformacion pasiva: el
  squeeze no es lo que discrimina con esa rigidez.
- Solo 8 / 120 cumple el indicador geometrico de apoyo sobre ambos lados del
  borde; no se ha comprobado visualmente una superficie continua.
- 12 bolas cuestan ~40 % mas por paso que 8.
- Sin autocolision entre bolas del borde ni conservacion de volumen; una sola
  maquina y un solo run medido; trayectoria guionizada, no control live.
- Captura del replay para el album: **pendiente** (requiere Vulkan/escritorio).

### Recomendacion

**Necesita mas trabajo; conservar A.** El mejor candidato (8 bolas, 120 N/m)
cumple los seis comportamientos medidos, pero los limites anteriores impiden
autorizar que sustituya el nucleo rigido de A. Siguiente paso posible:
explicar el salto perdido, anadir autocolision y repetir en otra maquina.

## Registro 2026-12-06: captura del replay

Captura real del coordinador, en turno exclusivo con Vulkan:
[`docs/album/2026-12-06-task-022-blob-spring-cluster.png`](../../docs/album/2026-12-06-task-022-blob-spring-cluster.png).
Es una **reproduccion de la traza headless** de run-02 (8 bolas, 120 N/m,
ensayo de hueco con squeeze), no una simulacion live.

- Visor: binario `60476b1` con
  `--scene schemas\examples\trace-replay.scene.json --trace target\blob-2026-12-06-run-02.trace.json`;
  traza generada por el codigo de `a2042e4`.
- `frame_record` con `every_steps` 4 y `max_side` 640; pasos 0–3600 con
  60 × `sim_step(60)`.
- APNG de 7.407.405 bytes, 901 fotogramas, 640×360 y 60,07 s, confirmado con
  `ffprobe`. Revisados los fotogramas 20 y 85: bolas y muelles antes y
  despues del tunel.
- GPU NVIDIA RTX 4090, driver 32.0.16.2147, Windows 10.0.26300.

La captura no cambia los resultados ni la recomendacion del registro de
run-02: **necesita mas trabajo; conservar A**.
