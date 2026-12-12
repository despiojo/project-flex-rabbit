//! glTF 2.0 importer for models exported from Blender.
//!
//! glTF is Y-up, right-handed and measured in metres, which matches the
//! engine's convention, so no axis conversion is applied. Only triangle
//! geometry and render attributes from the default scene are imported;
//! skins, animations and cameras are ignored.

mod base64;
mod diagnostics;

pub use diagnostics::{
    CenterOfMassKind, DEFAULT_MESH_TRIANGLE_BUDGET, DEFAULT_MODEL_TRIANGLE_BUDGET,
    DegenerateReason, DegenerateTriangle, DiagnosticsConfig, MeshDiagnostics, MeshWarning,
    ModelDiagnostics, ModelWarning, Winding,
};

use serde::Deserialize;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::Arc;

/// Maximum size of the input file and of every buffer.
pub const MAX_MODEL_BYTES: usize = 64 * 1024 * 1024;
/// Maximum vertices per [`Mesh`] after baking.
pub const MAX_VERTICES: usize = 65_536;
/// Maximum triangles per [`Mesh`].
pub const MAX_TRIANGLES: usize = 131_072;
/// Maximum width or height of a decoded texture.
pub const MAX_IMAGE_DIMENSION: u32 = 4096;
/// Maximum decoded RGBA8 bytes across all images of one model.
pub const MAX_IMAGE_BYTES: usize = 256 * 1024 * 1024;
/// Maximum image and texture declarations per model.
pub const MAX_IMAGES: usize = 32;
pub const MAX_TEXTURES: usize = 256;

// Whole-model caps so that many node instances of one large mesh cannot exhaust memory.
const MAX_MODEL_VERTICES: usize = MAX_VERTICES * 16;
const MAX_MODEL_TRIANGLES: usize = MAX_TRIANGLES * 16;
const MAX_NODE_DEPTH: usize = 64;

const GLB_MAGIC: u32 = 0x4654_6C67;
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

const FLOAT: u32 = 5126;
const BYTE: u32 = 5120;
const SHORT: u32 = 5122;
const UNSIGNED_BYTE: u32 = 5121;
const UNSIGNED_SHORT: u32 = 5123;
const UNSIGNED_INT: u32 = 5125;

fn one() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    /// Blender object (glTF node) name; falls back to the glTF mesh name, then "mesh<N>".
    pub name: String,
    /// Positions in metres, in model space (node world transforms of the default scene baked in).
    pub positions: Vec<[f32; 3]>,
    /// Counter-clockwise triangles indexing `positions`.
    pub triangles: Vec<[u32; 3]>,
    /// Renderable source primitives, retaining their material boundaries.
    pub render_primitives: Vec<RenderPrimitive>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RenderPrimitive {
    /// Indices into the owning mesh's positions.
    pub indices: Vec<u32>,
    /// World-baked, normalized normals for this primitive.
    pub normals: Vec<[f32; 3]>,
    /// TEXCOORD_0, when authored.
    pub tex_coords_0: Option<Vec<[f32; 2]>>,
    /// World-baked tangents; generated when UV0 is available.
    pub tangents: Option<Vec<[f32; 4]>>,
    pub material: Option<Material>,
    /// Textures shared by every primitive imported from the same model.
    pub textures: Arc<[Texture]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Decoded RGBA8, in the encoded color space. Usage determines sRGB or linear sampling.
    pub rgba8: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub image: Arc<Image>,
    pub sampler: Sampler,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WrapMode {
    ClampToEdge,
    MirroredRepeat,
    Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterMode {
    Nearest,
    Linear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sampler {
    pub wrap_s: WrapMode,
    pub wrap_t: WrapMode,
    pub mag_filter: FilterMode,
    pub min_filter: FilterMode,
    pub mipmap_filter: FilterMode,
    pub use_mipmaps: bool,
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            wrap_s: WrapMode::Repeat,
            wrap_t: WrapMode::Repeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: FilterMode::Linear,
            use_mipmaps: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub base_color_factor: [f32; 4],
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    pub emissive_factor: [f32; 3],
    pub base_color_texture: Option<TextureReference>,
    pub metallic_roughness_texture: Option<TextureReference>,
    pub normal_texture: Option<NormalTextureReference>,
    pub occlusion_texture: Option<OcclusionTextureReference>,
    pub emissive_texture: Option<TextureReference>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureReference {
    pub index: usize,
    pub tex_coord: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormalTextureReference {
    pub index: usize,
    pub tex_coord: u32,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OcclusionTextureReference {
    pub index: usize,
    pub tex_coord: u32,
    pub strength: f32,
}

impl Mesh {
    /// Axis-aligned bounds (min, max). None if empty.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        Some(
            self.positions
                .iter()
                .fold((first, first), |(mut min, mut max), p| {
                    for axis in 0..3 {
                        min[axis] = min[axis].min(p[axis]);
                        max[axis] = max[axis].max(p[axis]);
                    }
                    (min, max)
                }),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Model {
    /// One entry per node instance with a mesh in the default scene, in depth-first scene order.
    /// All primitives of a node's mesh are merged into that one Mesh.
    pub meshes: Vec<Mesh>,
}

impl Model {
    /// First mesh whose name matches exactly.
    pub fn mesh(&self, name: &str) -> Option<&Mesh> {
        self.meshes.iter().find(|mesh| mesh.name == name)
    }

    /// All meshes merged into one (indices offset), named `name`. Errors with LimitExceeded if over limits.
    pub fn merged(&self, name: &str) -> Result<Mesh, ModelError> {
        let vertices: usize = self.meshes.iter().map(|m| m.positions.len()).sum();
        let triangles: usize = self.meshes.iter().map(|m| m.triangles.len()).sum();
        if vertices > MAX_VERTICES {
            return Err(ModelError::LimitExceeded(format!(
                "merged mesh has {vertices} vertices (max {MAX_VERTICES})"
            )));
        }
        if triangles > MAX_TRIANGLES {
            return Err(ModelError::LimitExceeded(format!(
                "merged mesh has {triangles} triangles (max {MAX_TRIANGLES})"
            )));
        }
        let mut merged = Mesh {
            name: name.to_owned(),
            positions: Vec::with_capacity(vertices),
            triangles: Vec::with_capacity(triangles),
            render_primitives: Vec::new(),
        };
        for mesh in &self.meshes {
            let base = merged.positions.len() as u32;
            merged.positions.extend_from_slice(&mesh.positions);
            merged
                .triangles
                .extend(mesh.triangles.iter().map(|t| t.map(|i| i + base)));
            merged
                .render_primitives
                .extend(mesh.render_primitives.iter().cloned().map(|mut primitive| {
                    for index in &mut primitive.indices {
                        *index += base;
                    }
                    primitive
                }));
        }
        Ok(merged)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelError {
    /// Input or buffer exceeds [`MAX_MODEL_BYTES`].
    TooLarge,
    /// Bad GLB magic, version or chunk layout.
    InvalidGlb(String),
    /// The JSON document could not be parsed.
    InvalidJson(String),
    /// `asset.version` major is not 2.
    UnsupportedVersion(String),
    /// A valid glTF feature this importer does not handle.
    Unsupported(String),
    /// Out-of-range references, bad offsets, non-finite data or cyclic nodes.
    InvalidData(String),
    /// An external buffer could not be loaded or a `data:` URI is malformed.
    Buffer(String),
    /// A declared image could not be loaded or decoded.
    Image(String),
    /// A mesh exceeds [`MAX_VERTICES`] or [`MAX_TRIANGLES`].
    LimitExceeded(String),
    /// The default scene has no node with a mesh.
    NoMeshes,
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "model data exceeds {MAX_MODEL_BYTES} bytes"),
            Self::InvalidGlb(msg) => write!(f, "invalid GLB container: {msg}"),
            Self::InvalidJson(msg) => write!(f, "invalid glTF JSON: {msg}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported glTF version {version} (expected 2.x)")
            }
            Self::Unsupported(msg) => write!(f, "unsupported glTF feature: {msg}"),
            Self::InvalidData(msg) => write!(f, "invalid glTF data: {msg}"),
            Self::Buffer(msg) => write!(f, "buffer error: {msg}"),
            Self::Image(msg) => write!(f, "image error: {msg}"),
            Self::LimitExceeded(msg) => write!(f, "limit exceeded: {msg}"),
            Self::NoMeshes => write!(f, "the default scene contains no meshes"),
        }
    }
}

impl std::error::Error for ModelError {}

/// Parses `.glb` (detected by the "glTF" magic) or `.gltf` JSON bytes.
/// `load_uri` resolves relative external buffer and image URIs (not `data:`); it receives the percent-decoded uri string.
/// Absolute paths, drive letters, `..` segments and non-`data:` schemes are rejected before calling it.
pub fn parse(
    bytes: &[u8],
    load_uri: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Model, ModelError> {
    if bytes.len() > MAX_MODEL_BYTES {
        return Err(ModelError::TooLarge);
    }
    let (json, bin) = if bytes.starts_with(b"glTF") {
        split_glb(bytes)?
    } else {
        (bytes, None)
    };
    let json = json.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(json);
    let end = json
        .iter()
        .rposition(|&b| b != 0 && b != b' ')
        .map_or(0, |i| i + 1);
    let root: Root =
        serde_json::from_slice(&json[..end]).map_err(|e| ModelError::InvalidJson(e.to_string()))?;
    check_version(&root.asset.version)?;
    check_required_extensions(&root.extensions_required)?;
    let buffers = load_buffers(&root.buffers, bin, load_uri)?;
    let images = load_images(&root.images, &root.buffer_views, &buffers, load_uri)?;
    let textures = load_textures(&root.textures, &root.samplers, &images)?;
    Builder {
        root: &root,
        buffers: &buffers,
        textures,
        total_vertices: 0,
        total_triangles: 0,
    }
    .build()
}

/// Reads a file (bounded to MAX_MODEL_BYTES+1 to detect excess), resolving external buffers and images relative to its directory.
pub fn load_file(path: &Path) -> Result<Model, ModelError> {
    let bytes =
        read_bounded(path).map_err(|e| ModelError::Buffer(format!("{}: {e}", path.display())))?;
    let dir = path.parent().unwrap_or(Path::new(""));
    parse(&bytes, &mut |uri| {
        let file = dir.join(uri);
        read_bounded(&file).map_err(|e| format!("{}: {e}", file.display()))
    })
}

fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_MODEL_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Root {
    asset: Asset,
    #[serde(default)]
    extensions_required: Vec<String>,
    scene: Option<usize>,
    scenes: Option<Vec<Scene>>,
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    meshes: Vec<GltfMesh>,
    #[serde(default)]
    materials: Vec<GltfMaterial>,
    #[serde(default)]
    textures: Vec<GltfTexture>,
    #[serde(default)]
    images: Vec<GltfImage>,
    #[serde(default)]
    samplers: Vec<GltfSampler>,
    #[serde(default)]
    accessors: Vec<Accessor>,
    #[serde(default)]
    buffer_views: Vec<BufferView>,
    #[serde(default)]
    buffers: Vec<Buffer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asset {
    version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scene {
    #[serde(default)]
    nodes: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    name: Option<String>,
    #[serde(default)]
    children: Vec<usize>,
    mesh: Option<usize>,
    matrix: Option<[f64; 16]>,
    translation: Option<[f64; 3]>,
    rotation: Option<[f64; 4]>,
    scale: Option<[f64; 3]>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfMesh {
    name: Option<String>,
    #[serde(default)]
    primitives: Vec<Primitive>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Primitive {
    #[serde(default)]
    attributes: BTreeMap<String, usize>,
    indices: Option<usize>,
    material: Option<usize>,
    mode: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct GltfMaterial {
    pbr_metallic_roughness: Option<PbrMetallicRoughness>,
    #[serde(default)]
    emissive_factor: Option<[f32; 3]>,
    alpha_mode: Option<String>,
    normal_texture: Option<GltfNormalTexture>,
    occlusion_texture: Option<GltfOcclusionTexture>,
    emissive_texture: Option<GltfTextureInfo>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PbrMetallicRoughness {
    base_color_factor: Option<[f32; 4]>,
    metallic_factor: Option<f32>,
    roughness_factor: Option<f32>,
    base_color_texture: Option<GltfTextureInfo>,
    metallic_roughness_texture: Option<GltfTextureInfo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfTextureInfo {
    index: usize,
    #[serde(default)]
    tex_coord: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfNormalTexture {
    index: usize,
    #[serde(default)]
    tex_coord: u32,
    #[serde(default = "one")]
    scale: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfOcclusionTexture {
    index: usize,
    #[serde(default)]
    tex_coord: u32,
    #[serde(default = "one")]
    strength: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfTexture {
    source: Option<usize>,
    sampler: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GltfImage {
    uri: Option<String>,
    buffer_view: Option<usize>,
    mime_type: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct GltfSampler {
    mag_filter: Option<u32>,
    min_filter: Option<u32>,
    wrap_s: Option<u32>,
    wrap_t: Option<u32>,
}

#[derive(Clone, Copy)]
enum AttributeEncoding {
    FloatOrNormalizedSigned,
    FloatOrNormalizedUnsigned,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: Option<usize>,
    #[serde(default)]
    byte_offset: u64,
    component_type: u32,
    #[serde(default)]
    normalized: bool,
    count: usize,
    #[serde(rename = "type")]
    kind: String,
    sparse: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BufferView {
    buffer: usize,
    #[serde(default)]
    byte_offset: u64,
    byte_length: u64,
    byte_stride: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Buffer {
    uri: Option<String>,
    byte_length: u64,
}

fn invalid(msg: impl Into<String>) -> ModelError {
    ModelError::InvalidData(msg.into())
}

fn to_usize(value: u64, what: &str) -> Result<usize, ModelError> {
    usize::try_from(value).map_err(|_| invalid(format!("{what} {value} is too large")))
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn split_glb(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>), ModelError> {
    let glb = |msg: &str| ModelError::InvalidGlb(msg.to_owned());
    if bytes.len() < 12 {
        return Err(glb("truncated header"));
    }
    if read_u32(bytes, 0) != GLB_MAGIC {
        return Err(glb("bad magic"));
    }
    let version = read_u32(bytes, 4);
    if version != 2 {
        return Err(ModelError::InvalidGlb(format!(
            "unsupported container version {version}"
        )));
    }
    let length = read_u32(bytes, 8) as usize;
    if length < 12 || length > bytes.len() {
        return Err(ModelError::InvalidGlb(format!(
            "declared length {length} does not match {} available bytes",
            bytes.len()
        )));
    }
    let bytes = &bytes[..length];
    let mut offset = 12;
    let mut index = 0;
    let mut json = None;
    let mut bin = None;
    while offset < length {
        if length - offset < 8 {
            return Err(glb("truncated chunk header"));
        }
        let chunk_length = read_u32(bytes, offset) as usize;
        let chunk_type = read_u32(bytes, offset + 4);
        let start = offset + 8;
        let end = start
            .checked_add(chunk_length)
            .filter(|&end| end <= length)
            .ok_or_else(|| glb("chunk extends past the end of the file"))?;
        if !chunk_length.is_multiple_of(4) {
            return Err(glb("chunk length is not padded to 4 bytes"));
        }
        let data = &bytes[start..end];
        match (index, chunk_type) {
            (0, CHUNK_JSON) => json = Some(data),
            (0, _) => return Err(glb("first chunk is not JSON")),
            (1, CHUNK_BIN) => bin = Some(data),
            (_, CHUNK_JSON | CHUNK_BIN) => return Err(glb("unexpected JSON or BIN chunk")),
            _ => {}
        }
        offset = end;
        index += 1;
    }
    Ok((json.ok_or_else(|| glb("missing JSON chunk"))?, bin))
}

fn check_version(version: &str) -> Result<(), ModelError> {
    if version.split('.').next() == Some("2") {
        Ok(())
    } else {
        Err(ModelError::UnsupportedVersion(version.to_owned()))
    }
}

fn check_required_extensions(required: &[String]) -> Result<(), ModelError> {
    if required.is_empty() {
        Ok(())
    } else {
        Err(ModelError::Unsupported(format!(
            "required extensions {}",
            required.join(", ")
        )))
    }
}

fn load_buffers<'a>(
    buffers: &[Buffer],
    bin: Option<&'a [u8]>,
    load_uri: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<Cow<'a, [u8]>>, ModelError> {
    let mut loaded = Vec::with_capacity(buffers.len());
    for (index, buffer) in buffers.iter().enumerate() {
        let data: Cow<[u8]> = match buffer.uri.as_deref() {
            None => match bin {
                Some(bin) if index == 0 => Cow::Borrowed(bin),
                _ => {
                    return Err(invalid(format!(
                        "buffer {index} has no uri and no BIN chunk"
                    )));
                }
            },
            Some(uri)
                if uri
                    .get(..5)
                    .is_some_and(|s| s.eq_ignore_ascii_case("data:")) =>
            {
                Cow::Owned(decode_data_uri(&uri[5..])?)
            }
            Some(uri) => {
                let path = resolve_relative_uri(uri)?;
                Cow::Owned(load_uri(&path).map_err(ModelError::Buffer)?)
            }
        };
        if data.len() > MAX_MODEL_BYTES {
            return Err(ModelError::TooLarge);
        }
        let byte_length = to_usize(buffer.byte_length, "buffer byteLength")?;
        if byte_length > data.len() {
            return Err(invalid(format!(
                "buffer {index} declares {byte_length} bytes but has {}",
                data.len()
            )));
        }
        loaded.push(match data {
            Cow::Borrowed(data) => Cow::Borrowed(&data[..byte_length]),
            Cow::Owned(mut data) => {
                data.truncate(byte_length);
                Cow::Owned(data)
            }
        });
    }
    Ok(loaded)
}

fn image_format(mime: &str) -> Result<image::ImageFormat, ModelError> {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => Ok(image::ImageFormat::Png),
        "image/jpeg" => Ok(image::ImageFormat::Jpeg),
        _ => Err(ModelError::Unsupported(format!("image MIME type '{mime}'"))),
    }
}

fn load_images(
    images: &[GltfImage],
    views: &[BufferView],
    buffers: &[Cow<'_, [u8]>],
    load_uri: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<Arc<Image>>, ModelError> {
    if images.len() > MAX_IMAGES {
        return Err(ModelError::LimitExceeded(format!(
            "model has more than {MAX_IMAGES} images"
        )));
    }
    let mut total_bytes = 0_usize;
    let mut result = Vec::with_capacity(images.len());
    for (index, image) in images.iter().enumerate() {
        let declared_format = image.mime_type.as_deref().map(image_format).transpose()?;
        let (encoded, format) = match (&image.uri, image.buffer_view) {
            (Some(uri), None)
                if uri
                    .get(..5)
                    .is_some_and(|s| s.eq_ignore_ascii_case("data:")) =>
            {
                let (header, payload) = uri[5..].split_once(',').ok_or_else(|| {
                    ModelError::Image(format!("image {index}: data URI has no comma"))
                })?;
                let header = header.to_ascii_lowercase();
                let mime = header.strip_suffix(";base64").ok_or_else(|| {
                    ModelError::Image(format!("image {index}: data URI is not base64"))
                })?;
                let format = image_format(mime)?;
                if declared_format.is_some_and(|declared| declared != format) {
                    return Err(ModelError::Image(format!(
                        "image {index}: conflicting MIME types"
                    )));
                }
                let bytes = base64::decode(payload.as_bytes())
                    .map_err(|error| ModelError::Image(format!("image {index}: {error}")))?;
                (Cow::Owned(bytes), Some(format))
            }
            (Some(uri), None) => {
                let path = resolve_relative_uri(uri)?;
                let bytes = load_uri(&path).map_err(|error| {
                    ModelError::Image(format!("image {index} '{path}': {error}"))
                })?;
                (Cow::Owned(bytes), declared_format)
            }
            (None, Some(view_index)) => {
                let format = declared_format.ok_or_else(|| {
                    ModelError::Image(format!("image {index}: bufferView requires mimeType"))
                })?;
                let view = views.get(view_index).ok_or_else(|| {
                    invalid(format!(
                        "image {index}: bufferView {view_index} out of range"
                    ))
                })?;
                if view.byte_stride.is_some() {
                    return Err(invalid(format!("image {index}: bufferView has byteStride")));
                }
                let buffer = buffers.get(view.buffer).ok_or_else(|| {
                    invalid(format!(
                        "image {index}: buffer {} out of range",
                        view.buffer
                    ))
                })?;
                let start = to_usize(view.byte_offset, "image byteOffset")?;
                let length = to_usize(view.byte_length, "image byteLength")?;
                let end = start
                    .checked_add(length)
                    .ok_or_else(|| invalid(format!("image {index}: bufferView length overflow")))?;
                let bytes = buffer
                    .get(start..end)
                    .ok_or_else(|| invalid(format!("image {index}: bufferView exceeds buffer")))?;
                (Cow::Borrowed(bytes), Some(format))
            }
            _ => {
                return Err(invalid(format!(
                    "image {index}: specify exactly one of uri or bufferView"
                )));
            }
        };
        if encoded.len() > MAX_MODEL_BYTES {
            return Err(ModelError::TooLarge);
        }
        let detected = image::guess_format(&encoded)
            .map_err(|error| ModelError::Image(format!("image {index}: {error}")))?;
        if !matches!(detected, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
            return Err(ModelError::Unsupported(format!(
                "image {index}: format {detected:?}"
            )));
        }
        if format.is_some_and(|format| format != detected) {
            return Err(ModelError::Image(format!(
                "image {index}: declared MIME type does not match image data"
            )));
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
        limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
        limits.max_alloc = Some(128 * 1024 * 1024);
        let mut dimensions = image::ImageReader::with_format(Cursor::new(&encoded), detected);
        dimensions.limits(limits.clone());
        let (width, height) = dimensions
            .into_dimensions()
            .map_err(|error| ModelError::Image(format!("image {index}: {error}")))?;
        if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION
        {
            return Err(ModelError::LimitExceeded(format!(
                "image {index}: dimensions {width}x{height} exceed {MAX_IMAGE_DIMENSION}"
            )));
        }
        let decoded_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| {
                ModelError::LimitExceeded(format!("image {index}: dimensions overflow"))
            })?;
        total_bytes = total_bytes
            .checked_add(decoded_bytes)
            .filter(|&bytes| bytes <= MAX_IMAGE_BYTES)
            .ok_or_else(|| {
                ModelError::LimitExceeded(format!(
                    "model images exceed {MAX_IMAGE_BYTES} decoded bytes"
                ))
            })?;
        let mut reader = image::ImageReader::with_format(Cursor::new(&encoded), detected);
        reader.limits(limits);
        let pixels = reader
            .decode()
            .map_err(|error| ModelError::Image(format!("image {index}: {error}")))?
            .into_rgba8()
            .into_raw();
        result.push(Arc::new(Image {
            width,
            height,
            rgba8: pixels,
        }));
    }
    Ok(result)
}

fn load_textures(
    textures: &[GltfTexture],
    samplers: &[GltfSampler],
    images: &[Arc<Image>],
) -> Result<Arc<[Texture]>, ModelError> {
    if textures.len() > MAX_TEXTURES || samplers.len() > MAX_TEXTURES {
        return Err(ModelError::LimitExceeded(format!(
            "model has more than {MAX_TEXTURES} textures or samplers"
        )));
    }
    let decode_wrap = |value| match value {
        33071 => Ok(WrapMode::ClampToEdge),
        33648 => Ok(WrapMode::MirroredRepeat),
        10497 => Ok(WrapMode::Repeat),
        _ => Err(ModelError::Unsupported(format!(
            "sampler wrap mode {value}"
        ))),
    };
    let decode_mag = |value| match value {
        9728 => Ok(FilterMode::Nearest),
        9729 => Ok(FilterMode::Linear),
        _ => Err(ModelError::Unsupported(format!(
            "sampler magnification filter {value}"
        ))),
    };
    let decode_min = |value| match value {
        9728 => Ok((FilterMode::Nearest, FilterMode::Nearest, false)),
        9729 => Ok((FilterMode::Linear, FilterMode::Nearest, false)),
        9984 => Ok((FilterMode::Nearest, FilterMode::Nearest, true)),
        9985 => Ok((FilterMode::Linear, FilterMode::Nearest, true)),
        9986 => Ok((FilterMode::Nearest, FilterMode::Linear, true)),
        9987 => Ok((FilterMode::Linear, FilterMode::Linear, true)),
        _ => Err(ModelError::Unsupported(format!(
            "sampler minification filter {value}"
        ))),
    };
    let decoded_samplers = samplers
        .iter()
        .map(|sampler| {
            let (min_filter, mipmap_filter, use_mipmaps) =
                decode_min(sampler.min_filter.unwrap_or(9987))?;
            Ok(Sampler {
                wrap_s: decode_wrap(sampler.wrap_s.unwrap_or(10497))?,
                wrap_t: decode_wrap(sampler.wrap_t.unwrap_or(10497))?,
                mag_filter: decode_mag(sampler.mag_filter.unwrap_or(9729))?,
                min_filter,
                mipmap_filter,
                use_mipmaps,
            })
        })
        .collect::<Result<Vec<_>, ModelError>>()?;
    let mut result = Vec::with_capacity(textures.len());
    for (index, texture) in textures.iter().enumerate() {
        let source = texture.source.ok_or_else(|| {
            ModelError::Unsupported(format!("texture {index}: missing image source"))
        })?;
        let image = images
            .get(source)
            .ok_or_else(|| invalid(format!("texture {index} image source out of range")))?;
        let sampler = match texture.sampler {
            Some(sampler) => *decoded_samplers.get(sampler).ok_or_else(|| {
                invalid(format!("texture {index}: sampler {sampler} out of range"))
            })?,
            None => Sampler::default(),
        };
        result.push(Texture {
            image: Arc::clone(image),
            sampler,
        });
    }
    Ok(result.into())
}

fn decode_data_uri(rest: &str) -> Result<Vec<u8>, ModelError> {
    let (header, payload) = rest
        .split_once(',')
        .ok_or_else(|| ModelError::Buffer("data uri without ','".to_owned()))?;
    let lower = header.to_ascii_lowercase();
    let mime = lower
        .strip_suffix(";base64")
        .ok_or_else(|| ModelError::Buffer("data uri is not base64".to_owned()))?;
    if !matches!(mime, "application/octet-stream" | "application/gltf-buffer") {
        return Err(ModelError::Buffer(format!(
            "unsupported data uri type '{mime}'"
        )));
    }
    base64::decode(payload.as_bytes()).map_err(ModelError::Buffer)
}

fn resolve_relative_uri(uri: &str) -> Result<String, ModelError> {
    let reject = |why: &str| Err(ModelError::Buffer(format!("rejected uri '{uri}': {why}")));
    let decoded = percent_decode(uri)?;
    if decoded.is_empty() {
        return reject("empty");
    }
    if decoded.contains(':') {
        return reject("schemes and drive letters are not allowed");
    }
    if decoded.starts_with(['/', '\\']) {
        return reject("absolute paths are not allowed");
    }
    if decoded.contains('\0') {
        return reject("contains NUL");
    }
    if decoded.split(['/', '\\']).any(|segment| segment == "..") {
        return reject("'..' segments are not allowed");
    }
    Ok(decoded)
}

fn percent_decode(uri: &str) -> Result<String, ModelError> {
    let bad = || ModelError::Buffer(format!("malformed percent-encoding in uri '{uri}'"));
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3).ok_or_else(bad)?;
            let hex = std::str::from_utf8(hex).map_err(|_| bad())?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| bad())?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| bad())
}

type Mat4 = [f64; 16];

const IDENTITY: Mat4 = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

fn determinant3(m: &Mat4) -> f64 {
    m[0] * (m[5] * m[10] - m[9] * m[6]) - m[4] * (m[1] * m[10] - m[9] * m[2])
        + m[8] * (m[1] * m[6] - m[5] * m[2])
}

fn transform_direction(m: &Mat4, v: [f32; 3]) -> [f32; 3] {
    [
        (m[0] * f64::from(v[0]) + m[4] * f64::from(v[1]) + m[8] * f64::from(v[2])) as f32,
        (m[1] * f64::from(v[0]) + m[5] * f64::from(v[1]) + m[9] * f64::from(v[2])) as f32,
        (m[2] * f64::from(v[0]) + m[6] * f64::from(v[1]) + m[10] * f64::from(v[2])) as f32,
    ]
}

fn transform_normal(m: &Mat4, normal: [f32; 3]) -> Option<[f32; 3]> {
    let det = determinant3(m);
    if !det.is_finite() || det.abs() <= f64::EPSILON {
        return None;
    }
    let [x, y, z] = normal.map(f64::from);
    let transformed = [
        ((m[5] * m[10] - m[9] * m[6]) * x
            + (m[9] * m[2] - m[1] * m[10]) * y
            + (m[1] * m[6] - m[5] * m[2]) * z)
            / det,
        ((m[8] * m[6] - m[4] * m[10]) * x
            + (m[0] * m[10] - m[8] * m[2]) * y
            + (m[4] * m[2] - m[0] * m[6]) * z)
            / det,
        ((m[4] * m[9] - m[8] * m[5]) * x
            + (m[8] * m[1] - m[0] * m[9]) * y
            + (m[0] * m[5] - m[4] * m[1]) * z)
            / det,
    ]
    .map(|component| component as f32);
    normalize3(transformed)
}

fn generate_normals(positions: &[[f32; 3]], triangles: &[[u32; 3]], base: usize) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0; 3]; positions.len() - base];
    for triangle in triangles {
        let [a, b, c] = triangle.map(|index| positions[index as usize]);
        let normal = cross3(sub3(b, a), sub3(c, a));
        for index in triangle {
            let local = *index as usize - base;
            normals[local] = add3(normals[local], normal);
        }
    }
    normals
        .into_iter()
        .map(|normal| normalize3(normal).unwrap_or([0.0, 1.0, 0.0]))
        .collect()
}

fn generate_tangents(
    positions: &[[f32; 3]],
    triangles: &[[u32; 3]],
    base: usize,
    tex_coords: &[[f32; 2]],
    normals: &[[f32; 3]],
) -> Vec<[f32; 4]> {
    let mut tangents = vec![[0.0; 3]; tex_coords.len()];
    let mut bitangents = vec![[0.0; 3]; tex_coords.len()];
    for triangle in triangles {
        let local = triangle.map(|index| index as usize - base);
        let [a, b, c] = triangle.map(|index| positions[index as usize]);
        let edge1 = sub3(b, a);
        let edge2 = sub3(c, a);
        let uv1 = [
            tex_coords[local[1]][0] - tex_coords[local[0]][0],
            tex_coords[local[1]][1] - tex_coords[local[0]][1],
        ];
        let uv2 = [
            tex_coords[local[2]][0] - tex_coords[local[0]][0],
            tex_coords[local[2]][1] - tex_coords[local[0]][1],
        ];
        let determinant = uv1[0] * uv2[1] - uv1[1] * uv2[0];
        if determinant.abs() <= f32::EPSILON {
            continue;
        }
        let reciprocal = determinant.recip();
        let tangent = scale3(
            sub3(scale3(edge1, uv2[1]), scale3(edge2, uv1[1])),
            reciprocal,
        );
        let bitangent = scale3(
            sub3(scale3(edge2, uv1[0]), scale3(edge1, uv2[0])),
            reciprocal,
        );
        for index in local {
            tangents[index] = add3(tangents[index], tangent);
            bitangents[index] = add3(bitangents[index], bitangent);
        }
    }
    tangents
        .into_iter()
        .zip(bitangents)
        .zip(normals)
        .map(|((tangent, bitangent), normal)| {
            let tangent = sub3(tangent, scale3(*normal, dot3(*normal, tangent)));
            let tangent = normalize3(tangent).unwrap_or_else(|| {
                let axis = if normal[0].abs() < 0.9 {
                    [1.0, 0.0, 0.0]
                } else {
                    [0.0, 1.0, 0.0]
                };
                normalize3(sub3(axis, scale3(*normal, dot3(*normal, axis))))
                    .unwrap_or([1.0, 0.0, 0.0])
            });
            let handedness = if dot3(cross3(*normal, tangent), bitangent) < 0.0 {
                -1.0
            } else {
                1.0
            };
            [tangent[0], tangent[1], tangent[2], handedness]
        })
        .collect()
}

fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(v: [f32; 3], scale: f32) -> [f32; 3] {
    [v[0] * scale, v[1] * scale, v[2] * scale]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize3(v: [f32; 3]) -> Option<[f32; 3]> {
    let length = dot3(v, v).sqrt();
    (length.is_finite() && length > f32::EPSILON).then(|| scale3(v, length.recip()))
}

fn local_matrix(node: &Node, index: usize) -> Result<Mat4, ModelError> {
    let non_finite = || invalid(format!("node {index} has a non-finite transform"));
    if let Some(matrix) = node.matrix {
        if matrix.iter().any(|v| !v.is_finite()) {
            return Err(non_finite());
        }
        return Ok(matrix);
    }
    let [tx, ty, tz] = node.translation.unwrap_or([0.0; 3]);
    let [sx, sy, sz] = node.scale.unwrap_or([1.0; 3]);
    let [x, y, z, w] = node.rotation.unwrap_or([0.0, 0.0, 0.0, 1.0]);
    if [tx, ty, tz, sx, sy, sz, x, y, z, w]
        .iter()
        .any(|v| !v.is_finite())
    {
        return Err(non_finite());
    }
    let norm = (x * x + y * y + z * z + w * w).sqrt();
    if norm == 0.0 || !norm.is_finite() {
        return Err(invalid(format!(
            "node {index} has a zero rotation quaternion"
        )));
    }
    let (x, y, z, w) = (x / norm, y / norm, z / norm, w / norm);
    Ok([
        (1.0 - 2.0 * (y * y + z * z)) * sx,
        2.0 * (x * y + z * w) * sx,
        2.0 * (x * z - y * w) * sx,
        0.0,
        2.0 * (x * y - z * w) * sy,
        (1.0 - 2.0 * (x * x + z * z)) * sy,
        2.0 * (y * z + x * w) * sy,
        0.0,
        2.0 * (x * z + y * w) * sz,
        2.0 * (y * z - x * w) * sz,
        (1.0 - 2.0 * (x * x + y * y)) * sz,
        0.0,
        tx,
        ty,
        tz,
        1.0,
    ])
}

/// Accessor data: `None` means the accessor has no bufferView and is zero-filled.
struct View<'a> {
    data: Option<&'a [u8]>,
    stride: usize,
}

impl View<'_> {
    fn element(&self, index: usize, size: usize) -> &[u8] {
        const ZEROS: [u8; 16] = [0; 16];
        match self.data {
            Some(data) => &data[index * self.stride..index * self.stride + size],
            None => &ZEROS[..size],
        }
    }
}

struct Builder<'a> {
    root: &'a Root,
    buffers: &'a [Cow<'a, [u8]>],
    textures: Arc<[Texture]>,
    total_vertices: usize,
    total_triangles: usize,
}

impl Builder<'_> {
    fn build(mut self) -> Result<Model, ModelError> {
        let roots = self.scene_roots()?;
        let mut visited = vec![false; self.root.nodes.len()];
        let mut meshes = Vec::new();
        for root in roots {
            self.visit(root, &IDENTITY, 1, &mut visited, &mut meshes)?;
        }
        if meshes.is_empty() {
            return Err(ModelError::NoMeshes);
        }
        Ok(Model { meshes })
    }

    fn scene_roots(&self) -> Result<Vec<usize>, ModelError> {
        match (&self.root.scenes, self.root.scene) {
            (Some(scenes), scene) if !scenes.is_empty() => {
                let index = scene.unwrap_or(0);
                scenes
                    .get(index)
                    .map(|scene| scene.nodes.clone())
                    .ok_or_else(|| invalid(format!("scene {index} out of range")))
            }
            (_, Some(index)) => Err(invalid(format!("scene {index} out of range"))),
            _ => {
                let mut is_child = vec![false; self.root.nodes.len()];
                for node in &self.root.nodes {
                    for &child in &node.children {
                        *is_child
                            .get_mut(child)
                            .ok_or_else(|| invalid(format!("child node {child} out of range")))? =
                            true;
                    }
                }
                Ok((0..is_child.len()).filter(|&i| !is_child[i]).collect())
            }
        }
    }

    fn visit(
        &mut self,
        index: usize,
        parent: &Mat4,
        depth: usize,
        visited: &mut [bool],
        out: &mut Vec<Mesh>,
    ) -> Result<(), ModelError> {
        if depth > MAX_NODE_DEPTH {
            return Err(invalid(format!(
                "node hierarchy deeper than {MAX_NODE_DEPTH}"
            )));
        }
        let node = self
            .root
            .nodes
            .get(index)
            .ok_or_else(|| invalid(format!("node {index} out of range")))?;
        if std::mem::replace(&mut visited[index], true) {
            return Err(invalid(format!(
                "node {index} is reachable more than once (cycle or shared node)"
            )));
        }
        let world = mul(parent, &local_matrix(node, index)?);
        if let Some(mesh) = node.mesh {
            let baked = self.bake_mesh(node, mesh, &world, out.len())?;
            out.push(baked);
        }
        for &child in &node.children {
            self.visit(child, &world, depth + 1, visited, out)?;
        }
        Ok(())
    }

    fn accessor(&self, index: usize) -> Result<&Accessor, ModelError> {
        let accessor = self
            .root
            .accessors
            .get(index)
            .ok_or_else(|| invalid(format!("accessor {index} out of range")))?;
        if accessor.sparse.is_some() {
            return Err(ModelError::Unsupported(format!("sparse accessor {index}")));
        }
        Ok(accessor)
    }

    fn bake_mesh(
        &mut self,
        node: &Node,
        mesh_index: usize,
        world: &Mat4,
        out_index: usize,
    ) -> Result<Mesh, ModelError> {
        let gltf_mesh = self
            .root
            .meshes
            .get(mesh_index)
            .ok_or_else(|| invalid(format!("mesh {mesh_index} out of range")))?;
        let name = [&node.name, &gltf_mesh.name]
            .into_iter()
            .flatten()
            .find(|name| !name.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("mesh{out_index}"));
        let flip = determinant3(world) < 0.0;
        let mut mesh = Mesh {
            name,
            positions: Vec::new(),
            triangles: Vec::new(),
            render_primitives: Vec::new(),
        };
        for (primitive_index, primitive) in gltf_mesh.primitives.iter().enumerate() {
            let context = format!("mesh {mesh_index} primitive {primitive_index}");
            let mode = primitive.mode.unwrap_or(4);
            if !matches!(mode, 4..=6) {
                return Err(ModelError::Unsupported(format!(
                    "{context}: primitive mode {mode} is not triangles"
                )));
            }
            let position = *primitive
                .attributes
                .get("POSITION")
                .ok_or_else(|| invalid(format!("{context}: missing POSITION")))?;
            let base = mesh.positions.len();
            self.read_positions(position, world, &mut mesh.positions)?;
            let vertex_count = mesh.positions.len() - base;

            let index_count = match primitive.indices {
                Some(accessor) => self.accessor(accessor)?.count,
                None => vertex_count,
            };
            let triangle_count = if mode == 4 {
                if !index_count.is_multiple_of(3) {
                    return Err(invalid(format!(
                        "{context}: {index_count} indices is not a multiple of 3"
                    )));
                }
                index_count / 3
            } else {
                index_count.saturating_sub(2)
            };
            self.check_triangle_limits(mesh.triangles.len(), triangle_count)?;
            let indices: Vec<u32> = match primitive.indices {
                Some(accessor) => self.read_indices(accessor, vertex_count)?,
                None => (0..vertex_count as u32).collect(),
            };
            let base = base as u32;
            let triangle = |a: usize, b: usize, c: usize| {
                let t = [indices[a] + base, indices[b] + base, indices[c] + base];
                if flip { [t[0], t[2], t[1]] } else { t }
            };
            let primitive_triangles: Vec<[u32; 3]> = (0..triangle_count)
                .map(|i| match mode {
                    4 => triangle(3 * i, 3 * i + 1, 3 * i + 2),
                    5 if i.is_multiple_of(2) => triangle(i, i + 1, i + 2),
                    5 => triangle(i, i + 2, i + 1),
                    _ => triangle(i + 1, i + 2, 0),
                })
                .collect();
            mesh.triangles.extend_from_slice(&primitive_triangles);

            let normals = match primitive.attributes.get("NORMAL") {
                Some(&accessor) => self.read_normals(accessor, vertex_count, world)?,
                None => generate_normals(&mesh.positions, &primitive_triangles, base as usize),
            };
            let tex_coords_0 = primitive
                .attributes
                .get("TEXCOORD_0")
                .map(|&accessor| self.read_vec2(accessor, vertex_count))
                .transpose()?;
            let tangents = match primitive.attributes.get("TANGENT") {
                Some(&accessor) => {
                    Some(self.read_tangents(accessor, vertex_count, world, flip, &normals)?)
                }
                None => tex_coords_0.as_ref().map(|uv| {
                    generate_tangents(
                        &mesh.positions,
                        &primitive_triangles,
                        base as usize,
                        uv,
                        &normals,
                    )
                }),
            };
            let material = primitive
                .material
                .map(|index| self.material(index, &context))
                .transpose()?;
            if let Some(material) = &material {
                let coords = [
                    material.base_color_texture.map(|texture| texture.tex_coord),
                    material
                        .metallic_roughness_texture
                        .map(|texture| texture.tex_coord),
                    material.normal_texture.map(|texture| texture.tex_coord),
                    material.occlusion_texture.map(|texture| texture.tex_coord),
                    material.emissive_texture.map(|texture| texture.tex_coord),
                ];
                if coords.iter().flatten().any(|&coord| coord != 0) {
                    return Err(ModelError::Unsupported(format!(
                        "{context}: only TEXCOORD_0 is supported"
                    )));
                }
                if coords.iter().any(Option::is_some) && tex_coords_0.is_none() {
                    return Err(invalid(format!(
                        "{context}: textured material requires TEXCOORD_0"
                    )));
                }
            }
            mesh.render_primitives.push(RenderPrimitive {
                indices: primitive_triangles.into_iter().flatten().collect(),
                normals,
                tex_coords_0,
                tangents,
                material,
                textures: Arc::clone(&self.textures),
            });
        }
        self.total_triangles += mesh.triangles.len();
        Ok(mesh)
    }

    fn check_triangle_limits(&self, existing: usize, added: usize) -> Result<(), ModelError> {
        if existing + added > MAX_TRIANGLES {
            return Err(ModelError::LimitExceeded(format!(
                "mesh has more than {MAX_TRIANGLES} triangles"
            )));
        }
        if self.total_triangles + existing + added > MAX_MODEL_TRIANGLES {
            return Err(ModelError::LimitExceeded(format!(
                "model has more than {MAX_MODEL_TRIANGLES} triangles"
            )));
        }
        Ok(())
    }

    fn material(&self, index: usize, context: &str) -> Result<Material, ModelError> {
        let source = self
            .root
            .materials
            .get(index)
            .ok_or_else(|| invalid(format!("{context}: material {index} out of range")))?;
        if let Some(mode) = source
            .alpha_mode
            .as_deref()
            .filter(|mode| *mode != "OPAQUE")
        {
            return Err(ModelError::Unsupported(format!(
                "{context}: alphaMode {mode} is not supported"
            )));
        }
        let pbr = source.pbr_metallic_roughness.as_ref();
        let base_color_factor = pbr
            .and_then(|pbr| pbr.base_color_factor)
            .unwrap_or([1.0; 4]);
        let metallic_factor = pbr.and_then(|pbr| pbr.metallic_factor).unwrap_or(1.0);
        let roughness_factor = pbr.and_then(|pbr| pbr.roughness_factor).unwrap_or(1.0);
        let emissive_factor = source.emissive_factor.unwrap_or([0.0; 3]);
        if base_color_factor
            .iter()
            .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
            || !metallic_factor.is_finite()
            || !(0.0..=1.0).contains(&metallic_factor)
            || !roughness_factor.is_finite()
            || !(0.0..=1.0).contains(&roughness_factor)
            || emissive_factor
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(invalid(format!("{context}: invalid material factors")));
        }
        let texture = |info: &GltfTextureInfo| self.texture_reference(info, context);
        let base_color_texture = pbr
            .and_then(|pbr| pbr.base_color_texture.as_ref())
            .map(texture)
            .transpose()?;
        let metallic_roughness_texture = pbr
            .and_then(|pbr| pbr.metallic_roughness_texture.as_ref())
            .map(texture)
            .transpose()?;
        let normal_texture = source
            .normal_texture
            .as_ref()
            .map(|info| {
                self.check_texture(info.index, context)?;
                if !info.scale.is_finite() {
                    return Err(invalid(format!("{context}: invalid normal texture scale")));
                }
                Ok(NormalTextureReference {
                    index: info.index,
                    tex_coord: info.tex_coord,
                    scale: info.scale,
                })
            })
            .transpose()?;
        let occlusion_texture = source
            .occlusion_texture
            .as_ref()
            .map(|info| {
                self.check_texture(info.index, context)?;
                if !info.strength.is_finite() || !(0.0..=1.0).contains(&info.strength) {
                    return Err(invalid(format!(
                        "{context}: invalid occlusion texture strength"
                    )));
                }
                Ok(OcclusionTextureReference {
                    index: info.index,
                    tex_coord: info.tex_coord,
                    strength: info.strength,
                })
            })
            .transpose()?;
        let emissive_texture = source.emissive_texture.as_ref().map(texture).transpose()?;
        Ok(Material {
            base_color_factor,
            metallic_factor,
            roughness_factor,
            emissive_factor,
            base_color_texture,
            metallic_roughness_texture,
            normal_texture,
            occlusion_texture,
            emissive_texture,
        })
    }

    fn texture_reference(
        &self,
        info: &GltfTextureInfo,
        context: &str,
    ) -> Result<TextureReference, ModelError> {
        self.check_texture(info.index, context)?;
        Ok(TextureReference {
            index: info.index,
            tex_coord: info.tex_coord,
        })
    }

    fn check_texture(&self, index: usize, context: &str) -> Result<(), ModelError> {
        let texture = self
            .root
            .textures
            .get(index)
            .ok_or_else(|| invalid(format!("{context}: texture {index} out of range")))?;
        if texture
            .source
            .is_some_and(|source| source >= self.root.images.len())
        {
            return Err(invalid(format!(
                "{context}: texture {index} image source out of range"
            )));
        }
        Ok(())
    }

    fn read_normals(
        &self,
        index: usize,
        vertex_count: usize,
        world: &Mat4,
    ) -> Result<Vec<[f32; 3]>, ModelError> {
        let values = self.read_attribute::<3>(
            index,
            vertex_count,
            "VEC3",
            AttributeEncoding::FloatOrNormalizedSigned,
        )?;
        values
            .into_iter()
            .enumerate()
            .map(|(vertex, normal)| {
                transform_normal(world, normal)
                    .ok_or_else(|| invalid(format!("accessor {index}: invalid normal {vertex}")))
            })
            .collect()
    }

    fn read_vec2(&self, index: usize, vertex_count: usize) -> Result<Vec<[f32; 2]>, ModelError> {
        self.read_attribute::<2>(
            index,
            vertex_count,
            "VEC2",
            AttributeEncoding::FloatOrNormalizedUnsigned,
        )
    }

    fn read_tangents(
        &self,
        index: usize,
        vertex_count: usize,
        world: &Mat4,
        flip: bool,
        normals: &[[f32; 3]],
    ) -> Result<Vec<[f32; 4]>, ModelError> {
        let values = self.read_attribute::<4>(
            index,
            vertex_count,
            "VEC4",
            AttributeEncoding::FloatOrNormalizedSigned,
        )?;
        values
            .into_iter()
            .enumerate()
            .map(|(vertex, tangent)| {
                let direction = transform_direction(world, [tangent[0], tangent[1], tangent[2]]);
                let normal = normals[vertex];
                let projected = sub3(direction, scale3(normal, dot3(normal, direction)));
                let direction = normalize3(projected).ok_or_else(|| {
                    invalid(format!("accessor {index}: invalid tangent {vertex}"))
                })?;
                let handedness = if flip { -tangent[3] } else { tangent[3] };
                Ok([direction[0], direction[1], direction[2], handedness])
            })
            .collect()
    }

    fn read_attribute<const N: usize>(
        &self,
        index: usize,
        vertex_count: usize,
        kind: &str,
        encoding: AttributeEncoding,
    ) -> Result<Vec<[f32; N]>, ModelError> {
        let accessor = self.accessor(index)?;
        if accessor.kind != kind {
            return Err(ModelError::Unsupported(format!(
                "accessor {index}: attribute must be {kind}"
            )));
        }
        let component_size = match (encoding, accessor.component_type, accessor.normalized) {
            (_, FLOAT, false) => 4,
            (AttributeEncoding::FloatOrNormalizedSigned, BYTE, true)
            | (AttributeEncoding::FloatOrNormalizedUnsigned, UNSIGNED_BYTE, true) => 1,
            (AttributeEncoding::FloatOrNormalizedSigned, SHORT, true)
            | (AttributeEncoding::FloatOrNormalizedUnsigned, UNSIGNED_SHORT, true) => 2,
            _ => {
                return Err(ModelError::Unsupported(format!(
                    "accessor {index}: unsupported component type/normalization for {kind}"
                )));
            }
        };
        if accessor.count != vertex_count {
            return Err(invalid(format!(
                "accessor {index}: attribute count {} does not match {vertex_count} positions",
                accessor.count
            )));
        }
        let element_size = N * component_size;
        let view = self.view(index, accessor, element_size, component_size)?;
        (0..vertex_count)
            .map(|vertex| {
                let bytes = view.element(vertex, element_size);
                let value = std::array::from_fn(|component| {
                    let offset = component * component_size;
                    match (accessor.component_type, component_size) {
                        (FLOAT, 4) => f32::from_le_bytes([
                            bytes[offset],
                            bytes[offset + 1],
                            bytes[offset + 2],
                            bytes[offset + 3],
                        ]),
                        (BYTE, 1) => {
                            (i8::from_le_bytes([bytes[offset]]) as f32 / i8::MAX as f32).max(-1.0)
                        }
                        (SHORT, 2) => (i16::from_le_bytes([bytes[offset], bytes[offset + 1]])
                            as f32
                            / i16::MAX as f32)
                            .max(-1.0),
                        (UNSIGNED_BYTE, 1) => bytes[offset] as f32 / u8::MAX as f32,
                        (UNSIGNED_SHORT, 2) => {
                            u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as f32
                                / u16::MAX as f32
                        }
                        _ => unreachable!("component type validated above"),
                    }
                });
                if value.iter().any(|component| !component.is_finite()) {
                    return Err(invalid(format!(
                        "accessor {index}: non-finite attribute {vertex}"
                    )));
                }
                Ok(value)
            })
            .collect()
    }

    fn view(
        &self,
        index: usize,
        accessor: &Accessor,
        element_size: usize,
        component_size: usize,
    ) -> Result<View<'_>, ModelError> {
        let Some(view_index) = accessor.buffer_view else {
            return Ok(View {
                data: None,
                stride: 0,
            });
        };
        let context = format!("accessor {index}");
        let view =
            self.root.buffer_views.get(view_index).ok_or_else(|| {
                invalid(format!("{context}: bufferView {view_index} out of range"))
            })?;
        let buffer = self.buffers.get(view.buffer).ok_or_else(|| {
            invalid(format!(
                "bufferView {view_index}: buffer {} out of range",
                view.buffer
            ))
        })?;
        let view_offset = to_usize(view.byte_offset, "bufferView byteOffset")?;
        let view_length = to_usize(view.byte_length, "bufferView byteLength")?;
        let view_data = view_offset
            .checked_add(view_length)
            .and_then(|end| buffer.get(view_offset..end))
            .ok_or_else(|| invalid(format!("bufferView {view_index} exceeds its buffer")))?;
        let stride = match view.byte_stride {
            Some(stride) => {
                let stride = to_usize(stride, "byteStride")?;
                if stride < element_size || !stride.is_multiple_of(4) || stride > 252 {
                    return Err(invalid(format!(
                        "bufferView {view_index}: invalid byteStride {stride}"
                    )));
                }
                stride
            }
            None => element_size,
        };
        let accessor_offset = to_usize(accessor.byte_offset, "accessor byteOffset")?;
        let misaligned = view_offset
            .checked_add(accessor_offset)
            .is_none_or(|offset| !offset.is_multiple_of(component_size));
        if misaligned {
            return Err(invalid(format!("{context}: misaligned byteOffset")));
        }
        if accessor.count > 0 {
            let end = (accessor.count - 1)
                .checked_mul(stride)
                .and_then(|v| v.checked_add(accessor_offset))
                .and_then(|v| v.checked_add(element_size));
            if end.is_none_or(|end| end > view_length) {
                return Err(invalid(format!(
                    "{context}: exceeds bufferView {view_index}"
                )));
            }
        }
        Ok(View {
            data: Some(view_data.get(accessor_offset..).unwrap_or(&[])),
            stride,
        })
    }

    fn read_positions(
        &mut self,
        index: usize,
        world: &Mat4,
        out: &mut Vec<[f32; 3]>,
    ) -> Result<(), ModelError> {
        let accessor = self.accessor(index)?;
        if accessor.kind != "VEC3" || accessor.component_type != FLOAT || accessor.normalized {
            return Err(ModelError::Unsupported(format!(
                "accessor {index}: POSITION must be non-normalized FLOAT VEC3"
            )));
        }
        let count = accessor.count;
        if out.len().saturating_add(count) > MAX_VERTICES {
            return Err(ModelError::LimitExceeded(format!(
                "mesh has more than {MAX_VERTICES} vertices"
            )));
        }
        if self.total_vertices.saturating_add(count) > MAX_MODEL_VERTICES {
            return Err(ModelError::LimitExceeded(format!(
                "model has more than {MAX_MODEL_VERTICES} vertices"
            )));
        }
        let view = self.view(index, accessor, 12, 4)?;
        out.reserve(count);
        for i in 0..count {
            let bytes = view.element(i, 12);
            let [x, y, z] = [0, 4, 8].map(|o| {
                f64::from(f32::from_le_bytes([
                    bytes[o],
                    bytes[o + 1],
                    bytes[o + 2],
                    bytes[o + 3],
                ]))
            });
            let m = world;
            let p = [
                (m[0] * x + m[4] * y + m[8] * z + m[12]) as f32,
                (m[1] * x + m[5] * y + m[9] * z + m[13]) as f32,
                (m[2] * x + m[6] * y + m[10] * z + m[14]) as f32,
            ];
            if !(x.is_finite() && y.is_finite() && z.is_finite())
                || p.iter().any(|v| !v.is_finite())
            {
                return Err(invalid(format!(
                    "accessor {index}: non-finite position {i}"
                )));
            }
            out.push(p);
        }
        self.total_vertices += count;
        Ok(())
    }

    fn read_indices(&self, index: usize, vertex_count: usize) -> Result<Vec<u32>, ModelError> {
        let accessor = self.accessor(index)?;
        if accessor.kind != "SCALAR" {
            return Err(invalid(format!("accessor {index}: indices must be SCALAR")));
        }
        let size = match accessor.component_type {
            UNSIGNED_BYTE => 1,
            UNSIGNED_SHORT => 2,
            UNSIGNED_INT => 4,
            other => {
                return Err(invalid(format!(
                    "accessor {index}: invalid index componentType {other}"
                )));
            }
        };
        let view = self.view(index, accessor, size, size)?;
        (0..accessor.count)
            .map(|i| {
                let b = view.element(i, size);
                let value = match size {
                    1 => u32::from(b[0]),
                    2 => u32::from(u16::from_le_bytes([b[0], b[1]])),
                    _ => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                };
                if value as usize >= vertex_count {
                    return Err(invalid(format!(
                        "accessor {index}: index {value} out of range for {vertex_count} vertices"
                    )));
                }
                Ok(value)
            })
            .collect()
    }
}
