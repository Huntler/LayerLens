//! Scenes (called *settings* in the spec and the API): data-driven environments the print is shown in.
//!
//! A scene is a folder with a `scene.toml` manifest and a `scene.wgsl` shader implementing three functions
//! (`scene_trace`, `scene_surface`, `scene_background`), plus optional texture files. This crate's `scenes/`
//! folder is embedded at build time ([`Catalog::builtin`]); more folders can be loaded at runtime
//! ([`Catalog::load_dir`]) and hot-reloaded ([`Catalog::reload_changed`]). See `scenes/README.md`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use serde::Deserialize;

mod builtin {
    include!(concat!(env!("OUT_DIR"), "/builtin_scenes.rs"));
}

static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);

/// `[camera]`: the hero camera and framing.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct CameraManifest {
    /// Hero yaw (radians).
    pub yaw: f32,
    /// Hero pitch (radians).
    pub pitch: f32,
    /// Hero zoom.
    pub zoom: f32,
    /// Minimum framing box (x, y) in mm around the print centre, so small prints still show the scene.
    pub frame_min: Option<[f32; 2]>,
    /// Automatic focus target: "center" (the print's bounding-box centre) or "top" (the centre of its top).
    pub focus: String,
}

impl Default for CameraManifest {
    fn default() -> Self {
        CameraManifest { yaw: 0.55, pitch: 0.42, zoom: 1.3, frame_min: None, focus: "center".into() }
    }
}

/// `[lens]`: default lens and image effects.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct LensManifest {
    /// Depth of field on.
    pub dof: bool,
    /// Aperture radius in mm.
    pub aperture_mm: f32,
    /// Vignette on.
    pub vignette: bool,
    /// Vignette strength.
    pub vignette_strength: f32,
    /// Lens model: "none", "23mm", "27mm", "35mm".
    pub model: Option<String>,
}

impl Default for LensManifest {
    fn default() -> Self {
        LensManifest { dof: false, aperture_mm: 3.0, vignette: false, vignette_strength: 1.0, model: None }
    }
}

/// `[light]`: the studio light model, in linear radiance. Exposure is normalised so a flat, lit top shows its albedo.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct LightManifest {
    /// Key light radiance (as irradiance on a surface at the print's centre facing the light).
    pub key: [f32; 3],
    /// Angular radius of the infinitely distant light (radians); only used without `distance`.
    pub angular_radius: f32,
    /// Distance of the area light's centre from the print's centre in mm (IMPROVEMENT.md R2). Without it, the key
    /// light is infinitely far away and every point gets the same light.
    pub distance: Option<f32>,
    /// Area light size `[width, height]` in mm (default: the size `angular_radius` gives at `distance`).
    pub size: Option<[f32; 2]>,
    /// "softbox" (faces the print) or "window" (vertical, as in a wall).
    pub kind: Option<String>,
    /// Sky at the horizon.
    pub horizon: [f32; 3],
    /// Sky at the zenith.
    pub zenith: [f32; 3],
    /// Below the horizon.
    pub ground: [f32; 3],
}

impl Default for LightManifest {
    fn default() -> Self {
        LightManifest {
            key: [2.2, 2.1, 1.95],
            angular_radius: 0.05,
            distance: None,
            size: None,
            kind: None,
            horizon: [0.62, 0.58, 0.52],
            zenith: [0.78, 0.82, 0.88],
            ground: [0.08, 0.075, 0.07],
        }
    }
}

/// `[colors]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct ColorsManifest {
    /// Linear colour of what lies beneath the print (shows through translucent bottoms).
    pub under: [f32; 3],
    /// A linear backdrop colour, available to the shader as `P.backdrop`.
    pub backdrop: [f32; 3],
}

impl Default for ColorsManifest {
    fn default() -> Self {
        ColorsManifest { under: [0.36, 0.34, 0.31], backdrop: [0.05, 0.05, 0.06] }
    }
}

/// `[imperfections]`: how much a scene shows the flaws of a real print (IMPROVEMENT.md R5). `strength` is the
/// default of the user's overall IMPERFECTIONS control; the others weight each effect (1 = typical, 0 = off,
/// up to 3). A clean product studio might set `dust = 0.3`; a dusty shelf `dust = 2`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct ImperfectionsManifest {
    /// Overall default strength, 0–1.
    pub strength: f32,
    /// Z-banding: each layer sits 0.02–0.05 mm off, varying with height.
    pub banding: f32,
    /// Thin strings across air where the nozzle travelled without retracting.
    pub strings: f32,
    /// Rougher, lighter spots where supports touched the model.
    pub scars: f32,
    /// Tiny colour shifts between layers.
    pub layer_color: f32,
    /// Dust on surfaces that face up.
    pub dust: f32,
    /// Fingerprints: patches of different roughness on large faces.
    pub fingerprints: f32,
    /// Whitish bloom on stressed overhangs.
    pub bloom: f32,
}

impl Default for ImperfectionsManifest {
    fn default() -> Self {
        ImperfectionsManifest { strength: 1.0, banding: 1.0, strings: 1.0, scars: 1.0, layer_color: 1.0, dust: 1.0, fingerprints: 1.0, bloom: 1.0 }
    }
}

impl ImperfectionsManifest {
    /// The per-effect weights, clamped to 0–3: banding, strings, scars, layer colour, dust, fingerprints, bloom.
    pub fn weights(&self) -> [f32; 7] {
        [self.banding, self.strings, self.scars, self.layer_color, self.dust, self.fingerprints, self.bloom]
            .map(|w| if w.is_finite() { w.clamp(0.0, 3.0) } else { 1.0 })
    }
}

/// `[auto]`: when this scene is picked automatically for a new print.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AutoManifest {
    /// Picked for prints lower than this (the scene with the smallest limit that fits wins).
    pub max_print_height_mm: Option<f32>,
    /// The fallback when no height rule matches.
    pub default: bool,
}

/// `[plate]`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PlateManifest {
    /// Default plate: "smooth", "textured" or "engineering".
    pub default: Option<String>,
}

/// One `[[texture]]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TextureManifest {
    /// Slot 0–3: `scene_tex0` … `scene_tex3`.
    pub slot: u32,
    /// A PNG file in the scene folder.
    pub file: Option<String>,
    /// A built-in generator instead of a file: "typeset-pages".
    pub generator: Option<String>,
    /// The file holds colour (sRGB, decoded to linear when sampled). Set false for data (normals, heights, masks).
    #[serde(default = "yes")]
    pub srgb: bool,
}

fn yes() -> bool {
    true
}

/// `[params]`: up to 8 vec4 values, available to the shader as `scene_params[0..8]`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ParamsManifest {
    /// The values (shorter rows are padded with zeros).
    pub values: Vec<Vec<f32>>,
}

/// `scene.toml`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Manifest {
    /// Upper-case label for the UI (defaults to the folder name).
    pub label: Option<String>,
    /// One sentence for tooltips and `layerlens scenes`.
    pub description: String,
    /// Sort order in the UI (smaller first).
    pub order: i32,
    /// Hero camera and framing.
    pub camera: CameraManifest,
    /// Lens defaults.
    pub lens: LensManifest,
    /// Light model.
    pub light: LightManifest,
    /// Colours.
    pub colors: ColorsManifest,
    /// Automatic choice.
    pub auto: AutoManifest,
    /// Plate default.
    pub plate: PlateManifest,
    /// Textures.
    pub texture: Vec<TextureManifest>,
    /// Shader parameters.
    pub params: ParamsManifest,
    /// Print imperfections.
    pub imperfections: ImperfectionsManifest,
}

/// Where a texture's pixels come from.
#[derive(Clone, Debug, PartialEq)]
pub enum TextureSource {
    /// Encoded image bytes (PNG).
    Image(Arc<Vec<u8>>),
    /// A built-in generator.
    Generator(String),
}

/// A texture resolved from the manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct TextureDef {
    /// Slot 0–3.
    pub slot: u32,
    /// Pixel source.
    pub source: TextureSource,
    /// sRGB colour data.
    pub srgb: bool,
}

/// A loaded scene definition.
#[derive(Clone, Debug)]
pub struct SettingDef {
    /// Folder name, used in scene files and on the command line.
    pub id: String,
    /// Upper-case UI label.
    pub label: String,
    /// The manifest.
    pub manifest: Manifest,
    /// The scene shader.
    pub wgsl: String,
    /// Textures.
    pub textures: Vec<TextureDef>,
    /// The folder it was loaded from (`None` for embedded built-ins).
    pub dir: Option<PathBuf>,
    /// Changes whenever the definition is (re)loaded; renderers rebuild pipelines when it changes.
    pub version: u64,
    files: Vec<(PathBuf, Option<SystemTime>)>,
}

impl PartialEq for SettingDef {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id && self.version == o.version
    }
}

/// Errors loading a scene.
#[derive(Debug, Clone, thiserror::Error)]
pub enum SceneError {
    /// A file is missing or unreadable.
    #[error("scene {id}: couldn't read {file}: {msg}")]
    Io {
        /// Scene id.
        id: String,
        /// File.
        file: String,
        /// Cause.
        msg: String,
    },
    /// The manifest is invalid.
    #[error("scene {id}: scene.toml: {msg}")]
    Manifest {
        /// Scene id.
        id: String,
        /// Cause.
        msg: String,
    },
    /// The shader failed to compile.
    #[error("scene {id}: scene.wgsl: {msg}")]
    Shader {
        /// Scene id.
        id: String,
        /// Compiler message, with line numbers relative to scene.wgsl.
        msg: String,
    },
}

impl SettingDef {
    fn build(
        id: &str,
        files: &BTreeMap<String, Vec<u8>>,
        dir: Option<PathBuf>,
        stamps: Vec<(PathBuf, Option<SystemTime>)>,
    ) -> Result<SettingDef, SceneError> {
        let get = |name: &str| files.get(name).ok_or_else(|| SceneError::Io { id: id.into(), file: name.into(), msg: "missing".into() });
        let manifest: Manifest =
            toml::from_str(&String::from_utf8_lossy(get("scene.toml")?)).map_err(|e| SceneError::Manifest { id: id.into(), msg: e.to_string() })?;
        let wgsl = String::from_utf8_lossy(get("scene.wgsl")?).into_owned();
        if let Some(k) = manifest.light.kind.as_deref().filter(|k| crate::area_light::LightKind::parse(k).is_none()) {
            return Err(SceneError::Manifest { id: id.into(), msg: format!("[light] kind {k:?} (use \"softbox\" or \"window\")") });
        }
        let mut textures = Vec::new();
        for t in &manifest.texture {
            if t.slot > 3 {
                return Err(SceneError::Manifest { id: id.into(), msg: format!("texture slot {} (use 0–3)", t.slot) });
            }
            let source = match (&t.file, &t.generator) {
                (Some(f), _) => TextureSource::Image(Arc::new(get(f)?.clone())),
                (None, Some(g)) => TextureSource::Generator(g.clone()),
                (None, None) => {
                    return Err(SceneError::Manifest { id: id.into(), msg: format!("texture slot {} needs `file` or `generator`", t.slot) });
                }
            };
            textures.push(TextureDef { slot: t.slot, source, srgb: t.srgb });
        }
        Ok(SettingDef {
            id: id.to_string(),
            label: manifest.label.clone().unwrap_or_else(|| id.to_uppercase()),
            manifest,
            wgsl,
            textures,
            dir,
            version: NEXT_VERSION.fetch_add(1, Ordering::Relaxed),
            files: stamps,
        })
    }

    /// Loads a scene folder (`scene.toml`, `scene.wgsl` and the textures it names).
    pub fn load(dir: &Path) -> Result<SettingDef, SceneError> {
        let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut files = BTreeMap::new();
        let mut stamps = Vec::new();
        let entries = std::fs::read_dir(dir).map_err(|e| SceneError::Io { id: id.clone(), file: dir.display().to_string(), msg: e.to_string() })?;
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = e.file_name().to_string_lossy().into_owned();
                let bytes = std::fs::read(&p).map_err(|err| SceneError::Io { id: id.clone(), file: name.clone(), msg: err.to_string() })?;
                stamps.push((p.clone(), e.metadata().and_then(|m| m.modified()).ok()));
                files.insert(name, bytes);
            }
        }
        SettingDef::build(&id, &files, Some(dir.to_path_buf()), stamps)
    }

    /// Whether any of its files changed on disk since loading (always false for built-ins).
    pub fn changed_on_disk(&self) -> bool {
        let Some(dir) = &self.dir else { return false };
        let now: Vec<(PathBuf, Option<SystemTime>)> = std::fs::read_dir(dir)
            .map(|r| r.flatten().filter(|e| e.path().is_file()).map(|e| (e.path(), e.metadata().and_then(|m| m.modified()).ok())).collect())
            .unwrap_or_default();
        let mut a = now;
        let mut b = self.files.clone();
        a.sort_by(|x, y| x.0.cmp(&y.0));
        b.sort_by(|x, y| x.0.cmp(&y.0));
        a != b
    }

    /// The 8 shader parameters, padded.
    pub fn params(&self) -> [[f32; 4]; 8] {
        let mut out = [[0.0; 4]; 8];
        for (i, row) in self.manifest.params.values.iter().take(8).enumerate() {
            for (j, v) in row.iter().take(4).enumerate() {
                out[i][j] = *v;
            }
        }
        out
    }
}

/// The scenes available to an application: the built-ins plus any loaded folders (a folder overrides a built-in
/// with the same id).
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    defs: Vec<Arc<SettingDef>>,
    dirs: Vec<PathBuf>,
}

static BUILTIN_CATALOG: OnceLock<Catalog> = OnceLock::new();

impl Catalog {
    /// The scenes embedded from this crate's `scenes/` folder at build time.
    pub fn builtin() -> Catalog {
        BUILTIN_CATALOG
            .get_or_init(|| {
                let mut c = Catalog::default();
                for (id, files) in builtin::BUILTIN {
                    if let Err(e) = c.add(id, files) {
                        log::error!("built-in {e}");
                    }
                }
                c
            })
            .clone()
    }

    /// Adds a scene from memory, for applications that embed their own: `files` are the (name, bytes) of a scene
    /// folder. It replaces a scene with the same id.
    pub fn add(&mut self, id: &str, files: &[(&str, &[u8])]) -> Result<(), SceneError> {
        let files = files.iter().map(|(n, b)| (n.to_string(), b.to_vec())).collect();
        self.insert(SettingDef::build(id, &files, None, Vec::new())?);
        Ok(())
    }

    fn insert(&mut self, d: SettingDef) {
        self.defs.retain(|x| x.id != d.id);
        self.defs.push(Arc::new(d));
        self.defs.sort_by(|a, b| a.manifest.order.cmp(&b.manifest.order).then(a.id.cmp(&b.id)));
    }

    /// Loads every scene folder in `dir` (subfolders with a `scene.toml`; names starting with `_` are skipped).
    /// Returns the folders that failed; the others are added or replace built-ins with the same id.
    pub fn load_dir(&mut self, dir: &Path) -> Vec<SceneError> {
        let mut errors = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else { return errors };
        if !self.dirs.iter().any(|d| d == dir) {
            self.dirs.push(dir.to_path_buf());
        }
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            if !e.path().is_dir() || name.starts_with('_') || name.starts_with('.') || !e.path().join("scene.toml").exists() {
                continue;
            }
            match SettingDef::load(&e.path()) {
                Ok(d) => self.insert(d),
                Err(err) => errors.push(err),
            }
        }
        errors
    }

    /// Reloads scenes whose files changed on disk (and picks up new folders). Returns the ids that changed, and
    /// errors for the ones that no longer load (those keep their last good definition).
    pub fn reload_changed(&mut self) -> (Vec<String>, Vec<SceneError>) {
        let mut changed = Vec::new();
        let mut errors = Vec::new();
        for d in self.defs.clone() {
            if d.changed_on_disk()
                && let Some(dir) = &d.dir
            {
                match SettingDef::load(dir) {
                    Ok(nd) => {
                        changed.push(nd.id.clone());
                        self.insert(nd);
                    }
                    Err(e) => {
                        // Remember the new timestamps so the error is reported once per edit.
                        let mut stale = (*d).clone();
                        stale.files = SettingDef::load_stamps(dir);
                        self.insert(stale);
                        errors.push(e);
                    }
                }
            }
        }
        for dir in self.dirs.clone() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if e.path().is_dir()
                    && !name.starts_with('_')
                    && !name.starts_with('.')
                    && e.path().join("scene.toml").exists()
                    && self.get(&name).is_none_or(|d| d.dir.is_none())
                {
                    match SettingDef::load(&e.path()) {
                        Ok(nd) => {
                            changed.push(nd.id.clone());
                            self.insert(nd);
                        }
                        Err(err) => errors.push(err),
                    }
                }
            }
        }
        (changed, errors)
    }

    /// All scenes, in UI order.
    pub fn all(&self) -> &[Arc<SettingDef>] {
        &self.defs
    }

    /// A scene by id.
    pub fn get(&self, id: &str) -> Option<Arc<SettingDef>> {
        self.defs.iter().find(|d| d.id.eq_ignore_ascii_case(id)).cloned()
    }

    /// The scene for a new print of this height: the smallest `max_print_height_mm` it fits under, else the
    /// `default` scene, else the first.
    pub fn auto(&self, height_mm: f32) -> Option<Arc<SettingDef>> {
        self.defs
            .iter()
            .filter(|d| d.manifest.auto.max_print_height_mm.is_some_and(|m| height_mm < m))
            .min_by(|a, b| a.manifest.auto.max_print_height_mm.partial_cmp(&b.manifest.auto.max_print_height_mm).unwrap_or(std::cmp::Ordering::Equal))
            .or_else(|| self.defs.iter().find(|d| d.manifest.auto.default))
            .or_else(|| self.defs.first())
            .cloned()
    }
}

impl SettingDef {
    fn load_stamps(dir: &Path) -> Vec<(PathBuf, Option<SystemTime>)> {
        std::fs::read_dir(dir)
            .map(|r| r.flatten().filter(|e| e.path().is_file()).map(|e| (e.path(), e.metadata().and_then(|m| m.modified()).ok())).collect())
            .unwrap_or_default()
    }
}

/// Renders the pixels of a built-in texture generator as RGBA8.
pub(crate) fn generate(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    match name {
        #[cfg(feature = "settings-book")]
        "typeset-pages" => {
            let (w, h, cov) = crate::book::typeset_pages();
            Some((w, h, cov.iter().flat_map(|&c| [c, c, c, 255]).collect()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(feature = "settings-book")]
    fn builtins_parse() {
        let c = Catalog::builtin();
        let ids: Vec<&str> = c.all().iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["studio", "book"]);
        assert_eq!(c.auto(2.0).map(|d| d.id.clone()).as_deref(), Some("book"));
        assert_eq!(c.auto(20.0).map(|d| d.id.clone()).as_deref(), Some("studio"));
        assert!(c.get("book").is_some_and(|d| d.textures.len() == 1));
    }

    #[test]
    fn folders_override_and_reload() {
        let root = std::env::temp_dir().join(format!("layerlens-scenes-test-{}", std::process::id()));
        let dir = root.join("studio");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("scene.toml"), "label = \"MY STUDIO\"\norder = 1\n").expect("w");
        std::fs::write(dir.join("scene.wgsl"), "fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit { return no_hit(); }\n").expect("w");
        std::fs::create_dir_all(root.join("_template")).expect("dir");
        std::fs::write(root.join("_template/scene.toml"), "label = \"T\"\n").expect("w");
        let mut c = Catalog::builtin();
        assert!(c.load_dir(&root).is_empty());
        let d = c.get("studio").expect("studio");
        assert_eq!(d.label, "MY STUDIO");
        assert!(c.get("_template").is_none());
        // Edit → reload.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("scene.toml"), "label = \"EDITED\"\norder = 1\n").expect("w");
        let (changed, errors) = c.reload_changed();
        assert!(errors.is_empty() && changed == ["studio"], "{changed:?} {errors:?}");
        assert_eq!(c.get("studio").expect("s").label, "EDITED");
        // A broken manifest is an error, the old definition stays.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("scene.toml"), "label = [").expect("w");
        let (_, errors) = c.reload_changed();
        assert_eq!(errors.len(), 1);
        assert_eq!(c.get("studio").expect("s").label, "EDITED");
        // An unknown light kind is a manifest error.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("scene.toml"), "label = \"EDITED\"\n[light]\nkind = \"lamp\"\ndistance = 500.0\n").expect("w");
        let (_, errors) = c.reload_changed();
        assert!(errors.first().is_some_and(|e| e.to_string().contains("kind")), "{errors:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
