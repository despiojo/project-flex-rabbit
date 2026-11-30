//! Writes a `flex-trace` v1 of both TASK-024 variants (control on the left,
//! coupled on the right) for the live application's opt-in `--trace` replay.
//! Trace frame `n` is the state after `4n` solver steps of 1/240 s, so one
//! frame per 1/60 s live step. Refuses to overwrite the output file.
//!
//! `cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\fluids\Cargo.toml --example trace -- target\traces\task-024-fluid.trace.json`

use fluid_coupling_experiment::{Experiment, VIEW};
use std::{fmt::Write as _, fs::OpenOptions, io::Write as _};

const STEPS: usize = 2400;
const STRIDE: usize = 4;
const PANELS: [(bool, f32); 2] = [(false, -3.3), (true, 3.3)];
const DY: f32 = 2.2;

fn num(out: &mut String, v: f32) {
    let r = (v * 10_000.0).round() / 10_000.0;
    let _ = write!(out, "{}", if r == 0.0 { 0.0 } else { r });
}

fn arr(out: &mut String, values: &[f32]) {
    out.push('[');
    for (i, &v) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        num(out, v);
    }
    out.push(']');
}

fn boxed(out: &mut String, center: [f32; 3], half: [f32; 3], color: [f32; 4]) {
    out.push_str("{\"center\":");
    arr(out, &center);
    out.push_str(",\"half_extents\":");
    arr(out, &half);
    out.push_str(",\"color\":");
    arr(out, &color);
    out.push('}');
}

fn main() -> Result<(), String> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: trace <output.json>")?;
    let (radius, half, min, max) = VIEW;
    let mut runs = PANELS.map(|(coupled, _)| Experiment::new(coupled));
    let mut out = String::from(
        "{\"format\":\"flex-trace\",\"version\":1,\"name\":\"task-024-fluid\",\"frames\":[",
    );
    for frame in 0..=STEPS / STRIDE {
        if frame > 0 {
            for run in &mut runs {
                for _ in 0..STRIDE {
                    run.step()?;
                }
            }
            out.push(',');
        }
        out.push_str("\n{\"boxes\":[");
        let mut first = true;
        let mut segments = Vec::new();
        for (run, (_, dx)) in runs.iter().zip(PANELS) {
            let at = |p: [f32; 3]| [p[0] + dx, p[1] + DY, p[2]];
            for p in run.particle_positions() {
                if !first {
                    out.push(',');
                }
                first = false;
                boxed(
                    &mut out,
                    at([p.x, p.y, 0.0]),
                    [radius, radius, radius],
                    [0.3, 0.75, 1.0, 1.0],
                );
            }
            let b = run.body_translation();
            out.push(',');
            boxed(
                &mut out,
                at([b.x, b.y, b.z]),
                [half.x, half.y, half.z],
                [1.0, 0.5, 0.1, 1.0],
            );
            let corners = [
                [min.x, min.y],
                [max.x, min.y],
                [max.x, max.y],
                [min.x, max.y],
            ];
            for i in 0..4 {
                let (a, c) = (corners[i], corners[(i + 1) % 4]);
                let (a, c) = (at([a[0], a[1], -0.2]), at([c[0], c[1], -0.2]));
                segments.push([a[0], a[1], a[2], c[0], c[1], c[2]]);
            }
        }
        out.push_str("],\"lines\":[{\"color\":[0.6,0.6,0.65,1],\"segments\":[");
        for (i, s) in segments.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            arr(&mut out, s);
        }
        out.push_str("]}]}");
    }
    out.push_str("\n]}\n");
    for (run, (coupled, _)) in runs.iter().zip(PANELS) {
        println!("coupled={coupled} {:?}", run.measurement());
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.to_string_lossy()))?;
    file.write_all(out.as_bytes()).map_err(|e| e.to_string())?;
    println!(
        "{} frames -> {}",
        STEPS / STRIDE + 1,
        path.to_string_lossy()
    );
    Ok(())
}
