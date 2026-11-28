use flex_agent::{call_live_tool, handle_request};
use flex_physics::{Scenario, Simulation};
use serde_json::{Value, json};

#[test]
fn live_commands_revalidate_and_preserve_the_world_on_rejection() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    assert_eq!(
        call_live_tool(&mut sim, "sim_step", json!({"steps": 1}))
            .unwrap_err()
            .code,
        "not_paused"
    );
    call_live_tool(&mut sim, "sim_pause", json!({"paused": true})).unwrap();
    call_live_tool(&mut sim, "sim_add_box", json!({"center": [4, 3, 0]})).unwrap();
    call_live_tool(
        &mut sim,
        "sim_set_box_properties",
        json!({"id": 1, "friction": 0.9}),
    )
    .unwrap();
    let before = call_live_tool(&mut sim, "sim_state", json!({})).unwrap();
    for (name, args, code) in [
        (
            "sim_configure",
            json!({"gravity": [1, 2, 3], "solver_iterations": 0}),
            "invalid_configuration",
        ),
        ("sim_step", json!({"steps": 61}), "limit_exceeded"),
        (
            "sim_create",
            json!({"boxes": vec![json!({}); 65]}),
            "limit_exceeded",
        ),
        (
            "sim_record",
            json!({"action": "start"}),
            "unsupported_live_tool",
        ),
        ("sim_replay", json!({}), "unsupported_live_tool"),
    ] {
        assert_eq!(call_live_tool(&mut sim, name, args).unwrap_err().code, code);
        assert_eq!(
            call_live_tool(&mut sim, "sim_state", json!({})).unwrap(),
            before
        );
    }
    let report = call_live_tool(&mut sim, "sim_step", json!({"steps": 3})).unwrap();
    assert_eq!(report["steps_completed"], 3);
    assert_eq!(sim.diagnostics().steps, 3);
    let state = sim.box_state(sim.box_ids().next().unwrap()).unwrap();
    assert_eq!(state.previous_pose, state.pose);
    call_live_tool(&mut sim, "sim_reset", json!({})).unwrap();
    assert!(sim.is_paused());
    assert_eq!(
        call_live_tool(
            &mut sim,
            "sim_set_box_properties",
            json!({"id": 1, "friction": 1})
        )
        .unwrap_err()
        .code,
        "unknown_box"
    );
    call_live_tool(&mut sim, "sim_create", json!({"seed": 99})).unwrap();
    assert!(sim.is_paused());
    assert_eq!(sim.scenario().seed, 99);
    call_live_tool(
        &mut sim,
        "sim_create",
        json!({"boxes": vec![json!({}); 64]}),
    )
    .unwrap();
    assert_eq!(
        call_live_tool(&mut sim, "sim_add_box", json!({}))
            .unwrap_err()
            .code,
        "limit_exceeded"
    );
    assert_eq!(sim.box_ids().count(), 64);
}

#[test]
fn live_discovery_does_not_advertise_headless_recording() {
    let result = handle_request(json!({"id": 7, "method": "tools/list"}), true, |_, _| {
        panic!("discovery must not execute")
    })
    .unwrap();
    let tools = result["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "sim_pause"));
    assert!(
        !tools
            .iter()
            .any(|t| t["name"] == "sim_record" || t["name"] == "sim_replay")
    );
    assert_eq!(
        tools.iter().find(|t| t["name"] == "sim_step").unwrap()["inputSchema"]["properties"]["steps"]
            ["maximum"],
        60
    );
}

#[cfg(windows)]
#[test]
fn native_pipe_routes_stdio_to_the_authoritative_world_and_reconnects() {
    use std::{
        io::Write,
        process::{Command, Stdio},
        sync::mpsc,
        thread,
    };
    let name = format!("flex-agent-test-{}", std::process::id());
    let (commands, pending) = mpsc::channel::<flex_agent::pipe::Request>();
    let listener = flex_agent::pipe::listen(&name, move |r| commands.send(r).is_ok()).unwrap();
    assert!(
        flex_agent::pipe::listen(&name, |_| true).is_err(),
        "duplicate pipe must not attach or hijack"
    );
    let owner = thread::spawn(move || {
        let mut sim = Simulation::new(Scenario {
            seed: 987,
            ..Scenario::default()
        })
        .unwrap();
        for request in pending {
            request.respond(|message| {
                handle_request(message, true, |n, a| call_live_tool(&mut sim, n, a))
            });
        }
        sim
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_flex-mcp"))
        .args(["--agent-pipe", &name])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for (id, tool, args) in [
        (1, "sim_state", json!({})),
        (2, "sim_pause", json!({"paused": true})),
        (3, "sim_add_box", json!({"center": [5, 4, 0]})),
        (4, "sim_step", json!({"steps": 5})),
        (
            5,
            "sim_set_box_properties",
            json!({"id": 8, "friction": 0.1}),
        ),
        (6, "sim_state", json!({})),
    ] {
        writeln!(input, "{}", json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": args}})).unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(
        replies.len(),
        6,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        replies[0]["result"]["structuredContent"]["seed"], 987,
        "{replies:?}"
    );
    assert_eq!(
        replies[3]["result"]["structuredContent"]["steps_completed"], 5,
        "{replies:?}"
    );
    assert_eq!(
        replies[4]["result"]["structuredContent"]["error"]["code"],
        "unknown_box"
    );
    assert_eq!(replies[5]["result"]["structuredContent"]["box_count"], 2);
    drop(listener);
    let sim = owner.join().unwrap();
    assert_eq!(sim.diagnostics().steps, 5);
    assert_eq!(sim.box_ids().count(), 2);
    assert!(flex_agent::pipe::exchange(&name, json!({"id": 9, "method": "ping"})).is_err());
}

#[test]
fn live_catalog_uses_static_resources_and_never_invokes_the_simulation() {
    let mut headless = flex_agent::Server::new();
    for (method, params) in [
        ("resources/list", json!({})),
        ("resources/templates/list", json!({})),
        ("resources/read", json!({"uri": "flex://scenarios/default"})),
        (
            "resources/read",
            json!({"uri": "flex://schemas/tool-inputs"}),
        ),
        ("prompts/list", json!({})),
        (
            "prompts/get",
            json!({"name": "review-architecture", "arguments": {"adr": "0005"}}),
        ),
        (
            "prompts/get",
            json!({"name": "headless-experiment", "arguments": {"steps": "600"}}),
        ),
    ] {
        let request = json!({"id": 22, "method": method, "params": params});
        let live = handle_request(request.clone(), true, |_, _| {
            panic!("catalog invoked a simulation")
        });
        assert_eq!(live, headless.handle(request), "{method}");
        assert!(live.unwrap().get("error").is_none());
    }
}

#[cfg(windows)]
#[test]
fn absent_live_pipe_is_an_error_not_a_headless_success() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let name = format!("flex-agent-absent-{}", std::process::id());
    let mut child = Command::new(env!("CARGO_BIN_EXE_flex-mcp"))
        .args(["--agent-pipe", &name])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        json!({"id": 42, "method": "tools/call", "params": {"name": "sim_state"}})
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["id"], 42);
    assert_eq!(reply["error"]["code"], -32001);
    assert!(reply.get("result").is_none());
}
