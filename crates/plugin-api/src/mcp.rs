use std::collections::HashSet;
use std::io::{self, Write};

use flex_physics::PhysicsError;
use serde_json::Value;

use crate::{Fault, PluginCommand, PluginError, WorldView, is_valid_name, queue_command};

/// At most 128 namespaced plugin tools are visible in one host.
pub const MAX_PLUGIN_TOOLS: usize = 128;
pub const MAX_PLUGIN_TOOLS_PER_PLUGIN: usize = 16;
/// `plugin.` + a 64-byte plugin name + `.` + this name fits MCP's 128 bytes.
pub const MAX_PLUGIN_TOOL_NAME_LEN: usize = 56;
pub const MAX_PLUGIN_TOOL_DESCRIPTION_BYTES: usize = 1_024;
pub const MAX_PLUGIN_TOOL_SCHEMA_BYTES: usize = 8 * 1_024;
pub const MAX_PLUGIN_TOOL_IO_BYTES: usize = 64 * 1_024;

/// One plugin-owned tool. The host supplies the namespace.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

impl PluginTool {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
        }
    }
}

pub fn qualified_tool_name(plugin: &str, tool: &str) -> String {
    format!("plugin.{plugin}.{tool}")
}

/// A tool sees only declared capabilities and submits bounded commands.
pub struct ToolContext<'a> {
    pub(crate) world: WorldView<'a>,
    pub(crate) commands: Vec<PluginCommand>,
    pub(crate) tools_changed: bool,
}

impl<'a> ToolContext<'a> {
    pub fn world(&self) -> &WorldView<'a> {
        &self.world
    }

    /// Callback errors discard the queue. A later physics rejection leaves
    /// earlier successfully applied commands in place.
    pub fn submit(&mut self, command: PluginCommand) -> Result<(), PluginError> {
        queue_command(&self.world, &mut self.commands, command)
    }

    /// Re-evaluates this plugin's MCP tool catalog after the call.
    pub fn tools_changed(&mut self) {
        self.tools_changed = true;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PluginToolCallError {
    InvalidPhase,
    UnknownTool,
    InvalidArguments(String),
    LimitExceeded(&'static str),
    InvalidOutput,
    Plugin(PluginError),
    Fault(Fault),
    /// Earlier commands have already been applied; later ones were not run.
    CommandRejected {
        command: &'static str,
        applied: usize,
        error: PhysicsError,
    },
    /// Earlier commands have already been applied; later ones were not run.
    BoxLimit {
        applied: usize,
    },
}

impl PluginToolCallError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidPhase => "invalid_phase",
            Self::UnknownTool => "unknown_tool",
            Self::InvalidArguments(_) => "invalid_arguments",
            Self::LimitExceeded(_) | Self::BoxLimit { .. } => "limit_exceeded",
            Self::InvalidOutput => "invalid_tool_output",
            Self::Plugin(error) => error.code(),
            Self::Fault(fault) => fault.code(),
            Self::CommandRejected { .. } => "command_rejected",
        }
    }
}

struct CappedWriter {
    remaining: usize,
}

impl Write for CappedWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(io::Error::other("JSON size limit exceeded"));
        }
        self.remaining -= bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn json_fits(value: &Value, limit: usize) -> bool {
    serde_json::to_writer(CappedWriter { remaining: limit }, value).is_ok()
}

pub(crate) fn validate_tools(tools: &[PluginTool], available: usize) -> Result<(), PluginError> {
    if tools.len() > MAX_PLUGIN_TOOLS_PER_PLUGIN || tools.len() > available {
        return Err(PluginError::ToolLimitExceeded(format!(
            "at most {MAX_PLUGIN_TOOLS_PER_PLUGIN} tools per plugin and {MAX_PLUGIN_TOOLS} per host"
        )));
    }
    let mut names = HashSet::new();
    for tool in tools {
        if tool.name.len() > MAX_PLUGIN_TOOL_NAME_LEN
            || tool.name.contains('.')
            || !is_valid_name(&tool.name)
        {
            return Err(PluginError::InvalidToolDefinition(
                "local tool names must be a single lowercase segment of at most 56 bytes".into(),
            ));
        }
        if !names.insert(&tool.name) {
            return Err(PluginError::InvalidToolDefinition(format!(
                "duplicate local tool name: {}",
                tool.name
            )));
        }
        if tool.description.is_empty() || tool.description.len() > MAX_PLUGIN_TOOL_DESCRIPTION_BYTES
        {
            return Err(PluginError::InvalidToolDefinition(format!(
                "tool description must contain 1..={MAX_PLUGIN_TOOL_DESCRIPTION_BYTES} bytes"
            )));
        }
        if !tool.input_schema.is_object() || tool.input_schema["type"] != "object" {
            return Err(PluginError::InvalidToolDefinition(
                "tool input schema must be an object with type object".into(),
            ));
        }
        if !json_fits(&tool.input_schema, MAX_PLUGIN_TOOL_SCHEMA_BYTES) {
            return Err(PluginError::ToolLimitExceeded(format!(
                "tool input schema exceeds {MAX_PLUGIN_TOOL_SCHEMA_BYTES} bytes"
            )));
        }
    }
    Ok(())
}
