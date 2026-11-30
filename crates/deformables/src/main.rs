use deformables_experiment::destruction::measure_bonded_impact;
use deformables_experiment::lateral::{
    Disturbance, measure_automatic_tearing, measure_drift, measure_ground_contact,
    measure_rigid_impact,
};
use deformables_experiment::{Scenario, benchmark, check_state, cut_in_half, skinned_scene};

fn main() -> Result<(), String> {
    for scenario in [Scenario::SoftOnly, Scenario::DeformableCollider] {
        let timing = benchmark(scenario, 60, 300)?;
        println!(
            "{scenario:?}: 60 warmup + 300 steps, mean {:.3} ms, p95 {:.3} ms",
            timing.mean.as_secs_f64() * 1000.0,
            timing.p95.as_secs_f64() * 1000.0,
        );
    }

    let (mut world, body) = skinned_scene();
    world.step();
    check_state(&world)?;
    let event = cut_in_half(&mut world, body).ok_or("blade missed the soft body")?;
    let pieces: Vec<_> = event.bodies().collect();
    if pieces.len() != 2 {
        return Err(format!("expected two pieces, got {}", pieces.len()));
    }
    for _ in 0..120 {
        world.step();
        check_state(&world)?;
    }
    println!(
        "Soft-body cut: {} pieces, {} torn cells; 120 fixed steps remained finite",
        pieces.len(),
        event.torn_cells.len(),
    );

    for disturbance in [
        Disturbance::Uniform,
        Disturbance::Localized,
        Disturbance::Continuous,
    ] {
        for controlled in [false, true] {
            let measurement = measure_drift(controlled, disturbance, 1.0)?;
            println!(
                "Lateral disturbance={disturbance:?} controlled={controlled}: max particle dz {:.6} m, max COM dz {:.6} m, final COM {:?}",
                measurement.max_particle_z, measurement.max_center_z, measurement.final_center,
            );
        }
    }
    for enabled in [false, true] {
        let measurement = measure_automatic_tearing(enabled)?;
        println!("Automatic tear threshold enabled={enabled}: {measurement:?}");
    }
    for controlled in [false, true] {
        let measurement = measure_ground_contact(controlled)?;
        println!("Ground contact controlled={controlled}: {measurement:?}");
    }
    for controlled in [false, true] {
        let measurement = measure_rigid_impact(controlled)?;
        println!("Rigid impact controlled={controlled}: {measurement:?}");
    }
    for speed in [0.4, 1.0, 2.0, 3.0, 6.0] {
        let measurement = measure_bonded_impact(speed, None)?;
        println!(
            "Unbreakable bonded impact speed={speed}: max joint linear impulse {:.6} N*s, contact steps {}",
            measurement.max_joint_linear_impulse, measurement.contact_steps,
        );
    }
    for (speed, threshold) in [(0.4, Some(0.1)), (6.0, Some(0.1)), (6.0, None)] {
        let measurement = measure_bonded_impact(speed, threshold)?;
        println!("Bonded impact speed={speed} threshold={threshold:?}: {measurement:?}");
    }
    Ok(())
}
