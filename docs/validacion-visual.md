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
todo el intervalo. La ejecución posterior amplía estas mediciones.

## Pacing y memoria: ejecución de 300 segundos

Con la revisión `8f6f7de`, perfil `debug`, Rust MSVC 1.99.1, RTX 4090,
controlador NVIDIA 621.40, Vulkan FIFO, superficie Bgra8UnormSrgb y ventana
1280×720, se midió la escena de una caja ya asentada, con el inspector desactivado.
El informe completo está en [`baseline/pacing-8f6f7de.json`](../baseline/pacing-8f6f7de.json).

Se registraron 17.026 llamadas de presentación y 18.000 pasos físicos, sin
tiempo de simulación descartado, reintentos, pausas ni cambios de escenario o
tamaño registrados. La media y el p95 de los 17.025 intervalos entre retornos
de presentación fueron 17,621 y 17,956 ms; la media de CPU por paso físico
fue 0,046 ms y el p95 de los promedios por invocación fue 0,059 ms. No son
tiempos de GPU ni mediciones de FPS o presentación real en pantalla. El
informe no registró oclusión, pero Windows no detecta todas las ventanas
cubiertas; solo se observó la escena al principio y al final.

Un muestreador independiente recogió memoria del mismo proceso cada unos
31 segundos, entre 1,74 y 312,05 segundos desde su propio inicio, sin
sincronización exacta con F2. La memoria privada pasó de 375.451.648 a
375.930.880 B y el working set de 145.358.848 a 146.092.032 B. Los
contadores WDDM por proceso permanecieron en 261.668.864 B de memoria GPU
dedicada y 43.655.168 B de memoria compartida en las 11 muestras; no
garantizan representar todas las reservas del controlador. Las muestras
originales están en [`baseline/memory-8f6f7de.json`](../baseline/memory-8f6f7de.json).
Esta ejecución no sustituye las capturas a ambas resoluciones ni las pruebas
de redimensionamiento y recuperación visual.

Con la revisión `2f7c551` se observó además la escena al maximizar y restaurar
la ventana; la caja y el suelo siguieron visibles y se recuperó la proporción.
Esta observación no conservó capturas, no verificó un tamaño exacto de
1920×1080 ni cubrió minimizar y restaurar.
