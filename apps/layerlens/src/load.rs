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

/// The print time the slicer wrote into the file, in seconds.
pub fn slicer_time(source: &[u8], plate: Option<u32>) -> Option<f64> {
    let plate = if source.starts_with(b"PK") { Some(gcode::plate_bytes_3mf(source, plate.unwrap_or(1)).ok()?) } else { None };
    let text = plate.as_deref().unwrap_or(source);
    // It stands at the top or, after the moves, near the end.
    let (top, end) = (&text[..text.len().min(1 << 16)], &text[text.len().saturating_sub(1 << 19)..]);
    [top, end].into_iter().find_map(|part| time_in(&String::from_utf8_lossy(part)))
}

fn time_in(text: &str) -> Option<f64> {
    let after = |key: &str| text.split_once(key).map(|(_, rest)| rest.lines().next().unwrap_or_default());
    // Bambu Studio and OrcaSlicer, PrusaSlicer, Cura.
    let words = after("total estimated time:").or_else(|| after("estimated printing time (normal mode) ="));
    let seconds = match words {
        Some(words) => words.split_whitespace().map_while(span).sum(),
        None => after("\n;TIME:").or_else(|| text.strip_prefix(";TIME:")?.lines().next())?.trim().parse().ok()?,
    };
    (seconds > 0.0).then_some(seconds)
}

/// "27m" in seconds.
fn span(word: &str) -> Option<f64> {
    let word = word.trim_end_matches(';');
    let n: f64 = word.get(..word.len().checked_sub(1)?)?.parse().ok()?;
    let unit = [('d', 86_400.0), ('h', 3600.0), ('m', 60.0), ('s', 1.0)].into_iter().find(|(u, _)| word.ends_with(*u))?;
    Some(n * unit.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slicers_time_is_found() {
        assert_eq!(time_in("; model printing time: 21m 35s; total estimated time: 27m 48s\nG1"), Some(1668.0));
        assert_eq!(time_in("G1\n; estimated printing time (normal mode) = 1d 2h 3m 4s\n"), Some(93_784.0));
        assert_eq!(time_in(";FLAVOR:Marlin\n;TIME:6666\n"), Some(6666.0));
        assert_eq!(time_in(";TIME:12.5\n"), Some(12.5));
        for none in ["", "G1 X1", "; total estimated time: soon", ";TIME:x", ";TIME:0"] {
            assert_eq!(time_in(none), None, "{none}");
        }
        assert_eq!(slicer_time(include_bytes!("../../../assets/samples/benchy-medium.gcode.3mf"), Some(1)), Some(1668.0));
    }
}
