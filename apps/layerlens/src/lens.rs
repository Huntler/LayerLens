//! `.lens` scene files: a readable header line `LAYERLENS SCENE 1`, TOML, a NUL byte, then the G-code (or
//! `.gcode.3mf`) bytes as is. Unknown keys are ignored; out-of-range values are clamped, never rejected.

use layerlens_simulate::config::SimConfig;

use crate::sim::Sim;
use serde::{Deserialize, Serialize};

use layerlens_gcode::Feature;
use layerlens_optics as optics;
use layerlens_render as render;
use layerlens_voxel as voxel;

/// The header line.
pub const MAGIC: &[u8] = b"LAYERLENS SCENE 1\n";

/// Errors reading or writing scene files.
#[derive(Debug, thiserror::Error)]
pub enum LensError {
    /// Not a scene file.
    #[error("not a LayerLens scene file")]
    NotLens,
    /// The TOML part is broken.
    #[error("the scene settings can't be read: {0}")]
    Toml(String),
    /// Writing failed.
    #[error("couldn't write the scene: {0}")]
    Io(#[from] std::io::Error),
}

/// `[source]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// Original file name.
    pub file: Option<String>,
    /// Plate of a `.gcode.3mf`.
    pub plate: Option<u32>,
    /// Show the project's assembly instead of the plate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assembly: Option<bool>,
}

/// One `[[filament]]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensFilament {
    /// Tool index.
    pub tool: u32,
    /// Name.
    pub name: String,
    /// "#RRGGBB".
    pub color: String,
    /// TD in mm.
    pub td: f32,
    /// "matte", "basic", "silk" or "translucent".
    pub surface: String,
}

impl Default for LensFilament {
    fn default() -> Self {
        LensFilament { tool: 0, name: String::new(), color: "#FFFFFF".into(), td: 5.6, surface: "basic".into() }
    }
}

/// `[resolution]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensResolution {
    /// "draft", "standard", "hero" or a size in mm.
    pub value: Option<toml::Value>,
}

/// `[model]`: how the print is placed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensPlacement {
    /// Rotation about the vertical (z) axis in degrees, counter-clockwise seen from above.
    pub rotation_z: Option<f32>,
}

/// `[view]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensView {
    /// Highest visible layer.
    pub max_layer: Option<u32>,
    /// Hidden features ("wipe-tower", "skirt", "support", …).
    pub hidden: Vec<String>,
    /// "filament", "feature" or "layer-time".
    pub color_by: Option<String>,
}

/// `[setting]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensSetting {
    /// The scene id: a folder name in `scenes/` ("studio", "book", "bed", or your own).
    pub kind: Option<String>,
    /// "smooth", "textured" or "engineering".
    pub plate: Option<String>,
    /// Depth of field.
    pub dof: Option<bool>,
    /// Aperture radius in mm.
    pub aperture: Option<f32>,
    /// Vignette.
    pub vignette: Option<bool>,
    /// Vignette strength.
    pub vignette_strength: Option<f32>,
    /// Backlit mode.
    pub backlit: Option<bool>,
    /// Non-metal environment reflections (default on; files from before R1 don't set it and get them too).
    pub reflections: Option<bool>,
    /// Print imperfections, 0–1 (IMPROVEMENT.md R5; default: the scene's `[imperfections] strength`).
    pub imperfections: Option<f32>,
    /// Focus point.
    pub focus: Option<[f32; 3]>,
    /// Focal plane shift in mm (positive = farther).
    pub focus_shift: Option<f32>,
    /// Lens model: "none", "23mm", "27mm" or "35mm".
    pub lens: Option<String>,
}

/// `[camera]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensCamera {
    /// Yaw in radians.
    pub yaw: Option<f32>,
    /// Pitch in radians.
    pub pitch: Option<f32>,
    /// Zoom.
    pub zoom: Option<f32>,
    /// Pan in points.
    pub pan: Option<[f32; 2]>,
}

/// `[light]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensLight {
    /// Azimuth in degrees.
    pub azimuth: Option<f32>,
    /// Elevation in degrees.
    pub elevation: Option<f32>,
}

/// `[output]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensOutput {
    /// Image width.
    pub width: Option<u32>,
    /// Image height.
    pub height: Option<u32>,
    /// Samples per pixel.
    pub samples: Option<u32>,
    /// Denoise.
    pub denoise: Option<bool>,
    /// Adaptive sampling: converged tiles stop tracing (PERFORMANCE.md item 4).
    pub adaptive: Option<bool>,
    /// Post-processing look: a file name in `looks/` ("clean", "phone", or your own).
    pub look: Option<String>,
    /// Look strength, 0–1.
    pub look_strength: Option<f32>,
}

/// `[simulation]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensSimulation {
    /// Whether the print is shown simulated.
    pub on: Option<bool>,
    /// The simulation config as JSON, as in a `--sim` file.
    pub config: Option<String>,
}

/// The TOML part of a scene file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensScene {
    /// Source file.
    pub source: Source,
    /// Filament overrides per tool.
    pub filament: Vec<LensFilament>,
    /// Voxel resolution.
    pub resolution: LensResolution,
    /// Placement of the print.
    pub model: LensPlacement,
    /// Clipping and display.
    pub view: LensView,
    /// Setting and lens.
    pub setting: LensSetting,
    /// Camera.
    pub camera: LensCamera,
    /// Light.
    pub light: LensLight,
    /// Output image.
    pub output: LensOutput,
    /// Print simulation.
    pub simulation: LensSimulation,
}

impl LensScene {
    /// The simulation the scene was saved with, or `None` for a scene from before there was one. It belongs to the
    /// scene: no config file stands behind it.
    pub fn simulation(&self) -> Option<Sim> {
        let on = self.simulation.on?;
        let mut sim = Sim::default();
        sim.on = on;
        match SimConfig::from_json(self.simulation.config.as_deref().unwrap_or("{}")) {
            Ok((config, warnings)) => {
                warnings.iter().for_each(|w| log::warn!("simulation config of the scene: {w}"));
                sim.config = config;
            }
            Err(e) => sim.problem = Some(format!("The scene's simulation config: {e}. Showing the defaults.")),
        }
        Some(sim)
    }
}

/// Whether bytes are a scene file.
pub fn is_lens(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Splits a scene file into its settings and the embedded G-code bytes.
pub fn read(bytes: &[u8]) -> Result<(LensScene, Vec<u8>), LensError> {
    if !is_lens(bytes) {
        return Err(LensError::NotLens);
    }
    let rest = &bytes[MAGIC.len()..];
    let nul = rest.iter().position(|&b| b == 0).ok_or(LensError::NotLens)?;
    let text = String::from_utf8_lossy(&rest[..nul]);
    let scene: LensScene = toml::from_str(&text).map_err(|e| LensError::Toml(e.to_string()))?;
    Ok((scene, rest[nul + 1..].to_vec()))
}

/// Builds a scene file.
pub fn write(scene: &LensScene, source: &[u8]) -> Result<Vec<u8>, LensError> {
    let text = toml::to_string_pretty(scene).map_err(|e| LensError::Toml(e.to_string()))?;
    let mut out = Vec::with_capacity(MAGIC.len() + text.len() + 1 + source.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(text.as_bytes());
    out.push(0);
    out.extend_from_slice(source);
    Ok(out)
}

/// Writes a scene file atomically (only on explicit save).
pub fn save(path: &std::path::Path, scene: &LensScene, source: &[u8]) -> Result<(), LensError> {
    let bytes = write(scene, source)?;
    let tmp = path.with_extension("lens.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// The slug of a feature in scene files and on the command line.
pub fn feature_slug(f: Feature) -> &'static str {
    match f {
        Feature::OuterWall => "outer-wall",
        Feature::InnerWall => "inner-wall",
        Feature::Top => "top",
        Feature::Bottom => "bottom",
        Feature::SparseInfill => "sparse-infill",
        Feature::SolidInfill => "solid-infill",
        Feature::Bridge => "bridge",
        Feature::Support => "support",
        Feature::Ironing => "ironing",
        Feature::WipeTower => "wipe-tower",
        Feature::SkirtBrim => "skirt",
        Feature::Other => "other",
    }
}

/// Parses a feature slug ("wipe-tower", "skirt", "brim", "support", …).
pub fn parse_feature(s: &str) -> Option<Feature> {
    let s = s.trim().to_ascii_lowercase();
    if s == "brim" || s == "skirt-brim" {
        return Some(Feature::SkirtBrim);
    }
    if s == "prime-tower" {
        return Some(Feature::WipeTower);
    }
    Feature::ALL.into_iter().find(|f| feature_slug(*f) == s)
}

impl LensScene {
    /// The resolution, if set.
    pub fn resolution(&self) -> Option<voxel::Resolution> {
        match &self.resolution.value {
            Some(toml::Value::String(s)) => voxel::Resolution::parse(s),
            Some(toml::Value::Float(f)) => Some(voxel::Resolution::Custom((*f as f32).clamp(0.05, 1.0))),
            Some(toml::Value::Integer(i)) => Some(voxel::Resolution::Custom((*i as f32).clamp(0.05, 1.0))),
            _ => None,
        }
    }

    /// Applies the setting section on top of `base`, looking the scene up in `catalog` (an unknown scene keeps
    /// `base`'s scene; see [`LensScene::missing_scene`]).
    pub fn setting(&self, base: render::Setting, catalog: &render::Catalog) -> render::Setting {
        let s = &self.setting;
        let mut out = match s.kind.as_deref().and_then(|id| catalog.get(id)) {
            Some(def) => base.with_def(def),
            None => base,
        };
        let o = out.options_mut();
        if let Some(p) = &s.plate {
            o.plate = render::Plate::ALL.into_iter().find(|x| x.label().eq_ignore_ascii_case(p)).unwrap_or(o.plate);
        }
        if let Some(v) = s.dof {
            o.lens.dof = v;
        }
        if let Some(v) = s.aperture {
            o.lens.aperture_mm = v.clamp(0.0, 15.0);
        }
        if let Some(v) = s.vignette {
            o.lens.vignette = v;
        }
        if let Some(v) = s.vignette_strength {
            o.lens.vignette_strength = v.clamp(0.0, 2.0);
        }
        if let Some(v) = s.backlit {
            o.backlit = v;
        }
        if let Some(v) = s.reflections {
            o.reflections = v;
        }
        if let Some(v) = s.imperfections.filter(|v| v.is_finite()) {
            o.imperfections = v.clamp(0.0, 1.0);
        }
        if let Some(v) = s.focus_shift.filter(|v| v.is_finite()) {
            o.lens.focus_shift_mm = v.clamp(-1000.0, 1000.0);
        }
        if let Some(m) = s.lens.as_deref().and_then(render::LensModel::parse) {
            o.lens.model = m;
        }
        if let Some(f) = s.focus {
            o.lens.focus = f.iter().all(|x| x.is_finite()).then_some(f);
        }
        out
    }

    /// The scene id this file asks for when `catalog` doesn't have it (so callers can warn).
    pub fn missing_scene(&self, catalog: &render::Catalog) -> Option<String> {
        self.setting.kind.clone().filter(|id| catalog.get(id).is_none())
    }

    /// The camera on top of `base`, clamped.
    pub fn camera(&self, base: render::Camera) -> render::Camera {
        let c = &self.camera;
        let fin = |v: Option<f32>, d: f32| v.filter(|x| x.is_finite()).unwrap_or(d);
        render::Camera {
            yaw: fin(c.yaw, base.yaw),
            pitch: fin(c.pitch, base.pitch),
            zoom: fin(c.zoom, base.zoom),
            pan: c.pan.filter(|p| p.iter().all(|x| x.is_finite())).unwrap_or(base.pan),
        }
        .clamped()
    }

    /// The print's rotation about z in degrees, normalised to −180…180 (0 when unset).
    pub fn rotation_z_deg(&self) -> f32 {
        self.model.rotation_z.filter(|v| v.is_finite()).map_or(0.0, normalize_deg)
    }

    /// The light, clamped.
    pub fn light(&self) -> render::Light {
        let d = render::Light::default();
        render::Light {
            azimuth_deg: self.light.azimuth.filter(|x| x.is_finite()).unwrap_or(d.azimuth_deg),
            elevation_deg: self.light.elevation.filter(|x| x.is_finite()).unwrap_or(d.elevation_deg),
        }
        .clamped()
    }

    /// The look id and strength (clamped to 0–1, default 1), if the file names a look.
    pub fn look(&self) -> Option<(String, f32)> {
        let id = self.output.look.clone().filter(|s| !s.trim().is_empty())?;
        let s = self.output.look_strength.filter(|v| v.is_finite()).map_or(1.0, |v| v.clamp(0.0, 1.0));
        Some((id, s))
    }

    /// The view options.
    pub fn view(&self) -> render::View {
        let mut v = render::View { max_layer: self.view.max_layer, ..Default::default() };
        for h in &self.view.hidden {
            if let Some(f) = parse_feature(h) {
                v.set_hidden(f, true);
            }
        }
        v.color_by = match self.view.color_by.as_deref() {
            Some("feature") => render::ColorBy::Feature,
            Some("layer-time") => render::ColorBy::LayerTime,
            _ => render::ColorBy::Filament,
        };
        v
    }

    /// Filaments with this file's overrides applied to `base`.
    pub fn filaments(&self, base: &[optics::Filament]) -> Vec<optics::Filament> {
        let mut out = base.to_vec();
        for f in &self.filament {
            let i = (f.tool as usize).min(15);
            while out.len() <= i {
                out.push(optics::Filament::from_color("Filament", [240, 240, 240]));
            }
            let o = &mut out[i];
            if !f.name.is_empty() {
                o.name = f.name.clone();
            }
            if let Some(c) = optics::parse_hex(&f.color) {
                o.color = c;
            }
            if f.td.is_finite() {
                o.td_mm = f.td.clamp(0.1, 50.0);
                o.td_estimated = false;
            }
            if let Some(s) = optics::Surface::parse(&f.surface) {
                o.surface = s;
            }
        }
        out
    }

    /// Records the full state.
    pub fn capture(state: &CaptureState<'_>) -> LensScene {
        LensScene {
            source: Source { file: Some(state.source_name.to_string()), plate: state.plate, assembly: state.assembly.then_some(true) },
            filament: state
                .filaments
                .iter()
                .enumerate()
                .map(|(i, f)| LensFilament {
                    tool: i as u32,
                    name: f.name.clone(),
                    color: f.hex(),
                    td: f.td_mm,
                    surface: f.surface.label().to_lowercase(),
                })
                .collect(),
            resolution: LensResolution {
                value: Some(match state.resolution {
                    voxel::Resolution::Custom(r) => toml::Value::Float(r as f64),
                    r => toml::Value::String(r.label().to_lowercase()),
                }),
            },
            model: LensPlacement { rotation_z: Some(normalize_deg(state.rotation_z_deg)) },
            view: LensView {
                max_layer: state.view.max_layer,
                hidden: Feature::ALL.into_iter().filter(|f| state.view.is_hidden(*f)).map(|f| feature_slug(f).to_string()).collect(),
                color_by: Some(
                    match state.view.color_by {
                        render::ColorBy::Filament | render::ColorBy::Findings => "filament",
                        render::ColorBy::Feature => "feature",
                        render::ColorBy::LayerTime => "layer-time",
                    }
                    .into(),
                ),
            },
            setting: LensSetting::of(&state.setting),
            camera: LensCamera::of(&state.camera),
            light: LensLight::of(&state.light),
            output: LensOutput {
                width: Some(state.output[0]),
                height: Some(state.output[1]),
                samples: Some(state.samples),
                denoise: Some(state.denoise),
                adaptive: Some(state.adaptive),
                look: Some(state.look.to_string()),
                look_strength: Some(state.look_strength),
            },
            simulation: LensSimulation { on: Some(state.sim.is_on()), config: Some(state.sim.config.to_json()) },
        }
    }
}

impl LensSetting {
    /// Records a setting.
    pub fn of(setting: &render::Setting) -> LensSetting {
        let o = setting.options();
        LensSetting {
            kind: Some(setting.id().to_string()),
            plate: Some(o.plate.label().to_lowercase()),
            dof: Some(o.lens.dof),
            aperture: Some(o.lens.aperture_mm),
            vignette: Some(o.lens.vignette),
            vignette_strength: Some(o.lens.vignette_strength),
            backlit: Some(o.backlit),
            reflections: Some(o.reflections),
            imperfections: Some(o.imperfections),
            focus: o.lens.focus,
            focus_shift: Some(o.lens.focus_shift_mm),
            lens: Some(o.lens.model.label().to_lowercase().replace(' ', "")),
        }
    }
}

impl LensCamera {
    /// Records a camera.
    pub fn of(c: &render::Camera) -> LensCamera {
        LensCamera { yaw: Some(c.yaw), pitch: Some(c.pitch), zoom: Some(c.zoom), pan: Some(c.pan) }
    }
}

impl LensLight {
    /// Records a light.
    pub fn of(l: &render::Light) -> LensLight {
        LensLight { azimuth: Some(l.azimuth_deg), elevation: Some(l.elevation_deg) }
    }
}

/// Everything [`LensScene::capture`] records.
pub struct CaptureState<'a> {
    /// Source file name.
    pub source_name: &'a str,
    /// The assembly is shown instead of the plate.
    pub assembly: bool,
    /// Plate.
    pub plate: Option<u32>,
    /// Filaments.
    pub filaments: &'a [optics::Filament],
    /// Resolution.
    pub resolution: voxel::Resolution,
    /// The print's rotation about z in degrees.
    pub rotation_z_deg: f32,
    /// View.
    pub view: render::View,
    /// Setting.
    pub setting: render::Setting,
    /// Camera.
    pub camera: render::Camera,
    /// Light.
    pub light: render::Light,
    /// Output size.
    pub output: [u32; 2],
    /// Samples.
    pub samples: u32,
    /// Denoise.
    pub denoise: bool,
    /// Adaptive sampling.
    pub adaptive: bool,
    /// Look id.
    pub look: &'a str,
    /// Look strength, 0–1.
    pub look_strength: f32,
    /// The simulation.
    pub sim: &'a Sim,
}

/// An angle in degrees mapped to −180…180.
pub fn normalize_deg(deg: f32) -> f32 {
    if !deg.is_finite() {
        return 0.0;
    }
    let d = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if d == -180.0 { 180.0 } else { d }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_clamping() {
        let scene = LensScene {
            camera: LensCamera { yaw: Some(1.0), pitch: Some(9.0), zoom: Some(100.0), pan: None },
            light: LensLight { azimuth: Some(400.0), elevation: Some(-20.0) },
            output: LensOutput { look: Some("phone".into()), look_strength: Some(3.0), ..Default::default() },
            ..Default::default()
        };
        let bytes = write(&scene, b"G1 X1\n").expect("write");
        let (back, payload) = read(&bytes).expect("read");
        assert_eq!(back, scene);
        assert_eq!(payload, b"G1 X1\n");
        let c = back.camera(render::Camera::default());
        assert!(c.pitch <= 1.45 && c.zoom <= 30.0);
        let l = back.light();
        assert!((l.azimuth_deg - 40.0).abs() < 1e-3 && l.elevation_deg >= 5.0);
        assert_eq!(back.look(), Some(("phone".to_string(), 1.0)));
        assert_eq!(LensScene::default().look(), None);
        assert_eq!(LensScene::default().rotation_z_deg(), 0.0);
        let r = LensScene { model: LensPlacement { rotation_z: Some(450.0) }, ..Default::default() };
        assert_eq!(r.rotation_z_deg(), 90.0);
        assert_eq!(normalize_deg(-270.0), 90.0);
        assert_eq!(normalize_deg(-180.0), 180.0);
    }

    #[test]
    fn the_simulation_is_kept() {
        let mut sim = Sim::default();
        sim.switch(true);
        sim.config.effects.ghosting = 2.5;
        let simulation = LensSimulation { on: Some(sim.is_on()), config: Some(sim.config.to_json()) };
        let bytes = write(&LensScene { simulation, ..Default::default() }, b"G1 X1\n").expect("write");
        let back = read(&bytes).expect("read").0.simulation().expect("a simulation");
        assert!(back.is_on() && back.file.is_none());
        assert_eq!(back.config, sim.config);
        assert!(LensScene::default().simulation().is_none());
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let text = "[camera]\nyaw = 0.5\nfuture_key = 3\n[whatever]\nx = 1\n";
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(text.as_bytes());
        bytes.push(0);
        let (s, _) = read(&bytes).expect("read");
        assert_eq!(s.camera.yaw, Some(0.5));
    }

    #[test]
    fn features() {
        assert_eq!(parse_feature("wipe-tower"), Some(Feature::WipeTower));
        assert_eq!(parse_feature("brim"), Some(Feature::SkirtBrim));
        assert_eq!(parse_feature("nope"), None);
    }
}
