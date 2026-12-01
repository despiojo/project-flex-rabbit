use flex_physics::ControlInput;
use flex_scene::Outcome;

fn load() -> flex_scene::Scene {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/examples");
    let source = include_bytes!("../../../schemas/examples/showcase.scene.json");
    let mut loads = Vec::new();
    let scene = flex_scene::parse_with_models(source, &mut |model| {
        loads.push(model.to_owned());
        flex_model::load_file(&dir.join(model))
    })
    .unwrap();
    assert_eq!(loads.len(), 4, "duck, crate, board and Blender rock");
    scene
}

fn route_input(step: u32) -> ControlInput {
    ControlInput {
        move_x: if (30..78).contains(&step) || (110..155).contains(&step) || step >= 180 {
            1.0
        } else {
            0.0
        },
        jump: [48, 115, 180].contains(&step),
        ..ControlInput::default()
    }
}

#[test]
fn showcase_route_reaches_the_goal_with_dynamic_bodies_in_frame() {
    let scene = load();
    let gameplay = scene.gameplay().unwrap();
    let player = scene.player().unwrap();
    assert_eq!(scene.articulation().joints.len(), 2);
    let mut sim = scene.build().unwrap();
    let (mut max_speed, mut abs_z, mut overlap) = (0.0_f32, 0.0_f32, 0.0_f32);
    for step in 0..360 {
        sim.set_control_input(route_input(step)).unwrap();
        sim.advance_steps(1).unwrap();
        assert!(sim.diagnostics().fault.is_none(), "fault at step {step}");
        for id in sim.box_ids() {
            let state = sim.box_state(id).unwrap();
            let [x, y, z] = state.pose.translation;
            assert!([x, y, z].iter().all(|v| v.is_finite()));
            // Fixed side camera: X within ±7.11 m, Y within -2..6 m.
            assert!(
                x.abs() <= 7.11 && (-2.0..=6.0).contains(&y),
                "{id:?} left the frame at step {step}: {x} {y}"
            );
            let speed = state
                .linear_velocity
                .iter()
                .map(|v| v * v)
                .sum::<f32>()
                .sqrt();
            assert!(speed.is_finite() && speed <= 50.0);
            max_speed = max_speed.max(speed);
            abs_z = abs_z.max(z.abs());
            overlap = overlap.max(-state.bottom_y);
        }
        assert!(abs_z <= 0.001, "Z drift {abs_z} at step {step}");
        match gameplay.evaluate(&sim) {
            Outcome::Won => {
                assert_eq!(sim.controller_state().unwrap().jumps, 3);
                println!(
                    "showcase: won_step={} center={:?} max_speed_mps={max_speed:.6} max_abs_z_m={abs_z:.9} aabb_floor_overlap_m={overlap:.6}",
                    step + 1,
                    sim.box_state(player).unwrap().pose.translation
                );
                return;
            }
            Outcome::Lost => panic!("lost at step {step}"),
            Outcome::Playing => {}
        }
    }
    panic!("route did not reach the goal");
}

#[test]
fn showcase_idles_for_ten_seconds_with_a_swinging_arm() {
    let scene = load();
    let gameplay = scene.gameplay().unwrap();
    let lower = scene.box_id("arm_lower").unwrap();
    let mut sim = scene.build().unwrap();
    let (mut min_x, mut max_x) = (f32::MAX, f32::MIN);
    for _ in 0..600 {
        sim.advance_steps(1).unwrap();
        assert!(sim.diagnostics().fault.is_none());
        assert_eq!(gameplay.evaluate(&sim), Outcome::Playing);
        let x = sim.box_state(lower).unwrap().pose.translation[0];
        min_x = min_x.min(x);
        max_x = max_x.max(x);
    }
    println!("showcase: arm_lower_x_range_m={min_x:.4}..{max_x:.4}");
    assert!(max_x - min_x > 2.0, "the jointed arm should keep swinging");
}
