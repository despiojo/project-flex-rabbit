use fluid_coupling_experiment::Experiment;
use std::time::Instant;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let rigid_walls = match (args.next().as_deref(), args.next()) {
        (None, None) => false,
        (Some("--rigid-walls"), None) => true,
        _ => return Err("usage: fluid-coupling-experiment [--rigid-walls]".into()),
    };
    for coupled in [false, true] {
        let mut experiment = if rigid_walls {
            Experiment::with_rigid_walls(coupled)
        } else {
            Experiment::new(coupled)
        };
        let started = Instant::now();
        for step in 1..=2400 {
            experiment.step()?;
            if step == 240 || step == 2400 {
                println!(
                    "rigid_walls={rigid_walls} coupled={coupled} elapsed_s={:.3} result={:?}",
                    started.elapsed().as_secs_f64(),
                    experiment.measurement()
                );
            }
        }
    }
    Ok(())
}
