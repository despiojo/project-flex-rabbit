use rapier3d::prelude::*;

pub const DT: f32 = 1.0 / 240.0;
const MASS: f32 = 0.1;
const RADIUS: f32 = 0.04;
const H: f32 = 0.30;
const REST_DENSITY: f32 = 6.0;
const PRESSURE: f32 = 2.0;
const VISCOSITY: f32 = 0.04;
const HALF: Vec3 = Vec3::new(0.30, 0.20, 0.10);
const MIN: Vec3 = Vec3::new(-1.2, -1.2, 0.0);
const MAX: Vec3 = Vec3::new(1.2, 1.5, 0.0);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Particle {
    position: Vec3,
    velocity: Vec3,
}

#[derive(Clone, Debug)]
pub struct Measurement {
    pub completed_steps: usize,
    pub contacts: usize,
    pub max_penetration_m: f32,
    pub max_post_step_overlap_m: f32,
    pub max_particle_wall_escape_m: f32,
    pub body_left_container_at_step: Option<usize>,
    pub max_body_wall_escape_m: f32,
    pub particle_wall_impulse_kg_mps: Vec3,
    pub rigid_wall_impulse_kg_mps: Vec3,
    pub max_speed_mps: f32,
    pub min_density_kg_m2: f32,
    pub max_density_kg_m2: f32,
    pub max_momentum_error_kg_mps: f32,
    pub body_position_m: Vec3,
    pub body_velocity_mps: Vec3,
}

pub struct Experiment {
    world: PhysicsWorld,
    body: RigidBodyHandle,
    particles: Vec<Particle>,
    coupled: bool,
    rigid_walls: bool,
    initial_momentum: Vec3,
    measurement: Measurement,
    failed: bool,
}

impl Experiment {
    pub fn new(coupled: bool) -> Self {
        Self::with_walls(coupled, false)
    }

    pub fn with_rigid_walls(coupled: bool) -> Self {
        Self::with_walls(coupled, true)
    }

    fn with_walls(coupled: bool, rigid_walls: bool) -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = Vec3::ZERO;
        world.integration_parameters.dt = DT;
        let collider = ColliderBuilder::cuboid(HALF.x, HALF.y, HALF.z)
            .density(2.0 / (8.0 * HALF.x * HALF.y * HALF.z));
        let collider = if rigid_walls {
            collider.friction(0.0)
        } else {
            collider
        };
        let (body, _) = world.insert(
            RigidBodyBuilder::dynamic()
                .enabled_translations(true, true, false)
                .lock_rotations()
                .can_sleep(false),
            collider,
        );
        if rigid_walls {
            let wall_half_thickness = 0.1;
            let center = (MIN + MAX) * 0.5;
            let half_span = (MAX - MIN) * 0.5;
            for (axis, side) in [(0, -1.0), (0, 1.0), (1, -1.0), (1, 1.0)] {
                let mut position = center;
                position[axis] += side * (half_span[axis] + wall_half_thickness);
                let mut extents =
                    half_span + Vec3::new(wall_half_thickness, wall_half_thickness, 1.0);
                extents[axis] = wall_half_thickness;
                world.insert_collider(
                    ColliderBuilder::cuboid(extents.x, extents.y, extents.z)
                        .translation(position)
                        .friction(0.0)
                        .restitution(0.0),
                    None,
                );
            }
        }
        let particles: Vec<_> = (0..36)
            .map(|i| Particle {
                position: Vec3::new(
                    (i % 6) as f32 * 0.13 - 0.325,
                    (i / 6) as f32 * 0.13 + 0.48,
                    0.0,
                ),
                velocity: Vec3::new(0.0, -1.0, 0.0),
            })
            .collect();
        let initial_momentum = particles.iter().map(|p| p.velocity * MASS).sum();
        Self {
            world,
            body,
            particles,
            coupled,
            rigid_walls,
            initial_momentum,
            measurement: Measurement {
                completed_steps: 0,
                contacts: 0,
                max_penetration_m: 0.0,
                max_post_step_overlap_m: 0.0,
                max_particle_wall_escape_m: 0.0,
                body_left_container_at_step: None,
                max_body_wall_escape_m: 0.0,
                particle_wall_impulse_kg_mps: Vec3::ZERO,
                rigid_wall_impulse_kg_mps: Vec3::ZERO,
                max_speed_mps: 0.0,
                min_density_kg_m2: f32::INFINITY,
                max_density_kg_m2: 0.0,
                max_momentum_error_kg_mps: 0.0,
                body_position_m: Vec3::ZERO,
                body_velocity_mps: Vec3::ZERO,
            },
            failed: false,
        }
    }

    pub fn step(&mut self) -> Result<(), String> {
        if self.failed {
            return Err("experiment is quarantined; construct a new experiment to reset".into());
        }
        if let Err(error) = self.step_inner() {
            self.failed = true;
            return Err(error);
        }
        Ok(())
    }

    fn step_inner(&mut self) -> Result<(), String> {
        self.check_state()?;
        let n = self.particles.len();
        let kernel =
            |r2: f32| 4.0 / (std::f32::consts::PI * H.powi(8)) * (H * H - r2).max(0.0).powi(3);
        let mut density = vec![0.0; n];
        for (i, value) in density.iter_mut().enumerate() {
            for other in &self.particles {
                *value +=
                    MASS * kernel((self.particles[i].position - other.position).length_squared());
            }
            self.measurement.min_density_kg_m2 = self.measurement.min_density_kg_m2.min(*value);
            self.measurement.max_density_kg_m2 = self.measurement.max_density_kg_m2.max(*value);
        }
        let mut forces = vec![Vec3::ZERO; n];
        for i in 0..n {
            for j in i + 1..n {
                let delta = self.particles[i].position - self.particles[j].position;
                let distance = delta.length();
                if distance > 1.0e-6 && distance < H {
                    let p_i = PRESSURE * (density[i] - REST_DENSITY).max(0.0);
                    let p_j = PRESSURE * (density[j] - REST_DENSITY).max(0.0);
                    let grad = -30.0 / (std::f32::consts::PI * H.powi(5)) * (H - distance).powi(2);
                    let pressure_force = -MASS
                        * MASS
                        * (p_i / density[i].powi(2) + p_j / density[j].powi(2))
                        * grad
                        * delta
                        / distance;
                    let viscous_force = VISCOSITY
                        * (self.particles[j].velocity - self.particles[i].velocity)
                        * (1.0 - distance / H);
                    let force = pressure_force + viscous_force;
                    forces[i] += force;
                    forces[j] -= force;
                }
            }
        }

        for (particle, force) in self.particles.iter_mut().zip(forces) {
            particle.velocity += force * (DT / MASS);
            particle.position += particle.velocity * DT;

            for axis in 0..2 {
                let before = particle.velocity;
                if particle.position[axis] < MIN[axis] + RADIUS {
                    particle.position[axis] = MIN[axis] + RADIUS;
                    particle.velocity[axis] = particle.velocity[axis].max(0.0);
                } else if particle.position[axis] > MAX[axis] - RADIUS {
                    particle.position[axis] = MAX[axis] - RADIUS;
                    particle.velocity[axis] = particle.velocity[axis].min(0.0);
                }
                self.measurement.particle_wall_impulse_kg_mps +=
                    (particle.velocity - before) * MASS;
            }

            let rigid = &mut self.world.bodies[self.body];
            let offset = particle.position - rigid.translation();
            let overlap_x = HALF.x + RADIUS - offset.x.abs();
            let overlap_y = HALF.y + RADIUS - offset.y.abs();
            if overlap_x > 0.0 && overlap_y > 0.0 {
                let (normal, penetration) = if overlap_x < overlap_y {
                    (
                        Vec3::new(if offset.x < 0.0 { -1.0 } else { 1.0 }, 0.0, 0.0),
                        overlap_x,
                    )
                } else {
                    (
                        Vec3::new(0.0, if offset.y < 0.0 { -1.0 } else { 1.0 }, 0.0),
                        overlap_y,
                    )
                };
                self.measurement.contacts += 1;
                self.measurement.max_penetration_m =
                    self.measurement.max_penetration_m.max(penetration);
                particle.position += normal * penetration;
                let relative_speed = (particle.velocity - rigid.linvel()).dot(normal);
                if relative_speed < 0.0 {
                    let inverse_body_mass = if self.coupled {
                        1.0 / rigid.mass()
                    } else {
                        0.0
                    };
                    let impulse = -relative_speed / (1.0 / MASS + inverse_body_mass) * normal;
                    particle.velocity += impulse / MASS;
                    if self.coupled {
                        rigid.apply_impulse(-impulse, true);
                    }
                }
            }
        }

        let rigid = &self.world.bodies[self.body];
        let pre_step_body_momentum = rigid.linvel() * rigid.mass();
        self.world.step();
        self.check_state()?;
        let rigid = &self.world.bodies[self.body];
        let body_momentum = rigid.linvel() * rigid.mass();
        if self.rigid_walls {
            // The fixed walls are the only interaction during the Rapier step.
            self.measurement.rigid_wall_impulse_kg_mps += body_momentum - pre_step_body_momentum;
        }
        self.measurement.completed_steps += 1;
        let body_position = rigid.translation();
        for axis in 0..2 {
            self.measurement.max_body_wall_escape_m = self
                .measurement
                .max_body_wall_escape_m
                .max(MIN[axis] - (body_position[axis] - HALF[axis]))
                .max(body_position[axis] + HALF[axis] - MAX[axis]);
        }
        if self.measurement.max_body_wall_escape_m > 0.0 {
            self.measurement
                .body_left_container_at_step
                .get_or_insert(self.measurement.completed_steps);
        }
        for particle in &self.particles {
            let offset = particle.position - body_position;
            let overlap_x = HALF.x + RADIUS - offset.x.abs();
            let overlap_y = HALF.y + RADIUS - offset.y.abs();
            if overlap_x > 0.0 && overlap_y > 0.0 {
                self.measurement.max_post_step_overlap_m = self
                    .measurement
                    .max_post_step_overlap_m
                    .max(overlap_x.min(overlap_y));
            }
            for axis in 0..2 {
                self.measurement.max_particle_wall_escape_m = self
                    .measurement
                    .max_particle_wall_escape_m
                    .max(MIN[axis] + RADIUS - particle.position[axis])
                    .max(particle.position[axis] - (MAX[axis] - RADIUS));
            }
        }
        let momentum: Vec3 = self
            .particles
            .iter()
            .map(|p| p.velocity * MASS)
            .sum::<Vec3>()
            + body_momentum;
        self.measurement.max_momentum_error_kg_mps =
            self.measurement.max_momentum_error_kg_mps.max(
                (momentum
                    - self.initial_momentum
                    - self.measurement.particle_wall_impulse_kg_mps
                    - self.measurement.rigid_wall_impulse_kg_mps)
                    .length(),
            );
        self.measurement.max_speed_mps = self.particles.iter().map(|p| p.velocity.length()).fold(
            self.measurement.max_speed_mps.max(rigid.linvel().length()),
            f32::max,
        );
        self.measurement.body_position_m = rigid.translation();
        self.measurement.body_velocity_mps = rigid.linvel();
        Ok(())
    }

    fn check_state(&self) -> Result<(), String> {
        let rigid = &self.world.bodies[self.body];
        if !self.world.quarantine().is_empty()
            || !rigid.translation().is_finite()
            || !rigid.linvel().is_finite()
            || !rigid.angvel().is_finite()
            || !rigid.rotation().is_finite()
            || !rigid.mass().is_finite()
            || rigid.mass() <= 0.0
            || !self.measurement.particle_wall_impulse_kg_mps.is_finite()
            || !self.measurement.rigid_wall_impulse_kg_mps.is_finite()
            || self
                .particles
                .iter()
                .any(|p| !p.position.is_finite() || !p.velocity.is_finite())
        {
            return Err("non-finite state or Rapier quarantine".into());
        }
        Ok(())
    }

    pub fn measurement(&self) -> &Measurement {
        &self.measurement
    }

    /// Read-only state for visual traces; does not affect the run.
    pub fn particle_positions(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.particles.iter().map(|p| p.position)
    }

    pub fn body_translation(&self) -> Vec3 {
        self.world.bodies[self.body].translation()
    }
}

/// Particle radius, cuboid half extents and the fixed container (MIN, MAX), in metres.
pub const VIEW: (f32, Vec3, Vec3, Vec3) = (RADIUS, HALF, MIN, MAX);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_and_viscosity_exchange_equal_opposite_momentum() {
        let mut pressure = Experiment::new(true);
        pressure.particles = (0..6)
            .map(|i| Particle {
                position: Vec3::new(i as f32 * 0.01 - 0.025, 1.0, 0.0),
                velocity: Vec3::ZERO,
            })
            .collect();
        pressure.initial_momentum = Vec3::ZERO;
        pressure.step().unwrap();
        assert!(pressure.measurement.max_density_kg_m2 > REST_DENSITY);
        assert!(pressure.particles[0].velocity.x < 0.0);
        assert!(pressure.particles[5].velocity.x > 0.0);
        assert!(pressure.measurement.max_momentum_error_kg_mps < 1.0e-5);

        let mut viscous = Experiment::new(true);
        viscous.particles = vec![
            Particle {
                position: Vec3::new(-0.06, 1.0, 0.0),
                velocity: Vec3::new(-1.0, 0.0, 0.0),
            },
            Particle {
                position: Vec3::new(0.06, 1.0, 0.0),
                velocity: Vec3::new(1.0, 0.0, 0.0),
            },
        ];
        viscous.initial_momentum = Vec3::ZERO;
        viscous.step().unwrap();
        assert!(viscous.measurement.max_density_kg_m2 < REST_DENSITY);
        assert!(viscous.particles[0].velocity.x > -1.0);
        assert!(viscous.particles[1].velocity.x < 1.0);
        assert!(viscous.measurement.max_momentum_error_kg_mps < 1.0e-5);
    }

    #[test]
    fn single_impact_has_equal_and_opposite_impulses() {
        let mut experiment = Experiment::new(true);
        experiment.particles = vec![Particle {
            position: Vec3::new(0.0, HALF.y + RADIUS + 0.001, 0.0),
            velocity: Vec3::new(0.0, -1.0, 0.0),
        }];
        experiment.initial_momentum = Vec3::new(0.0, -MASS, 0.0);
        experiment.step().unwrap();
        let expected_velocity = -MASS / (MASS + experiment.world.bodies[experiment.body].mass());
        assert_eq!(experiment.measurement.contacts, 1);
        assert!((experiment.particles[0].velocity.y - expected_velocity).abs() < 1.0e-5);
        assert!((experiment.measurement.body_velocity_mps.y - expected_velocity).abs() < 1.0e-5);
        assert!(experiment.measurement.max_momentum_error_kg_mps < 1.0e-5);
    }

    #[test]
    fn coupling_transfers_momentum_and_control_does_not() {
        let mut coupled = Experiment::new(true);
        let mut control = Experiment::new(false);
        for _ in 0..240 {
            coupled.step().unwrap();
            control.step().unwrap();
        }
        assert!(coupled.measurement.contacts > 0);
        assert!(coupled.measurement.body_velocity_mps.y < -0.01);
        assert_eq!(control.measurement.body_velocity_mps, Vec3::ZERO);
        assert!(coupled.measurement.max_momentum_error_kg_mps < 0.001);
        assert!(control.measurement.max_momentum_error_kg_mps > 0.1);
    }

    #[test]
    fn fixed_wall_stops_the_cuboid_without_particle_impulses() {
        let mut experiment = Experiment::with_rigid_walls(true);
        experiment.particles.clear();
        let body = &mut experiment.world.bodies[experiment.body];
        body.set_translation(Vec3::new(0.0, MIN.y + HALF.y + 0.01, 0.0), true);
        body.set_linvel(-Vec3::Y, true);
        let mass = body.mass();
        experiment.initial_momentum = -Vec3::Y * mass;

        for _ in 0..120 {
            experiment.step().unwrap();
        }
        let result = experiment.measurement();
        assert!(result.body_velocity_mps.length() < 0.01, "{result:?}");
        assert_eq!(result.particle_wall_impulse_kg_mps, Vec3::ZERO);
        assert!((result.rigid_wall_impulse_kg_mps - Vec3::Y * mass).length() < 0.02);
        assert!(result.max_momentum_error_kg_mps < 0.001, "{result:?}");
        assert!(result.max_body_wall_escape_m < 0.005, "{result:?}");
    }

    #[test]
    fn confined_coupling_preserves_the_wall_corrected_momentum_budget() {
        let mut coupled = Experiment::with_rigid_walls(true);
        let mut control = Experiment::with_rigid_walls(false);
        for step in 1..=2400 {
            coupled.step().unwrap();
            control.step().unwrap();
            if step == 240 {
                assert!(coupled.measurement().body_velocity_mps.y < -0.01);
            }
        }
        let result = coupled.measurement();
        assert!(result.contacts > 0, "{result:?}");
        assert!(result.rigid_wall_impulse_kg_mps.y > 0.1, "{result:?}");
        assert!(result.max_body_wall_escape_m < 0.005, "{result:?}");
        assert!(result.max_momentum_error_kg_mps < 0.001, "{result:?}");
        let result = control.measurement();
        assert_eq!(result.body_position_m, Vec3::ZERO);
        assert_eq!(result.body_velocity_mps, Vec3::ZERO);
        assert_eq!(result.rigid_wall_impulse_kg_mps, Vec3::ZERO);
        assert!(result.max_momentum_error_kg_mps > 0.1, "{result:?}");
    }

    #[test]
    fn reset_repeats_particle_and_body_trajectory() {
        let mut first = Experiment::new(true);
        for _ in 0..600 {
            first.step().unwrap();
        }
        let mut reset = Experiment::new(true);
        for _ in 0..600 {
            reset.step().unwrap();
        }
        assert_eq!(first.particles, reset.particles);
        assert_eq!(
            first.measurement.body_position_m,
            reset.measurement.body_position_m
        );
        assert_eq!(first.measurement.contacts, reset.measurement.contacts);
    }

    #[test]
    fn invalid_state_is_quarantined_until_reset() {
        let mut experiment = Experiment::new(true);
        experiment.particles[0].position.x = f32::NAN;
        assert!(experiment.step().is_err());
        experiment.particles[0].position.x = 0.0;
        assert!(experiment.step().is_err());
        assert!(Experiment::new(true).step().is_ok());
    }
}
