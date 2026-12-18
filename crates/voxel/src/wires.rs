//! String candidates (IMPROVEMENT.md R5): travels that cross air in their layer.

use layerlens_toolpath::Toolpaths;

use crate::{MAX_WIRES, Wire};

/// Shortest stretch of air a travel must cross to leave a string (mm).
const MIN_GAP_MM: f32 = 1.0;
/// Longer travels pull the string thin enough to break.
const MAX_LEN_MM: f32 = 20.0;
/// Relative chance of a string after a retraction (oozing) against one without.
const RETRACTED_WEIGHT: f32 = 0.12;

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn unit(h: u64) -> f32 {
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// The string candidates of a print. `occupied(layer, x, y)` tells whether voxel (x, y) of a layer holds plastic,
/// for a grid with min corner `origin` and voxel size `r`. Deterministic; the likeliest strings come first.
pub fn find_wires(paths: &Toolpaths, occupied: impl Fn(usize, i64, i64) -> bool, origin: [f32; 2], r: f32) -> Vec<Wire> {
    let mut out: Vec<Wire> = Vec::new();
    for (li, layer) in paths.layers.iter().enumerate() {
        for (ti, t) in layer.travels.iter().enumerate() {
            let d = [t.b[0] - t.a[0], t.b[1] - t.a[1]];
            let len = d[0].hypot(d[1]);
            if !(MIN_GAP_MM..=MAX_LEN_MM).contains(&len) {
                continue;
            }
            // The span of the travel over air: from the first to the last empty sample, if the longest empty run
            // is long enough.
            let n = (len / (0.5 * r)).ceil().max(2.0) as usize;
            let cell = |k: usize| {
                let f = k as f32 / n as f32;
                let p = [t.a[0] + d[0] * f, t.a[1] + d[1] * f];
                (((p[0] - origin[0]) / r).floor() as i64, ((p[1] - origin[1]) / r).floor() as i64)
            };
            let (mut run, mut best, mut best_end, mut first, mut last) = (0usize, 0usize, 0usize, None, 0usize);
            for k in 0..=n {
                let (x, y) = cell(k);
                if occupied(li, x, y) {
                    run = 0;
                } else {
                    run += 1;
                    if run > best {
                        best = run;
                        best_end = k;
                    }
                    first.get_or_insert(k);
                    last = k;
                }
            }
            let Some(first) = first else { continue };
            if (best as f32) * len / n as f32 <= MIN_GAP_MM {
                continue;
            }
            // The gap must be open air, not sparse infill inside the model: straight above or below its middle
            // there is no plastic at all.
            let (x, y) = cell(best_end + 1 - best / 2 - 1);
            let open_up = (li + 1..paths.layers.len()).all(|l| !occupied(l, x, y));
            if !open_up && (0..li).any(|l| occupied(l, x, y)) {
                continue;
            }
            // Anchor a little inside the plastic on both sides.
            let fa = ((first as f32 - 2.0) / n as f32).max(0.0);
            let fb = ((last as f32 + 2.0) / n as f32).min(1.0);
            let h = mix(((li as u64) << 32) ^ ti as u64 ^ 0x005e_ed0f_5713);
            let z = layer.z_top - 0.3 * layer.height;
            let span = len * (fb - fa);
            let drift = (unit(mix(h ^ 2)) - 0.5) * 0.04 * span;
            out.push(Wire {
                a: [t.a[0] + d[0] * fa, t.a[1] + d[1] * fa, z],
                b: [t.a[0] + d[0] * fb, t.a[1] + d[1] * fb, z + drift.abs().min(0.2)],
                radius: 0.015 + 0.025 * unit(mix(h ^ 1)),
                sag: (0.03 * span + 0.05).min(1.5) * (0.4 + 0.6 * unit(mix(h ^ 3))),
                filament: t.filament & 15,
                chance: unit(h),
                weight: if t.retracted { RETRACTED_WEIGHT } else { 1.0 },
            });
        }
    }
    // Likeliest first (lowest chance per weight), so any strength shows a stable subset.
    out.sort_by(|a, b| (a.chance / a.weight).total_cmp(&(b.chance / b.weight)));
    out.truncate(MAX_WIRES);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use layerlens_gcode::{Cancel, Options, read_bytes};

    #[test]
    fn only_travels_over_air_become_wires() {
        // Two 5 mm wall stubs 10 mm apart: the travel between them crosses air; the short hop inside the second
        // stub does not count (shorter than the gap).
        let g = "G90\nM83\n;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\n;TYPE:Outer wall\nG1 X0 Y0 Z0.2\nG1 X5 Y0 E0.3\nG1 X15 Y0\n\
                 G1 X20 Y0 E0.3\nG1 X17 Y0.2\nG1 X18 Y0.2 E0.05\n";
        let paths = read_bytes(g.as_bytes(), &Options::default(), &(), &Cancel::new()).expect("parses");
        let r = 0.2;
        // Plastic where a segment of the layer lies within half a line width.
        let occ = |_: usize, x: i64, y: i64| {
            let p = [(x as f32 + 0.5) * r, (y as f32 + 0.5) * r];
            paths.layers[0].segments.iter().any(|s| p[1].abs() < 0.3 && p[0] >= s.a[0].min(s.b[0]) - 0.2 && p[0] <= s.a[0].max(s.b[0]) + 0.2)
        };
        let w = find_wires(&paths, occ, [0.0, 0.0], r);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].a[0] > 4.0 && w[0].a[0] < 5.5 && w[0].b[0] > 14.5 && w[0].b[0] < 16.0, "{w:?}");
        assert!(w[0].radius < 0.05 && w[0].sag > 0.0 && w[0].weight == 1.0);
        assert_eq!(w, find_wires(&paths, occ, [0.0, 0.0], r));
    }
}
