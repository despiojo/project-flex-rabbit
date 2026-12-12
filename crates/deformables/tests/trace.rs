use deformables_experiment::{
    destruction::{
        WALL_BREAK_THRESHOLD, WALL_IMPACT_SPEED, measure_bonded_impact,
        measure_bonded_impact_observed, measure_wall_impact,
    },
    lateral::{measure_rigid_impact, measure_rigid_impact_observed},
    trace::{bonded_frames, impact_frames, to_json, wall_frames},
};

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
