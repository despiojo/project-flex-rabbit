mod blob;
mod camera;
mod campaign;
mod diorama;
mod input;
mod pacing;
#[cfg(feature = "physics-blob")]
mod physical_playground;
mod render;
mod scene;
mod scene_file;
mod soft_playground;
mod trace;

/// AG-32 example controller, shared verbatim with its headless evaluation.
#[allow(dead_code)]
#[path = "../crates/plugin-api/examples/balance_damper.rs"]
mod balance_damper;

/// Opt-in `--plugin-demo-balance-damper`: the evaluated damper (deadband 0.02 rad,
/// active damping 80) on the first scenario box.
fn balance_damper_demo() -> balance_damper::BalanceDamper {
    balance_damper::BalanceDamper::new(
        flex_physics::BoxId::from_index(0),
        balance_damper::DEADBAND,
        80.0,
    )
}

/// Opt-in `--plugin-wasm` (AG-31): loads one sandboxed module into the same
/// `PluginHost` as native plugins. `allowed` is the explicit capability
/// allowlist; the file is size-checked before reading. `flex-mcp` shares the
/// same loader.
fn load_wasm_plugin(
    path: &std::path::Path,
    allowed: flex_plugin_api::Capabilities,
    fuel: Option<u64>,
) -> Result<flex_plugin_wasm::WasmPlugin, String> {
    let display = path.display();
    let plugin = flex_agent::wasm::load_wasm_plugin(path, allowed, fuel)
        .map_err(|error| format!("--plugin-wasm {display}: {error}"))?;
    eprintln!(
        "Plugin WASM activado: {} ({display})",
        flex_agent::wasm::describe(&plugin, fuel)
    );
    Ok(plugin)
}

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use campaign::CampaignRun;
use flex_tools::Command;
use flex_tools::integration::ToolsOverlay;
use pacing::{PacingProbe, State as PacingState};
use render::{BoxPose, DebugLine, RenderStatus, Renderer};
use scene::PhysicalScene;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, NamedKey},
    window::{Window, WindowId},
};

const FRAME_INTERVAL: Duration = Duration::from_nanos(16_666_667);
const RETRY_INTERVAL: Duration = Duration::from_millis(250);
const DEFAULT_TITLE: &str = "Project Flex Rabbit — Vulkan baseline";

fn gameplay_title(campaign: Option<&CampaignRun>, outcome: Option<flex_scene::Outcome>) -> String {
    if let Some(campaign) = campaign {
        let outcome = outcome.unwrap_or(campaign.outcome());
        let status = match outcome {
            flex_scene::Outcome::Playing => "Alcanza la meta verde",
            flex_scene::Outcome::Won if campaign.is_final_level() => "¡Campaña completada!",
            flex_scene::Outcome::Won => "¡Meta alcanzada!",
            flex_scene::Outcome::Lost => "Caíste",
        };
        let next = if outcome == flex_scene::Outcome::Won && !campaign.is_final_level() {
            " | Enter: siguiente"
        } else {
            ""
        };
        let abilities = flex_scene::AbilityName::ALL
            .into_iter()
            .filter(|ability| ability.is_in(campaign.abilities()))
            .map(|ability| match ability {
                flex_scene::AbilityName::Squeeze => "squeeze (↓/C)",
                flex_scene::AbilityName::Stick => "stick (mover + Espacio)",
                flex_scene::AbilityName::Heavy => "heavy (Shift/X)",
                flex_scene::AbilityName::Melt => "melt (F)",
            })
            .collect::<Vec<_>>();
        let abilities = if abilities.is_empty() {
            "ninguna".to_owned()
        } else {
            abilities.join(", ")
        };
        format!(
            "Project Flex Rabbit — Nivel {}/{} | {status} | {:.1} s | Caídas: {} | Habilidades: {abilities} | R: reiniciar{next}",
            campaign.index() + 1,
            campaign.level_count(),
            campaign.level_steps() as f64 / 60.0,
            campaign.losses()
        )
    } else {
        match outcome {
            None => DEFAULT_TITLE,
            Some(flex_scene::Outcome::Playing) => {
                "Project Flex Rabbit — Alcanza la meta verde | R: reiniciar"
            }
            Some(flex_scene::Outcome::Won) => {
                "Project Flex Rabbit — ¡Meta alcanzada! | R: reiniciar"
            }
            Some(flex_scene::Outcome::Lost) => "Project Flex Rabbit — Caíste | R: reiniciar",
        }
        .to_owned()
    }
}

pub enum AppEvent {
    RendererError(String),
    #[cfg(windows)]
    Agent(flex_agent::pipe::Request),
}

struct App {
    held_keys: input::HeldKeys,
    proxy: EventLoopProxy<AppEvent>,
    #[cfg(windows)]
    agent_pipe: Option<flex_agent::pipe::Listener>,
    window: Option<Arc<Window>>,
    window_title: String,
    renderer: Option<Renderer>,
    scene: Option<PhysicalScene>,
    scene_file: Option<scene_file::SceneFile>,
    campaign: Option<CampaignRun>,
    camera_follow: Option<camera::CameraFollow>,
    camera_config: Option<flex_scene::CameraConfig>,
    camera_last_step: Option<u64>,
    tools: Option<ToolsOverlay>,
    start_tools: bool,
    ui_deadline: Option<Instant>,
    last_frame: Option<Instant>,
    visible: bool,
    surface_occluded: bool,
    window_occluded: bool,
    next_frame: Option<Instant>,
    retry_at: Option<Instant>,
    error: Option<String>,
    pacing: Option<PacingProbe>,
    #[cfg(windows)]
    last_pacing_report: Option<serde_json::Value>,
    #[cfg(windows)]
    recorder: Option<flex_agent::media::Recorder>,
    unsaved_reports: Vec<serde_json::Value>,
}

impl App {
    fn update_camera(&mut self) -> Result<(), String> {
        let config = self
            .scene
            .as_ref()
            .and_then(PhysicalScene::camera_config)
            .filter(|config| config.follow);
        let Some(config) = config else {
            self.camera_follow = None;
            self.camera_config = None;
            self.camera_last_step = None;
            if let Some(renderer) = &mut self.renderer {
                renderer.set_camera_focus_x(0.0)?;
            }
            return Ok(());
        };
        let Some(scene) = self.scene.as_ref() else {
            return Ok(());
        };
        let Some(player_x) = scene.player_position_x()? else {
            return Ok(());
        };
        let step = scene.physics_clock().0;
        let size = self
            .window
            .as_ref()
            .ok_or("No hay ventana para calcular la cámara")?
            .inner_size();
        let half_width = render::CAMERA_HALF_HEIGHT * size.width as f32 / size.height.max(1) as f32;
        if self.camera_follow.is_none()
            || self.camera_config != Some(config)
            || self.camera_last_step.is_some_and(|last| step < last)
        {
            self.camera_follow = Some(camera::CameraFollow::snap(
                player_x,
                config.bounds_x,
                half_width,
            ));
        }
        let focus_x = self
            .camera_follow
            .as_mut()
            .expect("camera follow was initialized")
            .update(player_x, config, half_width);
        self.camera_config = Some(config);
        self.camera_last_step = Some(step);
        if let Some(renderer) = &mut self.renderer {
            renderer.set_camera_focus_x(focus_x)?;
        }
        Ok(())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: String) {
        self.finish_pacing(Instant::now(), "application_error");
        eprintln!("{error}");
        self.error = Some(error);
        event_loop.exit();
    }

    fn advance_scene(&mut self, now: Instant) -> Result<(), String> {
        let Some(scene) = self.scene.as_mut() else {
            return Ok(());
        };
        let was_playing = scene.gameplay_outcome() == Some(flex_scene::Outcome::Playing);
        let steps = scene.advance(now)?;
        let outcome = scene.gameplay_outcome();
        let abilities = scene.abilities();
        if let Some(campaign) = &mut self.campaign {
            if was_playing {
                campaign.add_steps(steps);
            }
            if let Some(abilities) = abilities {
                campaign.set_abilities(abilities);
            }
            if let Some(outcome) = outcome {
                campaign.on_outcome(outcome);
            }
        }
        Ok(())
    }

    fn pacing_state(&self) -> PacingState {
        PacingState {
            visible: self.visible,
            occluded: self.surface_occluded || self.window_occluded,
            paused: self.scene.as_ref().is_some_and(PhysicalScene::is_paused),
            tools_enabled: self.tools.as_ref().is_some_and(ToolsOverlay::is_enabled),
        }
    }

    fn sync_pacing_state(&mut self, now: Instant) {
        let state = self.pacing_state();
        if let Some(probe) = &mut self.pacing {
            probe.set_state(now, state);
        }
    }

    fn collect_physics_samples(&mut self) {
        if let (Some(probe), Some(scene)) = (&mut self.pacing, &mut self.scene) {
            for sample in scene.take_measurement_samples() {
                probe.physics(sample);
            }
        }
    }

    fn save_pending_reports(&mut self) {
        let mut pending = Vec::new();
        for report in self.unsaved_reports.drain(..) {
            match pacing::output_directory().and_then(|dir| pacing::save(&report, &dir)) {
                Ok(path) => {
                    let message = format!("Medición guardada: {}", path.display());
                    eprintln!("{message}");
                    if let Some(scene) = &mut self.scene {
                        scene.set_notice(message);
                    }
                }
                Err(error) => {
                    let message = format!(
                        "No se pudo guardar la medición: {error}; se conserva en memoria mientras la aplicación siga abierta"
                    );
                    eprintln!("{message}");
                    if let Some(scene) = &mut self.scene {
                        scene.set_notice(message);
                    }
                    pending.push(report);
                }
            }
        }
        self.unsaved_reports = pending;
    }

    fn finish_pacing(&mut self, now: Instant, reason: &str) {
        self.collect_physics_samples();
        if let Some(probe) = self.pacing.take() {
            let reason = if now >= probe.deadline() {
                "deadline"
            } else {
                reason
            };
            let report = probe.finish(now, reason);
            #[cfg(windows)]
            if self.agent_pipe.is_some() {
                self.last_pacing_report = Some(report.clone());
            }
            self.unsaved_reports.push(report);
            if let Some(scene) = &mut self.scene {
                scene.set_measurement(false);
            }
            if let Some(renderer) = &mut self.renderer {
                renderer.set_pacing_measurement(false);
            }
        }
        self.save_pending_reports();
    }

    fn complete_pacing_if_due(&mut self, now: Instant) {
        if self.pacing.as_ref().is_some_and(|p| now >= p.deadline()) {
            self.finish_pacing(now, "deadline");
        }
    }

    fn toggle_pacing(&mut self, now: Instant) {
        self.complete_pacing_if_due(now);
        if self.pacing.is_some() {
            self.finish_pacing(now, "cancelled_by_f2");
            return;
        }
        let (Some(_), Some(renderer), Some(window)) = (&self.scene, &self.renderer, &self.window)
        else {
            eprintln!("F2 requiere la escena física y un renderer inicializado");
            return;
        };
        let adapter = renderer.pacing_adapter();
        let size = window.inner_size();
        self.pacing = Some(PacingProbe::new(
            now,
            self.pacing_state(),
            adapter,
            [size.width, size.height],
        ));
        if let Some(scene) = &mut self.scene {
            scene.set_measurement(true);
            scene.set_notice("Medición de pacing iniciada (300 s); F2 cancela");
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.set_pacing_measurement(true);
        }
        eprintln!("Medición de pacing iniciada durante 300 s; F2 cancela");
    }

    #[cfg(windows)]
    fn read_measurement(&self, uri: &str) -> Result<serde_json::Value, flex_agent::ToolError> {
        use flex_agent::{ToolError, measurements};
        if self.scene.is_none() || self.renderer.is_none() || self.window.is_none() {
            return Err(ToolError::new(
                "live_unavailable",
                "graphical application is not initialized",
            ));
        }
        match uri {
            measurements::PACING_URI => Ok(serde_json::json!({
                "schema_version": 1,
                "source": "live",
                "scope": "graphical_process",
                "process_id": std::process::id(),
                "status": if self.pacing.is_some() { "measuring" } else if self.last_pacing_report.is_some() { "finished" } else { "not_started" },
                "active": self.pacing.as_ref().map(|p| p.snapshot(Instant::now())),
                "last_report": self.last_pacing_report,
                "limitations": "F2 starts/cancels the 300 s probe; reading never starts it. Only the latest completed or interrupted report from this process is retained. No files are read. Active counters include already collected samples; reads do not flush queues or finish an overdue probe. No GPU/display timestamps.",
            })),
            measurements::MEMORY_URI => measurements::current_process_memory(),
            _ => Err(ToolError::new(
                "resource_not_found",
                "unknown measurement URI",
            )),
        }
    }

    fn set_visible(&mut self, visible: bool, now: Instant) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.next_frame = None;
        self.retry_at = None;
        self.ui_deadline = None;
        self.last_frame = None;
        if let Some(scene) = &mut self.scene {
            if visible {
                scene.resume_clock(now);
            } else {
                scene.suspend_clock();
            }
        }
        if visible {
            self.surface_occluded = false;
        }
        self.sync_pacing_state(now);
    }

    /// Offscreen render of the paused, visible window; `size` maps the window size to
    /// the output size. Returns the read-back, its size and the window size.
    #[cfg(windows)]
    fn render_offscreen(
        &mut self,
        size: impl FnOnce([u32; 2]) -> Result<[u32; 2], flex_agent::ToolError>,
        include_depth: bool,
    ) -> Result<(render::CaptureOutput, [u32; 2], [u32; 2]), flex_agent::ToolError> {
        use flex_agent::{ToolError, capture};
        let unavailable =
            |what: &str| ToolError::new("live_unavailable", format!("{what} is not initialized"));
        let scene = self
            .scene
            .as_ref()
            .ok_or_else(|| unavailable("physical scene"))?;
        capture_allowed(scene)?;
        let window = self
            .window
            .as_ref()
            .ok_or_else(capture::window_not_visible)?;
        if !self.visible
            || self.surface_occluded
            || self.window_occluded
            || window.is_minimized() == Some(true)
            || window.is_visible() == Some(false)
        {
            return Err(capture::window_not_visible());
        }
        let inner = window.inner_size();
        let window_size = [inner.width, inner.height];
        let output_size = size(window_size)?;
        let renderer = self
            .renderer
            .as_mut()
            .ok_or_else(|| unavailable("renderer"))?;
        let failed = |error: String| ToolError::new("capture_failed", error);
        let poses = scene.poses().map_err(failed)?;
        let lines = scene.debug_lines().map_err(failed)?;
        let floor = Some(scene.floor_pose());
        let point_lights = scene.point_lights();
        let visuals = render::RenderVisuals {
            lighting: scene.lighting(),
            theme: scene.theme(),
            time_seconds: scene.visual_time_seconds(),
            point_lights: &point_lights,
            bounds_x: scene.visual_bounds_x(),
            perspective: None,
        };
        let output = renderer
            .capture_with_visuals(&poses, floor, &lines, visuals, output_size, include_depth)
            .map_err(|error| match error {
                render::CaptureError::Timeout(message) => {
                    ToolError::new("capture_timeout", message)
                }
                render::CaptureError::Failed(message) => ToolError::new("capture_failed", message),
            })?;
        Ok((output, output_size, window_size))
    }

    #[cfg(windows)]
    fn physics_json(&self) -> serde_json::Value {
        let scene = self.scene.as_ref().expect("rendered scene");
        let (steps, simulated_seconds) = scene.physics_clock();
        serde_json::json!({
            "steps": steps,
            "simulated_seconds": simulated_seconds,
            "paused": scene.is_paused(),
        })
    }

    /// `frame_screenshot`: writes the paused window as a new PNG file; never advances physics.
    #[cfg(windows)]
    fn screenshot(
        &mut self,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, flex_agent::ToolError> {
        use flex_agent::media;
        let request = media::parse_screenshot(arguments)?;
        let (output, [width, height], window_size) =
            self.render_offscreen(|window| media::fit_size(window, request.max_side), false)?;
        let png = media::encode_png(width, height, &output.rgba);
        media::write_new(&request.path, &png)?;
        let path = request.path.display().to_string();
        if let Some(scene) = &mut self.scene {
            scene.set_notice(format!("Captura guardada: {path}"));
        }
        Ok(serde_json::json!({
            "path": path,
            "format": "png",
            "mime_type": "image/png",
            "width": width,
            "height": height,
            "bytes": png.len(),
            "window_size": window_size,
            "physics": self.physics_json(),
        }))
    }

    /// `frame_record`: start/stop/status/cancel. Frames are captured inside agent
    /// `sim_step` calls (see `recorded_step`), so physics only advances on request.
    #[cfg(windows)]
    fn record(
        &mut self,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, flex_agent::ToolError> {
        use flex_agent::media::{self, RecordRequest};
        match media::parse_record(arguments)? {
            RecordRequest::Start {
                path,
                max_side,
                every_steps,
            } => {
                if self.recorder.is_some() {
                    return Err(media::already_recording());
                }
                let (output, size, _) =
                    self.render_offscreen(|window| media::fit_size(window, max_side), false)?;
                let scene = self.scene.as_ref().expect("rendered scene");
                let (steps, _) = scene.physics_clock();
                let recorder = media::Recorder::new(
                    path,
                    size,
                    every_steps,
                    scene.timestep_seconds(),
                    steps,
                    &output.rgba,
                )?;
                let status = recorder.status();
                self.recorder = Some(recorder);
                if let Some(scene) = &mut self.scene {
                    scene.set_notice("Grabación iniciada: avanza con sim_step");
                }
                Ok(status)
            }
            RecordRequest::Status => Ok(self
                .recorder
                .as_ref()
                .map_or_else(|| serde_json::json!({ "recording": false }), |r| r.status())),
            RecordRequest::Cancel => {
                let recorder = self.recorder.take().ok_or_else(media::not_recording)?;
                let mut status = recorder.status();
                status["recording"] = false.into();
                status["cancelled"] = true.into();
                Ok(status)
            }
            RecordRequest::Stop => {
                if self
                    .recorder
                    .as_ref()
                    .ok_or_else(media::not_recording)?
                    .frame_due()
                {
                    let recorder = self.recorder.as_ref().expect("active recorder");
                    if !recorder.is_full() {
                        let size = recorder.size();
                        // Best effort: if the window is not visible the steps are
                        // reported as `unfilmed_steps` instead of blocking stop.
                        if let Ok((output, _, _)) = self.render_offscreen(|_| Ok(size), false) {
                            let _ = self
                                .recorder
                                .as_mut()
                                .expect("active recorder")
                                .push(&output.rgba);
                        }
                    }
                }
                let recorder = self.recorder.take().ok_or_else(media::not_recording)?;
                let (steps, _) = self.scene.as_ref().map_or((0, 0.0), |s| s.physics_clock());
                let result = recorder.finish(steps)?;
                if let Some(scene) = &mut self.scene {
                    scene.set_notice(format!(
                        "Grabación guardada: {}",
                        result["path"].as_str().unwrap_or_default()
                    ));
                }
                Ok(result)
            }
        }
    }

    /// Agent `sim_step` while recording: advances in chunks and captures one frame
    /// every `every_steps`. Invalid step counts fall through to the normal error.
    #[cfg(windows)]
    fn recorded_step(
        &mut self,
        arguments: serde_json::Value,
    ) -> Option<Result<serde_json::Value, flex_agent::ToolError>> {
        let steps = arguments
            .get("steps")
            .and_then(serde_json::Value::as_u64)
            .filter(|s| (1..=60).contains(s))? as u32;
        if arguments.as_object().is_some_and(|o| o.len() != 1) {
            return None;
        }
        let recorder = self.recorder.as_ref()?;
        if recorder.is_full() {
            return Some(Err(flex_agent::media::recording_full()));
        }
        Some(self.step_and_film(steps))
    }

    #[cfg(windows)]
    fn step_and_film(&mut self, steps: u32) -> Result<serde_json::Value, flex_agent::ToolError> {
        let before = self.scene.as_ref().map(|scene| scene.physics_clock().0);
        let mut last = None;
        let mut events = flex_agent::PluginEvents::default();
        let mut plugin_reported = false;
        let mut result = match self.film_steps(steps, &mut last, &mut events, &mut plugin_reported)
        {
            Err(cause) => {
                let applied = match (before, self.scene.as_ref()) {
                    (Some(before), Some(scene)) => scene.physics_clock().0.saturating_sub(before),
                    _ => 0,
                };
                let physics = if self.scene.is_some() {
                    self.physics_json()
                } else {
                    serde_json::Value::Null
                };
                let recording = self
                    .recorder
                    .as_ref()
                    .map_or(serde_json::Value::Null, |r| r.status());
                Err(flex_agent::media::step_interrupted(
                    cause, steps, applied, physics, recording,
                ))
            }
            Ok(()) => {
                let mut report = last.expect("at least one step");
                if let Some(object) = report.as_object_mut() {
                    object.insert(
                        "recording".into(),
                        self.recorder.as_ref().expect("active recorder").status(),
                    );
                }
                Ok(report)
            }
        };
        if plugin_reported {
            events.attach(&mut result);
        }
        result
    }

    /// Captures a frame left due by an earlier failed capture before advancing,
    /// so its steps stay in the video; then steps in chunks up to each frame.
    /// Plugin events of every chunk, including a failed one, are aggregated.
    #[cfg(windows)]
    fn film_steps(
        &mut self,
        steps: u32,
        last: &mut Option<serde_json::Value>,
        events: &mut flex_agent::PluginEvents,
        plugin_reported: &mut bool,
    ) -> Result<(), flex_agent::ToolError> {
        let mut remaining = steps;
        loop {
            let recorder = self.recorder.as_ref().expect("active recorder");
            if recorder.frame_due() && !recorder.is_full() {
                let size = recorder.size();
                let (output, _, _) = self.render_offscreen(|_| Ok(size), false)?;
                self.recorder
                    .as_mut()
                    .expect("active recorder")
                    .push(&output.rgba)?;
            }
            if remaining == 0 {
                return Ok(());
            }
            let recorder = self.recorder.as_ref().expect("active recorder");
            let chunk = if recorder.is_full() {
                remaining
            } else {
                remaining.min(recorder.steps_until_frame())
            };
            let scene = self.scene.as_mut().ok_or_else(|| {
                flex_agent::ToolError::new("live_unavailable", "physical scene is not initialized")
            })?;
            let chunk_result = recorded_scene_step(
                scene,
                self.recorder.as_mut().expect("active recorder"),
                chunk,
                Instant::now(),
            );
            let report = match &chunk_result {
                Ok(report) => Some(report),
                Err(error) => error.data.as_ref(),
            };
            if let Some(report) = report {
                *plugin_reported |= events.merge_report(report)?;
            }
            *last = Some(chunk_result?);
            remaining -= chunk;
        }
    }

    /// Read-only AG-12 capture of the current interpolated scene; never advances physics.
    #[cfg(windows)]
    fn capture_frame(
        &mut self,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, flex_agent::ToolError> {
        use flex_agent::capture;
        let request = capture::parse_request(arguments)?;
        let (output, [width, height], window_size) = self.render_offscreen(
            |window| capture::capture_size(window, request.max_side),
            request.include_depth,
        )?;
        let scene = self.scene.as_ref().expect("rendered scene");
        let (steps, simulated_seconds) = scene.physics_clock();
        capture::result(&capture::CapturedFrame {
            width,
            height,
            window_size,
            rgba: output.rgba,
            depth: output.depth,
            camera: capture::CameraInfo {
                eye: self.renderer.as_ref().expect("renderer").camera_pose().0,
                target: self.renderer.as_ref().expect("renderer").camera_pose().1,
                half_height_m: render::CAMERA_HALF_HEIGHT,
                near_m: render::CAMERA_NEAR,
                far_m: render::CAMERA_FAR,
            },
            steps,
            simulated_seconds,
            paused: scene.is_paused(),
        })
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        if !self.visible {
            return;
        }
        #[cfg(windows)]
        if self.agent_pipe.is_some() && self.scene.as_ref().is_some_and(PhysicalScene::has_fault) {
            return;
        }
        let now = Instant::now();
        if !self.surface_occluded
            && let Err(error) = self.advance_scene(now)
        {
            #[cfg(windows)]
            if self.agent_pipe.is_some()
                && let Some(scene) = &mut self.scene
                && scene.has_fault()
            {
                scene.set_paused(true, now);
                scene.set_notice(error);
                return;
            }
            return self.fail(event_loop, error);
        }
        let (boxes, lines) = if let Some(scene) = &mut self.scene {
            let poses = match scene.poses() {
                Ok(poses) => poses,
                Err(error) => return self.fail(event_loop, error),
            };
            let lines = match scene.debug_lines() {
                Ok(lines) => lines,
                Err(error) => return self.fail(event_loop, error),
            };
            (poses, lines)
        } else {
            // The farther blue box is submitted last; the overlap must remain orange.
            (
                vec![
                    BoxPose::default(),
                    BoxPose {
                        position: [0.45, 2.0, -1.0],
                        ..BoxPose::default()
                    },
                ],
                vec![DebugLine {
                    start: [-2.0, 0.1, 1.0],
                    end: [2.0, 0.1, 1.0],
                    color: [1.0, 1.0, 1.0, 1.0],
                }],
            )
        };
        if let Err(error) = self.update_camera() {
            return self.fail(event_loop, error);
        }
        let mut title = gameplay_title(
            self.campaign.as_ref(),
            self.scene
                .as_ref()
                .and_then(PhysicalScene::gameplay_outcome),
        );
        if self.campaign.is_none()
            && self
                .scene
                .as_ref()
                .and_then(PhysicalScene::abilities)
                .is_some_and(|abilities| abilities.melt)
        {
            title.push_str(" | F: licuar");
        }
        if title != self.window_title
            && let Some(window) = &self.window
        {
            window.set_title(&title);
            self.window_title = title;
        }
        self.collect_physics_samples();
        let profiling = self.tools.as_ref().is_some_and(ToolsOverlay::is_enabled);
        let frame_seconds = profiling
            .then(|| {
                self.last_frame
                    .map(|last| now.saturating_duration_since(last).as_secs_f64())
            })
            .flatten();
        self.last_frame = profiling.then_some(now);
        let floor = self.scene.as_ref().and_then(|scene| {
            #[cfg(windows)]
            if self.agent_pipe.is_some() {
                return Some(scene.floor_pose());
            }
            scene.uses_declarative_scene().then(|| scene.floor_pose())
        });
        let snapshot = if profiling {
            match self.scene.as_ref().map(PhysicalScene::snapshot).transpose() {
                Ok(snapshot) => snapshot,
                Err(error) => return self.fail(event_loop, error),
            }
        } else {
            None
        };
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let device = renderer.device.clone();
        let queue = renderer.queue.clone();
        let mut output = None;
        let started = profiling.then(Instant::now);
        let lighting = self.scene.as_ref().and_then(PhysicalScene::lighting);
        let point_lights = self
            .scene
            .as_ref()
            .map(PhysicalScene::point_lights)
            .unwrap_or_default();
        let visuals = render::RenderVisuals {
            lighting,
            theme: self
                .scene
                .as_ref()
                .map_or(flex_scene::VisualTheme::Classic, PhysicalScene::theme),
            time_seconds: self
                .scene
                .as_ref()
                .map_or(0.0, PhysicalScene::visual_time_seconds),
            point_lights: &point_lights,
            bounds_x: self
                .scene
                .as_ref()
                .map_or([-16.0, 16.0], PhysicalScene::visual_bounds_x),
            perspective: None,
        };
        let result = renderer.render_with_visuals(&boxes, floor, &lines, visuals, |encoder, view| {
            if let (Some(tools), Some(snapshot)) = (&mut self.tools, &snapshot) {
                output = Some(tools.paint(&device, &queue, encoder, view, snapshot));
            }
        });
        let presented_at = renderer.take_presentation_time();
        if let Some(presented_at) = presented_at {
            if self.surface_occluded && matches!(result, Ok(RenderStatus::Presented)) {
                let mut state = self.pacing_state();
                state.occluded = self.window_occluded;
                if let Some(probe) = &mut self.pacing {
                    probe.set_state(presented_at, state);
                }
            }
            if let Some(probe) = &mut self.pacing {
                probe.presented(presented_at);
            }
        }
        if matches!(&output, Some(Ok(Some(_))))
            && let Some(tools) = &mut self.tools
        {
            tools.finish_frame();
        }
        if let (Some(scene), Some(started)) = (&mut self.scene, started) {
            scene.set_timings(frame_seconds, Some(started.elapsed().as_secs_f64()));
        }
        let output = match output {
            Some(Ok(frame)) => frame,
            Some(Err(error)) => return self.fail(event_loop, format!("Error de egui: {error:?}")),
            None => None,
        };
        match result {
            Ok(RenderStatus::Presented) => {
                self.retry_at = None;
                if self.surface_occluded {
                    self.surface_occluded = false;
                    if let Some(scene) = &mut self.scene {
                        scene.resume_clock(Instant::now());
                    }
                    self.sync_pacing_state(Instant::now());
                }
                self.next_frame = self
                    .scene
                    .as_ref()
                    .filter(|scene| !scene.is_paused())
                    .map(|_| Instant::now() + FRAME_INTERVAL);
            }
            Ok(RenderStatus::Occluded) => {
                self.surface_occluded = true;
                self.sync_pacing_state(Instant::now());
                self.next_frame = None;
                if let Some(scene) = &mut self.scene {
                    scene.suspend_clock();
                }
                // winit does not emit Occluded events on Windows.
                self.retry_at = Some(Instant::now() + RETRY_INTERVAL);
            }
            Ok(RenderStatus::Retry) => {
                if let Some(probe) = &mut self.pacing {
                    probe.retry(Instant::now());
                }
                self.next_frame = None;
                self.retry_at = Some(Instant::now() + RETRY_INTERVAL);
            }
            Err(error) => return self.fail(event_loop, error),
        }
        if let Some(frame) = output {
            self.ui_deadline = if frame.repaint_after == Duration::MAX {
                None
            } else {
                Instant::now().checked_add(frame.repaint_after)
            };
            let mut changed = !frame.batch.rejected.is_empty();
            if let Some(scene) = &mut self.scene {
                for rejection in frame.batch.rejected {
                    scene.set_notice(format!(
                        "Acción {} rechazada: {}",
                        rejection.action_index, rejection.reason
                    ));
                }
            }
            for command in frame.batch.commands {
                changed = true;
                let scenario_change = matches!(
                    &command,
                    Command::Reset(_)
                        | Command::LoadSceneExample(_)
                        | Command::LoadScenario(_)
                        | Command::AddBody
                        | Command::SetParameters(_)
                        | Command::SetBodyLocks { .. }
                        | Command::SetDebugDraw(_)
                );
                if let Some(scene) = &mut self.scene {
                    let result = scene.apply(command, Instant::now());
                    if let Err(error) = result {
                        scene.set_notice(format!("Comando rechazado: {error}"));
                        if scene.has_fault() {
                            return self.fail(event_loop, format!("Física inválida: {error}"));
                        }
                    } else if scenario_change && let Some(probe) = &mut self.pacing {
                        probe.scenario_changed(Instant::now());
                    }
                }
                self.collect_physics_samples();
                self.sync_pacing_state(Instant::now());
            }
            if let Some(scene) = &mut self.scene
                && (!self.visible || self.surface_occluded)
            {
                scene.suspend_clock();
            }
            self.complete_pacing_if_due(Instant::now());
            if changed && let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    fn handle_key(&mut self, event_loop: &ActiveEventLoop, key: &Key) {
        let Some(scene) = self.scene.as_ref() else {
            return;
        };
        let has_controller = scene.has_controller();
        let command = match key {
            Key::Named(NamedKey::Space) if !has_controller => Some('p'),
            Key::Named(NamedKey::Enter) => Some('e'),
            Key::Character(c) if c.eq_ignore_ascii_case("p") => Some('p'),
            Key::Character(c) if c.eq_ignore_ascii_case("r") => Some('r'),
            Key::Character(c) if c.eq_ignore_ascii_case("s") => Some('s'),
            Key::Character(c) if c.eq_ignore_ascii_case("n") => Some('n'),
            _ => None,
        };
        let Some(command) = command else {
            return;
        };
        let now = Instant::now();
        if self.visible
            && !self.surface_occluded
            && let Err(error) = self.advance_scene(now)
        {
            return self.fail(event_loop, error);
        }
        let Some(scene) = &mut self.scene else {
            return;
        };
        let mut scenario_changed = false;
        let result = match command {
            'p' => {
                let paused = !scene.is_paused();
                scene.set_paused(paused, now);
                eprintln!(
                    "{}",
                    if paused {
                        "Física pausada"
                    } else {
                        "Física reanudada"
                    }
                );
                Ok(())
            }
            'r' => {
                let abilities = if let Some(campaign) = &mut self.campaign {
                    campaign.restart_level();
                    Some(campaign.abilities())
                } else {
                    None
                };
                let result = if let Some(abilities) = abilities {
                    scene.reset_with_abilities(now, Some(abilities))
                } else {
                    scene.reset(now)
                };
                if result.is_ok() {
                    self.camera_follow = None;
                    scenario_changed = true;
                    eprintln!("Escenario reiniciado; pausa={}", scene.is_paused());
                }
                result
            }
            'e' => {
                if let Some(campaign) = &mut self.campaign
                    && campaign.outcome() == flex_scene::Outcome::Won
                {
                    let restarting_campaign = !campaign.advance();
                    let inherited_abilities = if !restarting_campaign {
                        Some(campaign.abilities())
                    } else {
                        campaign.restart_campaign();
                        None
                    };
                    let path = campaign.current_level().to_path_buf();
                    let (source, parsed) = scene_file::SceneFile::open(path, now);
                    let loaded = scene.load_file_result_with_abilities(
                        source.path(),
                        parsed,
                        now,
                        inherited_abilities,
                    );
                    if loaded {
                        self.camera_follow = None;
                        if restarting_campaign
                            && let Some(abilities) = scene.abilities()
                            && let Some(campaign) = &mut self.campaign
                        {
                            campaign.set_level_start_abilities(abilities);
                        }
                        scenario_changed = true;
                        Ok(())
                    } else {
                        Err("No se pudo cargar el siguiente nivel de la campaña".into())
                    }
                } else {
                    Ok(())
                }
            }
            's' => {
                if !scene.is_paused() {
                    scene.set_notice("Pause la física antes de avanzar un paso");
                    Ok(())
                } else {
                    scene.single_step()
                }
            }
            'n' => match scene.add_box() {
                Ok(true) => {
                    scenario_changed = true;
                    Ok(())
                }
                Ok(false) => {
                    eprintln!("Límite de 64 cajas alcanzado");
                    Ok(())
                }
                Err(error) => Err(error),
            },
            _ => unreachable!(),
        };
        if let Err(error) = result {
            return self.fail(event_loop, error);
        }
        if !self.visible || self.surface_occluded {
            scene.suspend_clock();
        }
        if scenario_changed && let Some(probe) = &mut self.pacing {
            probe.scenario_changed(Instant::now());
        }
        self.collect_physics_samples();
        self.sync_pacing_state(Instant::now());
        self.complete_pacing_if_due(Instant::now());
        self.next_frame = None;
        if self.visible
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(window) = self.window.clone() {
            self.set_visible(true, Instant::now());
            window.request_redraw();
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(DEFAULT_TITLE)
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                return self.fail(event_loop, format!("No se pudo crear la ventana: {error}"));
            }
        };
        match pollster::block_on(Renderer::new(window.clone(), self.proxy.clone())) {
            Ok(renderer) => {
                let mut tools = self
                    .scene
                    .as_ref()
                    .map(|_| ToolsOverlay::new(window.clone(), renderer.surface_format));
                if self.start_tools
                    && let Some(tools) = &mut tools
                    && let Err(error) = tools.enable(&renderer.device)
                {
                    return self.fail(event_loop, format!("No se pudo activar egui: {error:?}"));
                }
                self.tools = tools;
                self.renderer = Some(renderer);
                self.window = Some(window.clone());
                self.visible = true;
                if let Some(scene) = &mut self.scene {
                    scene.set_profiling(self.start_tools);
                    scene.resume_clock(Instant::now());
                    eprintln!(
                        "Controles: A/D o flechas mover jugador, Espacio saltar (sin jugador: pausa), P pausa, F1 herramientas, F2 medición 300 s, S paso en pausa, R reset, N añadir caja, Escape salir"
                    );
                }
                window.request_redraw();
            }
            Err(error) => self.fail(event_loop, error),
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.set_visible(false, Instant::now());
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::RendererError(error) => self.fail(event_loop, error),
            #[cfg(windows)]
            AppEvent::Agent(request) => {
                let resource_read = matches!(
                    request.method(),
                    Some("resources/read" | "resources/list" | "resources/templates/list")
                );
                request.respond(|message| {
                    if resource_read {
                        return flex_agent::handle_request_with_resources(
                            message,
                            true,
                            |_, _| unreachable!("resource reads never execute tools"),
                            |uri| self.read_measurement(uri),
                        );
                    }
                    flex_agent::handle_request(message, true, |name, arguments| {
                        if name == flex_agent::capture::CAPTURE_TOOL {
                            return self.capture_frame(arguments);
                        }
                        if name == flex_agent::media::SCREENSHOT_TOOL {
                            return self.screenshot(arguments);
                        }
                        if name == flex_agent::media::RECORD_TOOL {
                            return self.record(arguments);
                        }
                        let recorded = if name == "sim_step" {
                            self.recorded_step(arguments.clone())
                        } else {
                            None
                        };
                        let scene = self.scene.as_mut().ok_or_else(|| {
                            flex_agent::ToolError::new(
                                "live_unavailable",
                                "physical scene is not initialized",
                            )
                        })?;
                        let result = recorded
                            .unwrap_or_else(|| scene.apply_agent(name, arguments, Instant::now()));
                        if result.is_ok() && matches!(name, "sim_reset" | "sim_load_scene") {
                            self.camera_follow = None;
                        }
                        if let Err(error) = &result {
                            scene.set_notice(format!(
                                "Comando agente rechazado: {}: {}",
                                error.code, error.message
                            ));
                        } else if !matches!(
                            name,
                            "sim_state" | "sim_contacts" | "sim_pause" | "sim_step"
                        ) && let Some(probe) = &mut self.pacing
                        {
                            probe.scenario_changed(Instant::now());
                        }
                        if !self.visible || self.surface_occluded {
                            scene.suspend_clock();
                        }
                        result
                    })
                });
                if resource_read {
                    return;
                }
                self.collect_physics_samples();
                self.sync_pacing_state(Instant::now());
                self.next_frame = None;
                if self.visible
                    && let Some(window) = &self.window
                {
                    window.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if window.id() != id {
            return;
        }
        let response = self
            .tools
            .as_mut()
            .map(|tools| tools.on_window_event(&event));
        // egui-winit reports repaint for RedrawRequested itself; re-requesting
        // it there would keep even an idle, paused application spinning.
        if response.as_ref().is_some_and(|r| r.repaint)
            && !matches!(
                event,
                WindowEvent::RedrawRequested | WindowEvent::CloseRequested
            )
        {
            window.request_redraw();
        }
        let consumed = response.as_ref().is_some_and(|r| r.consumed);
        match event {
            WindowEvent::CloseRequested => {
                self.complete_pacing_if_due(Instant::now());
                self.finish_pacing(Instant::now(), "window_closed");
                event_loop.exit();
            }
            WindowEvent::Focused(false) => {
                self.held_keys.clear();
                if let Some(scene) = &mut self.scene {
                    scene.set_player_input(self.held_keys.control_input());
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if self
                    .held_keys
                    .update(event.physical_key, event.state.is_pressed(), consumed)
                    && let Some(scene) = &mut self.scene
                {
                    scene.set_player_input(self.held_keys.control_input());
                }
                if !event.state.is_pressed() || event.repeat {
                    return;
                }
                if event.logical_key == Key::Named(NamedKey::F2) {
                    self.toggle_pacing(Instant::now());
                    window.request_redraw();
                } else if event.logical_key == Key::Named(NamedKey::F1) {
                    if let (Some(tools), Some(renderer)) = (&mut self.tools, &self.renderer) {
                        let result = if tools.is_enabled() {
                            tools.disable()
                        } else {
                            tools.enable(&renderer.device)
                        };
                        if let Err(error) = result {
                            return self
                                .fail(event_loop, format!("No se pudo alternar egui: {error:?}"));
                        }
                        if let Some(scene) = &mut self.scene {
                            scene.set_profiling(tools.is_enabled());
                        }
                        self.last_frame = None;
                        self.ui_deadline = None;
                        self.sync_pacing_state(Instant::now());
                        window.request_redraw();
                    }
                } else if consumed {
                } else if event.logical_key == Key::Named(NamedKey::Escape) {
                    self.complete_pacing_if_due(Instant::now());
                    self.finish_pacing(Instant::now(), "escape");
                    event_loop.exit();
                } else {
                    self.handle_key(event_loop, &event.logical_key);
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(probe) = &mut self.pacing {
                    probe.resized(Instant::now(), [size.width, size.height]);
                }
                let visible =
                    size.width > 0 && size.height > 0 && !window.is_minimized().unwrap_or(false);
                self.set_visible(visible, Instant::now());
                if let Some(renderer) = &mut self.renderer {
                    if let Err(error) = renderer.resize(size) {
                        return self.fail(event_loop, error);
                    }
                    if let Some(tools) = &mut self.tools {
                        tools.resize(size);
                    }
                }
                if visible {
                    window.request_redraw();
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.window_occluded = occluded;
                self.set_visible(!occluded, Instant::now());
                self.sync_pacing_state(Instant::now());
                if !occluded {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.redraw(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        self.complete_pacing_if_due(now);
        // This is the same event-loop command boundary used by inspector/IPC
        // commands, never inside physics advancement or painting.
        if let Some(source) = &mut self.scene_file
            && let Some(parsed) = source.poll(now)
            && let Some(scene) = &mut self.scene
        {
            let loaded = scene.load_file_result(source.path(), parsed, now);
            if loaded {
                self.camera_follow = None;
            }
            if !self.visible || self.surface_occluded {
                scene.suspend_clock();
            }
            if loaded && let Some(probe) = &mut self.pacing {
                probe.scenario_changed(now);
            }
            self.next_frame = None;
            if self.visible
                && let Some(window) = &self.window
            {
                window.request_redraw();
            }
        }
        let watch_deadline = self
            .scene_file
            .as_ref()
            .map(scene_file::SceneFile::deadline);
        if self
            .window
            .as_ref()
            .is_some_and(|w| w.is_minimized().unwrap_or(false))
        {
            self.set_visible(false, Instant::now());
        }
        if !self.visible {
            let deadline = earliest(
                self.pacing.as_ref().map(PacingProbe::deadline),
                watch_deadline,
            );
            event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
            return;
        }
        if self.retry_at.is_none()
            && self.next_frame.is_none()
            && self.scene.as_ref().is_some_and(|scene| !scene.is_paused())
        {
            self.next_frame = Some(Instant::now() + FRAME_INTERVAL);
        }
        let next = match (self.next_frame, self.ui_deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let redraw_deadline = self.retry_at.or(next);
        let now = Instant::now();
        if self.pacing.as_ref().is_some_and(|p| now >= p.deadline()) {
            self.complete_pacing_if_due(now);
            event_loop.set_control_flow(
                earliest(redraw_deadline, watch_deadline)
                    .map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
            );
            return;
        }
        let deadline = earliest(
            earliest(
                redraw_deadline,
                self.pacing.as_ref().map(PacingProbe::deadline),
            ),
            watch_deadline,
        );
        if let Some(deadline) = deadline {
            if now >= deadline {
                self.retry_at = None;
                if self.next_frame.is_some_and(|t| t <= now) {
                    self.next_frame = None;
                }
                if self.ui_deadline.is_some_and(|t| t <= now) {
                    self.ui_deadline = None;
                }
                if redraw_deadline.is_some_and(|d| d <= now)
                    && let Some(window) = &self.window
                {
                    window.request_redraw();
                }
                event_loop.set_control_flow(
                    watch_deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
                );
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            }
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "physics-blob")]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--physics-blob")
    {
        return physical_playground::run();
    }
    if let Some(arg) = std::env::args_os().nth(1) {
        if arg == "--soft-playground" {
            return soft_playground::run(false);
        }
        if arg == "--soft-campaign" {
            return soft_playground::run(true);
        }
    }
    let options = scene_file::Options::parse(std::env::args_os().skip(1))?;
    let agent_pipe_name = options.agent_pipe;
    let start_tools = options.tools;
    #[cfg(not(windows))]
    if agent_pipe_name.is_some() {
        return Err("--agent-pipe requiere Windows".into());
    }
    let mut scene = if options.renderer_probe {
        None
    } else {
        Some(PhysicalScene::new()?)
    };
    let mut campaign_run = None;
    let scene_file = if let Some(path) = options.campaign {
        let campaign = flex_scene::load_campaign(&path).map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        })?;
        let mut run = CampaignRun::new(campaign);
        let level_path = run.current_level().to_path_buf();
        let (source, parsed) = scene_file::SceneFile::open(level_path, Instant::now());
        let loaded = scene
            .as_mut()
            .is_some_and(|scene| scene.load_file_result(source.path(), parsed, Instant::now()));
        if !loaded {
            return Err("No se pudo cargar el nivel inicial de la campaña".into());
        }
        if let Some(abilities) = scene.as_ref().and_then(PhysicalScene::abilities) {
            run.set_level_start_abilities(abilities);
        }
        campaign_run = Some(run);
        None
    } else if let Some(path) = options.scene {
        let (source, parsed) = scene_file::SceneFile::open(path, Instant::now());
        if let Some(scene) = &mut scene {
            scene.load_file_result(source.path(), parsed, Instant::now());
        }
        options.watch_scene.then_some(source)
    } else {
        None
    };
    let mut plugins: Vec<Box<dyn flex_plugin_api::Plugin>> = Vec::new();
    if options.plugin_demo_gravity {
        plugins.push(Box::new(flex_agent::DemoGravityPlugin));
        eprintln!("Plugin nativo activado: examples.gravity");
    }
    if options.plugin_demo_balance_damper {
        plugins.push(Box::new(balance_damper_demo()));
        eprintln!("Plugin nativo activado: examples.balance-damper (caja 0)");
    }
    for path in &options.plugin_wasm {
        plugins.push(Box::new(load_wasm_plugin(
            path,
            options.plugin_wasm_allow,
            options.plugin_wasm_fuel,
        )?));
    }
    if !plugins.is_empty() {
        scene
            .as_mut()
            .ok_or("--plugin-demo-* y --plugin-wasm requieren física")?
            .enable_plugins(plugins)?;
    }
    if let Some(path) = options.trace {
        let trace = trace::Trace::load(&path)?;
        eprintln!(
            "Traza activada: {} ({} fotogramas)",
            path.display(),
            trace.frame_count()
        );
        scene
            .as_mut()
            .ok_or("--trace requiere física")?
            .set_trace(trace);
    }
    if options.start_paused {
        scene
            .as_mut()
            .ok_or("--start-paused requiere física")?
            .set_paused(true, Instant::now());
        eprintln!("Física en pausa al inicio (--start-paused)");
    }
    if let Some(theme) = options.theme_override
        && let Some(scene) = scene.as_mut()
    {
        scene.set_theme_override(Some(theme));
    }
    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    #[cfg(windows)]
    let agent_pipe = if let Some(name) = agent_pipe_name {
        let proxy = event_loop.create_proxy();
        let listener = flex_agent::pipe::listen(&name, move |request| {
            proxy.send_event(AppEvent::Agent(request)).is_ok()
        })?;
        eprintln!("Control agente local activado: {name}");
        Some(listener)
    } else {
        None
    };
    let mut app = App {
        held_keys: input::HeldKeys::default(),
        proxy: event_loop.create_proxy(),
        #[cfg(windows)]
        agent_pipe,
        window: None,
        window_title: DEFAULT_TITLE.into(),
        renderer: None,
        scene,
        scene_file,
        campaign: campaign_run,
        camera_follow: None,
        camera_config: None,
        camera_last_step: None,
        tools: None,
        start_tools,
        ui_deadline: None,
        last_frame: None,
        visible: false,
        surface_occluded: false,
        window_occluded: false,
        next_frame: None,
        retry_at: None,
        error: None,
        pacing: None,
        #[cfg(windows)]
        last_pacing_report: None,
        #[cfg(windows)]
        recorder: None,
        unsaved_reports: Vec::new(),
    };
    let result = event_loop.run_app(&mut app);
    #[cfg(windows)]
    drop(app.agent_pipe.take());
    app.complete_pacing_if_due(Instant::now());
    app.finish_pacing(Instant::now(), "event_loop_stopped");
    result?;
    if let Some(error) = app.error {
        return Err(error.into());
    }
    Ok(())
}

fn earliest(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod campaign_title_tests {
    use super::*;

    fn run() -> CampaignRun {
        CampaignRun::new(flex_scene::Campaign {
            name: "stub".into(),
            levels: vec!["one.json".into(), "two.json".into()],
        })
    }

    #[test]
    fn non_campaign_titles_remain_unchanged() {
        assert_eq!(gameplay_title(None, None), DEFAULT_TITLE);
        assert_eq!(
            gameplay_title(None, Some(flex_scene::Outcome::Playing)),
            "Project Flex Rabbit — Alcanza la meta verde | R: reiniciar"
        );
        assert_eq!(
            gameplay_title(None, Some(flex_scene::Outcome::Won)),
            "Project Flex Rabbit — ¡Meta alcanzada! | R: reiniciar"
        );
        assert_eq!(
            gameplay_title(None, Some(flex_scene::Outcome::Lost)),
            "Project Flex Rabbit — Caíste | R: reiniciar"
        );
    }

    #[test]
    fn campaign_titles_include_progress_time_losses_and_transitions() {
        let mut run = run();
        run.add_steps(90);
        run.on_outcome(flex_scene::Outcome::Lost);
        run.on_outcome(flex_scene::Outcome::Playing);
        assert_eq!(
            gameplay_title(Some(&run), Some(flex_scene::Outcome::Playing)),
            "Project Flex Rabbit — Nivel 1/2 | Alcanza la meta verde | 1.5 s | Caídas: 1 | Habilidades: ninguna | R: reiniciar"
        );
        run.on_outcome(flex_scene::Outcome::Won);
        assert!(
            gameplay_title(Some(&run), Some(flex_scene::Outcome::Won))
                .ends_with(" | R: reiniciar | Enter: siguiente")
        );
        assert!(run.advance());
        run.on_outcome(flex_scene::Outcome::Won);
        assert_eq!(
            gameplay_title(Some(&run), Some(flex_scene::Outcome::Won)),
            "Project Flex Rabbit — Nivel 2/2 | ¡Campaña completada! | 0.0 s | Caídas: 1 | Habilidades: ninguna | R: reiniciar"
        );
        run.set_abilities(flex_physics::Abilities {
            melt: true,
            ..flex_physics::Abilities::default()
        });
        assert!(
            gameplay_title(Some(&run), Some(flex_scene::Outcome::Won))
                .contains("Habilidades: melt (F)")
        );
    }
}

#[cfg(windows)]
fn recorded_scene_step(
    scene: &mut PhysicalScene,
    recorder: &mut flex_agent::media::Recorder,
    steps: u32,
    now: Instant,
) -> Result<serde_json::Value, flex_agent::ToolError> {
    let before = scene.physics_clock().0;
    let result = scene.apply_agent("sim_step", serde_json::json!({ "steps": steps }), now);
    // A physics fault can stop a chunk after some steps were already committed.
    let applied = scene.physics_clock().0.saturating_sub(before);
    recorder.advanced(applied as u32);
    result
}

/// AG-12 precondition, checked before any window, GPU or clock access.
#[cfg(windows)]
fn capture_allowed(scene: &PhysicalScene) -> Result<(), flex_agent::ToolError> {
    flex_agent::capture::require_paused(scene.is_paused())
}

#[cfg(test)]
mod wasm_plugin_tests {
    use super::*;
    use flex_plugin_api::{Capabilities, Capability};
    use serde_json::json;
    use std::path::PathBuf;

    fn example(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("schemas")
            .join("examples")
            .join("plugins")
            .join(name)
    }

    /// The committed binaries are reviewable only through their WAT sources.
    /// `FLEX_WRITE_WASM=1` regenerates them.
    #[test]
    fn example_wasm_binaries_match_their_wat_sources() {
        for name in ["wasm-rain", "wasm-spin"] {
            let compiled = wat::parse_file(example(&format!("{name}.wat"))).unwrap();
            let binary = example(&format!("{name}.wasm"));
            if std::env::var_os("FLEX_WRITE_WASM").is_some() {
                std::fs::write(&binary, &compiled).unwrap();
            }
            assert_eq!(
                std::fs::read(&binary).unwrap(),
                compiled,
                "{name}.wasm is stale; rerun with FLEX_WRITE_WASM=1"
            );
        }
    }

    #[test]
    fn wasm_capabilities_are_denied_unless_allowed() {
        let error = |name: &str| {
            load_wasm_plugin(&example(name), Capabilities::NONE, None)
                .err()
                .expect("load must fail")
        };
        let denied = error("wasm-rain.wasm");
        assert!(denied.contains("capability_not_allowed"), "{denied}");
        assert!(!error("missing.wasm").is_empty());
        let text = error("wasm-rain.wat");
        assert!(text.contains("invalid_module"), "{text}");
    }

    #[test]
    fn wasm_plugins_run_in_the_app_host_and_fault_in_isolation() {
        let now = Instant::now();
        let rain = load_wasm_plugin(
            &example("wasm-rain.wasm"),
            Capabilities::of(&[Capability::SpawnBodies]),
            None,
        )
        .unwrap();
        let spin = load_wasm_plugin(&example("wasm-spin.wasm"), Capabilities::NONE, None).unwrap();
        let mut scene = PhysicalScene::new().unwrap();
        let boxes = |scene: &mut PhysicalScene| {
            scene.apply_agent("sim_state", json!({}), now).unwrap()["boxes"]
                .as_array()
                .unwrap()
                .len()
        };
        let initial = boxes(&mut scene);
        scene
            .enable_plugins(vec![Box::new(rain), Box::new(spin)])
            .unwrap();
        scene
            .apply_agent("sim_pause", json!({"paused": true}), now)
            .unwrap();

        let first = scene
            .apply_agent("sim_step", json!({"steps": 60}), now)
            .unwrap();
        assert_eq!(first["plugin_events"], json!([]), "{first}");
        let mut events = Vec::new();
        for _ in 0..2 {
            let report = scene
                .apply_agent("sim_step", json!({"steps": 60}), now)
                .unwrap();
            assert_eq!(report["steps_completed"], 60);
            assert!(report["diagnostics"]["fault"].is_null(), "{report}");
            events.extend(report["plugin_events"].as_array().unwrap().iter().cloned());
        }
        // Only the looping guest faults, once, at its tick 120.
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0]["name"], "examples.wasm-spin");
        assert_eq!(events[0]["tick"], 120);
        assert!(
            events[0]["detail"]
                .as_str()
                .unwrap()
                .contains("out_of_fuel"),
            "{events:?}"
        );
        // The rain guest keeps spawning: ticks 0, 30, ..., 150.
        assert_eq!(boxes(&mut scene) - initial, 6);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn recorded_scene_step_keeps_progress_from_a_faulted_chunk() {
        use serde_json::json;
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene
            .apply_agent("sim_pause", json!({"paused": true}), now)
            .unwrap();
        let mut recorder = flex_agent::media::Recorder::new(
            "unused.png".into(),
            [2, 2],
            4,
            scene.timestep_seconds(),
            0,
            &[0; 16],
        )
        .unwrap();
        recorded_scene_step(&mut scene, &mut recorder, 1, now).unwrap();
        assert_eq!(recorder.status()["pending_steps"], 1);
        scene
            .apply_agent(
                "sim_add_box",
                json!({"center": [4, 5, 0], "angular_velocity_z": f32::MAX}),
                now,
            )
            .unwrap();
        let before = scene.physics_clock().0;
        let error = recorded_scene_step(&mut scene, &mut recorder, 3, now).unwrap_err();
        let applied = scene.physics_clock().0 - before;
        assert_eq!(error.code, "invalid_state");
        assert!(applied > 0 && applied < 3, "applied {applied} steps");
        let pending = 1 + applied;
        assert_eq!(recorder.status()["pending_steps"], pending);
        assert_eq!(recorder.status()["frames"], 1);
        assert_eq!(u64::from(recorder.steps_until_frame()), 4 - pending);
        assert_eq!(recorder.frame_due(), pending >= 4);

        // An already faulted world rejects without advancing or losing the tail.
        let clock = scene.physics_clock();
        assert_eq!(
            recorded_scene_step(&mut scene, &mut recorder, 1, now)
                .unwrap_err()
                .code,
            "invalid_state"
        );
        assert_eq!(scene.physics_clock(), clock);
        assert_eq!(recorder.status()["pending_steps"], pending);
    }

    #[test]
    fn capture_requires_pause_and_rejection_leaves_physics_unchanged() {
        let mut scene = PhysicalScene::new().unwrap();
        let now = Instant::now();
        scene.set_paused(false, now);
        scene.advance(now).unwrap();
        let before = (
            scene.physics_clock(),
            format!("{:?}", scene.poses().unwrap()),
        );
        let error = capture_allowed(&scene).unwrap_err();
        assert_eq!(error.code, "simulation_running");
        assert!(error.message.contains("sim_pause"));
        assert_eq!(
            (
                scene.physics_clock(),
                format!("{:?}", scene.poses().unwrap())
            ),
            before
        );
        assert!(!scene.is_paused());
        scene.set_paused(true, now);
        capture_allowed(&scene).unwrap();
        assert_eq!(scene.physics_clock(), before.0);
    }
}
