//! `flex-mcp`: stdio MCP server for the headless simulation.
//!
//! stdout carries only JSON-RPC messages; diagnostics go to stderr.

use std::io::{self, BufRead, Write};

fn main() {
    let mut server = flex_agent::Server::new();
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
        if let Some(response) = server.handle_line(&line)
            && writeln!(stdout, "{response}")
                .and_then(|_| stdout.flush())
                .is_err()
        {
            break;
        }
    }
}
