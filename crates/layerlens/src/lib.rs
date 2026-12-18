//! # LayerLens
//!
//! Turns a sliced print (G-code) into a photo-realistic image of the finished object: GPU path tracing with
//! denoising, depth of field and a vignette, in a studio, on an open book, or on the print bed.
//!
//! This facade re-exports the pipeline crates and adds one-call helpers:
//!
//! ```no_run
//! use layerlens::{gcode, optics, render, voxel, HeaderFilaments};
//!
//! let cancel = gcode::Cancel::new();
//! let paths = gcode::read_path("benchy.gcode", &gcode::Options::default(), &(), &cancel)?;
//! let filaments = paths.header_filaments(&optics::Library::builtin());
//! let (device, queue) = render::headless_device()?;
//! let volume = voxel::build(&paths, voxel::Resolution::Standard, &render::budget(&device), &(), &cancel)?;
//! let scene = render::Scene::new(&device, &queue, &volume, &filaments, render::Setting::studio());
//! let image = render::still(&device, &queue, &scene, &render::Camera::hero(&scene), &render::Light::default(),
//!     [1024, 1024], render::Still { samples: 128, denoise: true })?;
//! image.save_png("shot.png")?;
//! # Ok::<(), layerlens::Error>(())
//! ```
#![deny(missing_docs)]

pub mod lens;

pub use layerlens_gcode as gcode;
pub use layerlens_optics as optics;
pub use layerlens_render as render;
pub use layerlens_voxel as voxel;

#[cfg(feature = "egui")]
pub use layerlens_egui as egui_widget;

/// Any LayerLens error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Reading G-code.
    #[error(transparent)]
    Gcode(#[from] gcode::Error),
    /// Building the volume.
    #[error(transparent)]
    Voxel(#[from] voxel::Error),
    /// Rendering.
    #[error(transparent)]
    Render(#[from] render::Error),
    /// A scene file.
    #[error(transparent)]
    Lens(#[from] lens::LensError),
    /// Filesystem.
    #[error("couldn't read {path}: {source}")]
    Io {
        /// The file.
        path: String,
        /// The cause.
        source: std::io::Error,
    },
}

/// Filaments from a print's header, completed from a library.
pub trait HeaderFilaments {
    /// One filament per tool: the header colour, TD and surface from the closest library entry (or estimated).
    fn header_filaments(&self, library: &optics::Library) -> Vec<optics::Filament>;
}

impl HeaderFilaments for gcode::Toolpaths {
    fn header_filaments(&self, library: &optics::Library) -> Vec<optics::Filament> {
        self.tools
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let color = t.color.unwrap_or(optics::DEFAULT_PALETTE[i % optics::DEFAULT_PALETTE.len()]);
                library.resolve(color, t.name.as_deref())
            })
            .collect()
    }
}

/// What [`load`] read.
pub struct Loaded {
    /// The toolpaths.
    pub paths: gcode::Toolpaths,
    /// The scene settings when the file was a `.lens` scene.
    pub scene: Option<lens::LensScene>,
    /// The raw source (G-code or `.gcode.3mf` bytes), kept for saving scenes.
    pub source: Vec<u8>,
    /// The source file name.
    pub source_name: String,
    /// Plates available in a `.gcode.3mf` (empty for plain G-code).
    pub plates: Vec<u32>,
    /// The plate that was read.
    pub plate: Option<u32>,
}

/// Reads a `.gcode`, `.gcode.3mf` or `.lens` file. `plate` selects a plate of a `.gcode.3mf` (default: the first).
pub fn load(
    path: &std::path::Path,
    plate: Option<u32>,
    opts: &gcode::Options,
    progress: &dyn gcode::Progress,
    cancel: &gcode::Cancel,
) -> Result<Loaded, Error> {
    let bytes = std::fs::read(path).map_err(|e| Error::Io { path: path.display().to_string(), source: e })?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    load_bytes(bytes, &name, plate, opts, progress, cancel)
}

/// Like [`load`], from memory.
pub fn load_bytes(
    bytes: Vec<u8>,
    name: &str,
    plate: Option<u32>,
    opts: &gcode::Options,
    progress: &dyn gcode::Progress,
    cancel: &gcode::Cancel,
) -> Result<Loaded, Error> {
    if lens::is_lens(&bytes) {
        let (scene, payload) = lens::read(&bytes)?;
        let plate = plate.or(scene.source.plate);
        let mut l = load_bytes(payload, &scene.source.file.clone().unwrap_or_else(|| name.to_string()), plate, opts, progress, cancel)?;
        l.scene = Some(scene);
        return Ok(l);
    }
    if bytes.starts_with(b"PK") {
        #[cfg(feature = "gcode-3mf")]
        {
            let plates = gcode::plates_3mf(&bytes)?;
            let p = plate.filter(|p| plates.contains(p)).or(plates.first().copied()).ok_or(gcode::Error::PlateNotFound(1))?;
            let paths = gcode::read_3mf(&bytes, p, opts, progress, cancel)?;
            return Ok(Loaded { paths, scene: None, source: bytes, source_name: name.to_string(), plates, plate: Some(p) });
        }
        #[cfg(not(feature = "gcode-3mf"))]
        return Err(gcode::Error::Unsupported(".gcode.3mf".into()).into());
    }
    if bytes.starts_with(b"GCDE") {
        return Err(gcode::Error::Unsupported(".bgcode (Prusa binary G-code) is not supported yet".into()).into());
    }
    let paths = gcode::read_bytes(&bytes, opts, progress, cancel)?;
    Ok(Loaded { paths, scene: None, source: bytes, source_name: name.to_string(), plates: Vec::new(), plate: None })
}

/// One call: G-code file in, PNG out, with defaults (studio or book chosen by the print's height).
pub fn render_file(input: &std::path::Path, output: &std::path::Path, size: [u32; 2], samples: u32) -> Result<(), Error> {
    let cancel = gcode::Cancel::new();
    let loaded = load(input, None, &gcode::Options::default(), &(), &cancel)?;
    let filaments = loaded.paths.header_filaments(&optics::Library::builtin());
    let (device, queue) = render::headless_device()?;
    let volume = voxel::build(&loaded.paths, voxel::Resolution::Standard, &render::budget(&device), &(), &cancel)?;
    let setting = render::Setting::auto(loaded.paths.model_bounds.size()[2]);
    let scene = render::Scene::from_arc(&device, &queue, std::sync::Arc::new(volume), &filaments, setting);
    let image = render::still(
        &device,
        &queue,
        &scene,
        &render::Camera::hero(&scene),
        &render::Light::default(),
        size,
        render::Still { samples, denoise: true },
    )?;
    image.save_png(output)?;
    Ok(())
}
