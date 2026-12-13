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
pub const GRATE_COLOR: [f32; 4] = [0.35, 0.72, 0.85, 1.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PerspectiveCamera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub fov_y_radians: f32,
    pub ortho_half_height: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderVisuals<'a> {
    pub lighting: Option<&'a flex_scene::Lighting>,
    pub theme: flex_scene::VisualTheme,
    pub time_seconds: f32,
    pub point_lights: &'a [crate::diorama::PointLight],
    pub bounds_x: [f32; 2],
    pub perspective: Option<PerspectiveCamera>,
}

impl Default for RenderVisuals<'_> {
    fn default() -> Self {
        Self {
            lighting: None,
            theme: flex_scene::VisualTheme::Classic,
            time_seconds: 0.0,
            point_lights: &[],
            bounds_x: [-16.0, 16.0],
            perspective: None,
        }
    }
}

/// World-space box pose in metres; rotation is a unit quaternion in x/y/z/w order.
/// With `mesh`, the triangles are drawn in body space at scale 1 and `half_extents`
/// is informational only.
#[derive(Clone, Debug)]
pub struct BoxPose {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub half_extents: [f32; 3],
    pub color: Option<[f32; 4]>,
    pub mesh: Option<Arc<MeshShape>>,
    pub render_mesh: Option<Arc<flex_model::Mesh>>,
    pub blob: Option<BlobMesh>,
    pub material: crate::diorama::SurfaceMaterial,
    pub shape: crate::diorama::DioramaShape,
    pub emissive: f32,
    pub casts_shadow: bool,
}

#[derive(Clone, Debug)]
pub struct BlobMesh {
    pub vertices: Vec<BlobVertex>,
    pub color: [f32; 4],
    pub liquid: bool,
    pub heavy: bool,
    pub facing_x: f32,
    pub no_shader_eyes: bool,
}

impl Default for BlobMesh {
    fn default() -> Self {
        Self {
            vertices: Vec::new(),
            color: [0.36, 0.82, 0.52, 1.0],
            liquid: false,
            heavy: false,
            facing_x: 1.0,
            no_shader_eyes: false,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct BlobVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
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
            material: crate::diorama::SurfaceMaterial::Crate,
            shape: crate::diorama::DioramaShape::BeveledBox,
            emissive: 0.0,
            casts_shadow: true,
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
    blob: Option<(u32, u32)>,
    lit: bool,
    diorama: Option<DioramaCounts>,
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

/// Lateral camera parameters used by `camera_matrix`.
pub const CAMERA_EYE: [f32; 3] = [0.0, 2.0, 8.0];
pub const CAMERA_TARGET: [f32; 3] = [0.0, 2.0, 0.0];
pub const CAMERA_HALF_HEIGHT: f32 = 4.0;
pub const CAMERA_NEAR: f32 = 0.1;
pub const CAMERA_FAR: f32 = 100.0;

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
    blob_vertices: wgpu::Buffer,
    blob_vertex_capacity: usize,
    meshes: HashMap<(usize, usize), MeshBuffer>,
    images: HashMap<(usize, bool), CachedImage>,
    samplers: HashMap<flex_model::Sampler, wgpu::Sampler>,
    white_image: Arc<flex_model::Image>,
    normal_image: Arc<flex_model::Image>,
    lines: wgpu::Buffer,
    line_capacity: usize,
    camera: wgpu::Buffer,
    camera_focus_x: f32,
    camera_layout: wgpu::BindGroupLayout,
    camera_bind_group: wgpu::BindGroup,
    light: wgpu::Buffer,
    light_bind_group: wgpu::BindGroup,
    material_layout: wgpu::BindGroupLayout,
    diorama: DioramaRenderer,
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
        let blob_vertices = dynamic_buffer::<Vertex>(&device, "blob vertices", 1);
        let lines = dynamic_buffer::<LineVertex>(&device, "debug lines", 2);
        let diorama = DioramaRenderer::new(
            &adapter,
            &device,
            &queue,
            &shader,
            &lit_layout,
            &pipeline_layout,
            format,
        );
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
            blob_vertices,
            blob_vertex_capacity: 1,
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
            camera,
            camera_focus_x: 0.0,
            camera_layout,
            camera_bind_group,
            light,
            light_bind_group,
            material_layout,
            diorama,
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
            self.diorama.targets = None;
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
        self.diorama
            .resize_targets(&self.device, &self.queue, size.width, size.height);
        self.queue.write_buffer(
            &self.camera,
            0,
            bytemuck::cast_slice(
                &camera_matrix(size.width, size.height, self.camera_focus_x).to_cols_array(),
            ),
        );
        Ok(())
    }

    pub fn set_camera_focus_x(&mut self, focus_x: f32) -> Result<(), String> {
        if !focus_x.is_finite() {
            return Err("El foco de cámara no es finito".into());
        }
        if self.camera_focus_x != focus_x {
            self.camera_focus_x = focus_x;
            if self.size.width > 0 && self.size.height > 0 {
                self.queue.write_buffer(
                    &self.camera,
                    0,
                    bytemuck::cast_slice(
                        &camera_matrix(self.size.width, self.size.height, focus_x).to_cols_array(),
                    ),
                );
            }
        }
        Ok(())
    }

    pub fn camera_pose(&self) -> ([f32; 3], [f32; 3]) {
        (
            [self.camera_focus_x, CAMERA_EYE[1], CAMERA_EYE[2]],
            [self.camera_focus_x, CAMERA_TARGET[1], CAMERA_TARGET[2]],
        )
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
    #[allow(dead_code)]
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
        self.render_with_visuals(
            poses,
            floor,
            debug_lines,
            RenderVisuals {
                lighting,
                ..Default::default()
            },
            overlay,
        )
    }

    /// Encode the scene with theme visuals then allow a tools layer to append its own pass.
    pub fn render_with_visuals<F>(
        &mut self,
        poses: &[BoxPose],
        floor: Option<BoxPose>,
        debug_lines: &[DebugLine],
        visuals: RenderVisuals<'_>,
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
        let counts = self.prepare_scene(poses, floor, debug_lines, visuals)?;
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("scene encoder"),
            });
        if counts.diorama.is_some() {
            let targets = self
                .diorama
                .targets
                .as_ref()
                .expect("nonzero surface has diorama targets");
            self.encode_diorama_scene(
                &mut encoder,
                &view,
                targets,
                &self.camera_bind_group,
                &self.diorama.frame_bind_group,
                &counts,
            );
        } else {
            let depth = self.depth.as_ref().expect("nonzero surface has depth");
            self.encode_scene(&mut encoder, &view, depth, &self.camera_bind_group, &counts);
        }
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
        visuals: RenderVisuals<'_>,
    ) -> Result<SceneCounts, String> {
        struct BlobPoseData {
            blob: BlobMesh,
            position: [f32; 3],
            rotation: [f32; 4],
            half_extents: [f32; 3],
            scale: [f32; 3],
        }
        let lighting = visuals.lighting;
        let is_diorama = visuals.theme == flex_scene::VisualTheme::Diorama;
        let mut objects = Vec::with_capacity(poses.len() + 1);
        let mut mesh_objects = Vec::new();
        let mut mesh_draws = Vec::new();
        let mut blobs_data: Vec<BlobPoseData> = Vec::new();
        let mut diorama_props: Vec<crate::diorama::DioramaProp> = Vec::new();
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
        } else if is_diorama {
            self.queue.write_buffer(
                &self.light,
                0,
                bytemuck::bytes_of(&diorama_default_gltf_light(self.camera_focus_x)),
            );
        }
        let floor = floor.unwrap_or(BoxPose {
            position: [0.0, -0.15, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            half_extents: [6.0, 0.15, 2.0],
            material: crate::diorama::SurfaceMaterial::StoneFloor,
            ..Default::default()
        });
        let floor_rot = Quat::from_array(floor.rotation);
        let floor_pos = Vec3::from_array(floor.position);
        let floor_scale = Vec3::from_array(floor.half_extents) * 2.0;
        let floor_model = Mat4::from_scale_rotation_translation(floor_scale, floor_rot, floor_pos);
        if is_diorama {
            let vis_half = [
                floor.half_extents[0],
                floor.half_extents[1] + 1.0,
                floor.half_extents[2],
            ];
            let vis_pos = Vec3::new(floor.position[0], floor.position[1] - 1.0, floor.position[2]);
            let vis_model =
                Mat4::from_scale_rotation_translation(Vec3::from_array(vis_half) * 2.0, floor_rot, vis_pos);
            diorama_props.push(crate::diorama::DioramaProp {
                transform: vis_model,
                half_extents: vis_half,
                color: floor.color.unwrap_or([0.22, 0.19, 0.15, 1.0]),
                material: crate::diorama::SurfaceMaterial::StoneFloor,
                shape: crate::diorama::DioramaShape::BeveledBox,
                emissive: 0.0,
                fog_boost: 0.0,
                casts_shadow: false,
            });
        } else {
            objects.push(Instance::new(floor_model, [0.16, 0.32, 0.24, 1.0], false)?);
        }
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
            let model = Mat4::from_scale_rotation_translation(
                scale,
                orientation,
                Vec3::from_array(pose.position),
            );
            let color = pose.color.unwrap_or(if index % 2 == 0 {
                [0.95, 0.31, 0.08, 1.0]
            } else {
                [0.08, 0.42, 0.95, 1.0]
            });
            let instance = Instance::new(
                model,
                color,
                (lighting.is_some() || is_diorama) && pose.render_mesh.is_some(),
            )?;
            if let Some(blob) = &pose.blob {
                if blob.vertices.is_empty()
                    || blob.vertices.iter().any(|vertex| {
                        !vertex
                            .position
                            .iter()
                            .chain(vertex.normal.iter())
                            .all(|value| value.is_finite())
                    })
                    || !blob.color.iter().all(|value| value.is_finite())
                {
                    return Err("Geometría o color del blob inválido".into());
                }
                blobs_data.push(BlobPoseData {
                    blob: blob.clone(),
                    position: pose.position,
                    rotation: pose.rotation,
                    half_extents: pose.half_extents,
                    scale: scale.to_array(),
                });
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
                    if (lighting.is_some() || is_diorama)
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
                None => {
                    if is_diorama {
                        diorama_props.push(crate::diorama::DioramaProp {
                            transform: model,
                            half_extents: pose.half_extents,
                            color,
                            material: pose.material,
                            shape: pose.shape,
                            emissive: pose.emissive,
                            fog_boost: 0.0,
                            casts_shadow: pose.casts_shadow,
                        });
                    } else {
                        objects.push(instance);
                    }
                }
            }
        }
        let box_count = u32::try_from(objects.len()).map_err(|_| "Demasiadas cajas")?;
        let mesh_count = u32::try_from(mesh_objects.len()).map_err(|_| "Demasiadas mallas")?;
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
        let mut classic_blob = None;
        let mut diorama_blobs = Vec::new();
        if is_diorama {
            for BlobPoseData {
                blob,
                position,
                rotation,
                half_extents,
                ..
            } in blobs_data
            {
                let model = Mat4::from_scale_rotation_translation(
                    Vec3::from_array(half_extents),
                    Quat::from_array(rotation),
                    Vec3::from_array(position),
                );
                diorama_blobs.push((blob, model, half_extents));
            }
        } else if let Some(BlobPoseData {
            blob,
            position,
            rotation,
            scale,
            ..
        }) = blobs_data.into_iter().next()
        {
            let model = Mat4::from_scale_rotation_translation(
                Vec3::from_array(scale),
                Quat::from_array(rotation),
                Vec3::from_array(position),
            );
            let light = Vec3::new(0.3, 0.8, 0.5).normalize();
            let vertices = blob
                .vertices
                .iter()
                .map(|vertex| Vertex {
                    position: vertex.position,
                    shade: 0.45
                        + 0.55
                            * Vec3::from_array(vertex.normal)
                                .normalize_or_zero()
                                .dot(light)
                                .abs(),
                })
                .collect::<Vec<_>>();
            let vertex_count =
                u32::try_from(vertices.len()).map_err(|_| "Blob con demasiados vértices")?;
            if vertices.len() > self.blob_vertex_capacity {
                self.blob_vertex_capacity = vertices.len().next_power_of_two();
                self.blob_vertices = dynamic_buffer::<Vertex>(
                    &self.device,
                    "blob vertices",
                    self.blob_vertex_capacity,
                );
            }
            self.queue
                .write_buffer(&self.blob_vertices, 0, bytemuck::cast_slice(&vertices));
            let instance_index = box_count
                .checked_add(mesh_count)
                .ok_or("Demasiadas instancias")?;
            objects.push(Instance::new(model, blob.color, false)?);
            classic_blob = Some((vertex_count, instance_index));
        }
        if visuals.perspective.is_some() && self.size.width > 0 && self.size.height > 0 {
            let (cam_mat, _) = view_proj_for(
                self.size.width,
                self.size.height,
                self.camera_focus_x,
                visuals.perspective,
            );
            self.queue.write_buffer(
                &self.camera,
                0,
                bytemuck::cast_slice(&cam_mat.to_cols_array()),
            );
        }
        let diorama = if is_diorama {
            let backdrop_parallax_x = if visuals.perspective.is_some() {
                0.0
            } else {
                self.camera_focus_x
            };
            diorama_props.extend(crate::diorama::build_ruin_backdrop(
                visuals.bounds_x,
                backdrop_parallax_x,
            ));
            Some(self.diorama.prepare(
                &self.device,
                &self.queue,
                &diorama_props,
                diorama_blobs,
                visuals,
                self.size,
                self.camera_focus_x,
            )?)
        } else {
            None
        };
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
            blob: classic_blob,
            lit: lighting.is_some() || is_diorama,
            diorama,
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
        counts: &SceneCounts,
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
        for &(key, instance) in &counts.meshes {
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
        if let Some((vertex_count, instance)) = counts.blob {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, camera, &[]);
            pass.set_vertex_buffer(0, self.blob_vertices.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            pass.draw(0..vertex_count, instance..instance + 1);
        }
        if counts.lines != 0 {
            pass.set_pipeline(&self.line_pipeline);
            pass.set_vertex_buffer(0, self.lines.slice(..));
            pass.draw(0..counts.lines, 0..1);
        }
    }

    fn encode_diorama_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        final_view: &wgpu::TextureView,
        targets: &DioramaTargets,
        camera: &wgpu::BindGroup,
        frame_bg: &wgpu::BindGroup,
        counts: &SceneCounts,
    ) {
        let Some(diorama_counts) = &counts.diorama else {
            return;
        };
        let d = &self.diorama;
        // 1. Directional Shadow Map (2048x2048 Depth32Float)
        {
            let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("diorama shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &d.shadow_view,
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
            shadow_pass.set_pipeline(&d.shadow_pipeline);
            shadow_pass.set_bind_group(0, &d.shadow_bind_group, &[]);
            shadow_pass.set_vertex_buffer(1, d.instances.slice(..));
            for (shape_idx, range) in diorama_counts.shapes.iter().enumerate() {
                if range.shadow_count > 0 {
                    let mesh = &d.shape_meshes[shape_idx];
                    shadow_pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    shadow_pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                    shadow_pass.draw_indexed(
                        0..mesh.index_count,
                        0,
                        range.start..range.start + range.shadow_count,
                    );
                }
            }
            if !diorama_counts.blobs.is_empty() {
                shadow_pass.set_pipeline(&d.shadow_blob_pipeline);
                shadow_pass.set_bind_group(0, &d.shadow_bind_group, &[]);
                shadow_pass.set_vertex_buffer(0, d.blob_vertices.slice(..));
                shadow_pass.set_vertex_buffer(1, d.instances.slice(..));
                for &(first_v, v_count, instance) in &diorama_counts.blobs {
                    shadow_pass.draw(first_v..first_v + v_count, instance..instance + 1);
                }
            }
        }

        // 2. Main 4x MSAA HDR Pass -> resolve into Rgba16Float resolved_view
        {
            let (color_view, resolve_target) = match &targets.msaa_view {
                Some(msaa) => (msaa, Some(&targets.resolved_view)),
                None => (&targets.resolved_view, None),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("diorama hdr pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.18,
                            g: 0.21,
                            b: 0.16,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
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
            // Sunlit Sky + God Rays
            pass.set_pipeline(&d.sky_pipeline);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.draw(0..3, 0..1);

            // Beveled procedural PBR foreground + parallax ruins
            pass.set_pipeline(&d.scene_pipeline);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.set_vertex_buffer(1, d.instances.slice(..));
            for (shape_idx, range) in diorama_counts.shapes.iter().enumerate() {
                if range.total_count > 0 {
                    let mesh = &d.shape_meshes[shape_idx];
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                    pass.draw_indexed(
                        0..mesh.index_count,
                        0,
                        range.start..range.start + range.total_count,
                    );
                }
            }

            // Optional glTF meshes inside Diorama scene
            for &(key, instance) in &counts.meshes {
                let mesh = &self.meshes[&key];
                if let Some(primitives) = &mesh.lit_primitives {
                    pass.set_pipeline(&d.lit_gltf_pipeline);
                    pass.set_bind_group(0, camera, &[]);
                    pass.set_bind_group(1, &self.light_bind_group, &[]);
                    pass.set_vertex_buffer(1, self.instances.slice(..));
                    for primitive in primitives {
                        pass.set_bind_group(2, &primitive.material, &[]);
                        pass.set_vertex_buffer(0, primitive.vertices.slice(..));
                        pass.draw(0..primitive.vertex_count, instance..instance + 1);
                    }
                } else {
                    pass.set_pipeline(&d.unlit_gltf_pipeline);
                    pass.set_bind_group(0, camera, &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.set_vertex_buffer(1, self.instances.slice(..));
                    pass.draw(0..mesh.vertex_count, instance..instance + 1);
                }
            }

            // Glossy wet slime decals anchored underneath creature on terrain & dynamic bodies
            if let Some((start, count)) = diorama_counts.slime_trails {
                let mesh = &d.shape_meshes[shape_index(crate::diorama::DioramaShape::Sphere)];
                pass.set_pipeline(&d.aura_pipeline);
                pass.set_bind_group(0, frame_bg, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, d.instances.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..mesh.index_count, 0, start..start + count);
            }

            // Glossy translucent jelly player + companion / cohesive metaball liquid
            if !diorama_counts.blobs.is_empty() {
                pass.set_pipeline(&d.jelly_pipeline);
                pass.set_bind_group(0, frame_bg, &[]);
                pass.set_vertex_buffer(0, d.blob_vertices.slice(..));
                pass.set_vertex_buffer(1, d.instances.slice(..));
                for &(first_v, v_count, instance) in &diorama_counts.blobs {
                    pass.draw(first_v..first_v + v_count, instance..instance + 1);
                }
            }

            // Stretching viscous peel filaments
            if let Some((start, count)) = diorama_counts.slime_strands {
                let mesh = &d.shape_meshes[shape_index(crate::diorama::DioramaShape::HourglassStrand)];
                pass.set_pipeline(&d.aura_pipeline);
                pass.set_bind_group(0, frame_bg, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, d.instances.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..mesh.index_count, 0, start..start + count);
            }

            // Ballistic slime droplets & peel menisci
            if let Some((start, count)) = diorama_counts.slime_droplets {
                let mesh = &d.shape_meshes[shape_index(crate::diorama::DioramaShape::Teardrop)];
                pass.set_pipeline(&d.aura_pipeline);
                pass.set_bind_group(0, frame_bg, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, d.instances.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..mesh.index_count, 0, start..start + count);
            }

            // Translucent glowing energy auras around ability pickups
            if let Some((start, count)) = diorama_counts.aura_spheres {
                let mesh = &d.shape_meshes[shape_index(crate::diorama::DioramaShape::Sphere)];
                pass.set_pipeline(&d.aura_pipeline);
                pass.set_bind_group(0, frame_bg, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, d.instances.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..mesh.index_count, 0, start..start + count);
            }

            // Translucent shimmering water volumes
            if let Some((start, count)) = diorama_counts.water_boxes {
                let mesh = &d.shape_meshes[shape_index(crate::diorama::DioramaShape::BeveledBox)];
                pass.set_pipeline(&d.aura_pipeline);
                pass.set_bind_group(0, frame_bg, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, d.instances.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..mesh.index_count, 0, start..start + count);
            }

            // Diagnostic debug lines (if enabled)
            if counts.lines != 0 {
                pass.set_pipeline(&d.line_pipeline);
                pass.set_bind_group(0, frame_bg, &[]);
                pass.set_vertex_buffer(0, self.lines.slice(..));
                pass.draw(0..counts.lines, 0..1);
            }
        }

        // 3. Multi-pass HDR Bloom (half-res ping-pong A -> B -> A -> B -> A)
        let run_post = |encoder: &mut wgpu::CommandEncoder,
                        label: &str,
                        pipeline: &wgpu::RenderPipeline,
                        bg: &wgpu::BindGroup,
                        target: &wgpu::TextureView| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        };
        run_post(
            encoder,
            "bloom extract",
            &d.bloom_extract_pipeline,
            &targets.extract_bg,
            &targets.bloom_a_view,
        );
        run_post(
            encoder,
            "bloom blur h1",
            &d.bloom_blur_pipeline,
            &targets.blur_h1_bg,
            &targets.bloom_b_view,
        );
        run_post(
            encoder,
            "bloom blur v1",
            &d.bloom_blur_pipeline,
            &targets.blur_v1_bg,
            &targets.bloom_a_view,
        );
        run_post(
            encoder,
            "bloom blur h2",
            &d.bloom_blur_pipeline,
            &targets.blur_h2_bg,
            &targets.bloom_b_view,
        );
        run_post(
            encoder,
            "bloom blur v2",
            &d.bloom_blur_pipeline,
            &targets.blur_v2_bg,
            &targets.bloom_a_view,
        );

        // 4. ACES Filmic Tone Mapping + Bloom Composite -> sRGB output
        run_post(
            encoder,
            "diorama tonemap",
            &d.tonemap_pipeline,
            &targets.tonemap_bg,
            final_view,
        );
    }

    fn encode_diorama_capture_depth(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        depth_view: &wgpu::TextureView,
        counts: &SceneCounts,
        camera_uniform_bg: &wgpu::BindGroup,
    ) {
        let Some(diorama_counts) = &counts.diorama else {
            return;
        };
        let d = &self.diorama;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("diorama capture depth pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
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
        pass.set_pipeline(&d.shadow_pipeline);
        pass.set_bind_group(0, camera_uniform_bg, &[]);
        pass.set_vertex_buffer(1, d.instances.slice(..));
        for (shape_idx, range) in diorama_counts.shapes.iter().enumerate() {
            if range.total_count > 0 {
                let mesh = &d.shape_meshes[shape_idx];
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(
                    0..mesh.index_count,
                    0,
                    range.start..range.start + range.total_count,
                );
            }
        }
        if !diorama_counts.blobs.is_empty() {
            pass.set_pipeline(&d.shadow_blob_pipeline);
            pass.set_bind_group(0, camera_uniform_bg, &[]);
            pass.set_vertex_buffer(0, d.blob_vertices.slice(..));
            pass.set_vertex_buffer(1, d.instances.slice(..));
            for &(first_v, v_count, instance) in &diorama_counts.blobs {
                pass.draw(first_v..first_v + v_count, instance..instance + 1);
            }
        }
    }

    /// Renders the given scene state once into a bounded offscreen target and reads color
    /// (and optionally depth) back to the CPU. Resources live only for this call, so there
    /// is no readback cost when capture is unused. Never presents nor touches physics.
    #[allow(dead_code)]
    pub fn capture(
        &mut self,
        poses: &[BoxPose],
        floor: Option<BoxPose>,
        debug_lines: &[DebugLine],
        lighting: Option<&flex_scene::Lighting>,
        [width, height]: [u32; 2],
        include_depth: bool,
    ) -> Result<CaptureOutput, CaptureError> {
        self.capture_with_visuals(
            poses,
            floor,
            debug_lines,
            RenderVisuals {
                lighting,
                ..Default::default()
            },
            [width, height],
            include_depth,
        )
    }

    /// Theme-aware offscreen capture; never presents nor mutates physics.
    pub fn capture_with_visuals(
        &mut self,
        poses: &[BoxPose],
        floor: Option<BoxPose>,
        debug_lines: &[DebugLine],
        visuals: RenderVisuals<'_>,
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
            visuals,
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
        visuals: RenderVisuals<'_>,
        [width, height]: [u32; 2],
        include_depth: bool,
    ) -> Result<(wgpu::SubmissionIndex, wgpu::Buffer, Option<wgpu::Buffer>), String> {
        let counts = self.prepare_scene(poses, floor, debug_lines, visuals)?;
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
        // Same framing as the window when orthographic: the projection follows the window aspect, not the
        // rounded capture size. Perspective uses the capture dimensions directly.
        let (cam_mat, _) = if visuals.perspective.is_some() {
            view_proj_for(width, height, self.camera_focus_x, visuals.perspective)
        } else {
            (
                camera_matrix(self.size.width, self.size.height, self.camera_focus_x),
                [self.camera_focus_x, CAMERA_EYE[1], CAMERA_EYE[2]],
            )
        };
        let camera = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("capture camera"),
                contents: bytemuck::cast_slice(&cam_mat.to_cols_array()),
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
        if let Some(diorama_counts) = &counts.diorama {
            let capture_targets = self
                .diorama
                .create_targets(&self.device, &self.queue, width, height);
            let frame_buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("capture diorama frame"),
                    contents: bytemuck::bytes_of(&self.diorama.build_frame_uniforms(
                        cam_mat,
                        visuals,
                        self.camera_focus_x,
                        diorama_counts.occluders,
                    )),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let frame_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("capture diorama frame bg"),
                layout: &self.diorama.frame_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: frame_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.diorama.shadow_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.diorama.shadow_sampler),
                    },
                ],
            });
            self.encode_diorama_scene(
                &mut encoder,
                &color.create_view(&Default::default()),
                &capture_targets,
                &camera_group,
                &frame_bg,
                &counts,
            );
            if include_depth {
                let cap_shadow_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("capture depth cam bg"),
                    layout: &self.diorama.shadow_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: camera.as_entire_binding(),
                    }],
                });
                self.encode_diorama_capture_depth(
                    &mut encoder,
                    &depth.create_view(&Default::default()),
                    &counts,
                    &cap_shadow_bg,
                );
            }
        } else {
            self.encode_scene(
                &mut encoder,
                &color.create_view(&Default::default()),
                &depth.create_view(&Default::default()),
                &camera_group,
                &counts,
            );
        }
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

fn light_uniform(
    lighting: &flex_scene::Lighting,
    camera_focus_x: f32,
) -> Result<LightUniform, String> {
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
    Ok(LightUniform {
        direction: [direction[0], direction[1], direction[2], 0.0],
        directional_radiance: [key[0], key[1], key[2], 0.0],
        ambient_radiance: [ambient[0], ambient[1], ambient[2], 0.0],
        camera: [camera_focus_x, CAMERA_EYE[1], CAMERA_EYE[2], 1.0],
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

fn view_proj_for(
    width: u32,
    height: u32,
    focus_x: f32,
    perspective: Option<PerspectiveCamera>,
) -> (Mat4, [f32; 3]) {
    if let Some(p) = perspective {
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let projection = if let Some(half_height) = p.ortho_half_height {
            let half_width = half_height * aspect;
            Mat4::orthographic_rh(
                -half_width,
                half_width,
                -half_height,
                half_height,
                0.1,
                140.0,
            )
        } else {
            Mat4::perspective_rh(p.fov_y_radians, aspect, 0.1, 140.0)
        };
        let view = Mat4::look_at_rh(
            Vec3::from_array(p.eye),
            Vec3::from_array(p.target),
            Vec3::Y,
        );
        (projection * view, p.eye)
    } else {
        (
            camera_matrix(width, height, focus_x),
            [focus_x, CAMERA_EYE[1], CAMERA_EYE[2]],
        )
    }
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
        Vec3::new(focus_x, CAMERA_EYE[1], CAMERA_EYE[2]),
        Vec3::new(focus_x, CAMERA_TARGET[1], CAMERA_TARGET[2]),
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

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SHADOW_SIZE: u32 = 2048;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShadowUniform {
    light_view_proj: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    light_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky_top: [f32; 4],
    sky_mid: [f32; 4],
    sky_bot: [f32; 4],
    hemi_sky: [f32; 4],
    hemi_ground: [f32; 4],
    point_pos_rad: [[f32; 4]; 4],
    point_col_int: [[f32; 4]; 4],
    occluders: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniform {
    texel_and_dir: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DioramaInstance {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    color: [f32; 4],
    extents_mat: [f32; 4],
    params: [f32; 4],
}

impl DioramaInstance {
    fn from_mat(
        model: Mat4,
        color: [f32; 4],
        extents_mat: [f32; 4],
        params: [f32; 4],
    ) -> Result<Self, String> {
        let normal = Mat3::from_mat4(model).inverse().transpose();
        if !normal.is_finite() {
            return Err("La matriz normal diorama no es finita".into());
        }
        Ok(Self {
            model: model.to_cols_array_2d(),
            normal: normal
                .to_cols_array_2d()
                .map(|c| [c[0], c[1], c[2], 0.0]),
            color,
            extents_mat,
            params,
        })
    }
}

struct ShapeMeshGpu {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

#[derive(Clone, Copy, Default)]
struct ShapeRange {
    start: u32,
    shadow_count: u32,
    total_count: u32,
}

struct DioramaCounts {
    shapes: [ShapeRange; 6],
    slime_trails: Option<(u32, u32)>,
    slime_strands: Option<(u32, u32)>,
    slime_droplets: Option<(u32, u32)>,
    aura_spheres: Option<(u32, u32)>,
    water_boxes: Option<(u32, u32)>,
    blobs: Vec<(u32, u32, u32)>,
    occluders: [[f32; 4]; 4],
}

struct DioramaTargets {
    msaa_view: Option<wgpu::TextureView>,
    resolved_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    bloom_a_view: wgpu::TextureView,
    bloom_b_view: wgpu::TextureView,
    extract_bg: wgpu::BindGroup,
    blur_h1_bg: wgpu::BindGroup,
    blur_v1_bg: wgpu::BindGroup,
    blur_h2_bg: wgpu::BindGroup,
    blur_v2_bg: wgpu::BindGroup,
    tonemap_bg: wgpu::BindGroup,
}

struct DioramaRenderer {
    msaa_samples: u32,
    shape_meshes: [ShapeMeshGpu; 6],
    instances: wgpu::Buffer,
    instance_capacity: usize,
    blob_vertices: wgpu::Buffer,
    blob_vertex_capacity: usize,
    shadow_view: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    shadow_buf: wgpu::Buffer,
    shadow_layout: wgpu::BindGroupLayout,
    shadow_bind_group: wgpu::BindGroup,
    frame_buf: wgpu::Buffer,
    frame_layout: wgpu::BindGroupLayout,
    frame_bind_group: wgpu::BindGroup,
    post_layout: wgpu::BindGroupLayout,
    post_sampler: wgpu::Sampler,
    dummy_black_view: wgpu::TextureView,
    shadow_pipeline: wgpu::RenderPipeline,
    shadow_blob_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    scene_pipeline: wgpu::RenderPipeline,
    aura_pipeline: wgpu::RenderPipeline,
    jelly_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    lit_gltf_pipeline: wgpu::RenderPipeline,
    unlit_gltf_pipeline: wgpu::RenderPipeline,
    bloom_extract_pipeline: wgpu::RenderPipeline,
    bloom_blur_pipeline: wgpu::RenderPipeline,
    tonemap_pipeline: wgpu::RenderPipeline,
    targets: Option<DioramaTargets>,
}

fn diorama_sun_dir() -> Vec3 {
    Vec3::new(0.38, -0.82, -0.42).normalize()
}

fn diorama_light_view_proj(focus_x: f32) -> Mat4 {
    let dir = diorama_sun_dir();
    let target = Vec3::new(focus_x, 2.0, 0.0);
    let eye = target - dir * 24.0;
    let proj = Mat4::orthographic_rh(-14.0, 14.0, -9.0, 9.0, 2.0, 52.0);
    let view = Mat4::look_at_rh(eye, target, Vec3::Y);
    proj * view
}

fn diorama_default_gltf_light(camera_focus_x: f32) -> LightUniform {
    let dir = diorama_sun_dir();
    LightUniform {
        direction: [dir.x, dir.y, dir.z, 0.0],
        directional_radiance: [2.2, 2.0, 1.6, 0.0],
        ambient_radiance: [0.45, 0.44, 0.38, 0.0],
        camera: [camera_focus_x, CAMERA_EYE[1], CAMERA_EYE[2], 1.0],
    }
}

fn shape_index(shape: crate::diorama::DioramaShape) -> usize {
    match shape {
        crate::diorama::DioramaShape::BeveledBox => 0,
        crate::diorama::DioramaShape::Sphere => 1,
        crate::diorama::DioramaShape::Crystal => 2,
        crate::diorama::DioramaShape::Cylinder => 3,
        crate::diorama::DioramaShape::HourglassStrand => 4,
        crate::diorama::DioramaShape::Teardrop => 5,
    }
}

impl DioramaRenderer {
    fn new(
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        classic_shader: &wgpu::ShaderModule,
        classic_lit_layout: &wgpu::PipelineLayout,
        classic_pipe_layout: &wgpu::PipelineLayout,
        surface_format: wgpu::TextureFormat,
    ) -> Self {
        let msaa_samples = if adapter
            .get_texture_format_features(HDR_FORMAT)
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4)
            && adapter
                .get_texture_format_features(DEPTH_FORMAT)
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4)
        {
            4
        } else {
            1
        };

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("diorama shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("diorama.wgsl").into()),
        });

        let upload_shape = |label: &str, data: crate::diorama::MeshData| ShapeMeshGpu {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(&data.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(&data.indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
            index_count: data.indices.len() as u32,
        };
        let shape_meshes = [
            upload_shape("diorama beveled box", crate::diorama::beveled_box_mesh()),
            upload_shape("diorama sphere", crate::diorama::sphere_mesh(16, 24)),
            upload_shape("diorama crystal", crate::diorama::crystal_mesh()),
            upload_shape("diorama cylinder", crate::diorama::cylinder_mesh(16)),
            upload_shape("diorama hourglass strand", crate::diorama::hourglass_strand_mesh(16, 12)),
            upload_shape("diorama teardrop", crate::diorama::teardrop_mesh(14, 16)),
        ];

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("diorama shadow map"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&Default::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("diorama shadow cmp sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let dummy_black = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("diorama dummy black"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &dummy_black,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[0_u8; 8],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let dummy_black_view = dummy_black.create_view(&Default::default());

        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("diorama post sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let shadow_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("diorama shadow uniform"),
            contents: bytemuck::bytes_of(&ShadowUniform::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("diorama shadow layout"),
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
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("diorama shadow bg"),
            layout: &shadow_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_buf.as_entire_binding(),
            }],
        });

        let frame_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("diorama frame uniform"),
            contents: bytemuck::bytes_of(&FrameUniforms::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("diorama frame layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("diorama frame bg"),
            layout: &frame_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });

        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("diorama post layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let mesh_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<crate::diorama::DioramaVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
        };
        let blob_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<BlobVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        };
        let inst_attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 0,
                shader_location: 3,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 16,
                shader_location: 4,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 32,
                shader_location: 5,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 48,
                shader_location: 6,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 64,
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
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 128,
                shader_location: 11,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 144,
                shader_location: 12,
            },
        ];
        let inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<DioramaInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &inst_attrs,
        };

        let shadow_pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("diorama shadow pipe layout"),
            bind_group_layouts: &[Some(&shadow_layout)],
            immediate_size: 0,
        });
        let shadow_depth_state = wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
        };
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("diorama shadow pipeline"),
            layout: Some(&shadow_pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                compilation_options: Default::default(),
                buffers: &[Some(mesh_vertex_layout.clone()), Some(inst_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(shadow_depth_state.clone()),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        let shadow_blob_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("diorama shadow blob pipeline"),
            layout: Some(&shadow_pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow_blob"),
                compilation_options: Default::default(),
                buffers: &[Some(blob_vertex_layout.clone()), Some(inst_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(shadow_depth_state),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });

        let frame_pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("diorama frame pipe layout"),
            bind_group_layouts: &[Some(&frame_layout)],
            immediate_size: 0,
        });
        let msaa_state = wgpu::MultisampleState {
            count: msaa_samples,
            ..Default::default()
        };
        let hdr_replace = [Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: Some(wgpu::BlendState::REPLACE),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let hdr_alpha = [Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("diorama sky pipeline"),
            layout: Some(&frame_pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_diorama_sky"),
                compilation_options: Default::default(),
                targets: &hdr_replace,
            }),
            multiview_mask: None,
            cache: None,
        });
        let scene_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("diorama scene pipeline"),
            layout: Some(&frame_pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_diorama"),
                compilation_options: Default::default(),
                buffers: &[Some(mesh_vertex_layout.clone()), Some(inst_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_diorama"),
                compilation_options: Default::default(),
                targets: &hdr_replace,
            }),
            multiview_mask: None,
            cache: None,
        });
        let aura_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("diorama aura pipeline"),
            layout: Some(&frame_pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_diorama"),
                compilation_options: Default::default(),
                buffers: &[Some(mesh_vertex_layout), Some(inst_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_diorama_aura"),
                compilation_options: Default::default(),
                targets: &hdr_alpha,
            }),
            multiview_mask: None,
            cache: None,
        });
        let jelly_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("diorama jelly pipeline"),
            layout: Some(&frame_pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_diorama_jelly"),
                compilation_options: Default::default(),
                buffers: &[Some(blob_vertex_layout), Some(inst_layout)],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_diorama_jelly"),
                compilation_options: Default::default(),
                targets: &hdr_alpha,
            }),
            multiview_mask: None,
            cache: None,
        });
        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("diorama line pipeline"),
            layout: Some(&frame_pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_diorama_line"),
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
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_diorama_line"),
                compilation_options: Default::default(),
                targets: &hdr_alpha,
            }),
            multiview_mask: None,
            cache: None,
        });

        let gltf_inst_attrs = [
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
        let lit_gltf_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("diorama glTF lit pipeline"),
            layout: Some(classic_lit_layout),
            vertex: wgpu::VertexState {
                module: classic_shader,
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
                        attributes: &gltf_inst_attrs,
                    }),
                ],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            fragment: Some(wgpu::FragmentState {
                module: classic_shader,
                entry_point: Some("fs_lit"),
                compilation_options: Default::default(),
                targets: &hdr_replace,
            }),
            multiview_mask: None,
            cache: None,
        });
        let unlit_gltf_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("diorama glTF unlit pipeline"),
            layout: Some(classic_pipe_layout),
            vertex: wgpu::VertexState {
                module: classic_shader,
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
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: msaa_state,
            fragment: Some(wgpu::FragmentState {
                module: classic_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &hdr_replace,
            }),
            multiview_mask: None,
            cache: None,
        });

        let post_pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("diorama post pipe layout"),
            bind_group_layouts: &[Some(&post_layout)],
            immediate_size: 0,
        });
        let make_post = |label: &str, entry: &str, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&post_pipe_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let bloom_extract_pipeline =
            make_post("diorama bloom extract", "fs_bloom_extract", HDR_FORMAT);
        let bloom_blur_pipeline = make_post("diorama bloom blur", "fs_bloom_blur", HDR_FORMAT);
        let tonemap_pipeline = make_post("diorama tonemap", "fs_tonemap", surface_format);

        Self {
            msaa_samples,
            shape_meshes,
            instances: dynamic_buffer::<DioramaInstance>(device, "diorama instances", 32),
            instance_capacity: 32,
            blob_vertices: dynamic_buffer::<BlobVertex>(device, "diorama blob vertices", 32),
            blob_vertex_capacity: 32,
            shadow_view,
            shadow_sampler,
            shadow_buf,
            shadow_layout,
            shadow_bind_group,
            frame_buf,
            frame_layout,
            frame_bind_group,
            post_layout,
            post_sampler,
            dummy_black_view,
            shadow_pipeline,
            shadow_blob_pipeline,
            sky_pipeline,
            scene_pipeline,
            aura_pipeline,
            jelly_pipeline,
            line_pipeline,
            lit_gltf_pipeline,
            unlit_gltf_pipeline,
            bloom_extract_pipeline,
            bloom_blur_pipeline,
            tonemap_pipeline,
            targets: None,
        }
    }

    fn resize_targets(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
    ) {
        self.targets = Some(self.create_targets(device, queue, width, height));
    }

    fn create_targets(
        &self,
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        width: u32,
        height: u32,
    ) -> DioramaTargets {
        let make_tex = |label: &str, w: u32, h: u32, samples: u32, format: wgpu::TextureFormat, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: w.max(1),
                        height: h.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };

        let msaa_view = (self.msaa_samples > 1).then(|| {
            make_tex(
                "diorama hdr msaa",
                width,
                height,
                self.msaa_samples,
                HDR_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
        });
        let resolved_view = make_tex(
            "diorama hdr resolved",
            width,
            height,
            1,
            HDR_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth_view = make_tex(
            "diorama hdr depth",
            width,
            height,
            self.msaa_samples,
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let bw = width.div_ceil(2).max(1);
        let bh = height.div_ceil(2).max(1);
        let bloom_a_view = make_tex(
            "diorama bloom a",
            bw,
            bh,
            1,
            HDR_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let bloom_b_view = make_tex(
            "diorama bloom b",
            bw,
            bh,
            1,
            HDR_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );

        let make_post_bg = |label: &str,
                            tex_a: &wgpu::TextureView,
                            tex_b: &wgpu::TextureView,
                            uniform: PostUniform| {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.post_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(tex_a),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(tex_b),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.post_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: buf.as_entire_binding(),
                    },
                ],
            })
        };

        let inv_bloom = [1.0 / bw as f32, 1.0 / bh as f32];
        let extract_bg = make_post_bg(
            "bloom extract bg",
            &resolved_view,
            &self.dummy_black_view,
            PostUniform {
                texel_and_dir: [1.0 / width.max(1) as f32, 1.0 / height.max(1) as f32, 0.0, 0.0],
                params: [0.92, 0.0, 1.0, 1.0],
            },
        );
        let blur_h1_bg = make_post_bg(
            "bloom blur h1 bg",
            &bloom_a_view,
            &self.dummy_black_view,
            PostUniform {
                texel_and_dir: [inv_bloom[0], inv_bloom[1], 1.0, 0.0],
                params: [0.0, 0.0, 1.0, 1.2],
            },
        );
        let blur_v1_bg = make_post_bg(
            "bloom blur v1 bg",
            &bloom_b_view,
            &self.dummy_black_view,
            PostUniform {
                texel_and_dir: [inv_bloom[0], inv_bloom[1], 0.0, 1.0],
                params: [0.0, 0.0, 1.0, 1.2],
            },
        );
        let blur_h2_bg = make_post_bg(
            "bloom blur h2 bg",
            &bloom_a_view,
            &self.dummy_black_view,
            PostUniform {
                texel_and_dir: [inv_bloom[0], inv_bloom[1], 1.0, 0.0],
                params: [0.0, 0.0, 1.0, 2.4],
            },
        );
        let blur_v2_bg = make_post_bg(
            "bloom blur v2 bg",
            &bloom_b_view,
            &self.dummy_black_view,
            PostUniform {
                texel_and_dir: [inv_bloom[0], inv_bloom[1], 0.0, 1.0],
                params: [0.0, 0.0, 1.0, 2.4],
            },
        );
        let tonemap_bg = make_post_bg(
            "diorama tonemap bg",
            &resolved_view,
            &bloom_a_view,
            PostUniform {
                texel_and_dir: [0.0; 4],
                params: [0.92, 0.42, 1.04, 1.0],
            },
        );

        DioramaTargets {
            msaa_view,
            resolved_view,
            depth_view,
            bloom_a_view,
            bloom_b_view,
            extract_bg,
            blur_h1_bg,
            blur_v1_bg,
            blur_h2_bg,
            blur_v2_bg,
            tonemap_bg,
        }
    }

    fn build_frame_uniforms(
        &self,
        view_proj: Mat4,
        visuals: RenderVisuals<'_>,
        focus_x: f32,
        occluders: [[f32; 4]; 4],
    ) -> FrameUniforms {
        let sun = diorama_sun_dir();
        let light_vp = diorama_light_view_proj(focus_x);
        let mut point_pos_rad = [[0.0; 4]; 4];
        let mut point_col_int = [[0.0; 4]; 4];
        for (i, light) in visuals.point_lights.iter().take(4).enumerate() {
            point_pos_rad[i] = [light.position[0], light.position[1], light.position[2], light.radius];
            point_col_int[i] = [light.color[0], light.color[1], light.color[2], light.intensity];
        }
        let (_, cam_eye) = view_proj_for(16, 9, focus_x, visuals.perspective);
        FrameUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            light_view_proj: light_vp.to_cols_array_2d(),
            camera_pos: [cam_eye[0], cam_eye[1], cam_eye[2], visuals.time_seconds],
            sun_dir: [sun.x, sun.y, sun.z, 1.0 / SHADOW_SIZE as f32],
            sun_color: [2.35, 1.98, 1.38, 1.0],
            sky_top: [0.62, 0.50, 0.30, 1.0],
            sky_mid: [0.22, 0.19, 0.13, 1.0],
            sky_bot: [0.04, 0.055, 0.04, 1.0],
            hemi_sky: [0.26, 0.24, 0.19, 1.0],
            hemi_ground: [0.05, 0.07, 0.05, 1.0],
            point_pos_rad,
            point_col_int,
            occluders,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        props: &[crate::diorama::DioramaProp],
        blobs: Vec<(BlobMesh, Mat4, [f32; 3])>,
        visuals: RenderVisuals<'_>,
        size: PhysicalSize<u32>,
        focus_x: f32,
    ) -> Result<DioramaCounts, String> {
        let mut shadow_buckets: [Vec<DioramaInstance>; 6] = Default::default();
        let mut unlit_buckets: [Vec<DioramaInstance>; 6] = Default::default();
        let mut slime_trail_instances = Vec::new();
        let mut slime_strand_instances = Vec::new();
        let mut slime_droplet_instances = Vec::new();
        let mut aura_instances = Vec::new();
        let mut water_instances = Vec::new();
        let mut occluders = [[0.0_f32; 4]; 4];
        let mut next_occ = 1_usize;

        for prop in props {
            if matches!(
                prop.material,
                crate::diorama::SurfaceMaterial::Crate | crate::diorama::SurfaceMaterial::IronCrate
            ) && prop.casts_shadow
                && next_occ < 4
            {
                let pos = prop.transform.w_axis.truncate();
                occluders[next_occ] = [
                    pos.x,
                    pos.y - prop.half_extents[1],
                    pos.z,
                    (prop.half_extents[0] * 1.25).max(0.30),
                ];
                next_occ += 1;
            }
            let idx = shape_index(prop.shape);
            let inst = DioramaInstance::from_mat(
                prop.transform,
                prop.color,
                [
                    prop.half_extents[0] * 2.0,
                    prop.half_extents[1] * 2.0,
                    prop.half_extents[2] * 2.0,
                    prop.material.as_f32(),
                ],
                [prop.emissive, prop.fog_boost, 0.0, 0.0],
            )?;
            if prop.material == crate::diorama::SurfaceMaterial::PickupAura {
                aura_instances.push(inst);
            } else if prop.material == crate::diorama::SurfaceMaterial::Water {
                water_instances.push(inst);
            } else if prop.material == crate::diorama::SurfaceMaterial::SlimeTrail {
                slime_trail_instances.push(inst);
            } else if prop.material == crate::diorama::SurfaceMaterial::SlimeDroplet {
                if matches!(
                    prop.shape,
                    crate::diorama::DioramaShape::HourglassStrand | crate::diorama::DioramaShape::Cylinder
                ) {
                    slime_strand_instances.push(inst);
                } else {
                    slime_droplet_instances.push(inst);
                }
            } else if prop.casts_shadow {
                shadow_buckets[idx].push(inst);
            } else {
                unlit_buckets[idx].push(inst);
            }
        }

        let mut all_instances = Vec::with_capacity(props.len() + 1);
        let mut shapes = [ShapeRange::default(); 6];
        for i in 0..6 {
            let start = u32::try_from(all_instances.len()).map_err(|_| "Demasiadas instancias diorama")?;
            let shadow_count = u32::try_from(shadow_buckets[i].len()).map_err(|_| "Demasiadas instancias sombra")?;
            all_instances.append(&mut shadow_buckets[i]);
            all_instances.append(&mut unlit_buckets[i]);
            let total_count = u32::try_from(all_instances.len())
                .ok()
                .and_then(|end| end.checked_sub(start))
                .ok_or("Demasiadas instancias diorama")?;
            shapes[i] = ShapeRange {
                start,
                shadow_count,
                total_count,
            };
        }
        let push_range = |list: &mut Vec<DioramaInstance>,
                          dst: &mut Vec<DioramaInstance>,
                          label: &str|
         -> Result<Option<(u32, u32)>, String> {
            if list.is_empty() {
                return Ok(None);
            }
            let start = u32::try_from(dst.len()).map_err(|_| "Demasiadas instancias diorama")?;
            let count = u32::try_from(list.len()).map_err(|_| format!("Demasiadas instancias {label}"))?;
            dst.append(list);
            Ok(Some((start, count)))
        };
        let slime_trails = push_range(&mut slime_trail_instances, &mut all_instances, "slime_trails")?;
        let slime_strands = push_range(&mut slime_strand_instances, &mut all_instances, "slime_strands")?;
        let slime_droplets = push_range(&mut slime_droplet_instances, &mut all_instances, "slime_droplets")?;
        let aura_spheres = push_range(&mut aura_instances, &mut all_instances, "aura")?;
        let water_boxes = push_range(&mut water_instances, &mut all_instances, "agua")?;

        let mut blob_draws = Vec::with_capacity(blobs.len());
        if !blobs.is_empty() {
            let total_verts: usize = blobs.iter().map(|(b, _, _)| b.vertices.len()).sum();
            let mut combined_vertices = Vec::with_capacity(total_verts);
            for (blob_idx, (blob_mesh, model, scale)) in blobs.into_iter().enumerate() {
                let bpos = model.w_axis.truncate();
                let occ_entry = if blob_mesh.no_shader_eyes && !blob_mesh.vertices.is_empty() {
                    let min_y = blob_mesh
                        .vertices
                        .iter()
                        .map(|v| v.position[1])
                        .fold(f32::INFINITY, f32::min);
                    [bpos.x, bpos.y + min_y, bpos.z, 0.72]
                } else {
                    [
                        bpos.x,
                        bpos.y - scale[1],
                        bpos.z,
                        (scale[0] * 1.45).max(0.28),
                    ]
                };
                if blob_idx == 0 {
                    occluders[0] = occ_entry;
                } else if next_occ < 4 {
                    occluders[next_occ] = occ_entry;
                    next_occ += 1;
                }
                let first_v = u32::try_from(combined_vertices.len())
                    .map_err(|_| "Blob diorama con demasiados vértices")?;
                let v_count = u32::try_from(blob_mesh.vertices.len())
                    .map_err(|_| "Blob diorama con demasiados vértices")?;
                combined_vertices.extend_from_slice(&blob_mesh.vertices);
                let mode_flag = if blob_mesh.liquid {
                    1.0
                } else if blob_mesh.heavy {
                    2.0
                } else {
                    0.0
                };
                let no_shader_eyes = if blob_mesh.no_shader_eyes { 1.0 } else { 0.0 };
                let inst_idx =
                    u32::try_from(all_instances.len()).map_err(|_| "Demasiadas instancias diorama")?;
                all_instances.push(DioramaInstance::from_mat(
                    model,
                    blob_mesh.color,
                    [scale[0], scale[1], scale[2], 0.0],
                    [0.0, no_shader_eyes, blob_mesh.facing_x, mode_flag],
                )?);
                blob_draws.push((first_v, v_count, inst_idx));
            }
            if combined_vertices.len() > self.blob_vertex_capacity {
                self.blob_vertex_capacity = combined_vertices.len().next_power_of_two();
                self.blob_vertices = dynamic_buffer::<BlobVertex>(
                    device,
                    "diorama blob vertices",
                    self.blob_vertex_capacity,
                );
            }
            queue.write_buffer(
                &self.blob_vertices,
                0,
                bytemuck::cast_slice(&combined_vertices),
            );
        }

        if all_instances.len() > self.instance_capacity {
            self.instance_capacity = all_instances.len().next_power_of_two();
            self.instances = dynamic_buffer::<DioramaInstance>(
                device,
                "diorama instances",
                self.instance_capacity,
            );
        }
        if !all_instances.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&all_instances));
        }

        let (cam_mat, _) = view_proj_for(
            size.width.max(1),
            size.height.max(1),
            focus_x,
            visuals.perspective,
        );
        queue.write_buffer(
            &self.shadow_buf,
            0,
            bytemuck::bytes_of(&ShadowUniform {
                light_view_proj: diorama_light_view_proj(focus_x).to_cols_array_2d(),
            }),
        );
        queue.write_buffer(
            &self.frame_buf,
            0,
            bytemuck::bytes_of(&self.build_frame_uniforms(cam_mat, visuals, focus_x, occluders)),
        );

        Ok(DioramaCounts {
            shapes,
            slime_trails,
            slime_strands,
            slime_droplets,
            aura_spheres,
            water_boxes,
            blobs: blob_draws,
            occluders,
        })
    }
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
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0.iter())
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
