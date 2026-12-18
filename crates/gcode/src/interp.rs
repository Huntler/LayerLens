//! Sequential interpreter: machine state, layers, deposition, widths, seams, arcs.

use std::f64::consts::{PI, TAU};

use crate::header::Header;
use crate::lexer::{Cmd, FeatTag, Lexed, PE, PF, PI as P_I, PJ, PR, PX, PY, PZ, Params};
use crate::{Bounds, Cancel, Error, Feature, Layer, Options, Progress, Report, Segment, Tool, Toolpaths, Travel};

#[derive(Default)]
struct LayerBuild {
    z_comment: Option<f32>,
    h_comment: Option<f32>,
    z_extrude_max: Option<f32>,
    segments: Vec<Segment>,
    travels: Vec<Travel>,
    time_s: f64,
}

struct Interp<'a> {
    opts: &'a Options,
    header: Header,
    area: f64,
    pos: [f64; 3],
    e: f64,
    abs_xyz: bool,
    abs_e: bool,
    feed: f64,
    tool: u8,
    max_tool: i32,
    feature: FeatTag,
    wiping: bool,
    in_print: bool,
    markers: bool,
    width_comment: Option<f32>,
    last_width: f32,
    continuous: bool,
    layers: Vec<LayerBuild>,
    report: Report,
    used: [bool; 16],
    out_of_bed: u64,
    /// The end of the last extrusion in this layer, and whether a retraction (or wipe) followed it.
    travel_from: Option<([f32; 2], bool)>,
}

pub(crate) fn interpret(lexed: &Lexed, header: Header, opts: &Options, progress: &dyn Progress, cancel: &Cancel) -> Result<Toolpaths, Error> {
    let area = PI * (header.filament_diameter as f64 * 0.5).powi(2);
    let max_tool = header.filament_colours.len() as i32 - 1;
    let last_width = header.nozzle_diameter * 1.125;
    let mut it = Interp {
        opts,
        header,
        area,
        pos: [0.0; 3],
        e: 0.0,
        abs_xyz: true,
        abs_e: true,
        feed: 3000.0,
        tool: 0,
        max_tool,
        feature: FeatTag::Known(Feature::Other),
        wiping: false,
        in_print: !lexed.has_layer_markers,
        markers: lexed.has_layer_markers,
        width_comment: None,
        last_width,
        continuous: false,
        layers: vec![LayerBuild::default()],
        report: Report::default(),
        used: [false; 16],
        out_of_bed: 0,
        travel_from: None,
    };
    let n = lexed.chunks.len().max(1);
    for (ci, chunk) in lexed.chunks.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        for cmd in chunk {
            it.step(cmd);
        }
        progress.report("PARSING", 0.6 + 0.35 * (ci + 1) as f32 / n as f32);
    }
    it.finish(lexed)
}

impl Interp<'_> {
    fn cur(&mut self) -> &mut LayerBuild {
        self.layers.last_mut().expect("at least one layer")
    }

    fn step(&mut self, cmd: &Cmd) {
        match *cmd {
            Cmd::Move(code, p) => self.motion(code, &p),
            Cmd::AbsAll => {
                self.abs_xyz = true;
                self.abs_e = true;
            }
            Cmd::RelAll => {
                self.abs_xyz = false;
                self.abs_e = false;
            }
            Cmd::AbsE => self.abs_e = true,
            Cmd::RelE => self.abs_e = false,
            Cmd::SetPos(p) => {
                if p.mask == 0 {
                    self.pos = [0.0; 3];
                    self.e = 0.0;
                }
                for (i, slot) in [PX, PY, PZ].into_iter().enumerate() {
                    if let Some(v) = p.get(slot) {
                        self.pos[i] = v;
                    }
                }
                if let Some(v) = p.get(PE) {
                    self.e = v;
                }
            }
            Cmd::Tool(t) => {
                if t < 16 {
                    if t as u8 != self.tool {
                        self.report.tool_changes += 1;
                    }
                    self.tool = t as u8;
                    self.max_tool = self.max_tool.max(t as i32);
                    self.continuous = false;
                    self.travel_from = None;
                }
            }
            Cmd::ColourChange => {
                self.report.colour_changes += 1;
                let next = (self.max_tool + 1).min(15);
                self.max_tool = next;
                self.tool = next as u8;
                self.continuous = false;
                self.travel_from = None;
            }
            Cmd::LayerChange => {
                self.in_print = true;
                self.continuous = false;
                self.travel_from = None;
                if !self.cur().segments.is_empty() || self.cur().z_comment.is_some() {
                    self.layers.push(LayerBuild::default());
                }
            }
            Cmd::ZHeight(z) => {
                if self.markers {
                    let l = self.cur();
                    if l.z_comment.is_none() {
                        l.z_comment = Some(z);
                    }
                }
            }
            Cmd::LayerHeight(h) => {
                if h > 0.0 {
                    let l = self.cur();
                    if l.h_comment.is_none() {
                        l.h_comment = Some(h);
                    }
                }
            }
            Cmd::Width(w) => {
                if w > 0.0 {
                    self.width_comment = Some(w);
                }
            }
            Cmd::Feature(tag) => {
                if tag != self.feature {
                    self.continuous = false;
                }
                self.feature = tag;
                self.width_comment = None;
            }
            Cmd::WipeStart => self.wiping = true,
            Cmd::WipeEnd => self.wiping = false,
        }
    }

    fn motion(&mut self, code: u8, p: &Params) {
        self.report.moves += 1;
        let mut target = self.pos;
        for (i, slot) in [PX, PY, PZ].into_iter().enumerate() {
            if let Some(v) = p.get(slot) {
                target[i] = if self.abs_xyz { v } else { self.pos[i] + v };
            }
        }
        let de = match p.get(PE) {
            Some(v) if self.abs_e => {
                let d = v - self.e;
                self.e = v;
                d
            }
            Some(v) => {
                self.e += v;
                v
            }
            None => 0.0,
        };
        if let Some(f) = p.get(PF).filter(|f| *f > 0.0) {
            self.feed = f;
        }
        if de > 0.0 {
            self.report.extruded_mm3 += de * self.area;
        }
        if (de < 0.0 || self.wiping)
            && let Some((_, retracted)) = self.travel_from.as_mut()
        {
            *retracted = true;
        }
        let pts = if code == 1 { vec![self.pos, target] } else { self.arc_points(code, p, target) };
        let mut total_len = 0.0;
        for w in pts.windows(2) {
            total_len += dist3(w[0], w[1]);
        }
        let t = total_len / (self.feed / 60.0).max(0.1);
        self.report.time_s += t;
        self.cur().time_s += t;

        let deposit = self.in_print && !self.wiping && de > 1e-7 && matches!(self.feature, FeatTag::Known(_)) && total_len > 1e-5;
        if deposit {
            let feature = match self.feature {
                FeatTag::Known(f) => f,
                FeatTag::Custom => Feature::Other,
            };
            let xy_len: f64 = pts.windows(2).map(|w| dist2(w[0], w[1])).sum();
            if xy_len > 1e-5 {
                for w in pts.windows(2) {
                    let l = dist2(w[0], w[1]);
                    if l <= 1e-9 {
                        continue;
                    }
                    let seg_de = de * l / xy_len;
                    self.deposit(w[0], w[1], seg_de, feature);
                }
            }
        } else if de < 0.0 || dist2(self.pos, target) > 1e-6 {
            self.continuous = false;
        }
        self.pos = target;
    }

    fn deposit(&mut self, a: [f64; 3], b: [f64; 3], de: f64, feature: Feature) {
        let len = dist2(a, b);
        let nozzle = self.header.nozzle_diameter;
        let h = self.cur().h_comment.or(self.header.layer_height).unwrap_or(0.2).max(0.01) as f64;
        let width = match self.width_comment.filter(|_| !self.opts.width_from_e) {
            Some(w) => w,
            None => {
                self.report.estimated_widths += 1;
                if len >= self.opts.min_width_estimate_len as f64 {
                    let w = (de * self.area / (len * h)) as f32;
                    self.last_width = w.clamp(0.5 * nozzle, 2.5 * nozzle);
                }
                self.last_width
            }
        }
        .clamp(0.5 * nozzle, 2.5 * nozzle);
        let seam_start = feature.is_wall() && !self.continuous;
        let (a2, b2) = ([a[0] as f32, a[1] as f32], [b[0] as f32, b[1] as f32]);
        if let Some((from, retracted)) = self.travel_from.take()
            && (from[0] - a2[0]).hypot(from[1] - a2[1]) > 1.0
        {
            let filament = self.tool;
            self.cur().travels.push(Travel { a: from, b: a2, filament, retracted });
        }
        self.travel_from = Some((b2, false));
        self.continuous = true;
        self.used[self.tool as usize] = true;
        self.report.deposited_mm3 += de * self.area;
        self.report.segments += 1;
        if !(-5.0..=400.0).contains(&a[0]) || !(-5.0..=400.0).contains(&a[1]) {
            self.out_of_bed += 1;
        }
        let z = a[2].max(b[2]) as f32;
        let tool = self.tool;
        let l = self.cur();
        l.z_extrude_max = Some(l.z_extrude_max.map_or(z, |m| m.max(z)));
        l.segments.push(Segment { a: [a[0] as f32, a[1] as f32], b: [b[0] as f32, b[1] as f32], width, filament: tool, feature, seam_start });
    }

    fn arc_points(&self, code: u8, p: &Params, end: [f64; 3]) -> Vec<[f64; 3]> {
        let s = self.pos;
        let cw = code == 2;
        let center = if p.has(P_I) || p.has(PJ) {
            [s[0] + p.get(P_I).unwrap_or(0.0), s[1] + p.get(PJ).unwrap_or(0.0)]
        } else if let Some(r) = p.get(PR) {
            let d = [end[0] - s[0], end[1] - s[1]];
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if l < 1e-9 || r.abs() < l * 0.5 - 1e-6 {
                return vec![s, end];
            }
            let h = (r * r - l * l * 0.25).max(0.0).sqrt();
            let m = [(s[0] + end[0]) * 0.5, (s[1] + end[1]) * 0.5];
            let perp = [-d[1] / l, d[0] / l];
            // CW with positive R: centre to the right of the chord; negative R picks the long way.
            let sign = if cw == (r > 0.0) { -1.0 } else { 1.0 };
            [m[0] + sign * h * perp[0], m[1] + sign * h * perp[1]]
        } else {
            return vec![s, end];
        };
        let r = ((s[0] - center[0]).powi(2) + (s[1] - center[1]).powi(2)).sqrt();
        if !r.is_finite() || r < 1e-6 {
            return vec![s, end];
        }
        let a0 = (s[1] - center[1]).atan2(s[0] - center[0]);
        let a1 = (end[1] - center[1]).atan2(end[0] - center[0]);
        let mut sweep = a1 - a0;
        let same = dist2(s, end) < 1e-6;
        if cw {
            if sweep >= -1e-9 || same {
                sweep -= TAU;
            }
        } else if sweep <= 1e-9 || same {
            sweep += TAU;
        }
        let err = (self.opts.arc_chord_error as f64).clamp(1e-4, r);
        let step = 2.0 * (1.0 - err / r).clamp(-1.0, 1.0).acos();
        let n = ((sweep.abs() / step.max(1e-4)).ceil() as usize).clamp(1, 4096);
        let mut pts = Vec::with_capacity(n + 1);
        pts.push(s);
        for i in 1..n {
            let t = i as f64 / n as f64;
            let a = a0 + sweep * t;
            pts.push([center[0] + r * a.cos(), center[1] + r * a.sin(), s[2] + (end[2] - s[2]) * t]);
        }
        pts.push(end);
        pts
    }

    fn finish(mut self, lexed: &Lexed) -> Result<Toolpaths, Error> {
        let header = std::mem::take(&mut self.header);
        let mut builds: Vec<LayerBuild> = std::mem::take(&mut self.layers).into_iter().filter(|l| !l.segments.is_empty()).collect();
        if builds.is_empty() {
            return Err(Error::NoExtrusion);
        }
        // Z of each layer: the slicer's comment when present, else the highest extrusion.
        let ztop = |l: &LayerBuild| l.z_comment.or(l.z_extrude_max).unwrap_or(0.0);
        builds.sort_by(|a, b| ztop(a).total_cmp(&ztop(b)));
        // Merge layers at the same Z (sequential printing, or several markers per Z).
        let mut merged: Vec<LayerBuild> = Vec::with_capacity(builds.len());
        for l in builds {
            match merged.last_mut() {
                Some(m) if (ztop(m) - ztop(&l)).abs() < 1e-3 => {
                    m.segments.extend(l.segments);
                    m.travels.extend(l.travels);
                    m.time_s += l.time_s;
                }
                _ => merged.push(l),
            }
        }
        let mut layers = Vec::with_capacity(merged.len());
        let mut prev = 0.0f32;
        for l in merged {
            let z = ztop(&l);
            // Trust the slicer's height unless it would overlap the previous layer.
            let gap = z - prev;
            let h = match l.h_comment {
                Some(hc) if hc <= gap + 1e-3 => hc,
                _ => gap,
            }
            .clamp(0.01, 2.0);
            layers.push(Layer { z_top: z, height: h, segments: l.segments, time_s: l.time_s as f32, travels: l.travels });
            prev = z;
        }

        let mut report = self.report;
        report.unknown_commands = lexed.unknown_commands.clone();
        report.unknown_features = lexed.unknown_features.clone();
        report.header_layer_count = header.layer_count;
        if let Some(n) = header.layer_count
            && n as usize != layers.len()
        {
            report.warnings.push(format!("The header announces {n} layers; {} layers with extrusion were found.", layers.len()));
        }
        if self.out_of_bed > 0 {
            report.warnings.push(format!("{} segments lie outside the bed area.", self.out_of_bed));
        }
        if !header.nozzle_from_file {
            report.warnings.push(format!("No nozzle diameter in the file; using {:.2} mm.", header.nozzle_diameter));
        }
        if !report.unknown_features.is_empty() {
            report.warnings.push(format!("{} unknown feature names were shown as OTHER.", report.unknown_features.len()));
        }
        if report.colour_changes > 0 {
            report.warnings.push(format!("{} M600 colour changes; each starts a new filament slot.", report.colour_changes));
        }

        let tool_count = (self.max_tool + 1).max(1) as usize;
        let tools = (0..tool_count.min(16))
            .map(|i| Tool {
                color: header.filament_colours.get(i).copied().flatten(),
                kind: header.filament_types.get(i).cloned().filter(|s| !s.is_empty()),
                name: header.filament_names.get(i).cloned().filter(|s| !s.is_empty()),
                used: self.used[i],
            })
            .collect();
        let mut paths = Toolpaths { layers, tools, header, bounds: Bounds::EMPTY, model_bounds: Bounds::EMPTY, report };
        paths.update_bounds();
        Ok(paths)
    }
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use crate::{Cancel, Feature, Options, read_bytes};

    fn read(s: &str) -> crate::Toolpaths {
        read_bytes(s.as_bytes(), &Options::default(), &(), &Cancel::new()).expect("parses")
    }

    #[test]
    fn simple_square_two_layers() {
        let g = "; nozzle_diameter = 0.4\nG90\nM83\n;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\n;TYPE:External perimeter\nG1 X0 Y0 Z0.2 F1200\n\
                 G1 X10 Y0 E0.5\nG1 X10 Y10 E0.5\nG1 X20 Y10\nG1 E-0.8\n;LAYER_CHANGE\n;Z:0.4\n;HEIGHT:0.2\nG1 Z0.4\nG1 E0.8\nG1 X30 Y10 E0.5\n";
        let p = read(g);
        assert_eq!(p.layers.len(), 2);
        assert!((p.layers[1].z_top - 0.4).abs() < 1e-6);
        assert_eq!(p.layers[0].segments.len(), 2);
        assert!(p.layers[0].segments[0].seam_start);
        assert!(!p.layers[0].segments[1].seam_start);
        assert_eq!(p.layers[0].segments[0].feature, Feature::OuterWall);
        // Width from E: 0.5 mm³·area / (10 mm · 0.2 mm)
        let area = std::f32::consts::PI * 0.875f32.powi(2);
        let w = 0.5 * area / (10.0 * 0.2);
        assert!((p.layers[0].segments[0].width - w.clamp(0.2, 1.0)).abs() < 1e-3);
    }

    #[test]
    fn rotate_z_turns_about_the_model_centre() {
        let g = "; nozzle_diameter = 0.4\nG90\nM83\n;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\n;TYPE:External perimeter\nG1 X0 Y0 Z0.2 F1200\n\
                 G1 X20 Y0 E0.5\nG1 X20 Y10 E0.5\n";
        let p = read(g);
        let c = p.model_bounds.center();
        let r = p.rotated_z(std::f32::consts::FRAC_PI_2);
        // A 20 × 10 footprint becomes 10 × 20 around the same centre; z is untouched.
        let (s0, s1) = (p.model_bounds.size(), r.model_bounds.size());
        assert!((s1[0] - s0[1]).abs() < 1e-3 && (s1[1] - s0[0]).abs() < 1e-3 && (s1[2] - s0[2]).abs() < 1e-6);
        let rc = r.model_bounds.center();
        assert!((rc[0] - c[0]).abs() < 1e-3 && (rc[1] - c[1]).abs() < 1e-3);
        // +90° maps (x, y) from the centre to (−y, x).
        let (a0, a) = (p.layers[0].segments[0].a, r.layers[0].segments[0].a);
        let (dx, dy) = (a0[0] - c[0], a0[1] - c[1]);
        assert!((a[0] - (c[0] - dy)).abs() < 1e-3 && (a[1] - (c[1] + dx)).abs() < 1e-3, "{a:?}");
        // A full turn is a no-op.
        let full = p.rotated_z(std::f32::consts::TAU);
        assert_eq!(full.layers[0].segments[0].a, p.layers[0].segments[0].a);
    }

    #[test]
    fn travels_record_retraction() {
        let g = "G90\nM83\n;LAYER_CHANGE\n;Z:0.2\n;TYPE:Outer wall\nG1 X0 Y0 Z0.2\nG1 X5 Y0 E0.3\nG1 X15 Y0\nG1 X20 Y0 E0.3\n\
                 G1 E-0.8\nG1 X30 Y0\nG1 E0.8\nG1 X35 Y0 E0.3\nG1 X35.5 Y0\nG1 X36 Y0 E0.1\n";
        let t = read(g);
        let tr = &t.layers[0].travels;
        assert_eq!(tr.len(), 2, "{tr:?}");
        assert_eq!((tr[0].a, tr[0].b, tr[0].retracted), ([5.0, 0.0], [15.0, 0.0], false));
        assert_eq!((tr[1].a, tr[1].b, tr[1].retracted), ([20.0, 0.0], [30.0, 0.0], true));
        // Travels are not material: the bounds end at the extrusions.
        assert!((t.bounds.max[0] - 36.0).abs() < 1.0);
    }

    #[test]
    fn extrusion_before_first_layer_is_ignored() {
        let g = "G90\nM83\nG1 X0 Y0 Z0.2\nG1 X50 E5\n;LAYER_CHANGE\n;Z:0.2\n;TYPE:Perimeter\nG1 X60 E0.3\n";
        let p = read(g);
        assert_eq!(p.segment_count(), 1);
    }

    #[test]
    fn arcs_are_tessellated() {
        let g = ";LAYER_CHANGE\n;Z:0.2\n;TYPE:Perimeter\nG90\nM83\nG1 X10 Y0 Z0.2\nG3 X-10 Y0 I-10 J0 E2\n";
        let p = read(g);
        let segs = &p.layers[0].segments;
        assert!(segs.len() > 10);
        let len: f32 = segs.iter().map(|s| s.length()).sum();
        assert!((len - std::f32::consts::PI * 10.0).abs() < 0.05, "len {len}");
        // CCW from (10,0) to (-10,0) passes through y > 0
        assert!(segs.iter().any(|s| s.b[1] > 9.0));
    }

    #[test]
    fn relative_and_absolute_e() {
        let g = ";LAYER_CHANGE\n;Z:0.2\n;TYPE:Perimeter\nG90\nM82\nG92 E0\nG1 X0 Y0 Z0.2\nG1 X10 E1\nG1 X20 E2\nG92 E0\nG1 X30 E1\n";
        let p = read(g);
        assert_eq!(p.segment_count(), 3);
    }

    #[test]
    fn tools_and_custom() {
        let g = "; filament_colour = #FF0000;#00FF00\n;LAYER_CHANGE\n;Z:0.2\nG90\nM83\nT1\n; FEATURE: Custom\nG1 X5 E3\n; FEATURE: Sparse infill\nG1 X10 Y0 Z0.2 E0.3\nT1000\nG1 X20 E0.3\n";
        let p = read(g);
        assert_eq!(p.segment_count(), 2);
        assert!(p.layers[0].segments.iter().all(|s| s.filament == 1));
        assert_eq!(p.tools.len(), 2);
        assert_eq!(p.tools[1].color, Some([0, 255, 0]));
    }

    #[test]
    fn no_extrusion_is_an_error() {
        assert!(read_bytes(b"G1 X10\n", &Options::default(), &(), &Cancel::new()).is_err());
    }
}
