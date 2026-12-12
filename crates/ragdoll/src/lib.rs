//! An isolated, deliberately small 3D active-ragdoll experiment.
use rapier3d::prelude::*;

pub mod balance;
pub mod gait;
pub mod spatial;
pub mod tuning;

pub const SEED: u64 = 0x5eed;
pub const STEPS: usize = 1_200;
const DT: f32 = 1.0 / 60.0;
const STIFFNESS: f32 = 20.0;
const DAMPING: f32 = 4.0;
const MAX_TORQUE: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyState {
    pub position: Vec3,
    pub rotation: [f32; 4],
    pub velocity: Vec3,
    pub angular_velocity: Vec3,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub final_state: Vec<BodyState>,
    pub max_depth: f32,
    pub max_lateral: f32,
    pub max_lateral_displacement: f32,
    pub max_angles: Vec3,
    pub max_speed: f32,
    pub shoulder_samples: Vec<(usize, f32)>,
}

/// Rebuilding the complete world is the only reset path, not a pose overwrite.
pub struct Experiment {
    world: PhysicsWorld,
    bodies: Vec<RigidBodyHandle>,
    joints: Vec<ImpulseJointHandle>,
    seed: u64,
    step: usize,
    max_depth: f32,
    max_lateral: f32,
    max_lateral_displacement: f32,
    max_angles: Vec3,
    max_speed: f32,
    initial_positions: Vec<Vec3>,
    shoulder_samples: Vec<(usize, f32)>,
    failed: bool,
}

impl Experiment {
    pub fn new(seed: u64) -> Self {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = DT;
        let ground_groups =
            InteractionGroups::new(Group::GROUP_2, Group::GROUP_1, InteractionTestMode::And);
        let body_groups =
            InteractionGroups::new(Group::GROUP_1, Group::GROUP_2, InteractionTestMode::And);
        world.insert(
            RigidBodyBuilder::fixed().translation(Vec3::new(0.0, -0.5, 0.0)),
            ColliderBuilder::cuboid(10.0, 0.5, 10.0)
                .friction(0.7)
                .collision_groups(ground_groups),
        );

        let mut bodies = Vec::new();
        let mut part = |position: Vec3, half: Vec3| {
            let (handle, _) = world.insert(
                RigidBodyBuilder::dynamic()
                    .translation(position)
                    .linear_damping(0.1)
                    .angular_damping(0.2)
                    .can_sleep(false),
                ColliderBuilder::cuboid(half.x, half.y, half.z)
                    .density(100.0)
                    .friction(0.7)
                    .collision_groups(body_groups),
            );
            bodies.push(handle);
            handle
        };
        let torso = part(Vec3::new(0.0, 1.65, 0.0), Vec3::new(0.17, 0.30, 0.10));
        let left_thigh = part(Vec3::new(-0.10, 1.12, 0.0), Vec3::new(0.07, 0.23, 0.07));
        let left_shin = part(Vec3::new(-0.10, 0.66, 0.0), Vec3::new(0.06, 0.23, 0.06));
        let right_thigh = part(Vec3::new(0.10, 1.12, 0.0), Vec3::new(0.07, 0.23, 0.07));
        let right_shin = part(Vec3::new(0.10, 0.66, 0.0), Vec3::new(0.06, 0.23, 0.06));
        let arm = part(Vec3::new(0.40, 1.80, 0.0), Vec3::new(0.23, 0.07, 0.07));

        let mut joints = Vec::new();
        for (parent, child, anchor1, anchor2, limit) in [
            (
                torso,
                left_thigh,
                Vec3::new(-0.10, -0.30, 0.0),
                Vec3::new(0.0, 0.23, 0.0),
                0.8,
            ),
            (
                left_thigh,
                left_shin,
                Vec3::new(0.0, -0.23, 0.0),
                Vec3::new(0.0, 0.23, 0.0),
                1.0,
            ),
            (
                torso,
                right_thigh,
                Vec3::new(0.10, -0.30, 0.0),
                Vec3::new(0.0, 0.23, 0.0),
                0.8,
            ),
            (
                right_thigh,
                right_shin,
                Vec3::new(0.0, -0.23, 0.0),
                Vec3::new(0.0, 0.23, 0.0),
                1.0,
            ),
            (
                torso,
                arm,
                Vec3::new(0.17, 0.15, 0.0),
                Vec3::new(-0.23, 0.0, 0.0),
                1.0,
            ),
        ] {
            let joint = RevoluteJointBuilder::new(Vec3::Z)
                .local_anchor1(anchor1)
                .local_anchor2(anchor2)
                .limits([-limit, limit])
                .motor_position(0.0, STIFFNESS, DAMPING)
                .motor_max_force(MAX_TORQUE)
                .contacts_enabled(false);
            joints.push(world.insert_impulse_joint(parent, child, joint));
        }

        // Integer mixing gives a repeatable, seed-dependent, bounded perturbation.
        let mixed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let signed = |bits: u64| ((bits & 0xffff) as f32 / 65535.0) * 2.0 - 1.0;
        world.bodies[torso].apply_impulse(
            Vec3::new(0.3 * signed(mixed), 0.0, 0.1 * signed(mixed >> 16)),
            true,
        );

        let initial_positions = bodies
            .iter()
            .map(|&handle| world.bodies[handle].translation())
            .collect();
        Self {
            world,
            bodies,
            joints,
            seed,
            step: 0,
            max_depth: 0.0,
            max_lateral: 0.0,
            max_lateral_displacement: 0.0,
            max_angles: Vec3::ZERO,
            max_speed: 0.0,
            initial_positions,
            shoulder_samples: Vec::new(),
            failed: false,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.seed);
    }

    pub fn state(&self) -> Vec<BodyState> {
        self.bodies
            .iter()
            .map(|&handle| {
                let body = &self.world.bodies[handle];
                BodyState {
                    position: body.translation(),
                    rotation: body.rotation().to_array(),
                    velocity: body.linvel(),
                    angular_velocity: body.angvel(),
                }
            })
            .collect()
    }

    /// Stops on non-finite/quarantined or excessively fast bodies; caller can reset.
    pub fn step(&mut self) -> Result<(), &'static str> {
        if self.failed {
            return Err("experiment stopped; reset required");
        }
        // Stance is a neutral joint pose; scripted shoulder targets exercise reach,
        // recoil, and return to neutral, not contact-aware gameplay behaviors.
        let shoulder_target = match self.step {
            180..=359 => 0.65,
            360..=419 => -0.45,
            _ => 0.0,
        };
        for (index, &handle) in self.joints.iter().enumerate() {
            let target = if index == 4 { shoulder_target } else { 0.0 };
            self.world
                .impulse_joints
                .get_mut(handle, true)
                .unwrap()
                .data
                .set_motor_position(JointAxis::AngX, target, STIFFNESS, DAMPING);
        }
        self.world.step();
        self.step += 1;
        if !self.world.quarantine().is_empty() {
            self.failed = true;
            return Err("Rapier quarantined a body or collider");
        }
        for (state, initial) in self.state().iter().zip(&self.initial_positions) {
            if !state.position.is_finite()
                || !state.velocity.is_finite()
                || !state.angular_velocity.is_finite()
                || !state.rotation.iter().all(|v| v.is_finite())
                || state.velocity.length() > 50.0
                || state.angular_velocity.length() > 100.0
            {
                self.failed = true;
                return Err("non-finite or excessive body state");
            }
            self.max_depth = self.max_depth.max(state.position.z.abs());
            self.max_lateral = self.max_lateral.max(state.position.x.abs());
            self.max_lateral_displacement = self
                .max_lateral_displacement
                .max((state.position.x - initial.x).abs());
            self.max_speed = self.max_speed.max(state.velocity.length());
            let rotation_vector = Rotation::from_array(state.rotation).to_scaled_axis();
            self.max_angles = self.max_angles.max(rotation_vector.abs());
        }
        if [180, 360, 420, 600, 1_200].contains(&self.step) {
            let joint = self.world.impulse_joints.get(self.joints[4]).unwrap();
            let angle = joint.data.as_revolute().unwrap().angle(
                self.world.bodies[joint.body1()].rotation(),
                self.world.bodies[joint.body2()].rotation(),
            );
            self.shoulder_samples.push((self.step, angle));
        }
        Ok(())
    }

    pub fn run(&mut self, steps: usize) -> Result<Report, &'static str> {
        for _ in 0..steps {
            self.step()?;
        }
        Ok(Report {
            final_state: self.state(),
            max_depth: self.max_depth,
            max_lateral: self.max_lateral,
            max_lateral_displacement: self.max_lateral_displacement,
            max_angles: self.max_angles,
            max_speed: self.max_speed,
            shoulder_samples: self.shoulder_samples.clone(),
        })
    }
}

pub fn final_position_drift(a: &Report, b: &Report) -> f32 {
    assert_eq!(a.final_state.len(), b.final_state.len());
    a.final_state
        .iter()
        .zip(&b.final_state)
        .map(|(a, b)| (a.position - b.position).length())
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_run_and_reset_reproduce_complete_final_state() {
        let mut experiment = Experiment::new(SEED);
        let mut repeated = Experiment::new(SEED);
        for _ in 0..STEPS {
            experiment.step().unwrap();
            repeated.step().unwrap();
            assert_eq!(experiment.state(), repeated.state());
        }
        let first = experiment.run(0).unwrap();
        let second = repeated.run(0).unwrap();
        assert_eq!(first.final_state, second.final_state);
        assert_eq!(final_position_drift(&first, &second), 0.0);
        assert_eq!(first.max_depth, second.max_depth);
        assert_eq!(first.shoulder_samples, second.shoulder_samples);
        experiment.reset();
        let reset = experiment.run(STEPS).unwrap();
        assert_eq!(first.final_state, reset.final_state);
        assert_eq!(first.max_depth, reset.max_depth);
    }

    #[test]
    fn quarantine_stops_until_rebuilt() {
        let mut experiment = Experiment::new(SEED);
        experiment.world.bodies[experiment.bodies[0]]
            .set_linvel(Vec3::new(f32::NAN, 0.0, 0.0), true);
        assert!(experiment.step().is_err());
        assert!(experiment.step().is_err());
        experiment.reset();
        assert_eq!(experiment.state(), Experiment::new(SEED).state());
        assert!(experiment.step().is_ok());
    }

    #[test]
    fn seed_changes_initial_perturbation() {
        assert_ne!(
            Experiment::new(SEED).state(),
            Experiment::new(SEED + 1).state()
        );
    }

    #[test]
    fn shoulder_motor_responds_to_scripted_targets() {
        let report = Experiment::new(SEED).run(600).unwrap();
        let samples = report.shoulder_samples;
        assert_eq!(samples.len(), 4);
        assert!(samples[1].1 > samples[0].1 + 0.1, "{samples:?}");
        assert!(samples[2].1 < samples[1].1 - 0.1, "{samples:?}");
        assert!(samples[3].1 > samples[2].1 + 0.1, "{samples:?}");
    }
}
