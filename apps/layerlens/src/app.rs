//! The application: window chrome, layout, control sections, the viewport and the filaments page.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use crate::assembly;
use crate::camera::{Keeper, Kept};
use crate::filaments;
use crate::lens::{self, LensScene};
use egui::{Align2, Color32, CursorIcon, Frame, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportCommand};
use layerlens_egui::SceneView;
use layerlens_gcode::{self as gcode, HeaderFilaments};
use layerlens_gcode::{Feature, Toolpaths};
use layerlens_optics::{self as optics, Filament, Library, Surface};
use layerlens_render::live::Live;
use layerlens_render::{self as render, Camera, Catalog, ColorBy, Light, Looks, Scene, Setting, SettingDef, View};
use layerlens_simulate::Laying;
use layerlens_simulate::config::{Method, SimConfig};
use layerlens_voxel::{self as voxel, Resolution, Volume};

use crate::calibrate::{self, Wizard};
use crate::inspect::{self, Inspection};
use crate::jobs::Job;
use crate::optimize;
use crate::quit::{self, Answer, Quit};
use crate::sim::{self, Sim};
use crate::simulator;
use crate::theme::{self, Icon, Type, m, tok};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    View,
    Filaments,
    Camera,
    Simulation,
    Inspect,
    Optimize,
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

/// The viewport's sample limit with the fast preview on.
const PREVIEW_FAST_SPP: u32 = 16;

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
    inspection: Option<Arc<Inspection>>,
    filaments: Vec<Filament>,
    lens: Option<LensScene>,
    lens_path: Option<PathBuf>,
    setting: Setting,
    resolution: Resolution,
    /// The simulation the scene was built with.
    sim: Option<SimConfig>,
    /// The simulation a `.lens` scene asks for.
    lens_sim: Option<Sim>,
    assembly: Option<Arc<gcode::Assembly>>,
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
    /// What the app remembers of the user and of the printer.
    pub prefs: crate::prefs::Prefs,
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
    /// Stop the viewport's path tracing at PREVIEW_FAST_SPP samples (for quick testing).
    preview_fast: bool,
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
            page: Page::View,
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
            prefs: Default::default(),
            custom_r: 0.2,
            rotation_z: 0.0,
            filaments: Vec::new(),
            output: OutputSize::S2048,
            samples: 512,
            denoise: true,
            adaptive: true,
            png_meta: true,
            preview_fast: false,
            adv: [false; 7],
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
            // The slow method shows the print while it grows: open with an empty plate, `finish_load` starts it.
            let grows = sim.as_ref().is_some_and(|c| c.method == Method::Process);
            let sim = if grows { None } else { sim };
            let inspection = match &sim {
                Some(c) => {
                    let mut print = sim::print(&base_paths, c, rotation_z, progress, cancel)?;
                    Some(Arc::new(inspect::look_over(&mut print, &layerlens_beads::nominal(&paths), progress, cancel)?))
                }
                None => None,
            };
            progress.report("UPLOADING", 0.0);
            let target = sim::Target { device: &device, queue: &queue, filaments: &filaments, setting: setting.clone() };
            let scene = match &inspection {
                Some(found) => target.inspected(volume.clone(), found),
                None => target.scene(volume.clone(), grows.then(Default::default).as_ref(), cancel)?,
            };
            let is_lens = l.scene.is_some();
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
                inspection,
                filaments,
                lens: l.scene,
                lens_path: if is_lens { Some(path.clone()) } else { None },
                setting,
                resolution: res,
                sim,
                lens_sim,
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
        (self.adv[0] && (self.fil_diameter - 1.75).abs() > 1e-3).then_some(self.fil_diameter)
    }

    fn finish_load(&mut self, l: Loaded) {
        self.look_away();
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
            Some(msg) => (StatusKind::Error, "AUTO-DOWNGRADED".to_string(), msg.clone()),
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
            inspection: l.inspection,
            lens_path: l.lens_path,
            assembly: l.assembly,
        });
        self.push_setting(); // the scene was changed while the file loaded
        self.keeper.paused = l.lens.is_some();
        self.keeper.start_from(self.camera_settings());
        self.sv.restart();
        if let Some(sim) = l.lens_sim {
            self.sim = sim;
            self.sim_edit = None;
        }
        if l.sim != self.sim.active() {
            self.rebuild_volume(); // the simulation was changed while the file loaded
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
        self.preview_fast = k.fast_preview.unwrap_or(self.preview_fast);
    }

    /// The camera settings and the scene as they are now, without what belongs to the print: its plate and the picked
    /// focus point.
    fn camera_settings(&self) -> Kept {
        // The size of the view is the window's, so it is written as 0.
        let [w, h] = if self.output == OutputSize::View { [0, 0] } else { self.output_size() };
        Kept {
            png_metadata: Some(self.png_meta),
            fast_preview: Some(self.preview_fast),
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

    /// Keeps the camera settings and the scene in `file`, and shows the ones it has.
    pub fn keep_camera(&mut self, file: PathBuf) {
        self.keeper = Keeper::open(file);
        if let Some(k) = self.keeper.kept.clone() {
            self.apply_kept(&k);
        }
        self.keeper.start_from(self.camera_settings());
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
        if let Some(r) = self.load.as_ref().and_then(|j| j.take()) {
            self.load = None;
            match r {
                Ok(l) => self.finish_load(l),
                Err(e) if e == "cancelled" => {}
                Err(e) => self.error("ERROR", format!("Couldn't open the file: {e}.")),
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
                            Some(msg) => (StatusKind::Error, "AUTO-DOWNGRADED".into(), msg.clone()),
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

    fn open_dialog(&mut self) {
        if self.headless {
            return;
        }
        if let Some(p) = rfd::FileDialog::new().add_filter("G-code", &["gcode", "3mf", "lens"]).add_filter("All files", &["*"]).pick_file() {
            self.open(p, None);
        }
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
        if self.headless || self.export.is_some() {
            return;
        }
        let stem = doc.name.trim_end_matches(".gcode.3mf").trim_end_matches(".gcode").trim_end_matches(".lens");
        let stem = format!("{stem}{}", if self.assembly.shown { "-assembly" } else { "" });
        let Some(path) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name(format!("{stem}.png")).save_file() else { return };
        self.start_export(path);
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
        if self.headless {
            return;
        }
        let Some(scene) = self.capture() else { return };
        let Some(doc) = &self.doc else { return };
        let path = match (&doc.lens_path, save_as) {
            (Some(p), false) => Some(p.clone()),
            _ => {
                let stem = doc.name.trim_end_matches(".gcode.3mf").trim_end_matches(".gcode").trim_end_matches(".lens").to_string();
                rfd::FileDialog::new().add_filter("LayerLens scene", &["lens"]).set_file_name(format!("{stem}.lens")).save_file()
            }
        };
        let Some(path) = path else { return };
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
        match self.inspection().filter(|_| self.page == Page::Inspect) {
            Some(found) => self.inspect.view(self.view, &found.report),
            None => self.view,
        }
    }

    /// The setting, but all in focus and without a wide lens while the print is inspected.
    fn shown_setting(&self) -> Setting {
        let mut setting = self.setting.clone();
        if self.page == Page::Inspect {
            let lens = &mut setting.options_mut().lens;
            (lens.dof, lens.model) = (false, Default::default());
        }
        setting
    }

    /// A close look brings its own light, from beside the camera; the user's stays as it is.
    fn lamp(&self) -> Option<Light> {
        let close = self.page == Page::Inspect && self.inspect.selected.is_some();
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

    fn left_inspect(&mut self, ui: &mut Ui) {
        let found = self.inspection();
        let status = inspect::Status {
            loaded: self.doc.is_some(),
            simulated: self.sim.is_on(),
            busy: self.load.is_some() || self.rebuild.is_some() || self.assembly.job.is_some(),
            assembly: self.doc.as_ref().and_then(|d| d.assembly.as_ref()).map(|_| self.assembly.shown),
        };
        match inspect::panel(ui, &mut self.inspect, found.as_deref(), &status) {
            Some(inspect::Action::Select(item)) => self.look_at(item),
            Some(inspect::Action::Step(by)) => self.look_further(by),
            Some(inspect::Action::TurnOnSimulation) => {
                self.sim.switch(true);
                self.sim_changed(true);
            }
            Some(inspect::Action::ShowAssembly) => self.show_assembly(true),
            None => {}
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
        self.save_camera();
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
        if !ctx.input(|i| i.viewport().close_requested()) || !self.lib_dirty || self.quit == Quit::Yes {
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
            Answer::Cancel => Quit::No,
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
        if self.headless {
            return;
        }
        let chosen = self.chosen_filaments();
        let name = match chosen.as_slice() {
            [f] if !f.name.trim().is_empty() => f.name.trim().replace(['/', '\\', ':'], "-"),
            _ => "filaments".into(),
        };
        let Some(path) = rfd::FileDialog::new().add_filter("Filaments", &["toml"]).set_file_name(format!("{name}.toml")).save_file() else { return };
        let saved = Library { filaments: chosen }.save(&path);
        match saved {
            Ok(()) => self.status = (StatusKind::Ready, "EXPORTED".into(), path.display().to_string()),
            Err(e) => self.error("ERROR", format!("Couldn't export the filaments: {e}.")),
        }
    }

    /// Asks for the files to import (several at once) and imports them.
    fn import_dialog(&mut self) {
        if self.headless {
            return;
        }
        let Some(paths) = rfd::FileDialog::new().add_filter("Filaments", &["toml"]).pick_files() else { return };
        self.import_filaments(&paths);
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
        self.poll_jobs();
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
        egui::Panel::left("left").exact_size(m::LEFT_W).frame(Frame::NONE.fill(tok::BG)).show_separator_line(false).resizable(false).show(ui, |ui| {
            match self.page {
                Page::View => self.left_view(ui),
                Page::Filaments => self.left_library(ui),
                Page::Camera => self.left_camera(ui),
                Page::Simulation => self.left_simulation(ui),
                Page::Inspect => self.left_inspect(ui),
                Page::Optimize => self.left_optimize(ui),
            }
        });
        if self.page != Page::Inspect && self.inspect.selected.is_some() {
            self.look_away();
        }
        // The page and its panel change what is shown and how.
        self.push_setting();
        if self.pushed_view != Some(self.shown_view()) {
            self.push_view();
        }
        egui::CentralPanel::default().frame(Frame::NONE.fill(tok::BG)).show(ui, |ui| match self.page {
            Page::Optimize if self.optimize.shows() => self.main_optimize(ui),
            Page::View | Page::Camera | Page::Simulation | Page::Inspect | Page::Optimize => self.main_view(ui),
            Page::Filaments => self.main_library(ui),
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
        p.line_segment([Pos2::new(m::LEFT_W - 0.5, m::HEADER_H), Pos2::new(m::LEFT_W - 0.5, screen.max.y - m::FOOTER_H)], s);
        if !self.is_mac && !maximized && !self.headless {
            self.resize_band(ui, screen);
        }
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
        // Last, so it lies over every other popup.
        if let Quit::Asking(error) = &self.quit
            && let Some(answer) = quit::popup(ui.ctx(), error.as_deref())
        {
            self.answer_quit(ui.ctx(), answer);
        }
        self.keeper.note(self.camera_settings());
    }

    fn input(&mut self, ctx: &egui::Context) {
        // While the import popup is open nothing else happens: the popup decides, and the library must not
        // change behind it.
        if self.import.is_some() || self.notice.is_some() || self.quit != Quit::No {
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
        let judging = self.page == Page::Simulation && self.calibrating;
        for (k, def) in keys.into_iter().zip(self.catalog.all().to_vec()) {
            if !judging && pressed(k) {
                self.set_scene(def);
            }
        }
        if self.page == Page::Inspect {
            self.inspect_keys(ctx);
        }
        if pressed(egui::Key::I) {
            self.page = if self.page == Page::Inspect { Page::View } else { Page::Inspect };
        }
        if pressed(egui::Key::A) {
            self.show_assembly(!self.assembly.shown);
        }
        if pressed(egui::Key::R) && !self.assembly.shown {
            self.rotate_model_by(if shift { -90.0 } else { 90.0 });
        }
        if pressed(egui::Key::Home)
            && let Some(doc) = &self.doc
        {
            self.camera = Camera::hero(&doc.scene);
        }
        if self.shown_tab() == Tab::Layers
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
        if self.assembly.shown || self.page == Page::Inspect { Tab::View } else { self.tab }
    }

    /// What the header says about the print.
    fn summary(&self, doc: &Doc) -> String {
        if let Some(plan) = doc.assembly.as_ref().filter(|_| self.assembly.shown) {
            let plates = plan.parts.iter().map(|p| p.plate).collect::<BTreeSet<_>>().len();
            return format!("{} PARTS · {plates} PLATE{}", plan.parts.len(), if plates == 1 { "" } else { "S" });
        }
        let p = &doc.paths;
        let used = p.tools.iter().filter(|t| t.used).count().max(1);
        format!("{} · {} TOOL{} · {} LAYERS", p.report.flavour.label(), used, if used == 1 { "" } else { "S" }, p.layers.len())
    }

    fn header(&mut self, ui: &mut Ui, maximized: bool) {
        let rect = ui.max_rect();
        // Empty header space drags the window; double-click maximises.
        let bg = ui.interact(rect, ui.scope_id().with("titlebar"), Sense::click_and_drag());
        if !self.headless {
            if bg.drag_started() {
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if bg.double_clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
        }
        let cy = rect.center().y;
        let mut x = rect.min.x + if self.is_mac { m::MAC_TRAFFIC } else { m::MARGIN };
        // Wordmark.
        let mut j = theme::job("Layer", Type::Display(22), tok::INK_STRONG);
        theme::append(&mut j, "Lens", Type::Display(22), tok::ACCENT_INK);
        for s in &mut j.sections {
            s.format.extra_letter_spacing = -0.03 * 22.0;
        }
        let g = ui.painter().layout_job(j);
        let gs = g.size();
        ui.painter().galley(Pos2::new(x, cy - gs.y * 0.5), g, tok::INK);
        x += gs.x + 20.0;
        theme::vrule(ui, x, rect.min.y, rect.max.y);
        x += 20.0;
        // Page cells.
        let cells_rect = Rect::from_min_size(Pos2::new(x, cy - m::CONTROL_H * 0.5), Vec2::new(620.0, m::CONTROL_H));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(cells_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let pages = [Page::View, Page::Filaments, Page::Camera, Page::Simulation, Page::Inspect, Page::Optimize];
        let sel = pages.iter().position(|p| *p == self.page);
        if let Some(i) = theme::cells(&mut child, &["VIEW", "FILAMENTS", "CAMERA", "SIMULATION", "INSPECT", "OPTIMIZE"], sel, false) {
            self.page = pages[i];
        }
        x = child.min_rect().max.x + 20.0;
        theme::vrule(ui, x, rect.min.y, rect.max.y);
        x += 20.0;
        // Right side: buttons, window controls.
        let mut right = rect.max.x - m::MARGIN;
        if !self.is_mac && !self.headless {
            right = rect.max.x - 3.0 * 46.0;
            self.window_buttons(ui, Rect::from_min_max(Pos2::new(right, rect.min.y), rect.max), maximized);
            right -= m::MARGIN;
        }
        let bw = theme::text_size(ui, "SAVE IMAGE", Type::Label).x + 2.0 * m::BUTTON_PAD;
        let ow = theme::text_size(ui, "OPEN", Type::Label).x + 2.0 * m::BUTTON_PAD;
        let br = Rect::from_min_size(Pos2::new(right - bw - 8.0 - ow, cy - m::CONTROL_H * 0.5), Vec2::new(bw + 8.0 + ow, m::CONTROL_H));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)));
        if theme::button(&mut child, "OPEN", false, true, 0.0).clicked() {
            self.open_dialog();
        }
        if self.export.is_some() {
            if theme::button(&mut child, "CANCEL", false, true, bw).on_hover_text("Stop rendering the image (Esc)").clicked() {
                self.cancel_export();
            }
        } else if theme::button(&mut child, "SAVE IMAGE", true, self.doc.is_some(), 0.0).clicked() {
            self.save_image();
        }
        // File name and metadata.
        if let Some(doc) = &self.doc {
            let meta = self.summary(doc);
            let avail = br.min.x - 24.0 - x;
            let name = theme::truncated(ui, &doc.name, Type::Hud, (avail * 0.5).max(60.0));
            let r = theme::text_at(ui, Pos2::new(x, cy), Align2::LEFT_CENTER, &name, Type::Hud, tok::INK);
            let meta = theme::truncated(ui, &meta, Type::Hud, (br.min.x - 24.0 - r.max.x - 16.0).max(0.0));
            theme::text_at(ui, Pos2::new(r.max.x + 16.0, cy), Align2::LEFT_CENTER, &meta, Type::Hud, tok::FAINT);
        }
    }

    fn window_buttons(&mut self, ui: &mut Ui, rect: Rect, maximized: bool) {
        for (i, icon) in [Icon::Minimize, Icon::Maximize, Icon::Close].into_iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(rect.min.x + i as f32 * 46.0, rect.min.y), Vec2::new(46.0, rect.height()));
            let resp = ui.interact(r, ui.scope_id().with(("winbtn", i)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, 0.0, if icon == Icon::Close { tok::CLOSE_HOVER } else { tok::SUNKEN });
            }
            theme::draw_icon(ui, r, icon, if resp.hovered() { tok::INK_STRONG } else { tok::MUTED });
            if resp.clicked() {
                let cmd = match icon {
                    Icon::Minimize => ViewportCommand::Minimized(true),
                    Icon::Maximize => ViewportCommand::Maximized(!maximized),
                    _ => ViewportCommand::Close,
                };
                ui.ctx().send_viewport_cmd(cmd);
            }
        }
    }

    fn resize_band(&mut self, ui: &mut Ui, screen: Rect) {
        use egui::viewport::ResizeDirection as D;
        let b = 5.0;
        let zones = [
            (Rect::from_min_max(screen.min, Pos2::new(screen.max.x, screen.min.y + b)), D::North, CursorIcon::ResizeVertical),
            (Rect::from_min_max(Pos2::new(screen.min.x, screen.max.y - b), screen.max), D::South, CursorIcon::ResizeVertical),
            (Rect::from_min_max(screen.min, Pos2::new(screen.min.x + b, screen.max.y)), D::West, CursorIcon::ResizeHorizontal),
            (Rect::from_min_max(Pos2::new(screen.max.x - b, screen.min.y), screen.max), D::East, CursorIcon::ResizeHorizontal),
        ];
        for (i, (r, dir, cursor)) in zones.into_iter().enumerate() {
            let resp = ui.interact(r, egui::Id::unique(("resize", i)), Sense::drag());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(cursor);
            }
            if resp.drag_started() {
                ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(dir));
            }
        }
    }

    fn footer(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let cy = rect.center().y;
        let (kind, text, detail) = self.status.clone();
        let color = match kind {
            StatusKind::Ready => tok::GOOD,
            StatusKind::Work => tok::ACCENT_INK,
            StatusKind::Error => tok::BAD,
        };
        let x = rect.min.x + m::MARGIN;
        let r = theme::text_at(ui, Pos2::new(x, cy), Align2::LEFT_CENTER, &text, Type::Hud, color);
        if !detail.is_empty() {
            let resp = ui.interact(r.expand(4.0), ui.scope_id().with("status"), Sense::hover());
            resp.on_hover_ui(|ui| {
                ui.set_max_width(420.0);
                theme::label(ui, &detail, Type::Body, tok::INK);
            });
        }
        let mut stats = Vec::new();
        if self.assembly.shown {
            stats.push(format!("{} SPP", self.samples_shown()));
        } else if let Some(doc) = &self.doc {
            let v = &doc.volume;
            stats.push(format!("{} LAYERS", doc.paths.layers.len()));
            stats.push(format!("{} SEGMENTS", fmt_count(doc.paths.segment_count() as u64)));
            stats.push(format!("{} VOXELS", fmt_count(v.stats.occupied + v.stats.core_voxels)));
            stats.push(fmt_mb(v.stats.bytes));
            stats.push(format!(
                "{} {:.2} MM",
                match v.resolution {
                    Resolution::Custom(_) => "CUSTOM".to_string(),
                    r => r.label(),
                },
                v.r
            ));
            stats.push(format!("{} SPP", self.samples_shown()));
        }
        if !stats.is_empty() {
            let s = format!("·  {}", stats.join("  ·  "));
            let s = theme::truncated(ui, &s, Type::Hud, rect.max.x - m::MARGIN - r.max.x - 12.0);
            theme::text_at(ui, Pos2::new(r.max.x + 12.0, cy), Align2::LEFT_CENTER, &s, Type::Hud, tok::FAINT);
        }
    }

    fn samples_shown(&self) -> u32 {
        self.sv.viewport().map(|_| self.sv.max_samples).unwrap_or(self.preview_samples())
    }

    /// The viewport's sample limit: 256, or 16 with the fast preview on.
    fn preview_samples(&self) -> u32 {
        if self.preview_fast { PREVIEW_FAST_SPP } else { 256 }
    }

    // ---------------------------------------------------------------- left column (view page)

    fn section_head(&mut self, ui: &mut Ui, idx: usize, name: &str, tuned: bool) -> bool {
        ui.add_space(18.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        theme::eyebrow(&mut c, name);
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

    fn left_view(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().id_salt("left_view").auto_shrink([false, false]).show(ui, |ui| {
            Frame::NONE.inner_margin(egui::Margin::symmetric(m::MARGIN as i8, 0)).show(ui, |ui| {
                ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                self.sec_file(ui);
                self.sec_filaments(ui);
                self.sec_resolution(ui);
                self.sec_visibility(ui);
                self.sec_light(ui);
                ui.add_space(24.0);
            });
        });
    }

    fn left_camera(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().id_salt("left_camera").auto_shrink([false, false]).show(ui, |ui| {
            Frame::NONE.inner_margin(egui::Margin::symmetric(m::MARGIN as i8, 0)).show(ui, |ui| {
                ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                self.sec_lens(ui);
                self.sec_output(ui);
                ui.add_space(24.0);
            });
        });
    }

    fn sec_file(&mut self, ui: &mut Ui) {
        let tuned = (self.fil_diameter - 1.75).abs() > 1e-3;
        let open = self.section_head(ui, 0, "FILE", tuned);
        let Some(doc) = &self.doc else {
            theme::readout(ui, "FILE", "NONE", tok::MUTED);
            self.section_end(ui);
            return;
        };
        let name = doc.name.clone();
        let flavour = doc.paths.report.flavour.label();
        let warnings = doc.paths.report.warnings.clone();
        theme::readout(ui, "FILE", &name, tok::INK);
        theme::readout(ui, "SLICER", flavour, tok::INK);
        self.plate_picker(ui);
        self.part_list(ui, open);
        let wc = if warnings.is_empty() { tok::MUTED } else { tok::WARN };
        let resp = theme::readout(ui, "WARNINGS", &format!("{}", warnings.len()), wc).interact(Sense::click());
        if resp.clicked() {
            self.warnings_open = !self.warnings_open;
        }
        if self.warnings_open {
            for w in &warnings {
                ui.add(egui::Label::new(egui::RichText::new(w).font(Type::Body.font()).color(tok::MUTED)).wrap());
            }
        }
        if open {
            if let Some(doc) = &self.doc {
                let r = &doc.paths.report;
                theme::readout(ui, "ESTIMATED WIDTHS", &fmt_count(r.estimated_widths), tok::INK);
                theme::readout(ui, "DEPOSITED", &format!("{:.0} MM³", r.deposited_mm3), tok::INK);
                let unknown: u32 = r.unknown_commands.values().sum();
                theme::readout(ui, "UNKNOWN COMMANDS", &fmt_count(unknown as u64), tok::INK);
                let top: Vec<String> = {
                    let mut v: Vec<(&String, &u32)> = r.unknown_commands.iter().collect();
                    v.sort_by(|a, b| b.1.cmp(a.1));
                    v.into_iter().take(6).map(|(k, n)| format!("{k} ×{n}")).collect()
                };
                if !top.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(top.join("  ·  ")).font(Type::Hud.font()).color(tok::FAINT)).wrap());
                }
            }
            theme::param_row(ui, "FILAMENT DIAMETER", &format!("{:.2} MM", self.fil_diameter), tuned);
            let resp = theme::slider(ui, "fil_d", &mut self.fil_diameter, 1.5..=3.0, 1.75, 0.05);
            if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                self.reopen_current();
            }
        }
        self.section_end(ui);
    }

    /// A cell per plate, in rows that fit the column. A click also leaves the assembly.
    fn plate_picker(&mut self, ui: &mut Ui) {
        let Some(doc) = self.doc.as_ref().filter(|d| d.plates.len() > 1) else { return };
        let (plates, current) = (doc.plates.clone(), doc.plate);
        let many = plates.len() > 4;
        let mut chosen = None;
        for row in plates.chunks(if many { 6 } else { 4 }) {
            let labels: Vec<String> = row.iter().map(|p| if many { format!("{p}") } else { format!("PLATE {p}") }).collect();
            let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
            let sel = row.iter().position(|p| Some(*p) == current && !self.assembly.shown);
            chosen = chosen.or(theme::cells(ui, &refs, sel, true).map(|i| row[i]));
        }
        if let Some(plate) = chosen {
            self.show_assembly(false);
            if Some(plate) != current {
                self.reopen_plate(plate);
            }
        }
    }

    /// What the plate or the assembly is made of; in full in the advanced view.
    fn part_list(&self, ui: &mut Ui, full: bool) {
        let Some(doc) = &self.doc else { return };
        let Some(plan) = &doc.assembly else { return };
        let shown: Vec<_> = plan.parts.iter().filter(|p| self.assembly.shown || Some(p.plate) == doc.plate).collect();
        theme::readout(ui, "PARTS", &format!("{}", shown.len()), tok::INK);
        for part in shown.iter().filter(|_| full) {
            theme::readout(ui, &format!("PLATE {}", part.plate), &part.name.to_uppercase(), tok::MUTED);
        }
    }

    fn reopen_plate(&mut self, plate: u32) {
        if let Some(doc) = &self.doc
            && let Some(p) = doc.lens_path.clone().or_else(|| self.current_path.clone())
        {
            self.open_rotated(p, Some(plate), Some(self.rotation_z));
        }
    }

    fn reopen_current(&mut self) {
        if let Some(p) = self.current_path.clone() {
            let plate = self.doc.as_ref().and_then(|d| d.plate);
            self.open_rotated(p, plate, Some(self.rotation_z));
        }
    }

    fn sec_filaments(&mut self, ui: &mut Ui) {
        let open = self.section_head(ui, 1, "FILAMENTS", false);
        if self.filaments.is_empty() {
            theme::readout(ui, "TOOLS", "NONE", tok::MUTED);
        }
        let mut changed = false;
        let used: Vec<bool> = match (self.assembly.shown, &self.doc) {
            (true, _) => self.assembly.used.map(Vec::from).unwrap_or_default(),
            (false, doc) => doc.as_ref().map(|d| d.paths.tools.iter().map(|t| t.used).collect()).unwrap_or_default(),
        };
        for i in 0..self.filaments.len() {
            if !used.get(i).copied().unwrap_or(true) {
                continue;
            }
            let f = self.filaments[i].clone();
            let w = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, 0.0, tok::SUNKEN);
            }
            let sw = Rect::from_min_size(Pos2::new(rect.min.x, rect.min.y + 3.0), Vec2::splat(34.0));
            theme::swatch(ui, sw, color32(f.color));
            let tx = sw.max.x + 12.0;
            let name = theme::truncated(ui, &f.name, Type::Body, w - 46.0);
            theme::text_at(ui, Pos2::new(tx, rect.min.y + 4.0), Align2::LEFT_TOP, &name, Type::Body, tok::INK);
            let mut j = theme::job(&format!("TD {:.2} MM · {}", f.td_mm, f.hex()), Type::Hud, tok::FAINT);
            if f.td_estimated {
                theme::append(&mut j, "  ESTIMATED", Type::Hud, tok::WARN);
            }
            let g = ui.painter().layout_job(j);
            ui.painter().galley(Pos2::new(tx, rect.min.y + 24.0), g, tok::FAINT);
            if resp.clicked() {
                self.fil_open = if self.fil_open == Some(i) { None } else { Some(i) };
            }
            resp.on_hover_cursor(CursorIcon::PointingHand);
            let sel = Surface::ALL.iter().position(|s| *s == f.surface);
            let labels: Vec<&str> = Surface::ALL.iter().map(|s| s.label()).collect();
            if let Some(k) = theme::cells(ui, &labels, sel, true) {
                let f = &mut self.filaments[i];
                if f.surface != Surface::ALL[k] && f.td_estimated {
                    f.td_mm = td_estimate(f.color, Surface::ALL[k]);
                }
                f.surface = Surface::ALL[k];
                changed = true;
            }
            if self.fil_open == Some(i) {
                // Unfolding list from the library.
                Frame::NONE.fill(tok::SUNKEN).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().id_salt(("lib", i)).max_height(220.0).show(ui, |ui| {
                        for (k, lf) in self.library.filaments.clone().iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, 0.0, tok::BG);
                            }
                            theme::swatch(ui, Rect::from_min_size(Pos2::new(r.min.x + 4.0, r.min.y + 5.0), Vec2::splat(16.0)), color32(lf.color));
                            let n = theme::truncated(ui, &lf.name, Type::Body, r.width() - 120.0);
                            theme::text_at(ui, Pos2::new(r.min.x + 28.0, r.center().y), Align2::LEFT_CENTER, &n, Type::Body, tok::INK);
                            theme::text_at(
                                ui,
                                Pos2::new(r.max.x - 6.0, r.center().y),
                                Align2::RIGHT_CENTER,
                                &format!("TD {:.2}", lf.td_mm),
                                Type::Hud,
                                tok::FAINT,
                            );
                            if resp.clicked() {
                                let mut nf = lf.clone();
                                nf.source = Some("library".into());
                                self.filaments[i] = nf;
                                self.hex_edit[i] = self.filaments[i].hex();
                                self.fil_open = None;
                                changed = true;
                                let _ = k;
                            }
                            resp.on_hover_cursor(CursorIcon::PointingHand);
                        }
                    });
                });
            }
            if open {
                let mut td = self.filaments[i].td_mm;
                theme::param_row(ui, "TD", &format!("{td:.2} MM"), self.filaments[i].td_estimated);
                if theme::slider(ui, &format!("td{i}"), &mut td, td_range(f.surface), f.td_mm, 0.05).changed() {
                    self.filaments[i].td_mm = td;
                    self.filaments[i].td_estimated = false;
                    changed = true;
                }
                ui.horizontal(|ui| {
                    if i >= self.hex_edit.len() {
                        self.hex_edit.resize(i + 1, String::new());
                    }
                    let r = theme::text_input(ui, &mut self.hex_edit[i], 110.0, true);
                    if r.changed()
                        && let Some(c) = optics::parse_hex(&self.hex_edit[i])
                    {
                        self.filaments[i].color = c;
                        changed = true;
                    }
                    if theme::button(ui, "SAVE TO LIBRARY", false, true, 0.0).clicked() {
                        let mut nf = self.filaments[i].clone();
                        nf.source = Some("user".into());
                        match self.library.filaments.iter_mut().find(|x| x.name == nf.name) {
                            Some(x) => *x = nf,
                            None => self.library.filaments.push(nf),
                        }
                        self.lib_dirty = true;
                        let _ = self.save_library(); // the footer says how it went
                    }
                });
            }
            ui.add_space(6.0);
        }
        if changed {
            self.push_filaments();
        }
        self.section_end(ui);
    }

    fn sec_resolution(&mut self, ui: &mut Ui) {
        let tuned = matches!(self.resolution, Resolution::Custom(_));
        let open = self.section_head(ui, 2, "RESOLUTION", tuned);
        let sel = match self.resolution {
            Resolution::Draft => Some(0),
            Resolution::Standard => Some(1),
            Resolution::Hero => Some(2),
            Resolution::Custom(_) => None,
        };
        let nozzle = self.doc.as_ref().map(|d| d.paths.nozzle()).unwrap_or(0.4);
        if let Some(i) = theme::cells(ui, &["DRAFT", "STANDARD", "HERO"], sel, true) {
            let r = [Resolution::Draft, Resolution::Standard, Resolution::Hero][i];
            if r != self.resolution {
                self.resolution = r;
                self.rebuild_volume();
            }
        }
        if let Some(doc) = &self.doc {
            let v = &doc.volume;
            theme::readout(
                ui,
                "",
                &format!("{:.2} MM · {} VOXELS · {}", v.r, fmt_count(v.stats.occupied + v.stats.core_voxels), fmt_mb(v.stats.bytes)),
                tok::INK,
            );
        } else {
            theme::readout(ui, "VOXEL", &format!("{:.2} MM", self.resolution.voxel_size(nozzle)), tok::INK);
        }
        let hint = "Show the print as the simulation lays it down. The SIMULATION page changes its settings.";
        let mut sim_on = self.sim.is_on();
        if theme::toggle(ui, "SIMULATION", &mut sim_on).on_hover_text(hint).changed() {
            self.sim.switch(sim_on);
            self.sim_changed(true);
        }
        if let Some(name) = self.sim.file.as_deref().and_then(|f| f.file_name()) {
            theme::readout(ui, "CONFIG", &name.to_string_lossy(), tok::INK);
        }
        theme::param_row(ui, "ROTATE Z", &format!("{:+.0}°", self.rotation_z), self.rotation_z != 0.0);
        let resp = theme::slider(ui, "rot_z", &mut self.rotation_z, -180.0..=180.0, 0.0, 1.0);
        if resp.drag_stopped() || (resp.changed() && !resp.dragged()) || resp.double_clicked() {
            self.set_model_rotation(self.rotation_z);
        }
        if let Some(i) = theme::cells(ui, &["−90°", "0°", "+90°"], None, true) {
            match i {
                0 => self.rotate_model_by(-90.0),
                1 => self.set_model_rotation(0.0),
                _ => self.rotate_model_by(90.0),
            }
        }
        if open {
            theme::param_row(ui, "CUSTOM", &format!("{:.2} MM", self.custom_r), tuned);
            let resp = theme::slider(ui, "res", &mut self.custom_r, 0.05..=1.0, nozzle / 2.0, 0.01);
            if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                self.resolution = Resolution::Custom(self.custom_r);
                self.rebuild_volume();
            }
            let b = render::budget(&self.rs.device);
            theme::readout(ui, "BUDGET", &fmt_mb(b.max_bytes), tok::INK);
            if let Some(msg) = self.doc.as_ref().and_then(|d| d.volume.downgrade.clone()) {
                ui.add(egui::Label::new(egui::RichText::new(format!("Auto-downgraded. {msg}")).font(Type::Body.font()).color(tok::WARN)).wrap());
            }
        }
        self.section_end(ui);
    }

    fn sec_visibility(&mut self, ui: &mut Ui) {
        let tuned = self.view.color_by != ColorBy::Filament || self.view.cut_highlight;
        let open = self.section_head(ui, 3, "VISIBILITY", tuned);
        let mut changed = false;
        if let Some(doc) = self.doc.as_ref().filter(|_| !self.assembly.shown) {
            let n = doc.scene.layer_count();
            let cur = self.view.max_layer.map_or(n, |m| m + 1);
            theme::param_row(ui, "LAYERS", &format!("1–{cur} OF {n}"), cur != n);
            let mut v = cur as f32;
            if theme::slider(ui, "layers", &mut v, 1.0..=n as f32, n as f32, 1.0).changed() {
                let l = v.round() as u32;
                self.view.max_layer = if l >= n { None } else { Some(l.saturating_sub(1)) };
                changed = true;
            }
        }
        for (label, f) in [("WIPE TOWER", Feature::WipeTower), ("SKIRT / BRIM", Feature::SkirtBrim), ("SUPPORTS", Feature::Support)] {
            let mut on = !self.view.is_hidden(f);
            if theme::toggle(ui, label, &mut on).changed() {
                self.view.set_hidden(f, !on);
                changed = true;
            }
        }
        if open {
            theme::hud(ui, "COLOUR BY", tok::MUTED);
            let sel = match self.view.color_by {
                ColorBy::Filament | ColorBy::Findings => 0,
                ColorBy::Feature => 1,
                ColorBy::LayerTime => 2,
            };
            if let Some(i) = theme::cells(ui, &["FILAMENT", "FEATURE", "LAYER TIME"], Some(sel), true) {
                self.view.color_by = [ColorBy::Filament, ColorBy::Feature, ColorBy::LayerTime][i];
                changed = true;
            }
            if theme::toggle(ui, "CUT-FACE HIGHLIGHT", &mut self.view.cut_highlight).changed() {
                changed = true;
            }
        }
        if changed {
            self.push_view();
        }
        self.section_end(ui);
    }

    fn sec_light(&mut self, ui: &mut Ui) {
        let defaults = self.setting.defaults();
        let o = *self.setting.options();
        let d = *defaults.options();
        let tuned = o.backlit || !o.reflections || (o.imperfections - d.imperfections).abs() > 1e-3;
        let open = self.section_head(ui, 4, "LIGHT", tuned);
        let dl = Light::default();
        theme::readout(
            ui,
            "AZIMUTH",
            &format!("{:.0}°", self.light.azimuth_deg),
            if (self.light.azimuth_deg - dl.azimuth_deg).abs() > 0.5 { tok::ACCENT_INK } else { tok::INK },
        );
        theme::readout(
            ui,
            "ELEVATION",
            &format!("{:.0}°", self.light.elevation_deg),
            if (self.light.elevation_deg - dl.elevation_deg).abs() > 0.5 { tok::ACCENT_INK } else { tok::INK },
        );
        theme::label(ui, "Shift-drag in the view to move the light.", Type::Body, tok::FAINT);
        if open {
            let s = self.setting.options_mut();
            theme::hud(ui, "BED PLATE", tok::MUTED);
            let sel = render::Plate::ALL.iter().position(|p| *p == s.plate);
            let labels: Vec<&str> = render::Plate::ALL.iter().map(|p| p.label()).collect();
            if let Some(i) = theme::cells(ui, &labels, sel, true) {
                s.plate = render::Plate::ALL[i];
            }
            theme::toggle(ui, "BACKLIT", &mut s.backlit);
            theme::toggle(ui, "REFLECTIONS", &mut s.reflections)
                .on_hover_text("Shiny non-metals (mat, plastic, the print) reflect their surroundings, not only the light");
            let mut pct = s.imperfections * 100.0;
            theme::param_row(ui, "IMPERFECTIONS", &format!("{pct:.0}%"), (s.imperfections - d.imperfections).abs() > 1e-3);
            theme::slider(ui, "imperfections", &mut pct, 0.0..=100.0, d.imperfections * 100.0, 5.0)
                .on_hover_text("Banding, strings, support scars, layer colour shifts, dust, fingerprints, overhang bloom");
            s.imperfections = pct / 100.0;
        }
        self.push_setting();
        self.section_end(ui);
    }

    fn sec_lens(&mut self, ui: &mut Ui) {
        let defaults = self.setting.defaults();
        let o = *self.setting.options();
        let d = *defaults.options();
        let tuned = o.lens.vignette != d.lens.vignette || (o.lens.vignette_strength - d.lens.vignette_strength).abs() > 1e-3;
        let open = self.section_head(ui, 5, "LENS", tuned);

        // Lens model.
        theme::param_row(ui, "LENS", "", false);
        let mut model = o.lens.model;
        theme::dropdown(ui, "lens_model", &mut model, &render::LensModel::ALL, |m| m.label().to_string());
        if model != o.lens.model {
            self.setting.options_mut().lens.model = model;
        }
        let note = if model == render::LensModel::None { "Fitted camera, no distortion." } else { "Full-frame equivalent; zoom moves the camera." };
        theme::label(ui, note, Type::Body, tok::FAINT);

        // Depth of field: on/off and strength (aperture radius).
        let s = self.setting.options_mut();
        theme::toggle(ui, "DEPTH OF FIELD", &mut s.lens.dof);
        theme::param_row(ui, "STRENGTH", &format!("{:.1} MM", s.lens.aperture_mm), (s.lens.aperture_mm - d.lens.aperture_mm).abs() > 1e-3);
        if theme::slider(ui, "aperture", &mut s.lens.aperture_mm, 0.0..=15.0, d.lens.aperture_mm, 0.1).changed() && s.lens.aperture_mm > 0.0 {
            s.lens.dof = true;
        }

        // What is in focus.
        theme::hud(ui, "FOCUS", tok::MUTED);
        let sel = if s.lens.focus.is_some() { 1 } else { 0 };
        if let Some(i) = theme::cells(ui, &["AUTO", "PICKED"], Some(sel), true) {
            if i == 0 {
                s.lens.focus = None;
            } else if s.lens.focus.is_none() {
                self.sv.pick_focus = true;
            }
        }
        let auto_target = if self.setting.def.manifest.camera.focus.eq_ignore_ascii_case("top") { "TOP OF THE PRINT" } else { "PRINT CENTRE" };
        let s = self.setting.options_mut();
        let target = match s.lens.focus {
            Some(p) => format!("{:.0}, {:.0}, {:.0} MM", p[0], p[1], p[2]),
            None => auto_target.to_string(),
        };
        theme::readout(ui, "ON", &target, if s.lens.focus.is_some() { tok::ACCENT_INK } else { tok::INK });
        let armed = self.sv.pick_focus;
        let w = ui.available_width();
        if theme::button(ui, if armed { "CLICK IN THE VIEW…" } else { "PICK IN VIEW" }, false, self.doc.is_some(), w).clicked() {
            self.sv.pick_focus = !armed;
        }
        let range = self
            .shown_scene()
            .map(|s| {
                let b = s.bounds().size();
                b[0].max(b[1]).max(b[2]).max(10.0)
            })
            .unwrap_or(50.0)
            .ceil();
        let s = self.setting.options_mut();
        let shift = s.lens.focus_shift_mm;
        theme::param_row(ui, "FOCUS SHIFT", &format!("{}{:.1} MM", if shift > 0.0 { "+" } else { "" }, shift), shift.abs() > 1e-3);
        theme::slider(ui, "focus_shift", &mut s.lens.focus_shift_mm, -range..=range, 0.0, 0.5);
        theme::label(ui, "Nearer ← → farther. Alt-click also focuses.", Type::Body, tok::FAINT);

        if open {
            let s = self.setting.options_mut();
            theme::toggle(ui, "VIGNETTE", &mut s.lens.vignette);
            theme::param_row(ui, "VIGNETTE STRENGTH", &format!("{:.2}", s.lens.vignette_strength), (s.lens.vignette_strength - 1.0).abs() > 1e-3);
            theme::slider(ui, "vig", &mut s.lens.vignette_strength, 0.0..=2.0, 1.0, 0.05);
        }
        self.push_setting();
        self.section_end(ui);
    }

    /// The look dropdown (always shown, next to SAVE IMAGE) and, in the advanced view, its strength.
    fn look_picker(&mut self, ui: &mut Ui, advanced: bool) {
        let defs = self.looks.all().to_vec();
        if defs.is_empty() {
            return;
        }
        let mut sel = defs.iter().position(|d| d.id.eq_ignore_ascii_case(&self.look)).unwrap_or(0);
        let resp_changed = theme::dropdown(ui, "look", &mut sel, &(0..defs.len()).collect::<Vec<_>>(), |i| format!("LOOK · {}", defs[*i].label));
        if resp_changed {
            self.look = defs[sel].id.clone();
        }
        if advanced && !defs[sel].look.is_identity() {
            let mut pct = self.look_strength * 100.0;
            theme::param_row(ui, "LOOK STRENGTH", &format!("{pct:.0}%"), self.look_strength < 1.0);
            if theme::slider(ui, "look_strength", &mut pct, 0.0..=100.0, 100.0, 5.0).changed() {
                self.look_strength = (pct / 100.0).clamp(0.0, 1.0);
            }
        }
    }

    fn sec_output(&mut self, ui: &mut Ui) {
        let tuned = self.samples != 512 || !self.denoise || !self.adaptive || !self.png_meta || self.look_strength < 1.0 || self.preview_fast;
        let open = self.section_head(ui, 6, "OUTPUT", tuned);
        let sel = match self.output {
            OutputSize::S1080 => 0,
            OutputSize::S2048 => 1,
            OutputSize::S4096 => 2,
            OutputSize::View => 3,
        };
        if let Some(i) = theme::cells(ui, &["1080", "2048", "4096", "VIEW"], Some(sel), true) {
            self.output = [OutputSize::S1080, OutputSize::S2048, OutputSize::S4096, OutputSize::View][i];
        }
        // The look may change the aspect (Phone 4:3, DSLR 3:2).
        let s = self.develop().framing(self.output_size()).size;
        theme::readout(ui, "IMAGE", &format!("{} × {} PX", s[0], s[1]), tok::INK);
        self.look_picker(ui, open);
        let w = ui.available_width();
        if let Some((f, text)) = self.export_progress() {
            theme::readout(ui, "RENDERING IMAGE", &text, tok::ACCENT_INK);
            theme::progress_bar(ui, f);
            if theme::button(ui, "CANCEL", false, true, w).on_hover_text("Stop rendering; nothing is saved (Esc)").clicked() {
                self.cancel_export();
            }
        } else if theme::button(ui, "SAVE IMAGE", true, self.doc.is_some(), w).clicked() {
            self.save_image();
        }
        if open {
            let mut sp = self.samples as f32;
            theme::param_row(ui, "SAMPLES", &format!("{}", self.samples), self.samples != 512);
            if theme::slider(ui, "spp", &mut sp, 64.0..=2048.0, 512.0, 64.0).changed() {
                self.samples = sp as u32;
            }
            theme::toggle(ui, "DENOISE", &mut self.denoise);
            theme::toggle(ui, "ADAPTIVE", &mut self.adaptive).on_hover_text(
                "Stop tracing 8 × 8 tiles whose luminance has converged: the same quality for less time at high sample counts. Off traces every tile to the full count.",
            );
            theme::toggle(ui, "PNG METADATA", &mut self.png_meta);
            theme::toggle(ui, "FAST PREVIEW (16 SPP)", &mut self.preview_fast).on_hover_text(
                "Stop the viewport's path tracing at 16 samples: noisier, but settles fast for testing. Saved images keep their own sample count.",
            );
        }
        self.section_end(ui);
    }

    // ---------------------------------------------------------------- main area (view page)

    fn main_view(&mut self, ui: &mut Ui) {
        let full = ui.max_rect().shrink(m::MARGIN);
        // Eyebrow row.
        let row = Rect::from_min_size(full.min, Vec2::new(full.width(), m::CONTROL_H));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
        // The eyebrow number follows the last section of the left column.
        let no = match self.page {
            Page::Camera => "03",
            Page::Simulation | Page::Optimize => "02",
            Page::Inspect => "04",
            _ => "06",
        };
        theme::eyebrow(&mut c, "RENDER");
        let mut rc = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if self.page != Page::Inspect && (!self.assembly.shown || self.calibrating) {
            let tabs = [Tab::View, Tab::Layers];
            let tsel = if self.page == Page::Simulation && self.calibrating { None } else { tabs.iter().position(|t| *t == self.tab) };
            if let Some(i) = theme::cells(&mut rc, &["VIEW", "LAYERS"], tsel, false) {
                self.tab = tabs[i];
                self.calibrating = false;
            }
            rc.add_space(12.0);
        }
        // Scenes: cells for up to four, a dropdown beyond that.
        let defs: Vec<std::sync::Arc<SettingDef>> = self.catalog.all().to_vec();
        let ksel = defs.iter().position(|d| d.id == self.setting.id());
        if defs.len() <= 4 {
            let labels: Vec<&str> = defs.iter().map(|d| d.label.as_str()).collect();
            if let Some(i) = theme::cells(&mut rc, &labels, ksel, false) {
                self.set_scene(defs[i].clone());
            }
        } else {
            let (r, _) = rc.allocate_exact_size(Vec2::new(200.0, m::CONTROL_H), Sense::hover());
            let mut dc = rc.new_child(egui::UiBuilder::new().max_rect(r));
            let mut cur = ksel.unwrap_or(0);
            let idx: Vec<usize> = (0..defs.len()).collect();
            if theme::dropdown(&mut dc, "scene_pick", &mut cur, &idx, |i| defs[*i].label.clone()) {
                self.set_scene(defs[cur].clone());
            }
        }
        if self.doc.as_ref().is_some_and(|d| d.assembly.is_some()) {
            rc.add_space(12.0);
            if let Some(i) = theme::cells(&mut rc, &["PLATES", "ASSEMBLY"], Some(usize::from(self.assembly.shown)), false) {
                self.show_assembly(i == 1);
            }
        }
        // Without a print there is nothing to show but the way into the calibration.
        let no_print = self.doc.is_none() && self.load.is_none() && !self.assembly.shown;
        if self.page == Page::Simulation && (self.calibrating || no_print) {
            let rect = Rect::from_min_max(Pos2::new(full.min.x, row.max.y + 12.0), full.max);
            if calibrate::show(ui, rect, &mut self.wizard, &mut self.calibrating, &mut self.sim.config, &mut self.prefs) {
                self.sim.switch(true);
                self.sim_changed(true);
                self.calibrating = false;
            }
            return;
        }
        // Viewport.
        let hint_h = 22.0;
        let vrect = Rect::from_min_max(Pos2::new(full.min.x, row.max.y + 12.0), Pos2::new(full.max.x, full.max.y - hint_h));
        let ppp = ui.ctx().pixels_per_point();
        self.viewport_px = [(vrect.width() * ppp) as u32, (vrect.height() * ppp) as u32];
        ui.painter().rect_filled(vrect, 0.0, tok::SUNKEN);
        let tab = self.shown_tab();
        let side_w = match tab {
            Tab::Layers if self.doc.is_some() => 46.0,
            _ => 0.0,
        };
        let img_rect = Rect::from_min_max(vrect.min, Pos2::new(vrect.max.x - side_w, vrect.max.y));
        if let Some(scene) = self.shown_scene().cloned() {
            self.sv.max_samples = self.preview_samples();
            // The still image needs the GPU; keep the last viewport image meanwhile.
            self.sv.paused = self.export.is_some();
            self.sv.denoise = true;
            #[cfg(test)]
            {
                self.picture = Some(img_rect);
            }
            let mut lamp = self.lamp();
            let r = self.sv.show_in(ui, img_rect, &scene, &mut self.camera, lamp.as_mut().unwrap_or(&mut self.light));
            // The setting of the INSPECT page is not the user's.
            if r.focused.is_some() && self.page != Page::Inspect {
                self.setting = scene.setting();
                self.push_setting();
            }
            if self.page == Page::Inspect {
                self.inspect_view(ui, img_rect, &scene, &r.response);
            } else if let Some(h) = r.hover
                && ui.input(|i| i.pointer.is_still())
            {
                let fname = self.filaments.get(h.filament as usize).map(|f| f.name.clone()).unwrap_or_default();
                let part = h.part.and_then(|i| self.doc.as_ref()?.assembly.as_ref()?.parts.get(i as usize));
                let part = part.map(|p| format!("{} · ", p.name.to_uppercase())).unwrap_or_default();
                r.response.on_hover_ui_at_pointer(|ui| {
                    let text = format!("{part}LAYER {} · {} · {}", h.layer + 1, h.feature.label(), fname.to_uppercase());
                    theme::label(ui, &text, Type::Hud, tok::INK);
                });
            }
            if tab == Tab::Layers {
                self.layer_rail(ui, Rect::from_min_max(Pos2::new(img_rect.max.x, vrect.min.y), vrect.max));
            }
            // Icon buttons in the view's top-right corner.
            let layers = !self.assembly.shown && self.page != Page::Inspect;
            let w = if !layers { m::CONTROL_H } else { 2.0 * m::CONTROL_H + 8.0 };
            let ir = Rect::from_min_size(Pos2::new(img_rect.max.x - 12.0 - w, img_rect.min.y + 12.0), Vec2::new(w, m::CONTROL_H));
            let mut ic = ui.new_child(egui::UiBuilder::new().max_rect(ir).layout(egui::Layout::left_to_right(egui::Align::Center)));
            if layers && theme::icon_button(&mut ic, Icon::Layers, "Layers").clicked() {
                self.tab = if self.tab == Tab::Layers { Tab::View } else { Tab::Layers };
            }
            if theme::icon_button(&mut ic, Icon::Fit, "Hero camera (Home)").clicked() {
                self.camera = Camera::hero_for(&self.setting.def);
            }
        } else if self.assembly.shown {
            theme::text_at(ui, img_rect.center(), Align2::CENTER_CENTER, "Reading the plates…", Type::Display(26), tok::INK_STRONG);
        } else {
            self.empty_state(ui, img_rect);
        }
        // Hint line.
        let hint = "DRAG ORBITS · SHIFT-DRAG MOVES THE LIGHT · RIGHT-DRAG PANS · SCROLL ZOOMS · ALT-CLICK FOCUSES · DOUBLE-CLICK RESETS";
        let hint = match (self.page, self.inspect.selected) {
            (Page::Inspect, None) => {
                "CLICK A RING TO LOOK AT IT · N / P NEXT AND PREVIOUS · POINT AT A LINE TO MEASURE IT · DRAG ORBITS · SCROLL ZOOMS"
            }
            (Page::Inspect, Some(_)) => "N / P NEXT AND PREVIOUS · X CUTS IT OPEN · ESC GOES BACK · POINT AT A LINE TO MEASURE IT · DRAG ORBITS",
            _ => hint,
        };
        let hint = theme::truncated(ui, hint, Type::Hud, full.width());
        theme::text_at(ui, Pos2::new(full.min.x, full.max.y - hint_h * 0.5 + 4.0), Align2::LEFT_CENTER, &hint, Type::Hud, tok::FAINT);
    }

    fn layer_rail(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(doc) = &self.doc else { return };
        let n = doc.scene.layer_count().max(1);
        let cur = self.view.max_layer.map_or(n, |m| m + 1);
        let track = Rect::from_min_max(Pos2::new(rect.center().x - 1.0, rect.min.y + 34.0), Pos2::new(rect.center().x + 1.0, rect.max.y - 34.0));
        let resp = ui.interact(rect, ui.scope_id().with("layer_rail"), Sense::click_and_drag());
        if (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let t = ((track.max.y - p.y) / track.height()).clamp(0.0, 1.0);
            let l = ((t * (n - 1) as f32).round() as u32 + 1).clamp(1, n);
            self.view.max_layer = if l >= n { None } else { Some(l - 1) };
            self.push_view();
        }
        if resp.double_clicked() {
            self.view.max_layer = None;
            self.push_view();
        }
        let y = track.max.y - (cur - 1) as f32 / (n - 1).max(1) as f32 * track.height();
        let p = ui.painter();
        p.rect_filled(track, 0.0, tok::LINE_STRONG);
        p.rect_filled(Rect::from_min_max(Pos2::new(track.min.x, y), track.max), 0.0, tok::ACCENT);
        p.rect_filled(
            Rect::from_center_size(Pos2::new(track.center().x, y), Vec2::new(18.0, 10.0)),
            0.0,
            if resp.hovered() { tok::INK_STRONG } else { tok::INVERT_BG },
        );
        theme::text_at(ui, Pos2::new(rect.center().x, rect.min.y + 14.0), Align2::CENTER_CENTER, &format!("{cur}"), Type::Hud, tok::OVERLAY);
        theme::text_at(ui, Pos2::new(rect.center().x, rect.max.y - 14.0), Align2::CENTER_CENTER, "1", Type::Hud, tok::FAINT);
    }

    fn empty_state(&mut self, ui: &mut Ui, rect: Rect) {
        let c = rect.center();
        let loading = self.load.as_ref().map(|j| j.progress());
        theme::text_at(ui, Pos2::new(c.x, c.y - 40.0), Align2::CENTER_CENTER, "Drop a G-code file", Type::Display(26), tok::INK_STRONG);
        theme::text_at(ui, Pos2::new(c.x, c.y - 6.0), Align2::CENTER_CENTER, "or open one · .gcode · .gcode.3mf · .lens", Type::Body, tok::MUTED);
        let bw = theme::text_size(ui, "OPEN", Type::Label).x + 2.0 * m::BUTTON_PAD;
        let br = Rect::from_center_size(Pos2::new(c.x, c.y + 40.0), Vec2::new(bw, m::CONTROL_H));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br));
        if theme::button(&mut child, "OPEN", false, true, 0.0).clicked() {
            self.open_dialog();
        }
        if let Some((stage, f)) = loading {
            theme::text_at(ui, Pos2::new(c.x, c.y + 84.0), Align2::CENTER_CENTER, &format!("{stage} {:.0}%", f * 100.0), Type::Hud, tok::ACCENT_INK);
        }
    }

    // ---------------------------------------------------------------- simulation page

    fn left_simulation(&mut self, ui: &mut Ui) {
        let was_on = self.sim.is_on();
        let advanced = self.prefs.advanced;
        let panel = simulator::Panel {
            sim: &mut self.sim,
            edit: &mut self.sim_edit,
            calibrating: &mut self.calibrating,
            wizard: &mut self.wizard,
            prefs: &mut self.prefs,
            advanced,
        };
        if simulator::panel(ui, ui.max_rect(), panel) {
            self.sim_changed(was_on);
        }
    }

    // ---------------------------------------------------------------- optimize page

    /// Tells the user something in a popup, and keeps it in the footer.
    fn tell(&mut self, title: &str, text: String) {
        self.error("ERROR", text.clone());
        self.notice = Some([title.to_string(), text]);
    }

    fn left_optimize(&mut self, ui: &mut Ui) {
        let open = self.doc.as_ref().map(|d| (d.name.clone(), d.source.clone(), d.plate.unwrap_or(1)));
        match optimize::panel(ui, &mut self.optimize, &open) {
            Some(optimize::Action::Choose) => self.choose_project(),
            Some(optimize::Action::Start) => {
                self.optimize.start(open, crate::bambu::Bambu::find(), &self.sim.config, self.repaint.clone());
            }
            Some(optimize::Action::Cancel) => {
                if let Some(j) = &self.optimize.job {
                    j.cancel.cancel();
                }
            }
            Some(optimize::Action::Save | optimize::Action::Open(_)) | None => {}
        }
    }

    fn main_optimize(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect().shrink(m::MARGIN);
        match optimize::main(ui, rect, &self.optimize) {
            Some(optimize::Action::Save) => self.save_optimized(),
            Some(optimize::Action::Open(path)) => {
                self.open(path, None);
                self.page = Page::View;
            }
            _ => {}
        }
    }

    fn choose_project(&mut self) {
        if self.headless {
            return;
        }
        let Some(path) = rfd::FileDialog::new().add_filter("Bambu Studio project", &["3mf"]).pick_file() else { return };
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let read = std::fs::read(&path).map_err(|e| format!("Couldn't read {name}: {e}."));
        if let Err(e) = read.and_then(|bytes| self.optimize.choose(name, bytes)) {
            self.tell("THIS PROJECT CAN'T BE USED", e);
        }
    }

    fn save_optimized(&mut self) {
        let Some(found) = self.optimize.found.as_ref().filter(|_| !self.headless) else { return };
        let dialog = rfd::FileDialog::new().add_filter("Bambu Studio project", &["3mf"]).set_file_name(self.optimize.file_name());
        let Some(path) = dialog.save_file() else { return };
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

    fn left_library(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Frame::NONE.inner_margin(egui::Margin::symmetric(m::MARGIN as i8, 0)).show(ui, |ui| {
                ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
                ui.add_space(18.0);
                theme::eyebrow(ui, "LIBRARY");
                ui.add_space(12.0);
                for (i, f) in self.library.filaments.clone().iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                    let sel = i == self.lib_sel;
                    let marked = self.lib_marked.contains(&i);
                    if sel || marked {
                        ui.painter().rect_filled(r, 0.0, tok::SUNKEN);
                        if sel {
                            ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(2.0, r.height())), 0.0, tok::ACCENT);
                        }
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r, 0.0, tok::SUNKEN);
                    }
                    theme::swatch(ui, Rect::from_min_size(Pos2::new(r.min.x + 8.0, r.min.y + 7.0), Vec2::splat(20.0)), color32(f.color));
                    let n = theme::truncated(ui, &f.name, Type::Body, r.width() - 110.0);
                    theme::text_at(
                        ui,
                        Pos2::new(r.min.x + 38.0, r.center().y),
                        Align2::LEFT_CENTER,
                        &n,
                        Type::Body,
                        if sel || marked { tok::INK_STRONG } else { tok::INK },
                    );
                    theme::text_at(
                        ui,
                        Pos2::new(r.max.x - 4.0, r.center().y),
                        Align2::RIGHT_CENTER,
                        &format!("TD {:.2}", f.td_mm),
                        Type::Hud,
                        tok::FAINT,
                    );
                    if resp.clicked() {
                        let (cmd, shift) = ui.ctx().input(|i| (i.modifiers.command, i.modifiers.shift));
                        let (sel, marked) = marked_after_click(self.lib_sel, &self.lib_marked, i, cmd, shift);
                        self.lib_sel = sel;
                        self.lib_marked = marked;
                        if let Some(f) = self.library.filaments.get(sel) {
                            self.lib_hex = f.hex();
                        }
                    }
                    resp.on_hover_cursor(CursorIcon::PointingHand);
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if theme::button(ui, "NEW", false, true, 0.0).clicked() {
                        self.library.filaments.push(Filament::from_color("New filament", [200, 200, 200]));
                        self.lib_sel = self.library.filaments.len() - 1;
                        self.lib_hex = "#C8C8C8".into();
                        self.lib_marked.clear();
                        self.lib_dirty = true;
                    }
                    if theme::button(ui, "DELETE", false, !self.library.filaments.is_empty(), 0.0).clicked() && !self.library.filaments.is_empty() {
                        self.library.filaments.remove(self.lib_sel.min(self.library.filaments.len() - 1));
                        self.lib_sel = self.lib_sel.saturating_sub(1);
                        self.lib_marked.clear();
                        self.lib_dirty = true;
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if theme::button(ui, "IMPORT", false, true, 0.0).clicked() {
                        self.import_dialog();
                    }
                    let n = self.lib_marked.len().max(1);
                    let label = if n > 1 { format!("EXPORT {n}") } else { "EXPORT".to_string() };
                    if theme::button(ui, &label, false, !self.library.filaments.is_empty(), 0.0).clicked() {
                        self.export_library();
                    }
                });
                ui.add_space(6.0);
                let hint = if self.is_mac {
                    "⌘-click or Shift-click chooses several to export."
                } else {
                    "Ctrl-click or Shift-click chooses several to export."
                };
                theme::label(ui, hint, Type::Body, tok::FAINT);
                ui.add_space(24.0);
            });
        });
    }

    fn main_library(&mut self, ui: &mut Ui) {
        let full = ui.max_rect().shrink(m::MARGIN);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(full).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut c;
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        theme::eyebrow(ui, "EDITOR");
        ui.add_space(12.0);
        if self.library.filaments.is_empty() {
            theme::label(ui, "The library is empty.", Type::Body, tok::MUTED);
            return;
        }
        let i = self.lib_sel.min(self.library.filaments.len() - 1);
        let col = 420.0f32.min(full.width() * 0.5);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(col);
                let f = &mut self.library.filaments[i];
                theme::hud(ui, "NAME", tok::MUTED);
                if theme::text_input(ui, &mut f.name, col, false).changed() {
                    self.lib_dirty = true;
                }
                theme::hud(ui, "COLOUR", tok::MUTED);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(m::CONTROL_H), Sense::hover());
                    theme::swatch(ui, r, color32(f.color));
                    if theme::text_input(ui, &mut self.lib_hex, 120.0, true).changed()
                        && let Some(c) = optics::parse_hex(&self.lib_hex)
                    {
                        f.color = c;
                        self.lib_dirty = true;
                    }
                    let mut rgb = f.color;
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        f.color = rgb;
                        self.lib_hex = optics::to_hex(rgb);
                        self.lib_dirty = true;
                    }
                });
                theme::param_row(ui, "TD", &format!("{:.2} MM{}", f.td_mm, if f.td_estimated { " · ESTIMATED" } else { "" }), f.td_estimated);
                let est = td_estimate(f.color, f.surface);
                if theme::slider(ui, "lib_td", &mut f.td_mm, td_range(f.surface), est, 0.05).changed() {
                    f.td_estimated = false;
                    self.lib_dirty = true;
                }
                theme::hud(ui, "SURFACE", tok::MUTED);
                let sel = Surface::ALL.iter().position(|s| *s == f.surface);
                let labels: Vec<&str> = Surface::ALL.iter().map(|s| s.label()).collect();
                if let Some(k) = theme::cells(ui, &labels, sel, true) {
                    f.surface = Surface::ALL[k];
                    self.lib_dirty = true;
                }
                let src = f.source.clone().unwrap_or_else(|| "user".into());
                theme::readout(ui, "SOURCE", &src.to_uppercase(), tok::INK);
                theme::label(ui, "TD: the thickness at which 5% of the light still gets through.", Type::Body, tok::FAINT);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let can = self.lib_dirty && self.library_path.is_some();
                    if theme::button(ui, "SAVE LIBRARY", true, can, 0.0).clicked() {
                        let _ = self.save_library(); // the footer says how it went
                    }
                    if self.lib_dirty {
                        theme::hud(ui, "UNSAVED CHANGES", tok::WARN);
                    }
                });
            });
            ui.add_space(32.0);
            ui.vertical(|ui| {
                theme::hud(ui, "LAYER WEDGE", tok::MUTED);
                let f = self.library.filaments[i].clone();
                // Twelve layers have to fit beside the editor, in the smallest window too.
                let cell = (ui.available_width() / 12.0).floor().min(30.0);
                for (label, under) in [("OVER BLACK", [0.0f32; 3]), ("OVER WHITE", [1.0f32; 3])] {
                    theme::hud(ui, label, tok::FAINT);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(cell * 12.0, cell), Sense::hover());
                    for k in 0..12 {
                        let t = (k + 1) as f32 * 0.2;
                        let c = optics::column_color(&[(&f, t)], under);
                        let s = optics::linear_to_srgb8(c);
                        let rr = Rect::from_min_size(Pos2::new(r.min.x + k as f32 * cell, r.min.y), Vec2::splat(cell));
                        ui.painter().rect_filled(rr, 0.0, color32(s));
                    }
                    ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, tok::LINE_STRONG), StrokeKind::Inside);
                }
                let (r, _) = ui.allocate_exact_size(Vec2::new(cell * 12.0, 14.0), Sense::hover());
                for k in [0usize, 4, 8, 11] {
                    theme::text_at(
                        ui,
                        Pos2::new(r.min.x + (k as f32 + 0.5) * cell, r.center().y),
                        Align2::CENTER_CENTER,
                        &format!("{}", k + 1),
                        Type::Hud,
                        tok::FAINT,
                    );
                }
                let note = egui::RichText::new("Layers of 0.20 mm, computed with the optics model.").font(Type::Body.font()).color(tok::FAINT);
                ui.add(egui::Label::new(note).wrap());
            });
        });
    }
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
}
