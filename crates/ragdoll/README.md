# Experimento aislado: ragdoll 3D

Es una evaluación opcional y sin renderizado, independiente del motor y de la
aceptación de la base rígida. La base rígida ya supera TEST-003 y TEST-004 en
los escenarios y umbrales documentados en el plan. Este experimento no amplía
esa evidencia: no demuestra estabilidad general ni aceptación visual completa.

## Reproducción

Desde la raíz del repositorio, con el fork corregido disponible en
`third_party\rapier`:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --manifest-path crates\ragdoll\Cargo.toml --locked
cargo +1.99.1-x86_64-pc-windows-msvc run --manifest-path crates\ragdoll\Cargo.toml --locked --quiet
```

La dependencia es la ruta local del fork, no la versión publicada. Se incluye
el `Cargo.lock` del experimento; no fija el contenido de esa ruta. Las medidas
siguientes corresponden al fork con HEAD
`3406750a38286a0d3c7d0f4be2f9d53153e81d90` y al diff de sus tres archivos de
fricción identificado por `git -C third_party\rapier diff -- src/dynamics/solver/contact_constraint | git hash-object --stdin`:
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. Si cambia el fork hay que repetir
las mediciones. Perfil `dev` en Windows MSVC, Rust 1.99.1, feature
`enhanced-determinism`, sin feature `parallel`; no se ha probado identidad
entre plataformas, compiladores, perfiles o versiones.

## Primer escenario: bisagras

Seis cuboides dinámicos (torso, dos muslos, dos espinillas y un brazo),
suelo fijo, gravedad `(0, -9.81, 0)`, 1.200 pasos de 1/60 s y semilla 24301.
La semilla determina un pequeño impulso inicial acotado en X y Z aplicado al
torso. La simulación es tridimensional y no bloquea la traslación Z ni las
rotaciones absolutas. Para simplificar, las piezas no colisionan entre sí,
pero sí con el suelo.

Cinco articulaciones **impulse revolute** unen las piezas; el eje libre local
de ambos cuerpos es Z, con límites ±0,8 rad en caderas y ±1 rad en rodillas
y hombro. Las restricciones del solver usan su eje angular interno `AngX`
para ese eje de bisagra. Los motores de posición usan rigidez 20,
amortiguación 4 y par máximo 8 N·m; no se escriben transformaciones de cuerpos
durante la simulación. Cuatro motores mantienen ángulo relativo cero; el
hombro sigue objetivos 0, +0,65, −0,45 y 0 rad (respectivamente pasos con
índice desde cero 0–179, 180–359, 360–419 y 420 en adelante). Son objetivos
de resorte-amortiguador, no posiciones impuestas ni garantía de seguimiento.

- **Postura:** se probó una postura articular neutra, pero el muñeco cae; no
  se ha demostrado una postura erguida estable.
- **Alcance, retroceso y retorno:** se probó la respuesta angular del hombro
  a esa secuencia. No hay un objetivo espacial de mano, fuerza externa de
  retroceso, ni recuperación del equilibrio o de la postura de pie.
- **Equilibrio y aterrizaje:** en este primer escenario no se evaluaron control de equilibrio ni
  objetivos adaptados al contacto/aterrizaje. La caída inicial no demuestra
  un aterrizaje controlado. En este escenario tampoco se evaluaron articulaciones esféricas,
  locomoción, expresividad visual ni ajuste sistemático de parámetros.

### Resultados observados

En el escenario anterior, sin cuarentenas ni estados no finitos, la velocidad
lineal máxima fue 3,534144 m/s. Dos ejecuciones dieron deriva máxima entre
posiciones finales correspondientes **0 m** y estados finales numéricamente
iguales; la prueba compara además posición, cuaternión y velocidades de cada
cuerpo en cada paso. Esto solo evidencia repetición para esta configuración.

El máximo `|z|` de los centros fue **0,784223 m**, el máximo `|x|`
**1,035779 m** y el máximo `|x − x inicial|` **1,028545 m**. La profundidad
no está restringida y la deriva es considerable, no una validación 2.5D.
Los máximos por componente del vector de rotación principal absoluto fueron
X 1,683660, Y 1,394078 y Z 1,893245 rad; son componentes acopladas de
axis-angle, no ángulos independientes de Euler, y pueden ocurrir en cuerpos
y momentos distintos. El torso terminó en `(-0,047295, 0,099860, 0,750992)` m,
caído sobre el suelo. Las muestras del ángulo relativo de hombro en los
pasos 180/360/420/600/1200 fueron aproximadamente
`0,2108 / 0,5667 / -0,6220 / -0,1372 / -0,0056` rad; incluyen sobrepaso.
No se han medido penetración, fuerzas de contacto o estabilidad a largo plazo.

Cada paso comprueba cuarentena y estado finito, velocidad lineal ≤50 m/s y
angular ≤100 rad/s. Ante una violación se detiene y exige `reset`: este
reconstruye todo el mundo y repite la semilla, sin corregir la simulación
mediante teletransportes. La prueba inyecta NaN en velocidad, verifica la
detención y reconstrucción; otra compara la ejecución tras reset. Estos límites
son guardas diagnósticas, no criterios de aceptación física generales.

## Segundo escenario: hombro esférico y objetivos 3D

Se conservan los seis cuerpos, suelo, gravedad, parámetros, semilla, duración
y filtros de colisión anteriores. Las cuatro articulaciones de las piernas
siguen siendo bisagras Z; el hombro ahora es **impulse spherical**, con marcos
locales de orientación identidad explícita en ambos cuerpos y motores/limites
en AngX, AngY y AngZ. Cada eje tiene límites configurados ±0,8 rad, rigidez
20, amortiguación 4 y par máximo 8 N·m. La orientación y el desplazamiento
globales no se bloquean. Los límites son restricciones del solver, no una
garantía de cada componente del vector de rotación acoplado.

El programa ejecuta el escenario con estos controles, otro con todos ellos
desactivados (pero con motores articulares neutros), otra ejecución controlada
sin impulso de retroceso y otras tres que desactivan individualmente el
alcance, el aterrizaje o el equilibrio:

- **Equilibrio:** PD de orientación absoluta del torso hacia +Y; par externo
  `(8 × (arriba × Y) − 2 × velocidad angular)` limitado a 5 N·m de norma,
  aplicado en cada paso. No es un controlador biomecánico: utiliza un par
  externo sin reacción y no considera el centro de presión ni el apoyo. La
  dirección arriba no fija el yaw; solo se amortigua su velocidad angular.
- **Aterrizaje:** al detectar por primera vez contacto activo del suelo con
  una espinilla, durante los siguientes 30 pasos los motores apuntan caderas
  a −0,15 y rodillas a +0,35 rad; después vuelven a cero. La detección usa
  los contactos calculados en el paso anterior: pueden ser predictivos y no
  prueban que se haya medido una fuerza de impacto.
- **Alcance:** al iniciar el paso de índice 180 se fija un punto del mundo
  inicialmente a `(0,54, 0,30, 0,12)` en coordenadas del torso. Se convierte
  la dirección hombro-punto a objetivos Y/Z de la esférica, cada uno limitado
  a ±0,7 rad hasta completar el paso 360; X apunta a cero. Se mide distancia
  desde el extremo del brazo a ese punto fijo, no una mano articulada.
- **Retroceso y recuperación:** se aplica al brazo el impulso
  `(−0,6, 0, 0,15)` N·s al iniciar el paso 361, también en el control sin
  controladores. En el caso controlado, durante 60 pasos el objetivo Z es
  −0,35 rad, seguido de una vuelta a cero; el PD de torso continúa. La variante
  sin impulso mantiene exactamente la misma secuencia de objetivos.

Todos los objetivos cambian motores o fuerzas; no se sobrescriben posiciones
ni rotaciones físicas. En el control sin controladores se calcula el punto
del alcance para medirlo, pero no se aplica el objetivo. Como cada ejecución
lo fija a partir de su propia postura al paso 180, sus puntos difieren: no
debe interpretarse la comparación de distancias como un ensayo controlado
con un mismo objetivo espacial. La ejecución sin alcance mantiene idénticos
equilibrio y aterrizaje y difiere solo en el objetivo de alcance; parte
del mismo estado en el paso 180 y usa exactamente el mismo punto. La
comparación global también cambia simultáneamente equilibrio, aterrizaje y
alcance; las otras variantes aíslan cada control, pero siguen siendo un solo
escenario y no demuestran robustez general.

### Mediciones observadas

Mismo fork, toolchain y perfil indicados arriba. Con controladores activos,
dos ejecuciones de 1.200 pasos tienen deriva máxima final **0 m**; las pruebas
comparan todos los estados en cada paso y el informe completo tras reset.
También se verificó la repetición del control sin controladores. Ningún paso
de ambas ejecuciones disparó las guardas de velocidad/estado o cuarentena.
Esto es estabilidad numérica observada durante 20 s, no estabilidad postural
ni validación general.

| Medida | Controladores activos | Desactivados |
|---|---:|---:|
| Máximo `|z|` de centros | 0,572995 m | 0,838608 m |
| Máximo `|x − x inicial|` | 2,252260 m | 0,990919 m |
| Máximo vector de rotación absoluto X/Y/Z (rad) | 1,473233 / 1,447594 / 2,377925 | 1,598681 / 1,286935 / 1,694942 |
| Velocidad lineal / angular máxima | 3,414797 m/s / 16,588089 rad/s | 3,359296 m/s / 16,615616 rad/s |
| Penetración máxima estimada / separación máxima de anclas | 0,003891 m / 0,024512 m | 0,000967 m / 0,023113 m |

La penetración se estima geométricamente frente al plano superior del suelo
a partir de los cuboides y sus orientaciones; no mide fuerzas. La separación
de anclas y todos los máximos son sobre cuerpos/articulaciones y pasos, no
necesariamente simultáneos. El vector de rotación es axis-angle, no Euler.
La deriva fuera del plano sigue siendo grande y el desplazamiento lateral
aumenta en la ejecución controlada.

El primer contacto activo apareció en el paso 19, con velocidad Y previa
del **torso** de −2,897120 m/s en el caso controlado; se enviaron 30 pasos de
objetivos de aterrizaje. El producto `arriba_torso · Y` fue 0,999962 al
contacto, 0,715768 treinta pasos después y aproximadamente 0 en el paso
180; el torso terminó caído, a Y = 0,169914 m. No se demostró equilibrio,
aterrizaje controlado ni recuperación de pie. El par máximo medido fue
5,000001 N·m (redondeo `f32`), y el objetivo angular absoluto máximo
0,385158 rad.

En la variante sin objetivo de aterrizaje, idéntica hasta el contacto,
el producto vertical del torso en el paso 49 fue 0,691160 frente a 0,715768;
sus alturas fueron 1,023962 frente a 1,003261 m. Esto evidencia un cambio,
no una mejora concluyente del aterrizaje. Sin PD de equilibrio el producto fue
0,356380 en el paso 49 y 0,000680 en el 180; con PD, 0,715768 y 0,000086.
Ambos parten del mismo estado y acaban caídos; se mantienen los objetivos de
aterrizaje en ambas variantes.

El error de alcance controlado pasó de 0,480226 a 0,447111 m; sin el objetivo
de alcance fue 0,446740 m al final, desde el mismo estado y punto iniciales.
El objetivo cambió el movimiento, pero no mejoró ese error final ni alcanzó
el punto. Tras el impulso, la velocidad del brazo en el
paso 361 fue 0,325333 m/s frente a 0,041064 m/s en la variante idéntica sin
impulso; ambos estados eran iguales antes del impulso. En el paso 600 la
velocidad fue 0,026226 frente a 0,012693 m/s, sin que eso demuestre recuperación
de postura. Una prueba verifica que el impulso cambia la velocidad, que los
objetivos pasan por sus fases y que se mantiene su acotación.

En el segundo escenario quedaron sin evaluar objetivos de pie realistas con
fuerzas internas, contacto de pie completo, detección anticipada de aterrizaje,
caídas variadas, optimización de ganancias, alcance con codo/mano, cargas
distintas, mallas, auto-colisión, percepción visual y estabilidad prolongada
o multiplataforma.

## Ensayo de ajuste del hombro — 2026-11-30

Se evalúa si variar sistemáticamente la elasticidad del hombro reduce el error
de alcance sin disparar las guardas del escenario esférico. No se presupone que
la configuración con menor error sea estable en otros escenarios ni que el
resultado sea expresivo visualmente.

El diseño fija de antemano una cuadrícula de rigidez `10, 20, 40` y
amortiguación `2, 4, 8` para los tres motores de la esférica, manteniendo el
límite de 8 N·m por eje y el modelo de motor predeterminado de Rapier,
`AccelerationBased`. Las piernas y el PD externo del torso conservan sus
parámetros anteriores. Se ejecutan las semillas 24301, 24302 y 24303, con el
mismo escenario 3D y un paso fijo de 1/60 s durante 600 pasos. Hasta el paso
180 todas las variantes usan la configuración original `(20, 4)`; después
aplican el par de ganancias candidato.

Por cada candidato y semilla se compara el alcance activo con un control sin
objetivo de alcance, partiendo ambos del mismo estado al paso 180 y usando el
mismo punto fijo. Un tercer caso conserva el alcance, pero omite el impulso de
retroceso; su estado coincide con el activo hasta el paso 360. Se mide el
error de la punta del brazo al inicio y al final del alcance, la respuesta al
impulso en el paso 361, la orientación relativa del hombro y la velocidad
del brazo en el paso 600. Entre los pasos 421 y 600 se mide el pico de ángulo
relativo y el fin de la primera ventana de 30 pasos consecutivos con ángulo
≤0,1 rad y velocidad angular relativa ≤0,1 rad/s. Ese instante no garantiza
que el brazo permanezca después en la ventana ni que el cuerpo se levante.
También se registra la altura del punto fijo con respecto al suelo y los
máximos de velocidad, deriva Z, penetración geométrica y separación de
anclas. Los controles mantienen las demás fuerzas y objetivos; el control sin
impulso conserva también el objetivo angular de retroceso.

El criterio de comparación es la media del error final de alcance en las tres
semillas, acompañada por el error del control emparejado. Para este ensayo se
considera alcanzado un punto si la punta queda a 0,05 m o menos al paso 360;
no es un umbral de aceptación del motor. El estado no finito, la cuarentena o
las velocidades superiores a 50 m/s lineales o 100 rad/s angulares detienen la
ejecución y requieren reconstruir el mundo con `reset`.

Para repetir el barrido opt-in:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run -j 1 --locked --manifest-path crates\ragdoll\Cargo.toml --quiet -- --shoulder-sweep
```

Para el álbum, `--shoulder-sweep-trace PATH` escribe (sin sobrescribir) una
traza `flex-trace` de la ejecución con alcance e impulso de `run_trial`, semilla
24301, para los nueve pares de ganancias en una rejilla 3×3 (columnas de
rigidez, filas de amortiguación), 601 fotogramas. Solo lee `state()`; una
prueba comprueba que tras 600 pasos el estado coincide con el del calendario
de `run_trial`. La aplicación la reproduce con `--trace` (ver
`crates\agent\README.md`); es una reproducción, no una simulación live:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run -j 1 --locked --manifest-path crates\ragdoll\Cargo.toml --quiet -- --shoulder-sweep-trace target\traces\task-018-shoulder-sweep.trace.json
```

La salida CSV contiene una fila por par de ganancias y semilla: 27 filas,
cada una calculada a partir de las tres ejecuciones emparejadas. El ángulo del
hombro es la norma de su vector de rotación relativo, no un ángulo de Euler.
La diferencia de velocidad tras el impulso es la norma de la diferencia entre
los vectores de velocidad del brazo. Los máximos de cada fila incluyen las
tres ejecuciones hasta el paso 600. El reset conserva las ganancias elegidas,
reconstruye los cuerpos y aplica de nuevo la configuración base durante los
primeros 180 pasos; no mueve cuerpos directamente para recuperarlos.

### Resultados observados

Se ejecutaron dos barridos completos de 81 simulaciones cada uno: nueve pares
de ganancias, tres semillas y tres variantes emparejadas, de 600 pasos cada
una. Los CSV originales fueron idénticos, con SHA-256
`bf116489652e553b6bdf9dc667859aa6a93416d38fb3775918e20510cb7cc417`.
Los 27 registros de un barrido se conservan en
[`2026-11-30-shoulder-sweep.csv`](2026-11-30-shoulder-sweep.csv).
Esto demuestra repetición de estas mediciones en este entorno, no identidad
entre plataformas ni en configuraciones diferentes.

Código `a6d4b1eeec7651fe3143fba70624c48dbb854ba3`, árbol limpio durante los
ensayos, Windows 11 Pro 10.0.26300, AMD Ryzen 9 5950X, Rust 1.99.1
`x86_64-pc-windows-msvc`, perfil `dev`, `enhanced-determinism` sin
`parallel`. El fork usó la base y el diff de fricción indicados en
*Reproducción*. Las 14 pruebas del crate pasaron con
`cargo +1.99.1-x86_64-pc-windows-msvc test -j 1 --locked --manifest-path crates\ragdoll\Cargo.toml -- --test-threads=1`.

| Rigidez / amortiguación | Error final medio activo (m) | Error final medio control (m) |
|---|---:|---:|
| 10 / 2 | 0,392187 | 0,392536 |
| 10 / 4 | 0,392258 | 0,391938 |
| 10 / 8 | 0,384444 | 0,384478 |
| 20 / 2 | 0,361432 | 0,360122 |
| 20 / 4 | 0,377559 | 0,376597 |
| 20 / 8 | 0,384054 | 0,383774 |
| 40 / 2 | 0,371060 | 0,371496 |
| 40 / 4 | 0,370919 | 0,371782 |
| 40 / 8 | 0,377734 | 0,378714 |

El menor error medio activo fue `20 / 2`, pero su control emparejado obtuvo
0,360122 m frente a 0,361432 m: el cambio de ganancias por sí solo no demuestra
que el objetivo de alcance mejore la respuesta. En los 27 pares
semilla-ganancias el objetivo mejoró el error en 12 y lo empeoró en 15; la
diferencia activo menos control estuvo entre −0,003404 y +0,003836 m. Ningún
caso activo alcanzó el umbral de 0,05 m: los errores finales variaron entre
0,227170 y 0,476754 m.

Los errores iniciales fueron 0,480226, 0,223927 y 0,485468 m para las semillas
24301, 24302 y 24303. Las alturas de sus respectivos puntos fijos fueron
0,710043, **−0,058275** y 0,710082 m: para la segunda semilla el punto quedó
por debajo del plano superior del suelo. La postura al fijarlo depende de la
caída inicial, por lo que este barrido no aísla el alcance de las condiciones
de contacto ni evalúa objetivos siempre alcanzables.

Ninguna de las 27 variantes activas ni sus 27 controles sin impulso completó
la ventana de recuperación definida antes del paso 600. En el caso activo el
ángulo relativo del hombro al paso 600 estuvo entre 0,808477 y 1,133163 rad;
el producto vertical del torso estuvo entre −0,000045 y 0,445270, con altura
entre 0,169883 y 0,293068 m: en ese paso el torso seguía inclinado. Para `20 / 2`
y semilla 24301, la diferencia de velocidad del brazo justo después del
impulso fue 0,255278 m/s y el ángulo final fue 1,096693 rad frente a
1,081100 rad sin impulso: esta comparación no demuestra recuperación.

Ninguna simulación disparó cuarentena o guardas de estado y velocidad. Los
máximos sobre las tres variantes de cada fila y todos los pasos fueron
3,487044 m/s lineales, 21,775208 rad/s angulares, 0,597087 m en `|z|`,
0,009381 m de penetración geométrica estimada y 0,038053 m de separación de
anclas. El máximo de par externo de equilibrio fue 5,000001 N·m por redondeo
`f32`, y el mayor objetivo angular absoluto 0,394321 rad. La penetración
supera 5 mm en este ensayo aislado; estos valores no son una aceptación de
TEST-004 ni prueban estabilidad general. Siguen pendientes objetivos con
apoyos y alcance físicamente viables, recuperación postural, más condiciones
de carga y contacto y evaluación visual de la expresividad.

## Ensayo de alcance con el torso fijo

El barrido anterior no separa el controlador de alcance de la caída inicial.
Este ensayo fija el torso erguido desde la construcción, sin imponer
transformaciones durante la simulación. Se conservan la gravedad, el suelo,
las articulaciones y los segmentos dinámicos; no se aplican el impulso
inicial, el PD del torso, los objetivos de aterrizaje ni el retroceso. Se usa
la semilla 24301 como identificador de la configuración, sin perturbación
aleatoria en esta variante.

Se comparan dos ejecuciones de 360 pasos a 1/60 s: alcance activo y motores
neutros. Tras 180 pasos de estabilización, ambas deben compartir el mismo
estado y error inicial. En ambas se fija el mismo punto del mundo, sobre el
suelo, a 0,46 m del ancla del hombro (distancia del ancla a la punta del
brazo), con objetivos locales Y = +0,25 y Z = +0,45 rad según la convención
del controlador. Solo el caso activo aplica los objetivos de alcance durante
los 180 pasos restantes. Se mantienen la rigidez 20, el amortiguamiento 4,
el par máximo de 8 N·m por eje y los objetivos limitados a ±0,7 rad.

La salida compara los errores iniciales y finales y la diferencia final
activo menos neutro. El criterio del ensayo es un error activo de ≤0,05 m
al paso 360 y menor que el del control. Un alcance fallido se informa sin
invalidar la ejecución; una cuarentena, estado no finito o velocidad superior
a 50 m/s o 100 rad/s sí la detiene. Se informan por variante los máximos
de velocidad, penetración geométrica, separación de anclas y `|z|` de los
centros sobre todos los cuerpos y pasos. El ensayo no evalúa postura libre,
equilibrio, aterrizaje, recuperación ni expresividad.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test -j 1 --locked --manifest-path crates\ragdoll\Cargo.toml -- --test-threads=1
cargo +1.99.1-x86_64-pc-windows-msvc run -j 1 --locked --manifest-path crates\ragdoll\Cargo.toml --quiet -- --supported-reach
```

### Resultados observados — 2026-12-06

Una ejecución del par activo/neutro (dos simulaciones de 360 pasos, 6 s
cada una) terminó con código 0 y `reach criterion met=false`. El punto
mundial fue `(0,57132906, 1,993864, -0,11380582)` m. El alcance no cumplió
el umbral de 0,05 m ni mejoró al control:

| Medida | Alcance activo | Motores neutros |
|---|---:|---:|
| Error inicial de la punta (m) | 0,542129 | 0,542129 |
| Error final de la punta (m) | 0,542471 | 0,542129 |
| Máximo `|z|` de centros (m) | 0,007774 | 0 |
| Penetración geométrica máxima frente al suelo (m) | 0 | 0 |
| Separación máxima de anclas (m) | 0,000305 | 0,000305 |
| Velocidad lineal máxima (m/s) | 1,293641 | 1,293641 |
| Velocidad angular máxima (rad/s) | 5,615180 | 5,615180 |

La diferencia final activo menos neutro fue **+0,000342 m**: el error
empeoró ligeramente. Ninguna de estas dos simulaciones disparó las guardas
de estado, cuarentena o velocidad. Fijar el torso eliminó la caída como
factor, pero no validó el alcance. No se ha diagnosticado la causa de esta
respuesta ni medido recuperación, equilibrio, fuerzas de contacto o
expresividad; no se ajustaron ganancias ni umbrales tras el resultado.
TASK-018 y TASK-020 siguen parciales.

Procedencia: base `81287ff1396b46faf3d7bdfeeb4767946e71f10c` más cambios
locales sin confirmar del ensayo; Rust 1.99.1 (`58cf8f9c3`),
`x86_64-pc-windows-msvc`, Windows 11 Pro 10.0.26300 y AMD Ryzen 9 5950X.
Perfil `dev`, feature `enhanced-determinism`, sin `parallel`. Rapier:
base `3406750a38286a0d3c7d0f4be2f9d53153e81d90` y huella del diff de
fricción `20b183b1edfa643ef73a43d3eee29fcb5c0eac06`, con el procedimiento
de *Reproducción*. No se midió repetición del informe en ejecuciones
independientes ni identidad entre plataformas.

Pasaron 17 pruebas y Clippy con advertencias tratadas como errores:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test -j 1 --locked --manifest-path crates\ragdoll\Cargo.toml -- --test-threads=1
cargo +1.99.1-x86_64-pc-windows-msvc clippy -j 1 --locked --manifest-path crates\ragdoll\Cargo.toml --all-targets -- -D warnings
cargo +1.99.1-x86_64-pc-windows-msvc run -j 1 --locked --manifest-path crates\ragdoll\Cargo.toml --quiet -- --supported-reach
```

La evidencia visual de este ensayo queda pendiente en el
[álbum](../../docs/album/README.md); no se capturó una imagen ni vídeo.
