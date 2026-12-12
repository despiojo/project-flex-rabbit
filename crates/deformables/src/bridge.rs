//! Suspended rigid planks connected by two rows of implicit spring links.
use crate::check_state;
use rapier3d::prelude::*;

pub const BRIDGE_DT: f32 = 1.0 / 120.0;
pub const SETTLE_STEPS: usize = 360;
pub const LOAD_STEPS: usize = 1800;
pub const LIGHT_MASS: f32 = 1.0;
pub const HEAVY_MASS: f32 = 25.0;
pub const BREAK_TENSION: f32 = 65.0;
pub const PLANK_HALF: Vector = Vector::new(0.35, 0.1, 0.9);
pub const SPHERE_RADIUS: f32 = 0.3;
pub const DRIVE_TORQUE_PER_KG: f32 = 0.3;
const DECK_Y: f32 = 3.0;
const STIFFNESS: f32 = 2000.0;
const DAMPING: f32 = 8.0;
const REST_LENGTH: f32 = 0.02;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub mass: f32,
    pub break_tension: Option<f32>,
    pub drive: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BreakEvent {
    pub tick: usize,
    pub link: usize,
    pub tension_n: f32,
    pub deck_contact: bool,
}

pub struct Link {
    pub bodies: [RigidBodyHandle; 2],
    pub anchors: [Vector; 2],
    pub intact: bool,
    pub tension_n: f32,
    pub joint: Option<ImpulseJointHandle>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measurement {
    pub unloaded_sag_m: f32,
    pub settling_peak_tension_n: f32,
    pub loaded_sag_m: f32,
    pub contact_sag_m: f32,
    pub peak_tension_n: f32,
    pub contact_ticks: usize,
    pub crossed: bool,
    pub sphere_max_x_m: f32,
    pub crossing_tick: Option<usize>,
    pub max_speed_mps: f32,
    pub broken_separation_m: f32,
    pub remaining_links: usize,
    pub events: Vec<BreakEvent>,
}

pub struct Bridge {
    pub world: PhysicsWorld,
    /// Includes the two fixed end planks.
    pub planks: Vec<RigidBodyHandle>,
    pub sphere: RigidBodyHandle,
    pub links: Vec<Link>,
    pub tick: usize,
    pub measurement: Measurement,
    config: Config,
    plank_colliders: Vec<ColliderHandle>,
    sphere_collider: ColliderHandle,
}

impl Bridge {
    pub fn new(config: Config) -> Result<Self, String> {
        if !config.mass.is_finite() || config.mass <= 0.0 {
            return Err("bridge load mass must be finite and positive".into());
        }
        if config
            .break_tension
            .is_some_and(|t| !t.is_finite() || t <= 0.0)
        {
            return Err("bridge break tension must be finite and positive".into());
        }
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = BRIDGE_DT;
        world.insert_collider(
            ColliderBuilder::cuboid(30.0, 0.2, 5.0).translation(Vector::new(0.0, -2.2, 0.0)),
            None,
        );
        let mut planks = Vec::new();
        let mut plank_colliders = Vec::new();
        for i in 0..13 {
            let fixed = i == 0 || i == 12;
            let builder = if fixed {
                RigidBodyBuilder::fixed()
            } else {
                RigidBodyBuilder::dynamic()
            };
            let (body, collider) = world.insert(
                builder
                    .translation(Vector::new((i as f32 - 6.0) * 0.8, DECK_Y, 0.0))
                    .can_sleep(false)
                    .linear_damping(0.2)
                    .angular_damping(0.5),
                ColliderBuilder::cuboid(PLANK_HALF.x, PLANK_HALF.y, PLANK_HALF.z)
                    .mass(1.0)
                    .friction(0.8),
            );
            planks.push(body);
            plank_colliders.push(collider);
        }
        let mut links = Vec::new();
        for pair in planks.windows(2) {
            for z in [-0.8, 0.8] {
                let anchors = [
                    Vector::new(PLANK_HALF.x, 0.0, z),
                    Vector::new(-PLANK_HALF.x, 0.0, z),
                ];
                let joint = world.insert_impulse_joint(
                    pair[0],
                    pair[1],
                    SpringJointBuilder::new(REST_LENGTH, STIFFNESS, DAMPING)
                        .local_anchor1(anchors[0])
                        .local_anchor2(anchors[1])
                        .contacts_enabled(true),
                );
                links.push(Link {
                    bodies: [pair[0], pair[1]],
                    anchors,
                    intact: true,
                    tension_n: 0.0,
                    joint: Some(joint),
                });
            }
        }
        let (sphere, sphere_collider) = world.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(-4.8, DECK_Y + 0.41, 0.0))
                .can_sleep(false)
                .linear_damping(0.1)
                .ccd_enabled(true),
            ColliderBuilder::ball(SPHERE_RADIUS)
                .mass(config.mass)
                .friction(0.8)
                .restitution(0.0),
        );
        let measurement = Measurement {
            remaining_links: links.len(),
            sphere_max_x_m: world.bodies[sphere].translation().x,
            ..Measurement::default()
        };
        Ok(Self {
            world,
            planks,
            sphere,
            links,
            tick: 0,
            measurement,
            config,
            plank_colliders,
            sphere_collider,
        })
    }

    /// Rebuilds bodies, contacts, forces, topology and counters, not just transforms.
    pub fn reset(&mut self) -> Result<(), String> {
        *self = Self::new(self.config)?;
        Ok(())
    }

    pub fn endpoints(&self, link: &Link) -> [Vector; 2] {
        std::array::from_fn(|i| *self.world.bodies[link.bodies[i]].position() * link.anchors[i])
    }

    pub fn step(&mut self) -> Result<(), String> {
        check_state(&self.world)?;
        for (_, body) in self.world.bodies.iter_mut() {
            body.reset_forces(false);
            body.reset_torques(false);
        }
        let sphere_position = self.world.bodies[self.sphere].translation();
        if self.config.drive
            && self.tick >= SETTLE_STEPS
            && sphere_position.x < 5.1
            && sphere_position.y > -1.3
        {
            self.world.bodies[self.sphere].add_torque(
                Vector::new(0.0, 0.0, -DRIVE_TORQUE_PER_KG * self.config.mass),
                true,
            );
        }
        self.world.step();
        self.tick += 1;
        check_state(&self.world)?;
        let deck_contact = self.deck_contact();
        // Solver writeback is complete: removing one joint cannot change another's impulse.
        for (index, link) in self.links.iter_mut().enumerate() {
            if let Some(handle) = link.joint {
                let impulse = self
                    .world
                    .impulse_joints
                    .get(handle)
                    .ok_or("bridge joint unexpectedly missing")?
                    .data
                    .motors[0]
                    .impulse;
                if !impulse.is_finite() {
                    return Err(format!("non-finite bridge spring impulse at link {index}"));
                }
                // Positive coupled-axis impulse pulls the anchors together; ignore compression.
                let tension = impulse.max(0.0) / BRIDGE_DT;
                if !tension.is_finite() {
                    return Err(format!("non-finite bridge tension at link {index}"));
                }
                link.tension_n = tension;
                if self.tick > SETTLE_STEPS {
                    self.measurement.peak_tension_n = self.measurement.peak_tension_n.max(tension);
                } else {
                    self.measurement.settling_peak_tension_n =
                        self.measurement.settling_peak_tension_n.max(tension);
                }
                if self.config.break_tension.is_some_and(|t| tension > t) {
                    self.world
                        .remove_impulse_joint(handle)
                        .ok_or("failed to remove bridge joint")?;
                    link.joint = None;
                    link.intact = false;
                    self.measurement.events.push(BreakEvent {
                        tick: self.tick,
                        link: index,
                        tension_n: tension,
                        deck_contact,
                    });
                }
            }
        }
        let sag = self.planks[1..12]
            .iter()
            .map(|&p| DECK_Y - self.world.bodies[p].translation().y)
            .fold(0.0, f32::max);
        if self.tick == SETTLE_STEPS {
            self.measurement.unloaded_sag_m = sag;
        }
        if self.tick > SETTLE_STEPS {
            self.measurement.loaded_sag_m = self.measurement.loaded_sag_m.max(sag);
            let contact = self.deck_contact();
            self.measurement.contact_ticks += usize::from(contact);
            if contact {
                self.measurement.contact_sag_m = self.measurement.contact_sag_m.max(sag);
            }
            let x = self.world.bodies[self.sphere].translation().x;
            self.measurement.sphere_max_x_m = self.measurement.sphere_max_x_m.max(x);
            self.measurement.crossed |=
                x > 5.1 && self.world.bodies[self.sphere].translation().y > 2.6;
            if self.measurement.crossed && self.measurement.crossing_tick.is_none() {
                self.measurement.crossing_tick = Some(self.tick);
            }
        }
        for (_, body) in self.world.bodies.iter() {
            self.measurement.max_speed_mps =
                self.measurement.max_speed_mps.max(body.linvel().length());
        }
        for link in &self.links {
            if !link.intact {
                let [a, b] = self.endpoints(link);
                self.measurement.broken_separation_m =
                    self.measurement.broken_separation_m.max(a.distance(b));
            }
        }
        self.measurement.remaining_links = self.links.iter().filter(|l| l.intact).count();
        Ok(())
    }

    fn deck_contact(&self) -> bool {
        self.plank_colliders[1..12].iter().any(|&collider| {
            self.world
                .narrow_phase
                .contact_pair(collider, self.sphere_collider)
                .is_some_and(|pair| pair.has_any_active_contact())
        })
    }

    pub fn run(&mut self, observe: &mut dyn FnMut(&Self)) -> Result<Measurement, String> {
        observe(self);
        for _ in 0..SETTLE_STEPS + LOAD_STEPS {
            self.step()?;
            observe(self);
        }
        Ok(self.measurement.clone())
    }

    /// Raw boundary-state bits used to test same-build reset determinism.
    pub fn state_bits(&self) -> Vec<u32> {
        let mut bits = Vec::new();
        for (_, body) in self.world.bodies.iter() {
            let p = body.translation();
            let r = body.rotation();
            let v = body.linvel();
            let w = body.angvel();
            bits.extend(
                [
                    p.x, p.y, p.z, r.x, r.y, r.z, r.w, v.x, v.y, v.z, w.x, w.y, w.z,
                ]
                .map(f32::to_bits),
            );
        }
        for link in &self.links {
            bits.extend([u32::from(link.intact), link.tension_n.to_bits()]);
            if let Some(handle) = link.joint {
                let joint = self
                    .world
                    .impulse_joints
                    .get(handle)
                    .expect("state_bits requires validated bridge joints");
                bits.extend(joint.data.motors.iter().map(|m| m.impulse.to_bits()));
            }
        }
        let m = &self.measurement;
        bits.extend(
            [
                m.unloaded_sag_m,
                m.settling_peak_tension_n,
                m.loaded_sag_m,
                m.contact_sag_m,
                m.peak_tension_n,
                m.sphere_max_x_m,
                m.broken_separation_m,
                m.max_speed_mps,
            ]
            .map(f32::to_bits),
        );
        bits.extend([
            self.tick as u32,
            m.contact_ticks as u32,
            u32::from(m.crossed),
            m.remaining_links as u32,
            m.crossing_tick.map_or(u32::MAX, |t| t as u32),
        ]);
        for event in &m.events {
            bits.extend([
                event.tick as u32,
                event.link as u32,
                event.tension_n.to_bits(),
                u32::from(event.deck_contact),
            ]);
        }
        bits
    }
}

pub fn measure(config: Config) -> Result<Measurement, String> {
    Bridge::new(config)?.run(&mut |_| {})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_crosses_intact_and_heavy_breaks_cleanly() {
        let light = measure(Config {
            mass: LIGHT_MASS,
            break_tension: Some(BREAK_TENSION),
            drive: true,
        })
        .unwrap();
        let heavy = measure(Config {
            mass: HEAVY_MASS,
            break_tension: Some(BREAK_TENSION),
            drive: true,
        })
        .unwrap();
        println!("light={light:?}\nheavy={heavy:?}");
        let light_control = measure(Config {
            mass: LIGHT_MASS,
            break_tension: None,
            drive: true,
        })
        .unwrap();
        let heavy_control = measure(Config {
            mass: HEAVY_MASS,
            break_tension: None,
            drive: true,
        })
        .unwrap();
        let unloaded_control = measure(Config {
            mass: LIGHT_MASS,
            break_tension: Some(BREAK_TENSION),
            drive: false,
        })
        .unwrap();
        assert_eq!(light, light_control);
        assert!(
            heavy_control.peak_tension_n > BREAK_TENSION,
            "{heavy_control:?}"
        );
        assert!(
            heavy_control.events.is_empty() && heavy_control.crossed,
            "{heavy_control:?}"
        );
        assert!(light.peak_tension_n < BREAK_TENSION);
        assert!(heavy_control.contact_sag_m > unloaded_control.loaded_sag_m + 0.5);
        assert!(light.crossed && light.contact_ticks > 0, "{light:?}");
        assert!(light.events.is_empty(), "{light:?}");
        assert_eq!(light.remaining_links, 24);
        assert!(
            light.loaded_sag_m > 0.05 && light.loaded_sag_m < 2.0,
            "{light:?}"
        );
        assert!(
            !heavy.events.is_empty() && heavy.contact_ticks > 0,
            "{heavy:?}"
        );
        assert!(
            heavy
                .events
                .iter()
                .all(|e| e.tick > SETTLE_STEPS && e.tension_n > BREAK_TENSION)
        );
        assert_eq!(heavy.events.len() + heavy.remaining_links, 24);
        assert!(heavy.broken_separation_m > 0.2);
        assert!(heavy.events.iter().any(|e| e.deck_contact), "{heavy:?}");
        let unique: std::collections::HashSet<_> = heavy.events.iter().map(|e| e.link).collect();
        assert_eq!(unique.len(), heavy.events.len());
        assert!(heavy.events[0].tick + 120 < SETTLE_STEPS + LOAD_STEPS);
        for run in [&light, &heavy] {
            assert!(run.max_speed_mps < 50.0, "{run:?}");
        }
        assert!(heavy.contact_sag_m > light.contact_sag_m, "{heavy:?}");
        assert!(light.contact_sag_m > 0.05, "{light:?}");
    }

    #[test]
    fn reset_is_bit_identical_at_every_boundary() {
        for mass in [LIGHT_MASS, HEAVY_MASS] {
            let mut bridge = Bridge::new(Config {
                mass,
                break_tension: Some(BREAK_TENSION),
                drive: true,
            })
            .unwrap();
            let mut original = Vec::new();
            let result = bridge.run(&mut |b| original.push(b.state_bits())).unwrap();
            assert_eq!(bridge.world.bodies.len(), 14);
            assert_eq!(bridge.world.colliders.len(), 15);
            assert_eq!(bridge.world.impulse_joints.len(), result.remaining_links);
            assert!(bridge.world.quarantine().is_empty());
            bridge.reset().unwrap();
            let mut index = 0;
            let reset = bridge
                .run(&mut |b| {
                    assert_eq!(original[index], b.state_bits(), "tick {index}");
                    index += 1;
                })
                .unwrap();
            assert_eq!(index, SETTLE_STEPS + LOAD_STEPS + 1);
            assert_eq!(result, reset);
            assert_eq!(
                result
                    .events
                    .iter()
                    .map(|e| e.tension_n.to_bits())
                    .collect::<Vec<_>>(),
                reset
                    .events
                    .iter()
                    .map(|e| e.tension_n.to_bits())
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn rejects_invalid_configuration() {
        for mass in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
            assert!(
                Bridge::new(Config {
                    mass,
                    break_tension: None,
                    drive: true,
                })
                .is_err()
            );
        }
        for threshold in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
            assert!(
                Bridge::new(Config {
                    mass: LIGHT_MASS,
                    break_tension: Some(threshold),
                    drive: true,
                })
                .is_err()
            );
        }
    }

    #[test]
    fn unloaded_bridge_settles_without_fracture() {
        let mut bridge = Bridge::new(Config {
            mass: LIGHT_MASS,
            break_tension: Some(BREAK_TENSION),
            drive: false,
        })
        .unwrap();
        for _ in 0..SETTLE_STEPS {
            bridge.step().unwrap();
        }
        assert!(bridge.measurement.events.is_empty());
        assert_eq!(bridge.measurement.remaining_links, 24);
        assert!(bridge.measurement.unloaded_sag_m > 0.05);
        assert!(!bridge.deck_contact());
        bridge.reset().unwrap();
        let unloaded = bridge.run(&mut |_| {}).unwrap();
        assert!(
            unloaded.events.is_empty() && unloaded.contact_ticks == 0,
            "{unloaded:?}"
        );
        assert!(unloaded.peak_tension_n < BREAK_TENSION, "{unloaded:?}");
        println!("unloaded={unloaded:?}");
    }
}
