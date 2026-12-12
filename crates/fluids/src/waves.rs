//! Opt-in 2D wavemaker basin; buoyancy emerges from particle/body impulses.

use crate::{DT, Experiment, MASS, Particle, RADIUS, contact_face, contain, particle_forces};
use rapier3d::prelude::*;
use std::{fmt::Write as _, fs::OpenOptions, io::Write as _, path::Path};

pub const STEPS: usize = 2400;
pub const HALF: Vec3 = Vec3::new(0.30, 0.20, 0.10);
pub const MIN: Vec3 = Vec3::new(-2.4, -1.2, 0.0);
pub const MAX: Vec3 = Vec3::new(2.4, 1.5, 0.0);
pub const AMPLITUDE_M: f32 = 0.06;
pub const PERIOD_S: f32 = 2.0;
pub const DENSITIES_KG_M2: [f32; 3] = [1.04, 2.5, 8.33];
const NAMES: [&str; 3] = ["wood", "rubber", "iron"];
const GRAVITY: Vec3 = Vec3::new(0.0, -1.0, 0.0);

#[derive(Clone, Debug, PartialEq)]
pub struct BodyMeasurement {
    pub material: &'static str,
    pub density_kg_m2: f32,
    pub mass_kg: f32,
    pub position_m: Vec3,
    pub velocity_mps: Vec3,
    pub tail_y_range_m: Option<[f32; 2]>,
    pub surface_y_m: Option<f32>,
    pub contacts: usize,
    pub contact_impulse_kg_mps: Vec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    pub completed_steps: usize,
    pub particle_count: usize,
    pub bodies: [BodyMeasurement; 3],
    pub max_particle_escape_m: f32,
    pub max_body_escape_m: f32,
    pub first_escape_step: Option<usize>,
    pub max_penetration_m: f32,
    pub max_post_step_overlap_m: f32,
    pub max_speed_mps: f32,
    pub max_momentum_error_kg_mps: f32,
    pub wavemaker_particle_impulse_kg_mps: f64,
    pub wavemaker_body_impulse_kg_mps: f64,
}

pub struct Basin {
    world: PhysicsWorld,
    bodies: [RigidBodyHandle; 3],
    particles: Vec<Particle>,
    driven: bool,
    wall_impulse: [f64; 2],
    measurement: Measurement,
    failed: bool,
}

impl Basin {
    pub fn new(driven: bool) -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = GRAVITY;
        world.integration_parameters.dt = DT;
        let bodies = std::array::from_fn(|i| {
            world
                .insert(
                    RigidBodyBuilder::dynamic()
                        .translation(Vec3::new((i as f32 - 1.0) * 1.56, -0.45, 0.0))
                        .enabled_translations(true, true, false)
                        .lock_rotations()
                        .can_sleep(false),
                    ColliderBuilder::cuboid(HALF.x, HALF.y, HALF.z)
                        .density(DENSITIES_KG_M2[i] / (2.0 * HALF.z))
                        .friction(0.0),
                )
                .0
        });
        let particles: Vec<_> = (0..432)
            .map(|i| {
                Vec3::new(
                    (i % 36) as f32 * 0.13 - 2.275,
                    (i / 36) as f32 * 0.13 - 1.15,
                    0.0,
                )
            })
            .filter(|&position| {
                bodies.iter().all(|&body| {
                    let offset = position - world.bodies[body].translation();
                    offset.x.abs() >= HALF.x + RADIUS || offset.y.abs() >= HALF.y + RADIUS
                })
            })
            .map(|position| Particle {
                position,
                velocity: Vec3::ZERO,
            })
            .collect();
        let measurement = Measurement {
            completed_steps: 0,
            particle_count: particles.len(),
            bodies: std::array::from_fn(|i| BodyMeasurement {
                material: NAMES[i],
                density_kg_m2: DENSITIES_KG_M2[i],
                mass_kg: world.bodies[bodies[i]].mass(),
                position_m: world.bodies[bodies[i]].translation(),
                velocity_mps: Vec3::ZERO,
                tail_y_range_m: None,
                surface_y_m: None,
                contacts: 0,
                contact_impulse_kg_mps: Vec3::ZERO,
            }),
            max_particle_escape_m: 0.0,
            max_body_escape_m: 0.0,
            first_escape_step: None,
            max_penetration_m: 0.0,
            max_post_step_overlap_m: 0.0,
            max_speed_mps: 0.0,
            max_momentum_error_kg_mps: 0.0,
            wavemaker_particle_impulse_kg_mps: 0.0,
            wavemaker_body_impulse_kg_mps: 0.0,
        };
        Self {
            world,
            bodies,
            particles,
            driven,
            wall_impulse: [0.0; 2],
            measurement,
            failed: false,
        }
    }

    /// Left wall position and normal velocity at a solver step boundary.
    pub fn wall_state(&self) -> (f32, f32) {
        wall_state(self.driven, self.measurement.completed_steps)
    }

    pub fn step(&mut self) -> Result<(), String> {
        if self.failed {
            return Err("wavemaker basin is quarantined; construct a new basin to reset".into());
        }
        if let Err(error) = self.step_inner() {
            self.failed = true;
            return Err(error);
        }
        Ok(())
    }

    fn step_inner(&mut self) -> Result<(), String> {
        self.check_state()?;
        let next_step = self.measurement.completed_steps + 1;
        let (wall_x, wall_velocity) = wall_state(self.driven, next_step);
        let min = Vec3::new(wall_x, MIN.y, MIN.z);
        let (forces, _) = particle_forces(&self.particles);
        let body_positions = self.body_positions();
        for (particle, force) in self.particles.iter_mut().zip(forces) {
            particle.velocity += force * (DT / MASS) + GRAVITY * DT;
            particle.position += particle.velocity * DT;
            let on_left_wall = particle.position.x <= wall_x + RADIUS;
            let delta = contain(
                &mut particle.position,
                &mut particle.velocity,
                Vec3::splat(RADIUS),
                min,
                MAX,
                wall_velocity,
            );
            Experiment::record_wall_impulse(&mut self.wall_impulse, delta, MASS);
            if on_left_wall {
                self.measurement.wavemaker_particle_impulse_kg_mps +=
                    f64::from(delta.x) * f64::from(MASS);
            }
            for (i, &handle) in self.bodies.iter().enumerate() {
                let rigid = &mut self.world.bodies[handle];
                let offset = particle.position - rigid.translation();
                let overlap_x = HALF.x + RADIUS - offset.x.abs();
                let overlap_y = HALF.y + RADIUS - offset.y.abs();
                if overlap_x > 0.0 && overlap_y > 0.0 {
                    self.measurement.max_penetration_m = self
                        .measurement
                        .max_penetration_m
                        .max(overlap_x.min(overlap_y));
                }
                let others = [body_positions[(i + 1) % 3], body_positions[(i + 2) % 3]];
                if let Some((axis, face)) = contact_face(
                    particle.position,
                    rigid.translation(),
                    HALF,
                    min,
                    MAX,
                    &others,
                ) {
                    let mut normal = Vec3::ZERO;
                    normal[axis] = (face - particle.position[axis]).signum();
                    particle.position[axis] = face;
                    self.measurement.bodies[i].contacts += 1;
                    let speed = (particle.velocity - rigid.linvel()).dot(normal);
                    if speed < 0.0 {
                        let impulse = -speed / (1.0 / MASS + 1.0 / rigid.mass()) * normal;
                        particle.velocity += impulse / MASS;
                        rigid.apply_impulse(-impulse, true);
                        self.measurement.bodies[i].contact_impulse_kg_mps -= impulse;
                    }
                }
            }
        }
        self.world.step();
        self.check_state()?;
        for (i, &handle) in self.bodies.iter().enumerate() {
            let rigid = &mut self.world.bodies[handle];
            let mut position = rigid.translation();
            let mut velocity = rigid.linvel();
            let on_left_wall = position.x <= wall_x + HALF.x;
            let delta = contain(&mut position, &mut velocity, HALF, min, MAX, wall_velocity);
            Experiment::record_wall_impulse(&mut self.wall_impulse, delta, rigid.mass());
            if on_left_wall {
                self.measurement.wavemaker_body_impulse_kg_mps +=
                    f64::from(delta.x) * f64::from(rigid.mass());
            }
            if position != rigid.translation() {
                rigid.set_translation(position, true);
            }
            if velocity != rigid.linvel() {
                rigid.set_linvel(velocity, true);
            }
            let body = &mut self.measurement.bodies[i];
            body.position_m = position;
            body.velocity_mps = velocity;
            if next_step > STEPS - 240 {
                let range = body.tail_y_range_m.get_or_insert([position.y; 2]);
                range[0] = range[0].min(position.y);
                range[1] = range[1].max(position.y);
            }
            self.measurement.max_body_escape_m = self
                .measurement
                .max_body_escape_m
                .max(escape(position, HALF, min));
            self.measurement.max_speed_mps = self.measurement.max_speed_mps.max(velocity.length());
        }
        for particle in &self.particles {
            self.measurement.max_particle_escape_m = self
                .measurement
                .max_particle_escape_m
                .max(escape(particle.position, Vec3::splat(RADIUS), min));
            self.measurement.max_speed_mps = self
                .measurement
                .max_speed_mps
                .max(particle.velocity.length());
            for body in &self.measurement.bodies {
                let offset = particle.position - body.position_m;
                let overlap_x = HALF.x + RADIUS - offset.x.abs();
                let overlap_y = HALF.y + RADIUS - offset.y.abs();
                if overlap_x > 0.0 && overlap_y > 0.0 {
                    self.measurement.max_post_step_overlap_m = self
                        .measurement
                        .max_post_step_overlap_m
                        .max(overlap_x.min(overlap_y));
                }
            }
        }
        if self.measurement.first_escape_step.is_none()
            && (self.measurement.max_body_escape_m > 0.0
                || self.measurement.max_particle_escape_m > 0.0)
        {
            self.measurement.first_escape_step = Some(next_step);
        }
        let momentum: Vec3 = self
            .particles
            .iter()
            .map(|p| p.velocity * MASS)
            .chain(
                self.bodies
                    .iter()
                    .map(|&body| self.world.bodies[body].linvel() * self.world.bodies[body].mass()),
            )
            .sum();
        let mass = f64::from(MASS) * self.particles.len() as f64
            + self
                .bodies
                .iter()
                .map(|&body| f64::from(self.world.bodies[body].mass()))
                .sum::<f64>();
        let mut residual = momentum;
        for (axis, impulse) in self.wall_impulse.iter().enumerate() {
            residual[axis] = (f64::from(momentum[axis])
                - impulse
                - mass * f64::from(GRAVITY[axis]) * f64::from(DT) * next_step as f64)
                as f32;
        }
        self.measurement.max_momentum_error_kg_mps = self
            .measurement
            .max_momentum_error_kg_mps
            .max(residual.length());
        self.measurement.completed_steps = next_step;
        if next_step == STEPS {
            for i in 0..self.bodies.len() {
                self.measurement.bodies[i].surface_y_m = Some(self.local_surface(i)?);
            }
        }
        Ok(())
    }

    fn local_surface(&self, index: usize) -> Result<f32, String> {
        let x = self.measurement.bodies[index].position_m.x;
        let mut heights: Vec<_> = self
            .particles
            .iter()
            .filter(|p| {
                let dx = (p.position.x - x).abs();
                dx > HALF.x + RADIUS && dx < 0.65
            })
            .map(|p| p.position.y + RADIUS)
            .collect();
        if heights.is_empty() {
            return Err(format!("no lateral surface samples for {}", NAMES[index]));
        }
        heights.sort_by(f32::total_cmp);
        Ok(heights[heights.len() * 9 / 10])
    }

    fn check_state(&self) -> Result<(), String> {
        if !self.world.quarantine().is_empty()
            || self.bodies.iter().any(|&handle| {
                let body = &self.world.bodies[handle];
                !body.translation().is_finite()
                    || !body.linvel().is_finite()
                    || !body.angvel().is_finite()
                    || !body.rotation().is_finite()
                    || !body.mass().is_finite()
                    || body.mass() <= 0.0
            })
            || self
                .particles
                .iter()
                .any(|p| !p.position.is_finite() || !p.velocity.is_finite())
        {
            return Err("non-finite basin state or Rapier quarantine".into());
        }
        Ok(())
    }

    pub fn measurement(&self) -> &Measurement {
        &self.measurement
    }

    pub fn particle_positions(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.particles.iter().map(|p| p.position)
    }

    pub fn body_positions(&self) -> [Vec3; 3] {
        self.bodies
            .map(|handle| self.world.bodies[handle].translation())
    }
}

fn wall_state(driven: bool, step: usize) -> (f32, f32) {
    if !driven {
        return (MIN.x, 0.0);
    }
    let omega = std::f32::consts::TAU / PERIOD_S;
    let phase = omega * step as f32 * DT;
    (
        MIN.x + AMPLITUDE_M * (1.0 - phase.cos()),
        AMPLITUDE_M * omega * phase.sin(),
    )
}

fn escape(position: Vec3, half: Vec3, min: Vec3) -> f32 {
    (0..2).fold(0.0_f32, |maximum, axis| {
        maximum
            .max(min[axis] + half[axis] - position[axis])
            .max(position[axis] - (MAX[axis] - half[axis]))
    })
}

/// Runs a fresh basin and refuses to overwrite an existing trace.
pub fn export_trace(path: &Path, driven: bool) -> Result<Measurement, String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let (trace, measurement) = trace_json(driven)?;
    file.write_all(trace.as_bytes())
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(measurement)
}

fn trace_json(driven: bool) -> Result<(String, Measurement), String> {
    let mut basin = Basin::new(driven);
    let mut out = String::from(
        "{\"format\":\"flex-trace\",\"version\":1,\"name\":\"fluid-wavemaker\",\"frames\":[",
    );
    for frame in 0..=STEPS / 4 {
        if frame > 0 {
            for _ in 0..4 {
                basin.step()?;
            }
            out.push(',');
        }
        out.push_str("{\"boxes\":[");
        for (i, p) in basin.body_positions().into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            trace_box(
                &mut out,
                p,
                HALF,
                [
                    [0.65, 0.35, 0.12, 1.0],
                    [0.9, 0.2, 0.3, 1.0],
                    [0.5, 0.5, 0.55, 1.0],
                ][i],
            );
        }
        let (left, _) = basin.wall_state();
        let corners = [[left, MIN.y], [MAX.x, MIN.y], [MAX.x, MAX.y], [left, MAX.y]];
        // Particle crosses keep the recording below the player's 256-box frame limit.
        out.push_str("],\"lines\":[{\"color\":[0.3,0.75,1,1],\"segments\":[");
        for (i, p) in basin.particle_positions().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write!(
                out,
                "[{},{},0,{},{},0],[{},{},0,{},{},0]",
                p.x - RADIUS,
                p.y + 2.2,
                p.x + RADIUS,
                p.y + 2.2,
                p.x,
                p.y + 2.2 - RADIUS,
                p.x,
                p.y + 2.2 + RADIUS,
            )
            .expect("formatting into a String cannot fail");
        }
        out.push_str("]},{\"color\":[0.6,0.6,0.65,1],\"segments\":[");
        for i in 0..4 {
            if i > 0 {
                out.push(',');
            }
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            write!(
                out,
                "[{},{},-0.2,{},{},-0.2]",
                a[0],
                a[1] + 2.2,
                b[0],
                b[1] + 2.2
            )
            .expect("formatting into a String cannot fail");
        }
        out.push_str("]}]}");
    }
    out.push_str("]}\n");
    Ok((out, basin.measurement.clone()))
}

fn trace_box(out: &mut String, position: Vec3, half: Vec3, color: [f32; 4]) {
    write!(
        out,
        "{{\"center\":[{},{},{}],\"half_extents\":[{},{},{}],\"color\":[{},{},{},{}]}}",
        position.x,
        position.y + 2.2,
        position.z,
        half.x,
        half.y,
        half.z,
        color[0],
        color[1],
        color[2],
        color[3],
    )
    .expect("formatting into a String cannot fail");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_projection_avoids_neighboring_bodies() {
        let particle = Vec3::new(0.29, 0.0, 0.0);
        assert_eq!(
            contact_face(particle, Vec3::ZERO, HALF, MIN, MAX, &[]),
            Some((0, HALF.x + RADIUS))
        );
        assert_eq!(
            contact_face(
                particle,
                Vec3::ZERO,
                HALF,
                MIN,
                MAX,
                &[Vec3::new(0.6, 0.0, 0.0)],
            ),
            Some((1, HALF.y + RADIUS))
        );
    }

    #[test]
    fn moving_wall_sets_relative_normal_velocity_and_transfers_impulse() {
        let mut position = Vec3::new(MIN.x, 0.0, 0.0);
        let mut velocity = Vec3::new(-0.3, 0.4, 0.0);
        let delta = contain(
            &mut position,
            &mut velocity,
            Vec3::splat(RADIUS),
            MIN,
            MAX,
            0.2,
        );
        assert_eq!(position.x, MIN.x + RADIUS);
        assert_eq!(velocity, Vec3::new(0.2, 0.4, 0.0));
        assert!((MASS * delta.x - 0.05).abs() < 1.0e-7);

        let mut basin = Basin::new(true);
        let start = basin.world.bodies[basin.bodies[0]].translation();
        basin.particles = vec![Particle {
            position: start + Vec3::new(-HALF.x - RADIUS - 0.0001, 0.0, 0.0),
            velocity,
        }];
        basin.step().unwrap();
        let mass = basin.world.bodies[basin.bodies[0]].mass();
        let expected = MASS * velocity.x / (MASS + mass);
        assert!((basin.particles[0].velocity.x - expected).abs() < 1.0e-5);
        assert!((basin.measurement.bodies[0].velocity_mps.x - expected).abs() < 1.0e-5);
        assert!(
            (basin.measurement.bodies[0].contact_impulse_kg_mps.x - mass * expected).abs() < 1.0e-5
        );
        let momentum = MASS * basin.particles[0].velocity.x
            + mass * basin.measurement.bodies[0].velocity_mps.x;
        assert!((momentum - MASS * velocity.x).abs() < 1.0e-6);
        let retreat = contain(
            &mut position,
            &mut velocity,
            Vec3::splat(RADIUS),
            MIN,
            MAX,
            -0.2,
        );
        assert_eq!(retreat, Vec3::ZERO);
    }

    #[test]
    fn waves_reach_bodies_before_direct_wall_contact() {
        let mut wave = Basin::new(true);
        let mut control = Basin::new(false);
        for _ in 0..240 {
            wave.step().unwrap();
            control.step().unwrap();
        }
        let (wave, control) = (wave.measurement(), control.measurement());
        println!("early_wave={wave:#?} early_control={control:#?}");
        assert_eq!(wave.wavemaker_body_impulse_kg_mps, 0.0);
        assert_eq!(control.wavemaker_body_impulse_kg_mps, 0.0);
        assert!(
            (wave.wavemaker_particle_impulse_kg_mps - control.wavemaker_particle_impulse_kg_mps)
                .abs()
                > 0.001
        );
        assert!(
            wave.bodies
                .iter()
                .zip(&control.bodies)
                .any(|(wave, control)| {
                    (wave.contact_impulse_kg_mps - control.contact_impulse_kg_mps).length() > 0.001
                        && (wave.velocity_mps - control.velocity_mps).length() > 0.001
                })
        );
    }

    #[test]
    fn driven_and_stationary_basins_have_density_ordering_and_no_escape() {
        let mut results = Vec::new();
        for driven in [false, true] {
            let mut basin = Basin::new(driven);
            for _ in 0..STEPS {
                basin.step().unwrap();
            }
            let result = basin.measurement();
            println!("driven={driven} {result:#?}");
            assert_eq!(result.completed_steps, STEPS);
            assert_eq!(result.first_escape_step, None);
            assert_eq!(result.max_particle_escape_m, 0.0);
            assert_eq!(result.max_body_escape_m, 0.0);
            assert_eq!(result.wavemaker_body_impulse_kg_mps, 0.0);
            assert!(result.max_speed_mps < 10.0);
            assert!(result.max_penetration_m < 0.02);
            assert!(result.max_momentum_error_kg_mps < 0.001);
            let [wood, rubber, iron] = &result.bodies;
            assert!(wood.position_m.y > rubber.position_m.y + 0.05);
            assert!(rubber.position_m.y > iron.position_m.y + 0.05);
            assert!(wood.tail_y_range_m.unwrap()[0] > MIN.y + HALF.y + 0.3);
            assert!(
                (wood.position_m.y - HALF.y..wood.position_m.y + HALF.y)
                    .contains(&wood.surface_y_m.unwrap())
            );
            let rubber_range = rubber.tail_y_range_m.unwrap();
            assert!(rubber_range[1] - rubber_range[0] > 0.005);
            assert!(iron.tail_y_range_m.unwrap()[1] < MIN.y + HALF.y + 0.02);
            assert!(iron.position_m.y + HALF.y < iron.surface_y_m.unwrap());
            assert!(result.bodies.iter().all(|body| body.contacts > 0));
            results.push(result.clone());
        }
        assert!(results[1].wavemaker_particle_impulse_kg_mps > 0.01);
        assert!(
            (results[1].wavemaker_particle_impulse_kg_mps
                - results[0].wavemaker_particle_impulse_kg_mps)
                .abs()
                > 0.01
        );
        assert!(
            results[1]
                .bodies
                .iter()
                .zip(&results[0].bodies)
                .any(|(wave, control)| {
                    (wave.position_m - control.position_m).length() > 0.01
                        && (wave.contact_impulse_kg_mps - control.contact_impulse_kg_mps).length()
                            > 0.01
                })
        );
    }

    #[test]
    fn basin_repeats_and_quarantines_invalid_state() {
        let mut first = Basin::new(true);
        let mut repeat = Basin::new(true);
        for _ in 0..600 {
            first.step().unwrap();
            repeat.step().unwrap();
        }
        assert_eq!(first.particles, repeat.particles);
        assert_eq!(first.measurement(), repeat.measurement());
        assert_eq!(first.body_positions(), repeat.body_positions());
        first.particles[0].velocity.x = f32::NAN;
        assert!(first.step().is_err());
        first.particles[0].velocity.x = 0.0;
        assert!(first.step().is_err());
        assert!(Basin::new(true).step().is_ok());
    }

    #[test]
    fn trace_records_full_run_and_is_repeatable() {
        let (trace, result) = trace_json(true).unwrap();
        let (repeat, repeated_result) = trace_json(true).unwrap();
        assert_eq!(trace, repeat);
        assert_eq!(result, repeated_result);
        assert!(trace.starts_with("{\"format\":\"flex-trace\",\"version\":1,"));
        assert_eq!(trace.matches("\"boxes\":[").count(), 601);
        assert_eq!(trace.matches("\"center\":").count(), 601 * 3);
        assert_eq!(result.completed_steps, STEPS);
        assert!(!trace.contains("NaN"));
        assert!(!trace.contains("inf"));
    }

    #[test]
    fn trace_export_refuses_to_overwrite_existing_evidence() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "waves-existing-{}-{unique}.json",
                std::process::id()
            ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        file.write_all(b"previous evidence").unwrap();
        drop(file);
        assert!(export_trace(&path, true).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"previous evidence");
        std::fs::remove_file(path).unwrap();
    }
}
