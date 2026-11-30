use deformables_experiment::{
    destruction::{measure_bonded_impact, measure_bonded_impact_observed},
    lateral::{measure_rigid_impact, measure_rigid_impact_observed},
    trace::{bonded_frames, impact_frames, to_json},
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
fn traces_have_one_frame_per_step_and_valid_header() {
    let impact = impact_frames().unwrap();
    let bonded = bonded_frames().unwrap();
    assert_eq!(impact.len(), 181);
    assert_eq!(bonded.len(), 241);
    let json = to_json("task-023-bonded", &bonded);
    assert!(json.starts_with("{\"format\":\"flex-trace\",\"version\":1,"));
    assert!(!json.contains("NaN") && !json.contains("inf"));
}
