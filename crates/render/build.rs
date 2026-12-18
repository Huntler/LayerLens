//! Embeds the built-in scenes (every folder in the workspace's `scenes/`; folders starting with `_` are skipped) and
//! the built-in looks (every `.toml` file in the workspace's `looks/`).

use std::fmt::Write;
use std::path::Path;

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut out = String::from(
        "/// One embedded file: (name, bytes).\npub type File = (&'static str, &'static [u8]);\n/// Built-in scenes: (id, files).\npub static BUILTIN: &[(&str, &[File])] = &[\n",
    );
    let mut scenes: Vec<_> = std::fs::read_dir(&dir).map(|r| r.filter_map(Result::ok).collect()).unwrap_or_default();
    scenes.sort_by_key(|e| e.file_name());
    for e in scenes {
        let name = e.file_name().to_string_lossy().into_owned();
        if !e.path().is_dir() || name.starts_with('_') || name.starts_with('.') || !e.path().join("scene.toml").exists() {
            continue;
        }
        println!("cargo:rerun-if-changed={}", e.path().display());
        let _ = writeln!(out, "    ({name:?}, &[");
        let mut files: Vec<_> = std::fs::read_dir(e.path()).map(|r| r.filter_map(Result::ok).collect()).unwrap_or_default();
        files.sort_by_key(|f| f.file_name());
        for f in files {
            if f.path().is_file() {
                println!("cargo:rerun-if-changed={}", f.path().display());
                let fname = f.file_name().to_string_lossy().into_owned();
                let abs = f.path().canonicalize().expect("path");
                let _ = writeln!(out, "        ({fname:?}, include_bytes!({:?})),", abs.display().to_string());
            }
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\n");
    let dest = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("builtin_scenes.rs");
    std::fs::write(dest, out).expect("write");
    looks();
}

fn looks() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../looks");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut out = String::from("/// Built-in looks: (id, TOML bytes).\npub static BUILTIN: &[(&str, &[u8])] = &[\n");
    let mut files: Vec<_> = std::fs::read_dir(&dir).map(|r| r.filter_map(Result::ok).collect()).unwrap_or_default();
    files.sort_by_key(|e| e.file_name());
    for f in files {
        let path = f.path();
        let name = f.file_name().to_string_lossy().into_owned();
        if !path.is_file() || name.starts_with('_') || name.starts_with('.') || path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let id = path.file_stem().expect("stem").to_string_lossy().into_owned();
        let abs = path.canonicalize().expect("path");
        let _ = writeln!(out, "    ({id:?}, include_bytes!({:?})),", abs.display().to_string());
    }
    out.push_str("];\n");
    let dest = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("builtin_looks.rs");
    std::fs::write(dest, out).expect("write");
}
