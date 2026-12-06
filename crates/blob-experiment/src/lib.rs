//! Isolated XY spring cluster. No dependency on the engine or its controller.
use rapier3d::prelude::*;
use std::time::{Duration, Instant};

pub mod measurement;
pub mod trace;

pub const DT: f32 = 1.0 / 60.0;
pub const STEPS: usize = 3_600;
pub const RING_RADIUS: f32 = 0.8;
pub const RIM_RADIUS: f32 = 0.12;
pub const CORE_RADIUS: f32 = 0.18;
pub const REST_WIDTH: f32 = 2.0 * (RING_RADIUS + RIM_RADIUS);
pub const GAP_HEIGHT: f32 = 0.7 * REST_WIDTH;
pub const SQUEEZE_SCALE: f32 = 0.6;
pub const TARGET_SPEED: f32 = 3.0;
pub const JUMP_SPEED: f32 = 5.0;
pub const MAX_STRETCH_ERROR: f32 = 2.0;
const DAMPING: f32 = 4.0;
const RESPONSE: f32 = 8.0;
const MAX_ACCELERATION: f32 = 20.0;
const CONTACT_TOLERANCE: f32 = 0.002;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub rim_count: usize,
    pub stiffness: f32,
}

impl Config {
    fn validate(self) -> Result<(), String> {
        if ![8, 12].contains(&self.rim_count)
            || !self.stiffness.is_finite()
            || self.stiffness <= 0.0
        {
            return Err("expected 8/12 rim balls and positive finite stiffness".into());
        }
        Ok(())
    }
}

pub const CONFIGS: [Config; 4] = [
    Config {
        rim_count: 8,
        stiffness: 40.0,
    },
    Config {
        rim_count: 8,
        stiffness: 120.0,
    },
    Config {
        rim_count: 12,
        stiffness: 40.0,
    },
    Config {
        rim_count: 12,
        stiffness: 120.0,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    Locomotion,
    Gap,
    Edge,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub move_x: f32,
    pub jump: bool,
    pub squeeze: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BallState {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct Platform {
    pub center: [f32; 3],
    pub half_extents: [f32; 3],
}

struct Spring {
    handle: ImpulseJointHandle,
    a: usize,
    b: usize,
    rest: f32,
}

pub struct Experiment {
    world: PhysicsWorld,
    config: Config,
    scenario: Scenario,
    bodies: Vec<RigidBodyHandle>,
    rims: Vec<ColliderHandle>,
    springs: Vec<Spring>,
    platforms: Vec<Platform>,
    squeezed: bool,
    jump_held: bool,
    fault: Option<String>,
}

pub struct Step {
    pub physics_time: Duration,
    pub controlled_time: Duration,
    pub jumped: bool,
}

impl Experiment {
    pub fn new(config: Config, scenario: Scenario) -> Result<Self, String> {
        config.validate()?;
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = DT;
        let environment =
            InteractionGroups::new(Group::GROUP_2, Group::GROUP_1, InteractionTestMode::And);
        let cluster =
            InteractionGroups::new(Group::GROUP_1, Group::GROUP_2, InteractionTestMode::And);
        let mut platforms = vec![Platform {
            center: [0.0, -0.5, 0.0],
            half_extents: [100.0, 0.5, 1.0],
        }];
        match scenario {
            Scenario::Gap => platforms.push(Platform {
                center: [3.0, GAP_HEIGHT + 1.0, 0.0],
                half_extents: [1.0, 1.0, 1.0],
            }),
            Scenario::Edge => platforms.push(Platform {
                center: [1.0, 0.25, 0.0],
                half_extents: [1.0, 0.25, 1.0],
            }),
            Scenario::Locomotion => {}
        }
        for platform in &platforms {
            let [x, y, z] = platform.half_extents;
            world.insert(
                RigidBodyBuilder::fixed().translation(Vector::from_array(platform.center)),
                ColliderBuilder::cuboid(x, y, z)
                    .friction(0.7)
                    .collision_groups(environment),
            );
        }
        let center = match scenario {
            Scenario::Edge => Vector::new(-0.08, 1.9, 0.0),
            _ => Vector::new(0.0, 1.5, 0.0),
        };
        let mut bodies = Vec::new();
        let mut rims = Vec::new();
        for i in 0..=config.rim_count {
            let (position, radius, mass) = if i == 0 {
                (center, CORE_RADIUS, 0.5)
            } else {
                let angle = std::f32::consts::TAU * (i - 1) as f32 / config.rim_count as f32;
                (
                    center + Vector::new(angle.cos(), angle.sin(), 0.0) * RING_RADIUS,
                    RIM_RADIUS,
                    0.5 / config.rim_count as f32,
                )
            };
            let (body, collider) = world.insert(
                RigidBodyBuilder::dynamic()
                    .translation(position)
                    .enabled_translations(true, true, false)
                    .enabled_rotations(false, false, false)
                    .can_sleep(false)
                    .ccd_enabled(true),
                ColliderBuilder::ball(radius)
                    .mass(mass)
                    .friction(0.7)
                    .collision_groups(cluster),
            );
            bodies.push(body);
            if i != 0 {
                rims.push(collider);
            }
        }
        let mut springs = Vec::new();
        for i in 1..=config.rim_count {
            for (a, b) in [(0, i), (i, i % config.rim_count + 1)] {
                let rest = (world.bodies[bodies[a]].translation()
                    - world.bodies[bodies[b]].translation())
                .length();
                let joint = SpringJointBuilder::new(rest, config.stiffness, DAMPING)
                    .contacts_enabled(false);
                let handle = world.insert_impulse_joint(bodies[a], bodies[b], joint);
                springs.push(Spring { handle, a, b, rest });
            }
        }
        let experiment = Self {
            world,
            config,
            scenario,
            bodies,
            rims,
            springs,
            platforms,
            squeezed: false,
            jump_held: false,
            fault: None,
        };
        experiment.validate_state()?;
        Ok(experiment)
    }

    pub fn reset(&mut self) -> Result<(), String> {
        *self = Self::new(self.config, self.scenario)?;
        Ok(())
    }

    fn validate_state(&self) -> Result<(), String> {
        if !self.world.quarantine().is_empty() {
            return Err("Rapier quarantined a body/collider".into());
        }
        for (_, body) in self.world.bodies.iter() {
            if !body.translation().is_finite()
                || !body.rotation().is_finite()
                || !body.linvel().is_finite()
                || !body.angvel().is_finite()
            {
                return Err("non-finite rigid-body state".into());
            }
        }
        Ok(())
    }

    pub fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }

    fn rim_supported(&self, collider: ColliderHandle) -> bool {
        self.world.contact_pairs_with(collider).any(|pair| {
            let sign = if pair.collider1 == collider {
                -1.0
            } else {
                1.0
            };
            pair.manifolds().iter().any(|manifold| {
                sign * manifold.data.normal.y >= 0.7
                    && manifold
                        .contacts()
                        .iter()
                        .any(|contact| contact.dist <= CONTACT_TOLERANCE)
            })
        })
    }

    pub fn supported(&self) -> bool {
        self.rims.iter().any(|&rim| self.rim_supported(rim))
    }

    pub fn states(&self) -> Vec<BallState> {
        self.bodies
            .iter()
            .map(|&handle| {
                let body = &self.world.bodies[handle];
                BallState {
                    position: body.translation().to_array(),
                    velocity: body.linvel().to_array(),
                }
            })
            .collect()
    }

    pub fn platforms(&self) -> &[Platform] {
        &self.platforms
    }

    pub fn spring_segments(&self) -> Vec<([f32; 3], [f32; 3])> {
        self.springs
            .iter()
            .map(|spring| {
                (
                    self.world.bodies[self.bodies[spring.a]]
                        .translation()
                        .to_array(),
                    self.world.bodies[self.bodies[spring.b]]
                        .translation()
                        .to_array(),
                )
            })
            .collect()
    }

    pub fn rim_stretch(&self) -> (f32, f32) {
        let center = self.world.bodies[self.bodies[0]].translation();
        let rest = RING_RADIUS * if self.squeezed { SQUEEZE_SCALE } else { 1.0 };
        let errors: Vec<_> = self.bodies[1..]
            .iter()
            .map(|&handle| {
                ((self.world.bodies[handle].translation() - center).length() / rest - 1.0).abs()
            })
            .collect();
        (
            errors.iter().copied().fold(0.0, f32::max),
            errors.iter().sum::<f32>() / errors.len() as f32,
        )
    }

    pub fn step(&mut self, input: Input) -> Result<Step, String> {
        let controlled_start = Instant::now();
        if let Some(fault) = &self.fault {
            return Err(fault.clone());
        }
        if !input.move_x.is_finite() || !(-1.0..=1.0).contains(&input.move_x) {
            return Err("move_x must be finite and in [-1, 1]".into());
        }
        if let Err(error) = self.validate_state() {
            self.fault = Some(error.clone());
            return Err(error);
        }
        if self.squeezed != input.squeeze {
            self.squeezed = input.squeeze;
            let scale = if self.squeezed { SQUEEZE_SCALE } else { 1.0 };
            for spring in &self.springs {
                self.world
                    .impulse_joints
                    .get_mut(spring.handle, true)
                    .expect("experiment owns spring")
                    .data
                    .set_motor_position(
                        JointAxis::LinX,
                        spring.rest * scale,
                        self.config.stiffness,
                        DAMPING,
                    );
            }
        }
        let jumped = input.jump && !self.jump_held && self.supported();
        self.jump_held = input.jump;
        for &handle in &self.bodies {
            let body = &mut self.world.bodies[handle];
            let acceleration = ((input.move_x * TARGET_SPEED - body.linvel().x) * RESPONSE)
                .clamp(-MAX_ACCELERATION, MAX_ACCELERATION);
            body.reset_forces(true);
            body.add_force(Vector::X * acceleration * body.mass(), true);
            if jumped {
                body.apply_impulse(Vector::Y * JUMP_SPEED * body.mass(), true);
            }
        }
        let start = Instant::now();
        self.world.step();
        let physics_time = start.elapsed();
        if let Err(error) = self.validate_state() {
            self.fault = Some(error.clone());
            return Err(error);
        }
        Ok(Step {
            physics_time,
            controlled_time: controlled_start.elapsed(),
            jumped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topology_and_squeeze_update_both_spring_families() {
        for config in CONFIGS {
            let mut experiment = Experiment::new(config, Scenario::Locomotion).unwrap();
            assert_eq!(experiment.bodies.len(), config.rim_count + 1);
            assert_eq!(experiment.springs.len(), 2 * config.rim_count);
            experiment
                .step(Input {
                    squeeze: true,
                    ..Input::default()
                })
                .unwrap();
            for spring in &experiment.springs {
                let motor = experiment
                    .world
                    .impulse_joints
                    .get(spring.handle)
                    .unwrap()
                    .data
                    .motor(JointAxis::LinX)
                    .unwrap();
                assert_eq!(motor.target_pos, spring.rest * SQUEEZE_SCALE);
            }
            experiment.step(Input::default()).unwrap();
            for spring in &experiment.springs {
                assert_eq!(
                    experiment
                        .world
                        .impulse_joints
                        .get(spring.handle)
                        .unwrap()
                        .data
                        .motor(JointAxis::LinX)
                        .unwrap()
                        .target_pos,
                    spring.rest
                );
            }
        }
    }

    #[test]
    fn replay_reset_and_axis_locks_are_deterministic() {
        let mut a = Experiment::new(CONFIGS[0], Scenario::Locomotion).unwrap();
        let mut b = Experiment::new(CONFIGS[0], Scenario::Locomotion).unwrap();
        let initial = a.states();
        for tick in 0..240 {
            let input = Input {
                move_x: 0.5,
                jump: tick == 200,
                squeeze: tick >= 120,
            };
            a.step(input).unwrap();
            b.step(input).unwrap();
            assert_eq!(a.states(), b.states());
            for &handle in &a.bodies {
                let body = &a.world.bodies[handle];
                assert_eq!(body.translation().z, 0.0);
                assert_eq!(body.angvel(), Vector::ZERO);
            }
        }
        a.reset().unwrap();
        assert_eq!(a.states(), initial);
        assert!(!a.squeezed && !a.jump_held);
    }

    #[test]
    fn fault_latches_before_advancing_and_reset_recovers() {
        let mut experiment = Experiment::new(CONFIGS[0], Scenario::Locomotion).unwrap();
        experiment.world.bodies[experiment.bodies[0]]
            .set_linvel(Vector::new(f32::NAN, 0.0, 0.0), true);
        assert!(experiment.step(Input::default()).is_err());
        assert!(experiment.fault().is_some());
        assert!(experiment.step(Input::default()).is_err());
        experiment.reset().unwrap();
        experiment.step(Input::default()).unwrap();
        assert!(experiment.fault().is_none());
    }

    #[test]
    fn jump_requires_support_and_a_new_press() {
        let mut experiment = Experiment::new(CONFIGS[0], Scenario::Locomotion).unwrap();
        assert!(
            !experiment
                .step(Input {
                    jump: true,
                    ..Input::default()
                })
                .unwrap()
                .jumped
        );
        for _ in 0..180 {
            experiment.step(Input::default()).unwrap();
        }
        assert!(experiment.supported());
        assert!(
            experiment
                .step(Input {
                    jump: true,
                    ..Input::default()
                })
                .unwrap()
                .jumped
        );
        assert!(
            !experiment
                .step(Input {
                    jump: true,
                    ..Input::default()
                })
                .unwrap()
                .jumped
        );
    }

    #[test]
    fn invalid_input_does_not_mutate_world() {
        let mut experiment = Experiment::new(CONFIGS[0], Scenario::Locomotion).unwrap();
        let before = experiment.states();
        assert!(
            experiment
                .step(Input {
                    move_x: f32::NAN,
                    ..Input::default()
                })
                .is_err()
        );
        assert_eq!(experiment.states(), before);
        assert!(
            Experiment::new(
                Config {
                    rim_count: 9,
                    stiffness: 40.0
                },
                Scenario::Gap
            )
            .is_err()
        );
    }
}
