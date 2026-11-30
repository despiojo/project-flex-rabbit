//! Writes the TASK-022 impact and TASK-023 bonded-fragment traces for the
//! live application's opt-in `--trace` replay. Refuses to overwrite files.
//!
//! `cargo +1.99.1-x86_64-pc-windows-msvc run --release --locked --manifest-path crates\deformables\Cargo.toml --example trace -- target\traces`

use deformables_experiment::trace::{bonded_frames, impact_frames, to_json};
use std::{fs::OpenOptions, io::Write, path::PathBuf};

fn main() -> Result<(), String> {
    let dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: trace <output-dir>")?,
    );
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (file, name, frames) in [
        (
            "task-022-impact.trace.json",
            "task-022-impact",
            impact_frames()?,
        ),
        (
            "task-023-bonded.trace.json",
            "task-023-bonded",
            bonded_frames()?,
        ),
    ] {
        let path = dir.join(file);
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        out.write_all(to_json(name, &frames).as_bytes())
            .map_err(|e| e.to_string())?;
        println!("{} frames -> {}", frames.len(), path.display());
    }
    Ok(())
}
