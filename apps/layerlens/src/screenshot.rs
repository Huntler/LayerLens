//! `layerlens screenshot`: runs the GUI offscreen (no window), renders egui into a texture and saves a PNG.
//! Used for design review (§16 A11).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui_wgpu::wgpu;

use crate::app::{App, Page};
use crate::cli::{EXIT_GPU, EXIT_INPUT};
use crate::sim::Sim;

fn gpu() -> Result<egui_wgpu::RenderState, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(
        instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() }),
    )
    .map_err(|e| e.to_string())?;
    let (device, queue) = pollster::block_on(adapter.request_device(&crate::device_descriptor(&adapter))).map_err(|e| e.to_string())?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
    Ok(egui_wgpu::RenderState {
        adapter,
        available_adapters: Vec::new(),
        instance,
        device,
        queue,
        target_format: format,
        renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
    })
}

/// What to take a screenshot of.
pub struct Shot {
    pub size: [u32; 2],
    pub page: Page,
    /// The SIMULATION page shows the calibration instead of the print.
    pub calibrating: bool,
    /// The step of the CALIBRATE wizard.
    pub step: usize,
    /// All sections unfolded.
    pub advanced: bool,
    pub scale: f32,
    /// While an export runs.
    pub saving: bool,
    pub sim: Sim,
}

pub fn take(file: Option<PathBuf>, out: &Path, shot: Shot) -> Result<(), (i32, String)> {
    let Shot { size, page, calibrating, step, advanced, scale, saving, sim } = shot;
    let rs = gpu().map_err(|e| (EXIT_GPU, format!("No usable GPU: {e}.")))?;
    let ctx = egui::Context::default();
    let mut app = App::with_scenes(&ctx, rs.clone(), true, &[]);
    app.sim = sim;
    if let Some(f) = file {
        if !f.exists() {
            return Err((EXIT_INPUT, format!("Couldn't open {}: no such file.", f.display())));
        }
        app.open(f, None);
    }
    app.page = page;
    app.calibrating = calibrating;
    app.wizard.go_to(step);

    if advanced {
        app.adv = [true; 7];
    }
    let ppp = scale.max(0.5);
    let px = [((size[0] as f32) * ppp) as u32, ((size[1] as f32) * ppp) as u32];
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(size[0] as f32, size[1] as f32));
    let mut output = None;
    let t0 = std::time::Instant::now();
    // Run frames until the viewport has converged (or a time limit), so the screenshot shows a finished render.
    for frame in 0..400 {
        let mut input = egui::RawInput { screen_rect: Some(screen), time: Some(frame as f64 / 60.0 + 10.0), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        let out_frame = ctx.run_ui(input, |ui| app.ui(ui));
        if saving && frame == 2 {
            // Start a real export to a scratch file and capture the UI while it runs.
            app.start_export(std::env::temp_dir().join("layerlens-screenshot-export.png"));
        }
        let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
        let done = app.doc.is_none() || frame > 3 && !ctx.has_requested_repaint();
        let keep_textures = output.is_none();
        let _ = keep_textures;
        output = Some(out_frame);
        // Textures must be uploaded every frame (font atlas deltas).
        if let Some(o) = &output {
            let mut r = rs.renderer.write();
            for (id, deltas) in &o.textures_delta.set {
                for delta in deltas {
                    r.update_texture(&rs.device, &rs.queue, *id, delta);
                }
            }
        }
        let mid_export = saving && frame > 2 && app.export_progress().is_some_and(|(f, _)| f > 0.25);
        if mid_export || (!saving && done && frame > 2) || t0.elapsed().as_secs() > 60 {
            break;
        }
    }
    let Some(output) = output else { return Err((EXIT_INPUT, "Nothing was drawn.".into())) };
    let jobs = ctx.tessellate(output.shapes, ppp);
    let tex = rs.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("screenshot"),
        size: wgpu::Extent3d { width: px[0], height: px[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: rs.target_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: px, pixels_per_point: ppp };
    let mut enc = rs.device.create_command_encoder(&Default::default());
    {
        let mut r = rs.renderer.write();
        let extra = r.update_buffers(&rs.device, &rs.queue, &mut enc, &jobs, &sd);
        rs.queue.submit(extra);
        let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("screenshot"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut pass = pass.forget_lifetime();
        r.render(&mut pass, &jobs, &sd);
    }
    let row = (px[0] * 4).div_ceil(256) * 256;
    let buf = rs.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("screenshot readback"),
        size: (row * px[1]) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(px[1]) },
        },
        wgpu::Extent3d { width: px[0], height: px[1], depth_or_array_layers: 1 },
    );
    rs.queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().map_err(|e| (EXIT_GPU, e.to_string()))?.map_err(|e| (EXIT_GPU, e.to_string()))?;
    let data = slice.get_mapped_range().map_err(|e| (EXIT_GPU, e.to_string()))?;
    let mut pixels = Vec::with_capacity((px[0] * px[1] * 4) as usize);
    for y in 0..px[1] {
        let s = (y * row) as usize;
        pixels.extend_from_slice(&data[s..s + (px[0] * 4) as usize]);
    }
    drop(data);
    let img = layerlens_render::Image { width: px[0], height: px[1], pixels, metadata: Vec::new() };
    img.save_png(out).map_err(|e| (EXIT_INPUT, e.to_string()))
}
