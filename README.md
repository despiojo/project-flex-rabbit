# project-flex-rabbit

Motor de juego propio en Rust, para Windows primero, con mundo y físicas 3D
y cámara lateral. El objetivo es explorar una animación procedural elástica
y reactiva.

El proyecto está en sus primeras fases. El plan y las decisiones técnicas
están en [`plan`](plan/architecture-engine-foundation-1.md) y
[`docs`](docs/).

Los experimentos aislados de [ragdoll](crates/ragdoll/README.md) y
[deformables](crates/deformables/README.md) documentan resultados y límites.
El ragdoll no es un requisito de aceptación de la base rígida.

El motor está pensado para ser usado por agentes de IA. Las necesidades y su
etapa están en [`docs/agentic.md`](docs/agentic.md); el servidor MCP headless
está en [`crates/agent`](crates/agent/README.md) y las instrucciones para
agentes en [`AGENTS.md`](AGENTS.md).

Las escenas declarativas (`*.scene.json`) se validan y convierten en física
con [`crates/scene`](crates/scene/README.md), según el esquema publicado en
[`schemas/scene.schema.json`](schemas/scene.schema.json).

## Física

El arnés independiente de `friction-harness` prueba una corrección local
para Rapier 0.36.1 con movimientos restringidos a un plano. El fork no se
incluye en este repositorio: se prepara a partir del tag upstream y el parche
registrado aquí.

Desde PowerShell, con Git y la toolchain de Rust MSVC disponibles:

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
`--tools` lo activa al inicio. Espacio o P pausa/reanuda, S ejecuta un paso
en pausa, R reinicia, N añade una caja y Escape cierra la ventana. F2 inicia
una medición de 300 segundos de pacing y física; otra pulsación la interrumpe.
Los informes JSON se guardan sin sobrescribir en `measurements` junto al
ejecutable; `FLEX_MEASUREMENTS_DIR` permite elegir otro directorio. Los tiempos
de presentación son intervalos de CPU, no tiempos de pantalla ni GPU.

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

Los resets y grabaciones del inspector conservan su contrato de configuración
de una caja; para reconstruir el escenario completo enviado por el agente,
use `sim_reset`. No hay grabación/replay live. Los recursos y prompts de AG-22
son un catálogo estático, no observaciones del mundo vivo. Límites, errores y
evidencia en [`crates/agent/README.md`](crates/agent/README.md) y
[`docs/agentic.md`](docs/agentic.md).

## Código de terceros

El parche modifica código de [Rapier](https://github.com/dimforge/rapier),
distribuido bajo Apache License 2.0. Su licencia se conserva en
[`third_party/licenses/rapier-LICENSE`](third_party/licenses/rapier-LICENSE).
