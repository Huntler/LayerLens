//! Where scene folders come from: the built-ins (embedded from the repository's `scenes/`), then, overriding them
//! by id, `./scenes` (when run from a checkout), the user's config folder (`…/LayerLens/scenes`), every folder in
//! `LAYERLENS_SCENES` (separated like `PATH`) and `--scenes DIR` on the command line.
//!
//! Looks (post-processing profiles) load the same way: the built-ins (embedded from `looks/`), then `./looks`, the
//! user's config folder (`…/LayerLens/looks`), every folder in `LAYERLENS_LOOKS` and `--looks DIR`.

use std::path::PathBuf;

use layerlens::render::look::LookError;
use layerlens::render::{Catalog, Looks, SceneError};

/// The runtime scene folders, in loading order (later ones override earlier ones).
pub fn scene_dirs(extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let local = PathBuf::from("scenes");
    if local.is_dir() {
        dirs.push(local);
    }
    if let Some(d) = directories::ProjectDirs::from("de", "layerlens", "LayerLens") {
        dirs.push(d.config_dir().join("scenes"));
    }
    if let Some(v) = std::env::var_os("LAYERLENS_SCENES") {
        dirs.extend(std::env::split_paths(&v));
    }
    dirs.extend(extra.iter().cloned());
    dirs
}

/// The built-in scenes plus every scene folder found in [`scene_dirs`].
pub fn load_catalog(extra: &[PathBuf]) -> (Catalog, Vec<SceneError>) {
    let mut c = Catalog::builtin();
    let mut errors = Vec::new();
    for d in scene_dirs(extra) {
        errors.extend(c.load_dir(&d));
    }
    (c, errors)
}

/// The runtime look folders, in loading order (later ones override earlier ones).
pub fn look_dirs(extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let local = PathBuf::from("looks");
    if local.is_dir() {
        dirs.push(local);
    }
    if let Some(d) = directories::ProjectDirs::from("de", "layerlens", "LayerLens") {
        dirs.push(d.config_dir().join("looks"));
    }
    if let Some(v) = std::env::var_os("LAYERLENS_LOOKS") {
        dirs.extend(std::env::split_paths(&v));
    }
    dirs.extend(extra.iter().cloned());
    dirs
}

/// The built-in looks plus every look file found in [`look_dirs`].
pub fn load_looks(extra: &[PathBuf]) -> (Looks, Vec<LookError>) {
    let mut c = Looks::builtin();
    let mut errors = Vec::new();
    for d in look_dirs(extra) {
        errors.extend(c.load_dir(&d));
    }
    (c, errors)
}
