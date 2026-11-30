use std::cell::Cell;
use std::rc::Rc;

use flex_physics::{BoxSpec, PhysicsError, Scenario, Simulation};
use flex_plugin_api::{
    Capability, Fault, Hook, MAX_COMMANDS_PER_STEP, MAX_PLUGIN_TOOL_DESCRIPTION_BYTES,
    MAX_PLUGIN_TOOL_IO_BYTES, MAX_PLUGIN_TOOL_NAME_LEN, MAX_PLUGIN_TOOL_SCHEMA_BYTES,
    MAX_PLUGIN_TOOLS, MAX_PLUGIN_TOOLS_PER_PLUGIN, Plugin, PluginCommand, PluginError, PluginHost,
    PluginManifest, PluginState, PluginTool, PluginToolCallError, StepContext, ToolContext,
    qualified_tool_name,
};
use serde_json::{Value, json};

fn tool(name: &str) -> PluginTool {
    PluginTool::new(name, "A test tool", json!({"type": "object"}))
}

struct Probe {
    name: String,
    capabilities: Vec<Capability>,
    tools: Vec<PluginTool>,
    add_on_step: bool,
    calls: Rc<Cell<usize>>,
}

impl Probe {
    fn new(name: &str, capabilities: &[Capability]) -> Self {
        Self {
            name: name.into(),
            capabilities: capabilities.to_vec(),
            tools: vec![tool("act")],
            add_on_step: false,
            calls: Rc::new(Cell::new(0)),
        }
    }
}

impl Plugin for Probe {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new(self.name.clone(), &self.capabilities)
    }

    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        if self.add_on_step {
            self.add_on_step = false;
            self.tools.push(tool("from-step"));
            ctx.tools_changed();
        }
        Ok(())
    }

    fn mcp_tools(&self) -> Result<Vec<PluginTool>, PluginError> {
        Ok(self.tools.clone())
    }

    fn call_mcp_tool(
        &mut self,
        _: &str,
        arguments: Value,
        ctx: &mut ToolContext<'_>,
    ) -> Result<Value, PluginError> {
        self.calls.set(self.calls.get() + 1);
        match arguments["action"].as_str().unwrap_or_default() {
            "toggle" => {
                if arguments["enabled"] == true {
                    if !self.tools.iter().any(|entry| entry.name == "extra") {
                        self.tools.push(tool("extra"));
                    }
                } else {
                    self.tools.retain(|entry| entry.name != "extra");
                }
                ctx.tools_changed();
                Ok(json!({"ok": true}))
            }
            "unchanged" => {
                ctx.tools_changed();
                Ok(json!({"ok": true}))
            }
            "describe" => {
                self.tools[0].description = "Updated description".into();
                ctx.tools_changed();
                Ok(json!({"ok": true}))
            }
            "read" => Ok(json!({"gravity": ctx.world().gravity()?})),
            "set" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                Ok(json!({"ok": true}))
            }
            "invalid" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                Err(PluginError::InvalidArguments("bad input".into()))
            }
            "changed-error" => {
                self.tools.push(tool("extra"));
                ctx.tools_changed();
                Err(PluginError::InvalidArguments("bad input".into()))
            }
            "panic" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                panic!("tool panic")
            }
            "fatal" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                Err(PluginError::Failed("tool failure".into()))
            }
            "invalid-refresh" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                self.tools.push(tool("act"));
                ctx.tools_changed();
                Ok(json!({"ok": true}))
            }
            "output" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                let len = arguments["len"].as_u64().unwrap() as usize;
                Ok(json!({"payload": "x".repeat(len)}))
            }
            "invalid-output" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                Ok(json!([]))
            }
            "budget" => {
                for _ in 0..=MAX_COMMANDS_PER_STEP {
                    ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                }
                Ok(json!({}))
            }
            "budget-ok" => {
                for _ in 0..MAX_COMMANDS_PER_STEP {
                    ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                }
                Ok(json!({}))
            }
            "box-limit" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                ctx.submit(PluginCommand::AddBox(BoxSpec::default()))?;
                Ok(json!({}))
            }
            "invalid-command" => {
                ctx.submit(PluginCommand::SetGravity([0.0, -5.0, 0.0]))?;
                ctx.submit(PluginCommand::SetGravity([f32::NAN, 0.0, 0.0]))?;
                Ok(json!({}))
            }
            _ => Err(PluginError::InvalidArguments("unknown action".into())),
        }
    }
}

fn started(probe: Probe) -> (PluginHost, Simulation) {
    let mut host = PluginHost::new();
    host.register(Box::new(probe)).unwrap();
    let sim = Simulation::new(Scenario::default()).unwrap();
    assert!(host.start(&sim).unwrap().is_empty());
    (host, sim)
}

#[test]
fn tool_calls_require_a_running_host() {
    let mut host = PluginHost::new();
    host.register(Box::new(Probe::new("phases", &[]))).unwrap();
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    assert_eq!(
        host.call_mcp_tool(&mut sim, "plugin.phases.act", json!({}), 1000)
            .unwrap_err()
            .code(),
        "invalid_phase"
    );
    host.start(&sim).unwrap();
    host.shutdown().unwrap();
    assert_eq!(
        host.call_mcp_tool(&mut sim, "plugin.phases.act", json!({}), 1000)
            .unwrap_err()
            .code(),
        "invalid_phase"
    );
}

#[test]
fn tools_are_namespaced_and_change_only_when_marked_and_different() {
    let mut first = Probe::new("one", &[]);
    first.add_on_step = true;
    let mut host = PluginHost::new();
    host.register(Box::new(first)).unwrap();
    host.register(Box::new(Probe::new("one.child", &[])))
        .unwrap();
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    assert!(host.start(&sim).unwrap().is_empty());
    assert!(host.has_tool("plugin.one.act"));
    assert!(host.has_tool("plugin.one.child.act"));
    assert!(!host.has_tool("one.act"));
    assert!(!host.has_tool("sim_state"));
    let revision = host.tools_revision();
    host.call_mcp_tool(
        &mut sim,
        "plugin.one.act",
        json!({"action": "unchanged"}),
        1000,
    )
    .unwrap();
    assert_eq!(host.tools_revision(), revision);
    host.call_mcp_tool(
        &mut sim,
        "plugin.one.act",
        json!({"action": "toggle", "enabled": true}),
        1000,
    )
    .unwrap();
    assert!(host.has_tool("plugin.one.extra"));
    assert!(host.tools_revision() > revision);
    let after_toggle = host.tools_revision();
    host.pre_step(&mut sim).unwrap();
    assert!(host.has_tool("plugin.one.from-step"));
    assert!(host.tools_revision() > after_toggle);
    let after_step = host.tools_revision();
    host.call_mcp_tool(
        &mut sim,
        "plugin.one.act",
        json!({"action": "describe"}),
        1000,
    )
    .unwrap();
    assert!(host.tools_revision() > after_step);
    assert_eq!(
        host.tools().next().unwrap().1.description,
        "Updated description"
    );
    assert_eq!(sim.diagnostics().steps, 0);
    host.shutdown().unwrap();
    assert_eq!(host.tools().count(), 0);
}

#[test]
fn invalid_tool_metadata_and_catalog_limits_fault_the_owner() {
    let invalid_cases = [
        vec![tool("bad.name")],
        vec![tool("sim_state")],
        vec![tool(&"x".repeat(MAX_PLUGIN_TOOL_NAME_LEN + 1))],
        vec![tool("dup"), tool("dup")],
        vec![PluginTool::new("a", "", json!({"type":"object"}))],
        vec![PluginTool::new(
            "a",
            "d".repeat(MAX_PLUGIN_TOOL_DESCRIPTION_BYTES + 1),
            json!({"type":"object"}),
        )],
        vec![PluginTool::new("a", "a", json!({"type":"array"}))],
    ];
    for tools in invalid_cases {
        let mut probe = Probe::new("invalid", &[]);
        probe.tools = tools;
        let mut host = PluginHost::new();
        host.register(Box::new(probe)).unwrap();
        let sim = Simulation::new(Scenario::default()).unwrap();
        let faults = host.start(&sim).unwrap();
        assert_eq!(faults[0].1.code(), "invalid_tool_definition");
        assert_eq!(host.tools().count(), 0);
    }

    let schema_base = json!({"type": "object", "title": ""});
    let schema_overhead = serde_json::to_vec(&schema_base).unwrap().len();
    let mut probe = Probe::new(&"a".repeat(64), &[]);
    probe.tools = vec![PluginTool::new(
        "b".repeat(MAX_PLUGIN_TOOL_NAME_LEN),
        "d".repeat(MAX_PLUGIN_TOOL_DESCRIPTION_BYTES),
        json!({"type":"object", "title": "x".repeat(MAX_PLUGIN_TOOL_SCHEMA_BYTES - schema_overhead)}),
    )];
    let (host, _) = started(probe);
    let (plugin, definition) = host.tools().next().unwrap();
    assert_eq!(qualified_tool_name(plugin, &definition.name).len(), 128);

    let mut oversized = Probe::new("oversized", &[]);
    oversized.tools = vec![PluginTool::new(
        "a",
        "a",
        json!({"type":"object", "title": "x".repeat(MAX_PLUGIN_TOOL_SCHEMA_BYTES - schema_overhead + 1)}),
    )];
    let mut host = PluginHost::new();
    host.register(Box::new(oversized)).unwrap();
    let sim = Simulation::new(Scenario::default()).unwrap();
    assert_eq!(host.start(&sim).unwrap()[0].1.code(), "limit_exceeded");

    let mut host = PluginHost::new();
    for index in 0..=MAX_PLUGIN_TOOLS / MAX_PLUGIN_TOOLS_PER_PLUGIN {
        let mut probe = Probe::new(&format!("p{index}"), &[]);
        let count = if index == MAX_PLUGIN_TOOLS / MAX_PLUGIN_TOOLS_PER_PLUGIN {
            1
        } else {
            MAX_PLUGIN_TOOLS_PER_PLUGIN
        };
        probe.tools = (0..count).map(|i| tool(&format!("t{i}"))).collect();
        host.register(Box::new(probe)).unwrap();
    }
    let faults = host.start(&sim).unwrap();
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0].1.code(), "limit_exceeded");
    assert_eq!(host.tools().count(), MAX_PLUGIN_TOOLS);

    let mut over_per_plugin = Probe::new("too-many", &[]);
    over_per_plugin.tools = (0..=MAX_PLUGIN_TOOLS_PER_PLUGIN)
        .map(|index| tool(&format!("t{index}")))
        .collect();
    let mut host = PluginHost::new();
    host.register(Box::new(over_per_plugin)).unwrap();
    assert_eq!(host.start(&sim).unwrap()[0].1.code(), "limit_exceeded");
}

#[test]
fn calls_enforce_capabilities_and_discard_commands_on_callback_errors() {
    let (mut host, mut sim) = started(Probe::new("denied", &[]));
    for (action, capability) in [
        ("read", Capability::ReadWorld),
        ("set", Capability::CommandWorld),
    ] {
        let error = host
            .call_mcp_tool(
                &mut sim,
                "plugin.denied.act",
                json!({"action": action}),
                1000,
            )
            .unwrap_err();
        assert_eq!(
            error,
            PluginToolCallError::Plugin(PluginError::CapabilityDenied(capability))
        );
    }
    assert_eq!(sim.gravity(), [0.0, -9.81, 0.0]);
    assert!(host.has_tool("plugin.denied.act"));

    let (mut host, mut sim) = started(Probe::new("writer", &[Capability::CommandWorld]));
    for action in ["invalid", "budget", "invalid-output"] {
        let error = host
            .call_mcp_tool(
                &mut sim,
                "plugin.writer.act",
                json!({"action": action}),
                1000,
            )
            .unwrap_err();
        assert_eq!(
            error.code(),
            match action {
                "invalid" => "invalid_arguments",
                "budget" => "command_budget_exceeded",
                _ => "invalid_tool_output",
            }
        );
        assert_eq!(sim.gravity(), [0.0, -9.81, 0.0]);
        assert!(host.has_tool("plugin.writer.act"));
    }
    host.call_mcp_tool(
        &mut sim,
        "plugin.writer.act",
        json!({"action": "budget-ok"}),
        1000,
    )
    .unwrap();
    assert_eq!(sim.gravity(), [0.0, -5.0, 0.0]);
    assert_eq!(sim.diagnostics().steps, 0);
}

#[test]
fn input_and_output_sizes_are_enforced_at_the_exact_boundary() {
    let probe = Probe::new("bounded", &[Capability::CommandWorld]);
    let calls = probe.calls.clone();
    let (mut host, mut sim) = started(probe);
    assert_eq!(
        host.call_mcp_tool(&mut sim, "plugin.bounded.act", json!([]), 1000)
            .unwrap_err()
            .code(),
        "invalid_arguments"
    );
    assert_eq!(calls.get(), 0);
    let input_base = json!({"action":"unchanged", "payload":""});
    let input_overhead = serde_json::to_vec(&input_base).unwrap().len();
    let input = |extra| json!({"action":"unchanged", "payload": "x".repeat(MAX_PLUGIN_TOOL_IO_BYTES - input_overhead + extra)});
    host.call_mcp_tool(&mut sim, "plugin.bounded.act", input(0), 1000)
        .unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(
        host.call_mcp_tool(&mut sim, "plugin.bounded.act", input(1), 1000)
            .unwrap_err()
            .code(),
        "limit_exceeded"
    );
    assert_eq!(calls.get(), 1, "oversized input never reaches the plugin");

    let overhead = serde_json::to_vec(&json!({"payload":""})).unwrap().len();
    let output_len = MAX_PLUGIN_TOOL_IO_BYTES - overhead;
    let output = host
        .call_mcp_tool(
            &mut sim,
            "plugin.bounded.act",
            json!({"action": "output", "len": output_len}),
            1000,
        )
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&output).unwrap().len(),
        MAX_PLUGIN_TOOL_IO_BYTES
    );
    sim.set_gravity([0.0, -9.81, 0.0]).unwrap();
    assert_eq!(
        host.call_mcp_tool(
            &mut sim,
            "plugin.bounded.act",
            json!({"action": "output", "len": output_len + 1}),
            1000,
        )
        .unwrap_err()
        .code(),
        "limit_exceeded"
    );
    assert_eq!(sim.gravity(), [0.0, -9.81, 0.0]);
}

#[test]
fn rejected_commands_report_partial_effects_and_never_advance_physics() {
    let (mut host, mut sim) = started(Probe::new(
        "writer",
        &[Capability::CommandWorld, Capability::SpawnBodies],
    ));
    let error = host
        .call_mcp_tool(
            &mut sim,
            "plugin.writer.act",
            json!({"action": "invalid-command"}),
            1000,
        )
        .unwrap_err();
    assert_eq!(
        error,
        PluginToolCallError::CommandRejected {
            command: "set_gravity",
            applied: 1,
            error: PhysicsError::InvalidConfiguration,
        }
    );
    assert_eq!(sim.gravity(), [0.0, -5.0, 0.0]);
    let error = host
        .call_mcp_tool(
            &mut sim,
            "plugin.writer.act",
            json!({"action": "box-limit"}),
            1,
        )
        .unwrap_err();
    assert_eq!(error, PluginToolCallError::BoxLimit { applied: 1 });
    assert_eq!(sim.box_ids().count(), 1);
    assert_eq!(sim.diagnostics().steps, 0);
}

#[test]
fn faults_remove_tools_and_bad_refresh_discards_commands() {
    for action in ["panic", "fatal", "invalid-refresh"] {
        let (mut host, mut sim) = started(Probe::new("fault", &[Capability::CommandWorld]));
        let revision = host.tools_revision();
        let error = host
            .call_mcp_tool(
                &mut sim,
                "plugin.fault.act",
                json!({"action": action}),
                1000,
            )
            .unwrap_err();
        assert_eq!(
            error.code(),
            match action {
                "panic" => "plugin_panicked",
                "fatal" => "plugin_failed",
                _ => "invalid_tool_definition",
            }
        );
        assert!(!host.has_tool("plugin.fault.act"));
        assert!(host.tools_revision() > revision);
        assert_eq!(sim.gravity(), [0.0, -9.81, 0.0]);
        assert!(matches!(
            host.plugins().next().unwrap().state,
            PluginState::Faulted(Fault::Panicked {
                hook: Hook::ToolCall,
                ..
            }) | PluginState::Faulted(Fault::Failed {
                hook: Hook::ToolCall,
                ..
            }) | PluginState::Faulted(Fault::Failed {
                hook: Hook::ToolRegistration,
                ..
            })
        ));
    }

    let (mut host, mut sim) = started(Probe::new("recoverable", &[]));
    let revision = host.tools_revision();
    let error = host
        .call_mcp_tool(
            &mut sim,
            "plugin.recoverable.act",
            json!({"action": "changed-error"}),
            1000,
        )
        .unwrap_err();
    assert_eq!(error.code(), "invalid_arguments");
    assert!(host.has_tool("plugin.recoverable.extra"));
    assert!(host.tools_revision() > revision);
}
