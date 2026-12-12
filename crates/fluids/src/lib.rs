use rapier3d::prelude::*;

pub mod waves;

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

fn particle_forces(particles: &[Particle]) -> (Vec<Vec3>, Vec<f32>) {
    let kernel = |r2: f32| 4.0 / (std::f32::consts::PI * H.powi(8)) * (H * H - r2).max(0.0).powi(3);
    let mut density = vec![0.0; particles.len()];
    for (i, value) in density.iter_mut().enumerate() {
        for other in particles {
            *value += MASS * kernel((particles[i].position - other.position).length_squared());
        }
    }
    let mut forces = vec![Vec3::ZERO; particles.len()];
    for i in 0..particles.len() {
        for j in i + 1..particles.len() {
            let delta = particles[i].position - particles[j].position;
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
                    * (particles[j].velocity - particles[i].velocity)
                    * (1.0 - distance / H);
                let force = pressure_force + viscous_force;
                forces[i] += force;
                forces[j] -= force;
            }
        }
    }
    (forces, density)
}

fn contain(
    position: &mut Vec3,
    velocity: &mut Vec3,
    half: Vec3,
    min: Vec3,
    max: Vec3,
    left_velocity: f32,
) -> Vec3 {
    let before = *velocity;
    for axis in 0..2 {
        let low = min[axis] + half[axis];
        let high = max[axis] - half[axis];
        if position[axis] <= low {
            position[axis] = low;
            velocity[axis] = velocity[axis].max(if axis == 0 { left_velocity } else { 0.0 });
        } else if position[axis] >= high {
            position[axis] = high;
            velocity[axis] = velocity[axis].min(0.0);
        }
    }
    *velocity - before
}

fn contact_face(
    position: Vec3,
    body_position: Vec3,
    half: Vec3,
    min: Vec3,
    max: Vec3,
    other_bodies: &[Vec3],
) -> Option<(usize, f32)> {
    let expanded = half + Vec3::splat(RADIUS);
    let low = body_position - expanded;
    let high = body_position + expanded;
    if (0..2).any(|axis| position[axis] <= low[axis] || position[axis] >= high[axis]) {
        return None;
    }

    // Near a wall, ejecting through the closest face can put a particle outside the tank.
    [(1, high.y), (1, low.y), (0, high.x), (0, low.x)]
        .into_iter()
        .filter(|&(axis, face)| (min[axis] + RADIUS..=max[axis] - RADIUS).contains(&face))
        .filter(|&(axis, face)| {
            let mut candidate = position;
            candidate[axis] = face;
            other_bodies.iter().all(|&center| {
                let offset = candidate - center;
                offset.x.abs() >= expanded.x || offset.y.abs() >= expanded.y
            })
        })
        .min_by(|&(axis_a, face_a), &(axis_b, face_b)| {
            (face_a - position[axis_a])
                .abs()
                .total_cmp(&(face_b - position[axis_b]).abs())
        })
}

#[derive(Clone, Debug)]
pub struct Measurement {
    pub completed_steps: usize,
    pub contacts: usize,
    pub max_penetration_m: f32,
    pub max_post_step_overlap_m: f32,
    pub max_particle_wall_escape_m: f32,
    pub body_left_container_at_step: Option<usize>,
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
    initial_momentum: Vec3,
    wall_impulse: [f64; 2],
    measurement: Measurement,
    failed: bool,
}

impl Experiment {
    pub fn new(coupled: bool) -> Self {
        Self::with_body_mass(coupled, 2.0)
    }

    fn with_body_mass(coupled: bool, body_mass: f32) -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = Vec3::ZERO;
        world.integration_parameters.dt = DT;
        let (body, _) = world.insert(
            RigidBodyBuilder::dynamic()
                .enabled_translations(true, true, false)
                .lock_rotations()
                .can_sleep(false),
            ColliderBuilder::cuboid(HALF.x, HALF.y, HALF.z)
                .density(body_mass / (8.0 * HALF.x * HALF.y * HALF.z)),
        );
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
            initial_momentum,
            wall_impulse: [0.0; 2],
            measurement: Measurement {
                completed_steps: 0,
                contacts: 0,
                max_penetration_m: 0.0,
                max_post_step_overlap_m: 0.0,
                max_particle_wall_escape_m: 0.0,
                body_left_container_at_step: None,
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
        let (forces, density) = particle_forces(&self.particles);
        for value in density {
            self.measurement.min_density_kg_m2 = self.measurement.min_density_kg_m2.min(value);
            self.measurement.max_density_kg_m2 = self.measurement.max_density_kg_m2.max(value);
        }

        let gravity = self.world.gravity;
        for (particle, force) in self.particles.iter_mut().zip(forces) {
            particle.velocity += force * (DT / MASS) + gravity * DT;
            particle.position += particle.velocity * DT;
            let wall_delta = Self::contain(
                &mut particle.position,
                &mut particle.velocity,
                Vec3::splat(RADIUS),
            );
            Self::record_wall_impulse(&mut self.wall_impulse, wall_delta, MASS);

            let rigid = &mut self.world.bodies[self.body];
            if let Some((axis, face)) = Self::contact_face(particle.position, rigid.translation()) {
                let displacement = face - particle.position[axis];
                let mut normal = Vec3::ZERO;
                normal[axis] = displacement.signum();
                let offset = particle.position - rigid.translation();
                let penetration =
                    (HALF.x + RADIUS - offset.x.abs()).min(HALF.y + RADIUS - offset.y.abs());
                self.measurement.contacts += 1;
                self.measurement.max_penetration_m =
                    self.measurement.max_penetration_m.max(penetration);
                particle.position[axis] = face;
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

        self.world.step();
        self.check_state()?;
        let rigid = &mut self.world.bodies[self.body];
        let mut body_position = rigid.translation();
        let mut body_velocity = rigid.linvel();
        let wall_delta = Self::contain(&mut body_position, &mut body_velocity, HALF);
        Self::record_wall_impulse(&mut self.wall_impulse, wall_delta, rigid.mass());
        if body_position != rigid.translation() {
            rigid.set_translation(body_position, true);
        }
        if body_velocity != rigid.linvel() {
            rigid.set_linvel(body_velocity, true);
        }
        self.measurement.completed_steps += 1;
        if self.measurement.body_left_container_at_step.is_none()
            && (0..2).any(|axis| {
                body_position[axis] < MIN[axis] + HALF[axis]
                    || body_position[axis] > MAX[axis] - HALF[axis]
            })
        {
            self.measurement.body_left_container_at_step = Some(self.measurement.completed_steps);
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
            + rigid.linvel() * rigid.mass();
        let mut residual = momentum - self.initial_momentum;
        let gravity_factor = f64::from(DT)
            * self.measurement.completed_steps as f64
            * (f64::from(MASS) * n as f64 + f64::from(rigid.mass()));
        for (axis, wall_impulse) in self.wall_impulse.iter().enumerate() {
            residual[axis] = (f64::from(residual[axis])
                - wall_impulse
                - f64::from(gravity[axis]) * gravity_factor) as f32;
        }
        self.measurement.max_momentum_error_kg_mps = self
            .measurement
            .max_momentum_error_kg_mps
            .max(residual.length());
        self.measurement.max_speed_mps = self.particles.iter().map(|p| p.velocity.length()).fold(
            self.measurement.max_speed_mps.max(rigid.linvel().length()),
            f32::max,
        );
        self.measurement.body_position_m = rigid.translation();
        self.measurement.body_velocity_mps = rigid.linvel();
        Ok(())
    }

    fn contain(position: &mut Vec3, velocity: &mut Vec3, half: Vec3) -> Vec3 {
        contain(position, velocity, half, MIN, MAX, 0.0)
    }

    fn record_wall_impulse(total: &mut [f64; 2], delta: Vec3, mass: f32) {
        for (axis, impulse) in total.iter_mut().enumerate() {
            *impulse += f64::from(delta[axis]) * f64::from(mass);
        }
    }

    fn contact_face(position: Vec3, body_position: Vec3) -> Option<(usize, f32)> {
        contact_face(position, body_position, HALF, MIN, MAX, &[])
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
    fn coupled_impact_stays_inside_container_for_2400_steps() {
        let mut run = Experiment::new(true);
        for _ in 0..2400 {
            run.step().unwrap();
        }
        let result = run.measurement();
        println!("{result:?}");
        assert_eq!(result.completed_steps, 2400);
        assert_eq!(result.body_left_container_at_step, None);
        assert_eq!(result.max_particle_wall_escape_m, 0.0);
        assert_eq!(result.body_position_m.y, MIN.y + HALF.y);
        assert_eq!(result.body_velocity_mps.y, 0.0);
        assert!(result.max_momentum_error_kg_mps < 0.001);
    }

    #[test]
    fn particle_contact_at_floor_uses_an_interior_face() {
        let mut run = Experiment::new(true);
        let floor = MIN.y + RADIUS;
        run.world.bodies[run.body].set_translation(Vec3::new(0.0, MIN.y + HALF.y, 0.0), true);
        run.particles = vec![Particle {
            position: Vec3::new(0.0, floor, 0.0),
            velocity: Vec3::NEG_X,
        }];
        run.initial_momentum = Vec3::NEG_X * MASS;
        run.step().unwrap();
        assert_eq!(run.measurement.contacts, 1);
        assert_eq!(run.measurement.max_particle_wall_escape_m, 0.0);
        assert!(run.particles[0].position.x.abs() >= HALF.x + RADIUS);
        assert_eq!(run.measurement.max_post_step_overlap_m, 0.0);
        assert!(run.measurement.max_momentum_error_kg_mps < 1.0e-5);
    }

    #[test]
    fn lighter_cuboid_floats_while_denser_cuboid_sinks() {
        const START_Y: f32 = -0.45;
        let start = Vec3::new(0.0, START_Y, 0.0);
        let results = [0.25, 2.0].map(|mass| {
            let mut run = Experiment::with_body_mass(true, mass);
            run.world.gravity = Vec3::new(0.0, -1.0, 0.0);
            run.world.bodies[run.body].set_translation(start, true);
            run.particles = (0..216)
                .map(|i| {
                    Vec3::new(
                        (i % 18) as f32 * 0.13 - 1.105,
                        (i / 18) as f32 * 0.13 - 1.15,
                        0.0,
                    )
                })
                .filter(|&position| {
                    position.x.abs() >= HALF.x + RADIUS
                        || (position.y - START_Y).abs() >= HALF.y + RADIUS
                })
                .map(|position| Particle {
                    position,
                    velocity: Vec3::ZERO,
                })
                .collect();
            run.initial_momentum = Vec3::ZERO;
            let mut tail_low = f32::INFINITY;
            let mut tail_high = f32::NEG_INFINITY;
            for step in 1..=2400 {
                run.step().unwrap();
                if step > 2160 {
                    let y = run.measurement.body_position_m.y;
                    tail_low = tail_low.min(y);
                    tail_high = tail_high.max(y);
                }
            }
            let result = run.measurement();
            let mut side_heights: Vec<_> = run
                .particles
                .iter()
                .filter(|p| (p.position.x - result.body_position_m.x).abs() > HALF.x + RADIUS)
                .map(|p| p.position.y + RADIUS)
                .collect();
            side_heights.sort_by(f32::total_cmp);
            let surface = side_heights[side_heights.len() * 9 / 10];
            println!(
                "mass={mass} particles={} tail_y=[{tail_low}, {tail_high}] surface={surface} {result:?}",
                run.particles.len()
            );
            assert_eq!(result.body_left_container_at_step, None);
            assert_eq!(result.max_particle_wall_escape_m, 0.0);
            assert!(result.contacts > 0);
            assert!(result.max_momentum_error_kg_mps < 0.001);
            (tail_low, tail_high, result.body_position_m.y, surface)
        });
        assert!(results[0].0 > MIN.y + HALF.y + 0.4);
        assert!(results[1].1 < MIN.y + HALF.y + 0.02);
        let (_, _, light_y, light_surface) = results[0];
        let (_, _, dense_y, dense_surface) = results[1];
        assert!((light_y - HALF.y..light_y + HALF.y).contains(&light_surface));
        assert!(dense_y + HALF.y < dense_surface);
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
