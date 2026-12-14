# Motor agentic: necesidades y etapas

El motor debe poder ser usado, inspeccionado y extendido por agentes de IA con
las mismas garantías que una persona usando el inspector: comandos explícitos,
validados y aplicados en una frontera segura de simulación. Este documento
enumera las necesidades y la etapa en la que se aborda cada una. La decisión
de arquitectura está en [`adr/0005-interfaz-agentic.md`](adr/0005-interfaz-agentic.md).

## Prioridad: primer prototipo

La porción jugable pequeña está implementada, incluida una interacción
rebotadora: `step_two` aplica restitución 0.7 y se muestra naranja. La física
dispone de plataformas fijas y un controlador dinámico aplicado en cada paso;
la aplicación admite movimiento y salto con teclas mantenidas. `sim_control`
aplica entradas mantenidas y `sim_evaluate` admite secuencias de entrada para
ensayos headless. `prototype-level` incluye plataformas, jugador y meta. La
secuencia validada alcanza la meta en 233 pasos y se reproduce de forma
idéntica mediante MCP. El resultado se muestra en el título y R reinicia. La
física sigue siendo la autoridad y el diseño de juego aún no está decidido.
El [plan del primer prototipo](../plan/feature-game-prototype-1.md) añade
evaluación por paso, opciones de controlador y una campaña explícita opt-in.
La aplicación muestra nivel, estado, tiempo y caídas en el título; R reinicia
el nivel y Enter avanza tras ganar. El muestreo por centro sigue siendo el
predeterminado para conservar escenas existentes; `swept_bounds` es opt-in y
barre recogidas, meta y caída entre observaciones.

### Seguimiento — 2026-11-30

- [x] `prototype-level` con plataforma rebotadora y ruta reproducible
  headless (TASK-027–032); la grabación live muestra el recorrido, pero no se
  leyó el resultado de victoria en live.
- [x] TASK-005–009 añade opciones de controlador validadas en escena y MCP;
  las pruebas headless cubren coyote time, buffer, altura variable y
  compatibilidad bit a bit con los valores por defecto.
- [x] TASK-010–018 añade una campaña de tres niveles, rutas headless con
  controles negativos y progresión/HUD en la aplicación. Resultados y límites
  medidos están en [`crates/scene/README.md`](../crates/scene/README.md#campaña-resultados-headless-2026-11-30).
- [x] Importación de modelos glTF de Blender y mallas para render y física
  (TASK-033); medidas y límites en
  [`crates/scene/README.md`](../crates/scene/README.md#modelos-de-blender-medidas--2026-11-29).
- [x] Importador reutilizable de Poly Haven y escena opt-in con pato, caja y
  tabla (TASK-034), con procedencia, texturas conservadas y captura Vulkan.
- [x] TASK-035 conserva por primitiva normales, UV0, tangentes y materiales
  glTF, sin alterar la geometría física; los datos llegan a las poses de
  render. TASK-036–037 añaden texturas PNG/JPEG, shading metallic-roughness
  e iluminación opt-in (2026-11-30).
- [x] TASK-039 reúne importación glTF, bisagras, control de jugador, rebote y
  meta en `showcase.scene.json`; pasan las pruebas headless y la ruta real
  Vulkan alcanza la meta en 236 pasos. El APNG está en el
  [álbum](album/README.md); límites en `crates/scene/README.md`.
- [x] En la caída Poly Haven de 600 pasos, la predicción soft CCD opt-in de
  0,1 m y la frecuencia de contacto estático de 240 Hz reducen la penetración
  máxima de 56,359 a 2,741 mm, por debajo de los 5 mm de TEST-004. No se
  extrapola a otros impactos; medidas y límites en `crates/scene/README.md`.
  `sim_create` admite `static_contact_frequency_hz` y cada caja admite
  `soft_ccd_prediction`, también al añadirla con `sim_add_box`.
- [ ] Capturar en live la caída Poly Haven con estos ajustes; la regresión
  de precisión solo se ha validado headless.
- [x] TASK-036–038: texturas glTF, shading metallic-roughness y luz
  direccional más ambiente opt-in; la prueba Vulkan de TEST-013 pasa y hay
  captura en el álbum.
- [ ] Completar la aceptación visual y verificar el resultado del recorrido
  actualizado en live.
- [x] Aceptación live de la campaña (TASK-019/020): APNG guionizado en el
  álbum y, el 2026-12-01, el jugador resume la campaña con teclado en Vulkan
  como «todo correcto», sin detallar cada comprobación; el plan del prototipo
  queda completado.
  Detalles en
  [`crates/scene/README.md`](../crates/scene/README.md#campaña-prueba-con-teclado--2026-12-01).
- [ ] Exponer ragdoll y deformables cuando se integren (AG-24); el host de
  plugins nativos (AG-30) ya funciona opt-in en `flex-mcp` headless y en la
  aplicación gráfica.
- [ ] Continuar el experimento aislado de fluidos TASK-024: el intercambio
  manual de impulsos con Rapier se ha medido en 2D, pero el sólido sale del
  recipiente y no hay integración de producción. Detalles en
  [`crates/fluids/README.md`](../crates/fluids/README.md).
- [ ] Continuar TASK-018/020: un barrido de ganancias del hombro no alcanzó
  el objetivo ni completó la ventana de recuperación en los 27 pares
  ganancia/semilla. Límites y datos en `crates/ragdoll/README.md`.
- [ ] Continuar TASK-022/023: el control Z reduce la deriva en un impacto
  concreto, pero no la bloquea. El 2026-12-06 se midió independencia tras
  desgarro automático de tela sin contacto: respuesta Z de 0,068221495 m
  en la pieza impulsada y diferencia cero en la otra frente al control.
  Pasaron 18 pruebas debug, la prueba release repetible y Clippy
  `-D warnings`. Sigue sin resolverse el ensayo de fragmentos unidos que
  rompe una unión con unos 50 mm de penetración de manifold; la integración
  y otras cargas no están validadas. Captura del nuevo ensayo pendiente.
  Detalles y límites en
  `crates/deformables/README.md`.
- [x] Vistas opt-in para el álbum (2026-11-30): `--plugin-demo-balance-damper`
  ejecuta en live el controlador AG-32 junto a un control sin plugin, y
  `--trace PATH` reproduce trazas `flex-trace` exportadas por los
  experimentos aislados TASK-022/023, TASK-024 y TASK-018/020 sin tocar la
  física. Las cinco capturas están en el [álbum](album/README.md) y se
  identifican como reproducciones; AG-31 tiene captura live desde que la
  aplicación integra el host WASM (`--plugin-wasm`). Contrato en `crates/agent/README.md`.
- [x] `flex://catalog/availability` enumera los siete ejemplos; una prueba
  contrasta la lista con los recursos descubiertos.
- [x] El flujo de CI headless incluye las pruebas propias de `crates/model`.
  La versión actualizada del flujo aún no se ha ejecutado en GitHub Actions.
- [ ] Captura conservada del hito de importación en el
  [álbum](album/README.md).
- [x] Implementación headless del [segundo plan del prototipo](../plan/feature-game-prototype-2.md)
  (fases 1–6, 2026-12-11): habilidades físicas, recogidas y progreso opt-in,
  blob solo de render, cámara horizontal y campaña de tres niveles. La campaña
  gana en 342/458/532 pasos; idle y rutas sin la habilidad requerida no ganan
  en 900 pasos, y la caja pesada supera X=17 m. Pruebas y validación de escenas
  pasan en Windows MSVC. MCP valida estos campos, pero no evalúa gameplay.
- [x] El experimento aislado de muelles completa cuatro variantes durante
  3.600 pasos sin cuarentena ni estados no finitos. El estiramiento máximo
  relativo es 0,74–0,98 y el caso 12/800 alcanza 215,175 m/s en el ensayo del
  escalón; se conserva Approach A. Datos, método y límites en
  [`crates/blob-experiment/README.md`](../crates/blob-experiment/README.md).
- [x] Validación headless final: 72 pruebas raíz, 14 de la biblioteca agent y
  1 del experimento de blob pasan; el formato y clippy estricto `--all-targets`
  de physics, scene, agent, blob-experiment y la raíz pasan. Las cinco pruebas
  live siguen ignoradas porque requieren Vulkan y escritorio interactivo.
- [x] Documentación española de habilidades, apariencia, cámara, recogidas,
  campaña y comandos MCP actualizada; ambos planes mantienen el estado
  pendiente de aceptación visual.
- [x] Banco visual opt-in de aterrizaje: Euler alcanza el límite 102 veces;
  la esponja analítica rebota un 4,06 % y se asienta en 11 pasos. Hay un
  APNG fuera del motor y una traza; no cambia el personaje jugable.
- [x] El perfil `sponge` del banco se integró como apariencia opcional
  de la segunda campaña. Se corrigió el dibujo del blob en escenas sin
  mallas iluminadas. En Vulkan se verificaron salto, aterrizaje y
  `squeeze`; la aceptación de la campaña por teclado sigue pendiente.
- [x] Laboratorio opt-in `--features physics-blob -- --physics-blob`:
  deformación por muelles y contactos Rapier de 19 partículas a 240 Hz,
  movimiento por fuerzas, salto por impulso y transición a SPH 2D retirando
  enlaces sin cambiar poses o velocidades. La penetración máxima del ensayo
  caída/reposo/licuado es 2,230 mm y la deriva Z es nula. Cinco pruebas nuevas
  cubren contacto frente a caída libre, control, continuidad, repetición y
  momento lineal. Hay un APNG Vulkan real de 301 fotogramas en el
  [álbum](album/README.md); no es la apariencia `sponge` ni reemplaza todavía
  al jugador rígido de la campaña. Método y límites en el README del
  experimento; la aceptación humana por teclado sigue pendiente.
- [x] Piel Rapier jugable (`appearance: "jelly"`, `ControllerSpec::soft_body`):
  20 partículas con juntas hacia el núcleo y entre vecinas rodean la caja del
  jugador de la segunda campaña. Al caer desde 2,5 m la piel se aplasta un
  25 % por contacto con el suelo y recupera la forma; con F (o `melt` en
  `sim_control`) se licúa en un charco de 1,125×0,239 m que sigue al núcleo y
  se recompone con 12,5 mm de error. Las rutas ganan en 342/514/529 pasos.
  Prueba Vulkan y APNG de 228 fotogramas en el [álbum](album/README.md);
  medidas en `crates\scene\README.md`. Falta la aceptación por teclado.
- [x] `melt` jugable y rejillas permeables (2026-12-12): `Abilities::melt` pasa
  a ser la 4.ª habilidad desbloqueable (`start_abilities`, `pickups`,
  `sim_set_abilities`, HUD `melt (F)`). Al mantener `melt` (F), el jugador
  reduce altura (0,25×), velocidad (0,65×) y masa (0,1×), desactiva salto,
  `stick` y `heavy`, atraviesa plataformas `permeable: true` (rejillas 3D cian)
  y espera espacio libre antes de re-solidificarse; en `jelly`, las partículas
  rezagadas conservan paso libre por rejillas hasta volver a su punto de
  reposo. El nivel 4 de `campaign-2` («La rejilla fluida») gana en 678 pasos
  headless (682 pasos en captura live Vulkan de 354 fotogramas a 640×360 en el
  [álbum](album/README.md)) y falla en `idle` o sin `melt`, `heavy` o `stick`.
  Validación del 2026-12-12: `physics` 69, `scene` 36, `agent` 75, raíz 76,
  `live_capture::jelly_skin_lands_and_melts_in_vulkan_from_rapier_particles` y
  clippy estricto `--all-targets` OK. Sigue pendiente la aceptación humana por
  teclado (TASK-023) y las capturas pendientes de TASK-022 y TASK-024.
- [ ] Capturar los APNG de TASK-022 y TASK-024 en el álbum. La traza headless
  existe en `target\traces`; el servidor `flex-motor` conectado solo expone
  `sim_record`, no `frame_record` ni `frame_screenshot`, por lo que no se
  fabricaron capturas.

## Principios

- **Mismo contrato para personas y agentes.** Un agente no tiene acceso
  privilegiado: usa observaciones inmutables y comandos validados, como
  `flex-tools`.
- **Headless primero.** Todo lo que no requiere GPU debe funcionar sin ventana,
  en CI y en máquinas sin Vulkan.
- **Datos, no capturas de pantalla.** Las respuestas son JSON estructurado con
  unidades explícitas; las imágenes complementan, no sustituyen.
- **Errores accionables.** Cada error tiene un código estable y un mensaje que
  permite al agente corregir la llamada.
- **Límites por defecto.** Pasos por llamada, número de cuerpos y E/S están
  acotados; ampliar capacidades es una decisión explícita.

## Necesidades por etapa

Estado: ✅ hecho, 🚧 en curso, ⏳ pendiente.

### Etapa 0 — Base agentic sobre la simulación headless (ahora)

Depende solo de `flex-physics`, que ya existe y no necesita GPU.

| ID | Necesidad | Entregable | Estado |
|----|-----------|------------|--------|
| AG-01 | Instrucciones para agentes: comandos de build/test, toolchain, convenciones y límites del repositorio. | `AGENTS.md` | ✅ |
| AG-02 | Protocolo de observación y comandos serializable en JSON, con validación y códigos de error estables. | `crates/agent` | ✅ |
| AG-03 | Servidor MCP por stdio que crea escenarios, avanza pasos, consulta estado, contactos y diagnósticos, y modifica parámetros. | binario `flex-mcp` | ✅ |
| AG-04 | Métricas de validación agregadas por ejecución (penetración, deriva Z, velocidad máxima, estado inválido) equivalentes a TEST-003/004. | herramienta `sim_step` | ✅ |
| AG-05 | Registro del servidor MCP en el repositorio para que los clientes lo descubran. | `.mcp.json` | ✅ |
| AG-06 | Skill reutilizable para preparar el entorno, validar cambios y experimentar con la simulación vía MCP. | `.github/skills/motor-flex/SKILL.md` | ✅ |
| AG-07 | Tests del protocolo sin GPU que fijen el contrato JSON-RPC/MCP. | `crates/agent/tests` | ✅ |

### Etapa 1 — Control del motor en ejecución

Requiere la aplicación con ventana estable (fases 2–4 del plan).

| ID | Necesidad | Entregable propuesto | Estado |
|----|-----------|----------------------|--------|
| AG-10 | Puente IPC local (named pipe en Windows) entre `flex-mcp` y la aplicación en ejecución, reutilizando el mismo protocolo; desactivado por defecto como `--tools`. | `--agent-pipe NOMBRE` en ambos procesos | ✅ |
| AG-11 | Aplicar comandos del agente en la misma frontera segura que los del inspector, con rechazo y revalidación contra el mundo vivo. | eventos acotados del `EventLoop`, ejecución en `PhysicalScene` | ✅ |
| AG-12 | Captura de frame (color y profundidad) como recurso MCP para validación visual automatizada. | herramienta `frame_capture` | ✅ |
| AG-13 | Exponer mediciones de pacing y memoria como recursos MCP en lugar de solo ficheros. | recursos `measurements://` | ✅ |
| AG-14 | Replay determinista: grabar la secuencia de comandos y comprobar un hash del estado final. | `sim_record`/`sim_replay` en `flex-mcp`; mismo toolchain/plataforma/engine version | ✅ |
| AG-15 | Documentar hitos visualmente: capturas e imágenes animadas a fichero para el álbum de evolución. | herramientas live `frame_screenshot` y `frame_record`; `docs/album/` | ✅ |

### Etapa 2 — Escena y contenido editables por agentes

El formato actual amplía los escenarios de una caja con ids, articulaciones
revolute/spherical, plataformas y mallas (en línea o importadas de Blender
como glTF 2.0 mediante `crates/model`); no admite otros tipos de cuerpo.

| ID | Necesidad | Entregable propuesto | Estado |
|----|-----------|----------------------|--------|
| AG-20 | Formato de escena declarativo con JSON Schema publicado, validable sin ejecutar el motor. | `schemas/scene.schema.json`, `crates/scene` (`flex-scene validate`); galería y `--scene` en la aplicación, recurso MCP y `sim_load_scene` headless | ✅ |
| AG-21 | Recarga en caliente de escenas y parámetros con informe de errores estructurado. | `--scene PATH`, `--watch-scene` opcional, debounce y sustitución transaccional en EventLoop; JSON en stderr/inspector | ✅ |
| AG-22 | Recursos y prompts MCP: esquemas, ADR, escenarios guardados y plantillas de experimento. | catálogo cerrado `resources/list`/`read`, `prompts/list`/`get`, con `flex://schemas/scene` y los siete ejemplos `flex://scenes/examples/*` | ✅ |
| AG-23 | Skills de autoría: crear escenario, añadir experimento aislado, registrar resultados e importar assets de Poly Haven. | `flex-scene-authoring`, `flex-experiment-authoring`, `flex-experiment-results`, `flex-polyhaven-import` | ✅ |
| AG-24 | Joints, ragdoll y deformables expuestos en el protocolo cuando se integren en la escena. | `sim_load_scene` headless y live con uniones revolute/spherical; faltan ragdoll y deformables | 🚧 |

### Etapa 3 — Extensibilidad: plugins y comportamiento

Requiere API interna estable entre núcleo, física, escena y render (PAT-001).

| ID | Necesidad | Entregable propuesto | Estado |
|----|-----------|----------------------|--------|
| AG-30 | Sistema de plugins nativo: trait de registro, ciclo de vida y capacidades declaradas. | `crates/plugin-api`, [ADR 0006](adr/0006-plugins-nativos.md); host opt-in en `flex-mcp` headless y en la aplicación gráfica (live y `frame_record`); sin carga dinámica | 🚧 |
| AG-31 | Plugins de terceros o generados por agentes en sandbox (WASM) con límites de CPU, memoria y sin E/S implícita. | Adaptador opt-in `crates/plugin-wasm` con pruebas adversariales; integrado opt-in en la aplicación (`--plugin-wasm`) con captura live y en `flex-mcp` headless con la misma lista permitida; el fuel no acota el tiempo real | ✅ |
| AG-32 | Comportamientos y controladores (animación procedural, balance) definidos como plugins evaluables. | Ejemplo opt-in de amortiguamiento semiactivo evaluado en `crates/plugin-api` y ejecutable live con `--plugin-demo-balance-damper` (captura en el álbum); equilibrio activo y animación procedural pendientes | 🚧 |
| AG-33 | Bucle de optimización con agente en el bucle: proponer parámetros, ejecutar headless, puntuar con métricas objetivas. | herramienta `sim_evaluate` headless (el agente propone; sin búsqueda automática) | ✅ |
| AG-34 | Herramientas MCP aportadas por plugins, registradas dinámicamente con espacio de nombres. | Opt-in en `flex-mcp` headless con `tools/list_changed` y skill `flex-plugin-tools`; plugin-api 18, agent 65 y raíz 55 pruebas ok (2026-11-30); falta live | 🚧 |

### Transversal

| ID | Necesidad | Etapa |
|----|-----------|-------|
| AG-T1 | Seguridad: stdio local solamente, sin red, sin E/S de ficheros desde herramientas en etapa 0; límites de pasos y cuerpos. Toda capacidad nueva de escritura se activa explícitamente. | 0 en adelante |
| AG-T2 | Versionado del protocolo y de las herramientas; cambios incompatibles con nuevo nombre o versión. | 0 en adelante |
| AG-T3 | Trazabilidad: cada respuesta de estado incluye pasos y tiempo simulado; las grabaciones incluyen versión del motor. | 1 ✅ |
| AG-T4 | CI headless que ejecute los tests del protocolo y de física con el fork parcheado. | 1 ✅ |
| AG-T5 | Observabilidad: registro opcional de llamadas a herramientas en stderr o fichero, nunca en stdout. | 0 en adelante |

## Uso actual

Ver [`crates/agent/README.md`](../crates/agent/README.md) y la skill
[`motor-flex`](../.github/skills/motor-flex/SKILL.md).

### Alcance disponible de AG-22

El servidor publica los `inputSchema` existentes de `tools/list`, los seis
ADR, el escenario predeterminado de `flex-physics` como argumentos de
`sim_create`, el esquema de escena AG-20 (`flex://schemas/scene`), los siete
ejemplos declarativos de la galería (`flex://scenes/examples/{id}`) y los
README de ragdoll/deformables. Dos prompts de solo lectura
proporcionan una plantilla textual de experimento headless y una revisión de
ADR. Los activos se incorporan al compilar: no se exploran directorios ni se
leen rutas arbitrarias, y ninguna lectura modifica la simulación o grabación.
Las listas son finitas, sin paginación, suscripciones ni avisos de cambios;
`resources/templates/list` devuelve una lista vacía.

Los escenarios guardados versionados son esos siete ejemplos `flex-scene`,
incorporados al compilar; los id se comparan literalmente con la lista
cerrada. El texto de `flex://catalog/availability` enumera los siete,
incluido `prototype-level`, y una prueba lo contrasta con los recursos
descubiertos. Las configuraciones locales `ScenarioFile` del inspector son
distintas de `sim_create` y `sim_record`, y no se importan implícitamente.
Los experimentos aislados no tienen un formato declarativo publicado ni son
ejecutables mediante las herramientas de cajas. Los URI, argumentos, errores
y ejemplos están en [`crates/agent/README.md`](../crates/agent/README.md).

### Formato de escena (AG-20)

`schemas/scene.schema.json` (v1, `"format": "flex-scene"`) describe mundo,
suelo, cajas con id estable y uniones `revolute`/`spherical` entre cajas o
`world`. `crates/scene` lo valida sin GPU, acumula errores con JSON Pointer y
convierte explícitamente la escena en `Scenario` y `Articulation`; el CLI
`flex-scene validate` imprime un informe JSON. Los cuerpos son cajas o mallas
(envolvente convexa) y `meshes` añade geometría estática cóncava; ambas
pueden venir de un `.glb` o `.gltf` de Blender, que solo resuelven `--scene` y
`flex-scene validate`. MCP y `sim_load_scene` aceptan mallas en línea, no
referencias a modelos; la galería es un conjunto cerrado de ejemplos.
`sim_state` no informa de las mallas estáticas. No hay paso de
tiempo ni extensiones. No cambia `sim_create`, las grabaciones ni el
arranque. El inspector F1 ofrece siete ejemplos declarativos incorporados,
con selector y carga explícita: caída base, torre, rebote, fricción, cadena y
48 cajas, además del nivel prototipo. Cargar/reiniciar conserva pausa y
reconstruye geometría y uniones fuera del render; R reinicia el ejemplo
activo, mientras Record/Save/Reset to
draft mantienen su contrato de configuración de una caja. Los ejemplos se
validan con el esquema y se simulan 600 pasos headless; medidas y límites
en `crates/scene/README.md` (el rebote supera 5 mm de solape transitorio;
no es evidencia de TEST-004 ni de rendimiento GPU).
Las uniones sobre cajas con el bloqueo Z por
defecto divergen (documentado, no rechazado). Publicado como recursos MCP
(AG-22), cargable headless con `sim_load_scene` (AG-24) y desde archivo
con `--scene` y `--watch-scene` (AG-21).
Detalles en [`crates/scene/README.md`](../crates/scene/README.md).

### Plugins nativos (AG-30)

`crates/plugin-api` define el trait `Plugin`, un manifiesto con nombre
con espacio de nombres, versión del contrato y capacidades denegadas por
defecto, y `PluginHost`, que rechaza nombres inválidos, duplicados y
versiones ajenas con códigos estables. Ciclo de vida: registro → `init` →
`on_step` por paso fijo → `shutdown` en orden inverso. Los hooks solo leen
mediante una vista filtrada por capacidades y encolan comandos acotados
(64 por paso) que el host aplica tras todos los hooks, en la frontera previa
al paso, a través de la API validada de `Simulation`. Errores y pánicos
marcan el plugin como `Faulted` y descartan sus comandos del tick. `flex-mcp`
headless admite plugins nativos enlazados opt-in; mientras están activos
rechaza grabación y replay. No es un sandbox (AG-31), no hay carga dinámica
y las herramientas MCP de plugins (AG-34) solo existen en headless. La aplicación gráfica ejecuta el mismo
host opt-in (`--plugin-demo-gravity`) antes de cada paso de frame, manual o
live. Validado el 2026-11-30: physics 48, plugin-api 11, agent 58 y raíz 55
pruebas ok (5 live ignoradas); las 5 pruebas Vulkan ignoradas pasan, incluida
`live_plugin_is_opt_in_and_runs_during_recorded_steps`. Evidencia en el
álbum (AG-30). Sigue 🚧 por la carga dinámica. Tests, ejemplo `box_rain` y medidas en
[`crates/plugin-api/README.md`](../crates/plugin-api/README.md).

`crates/plugin-wasm` adapta módulos WASM al mismo host de forma opt-in
(AG-31), con autorización explícita de capacidades, fuel por llamada y
límites de memoria lineal, tablas, pila y recursión. Pasaron 28 pruebas,
incluidas 27 adversariales. No hay WASI ni importaciones arbitrarias; el fuel
no acota tiempo real ni la memoria total del proceso. Desde el 2026-11-30 la aplicación
gráfica lo integra de forma opt-in (`--plugin-wasm`, `--plugin-wasm-allow`,
`--plugin-wasm-fuel`): en live, un módulo en bucle infinito se agota en el tick
120 y solo ese plugin falla, mientras otro sigue creando cajas (APNG en el
álbum). `flex-mcp` headless acepta las mismas opciones con un cargador
compartido y ninguna herramienta MCP concede capacidades. Contrato, medidas y límites en
[`crates/plugin-wasm/README.md`](../crates/plugin-wasm/README.md) y
[ADR 0007](adr/0007-plugins-wasm.md).

### Evaluación de candidatos (AG-33)

`sim_evaluate` (solo headless) recibe de 1 a 16 candidatos (`scenario` de
`sim_create`, `scene` flex-scene v1 o `example`), un número común de pasos
(máx. 3.600) y un objetivo explícito `{metric, goal}`. Cada candidato se
simula en una `Simulation` propia: el mundo del servidor y la grabación
activa no cambian ni registran la llamada. Antes de simular se valida y
construye todo; entradas no finitas, campos desconocidos, objetivos no
admitidos y límites (256 cuerpos por candidato, Σ cuerpos×pasos ≤ 1.000.000)
rechazan la llamada completa con `candidate_index`. La puntuación es el
valor de una métrica existente; la clasificación es determinista (empates por
índice, candidatos con fallo al final). No hay optimizador: el agente propone
los candidatos y decide la siguiente iteración. Live responde
`unsupported_live_tool`. Contrato y medidas en
[`crates/agent/README.md`](../crates/agent/README.md).

### Recarga de archivos de escena (AG-21)

La aplicación admite `--scene PATH` al inicio y `--watch-scene` opt-in,
sin dependencias nuevas. Sondeo de contenido cada 250 ms y debounce de
250 ms; también funciona en pausa y con la ventana oculta. La misma ruta
explícita de sustitución que usa la galería construye/valida antes de cambiar
el mundo en el límite de comandos del EventLoop, conservando pausa y renovando
IDs. R reconstruye el último documento válido en memoria.
Errores de lectura, validación, construcción o límite live de 64 cajas
conservan el mundo actual; informe JSON `file`/`errors` con códigos estables,
JSON Pointer y mensaje en stderr y los avisos del inspector. El mismo contenido
no repite el rechazo y la siguiente carga válida limpia el informe.
La lectura está acotada a 1 MiB más un byte, pero es síncrona: no se garantiza
latencia máxima de recarga en disco lento.

Validado el 2026-11-29: 31 pruebas unitarias raíz pasan y clippy
`--all-targets -- -D warnings` sin warnings. La prueba live Vulkan comprueba
arranque, recarga pausada, rechazo sin mutación, recuperación y ausencia de
recarga sin watcher; cierra ambos procesos. Comandos y límites medidos en
`crates/scene/README.md`. No se afirma rendimiento GPU ni estabilidad prolongada.

### Autoría y resultados (AG-23)

Las skills de `.github\skills\` guían la validación y simulación
headless de una escena propia, la creación de un crate aislado y el registro
de resultados reproducibles sin sobrescribir evidencia. La simulación de
archivos arbitrarios puede usar una prueba explícita con la API de `flex-scene`
o `sim_load_scene` con su documento sin referencias a modelos externos;
el validador no avanza física. `sim_load_scene` no acepta rutas arbitrarias
del sistema de archivos. Los ejemplos
no cambian el arranque ni integran los experimentos en el motor.

`flex-polyhaven-import` añade una descarga explícita mediante PowerShell 7
desde la API/CDN oficiales: conserva glTF, buffers, materiales y texturas,
verifica tamaño/MD5, registra SHA-256 y procedencia CC0 y prepara una variante
centrada con dimensiones/orientación indicadas. No necesita Blender ni Python,
no ejecuta contenido descargado y rechaza directorios existentes. La escena
`schemas\examples\polyhaven.scene.json` se carga por archivo, no por la galería
ni MCP. Conservar texturas no significa que el renderer ya las muestre.

TASK-035 ya conserva materiales por primitiva, normales, UV0 y tangentes en
los datos de render sin cambiar la física. TASK-036–037 añaden la carga PNG/JPEG, los
mapas PBR y una luz direccional con relleno ambiente configurable. Las escenas
sin `lighting` conservan su apariencia. Una comparación live manual de la
escena Poly Haven con y sin luz difiere en 16.686 píxeles sin cambiar la
física. La prueba Vulkan de TEST-013 pasa (textura, luz y canales ARM por
encima de 14.000 píxeles distintos de 230.400). Sombras, HDRI/IBL, transparencia y múltiples luces
quedan fuera del primer conjunto. Los cambios serán solo de render: no
alterarán colisiones, control ni pasos físicos.

#### Verificación AG-23 — 2026-11-29

En Windows 11 Pro 10.0.26300, Ryzen 9 5950X y
`+1.99.1-x86_64-pc-windows-msvc`, se usó el código base
`51584efe9aa1a972d86ddf10c1f14d4dcdb4feb5`, sin cambios del motor; el fork
Rapier estaba en `3406750a38286a0d3c7d0f4be2f9d53153e81d90`, con diff
`20b183b1edfa643ef73a43d3eee29fcb5c0eac06`. El JSON y la prueba de la
skill se crearon en una copia aislada de la sesión, no en el árbol del proyecto.
Con perfiles predeterminados dev/test, sin GPU:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\scene\Cargo.toml -- validate schemas\examples\autorada.scene.json
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml --test escena_autorada escena_headless -- --nocapture
```

La validación aceptó una caja y ninguna unión. Con semilla 0, 600 pasos de
1/60 s y una muestra, no hubo fallo; el máximo solape AABB con Y=0 fue
0,000042886 m, el máximo `|z|` 0 m y la velocidad lineal máxima
5,395512 m/s. La prueba no verifica umbrales de aceptación ni mide juntas,
rendimiento o estabilidad prolongada. También se comprobaron los códigos de
salida 1 y 2 para una escena inválida y un archivo ausente; `--locked`
rechazó un crate nuevo sin crear su lockfile. La prueba de galería existente
pasó para sus seis ejemplos; las pruebas de ragdoll y deformables pasaron 10
y 11 casos, respectivamente, y el arnés del parche pasó 12.
El cliente MCP de esta sesión seguía informando un fallo de arranque por el
fork antes ausente; la alternativa stdio de `motor-flex` completó 600 pasos
del escenario predeterminado sin fallo, no de un archivo arbitrario.

### Control live disponible (AG-10/11)

La aplicación opta por `--agent-pipe NOMBRE`; el servidor MCP con el mismo
argumento delega al mundo gráfico, sin fallback headless. El protocolo y
validación de herramientas se comparten. El hilo IPC solo transporta datos:
la física, IDs del inspector, reloj e interpolación se actualizan en el
`EventLoop`, fuera del render y de los pasos físicos. Una solicitud pendiente,
frames de 1 MiB y timeout de 5 s acotan la E/S. La pipe es local, restringida
al propietario/SYSTEM y rechaza nombres duplicados. Las solicitudes caducadas
no se aplican; tras un timeout de transporte el resultado puede ser desconocido.

Live limita el mundo a 64 cajas y `sim_step` a 60 pasos con pausa explícita
(`sim_pause`). Record/replay siguen siendo headless. Los recursos/prompts
AG-22 se atienden en el dispatch compartido sin tocar la simulación:
el catálogo, escenario y esquemas publicados son estáticos/headless.
Los contratos del inspector para configuración de una caja no cambian.
Detalles de uso y errores en [`crates/agent/README.md`](../crates/agent/README.md).

### Evidencia AG-10/11 — 2026-11-28

Código validado: `953f131f50992a49196ca5a2e4d27338e3c5539c`, sobre AG-22.
Toolchain `+1.99.1-x86_64-pc-windows-msvc`, fork Rapier `3406750a…` con
`friction-harness/solver-final.patch`. Comandos:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --manifest-path crates\agent\Cargo.toml --all-targets -- -D warnings
cargo +1.99.1-x86_64-pc-windows-msvc test --locked
cargo +1.99.1-x86_64-pc-windows-msvc build --locked
```

Pasaron 19 tests del crate agent (12 de protocolo, 5 live y 2 de transporte),
22 de la aplicación y clippy sin warnings. Incluyen stdio→pipe real,
ausencia de fallback, límite de 64 cajas/60 pasos, IDs obsoletos, cancelación,
frames inválidos/parciales, cierre y catálogo estático en live.

Se arrancó el ejecutable con `--agent-pipe` y se enviaron llamadas por
`flex-mcp --agent-pipe` en Windows: Vulkan, RTX 4090, driver 621.40.
Escenario 7744, dos cajas (una con extents no unitarios), suelo personalizado,
gravedad `[0,-2,0]`, 12 iteraciones, material/CCD y 4 pasos: 0,0666667 s
simulados, penetración y deriva Z máximas 0 m, velocidad máxima
0,133333355 m/s, sin fallo. Las cinco operaciones de recursos/prompts
funcionaron sin avanzar el estado pausado. Una caja añadida con velocidad
angular `f32::MAX` produjo `invalid_state` en el paso 5; reset y reanudación
recuperaron el mismo proceso (17 pasos observados después de reanudar).
Los procesos de prueba se cerraron. No se midió resistencia prolongada,
latencia extrema, aislamiento entre usuarios ni readback visual/depth.

En la integración sobre `25cdcc8`, con el experimento TASK-022 y las
correcciones de reloj e interpolación, se repitió la prueba headless:

```powershell
'{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"sim_step","arguments":{"steps":600}}}' | cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\agent\Cargo.toml --bin flex-mcp
```

El escenario predeterminado completó 600 pasos (10 s), con penetración máxima
0,000042886 m, deriva Z máxima 0 m, velocidad máxima 5,395512 m/s y sin fallo.
No sustituye los horizontes ni escenarios de TEST-003/004.

Con los binarios `target\debug\project-flex-rabbit.exe` y
`target\debug\flex-mcp.exe`, ambos con el mismo `--agent-pipe`, el escenario
7744 de dos cajas completó cuatro pasos en pausa: penetración y deriva Z 0 m,
velocidad máxima 0,13333337 m/s y sin fallo. Se leyó la guía de deformables
integrada sin avanzar la simulación, se rechazaron 61 pasos, se reinició el
escenario y, tras detener la aplicación, la pipe devolvió -32001. No se midió
readback visual ni resistencia prolongada.

### Grabación headless y alcance pendiente de la etapa 1

`sim_record` reinicia al escenario base vigente y captura solo llamadas de
mutación exitosas a `sim_create`, `sim_reset`, `sim_step`, `sim_add_box`,
`sim_configure`, `sim_set_box_properties`, `sim_load_scene` y `sim_control`
(máximo 10.000);
tras cargar una escena la base grabada es `initial_scene`. `sim_replay`
valida la versión y el esquema, ejecuta en una simulación aislada y solo
reemplaza el estado del servidor si toda la secuencia termina correctamente.
Las grabaciones se limitan a 8 MiB y quedan invalidadas al fallar cualquier
comando de mutación.
El hash FNV-1a de 64 bits cubre el JSON completo del estado final y garantiza
comparación local, no determinismo entre plataformas o versiones.

AG-12 está implementado como herramienta live `frame_capture` (detalles del
contrato en [`crates/agent/README.md`](../crates/agent/README.md)). Renderiza
bajo demanda las poses interpoladas actuales, el suelo y las líneas de debug en
texturas offscreen (sin overlay egui ni presentación), copia color y
Depth32Float a buffers temporales y espera a la GPU como máximo 2 s. No avanza
la física, no toca el reloj y no hay readback continuo. Exige la simulación
pausada: en marcha responde `simulation_running` antes de cualquier trabajo,
porque la espera bloqueante haría que el siguiente frame recortara pasos y
descartara tiempo. Headless responde `live_required`; ventana minimizada,
oculta, de tamaño cero u ocluida según winit o la surface de wgpu,
`window_not_visible`. Windows no notifica las ventanas tapadas por otras: no se
rechazan y la captura offscreen sigue siendo correcta. Color y profundidad
viajan en `content` (imagen PNG y JSON de texto con `depth.data`), válido en
las tres versiones MCP negociadas; `structuredContent` repite el JSON sin
datos binarios.

Medición (Vulkan, RTX 4090, driver NVIDIA 621.40, ventana 1280×720, escenario
predeterminado pausado en el paso 778):

- `frame_capture({})` devolvió 256×144: PNG de 147.691 bytes y 36.864 valores
  de profundidad; `sim_state` antes y después: 778 pasos.
- Fondo sRGB (53, 66, 85), igual al clear lineal (0,035; 0,055; 0,09)
  codificado; caja (249, 151, 80), suelo (91, 126, 110).
- La caja en x≈−0,012, y≈0,5 m ocupó x 119–136, y 90–107 px, como predice la
  proyección ortográfica; el suelo, filas 108–125.
- Profundidad de la cara frontal de la caja 0,0740741 = (7,5 − 0,1)/99,9;
  fondo 1,0; suelo 0,279279 (cara z = −20 m, a 28 m).
- `max_side` 64 sin profundidad: 64×36, 9.333 bytes; ventana redimensionada a
  684×861: 102×128 con la misma profundidad.
- Siete llamadas, incluido el arranque de `flex-mcp`: 184 ms y 413.615 bytes
  de salida; máximo teórico de una captura < 1 MiB (test).
- Minimizada: `window_not_visible` con pasos 778→778; `max_side` 8 y un campo
  extra: `invalid_arguments`; proceso cerrado: -32001; headless:
  `live_required`.

Revisión del contrato (misma GPU y escenario, 1280×720):

- Con `protocolVersion` 2024-11-05, 2025-03-26 y 2025-06-18, la captura en
  marcha devolvió `simulation_running` y, tras `sim_pause(true)`, 256×144:
  PNG de 147.691 bytes y 36.864 valores leídos de `content[1].text`, 4.932
  cubiertos, mínimo 0,0740741; pasos sin cambio durante la captura (p. ej.
  250→250); `structuredContent` sin `depth.data`. 181–246 ms por sesión de
  nueve llamadas, incluido el arranque de `flex-mcp`.
- Ritmo en marcha durante ~5 s: 60,3 y 59,9 Hz sin capturas; 60,0 y 60,1 Hz
  con cinco capturas rechazadas en cada intervalo.

Test automático en Vulkan (`tests\live_capture.rs`, ignorado por defecto porque
abre una ventana):
`cargo +1.99.1-x86_64-pc-windows-msvc test --locked --test live_capture -- --ignored`.
Arranca la aplicación con `--agent-pipe`, comprueba `simulation_running` en
marcha y, tras `sim_pause(true)`, hace una captura real: decodifica el PNG y la
profundidad de `content`, exige pasos sin cambio, fondo (profundidad 1) con el
color de limpieza y toda la geometría cubierta con color distinto. Pasó en la
misma RTX 4090 (0,9–2,0 s); con un color de limpieza erróneo falla.

Límites: solo Windows/Vulkan y superficies `Bgra8UnormSrgb`/`Rgba8UnormSrgb`;
lado máximo 256 px; PNG sin compresión (bloques *stored*); la captura excluye
el overlay egui y reproduce la escena, no el contenido presentado por el
compositor; exige pausa y, pausada, bloquea el hilo de la aplicación hasta
2 s; no detecta ventanas tapadas por otras. No se midió con GPU
integrada ni con capturas prolongadas.

AG-13 implementado: `measurements://live/pacing` y
`measurements://live/memory` son recursos finitos, solo con `--agent-pipe`,
resueltos en EventLoop sin herramientas, avance físico, reset de clocks ni
redraw. Headless no los anuncia y devuelve -32003 `live_required`; no lee
ficheros ni fabrica medidas. El catálogo cerrado también incorpora ADR 0006
de plugins y permite `review-architecture` con `adr: "0006"`.

Pacing expone los contadores del F2 activo (`null` antes de iniciarlo) y el
último reporte completado/interrumpido retenido en memoria, no un historial
de archivos. Leer no inicia F2, vacía muestras ni termina el probe; las
duraciones del snapshot se proyectan al instante de lectura con límite de
300 s. Los percentiles solo están en el reporte terminado. Memoria usa
`K32GetProcessMemoryInfo/PROCESS_MEMORY_COUNTERS_EX`: working set, peak
working set desde el arranque y commit privado, todos en bytes y del proceso
gráfico entero, no del proxy ni de la GPU. Fallos OS o de inicialización se
devuelven explícitamente como -32003 `memory_unavailable`/`live_unavailable`;
texto de recurso máximo 64 KiB, error `measurement_limit_exceeded`.
Contrato detallado en [`crates/agent/README.md`](../crates/agent/README.md#mediciones-live-ag-13).

Validación 2026-11-29, base `daed9c434a10b3e5dcc9b79b5fe2210497eb3348`
más los cambios AG-13 de esta revisión, toolchain
`1.99.1-x86_64-pc-windows-msvc`, siempre `--locked`:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\agent\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --manifest-path crates\agent\Cargo.toml --all-targets -- -D warnings
cargo +1.99.1-x86_64-pc-windows-msvc test --locked
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --all-targets -- -D warnings
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --test live_capture live_measurements_read_actual_memory_without_starting_pacing_or_stepping -- --ignored --nocapture
```

Pasaron 30 tests de agent y 32 de raíz, clippy estricto de ambos y el test
live selectivo (1,77 s). En Windows/Vulkan, RTX 4090, driver NVIDIA 621.40,
escena predeterminada pausada: tres lecturas de cada recurso mantuvieron el
estado físico completo idéntico y F2 en `not_started`. Cada snapshot de
memoria devolvió working set y peak 149.475.328 bytes, commit privado
377.405.440 bytes; PID coincidió con el proceso gráfico. Son tres muestras
de una ejecución, no límites de consumo ni prueba de estabilidad temporal.
El test unitario del probe comprueba lecturas repetidas sin alterar clocks,
muestras ni el reporte posterior, con ventana sintética hasta 300 s.
No se repitió una medición F2 live de 300 s, no se midió GPU ni impacto de
lecturas sostenidas, ni una segunda GPU; la app del test se cerró.

Repetición final tras separar también `resources/list` y
`resources/templates/list` del bloque mutable: mismo resultado funcional,
1,62 s. Las tres muestras devolvieron working set 139.726.848,
139.730.944 y 139.730.944 bytes; peak 145.592.320 y commit privado
372.133.888 bytes en las tres. Ambas listas y las seis lecturas conservaron
el estado físico pausado. Se repitieron tests y clippy de ambos targets
con los mismos resultados anteriores.

El experimento aislado de deformables (TASK-022) incluye una medición de 30 s
con contacto de suelo y control Z, documentada en
[`crates/deformables/README.md`](../crates/deformables/README.md). No integra
deformables en la escena ni cambia el estado pendiente de AG-24.

`flex-physics` ya ofrece una API validada para crear y eliminar joints
revolute y spherical entre cajas o un marco fijo de mundo, reconstruidos por
`reset` mediante `Simulation::with_articulation`; las medidas y el límite con
el bloqueo de traslación Z están en
[`crates/physics/README.md`](../crates/physics/README.md#articulaciones).

AG-24 está en curso. La parte de protocolo headless existe: `sim_load_scene`
acepta un documento `flex-scene` v1 o un ejemplo incorporado, lo valida con
`crates/scene` (errores acumulados `invalid_scene` con puntero JSON y códigos
estables; límites 1 MiB, 1.000 cuerpos y 1.000 uniones) y sustituye la
simulación por su `Scenario` y sus uniones revolute/spherical; `sim_reset`
las reconstruye. Se integra con record/replay mediante `initial_scene` y
argumentos normalizados `{"scene": documento}`. Live sustituye la escena de
forma transaccional y renueva los IDs del inspector; una prueba Vulkan y una
grabación validaron una cadena de dos cuerpos. Faltan ragdoll y deformables
en la escena. Contrato y límites en
[`crates/agent/README.md`](../crates/agent/README.md).

Durante una grabación live, si un tramo o una captura falla a mitad de
`sim_step`, los pasos aplicados se conservan y el error mantiene su código
con `partial`, `steps_applied`, `physics` y `recording`. El fotograma
pendiente se captura en el siguiente `sim_step`, y los pasos de un tramo con
fallo físico también cuentan. Validado el 2026-11-30: `crates\agent` 56 ok y
raíz 50 ok (4 live ignoradas), ambos con `--test-threads=1`. En una
reproducción live, ocultar la ventana devolvió `window_not_visible` con
`steps_applied` 1, igual al avance del reloj, y el siguiente `sim_step`
recuperó el fotograma pendiente. Medidas en
[`crates/agent/README.md`](../crates/agent/README.md).

### Capturas de hitos (AG-15) — 2026-11-29

`frame_screenshot` y `frame_record` (solo live) escriben PNG y APNG nuevos
desde el proceso gráfico, para el álbum de evolución visual
([`docs/album/`](album/README.md)); contrato en
[`crates/agent/README.md`](../crates/agent/README.md). Medición sobre
`ae904ab` con el árbol de TASK-032 y AG-15 sin confirmar, perfil debug,
`rustc 1.99.1`, Vulkan en NVIDIA GeForce RTX 4090 (driver 32.0.16.2140),
ventana 1280×720, `prototype-level` pausado y reiniciado, una invocación de
`flex-mcp` por llamada (incluye su arranque):

- `frame_screenshot` a tamaño de ventana: 1280×720, 28.291 bytes, 407 ms.
- `frame_record` con `max_side` 640 y `every_steps` 2: 640×360, 121 fotogramas
  (pasos 0–240), retardo exacto 2/60 s, 1.011.300 bytes; `ffprobe` lo
  identifica como `apng` con 121 fotogramas. `start` y `stop`: ≤ 329 ms.
- `sim_step` grabado: máximo 1.539 ms con 60 pasos y 30 fotogramas, por debajo
  del límite de 5 s de la pipe; las llamadas sin captura (`sim_control`,
  `sim_pause`, `sim_reset`, `sim_state`) tardaron ≤ 34 ms.
- Ruta de TASK-032 (saltos en los pasos 48, 115 y 180) mediante
  `sim_control` por segmentos; el último fotograma muestra al jugador dentro
  de la meta. El resultado ganado no se leyó en live: `sim_state` no lo
  expone; la prueba headless de la escena lo fija en el paso 233.

Límites: no se graba el juego en tiempo real sin pausa, la grabación se pierde
si la aplicación termina antes de `stop`, y la cámara usa la proporción de la
ventana (redimensionarla durante una grabación deforma los fotogramas). No se
midió en release ni a 1920 px.

### Tema diorama PBR y capturas de cierre TASK-022 / TASK-024 — 2026-12-12

En la misma GPU (NVIDIA GeForce RTX 4090, driver 621.47, `+1.99.1-x86_64-pc-windows-msvc`), la ruta live por pipe `--agent-pipe` verifica el tema visual opt-in `"theme": "diorama"` y los preajustes `"material"` sin modificar la física de `classic`:

- `diorama_theme_renders_level_4_in_vulkan_and_supports_depth_capture` confirma `frame_capture` con color diorama no plano y profundidad `Depth32Float`, además de generar `2026-12-12-diorama-pbr-v2-level-4.png` (APNG 400×225, 151 fotogramas, 26,5 MB).
- `diorama_theme_renders_all_campaign_2_levels` comprueba `frame_capture` con profundidad cubierta y colores diorama en los niveles 1–4 de `campaign-2`.
- `campaign_2_scripted_route_records_diorama_apng` completa los 4 niveles por pipe (victorias observadas en pasos 348, 520, 534 y 826) y graba [`2026-12-12-ability-campaign-diorama.png`](album/2026-12-12-ability-campaign-diorama.png) (APNG 400×225, 192 fotogramas, 32,5 MB).
- `spring_cluster_trace_replay_renders_and_records_apng` reproduce la traza headless de `crates\blob-experiment` (`901` fotogramas exportados) con `--scene schemas\examples\trace-replay.scene.json --trace ...` y graba [`2026-12-12-blob-spring-cluster.png`](album/2026-12-12-blob-spring-cluster.png) (APNG 640×360, 301 fotogramas, 2,1 MB).
