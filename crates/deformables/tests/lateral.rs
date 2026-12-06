use deformables_experiment::lateral::{
    Disturbance, measure_automatic_tearing, measure_drift, measure_ground_contact,
    measure_rigid_impact, measure_tear_independence,
};

#[test]
fn z_springs_reduce_kick_and_sustained_particle_drift_without_locking_xy() {
    for disturbance in [
        Disturbance::Uniform,
        Disturbance::Localized,
        Disturbance::Continuous,
    ] {
        let free = measure_drift(false, disturbance, 1.0).unwrap();
        let controlled = measure_drift(true, disturbance, 1.0).unwrap();
        assert!(free.max_particle_z > 0.1);
        assert!(controlled.max_particle_z > 0.001, "this is not a hard lock");
        assert!(
            controlled.max_particle_z < free.max_particle_z * 0.1,
            "{disturbance:?}: free {free:?}, controlled {controlled:?}"
        );
        assert!(controlled.max_center_z < free.max_center_z * 0.1);
        assert!(controlled.final_center.x > 1.0);
        assert!(controlled.final_center.y < -7.0);
        assert!((controlled.final_center.x - free.final_center.x).abs() < 0.01);
        assert!((controlled.final_center.y - free.final_center.y).abs() < 0.01);
        if matches!(disturbance, Disturbance::Continuous) {
            // Static spring deflection: F/k = (0.05 kg * 1 m/s²) / (2 N/m).
            assert!((controlled.final_center.z - 0.025).abs() < 0.003);
        }
    }
    let rest = measure_drift(true, Disturbance::Uniform, 0.0).unwrap();
    assert!(rest.max_particle_z < 0.001, "unforced drift: {rest:?}");
}

#[test]
fn lateral_control_is_exercised_by_an_off_center_dynamic_box_impact() {
    let free = measure_rigid_impact(false).unwrap();
    let controlled = measure_rigid_impact(true).unwrap();
    for measurement in [&free, &controlled] {
        assert!(measurement.contact_steps > 0, "{measurement:?}");
        assert!(
            measurement.max_manifold_penetration.is_some(),
            "{measurement:?}"
        );
        assert!(measurement.max_radius_change > 0.01, "{measurement:?}");
        assert!(measurement.final_soft_center.x > 0.05, "{measurement:?}");
        assert!(measurement.final_box_velocity.x < 2.4, "{measurement:?}");
        assert!(measurement.max_particle_speed < 50.0, "{measurement:?}");
        assert!(measurement.max_box_speed < 50.0, "{measurement:?}");
        assert!(measurement.max_box_z_drift < 0.001, "{measurement:?}");
    }
    assert!(free.max_particle_z > 0.001, "{free:?}");
    assert!(controlled.max_particle_z > 0.001, "{controlled:?}");
    assert!(
        controlled.max_particle_z < free.max_particle_z,
        "free {free:?}, controlled {controlled:?}"
    );
    let repeated = measure_rigid_impact(true).unwrap();
    assert_eq!(controlled.contact_steps, repeated.contact_steps);
    assert!((controlled.final_soft_center - repeated.final_soft_center).length() < 1.0e-5);
    assert!((controlled.final_box_velocity - repeated.final_box_velocity).length() < 1.0e-5);
}

#[test]
fn lateral_control_remains_finite_and_limits_drift_during_sustained_floor_contact() {
    let free = measure_ground_contact(false).unwrap();
    let controlled = measure_ground_contact(true).unwrap();
    for measurement in [&free, &controlled] {
        assert!(measurement.contact_steps > 1000, "{measurement:?}");
        assert!(measurement.contact_steps_last_600 > 550, "{measurement:?}");
        assert!(
            measurement.min_surface_clearance < measurement.combined_contact_skin + 0.02,
            "{measurement:?}"
        );
        assert!(measurement.max_skin_penetration < 0.1, "{measurement:?}");
        assert!(measurement.max_particle_speed < 50.0, "{measurement:?}");
        assert!(measurement.final_center.y > 0.0, "{measurement:?}");
    }
    assert!(free.max_particle_z > 0.01, "{free:?}");
    assert!(controlled.max_particle_z > 0.001, "{controlled:?}");
    assert!(
        controlled.max_particle_z < free.max_particle_z * 0.5,
        "free {free:?}, controlled {controlled:?}"
    );
    assert!(
        controlled.max_center_z < free.max_center_z * 0.5,
        "free {free:?}, controlled {controlled:?}"
    );
}

#[test]
fn strain_threshold_automatically_tears_pulled_cloth_without_losing_surface_or_mass() {
    let intact = measure_automatic_tearing(false).unwrap();
    let torn = measure_automatic_tearing(true).unwrap();
    assert_eq!(intact.events, 0);
    assert_eq!(intact.pieces, 1);
    assert_eq!(intact.particles, 32);
    assert_eq!(intact.triangles, intact.initial_triangles);
    assert!(torn.events > 0);
    assert!(torn.torn_edges > 0);
    assert!((1..=180).contains(&torn.first_event_tick.unwrap()));
    assert!(torn.pieces >= 2);
    assert!(torn.particles > intact.particles);
    assert_eq!(torn.initial_triangles, intact.initial_triangles);
    assert_eq!(torn.triangles, torn.initial_triangles);
    assert!((torn.mass - torn.initial_mass).abs() < 0.0001);
    assert!((torn.driven_position - intact.driven_position).length() < 0.001);
}

#[test]
fn automatically_torn_cloth_responds_independently_to_z_impulse() {
    let result = measure_tear_independence().unwrap();
    println!("{result:?}");
    assert!(
        result.max_impulsed_particle_delta_z > 0.001,
        "impulsed piece did not move more than 1 mm in Z: {result:?}"
    );
    assert!(
        result.max_other_particle_delta_z <= 0.000_001,
        "another piece differed from the control by more than 1 um in Z: {result:?}"
    );
    assert_eq!(result, measure_tear_independence().unwrap());
}
