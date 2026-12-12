//! Opt-in assisted standing for the spatial ragdoll.
use crate::spatial::{SpatialExperiment, part_half_extents};
use crate::tuning::json_array;
use crate::{BodyState, SEED, STEPS};
use rapier3d::prelude::*;

pub(crate) const FOOT_HALF: Vec3 = Vec3::new(0.16, 0.045, 0.12);
pub(crate) const FOOT_OFFSET: Vec3 = Vec3::new(0.0, -0.045, 0.0);
const FORCE_CAP: f32 = 32.0;
const TORSO_TORQUE_CAP: f32 = 32.0;
const HIP_TORQUE_CAP: f32 = 16.0;
const KNEE_TORQUE_CAP: f32 = 16.0;
const ANKLE_TORQUE_CAP: f32 = 12.0;
const CROUCH_STEPS: usize = 30;
const IMPULSE_STEP: usize = 360;
const IMPULSE: Vec3 = Vec3::new(3.0, 0.0, 1.5);

pub(crate) struct BalanceController {
    pub(crate) ankles: [ImpulseJointHandle; 2],
    pub(crate) crouch_steps: usize,
    pub(crate) peak_force: f32,
    airborne_steps: usize,
    crouch_remaining: usize,
}

pub(crate) struct Actuation {
    pub(crate) torque: Vec3,
    pub(crate) max_target: f32,
}

impl BalanceController {
    pub(crate) fn new(ankles: [ImpulseJointHandle; 2]) -> Self {
        Self {
            ankles,
            crouch_steps: 0,
            peak_force: 0.0,
            airborne_steps: 0,
            crouch_remaining: 0,
        }
    }

    pub(crate) fn apply(
        &mut self,
        world: &mut PhysicsWorld,
        torso: RigidBodyHandle,
        legs: &[ImpulseJointHandle],
        supported: bool,
    ) -> Actuation {
        // Ignore short contact gaps so solver chatter does not restart the crouch.
        if supported {
            if self.airborne_steps >= 6 && self.crouch_remaining == 0 {
                self.crouch_remaining = CROUCH_STEPS;
            }
            self.airborne_steps = 0;
        } else {
            self.airborne_steps += 1;
        }
        let phase = self.crouch_remaining as f32 / CROUCH_STEPS as f32;
        let crouch = (std::f32::consts::PI * phase).sin().max(0.0);
        if self.crouch_remaining > 0 {
            self.crouch_steps += 1;
            self.crouch_remaining -= 1;
        }

        let body = &mut world.bodies[torso];
        let position = body.translation();
        let velocity = body.linvel();
        let force = if supported {
            Vec3::new(
                -45.0 * position.x - 18.0 * velocity.x,
                0.0,
                -90.0 * position.z - 24.0 * velocity.z,
            )
            .clamp_length_max(FORCE_CAP)
        } else {
            Vec3::ZERO
        };
        let orientation_error = body.rotation().inverse();
        let shortest = if orientation_error.w < 0.0 {
            -orientation_error
        } else {
            orientation_error
        };
        let torque = (shortest.to_scaled_axis() * 58.0 - body.angvel() * 2.5)
            .clamp_length_max(TORSO_TORQUE_CAP);
        self.peak_force = self.peak_force.max(force.length());
        body.reset_forces(true);
        body.add_force(force, true);

        let lean = (*body.rotation() * Vec3::Y).x;
        let correction = (0.65 * lean + 0.16 * velocity.x).clamp(-0.28, 0.28);
        let targets = [
            (-0.30 * crouch - correction, HIP_TORQUE_CAP, 65.0, 5.5),
            (0.60 * crouch, KNEE_TORQUE_CAP, 65.0, 5.5),
            (-0.30 * crouch + correction, ANKLE_TORQUE_CAP, 50.0, 4.5),
        ];
        for (handles, (target, cap, stiffness, damping)) in [
            ([legs[0], legs[2]], targets[0]),
            ([legs[1], legs[3]], targets[1]),
            (self.ankles, targets[2]),
        ] {
            for handle in handles {
                world
                    .impulse_joints
                    .get_mut(handle, true)
                    .unwrap()
                    .data
                    .set_motor_model(JointAxis::AngX, MotorModel::ForceBased)
                    .set_motor_max_force(JointAxis::AngX, cap)
                    .set_motor_position(JointAxis::AngX, target, stiffness, damping);
            }
        }
        Actuation {
            torque,
            max_target: targets.iter().map(|t| t.0.abs()).fold(0.0, f32::max),
        }
    }
}

#[derive(Debug)]
struct StandingTrial {
    max_depth_m: f32,
    min_post_impulse_height_m: f32,
    min_post_impulse_upright: f32,
    max_post_impulse_torso_dx_m: f32,
    min_landing_height_m: f32,
    final_height_m: f32,
    final_upright: f32,
    standing_from_step: Option<usize>,
    first_loaded_step: Option<usize>,
    crouch_steps: usize,
    max_force_n: f32,
    max_torso_torque_nm: f32,
    max_speed_mps: f32,
    max_angular_speed_radps: f32,
    max_penetration_m: f32,
}

fn run_trial(mut observe: impl FnMut(usize, &[BodyState])) -> Result<StandingTrial, &'static str> {
    let mut run = SpatialExperiment::with_standing_balance(SEED);
    let mut trial = StandingTrial {
        max_depth_m: 0.0,
        min_post_impulse_height_m: f32::INFINITY,
        min_post_impulse_upright: 1.0,
        max_post_impulse_torso_dx_m: 0.0,
        min_landing_height_m: f32::INFINITY,
        final_height_m: 0.0,
        final_upright: 0.0,
        standing_from_step: None,
        first_loaded_step: None,
        crouch_steps: 0,
        max_force_n: 0.0,
        max_torso_torque_nm: 0.0,
        max_speed_mps: 0.0,
        max_angular_speed_radps: 0.0,
        max_penetration_m: 0.0,
    };
    let mut pre_impulse_x = 0.0;
    observe(0, &run.state());
    for step in 1..=STEPS {
        if step == IMPULSE_STEP + 1 {
            run.apply_torso_impulse(IMPULSE)?;
        }
        run.step()?;
        let state = run.state();
        let torso = &state[0];
        let upright = (Rotation::from_array(torso.rotation) * Vec3::Y).y;
        let loaded = run.loaded_feet();
        let standing = loaded == 2
            && upright >= 0.97
            && torso.position.y >= 1.14
            && state.iter().all(|body| {
                body.velocity.length() <= 0.15 && body.angular_velocity.length() <= 0.5
            });
        if loaded > 0 {
            trial.first_loaded_step.get_or_insert(step);
        }
        if trial
            .first_loaded_step
            .is_some_and(|first| step <= first + CROUCH_STEPS)
        {
            trial.min_landing_height_m = trial.min_landing_height_m.min(torso.position.y);
        }
        if step == IMPULSE_STEP {
            if !standing {
                return Err("ragdoll was not standing before impulse");
            }
            pre_impulse_x = torso.position.x;
        } else if step > IMPULSE_STEP {
            trial.min_post_impulse_height_m = trial.min_post_impulse_height_m.min(torso.position.y);
            trial.min_post_impulse_upright = trial.min_post_impulse_upright.min(upright);
            trial.max_post_impulse_torso_dx_m = trial
                .max_post_impulse_torso_dx_m
                .max((torso.position.x - pre_impulse_x).abs());
            if standing {
                trial.standing_from_step.get_or_insert(step);
            } else {
                trial.standing_from_step = None;
            }
        }
        trial.final_height_m = torso.position.y;
        trial.final_upright = upright;
        observe(step, &state);
    }
    let controller = run.standing_controller();
    trial.crouch_steps = controller.crouch_steps;
    trial.max_force_n = controller.peak_force;
    let report = run.run(0)?;
    trial.max_depth_m = report.max_depth;
    trial.max_torso_torque_nm = report.max_balance_torque;
    trial.max_speed_mps = report.max_speed;
    trial.max_angular_speed_radps = report.max_angular_speed;
    trial.max_penetration_m = report.max_penetration;
    Ok(trial)
}

/// Replays the same 1,200-step trial as the regression, including frame zero.
pub fn standing_balance_trace() -> Result<String, &'static str> {
    let halves: Vec<_> = part_half_extents().chain([FOOT_HALF; 2]).collect();
    let mut out = String::from(
        "{\"format\":\"flex-trace\",\"version\":1,\"name\":\"ragdoll-standing-balance\",\"frames\":[",
    );
    let trial = run_trial(|step, state| {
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
            out.push_str(",\"color\":[0.25,0.65,0.9,1]}");
        }
        out.push_str(
            "],\"lines\":[{\"color\":[0.6,0.6,0.65,1],\"segments\":[[-1.5,0,-0.2,1.5,0,-0.2]]}]}",
        );
    })?;
    check_recovery(&trial)?;
    out.push_str("\n]}\n");
    Ok(out)
}

fn check_recovery(trial: &StandingTrial) -> Result<(), &'static str> {
    if trial.max_depth_m > 0.025 {
        return Err("maximum absolute Z exceeded 0.025 m");
    }
    if trial.max_post_impulse_torso_dx_m < 0.05
        || trial.standing_from_step == Some(IMPULSE_STEP + 1)
    {
        return Err("impulse did not measurably disrupt standing");
    }
    if trial.standing_from_step.is_none_or(|step| step > 600) {
        return Err("standing did not recover by step 600 and hold through step 1200");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standing_recovers_after_lateral_impulse() {
        // Each step also rejects quarantine, non-finite poses/velocities, and runaway speeds.
        let trial = run_trial(|_, _| {}).unwrap();
        eprintln!("{trial:#?}");
        check_recovery(&trial).unwrap();
        assert!(trial.min_landing_height_m < trial.final_height_m - 0.02);
        assert_eq!(trial.crouch_steps, CROUCH_STEPS);
        assert!(trial.max_force_n <= FORCE_CAP + 1.0e-5);
        assert!(trial.max_torso_torque_nm <= TORSO_TORQUE_CAP + 1.0e-5);
    }

    #[test]
    fn balance_trace_includes_every_step_and_all_eight_parts() {
        let trace = standing_balance_trace().unwrap();
        assert!(trace.starts_with("{\"format\":\"flex-trace\",\"version\":1,"));
        let frames = trace
            .lines()
            .filter(|line| line.starts_with("{\"boxes\":["));
        assert_eq!(frames.clone().count(), STEPS + 1);
        for frame in frames {
            assert_eq!(frame.matches("\"center\":").count(), 8);
            assert!(!frame.contains("NaN") && !frame.contains("inf"));
        }
    }
}
