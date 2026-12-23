//! The print simulation (`layerlens-simulate`): its config file, and scenes that show the simulated beads.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use layerlens_beads::{self as beads, Bead, BeadPrint, BuildOptions, Bvh, Group};
use layerlens_gcode::{Cancel, Progress, Toolpaths};
use layerlens_optics::Filament;
use layerlens_render::{Scene, Setting, wgpu};
use layerlens_simulate::{self as simulate, Laying, config::SimConfig};
use layerlens_voxel::Volume;

use crate::inspect::Inspection;

/// The simulation as the app holds it: the switch, the config and the file it came from.
#[derive(Clone, Debug, Default)]
pub struct Sim {
    /// Whether the print is shown simulated.
    pub on: bool,
    pub config: SimConfig,
    /// The config file (`--sim`), watched for changes.
    pub file: Option<PathBuf>,
    /// What is wrong with the file, if anything.
    pub problem: Option<String>,
    /// Asked for with `--sim`: a `.lens` scene does not replace it.
    pub asked: bool,
    modified: Option<SystemTime>,
    /// The file on disk could not be read, so it must not be overwritten.
    unreadable: bool,
}

impl Sim {
    /// Switched on, with the config of `file`. Also returns what had to be repaired in it.
    pub fn from_file(file: &Path) -> Result<(Sim, Vec<String>), String> {
        let modified = modified(file);
        let (config, warnings) = read(file)?;
        Ok((Sim { on: true, config, file: Some(file.to_path_buf()), asked: true, modified, ..Default::default() }, warnings))
    }

    /// From `--sim FILE` and `--no-sim`, which wins. Repairs are printed to stderr.
    pub fn from_flags(file: Option<&str>, off: bool) -> Result<Sim, String> {
        let Some(file) = file else { return Ok(Sim::default()) };
        let (mut sim, warnings) = Sim::from_file(Path::new(file))?;
        for w in &warnings {
            eprintln!("{file}: {w}");
        }
        sim.on = !off;
        Ok(sim)
    }

    /// With the app's own config file, which the first change creates and whose `enabled` remembers the switch: off
    /// without a file. A bad file is reported in [`Sim::problem`].
    pub fn from_app_file(file: PathBuf) -> Sim {
        let mut sim = Sim { on: true, file: Some(file), ..Default::default() };
        sim.config.enabled = false;
        let _ = sim.reload_changed(); // not there yet: the defaults
        sim
    }

    /// Writes the config to its file. A failure is kept in [`Sim::problem`].
    pub fn save(&mut self) {
        let Some(file) = self.file.clone() else { return };
        // The next `reload_changed` reads what someone else wrote.
        if self.unreadable || modified(&file) != self.modified {
            self.problem.get_or_insert_with(|| format!("{} changed on disk; nothing was saved.", file.display()));
            return;
        }
        let dir = file.parent().map_or(Ok(()), std::fs::create_dir_all);
        self.problem =
            dir.and_then(|()| std::fs::write(&file, self.config.to_json() + "\n")).err().map(|e| format!("Couldn't save the config: {e}."));
        self.modified = modified(&file);
    }

    /// Reads the file again if it changed on disk: `None` when it did not. A bad file keeps the last good config.
    pub fn reload_changed(&mut self) -> Option<Result<Vec<String>, String>> {
        let file = self.file.as_deref()?;
        let now = modified(file);
        if now.is_none() || now == self.modified {
            return None;
        }
        self.modified = now;
        let result = read(file);
        self.unreadable = result.is_err();
        self.problem = result.as_ref().err().map(|e| format!("{e}. Changes are not saved until the file is fixed."));
        Some(result.map(|(config, warnings)| {
            self.config = config;
            warnings
        }))
    }

    /// Whether the print is shown simulated: the switch and the config's own `enabled`.
    pub fn is_on(&self) -> bool {
        self.on && self.config.enabled
    }

    /// Turns the simulation on or off, also in the config, so that the file remembers it.
    pub fn switch(&mut self, on: bool) {
        self.on = on;
        self.config.enabled = on;
    }

    /// The config to build with, or `None` for the plain voxel print.
    pub fn active(&self) -> Option<SimConfig> {
        self.is_on().then(|| self.config.clone())
    }
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

fn read(file: &Path) -> Result<(SimConfig, Vec<String>), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("couldn't read {}: {e}", file.display()))?;
    SimConfig::from_json(&text).map_err(|e| format!("{}: {e}", file.display()))
}

/// Simulates `paths`, which must be unrotated (the simulation needs the machine's axes), then turns the beads the
/// way [`Toolpaths::rotate_z`] turns the toolpaths.
pub fn print(paths: &Toolpaths, config: &SimConfig, rotation_deg: f32, progress: &dyn Progress, cancel: &Cancel) -> Result<BeadPrint, String> {
    print_live(paths, config, rotation_deg, progress, cancel, &mut |_| ())
}

/// Like [`print`]; `show` sees every layer while it grows, not turned yet.
pub fn print_live(
    paths: &Toolpaths,
    config: &SimConfig,
    rotation_deg: f32,
    progress: &dyn Progress,
    cancel: &Cancel,
    show: &mut dyn FnMut(Laying),
) -> Result<BeadPrint, String> {
    let mut print = simulate::simulate_live(paths, config, progress, cancel, show).map_err(|e| e.to_string())?;
    let [cx, cy, _] = paths.model_bounds.center();
    print.rotate_z([cx, cy], rotation_deg.to_radians());
    Ok(print)
}

/// The GPU and the look a scene is built with.
pub struct Target<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub filaments: &'a [Filament],
    pub setting: Setting,
}

impl Target<'_> {
    /// A scene of a simulated print that was looked over.
    pub fn inspected(self, volume: Arc<Volume>, found: &Inspection) -> Scene {
        let empty = Bvh::default();
        let bvh = found.prints.first().map_or(&empty, |p| &*p.bvh);
        Scene::with_beads(self.device, self.queue, volume, bvh, self.filaments, self.setting)
    }

    /// A scene of the simulated beads, or of the plain voxels without them.
    pub fn scene(self, volume: Arc<Volume>, print: Option<&BeadPrint>, cancel: &Cancel) -> Result<Scene, String> {
        let Some(print) = print else {
            return Ok(Scene::from_arc(self.device, self.queue, volume, self.filaments, self.setting));
        };
        let bvh = beads::build(print, &beads::BuildOptions::default(), cancel).ok_or("cancelled")?;
        Ok(Scene::with_beads(self.device, self.queue, volume, &bvh, self.filaments, self.setting))
    }
}

/// A print on the screen while it is simulated. Finished groups of layers keep their trees, so showing it again costs
/// little more than the layers that are new.
pub struct Growing<'a> {
    device: &'a wgpu::Device,
    /// The scene without the print.
    empty: Scene,
    /// Turns the print about this point, by radians.
    turn: ([f32; 2], f32),
    layers: Vec<Vec<Bead>>,
    groups: Vec<Group>,
    /// Groups that got beads since they were built.
    changed: Vec<bool>,
    last: Instant,
    cost: Duration,
}

impl<'a> Growing<'a> {
    /// The shortest time between two pictures.
    const PAUSE: Duration = Duration::from_millis(100);

    pub fn new(device: &'a wgpu::Device, empty: Scene, paths: &Toolpaths, rotation_deg: f32) -> Self {
        let [cx, cy, _] = paths.model_bounds.center();
        let layers = paths.layers.len();
        let groups = layers.div_ceil(BuildOptions::default().group_layers.max(1) as usize);
        Growing {
            device,
            empty,
            turn: ([cx, cy], rotation_deg.to_radians()),
            layers: vec![Vec::new(); layers],
            groups: vec![Group::default(); groups],
            changed: vec![false; groups],
            last: Instant::now(),
            cost: Duration::ZERO,
        }
    }

    /// Takes the beads in, and gives a new picture if it is time for one: at most a quarter of the time goes into them.
    pub fn add(&mut self, laying: &Laying) -> Option<Scene> {
        let opts = BuildOptions::default();
        let step = opts.group_layers.max(1) as usize;
        let own = laying.layer / step;
        if laying.complete {
            self.layers[laying.layer].extend_from_slice(laying.beads);
        }
        self.changed[own] = true;
        if self.last.elapsed() < Self::PAUSE.max(3 * self.cost) {
            return None;
        }
        let start = Instant::now();
        for g in (0..self.groups.len()).filter(|g| std::mem::take(&mut self.changed[*g])).collect::<Vec<_>>() {
            let end = ((g + 1) * step).min(self.layers.len());
            let mut beads = self.layers[g * step..end].concat();
            if g == own && !laying.complete {
                beads.extend_from_slice(laying.beads);
                self.changed[g] = true; // these come again
            }
            let mut print = BeadPrint { beads, ..Default::default() };
            print.rotate_z(self.turn.0, self.turn.1);
            self.groups[g] = beads::build_group(&print.beads, &opts);
        }
        let scene = self.empty.with_other_beads(self.device, &beads::assemble(&self.groups));
        self.last = Instant::now();
        self.cost = start.elapsed();
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use layerlens_gcode::HeaderFilaments;

    fn file(name: &str, text: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("layerlens-sim-{}-{name}.json", std::process::id()));
        std::fs::write(&path, text).expect("write");
        path
    }

    #[test]
    fn flags_choose_the_simulation() {
        let path = file("flags", r#"{"effects": {"ghosting": 2}}"#);
        let name = path.to_str().expect("utf-8");
        assert!(Sim::from_flags(None, false).expect("none").active().is_none());
        assert_eq!(Sim::from_flags(Some(name), false).expect("on").active().expect("active").effects.ghosting, 2.0);
        assert!(Sim::from_flags(Some(name), true).expect("off").active().is_none());
        assert!(Sim::from_flags(Some("/no/such/file.json"), false).is_err());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_changed_file_is_read_again_and_a_bad_one_keeps_the_config() {
        let path = file("reload", r#"{"effects": {"ghosting": 2}}"#);
        let (mut sim, _) = Sim::from_file(&path).expect("read");
        assert!(sim.reload_changed().is_none());
        std::fs::write(&path, r#"{"effects": {"ghosting": 3}}"#).expect("write");
        sim.modified = None; // the clock of the file system may be too coarse to see the change
        assert!(sim.reload_changed().expect("changed").is_ok());
        assert_eq!(sim.config.effects.ghosting, 3.0);
        std::fs::write(&path, "{").expect("write");
        sim.modified = None;
        assert!(sim.reload_changed().expect("changed").is_err());
        assert_eq!(sim.config.effects.ghosting, 3.0);
        // The broken file is the user's to fix: it is not overwritten.
        sim.save();
        assert!(sim.problem.is_some());
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "{");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_saved_config_reads_back_and_is_not_a_change() {
        let path = std::env::temp_dir().join(format!("layerlens-sim-{}-save", std::process::id())).join("simulation.json");
        let mut sim = Sim::from_app_file(path.clone());
        assert!(!sim.is_on() && sim.problem.is_none() && !path.exists());
        sim.config.effects.ghosting = 0.3;
        sim.save();
        assert_eq!(sim.problem, None);
        assert!(sim.reload_changed().is_none());
        let again = Sim::from_app_file(path.clone());
        assert!(again.config == sim.config && !again.is_on(), "a changed setting alone turns nothing on");
        for on in [true, false] {
            sim.switch(on);
            sim.save();
            assert_eq!(Sim::from_app_file(path.clone()).is_on(), on);
        }
        let _ = std::fs::remove_dir_all(path.parent().expect("folder"));
    }

    /// A print grows in pictures: every new one has more plastic, and the last layers are on top.
    #[test]
    fn the_print_grows_on_the_screen() {
        let Ok((device, queue)) = layerlens_render::headless_device() else { return };
        let mut g = String::from("; nozzle_diameter = 0.4\nG90\nM83\n");
        for l in 1..=60 {
            let z = l as f32 * 0.2;
            g += &format!(";LAYER_CHANGE\n;Z:{z:.1}\n;HEIGHT:0.2\n;TYPE:Outer wall\n;WIDTH:0.45\nG1 Z{z:.1} F3000\n");
            g += "G1 X10 Y10 F6000\nG1 X30 Y10 E0.7 F3000\nG1 X30 Y30 E0.7\nG1 X10 Y30 E0.7\nG1 X10 Y10 E0.7\n";
        }
        let (cancel, opts) = (Cancel::new(), layerlens_gcode::Options { motion_log: true, ..Default::default() });
        let paths = layerlens_gcode::read_bytes(g.as_bytes(), &opts, &(), &cancel).expect("parses");
        let budget = layerlens_render::budget(&device);
        let volume = layerlens_voxel::build_with(&paths, layerlens_voxel::Resolution::Draft, &budget, &Default::default(), &(), &cancel);
        let volume = Arc::new(volume.expect("voxels"));
        let filaments = paths.header_filaments(&layerlens_optics::Library::builtin());
        let target = Target { device: &device, queue: &queue, filaments: &filaments, setting: Setting::studio() };
        let empty = target.scene(volume, Some(&BeadPrint::default()), &cancel).expect("a scene");
        let mut dark = Vec::new();
        let still = |scene: &Scene| {
            let opts = layerlens_render::Still { samples: 8, denoise: false, adaptive: false };
            let camera = layerlens_render::Camera::hero(scene);
            layerlens_render::still(&device, &queue, scene, &camera, &Default::default(), [96, 96], opts).expect("a picture")
        };
        let plate = still(&empty);
        let mut grows = Growing::new(&device, empty, &paths, 30.0);
        print_live(&paths, &SimConfig::default(), 30.0, &(), &cancel, &mut |laying| {
            grows.last = Instant::now() - Duration::from_secs(9); // time for a picture
            if let Some(scene) = grows.add(&laying)
                && laying.layer % 20 == 19
            {
                let now = still(&scene);
                dark.push(now.pixels.iter().zip(&plate.pixels).filter(|(a, b)| a != b).count());
            }
        })
        .expect("simulates");
        assert!(dark.len() == 3 && dark[0] > 50 && dark.windows(2).all(|w| w[1] > w[0]), "{dark:?}");
    }
}
