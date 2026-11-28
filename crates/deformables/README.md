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
cargo +1.99.1-x86_64-pc-windows-msvc test --manifest-path crates\deformables\Cargo.toml --offline
cargo +1.99.1-x86_64-pc-windows-msvc run --release --manifest-path crates\deformables\Cargo.toml --offline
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
  no finito ni cuarentena. Una hoja que no cruza no modifica el cuerpo. Esto
  **no** demuestra desgarro automático por umbral, cortes arbitrarios,
  conservación de energía, todas las topologías ni robustez prolongada.
- **2.5D:** el escenario está dispuesto lateralmente en XY, pero es una
  simulación 3D con espesor y partículas libres en Z. No se ha implementado ni
  probado una restricción de plano para partículas; no confundir los bloqueos
  de ejes de cuerpos rígidos con restricciones de un soft body. Antes de usarlo
  en juego hay que diseñar y medir ese control, autocolisiones y deriva en Z.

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

### TEST-010: destrucción general y fluidos

El corte anterior es destrucción **de soft body**, no fractura de sólidos
rígidos. En el código del fork revisado hay juntas/colliders y rotura de
soft bodies, pero no se identificó un generador general de fractura rígida,
teselación, escombros ni gestión de fragmentos. Una vía futura es preautorizar
fragmentos rígidos unidos por juntas y romperlas bajo una regla propia, o
integrar un fracturador externo; ninguna de las dos se ha implementado aquí.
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
