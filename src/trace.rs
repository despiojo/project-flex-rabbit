//! Opt-in replay of a trace exported by an isolated experiment (`--trace PATH`).
//!
//! It is purely visual: frame `n` is drawn after `n` physics steps of the live
//! world, so the usual `sim_pause`/`sim_reset`/`sim_step` and `frame_record`
//! sequence films it, but nothing here reads or mutates physics. The trace is
//! a replay of headless data, not a live simulation.

use std::{fs::File, io::Read, path::Path};

use serde::Deserialize;

use crate::render::{BoxPose, DebugLine};

pub const MAX_TRACE_BYTES: usize = 64 << 20;
const MAX_FRAMES: usize = 20_000;
const MAX_BOXES_PER_FRAME: usize = 256;
const MAX_SEGMENTS_PER_FRAME: usize = 20_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TraceFile {
    format: String,
    version: u32,
    #[serde(default)]
    #[allow(dead_code)]
    name: Option<String>,
    frames: Vec<FrameFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameFile {
    #[serde(default)]
    boxes: Vec<BoxFile>,
    #[serde(default)]
    lines: Vec<LineGroup>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoxFile {
    center: [f32; 3],
    #[serde(default = "identity")]
    rotation: [f32; 4],
    half_extents: [f32; 3],
    color: [f32; 4],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LineGroup {
    color: [f32; 4],
    /// `[ax, ay, az, bx, by, bz]` in world metres.
    segments: Vec<[f32; 6]>,
}

fn identity() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

struct Frame {
    boxes: Vec<BoxPose>,
    lines: Vec<DebugLine>,
}

pub struct Trace {
    frames: Vec<Frame>,
}

impl Trace {
    pub fn load(path: &Path) -> Result<Self, String> {
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| {
                file.take(MAX_TRACE_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|error| format!("No se pudo leer la traza {}: {error}", path.display()))?;
        Self::parse(&bytes).map_err(|error| format!("Traza inválida {}: {error}", path.display()))
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_TRACE_BYTES {
            return Err(format!("supera {MAX_TRACE_BYTES} bytes"));
        }
        let file: TraceFile = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        if file.format != "flex-trace" || file.version != 1 {
            return Err("se esperaba format \"flex-trace\" y version 1".into());
        }
        if file.frames.is_empty() || file.frames.len() > MAX_FRAMES {
            return Err(format!("se esperan entre 1 y {MAX_FRAMES} fotogramas"));
        }
        let frames = file
            .frames
            .into_iter()
            .enumerate()
            .map(|(index, frame)| {
                convert(frame).map_err(|error| format!("fotograma {index}: {error}"))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { frames })
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Frame drawn after `steps` physics steps; the last frame holds afterwards.
    fn frame(&self, steps: u64) -> &Frame {
        let last = self.frames.len() - 1;
        &self.frames[usize::try_from(steps).unwrap_or(usize::MAX).min(last)]
    }

    pub fn boxes(&self, steps: u64) -> &[BoxPose] {
        &self.frame(steps).boxes
    }

    pub fn lines(&self, steps: u64) -> &[DebugLine] {
        &self.frame(steps).lines
    }
}

fn finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}

fn color(values: [f32; 4]) -> Result<[f32; 4], String> {
    if values.iter().all(|v| (0.0..=1.0).contains(v)) {
        Ok(values)
    } else {
        Err("los colores deben estar en 0..=1".into())
    }
}

fn convert(frame: FrameFile) -> Result<Frame, String> {
    if frame.boxes.len() > MAX_BOXES_PER_FRAME {
        return Err(format!("más de {MAX_BOXES_PER_FRAME} cajas"));
    }
    let segment_count: usize = frame.lines.iter().map(|g| g.segments.len()).sum();
    if segment_count > MAX_SEGMENTS_PER_FRAME {
        return Err(format!("más de {MAX_SEGMENTS_PER_FRAME} segmentos"));
    }
    let boxes = frame
        .boxes
        .into_iter()
        .map(|b| {
            if !finite(&b.center) || !finite(&b.rotation) || !finite(&b.half_extents) {
                return Err("valores de caja no finitos".to_owned());
            }
            if b.half_extents.iter().any(|&h| h <= 0.0) {
                return Err("las semiextensiones deben ser > 0".to_owned());
            }
            let norm = b.rotation.iter().map(|v| v * v).sum::<f32>().sqrt();
            if norm <= 1e-6 {
                return Err("rotación nula".to_owned());
            }
            Ok(BoxPose {
                position: b.center,
                rotation: b.rotation.map(|v| v / norm),
                half_extents: b.half_extents,
                color: Some(color(b.color)?),
                mesh: None,
                render_mesh: None,
                blob: None,
            })
        })
        .collect::<Result<_, _>>()?;
    let mut lines = Vec::with_capacity(segment_count);
    for group in frame.lines {
        let color = color(group.color)?;
        for s in group.segments {
            if !finite(&s) {
                return Err("segmento no finito".into());
            }
            lines.push(DebugLine {
                start: [s[0], s[1], s[2]],
                end: [s[3], s[4], s[5]],
                color,
            });
        }
    }
    Ok(Frame { boxes, lines })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "format": "flex-trace", "version": 1, "name": "sample",
        "frames": [
            { "boxes": [{ "center": [0, 1, 0], "half_extents": [0.5, 0.5, 0.5], "color": [1, 0, 0, 1] }] },
            { "lines": [{ "color": [1, 1, 1, 1], "segments": [[0, 0, 0, 1, 1, 0], [1, 1, 0, 2, 0, 0]] }] }
        ]
    }"#;

    #[test]
    fn frames_follow_steps_and_hold_the_last() {
        let trace = Trace::parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(trace.frame_count(), 2);
        assert_eq!(trace.boxes(0).len(), 1);
        assert_eq!(trace.boxes(0)[0].rotation, [0.0, 0.0, 0.0, 1.0]);
        assert!(trace.lines(0).is_empty());
        assert_eq!(trace.lines(1).len(), 2);
        assert_eq!(trace.lines(u64::MAX).len(), 2);
        assert!(trace.boxes(7).is_empty());
    }

    #[test]
    fn invalid_traces_are_rejected() {
        for bad in [
            SAMPLE.replace("flex-trace", "other"),
            SAMPLE.replace("\"version\": 1", "\"version\": 2"),
            SAMPLE.replace("[0.5, 0.5, 0.5]", "[0.5, 0, 0.5]"),
            SAMPLE.replace("[1, 0, 0, 1]", "[2, 0, 0, 1]"),
            SAMPLE.replace("\"name\"", "\"unknown\": 1, \"name\""),
            r#"{"format":"flex-trace","version":1,"frames":[]}"#.to_owned(),
            "{".to_owned(),
        ] {
            assert!(Trace::parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
