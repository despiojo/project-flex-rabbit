# Instrucciones para agentes

Motor de juego en Rust para Windows: mundo y física 3D (Rapier, fork local
parcheado), cámara lateral, render wgpu/Vulkan e inspector egui opcional. La
documentación se escribe en español; el plan en `plan\` está en inglés.

## Entorno

- Toolchain obligatoria: `+1.99.1-x86_64-pc-windows-msvc`. Usa siempre
  `--locked`.
- El fork de Rapier no está versionado. Si falta `third_party\rapier`,
  usa `.github\skills\motor-flex\scripts\prepare-rapier.ps1` desde la raíz
  para reutilizar la caché entre worktrees, o sigue la sección *Física* de
  `README.md` (tag `v0.36.1`, commit `3406750a…`,
  parche `friction-harness\solver-final.patch`).
- Cada crate en `crates\` es su propio workspace con su `Cargo.lock`; pasa
  `--manifest-path`.

## Validación

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\physics\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\tools\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\plugin-api\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc test --locked
```

Ejecuta solo los crates afectados. Los tests de `crates\tools` con
`--features integration` y la aplicación raíz necesitan Vulkan.

## Herramientas para agentes

- Servidor MCP `flex-motor` (`.mcp.json`, crate `crates\agent`): simulación
  headless sin GPU. Úsalo para experimentar y validar física.
- Skills en `.github\skills\`: `motor-flex` para preparar y validar el motor;
  `flex-scene-authoring` para escenas declarativas; `flex-experiment-authoring`
  para experimentos aislados; `flex-experiment-results` para registrar evidencia;
  `flex-polyhaven-import` para descargar y preparar modelos CC0 de Poly Haven;
  `flex-plugin-tools` al añadir o depurar herramientas MCP de plugins.
- Necesidades y etapas agentic: `docs\agentic.md`.

## Reglas

- La física tiene la autoridad del estado; render, interpolación y
  herramientas no lo mutan salvo con comandos explícitos.
- Diagnóstico y herramientas son opt-in y no cambian el comportamiento normal.
- No sobrescribas grabaciones ni mediciones existentes.
- Registra resultados y límites medidos en el README del experimento o en
  `docs\`; no afirmes lo que no se ha medido.
- Actualiza `plan\architecture-engine-foundation-1.md` y `docs\agentic.md`
  cuando cambie el estado de una tarea.
- En cada hito con cambios visuales o de render, revisa los gráficos en Nano Banana 3 a partir de una captura real del motor y persiste el prompt, las imágenes generadas y las sugerencias en `docs\visual-reviews\` (índice cronológico en `docs\visual-reviews\README.md`, sin sobrescribir revisiones previas).
