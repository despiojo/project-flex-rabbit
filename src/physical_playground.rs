//! Opt-in playground: no campaign or default-world state is replaced.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Instant};

use blob_experiment::{DT, Input, Phase, PhysicalBlob, RADIUS};
use glam::Vec3;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

use crate::{
    AppEvent,
    render::{BlobMesh, BlobVertex, BoxPose, DebugLine, Renderer},
};

const TITLE: &str = "Esponja fisica | A/D: mover | Espacio: saltar | F: licuar | R: reiniciar | P: pausa | N: paso | B: enlaces | Esc: salir";
const CAPTURE_SIZE: [u32; 2] = [640, 360];

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(2).collect();
    let record_path =
        match args.as_slice() {
            [] => None,
            [flag, path] if flag == "--record" => Some(
                flex_agent::media::output_path(path.to_str().ok_or("Ruta no Unicode")?)
                    .map_err(|error| error.message)?,
            ),
            _ => return Err(
                "Uso: --physics-blob [--record ruta-nueva.png]; no admite escenas, plugins ni pipe"
                    .into(),
            ),
        };
    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    let blob = PhysicalBlob::new();
    let triangles = topology(&blob);
    let mut app = Playground {
        proxy: event_loop.create_proxy(),
        window: None,
        renderer: None,
        blob,
        triangles,
        input: Input::default(),
        left: false,
        right: false,
        paused: false,
        show_bonds: false,
        last: Instant::now(),
        accumulator: 0.0,
        record_path,
        recorder: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(error) = app.error {
        return Err(error.into());
    }
    Ok(())
}

fn topology(blob: &PhysicalBlob) -> Vec<[usize; 3]> {
    let particles = blob.particles();
    let close = |i: usize, j: usize| {
        Vec3::from_array(particles[i].position).distance(Vec3::from_array(particles[j].position))
            < 0.23
    };
    let mut triangles = Vec::new();
    for i in 0..particles.len() {
        for j in i + 1..particles.len() {
            for k in j + 1..particles.len() {
                if close(i, j) && close(j, k) && close(k, i) {
                    let a = Vec3::from_array(particles[i].position);
                    let b = Vec3::from_array(particles[j].position);
                    let c = Vec3::from_array(particles[k].position);
                    triangles.push(if (b - a).cross(c - a).z > 0.0 {
                        [i, j, k]
                    } else {
                        [i, k, j]
                    });
                }
            }
        }
    }
    triangles
}

fn geometry(blob: &PhysicalBlob, triangles: &[[usize; 3]]) -> (Vec<BoxPose>, Vec<DebugLine>) {
    let particles = blob.particles();
    let points: Vec<_> = particles
        .iter()
        .map(|p| Vec3::from_array(p.position))
        .collect();
    let liquid = blob.phase() == Phase::Liquid;
    let mut vertices = Vec::new();
    let mut triangle = |a: Vec3, b: Vec3, c: Vec3| {
        let normal = (b - a).cross(c - a).normalize_or_zero().to_array();
        vertices.extend([a, b, c].map(|p| BlobVertex {
            position: p.to_array(),
            normal,
        }));
    };
    for &center in &points {
        for stack in 0..6 {
            for slice in 0..12 {
                let point = |s: i32, t: i32| {
                    let latitude = std::f32::consts::PI * s as f32 / 6.0;
                    let longitude = std::f32::consts::TAU * t as f32 / 12.0;
                    center
                        + RADIUS
                            * Vec3::new(
                                latitude.sin() * longitude.cos(),
                                latitude.cos(),
                                latitude.sin() * longitude.sin(),
                            )
                };
                triangle(
                    point(stack, slice),
                    point(stack + 1, slice),
                    point(stack, slice + 1),
                );
                triangle(
                    point(stack, slice + 1),
                    point(stack + 1, slice),
                    point(stack + 1, slice + 1),
                );
            }
        }
    }
    if !liquid {
        let depth = Vec3::Z * RADIUS;
        let mut edges = BTreeMap::<(usize, usize), (usize, usize, usize)>::new();
        for &[i, j, k] in triangles {
            triangle(points[i] + depth, points[j] + depth, points[k] + depth);
            triangle(points[k] - depth, points[j] - depth, points[i] - depth);
            for (a, b) in [(i, j), (j, k), (k, i)] {
                edges
                    .entry((a.min(b), a.max(b)))
                    .and_modify(|edge| edge.2 += 1)
                    .or_insert((a, b, 1));
            }
        }
        for (_, (i, j, count)) in edges {
            if count == 1 {
                triangle(points[i] - depth, points[j] + depth, points[i] + depth);
                triangle(points[i] - depth, points[j] - depth, points[j] + depth);
            }
        }
    }
    let skin = BoxPose {
        position: [0.0; 3],
        blob: Some(BlobMesh {
            vertices,
            color: if liquid {
                [0.15, 0.65, 0.95, 1.0]
            } else {
                [0.65, 0.35, 0.95, 1.0]
            },
            liquid,
            ..Default::default()
        }),
        ..Default::default()
    };
    let lines = if liquid {
        Vec::new()
    } else {
        blob.bonds()
            .into_iter()
            .map(|(i, j)| DebugLine {
                start: (points[i] + Vec3::Z * (RADIUS + 0.001)).to_array(),
                end: (points[j] + Vec3::Z * (RADIUS + 0.001)).to_array(),
                color: [0.8, 0.65, 1.0, 1.0],
            })
            .collect()
    };
    (vec![skin], lines)
}

fn floor() -> BoxPose {
    BoxPose {
        position: [0.0, -0.5, 0.0],
        half_extents: [12.0, 0.5, 1.0],
        ..Default::default()
    }
}

struct Playground {
    proxy: EventLoopProxy<AppEvent>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    blob: PhysicalBlob,
    triangles: Vec<[usize; 3]>,
    input: Input,
    left: bool,
    right: bool,
    paused: bool,
    show_bonds: bool,
    last: Instant,
    accumulator: f64,
    record_path: Option<PathBuf>,
    recorder: Option<flex_agent::media::Recorder>,
    error: Option<String>,
}

impl Playground {
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: String) {
        eprintln!("{error}");
        self.error = Some(error);
        event_loop.exit();
    }

    fn draw(&mut self) -> Result<bool, String> {
        let recording = self.record_path.is_some();
        let renderer = self.renderer.as_mut().ok_or("Renderer no inicializado")?;
        if recording && self.recorder.is_none() {
            let (poses, mut lines) = geometry(&self.blob, &self.triangles);
            if !self.show_bonds {
                lines.clear();
            }
            let first = renderer
                .capture(&poses, Some(floor()), &lines, None, CAPTURE_SIZE, false)
                .map_err(|e| format!("Captura inicial: {e:?}"))?;
            self.recorder = Some(
                flex_agent::media::Recorder::new(
                    self.record_path
                        .clone()
                        .ok_or("Ruta de grabacion ausente")?,
                    CAPTURE_SIZE,
                    8,
                    1.0 / 240.0,
                    0,
                    &first.rgba,
                )
                .map_err(|e| e.message)?,
            );
        }
        let now = Instant::now();
        let elapsed = now.duration_since(self.last).as_secs_f64().min(0.1);
        self.last = now;
        if !self.paused {
            self.accumulator += if recording {
                8.0 * f64::from(DT)
            } else {
                elapsed
            };
            while self.accumulator >= f64::from(DT) {
                let tick = self.blob.steps();
                let input = if recording {
                    Input {
                        move_x: if (480..720).contains(&tick) { 1.0 } else { 0.0 },
                        jump: (720..744).contains(&tick),
                        melt: tick >= 1440,
                    }
                } else {
                    self.input
                };
                self.blob.step(input)?;
                if let Some(recorder) = &mut self.recorder {
                    recorder.advanced(1);
                }
                self.accumulator -= f64::from(DT);
            }
        }
        let (poses, mut lines) = geometry(&self.blob, &self.triangles);
        if !self.show_bonds {
            lines.clear();
        }
        renderer.render(&poses, Some(floor()), &lines, None, |_, _| {})?;
        if let Some(recorder) = &mut self.recorder
            && recorder.frame_due()
        {
            let frame = renderer
                .capture(&poses, Some(floor()), &lines, None, CAPTURE_SIZE, false)
                .map_err(|e| format!("Captura: {e:?}"))?;
            recorder.push(&frame.rgba).map_err(|e| e.message)?;
        }
        if recording && self.blob.steps() >= 2400 {
            let result = self
                .recorder
                .take()
                .ok_or("Grabacion ausente")?
                .finish(self.blob.steps())
                .map_err(|e| e.message)?;
            println!("{result}\nFinal: {:?}", self.blob.measurement());
            return Ok(true);
        }
        if let Some(window) = &self.window {
            let m = self.blob.measurement();
            window.set_title(&format!(
                "{TITLE} | {:?} | {:.2} x {:.2} m{}",
                self.blob.phase(),
                m.width,
                m.height,
                if self.paused { " | PAUSA" } else { "" }
            ));
        }
        Ok(false)
    }
}

impl ApplicationHandler<AppEvent> for Playground {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let result = (|| {
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_title(TITLE)
                            .with_inner_size(LogicalSize::new(960, 540)),
                    )
                    .map_err(|e| e.to_string())?,
            );
            let renderer = pollster::block_on(Renderer::new(window.clone(), self.proxy.clone()))?;
            self.window = Some(window);
            self.renderer = Some(renderer);
            self.last = Instant::now();
            Ok::<_, String>(())
        })();
        if let Err(error) = result {
            self.fail(event_loop, error);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        if let AppEvent::RendererError(error) = event {
            self.fail(event_loop, error);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if self.record_path.is_some() {
                    self.fail(event_loop, "Grabacion interrumpida".into());
                } else {
                    event_loop.exit();
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer
                    && let Err(error) = renderer.resize(size)
                {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::Focused(false) => {
                self.left = false;
                self.right = false;
                self.input = Input::default();
            }
            WindowEvent::KeyboardInput { event, .. }
                if !event.repeat && self.record_path.is_none() =>
            {
                let down = event.state == ElementState::Pressed;
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::KeyA | KeyCode::ArrowLeft) => self.left = down,
                    PhysicalKey::Code(KeyCode::KeyD | KeyCode::ArrowRight) => self.right = down,
                    PhysicalKey::Code(KeyCode::Space) => self.input.jump = down,
                    PhysicalKey::Code(KeyCode::KeyF) if down => self.input.melt = true,
                    PhysicalKey::Code(KeyCode::KeyP) if down => self.paused = !self.paused,
                    PhysicalKey::Code(KeyCode::KeyB) if down => self.show_bonds = !self.show_bonds,
                    PhysicalKey::Code(KeyCode::KeyR) if down => {
                        self.blob = PhysicalBlob::new();
                        self.input = Input::default();
                        self.left = false;
                        self.right = false;
                        self.accumulator = 0.0;
                    }
                    PhysicalKey::Code(KeyCode::KeyN) if down && self.paused => {
                        if let Err(error) = self.blob.step(self.input) {
                            self.fail(event_loop, error);
                        }
                    }
                    PhysicalKey::Code(KeyCode::Escape) if down => event_loop.exit(),
                    _ => {}
                }
                self.input.move_x = f32::from(self.right) - f32::from(self.left);
            }
            WindowEvent::RedrawRequested => match self.draw() {
                Ok(true) => event_loop.exit(),
                Ok(false) => {}
                Err(error) => self.fail(event_loop, error),
            },
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + crate::FRAME_INTERVAL,
        ));
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}
