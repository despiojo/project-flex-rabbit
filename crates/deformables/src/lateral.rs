use crate::{DT, Scenario, check_state, make_scene};
use rapier3d::prelude::*;
use std::sync::mpsc;

const STEPS: usize = 180;
const CONTACT_STEPS: usize = 1800;
const POST_TEAR_STEPS: usize = 60;
const POST_TEAR_IMPULSE: f32 = 0.05;
const Z_STIFFNESS: f32 = 2.0;
const Z_DAMPING: f32 = 0.25;

fn apply_z_forces(body: &mut SoftBody, targets: &[f32], controlled: bool, acceleration: f32) {
    body.reset_forces(true);
    for (i, &target) in targets.iter().enumerate() {
        let mut force = 0.05 * acceleration;
        if controlled {
            let position = body.particle_position(i);
            let velocity = body.particle_velocity(i);
            force += -Z_STIFFNESS * (position.z - target) - Z_DAMPING * velocity.z;
        }
        body.add_particle_force(i, Vector::Z * force, true);
    }
}

#[derive(Debug)]
pub struct DriftMeasurement {
    pub max_particle_z: f32,
    pub max_center_z: f32,
    pub final_center: Vector,
}

#[derive(Clone, Copy, Debug)]
pub enum Disturbance {
    Uniform,
    Localized,
    Continuous,
}

/// A physical spring-damper force to each particle's initial Z plane, not an axis lock.
/// Magnitude is m/s for kicks, or m/s² for the continuous acceleration.
pub fn measure_drift(
    controlled: bool,
    disturbance: Disturbance,
    magnitude: f32,
) -> Result<DriftMeasurement, String> {
    let (mut world, handle) = make_scene(Scenario::SoftOnly);
    world.gravity = Vector::new(0.0, -2.0, 0.0);
    let body = &mut world.soft_bodies[handle];
    let targets: Vec<_> = body.particle_positions().map(|p| p.z).collect();
    let center_z = body.center_of_mass().z;
    body.apply_impulse(Vector::new(0.5, 0.0, 0.0), true);
    match disturbance {
        Disturbance::Uniform => body.apply_impulse(Vector::Z * magnitude, true),
        Disturbance::Localized => {
            // Particle mass is 0.05 kg; this impulse gives it the requested Z velocity.
            body.apply_particle_impulse(0, Vector::Z * (0.05 * magnitude), true);
        }
        Disturbance::Continuous => {}
    }

    let mut max_particle_z: f32 = 0.0;
    let mut max_center_z: f32 = 0.0;
    for _ in 0..STEPS {
        let body = &mut world.soft_bodies[handle];
        let acceleration = if matches!(disturbance, Disturbance::Continuous) {
            magnitude
        } else {
            0.0
        };
        apply_z_forces(body, &targets, controlled, acceleration);
        world.step();
        check_state(&world)?;
        let body = &world.soft_bodies[handle];
        for (i, &target) in targets.iter().enumerate() {
            max_particle_z = max_particle_z.max((body.particle_position(i).z - target).abs());
        }
        max_center_z = max_center_z.max((body.center_of_mass().z - center_z).abs());
    }
    Ok(DriftMeasurement {
        max_particle_z,
        max_center_z,
        final_center: world.soft_bodies[handle].center_of_mass(),
    })
}

#[derive(Debug)]
pub struct GroundContactMeasurement {
    pub contact_steps: usize,
    pub contact_steps_last_600: usize,
    pub max_particle_z: f32,
    pub max_center_z: f32,
    pub floor_top: f32,
    pub combined_contact_skin: f32,
    pub min_surface_clearance: f32,
    pub max_geometric_penetration: f32,
    pub max_skin_penetration: f32,
    pub max_particle_speed: f32,
    pub final_center: Vector,
}

/// Drops the same laterally perturbed body onto a floor for 30 seconds.
pub fn measure_ground_contact(controlled: bool) -> Result<GroundContactMeasurement, String> {
    let (mut world, handle) = make_scene(Scenario::DeformableCollider);
    let body = &mut world.soft_bodies[handle];
    let targets: Vec<_> = body.particle_positions().map(|p| p.z).collect();
    let center_z = body.center_of_mass().z;
    let surface = body
        .collision_mesh()
        .ok_or("surface collider missing")?
        .collider();
    let mut other_colliders = world
        .colliders
        .iter()
        .map(|(h, _)| h)
        .filter(|&h| h != surface);
    let ground = other_colliders.next().ok_or("ground collider missing")?;
    if other_colliders.next().is_some() {
        return Err("expected only the ground and soft surface colliders".into());
    }
    drop(other_colliders);
    let floor = world.colliders[ground].compute_aabb();
    let combined_contact_skin =
        world.colliders[ground].contact_skin() + world.colliders[surface].contact_skin();
    let body = &mut world.soft_bodies[handle];
    body.apply_impulse(Vector::Z * 0.2, true);

    let mut result = GroundContactMeasurement {
        contact_steps: 0,
        contact_steps_last_600: 0,
        max_particle_z: 0.0,
        max_center_z: 0.0,
        floor_top: floor.maxs.y,
        combined_contact_skin,
        min_surface_clearance: f32::INFINITY,
        max_geometric_penetration: 0.0,
        max_skin_penetration: 0.0,
        max_particle_speed: 0.0,
        final_center: Vector::ZERO,
    };
    for tick in 0..CONTACT_STEPS {
        apply_z_forces(&mut world.soft_bodies[handle], &targets, controlled, 0.0);
        world.step();
        check_state(&world)?;
        let body = &world.soft_bodies[handle];
        let pair = world.contact_pair(ground, surface);
        if pair.is_some_and(|pair| pair.has_any_active_contact()) {
            result.contact_steps += 1;
            if tick >= CONTACT_STEPS - 600 {
                result.contact_steps_last_600 += 1;
            }
        }
        for (i, &target) in targets.iter().enumerate() {
            let position = body.particle_position(i);
            result.max_particle_z = result.max_particle_z.max((position.z - target).abs());
            result.max_particle_speed = result
                .max_particle_speed
                .max(body.particle_velocity(i).length());
        }
        let mesh = body.collision_mesh().ok_or("surface collider missing")?;
        for position in mesh.vertex_positions(body) {
            if position.x >= floor.mins.x
                && position.x <= floor.maxs.x
                && position.z >= floor.mins.z
                && position.z <= floor.maxs.z
            {
                let clearance = position.y - floor.maxs.y;
                result.min_surface_clearance = result.min_surface_clearance.min(clearance);
                result.max_geometric_penetration = result.max_geometric_penetration.max(-clearance);
                result.max_skin_penetration = result
                    .max_skin_penetration
                    .max(combined_contact_skin - clearance);
            }
        }
        result.final_center = body.center_of_mass();
        result.max_center_z = result
            .max_center_z
            .max((result.final_center.z - center_z).abs());
    }
    if !result.min_surface_clearance.is_finite() {
        return Err("no surface vertices above the ground footprint".into());
    }
    Ok(result)
}

#[derive(Debug, PartialEq)]
pub struct RigidImpactMeasurement {
    pub contact_steps: usize,
    pub combined_contact_skin: f32,
    pub max_manifold_penetration: Option<f32>,
    pub max_particle_z: f32,
    pub max_center_z: f32,
    pub max_radius_change: f32,
    pub max_particle_speed: f32,
    pub max_box_speed: f32,
    pub max_box_z_drift: f32,
    pub final_soft_center: Vector,
    pub final_box_velocity: Vector,
    pub initial_momentum_x: f32,
    pub final_momentum_x: f32,
}

/// Impacts the surface off-center in Z with a dynamic, laterally constrained box.
pub fn measure_rigid_impact(controlled: bool) -> Result<RigidImpactMeasurement, String> {
    measure_rigid_impact_observed(controlled, &mut |_, _, _| {})
}

/// The same run as [`measure_rigid_impact`]; `observe` reads the world (soft
/// body, projectile) before the first step and after every step, without
/// mutating it. Used only to export a visual trace.
pub fn measure_rigid_impact_observed(
    controlled: bool,
    observe: &mut dyn FnMut(&PhysicsWorld, SoftBodyHandle, RigidBodyHandle),
) -> Result<RigidImpactMeasurement, String> {
    let (mut world, handle) = make_scene(Scenario::DeformableCollider);
    world.gravity = Vector::ZERO;
    let body = &world.soft_bodies[handle];
    let surface = body
        .collision_mesh()
        .ok_or("surface collider missing")?
        .collider();
    let initial_center = body.center_of_mass();
    let targets: Vec<_> = body.particle_positions().map(|p| p.z).collect();
    let initial_radii: Vec<_> = body
        .particle_positions()
        .map(|p| (p - initial_center).length())
        .collect();

    let other_colliders: Vec<_> = world
        .colliders
        .iter()
        .map(|(h, _)| h)
        .filter(|&h| h != surface)
        .collect();
    if other_colliders.len() != 1 {
        return Err("expected only the ground and soft surface colliders".into());
    }
    world
        .remove_collider(other_colliders[0])
        .ok_or("ground collider missing")?;
    let (projectile, projectile_collider) = world.insert(
        RigidBodyBuilder::dynamic()
            .translation(Vector::new(-2.2, 1.65, 0.25))
            .linvel(Vector::new(2.5, 0.0, 0.0))
            .enabled_translations(true, true, false)
            .enabled_rotations(false, false, true)
            .can_sleep(false),
        ColliderBuilder::cuboid(0.3, 0.3, 0.3).mass(1.0),
    );
    let projectile_mass = world.bodies[projectile].mass();
    if !projectile_mass.is_finite() || projectile_mass <= 0.0 {
        return Err("invalid projectile mass".into());
    }
    let mut result = RigidImpactMeasurement {
        contact_steps: 0,
        combined_contact_skin: world.colliders[surface].contact_skin()
            + world.colliders[projectile_collider].contact_skin(),
        max_manifold_penetration: None,
        max_particle_z: 0.0,
        max_center_z: 0.0,
        max_radius_change: 0.0,
        max_particle_speed: 0.0,
        max_box_speed: 2.5,
        max_box_z_drift: 0.0,
        final_soft_center: initial_center,
        final_box_velocity: world.bodies[projectile].linvel(),
        initial_momentum_x: projectile_mass * world.bodies[projectile].linvel().x,
        final_momentum_x: 0.0,
    };

    observe(&world, handle, projectile);
    for _ in 0..STEPS {
        apply_z_forces(&mut world.soft_bodies[handle], &targets, controlled, 0.0);
        world.step();
        check_state(&world)?;
        if let Some(pair) = world.contact_pair(surface, projectile_collider) {
            if pair.has_any_active_contact() {
                result.contact_steps += 1;
            }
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
        let projectile_body = &world.bodies[projectile];
        result.max_box_speed = result.max_box_speed.max(projectile_body.linvel().length());
        result.max_box_z_drift = result
            .max_box_z_drift
            .max((projectile_body.translation().z - 0.25).abs());
        let body = &world.soft_bodies[handle];
        result.final_soft_center = body.center_of_mass();
        result.max_center_z = result
            .max_center_z
            .max((result.final_soft_center.z - initial_center.z).abs());
        for (i, (&target, &radius)) in targets.iter().zip(&initial_radii).enumerate() {
            let position = body.particle_position(i);
            result.max_particle_z = result.max_particle_z.max((position.z - target).abs());
            result.max_radius_change = result
                .max_radius_change
                .max(((position - result.final_soft_center).length() - radius).abs());
            result.max_particle_speed = result
                .max_particle_speed
                .max(body.particle_velocity(i).length());
        }
        observe(&world, handle, projectile);
    }
    let body = &world.soft_bodies[handle];
    result.final_box_velocity = world.bodies[projectile].linvel();
    result.final_momentum_x = projectile_mass * result.final_box_velocity.x
        + body
            .particles()
            .iter()
            .map(|particle| particle.mass() * particle.velocity().x)
            .sum::<f32>();
    Ok(result)
}

#[derive(Debug)]
pub struct TearMeasurement {
    pub events: usize,
    pub torn_edges: usize,
    pub first_event_tick: Option<usize>,
    pub pieces: usize,
    pub particles: usize,
    pub triangles: usize,
    pub initial_triangles: usize,
    pub mass: f32,
    pub initial_mass: f32,
    pub driven_position: Vector,
}

/// Pulls the same cloth with or without a material strain threshold.
pub fn measure_automatic_tearing(enabled: bool) -> Result<TearMeasurement, String> {
    Ok(pull_cloth(enabled)?.measurement)
}

struct PulledCloth {
    world: PhysicsWorld,
    right: Vec<(SoftBodyHandle, u32)>,
    right_rest: Vec<Vector>,
    measurement: TearMeasurement,
}

fn pull_cloth(enabled: bool) -> Result<PulledCloth, String> {
    let mut world = PhysicsWorld::new();
    world.integration_parameters.dt = DT;
    world.gravity = Vector::ZERO;
    let (nu, nv) = (8usize, 4usize);
    let index = |i: usize, j: usize| (i * nv + j) as u32;
    let mut builder = SoftBodyBuilder::cloth(
        Vector::new(0.0, 1.0, 0.0),
        Vector::new(0.2, 0.0, 0.0),
        Vector::new(0.0, 0.2, 0.0),
        nu,
        nv,
    )
    .pinned_particles((0..nv).flat_map(|j| [index(0, j), index(nu - 1, j)]))
    .particle_mass(0.05)
    .can_sleep(false);
    if enabled {
        builder = builder.tear_strain(0.5);
    }
    let handle = world.insert_soft_body(builder);
    let body = &world.soft_bodies[handle];
    let initial_triangles = body.boundary().len();
    let initial_mass = body.mass();
    let rest: Vec<_> = (0..nv)
        .map(|j| body.particle_position(index(nu - 1, j) as usize))
        .collect();
    let mut right: Vec<_> = (0..nv).map(|j| (handle, index(nu - 1, j))).collect();
    let (collision_tx, _collision_rx) = mpsc::channel();
    let (contact_tx, _contact_rx) = mpsc::channel();
    let (tear_tx, tear_rx) = mpsc::channel();
    let collector = ChannelEventCollector::new(collision_tx, contact_tx, tear_tx);
    let mut events = 0;
    let mut torn_edges = 0;
    let mut first_event_tick = None;
    for tick in 0..STEPS {
        let shift = 1.4 * (tick as f32 / 120.0).min(1.0);
        for (&(body, particle), &position) in right.iter().zip(&rest) {
            world.soft_bodies[body]
                .set_particle_kinematic_target(particle as usize, position + Vector::X * shift);
        }
        world.step_with_events(&(), &collector);
        check_state(&world)?;
        for event in tear_rx.try_iter() {
            events += 1;
            torn_edges += event.torn_edges.len();
            first_event_tick.get_or_insert(tick + 1);
            for (body, particle) in &mut right {
                if *body == event.soft_body {
                    let (new_body, new_particle) = event
                        .particle_destination(*particle)
                        .ok_or("driven particle missing from tear event")?;
                    *body = new_body;
                    *particle = new_particle;
                }
            }
        }
    }
    let bodies: Vec<_> = world.soft_bodies.iter().map(|(_, body)| body).collect();
    for body in &bodies {
        if body.connected_pieces().len() != 1 {
            return Err("a resulting body contains disconnected pieces".into());
        }
        let mesh = body.collision_mesh().ok_or("piece has no collision mesh")?;
        if mesh
            .indices()
            .iter()
            .flatten()
            .any(|&v| v as usize >= mesh.vertex_count())
        {
            return Err("piece has an invalid collision mesh index".into());
        }
        let collider = world
            .colliders
            .get(mesh.collider())
            .ok_or("piece collider missing")?;
        let shape = collider
            .shape()
            .as_trimesh()
            .ok_or("piece collider is not a triangle mesh")?;
        if shape.vertices().len() != mesh.vertex_count()
            || shape
                .vertices()
                .iter()
                .zip(mesh.vertex_positions(body))
                .any(|(local, expected)| {
                    (*collider.position() * *local - expected).length() > 0.001
                })
        {
            return Err("piece collider vertices are not synchronized".into());
        }
    }
    let (driven_body, driven_particle) = right[0];
    let measurement = TearMeasurement {
        events,
        torn_edges,
        first_event_tick,
        pieces: bodies.len(),
        particles: bodies.iter().map(|body| body.num_particles()).sum(),
        triangles: bodies.iter().map(|body| body.boundary().len()).sum(),
        initial_triangles,
        mass: bodies.iter().map(|body| body.mass()).sum(),
        initial_mass,
        driven_position: world.soft_bodies[driven_body].particle_position(driven_particle as usize),
    };
    Ok(PulledCloth {
        world,
        right,
        right_rest: rest,
        measurement,
    })
}

#[derive(Debug, PartialEq)]
pub struct TearIndependenceMeasurement {
    pub pieces: usize,
    pub max_impulsed_particle_delta_z: f32,
    pub max_other_particle_delta_z: f32,
}

/// Compares matching cloth pieces after an impulse, with contact disabled.
pub fn measure_tear_independence() -> Result<TearIndependenceMeasurement, String> {
    let mut control = pull_cloth(true)?;
    let mut kicked = pull_cloth(true)?;
    let pieces: Vec<_> = control
        .world
        .soft_bodies
        .iter()
        .map(|(handle, body)| (handle, body.num_particles()))
        .collect();
    let target = kicked.right[0].0;
    if pieces.len() < 2 || control.measurement.events == 0 {
        return Err("the cloth did not tear into separate pieces".into());
    }
    if control.right != kicked.right
        || control.measurement.events != kicked.measurement.events
        || control.measurement.torn_edges != kicked.measurement.torn_edges
        || control.measurement.first_event_tick != kicked.measurement.first_event_tick
        || !kicked
            .world
            .soft_bodies
            .iter()
            .map(|(handle, body)| (handle, body.num_particles()))
            .eq(pieces.iter().copied())
        || pieces.iter().any(|&(handle, _)| {
            let a = &control.world.soft_bodies[handle];
            let b = &kicked.world.soft_bodies[handle];
            !a.particle_positions().eq(b.particle_positions())
                || (0..a.num_particles()).any(|i| a.particle_velocity(i) != b.particle_velocity(i))
        })
    {
        return Err("torn cloth runs do not start the comparison in matching states".into());
    }
    for run in [&mut control, &mut kicked] {
        for &(handle, _) in &pieces {
            let collider = run.world.soft_bodies[handle]
                .collision_mesh()
                .ok_or("piece has no collision mesh")?
                .collider();
            run.world
                .colliders
                .get_mut(collider)
                .ok_or("piece collider missing")?
                .set_collision_groups(InteractionGroups::new(
                    Group::NONE,
                    Group::NONE,
                    InteractionTestMode::And,
                ));
        }
    }
    kicked.world.soft_bodies[target].apply_impulse(Vector::Z * POST_TEAR_IMPULSE, true);

    let (collision_tx, _collision_rx) = mpsc::channel();
    let (contact_tx, _contact_rx) = mpsc::channel();
    let (tear_tx, tear_rx) = mpsc::channel();
    let collector = ChannelEventCollector::new(collision_tx, contact_tx, tear_tx);
    let mut result = TearIndependenceMeasurement {
        pieces: pieces.len(),
        max_impulsed_particle_delta_z: 0.0,
        max_other_particle_delta_z: 0.0,
    };
    for tick in STEPS + 1..=STEPS + POST_TEAR_STEPS {
        for (label, run) in [("control", &mut control), ("impulse", &mut kicked)] {
            for (&(handle, particle), &rest) in run.right.iter().zip(&run.right_rest) {
                run.world.soft_bodies[handle]
                    .set_particle_kinematic_target(particle as usize, rest + Vector::X * 1.4);
            }
            run.world.step_with_events(&(), &collector);
            check_state(&run.world).map_err(|e| format!("{label} at tick {tick}: {e}"))?;
            if tear_rx.try_iter().next().is_some()
                || !run
                    .world
                    .soft_bodies
                    .iter()
                    .map(|(handle, body)| (handle, body.num_particles()))
                    .eq(pieces.iter().copied())
            {
                return Err(format!("{label}: topology changed at tick {tick}"));
            }
        }
        for &(handle, _) in &pieces {
            let a = &control.world.soft_bodies[handle];
            let b = &kicked.world.soft_bodies[handle];
            let max_delta = if handle == target {
                &mut result.max_impulsed_particle_delta_z
            } else {
                &mut result.max_other_particle_delta_z
            };
            for (p, q) in a.particle_positions().zip(b.particle_positions()) {
                let delta = (p.z - q.z).abs();
                if !delta.is_finite() {
                    return Err(format!("non-finite Z difference at tick {tick}"));
                }
                *max_delta = (*max_delta).max(delta);
            }
        }
    }
    Ok(result)
}
