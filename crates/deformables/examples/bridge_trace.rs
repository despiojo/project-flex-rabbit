use deformables_experiment::{
    bridge::{BREAK_TENSION, Config, HEAVY_MASS, LIGHT_MASS, measure},
    trace::{bridge_frames, to_json},
};
use std::{fs::OpenOptions, io::Write, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: bridge_trace <new-output.json>")?,
    );
    for (mass, drive) in [(LIGHT_MASS, false), (LIGHT_MASS, true), (HEAVY_MASS, true)] {
        for threshold in [None, Some(BREAK_TENSION)] {
            let result = measure(Config {
                mass,
                break_tension: threshold,
                drive,
            })?;
            println!("mass={mass}, drive={drive}, threshold={threshold:?}: {result:?}");
        }
    }
    let frames = bridge_frames()?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .write_all(to_json("tearable-3d-bridge", &frames).as_bytes())?;
    println!("{} frames -> {}", frames.len(), path.display());
    Ok(())
}
