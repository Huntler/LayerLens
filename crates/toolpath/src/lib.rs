//! # layerlens-toolpath
//!
//! What a print is made of: [`Toolpaths`], per-layer extrusion segments with width, filament and feature. This is the
//! only input of the voxeliser and the renderer. The G-code parser produces it; other programs can build it directly
//! (call [`Toolpaths::update_bounds`] at the end).
//!
//! Also the [`Progress`] and [`Cancel`] types shared by the long-running stages.
#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A cheap, clonable cancellation token shared between the caller and worker threads.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// A fresh, not-cancelled token.
    pub fn new() -> Self {
        Self::default()
    }
    /// Requests cancellation.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    /// Whether cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Receives progress reports from long-running stages. Implemented for `()` (ignore) and for closures.
pub trait Progress: Sync {
    /// `stage` is a short upper-case label ("PARSING"), `fraction` runs from 0 to 1.
    fn report(&self, stage: &str, fraction: f32);
}

impl Progress for () {
    fn report(&self, _stage: &str, _fraction: f32) {}
}

impl<F: Fn(&str, f32) + Sync> Progress for F {
    fn report(&self, stage: &str, fraction: f32) {
        self(stage, fraction)
    }
}

/// Metadata read from the file's header and config comments.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    /// Nozzle diameter in mm (from the file, else the default).
    pub nozzle_diameter: f32,
    /// Whether the nozzle diameter came from the file.
    pub nozzle_from_file: bool,
    /// Filament diameter in mm.
    pub filament_diameter: f32,
    /// Filament colours per tool (`filament_colour`, falling back to `extruder_colour`).
    pub filament_colours: Vec<Option<[u8; 3]>>,
    /// Filament types per tool ("PLA").
    pub filament_types: Vec<String>,
    /// Filament preset names per tool.
    pub filament_names: Vec<String>,
    /// The print plate type ("Textured PEI Plate"), when declared.
    pub bed_type: Option<String>,
    /// Nominal layer height in mm, when declared.
    pub layer_height: Option<f32>,
    /// Layer count announced in the header.
    pub layer_count: Option<u32>,
    /// Whether spiral vase mode is on.
    pub spiral_vase: bool,
    /// All `key = value` and header `key: value` pairs, first occurrence wins.
    pub pairs: BTreeMap<String, String>,
}

/// The slicer's role for a segment. Fits in 4 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Feature {
    /// Outermost perimeter (also overhang walls).
    OuterWall = 0,
    /// Inner perimeters.
    InnerWall = 1,
    /// Top solid surface.
    Top = 2,
    /// Bottom solid surface.
    Bottom = 3,
    /// Sparse infill.
    SparseInfill = 4,
    /// Internal solid infill and gap fill.
    SolidInfill = 5,
    /// Bridges.
    Bridge = 6,
    /// Support and support interface.
    Support = 7,
    /// Ironing passes.
    Ironing = 8,
    /// Wipe or prime tower.
    WipeTower = 9,
    /// Skirt and brim.
    SkirtBrim = 10,
    /// Anything else that extrudes.
    Other = 11,
}

impl Feature {
    /// All features, in id order.
    pub const ALL: [Feature; 12] = [
        Feature::OuterWall,
        Feature::InnerWall,
        Feature::Top,
        Feature::Bottom,
        Feature::SparseInfill,
        Feature::SolidInfill,
        Feature::Bridge,
        Feature::Support,
        Feature::Ironing,
        Feature::WipeTower,
        Feature::SkirtBrim,
        Feature::Other,
    ];

    /// The feature for a 4-bit id (unknown ids map to `Other`).
    pub fn from_id(id: u8) -> Feature {
        Feature::ALL.get(id as usize).copied().unwrap_or(Feature::Other)
    }

    /// Upper-case display label.
    pub fn label(self) -> &'static str {
        match self {
            Feature::OuterWall => "OUTER WALL",
            Feature::InnerWall => "INNER WALL",
            Feature::Top => "TOP",
            Feature::Bottom => "BOTTOM",
            Feature::SparseInfill => "SPARSE INFILL",
            Feature::SolidInfill => "SOLID INFILL",
            Feature::Bridge => "BRIDGE",
            Feature::Support => "SUPPORT",
            Feature::Ironing => "IRONING",
            Feature::WipeTower => "WIPE TOWER",
            Feature::SkirtBrim => "SKIRT/BRIM",
            Feature::Other => "OTHER",
        }
    }

    /// Whether this feature is a perimeter (its seams are tracked).
    pub fn is_wall(self) -> bool {
        matches!(self, Feature::OuterWall | Feature::InnerWall)
    }
}

/// One extruding move after interpretation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// Start point (x, y) in mm.
    pub a: [f32; 2],
    /// End point (x, y) in mm.
    pub b: [f32; 2],
    /// Line width in mm.
    pub width: f32,
    /// Filament (tool) index, 0…15.
    pub filament: u8,
    /// Slicer feature.
    pub feature: Feature,
    /// Whether this is the first extrusion of a wall loop (a seam point lies at `a`).
    pub seam_start: bool,
}

impl Segment {
    /// Length in mm.
    pub fn length(&self) -> f32 {
        let d = [self.b[0] - self.a[0], self.b[1] - self.a[1]];
        (d[0] * d[0] + d[1] * d[1]).sqrt()
    }
}

/// A travel between two extrusions of a layer (no plastic is meant to flow). Kept for print imperfections
/// (IMPROVEMENT.md R5): a travel without retraction across air can leave a thin string.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Travel {
    /// Where the previous extrusion ended (x, y) in mm.
    pub a: [f32; 2],
    /// Where the next extrusion starts (x, y) in mm.
    pub b: [f32; 2],
    /// Filament (tool) loaded during the travel.
    pub filament: u8,
    /// Whether the filament was retracted on the way (or a wipe ran).
    pub retracted: bool,
}

/// All extrusions at one Z.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    /// Top of the layer in mm.
    pub z_top: f32,
    /// Layer height in mm.
    pub height: f32,
    /// Extrusions in print order.
    pub segments: Vec<Segment>,
    /// Estimated print time of this layer in seconds (from feed rates).
    pub time_s: f32,
    /// Travels longer than 1 mm between two extrusions of this layer, in print order. Not part of the bounds.
    pub travels: Vec<Travel>,
}

/// An axis-aligned bounding box in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// Minimum corner.
    pub min: [f32; 3],
    /// Maximum corner.
    pub max: [f32; 3],
}

impl Bounds {
    /// An inverted, empty box.
    pub const EMPTY: Bounds = Bounds { min: [f32::MAX; 3], max: [f32::MIN; 3] };

    /// Grows the box to contain `p`.
    pub fn add(&mut self, p: [f32; 3]) {
        for (i, v) in p.into_iter().enumerate() {
            self.min[i] = self.min[i].min(v);
            self.max[i] = self.max[i].max(v);
        }
    }
    /// Whether nothing was added.
    pub fn is_empty(&self) -> bool {
        self.min[0] > self.max[0]
    }
    /// Size along each axis.
    pub fn size(&self) -> [f32; 3] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1], self.max[2] - self.min[2]]
    }
    /// Centre point.
    pub fn center(&self) -> [f32; 3] {
        [(self.max[0] + self.min[0]) * 0.5, (self.max[1] + self.min[1]) * 0.5, (self.max[2] + self.min[2]) * 0.5]
    }
    /// The union of two boxes.
    pub fn union(&self, o: &Bounds) -> Bounds {
        let mut b = *self;
        if !o.is_empty() {
            b.add(o.min);
            b.add(o.max);
        }
        b
    }
}

/// The slicer that produced the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavour {
    /// Bambu Studio.
    Bambu,
    /// Orca Slicer.
    Orca,
    /// PrusaSlicer.
    Prusa,
    /// SuperSlicer.
    SuperSlicer,
    /// Ultimaker Cura.
    Cura,
    /// Not recognised.
    Unknown,
}

impl Flavour {
    /// Upper-case display label.
    pub fn label(self) -> &'static str {
        match self {
            Flavour::Bambu => "BAMBU STUDIO",
            Flavour::Orca => "ORCA",
            Flavour::Prusa => "PRUSASLICER",
            Flavour::SuperSlicer => "SUPERSLICER",
            Flavour::Cura => "CURA",
            Flavour::Unknown => "UNKNOWN",
        }
    }
}

/// What the parser found and what it had to guess.
#[derive(Clone, Debug)]
pub struct Report {
    /// Detected slicer.
    pub flavour: Flavour,
    /// Human-readable warnings, in sentence case.
    pub warnings: Vec<String>,
    /// Commands that were ignored, with counts.
    pub unknown_commands: BTreeMap<String, u32>,
    /// Feature names that were not recognised (mapped to `Other`), with counts.
    pub unknown_features: BTreeMap<String, u32>,
    /// Number of lines read.
    pub lines: u64,
    /// Number of motion commands interpreted.
    pub moves: u64,
    /// Number of segments produced (after arc tessellation).
    pub segments: u64,
    /// Number of segments whose width was estimated from E (no width comment).
    pub estimated_widths: u64,
    /// Volume of all positive E in the file (including purges and flushes), in mm³.
    pub extruded_mm3: f64,
    /// Volume of the deposited segments, in mm³.
    pub deposited_mm3: f64,
    /// Layer count announced in the header, when present.
    pub header_layer_count: Option<u32>,
    /// Total estimated print time from feed rates, in seconds.
    pub time_s: f64,
    /// Number of tool changes.
    pub tool_changes: u32,
    /// Number of `M600` colour changes.
    pub colour_changes: u32,
}

impl Default for Report {
    fn default() -> Self {
        Self {
            flavour: Flavour::Unknown,
            warnings: Vec::new(),
            unknown_commands: BTreeMap::new(),
            unknown_features: BTreeMap::new(),
            lines: 0,
            moves: 0,
            segments: 0,
            estimated_widths: 0,
            extruded_mm3: 0.0,
            deposited_mm3: 0.0,
            header_layer_count: None,
            time_s: 0.0,
            tool_changes: 0,
            colour_changes: 0,
        }
    }
}

/// One tool (filament slot) as declared by the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tool {
    /// sRGB colour from the header, if any.
    pub color: Option<[u8; 3]>,
    /// Filament type ("PLA").
    pub kind: Option<String>,
    /// Filament preset name from the header.
    pub name: Option<String>,
    /// Whether any segment uses this tool.
    pub used: bool,
}

/// The interpreted print.
#[derive(Clone, Debug)]
pub struct Toolpaths {
    /// Layers `0…L−1`, bottom to top. Empty layers are dropped.
    pub layers: Vec<Layer>,
    /// Tool table (index = filament id).
    pub tools: Vec<Tool>,
    /// Header metadata.
    pub header: Header,
    /// Bounds of all deposited material.
    pub bounds: Bounds,
    /// Bounds without wipe tower and skirt/brim (for framing).
    pub model_bounds: Bounds,
    /// Parse report.
    pub report: Report,
}

impl Toolpaths {
    /// The parse report.
    pub fn report(&self) -> &Report {
        &self.report
    }
    /// The nozzle diameter in mm.
    pub fn nozzle(&self) -> f32 {
        self.header.nozzle_diameter
    }
    /// Total segment count.
    pub fn segment_count(&self) -> usize {
        self.layers.iter().map(|l| l.segments.len()).sum()
    }
    /// Recomputes [`Toolpaths::bounds`] and [`Toolpaths::model_bounds`] from the segments.
    pub fn update_bounds(&mut self) {
        self.bounds = self.bounds_of(|_| true);
        self.model_bounds = self.bounds_of(|f| !matches!(f, Feature::WipeTower | Feature::SkirtBrim));
        if self.model_bounds.is_empty() {
            self.model_bounds = self.bounds;
        }
    }
    /// Rotates the whole print (segments and travels) about the vertical axis through the centre of
    /// [`Toolpaths::model_bounds`], by `angle_rad` radians (positive = counter-clockwise seen from above), and
    /// updates the bounds. Layer heights and print order are unchanged.
    pub fn rotate_z(&mut self, angle_rad: f32) {
        if !angle_rad.is_finite() || angle_rad.rem_euclid(std::f32::consts::TAU) == 0.0 || self.model_bounds.is_empty() {
            return;
        }
        let [cx, cy, _] = self.model_bounds.center();
        let (s, c) = angle_rad.sin_cos();
        let rot = |p: [f32; 2]| {
            let (x, y) = (p[0] - cx, p[1] - cy);
            [cx + c * x - s * y, cy + s * x + c * y]
        };
        for l in &mut self.layers {
            for seg in &mut l.segments {
                seg.a = rot(seg.a);
                seg.b = rot(seg.b);
            }
            for t in &mut l.travels {
                t.a = rot(t.a);
                t.b = rot(t.b);
            }
        }
        self.update_bounds();
    }
    /// A copy rotated by [`Toolpaths::rotate_z`].
    pub fn rotated_z(&self, angle_rad: f32) -> Toolpaths {
        let mut t = self.clone();
        t.rotate_z(angle_rad);
        t
    }
    /// Bounds of the given features only.
    pub fn bounds_of(&self, include: impl Fn(Feature) -> bool) -> Bounds {
        let mut b = Bounds::EMPTY;
        for l in &self.layers {
            for s in &l.segments {
                if include(s.feature) {
                    let hw = s.width * 0.5;
                    b.add([s.a[0].min(s.b[0]) - hw, s.a[1].min(s.b[1]) - hw, l.z_top - l.height]);
                    b.add([s.a[0].max(s.b[0]) + hw, s.a[1].max(s.b[1]) + hw, l.z_top]);
                }
            }
        }
        b
    }
}
