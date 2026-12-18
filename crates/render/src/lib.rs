//! # layerlens-render
//!
//! A GPU path tracer (wgpu compute, WGSL) for LayerLens volumes: two-level DDA through the sparse brick volume,
//! sub-voxel walls from the per-layer distance field, surface detail as normal maps, filament translucency,
//! data-driven scenes (`scenes/<id>/scene.toml` + `scene.wgsl`, see [`settings`]), progressive refinement with an SVGF-style denoiser, depth of
//! field, vignette and a film tone curve, and named looks ([`look`]) that develop stills like a real camera.
//!
//! Bring your own GPU: every entry point takes `&wgpu::Device` and `&wgpu::Queue`. [`headless_device`] creates one
//! for hosts that have none. The library never creates a window or an event loop.
#![deny(missing_docs)]

mod area_light;
#[cfg(feature = "settings-book")]
mod book;
mod camera;
pub mod cpu;
mod gpu;
mod image_out;
#[cfg(feature = "looks")]
pub mod look;
mod scene;
mod setting_gpu;
pub mod settings;
mod shaders;
mod timer;
mod viewport;

pub use area_light::{AreaLight, LightKind};
pub use camera::{Camera, CameraFrame};
pub use gpu::{budget, headless_device, optional_features, required_limits};
pub use image_out::Image;
pub use scene::Scene;
pub use setting_gpu::compile_setting;
pub use settings::{Catalog, SceneError, SettingDef};

#[cfg(feature = "looks")]
pub use look::{Develop, LookDef, Looks};
use std::sync::Arc;
#[cfg(feature = "looks")]
pub use viewport::still_developed;
pub use viewport::{Hit, LinearImage, Status, Viewport, still, still_with_progress};

pub use wgpu;

/// Rendering errors.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No usable GPU adapter or device.
    #[error("no usable GPU: {0}")]
    GpuUnavailable(String),
    /// The device cannot hold the requested image or volume.
    #[error("the GPU cannot hold this: {0}")]
    Budget(String),
    /// Writing an image failed.
    #[error("couldn't write the image: {0}")]
    Image(String),
    /// Reading back from the GPU failed.
    #[error("GPU readback failed: {0}")]
    Readback(String),
    /// Cancelled through the token.
    #[error("cancelled")]
    Cancelled,
}

/// The bed plate copied by the bottom face (and shown in the bed setting).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Plate {
    /// Smooth PEI: glossy, faint scratches.
    #[default]
    SmoothPei,
    /// Textured PEI: pebble normal map, matte.
    TexturedPei,
    /// Engineering plate: semi-gloss.
    Engineering,
}

impl Plate {
    /// All plates.
    pub const ALL: [Plate; 3] = [Plate::SmoothPei, Plate::TexturedPei, Plate::Engineering];
    /// Upper-case label.
    pub fn label(self) -> &'static str {
        match self {
            Plate::SmoothPei => "SMOOTH",
            Plate::TexturedPei => "TEXTURED",
            Plate::Engineering => "ENGINEERING",
        }
    }
    /// Parses "smooth", "textured" or "engineering".
    pub fn parse(s: &str) -> Option<Plate> {
        Plate::ALL.into_iter().find(|p| p.label().eq_ignore_ascii_case(s.trim()))
    }
    /// From a slicer's `curr_bed_type` ("Textured PEI Plate").
    pub fn from_bed_type(s: &str) -> Plate {
        let s = s.to_ascii_lowercase();
        if s.contains("textured") {
            Plate::TexturedPei
        } else if s.contains("engineering") {
            Plate::Engineering
        } else {
            Plate::SmoothPei
        }
    }
    pub(crate) fn id(self) -> u32 {
        match self {
            Plate::SmoothPei => 0,
            Plate::TexturedPei => 1,
            Plate::Engineering => 2,
        }
    }
}

/// A real-lens model: a focal length on a full-frame (36 × 24 mm) sensor, with its typical barrel distortion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LensModel {
    /// The fitted pinhole camera, no distortion.
    #[default]
    None,
    /// 23 mm wide angle.
    Mm23,
    /// 27 mm.
    Mm27,
    /// 35 mm.
    Mm35,
}

impl LensModel {
    /// All models in display order.
    pub const ALL: [LensModel; 4] = [LensModel::None, LensModel::Mm23, LensModel::Mm27, LensModel::Mm35];
    /// Upper-case label.
    pub fn label(self) -> &'static str {
        match self {
            LensModel::None => "NONE",
            LensModel::Mm23 => "23 MM",
            LensModel::Mm27 => "27 MM",
            LensModel::Mm35 => "35 MM",
        }
    }
    /// The focal length in mm (35 mm equivalent), if any.
    pub fn focal_mm(self) -> Option<f32> {
        match self {
            LensModel::None => None,
            LensModel::Mm23 => Some(23.0),
            LensModel::Mm27 => Some(27.0),
            LensModel::Mm35 => Some(35.0),
        }
    }
    /// Radial distortion coefficient (Brown model on the radius normalised to the half diagonal; negative = barrel).
    pub fn k1(self) -> f32 {
        match self {
            LensModel::None => 0.0,
            LensModel::Mm23 => -0.10,
            LensModel::Mm27 => -0.07,
            LensModel::Mm35 => -0.035,
        }
    }
    /// Parses "none", "23mm", "27", "35 mm".
    pub fn parse(s: &str) -> Option<LensModel> {
        let t: String = s.trim().to_ascii_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
        match t.trim_end_matches("mm") {
            "none" | "off" | "" => Some(LensModel::None),
            "23" => Some(LensModel::Mm23),
            "27" => Some(LensModel::Mm27),
            "35" => Some(LensModel::Mm35),
            _ => None,
        }
    }
}

/// Camera lens and image effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    /// Depth of field on.
    pub dof: bool,
    /// Thin-lens aperture radius in mm.
    pub aperture_mm: f32,
    /// A focus point chosen by clicking; `None` uses the setting's default focus.
    pub focus: Option<[f32; 3]>,
    /// Moves the focal plane along the view, in mm (positive = farther away).
    pub focus_shift_mm: f32,
    /// Lens model (focal length and distortion).
    pub model: LensModel,
    /// Vignette on.
    pub vignette: bool,
    /// Vignette strength (1 = as specified).
    pub vignette_strength: f32,
}

/// Options shared by every setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingOptions {
    /// Lens and image effects.
    pub lens: Lens,
    /// Bed plate for the bottom face (and the bed setting's surface).
    pub plate: Plate,
    /// Backlit mode (lithophanes).
    pub backlit: bool,
    /// Non-metals reflect their surroundings (sky, scene, print) through a GGX lobe, not only the key light
    /// (IMPROVEMENT.md R1). On by default; off gives the look of renders before R1.
    pub reflections: bool,
    /// Overall strength of the print imperfections, 0–1 (IMPROVEMENT.md R5): banding, strings, support scars,
    /// layer colour shifts, dust, fingerprints, overhang bloom. The scene's `[imperfections]` sets the default and
    /// weights each effect; 0 renders the perfect print of before R5.
    pub imperfections: f32,
}

/// The environment the print is shown in: a scene definition (a folder in `scenes/`, see [`settings`]) and the
/// user's options for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    /// The scene definition.
    pub def: Arc<SettingDef>,
    /// Lens, plate and backlit options.
    pub options: SettingOptions,
}

impl Default for Setting {
    fn default() -> Self {
        Setting::studio()
    }
}

impl Setting {
    /// A setting with the scene's default options.
    pub fn new(def: Arc<SettingDef>) -> Setting {
        let m = &def.manifest;
        let plate = m.plate.default.as_deref().and_then(Plate::parse).unwrap_or_default();
        let model = m.lens.model.as_deref().and_then(LensModel::parse).unwrap_or_default();
        Setting {
            options: SettingOptions {
                lens: Lens {
                    dof: m.lens.dof,
                    aperture_mm: m.lens.aperture_mm,
                    focus: None,
                    focus_shift_mm: 0.0,
                    model,
                    vignette: m.lens.vignette,
                    vignette_strength: m.lens.vignette_strength,
                },
                plate,
                backlit: false,
                reflections: true,
                imperfections: if m.imperfections.strength.is_finite() { m.imperfections.strength.clamp(0.0, 1.0) } else { 1.0 },
            },
            def,
        }
    }

    /// A built-in scene by id (`None` if there is no such built-in).
    pub fn named(id: &str) -> Option<Setting> {
        Catalog::builtin().get(id).map(Setting::new)
    }

    fn builtin_or_first(id: &str) -> Setting {
        let c = Catalog::builtin();
        let def = c.get(id).or_else(|| c.all().first().cloned()).expect("built-in scenes are embedded at build time");
        Setting::new(def)
    }

    /// The built-in studio.
    pub fn studio() -> Setting {
        Setting::builtin_or_first("studio")
    }
    /// The built-in book on a pillow.
    #[cfg(feature = "settings-book")]
    pub fn book() -> Setting {
        Setting::builtin_or_first("book")
    }
    /// The same scene with its default options.
    pub fn defaults(&self) -> Setting {
        Setting::new(self.def.clone())
    }
    /// The options.
    pub fn options(&self) -> &SettingOptions {
        &self.options
    }
    /// The options, mutable.
    pub fn options_mut(&mut self) -> &mut SettingOptions {
        &mut self.options
    }
    /// Switches to another scene with its defaults, keeping the plate, backlit, reflections, imperfections and
    /// lens-model choices.
    pub fn with_def(&self, def: Arc<SettingDef>) -> Setting {
        let mut s = Setting::new(def);
        s.options.plate = self.options.plate;
        s.options.backlit = self.options.backlit;
        s.options.reflections = self.options.reflections;
        s.options.imperfections = self.options.imperfections;
        s.options.lens.model = self.options.lens.model;
        s
    }
    /// The scene id (its folder name).
    pub fn id(&self) -> &str {
        &self.def.id
    }
    /// The scene's UI label.
    pub fn label(&self) -> &str {
        &self.def.label
    }
    /// The built-in scene for a print of this height (see `[auto]` in the manifests).
    pub fn auto(height_mm: f32) -> Setting {
        Catalog::builtin().auto(height_mm).map(Setting::new).unwrap_or_default()
    }
}

/// The key light: a softbox placed by azimuth and elevation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Azimuth in degrees (135 = from the upper left).
    pub azimuth_deg: f32,
    /// Elevation in degrees, at least 5.
    pub elevation_deg: f32,
}

impl Default for Light {
    fn default() -> Self {
        Light { azimuth_deg: 135.0, elevation_deg: 40.0 }
    }
}

impl Light {
    /// Minimum elevation (the light can't go under the table).
    pub const MIN_ELEVATION: f32 = 5.0;

    /// The light clamped to valid values.
    pub fn clamped(self) -> Light {
        Light { azimuth_deg: self.azimuth_deg.rem_euclid(360.0), elevation_deg: self.elevation_deg.clamp(Light::MIN_ELEVATION, 90.0) }
    }

    /// Unit direction towards the light. Azimuth is measured in the image plane of the default camera: 90° is
    /// straight up the screen, 180° is from the left.
    pub fn direction(&self) -> [f32; 3] {
        let l = self.clamped();
        let az = l.azimuth_deg.to_radians();
        let el = l.elevation_deg.to_radians();
        [el.cos() * az.cos(), el.cos() * az.sin(), el.sin()]
    }
}

/// What to colour the print by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ColorBy {
    /// Filament colours (the photo-realistic default).
    #[default]
    Filament,
    /// Slicer feature.
    Feature,
    /// Layer print time.
    LayerTime,
}

/// Clipping and display options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Highest visible layer (inclusive); `None` shows all.
    pub max_layer: Option<u32>,
    /// Bit mask of hidden features (bit = `Feature as u8`).
    pub hidden_features: u16,
    /// Colour mode.
    pub color_by: ColorBy,
    /// Highlight the cut face when clipping layers.
    pub cut_highlight: bool,
}

impl Default for View {
    fn default() -> Self {
        View { max_layer: None, hidden_features: 0, color_by: ColorBy::Filament, cut_highlight: false }
    }
}

impl View {
    /// Whether a feature is hidden.
    pub fn is_hidden(&self, f: layerlens_toolpath::Feature) -> bool {
        self.hidden_features & (1 << f as u16) != 0
    }
    /// Shows or hides a feature.
    pub fn set_hidden(&mut self, f: layerlens_toolpath::Feature, hidden: bool) {
        if hidden {
            self.hidden_features |= 1 << f as u16;
        } else {
            self.hidden_features &= !(1 << f as u16);
        }
    }
}

/// Rendering quality for [`Viewport::draw`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quality {
    /// Interactive: quick preview while `moving` (and for the settle delay after), then progressive refinement.
    Interactive {
        /// The camera or light is being dragged.
        moving: bool,
    },
    /// Always progressive, no settle delay (headless use).
    Progressive,
}

/// Options for [`still`] images.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Still {
    /// Samples per pixel.
    pub samples: u32,
    /// Run the denoiser.
    pub denoise: bool,
}

impl Default for Still {
    fn default() -> Self {
        Still { samples: 512, denoise: true }
    }
}
