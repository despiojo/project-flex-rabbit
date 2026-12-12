use deformables_experiment::{
    bridge::{
        BREAK_TENSION, Bridge, Config, HEAVY_MASS, LIGHT_MASS, LOAD_STEPS, SETTLE_STEPS, measure,
    },
    destruction::{
        WALL_BREAK_THRESHOLD, WALL_IMPACT_SPEED, measure_bonded_impact,
        measure_bonded_impact_observed, measure_wall_impact,
    },
    lateral::{measure_rigid_impact, measure_rigid_impact_observed},
    trace::{bonded_frames, bridge_frames, impact_frames, to_json, wall_frames},
};

#[test]
fn bridge_observation_preserves_state_and_trace_marks_actual_rupture() {
    for mass in [LIGHT_MASS, HEAVY_MASS] {
        let config = Config {
            mass,
            break_tension: Some(BREAK_TENSION),
            drive: true,
        };
        let mut count = 0;
        let observed = Bridge::new(config)
            .unwrap()
            .run(&mut |_| count += 1)
            .unwrap();
        assert_eq!(observed, measure(config).unwrap());
        assert_eq!(count, SETTLE_STEPS + LOAD_STEPS + 1);
    }
    let heavy = measure(Config {
        mass: HEAVY_MASS,
        break_tension: Some(BREAK_TENSION),
        drive: true,
    })
    .unwrap();
    let frames = bridge_frames().unwrap();
    assert_eq!(frames.len(), SETTLE_STEPS + LOAD_STEPS + 1);
    let json = to_json("tearable-3d-bridge", &frames);
    assert!(json.starts_with("{\"format\":\"flex-trace\",\"version\":1,"));
    assert!(!json.contains("NaN") && !json.contains("inf"));
    let rendered: Vec<_> = json.lines().skip(1).take(frames.len()).collect();
    let broken = "\"color\":[1,0.15,0.1,1]";
    assert_eq!(
        rendered.iter().position(|line| line.contains(broken)),
        Some(heavy.events[0].tick)
    );
    assert!(rendered.last().unwrap().contains(broken));
}

#[test]
fn observing_a_run_does_not_change_its_measurement() {
    let mut frames = 0;
    let observed = measure_rigid_impact_observed(true, &mut |_, _, _| frames += 1).unwrap();
    assert_eq!(observed, measure_rigid_impact(true).unwrap());
    assert_eq!(frames, 181);

    let mut frames = 0;
    let observed = measure_bonded_impact_observed(6.0, Some(0.1), &mut |_| frames += 1).unwrap();
    assert_eq!(observed, measure_bonded_impact(6.0, Some(0.1)).unwrap());
    assert_eq!(frames, 241);
}

#[test]
fn wall_trace_keeps_every_body_and_marks_fracture_on_the_measured_tick() {
    let run = measure_wall_impact(WALL_IMPACT_SPEED, Some(WALL_BREAK_THRESHOLD), true).unwrap();
    let frames = wall_frames().unwrap();
    assert_eq!(frames.len(), 241);
    let json = to_json("bonded-wall-ccd", &frames);
    let rendered: Vec<_> = json
        .lines()
        .filter(|line| line.starts_with('{'))
        .skip(1)
        .collect();
    assert_eq!(rendered.len(), frames.len());
    assert!(
        rendered
            .iter()
            .all(|line| line.matches("\"center\":").count() == 7)
    );
    let broken_color = "\"color\":[1,0.15,0.1,1]";
    assert_eq!(
        rendered.iter().position(|line| line.contains(broken_color)),
        Some(run.events[0].tick)
    );
    assert!(rendered.last().unwrap().contains(broken_color));
}

#[test]
fn traces_have_one_frame_per_step_and_valid_header() {
    let impact = impact_frames().unwrap();
    let bonded = bonded_frames().unwrap();
    assert_eq!(impact.len(), 181);
    assert_eq!(bonded.len(), 241);
    let json = to_json("task-023-bonded", &bonded);
    assert!(json.starts_with("{\"format\":\"flex-trace\",\"version\":1,"));
    assert!(!json.contains("NaN") && !json.contains("inf"));
}
