use flex_physics::*;

const ALL: Abilities = Abilities {
    squeeze: true,
    stick: true,
    heavy: true,
    melt: true,
};

fn player_scenario(extra: Vec<BoxSpec>, platforms: Vec<PlatformSpec>) -> Scenario {
    let mut boxes = vec![BoxSpec {
        center: [0.0, 0.5, 0.0],
        ..BoxSpec::default()
    }];
    boxes.extend(extra);
    Scenario {
        boxes,
        platforms,
        controller: Some(ControllerSpec::default()),
        ..Scenario::default()
    }
}

fn player(sim: &Simulation) -> BoxState {
    sim.box_state(BoxId::from_index(0)).unwrap()
}

fn controller(sim: &Simulation) -> ControllerState {
    sim.controller_state().unwrap()
}

fn hold(sim: &mut Simulation, input: ControlInput, steps: u32) {
    sim.set_control_input(input).unwrap();
    for _ in 0..steps {
        sim.advance_steps(1).unwrap();
    }
}

/// Same route and hash as `default_controller_route_baseline` in
/// `controller.rs`, so both tests pin the same bit-identical result.
fn baseline_route_hash(abilities: Abilities) -> u64 {
    let mut sim = Simulation::new(player_scenario(Vec::new(), Vec::new())).unwrap();
    sim.set_abilities(abilities).unwrap();
    let mut hash = 0xcbf29ce484222325_u64;
    for step in 0..300 {
        let input = ControlInput {
            move_x: if (10..120).contains(&step) {
                1.0
            } else if (150..240).contains(&step) {
                -0.5
            } else {
                0.0
            },
            jump: (20..24).contains(&step)
                || (80..84).contains(&step)
                || (200..202).contains(&step),
            ..ControlInput::default()
        };
        sim.set_control_input(input).unwrap();
        sim.advance_steps(1).unwrap();
        let state = player(&sim);
        for value in state
            .pose
            .translation
            .into_iter()
            .chain(state.pose.rotation)
            .chain(state.linear_velocity)
            .chain(state.angular_velocity)
        {
            hash = (hash ^ u64::from(value.to_bits())).wrapping_mul(0x100000001b3);
        }
        hash = (hash ^ controller(&sim).jumps).wrapping_mul(0x100000001b3);
    }
    hash
}

#[test]
fn granted_abilities_without_their_input_leave_the_route_bit_identical() {
    assert_eq!(
        baseline_route_hash(Abilities::default()),
        0x2b2c18b815bdb0ea
    );
    assert_eq!(baseline_route_hash(ALL), 0x2b2c18b815bdb0ea);
}

#[test]
fn ability_inputs_without_the_ability_change_nothing() {
    let run = |input: ControlInput| {
        let crate_box = BoxSpec {
            center: [1.5, 0.5, 0.0],
            mass: 4.0,
            ..BoxSpec::default()
        };
        let mut sim = Simulation::new(player_scenario(vec![crate_box], Vec::new())).unwrap();
        hold(&mut sim, input, 120);
        (
            player(&sim),
            sim.box_state(BoxId::from_index(1)).unwrap(),
            controller(&sim),
        )
    };
    let plain = run(ControlInput {
        move_x: 1.0,
        ..ControlInput::default()
    });
    let pressed = run(ControlInput {
        move_x: 1.0,
        squeeze: true,
        heavy: true,
        melt: true,
        ..ControlInput::default()
    });
    assert_eq!((plain.0, plain.1), (pressed.0, pressed.1));
    assert!(!pressed.2.squeezed && !pressed.2.heavy && !pressed.2.liquid);
}

fn low_gap() -> PlatformSpec {
    // Ceiling from x 2.0 to 4.0 whose underside is 0.6 m above the floor.
    PlatformSpec {
        center: [3.0, 0.85, 0.0],
        half_extents: [1.0, 0.25, 0.5],
        ..PlatformSpec::default()
    }
}

#[test]
fn squeeze_passes_a_low_gap_that_blocks_the_full_size_player() {
    let mut blocked = Simulation::new(player_scenario(Vec::new(), vec![low_gap()])).unwrap();
    blocked.set_abilities(ALL).unwrap();
    hold(
        &mut blocked,
        ControlInput {
            move_x: 1.0,
            ..ControlInput::default()
        },
        180,
    );
    assert!(
        player(&blocked).pose.translation[0] < 1.6,
        "{:?}",
        player(&blocked)
    );

    let mut squeezing = Simulation::new(player_scenario(Vec::new(), vec![low_gap()])).unwrap();
    squeezing.set_abilities(ALL).unwrap();
    let squeeze_right = ControlInput {
        move_x: 1.0,
        squeeze: true,
        ..ControlInput::default()
    };
    hold(&mut squeezing, squeeze_right, 1);
    let s = player(&squeezing);
    let spec = ControllerSpec::default();
    assert!(controller(&squeezing).squeezed);
    assert_eq!(
        s.half_extents,
        [
            0.5 * spec.squeeze_width_scale,
            0.5 * spec.squeeze_height_scale,
            0.5
        ]
    );
    assert!(s.bottom_y.abs() < 0.02, "{s:?}");
    hold(&mut squeezing, squeeze_right, 180);
    let s = player(&squeezing);
    println!(
        "squeeze: blocked_x={:.4} m, squeezed_x_after_181_steps={:.4} m",
        player(&blocked).pose.translation[0],
        s.pose.translation[0]
    );
    assert!(s.pose.translation[0] > 4.8, "{s:?}");
    assert!(sim_is_healthy(&squeezing));
}

#[test]
fn releasing_squeeze_under_a_gap_waits_for_room_to_expand() {
    let mut sim = Simulation::new(player_scenario(Vec::new(), vec![low_gap()])).unwrap();
    sim.set_abilities(ALL).unwrap();
    let squeeze_right = ControlInput {
        move_x: 1.0,
        squeeze: true,
        ..ControlInput::default()
    };
    sim.set_control_input(squeeze_right).unwrap();
    for _ in 0..240 {
        sim.advance_steps(1).unwrap();
        if player(&sim).pose.translation[0] > 3.0 {
            break;
        }
    }
    assert!((3.0..3.5).contains(&player(&sim).pose.translation[0]));
    hold(&mut sim, ControlInput::default(), 30);
    assert!(
        controller(&sim).squeezed,
        "must stay squeezed under the ceiling"
    );
    let s = player(&sim);
    assert!(
        s.bottom_y.abs() < 0.02 && s.pose.translation[1] < 0.35,
        "{s:?}"
    );

    hold(
        &mut sim,
        ControlInput {
            move_x: 1.0,
            ..ControlInput::default()
        },
        120,
    );
    let s = player(&sim);
    assert!(!controller(&sim).squeezed, "{s:?}");
    assert_eq!(s.half_extents, [0.5; 3]);
    assert!(s.pose.translation[0] > 4.5);
    assert!(s.bottom_y.abs() < 0.02, "{s:?}");
    assert!(sim_is_healthy(&sim));
}

fn wall_scenario() -> Scenario {
    // A tall wall whose left face is at x = 1.75; the player starts in the air
    // to its left.
    let wall = PlatformSpec {
        center: [2.0, 3.0, 0.0],
        half_extents: [0.25, 3.0, 0.5],
        ..PlatformSpec::default()
    };
    let mut scenario = player_scenario(Vec::new(), vec![wall]);
    scenario.boxes[0].center = [0.5, 5.0, 0.0];
    scenario
}

#[test]
fn stick_slows_the_slide_along_a_wall_only_when_granted() {
    let slide = |abilities: Abilities| {
        let mut sim = Simulation::new(wall_scenario()).unwrap();
        sim.set_abilities(abilities).unwrap();
        sim.set_control_input(ControlInput {
            move_x: 1.0,
            ..ControlInput::default()
        })
        .unwrap();
        let mut clinging_steps = 0;
        let mut slowest_fall = 0.0_f32;
        for _ in 0..50 {
            sim.advance_steps(1).unwrap();
            if controller(&sim).clinging {
                clinging_steps += 1;
                slowest_fall = slowest_fall.min(player(&sim).linear_velocity[1]);
            }
        }
        (
            clinging_steps,
            slowest_fall,
            player(&sim).linear_velocity[1],
        )
    };
    let (clinging, fastest_while_clinging, _) = slide(ALL);
    let spec = ControllerSpec::default();
    assert!(clinging > 20, "clung {clinging} steps");
    // The cap applies before integration, so one step of gravity is added.
    let limit = -spec.wall_slide_speed - 9.81 * STEP_SECONDS as f32 - 1e-3;
    assert!(fastest_while_clinging >= limit, "{fastest_while_clinging}");

    // Without the ability, pushing into the wall still slows the fall through
    // contact friction (measured -1.92 m/s after 50 steps), but it keeps
    // accelerating past the clinging cap and cannot wall-jump.
    let (unassisted_clinging, _, final_vy) = slide(Abilities::default());
    println!(
        "stick: clinging_steps={clinging}, fastest_fall_while_clinging={fastest_while_clinging:.4} m/s, \
         without_stick_vy_after_50_steps={final_vy:.4} m/s"
    );
    assert_eq!(unassisted_clinging, 0);
    assert!(final_vy < limit - 0.5, "{final_vy}");
}

#[test]
fn wall_jump_pushes_away_and_up_and_counts_as_a_jump() {
    let mut sim = Simulation::new(wall_scenario()).unwrap();
    sim.set_abilities(ALL).unwrap();
    let into_wall = ControlInput {
        move_x: 1.0,
        ..ControlInput::default()
    };
    sim.set_control_input(into_wall).unwrap();
    for _ in 0..60 {
        sim.advance_steps(1).unwrap();
        if controller(&sim).clinging {
            break;
        }
    }
    assert!(controller(&sim).clinging);
    hold(
        &mut sim,
        ControlInput {
            jump: true,
            ..into_wall
        },
        1,
    );
    let s = player(&sim);
    let spec = ControllerSpec::default();
    assert_eq!(controller(&sim).jumps, 1);
    assert!(
        s.linear_velocity[0] < -spec.wall_jump_speed_x + 0.5,
        "{s:?}"
    );
    assert!(s.linear_velocity[1] > spec.jump_speed - 0.5, "{s:?}");
    // Holding jump does not repeat the wall jump.
    hold(
        &mut sim,
        ControlInput {
            jump: true,
            ..into_wall
        },
        30,
    );
    assert_eq!(controller(&sim).jumps, 1);
    assert!(sim_is_healthy(&sim));
}

#[test]
fn heavy_pushes_a_heavy_box_farther_and_resists_being_pushed() {
    let push = |heavy: bool| {
        let crate_box = BoxSpec {
            center: [1.5, 0.5, 0.0],
            mass: 4.0,
            ..BoxSpec::default()
        };
        let mut sim = Simulation::new(player_scenario(vec![crate_box], Vec::new())).unwrap();
        sim.set_abilities(ALL).unwrap();
        hold(
            &mut sim,
            ControlInput {
                move_x: 1.0,
                heavy,
                ..ControlInput::default()
            },
            120,
        );
        assert_eq!(controller(&sim).heavy, heavy);
        assert!(sim_is_healthy(&sim));
        sim.box_state(BoxId::from_index(1))
            .unwrap()
            .pose
            .translation[0]
    };
    let (light, heavy) = (push(false), push(true));
    println!("heavy: 4 kg box x after 120 pushing steps, light={light:.4} m, heavy={heavy:.4} m");
    assert!(heavy > light + 0.5, "light {light}, heavy {heavy}");

    let knocked = |heavy: bool| {
        let projectile = BoxSpec {
            center: [-3.0, 0.5, 0.0],
            linear_velocity: [8.0, 0.0, 0.0],
            mass: 4.0,
            friction: 0.0,
            ..BoxSpec::default()
        };
        let mut sim = Simulation::new(player_scenario(vec![projectile], Vec::new())).unwrap();
        sim.set_abilities(ALL).unwrap();
        hold(
            &mut sim,
            ControlInput {
                heavy,
                ..ControlInput::default()
            },
            60,
        );
        player(&sim).pose.translation[0]
    };
    let (light, heavy) = (knocked(false), knocked(true));
    println!(
        "heavy: player x after a 4 kg box hits it at 8 m/s, light={light:.4} m, heavy={heavy:.4} m"
    );
    assert!(heavy < light, "light {light}, heavy {heavy}");
}

#[test]
fn reset_keeps_abilities_and_restores_full_size_and_mass() {
    let mut sim = Simulation::new(player_scenario(Vec::new(), Vec::new())).unwrap();
    sim.set_abilities(ALL).unwrap();
    hold(
        &mut sim,
        ControlInput {
            squeeze: true,
            heavy: true,
            ..ControlInput::default()
        },
        5,
    );
    let c = controller(&sim);
    assert!(c.squeezed && c.heavy);
    sim.reset();
    let c = controller(&sim);
    assert_eq!(c.abilities, ALL);
    assert!(!c.squeezed && !c.heavy && !c.clinging);
    assert_eq!(player(&sim).half_extents, [0.5; 3]);
    assert_eq!(sim.abilities(), Some(ALL));
}

#[test]
fn invalid_ability_tuning_and_missing_controller_are_rejected() {
    let cases: [fn(&mut ControllerSpec); 7] = [
        |c| c.squeeze_height_scale = 0.1,
        |c| c.squeeze_width_scale = 2.5,
        |c| c.wall_normal_min_x = 1.5,
        |c| c.wall_slide_speed = -1.0,
        |c| c.wall_jump_speed_x = f32::NAN,
        |c| c.heavy_mass_scale = 0.5,
        |c| c.heavy_mass_scale = f32::INFINITY,
    ];
    for change in cases {
        let mut scenario = player_scenario(Vec::new(), Vec::new());
        change(scenario.controller.as_mut().unwrap());
        assert_eq!(
            Simulation::new(scenario).err(),
            Some(PhysicsError::InvalidConfiguration)
        );
    }
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    assert_eq!(sim.abilities(), None);
    assert_eq!(
        sim.set_abilities(ALL),
        Err(PhysicsError::InvalidConfiguration)
    );
}

fn sim_is_healthy(sim: &Simulation) -> bool {
    sim.diagnostics().fault.is_none()
}

/// Squeezing widens the collider without a clearance check; measure what the
/// contact solver does when the wider box overlaps walls.
fn squeeze_between(walls: Vec<PlatformSpec>, label: &str) -> (f32, f32) {
    let mut sim = Simulation::new(player_scenario(Vec::new(), walls)).unwrap();
    sim.set_abilities(ALL).unwrap();
    sim.advance_steps(10).unwrap();
    let start_x = player(&sim).pose.translation[0];
    let mut max_speed = 0.0_f32;
    sim.set_control_input(ControlInput {
        squeeze: true,
        ..ControlInput::default()
    })
    .unwrap();
    for _ in 0..120 {
        sim.advance_steps(1).unwrap();
        let s = player(&sim);
        max_speed = max_speed.max(s.linear_velocity[0].hypot(s.linear_velocity[1]));
    }
    let s = player(&sim);
    let drift = (s.pose.translation[0] - start_x).abs();
    println!(
        "squeeze {label}: max_speed={max_speed:.4} m/s, x_drift={drift:.4} m, bottom_y={:.4} m",
        s.bottom_y
    );
    assert!(sim_is_healthy(&sim));
    assert!(controller(&sim).squeezed);
    assert!(s.bottom_y.abs() < 0.05, "{s:?}");
    (max_speed, drift)
}

#[test]
fn squeezing_against_walls_stays_finite_and_bounded() {
    let wall = |x: f32| PlatformSpec {
        center: [x, 2.0, 0.0],
        half_extents: [0.25, 2.0, 0.5],
        ..PlatformSpec::default()
    };
    // Right face of the player flush with a wall face at x = 0.5.
    let (speed, drift) = squeeze_between(vec![wall(0.75)], "flush against a wall");
    assert!(speed < 10.0 && drift < 0.5, "speed {speed}, drift {drift}");
    // A 1.1 m shaft: the 1.0 m player fits, the squeezed 1.3 m one does not.
    let (speed, drift) = squeeze_between(vec![wall(-0.8), wall(0.8)], "in a 1.1 m shaft");
    assert!(speed < 10.0 && drift < 0.5, "speed {speed}, drift {drift}");
}

#[test]
fn a_jump_pressed_on_the_squeeze_step_still_fires() {
    let mut sim = Simulation::new(player_scenario(Vec::new(), Vec::new())).unwrap();
    sim.set_abilities(ALL).unwrap();
    sim.advance_steps(10).unwrap();
    assert!(controller(&sim).grounded);
    hold(
        &mut sim,
        ControlInput {
            jump: true,
            squeeze: true,
            ..ControlInput::default()
        },
        1,
    );
    let c = controller(&sim);
    assert!(c.squeezed && c.grounded);
    assert_eq!(c.jumps, 1);
}

#[test]
fn melt_crosses_vertical_grate_and_waits_for_clearance_before_solidifying() {
    let grate = PlatformSpec {
        center: [2.5, 1.5, 0.0],
        half_extents: [0.3, 1.5, 0.5],
        permeable: true,
        ..PlatformSpec::default()
    };
    let mut blocked = Simulation::new(player_scenario(Vec::new(), vec![grate])).unwrap();
    blocked.set_abilities(ALL).unwrap();
    hold(
        &mut blocked,
        ControlInput {
            move_x: 1.0,
            squeeze: true,
            ..ControlInput::default()
        },
        180,
    );
    assert!(
        player(&blocked).pose.translation[0] < 2.0,
        "solid/squeezed player must not cross vertical grate: {:?}",
        player(&blocked)
    );

    let mut melted = Simulation::new(player_scenario(Vec::new(), vec![grate])).unwrap();
    melted.set_abilities(ALL).unwrap();
    hold(
        &mut melted,
        ControlInput {
            move_x: 1.0,
            melt: true,
            ..ControlInput::default()
        },
        120,
    );
    assert!(
        player(&melted).pose.translation[0] > 3.5,
        "melted player crosses vertical grate: {:?}",
        player(&melted)
    );

    // Releasing melt while overlapping the grate stays liquid until clear.
    let mut release_inside = Simulation::new(player_scenario(Vec::new(), vec![grate])).unwrap();
    release_inside.set_abilities(ALL).unwrap();
    hold(
        &mut release_inside,
        ControlInput {
            move_x: 1.0,
            melt: true,
            ..ControlInput::default()
        },
        55,
    );
    let mid_x = player(&release_inside).pose.translation[0];
    assert!((2.0..=3.0).contains(&mid_x), "player inside grate: {mid_x}");
    hold(
        &mut release_inside,
        ControlInput {
            move_x: 1.0,
            melt: false,
            ..ControlInput::default()
        },
        1,
    );
    assert!(
        controller(&release_inside).liquid,
        "must remain liquid while overlapping the grate"
    );
    hold(
        &mut release_inside,
        ControlInput {
            move_x: 1.0,
            melt: false,
            ..ControlInput::default()
        },
        90,
    );
    assert!(
        !controller(&release_inside).liquid,
        "re-solidifies once clear of the grate"
    );
    assert!(player(&release_inside).pose.translation[0] > 3.5);
}

#[test]
fn floor_grate_holds_solid_boxes_and_solid_player_but_melted_player_falls_through() {
    let deck = PlatformSpec {
        center: [0.0, 2.0, 0.0],
        half_extents: [4.0, 0.2, 1.0],
        permeable: true,
        ..PlatformSpec::default()
    };
    let crate_box = BoxSpec {
        center: [1.5, 2.7, 0.0],
        mass: 4.0,
        ..BoxSpec::default()
    };
    let mut sim = Simulation::new(Scenario {
        boxes: vec![
            BoxSpec {
                center: [0.0, 2.7, 0.0],
                ..BoxSpec::default()
            },
            crate_box,
        ],
        platforms: vec![deck],
        controller: Some(ControllerSpec::default()),
        ..Scenario::default()
    })
    .unwrap();
    sim.set_abilities(ALL).unwrap();
    hold(&mut sim, ControlInput::default(), 60);
    assert!(player(&sim).pose.translation[1] > 2.2);
    assert!(sim.box_state(BoxId::from_index(1)).unwrap().pose.translation[1] > 2.2);

    hold(
        &mut sim,
        ControlInput {
            melt: true,
            ..ControlInput::default()
        },
        90,
    );
    assert!(
        player(&sim).pose.translation[1] < 0.5,
        "melted player falls through floor grate: {:?}",
        player(&sim)
    );
    assert!(
        sim.box_state(BoxId::from_index(1)).unwrap().pose.translation[1] > 2.2,
        "crate stays supported on the floor grate"
    );
}

#[test]
fn melt_passes_ultra_low_slit_and_disables_jump_stick_and_heavy_push() {
    // Underside at y = 0.38 m: blocks squeezed (0.5 m), fits liquid (0.25 m).
    let ultra_low = PlatformSpec {
        center: [3.0, 0.63, 0.0],
        half_extents: [1.0, 0.25, 0.5],
        ..PlatformSpec::default()
    };
    // Underside at y = 0.6 m: fits squeezed (0.5 m), blocks normal (1.0 m).
    let low_roof = PlatformSpec {
        center: [6.0, 0.85, 0.0],
        half_extents: [1.0, 0.25, 0.5],
        ..PlatformSpec::default()
    };
    let mut sim = Simulation::new(player_scenario(Vec::new(), vec![ultra_low, low_roof])).unwrap();
    sim.set_abilities(ALL).unwrap();
    hold(
        &mut sim,
        ControlInput {
            move_x: 1.0,
            squeeze: true,
            ..ControlInput::default()
        },
        120,
    );
    assert!(player(&sim).pose.translation[0] < 1.6);

    hold(
        &mut sim,
        ControlInput {
            move_x: 1.0,
            melt: true,
            jump: true,
            ..ControlInput::default()
        },
        120,
    );
    assert!(
        player(&sim).pose.translation[0] > 4.2,
        "melted player clears ultra-low slit: {:?}",
        player(&sim)
    );
    assert_eq!(
        controller(&sim).jumps,
        0,
        "jump must not fire while liquid"
    );

    // Move under the 0.6 m roof and release melt while holding squeeze -> Squeezed.
    hold(
        &mut sim,
        ControlInput {
            move_x: 1.0,
            melt: true,
            ..ControlInput::default()
        },
        45,
    );
    hold(
        &mut sim,
        ControlInput {
            squeeze: true,
            melt: false,
            ..ControlInput::default()
        },
        5,
    );
    let c = controller(&sim);
    assert!(!c.liquid && c.squeezed, "transitions Liquid -> Squeezed under 0.6 m roof: {c:?}");

    // Stick does not cling while liquid, and heavy push does not overpower a 4 kg crate.
    let wall = PlatformSpec {
        center: [2.0, 2.0, 0.0],
        half_extents: [0.25, 2.0, 0.5],
        ..PlatformSpec::default()
    };
    let mut wall_sim = Simulation::new(player_scenario(Vec::new(), vec![wall])).unwrap();
    wall_sim.set_abilities(ALL).unwrap();
    hold(&mut wall_sim, ControlInput::default(), 10);
    hold(
        &mut wall_sim,
        ControlInput {
            move_x: 1.0,
            jump: true,
            ..ControlInput::default()
        },
        20,
    );
    hold(
        &mut wall_sim,
        ControlInput {
            move_x: 1.0,
            melt: true,
            ..ControlInput::default()
        },
        5,
    );
    assert!(!controller(&wall_sim).clinging);

    let push_crate = |melt: bool| {
        let crate_box = BoxSpec {
            center: [1.5, 0.5, 0.0],
            mass: 4.0,
            ..BoxSpec::default()
        };
        let mut sim = Simulation::new(player_scenario(vec![crate_box], Vec::new())).unwrap();
        sim.set_abilities(ALL).unwrap();
        hold(
            &mut sim,
            ControlInput {
                move_x: 1.0,
                melt,
                heavy: melt,
                ..ControlInput::default()
            },
            120,
        );
        (
            controller(&sim),
            player(&sim).pose.translation[0],
            sim.box_state(BoxId::from_index(1))
                .unwrap()
                .pose
                .translation[0],
        )
    };
    let (c_normal, _, normal_crate_x) = push_crate(false);
    let (c_liquid, liquid_player_x, liquid_crate_x) = push_crate(true);
    assert!(!c_normal.liquid);
    assert!(c_liquid.liquid && !c_liquid.heavy);
    assert!(
        liquid_crate_x > 1.5 && liquid_crate_x < normal_crate_x - 0.5,
        "liquid collides with crate but pushes less than solid: normal={normal_crate_x}, liquid={liquid_crate_x}"
    );
    assert!(
        liquid_player_x < liquid_crate_x,
        "liquid player collides with crate instead of passing through it: player={liquid_player_x}, crate={liquid_crate_x}"
    );
}
