# Experimento aislado: partículas y Rapier (TASK-024)

Pregunta: ¿se pueden intercambiar impulsos entre un solver de partículas
independiente y un cuerpo dinámico de Rapier sin perder cantidad de movimiento
en un ejemplo acotado? Este crate es opt-in y no modifica la aplicación.

## Ensayo

Se simulan 36 partículas en una lámina XY, masa 0,1 kg por partícula, con
densidad superficial mediante kernel SPH 2D, presión repulsiva y viscosidad
artificial. El radio de kernel es 0,30 m, la densidad superficial de
referencia 6 kg/m², el coeficiente de presión 2 y el de viscosidad 0,04.
La malla inicial es 6×6, espaciado 0,13 m, velocidad (0, -1) m/s.
No hay números aleatorios ni gravedad. El recipiente inmóvil ocupa X [-1,2,
1,2] m e Y [-1,2, 1,5] m. Hay un cuboide de Rapier de 2 kg con semiejes
(0,30, 0,20, 0,10) m, restringido a XY y sin rotación. La simulación usa
pasos fijos de 1/240 s, 2.400 pasos (10 s) por variante.

Cada paso calcula fuerzas entre partículas simétricamente, integra sus
velocidades y posiciones, resuelve paredes y contactos partícula-cuboide,
aplica inmediatamente a Rapier el impulso opuesto y avanza Rapier. El contacto
aproxima la partícula por un cuadrado de radio 0,04 m contra el rectángulo
XY expandido y la proyecta a la cara más cercana que no atraviese una pared.
Después del avance de Rapier, el centro del cuboide se limita al recipiente
menos sus semiejes. Las paredes son restricciones inelásticas, no colliders
de Rapier: anulan solo la velocidad normal saliente y se contabiliza su
impulso tanto en las partículas como en el cuboide. Los contactos se
procesan secuencialmente y usan la posición del cuboide al inicio del paso,
aunque su velocidad cambia con cada impulso. El control trata el cuboide
como masa infinita para el impulso de contacto y no le aplica reacción; no
es una simulación conservativa.

Se registran número de contactos discretos (no contactos únicos),
penetración máxima **antes** de corregir, máximo solapamiento residual tras
el avance de Rapier, máximo escape de partículas de las paredes, primer paso
en el que el cuboide sale parcial o totalmente del recipiente, velocidades
máximas, rango de densidad superficial y posición/velocidad del cuboide al
segundo y a los diez segundos. El error de
momento es el máximo de `|P(t) - P(0) - J_paredes - J_gravedad|`, en kg·m/s.
Los impulsos acumulados de pared se guardan en doble precisión; con gravedad
constante, `J_gravedad = masa_total × gravedad × tiempo`. En el control
se omite intencionalmente la reacción ausente. El tiempo es reloj de
pared para el ciclo completo, no un perfil de GPU ni una medida de carga
aislada del solver.

Antes de medir se consideran indicios favorables: contactos y respuesta del
cuboide solo con reacción, error de momento bidireccional < 0,001 kg·m/s,
penetración previa a la corrección < 0,02 m y velocidad < 10 m/s; además,
estados finitos y cuarentena vacía en cada paso. No son criterios generales
de aceptación del motor ni aseguran realismo de un fluido. Ante estado
inválido el experimento se bloquea hasta crear uno nuevo.

```powershell
& .\.github\skills\motor-flex\scripts\prepare-rapier.ps1
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\fluids\Cargo.toml -j 1
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\fluids\Cargo.toml -j 1
```

## Resultado original (sin contención del cuboide): 2026-11-30

Se ejecutó una vez cada variante, en perfil `dev` sin optimización y con las
features por defecto de Rapier. El binario tomó dos muestras acumuladas por
variante, en los pasos 240 y 2.400. Los comandos realmente ejecutados fueron
los anteriores con `--offline` añadido a ambos comandos Cargo. Los cinco tests
pasaron: impacto analítico, presión y viscosidad, comparación con el control,
repetición de 600 pasos y cuarentena/reset.

| Medida acumulada | Sin reacción, 1 s | Con reacción, 1 s | Sin reacción, 10 s | Con reacción, 10 s |
|---|---:|---:|---:|---:|
| Contactos discretos | 1.350 | 962 | 1.354 | 2.439 |
| Penetración previa máxima (mm) | 1,666 | 1,666 | 1,666 | 1,666 |
| Solapamiento residual máximo tras el paso (mm) | 0 | 0 | 0 | 0 |
| Escape máximo de partículas de las paredes (mm) | 0 | 0 | 0 | 0 |
| Velocidad máxima (m/s) | 1,137 | 1,000 | 1,137 | 1,000 |
| Densidad superficial mínima–máxima (kg/m²) | 1,706–10,319 | 3,320–8,326 | 1,415–10,319 | 1,415–8,326 |
| Error máximo de momento (kg·m/s) | 3,206212 | 0,00000191 | 3,206214 | 0,00000668 |
| Posición Y final del cuboide (m) | 0 | -0,388282 | 0 | -6,268551 |
| Velocidad Y final del cuboide (m/s) | 0 | -0,649484 | 0 | -0,653504 |
| Tiempo de pared acumulado (s) | 0,050 | 0,048 | 0,416 | 0,419 |

El cuerpo acoplado empezó a salir del recipiente en el paso 466
(1,942 s): las paredes solo restringen las partículas. Por tanto los 10 s
no representan un recipiente que contenga también el sólido. En el caso
acoplado se cumplieron los indicios exploratorios fijados arriba y no se
detectaron estados no finitos ni elementos en cuarentena. La densidad máxima
alcanzó 8,326 kg/m², aproximadamente un 39 % por encima de la referencia:
no se ha demostrado incompresibilidad. La penetración previa máxima de
1,666 mm tampoco cumple un umbral de 1 mm si se aplicara a este contacto;
no es una medición de TEST-003.

**Conclusión:** un intercambio de impulsos manual entre partículas y Rapier
es viable en este ejemplo concreto y conserva el momento dentro del error
observado tras descontar las paredes. No demuestra estabilidad general ni una
integración utilizable: la geometría y los impulsos están conectados a mano,
no mediante un adaptador de producción, y el sólido sale del dominio.

Procedencia: revisión base `c5b4349f3f65686aa482587fb6fe235de00de3c7`
con los archivos del experimento aún sin seguimiento al medir. Rust
`1.99.1 (58cf8f9c3 2026-10-13)`, Windows 11 Pro build 26300, AMD Ryzen 9
5950X; no se usó GPU. Fork Rapier con base
`3406750a38286a0d3c7d0f4be2f9d53153e81d90` y huella Git del diff binario
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`, sin archivos sin seguimiento;
incluye el parche local de fricción. Los siguientes SHA-256 identifican los
bytes medidos en el árbol de trabajo; la conversión de finales de línea en
otro checkout puede cambiarlos:

| Archivo | SHA-256 |
|---|---|
| `Cargo.toml` | `a022c27b5f38126a48534fc446ad9fb1781be2b669cbe62a44bea6e36c9548ab` |
| `Cargo.lock` | `edb572b3552952327bd548aabd44eaca45d995a5a523c5486ae07055ce27ab96` |
| `src\lib.rs` | `9873267104d5a0451abe126e42dfacbd2394894ff94750b3f467d52cca947a9f` |
| `src\main.rs` | `7ce1646cdd7ee1519562c1f50d7d5e8aaacdacc75cb2d045458beab4870a351a` |

## Contención y flotación: 2026-12-12

El ensayo original de impacto se repitió una vez por variante. Antes del
cambio, la regresión detectó la salida del cuboide en el paso 466; con la
contención activa, termina en el fondo (`Y = −1,0 m`) con velocidad vertical
nula. En el control sin reacción se mantuvieron el cuboide inmóvil y los
1.354 contactos previos; su error de momento a 10 s fue 3,206214 kg·m/s.

El test de flotación ejecutó dos variantes acopladas de 2.400 pasos
(`DT = 1/240 s`, sin aleatoriedad), con gravedad `−1 m/s²` en Y y todas
las velocidades iniciales nulas. Colocó el cuboide en `Y = −0,45 m` y usó
192 partículas de 0,1 kg: una malla de 18×12 con espaciado de 0,13 m y
origen en `(−1,105, −1,15) m`, excluyendo el rectángulo expandido del
cuboide. A igual área XY (0,24 m²), las masas de 0,25 y 2,0 kg equivalen
a densidades superficiales de 1,04 y 8,33 kg/m², frente a los 6 kg/m² de
referencia del solver. No se aplica ninguna fuerza de flotación explícita.

| Medida a 10 s | Impacto acoplado | Cuboide ligero | Cuboide denso |
|---|---:|---:|---:|
| Primer paso con salida del cuboide tras la corrección | Ninguno | Ninguno | Ninguno |
| Escape máximo de partículas (mm) | 0 | 0 | 0 |
| Contactos discretos | 5.691 | 39.874 | 53.692 |
| Penetración máxima antes de corregir (mm) | 2,072 | 3,624 | 3,039 |
| Solapamiento residual máximo (mm) | 0 | 3,154 | 2,838 |
| Error máximo de momento (kg·m/s) | 1,91 × 10⁻⁶ | 1,66 × 10⁻⁵ | 1,87 × 10⁻⁵ |
| Y final del centro (m) | −1,000 | −0,434 | −1,000 |
| Intervalo Y del centro en el último segundo (m) | — | [−0,499; −0,418] | [−1,000; −1,000] |
| Superficie estimada al final (m) | — | −0,341 | −0,329 |

La superficie se estima con el percentil 90 de las alturas superiores de
las partículas a los lados del cuboide, no con una superficie reconstruida.
Al final cruza el cuboide ligero, que nunca se acerca al fondo a menos de
0,4 m en el último segundo. El denso permanece en el fondo durante ese
segundo y queda completamente bajo la superficie estimada al final.
Los tres errores de momento están por debajo de 0,001 kg·m/s. La contención
se comprueba al final de cada paso, no entre subpasos de Rapier.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --offline --locked --manifest-path crates\fluids\Cargo.toml -j 1
cargo +1.99.1-x86_64-pc-windows-msvc test --offline --locked --manifest-path crates\fluids\Cargo.toml -j 1 -- --nocapture
```

Procedencia: base `eee35a51e3fdb32205083fcf0a830f51098ab28e` con el cambio
local en `src\lib.rs` (SHA-256
`2a322befe9b8e41584de35fa9c26c6125ac29d9253fdbf788390b72e8c0952f7`).
Perfiles `dev` y `test` sin optimización, features por defecto, misma
toolchain, equipo y fork parcheado que en el ensayo original. Las ocho
pruebas pasaron. No se usó GPU ni se capturó un hito visual en esta revisión.

## Límites

Es un ensayo educativo en 2D con presión y viscosidad simplificadas, no un
modelo de agua validado ni un solver externo de producción. La separación
entre flotación y hundimiento no valida una ley hidrostática ni una
superficie libre realista. No prueba incompresibilidad, flujo 3D,
conservación de energía o momento angular. Las masas y densidades son de
esta lámina 2D, no una calibración tridimensional. No hay CCD, geometrías
arbitrarias, fuerza hidrostática ni torque; tampoco adaptación del contrato
TASK-025, rollback, concurrencia ni integración con el render. El coste entre
partículas es cuadrático. Las conclusiones solo corresponden a esta muestra.

## Traza visual del ensayo original para el álbum — 2026-11-30

No existe una vista live de este crate. `examples\trace.rs` ejecuta las dos
variantes y, con los accesores de solo lectura `particle_positions` y
`body_translation`, escribe una traza `flex-trace` (control a la izquierda,
acoplado a la derecha; un fotograma por cada 4 pasos de 1/240 s, 601
fotogramas) sin sobrescribir ficheros. Al terminar imprime las mediciones, que
coincidieron con las de este README (salida del recipiente en el paso 466,
error de momento acoplado 6,675835e-6 kg·m/s):

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\fluids\Cargo.toml --example trace -- target\traces\task-024-fluid.trace.json
```

La aplicación la reproduce con `--trace` (ver `crates\agent\README.md`); la
captura del [álbum](../../docs/album/README.md) es esa reproducción, no una
integración con el render ni una simulación live.

## Pared oscilante y tres densidades simultáneas — 2026-12-12

`waves::Basin` añade un ensayo independiente; `Experiment`, el binario
original y `examples\trace.rs` conservan su comportamiento. La pregunta es
si una pared móvil transmite impulso a través de las partículas y permite
observar flotación, oscilación y hundimiento simultáneos sin una fuerza
hidrostática prescrita.

La nueva cámara ocupa X [−2,4; 2,4] e Y [−1,2; 1,5] m: se amplía solo este
escenario para separar los tres sólidos, sin cambiar el recipiente original.
Los cuboides tienen semiejes (0,30; 0,20; 0,10) m, centros iniciales
X = −1,56; 0; 1,56 m e Y = −0,45 m, velocidades nulas, traslaciones XY
libres y rotaciones bloqueadas. Sus densidades **superficiales ilustrativas**
son 1,04, 2,5 y 8,33 kg/m² (madera, goma e hierro), frente a los 6 kg/m²
de referencia del solver; sus masas son 0,2496, 0,6000 y 1,9992 kg.
No son densidades materiales tridimensionales. Los contactos entre sólidos
los resuelve Rapier, con fricción cero para no introducir soporte tangencial.

La malla inicial tiene 36×12 posiciones, espaciado 0,13 m y origen
(−2,275; −1,15) m. Se excluyen los rectángulos expandidos de los tres
cuboides: quedan 360 partículas de 0,1 kg, inicialmente inmóviles.
Se conservan los kernels, presión y viscosidad del ensayo original,
con gravedad (0; −1; 0) m/s², `DT = 1/240 s` y 2.400 pasos (10 s).
No hay aleatoriedad ni calentamiento previo.

La pared izquierda cumple `x(t) = −2,4 + 0,06 × (1 − cos(πt))` m y
`v(t) = 0,06π × sin(πt)` m/s: periodo 2 s, recorrido 0,12 m y velocidad
máxima teórica 0,18850 m/s. Comienza en reposo. En cada paso se evalúan
su posición y velocidad al final del intervalo y se limita la velocidad
normal saliente **relativa a la pared**; una pared que retrocede no atrae
partículas. El control usa exactamente el mismo estado inicial y mantiene
la pared en X = −2,4 m.

Los impulsos partícula-cuboide son iguales y opuestos. La proyección de una
partícula descarta caras que la sacarían del recipiente o la introducirían
en otro cuboide. Después de avanzar Rapier se contiene cada sólido.
Se contabilizan los impulsos externos de todas las paredes y de gravedad
para medir `|P(t) − P(0) − J_paredes − J_gravedad|`. Los impulsos publicados
de la pared izquierda son **netos**, no su integral de valor absoluto; el
control también recibe impulsos de su pared inmóvil.

### Procedimiento y criterios

Se fijaron los parámetros anteriores tras ensayos exploratorios de geometría,
densidad y amplitud. Cámaras más estrechas producían contactos entre sólidos
que alteraban la flotación; no se usan esos resultados como evidencia final.
No se rebajaron los umbrales para aceptar el ensayo.

Las pruebas exigen separaciones finales madera > goma > hierro de al menos
0,05 m, madera a más de 0,30 m del fondo durante el último segundo y cruzando
la superficie estimada al terminar, oscilación de goma > 0,005 m en ese
segundo, hierro a menos de 0,02 m del fondo y bajo la superficie, contactos
en los tres sólidos, escape post-paso exactamente cero, penetración previa
< 0,02 m, velocidad < 10 m/s y error de momento < 0,001 kg·m/s. Se comprueban
estados finitos y cuarentena de Rapier antes y después de cada paso.
La superficie local es el percentil 90 de las alturas superiores de las
partículas laterales a distancia horizontal entre 0,34 y 0,65 m del centro;
no es una reconstrucción de superficie libre.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\fluids\Cargo.toml -j 2
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --manifest-path crates\fluids\Cargo.toml -j 2 --all-targets -- -D warnings
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\fluids\Cargo.toml -j 2 --example waves_trace -- crates\fluids\target\waves-2026-12-12.json
```

Las 15 pruebas y Clippy pasaron, sin features adicionales, en perfiles `test`
y `dev` sin optimización. Las siete pruebas nuevas cubren proyección de
contactos sin introducir partículas en otro sólido, impulso analítico,
transmisión antes de contacto directo con la pared, las dos cámaras completas,
repetición y cuarentena/reset, traza determinista de 2.400 pasos y rechazo de
sobrescritura. La exportación final ejecutó una muestra adicional de cada
variante; la prueba de traza repitió dos veces la variante oscilante y obtuvo
los mismos bytes y mediciones.

### Valores medidos

| Medida a 10 s | Pared inmóvil | Pared oscilante |
|---|---:|---:|
| Pasos completados | 2.400 | 2.400 |
| Y final madera (m) | −0,497425 | −0,393871 |
| Y final goma (m) | −0,565230 | −0,545850 |
| Y final hierro (m) | −1,000000 | −1,000000 |
| Rango Y madera, pasos 2.161–2.400 (m) | [−0,497425; −0,453541] | [−0,542621; −0,360380] |
| Rango Y goma, pasos 2.161–2.400 (m) | [−0,572170; −0,554149] | [−0,655084; −0,545850] |
| Rango Y hierro, pasos 2.161–2.400 (m) | [−1; −1] | [−1; −1] |
| Superficie estimada junto a madera/goma/hierro (m) | −0,388803 / −0,352525 / −0,310229 | −0,242215 / −0,285968 / −0,305488 |
| Velocidad Y final madera/goma/hierro (m/s) | −0,126929 / −0,026595 / 0 | −0,244789 / 0,108327 / 0 |
| Contactos madera/goma/hierro | 40.493 / 45.768 / 51.126 | 38.936 / 45.587 / 48.778 |
| Impulso X de pared izquierda a partículas (kg·m/s) | 36,535218 | 37,413949 |
| Impulso X directo de pared izquierda a sólidos (kg·m/s) | 0 | 0 |
| Error máximo de momento (kg·m/s) | 0,00006497321 | 0,00006497321 |
| Penetración máxima antes de corregir (mm) | 3,488 | 3,506 |
| Solapamiento residual máximo tras Rapier (mm) | 3,180 | 3,172 |
| Velocidad máxima (m/s) | 1,755534 | 1,755534 |
| Escape máximo partículas/sólidos tras cada paso (m) | 0 / 0 | 0 / 0 |
| Primer paso con escape | Ninguno | Ninguno |

Con la pared oscilante, la separación final madera–goma fue 0,151979 m y
goma–hierro 0,454150 m. La madera cruza la superficie estimada; la goma
oscila sumergida con recorrido vertical de 0,109234 m durante el último
segundo, frente a 0,018021 m en el control. El hierro permanece en el fondo.
No se alcanzó un equilibrio estático ni se validó una ley de flotación.

Al paso 240 (1 s), antes de cualquier impulso directo pared-sólido,
el impulso de pared a partículas fue 1,387277 kg·m/s, frente a 0,596599
en el control. El impulso vertical acumulado de partículas a madera fue
0,216462 frente a 0,209312 kg·m/s y su velocidad Y fue −0,132766 frente
a −0,161409 m/s. Esa diferencia demuestra transmisión a través del fluido;
el impulso directo a los sólidos siguió siendo cero en todo el ensayo.

### Exportación y procedencia

`examples\waves_trace.rs` escribe `flex-trace` v1 con 601 fotogramas,
uno cada cuatro pasos (60 Hz), incluyendo el estado inicial y el final.
Los tres sólidos tienen colores distintos; las partículas se dibujan como
cruces de dos segmentos para respetar el límite del reproductor de 256 cajas
por fotograma. Cada fotograma contiene 3 cajas y 724 segmentos, incluyendo
las cuatro paredes y su posición oscilante real, con desplazamiento visual
Y de +2,2 m. La API `waves::export_trace` permite también exportar el control
con `driven = false` y abre siempre con `create_new`: nunca sobrescribe.

La traza final se analizó con `ConvertFrom-Json` en PowerShell: formato,
versión, 601 fotogramas, dimensiones y valores finitos de todos los arrays,
colores, posiciones iniciales/finales y recorrido de pared comprobados.
Ocupó 20.088.789 bytes, por debajo del límite de 64 MiB del reproductor.
SHA-256: `1fd451eb57231491f73751919c8850e29296f945704718a49d60e507c73e9155`.
Es evidencia headless reproducible, no una captura ni una revisión gráfica
del motor; el álbum y la documentación global quedan a cargo de coordinación.

Procedencia: base `6e93f4baab70d7b35ea669e5fd8303d9fe7d6717` con los
cambios locales de esta sección, Rust `1.99.1 (58cf8f9c3 2026-10-13)`,
Windows 11 Pro build 26300 y AMD Ryzen 9 5950X. No se usó GPU. Fork Rapier
con base `3406750a38286a0d3c7d0f4be2f9d53153e81d90`, huella Git del diff
binario `20b183b1edfa643ef73a43d3eee29fcb5c0eac06` y sin archivos sin
seguimiento. Manifiesto y lockfile no cambian.

| Fuente final | SHA-256 de bytes del árbol de trabajo |
|---|---|
| `src\lib.rs` | `bc9facf0df527c827a54e8319402648016a17d6e3c82cb1d221c532a47787f38` |
| `src\waves.rs` | `8f63d59141ece7fd5c020b8c1549ec1b2ffecca06e86bc2318c5e4c7c26d326a` |
| `examples\waves_trace.rs` | `f295ed440debd114acbbed9d20f997fd4b29048fed7e4b73873bf50bc3f4ac2c` |

La contención se mide después de la corrección, no entre subpasos. Queda
solapamiento residual de aproximadamente 3,2 mm; este ensayo no cumple un
gate de penetración de 1 mm ni demuestra incompresibilidad, energía
conservada, realismo material, flujo 3D o integración con el motor. Las
conclusiones se limitan a estos parámetros y a diez segundos.
