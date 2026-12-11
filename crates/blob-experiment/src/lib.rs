//! Opt-in elastic particle character and weakly compressible SPH melt.
//! Rapier owns every particle pose, velocity, contact and integration step.

use rapier3d::prelude::*;

pub const DT: f32 = 1.0 / 240.0;
pub const RADIUS: f32 = 0.10;
const SPACING: f32 = 0.22;
const MASS: f32 = 0.05;
const H: f32 = 0.50;
const REST_DENSITY: f32 = MASS / (0.866_025_4 * SPACING * SPACING);

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub move_x: f32,
    pub jump: bool,
    pub melt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Elastic,
    Liquid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct Measurement {
    pub center: [f32; 3],
    pub width: f32,
    pub height: f32,
    pub max_speed: f32,
    pub penetration: f32,
    pub z_drift: f32,
    pub contacts: usize,
}

pub struct PhysicalBlob {
    world: PhysicsWorld,
    bodies: Vec<RigidBodyHandle>,
    colliders: Vec<ColliderHandle>,
    bonds: Vec<(usize, usize, ImpulseJointHandle)>,
    phase: Phase,
    steps: u64,
    jump_held: bool,
    fault: Option<String>,
}

impl PhysicalBlob {
    pub fn new() -> Self {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = DT;
        world.insert(
            RigidBodyBuilder::fixed().translation(Vector::new(0.0, -0.5, 0.0)),
            ColliderBuilder::cuboid(12.0, 0.5, 1.0)
                .collision_groups(InteractionGroups::new(
                    Group::GROUP_2,
                    Group::ALL,
                    InteractionTestMode::And,
                ))
                .friction(0.45),
        );
        let mut bodies = Vec::new();
        let mut colliders = Vec::new();
        for row in -2_i32..=2 {
            for col in -2_i32..=2 {
                if col.abs().max(row.abs()).max((col + row).abs()) > 2 {
                    continue;
                }
                let center = Vector::new(
                    (col as f32 + row as f32 * 0.5) * SPACING,
                    1.5 + row as f32 * SPACING * 0.866_025_4,
                    0.0,
                );
                let (body, collider) = world.insert(
                    RigidBodyBuilder::dynamic()
                        .translation(center)
                        .locked_axes(LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED)
                        .ccd_enabled(true)
                        .can_sleep(false),
                    ColliderBuilder::ball(RADIUS)
                        .mass(MASS)
                        .friction(0.45)
                        .restitution(0.0),
                );
                bodies.push(body);
                colliders.push(collider);
            }
        }
        let mut bonds = Vec::new();
        for i in 0..bodies.len() {
            for j in i + 1..bodies.len() {
                let rest = (world.bodies[bodies[i]].translation()
                    - world.bodies[bodies[j]].translation())
                .length();
                if rest <= SPACING * 2.01 {
                    let joint = SpringJointBuilder::new(rest, 80.0, 2.5).contacts_enabled(true);
                    let handle = world
                        .impulse_joints
                        .insert(bodies[i], bodies[j], joint, true);
                    bonds.push((i, j, handle));
                }
            }
        }
        Self {
            world,
            bodies,
            colliders,
            bonds,
            phase: Phase::Elastic,
            steps: 0,
            jump_held: false,
            fault: None,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn steps(&self) -> u64 {
        self.steps
    }

    pub fn particles(&self) -> Vec<Particle> {
        self.bodies
            .iter()
            .map(|&id| {
                let body = &self.world.bodies[id];
                Particle {
                    position: body.translation().to_array(),
                    velocity: body.linvel().to_array(),
                }
            })
            .collect()
    }

    pub fn bonds(&self) -> Vec<(usize, usize)> {
        self.bonds.iter().map(|&(i, j, _)| (i, j)).collect()
    }

    pub fn step(&mut self, input: Input) -> Result<(), String> {
        if let Some(error) = &self.fault {
            return Err(error.clone());
        }
        if !input.move_x.is_finite() || input.move_x.abs() > 1.0 {
            return Err("move_x must be finite and in -1..=1".into());
        }
        if input.melt && self.phase == Phase::Elastic {
            self.liquefy();
        }
        let supported = self.supported();
        let jump = input.jump && !self.jump_held && supported && self.phase == Phase::Elastic;
        self.jump_held = input.jump;
        for &id in &self.bodies {
            let body = &mut self.world.bodies[id];
            // External forces persist in Rapier; replace the controller force each tick.
            body.reset_forces(true);
            let target = input.move_x * 2.5;
            let acceleration = ((target - body.linvel().x) * 6.0).clamp(-18.0, 18.0);
            if self.phase == Phase::Elastic {
                body.add_force(Vector::X * MASS * acceleration, true);
            }
            if jump {
                body.apply_impulse(Vector::Y * MASS * 4.0, true);
            }
        }
        if self.phase == Phase::Liquid {
            self.apply_fluid_forces();
        }
        self.world.step();
        self.steps += 1;
        let measure = self.measurement();
        if !self.world.quarantine().is_empty()
            || self.particles().iter().any(|particle| {
                particle
                    .position
                    .iter()
                    .chain(&particle.velocity)
                    .any(|value| !value.is_finite())
            })
            || measure.max_speed > 20.0
        {
            let error = format!("physical blob fault at tick {}: {measure:?}", self.steps);
            self.fault = Some(error.clone());
            return Err(error);
        }
        Ok(())
    }

    fn liquefy(&mut self) {
        for (_, _, handle) in self.bonds.drain(..) {
            self.world.impulse_joints.remove(handle, true);
        }
        for &collider in &self.colliders {
            self.world.colliders[collider].set_friction(0.08);
            self.world.colliders[collider].set_friction_combine_rule(CoefficientCombineRule::Min);
            self.world.colliders[collider].set_collision_groups(InteractionGroups::new(
                Group::GROUP_1,
                Group::GROUP_2,
                InteractionTestMode::And,
            ));
        }
        self.phase = Phase::Liquid;
    }

    fn support_contacts(&self) -> usize {
        self.colliders
            .iter()
            .map(|&collider| {
                self.world
                    .contact_pairs_with(collider)
                    .filter(|pair| {
                        let other = if pair.collider1 == collider {
                            pair.collider2
                        } else {
                            pair.collider1
                        };
                        !self.colliders.contains(&other) && pair.has_any_active_contact()
                    })
                    .count()
            })
            .sum()
    }

    fn supported(&self) -> bool {
        self.support_contacts() > 0
    }

    fn apply_fluid_forces(&mut self) {
        let particles = self.particles();
        let positions: Vec<_> = particles
            .iter()
            .map(|p| Vector::from_array(p.position))
            .collect();
        let kernel =
            |r2: f32| 4.0 / (std::f32::consts::PI * H.powi(8)) * (H * H - r2).max(0.0).powi(3);
        let density: Vec<f32> = positions
            .iter()
            .map(|p| {
                positions
                    .iter()
                    .map(|q| MASS * kernel((*p - *q).length_squared()))
                    .sum()
            })
            .collect();
        let mut forces = vec![Vector::ZERO; particles.len()];
        for i in 0..particles.len() {
            for j in i + 1..particles.len() {
                let delta = positions[i] - positions[j];
                let distance = delta.length();
                if !(1.0e-6..H).contains(&distance) {
                    continue;
                }
                let pressure_i = 2.0 * (density[i] - REST_DENSITY).max(0.0);
                let pressure_j = 2.0 * (density[j] - REST_DENSITY).max(0.0);
                let gradient = -30.0 / (std::f32::consts::PI * H.powi(5)) * (H - distance).powi(2);
                let pressure = -MASS
                    * MASS
                    * (pressure_i / density[i].powi(2) + pressure_j / density[j].powi(2))
                    * gradient
                    * delta
                    / distance;
                let viscosity = 0.15
                    * (Vector::from_array(particles[j].velocity)
                        - Vector::from_array(particles[i].velocity))
                    * (1.0 - distance / H);
                forces[i] += pressure + viscosity;
                forces[j] -= pressure + viscosity;
            }
        }
        for (&id, force) in self.bodies.iter().zip(forces) {
            self.world.bodies[id].add_force(force, true);
        }
    }

    pub fn measurement(&self) -> Measurement {
        let mut min = Vector::splat(f32::INFINITY);
        let mut max = Vector::splat(f32::NEG_INFINITY);
        let mut center = Vector::ZERO;
        let mut speed: f32 = 0.0;
        let mut z: f32 = 0.0;
        for &id in &self.bodies {
            let body = &self.world.bodies[id];
            min = min.min(body.translation());
            max = max.max(body.translation());
            center += body.translation() / self.bodies.len() as f32;
            speed = speed.max(body.linvel().length());
            z = z.max(body.translation().z.abs());
        }
        Measurement {
            center: center.to_array(),
            width: max.x - min.x + 2.0 * RADIUS,
            height: max.y - min.y + 2.0 * RADIUS,
            max_speed: speed,
            penetration: (RADIUS - min.y).max(0.0),
            z_drift: z,
            contacts: self.support_contacts(),
        }
    }
}

impl Default for PhysicalBlob {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_deforms_settles_and_melts_without_pose_overrides() {
        let mut blob = PhysicalBlob::new();
        let initial_height = blob.measurement().height;
        let mut penetration: f32 = 0.0;
        let mut speed: f32 = 0.0;
        let mut min_height = initial_height;
        for _ in 0..1440 {
            blob.step(Input::default()).unwrap();
            let m = blob.measurement();
            penetration = penetration.max(m.penetration);
            speed = speed.max(m.max_speed);
            min_height = min_height.min(m.height);
            assert!(m.z_drift <= 0.001);
        }
        let elastic = blob.measurement();
        println!(
            "elastic={elastic:?} min_height={min_height} penetration={penetration} speed={speed}"
        );
        assert!(penetration <= 0.005);
        assert!(min_height < initial_height * 0.95);
        assert!(elastic.max_speed < 0.05);
        assert!(elastic.contacts > 0);
        for _ in 0..1440 {
            blob.step(Input {
                melt: true,
                ..Default::default()
            })
            .unwrap();
            let m = blob.measurement();
            penetration = penetration.max(m.penetration);
            speed = speed.max(m.max_speed);
            assert!(m.z_drift <= 0.001);
        }
        let liquid = blob.measurement();
        println!("liquid={liquid:?} full_penetration={penetration} full_speed={speed}");
        assert_eq!(blob.phase(), Phase::Liquid);
        assert!(blob.bonds().is_empty());
        assert!(liquid.width > elastic.width * 1.4);
        assert!(liquid.height < elastic.height * 0.7);
        assert!(liquid.penetration <= 0.005);
        assert!(penetration <= 0.005);
        assert!(liquid.max_speed < 0.05);
    }

    #[test]
    fn deformation_depends_on_floor_contacts_not_elapsed_time() {
        let mut supported = PhysicalBlob::new();
        let mut falling = PhysicalBlob::new();
        let floor = falling
            .world
            .colliders
            .iter()
            .find_map(|(id, _)| (!falling.colliders.contains(&id)).then_some(id))
            .unwrap();
        falling.world.colliders[floor].set_enabled(false);
        let initial_height = falling.measurement().height;
        let mut min_height = initial_height;
        for _ in 0..140 {
            supported.step(Input::default()).unwrap();
            falling.step(Input::default()).unwrap();
            min_height = min_height.min(supported.measurement().height);
        }
        println!(
            "floor={:?} no_floor={:?}",
            supported.measurement(),
            falling.measurement()
        );
        assert!(min_height < initial_height * 0.95);
        assert!((falling.measurement().height - initial_height).abs() < 0.001);
        assert!(supported.measurement().center[1] > falling.measurement().center[1] + 0.4);
        assert!(!falling.supported());
    }

    #[test]
    fn force_control_stops_and_jump_needs_new_grounded_press() {
        let mut blob = PhysicalBlob::new();
        for _ in 0..480 {
            blob.step(Input::default()).unwrap();
        }
        let start = blob.measurement().center;
        for _ in 0..240 {
            blob.step(Input {
                move_x: 1.0,
                ..Default::default()
            })
            .unwrap();
        }
        assert!(blob.measurement().center[0] > start[0] + 0.7);
        for _ in 0..480 {
            blob.step(Input::default()).unwrap();
        }
        let rest = blob.measurement();
        assert!(rest.max_speed < 0.05, "{rest:?}");
        let mut apex = rest.center[1];
        for _ in 0..480 {
            blob.step(Input {
                jump: true,
                ..Default::default()
            })
            .unwrap();
            apex = apex.max(blob.measurement().center[1]);
        }
        let landed = blob.measurement();
        println!(
            "displacement={} jump_gain={} landed={landed:?}",
            rest.center[0] - start[0],
            apex - rest.center[1]
        );
        assert!(apex > rest.center[1] + 0.5);
        assert!((landed.center[1] - rest.center[1]).abs() < 0.02);
        assert!(
            landed.max_speed < 0.05,
            "holding jump must not auto-jump on landing"
        );
    }

    #[test]
    fn melt_preserves_particle_state_and_reset_repeats_the_same_route() {
        let mut a = PhysicalBlob::new();
        let mut b = PhysicalBlob::new();
        for tick in 0..600 {
            let input = Input {
                move_x: if (120..240).contains(&tick) { 0.6 } else { 0.0 },
                jump: (300..324).contains(&tick),
                melt: tick >= 400,
            };
            if tick == 400 {
                let before = a.particles();
                a.liquefy();
                assert_eq!(a.particles(), before);
            }
            a.step(input).unwrap();
            b.step(input).unwrap();
            assert_eq!(a.particles(), b.particles(), "tick={tick}");
        }
        a = PhysicalBlob::new();
        assert_eq!(a.particles(), PhysicalBlob::new().particles());
        let before = a.particles();
        assert!(
            a.step(Input {
                move_x: f32::NAN,
                ..Default::default()
            })
            .is_err()
        );
        assert_eq!(a.particles(), before);
    }

    #[test]
    fn fluid_internal_forces_preserve_linear_momentum() {
        let mut blob = PhysicalBlob::new();
        blob.world.gravity = Vector::ZERO;
        blob.liquefy();
        for &id in &blob.bodies {
            blob.world.bodies[id].apply_impulse(Vector::X * MASS * 0.7, true);
        }
        let start = blob.measurement().center;
        for _ in 0..120 {
            blob.step(Input::default()).unwrap();
        }
        let momentum = blob.particles().iter().fold(Vector::ZERO, |sum, particle| {
            sum + MASS * Vector::from_array(particle.velocity)
        });
        assert!(
            (momentum.x - MASS * 19.0 * 0.7).abs() < 1.0e-5,
            "{momentum:?}"
        );
        assert!(momentum.y.abs() < 1.0e-5);
        assert!((blob.measurement().center[0] - start[0] - 0.35).abs() < 1.0e-4);
        assert_eq!(blob.measurement().contacts, 0);
    }
}
