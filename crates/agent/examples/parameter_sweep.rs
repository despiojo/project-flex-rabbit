//! Prints a bounded, opt-in sweep of the existing default scene as JSON.

use flex_agent::sweep::{Grid, evaluate};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let example = flex_scene::EXAMPLES
        .iter()
        .find(|example| example.id == "default")
        .ok_or("default scene example is missing")?;
    let scene = flex_scene::parse(example.source.as_bytes())
        .map_err(|errors| format!("invalid example: {errors:?}"))?;
    let grid = Grid {
        gravity: vec![[0.0, -9.81, 0.0], [0.0, -4.0, 0.0]],
        damping: vec![0.0, 0.5],
        restitution: vec![0.0, 0.5],
        substeps: vec![1, 2],
    };
    let report = evaluate(&scene, &grid, 600)
        .map_err(|error| format!("{}: {}", error.code, error.message))?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
