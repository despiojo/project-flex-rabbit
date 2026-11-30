use crate::{DT, check_state};
use rapier3d::prelude::*;

const STEPS: usize = 240;
const HALF: f32 = 0.25;

#[derive(Debug, PartialEq)]
pub struct BreakEvent {
    pub tick: usize,
    pub bond: usize,
    pub linear_impulse: f32,
}

#[derive(Debug, PartialEq)]
pub struct BondedImpactMeasurement {
    pub contact_steps: usize,
    pub broken_neighbour_contact_steps: usize,
    pub max_manifold_penetration: Option<f32>,
    pub events: Vec<BreakEvent>,
    pub remaining_bonds: usize,
    pub fragment_count: usize,
    pub fragment_collider_count: usize,
    pub fragment_mass: f32,
    pub max_joint_linear_impulse: f32,
    pub max_intact_anchor_error: f32,
    pub max_broken_anchor_separation: f32,
    pub max_fragment_z: f32,
    pub max_fragment_speed: f32,
    pub max_projectile_z: f32,
    pub max_projectile_speed: f32,
    pub final_fragment_positions: Vec<Vector>,
    pub final_projectile_velocity: Vector,
    pub initial_momentum_x: f32,
    pub final_momentum_x: f32,
}

/// Read-only view handed to the observer of [`measure_bonded_impact_observed`].
pub struct BondedFrame<'a> {
    pub world: &'a PhysicsWorld,
    pub fragments: &'a [RigidBodyHandle],
    pub projectile: RigidBodyHandle,
    /// `None` once the bond between fragments `i` and `i + 1` broke.
    pub bonds: &'a [Option<ImpulseJointHandle>],
}

/// Half side of each fragment cube (m).
pub const FRAGMENT_HALF: f32 = HALF;
/// Half side of the projectile cube (m).
pub const PROJECTILE_HALF: f32 = 0.2;

/// Breaks pre-authored fixed joints after a step if their linear impulse exceeds a threshold.
pub fn measure_bonded_impact(
    impact_speed: f32,
    break_threshold: Option<f32>,
) -> Result<BondedImpactMeasurement, String> {
    measure_bonded_impact_observed(impact_speed, break_threshold, &mut |_| {})
}

/// The same run as [`measure_bonded_impact`]; `observe` reads the world before
/// the first step and after every step (once broken bonds were removed),
/// without mutating it. Used only to export a visual trace.
pub fn measure_bonded_impact_observed(
    impact_speed: f32,
    break_threshold: Option<f32>,
    observe: &mut dyn FnMut(BondedFrame<'_>),
) -> Result<BondedImpactMeasurement, String> {
    if !impact_speed.is_finite() || impact_speed < 0.0 {
        return Err("impact speed must be finite and nonnegative".into());
    }
    if break_threshold.is_some_and(|threshold| !threshold.is_finite() || threshold < 0.0) {
        return Err("break threshold must be finite and nonnegative".into());
    }

    let mut world = PhysicsWorld::new();
    world.gravity = Vector::ZERO;
    world.integration_parameters.dt = DT;
    let mut fragments = Vec::new();
    let mut fragment_colliders = Vec::new();
    for i in 0..3 {
        let (body, collider) = world.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(0.0, 1.0 + i as f32 * 2.0 * HALF, 0.0))
                .enabled_rotations(false, false, true)
                .can_sleep(false),
            ColliderBuilder::cuboid(HALF, HALF, HALF)
                .mass(1.0)
                .contact_skin(0.0),
        );
        fragments.push(body);
        fragment_colliders.push(collider);
    }
    let mut bonds = Vec::new();
    for pair in fragments.windows(2) {
        let joint = FixedJointBuilder::new()
            .local_anchor1(Vector::new(0.0, HALF, 0.0))
            .local_anchor2(Vector::new(0.0, -HALF, 0.0))
            .contacts_enabled(false);
        bonds.push(Some(world.insert_impulse_joint(pair[0], pair[1], joint)));
    }
    let (projectile, projectile_collider) = world.insert(
        RigidBodyBuilder::dynamic()
            .translation(Vector::new(-1.0, 2.0, 0.0))
            .linvel(Vector::new(impact_speed, 0.0, 0.0))
            .enabled_rotations(false, false, true)
            .can_sleep(false),
        ColliderBuilder::cuboid(PROJECTILE_HALF, PROJECTILE_HALF, PROJECTILE_HALF)
            .mass(1.0)
            .contact_skin(0.0),
    );

    let mut result = BondedImpactMeasurement {
        contact_steps: 0,
        broken_neighbour_contact_steps: 0,
        max_manifold_penetration: None,
        events: Vec::new(),
        remaining_bonds: bonds.len(),
        fragment_count: 0,
        fragment_collider_count: 0,
        fragment_mass: 0.0,
        max_joint_linear_impulse: 0.0,
        max_intact_anchor_error: 0.0,
        max_broken_anchor_separation: 0.0,
        max_fragment_z: 0.0,
        max_fragment_speed: 0.0,
        max_projectile_z: 0.0,
        max_projectile_speed: impact_speed,
        final_fragment_positions: Vec::new(),
        final_projectile_velocity: Vector::ZERO,
        initial_momentum_x: world.bodies[projectile].mass() * impact_speed,
        final_momentum_x: 0.0,
    };

    observe(BondedFrame {
        world: &world,
        fragments: &fragments,
        projectile,
        bonds: &bonds,
    });
    for tick in 1..=STEPS {
        world.step();
        check_state(&world)?;
        let mut active_contact = false;
        for &collider in &fragment_colliders {
            if let Some(pair) = world.contact_pair(projectile_collider, collider) {
                active_contact |= pair.has_any_active_contact();
                if let Some((_, contact)) = pair.find_deepest_contact() {
                    if !contact.dist.is_finite() {
                        return Err("non-finite contact distance".into());
                    }
                    let penetration = (-contact.dist).max(0.0);
                    result.max_manifold_penetration = Some(
                        result
                            .max_manifold_penetration
                            .unwrap_or(0.0)
                            .max(penetration),
                    );
                }
            }
        }
        if active_contact {
            result.contact_steps += 1;
        }
        if bonds.iter().enumerate().any(|(i, bond)| {
            bond.is_none()
                && world
                    .contact_pair(fragment_colliders[i], fragment_colliders[i + 1])
                    .is_some_and(|pair| pair.has_any_active_contact())
        }) {
            result.broken_neighbour_contact_steps += 1;
        }
        let projectile_body = &world.bodies[projectile];
        result.max_projectile_z = result
            .max_projectile_z
            .max(projectile_body.translation().z.abs());
        result.max_projectile_speed = result
            .max_projectile_speed
            .max(projectile_body.linvel().length());
        for &handle in &fragments {
            let body = &world.bodies[handle];
            result.max_fragment_z = result.max_fragment_z.max(body.translation().z.abs());
            result.max_fragment_speed = result.max_fragment_speed.max(body.linvel().length());
        }

        let mut to_break = Vec::new();
        for (i, bond) in bonds.iter().enumerate() {
            let lower = *world.bodies[fragments[i]].position() * Vector::new(0.0, HALF, 0.0);
            let upper = *world.bodies[fragments[i + 1]].position() * Vector::new(0.0, -HALF, 0.0);
            let separation = (upper - lower).length();
            if let Some(handle) = bond {
                result.max_intact_anchor_error = result.max_intact_anchor_error.max(separation);
                let joint = world
                    .impulse_joints
                    .get(*handle)
                    .ok_or("bond joint unexpectedly missing")?;
                let impulse =
                    Vector::new(joint.impulses[0], joint.impulses[1], joint.impulses[2]).length();
                if !impulse.is_finite() {
                    return Err("non-finite bond impulse".into());
                }
                result.max_joint_linear_impulse = result.max_joint_linear_impulse.max(impulse);
                if break_threshold.is_some_and(|threshold| impulse > threshold) {
                    to_break.push((i, *handle, impulse));
                }
            } else {
                result.max_broken_anchor_separation =
                    result.max_broken_anchor_separation.max(separation);
            }
        }
        for (bond, handle, impulse) in to_break {
            world
                .remove_impulse_joint(handle)
                .ok_or("failed to remove bond joint")?;
            bonds[bond] = None;
            result.events.push(BreakEvent {
                tick,
                bond,
                linear_impulse: impulse,
            });
        }
        observe(BondedFrame {
            world: &world,
            fragments: &fragments,
            projectile,
            bonds: &bonds,
        });
    }
    result.remaining_bonds = world.impulse_joints.len();
    for handle in fragment_colliders {
        world
            .colliders
            .get(handle)
            .ok_or("fragment collider missing")?;
        result.fragment_collider_count += 1;
    }
    for handle in fragments {
        let body = world.bodies.get(handle).ok_or("fragment body missing")?;
        result.fragment_count += 1;
        result.fragment_mass += body.mass();
        result.final_momentum_x += body.mass() * body.linvel().x;
        result.final_fragment_positions.push(body.translation());
    }
    result.final_projectile_velocity = world.bodies[projectile].linvel();
    result.final_momentum_x += world.bodies[projectile].mass() * result.final_projectile_velocity.x;
    Ok(result)
}
