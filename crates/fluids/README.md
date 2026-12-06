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
XY expandido; la corrección posicional afecta solo a la partícula. Las
paredes son inelásticas y reciben impulso; no son colliders de Rapier y no
contienen al cuboide. Los contactos se procesan secuencialmente y la posición
del cuboide es la del inicio del paso, aunque su velocidad cambia con cada
impulso. El control trata el cuboide como masa infinita para el impulso de
contacto y no le aplica reacción; no es una simulación conservativa.

Se registran número de contactos discretos (no contactos únicos),
penetración máxima **antes** de corregir, máximo solapamiento residual tras
el avance de Rapier, máximo escape de partículas de las paredes, primer paso
en el que el cuboide sale parcial o totalmente del recipiente, velocidades
máximas, rango de densidad superficial y posición/velocidad del cuboide al
segundo y a los diez segundos. El error de
momento es el máximo de `|P(t) - P(0) - impulso_de_paredes|`, en kg·m/s; en el
control omite intencionalmente la reacción ausente. El tiempo es reloj de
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

## Resultado: 2026-11-30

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

## Protocolo de seguimiento: recipiente compartido

¿Puede el mismo acoplamiento mantener el cuboide en el recipiente sin
degradar el balance de momento? `--rigid-walls` añade cuatro colliders
fijos de Rapier de 0,20 m de espesor, sin fricción ni restitución, con las
caras interiores en los límites XY del ensayo original. Las paredes
manuales de las partículas no cambian. Sin la opción se conserva el
ensayo original; el trazador sigue usando esa configuración.

La opción ejecuta el control sin reacción y la variante bidireccional
con las mismas paredes. Cada una mantiene las 36 partículas, el cuboide
de 2 kg, la ausencia de gravedad y de aleatoriedad y el paso de 1/240 s.
Se toma una muestra acumulada a 240 pasos y otra a 2.400 pasos por
variante.

Se registran por separado los impulsos acumulados de las paredes sobre
las partículas y sobre el cuboide (vectores en kg·m/s). Para este último
se mide el cambio de momento antes y después de `world.step()`, excluyendo
los impulsos manuales de contacto, que ya se aplicaron. Rapier no tiene
gravedad, amortiguación ni otros cuerpos dinámicos en esta variante, por
lo que ese cambio corresponde a las paredes. Se restan ambos impulsos del
cambio de momento total; en el control sigue faltando intencionalmente
la reacción al contacto con partículas.

Además del primer cruce geométrico se informa de la máxima salida del
cuboide en X o Y (en metros). El criterio exploratorio admite menos de
5 mm de salida durante los 10 s; un cruce de menor magnitud no equivale a
la fuga sostenida del ensayo base. Se mantienen los criterios de contacto y
respuesta del cuboide solo con reacción, error máximo de momento
bidireccional < 0,001 kg·m/s, penetración partícula-cuboide previa a la
corrección < 0,02 m, velocidad < 10 m/s, finitud y cuarentena vacía en cada
paso. Se informa también del solapamiento residual partícula-cuboide y del
escape de partículas; ninguno de ellos mide la penetración del manifold de
Rapier. El seguimiento no es un gate del motor ni una prueba de integración.

```powershell
& .\.github\skills\motor-flex\scripts\prepare-rapier.ps1
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\fluids\Cargo.toml -j 1
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\fluids\Cargo.toml -j 1 -- --rigid-walls
```

## Resultado del recipiente compartido: 2026-12-06

El coordinador ejecutó una vez, en turno exclusivo, los siete tests
(todos pasaron), `clippy --all-targets -- -D warnings` (sin avisos) y el
ensayo `--rigid-walls`, que terminó con código 0. Perfil `dev` y features
por defecto. Las cifras son las impresas por el binario; no se registró el
tiempo de pared ni el rango de densidad de esta ejecución.

| Medida acumulada | Sin reacción, 1 s | Con reacción, 1 s | Sin reacción, 10 s | Con reacción, 10 s |
|---|---:|---:|---:|---:|
| Contactos discretos | 1.350 | 962 | 1.354 | 5.691 |
| Penetración previa máxima (mm) | 1,666 | 1,666 | 1,666 | 2,072 |
| Solapamiento residual / escape de partículas (mm) | — | — | 0 / 0 | 0 / 0 |
| Velocidad máxima (m/s) | — | — | 1,137 | 1,000 |
| Error máximo de momento (kg·m/s) | 3,206212 | 0,00000191 | 3,206214 | 0,00000572 |
| Posición Y del cuboide (m) | — | -0,388282 | 0 | -1,0000001 |
| Velocidad Y del cuboide (m/s) | — | -0,649484 | 0 | 0 |
| Impulso de paredes Rapier sobre el cuboide (kg·m/s) | — | — | 0 | (0; 2,07785; 0) |
| Impulso de paredes sobre partículas (kg·m/s) | — | — | — | (0,01004; 1,60537; 0) |

Los guiones indican valores no informados a esa muestra. A 1 s las
variantes coinciden con el ensayo base, porque el cuboide aún no toca una
pared. En la variante acoplada el primer cruce geométrico vuelve a
registrarse en el paso 466 (1,942 s), cuando la cara inferior alcanza
Y = -1,2 m. La salida máxima del cuboide durante los 10 s fue
1,19·10⁻⁷ m, del orden del redondeo `f32`: el cuboide queda apoyado en la
pared inferior con velocidad nula y no hay fuga sostenida. El control
mantiene el cuboide inmóvil y sin impulso de pared.

En el caso acoplado se cumplieron los indicios fijados antes de medir:
salida < 5 mm, error de momento < 0,001 kg·m/s tras descontar ambos
impulsos de pared, penetración previa < 0,02 m, velocidad < 10 m/s,
estados finitos y cuarentena vacía. La penetración previa subió de 1,666 a
2,072 mm; no se midió la causa. Los contactos discretos pasaron de 2.439 en el ensayo base a 5.691, pero
no cuentan contactos únicos.

**Conclusión:** en esta muestra, cuatro colliders fijos de Rapier
contienen el cuboide acoplado y el balance de momento, con ambos impulsos
de pared descontados, se mantiene en el orden de 10⁻⁶ kg·m/s. Esto elimina
la fuga del ensayo base en este escenario, pero no demuestra estabilidad
general ni una integración utilizable: los impulsos siguen conectados a
mano, el contacto partícula-pared no pasa por Rapier y no se midió el
manifold cuboide-pared.

Procedencia: base `81287ff1396b46faf3d7bdfeeb4767946e71f10c` con los
cambios locales de este seguimiento sin confirmar. Rust
`1.99.1 (58cf8f9c3 2026-10-13)`, Windows 11 Pro 10.0.26300, AMD Ryzen 9
5950X; no se usó GPU. Fork Rapier con base `3406750a…` y huella del diff
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. SHA-256 de los bytes del árbol
de trabajo al registrar, antes del formato final de `src\lib.rs` (pueden
variar con otra conversión de finales de línea):

| Archivo | SHA-256 |
|---|---|
| `Cargo.toml` | `a022c27b5f38126a48534fc446ad9fb1781be2b669cbe62a44bea6e36c9548ab` |
| `Cargo.lock` | `edb572b3552952327bd548aabd44eaca45d995a5a523c5486ae07055ce27ab96` |
| `src\lib.rs` | `8bb9f99eab799123ce73be7f0768012a8fe3969362a62185a38e79f0e0e7428f` |
| `src\main.rs` | `2565c45ef012ee4a9e0e1fb6f8900c29ff7645ef954fd548fe848d46df37b2e1` |

El trazador no tiene la opción `--rigid-walls`; la entrada del álbum de
este seguimiento queda pendiente.

## Límites

Es un ensayo educativo en 2D con presión y viscosidad simplificadas, no un
modelo de agua validado ni un solver externo de producción. No prueba
incompresibilidad, flotación, gravedad, superficies libres realistas, flujo
3D, conservación de energía o momento angular. Las masas y densidades son de
esta lámina 2D, no una calibración tridimensional. No hay CCD, geometrías
arbitrarias, fuerza hidrostática ni torque; tampoco adaptación del contrato
TASK-025, rollback, concurrencia ni integración con el render. El coste entre
partículas es cuadrático. Las conclusiones solo corresponden a esta muestra.

## Traza visual para el álbum — 2026-11-30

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
