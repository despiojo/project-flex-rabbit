# Convenciones espaciales y temporales de la simulación

## Propósito

El diseño busca una sensación divertida y física reactiva con modelos 3D, pero una vista lateral legible. El motor no debe convertirse en un juego 2D basado en transformadas planas si eso impide reusar modelos, colliders y articulaciones 3D.

## Alcance

Estas reglas definen la convención inicial del mundo 3D lateral y el avance de
la simulación. No fijan futuras reglas de profundidad visual ni los grados de
libertad específicos de cada personaje.

## Convenciones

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

Los criterios de aceptación y sus resultados medidos están en
[`../plan/architecture-engine-foundation-1.md`](../plan/architecture-engine-foundation-1.md).

## Relación con la decisión de arquitectura

La decisión y sus alternativas están registradas en
[`adr/0002-mundo-3d-lateral.md`](adr/0002-mundo-3d-lateral.md).
