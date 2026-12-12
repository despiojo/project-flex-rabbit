use std::{
    cell::{Cell, RefCell},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};

use flex_physics::{
    AxisLocks, BoxId, BoxProperties, BoxSpec, ControlInput, PhysicsError, Scenario, Simulation,
};
use flex_plugin_api::{Plugin, PluginHost};
use flex_tools::{
    BodyLocks, Command, DebugDraw, EngineSnapshot, Metrics, Parameters, SelectedBody,
};
use glam::{Quat, Vec3};

use crate::{
    blob::BlobVisual,
    pacing::PhysicsSample,
    render::{BoxPose, DebugLine},
};

const MAX_BOXES: usize = 64;

/// Bridges the monotonic wall clock and physics without letting rendering mutate physics.
pub struct PhysicalScene {
    simulation: Simulation,
    plugins: Option<PluginHost>,
    player_input: ControlInput,
    last_tick: Option<Instant>,
    alpha: f32,
    parameters: Parameters,
    recorded: flex_tools::Scenario,
    recordings_dir: PathBuf,
    debug: DebugDraw,
    ids: Vec<(u64, BoxId)>,
    next_id: u64,
    notice: Option<String>,
    profiling: bool,
    measuring: bool,
    measurement_samples: Vec<PhysicsSample>,
    physics_step_seconds: Option<f64>,
    frame_seconds: Option<f64>,
    rendering_seconds: Option<f64>,
    active_scene_example: Option<String>,
    active_scene_document: Option<flex_scene::Scene>,
    gameplay_state: Option<flex_scene::GameplayState>,
    gameplay_outcome: Option<flex_scene::Outcome>,
    blob_visual: Option<BlobVisual>,
    scene_error_report: Option<String>,
    declarative_floor: bool,
    theme_override: Option<flex_scene::VisualTheme>,
    last_facing_x: Cell<f32>,
    /// Opt-in `--trace` replay drawn on top of the world; never touches physics.
    trace: Option<crate::trace::Trace>,
}

impl PhysicalScene {
    pub fn new() -> Result<Self, String> {
        let simulation = Simulation::new(Scenario::default())
            .map_err(|error| format!("No se pudo inicializar la física: {error:?}"))?;
        let parameters = Parameters {
            solver_iterations: simulation.solver_iterations() as u32,
            body_locks: to_tools_locks(AxisLocks::default()),
            ..Parameters::default()
        };
        let recorded = flex_tools::Scenario {
            name: "Caja y suelo".into(),
            seed: 0,
            parameters: parameters.clone(),
        };
        let ids = simulation
            .box_ids()
            .enumerate()
            .map(|(i, id)| (i as u64 + 1, id))
            .collect();
        Ok(Self {
            simulation,
            plugins: None,
            player_input: ControlInput::default(),
            last_tick: None,
            alpha: 0.0,
            parameters,
            recorded,
            recordings_dir: PathBuf::from("recordings"),
            debug: DebugDraw::default(),
            ids,
            next_id: 2,
            notice: None,
            profiling: false,
            measuring: false,
            measurement_samples: Vec::new(),
            physics_step_seconds: None,
            frame_seconds: None,
            rendering_seconds: None,
            active_scene_example: None,
            active_scene_document: None,
            gameplay_state: None,
            gameplay_outcome: None,
            blob_visual: None,
            scene_error_report: None,
            declarative_floor: false,
            theme_override: None,
            last_facing_x: Cell::new(1.0),
            trace: None,
        })
    }

    pub fn set_trace(&mut self, trace: crate::trace::Trace) {
        self.trace = Some(trace);
    }

    fn trace_steps(&self) -> u64 {
        self.simulation.diagnostics().steps
    }

    /// Starts trusted, statically linked plugins against the current world.
    pub fn enable_plugins(&mut self, plugins: Vec<Box<dyn Plugin>>) -> Result<(), String> {
        if self.plugins.is_some() {
            return Err("Los plugins ya están activos".into());
        }
        let mut host = PluginHost::new();
        for plugin in plugins {
            host.register(plugin)
                .map_err(|error| format!("No se pudo registrar el plugin: {error:?}"))?;
        }
        let faults = host
            .start(&self.simulation)
            .map_err(|error| format!("No se pudieron iniciar los plugins: {error:?}"))?;
        if !faults.is_empty() {
            return Err(format!("Fallos al iniciar plugins: {faults:?}"));
        }
        self.plugins = Some(host);
        Ok(())
    }

    fn plugin_pre_step(
        sim: &mut Simulation,
        host: &mut PluginHost,
        ids: &mut Vec<(u64, BoxId)>,
        next_id: &mut u64,
        parameters: &mut Parameters,
        events: &mut flex_agent::PluginEvents,
    ) -> Result<(), flex_agent::ToolError> {
        if ids.len() != sim.box_ids().count() {
            return Err(flex_agent::ToolError::new(
                "invalid_state",
                "inspector body IDs are out of sync",
            ));
        }
        let remaining_ids = (u64::MAX - *next_id).min(MAX_BOXES as u64) as usize;
        let limit = MAX_BOXES.min(ids.len() + remaining_ids);
        let result = events.pre_step(host, sim, limit);
        for body in sim.box_ids().skip(ids.len()) {
            ids.push((*next_id, body));
            *next_id += 1;
        }
        parameters.gravity = sim.gravity();
        result
    }

    fn report_plugin_events(&mut self, events: &flex_agent::PluginEvents) {
        if events.is_empty() {
            return;
        }
        for event in events.events() {
            eprintln!("Plugin: {event}");
        }
        if events.omitted() > 0 {
            eprintln!("Eventos de plugins omitidos: {}", events.omitted());
        }
        self.set_notice(format!(
            "Plugins: {} fallos o comandos rechazados; detalles en stderr",
            events.events().len() as u64 + events.omitted()
        ));
    }

    pub fn is_paused(&self) -> bool {
        self.simulation.is_paused()
    }

    pub fn has_controller(&self) -> bool {
        self.simulation.controller_state().is_some()
    }

    pub fn set_player_input(&mut self, input: ControlInput) {
        self.player_input = input;
    }

    fn sync_player_input(&mut self) -> Result<(), String> {
        if self.has_controller() {
            self.simulation
                .set_control_input(self.player_input)
                .map_err(|error| format!("Fallo al aplicar la entrada del jugador: {error:?}"))?;
        }
        Ok(())
    }

    pub fn uses_declarative_scene(&self) -> bool {
        self.declarative_floor
    }

    pub fn lighting(&self) -> Option<&flex_scene::Lighting> {
        self.active_scene_document.as_ref()?.lighting()
    }

    pub fn set_theme_override(&mut self, theme: Option<flex_scene::VisualTheme>) {
        self.theme_override = theme;
    }

    pub fn theme(&self) -> flex_scene::VisualTheme {
        self.theme_override.unwrap_or_else(|| {
            self.active_scene_document
                .as_ref()
                .map_or(flex_scene::VisualTheme::Classic, flex_scene::Scene::theme)
        })
    }

    pub fn visual_time_seconds(&self) -> f32 {
        let steps = self.simulation.diagnostics().steps as f32;
        (steps + self.alpha.clamp(0.0, 1.0)) * self.simulation.timestep_seconds() as f32
    }

    pub fn visual_bounds_x(&self) -> [f32; 2] {
        if let Some(camera) = self.camera_config() {
            camera.bounds_x
        } else {
            let floor = self.simulation.floor_state();
            let hx = floor.properties.half_extents[0];
            [floor.pose.translation[0] - hx, floor.pose.translation[0] + hx]
        }
    }

    pub fn point_lights(&self) -> Vec<crate::diorama::PointLight> {
        if self.theme() != flex_scene::VisualTheme::Diorama {
            return Vec::new();
        }
        let Some(gameplay) = self
            .active_scene_document
            .as_ref()
            .and_then(flex_scene::Scene::gameplay)
        else {
            return Vec::new();
        };
        let mut lights = Vec::with_capacity(4);
        for (index, pickup) in gameplay.pickups.iter().enumerate() {
            if self
                .gameplay_state
                .as_ref()
                .and_then(|state| state.collected().get(index))
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            if lights.len() >= 3 {
                break;
            }
            let color = match pickup.ability {
                flex_scene::AbilityName::Squeeze | flex_scene::AbilityName::Melt => [0.22, 0.85, 1.0],
                flex_scene::AbilityName::Stick => [0.85, 0.48, 1.0],
                flex_scene::AbilityName::Heavy => [1.0, 0.78, 0.28],
            };
            lights.push(crate::diorama::PointLight {
                position: [pickup.center[0], pickup.center[1], pickup.center[2] + 0.35],
                radius: 4.5,
                color,
                intensity: 1.9,
            });
        }
        let goal = gameplay.goal;
        lights.push(crate::diorama::PointLight {
            position: [goal.center[0], goal.center[1], goal.center[2] + 0.45],
            radius: 6.5,
            color: [0.18, 0.96, 0.52],
            intensity: 2.4,
        });
        lights
    }

    pub fn camera_config(&self) -> Option<flex_scene::CameraConfig> {
        self.active_scene_document.as_ref()?.camera()
    }

    pub fn player_position_x(&self) -> Result<Option<f32>, String> {
        let Some(controller) = self.simulation.controller_state() else {
            return Ok(None);
        };
        let state = self
            .simulation
            .box_state(controller.spec.body)
            .map_err(|error| format!("No se pudo leer la pose del jugador: {error:?}"))?;
        let pose = state
            .previous_pose
            .interpolate(state.pose, self.alpha)
            .ok_or("Pose interpolada del jugador inválida")?;
        Ok(Some(pose.translation[0]))
    }

    pub fn gameplay_outcome(&self) -> Option<flex_scene::Outcome> {
        self.active_scene_document.as_ref()?.gameplay()?;
        self.gameplay_outcome
    }

    pub fn abilities(&self) -> Option<flex_physics::Abilities> {
        self.simulation.abilities()
    }

    /// The player has a Rapier soft skin (appearance `jelly`).
    #[cfg(test)]
    pub fn has_soft_body(&self) -> bool {
        self.simulation
            .controller_state()
            .is_some_and(|state| state.spec.soft_body.is_some())
    }

    fn step_blob_visual(
        visual: &mut Option<BlobVisual>,
        simulation: &Simulation,
    ) -> Result<(), String> {
        let Some(visual) = visual else {
            return Ok(());
        };
        let controller = simulation
            .controller_state()
            .ok_or("El blob requiere un jugador controlado")?;
        let state = simulation
            .box_state(controller.spec.body)
            .map_err(|error| format!("No se pudo leer el estado del blob: {error:?}"))?;
        visual.step(state, controller, simulation.timestep_seconds() as f32);
        Ok(())
    }

    fn update_gameplay(&mut self) -> Result<(), String> {
        Self::step_blob_visual(&mut self.blob_visual, &self.simulation)?;
        if self.gameplay_outcome != Some(flex_scene::Outcome::Playing) {
            return Ok(());
        }
        let Some(gameplay) = self
            .active_scene_document
            .as_ref()
            .and_then(flex_scene::Scene::gameplay)
        else {
            return Ok(());
        };
        let Some(state) = self.gameplay_state.as_mut() else {
            return Ok(());
        };
        let granted = state.observe(gameplay, &self.simulation);
        if !granted.is_empty() {
            let mut abilities = self
                .simulation
                .abilities()
                .ok_or_else(|| "No hay controlador para aplicar habilidades".to_owned())?;
            for ability in granted {
                ability.grant(&mut abilities);
            }
            self.simulation
                .set_abilities(abilities)
                .map_err(|error| format!("Fallo al aplicar habilidades: {error:?}"))?;
        }
        self.gameplay_outcome = Some(state.outcome());
        Ok(())
    }

    pub fn resume_clock(&mut self, now: Instant) {
        self.last_tick = (!self.is_paused()).then_some(now);
    }

    pub fn suspend_clock(&mut self) {
        self.last_tick = None;
    }

    pub fn advance(&mut self, now: Instant) -> Result<u32, String> {
        self.sync_player_input()?;
        let elapsed = if self.is_paused() {
            0.0
        } else {
            self.last_tick
                .map(|last| now.saturating_duration_since(last).as_secs_f64())
                .unwrap_or(0.0)
        };
        let started = (self.profiling || self.measuring).then(Instant::now);
        let gameplay = self
            .active_scene_document
            .as_ref()
            .and_then(flex_scene::Scene::gameplay);
        let pending_abilities = Cell::new(self.simulation.abilities().unwrap_or_default());
        let observed_outcome = Cell::new(self.gameplay_outcome);
        let gameplay_state = &mut self.gameplay_state;
        let blob_visual = &mut self.blob_visual;
        let blob_error = RefCell::new(None);
        let mut observe = |simulation: &Simulation| {
            if let (Some(gameplay), Some(state)) = (gameplay, gameplay_state.as_mut()) {
                for ability in state.observe(gameplay, simulation) {
                    let mut abilities = pending_abilities.get();
                    ability.grant(&mut abilities);
                    pending_abilities.set(abilities);
                }
                observed_outcome.set(Some(state.outcome()));
            }
            if let Err(error) = Self::step_blob_visual(blob_visual, simulation) {
                *blob_error.borrow_mut() = Some(error);
            }
        };
        let mut events = flex_agent::PluginEvents::default();
        let plugins = &mut self.plugins;
        let ids = &mut self.ids;
        let next_id = &mut self.next_id;
        let parameters = &mut self.parameters;
        let result = self.simulation.advance_frame_with_hooks(
            elapsed,
            |simulation| {
                if gameplay.is_some() && simulation.abilities() != Some(pending_abilities.get()) {
                    simulation
                        .set_abilities(pending_abilities.get())
                        .map_err(|error| {
                            flex_agent::ToolError::new(
                                "invalid_state",
                                format!("failed to apply gameplay abilities: {error:?}"),
                            )
                        })?;
                }
                if let Some(host) = plugins.as_mut() {
                    Self::plugin_pre_step(simulation, host, ids, next_id, parameters, &mut events)
                } else {
                    Ok(())
                }
            },
            &mut observe,
        );
        drop(observe);
        if let Some(error) = blob_error.into_inner() {
            return Err(error);
        }
        if gameplay.is_some() && self.simulation.abilities() != Some(pending_abilities.get()) {
            self.simulation
                .set_abilities(pending_abilities.get())
                .map_err(|error| format!("Fallo al aplicar habilidades: {error:?}"))?;
        }
        if let Some(outcome) = observed_outcome.get() {
            self.gameplay_outcome = Some(outcome);
        }
        self.report_plugin_events(&events);
        let result = result.map_err(|error| {
            format!(
                "Fallo al avanzar la física: {}: {}",
                error.code, error.message
            )
        })?;
        let elapsed_cpu = started.map(|started| started.elapsed().as_secs_f64());
        self.physics_step_seconds = elapsed_cpu
            .filter(|_| result.steps > 0)
            .map(|seconds| seconds / result.steps as f64)
            .filter(|_| self.profiling);
        if self.measuring {
            self.measurement_samples.push(PhysicsSample {
                completed_at: Instant::now(),
                steps: result.steps,
                cpu_seconds: elapsed_cpu.unwrap_or_default(),
                discarded_seconds: result.discarded_seconds,
                manual: false,
            });
        }
        self.alpha = result.alpha;
        if !self.is_paused() {
            self.last_tick = Some(now);
        }
        Ok(result.steps)
    }

    pub fn set_paused(&mut self, paused: bool, now: Instant) {
        self.simulation.set_paused(paused);
        self.resume_clock(now);
    }

    pub fn reset(&mut self, now: Instant) -> Result<(), String> {
        self.reset_with_abilities(now, None)
    }

    pub fn reset_with_abilities(
        &mut self,
        now: Instant,
        abilities: Option<flex_physics::Abilities>,
    ) -> Result<(), String> {
        if let Some(document) = self.active_scene_document.clone() {
            self.load_document_with_abilities(
                document,
                self.recorded.name.clone(),
                self.active_scene_example.clone(),
                now,
                abilities,
            )
            .map_err(|error| error.to_string())
        } else {
            self.reset_to(self.recorded.clone(), now)
        }
    }

    fn load_example(&mut self, id: &str, now: Instant) -> Result<(), String> {
        let example = flex_scene::EXAMPLES
            .iter()
            .find(|example| example.id == id)
            .ok_or_else(|| format!("Ejemplo de escena desconocido: {id}"))?;
        let scene = flex_scene::parse(example.source.as_bytes()).map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        })?;
        self.load_document(scene, example.label.into(), Some(id.into()), now)
            .map_err(|error| error.to_string())
    }

    /// Explicit replacement shared by the gallery and the file command boundary.
    /// All fallible work completes before the authoritative world is replaced.
    pub fn load_document(
        &mut self,
        scene: flex_scene::Scene,
        label: String,
        example: Option<String>,
        now: Instant,
    ) -> Result<(), flex_scene::SceneError> {
        self.load_document_with_abilities(scene, label, example, now, None)
    }

    pub fn load_document_with_abilities(
        &mut self,
        scene: flex_scene::Scene,
        label: String,
        example: Option<String>,
        now: Instant,
        abilities: Option<flex_physics::Abilities>,
    ) -> Result<(), flex_scene::SceneError> {
        if scene.scenario().boxes.len() > MAX_BOXES {
            return Err(flex_scene::SceneError {
                code: flex_scene::ErrorCode::LimitExceeded,
                path: "/bodies".into(),
                message: "La aplicación admite como máximo 64 cajas".into(),
            });
        }
        let mut simulation = scene.build()?;
        if let Some(abilities) = abilities {
            simulation
                .set_abilities(abilities)
                .map_err(|error| flex_scene::SceneError {
                    code: flex_scene::ErrorCode::PhysicsRejected,
                    path: "/player/start_abilities".into(),
                    message: format!("flex-physics rejected campaign abilities: {error:?}"),
                })?;
        }
        let gameplay_state = scene
            .gameplay()
            .map(|gameplay| flex_scene::GameplayState::new(gameplay, &simulation));
        let blob_visual = simulation
            .controller_state()
            .and_then(|_| match scene.appearance() {
                flex_scene::Appearance::Box => None,
                flex_scene::Appearance::Blob => Some(BlobVisual::new()),
                flex_scene::Appearance::Sponge => Some(BlobVisual::sponge()),
                // Rapier owns the skin; poses() meshes its particles directly.
                flex_scene::Appearance::Jelly => None,
            });
        let parameters = Parameters {
            gravity: simulation.gravity(),
            timestep_seconds: simulation.timestep_seconds() as f32,
            solver_iterations: simulation.solver_iterations() as u32,
            friction: scene.scenario().floor_friction,
            restitution: scene.scenario().floor_restitution,
            body_locks: to_tools_locks(AxisLocks::default()),
            ..Parameters::default()
        };
        let count = scene.scenario().boxes.len() as u64;
        let next_id = self
            .next_id
            .checked_add(count)
            .ok_or_else(|| flex_scene::SceneError {
                code: flex_scene::ErrorCode::LimitExceeded,
                path: "/bodies".into(),
                message: "Se agotaron los IDs de cajas".into(),
            })?;
        let ids = simulation
            .box_ids()
            .enumerate()
            .map(|(index, body)| (self.next_id + index as u64, body))
            .collect();
        simulation.set_paused(self.is_paused());
        self.simulation = simulation;
        self.player_input = ControlInput::default();
        self.ids = ids;
        self.next_id = next_id;
        self.recorded = flex_tools::Scenario {
            name: label.clone(),
            seed: scene.scenario().seed,
            parameters: parameters.clone(),
        };
        self.parameters = parameters;
        self.active_scene_example = example;
        self.gameplay_outcome = gameplay_state
            .as_ref()
            .map(flex_scene::GameplayState::outcome);
        self.active_scene_document = Some(scene);
        self.gameplay_state = gameplay_state;
        self.blob_visual = blob_visual;
        self.scene_error_report = None;
        self.declarative_floor = true;
        self.last_facing_x.set(1.0);
        self.alpha = 1.0;
        self.physics_step_seconds = None;
        self.resume_clock(now);
        self.set_notice(format!("Escena cargada: {label}"));
        Ok(())
    }

    pub fn report_scene_error(&mut self, report: String) {
        self.scene_error_report = Some(report);
    }

    pub fn load_file_result(
        &mut self,
        path: &Path,
        parsed: Result<flex_scene::Scene, crate::scene_file::ErrorReport>,
        now: Instant,
    ) -> bool {
        self.load_file_result_with_abilities(path, parsed, now, None)
    }

    pub fn load_file_result_with_abilities(
        &mut self,
        path: &Path,
        parsed: Result<flex_scene::Scene, crate::scene_file::ErrorReport>,
        now: Instant,
        abilities: Option<flex_physics::Abilities>,
    ) -> bool {
        let result = parsed.and_then(|document| {
            let label = document
                .name()
                .map(str::to_owned)
                .unwrap_or_else(|| path.display().to_string());
            self.load_document_with_abilities(document, label, None, now, abilities)
                .map_err(|error| crate::scene_file::ErrorReport::scene(path, vec![error]))
        });
        match result {
            Ok(()) => true,
            Err(report) => {
                let report = report.json();
                eprintln!("{report}");
                self.report_scene_error(report);
                false
            }
        }
    }

    pub fn single_step(&mut self) -> Result<(), String> {
        if !self.is_paused() {
            return Err("El paso único requiere pausa".into());
        }
        self.sync_player_input()?;
        let started = self.measuring.then(Instant::now);
        if let Some(host) = &mut self.plugins {
            let mut events = flex_agent::PluginEvents::default();
            let result = Self::plugin_pre_step(
                &mut self.simulation,
                host,
                &mut self.ids,
                &mut self.next_id,
                &mut self.parameters,
                &mut events,
            );
            self.report_plugin_events(&events);
            result.map_err(|error| {
                format!(
                    "Fallo al ejecutar plugins: {}: {}",
                    error.code, error.message
                )
            })?;
        }
        self.simulation
            .single_step()
            .map_err(|error| format!("Fallo al ejecutar un paso físico: {error:?}"))?;
        self.update_gameplay()?;
        if let Some(started) = started {
            self.measurement_samples.push(PhysicsSample {
                completed_at: Instant::now(),
                steps: 1,
                cpu_seconds: started.elapsed().as_secs_f64(),
                discarded_seconds: 0.0,
                manual: true,
            });
        }
        Ok(())
    }

    /// Spawn above the highest existing box so repeated commands do not start intersecting.
    pub fn add_box(&mut self) -> Result<bool, String> {
        let ids: Vec<_> = self.simulation.box_ids().collect();
        if ids.len() >= MAX_BOXES {
            return Ok(false);
        }
        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or("Se agotaron los IDs de cajas")?;
        let mut top = 0.0_f32;
        for id in &ids {
            let state = self
                .simulation
                .box_state(*id)
                .map_err(|error| format!("No se pudo leer una caja física: {error:?}"))?;
            if !state.enabled || !state.pose.translation.iter().all(|x| x.is_finite()) {
                return Err("Estado físico inválido al añadir caja".into());
            }
            // The sum of half extents bounds the vertical extent at any orientation.
            top = top.max(state.pose.translation[1] + state.half_extents.iter().sum::<f32>());
        }
        let spec = BoxSpec {
            center: [((ids.len() % 5) as f32 - 2.0) * 1.2, top + 1.5, 0.0],
            friction: self.parameters.friction,
            restitution: self.parameters.restitution,
            linear_damping: self.parameters.linear_damping,
            angular_damping: self.parameters.angular_damping,
            ccd: self.parameters.ccd,
            ..BoxSpec::default()
        };
        let id = self
            .simulation
            .add_box(spec)
            .map_err(|error| format!("No se pudo añadir la caja física: {error:?}"))?;
        self.simulation
            .set_box_locks(id, to_physics_locks(self.parameters.body_locks))
            .map_err(|error| format!("No se pudieron aplicar locks a la nueva caja: {error:?}"))?;
        self.ids.push((self.next_id, id));
        self.next_id = next_id;
        Ok(true)
    }

    pub fn set_notice(&mut self, message: impl Into<String>) {
        let message = message.into();
        eprintln!("{message}");
        self.notice = Some(message);
    }

    pub fn has_fault(&self) -> bool {
        self.simulation.diagnostics().fault.is_some()
    }

    /// Completed fixed steps and simulated seconds, read without advancing.
    pub fn physics_clock(&self) -> (u64, f64) {
        let d = self.simulation.diagnostics();
        (d.steps, d.simulated_seconds)
    }

    pub fn timestep_seconds(&self) -> f64 {
        self.simulation.timestep_seconds()
    }

    pub fn set_timings(&mut self, frame: Option<f64>, rendering: Option<f64>) {
        self.frame_seconds = frame;
        self.rendering_seconds = rendering;
    }

    pub fn set_profiling(&mut self, enabled: bool) {
        self.profiling = enabled;
        if !enabled {
            self.physics_step_seconds = None;
            self.frame_seconds = None;
            self.rendering_seconds = None;
        }
    }

    pub fn set_measurement(&mut self, enabled: bool) {
        self.measuring = enabled;
        if !enabled {
            self.measurement_samples.clear();
        }
    }

    pub fn take_measurement_samples(&mut self) -> Vec<PhysicsSample> {
        std::mem::take(&mut self.measurement_samples)
    }

    pub fn snapshot(&self) -> Result<EngineSnapshot, String> {
        let d = self.simulation.diagnostics();
        let selected_body = self
            .ids
            .first()
            .map(|(id, body)| {
                self.simulation
                    .box_locks(*body)
                    .map(|locks| SelectedBody {
                        id: *id,
                        locks: to_tools_locks(locks),
                    })
                    .map_err(|e| format!("No se pudieron leer locks: {e:?}"))
            })
            .transpose()?;
        let mut warnings = vec![
            "La semilla es una etiqueta; no se genera aleatoriedad.".to_owned(),
            "La grabación en memoria no se guarda automáticamente; se selecciona siempre la primera caja.".to_owned(),
            "Los materiales se aplican al suelo y a todas las cajas; locks por defecto solo a cajas nuevas.".to_owned(),
            "Tiempos de CPU; el paso es un promedio por frame, no tiempo GPU.".to_owned(),
        ];
        if self
            .simulation
            .debug_joints()
            .map_err(|error| format!("Articulación de depuración inválida: {error:?}"))?
            .is_empty()
        {
            warnings.push("Sin joints en este escenario.".to_owned());
        }
        if let Some(message) = &self.notice {
            warnings.push(message.clone());
        }
        if let Some(report) = &self.scene_error_report {
            warnings.push(report.clone());
        }
        Ok(EngineSnapshot {
            paused: self.is_paused(),
            parameters: self.parameters.clone(),
            scenario: self.recorded.clone(),
            selected_body,
            debug_draw: self.debug,
            metrics: Metrics {
                frame_seconds: self.frame_seconds,
                physics_step_seconds: self.physics_step_seconds,
                rendering_seconds: self.rendering_seconds,
                bodies: d.bodies,
                colliders: d.colliders,
                contacts: d.active_contacts,
                islands: d.islands,
                warnings,
            },
            scene_examples: flex_scene::EXAMPLES
                .iter()
                .map(|example| flex_tools::SceneExample {
                    id: example.id.into(),
                    label: example.label.into(),
                    description: example.description.into(),
                })
                .collect(),
            active_scene_example: self.active_scene_example.clone(),
        })
    }

    /// Called on the event-loop thread, never during a physics step or render.
    pub fn apply_agent(
        &mut self,
        name: &str,
        arguments: serde_json::Value,
        now: Instant,
    ) -> Result<serde_json::Value, flex_agent::ToolError> {
        if name == "sim_load_scene" {
            let (scene, example) = flex_agent::resolve_live_scene(arguments)?;
            if self
                .next_id
                .checked_add(scene.scenario().boxes.len() as u64)
                .is_none()
            {
                return Err(flex_agent::ToolError::new(
                    "limit_exceeded",
                    "inspector body IDs exhausted",
                ));
            }
            let label = example
                .as_deref()
                .and_then(|id| flex_scene::EXAMPLES.iter().find(|item| item.id == id))
                .map(|item| item.label.to_owned())
                .or_else(|| scene.name().map(str::to_owned))
                .unwrap_or_else(|| "Escena MCP".into());
            self.load_document(scene, label, example, now)
                .map_err(|error| flex_agent::scene_errors(vec![error]))?;
            let scene = self
                .active_scene_document
                .as_ref()
                .expect("a successfully loaded document is retained");
            return Ok(flex_agent::loaded_scene_state(&mut self.simulation, scene));
        }
        let replacing = matches!(name, "sim_create" | "sim_reset");
        let was_paused = self.is_paused();
        // Reserve stable inspector IDs before a command can mutate the world.
        if matches!(name, "sim_create" | "sim_reset" | "sim_add_box")
            && self
                .next_id
                .checked_add(flex_agent::MAX_LIVE_BOXES as u64)
                .is_none()
        {
            return Err(flex_agent::ToolError::new(
                "limit_exceeded",
                "inspector body IDs exhausted",
            ));
        }
        if name == "sim_step" {
            self.sync_player_input()
                .map_err(|error| flex_agent::ToolError::new("invalid_state", error))?;
        }
        let started = (self.measuring && name == "sim_step").then(Instant::now);
        let steps_before = self.simulation.diagnostics().steps;
        let mut events = flex_agent::PluginEvents::default();
        let plugin_step = name == "sim_step" && self.plugins.is_some();
        let mut result = if name == "sim_step" {
            let gameplay = self
                .active_scene_document
                .as_ref()
                .and_then(flex_scene::Scene::gameplay);
            let pending_abilities = Cell::new(self.simulation.abilities().unwrap_or_default());
            let observed_outcome = Cell::new(self.gameplay_outcome);
            let gameplay_state = &mut self.gameplay_state;
            let blob_visual = &mut self.blob_visual;
            let blob_error = RefCell::new(None);
            let plugins = &mut self.plugins;
            let ids = &mut self.ids;
            let next_id = &mut self.next_id;
            let parameters = &mut self.parameters;
            let mut before_step = |simulation: &mut Simulation| {
                if gameplay.is_some() && simulation.abilities() != Some(pending_abilities.get()) {
                    simulation
                        .set_abilities(pending_abilities.get())
                        .map_err(|error| {
                            flex_agent::ToolError::new(
                                "invalid_state",
                                format!("failed to apply gameplay abilities: {error:?}"),
                            )
                        })?;
                }
                if let Some(host) = plugins.as_mut() {
                    Self::plugin_pre_step(simulation, host, ids, next_id, parameters, &mut events)
                } else {
                    Ok(())
                }
            };
            let mut observe = |simulation: &Simulation| {
                if let (Some(gameplay), Some(state)) = (gameplay, gameplay_state.as_mut()) {
                    for ability in state.observe(gameplay, simulation) {
                        let mut abilities = pending_abilities.get();
                        ability.grant(&mut abilities);
                        pending_abilities.set(abilities);
                    }
                    observed_outcome.set(Some(state.outcome()));
                }
                if let Err(error) = Self::step_blob_visual(blob_visual, simulation) {
                    *blob_error.borrow_mut() = Some(error);
                }
            };
            let mut result = flex_agent::call_live_step_with_observer(
                &mut self.simulation,
                arguments,
                &mut before_step,
                &mut observe,
            );
            drop(observe);
            if let Some(error) = blob_error.into_inner()
                && result.is_ok()
            {
                result = Err(flex_agent::ToolError::new("invalid_state", error));
            }
            if gameplay.is_some()
                && self.simulation.abilities() != Some(pending_abilities.get())
                && let Err(error) = self.simulation.set_abilities(pending_abilities.get())
                && result.is_ok()
            {
                result = Err(flex_agent::ToolError::new(
                    "invalid_state",
                    format!("failed to apply gameplay abilities: {error:?}"),
                ));
            }
            self.gameplay_outcome = observed_outcome.get();
            result
        } else {
            flex_agent::call_live_tool(&mut self.simulation, name, arguments)
        };
        if plugin_step {
            events.attach(&mut result);
            self.report_plugin_events(&events);
        }
        if let Some(started) = started {
            self.measurement_samples.push(PhysicsSample {
                completed_at: Instant::now(),
                steps: (self.simulation.diagnostics().steps - steps_before) as u32,
                cpu_seconds: started.elapsed().as_secs_f64(),
                discarded_seconds: 0.0,
                manual: true,
            });
        }
        if result.is_ok() {
            if name == "sim_control" {
                if let Some(controller) = self.simulation.controller_state() {
                    self.player_input = controller.input;
                }
            } else if replacing {
                self.player_input = ControlInput::default();
            }
            if replacing {
                self.ids.clear();
            }
            if replacing || name == "sim_add_box" {
                for body in self.simulation.box_ids().skip(self.ids.len()) {
                    self.ids.push((self.next_id, body));
                    self.next_id += 1;
                }
            }
            if replacing || name == "sim_configure" {
                self.parameters.gravity = self.simulation.gravity();
                self.parameters.timestep_seconds = self.simulation.timestep_seconds() as f32;
                self.parameters.solver_iterations = self.simulation.solver_iterations() as u32;
            }
            if replacing {
                if name == "sim_create" {
                    self.active_scene_example = None;
                    self.active_scene_document = None;
                    self.gameplay_state = None;
                    self.gameplay_outcome = None;
                    self.declarative_floor = false;
                } else {
                    self.gameplay_state = self.active_scene_document.as_ref().and_then(|scene| {
                        scene.gameplay().map(|gameplay| {
                            flex_scene::GameplayState::new(gameplay, &self.simulation)
                        })
                    });
                    self.gameplay_outcome = self
                        .gameplay_state
                        .as_ref()
                        .map(flex_scene::GameplayState::outcome);
                }
                let scenario = self.simulation.scenario();
                self.parameters.friction = scenario.floor_friction;
                self.parameters.restitution = scenario.floor_restitution;
                if let Some(spec) = scenario.boxes.first() {
                    self.parameters.linear_damping = spec.linear_damping;
                    self.parameters.angular_damping = spec.angular_damping;
                    self.parameters.ccd = spec.ccd;
                }
                self.parameters.body_locks = to_tools_locks(AxisLocks::default());
                self.recorded.seed = scenario.seed;
                self.recorded.parameters = self.parameters.clone();
            }
        }
        if !matches!(name, "sim_state" | "sim_contacts") && (result.is_ok() || self.has_fault()) {
            self.alpha = 1.0;
            if self.has_fault() {
                self.simulation.set_paused(true);
            }
            if replacing || self.is_paused() != was_paused {
                self.resume_clock(now);
            }
        }
        result
    }

    /// Apply inspector requests only after painting, in the order received.
    pub fn apply(&mut self, command: Command, now: Instant) -> Result<(), String> {
        match command {
            Command::LoadSceneExample(id) => self.load_example(&id, now)?,
            Command::SetPaused(paused) => self.set_paused(paused, now),
            Command::Step => {
                if !self.is_paused() {
                    return Err("El paso único requiere pausa".into());
                }
                self.single_step()?;
            }
            Command::AddBody => {
                if !self.add_box()? {
                    return Err("Límite de 64 cajas alcanzado".into());
                }
            }
            Command::SetParameters(parameters) => {
                validate_parameters(&parameters)?;
                configure(&mut self.simulation, &parameters)?;
                self.parameters = parameters;
            }
            Command::SetBodyLocks { body, locks } => {
                let id = self
                    .ids
                    .iter()
                    .find(|(stable, _)| *stable == body)
                    .map(|(_, id)| *id)
                    .ok_or("ID de caja obsoleto")?;
                self.simulation
                    .set_box_locks(id, to_physics_locks(locks))
                    .map_err(|e| format!("No se pudieron aplicar locks: {e:?}"))?;
            }
            Command::SetDebugDraw(flags) => self.debug = flags,
            Command::RecordScenario(scenario) => {
                validate_scenario(&scenario)?;
                self.recorded = scenario;
                self.active_scene_example = None;
                self.active_scene_document = None;
            }
            Command::SaveScenario(scenario) => {
                save_scenario(&self.recordings_dir, &scenario)?;
                self.set_notice(format!("Escenario guardado: {}", scenario.name));
                self.recorded = scenario;
                self.active_scene_example = None;
                self.active_scene_document = None;
            }
            Command::LoadScenario(name) => {
                let scenario = load_scenario(&self.recordings_dir, &name)?;
                self.reset_to(scenario, now)?;
                self.set_notice(format!("Escenario cargado: {name}"));
            }
            Command::Reset(scenario) => self.reset_to(scenario, now)?,
        }
        Ok(())
    }

    fn reset_to(&mut self, scenario: flex_tools::Scenario, now: Instant) -> Result<(), String> {
        validate_scenario(&scenario)?;
        let parameters = &scenario.parameters;
        let mut simulation = Simulation::new(Scenario {
            seed: scenario.seed,
            gravity: parameters.gravity,
            floor_friction: parameters.friction,
            floor_restitution: parameters.restitution,
            solver_iterations: parameters.solver_iterations as usize,
            boxes: vec![BoxSpec {
                friction: parameters.friction,
                restitution: parameters.restitution,
                linear_damping: parameters.linear_damping,
                angular_damping: parameters.angular_damping,
                ccd: parameters.ccd,
                ..BoxSpec::default()
            }],
            ..Scenario::default()
        })
        .map_err(|e| format!("No se pudo reconstruir el escenario: {e:?}"))?;
        configure(&mut simulation, parameters)?;
        for id in simulation.box_ids().collect::<Vec<_>>() {
            simulation
                .set_box_locks(id, to_physics_locks(parameters.body_locks))
                .map_err(|e| format!("No se pudieron restaurar locks: {e:?}"))?;
        }
        simulation.set_paused(self.is_paused());
        let mut ids = Vec::new();
        for id in simulation.box_ids() {
            let stable = self.next_id;
            self.next_id = self
                .next_id
                .checked_add(1)
                .ok_or("Se agotaron los IDs de cajas")?;
            ids.push((stable, id));
        }
        self.simulation = simulation;
        self.player_input = ControlInput::default();
        self.ids = ids;
        self.parameters = scenario.parameters.clone();
        self.recorded = scenario;
        self.active_scene_example = None;
        self.active_scene_document = None;
        self.blob_visual = None;
        self.declarative_floor = false;
        self.alpha = 0.0;
        self.resume_clock(now);
        Ok(())
    }

    pub fn debug_lines(&self) -> Result<Vec<DebugLine>, String> {
        let mut lines = Vec::new();
        if let Some(trace) = &self.trace {
            lines.extend_from_slice(trace.lines(self.trace_steps()));
        }
        if self.theme() != flex_scene::VisualTheme::Diorama
            && let Some(gameplay) = self
                .active_scene_document
                .as_ref()
                .and_then(flex_scene::Scene::gameplay)
        {
            let [x, y, z] = gameplay.goal.center;
            let [hx, hy, hz] = gameplay.goal.half_extents;
            let z = z + hz + 0.01;
            let corners = [
                Vec3::new(x - hx, y - hy, z),
                Vec3::new(x + hx, y - hy, z),
                Vec3::new(x + hx, y + hy, z),
                Vec3::new(x - hx, y + hy, z),
            ];
            for i in 0..4 {
                line(
                    &mut lines,
                    corners[i],
                    corners[(i + 1) % 4],
                    [0.2, 1.0, 0.3, 1.0],
                );
            }
            for (index, pickup) in gameplay.pickups.iter().enumerate() {
                if self
                    .gameplay_state
                    .as_ref()
                    .and_then(|state| state.collected().get(index))
                    .copied()
                    .unwrap_or(false)
                {
                    continue;
                }
                let [x, y, z] = pickup.center;
                let [hx, hy, hz] = pickup.half_extents;
                let corners = [
                    Vec3::new(x - hx, y - hy, z + hz + 0.02),
                    Vec3::new(x + hx, y - hy, z + hz + 0.02),
                    Vec3::new(x + hx, y + hy, z + hz + 0.02),
                    Vec3::new(x - hx, y + hy, z + hz + 0.02),
                ];
                let color = match pickup.ability {
                    flex_scene::AbilityName::Squeeze => [0.2, 0.8, 1.0, 1.0],
                    flex_scene::AbilityName::Stick => [0.9, 0.45, 1.0, 1.0],
                    flex_scene::AbilityName::Heavy => [1.0, 0.75, 0.2, 1.0],
                    flex_scene::AbilityName::Melt => [0.25, 0.75, 1.0, 1.0],
                };
                for i in 0..4 {
                    line(&mut lines, corners[i], corners[(i + 1) % 4], color);
                }
            }
        }
        if !self.debug.colliders
            && !self.debug.joints
            && !self.debug.contacts
            && !self.debug.sleeping
            && !self.debug.velocities
            && !self.debug.centers_of_mass
        {
            return Ok(lines);
        }
        let floor = self.simulation.floor_state();
        if self.debug.colliders {
            cuboid_lines(
                &mut lines,
                floor.pose,
                floor.properties.half_extents,
                [0.2, 1.0, 0.4, 1.0],
            );
        }
        for (_, id) in &self.ids {
            let state = self
                .simulation
                .box_state(*id)
                .map_err(|e| format!("Estado de depuración inválido: {e:?}"))?;
            if self.debug.colliders {
                cuboid_lines(
                    &mut lines,
                    state.pose,
                    state.half_extents,
                    [0.2, 1.0, 0.4, 1.0],
                );
            }
            if self.debug.sleeping && state.sleeping {
                cuboid_lines(
                    &mut lines,
                    state.pose,
                    state.half_extents,
                    [0.3, 0.5, 1.0, 1.0],
                );
            }
            if self.debug.velocities {
                let start = Vec3::from_array(state.center_of_mass);
                line(
                    &mut lines,
                    start,
                    start + Vec3::from_array(state.linear_velocity) * 0.25,
                    [1.0, 0.8, 0.1, 1.0],
                );
            }
            if self.debug.centers_of_mass {
                let center = Vec3::from_array(state.center_of_mass);
                let rotation = Quat::from_array(state.pose.rotation);
                for (axis, color) in [
                    (Vec3::X, [1.0, 0.2, 0.2, 1.0]),
                    (Vec3::Y, [0.2, 1.0, 0.2, 1.0]),
                    (Vec3::Z, [0.2, 0.4, 1.0, 1.0]),
                ] {
                    line(&mut lines, center, center + rotation * axis * 0.3, color);
                }
            }
        }
        if self.debug.joints {
            for joint in self
                .simulation
                .debug_joints()
                .map_err(|error| format!("Articulación de depuración inválida: {error:?}"))?
            {
                joint_lines(&mut lines, joint);
            }
        }
        if self.debug.contacts {
            for contact in self.simulation.debug_contacts() {
                let p = Vec3::from_array(contact.point1);
                cross(&mut lines, p, [1.0, 0.2, 0.2, 1.0]);
                line(
                    &mut lines,
                    p,
                    Vec3::from_array(contact.point2),
                    [1.0, 0.3, 0.3, 1.0],
                );
                line(
                    &mut lines,
                    p,
                    p + Vec3::from_array(contact.normal) * 0.35,
                    [1.0, 0.2, 0.2, 1.0],
                );
            }
        }
        Ok(lines)
    }

    pub fn poses(&self) -> Result<Vec<BoxPose>, String> {
        let is_diorama = self.theme() == flex_scene::VisualTheme::Diorama;
        let player = self
            .simulation
            .controller_state()
            .map(|state| state.spec.body);
        let blob_mesh = self
            .blob_visual
            .as_ref()
            .map(|visual| visual.mesh(self.alpha));
        let soft_body = self.simulation.soft_body_state();
        let heavy = self
            .simulation
            .controller_state()
            .is_some_and(|state| state.heavy);
        let mut poses =
            self.simulation
                .box_ids()
                .enumerate()
                .map(|(index, id)| {
                    let state = self
                        .simulation
                        .box_state(id)
                        .map_err(|error| format!("No se pudo leer una caja física: {error:?}"))?;
                    if !state.enabled {
                        return Err("La física devolvió una caja deshabilitada".into());
                    }
                    if player == Some(id) && state.linear_velocity[0].abs() > 0.15 {
                        self.last_facing_x.set(state.linear_velocity[0].signum());
                    }
                    let pose = state
                        .previous_pose
                        .interpolate(state.pose, self.alpha)
                        .ok_or("Pose física o interpolación inválida")?;
                    let mesh = self.simulation.box_mesh(id).map_err(|error| {
                        format!("No se pudo leer la malla de una caja: {error:?}")
                    })?;
                    Ok(BoxPose {
                        position: pose.translation,
                        rotation: pose.rotation,
                        half_extents: state.half_extents,
                        color: (player == Some(id)).then_some(crate::render::PLAYER_COLOR),
                        mesh,
                        render_mesh: self
                            .active_scene_document
                            .as_ref()
                            .and_then(|scene| scene.body_render_mesh_at(index)),
                        blob: if player == Some(id) {
                            match &soft_body {
                                Some(soft) => Some(if is_diorama {
                                    crate::blob::soft_body_diorama_mesh(
                                        soft,
                                        pose.translation,
                                        state.half_extents,
                                        self.alpha,
                                        heavy,
                                        self.last_facing_x.get(),
                                    )
                                } else {
                                    crate::blob::soft_body_mesh(
                                        soft,
                                        pose.translation,
                                        state.half_extents,
                                        self.alpha,
                                        heavy,
                                    )
                                }),
                                None => blob_mesh.clone(),
                            }
                        } else {
                            None
                        },
                        material: self
                            .active_scene_document
                            .as_ref()
                            .and_then(|scene| scene.body_material_at(index))
                            .map(map_material_preset)
                            .unwrap_or(crate::diorama::SurfaceMaterial::Crate),
                        shape: crate::diorama::DioramaShape::BeveledBox,
                        emissive: 0.0,
                        casts_shadow: true,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
        for (index, (state, spec)) in self
            .simulation
            .platform_states()
            .into_iter()
            .zip(&self.simulation.scenario().platforms)
            .enumerate()
        {
            if spec.permeable {
                poses.extend(grate_bar_poses(state, is_diorama));
            } else {
                let material = self
                    .active_scene_document
                    .as_ref()
                    .and_then(|scene| scene.platform_material(index))
                    .map(map_material_preset)
                    .unwrap_or(if spec.restitution > 0.0 {
                        crate::diorama::SurfaceMaterial::BouncePad
                    } else {
                        crate::diorama::SurfaceMaterial::StonePlatform
                    });
                poses.push(BoxPose {
                    position: state.pose.translation,
                    rotation: state.pose.rotation,
                    half_extents: state.half_extents,
                    color: Some(if spec.restitution > 0.0 {
                        crate::render::BOUNCE_PAD_COLOR
                    } else {
                        crate::render::PLATFORM_COLOR
                    }),
                    material,
                    ..Default::default()
                });
            }
        }
        poses.extend(
            self.simulation
                .static_mesh_states()
                .into_iter()
                .enumerate()
                .map(|(index, state)| BoxPose {
                    position: state.pose.translation,
                    rotation: state.pose.rotation,
                    half_extents: state.mesh.half_extents().unwrap_or([0.0; 3]),
                    color: Some(crate::render::PLATFORM_COLOR),
                    mesh: Some(state.mesh),
                    render_mesh: self
                        .active_scene_document
                        .as_ref()
                        .and_then(|scene| scene.static_render_meshes().get(index))
                        .cloned()
                        .flatten(),
                    material: crate::diorama::SurfaceMaterial::StonePlatform,
                    ..Default::default()
                }),
        );
        if is_diorama
            && let Some(gameplay) = self
                .active_scene_document
                .as_ref()
                .and_then(flex_scene::Scene::gameplay)
        {
            let t = self.visual_time_seconds();
            for (index, pickup) in gameplay.pickups.iter().enumerate() {
                if self
                    .gameplay_state
                    .as_ref()
                    .and_then(|state| state.collected().get(index))
                    .copied()
                    .unwrap_or(false)
                {
                    continue;
                }
                let bob = (t * 2.6 + index as f32 * 1.3).sin() * 0.08;
                let spin = Quat::from_rotation_y(t * 1.8 + index as f32).to_array();
                let color = match pickup.ability {
                    flex_scene::AbilityName::Squeeze | flex_scene::AbilityName::Melt => {
                        [0.32, 0.88, 1.0, 1.0]
                    }
                    flex_scene::AbilityName::Stick => [0.85, 0.48, 1.0, 1.0],
                    flex_scene::AbilityName::Heavy => [1.0, 0.78, 0.25, 1.0],
                };
                // Glowing faceted ability crystal + bright inner energy core + outer translucent aura
                poses.push(BoxPose {
                    position: [pickup.center[0], pickup.center[1] + bob, pickup.center[2]],
                    rotation: spin,
                    half_extents: [0.22, 0.31, 0.22],
                    color: Some(color),
                    material: crate::diorama::SurfaceMaterial::PickupOrb,
                    shape: crate::diorama::DioramaShape::Crystal,
                    emissive: 1.60,
                    casts_shadow: false,
                    ..Default::default()
                });
                poses.push(BoxPose {
                    position: [pickup.center[0], pickup.center[1] + bob, pickup.center[2]],
                    half_extents: [0.10, 0.10, 0.10],
                    color: Some([0.75, 0.96, 1.0, 1.0]),
                    material: crate::diorama::SurfaceMaterial::PickupOrb,
                    shape: crate::diorama::DioramaShape::Sphere,
                    emissive: 2.1,
                    casts_shadow: false,
                    ..Default::default()
                });
                poses.push(BoxPose {
                    position: [pickup.center[0], pickup.center[1] + bob, pickup.center[2]],
                    half_extents: [0.34, 0.34, 0.34],
                    color: Some(color),
                    material: crate::diorama::SurfaceMaterial::PickupAura,
                    shape: crate::diorama::DioramaShape::Sphere,
                    emissive: 1.45,
                    casts_shadow: false,
                    ..Default::default()
                });
            }

            // 3D Carved stone-and-brass shrine gate & glowing emerald portal
            let [gx, gy, gz] = gameplay.goal.center;
            let [ghx, ghy, _ghz] = gameplay.goal.half_extents;
            let base_y = gy - ghy;
            // Lower stepped stone altar plinth + upper step
            poses.push(BoxPose {
                position: [gx, base_y + 0.06, gz],
                half_extents: [ghx * 0.96, 0.06, 0.50],
                color: Some([0.46, 0.41, 0.34, 1.0]),
                material: crate::diorama::SurfaceMaterial::GoalFrame,
                shape: crate::diorama::DioramaShape::BeveledBox,
                casts_shadow: true,
                ..Default::default()
            });
            poses.push(BoxPose {
                position: [gx, base_y + 0.15, gz],
                half_extents: [ghx * 0.78, 0.05, 0.38],
                color: Some([0.46, 0.41, 0.34, 1.0]),
                material: crate::diorama::SurfaceMaterial::GoalFrame,
                shape: crate::diorama::DioramaShape::BeveledBox,
                casts_shadow: true,
                ..Default::default()
            });
            for side in [-1.0_f32, 1.0] {
                poses.push(BoxPose {
                    position: [gx + side * ghx * 0.68, base_y + ghy * 0.80, gz],
                    half_extents: [0.13, ghy * 0.68, 0.24],
                    color: Some([0.46, 0.41, 0.34, 1.0]),
                    material: crate::diorama::SurfaceMaterial::GoalFrame,
                    shape: crate::diorama::DioramaShape::BeveledBox,
                    casts_shadow: true,
                    ..Default::default()
                });
                // Brass shrine pillar cap
                poses.push(BoxPose {
                    position: [gx + side * ghx * 0.68, base_y + ghy * 1.40, gz],
                    half_extents: [0.17, 0.06, 0.27],
                    color: Some([0.78, 0.58, 0.24, 1.0]),
                    material: crate::diorama::SurfaceMaterial::RuinBrass,
                    shape: crate::diorama::DioramaShape::BeveledBox,
                    casts_shadow: true,
                    ..Default::default()
                });
            }
            poses.push(BoxPose {
                position: [gx, base_y + ghy * 1.52, gz],
                half_extents: [ghx * 0.90, 0.10, 0.26],
                color: Some([0.46, 0.41, 0.34, 1.0]),
                material: crate::diorama::SurfaceMaterial::GoalFrame,
                shape: crate::diorama::DioramaShape::BeveledBox,
                casts_shadow: true,
                ..Default::default()
            });
            poses.push(BoxPose {
                position: [gx, base_y + ghy * 0.80, gz],
                half_extents: [ghx * 0.48, ghy * 0.64, 0.20],
                color: Some([0.08, 0.95, 0.42, 1.0]),
                material: crate::diorama::SurfaceMaterial::GoalCore,
                shape: crate::diorama::DioramaShape::Cylinder,
                emissive: 1.80,
                casts_shadow: false,
                ..Default::default()
            });
        }
        if let Some(trace) = &self.trace {
            poses.extend_from_slice(trace.boxes(self.trace_steps()));
        }
        Ok(poses)
    }

    pub fn floor_pose(&self) -> BoxPose {
        let floor = self.simulation.floor_state();
        BoxPose {
            position: floor.pose.translation,
            rotation: floor.pose.rotation,
            half_extents: floor.properties.half_extents,
            material: crate::diorama::SurfaceMaterial::StoneFloor,
            casts_shadow: false,
            ..Default::default()
        }
    }
}

fn map_material_preset(preset: flex_scene::SurfaceMaterialPreset) -> crate::diorama::SurfaceMaterial {
    match preset {
        flex_scene::SurfaceMaterialPreset::Stone => crate::diorama::SurfaceMaterial::PlainStone,
        flex_scene::SurfaceMaterialPreset::MossStone => crate::diorama::SurfaceMaterial::StonePlatform,
        flex_scene::SurfaceMaterialPreset::WoodCrate => crate::diorama::SurfaceMaterial::Crate,
        flex_scene::SurfaceMaterialPreset::IronCrate => crate::diorama::SurfaceMaterial::IronCrate,
        flex_scene::SurfaceMaterialPreset::Brass => crate::diorama::SurfaceMaterial::BouncePad,
        flex_scene::SurfaceMaterialPreset::Grate => crate::diorama::SurfaceMaterial::Grate,
    }
}

fn grate_bar_poses(state: flex_physics::PlatformState, is_diorama: bool) -> Vec<BoxPose> {
    let center = Vec3::from_array(state.pose.translation);
    let rotation = Quat::from_array(state.pose.rotation);
    let [hx, hy, hz] = state.half_extents;
    let bar = |local: Vec3, half_extents: [f32; 3], rot: Quat, shape: crate::diorama::DioramaShape| BoxPose {
        position: (center + rotation * local).to_array(),
        rotation: (rotation * rot).to_array(),
        half_extents,
        color: Some(crate::render::GRATE_COLOR),
        material: crate::diorama::SurfaceMaterial::Grate,
        shape,
        casts_shadow: true,
        ..Default::default()
    };
    let mut bars = Vec::new();
    if hx >= hy {
        let count = (((2.0 * hx) / 0.30).round() as usize).clamp(3, 24);
        let bar_hx = (hx / (count as f32 * 2.2)).clamp(0.025, 0.055).min(hx);
        let rim_hy = (hy * 0.18).min(0.025);
        bars.push(bar(
            Vec3::new(0.0, hy - rim_hy, 0.0),
            [hx, rim_hy, hz],
            Quat::IDENTITY,
            crate::diorama::DioramaShape::BeveledBox,
        ));
        bars.push(bar(
            Vec3::new(0.0, -(hy - rim_hy), 0.0),
            [hx, rim_hy, hz],
            Quat::IDENTITY,
            crate::diorama::DioramaShape::BeveledBox,
        ));
        if is_diorama {
            let end_hx = (hx * 0.10).min(0.07);
            for side in [-1.0_f32, 1.0] {
                bars.push(bar(
                    Vec3::new(side * (hx - end_hx), 0.0, 0.0),
                    [end_hx, hy * 1.04, hz * 1.02],
                    Quat::IDENTITY,
                    crate::diorama::DioramaShape::BeveledBox,
                ));
            }
        }
        let span = (hx - bar_hx).max(0.0);
        for i in 0..count {
            let t = i as f32 / (count - 1) as f32 * 2.0 - 1.0;
            if is_diorama {
                for &z_off in &[-hz * 0.55, 0.0, hz * 0.55] {
                    bars.push(bar(
                        Vec3::new(t * span, 0.0, z_off),
                        [bar_hx, hy, bar_hx.max(0.05)],
                        Quat::IDENTITY,
                        crate::diorama::DioramaShape::Cylinder,
                    ));
                }
            } else {
                bars.push(bar(
                    Vec3::new(t * span, 0.0, 0.0),
                    [bar_hx, hy, hz],
                    Quat::IDENTITY,
                    crate::diorama::DioramaShape::BeveledBox,
                ));
            }
        }
    } else {
        let count = (((2.0 * hy) / 0.28).round() as usize).clamp(3, 24);
        let rung_hy = (hy / (count as f32 * 2.2)).clamp(0.025, 0.05).min(hy);
        let post_hx = (hx * 0.18).min(0.03);
        bars.push(bar(
            Vec3::new(-(hx - post_hx), 0.0, 0.0),
            [post_hx, hy, hz],
            Quat::IDENTITY,
            crate::diorama::DioramaShape::BeveledBox,
        ));
        bars.push(bar(
            Vec3::new(hx - post_hx, 0.0, 0.0),
            [post_hx, hy, hz],
            Quat::IDENTITY,
            crate::diorama::DioramaShape::BeveledBox,
        ));
        let span = (hy - rung_hy).max(0.0);
        for i in 0..count {
            let t = i as f32 / (count - 1) as f32 * 2.0 - 1.0;
            if is_diorama {
                for &z_off in &[-hz * 0.55, 0.0, hz * 0.55] {
                    bars.push(bar(
                        Vec3::new(0.0, t * span, z_off),
                        [rung_hy, hx, rung_hy.max(0.05)],
                        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
                        crate::diorama::DioramaShape::Cylinder,
                    ));
                }
            } else {
                bars.push(bar(
                    Vec3::new(0.0, t * span, 0.0),
                    [hx, rung_hy, hz],
                    Quat::IDENTITY,
                    crate::diorama::DioramaShape::BeveledBox,
                ));
            }
        }
    }
    bars
}

fn validate_parameters(p: &Parameters) -> Result<(), String> {
    p.validate().map_err(str::to_owned)?;
    let dt = timestep_as_f64(p.timestep_seconds);
    if !(flex_physics::MIN_STEP_SECONDS..=flex_physics::MAX_STEP_SECONDS).contains(&dt) {
        return Err("Timestep fuera de los límites representables del backend físico".into());
    }
    Ok(())
}

fn timestep_as_f64(seconds: f32) -> f64 {
    // The inspector's inclusive f32 minimum rounds just below the f64 minimum.
    if seconds == flex_tools::MIN_STEP_SECONDS {
        flex_physics::MIN_STEP_SECONDS
    } else {
        seconds as f64
    }
}

fn validate_scenario(s: &flex_tools::Scenario) -> Result<(), String> {
    s.validate().map_err(str::to_owned)?;
    validate_parameters(&s.parameters)
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioFile {
    version: u32,
    #[serde(with = "ScenarioDef")]
    scenario: flex_tools::Scenario,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(remote = "flex_tools::Scenario", deny_unknown_fields)]
struct ScenarioDef {
    name: String,
    seed: u64,
    #[serde(with = "ParametersDef")]
    parameters: Parameters,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(remote = "Parameters", deny_unknown_fields)]
struct ParametersDef {
    gravity: [f32; 3],
    timestep_seconds: f32,
    linear_damping: f32,
    angular_damping: f32,
    restitution: f32,
    friction: f32,
    ccd: bool,
    solver_iterations: u32,
    #[serde(with = "BodyLocksDef")]
    body_locks: BodyLocks,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(remote = "BodyLocks", deny_unknown_fields)]
struct BodyLocksDef {
    translation: [bool; 3],
    rotation: [bool; 3],
}

// Hex encoding is injective, portable and independent of case-insensitive
// filesystems; splitting it keeps each component below filesystem limits.
fn scenario_path(root: &Path, name: &str) -> Result<PathBuf, String> {
    flex_tools::validate_scenario_name(name).map_err(str::to_owned)?;
    let encoded: String = name.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
    let split = encoded.len().min(128);
    Ok(root
        .join(format!("name-{}", &encoded[..split]))
        .join(format!("scenario-{}.json", &encoded[split..])))
}

fn save_scenario(root: &Path, scenario: &flex_tools::Scenario) -> Result<(), String> {
    validate_scenario(scenario)?;
    let path = scenario_path(root, &scenario.name)?;
    let data = serde_json::to_vec_pretty(&ScenarioFile {
        version: 1,
        scenario: scenario.clone(),
    })
    .map_err(|e| format!("No se pudo serializar el escenario: {e}"))?;
    fs::create_dir_all(path.parent().expect("scenario path has a parent"))
        .map_err(|e| format!("No se pudo crear el directorio de grabación: {e}"))?;
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().expect("scenario path has a parent"))
            .map_err(|e| format!("No se pudo preparar la grabación: {e}"))?;
    file.write_all(&data)
        .and_then(|()| file.as_file().sync_all())
        .map_err(|e| format!("No se pudo escribir la grabación: {e}"))?;
    file.persist_noclobber(&path).map_err(|e| {
        format!(
            "No se pudo guardar {} (no se sobrescriben grabaciones): {}",
            path.display(),
            e.error
        )
    })?;
    Ok(())
}

fn load_scenario(root: &Path, name: &str) -> Result<flex_tools::Scenario, String> {
    let path = scenario_path(root, name)?;
    let file =
        fs::File::open(&path).map_err(|e| format!("No se pudo abrir {}: {e}", path.display()))?;
    let mut data = Vec::new();
    file.take(65_537)
        .read_to_end(&mut data)
        .map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
    if data.len() > 65_536 {
        return Err(format!("Grabación demasiado grande: {}", path.display()));
    }
    let stored: ScenarioFile = serde_json::from_slice(&data)
        .map_err(|e| format!("Grabación inválida {}: {e}", path.display()))?;
    if stored.version != 1 {
        return Err(format!(
            "Versión de grabación no compatible: {}",
            stored.version
        ));
    }
    if stored.scenario.name != name {
        return Err("El nombre de la grabación no coincide con el solicitado".into());
    }
    validate_scenario(&stored.scenario)?;
    Ok(stored.scenario)
}

fn configure(sim: &mut Simulation, p: &Parameters) -> Result<(), String> {
    validate_parameters(p)?;
    let report = |e: PhysicsError| format!("Error al aplicar parámetros físicos: {e:?}");
    sim.set_timestep(timestep_as_f64(p.timestep_seconds))
        .map_err(report)?;
    sim.set_solver_iterations(p.solver_iterations as usize)
        .map_err(report)?;
    sim.set_gravity(p.gravity).map_err(report)?;
    let mut floor = sim.floor_state().properties;
    floor.friction = p.friction;
    floor.restitution = p.restitution;
    sim.set_floor_properties(floor).map_err(report)?;
    let properties = BoxProperties {
        friction: p.friction,
        restitution: p.restitution,
        linear_damping: p.linear_damping,
        angular_damping: p.angular_damping,
        ccd: p.ccd,
    };
    for id in sim.box_ids().collect::<Vec<_>>() {
        sim.set_box_properties(id, properties).map_err(report)?;
    }
    Ok(())
}

fn to_tools_locks(locks: AxisLocks) -> BodyLocks {
    BodyLocks {
        translation: locks.translation,
        rotation: locks.rotation,
    }
}

fn to_physics_locks(locks: BodyLocks) -> AxisLocks {
    AxisLocks {
        translation: locks.translation,
        rotation: locks.rotation,
    }
}

fn line(lines: &mut Vec<DebugLine>, start: Vec3, end: Vec3, color: [f32; 4]) {
    lines.push(DebugLine {
        start: start.to_array(),
        end: end.to_array(),
        color,
    });
}

fn cross(lines: &mut Vec<DebugLine>, point: Vec3, color: [f32; 4]) {
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        line(lines, point - axis * 0.08, point + axis * 0.08, color);
    }
}

fn joint_lines(lines: &mut Vec<DebugLine>, joint: flex_physics::DebugJoint) {
    let a = Vec3::from_array(joint.anchor1);
    let b = Vec3::from_array(joint.anchor2);
    let color = [0.9, 0.3, 1.0, 1.0];
    cross(lines, a, color);
    cross(lines, b, color);
    line(lines, a, b, color);
}

fn cuboid_lines(
    lines: &mut Vec<DebugLine>,
    pose: flex_physics::Pose,
    half: [f32; 3],
    color: [f32; 4],
) {
    let rotation = Quat::from_array(pose.rotation);
    let center = Vec3::from_array(pose.translation);
    let half = Vec3::from_array(half);
    let corner = |i: usize| {
        center
            + rotation
                * (half
                    * Vec3::new(
                        if i & 1 == 0 { -1.0 } else { 1.0 },
                        if i & 2 == 0 { -1.0 } else { 1.0 },
                        if i & 4 == 0 { -1.0 } else { 1.0 },
                    ))
    };
    for i in 0..8 {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                line(lines, corner(i), corner(i | bit), color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flex_physics::STEP_SECONDS;
    use flex_plugin_api::{Capability, PluginCommand, PluginError, PluginManifest, StepContext};
    use serde_json::json;
    use std::{cell::RefCell, rc::Rc, time::Duration};

    #[derive(Default)]
    struct PluginProbe {
        init_gravity: Option<[f32; 3]>,
        steps: Vec<(u64, u64, [f32; 3], usize)>,
        shutdowns: usize,
    }

    struct BoundaryPlugin(Rc<RefCell<PluginProbe>>);

    impl Plugin for BoundaryPlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new(
                "tests.boundary",
                &[
                    Capability::ReadWorld,
                    Capability::ReadBodies,
                    Capability::ReadDiagnostics,
                    Capability::CommandWorld,
                    Capability::SpawnBodies,
                ],
            )
        }

        fn init(&mut self, world: &flex_plugin_api::WorldView<'_>) -> Result<(), PluginError> {
            self.0.borrow_mut().init_gravity = Some(world.gravity()?);
            Ok(())
        }

        fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
            let tick = ctx.tick();
            self.0.borrow_mut().steps.push((
                tick,
                ctx.world().diagnostics()?.steps,
                ctx.world().gravity()?,
                ctx.world().box_ids()?.len(),
            ));
            if tick == 0 {
                ctx.submit(PluginCommand::AddBox(BoxSpec {
                    center: [4.0, 5.0, 0.0],
                    ..BoxSpec::default()
                }))?;
            }
            ctx.submit(PluginCommand::SetGravity([0.0, -(tick as f32 + 1.0), 0.0]))
        }

        fn shutdown(&mut self) {
            self.0.borrow_mut().shutdowns += 1;
        }
    }

    struct FaultingPlugin;

    impl Plugin for FaultingPlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new("tests.fault", &[Capability::CommandWorld])
        }

        fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
            ctx.submit(PluginCommand::SetGravity([0.0, -50.0, 0.0]))?;
            Err(PluginError::Failed("intentional".into()))
        }
    }

    struct RejectedPlugin;

    impl Plugin for RejectedPlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new("tests.rejected", &[Capability::CommandWorld])
        }

        fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
            ctx.submit(PluginCommand::SetGravity([f32::NAN, 0.0, 0.0]))
        }
    }

    struct InitFailure;

    impl Plugin for InitFailure {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new("tests.init-failure", &[])
        }

        fn init(&mut self, _: &flex_plugin_api::WorldView<'_>) -> Result<(), PluginError> {
            Err(PluginError::Failed("intentional".into()))
        }

        fn on_step(&mut self, _: &mut StepContext<'_>) -> Result<(), PluginError> {
            unreachable!()
        }
    }

    struct BurstPlugin;

    impl Plugin for BurstPlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new("tests.burst", &[Capability::SpawnBodies])
        }

        fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
            ctx.submit(PluginCommand::AddBox(BoxSpec::default()))?;
            ctx.submit(PluginCommand::AddBox(BoxSpec::default()))
        }
    }

    #[test]
    fn plugins_run_at_frame_manual_and_live_boundaries_with_current_commands() {
        let start = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        let mut parameters = scene.parameters.clone();
        parameters.gravity = [0.0, -6.0, 0.0];
        scene
            .apply(Command::SetParameters(parameters), start)
            .unwrap();
        let probe = Rc::new(RefCell::new(PluginProbe::default()));
        scene
            .enable_plugins(vec![Box::new(BoundaryPlugin(probe.clone()))])
            .unwrap();
        assert_eq!(probe.borrow().init_gravity, Some([0.0, -6.0, 0.0]));

        scene.resume_clock(start);
        assert_eq!(
            scene
                .advance(start + Duration::from_secs_f64(0.5 * STEP_SECONDS))
                .unwrap(),
            0
        );
        assert!(probe.borrow().steps.is_empty());
        let at = start + Duration::from_secs_f64(3.25 * STEP_SECONDS);
        assert_eq!(scene.advance(at).unwrap(), 3);
        assert_eq!(
            probe.borrow().steps.as_slice(),
            [
                (0, 0, [0.0, -6.0, 0.0], 1),
                (1, 1, [0.0, -1.0, 0.0], 2),
                (2, 2, [0.0, -2.0, 0.0], 2)
            ]
        );
        assert_eq!(
            scene.snapshot().unwrap().parameters.gravity,
            [0.0, -3.0, 0.0]
        );
        assert_eq!(scene.poses().unwrap().len(), 2);
        assert_eq!(scene.ids.len(), 2);
        let spawned_stable_id = scene.ids[1].0;
        let locks = BodyLocks {
            translation: [true, false, true],
            ..BodyLocks::default()
        };
        scene
            .apply(
                Command::SetBodyLocks {
                    body: spawned_stable_id,
                    locks,
                },
                at,
            )
            .unwrap();
        assert_eq!(
            scene.simulation.box_locks(scene.ids[1].1).unwrap(),
            to_physics_locks(locks)
        );

        scene.set_paused(true, at);
        assert_eq!(scene.advance(at + Duration::from_secs(10)).unwrap(), 0);
        scene.single_step().unwrap();
        scene
            .apply_agent("sim_configure", json!({"gravity": [0, -7, 0]}), at)
            .unwrap();
        let live = scene
            .apply_agent("sim_step", json!({"steps": 2}), at)
            .unwrap();
        assert_eq!(live["steps_completed"], 2);
        assert_eq!(live["plugin_events"], json!([]));
        assert_eq!(
            &probe.borrow().steps[3..],
            [
                (3, 3, [0.0, -3.0, 0.0], 2),
                (4, 4, [0.0, -7.0, 0.0], 2),
                (5, 5, [0.0, -5.0, 0.0], 2)
            ]
        );
        assert_eq!(
            scene.snapshot().unwrap().parameters.gravity,
            [0.0, -6.0, 0.0]
        );

        scene.apply_agent("sim_reset", json!({}), at).unwrap();
        assert!(
            scene
                .apply(
                    Command::SetBodyLocks {
                        body: spawned_stable_id,
                        locks,
                    },
                    at,
                )
                .is_err()
        );
        scene
            .apply_agent("sim_step", json!({"steps": 1}), at)
            .unwrap();
        assert_eq!(probe.borrow().steps.last().unwrap().0, 6);
        assert_eq!(probe.borrow().steps.last().unwrap().1, 0);
        drop(scene);
        assert_eq!(probe.borrow().shutdowns, 1);
    }

    #[test]
    fn live_plugins_report_faults_and_rejections_without_aborting_physics() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene
            .enable_plugins(vec![Box::new(FaultingPlugin), Box::new(RejectedPlugin)])
            .unwrap();
        scene.set_paused(true, now);
        let report = scene
            .apply_agent("sim_step", json!({"steps": 2}), now)
            .unwrap();
        assert_eq!(report["steps_completed"], 2);
        assert_eq!(report["plugin_events"][0]["code"], "plugin_failed");
        assert_eq!(report["plugin_events"][1]["code"], "invalid_configuration");
        assert_eq!(report["plugin_events"][2]["code"], "invalid_configuration");
        assert_eq!(scene.simulation.gravity(), [0.0, -9.81, 0.0]);
        assert!(scene.notice.as_ref().unwrap().contains("3 fallos"));
        scene.single_step().unwrap();
        assert!(scene.notice.as_ref().unwrap().contains("1 fallos"));
        assert_eq!(scene.simulation.diagnostics().steps, 3);
    }

    #[test]
    fn plugin_initialization_failure_shuts_down_started_plugins_without_enabling_host() {
        let mut scene = PhysicalScene::new().unwrap();
        let probe = Rc::new(RefCell::new(PluginProbe::default()));
        assert!(
            scene
                .enable_plugins(vec![
                    Box::new(BoundaryPlugin(probe.clone())),
                    Box::new(InitFailure),
                ])
                .is_err()
        );
        assert!(scene.plugins.is_none());
        assert_eq!(probe.borrow().shutdowns, 1);
        assert_eq!(scene.simulation.diagnostics().steps, 0);
    }

    #[test]
    fn existing_physics_fault_never_invokes_another_plugin_hook() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        let probe = Rc::new(RefCell::new(PluginProbe::default()));
        scene
            .enable_plugins(vec![Box::new(BoundaryPlugin(probe.clone()))])
            .unwrap();
        scene.set_paused(true, now);
        scene
            .apply_agent(
                "sim_add_box",
                json!({"center": [40, 5, 0], "angular_velocity_z": f32::MAX}),
                now,
            )
            .unwrap();
        assert_eq!(
            scene
                .apply_agent("sim_step", json!({"steps": 4}), now)
                .unwrap_err()
                .code,
            "invalid_state"
        );
        let hooks = probe.borrow().steps.len();
        assert!(hooks > 0);
        assert_eq!(
            scene
                .apply_agent("sim_step", json!({"steps": 1}), now)
                .unwrap_err()
                .code,
            "invalid_state"
        );
        assert_eq!(probe.borrow().steps.len(), hooks);
        scene.apply_agent("sim_reset", json!({}), now).unwrap();
        scene
            .apply_agent("sim_step", json!({"steps": 1}), now)
            .unwrap();
        assert_eq!(probe.borrow().steps.len(), hooks + 1);
    }

    #[test]
    fn plugin_spawns_respect_box_and_inspector_id_limits() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.set_paused(true, now);
        let boxes: Vec<_> = (0..MAX_BOXES)
            .map(|index| json!({"center": [index as f32 * 2.0, 4.0, 0.0]}))
            .collect();
        scene
            .apply_agent("sim_create", json!({"boxes": boxes}), now)
            .unwrap();
        scene.enable_plugins(vec![Box::new(BurstPlugin)]).unwrap();
        let full = scene
            .apply_agent("sim_step", json!({"steps": 1}), now)
            .unwrap();
        assert_eq!(scene.ids.len(), MAX_BOXES);
        assert_eq!(full["plugin_events"].as_array().unwrap().len(), 2);
        assert_eq!(full["plugin_events"][0]["code"], "limit_exceeded");

        scene
            .apply_agent("sim_create", json!({"boxes": []}), now)
            .unwrap();
        scene.next_id = u64::MAX - 1;
        let bounded = scene
            .apply_agent("sim_step", json!({"steps": 1}), now)
            .unwrap();
        assert_eq!(bounded["plugin_events"].as_array().unwrap().len(), 1);
        assert_eq!(bounded["plugin_events"][0]["code"], "limit_exceeded");
        assert_eq!(scene.ids.len(), 1);
        assert_eq!(scene.ids[0].0, u64::MAX - 1);
        assert_eq!(scene.next_id, u64::MAX);
        assert!(scene.add_box().is_err());
        assert_eq!(scene.simulation.box_ids().count(), 1);
        assert_eq!(scene.ids.len(), 1);
        let exhausted = scene
            .apply_agent("sim_step", json!({"steps": 1}), now)
            .unwrap();
        assert_eq!(exhausted["plugin_events"].as_array().unwrap().len(), 2);
        scene
            .apply(
                Command::SetBodyLocks {
                    body: u64::MAX - 1,
                    locks: BodyLocks::default(),
                },
                now,
            )
            .unwrap();
    }

    fn player_scene() -> PhysicalScene {
        let mut scene = PhysicalScene::new().unwrap();
        scene.simulation = Simulation::new(Scenario {
            gravity: [0.0; 3],
            controller: Some(flex_physics::ControllerSpec::default()),
            platforms: vec![flex_physics::PlatformSpec {
                center: [3.0, 1.0, 0.0],
                angle_z: 0.3,
                ..Default::default()
            }],
            ..Default::default()
        })
        .unwrap();
        scene
    }

    #[test]
    fn model_render_data_reaches_scene_poses_without_mutating_physics_mesh() {
        let document = json!({
            "format": "flex-scene",
            "version": 1,
            "meshes": [{
                "id": "platform",
                "model": "platform.glb",
                "object": "Board"
            }]
        });
        let model = flex_model::Model {
            meshes: vec![flex_model::Mesh {
                name: "Board".into(),
                positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                triangles: vec![[0, 1, 2]],
                render_primitives: vec![flex_model::RenderPrimitive {
                    indices: vec![0, 1, 2],
                    normals: vec![[0.0, 0.0, 1.0]; 3],
                    tex_coords_0: None,
                    tangents: None,
                    material: None,
                    textures: Default::default(),
                }],
            }],
        };
        let mut loader = |_: &str| Ok(model.clone());
        let scene =
            flex_scene::parse_with_models(document.to_string().as_bytes(), &mut loader).unwrap();
        let mut physical_scene = PhysicalScene::new().unwrap();
        physical_scene
            .load_document(scene, "render data".into(), None, Instant::now())
            .unwrap();

        let poses = physical_scene.poses().unwrap();
        assert_eq!(poses.len(), 1);
        assert_eq!(poses[0].mesh.as_ref().unwrap().triangles, [[0, 1, 2]]);
        assert_eq!(
            poses[0].render_mesh.as_ref().unwrap().render_primitives[0].indices,
            [0, 1, 2]
        );
    }

    #[test]
    fn player_input_precedes_every_fixed_step_in_a_frame() {
        let start = Instant::now();
        let mut scene = player_scene();
        scene.set_player_input(ControlInput {
            move_x: 1.0,
            jump: false,
            ..ControlInput::default()
        });
        scene.resume_clock(start);
        scene
            .advance(start + Duration::from_secs_f64(STEP_SECONDS * 3.1))
            .unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 3);
        let state = scene.simulation.box_state(BoxId::from_index(0)).unwrap();
        assert!((state.linear_velocity[0] - 15.0 * STEP_SECONDS as f32 * 3.0).abs() < 1e-5);
        assert!(state.pose.translation[0] > state.previous_pose.translation[0]);
        let drawn = scene.poses().unwrap()[0].position[0];
        assert!(drawn > state.previous_pose.translation[0] && drawn < state.pose.translation[0]);
    }

    #[test]
    fn sponge_campaign_wall_route_changes_only_the_player_mesh() {
        let now = Instant::now();
        let document = include_str!("../schemas/examples/campaign-2/level-2.scene.json");
        let load = |document: &str| {
            let mut scene = PhysicalScene::new().unwrap();
            scene
                .load_document(
                    flex_scene::parse(document.as_bytes()).unwrap(),
                    "test".into(),
                    None,
                    now,
                )
                .unwrap();
            scene.set_paused(true, now);
            scene
        };
        let mut sponge = load(&document.replace("\"jelly\"", "\"sponge\""));
        let mut control = load(&document.replace("\"jelly\"", "\"box\""));
        let initial = sponge.poses().unwrap()[0].blob.take().unwrap();
        let mut won_at = None;
        let mut changed = false;
        let mut clung = false;
        for step in 0..600 {
            let input = ControlInput {
                move_x: 1.0,
                jump: step >= 160 && (step - 160) % 64 < 24,
                squeeze: true,
                heavy: false,
                melt: false,
            };
            for scene in [&mut sponge, &mut control] {
                scene.set_player_input(input);
                scene.single_step().unwrap();
            }
            for id in sponge.simulation.box_ids() {
                assert_eq!(
                    sponge.simulation.box_state(id).unwrap(),
                    control.simulation.box_state(id).unwrap()
                );
            }
            let controller = sponge.simulation.controller_state().unwrap();
            assert_eq!(Some(controller), control.simulation.controller_state());
            clung |= controller.clinging;
            assert_eq!(sponge.gameplay_outcome(), control.gameplay_outcome());
            let mut poses = sponge.poses().unwrap();
            let mesh = poses[0].blob.take().unwrap();
            assert!(poses.iter().all(|pose| pose.blob.is_none()));
            assert!(
                control
                    .poses()
                    .unwrap()
                    .iter()
                    .all(|pose| pose.blob.is_none())
            );
            changed |= mesh.vertices != initial.vertices;
            if sponge.gameplay_outcome() == Some(flex_scene::Outcome::Won) {
                won_at = Some(step + 1);
                break;
            }
        }
        assert!(changed);
        assert!(clung);
        assert_eq!(won_at, Some(458));
        sponge.reset(now).unwrap();
        assert_eq!(
            sponge.poses().unwrap()[0].blob.as_ref().unwrap().vertices,
            initial.vertices
        );
    }

    #[test]
    fn jelly_campaign_mesh_follows_rapier_particles_and_melts() {
        let now = Instant::now();
        let document = include_str!("../schemas/examples/campaign-2/level-2.scene.json");
        let mut scene = PhysicalScene::new().unwrap();
        scene
            .load_document(
                flex_scene::parse(document.as_bytes()).unwrap(),
                "test".into(),
                None,
                now,
            )
            .unwrap();
        scene.set_paused(true, now);
        assert!(scene.has_soft_body());
        assert!(scene.blob_visual.is_none());
        let mesh_bounds = |scene: &PhysicalScene| {
            let poses = scene.poses().unwrap();
            let pose = &poses[0];
            let mesh = pose.blob.as_ref().unwrap();
            assert!(poses[1..].iter().all(|pose| pose.blob.is_none()));
            let (mut min, mut max) = (f32::MAX, f32::MIN);
            for vertex in &mesh.vertices {
                let y = vertex.position[1] * pose.half_extents[1] + pose.position[1];
                min = min.min(y);
                max = max.max(y);
            }
            (min, max, mesh.color)
        };
        let (rest_bottom, rest_top, rest_color) = mesh_bounds(&scene);
        let rest_height = rest_top - rest_bottom;
        let mut won_at = None;
        let mut deformation: f32 = 0.0;
        for step in 0..600 {
            scene.set_player_input(ControlInput {
                move_x: 1.0,
                jump: step >= 160 && (step - 160) % 64 < 24,
                squeeze: true,
                ..ControlInput::default()
            });
            scene.single_step().unwrap();
            let soft = scene.simulation.soft_body_state().unwrap();
            let (bottom, top, _) = mesh_bounds(&scene);
            assert!(bottom > -0.02, "mesh stays above the floor");
            // The mesh is rebuilt from Rapier particle poses, not animated.
            let particle_top = soft
                .particles
                .iter()
                .map(|p| p.position[1])
                .fold(f32::MIN, f32::max);
            let r = soft.spec.particle_radius;
            assert!(
                (particle_top - 1e-3..=particle_top + r + 1e-3).contains(&top),
                "top={top} particle_top={particle_top}"
            );
            deformation = deformation.max((top - bottom - rest_height).abs());
            if scene.gameplay_outcome() == Some(flex_scene::Outcome::Won) {
                won_at = Some(step + 1);
                break;
            }
        }
        assert!(deformation > 0.05, "jumps and walls deform the skin");
        assert_eq!(won_at, Some(514));
        scene.reset(now).unwrap();
        scene
            .simulation
            .set_abilities(flex_physics::Abilities {
                melt: true,
                ..flex_physics::Abilities::default()
            })
            .unwrap();
        scene.set_player_input(ControlInput {
            melt: true,
            ..ControlInput::default()
        });
        for _ in 0..120 {
            scene.single_step().unwrap();
        }
        let (_, melted_top, melted_color) = mesh_bounds(&scene);
        assert!(scene.simulation.controller_state().unwrap().liquid);
        assert_ne!(melted_color, rest_color);
        assert!(
            melted_top < 0.45,
            "the liquid lies on the floor: {melted_top}"
        );
    }

    #[test]
    fn paused_manual_and_live_steps_use_latest_player_input() {
        let now = Instant::now();
        let mut scene = player_scene();
        scene.set_paused(true, now);
        scene.set_player_input(ControlInput {
            move_x: 1.0,
            jump: false,
            ..ControlInput::default()
        });
        scene.advance(now + Duration::from_secs(10)).unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 0);
        scene.single_step().unwrap();
        assert!(
            scene
                .simulation
                .box_state(BoxId::from_index(0))
                .unwrap()
                .linear_velocity[0]
                > 0.0
        );
        scene.set_player_input(ControlInput {
            move_x: -1.0,
            jump: false,
            ..ControlInput::default()
        });
        scene
            .apply_agent("sim_step", serde_json::json!({"steps": 2}), now)
            .unwrap();
        assert!(
            scene
                .simulation
                .box_state(BoxId::from_index(0))
                .unwrap()
                .linear_velocity[0]
                < 0.0
        );
        assert!(scene.is_paused());
        scene.set_player_input(ControlInput::default());
        scene.single_step().unwrap();
        assert!(
            scene
                .simulation
                .box_state(BoxId::from_index(0))
                .unwrap()
                .linear_velocity[0]
                .abs()
                < 1e-5
        );
    }

    #[test]
    fn live_control_survives_step_and_reset_clears_input() {
        let now = Instant::now();
        let mut scene = player_scene();
        scene.set_paused(true, now);
        scene
            .apply_agent(
                "sim_control",
                serde_json::json!({"move_x": 1.0, "jump": false}),
                now,
            )
            .unwrap();
        assert!(
            scene
                .apply_agent(
                    "sim_control",
                    serde_json::json!({"move_x": 2.0, "jump": false}),
                    now,
                )
                .is_err()
        );
        scene
            .apply_agent("sim_step", serde_json::json!({"steps": 4}), now)
            .unwrap();
        assert!(
            scene
                .simulation
                .box_state(BoxId::from_index(0))
                .unwrap()
                .linear_velocity[0]
                > 0.0
        );
        scene
            .apply_agent("sim_reset", serde_json::json!({}), now)
            .unwrap();
        assert_eq!(scene.player_input, ControlInput::default());
        scene
            .apply_agent("sim_step", serde_json::json!({"steps": 4}), now)
            .unwrap();
        assert_eq!(
            scene
                .simulation
                .box_state(BoxId::from_index(0))
                .unwrap()
                .linear_velocity[0],
            0.0
        );
    }

    #[test]
    fn prototype_outcomes_are_latched_and_reset_restarts() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.load_example("prototype-level", now).unwrap();
        scene.set_paused(true, now);
        assert_eq!(scene.gameplay_outcome(), Some(flex_scene::Outcome::Playing));
        assert_eq!(scene.debug_lines().unwrap().len(), 4);
        for step in 0..233 {
            scene.set_player_input(ControlInput {
                move_x: if (30..78).contains(&step) || (110..155).contains(&step) || step >= 180 {
                    1.0
                } else {
                    0.0
                },
                jump: [48, 115, 180].contains(&step),
                ..ControlInput::default()
            });
            scene.single_step().unwrap();
        }
        assert_eq!(scene.gameplay_outcome(), Some(flex_scene::Outcome::Won));
        scene.set_player_input(ControlInput {
            move_x: -1.0,
            jump: false,
            ..ControlInput::default()
        });
        for _ in 0..30 {
            scene.single_step().unwrap();
        }
        assert_eq!(scene.gameplay_outcome(), Some(flex_scene::Outcome::Won));
        scene.reset(now).unwrap();
        assert_eq!(scene.gameplay_outcome(), Some(flex_scene::Outcome::Playing));
        scene.set_player_input(ControlInput {
            move_x: -1.0,
            jump: false,
            ..ControlInput::default()
        });
        for _ in 0..100 {
            scene.single_step().unwrap();
        }
        assert_eq!(scene.gameplay_outcome(), Some(flex_scene::Outcome::Lost));
        scene
            .apply_agent("sim_reset", serde_json::json!({}), now)
            .unwrap();
        assert_eq!(scene.gameplay_outcome(), Some(flex_scene::Outcome::Playing));
        assert_eq!(scene.debug_lines().unwrap().len(), 4);
        assert!(scene.uses_declarative_scene());
    }

    #[test]
    fn frame_detects_narrow_goal_and_latches_first_outcome() {
        let start = Instant::now();
        for (kill_y, final_outcome) in [
            (-10.0, flex_scene::Outcome::Playing),
            (1.8, flex_scene::Outcome::Lost),
        ] {
            let document = json!({
                "format": "flex-scene",
                "version": 1,
                "world": { "gravity": [0, 0, 0] },
                "bodies": [{
                    "id": "player",
                    "center": [0, 2, 0],
                    "linear_velocity": [4, -2, 0]
                }],
                "player": { "body": "player" },
                "gameplay": {
                    "goal": {
                        "center": [0.31, 1.87, 0],
                        "half_extents": [0.05, 0.05, 0.6]
                    },
                    "kill_y": kill_y
                }
            });
            let document = flex_scene::parse(document.to_string().as_bytes()).unwrap();
            let mut reference = PhysicalScene::new().unwrap();
            reference
                .load_document(document.clone(), "reference".into(), None, start)
                .unwrap();
            let mut batched = PhysicalScene::new().unwrap();
            batched
                .load_document(document, "batched".into(), None, start)
                .unwrap();
            let input = ControlInput {
                move_x: 1.0,
                jump: false,
                ..ControlInput::default()
            };
            reference.set_player_input(input);
            batched.set_player_input(input);
            assert_eq!(
                batched.gameplay_outcome(),
                Some(flex_scene::Outcome::Playing)
            );

            reference.set_paused(true, start);
            let mut observed = Vec::new();
            for _ in 0..flex_physics::MAX_FRAME_STEPS {
                reference.single_step().unwrap();
                observed.push(
                    reference
                        .active_scene_document
                        .as_ref()
                        .unwrap()
                        .gameplay()
                        .unwrap()
                        .evaluate(&reference.simulation),
                );
            }
            let first_win = observed
                .iter()
                .position(|outcome| *outcome == flex_scene::Outcome::Won)
                .expect("the player must enter the goal during the batch");
            assert!(first_win > 0 && first_win < observed.len() - 1);
            assert!(
                observed[..first_win]
                    .iter()
                    .all(|outcome| *outcome == flex_scene::Outcome::Playing)
            );
            assert_eq!(observed.last(), Some(&final_outcome));

            batched
                .advance(start + Duration::from_secs_f64(0.25))
                .unwrap();
            assert_eq!(
                batched.simulation.diagnostics().steps,
                u64::from(flex_physics::MAX_FRAME_STEPS)
            );
            let position = batched
                .simulation
                .box_state(BoxId::from_index(0))
                .unwrap()
                .pose
                .translation;
            let reference_position = reference
                .simulation
                .box_state(BoxId::from_index(0))
                .unwrap()
                .pose
                .translation;
            assert!(position[0] > 0.31 + 0.05);
            assert!((position[0] - reference_position[0]).abs() < 1e-5);
            assert!((position[1] - reference_position[1]).abs() < 1e-5);
            assert_eq!(batched.gameplay_outcome(), Some(flex_scene::Outcome::Won));

            batched
                .advance(start + Duration::from_secs_f64(0.5))
                .unwrap();
            assert_eq!(batched.gameplay_outcome(), Some(flex_scene::Outcome::Won));
        }
    }

    #[test]
    fn render_poses_include_static_platform_and_identify_player() {
        let scene = player_scene();
        let poses = scene.poses().unwrap();
        assert_eq!(poses.len(), 2);
        assert_eq!(poses[0].color, Some(crate::render::PLAYER_COLOR));
        let platform = scene.simulation.platform_states()[0];
        assert_eq!(poses[1].position, platform.pose.translation);
        assert_eq!(poses[1].rotation, platform.pose.rotation);
        assert_eq!(poses[1].half_extents, platform.half_extents);
        assert_eq!(poses[1].color, Some(crate::render::PLATFORM_COLOR));
        assert_eq!(
            PhysicalScene::new().unwrap().poses().unwrap()[0].color,
            None
        );
    }

    #[test]
    fn grate_platforms_emit_multiple_render_bars_within_bounds() {
        let mut scene = PhysicalScene::new().unwrap();
        let document = serde_json::json!({
            "format": "flex-scene",
            "version": 1,
            "platforms": [
                {
                    "id": "solid",
                    "center": [0.0, 1.0, 0.0],
                    "half_extents": [1.0, 0.25, 0.5]
                },
                {
                    "id": "floor_grate",
                    "center": [3.0, 2.0, 0.0],
                    "half_extents": [1.2, 0.2, 0.5],
                    "permeable": true
                },
                {
                    "id": "wall_grate",
                    "center": [6.0, 1.5, 0.0],
                    "half_extents": [0.2, 1.5, 0.5],
                    "permeable": true
                }
            ]
        });
        scene
            .load_document(
                flex_scene::parse(document.to_string().as_bytes()).unwrap(),
                "grates".into(),
                None,
                Instant::now(),
            )
            .unwrap();
        let poses = scene.poses().unwrap();
        // 1 solid platform + floor grate bars + wall grate bars.
        assert!(poses.len() > 8);
        assert_eq!(poses[0].color, Some(crate::render::PLATFORM_COLOR));
        for bar in &poses[1..] {
            assert_eq!(bar.color, Some(crate::render::GRATE_COLOR));
            let center = if bar.position[0] < 4.5 {
                [3.0_f32, 2.0, 0.0]
            } else {
                [6.0_f32, 1.5, 0.0]
            };
            let half = if bar.position[0] < 4.5 {
                [1.2_f32, 0.2, 0.5]
            } else {
                [0.2_f32, 1.5, 0.5]
            };
            for axis in 0..3 {
                assert!(
                    (bar.position[axis] - center[axis]).abs() + bar.half_extents[axis]
                        <= half[axis] + 1e-5
                );
            }
        }
    }

    #[test]
    fn prototype_bounce_pad_is_visually_distinct() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.load_example("prototype-level", now).unwrap();
        let poses = scene.poses().unwrap();
        let first_platform = scene.simulation.scenario().boxes.len();
        let pad_index = first_platform + 2;
        assert_eq!(
            poses[pad_index].color,
            Some(crate::render::BOUNCE_PAD_COLOR)
        );
        assert_eq!(
            poses[first_platform].color,
            Some(crate::render::PLATFORM_COLOR)
        );
    }

    #[test]
    fn file_load_is_transactional_preserves_pause_and_restarts_last_valid_document() {
        let now = Instant::now();
        let path = Path::new("scene.json");
        let mut scene = PhysicalScene::new().unwrap();
        scene.set_paused(true, now);
        let document = flex_scene::parse(flex_scene::EXAMPLES[4].source.as_bytes()).unwrap();
        assert!(scene.load_file_result(path, Ok(document.clone()), now));
        assert!(scene.is_paused());
        assert!(scene.active_scene_example.is_none());
        assert_eq!(scene.simulation.joint_ids().count(), 2);
        let ids = scene.ids.clone();
        let initial = scene.simulation.scenario().clone();
        let errors = flex_scene::parse(br#"{"format":"flex-scene","version":2}"#).unwrap_err();
        assert!(!scene.load_file_result(
            path,
            Err(crate::scene_file::ErrorReport::scene(path, errors)),
            now,
        ));
        let oversized = flex_scene::parse(
            &serde_json::to_vec(&serde_json::json!({
                "format": "flex-scene", "version": 1,
                "bodies": (0..65).map(|i| serde_json::json!({"id": format!("box{i}")})).collect::<Vec<_>>()
            })).unwrap(),
        ).unwrap();
        assert!(!scene.load_file_result(path, Ok(oversized), now));
        assert_eq!(scene.ids, ids);
        assert_eq!(scene.simulation.scenario(), &initial);
        assert_eq!(scene.active_scene_document.as_ref(), Some(&document));
        let report: serde_json::Value =
            serde_json::from_str(scene.scene_error_report.as_ref().unwrap()).unwrap();
        assert_eq!(report["errors"][0]["code"], "limit_exceeded");
        assert_eq!(report["errors"][0]["path"], "/bodies");
        assert!(
            scene
                .snapshot()
                .unwrap()
                .metrics
                .warnings
                .iter()
                .any(|w| w.contains("limit_exceeded"))
        );
        scene.single_step().unwrap();
        scene.add_box().unwrap();
        scene.reset(now).unwrap();
        assert!(scene.is_paused());
        assert_eq!(scene.simulation.scenario(), &initial);
        assert_eq!(scene.simulation.joint_ids().count(), 2);
        assert!(scene.scene_error_report.is_none());
        scene.set_paused(false, now);
        assert!(scene.load_file_result(path, Ok(document), now));
        assert!(!scene.is_paused());
        scene
            .apply(Command::Reset(scene.recorded.clone()), now)
            .unwrap();
        assert!(scene.active_scene_document.is_none());
    }

    #[test]
    fn example_switch_and_restart_preserve_pause_geometry_joints_and_reject_stale_ids() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.set_paused(true, now);
        let old_id = scene.ids[0].0;
        scene
            .apply(Command::LoadSceneExample("two-link-chain".into()), now)
            .unwrap();
        assert!(scene.is_paused());
        assert_eq!(scene.simulation.joint_ids().count(), 2);
        assert_eq!(scene.poses().unwrap()[0].half_extents, [0.5, 0.1, 0.1]);
        assert!(
            scene
                .apply(
                    Command::SetBodyLocks {
                        body: old_id,
                        locks: BodyLocks::default(),
                    },
                    now
                )
                .is_err()
        );
        let poses = |scene: &PhysicalScene| {
            scene
                .poses()
                .unwrap()
                .into_iter()
                .map(|pose| (pose.position, pose.rotation, pose.half_extents))
                .collect::<Vec<_>>()
        };
        let initial = poses(&scene);
        scene.single_step().unwrap();
        scene.add_box().unwrap();
        scene.reset(now).unwrap();
        assert_eq!(poses(&scene), initial);
        assert_eq!(scene.simulation.joint_ids().count(), 2);
        assert_eq!(scene.physics_clock().0, 0);
        assert!(scene.is_paused());
        let active = scene.active_scene_example.clone();
        assert!(
            scene
                .apply(Command::LoadSceneExample("unknown".into()), now)
                .is_err()
        );
        assert_eq!(scene.active_scene_example, active);
        assert_eq!(poses(&scene), initial);
        scene.set_paused(false, now);
        scene
            .apply(Command::LoadSceneExample("box-rain".into()), now)
            .unwrap();
        assert!(!scene.is_paused());
        assert_eq!(scene.poses().unwrap().len(), 48);
        assert_eq!(scene.floor_pose().half_extents, [8.0, 0.5, 2.0]);
        scene
            .apply_agent("sim_reset", serde_json::json!({}), now)
            .unwrap();
        assert_eq!(scene.active_scene_example.as_deref(), Some("box-rain"));
    }

    #[test]
    fn agent_load_scene_updates_inspector_render_and_reset_together() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        let old_id = scene.snapshot().unwrap().selected_body.unwrap().id;
        scene.set_paused(true, now);
        let loaded = scene
            .apply_agent("sim_load_scene", json!({"example": "two-link-chain"}), now)
            .unwrap();
        assert_eq!(loaded["scene"]["body_ids"], json!(["link_a", "link_b"]));
        assert_eq!(loaded["scene"]["joint_ids"], json!(["shoulder", "elbow"]));
        assert_eq!(loaded["scene"]["joint_count"], 2);
        assert_eq!(scene.simulation.joint_ids().count(), 2);
        assert!(scene.is_paused() && scene.uses_declarative_scene());
        let snapshot = scene.snapshot().unwrap();
        assert_eq!(
            snapshot.active_scene_example.as_deref(),
            Some("two-link-chain")
        );
        assert_eq!(snapshot.scenario.name, "Cadena articulada");
        let loaded_id = snapshot.selected_body.unwrap().id;
        assert_ne!(loaded_id, old_id);
        assert!(
            scene
                .apply(
                    Command::SetBodyLocks {
                        body: old_id,
                        locks: BodyLocks::default(),
                    },
                    now,
                )
                .is_err()
        );
        assert_eq!(scene.poses().unwrap()[0].half_extents, [0.5, 0.1, 0.1]);
        let initial = scene.apply_agent("sim_state", json!({}), now).unwrap();
        scene
            .apply_agent("sim_step", json!({"steps": 60}), now)
            .unwrap();
        scene
            .apply_agent("sim_add_box", json!({"center": [6, 8, 0]}), now)
            .unwrap();
        scene.apply_agent("sim_reset", json!({}), now).unwrap();
        assert_eq!(
            scene.apply_agent("sim_state", json!({}), now).unwrap(),
            initial
        );
        assert_eq!(scene.simulation.joint_ids().count(), 2);
        assert!(scene.is_paused());
        assert_ne!(
            scene.snapshot().unwrap().selected_body.unwrap().id,
            loaded_id
        );
        assert_eq!(
            scene.active_scene_example.as_deref(),
            Some("two-link-chain")
        );

        scene
            .apply_agent("sim_create", json!({"boxes": []}), now)
            .unwrap();
        scene.apply_agent("sim_reset", json!({}), now).unwrap();
        assert_eq!(scene.simulation.joint_ids().count(), 0);
        assert!(scene.active_scene_document.is_none());
        assert!(scene.active_scene_example.is_none());
        assert!(!scene.uses_declarative_scene());
        assert!(scene.is_paused());

        let empty = scene
            .apply_agent(
                "sim_load_scene",
                json!({"scene": {"format": "flex-scene", "version": 1}}),
                now,
            )
            .unwrap();
        assert_eq!(empty["scene"]["body_ids"], json!([]));
        assert_eq!(empty["scene"]["joint_ids"], json!([]));
        assert!(empty["scene"]["name"].is_null());
        assert!(scene.snapshot().unwrap().selected_body.is_none());
        assert!(scene.uses_declarative_scene() && scene.is_paused());
        scene.apply_agent("sim_reset", json!({}), now).unwrap();
        assert_eq!(scene.simulation.box_ids().count(), 0);
    }

    #[test]
    fn agent_document_load_is_atomic_and_restores_gameplay_and_clock() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.set_paused(true, now);
        let document: serde_json::Value = serde_json::from_str(
            flex_scene::EXAMPLES
                .iter()
                .find(|example| example.id == "prototype-level")
                .unwrap()
                .source,
        )
        .unwrap();
        let loaded = scene
            .apply_agent("sim_load_scene", json!({"scene": document}), now)
            .unwrap();
        assert_eq!(loaded["scene"]["name"], "prototype-level");
        assert!(scene.active_scene_example.is_none());
        assert!(scene.uses_declarative_scene());
        assert_eq!(scene.gameplay_outcome(), Some(flex_scene::Outcome::Playing));
        assert_eq!(scene.poses().unwrap().len(), 6);
        scene
            .apply_agent("sim_control", json!({"move_x": 1, "jump": false}), now)
            .unwrap();
        let before = scene.apply_agent("sim_state", json!({}), now).unwrap();
        let ids = scene.ids.clone();
        let active = scene.active_scene_document.clone();
        let name = scene.recorded.name.clone();

        let bodies: Vec<_> = (0..65).map(|i| json!({"id": format!("box{i}")})).collect();
        for (arguments, code) in [
            (
                json!({"scene": {"format": "flex-scene", "version": 2}}),
                "invalid_scene",
            ),
            (
                json!({"scene": {"format": "flex-scene", "version": 1, "bodies": bodies}}),
                "limit_exceeded",
            ),
            (
                json!({"scene": {
                    "format": "flex-scene", "version": 1, "platforms": vec![json!({}); 65]
                }}),
                "limit_exceeded",
            ),
        ] {
            assert_eq!(
                scene
                    .apply_agent("sim_load_scene", arguments, now)
                    .unwrap_err()
                    .code,
                code
            );
            assert_eq!(
                scene.apply_agent("sim_state", json!({}), now).unwrap(),
                before
            );
            assert_eq!(scene.ids, ids);
            assert_eq!(scene.active_scene_document, active);
            assert_eq!(scene.recorded.name, name);
            assert_eq!(scene.player_input.move_x, 1.0);
            assert_eq!(scene.gameplay_outcome(), Some(flex_scene::Outcome::Playing));
            assert!(scene.is_paused());
        }

        let next_id = scene.next_id;
        scene.next_id = u64::MAX;
        let error = scene
            .apply_agent("sim_load_scene", json!({"example": "two-link-chain"}), now)
            .unwrap_err();
        assert_eq!(error.code, "limit_exceeded");
        assert_eq!(
            scene.apply_agent("sim_state", json!({}), now).unwrap(),
            before
        );
        assert_eq!(scene.ids, ids);
        assert_eq!(scene.active_scene_document, active);
        scene.next_id = next_id;

        scene.set_paused(false, now);
        let replacement_time = now + Duration::from_millis(5);
        scene
            .apply_agent(
                "sim_load_scene",
                json!({"example": "two-link-chain"}),
                replacement_time,
            )
            .unwrap();
        assert!(!scene.is_paused());
        assert_eq!(scene.last_tick, Some(replacement_time));
        assert_eq!(scene.player_input, ControlInput::default());
        assert_eq!(scene.gameplay_outcome(), None);
        scene
            .advance(replacement_time + Duration::from_millis(17))
            .unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 1);
    }

    #[test]
    fn agent_load_scene_retains_inline_meshes_for_render_and_reset() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.set_paused(true, now);
        let pyramid = json!({
            "positions": [[-0.5, -0.5, -0.5], [0.5, -0.5, -0.5],
                          [0.5, -0.5, 0.5], [-0.5, -0.5, 0.5], [0, 0.5, 0]],
            "triangles": [[0, 1, 2], [0, 2, 3], [3, 2, 4], [2, 1, 4], [1, 0, 4], [0, 3, 4]]
        });
        let mut shape = pyramid.clone();
        shape["type"] = json!("mesh");
        let mut ground = pyramid;
        ground["id"] = json!("ground");
        ground["center"] = json!([4, 0.5, 0]);
        let loaded = scene
            .apply_agent(
                "sim_load_scene",
                json!({"scene": {
                    "format": "flex-scene", "version": 1,
                    "bodies": [{"id": "pyramid", "center": [0, 1.5, 0], "shape": shape}],
                    "meshes": [ground],
                    "joints": [{"id": "pivot", "kind": "spherical", "body1": "world",
                                "body2": "pyramid", "anchor1": [0, 1.5, 0]}]
                }}),
                now,
            )
            .unwrap();
        assert_eq!(loaded["scene"]["joint_ids"], json!(["pivot"]));
        let poses = scene.poses().unwrap();
        assert_eq!(poses.len(), 2);
        assert_eq!(poses[0].mesh.as_ref().unwrap().triangles.len(), 6);
        assert_eq!(poses[1].mesh.as_ref().unwrap().triangles.len(), 6);
        assert_eq!(poses[1].position, [4.0, 0.5, 0.0]);
        assert_eq!(scene.simulation.joint_ids().count(), 1);
        scene.apply_agent("sim_reset", json!({}), now).unwrap();
        assert_eq!(scene.simulation.joint_ids().count(), 1);
        assert_eq!(
            scene.poses().unwrap()[0]
                .mesh
                .as_ref()
                .unwrap()
                .triangles
                .len(),
            6
        );
        assert_eq!(
            scene.poses().unwrap()[1]
                .mesh
                .as_ref()
                .unwrap()
                .triangles
                .len(),
            6
        );
    }

    #[test]
    fn live_fault_is_reported_and_recoverable_without_replacing_the_host() {
        use serde_json::json;
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene
            .apply_agent("sim_pause", json!({"paused": true}), now)
            .unwrap();
        scene
            .apply_agent(
                "sim_add_box",
                json!({"center": [4, 5, 0], "angular_velocity_z": f32::MAX}),
                now,
            )
            .unwrap();
        let error = scene
            .apply_agent("sim_step", json!({"steps": 4}), now)
            .unwrap_err();
        assert_eq!(error.code, "invalid_state");
        assert!(scene.has_fault() && scene.is_paused());
        assert_eq!(
            scene
                .apply_agent("sim_pause", json!({"paused": false}), now)
                .unwrap_err()
                .code,
            "invalid_state"
        );
        scene.apply_agent("sim_reset", json!({}), now).unwrap();
        assert!(!scene.has_fault());
        scene
            .apply_agent("sim_step", json!({"steps": 1}), now)
            .unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 1);
        assert!(scene.poses().is_ok());
        scene
            .apply_agent(
                "sim_add_box",
                json!({"center": [4, 5, 0], "angular_velocity_z": f32::MAX}),
                now,
            )
            .unwrap();
        assert_eq!(
            scene
                .apply_agent("sim_step", json!({"steps": 4}), now)
                .unwrap_err()
                .code,
            "invalid_state"
        );
        scene
            .apply_agent("sim_load_scene", json!({"example": "two-link-chain"}), now)
            .unwrap();
        assert!(scene.is_paused() && !scene.has_fault());
        assert_eq!(scene.simulation.joint_ids().count(), 2);
    }

    #[test]
    fn live_steps_render_the_current_pose_when_paused_and_after_resume() {
        use serde_json::json;
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene
            .apply_agent("sim_pause", json!({"paused": true}), now)
            .unwrap();
        scene
            .apply_agent("sim_step", json!({"steps": 2}), now)
            .unwrap();
        let pose = scene.simulation.box_state(scene.ids[0].1).unwrap().pose;

        scene.advance(now).unwrap();
        assert_eq!(scene.poses().unwrap()[0].position, pose.translation);

        scene
            .apply_agent("sim_pause", json!({"paused": false}), now)
            .unwrap();
        scene.advance(now + Duration::from_millis(1)).unwrap();
        assert_eq!(scene.poses().unwrap()[0].position, pose.translation);
    }

    #[test]
    fn live_mutations_preserve_elapsed_running_time() {
        use serde_json::json;
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.resume_clock(now);
        scene
            .apply_agent(
                "sim_configure",
                json!({"gravity": [0.0, -2.0, 0.0]}),
                now + Duration::from_millis(5),
            )
            .unwrap();
        scene
            .apply_agent(
                "sim_set_box_properties",
                json!({"id": 0, "ccd": true}),
                now + Duration::from_millis(10),
            )
            .unwrap();
        scene
            .apply_agent(
                "sim_pause",
                json!({"paused": false}),
                now + Duration::from_millis(15),
            )
            .unwrap();

        scene.advance(now + Duration::from_millis(20)).unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 1);
    }

    #[test]
    fn agent_commands_update_render_and_inspector_at_the_same_boundary() {
        use serde_json::json;
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.resume_clock(now);
        let old_id = scene.snapshot().unwrap().selected_body.unwrap().id;
        scene
            .apply_agent("sim_pause", json!({"paused": true}), now)
            .unwrap();
        scene
            .apply_agent(
                "sim_create",
                json!({
                    "seed": 44, "gravity": [0, -2, 0], "solver_iterations": 12,
                    "floor_half_extents": [8, 0.75, 4],
                    "boxes": [{"center": [3, 5, 0], "half_extents": [1, 0.25, 0.5]}, {"center": [-3, 5, 0]}]
                }),
                now,
            )
            .unwrap();
        let snapshot = scene.snapshot().unwrap();
        assert!(snapshot.paused);
        assert_eq!(snapshot.scenario.seed, 44);
        assert_eq!(snapshot.parameters.gravity, [0.0, -2.0, 0.0]);
        assert_eq!(snapshot.parameters.solver_iterations, 12);
        assert_ne!(snapshot.selected_body.unwrap().id, old_id);
        assert!(
            scene
                .apply(
                    Command::SetBodyLocks {
                        body: old_id,
                        locks: BodyLocks::default()
                    },
                    now
                )
                .is_err()
        );
        assert_eq!(scene.poses().unwrap().len(), 2);
        assert_eq!(scene.poses().unwrap()[0].half_extents, [1.0, 0.25, 0.5]);
        assert_eq!(scene.floor_pose().half_extents, [8.0, 0.75, 4.0]);
        assert_eq!(scene.floor_pose().position[1], -0.75);
        scene.set_measurement(true);
        scene
            .apply_agent("sim_step", json!({"steps": 2}), now)
            .unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 2);
        let pose = scene.simulation.box_state(scene.ids[0].1).unwrap().pose;
        assert_eq!(scene.poses().unwrap()[0].position, pose.translation);
        assert_eq!(scene.take_measurement_samples()[0].steps, 2);
        scene
            .apply_agent("sim_add_box", json!({"center": [0, 8, 0]}), now)
            .unwrap();
        assert_eq!(scene.ids.len(), 3);
        scene
            .apply_agent("sim_set_box_properties", json!({"id": 2, "ccd": true}), now)
            .unwrap();
        assert!(scene.simulation.box_properties(scene.ids[2].1).unwrap().ccd);
        scene.apply_agent("sim_reset", json!({}), now).unwrap();
        assert_eq!(scene.ids.len(), 2);
        assert_eq!(scene.poses().unwrap()[0].position, [3.0, 5.0, 0.0]);
        assert_eq!(
            scene
                .apply_agent(
                    "sim_set_box_properties",
                    json!({"id": 2, "friction": 1}),
                    now
                )
                .unwrap_err()
                .code,
            "unknown_box"
        );
        scene.advance(now + Duration::from_secs(10)).unwrap();
        assert_eq!(
            scene.simulation.diagnostics().steps,
            0,
            "paused wall time must not accumulate"
        );
    }

    #[test]
    fn joint_debug_lines_show_actual_anchors() {
        let mut lines = Vec::new();
        joint_lines(
            &mut lines,
            flex_physics::DebugJoint {
                anchor1: [1.0, 2.0, 3.0],
                anchor2: [4.0, 5.0, 6.0],
            },
        );
        assert_eq!(lines.len(), 7);
        assert_eq!(lines[6].start, [1.0, 2.0, 3.0]);
        assert_eq!(lines[6].end, [4.0, 5.0, 6.0]);

        let mut scene = PhysicalScene::new().unwrap();
        scene.debug.joints = true;
        assert!(scene.debug_lines().unwrap().is_empty());
    }

    #[test]
    fn pacing_is_opt_in_and_does_not_change_physics() {
        let start = Instant::now();
        let mut baseline = PhysicalScene::new().unwrap();
        let mut measured = PhysicalScene::new().unwrap();
        for scene in [&mut baseline, &mut measured] {
            scene.resume_clock(start);
            scene
                .advance(start + Duration::from_secs_f64(STEP_SECONDS * 1.5))
                .unwrap();
        }
        assert!(measured.take_measurement_samples().is_empty());
        measured.set_measurement(true);
        for scene in [&mut baseline, &mut measured] {
            let now = start + Duration::from_secs_f64(STEP_SECONDS * 3.0);
            scene.advance(now).unwrap();
            scene.set_paused(true, now);
            scene.single_step().unwrap();
        }
        let samples = measured.take_measurement_samples();
        assert_eq!(samples.len(), 2);
        assert!(!samples[0].manual && samples[0].steps > 0);
        assert!(samples[1].manual && samples[1].steps == 1);
        assert_eq!(
            baseline.poses().unwrap()[0].position,
            measured.poses().unwrap()[0].position
        );
        assert_eq!(
            baseline.simulation.diagnostics().steps,
            measured.simulation.diagnostics().steps
        );
        measured.set_measurement(false);
        measured.single_step().unwrap();
        assert!(measured.take_measurement_samples().is_empty());
    }

    #[test]
    fn pause_step_reset_and_resume_do_not_accumulate_paused_time() {
        let start = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.resume_clock(start);
        scene
            .advance(start + Duration::from_secs_f64(1.5 * STEP_SECONDS))
            .unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 1);
        let interpolated = scene.poses().unwrap()[0].position[1];
        let state = scene
            .simulation
            .box_state(scene.simulation.box_ids().next().unwrap())
            .unwrap();
        assert!(
            interpolated < state.previous_pose.translation[1]
                && interpolated > state.pose.translation[1]
        );

        scene.set_paused(true, start + Duration::from_secs_f64(1.5 * STEP_SECONDS));
        scene.advance(start + Duration::from_secs(30)).unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 1);
        scene.single_step().unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 2);
        let state = scene
            .simulation
            .box_state(scene.simulation.box_ids().next().unwrap())
            .unwrap();
        assert_eq!(scene.poses().unwrap()[0].position, state.pose.translation);
        assert!(scene.add_box().unwrap());
        assert_eq!(scene.poses().unwrap().len(), 2);
        scene.reset(start + Duration::from_secs(30)).unwrap();
        assert!(scene.is_paused());
        assert_eq!(scene.poses().unwrap().len(), 1);
        scene.set_paused(false, start + Duration::from_secs(40));
        scene
            .advance(start + Duration::from_secs(40) + Duration::from_secs_f64(STEP_SECONDS * 1.1))
            .unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 1);
    }

    #[test]
    fn hidden_time_is_not_simulated_and_single_step_requires_pause() {
        let start = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.resume_clock(start);
        assert!(scene.single_step().is_err());
        assert_eq!(scene.simulation.diagnostics().steps, 0);
        scene.suspend_clock();
        scene.resume_clock(start + Duration::from_secs(50));
        scene.advance(start + Duration::from_secs(50)).unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 0);
    }

    #[test]
    fn rotation_interpolates_and_reset_preserves_running_state() {
        let start = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.simulation = Simulation::new(Scenario {
            boxes: vec![BoxSpec {
                angular_velocity_z: 1.0,
                ..BoxSpec::default()
            }],
            ..Scenario::default()
        })
        .unwrap();
        scene.resume_clock(start);
        scene
            .advance(start + Duration::from_secs_f64(1.5 * STEP_SECONDS))
            .unwrap();
        let id = scene.simulation.box_ids().next().unwrap();
        let state = scene.simulation.box_state(id).unwrap();
        let rotation = scene.poses().unwrap()[0].rotation;
        assert!(rotation[2] > state.previous_pose.rotation[2]);
        assert!(rotation[2] < state.pose.rotation[2]);
        assert!((rotation.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-5);

        scene.reset(start + Duration::from_secs(40)).unwrap();
        assert!(!scene.is_paused());
        scene.advance(start + Duration::from_secs(40)).unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 0);
    }

    #[test]
    fn ordered_commands_apply_parameters_and_new_body_locks() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        let mut parameters = scene.parameters.clone();
        parameters.gravity = [1.0, -3.0, 0.0];
        parameters.timestep_seconds = 0.02;
        parameters.friction = 0.8;
        parameters.restitution = 0.3;
        parameters.linear_damping = 0.4;
        parameters.ccd = true;
        parameters.solver_iterations = 12;
        parameters.body_locks.translation = [true, false, false];
        scene
            .apply(Command::SetParameters(parameters.clone()), now)
            .unwrap();
        scene.apply(Command::SetPaused(true), now).unwrap();
        scene.apply(Command::Step, now).unwrap();
        scene.apply(Command::AddBody, now).unwrap();
        assert_eq!(scene.simulation.diagnostics().steps, 1);
        assert_eq!(scene.simulation.gravity(), parameters.gravity);
        assert_eq!(scene.simulation.solver_iterations(), 12);
        assert_eq!(scene.simulation.floor_state().properties.friction, 0.8);
        let ids: Vec<_> = scene.simulation.box_ids().collect();
        for id in &ids {
            let props = scene.simulation.box_properties(*id).unwrap();
            assert_eq!(props.friction, 0.8);
            assert_eq!(props.linear_damping, 0.4);
            assert!(props.ccd);
        }
        assert_eq!(
            scene.simulation.box_locks(ids[0]).unwrap(),
            AxisLocks::default()
        );
        assert_eq!(
            scene.simulation.box_locks(ids[1]).unwrap(),
            to_physics_locks(parameters.body_locks)
        );
    }

    #[test]
    fn invalid_commands_leave_the_world_unchanged_and_minimum_timestep_works() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        let before = scene.simulation.diagnostics();
        let mut invalid = scene.parameters.clone();
        invalid.gravity[0] = f32::NAN;
        assert!(scene.apply(Command::SetParameters(invalid), now).is_err());
        assert_eq!(scene.simulation.diagnostics(), before);
        assert!(scene.apply(Command::Step, now).is_err());
        let mut minimum = scene.parameters.clone();
        minimum.timestep_seconds = flex_tools::MIN_STEP_SECONDS;
        scene.apply(Command::SetParameters(minimum), now).unwrap();
        assert_eq!(
            scene.simulation.timestep_seconds(),
            flex_physics::MIN_STEP_SECONDS
        );
    }

    #[test]
    fn profiling_is_opt_in_and_clears_measurements_when_disabled() {
        let start = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.resume_clock(start);
        scene
            .advance(start + Duration::from_secs_f64(STEP_SECONDS * 1.1))
            .unwrap();
        assert!(scene.physics_step_seconds.is_none());
        assert!(scene.debug_lines().unwrap().is_empty());

        scene.set_profiling(true);
        scene
            .advance(start + Duration::from_secs_f64(STEP_SECONDS * 2.2))
            .unwrap();
        assert!(scene.physics_step_seconds.is_some());
        scene.set_timings(Some(0.1), Some(0.05));
        scene.set_profiling(false);
        assert!(scene.physics_step_seconds.is_none());
        assert!(scene.frame_seconds.is_none());
        assert!(scene.rendering_seconds.is_none());
    }

    #[test]
    fn recording_reconstructs_deterministically_and_rejects_stale_ids() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.set_paused(true, now);
        let old_id = scene.snapshot().unwrap().selected_body.unwrap().id;
        let mut recording = scene.recorded.clone();
        recording.name = "Prueba".into();
        recording.seed = 42;
        recording.parameters.gravity = [0.0, -5.0, 0.0];
        recording.parameters.body_locks.translation = [true, false, true];
        scene
            .apply(Command::RecordScenario(recording.clone()), now)
            .unwrap();
        scene.apply(Command::AddBody, now).unwrap();
        scene.reset(now).unwrap();
        assert!(scene.is_paused());
        assert_eq!(scene.simulation.scenario().seed, 42);
        assert_eq!(scene.poses().unwrap().len(), 1);
        assert!(
            scene
                .apply(
                    Command::SetBodyLocks {
                        body: old_id,
                        locks: BodyLocks::default()
                    },
                    now
                )
                .is_err()
        );
        scene.simulation.advance_steps(100).unwrap();
        let first = scene
            .simulation
            .box_state(scene.simulation.box_ids().next().unwrap())
            .unwrap()
            .pose;
        scene.apply(Command::Reset(recording), now).unwrap();
        scene.simulation.advance_steps(100).unwrap();
        let second = scene
            .simulation
            .box_state(scene.simulation.box_ids().next().unwrap())
            .unwrap()
            .pose;
        assert_eq!(first, second);
    }

    #[test]
    fn disk_recordings_round_trip_across_scenes_without_overwriting() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.recordings_dir = root.clone();
        let mut a = scene.recorded.clone();
        a.name = "../Caja/Ñ".into();
        a.seed = u64::MAX;
        a.parameters.gravity = [1.0, -4.0, 0.5];
        a.parameters.body_locks.rotation = [true, false, true];
        scene.apply(Command::SaveScenario(a.clone()), now).unwrap();
        let mut b = a.clone();
        b.name = "../caja/ñ".into();
        b.seed = 123;
        scene.apply(Command::SaveScenario(b.clone()), now).unwrap();
        let mut duplicate = a.clone();
        duplicate.seed = 17;
        assert!(scene.apply(Command::SaveScenario(duplicate), now).is_err());
        let parent = scenario_path(&root, &a.name)
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        assert_eq!(fs::read_dir(parent).unwrap().count(), 1);
        assert_eq!(load_scenario(&root, &a.name).unwrap(), a);
        assert_eq!(load_scenario(&root, &b.name).unwrap(), b);
        assert!(scenario_path(&root, &a.name).unwrap().starts_with(&root));

        let mut restored = PhysicalScene::new().unwrap();
        restored.recordings_dir = root.clone();
        restored.set_paused(true, now);
        let old_id = restored.snapshot().unwrap().selected_body.unwrap().id;
        restored
            .apply(Command::LoadScenario(a.name.clone()), now)
            .unwrap();
        assert!(restored.is_paused());
        assert_eq!(restored.recorded, a);
        assert_eq!(restored.parameters, a.parameters);
        assert_eq!(restored.simulation.scenario().seed, u64::MAX);
        assert!(
            restored
                .apply(
                    Command::SetBodyLocks {
                        body: old_id,
                        locks: BodyLocks::default()
                    },
                    now
                )
                .is_err()
        );
        restored.simulation.advance_steps(100).unwrap();
        let first = restored
            .simulation
            .box_state(restored.simulation.box_ids().next().unwrap())
            .unwrap()
            .pose;
        restored
            .apply(Command::LoadScenario(a.name.clone()), now)
            .unwrap();
        restored.simulation.advance_steps(100).unwrap();
        assert_eq!(
            first,
            restored
                .simulation
                .box_state(restored.simulation.box_ids().next().unwrap())
                .unwrap()
                .pose
        );
    }

    #[test]
    fn invalid_disk_recordings_and_io_errors_leave_scene_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.recordings_dir = root.clone();
        let before = scene.snapshot().unwrap();
        let name = "bad";
        assert!(
            scene
                .apply(Command::LoadScenario(name.into()), now)
                .is_err()
        );
        let path = scenario_path(&root, name).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for data in [
            "{",
            r#"{"version":2,"scenario":{}}"#,
            r#"{"version":1,"scenario":{"name":"bad","seed":1,"parameters":{"gravity":[0,0,0],"timestep_seconds":0,"linear_damping":0,"angular_damping":0,"restitution":0,"friction":0,"ccd":false,"solver_iterations":4,"body_locks":{"translation":[false,false,false],"rotation":[false,false,false]}}}}"#,
        ] {
            fs::write(&path, data).unwrap();
            assert!(
                scene
                    .apply(Command::LoadScenario(name.into()), now)
                    .is_err()
            );
            assert_eq!(scene.snapshot().unwrap(), before);
        }
        let valid = ScenarioFile {
            version: 1,
            scenario: flex_tools::Scenario {
                name: name.into(),
                ..scene.recorded.clone()
            },
        };
        let mut json = serde_json::to_value(valid).unwrap();
        json["version"] = 2.into();
        fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        assert!(
            scene
                .apply(Command::LoadScenario(name.into()), now)
                .unwrap_err()
                .contains("Versión")
        );
        json["version"] = 1.into();
        json["scenario"]["name"] = "other".into();
        fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        assert!(
            scene
                .apply(Command::LoadScenario(name.into()), now)
                .unwrap_err()
                .contains("no coincide")
        );
        fs::write(&path, vec![b' '; 65_537]).unwrap();
        assert!(
            scene
                .apply(Command::LoadScenario(name.into()), now)
                .unwrap_err()
                .contains("demasiado grande")
        );
        assert_eq!(scene.snapshot().unwrap(), before);
        let mut invalid = scene.recorded.clone();
        invalid.parameters.friction = -1.0;
        assert!(scene.apply(Command::SaveScenario(invalid), now).is_err());
        scene.recordings_dir = path;
        assert!(
            scene
                .apply(Command::SaveScenario(scene.recorded.clone()), now)
                .is_err()
        );
        assert_eq!(scene.snapshot().unwrap(), before);
    }

    #[test]
    fn debug_draw_reads_real_state_without_mutating_simulation() {
        let now = Instant::now();
        let mut scene = PhysicalScene::new().unwrap();
        scene.simulation.advance_steps(120).unwrap();
        let before = scene.simulation.diagnostics();
        assert!(!scene.simulation.debug_contacts().is_empty());
        scene
            .apply(
                Command::SetDebugDraw(DebugDraw {
                    colliders: true,
                    joints: true,
                    contacts: true,
                    sleeping: true,
                    velocities: true,
                    centers_of_mass: true,
                }),
                now,
            )
            .unwrap();
        let lines = scene.debug_lines().unwrap();
        assert!(lines.len() > 24);
        let contact = scene.simulation.debug_contacts()[0];
        assert!(
            lines
                .iter()
                .any(|line| line.start == contact.point1 || line.end == contact.point1)
        );
        assert_eq!(scene.simulation.diagnostics(), before);
        assert!(
            scene
                .snapshot()
                .unwrap()
                .metrics
                .warnings
                .iter()
                .any(|w| w.contains("Sin joints"))
        );
    }

    #[test]
    fn center_of_mass_frame_follows_body_orientation() {
        let mut scene = PhysicalScene::new().unwrap();
        scene.simulation = Simulation::new(Scenario {
            boxes: vec![BoxSpec {
                angle_z: std::f32::consts::FRAC_PI_2,
                ..BoxSpec::default()
            }],
            ..Scenario::default()
        })
        .unwrap();
        scene.debug.centers_of_mass = true;
        let lines = scene.debug_lines().unwrap();
        assert_eq!(lines.len(), 3);
        let direction = Vec3::from_array(lines[0].end) - Vec3::from_array(lines[0].start);
        assert!(direction.x.abs() < 1e-5);
        assert!((direction.y - 0.3).abs() < 1e-5);
    }

    fn example_scene(file: &str) -> PhysicalScene {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("schemas/examples")
            .join(file);
        let (_, parsed) = crate::scene_file::SceneFile::open(path.clone(), Instant::now());
        let mut scene = PhysicalScene::new().unwrap();
        assert!(scene.load_file_result(&path, parsed, Instant::now()));
        scene.set_paused(true, Instant::now());
        scene
    }

    fn balance_scene() -> PhysicalScene {
        let mut scene = example_scene("balance-damper.scene.json");
        scene
            .enable_plugins(vec![Box::new(crate::balance_damper_demo())])
            .unwrap();
        scene
    }

    fn body_poses(scene: &PhysicalScene) -> Vec<flex_physics::Pose> {
        scene
            .simulation
            .box_ids()
            .map(|id| scene.simulation.box_state(id).unwrap().pose)
            .collect()
    }

    #[test]
    fn balance_damper_demo_saves_only_the_damped_box_and_survives_reset() {
        use crate::balance_damper::{STEPS, critical_tilt, tilt_z};
        let mut fresh = balance_scene();
        for _ in 0..STEPS {
            fresh.single_step().unwrap();
        }
        let tilts: Vec<f32> = body_poses(&fresh)
            .iter()
            .map(|pose| tilt_z(pose.rotation).abs())
            .collect();
        assert!(tilts[0] < critical_tilt(), "damped box toppled: {tilts:?}");
        assert!(tilts[1] > critical_tilt(), "baseline stayed up: {tilts:?}");

        // Reset after the damper engaged mid-tip must replay the same run.
        let mut reset = balance_scene();
        for _ in 0..40 {
            reset.single_step().unwrap();
        }
        reset.reset(Instant::now()).unwrap();
        for _ in 0..STEPS {
            reset.single_step().unwrap();
        }
        assert_eq!(body_poses(&reset), body_poses(&fresh));
    }

    #[test]
    fn trace_replay_follows_steps_without_touching_physics() {
        let trace = r#"{"format":"flex-trace","version":1,"frames":[
            {"boxes":[{"center":[0,3,0],"half_extents":[0.1,0.1,0.1],"color":[1,0,0,1]}]},
            {"lines":[{"color":[1,1,1,1],"segments":[[0,0,0,1,1,0]]}]}
        ]}"#;
        let mut plain = example_scene("default.scene.json");
        let mut traced = example_scene("default.scene.json");
        traced.set_trace(crate::trace::Trace::parse(trace.as_bytes()).unwrap());
        let base_lines = plain.debug_lines().unwrap().len();
        assert_eq!(
            traced.poses().unwrap().len(),
            plain.poses().unwrap().len() + 1
        );
        assert_eq!(traced.debug_lines().unwrap().len(), base_lines);
        for _ in 0..30 {
            plain.single_step().unwrap();
            traced.single_step().unwrap();
        }
        assert_eq!(traced.poses().unwrap().len(), plain.poses().unwrap().len());
        assert_eq!(traced.debug_lines().unwrap().len(), base_lines + 1);
        assert_eq!(body_poses(&traced), body_poses(&plain));
        traced.reset(Instant::now()).unwrap();
        assert_eq!(
            traced.poses().unwrap().len(),
            plain.poses().unwrap().len() + 1
        );
    }
}
