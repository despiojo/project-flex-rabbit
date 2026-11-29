# ADR 0002: Mundo 3D con vista lateral

- **Estado:** Acordado
- **Fecha:** 2026-11-28

## Contexto

El diseño busca una sensación divertida y física reactiva con modelos 3D, pero una vista lateral legible. El motor no debe convertirse en un juego 2D basado en transformadas planas si eso impide reusar modelos, colliders y articulaciones 3D.

## Estado

**Acordado:** mundo 3D, cámara lateral y movimiento inicialmente restringido a un plano.

**Convención inicial de trabajo:** plano X/Y, origen y reglas temporales definidos abajo. El límite de pasos por frame es una decisión técnica de coordinación, no una confirmación directa del usuario.

**Implementación actual:** la cámara lateral del renderer usa proyección
ortográfica (`src\render.rs`). Esto describe la cámara inicial, no fija todas
las cámaras ni las futuras reglas de profundidad visual.

**Pendiente:** reglas de profundidad visual, grados de libertad específicos
por personaje y plataformas futuras.

## Decisión o propuesta

Usar coordenadas 3D para todos los modelos, colliders y articulaciones.
Ningún módulo de físicas debe asumir 2D.

### Espacio y cámara

- Sistema de mano derecha: `+X` apunta a la derecha de la vista, `+Y` hacia
  arriba y `+Z` hacia el observador. La cámara lateral inicial está en el
  lado positivo de Z y mira hacia `-Z`, con `+Y` como arriba.
- El plano de juego inicial es X/Y con profundidad de referencia `Z = 0`.
  El origen `(0, 0, 0)` está en ese plano y en la altura de referencia
  `Y = 0`; los escenarios básicos sitúan ahí la superficie del suelo.
- Una unidad espacial equivale a un metro; el tiempo se mide en segundos y
  los ángulos en radianes. La gravedad actúa en `-Y`.
- El objetivo inicial para cuerpos dinámicos permite traslaciones X/Y y
  rotación alrededor de Z, y restringe traslación Z y rotaciones alrededor de
  X/Y. La deriva se mide respecto a la Z inicial del cuerpo, no mediante su
  proyección visual. Colliders y modelos conservan volumen y profundidad 3D.
- Los ejes y límites de las articulaciones se declaran explícitamente. La
  cámara inicial es ortográfica; el uso visual de la profundidad se decidirá
  por separado.

El bloqueo simultáneo de estos grados de libertad tiene el riesgo de fricción
del issue #1047 descrito en ADR-0003. La corrección del fork superó las
regresiones de fricción y la escena física inicial está integrada; los
umbrales y las pruebas pendientes se registran en el plan.

### Paso fijo, acumulación e interpolación

- La simulación inicial avanza con `dt = 1/60 s`. Un reloj monotónico mide
  el tiempo real; el reloj simulado solo avanza por pasos efectivamente
  ejecutados. Entrada, presentación y simulación tienen tiempos separados.
- En ejecución interactiva se añade el tiempo real transcurrido al
  acumulador y se ejecutan como máximo ocho pasos completos por frame. Cada
  paso usa exactamente `dt`; los comandos se aplican en orden determinista
  en el límite del paso.
- Si quedan pasos completos después del octavo, se descartan únicamente esos
  pasos completos del acumulador, se suma su duración a un contador de
  diagnóstico y se conserva la fracción menor que `dt`. La visualización del
  contador es opcional. No se aumenta `dt` ni se avanza el reloj simulado por
  tiempo descartado. Bajo sobrecarga se prioriza la respuesta de entrada y
  render sobre mantener el mismo tiempo simulado que el reloj real.
- Se conservan las poses física anterior y actual. El renderer interpola
  posición con `alpha = acumulador / dt` y orientación mediante slerp; no
  extrapola ni escribe las poses interpoladas en la física. Al inicializar o
  reiniciar, ambas poses son iguales. Esta interpolación puede añadir hasta
  un paso de latencia visual.
- El frame pacing espera eventos o presentación cuando proceda y evita un
  bucle de espera activa; no presupone que los FPS coincidan con 60 Hz ni que
  cada frame produzca un paso. Los diagnósticos distinguen tiempo de frame,
  pasos realizados y tiempo descartado.

El avance explícito de pruebas por N pasos ejecuta exactamente N pasos sin el
límite ni descartes del pacing interactivo. En pausa no se acumula tiempo ni
se muta la simulación, salvo por reset o single-step solicitados
explícitamente; se conserva el resto previo del acumulador y al reanudar se
reinicia la referencia del reloj. Un single-step en pausa ejecuta exactamente
un `dt`, sin consumir ni descartar el resto ni pasos adicionales, y
sincroniza las poses anterior y actual con la nueva pose para mostrarla
inmediatamente. Reset restaura el estado físico inicial, los parámetros y
la semilla documentados, incluidos los estados internos del solver; reinicia
el contador de pasos y el reloj simulado, descarta comandos pendientes del
escenario anterior, vacía el acumulador y sincroniza ambas poses visuales.

## Alternativas

- **2D Rapier con sprites/meshes planos:** menor costo inicial, pero no valida personajes, colliders ni cámara 3D y dificulta evolución posterior.
- **Vista ortográfica de un mundo 3D:** simple y legible, pero menos adecuada si se buscan efectos de profundidad, iluminación o movimientos laterales.
- **Vista perspectiva lateral:** conserva perspectiva y profundidad; requiere límites claros de campo de visión y cámara.
- **Plano Y/Z lateral con cámara sobre X:** alternativa futura válida si coincide mejor con assets o convenciones; no es la convención inicial X/Y.

## Consecuencias

### Positivas

- Permite reutilizar los mismos datos con cambio de cámara.
- Preserva la opción de ampliar movimiento fuera del plano.
- Hace que visualización, colisión y animación compartan transformadas reales 3D.
- Facilita pruebas físicas con una dimensión aislada.

### Negativas

- Se necesita aislar los grados de libertad no deseados.
- Errores de eje pueden producir movimientos fuera de vista.
- La ortografía/perspectiva necesita estrategias distintas para profundidad y raycasts.
- Assets pueden aparecer deformados si su escala o pivote no siguen las convenciones.

### Riesgos y mitigaciones

- **Movimiento fuera del plano:** bloquear automáticamente rotaciones y traslaciones con perfiles de escenario reproducibles.
- **Alineación incorrecta de cámara:** comparar posiciones físicas proyectadas y validar que dependen de X/Y o del plano elegido.
- **Deriva numérica:** medir Z, roll, yaw y penetración durante cada escenario largo.
- **Complejidad visual:** mantener una primera iluminación simple y posponer post-procesado.

## Criterios de aceptación

- El box cae y queda estable sobre el suelo en 10.000 pasos a 60 Hz.
- El desplazamiento máximo fuera del plano lateral inicial es <= 1 mm y la penetración con el suelo es <= 1 mm.
- Todas las poses, velocidades y aceleraciones del box siguen siendo finitas.
- Con un acumulador de `10.25 * dt`, un frame interactivo ejecuta ocho pasos,
  descarta `2 * dt`, conserva `0.25 * dt` y reporta `alpha = 0.25`; el reloj
  simulado avanza solo `8 * dt`.
- Con `8.75 * dt` se ejecutan ocho pasos, no se descarta tiempo y se conserva
  `0.75 * dt`. El contador suma los descartes de frames sucesivos.
- La pausa no cambia el estado, single-step ejecuta exactamente un paso y
  las pruebas de N pasos ejecutan exactamente N, independientemente del
  límite interactivo.
- La cámara conserva proporciones consistentes al cambiar el tamaño de ventana entre 1280x720 y 1920x1080.
- La profundidad puede ampliarse sin modificar los tipos centrales de pose o collider.
- La evaluación opcional de ragdoll puede omitirse sin afectar la aceptación de esta ADR.
