use deformables_experiment::destruction::measure_bonded_impact;

#[test]
fn bonded_fragments_survive_gentle_impact_but_break_under_a_larger_impulse() {
    let gentle = measure_bonded_impact(0.4, Some(0.3)).unwrap();
    let breaking = measure_bonded_impact(3.0, Some(0.3)).unwrap();
    let unbreakable = measure_bonded_impact(3.0, None).unwrap();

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
            .all(|event| event.linear_impulse > 0.3),
        "{breaking:?}"
    );
    assert!(breaking.max_broken_anchor_separation > 0.05, "{breaking:?}");
}

#[test]
fn bonded_impact_rebuilds_to_the_same_events_and_final_state() {
    let first = measure_bonded_impact(3.0, Some(0.3)).unwrap();
    let second = measure_bonded_impact(3.0, Some(0.3)).unwrap();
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
