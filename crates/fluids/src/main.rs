use fluid_coupling_experiment::Experiment;
use std::time::Instant;

fn main() -> Result<(), String> {
    for coupled in [false, true] {
        let mut experiment = Experiment::new(coupled);
        let started = Instant::now();
        for step in 1..=2400 {
            experiment.step()?;
            if step == 240 || step == 2400 {
                println!(
                    "coupled={coupled} elapsed_s={:.3} result={:?}",
                    started.elapsed().as_secs_f64(),
                    experiment.measurement()
                );
            }
        }
    }
    Ok(())
}
