use std::{
    collections::HashMap,
    sync::{Arc, Weak},
    time::Instant,
};

use bytemuck::{Pod, Zeroable};
use flex_physics::MeshShape;
use glam::{Mat3, Mat4, Quat, Vec3};
use wgpu::util::DeviceExt;
use winit::{dpi::PhysicalSize, event_loop::EventLoopProxy, window::Window};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const PLAYER_COLOR: [f32; 4] = [1.0, 0.8, 0.12, 1.0];
pub const PLATFORM_COLOR: [f32; 4] = [0.4, 0.25, 0.65, 1.0];
pub const BOUNCE_PAD_COLOR: [f32; 4] = [1.0, 0.3, 0.08, 1.0];

/// World-space box pose in metres; rotation is a unit quaternion in x/y/z/w order.
/// With `mesh`, the triangles are drawn in body space at scale 1 and `half_extents`
/// is informational only. With `blob`, its triangles are drawn instead, translated
/// to `position` without rotation or scale.
#[derive(Clone, Debug)]
pub struct BoxPose {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub half_extents: [f32; 3],
    pub color: Option<[f32; 4]>,
    pub mesh: Option<Arc<MeshShape>>,
    pub render_mesh: Option<Arc<flex_model::Mesh>>,
    pub blob: Option<Arc<crate::blob::BlobSurface>>,
}

/// A world-space debug segment with a linear RGBA color.
#[derive(Clone, Copy, Debug)]
pub struct DebugLine {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub color: [f32; 4],
}

impl Default for BoxPose {
    fn default() -> Self {
        Self {
            position: [0.0, 2.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            half_extents: [0.5; 3],
            color: None,
            mesh: None,
            render_mesh: None,
            blob: None,
        }
    }
}

/// GPU copy of one physics mesh, flat-shaded as a non-indexed triangle list.
struct MeshBuffer {
    source: Weak<MeshShape>,
    render_source: Option<Weak<flex_model::Mesh>>,
    vertices: wgpu::Buffer,
    vertex_count: u32,
    lit_primitives: Option<Vec<LitPrimitive>>,
}

struct LitPrimitive {
    vertices: wgpu::Buffer,
    vertex_count: u32,
    material: wgpu::BindGroup,
}

struct CachedImage {
    source: Weak<flex_model::Image>,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Counts produced by `prepare_scene`; mesh draws reference instances after the boxes.
struct SceneCounts {
    boxes: u32,
    lines: u32,
    meshes: Vec<((usize, usize), u32)>,
    /// Vertex range in `blob_vertices` and instance of each blob, after the meshes.
    blobs: Vec<(std::ops::Range<u32>, u32)>,
    lit: bool,
}

fn mesh_key(mesh: &Arc<MeshShape>, render: Option<&Arc<flex_model::Mesh>>) -> (usize, usize) {
    (
        Arc::as_ptr(mesh) as usize,
        render.map_or(0, |mesh| Arc::as_ptr(mesh) as usize),
    )
}

/// Duplicates vertices per triangle so each face gets one shade from its normal;
/// both sides are lit because the pipeline does not cull.
fn mesh_vertices(mesh: &MeshShape) -> Vec<Vertex> {
    mesh_vertices_from_triangles(&mesh.positions, &mesh.triangles)
}

fn render_mesh_vertices(mesh: &flex_model::Mesh) -> Vec<Vertex> {
    let triangles = mesh
        .render_primitives
        .iter()
        .flat_map(|primitive| {
            primitive
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|indices| [indices[0], indices[1], indices[2]])
        })
        .collect::<Vec<_>>();
    mesh_vertices_from_triangles(&mesh.positions, &triangles)
}

fn mesh_vertices_from_triangles(positions: &[[f32; 3]], triangles: &[[u32; 3]]) -> Vec<Vertex> {
    let light = Vec3::new(0.3, 0.8, 0.5).normalize();
    let mut vertices = Vec::with_capacity(triangles.len() * 3);
    for triangle in triangles {
        let [a, b, c] = triangle.map(|i| Vec3::from_array(positions[i as usize]));
        let normal = (b - a).cross(c - a).normalize_or_zero();
        let shade = 0.45 + 0.55 * normal.dot(light).abs();
        vertices.extend([a, b, c].map(|p| Vertex {
            position: p.to_array(),
            shade,
        }));
    }
    vertices
}

/// Smooth blob shading with the same light term as `mesh_vertices_from_triangles`.
fn blob_vertices(surface: &crate::blob::BlobSurface) -> Result<Vec<Vertex>, String> {
    let light = Vec3::new(0.3, 0.8, 0.5).normalize();
    surface
        .vertices
        .iter()
        .map(|vertex| {
            if !vertex
                .position
                .iter()
                .chain(vertex.normal.iter())
                .all(|v| v.is_finite())
            {
                return Err("Vértice de blob no finito".to_owned());
            }
            Ok(Vertex {
                position: vertex.position,
                shade: 0.45 + 0.55 * Vec3::from_array(vertex.normal).dot(light).abs(),
            })
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub enum RenderStatus {
    Presented,
    Retry,
    Occluded,
}

/// Longest offscreen capture side: the `frame_screenshot` bound. `frame_capture` keeps
/// its own 256 px contract; the device texture limit also applies.
pub const CAPTURE_MAX_SIDE: u32 = flex_agent::media::MAX_SCREENSHOT_SIDE;
const CAPTURE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Read-back of one offscreen capture: sRGB RGBA8 and Depth32Float, rows top-to-bottom.
pub struct CaptureOutput {
    pub rgba: Vec<u8>,
    pub depth: Option<Vec<f32>>,
}

#[derive(Debug)]
pub enum CaptureError {
    Timeout(String),
    Failed(String),
}

fn padded_row(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// Lateral camera parameters used by `camera_matrix`. The X components are
/// replaced by the camera focus (`camera_eye`/`camera_target`).
pub const CAMERA_EYE: [f32; 3] = [0.0, 2.0, 8.0];
pub const CAMERA_TARGET: [f32; 3] = [0.0, 2.0, 0.0];
pub const CAMERA_HALF_HEIGHT: f32 = 4.0;
pub const CAMERA_NEAR: f32 = 0.1;
pub const CAMERA_FAR: f32 = 100.0;

pub fn camera_eye(focus_x: f32) -> [f32; 3] {
    [focus_x, CAMERA_EYE[1], CAMERA_EYE[2]]
}

pub fn camera_target(focus_x: f32) -> [f32; 3] {
    [focus_x, CAMERA_TARGET[1], CAMERA_TARGET[2]]
}

/// Visible half-width in metres for a surface of this size; `None` when empty.
pub fn view_half_width(width: u32, height: u32) -> Option<f32> {
    (width > 0 && height > 0).then(|| CAMERA_HALF_HEIGHT * width as f32 / height as f32)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    shade: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LitVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    tangent: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    model: [[f32; 4]; 4],
    color: [f32; 4],
    normal: [[f32; 4]; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LightUniform {
    direction: [f32; 4],
    directional_radiance: [f32; 4],
    ambient_radiance: [f32; 4],
    camera: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialUniform {
    base_color: [f32; 4],
    emissive_normal_scale: [f32; 4],
    metallic_roughness_occlusion: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    position: [f32; 3],
    color: [f32; 4],
}

impl Instance {
    fn new(model: Mat4, color: [f32; 4], lit: bool) -> Result<Self, String> {
        let normal = if lit {
            let normal = Mat3::from_mat4(model).inverse().transpose();
            if !normal.is_finite() {
                return Err("La matriz normal de la malla no es finita".into());
            }
            normal
        } else {
            Mat3::IDENTITY
        };
        Ok(Self {
            model: model.to_cols_array_2d(),
            color,
            normal: normal
                .to_cols_array_2d()
                .map(|column| [column[0], column[1], column[2], 0.0]),
        })
    }
}

// Six independently shaded faces of a unit cube, including its depth.
const VERTICES: &[Vertex] = &[
    Vertex {
        position: [-0.5, -0.5, 0.5],
        shade: 1.0,
    },
    Vertex {
        position: [0.5, -0.5, 0.5],
        shade: 1.0,
    },
    Vertex {
        position: [0.5, 0.5, 0.5],
        shade: 1.0,
    },
    Vertex {
        position: [-0.5, 0.5, 0.5],
        shade: 1.0,
    },
    Vertex {
        position: [0.5, -0.5, -0.5],
        shade: 0.65,
    },
    Vertex {
        position: [-0.5, -0.5, -0.5],
        shade: 0.65,
    },
    Vertex {
        position: [-0.5, 0.5, -0.5],
        shade: 0.65,
    },
    Vertex {
        position: [0.5, 0.5, -0.5],
        shade: 0.65,
    },
    Vertex {
        position: [-0.5, -0.5, -0.5],
        shade: 0.75,
    },
    Vertex {
        position: [-0.5, -0.5, 0.5],
        shade: 0.75,
    },
    Vertex {
        position: [-0.5, 0.5, 0.5],
        shade: 0.75,
    },
    Vertex {
        position: [-0.5, 0.5, -0.5],
        shade: 0.75,
    },
    Vertex {
        position: [0.5, -0.5, 0.5],
        shade: 0.8,
    },
    Vertex {
        position: [0.5, -0.5, -0.5],
        shade: 0.8,
    },
    Vertex {
        position: [0.5, 0.5, -0.5],
        shade: 0.8,
    },
    Vertex {
        position: [0.5, 0.5, 0.5],
        shade: 0.8,
    },
    Vertex {
        position: [-0.5, 0.5, 0.5],
        shade: 1.15,
    },
    Vertex {
        position: [0.5, 0.5, 0.5],
        shade: 1.15,
    },
    Vertex {
        position: [0.5, 0.5, -0.5],
        shade: 1.15,
    },
    Vertex {
        position: [-0.5, 0.5, -0.5],
        shade: 1.15,
    },
    Vertex {
        position: [-0.5, -0.5, -0.5],
        shade: 0.55,
    },
    Vertex {
        position: [0.5, -0.5, -0.5],
        shade: 0.55,
    },
    Vertex {
        position: [0.5, -0.5, 0.5],
        shade: 0.55,
    },
    Vertex {
        position: [-0.5, -0.5, 0.5],
        shade: 0.55,
    },
];
const INDICES: &[u16] = &[
    0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7, 8, 9, 10, 8, 10, 11, 12, 13, 14, 12, 14, 15, 16, 17, 18,
    16, 18, 19, 20, 21, 22, 20, 22, 23,
];

pub struct Renderer {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    surface: wgpu::Surface<'static>,
    window: Arc<Window>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface_format: wgpu::TextureFormat,
    config: wgpu::SurfaceConfiguration,
    size: PhysicalSize<u32>,
    depth: Option<wgpu::TextureView>,
    pipeline: wgpu::RenderPipeline,
    lit_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    meshes: HashMap<(usize, usize), MeshBuffer>,
    images: HashMap<(usize, bool), CachedImage>,
    samplers: HashMap<flex_model::Sampler, wgpu::Sampler>,
    white_image: Arc<flex_model::Image>,
    normal_image: Arc<flex_model::Image>,
    lines: wgpu::Buffer,
    line_capacity: usize,
    blob_vertices: wgpu::Buffer,
    blob_capacity: usize,
    camera: wgpu::Buffer,
    camera_focus_x: f32,
    camera_layout: wgpu::BindGroupLayout,
    camera_bind_group: wgpu::BindGroup,
    light: wgpu::Buffer,
    light_bind_group: wgpu::BindGroup,
    material_layout: wgpu::BindGroupLayout,
    measure_presentation: bool,
    last_presentation: Option<Instant>,
}

impl Renderer {
    pub async fn new(
        window: Arc<Window>,
        errors: EventLoopProxy<crate::AppEvent>,
    ) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("No se pudo crear la surface Vulkan; compruebe el cargador y el controlador Vulkan: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                ..Default::default()
            })
            .await
            .map_err(|e| format!("No hay adapter Vulkan compatible con la ventana: {e}"))?;
        let info = adapter.get_info();
        if info.backend != wgpu::Backend::Vulkan {
            return Err(format!(
                "Backend inesperado {:?}; solo se permite Vulkan",
                info.backend
            ));
        }
        eprintln!(
            "Adapter: {} ({:?}, vendor={:#x}, device={:#x}); backend: {:?}; driver: {} {}",
            info.name,
            info.device_type,
            info.vendor,
            info.device,
            info.backend,
            info.driver,
            info.driver_info
        );
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("project-flex-rabbit Vulkan device"),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("No se pudo crear el device Vulkan: {e}"))?;
        let error_proxy = errors.clone();
        device.on_uncaptured_error(Arc::new(move |e| {
            let _ = error_proxy.send_event(crate::AppEvent::RendererError(format!(
                "Error GPU no capturado: {e}"
            )));
        }));
        device.set_device_lost_callback(move |reason, message| {
            let _ = errors.send_event(crate::AppEvent::RendererError(format!(
                "Device Vulkan perdido ({reason:?}): {message}"
            )));
        });

        let size = window.inner_size();
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .ok_or("La surface Vulkan no ofrece un formato sRGB compatible")?;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("La surface Vulkan no ofrece configuración de presentación")?;
        config.format = format;
        config.present_mode = wgpu::PresentMode::Fifo;
        eprintln!(
            "Device: creado; surface: {format:?}; present: {:?}; depth: {DEPTH_FORMAT:?}",
            config.present_mode
        );

        let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera"),
            contents: bytemuck::cast_slice(
                &camera_matrix(config.width, config.height, 0.0).to_cols_array(),
            ),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera bind group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene pipeline layout"),
            bind_group_layouts: &[Some(&camera_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Instance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4],
                    }),
                ],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::REPLACE), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let light = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene lighting"),
            contents: bytemuck::bytes_of(&LightUniform::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let light_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lighting layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let light_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lighting bind group"),
            layout: &light_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: light.as_entire_binding(),
            }],
        });
        let mut material_entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        for index in 0..5 {
            material_entries.push(wgpu::BindGroupLayoutEntry {
                binding: 1 + index * 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
            material_entries.push(wgpu::BindGroupLayoutEntry {
                binding: 2 + index * 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            });
        }
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material layout"),
            entries: &material_entries,
        });
        let lit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lit scene pipeline layout"),
            bind_group_layouts: &[
                Some(&camera_layout),
                Some(&light_layout),
                Some(&material_layout),
            ],
            immediate_size: 0,
        });
        let instance_attributes = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 0,
                shader_location: 4,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 16,
                shader_location: 5,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 32,
                shader_location: 6,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 48,
                shader_location: 7,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 80,
                shader_location: 8,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 96,
                shader_location: 9,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 112,
                shader_location: 10,
            },
        ];
        let lit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lit glTF pipeline"),
            layout: Some(&lit_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_lit"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<LitVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Instance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &instance_attributes,
                    }),
                ],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_lit"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let line_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("debug line shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("lines.wgsl").into()),
        });
        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("debug line pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &line_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                // Diagnostic geometry remains visible through scene surfaces.
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &line_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("box vertices"),
            contents: bytemuck::cast_slice(VERTICES),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("box indices"),
            contents: bytemuck::cast_slice(INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });
        let instances = dynamic_buffer::<Instance>(&device, "scene instances", 2);
        let lines = dynamic_buffer::<LineVertex>(&device, "debug lines", 2);
        let blob_vertices = dynamic_buffer::<Vertex>(&device, "blob vertices", 2);
        let mut renderer = Self {
            instance,
            adapter,
            surface,
            window,
            device,
            queue,
            surface_format: format,
            config,
            size,
            depth: None,
            pipeline,
            lit_pipeline,
            line_pipeline,
            vertices,
            indices,
            instances,
            instance_capacity: 2,
            meshes: HashMap::new(),
            images: HashMap::new(),
            samplers: HashMap::new(),
            white_image: Arc::new(flex_model::Image {
                width: 1,
                height: 1,
                rgba8: vec![255, 255, 255, 255],
            }),
            normal_image: Arc::new(flex_model::Image {
                width: 1,
                height: 1,
                rgba8: vec![128, 128, 255, 255],
            }),
            lines,
            line_capacity: 2,
            blob_vertices,
            blob_capacity: 2,
            camera,
            camera_focus_x: 0.0,
            camera_layout,
            camera_bind_group,
            light,
            light_bind_group,
            material_layout,
            measure_presentation: false,
            last_presentation: None,
        };
        renderer.resize(size)?;
        Ok(renderer)
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) -> Result<(), String> {
        self.size = size;
        if size.width == 0 || size.height == 0 {
            self.depth = None;
            return Ok(());
        }

        let limit = self.device.limits().max_texture_dimension_2d;
        if size.width > limit || size.height > limit {
            return Err(format!(
                "Tamaño de surface {}x{} supera el límite GPU {limit}",
                size.width, size.height
            ));
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        self.depth = Some(create_depth(&self.device, size));
        self.write_camera();
        Ok(())
    }

    /// Render-only horizontal focus; it never touches physics.
    pub fn set_camera_focus_x(&mut self, focus_x: f32) {
        if focus_x.is_finite() && focus_x != self.camera_focus_x {
            self.camera_focus_x = focus_x;
            self.write_camera();
        }
    }

    pub fn camera_focus_x(&self) -> f32 {
        self.camera_focus_x
    }

    pub fn view_half_width(&self) -> Option<f32> {
        view_half_width(self.size.width, self.size.height)
    }

    fn write_camera(&self) {
        if self.size.width == 0 || self.size.height == 0 {
            return;
        }
        self.queue.write_buffer(
            &self.camera,
            0,
            bytemuck::cast_slice(
                &camera_matrix(self.size.width, self.size.height, self.camera_focus_x)
                    .to_cols_array(),
            ),
        );
    }

    pub fn set_pacing_measurement(&mut self, enabled: bool) {
        self.measure_presentation = enabled;
        self.last_presentation = None;
    }

    pub fn take_presentation_time(&mut self) -> Option<Instant> {
        self.last_presentation.take()
    }

    pub fn pacing_adapter(&self) -> String {
        let info = self.adapter.get_info();
        format!(
            "{} | {:?} | {} {} | format {:?} | present {:?}",
            info.name,
            info.backend,
            info.driver,
            info.driver_info,
            self.surface_format,
            self.config.present_mode
        )
    }

    /// Encode the scene then allow a tools layer to append its own pass before presentation.
    pub fn render<F>(
        &mut self,
        poses: &[BoxPose],
        floor: Option<BoxPose>,
        debug_lines: &[DebugLine],
        lighting: Option<&flex_scene::Lighting>,
        overlay: F,
    ) -> Result<RenderStatus, String>
    where
        F: FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView),
    {
        self.last_presentation = None;
        if self.size.width == 0 || self.size.height == 0 {
            return Ok(RenderStatus::Occluded);
        }
        let (frame, suboptimal) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            wgpu::CurrentSurfaceTexture::Timeout => return Ok(RenderStatus::Retry),
            wgpu::CurrentSurfaceTexture::Occluded => return Ok(RenderStatus::Occluded),
            wgpu::CurrentSurfaceTexture::Outdated => {
                eprintln!("Surface desactualizada; reconfigurando");
                self.resize(self.size)?;
                return Ok(RenderStatus::Retry);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                eprintln!("Surface perdida; recreando");
                let surface = self
                    .instance
                    .create_surface(self.window.clone())
                    .map_err(|e| format!("No se pudo recrear la surface: {e}"))?;
                let caps = surface.get_capabilities(&self.adapter);
                if !caps.formats.contains(&self.surface_format)
                    || !caps.present_modes.contains(&self.config.present_mode)
                {
                    return Err(
                        "La nueva surface no admite el formato o modo de presentación anterior"
                            .into(),
                    );
                }
                self.surface = surface;
                self.resize(self.size)?;
                return Ok(RenderStatus::Retry);
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("Error de validación al adquirir la surface".into());
            }
        };
        let counts = self.prepare_scene(poses, floor, debug_lines, lighting)?;
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("scene encoder"),
            });
        let depth = self.depth.as_ref().expect("nonzero surface has depth");
        self.encode_scene(&mut encoder, &view, depth, &self.camera_bind_group, counts);
        overlay(&mut encoder, &view);
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
        if self.measure_presentation {
            self.last_presentation = Some(Instant::now());
        }
        if suboptimal {
            self.resize(self.size)?;
            return Ok(RenderStatus::Retry);
        }
        Ok(RenderStatus::Presented)
    }

    /// Validates and uploads scene geometry into the shared instance/line buffers.
    fn prepare_scene(
        &mut self,
        poses: &[BoxPose],
        floor: Option<BoxPose>,
        debug_lines: &[DebugLine],
        lighting: Option<&flex_scene::Lighting>,
    ) -> Result<SceneCounts, String> {
        let mut objects = Vec::with_capacity(poses.len() + 1);
        let mut mesh_objects = Vec::new();
        let mut mesh_draws = Vec::new();
        let mut blob_objects = Vec::new();
        let mut blob_data = Vec::new();
        let mut blob_ranges = Vec::new();
        self.meshes.retain(|_, buffer| {
            buffer.source.strong_count() != 0
                && buffer
                    .render_source
                    .as_ref()
                    .is_none_or(|source| source.strong_count() != 0)
        });
        self.images
            .retain(|_, image| image.source.strong_count() != 0);
        if let Some(lighting) = lighting {
            self.queue.write_buffer(
                &self.light,
                0,
                bytemuck::bytes_of(&light_uniform(lighting, self.camera_focus_x)?),
            );
        }
        let floor = floor.unwrap_or(BoxPose {
            position: [0.0, -0.15, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            half_extents: [6.0, 0.15, 2.0],
            color: None,
            mesh: None,
            render_mesh: None,
            blob: None,
        });
        objects.push(Instance::new(
            Mat4::from_scale_rotation_translation(
                Vec3::from_array(floor.half_extents) * 2.0,
                Quat::from_array(floor.rotation),
                Vec3::from_array(floor.position),
            ),
            [0.16, 0.32, 0.24, 1.0],
            false,
        )?);
        for (index, pose) in poses.iter().enumerate() {
            let orientation = Quat::from_array(pose.rotation);
            let scale = match pose.mesh {
                Some(_) => Vec3::ONE,
                None => Vec3::from_array(pose.half_extents) * 2.0,
            };
            if !orientation.is_finite()
                || (orientation.length_squared() - 1.0).abs() > 0.001
                || !Vec3::from_array(pose.position).is_finite()
                || !scale.is_finite()
                || scale.min_element() <= 0.0
            {
                return Err("Pose de caja no finita o cuaternión no unitario".into());
            }
            let instance = Instance::new(
                Mat4::from_scale_rotation_translation(
                    scale,
                    orientation,
                    Vec3::from_array(pose.position),
                ),
                pose.color.unwrap_or(if index % 2 == 0 {
                    [0.95, 0.31, 0.08, 1.0]
                } else {
                    [0.08, 0.42, 0.95, 1.0]
                }),
                lighting.is_some() && pose.render_mesh.is_some(),
            )?;
            if let Some(blob) = &pose.blob {
                let first = blob_data.len();
                blob_data.extend(blob_vertices(blob)?);
                let range = u32::try_from(first)
                    .ok()
                    .zip(u32::try_from(blob_data.len()).ok())
                    .ok_or("Blob con demasiados vértices")?;
                blob_ranges.push(range.0..range.1);
                blob_objects.push(Instance::new(
                    Mat4::from_translation(Vec3::from_array(pose.position)),
                    instance.color,
                    false,
                )?);
                continue;
            }
            match &pose.mesh {
                Some(mesh) => {
                    let key = mesh_key(mesh, pose.render_mesh.as_ref());
                    if !self.meshes.contains_key(&key) {
                        mesh.check(false)
                            .map_err(|error| format!("Malla no dibujable: {error}"))?;
                        let vertices = pose.render_mesh.as_ref().map_or_else(
                            || mesh_vertices(mesh),
                            |render| render_mesh_vertices(render),
                        );
                        let vertex_count = u32::try_from(vertices.len())
                            .map_err(|_| "Malla con demasiados vértices")?;
                        let buffer =
                            self.device
                                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                    label: Some("mesh vertices"),
                                    contents: bytemuck::cast_slice(&vertices),
                                    usage: wgpu::BufferUsages::VERTEX,
                                });
                        self.meshes.insert(
                            key,
                            MeshBuffer {
                                source: Arc::downgrade(mesh),
                                render_source: pose.render_mesh.as_ref().map(Arc::downgrade),
                                vertices: buffer,
                                vertex_count,
                                lit_primitives: None,
                            },
                        );
                    }
                    if lighting.is_some()
                        && let Some(render_mesh) = &pose.render_mesh
                        && self.meshes[&key].lit_primitives.is_none()
                    {
                        let primitives = self.create_lit_primitives(render_mesh)?;
                        self.meshes
                            .get_mut(&key)
                            .expect("mesh was inserted")
                            .lit_primitives = Some(primitives);
                    }
                    mesh_objects.push(instance);
                    mesh_draws.push(key);
                }
                None => objects.push(instance),
            }
        }
        let box_count = u32::try_from(objects.len()).map_err(|_| "Demasiadas cajas")?;
        let meshes = mesh_draws
            .into_iter()
            .enumerate()
            .map(|(offset, key)| {
                u32::try_from(offset)
                    .ok()
                    .and_then(|offset| offset.checked_add(box_count))
                    .map(|instance| (key, instance))
                    .ok_or("Demasiadas mallas")
            })
            .collect::<Result<Vec<_>, _>>()?;
        objects.extend(mesh_objects);
        let blob_base = u32::try_from(objects.len()).map_err(|_| "Demasiados blobs")?;
        let blobs = blob_ranges.into_iter().zip(blob_base..).collect::<Vec<_>>();
        objects.extend(blob_objects);
        if blob_data.len() > self.blob_capacity {
            self.blob_capacity = blob_data.len().next_power_of_two();
            self.blob_vertices =
                dynamic_buffer::<Vertex>(&self.device, "blob vertices", self.blob_capacity);
        }
        if !blob_data.is_empty() {
            self.queue
                .write_buffer(&self.blob_vertices, 0, bytemuck::cast_slice(&blob_data));
        }
        let mut line_vertices = Vec::with_capacity(debug_lines.len() * 2);
        for line in debug_lines {
            if !line
                .start
                .iter()
                .chain(line.end.iter())
                .chain(line.color.iter())
                .all(|v| v.is_finite())
            {
                return Err("Línea de depuración no finita".into());
            }
            line_vertices.extend([
                LineVertex {
                    position: line.start,
                    color: line.color,
                },
                LineVertex {
                    position: line.end,
                    color: line.color,
                },
            ]);
        }
        let line_count = u32::try_from(line_vertices.len()).map_err(|_| "Demasiadas líneas")?;
        if objects.len() > self.instance_capacity {
            self.instance_capacity = objects.len().next_power_of_two();
            self.instances =
                dynamic_buffer::<Instance>(&self.device, "scene instances", self.instance_capacity);
        }
        if line_vertices.len() > self.line_capacity {
            self.line_capacity = line_vertices.len().next_power_of_two();
            self.lines =
                dynamic_buffer::<LineVertex>(&self.device, "debug lines", self.line_capacity);
        }
        self.queue
            .write_buffer(&self.instances, 0, bytemuck::cast_slice(&objects));
        if !line_vertices.is_empty() {
            self.queue
                .write_buffer(&self.lines, 0, bytemuck::cast_slice(&line_vertices));
        }
        Ok(SceneCounts {
            boxes: box_count,
            lines: line_count,
            meshes,
            blobs,
            lit: lighting.is_some(),
        })
    }

    fn create_lit_primitives(
        &mut self,
        mesh: &flex_model::Mesh,
    ) -> Result<Vec<LitPrimitive>, String> {
        let mut result = Vec::with_capacity(mesh.render_primitives.len());
        let mut base = 0_usize;
        for primitive in &mesh.render_primitives {
            let count = primitive.normals.len();
            if primitive
                .tex_coords_0
                .as_ref()
                .is_some_and(|uv| uv.len() != count)
                || primitive
                    .tangents
                    .as_ref()
                    .is_some_and(|tangent| tangent.len() != count)
            {
                return Err("Atributos de render con longitudes incompatibles".into());
            }
            let mut vertices = Vec::with_capacity(primitive.indices.len());
            for &index in &primitive.indices {
                let index = index as usize;
                let local = index
                    .checked_sub(base)
                    .filter(|&local| local < count)
                    .ok_or("Índice de primitiva fuera de sus atributos")?;
                let position = *mesh
                    .positions
                    .get(index)
                    .ok_or("Índice de malla fuera de rango")?;
                let normal = primitive.normals[local];
                let uv = primitive
                    .tex_coords_0
                    .as_ref()
                    .map_or([0.0; 2], |values| values[local]);
                let tangent = primitive
                    .tangents
                    .as_ref()
                    .map_or([1.0, 0.0, 0.0, 1.0], |values| values[local]);
                if !position
                    .iter()
                    .chain(normal.iter())
                    .chain(uv.iter())
                    .chain(tangent.iter())
                    .all(|value| value.is_finite())
                {
                    return Err("Atributos de render no finitos".into());
                }
                vertices.push(LitVertex {
                    position,
                    normal,
                    uv,
                    tangent,
                });
            }
            let vertex_count =
                u32::try_from(vertices.len()).map_err(|_| "Primitiva demasiado grande")?;
            let vertices = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("glTF primitive vertices"),
                    contents: bytemuck::cast_slice(&vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let material = self.create_material(primitive)?;
            result.push(LitPrimitive {
                vertices,
                vertex_count,
                material,
            });
            base = base
                .checked_add(count)
                .ok_or("Desbordamiento de vértices")?;
        }
        Ok(result)
    }

    fn create_material(
        &mut self,
        primitive: &flex_model::RenderPrimitive,
    ) -> Result<wgpu::BindGroup, String> {
        let material = primitive.material.as_ref();
        let indices = [
            material.and_then(|m| m.base_color_texture.map(|texture| texture.index)),
            material.and_then(|m| m.metallic_roughness_texture.map(|texture| texture.index)),
            material.and_then(|m| m.normal_texture.map(|texture| texture.index)),
            material.and_then(|m| m.occlusion_texture.map(|texture| texture.index)),
            material.and_then(|m| m.emissive_texture.map(|texture| texture.index)),
        ];
        let srgb = [true, false, false, false, true];
        let mut bindings = Vec::with_capacity(indices.len());
        for (index, texture_index) in indices.into_iter().enumerate() {
            let texture = match texture_index {
                Some(texture) => primitive
                    .textures
                    .get(texture)
                    .cloned()
                    .ok_or_else(|| format!("Textura {texture} fuera de rango"))?,
                None => flex_model::Texture {
                    image: Arc::clone(if index == 2 {
                        &self.normal_image
                    } else {
                        &self.white_image
                    }),
                    sampler: flex_model::Sampler::default(),
                },
            };
            let key = self.ensure_image(&texture.image, srgb[index])?;
            self.ensure_sampler(texture.sampler);
            bindings.push((key, texture.sampler));
        }
        let uniform = MaterialUniform {
            base_color: material.map_or([1.0; 4], |m| m.base_color_factor),
            emissive_normal_scale: [
                material.map_or(0.0, |m| m.emissive_factor[0]),
                material.map_or(0.0, |m| m.emissive_factor[1]),
                material.map_or(0.0, |m| m.emissive_factor[2]),
                material
                    .and_then(|m| m.normal_texture)
                    .map_or(0.0, |texture| texture.scale),
            ],
            metallic_roughness_occlusion: [
                material.map_or(1.0, |m| m.metallic_factor),
                material.map_or(1.0, |m| m.roughness_factor),
                material
                    .and_then(|m| m.occlusion_texture)
                    .map_or(1.0, |texture| texture.strength),
                0.0,
            ],
        };
        let buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("glTF material"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }];
        for (index, (key, sampler)) in bindings.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: 1 + index as u32 * 2,
                resource: wgpu::BindingResource::TextureView(&self.images[key].view),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 2 + index as u32 * 2,
                resource: wgpu::BindingResource::Sampler(&self.samplers[sampler]),
            });
        }
        Ok(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glTF material bind group"),
            layout: &self.material_layout,
            entries: &entries,
        }))
    }

    fn ensure_image(
        &mut self,
        image: &Arc<flex_model::Image>,
        srgb: bool,
    ) -> Result<(usize, bool), String> {
        let key = (Arc::as_ptr(image) as usize, srgb);
        if self.images.contains_key(&key) {
            return Ok(key);
        }
        let limit = self.device.limits().max_texture_dimension_2d;
        let expected = (image.width as usize)
            .checked_mul(image.height as usize)
            .and_then(|n| n.checked_mul(4));
        if image.width == 0
            || image.height == 0
            || image.width > limit
            || image.height > limit
            || expected != Some(image.rgba8.len())
        {
            return Err(format!(
                "Imagen inválida o mayor que el límite GPU {limit}: {}x{}",
                image.width, image.height
            ));
        }
        let mip_levels = u32::BITS - image.width.max(image.height).leading_zeros();
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(if srgb {
                "glTF image sRGB"
            } else {
                "glTF image linear"
            }),
            size: wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if srgb {
                wgpu::TextureFormat::Rgba8UnormSrgb
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut width = image.width;
        let mut height = image.height;
        let mut pixels = std::borrow::Cow::Borrowed(image.rgba8.as_slice());
        for level in 0..mip_levels {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            if level + 1 < mip_levels {
                let (next_width, next_height, next) = downsample(&pixels, width, height, srgb);
                width = next_width;
                height = next_height;
                pixels = std::borrow::Cow::Owned(next);
            }
        }
        let view = texture.create_view(&Default::default());
        self.images.insert(
            key,
            CachedImage {
                source: Arc::downgrade(image),
                _texture: texture,
                view,
            },
        );
        Ok(key)
    }

    fn ensure_sampler(&mut self, sampler: flex_model::Sampler) {
        let wrap = |mode| match mode {
            flex_model::WrapMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
            flex_model::WrapMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
            flex_model::WrapMode::Repeat => wgpu::AddressMode::Repeat,
        };
        let filter = |mode| match mode {
            flex_model::FilterMode::Nearest => wgpu::FilterMode::Nearest,
            flex_model::FilterMode::Linear => wgpu::FilterMode::Linear,
        };
        self.samplers.entry(sampler).or_insert_with(|| {
            self.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("glTF sampler"),
                address_mode_u: wrap(sampler.wrap_s),
                address_mode_v: wrap(sampler.wrap_t),
                mag_filter: filter(sampler.mag_filter),
                min_filter: filter(sampler.min_filter),
                mipmap_filter: match sampler.mipmap_filter {
                    flex_model::FilterMode::Nearest => wgpu::MipmapFilterMode::Nearest,
                    flex_model::FilterMode::Linear => wgpu::MipmapFilterMode::Linear,
                },
                lod_max_clamp: if sampler.use_mipmaps { 32.0 } else { 0.0 },
                ..Default::default()
            })
        });
    }

    fn encode_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        camera: &wgpu::BindGroup,
        counts: SceneCounts,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.035,
                        g: 0.055,
                        b: 0.09,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, camera, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(0..INDICES.len() as u32, 0, 0..counts.boxes);
        for (key, instance) in counts.meshes {
            let mesh = &self.meshes[&key];
            if counts.lit
                && let Some(primitives) = &mesh.lit_primitives
            {
                pass.set_pipeline(&self.lit_pipeline);
                pass.set_bind_group(0, camera, &[]);
                pass.set_bind_group(1, &self.light_bind_group, &[]);
                for primitive in primitives {
                    pass.set_bind_group(2, &primitive.material, &[]);
                    pass.set_vertex_buffer(0, primitive.vertices.slice(..));
                    pass.draw(0..primitive.vertex_count, instance..instance + 1);
                }
            } else {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, camera, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.draw(0..mesh.vertex_count, instance..instance + 1);
            }
        }
        if !counts.blobs.is_empty() {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, camera, &[]);
            pass.set_vertex_buffer(0, self.blob_vertices.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (range, instance) in counts.blobs {
                pass.draw(range, instance..instance + 1);
            }
        }
        if counts.lines != 0 {
            pass.set_pipeline(&self.line_pipeline);
            pass.set_vertex_buffer(0, self.lines.slice(..));
            pass.draw(0..counts.lines, 0..1);
        }
    }

    /// Renders the given scene state once into a bounded offscreen target and reads color
    /// (and optionally depth) back to the CPU. Resources live only for this call, so there
    /// is no readback cost when capture is unused. Never presents nor touches physics.
    pub fn capture(
        &mut self,
        poses: &[BoxPose],
        floor: Option<BoxPose>,
        debug_lines: &[DebugLine],
        lighting: Option<&flex_scene::Lighting>,
        [width, height]: [u32; 2],
        include_depth: bool,
    ) -> Result<CaptureOutput, CaptureError> {
        let failed = CaptureError::Failed;
        let max_side = CAPTURE_MAX_SIDE.min(self.device.limits().max_texture_dimension_2d);
        if width == 0 || height == 0 || width > max_side || height > max_side {
            return Err(failed(format!(
                "dimensiones de captura {width}x{height} fuera de 1..={max_side}"
            )));
        }
        if self.size.width == 0 || self.size.height == 0 {
            return Err(failed("la ventana no tiene superficie".into()));
        }
        let bgra = match self.surface_format {
            wgpu::TextureFormat::Bgra8UnormSrgb => true,
            wgpu::TextureFormat::Rgba8UnormSrgb => false,
            other => {
                return Err(failed(format!(
                    "formato de surface {other:?} sin readback RGBA8 sRGB"
                )));
            }
        };
        let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let result = self.encode_capture(
            poses,
            floor,
            debug_lines,
            lighting,
            [width, height],
            include_depth,
        );
        let errors = [
            pollster::block_on(validation.pop()),
            pollster::block_on(memory.pop()),
        ];
        if let Some(error) = errors.into_iter().flatten().next() {
            return Err(failed(format!("error GPU durante la captura: {error}")));
        }
        let (submission, color_buffer, depth_buffer) = result.map_err(failed)?;
        let row = padded_row(width) as usize;
        let color_slice = color_buffer.slice(..);
        let depth_slice = depth_buffer.as_ref().map(|b| b.slice(..));
        let (sender, receiver) = std::sync::mpsc::channel();
        for slice in std::iter::once(color_slice).chain(depth_slice) {
            let sender = sender.clone();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = sender.send(r);
            });
        }
        drop(sender);
        match self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(CAPTURE_TIMEOUT),
        }) {
            Ok(_) => {}
            Err(wgpu::PollError::Timeout) => {
                return Err(CaptureError::Timeout(format!(
                    "la GPU no completó la captura en {} s",
                    CAPTURE_TIMEOUT.as_secs()
                )));
            }
            Err(error) => return Err(failed(format!("espera de GPU fallida: {error}"))),
        }
        for _ in 0..1 + usize::from(depth_buffer.is_some()) {
            match receiver.try_recv() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    return Err(failed(format!("mapeo de readback fallido: {error}")));
                }
                Err(_) => {
                    return Err(CaptureError::Timeout(
                        "el readback no se mapeó tras completar la GPU".into(),
                    ));
                }
            }
        }
        let tight = width as usize * 4;
        let mut rgba = Vec::with_capacity(tight * height as usize);
        {
            let mapped = color_slice
                .get_mapped_range()
                .map_err(|e| failed(format!("readback de color ilegible: {e}")))?;
            for line in mapped.chunks_exact(row).take(height as usize) {
                for px in line[..tight].as_chunks::<4>().0 {
                    let [r, g, b] = if bgra {
                        [px[2], px[1], px[0]]
                    } else {
                        [px[0], px[1], px[2]]
                    };
                    // The window presents opaquely; stored alpha only reflects line blending.
                    rgba.extend_from_slice(&[r, g, b, 255]);
                }
            }
        }
        color_buffer.unmap();
        let depth = match (&depth_buffer, depth_slice) {
            (Some(buffer), Some(slice)) => {
                let mut values = Vec::with_capacity(width as usize * height as usize);
                {
                    let mapped = slice
                        .get_mapped_range()
                        .map_err(|e| failed(format!("readback de depth ilegible: {e}")))?;
                    for line in mapped.chunks_exact(row).take(height as usize) {
                        values.extend(
                            line[..tight]
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .map(|b| f32::from_le_bytes(*b)),
                        );
                    }
                }
                buffer.unmap();
                Some(values)
            }
            _ => None,
        };
        Ok(CaptureOutput { rgba, depth })
    }

    #[allow(clippy::type_complexity)]
    fn encode_capture(
        &mut self,
        poses: &[BoxPose],
        floor: Option<BoxPose>,
        debug_lines: &[DebugLine],
        lighting: Option<&flex_scene::Lighting>,
        [width, height]: [u32; 2],
        include_depth: bool,
    ) -> Result<(wgpu::SubmissionIndex, wgpu::Buffer, Option<wgpu::Buffer>), String> {
        let counts = self.prepare_scene(poses, floor, debug_lines, lighting)?;
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let target = |label, format| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let color = target("capture color", self.surface_format);
        let depth = target("capture depth", DEPTH_FORMAT);
        // Same framing as the window: the projection follows the window aspect, not the
        // rounded capture size.
        let camera = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("capture camera"),
                contents: bytemuck::cast_slice(
                    &camera_matrix(self.size.width, self.size.height, self.camera_focus_x)
                        .to_cols_array(),
                ),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let camera_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("capture camera bind group"),
            layout: &self.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let row = padded_row(width);
        let readback = |label| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: u64::from(row) * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        };
        let color_buffer = readback("capture color readback");
        let depth_buffer = include_depth.then(|| readback("capture depth readback"));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("capture encoder"),
            });
        self.encode_scene(
            &mut encoder,
            &color.create_view(&Default::default()),
            &depth.create_view(&Default::default()),
            &camera_group,
            counts,
        );
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(row),
            rows_per_image: Some(height),
        };
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &color_buffer,
                layout,
            },
            extent,
        );
        if let Some(buffer) = &depth_buffer {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    aspect: wgpu::TextureAspect::DepthOnly,
                    ..depth.as_image_copy()
                },
                wgpu::TexelCopyBufferInfo { buffer, layout },
                extent,
            );
        }
        let submission = self.queue.submit([encoder.finish()]);
        Ok((submission, color_buffer, depth_buffer))
    }
}

fn light_uniform(lighting: &flex_scene::Lighting, focus_x: f32) -> Result<LightUniform, String> {
    let direction = Vec3::from_array(lighting.directional.direction);
    let scale = direction.abs().max_element();
    let values = lighting
        .directional
        .color
        .iter()
        .chain(lighting.ambient.color.iter())
        .copied()
        .chain([lighting.directional.intensity, lighting.ambient.intensity]);
    if !direction.is_finite()
        || scale == 0.0
        || values
            .into_iter()
            .any(|value| !value.is_finite() || value < 0.0)
    {
        return Err("Iluminación no finita o fuera de rango".into());
    }
    let direction = Vec3::from_array(lighting.directional.direction.map(|value| value / scale))
        .normalize()
        .to_array();
    let radiance = |color: [f32; 3], intensity: f32| {
        color.map(|component| {
            (f64::from(component) * f64::from(intensity)).min(f64::from(f32::MAX) / 1_000_000.0)
                as f32
        })
    };
    let key = radiance(lighting.directional.color, lighting.directional.intensity);
    let ambient = radiance(lighting.ambient.color, lighting.ambient.intensity);
    let eye = camera_eye(focus_x);
    Ok(LightUniform {
        direction: [direction[0], direction[1], direction[2], 0.0],
        directional_radiance: [key[0], key[1], key[2], 0.0],
        ambient_radiance: [ambient[0], ambient[1], ambient[2], 0.0],
        camera: [eye[0], eye[1], eye[2], 1.0],
    })
}

fn downsample(pixels: &[u8], width: u32, height: u32, srgb: bool) -> (u32, u32, Vec<u8>) {
    let next_width = (width / 2).max(1);
    let next_height = (height / 2).max(1);
    let mut output = vec![0; next_width as usize * next_height as usize * 4];
    for y in 0..next_height {
        let y0 = y * height / next_height;
        let y1 = (y + 1) * height / next_height;
        for x in 0..next_width {
            let x0 = x * width / next_width;
            let x1 = (x + 1) * width / next_width;
            let samples = ((x1 - x0) * (y1 - y0)) as f32;
            let mut sum = [0.0_f32; 4];
            for source_y in y0..y1 {
                for source_x in x0..x1 {
                    let offset = ((source_y * width + source_x) * 4) as usize;
                    for channel in 0..4 {
                        let value = f32::from(pixels[offset + channel]) / 255.0;
                        sum[channel] += if srgb && channel < 3 {
                            if value <= 0.04045 {
                                value / 12.92
                            } else {
                                ((value + 0.055) / 1.055).powf(2.4)
                            }
                        } else {
                            value
                        };
                    }
                }
            }
            let offset = ((y * next_width + x) * 4) as usize;
            for channel in 0..4 {
                let linear = sum[channel] / samples;
                let encoded = if srgb && channel < 3 {
                    if linear <= 0.0031308 {
                        12.92 * linear
                    } else {
                        1.055 * linear.powf(1.0 / 2.4) - 0.055
                    }
                } else {
                    linear
                };
                output[offset + channel] = (encoded.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    (next_width, next_height, output)
}

fn dynamic_buffer<T>(device: &wgpu::Device, label: &str, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (capacity * std::mem::size_of::<T>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn camera_matrix(width: u32, height: u32, focus_x: f32) -> Mat4 {
    let half_height = CAMERA_HALF_HEIGHT;
    let half_width = half_height * width as f32 / height as f32;
    let projection = Mat4::orthographic_rh(
        -half_width,
        half_width,
        -half_height,
        half_height,
        CAMERA_NEAR,
        CAMERA_FAR,
    );
    let view = Mat4::look_at_rh(
        Vec3::from_array(camera_eye(focus_x)),
        Vec3::from_array(camera_target(focus_x)),
        Vec3::Y,
    );
    projection * view
}

fn create_depth(device: &wgpu::Device, size: PhysicalSize<u32>) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("scene depth"),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_rows_are_padded_for_buffer_copies() {
        assert_eq!(padded_row(1), 256);
        assert_eq!(padded_row(64), 256);
        assert_eq!(padded_row(65), 512);
        assert_eq!(padded_row(256), 1024);
    }

    #[test]
    fn lateral_camera_preserves_aspect_axes_and_depth() {
        let camera = camera_matrix(1280, 720, 0.0);
        assert_eq!(camera, camera_matrix(1920, 1080, 0.0));
        assert_eq!(camera_eye(0.0), CAMERA_EYE);
        assert_eq!(camera_target(0.0), CAMERA_TARGET);
        assert_eq!(view_half_width(1280, 720), Some(4.0 * 1280.0 / 720.0));
        assert_eq!(view_half_width(0, 720), None);
        let focused = camera_matrix(1280, 720, 5.0);
        assert_eq!(camera_eye(5.0), [5.0, CAMERA_EYE[1], CAMERA_EYE[2]]);
        assert_eq!(
            camera_target(5.0),
            [5.0, CAMERA_TARGET[1], CAMERA_TARGET[2]]
        );
        for point in [Vec3::new(0.0, 2.0, 0.0), Vec3::new(-1.5, 3.0, 1.0)] {
            let moved = focused.project_point3(point + Vec3::X * 5.0);
            assert!((moved - camera.project_point3(point)).length() < 1e-5);
        }
        let center = camera.project_point3(Vec3::new(0.0, 2.0, 0.0));
        let right = camera.project_point3(Vec3::new(1.0, 2.0, 0.0));
        let up = camera.project_point3(Vec3::new(0.0, 3.0, 0.0));
        let near = camera.project_point3(Vec3::new(0.0, 2.0, 1.0));
        assert!(right.x > center.x && up.y > center.y);
        assert!(near.z < center.z && near.z >= 0.0 && center.z <= 1.0);
        assert!(((right.x - center.x) * (1280.0 / 720.0) - (up.y - center.y)).abs() < 1e-6);
    }

    #[test]
    fn mipmaps_average_srgb_in_linear_space_and_preserve_odd_edges() {
        let pixels = [
            0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255,
        ];
        assert_eq!(downsample(&pixels, 2, 2, false), (1, 1, vec![128; 4]));
        assert_eq!(
            downsample(&pixels, 2, 2, true),
            (1, 1, vec![188, 188, 188, 128])
        );
        assert_eq!(
            downsample(
                &[0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255],
                3,
                1,
                false
            ),
            (1, 1, vec![85, 85, 85, 255])
        );
    }

    #[test]
    fn lit_instances_use_the_inverse_transpose_under_nonuniform_scale() {
        let model = Mat4::from_scale_rotation_translation(
            Vec3::new(2.0, 1.0, 0.5),
            Quat::from_rotation_z(0.3),
            Vec3::new(2.0, 3.0, 4.0),
        );
        let instance = Instance::new(model, [1.0; 4], true).unwrap();
        let columns = instance
            .normal
            .map(|column| [column[0], column[1], column[2]]);
        let actual = Mat3::from_cols_array_2d(&columns);
        let normal = Vec3::new(1.0, 1.0, 1.0).normalize();
        let transformed = (actual * normal).normalize();
        let expected = (Mat3::from_mat4(model).inverse().transpose() * normal).normalize();
        assert!((transformed - expected).length() < 1e-6);
        assert!((transformed - (Mat3::from_mat4(model) * normal).normalize()).length() > 0.5);
        assert!(Instance::new(Mat4::from_scale(Vec3::new(1.0, 0.0, 1.0)), [1.0; 4], true).is_err());
    }

    #[test]
    fn lighting_normalizes_extreme_finite_directions() {
        let mut lighting = flex_scene::Lighting {
            directional: flex_scene::DirectionalLight {
                direction: [f32::from_bits(1), 0.0, 0.0],
                color: [1.0; 3],
                intensity: 1.0,
            },
            ambient: flex_scene::AmbientLight {
                color: [1.0; 3],
                intensity: 0.5,
            },
        };
        assert_eq!(
            light_uniform(&lighting, 0.0).unwrap().direction,
            [1.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(
            light_uniform(&lighting, 3.0).unwrap().camera,
            [3.0, 2.0, 8.0, 1.0]
        );
        lighting.directional.direction = [f32::MAX, -f32::MAX, 0.0];
        let normalized = light_uniform(&lighting, 0.0).unwrap().direction;
        assert!((normalized[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert!((normalized[1] + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    }

    #[cfg(windows)]
    fn checker_model() -> flex_model::Model {
        use serde_json::json;

        let positions = [
            [-0.8_f32, -1.2, -0.4],
            [0.8, -1.2, 0.4],
            [0.8, 1.2, 0.4],
            [-0.8, 1.2, -0.4],
        ];
        let normal = Vec3::new(-0.5, 0.0, 1.0).normalize().to_array();
        let normals = [normal; 4];
        let uvs = [[0.0_f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let indices = [0_u16, 1, 2, 0, 2, 3];
        let mut bin = Vec::new();
        for value in positions
            .iter()
            .flatten()
            .chain(normals.iter().flatten())
            .chain(uvs.iter().flatten())
        {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        bin.extend(indices.into_iter().flat_map(u16::to_le_bytes));
        let checker: Vec<u8> = (0..8)
            .flat_map(|y| {
                (0..8).flat_map(move |x| {
                    let c = if (x / 2 + y / 2) % 2 == 0 { 32 } else { 240 };
                    [c, c, c, 255]
                })
            })
            .collect();
        let png = flex_agent::media::encode_png(8, 8, &checker);
        let document = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "name": "Checker", "mesh": 0, "scale": [2, 1, 1] }],
            "meshes": [{ "primitives": [{
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                "indices": 3, "material": 0
            }]}],
            "materials": [{
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.8, 0.8, 0.8, 1],
                    "baseColorTexture": { "index": 0 },
                    "metallicFactor": 0,
                    "roughnessFactor": 0.7
                }
            }],
            "textures": [{ "source": 0, "sampler": 0 }],
            "images": [{ "uri": "checker.png" }],
            "samplers": [{ "magFilter": 9728, "minFilter": 9728 }],
            "buffers": [{ "uri": "mesh.bin", "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 48 },
                { "buffer": 0, "byteOffset": 48, "byteLength": 48 },
                { "buffer": 0, "byteOffset": 96, "byteLength": 32 },
                { "buffer": 0, "byteOffset": 128, "byteLength": 12 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3" },
                { "bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2" },
                { "bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR" }
            ]
        });
        flex_model::parse(
            &serde_json::to_vec(&document).unwrap(),
            &mut |uri| match uri {
                "mesh.bin" => Ok(bin.clone()),
                "checker.png" => Ok(png.clone()),
                _ => Err(format!("unexpected fixture URI: {uri}")),
            },
        )
        .unwrap()
    }

    #[cfg(windows)]
    fn render_only_arm(poses: &[BoxPose], rgba: [u8; 4], metallic_factor: f32) -> Vec<BoxPose> {
        let mut result = poses.to_vec();
        let pose = result
            .iter_mut()
            .find(|pose| pose.render_mesh.is_some())
            .unwrap();
        let mut mesh = pose.render_mesh.as_ref().unwrap().as_ref().clone();
        let primitive = &mut mesh.render_primitives[0];
        let material = primitive.material.as_mut().unwrap();
        material.base_color_texture = None;
        material.metallic_factor = metallic_factor;
        material.roughness_factor = 1.0;
        material.metallic_roughness_texture = Some(flex_model::TextureReference {
            index: 0,
            tex_coord: 0,
        });
        material.occlusion_texture = Some(flex_model::OcclusionTextureReference {
            index: 0,
            tex_coord: 0,
            strength: 1.0,
        });
        primitive.textures = vec![flex_model::Texture {
            image: Arc::new(flex_model::Image {
                width: 1,
                height: 1,
                rgba8: rgba.to_vec(),
            }),
            sampler: flex_model::Sampler::default(),
        }]
        .into();
        pose.render_mesh = Some(Arc::new(mesh));
        result
    }

    #[cfg(windows)]
    fn changed_pixels(a: &[u8], b: &[u8]) -> usize {
        assert_eq!(a.len(), b.len());
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(a, b)| (0..3).any(|channel| a[channel].abs_diff(b[channel]) >= 8))
            .count()
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "necesita Vulkan y escritorio interactivo"]
    fn paused_vulkan_checker_lighting_and_arm_channels() {
        use winit::platform::windows::EventLoopBuilderExtWindows;

        let model = checker_model();
        let normal = Vec3::from_array(model.meshes[0].render_primitives[0].normals[0]);
        let expected = Vec3::new(-0.25, 0.0, 1.0).normalize();
        assert!(
            (normal - expected).length() < 1e-5,
            "normal horneada: {normal:?}"
        );
        let document = serde_json::json!({
            "format": "flex-scene", "version": 1,
            "bodies": [{ "id": "probe", "center": [-4, 2, 0] }],
            "meshes": [{ "id": "checker", "center": [0, 2, 0], "model": "checker.gltf" }],
            "lighting": {
                "directional": { "direction": [0.25, 0, -1], "color": [1, 1, 1], "intensity": 2 },
                "ambient": { "color": [1, 1, 1], "intensity": 0.3 }
            }
        });
        let scene =
            flex_scene::parse_with_models(&serde_json::to_vec(&document).unwrap(), &mut |uri| {
                assert_eq!(uri, "checker.gltf");
                Ok(model.clone())
            })
            .unwrap();
        let lighting = *scene.lighting().unwrap();
        let mut physics = crate::scene::PhysicalScene::new().unwrap();
        physics.set_paused(true, Instant::now());
        physics
            .load_document(scene, "checker".into(), None, Instant::now())
            .unwrap();
        let before = physics.snapshot().unwrap();
        let clock = physics.physics_clock();
        let poses = physics.poses().unwrap();
        let mut neutral = poses.clone();
        let neutral_pose = neutral
            .iter_mut()
            .find(|pose| pose.render_mesh.is_some())
            .unwrap();
        let mut neutral_mesh = neutral_pose.render_mesh.as_ref().unwrap().as_ref().clone();
        neutral_mesh.render_primitives[0]
            .material
            .as_mut()
            .unwrap()
            .base_color_texture = None;
        neutral_pose.render_mesh = Some(Arc::new(neutral_mesh));
        let mut key_off = lighting;
        key_off.directional.intensity = 0.0;
        assert!(key_off.ambient.intensity > 0.0);

        let mut event_loop = winit::event_loop::EventLoop::<crate::AppEvent>::with_user_event();
        event_loop.with_any_thread(true);
        let event_loop = event_loop.build().unwrap();
        #[allow(deprecated)]
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_inner_size(PhysicalSize::new(640, 360))
                        .with_visible(false),
                )
                .unwrap(),
        );
        let mut renderer =
            pollster::block_on(Renderer::new(window, event_loop.create_proxy())).unwrap();
        let mut capture = |poses: &[BoxPose], light: Option<&flex_scene::Lighting>| {
            renderer
                .capture(
                    poses,
                    Some(physics.floor_pose()),
                    &[],
                    light,
                    [640, 360],
                    false,
                )
                .unwrap()
                .rgba
        };
        let mut legacy_reference = poses.clone();
        legacy_reference
            .iter_mut()
            .find(|pose| pose.render_mesh.is_some())
            .unwrap()
            .render_mesh = None;
        assert_eq!(capture(&poses, None), capture(&legacy_reference, None));
        let boxes: Vec<_> = poses
            .iter()
            .filter(|pose| pose.mesh.is_none())
            .cloned()
            .collect();
        assert_eq!(capture(&boxes, None), capture(&boxes, Some(&lighting)));

        let textured = capture(&poses, Some(&lighting));
        let plain = capture(&neutral, Some(&lighting));
        let no_key = capture(&poses, Some(&key_off));
        let texture_delta = changed_pixels(&textured, &plain);
        let key_delta = changed_pixels(&textured, &no_key);

        let ao_dark = capture(
            &render_only_arm(&poses, [0, 128, 0, 255], 0.0),
            Some(&key_off),
        );
        let ao_light = capture(
            &render_only_arm(&poses, [255, 128, 0, 255], 0.0),
            Some(&key_off),
        );
        let rough_smooth = capture(
            &render_only_arm(&poses, [255, 32, 255, 255], 1.0),
            Some(&lighting),
        );
        let rough_rough = capture(
            &render_only_arm(&poses, [255, 224, 255, 255], 1.0),
            Some(&lighting),
        );
        let dielectric = capture(
            &render_only_arm(&poses, [255, 128, 0, 255], 1.0),
            Some(&lighting),
        );
        let metal = capture(
            &render_only_arm(&poses, [255, 128, 255, 255], 1.0),
            Some(&lighting),
        );
        let ao_delta = changed_pixels(&ao_dark, &ao_light);
        let rough_delta = changed_pixels(&rough_smooth, &rough_rough);
        let metal_delta = changed_pixels(&dielectric, &metal);
        eprintln!(
            "TEST-013 640x360 pixels >=8/255: texture={texture_delta}, key={key_delta}, ARM_R={ao_delta}, ARM_G={rough_delta}, ARM_B={metal_delta}"
        );
        for (name, count) in [
            ("texture", texture_delta),
            ("key", key_delta),
            ("ARM R", ao_delta),
            ("ARM G", rough_delta),
            ("ARM B", metal_delta),
        ] {
            assert!(count >= 100, "{name}: solo {count} píxeles cambiaron");
        }
        assert_eq!(physics.physics_clock(), clock);
        assert_eq!(physics.snapshot().unwrap(), before);
    }
}
