//! Every kind of installation, in temporary folders.

use std::cell::RefCell;

use super::*;

fn version() -> Version {
    Version::new(1, 0, 0)
}

/// Makes the file `path` with `content`, and its folders.
fn put(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().expect("a folder")).expect("made");
    fs::write(path, content).expect("written");
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn listed(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir).expect("listed").map(|e| e.expect("entry").file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn facts(os: &'static str, exe: PathBuf) -> Facts {
    Facts { os, x86_64: true, exe, appimage: None, appdir: None }
}

fn yes(_: &Path) -> bool {
    true
}

#[test]
fn an_app_image_is_only_ours_when_the_program_lies_inside() {
    let dir = tempfile::tempdir().expect("a folder");
    let base = fs::canonicalize(dir.path()).expect("canonical");
    let image = base.join("LayerLens.AppImage");
    put(&image, "image");
    for (appdir, extract) in [(".mount_LayerLx", false), ("appimage_extracted_12", true)] {
        let inside = base.join(appdir).join("usr/bin/layerlens");
        put(&inside, "program");
        let ours = Facts { appimage: Some(image.clone()), appdir: Some(base.join(appdir)), ..facts("linux", inside) };
        assert_eq!(detect(&ours, yes), Kind::AppImage { image: image.clone(), extract });
    }
    // A terminal that is an AppImage hands its variables on.
    let elsewhere = base.join("cargo/bin/layerlens");
    put(&elsewhere, "program");
    fs::create_dir_all(base.join(".mount_Term")).expect("made");
    let foreign = Facts { appimage: Some(image.clone()), appdir: Some(base.join(".mount_Term")), ..facts("linux", elsewhere) };
    assert_eq!(detect(&foreign, yes), Kind::Manual(Why::Unknown));
}

#[test]
fn a_linux_tree_is_told_by_its_licences() {
    let dir = tempfile::tempdir().expect("a folder");
    let exe = dir.path().join("bin/layerlens");
    put(&exe, "program");
    assert_eq!(detect(&facts("linux", exe.clone()), yes), Kind::Manual(Why::Unknown));
    fs::create_dir_all(dir.path().join("share/doc/layerlens")).expect("made");
    let prefix = dir.path().to_path_buf();
    assert_eq!(detect(&facts("linux", exe.clone()), yes), Kind::Tree { prefix: prefix.clone(), unpacked: false });
    put(&dir.path().join("install.sh"), "");
    assert_eq!(detect(&facts("linux", exe.clone()), yes), Kind::Tree { prefix, unpacked: true });
    assert_eq!(detect(&facts("linux", exe.clone()), |_| false), Kind::Manual(Why::ReadOnly));
    let arm = Facts { x86_64: false, ..facts("linux", exe.clone()) };
    assert_eq!(detect(&arm, yes), Kind::Manual(Why::Unknown));
    assert_eq!(detect(&facts("freebsd", exe), yes), Kind::Manual(Why::Unknown));
    assert!(writable(dir.path()) && !writable(&dir.path().join("missing")));
}

#[test]
fn a_mac_app_must_lie_where_it_can_be_replaced() {
    let at = |p: &str| detect(&facts("macos", p.into()), yes);
    let app = PathBuf::from("/Applications/LayerLens.app");
    assert_eq!(at("/Applications/LayerLens.app/Contents/MacOS/layerlens"), Kind::MacApp { app });
    assert_eq!(at("/Volumes/LayerLens/LayerLens.app/Contents/MacOS/layerlens"), Kind::Manual(Why::MoveToApplications));
    let moved = "/private/var/folders/x/AppTranslocation/1/d/LayerLens.app/Contents/MacOS/layerlens";
    assert_eq!(at(moved), Kind::Manual(Why::MoveToApplications));
    assert_eq!(at("/Users/me/LayerLens/target/release/layerlens"), Kind::Manual(Why::Unknown));
}

#[test]
fn windows_tells_the_installer_from_the_zip() {
    let dir = tempfile::tempdir().expect("a folder");
    let exe = dir.path().join("layerlens-gui.exe");
    put(&exe, "program");
    let kind = || detect(&facts("windows", exe.clone()), yes);
    assert_eq!(kind(), Kind::Manual(Why::Unknown));
    fs::create_dir(dir.path().join("licenses")).expect("made");
    put(&dir.path().join("layerlens.ico"), "");
    assert_eq!(kind(), Kind::WinZip { exe: exe.clone() });
    put(&dir.path().join("unins000.exe"), "");
    assert_eq!(kind(), Kind::WinSetup { exe: exe.clone() });
}

#[test]
fn every_kind_has_the_name_of_its_package() {
    let v: Version = "0.2.0-rc.1".parse().expect("version");
    let path = PathBuf::from("x");
    for (kind, name) in [
        (Kind::AppImage { image: path.clone(), extract: false }, "LayerLens-0.2.0-rc.1-x86_64.AppImage"),
        (Kind::Tree { prefix: path.clone(), unpacked: true }, "layerlens-0.2.0-rc.1-linux-x86_64.tar.gz"),
        (Kind::MacApp { app: path.clone() }, "LayerLens-0.2.0-rc.1-macos-universal.dmg"),
        (Kind::WinSetup { exe: path.clone() }, "LayerLens-0.2.0-rc.1-windows-x86_64-setup.exe"),
        (Kind::WinZip { exe: path.clone() }, "layerlens-0.2.0-rc.1-windows-x86_64.zip"),
    ] {
        assert_eq!(asset_name(&kind, &v).as_deref(), Some(name));
    }
    assert_eq!(asset_name(&Kind::Manual(Why::Unknown), &v), None);
    // The scripts that build the packages use the same names.
    let scripts = [
        include_str!("../../../../packaging/linux/build.sh"),
        include_str!("../../../../packaging/macos/build.sh"),
        include_str!("../../../../packaging/windows/build.sh"),
        include_str!("../../../../packaging/windows/layerlens.iss"),
    ]
    .concat();
    for name in ["LayerLens-$VERSION-x86_64.AppImage", "layerlens-$VERSION-linux-x86_64", "LayerLens-$VERSION-macos-universal.dmg"] {
        assert!(scripts.contains(name), "{name}");
    }
    assert!(scripts.contains("layerlens-$VERSION-windows-x86_64") && scripts.contains("LayerLens-{#AppVersion}-windows-x86_64-setup"));
}

#[test]
#[cfg(unix)]
fn an_app_image_is_renamed_over_and_stays_executable() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("a folder");
    let image = dir.path().join("My.AppImage");
    put(&image, "old");
    fs::set_permissions(&image, fs::Permissions::from_mode(0o744)).expect("set");
    let package = dir.path().join("download");
    put(&package, "new");
    let kind = Kind::AppImage { image: image.clone(), extract: false };
    install(&kind, &package, &version(), &run).expect("installed");
    assert_eq!(read(&image), "new");
    assert_eq!(fs::metadata(&image).expect("there").permissions().mode() & 0o777, 0o755);
    assert_eq!(listed(dir.path()), ["My.AppImage"]);
    // Without the download nothing changes.
    assert!(install(&kind, &package, &version(), &run).is_err());
    assert_eq!(read(&image), "new");
}

/// A `.tar.gz` of the shape `build.sh` makes, with an `install.sh` that does what ours does.
fn linux_package(dir: &Path, program: &str) -> PathBuf {
    let root = dir.join("build/layerlens-1.0.0-linux-x86_64");
    put(&root.join("bin/layerlens"), program);
    put(&root.join("share/doc/layerlens/new.txt"), "new");
    put(&root.join("install.sh"), "cp -R \"$(dirname \"$0\")/bin\" \"$(dirname \"$0\")/share\" \"$1/\"\n");
    let file = dir.join("package.tar.gz");
    let out = flate2::write::GzEncoder::new(fs::File::create(&file).expect("created"), flate2::Compression::fast());
    let mut tar = tar::Builder::new(out);
    tar.append_dir_all("layerlens-1.0.0-linux-x86_64", &root).expect("packed");
    tar.into_inner().expect("ended").finish().expect("written");
    file
}

/// A folder with an installed tree.
fn installed(dir: &Path, unpacked: bool) -> (PathBuf, Kind) {
    let prefix = dir.join("prefix");
    put(&prefix.join("bin/layerlens"), "old");
    put(&prefix.join("share/doc/layerlens/LICENSE"), "licence");
    if unpacked {
        put(&prefix.join("install.sh"), "old script");
    }
    (prefix.clone(), Kind::Tree { prefix, unpacked })
}

#[test]
#[cfg(unix)]
fn a_tree_is_replaced_in_both_variants() {
    for unpacked in [true, false] {
        let dir = tempfile::tempdir().expect("a folder");
        let (prefix, kind) = installed(dir.path(), unpacked);
        let package = linux_package(dir.path(), "new");
        install(&kind, &package, &version(), &run).expect("installed");
        assert_eq!(read(&prefix.join("bin/layerlens")), "new", "unpacked: {unpacked}");
        assert_eq!(read(&prefix.join("share/doc/layerlens/new.txt")), "new");
        assert_eq!(listed(&prefix.join("bin")), ["layerlens"], "the old one is gone");
        assert_eq!(prefix.join("install.sh").exists(), unpacked);
    }
}

#[test]
fn a_tree_is_rolled_back() {
    let dir = tempfile::tempdir().expect("a folder");
    let (prefix, kind) = installed(dir.path(), false);
    let package = linux_package(dir.path(), "new");
    // install.sh writes half a program and fails.
    let fails = |c: &mut Command| {
        assert_eq!(c.get_program(), "bash");
        put(&prefix.join("bin/layerlens"), "half");
        Err("no space".to_string())
    };
    assert_eq!(install(&kind, &package, &version(), &fails), Err("no space".into()));
    assert_eq!(read(&prefix.join("bin/layerlens")), "old");
    assert_eq!(listed(&prefix.join("bin")), ["layerlens"]);
    // It ends well but leaves no program.
    let nothing = |_: &mut Command| Ok(());
    assert!(install(&kind, &package, &version(), &nothing).is_err());
    assert_eq!(read(&prefix.join("bin/layerlens")), "old");
    // A package of another shape changes nothing.
    assert!(install(&kind, &package, &Version::new(2, 0, 0), &nothing).is_err());
    assert_eq!(read(&prefix.join("bin/layerlens")), "old");
}

fn windows_folder(dir: &Path) -> PathBuf {
    let folder = dir.join("LayerLens");
    put(&folder.join("layerlens.exe"), "old");
    put(&folder.join("layerlens-gui.exe"), "old gui");
    folder
}

fn windows_package(dir: &Path, names: &[&str]) -> PathBuf {
    use std::io::Write;
    let file = dir.join("package.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&file).expect("created"));
    for name in names {
        zip.start_file(format!("layerlens-1.0.0-windows-x86_64/{name}"), zip::write::SimpleFileOptions::default()).expect("started");
        zip.write_all(b"new").expect("written");
    }
    zip.finish().expect("ended");
    file
}

#[test]
fn a_zip_folder_is_replaced_and_rolled_back() {
    let dir = tempfile::tempdir().expect("a folder");
    let folder = windows_folder(dir.path());
    let kind = Kind::WinZip { exe: folder.join("layerlens-gui.exe") };
    let half = windows_package(dir.path(), &["layerlens.exe"]);
    assert!(install(&kind, &half, &version(), &run).is_err());
    assert_eq!(read(&folder.join("layerlens.exe")), "old");
    // A folder where a file should go makes the copy fail after the programs were moved aside.
    fs::create_dir_all(folder.join("layerlens.ico/in-the-way")).expect("made");
    let full = windows_package(dir.path(), &["layerlens.exe", "layerlens-gui.exe", "layerlens.ico"]);
    assert!(install(&kind, &full, &version(), &run).is_err());
    assert_eq!((read(&folder.join("layerlens.exe")), read(&folder.join("layerlens-gui.exe"))), ("old".into(), "old gui".into()));
    assert_eq!(listed(&folder), ["layerlens-gui.exe", "layerlens.exe", "layerlens.ico"]);
    fs::remove_dir_all(folder.join("layerlens.ico")).expect("removed");
    install(&kind, &full, &version(), &run).expect("installed");
    assert_eq!((read(&folder.join("layerlens.exe")), read(&folder.join("layerlens.ico"))), ("new".into(), "new".into()));
    assert_eq!(listed(&folder), ["layerlens-gui.exe", "layerlens.exe", "layerlens.ico"]);
}

#[test]
fn the_setup_runs_into_the_same_folder_and_is_rolled_back() {
    let dir = tempfile::tempdir().expect("a folder");
    let folder = windows_folder(dir.path());
    let kind = Kind::WinSetup { exe: folder.join("layerlens.exe") };
    let package = dir.path().join("setup.exe");
    let asked = RefCell::new(Vec::new());
    let works = |c: &mut Command| {
        assert!(!folder.join("layerlens.exe").exists(), "the place is free");
        asked.borrow_mut().extend(c.get_args().map(|a| a.to_string_lossy().into_owned()));
        put(&folder.join("layerlens.exe"), "new");
        Ok(())
    };
    let fails = |_: &mut Command| Err("exit code 1".to_string());
    let silent = |_: &mut Command| Ok(());
    assert!(install(&kind, &package, &version(), &fails).is_err());
    assert!(install(&kind, &package, &version(), &silent).is_err(), "no program afterwards");
    assert_eq!(read(&folder.join("layerlens.exe")), "old");
    install(&kind, &package, &version(), &works).expect("installed");
    assert_eq!(read(&folder.join("layerlens.exe")), "new");
    let asked = asked.into_inner();
    assert!(asked.contains(&"/VERYSILENT".to_string()) && asked.contains(&"/CURRENTUSER".to_string()));
    assert_eq!(asked.last(), Some(&format!("/DIR={}", folder.display())));
}

#[test]
fn a_mac_app_is_swapped_and_rolled_back() {
    let dir = tempfile::tempdir().expect("a folder");
    let app = dir.path().join("LayerLens.app");
    put(&app.join("Contents/MacOS/layerlens"), "old");
    let kind = Kind::MacApp { app: app.clone() };
    let package = dir.path().join("package.dmg");
    let steps = RefCell::new(Vec::new());
    let tools = |failing: &'static str| {
        let steps = &steps;
        move |c: &mut Command| {
            let args: Vec<PathBuf> = c.get_args().map(PathBuf::from).collect();
            let step = format!("{} {}", c.get_program().to_string_lossy(), args[0].display());
            let fails = step.starts_with(failing);
            if step.starts_with("ditto") && !fails {
                put(&args[1].join("Contents/MacOS/layerlens"), "new");
            }
            steps.borrow_mut().push(step);
            if fails { Err("failed".to_string()) } else { Ok(()) }
        }
    };
    for failing in ["hdiutil attach", "ditto", "codesign"] {
        steps.borrow_mut().clear();
        assert!(install(&kind, &package, &version(), &tools(failing)).is_err(), "{failing}");
        assert_eq!(read(&app.join("Contents/MacOS/layerlens")), "old");
        assert_eq!(listed(dir.path()), ["LayerLens.app"], "{failing}");
        let detached = steps.borrow().iter().any(|s| s.starts_with("hdiutil detach"));
        assert_eq!(detached, failing != "hdiutil attach", "{failing}");
    }
    install(&kind, &package, &version(), &tools("none")).expect("installed");
    assert_eq!(read(&app.join("Contents/MacOS/layerlens")), "new");
    assert_eq!(listed(dir.path()), ["LayerLens.app"]);
}

#[test]
fn only_our_left_overs_are_cleaned_up() {
    let dir = tempfile::tempdir().expect("a folder");
    let folder = windows_folder(dir.path());
    for name in ["layerlens.exe.layerlens-old", "other.layerlens-old", "layerlens.exe.old"] {
        put(&folder.join(name), "x");
    }
    clean_up(&Kind::WinZip { exe: folder.join("layerlens.exe") });
    assert_eq!(listed(&folder), ["layerlens-gui.exe", "layerlens.exe", "layerlens.exe.old", "other.layerlens-old"]);
    // Without the new program the old one is all there is.
    put(&folder.join("layerlens-gui.exe.layerlens-old"), "x");
    fs::remove_file(folder.join("layerlens-gui.exe")).expect("removed");
    clean_up(&Kind::WinZip { exe: folder.join("layerlens.exe") });
    assert!(folder.join("layerlens-gui.exe.layerlens-old").exists());
}
