use flex_softbody::{
    CreatureInput, NODE_RADIUS, REST_RADIUS, SoftPlaygroundWorld,
};

#[test]
fn landing_conserves_volume_bulges_in_3d_z_and_stays_finite() {
    let mut sim = SoftPlaygroundWorld::new();
    let mut max_z_half_span = 0.0_f32;

    for _ in 0..300 {
        sim.step().expect("substeps should remain finite during drop");
        let t = sim.telemetry();
        assert!(t.com.iter().all(|v| v.is_finite()));
        assert!(t.com_vel.iter().all(|v| v.is_finite()));
        assert!(t.volume_ratio.is_finite());
        assert!(t.z_half_span.is_finite());
        assert!(t.y_half_span.is_finite());
        max_z_half_span = max_z_half_span.max(t.z_half_span);
    }

    let t = sim.telemetry();
    assert!(
        (0.80..=1.20).contains(&t.volume_ratio),
        "expected rest volume conservation within 20%, got {}",
        t.volume_ratio
    );
    assert!(
        max_z_half_span > REST_RADIUS + NODE_RADIUS + 0.015,
        "expected 3D lateral Z bulge on impact above {}, got {}",
        REST_RADIUS + NODE_RADIUS + 0.015,
        max_z_half_span
    );

    let mesh = sim.render_mesh(1.0);
    assert_eq!(mesh.len(), 1280 * 3);
}

#[test]
fn rolling_tilts_hinged_seesaw_and_inflate_tips_counterweight() {
    let mut sim = SoftPlaygroundWorld::new();
    sim.place_creature([9.3, 2.2, 0.0]);
    let initial_cw = sim.telemetry().counterweight_pos;

    for _ in 0..45 {
        sim.step().expect("settle on seesaw");
    }

    sim.set_input(CreatureInput {
        move_x: 1.0,
        inflate: true,
        ..Default::default()
    });
    let mut max_abs_angle = 0.0_f32;
    let mut max_cw_disp = 0.0_f32;
    for _ in 0..240 {
        sim.step().expect("roll across seesaw");
        let t = sim.telemetry();
        max_abs_angle = max_abs_angle.max(t.seesaw_angle.abs());
        let dx = t.counterweight_pos[0] - initial_cw[0];
        let dy = t.counterweight_pos[1] - initial_cw[1];
        let dz = t.counterweight_pos[2] - initial_cw[2];
        max_cw_disp = max_cw_disp.max((dx * dx + dy * dy + dz * dz).sqrt());
    }

    assert!(
        max_abs_angle > 0.05,
        "expected seesaw hinge angle > 0.05 rad, got {}",
        max_abs_angle
    );
    assert!(
        max_cw_disp > 0.05,
        "expected counterweight displacement > 0.05 m, got {}",
        max_cw_disp
    );
}

#[test]
fn soften_squeezes_through_narrow_funnel_without_collider_swap() {
    let mut rigid_attempt = SoftPlaygroundWorld::new();
    rigid_attempt.place_creature([16.0, 2.0, 0.0]);
    rigid_attempt.set_input(CreatureInput {
        move_x: 1.0,
        soften: false,
        ..Default::default()
    });
    for _ in 0..360 {
        rigid_attempt.step().expect("rigid funnel attempt");
    }
    assert!(
        rigid_attempt.com()[0] < 21.0,
        "unsoftened creature should block before exiting 0.46 m chute, com.x={}",
        rigid_attempt.com()[0]
    );

    let mut soft_attempt = SoftPlaygroundWorld::new();
    soft_attempt.place_creature([16.0, 2.0, 0.0]);
    soft_attempt.set_input(CreatureInput {
        move_x: 1.0,
        soften: true,
        ..Default::default()
    });
    for _ in 0..480 {
        soft_attempt.step().expect("soften squeeze attempt");
    }
    assert!(
        soft_attempt.com()[0] > 21.8,
        "softened creature should squeeze out past x=21.8, got com.x={}",
        soft_attempt.com()[0]
    );
}

#[test]
fn sticky_bonds_hold_against_gravity_and_break_under_overload() {
    let mut sim = SoftPlaygroundWorld::new();
    sim.place_creature([29.35, 2.0, 0.0]);
    sim.set_input(CreatureInput {
        move_x: 1.0,
        move_y: 1.0,
        sticky: true,
        ..Default::default()
    });

    let mut max_bonds = 0_usize;
    let mut held_height = 0.0_f32;
    for _ in 0..220 {
        sim.step().expect("sticky wall climb");
        let t = sim.telemetry();
        max_bonds = max_bonds.max(t.bond_count);
        held_height = held_height.max(t.com[1]);
    }
    let post_climb = sim.telemetry();
    assert!(
        max_bonds >= 2,
        "expected >= 2 simultaneous adhesion bonds on climb wall, got {}",
        max_bonds
    );
    assert!(
        post_climb.bond_count >= 1 && post_climb.com[1] >= 1.85,
        "expected sticky bonds to hold height >= 1.85 against gravity (bonds={}, y={})",
        post_climb.bond_count,
        post_climb.com[1]
    );

    sim.set_input(CreatureInput::default());
    for _ in 0..90 {
        sim.step().expect("release sticky drop");
    }
    let after_release = sim.telemetry();
    assert_eq!(after_release.bond_count, 0);
    assert!(
        after_release.com[1] < post_climb.com[1] - 0.35,
        "expected creature to fall after releasing sticky (before={}, after={})",
        post_climb.com[1],
        after_release.com[1]
    );
}

#[test]
fn reset_is_deterministic() {
    let run_sequence = |sim: &mut SoftPlaygroundWorld| {
        for step in 0..120 {
            let input = match step {
                0..=39 => CreatureInput {
                    move_x: 1.0,
                    ..Default::default()
                },
                40..=79 => CreatureInput {
                    move_x: 1.0,
                    jump: true,
                    inflate: true,
                    ..Default::default()
                },
                _ => CreatureInput {
                    move_x: -0.5,
                    soften: true,
                    ..Default::default()
                },
            };
            sim.set_input(input);
            sim.step().expect("deterministic step");
        }
    };

    let mut a = SoftPlaygroundWorld::new();
    run_sequence(&mut a);
    a.reset();
    run_sequence(&mut a);

    let mut b = SoftPlaygroundWorld::new();
    run_sequence(&mut b);

    assert_eq!(a.node_positions(), b.node_positions());
    assert_eq!(a.bodies(1.0), b.bodies(1.0));
}

#[test]
fn inflate_slam_shatters_bonded_brick_wall() {
    let mut sim = SoftPlaygroundWorld::new();
    for _ in 0..60 {
        sim.step().expect("resting brick wall stays intact");
    }
    assert_eq!(
        sim.telemetry().broken_brick_bonds,
        0,
        "resting gravity must not break calibrated brick mortar bonds"
    );

    sim.place_creature([42.2, 0.85, 0.0]);
    sim.set_input(CreatureInput {
        move_x: 1.0,
        inflate: true,
        ..Default::default()
    });
    for _ in 0..180 {
        sim.step().expect("inflate slam into brick wall");
    }
    let broken = sim.telemetry().broken_brick_bonds;
    let max_brick_x = sim
        .fragile_brick_positions()
        .into_iter()
        .map(|p| p[0])
        .fold(f32::MIN, f32::max);
    assert!(
        broken >= 2,
        "expected >= 2 broken brick bonds on slam, got {broken}"
    );
    assert!(
        max_brick_x > 45.2,
        "expected shattered bricks pushed past x=45.2, max_brick_x={max_brick_x}"
    );
}

#[test]
fn water_basin_floats_inflated_creature_and_soften_dives_under_weir() {
    let mut sim = SoftPlaygroundWorld::new();
    sim.place_creature([49.8, 1.6, 0.0]);
    sim.set_input(CreatureInput {
        inflate: true,
        ..Default::default()
    });
    for _ in 0..180 {
        sim.step().expect("float inside water basin");
    }
    let t_float = sim.telemetry();
    assert!(
        t_float.submerged_nodes > 0,
        "expected submerged nodes while floating in basin"
    );
    assert!(
        t_float.com[1] > 1.15,
        "expected inflated creature to float above y=1.15, got {}",
        t_float.com[1]
    );

    sim.set_input(CreatureInput {
        move_x: 1.0,
        soften: true,
        ..Default::default()
    });
    let mut min_y = f32::MAX;
    for _ in 0..300 {
        sim.step().expect("dive and swim under weir");
        min_y = min_y.min(sim.com()[1]);
    }
    let t_dive = sim.telemetry();
    assert!(
        min_y < 0.80,
        "expected soften mode to sink below y=0.80, min_y={min_y}"
    );
    assert!(
        t_dive.com[0] > 53.0,
        "expected softened creature to swim under weir past x=53.0, got com.x={}",
        t_dive.com[0]
    );
}
