//! GPU-free contract for the live media tools used as milestone evidence:
//! `frame_screenshot` writes one PNG and `frame_record` collects frames on agent
//! `sim_step` calls and writes an animated PNG (APNG). The graphical host renders;
//! this module validates arguments, compresses losslessly and writes only new files.

use std::{
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{ToolError, capture, parse};

pub const SCREENSHOT_TOOL: &str = "frame_screenshot";
pub const RECORD_TOOL: &str = "frame_record";
/// Longest side of a screenshot; never upscales the window.
pub const MAX_SCREENSHOT_SIDE: u32 = 4096;
/// Longest side of a recording frame.
pub const MAX_RECORD_SIDE: u32 = 1920;
pub const DEFAULT_RECORD_SIDE: u32 = 640;
pub const MAX_EVERY_STEPS: u32 = 60;
pub const DEFAULT_EVERY_STEPS: u32 = 2;
pub const MAX_RECORD_FRAMES: usize = 1800;
/// Compressed bytes held in memory before `stop`.
pub const MAX_RECORD_BYTES: usize = 256 * 1024 * 1024;
const MAX_PATH_BYTES: usize = 260;

pub fn is_media_tool(name: &str) -> bool {
    matches!(name, SCREENSHOT_TOOL | RECORD_TOOL)
}

pub fn live_required(name: &str) -> ToolError {
    ToolError::new(
        "live_required",
        format!(
            "{name} renders the graphical application's window; start the app with \
             --agent-pipe NAME and flex-mcp with --agent-pipe NAME. Headless mode has no renderer"
        ),
    )
}

/// Relative `.png` path under the application's working directory. Rejects roots,
/// drives, `..`, `.` and `:` (alternate data streams), and existing files.
pub fn output_path(raw: &str) -> Result<PathBuf, ToolError> {
    let path = Path::new(raw);
    let valid = !raw.is_empty()
        && raw.len() <= MAX_PATH_BYTES
        && !raw.contains(':')
        && path.components().all(|c| matches!(c, Component::Normal(_)))
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if !valid {
        return Err(ToolError::new(
            "invalid_arguments",
            "path must be a relative .png path (at most 260 bytes) without root, drive, '..', '.' or ':'",
        ));
    }
    if path.exists() {
        return Err(file_exists(path));
    }
    Ok(path.to_path_buf())
}

fn file_exists(path: &Path) -> ToolError {
    ToolError::new(
        "file_exists",
        format!(
            "{} already exists; media is never overwritten, choose a new name",
            path.display()
        ),
    )
}

/// Creates parent directories and writes a new file; never replaces an existing one.
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<(), ToolError> {
    let failed =
        |e: std::io::Error| ToolError::new("write_failed", format!("{}: {e}", path.display()));
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    let mut file = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(file_exists(path)),
        Err(e) => return Err(failed(e)),
    };
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(failed(e));
    }
    Ok(())
}

/// Scales the window so its longest side fits `max_side`; never upscales.
pub fn fit_size(window: [u32; 2], max_side: u32) -> Result<[u32; 2], ToolError> {
    let [w, h] = window;
    if w == 0 || h == 0 {
        return Err(capture::window_not_visible());
    }
    let longest = w.max(h);
    let target = longest.min(max_side.max(1));
    let scale = |side: u32| {
        ((u64::from(side) * u64::from(target) + u64::from(longest) / 2) / u64::from(longest)).max(1)
            as u32
    };
    Ok([scale(w), scale(h)])
}

fn bounded(name: &str, value: u32, min: u32, max: u32) -> Result<u32, ToolError> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(ToolError::new(
            "invalid_arguments",
            format!("{name} must be in {min}..={max}"),
        ))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    pub path: PathBuf,
    pub max_side: u32,
}

pub fn parse_screenshot(arguments: Value) -> Result<ScreenshotRequest, ToolError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        path: String,
        max_side: Option<u32>,
    }
    let input: Input = parse(arguments)?;
    let max_side = bounded(
        "max_side",
        input.max_side.unwrap_or(MAX_SCREENSHOT_SIDE),
        capture::MIN_CAPTURE_SIDE,
        MAX_SCREENSHOT_SIDE,
    )?;
    Ok(ScreenshotRequest {
        path: output_path(&input.path)?,
        max_side,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecordRequest {
    Start {
        path: PathBuf,
        max_side: u32,
        every_steps: u32,
    },
    Stop,
    Status,
    Cancel,
}

pub fn parse_record(arguments: Value) -> Result<RecordRequest, ToolError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        action: String,
        path: Option<String>,
        max_side: Option<u32>,
        every_steps: Option<u32>,
    }
    let input: Input = parse(arguments)?;
    let only_action = |request| {
        if input.path.is_some() || input.max_side.is_some() || input.every_steps.is_some() {
            Err(ToolError::new(
                "invalid_arguments",
                "path, max_side and every_steps are only accepted by action start",
            ))
        } else {
            Ok(request)
        }
    };
    match input.action.as_str() {
        "start" => {
            let path = input
                .path
                .as_deref()
                .ok_or_else(|| ToolError::new("invalid_arguments", "action start requires path"))?;
            Ok(RecordRequest::Start {
                max_side: bounded(
                    "max_side",
                    input.max_side.unwrap_or(DEFAULT_RECORD_SIDE),
                    capture::MIN_CAPTURE_SIDE,
                    MAX_RECORD_SIDE,
                )?,
                every_steps: bounded(
                    "every_steps",
                    input.every_steps.unwrap_or(DEFAULT_EVERY_STEPS),
                    1,
                    MAX_EVERY_STEPS,
                )?,
                path: output_path(path)?,
            })
        }
        "stop" => only_action(RecordRequest::Stop),
        "status" => only_action(RecordRequest::Status),
        "cancel" => only_action(RecordRequest::Cancel),
        _ => Err(ToolError::new(
            "invalid_arguments",
            "action must be start, stop, status or cancel",
        )),
    }
}

pub fn not_recording() -> ToolError {
    ToolError::new(
        "not_recording",
        "no recording is active; call frame_record({\"action\":\"start\",\"path\":...})",
    )
}

pub fn already_recording() -> ToolError {
    ToolError::new(
        "already_recording",
        "a recording is active; stop or cancel it first",
    )
}

/// Frames of one recording, compressed as they arrive. Frames are evenly spaced:
/// the host captures one after every `every_steps` agent fixed steps.
pub struct Recorder {
    path: PathBuf,
    size: [u32; 2],
    every_steps: u32,
    timestep_seconds: f64,
    frames: Vec<Vec<u8>>,
    bytes: usize,
    pending_steps: u32,
    start_steps: u64,
}

impl Recorder {
    /// `first` is the frame at `start_steps`, captured before any step.
    pub fn new(
        path: PathBuf,
        size: [u32; 2],
        every_steps: u32,
        timestep_seconds: f64,
        start_steps: u64,
        first: &[u8],
    ) -> Result<Self, ToolError> {
        let mut recorder = Self {
            path,
            size,
            every_steps: every_steps.clamp(1, MAX_EVERY_STEPS),
            timestep_seconds,
            frames: Vec::new(),
            bytes: 0,
            pending_steps: 0,
            start_steps,
        };
        recorder.push(first)?;
        Ok(recorder)
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Fixed steps to advance before the next frame is due; 0 while one is due.
    pub fn steps_until_frame(&self) -> u32 {
        self.every_steps.saturating_sub(self.pending_steps)
    }

    pub fn is_full(&self) -> bool {
        self.frames.len() >= MAX_RECORD_FRAMES || self.bytes >= MAX_RECORD_BYTES
    }

    /// A due frame stays due until `push` succeeds, so a failed capture keeps
    /// its advanced steps instead of silently shortening the video.
    pub fn frame_due(&self) -> bool {
        self.pending_steps >= self.every_steps
    }

    /// Accounts advanced steps; returns whether a frame is now due.
    pub fn advanced(&mut self, steps: u32) -> bool {
        self.pending_steps = self.pending_steps.saturating_add(steps);
        self.frame_due()
    }

    pub fn push(&mut self, rgba: &[u8]) -> Result<(), ToolError> {
        let [width, height] = self.size;
        if rgba.len() != width as usize * height as usize * 4 {
            return Err(ToolError::new(
                "capture_failed",
                "read-back buffer does not match the recording dimensions",
            ));
        }
        if self.is_full() {
            return Err(recording_full());
        }
        let zlib = zlib_compress(&scanlines(width, rgba));
        self.bytes += zlib.len();
        self.frames.push(zlib);
        self.pending_steps = 0;
        Ok(())
    }

    /// Exact `every_steps / rate` when the step rate is a whole number of Hz (e.g. 2/60 s);
    /// otherwise rounded milliseconds.
    fn frame_delay(&self) -> (u16, u16) {
        let rate = 1.0 / self.timestep_seconds;
        if rate.is_finite() && (rate - rate.round()).abs() < 1e-6 && (1.0..=65535.0).contains(&rate)
        {
            return (self.every_steps as u16, rate.round() as u16);
        }
        let ms = (f64::from(self.every_steps) * self.timestep_seconds * 1000.0).round();
        (ms.clamp(1.0, f64::from(u16::MAX)) as u16, 1000)
    }

    fn frame_delay_ms(&self) -> f64 {
        let (num, den) = self.frame_delay();
        f64::from(num) * 1000.0 / f64::from(den)
    }

    pub fn status(&self) -> Value {
        let delay_ms = self.frame_delay_ms();
        json!({
            "recording": true,
            "path": self.path.display().to_string(),
            "width": self.size[0],
            "height": self.size[1],
            "every_steps": self.every_steps,
            "frames": self.frames.len(),
            "max_frames": MAX_RECORD_FRAMES,
            "compressed_bytes": self.bytes,
            "frame_delay_ms": delay_ms,
            "start_steps": self.start_steps,
            "pending_steps": self.pending_steps,
            "frame_due": self.frame_due(),
            "full": self.is_full(),
        })
    }

    /// Writes the APNG as a new file and reports what it contains.
    pub fn finish(self, end_steps: u64) -> Result<Value, ToolError> {
        let (num, den) = self.frame_delay();
        let delay_ms = self.frame_delay_ms();
        let [width, height] = self.size;
        let apng = encode_apng(width, height, &self.frames, num, den);
        write_new(&self.path, &apng)?;
        Ok(json!({
            "path": self.path.display().to_string(),
            "format": "apng",
            "mime_type": "image/apng",
            "width": width,
            "height": height,
            "frames": self.frames.len(),
            "every_steps": self.every_steps,
            "frame_delay": { "num": num, "den": den },
            "frame_delay_ms": delay_ms,
            "duration_seconds": delay_ms / 1000.0 * self.frames.len() as f64,
            "bytes": apng.len(),
            "unfilmed_steps": self.pending_steps,
            "physics": { "start_steps": self.start_steps, "end_steps": end_steps },
        }))
    }
}

pub fn recording_full() -> ToolError {
    ToolError::new(
        "limit_exceeded",
        format!(
            "recording reached {MAX_RECORD_FRAMES} frames or {MAX_RECORD_BYTES} compressed bytes; \
             stop it before stepping further{}",
            capture::NOT_ADVANCED
        ),
    )
}

/// Error of a recorded `sim_step` that failed midway. Steps already applied are
/// kept (physics is never rolled back); `data` reports them with the physics
/// clock and recording status so the agent can resume without guessing.
pub fn step_interrupted(
    cause: ToolError,
    requested: u32,
    applied: u64,
    physics: Value,
    recording: Value,
) -> ToolError {
    let message = if applied == 0 {
        cause.message
    } else {
        let reason = cause
            .message
            .strip_suffix(capture::NOT_ADVANCED)
            .unwrap_or(&cause.message);
        format!(
            "sim_step stopped after {applied} of {requested} steps: physics advanced and is not \
             rolled back; the recording is still active and a due frame is retried on the next \
             sim_step. Cause: {reason}"
        )
    };
    let mut data = json!({
        "partial": applied > 0,
        "steps_requested": requested,
        "steps_applied": applied,
        "physics": physics,
        "recording": recording,
    });
    if let Some(cause_data) = cause.data {
        data["cause_data"] = cause_data;
    }
    ToolError {
        code: cause.code,
        message,
        data: Some(data),
    }
}

/// PNG scanlines with filter type 0 (None); the LZ77 search finds horizontal
/// (distance 4) and vertical (distance one row) repetition directly.
fn scanlines(width: u32, rgba: &[u8]) -> Vec<u8> {
    let row = width as usize * 4;
    let mut raw = Vec::with_capacity(rgba.len() + rgba.len() / row.max(1));
    for line in rgba.chunks_exact(row) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    raw
}

/// Lossless compressed RGBA8 PNG.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut png = header(width, height);
    capture::chunk(&mut png, b"IDAT", &zlib_compress(&scanlines(width, rgba)));
    capture::chunk(&mut png, b"IEND", &[]);
    png
}

fn header(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    capture::chunk(&mut png, b"IHDR", &ihdr);
    capture::chunk(&mut png, b"sRGB", &[0]);
    png
}

/// APNG of full frames that loops forever; frame 0 is also the static image.
pub fn encode_apng(width: u32, height: u32, frames: &[Vec<u8>], num: u16, den: u16) -> Vec<u8> {
    let mut png = header(width, height);
    let mut actl = Vec::with_capacity(8);
    actl.extend_from_slice(&(frames.len() as u32).to_be_bytes());
    actl.extend_from_slice(&0u32.to_be_bytes());
    capture::chunk(&mut png, b"acTL", &actl);
    let mut sequence = 0u32;
    for (index, zlib) in frames.iter().enumerate() {
        let mut fctl = Vec::with_capacity(26);
        fctl.extend_from_slice(&sequence.to_be_bytes());
        fctl.extend_from_slice(&width.to_be_bytes());
        fctl.extend_from_slice(&height.to_be_bytes());
        fctl.extend_from_slice(&[0; 8]);
        fctl.extend_from_slice(&num.to_be_bytes());
        fctl.extend_from_slice(&den.to_be_bytes());
        fctl.extend_from_slice(&[0, 0]);
        capture::chunk(&mut png, b"fcTL", &fctl);
        sequence += 1;
        if index == 0 {
            capture::chunk(&mut png, b"IDAT", zlib);
        } else {
            let mut fdat = Vec::with_capacity(zlib.len() + 4);
            fdat.extend_from_slice(&sequence.to_be_bytes());
            fdat.extend_from_slice(zlib);
            capture::chunk(&mut png, b"fdAT", &fdat);
            sequence += 1;
        }
    }
    capture::chunk(&mut png, b"IEND", &[]);
    png
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const WINDOW: usize = 32_768;
const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 3;
const HASH_BITS: u32 = 15;
const CHAIN: usize = 8;

struct Bits {
    out: Vec<u8>,
    acc: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.acc |= u64::from(value) << self.count;
        self.count += count;
        while self.count >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.count -= 8;
        }
    }

    /// Huffman codes are packed most-significant bit first.
    fn code(&mut self, code: u32, len: u32) {
        self.put(code.reverse_bits() >> (32 - len), len);
    }

    fn literal(&mut self, symbol: u32) {
        match symbol {
            0..=143 => self.code(0x30 + symbol, 8),
            144..=255 => self.code(0x190 + symbol - 144, 9),
            256..=279 => self.code(symbol - 256, 7),
            _ => self.code(0xc0 + symbol - 280, 8),
        }
    }

    fn matched(&mut self, len: usize, dist: usize) {
        let l = LEN_BASE.partition_point(|&b| usize::from(b) <= len) - 1;
        self.literal(257 + l as u32);
        self.put(
            (len - usize::from(LEN_BASE[l])) as u32,
            u32::from(LEN_EXTRA[l]),
        );
        let d = DIST_BASE.partition_point(|&b| usize::from(b) <= dist) - 1;
        self.code(d as u32, 5);
        self.put(
            (dist - usize::from(DIST_BASE[d])) as u32,
            u32::from(DIST_EXTRA[d]),
        );
    }
}

fn hash(data: &[u8], at: usize) -> usize {
    let v = u32::from(data[at]) | u32::from(data[at + 1]) << 8 | u32::from(data[at + 2]) << 16;
    (v.wrapping_mul(0x9e37_79b1) >> (32 - HASH_BITS)) as usize
}

/// zlib stream with one fixed-Huffman deflate block and greedy LZ77 matching.
/// Rendered scenes are mostly flat colors, so long repeat matches dominate.
pub fn zlib_compress(data: &[u8]) -> Vec<u8> {
    const NONE: usize = usize::MAX;
    let mut bits = Bits {
        out: vec![0x78, 0x01],
        acc: 0,
        count: 0,
    };
    bits.put(1, 1);
    bits.put(1, 2);
    let mut head = vec![NONE; 1 << HASH_BITS];
    let mut prev = vec![NONE; WINDOW];
    let insert = |head: &mut [usize], prev: &mut [usize], at: usize| {
        if at + MIN_MATCH <= data.len() {
            let h = hash(data, at);
            prev[at % WINDOW] = head[h];
            head[h] = at;
        }
    };
    let mut at = 0;
    while at < data.len() {
        let limit = (data.len() - at).min(MAX_MATCH);
        let (mut best_len, mut best_dist) = (0, 0);
        if limit >= MIN_MATCH {
            let length = |from: usize| {
                let mut n = 0;
                while n < limit && data[from + n] == data[at + n] {
                    n += 1;
                }
                n
            };
            let mut candidate = head[hash(data, at)];
            for _ in 0..CHAIN {
                if candidate == NONE || at - candidate > WINDOW - 1 {
                    break;
                }
                let n = length(candidate);
                if n > best_len {
                    (best_len, best_dist) = (n, at - candidate);
                    if n == limit {
                        break;
                    }
                }
                let next = prev[candidate % WINDOW];
                if next == NONE || next >= candidate {
                    break;
                }
                candidate = next;
            }
        }
        if best_len >= MIN_MATCH {
            bits.matched(best_len, best_dist);
            for p in at..at + best_len {
                insert(&mut head, &mut prev, p);
            }
            at += best_len;
        } else {
            bits.literal(u32::from(data[at]));
            insert(&mut head, &mut prev, at);
            at += 1;
        }
    }
    bits.literal(256);
    bits.put(0, 7);
    let mut out = bits.out;
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for byte in chunk {
            a += u32::from(*byte);
            b += a;
        }
        a %= 65_521;
        b %= 65_521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

pub fn screenshot_definition() -> Value {
    json!({
        "name": SCREENSHOT_TOOL,
        "description": "Render the live window's current scene state (without the egui overlay) offscreen and write it as a new lossless PNG file, for milestone evidence. Does not advance physics. Requires sim_pause(true). The path is relative to the app's working directory, must end in .png and is never overwritten (error file_exists). Returns path, size and physics clock; no image payload.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "New relative .png path, e.g. docs/album/2026-01-01-task-x.png. Parent directories are created." },
                "max_side": { "type": "integer", "minimum": capture::MIN_CAPTURE_SIDE, "maximum": MAX_SCREENSHOT_SIDE, "description": "Longest output side in pixels; never upscales the window. Default: window size." }
            },
            "required": ["path"],
            "additionalProperties": false
        }
    })
}

pub fn record_definition() -> Value {
    json!({
        "name": RECORD_TOOL,
        "description": "Record the live window as a new looping animated PNG (APNG) for milestone evidence. start (requires sim_pause(true)) captures frame 0; afterwards every agent sim_step captures one frame each every_steps fixed steps, so scripted sim_control/sim_step routes are filmed in simulated time. Real-time (unpaused) play is not captured. stop writes the file (never overwrites), status reports progress, cancel discards. At most 1800 frames; when full, sim_step fails with limit_exceeded without stepping.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["start", "stop", "status", "cancel"] },
                "path": { "type": "string", "description": "start only: new relative .png path (APNG)." },
                "max_side": { "type": "integer", "minimum": capture::MIN_CAPTURE_SIDE, "maximum": MAX_RECORD_SIDE, "description": "start only: longest frame side in pixels; never upscales. Default 640." },
                "every_steps": { "type": "integer", "minimum": 1, "maximum": MAX_EVERY_STEPS, "description": "start only: fixed steps per frame; frame delay = every_steps * timestep. Default 2 (30 fps at 60 Hz)." }
            },
            "required": ["action"],
            "additionalProperties": false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal inflate for stored and fixed-Huffman blocks, enough to verify output.
    fn inflate(zlib: &[u8]) -> Vec<u8> {
        assert_eq!(zlib[0] & 0x0f, 8);
        assert_eq!((u16::from(zlib[0]) << 8 | u16::from(zlib[1])) % 31, 0);
        let data = &zlib[2..zlib.len() - 4];
        let (mut pos, mut out) = (0usize, Vec::new());
        let mut bit = |n: u32| {
            let mut v = 0;
            for i in 0..n {
                v |= u32::from(data[pos / 8] >> (pos % 8) & 1) << i;
                pos += 1;
            }
            v
        };
        loop {
            let last = bit(1);
            assert_eq!(bit(2), 1, "fixed Huffman block");
            let huff = |len: u32, bit: &mut dyn FnMut(u32) -> u32| {
                let mut v = 0;
                for _ in 0..len {
                    v = v << 1 | bit(1);
                }
                v
            };
            loop {
                let mut code = huff(7, &mut bit);
                let symbol = if code <= 0x17 {
                    code + 256
                } else {
                    code = code << 1 | huff(1, &mut bit);
                    if (0x30..=0xbf).contains(&code) {
                        code - 0x30
                    } else if (0xc0..=0xc7).contains(&code) {
                        code - 0xc0 + 280
                    } else {
                        (code << 1 | huff(1, &mut bit)) - 0x190 + 144
                    }
                };
                match symbol {
                    0..=255 => out.push(symbol as u8),
                    256 => break,
                    _ => {
                        let l = (symbol - 257) as usize;
                        let len = usize::from(LEN_BASE[l]) + bit(u32::from(LEN_EXTRA[l])) as usize;
                        let d = huff(5, &mut bit) as usize;
                        let dist =
                            usize::from(DIST_BASE[d]) + bit(u32::from(DIST_EXTRA[d])) as usize;
                        for _ in 0..len {
                            out.push(out[out.len() - dist]);
                        }
                    }
                }
            }
            if last == 1 {
                break;
            }
        }
        let (mut a, mut b) = (1u32, 0u32);
        for byte in &out {
            a = (a + u32::from(*byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        assert_eq!(zlib[zlib.len() - 4..], ((b << 16) | a).to_be_bytes());
        out
    }

    fn chunks(png: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let (mut at, mut out) = (8, Vec::new());
        while at < png.len() {
            let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
            let kind: [u8; 4] = png[at + 4..at + 8].try_into().unwrap();
            out.push((kind, png[at + 8..at + 8 + len].to_vec()));
            at += 12 + len;
        }
        out
    }

    #[test]
    fn zlib_round_trips_and_compresses_flat_frames() {
        let mut noise = Vec::new();
        let mut x = 0x1234_5678u32;
        for _ in 0..70_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            noise.push((x >> 24) as u8);
        }
        let flat: Vec<u8> = (0..640 * 360)
            .flat_map(|i| {
                if i % 640 < 200 {
                    [20, 30, 40, 255]
                } else {
                    [200, 90, 10, 255]
                }
            })
            .collect();
        for data in [
            Vec::new(),
            vec![7],
            b"abcabcabcabcabcx".to_vec(),
            noise,
            flat.clone(),
        ] {
            assert_eq!(inflate(&zlib_compress(&data)), data);
        }
        let frame = scanlines(640, &flat);
        assert!(zlib_compress(&frame).len() * 50 < frame.len());
    }

    #[test]
    fn png_and_apng_layouts_are_valid() {
        let rgba: Vec<u8> = (0..4 * 3 * 4).map(|i| (i * 7) as u8).collect();
        let png = chunks(&encode_png(4, 3, &rgba));
        let kinds: Vec<_> = png.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, [*b"IHDR", *b"sRGB", *b"IDAT", *b"IEND"]);
        assert_eq!(inflate(&png[2].1), scanlines(4, &rgba));

        let frames = vec![zlib_compress(&scanlines(4, &rgba)); 3];
        let apng = chunks(&encode_apng(4, 3, &frames, 33, 1000));
        let kinds: Vec<_> = apng.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            [
                *b"IHDR", *b"sRGB", *b"acTL", *b"fcTL", *b"IDAT", *b"fcTL", *b"fdAT", *b"fcTL",
                *b"fdAT", *b"IEND"
            ]
        );
        assert_eq!(apng[2].1, [0, 0, 0, 3, 0, 0, 0, 0]);
        let sequences: Vec<u32> = apng
            .iter()
            .filter(|(k, _)| k == b"fcTL" || k == b"fdAT")
            .map(|(_, d)| u32::from_be_bytes(d[..4].try_into().unwrap()))
            .collect();
        assert_eq!(sequences, [0, 1, 2, 3, 4]);
        assert_eq!(apng[3].1[20..24], [0, 33, 3, 232]);
        assert_eq!(inflate(&apng[6].1[4..]), scanlines(4, &rgba));
    }

    #[test]
    fn paths_are_relative_png_and_never_overwritten() {
        for bad in [
            "",
            "C:\\x.png",
            "\\x.png",
            "/x.png",
            "../x.png",
            "a/../x.png",
            "./x.png",
            "a/b:c.png",
            "x.jpg",
            "x",
        ] {
            assert_eq!(
                output_path(bad).unwrap_err().code,
                "invalid_arguments",
                "{bad}"
            );
        }
        let dir = std::env::temp_dir().join(format!("flex-media-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("nested").join("a.png");
        write_new(&file, b"one").unwrap();
        assert_eq!(write_new(&file, b"two").unwrap_err().code, "file_exists");
        assert_eq!(fs::read(&file).unwrap(), b"one");
        fs::remove_dir_all(&dir).unwrap();
        assert!(output_path("docs/album/x.PNG").is_ok());
    }

    #[test]
    fn record_arguments_and_frame_cadence() {
        assert!(matches!(
            parse_record(json!({"action": "start", "path": "a.png"})).unwrap(),
            RecordRequest::Start {
                max_side: 640,
                every_steps: 2,
                ..
            }
        ));
        for args in [
            json!({"action": "start"}),
            json!({"action": "start", "path": "a.png", "every_steps": 0}),
            json!({"action": "start", "path": "a.png", "max_side": 1921}),
            json!({"action": "stop", "path": "a.png"}),
            json!({"action": "pause"}),
        ] {
            assert_eq!(parse_record(args).unwrap_err().code, "invalid_arguments");
        }
        assert_eq!(
            parse_screenshot(json!({"path": "a.png"})).unwrap().max_side,
            4096
        );
        assert_eq!(fit_size([1280, 720], 4096).unwrap(), [1280, 720]);
        assert_eq!(fit_size([1280, 720], 640).unwrap(), [640, 360]);

        let frame = vec![9u8; 2 * 2 * 4];
        let mut recorder =
            Recorder::new("x.png".into(), [2, 2], 3, 1.0 / 60.0, 10, &frame).unwrap();
        assert_eq!(recorder.steps_until_frame(), 3);
        assert!(!recorder.advanced(2));
        assert_eq!(recorder.steps_until_frame(), 1);
        assert!(recorder.advanced(1));
        assert_eq!(recorder.steps_until_frame(), 0);
        recorder.push(&frame).unwrap();
        assert!(!recorder.frame_due());
        assert_eq!(recorder.steps_until_frame(), 3);
        assert_eq!(recorder.push(&[0; 3]).unwrap_err().code, "capture_failed");
        let status = recorder.status();
        assert_eq!(status["frames"], 2);
        assert_eq!(status["frame_delay_ms"], 50.0);
        assert_eq!(recorder.frame_delay(), (3, 60));
        let odd = Recorder::new("x.png".into(), [2, 2], 3, 0.0123, 0, &frame).unwrap();
        assert_eq!(odd.frame_delay(), (37, 1000));
    }

    #[test]
    fn failed_capture_keeps_the_due_frame_and_its_steps() {
        let frame = vec![9u8; 2 * 2 * 4];
        let mut recorder = Recorder::new("x.png".into(), [2, 2], 3, 1.0 / 60.0, 0, &frame).unwrap();
        assert!(recorder.advanced(3));
        // The host's capture failed: nothing is pushed and the frame stays due.
        let status = recorder.status();
        assert_eq!(status["frame_due"], true);
        assert_eq!(status["pending_steps"], 3);
        assert_eq!(status["frames"], 1);
        assert_eq!(recorder.steps_until_frame(), 0);
        recorder.push(&frame).unwrap();
        assert_eq!(recorder.status()["pending_steps"], 0);
        assert!(!recorder.advanced(2));
        let dir = std::env::temp_dir().join(format!("flex-media-unfilmed-{}", std::process::id()));
        let path = dir.join("unfilmed.png");
        let _ = fs::remove_file(&path);
        let mut tail = Recorder::new(path.clone(), [2, 2], 3, 1.0 / 60.0, 0, &frame).unwrap();
        tail.advanced(2);
        assert_eq!(tail.finish(2).unwrap()["unfilmed_steps"], 2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn interrupted_recorded_step_reports_applied_steps_without_claiming_none() {
        let physics = json!({ "steps": 124, "simulated_seconds": 2.0, "paused": true });
        let recording = json!({ "recording": true, "frame_due": true });
        let error = step_interrupted(
            capture::window_not_visible(),
            60,
            4,
            physics.clone(),
            recording.clone(),
        );
        assert_eq!(error.code, "window_not_visible");
        assert!(!error.message.contains("not advanced"), "{}", error.message);
        assert!(error.message.contains("after 4 of 60 steps"));
        let data = error.data.unwrap();
        assert_eq!(data["partial"], true);
        assert_eq!(data["steps_requested"], 60);
        assert_eq!(data["steps_applied"], 4);
        assert_eq!(data["physics"], physics);
        assert_eq!(data["recording"], recording);

        // Before any step the original "not advanced" claim is still true.
        let untouched = step_interrupted(capture::window_not_visible(), 60, 0, physics, recording);
        assert!(untouched.message.ends_with(capture::NOT_ADVANCED));
        assert_eq!(untouched.data.unwrap()["partial"], false);

        let mut cause = ToolError::new("invalid_state", "fault");
        cause.data = Some(json!({ "fault": "nan" }));
        let wrapped = step_interrupted(cause, 10, 5, json!(null), json!(null));
        assert_eq!(wrapped.code, "invalid_state");
        assert_eq!(wrapped.data.unwrap()["cause_data"]["fault"], "nan");
    }
}
