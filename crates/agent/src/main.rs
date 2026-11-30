//! `flex-mcp`: stdio MCP server for the headless simulation.
//!
//! stdout carries only JSON-RPC messages; diagnostics go to stderr.

use std::io::{self, BufRead, Write};

use flex_agent::cli::{DemoPlugin, Options};

use flex_plugin_api::{
    Capability, Plugin, PluginCommand, PluginError, PluginManifest, PluginTool, StepContext,
    ToolContext,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Default)]
struct DemoTools {
    read_enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToggleRead {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetGravity {
    gravity: [f32; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

fn demo_args<T: serde::de::DeserializeOwned>(arguments: Value) -> Result<T, PluginError> {
    serde_json::from_value(arguments)
        .map_err(|error| PluginError::InvalidArguments(error.to_string()))
}

impl Plugin for DemoTools {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new(
            "examples.tools",
            &[Capability::ReadWorld, Capability::CommandWorld],
        )
    }

    fn on_step(&mut self, _: &mut StepContext<'_>) -> Result<(), PluginError> {
        Ok(())
    }

    fn mcp_tools(&self) -> Result<Vec<PluginTool>, PluginError> {
        let mut tools = vec![
            PluginTool::new(
                "toggle-read",
                "Enable or disable the example gravity reader.",
                json!({
                    "type": "object", "properties": {"enabled": {"type": "boolean"}},
                    "required": ["enabled"], "additionalProperties": false
                }),
            ),
            PluginTool::new(
                "set-gravity",
                "Set gravity through a validated plugin command.",
                json!({
                    "type": "object",
                    "properties": {"gravity": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}},
                    "required": ["gravity"], "additionalProperties": false
                }),
            ),
        ];
        if self.read_enabled {
            tools.push(PluginTool::new(
                "read-gravity",
                "Read gravity through the plugin's declared capability.",
                json!({"type": "object", "properties": {}, "additionalProperties": false}),
            ));
        }
        Ok(tools)
    }

    fn call_mcp_tool(
        &mut self,
        name: &str,
        arguments: Value,
        ctx: &mut ToolContext<'_>,
    ) -> Result<Value, PluginError> {
        match name {
            "toggle-read" => {
                let input: ToggleRead = demo_args(arguments)?;
                self.read_enabled = input.enabled;
                ctx.tools_changed();
                Ok(json!({"enabled": input.enabled}))
            }
            "set-gravity" => {
                let input: SetGravity = demo_args(arguments)?;
                ctx.submit(PluginCommand::SetGravity(input.gravity))?;
                Ok(json!({"gravity": input.gravity}))
            }
            "read-gravity" => {
                let _: Empty = demo_args(arguments)?;
                Ok(json!({"gravity": ctx.world().gravity()?}))
            }
            _ => Err(PluginError::Failed(format!("unknown example tool: {name}"))),
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse(std::env::args().skip(1))?;
    let pipe = options.pipe;
    let mut plugins: Vec<Box<dyn Plugin>> = Vec::new();
    match options.demo {
        Some(DemoPlugin::Gravity) => plugins.push(Box::new(flex_agent::DemoGravityPlugin)),
        Some(DemoPlugin::Tools) => plugins.push(Box::new(DemoTools::default())),
        None => {}
    }
    for path in &options.wasm {
        let plugin =
            flex_agent::wasm::load_wasm_plugin(path, options.wasm_allow, options.wasm_fuel)
                .map_err(|error| format!("--plugin-wasm {}: {error}", path.display()))?;
        eprintln!(
            "flex-mcp: WASM plugin enabled: {} ({})",
            flex_agent::wasm::describe(&plugin, options.wasm_fuel),
            path.display()
        );
        plugins.push(Box::new(plugin));
    }
    #[cfg(windows)]
    if let Some(name) = &pipe {
        flex_agent::pipe::validate_name(name)?;
    }
    #[cfg(not(windows))]
    if pipe.is_some() {
        return Err("named-pipe live mode requires Windows".into());
    }
    let mut server = if !plugins.is_empty() {
        Some(
            flex_agent::Server::with_plugins(plugins)
                .map_err(|error| format!("{}: {}", error.code, error.message))?,
        )
    } else {
        pipe.is_none().then(flex_agent::Server::new)
    };
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(e) => {
                eprintln!("flex-mcp: stdin error: {e}");
                break;
            }
        };
        let response = if let Some(server) = &mut server {
            server.handle_line(&line)
        } else {
            #[cfg(windows)]
            {
                if line.trim().is_empty() {
                    continue;
                }
                let message: serde_json::Value = match serde_json::from_str(&line) {
                    Ok(message) => message,
                    Err(error) => {
                        writeln!(
                            stdout,
                            "{}",
                            serde_json::json!({
                                "jsonrpc": "2.0", "id": null,
                                "error": { "code": -32700, "message": error.to_string() }
                            })
                        )?;
                        stdout.flush()?;
                        continue;
                    }
                };
                let id = message.get("id").cloned();
                match flex_agent::pipe::exchange(pipe.as_deref().expect("live pipe"), message) {
                    Ok(response) => response.map(|v| v.to_string()),
                    Err(error) => {
                        eprintln!("flex-mcp: live IPC error: {error}");
                        id.map(|id| {
                            flex_agent::transport_error(
                                id,
                                &format!("live IPC unavailable: {error}"),
                            )
                            .to_string()
                        })
                    }
                }
            }
            #[cfg(not(windows))]
            {
                unreachable!("live mode rejected at startup")
            }
        };
        if let Some(response) = response
            && writeln!(stdout, "{response}")
                .and_then(|_| stdout.flush())
                .is_err()
        {
            break;
        }
        if let Some(server) = &mut server
            && let Some(notification) = server.take_notification()
            && writeln!(stdout, "{notification}")
                .and_then(|_| stdout.flush())
                .is_err()
        {
            break;
        }
    }
    if let Some(server) = &mut server {
        server
            .shutdown_plugins()
            .map_err(|error| format!("{}: {}", error.code, error.message))?;
    }
    Ok(())
}
