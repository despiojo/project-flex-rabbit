//! Opt-in procedural walking: capture-point foot placement on revolute joint motors.
//!
//! No keyframes. Each step, the swing foot target is derived from the
//! whole-body centre of mass (COM) capture point, `x_com + v_com / ω` with
//! `ω = sqrt(g / h_com)`. Planar two-link inverse kinematics converts the swing
//! and stance targets into hip, knee and ankle motor angles. Forward travel
//! comes only from ground contact driven by those motors: the only external
//! assistance is a bounded torso orientation torque and a depth (Z) force.
use crate::balance::FOOT_HALF;
use crate::spatial::{SpatialExperiment, part_half_extents};
use crate::tuning::json_array;
use crate::{BodyState, SEED};
use rapier3d::prelude::*;

/// Fixed steps of 1/60 s measured after settling.
pub const GAIT_STEPS: usize = 600;
pub const TORSO_TORQUE_CAP: f32 = 32.0;
pub const DEPTH_FORCE_CAP: f32 = 32.0;
const DT: f32 = 1.0 / 60.0;
const GRAVITY: f32 = 9.81;
const THIGH: f32 = 0.46;
const SHIN: f32 = 0.46;
const ANKLE_HEIGHT: f32 = 2.0 * FOOT_HALF.y;
const HIPS: [Vec3; 2] = [Vec3::new(-0.10, -0.30, 0.0), Vec3::new(0.10, -0.30, 0.0)];
const SHIN_BODIES: [usize; 2] = [2, 4];
const HIP_LIMIT: f32 = 0.8;
const KNEE_LIMIT: f32 = 1.0;
const ANKLE_LIMIT: f32 = 0.65;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaitParams {
    /// Standing-balance steps before walking starts.
    pub settle_steps: usize,
    pub target_speed: f32,
    /// Nominal swing duration in seconds.
    pub step_time: f32,
    pub hip_height: f32,
    pub clearance: f32,
    /// Distance behind the capture point at which the swing foot lands.
    pub capture_bias: f32,
    /// Foot placement correction per m/s of speed error.
    pub speed_gain: f32,
    /// Seconds of speed error by which the stance hip target leads the hip.
    pub stance_lead: f32,
    pub hip_torque: f32,
    pub knee_torque: f32,
    pub ankle_torque: f32,
}

impl GaitParams {
    pub const DEFAULT: Self = Self {
        settle_steps: 240,
        target_speed: 0.3,
        step_time: 0.45,
        hip_height: 1.0,
        clearance: 0.07,
        capture_bias: 0.0,
        speed_gain: 0.15,
        stance_lead: 0.5,
        hip_torque: 20.0,
        knee_torque: 20.0,
        ankle_torque: 12.0,
    };
}

/// Mass-weighted COM position and velocity of the listed bodies.
pub(crate) fn whole_body_com(world: &PhysicsWorld, bodies: &[RigidBodyHandle]) -> (Vec3, Vec3) {
    let (mut mass, mut moment, mut momentum) = (0.0, Vec3::ZERO, Vec3::ZERO);
    for &handle in bodies {
        let body = &world.bodies[handle];
        mass += body.mass();
        moment += body.center_of_mass() * body.mass();
        momentum += body.linvel() * body.mass();
    }
    (moment / mass, momentum / mass)
}

/// Planar angle from straight down, positive toward +X (counter-clockwise about +Z).
fn down_angle(rotation: Rotation) -> f32 {
    let down = rotation * Vec3::NEG_Y;
    down.x.atan2(-down.y)
}

/// Equal-link IK for an ankle offset `d` from the hip: (thigh angle, knee, shin angle).
fn leg_ik(d: Vec3) -> (f32, f32, f32) {
    let reach = d.x.hypot(d.y).clamp(0.05, THIGH + SHIN - 1.0e-3);
    let aim = d.x.atan2(-d.y);
    let cos_bend = (reach * reach - THIGH * THIGH - SHIN * SHIN) / (2.0 * THIGH * SHIN);
    let bend = cos_bend.clamp(-1.0, 1.0).acos();
    (aim + 0.5 * bend, -bend, aim - 0.5 * bend)
}

pub(crate) struct GaitController {
    pub(crate) params: GaitParams,
    ankles: [ImpulseJointHandle; 2],
    started: bool,
    stance: usize,
    swing_steps: usize,
    liftoff_x: f32,
    pub(crate) footholds: Vec<f32>,
    pub(crate) peak_torso_torque: f32,
    pub(crate) peak_depth_force: f32,
}

impl GaitController {
    pub(crate) fn new(params: GaitParams, ankles: [ImpulseJointHandle; 2]) -> Self {
        Self {
            params,
            ankles,
            started: false,
            stance: 1,
            swing_steps: 0,
            liftoff_x: 0.0,
            footholds: Vec::new(),
            peak_torso_torque: 0.0,
            peak_depth_force: 0.0,
        }
    }

    fn ankle(world: &PhysicsWorld, bodies: &[RigidBodyHandle], leg: usize) -> Vec3 {
        world.bodies[bodies[SHIN_BODIES[leg]]]
            .position()
            .transform_point(Vec3::new(0.0, -0.23, 0.0))
    }

    /// Sets leg motors and the depth force; returns the torso torque to apply.
    pub(crate) fn apply(
        &mut self,
        world: &mut PhysicsWorld,
        bodies: &[RigidBodyHandle],
        legs: &[ImpulseJointHandle],
        loads: [bool; 2],
    ) -> Vec3 {
        let p = self.params;
        let ankles = [0, 1].map(|leg| Self::ankle(world, bodies, leg));
        if !self.started {
            // Swing the rear leg first.
            self.started = true;
            self.stance = usize::from(ankles[1].x >= ankles[0].x);
            self.liftoff_x = ankles[1 - self.stance].x;
        }
        let swing = 1 - self.stance;
        self.swing_steps += 1;
        let elapsed = self.swing_steps as f32 * DT;
        if (elapsed >= 0.6 * p.step_time && loads[swing]) || elapsed >= 2.0 * p.step_time {
            self.footholds.push(ankles[swing].x);
            self.stance = swing;
            self.swing_steps = 1;
            self.liftoff_x = ankles[self.stance ^ 1].x;
        }
        let swing = 1 - self.stance;
        let phase = (self.swing_steps as f32 * DT / p.step_time).min(1.0);

        let (com, com_velocity) = whole_body_com(world, bodies);
        let omega = (GRAVITY / com.y.max(0.3)).sqrt();
        let capture = com.x + com_velocity.x / omega;
        let torso = &world.bodies[bodies[0]];
        let pitch = down_angle(*torso.rotation());
        let hips = HIPS.map(|hip| torso.position().transform_point(hip));

        let foothold = (capture - p.capture_bias
            + p.speed_gain * (com_velocity.x - p.target_speed))
            .clamp(hips[swing].x - 0.15, hips[swing].x + 0.40);
        let smooth = phase * phase * (3.0 - 2.0 * phase);
        let lift = if phase < 1.0 {
            p.clearance * (std::f32::consts::PI * phase).sin()
        } else {
            -0.02
        };
        let swing_target = Vec3::new(
            self.liftoff_x + (foothold - self.liftoff_x) * smooth,
            ANKLE_HEIGHT + lift,
            0.0,
        );
        let (thigh, knee, shin) = leg_ik(swing_target - hips[swing]);
        let swing_angles = [thigh - pitch, knee, -shin];

        let stance_hip = Vec3::new(
            hips[self.stance].x
                + (p.stance_lead * (p.target_speed - com_velocity.x)).clamp(-0.08, 0.08),
            p.hip_height,
            0.0,
        );
        let (thigh, knee, shin) = leg_ik(ankles[self.stance] - stance_hip);
        let stance_angles = [thigh, knee, -shin];

        for (leg, angles, stiffness, damping) in [
            (swing, swing_angles, 40.0, 4.0),
            (self.stance, stance_angles, 90.0, 7.0),
        ] {
            for (handle, target, limit, cap) in [
                (legs[2 * leg], angles[0], HIP_LIMIT, p.hip_torque),
                (legs[2 * leg + 1], angles[1], KNEE_LIMIT, p.knee_torque),
                (self.ankles[leg], angles[2], ANKLE_LIMIT, p.ankle_torque),
            ] {
                world
                    .impulse_joints
                    .get_mut(handle, true)
                    .unwrap()
                    .data
                    .set_motor_model(JointAxis::AngX, MotorModel::ForceBased)
                    .set_motor_max_force(JointAxis::AngX, cap)
                    .set_motor_position(
                        JointAxis::AngX,
                        target.clamp(-limit, limit),
                        stiffness,
                        damping,
                    );
            }
        }

        let body = &mut world.bodies[bodies[0]];
        let error = body.rotation().inverse();
        let shortest = if error.w < 0.0 { -error } else { error };
        let torque = (shortest.to_scaled_axis() * 58.0 - body.angvel() * 2.5)
            .clamp_length_max(TORSO_TORQUE_CAP);
        let depth = (-90.0 * body.translation().z - 24.0 * body.linvel().z)
            .clamp(-DEPTH_FORCE_CAP, DEPTH_FORCE_CAP);
        body.reset_forces(true);
        body.add_force(Vec3::new(0.0, 0.0, depth), true);
        self.peak_torso_torque = self.peak_torso_torque.max(torque.length());
        self.peak_depth_force = self.peak_depth_force.max(depth.abs());
        torque
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GaitTrial {
    pub start_com_x_m: f32,
    pub com_travel_m: f32,
    pub average_speed_mps: f32,
    pub min_upright: f32,
    pub min_pelvis_height_m: f32,
    pub touchdowns: usize,
    pub mean_step_length_m: f32,
    pub max_abs_z_m: f32,
    pub max_penetration_m: f32,
    pub max_speed_mps: f32,
    pub max_joint_gap_m: f32,
    pub peak_torso_torque_nm: f32,
    pub peak_depth_force_n: f32,
    pub final_state: Vec<BodyState>,
}

/// Settles, then walks `steps`; observes every frame from spawn, including frame zero.
/// An optional `(gait step, impulse)` pushes the torso during walking.
pub fn run_gait_trial(
    seed: u64,
    params: GaitParams,
    steps: usize,
    push: Option<(usize, Vec3)>,
    mut observe: impl FnMut(usize, &[BodyState]),
) -> Result<GaitTrial, &'static str> {
    let mut run = SpatialExperiment::with_gait(seed, params);
    observe(0, &run.state());
    for step in 1..=params.settle_steps {
        run.step()?;
        observe(step, &run.state());
    }
    let start_com_x_m = run.center_of_mass().0.x;
    let (mut min_upright, mut min_pelvis, mut max_z) = (1.0f32, f32::INFINITY, 0.0f32);
    for gait_step in 1..=steps {
        if let Some((at, impulse)) = push
            && at == gait_step
        {
            run.apply_torso_impulse(impulse)?;
        }
        run.step()?;
        let state = run.state();
        let torso = &state[0];
        min_upright = min_upright.min((Rotation::from_array(torso.rotation) * Vec3::Y).y);
        min_pelvis = min_pelvis.min(torso.position.y);
        max_z = state
            .iter()
            .fold(max_z, |max, body| max.max(body.position.z.abs()));
        observe(params.settle_steps + gait_step, &state);
    }
    let com_travel_m = run.center_of_mass().0.x - start_com_x_m;
    let report = run.run(0)?;
    let gait = run.gait_controller();
    let steps_on_ground = gait.footholds.windows(2).map(|w| (w[1] - w[0]).abs());
    let mean_step_length_m =
        steps_on_ground.clone().sum::<f32>() / steps_on_ground.count().max(1) as f32;
    debug_assert_eq!(run.steps_taken(), params.settle_steps + steps);
    Ok(GaitTrial {
        start_com_x_m,
        com_travel_m,
        average_speed_mps: com_travel_m / (steps as f32 * DT),
        min_upright,
        min_pelvis_height_m: min_pelvis,
        touchdowns: gait.footholds.len(),
        mean_step_length_m,
        max_abs_z_m: max_z,
        max_penetration_m: report.max_penetration,
        max_speed_mps: report.max_speed,
        max_joint_gap_m: report.max_joint_gap,
        peak_torso_torque_nm: gait.peak_torso_torque,
        peak_depth_force_n: gait.peak_depth_force,
        final_state: report.final_state,
    })
}

/// `flex-trace` v1 of the default walk: settle frames, then 600 gait frames.
pub fn gait_trace() -> Result<String, &'static str> {
    let halves: Vec<_> = part_half_extents().chain([FOOT_HALF; 2]).collect();
    let mut out = String::from(
        "{\"format\":\"flex-trace\",\"version\":1,\"name\":\"ragdoll-procedural-gait\",\"frames\":[",
    );
    let trial = run_gait_trial(
        SEED,
        GaitParams::DEFAULT,
        GAIT_STEPS,
        None,
        |step, state| {
            if step > 0 {
                out.push(',');
            }
            out.push_str("\n{\"boxes\":[");
            for (index, (body, half)) in state.iter().zip(&halves).enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str("{\"center\":");
                json_array(&mut out, &body.position.to_array());
                out.push_str(",\"rotation\":");
                json_array(&mut out, &body.rotation);
                out.push_str(",\"half_extents\":");
                json_array(&mut out, &half.to_array());
                out.push_str(",\"color\":[0.95,0.6,0.25,1]}");
            }
            out.push_str(
                "],\"lines\":[{\"color\":[0.6,0.6,0.65,1],\"segments\":[[-1,0,-0.2,4,0,-0.2]]}]}",
            );
        },
    )?;
    check_walk(&trial)?;
    out.push_str("\n]}\n");
    Ok(out)
}

pub(crate) fn check_walk(trial: &GaitTrial) -> Result<(), &'static str> {
    if trial.com_travel_m < 1.5 {
        return Err("COM travelled less than 1.5 m");
    }
    if trial.min_upright < 0.9 {
        return Err("pelvis tilted beyond up.y = 0.9");
    }
    Ok(())
}

/// Prints one-factor sweeps around the default gait as CSV.
pub fn run_gait_sweep() -> Result<(), String> {
    let base = GaitParams::DEFAULT;
    let mut cases = Vec::new();
    for v in [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.8] {
        let params = GaitParams {
            target_speed: v,
            ..base
        };
        cases.push(("target_mps", v, SEED, params, None));
    }
    for t in [0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6] {
        let params = GaitParams {
            step_time: t,
            ..base
        };
        cases.push(("step_time_s", t, SEED, params, None));
    }
    for h in [0.94, 0.96, 0.98, 1.0, 1.01, 1.02] {
        let params = GaitParams {
            hip_height: h,
            ..base
        };
        cases.push(("hip_height_m", h, SEED, params, None));
    }
    for c in [12.0, 14.0, 16.0, 18.0, 20.0] {
        let params = GaitParams {
            hip_torque: c,
            knee_torque: c,
            ..base
        };
        cases.push(("hip_knee_cap_nm", c, SEED, params, None));
    }
    for push in [-8.0, -6.0, -4.0, -2.0, 2.0, 4.0, 6.0, 8.0] {
        cases.push((
            "push_x_ns",
            push,
            SEED,
            base,
            Some((300, Vec3::new(push, 0.0, 0.0))),
        ));
    }
    for seed in 1..=8u64 {
        cases.push(("seed", seed as f32, seed, base, None));
    }
    println!("sweep,value,travel_m,avg_mps,min_up,min_pelvis_m,touchdowns,step_m,result");
    for (sweep, value, seed, params, push) in cases {
        match run_gait_trial(seed, params, GAIT_STEPS, push, |_, _| {}) {
            Ok(t) => println!(
                "{sweep},{value},{:.3},{:.3},{:.3},{:.3},{},{:.3},{}",
                t.com_travel_m,
                t.average_speed_mps,
                t.min_upright,
                t.min_pelvis_height_m,
                t.touchdowns,
                t.mean_step_length_m,
                check_walk(&t).err().unwrap_or("ok")
            ),
            Err(e) => println!("{sweep},{value},,,,,,,{e}"),
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_forward_upright_over_600_steps() {
        let trial = run_gait_trial(SEED, GaitParams::DEFAULT, GAIT_STEPS, None, |_, _| {}).unwrap();
        eprintln!("{trial:#?}");
        check_walk(&trial).unwrap();
        assert!(trial.touchdowns >= 4, "{}", trial.touchdowns);
        assert!(trial.min_pelvis_height_m > 1.0);
        assert!(trial.max_abs_z_m < 0.05);
        assert!(trial.max_penetration_m < 0.02);
        assert!(trial.peak_torso_torque_nm <= TORSO_TORQUE_CAP + 1.0e-4);
        assert!(trial.peak_depth_force_n <= DEPTH_FORCE_CAP + 1.0e-4);
    }

    #[test]
    fn reset_reproduces_walk_step_by_step() {
        let mut run = SpatialExperiment::with_gait(SEED, GaitParams::DEFAULT);
        let mut fresh = SpatialExperiment::with_gait(SEED, GaitParams::DEFAULT);
        let total = GaitParams::DEFAULT.settle_steps + 120;
        let mut first = Vec::new();
        for _ in 0..total {
            run.step().unwrap();
            first.push(run.state());
        }
        run.reset();
        assert_eq!(run.state(), fresh.state());
        for expected in &first {
            run.step().unwrap();
            fresh.step().unwrap();
            assert_eq!(&run.state(), expected);
            assert_eq!(run.state(), fresh.state());
        }
        assert_eq!(
            run.gait_controller().footholds,
            fresh.gait_controller().footholds
        );
    }

    #[test]
    fn ik_round_trips_and_down_angle_is_ccw() {
        let (thigh, knee, shin) = leg_ik(Vec3::new(0.2, -0.85, 0.0));
        let ankle = Vec3::new(thigh.sin(), -thigh.cos(), 0.0) * THIGH
            + Vec3::new(shin.sin(), -shin.cos(), 0.0) * SHIN;
        assert!((ankle - Vec3::new(0.2, -0.85, 0.0)).length() < 1.0e-4);
        assert!(knee < 0.0 && (shin - thigh - knee).abs() < 1.0e-5);
        let forward = down_angle(Rotation::from_rotation_z(0.3));
        assert!((forward - 0.3).abs() < 1.0e-5);
    }

    #[test]
    fn gait_trace_has_every_frame_and_all_eight_parts() {
        let trace = gait_trace().unwrap();
        assert!(trace.starts_with("{\"format\":\"flex-trace\",\"version\":1,"));
        let frames = trace
            .lines()
            .filter(|line| line.starts_with("{\"boxes\":["));
        assert_eq!(
            frames.clone().count(),
            GaitParams::DEFAULT.settle_steps + GAIT_STEPS + 1
        );
        for frame in frames {
            assert_eq!(frame.matches("\"center\":").count(), 8);
            assert!(!frame.contains("NaN") && !frame.contains("inf"));
        }
    }
}
