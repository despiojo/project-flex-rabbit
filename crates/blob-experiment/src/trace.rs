use crate::{CORE_RADIUS, Experiment, RIM_RADIUS};
use std::fmt::Write;

pub struct Trace {
    frames: Vec<String>,
}

impl Default for Trace {
    fn default() -> Self {
        Self::new()
    }
}

impl Trace {
    pub fn new() -> Self {
        Self { frames: Vec::new() }
    }

    pub fn observe(&mut self, experiment: &Experiment) -> Result<(), String> {
        let states = experiment.states();
        if states
            .iter()
            .any(|ball| ball.position.iter().any(|value| !value.is_finite()))
            || experiment.fault().is_some()
        {
            return Err("cannot export invalid experiment state".into());
        }
        let mut frame = String::from("{\"boxes\":[");
        for (i, platform) in experiment.platforms().iter().enumerate() {
            if i > 0 {
                frame.push(',');
            }
            write!(
                frame,
                "{{\"center\":{:?},\"half_extents\":{:?},\"color\":[0.45,0.45,0.5,1.0]}}",
                platform.center, platform.half_extents,
            )
            .expect("String write");
        }
        frame.push_str("],\"lines\":[{\"color\":[0.25,0.8,0.5,1.0],\"segments\":[");
        let mut segments = experiment.spring_segments();
        for (i, ball) in states.iter().enumerate() {
            let radius = if i == 0 { CORE_RADIUS } else { RIM_RADIUS };
            for side in 0..12 {
                let point = |index: usize| {
                    let angle = std::f32::consts::TAU * index as f32 / 12.0;
                    [
                        ball.position[0] + radius * angle.cos(),
                        ball.position[1] + radius * angle.sin(),
                        ball.position[2],
                    ]
                };
                segments.push((point(side), point(side + 1)));
            }
        }
        for (i, (a, b)) in segments.iter().enumerate() {
            if i > 0 {
                frame.push(',');
            }
            write!(frame, "{:?}", [a[0], a[1], a[2], b[0], b[1], b[2]]).expect("String write");
        }
        frame.push_str("]}]}");
        self.frames.push(frame);
        Ok(())
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn to_json(&self) -> Result<String, String> {
        if self.frames.is_empty() || self.frames.len() > 20_000 {
            return Err("trace needs 1..=20000 frames".into());
        }
        let json = format!(
            "{{\"format\":\"flex-trace\",\"version\":1,\"name\":\"blob-gap-squeeze-replay\",\"frames\":[{}]}}\n",
            self.frames.join(",\n"),
        );
        if json.len() > 64 << 20 {
            return Err("trace exceeds viewer's 64 MiB limit".into());
        }
        Ok(json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CONFIGS, Input, Scenario};

    #[test]
    fn trace_is_repeatable_and_has_initial_frame() {
        let mut experiment = Experiment::new(CONFIGS[0], Scenario::Gap).unwrap();
        let mut a = Trace::new();
        a.observe(&experiment).unwrap();
        experiment.step(Input::default()).unwrap();
        a.observe(&experiment).unwrap();
        experiment.reset().unwrap();
        let mut b = Trace::new();
        b.observe(&experiment).unwrap();
        experiment.step(Input::default()).unwrap();
        b.observe(&experiment).unwrap();
        assert_eq!(a.to_json().unwrap(), b.to_json().unwrap());
        assert_eq!(a.frame_count(), 2);
        assert!(
            a.to_json()
                .unwrap()
                .starts_with("{\"format\":\"flex-trace\",\"version\":1,")
        );
        assert!(Trace::new().to_json().is_err());
    }

    #[test]
    fn invalid_positions_cannot_enter_trace() {
        let mut experiment = Experiment::new(CONFIGS[0], Scenario::Gap).unwrap();
        experiment.world.bodies[experiment.bodies[0]]
            .set_translation(rapier3d::prelude::Vector::new(f32::NAN, 0.0, 0.0), true);
        let mut trace = Trace::new();
        assert!(trace.observe(&experiment).is_err());
        assert_eq!(trace.frame_count(), 0);
    }
}
