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

## Marcha procedimental con punto de captura — 2026-12-12

`SpatialExperiment::with_gait` (en `src\gait.rs`) reutiliza el escenario de
equilibrio asistido: el `BalanceController` gestiona la caída y el reposo
durante 240 pasos, y después `GaitController` camina hacia +X sin
fotogramas clave. En cada paso se calcula el centro de masas (COM) de los
ocho cuerpos y su punto de captura `x_cp = x_com + v_com / ω`, con
`ω = √(g / h_com)`. El pie en vuelo aterriza en
`x_cp − capture_bias + speed_gain · (v − v_objetivo)`, limitado a
[−0,15, +0,40] m respecto a su cadera, siguiendo una trayectoria suavizada
con 7 cm de elevación. Una cinemática inversa plana de dos eslabones
(0,46 + 0,46 m) convierte los objetivos del pie en vuelo y de la cadera de
apoyo en ángulos de los motores PD `ForceBased` de cadera, rodilla y
tobillo, limitados a **16, 16 y 12 N·m**. La cadera de apoyo apunta a 1,0 m
de altura y se adelanta `0,5 s · (v_objetivo − v)` (como máximo ±8 cm). Se
cambia de pie cuando el pie en vuelo recibe un impulso de contacto superior
a 0,01 N·s tras el 60 % de `step_time`, o al llegar a 2·`step_time`.

Asistencia externa durante la marcha: únicamente un par sobre el torso hacia
la orientación neutra (máximo **32 N·m**) y una fuerza en profundidad Z sobre
el torso (máximo **32 N**). No se aplican fuerzas externas en X ni en Y, de
modo que el avance procede del contacto con el suelo provocado por los
motores. Las piernas solo tienen bisagras Z: sin ese par no hay control
articular de alabeo ni de guiñada. La pelvis es el cuerpo del torso, del que
cuelgan las caderas.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\ragdoll\Cargo.toml -j 2 gait -- --nocapture
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\ragdoll\Cargo.toml -j 2 -- --gait-sweep
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\ragdoll\Cargo.toml -j 2 -- --gait-trace crates\ragdoll\target\procedural-gait.flex-trace.json
```

La [traza medida](2026-12-12-procedural-gait.flex-trace.json) es `flex-trace`
v1 con 841 fotogramas de ocho cuerpos: el estado inicial, 240 de reposo y
600 de marcha. El exportador no sobrescribe archivos existentes (devuelve un
error si el destino ya existe). Dos exportaciones coincidieron byte a byte
(SHA-256
`4066052a890272ab74b94a62232ca64c346c9092c2569420c8e8f53db34099dc`).

Medición headless sobre `6e93f4b` más los cambios de esta sección, con el
perfil `dev`, Rust 1.99.1 MSVC y el Rapier y las features indicados arriba.
Semilla 24301, suelo plano y 600 pasos de 1/60 s (10 s) tras el reposo.
Parámetros por defecto: `GaitParams::DEFAULT`.

| Métrica (600 pasos de marcha) | Valor |
|---|---|
| Avance del COM en X | **2,420 m** (0,242 m/s de media; objetivo 0,3 m/s) |
| Mínimo de `up.y` de la pelvis | 0,985 (umbral del test: 0,9) |
| Altura mínima del centro de la pelvis | 1,265 m |
| Apoyos / longitud media entre apoyos | 21 / 0,117 m |
| Máximo de \|Z\| de cualquier cuerpo | 0,0091 m |
| Pico del par del torso / de la fuerza Z | 10,14 N·m / 1,11 N |

En toda la ejecución, incluida la caída inicial de 0,34 m, se midió una
penetración en el suelo de 0,0101 m, una separación de unión de 0,0296 m y
una velocidad máxima de 2,58 m/s, alcanzada en la caída. Tras `reset()`, el
estado completo coincide paso a paso con el de una instancia nueva
(240 + 120 pasos). Las semillas 1–8 recorren entre 2,420 y 2,424 m: la
semilla solo cambia un pequeño impulso inicial que el reposo absorbe.

Límites medidos con `--gait-sweep`, variando un solo factor respecto al
valor por defecto. Se considera estable si recorre al menos 1,5 m y
mantiene `up.y ≥ 0,9` en todos los pasos.

| Factor | Estable | Falla |
|---|---|---|
| Velocidad objetivo | 0,3 m/s → 2,42 m; 0,4 m/s → 3,58 m | 0,1 y 0,2 m/s (0,50 y 1,41 m, en pie); ≥ 0,5 m/s cae (`up.y` ≈ 0,73) |
| `step_time` | 0,35–0,60 s (2,36–2,75 m) | 0,30 s cae |
| Altura de cadera de apoyo | 0,98–1,02 m | ≤ 0,96 m: las rodillas ceden y cae |
| Límite de par de cadera/rodilla | 12–20 N·m dan el mismo resultado (el límite no se alcanza) | — |
| Impulso X en el torso (paso 300 de marcha) | −6 a +4 N·s | −8 N·s (se para y cae); +6 N·s cae hacia delante |

La velocidad máxima sostenida que se ha medido es 0,358 m/s, con un objetivo
de 0,4 m/s. Por encima de ese objetivo el paso, limitado a +0,40 m y con
`step_time` fijo, no basta para capturar el COM. No se ha probado terreno
irregular, pendientes, giros ni marcha sin el par asistido del torso.

## Equilibrio asistido de pie — 2026-12-12

`SpatialExperiment::with_standing_balance` añade dos pies dinámicos con
tobillos de bisagra Z al escenario esférico. No cambia los escenarios
anteriores. El PD del torso aplica un par externo hacia la orientación
neutra (máximo **32 N·m**) y un PD de posición/velocidad aplica una fuerza
externa horizontal hacia el origen (máximo **32 N**, solo con apoyo).
Los motores PD de cadera, rodilla y tobillo se limitan a **16, 16 y
12 N·m** por articulación, respectivamente. El controlador no escribe
transformaciones ni velocidades, ni aplica una fuerza vertical de soporte.

Tras al menos seis pasos sin apoyo, el primer contacto con impulso normal
acumulado mayor que 0,01 N·s en un pie activa 30 pasos de objetivos de
flexión y extensión. Se lee el contacto del paso anterior; un vuelo corto
durante esa ventana no reinicia la flexión. La cadera y el tobillo también
ajustan sus objetivos en función de la inclinación del torso y su velocidad X.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\ragdoll\Cargo.toml -j 1 -- --nocapture
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\ragdoll\Cargo.toml -j 1 -- --balance-trace crates\ragdoll\target\standing-balance.flex-trace.json
```

La [traza medida](2026-12-12-standing-balance.flex-trace.json) es `flex-trace`
v1: 1.201 fotogramas de ocho cuerpos, con el estado inicial en el fotograma
0. El exportador no sobrescribe archivos existentes. Dos exportaciones
coincidieron byte a byte (SHA-256
`26eb5451d95bc8f28fa5be428155c71d72ec3d6ad5d798e312e35a5878a65eaa`).

Medición headless: cambios de esta sección sobre `eee35a5`, perfil `dev`,
Rust 1.99.1 MSVC, Rapier y features indicados arriba, Windows 11 Pro
26300 y Ryzen 9 5950X. Una semilla (24301), suelo plano, 1.200 pasos de
1/60 s (20 s). Tras 360 pasos, con el personaje ya de pie, se aplicó al
torso un impulso de `(3, 0, 1,5)` N·s en X/Y/Z.

| Medida | Resultado |
| --- | ---: |
| Primer apoyo con carga / duración de objetivos de aterrizaje | Paso 17 / 30 pasos |
| Altura mínima del torso durante la ventana de aterrizaje / altura final | 1,241778 / 1,307395 m |
| Desplazamiento máximo X del torso respecto al instante previo al impulso | 0,090981 m |
| Altura y verticalidad mínimas del torso tras el impulso (`arriba · Y`) | 1,302906 m / 0,999352 |
| Máximo `abs(z)` de los centros de los ocho cuerpos / límite de regresión | 0,017127 / 0,025 m |
| Fuerza y par máximos aplicados al torso por el controlador | 15,684549 N / 5,938392 N·m |
| Velocidad lineal / angular máxima de cualquier cuerpo | 2,580431 m/s / 14,190282 rad/s |
| Penetración máxima estimada de los cuboides en el suelo | 0,010113 m |
| Recuperación sostenida | Pasos 470–1.200 |

La regresión exige recuperación no más tarde del paso 600 y que se mantenga
hasta el 1.200: ambos pies con carga, torso a ≥1,14 m y verticalidad ≥0,97,
velocidad de cada cuerpo ≤0,15 m/s y velocidad angular ≤0,5 rad/s. Los
1.200 pasos terminaron sin estados no finitos ni cuarentena. El impulso
sacó al cuerpo de ese criterio, pero **no provocó una caída completa**.
El resultado no demuestra levantarse del suelo, equilibrio sin asistencia
externa, locomoción, robustez a otros impulsos, suelos o semillas, ni los
umbrales de penetración de la base rígida. No se hizo revisión visual.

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
