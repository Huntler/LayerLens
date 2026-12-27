//! Starting the new version once this one has ended.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::install::Kind;

/// The command line options of this start, which the next one gets too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    pub scenes: Vec<PathBuf>,
    pub sim: Option<PathBuf>,
    pub no_sim: bool,
}

/// The variables of the old AppImage that the new one sets itself.
const APPIMAGE_VARS: [&str; 4] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD"];

/// What to start.
#[derive(Clone, Debug, PartialEq)]
pub struct Restart {
    program: PathBuf,
    args: Vec<OsString>,
    /// Variables to take out of the environment.
    forget: Vec<&'static str>,
    /// The AppImage runs without FUSE.
    extract: bool,
}

/// Paths are made absolute: `open` on macOS starts in another folder.
fn absolute(path: &Path) -> OsString {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).into_os_string()
}

/// The options of `launch` and the print that is open.
fn arguments(launch: &Launch, open: Option<&Path>) -> Vec<OsString> {
    let mut args = Vec::new();
    for dir in &launch.scenes {
        args.extend(["--scenes".into(), absolute(dir)]);
    }
    if let Some(sim) = &launch.sim {
        args.extend(["--sim".into(), absolute(sim)]);
    }
    if launch.no_sim {
        args.push("--no-sim".into());
    }
    args.extend(open.map(absolute));
    args
}

impl Restart {
    /// `None` for an installation that is not updated by us.
    pub fn new(kind: &Kind, launch: &Launch, open: Option<&Path>) -> Option<Restart> {
        let args = arguments(launch, open);
        let plain = |program| Restart { program, args: args.clone(), forget: Vec::new(), extract: false };
        Some(match kind {
            Kind::AppImage { image, extract } => Restart { forget: APPIMAGE_VARS.to_vec(), extract: *extract, ..plain(image.clone()) },
            Kind::Tree { prefix, .. } => plain(prefix.join("bin/layerlens")),
            Kind::MacApp { app } => {
                let mut open_args: Vec<OsString> = vec!["-n".into(), app.into()];
                if !args.is_empty() {
                    open_args.push("--args".into());
                    open_args.extend(args.clone());
                }
                Restart { args: open_args, ..plain("open".into()) }
            }
            // The same program as now: with a console or without.
            Kind::WinSetup { exe } | Kind::WinZip { exe } => plain(exe.clone()),
            Kind::Manual(_) => return None,
        })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args).stdin(Stdio::null());
        for name in &self.forget {
            command.env_remove(name);
        }
        if self.extract {
            command.env("APPIMAGE_EXTRACT_AND_RUN", "1");
        }
        own_group(&mut command);
        command
    }

    /// Starts it and lets it go.
    pub fn start(&self) -> Result<(), String> {
        self.command().spawn().map(drop).map_err(|e| format!("Couldn't start {}: {e}", self.program.display()))
    }
}

/// The new program must not end with the terminal's group of the old one.
#[cfg(unix)]
fn own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(not(unix))]
fn own_group(_: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::install::Why;

    fn words(args: &[OsString]) -> Vec<String> {
        args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    /// `path` as it is passed on; on Windows it gets a drive.
    fn full(path: &str) -> String {
        absolute(Path::new(path)).to_string_lossy().into_owned()
    }

    fn launch() -> Launch {
        Launch { scenes: vec!["/s/one".into(), "/s/two".into()], sim: Some("/s/sim.json".into()), no_sim: true }
    }

    #[test]
    fn the_options_and_the_open_print_are_passed_on() {
        let kind = Kind::Tree { prefix: "/p".into(), unpacked: false };
        let restart = Restart::new(&kind, &launch(), Some(Path::new("/prints/a b.gcode"))).expect("ours");
        assert_eq!(restart.program, Path::new("/p/bin/layerlens"));
        let (one, two, sim, print) = (full("/s/one"), full("/s/two"), full("/s/sim.json"), full("/prints/a b.gcode"));
        let want = ["--scenes", &one, "--scenes", &two, "--sim", &sim, "--no-sim", &print];
        assert_eq!(words(&restart.args), want);
        let bare = Restart::new(&kind, &Launch::default(), Some(Path::new("render"))).expect("ours");
        assert!(Path::new(&bare.args[0]).is_absolute(), "a file called like a subcommand is not one");
        assert!(Restart::new(&Kind::Manual(Why::Unknown), &launch(), None).is_none());
    }

    #[test]
    fn an_app_image_starts_without_the_old_variables() {
        let kind = Kind::AppImage { image: "/a/LayerLens.AppImage".into(), extract: true };
        let command = Restart::new(&kind, &Launch::default(), None).expect("ours").command();
        assert_eq!(command.get_program(), "/a/LayerLens.AppImage");
        let env: Vec<_> = command.get_envs().map(|(k, v)| (k.to_string_lossy().into_owned(), v.is_some())).collect();
        for name in APPIMAGE_VARS {
            assert!(env.contains(&(name.to_string(), false)), "{name}");
        }
        assert!(env.contains(&("APPIMAGE_EXTRACT_AND_RUN".into(), true)));
    }

    #[test]
    fn a_mac_app_is_opened() {
        let kind = Kind::MacApp { app: "/Applications/LayerLens.app".into() };
        let restart = Restart::new(&kind, &Launch::default(), Some(Path::new("/p.gcode"))).expect("ours");
        assert_eq!(restart.program, Path::new("open"));
        assert_eq!(words(&restart.args), ["-n", "/Applications/LayerLens.app", "--args", &full("/p.gcode")]);
        let bare = Restart::new(&kind, &Launch::default(), None).expect("ours");
        assert_eq!(words(&bare.args), ["-n", "/Applications/LayerLens.app"]);
    }

    #[test]
    fn windows_starts_the_same_program() {
        let kind = Kind::WinSetup { exe: "/w/layerlens-gui.exe".into() };
        assert_eq!(Restart::new(&kind, &Launch::default(), None).expect("ours").program, Path::new("/w/layerlens-gui.exe"));
    }
}
