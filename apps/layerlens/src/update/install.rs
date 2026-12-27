//! The kinds of installation, and how each one is replaced by a downloaded package. What is replaced is first
//! moved aside, and moved back when anything goes wrong.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use semver::Version;

use super::unpack;

/// What is added to the name of a file or app that is moved aside.
const OLD: &str = ".layerlens-old";
/// What is added to the name of a new app while it is copied.
const NEW: &str = ".layerlens-new";
/// The programs of the Windows packages.
const WINDOWS_EXES: [&str; 2] = ["layerlens.exe", "layerlens-gui.exe"];

/// Runs another program and waits for it. The tests put their own in its place.
pub type Run<'a> = &'a dyn Fn(&mut Command) -> Result<(), String>;

/// What the kind of installation is told from.
#[derive(Clone, Debug)]
pub struct Facts {
    /// As [`std::env::consts::OS`].
    pub os: &'static str,
    pub x86_64: bool,
    /// The running program.
    pub exe: PathBuf,
    /// The variables an AppImage sets.
    pub appimage: Option<PathBuf>,
    pub appdir: Option<PathBuf>,
}

impl Facts {
    /// Those of this process. Ask at the start: a program that was moved aside has another path.
    pub fn here() -> Option<Facts> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        Some(Facts {
            os: std::env::consts::OS,
            x86_64: cfg!(target_arch = "x86_64"),
            exe: std::env::current_exe().ok()?,
            appimage: var("APPIMAGE"),
            appdir: var("APPDIR"),
        })
    }
}

/// Why LayerLens can't install an update by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Built from source, from a package manager, or for another processor.
    Unknown,
    ReadOnly,
    /// macOS runs the app from a place that is not where it lies.
    MoveToApplications,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::Unknown => "This installation can't update itself. Get the new version from the download page.",
            Why::ReadOnly => "LayerLens can't write to its folder. Get the new version from the download page.",
            Why::MoveToApplications => "Move LayerLens into the Applications folder and start it again to update it from here.",
        }
    }
}

/// How this LayerLens was installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    AppImage {
        image: PathBuf,
        /// It runs unpacked, without FUSE.
        extract: bool,
    },
    /// The Linux `.tar.gz`: unpacked, or installed with its `install.sh`.
    Tree {
        prefix: PathBuf,
        unpacked: bool,
    },
    MacApp {
        app: PathBuf,
    },
    WinSetup {
        exe: PathBuf,
    },
    WinZip {
        exe: PathBuf,
    },
    Manual(Why),
}

/// The AppImage this is, if the running program really lies inside it. LayerLens started from a terminal that is
/// itself an AppImage sees the variables of that one.
fn app_image(facts: &Facts) -> Option<(PathBuf, bool)> {
    let (image, appdir) = (facts.appimage.clone()?, facts.appdir.as_ref()?);
    let dir = fs::canonicalize(appdir).ok()?;
    let inside = fs::canonicalize(&facts.exe).ok()?.starts_with(&dir);
    let extracted = dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with("appimage_extracted_"));
    (inside && image.is_file()).then_some((image, extracted))
}

fn named(path: &Path, name: &str) -> bool {
    path.file_name().is_some_and(|n| n == name)
}

fn linux(facts: &Facts) -> Kind {
    if let Some((image, extract)) = app_image(facts) {
        return Kind::AppImage { image, extract };
    }
    let bin = facts.exe.parent().filter(|bin| named(&facts.exe, "layerlens") && named(bin, "bin"));
    match bin.and_then(Path::parent) {
        Some(prefix) if prefix.join("share/doc/layerlens").is_dir() => {
            Kind::Tree { prefix: prefix.to_path_buf(), unpacked: prefix.join("install.sh").is_file() }
        }
        _ => Kind::Manual(Why::Unknown),
    }
}

fn mac(facts: &Facts) -> Kind {
    let text = facts.exe.to_string_lossy();
    let macos = facts.exe.parent().filter(|p| named(p, "MacOS"));
    let contents = macos.and_then(Path::parent).filter(|p| named(p, "Contents"));
    let Some(app) = contents.and_then(Path::parent).filter(|p| p.extension().is_some_and(|e| e == "app")) else {
        return Kind::Manual(Why::Unknown);
    };
    if text.contains("/AppTranslocation/") || text.starts_with("/Volumes/") {
        return Kind::Manual(Why::MoveToApplications);
    }
    Kind::MacApp { app: app.to_path_buf() }
}

fn windows(facts: &Facts) -> Kind {
    let Some(dir) = facts.exe.parent() else { return Kind::Manual(Why::Unknown) };
    let exe = facts.exe.clone();
    if dir.join("unins000.exe").is_file() {
        Kind::WinSetup { exe }
    } else if dir.join("licenses").is_dir() && dir.join("layerlens.ico").is_file() {
        Kind::WinZip { exe }
    } else {
        Kind::Manual(Why::Unknown)
    }
}

/// The folders that are written to when this kind is updated.
fn folders(kind: &Kind) -> Vec<PathBuf> {
    let parent = |p: &Path| p.parent().map(Path::to_path_buf).unwrap_or_default();
    match kind {
        Kind::AppImage { image, .. } => vec![parent(image)],
        Kind::Tree { prefix, unpacked } => {
            let mut all = vec![prefix.join("bin"), prefix.join("share/doc/layerlens")];
            all.extend(unpacked.then(|| prefix.clone()));
            all
        }
        Kind::MacApp { app } => vec![parent(app), app.clone()],
        Kind::WinSetup { exe } | Kind::WinZip { exe } => vec![parent(exe)],
        Kind::Manual(_) => Vec::new(),
    }
}

/// Tells the kind of installation; `writable` says whether a folder can be written to.
pub fn detect(facts: &Facts, writable: impl Fn(&Path) -> bool) -> Kind {
    let kind = match facts.os {
        "linux" if facts.x86_64 => linux(facts),
        "windows" if facts.x86_64 => windows(facts),
        "macos" => mac(facts),
        _ => Kind::Manual(Why::Unknown),
    };
    if folders(&kind).iter().all(|f| writable(f)) { kind } else { Kind::Manual(Why::ReadOnly) }
}

/// Whether a file can really be made in `folder`.
pub fn writable(folder: &Path) -> bool {
    tempfile::Builder::new().prefix(".layerlens-try-").tempfile_in(folder).is_ok()
}

/// The package that replaces this kind of installation, by the names of `packaging/*/build.sh`.
pub fn asset_name(kind: &Kind, version: &Version) -> Option<String> {
    Some(match kind {
        Kind::AppImage { .. } => format!("LayerLens-{version}-x86_64.AppImage"),
        Kind::Tree { .. } => format!("layerlens-{version}-linux-x86_64.tar.gz"),
        Kind::MacApp { .. } => format!("LayerLens-{version}-macos-universal.dmg"),
        Kind::WinSetup { .. } => format!("LayerLens-{version}-windows-x86_64-setup.exe"),
        Kind::WinZip { .. } => format!("layerlens-{version}-windows-x86_64.zip"),
        Kind::Manual(_) => return None,
    })
}

/// Where the package is downloaded to: beside an AppImage, which is then renamed over it; else a folder of our own.
pub fn download_folder(kind: &Kind) -> Option<PathBuf> {
    match kind {
        Kind::AppImage { image, .. } => image.parent().map(Path::to_path_buf),
        _ => None,
    }
}

/// Runs a program for real.
pub fn run(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command.stdin(Stdio::null()).status().map_err(|e| format!("Couldn't run {name}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{name} failed ({status})")) }
}

/// Puts `package` of `version` in the place of the installation. When it fails, the old one is still there.
pub fn install(kind: &Kind, package: &Path, version: &Version, run: Run) -> Result<(), String> {
    match kind {
        Kind::AppImage { image, .. } => app_image_replace(image, package),
        Kind::Tree { prefix, unpacked } => tree(prefix, *unpacked, package, version, run),
        Kind::MacApp { app } => mac_app(app, package, run),
        Kind::WinSetup { exe } => win_setup(exe, package, run),
        Kind::WinZip { exe } => win_zip(exe, package, version),
        Kind::Manual(why) => Err(why.text().into()),
    }
}

/// `path` with `ending` behind its name.
fn beside(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(ending);
    path.with_file_name(name)
}

/// Files that were moved aside to make room.
struct Aside(Vec<PathBuf>);

impl Aside {
    /// Moves those of `files` that exist aside; all or none.
    fn of(files: &[PathBuf]) -> Result<Aside, String> {
        let mut moved = Aside(Vec::new());
        for file in files.iter().filter(|f| f.is_file()) {
            let old = beside(file, OLD);
            let _ = fs::remove_file(&old);
            if let Err(e) = fs::rename(file, &old) {
                let said = format!("Couldn't move {} aside: {e}", file.display());
                return Err(moved.restore(said));
            }
            moved.0.push(file.clone());
        }
        Ok(moved)
    }

    /// Puts them back after `error`, which is returned, with what could not be put back.
    fn restore(&mut self, error: String) -> String {
        let lost: Vec<String> = self
            .0
            .drain(..)
            .filter_map(|file| fs::rename(beside(&file, OLD), &file).err().map(|_| beside(&file, OLD).display().to_string()))
            .collect();
        if lost.is_empty() { error } else { format!("{error}. The old program could not be put back; it lies at {}", lost.join(", ")) }
    }

    /// Removes them, as far as the system lets us; the rest goes at the next start.
    fn discard(self) {
        for file in &self.0 {
            let _ = fs::remove_file(beside(file, OLD));
        }
    }
}

/// Copies the folder `from` over `to`.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// A folder for unpacking or mounting that goes away again.
fn scratch() -> Result<tempfile::TempDir, String> {
    tempfile::Builder::new().prefix("layerlens-update-").tempdir().map_err(|e| format!("Couldn't make a temporary folder: {e}"))
}

/// Takes the mode of the old image, makes the new one executable and renames it over the old one in one step.
fn app_image_replace(image: &Path, package: &Path) -> Result<(), String> {
    let prepare = || -> std::io::Result<()> {
        let permissions = fs::metadata(image)?.permissions();
        fs::set_permissions(package, executable(permissions))?;
        fs::rename(package, image)
    };
    prepare().map_err(|e| format!("Couldn't replace {}: {e}", image.display()))
}

#[cfg(unix)]
fn executable(mut permissions: fs::Permissions) -> fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    permissions.set_mode(permissions.mode() | 0o111);
    permissions
}

#[cfg(not(unix))]
fn executable(permissions: fs::Permissions) -> fs::Permissions {
    permissions
}

/// A running program can't be written to, so it is moved aside first.
fn tree(prefix: &Path, unpacked: bool, package: &Path, version: &Version, run: Run) -> Result<(), String> {
    let temp = scratch()?;
    unpack::tar_gz(package, temp.path())?;
    let root = temp.path().join(format!("layerlens-{version}-linux-x86_64"));
    if !root.join("bin/layerlens").is_file() || !root.join("install.sh").is_file() {
        return Err("The package does not hold what was expected".into());
    }
    let program = prefix.join("bin/layerlens");
    let mut old = Aside::of(std::slice::from_ref(&program))?;
    let done = if unpacked {
        copy_tree(&root, prefix).map_err(|e| format!("Couldn't copy the new version: {e}"))
    } else {
        run(Command::new("bash").arg(root.join("install.sh")).arg(prefix))
    };
    match done.and_then(|()| there(&program)) {
        Ok(()) => {
            old.discard();
            Ok(())
        }
        Err(e) => Err(old.restore(e)),
    }
}

fn there(program: &Path) -> Result<(), String> {
    if program.is_file() { Ok(()) } else { Err("The new program is missing after the installation".into()) }
}

fn mac_app(app: &Path, package: &Path, run: Run) -> Result<(), String> {
    let name = app.file_name().unwrap_or_default().to_string_lossy();
    let new = app.with_file_name(format!(".{name}{NEW}"));
    let old = app.with_file_name(format!(".{name}{OLD}"));
    let _ = fs::remove_dir_all(&new);
    let _ = fs::remove_dir_all(&old);
    let fetched = copy_from_image(package, &new, run)
        .and_then(|()| run(Command::new("codesign").args(["--verify", "--strict"]).arg(&new)))
        .and_then(|()| swap(app, &new, &old));
    if fetched.is_err() {
        let _ = fs::remove_dir_all(&new);
    } else {
        let _ = fs::remove_dir_all(&old);
    }
    fetched
}

/// Mounts the disk image, copies the app out and always takes the image away again.
fn copy_from_image(package: &Path, new: &Path, run: Run) -> Result<(), String> {
    let mount = scratch()?;
    run(Command::new("hdiutil").args(["attach", "-nobrowse", "-readonly", "-mountpoint"]).arg(mount.path()).arg(package))?;
    let copied = run(Command::new("ditto").arg(mount.path().join("LayerLens.app")).arg(new));
    if let Err(e) = run(Command::new("hdiutil").args(["detach", "-force"]).arg(mount.path())) {
        log::warn!("{e}.");
    }
    copied
}

/// Renames `app` to `old` and `new` to `app`, or neither.
fn swap(app: &Path, new: &Path, old: &Path) -> Result<(), String> {
    fs::rename(app, old).map_err(|e| format!("Couldn't move the old app aside: {e}"))?;
    fs::rename(new, app).map_err(|e| {
        let said = format!("Couldn't put the new app in place: {e}");
        match fs::rename(old, app) {
            Ok(()) => said,
            Err(_) => format!("{said}. The old app could not be put back; it lies at {}", old.display()),
        }
    })
}

fn windows_programs(dir: &Path) -> Vec<PathBuf> {
    WINDOWS_EXES.iter().map(|n| dir.join(n)).collect()
}

/// Windows lets a running program be renamed, so the setup finds its places free.
fn win_setup(exe: &Path, package: &Path, run: Run) -> Result<(), String> {
    let dir = exe.parent().ok_or("The program has no folder")?;
    let mut old = Aside::of(&windows_programs(dir))?;
    let mut folder = std::ffi::OsString::from("/DIR=");
    folder.push(dir);
    let done = run(Command::new(package)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/NOCLOSEAPPLICATIONS", "/CURRENTUSER"])
        .arg(folder));
    match done.and_then(|()| there(exe)) {
        Ok(()) => {
            old.discard();
            Ok(())
        }
        Err(e) => Err(old.restore(e)),
    }
}

fn win_zip(exe: &Path, package: &Path, version: &Version) -> Result<(), String> {
    let dir = exe.parent().ok_or("The program has no folder")?;
    let temp = scratch()?;
    unpack::zip(package, temp.path())?;
    let root = temp.path().join(format!("layerlens-{version}-windows-x86_64"));
    if !root.join(WINDOWS_EXES[0]).is_file() || !root.join(WINDOWS_EXES[1]).is_file() {
        return Err("The package does not hold what was expected".into());
    }
    let mut old = Aside::of(&windows_programs(dir))?;
    let done = copy_tree(&root, dir).map_err(|e| format!("Couldn't copy the new version: {e}"));
    match done.and_then(|()| there(exe)) {
        Ok(()) => {
            old.discard();
            Ok(())
        }
        Err(e) => Err(old.restore(e)),
    }
}

/// Removes what an earlier update moved aside, by our own exact names, and only while the new one is in place.
pub fn clean_up(kind: &Kind) {
    let files = match kind {
        Kind::Tree { prefix, .. } => vec![prefix.join("bin/layerlens")],
        Kind::WinSetup { exe } | Kind::WinZip { exe } => exe.parent().map(windows_programs).unwrap_or_default(),
        Kind::MacApp { app } => {
            let name = app.file_name().unwrap_or_default().to_string_lossy();
            for ending in [OLD, NEW] {
                let _ = fs::remove_dir_all(app.with_file_name(format!(".{name}{ending}")));
            }
            Vec::new()
        }
        Kind::AppImage { .. } | Kind::Manual(_) => Vec::new(),
    };
    for file in files.iter().filter(|f| f.is_file()) {
        let _ = fs::remove_file(beside(file, OLD));
    }
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
