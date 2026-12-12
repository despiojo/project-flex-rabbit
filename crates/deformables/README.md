# Experimento aislado: deformables (fase 6)

No está integrado en el motor ni necesita el `Cargo.toml` de la raíz. Usa
`third_party\rapier\crates\rapier3d`, con las características predeterminadas
(sin FEM, paralelismo ni determinismo mejorado). El fork debe existir en esa
ruta. La ejecución aquí observada usó la base Rapier 0.36.1
`3406750a38286a0d3c7d0f4be2f9d53153e81d90` más el parche local de fricción;
la huella Git del diff binario en PowerShell fue
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`
(`git -C third_party\rapier diff --binary | git hash-object --stdin`). El lockfile
de este experimento fija las dependencias de Cargo, **no** el contenido mutable
del fork: si este cambia hay que repetir las pruebas.

Desde la raíz, con la caché preparada:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\deformables\Cargo.toml --offline
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked --manifest-path crates\deformables\Cargo.toml --offline
```

Sin caché, omitir `--offline`. La salida de compilación queda bajo este crate.
El ejecutable mide dos mundos por separado y después corta un tercer cuerpo;
devuelve error si detecta cuarentena, geometría inválida o estado no finito.

## Resultados y alcance

- **Partículas y celdas:** un bloque 3D de 45 partículas y celdas tetraédricas
  avanza a 1/60 s; sin collider de superficie cae a través del suelo. Con el
  collider deformable predeterminado, la malla cambia con las partículas y
  hace contacto con el suelo. Se comprueba también que los vértices reales del
  collider corresponden a los de la malla en coordenadas mundiales.
- **Clusters:** un cluster de cuatro partículas tiene un proxy rígido Rapier
  que se desplaza junto con el cuerpo. No se ha evaluado un personaje completo,
  ni estabilidad de múltiples clusters/joints bajo cargas de juego.
- **Plasticidad:** un borde estirado en un sistema activo cambia su longitud
  de reposo y `reset_plasticity` la recupera. No es una validación de
  plasticidad volumétrica, calibración de materiales ni comportamiento bajo
  cargas cíclicas.
- **Corte/desgarro:** se aplica realmente `cut_soft_body` a un bloque
  tetraédrico con piel de colisión, no una animación de rotura. El corte
  produce dos cuerpos y distribuye/duplica la piel. Las pruebas comprueban
  conectividad, mapeo de partículas y celdas de la piel, continuidad tras un
  paso, separación bajo impulsos opuestos y 120 pasos posteriores sin estado
  no finito ni cuarentena. Una hoja que no cruza no modifica el cuerpo.
  La muestra de desgarro automático descrita abajo es distinta del corte.
  Ninguna demuestra cortes arbitrarios, conservación de energía, todas las
  topologías ni robustez prolongada.
- **2.5D:** el escenario está dispuesto lateralmente en XY, pero es una
  simulación 3D con espesor y partículas libres en Z. La sección siguiente
  evalúa un control por fuerzas, no una restricción exacta del plano.

### TEST-008: medición separada

Dos ejecuciones release en Windows, Ryzen 9 5950X, Rust MSVC 1.99.1:

| Mundo | Calentamiento + muestras | Media por `world.step` | p95 |
|---|---:|---:|---:|
| SoftOnly, sin collider de superficie | 60 + 300 | 0,118 ms | 0,159 ms |
| DeformableCollider, collider de superficie y suelo | 60 + 300 | 0,211 ms | 0,343 ms |
| SoftOnly, segunda ejecución | 60 + 300 | 0,132 ms | 0,171 ms |
| DeformableCollider, segunda ejecución | 60 + 300 | 0,196 ms | 0,267 ms |

Es tiempo de reloj de `world.step`, con comprobaciones fuera del intervalo
medido tras **cada** paso; no incluye creación, renderizado ni esas
comprobaciones. Dos ensayos, sin aislamiento de CPU, sin consumo de
memoria ni percentiles de frame: no es una referencia de producción. Las dos
trayectorias difieren: el cuerpo sin collider atraviesa el suelo, el otro
interacciona con él. Por tanto **no** se puede atribuir la diferencia solo al
coste de mantener una malla ni extrapolarla a la escena principal.

### Control lateral y deriva Z

En las APIs del fork revisadas, `set_particle_pinned` y
`set_particle_kinematic_target` inmovilizan o prescriben la partícula en las
tres coordenadas; no se identificó un bloqueo público por eje para partículas.
Bloquear el proxy rígido no demuestra que sus partículas estén limitadas. No se
implementa una proyección artificial de posiciones o velocidades tras cada paso.

`lateral::measure_drift` evalúa en cambio fuerzas físicas externas explícitas:
para cada partícula `Fz = -2 (z - z_inicial) - 0,25 vz` (N; m, s). Son
resortes/amortiguadores contra referencias fijas en Z, con reacción absorbida
por el entorno. X e Y no reciben fuerza de control. Cada partícula mantiene su
profundidad inicial, no se aplana el espesor. El controlador disipa energía y
no conserva el momento del sistema aislado: **no es una restricción exacta**,
ni una garantía para cualquier carga o timestep.

Escena reproducible: `SoftOnly` de 45 partículas de 0,05 kg, sin collider de
superficie/contactos, paso 1/60 s, 180 pasos, gravedad (0, -2, 0) m/s² y
velocidad inicial X de 0,5 m/s. Se compara cada perturbación con y sin control:
impulso uniforme que da 1 m/s en Z a todas las partículas; impulso localizado
de 0,05 N·s que da 1 m/s a una partícula; o aceleración constante de 1 m/s²
en Z. Se registra el máximo sobre pasos y partículas de `|z - z_inicial|`, y
el máximo de `|z_CM - z_CM_inicial|`. El CM final XY es aproximadamente
(1,500, -7,513) m en ambos casos; el cuerpo atraviesa el suelo porque este
experimento deliberadamente carece de collider de superficie.

| Perturbación | Control | Máx. partícula Z (m) | Máx. CM Z (m) | CM Z final (m) |
|---|---|---:|---:|---:|
| Uniforme | no | 2,999976 | 2,999976 | 2,999976 |
| Uniforme | sí | 0,093990 | 0,093990 | -0,000081 |
| Localizada | no | 0,221193 | 0,066667 | 0,066667 |
| Localizada | sí | 0,008183 | 0,002089 | -0,000002 |
| Continua | no | 4,506260 | 4,506262 | 4,506262 |
| Continua | sí | 0,031785 | 0,031785 | 0,024996 |

Para carga continua, el desplazamiento de equilibrio esperado del resorte es
`0,05 / 2 = 0,025 m`, distinto de cero. Las comprobaciones incluyen todas las
partículas, topología y cuarentena después de cada paso; estos números son una
muestra reproducible, no cotas universales. Los gains son para este timestep y
masa: variar ambos o fuerzas, contactos, autocolisiones y topología requiere
nueva validación. El ejemplo limpia todas las fuerzas de usuario cada tick
porque es propietario único de ellas; un motor debe componer fuerzas sin borrar
las de otros sistemas. Los objetivos indexados tampoco sobreviven por sí solos
a un tear: habría que remapearlos mediante eventos o abandonar el controlador.
No se han probado desgarro y control juntos, ni el coste en una escena real.

### Contacto prolongado con el suelo

`lateral::measure_ground_contact` compara el bloque `DeformableCollider`
anterior, con y sin los mismos resortes Z, durante 1.800 pasos de 1/60 s
(30 s). Tiene 45 partículas de 0,05 kg, gravedad predeterminada y collider
de superficie; recibe inicialmente una velocidad uniforme de 0,2 m/s en Z.
El único collider rígido es el suelo, cuya superficie superior está en Y=0.
Se validan finitud, topología y cuarentena después de cada paso. El contador
de contacto usa `has_any_active_contact` para el par suelo-superficie; no mide
fuerza ni implica contacto geométrico directo.

Una ejecución release en Windows con Rust MSVC 1.99.1, base del repositorio
`c35052e` más los cambios de este experimento y el fork/parche identificados
arriba, usando `cargo +1.99.1-x86_64-pc-windows-msvc run --release --quiet --locked --manifest-path crates\deformables\Cargo.toml`:

| Control Z | Pasos con contacto activo (últimos 600) | Máx. deriva partícula Z | Máx. deriva CM Z | Velocidad máx. partícula | CM Z final |
|---|---:|---:|---:|---:|---:|
| no | 1.777 (600) | 0,082752 m | 0,079337 m | 3,765817 m/s | 0,077555 m |
| sí | 1.777 (600) | 0,018798 m | 0,018798 m | 3,761233 m/s | 0,008873 m |

Al integrar el experimento sobre `25cdcc8` se repitió el comando anterior:
los recuentos de contacto y las métricas de la tabla coincidieron al redondear.

En ambos casos la separación vertical mínima de un vértice de superficie sobre
la huella del suelo fue 0,249868 m. El `contact_skin` combinado fue 0,25 m:
la separación corresponde a esa piel de colisión, no a una penetración
geométrica. La máxima intrusión de vértice en la piel fue 0,000132 m y la
penetración geométrica medida fue cero. Estas métricas solo consideran
vértices sobre la huella, no la distancia mínima de cada triángulo ni una cota
general. La deriva fue menor con control en esta escena; no demuestra una
restricción exacta, estabilidad para otras cargas, contacto con otros cuerpos,
autocolisión, desgarro ni integración en el motor.

### Desgarro automático por deformación

`lateral::measure_automatic_tearing` crea tela XY de 8×4 partículas (32
partículas, 42 triángulos), sin gravedad ni contacto; fija las columnas
extremas y desplaza cinemáticamente la derecha 1,4 m durante 120 pasos,
manteniéndola hasta el paso 180. La única diferencia entre ambas ejecuciones es
`tear_strain = 0,5` frente a ningún umbral. No llama `tear_edge`, `tear_soft_body`
ni `cut_soft_body`: Rapier detecta la tensión y emite eventos en `world.step`.
Los índices de partículas guiadas se actualizan con los eventos.

| Umbral | Eventos / aristas | Primer tick | Cuerpos | Partículas | Triángulos | Masa (kg) |
|---|---:|---:|---:|---:|---:|---:|
| desactivado | 0 / 0 | — | 1 | 32 | 42 | 1,5999995 |
| 0,5 | 2 / 4 | 45 | 2 | 41 | 42 | 1,6000000 |

En ambos casos la partícula guiada termina en (2,8, 1,0, 0,0) m. Al finalizar
se comprueba conectividad de cada cuerpo, índices y correspondencia en
coordenadas mundiales entre los vértices de malla y collider, además de
topología/finitud/cuarentena en cada paso y masa y triángulos en las pruebas.
Esto demuestra ese desgarro automático de tela concreta, no una garantía de
independencia mecánica o correspondencia de todos los materiales, cargas,
triangulaciones o escenarios de juego. El corte volumétrico anterior sí
comprueba la separación por impulsos de sus piezas.

### Impacto de una caja rígida en el deformable — 2026-11-30

Se evalúa si un impacto dinámico descentrado también induce deriva Z y cómo
responde el control anterior. Se reutiliza el bloque de 45 partículas y su
collider deformable, se elimina el suelo y se anula la gravedad. Una caja
dinámica de 1 kg y 0,6 m de lado parte de (-2,2; 1,65; 0,25) m con velocidad
(2,5; 0; 0) m/s. La caja tiene traslación Z y rotaciones X/Y bloqueadas; las
partículas no. Se comparan los mismos 180 pasos de 1/60 s con y sin los
resortes/amortiguadores Z de la sección anterior. No hay azar ni semilla.

Se registran pasos con contacto activo, piel combinada, mayor penetración
observada en manifolds, deriva Z máxima de partículas, centro de masa y caja,
mayor cambio del radio de una partícula respecto al centro de masa, velocidades
y momento lineal X de la caja más las partículas. El cambio de radio es
invariante ante una rotación rígida, pero no describe toda la deformación. Los
manifolds son muestras de la fase estrecha y no garantizan la penetración
máxima de toda la geometría. El contacto activo puede incluir piel sin
intersección geométrica.

Las pruebas requieren contacto, transferencia de movimiento y cambio de radio,
finitud/topología sin cuarentena en cada paso, velocidades inferiores a 50 m/s,
deriva Z de la caja inferior a 1 mm y repetición del caso controlado. La
hipótesis de menor deriva del control se comprueba solo para esta carga; los
resortes siguen sin ser un bloqueo exacto.

Resultado observado (procedencia al final de *Fragmentos rígidos unidos*;
dos ejecuciones release idénticas en todas las cifras):

| Control Z | Pasos con contacto | Penetración manifold | Máx. dz partícula | Máx. dz centro | Máx. Δradio | Máx. vel. partícula | dz caja | Momento X final |
|-----------|-------------------:|---------------------:|------------------:|---------------:|------------:|--------------------:|--------:|----------------:|
| no | 8 | 0 m | 0,491020 m | 0,279333 m | 0,016782 m | 1,248319 m/s | 0 m | 2,5000036 kg·m/s |
| sí | 7 | 0 m | 0,019198 m | 0,010309 m | 0,016782 m | 1,246048 m/s | 0 m | 2,4999979 kg·m/s |

El impacto descentrado induce 0,49 m de deriva Z en partículas sin control;
con los resortes baja a 19,2 mm (centro final 1,1e-5 m), sin cambiar el
cambio de radio medido ni el momento X más allá de ~4e-6 kg·m/s. La deriva
máxima controlada sigue muy por encima de 1 mm: el control reduce, no bloquea.
Con piel combinada de 0,25 m los manifolds no mostraron intersección; no es
una cota geométrica general. Solo se midió esta carga, masa y velocidad.

### Fragmentos rígidos unidos — 2026-11-30

Se evalúa una destrucción **prefragmentada**, no generación de fractura. Tres
cubos rígidos dinámicos de 0,5 m de lado y 1 kg cada uno empiezan en una fila
vertical, unidos por dos `FixedJoint` con anclajes en las caras compartidas.
Los contactos entre vecinos unidos están desactivados. Un proyectil cúbico de
0,4 m y 1 kg parte de (-1; 2; 0) m hacia el fragmento superior. No hay suelo,
gravedad ni azar; todas las traslaciones y la rotación Z están libres, mientras
las rotaciones X/Y están bloqueadas. Se ejecutan 240 pasos de 1/60 s.

Al final de cada paso se lee la norma de las tres componentes lineales del
impulso almacenado por cada joint y se elimina en orden cualquier unión que
supere 0,1 N·s. Es una regla propia, dependiente del solver y del timestep:
no mide tensión de material, fatiga ni torsión, ni se afirma conservación de
energía. Se comparan un impacto de 0,4 m/s con umbral, otro de 6 m/s con el
mismo umbral y el de 6 m/s sin rotura. Tras eliminar una unión sus fragmentos
conservan sus colliders y pueden volver a entrar en contacto.

Se registran contactos activos entre proyectil y fragmentos y entre vecinos
separados, penetración observada en los manifolds del proyectil (no entre
fragmentos), momento lineal X, impulsos,
pasos y uniones rotas, error máximo entre anclajes unidos, separación máxima
entre los anclajes de una unión rota, masa y posiciones de fragmentos,
velocidades y deriva Z. Las pruebas piden contacto, masa conservada, ausencia de
rotura con la carga suave o sin umbral, rotura y separación superior a 0,05 m
con la carga fuerte, error de anclaje unido inferior a 0,05 m, deriva Z inferior
a 1 mm, velocidades inferiores a 50 m/s y repetición de eventos y posiciones.
Estos son controles del ejemplo, no gates generales.

La primera hipótesis (umbral 0,3 N·s, rotura a 3 m/s) quedó **refutada**: a
3 m/s el impulso máximo fue 0,109391 N·s y no hubo rotura. Antes de fijar el
umbral se barrió la velocidad sin rotura:

| Velocidad | Máx. impulso lineal de junta | Pasos con contacto |
|----------:|-----------------------------:|-------------------:|
| 0,4 m/s | 0,024831 N·s | 109 |
| 1 m/s | 0,035850 N·s | 25 |
| 2 m/s | 0,122118 N·s | 23 |
| 3 m/s | 0,109391 N·s | 9 |
| 6 m/s | 0,263316 N·s | 9 |

La respuesta **no es monótona** (2 m/s supera a 3 m/s), por lo que un umbral
de impulso no ordena las cargas por velocidad ni energía. Con 0,1 N·s el
margen es ≈4× sobre 0,4 m/s y ≈2,6× bajo 6 m/s, pero 2 y 3 m/s también lo
superarían; no se ensayaron con rotura.

| Caso | Eventos | Uniones restantes | Pasos contacto (vecinos rotos) | Penetración manifold | Máx. error anclaje unido | Máx. separación rota | Máx. vel. fragmento | Momento X final |
|------|---------|------------------:|-------------------------------:|---------------------:|-------------------------:|---------------------:|--------------------:|----------------:|
| 0,4 m/s, 0,1 N·s | ninguno | 2 | 109 (0) | 0 m | 0,000178 m | — | 0,171125 m/s | 0,40000045 |
| 6 m/s, 0,1 N·s | tick 7, unión 1, 0,263316 N·s | 1 | 13 (5) | 0,049999 m | 0,000486 m | 8,331291 m | 2,633637 m/s | 6,0000014 |
| 6 m/s, sin umbral | ninguno | 2 | 9 (0) | 0,049999 m | 0,000486 m | — | 2,633637 m/s | 6,000002 |

Masa 3 kg y tres colliders en todos los casos; deriva Z ≤ 2,9e-9 m en
fragmentos y ≤ 8,8e-9 m en el proyectil. Tras la rotura los fragmentos
separados vuelven a tocarse durante 5 pasos. Con piel 0 y sin CCD, el
proyectil a 6 m/s recorre 0,1 m por paso y los manifolds muestran ≈50 mm de
solape: supera 5 mm y es una limitación del ensayo, no un fallo detectado por
las pruebas, que no acotan esa penetración. Solo rompió la unión 1, entre el fragmento central y el superior, que es el
golpeado.

Procedencia de ambas secciones: commit base `d424f87` más este cambio;
`rustc 1.99.1 (58cf8f9c3 2026-10-13)`; AMD Ryzen 9 5950X; Windows 11 Pro
build 26300; fork Rapier base `3406750a38286a0d3c7d0f4be2f9d53153e81d90`,
huella del diff `20b183b1edfa643ef73a43d3eee29fcb5c0eac06` (tres archivos de
contacto del parche, sin archivos sin seguimiento). Comandos, con `-j 1` por
límite de memoria compartida:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\deformables\Cargo.toml -j 1 -- --test-threads=1
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked --manifest-path crates\deformables\Cargo.toml -j 1
```

Las 15 pruebas del crate pasaron (debug) y el binario release se ejecutó dos
veces con resultados idénticos en estos escenarios. La sincronización de
tiempos del benchmark no forma parte de esta medición.

### Trazas visuales para el álbum — 2026-11-30

El experimento sigue sin estar en la ventana live. `examples\trace.rs` repite
el impacto rígido (con y sin control Z) y el de fragmentos unidos (0,4 m/s con
umbral, 6 m/s con y sin umbral) mediante `measure_rigid_impact_observed` y
`measure_bonded_impact_observed`, que solo leen el mundo antes del primer paso
y tras cada paso; una prueba comprueba que las mediciones coinciden con las de
las funciones sin observador. Escribe dos trazas `flex-trace` (181 y 241
fotogramas) sin sobrescribir ficheros:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked --manifest-path crates\deformables\Cargo.toml --example trace -- target\traces
```

La aplicación las reproduce con `--trace` (ver `crates\agent\README.md`). La
vista lateral oculta Z, por lo que la traza del impacto añade un panel cenital
XZ. Las capturas del [álbum](../../docs/album/README.md) son reproducciones de
estos datos, no simulación live.

### Muro unido: CCD y fractura calibrada — 2026-12-12

El nuevo ensayo conserva la columna anterior y añade un muro libre de
2 columnas × 3 hileras: seis cubos de 0,50 m y 1 kg, separados por 2 mm,
con siete juntas fijas entre caras vecinas. Sin suelo, gravedad, azar ni
piel de contacto; solo se permite la rotación Z. El proyectil cúbico de
0,40 m y 1 kg parte a 0,55 m de la cara izquierda y golpea la hilera
superior. Se toman 240 pasos de 1/60 s (4 s).

La configuración CCD activa el barrido de los siete cuerpos (máximo de un
subpaso CCD) y la predicción de contactos a 0,25 m. El control discreto
desactiva ambos sin cambiar geometría, timestep ni umbral. Al final de cada
paso se elimina cada junta cuya norma del impulso lineal del solver supere
estrictamente **0,20 N·s**. Los colliders y la masa no cambian y se permite
el contacto entre los vecinos de la junta eliminada. El umbral se eligió
tras comparar los picos sin rotura a 0,4 y 6 m/s; no es una propiedad del
material. Con 0,25 N·s solo se rompió una junta y la hilera superior quedó
unida por el otro lado; con 0,20 N·s se desprende.

| Velocidad | CCD | Umbral (N·s) | Pico de junta (N·s) | Penetración máxima (mm) | Roturas / juntas restantes |
|----------:|:---:|--------------:|--------------------:|------------------------:|---------------------------:|
| 0 m/s | Sí | 0,20 | 0 | Sin manifold | 0 / 7 |
| 0,4 m/s | Sí | Sin rotura | 0,02846 | 0 | 0 / 7 |
| 0,4 m/s | Sí | 0,20 | 0,02846 | 0 | 0 / 7 |
| 6 m/s | Sí | Sin rotura | 0,42635 | 0,01748 | 0 / 7 |
| 6 m/s | Sí | 0,20 | 0,42635 | **0,08939** | 3 / 4 |
| 6 m/s | No | 0,20 | 0,17528 | 49,99955 | 0 / 7 |

A 6 m/s con CCD y umbral, las juntas 2, 3 y 5 se rompieron en el tick 6
(0,23306, 0,42635 y 0,23257 N·s). El error máximo de anclaje antes de
retirar juntas fue 5,320 mm, la separación entre anclajes rotos llegó a
4,037 m, y se conservaron los seis colliders y los 6 kg del muro. Hubo
contactos activos del proyectil en 16 pasos y de al menos un vecino roto
en 234 pasos (incluyen contactos predictivos, no implican 234 pasos de
solape). La deriva Z máxima fue inferior a 0,001 mm y la variación de
momento X del conjunto fue inferior a 0,00001 N·s.

El máximo de penetración es `max(0, -dist)` sobre los contactos más
profundos de todos los pares devueltos al finalizar cada paso, incluidos
los pares entre bloques. El resultado queda por debajo de 10 mm en este
ensayo; no acota el solape entre muestras ni separa el efecto del barrido
del de la predicción. No se midieron otros ángulos, velocidades, gravedad,
geometrías, plataformas, paso temporal ni rendimiento. La fractura elimina
juntas predefinidas; no corta la geometría de los bloques.

Procedencia: base `eee35a51e3fdb32205083fcf0a830f51098ab28e` más este
cambio, perfil debug sin features adicionales, `rustc 1.99.1 (58cf8f9c3)`,
Windows 11 Pro build 26300, Ryzen 9 5950X y Rapier parcheado (base
`3406750a38286a0d3c7d0f4be2f9d53153e81d90`, diff
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`). Las pruebas reconstruyen el
caso de fractura dos veces y comparan mediciones y estado final.

Con el fork preparado según la sección de instalación, desde la raíz:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\deformables\Cargo.toml -j 1
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\deformables\Cargo.toml -j 1 --example wall_trace -- crates\deformables\target\bonded-wall-ccd.trace.json
```

El ejemplo imprime los controles y exporta el caso calibrado en `flex-trace`
v1 (241 fotogramas; juntas intactas blancas, rotas rojas). No sobrescribe
el archivo de destino. La [traza medida](traces/bonded-wall-ccd.trace.json)
se puede reproducir con `--trace`; este ensayo no valida el render live.

### TEST-010: destrucción general y fluidos

El corte anterior es destrucción **de soft body**, no fractura de sólidos
rígidos. En el código del fork revisado hay juntas/colliders y rotura de
soft bodies, pero no se identificó un generador general de fractura rígida,
teselación, escombros ni gestión de fragmentos. El ensayo anterior explora
fragmentos rígidos preautorizados unidos por juntas; un fracturador externo
no se ha integrado.
El corte no convierte piezas blandas en escombros rígidos.

Las partículas de Rapier pertenecen a sus soft bodies; no constituyen por sí
solas un solver de fluidos con presión, viscosidad o superficie libre. Un
solver de partículas externo podría recibir geometría y movimiento rígidos y
devolver impulsos, pero todavía no se ha integrado ni medido el intercambio,
la conservación de momento o su estabilidad. Es viable como arquitectura
propuesta, no como integración física demostrada.

## Frontera propuesta de subsistemas (TASK-025)

`adapter::Subsystem` define tipos independientes de Rapier para entradas de
tick, snapshots de cuerpos/colliders y salidas de impulsos, cambios de
topología y mallas. Es un **contrato de datos**, no un adaptador funcional ni
un scheduler. Convenciones propuestas:

1. El propietario del mundo es el único escritor de Rapier y fija `dt` y el
   número de tick. Entrega al subsistema un snapshot inmutable coherente al
   inicio de cada tick. Posiciones, velocidades, impulsos y puntos son
   mundiales; geometría de collider es local a la pose de su snapshot. Usar
   metros, segundos, kilogramos y cuaterniones XYZW.
2. El subsistema devuelve comandos y mallas sin conservar referencias a
   Rapier. El propietario debe validar finitud, índices, masas, velocidades,
   geometría y vigencia de IDs antes de aplicar nada. Los IDs deben incorporar
   generación o no reutilizarse mientras exista una referencia; su asignación
   y la resolución de conflictos entre subsistemas pertenecen al propietario.
3. Aplicar impulsos y cambios de topología de forma ordenada y atómica en un
   límite de tick, nunca durante `world.step`. Registrar el orden y las
   decisiones de rechazo. Especificar quién crea/destruye cuerpos, colliders,
   joints y mallas al reemplazar un cuerpo por fragmentos; una salida inválida
   debe rechazarse sin aplicar una parte. Esta política aún no está
   implementada.
4. Publicar las mallas solo después de confirmar el tick; sustituir también
   índices y asociaciones de piezas cuando cambie la topología. El render
   puede interpolar snapshots compatibles, no vértices entre topologías
   diferentes.

Esta separación permite un acoplamiento explícito escalonado, no garantiza
acoplamiento bidireccional simultáneo ni estabilidad: latencia de un tick,
duplicación de contactos, tratamiento de masas, CCD, fuerzas/pares,
conservación de momento, rollback y coste de copiar mallas requieren diseño y
pruebas antes de incorporar un solver externo.
