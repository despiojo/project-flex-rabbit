use flex_physics::*;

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

#[test]
fn default_controller_route_baseline() {
    let mut sim = Simulation::new(player_scenario(Vec::new(), Vec::new())).unwrap();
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
        hash = (hash ^ sim.controller_state().unwrap().jumps).wrapping_mul(0x100000001b3);
    }
    assert_eq!(hash, 0x2b2c18b815bdb0ea);
}

fn player_on_ledge(coyote_steps: u32) -> Simulation {
    let platform = PlatformSpec {
        center: [0.0, 2.0, 0.0],
        half_extents: [1.0, 0.25, 1.0],
        ..PlatformSpec::default()
    };
    let mut scenario = player_scenario(Vec::new(), vec![platform]);
    scenario.boxes[0].center = [0.0, 2.75, 0.0];
    scenario.controller.as_mut().unwrap().coyote_steps = coyote_steps;
    Simulation::new(scenario).unwrap()
}

fn walk_off_ledge(sim: &mut Simulation) {
    sim.advance_steps(10).unwrap();
    assert!(sim.controller_state().unwrap().grounded);
    sim.set_control_input(ControlInput {
        move_x: 1.0,
        jump: false,
        ..ControlInput::default()
    })
    .unwrap();
    for _ in 0..60 {
        sim.advance_steps(1).unwrap();
        if !sim.controller_state().unwrap().grounded {
            sim.set_control_input(ControlInput::default()).unwrap();
            return;
        }
    }
    panic!("player did not walk off the platform");
}

#[test]
fn coyote_time_accepts_four_steps_but_expires_after_eight() {
    let mut within_window = player_on_ledge(6);
    walk_off_ledge(&mut within_window);
    within_window.advance_steps(3).unwrap();
    within_window
        .set_control_input(ControlInput {
            jump: true,
            ..ControlInput::default()
        })
        .unwrap();
    within_window.advance_steps(1).unwrap();
    assert_eq!(within_window.controller_state().unwrap().jumps, 1);

    let mut expired = player_on_ledge(6);
    walk_off_ledge(&mut expired);
    expired.advance_steps(7).unwrap();
    expired
        .set_control_input(ControlInput {
            jump: true,
            ..ControlInput::default()
        })
        .unwrap();
    expired.advance_steps(1).unwrap();
    assert_eq!(expired.controller_state().unwrap().jumps, 0);
}

#[test]
fn buffered_jump_fires_after_a_press_four_steps_before_landing() {
    let platform = PlatformSpec {
        center: [0.0, 1.0, 0.0],
        half_extents: [2.0, 0.25, 1.0],
        ..PlatformSpec::default()
    };
    let mut scenario = player_scenario(Vec::new(), vec![platform]);
    scenario.boxes[0].center = [0.0, 3.0, 0.0];
    scenario.controller.as_mut().unwrap().jump_buffer_steps = 6;
    let mut sim = Simulation::new(scenario).unwrap();

    let estimated_steps = |sim: &Simulation| {
        let state = player(sim);
        let gap = state.bottom_y - 1.25;
        let velocity = state.linear_velocity[1];
        let seconds = (velocity + (velocity * velocity + 2.0 * 9.81 * gap).sqrt()) / 9.81;
        seconds / STEP_SECONDS as f32
    };
    for _ in 0..300 {
        sim.advance_steps(1).unwrap();
        if (3.5..=4.5).contains(&estimated_steps(&sim)) {
            break;
        }
    }
    assert!(!sim.controller_state().unwrap().grounded);
    assert!((3.0..=6.0).contains(&estimated_steps(&sim)));
    sim.set_control_input(ControlInput {
        jump: true,
        ..ControlInput::default()
    })
    .unwrap();
    sim.advance_steps(1).unwrap();
    assert_eq!(sim.controller_state().unwrap().jumps, 0);
    sim.advance_steps(8).unwrap();
    assert_eq!(sim.controller_state().unwrap().jumps, 1);
}

#[test]
fn releasing_jump_early_lowers_the_apex() {
    let apex = |jump_release_scale: f32, release_early: bool| {
        let mut scenario = player_scenario(Vec::new(), Vec::new());
        scenario.controller.as_mut().unwrap().jump_release_scale = jump_release_scale;
        let mut sim = Simulation::new(scenario).unwrap();
        sim.advance_steps(10).unwrap();
        sim.set_control_input(ControlInput {
            jump: true,
            ..ControlInput::default()
        })
        .unwrap();
        sim.advance_steps(2).unwrap();
        if release_early {
            sim.set_control_input(ControlInput::default()).unwrap();
            sim.advance_steps(1).unwrap();
        }
        let mut maximum = player(&sim).bottom_y;
        for _ in 0..120 {
            sim.advance_steps(1).unwrap();
            maximum = maximum.max(player(&sim).bottom_y);
        }
        maximum
    };
    assert!(apex(0.5, true) < apex(1.0, false) - 0.1);
}

#[test]
fn grounded_player_reaches_max_speed_without_tumbling() {
    let mut sim = Simulation::new(player_scenario(Vec::new(), Vec::new())).unwrap();
    sim.advance_steps(10).unwrap();
    assert!(sim.controller_state().unwrap().grounded);
    sim.set_control_input(ControlInput {
        move_x: 1.0,
        jump: false,
        ..ControlInput::default()
    })
    .unwrap();
    sim.advance_steps(60).unwrap();
    let s = player(&sim);
    let max = ControllerSpec::default().max_speed;
    // Contact friction removes about mu*g*dt (0.08 m/s) after each control step.
    assert!((s.linear_velocity[0] - max).abs() < 0.1, "{s:?}");
    assert!(s.pose.translation[0] > 2.0);
    assert!(s.pose.translation[2].abs() < 1e-6);
    assert!(s.angular_velocity.iter().all(|w| w.abs() < 1e-6));
    assert!(sim.controller_state().unwrap().grounded);

    sim.set_control_input(ControlInput::default()).unwrap();
    sim.advance_steps(30).unwrap();
    assert!(player(&sim).linear_velocity[0].abs() < 0.05);
}

#[test]
fn jump_fires_once_per_press_and_only_from_ground() {
    let mut sim = Simulation::new(player_scenario(Vec::new(), Vec::new())).unwrap();
    sim.advance_steps(10).unwrap();
    let press = ControlInput {
        move_x: 0.0,
        jump: true,
        ..ControlInput::default()
    };
    sim.set_control_input(press).unwrap();
    let mut apex: f32 = 0.0;
    for _ in 0..120 {
        sim.advance_steps(1).unwrap();
        apex = apex.max(player(&sim).bottom_y);
    }
    let c = sim.controller_state().unwrap();
    assert_eq!(c.jumps, 1, "holding jump must not re-trigger");
    let v = ControllerSpec::default().jump_speed;
    let expected = v * v / (2.0 * 9.81);
    assert!((apex - expected).abs() < 0.15, "apex {apex} vs {expected}");

    // Airborne press does not jump.
    sim.set_control_input(ControlInput::default()).unwrap();
    sim.advance_steps(1).unwrap();
    sim.set_control_input(press).unwrap();
    sim.advance_steps(1).unwrap();
    assert_eq!(sim.controller_state().unwrap().jumps, 2);
    sim.set_control_input(ControlInput::default()).unwrap();
    sim.advance_steps(5).unwrap();
    sim.set_control_input(press).unwrap();
    sim.advance_steps(1).unwrap();
    assert_eq!(sim.controller_state().unwrap().jumps, 2);
    assert!(!sim.controller_state().unwrap().grounded);
}

#[test]
fn releasing_and_pressing_immediately_after_jump_does_not_double_jump() {
    let mut sim = Simulation::new(player_scenario(Vec::new(), Vec::new())).unwrap();
    sim.advance_steps(10).unwrap();
    let press = ControlInput {
        move_x: 0.0,
        jump: true,
        ..ControlInput::default()
    };
    sim.set_control_input(press).unwrap();
    sim.advance_steps(1).unwrap();
    sim.set_control_input(ControlInput::default()).unwrap();
    sim.advance_steps(1).unwrap();
    sim.set_control_input(press).unwrap();
    sim.advance_steps(1).unwrap();
    assert_eq!(sim.controller_state().unwrap().jumps, 1);
}

#[test]
fn controller_runs_per_fixed_step_not_per_frame_and_respects_pause() {
    let scenario = player_scenario(Vec::new(), Vec::new());
    let mut stepped = Simulation::new(scenario.clone()).unwrap();
    let mut framed = Simulation::new(scenario).unwrap();
    let input = ControlInput {
        move_x: 1.0,
        jump: false,
        ..ControlInput::default()
    };
    stepped.set_control_input(input).unwrap();
    framed.set_control_input(input).unwrap();
    framed.set_paused(true);
    assert_eq!(framed.advance_frame(1.0).unwrap().steps, 0);
    assert_eq!(framed.diagnostics().steps, 0);
    framed.set_paused(false);
    stepped.advance_steps(120).unwrap();
    for _ in 0..30 {
        assert_eq!(framed.advance_frame(STEP_SECONDS * 4.0).unwrap().steps, 4);
    }
    let a = player(&stepped);
    let b = player(&framed);
    assert_eq!(a.pose, b.pose);
    assert_eq!(a.linear_velocity, b.linear_velocity);
}

#[test]
fn platforms_support_the_player_and_reset_restores_neutral_input() {
    let platform = PlatformSpec {
        center: [3.0, 1.0, 0.0],
        half_extents: [1.0, 0.25, 0.5],
        ..PlatformSpec::default()
    };
    let mut scenario = player_scenario(Vec::new(), vec![platform]);
    scenario.boxes[0].center = [3.0, 3.0, 0.0];
    let mut sim = Simulation::new(scenario).unwrap();
    let states = sim.platform_states();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].pose.translation, [3.0, 1.0, 0.0]);
    sim.advance_steps(120).unwrap();
    let s = player(&sim);
    assert!((s.bottom_y - 1.25).abs() < 0.005, "{s:?}");
    assert!(sim.controller_state().unwrap().grounded);

    sim.set_control_input(ControlInput {
        move_x: 0.5,
        jump: true,
        ..ControlInput::default()
    })
    .unwrap();
    sim.advance_steps(2).unwrap();
    assert_eq!(sim.controller_state().unwrap().jumps, 1);
    sim.reset();
    let c = sim.controller_state().unwrap();
    assert_eq!(
        (c.input, c.jumps, c.grounded),
        (ControlInput::default(), 0, false)
    );
    assert_eq!(player(&sim).pose.translation, [3.0, 3.0, 0.0]);
}

#[test]
fn articulation_preserves_player_rotation_lock_on_construction_and_reset() {
    let scenario = player_scenario(vec![BoxSpec::default()], Vec::new());
    let player_id = BoxId::from_index(0);
    let other_id = BoxId::from_index(1);
    let locks = AxisLocks::default();
    let articulation = Articulation {
        box_locks: vec![(player_id, locks), (other_id, locks)],
        joints: Vec::new(),
    };
    let mut sim = Simulation::with_articulation(scenario, articulation).unwrap();
    for _ in 0..2 {
        assert_eq!(sim.box_locks(player_id).unwrap().rotation, [true; 3]);
        assert_eq!(
            sim.box_locks(player_id).unwrap().translation,
            locks.translation
        );
        assert_eq!(sim.box_locks(other_id).unwrap(), locks);
        sim.reset();
    }
}

#[test]
fn player_pushes_dynamic_boxes() {
    let crate_box = BoxSpec {
        center: [1.5, 0.5, 0.0],
        ..BoxSpec::default()
    };
    let mut sim = Simulation::new(player_scenario(vec![crate_box], Vec::new())).unwrap();
    sim.set_control_input(ControlInput {
        move_x: 1.0,
        jump: false,
        ..ControlInput::default()
    })
    .unwrap();
    sim.advance_steps(120).unwrap();
    let pushed = sim.box_state(BoxId::from_index(1)).unwrap();
    assert!(pushed.pose.translation[0] > 2.5, "{pushed:?}");
    let d = sim.diagnostics();
    assert!(d.fault.is_none());
}

#[test]
fn invalid_controller_and_platform_are_rejected() {
    let mut s = player_scenario(Vec::new(), Vec::new());
    s.controller.as_mut().unwrap().body = BoxId::from_index(1);
    assert_eq!(
        Simulation::new(s).err(),
        Some(PhysicsError::InvalidConfiguration)
    );
    for scale in [f32::NAN, -0.1, 1.1] {
        let mut s = player_scenario(Vec::new(), Vec::new());
        s.controller.as_mut().unwrap().jump_release_scale = scale;
        assert_eq!(
            Simulation::new(s).err(),
            Some(PhysicsError::InvalidConfiguration)
        );
    }
    let s = player_scenario(
        Vec::new(),
        vec![PlatformSpec {
            half_extents: [0.0, 1.0, 1.0],
            ..PlatformSpec::default()
        }],
    );
    assert_eq!(
        Simulation::new(s).err(),
        Some(PhysicsError::InvalidConfiguration)
    );
    let mut sim = Simulation::new(Scenario::default()).unwrap();
    assert!(sim.controller_state().is_none());
    assert_eq!(
        sim.set_control_input(ControlInput::default()),
        Err(PhysicsError::InvalidConfiguration)
    );
}

#[test]
fn non_finite_move_is_rejected_without_changing_input() {
    let mut sim = Simulation::new(player_scenario(Vec::new(), Vec::new())).unwrap();
    assert_eq!(
        sim.set_control_input(ControlInput {
            move_x: f32::NAN,
            jump: false,
            ..ControlInput::default()
        }),
        Err(PhysicsError::InvalidConfiguration)
    );
    assert_eq!(sim.controller_state().unwrap().input.move_x, 0.0);
    sim.set_control_input(ControlInput {
        move_x: 7.0,
        jump: false,
        ..ControlInput::default()
    })
    .unwrap();
    assert_eq!(sim.controller_state().unwrap().input.move_x, 1.0);
}
