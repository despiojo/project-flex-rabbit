//! Evaluable controller plugin (AG-32): a semi-active anti-topple damper.
//!
//! The current contract exposes no torque, force, velocity or joint-motor
//! command, so the only actuator is the body's angular damping
//! (`SetBoxProperties`). The plugin raises it while a box tips away from
//! upright and restores it otherwise: it can dissipate a push, never apply a
//! restoring torque. Run the deterministic sweep with
//! `cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\plugin-api\Cargo.toml --example balance_damper`.

use flex_physics::{BoxId, BoxProperties, BoxSpec, Scenario, Simulation};
use flex_plugin_api::{
    Capability, Plugin, PluginCommand, PluginError, PluginHost, PluginManifest, StepContext,
    WorldView,
};

/// Half extents of the tall box used in every trial (m).
pub const HALF_EXTENTS: [f32; 3] = [0.2, 0.8, 0.2];
/// Tilt beyond which the box no longer returns upright under gravity:
/// `atan(half_width / half_height)`.
pub fn critical_tilt() -> f32 {
    (HALF_EXTENTS[0] / HALF_EXTENTS[1]).atan()
}

/// Rotation about Z of a quaternion `[x, y, z, w]`, in (-PI, PI]. Valid while
/// X and Y rotations are locked, as in the default `AxisLocks`.
pub fn tilt_z(rotation: [f32; 4]) -> f32 {
    let angle = 2.0 * rotation[2].atan2(rotation[3]);
    if angle > std::f32::consts::PI {
        angle - std::f32::consts::TAU
    } else if angle <= -std::f32::consts::PI {
        angle + std::f32::consts::TAU
    } else {
        angle
    }
}

pub struct BalanceDamper {
    pub body: BoxId,
    /// Tilt (rad) under which the damper never engages.
    pub deadband: f32,
    /// Angular damping applied while tipping away from upright.
    pub active_damping: f32,
    base: Option<BoxProperties>,
}

impl BalanceDamper {
    pub fn new(body: BoxId, deadband: f32, active_damping: f32) -> Self {
        Self {
            body,
            deadband,
            active_damping,
            base: None,
        }
    }
}

impl Plugin for BalanceDamper {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new(
            "examples.balance-damper",
            &[Capability::ReadBodies, Capability::CommandBodies],
        )
    }

    fn init(&mut self, world: &WorldView<'_>) -> Result<(), PluginError> {
        self.base = Some(world.box_properties(self.body)?);
        Ok(())
    }

    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        let base = self
            .base
            .ok_or_else(|| PluginError::Failed("not initialised".to_owned()))?;
        let state = ctx.world().box_state(self.body)?;
        let tilt = tilt_z(state.pose.rotation);
        let tipping = tilt.abs() > self.deadband && tilt * state.angular_velocity[2] > 0.0;
        let angular_damping = if tipping {
            self.active_damping
        } else {
            base.angular_damping
        };
        // The engaged state is read back from the world rather than cached, so a
        // world reset (live `sim_reset`) cannot leave it stale.
        if ctx.world().box_properties(self.body)?.angular_damping == angular_damping {
            return Ok(());
        }
        ctx.submit(PluginCommand::SetBoxProperties {
            id: self.body,
            properties: BoxProperties {
                angular_damping,
                ..base
            },
        })
    }
}

/// One deterministic trial: the box starts upright on the floor, already
/// rotating about its left bottom edge at `kick` rad/s (CCW, tipping left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrialConfig {
    pub kick: f32,
    pub steps: u32,
    /// `None` runs the same host without the plugin (baseline).
    pub active_damping: Option<f32>,
    pub deadband: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrialMetrics {
    /// Largest |tilt| reached (rad).
    pub max_tilt: f32,
    /// |tilt| after the last step (rad).
    pub final_tilt: f32,
    /// |angular velocity Z| after the last step (rad/s).
    pub final_angular_speed: f32,
    /// Final |tilt| beyond [`critical_tilt`].
    pub toppled: bool,
    /// Lowest AABB bottom (m); negative is floor penetration.
    pub min_bottom_y: f32,
    pub commands_applied: usize,
    pub commands_rejected: usize,
    pub faulted: bool,
    /// Final pose, kept bitwise to compare repeated runs.
    pub final_translation: [f32; 3],
    pub final_rotation: [f32; 4],
}

pub fn scenario(kick: f32) -> Scenario {
    let [w, h, _] = HALF_EXTENTS;
    Scenario {
        boxes: vec![BoxSpec {
            center: [0.0, h, 0.0],
            half_extents: HALF_EXTENTS,
            // Rigid rotation about the left bottom edge (pivot at [-w, 0]).
            linear_velocity: [-h * kick, w * kick, 0.0],
            angular_velocity_z: kick,
            ..BoxSpec::default()
        }],
        ..Scenario::default()
    }
}

pub fn run_trial(config: TrialConfig) -> TrialMetrics {
    let mut sim = Simulation::new(scenario(config.kick)).expect("valid scenario");
    let body = BoxId::from_index(0);
    let mut host = PluginHost::new();
    if let Some(damping) = config.active_damping {
        host.register(Box::new(BalanceDamper::new(
            body,
            config.deadband,
            damping,
        )))
        .expect("valid plugin");
    }
    assert!(host.start(&sim).expect("registering phase").is_empty());
    let mut max_tilt = 0.0_f32;
    let mut min_bottom_y = f32::INFINITY;
    let mut commands_applied = 0;
    let mut commands_rejected = 0;
    let mut faulted = false;
    for _ in 0..config.steps {
        match host.step(&mut sim) {
            Ok(report) => {
                faulted |= !report.faults.is_empty();
                for outcome in report.outcomes {
                    if outcome.result.is_ok() {
                        commands_applied += 1;
                    } else {
                        commands_rejected += 1;
                    }
                }
            }
            Err(_) => {
                faulted = true;
                break;
            }
        }
        let state = sim.box_state(body).expect("known box");
        max_tilt = max_tilt.max(tilt_z(state.pose.rotation).abs());
        min_bottom_y = min_bottom_y.min(state.bottom_y);
    }
    host.shutdown().expect("running phase");
    let state = sim.box_state(body).expect("known box");
    let final_tilt = tilt_z(state.pose.rotation).abs();
    TrialMetrics {
        max_tilt,
        final_tilt,
        final_angular_speed: state.angular_velocity[2].abs(),
        toppled: final_tilt > critical_tilt(),
        min_bottom_y,
        commands_applied,
        commands_rejected,
        faulted: faulted || sim.diagnostics().fault.is_some(),
        final_translation: state.pose.translation,
        final_rotation: state.pose.rotation,
    }
}

/// Smallest kick in `kicks` (ascending) that topples the box, if any.
pub fn topple_threshold(kicks: &[f32], active_damping: Option<f32>, deadband: f32) -> Option<f32> {
    kicks.iter().copied().find(|&kick| {
        run_trial(TrialConfig {
            kick,
            steps: STEPS,
            active_damping,
            deadband,
        })
        .toppled
    })
}

pub const STEPS: u32 = 300;
pub const DEADBAND: f32 = 0.02;

pub fn kick_grid() -> Vec<f32> {
    (1..=40).map(|i| i as f32 * 0.1).collect()
}

fn main() {
    println!(
        "box half_extents={HALF_EXTENTS:?} critical_tilt={:.4} rad steps={STEPS} deadband={DEADBAND}",
        critical_tilt()
    );
    let kicks = kick_grid();
    for damping in [None, Some(5.0), Some(20.0), Some(80.0)] {
        let label = damping.map_or("baseline".to_owned(), |d| format!("damping={d}"));
        let threshold = topple_threshold(&kicks, damping, DEADBAND);
        println!("{label}: topple threshold kick={threshold:?} rad/s (grid 0.1..=4.0)");
        for kick in [0.5_f32, 1.0, 2.0, 3.0] {
            let m = run_trial(TrialConfig {
                kick,
                steps: STEPS,
                active_damping: damping,
                deadband: DEADBAND,
            });
            println!(
                "  kick={kick:.1} max_tilt={:.4} final_tilt={:.4} final_w={:.4} toppled={} min_bottom_y={:.4} commands={}/{} faulted={}",
                m.max_tilt,
                m.final_tilt,
                m.final_angular_speed,
                m.toppled,
                m.min_bottom_y,
                m.commands_applied,
                m.commands_rejected,
                m.faulted
            );
        }
    }
}
