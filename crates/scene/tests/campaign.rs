use flex_physics::ControlInput;
use flex_scene::{CAMPAIGN_SCHEMA, ErrorCode, GameplayState, Outcome, load_campaign, parse};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("flex-campaign-test-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, contents).unwrap();
        path
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

const VALID_LEVEL: &str = r#"{
    "format": "flex-scene",
    "version": 1,
    "bodies": [{"id": "player"}],
    "player": {"body": "player"},
    "gameplay": {
        "goal": {"center": [0, 1, 0], "half_extents": [1, 1, 1]},
        "kill_y": -3
    }
}"#;

fn campaign(levels: Value) -> Value {
    json!({
        "format": "flex-campaign",
        "version": 1,
        "name": "test",
        "levels": levels
    })
}

fn valid_campaign_file(directory: &TestDirectory) -> PathBuf {
    directory.write(
        "campaign.json",
        &campaign(json!(["level.scene.json"])).to_string(),
    );
    directory.write("level.scene.json", VALID_LEVEL);
    directory.0.join("campaign.json")
}

#[test]
fn campaign_schema_and_loader_accept_a_relative_scene() {
    let schema: Value = serde_json::from_str(CAMPAIGN_SCHEMA).unwrap();
    let document = campaign(json!(["level.scene.json"]));
    assert!(
        jsonschema::validator_for(&schema)
            .unwrap()
            .is_valid(&document)
    );

    let directory = TestDirectory::new();
    let path = valid_campaign_file(&directory);
    let loaded = load_campaign(&path).unwrap();
    assert_eq!(loaded.name, "test");
    assert_eq!(loaded.levels, [directory.0.join("level.scene.json")]);
    let scene = parse(&fs::read(&loaded.levels[0]).unwrap()).unwrap();
    assert!(scene.player().is_some());
    assert!(scene.gameplay().is_some());
}

#[test]
fn campaign_format_errors_use_precise_json_pointers() {
    let directory = TestDirectory::new();
    directory.write("level.scene.json", VALID_LEVEL);
    let absolute = std::env::temp_dir()
        .join("outside.scene.json")
        .to_string_lossy()
        .into_owned();
    let cases = [
        (campaign(json!([])), "/levels"),
        (campaign(json!(vec!["level.scene.json"; 17])), "/levels"),
        (campaign(json!(["../level.scene.json"])), "/levels/0"),
        (campaign(json!([absolute])), "/levels/0"),
        (campaign(json!(["missing.scene.json"])), "/levels/0"),
        (campaign(json!(["no-gameplay.scene.json"])), "/levels/0"),
    ];
    directory.write(
        "no-gameplay.scene.json",
        r#"{"format":"flex-scene","version":1,"bodies":[{"id":"player"}],"player":{"body":"player"}}"#,
    );
    for (document, expected_path) in cases {
        let path = directory.write("campaign.json", &document.to_string());
        let errors = load_campaign(&path).unwrap_err();
        assert_eq!(errors[0].path, expected_path, "{document}");
    }

    let mut unknown = campaign(json!(["level.scene.json"]));
    unknown["unexpected/key~"] = json!(true);
    let path = directory.write("campaign.json", &unknown.to_string());
    let errors = load_campaign(&path).unwrap_err();
    assert_eq!(errors[0].path, "/unexpected~1key~0");
    assert_eq!(errors[0].code, ErrorCode::InvalidJson);
}

fn campaign_examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("schemas")
        .join("examples")
        .join("campaign")
        .join("campaign.json")
}

fn input_at(step: usize, segments: &[(usize, f32, bool)]) -> ControlInput {
    let (_, move_x, jump) = segments
        .iter()
        .rev()
        .find(|(start, _, _)| step >= *start)
        .copied()
        .unwrap_or((0, 0.0, false));
    ControlInput {
        move_x,
        jump,
        ..ControlInput::default()
    }
}

#[derive(Debug)]
struct RouteResult {
    won_step: Option<usize>,
    jumps: u64,
    player_x: f32,
    player_y: f32,
    touched_step_box: bool,
    rebounded_on_pad: bool,
}

fn run_route(scene_path: &Path, segments: &[(usize, f32, bool)]) -> RouteResult {
    let scene = parse(&fs::read(scene_path).unwrap()).unwrap();
    let gameplay = scene.gameplay().unwrap();
    let mut sim = scene.build().unwrap();
    let mut progress = GameplayState::new(gameplay, &sim);
    let player_id = scene.player().unwrap();
    let step_box_id = scene.box_id("step_box");
    let player_collider = sim.box_state(player_id).unwrap().collider_handle;
    let step_box_collider = step_box_id.map(|id| sim.box_state(id).unwrap().collider_handle);
    let mut touched_step_box = false;
    let mut rebounded_on_pad = false;
    let mut won_step = None;
    for step in 0..600 {
        sim.set_control_input(input_at(step, segments)).unwrap();
        sim.advance_steps(1).unwrap();
        assert!(sim.diagnostics().fault.is_none(), "step {step}");
        for id in sim.box_ids() {
            let state = sim.box_state(id).unwrap();
            assert!(state.pose.translation.iter().all(|value| value.is_finite()));
            assert!(state.linear_velocity.iter().all(|value| value.is_finite()));
            assert_eq!(state.pose.translation[2], 0.0);
        }
        let player = sim.box_state(player_id).unwrap();
        let controller = sim.controller_state().unwrap();
        if (-0.8..=0.8).contains(&player.pose.translation[0])
            && player.pose.translation[1] < 1.25
            && player.linear_velocity[1] > 0.0
            && controller.jumps == 1
        {
            rebounded_on_pad = true;
        }
        if let Some(step_box_collider) = step_box_collider {
            touched_step_box |= sim.debug_contacts().iter().any(|contact| {
                (contact.collider1 == player_collider && contact.collider2 == step_box_collider)
                    || (contact.collider2 == player_collider
                        && contact.collider1 == step_box_collider)
            });
        }
        assert!(progress.observe(gameplay, &sim).is_empty());
        assert_eq!(sim.abilities().unwrap(), flex_physics::Abilities::default());
        if progress.outcome() == Outcome::Won {
            won_step = Some(step + 1);
            break;
        }
    }
    let player = sim.box_state(player_id).unwrap();
    RouteResult {
        won_step,
        jumps: sim.controller_state().unwrap().jumps,
        player_x: player.pose.translation[0],
        player_y: player.pose.translation[1],
        touched_step_box,
        rebounded_on_pad,
    }
}

#[test]
fn campaign_levels_win_by_script_idle_never_wins_and_states_stay_finite() {
    let campaign = load_campaign(&campaign_examples()).unwrap();
    assert_eq!(campaign.levels.len(), 3);
    let routes: [&[(usize, f32, bool)]; 3] = [
        &[
            (0, 1.0, false),
            (20, 1.0, true),
            (35, 1.0, false),
            (44, 0.0, false),
            (96, 1.0, false),
            (120, 1.0, true),
            (135, 1.0, false),
            (145, 1.0, false),
            (190, 0.0, false),
        ],
        &[
            (0, 1.0, false),
            (100, 1.0, true),
            (125, 0.0, false),
            (212, 0.0, true),
            (230, 1.0, true),
            (250, 1.0, false),
            (300, 0.0, false),
        ],
        &[
            (0, 1.0, false),
            (25, 1.0, true),
            (40, 1.0, false),
            (60, -1.0, false),
            (80, 0.0, false),
            (115, 1.0, false),
            (195, 0.0, false),
        ],
    ];

    for (index, path) in campaign.levels.iter().enumerate() {
        let result = run_route(path, routes[index]);
        let (win_step, jumps) = [(174, 2), (292, 2), (196, 1)][index];
        assert_eq!(
            result.won_step,
            Some(win_step),
            "level {}: {result:?}",
            index + 1
        );
        assert_eq!(result.jumps, jumps, "level {}: {result:?}", index + 1);
        println!(
            "level {}: won_step={:?}, jumps={}, final=({}, {})",
            index + 1,
            result.won_step,
            result.jumps,
            result.player_x,
            result.player_y
        );
        if index == 1 {
            assert!(result.touched_step_box, "level 2 did not use its step box");
            assert_eq!(result.jumps, 2, "level 2 should use two jumps");
            let direct = run_route(path, &[(0, 1.0, true), (30, 1.0, false)]);
            assert!(
                !direct.touched_step_box,
                "direct route touched the step box"
            );
            assert!(
                direct.won_step.is_none(),
                "level 2 was won without the step box: {direct:?}"
            );
        }
        if index == 2 {
            assert!(
                result.rebounded_on_pad,
                "level 3 did not rebound from its pad: {result:?}"
            );
            let direct = run_route(
                path,
                &[
                    (0, 1.0, false),
                    (25, 1.0, true),
                    (40, 1.0, false),
                    (75, 1.0, false),
                    (130, 0.0, false),
                ],
            );
            assert!(!direct.rebounded_on_pad, "direct route used the bounce pad");
            assert!(
                direct.won_step.is_none(),
                "level 3 was won without the bounce pad: {direct:?}"
            );
        }

        let idle = run_route(path, &[]);
        assert!(idle.won_step.is_none(), "idle won level {}", index + 1);
        assert!(!idle.touched_step_box, "idle touched the step box");
    }
}
