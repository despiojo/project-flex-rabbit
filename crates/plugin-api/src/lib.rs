//! Native plugin API (AG-30): registration trait, explicit lifecycle and
//! declared capabilities. Plugins never receive `&mut Simulation`; they read
//! through a capability-filtered [`WorldView`] and submit [`PluginCommand`]s
//! that the [`PluginHost`] validates and applies at the fixed-step boundary.
//! See `docs/adr/0006-plugins-nativos.md`.

mod host;
mod mcp;

pub use host::{
    CommandOutcome, Fault, Hook, HostError, PluginHost, PluginId, PluginInfo, PluginState,
    StepReport,
};
pub use mcp::{
    MAX_PLUGIN_TOOL_DESCRIPTION_BYTES, MAX_PLUGIN_TOOL_IO_BYTES, MAX_PLUGIN_TOOL_NAME_LEN,
    MAX_PLUGIN_TOOL_SCHEMA_BYTES, MAX_PLUGIN_TOOLS, MAX_PLUGIN_TOOLS_PER_PLUGIN, PluginTool,
    PluginToolCallError, ToolContext, qualified_tool_name,
};

use flex_physics::{
    AxisLocks, BoxId, BoxProperties, BoxSpec, BoxState, DebugContact, Diagnostics, FloorState,
    PhysicsError, Simulation,
};
use serde_json::Value;

/// Version of this contract. A manifest declaring another value is rejected.
pub const API_VERSION: u32 = 1;
/// Maximum length of a plugin name, in bytes.
pub const MAX_NAME_LEN: usize = 64;
/// Commands a single plugin may submit per hook invocation.
pub const MAX_COMMANDS_PER_STEP: usize = 64;
/// Maximum number of plugins a host accepts.
pub const MAX_PLUGINS: usize = 64;

/// What a plugin may read or command. Everything is denied unless declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Capability {
    /// Gravity, timestep, pause state and floor.
    ReadWorld,
    /// Box ids, states, properties and locks.
    ReadBodies,
    /// Current contact manifolds.
    ReadContacts,
    /// Simulation diagnostics, including faults.
    ReadDiagnostics,
    /// `SetGravity`.
    CommandWorld,
    /// `SetBoxProperties`, `SetBoxLocks` and `ApplyBoxImpulse`.
    CommandBodies,
    /// `AddBox`.
    SpawnBodies,
}

impl Capability {
    pub const ALL: [Self; 7] = [
        Self::ReadWorld,
        Self::ReadBodies,
        Self::ReadContacts,
        Self::ReadDiagnostics,
        Self::CommandWorld,
        Self::CommandBodies,
        Self::SpawnBodies,
    ];

    /// Stable identifier, suitable for logs and protocols.
    pub const fn code(self) -> &'static str {
        match self {
            Self::ReadWorld => "read_world",
            Self::ReadBodies => "read_bodies",
            Self::ReadContacts => "read_contacts",
            Self::ReadDiagnostics => "read_diagnostics",
            Self::CommandWorld => "command_world",
            Self::CommandBodies => "command_bodies",
            Self::SpawnBodies => "spawn_bodies",
        }
    }

    const fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Set of declared capabilities. The default is empty (deny all).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Capabilities(u32);

impl Capabilities {
    pub const NONE: Self = Self(0);

    pub fn of(capabilities: &[Capability]) -> Self {
        capabilities.iter().fold(Self::NONE, |set, &c| set.with(c))
    }

    pub const fn with(self, capability: Capability) -> Self {
        Self(self.0 | capability.bit())
    }

    pub const fn contains(self, capability: Capability) -> bool {
        self.0 & capability.bit() != 0
    }

    pub fn iter(self) -> impl Iterator<Item = Capability> {
        Capability::ALL
            .into_iter()
            .filter(move |&c| self.contains(c))
    }
}

/// Identity, contract version and capabilities a plugin declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginManifest {
    /// Dot-separated segments of `[a-z][a-z0-9-]*`, not ending in `-`, at
    /// most [`MAX_NAME_LEN`] bytes. Unique within a host.
    pub name: String,
    pub api_version: u32,
    pub capabilities: Capabilities,
}

impl PluginManifest {
    pub fn new(name: impl Into<String>, capabilities: &[Capability]) -> Self {
        Self {
            name: name.into(),
            api_version: API_VERSION,
            capabilities: Capabilities::of(capabilities),
        }
    }
}

/// Returns whether `name` satisfies the [`PluginManifest::name`] rules.
pub fn is_valid_name(name: &str) -> bool {
    name.len() <= MAX_NAME_LEN
        && name.split('.').all(|segment| {
            let bytes = segment.as_bytes();
            matches!(bytes.first(), Some(b'a'..=b'z'))
                && bytes.last() != Some(&b'-')
                && bytes
                    .iter()
                    .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
        })
}

/// Explicit mutation request. The host applies it through the public
/// `Simulation` API, which validates it; a rejection never mutates state.
#[derive(Clone, Debug, PartialEq)]
pub enum PluginCommand {
    SetGravity([f32; 3]),
    SetBoxProperties {
        id: BoxId,
        properties: BoxProperties,
    },
    SetBoxLocks {
        id: BoxId,
        locks: AxisLocks,
    },
    ApplyBoxImpulse {
        id: BoxId,
        impulse: [f32; 3],
    },
    AddBox(BoxSpec),
}

impl PluginCommand {
    pub const fn required_capability(&self) -> Capability {
        match self {
            Self::SetGravity(_) => Capability::CommandWorld,
            Self::SetBoxProperties { .. }
            | Self::SetBoxLocks { .. }
            | Self::ApplyBoxImpulse { .. } => Capability::CommandBodies,
            Self::AddBox(_) => Capability::SpawnBodies,
        }
    }

    pub const fn code(&self) -> &'static str {
        match self {
            Self::SetGravity(_) => "set_gravity",
            Self::SetBoxProperties { .. } => "set_box_properties",
            Self::SetBoxLocks { .. } => "set_box_locks",
            Self::ApplyBoxImpulse { .. } => "apply_box_impulse",
            Self::AddBox(_) => "add_box",
        }
    }
}

/// Errors seen by plugin code, or returned by it to signal failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    CapabilityDenied(Capability),
    CommandBudgetExceeded,
    UnknownBox,
    /// Invalid arguments supplied to an MCP tool; the plugin remains active.
    InvalidArguments(String),
    /// Invalid metadata supplied when publishing MCP tools.
    InvalidToolDefinition(String),
    /// An MCP tool catalog exceeds a host limit.
    ToolLimitExceeded(String),
    /// Plugin-defined failure; the host faults the plugin.
    Failed(String),
}

impl PluginError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::CapabilityDenied(_) => "capability_denied",
            Self::CommandBudgetExceeded => "command_budget_exceeded",
            Self::UnknownBox => "unknown_box",
            Self::InvalidArguments(_) => "invalid_arguments",
            Self::InvalidToolDefinition(_) => "invalid_tool_definition",
            Self::ToolLimitExceeded(_) => "limit_exceeded",
            Self::Failed(_) => "plugin_failed",
        }
    }
}

fn read_error(error: PhysicsError) -> PluginError {
    match error {
        PhysicsError::UnknownBox => PluginError::UnknownBox,
        other => PluginError::Failed(format!("{other:?}")),
    }
}

/// Read-only, capability-checked view of the simulation.
pub struct WorldView<'a> {
    sim: &'a Simulation,
    capabilities: Capabilities,
}

impl<'a> WorldView<'a> {
    pub(crate) fn new(sim: &'a Simulation, capabilities: Capabilities) -> Self {
        Self { sim, capabilities }
    }

    pub fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    fn require(&self, capability: Capability) -> Result<&'a Simulation, PluginError> {
        if self.capabilities.contains(capability) {
            Ok(self.sim)
        } else {
            Err(PluginError::CapabilityDenied(capability))
        }
    }

    pub fn gravity(&self) -> Result<[f32; 3], PluginError> {
        Ok(self.require(Capability::ReadWorld)?.gravity())
    }

    pub fn timestep_seconds(&self) -> Result<f64, PluginError> {
        Ok(self.require(Capability::ReadWorld)?.timestep_seconds())
    }

    pub fn is_paused(&self) -> Result<bool, PluginError> {
        Ok(self.require(Capability::ReadWorld)?.is_paused())
    }

    pub fn floor_state(&self) -> Result<FloorState, PluginError> {
        Ok(self.require(Capability::ReadWorld)?.floor_state())
    }

    pub fn box_ids(&self) -> Result<Vec<BoxId>, PluginError> {
        Ok(self.require(Capability::ReadBodies)?.box_ids().collect())
    }

    pub fn box_state(&self, id: BoxId) -> Result<BoxState, PluginError> {
        self.require(Capability::ReadBodies)?
            .box_state(id)
            .map_err(read_error)
    }

    pub fn box_properties(&self, id: BoxId) -> Result<BoxProperties, PluginError> {
        self.require(Capability::ReadBodies)?
            .box_properties(id)
            .map_err(read_error)
    }

    pub fn box_locks(&self, id: BoxId) -> Result<AxisLocks, PluginError> {
        self.require(Capability::ReadBodies)?
            .box_locks(id)
            .map_err(read_error)
    }

    pub fn contacts(&self) -> Result<Vec<DebugContact>, PluginError> {
        Ok(self.require(Capability::ReadContacts)?.debug_contacts())
    }

    pub fn diagnostics(&self) -> Result<Diagnostics, PluginError> {
        Ok(self.require(Capability::ReadDiagnostics)?.diagnostics())
    }
}

/// Context of one fixed-step hook: a read view plus a bounded command queue.
pub struct StepContext<'a> {
    world: WorldView<'a>,
    tick: u64,
    commands: Vec<PluginCommand>,
    tools_changed: bool,
}

impl<'a> StepContext<'a> {
    pub fn world(&self) -> &WorldView<'a> {
        &self.world
    }

    /// Number of completed `pre_step` calls of this host before this one.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Queues a command for the boundary after all hooks of this tick ran.
    /// Commands of a plugin whose hook fails or panics are discarded.
    pub fn submit(&mut self, command: PluginCommand) -> Result<(), PluginError> {
        queue_command(&self.world, &mut self.commands, command)
    }

    /// Re-evaluates this plugin's MCP tool catalog after the hook succeeds.
    pub fn tools_changed(&mut self) {
        self.tools_changed = true;
    }
}

fn queue_command(
    world: &WorldView<'_>,
    commands: &mut Vec<PluginCommand>,
    command: PluginCommand,
) -> Result<(), PluginError> {
    world.require(command.required_capability())?;
    if commands.len() >= MAX_COMMANDS_PER_STEP {
        return Err(PluginError::CommandBudgetExceeded);
    }
    commands.push(command);
    Ok(())
}

/// Registration trait. Lifecycle: `manifest` (once, at registration) →
/// `init` (once, at host start) → `on_step` (once per fixed step) →
/// `shutdown` (once). Lifecycle and catalog failures fault the plugin.
/// Tool-call input and capability errors are recoverable; `Failed` and panics
/// fault the plugin, which then receives no further calls.
pub trait Plugin {
    fn manifest(&self) -> PluginManifest;

    fn init(&mut self, _world: &WorldView<'_>) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError>;

    /// Returns local MCP tool names and metadata. Called after initialization
    /// and when a hook explicitly marks the catalog as changed.
    fn mcp_tools(&self) -> Result<Vec<PluginTool>, PluginError> {
        Ok(Vec::new())
    }

    /// Executes one previously registered local tool name.
    fn call_mcp_tool(
        &mut self,
        _name: &str,
        _arguments: Value,
        _ctx: &mut ToolContext<'_>,
    ) -> Result<Value, PluginError> {
        Err(PluginError::Failed(
            "plugin does not implement MCP tool dispatch".into(),
        ))
    }

    fn shutdown(&mut self) {}
}
