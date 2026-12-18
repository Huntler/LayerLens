//! `.gcode.3mf` archives: a zip with `Metadata/plate_N.gcode`.

use std::io::{Cursor, Read};

use crate::{Cancel, Error, Options, Progress, Toolpaths, read_bytes};

fn archive(bytes: &[u8]) -> Result<zip::ZipArchive<Cursor<&[u8]>>, Error> {
    zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| Error::Archive(e.to_string()))
}

/// Lists the plate numbers (1-based) that carry G-code in a `.gcode.3mf` archive, sorted.
pub fn plates_3mf(bytes: &[u8]) -> Result<Vec<u32>, Error> {
    let zip = archive(bytes)?;
    let mut plates: Vec<u32> = zip.file_names().filter_map(|n| n.strip_prefix("Metadata/plate_")?.strip_suffix(".gcode")?.parse().ok()).collect();
    plates.sort_unstable();
    if plates.is_empty() {
        return Err(Error::Archive("no Metadata/plate_N.gcode inside".into()));
    }
    Ok(plates)
}

/// Extracts the raw G-code bytes of one plate.
pub fn plate_bytes_3mf(bytes: &[u8], plate: u32) -> Result<Vec<u8>, Error> {
    let mut zip = archive(bytes)?;
    let mut f = zip.by_name(&format!("Metadata/plate_{plate}.gcode")).map_err(|_| Error::PlateNotFound(plate))?;
    let mut out = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut out)?;
    Ok(out)
}

/// Reads one plate (1-based) of a `.gcode.3mf` archive.
pub fn read_3mf(bytes: &[u8], plate: u32, opts: &Options, progress: &dyn Progress, cancel: &Cancel) -> Result<Toolpaths, Error> {
    progress.report("UNZIPPING", 0.0);
    let g = plate_bytes_3mf(bytes, plate)?;
    read_bytes(&g, opts, progress, cancel)
}
