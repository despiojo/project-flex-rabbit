use flex_ragdoll_experiment::{Experiment, SEED, STEPS, final_position_drift};

fn main() -> Result<(), &'static str> {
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
    Ok(())
}
