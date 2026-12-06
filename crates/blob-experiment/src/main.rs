use blob_experiment::{
    CONFIGS, STEPS,
    measurement::{Report, TRIALS, Trial, behavior_score, best_candidate, run, run_observed},
    trace::Trace,
};
use std::{env, fmt::Write as _, fs::OpenOptions, io::Write as _, path::Path, process::ExitCode};

fn csv_text(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn optional(value: Option<impl std::fmt::Display>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

fn row(report: &Report) -> String {
    [
        report.config.rim_count.to_string(),
        report.config.stiffness.to_string(),
        report.trial.name().into(),
        if report.bounded() {
            "bounded"
        } else {
            "stretch-gate-failed"
        }
        .into(),
        report.samples.to_string(),
        "0".into(), // Completed runs check quarantine after every step.
        report.max_stretch_error.to_string(),
        report.mean_stretch_error.to_string(),
        report.max_abs_z_m.to_string(),
        report.speed_right_mps.to_string(),
        report.speed_left_mps.to_string(),
        optional(report.stopping_distance_m),
        optional(report.stopping_sample),
        report.jump_count.to_string(),
        optional(report.jump_apex_m),
        report.gap_crossed.to_string(),
        optional(report.gap_crossing_sample),
        optional(report.edge_drape_fraction),
        optional(report.edge_height_difference_m),
        optional(report.edge_final_speed_mps),
        report.physics_mean_us.to_string(),
        report.physics_p95_us.to_string(),
        report.controlled_mean_us.to_string(),
        report.controlled_p95_us.to_string(),
        String::new(),
    ]
    .join(",")
        + "\n"
}

fn write_new(path: &Path, data: &str) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            format!(
                "cannot create {} (never overwritten): {error}",
                path.display()
            )
        })?;
    file.write_all(data.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("cannot persist {}: {error}", path.display()))
}

fn execute() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("usage: blob-experiment NEW-REPORT.csv NEW-TRACE.json".into());
    }
    let report_path = Path::new(&args[0]);
    let trace_path = Path::new(&args[1]);
    if report_path == trace_path || report_path.exists() || trace_path.exists() {
        return Err("report and trace must be distinct, unused paths".into());
    }
    let mut csv = String::from(
        "rim_count,stiffness_n_per_m,trial,status,samples,quarantine_count,max_stretch_error,mean_stretch_error,max_abs_z_m,speed_right_mps,speed_left_mps,stopping_distance_m,stopping_sample,jump_count,jump_apex_m,gap_crossed,gap_crossing_sample,edge_drape_fraction,edge_height_difference_m,edge_final_speed_mps,physics_mean_us,physics_p95_us,controlled_mean_us,controlled_p95_us,error\n",
    );
    let mut candidates = Vec::new();
    let mut failures = 0;
    for config in CONFIGS {
        let mut reports = Vec::new();
        for trial in TRIALS {
            match run(config, trial) {
                Ok(report) => {
                    println!(
                        "rim={} stiffness={} trial={} samples={} stretch_max={} bounded={}",
                        config.rim_count,
                        config.stiffness,
                        trial.name(),
                        report.samples,
                        report.max_stretch_error,
                        report.bounded()
                    );
                    csv.push_str(&row(&report));
                    reports.push(report);
                }
                Err(error) => {
                    failures += 1;
                    eprintln!(
                        "rim={} stiffness={} trial={}: {error}",
                        config.rim_count,
                        config.stiffness,
                        trial.name()
                    );
                    let mut columns = vec![String::new(); 25];
                    columns[0] = config.rim_count.to_string();
                    columns[1] = config.stiffness.to_string();
                    columns[2] = trial.name().into();
                    columns[3] = "invalid-state".into();
                    columns[24] = csv_text(&error);
                    csv.push_str(&(columns.join(",") + "\n"));
                }
            }
        }
        candidates.push(reports);
    }
    let best = best_candidate(&candidates);
    write_new(report_path, &csv)?;
    let Some(index) = best else {
        return Err(format!(
            "no complete bounded candidate; report saved; invalid runs={failures}"
        ));
    };
    let config = candidates[index][0].config;
    let mut trace = Trace::new();
    let replay = run_observed(config, Trial::GapSqueeze, &mut |experiment| {
        trace.observe(experiment)
    })?;
    let measured_gap = candidates[index]
        .iter()
        .find(|r| r.trial == Trial::GapSqueeze)
        .expect("candidate has all four trials");
    if replay.max_stretch_error != measured_gap.max_stretch_error
        || replay.gap_crossing_sample != measured_gap.gap_crossing_sample
        || trace.frame_count() != STEPS + 1
    {
        return Err("selected trajectory did not repeat; report saved, trace not written".into());
    }
    write_new(trace_path, &trace.to_json()?)?;
    let mut summary = String::new();
    write!(
        summary,
        "Selected replay: rim={} stiffness={} behavior={}/6 frames={}. ",
        config.rim_count,
        config.stiffness,
        behavior_score(&candidates[index]),
        trace.frame_count()
    )
    .expect("String write");
    summary.push_str("Recommendation: needs more work; this sweep does not authorize replacing A.");
    println!("{summary}");
    if failures > 0 {
        return Err(format!(
            "{failures} invalid runs; report and eligible replay saved"
        ));
    }
    Ok(())
}

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_is_never_overwritten() {
        let path = env::temp_dir().join(format!("blob-evidence-{}.csv", std::process::id()));
        write_new(&path, "first").unwrap();
        assert!(write_new(&path, "second").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first");
        std::fs::remove_file(path).unwrap();
    }
}
