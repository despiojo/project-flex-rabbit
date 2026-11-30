---
name: motor-flex
description: Preparar, validar y experimentar con el motor project-flex-rabbit. Usar al cambiar física, escenarios o herramientas del motor, al validar estabilidad (penetración, deriva Z, NaN) o al usar el servidor MCP flex-motor para simular sin GPU.
---

# motor-flex

## 1. Preparar el entorno

1. Solo si la tarea necesita compilar o ejecutar código que depende de Rapier,
   prepara el fork desde la raíz del worktree:

   ```powershell
   & .\.github\skills\motor-flex\scripts\prepare-rapier.ps1
   ```

   La primera ejecución descarga `v0.36.1` en una caché bare independiente
   bajo `%LOCALAPPDATA%\project-flex-rabbit`; las siguientes copian sus
   objetos sin red a `third_party\rapier` de cada worktree y aplican el parche
   propio de ese worktree. No comparten archivos mutables ni enlaces duros.
   La caché se publica solo después de comprobar el commit y no se modifica
   después; las descargas concurrentes usan directorios temporales separados.
   Sin `LOCALAPPDATA`, usa los comandos de *Física* de `README.md`.
2. El script reutiliza un checkout existente sin modificarlo. Verifica la base
   `3406750a38286a0d3c7d0f4be2f9d53153e81d90` y comprueba que los hunks de
   `friction-harness\solver-final.patch` puedan revertirse. Muestra el estado
   de Git: esa comprobación no descarta otros cambios, incluidos archivos sin
   seguimiento; examínalos antes de usar el fork para mediciones. Ante una
   caché, checkout o parche inválido, detente y examina el error; no borres ni
   sobrescribas trabajo ajeno. Sin el parche la fricción en el plano XY es
   incorrecta (issue Rapier #1047).
3. Usa siempre `cargo +1.99.1-x86_64-pc-windows-msvc ... --locked` y
   `--manifest-path` del crate afectado.

Para comprobar cambios en el preparador, con la caché ya creada:

```powershell
& .\.github\skills\motor-flex\scripts\test-prepare-rapier.ps1 -SourceCache "$env:LOCALAPPDATA\project-flex-rabbit\rapier-v0.36.1.git"
```

## 2. Validar un cambio

| Cambio en | Comando |
|-----------|---------|
| `crates\physics` | `test --manifest-path crates\physics\Cargo.toml` y después `crates\agent` |
| `crates\agent` | `test --manifest-path crates\agent\Cargo.toml` |
| `crates\tools` | `test --manifest-path crates\tools\Cargo.toml` (`--features integration` requiere Vulkan) |
| `src\` | `test` en la raíz (requiere Vulkan para ejecutar la app) |

Las pruebas live reales de captura, mediciones y recarga de escenas están
ignoradas por defecto. Si el cambio las afecta y hay Vulkan y escritorio
interactivo disponibles, ejecuta además:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --test live_capture -- --ignored --test-threads=1
```

Si no están disponibles, indica que esas pruebas no se ejecutaron; las
pruebas headless no demuestran el comportamiento de la ventana.

Con presión de memoria o varios agentes, coordina un turno exclusivo para
Cargo y usa `-j 1`. Comprueba la memoria virtual libre inmediatamente antes
de cada comando con `(Get-CimInstance Win32_OperatingSystem).FreeVirtualMemory / 1MB`
(GiB) y contrástala con el margen acordado para el entorno. Si no alcanza,
aplaza la compilación; una medición puntual no garantiza que siga disponible.
No detengas procesos ajenos para recuperar memoria.

## 3. Experimentar con el servidor MCP `flex-motor`

Herramientas: `sim_create`, `sim_load_scene`, `sim_reset`, `sim_step`,
`sim_state`, `sim_add_box`, `sim_configure`, `sim_set_box_properties`,
`sim_contacts`, `sim_record`, `sim_replay`. `sim_load_scene` acepta
`{"example":"two-link-chain"}` o `{"scene": <flex-scene v1>}` (esquema en el
recurso `flex://schemas/scene`, ejemplos en `flex://scenes/examples/{id}`) y
devuelve `invalid_scene` con `data.errors` (código y puntero JSON). En live
(sección 5) la carga es transaccional y admite como máximo 64 cuerpos y 64 plataformas.

Para comparar variantes de parámetros usa `sim_evaluate` (solo headless):
hasta 16 candidatos (`scenario`, `scene` o `example`), `steps` ≤ 3.600 y
`objective: {metric, goal}`; devuelve métricas, `score` y `ranking`
deterministas sin tocar el mundo ni la grabación. Tú propones la siguiente
iteración: la herramienta no optimiza.

1. `sim_create` con el escenario completo (semilla, gravedad, suelo, cajas).
2. `sim_step` con los pasos necesarios (60 pasos = 1 s). Lee
   `max_penetration_m`, `max_abs_z_m`, `max_speed_mps` y
   `diagnostics.fault`.
3. Compara con los umbrales del plan: TEST-003 penetración ≤ 1 mm y deriva
   Z ≤ 1 mm; TEST-004 penetración ≤ 5 mm, velocidad ≤ 50 m/s, sin NaN.
4. Ante `invalid_state`, `sim_reset` o `sim_create`; no sigas avanzando.

Si el cliente no carga `.mcp.json`, usa el binario por stdio:

```powershell
'{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"sim_step","arguments":{"steps":600}}}' |
  cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\agent\Cargo.toml --bin flex-mcp
```

## 4. Registrar resultados

Anota mediciones y límites en el README del experimento o en `docs\`, con
comando, commit y toolchain. Actualiza el estado en `docs\agentic.md` o en el
plan si cambia una tarea.

## 5. Controlar la aplicación viva (Windows, opt-in)

Inicia la aplicación con `cargo +1.99.1-x86_64-pc-windows-msvc run --locked --
--agent-pipe flex-demo` y el servidor con los argumentos adicionales
`-- --agent-pipe flex-demo`. `.mcp.json` sigue siendo headless por defecto.
En live, usa `sim_pause` con `{"paused":true}` antes de `sim_step` (1–60
pasos; máximo 64 cajas). Las llamadas operan sobre el mundo de la ventana:
una pipe ausente devuelve error, nunca éxito headless.

Tras reset/create, vuelve a leer los índices de cajas. Record/replay y el
prompt de experimento siguen siendo headless; los recursos `flex://` y los prompts son estáticos. En live,
`resources/read` de `measurements://live/pacing` lee contadores F2 y el
último informe en memoria (no inicia F2); `measurements://live/memory` mide
working set/peak/commit privado del proceso gráfico Windows, en bytes.
Solo live los anuncia; headless devuelve `live_required`. No son ficheros
ni memoria GPU; snapshots máximo 64 KiB. Las lecturas no avanzan física ni
reinician clocks.
Ante `invalid_state`, recupera con reset/create. Tras timeout, observa el
estado antes de repetir una mutación: el resultado puede ser desconocido.
Para validar visualmente usa `frame_capture` (solo live; `max_side` 16–256,
`include_depth`): PNG sRGB más profundidad f32 lineal sin avanzar la física.
Pausa antes (`sim_pause(true)`); en marcha devuelve `simulation_running`. La
profundidad está en el JSON de `content[1].text` (`depth.data`). Minimizada u
oculta devuelve `window_not_visible`; una ventana tapada no se detecta.
Para el álbum de hitos (`docs\album\`), `frame_screenshot({"path"})` guarda un
PNG nuevo al tamaño de la ventana y `frame_record` (`start`, `status`, `stop`,
`cancel`) filma en APNG los `sim_step` del agente (un fotograma cada
`every_steps`); ambos exigen pausa y nunca sobrescriben (`file_exists`).
Si falla `sim_step` durante una grabación, consulta el estado antes de
reintentar: la física puede haber avanzado aunque el error diga lo contrario.
Detalles del transporte y evidencia: `crates\agent\README.md`, `docs\agentic.md`.
