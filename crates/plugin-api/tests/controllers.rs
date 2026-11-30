//! Deterministic evaluation of the AG-32 example controller.

#[allow(dead_code)]
#[path = "../examples/balance_damper.rs"]
mod balance_damper;

use balance_damper::{DEADBAND, STEPS, TrialConfig, run_trial};

fn trial(kick: f32, active_damping: Option<f32>) -> balance_damper::TrialMetrics {
    run_trial(TrialConfig {
        kick,
        steps: STEPS,
        active_damping,
        deadband: DEADBAND,
    })
}

#[test]
fn repeated_trials_are_bitwise_identical() {
    let bits = |metrics: balance_damper::TrialMetrics| {
        let balance_damper::TrialMetrics {
            max_tilt,
            final_tilt,
            final_angular_speed,
            toppled,
            min_bottom_y,
            commands_applied,
            commands_rejected,
            faulted,
            final_translation,
            final_rotation,
        } = metrics;
        (
            [max_tilt, final_tilt, final_angular_speed, min_bottom_y].map(f32::to_bits),
            toppled,
            commands_applied,
            commands_rejected,
            faulted,
            final_translation.map(f32::to_bits),
            final_rotation.map(f32::to_bits),
        )
    };
    for damping in [Some(80.0), None] {
        assert_eq!(bits(trial(2.0, damping)), bits(trial(2.0, damping)));
    }
}

#[test]
fn damper_prevents_topple_within_measured_limit() {
    let baseline = trial(2.0, None);
    assert!(baseline.toppled);
    assert_eq!(baseline.commands_applied, 0);

    let controlled = trial(2.0, Some(80.0));
    assert!(!controlled.toppled, "{controlled:?}");
    assert!(controlled.final_tilt < 1e-3, "{controlled:?}");
    assert!(controlled.commands_applied > 0);
    assert_eq!(controlled.commands_rejected, 0);
    assert!(!controlled.faulted);
    assert!(controlled.min_bottom_y > -1e-3, "{controlled:?}");

    // Damping only dissipates: a stronger push still topples the box.
    assert!(trial(3.0, Some(80.0)).toppled);
}
