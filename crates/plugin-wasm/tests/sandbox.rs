//! Adversarial tests of the WASM sandbox, always through `PluginHost`.

use std::time::Instant;

use flex_physics::{BoxId, BoxSpec, PhysicsError, Scenario, Simulation};
use flex_plugin_api::{
    Capabilities, Capability, Fault, Hook, HostError, MAX_COMMANDS_PER_STEP, Plugin, PluginCommand,
    PluginError, PluginHost, PluginId, PluginState,
};
use flex_plugin_wasm::{LoadError, SandboxLimits, TrapKind, WasmPlugin};

const READ_WORLD: i32 = 1;
const READ_BODIES: i32 = 2;
const COMMAND_WORLD: i32 = 16;
const COMMAND_BODIES: i32 = 32;
const SPAWN_BODIES: i32 = 64;

const WIND_BINARY: &[u8] = include_bytes!("..\\..\\..\\schemas\\examples\\plugins\\wasm-wind.wasm");
const WIND_SOURCE: &str = include_str!("..\\..\\..\\schemas\\examples\\plugins\\wasm-wind.wat");

#[test]
fn wind_binary_matches_wat() {
    assert_eq!(WIND_BINARY, wasm(WIND_SOURCE));
}

const IMPORTS: &str = r#"
  (import "flex" "gravity" (func $gravity (param i32) (result i32)))
  (import "flex" "timestep" (func $timestep (param i32) (result i32)))
  (import "flex" "is_paused" (func $is_paused (result i32)))
  (import "flex" "box_count" (func $box_count (result i32)))
  (import "flex" "box_state" (func $box_state (param i32 i32) (result i32)))
  (import "flex" "contact_count" (func $contact_count (result i32)))
  (import "flex" "set_gravity" (func $set_gravity (param f32 f32 f32) (result i32)))
  (import "flex" "add_box" (func $add_box (param f32 f32 f32 f32 f32 f32 f32 f32 f32 f32) (result i32)))
  (import "flex" "set_box_locks" (func $set_box_locks (param i32 i32) (result i32)))
  (import "flex" "set_box_properties" (func $set_box_properties (param i32 f32 f32 f32 f32 i32) (result i32)))
  (import "flex" "apply_box_impulse" (func $apply_box_impulse (param i32 f32 f32 f32) (result i32)))
"#;

const STEP_OK: &str = r#"(func (export "flex_on_step") (param i64) (result i32) (i32.const 0))"#;

/// `(if (i32.ne EXPR WANT) (then (return (i32.const CODE))))`: a failed guest
/// check faults the plugin with `guest_status: CODE`.
fn expect(expr: &str, want: i32, code: i32) -> String {
    format!("(if (i32.ne {expr} (i32.const {want})) (then (return (i32.const {code}))))")
}

const ADD_BOX: &str = "(call $add_box (f32.const 0) (f32.const 3) (f32.const 0) \
    (f32.const 0.25) (f32.const 0.25) (f32.const 0.25) (f32.const 1) \
    (f32.const 0) (f32.const 0) (f32.const 0))";

/// Guest module text with all `flex` imports, a name data segment at offset
/// 0 and the manifest exports. `funcs` must define `flex_on_step`.
struct Guest<'a> {
    name: &'a str,
    name_len: Option<u32>,
    name_ptr: u32,
    api: i32,
    caps: i32,
    memory: &'a str,
    funcs: String,
}

fn guest<'a>(name: &'a str, caps: i32, funcs: impl Into<String>) -> Guest<'a> {
    Guest {
        name,
        name_len: None,
        name_ptr: 0,
        api: 1,
        caps,
        memory: "1",
        funcs: funcs.into(),
    }
}

impl<'a> Guest<'a> {
    fn memory(mut self, memory: &'a str) -> Self {
        self.memory = memory;
        self
    }

    fn wat(&self) -> String {
        let len = self.name_len.unwrap_or(self.name.len() as u32);
        let packed = u64::from(self.name_ptr) | (u64::from(len) << 32);
        format!(
            r#"(module {IMPORTS}
  (memory (export "memory") {memory})
  (data (i32.const 0) "{name}")
  (func (export "flex_api_version") (result i32) (i32.const {api}))
  (func (export "flex_name") (result i64) (i64.const {packed}))
  (func (export "flex_capabilities") (result i32) (i32.const {caps}))
  {funcs})"#,
            memory = self.memory,
            name = self.name,
            api = self.api,
            caps = self.caps,
            funcs = self.funcs,
        )
    }

    fn load(&self) -> Result<WasmPlugin, LoadError> {
        self.load_with(SandboxLimits::default())
    }

    fn load_with(&self, limits: SandboxLimits) -> Result<WasmPlugin, LoadError> {
        WasmPlugin::load(
            &wasm(&self.wat()),
            limits,
            Capabilities::of(&Capability::ALL),
        )
    }

    fn plugin(&self) -> WasmPlugin {
        self.load().expect("guest loads")
    }
}

fn wasm(wat: &str) -> Vec<u8> {
    wat::parse_str(wat).expect("valid WAT")
}

fn sim() -> Simulation {
    Simulation::new(Scenario::default()).unwrap()
}

fn started(plugins: Vec<WasmPlugin>, sim: &Simulation) -> (PluginHost, Vec<PluginId>) {
    let mut host = PluginHost::new();
    let ids = plugins
        .into_iter()
        .map(|p| host.register(Box::new(p)).expect("registers"))
        .collect();
    assert!(host.start(sim).unwrap().is_empty());
    (host, ids)
}

fn state(host: &PluginHost, id: PluginId) -> PluginState {
    host.plugin(id).unwrap().state
}

fn step_failure(message: &str) -> PluginState {
    PluginState::Faulted(Fault::Failed {
        hook: Hook::Step,
        error: PluginError::Failed(message.to_owned()),
    })
}

/// Body of `flex_on_step` that only runs on tick 0.
fn on_first_tick(body: &str) -> String {
    format!(
        r#"(func (export "flex_on_step") (param $tick i64) (result i32)
  (if (i64.ne (local.get $tick) (i64.const 0)) (then (return (i32.const 0))))
  {body}
  (i32.const 0))"#
    )
}

#[test]
fn guest_reads_world_and_submits_commands_through_the_host() {
    let body = [
        expect("(call $gravity (i32.const 1024))", 0, 100),
        "(if (f32.ne (f32.load (i32.const 1028)) (f32.const -9.81)) (then (return (i32.const 101))))".to_owned(),
        expect("(call $timestep (i32.const 1040))", 0, 102),
        "(if (i32.eqz (f64.gt (f64.load (i32.const 1040)) (f64.const 0))) (then (return (i32.const 103))))".to_owned(),
        expect("(call $is_paused)", 0, 104),
        expect("(call $box_count)", 1, 105),
        expect("(call $box_state (i32.const 0) (i32.const 1100))", 0, 106),
        expect("(call $box_state (i32.const 5) (i32.const 1100))", -3, 107),
        expect(ADD_BOX, 0, 108),
        expect(
            "(call $set_gravity (f32.const 0) (f32.const -5) (f32.const 0))",
            0,
            109,
        ),
    ]
    .concat();
    let plugin = guest(
        "wasm.reader",
        READ_WORLD | READ_BODIES | COMMAND_WORLD | SPAWN_BODIES,
        on_first_tick(&body),
    )
    .plugin();
    let stats = plugin.stats();
    let mut sim = sim();
    let (mut host, ids) = started(vec![plugin], &sim);

    let report = host.pre_step(&mut sim).unwrap();

    assert!(report.faults.is_empty(), "{:?}", report.faults);
    let results: Vec<_> = report.outcomes.iter().map(|o| o.result.clone()).collect();
    assert_eq!(results, vec![Ok(Some(BoxId::from_index(1))), Ok(None)]);
    assert_eq!(sim.gravity(), [0.0, -5.0, 0.0]);
    assert_eq!(sim.box_ids().count(), 2);
    assert_eq!(state(&host, ids[0]), PluginState::Active);
    let stats = *stats.lock().unwrap();
    assert_eq!(stats.calls, 4, "3 manifest exports + 1 step");
    assert_eq!(stats.last_trap, None);
    assert_eq!(stats.memory_bytes, 64 * 1024);
}

#[test]
fn denied_capabilities_return_status_and_change_nothing() {
    let body = [
        expect("(call $gravity (i32.const 1024))", -1, 100),
        expect("(call $box_count)", -1, 101),
        expect("(call $box_state (i32.const 0) (i32.const 1100))", -1, 102),
        expect("(call $contact_count)", -1, 103),
        expect(
            "(call $set_gravity (f32.const 0) (f32.const 1) (f32.const 0))",
            -1,
            104,
        ),
        expect(ADD_BOX, -1, 105),
        expect("(call $set_box_locks (i32.const 0) (i32.const 1))", -1, 106),
        expect(
            "(call $apply_box_impulse (i32.const 0) (f32.const 1) (f32.const 0) (f32.const 0))",
            -1,
            107,
        ),
    ]
    .concat();
    let mut sim = sim();
    let gravity = sim.gravity();
    let (mut host, ids) = started(
        vec![guest("wasm.denied", 0, on_first_tick(&body)).plugin()],
        &sim,
    );

    let report = host.pre_step(&mut sim).unwrap();

    assert!(report.faults.is_empty(), "{:?}", report.faults);
    assert!(report.outcomes.is_empty());
    assert_eq!(sim.gravity(), gravity);
    assert_eq!(sim.box_ids().count(), 1);
    assert_eq!(state(&host, ids[0]), PluginState::Active);
}

#[test]
fn guest_cannot_grant_itself_capabilities() {
    let body = expect(
        "(call $set_gravity (f32.const 0) (f32.const -5) (f32.const 0))",
        0,
        100,
    );
    let module = wasm(
        &guest(
            "wasm.grant",
            READ_WORLD | COMMAND_WORLD,
            on_first_tick(&body),
        )
        .wat(),
    );
    let limits = SandboxLimits::default();
    assert_eq!(
        WasmPlugin::load(&module, limits, Capabilities::NONE).err(),
        Some(LoadError::CapabilityNotAllowed(Capability::ReadWorld))
    );
    assert_eq!(
        WasmPlugin::load(&module, limits, Capabilities::of(&[Capability::ReadWorld])).err(),
        Some(LoadError::CapabilityNotAllowed(Capability::CommandWorld))
    );

    let allowed = Capabilities::of(&[Capability::ReadWorld, Capability::CommandWorld]);
    let plugin = WasmPlugin::load(&module, limits, allowed).unwrap();
    let mut sim = sim();
    let (mut host, ids) = started(vec![plugin], &sim);
    let report = host.pre_step(&mut sim).unwrap();
    assert!(report.faults.is_empty());
    assert_eq!(sim.gravity(), [0.0, -5.0, 0.0]);
    assert_eq!(state(&host, ids[0]), PluginState::Active);
}

#[test]
fn command_budget_is_enforced_inside_the_guest() {
    let funcs = format!(
        r#"(func (export "flex_on_step") (param $tick i64) (result i32)
  (local $i i32)
  (if (i64.ne (local.get $tick) (i64.const 0)) (then (return (i32.const 0))))
  (block $done (loop $next
    (br_if $done (i32.ge_u (local.get $i) (i32.const {MAX_COMMANDS_PER_STEP})))
    {check}
    (local.set $i (i32.add (local.get $i) (i32.const 1)))
    (br $next)))
  {over}
  (i32.const 0))"#,
        check = expect(ADD_BOX, 0, 100),
        over = expect(ADD_BOX, -2, 101),
    );
    let mut sim = sim();
    let (mut host, ids) = started(
        vec![guest("wasm.spammer", SPAWN_BODIES, funcs).plugin()],
        &sim,
    );

    let report = host.pre_step(&mut sim).unwrap();

    assert!(report.faults.is_empty(), "{:?}", report.faults);
    assert_eq!(report.outcomes.len(), MAX_COMMANDS_PER_STEP);
    assert_eq!(sim.box_ids().count(), 1 + MAX_COMMANDS_PER_STEP);
    assert_eq!(state(&host, ids[0]), PluginState::Active);
}

#[test]
fn bad_pointers_and_arguments_return_status_without_trapping() {
    let body = [
        expect("(call $gravity (i32.const 65530))", -4, 100),
        expect("(call $gravity (i32.const -1))", -4, 101),
        expect("(call $box_state (i32.const -1) (i32.const 1100))", -3, 102),
        expect("(call $set_box_locks (i32.const -1) (i32.const 1))", -4, 103),
        expect("(call $set_box_locks (i32.const 0) (i32.const 64))", -4, 104),
        expect(
            "(call $set_box_properties (i32.const 0) (f32.const 0.5) (f32.const 0) (f32.const 0) (f32.const 0) (i32.const 2))",
            -4,
            105,
        ),
        expect("(call $set_box_locks (i32.const 99) (i32.const 1))", 0, 106),
        expect(
            "(call $apply_box_impulse (i32.const -1) (f32.const 1) (f32.const 0) (f32.const 0))",
            -4,
            107,
        ),
        expect(
            "(call $apply_box_impulse (i32.const 0) (f32.const nan) (f32.const 0) (f32.const 0))",
            0,
            108,
        ),
    ]
    .concat();
    let mut sim = sim();
    let (mut host, ids) = started(
        vec![
            guest(
                "wasm.fuzzy",
                READ_WORLD | READ_BODIES | COMMAND_BODIES,
                on_first_tick(&body),
            )
            .plugin(),
        ],
        &sim,
    );

    let report = host.pre_step(&mut sim).unwrap();

    assert!(report.faults.is_empty(), "{:?}", report.faults);
    assert_eq!(report.outcomes.len(), 2);
    assert_eq!(report.outcomes[0].result, Err(PhysicsError::UnknownBox));
    assert_eq!(
        report.outcomes[1].result,
        Err(PhysicsError::InvalidConfiguration)
    );
    assert_eq!(state(&host, ids[0]), PluginState::Active);
}

#[test]
fn init_reads_but_commands_are_out_of_phase() {
    let init = format!(
        r#"(func (export "flex_init") (result i32)
  {read}
  {command}
  (i32.const 0))"#,
        read = expect("(call $gravity (i32.const 1024))", 0, 100),
        command = expect(
            "(call $set_gravity (f32.const 0) (f32.const 1) (f32.const 0))",
            -5,
            101
        ),
    );
    let sim = sim();
    let (host, ids) = started(
        vec![
            guest(
                "wasm.init",
                READ_WORLD | COMMAND_WORLD,
                format!("{init} {STEP_OK}"),
            )
            .plugin(),
        ],
        &sim,
    );
    assert_eq!(state(&host, ids[0]), PluginState::Active);
}

#[test]
fn physics_still_validates_guest_commands() {
    let body = expect(
        "(call $set_gravity (f32.const nan) (f32.const 0) (f32.const 0))",
        0,
        100,
    );
    let mut sim = sim();
    let gravity = sim.gravity();
    let (mut host, _) = started(
        vec![guest("wasm.nan", COMMAND_WORLD, on_first_tick(&body)).plugin()],
        &sim,
    );

    let report = host.pre_step(&mut sim).unwrap();

    assert_eq!(report.outcomes.len(), 1);
    assert!(report.outcomes[0].result.is_err());
    assert_eq!(sim.gravity(), gravity);
}

#[test]
fn infinite_loop_runs_out_of_fuel_and_only_faults_that_plugin() {
    let spin = guest(
        "wasm.spin",
        0,
        r#"(func (export "flex_on_step") (param i64) (result i32)
  (loop $forever (br $forever))
  (i32.const 0))"#,
    )
    .plugin();
    let spin_stats = spin.stats();
    let steady = guest(
        "wasm.steady",
        SPAWN_BODIES,
        r#"(func (export "flex_on_step") (param $tick i64) (result i32)
  (call $add_box
    (f32.add (f32.const 2) (f32.convert_i64_u (local.get $tick))) (f32.const 3) (f32.const 0)
    (f32.const 0.25) (f32.const 0.25) (f32.const 0.25) (f32.const 1)
    (f32.const 0) (f32.const 0) (f32.const 0)))"#,
    )
    .plugin();
    let mut sim = sim();
    let (mut host, ids) = started(vec![spin, steady], &sim);

    let start = Instant::now();
    let first = host.step(&mut sim).unwrap();
    let elapsed = start.elapsed();
    for _ in 0..2 {
        host.step(&mut sim).unwrap();
    }

    eprintln!(
        "out_of_fuel with {} fuel: first step took {elapsed:?}",
        SandboxLimits::default().fuel_per_call
    );
    assert_eq!(first.faults.len(), 1);
    assert_eq!(state(&host, ids[0]), step_failure("wasm_trap: out_of_fuel"));
    assert_eq!(state(&host, ids[1]), PluginState::Active);
    assert_eq!(sim.box_ids().count(), 4, "steady plugin kept spawning");
    let stats = *spin_stats.lock().unwrap();
    assert_eq!(stats.last_trap, Some(TrapKind::OutOfFuel));
    assert_eq!(stats.last_fuel_used, SandboxLimits::default().fuel_per_call);
    assert_eq!(stats.calls, 4, "a faulted plugin receives no further calls");
}

#[test]
fn infinite_loop_in_a_manifest_export_fails_the_load() {
    let wat = r#"(module
  (memory (export "memory") 1)
  (func (export "flex_api_version") (result i32) (i32.const 1))
  (func (export "flex_name") (result i64) (loop $forever (br $forever)) (i64.const 0))
  (func (export "flex_capabilities") (result i32) (i32.const 0))
  (func (export "flex_on_step") (param i64) (result i32) (i32.const 0)))"#;
    assert_eq!(
        WasmPlugin::load(&wasm(wat), SandboxLimits::default(), Capabilities::NONE).err(),
        Some(LoadError::Trap {
            export: "flex_name",
            trap: TrapKind::OutOfFuel,
        })
    );
}

#[test]
fn fuel_is_replenished_for_each_step() {
    let limits = SandboxLimits {
        fuel_per_call: 20_000,
        ..SandboxLimits::default()
    };
    let funcs = r#"(func (export "flex_on_step") (param i64) (result i32)
  (local $i i32)
  (block $done (loop $next
    (br_if $done (i32.ge_u (local.get $i) (i32.const 1000)))
    (local.set $i (i32.add (local.get $i) (i32.const 1)))
    (br $next)))
  (i32.const 0))"#;
    let plugin = guest("wasm.resetfuel", 0, funcs).load_with(limits).unwrap();
    let stats = plugin.stats();
    let mut sim = sim();
    let (mut host, ids) = started(vec![plugin], &sim);
    let mut total_fuel = 0;

    for _ in 0..10 {
        let report = host.pre_step(&mut sim).unwrap();
        assert!(report.faults.is_empty(), "{:?}", report.faults);
        assert_eq!(state(&host, ids[0]), PluginState::Active);
        total_fuel += stats.lock().unwrap().last_fuel_used;
    }

    assert!(total_fuel > limits.fuel_per_call, "{total_fuel}");
}

#[test]
fn fuel_exhaustion_faults_init_and_shutdown_independently() {
    let limits = SandboxLimits {
        fuel_per_call: 2_000,
        ..SandboxLimits::default()
    };
    let init = guest(
        "wasm.spininit",
        0,
        format!(
            r#"(func (export "flex_init") (result i32)
  (loop $forever (br $forever)) (i32.const 0)) {STEP_OK}"#
        ),
    )
    .load_with(limits)
    .unwrap();
    let shutdown = guest(
        "wasm.spinshutdown",
        0,
        format!(r#"(func (export "flex_shutdown") (loop $forever (br $forever))) {STEP_OK}"#),
    )
    .load_with(limits)
    .unwrap();
    let sim = sim();
    let mut host = PluginHost::new();
    let init_id = host.register(Box::new(init)).unwrap();
    let shutdown_id = host.register(Box::new(shutdown)).unwrap();

    assert_eq!(
        host.start(&sim).unwrap(),
        vec![(
            init_id,
            Fault::Failed {
                hook: Hook::Init,
                error: PluginError::Failed("wasm_trap: out_of_fuel".to_owned()),
            }
        )]
    );
    assert_eq!(state(&host, shutdown_id), PluginState::Active);
    assert_eq!(
        host.shutdown().unwrap(),
        vec![(
            shutdown_id,
            Fault::Panicked {
                hook: Hook::Shutdown,
                message: "wasm_trap: out_of_fuel".to_owned(),
            }
        )]
    );
}

#[test]
fn bulk_memory_operations_are_charged_fuel() {
    let fill = r#"(func (export "flex_on_step") (param i64) (result i32)
  (memory.fill (i32.const 0) (i32.const 7) (i32.const 16777216))
  (i32.const 0))"#;
    let tight = SandboxLimits {
        fuel_per_call: 100_000,
        ..SandboxLimits::default()
    };
    let mut sim = sim();
    let poor = guest("wasm.poor", 0, fill)
        .memory("256")
        .load_with(tight)
        .unwrap();
    let rich = guest("wasm.rich", 0, fill).memory("256").plugin();
    let rich_stats = rich.stats();
    let (mut host, ids) = started(vec![poor, rich], &sim);

    host.pre_step(&mut sim).unwrap();

    assert_eq!(state(&host, ids[0]), step_failure("wasm_trap: out_of_fuel"));
    assert_eq!(state(&host, ids[1]), PluginState::Active);
    let used = rich_stats.lock().unwrap().last_fuel_used;
    eprintln!("memory.fill of 16 MiB used {used} fuel");
    assert!(used >= 16 * 1024 * 1024 / 64, "{used}");
}

#[test]
fn memory_growth_is_capped_without_trapping() {
    let limits = SandboxLimits {
        max_memory_bytes: 2 * 64 * 1024,
        ..SandboxLimits::default()
    };
    let body = [
        expect("(memory.grow (i32.const 1))", 1, 100),
        expect("(memory.grow (i32.const 1))", -1, 101),
        expect("(memory.grow (i32.const 65535))", -1, 102),
        expect("(memory.size)", 2, 103),
    ]
    .concat();
    let plugin = guest("wasm.grower", 0, on_first_tick(&body))
        .load_with(limits)
        .unwrap();
    let stats = plugin.stats();
    let mut sim = sim();
    let (mut host, ids) = started(vec![plugin], &sim);

    let report = host.pre_step(&mut sim).unwrap();

    assert!(report.faults.is_empty(), "{:?}", report.faults);
    assert_eq!(state(&host, ids[0]), PluginState::Active);
    assert_eq!(stats.lock().unwrap().memory_bytes, limits.max_memory_bytes);
}

#[test]
fn initial_memory_above_the_limit_fails_instantiation() {
    let too_big = guest("wasm.big", 0, STEP_OK).memory("257").load().err();
    assert!(
        matches!(too_big, Some(LoadError::Instantiation(_))),
        "{too_big:?}"
    );
    assert!(guest("wasm.big", 0, STEP_OK).memory("256").load().is_ok());
}

#[test]
fn table_growth_is_capped() {
    let limits = SandboxLimits {
        max_table_elements: 8,
        ..SandboxLimits::default()
    };
    let funcs = format!(
        r#"(table 4 funcref)
  {}"#,
        on_first_tick(
            &[
                expect("(table.grow (ref.null func) (i32.const 4))", 4, 100),
                expect("(table.grow (ref.null func) (i32.const 1))", -1, 101),
            ]
            .concat()
        )
    );
    let plugin = guest("wasm.table", 0, funcs).load_with(limits).unwrap();
    let mut sim = sim();
    let (mut host, ids) = started(vec![plugin], &sim);
    let report = host.pre_step(&mut sim).unwrap();
    assert!(report.faults.is_empty(), "{:?}", report.faults);
    assert_eq!(state(&host, ids[0]), PluginState::Active);

    let big = guest("wasm.table", 0, format!("(table 9 funcref) {STEP_OK}"))
        .load_with(limits)
        .err();
    assert!(matches!(big, Some(LoadError::Instantiation(_))), "{big:?}");
}

#[test]
fn only_flex_function_imports_are_allowed() {
    let forbidden = |import: &str| {
        let wat = format!(
            r#"(module {import}
  (memory (export "memory") 1)
  (func (export "flex_api_version") (result i32) (i32.const 1))
  (func (export "flex_name") (result i64) (i64.const 0))
  (func (export "flex_capabilities") (result i32) (i32.const 0))
  {STEP_OK})"#
        );
        WasmPlugin::load(&wasm(&wat), SandboxLimits::default(), Capabilities::NONE).err()
    };
    let rejected = |module: &str, name: &str| {
        Some(LoadError::ForbiddenImport {
            module: module.to_owned(),
            name: name.to_owned(),
        })
    };

    assert_eq!(
        forbidden(
            r#"(import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))"#
        ),
        rejected("wasi_snapshot_preview1", "fd_write")
    );
    assert_eq!(
        forbidden(r#"(import "env" "clock" (func (result i64)))"#),
        rejected("env", "clock")
    );
    assert_eq!(
        forbidden(r#"(import "flex" "open_file" (func (param i32) (result i32)))"#),
        rejected("flex", "open_file")
    );
    assert_eq!(
        forbidden(r#"(import "flex" "host_memory" (memory 1))"#),
        rejected("flex", "host_memory")
    );
    // Allowed names with another kind or signature fail at link time.
    for import in [
        r#"(import "flex" "gravity" (global i32))"#,
        r#"(import "flex" "gravity" (func (param i64) (result i32)))"#,
    ] {
        assert!(
            matches!(forbidden(import), Some(LoadError::Instantiation(_))),
            "{import}"
        );
    }
}

#[test]
fn unbounded_recursion_overflows_the_stack() {
    let funcs = r#"(func $down (param i32) (result i32)
  (call $down (i32.add (local.get 0) (i32.const 1))))
(func (export "flex_on_step") (param i64) (result i32)
  (call $down (i32.const 0)))"#;
    let mut sim = sim();
    let (mut host, ids) = started(vec![guest("wasm.deep", 0, funcs).plugin()], &sim);
    host.pre_step(&mut sim).unwrap();
    assert_eq!(
        state(&host, ids[0]),
        step_failure("wasm_trap: stack_overflow")
    );
}

fn finite_recursion(depth: u32) -> String {
    format!(
        r#"(func $down (param $n i32) (result i32)
  (if (result i32) (i32.eqz (local.get $n))
    (then (i32.const 0))
    (else (i32.add (local.get $n)
      (call $down (i32.sub (local.get $n) (i32.const 1)))))))
(func (export "flex_on_step") (param i64) (result i32)
  (drop (call $down (i32.const {depth})))
  (i32.const 0))"#
    )
}

#[test]
fn recursion_depth_limit_is_independent_of_fuel() {
    let funcs = finite_recursion(64);
    let shallow = SandboxLimits {
        max_recursion_depth: 16,
        ..SandboxLimits::default()
    };
    let plugin = guest("wasm.shallow", 0, &funcs).load_with(shallow).unwrap();
    let control = guest("wasm.deepcontrol", 0, &funcs).plugin();
    let mut sim = sim();
    let (mut host, ids) = started(vec![plugin, control], &sim);

    host.pre_step(&mut sim).unwrap();

    assert_eq!(
        state(&host, ids[0]),
        step_failure("wasm_trap: stack_overflow")
    );
    assert_eq!(state(&host, ids[1]), PluginState::Active);
}

#[test]
fn value_stack_limit_is_independent_of_recursion_depth() {
    let funcs = finite_recursion(200);
    let shallow_stack = SandboxLimits {
        max_stack_bytes: 1_000,
        max_recursion_depth: 512,
        ..SandboxLimits::default()
    };
    let ample_stack = SandboxLimits {
        max_recursion_depth: 512,
        ..SandboxLimits::default()
    };
    let plugin = guest("wasm.smallstack", 0, &funcs)
        .load_with(shallow_stack)
        .unwrap();
    let control = guest("wasm.stackcontrol", 0, &funcs)
        .load_with(ample_stack)
        .unwrap();
    let mut sim = sim();
    let (mut host, ids) = started(vec![plugin, control], &sim);

    host.pre_step(&mut sim).unwrap();

    assert_eq!(
        state(&host, ids[0]),
        step_failure("wasm_trap: stack_overflow")
    );
    assert_eq!(state(&host, ids[1]), PluginState::Active);
}

#[test]
fn module_shape_is_checked_before_running_guest_code() {
    let good = wasm(&guest("wasm.shape", 0, STEP_OK).wat());
    let small = SandboxLimits {
        max_module_bytes: good.len() - 1,
        ..SandboxLimits::default()
    };
    assert_eq!(
        WasmPlugin::load(&good, small, Capabilities::NONE).err(),
        Some(LoadError::ModuleTooLarge {
            size: good.len(),
            max: good.len() - 1,
        })
    );
    assert!(matches!(
        WasmPlugin::load(
            b"\0asm garbage",
            SandboxLimits::default(),
            Capabilities::NONE
        ),
        Err(LoadError::InvalidModule(_))
    ));

    let start = guest(
        "wasm.start",
        0,
        format!("(func $boot) (start $boot) {STEP_OK}"),
    )
    .load()
    .err();
    assert!(
        matches!(start, Some(LoadError::InvalidModule(_))),
        "{start:?}"
    );

    let missing = guest("wasm.nostep", 0, "").load().err();
    assert_eq!(missing, Some(LoadError::MissingExport("flex_on_step")));
    let wrong = guest(
        "wasm.wrong",
        0,
        r#"(func (export "flex_on_step") (result i32) (i32.const 0))"#,
    )
    .load()
    .err();
    assert_eq!(wrong, Some(LoadError::MissingExport("flex_on_step")));
    let bad_init = guest(
        "wasm.badinit",
        0,
        format!(r#"(func (export "flex_init") (param i32)) {STEP_OK}"#),
    )
    .load()
    .err();
    assert_eq!(bad_init, Some(LoadError::MissingExport("flex_init")));
}

#[test]
fn invalid_limits_are_rejected() {
    let module = wasm(&guest("wasm.limits", 0, STEP_OK).wat());
    for limits in [
        SandboxLimits {
            fuel_per_call: 0,
            ..SandboxLimits::default()
        },
        SandboxLimits {
            max_recursion_depth: 0,
            ..SandboxLimits::default()
        },
        SandboxLimits {
            max_stack_bytes: 999,
            ..SandboxLimits::default()
        },
    ] {
        assert_eq!(
            WasmPlugin::load(&module, limits, Capabilities::NONE).err(),
            Some(LoadError::InvalidLimits)
        );
    }
}

#[test]
fn malformed_manifests_are_rejected() {
    let invalid = |g: Guest<'_>| matches!(g.load(), Err(LoadError::InvalidManifest(_)));
    let mut long = guest("wasm.long", 0, STEP_OK);
    long.name_len = Some(1025);
    assert!(invalid(long));
    let mut outside = guest("wasm.outside", 0, STEP_OK);
    outside.name_ptr = 65534;
    assert!(invalid(outside));
    let mut not_utf8 = guest("\\ff\\fe", 0, STEP_OK);
    not_utf8.name_len = Some(2);
    assert!(invalid(not_utf8));
    assert!(invalid(guest("wasm.caps", 0x80, STEP_OK)));
    assert!(invalid(guest("wasm.caps", -1, STEP_OK)));
}

#[test]
fn host_validates_name_and_api_version() {
    let mut host = PluginHost::new();
    let mut future = guest("wasm.future", 0, STEP_OK);
    future.api = 2;
    assert_eq!(
        host.register(Box::new(future.plugin())).err(),
        Some(HostError::UnsupportedApiVersion {
            found: 2,
            expected: 1,
        })
    );
    let bad = host.register(Box::new(guest("Bad Name", 0, STEP_OK).plugin()));
    assert_eq!(
        bad.err(),
        Some(HostError::InvalidName("Bad Name".to_owned()))
    );
}

#[test]
fn failed_or_trapped_steps_discard_queued_commands() {
    let queue = expect(
        "(call $set_gravity (f32.const 0) (f32.const -1) (f32.const 0))",
        0,
        100,
    );
    let trapping = guest(
        "wasm.trap",
        COMMAND_WORLD,
        format!(r#"(func (export "flex_on_step") (param i64) (result i32) {queue} (unreachable))"#),
    )
    .plugin();
    let failing = guest(
        "wasm.fail",
        COMMAND_WORLD,
        format!(r#"(func (export "flex_on_step") (param i64) (result i32) {queue} (i32.const 7))"#),
    )
    .plugin();
    let mut sim = sim();
    let gravity = sim.gravity();
    let (mut host, ids) = started(vec![trapping, failing], &sim);

    let report = host.pre_step(&mut sim).unwrap();

    assert!(report.outcomes.is_empty());
    assert_eq!(sim.gravity(), gravity);
    assert_eq!(state(&host, ids[0]), step_failure("wasm_trap: unreachable"));
    assert_eq!(state(&host, ids[1]), step_failure("guest_status: 7"));
}

#[test]
fn memory_faults_stay_inside_one_instance() {
    let writer = guest(
        "wasm.writer",
        0,
        r#"(func (export "flex_on_step") (param $tick i64) (result i32)
  (i32.store (i32.const 2048) (i32.const 42))
  (if (i64.eq (local.get $tick) (i64.const 1))
    (then (i32.store (i32.const 70000) (i32.const 1))))
  (i32.const 0))"#,
    )
    .plugin();
    let reader = guest(
        "wasm.reader",
        SPAWN_BODIES,
        format!(
            r#"(func (export "flex_on_step") (param i64) (result i32)
  {isolated}
  {add}
  (i32.const 0))"#,
            isolated = expect("(i32.load (i32.const 2048))", 0, 100),
            add = expect(ADD_BOX, 0, 101),
        ),
    )
    .plugin();
    let mut sim = sim();
    let (mut host, ids) = started(vec![writer, reader], &sim);

    for _ in 0..3 {
        host.pre_step(&mut sim).unwrap();
    }

    assert_eq!(
        state(&host, ids[0]),
        step_failure("wasm_trap: memory_out_of_bounds")
    );
    assert_eq!(state(&host, ids[1]), PluginState::Active);
    assert_eq!(sim.box_ids().count(), 4);
}

#[test]
fn lifecycle_failures_map_to_host_faults() {
    let init = guest(
        "wasm.init",
        0,
        format!(r#"(func (export "flex_init") (result i32) (i32.const 3)) {STEP_OK}"#),
    )
    .plugin();
    let shutdown = guest(
        "wasm.shutdown",
        0,
        format!(r#"(func (export "flex_shutdown") (unreachable)) {STEP_OK}"#),
    )
    .plugin();
    let sim = sim();
    let mut host = PluginHost::new();
    let init_id = host.register(Box::new(init)).unwrap();
    let shutdown_id = host.register(Box::new(shutdown)).unwrap();

    let faults = host.start(&sim).unwrap();
    assert_eq!(
        faults,
        vec![(
            init_id,
            Fault::Failed {
                hook: Hook::Init,
                error: PluginError::Failed("guest_status: 3".to_owned()),
            }
        )]
    );
    let faults = host.shutdown().unwrap();
    assert_eq!(
        faults,
        vec![(
            shutdown_id,
            Fault::Panicked {
                hook: Hook::Shutdown,
                message: "wasm_trap: unreachable".to_owned(),
            }
        )]
    );
}

fn deterministic_run() -> (Vec<PluginCommand>, Vec<[f32; 3]>, u64) {
    let body = r#"(func (export "flex_on_step") (param $tick i64) (result i32)
  (if (i64.ge_u (local.get $tick) (i64.const 5)) (then (return (i32.const 0))))
  (drop (call $box_state (i32.const 0) (i32.const 1100)))
  (call $add_box
    (f32.add (f32.load (i32.const 1100)) (f32.convert_i64_u (local.get $tick)))
    (f32.const 2) (f32.const 0)
    (f32.const 0.25) (f32.const 0.25) (f32.const 0.25) (f32.const 1)
    (f32.const 0) (f32.const 0) (f32.const 0)))"#;
    let plugin = guest("wasm.det", READ_BODIES | SPAWN_BODIES, body).plugin();
    let stats = plugin.stats();
    let mut sim = sim();
    let (mut host, _) = started(vec![plugin], &sim);
    let mut commands = Vec::new();
    for _ in 0..30 {
        let report = host.step(&mut sim).unwrap();
        commands.extend(report.outcomes.into_iter().map(|o| o.command));
    }
    let positions = sim
        .box_ids()
        .map(|id| sim.box_state(id).unwrap().pose.translation)
        .collect();
    let fuel = stats.lock().unwrap().max_fuel_used;
    (commands, positions, fuel)
}

#[test]
fn same_module_and_world_give_the_same_run() {
    let first = deterministic_run();
    assert_eq!(first.0.len(), 5);
    assert_eq!(first.1.len(), 6);
    assert_eq!(first, deterministic_run());
}

const WIND_CAPABILITIES: [Capability; 2] = [Capability::ReadBodies, Capability::CommandBodies];

fn wind_limits() -> SandboxLimits {
    SandboxLimits {
        max_memory_bytes: 64 * 1024,
        fuel_per_call: 10_000,
        ..SandboxLimits::default()
    }
}

fn wind_plugin(limits: SandboxLimits) -> WasmPlugin {
    WasmPlugin::load(WIND_BINARY, limits, Capabilities::of(&WIND_CAPABILITIES)).unwrap()
}

fn wind_scenario(centers: impl IntoIterator<Item = [f32; 3]>) -> Scenario {
    Scenario {
        gravity: [0.0; 3],
        boxes: centers
            .into_iter()
            .map(|center| BoxSpec {
                center,
                ..BoxSpec::default()
            })
            .collect(),
        ..Scenario::default()
    }
}

fn velocity(sim: &Simulation, index: usize) -> [f32; 3] {
    sim.box_state(BoxId::from_index(index))
        .unwrap()
        .linear_velocity
}

#[test]
fn wind_requires_both_capabilities_and_no_others() {
    let limits = wind_limits();
    for (allowed, missing) in [
        (Capability::ReadBodies, Capability::CommandBodies),
        (Capability::CommandBodies, Capability::ReadBodies),
    ] {
        assert_eq!(
            WasmPlugin::load(WIND_BINARY, limits, Capabilities::of(&[allowed])).err(),
            Some(LoadError::CapabilityNotAllowed(missing))
        );
    }

    assert_eq!(
        wind_plugin(limits).manifest().capabilities,
        Capabilities::of(&WIND_CAPABILITIES)
    );
}

#[test]
fn wind_bounds_fuel_and_impulses_for_a_full_gust_cycle() {
    let limits = wind_limits();
    for count in [0, 1, 64, 80] {
        let mut sim = Simulation::new(wind_scenario(
            (0..count).map(|i| [0.0, 0.7, 2.0 * i as f32]),
        ))
        .unwrap();
        let wind = wind_plugin(limits);
        let stats = wind.stats();
        let (mut host, _) = started(vec![wind], &sim);
        let mut peak_impulse = 0.0_f32;
        for tick in 0..=120 {
            // Fixed positions exercise the clamped impulse path during the gust peak.
            let report = host.pre_step(&mut sim).unwrap();
            assert!(report.faults.is_empty(), "{:?}", report.faults);
            assert_eq!(report.outcomes.len(), count.min(64));
            for (index, outcome) in report.outcomes.into_iter().enumerate() {
                assert_eq!(outcome.result, Ok(None));
                let PluginCommand::ApplyBoxImpulse {
                    id,
                    impulse: [x, y, z],
                } = outcome.command
                else {
                    panic!("unexpected command: {:?}", outcome.command);
                };
                assert_eq!(id.index(), index);
                assert_eq!(z, 0.0);
                let magnitude = x.hypot(y);
                assert!(magnitude <= 0.100_001, "tick {tick}: {magnitude}");
                peak_impulse = peak_impulse.max(magnitude);
            }
        }
        let stats = *stats.lock().unwrap();
        assert_eq!(stats.memory_bytes, limits.max_memory_bytes);
        assert_eq!(stats.last_trap, None);
        assert!(stats.max_fuel_used <= limits.fuel_per_call, "{stats:?}");
        if count != 0 {
            assert!(peak_impulse >= 0.099_99, "{peak_impulse}");
        }
        eprintln!(
            "wind: {count} boxes, peak {} fuel/hook, peak impulse {peak_impulse:.6} N*s",
            stats.max_fuel_used
        );
    }
}

#[test]
fn fuel_starved_wind_discards_impulses_without_stopping_other_plugins() {
    let first = [2.0, 3.0, 0.0];
    let mut one_box = Simulation::new(wind_scenario([first])).unwrap();
    let wind = wind_plugin(wind_limits());
    let stats = wind.stats();
    let (mut host, _) = started(vec![wind], &one_box);
    assert_eq!(host.step(&mut one_box).unwrap().outcomes.len(), 1);
    assert!(velocity(&one_box, 0)[1] > 0.0);
    // Enough fuel to queue the first impulse, then too little for the remaining boxes.
    let limits = SandboxLimits {
        fuel_per_call: stats.lock().unwrap().last_fuel_used,
        ..wind_limits()
    };
    let wind = wind_plugin(limits);
    let wind_stats = wind.stats();
    let steady = guest("wasm.wind-control", 0, STEP_OK).plugin();
    let steady_stats = steady.stats();
    let mut sim = Simulation::new(wind_scenario([first, [-2.0, 3.0, 0.0]])).unwrap();
    let (mut host, ids) = started(vec![wind, steady], &sim);

    let report = host.step(&mut sim).unwrap();
    assert!(report.outcomes.is_empty());
    assert_eq!(state(&host, ids[0]), step_failure("wasm_trap: out_of_fuel"));
    assert_eq!(
        wind_stats.lock().unwrap().last_trap,
        Some(TrapKind::OutOfFuel)
    );
    assert_eq!(velocity(&sim, 0), [0.0; 3]);
    assert_eq!(velocity(&sim, 1), [0.0; 3]);
    assert!(host.step(&mut sim).unwrap().faults.is_empty());
    assert_eq!(steady_stats.lock().unwrap().calls, 5);
    eprintln!(
        "wind: {} fuel/hook traps with two boxes",
        limits.fuel_per_call
    );
}

#[test]
fn wind_changes_lateral_acceleration_and_vortex_direction() {
    let scenario = wind_scenario([[8.0, 8.0, 0.0], [2.0, 3.0, 0.0], [-2.0, 3.0, 0.0]]);
    let mut sim = Simulation::new(scenario.clone()).unwrap();
    let mut control = Simulation::new(scenario).unwrap();
    let (mut host, _) = started(vec![wind_plugin(wind_limits())], &sim);
    let dt = sim.timestep_seconds() as f32;
    let mut gust = [0.0_f32; 121];

    let report = host.step(&mut sim).unwrap();
    assert!(report.faults.is_empty());
    assert_eq!(
        report.outcomes.len(),
        2,
        "no impulse outside the vortex at tick 0"
    );
    assert!(report.outcomes.iter().all(|o| o.result == Ok(None)));
    control.advance_steps(1).unwrap();
    let right = velocity(&sim, 1);
    let left = velocity(&sim, 2);
    assert!(
        (right[1] - velocity(&control, 1)[1] - 0.0375).abs() < 0.000_01,
        "{right:?}"
    );
    assert!(
        (left[1] - velocity(&control, 2)[1] + 0.0375).abs() < 0.000_01,
        "{left:?}"
    );
    assert_eq!(right[2], 0.0);
    assert_eq!(left[2], 0.0);
    assert_eq!(velocity(&sim, 0), velocity(&control, 0));

    for acceleration in gust.iter_mut().skip(1) {
        let before = velocity(&sim, 0);
        let control_before = velocity(&control, 0);
        let report = host.step(&mut sim).unwrap();
        assert!(report.faults.is_empty(), "{:?}", report.faults);
        assert!(report.outcomes.iter().all(|o| o.result == Ok(None)));
        control.advance_steps(1).unwrap();
        let after = velocity(&sim, 0);
        let control_after = velocity(&control, 0);
        *acceleration = ((after[0] - before[0]) - (control_after[0] - control_before[0])) / dt;
        assert!(acceleration.is_finite());
        assert_eq!(after[1..], control_after[1..]);
    }
    for (tick, expected) in [(15, 3.4), (30, 4.8), (60, 0.0), (90, -4.8), (120, 0.0)] {
        assert!(
            (gust[tick] - expected).abs() < 0.02,
            "tick {tick}: {} m/s^2",
            gust[tick]
        );
    }
    eprintln!(
        "wind: lateral acceleration at ticks 15/30/60/90/120 = {:.4?} m/s^2; vortex dVy = {:+.5}/{:+.5} m/s",
        [gust[15], gust[30], gust[60], gust[90], gust[120]],
        right[1],
        left[1]
    );
}
