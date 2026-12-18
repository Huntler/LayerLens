//! Looks: named post-processing profiles that turn a linear still into a photo-like image (IMPROVEMENT.md P1–P7).
//!
//! A look is a TOML file in a `looks/` folder (its file name is the id). The workspace's `looks/` folder is
//! embedded at build time ([`Looks::builtin`]); more folders can be loaded at runtime ([`Looks::load_dir`]) and
//! hot-reloaded ([`Looks::reload_changed`]), like scenes. Every effect defaults to off, so an empty file is the
//! Clean look. Unknown keys are ignored, so files written for later effects still load.
//!
//! [`develop`] runs on the CPU, on the whole assembled image (stills are traced in tiles; blurs and smoothing must
//! not see tile seams), in this order:
//!
//! 1. exposure (P7);
//! 2. optics: camera shake (P6), colour fringing, corner softness, cos⁴ vignetting (P4), veiling flare, highlight
//!    glow, halation (P2);
//! 3. sensor noise: shot, read and chroma noise from the seed (P1);
//! 4. white balance (P3);
//! 5. phone-style edge-aware noise smoothing (P1);
//! 6. local tone mapping (P5);
//! 7. tone curve: contrast, toe, highlight shoulder (P3);
//! 8. saturation compression in OkLCh, hue kept (P3);
//! 9. sRGB encoding, sharpening (P5), JPEG compression (P5).
//!
//! Framing (P6: roll, rule-of-thirds composition, aspect) changes the camera before tracing, see
//! [`Develop::framing`]; the image is never rotated or cropped afterwards.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use serde::Deserialize;

mod develop;
pub use develop::develop;

mod builtin {
    include!(concat!(env!("OUT_DIR"), "/builtin_looks.rs"));
}

static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);

/// The Clean shoulder start: the GPU develop pass maps linear values above this softly into the last 20 %.
pub const CLEAN_SHOULDER: f32 = 0.8;

/// `[noise]`: sensor noise and phone-style smoothing (P1). Units are linear, diffuse white = 1.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct NoiseParams {
    /// ISO; 0 turns noise off. Shot noise grows with √(ISO / 100), read noise with ISO / 100.
    pub iso: f32,
    /// Shot-noise variance per unit signal at ISO 100 (σ² = shot · signal · ISO / 100).
    pub shot: f32,
    /// Read-noise σ at ISO 100.
    pub read: f32,
    /// Share of the noise that is independent per channel (colour noise), 0–1; doubled in deep shadows.
    pub chroma: f32,
    /// How much of the edge-aware smoothing is applied to brightness, 0–1 (keep below 1 so texture remains).
    pub smooth_luma: f32,
    /// How much of the edge-aware smoothing is applied to colour, 0–1.
    pub smooth_chroma: f32,
}

impl Default for NoiseParams {
    fn default() -> Self {
        NoiseParams { iso: 0.0, shot: 0.0, read: 0.0, chroma: 0.0, smooth_luma: 0.0, smooth_chroma: 0.0 }
    }
}

/// `[glare]`: light scattered in the lens (P2).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct GlareParams {
    /// Share of the energy spread into a wide glow around everything bright (0.01–0.03 is realistic).
    pub glow: f32,
    /// Glow radii (Gaussian σ) as fractions of the image diagonal; the glow energy is split evenly between them.
    pub glow_radii: Vec<f32>,
    /// Reddish halo strength on bright, high-contrast edges (film).
    pub halation: f32,
    /// Linear brightness above which halation starts.
    pub halation_threshold: f32,
    /// Veiling flare: share of the mean image colour spread evenly over the frame (lifts the blacks).
    pub veil: f32,
}

impl Default for GlareParams {
    fn default() -> Self {
        GlareParams { glow: 0.0, glow_radii: vec![0.004, 0.015, 0.05], halation: 0.0, halation_threshold: 0.7, veil: 0.0 }
    }
}

/// `[tone]`: camera tone and colour handling (P3).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct ToneParams {
    /// Mid-tone contrast around 18 % grey (1 = none).
    pub contrast: f32,
    /// Lifted toe: linear amount added at black, fading out quickly towards the mid-tones.
    pub toe: f32,
    /// Where the soft highlight shoulder starts (linear); [`CLEAN_SHOULDER`] is the Clean curve.
    pub shoulder: f32,
    /// White balance error in kelvin: positive renders warmer (as if the camera assumed a colder light).
    pub white_balance_k: f32,
    /// Green (+) / magenta (−) tint, as a fraction of the green channel.
    pub tint: f32,
    /// OkLCh chroma above which saturation is compressed.
    pub saturation_knee: f32,
    /// How strongly chroma above the knee is compressed (0 = off).
    pub saturation_compress: f32,
    /// Exposure offset in EV from the ideal (positive = brighter).
    pub exposure_ev: f32,
}

impl Default for ToneParams {
    fn default() -> Self {
        ToneParams {
            contrast: 1.0,
            toe: 0.0,
            shoulder: CLEAN_SHOULDER,
            white_balance_k: 0.0,
            tint: 0.0,
            saturation_knee: 0.12,
            saturation_compress: 0.0,
            exposure_ev: 0.0,
        }
    }
}

/// `[lens]`: lens defects (P4). Barrel distortion stays the scene's lens model (`lens.model`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct LensParams {
    /// Lateral chromatic aberration: red is magnified and blue shrunk by this fraction, so colour fringes grow
    /// towards the corners (0.0005–0.0015 is typical).
    pub chromatic_aberration: f32,
    /// Optical (cos⁴) vignetting, 0–1: 1 is the full natural falloff at the camera's focal length, lower values
    /// model a camera that corrects part of it. Stacks on the scene's artistic vignette.
    pub vignette: f32,
    /// Corner softness: blur σ at the image corner, as a fraction of the diagonal; it fades in with the radius².
    pub corner_softness: f32,
}

/// `[processing]`: phone-style processing (P5).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ProcessingParams {
    /// Unsharp-mask amount on brightness (0 = off; about 0.5 and up gives faint halos on edges).
    pub sharpen: f32,
    /// Unsharp-mask radius (σ) in pixels.
    pub sharpen_radius: f32,
    /// Local tone mapping, 0–1: lifts shadows and holds highlights relative to their surroundings (the "HDR" look).
    pub local_tone: f32,
    /// The size of "surroundings" for local tone mapping, as a fraction of the diagonal.
    pub local_tone_radius: f32,
    /// JPEG quality (1–100) the image is compressed with, artefacts included; 0 = no JPEG.
    pub jpeg_quality: u8,
}

/// `[frame]`: framing imperfections (P6). Roll, composition and aspect change the camera, not the pixels.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct FrameParams {
    /// Camera roll in degrees (the seed picks the direction).
    pub roll_deg: f32,
    /// Off-centre composition, 0–1: how far the print moves from the centre towards a rule-of-thirds point
    /// (the seed picks which one).
    pub composition: f32,
    /// Output aspect `[long, short]`, landscape, e.g. `[4, 3]` or `[3, 2]`; the long side keeps the requested size.
    pub aspect: Option<[f32; 2]>,
    /// Hand-held shake: the length of the blur trail as a fraction of the diagonal.
    pub shake: f32,
}

/// The effect settings of a look. The default changes nothing (the Clean look).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Sensor noise.
    pub noise: NoiseParams,
    /// Lens glare.
    pub glare: GlareParams,
    /// Tone and colour.
    pub tone: ToneParams,
    /// Lens defects.
    pub lens: LensParams,
    /// Phone-style processing.
    pub processing: ProcessingParams,
    /// Framing.
    pub frame: FrameParams,
}

impl Look {
    /// Whether developing with this look reproduces the Clean image exactly.
    pub fn is_identity(&self) -> bool {
        let n = &self.noise;
        let g = &self.glare;
        let t = &self.tone;
        (n.iso <= 0.0 || (n.shot <= 0.0 && n.read <= 0.0))
            && g.glow <= 0.0
            && g.halation <= 0.0
            && g.veil <= 0.0
            && t.contrast == 1.0
            && t.toe == 0.0
            && t.shoulder == CLEAN_SHOULDER
            && t.white_balance_k == 0.0
            && t.tint == 0.0
            && t.saturation_compress <= 0.0
            && t.exposure_ev == 0.0
            && self.lens == LensParams::default()
            && self.processing.sharpen <= 0.0
            && self.processing.local_tone <= 0.0
            && self.processing.jpeg_quality == 0
            && self.frame.roll_deg == 0.0
            && self.frame.composition <= 0.0
            && self.frame.aspect.is_none()
            && self.frame.shake <= 0.0
    }
}

/// A look file: label and description plus the effects.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct LookManifest {
    /// Upper-case label for the UI (defaults to the id).
    pub label: Option<String>,
    /// One sentence for tooltips and `layerlens looks`.
    pub description: String,
    /// Sort order in the UI (smaller first).
    pub order: i32,
    /// The effects.
    #[serde(flatten)]
    pub look: Look,
}

/// A loaded look.
#[derive(Clone, Debug)]
pub struct LookDef {
    /// File name without `.toml`; used in `.lens` files and on the command line.
    pub id: String,
    /// Upper-case UI label.
    pub label: String,
    /// One sentence.
    pub description: String,
    /// Sort order.
    pub order: i32,
    /// The effects.
    pub look: Look,
    /// The file it was loaded from (`None` for embedded built-ins).
    pub path: Option<PathBuf>,
    /// Changes whenever the look is (re)loaded.
    pub version: u64,
    stamp: Option<SystemTime>,
}

impl PartialEq for LookDef {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id && self.version == o.version
    }
}

/// Errors loading a look.
#[derive(Debug, Clone, thiserror::Error)]
pub enum LookError {
    /// The file is unreadable.
    #[error("look {id}: couldn't read {path}: {msg}")]
    Io {
        /// Look id.
        id: String,
        /// File.
        path: String,
        /// Cause.
        msg: String,
    },
    /// The TOML is invalid.
    #[error("look {id}: {msg}")]
    Toml {
        /// Look id.
        id: String,
        /// Cause.
        msg: String,
    },
}

impl LookDef {
    /// Parses a look from TOML text.
    pub fn parse(id: &str, text: &str) -> Result<LookDef, LookError> {
        let m: LookManifest = toml::from_str(text).map_err(|e| LookError::Toml { id: id.into(), msg: e.to_string() })?;
        Ok(LookDef {
            id: id.to_string(),
            label: m.label.clone().unwrap_or_else(|| id.to_uppercase()),
            description: m.description,
            order: m.order,
            look: m.look,
            path: None,
            version: NEXT_VERSION.fetch_add(1, Ordering::Relaxed),
            stamp: None,
        })
    }

    /// Loads a look file (`<id>.toml`).
    pub fn load(path: &Path) -> Result<LookDef, LookError> {
        let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let text =
            std::fs::read_to_string(path).map_err(|e| LookError::Io { id: id.clone(), path: path.display().to_string(), msg: e.to_string() })?;
        let mut d = LookDef::parse(&id, &text)?;
        d.path = Some(path.to_path_buf());
        d.stamp = stamp(path);
        Ok(d)
    }

    fn changed_on_disk(&self) -> bool {
        self.path.as_ref().is_some_and(|p| stamp(p) != self.stamp)
    }
}

fn stamp(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn is_look_file(p: &Path) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    p.is_file() && !name.starts_with('_') && !name.starts_with('.') && p.extension().is_some_and(|e| e == "toml")
}

/// The looks available to an application: the built-ins plus any loaded folders (a file overrides a built-in with
/// the same id).
#[derive(Clone, Debug, Default)]
pub struct Looks {
    defs: Vec<Arc<LookDef>>,
    dirs: Vec<PathBuf>,
}

static BUILTIN_LOOKS: OnceLock<Looks> = OnceLock::new();

impl Looks {
    /// The looks embedded from the workspace's `looks/` folder at build time.
    pub fn builtin() -> Looks {
        BUILTIN_LOOKS
            .get_or_init(|| {
                let mut c = Looks::default();
                for (id, bytes) in builtin::BUILTIN {
                    match LookDef::parse(id, &String::from_utf8_lossy(bytes)) {
                        Ok(d) => c.insert(d),
                        Err(e) => log::error!("built-in {e}"),
                    }
                }
                c
            })
            .clone()
    }

    fn insert(&mut self, d: LookDef) {
        self.defs.retain(|x| x.id != d.id);
        self.defs.push(Arc::new(d));
        self.defs.sort_by(|a, b| a.order.cmp(&b.order).then(a.id.cmp(&b.id)));
    }

    /// Loads every `.toml` file in `dir` (names starting with `_` are skipped). Returns the files that failed.
    pub fn load_dir(&mut self, dir: &Path) -> Vec<LookError> {
        let mut errors = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else { return errors };
        if !self.dirs.iter().any(|d| d == dir) {
            self.dirs.push(dir.to_path_buf());
        }
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| is_look_file(p)).collect();
        paths.sort();
        for p in paths {
            match LookDef::load(&p) {
                Ok(d) => self.insert(d),
                Err(e) => errors.push(e),
            }
        }
        errors
    }

    /// Reloads looks whose files changed on disk (and picks up new files). Returns the ids that changed, and errors
    /// for the ones that no longer load (those keep their last good definition).
    pub fn reload_changed(&mut self) -> (Vec<String>, Vec<LookError>) {
        let mut changed = Vec::new();
        let mut errors = Vec::new();
        for d in self.defs.clone() {
            let Some(path) = d.path.as_ref().filter(|_| d.changed_on_disk()) else { continue };
            match LookDef::load(path) {
                Ok(nd) => {
                    changed.push(nd.id.clone());
                    self.insert(nd);
                }
                Err(e) => {
                    let mut stale = (*d).clone();
                    stale.stamp = stamp(path);
                    self.insert(stale);
                    errors.push(e);
                }
            }
        }
        for dir in self.dirs.clone() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for p in entries.flatten().map(|e| e.path()).filter(|p| is_look_file(p)) {
                let id = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                if self.get(&id).is_some_and(|d| d.path.is_some()) {
                    continue;
                }
                match LookDef::load(&p) {
                    Ok(nd) => {
                        changed.push(nd.id.clone());
                        self.insert(nd);
                    }
                    Err(e) => errors.push(e),
                }
            }
        }
        (changed, errors)
    }

    /// All looks, in UI order.
    pub fn all(&self) -> &[Arc<LookDef>] {
        &self.defs
    }

    /// A look by id.
    pub fn get(&self, id: &str) -> Option<Arc<LookDef>> {
        self.defs.iter().find(|d| d.id.eq_ignore_ascii_case(id)).cloned()
    }
}

/// A look to develop a still with: the look, its strength and the noise seed.
#[derive(Clone, Debug, PartialEq)]
pub struct Develop {
    /// The look's id (recorded in the PNG metadata).
    pub id: String,
    /// The effects.
    pub look: Look,
    /// Scales the whole look, 0–1 (0 = Clean).
    pub strength: f32,
    /// Noise seed; the same seed gives the same image.
    pub seed: u32,
}

impl Default for Develop {
    fn default() -> Self {
        Develop::clean()
    }
}

impl Develop {
    /// The Clean look (no effects).
    pub fn clean() -> Develop {
        Develop { id: "clean".into(), look: Look::default(), strength: 1.0, seed: 0 }
    }

    /// A loaded look at `strength` (clamped to 0–1).
    pub fn new(def: &LookDef, strength: f32, seed: u32) -> Develop {
        Develop { id: def.id.clone(), look: def.look.clone(), strength: if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 1.0 }, seed }
    }

    /// Whether this changes nothing (the image is then the plain GPU output).
    pub fn is_identity(&self) -> bool {
        self.strength <= 0.0 || self.look.is_identity()
    }

    /// How this look frames a still of `size` pixels: the output size (after the aspect), the camera roll in
    /// radians and the pixel the print's centre should land on (`None` = the centre, as framed). Roll and
    /// composition scale with the strength; the seed picks the roll direction and the thirds point.
    pub fn framing(&self, size: [u32; 2]) -> Framing {
        let f = &self.look.frame;
        let s = if self.is_identity() { 0.0 } else { self.strength.clamp(0.0, 1.0) };
        let mut out = size;
        if s > 0.0
            && let Some([a, b]) = f.aspect.filter(|[a, b]| a.is_finite() && b.is_finite() && *a > 0.0 && *b > 0.0)
        {
            let long = size[0].max(size[1]) as f32;
            let ratio = a.max(b) / a.min(b);
            out = [long as u32, ((long / ratio).round() as u32).max(1)];
        }
        let h = develop::seed_hash(self.seed);
        let roll_sign = if h & 1 == 0 { 1.0 } else { -1.0 };
        let roll = roll_sign * (f.roll_deg * s).clamp(-10.0, 10.0).to_radians();
        let c = (f.composition * s).clamp(0.0, 1.0);
        let aim = (c > 0.0).then(|| {
            let (w, hh) = (out[0] as f32, out[1] as f32);
            let tx = if h & 2 == 0 { 1.0 / 3.0 } else { 2.0 / 3.0 };
            let ty = if h & 4 == 0 { 1.0 / 3.0 } else { 2.0 / 3.0 };
            [w * (0.5 + (tx - 0.5) * c), hh * (0.5 + (ty - 0.5) * c)]
        });
        Framing { size: out, roll, aim }
    }
}

/// The camera side of a look: see [`Develop::framing`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    /// Output size in pixels.
    pub size: [u32; 2],
    /// Camera roll in radians.
    pub roll: f32,
    /// The pixel the print's centre is aimed at, if off-centre.
    pub aim: Option<[f32; 2]>,
}
