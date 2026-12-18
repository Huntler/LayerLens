//! Where scene folders come from: the built-ins (the renderer's own, plus the repository's `scenes/`), then, overriding them
//! by id, `./scenes` (when run from a checkout), the user's config folder (`…/LayerLens/scenes`), every folder in
//! `LAYERLENS_SCENES` (separated like `PATH`) and `--scenes DIR` on the command line.
//!
//! Looks (post-processing profiles) load the same way: the built-ins (from the renderer), then `./looks`, the
//! user's config folder (`…/LayerLens/looks`), every folder in `LAYERLENS_LOOKS` and `--looks DIR`.

use std::path::PathBuf;

use layerlens_render::look::LookError;
use layerlens_render::{Catalog, Looks, SceneError};

/// One embedded file: (name, bytes).
type File = (&'static str, &'static [u8]);

/// This app's own scenes: (id, files).
const SCENES: &[(&str, &[File])] = &[
    ("bed", &[("scene.toml", include_bytes!("../../../scenes/bed/scene.toml")), ("scene.wgsl", include_bytes!("../../../scenes/bed/scene.wgsl"))]),
    (
        "workbench",
        &[
            ("scene.toml", include_bytes!("../../../scenes/workbench/scene.toml")),
            ("scene.wgsl", include_bytes!("../../../scenes/workbench/scene.wgsl")),
            ("digits.png", include_bytes!("../../../scenes/workbench/digits.png")),
        ],
    ),
];

/// The renderer's built-in scenes and this app's own.
pub fn builtin() -> Catalog {
    let mut c = Catalog::builtin();
    for (id, files) in SCENES {
        if let Err(e) = c.add(id, files) {
            log::error!("built-in {e}");
        }
    }
    c
}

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
    let mut c = builtin();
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

#[cfg(test)]
mod tests {
    use super::*;
    use layerlens_render as render;

    #[test]
    fn builtins_parse() {
        let c = builtin();
        let ids: Vec<&str> = c.all().iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["studio", "book", "bed", "workbench"]);
        assert_eq!(c.auto(2.0).map(|d| d.id.clone()).as_deref(), Some("book"));
        assert_eq!(c.auto(20.0).map(|d| d.id.clone()).as_deref(), Some("bed"));
    }

    #[test]
    fn own_scenes_compile() {
        let Ok((device, queue)) = render::headless_device() else { return };
        for (id, _) in SCENES {
            let def = builtin().get(id).expect("embedded");
            render::compile_setting(&device, &queue, &def).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}
