//! `flex-mcp`: stdio MCP server for the headless simulation.
//!
//! stdout carries only JSON-RPC messages; diagnostics go to stderr.

use std::io::{self, BufRead, Write};

use flex_plugin_api::{
    Capability, Plugin, PluginCommand, PluginError, PluginManifest, StepContext,
};

struct DemoGravity;

impl Plugin for DemoGravity {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("examples.gravity", &[Capability::CommandWorld])
    }

    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        ctx.submit(PluginCommand::SetGravity([0.0, -4.0, 0.0]))
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (pipe, demo) = match args.next().as_deref() {
        None => (None, false),
        Some("--agent-pipe") => (
            Some(args.next().ok_or("--agent-pipe requires a name")?),
            false,
        ),
        Some("--plugin-demo-gravity") => (None, true),
        Some(_) => {
            return Err("usage: flex-mcp [--agent-pipe NAME | --plugin-demo-gravity]".into());
        }
    };
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    #[cfg(windows)]
    if let Some(name) = &pipe {
        flex_agent::pipe::validate_name(name)?;
    }
    #[cfg(not(windows))]
    if pipe.is_some() {
        return Err("named-pipe live mode requires Windows".into());
    }
    let mut server = if demo {
        Some(
            flex_agent::Server::with_plugins(vec![Box::new(DemoGravity)])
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
    }
    if let Some(server) = &mut server {
        server
            .shutdown_plugins()
            .map_err(|error| format!("{}: {}", error.code, error.message))?;
    }
    Ok(())
}
