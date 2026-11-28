//! Opt-in adapter for an existing winit window and wgpu surface.
//!
//! Forward only events for this window with [`ToolsOverlay::on_window_event`],
//! configure the host surface and call [`ToolsOverlay::resize`] when its
//! physical size changes, then call [`ToolsOverlay::paint`] inside the host's
//! overlay callback after the scene has been encoded. After submitting that
//! encoder (or discarding it without submission), call
//! [`ToolsOverlay::finish_frame`] before painting again or disabling.
//! The host retains ownership of surface acquisition, submission and present.

use std::{sync::Arc, time::Duration};

use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use egui_winit::{EventResponse, State};
use winit::{dpi::PhysicalSize, event::WindowEvent, window::Window};

use crate::{CommandBatch, EngineSnapshot, ToolsUi, commands_for};

struct Backend {
    context: egui::Context,
    input: State,
    renderer: Renderer,
}

/// One window and surface-format adapter. `new` is inert: no GPU resources,
/// event capture, or overlay are created until `enable` is called.
pub struct ToolsOverlay {
    window: Arc<Window>,
    format: wgpu::TextureFormat,
    size: PhysicalSize<u32>,
    zoom: f32,
    zoom_pending: bool,
    ui: ToolsUi,
    backend: Option<Backend>,
    pending_free: Option<Vec<egui::TextureId>>,
}

/// Errors in the integration lifecycle or zoom setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayError {
    /// Submit or discard the previous encoder, then call `finish_frame`.
    FramePending,
    /// The zoom multiplier must be finite and between 0.1 and 8.
    InvalidZoom,
}

/// Validated commands and redraw deadline from one painted egui pass.
#[must_use]
pub struct FrameOutput {
    pub batch: CommandBatch,
    /// Schedule a redraw no later than this delay, in addition to winit events.
    pub repaint_after: Duration,
}

impl ToolsOverlay {
    /// `format` must match the view actually passed to `paint`. Recreate the
    /// adapter if the surface format or wgpu device changes.
    pub fn new(window: Arc<Window>, format: wgpu::TextureFormat) -> Self {
        let size = window.inner_size();
        Self {
            window,
            format,
            size,
            zoom: 1.0,
            zoom_pending: false,
            ui: ToolsUi::default(),
            backend: None,
            pending_free: None,
        }
    }

    /// Create the platform and renderer resources on the host's device.
    /// Must be called on the window/event-loop thread.
    pub fn enable(&mut self, device: &wgpu::Device) -> Result<(), OverlayError> {
        if self.pending_free.is_some() {
            return Err(OverlayError::FramePending);
        }
        if self.backend.is_none() {
            let context = egui::Context::default();
            let input = State::new(
                context.clone(),
                egui::ViewportId::ROOT,
                self.window.as_ref(),
                Some(self.window.scale_factor() as f32),
                self.window.theme(),
                Some(device.limits().max_texture_dimension_2d as usize),
            );
            let renderer = Renderer::new(device, self.format, RendererOptions::default());
            self.backend = Some(Backend {
                context,
                input,
                renderer,
            });
            self.zoom_pending = true;
            self.ui.set_enabled(true);
        }
        Ok(())
    }

    /// Stop consuming events and release the adapter's GPU/platform state.
    /// A later `enable` creates fresh input state, avoiding stuck keys/buttons.
    pub fn disable(&mut self) -> Result<(), OverlayError> {
        if self.pending_free.is_some() {
            return Err(OverlayError::FramePending);
        }
        self.ui.set_enabled(false);
        self.backend = None;
        Ok(())
    }

    pub fn is_enabled(&self) -> bool {
        self.backend.is_some()
    }

    /// Record the host surface's configured physical size, including zero on
    /// minimize. `paint` skips zero-sized surfaces. Also resize the host surface.
    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        self.size = size;
    }

    /// User zoom multiplier, independent of the window's native DPI scale.
    /// Window scale changes are read by egui-winit from forwarded events and
    /// the window each frame; egui combines both scales.
    pub fn set_zoom_factor(&mut self, zoom: f32) -> Result<(), OverlayError> {
        if !zoom.is_finite() || !(0.1..=8.0).contains(&zoom) {
            return Err(OverlayError::InvalidZoom);
        }
        self.zoom = zoom;
        self.zoom_pending = true;
        Ok(())
    }

    /// Forward events only after checking the event's window ID. A disabled
    /// overlay returns `consumed = false` and does not intercept game input.
    /// Honor `repaint`; route consumed input away from game controls.
    pub fn on_window_event(&mut self, event: &WindowEvent) -> EventResponse {
        self.backend
            .as_mut()
            .map_or_else(EventResponse::default, |backend| {
                backend.input.on_window_event(&self.window, event)
            })
    }

    /// Capture actions, validate them and append a load-preserving egui pass.
    ///
    /// Returns `None` when disabled or minimized. The view must be single
    /// sampled, match the configured format and `resize` dimensions, and
    /// already contain the host scene. The supplied device, queue and encoder
    /// must refer to the same device used for `enable`. The queue may receive
    /// egui callback preparation buffers before the host submits its encoder.
    /// Process the returned commands only at the host's safe simulation
    /// boundary; call `finish_frame` after submitting or discarding this encoder.
    pub fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        snapshot: &EngineSnapshot,
    ) -> Result<Option<FrameOutput>, OverlayError> {
        if self.pending_free.is_some() {
            return Err(OverlayError::FramePending);
        }
        let Some(backend) = self.backend.as_mut() else {
            return Ok(None);
        };
        if self.size.width == 0 || self.size.height == 0 {
            return Ok(None);
        }
        if self.zoom_pending {
            backend.context.set_zoom_factor(self.zoom);
            self.zoom_pending = false;
        }
        let mut raw_input = backend.input.take_egui_input(&self.window);
        let pixels_per_point = egui_winit::pixels_per_point(&backend.context, &self.window);
        raw_input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(self.size.width as f32, self.size.height as f32) / pixels_per_point,
        ));
        let mut actions = Vec::new();
        let mut output = backend.context.run_pass(raw_input, |ctx| {
            actions = self.ui.capture(ctx, snapshot);
        });
        self.zoom = backend.context.zoom_factor();
        backend
            .input
            .handle_platform_output(&self.window, output.platform_output);
        let repaint_after = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
        let pixels_per_point = output.pixels_per_point;
        let jobs = backend.context.tessellate(output.shapes, pixels_per_point);
        for (id, deltas) in output.textures_delta.set.drain() {
            for delta in deltas {
                backend.renderer.update_texture(device, queue, id, &delta);
            }
        }
        let descriptor = ScreenDescriptor {
            size_in_pixels: [self.size.width, self.size.height],
            pixels_per_point,
        };
        let callback_buffers =
            backend
                .renderer
                .update_buffers(device, queue, encoder, &jobs, &descriptor);
        if !callback_buffers.is_empty() {
            queue.submit(callback_buffers);
        }
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("flex-tools egui overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            backend
                .renderer
                .render(&mut pass.forget_lifetime(), &jobs, &descriptor);
        }
        self.pending_free = Some(output.textures_delta.free.drain().collect());
        Ok(Some(FrameOutput {
            batch: commands_for(snapshot, &actions),
            repaint_after,
        }))
    }

    /// Release egui textures after the host has submitted the encoder, or
    /// discarded it and all associated commands. Harmless when no frame exists.
    pub fn finish_frame(&mut self) {
        if let (Some(backend), Some(ids)) = (&mut self.backend, self.pending_free.take()) {
            for id in ids {
                backend.renderer.free_texture(&id);
            }
        }
    }
}
