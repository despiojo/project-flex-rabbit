//! Optional, engine-independent egui inspector.
//!
//! The host constructs an [`EngineSnapshot`] at a frame boundary, passes it to
//! [`ToolsUi::capture`], and feeds the resulting actions to [`commands_for`].
//! Only the host applies the returned commands, in order, at its own safe
//! boundary. The UI never holds or mutates a simulation reference. It starts
//! disabled; enable it explicitly with [`ToolsUi::set_enabled`].
//!
//! Timing values are seconds, gravity is in world units/s², and damping and
//! friction are non-negative. Restitution is in 0..=1, timestep in
//! 0.0001..=1 seconds and solver iterations in 1..=128. These are inspector
//! limits, not guarantees that a configuration is stable. The host must also
//! check backend-specific constraints and revalidate commands against the
//! current world, especially body IDs, when applying them.
//!
//! A scenario is a name, seed and parameter configuration, not a serialized
//! world or recording of user inputs. The host owns storage, scenario lookup,
//! spawning, and deterministic reset; identical seeds alone cannot guarantee
//! cross-platform or cross-version determinism. Reset requests carry the
//! complete recorded scenario, preserve the paused state, and do not capture
//! per-body edits or user-input history. Recording requests do not reset the world.
//! Save requests carry a validated draft, while load requests carry an exact name.
//! The host reports I/O errors and defines the storage location and overwrite policy.
//! Parameter changes target the engine's uniform scenario defaults; the host
//! decides and documents how these affect existing bodies/colliders. Body
//! locks are separately addressed to the selected body.

use egui::{Context, DragValue};

/// Optional winit/wgpu adapter; enable the `integration` Cargo feature.
#[cfg(feature = "integration")]
pub mod integration;

/// Matches the engine's minimum fixed timestep, in seconds.
pub const MIN_STEP_SECONDS: f32 = 0.0001;
/// Matches the engine's maximum fixed timestep, in seconds.
pub const MAX_STEP_SECONDS: f32 = 1.0;
/// Matches the engine's maximum supported solver iterations.
pub const MAX_SOLVER_ITERATIONS: u32 = 128;

/// Uniform simulation and body/material defaults for a scenario.
#[derive(Clone, Debug, PartialEq)]
pub struct Parameters {
    pub gravity: [f32; 3],
    pub timestep_seconds: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub restitution: f32,
    pub friction: f32,
    pub ccd: bool,
    pub solver_iterations: u32,
    /// Locks applied to newly created bodies by the scenario factory.
    pub body_locks: BodyLocks,
}

impl Default for Parameters {
    fn default() -> Self {
        Self {
            gravity: [0.0, -9.81, 0.0],
            timestep_seconds: 1.0 / 60.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            restitution: 0.0,
            friction: 0.5,
            ccd: false,
            solver_iterations: 4,
            body_locks: BodyLocks::default(),
        }
    }
}

impl Parameters {
    /// Validates inspector-level constraints before any command is emitted.
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.gravity.iter().all(|v| v.is_finite()) {
            return Err("gravity must be finite");
        }
        if !self.timestep_seconds.is_finite()
            || !(MIN_STEP_SECONDS..=MAX_STEP_SECONDS).contains(&self.timestep_seconds)
        {
            return Err("timestep must be finite and between 0.0001 and 1 seconds");
        }
        if !self.linear_damping.is_finite()
            || self.linear_damping < 0.0
            || !self.angular_damping.is_finite()
            || self.angular_damping < 0.0
        {
            return Err("damping must be finite and non-negative");
        }
        if !self.restitution.is_finite() || !(0.0..=1.0).contains(&self.restitution) {
            return Err("restitution must be finite and between 0 and 1");
        }
        if !self.friction.is_finite() || self.friction < 0.0 {
            return Err("friction must be finite and non-negative");
        }
        if !(1..=MAX_SOLVER_ITERATIONS).contains(&self.solver_iterations) {
            return Err("solver iterations must be between 1 and 128");
        }
        Ok(())
    }
}

/// Translation and rotation locks on world axes X, Y, Z, respectively.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BodyLocks {
    pub translation: [bool; 3],
    pub rotation: [bool; 3],
}

/// Host-issued, stable body identity. Include a generation in this value if
/// the host reuses handles; the host must reject stale IDs when applying.
pub type BodyId = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedBody {
    pub id: BodyId,
    pub locks: BodyLocks,
}

/// Configuration sufficient for the host's named scenario factory, not a world dump.
#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    pub name: String,
    pub seed: u64,
    pub parameters: Parameters,
}

impl Scenario {
    pub fn validate(&self) -> Result<(), &'static str> {
        validate_scenario_name(&self.name)?;
        self.parameters.validate()
    }
}

/// Validate a scenario name without interpreting it as a filesystem path.
pub fn validate_scenario_name(name: &str) -> Result<(), &'static str> {
    if name.trim().is_empty() || name.len() > 128 {
        return Err("scenario name must contain 1 to 128 bytes");
    }
    Ok(())
}

/// Debug drawing requests only. Rendering the geometry is the host's responsibility.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebugDraw {
    pub colliders: bool,
    pub joints: bool,
    pub contacts: bool,
    pub sleeping: bool,
    pub velocities: bool,
    pub centers_of_mass: bool,
}

/// Missing measurements are displayed as unavailable; they must not be invented.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metrics {
    pub frame_seconds: Option<f64>,
    pub physics_step_seconds: Option<f64>,
    pub rendering_seconds: Option<f64>,
    pub bodies: usize,
    pub colliders: usize,
    pub contacts: usize,
    pub islands: usize,
    pub warnings: Vec<String>,
}

/// Host-provided catalog entry; no path lookup or world access in the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneExample {
    pub id: String,
    pub label: String,
    pub description: String,
}

/// Immutable view supplied by the host. `scenario` is the recorded parameter
/// baseline; an active example takes precedence for the restart action.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineSnapshot {
    pub paused: bool,
    pub parameters: Parameters,
    pub scenario: Scenario,
    pub selected_body: Option<SelectedBody>,
    pub debug_draw: DebugDraw,
    pub metrics: Metrics,
    pub scene_examples: Vec<SceneExample>,
    pub active_scene_example: Option<String>,
}

/// Raw UI intent. Name and seed remain text until validation, so partial edits
/// and invalid numeric input can never silently become commands.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Reset,
    LoadSceneExample(String),
    SetPaused(bool),
    Step,
    AddBody,
    SetParameters(Parameters),
    SetBodyLocks {
        body: BodyId,
        locks: BodyLocks,
    },
    SetDebugDraw(DebugDraw),
    RecordScenario {
        name: String,
        seed: String,
        parameters: Parameters,
    },
    SaveScenario {
        name: String,
        seed: String,
        parameters: Parameters,
    },
    LoadScenario {
        name: String,
    },
    ResetToScenario {
        name: String,
        seed: String,
        parameters: Parameters,
    },
}

/// Explicit requests for the host. `Step` means exactly one fixed step while
/// paused; `AddBody` uses the host's current scenario defaults.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Reset(Scenario),
    LoadSceneExample(String),
    SetPaused(bool),
    Step,
    AddBody,
    SetParameters(Parameters),
    SetBodyLocks { body: BodyId, locks: BodyLocks },
    SetDebugDraw(DebugDraw),
    RecordScenario(Scenario),
    SaveScenario(Scenario),
    LoadScenario(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejection {
    /// Zero-based index into the submitted action slice.
    pub action_index: usize,
    pub reason: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommandBatch {
    pub commands: Vec<Command>,
    pub rejected: Vec<Rejection>,
}

fn scenario(name: &str, seed: &str, parameters: &Parameters) -> Result<Scenario, &'static str> {
    let value = Scenario {
        name: name.to_owned(),
        seed: seed
            .trim()
            .parse()
            .map_err(|_| "seed must be an unsigned 64-bit integer")?,
        parameters: parameters.clone(),
    };
    value.validate()?;
    Ok(value)
}

/// Validates each action independently in submission order. A valid pause change
/// affects later step validation in the same batch. Rejected actions emit no
/// command and do not change the projected pause state.
pub fn commands_for(snapshot: &EngineSnapshot, actions: &[Action]) -> CommandBatch {
    let mut batch = CommandBatch::default();
    let mut paused = snapshot.paused;
    for (action_index, action) in actions.iter().enumerate() {
        let result = match action {
            Action::Reset if snapshot.active_scene_example.is_some() => {
                example_command(snapshot, snapshot.active_scene_example.as_deref().unwrap())
            }
            Action::Reset => snapshot
                .scenario
                .validate()
                .map(|()| Command::Reset(snapshot.scenario.clone())),
            Action::LoadSceneExample(id) => example_command(snapshot, id),
            Action::SetPaused(value) => {
                paused = *value;
                Ok(Command::SetPaused(*value))
            }
            Action::Step if paused => Ok(Command::Step),
            Action::Step => Err("single step requires a paused simulation"),
            Action::AddBody => Ok(Command::AddBody),
            Action::SetParameters(parameters) => parameters
                .validate()
                .map(|()| Command::SetParameters(parameters.clone())),
            Action::SetBodyLocks { body, locks } => {
                if snapshot
                    .selected_body
                    .as_ref()
                    .is_some_and(|selected| selected.id == *body)
                {
                    Ok(Command::SetBodyLocks {
                        body: *body,
                        locks: *locks,
                    })
                } else {
                    Err("body is not selected in this snapshot")
                }
            }
            Action::SetDebugDraw(flags) => Ok(Command::SetDebugDraw(*flags)),
            Action::RecordScenario {
                name,
                seed,
                parameters,
            } => scenario(name, seed, parameters).map(Command::RecordScenario),
            Action::SaveScenario {
                name,
                seed,
                parameters,
            } => scenario(name, seed, parameters).map(Command::SaveScenario),
            Action::LoadScenario { name } => {
                validate_scenario_name(name).map(|()| Command::LoadScenario(name.clone()))
            }
            Action::ResetToScenario {
                name,
                seed,
                parameters,
            } => scenario(name, seed, parameters).map(Command::Reset),
        };
        match result {
            Ok(command) => batch.commands.push(command),
            Err(reason) => batch.rejected.push(Rejection {
                action_index,
                reason,
            }),
        }
    }
    batch
}

fn example_command(snapshot: &EngineSnapshot, id: &str) -> Result<Command, &'static str> {
    if snapshot
        .scene_examples
        .iter()
        .any(|example| example.id == id)
    {
        Ok(Command::LoadSceneExample(id.to_owned()))
    } else {
        Err("unknown scene example")
    }
}

/// Local UI draft state only. It never contains or modifies engine objects.
#[derive(Default)]
pub struct ToolsUi {
    enabled: bool,
    scenario_draft: Option<(String, String)>,
    last_scenario: Option<Scenario>,
    rejections: Vec<Rejection>,
    example_draft: Option<String>,
}

impl ToolsUi {
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Discard locally edited scenario text and reload it on the next capture.
    pub fn clear_scenario_draft(&mut self) {
        self.scenario_draft = None;
    }

    /// Draws an inspector and captures raw actions without applying them.
    /// When disabled, it draws nothing and returns no actions. The next frame
    /// shows validation failures from the most recent non-empty capture; the
    /// host must still call [`commands_for`] and handle its result.
    pub fn capture(&mut self, ctx: &Context, snapshot: &EngineSnapshot) -> Vec<Action> {
        if !self.enabled {
            return Vec::new();
        }
        if self.last_scenario.as_ref() != Some(&snapshot.scenario) {
            self.scenario_draft = Some((
                snapshot.scenario.name.clone(),
                snapshot.scenario.seed.to_string(),
            ));
            self.last_scenario = Some(snapshot.scenario.clone());
        }
        let draft = self.scenario_draft.get_or_insert_with(|| {
            (
                snapshot.scenario.name.clone(),
                snapshot.scenario.seed.to_string(),
            )
        });
        let mut actions = Vec::new();
        egui::Window::new("Engine tools")
            .vscroll(true)
            .max_height((ctx.content_rect().height() - 16.0).max(1.0))
            .show(ctx, |ui| {
            for rejection in &self.rejections {
                ui.colored_label(
                    egui::Color32::RED,
                    format!("Input rejected: {}", rejection.reason),
                );
            }
            ui.horizontal(|ui| {
                if ui.button(if snapshot.active_scene_example.is_some() {
                    "Restart example"
                } else {
                    "Reset recorded"
                }).clicked() {
                    actions.push(Action::Reset);
                }
                if ui
                    .button(if snapshot.paused { "Resume" } else { "Pause" })
                    .clicked()
                {
                    actions.push(Action::SetPaused(!snapshot.paused));
                }
                if ui
                    .add_enabled(snapshot.paused, egui::Button::new("Step"))
                    .clicked()
                {
                    actions.push(Action::Step);
                }
                if ui.button("Add body").clicked() {
                    actions.push(Action::AddBody);
                }
            });

            if !snapshot.scene_examples.is_empty() {
                ui.separator();
                ui.heading("Declarative scenes");
                let selected = self.example_draft.get_or_insert_with(|| {
                    snapshot.active_scene_example.clone()
                        .unwrap_or_else(|| snapshot.scene_examples[0].id.clone())
                });
                egui::ComboBox::from_id_salt("scene_example")
                    .selected_text(
                        snapshot.scene_examples.iter().find(|example| example.id == *selected)
                            .map(|example| example.label.as_str()).unwrap_or("Select example")
                    )
                    .show_ui(ui, |ui| {
                        for example in &snapshot.scene_examples {
                            ui.selectable_value(selected, example.id.clone(), &example.label);
                        }
                    });
                if let Some(example) = snapshot.scene_examples.iter().find(|example| example.id == *selected) {
                    ui.label(&example.description);
                    if ui.button("Load example").clicked() {
                        actions.push(Action::LoadSceneExample(example.id.clone()));
                    }
                }
                let active = snapshot.active_scene_example.as_ref()
                    .and_then(|id| snapshot.scene_examples.iter().find(|example| &example.id == id))
                    .map(|example| example.label.as_str()).unwrap_or("None");
                ui.label(format!("Active example: {active}"));
                ui.label("Load replaces the world and preserves pause. Restart restores the original JSON, including joints.");
            }

            ui.separator();
            ui.heading("Scenario");
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut draft.0);
            });
            ui.horizontal(|ui| {
                ui.label("Seed");
                ui.text_edit_singleline(&mut draft.1);
            });
            ui.label("Record is in memory. Save uses current parameters; existing names are never overwritten.");
            ui.label("Record/Save store parameters, not the declarative world or its joints. Reset to draft uses the host's configuration factory.");
            ui.label("Load uses the exact name and resets the world, preserving pause. Files: recordings in the working directory.");
            ui.horizontal(|ui| {
                if ui.button("Record").clicked() {
                    actions.push(Action::RecordScenario {
                        name: draft.0.clone(),
                        seed: draft.1.clone(),
                        parameters: snapshot.parameters.clone(),
                    });
                }
                if ui.button("Reset to draft").clicked() {
                    actions.push(Action::ResetToScenario {
                        name: draft.0.clone(),
                        seed: draft.1.clone(),
                        parameters: snapshot.parameters.clone(),
                    });
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Save to disk").clicked() {
                    actions.push(Action::SaveScenario {
                        name: draft.0.clone(),
                        seed: draft.1.clone(),
                        parameters: snapshot.parameters.clone(),
                    });
                }
                if ui.button("Load from disk").clicked() {
                    actions.push(Action::LoadScenario { name: draft.0.clone() });
                }
            });

            ui.separator();
            ui.heading("Simulation defaults");
            let mut parameters = snapshot.parameters.clone();
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.label("Gravity X/Y/Z");
                for value in &mut parameters.gravity {
                    changed |= ui.add(DragValue::new(value).speed(0.1)).changed();
                }
            });
            changed |= number(
                ui,
                "Timestep (s, 0.0001–1)",
                &mut parameters.timestep_seconds,
                0.001,
            );
            changed |= number(ui, "Linear damping", &mut parameters.linear_damping, 0.01);
            changed |= number(ui, "Angular damping", &mut parameters.angular_damping, 0.01);
            changed |= number(ui, "Restitution", &mut parameters.restitution, 0.01);
            changed |= number(ui, "Friction", &mut parameters.friction, 0.01);
            changed |= ui.checkbox(&mut parameters.ccd, "CCD").changed();
            ui.horizontal(|ui| {
                ui.label("Solver iterations (1–128)");
                changed |= ui
                    .add(DragValue::new(&mut parameters.solver_iterations))
                    .changed();
            });
            ui.label("New body locks");
            changed |= locks_ui(ui, &mut parameters.body_locks);
            if changed {
                actions.push(Action::SetParameters(parameters));
            }

            ui.separator();
            ui.heading("Selected body locks");
            if let Some(selected) = &snapshot.selected_body {
                ui.label(format!("Body {}", selected.id));
                let mut locks = selected.locks;
                let changed = locks_ui(ui, &mut locks);
                if changed {
                    actions.push(Action::SetBodyLocks {
                        body: selected.id,
                        locks,
                    });
                }
            } else {
                ui.label("No body selected");
            }

            ui.separator();
            ui.heading("Debug rendering");
            let mut debug = snapshot.debug_draw;
            let mut changed = false;
            changed |= ui.checkbox(&mut debug.colliders, "Colliders").changed();
            changed |= ui.checkbox(&mut debug.joints, "Joints").changed();
            changed |= ui.checkbox(&mut debug.contacts, "Contacts").changed();
            changed |= ui.checkbox(&mut debug.sleeping, "Sleeping").changed();
            changed |= ui.checkbox(&mut debug.velocities, "Velocities").changed();
            changed |= ui
                .checkbox(&mut debug.centers_of_mass, "Centers of mass")
                .changed();
            if changed {
                actions.push(Action::SetDebugDraw(debug));
            }

            ui.separator();
            ui.heading("Metrics");
            timing(ui, "Frame", snapshot.metrics.frame_seconds);
            timing(ui, "Physics step", snapshot.metrics.physics_step_seconds);
            timing(ui, "Rendering", snapshot.metrics.rendering_seconds);
            ui.label(format!(
                "Bodies: {} | Colliders: {} | Contacts: {} | Islands: {}",
                snapshot.metrics.bodies,
                snapshot.metrics.colliders,
                snapshot.metrics.contacts,
                snapshot.metrics.islands
            ));
            for warning in &snapshot.metrics.warnings {
                ui.colored_label(egui::Color32::YELLOW, warning);
            }
        });
        if !actions.is_empty() {
            self.rejections = commands_for(snapshot, &actions).rejected;
        }
        actions
    }
}

fn locks_ui(ui: &mut egui::Ui, locks: &mut BodyLocks) -> bool {
    let mut changed = false;
    for (label, values) in [
        ("Translation", &mut locks.translation),
        ("Rotation", &mut locks.rotation),
    ] {
        ui.horizontal(|ui| {
            ui.label(label);
            for (axis, value) in ["X", "Y", "Z"].into_iter().zip(values) {
                changed |= ui.checkbox(value, axis).changed();
            }
        });
    }
    changed
}

fn number(ui: &mut egui::Ui, label: &str, value: &mut f32, speed: f64) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed = ui.add(DragValue::new(value).speed(speed)).changed();
    });
    changed
}

fn timing(ui: &mut egui::Ui, label: &str, seconds: Option<f64>) {
    let text = match seconds {
        Some(value) if value.is_finite() && value >= 0.0 => format!("{:.3} ms", value * 1000.0),
        Some(_) => "invalid".to_owned(),
        None => "unavailable".to_owned(),
    };
    ui.label(format!("{label}: {text}"));
}
