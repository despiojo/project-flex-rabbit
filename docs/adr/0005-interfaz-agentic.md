# ADR 0005: Interfaz agentic mediante MCP

- **Estado:** Aceptada para la etapa 0
- **Fecha:** 2026-11-28

## Contexto

El motor debe nacer preparado para que agentes de IA lo usen, validen y
extiendan. Ya existen dos piezas útiles: `flex-physics`, una simulación
headless con errores explícitos, y `flex-tools`, que define comandos validados
aplicados por el host en una frontera segura. Las necesidades y etapas están en
[`../agentic.md`](../agentic.md).

## Decisión

- Exponer el motor a agentes mediante el **Model Context Protocol (MCP)** sobre
  **stdio**, con JSON-RPC 2.0 delimitado por líneas.
- Implementar el servidor en un crate independiente, `crates/agent`
  (`flex-agent`, binario `flex-mcp`), que depende de `flex-physics` y no de la
  ventana, GPU ni egui.
- Implementar el subconjunto necesario de MCP (`initialize`, `ping`,
  `tools/list`, `tools/call`) con `serde_json`, sin runtime async ni SDK
  externo, mientras el alcance sea pequeño.
- Los errores de ejecución de una herramienta se devuelven como resultado con
  `isError: true` y un código estable, para que el agente pueda corregirse; los
  errores de protocolo usan códigos JSON-RPC.
- Las herramientas no hacen E/S de ficheros ni red en la etapa 0.

## Alternativas

- **SDK `rmcp`:** cubre más del protocolo, pero añade tokio y un conjunto de
  dependencias mayor que el servidor actual. Reconsiderar al añadir recursos,
  prompts, notificaciones o transporte HTTP.
- **API HTTP/REST propia:** no es descubrible por clientes MCP y exige
  autenticación desde el principio.
- **Solo CLI con ficheros JSON:** útil para CI, pero sin sesión con estado; un
  agente necesitaría recrear la simulación en cada paso.

## Consecuencias

- Cualquier cliente MCP puede crear escenarios, avanzar la simulación y leer
  métricas sin GPU.
- El protocolo se mantiene a mano; los tests de `crates/agent` fijan el
  contrato.
- El control de la aplicación con ventana (etapa 1) reutilizará el mismo
  modelo de herramientas a través de IPC local.

## Referencias

- [Model Context Protocol](https://modelcontextprotocol.io/specification)
- [Transporte stdio de MCP](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports)
