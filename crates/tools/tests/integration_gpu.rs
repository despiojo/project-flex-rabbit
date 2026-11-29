#![cfg(all(feature = "integration", target_os = "windows"))]

use std::{sync::Arc, time::Duration};

use flex_tools::{
    Command, DebugDraw, EngineSnapshot, Metrics, Parameters, Scenario, ToolsUi,
    integration::{OverlayError, ToolsOverlay},
};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceId, ElementState, MouseButton, WindowEvent},
    platform::windows::EventLoopBuilderExtWindows,
};

fn snapshot() -> EngineSnapshot {
    let parameters = Parameters::default();
    EngineSnapshot {
        paused: false,
        scenario: Scenario {
            name: "test".into(),
            seed: 1,
            parameters: parameters.clone(),
        },
        parameters,
        selected_body: None,
        debug_draw: DebugDraw::default(),
        metrics: Metrics::default(),
        scene_examples: Vec::new(),
        active_scene_example: None,
    }
}

fn pause_button_position(
    size: PhysicalSize<u32>,
    native_scale: f32,
    state: &EngineSnapshot,
) -> PhysicalPosition<f64> {
    let context = egui::Context::default();
    context.set_zoom_factor(1.25);
    let mut tools = ToolsUi::default();
    tools.set_enabled(true);
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size.width as f32, size.height as f32) / (native_scale * 1.25),
        )),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(native_scale);
    let mut warmup = context.run_pass(input.clone(), |ctx| {
        tools.capture(ctx, state);
    });
    warmup.textures_delta.clear();
    let mut output = context.run_pass(input, |ctx| {
        tools.capture(ctx, state);
    });
    let position = output.shapes.iter().find_map(|shape| {
        if let egui::epaint::Shape::Text(text) = &shape.shape {
            (text.galley.text() == "Pause").then(|| text.pos + text.galley.rect.center().to_vec2())
        } else {
            None
        }
    });
    let scale = output.pixels_per_point;
    output.textures_delta.clear();
    let position = position.expect("pause button shape");
    PhysicalPosition::new(f64::from(position.x * scale), f64::from(position.y * scale))
}

#[test]
#[allow(deprecated)]
fn paints_over_existing_gpu_content_and_obeys_lifecycle() {
    let mut builder = winit::event_loop::EventLoop::builder();
    builder.with_any_thread(true);
    let event_loop = builder.build().expect("Windows event loop");
    let window = Arc::new(
        event_loop
            .create_window(
                winit::window::Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(640, 480)),
            )
            .expect("hidden window"),
    );
    let size = window.inner_size();

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let surface = instance
        .create_surface(window.clone())
        .expect("window surface");
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    })) else {
        eprintln!("No Vulkan adapter; GPU integration test skipped");
        return;
    };
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("GPU device");
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("tools integration test target"),
        size: wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let mut overlay = ToolsOverlay::new(window.clone(), format);
    assert!(!overlay.is_enabled());
    let response = overlay.on_window_event(&WindowEvent::Focused(true));
    assert!(!response.consumed && !response.repaint);
    assert_eq!(
        overlay.set_zoom_factor(f32::NAN),
        Err(OverlayError::InvalidZoom)
    );
    assert_eq!(overlay.set_zoom_factor(0.0), Err(OverlayError::InvalidZoom));
    overlay.set_zoom_factor(1.25).unwrap();
    let state = snapshot();
    let mut encoder = device.create_command_encoder(&Default::default());
    assert!(
        overlay
            .paint(&device, &queue, &mut encoder, &view, &state)
            .unwrap()
            .is_none()
    );
    overlay.enable(&device).unwrap();
    let response = overlay.on_window_event(&WindowEvent::Resized(size));
    assert!(response.repaint && !response.consumed);
    overlay.resize(PhysicalSize::new(0, 0));
    assert!(
        overlay
            .paint(&device, &queue, &mut encoder, &view, &state)
            .unwrap()
            .is_none()
    );
    overlay.resize(size);

    for frame_index in 0..2 {
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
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
        }
        let frame = overlay
            .paint(&device, &queue, &mut encoder, &view, &state)
            .unwrap()
            .unwrap();
        assert!(frame.batch.commands.is_empty());
        assert!(frame.batch.rejected.is_empty());
        assert_eq!(overlay.disable(), Err(OverlayError::FramePending));
        assert!(matches!(
            overlay.paint(&device, &queue, &mut encoder, &view, &state),
            Err(OverlayError::FramePending)
        ));
        if frame_index == 1 {
            let bytes_per_row = (size.width * 4).div_ceil(256) * 256;
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("tools integration test readback"),
                size: (bytes_per_row * size.height) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(size.height),
                    },
                },
                texture.size(),
            );
            queue.submit([encoder.finish()]);
            overlay.finish_frame();
            let (send, receive) = std::sync::mpsc::channel();
            buffer.map_async(wgpu::MapMode::Read, .., move |result| {
                send.send(result).unwrap();
            });
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(30)),
                })
                .unwrap();
            receive
                .recv_timeout(Duration::from_secs(30))
                .unwrap()
                .unwrap();
            let mapped = buffer.get_mapped_range(..).unwrap();
            let nonblack = mapped
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[0] != 0 || pixel[1] != 0 || pixel[2] != 0)
                .count();
            assert!(nonblack > 100, "egui must paint over the host scene");
            let bottom_right = ((size.height - 1) * bytes_per_row + (size.width - 1) * 4) as usize;
            assert_eq!(
                &mapped[bottom_right..bottom_right + 4],
                &[0, 0, 0, 255],
                "overlay must preserve the untouched scene"
            );
            drop(mapped);
            buffer.unmap();
        } else {
            queue.submit([encoder.finish()]);
            overlay.finish_frame();
        }
    }

    overlay.set_zoom_factor(1.5).unwrap();
    overlay.set_zoom_factor(1.25).unwrap();
    let mut encoder = device.create_command_encoder(&Default::default());
    assert!(
        overlay
            .paint(&device, &queue, &mut encoder, &view, &state)
            .unwrap()
            .is_some()
    );
    queue.submit([encoder.finish()]);
    overlay.finish_frame();
    let position = pause_button_position(size, window.scale_factor() as f32, &state);
    let _ = overlay.on_window_event(&WindowEvent::Focused(true));
    let moved = overlay.on_window_event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position,
    });
    assert!(moved.repaint);
    for (mouse_state, expected) in [
        (ElementState::Pressed, Vec::new()),
        (ElementState::Released, vec![Command::SetPaused(true)]),
    ] {
        let response = overlay.on_window_event(&WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: mouse_state,
            button: MouseButton::Left,
        });
        assert!(response.repaint);
        let mut encoder = device.create_command_encoder(&Default::default());
        let output = overlay
            .paint(&device, &queue, &mut encoder, &view, &state)
            .unwrap()
            .unwrap();
        assert_eq!(output.batch.commands, expected);
        queue.submit([encoder.finish()]);
        overlay.finish_frame();
    }
    overlay.disable().unwrap();
    assert!(!overlay.is_enabled());
    overlay.enable(&device).unwrap();
    overlay.disable().unwrap();

    let config = surface
        .get_default_config(&adapter, size.width, size.height)
        .unwrap();
    surface.configure(&device, &config);
    match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(frame)
        | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
            let view = frame.texture.create_view(&Default::default());
            let mut surface_overlay = ToolsOverlay::new(window, config.format);
            surface_overlay.enable(&device).unwrap();
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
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
            }
            assert!(
                surface_overlay
                    .paint(&device, &queue, &mut encoder, &view, &state)
                    .unwrap()
                    .is_some()
            );
            queue.submit([encoder.finish()]);
            surface_overlay.finish_frame();
            queue.present(frame);
            println!("Vulkan surface overlay submitted");
        }
        status => {
            eprintln!("Surface overlay skipped because hidden window was unavailable: {status:?}")
        }
    }
    assert!(
        pollster::block_on(scope.pop()).is_none(),
        "wgpu validation failed"
    );
}
