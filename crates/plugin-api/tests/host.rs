use std::cell::RefCell;
use std::rc::Rc;

use flex_physics::{BoxId, BoxProperties, BoxSpec, PhysicsError, Scenario, Simulation};
use flex_plugin_api::{
    API_VERSION, Capability, Fault, Hook, HostError, MAX_COMMANDS_PER_STEP, Plugin, PluginCommand,
    PluginError, PluginHost, PluginManifest, PluginState, StepContext, WorldView, is_valid_name,
};

type Log = Rc<RefCell<Vec<String>>>;
type StepFn = Box<dyn FnMut(&mut StepContext<'_>) -> Result<(), PluginError>>;

struct Probe {
    manifest: PluginManifest,
    log: Log,
    step: StepFn,
}

impl Probe {
    fn new(name: &str, caps: &[Capability], log: &Log) -> Self {
        Self {
            manifest: PluginManifest::new(name, caps),
            log: log.clone(),
            step: Box::new(|_| Ok(())),
        }
    }

    fn on(
        mut self,
        step: impl FnMut(&mut StepContext<'_>) -> Result<(), PluginError> + 'static,
    ) -> Box<Self> {
        self.step = Box::new(step);
        Box::new(self)
    }
}

impl Plugin for Probe {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }
    fn init(&mut self, _world: &WorldView<'_>) -> Result<(), PluginError> {
        self.log
            .borrow_mut()
            .push(format!("init {}", self.manifest.name));
        Ok(())
    }
    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        self.log
            .borrow_mut()
            .push(format!("step {} {}", self.manifest.name, ctx.tick()));
        (self.step)(ctx)
    }
    fn shutdown(&mut self) {
        self.log
            .borrow_mut()
            .push(format!("shutdown {}", self.manifest.name));
    }
}

fn sim() -> Simulation {
    Simulation::new(Scenario::default()).unwrap()
}

fn log() -> Log {
    Rc::new(RefCell::new(Vec::new()))
}

#[test]
fn box_limit_rejects_excess_additions_without_stopping_other_commands() {
    let l = log();
    let mut host = PluginHost::new();
    let id = host
        .register(
            Probe::new(
                "tests.limit",
                &[Capability::SpawnBodies, Capability::CommandWorld],
                &l,
            )
            .on(|ctx| {
                ctx.submit(PluginCommand::AddBox(BoxSpec::default()))?;
                ctx.submit(PluginCommand::AddBox(BoxSpec::default()))?;
                ctx.submit(PluginCommand::SetGravity([0.0, -3.0, 0.0]))
            }),
        )
        .unwrap();
    let mut sim = sim();
    host.start(&sim).unwrap();
    let (report, limited) = host.pre_step_with_box_limit(&mut sim, 2).unwrap();
    assert_eq!(sim.box_ids().count(), 2);
    assert_eq!(limited, vec![id]);
    assert_eq!(report.outcomes.len(), 2);
    assert_eq!(sim.gravity(), [0.0, -3.0, 0.0]);
    assert_eq!(sim.diagnostics().steps, 0);
}

#[test]
fn names_follow_namespaced_rules() {
    for ok in ["a", "box-rain", "examples.box-rain", "a1.b2-c3"] {
        assert!(is_valid_name(ok), "{ok}");
    }
    let long = "a".repeat(65);
    for bad in [
        "",
        "A",
        "1a",
        "a-",
        "a..b",
        ".a",
        "a.",
        "a_b",
        "ñ",
        long.as_str(),
    ] {
        assert!(!is_valid_name(bad), "{bad}");
    }
}

#[test]
fn registration_rejects_invalid_duplicate_and_foreign_versions() {
    let l = log();
    let mut host = PluginHost::new();
    let err = host
        .register(Probe::new("Bad Name", &[], &l).on(|_| Ok(())))
        .unwrap_err();
    assert_eq!(err.code(), "invalid_name");
    host.register(Probe::new("dup", &[], &l).on(|_| Ok(())))
        .unwrap();
    let err = host
        .register(Probe::new("dup", &[], &l).on(|_| Ok(())))
        .unwrap_err();
    assert_eq!(err, HostError::DuplicateName("dup".into()));
    assert_eq!(err.code(), "duplicate_name");
    let mut foreign = Probe::new("foreign", &[], &l);
    foreign.manifest.api_version = API_VERSION + 1;
    let err = host.register(Box::new(foreign)).unwrap_err();
    assert_eq!(err.code(), "unsupported_api_version");
    assert_eq!(host.plugins().count(), 1);
    assert!(
        l.borrow().is_empty(),
        "rejected plugins receive no lifecycle calls"
    );
}

#[test]
fn capabilities_are_denied_by_default() {
    let l = log();
    let mut host = PluginHost::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    host.register(Probe::new("nothing", &[], &l).on(move |ctx| {
        let mut s = s.borrow_mut();
        s.push(ctx.world().gravity().unwrap_err());
        s.push(ctx.world().box_ids().unwrap_err());
        s.push(ctx.world().contacts().unwrap_err());
        s.push(ctx.world().diagnostics().unwrap_err());
        s.push(ctx.submit(PluginCommand::SetGravity([0.0; 3])).unwrap_err());
        Ok(())
    }))
    .unwrap();
    let mut sim = sim();
    host.start(&sim).unwrap();
    let report = host.pre_step(&mut sim).unwrap();
    assert!(report.outcomes.is_empty() && report.faults.is_empty());
    use Capability::*;
    assert_eq!(
        *seen.borrow(),
        [
            ReadWorld,
            ReadBodies,
            ReadContacts,
            ReadDiagnostics,
            CommandWorld
        ]
        .map(PluginError::CapabilityDenied)
    );
    assert_eq!(sim.gravity(), [0.0, -9.81, 0.0]);
}

#[test]
fn commands_apply_at_boundary_after_all_hooks() {
    let l = log();
    let mut host = PluginHost::new();
    host.register(
        Probe::new("writer", &[Capability::CommandWorld], &l).on(|ctx| {
            if ctx.tick() == 0 {
                ctx.submit(PluginCommand::SetGravity([1.0, -2.0, 0.0]))?;
            }
            Ok(())
        }),
    )
    .unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    host.register(
        Probe::new("reader", &[Capability::ReadWorld], &l).on(move |ctx| {
            s.borrow_mut().push(ctx.world().gravity()?);
            Ok(())
        }),
    )
    .unwrap();
    let mut sim = sim();
    host.start(&sim).unwrap();
    let before = sim.diagnostics().steps;
    let report = host.step(&mut sim).unwrap();
    assert_eq!(report.outcomes.len(), 1);
    assert_eq!(report.outcomes[0].result, Ok(None));
    assert_eq!(sim.diagnostics().steps, before + 1);
    host.pre_step(&mut sim).unwrap();
    assert_eq!(*seen.borrow(), [[0.0, -9.81, 0.0], [1.0, -2.0, 0.0]]);
}

#[test]
fn panics_and_errors_fault_only_that_plugin_and_discard_its_commands() {
    let l = log();
    let mut host = PluginHost::new();
    let panicky = host
        .register(
            Probe::new("panicky", &[Capability::CommandWorld], &l).on(|ctx| {
                ctx.submit(PluginCommand::SetGravity([5.0, 0.0, 0.0]))?;
                panic!("boom");
            }),
        )
        .unwrap();
    let failing = host
        .register(
            Probe::new("failing", &[Capability::CommandWorld], &l).on(|ctx| {
                ctx.submit(PluginCommand::SetGravity([6.0, 0.0, 0.0]))?;
                Err(PluginError::Failed("nope".into()))
            }),
        )
        .unwrap();
    host.register(Probe::new("healthy", &[], &l).on(|_| Ok(())))
        .unwrap();
    let mut sim = sim();
    host.start(&sim).unwrap();
    let report = host.step(&mut sim).unwrap();
    assert!(report.outcomes.is_empty());
    assert_eq!(
        report.faults,
        [
            (
                panicky,
                Fault::Panicked {
                    hook: Hook::Step,
                    message: "boom".into()
                }
            ),
            (
                failing,
                Fault::Failed {
                    hook: Hook::Step,
                    error: PluginError::Failed("nope".into())
                }
            ),
        ]
    );
    assert_eq!(report.faults[0].1.code(), "plugin_panicked");
    assert_eq!(sim.gravity(), [0.0, -9.81, 0.0]);
    host.step(&mut sim).unwrap();
    host.shutdown().unwrap();
    assert_eq!(
        *l.borrow(),
        [
            "init panicky",
            "init failing",
            "init healthy",
            "step panicky 0",
            "step failing 0",
            "step healthy 0",
            "step healthy 1",
            "shutdown healthy",
        ]
    );
    assert!(matches!(
        host.plugin(panicky).unwrap().state,
        PluginState::Faulted(_)
    ));
}

#[test]
fn rejected_commands_are_reported_without_faulting() {
    let l = log();
    let mut host = PluginHost::new();
    let id = host
        .register(
            Probe::new("bodies", &[Capability::CommandBodies], &l).on(|ctx| {
                ctx.submit(PluginCommand::SetBoxProperties {
                    id: BoxId::from_index(99),
                    properties: BoxProperties {
                        friction: 0.1,
                        restitution: 0.0,
                        linear_damping: 0.0,
                        angular_damping: 0.0,
                        ccd: false,
                    },
                })
            }),
        )
        .unwrap();
    let mut sim = sim();
    host.start(&sim).unwrap();
    let report = host.step(&mut sim).unwrap();
    assert_eq!(report.outcomes[0].result, Err(PhysicsError::UnknownBox));
    assert_eq!(host.plugin(id).unwrap().state, PluginState::Active);
}

#[test]
fn command_budget_is_bounded() {
    let l = log();
    let mut host = PluginHost::new();
    host.register(
        Probe::new("flood", &[Capability::CommandWorld], &l).on(|ctx| {
            for _ in 0..MAX_COMMANDS_PER_STEP {
                ctx.submit(PluginCommand::SetGravity([0.0, -1.0, 0.0]))?;
            }
            assert_eq!(
                ctx.submit(PluginCommand::SetGravity([0.0, -1.0, 0.0])),
                Err(PluginError::CommandBudgetExceeded)
            );
            Ok(())
        }),
    )
    .unwrap();
    let mut sim = sim();
    host.start(&sim).unwrap();
    assert_eq!(
        host.pre_step(&mut sim).unwrap().outcomes.len(),
        MAX_COMMANDS_PER_STEP
    );
}

#[test]
fn lifecycle_phases_are_enforced() {
    let l = log();
    let mut host = PluginHost::new();
    let mut sim = sim();
    assert_eq!(host.pre_step(&mut sim).unwrap_err().code(), "invalid_phase");
    host.register(Probe::new("a", &[], &l).on(|_| Ok(())))
        .unwrap();
    host.register(Probe::new("b", &[], &l).on(|_| Ok(())))
        .unwrap();
    host.start(&sim).unwrap();
    assert_eq!(host.start(&sim).unwrap_err(), HostError::InvalidPhase);
    let late = host.register(Probe::new("late", &[], &l).on(|_| Ok(())));
    assert_eq!(late.unwrap_err(), HostError::InvalidPhase);
    drop(host);
    assert_eq!(
        *l.borrow(),
        ["init a", "init b", "shutdown b", "shutdown a"]
    );
}

#[test]
fn apply_box_impulse_requires_command_bodies_and_changes_velocity() {
    let scenario = Scenario {
        gravity: [0.0, 0.0, 0.0],
        boxes: vec![BoxSpec {
            linear_damping: 0.0,
            ..BoxSpec::default()
        }],
        ..Scenario::default()
    };

    // Without CommandBodies capability: submission is denied and velocity stays unchanged.
    let l_denied = log();
    let mut denied_host = PluginHost::new();
    let denied_id = denied_host
        .register(
            Probe::new("wind.denied", &[Capability::ReadBodies], &l_denied).on(|ctx| {
                let err = ctx
                    .submit(PluginCommand::ApplyBoxImpulse {
                        id: BoxId::from_index(0),
                        impulse: [4.0, 0.0, 0.0],
                    })
                    .unwrap_err();
                assert_eq!(err, PluginError::CapabilityDenied(Capability::CommandBodies));
                Ok(())
            }),
        )
        .unwrap();
    let mut sim_denied = Simulation::new(scenario.clone()).unwrap();
    denied_host.start(&sim_denied).unwrap();
    let report = denied_host.step(&mut sim_denied).unwrap();
    assert!(report.outcomes.is_empty());
    assert_eq!(denied_host.plugin(denied_id).unwrap().state, PluginState::Active);
    assert_eq!(
        sim_denied.box_state(BoxId::from_index(0)).unwrap().linear_velocity,
        [0.0, 0.0, 0.0]
    );

    // With CommandBodies capability: impulse is applied on the step and changes velocity by J/m.
    let l_ok = log();
    let mut ok_host = PluginHost::new();
    ok_host
        .register(
            Probe::new("wind.ok", &[Capability::CommandBodies], &l_ok).on(|ctx| {
                ctx.submit(PluginCommand::ApplyBoxImpulse {
                    id: BoxId::from_index(0),
                    impulse: [4.0, 0.0, 0.0],
                })
            }),
        )
        .unwrap();
    let mut sim_ok = Simulation::new(scenario).unwrap();
    ok_host.start(&sim_ok).unwrap();
    let report = ok_host.step(&mut sim_ok).unwrap();
    assert_eq!(report.outcomes.len(), 1);
    assert_eq!(report.outcomes[0].command.code(), "apply_box_impulse");
    assert_eq!(report.outcomes[0].result, Ok(None));
    let vx = sim_ok
        .box_state(BoxId::from_index(0))
        .unwrap()
        .linear_velocity[0];
    assert!((vx - 4.0).abs() < 1e-5, "expected vx=4.0, got {vx}");
}
