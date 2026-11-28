# flex-physics

Crate autónomo de física 3D para el plano lateral XY: metros, segundos,
mano derecha, gravedad en -Y y suelo con superficie en Y=0. Por defecto los
cuerpos restringen Z y las rotaciones X/Y; conservan volumen y orientación 3D.

Preparar `third_party\rapier` con el procedimiento del README del proyecto
(tag `v0.36.1`, commit validado y `friction-harness\solver-final.patch`).
Después:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\physics\Cargo.toml -- --nocapture
```

`Scenario` describe la configuración inicial, semilla identificativa y cajas
ordenadas; la semilla no genera números aleatorios. `Simulation::new`,
`add_box`, `box_state` y `box_ids` exponen cuerpos sin exponer Rapier.
`set_gravity`, `set_timestep`, `set_solver_iterations`, `set_box_properties`,
`set_box_locks` y `set_floor_properties` modifican parámetros vivos; los getters
correspondientes permiten reflejarlos en la UI. `AxisLocks` usa `true` para
bloquear cada eje mundial; al bloquear se anulan esas componentes de velocidad
y al desbloquear no se recuperan. El suelo puede cambiar su material y sus
semiextensiones, manteniendo la superficie en Y=0. La masa de cada caja se
establece al crearla y no tiene setter en vivo. Los cambios vivos no alteran el escenario.
`reset` reconstruye todos los internals, restaura configuración y cajas
iniciales, borra cajas añadidas posteriormente, acumulador, descartes, fallos
y reloj y sincroniza poses; conserva el estado de pausa anterior. No hay cola de
comandos; el consumidor aplica sus comandos en orden en el límite del paso.
Los identificadores son índices de ese escenario: no conservarlos tras reset.

`advance_frame` recibe tiempo monotónico transcurrido en segundos y aplica
como máximo ocho pasos del timestep actual; descarta los pasos completos
excedentes y retiene la fracción. Inicialmente dt=1/60 s; `set_timestep`
acepta valores finitos de 0,0001 a 1 segundo e iteraciones del solver de 1
a 128. Se conserva el tiempo acumulado al cambiar dt, las poses se sincronizan
y el siguiente frame procesa los pasos completos pendientes (con el límite
habitual); mientras tanto alpha se limita a 1. Los cocientes prácticamente
enteros por redondeo se tratan como el entero más cercano. El tiempo simulado
suma la duración configurada de cada paso efectivamente ejecutado, no el dt
actual multiplicado por el número total; Rapier recibe dt convertido a f32.
En pausa no consume tiempo. `advance_steps` avanza exactamente N pasos incluso
en pausa; `single_step` exige pausa, ejecuta uno y sincroniza las poses sin
consumir el acumulador. `Pose::interpolate` interpola
posición y orientación por slerp, limitando alpha a [0,1] y rechazando
valores inválidos; no escribe en la simulación.

`box_state`, `floor_state`, `collider_handles`, `debug_contacts` y `diagnostics` son lecturas:
incluyen geometría, velocidades, aceleraciones por diferencia finita,
sueño, centro de masa, contactos, cuerpos, colliders, contactos
activos, islas persistentes y tiempo descartado. La gravedad y propiedades
modificadas se restauran con reset. Cualquier estado no finito o cuarentena
produce un error persistente que detiene los pasos hasta reset, incluso si
Rapier repara o deshabilita el cuerpo. Los contadores de cuarentena se
refieren al paso fallido; el error es persistente.

El determinismo probado es local, con idénticos escenario, orden, comandos,
solver, toolchain y máquina; no se garantiza entre plataformas. Los tests
TEST-003/004 miden penetración mediante el mínimo Y del AABB 3D de cada caja.
Las pruebas no validan frame pacing, presentación ni renderizado: este crate
solo ofrece datos para diagnósticos; no implementa renderer, articulaciones
ni una UI. `debug_contacts` expone ambos puntos de superficie de cada contacto
de los manifolds de Rapier para pares activos, transformados a mundo, con
normal y distancia de Rapier; pueden incluir contactos predictivos y datos
reciclados, no necesariamente puntos de fuerza efectiva del solver. Tras
añadir una caja o modificar el suelo, se ocultan contactos anteriores hasta el
siguiente paso. No hay APIs de geometría de articulaciones porque este crate
no crea articulaciones. El coste del solver aún requiere perfilado integrado.

Validación MSVC 1.99.1: TEST-003, 10.000 pasos, penetración máxima
0,042886 mm (límite 1 mm), deriva Z 0 mm (límite 1 mm); TEST-004, 20 cajas
durante 3.600 pasos, velocidad máxima 6,540024 m/s (límite 50 m/s) y
penetración máxima 0,302851 mm (límite 5 mm). Todos los estados fueron
finitos, sin cuarentena ni duplicados de colliders.
