//! Paired, headless measurements of bounded shoulder motor gains.
use crate::SEED;
use crate::spatial::{Sample, ShoulderGains, SpatialExperiment, SpatialReport};

const STIFFNESSES: [f32; 3] = [10.0, 20.0, 40.0];
const DAMPINGS: [f32; 3] = [2.0, 4.0, 8.0];
const SEEDS: [u64; 3] = [SEED, SEED + 1, SEED + 2];
const SETTLE_ANGLE: f32 = 0.1;
const SETTLE_ANGULAR_SPEED: f32 = 0.1;
const SETTLE_WINDOW: usize = 30;

#[derive(Default)]
struct RecoveryMonitor {
    peak_angle: f32,
    consecutive: usize,
    first_window_end: Option<usize>,
}

impl RecoveryMonitor {
    fn observe(&mut self, elapsed: usize, motion: (f32, f32)) -> Result<(), &'static str> {
        let (angle, angular_speed) = motion;
        if !angle.is_finite() || !angular_speed.is_finite() {
            return Err("non-finite shoulder recovery measurement");
        }
        self.peak_angle = self.peak_angle.max(angle);
        if angle <= SETTLE_ANGLE && angular_speed <= SETTLE_ANGULAR_SPEED {
            self.consecutive += 1;
            if self.consecutive == SETTLE_WINDOW && self.first_window_end.is_none() {
                self.first_window_end = Some(elapsed);
            }
        } else {
            self.consecutive = 0;
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
struct Trial {
    seed: u64,
    gains: ShoulderGains,
    target_height: f32,
    start_error: f32,
    end_error: f32,
    neutral_end_error: f32,
    angle_360: f32,
    angle_420: f32,
    angle_600: f32,
    no_impulse_angle_600: f32,
    peak_recovery_angle: f32,
    no_impulse_peak_recovery_angle: f32,
    recovery_window_end: Option<usize>,
    no_impulse_recovery_window_end: Option<usize>,
    speed_361: f32,
    no_impulse_speed_361: f32,
    impulse_delta_velocity_361: f32,
    speed_600: f32,
    no_impulse_speed_600: f32,
    upright_600: f32,
    torso_height_600: f32,
    max_depth: f32,
    max_lateral_displacement: f32,
    max_penetration: f32,
    max_joint_gap: f32,
    max_speed: f32,
    max_angular_speed: f32,
    max_balance_torque: f32,
    max_target_angle: f32,
}

fn sample(report: &SpatialReport, step: usize) -> Result<&Sample, &'static str> {
    report
        .samples
        .iter()
        .find(|sample| sample.step == step)
        .ok_or("missing scheduled sample")
}

fn run_trial(seed: u64, gains: ShoulderGains) -> Result<Trial, &'static str> {
    let mut reach = SpatialExperiment::with_shoulder_gains(seed, gains, true, true);
    let mut neutral = SpatialExperiment::with_shoulder_gains(seed, gains, false, true);
    let mut no_impulse = SpatialExperiment::with_shoulder_gains(seed, gains, true, false);

    let start = reach.run(180)?;
    let neutral_start = neutral.run(180)?;
    let no_impulse_start = no_impulse.run(180)?;
    if start.final_state != neutral_start.final_state
        || start.final_state != no_impulse_start.final_state
    {
        return Err("paired runs diverged before the reach");
    }

    let end = reach.run(180)?;
    let neutral_end = neutral.run(180)?;
    let no_impulse_end = no_impulse.run(180)?;
    if end.final_state != no_impulse_end.final_state {
        return Err("paired recoil runs diverged before the impulse");
    }
    if end.reach_target.is_none()
        || end.reach_target != neutral_end.reach_target
        || end.reach_target != no_impulse_end.reach_target
        || end.reach_start_error != neutral_end.reach_start_error
        || end.reach_start_error != no_impulse_end.reach_start_error
    {
        return Err("paired runs do not share the same reach target and starting error");
    }
    let start_error = end
        .reach_start_error
        .ok_or("missing starting reach error")?;
    let end_error = end.reach_end_error.ok_or("missing final reach error")?;
    let neutral_end_error = neutral_end
        .reach_end_error
        .ok_or("missing neutral-control reach error")?;

    reach.step()?;
    neutral.step()?;
    no_impulse.step()?;
    let speed_361 = reach.arm_velocity().length();
    let no_impulse_speed_361 = no_impulse.arm_velocity().length();
    let impulse_delta_velocity_361 = (reach.arm_velocity() - no_impulse.arm_velocity()).length();

    let mut recovery = RecoveryMonitor::default();
    let mut no_impulse_recovery = RecoveryMonitor::default();
    for step in 362..=600 {
        reach.step()?;
        neutral.step()?;
        no_impulse.step()?;
        if step > 420 {
            recovery.observe(step - 420, reach.shoulder_motion())?;
            no_impulse_recovery.observe(step - 420, no_impulse.shoulder_motion())?;
        }
    }
    let active_final = reach.run(0)?;
    let neutral_final = neutral.run(0)?;
    let no_impulse_final = no_impulse.run(0)?;
    let final_sample = sample(&active_final, 600)?;
    let no_impulse_final_sample = sample(&no_impulse_final, 600)?;
    let all_reports = [&active_final, &neutral_final, &no_impulse_final];
    let maximum = |value: fn(&SpatialReport) -> f32| {
        all_reports
            .iter()
            .map(|report| value(report))
            .fold(0.0, f32::max)
    };

    let trial = Trial {
        seed,
        gains,
        target_height: end.reach_target.ok_or("missing reach target")?.y,
        start_error,
        end_error,
        neutral_end_error,
        angle_360: sample(&end, 360)?.shoulder_rotation.length(),
        angle_420: sample(&active_final, 420)?.shoulder_rotation.length(),
        angle_600: final_sample.shoulder_rotation.length(),
        no_impulse_angle_600: no_impulse_final_sample.shoulder_rotation.length(),
        peak_recovery_angle: recovery.peak_angle,
        no_impulse_peak_recovery_angle: no_impulse_recovery.peak_angle,
        recovery_window_end: recovery.first_window_end,
        no_impulse_recovery_window_end: no_impulse_recovery.first_window_end,
        speed_361,
        no_impulse_speed_361,
        impulse_delta_velocity_361,
        speed_600: final_sample.arm_speed,
        no_impulse_speed_600: no_impulse_final_sample.arm_speed,
        upright_600: final_sample.upright,
        torso_height_600: final_sample.torso_height,
        max_depth: maximum(|report| report.max_depth),
        max_lateral_displacement: maximum(|report| report.max_lateral_displacement),
        max_penetration: maximum(|report| report.max_penetration),
        max_joint_gap: maximum(|report| report.max_joint_gap),
        max_speed: maximum(|report| report.max_speed),
        max_angular_speed: maximum(|report| report.max_angular_speed),
        max_balance_torque: maximum(|report| report.max_balance_torque),
        max_target_angle: maximum(|report| report.max_target_angle),
    };
    if ![
        trial.target_height,
        trial.start_error,
        trial.end_error,
        trial.neutral_end_error,
        trial.angle_360,
        trial.angle_420,
        trial.angle_600,
        trial.no_impulse_angle_600,
        trial.peak_recovery_angle,
        trial.no_impulse_peak_recovery_angle,
        trial.speed_361,
        trial.no_impulse_speed_361,
        trial.impulse_delta_velocity_361,
        trial.speed_600,
        trial.no_impulse_speed_600,
        trial.upright_600,
        trial.torso_height_600,
        trial.max_depth,
        trial.max_lateral_displacement,
        trial.max_penetration,
        trial.max_joint_gap,
        trial.max_speed,
        trial.max_angular_speed,
        trial.max_balance_torque,
        trial.max_target_angle,
    ]
    .iter()
    .all(|value| value.is_finite())
    {
        return Err("non-finite trial measurement");
    }
    Ok(trial)
}

/// Run all paired trials, then print one CSV row per gain pair and seed.
pub fn run_shoulder_sweep() -> Result<(), String> {
    let mut trials = Vec::new();
    for stiffness in STIFFNESSES {
        for damping in DAMPINGS {
            let gains = ShoulderGains { stiffness, damping };
            for seed in SEEDS {
                let trial = run_trial(seed, gains).map_err(|error| {
                    format!("seed={seed} stiffness={stiffness} damping={damping}: {error}")
                })?;
                trials.push(trial);
            }
        }
    }

    println!(
        "seed,stiffness,damping,target_height_m,start_m,end_m,neutral_end_m,angle_360_rad,angle_420_rad,angle_600_rad,no_impulse_angle_600_rad,peak_recovery_angle_rad,no_impulse_peak_recovery_angle_rad,recovery_window_end_steps,no_impulse_recovery_window_end_steps,speed_361_mps,no_impulse_speed_361_mps,impulse_delta_velocity_361_mps,speed_600_mps,no_impulse_speed_600_mps,upright_600,torso_height_600_m,max_depth_m,max_lateral_m,max_penetration_m,max_joint_gap_m,max_speed_mps,max_angular_speed_rps,max_balance_torque_nm,max_target_rad"
    );
    for trial in trials {
        let recovery_window = trial
            .recovery_window_end
            .map_or_else(|| "none".to_owned(), |step| step.to_string());
        let no_impulse_recovery_window = trial
            .no_impulse_recovery_window_end
            .map_or_else(|| "none".to_owned(), |step| step.to_string());
        println!(
            "{seed},{stiffness:.1},{damping:.1},{target_height:.9},{start:.9},{end:.9},{neutral:.9},{angle_360:.9},{angle_420:.9},{angle_600:.9},{no_impulse_angle_600:.9},{peak_recovery_angle:.9},{no_impulse_peak_recovery_angle:.9},{recovery_window},{no_impulse_recovery_window},{speed_361:.9},{no_impulse_speed_361:.9},{delta_velocity:.9},{speed_600:.9},{no_impulse_speed_600:.9},{upright:.9},{height:.9},{depth:.9},{lateral:.9},{penetration:.9},{gap:.9},{max_speed:.9},{max_angular_speed:.9},{balance_torque:.9},{max_target:.9}",
            seed = trial.seed,
            stiffness = trial.gains.stiffness,
            damping = trial.gains.damping,
            target_height = trial.target_height,
            start = trial.start_error,
            end = trial.end_error,
            neutral = trial.neutral_end_error,
            angle_360 = trial.angle_360,
            angle_420 = trial.angle_420,
            angle_600 = trial.angle_600,
            no_impulse_angle_600 = trial.no_impulse_angle_600,
            peak_recovery_angle = trial.peak_recovery_angle,
            no_impulse_peak_recovery_angle = trial.no_impulse_peak_recovery_angle,
            speed_361 = trial.speed_361,
            no_impulse_speed_361 = trial.no_impulse_speed_361,
            delta_velocity = trial.impulse_delta_velocity_361,
            speed_600 = trial.speed_600,
            no_impulse_speed_600 = trial.no_impulse_speed_600,
            upright = trial.upright_600,
            height = trial.torso_height_600,
            depth = trial.max_depth,
            lateral = trial.max_lateral_displacement,
            penetration = trial.max_penetration,
            gap = trial.max_joint_gap,
            max_speed = trial.max_speed,
            max_angular_speed = trial.max_angular_speed,
            balance_torque = trial.max_balance_torque,
            max_target = trial.max_target_angle,
        );
    }
    Ok(())
}

/// Grid of the trace: one column per stiffness, one row per damping.
const TRACE_COLUMNS: [f32; 3] = [-4.5, 0.0, 4.5];
const TRACE_ROWS: [f32; 3] = [3.6, 0.9, -1.8];
const TRACE_COLORS: [[f32; 4]; 3] = [
    [1.0, 0.5, 0.1, 1.0],
    [0.25, 0.9, 0.45, 1.0],
    [0.3, 0.55, 1.0, 1.0],
];
pub const TRACE_STEPS: usize = 600;

fn json_number(out: &mut String, value: f32) {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    out.push_str(&format!("{}", if rounded == 0.0 { 0.0 } else { rounded }));
}

pub(crate) fn json_array(out: &mut String, values: &[f32]) {
    out.push('[');
    for (i, &value) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        json_number(out, value);
    }
    out.push(']');
}

/// `flex-trace` v1 of the reach-and-recoil schedule of `run_trial` (seed
/// `SEED`, reach and recoil enabled) for the nine gain pairs: frame `n` is the
/// state after `n` steps. Only observes the runs; for the opt-in `--trace`
/// replay of the live application.
pub fn shoulder_sweep_trace() -> Result<String, String> {
    let mut runs = Vec::new();
    for (row, damping) in DAMPINGS.into_iter().enumerate() {
        for (column, stiffness) in STIFFNESSES.into_iter().enumerate() {
            let gains = ShoulderGains { stiffness, damping };
            runs.push((
                row,
                column,
                SpatialExperiment::with_shoulder_gains(SEED, gains, true, true),
            ));
        }
    }
    let halves: Vec<_> = crate::spatial::part_half_extents().collect();
    let mut out = String::from(
        "{\"format\":\"flex-trace\",\"version\":1,\"name\":\"task-018-shoulder-sweep\",\"frames\":[",
    );
    for frame in 0..=TRACE_STEPS {
        if frame > 0 {
            for (_, _, run) in &mut runs {
                run.step().map_err(str::to_owned)?;
            }
            out.push(',');
        }
        out.push_str("\n{\"boxes\":[");
        let mut first = true;
        let mut ground = Vec::new();
        for (row, column, run) in &runs {
            let (dx, dy) = (TRACE_COLUMNS[*column], TRACE_ROWS[*row]);
            for (state, half) in run.state().iter().zip(&halves) {
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str("{\"center\":");
                json_array(
                    &mut out,
                    &[
                        state.position.x + dx,
                        state.position.y + dy,
                        state.position.z,
                    ],
                );
                out.push_str(",\"rotation\":");
                json_array(&mut out, &state.rotation);
                out.push_str(",\"half_extents\":");
                json_array(&mut out, &[half.x, half.y, half.z]);
                out.push_str(",\"color\":");
                json_array(&mut out, &TRACE_COLORS[*row]);
                out.push('}');
            }
            ground.push([dx - 1.5, dy, -0.3, dx + 1.5, dy, -0.3]);
        }
        out.push_str("],\"lines\":[{\"color\":[0.6,0.6,0.65,1],\"segments\":[");
        for (i, segment) in ground.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            json_array(&mut out, segment);
        }
        out.push_str("]}]}");
    }
    out.push_str("\n]}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_trace_matches_the_trial_schedule() {
        let trace = shoulder_sweep_trace().unwrap();
        assert!(trace.starts_with("{\"format\":\"flex-trace\",\"version\":1,"));
        assert_eq!(trace.matches("\n{\"boxes\":").count(), TRACE_STEPS + 1);
        assert!(!trace.contains("NaN") && !trace.contains("inf"));
        // The traced run is the trial's reach run: same state after 600 steps.
        let gains = ShoulderGains {
            stiffness: 40.0,
            damping: 8.0,
        };
        let mut traced = SpatialExperiment::with_shoulder_gains(SEED, gains, true, true);
        let mut scheduled = SpatialExperiment::with_shoulder_gains(SEED, gains, true, true);
        for _ in 0..TRACE_STEPS {
            traced.step().unwrap();
        }
        scheduled.run(180).unwrap();
        scheduled.run(180).unwrap();
        for _ in 361..=600 {
            scheduled.step().unwrap();
        }
        assert_eq!(traced.state(), scheduled.state());
    }

    #[test]
    fn gain_sweep_preserves_warmup_and_reset() {
        let mut baseline = SpatialExperiment::new(SEED, true);
        let mut configured =
            SpatialExperiment::with_shoulder_gains(SEED, ShoulderGains::BASELINE, true, true);
        assert_eq!(baseline.run(600).unwrap(), configured.run(600).unwrap());

        let gains = ShoulderGains {
            stiffness: 40.0,
            damping: 8.0,
        };
        let mut tuned = SpatialExperiment::with_shoulder_gains(SEED, gains, true, true);
        let mut original = SpatialExperiment::new(SEED, true);
        assert_eq!(tuned.run(180).unwrap(), original.run(180).unwrap());
        let tuned_report = tuned.run(420).unwrap();
        let original_report = original.run(420).unwrap();
        assert_ne!(tuned_report.final_state[5], original_report.final_state[5]);
        tuned.reset();
        assert_eq!(tuned.run(600).unwrap(), tuned_report);
    }

    #[test]
    fn paired_trial_repeats_and_recoil_changes_velocity() {
        let gains = ShoulderGains {
            stiffness: 20.0,
            damping: 4.0,
        };
        let first = run_trial(SEED, gains).unwrap();
        assert!(first.impulse_delta_velocity_361 > 0.01);
        assert!(first.peak_recovery_angle >= first.angle_600);
        assert_eq!(run_trial(SEED, gains).unwrap(), first);
    }

    #[test]
    fn recovery_requires_a_complete_consecutive_window() {
        let mut recovery = RecoveryMonitor::default();
        for elapsed in 1..30 {
            recovery.observe(elapsed, (0.05, 0.05)).unwrap();
        }
        assert_eq!(recovery.first_window_end, None);
        recovery.observe(30, (0.05, 0.2)).unwrap();
        for elapsed in 31..=60 {
            recovery.observe(elapsed, (0.05, 0.05)).unwrap();
        }
        assert_eq!(recovery.first_window_end, Some(60));
        recovery.observe(61, (0.4, 0.0)).unwrap();
        assert_eq!(recovery.first_window_end, Some(60));
        assert_eq!(recovery.peak_angle, 0.4);
        assert_eq!(
            recovery.observe(62, (f32::NAN, 0.0)),
            Err("non-finite shoulder recovery measurement")
        );
    }
}
