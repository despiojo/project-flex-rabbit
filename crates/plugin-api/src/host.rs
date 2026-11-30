use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

use flex_physics::{BoxId, PhysicsError, Simulation};

use crate::{
    API_VERSION, Capabilities, MAX_PLUGINS, Plugin, PluginCommand, PluginError, StepContext,
    WorldView, is_valid_name,
};

/// Dense registration index within one host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PluginId(usize);

impl PluginId {
    pub const fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    Manifest,
    Init,
    Step,
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Panicked { hook: Hook, message: String },
    Failed { hook: Hook, error: PluginError },
}

impl Fault {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Panicked { .. } => "plugin_panicked",
            Self::Failed { .. } => "plugin_failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginState {
    Registered,
    Active,
    Faulted(Fault),
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    InvalidName(String),
    DuplicateName(String),
    UnsupportedApiVersion {
        found: u32,
        expected: u32,
    },
    TooManyPlugins,
    ManifestPanicked(String),
    /// The operation is not valid in the current host phase.
    InvalidPhase,
    /// The simulation is faulted; recover with `Simulation::reset`.
    Physics(PhysicsError),
}

impl HostError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidName(_) => "invalid_name",
            Self::DuplicateName(_) => "duplicate_name",
            Self::UnsupportedApiVersion { .. } => "unsupported_api_version",
            Self::TooManyPlugins => "too_many_plugins",
            Self::ManifestPanicked(_) => "plugin_panicked",
            Self::InvalidPhase => "invalid_phase",
            Self::Physics(_) => "invalid_state",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginInfo {
    pub id: PluginId,
    pub name: String,
    pub capabilities: Capabilities,
    pub state: PluginState,
}

/// Result of applying one submitted command. `Ok(Some(id))` for `AddBox`.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandOutcome {
    pub plugin: PluginId,
    pub command: PluginCommand,
    pub result: Result<Option<BoxId>, PhysicsError>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepReport {
    pub tick: u64,
    /// In plugin registration order, then submission order.
    pub outcomes: Vec<CommandOutcome>,
    /// Plugins faulted during this tick.
    pub faults: Vec<(PluginId, Fault)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Registering,
    Running,
    ShutDown,
}

struct Slot {
    name: String,
    capabilities: Capabilities,
    plugin: Box<dyn Plugin>,
    state: PluginState,
}

/// Owns plugins, enforces capabilities and drives the lifecycle. The host
/// never steps physics inside a hook: hooks read, then commands are applied
/// in order at the boundary before the next fixed step.
pub struct PluginHost {
    slots: Vec<Slot>,
    phase: Phase,
    tick: u64,
}

impl Default for PluginHost {
    fn default() -> Self {
        Self::new()
    }
}

fn panic_message(payload: Box<dyn Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".to_owned())
}

fn guarded<T>(hook: Hook, f: impl FnOnce() -> Result<T, PluginError>) -> Result<T, Fault> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(Fault::Failed { hook, error }),
        Err(payload) => Err(Fault::Panicked {
            hook,
            message: panic_message(payload),
        }),
    }
}

impl PluginHost {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            phase: Phase::Registering,
            tick: 0,
        }
    }

    /// Validates the manifest and stores the plugin. Only before `start`.
    pub fn register(&mut self, plugin: Box<dyn Plugin>) -> Result<PluginId, HostError> {
        if self.phase != Phase::Registering {
            return Err(HostError::InvalidPhase);
        }
        if self.slots.len() >= MAX_PLUGINS {
            return Err(HostError::TooManyPlugins);
        }
        let manifest = catch_unwind(AssertUnwindSafe(|| plugin.manifest()))
            .map_err(|p| HostError::ManifestPanicked(panic_message(p)))?;
        if manifest.api_version != API_VERSION {
            return Err(HostError::UnsupportedApiVersion {
                found: manifest.api_version,
                expected: API_VERSION,
            });
        }
        if !is_valid_name(&manifest.name) {
            return Err(HostError::InvalidName(manifest.name));
        }
        if self.slots.iter().any(|s| s.name == manifest.name) {
            return Err(HostError::DuplicateName(manifest.name));
        }
        self.slots.push(Slot {
            name: manifest.name,
            capabilities: manifest.capabilities,
            plugin,
            state: PluginState::Registered,
        });
        Ok(PluginId(self.slots.len() - 1))
    }

    /// Calls `init` in registration order. Returns the plugins that faulted.
    pub fn start(&mut self, sim: &Simulation) -> Result<Vec<(PluginId, Fault)>, HostError> {
        if self.phase != Phase::Registering {
            return Err(HostError::InvalidPhase);
        }
        self.phase = Phase::Running;
        let mut faults = Vec::new();
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let world = WorldView::new(sim, slot.capabilities);
            let plugin = &mut slot.plugin;
            slot.state = match guarded(Hook::Init, || plugin.init(&world)) {
                Ok(()) => PluginState::Active,
                Err(fault) => {
                    faults.push((PluginId(index), fault.clone()));
                    PluginState::Faulted(fault)
                }
            };
        }
        Ok(faults)
    }

    /// Runs `on_step` for every active plugin, then applies the accepted
    /// commands. Call once before each fixed step; it does not advance time.
    pub fn pre_step(&mut self, sim: &mut Simulation) -> Result<StepReport, HostError> {
        self.pre_step_inner(sim, None).map(|(report, _)| report)
    }

    /// Like `pre_step`, rejecting additions beyond the host's box limit.
    /// The second return value lists the plugin responsible for each rejection.
    pub fn pre_step_with_box_limit(
        &mut self,
        sim: &mut Simulation,
        max_boxes: usize,
    ) -> Result<(StepReport, Vec<PluginId>), HostError> {
        self.pre_step_inner(sim, Some(max_boxes))
    }

    fn pre_step_inner(
        &mut self,
        sim: &mut Simulation,
        max_boxes: Option<usize>,
    ) -> Result<(StepReport, Vec<PluginId>), HostError> {
        if self.phase != Phase::Running {
            return Err(HostError::InvalidPhase);
        }
        let mut report = StepReport {
            tick: self.tick,
            ..StepReport::default()
        };
        let mut limited = Vec::new();
        let mut batches = Vec::new();
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot.state != PluginState::Active {
                continue;
            }
            let mut ctx = StepContext {
                world: WorldView::new(sim, slot.capabilities),
                tick: self.tick,
                commands: Vec::new(),
            };
            let plugin = &mut slot.plugin;
            match guarded(Hook::Step, || plugin.on_step(&mut ctx)) {
                Ok(()) => batches.push((PluginId(index), ctx.commands)),
                Err(fault) => {
                    report.faults.push((PluginId(index), fault.clone()));
                    slot.state = PluginState::Faulted(fault);
                }
            }
        }
        self.tick += 1;
        for (plugin, commands) in batches {
            for command in commands {
                if matches!(command, PluginCommand::AddBox(_))
                    && max_boxes.is_some_and(|max| sim.box_ids().count() >= max)
                {
                    limited.push(plugin);
                    continue;
                }
                let result = apply(sim, &command);
                if let Err(error @ PhysicsError::InvalidState { .. }) = &result {
                    return Err(HostError::Physics(error.clone()));
                }
                report.outcomes.push(CommandOutcome {
                    plugin,
                    command,
                    result,
                });
            }
        }
        Ok((report, limited))
    }

    /// `pre_step` followed by exactly one fixed physics step.
    pub fn step(&mut self, sim: &mut Simulation) -> Result<StepReport, HostError> {
        let report = self.pre_step(sim)?;
        sim.advance_steps(1).map_err(HostError::Physics)?;
        Ok(report)
    }

    /// Calls `shutdown` on active plugins in reverse registration order.
    /// Registered-but-never-started plugins are stopped without calls.
    pub fn shutdown(&mut self) -> Result<Vec<(PluginId, Fault)>, HostError> {
        if self.phase == Phase::ShutDown {
            return Err(HostError::InvalidPhase);
        }
        self.phase = Phase::ShutDown;
        let mut faults = Vec::new();
        for (index, slot) in self.slots.iter_mut().enumerate().rev() {
            match slot.state {
                PluginState::Active => {
                    let plugin = &mut slot.plugin;
                    slot.state = match guarded(Hook::Shutdown, || {
                        plugin.shutdown();
                        Ok(())
                    }) {
                        Ok(()) => PluginState::Stopped,
                        Err(fault) => {
                            faults.push((PluginId(index), fault.clone()));
                            PluginState::Faulted(fault)
                        }
                    };
                }
                PluginState::Registered => slot.state = PluginState::Stopped,
                _ => {}
            }
        }
        Ok(faults)
    }

    pub fn plugins(&self) -> impl Iterator<Item = PluginInfo> + '_ {
        self.slots
            .iter()
            .enumerate()
            .map(|(index, slot)| PluginInfo {
                id: PluginId(index),
                name: slot.name.clone(),
                capabilities: slot.capabilities,
                state: slot.state.clone(),
            })
    }

    pub fn plugin(&self, id: PluginId) -> Option<PluginInfo> {
        self.plugins().nth(id.0)
    }
}

impl Drop for PluginHost {
    fn drop(&mut self) {
        if self.phase != Phase::ShutDown {
            match self.shutdown() {
                Ok(faults) if !faults.is_empty() => {
                    eprintln!("plugin shutdown failures: {faults:?}");
                }
                Err(error) => eprintln!("plugin shutdown error: {error:?}"),
                _ => {}
            }
        }
    }
}

fn apply(sim: &mut Simulation, command: &PluginCommand) -> Result<Option<BoxId>, PhysicsError> {
    match command {
        PluginCommand::SetGravity(g) => sim.set_gravity(*g).map(|()| None),
        PluginCommand::SetBoxProperties { id, properties } => {
            sim.set_box_properties(*id, *properties).map(|()| None)
        }
        PluginCommand::SetBoxLocks { id, locks } => sim.set_box_locks(*id, *locks).map(|()| None),
        PluginCommand::AddBox(spec) => sim.add_box(spec.clone()).map(Some),
    }
}
