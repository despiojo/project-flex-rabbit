# Motor de juego

Lenguaje común para describir el contenido espacial y su evolución física. Distingue la descripción que se carga, las condiciones iniciales y el estado que avanza.

## Escena y simulación

**Escena**:
Descripción del contenido espacial y de juego que se quiere representar o cargar. Una escena declarativa puede definir un **escenario físico**, pero no es por sí misma la **simulación** en curso.
_Evitar_: escenario, al referirse al documento o a la composición completa.

**Escenario físico**:
Configuración inicial del mundo físico: condiciones como gravedad, cuerpos y sus relaciones antes de avanzar el tiempo.
_Evitar_: simulación, al referirse solo a las condiciones iniciales.

**Simulación**:
Evolución del estado físico a partir de un **escenario físico**. La física determina ese estado; las herramientas solo lo cambian mediante comandos explícitos.
_Evitar_: escena, al referirse al estado físico que evoluciona.
