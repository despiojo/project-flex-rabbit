use crate::*;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trial {
    Locomotion,
    GapRest,
    GapSqueeze,
    Edge,
}

pub const TRIALS: [Trial; 4] = [
    Trial::Locomotion,
    Trial::GapRest,
    Trial::GapSqueeze,
    Trial::Edge,
];

impl Trial {
    pub fn name(self) -> &'static str {
        match self {
            Self::Locomotion => "locomotion",
            Self::GapRest => "gap-rest",
            Self::GapSqueeze => "gap-squeeze",
            Self::Edge => "edge",
        }
    }

    pub fn scenario(self) -> Scenario {
        match self {
            Self::Locomotion => Scenario::Locomotion,
            Self::GapRest | Self::GapSqueeze => Scenario::Gap,
            Self::Edge => Scenario::Edge,
        }
    }

    pub fn input(self, tick: usize) -> Input {
        match self {
            Self::Locomotion => Input {
                move_x: match tick {
                    180..360 | 1_800..1_980 => 1.0,
                    480..660 | 2_100..2_280 => -1.0,
                    _ => 0.0,
                },
                jump: tick == 720 || tick == 2_400,
                squeeze: (1_800..2_400).contains(&tick),
            },
            Self::GapRest | Self::GapSqueeze => Input {
                move_x: if (180..1_200).contains(&tick) {
                    1.0
                } else {
                    0.0
                },
                squeeze: self == Self::GapSqueeze,
                jump: false,
            },
            Self::Edge => Input::default(),
        }
    }
}

#[derive(Debug)]
pub struct Report {
    pub config: Config,
    pub trial: Trial,
    pub samples: usize,
    pub max_stretch_error: f32,
    pub mean_stretch_error: f32,
    pub max_abs_z_m: f32,
    pub speed_right_mps: f32,
    pub speed_left_mps: f32,
    pub stopping_distance_m: Option<f32>,
    pub stopping_sample: Option<usize>,
    pub jump_count: usize,
    pub jump_apex_m: Option<f32>,
    pub gap_crossed: bool,
    pub gap_crossing_sample: Option<usize>,
    pub edge_drape_fraction: Option<f32>,
    pub edge_height_difference_m: Option<f32>,
    pub edge_final_speed_mps: Option<f32>,
    pub physics_mean_us: f64,
    pub physics_p95_us: f64,
    pub controlled_mean_us: f64,
    pub controlled_p95_us: f64,
}

impl Report {
    pub fn bounded(&self) -> bool {
        self.max_stretch_error <= MAX_STRETCH_ERROR
    }
}

fn mean_speed(states: &[BallState]) -> f32 {
    states.iter().map(|ball| ball.velocity[0]).sum::<f32>() / states.len() as f32
}

pub fn whole_blob_past_gap(states: &[BallState]) -> bool {
    states
        .iter()
        .enumerate()
        .all(|(i, ball)| ball.position[0] - if i == 0 { CORE_RADIUS } else { RIM_RADIUS } > 4.0)
}

pub fn run(config: Config, trial: Trial) -> Result<Report, String> {
    run_observed(config, trial, &mut |_| Ok(()))
}

pub fn run_observed(
    config: Config,
    trial: Trial,
    observe: &mut impl FnMut(&Experiment) -> Result<(), String>,
) -> Result<Report, String> {
    let mut experiment = Experiment::new(config, trial.scenario())?;
    observe(&experiment)?;
    let mut report = Report {
        config,
        trial,
        samples: 0,
        max_stretch_error: 0.0,
        mean_stretch_error: 0.0,
        max_abs_z_m: 0.0,
        speed_right_mps: 0.0,
        speed_left_mps: 0.0,
        stopping_distance_m: None,
        stopping_sample: None,
        jump_count: 0,
        jump_apex_m: None,
        gap_crossed: false,
        gap_crossing_sample: None,
        edge_drape_fraction: None,
        edge_height_difference_m: None,
        edge_final_speed_mps: None,
        physics_mean_us: 0.0,
        physics_p95_us: 0.0,
        controlled_mean_us: 0.0,
        controlled_p95_us: 0.0,
    };
    let mut times = Vec::with_capacity(STEPS);
    let mut controlled_times = Vec::with_capacity(STEPS);
    let mut stop_start = None;
    let mut launch_y = None;
    let mut drape_samples = 0;
    let mut edge_height_sum = 0.0;
    let mut edge_height_samples = 0;
    for tick in 0..STEPS {
        let before = experiment.states();
        if trial == Trial::Locomotion && tick == 360 {
            stop_start = Some(before[0].position[0]);
        }
        let mut input = trial.input(tick);
        if matches!(trial, Trial::GapRest | Trial::GapSqueeze) && report.gap_crossed {
            input.move_x = 0.0;
        }
        let step = experiment
            .step(input)
            .map_err(|error| format!("{} sample {}: {error}", trial.name(), tick + 1))?;
        times.push(step.physics_time);
        controlled_times.push(step.controlled_time);
        let states = experiment.states();
        let (max, mean) = experiment.rim_stretch();
        if !max.is_finite() || !mean.is_finite() {
            return Err(format!(
                "{} sample {}: non-finite stretch",
                trial.name(),
                tick + 1
            ));
        }
        report.samples += 1;
        report.max_stretch_error = report.max_stretch_error.max(max);
        report.mean_stretch_error += mean;
        for state in &states {
            report.max_abs_z_m = report.max_abs_z_m.max(state.position[2].abs());
        }
        if trial == Trial::Locomotion {
            let speed = mean_speed(&states);
            if (180..360).contains(&tick) {
                report.speed_right_mps = report.speed_right_mps.max(speed);
            }
            if (480..660).contains(&tick) {
                report.speed_left_mps = report.speed_left_mps.max(-speed);
            }
            if (360..480).contains(&tick)
                && report.stopping_sample.is_none()
                && states.iter().all(|ball| ball.velocity[0].abs() <= 0.05)
            {
                report.stopping_distance_m = stop_start.map(|x| (states[0].position[0] - x).abs());
                report.stopping_sample = Some(tick + 1);
            }
            if step.jumped {
                report.jump_count += 1;
                launch_y = Some(before[0].position[1]);
            }
            if let Some(y) = launch_y {
                let height = (states[0].position[1] - y).max(0.0);
                report.jump_apex_m = Some(report.jump_apex_m.unwrap_or(0.0).max(height));
                if !step.jumped && experiment.supported() && states[0].velocity[1] <= 0.0 {
                    launch_y = None;
                }
            }
        }
        if matches!(trial, Trial::GapRest | Trial::GapSqueeze)
            && !report.gap_crossed
            && whole_blob_past_gap(&states)
        {
            report.gap_crossed = true;
            report.gap_crossing_sample = Some(tick + 1);
        }
        if trial == Trial::Edge && tick >= 3_000 {
            let mut low = Vec::new();
            let mut high = Vec::new();
            let mut low_supported = false;
            let mut high_supported = false;
            for (i, ball) in states[1..].iter().enumerate() {
                let [x, y, _] = ball.position;
                if x < 0.0 {
                    low.push(y);
                    low_supported |= experiment.rim_supported(experiment.rims[i]);
                } else if x <= 2.0 {
                    high.push(y);
                    high_supported |= experiment.rim_supported(experiment.rims[i]);
                }
            }
            if !low.is_empty() && !high.is_empty() {
                let height = high.iter().sum::<f32>() / high.len() as f32
                    - low.iter().sum::<f32>() / low.len() as f32;
                edge_height_sum += height;
                edge_height_samples += 1;
                if low_supported && high_supported && height > 0.1 {
                    drape_samples += 1;
                }
            }
            if tick + 1 == STEPS {
                report.edge_final_speed_mps = Some(
                    states
                        .iter()
                        .map(|ball| Vector::from_array(ball.velocity).length())
                        .fold(0.0, f32::max),
                );
            }
        }
        observe(&experiment)?;
    }
    report.mean_stretch_error /= STEPS as f32;
    if trial == Trial::Edge {
        report.edge_drape_fraction = Some(drape_samples as f32 / 600.0);
        if edge_height_samples > 0 {
            report.edge_height_difference_m = Some(edge_height_sum / edge_height_samples as f32);
        }
    }
    times.sort_unstable();
    let total: Duration = times.iter().copied().sum();
    report.physics_mean_us = total.as_secs_f64() * 1e6 / STEPS as f64;
    report.physics_p95_us = times[(STEPS * 95).div_ceil(100) - 1].as_secs_f64() * 1e6;
    controlled_times.sort_unstable();
    let controlled_total: Duration = controlled_times.iter().copied().sum();
    report.controlled_mean_us = controlled_total.as_secs_f64() * 1e6 / STEPS as f64;
    report.controlled_p95_us = controlled_times[(STEPS * 95).div_ceil(100) - 1].as_secs_f64() * 1e6;
    Ok(report)
}

pub fn behavior_score(reports: &[Report]) -> usize {
    reports
        .iter()
        .map(|report| match report.trial {
            Trial::Locomotion => {
                usize::from(report.speed_right_mps >= 1.0)
                    + usize::from(report.speed_left_mps >= 1.0)
                    + usize::from(report.stopping_distance_m.is_some())
                    + usize::from(report.jump_apex_m.is_some_and(|height| height >= 0.2))
            }
            Trial::GapSqueeze => usize::from(report.gap_crossed),
            Trial::Edge => usize::from(
                report
                    .edge_drape_fraction
                    .is_some_and(|fraction| fraction >= 0.5)
                    && report
                        .edge_final_speed_mps
                        .is_some_and(|speed| speed <= 0.1),
            ),
            Trial::GapRest => 0,
        })
        .sum()
}

// Timing is intentionally excluded: identical trajectories choose the same candidate.
pub fn best_candidate(candidates: &[Vec<Report>]) -> Option<usize> {
    candidates
        .iter()
        .enumerate()
        .filter(|(_, reports)| {
            reports.len() == TRIALS.len()
                && TRIALS
                    .iter()
                    .all(|trial| reports.iter().filter(|r| r.trial == *trial).count() == 1)
                && reports.iter().all(|report| {
                    report.samples == STEPS
                        && report.bounded()
                        && report.config == reports[0].config
                })
        })
        .min_by(|(_, a), (_, b)| {
            behavior_score(b)
                .cmp(&behavior_score(a))
                .then_with(|| {
                    let stretch = |reports: &[Report]| {
                        reports
                            .iter()
                            .map(|r| r.max_stretch_error)
                            .fold(0.0, f32::max)
                    };
                    stretch(a).total_cmp(&stretch(b))
                })
                .then_with(|| a[0].config.rim_count.cmp(&b[0].config.rim_count))
                .then_with(|| a[0].config.stiffness.total_cmp(&b[0].config.stiffness))
        })
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(config: Config, stretch: f32, crosses: bool) -> Vec<Report> {
        TRIALS
            .iter()
            .map(|&trial| Report {
                config,
                trial,
                samples: STEPS,
                max_stretch_error: stretch,
                mean_stretch_error: stretch,
                max_abs_z_m: 0.0,
                speed_right_mps: 2.0,
                speed_left_mps: 2.0,
                stopping_distance_m: Some(0.2),
                stopping_sample: Some(400),
                jump_count: 1,
                jump_apex_m: Some(0.8),
                gap_crossed: crosses,
                gap_crossing_sample: crosses.then_some(500),
                edge_drape_fraction: Some(0.8),
                edge_height_difference_m: Some(0.3),
                edge_final_speed_mps: Some(0.01),
                physics_mean_us: 10.0,
                physics_p95_us: 20.0,
                controlled_mean_us: 15.0,
                controlled_p95_us: 25.0,
            })
            .collect()
    }

    #[test]
    fn ranking_requires_complete_bounded_trials_and_prefers_behavior() {
        let passive = candidate(CONFIGS[0], 0.01, false);
        let crossing = candidate(CONFIGS[1], 0.5, true);
        let unbounded = candidate(CONFIGS[2], MAX_STRETCH_ERROR + 0.1, true);
        let mut partial = candidate(CONFIGS[3], 0.0, true);
        partial.pop();
        assert_eq!(
            best_candidate(&[passive, crossing, unbounded, partial]),
            Some(1)
        );
        assert_eq!(best_candidate(&[Vec::new()]), None);
    }

    #[test]
    fn timing_never_changes_candidate_selection() {
        let mut small = candidate(CONFIGS[0], 0.1, true);
        let large = candidate(CONFIGS[2], 0.1, true);
        for report in &mut small {
            report.physics_mean_us = 1_000_000.0;
            report.physics_p95_us = 2_000_000.0;
        }
        assert_eq!(best_candidate(&[large, small]), Some(1));
    }

    #[test]
    fn crossing_requires_trailing_rim_not_just_core() {
        let mut states = vec![
            BallState {
                position: [5.0, 1.0, 0.0],
                velocity: [0.0; 3]
            };
            9
        ];
        states[8].position[0] = 4.1;
        assert!(!whole_blob_past_gap(&states));
        states[8].position[0] = 4.2;
        assert!(whole_blob_past_gap(&states));
    }

    #[test]
    fn complete_locomotion_trial_observes_initial_and_every_step() {
        let mut count = 0;
        let report = run_observed(CONFIGS[0], Trial::Locomotion, &mut |experiment| {
            assert!(experiment.fault().is_none());
            count += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(count, STEPS + 1);
        assert_eq!(report.samples, STEPS);
        assert!(report.speed_right_mps > 0.0);
        assert!(report.speed_left_mps > 0.0);
        assert!(report.jump_count > 0);
        assert!(report.jump_apex_m.is_some_and(|height| height > 0.0));
    }
}
