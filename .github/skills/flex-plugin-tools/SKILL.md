---
name: flex-plugin-tools
description: Añadir o depurar herramientas MCP aportadas por plugins Rust del motor. Usar al implementar `Plugin::mcp_tools`, `call_mcp_tool` o cambios de catálogo en `flex-mcp`.
---

# Herramientas MCP de plugins

## 1. Leer el contrato

Consulta `crates\plugin-api\README.md` (AG-34), `crates\agent\README.md` y
ADR 0006. Usa la skill `motor-flex` para toolchain, Rapier y validación. El
host de esta skill es el servidor MCP headless; la aplicación gráfica aún no
lo integra.

## 2. Definir la herramienta

Implementa `Plugin::mcp_tools` y `Plugin::call_mcp_tool` en el plugin enlazado:

- Devuelve nombres locales, no nombres globales: el host publica
  `plugin.<manifest.name>.<local_name>`. El nombre local es un segmento ASCII
  `[a-z][a-z0-9-]*`, sin punto ni guion final, de hasta 56 bytes.
- Declara solo las capacidades necesarias en el manifiesto. En la llamada,
  lee exclusivamente desde `ToolContext::world()` y encola mutaciones con
  `ToolContext::submit`; nunca accedas a `Simulation` directamente.
- Valida tipos, campos desconocidos, rangos y finitud de los argumentos en
  el propio plugin. El host verifica que sean un objeto JSON y limita su
  tamaño, pero no interpreta el JSON Schema. Devuelve
  `PluginError::InvalidArguments` para errores recuperables.
- Devuelve un objeto JSON compacto de hasta 65.536 bytes. Si el callback
  falla, se rechaza su resultado o supera ese límite, el host no aplica los
  comandos que el callback había encolado. Un rechazo físico posterior puede
  dejar aplicados comandos anteriores; el error comunica `applied_commands`.
- Respeta los límites de contrato: 16 herramientas por plugin, 128 por host,
  descripción de 1–1.024 bytes UTF-8 y esquema de objeto de hasta 8.192 bytes.
  Los límites no aíslan el uso de CPU, memoria ni E/S del plugin nativo.

## 3. Cambiar el catálogo

Modifica el estado del plugin y llama a `tools_changed()` en `StepContext` o
`ToolContext`. El host vuelve a validar el catálogo de forma transaccional:
un error o pánico de registro falla el plugin y retira sus herramientas. Los
cambios idénticos no generan una revisión nueva. No cargues DLLs ni afirmes
aislamiento sandbox; WASM es AG-31.

En `flex-mcp`, el cliente recibe `notifications/tools/list_changed` solo
después de `notifications/initialized`. Una llamada MCP envía primero su
respuesta y después una notificación agrupada. Al integrar `Server`
directamente, consume `take_notification()` después de cada mensaje o llamada.

## 4. Probar y documentar

Añade pruebas de contrato para namespace, capacidad, argumentos límite,
errores/pánicos, comandos rechazados y notificaciones. Valida solo crates
afectados, con turno de compilación exclusivo y `-j 1` cuando exista
contención:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked -j 1 --manifest-path crates\plugin-api\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc test --locked -j 1 --manifest-path crates\agent\Cargo.toml
```

Documenta límites y resultados medidos sin modificar grabaciones existentes.
