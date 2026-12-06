use flex_agent::{call_live_tool, handle_request};
use flex_physics::{Scenario, Simulation};
use serde_json::{Value, json};

#[test]
fn live_step_hook_runs_only_after_validation_and_stops_before_a_failed_step() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    let mut calls = 0;
    let error = flex_agent::call_live_step_with_hook(&mut sim, json!({"steps": 1}), |_| {
        calls += 1;
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error.code, "not_paused");
    sim.set_paused(true);
    for arguments in [
        json!({"steps": 0}),
        json!({"steps": 61}),
        json!({"other": 1}),
    ] {
        assert!(
            flex_agent::call_live_step_with_hook(&mut sim, arguments, |_| {
                calls += 1;
                Ok(())
            })
            .is_err()
        );
    }
    assert_eq!(calls, 0);

    let error = flex_agent::call_live_step_with_hook(&mut sim, json!({"steps": 3}), |sim| {
        calls += 1;
        if calls == 2 {
            return Err(flex_agent::ToolError::new("boundary_failed", "test"));
        }
        sim.set_gravity([0.0, -2.0, 0.0])
            .map_err(flex_agent::ToolError::from)
    })
    .unwrap_err();
    assert_eq!(error.code, "boundary_failed");
    assert_eq!(error.data.unwrap()["steps_completed"], 1);
    assert_eq!(calls, 2);
    assert_eq!(sim.diagnostics().steps, 1);
    assert_eq!(sim.gravity(), [0.0, -2.0, 0.0]);
    assert!(sim.is_paused());
}

#[test]
fn live_after_step_error_reports_the_completed_step() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    sim.set_paused(true);
    let error = flex_agent::call_live_step_with_hooks(
        &mut sim,
        json!({"steps": 3}),
        |_| Ok(()),
        |sim| {
            assert_eq!(sim.diagnostics().steps, 1);
            Err(flex_agent::ToolError::new("observer_failed", "test"))
        },
    )
    .unwrap_err();
    assert_eq!(error.code, "observer_failed");
    assert_eq!(error.data.unwrap()["steps_completed"], 1);
    assert_eq!(sim.diagnostics().steps, 1);
}

#[test]
fn live_player_control_and_platform_limits_use_the_authoritative_world() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    assert_eq!(
        call_live_tool(
            &mut sim,
            "sim_control",
            json!({ "move_x": 1, "jump": false })
        )
        .unwrap_err()
        .code,
        "no_controller"
    );
    call_live_tool(
        &mut sim,
        "sim_create",
        json!({
            "gravity": [0, 0, 0], "controller": {}, "platforms": [{}]
        }),
    )
    .unwrap();
    let state = call_live_tool(
        &mut sim,
        "sim_control",
        json!({ "move_x": 1, "jump": false }),
    )
    .unwrap();
    assert_eq!(state["diagnostics"]["steps"], 0);
    assert_eq!(state["controller"]["input"]["move_x"], 1.0);
    assert_eq!(state["platforms"].as_array().unwrap().len(), 1);
    assert_eq!(
        call_live_tool(
            &mut sim,
            "sim_create",
            json!({ "platforms": vec![json!({}); 65] })
        )
        .unwrap_err()
        .code,
        "limit_exceeded"
    );
    call_live_tool(&mut sim, "sim_pause", json!({ "paused": true })).unwrap();
    call_live_tool(&mut sim, "sim_step", json!({ "steps": 60 })).unwrap();
    let state = call_live_tool(&mut sim, "sim_state", json!({})).unwrap();
    assert!(
        state["boxes"][0]["pose"]["translation"][0]
            .as_f64()
            .unwrap()
            > 4.0
    );
    let listed = handle_request(json!({ "id": 1, "method": "tools/list" }), true, |_, _| {
        panic!("not a command")
    })
    .unwrap();
    assert!(
        listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "sim_control")
    );
}

#[test]
fn live_abilities_are_granted_and_kept_by_sim_reset() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    assert_eq!(
        call_live_tool(&mut sim, "sim_set_abilities", json!({ "stick": true }))
            .unwrap_err()
            .code,
        "no_controller"
    );
    call_live_tool(&mut sim, "sim_create", json!({ "controller": {} })).unwrap();
    let state = call_live_tool(
        &mut sim,
        "sim_set_abilities",
        json!({ "squeeze": true, "stick": true }),
    )
    .unwrap();
    let expected = json!({ "squeeze": true, "stick": true, "heavy": false });
    assert_eq!(state["controller"]["abilities"], expected);
    call_live_tool(
        &mut sim,
        "sim_control",
        json!({ "move_x": 0, "jump": false, "squeeze": true }),
    )
    .unwrap();
    call_live_tool(&mut sim, "sim_pause", json!({ "paused": true })).unwrap();
    let stepped = call_live_tool(&mut sim, "sim_step", json!({ "steps": 2 })).unwrap();
    assert_eq!(stepped["controller"]["squeezed"], true);
    let reset = call_live_tool(&mut sim, "sim_reset", json!({})).unwrap();
    assert_eq!(reset["controller"]["abilities"], expected);
    assert_eq!(reset["controller"]["squeezed"], false);
}

#[test]
fn live_resources_are_closed_validated_bounded_and_separate_from_tools() {
    use flex_agent::{ToolError, handle_request_with_resources, measurements};
    let request = |params: Value, live, result: Result<Value, ToolError>| {
        handle_request_with_resources(
            json!({"id": 9, "method": "resources/read", "params": params}),
            live,
            |_, _| panic!("resources must never execute tools"),
            |uri| {
                assert_eq!(uri, measurements::PACING_URI);
                result.clone()
            },
        )
        .unwrap()
    };
    let value = json!({"source": "live", "status": "not_started", "active": null});
    let reply = request(
        json!({"uri": measurements::PACING_URI}),
        true,
        Ok(value.clone()),
    );
    let content = &reply["result"]["contents"][0];
    assert_eq!(content["uri"], measurements::PACING_URI);
    assert_eq!(content["mimeType"], "application/json");
    assert_eq!(
        serde_json::from_str::<Value>(content["text"].as_str().unwrap()).unwrap(),
        value
    );
    for params in [
        json!({"uri": measurements::PACING_URI, "path": "secret"}),
        json!({"uri": 1}),
        json!({"uri": "measurements://live/pacing/../memory"}),
    ] {
        let reply = handle_request_with_resources(
            json!({"id": 9, "method": "resources/read", "params": params}),
            true,
            |_, _| panic!("not a tool"),
            |_| panic!("invalid or unknown URI must not call the host"),
        )
        .unwrap();
        assert!(reply["error"]["code"].is_i64());
    }
    let unavailable = request(
        json!({"uri": measurements::PACING_URI}),
        true,
        Err(ToolError::new("live_unavailable", "not initialized")),
    );
    assert_eq!(unavailable["error"]["code"], -32003);
    assert!(
        unavailable["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("live_unavailable:")
    );
    let oversized = request(
        json!({"uri": measurements::PACING_URI}),
        true,
        Ok(json!({"data": "x".repeat(measurements::MAX_RESOURCE_BYTES)})),
    );
    assert!(
        oversized["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("measurement_limit_exceeded:")
    );
    for uri in [measurements::PACING_URI, measurements::MEMORY_URI] {
        let headless = handle_request_with_resources(
            json!({"id": 9, "method": "resources/read", "params": {"uri": uri}}),
            false,
            |_, _| panic!("not a tool"),
            |_| panic!("headless must not fabricate live data"),
        )
        .unwrap();
        assert!(
            headless["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with("live_required:")
        );
    }
    let listed = handle_request(
        json!({"id": 1, "method": "resources/list"}),
        true,
        |_, _| panic!("discovery is immutable"),
    )
    .unwrap();
    let resources = listed["result"]["resources"].as_array().unwrap();
    assert_eq!(
        resources
            .iter()
            .filter(|r| r["uri"].as_str().unwrap().starts_with("measurements://"))
            .count(),
        2
    );
}

#[test]
fn memory_resource_propagates_host_errors_without_a_success_payload() {
    let reply = flex_agent::handle_request_with_resources(
        json!({"id": 2, "method": "resources/read", "params": {"uri": flex_agent::measurements::MEMORY_URI}}),
        true,
        |_, _| panic!("not a tool"),
        |_| Err(flex_agent::ToolError::new("memory_unavailable", "OS counter read failed")),
    ).unwrap();
    assert!(reply.get("result").is_none());
    assert_eq!(reply["error"]["code"], -32003);
    assert!(
        reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("memory_unavailable")
    );
}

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
fn live_scene_loading_rebuilds_joints_and_preserves_pause() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    call_live_tool(&mut sim, "sim_pause", json!({"paused": true})).unwrap();
    let loaded = call_live_tool(
        &mut sim,
        "sim_load_scene",
        json!({"example": "two-link-chain"}),
    )
    .unwrap();
    assert_eq!(loaded["scene"]["body_ids"], json!(["link_a", "link_b"]));
    assert_eq!(loaded["scene"]["joint_ids"], json!(["shoulder", "elbow"]));
    assert_eq!(loaded["scene"]["joint_count"], 2);
    assert_eq!(sim.joint_ids().count(), 2);
    assert!(sim.is_paused());
    let initial = call_live_tool(&mut sim, "sim_state", json!({})).unwrap();

    call_live_tool(&mut sim, "sim_step", json!({"steps": 60})).unwrap();
    let stepped = call_live_tool(&mut sim, "sim_state", json!({})).unwrap();
    assert_ne!(stepped["boxes"], initial["boxes"]);
    assert!(
        stepped["boxes"][0]["pose"]["translation"][1]
            .as_f64()
            .unwrap()
            > 2.9
    );
    call_live_tool(&mut sim, "sim_reset", json!({})).unwrap();
    assert_eq!(
        call_live_tool(&mut sim, "sim_state", json!({})).unwrap(),
        initial
    );
    assert_eq!(sim.joint_ids().count(), 2);
    assert!(sim.is_paused());

    call_live_tool(&mut sim, "sim_create", json!({"boxes": []})).unwrap();
    call_live_tool(&mut sim, "sim_reset", json!({})).unwrap();
    assert_eq!(sim.joint_ids().count(), 0);
    assert!(sim.is_paused());
    call_live_tool(&mut sim, "sim_pause", json!({"paused": false})).unwrap();
    let document: Value = serde_json::from_str(
        flex_scene::EXAMPLES
            .iter()
            .find(|example| example.id == "two-link-chain")
            .unwrap()
            .source,
    )
    .unwrap();
    call_live_tool(&mut sim, "sim_load_scene", json!({"scene": document})).unwrap();
    assert!(!sim.is_paused());
    assert_eq!(sim.joint_ids().count(), 2);

    let spherical = call_live_tool(
        &mut sim,
        "sim_load_scene",
        json!({"scene": {
            "format": "flex-scene", "version": 1,
            "bodies": [{"id": "bob", "center": [0, 3, 0]}],
            "joints": [{"id": "pivot", "kind": "spherical", "body1": "world", "body2": "bob",
                        "anchor1": [0, 3, 0], "anchor2": [0, 0, 0]}]
        }}),
    )
    .unwrap();
    assert_eq!(spherical["scene"]["joint_ids"], json!(["pivot"]));
    assert_eq!(sim.joint_ids().count(), 1);
    assert!(!sim.is_paused());
    call_live_tool(&mut sim, "sim_reset", json!({})).unwrap();
    assert_eq!(sim.joint_ids().count(), 1);
}

#[test]
fn live_scene_rejections_keep_the_world_and_enforce_budgets_without_model_io() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    call_live_tool(&mut sim, "sim_pause", json!({"paused": true})).unwrap();
    call_live_tool(
        &mut sim,
        "sim_load_scene",
        json!({"example": "two-link-chain"}),
    )
    .unwrap();
    let before = call_live_tool(&mut sim, "sim_state", json!({})).unwrap();
    let too_many_bodies: Vec<_> = (0..65).map(|i| json!({"id": format!("box{i}")})).collect();
    for (arguments, code) in [
        (json!({}), "invalid_arguments"),
        (
            json!({"scene": {}, "example": "default"}),
            "invalid_arguments",
        ),
        (json!({"example": "missing"}), "unknown_example"),
        (
            json!({"scene": {"format": "flex-scene", "version": 2}}),
            "invalid_scene",
        ),
        (
            json!({"scene": {"format": "flex-scene", "version": 1, "bodies": too_many_bodies}}),
            "limit_exceeded",
        ),
        (
            json!({"scene": {
                "format": "flex-scene", "version": 1, "platforms": vec![json!({}); 65]
            }}),
            "limit_exceeded",
        ),
    ] {
        assert_eq!(
            call_live_tool(&mut sim, "sim_load_scene", arguments)
                .unwrap_err()
                .code,
            code
        );
        assert_eq!(
            call_live_tool(&mut sim, "sim_state", json!({})).unwrap(),
            before
        );
        assert!(sim.is_paused());
        assert_eq!(sim.joint_ids().count(), 2);
    }

    let error = call_live_tool(
        &mut sim,
        "sim_load_scene",
        json!({"scene": {
            "format": "flex-scene", "version": 1,
            "meshes": [{"model": "models/example.glb"}]
        }}),
    )
    .unwrap_err();
    assert_eq!(error.code, "invalid_scene");
    let errors = &error.data.unwrap()["errors"];
    assert_eq!(errors[0]["code"], "model_unavailable");
    assert_eq!(errors[0]["path"], "/meshes/0/model");
    assert_eq!(
        call_live_tool(&mut sim, "sim_state", json!({})).unwrap(),
        before
    );

    let error = call_live_tool(
        &mut sim,
        "sim_load_scene",
        json!({"scene": {
            "format": "flex-scene", "version": 1,
            "bodies": [{"id": "a", "mass": -1}, {"id": "a"}],
            "joints": [{"kind": "spherical", "body1": "a", "body2": "missing"}]
        }}),
    )
    .unwrap_err();
    assert_eq!(error.code, "invalid_scene");
    let errors = error.data.unwrap()["errors"].as_array().unwrap().clone();
    for (code, path) in [
        ("invalid_value", "/bodies/0/mass"),
        ("duplicate_id", "/bodies/1/id"),
        ("unknown_body", "/joints/0/body2"),
    ] {
        assert!(
            errors
                .iter()
                .any(|e| e["code"] == code && e["path"] == path)
        );
    }
    assert_eq!(
        call_live_tool(&mut sim, "sim_state", json!({})).unwrap(),
        before
    );

    let bodies: Vec<_> = (0..64).map(|i| json!({"id": format!("box{i}")})).collect();
    let loaded = call_live_tool(
        &mut sim,
        "sim_load_scene",
        json!({"scene": {
            "format": "flex-scene", "version": 1,
            "bodies": bodies, "platforms": vec![json!({}); 64]
        }}),
    )
    .unwrap();
    assert_eq!(loaded["box_count"], 64);
    assert_eq!(loaded["platforms"].as_array().unwrap().len(), 64);
    assert!(sim.is_paused());
}

#[test]
fn live_discovery_advertises_scene_loading_but_not_headless_recording() {
    let result = handle_request(json!({"id": 7, "method": "tools/list"}), true, |_, _| {
        panic!("discovery must not execute")
    })
    .unwrap();
    let tools = result["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "sim_pause"));
    let load = tools
        .iter()
        .find(|t| t["name"] == "sim_load_scene")
        .unwrap();
    assert!(
        load["inputSchema"]["properties"]["scene"]["description"]
            .as_str()
            .unwrap()
            .contains("64 bodies")
    );
    assert!(!tools.iter().any(|t| t["name"] == "sim_record"
        || t["name"] == "sim_replay"
        || t["name"] == "sim_evaluate"));
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    let before = sim.diagnostics();
    assert_eq!(
        call_live_tool(
            &mut sim,
            "sim_evaluate",
            json!({
                "candidates": [{ "scenario": {} }],
                "objective": { "metric": "max_speed_mps", "goal": "minimize" }
            })
        )
        .unwrap_err()
        .code,
        "unsupported_live_tool"
    );
    assert_eq!(sim.diagnostics(), before);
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
            controller: Some(flex_physics::ControllerSpec::default()),
            platforms: vec![flex_physics::PlatformSpec {
                center: [8.0, 1.0, 0.0],
                ..flex_physics::PlatformSpec::default()
            }],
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
        (7, "sim_control", json!({ "move_x": 1, "jump": false })),
        (8, "sim_step", json!({ "steps": 1 })),
        (9, "sim_state", json!({})),
        (10, "sim_load_scene", json!({"example": "two-link-chain"})),
        (11, "sim_step", json!({"steps": 2})),
        (12, "sim_reset", json!({})),
        (13, "sim_state", json!({})),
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
        13,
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
    assert_eq!(
        replies[6]["result"]["structuredContent"]["controller"]["input"]["move_x"],
        1.0
    );
    assert_eq!(
        replies[6]["result"]["structuredContent"]["diagnostics"]["steps"],
        5
    );
    assert_eq!(
        replies[8]["result"]["structuredContent"]["platforms"][0]["pose"]["translation"],
        json!([8.0, 1.0, 0.0])
    );
    assert!(
        replies[8]["result"]["structuredContent"]["boxes"][0]["linear_velocity"][0]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert_eq!(
        replies[9]["result"]["structuredContent"]["scene"]["joint_count"],
        2
    );
    assert_eq!(
        replies[10]["result"]["structuredContent"]["steps_completed"],
        2
    );
    assert_eq!(
        replies[12]["result"]["structuredContent"]["diagnostics"]["steps"],
        0
    );
    drop(listener);
    let sim = owner.join().unwrap();
    assert_eq!(sim.diagnostics().steps, 0);
    assert_eq!(sim.box_ids().count(), 2);
    assert_eq!(sim.joint_ids().count(), 2);
    assert!(flex_agent::pipe::exchange(&name, json!({"id": 9, "method": "ping"})).is_err());
}

#[test]
fn live_catalog_uses_static_resources_and_never_invokes_the_simulation() {
    let mut headless = flex_agent::Server::new();
    for (method, params) in [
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

#[test]
fn frame_capture_is_live_only_bounded_and_never_a_headless_success() {
    use flex_agent::capture::{self, CameraInfo, CapturedFrame};
    let call = |args: Value| json!({"id": 3, "method": "tools/call", "params": {"name": "frame_capture", "arguments": args}});
    let mut headless = flex_agent::Server::new();
    let tools = headless
        .handle(json!({"id": 1, "method": "tools/list"}))
        .unwrap();
    assert!(
        !tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "frame_capture")
    );
    let reply = headless.handle(call(json!({}))).unwrap();
    assert_eq!(reply["result"]["isError"], true);
    assert_eq!(
        reply["result"]["structuredContent"]["error"]["code"],
        "live_required"
    );
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    assert_eq!(
        call_live_tool(&mut sim, "frame_capture", json!({}))
            .unwrap_err()
            .code,
        "capture_unavailable"
    );
    let tools = handle_request(
        json!({"id": 1, "method": "tools/list"}),
        true,
        |_, _| unreachable!(),
    )
    .unwrap();
    let tool = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "frame_capture")
        .unwrap()
        .clone();
    assert_eq!(
        tool["inputSchema"]["properties"]["max_side"]["maximum"],
        256
    );
    for (args, code) in [
        (json!({"max_side": 257}), "invalid_arguments"),
        (json!({"max_side": 8}), "invalid_arguments"),
        (json!({"scale": 2}), "invalid_arguments"),
    ] {
        let reply = handle_request(call(args), true, |_, a| {
            capture::parse_request(a).map(|_| unreachable!())
        })
        .unwrap();
        assert_eq!(reply["result"]["structuredContent"]["error"]["code"], code);
    }
    let request = capture::parse_request(Value::Null).unwrap();
    assert_eq!((request.max_side, request.include_depth), (256, true));
    // Worst case: maximum side, square window, noisy color and depth.
    let [width, height] = capture::capture_size([4096, 4096], request.max_side).unwrap();
    let pixels = (width * height) as usize;
    let frame = CapturedFrame {
        width,
        height,
        window_size: [4096, 4096],
        rgba: (0..pixels * 4).map(|i| (i * 7919 % 251) as u8).collect(),
        // Every 997th value is the cleared background (exactly 1.0).
        depth: Some((0..pixels).map(|i| (i % 997) as f32 / 996.0).collect()),
        camera: CameraInfo {
            eye: [0.0, 2.0, 8.0],
            target: [0.0, 2.0, 0.0],
            half_height_m: 4.0,
            near_m: 0.1,
            far_m: 100.0,
        },
        steps: 5,
        simulated_seconds: 5.0 / 60.0,
        paused: true,
    };
    let expected_depth = capture::base64(
        &frame
            .depth
            .as_ref()
            .unwrap()
            .iter()
            .flat_map(|d| d.to_le_bytes())
            .collect::<Vec<_>>(),
    );
    assert_eq!(expected_depth.len(), pixels * 4 / 3 * 4 + 4);
    let background = (0..pixels).filter(|i| i % 997 == 996).count();
    assert!(background > 0);
    // Every negotiated version must reach color and depth through `content`
    // alone; structuredContent only exists from 2025-06-18.
    for version in flex_agent::PROTOCOL_VERSIONS {
        let init = handle_request(
            json!({"id": 1, "method": "initialize", "params": {"protocolVersion": version}}),
            true,
            |_, _| unreachable!(),
        )
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], version);
        let reply = handle_request(call(json!({})), true, |name, _| {
            assert_eq!(name, "frame_capture");
            capture::result(&frame)
        })
        .unwrap();
        let bytes = serde_json::to_vec(&reply).unwrap();
        assert!(
            bytes.len() < 1024 * 1024,
            "{version}: {} bytes exceed the IPC frame",
            bytes.len()
        );
        let result = &reply["result"];
        assert_eq!(result["isError"], false);
        assert_eq!(result["content"].as_array().unwrap().len(), 2);
        assert_eq!(result["content"][0]["type"], "image");
        assert_eq!(result["content"][0]["mimeType"], "image/png");
        assert!(
            result["content"][0]["data"]
                .as_str()
                .unwrap()
                .starts_with("iVBORw0KGgo")
        );
        assert_eq!(result["content"][1]["type"], "text");
        let text: Value =
            serde_json::from_str(result["content"][1]["text"].as_str().unwrap()).unwrap();
        let depth = &text["depth"];
        assert_eq!(depth["data"].as_str().unwrap(), expected_depth, "{version}");
        assert_eq!(depth["covered_pixels"], pixels - background);
        assert_eq!(depth["min"], 0.0);
        assert!(depth["max"].as_f64().unwrap() < 1.0);
        assert_eq!(text["color"]["content_index"], 0);
        assert!(text["color"].get("data").is_none());
        assert_eq!(text["physics"]["steps"], 5);
        let structured = &result["structuredContent"];
        assert!(structured["depth"].get("data").is_none());
        assert_eq!(structured["depth"]["data_in"], "content[1].text");
        assert!(structured["color"].get("data").is_none());
        let mut summary = text.clone();
        summary["depth"].as_object_mut().unwrap().remove("data");
        summary["depth"]["data_in"] = json!("content[1].text");
        let structured: Value = serde_json::from_str(&structured.to_string()).unwrap();
        assert_eq!(structured, summary);
    }
    // A running simulation is rejected before execution reaches the renderer,
    // with the code readable from the text content for older clients.
    let reply = handle_request(call(json!({})), true, |_, _| {
        capture::require_paused(false).map(|_| unreachable!())
    })
    .unwrap();
    let result = &reply["result"];
    assert_eq!(result["isError"], true);
    let error: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["error"]["code"], "simulation_running");
    assert!(capture::require_paused(true).is_ok());
}

#[test]
fn media_tools_are_live_only_and_reject_unsafe_paths() {
    let call = |name: &str, args: Value| json!({"id": 3, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let mut headless = flex_agent::Server::new();
    let tools = headless
        .handle(json!({"id": 1, "method": "tools/list"}))
        .unwrap();
    let live_tools = handle_request(
        json!({"id": 1, "method": "tools/list"}),
        true,
        |_, _| unreachable!(),
    )
    .unwrap();
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    for name in ["frame_screenshot", "frame_record"] {
        assert!(
            !tools["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == name)
        );
        let reply = headless
            .handle(call(name, json!({"path": "x.png", "action": "start"})))
            .unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert_eq!(
            reply["result"]["structuredContent"]["error"]["code"],
            "live_required"
        );
        assert_eq!(
            call_live_tool(&mut sim, name, json!({})).unwrap_err().code,
            "capture_unavailable"
        );
        assert!(
            live_tools["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == name)
        );
    }
    let existing = "Cargo.toml.png";
    std::fs::write(existing, b"keep").unwrap();
    for (name, args, code) in [
        (
            "frame_screenshot",
            json!({"path": "..\\x.png"}),
            "invalid_arguments",
        ),
        (
            "frame_screenshot",
            json!({"path": "C:\\x.png"}),
            "invalid_arguments",
        ),
        (
            "frame_screenshot",
            json!({"path": "x.gif"}),
            "invalid_arguments",
        ),
        ("frame_screenshot", json!({"path": existing}), "file_exists"),
        (
            "frame_record",
            json!({"action": "start"}),
            "invalid_arguments",
        ),
        (
            "frame_record",
            json!({"action": "stop", "path": "x.png"}),
            "invalid_arguments",
        ),
        (
            "frame_record",
            json!({"action": "start", "path": existing}),
            "file_exists",
        ),
    ] {
        let reply = handle_request(call(name, args), true, |tool, a| {
            if tool == "frame_screenshot" {
                flex_agent::media::parse_screenshot(a).map(|_| unreachable!())
            } else {
                flex_agent::media::parse_record(a).map(|_| unreachable!())
            }
        })
        .unwrap();
        assert_eq!(reply["result"]["structuredContent"]["error"]["code"], code);
    }
    assert_eq!(std::fs::read(existing).unwrap(), b"keep");
    std::fs::remove_file(existing).unwrap();
}
