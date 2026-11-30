use std::io::Write;
use std::process::{Command, Stdio};

use flex_agent::{MAX_BOXES, Server};
use flex_physics::BoxSpec;
use flex_plugin_api::{
    Capability, MAX_PLUGIN_TOOL_IO_BYTES, Plugin, PluginCommand, PluginError, PluginManifest,
    PluginTool, StepContext, ToolContext,
};
use serde_json::{Value, json};

struct DynamicPlugin {
    name: &'static str,
    extra: bool,
    add_on_step: bool,
    fail_on_step: bool,
    description: &'static str,
}

impl DynamicPlugin {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            extra: false,
            add_on_step: false,
            fail_on_step: false,
            description: "Test tool",
        }
    }
}

impl Plugin for DynamicPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new(
            self.name,
            &[Capability::CommandWorld, Capability::SpawnBodies],
        )
    }

    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        if self.fail_on_step {
            return Err(PluginError::Failed("intentional step failure".into()));
        }
        if self.add_on_step {
            self.add_on_step = false;
            self.extra = true;
            ctx.tools_changed();
        }
        Ok(())
    }

    fn mcp_tools(&self) -> Result<Vec<PluginTool>, PluginError> {
        let definition = |name| PluginTool::new(name, self.description, json!({"type": "object"}));
        let mut tools = vec![
            definition("change"),
            definition("describe"),
            definition("arm-add"),
            definition("arm-fault"),
            definition("fail-call"),
            definition("partial"),
            definition("read"),
            definition("spawn"),
        ];
        if self.extra {
            tools.push(definition("extra"));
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
            "change" => {
                self.extra = arguments["enabled"].as_bool().ok_or_else(|| {
                    PluginError::InvalidArguments("enabled must be boolean".into())
                })?;
                ctx.tools_changed();
                Ok(json!({"enabled": self.extra}))
            }
            "arm-fault" => {
                self.fail_on_step = true;
                Ok(json!({}))
            }
            "arm-add" => {
                self.add_on_step = true;
                Ok(json!({}))
            }
            "describe" => {
                self.description = "Updated description";
                ctx.tools_changed();
                Ok(json!({}))
            }
            "fail-call" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -3.0, 0.0]))?;
                Err(PluginError::Failed("intentional tool failure".into()))
            }
            "partial" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -3.0, 0.0]))?;
                ctx.submit(PluginCommand::SetGravity([f32::NAN, 0.0, 0.0]))?;
                Ok(json!({"done": true}))
            }
            "read" => Ok(json!({"gravity": ctx.world().gravity()?})),
            "spawn" => {
                ctx.submit(PluginCommand::AddBox(BoxSpec::default()))?;
                Ok(json!({}))
            }
            "extra" => Ok(json!({"plugin": self.name})),
            _ => Err(PluginError::Failed("unexpected tool".into())),
        }
    }
}

fn request(server: &mut Server, id: u64, method: &str, params: Value) -> Value {
    server
        .handle(json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params}))
        .unwrap()
}

fn call(server: &mut Server, id: u64, name: &str, arguments: Value) -> Value {
    request(
        server,
        id,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    )
}

fn names(server: &mut Server) -> Vec<String> {
    request(server, 99, "tools/list", json!({}))["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

fn initialized(server: &mut Server) {
    assert!(
        server
            .handle(json!({"jsonrpc":"2.0", "method":"notifications/initialized"}))
            .is_none()
    );
}

fn list_changed() -> Value {
    json!({"jsonrpc":"2.0", "method":"notifications/tools/list_changed"})
}

#[test]
fn dynamic_tools_use_owned_namespaces_and_signal_real_changes() {
    let mut server = Server::with_plugins(vec![
        Box::new(DynamicPlugin::new("tests")),
        Box::new(DynamicPlugin::new("tests.child")),
    ])
    .unwrap();
    assert_eq!(
        request(&mut server, 1, "initialize", json!({}))["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    initialized(&mut server);
    let initial = names(&mut server);
    assert!(initial.contains(&"sim_state".to_owned()));
    assert!(initial.contains(&"plugin.tests.change".to_owned()));
    assert!(initial.contains(&"plugin.tests.child.change".to_owned()));
    assert!(!initial.contains(&"plugin.tests.extra".to_owned()));
    assert!(server.take_notification().is_none());

    let invalid = call(&mut server, 2, "plugin.tests.change", json!([]));
    assert_eq!(
        invalid["result"]["structuredContent"]["error"]["code"],
        "invalid_arguments"
    );
    assert!(server.take_notification().is_none());
    let oversized = call(
        &mut server,
        2,
        "plugin.tests.change",
        json!({"enabled": true, "padding": "x".repeat(MAX_PLUGIN_TOOL_IO_BYTES)}),
    );
    assert_eq!(
        oversized["result"]["structuredContent"]["error"]["code"],
        "limit_exceeded"
    );
    assert!(server.take_notification().is_none());
    assert_eq!(
        call(
            &mut server,
            3,
            "plugin.tests.change",
            json!({"enabled":false})
        )["result"]["isError"],
        false
    );
    assert!(server.take_notification().is_none());
    assert_eq!(
        call(
            &mut server,
            4,
            "plugin.tests.change",
            json!({"enabled":true})
        )["result"]["structuredContent"]["enabled"],
        true
    );
    assert_eq!(server.take_notification(), Some(list_changed()));
    assert!(server.take_notification().is_none());
    assert!(names(&mut server).contains(&"plugin.tests.extra".to_owned()));
    assert!(!names(&mut server).contains(&"plugin.tests.child.extra".to_owned()));
    assert_eq!(
        call(&mut server, 5, "plugin.tests.extra", json!({}))["result"]["structuredContent"]["plugin"],
        "tests"
    );
    call(
        &mut server,
        6,
        "plugin.tests.change",
        json!({"enabled":true}),
    );
    assert!(server.take_notification().is_none());
    call(&mut server, 7, "plugin.tests.describe", json!({}));
    assert_eq!(server.take_notification(), Some(list_changed()));
    let list = request(&mut server, 8, "tools/list", json!({}));
    let description = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "plugin.tests.change")
        .unwrap();
    assert_eq!(description["description"], "Updated description");
    call(&mut server, 9, "plugin.tests.describe", json!({}));
    assert!(server.take_notification().is_none());
    call(
        &mut server,
        10,
        "plugin.tests.change",
        json!({"enabled":false}),
    );
    assert_eq!(server.take_notification(), Some(list_changed()));
    assert_eq!(
        call(&mut server, 11, "plugin.tests.extra", json!({}))["error"]["code"],
        -32602
    );
    server.shutdown_plugins().unwrap();
    assert_eq!(server.take_notification(), Some(list_changed()));
    assert!(server.take_notification().is_none());
}

#[test]
fn tool_fault_discards_commands_and_notifies_of_removal() {
    let mut server = Server::with_plugins(vec![
        Box::new(DynamicPlugin::new("tests.bad")),
        Box::new(DynamicPlugin::new("tests.good")),
    ])
    .unwrap();
    initialized(&mut server);
    let failed = call(&mut server, 1, "plugin.tests.bad.fail-call", json!({}));
    assert_eq!(
        failed["result"]["structuredContent"]["error"]["code"],
        "plugin_failed"
    );
    assert_eq!(server.take_notification(), Some(list_changed()));
    let state = call(&mut server, 2, "sim_state", json!({}));
    let gravity = state["result"]["structuredContent"]["gravity"][1]
        .as_f64()
        .unwrap();
    assert!((gravity + 9.81).abs() < 1e-5);
    let listed = names(&mut server);
    assert!(!listed.contains(&"plugin.tests.bad.change".to_owned()));
    assert!(listed.contains(&"plugin.tests.good.change".to_owned()));
}

#[test]
fn calls_preserve_capabilities_and_report_partial_physics_rejections() {
    let mut server =
        Server::with_plugins(vec![Box::new(DynamicPlugin::new("tests.boundary"))]).unwrap();
    initialized(&mut server);
    let denied = call(&mut server, 1, "plugin.tests.boundary.read", json!({}));
    assert_eq!(denied["result"]["isError"], true);
    assert_eq!(
        denied["result"]["structuredContent"]["error"]["code"],
        "capability_denied"
    );
    assert!(server.take_notification().is_none());
    let rejected = call(&mut server, 2, "plugin.tests.boundary.partial", json!({}));
    assert_eq!(rejected["result"]["isError"], true);
    assert_eq!(
        rejected["result"]["structuredContent"]["error"]["code"],
        "invalid_configuration"
    );
    assert_eq!(
        rejected["result"]["structuredContent"]["error"]["data"],
        json!({"command": "set_gravity", "applied_commands": 1})
    );
    let state = call(&mut server, 3, "sim_state", json!({}));
    assert_eq!(
        state["result"]["structuredContent"]["gravity"],
        json!([0.0, -3.0, 0.0])
    );
    assert_eq!(
        state["result"]["structuredContent"]["diagnostics"]["steps"],
        0
    );
    assert!(names(&mut server).contains(&"plugin.tests.boundary.partial".to_owned()));
    assert!(server.take_notification().is_none());
}

#[test]
fn plugin_tool_spawn_respects_the_exact_headless_box_limit() {
    let mut server =
        Server::with_plugins(vec![Box::new(DynamicPlugin::new("tests.limit"))]).unwrap();
    let boxes: Vec<_> = (0..MAX_BOXES - 1)
        .map(|index| json!({"center": [index as f32 * 2.0, 3.0, 0.0]}))
        .collect();
    server
        .call_tool("sim_create", json!({"boxes": boxes}))
        .unwrap();
    let accepted = call(&mut server, 1, "plugin.tests.limit.spawn", json!({}));
    assert_eq!(accepted["result"]["isError"], false);
    let rejected = call(&mut server, 2, "plugin.tests.limit.spawn", json!({}));
    assert_eq!(
        rejected["result"]["structuredContent"]["error"]["code"],
        "limit_exceeded"
    );
    assert_eq!(
        rejected["result"]["structuredContent"]["error"]["data"],
        json!({"command": "add_box", "applied_commands": 0})
    );
    let state = server
        .call_tool("sim_state", json!({"include_boxes":false}))
        .unwrap();
    assert_eq!(state["box_count"], MAX_BOXES);
    assert_eq!(state["diagnostics"]["steps"], 0);
}

#[test]
fn step_fault_removes_only_the_faulted_plugins_tools() {
    let mut server = Server::with_plugins(vec![
        Box::new(DynamicPlugin::new("tests.bad")),
        Box::new(DynamicPlugin::new("tests.good")),
    ])
    .unwrap();
    initialized(&mut server);
    call(&mut server, 1, "plugin.tests.good.arm-add", json!({}));
    assert!(server.take_notification().is_none());
    call(&mut server, 2, "sim_step", json!({"steps":1}));
    assert_eq!(server.take_notification(), Some(list_changed()));
    assert!(names(&mut server).contains(&"plugin.tests.good.extra".to_owned()));
    call(&mut server, 3, "plugin.tests.bad.arm-fault", json!({}));
    assert!(server.take_notification().is_none());
    let result = call(&mut server, 4, "sim_step", json!({"steps":1}));
    assert_eq!(
        result["result"]["structuredContent"]["plugin_events"][0]["code"],
        "plugin_failed"
    );
    assert_eq!(server.take_notification(), Some(list_changed()));
    let listed = names(&mut server);
    assert!(!listed.contains(&"plugin.tests.bad.change".to_owned()));
    assert!(listed.contains(&"plugin.tests.good.change".to_owned()));
}

#[test]
fn changes_before_initialization_do_not_enqueue_notifications() {
    let mut server =
        Server::with_plugins(vec![Box::new(DynamicPlugin::new("tests.early"))]).unwrap();
    call(
        &mut server,
        1,
        "plugin.tests.early.change",
        json!({"enabled":true}),
    );
    assert!(server.take_notification().is_none());
    initialized(&mut server);
    assert!(server.take_notification().is_none());
    assert!(names(&mut server).contains(&"plugin.tests.early.extra".to_owned()));
}

#[test]
fn stdio_emits_list_changed_after_each_mutating_response() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_flex-mcp"))
        .arg("--plugin-demo-tools")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let messages = [
        json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{"protocolVersion":"2025-06-18", "capabilities":{}, "clientInfo":{"name":"test", "version":"0"}}}),
        json!({"jsonrpc":"2.0", "method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0", "id":2, "method":"tools/list"}),
        json!({"jsonrpc":"2.0", "id":3, "method":"tools/call", "params":{"name":"plugin.examples.tools.toggle-read", "arguments":{"enabled":true}}}),
        json!({"jsonrpc":"2.0", "id":4, "method":"tools/list"}),
        json!({"jsonrpc":"2.0", "id":5, "method":"tools/call", "params":{"name":"plugin.examples.tools.set-gravity", "arguments":{"gravity":[0,-2,0]}}}),
        json!({"jsonrpc":"2.0", "id":6, "method":"tools/call", "params":{"name":"plugin.examples.tools.read-gravity", "arguments":{}}}),
        json!({"jsonrpc":"2.0", "id":7, "method":"tools/call", "params":{"name":"sim_state", "arguments":{}}}),
        json!({"jsonrpc":"2.0", "id":8, "method":"tools/call", "params":{"name":"plugin.examples.tools.toggle-read", "arguments":{"enabled":false}}}),
        json!({"jsonrpc":"2.0", "id":9, "method":"tools/call", "params":{"name":"plugin.examples.tools.read-gravity", "arguments":{}}}),
    ];
    for message in messages {
        writeln!(stdin, "{message}").unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 11);
    assert_eq!(
        lines[0]["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    assert_eq!(lines[2]["id"], 3);
    assert_eq!(lines[3], list_changed());
    assert!(
        lines[4]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "plugin.examples.tools.read-gravity")
    );
    assert_eq!(lines[5]["result"]["isError"], false);
    assert_eq!(
        lines[6]["result"]["structuredContent"]["gravity"],
        json!([0.0, -2.0, 0.0])
    );
    assert_eq!(
        lines[7]["result"]["structuredContent"]["diagnostics"]["steps"],
        0
    );
    assert_eq!(lines[9], list_changed());
    assert_eq!(lines[10]["id"], 9);
    assert_eq!(lines[10]["error"]["code"], -32602);
}
