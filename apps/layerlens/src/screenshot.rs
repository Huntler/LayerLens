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
    /// The SIMULATION page shows the calibration instead of the print.
    pub calibrating: bool,
    /// The step of the CALIBRATE wizard.
    pub step: usize,
    /// All sections unfolded.
    pub advanced: bool,
    pub scale: f32,
    /// While an export runs.
    pub saving: bool,
    /// The assembly instead of the plate.
    pub assembly: bool,
    /// The entry of the INSPECT page to look at, from 1; 0 for the whole print.
    pub item: usize,
    /// The question asked on quitting with unsaved filaments.
    pub quit: bool,
    pub sim: Sim,
}

pub fn take(file: Option<PathBuf>, out: &Path, shot: Shot) -> Result<(), (i32, String)> {
    take_with(file, out, shot, |_| ())
}

/// Like [`take`]; `prepare` sets the app up before the first frame.
fn take_with(file: Option<PathBuf>, out: &Path, shot: Shot, prepare: impl FnOnce(&mut App)) -> Result<(), (i32, String)> {
    let Shot { size, page, calibrating, step, advanced, scale, saving, assembly, item, quit, sim } = shot;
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

    if quit {
        app.ask_quit();
    }
    prepare(&mut app);
    if advanced {
        app.adv = [true; 7];
    }
    let ppp = scale.max(0.5);
    let px = [((size[0] as f32) * ppp) as u32, ((size[1] as f32) * ppp) as u32];
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(size[0] as f32, size[1] as f32));
    let mut output = None;
    let mut t0 = std::time::Instant::now();
    let mut looked = item == 0;
    // Run frames until the viewport has converged (or a time limit), so the screenshot shows a finished render.
    for frame in 0..400 {
        let mut input = egui::RawInput { screen_rect: Some(screen), time: Some(frame as f64 / 60.0 + 10.0), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        let out_frame = ctx.run_ui(input, |ui| app.ui(ui));
        if assembly && frame == 0 {
            app.show_assembly(true);
            if !app.assembly.shown {
                return Err((EXIT_INPUT, "The file has no assembly.".into()));
            }
            t0 = std::time::Instant::now(); // the limit is for the picture
        }
        if !looked && frame > 1 && app.inspection().is_some() {
            looked = true;
            (0..item).for_each(|_| app.look_further(1));
            ctx.request_repaint();
        }
        if saving && frame == 2 {
            // Start a real export to a scratch file and capture the UI while it runs.
            app.start_export(std::env::temp_dir().join("layerlens-screenshot-export.png"));
        }
        let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
        let done = frame > 3 && !ctx.has_requested_repaint() || app.doc.is_none() && frame > 30;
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
    fn plates_and_assembly_switch() {
        let Ok(rs) = gpu() else { return };
        let dir = std::env::temp_dir().join(format!("layerlens-assembly-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (file, other) = (dir.join("two.gcode.3mf"), dir.join("print.gcode"));
        std::fs::write(&file, crate::assembly::tests::project()).expect("project");
        std::fs::write(&other, layerlens_gcode::synth::cylinder(20.0, 3.0, [50.0, 50.0])).expect("print");
        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs, true, &[]);
        let shown = |app: &App| app.shown_scene().expect("a scene").id();
        app.open(file.clone(), None);
        frame(&ctx, &mut app);
        let plate = shown(&app);
        app.camera.yaw = 0.9;

        app.show_assembly(true);
        frame(&ctx, &mut app);
        let assembly = shown(&app);
        assert!(app.shown_scene().is_some_and(|s| s.is_assembly()) && app.assembly.job.is_none());
        assert_ne!(app.camera.yaw, 0.9);
        // There and back: nothing is built again, and each view keeps its camera.
        app.show_assembly(false);
        assert_eq!((shown(&app), app.camera.yaw), (plate, 0.9));
        app.open(file, Some(2));
        frame(&ctx, &mut app);
        assert_eq!(app.doc.as_ref().and_then(|d| d.plate), Some(2));
        app.show_assembly(true);
        frame(&ctx, &mut app);
        assert_eq!(shown(&app), assembly, "another plate keeps the assembly");
        // Another simulation needs another assembly.
        app.sim.switch(!app.sim.is_on());
        app.show_assembly(false);
        app.show_assembly(true);
        frame(&ctx, &mut app);
        assert_ne!(shown(&app), assembly);
        // A file without one goes back to the plate.
        app.open(other, None);
        frame(&ctx, &mut app);
        assert!(!app.assembly.shown);
        app.show_assembly(true);
        assert!(!app.assembly.shown && app.shown_scene().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The result of a search and the popup are drawn, and without Bambu Studio the search ends in that popup.
    #[test]
    fn the_optimize_page_shows_the_result_and_what_is_missing() {
        let Ok(rs) = gpu() else { return };
        let shot = || Shot {
            size: [1440, 900],
            page: Page::Optimize,
            calibrating: false,
            step: 0,
            advanced: false,
            scale: 1.0,
            saving: false,
            assembly: false,
            item: 0,
            quit: false,
            sim: Sim::default(),
        };
        let dir = std::env::temp_dir().join(format!("layerlens-optimize-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let show = |app: &mut App| {
            let (live, found) = crate::optimize::tests::example();
            app.optimize.show_found("TinyMaker side.gcode.3mf", live, found);
        };
        let files = ["start.png", "result.png", "popup.png"].map(|f| dir.join(f));
        take_with(None, &files[0], shot(), |_| ()).expect("drawn");
        take_with(None, &files[1], shot(), show).expect("drawn");
        take_with(None, &files[2], shot(), |app| app.notice = Some(["THE SETTINGS CAN'T BE OPTIMIZED".into(), crate::bambu::MISSING.into()]))
            .expect("drawn");
        let pictures = files.map(|f| std::fs::read(f).expect("a picture"));
        assert!(pictures[0] != pictures[1] && pictures[0] != pictures[2]);
        // To look at them: LAYERLENS_KEEP=1 cargo test the_optimize_page
        if std::env::var_os("LAYERLENS_KEEP").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }

        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs, true, &[]);
        app.page = Page::Optimize;
        let open = Some(("part.gcode.3mf".to_string(), Arc::new(Vec::new()), 1));
        app.optimize.start(open, None, &Default::default(), Arc::new(|| ()));
        let start = std::time::Instant::now();
        while app.notice.is_none() && start.elapsed().as_secs() < 10 {
            frame(&ctx, &mut app);
        }
        assert!(app.notice.as_ref().is_some_and(|n| n[1].contains("Bambu Studio must be installed")), "{:?}", app.notice);
        assert!(app.optimize.job.is_none() && app.optimize.found.is_none());
    }

    /// Looking at a flaw moves the camera, the lens and the view, and leaves all of them as they were.
    #[test]
    fn an_inspection_leaves_no_trace() {
        let Ok(rs) = gpu() else { return };
        let print = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../layerlens-engine/demo_assets/overhang-fail.gcode.3mf");
        if !print.exists() {
            return;
        }
        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs, true, &[]);
        app.sim.config.enabled = true;
        app.sim.config.method = layerlens_simulate::config::Method::Fast;
        app.sim.switch(true);
        app.open(print, None);
        frame(&ctx, &mut app);
        app.setting.options_mut().lens.dof = true;
        app.camera.yaw = 0.9;
        frame(&ctx, &mut app);
        let (camera, setting, view, light) = (app.camera, app.setting.clone(), app.view, app.light);
        let scene = |app: &App| app.shown_scene().map(|s| (s.view(), s.setting())).expect("a scene");
        let before = scene(&app);

        app.page = Page::Inspect;
        frame(&ctx, &mut app);
        let found = app.inspection().expect("looked over");
        assert!(found.report.count(layerlens_inspect::Severity::Severe) > 0, "the slab hangs in the air");
        app.look_further(1);
        frame(&ctx, &mut app);
        let (shown, lens) = scene(&app);
        assert!(shown.frame.is_some() && shown.color_by == layerlens_render::ColorBy::Findings && !lens.options().lens.dof);
        assert!(app.camera != camera && app.setting == setting && app.view == view);

        // Back, and a click on the ring of the worst one leads there again.
        app.look_at(None);
        for _ in 0..3 {
            frame(&ctx, &mut app);
        }
        let shown = app.shown_scene().expect("a scene").clone();
        let drawn = app.sv.viewport().expect("drawn");
        let at = drawn.last_frame().and_then(|f| f.project(found.report.findings[0].at)).expect("in front");
        let (o, d) = drawn.ray(&shown, at).expect("a ray");
        let lines = crate::inspect::measures(&found, o, d, 0).expect("a line there");
        assert!(lines.iter().any(|l| l.starts_with("LAYER")) && lines.iter().any(|l| l.starts_with("WIDTH")), "{lines:?}");
        let rect = app.picture.expect("shown");
        let pos = rect.min + egui::Vec2::new(at[0], at[1]) / ctx.pixels_per_point();
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![]] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1200.0, 700.0));
            let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| app.ui(ui));
        }
        assert!(app.inspect.selected.is_some(), "the click chose nothing");

        app.page = Page::View;
        frame(&ctx, &mut app);
        assert!(app.camera == camera && app.setting == setting && app.view == view && app.light == light);
        assert!(scene(&app) == before);
        // Without a simulation there is nothing to inspect.
        app.sim.switch(false);
        app.set_model_rotation(90.0);
        app.page = Page::Inspect;
        frame(&ctx, &mut app);
        assert!(app.inspection().is_none() && app.inspect.selected.is_none());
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

        let book = app.catalog.get("book").expect("book");
        assert_ne!(app.setting.id(), "book");
        app.setting = app.setting.with_def(book);
        let lens = &mut app.setting.options_mut().lens;
        (lens.dof, lens.aperture_mm, lens.model, lens.focus) = (false, 7.0, layerlens_render::LensModel::ALL[2], Some([1.0; 3]));
        app.camera.yaw = 0.7;
        app.light.azimuth_deg = 20.0;
        app.samples = 128;
        app.output = crate::app::OutputSize::View;
        frame(&ctx, &mut app);
        app.save_camera();
        let check = |app: &App| {
            assert_eq!(app.setting.id(), "book");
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
            crate::lens::LensScene { setting: crate::lens::LensSetting { kind: Some("studio".into()), ..Default::default() }, ..Default::default() };
        let lens = dir.join("scene.lens");
        crate::lens::save(&lens, &scene, &std::fs::read(&print).expect("print")).expect("save");
        load(&mut app, &lens);
        assert_eq!(app.setting.id(), "studio");
        app.camera.yaw = 2.0;
        frame(&ctx, &mut app);
        load(&mut app, &print);
        check(&app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
