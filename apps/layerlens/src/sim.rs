//! The print simulation (`layerlens-simulate`): its config file, and scenes that show the simulated beads.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use layerlens_beads::{self as beads, BeadPrint};
use layerlens_gcode::{Cancel, Progress, Toolpaths};
use layerlens_optics::Filament;
use layerlens_render::{Scene, Setting, wgpu};
use layerlens_simulate::{self as simulate, config::SimConfig};
use layerlens_voxel::Volume;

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
    let mut print = simulate::simulate(paths, config, progress, cancel).map_err(|e| e.to_string())?;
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
    /// A scene of the simulated beads, or of the plain voxels without them.
    pub fn scene(self, volume: Arc<Volume>, print: Option<&BeadPrint>, cancel: &Cancel) -> Result<Scene, String> {
        let Some(print) = print else {
            return Ok(Scene::from_arc(self.device, self.queue, volume, self.filaments, self.setting));
        };
        let bvh = beads::build(print, &beads::BuildOptions::default(), cancel).ok_or("cancelled")?;
        Ok(Scene::with_beads(self.device, self.queue, volume, &bvh, self.filaments, self.setting))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
