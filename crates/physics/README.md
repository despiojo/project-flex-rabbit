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
`BoxSpec::soft_ccd_prediction` habilita contactos predictivos para ese cuerpo
(metros, 0 por defecto); es independiente del CCD de barrido. Opcionalmente,
`Scenario::static_contact_frequency_hz` ajusta la frecuencia de los contactos
con cuerpos fijos; `None` conserva la configuración predeterminada. Ambos
valores se restauran al reconstruir el escenario.
`set_gravity`, `set_timestep`, `set_solver_iterations`, `set_box_properties`,
`set_box_locks` y `set_floor_properties` modifican parámetros vivos; los getters
correspondientes permiten reflejarlos en la UI. `AxisLocks` usa `true` para
bloquear cada eje mundial; al bloquear se anulan esas componentes de velocidad
y al desbloquear no se recuperan. El suelo puede cambiar su material y sus
semiextensiones, manteniendo la superficie en Y=0. La masa de cada caja se
establece al crearla y no tiene setter en vivo. Los cambios vivos no alteran el escenario.
`apply_box_impulse` valida finitud, módulo euclídeo máximo (`MAX_BOX_IMPULSE = 1.000 N·s`)
y existencia de la caja, despierta las cajas dinámicas (dejando sin cambios las fijas o
cinemáticas) y encola el impulso lineal para aplicarlo al inicio del siguiente paso fijo;
`reset` descarta los impulsos pendientes.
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

`advance_frame_with_hooks` ofrece una frontera anterior a cada paso fijo y
un observador posterior a cada paso correcto. El callback previo puede aplicar
comandos validados, pero no debe avanzar, reiniciar, pausar ni cambiar el
timestep. No se llama en pausa, sin pasos o si el tiempo es inválido. Si
falla, los pasos y mutaciones ya aplicados permanecen y el tiempo no consumido
queda en el acumulador; no se ejecuta el paso ni el observador de esa frontera.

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
solo ofrece datos para diagnósticos; no implementa renderer ni una UI.
`debug_contacts` expone ambos puntos de superficie de cada contacto
de los manifolds de Rapier para pares activos, transformados a mundo, con
normal y distancia de Rapier; pueden incluir contactos predictivos y datos
reciclados, no necesariamente puntos de fuerza efectiva del solver. Tras
añadir una caja o modificar el suelo, se ocultan contactos anteriores hasta el
siguiente paso. `debug_joints` lee anclajes de ambos conjuntos de joints de
Rapier. El coste del solver aún requiere perfilado integrado.

## Plataformas y jugador

`Scenario::platforms` crea cajas fijas (no son `BoxId`; se leen con
`platform_states`). `Scenario::controller` convierte una caja del escenario en
jugador: bloquea sus rotaciones al construir o reiniciar, incluso si la
articulación especifica otros bloqueos; los cambios explícitos de bloqueos
en tiempo de ejecución siguen permitidos. Al inicio de **cada paso fijo**, acerca su
velocidad X a `move_x * max_speed` como máximo `acceleration * dt` (en suelo)
o `air_acceleration * dt` (en el aire). Por defecto, el salto fija la
velocidad Y a `jump_speed` solo en el flanco de pulsación y si hay apoyo: un
contacto del paso anterior con normal Y ≥ `ground_normal_min_y` y separación
≤ `GROUND_CONTACT_TOLERANCE` (2 cm, filtra contactos predictivos). Los
parámetros opt-in `coyote_steps` y `jump_buffer_steps` (ambos 0 por defecto)
permiten saltar durante una ventana fija tras perder apoyo o recordar una
pulsación antes de aterrizar. `jump_release_scale` (1 por defecto, finito en
[0, 1]) multiplica la velocidad ascendente al soltar salto. El cuerpo sigue
siendo dinámico: empuja cajas y recibe impulsos. `set_control_input`
guarda la entrada aplicada en los pasos siguientes; `reset` la vuelve neutra.

Medido (`tests\controller.rs`, 60 Hz): con objetivo 5 m/s y fricción 0,5 la
velocidad estable en suelo es 4,918 m/s, porque la fricción actúa después del
control (≈ μ·g·dt). La altura del salto coincide con v²/2g ± 0,15 m. No se ha
medido en rampas, con cajas apiladas encima ni con pasos distintos de 60 Hz.

## Habilidades opt-in

`Abilities` concede `squeeze`, `stick`, `heavy` y `melt`;
`Simulation::set_abilities` es el comando explícito que cambia el conjunto, y
`reset` lo conserva. Cada habilidad solo actúa si está concedida y su entrada
correspondiente está activa: `ControlInput::squeeze`, `heavy`, `melt`, o
`move_x`/salto hacia una pared para `stick`. Sin habilidades y con las nuevas
entradas neutras, la regresión de 300 pasos conserva el hash anterior bit a bit.

- `squeeze` cambia la altura a 0,5 y el ancho a 1,3 veces el tamaño normal.
  Mantiene la base y la velocidad; solo vuelve al tamaño normal si la forma
  cabe sin solapar otro colisionador.
- `stick` detecta paredes con `|normal.x| >= 0,7`, limita la caída a 1 m/s y
  permite saltar alejándose con velocidad horizontal de 4 m/s. La detección
  usa contactos del solver y el umbral de separación existente.
- `heavy` multiplica la masa por 4 mientras se mantiene la entrada y la
  restaura al soltarla.
- `melt` (en suelo o en aire, con cualquier apariencia) reduce el colisionador
  (`melt_height_scale` 0,25; `melt_width_scale` 1,0), reduce velocidad y masa
  (`melt_speed_scale` 0,65; `melt_mass_scale` 0,1), desactiva salto, `stick` y
  `heavy`, e ignora las plataformas marcadas con `PlatformSpec::permeable`
  (rejillas, grupo 31) sin atravesar cajas dinámicas ni superficies sólidas.
  Al soltar `melt`, permanece licuado hasta salir de rejillas y tener espacio
  para el tamaño objetivo (`squeeze` si se mantiene y cabe, o normal).

Los valores se pueden ajustar en `ControllerSpec`; sus rangos y los resultados
medidos al empujar una caja o cruzar rejillas están en
[`crates/scene/README.md`](../scene/README.md#habilidades-del-jugador-2026-12-01).
No se han medido rampas, otros pasos de simulación ni cargas apiladas durante
la transición de masa.

## Piel blanda opt-in

`ControllerSpec::soft_body: Option<SoftBodySpec>` (por defecto `None`) rodea
la caja controlada con un anillo de bolas dinámicas de Rapier unidas a puntos
de reposo de la caja (motores de junta `ForceBased` en X/Y) y a sus vecinas
(`SpringJoint`). Chocan con el mundo pero no con el núcleo ni entre sí; la
sonda de expansión de `squeeze` las ignora y los anclajes siguen al tamaño
actual. Cuando el controlador entra en estado líquido (`Abilities::melt` +
`ControlInput::melt`, `ControllerState::liquid`), las partículas pasan también
a estado líquido: anclaje débil al pie, sin muelles vecinos, colisiones entre
partículas, poca fricción, ignoran rejillas (`permeable`) y reciben fuerza
hacia la velocidad objetivo del controlador. Al re-solidificarse el núcleo,
cada partícula rezagada mantiene el paso libre a través de rejillas hasta
acercarse a su punto de reposo sin solapar rejillas.
`Simulation::soft_body_state()` y `ControllerState::liquid` exponen el estado;
`reset` reconstruye la piel. Sin `Abilities::melt`, `ControlInput::melt` no
licúa la piel ni el colisionador y la regresión bit a bit no cambia. Medidas y
límites en [`crates/scene/README.md`](../scene/README.md#piel-rapier-jelly--2026-12-11).

## Articulaciones

`add_joint` crea un *impulse joint* de Rapier entre dos extremos distintos
(`JointBody::Box(BoxId)` o `JointBody::World`, un cuerpo fijo sin collider en
el origen, independiente del suelo, creado al primer uso y contado en
`diagnostics().bodies`). `JointKind::Revolute` recibe un eje por cuerpo en su
marco local y `Spherical` solo el ancla común; los anclajes son locales a cada
extremo (en mundo para `World`). No hay límites, motores, multibody ni
destrucción. `contacts_enabled` decide si los colliders unidos colisionan.
Toda la validación ocurre antes de mutar: caja inexistente devuelve
`UnknownBox`; autojoint (incluido World–World), anclas no finitas y ejes no
finitos o de longitud < `MIN_JOINT_AXIS_LENGTH` devuelven `InvalidJoint`, y
con un fallo activo se devuelve ese fallo. `remove_joint`, `joint_spec` y
`joint_ids` usan `JointId`; un id eliminado, emitido antes de un reset o
creado por otra `Simulation` (aunque coincidan handle y época) devuelve
`InvalidJoint` sin mutar. `BoxId::from_index` nombra cajas por su índice denso.

`Simulation::with_articulation(scenario, Articulation)` aplica, en orden,
bloqueos de ejes y joints sobre las cajas del escenario; cualquier entrada
inválida rechaza la construcción. `reset` reconstruye escenario y articulación
inicial y descarta joints, cajas y cambios de bloqueo añadidos en vivo. El
guard de estado inválido no cambia: un fallo bloquea también crear o eliminar
joints hasta el reset.

Medidas (`tests\joints.rs`, MSVC 1.99.1, 60 Hz, 8 iteraciones, perfil `dev`,
máxima distancia entre anclajes mundiales de `debug_joints` en cada paso):

| Caso | Pasos | Separación máx. | Otras medidas |
|------|------:|----------------:|---------------|
| Caja 0,5 m colgada a 1,5 m de `World`, revolute Z, ejes desbloqueados, gravedad `(0, -9,81, 3)` | 600 | 0,0416 mm | \|z\| ≤ 1,7e-8 m, cuaternión X/Y ≤ 5e-9, error de radio 0,0032 mm, ≤ 5,36 m/s |
| Igual con spherical | 600 | 0,0435 mm | \|z\| hasta 0,4387 m (balanceo 3D), ≤ 5,48 m/s |
| Cadena World–caja–caja revolute Z, traslación libre y rotación X/Y bloqueada | 1.200 | 0,2786 mm | z = 0, ≤ 5,73 m/s |

Límite medido: con el bloqueo de traslación Z por defecto (`AxisLocks::default`)
los joints son inestables. La misma cadena con bloqueos por defecto alcanzó
1,466 m de separación y 345 m/s en 300 pasos (también con 32 iteraciones,
0,281 m y 311 m/s en 1.200 pasos); solo con traslación Z bloqueada, 1,14 m y
3.188 m/s; una sola caja colgada de `World` con bloqueos por defecto separó
40,7 mm en 1.200 pasos. Para movimiento plano articulado se recomienda liberar
la traslación y confiar en el eje de la bisagra y los bloqueos de rotación X/Y.
Estas cifras solo cubren estas configuraciones, no garantizan estabilidad
general. La escena declarativa y `sim_load_scene` ya exponen articulaciones
revolute/spherical en modo headless; AG-24 sigue en curso porque faltan carga
live por MCP, ragdoll y deformables. Un reset reproduce la traza de la cadena
(pose y velocidades en 300 pasos) bit a bit.

Validación MSVC 1.99.1: TEST-003, 10.000 pasos, penetración máxima
0,042886 mm (límite 1 mm), deriva Z 0 mm (límite 1 mm); TEST-004, 20 cajas
durante 3.600 pasos, velocidad máxima 6,540024 m/s (límite 50 m/s) y
penetración máxima 0,302851 mm (límite 5 mm). Todos los estados fueron
finitos, sin cuarentena ni duplicados de colliders.
