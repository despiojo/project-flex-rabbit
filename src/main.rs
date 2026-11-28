mod render;
mod scene;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use flex_tools::integration::ToolsOverlay;
use render::{BoxPose, DebugLine, RenderStatus, Renderer};
use scene::PhysicalScene;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, NamedKey},
    window::{Window, WindowId},
};

const FRAME_INTERVAL: Duration = Duration::from_nanos(16_666_667);
const RETRY_INTERVAL: Duration = Duration::from_millis(250);

struct App {
    proxy: EventLoopProxy<String>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    scene: Option<PhysicalScene>,
    tools: Option<ToolsOverlay>,
    start_tools: bool,
    ui_deadline: Option<Instant>,
    last_frame: Option<Instant>,
    visible: bool,
    surface_occluded: bool,
    next_frame: Option<Instant>,
    retry_at: Option<Instant>,
    error: Option<String>,
}

impl App {
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: String) {
        eprintln!("{error}");
        self.error = Some(error);
        event_loop.exit();
    }

    fn set_visible(&mut self, visible: bool, now: Instant) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.next_frame = None;
        self.retry_at = None;
        self.ui_deadline = None;
        self.last_frame = None;
        if let Some(scene) = &mut self.scene {
            if visible {
                scene.resume_clock(now);
            } else {
                scene.suspend_clock();
            }
        }
        if visible {
            self.surface_occluded = false;
        }
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        if !self.visible {
            return;
        }
        let now = Instant::now();
        let (boxes, lines) = if let Some(scene) = &mut self.scene {
            if !self.surface_occluded
                && let Err(error) = scene.advance(now)
            {
                return self.fail(event_loop, error);
            }
            let poses = match scene.poses() {
                Ok(poses) => poses,
                Err(error) => return self.fail(event_loop, error),
            };
            let lines = match scene.debug_lines() {
                Ok(lines) => lines,
                Err(error) => return self.fail(event_loop, error),
            };
            (poses, lines)
        } else {
            // The farther blue box is submitted last; the overlap must remain orange.
            (
                vec![
                    BoxPose::default(),
                    BoxPose {
                        position: [0.45, 2.0, -1.0],
                        ..BoxPose::default()
                    },
                ],
                vec![DebugLine {
                    start: [-2.0, 0.1, 1.0],
                    end: [2.0, 0.1, 1.0],
                    color: [1.0, 1.0, 1.0, 1.0],
                }],
            )
        };
        let profiling = self.tools.as_ref().is_some_and(ToolsOverlay::is_enabled);
        let frame_seconds = profiling
            .then(|| {
                self.last_frame
                    .map(|last| now.saturating_duration_since(last).as_secs_f64())
            })
            .flatten();
        self.last_frame = profiling.then_some(now);
        let snapshot = if profiling {
            match self.scene.as_ref().map(PhysicalScene::snapshot).transpose() {
                Ok(snapshot) => snapshot,
                Err(error) => return self.fail(event_loop, error),
            }
        } else {
            None
        };
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let device = renderer.device.clone();
        let queue = renderer.queue.clone();
        let mut output = None;
        let started = profiling.then(Instant::now);
        let result = renderer.render(&boxes, &lines, |encoder, view| {
            if let (Some(tools), Some(snapshot)) = (&mut self.tools, &snapshot) {
                output = Some(tools.paint(&device, &queue, encoder, view, snapshot));
            }
        });
        if matches!(&output, Some(Ok(Some(_))))
            && let Some(tools) = &mut self.tools
        {
            tools.finish_frame();
        }
        if let (Some(scene), Some(started)) = (&mut self.scene, started) {
            scene.set_timings(frame_seconds, Some(started.elapsed().as_secs_f64()));
        }
        let output = match output {
            Some(Ok(frame)) => frame,
            Some(Err(error)) => return self.fail(event_loop, format!("Error de egui: {error:?}")),
            None => None,
        };
        match result {
            Ok(RenderStatus::Presented) => {
                self.retry_at = None;
                if self.surface_occluded {
                    self.surface_occluded = false;
                    if let Some(scene) = &mut self.scene {
                        scene.resume_clock(Instant::now());
                    }
                }
                self.next_frame = self
                    .scene
                    .as_ref()
                    .filter(|scene| !scene.is_paused())
                    .map(|_| Instant::now() + FRAME_INTERVAL);
            }
            Ok(RenderStatus::Occluded) => {
                self.surface_occluded = true;
                self.next_frame = None;
                if let Some(scene) = &mut self.scene {
                    scene.suspend_clock();
                }
                // winit does not emit Occluded events on Windows.
                self.retry_at = Some(Instant::now() + RETRY_INTERVAL);
            }
            Ok(RenderStatus::Retry) => {
                self.next_frame = None;
                self.retry_at = Some(Instant::now() + RETRY_INTERVAL);
            }
            Err(error) => return self.fail(event_loop, error),
        }
        if let Some(frame) = output {
            self.ui_deadline = if frame.repaint_after == Duration::MAX {
                None
            } else {
                Instant::now().checked_add(frame.repaint_after)
            };
            let mut changed = !frame.batch.rejected.is_empty();
            if let Some(scene) = &mut self.scene {
                for rejection in frame.batch.rejected {
                    scene.set_notice(format!(
                        "Acción {} rechazada: {}",
                        rejection.action_index, rejection.reason
                    ));
                }
                for command in frame.batch.commands {
                    changed = true;
                    if let Err(error) = scene.apply(command, Instant::now()) {
                        scene.set_notice(format!("Comando rechazado: {error}"));
                        if scene.has_fault() {
                            return self.fail(event_loop, format!("Física inválida: {error}"));
                        }
                    }
                }
                if !self.visible || self.surface_occluded {
                    scene.suspend_clock();
                }
            }
            if changed && let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    fn handle_key(&mut self, event_loop: &ActiveEventLoop, key: &Key) {
        let Some(scene) = &mut self.scene else {
            return;
        };
        let command = match key {
            Key::Named(NamedKey::Space) => Some('p'),
            Key::Character(c) if c.eq_ignore_ascii_case("p") => Some('p'),
            Key::Character(c) if c.eq_ignore_ascii_case("r") => Some('r'),
            Key::Character(c) if c.eq_ignore_ascii_case("s") => Some('s'),
            Key::Character(c) if c.eq_ignore_ascii_case("n") => Some('n'),
            _ => None,
        };
        let Some(command) = command else {
            return;
        };
        let now = Instant::now();
        if self.visible
            && !self.surface_occluded
            && let Err(error) = scene.advance(now)
        {
            return self.fail(event_loop, error);
        }
        let result = match command {
            'p' => {
                let paused = !scene.is_paused();
                scene.set_paused(paused, now);
                eprintln!(
                    "{}",
                    if paused {
                        "Física pausada"
                    } else {
                        "Física reanudada"
                    }
                );
                Ok(())
            }
            'r' => {
                let result = scene.reset(now);
                if result.is_ok() {
                    eprintln!("Escenario reiniciado; pausa={}", scene.is_paused());
                }
                result
            }
            's' => {
                if !scene.is_paused() {
                    scene.set_notice("Pause la física antes de avanzar un paso");
                    Ok(())
                } else {
                    scene.single_step()
                }
            }
            'n' => match scene.add_box() {
                Ok(true) => Ok(()),
                Ok(false) => {
                    eprintln!("Límite de 64 cajas alcanzado");
                    Ok(())
                }
                Err(error) => Err(error),
            },
            _ => unreachable!(),
        };
        if let Err(error) = result {
            return self.fail(event_loop, error);
        }
        if !self.visible || self.surface_occluded {
            scene.suspend_clock();
        }
        self.next_frame = None;
        if self.visible
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }
}

impl ApplicationHandler<String> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(window) = self.window.clone() {
            self.set_visible(true, Instant::now());
            window.request_redraw();
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Project Flex Rabbit — Vulkan baseline")
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                return self.fail(event_loop, format!("No se pudo crear la ventana: {error}"));
            }
        };
        match pollster::block_on(Renderer::new(window.clone(), self.proxy.clone())) {
            Ok(renderer) => {
                let mut tools = self
                    .scene
                    .as_ref()
                    .map(|_| ToolsOverlay::new(window.clone(), renderer.surface_format));
                if let Some(tools) = &mut tools
                    && let Err(error) = tools.set_zoom_factor(0.7)
                {
                    return self.fail(event_loop, format!("Zoom de egui inválido: {error:?}"));
                }
                if self.start_tools
                    && let Some(tools) = &mut tools
                    && let Err(error) = tools.enable(&renderer.device)
                {
                    return self.fail(event_loop, format!("No se pudo activar egui: {error:?}"));
                }
                self.tools = tools;
                self.renderer = Some(renderer);
                self.window = Some(window.clone());
                self.visible = true;
                if let Some(scene) = &mut self.scene {
                    scene.set_profiling(self.start_tools);
                    scene.resume_clock(Instant::now());
                    eprintln!(
                        "Controles: F1 herramientas, Espacio/P pausa, S paso en pausa, R reset, N añadir caja, Escape salir"
                    );
                }
                window.request_redraw();
            }
            Err(error) => self.fail(event_loop, error),
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.set_visible(false, Instant::now());
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, error: String) {
        self.fail(event_loop, error);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if window.id() != id {
            return;
        }
        let response = self
            .tools
            .as_mut()
            .map(|tools| tools.on_window_event(&event));
        // egui-winit reports repaint for RedrawRequested itself; re-requesting
        // it there would keep even an idle, paused application spinning.
        if response.as_ref().is_some_and(|r| r.repaint)
            && !matches!(
                event,
                WindowEvent::RedrawRequested | WindowEvent::CloseRequested
            )
        {
            window.request_redraw();
        }
        let consumed = response.as_ref().is_some_and(|r| r.consumed);
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed() && !event.repeat =>
            {
                if event.logical_key == Key::Named(NamedKey::F1) {
                    if let (Some(tools), Some(renderer)) = (&mut self.tools, &self.renderer) {
                        let result = if tools.is_enabled() {
                            tools.disable()
                        } else {
                            tools.enable(&renderer.device)
                        };
                        if let Err(error) = result {
                            return self
                                .fail(event_loop, format!("No se pudo alternar egui: {error:?}"));
                        }
                        if let Some(scene) = &mut self.scene {
                            scene.set_profiling(tools.is_enabled());
                        }
                        self.last_frame = None;
                        self.ui_deadline = None;
                        window.request_redraw();
                    }
                } else if consumed {
                } else if event.logical_key == Key::Named(NamedKey::Escape) {
                    event_loop.exit();
                } else {
                    self.handle_key(event_loop, &event.logical_key);
                }
            }
            WindowEvent::Resized(size) => {
                let visible =
                    size.width > 0 && size.height > 0 && !window.is_minimized().unwrap_or(false);
                self.set_visible(visible, Instant::now());
                if let Some(renderer) = &mut self.renderer {
                    if let Err(error) = renderer.resize(size) {
                        return self.fail(event_loop, error);
                    }
                    if let Some(tools) = &mut self.tools {
                        tools.resize(size);
                    }
                }
                if visible {
                    window.request_redraw();
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.set_visible(!occluded, Instant::now());
                if !occluded {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.redraw(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self
            .window
            .as_ref()
            .is_some_and(|w| w.is_minimized().unwrap_or(false))
        {
            self.set_visible(false, Instant::now());
        }
        if !self.visible {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        if self.retry_at.is_none()
            && self.next_frame.is_none()
            && self.scene.as_ref().is_some_and(|scene| !scene.is_paused())
        {
            self.next_frame = Some(Instant::now() + FRAME_INTERVAL);
        }
        let next = match (self.next_frame, self.ui_deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(deadline) = self.retry_at.or(next) {
            if Instant::now() >= deadline {
                self.retry_at = None;
                if self.next_frame.is_some_and(|t| t <= Instant::now()) {
                    self.next_frame = None;
                }
                if self.ui_deadline.is_some_and(|t| t <= Instant::now()) {
                    self.ui_deadline = None;
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            }
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let renderer_probe = std::env::args()
        .skip(1)
        .any(|arg| arg == "--renderer-probe");
    let start_tools = std::env::args().skip(1).any(|arg| arg == "--tools");
    let scene = if renderer_probe {
        None
    } else {
        Some(PhysicalScene::new()?)
    };
    let event_loop = EventLoop::<String>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App {
        proxy: event_loop.create_proxy(),
        window: None,
        renderer: None,
        scene,
        tools: None,
        start_tools,
        ui_deadline: None,
        last_frame: None,
        visible: false,
        surface_occluded: false,
        next_frame: None,
        retry_at: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(error) = app.error {
        return Err(error.into());
    }
    Ok(())
}
