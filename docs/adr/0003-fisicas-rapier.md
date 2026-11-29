# ADR 0003: Física con fork de Rapier

- **Estado:** Base rígida y corrección del solver integradas; capacidades avanzadas evaluadas parcialmente en experimentos aislados.
- **Fecha:** 2026-11-28

## Contexto

Se requieren cuerpos rígidos, articulaciones, reactividad y progresivamente deformables, destrucción y fluidos. Rapier ofrece una base madura en Rust para simulación 3D, pero no todas las tecnologías avanzadas tienen la misma madurez o el mismo alcance dentro del crate principal.

El 28 de noviembre de 2026, la documentación de upstream contiene soft bodies 3D, deformable colliders, plasticidad, tearing/cutting y soft-body clusters. Esta capacidad no significa que Rapier ya cubra destrucción general ni un motor completo de fluidos.

## Estado

**Acordado:** usar `rapier3d 0.36.1` como versión base, mantener un fork y revisar cambios upstream antes de integrarlos. La pérdida de fricción del issue #1047 se corregirá en el solver del fork con una prueba de regresión.

**Pendiente:** validar las features y definir el alcance de futuras deformables/fluidos. La comparación de procedencia permitió seleccionar el commit `3406750a38286a0d3c7d0f4be2f9d53153e81d90` como base del fork local; los límites de esa comparación constan en `docs\dependencias.md`.

## Decisión o propuesta

Adoptar Rapier 3D como el solver inicial de cuerpos rígidos, colliders, CCD, raycasts y articulaciones. Mantener una dependencia local o vendored en D:\project-flex-rabbit cuando sea viable. Evitar parchar upstream sin documentar:

- motivo;
- commit base;
- código cambiado;
- pruebas;
- proceso de reaplicar o descartar;
- fecha de última comparación con upstream.

La política detallada de procedencia, versiones, features y actualización
está en `docs\dependencias.md`. No se creará el fork sin autorización
explícita. Desde Rapier 0.36.0 cambiaron las APIs del paso, eventos y
contactos; las instantáneas serializadas con versiones anteriores no se
cargan.

Usar una primera etapa rígida:

1. dynamic rigid bodies;
2. static/fixed bodies;
3. collider primitives;
4. impulse joints;
5. fixed-step simulation;
6. CCD y sleeping;
7. debug rendering.

Usar el siguiente orden para capacidades avanzadas:

1. evaluación opcional de ragdoll de rigid bodies;
2. soft-body o deformable collider experimental;
3. tearing/cutting experimental;
4. destrucción de escenarios rígidos por fragmentación solo tras diseñar la representación;
5. fluidos como un sistema separado hasta que exista una integración probada.

## Capacidad actual y límites de Rapier

### Confirmado por upstream

- cuerpos rígidos, colliders, CCD, joints y multibody-related APIs;
- soft bodies de partículas, ropes, cloth, volúmenes, plasticity, clusters y deformable colliders;
- tearing/cutting con división de soft-body y eventos de piezas;
- experimental FEM soft-body solver detrás de feature indicada en el changelog.

### No asumir sin verificación

- destrucción general de cuerpos rígidos o fractura procedural de meshes;
- fluidos SPH/PBF completos en el crate principal;
- integración estable de soft-bodies con todos los adapters y bindings;
- API de fluidos disponible en esta versión y lenguaje.

Una integración de fluidos encontrada en el ecosistema de Godot usa un plugin/servidor separado y no debe asumirse como parte directa del crate `rapier3d` sin verificar el código utilizado.

## Riesgo crítico: fricción con restricciones planares

El [issue #1047](https://github.com/dimforge/rapier/issues/1047) está abierto
y describe pérdida de fricción en cuerpos 3D con traslaciones X/Y habilitadas,
Z bloqueada y solo rotación Z habilitada. Con esa combinación, la matriz de
masa efectiva de las dos tangentes puede ser singular y anular también el
impulso de fricción de la tangente libre. El informe reproduce una caja que
recorre aproximadamente 9 m en tres segundos en lugar de frenarse cerca de
un metro.

El riesgo se reprodujo en la base 0.36.1 mediante el arnés independiente y se
corrigió en el fork local. La corrección final supera las 12 regresiones de
Simplified y Coulomb: suelo, rampa de 15°, masa 0.01 kg, normales oblicuas con
componentes Z y XYZ, y referencias sin bloqueos. La regresión adicional de
Coulomb XYZ detectada en el primer parche también está corregida.
TASK-026 está completada y TASK-009 ya no está bloqueada por fricción; la
integración de la base rígida en el motor está completada. TEST-003 y
TEST-004 pasan para los escenarios y umbrales registrados en el plan. Esto no
demuestra estabilidad general, aceptación visual completa ni comportamiento
fuera de los casos medidos.

El solver usa una pseudoinversa escalada con umbral relativo para matrices
singulares y conserva solo el rango alcanzable del impulso con bloqueos.
Ambos constructores incluyen el término lineal cruzado de la masa efectiva.
Para matrices anisótropas de cuerpos con traslaciones bloqueadas, resuelve el
impulso limitado en el disco de fricción; recortar radialmente la solución
libre no garantiza la dirección de máxima disipación. La ruta de cuerpos
sin bloqueos conserva su proyección anterior. La identidad del parche,
mediciones, comandos y coste pendiente de medir constan en docs\dependencias.md.

El [PR #1048](https://github.com/dimforge/rapier/pull/1048) de upstream
propone resolver cada tangente por separado cuando la matriz de masa efectiva
es singular. La revisión detectó riesgos con matrices singulares acopladas,
el término lineal omitido para normales oblicuas y restricciones, y el umbral
absoluto de inversión. Por ello se usa como referencia, no se adopta tal cual;
si upstream lo fusiona se comparará antes de decidir sobre el parche local. Su
propia prueba cubre un cubo sobre suelo plano; el plan añade la rampa de 15°
(TEST-004-F) y un control sin fricción en cada prueba (TEST-003-F y TEST-004-F).

## Alternativas

- **Rapier directo sin fork:** menor coste inicial y actualización simple, pero no permite experimentos locales ni correcciones controladas.
- **Esperar a que upstream integre el PR #1048 sin mantener una corrección local:** reduce el mantenimiento del fork, pero no resuelve el bloqueo hasta que el cambio esté fusionado y validado contra la base seleccionada; se revisará de nuevo antes de conservar el parche local.
- **Usar juntas multibody en lugar de bloquear ejes para imponer el plano:** puede evitar la matriz tangencial singular, pero cambia el modelo de restricciones y añade complejidad; solo se considerará si la corrección del solver no supera las regresiones de fricción.
- **Reemplazo por Bevy XPBD:** integración ECS y API cómoda, pero cambia ECS, pipeline y dependencias y no conserva un límite tan directo con el fork acordado.
- **Reemplazo por Jolt en FFI:** posible calidad de solver, pero aumenta riesgo de ABI, seguridad, interop y herramientas.
- **Reemplazo por PhysX en FFI:** amplia madurez, pero distribución, licencia, plataforma y integración Rust son más costosas.
- **PhysX/FleX u otro solver para destrución/fluidos:** opciones futuras; requieren medir costo y acoplamiento y no deben estar en el núcleo inicial.

## Consecuencias

### Positivas

- Rapier cubre la infraestructura física que sería costosa de implementar.
- Soft-body, deformable collider y tearing ofrecen una ruta incremental para elástico y destrucción.
- Joints y soft-body frames permiten un ragdoll activo y conexiones útiles.
- Un fork controlado permite corregir problemas específicos sin publicar cambios prematuramente.

### Negativas

- El fork puede divergir y hacer que backports sean complejos.
- Soft-body APIs pueden ser nuevas, inestables o sujetas a cambios de feature.
- Deformables consumen mucho más que rigid bodies y requieren tuning y profiling.
- Fluid/destruction no tendrán soporte unificado: pueden requerir sistemas separados.

### Riesgos y mitigaciones

- **Stability:** fixed timestep, 6-10 solver iterations iniciales, damping alto al principio y CCD solo para cuerpos rápidos.
- **Explosiones del ragdoll:** bounds por joint, spring/damper clamps, fallbacks de reset y logs de state invalid.
- **Fork drift:** periodic upsteam comparisons, una rama estable, cherry-pick documentado y tests cross-commit.
- **Soft-body performance:** piscina de partículas, clusters reducidos, LOD y desactivar cuando no se vea.
- **Destruction state:** representar fragment handle, ownership, mesh, collider y lifetime antes de fragmentar.
- **Fluidos:** mantenerlos fuera del paso rígido hasta que un benchmark pruebe interacciones y estabilidad.

## Criterios de aceptación

- Un escenario con cajas dinámicas y suelo queda estable durante al menos 10,000 pasos con estado finito.
- La corrección del solver en el fork pasa TEST-003-F: tras 180 pasos a 60 Hz, el cubo con fricción 0.5 se desplaza entre 0.25 m y 2 m y termina con |vx| <= 0.1 m/s; el control sin fricción se desplaza entre 8 m y 10 m y termina con vx >= 2.8 m/s.
- La corrección pasa TEST-004-F: en la rampa de 15°, el desplazamiento máximo proyectado con fricción 0.5 es <= 0.10 m en 180 pasos a 60 Hz; el control sin fricción se desliza al menos 1 m cuesta abajo.
- TEST-003-F y TEST-004-F se ejecutan en el arnés de regresión independiente del fork antes de desbloquear TASK-009; guardar mediciones de ambos casos, incluidos los controles sin fricción.
- Si se evalúa el ragdoll, documentar la separación máxima de joints, energía máxima, tiempo hasta reset manual y criterios de reinicio; no será requisito de aceptación del núcleo inicial.
- El plano lateral mantiene Z y rotaciones fuera del plano dentro de tolerancias definidas.
- Un soft-body prototype puede degradarse o detenerse sin contaminar rigid bodies.
- Cada upstream change evaluada tiene commit base, riesgo, pruebas y decisión registrada.
- Fluidos y destrucción tienen límites explícitos y no bloquean la entrega de rigid bodies.

## Referencias

- [Rapier repository](https://github.com/dimforge/rapier)
- [Rapier issue #1047: planar locked-axis friction loss](https://github.com/dimforge/rapier/issues/1047)
- [Rapier PR #1048: keep friction when the tangent effective-mass matrix is singular](https://github.com/dimforge/rapier/pull/1048)
- [Rapier changelog](https://github.com/dimforge/rapier/blob/master/CHANGELOG.md)
- [Rapier soft-bodies](https://rapier.rs/docs/user_guides/rust/soft_bodies/)
- [Rapier soft-body clusters](https://rapier.rs/docs/user_guides/rust/soft_body_clusters/)
- [Rapier deformable colliders](https://rapier.rs/docs/user_guides/rust/soft_body_deformable_colliders/)
- [Rapier tearing/cutting](https://rapier.rs/docs/user_guides/rust/soft_body_tearing/)
- [Rapier GitHub issues](https://github.com/dimforge/rapier/issues)
