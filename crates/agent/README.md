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
`ping`, `tools/list`, `tools/call`, `resources/list`, `resources/read`,
`resources/templates/list`, `prompts/list` y `prompts/get`. No admite lotes,
suscripciones ni notificaciones del servidor. Recursos y prompts anuncian
`listChanged: false`; recursos también `subscribe: false`.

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

## Recursos y prompts (AG-22)

El catálogo se incorpora al compilar mediante una lista cerrada; no lee el
directorio de trabajo, grabaciones locales ni rutas proporcionadas por el
cliente. Leer recursos u obtener prompts no avanza, reinicia ni modifica la
simulación, ni altera una grabación activa. Los documentos corresponden al
checkout de compilación, no necesariamente al árbol de trabajo actual.

| URI | Contenido |
|-----|-----------|
| `flex://schemas/tool-inputs` | Objeto JSON indexado por nombre de herramienta con sus `inputSchema`, exactamente los de `tools/list`. No es un esquema general de escena. |
| `flex://scenarios/default` | Argumentos JSON completos del escenario predeterminado de `flex-physics` para `sim_create`, independientes del estado vivo. No es un escenario guardado. |
| `flex://adr/0001` a `flex://adr/0005` | Los cinco ADR del repositorio, como `text/markdown`. |
| `flex://experiments/ragdoll`, `flex://experiments/deformables` | README de los experimentos Rust aislados, no escenas ejecutables por MCP. |
| `flex://catalog/availability` | Disponibilidad y límites explícitos de los formatos y activos. |

`resources/read` requiere `{"uri":"flex://adr/0005"}` y devuelve
`contents: [{uri, mimeType, text}]`. Las URI se comparan literalmente, sin
interpretar rutas, decodificar ni acceder al sistema de ficheros. Una URI
desconocida devuelve -32002 e indica consultar `resources/list`.

`prompts/get` devuelve mensajes MCP de rol `user` con contenido de texto:

- `headless-experiment`: plantilla de instrucciones para diseñar, medir y
  documentar un experimento con los contratos existentes. Argumento opcional
  `steps`, cadena decimal de 1 a 36.000 (predeterminado `"600"`).
- `review-architecture`: revisión guiada contra un ADR incorporado. Argumento
  obligatorio `adr`, una de las cadenas `"0001"` a `"0005"`.

Ejemplo: `{"name":"headless-experiment","arguments":{"steps":"10000"}}`.
Los prompts no ejecutan herramientas. Los argumentos tienen un máximo de
128 bytes por nombre y valor; nombres desconocidos, argumentos extra, tipos
incorrectos y valores fuera de rango devuelven -32602 con una corrección
accionable. Las listas completas caben en una respuesta, sin `nextCursor`;
un cursor suministrado se rechaza con -32602. `resources/templates/list`
devuelve una lista vacía: no se anuncian plantillas de URI.

No hay escenarios guardados versionados disponibles ni
`schemas/scene.schema.json` (AG-20). El inspector guarda configuraciones locales
`ScenarioFile` versión 1 (`name`, `seed`, `parameters`); no son argumentos de
`sim_create` ni grabaciones de comandos `sim_record`. No se descubren ni
convierten implícitamente. Tampoco existe un formato declarativo de experimento
publicado: el prompt es una plantilla textual, y los README son guías de
reproducción. Añadir activos requiere cambiar el catálogo y recompilar.

## Límites

- Una simulación por proceso; no hay persistencia entre sesiones.
- Solo cajas y suelo; joints, ragdoll y deformables no están expuestos.
- No controla la aplicación con ventana (etapa 1 de `docs/agentic.md`).
