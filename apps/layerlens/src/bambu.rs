//! Bambu Studio, used as a slicer from its command line: where it is, and slicing a plate with it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use layerlens_gcode::Cancel;
use layerlens_optimize::{Sliced, Slicer};

/// What the user is told when it is missing.
pub const MISSING: &str = "Bambu Studio must be installed: the optimization slices the part again with every setting it tries. \
Install it from bambulab.com/download or as a flatpak (com.bambulab.BambuStudio), then start again.";

/// Names a program that is not where LayerLens looks.
const OWN: &str = "LAYERLENS_BAMBU_STUDIO";
const FLATPAK: &str = "com.bambulab.BambuStudio";

/// How it is started.
#[derive(Clone, Debug, PartialEq)]
enum Way {
    Program(PathBuf),
    /// Sees only the folders it is given.
    Flatpak,
    /// Sees only its own folder.
    Snap(PathBuf),
}

/// An installed Bambu Studio.
#[derive(Clone, Debug, PartialEq)]
pub struct Bambu(Way);

impl Bambu {
    /// Looks for it: the program named by `LAYERLENS_BAMBU_STUDIO`, one on the path, the usual places, a flatpak, a snap, an AppImage.
    pub fn find() -> Option<Bambu> {
        if let Some(own) = std::env::var_os(OWN).map(PathBuf::from) {
            // Whoever names one wants that one and no other.
            return own.is_file().then_some(Bambu(Way::Program(own)));
        }
        let home = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf());
        let path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        Bambu::look(&path, home.as_deref(), || {
            let mut ask = Command::new("flatpak");
            ask.args(["info", FLATPAK]).stdout(Stdio::null()).stderr(Stdio::null());
            ask.status().is_ok_and(|s| s.success())
        })
    }

    fn look(path: &[PathBuf], home: Option<&Path>, flatpak: impl Fn() -> bool) -> Option<Bambu> {
        let names = ["bambu-studio", "BambuStudio", "bambu-studio.exe"];
        let is_snap = |p: &Path| p.starts_with("/snap") || p.starts_with("/var/lib/snapd");
        let on_path = || path.iter().flat_map(|d| names.map(|n| d.join(n))).filter(|p| p.is_file());
        let mut usual = vec![
            PathBuf::from("/Applications/BambuStudio.app/Contents/MacOS/BambuStudio"),
            PathBuf::from(r"C:\Program Files\Bambu Studio\bambu-studio.exe"),
        ];
        usual.extend(home.map(|h| h.join("Applications/BambuStudio.app/Contents/MacOS/BambuStudio")));
        if let Some(p) = on_path().find(|p| !is_snap(p)).or_else(|| usual.into_iter().find(|p| p.is_file())) {
            return Some(Bambu(Way::Program(p)));
        }
        if flatpak() {
            return Some(Bambu(Way::Flatpak));
        }
        if let Some(p) = on_path().find(|p| is_snap(p)) {
            return Some(Bambu(Way::Snap(p)));
        }
        let folders = ["Applications", "Apps", "AppImages", ".local/bin", "Downloads"].map(|d| home.map(|h| h.join(d)));
        let images = folders.into_iter().flatten().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten().map(|f| f.path());
        let is_image = |p: &PathBuf| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            name.starts_with("bambu") && name.ends_with(".appimage")
        };
        // The newest: an old one can't read new projects.
        let newest = images.filter(is_image).max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        newest.map(|p| Bambu(Way::Program(p)))
    }

    /// A folder both sides can see.
    fn folder(&self) -> Result<Folder, String> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("layerlens-slicing-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let base = match &self.0 {
            Way::Snap(_) => directories::BaseDirs::new().map(|d| d.home_dir().join("snap/bambu-studio/common")).ok_or("there is no home folder")?,
            _ => std::env::temp_dir(),
        };
        let folder = Folder(base.join(name));
        std::fs::create_dir_all(&folder.0).map_err(|e| format!("couldn't make {}: {e}", folder.0.display()))?;
        Ok(folder)
    }

    fn command(&self, folder: &Path) -> Command {
        match &self.0 {
            Way::Program(p) | Way::Snap(p) => Command::new(p),
            Way::Flatpak => {
                let mut c = Command::new("flatpak");
                c.args(["run", "--die-with-parent"]).arg(format!("--filesystem={}", folder.display())).arg(FLATPAK);
                c
            }
        }
    }
}

/// A folder that goes away with its slicing.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Slicer for Bambu {
    fn slice(&self, project: &[u8], plate: u32, cancel: &Cancel) -> Result<Sliced, String> {
        let folder = self.folder()?;
        let at = |name: &str| folder.0.join(name);
        std::fs::write(at("in.3mf"), project).map_err(|e| format!("couldn't write the project: {e}"))?;
        let log = std::fs::File::create(at("log.txt")).map_err(|e| e.to_string())?;
        let mut run = self.command(&folder.0);
        // A data folder of its own: what the user has open in Bambu Studio is left alone.
        run.arg("--datadir").arg(at("data")).args(["--slice", &plate.to_string(), "--outputdir"]).arg(&folder.0);
        run.args(["--export-3mf", "out.gcode.3mf"]).arg(at("in.3mf")).current_dir(&folder.0);
        run.stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
        let mut child = run.spawn().map_err(|e| format!("couldn't start Bambu Studio: {e}"))?;
        let done = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            if cancel.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                return Err("cancelled".into());
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        let result = std::fs::read_to_string(at("result.json")).unwrap_or_default();
        let result: serde_json::Value = serde_json::from_str(&result).unwrap_or_default();
        match std::fs::read(at("out.gcode.3mf")) {
            Ok(file) if done.success() => {
                let time_s = result["sliced_plates"][0]["main_predication"].as_f64().filter(|t| *t > 0.0).map(|t| t as f32);
                Ok(Sliced { file, time_s })
            }
            _ => Err(why(&result, &std::fs::read_to_string(at("log.txt")).unwrap_or_default(), done.code())),
        }
    }
}

/// What Bambu Studio says went wrong.
fn why(result: &serde_json::Value, log: &str, code: Option<i32>) -> String {
    let said = result["error_string"].as_str().filter(|e| !e.is_empty() && *e != "Success.").map(String::from);
    let last = || log.lines().rev().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("run found error")).map(String::from);
    let said = said.or_else(last).unwrap_or_else(|| "it said nothing".into());
    format!("Bambu Studio stopped with code {}: {said}", code.map_or("none".into(), |c| c.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_found_where_it_is_installed() {
        let dir = std::env::temp_dir().join(format!("layerlens-bambu-{}", std::process::id()));
        let (bin, apps) = (dir.join("bin"), dir.join("Applications"));
        std::fs::create_dir_all(&bin).expect("folder");
        std::fs::create_dir_all(&apps).expect("folder");
        let look = |flatpak: bool| Bambu::look(std::slice::from_ref(&bin), Some(&dir), || flatpak);
        assert_eq!(look(false), None);
        std::fs::write(apps.join("Bambu_Studio_linux.AppImage"), "").expect("file");
        assert_eq!(look(false), Some(Bambu(Way::Program(apps.join("Bambu_Studio_linux.AppImage")))));
        assert_eq!(look(true), Some(Bambu(Way::Flatpak)));
        std::fs::write(bin.join("bambu-studio"), "").expect("file");
        assert_eq!(look(true), Some(Bambu(Way::Program(bin.join("bambu-studio")))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn it_says_why_it_failed() {
        let result = serde_json::json!({ "error_string": "The object is outside the plate." });
        assert_eq!(why(&result, "", Some(206)), "Bambu Studio stopped with code 206: The object is outside the plate.");
        let log = "reading\nThe file is empty\nrun found error, return -6, exit...\n";
        assert_eq!(why(&serde_json::Value::Null, log, Some(250)), "Bambu Studio stopped with code 250: The file is empty");
    }

    /// A program that does what Bambu Studio does, but for the slicing.
    #[cfg(unix)]
    #[test]
    fn a_run_brings_the_file_back_and_can_be_stopped() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("layerlens-bambu-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        let program = |name: &str, text: &str| {
            let path = dir.join(name);
            std::fs::write(&path, text).expect("script");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("may run");
            Bambu(Way::Program(path))
        };
        let good = program("good", "#!/bin/sh\ncp in.3mf out.gcode.3mf\necho '{\"sliced_plates\":[{\"main_predication\":61.5}]}' > result.json\n");
        let sliced = good.slice(b"project", 1, &Cancel::new()).expect("slices");
        assert_eq!((sliced.file.as_slice(), sliced.time_s), (b"project".as_slice(), Some(61.5)));
        let bad = program("bad", "#!/bin/sh\necho 'nothing to slice'\nexit 3\n");
        assert_eq!(bad.slice(b"project", 1, &Cancel::new()).err().as_deref(), Some("Bambu Studio stopped with code 3: nothing to slice"));
        let slow = program("slow", "#!/bin/sh\nexec sleep 20\n");
        let (cancel, start) = (Cancel::new(), std::time::Instant::now());
        cancel.cancel();
        assert_eq!(slow.slice(b"project", 1, &cancel).err().as_deref(), Some("cancelled"));
        assert!(start.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(dir);
    }
}
