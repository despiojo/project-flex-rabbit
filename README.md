# project-flex-rabbit

Motor de juego propio en Rust, para Windows primero, con mundo y físicas 3D
y cámara lateral. El objetivo es explorar una animación procedural elástica
y reactiva.

La base de física rígida, el renderer Vulkan y las herramientas agentic
headless están implementados. El segundo prototipo jugable también está
implementado y validado headless; su aceptación visual live sigue pendiente.
El estado medido, los límites y el trabajo restante están en
[`plan`](plan/architecture-engine-foundation-1.md) y [`docs`](docs/).

Los experimentos aislados de [ragdoll](crates/ragdoll/README.md) y
[deformables](crates/deformables/README.md) documentan resultados y límites.
El ragdoll no es un requisito de aceptación de la base rígida.

El motor está pensado para ser usado por agentes de IA. Las necesidades y su
etapa están en [`docs/agentic.md`](docs/agentic.md); el servidor MCP headless
está en [`crates/agent`](crates/agent/README.md) y las instrucciones para
agentes en [`AGENTS.md`](AGENTS.md).

Los términos de dominio están en [`GLOSSARY.md`](GLOSSARY.md); las convenciones
espaciales y temporales, en [`docs/simulacion.md`](docs/simulacion.md).

Las escenas declarativas (`*.scene.json`) se validan y convierten en física
con [`crates/scene`](crates/scene/README.md), según el esquema publicado en
[`schemas/scene.schema.json`](schemas/scene.schema.json).

La skill [`flex-polyhaven-import`](.github/skills/flex-polyhaven-import/SKILL.md)
descarga y prepara modelos CC0 de Poly Haven con procedencia y texturas
conservadas. La escena opt-in `schemas\examples\polyhaven.scene.json` incluye
pato, caja y plataformas con materiales e iluminación direccional más
ambiente; no cambia el arranque. Las escenas que omiten `lighting` conservan
el render anterior. Los límites físicos medidos están en el README de
`crates/scene`. TASK-036–038 están validadas (2026-11-30),
incluida la prueba Vulkan ignorada
`render::tests::paused_vulkan_checker_lighting_and_arm_channels`; la captura
está en el álbum.

Los plugins nativos con capacidades declaradas se definen en
[`crates/plugin-api`](crates/plugin-api/README.md). Su host está disponible
opt-in en la aplicación y en `flex-mcp` headless.
La integración gráfica está pendiente de compilación y validación Vulkan; las
pruebas headless no demuestran el comportamiento de la ventana.

## Física

El arnés independiente de `friction-harness` prueba una corrección local
para Rapier 0.36.1 con movimientos restringidos a un plano. El fork no se
incluye en este repositorio: se prepara a partir del tag upstream y el parche
registrado aquí.

Desde PowerShell, con Git y la toolchain de Rust MSVC disponibles:

Para reutilizar la descarga de Rapier entre worktrees, ejecuta desde la raíz
`& .\.github\skills\motor-flex\scripts\prepare-rapier.ps1`. La skill
`motor-flex` explica la caché, la verificación y sus límites. Como alternativa,
puedes preparar el checkout directamente:

```powershell
git clone --branch v0.36.1 --depth 1 https://github.com/dimforge/rapier.git third_party\rapier
$base = git -C third_party\rapier rev-parse HEAD
if ($base -ne '3406750a38286a0d3c7d0f4be2f9d53153e81d90') { throw 'El tag Rapier no coincide con la base validada.' }
git -C third_party\rapier apply ..\..\friction-harness\solver-final.patch
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path friction-harness\Cargo.toml -- --nocapture --test-threads=1
```

GitHub Actions ([`ci.yml`](.github/workflows/ci.yml)) repite estos pasos
en `windows-latest` en cada push a `main` y en cada PR, y guarda la salida
de las pruebas como artefacto. Al publicar un tag `v*`, crea una release con
el parche, la salida de las pruebas y la licencia de Rapier. Si la release ya
está publicada, añade solo los archivos que faltan, sin modificar sus datos ni
sobrescribir archivos existentes. Si es un borrador, el proceso falla y
requiere publicarlo antes de reintentarlo.

La procedencia, los resultados y las limitaciones se detallan en
[`docs/dependencias.md`](docs/dependencias.md). La corrección no se ha
publicado en Rapier upstream.

## Motor

Después de preparar el fork anterior:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked
cargo +1.99.1-x86_64-pc-windows-msvc test --locked
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\physics\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\tools\Cargo.toml --features integration
```

La aplicación requiere Vulkan y muestra un error si no hay adaptador
compatible; todavía no hay fallback DX12. F1 activa o desactiva el inspector;
`--tools` lo activa al inicio. P pausa/reanuda (también Espacio en escenas sin
jugador), S ejecuta un paso
en pausa, R reinicia, N añade una caja y Escape cierra la ventana. F2 inicia
una medición de 300 segundos de pacing y física; otra pulsación la interrumpe.
Los informes JSON se guardan sin sobrescribir en `measurements` junto al
ejecutable; `FLEX_MEASUREMENTS_DIR` permite elegir otro directorio. Los tiempos
de presentación son intervalos de CPU, no tiempos de pantalla ni GPU.

### Playground y campaña 3D soft-body XPBD (`--soft-playground`, `--soft-campaign`)

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked -- --soft-playground
cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked -- --soft-campaign
```

Escena interactiva en **perspectiva 3D real** acoplada con [`crates/softbody`](crates/softbody/README.md):
criaturas volumétricas XPBD a 240 Hz (42 nodos, presión de gas 3D, fibras
musculares antipodales, malla Loop subdividida con absorción exponencial
Beer-Lambert y ojos físicos 3D proyectados sobre la superficie) frente a rampas,
balancín con contrapeso, túnel de `0,48 m` (`C`/`Ctrl`), cajas dinámicas
apiladas, muro adherente (`E`/`Shift`) con tendones 3D, muro de ladrillos
fracturable (`inflate`), estanque de olas con émbolo cinemático y tres
densidades de flotación, puente colgante de 6 tablones rasgable por tensión y
vórtice eólico con segunda criatura XPBD autónoma (`--soft-campaign` añade
selector de fases `1`/`2`/`3` y avance por meta con `Enter`; `Q`/`V` alterna
primer plano, `B` muestra músculos y enlaces). Las revisiones visuales de cada
hito se registran en [`docs/visual-reviews/README.md`](docs/visual-reviews/README.md).

### Plugins nativos opt-in

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --plugin-demo-gravity --tools
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --plugin-demo-gravity --agent-pipe flex-demo
```

La opción registra un ejemplo enlazado que aplica gravedad `[0, -4, 0]`
antes de cada paso fijo. No activa plugins por defecto y es incompatible con
`--renderer-probe`. Para controlar la segunda ejecución, inicia `flex-mcp`
con `--agent-pipe flex-demo` (sin la opción del ejemplo en el proxy).
Los integradores pueden registrar implementaciones de `Plugin` de confianza
en `PhysicalScene::enable_plugins`; se inicializan sobre la escena cargada.

Plugins WebAssembly en sandbox (AG-31), también opt-in:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --start-paused --plugin-wasm schemas\examples\plugins\wasm-rain.wasm --plugin-wasm-allow spawn_bodies --agent-pipe flex-wasm
```

`--plugin-wasm PATH` (repetible, máximo 8) carga un módulo `.wasm` local en el
mismo host. Por defecto no concede ninguna capacidad: `--plugin-wasm-allow`
recibe la lista permitida (`read_world`, `read_bodies`, `read_contacts`,
`read_diagnostics`, `command_world`, `command_bodies`, `spawn_bodies`).
`--plugin-wasm-fuel N` cambia el fuel por llamada (1.000.000 por defecto).
`--start-paused` arranca con la física en pausa, de modo que no se ejecuta ningún
paso automático ni ningún hook hasta que se reanuda. Límites y medidas en
[`crates/plugin-wasm/README.md`](crates/plugin-wasm/README.md).

Los comandos del inspector y live se aplican en orden en el hilo del
`EventLoop`; en el siguiente paso se ejecutan los hooks y después sus comandos
validados, tanto para frames como para S y `sim_step` en pausa. Un plugin
puede sustituir valores fijados por un comando anterior; el inspector refleja
la gravedad resultante y asigna IDs estables a las cajas nuevas. Se conserva
el límite de 64 cajas y se rechazan adiciones si se agotan los IDs. Fallos
de hooks y comandos rechazados aparecen en stderr y el inspector; `sim_step`
live también devuelve hasta 128 en `plugin_events` y cuenta el resto en
`plugin_events_omitted`, incluso al grabar frames.

Reset y carga de otra escena reemplazan el mundo pero no reinician el estado
ni los ticks de los plugins; no deben conservar IDs de cuerpos entre ambas.
Record/Save del inspector solo guardan parámetros, no el estado ni los
comandos de plugins; no garantizan reproducir sus efectos. `sim_record` y
`sim_replay` siguen siendo exclusivamente headless y se rechazan allí con
plugins. El código nativo no está aislado, puede bloquear el hilo o realizar
E/S y no tiene presupuesto de tiempo; no se ha medido su coste.

En escenas con jugador, A/D o flechas izquierda/derecha controlan el movimiento
horizontal y Espacio salta al pulsarlo mientras está apoyado. Las teclas se
mantienen hasta soltarlas; direcciones opuestas se cancelan y perder el foco
borra la entrada. P, S, R y N conservan sus funciones de depuración. La entrada
se aplica por paso físico, también en paso único; no por frame de render.
El jugador se dibuja amarillo y las plataformas estáticas moradas.

Para probar la porción jugable provisional:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene schemas\examples\prototype-level.scene.json
```

La meta se marca con un contorno verde; el resultado aparece en el título de
la ventana. R reinicia el nivel. La victoria o la caída quedan registradas
hasta reiniciar, aunque la física sigue avanzando. La detección predeterminada
`center` conserva la evaluación por centro; las escenas que eligen
`swept_bounds` también barren el volumen del jugador entre pasos para metas,
recogidas y plano de caída. En control live, `sim_reset` conserva la escena
declarativa; la última entrada del teclado o de `sim_control` queda activa
hasta que otra la sustituya o se reinicie la simulación.

Para iniciar la campaña opt-in (tres niveles, sin cambiar el arranque
predeterminado):

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --campaign schemas\examples\campaign\campaign.json
```

En campaña, R reinicia el nivel y conserva el contador de caídas; Enter avanza
solo tras una victoria. Enter en el último nivel reinicia la campaña y sus
caídas. El título muestra nivel, estado, tiempo simulado y caídas. La campaña
headless se valida con `cargo +1.99.1-x86_64-pc-windows-msvc test --locked
--manifest-path crates\scene\Cargo.toml --test campaign`; rutas y límites
medidos están en [`crates/scene/README.md`](crates/scene/README.md).

La segunda campaña de habilidades es independiente y también opt-in (cuatro
niveles):

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --campaign schemas\examples\campaign-2\campaign.json
```

En sus niveles, A/D o flechas mueven, Espacio salta, Abajo/C mantiene
`squeeze`, Mayús izquierda/X mantiene `heavy` y **F** mantiene `melt` (una vez
desbloqueado); `stick` permite deslizarse y saltar desde una pared al empujar
hacia ella. R reinicia el nivel y Enter avanza después de ganar. El título
indica nivel, resultado, tiempo, caídas y habilidades disponibles. Las rutas
headless ganan en 342, 514, 529 y 678 pasos; el nivel 3 necesita `heavy`
(caja en X=18,750 m), y el nivel 4 combina `melt`, rejillas permeables
(`permeable: true`, dibujadas como barrotes 3D cian), `heavy` y `stick`.
La campaña usa `appearance: "jelly"`: el jugador es la misma caja de
gameplay rodeada por una **piel de 20 partículas Rapier**. Cada partícula
está unida a su punto de reposo en la caja y a sus vecinas por juntas
elásticas de Rapier, y choca con el suelo, plataformas y cajas. Al aterrizar,
el suelo frena las partículas inferiores y la inercia aplasta y ensancha la
piel, que rebota y se recupera; la malla verde se reconstruye cada fotograma
con las posiciones físicas, sin escalas animadas. Con `melt` desbloqueado y
manteniendo **F**, el jugador reduce su altura (0,25×), atraviesa rejillas
permeables y rendijas muy bajas sin poder saltar ni activar `stick`/`heavy`,
y su piel se convierte en un charco azul que fluye con A/D; al soltar F, se
recompone en cuanto el núcleo sale de las rejillas y tiene espacio libre. El
título de campaña lista `melt (F)` en `Habilidades` cuando se ha obtenido.
La implementación y los límites medidos están en
[`crates/scene/README.md`](crates/scene/README.md).
El ensayo aislado de muelles y sus límites están en
[`crates/blob-experiment/README.md`](crates/blob-experiment/README.md).

En render, la segunda campaña usa `"theme": "diorama"` (PBR procedural en bloque biselado con mapa de sombras 2048×2048 PCF, HDR `Rgba16Float` con 4× MSAA, bloom, tone mapping ACES, ruinas parallax 2.5D, cristales/portal 3D y `jelly` translúcido con fluido metaball compacto). Con `--theme classic|diorama` puedes forzar el tema visual en cualquier escena sin alterar un solo bit de la física (`classic` sigue siendo el predeterminado).

Para el laboratorio aislado anterior, con presión SPH en 2D e independiente
de la campaña:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --features physics-blob -- --physics-blob
```

Este laboratorio opt-in usa 19 partículas Rapier, muelles de distancia y
contactos con el suelo a 240 Hz. A/D o flechas aplican fuerzas, Espacio aplica
un impulso de salto con apoyo, F elimina los enlaces y activa presión y
viscosidad SPH; R reconstruye la esponja. P pausa, N avanza un tick y B
muestra u oculta los enlaces.
La malla sigue las partículas: no hay escalas de aterrizaje ni correcciones
manuales de poses. En fase líquida no hay control dirigido ni salto.
Es un mundo aparte; la piel jugable de la campaña es `appearance: "jelly"`.
Con `--physics-blob --record target\traces\physical-blob.png` ejecuta y graba
un recorrido reproducible de caída, movimiento, salto y licuado; rechaza
rutas existentes y no admite otros argumentos de escena, plugins o pipe.

Con `--agent-pipe NAME` en la aplicación y en `flex-mcp`, `resources/read`
expone `measurements://live/pacing` (snapshot F2 y último informe terminado,
solo en memoria) y `measurements://live/memory` (working set y commit privado
reales del proceso gráfico Windows, en bytes). Leer no inicia F2, no avanza
física ni reinicia clocks. Headless no anuncia estas URI y devuelve
`live_required`; no lee informes del disco. Contrato y límites en
[`crates/agent/README.md`](crates/agent/README.md#mediciones-live-ag-13).

### Galería de escenas declarativas

Ejecuta `cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --tools`
(o pulsa F1). En **Declarative scenes**, elige un ejemplo y pulsa
**Load example**: caja base, torre de ocho cajas, rebote, deslizamiento,
cadena articulada, lluvia de 48 cajas o nivel prototipo. El selector no carga por sí solo.
La carga conserva la pausa; **Restart example** o R restaura el JSON
original, con sus dimensiones, materiales, locks y uniones. F1 oculta el
inspector para observar la escena; F2 permite comparar el coste CPU y pacing.

Los JSON de la galería están en `schemas\examples` y se incorporan al compilar:
tras modificarlos hay que recompilar la galería. Para cargar un archivo externo
y recargarlo sin recompilar, usa las opciones siguientes.
Las descripciones indican qué observar y qué overlays activar. Las medidas
y límites (incluido el solape transitorio del ejemplo de rebote) están en
[`crates/scene/README.md`](crates/scene/README.md). No son un benchmark GPU.
Record/Save y Reset to draft siguen guardando solo una configuración de caja,
no el mundo declarativo; esas acciones abandonan la base de reinicio del ejemplo.

### Archivo de escena y recarga opcional

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene schemas\examples\stack.scene.json
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene schemas\examples\stack.scene.json --watch-scene --tools
```

`--scene PATH` carga un documento `flex-scene` v1 al arrancar, mediante la
misma sustitución explícita que la galería. `--watch-scene` requiere esa ruta
y activa sondeo de contenido cada 250 ms, con debounce de 250 ms sin nuevos
cambios observados. No se abre ningún watcher por defecto; sin esa opción
solo se lee al arrancar. No se añade ninguna dependencia.

La recarga se aplica en el límite de comandos del EventLoop, fuera del render
y del avance físico, incluso en pausa o con la ventana oculta. Conserva la
pausa, renueva los IDs del inspector y reconstruye geometría, materiales,
locks y uniones. R reinicia la última escena válida cargada, sin releer el
archivo. El watcher sigue asociado a la ruta original aunque se cargue un
ejemplo de la galería; su próximo cambio válido sustituye ese ejemplo.

Un archivo ausente, inválido o con más de 64 cajas no sustituye el mundo
actual (al arrancar se conserva la escena base). Se emite una línea JSON en
stderr con `file` y `errors`, cada error con `code`, `path` (JSON Pointer) y
`message`; F1 muestra el mismo informe en los avisos del inspector. El mismo
contenido rechazado no repite el error hasta otro cambio. Una carga válida
borra el informe. Límite de lectura: 1 MiB más un byte para detectar exceso;
las lecturas son síncronas, por lo que un archivo lento puede retrasar el
EventLoop. `--scene` es incompatible con `--renderer-probe`.

### Modelos de Blender

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene schemas\examples\blender-model.scene.json
```

Las escenas cargadas con `--scene` pueden referenciar modelos glTF 2.0
exportados desde Blender (*File > Export > glTF 2.0*, formato `.glb`, +Y Up,
*Apply Modifiers*, sin Draco). Un cuerpo `"shape": {"type": "mesh", "model":
"models/x.glb", "object": "Rock"}` colisiona con la envolvente convexa del
objeto; una entrada de `meshes` es geometría estática y admite formas
cóncavas (trimesh). Las rutas son relativas al archivo de escena y no pueden
salir de su directorio. Los cuerpos dinámicos deben tener su origen en el
centro del objeto. Usa sólidos cerrados: la cámara lateral no ve las
superficies abiertas extruidas en Z. La iluminación opt-in dibuja los
materiales metallic-roughness y texturas PNG/JPEG con UV0; se ignoran las
animaciones y `--watch-scene` no detecta cambios en el `.glb`. Formato y
medidas en [`crates/scene/README.md`](crates/scene/README.md), importador en
[`crates/model/README.md`](crates/model/README.md).

### Showcase de hito

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene schemas\examples\showcase.scene.json
```

Esta escena opt-in reúne geometría glTF importada (pato, caja, tabla y roca),
un brazo de dos bisagras, movimiento y salto del jugador, plataforma
rebotadora y meta. A/D o las flechas y Espacio controlan al jugador; no se
incorpora a la galería ni cambia el arranque. Es una demostración de
integración, no una prueba de precisión: la geometría dinámica convexa tiene
solape transitorio medido por encima de TEST-004. Como la escena omite
`lighting`, conserva sus colores de diagnóstico. Prueba headless y límites en
[`crates/scene/README.md`](crates/scene/README.md); evidencia visual en
el [recorrido APNG](docs/album/2026-11-30-task-039-showcase-route.png) y el
[índice del álbum](docs/album/README.md).

El escenario inicial usa física 3D con movimiento restringido a XY. El
inspector modifica parámetros mediante comandos explícitos y permite dibujar
colliders, contactos, velocidades, sueño y ejes de centros de masa. No hay joints en
la escena base; para joints de impulso o multibody, el dibujo de depuración
representa sus anclajes reales y la línea entre ellos. El inspector puede guardar y cargar configuraciones con nombre en
`recordings` bajo el directorio de trabajo; nunca sobrescribe una grabación
existente. La semilla es una etiqueta sin generación aleatoria, no se graban
las cajas añadidas ni el historial de acciones y la selección se limita a la
primera caja. La captura de profundidad y el procedimiento visual están en
[`baseline`](baseline/renderer-depth-baseline.png) y
[`docs/validacion-visual.md`](docs/validacion-visual.md).

## Control agente del proceso gráfico

En Windows, `--agent-pipe NOMBRE` activa una named pipe local; sin ese argumento
no se abre IPC ni se inicia su hilo. En dos terminales, con el mismo nombre:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --agent-pipe flex-demo
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\agent\Cargo.toml --bin flex-mcp -- --agent-pipe flex-demo
```

El segundo proceso sigue hablando MCP por stdio, pero las llamadas se ejecutan
contra la física de la ventana, no una simulación alternativa. `.mcp.json`
mantiene el modo headless por defecto. `sim_pause` controla el reloj y
`sim_step` requiere pausa (1–60 pasos por llamada); el mundo vivo admite hasta
64 cajas. El render lee poses y dimensiones de ese mundo. Los comandos se
revalidan en el hilo del `EventLoop`, fuera de pasos físicos y del render,
también cuando la ventana está pausada u oculta.

Las grabaciones y Reset to draft conservan su contrato de configuración
de una caja; R/Restart example reconstruye el ejemplo activo. Para reconstruir el escenario completo enviado por el agente,
use `sim_reset`. No hay grabación/replay live. Los recursos y prompts de AG-22
son un catálogo estático, no observaciones del mundo vivo. Límites, errores y
evidencia en [`crates/agent/README.md`](crates/agent/README.md) y
[`docs/agentic.md`](docs/agentic.md).

## Código de terceros

El parche modifica código de [Rapier](https://github.com/dimforge/rapier),
distribuido bajo Apache License 2.0. Su licencia se conserva en
[`third_party/licenses/rapier-LICENSE`](third_party/licenses/rapier-LICENSE).
