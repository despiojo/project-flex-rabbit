use rapier3d::prelude::*;

const STEPS: usize = 180;
const DT: f32 = 1.0 / 60.0;

#[derive(Debug)]
struct Measurements {
    x: f32,
    vx: f32,
    downhill: f32,
    max_projected: f32,
    planar_downhill: f32,
    planar_v_downhill: f32,
    active_contact_steps: usize,
    final_angular_velocity: Vector,
    final_up: Vector,
}

fn simulate(
    model: FrictionModel,
    angle: Vector,
    friction: f32,
    mass: f32,
    locked: bool,
    impulse: Vector,
) -> Measurements {
    let mut world = PhysicsWorld::new();
    world.integration_parameters.dt = DT;
    world.integration_parameters.friction_model = model;

    // Both solids use the same rotation, so their faces are exactly touching.
    let rotation = Rotation::from_scaled_axis(angle);
    let normal = rotation * Vector::Y;
    let tangent = rotation * Vector::X;
    let planar_downhill = Vector::new(-normal.y, normal.x, 0.0).normalize();
    let start = normal * 0.5;
    let (_, ground_collider) = world.insert(
        RigidBodyBuilder::fixed()
            .translation(normal * -0.5)
            .rotation(angle),
        ColliderBuilder::cuboid(20.0, 0.5, 20.0)
            .friction(friction)
            .restitution(0.0),
    );
    let mut builder = RigidBodyBuilder::dynamic()
        .translation(start)
        .rotation(angle)
        .linear_damping(0.0)
        .angular_damping(0.0)
        .can_sleep(false);
    if locked {
        builder = builder
            .enabled_translations(true, true, false)
            .enabled_rotations(false, false, true);
    }
    let (body, body_collider) = world.insert(
        builder,
        ColliderBuilder::cuboid(0.5, 0.5, 0.5)
            .mass(mass)
            .friction(friction)
            .restitution(0.0),
    );
    assert!((world.bodies[body].mass() - mass).abs() < 1e-6);
    world.bodies[body].apply_impulse(impulse, true);
    let mut max_projected: f32 = 0.0;
    let mut active_contact_steps = 0;
    for step in 0..STEPS {
        world.step();
        assert!(world.quarantine().is_empty(), "quarantine at step {step}");
        for (_, rb) in world.bodies.iter() {
            assert!(rb.translation().is_finite());
            assert!(rb.rotation().is_finite());
            assert!(rb.linvel().is_finite());
            assert!(rb.angvel().is_finite());
            assert!(rb.user_force().is_finite());
            assert!(rb.user_torque().is_finite());
            assert!(rb.is_enabled());
        }
        if world
            .narrow_phase
            .contact_pair(ground_collider, body_collider)
            .is_some_and(|pair| pair.has_any_active_contact())
        {
            active_contact_steps += 1;
        }
        let displacement = world.bodies[body].translation() - start;
        if locked {
            assert!(displacement.z.abs() <= 1.0e-5, "Z drift at step {step}");
        }
        max_projected = max_projected.max(displacement.dot(tangent).abs());
    }
    let rb = &world.bodies[body];
    let displacement = rb.translation() - start;
    Measurements {
        x: displacement.x,
        vx: rb.linvel().x,
        downhill: -displacement.dot(tangent),
        max_projected,
        planar_downhill: displacement.dot(planar_downhill),
        planar_v_downhill: rb.linvel().dot(planar_downhill),
        active_contact_steps,
        final_angular_velocity: rb.angvel(),
        final_up: *rb.rotation() * Vector::Y,
    }
}

fn test_flat(model: FrictionModel) {
    let friction = simulate(model, Vector::ZERO, 0.5, 1.0, true, Vector::X * 3.0);
    let control = simulate(model, Vector::ZERO, 0.0, 1.0, true, Vector::X * 3.0);
    println!("TEST-003-F friction={friction:?} control={control:?}");
    assert!((8.0..=10.0).contains(&control.x) && control.vx >= 2.8);
    assert!((0.25..=2.0).contains(&friction.x) && friction.vx.abs() <= 0.1);
}

fn test_ramp(model: FrictionModel) {
    let angle = Vector::Z * 15.0_f32.to_radians();
    let friction = simulate(model, angle, 0.5, 1.0, true, Vector::ZERO);
    let control = simulate(model, angle, 0.0, 1.0, true, Vector::ZERO);
    println!("TEST-004-F friction={friction:?} control={control:?}");
    assert!(control.downhill >= 1.0);
    assert!(friction.max_projected <= 0.10);
}

fn test_oblique_z(model: FrictionModel) {
    let angle = Vector::X * 20.0_f32.to_radians();
    assert!((Rotation::from_scaled_axis(angle) * Vector::Y).z.abs() > 0.3);
    let friction = simulate(model, angle, 0.5, 1.0, true, Vector::X * 3.0);
    let control = simulate(model, angle, 0.0, 1.0, true, Vector::X * 3.0);
    println!("oblique locked friction={friction:?} control={control:?}");
    assert!((8.0..=10.0).contains(&control.x) && control.vx >= 2.8);
    assert!((0.25..=2.0).contains(&friction.x) && friction.vx.abs() <= 0.1);
}

fn test_light(model: FrictionModel) {
    let friction = simulate(model, Vector::ZERO, 0.5, 0.01, true, Vector::X * 0.03);
    let control = simulate(model, Vector::ZERO, 0.0, 0.01, true, Vector::X * 0.03);
    println!("0.01kg locked friction={friction:?} control={control:?}");
    assert!((8.0..=10.0).contains(&control.x) && control.vx >= 2.8);
    assert!((0.25..=2.0).contains(&friction.x) && friction.vx.abs() <= 0.1);
}

fn test_unlocked(model: FrictionModel) {
    let friction = simulate(model, Vector::ZERO, 0.5, 1.0, false, Vector::X * 3.0);
    let control = simulate(model, Vector::ZERO, 0.0, 1.0, false, Vector::X * 3.0);
    println!("unlocked upstream reference friction={friction:?} control={control:?}");
    assert!((8.0..=10.0).contains(&control.x) && control.vx >= 2.8);
    let reference = if model == FrictionModel::Simplified {
        0.911073
    } else {
        0.97340685
    };
    assert!((friction.x - reference).abs() <= 0.02 && friction.vx.abs() <= 0.02);
}

fn test_oblique_xyz(model: FrictionModel) {
    let angle = Vector::new(0.20, 0.0, 0.20);
    let normal = Rotation::from_scaled_axis(angle) * Vector::Y;
    assert!(normal.x.abs() > 0.1 && normal.y.abs() > 0.9 && normal.z.abs() > 0.1);
    // This vector lies in both the XY motion plane and the ramp surface.
    let downhill = Vector::new(-normal.y, normal.x, 0.0).normalize();
    assert!(downhill.dot(normal).abs() < 1e-6);
    let friction = simulate(model, angle, 0.5, 1.0, true, downhill * 3.0);
    let control = simulate(model, angle, 0.0, 1.0, true, downhill * 3.0);
    println!("oblique XYZ normal={normal:?} friction={friction:?} control={control:?}");
    println!(
        "oblique XYZ final up={:?}, angular velocity={:?}",
        friction.final_up, friction.final_angular_velocity
    );
    assert!(friction.active_contact_steps > 150 && control.active_contact_steps > 150);
    assert!(control.planar_downhill > 8.0 && control.planar_v_downhill > 2.8);
    assert!(friction.planar_downhill.abs() < control.planar_downhill * 0.5);
    assert!(friction.planar_v_downhill.abs() < 0.1);
}

macro_rules! model_tests {
    ($module:ident, $model:expr) => {
        mod $module {
            use super::*;
            #[test]
            fn test_003_f_flat_locked_and_frictionless_control() {
                test_flat($model);
            }
            #[test]
            fn test_004_f_ramp_locked_and_frictionless_control() {
                test_ramp($model);
            }
            #[test]
            fn oblique_normal_with_locks_and_frictionless_control() {
                test_oblique_z($model);
            }
            #[test]
            fn light_body_with_locks_and_frictionless_control() {
                test_light($model);
            }
            #[test]
            fn unlocked_upstream_reference_and_frictionless_control() {
                test_unlocked($model);
            }
            #[test]
            fn xyz_oblique_normal_with_locks_and_frictionless_control() {
                test_oblique_xyz($model);
            }
        }
    };
}

model_tests!(simplified, FrictionModel::Simplified);
model_tests!(coulomb, FrictionModel::Coulomb);
