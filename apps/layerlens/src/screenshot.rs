//! `layerlens screenshot`: runs the GUI offscreen (no window), renders egui into a texture and saves a PNG.
//! Used for design review (§16 A11).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui_wgpu::wgpu;

use crate::app::{App, Page};
use crate::cli::{EXIT_GPU, EXIT_INPUT};
use crate::sim::Sim;

pub fn gpu() -> Result<egui_wgpu::RenderState, String> {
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
    /// The scene, if not the automatic one.
    pub setting: Option<String>,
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
    let Shot { size, page, setting, calibrating, step, advanced, scale, saving, sim } = shot;
    let rs = gpu().map_err(|e| (EXIT_GPU, format!("No usable GPU: {e}.")))?;
    let ctx = egui::Context::default();
    let mut app = App::with_scenes(&ctx, rs.clone(), true, &[]);
    app.sim = sim;
    if let Some(f) = crate::app::scenes_path() {
        app.keep_scenes(f);
    }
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
        if frame == 1
            && let Some(def) = setting.as_deref().and_then(|id| app.catalog.get(id))
        {
            app.set_scene(def);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of the app.
    fn frame(ctx: &egui::Context, app: &mut App) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1200.0, 700.0));
        let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui));
    }

    #[test]
    fn a_slider_on_the_scenes_page_changes_the_shown_scene_and_stays() {
        let Ok(rs) = gpu() else { return };
        let dir = std::env::temp_dir().join(format!("layerlens-tune-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let print = dir.join("print.gcode");
        std::fs::write(&print, layerlens_gcode::synth::cylinder(20.0, 30.0, [50.0, 50.0])).expect("print");
        let ctx = egui::Context::default();
        let start = || {
            let mut app = App::with_scenes(&ctx, rs.clone(), true, &[]);
            app.keep_scenes(dir.join("scenes.toml"));
            app
        };
        let mut app = start();
        app.open(print.clone(), None);
        frame(&ctx, &mut app);
        app.page = Page::Scenes;
        let width = |app: &App| app.doc.as_ref().expect("print").scene.setting().def.manifest.params.values[0][0];
        assert_eq!((app.setting.id(), width(&app)), ("bed", 256.0));
        let send = |app: &mut App, event| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1200.0, 700.0));
            let input = egui::RawInput { screen_rect: Some(screen), events: vec![event], ..Default::default() };
            let _ = ctx.run_ui(input, |ui| app.ui(ui));
        };
        // PLATE WIDTH is the first slider; look for it from the top.
        for y in (140..220).step_by(8) {
            let at = |x| egui::Pos2::new(x, y as f32);
            let button =
                |x, pressed| egui::Event::PointerButton { pos: at(x), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            for e in [egui::Event::PointerMoved(at(120.0)), button(120.0, true), egui::Event::PointerMoved(at(310.0)), button(310.0, false)] {
                send(&mut app, e);
            }
            if width(&app) != 256.0 {
                break;
            }
        }
        let wide = width(&app);
        assert!(wide > 500.0, "{wide}");
        // The arrow keys take small steps from there.
        for _ in 0..3 {
            for pressed in [true, false] {
                let key = egui::Key::ArrowLeft;
                send(&mut app, egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() });
            }
        }
        assert_eq!(width(&app), wide - 3.0);
        let wide = width(&app);
        app.save_scenes();
        assert_eq!(start().catalog.get("bed").expect("bed").manifest.params.values[0][0], wide);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_capture_is_the_custom_scene_until_it_is_removed() {
        use crate::captures::{CUSTOM, sample_ply};
        let Ok(rs) = gpu() else { return };
        let dir = std::env::temp_dir().join(format!("layerlens-captures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config")).expect("dir");
        let (file, copy) = (dir.join("config/scenes.toml"), dir.join("config/splats/room.ply"));
        let (room, bad, print) = (dir.join("room.ply"), dir.join("bad.ply"), dir.join("print.gcode"));
        std::fs::write(&room, sample_ply()).expect("room");
        std::fs::write(&bad, "nonsense").expect("bad");
        std::fs::write(&print, layerlens_gcode::synth::cylinder(20.0, 30.0, [50.0, 50.0])).expect("print");
        let ctx = egui::Context::default();
        let start = || {
            let mut app = App::with_scenes(&ctx, rs.clone(), true, &[]);
            app.keep_scenes(file.clone());
            app.keep_camera(dir.join("config/camera.toml"));
            frame(&ctx, &mut app);
            app.open(print.clone(), None);
            frame(&ctx, &mut app);
            assert!(app.doc.as_ref().is_some_and(|d| d.scene.setting_error().is_none()));
            app
        };
        let mut app = start();
        assert!(app.catalog.get(CUSTOM).is_none());
        app.import_capture(bad.clone());
        frame(&ctx, &mut app);
        assert!(app.catalog.get(CUSTOM).is_none() && app.setting.id() == "bed");

        app.page = Page::Scenes;
        app.import_capture(room.clone());
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        assert!(app.setting.id() == CUSTOM && copy.exists());
        let shown = |app: &App| app.doc.as_ref().and_then(|d| d.scene.setting().def.splats.as_ref().map(|s| s.count()));
        assert_eq!(shown(&app), Some(1681));
        // A later import that fails leaves it alone.
        app.import_capture(bad.clone());
        frame(&ctx, &mut app);
        assert!(app.setting.id() == CUSTOM && copy.exists());
        app.save_camera();

        // It is there at the next start, and the kept scene too.
        let mut app = start();
        assert_eq!((app.setting.id(), shown(&app)), (CUSTOM, Some(1681)));
        // When its copy is gone, CUSTOM can't be chosen, but comes back with the file.
        std::fs::remove_file(&copy).expect("remove");
        assert_ne!(start().setting.id(), CUSTOM);
        std::fs::copy(&room, &copy).expect("copy");
        assert_eq!(start().setting.id(), CUSTOM);

        // Another one, named by a trainer, takes its place; so does one with the same name from elsewhere.
        for (folder, kept) in [("a/desk/point_cloud/iteration_7", "desk.ply"), ("b/desk/point_cloud/iteration_7", "desk-2.ply")] {
            let trained = dir.join(folder);
            std::fs::create_dir_all(&trained).expect("dir");
            std::fs::copy(&room, trained.join("point_cloud.ply")).expect("copy");
            app.import_capture(trained.join("point_cloud.ply"));
            frame(&ctx, &mut app);
            let c = app.scenes.active().expect("capture");
            assert_eq!((c.name.as_str(), c.file.as_str()), ("desk", kept));
            let files: Vec<_> = std::fs::read_dir(dir.join("config/splats")).expect("splats").flatten().map(|e| e.file_name()).collect();
            assert_eq!(files, [kept]);
        }
        let copy = dir.join("config/splats/desk-2.ply");

        app.remove_capture();
        assert!(app.catalog.get(CUSTOM).is_none() && app.setting.id() != CUSTOM && !copy.exists() && room.exists());
        app.save_scenes();
        assert!(start().catalog.get(CUSTOM).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_camera_and_the_scene_stay() {
        let Ok(rs) = gpu() else { return };
        let dir = std::env::temp_dir().join(format!("layerlens-camera-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (file, print) = (dir.join("camera.toml"), dir.join("print.gcode"));
        std::fs::write(&print, layerlens_gcode::synth::cylinder(20.0, 30.0, [50.0, 50.0])).expect("print");
        let ctx = egui::Context::default();
        let start = || {
            let mut app = App::with_scenes(&ctx, rs.clone(), true, &[]);
            app.keep_camera(file.clone());
            app
        };
        let load = |app: &mut App, path: &Path| {
            app.open(path.to_path_buf(), None);
            frame(&ctx, app);
            assert!(app.doc.is_some());
        };

        // Without a change nothing is kept, and the app picks the scene.
        let mut app = start();
        load(&mut app, &print);
        app.save_camera();
        assert!(!file.exists());

        let studio = app.catalog.get("studio").expect("studio");
        assert_ne!(app.setting.id(), "studio");
        app.setting = app.setting.with_def(studio);
        let lens = &mut app.setting.options_mut().lens;
        (lens.dof, lens.aperture_mm, lens.model, lens.focus) = (false, 7.0, layerlens_render::LensModel::ALL[2], Some([1.0; 3]));
        app.camera.yaw = 0.7;
        app.light.azimuth_deg = 20.0;
        app.samples = 128;
        app.output = crate::app::OutputSize::View;
        frame(&ctx, &mut app);
        app.save_camera();
        let check = |app: &App| {
            assert_eq!(app.setting.id(), "studio");
            let l = app.setting.options().lens;
            assert_eq!((l.dof, l.aperture_mm, l.model, l.focus), (false, 7.0, layerlens_render::LensModel::ALL[2], None));
            assert_eq!((app.camera.yaw, app.light.azimuth_deg, app.samples), (0.7, 20.0, 128));
            assert!(app.output == crate::app::OutputSize::View);
        };
        load(&mut app, &print);
        check(&app);
        let mut app = start();
        check(&app);
        load(&mut app, &print);
        check(&app);

        // A scene file shows its own settings and leaves the kept ones alone.
        let scene =
            crate::lens::LensScene { setting: crate::lens::LensSetting { kind: Some("bed".into()), ..Default::default() }, ..Default::default() };
        let lens = dir.join("scene.lens");
        crate::lens::save(&lens, &scene, &std::fs::read(&print).expect("print")).expect("save");
        load(&mut app, &lens);
        assert_eq!(app.setting.id(), "bed");
        app.camera.yaw = 2.0;
        frame(&ctx, &mut app);
        load(&mut app, &print);
        check(&app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
