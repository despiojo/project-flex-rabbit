//! Opt-in Rapier soft skin for the controlled player.
//!
//! A ring of light dynamic balls surrounds the controller cuboid. Each ball is
//! pulled toward a home point on the core by a force-based Rapier joint motor
//! and to its ring neighbours by Rapier spring joints. The balls collide with
//! the world (floor, platforms, meshes and other boxes) but never with the
//! core or, while elastic, with each other. Every deformation therefore comes
//! from Rapier integrating gravity, contacts, friction and joints; nothing is
//! animated. While `ControlInput::melt` is held the skin becomes liquid: the
//! shape joints are released, the balls collide with each other with low
//! friction, only a weak cohesion joint toward the core's foot remains and,
//! while there is horizontal input, each ball gets a Rapier force toward the
//! controller's target speed so the puddle flows with the player.

use super::*;

/// Collision group reserved for skin particles.
const PARTICLE_GROUP: Group = Group::GROUP_32;
pub const MIN_SOFT_PARTICLES: u32 = 8;
pub const MAX_SOFT_PARTICLES: u32 = 64;
/// Exponent of the superellipse used for home points (1 is an ellipse).
const HOME_ROUNDNESS: f32 = 0.6;

/// Skin attached to the controlled box. Stiffness is in N/m and damping in
/// N·s/m (force-based Rapier motors), so they do not scale with mass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftBodySpec {
    /// Number of ring particles, in `8..=64`.
    pub particles: u32,
    /// Particle ball radius (m); must be below the core's smallest X/Y half-extent.
    pub particle_radius: f32,
    /// Mass of each particle (kg).
    pub particle_mass: f32,
    /// Home spring stiffness while elastic.
    pub stiffness: f32,
    /// Home spring damping while elastic.
    pub damping: f32,
    /// Ring neighbour spring stiffness while elastic.
    pub neighbour_stiffness: f32,
    /// Friction of particles while elastic.
    pub friction: f32,
    /// Cohesion stiffness toward the core's foot while liquid.
    pub liquid_stiffness: f32,
    /// Cohesion damping while liquid.
    pub liquid_damping: f32,
    /// Friction of particles while liquid.
    pub liquid_friction: f32,
}

impl Default for SoftBodySpec {
    fn default() -> Self {
        Self {
            particles: 20,
            particle_radius: 0.06,
            particle_mass: 0.005,
            stiffness: 4.0,
            damping: 0.03,
            neighbour_stiffness: 1.5,
            friction: 0.8,
            liquid_stiffness: 0.015,
            liquid_damping: 0.004,
            liquid_friction: 0.02,
        }
    }
}

pub(crate) fn valid_soft_body(s: &SoftBodySpec, core_half_extents: [f32; 3]) -> bool {
    (MIN_SOFT_PARTICLES..=MAX_SOFT_PARTICLES).contains(&s.particles)
        && s.particle_radius.is_finite()
        && s.particle_radius > 0.0
        && s.particle_radius < core_half_extents[0].min(core_half_extents[1])
        && s.particle_mass.is_finite()
        && s.particle_mass > 0.0
        && [
            s.stiffness,
            s.damping,
            s.neighbour_stiffness,
            s.friction,
            s.liquid_stiffness,
            s.liquid_damping,
            s.liquid_friction,
        ]
        .iter()
        .all(|x| x.is_finite() && *x >= 0.0)
        && s.stiffness > 0.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftParticleState {
    pub position: [f32; 3],
    /// Position before the last fixed step, for render interpolation.
    pub previous_position: [f32; 3],
    pub linear_velocity: [f32; 3],
    /// World-space point the home joint currently pulls toward.
    pub home: [f32; 3],
    /// The particle had an active contact in the last fixed step.
    pub touching: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoftBodyState {
    pub spec: SoftBodySpec,
    pub liquid: bool,
    /// Particles in ring order (counter-clockwise from +X).
    pub particles: Vec<SoftParticleState>,
}

struct Particle {
    body: RigidBodyHandle,
    collider: ColliderHandle,
    home_joint: ImpulseJointHandle,
    neighbour_joint: ImpulseJointHandle,
    previous_position: Vector,
}

pub(crate) struct SoftBodyRuntime {
    spec: SoftBodySpec,
    /// Unit superellipse directions, scaled by the core's current extents.
    directions: Vec<[f32; 2]>,
    particles: Vec<Particle>,
    liquid: bool,
    applied_half_extents: [f32; 2],
}

fn home_offset(direction: [f32; 2], half: [f32; 2], radius: f32) -> Vector {
    Vector::new(
        direction[0] * (half[0] - radius),
        direction[1] * (half[1] - radius),
        0.0,
    )
}

fn neighbour_rest(directions: &[[f32; 2]], i: usize, half: [f32; 2], radius: f32) -> f32 {
    let next = (i + 1) % directions.len();
    (home_offset(directions[next], half, radius) - home_offset(directions[i], half, radius))
        .length()
}

fn particle_groups(liquid: bool) -> InteractionGroups {
    let filter = if liquid {
        Group::ALL
    } else {
        Group::ALL ^ PARTICLE_GROUP
    };
    InteractionGroups::new(PARTICLE_GROUP, filter, InteractionTestMode::And)
}

/// Groups for colliders and queries that must ignore skin particles.
pub(crate) fn without_particles() -> InteractionGroups {
    InteractionGroups::new(
        Group::ALL,
        Group::ALL ^ PARTICLE_GROUP,
        InteractionTestMode::And,
    )
}

impl SoftBodyRuntime {
    pub(crate) fn is_liquid(&self) -> bool {
        self.liquid
    }

    pub(crate) fn build(
        world: &mut PhysicsWorld,
        spec: SoftBodySpec,
        core: RigidBodyHandle,
        core_collider: ColliderHandle,
        half_extents: [f32; 3],
    ) -> Self {
        world.colliders[core_collider].set_collision_groups(without_particles());
        let core_position = world.bodies[core].translation();
        let n = spec.particles as usize;
        let signed_pow = |x: f32| x.abs().powf(HOME_ROUNDNESS).copysign(x);
        let directions: Vec<[f32; 2]> = (0..n)
            .map(|i| {
                let angle = std::f32::consts::TAU * i as f32 / n as f32;
                [signed_pow(angle.cos()), signed_pow(angle.sin())]
            })
            .collect();
        let half = [half_extents[0], half_extents[1]];
        let r = spec.particle_radius;
        let mut bodies = Vec::with_capacity(n);
        for direction in &directions {
            let offset = home_offset(*direction, half, r);
            let (body, collider) = world.insert(
                RigidBodyBuilder::dynamic()
                    .translation(core_position + offset)
                    .locked_axes(LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED)
                    .ccd_enabled(true)
                    .can_sleep(false),
                ColliderBuilder::ball(r)
                    .mass(spec.particle_mass)
                    .friction(spec.friction)
                    .restitution(0.0)
                    .collision_groups(particle_groups(false)),
            );
            let mut joint = GenericJointBuilder::new(JointAxesMask::empty())
                .local_anchor1(offset)
                .motor_model(JointAxis::LinX, MotorModel::ForceBased)
                .motor_model(JointAxis::LinY, MotorModel::ForceBased)
                .build();
            joint.set_motor_position(JointAxis::LinX, 0.0, spec.stiffness, spec.damping);
            joint.set_motor_position(JointAxis::LinY, 0.0, spec.stiffness, spec.damping);
            let home_joint = world.impulse_joints.insert(core, body, joint, true);
            bodies.push((body, collider, home_joint, core_position + offset));
        }
        let mut particles = Vec::with_capacity(n);
        for i in 0..n {
            let next = bodies[(i + 1) % n].0;
            let rest = neighbour_rest(&directions, i, half, r);
            let spring = SpringJointBuilder::new(rest, spec.neighbour_stiffness, spec.damping)
                .contacts_enabled(false);
            let neighbour_joint = world.impulse_joints.insert(bodies[i].0, next, spring, true);
            let (body, collider, home_joint, position) = bodies[i];
            particles.push(Particle {
                body,
                collider,
                home_joint,
                neighbour_joint,
                previous_position: position,
            });
        }
        Self {
            spec,
            directions,
            particles,
            liquid: false,
            applied_half_extents: half,
        }
    }

    /// Retargets joints and materials for the current phase and core size.
    /// Called at the start of each fixed step, after the controller. While
    /// liquid, `flow` is the core's target X speed and maximum acceleration:
    /// each particle receives a Rapier force toward it, so the puddle flows
    /// with the player instead of being dragged by the weak cohesion joints.
    pub(crate) fn update(
        &mut self,
        world: &mut PhysicsWorld,
        liquid: bool,
        half_extents: [f32; 3],
        flow: (f32, f32),
    ) {
        let dt = world.integration_parameters.dt;
        for p in &mut self.particles {
            let body = &mut world.bodies[p.body];
            p.previous_position = body.translation();
            body.reset_forces(false);
            if liquid && flow.0 != 0.0 {
                let (target, acceleration) = flow;
                let dv = (target - body.linvel().x).clamp(-acceleration * dt, acceleration * dt);
                body.add_force(Vector::X * self.spec.particle_mass * dv / dt, true);
            }
        }
        let half = [half_extents[0], half_extents[1]];
        if liquid == self.liquid && half == self.applied_half_extents {
            return;
        }
        let s = self.spec;
        let r = s.particle_radius;
        for (i, p) in self.particles.iter().enumerate() {
            let (anchor, stiffness, damping, neighbour) = if liquid {
                (
                    Vector::new(0.0, -(half[1] - r), 0.0),
                    s.liquid_stiffness,
                    s.liquid_damping,
                    0.0,
                )
            } else {
                (
                    home_offset(self.directions[i], half, r),
                    s.stiffness,
                    s.damping,
                    s.neighbour_stiffness,
                )
            };
            if let Some(joint) = world.impulse_joints.get_mut(p.home_joint, true) {
                joint.data.set_local_anchor1(anchor);
                joint
                    .data
                    .set_motor_position(JointAxis::LinX, 0.0, stiffness, damping);
                joint
                    .data
                    .set_motor_position(JointAxis::LinY, 0.0, stiffness, damping);
            }
            let rest = neighbour_rest(&self.directions, i, half, r);
            if let Some(joint) = world.impulse_joints.get_mut(p.neighbour_joint, true) {
                joint
                    .data
                    .set_motor_position(JointAxis::LinX, rest, neighbour, damping);
            }
            let collider = &mut world.colliders[p.collider];
            collider.set_friction(if liquid {
                s.liquid_friction
            } else {
                s.friction
            });
            collider.set_collision_groups(particle_groups(liquid));
        }
        self.liquid = liquid;
        self.applied_half_extents = half;
    }

    pub(crate) fn state(&self, world: &PhysicsWorld, contacts_valid: bool) -> SoftBodyState {
        SoftBodyState {
            spec: self.spec,
            liquid: self.liquid,
            particles: self
                .particles
                .iter()
                .map(|p| {
                    let body = &world.bodies[p.body];
                    let home = world
                        .impulse_joints
                        .get(p.home_joint)
                        .map(|joint| {
                            world.bodies[joint.body1()]
                                .position()
                                .transform_point(joint.data.local_anchor1())
                        })
                        .unwrap_or(body.translation());
                    SoftParticleState {
                        position: body.translation().to_array(),
                        previous_position: p.previous_position.to_array(),
                        linear_velocity: body.linvel().to_array(),
                        home: home.to_array(),
                        touching: contacts_valid
                            && world
                                .contact_pairs_with(p.collider)
                                .any(|pair| pair.has_any_active_contact()),
                    }
                })
                .collect(),
        }
    }
}

impl Simulation {
    /// Skin particles of the controlled player, or `None` without a soft body.
    pub fn soft_body_state(&self) -> Option<SoftBodyState> {
        self.soft_body
            .as_ref()
            .map(|soft| soft.state(&self.world, self.contacts_valid))
    }

    pub(crate) fn update_soft_body(&mut self) {
        let Some(soft) = self.soft_body.as_mut() else {
            return;
        };
        let Some(c) = self.controller.as_ref() else {
            return;
        };
        let half = self.boxes[c.spec.body.0].half_extents;
        let flow = (c.input.move_x * c.spec.max_speed, c.spec.acceleration);
        soft.update(&mut self.world, c.input.melt, half, flow);
    }
}
