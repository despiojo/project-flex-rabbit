use flex_agent::Server;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn request(server: &mut Server, id: u64, method: &str, params: Value) -> Value {
    server
        .handle(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
        .expect("requests receive a response")
}

fn call(server: &mut Server, name: &str, arguments: Value) -> Value {
    request(
        server,
        1,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )["result"]
        .clone()
}

#[test]
fn initialize_negotiates_supported_versions() {
    let mut server = Server::new();
    let r = request(
        &mut server,
        1,
        "initialize",
        json!({ "protocolVersion": "2025-03-26" }),
    );
    assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(r["result"]["serverInfo"]["name"], "flex-mcp");
    let r = request(
        &mut server,
        2,
        "initialize",
        json!({ "protocolVersion": "1999-01-01" }),
    );
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
}

#[test]
fn protocol_errors_use_json_rpc_codes() {
    let mut server = Server::new();
    assert!(
        server
            .handle(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .is_none()
    );
    assert_eq!(
        request(&mut server, 1, "nope", Value::Null)["error"]["code"],
        -32601
    );
    assert_eq!(
        request(&mut server, 2, "tools/call", json!({ "name": "nope" }))["error"]["code"],
        -32602
    );
    let parse: Value = serde_json::from_str(&server.handle_line("{").unwrap()).unwrap();
    assert_eq!(parse["error"]["code"], -32700);
    assert_eq!(server.handle(json!([])).unwrap()["error"]["code"], -32600);
}

#[test]
fn every_listed_tool_accepts_its_defaults() {
    let mut server = Server::new();
    let tools = request(&mut server, 1, "tools/list", Value::Null)["result"]["tools"].clone();
    for tool in tools.as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        if name == "sim_record" {
            assert_eq!(
                call(&mut server, name, json!({ "action": "start" }))["isError"],
                false
            );
            assert_eq!(
                call(&mut server, name, json!({ "action": "stop" }))["isError"],
                false
            );
            continue;
        }
        let arguments = if name == "sim_set_box_properties" {
            json!({ "id": 0 })
        } else if name == "sim_replay" {
            json!({
                "recording": {
                    "schema_version": 1,
                    "engine_version": flex_physics::ENGINE_VERSION,
                    "initial_scenario": {},
                    "commands": []
                }
            })
        } else {
            json!({})
        };
        let result = call(&mut server, name, arguments);
        assert_eq!(result["isError"], false, "{name}: {result}");
    }
}

#[test]
fn recording_replays_deterministically_and_reports_engine_version_and_hash() {
    let mut server = Server::new();
    call(
        &mut server,
        "sim_create",
        json!({
            "seed": 11,
            "boxes": [{ "center": [0.0, 3.0, 0.0] }]
        }),
    );
    let started = call(&mut server, "sim_record", json!({ "action": "start" }));
    assert_eq!(
        started["structuredContent"]["engine_version"],
        flex_physics::ENGINE_VERSION
    );
    call(
        &mut server,
        "sim_configure",
        json!({ "gravity": [0.0, -4.0, 0.0] }),
    );
    call(&mut server, "sim_step", json!({ "steps": 120 }));
    call(
        &mut server,
        "sim_add_box",
        json!({ "center": [1.0, 4.0, 0.0] }),
    );
    let recording =
        call(&mut server, "sim_record", json!({ "action": "stop" }))["structuredContent"].clone();
    assert_eq!(recording["engine_version"], flex_physics::ENGINE_VERSION);
    assert_eq!(recording["commands"].as_array().unwrap().len(), 3);

    let first = call(
        &mut server,
        "sim_replay",
        json!({ "recording": recording.clone() }),
    )["structuredContent"]
        .clone();
    let second =
        call(&mut server, "sim_replay", json!({ "recording": recording }))["structuredContent"]
            .clone();
    assert_eq!(first["final_state_hash"], second["final_state_hash"]);
    assert_eq!(first["hash_algorithm"], "fnv1a64");
    assert_eq!(first["commands_replayed"], 3);
    assert_eq!(first["final_state"]["diagnostics"]["steps"], 120);
    assert!(
        (first["final_state"]["diagnostics"]["simulated_seconds"]
            .as_f64()
            .unwrap()
            - 2.0)
            .abs()
            < 1e-12
    );
}

#[test]
fn state_includes_step_and_time_and_recording_invalidates_on_mutation_failure() {
    let mut server = Server::new();
    call(&mut server, "sim_step", json!({ "steps": 60 }));
    let state = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    assert_eq!(state["diagnostics"]["steps"], 60);
    assert!((state["diagnostics"]["simulated_seconds"].as_f64().unwrap() - 1.0).abs() < 1e-12);

    call(&mut server, "sim_record", json!({ "action": "start" }));
    let rejected = call(
        &mut server,
        "sim_configure",
        json!({ "solver_iterations": 0 }),
    );
    assert_eq!(rejected["isError"], true);
    let invalidated = call(&mut server, "sim_record", json!({ "action": "stop" }));
    assert_eq!(
        invalidated["structuredContent"]["error"]["code"],
        "recording_invalidated"
    );
    call(&mut server, "sim_record", json!({ "action": "start" }));
    let recording = call(&mut server, "sim_record", json!({ "action": "stop" }));
    assert_eq!(
        recording["structuredContent"]["commands"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn failed_replay_leaves_the_live_simulation_unchanged() {
    let mut server = Server::new();
    call(&mut server, "sim_step", json!({ "steps": 17 }));
    let before = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    let recording = json!({
        "schema_version": 1,
        "engine_version": flex_physics::ENGINE_VERSION,
        "initial_scenario": {},
        "commands": [
            { "name": "sim_step", "arguments": { "steps": 2 } },
            { "name": "sim_configure", "arguments": { "solver_iterations": 0 } }
        ]
    });
    let result = call(&mut server, "sim_replay", json!({ "recording": recording }));
    assert_eq!(result["isError"], true);
    let after = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    assert_eq!(before, after);
}

#[test]
fn drop_scenario_reports_validation_metrics() {
    let mut server = Server::new();
    let boxes: Vec<Value> = (0..20)
        .map(|i| json!({ "center": [(i % 5) as f32 * 1.2 - 2.4, 1.0 + (i / 5) as f32 * 1.2, 0.0] }))
        .collect();
    let created = call(
        &mut server,
        "sim_create",
        json!({ "seed": 7, "boxes": boxes }),
    );
    assert_eq!(created["structuredContent"]["box_count"], 20);

    let run = call(&mut server, "sim_step", json!({ "steps": 600 }))["structuredContent"].clone();
    assert_eq!(run["steps_completed"], 600);
    assert!(run["max_penetration_m"].as_f64().unwrap() <= 0.005, "{run}");
    assert_eq!(run["max_abs_z_m"].as_f64().unwrap(), 0.0);
    assert!(run["max_speed_mps"].as_f64().unwrap() < 50.0);
    assert!(run["diagnostics"]["fault"].is_null());

    let contacts =
        call(&mut server, "sim_contacts", json!({ "limit": 3 }))["structuredContent"].clone();
    assert!(contacts["total"].as_u64().unwrap() > 3);
    assert_eq!(contacts["truncated"], true);
    assert_eq!(contacts["contacts"].as_array().unwrap().len(), 3);

    let reset = call(&mut server, "sim_reset", json!({}))["structuredContent"].clone();
    assert_eq!(reset["diagnostics"]["steps"], 0);
    assert_eq!(reset["seed"], 7);
}

#[test]
fn tool_errors_are_actionable_and_leave_state_unchanged() {
    let mut server = Server::new();
    let bad = call(&mut server, "sim_add_box", json!({ "mass": -1.0 }));
    assert_eq!(bad["isError"], true);
    assert_eq!(
        bad["structuredContent"]["error"]["code"],
        "invalid_configuration"
    );

    let unknown = call(&mut server, "sim_step", json!({ "stepz": 1 }));
    assert_eq!(
        unknown["structuredContent"]["error"]["code"],
        "invalid_arguments"
    );

    let too_many = call(&mut server, "sim_step", json!({ "steps": 0 }));
    assert_eq!(
        too_many["structuredContent"]["error"]["code"],
        "invalid_arguments"
    );

    let missing = call(&mut server, "sim_set_box_properties", json!({ "id": 99 }));
    assert_eq!(missing["structuredContent"]["error"]["code"], "unknown_box");

    let rejected = call(
        &mut server,
        "sim_configure",
        json!({ "gravity": [0.0, -1.0, 0.0], "solver_iterations": 0 }),
    );
    assert_eq!(rejected["isError"], true);
    let state = call(&mut server, "sim_state", json!({ "include_boxes": false }));
    assert_eq!(
        state["structuredContent"]["gravity"],
        json!([0.0, -9.81f32, 0.0])
    );
    assert!(state["structuredContent"].get("boxes").is_none());
}

#[test]
fn stdio_binary_speaks_newline_delimited_json_rpc() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_flex-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let messages = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "sim_step", "arguments": { "steps": 60 } } }),
    ];
    for m in &messages {
        writeln!(stdin, "{m}").unwrap();
    }
    drop(stdin);
    let mut lines = Vec::new();
    let mut line = String::new();
    while stdout.read_line(&mut line).unwrap() > 0 {
        lines.push(serde_json::from_str::<Value>(&line).unwrap());
        line.clear();
    }
    assert!(child.wait().unwrap().success());
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["id"], 2);
    assert_eq!(
        lines[1]["result"]["structuredContent"]["steps_completed"],
        60
    );
}
