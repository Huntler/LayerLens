//! # layerlens-voxel
//!
//! Turns [`Toolpaths`] into a sparse, anisotropic voxel [`Volume`]: `r × r` in XY, exactly one layer tall in Z,
//! stored in 8 × 8 × 8 bricks with a 512-bit occupancy mask and 32-bit attributes per stored voxel.
//!
//! Each segment is drawn into its layer's 2D slice as a stadium (capsule) footprint; per voxel the rasteriser keeps
//! occupancy (≥ 50% of 2 × 2 sub-samples), the latest covering segment's filament, feature, line direction and signed
//! distance to its centre line, and the 2D edge distance to the boundary of the union of footprints. Empty voxels
//! next to occupied ones are stored too, flagged [`SHELL`], so the sub-voxel wall surface (the zero set of the
//! interpolated edge distance) can be found on both sides of a voxel boundary.
//!
//! Rasterisation runs in parallel per layer and is deterministic.
#![deny(missing_docs)]

mod build;
mod wires;

use layerlens_toolpath::{Cancel, Progress, Toolpaths};

pub use build::{Estimate, estimate_bytes};
pub use wires::find_wires;

/// Attribute bit layout (32 bits per stored voxel).
pub mod attr {
    /// Filament id, bits 0–3.
    pub const FILAMENT_SHIFT: u32 = 0;
    /// Feature id, bits 4–7.
    pub const FEATURE_SHIFT: u32 = 4;
    /// Flags, bits 8–12.
    pub const FLAGS_SHIFT: u32 = 8;
    /// Line direction 0–180° in 64 steps, bits 13–18.
    pub const DIR_SHIFT: u32 = 13;
    /// Signed distance to the line centre (± w/2 in 64 steps), bits 19–24.
    pub const LINE_SHIFT: u32 = 19;
    /// 2D edge distance (± 1.5 r in 128 steps), bits 25–31.
    pub const EDGE_SHIFT: u32 = 25;
    /// Edge distance range in units of `r`.
    pub const EDGE_RANGE: f32 = 1.5;
}

/// The voxel above is empty.
pub const TOP: u32 = 1 << 8;
/// The voxel below is empty, or this is layer 0.
pub const BOTTOM: u32 = 1 << 9;
/// An XY neighbour is empty.
pub const WALL: u32 = 1 << 10;
/// Within `w` of a seam point.
pub const SEAM: u32 = 1 << 11;
/// Not plastic: an empty voxel next to the surface, stored only for its edge distance.
pub const SHELL: u32 = 1 << 12;

/// Brick grid entry flag: the brick is `CORE` (solid, opaque, no per-voxel data); low bits carry the filament.
pub const BRICK_CORE: u32 = 1 << 31;

/// Voxel size preset, relative to the nozzle diameter `n`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Resolution {
    /// `r = n`: one voxel per line.
    Draft,
    /// `r = n / 2` (default).
    #[default]
    Standard,
    /// `r = n / 4`.
    Hero,
    /// A custom voxel size in mm (clamped to 0.05–1.0).
    Custom(f32),
}

impl Resolution {
    /// The voxel size in mm for a nozzle.
    pub fn voxel_size(self, nozzle: f32) -> f32 {
        match self {
            Resolution::Draft => nozzle,
            Resolution::Standard => nozzle / 2.0,
            Resolution::Hero => nozzle / 4.0,
            Resolution::Custom(r) => r.clamp(0.05, 1.0),
        }
    }
    /// The next coarser preset, if any.
    pub fn coarser(self, nozzle: f32) -> Option<Resolution> {
        match self {
            Resolution::Hero => Some(Resolution::Standard),
            Resolution::Standard => Some(Resolution::Draft),
            Resolution::Draft => None,
            Resolution::Custom(r) => {
                let r = r.clamp(0.05, 1.0);
                [Resolution::Hero, Resolution::Standard, Resolution::Draft].into_iter().find(|p| p.voxel_size(nozzle) > r + 1e-4)
            }
        }
    }
    /// Upper-case label.
    pub fn label(self) -> String {
        match self {
            Resolution::Draft => "DRAFT".into(),
            Resolution::Standard => "STANDARD".into(),
            Resolution::Hero => "HERO".into(),
            Resolution::Custom(r) => format!("CUSTOM {r:.2} MM"),
        }
    }
    /// Parses "draft", "standard", "hero" or a size in mm.
    pub fn parse(s: &str) -> Option<Resolution> {
        match s.trim().to_ascii_lowercase().as_str() {
            "draft" => Some(Resolution::Draft),
            "standard" => Some(Resolution::Standard),
            "hero" => Some(Resolution::Hero),
            x => x.trim_end_matches("mm").trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| Resolution::Custom(v.clamp(0.05, 1.0))),
        }
    }
}

/// The GPU memory budget for the volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// Maximum total bytes of volume data (50% of the adapter's `max_buffer_size`).
    pub max_bytes: u64,
    /// Maximum bytes of one storage buffer binding.
    pub max_binding: u64,
    /// Number of attribute buffers the renderer can bind.
    pub attribute_buffers: u32,
}

impl Budget {
    /// The budget for a device with the given limits: 50% of `max_buffer_size`, attributes split across
    /// buffers no larger than `max_storage_buffer_binding_size`.
    pub fn for_limits(max_buffer_size: u64, max_storage_buffer_binding_size: u64) -> Budget {
        let binding = max_storage_buffer_binding_size.min(max_buffer_size).max(1 << 20) & !3;
        Budget { max_bytes: max_buffer_size / 2, max_binding: binding, attribute_buffers: 4 }
    }
    /// No practical limit (CPU-only use, tests).
    pub fn unlimited() -> Budget {
        Budget { max_bytes: u64::MAX / 4, max_binding: 1 << 31, attribute_buffers: 4 }
    }
    /// Whether a volume of this shape fits.
    pub fn fits(&self, total: u64, attrs: u64, largest_other: u64) -> bool {
        total <= self.max_bytes && attrs <= self.max_binding * self.attribute_buffers as u64 && largest_other <= self.max_binding
    }
}

/// Build options beyond the resolution.
#[derive(Clone, Debug)]
pub struct BuildOptions {
    /// Optical cap in mm (3 × the largest TD). Bricks deeper than this from any surface become `CORE`.
    pub core_depth_mm: f32,
    /// Widen layer 0 by 3% (elephant's foot).
    pub elephant_foot: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        BuildOptions { core_depth_mm: 3.0 * 5.6, elephant_foot: false }
    }
}

/// Errors from building a volume.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Even the coarsest preset does not fit the device.
    #[error("the print needs about {needed_mb} MB even at Draft; the device allows {budget_mb} MB")]
    OutOfBudget {
        /// Estimated megabytes at Draft.
        needed_mb: u64,
        /// The budget in megabytes.
        budget_mb: u64,
    },
    /// There is nothing to voxelise.
    #[error("the toolpaths are empty")]
    Empty,
    /// Cancelled through the token.
    #[error("cancelled")]
    Cancelled,
}

/// A thin string of plastic pulled across air by a travel (IMPROVEMENT.md R5). Drawn analytically by the
/// renderer, not as voxels: real strings are far thinner than a voxel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wire {
    /// One end (mm).
    pub a: [f32; 3],
    /// The other end (mm).
    pub b: [f32; 3],
    /// Radius in mm (0.015–0.04).
    pub radius: f32,
    /// How far the middle hangs below the ends (mm).
    pub sag: f32,
    /// Filament id.
    pub filament: u8,
    /// Deterministic random number in [0, 1): the wire shows when `chance < strength · weight`.
    pub chance: f32,
    /// 1 for a travel without retraction, lower for a retracted one (it can still ooze).
    pub weight: f32,
}

/// The most strings a volume keeps (the likeliest first).
pub const MAX_WIRES: usize = 256;

/// Volume statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Occupied (plastic) voxels stored per voxel.
    pub occupied: u64,
    /// Occupied voxels inside `CORE` bricks.
    pub core_voxels: u64,
    /// Shell (empty, near-surface) voxels stored.
    pub shell: u64,
    /// Non-empty bricks with records.
    pub bricks: u64,
    /// `CORE` bricks.
    pub core_bricks: u64,
    /// Total bytes of all GPU-side arrays.
    pub bytes: u64,
    /// Volume of occupied voxels in mm³.
    pub volume_mm3: f64,
}

/// The sparse brick volume.
#[derive(Clone, Debug)]
pub struct Volume {
    /// The resolution that was asked for.
    pub requested: Resolution,
    /// The resolution actually used (coarser if the budget required it).
    pub resolution: Resolution,
    /// Voxel size in XY, mm.
    pub r: f32,
    /// Nozzle diameter, mm.
    pub nozzle: f32,
    /// World XY of the grid's min corner.
    pub origin: [f32; 2],
    /// Voxel counts (x, y, layers).
    pub dims: [u32; 3],
    /// Brick counts (x, y, z).
    pub brick_dims: [u32; 3],
    /// Per layer: (z_top, height).
    pub layers: Vec<[f32; 2]>,
    /// Per layer: estimated print time in seconds.
    pub layer_time: Vec<f32>,
    /// Brick grid, x fastest: 0 = empty, [`BRICK_CORE`] | filament, else record index + 1.
    pub brick_grid: Vec<u32>,
    /// Per record: 512-bit occupancy (bit `x + 8y + 64z`).
    pub masks: Vec<[u32; 16]>,
    /// Per record: offset of its first attribute.
    pub offsets: Vec<u32>,
    /// Attributes of stored voxels (see [`attr`]).
    pub attrs: Vec<u32>,
    /// Per brick (same indexing as the grid): dominant filament (8 bits), coverage 0–255 (8), second filament (8),
    /// second filament's share 0–255 (8).
    pub mips: Vec<u32>,
    /// Statistics.
    pub stats: Stats,
    /// A message when the resolution was downgraded to fit the budget.
    pub downgrade: Option<String>,
    /// Number of filaments referenced.
    pub filament_count: u32,
    /// String candidates: travels that cross at least 1 mm of air in their layer, likeliest first, at most
    /// [`MAX_WIRES`].
    pub wires: Vec<Wire>,
}

impl Volume {
    /// The effective resolution.
    pub fn resolution(&self) -> Resolution {
        self.resolution
    }

    /// Bottom Z of a layer.
    pub fn z_bottom(&self, layer: usize) -> f32 {
        self.layers[layer][0] - self.layers[layer][1]
    }

    /// The attribute of the stored voxel at (x, y, layer), or `None` when nothing is stored. `CORE` bricks return
    /// a synthetic solid attribute carrying their filament.
    pub fn voxel(&self, x: i64, y: i64, z: i64) -> Option<u32> {
        if x < 0 || y < 0 || z < 0 || x >= self.dims[0] as i64 || y >= self.dims[1] as i64 || z >= self.dims[2] as i64 {
            return None;
        }
        let (x, y, z) = (x as u32, y as u32, z as u32);
        let b = self.brick_grid[((z >> 3) * self.brick_dims[1] + (y >> 3)) as usize * self.brick_dims[0] as usize + (x >> 3) as usize];
        if b == 0 {
            return None;
        }
        if b & BRICK_CORE != 0 {
            return Some(b & 0xF);
        }
        let rec = (b - 1) as usize;
        let i = ((x & 7) + 8 * (y & 7) + 64 * (z & 7)) as usize;
        let m = &self.masks[rec];
        if m[i >> 5] & (1 << (i & 31)) == 0 {
            return None;
        }
        let mut below = 0;
        for w in m.iter().take(i >> 5) {
            below += w.count_ones();
        }
        below += (m[i >> 5] & ((1u32 << (i & 31)) - 1)).count_ones();
        Some(self.attrs[(self.offsets[rec] + below) as usize])
    }

    /// Whether the voxel holds plastic.
    pub fn solid(&self, x: i64, y: i64, z: i64) -> bool {
        self.voxel(x, y, z).is_some_and(|a| a & SHELL == 0)
    }

    /// Layer index containing world z, if any.
    pub fn layer_at(&self, z: f32) -> Option<usize> {
        let i = self.layers.partition_point(|l| l[0] < z);
        (i < self.layers.len() && z >= self.layers[i][0] - self.layers[i][1]).then_some(i)
    }
}

/// Decoded attribute fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoded {
    /// Filament id.
    pub filament: u8,
    /// Feature id.
    pub feature: u8,
    /// Flag bits (`TOP`, … already shifted into place).
    pub flags: u32,
    /// Line direction in radians, [0, π).
    pub dir: f32,
    /// Signed distance to the line centre in units of w/2, [−1, 1].
    pub line: f32,
    /// Edge distance in units of r, [−1.5, 1.5].
    pub edge: f32,
}

/// Decodes an attribute word.
pub fn decode(a: u32) -> Decoded {
    Decoded {
        filament: (a & 0xF) as u8,
        feature: ((a >> attr::FEATURE_SHIFT) & 0xF) as u8,
        flags: a & (0x1F << attr::FLAGS_SHIFT),
        dir: (((a >> attr::DIR_SHIFT) & 63) as f32 + 0.5) / 64.0 * std::f32::consts::PI,
        line: ((a >> attr::LINE_SHIFT) & 63) as f32 / 63.0 * 2.0 - 1.0,
        edge: (((a >> attr::EDGE_SHIFT) & 127) as f32 - 63.5) / 63.5 * attr::EDGE_RANGE,
    }
}

/// Builds the volume, choosing a coarser preset by itself when the estimate exceeds the budget.
pub fn build(paths: &Toolpaths, resolution: Resolution, budget: &Budget, progress: &dyn Progress, cancel: &Cancel) -> Result<Volume, Error> {
    build_with(paths, resolution, budget, &BuildOptions::default(), progress, cancel)
}

/// [`build`] with explicit options.
pub fn build_with(
    paths: &Toolpaths,
    resolution: Resolution,
    budget: &Budget,
    opts: &BuildOptions,
    progress: &dyn Progress,
    cancel: &Cancel,
) -> Result<Volume, Error> {
    if paths.layers.is_empty() {
        return Err(Error::Empty);
    }
    let nozzle = paths.nozzle();
    let mut res = resolution;
    loop {
        let r = res.voxel_size(nozzle);
        let est = estimate_bytes(paths, r);
        let fits = budget.fits(est.total, est.attrs, est.largest_other);
        if fits {
            let mut vol = build::build_at(paths, res, r, opts, progress, cancel)?;
            let s = &vol.stats;
            let attrs = vol.attrs.len() as u64 * 4;
            let other = (vol.masks.len() as u64 * 64).max(vol.brick_grid.len() as u64 * 4);
            if budget.fits(s.bytes, attrs, other) {
                vol.requested = resolution;
                if res != resolution {
                    vol.downgrade = Some(format!(
                        "{} needs more GPU memory than this device allows; using {} ({:.2} mm).",
                        resolution.label(),
                        res.label(),
                        vol.r
                    ));
                }
                return Ok(vol);
            }
        }
        match res.coarser(nozzle) {
            Some(c) => {
                log::warn!("volume at {:?} exceeds the budget ({} MB estimated), trying {:?}", res, est.total >> 20, c);
                res = c;
            }
            None => return Err(Error::OutOfBudget { needed_mb: est.total >> 20, budget_mb: budget.max_bytes >> 20 }),
        }
    }
}
