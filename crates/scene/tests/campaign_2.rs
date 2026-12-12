use flex_physics::ControlInput;
use flex_scene::{AbilityName, GameplayState, Outcome, Scene, load_campaign, parse};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug)]
struct RouteResult {
    win_step: Option<usize>,
    player_x: f32,
    player_y: f32,
    jumps: u64,
    abilities: flex_physics::Abilities,
    heavy_box_x: Option<f32>,
}

fn campaign_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("schemas")
        .join("examples")
        .join("campaign-2")
        .join("campaign.json")
}

fn run_scene(mut scene: Scene, missing: Option<AbilityName>, idle: bool) -> RouteResult {
    let scene_name = scene.name().unwrap_or_default().to_owned();
    let heavy_box = scene.box_id("heavy_box");
    if let Some(ability) = missing {
        let document = fs::read_to_string(scene_path(&scene_name)).unwrap();
        let mut document: Value = serde_json::from_str(&document).unwrap();
        if let Some(start) = document
            .get_mut("player")
            .and_then(|player| player.get_mut("start_abilities"))
            .and_then(Value::as_array_mut)
        {
            start.retain(|value| value.as_str() != Some(ability.as_str()));
        }
        if let Some(pickups) = document["gameplay"]["pickups"].as_array_mut() {
            pickups.retain(|pickup| pickup["ability"].as_str() != Some(ability.as_str()));
        }
        scene = parse(document.to_string().as_bytes()).unwrap();
    }

    let gameplay = scene.gameplay().unwrap().clone();
    let mut simulation = scene.build().unwrap();
    let mut state = GameplayState::new(&gameplay, &simulation);
    let max_steps = if scene_name == "La rejilla fluida" {
        1500
    } else {
        900
    };
    for step in 0..max_steps {
        let input = if idle {
            ControlInput::default()
        } else if scene_name == "La rejilla fluida" {
            let player = simulation.box_state(scene.player().unwrap()).unwrap();
            let px = player.pose.translation[0];
            let py = player.pose.translation[1];
            let bx = heavy_box
                .map(|id| simulation.box_state(id).unwrap().pose.translation[0])
                .unwrap_or(0.0);
            if px < 7.0 {
                ControlInput {
                    move_x: 1.0,
                    ..ControlInput::default()
                }
            } else if px < 9.5 && py > 2.0 {
                ControlInput {
                    move_x: 1.0,
                    melt: true,
                    ..ControlInput::default()
                }
            } else if py > 2.0 && px < 19.0 && bx < 15.6 {
                ControlInput {
                    move_x: 1.0,
                    heavy: true,
                    ..ControlInput::default()
                }
            } else if py > 2.0 && px < 19.0 {
                ControlInput {
                    move_x: if px > 13.8 { -1.0 } else { 0.0 },
                    melt: px <= 14.3,
                    ..ControlInput::default()
                }
            } else if px < 23.8 {
                ControlInput {
                    move_x: 1.0,
                    melt: true,
                    ..ControlInput::default()
                }
            } else {
                ControlInput {
                    move_x: 1.0,
                    jump: (step % 72) < 36,
                    ..ControlInput::default()
                }
            }
        } else {
            let jump = match scene_name.as_str() {
                "La pared pegajosa" => step >= 160 && (step - 160) % 64 < 24,
                "La caja pesada" => step >= 250 && (step - 250) % 72 < 36,
                _ => false,
            };
            ControlInput {
                move_x: 1.0,
                jump,
                squeeze: true,
                heavy: true,
                melt: false,
            }
        };
        simulation.set_control_input(input).unwrap();
        simulation.advance_steps(1).unwrap();
        assert!(simulation.diagnostics().fault.is_none(), "step {step}");
        for id in simulation.box_ids() {
            let state = simulation.box_state(id).unwrap();
            assert!(state.pose.translation.iter().all(|value| value.is_finite()));
            assert!(state.linear_velocity.iter().all(|value| value.is_finite()));
        }
        let granted = state.observe(&gameplay, &simulation);
        if !granted.is_empty() {
            let mut abilities = simulation.abilities().unwrap();
            for ability in granted {
                ability.grant(&mut abilities);
            }
            simulation.set_abilities(abilities).unwrap();
        }
        if state.outcome() == Outcome::Won {
            let player = simulation.box_state(scene.player().unwrap()).unwrap();
            let controller = simulation.controller_state().unwrap();
            return RouteResult {
                win_step: Some(step + 1),
                player_x: player.pose.translation[0],
                player_y: player.pose.translation[1],
                jumps: controller.jumps,
                abilities: controller.abilities,
                heavy_box_x: heavy_box
                    .map(|id| simulation.box_state(id).unwrap().pose.translation[0]),
            };
        }
    }
    let player = simulation.box_state(scene.player().unwrap()).unwrap();
    let controller = simulation.controller_state().unwrap();
    RouteResult {
        win_step: None,
        player_x: player.pose.translation[0],
        player_y: player.pose.translation[1],
        jumps: controller.jumps,
        abilities: controller.abilities,
        heavy_box_x: heavy_box.map(|id| simulation.box_state(id).unwrap().pose.translation[0]),
    }
}

fn scene_path(name: &str) -> PathBuf {
    let file = match name {
        "El tunel estrecho" => "level-1.scene.json",
        "La pared pegajosa" => "level-2.scene.json",
        "La caja pesada" => "level-3.scene.json",
        "La rejilla fluida" => "level-4.scene.json",
        _ => panic!("unknown campaign-2 scene {name}"),
    };
    campaign_path().parent().unwrap().join(file)
}

#[test]
fn campaign_2_routes_win_idle_does_not_and_required_abilities_gate_routes() {
    let campaign = load_campaign(&campaign_path()).unwrap();
    assert_eq!(campaign.levels.len(), 4);
    for (index, path) in campaign.levels.iter().enumerate() {
        let scene = parse(&fs::read(path).unwrap()).unwrap();
        let result = run_scene(scene.clone(), None, false);
        println!(
            "level {}: win_step={:?}, player=({:.3},{:.3}), jumps={}, abilities={:?}, heavy_box_x={:?}",
            index + 1,
            result.win_step,
            result.player_x,
            result.player_y,
            result.jumps,
            result.abilities,
            result.heavy_box_x
        );
        assert!(
            result.win_step.is_some(),
            "level {} route did not win: {result:?}",
            index + 1
        );
        match index {
            0 => assert_eq!(result.win_step, Some(342)),
            1 => assert_eq!(result.win_step, Some(514)),
            2 => assert_eq!(result.win_step, Some(529)),
            _ => {}
        }
        assert!(
            result.abilities.squeeze,
            "level {} route never obtained squeeze: {result:?}",
            index + 1
        );
        if index > 0 {
            assert!(
                result.abilities.stick,
                "level {} route never obtained stick: {result:?}",
                index + 1
            );
        }
        if index > 1 {
            assert!(
                result.abilities.heavy,
                "level {} route never obtained heavy: {result:?}",
                index + 1
            );
            let min_box_x = if index == 2 { 17.0 } else { 15.5 };
            assert!(
                result.heavy_box_x.is_some_and(|x| x > min_box_x),
                "level {} route did not push the heavy box past {min_box_x}: {result:?}",
                index + 1
            );
        }
        if index > 2 {
            assert!(
                result.abilities.melt,
                "level {} route never obtained melt: {result:?}",
                index + 1
            );
        }
        let idle = run_scene(scene.clone(), None, true);
        assert!(
            idle.win_step.is_none(),
            "level {} idle route won: {idle:?}",
            index + 1
        );
        let required: &[AbilityName] = match index {
            0 => &[AbilityName::Squeeze],
            1 => &[AbilityName::Stick],
            2 => &[AbilityName::Heavy],
            _ => &[AbilityName::Melt, AbilityName::Heavy, AbilityName::Stick],
        };
        for &ability in required {
            let without_required = run_scene(scene.clone(), Some(ability), false);
            assert!(
                without_required.win_step.is_none(),
                "level {} won without {ability:?}: {without_required:?}",
                index + 1
            );
        }
    }
}
