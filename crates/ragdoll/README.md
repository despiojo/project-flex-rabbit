# Experimento aislado: ragdoll 3D

Es una evaluación opcional y sin renderizado, independiente del motor y de la
aceptación de la base rígida. No implica que se haya superado el gate de la
fundación: las pruebas de estabilidad del motor siguen pendientes.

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

## Escenario y control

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
- **Equilibrio y aterrizaje:** no se evaluaron control de equilibrio ni
  objetivos adaptados al contacto/aterrizaje. La caída inicial no demuestra
  un aterrizaje controlado. Tampoco se evaluaron articulaciones esféricas,
  locomoción, expresividad visual ni ajuste sistemático de parámetros.

## Resultados observados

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
