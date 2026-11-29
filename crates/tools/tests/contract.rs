use flex_tools::{
    Action, BodyLocks, Command, DebugDraw, EngineSnapshot, Metrics, Parameters, Scenario,
    SelectedBody, ToolsUi, commands_for,
};

fn snapshot(paused: bool) -> EngineSnapshot {
    let parameters = Parameters::default();
    EngineSnapshot {
        paused,
        scenario: Scenario {
            name: "drop".into(),
            seed: 42,
            parameters: parameters.clone(),
        },
        parameters,
        selected_body: Some(SelectedBody {
            id: 17,
            locks: BodyLocks::default(),
        }),
        debug_draw: DebugDraw::default(),
        metrics: Metrics::default(),
        scene_examples: Vec::new(),
        active_scene_example: None,
    }
}

#[test]
fn example_loading_is_explicit_validated_and_restart_uses_active_example() {
    let mut state = snapshot(true);
    state.scene_examples.push(flex_tools::SceneExample {
        id: "chain".into(),
        label: "Chain".into(),
        description: "Two links".into(),
    });
    state.active_scene_example = Some("chain".into());
    let original = state.clone();
    let batch = commands_for(
        &state,
        &[
            Action::LoadSceneExample("../missing".into()),
            Action::LoadSceneExample("chain".into()),
            Action::Reset,
            Action::Step,
        ],
    );
    assert_eq!(
        batch.commands,
        vec![
            Command::LoadSceneExample("chain".into()),
            Command::LoadSceneExample("chain".into()),
            Command::Step,
        ]
    );
    assert_eq!(batch.rejected[0].action_index, 0);
    assert_eq!(state, original);
    let mut ui = ToolsUi::default();
    assert!(ui.capture(&egui::Context::default(), &state).is_empty());
}

#[test]
fn pause_step_and_reset_are_ordered_and_do_not_mutate_snapshot() {
    let state = snapshot(false);
    let original = state.clone();
    let result = commands_for(
        &state,
        &[
            Action::Step,
            Action::SetPaused(true),
            Action::Step,
            Action::Reset,
            Action::AddBody,
            Action::SetPaused(false),
            Action::Step,
        ],
    );
    assert_eq!(
        result.commands,
        vec![
            Command::SetPaused(true),
            Command::Step,
            Command::Reset(state.scenario.clone()),
            Command::AddBody,
            Command::SetPaused(false),
        ]
    );
    assert_eq!(
        result
            .rejected
            .iter()
            .map(|r| r.action_index)
            .collect::<Vec<_>>(),
        vec![0, 6]
    );
    assert_eq!(state, original);
}

#[test]
fn parameter_validation_blocks_nonfinite_and_out_of_range_values() {
    let valid = Parameters::default();
    let mut invalid = Vec::new();
    let mut p = valid.clone();
    p.gravity[2] = f32::NAN;
    invalid.push(p);
    let mut p = valid.clone();
    p.gravity[0] = f32::INFINITY;
    invalid.push(p);
    let mut p = valid.clone();
    p.timestep_seconds = 0.0;
    invalid.push(p);
    let mut p = valid.clone();
    p.timestep_seconds = 0.000_099;
    invalid.push(p);
    let mut p = valid.clone();
    p.timestep_seconds = f32::INFINITY;
    invalid.push(p);
    let mut p = valid.clone();
    p.linear_damping = -1.0;
    invalid.push(p);
    let mut p = valid.clone();
    p.angular_damping = f32::NAN;
    invalid.push(p);
    let mut p = valid.clone();
    p.restitution = 1.01;
    invalid.push(p);
    let mut p = valid.clone();
    p.restitution = f32::NAN;
    invalid.push(p);
    let mut p = valid.clone();
    p.friction = -0.01;
    invalid.push(p);
    let mut p = valid.clone();
    p.friction = f32::INFINITY;
    invalid.push(p);
    let mut p = valid.clone();
    p.solver_iterations = 0;
    invalid.push(p);
    let mut p = valid.clone();
    p.solver_iterations = 129;
    invalid.push(p);
    let actions = invalid
        .into_iter()
        .map(Action::SetParameters)
        .collect::<Vec<_>>();
    let result = commands_for(&snapshot(true), &actions);
    assert!(result.commands.is_empty());
    assert_eq!(result.rejected.len(), actions.len());

    let mut boundaries = valid;
    boundaries.timestep_seconds = 0.000_1;
    boundaries.restitution = 1.0;
    boundaries.solver_iterations = 128;
    assert_eq!(
        commands_for(
            &snapshot(true),
            &[Action::SetParameters(boundaries.clone())]
        )
        .commands,
        vec![Command::SetParameters(boundaries)]
    );
}

#[test]
fn physics_limits_match_engine_and_explain_rejections() {
    let mut parameters = Parameters {
        timestep_seconds: 0.0001,
        solver_iterations: 128,
        ..Parameters::default()
    };
    assert_eq!(parameters.validate(), Ok(()));
    parameters.timestep_seconds = f32::from_bits(0.0001f32.to_bits() - 1);
    assert_eq!(
        parameters.validate(),
        Err("timestep must be finite and between 0.0001 and 1 seconds")
    );
    parameters.timestep_seconds = 1.0;
    parameters.solver_iterations = 1;
    assert_eq!(parameters.validate(), Ok(()));
    parameters.timestep_seconds = f32::from_bits(1.0f32.to_bits() + 1);
    assert!(parameters.validate().is_err());
    parameters.timestep_seconds = 1.0;
    parameters.solver_iterations = 129;
    assert_eq!(
        parameters.validate(),
        Err("solver iterations must be between 1 and 128")
    );
}

#[test]
fn scenario_record_and_reset_keep_seed_and_full_configuration() {
    let mut state = snapshot(true);
    state.parameters.gravity = [1.0, -3.0, 2.0];
    state.parameters.ccd = true;
    state.parameters.friction = 0.8;
    state.parameters.body_locks.translation[2] = true;
    let make = |seed: &str| Action::RecordScenario {
        name: "boxes".into(),
        seed: seed.into(),
        parameters: state.parameters.clone(),
    };
    let result = commands_for(
        &state,
        &[
            make("18446744073709551615"),
            make("-1"),
            make("18446744073709551616"),
            Action::ResetToScenario {
                name: "  ".into(),
                seed: "3".into(),
                parameters: state.parameters.clone(),
            },
            Action::ResetToScenario {
                name: "boxes".into(),
                seed: "99".into(),
                parameters: state.parameters.clone(),
            },
            Action::Reset,
        ],
    );
    assert_eq!(
        result
            .rejected
            .iter()
            .map(|r| r.action_index)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(
        result.commands,
        vec![
            Command::RecordScenario(Scenario {
                name: "boxes".into(),
                seed: u64::MAX,
                parameters: state.parameters.clone()
            }),
            Command::Reset(Scenario {
                name: "boxes".into(),
                seed: 99,
                parameters: state.parameters.clone()
            }),
            Command::Reset(state.scenario.clone()),
        ]
    );
}

#[test]
fn scenario_validation_rejects_bad_recorded_and_current_configurations() {
    let mut state = snapshot(true);
    state.scenario.parameters.timestep_seconds = f32::NAN;
    let mut bad_parameters = state.parameters.clone();
    bad_parameters.friction = -1.0;
    let result = commands_for(
        &state,
        &[
            Action::Reset,
            Action::RecordScenario {
                name: "valid".into(),
                seed: "4".into(),
                parameters: bad_parameters,
            },
            Action::ResetToScenario {
                name: "x".repeat(129),
                seed: "4".into(),
                parameters: state.parameters.clone(),
            },
        ],
    );
    assert!(result.commands.is_empty());
    assert_eq!(result.rejected.len(), 3);
}

#[test]
fn disk_actions_validate_and_preserve_order() {
    let state = snapshot(true);
    let result = commands_for(
        &state,
        &[
            Action::SaveScenario {
                name: "../ñ".into(),
                seed: "42".into(),
                parameters: state.parameters.clone(),
            },
            Action::LoadScenario { name: " ".into() },
            Action::LoadScenario {
                name: "../ñ".into(),
            },
            Action::SaveScenario {
                name: "valid".into(),
                seed: "-1".into(),
                parameters: state.parameters.clone(),
            },
        ],
    );
    assert_eq!(
        result
            .rejected
            .iter()
            .map(|r| r.action_index)
            .collect::<Vec<_>>(),
        vec![1, 3]
    );
    assert_eq!(
        result.commands,
        vec![
            Command::SaveScenario(Scenario {
                name: "../ñ".into(),
                seed: 42,
                parameters: state.parameters
            }),
            Command::LoadScenario("../ñ".into()),
        ]
    );
}

#[test]
fn locks_target_only_snapshot_selection_and_debug_flags_are_explicit() {
    let state = snapshot(true);
    let locks = BodyLocks {
        translation: [false, false, true],
        rotation: [true, true, false],
    };
    let debug = DebugDraw {
        colliders: true,
        joints: true,
        contacts: true,
        sleeping: true,
        velocities: true,
        centers_of_mass: true,
    };
    let actions = [
        Action::SetBodyLocks { body: 18, locks },
        Action::SetBodyLocks { body: 17, locks },
        Action::SetDebugDraw(debug),
    ];
    let result = commands_for(&state, &actions);
    assert_eq!(result.rejected[0].action_index, 0);
    assert_eq!(
        result.commands,
        vec![
            Command::SetBodyLocks { body: 17, locks },
            Command::SetDebugDraw(debug)
        ]
    );
    let mut no_selection = state;
    no_selection.selected_body = None;
    assert_eq!(
        commands_for(&no_selection, &actions[1..2]).rejected.len(),
        1
    );
}

#[test]
fn inspector_is_opt_in_and_empty_without_interaction() {
    let ctx = egui::Context::default();
    let state = snapshot(true);
    let original = state.clone();
    let mut tools = ToolsUi::default();
    assert!(!tools.is_enabled());
    let mut disabled = ctx.run_ui(egui::RawInput::default(), |ui| {
        assert!(tools.capture(ui.ctx(), &state).is_empty())
    });
    disabled.textures_delta.clear();
    tools.set_enabled(true);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        assert!(tools.capture(ui.ctx(), &state).is_empty())
    });
    assert!(!output.shapes.is_empty());
    output.textures_delta.clear();
    tools.set_enabled(false);
    assert!(!tools.is_enabled());
    assert_eq!(state, original);
}

#[test]
fn clicking_pause_captures_action_without_applying_it() {
    let ctx = egui::Context::default();
    let state = snapshot(false);
    let original = state.clone();
    let mut tools = ToolsUi::default();
    tools.set_enabled(true);
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1024.0, 900.0),
        )),
        ..Default::default()
    };
    let mut warmup = ctx.run_ui(input.clone(), |ui| {
        tools.capture(ui.ctx(), &state);
    });
    warmup.textures_delta.clear();
    let mut output = ctx.run_ui(input.clone(), |ui| {
        tools.capture(ui.ctx(), &state);
    });
    let pause_pos = output.shapes.iter().find_map(|shape| {
        if let egui::epaint::Shape::Text(text) = &shape.shape {
            (text.galley.text() == "Pause").then(|| text.pos + text.galley.rect.center().to_vec2())
        } else {
            None
        }
    });
    output.textures_delta.clear();
    let pause_pos = pause_pos.expect("pause button is rendered");

    input.events = vec![
        egui::Event::PointerMoved(pause_pos),
        egui::Event::PointerButton {
            pos: pause_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let mut down = ctx.run_ui(input.clone(), |ui| {
        tools.capture(ui.ctx(), &state);
    });
    down.textures_delta.clear();
    input.events = vec![egui::Event::PointerButton {
        pos: pause_pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }];
    let mut actions = Vec::new();
    let mut up = ctx.run_ui(input, |ui| {
        actions = tools.capture(ui.ctx(), &state);
    });
    up.textures_delta.clear();
    assert_eq!(actions, vec![Action::SetPaused(true)]);
    assert_eq!(
        commands_for(&state, &actions).commands,
        vec![Command::SetPaused(true)]
    );
    assert_eq!(state, original);
}

#[test]
fn gallery_selection_is_local_until_load_is_clicked() {
    let ctx = egui::Context::default();
    let mut state = snapshot(true);
    state.scene_examples = ["Default example", "Chain example"]
        .iter()
        .map(|label| flex_tools::SceneExample {
            id: label.to_string(),
            label: label.to_string(),
            description: "Example description".into(),
        })
        .collect();
    let original = state.clone();
    let mut tools = ToolsUi::default();
    tools.set_enabled(true);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 1000.0),
        )),
        ..Default::default()
    };
    let mut draw = |events| {
        let mut actions = Vec::new();
        let mut input = input.clone();
        input.events = events;
        let mut output = ctx.run_ui(input, |ui| actions = tools.capture(ui.ctx(), &state));
        output.textures_delta.clear();
        (output, actions)
    };
    let position = |output: &egui::FullOutput, label: &str| {
        output
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::epaint::Shape::Text(text) = &shape.shape {
                    (text.galley.text() == label)
                        .then(|| text.pos + text.galley.rect.center().to_vec2())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| panic!("missing UI text: {label}"))
    };
    let click = |pos, pressed| {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    draw(Vec::new());
    let (output, actions) = draw(Vec::new());
    assert!(actions.is_empty());
    let combo = position(&output, "Default example");
    draw(click(combo, true));
    draw(click(combo, false));
    let (output, _) = draw(Vec::new());
    let chain = position(&output, "Chain example");
    draw(click(chain, true));
    let (_, actions) = draw(click(chain, false));
    assert!(actions.is_empty());
    let (output, _) = draw(Vec::new());
    let load = position(&output, "Load example");
    draw(click(load, true));
    let (_, actions) = draw(click(load, false));
    assert_eq!(
        actions,
        vec![Action::LoadSceneExample("Chain example".into())]
    );
    assert_eq!(state, original);
}
