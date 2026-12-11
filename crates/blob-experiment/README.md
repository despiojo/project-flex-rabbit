# Experimento de blob con muelles

Este crate aislado compara un núcleo y un anillo de 8 o 12 cuerpos unidos
mediante `SpringJoint`, con el movimiento restringido al plano XY. No forma
parte del motor ni cambia su arranque, controlador o render. La pregunta es si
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
