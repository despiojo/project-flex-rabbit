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
    assert_eq!(
        r["result"]["capabilities"],
        json!({
            "tools": { "listChanged": false },
            "resources": { "subscribe": false, "listChanged": false },
            "prompts": { "listChanged": false }
        })
    );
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
        if name == "sim_control" {
            call(&mut server, "sim_create", json!({ "controller": {} }));
            assert_eq!(
                call(&mut server, name, json!({ "move_x": 0, "jump": false }))["isError"],
                false
            );
            continue;
        }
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
        } else if name == "sim_load_scene" {
            json!({ "example": "default" })
        } else if name == "sim_evaluate" {
            json!({
                "candidates": [{ "scenario": {} }],
                "objective": { "metric": "max_speed_mps", "goal": "minimize" }
            })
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
            "static_contact_frequency_hz": 240.0,
            "boxes": [{ "center": [0.0, 3.0, 0.0], "ccd": true, "soft_ccd_prediction": 0.1 }]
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
        json!({ "center": [1.0, 4.0, 0.0], "soft_ccd_prediction": 0.2 }),
    );
    let recording =
        call(&mut server, "sim_record", json!({ "action": "stop" }))["structuredContent"].clone();
    assert_eq!(recording["engine_version"], flex_physics::ENGINE_VERSION);
    assert_eq!(recording["commands"].as_array().unwrap().len(), 3);
    assert_eq!(
        recording["initial_scenario"]["static_contact_frequency_hz"],
        240.0
    );
    assert!(
        (recording["initial_scenario"]["boxes"][0]["soft_ccd_prediction"]
            .as_f64()
            .unwrap()
            - 0.1)
            .abs()
            < 1e-6
    );
    let recorded_state = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();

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
    assert_eq!(first["final_state"], recorded_state);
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
fn resource_catalog_is_closed_bounded_and_uses_published_contracts() {
    let mut server = Server::new();
    let listed = request(&mut server, 1, "resources/list", json!({ "_meta": {} }));
    assert!(listed["result"].get("nextCursor").is_none());
    let resources = listed["result"]["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 19);
    let mut uris = std::collections::BTreeSet::new();
    for resource in resources {
        let uri = resource["uri"].as_str().unwrap();
        assert!(uris.insert(uri));
        let read = request(&mut server, 2, "resources/read", json!({ "uri": uri }));
        let contents = read["result"]["contents"].as_array().unwrap();
        assert_eq!(contents.len(), 1);
        assert_eq!(contents[0]["uri"], uri);
        assert_eq!(contents[0]["mimeType"], resource["mimeType"]);
        let text = contents[0]["text"].as_str().unwrap();
        assert!(!text.is_empty());
        assert!(text.len() <= 65_536);
    }
    let read = request(
        &mut server,
        3,
        "resources/read",
        json!({ "uri": "flex://schemas/tool-inputs" }),
    );
    let schemas: Value =
        serde_json::from_str(read["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    for tool in flex_agent::tool_definitions().as_array().unwrap() {
        assert_eq!(schemas[tool["name"].as_str().unwrap()], tool["inputSchema"]);
    }
    let read = request(
        &mut server,
        4,
        "resources/read",
        json!({ "uri": "flex://scenarios/default" }),
    );
    let scenario: Value =
        serde_json::from_str(read["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    let default_state = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    assert_eq!(call(&mut server, "sim_create", scenario)["isError"], false);
    assert_eq!(
        call(&mut server, "sim_state", json!({}))["structuredContent"],
        default_state
    );
    let adr = request(
        &mut server,
        5,
        "resources/read",
        json!({ "uri": "flex://adr/0005" }),
    );
    assert_eq!(
        adr["result"]["contents"][0]["text"],
        include_str!("../../../docs/adr/0005-interfaz-agentic.md")
    );
    let plugins = request(
        &mut server,
        7,
        "resources/read",
        json!({"uri": "flex://adr/0006"}),
    );
    assert_eq!(
        plugins["result"]["contents"][0]["text"],
        include_str!("../../../docs/adr/0006-plugins-nativos.md")
    );
    assert_eq!(
        request(&mut server, 6, "resources/templates/list", Value::Null)["result"],
        json!({ "resourceTemplates": [] })
    );
}

#[test]
fn prompts_are_discoverable_and_validate_string_arguments() {
    let mut server = Server::new();
    let listed = request(&mut server, 1, "prompts/list", Value::Null);
    assert!(listed["result"].get("nextCursor").is_none());
    let prompts = listed["result"]["prompts"].as_array().unwrap();
    assert_eq!(prompts.len(), 2);
    for prompt in prompts {
        let args = if prompt["name"] == "review-architecture" {
            json!({ "adr": "0006" })
        } else {
            json!({})
        };
        let r = request(
            &mut server,
            2,
            "prompts/get",
            json!({
                "name": prompt["name"], "arguments": args
            }),
        );
        assert_eq!(r["result"]["messages"][0]["role"], "user");
        assert_eq!(r["result"]["messages"][0]["content"]["type"], "text");
        assert!(
            !r["result"]["messages"][0]["content"]["text"]
                .as_str()
                .unwrap()
                .is_empty()
        );
        if prompt["name"] == "review-architecture" {
            assert!(
                r["result"]["messages"][0]["content"]["text"]
                    .as_str()
                    .unwrap()
                    .contains(include_str!("../../../docs/adr/0006-plugins-nativos.md"))
            );
        }
    }
    for steps in ["1", "36000"] {
        let r = request(
            &mut server,
            3,
            "prompts/get",
            json!({
                "name": "headless-experiment", "arguments": { "steps": steps }, "_meta": {}
            }),
        );
        assert!(r.get("error").is_none(), "{r}");
        assert!(
            r["result"]["messages"][0]["content"]["text"]
                .as_str()
                .unwrap()
                .contains(&format!("{{\"steps\":{steps}}}"))
        );
    }
    for steps in ["", "0", "36001", "-1", "+1", "1.5", " 60", "4294967296"] {
        let r = request(
            &mut server,
            4,
            "prompts/get",
            json!({
                "name": "headless-experiment", "arguments": { "steps": steps }
            }),
        );
        assert_eq!(r["error"]["code"], -32602, "{r}");
        assert!(r["error"]["message"].as_str().unwrap().contains("steps"));
    }
}

#[test]
fn discovery_errors_are_actionable_and_reads_preserve_state_and_recording() {
    let mut server = Server::new();
    call(&mut server, "sim_record", json!({ "action": "start" }));
    call(&mut server, "sim_step", json!({ "steps": 17 }));
    let before = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    for uri in [
        "file:///C:/secret",
        "flex://adr/../0005",
        "flex://scenarios/saved",
    ] {
        let r = request(&mut server, 1, "resources/read", json!({ "uri": uri }));
        assert_eq!(r["error"]["code"], -32002);
        assert!(
            r["error"]["message"]
                .as_str()
                .unwrap()
                .contains("resources/list")
        );
    }
    for (method, params) in [
        ("resources/list", json!({ "cursor": "anything" })),
        ("resources/templates/list", json!({ "cursor": "" })),
        ("prompts/list", json!({ "cursor": "anything" })),
        ("resources/list", json!({ "path": "." })),
        ("resources/read", json!({})),
        ("resources/read", json!({ "uri": 5 })),
        ("prompts/get", json!({ "name": "unknown" })),
        ("prompts/get", json!({ "name": "review-architecture" })),
        (
            "prompts/get",
            json!({ "name": "review-architecture", "arguments": { "adr": "../0005" } }),
        ),
        (
            "prompts/get",
            json!({ "name": "headless-experiment", "arguments": { "steps": 600 } }),
        ),
        (
            "prompts/get",
            json!({ "name": "headless-experiment", "arguments": { "steps": "1".repeat(129) } }),
        ),
        (
            "prompts/get",
            json!({ "name": "headless-experiment", "arguments": { "path": "." } }),
        ),
    ] {
        let r = request(&mut server, 2, method, params);
        assert_eq!(r["error"]["code"], -32602, "{r}");
        assert!(!r["error"]["message"].as_str().unwrap().is_empty());
    }
    let resources =
        request(&mut server, 3, "resources/list", Value::Null)["result"]["resources"].clone();
    for resource in resources.as_array().unwrap() {
        assert!(
            request(
                &mut server,
                4,
                "resources/read",
                json!({ "uri": resource["uri"] })
            )
            .get("error")
            .is_none()
        );
    }
    for arguments in [json!({}), json!({ "steps": "60" })] {
        assert!(
            request(
                &mut server,
                5,
                "prompts/get",
                json!({
                    "name": "headless-experiment", "arguments": arguments
                })
            )
            .get("error")
            .is_none()
        );
    }
    assert!(
        request(
            &mut server,
            6,
            "prompts/get",
            json!({
                "name": "review-architecture", "arguments": { "adr": "0005" }
            })
        )
        .get("error")
        .is_none()
    );
    assert_eq!(
        call(&mut server, "sim_state", json!({}))["structuredContent"],
        before
    );
    let recording = call(&mut server, "sim_record", json!({ "action": "stop" }));
    assert_eq!(recording["isError"], false);
    assert_eq!(
        recording["structuredContent"]["commands"],
        json!([
            { "name": "sim_step", "arguments": { "steps": 17 } }
        ])
    );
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
        json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list" }),
        json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/read", "params": { "uri": "flex://scenarios/default" } }),
        json!({ "jsonrpc": "2.0", "id": 5, "method": "prompts/list" }),
        json!({ "jsonrpc": "2.0", "id": 6, "method": "prompts/get", "params": { "name": "headless-experiment" } }),
        json!({ "jsonrpc": "2.0", "id": 7, "method": "resources/templates/list" }),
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
    assert_eq!(lines.len(), 7);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["id"], 2);
    assert_eq!(
        lines[1]["result"]["structuredContent"]["steps_completed"],
        60
    );
    assert_eq!(
        lines[2]["result"]["resources"].as_array().unwrap().len(),
        19
    );
    assert_eq!(
        lines[3]["result"]["contents"][0]["mimeType"],
        "application/json"
    );
    assert_eq!(lines[4]["result"]["prompts"].as_array().unwrap().len(), 2);
    assert_eq!(lines[5]["result"]["messages"][0]["role"], "user");
    assert_eq!(lines[6]["result"]["resourceTemplates"], json!([]));
}

fn load(server: &mut Server, arguments: Value) -> Value {
    call(server, "sim_load_scene", arguments)
}

#[test]
fn scene_resources_publish_the_schema_and_every_gallery_example() {
    let mut server = Server::new();
    let read = |server: &mut Server, uri: &str| {
        request(server, 1, "resources/read", json!({ "uri": uri }))["result"]["contents"][0].clone()
    };
    let schema = read(&mut server, "flex://schemas/scene");
    assert_eq!(schema["mimeType"], "application/schema+json");
    assert_eq!(schema["text"], flex_scene::SCHEMA);
    assert_eq!(flex_scene::EXAMPLES.len(), 7);
    let before = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    let availability = read(&mut server, "flex://catalog/availability");
    let advertised: Vec<_> = availability["text"]
        .as_str()
        .unwrap()
        .split_once("siete ejemplos declarativos incorporados (")
        .unwrap()
        .1
        .split_once(')')
        .unwrap()
        .0
        .split(", ")
        .collect();
    let resources = request(&mut server, 2, "resources/list", json!({}));
    let discovered: Vec<_> = resources["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|resource| {
            resource["uri"]
                .as_str()
                .unwrap()
                .strip_prefix("flex://scenes/examples/")
        })
        .collect();
    let examples: Vec<_> = flex_scene::EXAMPLES
        .iter()
        .map(|example| example.id)
        .collect();
    assert_eq!(advertised, examples);
    assert_eq!(discovered, examples);
    for example in flex_scene::EXAMPLES {
        let content = read(
            &mut server,
            &format!("flex://scenes/examples/{}", example.id),
        );
        assert_eq!(content["mimeType"], "application/json");
        assert_eq!(content["text"], example.source, "{}", example.id);
    }
    assert_eq!(
        call(&mut server, "sim_state", json!({}))["structuredContent"],
        before
    );
    for uri in [
        "flex://scenes/examples/",
        "flex://scenes/examples/../default",
        "flex://scenes/examples/DEFAULT",
        "flex://schemas/scene.schema.json",
    ] {
        let r = request(&mut server, 2, "resources/read", json!({ "uri": uri }));
        assert_eq!(r["error"]["code"], -32002, "{uri}");
    }
    for example in flex_scene::EXAMPLES {
        let document: Value = serde_json::from_str(example.source).unwrap();
        let by_document = load(&mut server, json!({ "scene": document }));
        assert_eq!(
            by_document["isError"], false,
            "{}: {by_document}",
            example.id
        );
        let by_id = load(&mut server, json!({ "example": example.id }));
        assert_eq!(by_id["structuredContent"], by_document["structuredContent"]);
    }
}

#[test]
fn load_scene_builds_joints_resets_to_the_scene_and_create_discards_it() {
    let mut server = Server::new();
    let loaded = load(&mut server, json!({ "example": "two-link-chain" }));
    assert_eq!(loaded["isError"], false, "{loaded}");
    let scene = &loaded["structuredContent"]["scene"];
    assert_eq!(scene["name"], "two-link-chain");
    assert_eq!(scene["body_ids"], json!(["link_a", "link_b"]));
    assert_eq!(scene["joint_ids"], json!(["shoulder", "elbow"]));
    assert_eq!(scene["joint_count"], 2);
    assert_eq!(loaded["structuredContent"]["box_count"], 2);
    let initial = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();

    let stepped = call(&mut server, "sim_step", json!({ "steps": 120 }));
    assert_eq!(stepped["isError"], false, "{stepped}");
    let report = &stepped["structuredContent"];
    assert_eq!(report["diagnostics"]["fault"], Value::Null);
    // The shoulder pins link_a's left end at (0, 4): it swings, never falls freely.
    let state = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    let link_a = state["boxes"][0]["pose"]["translation"][1]
        .as_f64()
        .unwrap();
    assert!(link_a > 2.9, "link_a fell to y={link_a}");

    call(&mut server, "sim_reset", json!({}));
    assert_eq!(
        call(&mut server, "sim_state", json!({}))["structuredContent"],
        initial
    );

    call(&mut server, "sim_create", json!({ "boxes": [] }));
    call(&mut server, "sim_reset", json!({}));
    assert_eq!(
        call(&mut server, "sim_state", json!({}))["structuredContent"]["box_count"],
        0
    );
}

#[test]
fn invalid_scenes_report_accumulated_pointer_errors_and_keep_the_simulation() {
    let mut server = Server::new();
    load(&mut server, json!({ "example": "stack" }));
    let before = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    let rejected = load(
        &mut server,
        json!({ "scene": {
            "format": "flex-scene", "version": 1,
            "bodies": [{ "id": "a", "mass": -1 }, { "id": "a" }, { "id": "world" }],
            "joints": [{ "kind": "spherical", "body1": "a", "body2": "ghost" }]
        } }),
    );
    assert_eq!(rejected["isError"], true);
    let error = &rejected["structuredContent"]["error"];
    assert_eq!(error["code"], "invalid_scene");
    let errors: Vec<(String, String)> = error["data"]["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            assert!(!e["message"].as_str().unwrap().is_empty());
            (
                e["code"].as_str().unwrap().to_owned(),
                e["path"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let expected = [
        ("invalid_value", "/bodies/0/mass"),
        ("duplicate_id", "/bodies/1/id"),
        ("reserved_id", "/bodies/2/id"),
        ("unknown_body", "/joints/0/body2"),
    ];
    for (code, path) in expected {
        assert!(
            errors.iter().any(|(c, p)| c == code && p == path),
            "missing {code} at {path}: {errors:?}"
        );
    }

    for (arguments, code) in [
        (
            json!({ "scene": { "format": "flex-scene", "version": 2 } }),
            "invalid_scene",
        ),
        (json!({ "scene": [] }), "invalid_scene"),
        (json!({ "example": "missing" }), "unknown_example"),
        (json!({}), "invalid_arguments"),
        (
            json!({ "example": "default", "scene": {} }),
            "invalid_arguments",
        ),
        (json!({ "path": "scene.json" }), "invalid_arguments"),
    ] {
        let r = load(&mut server, arguments.clone());
        assert_eq!(
            r["structuredContent"]["error"]["code"], code,
            "{arguments}: {r}"
        );
    }
    let version = load(
        &mut server,
        json!({ "scene": { "format": "flex-scene", "version": 2 } }),
    );
    assert_eq!(
        version["structuredContent"]["error"]["data"]["errors"][0]["code"],
        "unsupported_version"
    );
    let too_large = load(
        &mut server,
        json!({ "scene": {
            "format": "flex-scene", "version": 1, "name": "x".repeat(flex_scene::MAX_SCENE_BYTES)
        } }),
    );
    assert_eq!(
        too_large["structuredContent"]["error"]["data"]["errors"][0]["code"],
        "too_large"
    );
    let too_many: Vec<Value> = (0..=flex_scene::MAX_BODIES)
        .map(|i| json!({ "id": format!("b{i}") }))
        .collect();
    let limit = load(
        &mut server,
        json!({ "scene": { "format": "flex-scene", "version": 1, "bodies": too_many } }),
    );
    assert_eq!(
        limit["structuredContent"]["error"]["data"]["errors"][0]["code"],
        "limit_exceeded"
    );
    assert_eq!(
        call(&mut server, "sim_state", json!({}))["structuredContent"],
        before
    );
}

#[test]
fn melt_ability_and_permeable_grates_work_and_replay_via_mcp() {
    let mut server = Server::new();
    let created = call(
        &mut server,
        "sim_create",
        json!({
            "boxes": [{ "center": [0, 0.5, 0], "half_extents": [0.3, 0.5, 0.3] }],
            "platforms": [{
                "center": [2.2, 1.5, 0],
                "half_extents": [0.25, 1.5, 0.5],
                "permeable": true
            }],
            "controller": { "body": 0, "melt_height_scale": 0.25 }
        }),
    );
    assert_eq!(created["isError"], false, "{created}");
    assert_eq!(created["structuredContent"]["platforms"][0]["permeable"], true);
    assert_eq!(
        created["structuredContent"]["controller"]["spec"]["melt_height_scale"],
        0.25
    );

    call(&mut server, "sim_record", json!({ "action": "start" }));
    let granted = call(&mut server, "sim_set_abilities", json!({ "melt": true }));
    assert_eq!(
        granted["structuredContent"]["controller"]["abilities"],
        json!({ "squeeze": false, "stick": false, "heavy": false, "melt": true })
    );
    call(
        &mut server,
        "sim_control",
        json!({ "move_x": 1.0, "jump": false, "melt": true }),
    );
    let stepped = call(&mut server, "sim_step", json!({ "steps": 120 }))["structuredContent"].clone();
    assert_eq!(stepped["controller"]["liquid"], true);
    let full = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    let player_x = full["boxes"][0]["pose"]["translation"][0].as_f64().unwrap();
    assert!(player_x > 3.0, "melted player crossed permeable grate: {player_x}");

    let recording = call(&mut server, "sim_record", json!({ "action": "stop" }))["structuredContent"].clone();
    let replay = call(&mut server, "sim_replay", json!({ "recording": recording }));
    assert_eq!(replay["isError"], false, "{replay}");
    assert_eq!(replay["structuredContent"]["final_state"], full);
}

#[test]
fn recordings_keep_scene_baselines_and_resolved_documents() {
    let mut server = Server::new();
    load(&mut server, json!({ "example": "two-link-chain" }));
    call(&mut server, "sim_record", json!({ "action": "start" }));
    call(&mut server, "sim_step", json!({ "steps": 30 }));
    call(&mut server, "sim_load_scene", json!({ "example": "stack" }));
    call(&mut server, "sim_step", json!({ "steps": 30 }));
    let expected = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    let recording =
        call(&mut server, "sim_record", json!({ "action": "stop" }))["structuredContent"].clone();
    let chain: Value = serde_json::from_str(flex_scene::EXAMPLES[4].source).unwrap();
    let stack: Value = serde_json::from_str(flex_scene::EXAMPLES[1].source).unwrap();
    assert!(recording.get("initial_scenario").is_none());
    assert_eq!(recording["initial_scene"], chain);
    assert_eq!(
        recording["commands"][1],
        json!({ "name": "sim_load_scene", "arguments": { "scene": stack } })
    );

    let mut other = Server::new();
    let replayed = call(&mut other, "sim_replay", json!({ "recording": recording }));
    assert_eq!(replayed["isError"], false, "{replayed}");
    assert_eq!(replayed["structuredContent"]["final_state"], expected);
    // The replayed baseline is the loaded scene, so reset rebuilds the stack.
    call(&mut other, "sim_reset", json!({}));
    assert_eq!(
        call(&mut other, "sim_state", json!({}))["structuredContent"]["box_count"],
        8
    );

    for initial in [
        json!({}),
        json!({ "initial_scenario": {}, "initial_scene": chain }),
    ] {
        let mut recording = json!({
            "schema_version": 1,
            "engine_version": flex_physics::ENGINE_VERSION,
            "commands": []
        });
        recording
            .as_object_mut()
            .unwrap()
            .extend(initial.as_object().unwrap().clone());
        let r = call(&mut other, "sim_replay", json!({ "recording": recording }));
        assert_eq!(
            r["structuredContent"]["error"]["code"], "invalid_recording",
            "{r}"
        );
    }

    call(&mut server, "sim_record", json!({ "action": "start" }));
    load(&mut server, json!({ "example": "missing" }));
    let invalidated = call(&mut server, "sim_record", json!({ "action": "stop" }));
    assert_eq!(
        invalidated["structuredContent"]["error"]["code"],
        "recording_invalidated"
    );
}

fn evaluate(server: &mut Server, arguments: Value) -> Value {
    call(server, "sim_evaluate", arguments)["structuredContent"].clone()
}

fn drop_from(y: f32) -> Value {
    json!({ "scenario": { "boxes": [{ "center": [0, y, 0] }] } })
}

#[test]
fn evaluate_ranks_candidates_by_the_declared_objective() {
    let mut server = Server::new();
    let arguments = json!({
        "candidates": [
            { "label": "mid", "scenario": { "boxes": [{ "center": [0, 2, 0] }] } },
            drop_from(5.0),
            drop_from(1.0),
            drop_from(2.0),
            { "example": "stack" }
        ],
        "steps": 1,
        "objective": { "metric": "final_max_center_y_m", "goal": "maximize" }
    });
    let r = evaluate(&mut server, arguments.clone());
    assert_eq!(r["objective"]["metric"], "final_max_center_y_m");
    assert_eq!(r["steps"], 1);
    assert_eq!(r["body_steps"], 4 + 8);
    let candidates = r["candidates"].as_array().unwrap();
    assert_eq!(candidates[0]["label"], "mid");
    assert_eq!(candidates[1]["label"], Value::Null);
    assert_eq!(candidates[4]["bodies"], 8);
    for c in candidates {
        assert_eq!(c["status"], "ok", "{c}");
        assert_eq!(c["metrics"]["steps_completed"], 1);
        assert_eq!(c["score"], c["metrics"]["final_max_center_y_m"]);
        for metric in flex_agent::evaluate::METRICS {
            assert!(
                c["metrics"][metric].as_f64().unwrap().is_finite(),
                "{metric}"
            );
        }
    }
    let stack_top = candidates[4]["score"].as_f64().unwrap();
    assert!(stack_top > 5.0, "{stack_top}");
    // Ties (candidates 0 and 3) keep input order; maximize sorts descending.
    assert_eq!(r["ranking"], json!([4, 1, 0, 3, 2]));
    assert_eq!(r["best"], 4);
    assert_eq!(candidates[2]["rank"], 5);
    assert_eq!(candidates[0]["score"], candidates[3]["score"]);
    assert_eq!(
        evaluate(&mut server, arguments),
        r,
        "evaluation is deterministic"
    );

    let r = evaluate(
        &mut server,
        json!({
            "candidates": [drop_from(5.0), drop_from(1.0)],
            "steps": 30,
            "objective": { "metric": "max_speed_mps", "goal": "minimize" }
        }),
    );
    assert_eq!(r["ranking"], json!([1, 0]));
    let fast = r["candidates"][0]["metrics"]["max_speed_mps"]
        .as_f64()
        .unwrap();
    let slow = r["candidates"][1]["metrics"]["max_speed_mps"]
        .as_f64()
        .unwrap();
    assert!(fast > slow && slow > 0.0, "{fast} {slow}");
}

#[test]
fn evaluate_rejects_unsupported_or_oversized_input_before_simulating() {
    let mut server = Server::new();
    let objective = json!({ "metric": "max_speed_mps", "goal": "minimize" });
    let many_boxes = json!({ "scenario": { "boxes": vec![json!({ "center": [0, 2, 0] }); 256] } });
    let cases = [
        (
            json!({ "candidates": [], "objective": objective }),
            "limit_exceeded",
            None,
        ),
        (
            json!({ "candidates": vec![json!({ "scenario": {} }); 17], "objective": objective }),
            "limit_exceeded",
            None,
        ),
        (
            json!({ "candidates": [{ "scenario": {} }], "steps": 0, "objective": objective }),
            "limit_exceeded",
            None,
        ),
        (
            json!({ "candidates": [{ "scenario": {} }], "steps": 3601, "objective": objective }),
            "limit_exceeded",
            None,
        ),
        (
            json!({ "candidates": [{ "scenario": {} }], "steps": 1.5, "objective": objective }),
            "invalid_arguments",
            None,
        ),
        (
            json!({ "candidates": [{ "scenario": {} }] }),
            "invalid_arguments",
            None,
        ),
        (
            json!({ "candidates": [{ "scenario": {} }], "objective": { "metric": "fun", "goal": "minimize" } }),
            "unsupported_objective",
            None,
        ),
        (
            json!({ "candidates": [{ "scenario": {} }], "objective": { "metric": "max_speed_mps", "goal": "best" } }),
            "unsupported_objective",
            None,
        ),
        (
            json!({ "candidates": [{ "scenario": {} }], "objective": objective, "seed": 1 }),
            "invalid_arguments",
            None,
        ),
        (
            json!({ "candidates": [{ "scenario": {} }, { "scenario": {}, "example": "stack" }], "objective": objective }),
            "invalid_arguments",
            Some(1),
        ),
        (
            json!({ "candidates": [{ "label": "x".repeat(65), "scenario": {} }], "objective": objective }),
            "invalid_arguments",
            Some(0),
        ),
        (
            json!({ "candidates": [{ "scenario": {} }, { "scenario": { "gravity": [0, -1e39, 0] } }], "objective": objective }),
            "invalid_configuration",
            Some(1),
        ),
        (
            json!({ "candidates": [{ "scenario": { "boxes": [{ "mass": 0 }] } }], "objective": objective }),
            "invalid_configuration",
            Some(0),
        ),
        (
            json!({ "candidates": [{ "scenario": { "boxes": vec![json!({}); 257] } }], "objective": objective }),
            "limit_exceeded",
            Some(0),
        ),
        (
            json!({ "candidates": [many_boxes.clone(), many_boxes.clone(), many_boxes.clone(), many_boxes], "steps": 1000, "objective": objective }),
            "limit_exceeded",
            Some(3),
        ),
        (
            json!({ "candidates": [{ "example": "missing" }], "objective": objective }),
            "unknown_example",
            Some(0),
        ),
        (
            json!({ "candidates": [{ "scenario": {} }, { "example": 7 }], "objective": objective }),
            "invalid_arguments",
            Some(1),
        ),
        (
            json!({ "candidates": [{ "scenario": {} }, { "scenario": {}, "extra": true }], "objective": objective }),
            "invalid_arguments",
            Some(1),
        ),
        (
            json!({ "candidates": [{ "scenario": {} }, 3], "objective": objective }),
            "invalid_arguments",
            Some(1),
        ),
        (
            json!({ "candidates": [{ "scene": { "format": "flex-scene", "version": 9 } }], "objective": objective }),
            "invalid_scene",
            Some(0),
        ),
    ];
    let before = call(&mut server, "sim_state", json!({}));
    for (arguments, code, index) in cases {
        let r = call(&mut server, "sim_evaluate", arguments.clone());
        assert_eq!(r["isError"], true, "{arguments}");
        let error = &r["structuredContent"]["error"];
        assert_eq!(error["code"], code, "{arguments}: {error}");
        assert_eq!(
            error["data"]["candidate_index"].as_u64(),
            index,
            "{arguments}: {error}"
        );
        if code == "invalid_scene" {
            assert!(
                error["data"]["details"]["errors"]
                    .as_array()
                    .is_some_and(|e| !e.is_empty())
            );
        }
    }
    assert_eq!(call(&mut server, "sim_state", json!({})), before);
}

#[test]
fn evaluate_leaves_the_server_world_and_recording_unchanged() {
    let mut server = Server::new();
    call(
        &mut server,
        "sim_create",
        json!({ "seed": 7, "boxes": [{ "center": [1, 3, 0] }] }),
    );
    call(&mut server, "sim_step", json!({ "steps": 10 }));
    call(&mut server, "sim_record", json!({ "action": "start" }));
    call(&mut server, "sim_step", json!({ "steps": 5 }));
    let before = call(&mut server, "sim_state", json!({}));
    let r = evaluate(
        &mut server,
        json!({
            "candidates": [{ "example": "box-rain" }, drop_from(4.0)],
            "steps": 120,
            "objective": { "metric": "max_penetration_m", "goal": "minimize" }
        }),
    );
    assert_eq!(r["candidates"][0]["diagnostics"]["steps"], 120);
    assert_eq!(call(&mut server, "sim_state", json!({})), before);
    let failed = call(&mut server, "sim_evaluate", json!({ "candidates": [] }));
    assert_eq!(failed["isError"], true);
    let recording = call(&mut server, "sim_record", json!({ "action": "stop" }));
    assert_eq!(recording["isError"], false, "{recording}");
    let commands = recording["structuredContent"]["commands"]
        .as_array()
        .unwrap();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0]["name"], "sim_step");
    assert_eq!(
        recording["structuredContent"]["initial_scenario"]["seed"],
        7
    );
}

fn player_scenario() -> Value {
    json!({
        "boxes": [{ "center": [0, 0.5, 0], "friction": 0 }],
        "floor_friction": 0,
        "platforms": [{ "center": [8, 1, 0] }],
        "controller": { "body": 0 }
    })
}

#[test]
fn prototype_level_can_be_played_and_replayed_through_mcp() {
    let mut server = Server::new();
    let loaded = call(
        &mut server,
        "sim_load_scene",
        json!({"example": "prototype-level"}),
    );
    assert_eq!(loaded["isError"], false, "{loaded}");
    let started = call(&mut server, "sim_record", json!({"action": "start"}));
    assert_eq!(started["isError"], false, "{started}");
    let script = [
        (0, 0, false),
        (30, 1, false),
        (48, 1, true),
        (49, 1, false),
        (78, 0, false),
        (110, 1, false),
        (115, 1, true),
        (116, 1, false),
        (155, 0, false),
        (180, 1, true),
        (181, 1, false),
        (233, 1, false),
    ];
    for pair in script.windows(2) {
        let (step, move_x, jump) = pair[0];
        let control = call(
            &mut server,
            "sim_control",
            json!({"move_x": move_x, "jump": jump}),
        );
        assert_eq!(control["isError"], false, "{control}");
        let advanced = call(&mut server, "sim_step", json!({"steps": pair[1].0 - step}));
        assert_eq!(advanced["isError"], false, "{advanced}");
    }
    let final_state = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    assert_eq!(final_state["controller"]["jumps"], 3);
    let example = flex_scene::EXAMPLES
        .iter()
        .find(|e| e.id == "prototype-level")
        .unwrap();
    let scene = flex_scene::parse(example.source.as_bytes()).unwrap();
    let goal = scene.gameplay().unwrap().goal;
    let center = final_state["boxes"][0]["pose"]["translation"]
        .as_array()
        .unwrap();
    for (i, coordinate) in center.iter().enumerate() {
        let value = coordinate.as_f64().unwrap();
        assert!((value - f64::from(goal.center[i])).abs() <= f64::from(goal.half_extents[i]));
    }
    let recording =
        call(&mut server, "sim_record", json!({"action": "stop"}))["structuredContent"].clone();
    let replay = call(&mut server, "sim_replay", json!({"recording": recording}));
    assert_eq!(replay["isError"], false, "{replay}");
    assert_eq!(replay["structuredContent"]["final_state"], final_state);
}

#[test]
fn player_control_moves_jumps_on_edges_and_replays_exactly() {
    let mut server = Server::new();
    let created = call(&mut server, "sim_create", player_scenario());
    assert_eq!(created["isError"], false, "{created}");
    assert_eq!(
        created["structuredContent"]["platforms"][0]["pose"]["translation"],
        json!([8.0, 1.0, 0.0])
    );
    assert_eq!(
        created["structuredContent"]["controller"]["spec"]["max_speed"],
        5.0
    );
    assert_eq!(
        created["structuredContent"]["controller"]["spec"]["coyote_steps"],
        0
    );
    assert_eq!(
        created["structuredContent"]["controller"]["spec"]["jump_buffer_steps"],
        0
    );
    assert_eq!(
        created["structuredContent"]["controller"]["spec"]["jump_release_scale"],
        1.0
    );
    call(&mut server, "sim_record", json!({ "action": "start" }));
    call(&mut server, "sim_step", json!({ "steps": 60 }));
    let controlled = call(
        &mut server,
        "sim_control",
        json!({ "move_x": 1, "jump": true }),
    );
    assert_eq!(controlled["isError"], false, "{controlled}");
    assert_eq!(controlled["structuredContent"]["diagnostics"]["steps"], 60);
    let first = call(&mut server, "sim_step", json!({ "steps": 1 }));
    assert_eq!(first["structuredContent"]["controller"]["jumps"], 1);
    call(&mut server, "sim_step", json!({ "steps": 119 }));
    let held = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    assert_eq!(
        held["controller"]["jumps"], 1,
        "holding jump must not auto-repeat"
    );
    assert_eq!(held["controller"]["grounded"], true);
    let x = held["boxes"][0]["pose"]["translation"][0].as_f64().unwrap();
    assert!(
        (6.49..=6.51).contains(&x),
        "player stops against the platform side: {held}"
    );
    assert!(
        held["boxes"][0]["linear_velocity"][0]
            .as_f64()
            .unwrap()
            .abs()
            < 0.001
    );
    call(
        &mut server,
        "sim_control",
        json!({ "move_x": 0, "jump": false }),
    );
    call(&mut server, "sim_step", json!({ "steps": 1 }));
    call(
        &mut server,
        "sim_control",
        json!({ "move_x": 0, "jump": true }),
    );
    call(&mut server, "sim_step", json!({ "steps": 1 }));
    let final_state = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    assert_eq!(final_state["controller"]["jumps"], 2);
    assert!(
        final_state["boxes"][0]["linear_velocity"][1]
            .as_f64()
            .unwrap()
            > 5.0
    );
    let recording =
        call(&mut server, "sim_record", json!({ "action": "stop" }))["structuredContent"].clone();
    assert_eq!(
        recording["initial_scenario"]["platforms"][0]["center"],
        json!([8.0, 1.0, 0.0])
    );
    assert_eq!(recording["initial_scenario"]["controller"]["body"], 0);
    assert_eq!(
        recording["commands"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["name"] == "sim_control")
            .count(),
        3
    );
    let replay = call(
        &mut server,
        "sim_replay",
        json!({ "recording": recording.clone() }),
    );
    assert_eq!(replay["isError"], false, "{replay}");
    assert_eq!(replay["structuredContent"]["final_state"], final_state);
    let second = call(&mut server, "sim_replay", json!({ "recording": recording }));
    assert_eq!(
        replay["structuredContent"]["final_state_hash"],
        second["structuredContent"]["final_state_hash"]
    );
    println!(
        "player: x_after_180_steps={x:.6}, jumps=2, replay_hash={}",
        replay["structuredContent"]["final_state_hash"]
    );
    let reset = call(&mut server, "sim_reset", json!({}))["structuredContent"].clone();
    assert_eq!(
        reset["controller"]["input"],
        json!({ "move_x": 0.0, "jump": false, "squeeze": false, "heavy": false, "melt": false })
    );
    assert_eq!(reset["controller"]["jumps"], 0);
    assert_eq!(
        reset["platforms"],
        created["structuredContent"]["platforms"]
    );
}

#[test]
fn controller_options_round_trip_through_mcp() {
    let mut server = Server::new();
    let mut scenario = player_scenario();
    scenario["controller"]["coyote_steps"] = json!(6);
    scenario["controller"]["jump_buffer_steps"] = json!(5);
    scenario["controller"]["jump_release_scale"] = json!(0.5);
    let created = call(&mut server, "sim_create", scenario);
    assert_eq!(created["isError"], false, "{created}");
    let controller = &created["structuredContent"]["controller"]["spec"];
    assert_eq!(controller["coyote_steps"], 6);
    assert_eq!(controller["jump_buffer_steps"], 5);
    assert_eq!(controller["jump_release_scale"], 0.5);
}

#[test]
fn abilities_granted_before_recording_replay_exactly() {
    let mut server = Server::new();
    call(&mut server, "sim_create", player_scenario());
    call(
        &mut server,
        "sim_set_abilities",
        json!({ "squeeze": true, "heavy": true }),
    );
    call(&mut server, "sim_record", json!({ "action": "start" }));
    call(&mut server, "sim_step", json!({ "steps": 20 }));
    call(
        &mut server,
        "sim_control",
        json!({ "move_x": 1, "jump": false, "squeeze": true, "heavy": true }),
    );
    call(&mut server, "sim_step", json!({ "steps": 30 }));
    let full = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    assert_eq!(full["controller"]["squeezed"], true);
    let recording =
        call(&mut server, "sim_record", json!({ "action": "stop" }))["structuredContent"].clone();
    assert_eq!(recording["commands"][0]["name"], "sim_set_abilities");
    let replay = call(&mut server, "sim_replay", json!({ "recording": recording }));
    assert_eq!(replay["isError"], false, "{replay}");
    assert_eq!(replay["structuredContent"]["final_state"], full);
}

#[test]
fn loaded_scene_start_abilities_reach_the_simulation_and_its_replay() {
    let mut server = Server::new();
    let scene = json!({
        "format": "flex-scene", "version": 1,
        "bodies": [{ "id": "player", "center": [0, 0.5, 0] }],
        "player": { "body": "player", "start_abilities": ["stick", "heavy"] }
    });
    let loaded = call(&mut server, "sim_load_scene", json!({ "scene": scene }));
    assert_eq!(loaded["isError"], false, "{loaded}");
    let expected = json!({ "squeeze": false, "stick": true, "heavy": true, "melt": false });
    assert_eq!(
        loaded["structuredContent"]["controller"]["abilities"], expected,
        "{loaded}"
    );
    call(&mut server, "sim_record", json!({ "action": "start" }));
    call(
        &mut server,
        "sim_control",
        json!({ "move_x": 0, "jump": false, "heavy": true }),
    );
    call(&mut server, "sim_step", json!({ "steps": 5 }));
    let full = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    assert_eq!(full["controller"]["heavy"], true);
    let recording =
        call(&mut server, "sim_record", json!({ "action": "stop" }))["structuredContent"].clone();
    let replay = call(&mut server, "sim_replay", json!({ "recording": recording }));
    assert_eq!(replay["isError"], false, "{replay}");
    assert_eq!(replay["structuredContent"]["final_state"], full);
}

#[test]
fn abilities_are_granted_applied_recorded_and_kept_by_reset() {
    let mut server = Server::new();
    assert_eq!(
        call(&mut server, "sim_set_abilities", json!({ "squeeze": true }))["structuredContent"]["error"]
            ["code"],
        "no_controller"
    );
    let mut scenario = player_scenario();
    scenario["controller"]["heavy_mass_scale"] = json!(6);
    scenario["controller"]["squeeze_height_scale"] = json!(0.4);
    let created = call(&mut server, "sim_create", scenario);
    assert_eq!(created["isError"], false, "{created}");
    let spec = &created["structuredContent"]["controller"]["spec"];
    assert_eq!(spec["heavy_mass_scale"], 6.0);
    assert_eq!(spec["wall_jump_speed_x"], 4.0);
    assert_eq!(
        call(&mut server, "sim_set_abilities", json!({ "fly": true }))["structuredContent"]["error"]
            ["code"],
        "invalid_arguments"
    );

    call(&mut server, "sim_record", json!({ "action": "start" }));
    let granted = call(
        &mut server,
        "sim_set_abilities",
        json!({ "squeeze": true, "heavy": true }),
    );
    assert_eq!(granted["isError"], false, "{granted}");
    assert_eq!(
        granted["structuredContent"]["controller"]["abilities"],
        json!({ "squeeze": true, "stick": false, "heavy": true, "melt": false })
    );
    call(&mut server, "sim_step", json!({ "steps": 30 }));
    call(
        &mut server,
        "sim_control",
        json!({ "move_x": 0, "jump": false, "squeeze": true, "heavy": true }),
    );
    let state = call(&mut server, "sim_step", json!({ "steps": 2 }))["structuredContent"].clone();
    let controller = &state["controller"];
    assert_eq!(controller["squeezed"], true, "{state}");
    assert_eq!(controller["heavy"], true);
    assert_eq!(controller["clinging"], false);
    let full = call(&mut server, "sim_state", json!({}))["structuredContent"].clone();
    assert_eq!(
        full["boxes"][0]["half_extents"][1],
        f64::from(0.5_f32 * 0.4)
    );
    let recording =
        call(&mut server, "sim_record", json!({ "action": "stop" }))["structuredContent"].clone();
    assert!(
        recording["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "sim_set_abilities")
    );
    let replay = call(&mut server, "sim_replay", json!({ "recording": recording }));
    assert_eq!(replay["isError"], false, "{replay}");
    assert_eq!(replay["structuredContent"]["final_state"], full);

    let reset = call(&mut server, "sim_reset", json!({}))["structuredContent"].clone();
    assert_eq!(
        reset["controller"]["abilities"],
        json!({ "squeeze": true, "stick": false, "heavy": true, "melt": false })
    );
    assert_eq!(reset["controller"]["squeezed"], false);
    let listed =
        flex_agent::handle_request(json!({ "id": 1, "method": "tools/list" }), false, |_, _| {
            panic!("not a command")
        })
        .unwrap();
    assert!(
        listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "sim_set_abilities")
    );
}

#[test]
fn player_inputs_are_validated_atomically_and_bounded() {
    let mut server = Server::new();
    assert_eq!(
        call(
            &mut server,
            "sim_control",
            json!({ "move_x": 0, "jump": false })
        )["structuredContent"]["error"]["code"],
        "no_controller"
    );
    call(&mut server, "sim_create", player_scenario());
    let before = call(&mut server, "sim_state", json!({}));
    for arguments in [
        json!({ "move_x": 1.01, "jump": false }),
        json!({ "move_x": -1.01, "jump": false }),
        json!({ "move_x": 1e39, "jump": false }),
        json!({ "move_x": 0 }),
        json!({ "move_x": 0, "jump": false, "extra": true }),
    ] {
        assert_eq!(
            call(&mut server, "sim_control", arguments)["structuredContent"]["error"]["code"],
            "invalid_arguments"
        );
        assert_eq!(call(&mut server, "sim_state", json!({})), before);
    }
    for arguments in [
        json!({ "controller": { "body": 1 } }),
        json!({ "controller": { "max_speed": -1 } }),
        json!({ "controller": { "acceleration": 1e39 } }),
        json!({ "controller": { "ground_normal_min_y": 1.1 } }),
        json!({ "controller": { "jump_release_scale": -0.1 } }),
        json!({ "controller": { "jump_release_scale": 1.1 } }),
        json!({ "platforms": [{ "half_extents": [0, 1, 1] }] }),
        json!({ "platforms": [{ "restitution": 2 }] }),
    ] {
        assert_eq!(
            call(&mut server, "sim_create", arguments)["structuredContent"]["error"]["code"],
            "invalid_configuration"
        );
        assert_eq!(call(&mut server, "sim_state", json!({})), before);
    }
    assert_eq!(
        call(
            &mut server,
            "sim_create",
            json!({ "platforms": vec![json!({}); 1001] })
        )["structuredContent"]["error"]["code"],
        "limit_exceeded"
    );
    assert_eq!(call(&mut server, "sim_state", json!({})), before);
}

#[test]
fn evaluate_player_script_matches_commands_without_touching_world_or_recording() {
    let mut server = Server::new();
    call(&mut server, "sim_record", json!({ "action": "start" }));
    let before = call(&mut server, "sim_state", json!({}));
    let arguments = json!({
        "candidates": [{
            "scenario": player_scenario(),
            "input_script": [
                { "step": 0, "move_x": 0, "jump": false },
                { "step": 60, "move_x": 1, "jump": true },
                { "step": 61, "move_x": 1, "jump": false }
            ]
        }],
        "steps": 120,
        "objective": { "metric": "max_abs_z_m", "goal": "minimize" }
    });
    let result = evaluate(&mut server, arguments.clone());
    assert_eq!(result["candidates"][0]["status"], "ok", "{result}");
    assert_eq!(
        result["body_steps"], 240,
        "static platforms count toward work limits"
    );
    assert_eq!(
        result["candidates"][0]["final_state"]["controller"]["jumps"],
        1
    );
    assert_eq!(result, evaluate(&mut server, arguments));
    assert_eq!(call(&mut server, "sim_state", json!({})), before);
    let recording = call(&mut server, "sim_record", json!({ "action": "stop" }));
    assert_eq!(recording["structuredContent"]["commands"], json!([]));
    let mut manual = Server::new();
    call(&mut manual, "sim_create", player_scenario());
    call(
        &mut manual,
        "sim_control",
        json!({ "move_x": 0, "jump": false }),
    );
    call(&mut manual, "sim_step", json!({ "steps": 60 }));
    call(
        &mut manual,
        "sim_control",
        json!({ "move_x": 1, "jump": true }),
    );
    let first = call(&mut manual, "sim_step", json!({ "steps": 1 }))["structuredContent"].clone();
    call(
        &mut manual,
        "sim_control",
        json!({ "move_x": 1, "jump": false }),
    );
    let last = call(&mut manual, "sim_step", json!({ "steps": 59 }))["structuredContent"].clone();
    assert_eq!(
        result["candidates"][0]["final_state"],
        call(&mut manual, "sim_state", json!({}))["structuredContent"]
    );
    let metrics = &result["candidates"][0]["metrics"];
    assert!(metrics["max_speed_mps"].as_f64().unwrap() >= first["max_speed_mps"].as_f64().unwrap());
    assert!(metrics["max_speed_mps"].as_f64().unwrap() >= last["max_speed_mps"].as_f64().unwrap());
    println!("script_120_steps: {metrics}");
}

#[test]
fn evaluate_rejects_invalid_scripts_with_candidate_index() {
    let mut server = Server::new();
    let before = call(&mut server, "sim_state", json!({}));
    let change = |step| json!({ "step": step, "move_x": 1, "jump": false });
    for (script, code) in [
        (json!([change(2), change(1)]), "invalid_arguments"),
        (json!([change(1), change(1)]), "invalid_arguments"),
        (json!([change(10)]), "invalid_arguments"),
        (
            json!([{ "step": 0, "move_x": -2, "jump": false }]),
            "invalid_arguments",
        ),
        (
            json!([{ "step": 0, "move_x": 1e39, "jump": false }]),
            "invalid_arguments",
        ),
        (json!([{ "step": 0, "move_x": 0 }]), "invalid_arguments"),
        (json!(vec![change(0); 3601]), "limit_exceeded"),
    ] {
        let result = evaluate(
            &mut server,
            json!({
                "candidates": [{ "scenario": {} }, { "scenario": player_scenario(), "input_script": script }],
                "steps": 10, "objective": { "metric": "max_speed_mps", "goal": "minimize" }
            }),
        );
        assert_eq!(result["error"]["code"], code, "{result}");
        assert_eq!(result["error"]["data"]["candidate_index"], 1);
        assert_eq!(call(&mut server, "sim_state", json!({})), before);
    }
    let result = evaluate(
        &mut server,
        json!({
            "candidates": [{ "scenario": {}, "input_script": [change(0)] }],
            "steps": 10, "objective": { "metric": "max_speed_mps", "goal": "minimize" }
        }),
    );
    assert_eq!(result["error"]["code"], "no_controller");
    assert_eq!(result["error"]["data"]["candidate_index"], 0);
    let result = evaluate(
        &mut server,
        json!({
            "candidates": [{ "scenario": { "boxes": [], "platforms": vec![json!({}); 257] } }],
            "steps": 10, "objective": { "metric": "max_speed_mps", "goal": "minimize" }
        }),
    );
    assert_eq!(result["error"]["code"], "limit_exceeded");
}
