# flex-agent

Servidor MCP por stdio (`flex-mcp`) que expone la simulación headless de
`flex-physics` a agentes. No necesita GPU ni ventana. Contexto y etapas en
[`docs/agentic.md`](../../docs/agentic.md) y
[ADR 0005](../../docs/adr/0005-interfaz-agentic.md).

## Ejecución

Requiere el fork parcheado en `third_party\rapier` (ver `README.md`).

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\agent\Cargo.toml --bin flex-mcp
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml
```

`.mcp.json` en la raíz registra el servidor como `flex-motor`. stdout solo
contiene mensajes JSON-RPC, uno por línea; los diagnósticos van a stderr.

## Protocolo

Implementa `initialize` (revisiones 2025-06-18, 2025-03-26 y 2024-11-05),
`ping`, `tools/list` y `tools/call`. No admite lotes, recursos, prompts ni
notificaciones del servidor.

| Herramienta | Efecto |
|-------------|--------|
| `sim_create` | Sustituye la simulación por un escenario nuevo. |
| `sim_reset` | Reconstruye el escenario y elimina cajas añadidas y fallos. |
| `sim_step` | Avanza N pasos fijos (máx. 36.000) y devuelve penetración máxima, \|Z\| máximo, velocidad máxima y diagnósticos. |
| `sim_state` | Diagnósticos, suelo y estado de cada caja. |
| `sim_add_box` | Añade una caja dinámica restringida al plano XY (máx. 1.000 cajas). |
| `sim_configure` | Cambia gravedad, paso fijo o iteraciones; valida todo antes de aplicar. |
| `sim_set_box_properties` | Cambia material, amortiguación o CCD de una caja. |
| `sim_contacts` | Contactos reales de Rapier del último paso (máx. 4.096). |
| `sim_record` | Inicia o finaliza una grabación de comandos; empezar reconstruye el escenario base vigente. |
| `sim_replay` | Reproduce una grabación compatible y devuelve estado final y hash FNV-1a de 64 bits. |

`sim_state` informa pasos y segundos simulados en `diagnostics`. Las
grabaciones incluyen la versión de `flex-physics`, limitan la secuencia a
10.000 comandos y 8 MiB, y se invalidan si falla un comando de mutación.
El replay valida en una simulación aislada y solo sustituye el estado actual
si termina por completo; el hash es una comparación local, no una promesa de
determinismo entre plataformas o versiones.

Los fallos de herramienta devuelven `isError: true` y
`structuredContent.error.code`: `invalid_arguments`, `invalid_configuration`,
`unknown_box`, `limit_exceeded`, `recording_invalidated` o `invalid_state`.
Si `sim_step` falla, el error incluye en `data` las métricas hasta el paso
fallido. Los errores de protocolo usan códigos JSON-RPC (-32700, -32600,
-32601, -32602).

Unidades: metros, segundos y radianes; cuaterniones `[x, y, z, w]`; la cara
superior del suelo está en Y=0. Los ids de caja son índices en orden de
creación. Las herramientas no hacen E/S de ficheros ni red.

## Límites

- Una simulación por proceso; no hay persistencia entre sesiones.
- Solo cajas y suelo; joints, ragdoll y deformables no están expuestos.
- No controla la aplicación con ventana (etapa 1 de `docs/agentic.md`).
