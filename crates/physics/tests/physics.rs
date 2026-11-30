use flex_physics::{
    AxisLocks, BoxProperties, BoxSpec, FloorProperties, MAX_SOLVER_ITERATIONS, PhysicsError, Pose,
    STEP_SECONDS, Scenario, Simulation,
};
use std::collections::HashSet;

fn finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}

#[test]
fn test_003_ten_thousand_steps() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    let id = sim.box_ids().next().unwrap();
    let initial_z = sim.box_state(id).unwrap().pose.translation[2];
    let (mut penetration, mut drift) = (0.0_f32, 0.0_f32);
    for _ in 0..10_000 {
        sim.advance_steps(1).unwrap();
        let s = sim.box_state(id).unwrap();
        for values in [
            &s.pose.translation[..],
            &s.pose.rotation,
            &s.linear_velocity,
            &s.angular_velocity,
            &s.linear_acceleration,
            &s.angular_acceleration,
        ] {
            assert!(finite(values));
        }
        assert!(s.enabled && sim.diagnostics().fault.is_none());
        penetration = penetration.max(-s.bottom_y);
        drift = drift.max((s.pose.translation[2] - initial_z).abs());
    }
    println!("TEST-003 steps=10000 penetration={penetration:.9} m drift={drift:.9} m");
    assert!(penetration <= 0.001, "penetration {penetration}");
    assert!(drift <= 0.001, "drift {drift}");
}

#[test]
fn test_004_twenty_boxes_sixty_seconds() {
    let boxes = (0..20)
        .map(|i| BoxSpec {
            center: [(i % 5) as f32 * 1.2 - 2.4, 2.0 + (i / 5) as f32 * 1.2, 0.0],
            ..BoxSpec::default()
        })
        .collect();
    let mut sim = Simulation::new(Scenario {
        boxes,
        ..Scenario::default()
    })
    .unwrap();
    let ids: Vec<_> = sim.box_ids().collect();
    let mut max_speed = 0.0_f32;
    let mut penetration = 0.0_f32;
    for _ in 0..3600 {
        sim.advance_steps(1).unwrap();
        let mut handles = HashSet::new();
        for &id in &ids {
            let s = sim.box_state(id).unwrap();
            for values in [
                &s.pose.translation[..],
                &s.pose.rotation,
                &s.linear_velocity,
                &s.angular_velocity,
                &s.linear_acceleration,
                &s.angular_acceleration,
            ] {
                assert!(finite(values));
            }
            assert!(s.enabled && handles.insert(s.collider_handle));
            let speed = s.linear_velocity.iter().map(|x| x * x).sum::<f32>().sqrt();
            max_speed = max_speed.max(speed);
            penetration = penetration.max(-s.bottom_y);
        }
        let d = sim.diagnostics();
        assert_eq!((d.bodies, d.colliders), (21, 21));
        let all: Vec<_> = sim.collider_handles().collect();
        assert_eq!(all.len(), 21);
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), 21);
        assert!(d.fault.is_none());
    }
    println!("TEST-004 steps=3600 max_speed={max_speed:.9} m/s penetration={penetration:.9} m");
    assert!(max_speed <= 50.0, "speed {max_speed}");
    assert!(penetration <= 0.005, "penetration {penetration}");
}

#[test]
fn reset_replays_multi_body_collisions_exactly() {
    let boxes = (0..4)
        .map(|i| BoxSpec {
            center: [0.0, 1.5 + i as f32 * 1.1, 0.0],
            ..BoxSpec::default()
        })
        .collect();
    let mut sim = Simulation::new(Scenario {
        seed: 777,
        boxes,
        ..Scenario::default()
    })
    .unwrap();
    let mut reference = Vec::new();
    for _ in 0..1200 {
        sim.advance_steps(1).unwrap();
        reference.push(
            sim.box_ids()
                .map(|id| sim.box_state(id).unwrap())
                .collect::<Vec<_>>(),
        );
    }
    sim.reset();
    for expected in reference {
        sim.advance_steps(1).unwrap();
        let actual: Vec<_> = sim.box_ids().map(|id| sim.box_state(id).unwrap()).collect();
        assert_eq!(actual, expected);
    }
}

#[test]
fn frame_budget_pause_single_step_and_reset_are_reproducible() {
    let scenario = Scenario {
        seed: 42,
        ..Scenario::default()
    };
    let mut sim = Simulation::new(scenario.clone()).unwrap();
    let id = sim.box_ids().next().unwrap();
    let initial = sim.box_state(id).unwrap();
    let frame = sim.advance_frame(10.25 * STEP_SECONDS).unwrap();
    assert_eq!(frame.steps, 8);
    assert!((frame.discarded_seconds - 2.0 * STEP_SECONDS).abs() < 1e-12);
    assert!((frame.alpha - 0.25).abs() < 1e-5);
    assert!((sim.diagnostics().simulated_seconds - 8.0 * STEP_SECONDS).abs() < 1e-12);
    sim.set_paused(true);
    let before = sim.box_state(id).unwrap();
    let rest = sim.diagnostics().accumulator_seconds;
    assert_eq!(sim.advance_frame(1.0).unwrap().steps, 0);
    assert_eq!(sim.box_state(id).unwrap(), before);
    sim.single_step().unwrap();
    let stepped = sim.box_state(id).unwrap();
    assert_eq!(stepped.previous_pose, stepped.pose);
    assert_eq!(sim.diagnostics().steps, 9);
    assert_eq!(sim.diagnostics().accumulator_seconds, rest);
    sim.add_box(BoxSpec {
        center: [4.0, 3.0, 0.0],
        ..BoxSpec::default()
    })
    .unwrap();
    sim.reset();
    assert_eq!(sim.scenario(), &scenario);
    assert_eq!(sim.box_ids().count(), 1);
    assert_eq!(sim.box_state(id).unwrap(), initial);
    assert_eq!(sim.diagnostics().steps, 0);
    assert_eq!(sim.diagnostics().accumulator_seconds, 0.0);
    assert_eq!(sim.diagnostics().discarded_seconds, 0.0);
    assert!(sim.is_paused());
    sim.advance_steps(8).unwrap();
    assert_eq!(sim.box_state(id).unwrap(), before);
}

#[test]
fn timestep_changes_preserve_elapsed_time_and_account_for_each_step() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    let id = sim.box_ids().next().unwrap();
    sim.advance_frame(2.75 * STEP_SECONDS).unwrap();
    let old_remainder = sim.diagnostics().accumulator_seconds;
    sim.set_timestep(STEP_SECONDS / 4.0).unwrap();
    assert_eq!(sim.diagnostics().accumulator_seconds, old_remainder);
    let state = sim.box_state(id).unwrap();
    assert_eq!(state.pose, state.previous_pose);
    sim.set_paused(true);
    let paused = sim.advance_frame(1.0).unwrap();
    assert_eq!(paused.steps, 0);
    assert_eq!(paused.alpha, 1.0);
    sim.single_step().unwrap();
    assert!(
        (sim.diagnostics().simulated_seconds - (2.0 * STEP_SECONDS + STEP_SECONDS / 4.0)).abs()
            < 1e-12
    );
    assert_eq!(sim.diagnostics().accumulator_seconds, old_remainder);
    sim.set_paused(false);
    let result = sim.advance_frame(0.0).unwrap();
    assert_eq!(result.steps, 3);
    assert!(result.alpha < 1e-5);
    assert!((sim.diagnostics().simulated_seconds - 3.0 * STEP_SECONDS).abs() < 1e-12);
    assert_eq!(sim.diagnostics().steps, 6);
    let before = sim.diagnostics();
    for bad in [0.0, -0.01, f64::NAN, f64::INFINITY, 0.00001, 2.0] {
        assert_eq!(
            sim.set_timestep(bad),
            Err(PhysicsError::InvalidConfiguration)
        );
    }
    assert_eq!(sim.diagnostics(), before);
    sim.reset();
    assert_eq!(sim.timestep_seconds(), STEP_SECONDS);
    assert_eq!(sim.diagnostics().simulated_seconds, 0.0);
}

#[test]
fn single_step_requires_pause_and_reset_preserves_pause_or_running() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    let before = sim.diagnostics();
    assert_eq!(sim.single_step(), Err(PhysicsError::NotPaused));
    assert_eq!(sim.diagnostics(), before);
    sim.reset();
    assert!(!sim.is_paused());
    sim.set_paused(true);
    sim.single_step().unwrap();
    sim.reset();
    assert!(sim.is_paused());
    assert_eq!(sim.diagnostics().steps, 0);
    sim.single_step().unwrap();
    assert_eq!(sim.diagnostics().steps, 1);
}

#[test]
fn locks_and_live_solver_controls_apply_and_reset() {
    let b = BoxSpec {
        center: [0.0, 10.0, 0.0],
        linear_velocity: [4.0, 0.0, 0.0],
        angular_velocity_z: 2.0,
        ..BoxSpec::default()
    };
    let mut sim = Simulation::new(Scenario {
        boxes: vec![b],
        ..Scenario::default()
    })
    .unwrap();
    let id = sim.box_ids().next().unwrap();
    let before = sim.box_state(id).unwrap();
    let locks = AxisLocks {
        translation: [true, true, true],
        rotation: [true, true, true],
    };
    sim.set_box_locks(id, locks).unwrap();
    assert_eq!(sim.box_locks(id).unwrap(), locks);
    assert_eq!(sim.box_state(id).unwrap().linear_velocity, [0.0; 3]);
    assert_eq!(sim.box_state(id).unwrap().angular_velocity, [0.0; 3]);
    sim.set_solver_iterations(16).unwrap();
    assert_eq!(sim.solver_iterations(), 16);
    assert_eq!(
        sim.set_solver_iterations(0),
        Err(PhysicsError::InvalidConfiguration)
    );
    assert_eq!(
        sim.set_solver_iterations(MAX_SOLVER_ITERATIONS + 1),
        Err(PhysicsError::InvalidConfiguration)
    );
    assert_eq!(sim.solver_iterations(), 16);
    sim.advance_steps(60).unwrap();
    assert_eq!(sim.box_state(id).unwrap().pose, before.pose);
    sim.set_box_locks(id, AxisLocks::default()).unwrap();
    sim.advance_steps(30).unwrap();
    assert!(sim.box_state(id).unwrap().pose.translation[1] < before.pose.translation[1] - 0.1);
    sim.reset();
    assert_eq!(sim.box_locks(id).unwrap(), AxisLocks::default());
    assert_eq!(sim.solver_iterations(), 8);
}

#[test]
fn floor_material_and_geometry_are_live_and_reset() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    let original = sim.floor_state();
    sim.advance_steps(180).unwrap();
    assert!(!sim.debug_contacts().is_empty());
    let p = FloorProperties {
        half_extents: [10.0, 1.5, 5.0],
        friction: 0.2,
        restitution: 0.7,
    };
    sim.set_floor_properties(p).unwrap();
    let floor = sim.floor_state();
    assert_eq!(floor.properties, p);
    assert_eq!(floor.pose.translation, [0.0, -1.5, 0.0]);
    assert_eq!(floor.collider_handle, original.collider_handle);
    assert!(sim.debug_contacts().is_empty());
    assert_eq!(sim.diagnostics().active_contacts, 0);
    assert_eq!(
        sim.set_floor_properties(FloorProperties {
            friction: f32::NAN,
            ..p
        }),
        Err(PhysicsError::InvalidConfiguration)
    );
    assert_eq!(sim.floor_state(), floor);
    sim.advance_steps(10).unwrap();
    assert!(!sim.debug_contacts().is_empty());
    sim.reset();
    assert_eq!(sim.floor_state(), original);
}

#[test]
fn contacts_are_actual_surface_points_for_floor_and_box() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    sim.advance_steps(180).unwrap();
    let floor = sim.floor_state();
    let id = sim.box_ids().next().unwrap();
    let box_state = sim.box_state(id).unwrap();
    let contacts = sim.debug_contacts();
    assert!(!contacts.is_empty());
    for c in contacts {
        let (floor_point, box_point) = if c.collider1 == floor.collider_handle {
            assert_eq!(c.collider2, box_state.collider_handle);
            (c.point1, c.point2)
        } else {
            assert_eq!(c.collider2, floor.collider_handle);
            assert_eq!(c.collider1, box_state.collider_handle);
            (c.point2, c.point1)
        };
        assert!(floor_point[1].abs() < 0.001, "{floor_point:?}");
        assert!(
            (box_point[1] - box_state.bottom_y).abs() < 0.002,
            "{box_point:?}"
        );
        assert!((floor_point[0] - box_state.pose.translation[0]).abs() <= 0.51);
        assert!((floor_point[2] - box_state.pose.translation[2]).abs() <= 0.51);
        assert!(finite(&c.point1) && finite(&c.point2));
    }
}

#[test]
fn floor_material_change_affects_subsequent_contact_physics() {
    let b = BoxSpec {
        center: [0.0, 0.5, 0.0],
        linear_velocity: [3.0, 0.0, 0.0],
        ..BoxSpec::default()
    };
    let scenario = Scenario {
        boxes: vec![b],
        ..Scenario::default()
    };
    let mut slippery = Simulation::new(scenario.clone()).unwrap();
    let mut grippy = Simulation::new(scenario).unwrap();
    slippery.advance_steps(6).unwrap();
    grippy.advance_steps(6).unwrap();
    assert!(!slippery.debug_contacts().is_empty());
    let p = slippery.floor_state().properties;
    slippery
        .set_floor_properties(FloorProperties { friction: 0.0, ..p })
        .unwrap();
    grippy
        .set_floor_properties(FloorProperties { friction: 2.0, ..p })
        .unwrap();
    slippery.advance_steps(30).unwrap();
    grippy.advance_steps(30).unwrap();
    let a = slippery
        .box_state(slippery.box_ids().next().unwrap())
        .unwrap();
    let b = grippy.box_state(grippy.box_ids().next().unwrap()).unwrap();
    assert!(a.pose.translation[0] > b.pose.translation[0] + 0.1);
}

#[test]
fn live_axis_unlock_allows_depth_and_relocking_stops_it() {
    let b = BoxSpec {
        center: [0.0, 10.0, 0.0],
        ..BoxSpec::default()
    };
    let mut sim = Simulation::new(Scenario {
        boxes: vec![b],
        gravity: [0.0, 0.0, 5.0],
        ..Scenario::default()
    })
    .unwrap();
    let id = sim.box_ids().next().unwrap();
    sim.advance_steps(10).unwrap();
    assert_eq!(sim.box_state(id).unwrap().pose.translation[2], 0.0);
    let unlocked = AxisLocks {
        translation: [false, false, false],
        rotation: [false, false, false],
    };
    sim.set_box_locks(id, unlocked).unwrap();
    sim.advance_steps(30).unwrap();
    let moving = sim.box_state(id).unwrap();
    assert!(moving.pose.translation[2] > 0.5);
    assert!(moving.linear_velocity[2] > 2.0);
    sim.set_box_locks(id, AxisLocks::default()).unwrap();
    assert_eq!(sim.box_state(id).unwrap().linear_velocity[2], 0.0);
    sim.advance_steps(30).unwrap();
    assert_eq!(
        sim.box_state(id).unwrap().pose.translation[2],
        moving.pose.translation[2]
    );
}

#[test]
fn acceleration_uses_new_timestep_and_resized_floor_changes_collisions() {
    let b = BoxSpec {
        center: [3.0, 1.0, 0.0],
        ..BoxSpec::default()
    };
    let mut sim = Simulation::new(Scenario {
        boxes: vec![b],
        ..Scenario::default()
    })
    .unwrap();
    let id = sim.box_ids().next().unwrap();
    let floor = sim.floor_state().properties;
    sim.set_floor_properties(FloorProperties {
        half_extents: [1.0, 1.0, 1.0],
        ..floor
    })
    .unwrap();
    sim.set_timestep(0.05).unwrap();
    sim.advance_steps(1).unwrap();
    assert!((sim.box_state(id).unwrap().linear_acceleration[1] + 9.81).abs() < 1e-4);
    sim.advance_steps(50).unwrap();
    assert!(sim.box_state(id).unwrap().pose.translation[1] < -1.0);
    assert!((sim.diagnostics().simulated_seconds - 51.0 * 0.05).abs() < 1e-12);
}

#[test]
fn frame_remainder_discard_accumulates_and_n_steps_are_unbounded() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    let frame = sim.advance_frame(8.75 * STEP_SECONDS).unwrap();
    assert_eq!(frame.steps, 8);
    assert_eq!(frame.discarded_seconds, 0.0);
    assert!((frame.alpha - 0.75).abs() < 1e-5);
    let next = sim.advance_frame(10.5 * STEP_SECONDS).unwrap();
    assert_eq!(next.steps, 8);
    assert!((next.alpha - 0.25).abs() < 1e-5);
    assert!((next.discarded_seconds - 3.0 * STEP_SECONDS).abs() < 1e-12);
    sim.advance_frame(12.0 * STEP_SECONDS).unwrap();
    assert!((sim.diagnostics().discarded_seconds - 7.0 * STEP_SECONDS).abs() < 1e-12);
    sim.advance_steps(20).unwrap();
    assert_eq!(sim.diagnostics().steps, 44);
    assert_eq!(
        sim.advance_frame(f64::NAN),
        Err(PhysicsError::InvalidElapsed)
    );
}

#[test]
fn interpolation_and_configuration_validation() {
    let a = Pose {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
    };
    let b = Pose {
        translation: [2.0, 4.0, 6.0],
        rotation: [0.0, 0.0, 1.0, 0.0],
    };
    let halfway = a.interpolate(b, 0.5).unwrap();
    assert_eq!(halfway.translation, [1.0, 2.0, 3.0]);
    assert!((halfway.rotation[2].abs() - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    assert_eq!(a.interpolate(b, 2.0).unwrap(), b);
    assert!(a.interpolate(b, f32::NAN).is_none());
    assert!(matches!(
        Simulation::new(Scenario {
            gravity: [0.0, f32::NAN, 0.0],
            ..Scenario::default()
        }),
        Err(PhysicsError::InvalidConfiguration)
    ));
    for hz in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(matches!(
            Simulation::new(Scenario {
                static_contact_frequency_hz: Some(hz),
                ..Scenario::default()
            }),
            Err(PhysicsError::InvalidConfiguration)
        ));
    }
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    for prediction in [-0.1, f32::NAN, f32::INFINITY] {
        assert_eq!(
            sim.add_box(BoxSpec {
                soft_ccd_prediction: prediction,
                ..BoxSpec::default()
            }),
            Err(PhysicsError::InvalidConfiguration)
        );
    }
    assert_eq!(
        sim.add_box(BoxSpec {
            mass: 0.0,
            ..BoxSpec::default()
        }),
        Err(PhysicsError::InvalidConfiguration)
    );
    assert_eq!(
        sim.add_box(BoxSpec {
            linear_velocity: [0.0, 0.0, 1.0],
            ..BoxSpec::default()
        }),
        Err(PhysicsError::InvalidConfiguration)
    );
}

#[test]
fn diagnostics_are_read_only() {
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    sim.advance_steps(180).unwrap();
    let id = sim.box_ids().next().unwrap();
    let before = sim.box_state(id).unwrap();
    let diagnostic = sim.diagnostics();
    let contacts = sim.debug_contacts();
    assert_eq!(diagnostic.bodies, 2);
    assert_eq!(diagnostic.colliders, 2);
    assert!(diagnostic.active_contacts > 0);
    assert!(diagnostic.islands > 0);
    assert!(!contacts.is_empty());
    assert!(
        contacts
            .iter()
            .all(|c| finite(&c.normal) && c.signed_distance.is_finite())
    );
    assert_eq!(sim.box_state(id).unwrap(), before);
    assert_eq!(sim.diagnostics(), diagnostic);
}

#[test]
fn live_properties_change_motion_and_reset_restores_scenario() {
    let b = BoxSpec {
        center: [0.0, 10.0, 0.0],
        linear_velocity: [4.0, 0.0, 0.0],
        ..BoxSpec::default()
    };
    let scenario = Scenario {
        boxes: vec![b],
        ..Scenario::default()
    };
    let mut baseline = Simulation::new(scenario.clone()).unwrap();
    let mut sim = Simulation::new(scenario).unwrap();
    let id = sim.box_ids().next().unwrap();
    let initial_properties = sim.box_properties(id).unwrap();
    let properties = BoxProperties {
        friction: 0.1,
        restitution: 0.2,
        linear_damping: 2.0,
        angular_damping: 1.0,
        ccd: true,
    };
    sim.set_gravity([0.0; 3]).unwrap();
    sim.set_box_properties(id, properties).unwrap();
    assert_eq!(sim.box_properties(id).unwrap(), properties);
    assert_eq!(sim.gravity(), [0.0; 3]);
    assert_eq!(
        sim.set_gravity([f32::INFINITY, 0.0, 0.0]),
        Err(PhysicsError::InvalidConfiguration)
    );
    assert_eq!(
        sim.set_box_properties(
            id,
            BoxProperties {
                friction: -1.0,
                ..properties
            }
        ),
        Err(PhysicsError::InvalidConfiguration)
    );
    sim.advance_steps(60).unwrap();
    baseline.advance_steps(60).unwrap();
    let changed = sim.box_state(id).unwrap();
    let original = baseline.box_state(id).unwrap();
    assert!(changed.linear_velocity[0] < original.linear_velocity[0]);
    assert!(changed.pose.translation[1] > original.pose.translation[1]);
    sim.reset();
    assert_eq!(sim.box_properties(id).unwrap(), initial_properties);
    assert_eq!(sim.gravity(), [0.0, -9.81, 0.0]);
    sim.advance_steps(60).unwrap();
    assert_eq!(sim.box_state(id).unwrap(), original);
}
