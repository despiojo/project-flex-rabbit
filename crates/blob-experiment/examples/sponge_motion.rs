//! Throwaway comparison of three visual responses to the same landing pulse.

use std::{
    env,
    f64::consts::TAU,
    fs::OpenOptions,
    io::{BufWriter, Write},
    path::Path,
};

const STEPS: usize = 120;
const IMPACT: usize = 18;
const RELEASE: usize = 22;
const DT: f64 = 1.0 / 60.0;
const SIDES: usize = 32;

#[derive(Clone, Copy)]
struct Profile {
    name: &'static str,
    color: &'static str,
    trace_color: [f64; 4],
    frequency: f64,
    damping: f64,
    exact: bool,
    contour_power: f64,
}

const PROFILES: [Profile; 3] = [
    Profile {
        name: "Euler 12 Hz",
        color: "#ff9c55",
        trace_color: [1.0, 0.61, 0.33, 1.0],
        frequency: 12.0,
        damping: 0.85,
        exact: false,
        contour_power: 1.0,
    },
    Profile {
        name: "Exacto 12 Hz",
        color: "#6dd9ef",
        trace_color: [0.43, 0.85, 0.94, 1.0],
        frequency: 12.0,
        damping: 0.85,
        exact: true,
        contour_power: 1.0,
    },
    Profile {
        name: "Esponja 5 Hz",
        color: "#bc9aff",
        trace_color: [0.74, 0.60, 1.0, 1.0],
        frequency: 5.0,
        damping: 0.48,
        exact: true,
        contour_power: 0.7,
    },
];

fn run(profile: Profile) -> Result<Vec<f64>, String> {
    let omega = TAU * profile.frequency;
    let decay = profile.damping * omega;
    let oscillation = omega * (1.0 - profile.damping.powi(2)).sqrt();
    let (sin, cos) = (oscillation * DT).sin_cos();
    let fade = (-decay * DT).exp();
    let (mut scale, mut velocity) = (1.0, 0.0);
    let mut samples = vec![scale];
    for step in 0..STEPS {
        let target = if (IMPACT..RELEASE).contains(&step) {
            0.76
        } else {
            1.0
        };
        let offset = scale - target;
        if profile.exact {
            scale =
                target + fade * (offset * cos + (velocity + decay * offset) / oscillation * sin);
            velocity = fade
                * (velocity * cos
                    - (decay * velocity + omega * omega * offset) / oscillation * sin);
        } else {
            velocity += (-omega * omega * offset - 2.0 * decay * velocity) * DT;
            scale = (scale + velocity * DT).clamp(0.65, 1.15);
        }
        if !scale.is_finite() || !velocity.is_finite() || !(0.65..=1.15).contains(&scale) {
            return Err(format!(
                "{} exceeded the visual envelope at step {}",
                profile.name,
                step + 1
            ));
        }
        samples.push(scale);
    }
    Ok(samples)
}

fn contour(scale: f64, power: f64) -> [[f64; 2]; SIDES] {
    std::array::from_fn(|i| {
        let (y, x) = (TAU * i as f64 / SIDES as f64).sin_cos();
        let power = |component: f64| component.abs().powf(power).copysign(component);
        [power(x) / scale.sqrt(), (power(y) + 1.0) * scale]
    })
}

fn write_svg(path: &Path, samples: &[Vec<f64>; 3]) -> std::io::Result<()> {
    let mut out = BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
    writeln!(
        out,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 720 300">
<title>Respuesta visual a un aterrizaje sintético</title>
<rect width="720" height="300" fill="#141b29"/>
<text x="360" y="40" fill="#e2e8f0" font-family="sans-serif" font-size="21" text-anchor="middle">Un aterrizaje, tres respuestas</text>"##
    )?;
    for (index, (profile, samples)) in PROFILES.iter().zip(samples).enumerate() {
        let center = 120 + index * 240;
        let points = |sample: f64| {
            contour(sample, profile.contour_power)
                .iter()
                .map(|[x, y]| format!("{:.3},{:.3}", x * 44.0, -y * 44.0))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let frames = samples
            .iter()
            .copied()
            .map(points)
            .collect::<Vec<_>>()
            .join(";");
        writeln!(
            out,
            r##"<g transform="translate({center} 208)">
<path d="M-90 1H90" stroke="#66758c"/>
<polygon points="{}" fill="{}">
<animate attributeName="points" values="{frames}" dur="2s" repeatCount="indefinite"/>
</polygon>
<text y="47" fill="#e2e8f0" font-family="sans-serif" font-size="18" text-anchor="middle">{}</text>
</g>"##,
            points(samples[0]),
            profile.color,
            profile.name,
        )?;
    }
    writeln!(out, "</svg>")?;
    out.flush()
}

fn write_trace(path: &Path, samples: &[Vec<f64>; 3]) -> std::io::Result<()> {
    let mut out = BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
    write!(
        out,
        r#"{{"format":"flex-trace","version":1,"name":"sponge-motion","frames":["#
    )?;
    for frame in 0..=STEPS {
        if frame > 0 {
            write!(out, ",")?;
        }
        write!(out, r#"{{"lines":["#)?;
        for (index, (profile, samples)) in PROFILES.iter().zip(samples).enumerate() {
            if index > 0 {
                write!(out, ",")?;
            }
            write!(out, r#"{{"color":{:?},"segments":["#, profile.trace_color)?;
            let center = 4.0 * (index as f64 - 1.0);
            let points = contour(samples[frame], profile.contour_power);
            for i in 0..SIDES {
                let [x, y] = points[i];
                let [nx, ny] = points[(i + 1) % SIDES];
                if i > 0 {
                    write!(out, ",")?;
                }
                write!(
                    out,
                    "[{:.5},{y:.5},0,{:.5},{ny:.5},0]",
                    x + center,
                    nx + center
                )?;
            }
            write!(out, "]}}")?;
        }
        write!(out, "]}}")?;
    }
    writeln!(out, "]}}")?;
    out.flush()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let output = args
        .next()
        .ok_or("usage: sponge_motion <new.svg> [new.flex-trace.json]")?;
    let trace = args.next();
    if args.next().is_some() {
        return Err("usage: sponge_motion <new.svg> [new.flex-trace.json]".into());
    }
    let samples = [run(PROFILES[0])?, run(PROFILES[1])?, run(PROFILES[2])?];
    for (profile, scales) in PROFILES.iter().zip(&samples) {
        let min = scales.iter().copied().fold(1.0, f64::min);
        let peak = scales[RELEASE..].iter().copied().fold(1.0, f64::max);
        let settling = scales
            .iter()
            .rposition(|scale| (scale - 1.0).abs() > 0.01)
            .map(|last| last + 1)
            .filter(|&next| next <= STEPS)
            .filter(|&next| next >= RELEASE)
            .map_or_else(
                || "not settled".to_string(),
                |next| (next - RELEASE).to_string(),
            );
        let bounds = scales.iter().filter(|&&s| s == 0.65 || s == 1.15).count();
        println!(
            "{}: min={min:.4} rebound={peak:.4} settle_ticks={settling} bounds={bounds}",
            profile.name
        );
    }
    write_svg(Path::new(&output), &samples)?;
    if let Some(trace) = trace {
        write_trace(Path::new(&trace), &samples)?;
    }
    Ok(())
}
