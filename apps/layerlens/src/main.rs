//! LayerLens: the standalone application (GUI by default) and the command-line interface (with a subcommand).
#![allow(missing_docs)]

mod app;
mod calibrate;
mod camera;
mod captures;
mod cli;
mod filaments;
mod jobs;
mod lens;
mod load;
mod scene_page;
mod scenes;
mod screenshot;
mod sim;
mod simulator;
mod theme;

use std::path::PathBuf;
use std::sync::Arc;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("render") => cli::render(&args[1..]),
        Some("info") => cli::info(&args[1..]),
        Some("scenes") => cli::scenes(&args[1..]),
        Some("looks") => cli::looks(&args[1..]),
        Some("screenshot") => cli::screenshot(&args[1..]),
        Some("--help" | "-h" | "help") => {
            println!("{}", cli::USAGE);
            0
        }
        Some("--version" | "-V") => {
            println!("layerlens {}", env!("CARGO_PKG_VERSION"));
            0
        }
        _ => {
            // `layerlens [FILE] [--scenes DIR]… [--sim CONFIG] [--no-sim]`
            let mut file = None;
            let mut scenes = Vec::new();
            let mut sim_file = None;
            let mut no_sim = false;
            let mut it = args.iter();
            while let Some(a) = it.next() {
                if a == "--scenes" {
                    scenes.extend(it.next().map(PathBuf::from));
                } else if a == "--sim" {
                    sim_file = it.next();
                    if sim_file.is_none() {
                        eprintln!("--sim needs a config file.");
                        std::process::exit(cli::EXIT_INPUT);
                    }
                } else if a == "--no-sim" {
                    no_sim = true;
                } else if !a.starts_with("--") {
                    file = Some(PathBuf::from(a));
                }
            }
            let sim = match (sim_file, app::simulation_path()) {
                (None, Some(own)) => Ok(sim::Sim::from_app_file(own)),
                _ => sim::Sim::from_flags(sim_file.map(String::as_str), no_sim),
            };
            match sim {
                Ok(sim) => gui(file, scenes, sim),
                Err(e) => {
                    eprintln!("Bad --sim: {e}.");
                    cli::EXIT_INPUT
                }
            }
        }
    };
    std::process::exit(code);
}

/// Device limits and features the app asks for (the adapter's maxima for storage buffers, so big volumes fit;
/// timestamp queries when available, for frame pacing).
pub fn device_descriptor(adapter: &layerlens_render::wgpu::Adapter) -> layerlens_render::wgpu::DeviceDescriptor<'static> {
    layerlens_render::wgpu::DeviceDescriptor {
        label: Some("layerlens"),
        required_features: layerlens_render::optional_features(adapter),
        required_limits: layerlens_render::required_limits(adapter),
        ..Default::default()
    }
}

struct GuiApp {
    app: app::App,
}

impl eframe::App for GuiApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.ui(ui);
    }

    fn on_exit(&mut self) {
        self.app.save_camera();
        self.app.save_scenes();
    }
}

fn gui(file: Option<PathBuf>, scene_dirs: Vec<PathBuf>, sim: sim::Sim) -> i32 {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LayerLens")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1100.0, 640.0])
        .with_drag_and_drop(true);
    if cfg!(target_os = "macos") {
        viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    } else {
        viewport = viewport.with_decorations(false);
    }
    let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
    if let egui_wgpu::WgpuSetup::CreateNew(c) = &mut wgpu_options.wgpu_setup {
        c.device_descriptor = Arc::new(device_descriptor);
        c.power_preference = layerlens_render::wgpu::PowerPreference::HighPerformance;
    }
    // A slow sample in the queue delays the next input, so queue as few frames as possible.
    wgpu_options.surface.desired_maximum_frame_latency = Some(1);
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Wgpu, wgpu_options, centered: true, ..Default::default() };
    let result = eframe::run_native(
        "LayerLens",
        options,
        Box::new(move |cc| {
            let rs = cc.wgpu_render_state.clone().ok_or("the wgpu renderer is not available")?;
            let mut app = app::App::with_scenes(&cc.egui_ctx, rs, false, &scene_dirs);
            app.sim = sim;
            if let Some(f) = app::scenes_path() {
                app.keep_scenes(f);
            }
            if let Some(f) = app::camera_path() {
                app.keep_camera(f);
            }
            if let Some(f) = file {
                app.open(f, None);
            }
            Ok(Box::new(GuiApp { app }))
        }),
    );
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("LayerLens couldn't start: {e}.");
            2
        }
    }
}
