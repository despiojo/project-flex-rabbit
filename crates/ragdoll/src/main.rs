use flex_ragdoll_experiment::balance::standing_balance_trace;
use flex_ragdoll_experiment::gait::{gait_trace, run_gait_sweep};
use flex_ragdoll_experiment::spatial::{
    SpatialExperiment, default_scenario, final_position_drift as spatial_drift,
};
use flex_ragdoll_experiment::tuning::{run_shoulder_sweep, shoulder_sweep_trace};
use flex_ragdoll_experiment::{Experiment, SEED, STEPS, final_position_drift};

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() == 1 && args[0] == "--shoulder-sweep" {
        return run_shoulder_sweep();
    }
    if args.len() == 1 && args[0] == "--gait-sweep" {
        return run_gait_sweep();
    }
    if args.len() == 2
        && matches!(
            args[0].as_str(),
            "--shoulder-sweep-trace" | "--balance-trace" | "--gait-trace"
        )
    {
        use std::io::Write;
        let trace = match args[0].as_str() {
            "--balance-trace" => standing_balance_trace()?,
            "--gait-trace" => gait_trace()?,
            _ => shoulder_sweep_trace()?,
        };
        // Never overwrite an existing trace.
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&args[1])
            .map_err(|e| format!("{}: {e}", args[1]))?;
        file.write_all(trace.as_bytes())
            .map_err(|e| e.to_string())?;
        println!("trace -> {}", args[1]);
        return Ok(());
    }
    if !args.is_empty() {
        return Err(
            "usage: flex-ragdoll-experiment [--shoulder-sweep | --gait-sweep | --shoulder-sweep-trace PATH | --balance-trace PATH | --gait-trace PATH]"
                .into(),
        );
    }
    let first = Experiment::new(SEED).run(STEPS)?;
    let second = Experiment::new(SEED).run(STEPS)?;
    println!("seed={SEED} steps={STEPS} dt=1/60 s");
    println!(
        "final position drift max: {:.9} m",
        final_position_drift(&first, &second)
    );
    println!(
        "complete final states equal: {}",
        first.final_state == second.final_state
    );
    println!(
        "max |z|: {:.6} m; max |x|: {:.6} m; max |delta x|: {:.6} m",
        first.max_depth, first.max_lateral, first.max_lateral_displacement
    );
    println!(
        "max |rotation-vector XYZ|: {:?} rad; max speed: {:.6} m/s",
        first.max_angles, first.max_speed
    );
    println!("shoulder angles (step, rad): {:?}", first.shoulder_samples);
    for (index, body) in first.final_state.iter().enumerate() {
        println!("body {index} final position: {:?}", body.position);
    }

    for enabled in [true, false] {
        let report = default_scenario(enabled).run(STEPS)?;
        let repeat = default_scenario(enabled).run(STEPS)?;
        println!("\nspherical scenario controllers={enabled}");
        println!(
            "final drift: {:.9} m; states equal: {}",
            spatial_drift(&report, &repeat),
            report.final_state == repeat.final_state
        );
        println!(
            "max |z|={:.6} m; max |delta x|={:.6} m; max |rotvec xyz|={:?} rad",
            report.max_depth, report.max_lateral_displacement, report.max_rotation_vector
        );
        println!(
            "max speed={:.6} m/s; angular speed={:.6} rad/s; floor penetration={:.6} m; joint gap={:.6} m",
            report.max_speed,
            report.max_angular_speed,
            report.max_penetration,
            report.max_joint_gap
        );
        println!(
            "max balance torque={:.6} Nm; max target={:.6} rad; foot contact (step, torso pre-step vy)={:?}; landing control steps={}",
            report.max_balance_torque,
            report.max_target_angle,
            report.first_foot_contact,
            report.landing_control_steps
        );
        println!(
            "reach target: {:?}; error start/end: {:?} / {:?} m",
            report.reach_target, report.reach_start_error, report.reach_end_error
        );
        for sample in &report.samples {
            println!("{sample:?}");
        }
    }
    let no_recoil = SpatialExperiment::with_recoil(SEED, true, false).run(STEPS)?;
    println!("\nspherical controllers=true without recoil impulse:");
    for sample in no_recoil.samples.iter().filter(|s| s.step >= 360) {
        println!("{sample:?}");
    }
    let no_reach = SpatialExperiment::with_reach(SEED, true, false).run(360)?;
    println!(
        "\nspherical controllers=true without reach target: target={:?}; error start/end={:?} / {:?} m",
        no_reach.reach_target, no_reach.reach_start_error, no_reach.reach_end_error
    );
    for (name, mut variant) in [
        (
            "without landing",
            SpatialExperiment::with_landing(SEED, false),
        ),
        (
            "without balance",
            SpatialExperiment::with_balance(SEED, false),
        ),
    ] {
        let report = variant.run(180)?;
        println!("\nspherical controllers=true {name}:");
        for sample in &report.samples {
            println!("{sample:?}");
        }
    }
    Ok(())
}
