//! The stadium rasteriser, classification and brick assembly.

use std::sync::atomic::{AtomicUsize, Ordering};

use layerlens_toolpath::{Cancel, Feature, Layer, Progress, Toolpaths};
use rayon::prelude::*;

use crate::{BOTTOM, BRICK_CORE, BuildOptions, Error, Resolution, SEAM, SHELL, Stats, TOP, Volume, WALL, attr};

/// Estimated volume size for a voxel size `r`.
#[derive(Clone, Copy, Debug)]
pub struct Estimate {
    /// Estimated stored voxels (occupied + shell).
    pub voxels: u64,
    /// Total bytes.
    pub total: u64,
    /// Attribute bytes.
    pub attrs: u64,
    /// The largest non-attribute array in bytes.
    pub largest_other: u64,
}

/// Estimates the volume's memory for a voxel size `r` without building it.
pub fn estimate_bytes(paths: &Toolpaths, r: f32) -> Estimate {
    let area: f64 = paths.layers.iter().flat_map(|l| l.segments.iter()).map(|s| (s.width * s.length()) as f64).sum();
    let occupied = area * 0.92 / (r as f64 * r as f64);
    let voxels = (occupied * 1.45) as u64;
    let b = paths.bounds;
    let s = b.size();
    let bx = (s[0] / r / 8.0).ceil() as u64 + 1;
    let by = (s[1] / r / 8.0).ceil() as u64 + 1;
    let bz = (paths.layers.len() as u64).div_ceil(8);
    let grid = bx * by * bz * 4;
    let records = (voxels / 120).max(1);
    let masks = records * 64;
    let attrs = voxels * 4;
    Estimate { voxels, total: attrs + masks + records * 4 + grid * 2, attrs, largest_other: masks.max(grid) }
}

#[derive(Clone, Copy)]
struct Grid {
    origin: [f32; 2],
    r: f32,
    nx: u32,
    ny: u32,
}

#[derive(Clone, Copy, Default)]
struct Rect {
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
}

impl Rect {
    fn contains(&self, x: i64, y: i64) -> bool {
        x >= self.x0 as i64 && y >= self.y0 as i64 && x < (self.x0 + self.w) as i64 && y < (self.y0 + self.h) as i64
    }
}

/// One rasterised layer.
#[derive(Default)]
struct Slice {
    rect: Rect,
    occ: Vec<u64>,
    /// (x, y, attr) of stored cells, row-major.
    cells: Vec<(u32, u32, u32)>,
}

impl Slice {
    fn occupied(&self, x: i64, y: i64) -> bool {
        if !self.rect.contains(x, y) {
            return false;
        }
        let i = (y as u32 - self.rect.y0) as usize * self.rect.w as usize + (x as u32 - self.rect.x0) as usize;
        self.occ[i >> 6] & (1 << (i & 63)) != 0
    }
}

pub(crate) fn build_at(
    paths: &Toolpaths,
    res: Resolution,
    r: f32,
    opts: &BuildOptions,
    progress: &dyn Progress,
    cancel: &Cancel,
) -> Result<Volume, Error> {
    let b = paths.bounds;
    let margin = 2.0 * r + 0.5;
    let origin = [((b.min[0] - margin) / r).floor() * r, ((b.min[1] - margin) / r).floor() * r];
    let nx = (((b.max[0] + margin) - origin[0]) / r).ceil() as u32 + 1;
    let ny = (((b.max[1] + margin) - origin[1]) / r).ceil() as u32 + 1;
    let nl = paths.layers.len() as u32;
    let grid = Grid { origin, r, nx, ny };
    let done = AtomicUsize::new(0);
    progress.report("VOXELISING", 0.0);

    let slices: Vec<Slice> = paths
        .layers
        .par_iter()
        .enumerate()
        .map(|(li, layer)| {
            if cancel.is_cancelled() {
                return None;
            }
            let s = rasterize(layer, li, &grid, opts);
            let d = done.fetch_add(1, Ordering::Relaxed) + 1;
            if d.is_multiple_of(16) {
                progress.report("VOXELISING", 0.8 * d as f32 / nl as f32);
            }
            Some(s)
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(Error::Cancelled)?;

    let bdims = [nx.div_ceil(8), ny.div_ceil(8), nl.div_ceil(8)];
    let slabs: Vec<SlabOut> = (0..bdims[2]).into_par_iter().map(|bz| assemble_slab(&slices, bz, bdims)).collect();
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    progress.report("VOXELISING", 0.9);

    // CORE: full bricks surrounded by full bricks out to the optical cap.
    let nb = (bdims[0] * bdims[1] * bdims[2]) as usize;
    let mut full = vec![0u8; nb];
    for slab in &slabs {
        for br in &slab.bricks {
            if br.solid == 512 {
                full[br.index] = 1;
            }
        }
    }
    let avg_h = paths.layers.iter().map(|l| l.height).sum::<f32>() / nl as f32;
    let kxy = (opts.core_depth_mm / (8.0 * r)).ceil() as usize;
    let kz = (opts.core_depth_mm / (8.0 * avg_h.max(0.01))).ceil() as usize;
    let core = erode(&full, bdims, [kxy, kxy, kz]);

    let mut brick_grid = vec![0u32; nb];
    let mut mips = vec![0u32; nb];
    let mut masks = Vec::new();
    let mut offsets = Vec::new();
    let mut attrs: Vec<u32> = Vec::new();
    let mut stats = Stats::default();
    let mut max_fil = 0u32;
    for slab in slabs {
        for br in slab.bricks {
            mips[br.index] = br.mip;
            max_fil = max_fil.max(br.mip & 0xFF);
            if core[br.index] != 0 {
                brick_grid[br.index] = BRICK_CORE | (br.mip & 0xF);
                stats.core_bricks += 1;
                stats.core_voxels += 512;
                continue;
            }
            brick_grid[br.index] = masks.len() as u32 + 1;
            masks.push(br.mask);
            offsets.push(attrs.len() as u32);
            stats.occupied += br.solid as u64;
            stats.shell += (br.attrs.len() as u32 - br.solid) as u64;
            attrs.extend_from_slice(&br.attrs);
        }
    }
    stats.bricks = masks.len() as u64;
    stats.bytes = attrs.len() as u64 * 4 + masks.len() as u64 * 64 + offsets.len() as u64 * 4 + nb as u64 * 8 + nl as u64 * 8;
    let layer_vol: f64 = paths.layers.iter().map(|l| l.height as f64).sum::<f64>() / nl as f64;
    stats.volume_mm3 = (stats.occupied + stats.core_voxels) as f64 * (r as f64 * r as f64) * layer_vol;
    progress.report("VOXELISING", 1.0);
    let max_tool = paths.layers.iter().flat_map(|l| l.segments.iter()).map(|s| s.filament as u32).max().unwrap_or(0);
    let wires = crate::wires::find_wires(paths, |li, x, y| slices[li].occupied(x, y), origin, r);
    log::info!("{} string candidates ({} without retraction)", wires.len(), wires.iter().filter(|w| w.weight >= 1.0).count());

    Ok(Volume {
        requested: res,
        resolution: res,
        r,
        nozzle: paths.nozzle(),
        origin,
        dims: [nx, ny, nl],
        brick_dims: bdims,
        layers: paths.layers.iter().map(|l| [l.z_top, l.height]).collect(),
        layer_time: paths.layers.iter().map(|l| l.time_s).collect(),
        brick_grid,
        masks,
        offsets,
        attrs,
        mips,
        stats,
        downgrade: None,
        filament_count: max_tool.max(max_fil.min(15)) + 1,
        wires,
    })
}

/// Box erosion of a 0/1 grid with half-sizes `k` (out of range counts as 0).
fn erode(src: &[u8], d: [u32; 3], k: [usize; 3]) -> Vec<u8> {
    let (nx, ny, nz) = (d[0] as usize, d[1] as usize, d[2] as usize);
    let mut a = src.to_vec();
    let mut tmp = vec![0u8; a.len()];
    let idx = |x: usize, y: usize, z: usize| (z * ny + y) * nx + x;
    // Along each axis: a cell stays 1 when every cell within ±k is 1. Uses a running count of zeros.
    for axis in 0..3 {
        let (len, kk) = match axis {
            0 => (nx, k[0]),
            1 => (ny, k[1]),
            _ => (nz, k[2]),
        };
        let (o1, o2) = match axis {
            0 => (ny, nz),
            1 => (nx, nz),
            _ => (nx, ny),
        };
        for u in 0..o1 {
            for v in 0..o2 {
                let at = |t: usize| match axis {
                    0 => idx(t, u, v),
                    1 => idx(u, t, v),
                    _ => idx(u, v, t),
                };
                for t in 0..len {
                    let lo = t as i64 - kk as i64;
                    let hi = t + kk;
                    let ok = lo >= 0 && hi < len && (lo as usize..=hi).all(|s| a[at(s)] != 0);
                    tmp[at(t)] = ok as u8;
                }
            }
        }
        std::mem::swap(&mut a, &mut tmp);
    }
    a
}

const NONE: u32 = u32::MAX;

/// Values of `x` for which `lo ≤ c·x + k ≤ hi`.
fn lin_interval(c: f32, k: f32, lo: f32, hi: f32) -> Option<(f32, f32)> {
    if c.abs() < 1e-9 {
        return (k >= lo && k <= hi).then_some((f32::MIN, f32::MAX));
    }
    let a = (lo - k) / c;
    let b = (hi - k) / c;
    Some((a.min(b), a.max(b)))
}

/// The x-interval where the horizontal line at `y` is within `reach` of segment ab.
fn capsule_span(a: [f32; 2], b: [f32; 2], reach: f32, y: f32) -> Option<(f32, f32)> {
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for p in [a, b] {
        let dy = y - p[1];
        if dy.abs() <= reach {
            let dx = (reach * reach - dy * dy).sqrt();
            lo = lo.min(p[0] - dx);
            hi = hi.max(p[0] + dx);
        }
    }
    let d = [b[0] - a[0], b[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    if l2 > 1e-12 {
        let l = l2.sqrt();
        // u(x) = ((x − ax)·dx + (y − ay)·dy) / l², v(x) = ((x − ax)·dy − (y − ay)·dx) / l
        let u = lin_interval(d[0] / l2, (-a[0] * d[0] + (y - a[1]) * d[1]) / l2, 0.0, 1.0);
        let v = lin_interval(d[1] / l, (-a[0] * d[1] - (y - a[1]) * d[0]) / l, -reach, reach);
        if let (Some(u), Some(v)) = (u, v) {
            let (s, e) = (u.0.max(v.0), u.1.min(v.1));
            if s <= e {
                lo = lo.min(s);
                hi = hi.max(e);
            }
        }
    }
    (lo <= hi).then_some((lo, hi))
}

fn dist_seg(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let t = if l2 > 1e-12 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = [a[0] + d[0] * t - p[0], a[1] + d[1] * t - p[1]];
    (q[0] * q[0] + q[1] * q[1]).sqrt()
}

struct Scratch<'a> {
    rect: Rect,
    edge: &'a mut [f32],
    cover: &'a mut [u16],
    seg_c: &'a mut [u32],
    seg_a: &'a mut [u32],
}

/// Draws one stadium footprint into the layer scratch: edge distance, 4 × 4 coverage, covering segment.
fn draw_segment(sc: &mut Scratch<'_>, g: &Grid, k: u32, s: &layerlens_toolpath::Segment, foot: f32) {
    let r = g.r;
    let rect = sc.rect;
    // Cells fully inside or outside skip the sub-samples.
    let quick = 0.54 * r;
    let hw = s.width * foot * 0.5;
    let reach = hw + 1.5 * r;
    let ylo = s.a[1].min(s.b[1]) - reach;
    let yhi = s.a[1].max(s.b[1]) + reach;
    let j0 = (((ylo - g.origin[1]) / r - 0.5).ceil().max(rect.y0 as f32)) as u32;
    let j1 = (((yhi - g.origin[1]) / r - 0.5).floor().min((rect.y0 + rect.h - 1) as f32)).max(-1.0) as i64;
    for j in j0 as i64..=j1 {
        let cy = g.origin[1] + (j as f32 + 0.5) * r;
        let Some((xa, xb)) = capsule_span(s.a, s.b, reach, cy) else { continue };
        let i0 = (((xa - g.origin[0]) / r - 0.5).ceil().max(rect.x0 as f32)) as i64;
        let i1 = (((xb - g.origin[0]) / r - 0.5).floor().min((rect.x0 + rect.w - 1) as f32)) as i64;
        for i in i0..=i1 {
            let c = (j as u32 - rect.y0) as usize * rect.w as usize + (i as u32 - rect.x0) as usize;
            let cx = g.origin[0] + (i as f32 + 0.5) * r;
            let inner = hw - dist_seg([cx, cy], s.a, s.b);
            if inner > sc.edge[c] {
                sc.edge[c] = inner;
            }
            if inner >= 0.0 {
                sc.seg_c[c] = k;
            }
            let bits: u16 = if inner >= quick {
                0xFFFF
            } else if inner > -quick {
                let mut m = 0u16;
                for bi in 0..16 {
                    let o = [((bi & 3) as f32 - 1.5) * 0.25 * r, ((bi >> 2) as f32 - 1.5) * 0.25 * r];
                    if dist_seg([cx + o[0], cy + o[1]], s.a, s.b) <= hw {
                        m |= 1 << bi;
                    }
                }
                m
            } else {
                0
            };
            if bits != 0 {
                sc.cover[c] |= bits;
                sc.seg_a[c] = k;
            }
        }
    }
}

/// Squished plastic closes gaps narrower than a voxel (the centre of a tiny perimeter loop, a hairline between lines):
/// an empty cell whose 4 direct neighbours (and at least 6 of 8) are occupied becomes occupied, with a neighbour's
/// segment. Open slits stay open, so sparse infill keeps its shape. Without
/// this such pinholes render as black specks (shadowed pits one layer deep).
fn close_pinholes(rect: Rect, occ: &mut [u64], edge: &mut [f32], seg_a: &mut [u32], seg_c: &[u32], r: f32) {
    let (w, h) = (rect.w as i64, rect.h as i64);
    let get = |occ: &[u64], x: i64, y: i64| -> bool {
        if x < 0 || y < 0 || x >= w || y >= h {
            return false;
        }
        let c = (y * w + x) as usize;
        occ[c >> 6] & (1 << (c & 63)) != 0
    };
    let mut fill = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if get(occ, x, y) {
                continue;
            }
            let mut n = 0;
            let mut from = None;
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                if get(occ, x + dx, y + dy) {
                    n += 1;
                    from.get_or_insert(((y + dy) * w + x + dx) as usize);
                }
            }
            let enclosed = get(occ, x - 1, y) && get(occ, x + 1, y) && get(occ, x, y - 1) && get(occ, x, y + 1);
            if enclosed
                && n >= 6
                && let Some(f) = from
            {
                fill.push(((y * w + x) as usize, f));
            }
        }
    }
    for (c, f) in fill {
        occ[c >> 6] |= 1 << (c & 63);
        edge[c] = edge[c].max(0.25 * r);
        let seg = if seg_c[f] != NONE { seg_c[f] } else { seg_a[f] };
        if seg_c[c] == NONE {
            seg_a[c] = seg;
        }
    }
}

fn rasterize(layer: &Layer, li: usize, g: &Grid, opts: &BuildOptions) -> Slice {
    let r = g.r;
    let foot = if li == 0 && opts.elephant_foot { 1.03 } else { 1.0 };
    let segs = &layer.segments;
    if segs.is_empty() {
        return Slice::default();
    }
    // Layer rectangle in cells, with room for the shell.
    let mut mn = [f32::MAX; 2];
    let mut mx = [f32::MIN; 2];
    let mut wmax = 0f32;
    for s in segs {
        for p in [s.a, s.b] {
            mn = [mn[0].min(p[0]), mn[1].min(p[1])];
            mx = [mx[0].max(p[0]), mx[1].max(p[1])];
        }
        wmax = wmax.max(s.width * foot);
    }
    let pad = wmax * 0.5 + 1.5 * r + 2.0 * r;
    let cx0 = (((mn[0] - pad - g.origin[0]) / r).floor().max(0.0) as u32).min(g.nx - 1);
    let cy0 = (((mn[1] - pad - g.origin[1]) / r).floor().max(0.0) as u32).min(g.ny - 1);
    let cx1 = (((mx[0] + pad - g.origin[0]) / r).ceil().max(0.0) as u32).min(g.nx - 1);
    let cy1 = (((mx[1] + pad - g.origin[1]) / r).ceil().max(0.0) as u32).min(g.ny - 1);
    let rect = Rect { x0: cx0, y0: cy0, w: cx1 - cx0 + 1, h: cy1 - cy0 + 1 };
    let n = (rect.w * rect.h) as usize;
    let mut edge = vec![f32::MIN; n];
    let mut cover = vec![0u16; n];
    let mut seg_c = vec![NONE; n];
    let mut seg_a = vec![NONE; n];
    let mut seam = vec![false; n];
    // 4 × 4 sub-samples per voxel (spec: at least 2 × 2).

    let mut sc = Scratch { rect, edge: &mut edge, cover: &mut cover, seg_c: &mut seg_c, seg_a: &mut seg_a };
    for (k, s) in segs.iter().enumerate() {
        draw_segment(&mut sc, g, k as u32, s, foot);
    }
    // Seams: within w of the first point of each wall loop.
    for s in segs.iter().filter(|s| s.seam_start) {
        let rad = s.width;
        let ci = ((s.a[0] - g.origin[0]) / r) as i64;
        let cj = ((s.a[1] - g.origin[1]) / r) as i64;
        let k = (rad / r).ceil() as i64 + 1;
        for j in cj - k..=cj + k {
            for i in ci - k..=ci + k {
                if !rect.contains(i, j) {
                    continue;
                }
                let p = [g.origin[0] + (i as f32 + 0.5) * r, g.origin[1] + (j as f32 + 0.5) * r];
                if (p[0] - s.a[0]).hypot(p[1] - s.a[1]) <= rad {
                    seam[(j as u32 - rect.y0) as usize * rect.w as usize + (i as u32 - rect.x0) as usize] = true;
                }
            }
        }
    }

    let mut occ = vec![0u64; n.div_ceil(64)];
    for (c, &cv) in cover.iter().enumerate() {
        // ≥ 50% coverage; an exact half is decided by the centre sample so straight edges are unbiased.
        let k = cv.count_ones();
        if k > 8 || (k == 8 && edge[c] >= 0.0) {
            occ[c >> 6] |= 1 << (c & 63);
        }
    }
    close_pinholes(rect, &mut occ, &mut edge, &mut seg_a, &seg_c, r);
    let is_occ = |x: i64, y: i64| -> bool {
        if x < 0 || y < 0 || x >= rect.w as i64 || y >= rect.h as i64 {
            return false;
        }
        let c = (y * rect.w as i64 + x) as usize;
        occ[c >> 6] & (1 << (c & 63)) != 0
    };
    let mut cells = Vec::new();
    let edge_scale = 63.5 / (attr::EDGE_RANGE * r);
    for y in 0..rect.h as i64 {
        for x in 0..rect.w as i64 {
            let c = (y * rect.w as i64 + x) as usize;
            let solid = is_occ(x, y);
            let mut seg = if seg_c[c] != NONE { seg_c[c] } else { seg_a[c] };
            if !solid {
                // Shell: empty but next to plastic (8-neighbourhood).
                let mut near = NONE;
                'n: for dy in -1..=1 {
                    for dx in -1..=1 {
                        if (dx != 0 || dy != 0) && is_occ(x + dx, y + dy) {
                            let cc = ((y + dy) * rect.w as i64 + x + dx) as usize;
                            near = if seg_c[cc] != NONE { seg_c[cc] } else { seg_a[cc] };
                            break 'n;
                        }
                    }
                }
                if near == NONE {
                    continue;
                }
                if seg == NONE {
                    seg = near;
                }
            }
            if seg == NONE {
                continue;
            }
            let s = &segs[seg as usize];
            let mut flags = 0;
            if !solid {
                flags |= SHELL;
            } else if !is_occ(x - 1, y) || !is_occ(x + 1, y) || !is_occ(x, y - 1) || !is_occ(x, y + 1) {
                flags |= WALL;
            }
            if seam[c] {
                flags |= SEAM;
            }
            let cx = g.origin[0] + ((x as u32 + rect.x0) as f32 + 0.5) * r;
            let cy = g.origin[1] + ((y as u32 + rect.y0) as f32 + 0.5) * r;
            let d = [s.b[0] - s.a[0], s.b[1] - s.a[1]];
            let mut ang = d[1].atan2(d[0]);
            if ang < 0.0 {
                ang += std::f32::consts::PI;
            }
            if ang >= std::f32::consts::PI {
                ang -= std::f32::consts::PI;
            }
            let dir_q = ((ang / std::f32::consts::PI * 64.0) as u32).min(63);
            let l = d[0].hypot(d[1]).max(1e-6);
            let perp = ((cx - s.a[0]) * d[1] - (cy - s.a[1]) * d[0]) / l;
            let line = (perp / (s.width * 0.5)).clamp(-1.0, 1.0);
            let line_q = (((line + 1.0) * 0.5 * 63.0).round() as u32).min(63);
            let e = edge[c].max(-attr::EDGE_RANGE * r).min(attr::EDGE_RANGE * r);
            let edge_q = ((e * edge_scale + 63.5).round() as i32).clamp(0, 127) as u32;
            let feature = if s.feature == Feature::Other { Feature::Other as u32 } else { s.feature as u32 };
            let a = (s.filament as u32 & 0xF)
                | (feature << attr::FEATURE_SHIFT)
                | flags
                | (dir_q << attr::DIR_SHIFT)
                | (line_q << attr::LINE_SHIFT)
                | (edge_q << attr::EDGE_SHIFT);
            cells.push((x as u32 + rect.x0, y as u32 + rect.y0, a));
        }
    }
    Slice { rect, occ, cells }
}

struct BrickOut {
    index: usize,
    mask: [u32; 16],
    attrs: Vec<u32>,
    solid: u32,
    mip: u32,
}

struct SlabOut {
    bricks: Vec<BrickOut>,
}

fn assemble_slab(slices: &[Slice], bz: u32, bd: [u32; 3]) -> SlabOut {
    let nbxy = (bd[0] * bd[1]) as usize;
    let mut bins: Vec<Vec<(u16, u32)>> = vec![Vec::new(); nbxy];
    let l0 = bz as usize * 8;
    let l1 = (l0 + 8).min(slices.len());
    for (li, slice) in slices.iter().enumerate().take(l1).skip(l0) {
        let above = slices.get(li + 1);
        let below = if li > 0 { slices.get(li - 1) } else { None };
        for &(x, y, mut a) in &slice.cells {
            if a & SHELL == 0 {
                if above.is_none_or(|s| !s.occupied(x as i64, y as i64)) {
                    a |= TOP;
                }
                if below.is_none_or(|s| !s.occupied(x as i64, y as i64)) {
                    a |= BOTTOM;
                }
            }
            let local = (x & 7) + 8 * (y & 7) + 64 * (li as u32 & 7);
            bins[((y >> 3) * bd[0] + (x >> 3)) as usize].push((local as u16, a));
        }
    }
    let mut bricks = Vec::new();
    for (bxy, mut bin) in bins.into_iter().enumerate() {
        if bin.is_empty() {
            continue;
        }
        bin.sort_unstable_by_key(|e| e.0);
        let mut mask = [0u32; 16];
        let mut counts = [0u32; 16];
        let mut solid = 0;
        let mut attrs = Vec::with_capacity(bin.len());
        for &(l, a) in &bin {
            mask[(l >> 5) as usize] |= 1 << (l & 31);
            attrs.push(a);
            if a & SHELL == 0 {
                solid += 1;
                counts[(a & 0xF) as usize] += 1;
            }
        }
        let mut order: Vec<usize> = (0..16).collect();
        order.sort_by(|&a, &b| counts[b].cmp(&counts[a]).then(a.cmp(&b)));
        let (f1, f2) = (order[0] as u32, order[1] as u32);
        let cov = (solid * 255 / 512).min(255);
        let share2 = (counts[f2 as usize] * 255).checked_div(solid).unwrap_or(0);
        let mip = f1 | (cov << 8) | (f2 << 16) | (share2 << 24);
        bricks.push(BrickOut { index: bz as usize * nbxy + bxy, mask, attrs, solid, mip });
    }
    SlabOut { bricks }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capsule_span_matches_bruteforce() {
        let a = [1.0, 2.0];
        let b = [7.0, 5.0];
        for yi in 0..80 {
            let y = yi as f32 * 0.1;
            let span = capsule_span(a, b, 0.7, y);
            let inside: Vec<f32> = (0..1000).map(|i| i as f32 * 0.01).filter(|&x| dist_seg([x, y], a, b) <= 0.7).collect();
            match span {
                None => assert!(inside.is_empty(), "y {y}"),
                Some((lo, hi)) => {
                    for x in inside {
                        assert!(x >= lo - 1e-3 && x <= hi + 1e-3, "y {y} x {x} span {lo}..{hi}");
                    }
                }
            }
        }
    }

    #[test]
    fn erosion() {
        let d = [5, 5, 5];
        let mut g = vec![1u8; 125];
        g[0] = 0;
        let e = erode(&g, d, [1, 1, 1]);
        // Only the inner 3×3×3 survives, minus the neighbour of the hole at the corner.
        assert_eq!(e.iter().filter(|&&v| v == 1).count(), 26);
    }
}
