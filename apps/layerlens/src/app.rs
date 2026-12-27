//! The application: window chrome, layout, control sections, the viewport and the filaments page.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

mod check;
mod chrome;
mod guide;
mod library;
mod options;
mod photo;
mod picture;
mod preview;
mod start;
mod updates;

use crate::assembly;
use crate::camera::{Keeper, Kept};
use crate::filaments;
use crate::lens::{self, LensScene};
use egui::{Color32, Frame, Pos2, Rect, Sense, Stroke, Ui, Vec2, ViewportCommand};
use layerlens_egui::SceneView;
use layerlens_gcode::{self as gcode, HeaderFilaments};
use layerlens_gcode::{Feature, Toolpaths};
use layerlens_optics::{self as optics, Filament, Library, Surface};
use layerlens_render::live::Live;
use layerlens_render::{self as render, Camera, Catalog, Light, Looks, Scene, Setting, SettingDef, View};
use layerlens_simulate::Laying;
use layerlens_simulate::config::Method;
use layerlens_voxel::{self as voxel, Resolution, Volume};

use crate::calibrate::Wizard;
use crate::dialogs::{Ask, Dialogs, Kind, Purpose};
use crate::inspect::{self, Inspection};
use crate::jobs::Job;
use crate::optimize;
use crate::prefs::Store;
use crate::quit::{self, Answer, Quit};
use crate::settings;
use crate::sim::{self, Sim};
use crate::simulator;
use crate::theme::{self, Type, m, tok};
use crate::tour::{Guide, Spot};
use crate::update;
use crate::welcome;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    /// What the print looks like and is made of.
    Preview,
    /// What would go wrong.
    Check,
    /// Better slicer settings.
    Improve,
    /// A picture of the print.
    Photo,
    /// The calibration and the simulation.
    Printer,
    /// The filament library.
    Filaments,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    View,
    Layers,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OutputSize {
    S1080,
    S2048,
    S4096,
    View,
}

#[derive(Clone, Debug, PartialEq)]
enum StatusKind {
    Ready,
    Work,
    Error,
}

/// A loaded print.
pub struct Doc {
    pub name: String,
    pub source: Arc<Vec<u8>>,
    pub plates: Vec<u32>,
    pub plate: Option<u32>,
    /// The toolpaths as read from the file.
    pub base_paths: Arc<Toolpaths>,
    /// The toolpaths as shown: `base_paths` rotated by `rotation_z`.
    pub paths: Arc<Toolpaths>,
    /// The rotation about z (degrees) `paths` and the volume were built with.
    pub rotation_z: f32,
    pub volume: Arc<Volume>,
    pub scene: Scene,
    pub lens_path: Option<PathBuf>,
    /// What is wrong with the simulated print; none while it is simulated and without a simulation.
    pub inspection: Option<Arc<Inspection>>,
    /// How the printed objects go together, when the project says so.
    pub assembly: Option<Arc<gcode::Assembly>>,
    /// The kinds of lines it has, a bit for each [`Feature`].
    pub features: u16,
    /// It holds the model, so that it can be sliced with other settings.
    pub improvable: bool,
    /// The print time in seconds, as the slicer says.
    pub time: Option<f64>,
}

pub struct Loaded {
    name: String,
    source: Arc<Vec<u8>>,
    plates: Vec<u32>,
    plate: Option<u32>,
    base_paths: Arc<Toolpaths>,
    paths: Arc<Toolpaths>,
    rotation_z: f32,
    volume: Arc<Volume>,
    scene: Scene,
    /// The scene is an empty plate that the simulation fills.
    grows: bool,
    filaments: Vec<Filament>,
    lens: Option<LensScene>,
    lens_path: Option<PathBuf>,
    setting: Setting,
    resolution: Resolution,
    /// The simulation a `.lens` scene asks for.
    lens_sim: Option<Sim>,
    assembly: Option<Arc<gcode::Assembly>>,
    features: u16,
    improvable: bool,
    time: Option<f64>,
}

/// A rebuilt volume: the rotated toolpaths, their rotation in degrees, the volume, its scene and what is wrong with the print.
type Rebuilt = (Arc<Toolpaths>, f32, Arc<Volume>, Scene, Option<Arc<Inspection>>);

pub struct App {
    rs: egui_wgpu::RenderState,
    pub sv: SceneView,
    /// Where the picture was drawn last.
    #[cfg(test)]
    pub picture: Option<Rect>,
    pub page: Page,
    pub tab: Tab,
    pub doc: Option<Doc>,
    load: Option<Job<Loaded>>,
    rebuild: Option<Job<Rebuilt>>,
    /// The print that `rebuild` simulates, as it grows: where the job puts it, and what is on the screen.
    growing: Arc<std::sync::Mutex<Option<Live>>>,
    live: Option<Live>,
    /// The finished print, while the picture still grows.
    grown: Option<Rebuilt>,
    export: Option<Job<PathBuf>>,
    /// The printed parts of the project put together.
    pub assembly: assembly::State,
    /// The INSPECT page.
    pub inspect: inspect::State,
    /// The OPTIMIZE page.
    pub optimize: optimize::State,
    /// What the user has to be told before anything else: a title and a text.
    pub notice: Option<[String; 2]>,
    /// The view the scenes were last given.
    pushed_view: Option<View>,
    /// The camera of the view that is not shown: the plate's or the assembly's.
    other_camera: Option<Camera>,
    status: (StatusKind, String, String),
    pub camera: Camera,
    pub light: Light,
    pub setting: Setting,
    pub view: View,
    pub resolution: Resolution,
    /// The print simulation: switch and config.
    pub sim: Sim,
    /// The number being typed in the simulator panel.
    sim_edit: Option<simulator::Edit>,
    /// The SIMULATION page shows the calibration instead of the print.
    pub calibrating: bool,
    /// The steps of the CALIBRATE wizard.
    pub wizard: Wizard,
    custom_r: f32,
    /// The print's rotation about the vertical axis in degrees (−180…180), counter-clockwise seen from above.
    pub rotation_z: f32,
    filaments: Vec<Filament>,
    pub output: OutputSize,
    pub samples: u32,
    pub denoise: bool,
    /// Adaptive sampling: 8 × 8 tiles whose luminance has converged stop tracing.
    pub adaptive: bool,
    png_meta: bool,
    /// Which sections show all their settings, in advanced mode.
    pub adv: [bool; 7],
    library: Library,
    library_path: Option<PathBuf>,
    lib_sel: usize,
    /// The rows chosen with ⌘/Ctrl- or Shift-click; empty means only `lib_sel`.
    lib_marked: BTreeSet<usize>,
    lib_dirty: bool,
    quit: Quit,
    fil_open: Option<usize>,
    hex_edit: Vec<String>,
    lib_hex: String,
    warnings_open: bool,
    fil_diameter: f32,
    is_mac: bool,
    pub headless: bool,
    viewport_px: [u32; 2],
    repaint: Arc<dyn Fn() + Send + Sync>,
    last_scene_setting: Option<Setting>,
    current_path: Option<PathBuf>,
    export_started: Option<std::time::Instant>,
    /// Available scenes (built-ins plus scene folders); folders hot-reload while the app runs.
    pub catalog: Catalog,
    last_scene_check: std::time::Instant,
    /// Available looks (built-ins plus look folders); folders hot-reload while the app runs.
    pub looks: Looks,
    /// The look saved images are developed with (an id in `looks`).
    pub look: String,
    /// Look strength, 0–1.
    pub look_strength: f32,
    /// Keeps the camera settings and the scene for the next print and the next start.
    keeper: Keeper,
    /// The import waiting for its conflicts to be decided in the popup.
    import: Option<filaments::Import>,
    /// The settings of the app itself.
    pub prefs: Store,
    dialogs: Dialogs,
    /// The dialog that would be open if there were a screen.
    asked: Option<Purpose>,
    pub guide: Guide,
    /// The settings window is open.
    pub settings_open: bool,
    settings: settings::State,
    /// The tutorial of this page was asked for.
    pub ask_help: bool,
    /// The question at the first start.
    pub first: Option<welcome::First>,
    welcome: welcome::State,
    /// Where an update of LayerLens stands.
    pub update: update::State,
}

/// The library selection and marks after a click on row `i`. A plain click selects one row and clears the
/// marks; ⌘/Ctrl-click marks or unmarks row `i` and keeps the others; Shift-click marks the range from the
/// selected row to `i`. The selection stays marked, so it is always part of what gets exported.
fn marked_after_click(sel: usize, marked: &BTreeSet<usize>, i: usize, cmd: bool, shift: bool) -> (usize, BTreeSet<usize>) {
    if shift {
        let mut m = BTreeSet::new();
        m.insert(sel);
        m.extend(sel.min(i)..=sel.max(i));
        return (sel, m);
    }
    if cmd {
        let mut m = marked.clone();
        if !m.insert(i) {
            m.remove(&i);
        }
        if !m.is_empty() && !m.contains(&sel) {
            m.insert(sel); // the selection is always part of the export
        }
        return (sel, m);
    }
    (i, BTreeSet::new())
}

fn fmt_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1} M", n as f64 / 1e6)
    } else if n >= 10_000 {
        format!("{:.0} K", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

fn fmt_mb(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb < 10.0 { format!("{mb:.1} MB") } else { format!("{mb:.0} MB") }
}

/// The TDs a slider offers: translucent filaments go up to the end of the meters' scale.
fn td_range(surface: Surface) -> std::ops::RangeInclusive<f32> {
    if surface == Surface::Translucent { 0.1..=100.0 } else { 0.1..=10.0 }
}

/// The TD estimated from a colour, for this kind of filament.
fn td_estimate(color: [u8; 3], surface: Surface) -> f32 {
    if surface == Surface::Translucent { optics::estimate_translucent_td(color) } else { optics::estimate_td(color) }
}

fn color32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn library_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("de", "layerlens", "LayerLens").map(|d| d.config_dir().join("filaments.toml"))
}

/// The simulation config the SIMULATION page edits when `--sim` names no other.
pub fn simulation_path() -> Option<PathBuf> {
    library_path().map(|p| p.with_file_name("simulation.json"))
}

/// Where the settings of the app are kept.
pub fn settings_path() -> Option<PathBuf> {
    library_path().map(|p| p.with_file_name("settings.toml"))
}

/// Where the camera settings and the scene are kept.
pub fn camera_path() -> Option<PathBuf> {
    library_path().map(|p| p.with_file_name("camera.toml"))
}

impl App {
    /// Like [`App::new`], with extra scene folders (`--scenes DIR`) on top of the default search path.
    pub fn with_scenes(ctx: &egui::Context, rs: egui_wgpu::RenderState, headless: bool, scene_dirs: &[PathBuf]) -> App {
        let (catalog, scene_errors) = crate::scenes::load_catalog(scene_dirs);
        let mut app = App::build(ctx, rs, headless);
        app.catalog = catalog;
        app.setting = app.catalog.get("studio").or_else(|| app.catalog.all().first().cloned()).map(Setting::new).unwrap_or_default();
        if let Some(e) = scene_errors.first() {
            app.error("SCENE ERROR", format!("{e}"));
        }
        let (looks, look_errors) = crate::scenes::load_looks(&[]);
        app.looks = looks;
        if let Some(e) = look_errors.first() {
            app.error("LOOK ERROR", format!("{e}"));
        }
        app
    }

    fn build(ctx: &egui::Context, rs: egui_wgpu::RenderState, headless: bool) -> App {
        theme::install(ctx);
        let library_path = if headless { None } else { library_path() };
        let library = library_path.as_deref().and_then(|p| Library::load_merged(p).ok()).unwrap_or_else(Library::builtin);
        let ctx2 = ctx.clone();
        let mut sv = SceneView::new(rs.clone());
        sv.style.overlay_font = Type::Hud.font();
        sv.style.overlay_spacing = Type::Hud.spacing();
        sv.style.background = tok::SUNKEN;
        App {
            rs,
            sv,
            page: Page::Preview,
            tab: Tab::View,
            doc: None,
            load: None,
            rebuild: None,
            growing: Arc::default(),
            live: None,
            grown: None,
            export: None,
            assembly: assembly::State::default(),
            inspect: inspect::State::default(),
            optimize: optimize::State::default(),
            notice: None,
            pushed_view: None,
            #[cfg(test)]
            picture: None,
            other_camera: None,
            status: (StatusKind::Ready, "READY".into(), String::new()),
            camera: Camera::default(),
            light: Light::default(),
            setting: Setting::studio(),
            view: View::default(),
            resolution: Resolution::Standard,
            sim: Sim::default(),
            sim_edit: None,
            calibrating: false,
            wizard: Wizard::default(),
            custom_r: 0.2,
            rotation_z: 0.0,
            filaments: Vec::new(),
            output: OutputSize::S2048,
            samples: 512,
            denoise: true,
            adaptive: true,
            png_meta: true,
            adv: [true; 7],
            lib_hex: library.filaments.first().map(|f| f.hex()).unwrap_or_default(),
            library,
            library_path,
            lib_sel: 0,
            lib_marked: BTreeSet::new(),
            lib_dirty: false,
            quit: Quit::No,
            fil_open: None,
            hex_edit: Vec::new(),
            warnings_open: false,
            fil_diameter: 1.75,
            is_mac: cfg!(target_os = "macos"),
            headless,
            viewport_px: [1280, 720],
            repaint: Arc::new(move || ctx2.request_repaint()),
            last_scene_setting: None,
            current_path: None,
            export_started: None,
            catalog: crate::scenes::builtin(),
            last_scene_check: std::time::Instant::now(),
            looks: Looks::builtin(),
            look: "clean".into(),
            look_strength: 1.0,
            keeper: Keeper::default(),
            import: None,
            prefs: Store::default(),
            dialogs: Dialogs::default(),
            asked: None,
            guide: Guide::default(),
            settings_open: false,
            settings: settings::State::default(),
            ask_help: false,
            first: None,
            welcome: welcome::State::default(),
            update: update::State::default(),
        }
    }

    fn error(&mut self, short: &str, detail: String) {
        log::error!("{short}: {detail}");
        self.status = (StatusKind::Error, short.to_string(), detail);
    }

    // ---------------------------------------------------------------- loading

    /// Opens a file in the background (or synchronously when headless).
    pub fn open(&mut self, path: PathBuf, plate: Option<u32>) {
        self.open_rotated(path, plate, None);
    }

    /// Like [`App::open`]; `rotation_z` (degrees) overrides the rotation a `.lens` file asks for (default 0).
    fn open_rotated(&mut self, path: PathBuf, plate: Option<u32>, rotation_z: Option<f32>) {
        if let Some(j) = &self.load {
            j.cancel.cancel();
        }
        let device = self.rs.device.clone();
        let queue = self.rs.queue.clone();
        let library = self.library.clone();
        let resolution = self.resolution;
        let catalog = self.catalog.clone();
        let kept = self.keeper.kept.clone();
        let sim = self.sim.active();
        // Opening the same file again (another plate, say) keeps what was changed since, and `--sim` goes first.
        let keep_sim = rotation_z.is_some() || self.sim.asked;
        self.current_path = Some(path.clone());
        let fil_d = self.own_diameter();
        let work = move |progress: &dyn gcode::Progress, cancel: &gcode::Cancel| -> Result<Loaded, String> {
            // The motion log is always read, so the simulation can be switched on without opening the file again.
            let opts = gcode::Options { filament_diameter_override: fil_d, motion_log: true, ..Default::default() };
            let l = crate::load::load(&path, plate, &opts, progress, cancel).map_err(|e| e.to_string())?;
            let mut filaments = l.paths.header_filaments(&library);
            let mut setting = catalog.auto(l.paths.model_bounds.size()[2]).map(Setting::new).unwrap_or_default();
            if let Some(b) = &l.paths.header.bed_type {
                setting.options_mut().plate = render::Plate::from_bed_type(b);
            }
            let mut res = resolution;
            if let Some(s) = &l.scene {
                filaments = s.filaments(&filaments);
                setting = s.setting(setting, &catalog);
                res = s.resolution().unwrap_or(res);
            } else if let Some(k) = &kept {
                setting = k.scene.setting(setting, &catalog);
            }
            let rotation_z = lens::normalize_deg(rotation_z.or(l.scene.as_ref().map(|s| s.rotation_z_deg())).unwrap_or(0.0));
            let lens_sim = if keep_sim { None } else { l.scene.as_ref().and_then(LensScene::simulation) };
            let sim = lens_sim.as_ref().map_or(sim, Sim::active);
            let base_paths = Arc::new(l.paths);
            let paths = if rotation_z == 0.0 { base_paths.clone() } else { Arc::new(base_paths.rotated_z(rotation_z.to_radians())) };
            let max_td = filaments.iter().map(|f| f.td_mm).fold(0.5f32, f32::max);
            let bopts = voxel::BuildOptions { core_depth_mm: 3.0 * max_td, ..Default::default() };
            let volume = voxel::build_with(&paths, res, &render::budget(&device), &bopts, progress, cancel).map_err(|e| e.to_string())?;
            let volume = Arc::new(volume);
            // `finish_load` starts the simulation. The slow method shows the print while it grows, from an empty plate;
            // the quick one has the sliced print to look at until it is done.
            let grows = sim.as_ref().is_some_and(|c| c.method == Method::Process);
            progress.report("UPLOADING", 0.0);
            let target = sim::Target { device: &device, queue: &queue, filaments: &filaments, setting: setting.clone() };
            let scene = target.scene(volume.clone(), grows.then(Default::default).as_ref(), cancel)?;
            let is_lens = l.scene.is_some();
            let improvable = layerlens_optimize::Project::read(l.source.clone()).is_ok();
            let time = crate::load::slicer_time(&l.source, l.plate);
            let segments = base_paths.layers.iter().flat_map(|l| &l.segments);
            let features = segments.fold(0u16, |bits, s| bits | 1 << s.feature as u16);
            Ok(Loaded {
                name: l.source_name,
                source: Arc::new(l.source),
                plates: l.plates,
                plate: l.plate,
                base_paths,
                paths,
                rotation_z,
                volume,
                scene,
                grows,
                filaments,
                lens: l.scene,
                lens_path: if is_lens { Some(path.clone()) } else { None },
                setting,
                resolution: res,
                lens_sim,
                features,
                improvable,
                time,
                assembly: l.assembly,
            })
        };
        self.status = (StatusKind::Work, "OPENING".into(), String::new());
        if self.headless {
            self.load = Some(Job::run_now("OPENING", work));
        } else {
            let r = self.repaint.clone();
            self.load = Some(Job::spawn("OPENING", move || r(), work));
        }
    }

    /// The filament diameter, when it is not the file's.
    fn own_diameter(&self) -> Option<f32> {
        ((self.fil_diameter - 1.75).abs() > 1e-3).then_some(self.fil_diameter)
    }

    fn finish_load(&mut self, l: Loaded) {
        self.look_away();
        if let Some(p) = self.current_path.clone().filter(|p| !welcome::is_sample(p)) {
            // The next start may be in another folder.
            self.prefs.prefs.opened(&std::path::absolute(&p).unwrap_or(p));
        }
        // Another plate of the same project keeps the assembly.
        if self.doc.as_ref().is_none_or(|d| *d.source != *l.source) {
            self.assembly.stop();
            self.assembly = assembly::State::default();
            self.other_camera = None;
        }
        self.stop_rebuild(); // it belongs to the print before
        let mut view = View::default();
        view.set_hidden(Feature::WipeTower, true);
        view.set_hidden(Feature::SkirtBrim, true);
        let scene_setting = l.setting.clone();
        self.setting = l.setting;
        self.resolution = l.resolution;
        self.rotation_z = l.rotation_z;
        if let Resolution::Custom(r) = l.resolution {
            self.custom_r = r;
        }
        self.filaments = l.filaments;
        self.hex_edit = self.filaments.iter().map(|f| f.hex()).collect();
        self.camera = Camera::hero_for(&self.setting.def);
        self.light = Light::default();
        if let Some(s) = &l.lens {
            view = s.view();
            self.apply_look(s);
        } else if let Some(k) = self.keeper.kept.clone() {
            self.apply_kept(&k);
        }
        self.view = view;
        self.pushed_view = None;
        l.scene.set_view(view);
        self.last_scene_setting = Some(scene_setting);
        let warn = l.paths.report.warnings.len();
        let ready = match &l.volume.downgrade {
            Some(msg) => (StatusKind::Error, "LESS DETAIL".to_string(), msg.clone()),
            None if warn > 0 => (StatusKind::Ready, "READY".to_string(), String::new()),
            None => (StatusKind::Ready, "READY".to_string(), String::new()),
        };
        self.status = ready;
        self.doc = Some(Doc {
            name: l.name,
            source: l.source,
            plates: l.plates,
            plate: l.plate,
            base_paths: l.base_paths,
            paths: l.paths,
            rotation_z: l.rotation_z,
            volume: l.volume,
            scene: l.scene,
            inspection: None,
            lens_path: l.lens_path,
            assembly: l.assembly,
            features: l.features,
            improvable: l.improvable,
            time: l.time,
        });
        self.push_setting(); // the scene was changed while the file loaded
        self.keeper.paused = l.lens.is_some();
        self.keeper.start_from(self.camera_settings());
        self.sv.restart();
        if let Some(sim) = l.lens_sim {
            self.sim = sim;
            self.sim_edit = None;
        }
        // Also when the simulation was switched off while the file loaded: then the plate is still empty.
        if self.sim.active().is_some() || l.grows {
            self.rebuild_volume();
        }
        if let Some(s) = &l.lens {
            self.assembly.shown = s.source.assembly == Some(true) && self.doc.as_ref().is_some_and(|d| d.assembly.is_some());
        }
        self.refresh_assembly();
    }

    /// Applies the camera, light, image and look a scene file or the kept settings ask for.
    fn apply_look(&mut self, s: &LensScene) {
        self.camera = s.camera(self.camera);
        self.light = s.light();
        if let (Some(w), Some(h)) = (s.output.width, s.output.height) {
            self.output = match (w, h) {
                (1080, 1080) => OutputSize::S1080,
                (2048, 2048) => OutputSize::S2048,
                (4096, 4096) => OutputSize::S4096,
                _ => OutputSize::View,
            };
        }
        if let Some(sp) = s.output.samples {
            self.samples = sp.clamp(64, 2048);
        }
        if let Some(d) = s.output.denoise {
            self.denoise = d;
        }
        if let Some(a) = s.output.adaptive {
            self.adaptive = a;
        }
        if let Some((id, strength)) = s.look() {
            match self.looks.get(&id) {
                Some(def) => {
                    self.look = def.id.clone();
                    self.look_strength = strength;
                }
                None => log::warn!("the scene file asks for look {id:?}, which isn't installed; keeping {}", self.look),
            }
        }
    }

    /// Shows the kept camera settings and scene.
    fn apply_kept(&mut self, k: &Kept) {
        self.setting = k.scene.setting(self.setting.clone(), &self.catalog);
        self.apply_look(&k.scene);
        self.png_meta = k.png_metadata.unwrap_or(self.png_meta);
    }

    /// The camera settings and the scene as they are now, without what belongs to the print: its plate and the picked
    /// focus point.
    fn camera_settings(&self) -> Kept {
        // The size of the view is the window's, so it is written as 0.
        let [w, h] = if self.output == OutputSize::View { [0, 0] } else { self.output_size() };
        Kept {
            png_metadata: Some(self.png_meta),
            fast_preview: None,
            scene: LensScene {
                setting: lens::LensSetting { focus: None, plate: None, ..lens::LensSetting::of(&self.setting) },
                camera: lens::LensCamera::of(&self.home_camera()),
                light: lens::LensLight::of(&self.light),
                output: lens::LensOutput {
                    width: Some(w),
                    height: Some(h),
                    samples: Some(self.samples),
                    denoise: Some(self.denoise),
                    adaptive: Some(self.adaptive),
                    look: Some(self.look.clone()),
                    look_strength: Some(self.look_strength),
                },
                ..Default::default()
            },
        }
    }

    /// Keeps the settings of the app in `file`, and takes over the ones it has. At the first start it asks how to work.
    pub fn keep_prefs(&mut self, file: PathBuf) {
        self.prefs = Store::open(file);
        self.resolution = self.prefs.prefs.resolution();
        if let Resolution::Custom(r) = self.resolution {
            self.custom_r = r;
        }
        if !self.prefs.prefs.welcomed {
            self.first = Some(welcome::First::new(&self.prefs.prefs, self.sim.config.printer.kinematics));
        }
    }

    /// Every setting is shown, not only the usual ones.
    pub fn advanced(&self) -> bool {
        self.prefs.prefs.advanced
    }

    /// Keeps the camera settings and the scene in `file`, and shows the ones it has.
    pub fn keep_camera(&mut self, file: PathBuf) {
        self.keeper = Keeper::open(file);
        if let Some(k) = self.keeper.kept.clone() {
            // Older versions had a switch for it.
            self.prefs.adopt_fast_preview(k.fast_preview);
            self.apply_kept(&k);
        }
        self.keeper.start_from(self.camera_settings());
    }

    /// The end of the program: everything is kept, and nothing works on any more.
    pub fn close(&mut self) {
        self.save_settings();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        if let Some(j) = &self.export {
            j.stop(until);
        }
        if let Some(j) = &self.load {
            j.stop(until);
        }
        if let Some(j) = &self.rebuild {
            j.stop(until);
        }
        if let Some(j) = &self.assembly.job {
            j.stop(until);
        }
        if let Some(j) = &self.optimize.job {
            j.stop(until);
        }
        self.update.stop(until);
    }

    /// Writes the kept camera settings and the settings of the app if they changed.
    pub fn save_settings(&mut self) {
        if let Err(e) = self.prefs.save() {
            self.error("ERROR", format!("Couldn't save the settings: {e}."));
        }
        self.save_camera();
    }

    /// Writes the kept camera settings if they changed.
    pub fn save_camera(&mut self) {
        if let Err(e) = self.keeper.save() {
            self.error("ERROR", format!("Couldn't save the camera settings: {e}."));
        }
    }

    /// Rotates the loaded print about the vertical (z) axis to `deg` degrees (absolute, counter-clockwise seen
    /// from above) and rebuilds the volume.
    pub fn set_model_rotation(&mut self, deg: f32) {
        self.rotation_z = lens::normalize_deg(deg);
        let built = self.doc.as_ref().map(|d| d.rotation_z);
        if built.is_some() && (built != Some(self.rotation_z) || self.rebuild.is_some()) {
            self.rebuild_volume();
        }
    }

    /// Rotates the loaded print about the vertical (z) axis by `delta_deg` degrees.
    pub fn rotate_model_by(&mut self, delta_deg: f32) {
        self.set_model_rotation(self.rotation_z + delta_deg);
    }

    /// What is shown: the plate, or the assembly as far as it is built.
    pub fn shown_scene(&self) -> Option<&Scene> {
        if self.assembly.shown { self.assembly.scene.as_ref() } else { self.doc.as_ref().map(|d| &d.scene) }
    }

    /// Switches between the sliced plates and the assembly, which is built when it is needed for the first time.
    pub fn show_assembly(&mut self, on: bool) {
        if on == self.assembly.shown || on && self.doc.as_ref().is_none_or(|d| d.assembly.is_none()) {
            return;
        }
        self.look_away();
        self.assembly.shown = on;
        let camera = self.other_camera.replace(self.camera);
        self.camera = camera.unwrap_or_else(|| Camera::hero_for(&self.setting.def));
        // A picked point belongs to the view it was picked in.
        self.setting.options_mut().lens.focus = None;
        self.last_scene_setting = None;
        self.push_setting();
        self.refresh_assembly();
    }

    /// Builds the assembly again if the simulation has changed since: now when it is shown, else when it is next.
    fn refresh_assembly(&mut self) {
        let key: assembly::Key = (self.sim.active(), self.own_diameter());
        if self.assembly.key.as_ref() == Some(&key) {
            return;
        }
        self.assembly.stop();
        let Some(doc) = self.doc.as_ref().filter(|_| self.assembly.shown) else { return };
        let Some(plan) = doc.assembly.clone() else { return };
        let req = assembly::Request {
            device: self.rs.device.clone(),
            queue: self.rs.queue.clone(),
            source: doc.source.clone(),
            plan,
            filament_diameter: key.1,
            sim: key.0,
            filaments: self.filaments.clone(),
            setting: self.setting.clone(),
        };
        self.assembly.start(req, self.headless, self.repaint.clone());
    }

    /// Stops the running rebuild, and what it still shows goes nowhere.
    fn stop_rebuild(&mut self) {
        if let Some(j) = self.rebuild.take() {
            j.cancel.cancel();
        }
        self.growing = Arc::default();
        (self.live, self.grown) = (None, None);
    }

    /// Builds the shown print again with the current resolution, rotation and simulation.
    fn rebuild_volume(&mut self) {
        self.stop_rebuild();
        self.look_away();
        self.refresh_assembly();
        if let Some(doc) = &mut self.doc {
            doc.inspection = None; // it belongs to the print before
        }
        let Some(doc) = &self.doc else { return };
        let device = self.rs.device.clone();
        let queue = self.rs.queue.clone();
        let base_paths = doc.base_paths.clone();
        let rotation_z = self.rotation_z;
        let res = self.resolution;
        let filaments = self.filaments.clone();
        let setting = self.setting.clone();
        let view = self.shown_view();
        let sim = self.sim.active();
        let (growing, repaint, live) = (self.growing.clone(), self.repaint.clone(), !self.headless);
        // A changed simulation alone leaves the volume as it is.
        let same = doc.rotation_z == rotation_z && doc.volume.resolution == res;
        let kept = same.then(|| (doc.paths.clone(), doc.volume.clone()));
        let label = if same { "SIMULATING" } else { "VOXELISING" };
        let work = move |progress: &dyn gcode::Progress, cancel: &gcode::Cancel| {
            let (paths, v) = match kept {
                Some(kept) => kept,
                None => {
                    let paths = if rotation_z == 0.0 { base_paths.clone() } else { Arc::new(base_paths.rotated_z(rotation_z.to_radians())) };
                    let max_td = filaments.iter().map(|f| f.td_mm).fold(0.5f32, f32::max);
                    let bopts = voxel::BuildOptions { core_depth_mm: 3.0 * max_td, ..Default::default() };
                    let v = voxel::build_with(&paths, res, &render::budget(&device), &bopts, progress, cancel).map_err(|e| e.to_string())?;
                    (paths, Arc::new(v))
                }
            };
            let target = || sim::Target { device: &device, queue: &queue, filaments: &filaments, setting: setting.clone() };
            let mut print = match &sim {
                Some(c) if live && c.method == Method::Process => {
                    let empty = target().scene(v.clone(), Some(&Default::default()), cancel)?;
                    empty.set_view(view);
                    let [cx, cy, _] = base_paths.model_bounds.center();
                    let turn = ([cx, cy], rotation_z.to_radians());
                    let (live, feed) = Live::new(&device, &queue, &empty, base_paths.layers.len(), turn).unzip();
                    if let Ok(mut slot) = growing.lock() {
                        *slot = live;
                    }
                    repaint();
                    let mut feed = feed; // dropped with this block: then the print is done
                    let mut show = |laying: Laying| feed.iter_mut().for_each(|f| sim::feed(f, &laying));
                    Some(sim::print_live(&base_paths, c, rotation_z, progress, cancel, &mut show)?)
                }
                Some(c) => Some(sim::print(&base_paths, c, rotation_z, progress, cancel)?),
                None => None,
            };
            let found = match &mut print {
                Some(print) => Some(Arc::new(inspect::look_over(print, &layerlens_beads::nominal(&paths), progress, cancel)?)),
                None => None,
            };
            let scene = match &found {
                Some(found) => target().inspected(v.clone(), found),
                None => target().scene(v.clone(), None, cancel)?,
            };
            scene.set_view(view);
            Ok((paths, rotation_z, v, scene, found))
        };
        self.status = (StatusKind::Work, label.into(), String::new());
        if self.headless {
            self.rebuild = Some(Job::run_now(label, work));
        } else {
            let r = self.repaint.clone();
            self.rebuild = Some(Job::spawn(label, move || r(), work));
        }
    }

    /// Lets the print that is being simulated grow on the screen. Gives whether it still does.
    fn show_growing(&mut self) -> bool {
        if let Some(live) = self.growing.lock().ok().and_then(|mut s| s.take()) {
            self.bring_up_to_date(live.scene());
            if let Some(doc) = &mut self.doc {
                doc.scene = live.scene().clone();
            }
            self.live = Some(live);
        }
        let Some(live) = &mut self.live else { return false };
        let tick = live.tick(&self.rs.queue);
        if tick.moved {
            let scene = live.scene().clone();
            self.bring_up_to_date(&scene);
            if let Some(doc) = &mut self.doc {
                doc.scene = scene;
            }
        }
        if !tick.done {
            (self.repaint)();
        }
        !tick.done
    }

    /// Gives a scene from a job what was changed since the job began.
    fn bring_up_to_date(&self, scene: &Scene) {
        scene.set_filaments(&self.rs.queue, &self.filaments);
        scene.set_view(self.shown_view());
        let setting = self.shown_setting();
        if scene.setting() != setting {
            scene.set_setting(&self.rs.device, &self.rs.queue, setting);
        }
    }

    /// Takes over what the assembly's job has so far, and its end.
    fn poll_assembly(&mut self) {
        // Asked before the picture is taken, so the last one is not missed.
        let end = self.assembly.job.as_ref().and_then(|j| j.take());
        if let Some(scene) = self.assembly.take_live() {
            self.bring_up_to_date(&scene);
            self.assembly.scene = Some(scene);
        }
        let Some(end) = end else { return };
        self.assembly.job = None;
        match end {
            Ok(built) => {
                self.assembly.used = Some(built.used);
                self.assembly.inspection = Some(Arc::new(built.inspection));
                self.status = (StatusKind::Ready, "READY".into(), String::new());
                if !built.missing.is_empty() {
                    self.status.2 = format!("Not on a sliced plate, so not in the assembly: {}.", built.missing.join(", "));
                }
            }
            Err(e) if e == "cancelled" => {}
            Err(e) => {
                self.show_assembly(false);
                self.assembly.stop();
                self.error("ERROR", format!("Couldn't build the assembly: {e}."));
            }
        }
    }

    fn poll_jobs(&mut self) {
        if let Some((purpose, files)) = self.dialogs.take() {
            self.answer_dialog(purpose, files);
        }
        if let Some(r) = self.load.as_ref().and_then(|j| j.take()) {
            self.load = None;
            match r {
                Ok(l) => self.finish_load(l),
                Err(e) if e == "cancelled" => {}
                Err(e) => {
                    if let Some(p) = self.current_path.take_if(|p| !p.exists()) {
                        self.prefs.prefs.forget(&p);
                    }
                    self.tell("THIS FILE CAN'T BE OPENED", format!("Couldn't open the file: {e}."));
                }
            }
        }
        let grows = self.show_growing();
        self.poll_assembly();
        let mut done = self.rebuild.as_ref().and_then(|j| j.take());
        if done.is_some() {
            self.rebuild = None;
        }
        // The picture grows to its end before the finished print takes its place.
        if grows && let Some(Ok(r)) = done {
            self.grown = Some(r);
            done = None;
        } else if !grows && let Some(r) = self.grown.take() {
            done = Some(Ok(r));
        }
        if let Some(r) = done {
            let grew = self.live.take().is_some();
            match r {
                Ok((paths, rotation_z, v, scene, found)) => {
                    if grew {
                        // Stress bends the finished print a little: it moves there softly.
                        self.sv.blend();
                    }
                    self.bring_up_to_date(&scene);
                    self.pushed_view = None;
                    self.last_scene_setting = None;
                    if let Some(doc) = &mut self.doc {
                        doc.paths = paths;
                        doc.rotation_z = rotation_z;
                        doc.volume = v.clone();
                        doc.scene = scene;
                        doc.inspection = found;
                        self.status = match &v.downgrade {
                            Some(msg) => (StatusKind::Error, "LESS DETAIL".into(), msg.clone()),
                            None => (StatusKind::Ready, "READY".into(), String::new()),
                        };
                        self.resolution = v.resolution;
                    }
                }
                Err(e) if e == "cancelled" => {}
                Err(e) => self.error("ERROR", format!("Couldn't build the print: {e}.")),
            }
        }
        if let Some(r) = self.export.as_ref().and_then(|j| j.take()) {
            self.export = None;
            self.export_started = None;
            match r {
                Ok(p) => self.status = (StatusKind::Ready, "SAVED".into(), p.display().to_string()),
                Err(e) if e == "cancelled" => self.status = (StatusKind::Ready, "RENDER CANCELLED".into(), "Nothing was saved.".into()),
                Err(e) => self.error("ERROR", format!("Couldn't save the image: {e}.")),
            }
        }
        self.poll_optimize();
        let running = [
            self.optimize.job.as_ref().map(|j| j.progress()),
            self.assembly.job.as_ref().map(|j| j.progress()),
            self.load.as_ref().map(|j| j.progress()),
            // In the assembly its own progress counts.
            self.rebuild.as_ref().filter(|_| !self.assembly.shown || self.assembly.job.is_none()).map(|j| j.progress()),
            self.export.as_ref().map(|j| j.progress()),
        ];
        for j in running.into_iter().flatten() {
            self.status = (StatusKind::Work, format!("{} {:.0}%", j.0, j.1 * 100.0), String::new());
        }
    }

    // ---------------------------------------------------------------- actions

    /// Opens a file dialog; [`App::answer_dialog`] goes on when it is answered.
    fn ask(&mut self, purpose: Purpose, kind: Kind, filter: (&'static str, &'static [&'static str]), name: Option<String>) {
        if self.headless {
            self.asked = Some(purpose);
            return;
        }
        let mut filters = vec![filter];
        if purpose == Purpose::Open {
            filters.push(("All files", &["*"]));
        }
        self.dialogs.ask(Ask { purpose, kind, filters, name }, self.repaint.clone());
    }

    /// Chooses a file where there is no dialog: for the scripts.
    pub fn answer(&mut self, path: PathBuf) -> Result<(), String> {
        let purpose = self.asked.take().ok_or("no file dialog was asked for")?;
        self.answer_dialog(purpose, vec![path]);
        Ok(())
    }

    /// Goes on with the files chosen in a dialog.
    fn answer_dialog(&mut self, purpose: Purpose, files: Vec<PathBuf>) {
        let Some(path) = files.first().cloned() else { return };
        match purpose {
            Purpose::Open => self.open(path, None),
            Purpose::SaveImage => self.start_export(path),
            Purpose::SaveScene => self.write_scene(path),
            Purpose::Import => self.import_filaments(&files),
            Purpose::Export => self.write_filaments(self.chosen_filaments(), &path),
            Purpose::ExportAll => self.write_filaments(self.library.filaments.clone(), &path),
            Purpose::Project => self.read_project(&path),
            Purpose::SaveProject => self.write_project(path),
        }
    }

    fn open_dialog(&mut self) {
        self.ask(Purpose::Open, Kind::Open, ("G-code", &["gcode", "3mf", "lens"]), None);
    }

    fn output_size(&self) -> [u32; 2] {
        match self.output {
            OutputSize::S1080 => [1080, 1080],
            OutputSize::S2048 => [2048, 2048],
            OutputSize::S4096 => [4096, 4096],
            OutputSize::View => {
                let [w, h] = self.viewport_px;
                let s = (4096.0 / w.max(h) as f32).min(1.0);
                [((w as f32 * s) as u32).max(16), ((h as f32 * s) as u32).max(16)]
            }
        }
    }

    /// The look saved images are developed with.
    fn develop(&self) -> render::Develop {
        self.looks.get(&self.look).map(|d| render::Develop::new(&d, self.look_strength, 0)).unwrap_or_default()
    }

    fn save_image(&mut self) {
        let Some(doc) = &self.doc else { return };
        if self.export.is_some() {
            return;
        }
        let stem = doc.name.trim_end_matches(".gcode.3mf").trim_end_matches(".gcode").trim_end_matches(".lens");
        let stem = format!("{stem}{}", if self.assembly.shown { "-assembly" } else { "" });
        self.ask(Purpose::SaveImage, Kind::Save, ("PNG", &["png"]), Some(format!("{stem}.png")));
    }

    /// Renders the still image to `path` in the background (progress and cancel in the UI).
    pub fn start_export(&mut self, path: PathBuf) {
        if self.live.is_some() && !self.assembly.shown {
            self.error("NOT YET", "The print is still growing; save the image when it is done.".into());
            return;
        }
        let Some(shown) = self.shown_scene() else { return };
        if self.export.is_some() {
            return;
        }
        let (device, queue, scene) = (self.rs.device.clone(), self.rs.queue.clone(), shown.clone());
        let (camera, light, size) = (self.camera, self.lamp().unwrap_or(self.light), self.output_size());
        let opts = render::Still { samples: self.samples, denoise: self.denoise, adaptive: self.adaptive };
        let develop = self.develop();
        let meta = self.png_meta;
        let r = self.repaint.clone();
        self.export_started = Some(std::time::Instant::now());
        self.export = Some(Job::spawn(
            "SAVING IMAGE",
            move || r(),
            move |progress, cancel| {
                let mut img = render::still_developed(&device, &queue, &scene, &camera, &light, size, opts, &develop, progress, cancel)
                    .map_err(|e| e.to_string())?;
                if !meta {
                    img.metadata.clear();
                }
                img.save_png(&path).map_err(|e| e.to_string())?;
                Ok(path)
            },
        ));
    }

    fn cancel_export(&mut self) {
        if let Some(j) = &self.export {
            j.cancel.cancel();
            self.status = (StatusKind::Work, "CANCELLING".into(), String::new());
        }
    }

    /// (fraction, "42% · 1:12 LEFT") of the running export.
    pub fn export_progress(&self) -> Option<(f32, String)> {
        let j = self.export.as_ref()?;
        let (_, f) = j.progress();
        let mut text = format!("{:.0}%", f * 100.0);
        if let Some(t0) = self.export_started
            && f > 0.02
        {
            let el = t0.elapsed().as_secs_f32();
            let left = (el / f * (1.0 - f)).max(0.0) as u32;
            text.push_str(&format!(" · {}:{:02} LEFT", left / 60, left % 60));
        }
        Some((f, text))
    }

    fn capture(&self) -> Option<LensScene> {
        let doc = self.doc.as_ref()?;
        let size = self.output_size();
        Some(LensScene::capture(&lens::CaptureState {
            source_name: &doc.name,
            assembly: self.assembly.shown,
            plate: doc.plate,
            filaments: &self.filaments,
            resolution: self.resolution,
            rotation_z_deg: self.rotation_z,
            view: self.view,
            setting: self.setting.clone(),
            camera: self.home_camera(),
            light: self.light,
            output: size,
            samples: self.samples,
            denoise: self.denoise,
            adaptive: self.adaptive,
            sim: &self.sim,
            look: &self.look,
            look_strength: self.look_strength,
        }))
    }

    fn save_scene(&mut self, save_as: bool) {
        let Some(doc) = &self.doc else { return };
        if let (Some(p), false) = (&doc.lens_path, save_as) {
            return self.write_scene(p.clone());
        }
        let stem = doc.name.trim_end_matches(".gcode.3mf").trim_end_matches(".gcode").trim_end_matches(".lens");
        let name = format!("{stem}.lens");
        self.ask(Purpose::SaveScene, Kind::Save, ("LayerLens scene", &["lens"]), Some(name));
    }

    fn write_scene(&mut self, path: PathBuf) {
        let Some(scene) = self.capture() else { return };
        let Some(doc) = &self.doc else { return };
        match lens::save(&path, &scene, &doc.source) {
            Ok(()) => {
                if let Some(d) = &mut self.doc {
                    d.lens_path = Some(path.clone());
                }
                self.status = (StatusKind::Ready, "SAVED".into(), path.display().to_string());
            }
            Err(e) => self.error("ERROR", format!("Couldn't save the scene: {e}.")),
        }
    }

    fn push_filaments(&mut self) {
        if let Some(doc) = &self.doc {
            doc.scene.set_filaments(&self.rs.queue, &self.filaments);
        }
        if let Some(scene) = &self.assembly.scene {
            scene.set_filaments(&self.rs.queue, &self.filaments);
        }
    }

    fn push_setting(&mut self) {
        let setting = self.shown_setting();
        if let Some(doc) = &self.doc
            && self.last_scene_setting.as_ref() != Some(&setting)
        {
            for scene in std::iter::once(&doc.scene).chain(&self.assembly.scene) {
                scene.set_setting(&self.rs.device, &self.rs.queue, setting.clone());
            }
            self.last_scene_setting = Some(setting);
            match doc.scene.setting_error() {
                Some(e) => self.error("SCENE ERROR", format!("{e}. Showing a fallback until it is fixed.")),
                None if self.status.1 == "SCENE ERROR" => self.status = (StatusKind::Ready, "READY".into(), String::new()),
                None => {}
            }
        }
    }

    fn push_view(&mut self) {
        let view = self.shown_view();
        if let Some(doc) = &self.doc {
            doc.scene.set_view(view);
        }
        if let Some(scene) = &self.assembly.scene {
            scene.set_view(view);
        }
        self.pushed_view = Some(view);
    }

    // ---------------------------------------------------------------- inspection

    /// What is wrong with what is shown.
    pub fn inspection(&self) -> Option<Arc<Inspection>> {
        if self.assembly.shown { self.assembly.inspection.clone() } else { self.doc.as_ref()?.inspection.clone() }
    }

    /// The view with what the INSPECT page adds.
    fn shown_view(&self) -> View {
        match self.inspection().filter(|_| self.page == Page::Check) {
            Some(found) => self.inspect.view(self.view, &found.report),
            None => self.view,
        }
    }

    /// The setting, but all in focus and without a wide lens while the print is inspected.
    fn shown_setting(&self) -> Setting {
        let mut setting = self.setting.clone();
        if self.page == Page::Check {
            let lens = &mut setting.options_mut().lens;
            (lens.dof, lens.model) = (false, Default::default());
        }
        setting
    }

    /// A close look brings its own light, from beside the camera; the user's stays as it is.
    fn lamp(&self) -> Option<Light> {
        let close = self.page == Page::Check && self.inspect.selected.is_some();
        close.then(|| Light { azimuth_deg: self.camera.yaw.to_degrees() - 55.0, elevation_deg: 35.0 }.clamped())
    }

    /// The camera of the whole print, also while a spot of it is looked at.
    fn home_camera(&self) -> Camera {
        self.inspect.home.unwrap_or(self.camera)
    }

    /// Back from a spot to the whole print.
    fn look_away(&mut self) {
        self.inspect.select(None, &Default::default(), &mut self.camera);
    }

    /// Shows an entry of the inspection, or the whole print.
    pub fn look_at(&mut self, item: Option<inspect::Item>) {
        let Some(found) = self.inspection() else { return self.look_away() };
        self.inspect.select(item, &found.report, &mut self.camera);
    }

    /// Goes through the list of the inspection.
    pub fn look_further(&mut self, by: isize) {
        if let Some(found) = self.inspection() {
            self.inspect.step(by, &found.report, &mut self.camera);
        }
    }

    fn inspect_keys(&mut self, ctx: &egui::Context) {
        let pressed = |k: egui::Key| ctx.input(|i| i.key_pressed(k));
        if pressed(egui::Key::N) {
            self.look_further(1);
        }
        if pressed(egui::Key::P) {
            self.look_further(-1);
        }
        if pressed(egui::Key::X) && self.inspect.selected.is_some() {
            self.inspect.cut = !self.inspect.cut;
        }
        if pressed(egui::Key::Escape) && self.export.is_none() {
            self.look_away();
        }
    }

    /// The rings over the picture, and the measures of the line under the pointer.
    fn inspect_view(&mut self, ui: &mut Ui, rect: Rect, scene: &Scene, response: &egui::Response) {
        let Some(found) = self.inspection() else { return };
        let Some(view) = self.sv.viewport() else { return };
        let Some(frame) = view.last_frame() else { return };
        let click = response.clicked().then(|| response.interact_pointer_pos()).flatten();
        let ppp = ui.ctx().pixels_per_point();
        let ray = response
            .hover_pos()
            .filter(|_| !response.dragged() && ui.input(|i| i.pointer.is_still()))
            .and_then(|p| view.ray(scene, [(p.x - rect.min.x) * ppp, (p.y - rect.min.y) * ppp]));
        if let Some(item) = inspect::overlay(ui, rect, &frame, &self.inspect, &found, click) {
            self.look_at(Some(item));
        }
        if let Some(lines) = ray.and_then(|(o, d)| inspect::measures(&found, o, d, self.view.hidden_features)) {
            response.clone().on_hover_ui_at_pointer(|ui| {
                lines.iter().for_each(|l| _ = theme::label(ui, l, Type::Hud, tok::INK));
            });
        }
    }

    /// Hot reload: about once a second, reload scene folders whose files changed and apply them if current.
    fn reload_scenes(&mut self, ctx: &egui::Context) {
        if self.headless || self.last_scene_check.elapsed() < std::time::Duration::from_secs(1) {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
            return;
        }
        self.last_scene_check = std::time::Instant::now();
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        self.save_settings();
        self.reload_sim();
        let (changed_looks, look_errors) = self.looks.reload_changed();
        if let Some(e) = look_errors.first() {
            self.error("LOOK ERROR", format!("{e}. Keeping the last version that loaded."));
        } else if changed_looks.iter().any(|id| id.eq_ignore_ascii_case(&self.look)) {
            self.status = (StatusKind::Ready, "LOOK RELOADED".into(), self.look.clone());
        }
        let (changed, errors) = self.catalog.reload_changed();
        if let Some(e) = errors.first() {
            self.error("SCENE ERROR", format!("{e}. Keeping the last version that loaded."));
        }
        if changed.iter().any(|id| id == self.setting.id())
            && let Some(def) = self.catalog.get(self.setting.id())
        {
            // Keep the user's options; take the new definition.
            self.setting = Setting { def, options: self.setting.options };
            self.push_setting();
            if self.doc.as_ref().is_some_and(|d| d.scene.setting_error().is_none()) {
                self.status = (StatusKind::Ready, "SCENE RELOADED".into(), self.setting.id().to_string());
            }
        }
    }

    /// Hot reload of the simulation config: a changed file rebuilds the print.
    fn reload_sim(&mut self) {
        match self.sim.reload_changed() {
            None => {}
            Some(Err(e)) => self.error("SIM ERROR", format!("{e}. Keeping the last config that loaded.")),
            Some(Ok(warnings)) => {
                for w in &warnings {
                    log::warn!("simulation config: {w}");
                }
                self.status = (StatusKind::Ready, "SIM RELOADED".into(), warnings.join(" "));
                if self.sim.on {
                    self.rebuild_volume();
                }
            }
        }
    }

    /// Shows the print as it would be printed, or as sliced.
    pub fn simulate(&mut self, on: bool) {
        self.sim.switch(on);
        self.sim_changed(true);
    }

    /// What is being made for the picture: the stage and how far it is.
    fn building(&self) -> Option<(String, f32)> {
        let assembly = self.assembly.job.as_ref().filter(|_| self.assembly.shown);
        let j = self.load.as_ref().map(|j| j.progress()).or_else(|| assembly.map(|j| j.progress()));
        j.or_else(|| self.rebuild.as_ref().map(|j| j.progress())).map(|(stage, f)| (stage.to_string(), f))
    }

    /// Builds the print finer or coarser, and keeps that for the next start.
    pub fn set_detail(&mut self, r: Resolution) {
        self.prefs.prefs.set_resolution(r);
        if r != self.resolution {
            self.resolution = r;
            self.rebuild_volume();
        }
    }

    /// Notes where an element is, for the tutorials: the part of it that can be seen.
    fn mark(&mut self, ui: &Ui, spot: Spot, rect: Rect) {
        self.guide.mark(spot, rect.intersect(ui.clip_rect()));
    }

    /// The left column of a page.
    fn column(&mut self, ui: &mut Ui, id: &str, add: impl FnOnce(&mut App, &mut Ui)) {
        egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
            Frame::NONE.inner_margin(egui::Margin::symmetric(m::MARGIN as i8, 0)).show(ui, |ui| {
                ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                add(self, ui);
                ui.add_space(24.0);
            });
        });
    }

    /// The end of a column: more settings, or fewer. `tuned`: something that simple mode hides was changed.
    fn mode_switch(&mut self, ui: &mut Ui, tuned: bool) {
        let advanced = self.advanced();
        if App::mode_button(ui, advanced, tuned) {
            self.prefs.prefs.advanced = !advanced;
        }
    }

    /// The button of [`App::mode_switch`]. True when it was clicked.
    fn mode_button(ui: &mut Ui, advanced: bool, tuned: bool) -> bool {
        let button = ui.horizontal(|ui| {
            if tuned && !advanced {
                let (dot, _) = ui.allocate_exact_size(Vec2::new(8.0, m::CONTROL_H - 6.0), Sense::hover());
                ui.painter().rect_filled(Rect::from_center_size(dot.center(), Vec2::splat(5.0)), 0.0, tok::ACCENT);
            }
            let r = theme::text_button(ui, if advanced { "FEWER OPTIONS" } else { "MORE OPTIONS" });
            let hint = if tuned && !advanced { "Some hidden options were changed" } else { "Switch between the simple and the advanced mode" };
            r.on_hover_text(hint).clicked()
        });
        button.inner
    }

    /// Saves the changed simulation config and shows the print with it.
    fn sim_changed(&mut self, was_on: bool) {
        self.sim.save();
        if was_on || self.sim.is_on() {
            self.rebuild_volume();
        }
    }

    fn set_scene(&mut self, def: std::sync::Arc<SettingDef>) {
        if self.setting.id() != def.id {
            self.setting = self.setting.with_def(def);
            self.camera = Camera::hero_for(&self.setting.def);
            self.push_setting();
        }
    }

    /// Writes the library to the user's file; a failure is shown and returned.
    fn save_library(&mut self) -> Result<(), String> {
        let saved = match &self.library_path {
            Some(p) => self.library.save(p).map(|()| p.display().to_string()).map_err(|e| e.to_string()),
            None => Err("there is no settings folder to keep it in".into()),
        };
        match saved {
            Ok(path) => {
                self.lib_dirty = false;
                self.status = (StatusKind::Ready, "LIBRARY SAVED".into(), path);
                Ok(())
            }
            Err(e) => {
                let said = format!("Couldn't save the filament library: {e}.");
                self.error("ERROR", said.clone());
                Err(said)
            }
        }
    }

    // ---------------------------------------------------------------- quitting

    /// Stops a close of the window while the library has unsaved changes, and asks. Our own close button, the
    /// system's and the window manager's all arrive here. Call it from `eframe::App::logic`, which also runs
    /// while the window is hidden.
    pub fn guard_close(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        // Half a new program must not be left behind.
        if self.update.installing() {
            self.update.close_after = true;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return;
        }
        if !self.lib_dirty || self.quit == Quit::Yes {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if self.quit == Quit::No {
            self.ask_quit();
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    /// Puts the question about the unsaved library on screen.
    pub fn ask_quit(&mut self) {
        self.quit = Quit::Asking(None);
    }

    fn answer_quit(&mut self, ctx: &egui::Context, answer: Answer) {
        self.quit = match answer {
            Answer::Cancel => {
                self.keep_running();
                Quit::No
            }
            Answer::Discard => Quit::Yes,
            Answer::Save => match self.save_library() {
                Ok(()) => Quit::Yes,
                Err(e) => Quit::Asking(Some(e)),
            },
        };
        if self.quit == Quit::Yes {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// The filaments to export: the marked rows, or the selected one when nothing is marked.
    fn chosen_filaments(&self) -> Vec<Filament> {
        let marked = &self.lib_marked;
        self.library
            .filaments
            .iter()
            .enumerate()
            .filter(|(i, _)| if marked.is_empty() { *i == self.lib_sel } else { marked.contains(i) })
            .map(|(_, f)| f.clone())
            .collect()
    }

    /// Exports the chosen filaments to a TOML file, the same format as the library file.
    fn export_library(&mut self) {
        let chosen = self.chosen_filaments();
        let name = match chosen.as_slice() {
            [f] if !f.name.trim().is_empty() => f.name.trim().replace(['/', '\\', ':'], "-"),
            _ => "filaments".into(),
        };
        self.ask(Purpose::Export, Kind::Save, ("Filaments", &["toml"]), Some(format!("{name}.toml")));
    }

    fn write_filaments(&mut self, filaments: Vec<Filament>, path: &std::path::Path) {
        let saved = Library { filaments }.save(path);
        match saved {
            Ok(()) => self.status = (StatusKind::Ready, "EXPORTED".into(), path.display().to_string()),
            Err(e) => self.error("ERROR", format!("Couldn't export the filaments: {e}.")),
        }
    }

    /// Asks for the files to import (several at once) and imports them.
    fn import_dialog(&mut self) {
        self.ask(Purpose::Import, Kind::OpenMany, ("Filaments", &["toml"]), None);
    }

    /// Imports the filaments of `paths`, joined in order (a later name wins). Without conflicts they go
    /// straight into the library; with conflicts the popup decides. One bad file imports nothing. Runs
    /// without a dialog, so a test can drive it.
    pub fn import_filaments(&mut self, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let mut imported: Vec<Filament> = Vec::new();
        for path in paths {
            match filaments::read(path) {
                Ok(fs) => {
                    for f in fs {
                        match imported.iter_mut().position(|x| x.name == f.name) {
                            Some(k) => imported[k] = f,
                            None => imported.push(f),
                        }
                    }
                }
                Err(e) => {
                    self.error("IMPORT ERROR", e);
                    return;
                }
            }
        }
        let import = filaments::compare(&self.library, imported);
        if import.conflicts.is_empty() {
            self.apply_import(import);
        } else {
            self.import = Some(import);
        }
    }

    /// Puts `import` into the library and reports what happened. Nothing is written to disk; the page's
    /// SAVE LIBRARY button does that, as after NEW.
    fn apply_import(&mut self, import: filaments::Import) {
        let same = import.same;
        let kept = import.conflicts.iter().filter(|c| !c.overwrite).count();
        let (added, overwritten) = import.apply(&mut self.library);
        if added > 0 || overwritten > 0 {
            self.lib_dirty = true;
        }
        self.lib_marked.clear();
        // The selected filament may have new values, so its colour must match again.
        if let Some(f) = self.library.filaments.get(self.lib_sel.min(self.library.filaments.len().saturating_sub(1))) {
            self.lib_hex = f.hex();
        }
        let mut parts: Vec<String> = Vec::new();
        for (n, word) in [(added, "added"), (overwritten, "overwritten"), (kept, "kept"), (same, "unchanged")] {
            if n > 0 {
                parts.push(format!("{n} {word}"));
            }
        }
        self.status = (StatusKind::Ready, "IMPORTED".into(), parts.join(", "));
    }

    // ---------------------------------------------------------------- frame

    /// One frame of UI. `maximized` reports the window state (for the chrome).
    pub fn ui(&mut self, ui: &mut Ui) {
        settings::sync_zoom(ui.ctx(), &mut self.settings, &mut self.prefs.prefs);
        self.guide.begin_frame();
        self.poll_jobs();
        self.poll_update(ui.ctx());
        self.reload_scenes(ui.ctx());
        self.input(ui.ctx());
        // A number box that went away with its tab can't report that it lost the focus.
        if self.sim_edit.is_some()
            && !ui.ctx().egui_wants_keyboard_input()
            && simulator::finish_edit(ui.ctx(), &mut self.sim.config, &mut self.sim_edit)
        {
            self.sim_changed(false);
        }
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false));
        egui::Panel::top("header")
            .exact_size(m::HEADER_H)
            .frame(Frame::NONE.fill(tok::BG))
            .show_separator_line(false)
            .resizable(false)
            .show(ui, |ui| self.header(ui, maximized));
        egui::Panel::bottom("footer")
            .exact_size(m::FOOTER_H)
            .frame(Frame::NONE.fill(tok::BG))
            .show_separator_line(false)
            .resizable(false)
            .show(ui, |ui| self.footer(ui));
        let start = self.at_start();
        if !start {
            egui::Panel::left("left").exact_size(m::LEFT_W).frame(Frame::NONE.fill(tok::BG)).show_separator_line(false).resizable(false).show(
                ui,
                |ui| match self.page {
                    Page::Preview => self.left_preview(ui),
                    Page::Check => self.left_inspect(ui),
                    Page::Improve => self.left_optimize(ui),
                    Page::Photo => self.left_photo(ui),
                    Page::Printer => self.left_simulation(ui),
                    Page::Filaments => self.left_library(ui),
                },
            );
        }
        if self.page != Page::Check && self.inspect.selected.is_some() {
            self.look_away();
        }
        // The page and its panel change what is shown and how.
        self.push_setting();
        if self.pushed_view != Some(self.shown_view()) {
            self.push_view();
        }
        egui::CentralPanel::default().frame(Frame::NONE.fill(tok::BG)).show(ui, |ui| match self.page {
            _ if start => self.main_start(ui),
            Page::Improve if self.optimize.shows() => self.main_optimize(ui),
            Page::Filaments => self.main_library(ui),
            _ => self.main_view(ui),
        });
        // Hairlines between header/left/footer.
        let screen = ui.ctx().content_rect();
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("rules")));
        let s = Stroke::new(1.0, tok::LINE);
        p.line_segment([Pos2::new(screen.min.x, m::HEADER_H - 0.5), Pos2::new(screen.max.x, m::HEADER_H - 0.5)], s);
        if let Some((f, _)) = self.export_progress() {
            p.rect_filled(Rect::from_min_size(Pos2::new(screen.min.x, m::HEADER_H - 2.0), Vec2::new(screen.width() * f, 2.0)), 0.0, tok::ACCENT);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        p.line_segment([Pos2::new(screen.min.x, screen.max.y - m::FOOTER_H + 0.5), Pos2::new(screen.max.x, screen.max.y - m::FOOTER_H + 0.5)], s);
        if !start {
            p.line_segment([Pos2::new(m::LEFT_W - 0.5, m::HEADER_H), Pos2::new(m::LEFT_W - 0.5, screen.max.y - m::FOOTER_H)], s);
        }
        if !self.is_mac && !maximized && !self.headless {
            self.resize_band(ui, screen);
        }
        // Told before any of them closes, so that one key press never answers two questions.
        let asking = self.first.is_some() || self.import.is_some() || self.notice.is_some() || self.settings_open || self.quit != Quit::No;
        // The import popup decides on the conflicts; it blocks everything behind it.
        if let Some(mut import) = self.import.take() {
            match filaments::popup(ui.ctx(), &self.library, &mut import) {
                Some(true) => self.apply_import(import),
                Some(false) => {}
                None => self.import = Some(import),
            }
        }
        if let Some([title, text]) = &self.notice
            && theme::notice(ui.ctx(), title, text)
        {
            self.notice = None;
        }
        self.show_settings(ui.ctx());
        self.ask_first(ui.ctx());
        self.show_guide(ui.ctx());
        self.show_update(ui.ctx(), asking);
        // Last, so it lies over every other popup.
        if let Quit::Asking(error) = &self.quit
            && let Some(answer) = quit::popup(ui.ctx(), error.as_deref())
        {
            self.answer_quit(ui.ctx(), answer);
        }
        self.keeper.note(self.camera_settings());
    }

    /// A question is open that has to be answered first.
    fn blocked(&self) -> bool {
        self.import.is_some() || self.notice.is_some() || self.first.is_some() || self.settings_open || self.quit != Quit::No || self.update.shows()
    }

    fn input(&mut self, ctx: &egui::Context) {
        // While the import popup is open nothing else happens: the popup decides, and the library must not
        // change behind it.
        if self.blocked() {
            return;
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if let Some(p) = dropped.into_iter().next() {
            self.open(p, None);
        }
        let typing = ctx.egui_wants_keyboard_input();
        let (cmd, shift) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
        let pressed = |k: egui::Key| ctx.input(|i| i.key_pressed(k));
        if cmd && pressed(egui::Key::O) {
            self.open_dialog();
        }
        if cmd && pressed(egui::Key::S) {
            self.save_scene(shift);
        }
        if cmd && pressed(egui::Key::E) {
            self.save_image();
        }
        if cmd && pressed(egui::Key::Comma) {
            self.settings_open = true;
        }
        if pressed(egui::Key::F1) {
            self.ask_help = true;
        }
        if self.export.is_some() && pressed(egui::Key::Escape) {
            self.cancel_export();
        }
        if typing || cmd {
            return;
        }
        let keys = [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
            egui::Key::Num9,
        ];
        // The calibration picks its pictures with the number keys.
        let judging = self.page == Page::Printer && self.calibrating;
        for (k, def) in keys.into_iter().zip(self.catalog.all().to_vec()) {
            if !judging && pressed(k) {
                self.set_scene(def);
            }
        }
        if self.page == Page::Check {
            self.inspect_keys(ctx);
        }
        if pressed(egui::Key::I) {
            self.page = if self.page == Page::Check { Page::Preview } else { Page::Check };
        }
        if pressed(egui::Key::A) {
            self.show_assembly(!self.assembly.shown);
        }
        if pressed(egui::Key::R) && !self.assembly.shown {
            self.rotate_model_by(if shift { -90.0 } else { 90.0 });
        }
        if pressed(egui::Key::Home) && self.doc.is_some() {
            self.reset_view();
        }
        if !self.assembly.shown
            && self.page != Page::Check
            && let Some(doc) = &self.doc
        {
            let n = doc.scene.layer_count().saturating_sub(1);
            let cur = self.view.max_layer.unwrap_or(n);
            let mut next = cur;
            if pressed(egui::Key::OpenBracket) {
                next = cur.saturating_sub(1);
            }
            if pressed(egui::Key::CloseBracket) {
                next = (cur + 1).min(n);
            }
            if next != cur {
                self.view.max_layer = if next >= n { None } else { Some(next) };
                self.push_view();
            }
        }
    }

    /// The tab of the view. The parts of an assembly lie in any direction, so it has no layers to cut at.
    fn shown_tab(&self) -> Tab {
        if self.assembly.shown || self.page == Page::Check { Tab::View } else { self.tab }
    }

    // ---------------------------------------------------------------- left column

    fn section_head(&mut self, ui: &mut Ui, idx: usize, name: &str, tuned: bool) -> bool {
        ui.add_space(18.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        theme::eyebrow(&mut c, name);
        if !self.advanced() {
            ui.add_space(12.0);
            return false;
        }
        let mut open = self.adv[idx];
        theme::advanced_switch(ui, Pos2::new(rect.max.x, rect.center().y), &mut open, tuned);
        self.adv[idx] = open;
        ui.add_space(12.0);
        open
    }

    fn section_end(&mut self, ui: &mut Ui) {
        ui.add_space(18.0);
        let r = ui.max_rect();
        let y = ui.cursor().min.y;
        theme::hrule(ui, y, r.min.x - m::MARGIN, r.max.x + m::MARGIN);
        ui.add_space(1.0);
    }

    // ---------------------------------------------------------------- main area (view page)

    // ---------------------------------------------------------------- simulation page

    fn left_simulation(&mut self, ui: &mut Ui) {
        let was_on = self.sim.is_on();
        let advanced = self.advanced();
        let (mut spots, mut switch) = (Vec::new(), false);
        let panel = simulator::Panel {
            sim: &mut self.sim,
            edit: &mut self.sim_edit,
            calibrating: &mut self.calibrating,
            wizard: &mut self.wizard,
            prefs: &mut self.prefs.prefs,
            advanced,
            spots: &mut spots,
            foot: &mut |ui| switch = App::mode_button(ui, advanced, false),
        };
        if simulator::panel(ui, ui.max_rect(), panel) {
            self.sim_changed(was_on);
        }
        for (spot, rect) in spots {
            self.mark(ui, spot, rect);
        }
        if switch {
            self.prefs.prefs.advanced = !advanced;
        }
    }

    // ---------------------------------------------------------------- optimize page

    /// Tells the user something in a popup, and keeps it in the footer.
    fn tell(&mut self, title: &str, text: String) {
        self.error("ERROR", text.clone());
        self.notice = Some([title.to_string(), text]);
    }

    fn main_optimize(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect().shrink(m::MARGIN);
        match optimize::main(ui, rect, &self.optimize) {
            Some(optimize::Action::Save) => self.save_optimized(),
            Some(optimize::Action::Open(path)) => {
                self.open(path, None);
                self.page = Page::Preview;
            }
            _ => {}
        }
    }

    fn choose_project(&mut self) {
        self.ask(Purpose::Project, Kind::Open, ("Bambu Studio project", &["3mf"]), None);
    }

    fn read_project(&mut self, path: &std::path::Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let read = std::fs::read(path).map_err(|e| format!("Couldn't read {name}: {e}."));
        if let Err(e) = read.and_then(|bytes| self.optimize.choose(name, bytes)) {
            self.tell("THIS PROJECT CAN'T BE USED", e);
        }
    }

    fn save_optimized(&mut self) {
        if self.optimize.found.is_some() {
            self.ask(Purpose::SaveProject, Kind::Save, ("Bambu Studio project", &["3mf"]), Some(self.optimize.file_name()));
        }
    }

    fn write_project(&mut self, path: PathBuf) {
        let Some(found) = &self.optimize.found else { return };
        match std::fs::write(&path, &found.file) {
            Ok(()) => {
                self.status = (StatusKind::Ready, "SAVED".into(), path.display().to_string());
                self.optimize.saved = Some(path);
            }
            Err(e) => self.tell("NOT SAVED", format!("Couldn't write {}: {e}.", path.display())),
        }
    }

    fn poll_optimize(&mut self) {
        let Some(done) = self.optimize.job.as_ref().and_then(|j| j.take()) else { return };
        self.optimize.job = None;
        match done {
            Ok(found) => {
                self.optimize.found = Some(found);
                self.status = (StatusKind::Ready, "OPTIMIZED".into(), String::new());
            }
            Err(e) if e == "cancelled" => self.status = (StatusKind::Ready, "OPTIMIZING CANCELLED".into(), String::new()),
            Err(e) => self.tell("THE SETTINGS CAN'T BE OPTIMIZED", e),
        }
    }

    // ---------------------------------------------------------------- filaments page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_choose_rows_for_export() {
        // A plain click selects one row and clears the marks.
        assert_eq!(marked_after_click(3, &BTreeSet::from([1, 3]), 6, false, false), (6, BTreeSet::new()));
        // ⌘-click marks a row and keeps the others; the selection stays marked.
        assert_eq!(marked_after_click(3, &BTreeSet::new(), 6, true, false), (3, BTreeSet::from([3, 6])));
        assert_eq!(marked_after_click(3, &BTreeSet::from([3, 6]), 8, true, false), (3, BTreeSet::from([3, 6, 8])));
        // ⌘-click on a marked row unmarks it, without losing the others.
        assert_eq!(marked_after_click(3, &BTreeSet::from([3, 6, 8]), 6, true, false), (3, BTreeSet::from([3, 8])));
        // The selected row is always part of the export, so ⌘-clicking it keeps it marked.
        assert_eq!(marked_after_click(3, &BTreeSet::from([3, 6]), 3, true, false), (3, BTreeSet::from([3, 6])));
        // Unmarking the selection when it is the only mark leaves the marks empty; the selection still exports.
        assert_eq!(marked_after_click(3, &BTreeSet::from([3]), 3, true, false), (3, BTreeSet::new()));
        // Shift-click marks the range from the selected row to the clicked one, in both directions.
        assert_eq!(marked_after_click(3, &BTreeSet::new(), 6, false, true), (3, BTreeSet::from([3, 4, 5, 6])));
        assert_eq!(marked_after_click(6, &BTreeSet::new(), 3, false, true), (6, BTreeSet::from([3, 4, 5, 6])));
    }

    #[test]
    fn an_import_asks_before_it_overwrites() {
        let Ok(rs) = crate::screenshot::gpu() else { return };
        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs, true, &[]);
        let dir = std::env::temp_dir().join(format!("layerlens-import-{}", std::process::id()));
        let own = app.library.filaments[0].clone();
        let file = |name: &str, filaments: Vec<Filament>| {
            let path = dir.join(name);
            Library { filaments }.save(&path).expect("save");
            path
        };
        let new = file("new.toml", vec![own.clone(), Filament::from_color("Mine", [1, 2, 3])]);
        let other = file("other.toml", vec![Filament { td_mm: own.td_mm + 1.0, ..own.clone() }, Filament::from_color("Second", [4, 5, 6])]);
        let bad = dir.join("bad.toml");
        std::fs::write(&bad, "nonsense").expect("write");
        let count = app.library.filaments.len();

        app.import_filaments(&[new.clone(), bad]);
        assert!(app.import.is_none() && app.status.0 == StatusKind::Error);
        assert!(app.library.filaments.len() == count && !app.lib_dirty);

        app.import_filaments(&[new]);
        assert!(app.import.is_none() && app.lib_dirty);
        assert_eq!(app.library.filaments.len(), count + 1);
        assert_eq!(app.status.2, "1 added, 1 unchanged");

        app.import_filaments(&[other]);
        assert_eq!(app.library.filaments.len(), count + 1, "nothing before the decision");
        let mut import = app.import.take().expect("a question");
        import.conflicts[0].overwrite = true;
        app.apply_import(import);
        assert_eq!(app.library.filaments[0].td_mm, own.td_mm + 1.0);
        assert_eq!(app.status.2, "1 added, 1 overwritten");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One frame with a close of the window requested, or not. Gives the commands to the window.
    fn frame(ctx: &egui::Context, app: &mut App, close: bool) -> Vec<ViewportCommand> {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 640.0));
        let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        if close {
            input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
        }
        let mut out = ctx.run_ui(input, |ui| {
            app.guard_close(ui.ctx());
            app.ui(ui);
        });
        out.textures_delta.clear();
        out.viewport_output.remove(&egui::ViewportId::ROOT).map(|v| v.commands).unwrap_or_default()
    }

    #[test]
    fn unsaved_filaments_are_asked_about_before_quitting() {
        let Ok(rs) = crate::screenshot::gpu() else { return };
        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs, true, &[]);
        let dir = std::env::temp_dir().join(format!("layerlens-quit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("filaments.toml");
        app.library_path = Some(file.clone());
        let kept = |c: &[ViewportCommand]| c.contains(&ViewportCommand::CancelClose);

        // Nothing changed: the window closes.
        assert!(!kept(&frame(&ctx, &mut app, true)));
        assert_eq!(app.quit, Quit::No);

        app.lib_dirty = true;
        assert!(kept(&frame(&ctx, &mut app, true)));
        assert_eq!(app.quit, Quit::Asking(None));
        // Asking again changes nothing, and nothing is written unasked.
        assert!(kept(&frame(&ctx, &mut app, true)) && !file.exists());

        app.answer_quit(&ctx, Answer::Cancel);
        assert!(!frame(&ctx, &mut app, false).contains(&ViewportCommand::Close));
        assert!(app.quit == Quit::No && app.lib_dirty && !file.exists());

        // Without saving: the close it sends goes through, and nothing is written.
        assert!(kept(&frame(&ctx, &mut app, true)));
        app.answer_quit(&ctx, Answer::Discard);
        assert!(frame(&ctx, &mut app, false).contains(&ViewportCommand::Close));
        assert!(!kept(&frame(&ctx, &mut app, true)) && !file.exists());

        // A save that fails keeps the app open and says why: the path is a folder.
        app.quit = Quit::No;
        app.library_path = Some(dir.clone());
        assert!(kept(&frame(&ctx, &mut app, true)));
        app.answer_quit(&ctx, Answer::Save);
        assert!(matches!(&app.quit, Quit::Asking(Some(e)) if e.starts_with("Couldn't save the filament library")), "{:?}", app.quit);
        assert!(!frame(&ctx, &mut app, false).contains(&ViewportCommand::Close) && app.lib_dirty);

        app.library_path = Some(file.clone());
        app.answer_quit(&ctx, Answer::Save);
        assert!(frame(&ctx, &mut app, false).contains(&ViewportCommand::Close));
        assert!(app.quit == Quit::Yes && !app.lib_dirty && file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_quit_drops_the_restart_of_an_update() {
        let Ok(rs) = crate::screenshot::gpu() else { return };
        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs, true, &[]);
        app.check_for_updates();
        assert!(app.update.status.is_empty(), "no look without a window");

        // Nothing unsaved: the window closes and the new version starts.
        app.update.installed_for_test();
        assert!(frame(&ctx, &mut app, false).contains(&ViewportCommand::Close));
        assert!(!frame(&ctx, &mut app, true).contains(&ViewportCommand::CancelClose));
        assert!(app.take_restart().is_some());

        // Unsaved filaments are asked about; CANCEL keeps the app open, and a later close restarts nothing.
        app.lib_dirty = true;
        app.update.installed_for_test();
        frame(&ctx, &mut app, false);
        assert!(frame(&ctx, &mut app, true).contains(&ViewportCommand::CancelClose));
        app.answer_quit(&ctx, Answer::Cancel);
        assert_eq!(app.status.1, "UPDATE INSTALLED");
        assert!(!frame(&ctx, &mut app, false).contains(&ViewportCommand::Close));
        frame(&ctx, &mut app, true);
        app.answer_quit(&ctx, Answer::Discard);
        assert!(app.take_restart().is_none());
    }
}
