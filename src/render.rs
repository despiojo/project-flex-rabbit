use std::{
    collections::HashMap,
    sync::{Arc, Weak},
    time::Instant,
};

use bytemuck::{Pod, Zeroable};
use flex_physics::MeshShape;
use glam::{Mat4, Quat, Vec3};
use wgpu::util::DeviceExt;
use winit::{dpi::PhysicalSize, event_loop::EventLoopProxy, window::Window};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const PLAYER_COLOR: [f32; 4] = [1.0, 0.8, 0.12, 1.0];
pub const PLATFORM_COLOR: [f32; 4] = [0.4, 0.25, 0.65, 1.0];
pub const BOUNCE_PAD_COLOR: [f32; 4] = [1.0, 0.3, 0.08, 1.0];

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
        }
    }
}

/// GPU copy of one physics mesh, flat-shaded as a non-indexed triangle list.
struct MeshBuffer {
    source: Weak<MeshShape>,
    vertices: wgpu::Buffer,
    vertex_count: u32,
}

/// Counts produced by `prepare_scene`; mesh draws reference instances after the boxes.
struct SceneCounts {
    boxes: u32,
    lines: u32,
    meshes: Vec<(usize, u32)>,
}

fn mesh_key(mesh: &Arc<MeshShape>) -> usize {
    Arc::as_ptr(mesh) as usize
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
struct Instance {
    model: [[f32; 4]; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    position: [f32; 3],
    color: [f32; 4],
}

impl Instance {
    fn new(model: Mat4, color: [f32; 4]) -> Self {
        Self {
            model: model.to_cols_array_2d(),
            color,
        }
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
    line_pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    meshes: HashMap<usize, MeshBuffer>,
    lines: wgpu::Buffer,
    line_capacity: usize,
    camera: wgpu::Buffer,
    camera_layout: wgpu::BindGroupLayout,
    camera_bind_group: wgpu::BindGroup,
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
                &camera_matrix(config.width, config.height).to_cols_array(),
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
            line_pipeline,
            vertices,
            indices,
            instances,
            instance_capacity: 2,
            meshes: HashMap::new(),
            lines,
            line_capacity: 2,
            camera,
            camera_layout,
            camera_bind_group,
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
        self.queue.write_buffer(
            &self.camera,
            0,
            bytemuck::cast_slice(&camera_matrix(size.width, size.height).to_cols_array()),
        );
        Ok(())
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
        let counts = self.prepare_scene(poses, floor, debug_lines)?;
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
    ) -> Result<SceneCounts, String> {
        let mut objects = Vec::with_capacity(poses.len() + 1);
        let mut mesh_objects = Vec::new();
        let mut mesh_draws = Vec::new();
        self.meshes
            .retain(|_, buffer| buffer.source.strong_count() != 0);
        let floor = floor.unwrap_or(BoxPose {
            position: [0.0, -0.15, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            half_extents: [6.0, 0.15, 2.0],
            color: None,
            mesh: None,
            render_mesh: None,
        });
        objects.push(Instance::new(
            Mat4::from_scale_rotation_translation(
                Vec3::from_array(floor.half_extents) * 2.0,
                Quat::from_array(floor.rotation),
                Vec3::from_array(floor.position),
            ),
            [0.16, 0.32, 0.24, 1.0],
        ));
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
            );
            match &pose.mesh {
                Some(mesh) => {
                    let key = mesh_key(mesh);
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
                                vertices: buffer,
                                vertex_count,
                            },
                        );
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
        })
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
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.draw(0..mesh.vertex_count, instance..instance + 1);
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
        let result = self.encode_capture(poses, floor, debug_lines, [width, height], include_depth);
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
        [width, height]: [u32; 2],
        include_depth: bool,
    ) -> Result<(wgpu::SubmissionIndex, wgpu::Buffer, Option<wgpu::Buffer>), String> {
        let counts = self.prepare_scene(poses, floor, debug_lines)?;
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
                    &camera_matrix(self.size.width, self.size.height).to_cols_array(),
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

fn dynamic_buffer<T>(device: &wgpu::Device, label: &str, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (capacity * std::mem::size_of::<T>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn camera_matrix(width: u32, height: u32) -> Mat4 {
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
        Vec3::from_array(CAMERA_EYE),
        Vec3::from_array(CAMERA_TARGET),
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
        let camera = camera_matrix(1280, 720);
        assert_eq!(camera, camera_matrix(1920, 1080));
        let center = camera.project_point3(Vec3::new(0.0, 2.0, 0.0));
        let right = camera.project_point3(Vec3::new(1.0, 2.0, 0.0));
        let up = camera.project_point3(Vec3::new(0.0, 3.0, 0.0));
        let near = camera.project_point3(Vec3::new(0.0, 2.0, 1.0));
        assert!(right.x > center.x && up.y > center.y);
        assert!(near.z < center.z && near.z >= 0.0 && center.z <= 1.0);
        assert!(((right.x - center.x) * (1280.0 / 720.0) - (up.y - center.y)).abs() < 1e-6);
    }
}
