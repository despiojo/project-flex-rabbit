use flex_softbody::{
    BodyKind, CreatureInput, NODE_RADIUS, REST_RADIUS, SoftPlaygroundWorld,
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

#[test]
fn wavemaker_oscillates_and_separates_three_buoyancy_densities() {
    let mut sim = SoftPlaygroundWorld::new();
    let mut min_wm_x = f32::MAX;
    let mut max_wm_x = f32::MIN;
    for _ in 0..240 {
        sim.step().expect("wavemaker and buoyancy step");
        let x = sim.telemetry().wavemaker_x;
        assert!(x.is_finite());
        min_wm_x = min_wm_x.min(x);
        max_wm_x = max_wm_x.max(x);
    }
    assert!(
        max_wm_x - min_wm_x > 0.45,
        "expected kinematic wavemaker sweep > 0.45 m, got {}",
        max_wm_x - min_wm_x
    );

    let bodies = sim.bodies(1.0);
    let y_of = |kind: BodyKind| -> f32 {
        bodies
            .iter()
            .find(|b| b.kind == kind)
            .expect("missing buoyancy body")
            .position[1]
    };
    let wood_y = y_of(BodyKind::WoodFloat);
    let rubber_y = y_of(BodyKind::RubberBuoy);
    let iron_y = y_of(BodyKind::IronAnchor);
    assert!(
        wood_y > rubber_y,
        "expected WoodFloat ({wood_y}) to float above RubberBuoy ({rubber_y})"
    );
    assert!(
        rubber_y > iron_y + 0.35,
        "expected RubberBuoy ({rubber_y}) to remain at least 0.35 m above IronAnchor ({iron_y})"
    );
}

#[test]
fn tearable_bridge_holds_resting_weight_and_snaps_under_inflate_slam() {
    let mut sim = SoftPlaygroundWorld::new();
    for _ in 0..120 {
        sim.step().expect("bridge settles gently under gravity");
    }
    assert_eq!(
        sim.telemetry().broken_bridge_links,
        0,
        "resting gravity must not tear calibrated suspension bridge links"
    );

    sim.place_creature([61.5, 3.0, 0.0]);
    sim.set_input(CreatureInput {
        move_x: 0.4,
        inflate: true,
        ..Default::default()
    });
    for _ in 0..180 {
        sim.step().expect("inflate slam onto suspension bridge");
    }
    let broken = sim.telemetry().broken_bridge_links;
    let min_plank_y = sim
        .bodies(1.0)
        .into_iter()
        .filter(|b| b.kind == BodyKind::BridgePlank)
        .map(|b| b.position[1])
        .fold(f32::MAX, f32::min);
    assert!(
        broken >= 1,
        "expected >= 1 broken bridge link under inflate slam, got {broken}"
    );
    assert!(
        min_plank_y < 0.8,
        "expected at least one torn BridgePlank to drop below y=0.8, min_plank_y={min_plank_y}"
    );
}

#[test]
fn wind_vortex_swirls_and_companion_campaign_stages_work() {
    let mut sim = SoftPlaygroundWorld::new();
    sim.load_stage(2);
    assert_eq!(sim.stage_info().index, 2);
    assert!(!sim.stage_won());

    sim.place_creature([71.8, 3.0, 0.0]);
    sim.set_input(CreatureInput {
        soften: true,
        ..Default::default()
    });
    let mut max_vortex_nodes = 0_usize;
    for _ in 0..180 {
        sim.step().expect("wind vortex and companion step");
        let t = sim.telemetry();
        max_vortex_nodes = max_vortex_nodes.max(t.vortex_active_nodes);
    }
    assert!(
        max_vortex_nodes >= 10,
        "expected >= 10 softbody nodes inside wind vortex, got {max_vortex_nodes}"
    );

    let comp = sim.companion_com();
    assert!(comp.iter().all(|v| v.is_finite()));
    assert!(
        (66.0..=81.0).contains(&comp[0]) && comp[1] > 1.2,
        "expected companion on Zone 8 deck, got {comp:?}"
    );
    assert_eq!(sim.companion_render_mesh(1.0).len(), 1280 * 3);

    let (goal_c, _) = sim.goal_bounds();
    sim.place_creature(goal_c);
    sim.step().expect("check stage goal");
    assert!(sim.stage_won(), "expected placing creature inside goal_bounds to win stage");
}

#[test]
fn jump_fires_immediately_on_press_and_supports_variable_height() {
    let settle_on_floor = || {
        let mut s = SoftPlaygroundWorld::new();
        s.place_creature([-2.0, 0.70, 0.0]);
        for _ in 0..35 {
            s.step().expect("settle on floor");
        }
        s
    };

    let mut short_hop = settle_on_floor();
    let mut full_jump = settle_on_floor();

    // Instant launch within 1 frame of pressing jump (while still held!)
    full_jump.set_input(CreatureInput {
        jump: true,
        ..Default::default()
    });
    full_jump.step().expect("immediate launch step");
    assert!(
        full_jump.com_vel().y > 4.5,
        "expected immediate upward jump velocity on first press frame, got vy={}",
        full_jump.com_vel().y
    );

    // Early release after 2 frames vs holding jump for 45 frames
    short_hop.set_input(CreatureInput {
        jump: true,
        ..Default::default()
    });
    for _ in 0..2 {
        short_hop.step().expect("short hop press");
    }
    short_hop.set_input(CreatureInput::default());

    let mut short_apex = f32::MIN;
    let mut full_apex = f32::MIN;
    for step in 0..45 {
        if step > 0 {
            short_hop.step().expect("short hop flight");
            full_jump.step().expect("full jump flight");
        }
        short_apex = short_apex.max(short_hop.com()[1]);
        full_apex = full_apex.max(full_jump.com()[1]);
    }
    assert!(
        full_apex > short_apex + 0.35,
        "expected holding jump ({full_apex}) to reach > 0.35 m higher than early release ({short_apex})"
    );
}

#[test]
fn coyote_time_and_jump_buffer_trigger_clean_jumps() {
    // 1. Jump buffer: pressing jump slightly before touching down launches cleanly upon landing
    let mut buffered = SoftPlaygroundWorld::new();
    buffered.place_creature([-2.0, 0.78, 0.0]);
    for _ in 0..6 {
        buffered.step().expect("initial drop");
    }
    buffered.set_input(CreatureInput {
        jump: true,
        ..Default::default()
    });
    let mut max_vy_after_touchdown = f32::MIN;
    for _ in 0..18 {
        buffered.step().expect("buffered landing and jump");
        max_vy_after_touchdown = max_vy_after_touchdown.max(buffered.com_vel().y);
    }
    assert!(
        max_vy_after_touchdown > 4.5,
        "expected buffered pre-landing press to trigger full upward launch (max_vy={max_vy_after_touchdown})"
    );

    // 2. Coyote time: rolling briskly off the clean left edge of the main floor (x=-8.0, y_top=0.0)
    let mut coyote = SoftPlaygroundWorld::new();
    coyote.place_creature([-7.1, 0.65, 0.0]);
    coyote.set_input(CreatureInput {
        move_x: -1.0,
        ..Default::default()
    });
    while coyote.telemetry().contact_count == 0 && coyote.telemetry().steps < 20 {
        coyote.step().expect("touch down before ledge");
    }
    assert!(
        coyote.telemetry().contact_count > 0,
        "expected ground contact before walking off ledge"
    );
    while coyote.telemetry().contact_count > 0 && coyote.telemetry().steps < 90 {
        coyote.step().expect("roll off left ledge");
    }
    assert_eq!(
        coyote.telemetry().contact_count,
        0,
        "expected creature to become airborne past x=-8.0 ledge (x={})",
        coyote.com()[0]
    );
    // Two frames after leaving ground (within 110 ms coyote window), press jump!
    for _ in 0..2 {
        coyote.step().expect("airborne within coyote window");
    }
    coyote.set_input(CreatureInput {
        move_x: -1.0,
        jump: true,
        ..Default::default()
    });
    coyote.step().expect("coyote jump");
    assert!(
        coyote.com_vel().y > 4.5,
        "expected coyote-time jump to trigger after leaving ledge, got vy={}",
        coyote.com_vel().y
    );
}

#[test]
fn ground_braking_stops_rolling_and_turnaround_reverses_quickly() {
    let mut sim = SoftPlaygroundWorld::new();
    sim.place_creature([-5.8, 0.65, 0.0]);
    for _ in 0..30 {
        sim.step().expect("settle");
    }
    sim.set_input(CreatureInput {
        move_x: 1.0,
        ..Default::default()
    });
    for _ in 0..45 {
        sim.step().expect("accelerate right");
    }
    let vx_cruise = sim.com_vel().x;
    assert!(
        vx_cruise > 2.2 && vx_cruise < 4.1,
        "expected deliberate heavy cruise vx in (2.2, 4.1), got {vx_cruise}"
    );

    // Braking: releasing movement input stops sliding briskly
    let mut brake = sim;
    brake.set_input(CreatureInput::default());
    for _ in 0..20 {
        brake.step().expect("brake to stop");
    }
    assert!(
        brake.com_vel().x.abs() < 0.75,
        "expected ground braking to drop vx below 0.75 within 0.33s, got {}",
        brake.com_vel().x
    );

    // Turnaround: reversing direction flips velocity sharply
    let mut turn = SoftPlaygroundWorld::new();
    turn.place_creature([-5.8, 0.65, 0.0]);
    for _ in 0..30 {
        turn.step().expect("settle");
    }
    turn.set_input(CreatureInput {
        move_x: 1.0,
        ..Default::default()
    });
    for _ in 0..45 {
        turn.step().expect("build rightward speed");
    }
    turn.set_input(CreatureInput {
        move_x: -1.0,
        ..Default::default()
    });
    for _ in 0..18 {
        turn.step().expect("turnaround left");
    }
    assert!(
        turn.com_vel().x < -1.5,
        "expected turnaround boost to reverse vx < -1.5 within 0.30s, got {}",
        turn.com_vel().x
    );
}

#[test]
fn sticky_wall_jump_launches_away_from_wall_and_water_hop_exits_basin() {
    // 1. Sticky wall jump from climb wall at x=30.4
    let mut wall = SoftPlaygroundWorld::new();
    wall.place_creature([29.35, 2.0, 0.0]);
    wall.set_input(CreatureInput {
        move_x: 1.0,
        move_y: 1.0,
        sticky: true,
        ..Default::default()
    });
    for _ in 0..120 {
        wall.step().expect("latch onto climb wall");
    }
    assert!(
        wall.telemetry().bond_count >= 1,
        "expected active sticky bonds before wall jump"
    );
    wall.set_input(CreatureInput {
        move_x: 1.0,
        sticky: true,
        jump: true,
        ..Default::default()
    });
    wall.step().expect("execute sticky wall jump");
    let v = wall.com_vel();
    assert!(
        v.x < -1.5 && v.y > 4.0,
        "expected sticky wall-jump away from right wall (-x, +y), got {v:?}"
    );
    assert_eq!(wall.telemetry().bond_count, 0, "wall jump must release bonds");

    // 2. Water-surface hop in Zone 6b basin
    let mut water = SoftPlaygroundWorld::new();
    water.place_creature([53.9, 1.40, 0.0]);
    water.set_input(CreatureInput {
        inflate: true,
        ..Default::default()
    });
    for _ in 0..40 {
        water.step().expect("float near water surface");
    }
    water.set_input(CreatureInput {
        move_x: 1.0,
        jump: true,
        ..Default::default()
    });
    let mut max_y = f32::MIN;
    for _ in 0..35 {
        water.step().expect("water surface leap");
        max_y = max_y.max(water.com()[1]);
    }
    assert!(
        max_y > 2.25,
        "expected water-surface leap above rim (y > 2.25), got max_y={max_y}"
    );
}

#[test]
fn viscous_landing_absorbs_bounce_and_leaves_anchored_slime_trail_and_droplets() {
    let mut sim = SoftPlaygroundWorld::new();
    sim.place_creature([-2.0, 2.4, 0.0]);

    let mut landed = false;
    let mut max_rebound_vy = 0.0_f32;
    let mut max_contacts = 0_usize;
    let mut max_droplets = 0_usize;
    let mut max_peel = 0_usize;

    for _ in 0..60 {
        sim.step().expect("viscous drop");
        let t = sim.telemetry();
        if t.contact_count > 0 {
            landed = true;
            max_contacts = max_contacts.max(t.contact_count);
        }
        if landed {
            max_rebound_vy = max_rebound_vy.max(sim.com_vel().y);
        }
        max_droplets = max_droplets.max(sim.slime_droplets(1.0).len());
        max_peel = max_peel.max(sim.viscous_peel_strands(1.0).len());
    }

    assert!(landed, "expected creature to land on floor within 60 steps");
    assert!(
        max_rebound_vy < 1.35,
        "expected viscous landing to absorb beach-ball rebound (max_rebound_vy={max_rebound_vy})"
    );
    assert!(
        max_contacts >= 3,
        "expected softened/viscous footprint >= 3 contact nodes, got {max_contacts}"
    );
    assert!(
        !sim.slime_decals(1.0).is_empty(),
        "expected landing splat decal on floor"
    );
    assert!(
        max_droplets >= 2,
        "expected ballistic gel droplets on impact, got {max_droplets}"
    );
    let player_resting_pins = sim
        .viscous_peel_strands(1.0)
        .into_iter()
        .filter(|s| s.node_pos[0] < 10.0)
        .count();
    assert_eq!(
        player_resting_pins, 0,
        "expected settled resting blob to have zero under-belly peel pins, got {player_resting_pins}"
    );

    sim.set_input(CreatureInput {
        move_x: 1.0,
        ..Default::default()
    });
    for _ in 0..75 {
        sim.step().expect("viscous crawl across floor");
        max_peel = max_peel.max(sim.viscous_peel_strands(1.0).len());
    }
    sim.set_input(CreatureInput {
        move_x: 1.0,
        jump: true,
        ..Default::default()
    });
    for _ in 0..10 {
        sim.step().expect("viscous peel on liftoff");
        max_peel = max_peel.max(sim.viscous_peel_strands(1.0).len());
    }

    assert!(
        sim.slime_decals(1.0).len() >= 5,
        "expected growing slime trail across floor, got {} decals",
        sim.slime_decals(1.0).len()
    );
    assert!(
        max_peel >= 1,
        "expected passive viscous peel filaments during crawl/liftoff, got {max_peel}"
    );

    sim.reset();
    assert!(sim.slime_decals(1.0).is_empty());
    assert!(sim.slime_droplets(1.0).is_empty());
    assert!(sim.viscous_peel_strands(1.0).is_empty());
}

#[test]
fn slime_decals_move_with_dynamic_seesaw_and_crates() {
    let mut sim = SoftPlaygroundWorld::new();
    sim.place_creature([9.3, 2.2, 0.0]);
    for _ in 0..45 {
        sim.step().expect("settle on dynamic seesaw");
    }

    let initial_decal = sim
        .slime_decals(1.0)
        .into_iter()
        .find(|d| d.position[1] > 0.25 && (8.5..=14.3).contains(&d.position[0]))
        .expect("expected slime decal anchored onto dynamic seesaw plank");
    let angle_before = sim.telemetry().seesaw_angle;

    sim.set_input(CreatureInput {
        move_x: 1.0,
        inflate: true,
        ..Default::default()
    });
    for _ in 0..240 {
        sim.step().expect("tilt dynamic seesaw");
    }
    let angle_after = sim.telemetry().seesaw_angle;
    assert!(
        (angle_after - angle_before).abs() > 0.05,
        "expected seesaw hinge angle to change (before={angle_before}, after={angle_after})"
    );

    let updated_decal = sim
        .slime_decals(1.0)
        .into_iter()
        .find(|d| (d.seed - initial_decal.seed).abs() < 1e-6 && (8.0..=15.0).contains(&d.position[0]))
        .expect("expected anchored seesaw decal to persist across tilt");
    let pos_delta = (updated_decal.position[1] - initial_decal.position[1]).abs();
    let normal_delta = (updated_decal.normal[0] - initial_decal.normal[0]).abs();
    assert!(
        pos_delta > 0.02 || normal_delta > 0.04,
        "expected decal on dynamic seesaw to follow plank tilt (dy={pos_delta}, dnx={normal_delta})"
    );
}

#[test]
fn viscous_mound_slumps_wide_and_oozes_without_beach_ball_spin() {
    let mut sim = SoftPlaygroundWorld::new();
    sim.place_creature([-5.0, 1.2, 0.0]);
    for _ in 0..60 {
        sim.step().expect("settle into slumped dome");
    }
    let settled = sim.telemetry();
    assert!(
        settled.y_half_span < settled.z_half_span * 0.92,
        "expected resting viscous mound to slump wider than tall (y_half={}, z_half={})",
        settled.y_half_span,
        settled.z_half_span
    );

    sim.set_input(CreatureInput {
        move_x: 1.0,
        ..Default::default()
    });
    let mut prev_vy = sim.com_vel().y;
    let mut max_vx = 0.0_f32;
    let mut max_vy_jitter = 0.0_f32;
    for step in 0..55 {
        sim.step().expect("ooze forward along flat floor");
        let vel = sim.com_vel();
        max_vx = max_vx.max(vel.x);
        if step >= 20 {
            max_vy_jitter = max_vy_jitter.max((vel.y - prev_vy).abs());
        }
        prev_vy = vel.y;
    }
    let com = sim.com();
    assert!(
        max_vy_jitter < 0.25,
        "expected jitter-free steady crawl (max |dvy| < 0.25), got {max_vy_jitter} (max_vx={max_vx}, com={com:?})"
    );
    assert!(
        max_vx < 4.2,
        "expected heavy crawl speed cap < 4.2, got {max_vx} (max_vy_jitter={max_vy_jitter}, com={com:?})"
    );
    assert!(
        com.x > -3.0 && com.y < 0.85,
        "expected viscous crawl past x=-3.0 while hugging ground (com={com:?}, max_vx={max_vx}, max_vy_jitter={max_vy_jitter})"
    );
}

#[test]
fn wall_droplets_stick_and_drip_down_vertical_walls() {
    let mut sim = SoftPlaygroundWorld::new();
    sim.place_creature([29.2, 1.8, 0.0]);
    sim.set_input(CreatureInput {
        move_x: 1.0,
        jump: true,
        ..Default::default()
    });
    for step in 0..60 {
        if step == 15 {
            sim.set_input(CreatureInput {
                move_x: 1.0,
                ..Default::default()
            });
        }
        sim.step().expect("slam and drip down vertical wall");
    }

    let decals = sim.slime_decals(1.0);
    assert!(
        decals.iter().all(|d| d.position.iter().all(|v| v.is_finite())),
        "expected all slime decals to stay finite"
    );
    assert!(
        decals
            .iter()
            .any(|d| d.position[0] > 28.8 && d.normal[1].abs() < 0.45),
        "expected wall-anchored vertical mucus decals on Zone 5 wall, got decals={:?}",
        decals
            .iter()
            .filter(|d| d.position[0] > 28.0)
            .map(|d| (d.position, d.normal))
            .collect::<Vec<_>>()
    );

    sim.reset();
    assert!(sim.slime_decals(1.0).is_empty());
    assert!(sim.slime_droplets(1.0).is_empty());

    // Soften funnel squeeze must emit zero peel spikes, and crate faces must clip decal radii
    sim.place_creature([16.5, 2.0, 0.0]);
    sim.set_input(CreatureInput {
        move_x: 1.0,
        soften: true,
        ..Default::default()
    });
    for _ in 0..45 {
        sim.step().expect("soften funnel squeeze");
        let player_strands = sim
            .viscous_peel_strands(1.0)
            .into_iter()
            .filter(|s| s.node_pos[0] < 25.0)
            .count();
        assert_eq!(player_strands, 0, "expected soften mode to suppress peel spikes");
    }

    sim.reset();
    sim.place_creature([23.2, 0.85, 0.0]);
    sim.set_input(CreatureInput {
        move_x: 1.0,
        inflate: true,
        ..Default::default()
    });
    for _ in 0..35 {
        sim.step().expect("inflate smash crates");
    }
    for d in sim.slime_decals(1.0) {
        if d.position[0] > 23.6 && d.position[0] < 27.0 && d.position[1] > 0.12 {
            assert!(
                d.radius * d.stretch_x <= 0.42 && d.radius <= 0.42,
                "expected crate decal extent clipped inside 0.42 m crate half-extent, got r={}, sx={}",
                d.radius,
                d.stretch_x
            );
        }
    }
}
