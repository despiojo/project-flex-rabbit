//! `cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\fluids\Cargo.toml --example waves_trace -- <new-output.json>`

use fluid_coupling_experiment::waves::{Basin, STEPS, export_trace};
use std::path::PathBuf;

fn main() -> Result<(), String> {
    let path = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: waves_trace <new-output.json>")?,
    );
    let driven = export_trace(&path, true)?;
    println!("driven=true {driven:#?}");
    let mut control = Basin::new(false);
    for _ in 0..STEPS {
        control.step()?;
    }
    println!("driven=false {:#?}", control.measurement());
    println!("601 frames -> {}", path.display());
    Ok(())
}
