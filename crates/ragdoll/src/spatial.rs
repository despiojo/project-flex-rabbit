//! A second scenario with a spherical shoulder and bounded 3D controllers.
use crate::balance::{BalanceController, FOOT_HALF, FOOT_OFFSET};
use crate::gait::{GaitController, GaitParams, whole_body_com};
use crate::{BodyState, SEED, STEPS};
use rapier3d::prelude::*;

const DT: f32 = 1.0 / 60.0;
const MAX_MOTOR_TORQUE: f32 = 8.0;
const MAX_BALANCE_TORQUE: f32 = 5.0;
const TARGET_LIMIT: f32 = 0.7;
const PARTS: [(Vec3, Vec3); 6] = [
    (Vec3::new(0.0, 1.65, 0.0), Vec3::new(0.17, 0.30, 0.10)),
    (Vec3::new(-0.10, 1.12, 0.0), Vec3::new(0.07, 0.23, 0.07)),
    (Vec3::new(-0.10, 0.66, 0.0), Vec3::new(0.06, 0.23, 0.06)),
    (Vec3::new(0.10, 1.12, 0.0), Vec3::new(0.07, 0.23, 0.07)),
    (Vec3::new(0.10, 0.66, 0.0), Vec3::new(0.06, 0.23, 0.06)),
    (Vec3::new(0.40, 1.80, 0.0), Vec3::new(0.23, 0.07, 0.07)),
];

fn shin_anchor(index: usize) -> Vec3 {
    Vec3::new(0.0, -PARTS[index].1.y, 0.0)
}

fn foot_center(shin: usize) -> Vec3 {
    PARTS[shin].0 + shin_anchor(shin) + FOOT_OFFSET
}

/// Half extents of the six cuboid parts, in `state()` order.
pub fn part_half_extents() -> impl Iterator<Item = Vec3> {
    PARTS.into_iter().map(|(_, half)| half)
}

const SHOULDER: Vec3 = Vec3::new(0.17, 0.15, 0.0);
const ARM_INNER: Vec3 = Vec3::new(-0.23, 0.0, 0.0);
const HAND: Vec3 = Vec3::new(0.23, 0.0, 0.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShoulderGains {
    pub stiffness: f32,
    pub damping: f32,
}

impl ShoulderGains {
    pub(crate) const BASELINE: Self = Self {
        stiffness: 20.0,
        damping: 4.0,
    };
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub step: usize,
    pub torso_height: f32,
    pub upright: f32,
    pub arm_speed: f32,
    pub shoulder_rotation: Vec3,
    pub hand_error: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpatialReport {
    pub final_state: Vec<BodyState>,
    pub max_depth: f32,
    pub max_lateral_displacement: f32,
    pub max_rotation_vector: Vec3,
    pub max_speed: f32,
    pub max_angular_speed: f32,
    pub max_penetration: f32,
    pub max_joint_gap: f32,
    pub max_balance_torque: f32,
    pub max_target_angle: f32,
    pub first_foot_contact: Option<(usize, f32)>,
    pub landing_control_steps: usize,
    pub reach_target: Option<Vec3>,
    pub reach_start_error: Option<f32>,
    pub reach_end_error: Option<f32>,
    pub samples: Vec<Sample>,
}

/// The passive control retains neutral joint motors and receives the same recoil impulse.
pub struct SpatialExperiment {
    world: PhysicsWorld,
    bodies: Vec<RigidBodyHandle>,
    feet: [ColliderHandle; 2],
    ground: ColliderHandle,
    leg_joints: Vec<ImpulseJointHandle>,
    shoulder: ImpulseJointHandle,
    seed: u64,
    enabled: bool,
    recoil_impulse: bool,
    reach_enabled: bool,
    balance_enabled: bool,
    landing_enabled: bool,
    shoulder_gains: ShoulderGains,
    standing: Option<BalanceController>,
    gait: Option<GaitController>,
    step: usize,
    first_foot_contact: Option<(usize, f32)>,
    landing_control_steps: usize,
    reach_target: Option<Vec3>,
    reach_start_error: Option<f32>,
    reach_end_error: Option<f32>,
    max_depth: f32,
    max_lateral_displacement: f32,
    max_rotation_vector: Vec3,
    max_speed: f32,
    max_angular_speed: f32,
    max_penetration: f32,
    max_joint_gap: f32,
    max_balance_torque: f32,
    max_target_angle: f32,
    samples: Vec<Sample>,
    failed: bool,
}

impl SpatialExperiment {
    pub fn new(seed: u64, enabled: bool) -> Self {
        Self::with_recoil(seed, enabled, true)
    }

    pub fn with_recoil(seed: u64, enabled: bool, recoil_impulse: bool) -> Self {
        Self::with_options(seed, enabled, recoil_impulse, true, true, true)
    }

    pub fn with_reach(seed: u64, enabled: bool, reach_enabled: bool) -> Self {
        Self::with_options(seed, enabled, true, reach_enabled, true, true)
    }

    pub fn with_landing(seed: u64, landing_enabled: bool) -> Self {
        Self::with_options(seed, true, true, true, true, landing_enabled)
    }

    pub fn with_balance(seed: u64, balance_enabled: bool) -> Self {
        Self::with_options(seed, true, true, true, balance_enabled, true)
    }

    pub(crate) fn with_shoulder_gains(
        seed: u64,
        gains: ShoulderGains,
        reach_enabled: bool,
        recoil_impulse: bool,
    ) -> Self {
        assert!(
            gains.stiffness.is_finite()
                && gains.stiffness > 0.0
                && gains.damping.is_finite()
                && gains.damping > 0.0,
            "shoulder gains must be finite and positive"
        );
        let mut experiment =
            Self::with_options(seed, true, recoil_impulse, reach_enabled, true, true);
        experiment.shoulder_gains = gains;
        experiment
    }

    fn with_options(
        seed: u64,
        enabled: bool,
        recoil_impulse: bool,
        reach_enabled: bool,
        balance_enabled: bool,
        landing_enabled: bool,
    ) -> Self {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = DT;
        let ground_groups =
            InteractionGroups::new(Group::GROUP_2, Group::GROUP_1, InteractionTestMode::And);
        let body_groups =
            InteractionGroups::new(Group::GROUP_1, Group::GROUP_2, InteractionTestMode::And);
        let (_, ground) = world.insert(
            RigidBodyBuilder::fixed().translation(Vec3::new(0.0, -0.5, 0.0)),
            ColliderBuilder::cuboid(10.0, 0.5, 10.0)
                .friction(0.7)
                .collision_groups(ground_groups),
        );
        let mut bodies = Vec::new();
        let mut colliders = Vec::new();
        for (position, half) in PARTS {
            let (body, collider) = world.insert(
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
            bodies.push(body);
            colliders.push(collider);
        }
        let mut leg_joints = Vec::new();
        for (parent, child, anchor1, anchor2, limit) in [
            (
                0,
                1,
                Vec3::new(-0.10, -0.30, 0.0),
                Vec3::new(0.0, 0.23, 0.0),
                0.8,
            ),
            (
                1,
                2,
                Vec3::new(0.0, -0.23, 0.0),
                Vec3::new(0.0, 0.23, 0.0),
                1.0,
            ),
            (
                0,
                3,
                Vec3::new(0.10, -0.30, 0.0),
                Vec3::new(0.0, 0.23, 0.0),
                0.8,
            ),
            (
                3,
                4,
                Vec3::new(0.0, -0.23, 0.0),
                Vec3::new(0.0, 0.23, 0.0),
                1.0,
            ),
        ] {
            let joint = RevoluteJointBuilder::new(Vec3::Z)
                .local_anchor1(anchor1)
                .local_anchor2(anchor2)
                .limits([-limit, limit])
                .motor_position(0.0, 20.0, 4.0)
                .motor_max_force(MAX_MOTOR_TORQUE)
                .contacts_enabled(false);
            leg_joints.push(world.insert_impulse_joint(bodies[parent], bodies[child], joint));
        }

        // The spherical frames are identity in both bodies, making X/Y/Z explicit.
        let mut spherical = SphericalJointBuilder::new()
            .local_frame1(Pose::from_translation(SHOULDER))
            .local_frame2(Pose::from_translation(ARM_INNER))
            .contacts_enabled(false);
        for axis in [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ] {
            spherical = spherical
                .limits(axis, [-0.8, 0.8])
                .motor_position(axis, 0.0, 20.0, 4.0)
                .motor_max_force(axis, MAX_MOTOR_TORQUE);
        }
        let shoulder = world.insert_impulse_joint(bodies[0], bodies[5], spherical);

        let mixed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let signed = |bits: u64| ((bits & 0xffff) as f32 / 65535.0) * 2.0 - 1.0;
        world.bodies[bodies[0]].apply_impulse(
            Vec3::new(0.3 * signed(mixed), 0.0, 0.1 * signed(mixed >> 16)),
            true,
        );
        Self {
            world,
            bodies,
            feet: [colliders[2], colliders[4]],
            ground,
            leg_joints,
            shoulder,
            seed,
            enabled,
            recoil_impulse,
            reach_enabled,
            balance_enabled,
            landing_enabled,
            shoulder_gains: ShoulderGains::BASELINE,
            standing: None,
            gait: None,
            step: 0,
            first_foot_contact: None,
            landing_control_steps: 0,
            reach_target: None,
            reach_start_error: None,
            reach_end_error: None,
            max_depth: 0.0,
            max_lateral_displacement: 0.0,
            max_rotation_vector: Vec3::ZERO,
            max_speed: 0.0,
            max_angular_speed: 0.0,
            max_penetration: 0.0,
            max_joint_gap: 0.0,
            max_balance_torque: 0.0,
            max_target_angle: 0.0,
            samples: Vec::new(),
            failed: false,
        }
    }

    /// Same articulated torso, legs and shoulder, with physical feet and standing control.
    pub fn with_standing_balance(seed: u64) -> Self {
        let mut run = Self::with_options(seed, false, false, false, false, false);
        let mut ankles = Vec::new();
        for (index, shin) in [2, 4].into_iter().enumerate() {
            let (body, collider) = run.world.insert(
                RigidBodyBuilder::dynamic()
                    .translation(foot_center(shin))
                    .linear_damping(0.1)
                    .angular_damping(0.2)
                    .can_sleep(false),
                ColliderBuilder::cuboid(FOOT_HALF.x, FOOT_HALF.y, FOOT_HALF.z)
                    .density(100.0)
                    .friction(0.7)
                    .collision_groups(InteractionGroups::new(
                        Group::GROUP_1,
                        Group::GROUP_2,
                        InteractionTestMode::And,
                    )),
            );
            let joint = RevoluteJointBuilder::new(Vec3::Z)
                .local_anchor1(shin_anchor(shin))
                .local_anchor2(-FOOT_OFFSET)
                .limits([-0.65, 0.65])
                .contacts_enabled(false);
            ankles.push(
                run.world
                    .insert_impulse_joint(run.bodies[shin], body, joint),
            );
            run.bodies.push(body);
            run.feet[index] = collider;
        }
        run.standing = Some(BalanceController::new([ankles[0], ankles[1]]));
        run
    }

    /// Standing balance until `params.settle_steps`, then procedural walking.
    pub(crate) fn with_gait(seed: u64, params: GaitParams) -> Self {
        let mut run = Self::with_standing_balance(seed);
        let ankles = run.standing_controller().ankles;
        run.gait = Some(GaitController::new(params, ankles));
        run
    }

    pub(crate) fn gait_controller(&self) -> &GaitController {
        self.gait.as_ref().unwrap()
    }

    pub(crate) fn steps_taken(&self) -> usize {
        self.step
    }

    /// Whole-body centre of mass and its velocity.
    pub(crate) fn center_of_mass(&self) -> (Vec3, Vec3) {
        whole_body_com(&self.world, &self.bodies)
    }

    fn foot_loads(&self) -> [bool; 2] {
        self.feet.map(|foot| {
            self.world
                .contact_pair(self.ground, foot)
                .is_some_and(|p| p.total_impulse_magnitude() > 0.01)
        })
    }

    pub fn apply_torso_impulse(&mut self, impulse: Vec3) -> Result<(), &'static str> {
        if self.failed || !impulse.is_finite() {
            return Err("cannot apply impulse to failed experiment or with non-finite input");
        }
        self.world.bodies[self.bodies[0]].apply_impulse(impulse, true);
        Ok(())
    }

    pub(crate) fn standing_controller(&self) -> &BalanceController {
        self.standing.as_ref().unwrap()
    }

    pub(crate) fn loaded_feet(&self) -> usize {
        self.feet
            .iter()
            .filter(|&&foot| {
                self.world
                    .contact_pair(self.ground, foot)
                    .is_some_and(|p| p.total_impulse_magnitude() > 0.01)
            })
            .count()
    }

    pub fn reset(&mut self) {
        if let Some(gait) = &self.gait {
            *self = Self::with_gait(self.seed, gait.params);
            return;
        }
        if self.standing.is_some() {
            *self = Self::with_standing_balance(self.seed);
            return;
        }
        let shoulder_gains = self.shoulder_gains;
        *self = Self::with_options(
            self.seed,
            self.enabled,
            self.recoil_impulse,
            self.reach_enabled,
            self.balance_enabled,
            self.landing_enabled,
        );
        self.shoulder_gains = shoulder_gains;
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

    fn hand_position(&self) -> Vec3 {
        self.world.bodies[self.bodies[5]]
            .position()
            .transform_point(HAND)
    }

    fn hand_error(&self) -> Option<f32> {
        self.reach_target
            .map(|target| (target - self.hand_position()).length())
    }

    pub(crate) fn arm_velocity(&self) -> Vec3 {
        self.world.bodies[self.bodies[5]].linvel()
    }

    pub(crate) fn shoulder_motion(&self) -> (f32, f32) {
        let torso = &self.world.bodies[self.bodies[0]];
        let arm = &self.world.bodies[self.bodies[5]];
        let relative = torso.rotation().inverse() * *arm.rotation();
        (
            relative.to_scaled_axis().length(),
            (arm.angvel() - torso.angvel()).length(),
        )
    }

    pub fn step(&mut self) -> Result<(), &'static str> {
        if self.failed {
            return Err("experiment stopped; reset required");
        }

        if self.step == 180 {
            let torso = &self.world.bodies[self.bodies[0]];
            self.reach_target = Some(
                torso
                    .position()
                    .transform_point(Vec3::new(0.54, 0.30, 0.12)),
            );
            self.reach_start_error = self.hand_error();
        }
        // The same impulse tests response and subsequent recovery in both configurations.
        if self.step == 360 && self.recoil_impulse {
            self.world.bodies[self.bodies[5]].apply_impulse(Vec3::new(-0.6, 0.0, 0.15), true);
        }

        let torso = &self.world.bodies[self.bodies[0]];
        let pre_contact_vy = torso.linvel().y;
        let up = *torso.rotation() * Vec3::Y;
        let mut torque = if self.enabled && self.balance_enabled {
            (up.cross(Vec3::Y) * 8.0 - torso.angvel() * 2.0).clamp_length_max(MAX_BALANCE_TORQUE)
        } else {
            Vec3::ZERO
        };
        let landing = self.enabled
            && self.landing_enabled
            && self
                .first_foot_contact
                .is_some_and(|(step, _)| self.step >= step && self.step < step + 30);
        if landing {
            self.landing_control_steps += 1;
        }
        let supported = self.standing.is_some() && self.loaded_feet() > 0;
        let loads = self.foot_loads();
        let walking = self
            .gait
            .as_ref()
            .is_some_and(|gait| self.step >= gait.params.settle_steps);
        if walking {
            let gait = self.gait.as_mut().unwrap();
            torque = gait.apply(&mut self.world, &self.bodies, &self.leg_joints, loads);
        } else if let Some(controller) = &mut self.standing {
            let actuation =
                controller.apply(&mut self.world, self.bodies[0], &self.leg_joints, supported);
            torque = actuation.torque;
            self.max_target_angle = self.max_target_angle.max(actuation.max_target);
            self.landing_control_steps = controller.crouch_steps;
        } else {
            for (index, &joint) in self.leg_joints.iter().enumerate() {
                let target = if landing {
                    if index % 2 == 0 { -0.15 } else { 0.35 }
                } else {
                    0.0
                };
                self.world
                    .impulse_joints
                    .get_mut(joint, true)
                    .unwrap()
                    .data
                    .set_motor_position(JointAxis::AngX, target, 20.0, 4.0);
                self.max_target_angle = self.max_target_angle.max(target.abs());
            }
        }
        self.max_balance_torque = self.max_balance_torque.max(torque.length());
        let mut shoulder_target = Vec3::ZERO;
        if self.enabled && self.reach_enabled && (180..360).contains(&self.step) {
            let torso = &self.world.bodies[self.bodies[0]];
            let local_target = torso
                .position()
                .inverse_transform_point(self.reach_target.unwrap())
                - SHOULDER;
            if local_target.length_squared() > 1.0e-8 {
                shoulder_target.y = (-local_target.z)
                    .atan2(local_target.x.hypot(local_target.y))
                    .clamp(-TARGET_LIMIT, TARGET_LIMIT);
                shoulder_target.z = local_target
                    .y
                    .atan2(local_target.x)
                    .clamp(-TARGET_LIMIT, TARGET_LIMIT);
            }
        } else if self.enabled && (360..420).contains(&self.step) {
            shoulder_target.z = -0.35;
        }
        self.max_target_angle = self
            .max_target_angle
            .max(shoulder_target.abs().max_element());
        let joint = &mut self
            .world
            .impulse_joints
            .get_mut(self.shoulder, true)
            .unwrap()
            .data;
        let gains = if self.step >= 180 {
            self.shoulder_gains
        } else {
            ShoulderGains::BASELINE
        };
        for (axis, target) in [
            (JointAxis::AngX, shoulder_target.x),
            (JointAxis::AngY, shoulder_target.y),
            (JointAxis::AngZ, shoulder_target.z),
        ] {
            joint.set_motor_position(axis, target, gains.stiffness, gains.damping);
        }
        let torso = &mut self.world.bodies[self.bodies[0]];
        torso.reset_torques(true);
        torso.add_torque(torque, true);
        self.world.step();
        self.step += 1;
        if !self.world.quarantine().is_empty() {
            self.failed = true;
            return Err("Rapier quarantined a body or collider");
        }
        if self.first_foot_contact.is_none()
            && self.feet.iter().any(|&foot| {
                self.world
                    .contact_pair(self.ground, foot)
                    .is_some_and(|p| p.has_any_active_contact())
            })
        {
            self.first_foot_contact = Some((self.step, pre_contact_vy));
        }
        for (index, state) in self.state().iter().enumerate() {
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
            let (initial, half) = if let Some(&part) = PARTS.get(index) {
                part
            } else {
                (foot_center(2 + 2 * (index - PARTS.len())), FOOT_HALF)
            };
            self.max_lateral_displacement = self
                .max_lateral_displacement
                .max((state.position.x - initial.x).abs());
            self.max_speed = self.max_speed.max(state.velocity.length());
            self.max_angular_speed = self.max_angular_speed.max(state.angular_velocity.length());
            let rot = Rotation::from_array(state.rotation);
            self.max_rotation_vector = self.max_rotation_vector.max(rot.to_scaled_axis().abs());
            let extent_y = (rot * Vec3::X).y.abs() * half.x
                + (rot * Vec3::Y).y.abs() * half.y
                + (rot * Vec3::Z).y.abs() * half.z;
            self.max_penetration = self
                .max_penetration
                .max((extent_y - state.position.y).max(0.0));
        }
        for handle in self
            .leg_joints
            .iter()
            .chain(std::iter::once(&self.shoulder))
            .chain(self.standing.iter().flat_map(|control| &control.ankles))
        {
            let joint = self.world.impulse_joints.get(*handle).unwrap();
            let p1 = self.world.bodies[joint.body1()]
                .position()
                .transform_point(joint.data.local_anchor1());
            let p2 = self.world.bodies[joint.body2()]
                .position()
                .transform_point(joint.data.local_anchor2());
            self.max_joint_gap = self.max_joint_gap.max((p1 - p2).length());
        }
        if self.step == 360 {
            self.reach_end_error = self.hand_error();
        }
        let landing_sample = self
            .first_foot_contact
            .is_some_and(|(contact, _)| self.step == contact || self.step == contact + 30);
        if landing_sample || [180, 360, 361, 420, 600, STEPS].contains(&self.step) {
            let torso = &self.world.bodies[self.bodies[0]];
            let arm = &self.world.bodies[self.bodies[5]];
            let relative = torso.rotation().inverse() * *arm.rotation();
            self.samples.push(Sample {
                step: self.step,
                torso_height: torso.translation().y,
                upright: (*torso.rotation() * Vec3::Y).dot(Vec3::Y),
                arm_speed: arm.linvel().length(),
                shoulder_rotation: relative.to_scaled_axis(),
                hand_error: self.hand_error(),
            });
        }
        Ok(())
    }

    pub fn run(&mut self, steps: usize) -> Result<SpatialReport, &'static str> {
        for _ in 0..steps {
            self.step()?;
        }
        Ok(SpatialReport {
            final_state: self.state(),
            max_depth: self.max_depth,
            max_lateral_displacement: self.max_lateral_displacement,
            max_rotation_vector: self.max_rotation_vector,
            max_speed: self.max_speed,
            max_angular_speed: self.max_angular_speed,
            max_penetration: self.max_penetration,
            max_joint_gap: self.max_joint_gap,
            max_balance_torque: self.max_balance_torque,
            max_target_angle: self.max_target_angle,
            first_foot_contact: self.first_foot_contact,
            landing_control_steps: self.landing_control_steps,
            reach_target: self.reach_target,
            reach_start_error: self.reach_start_error,
            reach_end_error: self.reach_end_error,
            samples: self.samples.clone(),
        })
    }
}

pub fn final_position_drift(a: &SpatialReport, b: &SpatialReport) -> f32 {
    assert_eq!(a.final_state.len(), b.final_state.len());
    a.final_state
        .iter()
        .zip(&b.final_state)
        .map(|(a, b)| (a.position - b.position).length())
        .fold(0.0, f32::max)
}

/// The named default makes the output scenario independent of caller configuration.
pub fn default_scenario(enabled: bool) -> SpatialExperiment {
    SpatialExperiment::new(SEED, enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_configurations_repeat_step_by_step_and_after_reset() {
        for enabled in [true, false] {
            let mut first = default_scenario(enabled);
            let mut second = default_scenario(enabled);
            for _ in 0..STEPS {
                first.step().unwrap();
                second.step().unwrap();
                assert_eq!(first.state(), second.state());
            }
            let report = first.run(0).unwrap();
            let repeated = second.run(0).unwrap();
            assert_eq!(report, repeated);
            assert_eq!(final_position_drift(&report, &repeated), 0.0);
            first.reset();
            assert_eq!(report, first.run(STEPS).unwrap());
        }
    }

    #[test]
    fn contact_activates_bounded_landing_then_spatial_and_recovery_targets() {
        let mut experiment = default_scenario(true);
        while experiment.first_foot_contact.is_none() && experiment.step < 100 {
            experiment.step().unwrap();
            assert_eq!(experiment.landing_control_steps, 0);
        }
        let (contact, _) = experiment.first_foot_contact.expect("foot contact");
        experiment.step().unwrap();
        assert_eq!(experiment.landing_control_steps, 1);
        let knee = experiment
            .world
            .impulse_joints
            .get(experiment.leg_joints[1])
            .unwrap();
        assert_eq!(knee.data.motor(JointAxis::AngX).unwrap().target_pos, 0.35);
        experiment.run(180 - contact - 1).unwrap();
        assert_eq!(experiment.landing_control_steps, 30);
        assert!(experiment.reach_target.is_none());
        experiment.step().unwrap();
        assert!(experiment.reach_start_error.is_some());
        let shoulder = experiment
            .world
            .impulse_joints
            .get(experiment.shoulder)
            .unwrap();
        assert!(shoulder.data.as_spherical().is_some());
        let y = shoulder.data.motor(JointAxis::AngY).unwrap().target_pos;
        let z = shoulder.data.motor(JointAxis::AngZ).unwrap().target_pos;
        assert!(y.abs() > 0.01 && z.abs() > 0.01);
        assert!(y.abs() <= TARGET_LIMIT && z.abs() <= TARGET_LIMIT);
        experiment.run(179).unwrap();
        assert!(experiment.reach_end_error.is_some());
        experiment.step().unwrap();
        let shoulder = experiment
            .world
            .impulse_joints
            .get(experiment.shoulder)
            .unwrap();
        assert_eq!(
            shoulder.data.motor(JointAxis::AngZ).unwrap().target_pos,
            -0.35
        );
        experiment.run(60).unwrap();
        let shoulder = experiment
            .world
            .impulse_joints
            .get(experiment.shoulder)
            .unwrap();
        assert_eq!(
            shoulder.data.motor(JointAxis::AngZ).unwrap().target_pos,
            0.0
        );
        let report = experiment.run(0).unwrap();
        assert!(report.max_balance_torque <= MAX_BALANCE_TORQUE + 0.00001);
        assert!(report.max_target_angle <= TARGET_LIMIT);
    }

    #[test]
    fn disabled_controller_and_reset_after_quarantine() {
        let mut experiment = default_scenario(false);
        let report = experiment.run(500).unwrap();
        assert!(report.first_foot_contact.is_some());
        assert_eq!(report.landing_control_steps, 0);
        assert_eq!(report.max_balance_torque, 0.0);
        assert_eq!(report.max_target_angle, 0.0);
        experiment.world.bodies[experiment.bodies[0]]
            .set_linvel(Vec3::new(f32::NAN, 0.0, 0.0), true);
        assert!(experiment.step().is_err());
        assert!(experiment.step().is_err());
        experiment.reset();
        assert_eq!(experiment.run(500).unwrap(), report);
    }

    #[test]
    fn tuned_shoulder_activates_after_warmup_and_survives_fault_reset() {
        let gains = ShoulderGains {
            stiffness: 40.0,
            damping: 8.0,
        };
        let mut experiment = SpatialExperiment::with_shoulder_gains(SEED, gains, true, true);
        experiment.run(180).unwrap();
        let motor = experiment
            .world
            .impulse_joints
            .get(experiment.shoulder)
            .unwrap()
            .data
            .motor(JointAxis::AngY)
            .unwrap();
        assert_eq!((motor.stiffness, motor.damping), (20.0, 4.0));

        experiment.step().unwrap();
        let joint = &experiment
            .world
            .impulse_joints
            .get(experiment.shoulder)
            .unwrap()
            .data;
        for axis in [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ] {
            let motor = joint.motor(axis).unwrap();
            assert_eq!((motor.stiffness, motor.damping), (40.0, 8.0));
            assert_eq!(motor.max_force, MAX_MOTOR_TORQUE);
        }

        let report = experiment.run(59).unwrap();
        experiment.world.bodies[experiment.bodies[0]]
            .set_linvel(Vec3::new(f32::NAN, 0.0, 0.0), true);
        assert!(experiment.step().is_err());
        assert_eq!(experiment.step(), Err("experiment stopped; reset required"));
        experiment.reset();
        assert_eq!(experiment.run(240).unwrap(), report);
    }

    #[test]
    fn recoil_impulse_changes_physical_motion() {
        let mut recoil = SpatialExperiment::with_recoil(SEED, true, true);
        let mut control = SpatialExperiment::with_recoil(SEED, true, false);
        recoil.run(360).unwrap();
        control.run(360).unwrap();
        assert_eq!(recoil.state(), control.state());
        recoil.step().unwrap();
        control.step().unwrap();
        let dv = recoil.state()[5].velocity - control.state()[5].velocity;
        assert!(dv.length() > 0.01, "arm velocity difference: {dv:?}");
        let before_reset = control.run(239).unwrap();
        control.reset();
        assert_eq!(control.run(600).unwrap(), before_reset);
    }

    #[test]
    fn spatial_reach_changes_motion_from_identical_initial_state() {
        let mut reach = SpatialExperiment::with_reach(SEED, true, true);
        let mut neutral = SpatialExperiment::with_reach(SEED, true, false);
        reach.run(180).unwrap();
        neutral.run(180).unwrap();
        assert_eq!(reach.state(), neutral.state());
        let reach_report = reach.run(180).unwrap();
        let neutral_report = neutral.run(180).unwrap();
        assert_eq!(reach_report.reach_target, neutral_report.reach_target);
        assert_ne!(reach_report.final_state[5], neutral_report.final_state[5]);
        neutral.reset();
        assert_eq!(neutral.run(360).unwrap(), neutral_report);
    }

    #[test]
    fn landing_and_balance_ablation_change_simulation() {
        let mut landing = SpatialExperiment::with_landing(SEED, true);
        let mut no_landing = SpatialExperiment::with_landing(SEED, false);
        let initial = landing.run(19).unwrap();
        let control = no_landing.run(19).unwrap();
        assert_eq!(initial, control);
        assert!(initial.first_foot_contact.is_some());
        let active = landing.run(30).unwrap();
        let control = no_landing.run(30).unwrap();
        assert_eq!(active.landing_control_steps, 30);
        assert_eq!(control.landing_control_steps, 0);
        assert_ne!(active.final_state, control.final_state);
        no_landing.reset();
        assert_eq!(no_landing.run(49).unwrap(), control);

        let mut balance = SpatialExperiment::with_balance(SEED, true);
        let mut no_balance = SpatialExperiment::with_balance(SEED, false);
        assert_eq!(balance.state(), no_balance.state());
        let active = balance.run(180).unwrap();
        let passive = no_balance.run(180).unwrap();
        assert!(active.max_balance_torque > 0.0);
        assert_eq!(passive.max_balance_torque, 0.0);
        assert_ne!(active.final_state, passive.final_state);
        no_balance.reset();
        assert_eq!(no_balance.run(180).unwrap(), passive);
    }
}
