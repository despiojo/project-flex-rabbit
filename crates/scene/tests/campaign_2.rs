use flex_physics::{Abilities, ControlInput};
use flex_scene::{AbilityName, GameplayState, Outcome, load_campaign, parse};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

// Fixed-step schedules, not feedback controllers: ability-removal controls
// receive exactly the same inputs as the corresponding successful attempt.
#[derive(Clone, Copy)]
struct Segment {
    start: usize,
    move_x: f32,
    jump: bool,
    squeeze: bool,
    heavy: bool,
}

const fn right(start: usize, jump: bool, squeeze: bool, heavy: bool) -> Segment {
    Segment {
        start,
        move_x: 1.0,
        jump,
        squeeze,
        heavy,
    }
}

const ROUTES: [&[Segment]; 3] = [
    &[right(0, false, false, false), right(30, false, true, false)],
    &[
        right(0, false, false, false),
        right(125, true, false, false),
        right(143, false, false, false),
        right(144, true, false, false),
        right(182, false, false, false),
        right(183, true, false, false),
        right(221, false, false, false),
        right(222, true, false, false),
        right(260, false, false, false),
        right(280, false, true, false),
    ],
    &[
        // Push the box up the ramp to the wall, jump onto it, jump from it to
        // the wall and climb, then squeeze through the tunnel.
        right(0, false, false, true),
        right(240, true, false, false),
        right(270, false, false, false),
        right(300, true, false, false),
        right(318, false, false, false),
        right(319, true, false, false),
        right(357, false, false, false),
        right(358, true, false, false),
        right(396, false, false, false),
        right(397, true, false, false),
        right(435, false, false, false),
        right(436, true, false, false),
        right(474, false, false, false),
        right(494, false, true, false),
    ],
];

// Level 3: the box starts on the floor (bottom 0.0) and the ledge top is
// raised, reached only up the 15 degree ramp.
const LEDGE_MIN_X: f32 = 8.739;
const LEDGE_TOP: f32 = 0.6;

const ROUTE_STEPS: usize = 1_200;
const REQUIRED: [&[AbilityName]; 3] = [
    &[AbilityName::Squeeze],
    &[AbilityName::Squeeze, AbilityName::Stick],
    &[AbilityName::Squeeze, AbilityName::Stick, AbilityName::Heavy],
];

fn campaign_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("schemas")
        .join("examples")
        .join("campaign-2")
        .join("campaign.json")
}

fn input_at(step: usize, route: &[Segment]) -> ControlInput {
    route
        .iter()
        .rev()
        .find(|segment| step >= segment.start)
        .map_or(ControlInput::default(), |segment| ControlInput {
            move_x: segment.move_x,
            jump: segment.jump,
            squeeze: segment.squeeze,
            heavy: segment.heavy,
        })
}

#[derive(Debug)]
struct RouteResult {
    won_step: Option<usize>,
    jumps: u64,
    abilities: Abilities,
    final_center: [f32; 3],
    squeezed: bool,
    clung: bool,
    became_heavy: bool,
    used_box_step: bool,
    box_on_ledge: bool,
}

fn run_route(document: &Value, route: &[Segment]) -> RouteResult {
    let scene = parse(&serde_json::to_vec(document).unwrap()).unwrap();
    let gameplay = scene.gameplay().unwrap();
    let player_id = scene.player().unwrap();
    let mut sim = scene.build().unwrap();
    let mut progress = GameplayState::new(gameplay, &sim);
    let mut result = RouteResult {
        won_step: None,
        jumps: 0,
        abilities: scene.start_abilities(),
        final_center: [0.0; 3],
        squeezed: false,
        clung: false,
        became_heavy: false,
        used_box_step: false,
        box_on_ledge: false,
    };
    for step in 0..ROUTE_STEPS {
        sim.set_control_input(input_at(step, route)).unwrap();
        sim.advance_steps(1).unwrap();
        assert!(sim.diagnostics().fault.is_none(), "step {step}");
        for id in sim.box_ids() {
            let state = sim.box_state(id).unwrap();
            assert!(state.bottom_y.is_finite(), "step {step}: {state:?}");
            assert!(
                state
                    .pose
                    .translation
                    .iter()
                    .chain(&state.pose.rotation)
                    .chain(&state.previous_pose.translation)
                    .chain(&state.previous_pose.rotation)
                    .chain(&state.half_extents)
                    .chain(&state.center_of_mass)
                    .all(|value| value.is_finite()),
                "step {step}: {state:?}"
            );
            assert!(
                state.linear_velocity.iter().all(|value| value.is_finite()),
                "step {step}: {state:?}"
            );
            assert!(
                state
                    .angular_velocity
                    .iter()
                    .chain(&state.linear_acceleration)
                    .chain(&state.angular_acceleration)
                    .all(|value| value.is_finite()),
                "step {step}: {state:?}"
            );
            assert_eq!(state.pose.translation[2], 0.0);
        }
        let player = sim.box_state(player_id).unwrap();
        let controller = sim.controller_state().unwrap();
        result.squeezed |= controller.squeezed;
        result.clung |= controller.clinging;
        result.became_heavy |= controller.heavy;
        if let Some(box_id) = scene.box_id("heavy_box") {
            let step_box = sim.box_state(box_id).unwrap();
            let box_top = step_box.pose.translation[1] + step_box.half_extents[1];
            let on_ledge = step_box.pose.translation[0] - step_box.half_extents[0]
                >= LEDGE_MIN_X - 0.01
                && (step_box.bottom_y - LEDGE_TOP).abs() < 0.05;
            result.box_on_ledge |= on_ledge;
            result.used_box_step |= on_ledge
                && controller.grounded
                && (player.bottom_y - box_top).abs() < 0.05
                && (player.pose.translation[0] - step_box.pose.translation[0]).abs()
                    < player.half_extents[0] + step_box.half_extents[0];
        }
        let mut abilities = sim.abilities().unwrap();
        for ability in progress.observe(gameplay, &sim) {
            ability.grant(&mut abilities);
        }
        sim.set_abilities(abilities).unwrap();
        result.abilities = abilities;
        result.jumps = controller.jumps;
        result.final_center = player.pose.translation;
        match progress.outcome() {
            Outcome::Won => {
                result.won_step = Some(step + 1);
                break;
            }
            Outcome::Lost => break,
            Outcome::Playing => {}
        }
    }
    result
}

fn without_ability(document: &Value, ability: AbilityName) -> Value {
    let mut document = document.clone();
    document["player"]["start_abilities"]
        .as_array_mut()
        .unwrap()
        .retain(|name| name.as_str() != Some(ability.as_str()));
    document["gameplay"]["pickups"]
        .as_array_mut()
        .unwrap()
        .retain(|pickup| pickup["ability"].as_str() != Some(ability.as_str()));
    document
}

fn check_level(index: usize) {
    let campaign = load_campaign(&campaign_path()).unwrap();
    assert_eq!(campaign.levels.len(), 3);
    let path = &campaign.levels[index];
    let document: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let result = run_route(&document, ROUTES[index]);
    println!(
        "level {}: win_step={:?}, jumps={}, abilities={:?}, final={:?}",
        index + 1,
        result.won_step,
        result.jumps,
        result.abilities,
        result.final_center
    );
    assert!(result.won_step.is_some(), "level {}: {result:?}", index + 1);
    for ability in REQUIRED[index] {
        assert!(ability.is_in(result.abilities), "{ability:?}: {result:?}");
    }
    assert!(result.squeezed, "level {}: {result:?}", index + 1);
    if index > 0 {
        assert!(
            result.clung,
            "level {} did not climb: {result:?}",
            index + 1
        );
    }
    if index == 2 {
        let box_def = document["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|body| body["id"] == "heavy_box")
            .unwrap();
        let start_bottom = box_def["center"][1].as_f64().unwrap()
            - box_def["shape"]["half_extents"][1].as_f64().unwrap();
        assert!(start_bottom + 0.5 < f64::from(LEDGE_TOP), "{start_bottom}");
        assert!(result.became_heavy, "{result:?}");
        assert!(result.box_on_ledge, "{result:?}");
        assert!(result.used_box_step, "{result:?}");
    }
    let idle = run_route(&document, &[]);
    assert!(
        idle.won_step.is_none(),
        "idle won level {}: {idle:?}",
        index + 1
    );
    for ability in REQUIRED[index] {
        let control = run_route(&without_ability(&document, *ability), ROUTES[index]);
        println!(
            "level {} without {}: win_step={:?}, jumps={}, abilities={:?}, final={:?}",
            index + 1,
            ability.as_str(),
            control.won_step,
            control.jumps,
            control.abilities,
            control.final_center
        );
        assert!(!ability.is_in(control.abilities), "{control:?}");
        assert!(
            control.won_step.is_none(),
            "level {} won without {}: {control:?}",
            index + 1,
            ability.as_str()
        );
    }
}

#[test]
fn level_1_script_wins_idle_and_missing_squeeze_do_not() {
    check_level(0);
}

#[test]
fn level_2_script_wins_idle_and_missing_squeeze_or_stick_do_not() {
    check_level(1);
}

#[test]
fn level_3_script_wins_idle_and_each_missing_ability_do_not() {
    check_level(2);
}
