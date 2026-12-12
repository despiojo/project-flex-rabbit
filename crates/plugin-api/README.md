# flex-plugin-api

Sistema de plugins nativo (AG-30). Define el trait `Plugin`, el manifiesto
con capacidades declaradas y `PluginHost`, que valida el registro, aplica el
ciclo de vida y envía comandos a la física validada. Headless: depende solo de
`flex-physics` y `serde_json`, sin depender del servidor MCP ni de la ventana.
Decisión y límites en
[`docs/adr/0006-plugins-nativos.md`](../../docs/adr/0006-plugins-nativos.md).

## Uso

```rust
let mut host = PluginHost::new();
host.register(Box::new(MiPlugin))?;   // valida nombre, versión y duplicados
host.start(&sim)?;                    // init en orden de registro
for _ in 0..600 {
    let report = host.step(&mut sim)?; // hooks → comandos → 1 paso fijo
}
host.shutdown()?;                     // orden inverso; también en Drop
```

Si el integrador controla los pasos (p. ej. `advance_frame`), debe llamar a
`pre_step` una vez antes de cada paso fijo; no avanza el tiempo.
`pre_step_with_box_limit` aplica la misma frontera, rechaza cada `AddBox`
que exceda el máximo indicado y devuelve los ids de los plugins rechazados
además del informe habitual.

Un plugin declara lo que necesita; todo lo demás se deniega:

| Capacidad | Permite |
|---|---|
| `read_world` | gravedad, timestep, pausa, suelo |
| `read_bodies` | ids, estado, propiedades y bloqueos de cajas |
| `read_contacts` | contactos actuales |
| `read_diagnostics` | diagnóstico, incluido el fallo |
| `command_world` | `SetGravity` |
| `command_bodies` | `SetBoxProperties`, `SetBoxLocks`, `ApplyBoxImpulse` |
| `spawn_bodies` | `AddBox` |

## Contrato

- Los comandos de un tick se aplican tras ejecutar todos los hooks, en orden
  de registro y envío; un hook nunca ve los comandos del mismo tick.
- Máximo 64 comandos por plugin y paso (`command_budget_exceeded`) y 64
  plugins por host.
- Los rechazos de la física (`UnknownBox`, `InvalidConfiguration`) van en
  `StepReport::outcomes` sin fallar el plugin. `InvalidState` devuelve
  `HostError::Physics` (`invalid_state`); recupera con `Simulation::reset`.
- Error o pánico en un hook: el plugin pasa a `Faulted`, se descartan sus
  comandos del tick y no recibe más llamadas, ni siquiera `shutdown`.
- El cierre explícito devuelve sus fallos; el cierre automático al destruir
  el host los informa en stderr.
- Códigos estables: `invalid_name`, `duplicate_name`,
  `unsupported_api_version`, `too_many_plugins`, `invalid_phase`,
  `plugin_panicked`, `plugin_failed`, `capability_denied`, `unknown_box`.

No es un sandbox: ver límites en el ADR. `flex-mcp` y la aplicación gráfica
permiten registrar plugins nativos enlazados opt-in. La aplicación ejecuta
hooks en frames, paso manual y `sim_step` live; mantiene los IDs del inspector
y el límite de 64 cajas. El flag `--plugin-demo-gravity` activa el ejemplo en
el proceso que posee la simulación. El estado de plugins no se guarda en las
grabaciones del inspector y sobrevive a reset y cambios de escena.

## Herramientas MCP de plugins (AG-34)

`Plugin::mcp_tools` devuelve las definiciones iniciales tras `init`. El nombre
de cada `PluginTool` es un único segmento `[a-z][a-z0-9-]*`, sin guion final;
el host añade `plugin.<nombre-del-plugin>.`, por ejemplo
`plugin.examples.tools.read-gravity`. Cada plugin solo controla sus propias
definiciones, sin ocultar ni sustituir herramientas incorporadas. El registro
de plugins sigue siendo estático: no carga bibliotecas en ejecución.

Para cambiar su catálogo, el plugin modifica su estado y llama a
`ctx.tools_changed()` desde `on_step` o `call_mcp_tool`; el host vuelve a
consultar y validar `mcp_tools`. Una declaración inválida o un pánico retira
todas las herramientas de ese plugin y lo marca `Faulted`; un fallo durante
`on_step` o el cierre también las retira. Cambios idénticos no modifican el
catálogo. Una devolución de error recuperable en `call_mcp_tool` también
actualiza el catálogo si se marcó el cambio: el estado interno nativo no se
revierte.

`call_mcp_tool` recibe el nombre local, argumentos JSON y un `ToolContext`.
Solo puede leer mediante `WorldView` o solicitar comandos con `submit` y las
capacidades declaradas. El host descarta la cola si falla el callback o su
resultado no es válido; en caso contrario aplica hasta 64 comandos validados,
en orden, sin avanzar física. Si se rechaza un comando, se detiene la cola:
los anteriores permanecen aplicados y el error informa de su número. En
`flex-mcp`, `AddBox` respeta además el máximo headless de 1.000 cajas.
Errores de argumentos, capacidad y presupuesto no marcan el plugin como
fallido; `PluginError::Failed` y los pánicos sí.

Límites: 16 herramientas por plugin y 128 por host; nombre local de hasta 56
bytes (128 con el espacio de nombres) y descripción de 1–1.024 bytes UTF-8.
El esquema ocupa hasta 8.192 bytes; los argumentos y el resultado, hasta
65.536 bytes cada uno, medidos como JSON compacto. El esquema debe ser un
objeto con `"type": "object"`; el host no valida el resto del JSON Schema: cada
implementación debe comprobar sus argumentos y devolver
`PluginError::InvalidArguments` al rechazarlos. Los argumentos omitidos o
`null` se convierten en `{}`; el resultado debe ser un objeto.
Son límites del contrato del host, no límites de CPU/memoria para código
nativo. El ejemplo ejecutable y las notificaciones están documentados en
[`crates/agent/README.md`](../agent/README.md#herramientas-mcp-dinámicas).
La guía de autoría está en
[`flex-plugin-tools`](../../.github/skills/flex-plugin-tools/SKILL.md).

## Ejemplo y validación

`examples/box_rain.rs` deja caer una caja cada 30 pasos hasta cinco, con
`read_bodies` y `spawn_bodies`.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\plugin-api\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --all-targets --manifest-path crates\plugin-api\Cargo.toml -- -D warnings
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\plugin-api\Cargo.toml --example box_rain
```

Medido el 2026-11-29 con el fork Rapier `3406750a…` parcheado: 8/8 tests y
clippy sin avisos. El ejemplo crea las cajas en los ticks 0, 30, 60, 90 y 120
y, tras 600 pasos, termina con 5 cajas, `bottom_y` mínimo de −0.0000 m y sin
fallo. No es una medida de rendimiento.

## Controlador evaluable (AG-32, parcial)

`examples/balance_damper.rs` es un controlador de equilibrio **semiactivo**
como plugin opt-in (`read_bodies` + `command_bodies`), con un arnés de
ensayos deterministas (`run_trial`) y un barrido. Mientras la caja se inclina
alejándose de la vertical (|θ| > 0.02 rad y θ·ω > 0) sube su amortiguamiento
angular con `SetBoxProperties`; en otro caso restaura el valor inicial. Solo
disipa energía: no puede aplicar un par restaurador. Desde el 2026-11-30 el
plugin compara con el amortiguamiento actual del mundo en lugar de guardar si
está activo, de modo que un reset live no lo deja desfasado; solo emite un
comando al cambiar el valor, como antes; repetido el barrido release tras el
cambio, umbrales, máximos y comandos coinciden con la tabla siguiente. La
aplicación gráfica lo ejecuta con
`--plugin-demo-balance-damper` (ver `crates\agent\README.md`).

Ensayo: caja de semiejes `[0.2, 0.8, 0.2]` m (ángulo crítico
`atan(0.2/0.8)` = 0.2450 rad), apoyada en el suelo por defecto, que empieza
girando como sólido rígido sobre su arista inferior izquierda a `kick` rad/s;
gravedad −9.81, 60 Hz, 8 iteraciones, 300 pasos (5 s). Vuelca si la
inclinación final supera el ángulo crítico. El umbral es el menor `kick` que
vuelca en la rejilla 0.1..=4.0 (paso 0.1 rad/s); la estimación energética sin
control es ≈0.73 rad/s.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --locked --release --manifest-path crates\plugin-api\Cargo.toml --example balance_damper
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\plugin-api\Cargo.toml --test controllers
```

Medido el 2026-11-30 en `c5b4349` + cambios de esta rama, perfil release,
rustc 1.99.1, Windows 11 Pro 26300, Ryzen 9 5950X, fork Rapier `3406750a…`
(huella del diff `20b183b1…`):

| Amortiguamiento activo | Umbral de vuelco (rad/s) | kick 1.0: θ máx. | kick 2.0: θ máx. | kick 3.0 |
|---|---|---|---|---|
| sin plugin | 0.8 | vuelca | vuelca | vuelca |
| 5 | 0.9 | vuelca | vuelca | vuelca |
| 20 | 1.4 | 0.1581 rad | vuelca | vuelca |
| 80 | 2.5 | 0.0877 rad | 0.1757 rad | vuelca |

En todos los ensayos: 0 comandos rechazados, sin fallos, `bottom_y` mínimo
≥ −0.0001 m y, sin vuelco, inclinación y velocidad angular finales 0.0000.
El plugin emite 2–10 comandos por ensayo (solo al cambiar de estado). Los
tests comprueban que dos ejecuciones dan métricas y pose final idénticas bit
a bit, que con amortiguamiento 80 el kick 2.0 no vuelca (sin plugin sí) y
que el kick 3.0 sigue volcando.

### Límites y obstáculos del contrato actual

- Sin comandos de par, fuerza, impulso, velocidad objetivo, pose cinemática
  ni motores de unión, **no** hay equilibrio activo (recuperar desde más allá
  del ángulo crítico) ni **animación procedural**: un plugin no puede llevar
  un cuerpo o una articulación a una pose. `SetBoxLocks` congelaría la
  rotación, pero eso suprime la física en vez de controlarla, y la
  `ControlInput` del controlador de juego no está expuesta a plugins.
- Ampliarlo exige nuevos `PluginCommand` validados por `flex-physics`
  (p. ej. par/impulso acotado, objetivos de motor en `JointSpec`, cuyas
  uniones con Z bloqueada además divergen) y una nueva capacidad; no se ha
  hecho aquí.
- Solo se mide este escenario 2D (rotaciones X/Y bloqueadas por defecto):
  no hay datos con otras formas, masas, fricciones, timesteps ni varios
  cuerpos, ni coste de CPU por hook. La zona muerta y los valores de
  amortiguamiento no están optimizados.
- El arnés es una función del ejemplo, no una API ni una herramienta MCP;
  no está integrado en la aplicación ni en `flex-mcp`.
