//! LayerLens: the standalone application (GUI by default) and the command-line interface (with a subcommand).
//! The binaries `layerlens` and `layerlens-gui` are thin shells around this library.
#![allow(missing_docs)]

mod app;
mod assembly;
mod bambu;
mod calibrate;
mod camera;
mod cli;
mod dialogs;
mod filaments;
mod inspect;
mod jobs;
mod lens;
mod load;
mod optimize;
mod prefs;
mod quit;
mod scenes;
mod screenshot;
mod settings;
mod sim;
mod simulator;
mod startup;
mod theme;
mod tour;
mod tours;
mod update;
mod welcome;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn start_log() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
}

/// The `layerlens` command: a subcommand, or else the window. Gives the exit code.
pub fn main_with_args() -> i32 {
    start_log();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("render") => cli::render(&args[1..]),
        Some("info") => cli::info(&args[1..]),
        Some("inspect") => cli::inspect(&args[1..]),
        Some("optimize") => cli::optimize(&args[1..]),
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
                        return cli::EXIT_INPUT;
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
            let launch = update::Launch { scenes, sim: sim_file.map(PathBuf::from), no_sim };
            match sim {
                Ok(sim) => gui(file, launch, sim),
                Err(e) => {
                    eprintln!("Bad --sim: {e}.");
                    cli::EXIT_INPUT
                }
            }
        }
    }
}

/// The window alone, for `layerlens-gui`: no subcommands, and the first argument that is no option is the file.
pub fn main_gui() -> i32 {
    start_log();
    let file = std::env::args_os().skip(1).find(|a| !a.to_string_lossy().starts_with("--")).map(PathBuf::from);
    let sim = match app::simulation_path() {
        Some(own) => sim::Sim::from_app_file(own),
        None => sim::Sim::default(),
    };
    gui(file, update::Launch::default(), sim)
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

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.app.guard_close(ctx);
    }

    fn on_exit(&mut self) {
        self.app.close();
        if let Some(restart) = self.app.take_restart()
            && let Err(e) = restart.start()
        {
            startup::report_restart(&e);
        }
    }
}

/// The window's and the taskbar's icon.
fn window_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon/icon-256.png")).ok()
}

fn gui(file: Option<PathBuf>, launch: update::Launch, sim: sim::Sim) -> i32 {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LayerLens")
        // Linux desktops match the window to `layerlens.desktop` by this.
        .with_app_id("layerlens")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1100.0, 640.0])
        .with_drag_and_drop(true);
    if cfg!(target_os = "macos") {
        viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    } else {
        viewport = viewport.with_decorations(false);
    }
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
    if let egui_wgpu::WgpuSetup::CreateNew(c) = &mut wgpu_options.wgpu_setup {
        c.device_descriptor = Arc::new(device_descriptor);
        c.power_preference = layerlens_render::wgpu::PowerPreference::HighPerformance;
    }
    // A slow sample in the queue delays the next input, so queue as few frames as possible.
    wgpu_options.surface.desired_maximum_frame_latency = Some(1);
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Wgpu, wgpu_options, centered: true, ..Default::default() };
    let started = Arc::new(AtomicBool::new(false));
    let running = started.clone();
    let start: eframe::AppCreator = Box::new(move |cc| {
        let rs = cc.wgpu_render_state.clone().ok_or("the wgpu renderer is not available")?;
        let mut app = app::App::with_scenes(&cc.egui_ctx, rs, false, &launch.scenes);
        app.sim = sim;
        if let Some(f) = app::settings_path() {
            app.keep_prefs(f);
        }
        if let Some(f) = app::camera_path() {
            app.keep_camera(f);
        }
        if let Some(f) = file {
            app.open(f, None);
        }
        // Only here: no screenshot, script, test or subcommand ever looks for updates.
        app.update.launch = launch;
        let ctx = cc.egui_ctx.clone();
        app.update.start(app.prefs.prefs.updates, Arc::new(move || ctx.request_repaint()));
        running.store(true, Ordering::Relaxed);
        Ok(Box::new(GuiApp { app }))
    });
    // A GPU that lacks something may only show while the pipelines are made, and that panics.
    let result = catch_unwind(AssertUnwindSafe(|| eframe::run_native("LayerLens", options, start)));
    let problem = match result {
        Ok(Ok(())) => return 0,
        Ok(Err(e)) => e.to_string(),
        Err(panic) => jobs::panic_error(panic),
    };
    let title = if started.load(Ordering::Relaxed) { "LayerLens stopped" } else { "LayerLens couldn't start" };
    startup::report(title, &problem);
    2
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_window_icon_is_readable() {
        let icon = super::window_icon().expect("a PNG");
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}
