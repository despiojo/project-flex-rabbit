# Validación visual de la escena inicial

Este procedimiento es un criterio de aceptación; no acredita por sí solo
que se haya ejecutado ni que el renderer haya superado las comprobaciones.

1. En Windows, iniciar la escena con el backend Vulkan y las herramientas de
   depuración desactivadas. Registrar GPU, controlador, adaptador, backend,
   formato de surface y resolución; si no hay adaptador, registrar el error.
2. Con la misma escena inicial, capturar el área de la ventana a 1280×720 y
   1920×1080. Conservar las capturas sin escalar junto con la configuración
   y la versión probada. Comprobar que la caja y el suelo son visibles, que
   sus proporciones se mantienen y que no hay estiramiento al cambiar tamaño.
3. Comprobar con geometría superpuesta a distinta profundidad que la
   oclusión es coherente y no depende del orden de dibujo. Revisar colores,
   bordes, fondos y orientación frente a la escena de referencia; registrar
   cualquier clipping, parpadeo o variación de formato.
4. Redimensionar, minimizar y restaurar repetidamente. Verificar que la
   presentación se recupera, que el aspect ratio vuelve a ser correcto y que
   cualquier error de surface o device aparece de forma explícita.
5. Mantener el escenario durante 300 segundos. Registrar tiempos de frame,
   memoria al principio y al final, y cualquier error o crecimiento sostenido.
   Comparar el rendimiento con un baseline medido en el mismo hardware, sin
   presentar un valor no medido como resultado.

Los resultados y archivos de evidencia deben identificar la revisión exacta y
el escenario. Las comprobaciones de física y determinismo se realizan por
separado con los umbrales del plan.

## Medición de pacing

F2 inicia una medición optativa de 300 segundos; otra pulsación, cerrar la
ventana o un fallo la interrumpe. Se guarda un JSON nuevo en `measurements`
junto al ejecutable, o en el directorio indicado por `FLEX_MEASUREMENTS_DIR`.
Si falla la escritura, se informa del error y se conserva el informe en
memoria mientras la aplicación siga abierta.
Registrar aparte la revisión, el escenario y el perfil utilizados.

El informe incluye el adaptador, tamaño físico inicial y cambios de tamaño,
estado de visibilidad, pausas, activación de herramientas, reintentos y
cambios de configuración. Mide los intervalos de CPU entre retornos de
presentación, no timestamps de pantalla. El p95 de física corresponde a
promedios por invocación, no a cada paso individual; también registra tiempo
de simulación descartado. Windows puede no notificar todas las oclusiones.
No se miden memoria GPU, FPS de pantalla ni latencia de presentación real.

## Muestra de ejecución prolongada

En Windows, con la revisión de código `415fde8`, Rust MSVC 1.99.1, perfil
`debug`, RTX 4090, ventana de 1280×720, una caja y herramientas desactivadas,
se muestreó el proceso cada 30 segundos durante 300 segundos. La aplicación
seguía abierta y mostraba la escena al finalizar.

| Métrica del proceso | Inicio | 300 s |
|---|---:|---:|
| Memoria privada | 380.289.024 B | 381.231.104 B |
| Working set | 149.061.632 B | 150.806.528 B |
| CPU acumulada | 2,281 s | 28,438 s |

El incremento de memoria privada fue 942.080 B; las muestras intermedias no
mostraron crecimiento sostenido. Esto no mide memoria GPU, FPS ni percentiles
de frame, y no demuestra que la ventana estuviera visible y presentando durante
todo el intervalo. La validación completa de frame pacing y recursos sigue
pendiente.
