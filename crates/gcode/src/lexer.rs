//! Parallel tokeniser: turns text lines into compact commands. No machine state here.

use std::collections::BTreeMap;

use rayon::prelude::*;

use crate::{Cancel, Error, Feature, Flavour, Progress};

/// Parameter slots of a motion command.
pub(crate) const PX: usize = 0;
pub(crate) const PY: usize = 1;
pub(crate) const PZ: usize = 2;
pub(crate) const PE: usize = 3;
pub(crate) const PF: usize = 4;
pub(crate) const PI: usize = 5;
pub(crate) const PJ: usize = 6;
pub(crate) const PR: usize = 7;

/// Parameters of a motion-like command: a presence mask and values.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Params {
    pub mask: u8,
    pub v: [f64; 8],
}

impl Params {
    pub fn has(&self, i: usize) -> bool {
        self.mask & (1 << i) != 0
    }
    pub fn get(&self, i: usize) -> Option<f64> {
        if self.has(i) { Some(self.v[i]) } else { None }
    }
}

/// Feature tag from a `;TYPE:` / `; FEATURE:` comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FeatTag {
    Known(Feature),
    /// Custom G-code (start/end/tool-change): never deposits.
    Custom,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Cmd {
    /// G0/G1 (code 1) or G2/G3 arcs (code 2 = CW, 3 = CCW).
    Move(u8, Params),
    AbsAll,
    RelAll,
    AbsE,
    RelE,
    SetPos(Params),
    Tool(u32),
    ColourChange,
    LayerChange,
    ZHeight(f32),
    LayerHeight(f32),
    Width(f32),
    Feature(FeatTag),
    WipeStart,
    WipeEnd,
}

pub(crate) struct Lexed {
    pub chunks: Vec<Vec<Cmd>>,
    pub meta: Vec<(String, String)>,
    pub unknown_commands: BTreeMap<String, u32>,
    pub unknown_features: BTreeMap<String, u32>,
    pub flavour: Flavour,
    pub lines: u64,
    pub has_layer_markers: bool,
}

struct ChunkOut {
    cmds: Vec<Cmd>,
    meta: Vec<(String, String)>,
    unknown_commands: BTreeMap<String, u32>,
    unknown_features: BTreeMap<String, u32>,
    lines: u64,
    has_layer_markers: bool,
}

pub(crate) fn lex_parallel(bytes: &[u8], progress: &dyn Progress, cancel: &Cancel) -> Result<Lexed, Error> {
    let threads = rayon::current_num_threads().max(1);
    let target = (bytes.len() / (threads * 8)).max(1 << 16);
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let mut end = (start + target).min(bytes.len());
        while end < bytes.len() && bytes[end - 1] != b'\n' {
            end += 1;
        }
        ranges.push((start, end));
        start = end;
    }
    let n = ranges.len().max(1);
    let done = std::sync::atomic::AtomicUsize::new(0);
    let outs: Vec<ChunkOut> = ranges
        .par_iter()
        .enumerate()
        .map(|(i, &(s, e))| {
            if cancel.is_cancelled() {
                return None;
            }
            let out = lex_chunk(&bytes[s..e], i == 0);
            let d = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            progress.report("PARSING", 0.6 * d as f32 / n as f32);
            Some(out)
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(Error::Cancelled)?;

    let head_len = bytes.len().min(8192);
    let flavour = detect_flavour(&bytes[..head_len]);
    let mut lexed = Lexed {
        chunks: Vec::with_capacity(outs.len()),
        meta: Vec::new(),
        unknown_commands: BTreeMap::new(),
        unknown_features: BTreeMap::new(),
        flavour,
        lines: 0,
        has_layer_markers: false,
    };
    for o in outs {
        lexed.lines += o.lines;
        lexed.has_layer_markers |= o.has_layer_markers;
        lexed.meta.extend(o.meta);
        for (k, v) in o.unknown_commands {
            *lexed.unknown_commands.entry(k).or_default() += v;
        }
        for (k, v) in o.unknown_features {
            *lexed.unknown_features.entry(k).or_default() += v;
        }
        lexed.chunks.push(o.cmds);
    }
    Ok(lexed)
}

fn detect_flavour(head: &[u8]) -> Flavour {
    let s = String::from_utf8_lossy(head);
    if s.contains("BambuStudio") {
        Flavour::Bambu
    } else if s.contains("OrcaSlicer") {
        Flavour::Orca
    } else if s.contains("SuperSlicer") {
        Flavour::SuperSlicer
    } else if s.contains("PrusaSlicer") {
        Flavour::Prusa
    } else if s.contains("Cura") || s.contains(";FLAVOR:") {
        Flavour::Cura
    } else {
        Flavour::Unknown
    }
}

fn lex_chunk(bytes: &[u8], first: bool) -> ChunkOut {
    let mut out = ChunkOut {
        cmds: Vec::with_capacity(bytes.len() / 24),
        meta: Vec::new(),
        unknown_commands: BTreeMap::new(),
        unknown_features: BTreeMap::new(),
        lines: 0,
        has_layer_markers: false,
    };
    // Header "key: value" pairs are only read at the very top of the file, before any command.
    let mut in_header = first;
    for line in bytes.split(|&b| b == b'\n') {
        out.lines += 1;
        let line = trim(line);
        if line.is_empty() {
            continue;
        }
        let (code, comment) = match line.iter().position(|&b| b == b';') {
            Some(p) => (trim(&line[..p]), Some(&line[p + 1..])),
            None => (line, None),
        };
        if let Some(c) = comment {
            lex_comment(c, &mut out, in_header);
        }
        if !code.is_empty() {
            in_header = false;
            lex_code(code, &mut out);
        }
    }
    out
}

fn trim(s: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut b = s.len();
    while a < b && s[a].is_ascii_whitespace() {
        a += 1;
    }
    while b > a && s[b - 1].is_ascii_whitespace() {
        b -= 1;
    }
    &s[a..b]
}

fn value_after<'a>(c: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    if c.starts_with(prefix) { Some(trim(&c[prefix.len()..])) } else { None }
}

fn lex_comment(c: &[u8], out: &mut ChunkOut, in_header: bool) {
    let t = trim(c);
    // Layer changes.
    if t == b"LAYER_CHANGE" || t == b"CHANGE_LAYER" || (t.starts_with(b"LAYER:") && !t.starts_with(b"LAYER_COUNT")) {
        out.has_layer_markers = true;
        out.cmds.push(Cmd::LayerChange);
        return;
    }
    type Tag = (&'static [u8], fn(f32) -> Cmd);
    let tagged: [Tag; 6] = [
        (b"Z:", Cmd::ZHeight),
        (b"Z_HEIGHT:", Cmd::ZHeight),
        (b"HEIGHT:", Cmd::LayerHeight),
        (b"LAYER_HEIGHT:", Cmd::LayerHeight),
        (b"WIDTH:", Cmd::Width),
        (b"LINE_WIDTH:", Cmd::Width),
    ];
    for (p, f) in tagged {
        if let Some(v) = value_after(t, p) {
            if let Some(x) = parse_num(v) {
                out.cmds.push(f(x as f32));
            }
            return;
        }
    }
    if let Some(v) = value_after(t, b"TYPE:").or_else(|| value_after(t, b"FEATURE:")) {
        let name = String::from_utf8_lossy(v);
        let tag = map_feature(&name).unwrap_or_else(|| {
            *out.unknown_features.entry(name.into_owned()).or_default() += 1;
            FeatTag::Known(Feature::Other)
        });
        out.cmds.push(Cmd::Feature(tag));
        return;
    }
    if t == b"WIPE_START" {
        out.cmds.push(Cmd::WipeStart);
        return;
    }
    if t == b"WIPE_END" {
        out.cmds.push(Cmd::WipeEnd);
        return;
    }
    // Metadata: "key = value" anywhere (Prusa puts its config at the end), "key: value" in the header only.
    if let Some(p) = find(t, b" = ") {
        let k = trim(&t[..p]);
        if !k.is_empty() && k.len() < 80 && !k.contains(&b' ') {
            out.meta.push((String::from_utf8_lossy(k).into_owned(), String::from_utf8_lossy(trim(&t[p + 3..])).into_owned()));
        }
    } else if in_header && let Some(p) = t.iter().position(|&b| b == b':') {
        let k = trim(&t[..p]);
        if !k.is_empty() && k.len() < 80 {
            out.meta.push((String::from_utf8_lossy(k).into_owned(), String::from_utf8_lossy(trim(&t[p + 1..])).into_owned()));
        }
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// Maps slicer feature names (Prusa/Orca/SuperSlicer `;TYPE:`, Bambu `; FEATURE:`, Cura `;TYPE:`) to features.
pub(crate) fn map_feature(name: &str) -> Option<FeatTag> {
    let n = name.trim().to_ascii_lowercase();
    use Feature as F;
    let f = match n.as_str() {
        "custom" => return Some(FeatTag::Custom),
        "outer wall" | "external perimeter" | "overhang wall" | "overhang perimeter" | "wall-outer" => F::OuterWall,
        "inner wall" | "perimeter" | "internal perimeter" | "wall-inner" | "floating vertical shell" => F::InnerWall,
        "top surface" | "top solid infill" | "skin" => F::Top,
        "bottom surface" | "bottom solid infill" => F::Bottom,
        "sparse infill" | "internal infill" | "infill" | "fill" => F::SparseInfill,
        "internal solid infill" | "solid infill" | "gap infill" | "gap fill" | "thin wall" => F::SolidInfill,
        "bridge" | "bridge infill" | "internal bridge" | "internal bridge infill" | "external bridge infill" => F::Bridge,
        "support"
        | "support material"
        | "support interface"
        | "support material interface"
        | "support transition"
        | "support-interface"
        | "support-infill" => F::Support,
        "ironing" => F::Ironing,
        "prime tower" | "wipe tower" | "prime-tower" => F::WipeTower,
        "skirt" | "brim" | "skirt/brim" | "skirt brim" => F::SkirtBrim,
        "mixed" | "unknown" => F::Other,
        _ => return None,
    };
    Some(FeatTag::Known(f))
}

fn lex_code(code: &[u8], out: &mut ChunkOut) {
    let letter = code[0].to_ascii_uppercase();
    let mut i = 1;
    let (major, minor, ni) = parse_code_number(code, i);
    i = ni;
    let Some(major) = major else {
        count_unknown(code, out);
        return;
    };
    let params = |i| parse_params(&code[i..]);
    let cmd = match (letter, major, minor) {
        (b'G', 0 | 1, 0) => Cmd::Move(1, params(i)),
        (b'G', 2, 0) => Cmd::Move(2, params(i)),
        (b'G', 3, 0) => Cmd::Move(3, params(i)),
        (b'G', 90, 0) => Cmd::AbsAll,
        (b'G', 91, 0) => Cmd::RelAll,
        (b'G', 92, 0) => Cmd::SetPos(params(i)),
        (b'M', 82, 0) => Cmd::AbsE,
        (b'M', 83, 0) => Cmd::RelE,
        (b'M', 600, 0) => Cmd::ColourChange,
        (b'T', n, 0) => Cmd::Tool(n),
        // Known, harmless, or handled through their effects: firmware retraction, AMS blocks, temperatures, fans,
        // motion settings, waits, homing, levelling, progress.
        (b'G', 4 | 10 | 11 | 17 | 21 | 28 | 29 | 80, _)
        | (b'M', 73 | 104 | 105 | 106 | 107 | 109 | 140 | 190 | 201 | 203 | 204 | 205 | 220 | 221 | 400 | 620 | 621 | 84 | 900, _) => {
            return;
        }
        _ => {
            count_unknown(code, out);
            return;
        }
    };
    out.cmds.push(cmd);
}

fn count_unknown(code: &[u8], out: &mut ChunkOut) {
    let end = code.iter().position(|b| b.is_ascii_whitespace()).unwrap_or(code.len()).min(16);
    let key = String::from_utf8_lossy(&code[..end]).to_ascii_uppercase();
    *out.unknown_commands.entry(key).or_default() += 1;
}

fn parse_code_number(code: &[u8], mut i: usize) -> (Option<u32>, u32, usize) {
    let s = i;
    let mut v: u32 = 0;
    while i < code.len() && code[i].is_ascii_digit() {
        v = v.saturating_mul(10).saturating_add((code[i] - b'0') as u32);
        i += 1;
    }
    if i == s {
        return (None, 0, i);
    }
    let mut minor = 0;
    if i < code.len() && code[i] == b'.' {
        i += 1;
        while i < code.len() && code[i].is_ascii_digit() {
            minor = minor * 10 + (code[i] - b'0') as u32;
            i += 1;
        }
    }
    (Some(v), minor, i)
}

fn parse_params(s: &[u8]) -> Params {
    let mut p = Params::default();
    let mut i = 0;
    while i < s.len() {
        let c = s[i].to_ascii_uppercase();
        i += 1;
        let slot = match c {
            b'X' => PX,
            b'Y' => PY,
            b'Z' => PZ,
            b'E' => PE,
            b'F' => PF,
            b'I' => PI,
            b'J' => PJ,
            b'R' => PR,
            _ => continue,
        };
        let st = i;
        while i < s.len() && (s[i].is_ascii_digit() || matches!(s[i], b'.' | b'-' | b'+')) {
            i += 1;
        }
        if let Some(v) = parse_num(&s[st..i]) {
            p.mask |= 1 << slot;
            p.v[slot] = v;
        } else if st == i && slot != PF {
            // A bare axis letter (G92 E) means zero.
            p.mask |= 1 << slot;
            p.v[slot] = 0.0;
        }
    }
    p
}

/// Fast decimal parser for G-code numbers ("-.8", "130.728", "+1"). Returns `None` for garbage.
pub(crate) fn parse_num(s: &[u8]) -> Option<f64> {
    let s = trim(s);
    let mut i = 0;
    let mut neg = false;
    if i < s.len() && (s[i] == b'-' || s[i] == b'+') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut int: u64 = 0;
    let mut digits = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        int = int.wrapping_mul(10).wrapping_add((s[i] - b'0') as u64);
        i += 1;
        digits += 1;
    }
    let mut frac = 0f64;
    if i < s.len() && s[i] == b'.' {
        i += 1;
        let mut f: u64 = 0;
        let mut n = 0i32;
        while i < s.len() && s[i].is_ascii_digit() {
            if n < 18 {
                f = f * 10 + (s[i] - b'0') as u64;
                n += 1;
            }
            i += 1;
            digits += 1;
        }
        frac = f as f64 / 10f64.powi(n);
    }
    if digits == 0 || digits > 30 {
        return None;
    }
    // Ignore trailing garbage such as units or "A" in "S0A".
    let v = int as f64 + frac;
    Some(if neg { -v } else { v })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(parse_num(b"-.8"), Some(-0.8));
        assert_eq!(parse_num(b"130.728"), Some(130.728));
        assert_eq!(parse_num(b"+2"), Some(2.0));
        assert_eq!(parse_num(b"x"), None);
        assert_eq!(parse_num(b""), None);
    }

    #[test]
    fn features() {
        assert_eq!(map_feature("Outer wall"), Some(FeatTag::Known(Feature::OuterWall)));
        assert_eq!(map_feature("External perimeter"), Some(FeatTag::Known(Feature::OuterWall)));
        assert_eq!(map_feature("WALL-INNER"), Some(FeatTag::Known(Feature::InnerWall)));
        assert_eq!(map_feature("Custom"), Some(FeatTag::Custom));
        assert_eq!(map_feature("Prime tower"), Some(FeatTag::Known(Feature::WipeTower)));
        assert_eq!(map_feature("whatever"), None);
    }

    #[test]
    fn params() {
        let p = parse_params(b" X1.5 Y-2 E.04");
        assert_eq!(p.get(PX), Some(1.5));
        assert_eq!(p.get(PY), Some(-2.0));
        assert_eq!(p.get(PE), Some(0.04));
        assert_eq!(p.get(PZ), None);
    }
}
