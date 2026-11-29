use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

pub const MEASUREMENT_DURATION: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub visible: bool,
    pub occluded: bool,
    pub paused: bool,
    pub tools_enabled: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PhysicsSample {
    pub completed_at: Instant,
    pub steps: u32,
    pub cpu_seconds: f64,
    pub discarded_seconds: f64,
    pub manual: bool,
}

pub struct PacingProbe {
    start: Instant,
    deadline: Instant,
    started_unix_ms: Option<u64>,
    state: State,
    state_since: Instant,
    visible_seconds: f64,
    hidden_seconds: f64,
    occluded_seconds: f64,
    paused_seconds: f64,
    tools_seconds: f64,
    visibility_changes: u64,
    occlusion_events: u64,
    pause_changes: u64,
    tools_changes: u64,
    ever_hidden: bool,
    ever_occluded: bool,
    ever_paused: bool,
    last_present: Option<Instant>,
    presented: u64,
    presented_running: u64,
    presented_paused: u64,
    frame_intervals: Vec<f64>,
    physics_steps: u64,
    manual_steps: u64,
    physics_cpu_seconds: f64,
    physics_means: Vec<f64>,
    discarded_seconds: f64,
    retries: u64,
    scenario_changes: u64,
    initial_size: [u32; 2],
    current_size: [u32; 2],
    resize_events: u64,
    adapter: String,
}

impl PacingProbe {
    pub fn new(now: Instant, state: State, adapter: String, size: [u32; 2]) -> Self {
        Self {
            start: now,
            deadline: now + MEASUREMENT_DURATION,
            started_unix_ms: unix_millis(),
            state,
            state_since: now,
            visible_seconds: 0.0,
            hidden_seconds: 0.0,
            occluded_seconds: 0.0,
            paused_seconds: 0.0,
            tools_seconds: 0.0,
            visibility_changes: 0,
            occlusion_events: u64::from(state.occluded),
            pause_changes: 0,
            tools_changes: 0,
            ever_hidden: !state.visible,
            ever_occluded: state.occluded,
            ever_paused: state.paused,
            last_present: None,
            presented: 0,
            presented_running: 0,
            presented_paused: 0,
            frame_intervals: Vec::new(),
            physics_steps: 0,
            manual_steps: 0,
            physics_cpu_seconds: 0.0,
            physics_means: Vec::new(),
            discarded_seconds: 0.0,
            retries: 0,
            scenario_changes: 0,
            initial_size: size,
            current_size: size,
            resize_events: 0,
            adapter,
        }
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    /// Project elapsed durations without consuming samples or moving any clock.
    pub fn snapshot(&self, now: Instant) -> Value {
        let end = now.min(self.deadline).max(self.state_since);
        let pending = end.duration_since(self.state_since).as_secs_f64();
        json!({
            "status": "measuring",
            "requested_seconds": MEASUREMENT_DURATION.as_secs_f64(),
            "measured_wall_seconds": end.duration_since(self.start).as_secs_f64(),
            "started_unix_ms": self.started_unix_ms,
            "visibility": {
                "visible_seconds": self.visible_seconds + if self.state.visible { pending } else { 0.0 },
                "hidden_seconds": self.hidden_seconds + if self.state.visible { 0.0 } else { pending },
                "occluded_seconds": self.occluded_seconds + if self.state.occluded { pending } else { 0.0 },
                "paused_seconds": self.paused_seconds + if self.state.paused { pending } else { 0.0 },
                "tools_enabled_seconds": self.tools_seconds + if self.state.tools_enabled { pending } else { 0.0 },
                "durations_may_overlap": true,
            },
            "frames": {
                "present_calls": self.presented,
                "running_visible_unoccluded": self.presented_running,
                "paused": self.presented_paused,
                "retry_events": self.retries,
                "interval_samples": self.frame_intervals.len(),
                "mean_interval_seconds": mean(&self.frame_intervals),
            },
            "physics": {
                "steps": self.physics_steps,
                "manual_steps": self.manual_steps,
                "timed_invocations": self.physics_means.len(),
                "mean_cpu_seconds_per_step": (self.physics_steps > 0).then(|| self.physics_cpu_seconds / self.physics_steps as f64),
                "discarded_seconds": self.discarded_seconds,
            },
            "scenario_change_commands": self.scenario_changes,
            "sampling": "Only already collected F2 samples; durations projected to the read time, capped at the deadline. Percentiles are available only in the finished report. CPU timing, not GPU/display timing.",
        })
    }

    fn account_until(&mut self, now: Instant) {
        let now = now.min(self.deadline).max(self.state_since);
        let seconds = now.duration_since(self.state_since).as_secs_f64();
        if self.state.visible {
            self.visible_seconds += seconds;
        } else {
            self.hidden_seconds += seconds;
        }
        if self.state.occluded {
            self.occluded_seconds += seconds;
        }
        if self.state.paused {
            self.paused_seconds += seconds;
        }
        if self.state.tools_enabled {
            self.tools_seconds += seconds;
        }
        self.state_since = now;
    }

    pub fn set_state(&mut self, now: Instant, state: State) {
        if now >= self.deadline {
            return;
        }
        self.account_until(now);
        if self.state.visible != state.visible {
            self.visibility_changes += 1;
        }
        if !self.state.occluded && state.occluded {
            self.occlusion_events += 1;
        }
        if self.state.paused != state.paused {
            self.pause_changes += 1;
        }
        if self.state.tools_enabled != state.tools_enabled {
            self.tools_changes += 1;
        }
        if self.state.visible != state.visible
            || self.state.occluded != state.occluded
            || self.state.paused != state.paused
            || self.state.tools_enabled != state.tools_enabled
        {
            self.last_present = None;
        }
        self.ever_hidden |= !state.visible;
        self.ever_occluded |= state.occluded;
        self.ever_paused |= state.paused;
        self.state = state;
    }

    pub fn presented(&mut self, now: Instant) {
        if now >= self.deadline {
            return;
        }
        self.presented += 1;
        if self.state.paused {
            self.presented_paused += 1;
            self.last_present = None;
        } else if self.state.visible && !self.state.occluded {
            self.presented_running += 1;
            if let Some(last) = self.last_present {
                self.frame_intervals
                    .push(now.saturating_duration_since(last).as_secs_f64());
            }
            self.last_present = Some(now);
        } else {
            self.last_present = None;
        }
    }

    pub fn physics(&mut self, sample: PhysicsSample) {
        if sample.completed_at >= self.deadline {
            return;
        }
        self.discarded_seconds += sample.discarded_seconds;
        if sample.steps > 0 {
            self.physics_steps += u64::from(sample.steps);
            self.manual_steps += if sample.manual {
                u64::from(sample.steps)
            } else {
                0
            };
            self.physics_cpu_seconds += sample.cpu_seconds;
            self.physics_means
                .push(sample.cpu_seconds / f64::from(sample.steps));
        }
    }

    pub fn retry(&mut self, now: Instant) {
        if now >= self.deadline {
            return;
        }
        self.retries += 1;
        self.last_present = None;
    }

    pub fn scenario_changed(&mut self, now: Instant) {
        if now < self.deadline {
            self.scenario_changes += 1;
        }
    }

    pub fn resized(&mut self, now: Instant, size: [u32; 2]) {
        if now < self.deadline && size != self.current_size {
            self.current_size = size;
            self.resize_events += 1;
            self.last_present = None;
        }
    }

    pub fn finish(mut self, now: Instant, reason: &str) -> Value {
        self.account_until(now);
        let completed = now >= self.deadline && reason == "deadline";
        json!({
            "schema_version": 1,
            "status": if completed { "completed" } else { "interrupted" },
            "reason": reason,
            "requested_seconds": MEASUREMENT_DURATION.as_secs_f64(),
            "measured_wall_seconds": self.state_since.duration_since(self.start).as_secs_f64(),
            "started_unix_ms": self.started_unix_ms,
            "finished_unix_ms": unix_millis(),
            "adapter": self.adapter,
            "window": {
                "initial_physical_pixels": self.initial_size,
                "final_physical_pixels": self.current_size,
                "resize_events": self.resize_events,
            },
            "visibility": {
                "visible_seconds": self.visible_seconds,
                "hidden_seconds": self.hidden_seconds,
                "occluded_seconds": self.occluded_seconds,
                "paused_seconds": self.paused_seconds,
                "tools_enabled_seconds": self.tools_seconds,
                "ever_hidden": self.ever_hidden,
                "ever_occluded": self.ever_occluded,
                "ever_paused": self.ever_paused,
                "visibility_changes": self.visibility_changes,
                "occlusion_events": self.occlusion_events,
                "pause_changes": self.pause_changes,
                "tools_changes": self.tools_changes,
                "durations_may_overlap": true,
                "occlusion_detection": "winit events or wgpu acquisition; Windows does not report every covered window",
            },
            "frames": {
                "present_calls": self.presented,
                "running_visible_unoccluded": self.presented_running,
                "paused": self.presented_paused,
                "retry_events": self.retries,
                "interval_samples": self.frame_intervals.len(),
                "mean_interval_seconds": mean(&self.frame_intervals),
                "p95_interval_seconds": percentile_95(&mut self.frame_intervals),
                "definition": "CPU intervals between successful queue.present returns while visible, unoccluded and running; not display timestamps",
            },
            "physics": {
                "steps": self.physics_steps,
                "manual_steps": self.manual_steps,
                "timed_invocations": self.physics_means.len(),
                "mean_cpu_seconds_per_step": (self.physics_steps > 0).then(|| self.physics_cpu_seconds / self.physics_steps as f64),
                "p95_cpu_seconds_per_step_invocation_average": percentile_95(&mut self.physics_means),
                "discarded_seconds": self.discarded_seconds,
                "definition": "CPU time around advance_frame or single_step divided by steps; p95 is over invocation averages, not individual step timings",
            },
            "scenario_change_commands": self.scenario_changes,
            "sampling": "Only operations completed within the monotonic measurement window are counted; nearest-rank p95.",
        })
    }
}

fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

fn percentile_95(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable_by(f64::total_cmp);
    Some(values[(values.len() * 95).div_ceil(100) - 1])
}

fn unix_millis() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
}

pub fn output_directory() -> io::Result<PathBuf> {
    if let Some(directory) = std::env::var_os("FLEX_MEASUREMENTS_DIR") {
        return Ok(PathBuf::from(directory));
    }
    let executable = std::env::current_exe()?;
    let directory = executable
        .parent()
        .ok_or_else(|| io::Error::other("El ejecutable no tiene directorio padre"))?;
    Ok(directory.join("measurements"))
}

/// Each attempt creates a new file exclusively; existing reports are never replaced.
pub fn save(report: &Value, dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let data = serde_json::to_vec_pretty(report).map_err(io::Error::other)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    for suffix in 0..10_000 {
        let path = dir.join(format!(
            "frame-pacing-{}-{:09}-{suffix}.json",
            stamp.as_secs(),
            stamp.subsec_nanos()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(&data).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "No hay nombre libre para la medición",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State {
            visible: true,
            occluded: false,
            paused: false,
            tools_enabled: false,
        }
    }

    #[test]
    fn snapshots_preserve_clocks_samples_and_the_finished_report() {
        let t = Instant::now();
        let mut probe = PacingProbe::new(t, state(), "Vulkan".into(), [1280, 720]);
        probe.presented(t + Duration::from_secs(1));
        probe.presented(t + Duration::from_secs(2));
        probe.physics(PhysicsSample {
            completed_at: t + Duration::from_secs(2),
            steps: 2,
            cpu_seconds: 0.004,
            discarded_seconds: 0.01,
            manual: false,
        });
        let snapshot = probe.snapshot(t + Duration::from_secs(3));
        assert_eq!(snapshot["frames"]["interval_samples"], 1);
        assert_eq!(snapshot["physics"]["steps"], 2);
        assert_eq!(snapshot["visibility"]["visible_seconds"], 3.0);
        assert_eq!(probe.state_since, t);
        assert_eq!(probe.last_present, Some(t + Duration::from_secs(2)));
        assert_eq!(probe.frame_intervals, vec![1.0]);
        assert_eq!(snapshot, probe.snapshot(t + Duration::from_secs(3)));
        assert_eq!(
            probe.snapshot(t + Duration::from_secs(400))["measured_wall_seconds"],
            300.0
        );
        probe.presented(t + Duration::from_secs(4));
        let report = probe.finish(t + Duration::from_secs(5), "cancelled");
        assert_eq!(report["frames"]["interval_samples"], 2);
        assert_eq!(report["frames"]["mean_interval_seconds"], 1.5);
        assert_eq!(report["visibility"]["visible_seconds"], 5.0);
        assert_eq!(report["physics"]["steps"], 2);
    }

    #[test]
    fn nearest_rank_and_empty_statistics() {
        assert_eq!(mean(&[]), None);
        assert_eq!(percentile_95(&mut []), None);
        let mut values: Vec<f64> = (1..=20).map(f64::from).collect();
        assert_eq!(mean(&values), Some(10.5));
        assert_eq!(percentile_95(&mut values), Some(19.0));
    }

    #[test]
    fn state_changes_exclude_intervals_across_pause_and_occlusion() {
        let t = Instant::now();
        let mut p = PacingProbe::new(t, state(), "Vulkan".into(), [1280, 720]);
        p.presented(t + Duration::from_secs(1));
        p.presented(t + Duration::from_secs(2));
        p.set_state(
            t + Duration::from_secs(3),
            State {
                paused: true,
                ..state()
            },
        );
        p.presented(t + Duration::from_secs(4));
        p.set_state(
            t + Duration::from_secs(5),
            State {
                occluded: true,
                ..state()
            },
        );
        p.set_state(t + Duration::from_secs(8), state());
        p.presented(t + Duration::from_secs(9));
        p.presented(t + Duration::from_secs(11));
        let report = p.finish(t + Duration::from_secs(12), "cancelled");
        assert_eq!(report["status"], "interrupted");
        assert_eq!(report["frames"]["present_calls"], 5);
        assert_eq!(report["frames"]["interval_samples"], 2);
        assert_eq!(report["frames"]["mean_interval_seconds"], 1.5);
        assert_eq!(report["visibility"]["paused_seconds"], 2.0);
        assert_eq!(report["visibility"]["occluded_seconds"], 3.0);
        assert_eq!(report["visibility"]["occlusion_events"], 1);
    }

    #[test]
    fn deadline_and_weighted_physics_statistics() {
        let t = Instant::now();
        let mut p = PacingProbe::new(t, state(), "Vulkan".into(), [1280, 720]);
        p.physics(PhysicsSample {
            completed_at: t + Duration::from_secs(1),
            steps: 2,
            cpu_seconds: 0.006,
            discarded_seconds: 0.03,
            manual: false,
        });
        p.physics(PhysicsSample {
            completed_at: t + Duration::from_secs(2),
            steps: 1,
            cpu_seconds: 0.003,
            discarded_seconds: 0.0,
            manual: true,
        });
        p.physics(PhysicsSample {
            completed_at: t + MEASUREMENT_DURATION,
            steps: 1,
            cpu_seconds: 1.0,
            discarded_seconds: 1.0,
            manual: false,
        });
        let report = p.finish(t + Duration::from_secs(305), "deadline");
        assert_eq!(report["status"], "completed");
        assert_eq!(report["measured_wall_seconds"], 300.0);
        assert_eq!(report["physics"]["steps"], 3);
        assert_eq!(report["physics"]["manual_steps"], 1);
        assert_eq!(report["physics"]["discarded_seconds"], 0.03);
        assert!(
            (report["physics"]["mean_cpu_seconds_per_step"]
                .as_f64()
                .unwrap()
                - 0.003)
                .abs()
                < 1e-12
        );
    }

    #[test]
    fn retries_break_intervals_and_late_operations_are_ignored() {
        let t = Instant::now();
        let mut p = PacingProbe::new(t, state(), "Vulkan".into(), [1280, 720]);
        p.presented(t + Duration::from_secs(1));
        p.retry(t + Duration::from_secs(2));
        p.presented(t + Duration::from_secs(3));
        p.retry(t + MEASUREMENT_DURATION);
        p.scenario_changed(t + MEASUREMENT_DURATION);
        let report = p.finish(t + MEASUREMENT_DURATION, "deadline");
        assert_eq!(report["frames"]["present_calls"], 2);
        assert_eq!(report["frames"]["interval_samples"], 0);
        assert_eq!(report["frames"]["retry_events"], 1);
        assert_eq!(report["scenario_change_commands"], 0);
    }

    #[test]
    fn resizing_breaks_frame_intervals_and_is_recorded() {
        let t = Instant::now();
        let mut p = PacingProbe::new(t, state(), "Vulkan".into(), [1280, 720]);
        p.presented(t + Duration::from_secs(1));
        p.resized(t + Duration::from_secs(2), [1280, 720]);
        p.resized(t + Duration::from_secs(3), [1920, 1080]);
        p.presented(t + Duration::from_secs(4));
        p.resized(t + MEASUREMENT_DURATION, [1, 1]);
        let report = p.finish(t + MEASUREMENT_DURATION, "deadline");
        assert_eq!(report["frames"]["interval_samples"], 0);
        assert_eq!(
            report["window"]["initial_physical_pixels"],
            json!([1280, 720])
        );
        assert_eq!(
            report["window"]["final_physical_pixels"],
            json!([1920, 1080])
        );
        assert_eq!(report["window"]["resize_events"], 1);
    }

    #[test]
    fn saving_twice_creates_distinct_complete_reports() {
        fs::create_dir_all("scratch").unwrap();
        let dir = tempfile::Builder::new()
            .prefix("pacing-test-")
            .tempdir_in("scratch")
            .unwrap();
        let first = json!({"status": "completed", "frames": 42});
        let second = json!({"status": "interrupted", "frames": 17});
        let path_a = save(&first, dir.path()).unwrap();
        let path_b = save(&second, dir.path()).unwrap();
        assert_ne!(path_a, path_b);
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(path_a).unwrap()).unwrap(),
            first
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(path_b).unwrap()).unwrap(),
            second
        );
    }
}
