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
fn grounded_player_reaches_max_speed_without_tumbling() {
    let mut sim = Simulation::new(player_scenario(Vec::new(), Vec::new())).unwrap();
    sim.advance_steps(10).unwrap();
    assert!(sim.controller_state().unwrap().grounded);
    sim.set_control_input(ControlInput {
        move_x: 1.0,
        jump: false,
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
        }),
        Err(PhysicsError::InvalidConfiguration)
    );
    assert_eq!(sim.controller_state().unwrap().input.move_x, 0.0);
    sim.set_control_input(ControlInput {
        move_x: 7.0,
        jump: false,
    })
    .unwrap();
    assert_eq!(sim.controller_state().unwrap().input.move_x, 1.0);
}
