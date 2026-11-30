//! AG-31 in `flex-mcp`: sandboxed WASM plugins loaded with an explicit
//! capability allow-list. Reuses the example modules committed under
//! `schemas\examples\plugins` (their WAT parity is checked by the root crate).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use flex_agent::Server;
use flex_agent::wasm::load_wasm_plugin;
use flex_plugin_api::{Capabilities, Capability};
use serde_json::{Value, json};

fn example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("schemas")
        .join("examples")
        .join("plugins")
        .join(name)
}

fn box_count(server: &mut Server) -> u64 {
    server.call_tool("sim_state", json!({})).unwrap()["box_count"]
        .as_u64()
        .unwrap()
}

#[test]
fn loader_denies_capabilities_unless_allowed() {
    let error = |name: &str, allowed| {
        load_wasm_plugin(&example(name), allowed, None)
            .err()
            .expect("load must fail")
    };
    let denied = error("wasm-rain.wasm", Capabilities::NONE);
    assert!(denied.starts_with("capability_not_allowed"), "{denied}");
    let missing = error("missing.wasm", Capabilities::NONE);
    assert!(missing.starts_with("io_error"), "{missing}");
    let text = error(
        "wasm-rain.wat",
        Capabilities::of(&[Capability::SpawnBodies]),
    );
    assert!(text.starts_with("invalid_module"), "{text}");
}

#[test]
fn wasm_plugins_run_headless_and_fault_in_isolation() {
    let rain = load_wasm_plugin(
        &example("wasm-rain.wasm"),
        Capabilities::of(&[Capability::SpawnBodies]),
        None,
    )
    .unwrap();
    let spin = load_wasm_plugin(&example("wasm-spin.wasm"), Capabilities::NONE, None).unwrap();
    let mut server = Server::with_plugins(vec![Box::new(rain), Box::new(spin)]).unwrap();
    let initial = box_count(&mut server);

    let first = server.call_tool("sim_step", json!({"steps": 60})).unwrap();
    assert_eq!(first["plugin_events"], json!([]), "{first}");
    let mut events = Vec::new();
    for _ in 0..2 {
        let report = server.call_tool("sim_step", json!({"steps": 60})).unwrap();
        assert_eq!(report["steps_completed"], 60);
        assert!(report["diagnostics"]["fault"].is_null(), "{report}");
        events.extend(report["plugin_events"].as_array().unwrap().iter().cloned());
    }
    // Only the looping guest faults, once, at its tick 120.
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["name"], "examples.wasm-spin");
    assert_eq!(events[0]["tick"], 120);
    assert_eq!(events[0]["code"], "plugin_failed");
    assert!(
        events[0]["detail"]
            .as_str()
            .unwrap()
            .contains("out_of_fuel"),
        "{events:?}"
    );
    // The rain guest keeps spawning: ticks 0, 30, ..., 150.
    assert_eq!(box_count(&mut server) - initial, 6);
    for name in ["sim_record", "sim_replay"] {
        assert_eq!(
            server.call_tool(name, json!({})).unwrap_err().code,
            "plugins_incompatible"
        );
    }
    server.shutdown_plugins().unwrap();
}

fn run_binary(args: &[&str], requests: &[Value]) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_flex-mcp"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for request in requests {
        // A process that refused to start may already have closed stdin.
        let _ = writeln!(stdin, "{request}");
    }
    drop(stdin);
    child.wait_with_output().unwrap()
}

#[test]
fn binary_loads_wasm_only_with_the_granted_capabilities() {
    let rain = example("wasm-rain.wasm");
    let rain = rain.to_str().unwrap();
    let step = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"sim_step","arguments":{"steps":31}}});
    let state = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sim_state","arguments":{}}});

    let granted = run_binary(
        &[
            "--plugin-wasm",
            rain,
            "--plugin-wasm-allow",
            "spawn_bodies",
            "--plugin-wasm-fuel",
            "100000",
        ],
        &[step.clone(), state.clone()],
    );
    let stderr = String::from_utf8_lossy(&granted.stderr);
    assert!(granted.status.success(), "{stderr}");
    assert!(
        stderr.contains("WASM plugin enabled: examples.wasm-rain [spawn_bodies] fuel 100000"),
        "{stderr}"
    );
    let lines: Vec<Value> = String::from_utf8(granted.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(
        lines[0]["result"]["structuredContent"]["plugin_events"],
        json!([])
    );
    let baseline = Server::new().call_tool("sim_state", json!({})).unwrap()["box_count"]
        .as_u64()
        .unwrap();
    // Ticks 0 and 30 spawn one box each.
    assert_eq!(
        lines[1]["result"]["structuredContent"]["box_count"],
        baseline + 2
    );

    // Without an allow-list the same module is refused before any protocol output.
    let denied = run_binary(&["--plugin-wasm", rain], &[state]);
    assert!(!denied.status.success());
    assert!(denied.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&denied.stderr);
    assert!(stderr.contains("capability_not_allowed"), "{stderr}");

    let pipe = run_binary(&["--agent-pipe", "flex", "--plugin-wasm", rain], &[]);
    assert!(!pipe.status.success());
    assert!(pipe.stdout.is_empty());
}
