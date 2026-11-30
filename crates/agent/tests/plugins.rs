use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use flex_agent::{MAX_BOXES, Server};
use flex_physics::BoxSpec;
use flex_plugin_api::{
    Capability, Plugin, PluginCommand, PluginError, PluginManifest, StepContext, WorldView,
};
use serde_json::{Value, json};

struct TestPlugin(Arc<Mutex<Vec<String>>>);

impl Plugin for TestPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new(
            "tests.spawn",
            &[Capability::ReadBodies, Capability::SpawnBodies],
        )
    }

    fn init(&mut self, world: &WorldView<'_>) -> Result<(), PluginError> {
        self.0
            .lock()
            .unwrap()
            .push(format!("init:{}", world.box_ids()?.len()));
        Ok(())
    }

    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        self.0.lock().unwrap().push(format!("tick:{}", ctx.tick()));
        if ctx.tick() == 0 {
            ctx.submit(PluginCommand::AddBox(BoxSpec {
                center: [10.0, 5.0, 0.0],
                linear_velocity: [10.0, 0.0, 0.0],
                ..BoxSpec::default()
            }))?;
        }
        Ok(())
    }

    fn shutdown(&mut self) {
        self.0.lock().unwrap().push("shutdown".into());
    }
}

struct FailingPlugin;
impl Plugin for FailingPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("tests.failure", &[Capability::CommandWorld])
    }
    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        ctx.submit(PluginCommand::SetGravity([0.0, -2.0, 0.0]))?;
        Err(PluginError::Failed("intentional".into()))
    }
}

struct RejectedPlugin;
impl Plugin for RejectedPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("tests.rejected", &[Capability::CommandWorld])
    }
    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        ctx.submit(PluginCommand::SetGravity([f32::NAN, 0.0, 0.0]))
    }
}

struct InitFailure;
impl Plugin for InitFailure {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("tests.init-failure", &[])
    }
    fn init(&mut self, _: &WorldView<'_>) -> Result<(), PluginError> {
        Err(PluginError::Failed("init failed".into()))
    }
    fn on_step(&mut self, _: &mut StepContext<'_>) -> Result<(), PluginError> {
        unreachable!()
    }
}

struct ShutdownPanic;
impl Plugin for ShutdownPanic {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("tests.shutdown-panic", &[])
    }
    fn on_step(&mut self, _: &mut StepContext<'_>) -> Result<(), PluginError> {
        Ok(())
    }
    fn shutdown(&mut self) {
        panic!("shutdown failure");
    }
}

#[test]
fn host_runs_at_each_boundary_reports_failures_and_survives_reset() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut server = Server::with_plugins(vec![
        Box::new(TestPlugin(events.clone())),
        Box::new(FailingPlugin),
        Box::new(RejectedPlugin),
    ])
    .unwrap();
    assert_eq!(
        server
            .call_tool("sim_step", json!({"steps": 0}))
            .unwrap_err()
            .code,
        "invalid_arguments"
    );
    let first = server.call_tool("sim_step", json!({"steps": 2})).unwrap();
    assert_eq!(first["steps_completed"], 2);
    assert!(first["max_speed_mps"].as_f64().unwrap() >= 10.0);
    assert_eq!(first["plugin_events"][0]["code"], "plugin_failed");
    assert_eq!(first["plugin_events"][0]["name"], "tests.failure");
    assert_eq!(first["plugin_events"][1]["code"], "invalid_configuration");
    assert_eq!(first["plugin_events"][2]["code"], "invalid_configuration");
    let state = server
        .call_tool("sim_state", json!({"include_boxes": true}))
        .unwrap();
    assert_eq!(state["box_count"], 2);
    assert!((state["gravity"][1].as_f64().unwrap() + 9.81).abs() < 1e-5);
    for name in ["sim_record", "sim_replay"] {
        assert_eq!(
            server.call_tool(name, json!({})).unwrap_err().code,
            "plugins_incompatible"
        );
    }
    server.call_tool("sim_reset", json!({})).unwrap();
    server.call_tool("sim_step", json!({"steps": 1})).unwrap();
    server.shutdown_plugins().unwrap();
    assert_eq!(
        *events.lock().unwrap(),
        ["init:1", "tick:0", "tick:1", "tick:2", "shutdown"]
    );
}

#[test]
fn rejected_commands_are_counted_when_events_are_truncated() {
    let mut server = Server::with_plugins(vec![Box::new(RejectedPlugin)]).unwrap();
    let result = server.call_tool("sim_step", json!({"steps": 130})).unwrap();
    assert_eq!(result["steps_completed"], 130);
    assert_eq!(result["plugin_events"].as_array().unwrap().len(), 128);
    assert_eq!(result["plugin_events_omitted"], 2);
}

#[test]
fn plugin_events_merge_across_step_chunks_without_losing_earlier_failures() {
    let mut server = Server::with_plugins(vec![Box::new(RejectedPlugin)]).unwrap();
    let first = server.call_tool("sim_step", json!({"steps": 80})).unwrap();
    let second = server.call_tool("sim_step", json!({"steps": 130})).unwrap();
    let mut events = flex_agent::PluginEvents::default();
    assert!(events.merge_report(&first).unwrap());
    assert!(events.merge_report(&second).unwrap());
    assert_eq!(events.events().len(), 128);
    assert_eq!(events.omitted(), 82);
    assert_eq!(events.events()[0]["tick"], 0);
    assert_eq!(events.events()[127]["tick"], 127);
    let mut failure = Err(flex_agent::ToolError::new("capture_failed", "test"));
    events.attach(&mut failure);
    let report = failure.unwrap_err().data.unwrap();
    assert_eq!(report["plugin_events"].as_array().unwrap().len(), 128);
    assert_eq!(report["plugin_events_omitted"], 82);
    assert!(events.merge_report(&json!({"plugin_events": []})).is_err());
}

#[test]
fn registration_errors_are_reported() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let result = Server::with_plugins(vec![
        Box::new(TestPlugin(events.clone())),
        Box::new(TestPlugin(events)),
    ]);
    assert_eq!(result.err().unwrap().code, "duplicate_name");
    let result = Server::with_plugins(vec![Box::new(InitFailure)]);
    assert_eq!(result.err().unwrap().code, "plugin_failed");
}

#[test]
fn shutdown_faults_are_returned_to_the_host() {
    let mut server = Server::with_plugins(vec![Box::new(ShutdownPanic)]).unwrap();
    assert_eq!(
        server.shutdown_plugins().unwrap_err().code,
        "plugin_panicked"
    );
}

#[test]
fn evaluation_does_not_run_plugins_or_modify_the_server() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut server = Server::with_plugins(vec![Box::new(TestPlugin(events.clone()))]).unwrap();
    let before = server.call_tool("sim_state", json!({})).unwrap();
    server
        .call_tool(
            "sim_evaluate",
            json!({
                "candidates": [{"scenario": {}}],
                "steps": 2,
                "objective": {"metric": "max_speed_mps", "goal": "minimize"}
            }),
        )
        .unwrap();
    assert_eq!(server.call_tool("sim_state", json!({})).unwrap(), before);
    assert_eq!(*events.lock().unwrap(), ["init:1"]);
}

#[test]
fn plugin_cannot_exceed_the_server_box_limit() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut server = Server::with_plugins(vec![Box::new(TestPlugin(events))]).unwrap();
    let boxes: Vec<_> = (0..MAX_BOXES)
        .map(|index| json!({"center": [index as f32 * 2.0, 3.0, 0.0]}))
        .collect();
    server
        .call_tool("sim_create", json!({"boxes": boxes}))
        .unwrap();
    let report = server.call_tool("sim_step", json!({"steps": 1})).unwrap();
    assert_eq!(report["plugin_events"][0]["code"], "limit_exceeded");
    assert_eq!(report["plugin_events"][0]["name"], "tests.spawn");
    assert_eq!(report["plugin_events"][0]["command"], "add_box");
    assert_eq!(
        server.call_tool("sim_state", json!({})).unwrap()["box_count"],
        MAX_BOXES
    );
}

#[test]
fn binary_demo_is_explicitly_opt_in() {
    let default_step = Server::new()
        .call_tool("sim_step", json!({"steps": 1}))
        .unwrap();
    assert!(default_step.get("plugin_events").is_none());
    let mut child = Command::new(env!("CARGO_BIN_EXE_flex-mcp"))
        .arg("--plugin-demo-gravity")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"sim_step","arguments":{"steps":1}}})).unwrap();
    writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sim_state","arguments":{}}})).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines[0]["result"]["structuredContent"]["plugin_events"],
        json!([])
    );
    assert_eq!(
        lines[1]["result"]["structuredContent"]["gravity"],
        json!([0.0, -4.0, 0.0])
    );
}
