# Experimento de blob con muelles

Este crate aislado compara un núcleo y un anillo de 8 o 12 cuerpos unidos
mediante `SpringJoint`, con el movimiento restringido al plano XY. No forma
parte del arranque predeterminado del motor. La pregunta original es si
esta alternativa física ofrece una deformación controlable y estable frente
al núcleo rígido con blob de solo render (Approach A).

## Reproducir

El experimento depende del fork local parcheado de Rapier 0.36.1. Desde la
raíz del repositorio:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\blob-experiment\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked --manifest-path crates\blob-experiment\Cargo.toml -- target\traces\blob-springs-2026-12-11.flex-trace.json
```

La segunda orden ejecuta la matriz completa y crea la traza solo si la ruta no
existe. Son 3.600 pasos de 1/60 s por ensayo. No se usa semilla aleatoria:
geometría, controles y estado inicial son fijos. Las variantes son 8/12
cuerpos periféricos y rigidez de 200/800 N/m; el amortiguamiento es
`2 * sqrt(stiffness * 0.05)`.

La ruta plana aplica objetivos X de +4 m/s, parada y -4 m/s; después salta
cuando detecta apoyo. El ensayo del hueco impulsa a 3 m/s bajo una plataforma
con 1,16 m de altura libre (0,7 veces el ancho exterior de reposo:
`2 * (0,68 + 0,15) m`); el caso con squeeze usa el 55 % de las longitudes de
reposo durante los pasos 0–1.799 y 2.400–3.599. El ensayo del escalón impulsa
a 3 m/s hacia un escalón de 0,5 m durante 160 pasos y después deja el sistema
sin impulso dirigido. Los cuerpos tienen fricción 0,7 y densidad 4 kg/m³;
el núcleo y los cuerpos periféricos tienen radios 0,22 y 0,15 m.

## Medición — 2026-12-11

Comando completo: `cargo +1.99.1-x86_64-pc-windows-msvc run --release
--locked --manifest-path crates\blob-experiment\Cargo.toml --
target\traces\blob-springs-2026-12-11.flex-trace.json`. Perfil release,
Windows 11 Pro 10.0.26300, AMD Ryzen 9 5950X, Rust 1.99.1
(`58cf8f9c3`), sin GPU en el ensayo. La base del repositorio era
`81287ff1396b46faf3d7bdfeeb4767946e71f10c`, con cambios locales sin
confirmar. Rapier `3406750a38286a0d3c7d0f4be2f9d53153e81d90`, parche
`friction-harness\solver-final.patch`, huella del diff del fork
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. SHA-256 de
`src\main.rs`: `BA3BEF1B8E3615F91459EA496F0010C9916E6D45A78D2E5B9DE189896F51090B`.

| Periféricos / rigidez | Estiramiento máx. / medio | Velocidad X máx. / mín. | Distancia al soltar | Ápice del salto | CPU µs/paso |
|---|---:|---:|---:|---:|---:|
| 8 / 200 N/m | 0,7398 / 0,6049 | 8,037 / −6,396 m/s | 0,081 m | 1,510 m | 45,47 |
| 8 / 800 N/m | 0,9719 / 0,7044 | 10,343 / −10,343 m/s | 0,118 m | 1,238 m | 32,05 |
| 12 / 200 N/m | 0,9353 / 0,6243 | 8,348 / −8,348 m/s | 0,125 m | 1,491 m | 39,27 |
| 12 / 800 N/m | 0,9775 / 0,6869 | 7,847 / −7,715 m/s | 0,156 m | 1,306 m | 43,62 |

Las cuatro variantes completaron los 3.600 pasos sin estado no finito ni
cuerpos en cuarentena. El estiramiento es el error absoluto de longitud de
cada muelle con longitud de reposo positiva, dividido por su longitud de
reposo; la tabla informa máximo y media de las muestras. La velocidad es la
del centro de masa del conjunto. La distancia al soltar es el desplazamiento
entre los pasos 120 y 240 tras retirar el objetivo horizontal. El ápice se
mide en el centro físico tras el impulso de salto. El coste es el tiempo de
CPU medido alrededor de cada `world.step`, sin construcción del mundo; es una
sola ejecución y no un benchmark comparativo.

Todos los diseños atravesaron el hueco, con y sin squeeze. Por tanto, este
obstáculo no demuestra que la compresión sea necesaria. En el escalón, las
cuatro variantes superaron el umbral de avance de X=2,3 m, pero el alcance y
la forma final del anillo no prueban un asentamiento estable ni que la
deformación sea útil. El caso 12/800 terminó en X=272,863 m con 215,175 m/s;
es una respuesta no controlada aunque no produjo cuarentena ni valores no
finitos. Las otras mediciones finales fueron:

| Periféricos / rigidez | Centro X final | Velocidad final | Rango Y de centros periféricos |
|---|---:|---:|---:|
| 8 / 200 N/m | 4,172 m | 0,524 m/s | 0,520 m |
| 8 / 800 N/m | 4,777 m | 3,186 m/s | 0,376 m |
| 12 / 200 N/m | 20,337 m | 1,158 m/s | 0,356 m |
| 12 / 800 N/m | 272,863 m | 215,175 m/s | 0,283 m |

La traza del diseño elegido (8 periféricos, 200 N/m) contiene 901 fotogramas:
el estado inicial y una muestra cada 4 pasos. El JSON `flex-trace` v1
(1.509.540 bytes) se verificó con PowerShell: 9 cuerpos por fotograma,
1.802 grupos y 8.109 segmentos de líneas, todo finito. Quedó en
`target\traces` (no versionado). No se reprodujo en una ventana ni se
capturó un APNG en esta medición.

## Conclusión y límites

Se conserva Approach A: un núcleo rígido gobierna colisiones y control, y el
blob visual sigue siendo solo de render. El ensayo B tuvo estiramientos
relativos máximos de 0,74–0,98 y el escalón mostró una respuesta extrema en
12/800; no hay evidencia suficiente de forma estable, control fino o mejora
jugable. No se midieron contactos del solver como fuerzas efectivas,
estabilidad general, otras geometrías, tasas de simulación, rendimiento GPU,
repetibilidad estadística ni aceptación visual. Estos resultados describen
solo esta matriz y estos escenarios.

## Comparación visual del aterrizaje — 2026-12-11

¿Puede una esponja recuperar la forma con un rebote legible, sin los
latigazos del integrador actual? Es un banco visual desechable: usa el
integrador, frecuencia, amortiguación y límites del eje vertical del blob
como control, pero no usa Rapier ni reproduce todas las reglas de
`BlobVisual`. El estímulo sintético es idéntico: escala objetivo `1,00`,
pulso de `0,76` durante cuatro pasos desde el paso de índice 18 y retorno a
`1,00`. Una ejecución determinista, sin aleatoriedad, 120 pasos a 60 Hz
desde reposo. El ejemplo rechaza estados no finitos y escalas fuera de
`[0,65; 1,15]`; el pie de la silueta se ancla al suelo.

```powershell
New-Item -ItemType Directory -Force target\traces
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --release --manifest-path crates\blob-experiment\Cargo.toml --example sponge_motion -- target\traces\sponge-motion.svg target\traces\sponge-motion.flex-trace.json
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene schemas\examples\trace-replay.scene.json --trace target\traces\sponge-motion.flex-trace.json
```

Los archivos de salida no se sobrescriben. Base `a8cf69c`; SHA-256 del
ejemplo medido `DA1CF9743DAF7B1B259F0F1B83FCEB101B6F547EAF9EC627037E87E2A3180367`;
Rust MSVC 1.99.1, Windows 11 Pro 10.0.26300, Ryzen 9 5950X.

| Respuesta | Escala mínima | Pico tras el pulso | Pasos hasta quedar a ±1 % | Muestras en los límites |
|---|---:|---:|---:|---:|
| Euler semiimplícito, 12 Hz, amort. 0,85 | 0,6500 | 1,1500 | No se asienta | 102 |
| Solución analítica, 12 Hz, amort. 0,85 | 0,7596 | 1,0015 | 4 | 0 |
| Esponja analítica, 5 Hz, amort. 0,48 | 0,7700 | 1,0406 | 11 | 0 |

Con los mismos parámetros de 12 Hz, resolver el oscilador analíticamente
elimina la saturación de este ensayo. La esponja añade un rebote del 4,06 %
y una silueta más redondeada en las esquinas de una superelipse. Es la
candidata para probar después en el juego, no un reemplazo integrado:
faltan saltos, paredes, túneles, interacción con la cámara y revisión del
modelo 3D. No se midieron colisiones, control ni rendimiento.

El SVG y la traza contienen 121 estados, con tres contornos cerrados de 32
segmentos por estado; se verificó la coincidencia de coordenadas.
El [APNG comparativo](../../docs/album/2026-12-11-blob-sponge-motion.png)
se rasterizó fuera del motor a partir de los primeros 120 estados del SVG
(720×300, 60 fps, `ffprobe`). No es una captura Vulkan.

## Esponja física y licuado SPH — 2026-12-11

La biblioteca nueva es otro ensayo, no una revisión de las mediciones del
anillo anterior. Pregunta: ¿puede una red de cuerpos Rapier caer, deformarse
por contacto, desplazarse, saltar y perder sus enlaces sin sustituir sus
poses por animación? La integración gráfica es explícita y opt-in; no
reemplaza el controlador rígido ni la apariencia `sponge` de la campaña.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\blob-experiment\Cargo.toml -j 1 --lib -- --nocapture
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --features physics-blob -j 1 -- --physics-blob
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --features physics-blob -j 1 -- --physics-blob --record target\traces\physical-blob.png
```

Geometría fija, sin aleatoriedad: 19 bolas de radio 0,10 m y masa 0,05 kg
en red hexagonal de paso 0,22 m, centro inicial Y=1,5 m. Suelo fijo de
24×2 m con superficie Y=0, gravedad -9,81 m/s² y paso 1/240 s. Se bloquean
Z y las rotaciones. Los pares a distancia no superior a 0,4422 m llevan
un `SpringJoint` de distancia, rigidez 80 N/m y amortiguación 2,5 N·s/m.
No se añaden muelles perpendiculares con reposo cero. Las fuerzas de control
se reinician cada tick porque Rapier las conserva: objetivo ±2,5 m/s,
ganancia 6/s y aceleración limitada a ±18 m/s². El salto aporta 4 m/s y
requiere una nueva pulsación con contacto externo activo; mantenerlo no
genera saltos al aterrizar.

Al pulsar F se retiran los enlaces sin cambiar posiciones, velocidades ni
masas. Los mismos cuerpos siguen integrados por Rapier. La presión SPH 2D
usa kernel poly6, gradiente spiky, H=0,50 m, densidad de reposo
`0,05 / (sqrt(3)/2 * 0,22²)` kg/m² y rigidez de presión 2; la viscosidad
simétrica usa coeficiente 0,15 y peso `1-r/H`. Las fuerzas de cada par son
iguales y opuestas. En líquido se desactiva el contacto bola-bola, no el del
suelo; la presión representa la compresibilidad y las muestras pueden
solaparse. La fricción de suelo pasa a 0,08 con regla de mínimo. No se
integran posiciones, proyectan penetraciones ni escalan siluetas a mano.

Los controles del laboratorio son A/D o flechas, Espacio, F, R, P y N;
B muestra u oculta los enlaces (ocultos por defecto).
El licuado es irreversible salvo reinicio y desactiva movimiento dirigido
y salto. La piel y las bolas se dibujan desde los centros físicos;
los segmentos muestran los enlaces todavía activos. El cambio de lila a
azul identifica la fase, no provoca la deformación.

### Criterios y mediciones

Ensayo de caída y reposo durante 1.440 ticks (6 s), seguido de otros
1.440 ticks de licuado. Criterios fijados en las pruebas: penetración
del suelo ≤5 mm, deriva Z ≤1 mm, velocidad <20 m/s y estados finitos sin
cuarentena en cada tick; altura mínima del impacto <95 % de la inicial;
reposo <0,05 m/s; líquido final más ancho que 1,4 veces el sólido y más
bajo que el 70 %. La penetración es `max(0, radio - min(centro_y))`,
válida aquí porque todas las muestras permanecen sobre la huella del suelo.
Ancho y alto incluyen dos radios. Los contactos contados son externos,
no pares internos duplicados.

| Medida | Observado |
|---|---:|
| Altura inicial | 0,962102 m |
| Altura mínima durante el impacto | 0,892233 m |
| Sólido tras 6 s, ancho × alto | 1,084677 × 0,950966 m |
| Velocidad máxima tras asentar | 0,003048 m/s |
| Líquido tras 6 s, ancho × alto | 1,800390 × 0,200000 m |
| Velocidad final del líquido | 0,000003 m/s |
| Penetración máxima de todo el ensayo | 2,230 mm |
| Velocidad máxima de todo el ensayo | 4,455390 m/s |
| Deriva Z máxima | 0 m |

El control negativo desactiva solo el suelo: a los 140 ticks la altura
se mantiene en 0,962103 m y el centro cae a Y=-0,172046 m. Con suelo,
la compresión transitoria supera el 5 % y el centro está en Y=0,477050 m.
No es una deformación temporizada. Otra ruta mide 1,568701 m de avance
con un segundo de entrada y frenado posterior, y un salto cuyo centro
gana 0,813245 m; al mantener Espacio aterriza y se asienta sin otro salto.
Dos mundos reconstruidos reproducen exactamente cada partícula durante
600 ticks con movimiento, salto y transición; se comprueba por separado
que eliminar enlaces conserva el estado de cada partícula. Un ensayo sin
gravedad conserva el momento lineal durante 120 ticks líquidos, con
error inferior a 1e-5 kg·m/s, sin el frenado del controlador sólido.

Procedencia: base `a8cf69c4d111a9fbb200b61ec12594e694e6a90e`, con cambios
locales sin confirmar; Rust 1.99.1 MSVC (`58cf8f9c3`), perfil test/dev,
Windows 11 Pro 10.0.26300, Ryzen 9 5950X. Rapier base
`3406750a38286a0d3c7d0f4be2f9d53153e81d90`, huella del diff
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`; sin cambios sin seguimiento
en el fork durante la medición. No son las métricas del banco visual
ni las del anillo anterior.

La biblioteca supera cinco pruebas nuevas y el ejecutable histórico conserva
su prueba anterior; clippy estricto `--all-targets` pasa en el experimento.
La raíz conserva 74 pruebas aprobadas y una ignorada con
`test --locked --features physics-blob -j 1 --bin project-flex-rabbit`;
clippy raíz `--features physics-blob --all-targets -- -D warnings` pasa.
SHA-256 de `src\lib.rs`:
`938BF33A489300C6E1205D07E757B1877B9E75746AEA2F97812BEE5E995ACC70`;
de `src\physical_playground.rs` en la raíz:
`913A1C588A1D2577D45885A5595C5C2C1C208ACB7AB10FBCFDF51D0CA14C3FBC`.

### Evidencia Vulkan

El [APNG del laboratorio](../../docs/album/2026-12-11-blob-rapier-melt.png)
se generó con el tercer comando anterior usando la ruta nueva
`target\traces\physical-blob-2026-12-11-v2.png`, y se copió al álbum
rechazando sobrescrituras. Es simulación real y render Vulkan compartido
con el motor, no replay de una traza ni animación sintetizada.
Entradas guionizadas: reposo 0–479, derecha 480–719, salto 720–743,
reposo 744–1439 y líquido 1440–2399. Son 2.400 ticks físicos (10 s),
capturados cada ocho ticks más el estado inicial: 301 fotogramas,
640×360, 30 fps, duración APNG 10,0333 s, 2.146.085 bytes.
`ffprobe -count_frames` confirmó formato y número de fotogramas. Repetir
la salida sobre el mismo archivo devolvió error y conservó su hash.

La captura final mide ancho 1,800430 m, alto 0,200000 m, penetración
0,0693 mm y deriva Z nula. Su estado físico final coincide exactamente
con la captura previa con enlaces visibles. Se usó RTX 4090, driver
NVIDIA 621.47 (`32.0.16.2147`). SHA-256 del APNG:
`896030B02468FC55E114DF293FDB6C86E131638E15BDDBE1440353DF3DB10C16`.
No se ha hecho aceptación humana por teclado ni evaluación estética.

**Límites:** es SPH débilmente compresible 2D y de baja resolución, sin
tensión superficial, conservación exacta de volumen ni reconstrucción de
superficie líquida continua. No es validación de un fluido 3D ni una
integración con las habilidades, sensores y metas de la campaña.
La estabilidad medida cubre estos escenarios y duración, no obstáculos
arbitrarios. No hay benchmark de rendimiento GPU.
