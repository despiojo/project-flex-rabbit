//! GPU-free contract for live frame capture (AG-12): argument validation,
//! bounded dimensions and the PNG/base64 encoding of read-back pixels.
//! The graphical host renders and reads back; this module never touches a GPU.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{ToolError, parse};

pub const CAPTURE_TOOL: &str = "frame_capture";
/// Longest side of a capture in pixels. 256×256 RGBA plus f32 depth, base64
/// encoded, stays well below the 1 MiB live IPC frame.
pub const MAX_CAPTURE_SIDE: u32 = 256;
pub const MIN_CAPTURE_SIDE: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureRequest {
    pub max_side: u32,
    pub include_depth: bool,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct CaptureInput {
    max_side: u32,
    include_depth: bool,
}

impl Default for CaptureInput {
    fn default() -> Self {
        Self {
            max_side: MAX_CAPTURE_SIDE,
            include_depth: true,
        }
    }
}

pub fn parse_request(arguments: Value) -> Result<CaptureRequest, ToolError> {
    let input: CaptureInput = parse(arguments)?;
    if !(MIN_CAPTURE_SIDE..=MAX_CAPTURE_SIDE).contains(&input.max_side) {
        return Err(ToolError::new(
            "invalid_arguments",
            format!("max_side must be in {MIN_CAPTURE_SIDE}..={MAX_CAPTURE_SIDE}"),
        ));
    }
    Ok(CaptureRequest {
        max_side: input.max_side,
        include_depth: input.include_depth,
    })
}

/// Scales the window down so its longest side fits `max_side`, keeping the
/// aspect ratio; small windows are never upscaled.
pub fn capture_size(window: [u32; 2], max_side: u32) -> Result<[u32; 2], ToolError> {
    let [w, h] = window;
    if w == 0 || h == 0 {
        return Err(window_not_visible());
    }
    let longest = w.max(h);
    let target = longest.min(max_side.clamp(1, MAX_CAPTURE_SIDE));
    let scale = |side: u32| {
        ((u64::from(side) * u64::from(target) + u64::from(longest) / 2) / u64::from(longest)).max(1)
            as u32
    };
    Ok([scale(w), scale(h)])
}

pub fn live_required() -> ToolError {
    ToolError::new(
        "live_required",
        "frame_capture reads back the graphical application's renderer; start the app with \
         --agent-pipe NAME and flex-mcp with --agent-pipe NAME. Headless mode has no renderer",
    )
}

/// Detects only what winit/wgpu report: minimized, hidden, zero-sized, or an
/// explicit occlusion event/surface status. Windows does not report windows
/// merely covered by others; the capture is offscreen, so it still succeeds.
pub fn window_not_visible() -> ToolError {
    ToolError::new(
        "window_not_visible",
        format!(
            "the live window is minimized, hidden, zero-sized or reported occluded by the system; \
             restore it and retry{NOT_ADVANCED}"
        ),
    )
}

/// Suffix of errors raised before any step; `media::step_interrupted` drops it
/// once a recorded `sim_step` has already advanced physics.
pub const NOT_ADVANCED: &str = " (physics was not advanced)";

/// The capture waits for the GPU on the simulation thread; while running, that
/// wait would be clamped and discarded as simulated time by the next frame.
pub fn require_paused(paused: bool) -> Result<(), ToolError> {
    if paused {
        Ok(())
    } else {
        Err(ToolError::new(
            "simulation_running",
            "frame_capture requires a paused simulation so the GPU wait cannot stall physics; \
             call sim_pause({\"paused\":true}), capture, then sim_pause({\"paused\":false}). \
             Nothing was rendered and the clock was not touched",
        ))
    }
}

/// Orthographic lateral camera used to interpret depth.
#[derive(Clone, Copy, Debug)]
pub struct CameraInfo {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub half_height_m: f32,
    pub near_m: f32,
    pub far_m: f32,
}

/// CPU copy of one offscreen render: rows top-to-bottom, tightly packed.
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub window_size: [u32; 2],
    /// sRGB-encoded RGBA8, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// Depth32Float NDC values in `0..=1`; 1 is the cleared far plane.
    pub depth: Option<Vec<f32>>,
    pub camera: CameraInfo,
    pub steps: u64,
    pub simulated_seconds: f64,
    pub paused: bool,
}

/// Builds the tool result. Color is moved into an MCP image item by `handle_request`.
pub fn result(frame: &CapturedFrame) -> Result<Value, ToolError> {
    let pixels = frame.width as usize * frame.height as usize;
    if frame.width == 0
        || frame.height == 0
        || frame.width.max(frame.height) > MAX_CAPTURE_SIDE
        || frame.rgba.len() != pixels * 4
        || frame.depth.as_ref().is_some_and(|d| d.len() != pixels)
    {
        return Err(ToolError::new(
            "capture_failed",
            "read-back buffer does not match the capture dimensions",
        ));
    }
    let png = encode_png_rgba(frame.width, frame.height, &frame.rgba);
    let depth = match &frame.depth {
        None => Value::Null,
        Some(depth) => {
            let mut bytes = Vec::with_capacity(depth.len() * 4);
            let (mut min, mut max, mut covered) = (f32::INFINITY, f32::NEG_INFINITY, 0usize);
            for &d in depth {
                bytes.extend_from_slice(&d.to_le_bytes());
                if d < 1.0 {
                    min = min.min(d);
                    max = max.max(d);
                    covered += 1;
                }
            }
            let c = frame.camera;
            json!({
                "format": "f32le",
                "layout": "row-major, top-left origin, width*height values",
                "units": "normalized device depth 0..=1 (Depth32Float)",
                "background": 1.0,
                "conversion": "distance_m = near_m + depth * (far_m - near_m), along the camera view axis (orthographic, linear)",
                "near_m": c.near_m,
                "far_m": c.far_m,
                "covered_pixels": covered,
                "min": (covered > 0).then_some(min),
                "max": (covered > 0).then_some(max),
                "data": base64(&bytes),
            })
        }
    };
    let c = frame.camera;
    Ok(json!({
        "source": "live",
        "width": frame.width,
        "height": frame.height,
        "window_size": frame.window_size,
        "physics": {
            "steps": frame.steps,
            "simulated_seconds": frame.simulated_seconds,
            "paused": frame.paused,
        },
        "camera": {
            "projection": "orthographic",
            "eye": c.eye,
            "target": c.target,
            "up": [0.0, 1.0, 0.0],
            "half_height_m": c.half_height_m,
            "near_m": c.near_m,
            "far_m": c.far_m,
        },
        "color": {
            "mime_type": "image/png",
            "layout": "RGBA8, sRGB-encoded, top-left origin",
            "data": base64(&png),
        },
        "depth": depth,
    }))
}

/// Payloads travel only in `content`, which every negotiated MCP version
/// (2024-11-05, 2025-03-26, 2025-06-18) supports: the PNG as an image item and
/// the full result, including `depth.data`, as JSON text. `structuredContent`
/// (2025-06-18 only) repeats that JSON without payloads, so nothing is duplicated.
pub(crate) fn tool_response(mut value: Value) -> Value {
    let data = value["color"]
        .as_object_mut()
        .and_then(|color| color.remove("data"))
        .unwrap_or(Value::Null);
    value["color"]["content_index"] = json!(0);
    let text = value.to_string();
    if let Some(depth) = value["depth"].as_object_mut() {
        depth.remove("data");
        depth.insert("data_in".into(), json!("content[1].text"));
    }
    json!({
        "content": [
            { "type": "image", "data": data, "mimeType": "image/png" },
            { "type": "text", "text": text }
        ],
        "structuredContent": value,
        "isError": false
    })
}

pub fn tool_definition() -> Value {
    json!({
        "name": CAPTURE_TOOL,
        "description": "Render the live window's current scene state (scene and debug lines, without the egui overlay) to a bounded offscreen target and read back sRGB color as PNG plus optional Depth32Float depth. Does not advance or mutate physics. Requires sim_pause(true) (otherwise error simulation_running) and a non-minimized window; at most 256 px on the longest side. Depth data is in the JSON of content[1].",
        "inputSchema": {
            "type": "object",
            "properties": {
                "max_side": { "type": "integer", "minimum": MIN_CAPTURE_SIDE, "maximum": MAX_CAPTURE_SIDE, "description": "Longest output side in pixels; never upscales the window. Default 256." },
                "include_depth": { "type": "boolean", "description": "Return depth as base64 little-endian f32. Default true." }
            },
            "additionalProperties": false
        }
    })
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                BASE64[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

fn crc32(chunks: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for byte in chunks.iter().flat_map(|c| c.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (!(crc & 1)).wrapping_add(1));
        }
    }
    !crc
}

pub(crate) fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

/// Lossless RGBA8 PNG with stored (uncompressed) deflate blocks; no dependencies.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row = width as usize * 4;
    let mut raw = Vec::with_capacity((row + 1) * height as usize);
    for line in rgba.chunks_exact(row) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks = raw.chunks(65_535);
    let count = blocks.len();
    for (index, block) in raw.chunks(65_535).enumerate() {
        zlib.push(u8::from(index + 1 == count));
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"sRGB", &[0]);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_crc_match_reference_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(crc32(&[b"123456789"]), 0xcbf4_3926);
        assert_eq!(crc32(&[b"IEND"]), 0xae42_6082);
    }

    #[test]
    fn png_layout_is_valid_and_lossless() {
        let rgba: Vec<u8> = (0..3 * 2 * 4).map(|i| i as u8).collect();
        let png = encode_png_rgba(3, 2, &rgba);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 12..], b"\0\0\0\0IEND\xae\x42\x60\x82");
        let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
        let len = u32::from_be_bytes(png[idat - 4..idat].try_into().unwrap()) as usize;
        let zlib = &png[idat + 4..idat + 4 + len];
        // One final stored block: header, then filter byte + row per scanline.
        assert_eq!(zlib[2], 1);
        let raw = &zlib[7..zlib.len() - 4];
        assert_eq!(raw.len(), 2 * 13);
        assert_eq!(&raw[1..13], &rgba[..12]);
        assert_eq!(&raw[14..26], &rgba[12..]);
    }

    #[test]
    fn capture_size_keeps_aspect_and_never_upscales() {
        assert_eq!(capture_size([1280, 720], 256).unwrap(), [256, 144]);
        assert_eq!(capture_size([720, 1280], 64).unwrap(), [36, 64]);
        assert_eq!(capture_size([100, 50], 256).unwrap(), [100, 50]);
        assert_eq!(capture_size([10_000, 1], 256).unwrap(), [256, 1]);
        assert_eq!(
            capture_size([0, 720], 256).unwrap_err().code,
            "window_not_visible"
        );
    }
}
