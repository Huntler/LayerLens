//! # layerlens-gcode
//!
//! Parses and interprets FFF G-code (Bambu Studio, Orca Slicer, PrusaSlicer, SuperSlicer, Cura) into
//! [`Toolpaths`]: per-layer extrusion segments with width, filament, feature and seam information.
//!
//! The crate has no GPU or UI dependencies. Parsing is multi-threaded (the file is tokenised in parallel
//! chunks, then interpreted in one cheap sequential pass) and never panics on bad input.
//!
//! ```no_run
//! use layerlens_gcode as gcode;
//! let cancel = gcode::Cancel::new();
//! let paths = gcode::read_path("benchy.gcode", &gcode::Options::default(), &(), &cancel)?;
//! println!("{} layers", paths.layers.len());
//! # Ok::<(), gcode::Error>(())
//! ```
#![deny(missing_docs)]

mod header;
mod interp;
mod lexer;
pub mod synth;
#[cfg(feature = "gcode-3mf")]
mod threemf;

use std::path::Path;

use layerlens_optics as optics;

pub use layerlens_toolpath::{Bounds, Cancel, Feature, Flavour, Header, Layer, Progress, Report, Segment, Tool, Toolpaths, Travel};
#[cfg(feature = "gcode-3mf")]
pub use threemf::{plate_bytes_3mf, plates_3mf, read_3mf};

/// Errors that reading G-code can produce.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file could not be read.
    #[error("couldn't read the file: {0}")]
    Io(#[from] std::io::Error),
    /// The archive is not a valid `.gcode.3mf`.
    #[error("not a valid .gcode.3mf archive: {0}")]
    Archive(String),
    /// The requested plate does not exist in the archive.
    #[error("plate {0} not found in the archive")]
    PlateNotFound(u32),
    /// The format is recognised but not supported in this build.
    #[error("unsupported format: {0}")]
    Unsupported(String),
    /// The file contains no extruding moves.
    #[error("no extrusion moves found")]
    NoExtrusion,
    /// The operation was cancelled through a [`Cancel`] token.
    #[error("cancelled")]
    Cancelled,
}

/// Reading options.
#[derive(Clone, Debug)]
pub struct Options {
    /// Maximum chord error when tessellating `G2`/`G3` arcs, in mm. Should be at most `r / 4`.
    pub arc_chord_error: f32,
    /// Nozzle diameter used when the header has none, in mm.
    pub default_nozzle: f32,
    /// Filament diameter used when the header has none, in mm.
    pub default_filament_diameter: f32,
    /// Overrides the filament diameter from the header, in mm.
    pub filament_diameter_override: Option<f32>,
    /// Segments shorter than this don't estimate their width from E; they inherit the previous width, in mm.
    pub min_width_estimate_len: f32,
    /// Ignore `;WIDTH:` comments and always derive widths from E (volume-preserving).
    pub width_from_e: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            arc_chord_error: 0.0125,
            default_nozzle: 0.4,
            default_filament_diameter: 1.75,
            filament_diameter_override: None,
            min_width_estimate_len: 0.05,
            width_from_e: false,
        }
    }
}

/// Filaments from a print's header, completed from a library.
pub trait HeaderFilaments {
    /// One filament per tool: the header colour, TD and surface from the closest library entry (or estimated).
    fn header_filaments(&self, library: &optics::Library) -> Vec<optics::Filament>;
}

impl HeaderFilaments for Toolpaths {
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

/// Reads G-code from a file. `.gcode.3mf` archives are opened at their first plate.
pub fn read_path(path: impl AsRef<Path>, opts: &Options, progress: &dyn Progress, cancel: &Cancel) -> Result<Toolpaths, Error> {
    let bytes = std::fs::read(path.as_ref())?;
    if bytes.starts_with(b"PK") {
        #[cfg(feature = "gcode-3mf")]
        {
            let plates = plates_3mf(&bytes)?;
            let plate = plates.first().copied().ok_or(Error::PlateNotFound(1))?;
            return read_3mf(&bytes, plate, opts, progress, cancel);
        }
        #[cfg(not(feature = "gcode-3mf"))]
        return Err(Error::Unsupported(".gcode.3mf (built without the gcode-3mf feature)".into()));
    }
    if bytes.starts_with(b"GCDE") {
        return Err(Error::Unsupported(".bgcode (Prusa binary G-code) is not supported yet".into()));
    }
    read_bytes(&bytes, opts, progress, cancel)
}

/// Reads plain-text G-code from memory.
pub fn read_bytes(bytes: &[u8], opts: &Options, progress: &dyn Progress, cancel: &Cancel) -> Result<Toolpaths, Error> {
    progress.report("PARSING", 0.0);
    let lexed = lexer::lex_parallel(bytes, progress, cancel)?;
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let header = header::from_pairs(&lexed.meta, opts);
    let mut paths = interp::interpret(&lexed, header, opts, progress, cancel)?;
    paths.report.flavour = lexed.flavour;
    paths.report.lines = lexed.lines;
    progress.report("PARSING", 1.0);
    Ok(paths)
}
