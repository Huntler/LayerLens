//! Opening `.gcode`, `.gcode.3mf` and `.lens` files.

use std::sync::Arc;

use layerlens_gcode as gcode;

use crate::lens;

/// Why a file couldn't be opened.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Reading G-code.
    #[error(transparent)]
    Gcode(#[from] gcode::Error),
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
    /// How the printed objects go together, when the project says so.
    pub assembly: Option<Arc<gcode::Assembly>>,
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
        let plates = gcode::plates_3mf(&bytes)?;
        let p = plate.filter(|p| plates.contains(p)).or(plates.first().copied()).ok_or(gcode::Error::PlateNotFound(1))?;
        let paths = gcode::read_3mf(&bytes, p, opts, progress, cancel)?;
        let assembly = gcode::assembly_3mf(&bytes).unwrap_or_else(|e| {
            log::warn!("{name}: the assembly can't be read: {e}");
            None
        });
        let assembly = assembly.map(Arc::new);
        return Ok(Loaded { paths, scene: None, source: bytes, source_name: name.to_string(), plates, plate: Some(p), assembly });
    }
    if bytes.starts_with(b"GCDE") {
        return Err(gcode::Error::Unsupported(".bgcode (Prusa binary G-code) is not supported yet".into()).into());
    }
    let paths = gcode::read_bytes(&bytes, opts, progress, cancel)?;
    Ok(Loaded { paths, scene: None, source: bytes, source_name: name.to_string(), plates: Vec::new(), plate: None, assembly: None })
}
