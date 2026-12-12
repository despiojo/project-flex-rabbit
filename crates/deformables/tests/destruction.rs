use deformables_experiment::destruction::{
    WALL_BREAK_THRESHOLD, WALL_GENTLE_SPEED, WALL_IMPACT_SPEED, measure_bonded_impact,
    measure_wall_impact,
};

#[test]
fn bonded_fragments_survive_gentle_impact_but_break_under_a_larger_impulse() {
    let gentle = measure_bonded_impact(0.4, Some(0.1)).unwrap();
    let breaking = measure_bonded_impact(6.0, Some(0.1)).unwrap();
    let unbreakable = measure_bonded_impact(6.0, None).unwrap();

    for result in [&gentle, &breaking, &unbreakable] {
        assert!(result.contact_steps > 0, "{result:?}");
        assert!(result.max_manifold_penetration.is_some(), "{result:?}");
        assert_eq!(result.fragment_count, 3);
        assert_eq!(result.fragment_collider_count, result.fragment_count);
        assert!((result.fragment_mass - 3.0).abs() < 0.001, "{result:?}");
        assert!(result.max_intact_anchor_error < 0.05, "{result:?}");
        assert!(result.max_fragment_z < 0.001, "{result:?}");
        assert!(result.max_projectile_z < 0.001, "{result:?}");
        assert!(result.max_fragment_speed < 50.0, "{result:?}");
        assert!(result.max_projectile_speed < 50.0, "{result:?}");
    }
    assert!(gentle.events.is_empty(), "{gentle:?}");
    assert_eq!(gentle.remaining_bonds, 2);
    assert!(unbreakable.events.is_empty(), "{unbreakable:?}");
    assert_eq!(unbreakable.remaining_bonds, 2);
    assert!(!breaking.events.is_empty(), "{breaking:?}");
    assert_eq!(breaking.remaining_bonds + breaking.events.len(), 2);
    assert!(
        breaking
            .events
            .iter()
            .all(|event| event.linear_impulse > 0.1),
        "{breaking:?}"
    );
    assert!(breaking.max_broken_anchor_separation > 0.05, "{breaking:?}");
}

#[test]
fn bonded_impact_rebuilds_to_the_same_events_and_final_state() {
    let first = measure_bonded_impact(6.0, Some(0.1)).unwrap();
    let second = measure_bonded_impact(6.0, Some(0.1)).unwrap();
    assert_eq!(
        first
            .events
            .iter()
            .map(|event| (event.tick, event.bond))
            .collect::<Vec<_>>(),
        second
            .events
            .iter()
            .map(|event| (event.tick, event.bond))
            .collect::<Vec<_>>()
    );
    for (a, b) in first
        .final_fragment_positions
        .iter()
        .zip(&second.final_fragment_positions)
    {
        assert!((*a - *b).length() < 1.0e-5);
    }
    assert!((first.final_projectile_velocity - second.final_projectile_velocity).length() < 1.0e-5);
}

#[test]
fn bonded_impact_rejects_invalid_inputs_and_does_not_break_at_rest() {
    assert!(measure_bonded_impact(f32::NAN, Some(0.3)).is_err());
    assert!(measure_bonded_impact(-1.0, Some(0.3)).is_err());
    assert!(measure_bonded_impact(3.0, Some(f32::INFINITY)).is_err());
    assert!(measure_bonded_impact(3.0, Some(-0.1)).is_err());
    let resting = measure_bonded_impact(0.0, Some(0.0)).unwrap();
    assert_eq!(resting.contact_steps, 0);
    assert!(resting.events.is_empty(), "{resting:?}");
    assert_eq!(resting.remaining_bonds, 2);
}

#[test]
fn wall_ccd_limits_penetration_and_fracture_releases_the_top_course() {
    let threshold = Some(WALL_BREAK_THRESHOLD);
    let intact = measure_wall_impact(WALL_IMPACT_SPEED, None, true).unwrap();
    let broken = measure_wall_impact(WALL_IMPACT_SPEED, threshold, true).unwrap();
    let discrete = measure_wall_impact(WALL_IMPACT_SPEED, threshold, false).unwrap();

    for run in [&intact, &broken, &discrete] {
        assert!(run.contact_steps > 0, "{run:?}");
        assert_eq!((run.fragment_count, run.fragment_collider_count), (6, 6));
        assert_eq!(run.fragment_mass, 6.0);
        assert!((run.final_momentum_x - run.initial_momentum_x).abs() < 0.001);
        assert!(run.max_intact_anchor_error < 0.01);
        assert!(run.max_fragment_z.max(run.max_projectile_z) < 0.001);
    }
    assert!(discrete.max_manifold_penetration.unwrap() >= 0.01);
    assert!(discrete.events.is_empty());
    assert_eq!(discrete.remaining_bonds, 7);
    assert!(intact.max_manifold_penetration.unwrap() < 0.01);
    assert!(broken.max_manifold_penetration.unwrap() < 0.01);
    assert_eq!(intact.remaining_bonds, 7);
    assert!(intact.events.is_empty());
    assert!(intact.max_joint_linear_impulse > WALL_BREAK_THRESHOLD);
    // The three overloaded bonds cut all load paths from the top course to the base.
    assert_eq!(
        broken.events.iter().map(|e| e.bond).collect::<Vec<_>>(),
        [2, 3, 5]
    );
    assert!(
        broken
            .events
            .iter()
            .all(|e| e.tick == broken.events[0].tick && e.linear_impulse > WALL_BREAK_THRESHOLD)
    );
    assert_eq!(broken.remaining_bonds, 4);
    assert!(broken.max_broken_anchor_separation > 0.05);
    assert!(broken.broken_neighbour_contact_steps > 0);
}

#[test]
fn wall_threshold_preserves_resting_and_gently_loaded_bonds() {
    let threshold = Some(WALL_BREAK_THRESHOLD);
    let resting = measure_wall_impact(0.0, threshold, true).unwrap();
    let gentle = measure_wall_impact(WALL_GENTLE_SPEED, threshold, true).unwrap();
    let gentle_control = measure_wall_impact(WALL_GENTLE_SPEED, None, true).unwrap();
    assert_eq!(resting.contact_steps, 0);
    assert!(resting.events.is_empty());
    assert_eq!(resting.remaining_bonds, 7);
    assert_eq!(gentle, gentle_control);
    assert!(gentle.contact_steps > 0 && gentle.events.is_empty());
    assert_eq!(gentle.remaining_bonds, 7);
    assert!(gentle.max_joint_linear_impulse < WALL_BREAK_THRESHOLD);
    assert!(gentle.max_manifold_penetration.unwrap() < 0.01);
}

#[test]
fn wall_fracture_repeats_with_the_same_events_and_state() {
    let run = || measure_wall_impact(WALL_IMPACT_SPEED, Some(WALL_BREAK_THRESHOLD), true).unwrap();
    assert_eq!(run(), run());
}
