# flex-tools

Opt-in, engine-independent egui 0.37 inspector. The crate does not depend on
the physics engine. The optional `integration` feature adds egui-winit and
egui-wgpu 0.37 for an existing winit 0.30 window and wgpu 30 device/surface.
Neither the feature nor the inspector enables tools at runtime.

## Host integration

Enable the dependency with `features = ["integration"]`. Select a wgpu backend
in the host (e.g. `vulkan`); this crate does not select one. The adapter owns
neither the surface nor the scene renderer. Its window, device and queue must
belong to the same live host rendering setup.

1. Construct `ToolsOverlay::new(window.clone(), surface_format)` and retain it.
   It starts disabled and allocates no GPU renderer. On an explicit user toggle,
   call `enable(&device)` or `disable()`. Both must run on the window thread.
2. Forward each `WindowEvent` **for that window** to `on_window_event(&event)`.
   Request redraw when `response.repaint` is true. Do not send consumed
   keyboard/pointer input to game controls; still process resize, close, and
   other host lifecycle events. When disabled, the response consumes nothing.
3. Configure the host surface on resize as usual, then call
   `resize(physical_size)` with the size of its view (zero is allowed).
   Forward `ScaleFactorChanged`; egui-winit reads native DPI from the window and
   events. Optionally call `set_zoom_factor(0.1..=8.0)` for an independent
   user zoom. Request a redraw after toggling, resizing or changing zoom.
   Pointer mapping assumes the surface view uses the window's physical pixels.
4. After acquiring a surface texture and encoding the scene, call
   `paint(&device, &queue, &mut encoder, &view, &snapshot)` within the overlay
   callback. The view must use the constructor's format, be single-sampled,
   match the last resize, and contain the scene already. The egui pass loads
   and preserves its color. A disabled or zero-sized overlay returns `Ok(None)`.
5. Submit the host encoder and present as usual. **After submission**, call
   `finish_frame()` for every `Ok(Some(frame))`. If the encoder was instead
   discarded, call it only after dropping that encoder. Until then, another
   paint, enable or disable returns `OverlayError::FramePending`; this protects
   textures still referenced by the encoder. If the surface was unavailable and
   `paint` was never called, do not manufacture a frame.
6. Handle `frame.batch.rejected` and apply `frame.batch.commands` in order at a
   safe simulation boundary after revalidation against the live world. Schedule
   another redraw no later than `frame.repaint_after`; `Duration::MAX` means no
   scheduled redraw, while zero means immediate. Respond to winit repaint events
   as well. Recreate the adapter if the device or surface format changes.

For a host renderer that submits/presents *after* invoking an overlay closure,
the frame must survive the closure:

```rust,ignore
let device = renderer.device.clone();
let queue = renderer.queue.clone();
let mut tools_frame = None;
let render_result = renderer.render(poses, debug_lines, |encoder, view| {
    tools_frame = Some(tools.paint(&device, &queue, encoder, view, &snapshot));
});
// This renderer has either submitted the encoder or never invoked the closure.
let frame = match tools_frame {
    Some(Ok(frame)) => frame,
    Some(Err(error)) => return Err(format!("tools: {error:?}")),
    None => None, // acquisition failed/occluded before the callback
};
if frame.is_some() {
    tools.finish_frame();
}
render_result?;
if let Some(frame) = frame {
    // Report frame.batch.rejected; queue frame.batch.commands for the engine.
    // Also schedule redraw according to frame.repaint_after.
}
```

The adapter submits any egui callback preparation buffers before the host's
encoder. It handles egui platform cursor/IME output but intentionally builds
egui-winit without clipboard, link-opening, or accessibility features. It
supports a single root viewport and no custom paint callbacks or extra windows.
When disabled, enabling again creates fresh input and GPU state; scenario text
drafts remain local to the inspector.

## Standalone capture

El host puede proporcionar `scene_examples` y `active_scene_example` en el
snapshot. **Declarative scenes** solo aparece con un catálogo no vacío:
seleccionar no emite comandos; **Load example** emite `LoadSceneExample(id)`
validado contra el catálogo. Con un ejemplo activo, **Restart example** emite
el mismo comando; el host revalida el id y reconstruye el mundo completo,
conservando pausa. No hay dependencia de física, rutas de archivo ni JSON en
este crate. Record/Save/Reset to draft siguen siendo configuraciones, no
exportaciones del mundo declarativo.

At a host-controlled frame boundary:

1. Construct an immutable `EngineSnapshot`, including a stable selected body
   ID, effective defaults, recorded scenario, debug flags and available metrics.
2. Explicitly enable `ToolsUi` and call `capture(&egui_context, &snapshot)`
   during an egui pass. A default `ToolsUi` captures nothing.
3. Call `commands_for(&snapshot, &actions)`. Display or log the returned
   rejections; the inspector also displays its own last rejected inputs.
4. Apply the commands **in order** outside the UI at a safe simulation
   boundary. Recheck backend-specific constraints and body IDs against the live
   world. Do not silently clamp or apply rejected values.

`SetParameters` sets the engine's uniform scenario defaults; the host must
specify how updates affect existing bodies/colliders. Its locks apply to newly
created bodies; `SetBodyLocks` explicitly targets the selected existing body.
`SetDebugDraw` only requests visualization and must not mutate physics.
`SetPaused` sets an absolute state, `Step` advances exactly one fixed step only
when paused, `AddBody` uses the host's current defaults, and `Reset` reconstructs
the supplied scenario without changing pause state. Commands are requests, not
proof that the host applied them successfully.

Recording produces a name, `u64` seed and current parameter configuration; the
host owns scenario storage, the named factory, and reproducible creation order.
The host can implement the explicit `SaveScenario` and `LoadScenario` commands
to persist and restore a named configuration; the inspector itself does no
file I/O. The recorded baseline can be reset independently of subsequent
parameter changes. Individual body edits, input history, and complete world
state are not recorded. Identical configurations and seeds do not guarantee
identical results across engine versions, platforms or floating-point
implementations. The host must report failed application and decide its own
deterministic replay policy.

Timing inputs are optional seconds; invalid measurements are displayed as such.
The inspector rejects non-finite numeric parameters, timesteps outside
0.0001–1 seconds, negative damping/friction, restitution outside 0–1, iteration
counts outside 1–128, invalid seeds and blank/overlong scenario names. These limits
are not a substitute for backend validation or stability testing.

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\tools\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\tools\Cargo.toml --features integration
```

On Windows the integration test uses a hidden window and Vulkan if an adapter
is available; otherwise its GPU portion is skipped. It checks an offscreen
readback, event-to-command capture, lifecycle errors, and attempts a real
surface submission.
