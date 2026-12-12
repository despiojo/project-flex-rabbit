use deformables_experiment::{
    destruction::{
        WALL_BREAK_THRESHOLD, WALL_GENTLE_SPEED, WALL_IMPACT_SPEED, measure_wall_impact,
    },
    trace::{to_json, wall_frames},
};
use std::{fs::OpenOptions, io::Write, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: wall_trace <output.json>")?,
    );
    for (speed, threshold, ccd) in [
        (0.0, Some(WALL_BREAK_THRESHOLD), true),
        (WALL_GENTLE_SPEED, None, true),
        (WALL_GENTLE_SPEED, Some(WALL_BREAK_THRESHOLD), true),
        (WALL_IMPACT_SPEED, None, true),
        (WALL_IMPACT_SPEED, Some(WALL_BREAK_THRESHOLD), true),
        (WALL_IMPACT_SPEED, Some(WALL_BREAK_THRESHOLD), false),
    ] {
        let result = measure_wall_impact(speed, threshold, ccd)?;
        println!("speed={speed}, threshold={threshold:?}, ccd={ccd}: {result:?}");
    }
    let frames = wall_frames()?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .write_all(to_json("bonded-wall-ccd", &frames).as_bytes())?;
    println!("{} frames -> {}", frames.len(), path.display());
    Ok(())
}
