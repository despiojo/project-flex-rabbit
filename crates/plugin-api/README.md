# flex-plugin-api

Sistema de plugins nativo (AG-30). Define el trait `Plugin`, el manifiesto
con capacidades declaradas y `PluginHost`, que valida el registro, aplica el
ciclo de vida y envía comandos a la física validada. Headless: depende solo de
`flex-physics`. Decisión y límites en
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
| `command_bodies` | `SetBoxProperties`, `SetBoxLocks` |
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
