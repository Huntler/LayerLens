// Workbench: a black self-healing cutting mat (1 cm grid, dashed half-cm crosses, angle lines, cm numbers) on a
// light desk against a mint wall, with an iFixit-style precision bit kit: the open kit behind right (black tray,
// two-layer foam with labelled slots, 64 tilted bits with Torx/Phillips/hex/flat/tri tips, a column of sockets,
// a knurled driver with a blue cap, an extension bar) and its lid behind left, lying open side up (hollow, thin
// divider fins on the floor, corner posts with magnets).
//
// Layout is relative to the print: the mat's top is z = 0, props keep a margin from the print's bounding box.
// The lid and the kit are signed distance fields, sphere-traced inside their bounding boxes.

const WB_M_MAT: u32 = 1u;
const WB_M_MAT_EDGE: u32 = 2u;
const WB_M_DESK: u32 = 3u;
const WB_M_WALL: u32 = 4u;
const WB_M_TAPE: u32 = 6u;
const WB_M_PENCIL: u32 = 7u;
const WB_M_SOCKET: u32 = 8u;
const WB_M_TRUNK: u32 = 9u;
const WB_M_LID: u32 = 10u;
const WB_M_KIT: u32 = 20u;

// Mat: grid 570 mm wide and at least 300 mm deep (deeper for big prints, so the props behind still fit),
// 15 mm number bands; 3 mm thick.
const WB_GW: f32 = 570.0;
const WB_BAND: f32 = 15.0;
const WB_MAT_T: f32 = 3.0;

// Kit tray and lid: 156 × 124 mm. The lid is 18 mm tall with a 2.6 mm wall and a 2.5 mm floor.
const WB_TRAY_H: vec2<f32> = vec2<f32>(78.0, 62.0);
const WB_LID_H: vec3<f32> = vec3<f32>(78.0, 62.0, 9.0);
const WB_LID_WALL: f32 = 2.6;
const WB_LID_FLOOR: f32 = 2.5;
const WB_TRAY_TOP: f32 = 22.0;
const WB_FOAM_TOP: f32 = 16.0;
const WB_BLUE_TOP: f32 = 14.0;
const WB_KIT_TOP: f32 = 31.0;
const WB_INNER: f32 = 4.5;
// Bit grid in tray coordinates (u along the long side, v across): 8 columns × 8 rows, then a column of sockets.
const WB_U0: f32 = -58.0;
const WB_PU: f32 = 15.0;
const WB_V0: f32 = -34.0;
const WB_PV: f32 = 9.5;
const WB_NU: i32 = 7;
const WB_NV: i32 = 8;
const WB_SOCKET_U: f32 = 52.0;
// Bits: 4 mm hex (2 mm apothem), 25 mm long, pushed into slanted holes in the foam (leaning towards −u) so that
// about 11 mm shows. The hole's opening is centred on the cell; the bit's base sits deeper, towards +u.
const WB_TILT: f32 = 0.85;
const WB_BIT_L: f32 = 25.0;
const WB_BIT_A: f32 = 2.0;
const WB_BIT_BASE: f32 = 7.0;
const WB_SLOT_BOTTOM: f32 = 8.0;
// The driver lies along u at (v, w); the extension bar along the far side.
const WB_DRV_V: f32 = -46.0;
const WB_DRV_W: f32 = 17.0;
const WB_EXT_V: f32 = 49.0;
const WB_EXT_W: f32 = 16.3;

// ---- layout -------------------------------------------------------------------------------------------------

fn wb_half() -> vec2<f32> { return max(print_size().xy * 0.5, vec2<f32>(20.0)); }

// Grid depth: the near margin, the print, and the lid behind it (its back + 8 mm), in whole centimetres.
fn wb_gh() -> f32 {
    let h = wb_half().y;
    return 10.0 * ceil((max(92.0, h + 45.0) + h + 62.0 + 2.0 * WB_LID_H.y + 8.0 - WB_BAND) / 10.0);
}

// The mat lies rotated by 180° (its numbers read from the far side): mat coordinates m = origin − q.
fn wb_mat_origin() -> vec2<f32> {
    return vec2<f32>(232.0, wb_gh() - max(92.0, wb_half().y + 45.0));
}
fn wb_mat_coords(q: vec2<f32>) -> vec2<f32> { return wb_mat_origin() - q; }
fn wb_wall_y() -> f32 { return wb_mat_origin().y + WB_BAND + 28.0; }

// The lid's centre at the mat (z = 0).
fn wb_lid_center() -> vec3<f32> {
    let h = wb_half();
    let c = print_center().xy;
    return vec3<f32>(c.x - h.x - 40.0 - WB_LID_H.x, c.y + h.y + 62.0 + WB_LID_H.y, 0.0);
}
fn wb_kit_center() -> vec2<f32> {
    let h = wb_half();
    return print_center().xy + vec2<f32>(h.x + 100.0, h.y + 55.0);
}
fn wb_kit_rot() -> vec2<f32> {
    let a = scene_params[4].x;
    return vec2<f32>(cos(a), sin(a));
}
// World → tray coordinates (u along the long side, v across, w = z).
fn wb_to_kit(p: vec3<f32>) -> vec3<f32> {
    let cs = wb_kit_rot();
    let d = p.xy - wb_kit_center();
    return vec3<f32>(cs.x * d.x + cs.y * d.y, -cs.y * d.x + cs.x * d.y, p.z);
}
fn wb_dir_to_kit(v: vec3<f32>) -> vec3<f32> {
    let cs = wb_kit_rot();
    return vec3<f32>(cs.x * v.x + cs.y * v.y, -cs.y * v.x + cs.x * v.y, v.z);
}
fn wb_dir_from_kit(v: vec3<f32>) -> vec3<f32> {
    let cs = wb_kit_rot();
    return vec3<f32>(cs.x * v.x - cs.y * v.y, cs.y * v.x + cs.x * v.y, v.z);
}

// ---- small tools ------------------------------------------------------------------------------------------------

// Entry and exit distances of a ray through a box (entry clamped to 0); x > y means a miss.
fn wb_slab(ro: vec3<f32>, rd: vec3<f32>, bmin: vec3<f32>, bmax: vec3<f32>) -> vec2<f32> {
    let inv = 1.0 / select(rd, vec3<f32>(1e-12), abs(rd) < vec3<f32>(1e-12));
    let t0 = (bmin - ro) * inv;
    let t1 = (bmax - ro) * inv;
    let tn = min(t0, t1);
    let tf = max(t0, t1);
    return vec2<f32>(max(max(max(tn.x, tn.y), tn.z), 0.0), min(min(tf.x, tf.y), tf.z));
}

fn wb_rrect(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// Extrudes a 2D distance over |z| < hz with rounded edges of radius re.
fn wb_extrude(d2: f32, z: f32, hz: f32, re: f32) -> f32 {
    let w = vec2<f32>(d2 + re, abs(z) - hz + re);
    return min(max(w.x, w.y), 0.0) + length(max(w, vec2<f32>(0.0))) - re;
}

fn wb_cyl(p: vec3<f32>, r: f32, hz: f32) -> f32 {
    let d = vec2<f32>(length(p.xy) - r, abs(p.z) - hz);
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0)));
}

// Hexagonal prism along z: apothem a, half length hz.
fn wb_hex(p: vec3<f32>, a: f32, hz: f32) -> f32 {
    let k = vec3<f32>(-0.8660254, 0.5, 0.57735);
    var q = abs(p);
    let d0 = 2.0 * min(dot(k.xy, q.xy), 0.0);
    let qxy = q.xy - d0 * k.xy;
    let d = vec2<f32>(length(qxy - vec2<f32>(clamp(qxy.x, -k.z * a, k.z * a), a)) * sign(qxy.y - a), q.z - hz);
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0)));
}

// Pixel footprint at p in mm, widened at grazing angles: the width of a filter for procedural detail.
fn wb_footprint(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let v = P.cam_pos.xyz - p;
    let dist = length(v);
    return max(dist * P.cam_up.w, 1e-4) / max(abs(dot(n, v / dist)), 0.25);
}

// Coverage of a line of half width hw at distance d, box-filtered over the footprint fp.
fn wb_line(d: f32, hw: f32, fp: f32) -> f32 {
    return clamp(0.5 + (hw - abs(d)) / fp, 0.0, 1.0);
}

// Gradient of a scalar noise height → normal perturbation.
fn wb_bump(q: vec2<f32>, scale: f32, amount: f32) -> vec2<f32> {
    let e = 0.15;
    let gx = vnoise((q + vec2<f32>(e, 0.0)) * scale) - vnoise((q - vec2<f32>(e, 0.0)) * scale);
    let gy = vnoise((q + vec2<f32>(0.0, e)) * scale) - vnoise((q - vec2<f32>(0.0, e)) * scale);
    return -amount * vec2<f32>(gx, gy) / (2.0 * e);
}


// 2D regular hexagon of apothem a.
fn wb_hex2(p: vec2<f32>, a: f32) -> f32 {
    let k = vec3<f32>(-0.8660254, 0.5, 0.57735);
    var q = abs(p);
    q -= 2.0 * min(dot(k.xy, q), 0.0) * k.xy;
    q -= vec2<f32>(clamp(q.x, -k.z * a, k.z * a), a);
    return length(q) * sign(q.y);
}

// A ring groove profile: depth at distance x from its centre line.
fn wb_groove(x: f32, depth: f32, half_w: f32) -> f32 {
    return depth * smoothstep(half_w, 0.0, abs(x));
}

// Coverage of a 1–2 digit number centred at the origin of l (x right, y up), glyphs h mm tall.
fn wb_digits(l: vec2<f32>, value: i32, h: f32) -> f32 {
    let nd = select(1, 2, value >= 10);
    var cov = 0.0;
    for (var di = 0; di < nd; di++) {
        var digit = value % 10;
        if nd == 2 && di == 0 { digit = value / 10; }
        let cx = (f32(di) - 0.5 * f32(nd - 1)) * h * 0.47;
        let u = (l.x - cx) / (h * 0.75) + 0.5;
        let v = 0.5 - l.y / h;
        if u > 0.0 && u < 1.0 && v > 0.0 && v < 1.0 {
            cov = max(cov, textureSampleLevel(scene_tex0, scene_samp, vec2<f32>((f32(digit) + u) / 10.0, v), 0.0).r);
        }
    }
    return cov;
}

// Dust: sparse pale specks in cells of `cell` mm with probability `density`, filtered by the footprint.
fn wb_dust(q: vec2<f32>, cell: f32, density: f32, fp: f32, seed: i32) -> f32 {
    let c = vec2<i32>(floor(q / cell));
    if hash21(c + vec2<i32>(seed, 3)) > density { return 0.0; }
    let off = vec2<f32>(hash21(c + vec2<i32>(7, seed)), hash21(c + vec2<i32>(seed, 11))) * cell;
    let r = cell * (0.06 + 0.12 * hash21(c + vec2<i32>(5, seed)));
    return clamp(0.5 + (r - length(q - (vec2<f32>(c) * cell + off))) / max(fp, 1e-3), 0.0, 1.0);
}

// Lint: short, slightly curved pale fibres.
fn wb_lint(q: vec2<f32>, fp: f32) -> f32 {
    let c = vec2<i32>(floor(q / 12.0));
    if hash21(c + vec2<i32>(41, 9)) > 0.25 { return 0.0; }
    let o = (vec2<f32>(c) + vec2<f32>(hash21(c + vec2<i32>(1, 2)), hash21(c + vec2<i32>(3, 4)))) * 12.0;
    let a = hash21(c + vec2<i32>(5, 6)) * PI;
    let d = q - o;
    let along = dot(d, vec2<f32>(cos(a), sin(a)));
    var across = dot(d, vec2<f32>(-sin(a), cos(a)));
    across += 0.08 * along * along * (hash21(c + vec2<i32>(7, 8)) - 0.5);
    let len = 1.5 + 3.0 * hash21(c + vec2<i32>(9, 1));
    return wb_line(across, 0.03, max(fp, 0.02)) * step(abs(along), len) * 0.8;
}

// ---- lid (SDF in lid coordinates: centre of its footprint at the origin, z up from the mat) -----------------

fn wb_lid_post(q: vec2<f32>) -> vec2<f32> { return abs(q) - (WB_LID_H.xy - vec2<f32>(6.0)); }

// The floor fins: 5 along the long side, 7 across, 0.9 mm thick, 3.2 mm tall, ramping down at their ends.
fn wb_fin(along: f32, across: f32, len: f32, z: f32) -> f32 {
    let h = 2.2 * clamp((len - abs(along)) / 6.0, 0.0, 1.0);
    let side = max(abs(across) - 0.45, abs(along) - len);
    return max(side, max((z - WB_LID_FLOOR - h) * 0.85, WB_LID_FLOOR - 0.6 - z));
}

fn wb_lid_sdf(q: vec3<f32>) -> f32 {
    let outer = wb_extrude(wb_rrect(q.xy, WB_LID_H.xy, 8.0), q.z - WB_LID_H.z, WB_LID_H.z, 1.2);
    let cav = wb_extrude(wb_rrect(q.xy, WB_LID_H.xy - vec2<f32>(WB_LID_WALL), 6.0), q.z - WB_LID_FLOOR - 10.0, 10.0, 1.0);
    var d = max(outer, -cav);
    // Corner posts carrying the magnets.
    let c = wb_lid_post(q.xy);
    d = min(d, wb_cyl(vec3<f32>(c, q.z - WB_LID_H.z), 3.6, WB_LID_H.z - 0.3));
    d = min(d, wb_cyl(vec3<f32>(c, q.z - 2.0 * WB_LID_H.z + 0.15), 2.5, 0.25));
    // Fins.
    let sv = 2.0 * (WB_LID_H.y - WB_LID_WALL) / 6.0;
    let su = 2.0 * (WB_LID_H.x - WB_LID_WALL) / 8.0;
    let kv = clamp(round(q.y / sv), -2.0, 2.0);
    let ku = clamp(round(q.x / su), -3.0, 3.0);
    d = min(d, wb_fin(q.x, q.y - kv * sv, WB_LID_H.x - 16.0, q.z));
    d = min(d, wb_fin(q.y, q.x - ku * su, WB_LID_H.y - 12.0, q.z));
    // A moulded resin mark: a raised ring 0.25 mm proud of the floor.
    let e = q.xy - vec2<f32>(-WB_LID_H.x + 22.0, -8.0);
    d = min(d, max(abs(length(e) - 4.0) - 0.35, abs(q.z - WB_LID_FLOOR) - 0.25));
    return d;
}

fn wb_lid_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    let o = ro - wb_lid_center();
    let r = wb_slab(o, rd, vec3<f32>(-WB_LID_H.xy - vec2<f32>(0.5), 0.0), vec3<f32>(WB_LID_H.xy + vec2<f32>(0.5), 2.0 * WB_LID_H.z + 0.6));
    if r.x > r.y || r.x > tmax { return h; }
    var t = r.x;
    let tend = min(r.y, tmax);
    for (var i = 0; i < 220; i++) {
        let q = o + rd * t;
        let d = wb_lid_sdf(q);
        if d < 0.0005 + 0.00005 * t {
            h.t = t;
            h.mat = WB_M_LID;
            let e = vec2<f32>(0.006, 0.0);
            h.n = normalize(vec3<f32>(
                wb_lid_sdf(q + e.xyy) - wb_lid_sdf(q - e.xyy),
                wb_lid_sdf(q + e.yxy) - wb_lid_sdf(q - e.yxy),
                wb_lid_sdf(q + e.yyx) - wb_lid_sdf(q - e.yyx)));
            return h;
        }
        // The fins repeat: don't step past the next one unseen.
        t += select(d, min(d, 4.0), q.z < WB_LID_FLOOR + 4.0);
        if t > tend { break; }
    }
    return h;
}

fn wb_lid_surface(p: vec3<f32>, n: vec3<f32>) -> Surf {
    var s: Surf;
    let q = p - wb_lid_center();
    let fp = wb_footprint(p, n);
    let detail = 1.0 - smoothstep(0.05, 0.3, fp);
    s.cavity = 1.0;
    let c = wb_lid_post(q.xy);
    if length(c) < 2.55 && q.z > 2.0 * WB_LID_H.z - 0.2 {
        // Nickel magnets, a little tarnished.
        s.albedo = vec3<f32>(0.6, 0.58, 0.54) * (0.85 + 0.2 * vnoise(q.xy * 3.0));
        s.rough = 0.25;
        s.metal = 1.0;
        s.n = n;
        return s;
    }
    // Black polypropylene with a fine moulded grain; satin, greasier where hands touch it.
    let smudge = fbm(q.xy * 0.07 + vec2<f32>(q.z * 0.1, 3.0));
    s.albedo = vec3<f32>(0.021, 0.021, 0.022) * (0.85 + 0.35 * smudge);
    s.rough = 0.5 + 0.18 * (smudge - 0.5);
    s.n = normalize(n + vec3<f32>(wb_bump(q.xy + q.z, 2.2, 0.05 * detail), 0.0));
    let inside = -wb_rrect(q.xy, WB_LID_H.xy - vec2<f32>(WB_LID_WALL), 6.0);
    let on_floor = n.z > 0.8 && q.z < WB_LID_FLOOR + 0.4 && inside > 0.0;
    if q.z > 2.0 * WB_LID_H.z - 0.3 {
        // The rim: rubbed shiny, with fingerprints.
        s.rough = 0.32 + 0.25 * smoothstep(0.4, 0.7, fbm(q.xy * 0.3));
    }
    if on_floor || (inside > 0.0 && q.z < WB_LID_FLOOR + 3.4 && abs(n.z) < 0.5) {
        // Dust settles along the walls and fins; a few scratches and two ejector-pin marks on the floor.
        let near_wall = exp(-max(inside, 0.0) / 7.0);
        let haze = (0.25 + 0.75 * near_wall) * smoothstep(0.35, 0.7, fbm(q.xy * 0.12 + vec2<f32>(5.0, 1.0)));
        s.albedo += vec3<f32>(0.035, 0.034, 0.032) * haze;
        s.rough = mix(s.rough, 0.85, 0.6 * haze);
        let speck = wb_dust(q.xy, 0.9, 0.035 + 0.08 * near_wall, fp, 17) + wb_lint(q.xy + vec2<f32>(3.0, 0.0), fp);
        s.albedo = mix(s.albedo, vec3<f32>(0.42, 0.41, 0.38), 0.75 * min(speck, 1.0) * detail);
        let sc = wb_cuts(q.xy * 1.3 + vec2<f32>(400.0, 90.0), fp);
        s.albedo = mix(s.albedo, vec3<f32>(0.07), 0.5 * sc);
        s.rough = mix(s.rough, 0.8, sc);
        for (var k = 0; k < 2; k++) {
            let ep = vec2<f32>(select(-31.0, 36.0, k == 1), select(18.0, -22.0, k == 1));
            let ring = abs(length(q.xy - ep) - 2.6);
            s.rough = mix(s.rough, 0.3, wb_line(length(q.xy - ep), 2.6, fp));
            s.cavity *= 1.0 - 0.4 * wb_line(ring, 0.1, fp);
        }
    }
    // Dark crease where the fins and walls meet the floor.
    if q.z < WB_LID_FLOOR + 0.5 && inside > 0.0 {
        s.cavity *= 0.75;
    }
    return s;
}

// ---- kit (SDF in tray coordinates) -------------------------------------------------------------------------

// kind: 0 = bit, 1 = socket. tip: 0 Phillips, 1 Torx, 2 hex, 3 flat, 4 tri-wing.
struct WbBit { base: vec3<f32>, kind: i32, tip: i32, rs: f32, present: bool, inside: bool, label: i32 }

fn wb_col_u(i: i32) -> f32 { return select(WB_U0 + f32(i) * WB_PU, WB_SOCKET_U, i == WB_NU); }

fn wb_cell_i(u: f32) -> i32 { return clamp(i32(round((u - WB_U0) / WB_PU)), 0, WB_NU); }
fn wb_cell_j(v: f32) -> i32 { return clamp(i32(round((v - WB_V0) / WB_PV)), 0, WB_NV - 1); }

fn wb_bit(i: i32, j: i32) -> WbBit {
    var b: WbBit;
    let u = wb_col_u(i);
    let v = WB_V0 + f32(j) * WB_PV;
    let hh = hash21(vec2<i32>(i * 3 + 11, j * 7 + 5));
    let inside = i >= 0 && i <= WB_NU && j >= 0 && j < WB_NV;
    b.kind = select(0, 1, i == WB_NU || (i == 3 && j == 6) || (i == 5 && j == 1));
    b.rs = select(3.6, 3.1 + 0.22 * f32(j), i == WB_NU);
    b.present = inside && (hh > 0.08 || b.kind == 1);
    b.inside = inside;
    b.tip = i32(floor(hash21(vec2<i32>(i * 5 + 1, j * 3 + 2)) * 5.0));
    b.label = 1 + i32(hash21(vec2<i32>(i + 31, j + 17)) * 30.0);
    let run = (WB_FOAM_TOP - WB_BIT_BASE) * tan(WB_TILT);
    b.base = select(vec3<f32>(u + run, v, WB_BIT_BASE), vec3<f32>(u, v, WB_SLOT_BOTTOM), b.kind == 1);
    return b;
}

// Bit-local coordinates: z along the leaning axis from the slot bottom, x in the lean plane.
fn wb_bit_local(p: vec3<f32>, base: vec3<f32>) -> vec3<f32> {
    let d = p - base;
    let ca = cos(WB_TILT);
    let sa = sin(WB_TILT);
    return vec3<f32>(ca * d.x + sa * d.z, d.y, -sa * d.x + ca * d.z);
}

// The working end of a bit: a 2D profile at height z (t runs 0 → 1 over the last 5 mm).
fn wb_tip2(xy: vec2<f32>, tip: i32, t: f32, size: f32) -> f32 {
    switch tip {
        case 0: {
            // Phillips: a cone with four flutes.
            let cone = length(xy) - mix(1.7, 0.35, pow(t, 1.3));
            let flute = 0.2 - min(abs(xy.x), abs(xy.y)) - max(0.0, 0.7 - t) * 4.0;
            return max(cone, flute);
        }
        case 1: {
            // Torx: six lobes.
            let a = atan2(xy.y, xy.x);
            return 0.8 * (length(xy) - (0.9 + 0.7 * size) * (0.8 + 0.18 * cos(6.0 * a)));
        }
        case 2: { return wb_hex2(xy, 0.7 + 0.8 * size); }
        case 3: { return max(abs(xy.x) - 1.9, abs(xy.y) - mix(1.0, 0.18, t)); }
        default: {
            let k = 0.8660254;
            return max(max(-xy.y, k * xy.x + 0.5 * xy.y), -k * xy.x + 0.5 * xy.y) - (0.5 + 0.4 * size);
        }
    }
}

fn wb_bit_sdf(p: vec3<f32>, b: WbBit) -> f32 {
    if !b.present { return BIG; }
    if b.kind == 1 {
        // Socket: an upright chrome cylinder, 16 mm tall, with a hex hole and a chamfered top.
        let q = p - b.base;
        var body = wb_cyl(q - vec3<f32>(0.0, 0.0, 8.0), b.rs, 8.0);
        body = max(body, (length(q.xy) - b.rs + 0.6 + (q.z - 15.4)) * 0.7);
        let hole = wb_hex(q - vec3<f32>(0.0, 0.0, 16.0), b.rs * 0.55, 6.0);
        return max(body, -hole);
    }
    let l = wb_bit_local(p, b.base);
    let size = hash21(vec2<i32>(i32(b.base.x * 3.0), i32(b.base.y * 3.0)));
    var d2 = wb_hex2(l.xy, WB_BIT_A);
    // The detent groove the driver's ball snaps into.
    d2 += wb_groove(l.z - 7.5, 0.35, 0.6);
    let t = clamp((l.z - (WB_BIT_L - 5.0)) / 5.0, 0.0, 1.0);
    let blend = smoothstep(WB_BIT_L - 6.5, WB_BIT_L - 5.0, l.z);
    d2 = mix(d2, wb_tip2(l.xy, b.tip, t, size), blend);
    let dz = abs(l.z - 0.5 * WB_BIT_L) - 0.5 * WB_BIT_L;
    return 0.8 * (min(max(d2, dz), 0.0) + length(max(vec2<f32>(d2, dz), vec2<f32>(0.0))));
}

// Radius profiles of the driver and the extension bar along u, and their end caps.
fn wb_drv_radius(u: f32) -> f32 {
    if u < -62.0 { return mix(0.45, 2.0, smoothstep(-72.0, -68.5, u)); }
    if u < -50.0 { return 2.7; }
    if u < -42.0 { return mix(3.4, 5.4, (u + 50.0) / 8.0); }
    if u < -36.0 { return 5.5; }
    if u < 20.0 { return 6.0; }
    if u < 50.0 { return 6.3 - wb_groove(u - 21.0, 0.25, 0.5); }
    var r = 6.5 - wb_groove(u - 55.5, 0.4, 0.6) - wb_groove(u - 61.0, 0.4, 0.6) - wb_groove(u - 50.2, 0.2, 0.35);
    return r - 1.0 * smoothstep(68.6, 70.0, u) * smoothstep(68.6, 70.0, u);
}

fn wb_drv_sdf(p: vec3<f32>) -> f32 {
    let rho = length(p.yz - vec2<f32>(WB_DRV_V, WB_DRV_W));
    return 0.85 * max(rho - wb_drv_radius(p.x), max(-72.0 - p.x, p.x - 70.0));
}

fn wb_ext_radius(u: f32) -> f32 {
    if u < -60.0 { return 2.4 - 0.5 * smoothstep(-61.0, -70.0, u); }
    if u < 30.0 { return 3.0; }
    if u < 31.5 { return mix(3.0, 4.3, (u - 30.0) / 1.5); }
    if u < 44.0 { return 4.3; }
    return 4.3 - wb_groove(u - 47.0, 0.25, 0.4) - 0.5 * smoothstep(57.0, 58.0, u);
}

fn wb_ext_sdf(p: vec3<f32>) -> f32 {
    let rho = length(p.yz - vec2<f32>(WB_EXT_V, WB_EXT_W));
    return 0.85 * max(rho - wb_ext_radius(p.x), max(-70.0 - p.x, p.x - 58.0));
}

// The hole a bit or socket sits in: a slanted rounded box around the bit, wider on its upper side so the blue
// foam below shows through the opening; a round hole for a socket.
fn wb_hole(p: vec3<f32>, b: WbBit) -> f32 {
    if !b.inside { return BIG; }
    if b.kind == 1 { return wb_cyl(p - b.base - vec3<f32>(0.0, 0.0, 5.0), b.rs + 0.4, 5.05); }
    let l = wb_bit_local(p, b.base);
    let q = vec3<f32>(l.x - 1.8, l.y, l.z - 0.5 * WB_BIT_L);
    let d2 = wb_rrect(q.xy, vec2<f32>(3.9, 2.6), 1.4);
    return max(max(d2, abs(q.z) - 0.5 * WB_BIT_L - 3.0), WB_SLOT_BOTTOM - p.z);
}

struct WbKitHit { d: f32, part: u32 }

// part: 0 tray plastic/foam, 1 bit or socket, 2 driver, 3 extension.
fn wb_kit_map(p: vec3<f32>) -> WbKitHit {
    var o: WbKitHit;
    let hz = 0.5 * WB_TRAY_TOP;
    let outer = wb_extrude(wb_rrect(p.xy, WB_TRAY_H, 9.0), p.z - hz, hz, 1.6);
    // Cavity above the foam, with rounded corner pads that carry the magnets.
    let cav = wb_extrude(wb_rrect(p.xy, WB_TRAY_H - vec2<f32>(WB_INNER), 16.0), p.z - (WB_FOAM_TOP + 10.0), 10.0, 0.8);
    var tray = max(outer, -cav);
    // The slot or socket hole of the cell under p (holes don't cross cells).
    let i = wb_cell_i(p.x);
    let j = wb_cell_j(p.y);
    let b0 = wb_bit(i, j);
    let hole = min(wb_hole(p, b0), min(wb_hole(p, wb_bit(i + 1, j)), wb_hole(p, wb_bit(max(i - 1, 0), j))));
    tray = max(tray, -hole);
    // The channels of the driver and the extension bar.
    let ch1 = max(length(vec2<f32>(p.y - WB_DRV_V, p.z - WB_DRV_W)) - 6.9, max(-73.5 - p.x, p.x - 71.5));
    let ch2 = max(length(vec2<f32>(p.y - WB_EXT_V, p.z - WB_EXT_W)) - 4.9, max(-71.5 - p.x, p.x - 59.5));
    tray = max(tray, -min(ch1, ch2));
    o.d = tray;
    o.part = 0u;
    // Bits of this column and both neighbours (each leans over the next cell towards −u).
    var db = wb_bit_sdf(p, b0);
    db = min(db, wb_bit_sdf(p, wb_bit(i + 1, j)));
    if i > 0 { db = min(db, wb_bit_sdf(p, wb_bit(i - 1, j))); }
    if db < o.d {
        o.d = db;
        o.part = 1u;
    }
    let dd = wb_drv_sdf(p);
    if dd < o.d {
        o.d = dd;
        o.part = 2u;
    }
    let de = wb_ext_sdf(p);
    if de < o.d {
        o.d = de;
        o.part = 3u;
    }
    return o;
}

fn wb_kit_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    let o = wb_to_kit(ro);
    let d = wb_dir_to_kit(rd);
    let r = wb_slab(o, d, vec3<f32>(-WB_TRAY_H - vec2<f32>(0.5), 0.0), vec3<f32>(WB_TRAY_H + vec2<f32>(0.5), WB_KIT_TOP));
    if r.x > r.y || r.x > tmax { return h; }
    var t = r.x;
    let tend = min(r.y, tmax);
    for (var i = 0; i < 360; i++) {
        let q = o + d * t;
        let m = wb_kit_map(q);
        if m.d < 0.0005 + 0.00005 * t {
            h.t = t;
            h.mat = WB_M_KIT + m.part;
            let e = vec2<f32>(0.006, 0.0);
            let nl = normalize(vec3<f32>(
                wb_kit_map(q + e.xyy).d - wb_kit_map(q - e.xyy).d,
                wb_kit_map(q + e.yxy).d - wb_kit_map(q - e.yxy).d,
                wb_kit_map(q + e.yyx).d - wb_kit_map(q - e.yyx).d));
            h.n = wb_dir_from_kit(nl);
            return h;
        }
        // The field only looks at the bits of nearby cells: never step further than about a cell between them.
        var step = m.d;
        if q.z < WB_KIT_TOP && q.z > WB_SLOT_BOTTOM - 0.5 && abs(q.x) < WB_TRAY_H.x - WB_INNER { step = min(step, 2.5); }
        t += step;
        if t > tend { break; }
    }
    return h;
}

// The bit (or socket) whose surface is at q.
fn wb_bit_at(q: vec3<f32>) -> WbBit {
    let i = wb_cell_i(q.x);
    let j = wb_cell_j(q.y);
    var b = wb_bit(i, j);
    var best = wb_bit_sdf(q, b);
    let b1 = wb_bit(i + 1, j);
    let d1 = wb_bit_sdf(q, b1);
    if d1 < best { b = b1; best = d1; }
    if i > 0 {
        let b2 = wb_bit(i - 1, j);
        if wb_bit_sdf(q, b2) < best { b = b2; }
    }
    return b;
}

// Grime: a 0–1 mask of darker, rougher spots (oxidation, oily fingerprints).
fn wb_grime(q: vec3<f32>, scale: f32) -> f32 {
    return smoothstep(0.55, 0.8, fbm(q.xy * scale + q.z * 0.7 * scale));
}

fn wb_kit_surface(p: vec3<f32>, n: vec3<f32>, part: u32) -> Surf {
    var s: Surf;
    let q = wb_to_kit(p);
    let nl = wb_dir_to_kit(n);
    let fp = wb_footprint(p, n);
    let detail = 1.0 - smoothstep(0.05, 0.3, fp);
    s.n = n;
    s.cavity = 1.0;
    if part == 1u {
        let b = wb_bit_at(q);
        s.metal = 1.0;
        let grime = 0.6 * wb_grime(q, 4.0) * detail;
        if b.kind == 1 {
            // Socket: polished chrome, a knurled grip band, two machined rings, dark inside the hex.
            let qq = q - b.base;
            let ang = atan2(qq.y, qq.x);
            let band = step(1.5, qq.z) * step(qq.z, 6.0);
            let knurl = 0.5 + 0.5 * cos(ang * 40.0);
            s.albedo = vec3<f32>(0.68, 0.67, 0.64) * (1.0 - 0.15 * band * knurl) * (1.0 - 0.3 * grime);
            s.rough = 0.1 + 0.25 * band + 0.15 * grime;
            if band > 0.5 && detail > 0.0 {
                let tang = wb_dir_from_kit(vec3<f32>(-sin(ang), cos(ang), 0.0));
                s.n = normalize(n + tang * 0.35 * sin(ang * 40.0) * detail);
            }
            s.cavity = 1.0 - 0.4 * (wb_line(qq.z - 7.0, 0.12, fp) + wb_line(qq.z - 13.0, 0.12, fp));
            if qq.z < 15.9 && length(qq.xy) < b.rs * 0.75 {
                s.cavity = 0.3;
                s.rough = 0.35;
            }
            return s;
        }
        let l = wb_bit_local(q, b.base);
        let tipm = smoothstep(WB_BIT_L - 6.5, WB_BIT_L - 5.0, l.z);
        let shade = hash21(vec2<i32>(i32(b.base.x), i32(b.base.y)));
        // S2 steel: a darker satin shank, a ground and polished working end; oxidised spots and fingerprints.
        let shank = vec3<f32>(0.30, 0.295, 0.285) * (0.8 + 0.35 * shade);
        s.albedo = mix(shank, vec3<f32>(0.68, 0.67, 0.64), tipm) * (1.0 - 0.45 * grime * (1.0 - tipm));
        s.rough = mix(0.42, 0.16, tipm) + 0.15 * grime;
        // Grinding lines along the hex faces.
        s.rough += 0.06 * (vnoise(vec2<f32>(l.z * 0.5, atan2(l.y, l.x) * 25.0)) - 0.5) * detail;
        // The detent groove is a darker ring; the end face of the tip is bright.
        s.cavity = 1.0 - 0.5 * wb_line(l.z - 7.5, 0.4, fp);
        return s;
    }
    if part == 2u || part == 3u {
        let axis_v = select(WB_EXT_V, WB_DRV_V, part == 2u);
        let axis_w = select(WB_EXT_W, WB_DRV_W, part == 2u);
        let rho = q.yz - vec2<f32>(axis_v, axis_w);
        let ang = atan2(rho.y, rho.x);
        let axis = wb_dir_from_kit(vec3<f32>(1.0, 0.0, 0.0));
        let tang = wb_dir_from_kit(normalize(vec3<f32>(0.0, -sin(ang), cos(ang))));
        let grime = wb_grime(q, 0.6) * detail;
        // Defaults: soft-touch black anodised aluminium.
        s.albedo = vec3<f32>(0.026, 0.026, 0.027) * (0.9 + 0.25 * fbm(q.xy * 0.9));
        s.rough = 0.5 + 0.15 * grime;
        s.metal = 0.0;
        if part == 2u {
            if q.x < -62.0 {
                // The bit in the holder: steel, Phillips end.
                s.albedo = vec3<f32>(0.62, 0.61, 0.58);
                s.rough = 0.2;
                s.metal = 1.0;
            } else if q.x < -50.0 {
                // Magnetic bit holder: chrome, with the hex bore's rim.
                s.albedo = vec3<f32>(0.66, 0.65, 0.62) * (1.0 - 0.3 * grime);
                s.rough = 0.14 + 0.15 * grime;
                s.metal = 1.0;
                s.cavity = 1.0 - 0.5 * wb_line(q.x + 61.6, 0.2, fp);
            } else if q.x < -36.0 {
                s.rough = 0.42;
            } else if q.x < 20.0 {
                // Diamond knurl as a normal map; the peaks are worn bright, dust sits in the valleys.
                let r = 6.0;
                let a = ang * r;
                let k1 = fract((q.x + a) / 1.0) - 0.5;
                let k2 = fract((q.x - a) / 1.0) - 0.5;
                let peak = (1.0 - 2.0 * abs(k1)) * (1.0 - 2.0 * abs(k2));
                let g = vec2<f32>(sign(k1) + sign(k2), sign(k1) - sign(k2)) * 0.4 * detail;
                s.n = normalize(n - axis * g.x * (1.0 - peak) - tang * g.y * (1.0 - peak));
                let wear = smoothstep(0.75, 0.95, peak) * (0.5 + 0.5 * vnoise(q.xy * 0.4));
                s.albedo = vec3<f32>(0.035, 0.035, 0.037) + vec3<f32>(0.1) * wear;
                let dust = smoothstep(0.25, 0.0, peak) * smoothstep(0.5, 0.75, fbm(q.xy * 0.5)) * detail;
                s.albedo += vec3<f32>(0.06) * dust;
                s.rough = 0.45 - 0.2 * wear + 0.3 * dust;
                s.metal = 0.3 * wear;
                s.cavity = mix(1.0, 0.55 + 0.45 * peak, detail);
            } else if q.x < 50.0 {
                // Smooth black grip, fingerprints.
                s.rough = 0.45 + 0.2 * smoothstep(0.45, 0.7, fbm(q.xy * 0.35 + vec2<f32>(ang, 0.0)));
                s.cavity = 1.0 - 0.6 * wb_line(q.x - 21.0, 0.25, fp);
            } else {
                // Blue anodised swivel cap: fine lathe marks, two grooves, a brushed end face.
                s.albedo = vec3<f32>(0.03, 0.17, 0.62) * (0.92 + 0.12 * vnoise(vec2<f32>(q.x * 0.5, ang * 2.0)));
                s.rough = 0.28 + 0.06 * sin(q.x * 40.0) * detail + 0.1 * grime;
                s.metal = 1.0;
                s.cavity = 1.0 - 0.5 * (wb_line(q.x - 55.5, 0.4, fp) + wb_line(q.x - 61.0, 0.4, fp));
                if abs(nl.x) > 0.8 {
                    let rr = length(rho);
                    s.rough = 0.22 + 0.08 * sin(rr * 30.0) * detail;
                    s.albedo = vec3<f32>(0.04, 0.2, 0.66);
                }
            }
        } else {
            if q.x < -60.0 || q.x > 44.0 {
                // Chrome tip and socket end.
                s.albedo = vec3<f32>(0.66, 0.65, 0.62) * (1.0 - 0.3 * grime);
                s.rough = 0.13 + 0.15 * grime;
                s.metal = 1.0;
                s.cavity = 1.0 - 0.5 * wb_line(q.x - 47.0, 0.25, fp);
                if q.x > 57.5 && length(rho) < 2.6 { s.cavity = 0.3; }
            } else if q.x > 31.5 {
                // Straight-knurled collar.
                let rib = sin(ang * 24.0);
                s.n = normalize(n + tang * 0.45 * cos(ang * 24.0) * detail);
                s.rough = 0.4;
                s.cavity = mix(1.0, 0.7 + 0.3 * rib * rib, detail);
            }
        }
        return s;
    }
    // Tray and foam.
    let inner = wb_rrect(q.xy, WB_TRAY_H - vec2<f32>(WB_INNER), 16.0);
    if inner < -0.2 && q.z < WB_FOAM_TOP + 0.05 {
        // Closed-cell EVA foam: pits and fine cells; dust, crumbs and lint on top.
        let pits = vnoise(q.xy * 2.6 + q.z * 1.7);
        let pore = smoothstep(0.6, 0.85, vnoise(q.xy * 7.0 + vec2<f32>(q.z * 3.1, 0.0)));
        let bp = wb_bump(q.xy + q.z * 0.7, 3.0, 0.25 * detail);
        s.n = normalize(n + wb_dir_from_kit(vec3<f32>(bp, 0.0)) * select(0.0, 1.0, abs(nl.z) > 0.5));
        s.rough = 0.92;
        s.cavity = 1.0 - 0.45 * pore * detail;
        if q.z < WB_BLUE_TOP {
            s.albedo = vec3<f32>(0.016, 0.085, 0.56) * (0.85 + 0.3 * pits);
        } else {
            s.albedo = vec3<f32>(0.05, 0.05, 0.052) * (0.8 + 0.4 * pits);
            if nl.z > 0.9 {
                // Size labels printed under each slot, grey and half worn.
                let j = wb_cell_j(q.y);
                let i = wb_cell_i(q.x);
                let b = wb_bit(i, j);
                if b.kind == 0 && i < WB_NU {
                    let lc = vec2<f32>(wb_col_u(i) + 1.0, WB_V0 + f32(j) * WB_PV - 4.6);
                    let ink = wb_digits(q.xy - lc, b.label, 2.2) * (1.0 - smoothstep(0.15, 0.4, fp));
                    s.albedo = mix(s.albedo, vec3<f32>(0.16, 0.16, 0.155) * (0.7 + 0.5 * vnoise(q.xy * 3.0)), 0.8 * ink);
                }
                let crumbs = wb_dust(q.xy, 1.2, 0.03, fp, 29) + wb_lint(q.xy, fp);
                s.albedo = mix(s.albedo, vec3<f32>(0.35, 0.34, 0.32), 0.6 * min(crumbs, 1.0) * detail);
                // Greyish dust haze, heavier towards the rim.
                let haze = smoothstep(0.5, 0.8, fbm(q.xy * 0.08)) * (0.4 + 0.6 * exp(inner / 8.0));
                s.albedo += vec3<f32>(0.02) * haze;
            }
        }
        return s;
    }
    // Black ABS tray with nickel magnets in the corner pads.
    let c = abs(q.xy) - (WB_TRAY_H - vec2<f32>(6.5));
    if length(c) < 2.45 && q.z > WB_TRAY_TOP - 0.2 {
        s.albedo = vec3<f32>(0.6, 0.58, 0.54) * (0.85 + 0.2 * vnoise(q.xy * 3.0));
        s.rough = 0.22;
        s.metal = 1.0;
        return s;
    }
    let smudge = fbm(q.xy * 0.08 + q.z * 0.05);
    s.albedo = vec3<f32>(0.02, 0.02, 0.021) * (0.85 + 0.35 * smudge);
    s.rough = 0.38 + 0.2 * smudge;
    s.n = normalize(n + wb_dir_from_kit(vec3<f32>(wb_bump(q.xy + q.z, 2.2, 0.04 * detail), 0.0)));
    let speck = wb_dust(q.xy + q.z, 1.0, 0.02, fp, 5);
    s.albedo = mix(s.albedo, vec3<f32>(0.4), 0.6 * speck * detail);
    return s;
}

// ---- clutter (IMPROVEMENT.md R7) ---------------------------------------------------------------------------
// A white cable trunking along the wall at desk height with a double socket above it, a roll of masking tape at
// the front left (out of focus at the frame's edge) and a pencil at the front right.
// scene_params[6].x = 0 removes them all.

fn wb_clutter() -> bool { return scene_params[6].x > 0.5; }

// The wall (world y).
fn wb_wall_world_y() -> f32 { return print_center().y + wb_wall_y(); }

const WB_TRUNK_D: f32 = 18.0;
const WB_TRUNK_TOP: f32 = 37.0;

// Masking tape: a roll 74 mm across and 19 mm tall on a cardboard core (inner radius 27.5 mm, tape from 30.5 mm).
const WB_TAPE_RO: f32 = 37.0;
const WB_TAPE_RT: f32 = 30.5;
const WB_TAPE_RI: f32 = 27.5;
const WB_TAPE_H: f32 = 19.0;

fn wb_tape_center() -> vec2<f32> {
    let c = print_center().xy;
    let h = wb_half();
    return vec2<f32>(c.x - h.x - 38.0, c.y - h.y - 40.0);
}

fn wb_tape_sdf(q: vec3<f32>) -> f32 {
    let rl = length(q.xy);
    let w = vec2<f32>(abs(rl - 0.5 * (WB_TAPE_RO + WB_TAPE_RI)) - 0.5 * (WB_TAPE_RO - WB_TAPE_RI) + 0.6, abs(q.z - 0.5 * WB_TAPE_H) - 0.5 * WB_TAPE_H + 0.6);
    return min(max(w.x, w.y), 0.0) + length(max(w, vec2<f32>(0.0))) - 0.6;
}

fn wb_tape_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    let o = ro - vec3<f32>(wb_tape_center(), 0.0);
    let r = wb_slab(o, rd, vec3<f32>(-WB_TAPE_RO - 0.5, -WB_TAPE_RO - 0.5, 0.0), vec3<f32>(WB_TAPE_RO + 0.5, WB_TAPE_RO + 0.5, WB_TAPE_H + 0.5));
    if r.x > r.y || r.x > tmax { return h; }
    var t = r.x;
    let tend = min(r.y, tmax);
    for (var i = 0; i < 96; i++) {
        let q = o + rd * t;
        let d = wb_tape_sdf(q);
        if d < 0.0005 + 0.00005 * t {
            let e = vec2<f32>(0.006, 0.0);
            h.t = t;
            h.mat = WB_M_TAPE;
            h.n = normalize(vec3<f32>(
                wb_tape_sdf(q + e.xyy) - wb_tape_sdf(q - e.xyy),
                wb_tape_sdf(q + e.yxy) - wb_tape_sdf(q - e.yxy),
                wb_tape_sdf(q + e.yyx) - wb_tape_sdf(q - e.yyx)));
            return h;
        }
        t += d;
        if t > tend { break; }
    }
    return h;
}

fn wb_tape_surface(p: vec3<f32>, n: vec3<f32>) -> Surf {
    var s: Surf;
    let q = p - vec3<f32>(wb_tape_center(), 0.0);
    let rl = length(q.xy);
    let fp = wb_footprint(p, n);
    s.cavity = 1.0;
    s.n = n;
    if rl < WB_TAPE_RT - 0.3 {
        // Cardboard core: brown, fibrous, with a spiral seam.
        s.albedo = rgb8(176.0, 138.0, 98.0) * (0.9 + 0.2 * fbm(vec2<f32>(atan2(q.y, q.x) * 30.0, q.z * 2.0)));
        s.rough = 0.9;
        return s;
    }
    // Crepe paper tape: cream, with fine crinkles across the roll; its side shows the wound layers.
    s.albedo = rgb8(232.0, 220.0, 186.0);
    s.rough = 0.75;
    if abs(n.z) > 0.6 {
        let layers = 0.5 + 0.5 * sin(rl * 2.0 * PI / 0.12);
        s.albedo *= mix(0.93 + 0.07 * layers, 0.965, smoothstep(0.05, 0.12, fp)) * (0.97 + 0.05 * fbm(q.xy * 0.4));
        // A little dust on the top face.
        s.albedo = mix(s.albedo, vec3<f32>(0.4, 0.39, 0.36), 0.6 * wb_dust(q.xy, 1.4, 0.04, fp, 31));
    } else {
        let ang = atan2(q.y, q.x) * WB_TAPE_RO;
        s.n = normalize(n + vec3<f32>(0.0, 0.0, 0.08 * (vnoise(vec2<f32>(ang * 0.6, q.z * 3.0)) - 0.5)));
        s.albedo *= 0.96 + 0.06 * fbm(vec2<f32>(ang * 0.2, q.z * 0.5));
    }
    return s;
}

// Pencil: yellow hexagonal body, sharpened wood cone with a graphite tip, aluminium ferrule and a pink eraser.
// Local coordinates: u along the axis from the eraser end (0) to the tip (185 mm), (v, w) across, w up.
const WB_PEN_A: f32 = 3.6;
const WB_PEN_L: f32 = 185.0;

fn wb_pencil_frame() -> vec4<f32> {
    let c = print_center().xy;
    let h = wb_half();
    let a = 0.25;
    // Origin (eraser end) and direction of the axis: lying in front of the print, tip towards the back right.
    return vec4<f32>(c.x + h.x - 25.0, c.y - h.y - 32.0, cos(a), sin(a));
}

fn wb_to_pencil(p: vec3<f32>) -> vec3<f32> {
    let f = wb_pencil_frame();
    let d = p.xy - f.xy;
    return vec3<f32>(dot(d, f.zw), dot(d, vec2<f32>(-f.w, f.z)), p.z - WB_PEN_A);
}

fn wb_pencil_sdf(q: vec3<f32>) -> f32 {
    let x = q.yz;
    let rr = length(x);
    // Eraser and ferrule.
    var d = max(rr - 3.35, max(-q.x + 0.4, q.x - 8.0)) - 0.4;
    d = min(d, max(rr - 3.75, max(8.0 - q.x, q.x - 17.0)));
    // Hexagonal body, slightly rounded corners.
    d = min(d, max(wb_hex2(x, WB_PEN_A - 0.15) - 0.15, max(17.0 - q.x, q.x - 167.0)));
    // Sharpened cone.
    let tcone = clamp((q.x - 167.0) / 18.0, 0.0, 1.0);
    let rc = mix(WB_PEN_A, 0.25, tcone);
    d = min(d, max((rr - rc) * 0.98, max(167.0 - q.x, q.x - WB_PEN_L)));
    return d;
}

fn wb_pencil_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    let f = wb_pencil_frame();
    let o = wb_to_pencil(ro);
    let dir = vec3<f32>(dot(rd.xy, f.zw), dot(rd.xy, vec2<f32>(-f.w, f.z)), rd.z);
    let r = wb_slab(o, dir, vec3<f32>(-0.5, -4.5, -WB_PEN_A - 0.5), vec3<f32>(WB_PEN_L + 0.5, 4.5, 4.5));
    if r.x > r.y || r.x > tmax { return h; }
    var t = r.x;
    let tend = min(r.y, tmax);
    for (var i = 0; i < 96; i++) {
        let q = o + dir * t;
        let d = wb_pencil_sdf(q);
        if d < 0.0005 + 0.00005 * t {
            let e = vec2<f32>(0.006, 0.0);
            let g = vec3<f32>(
                wb_pencil_sdf(q + e.xyy) - wb_pencil_sdf(q - e.xyy),
                wb_pencil_sdf(q + e.yxy) - wb_pencil_sdf(q - e.yxy),
                wb_pencil_sdf(q + e.yyx) - wb_pencil_sdf(q - e.yyx));
            h.t = t;
            h.mat = WB_M_PENCIL;
            h.n = normalize(vec3<f32>(g.x * f.z - g.y * f.w, g.x * f.w + g.y * f.z, g.z));
            return h;
        }
        t += d;
        if t > tend { break; }
    }
    return h;
}

fn wb_pencil_surface(p: vec3<f32>, n: vec3<f32>) -> Surf {
    var s: Surf;
    let q = wb_to_pencil(p);
    s.n = n;
    s.cavity = 1.0;
    if q.x < 8.0 {
        s.albedo = rgb8(222.0, 128.0, 128.0) * (0.92 + 0.1 * vnoise(q.yz * 2.0 + q.x));
        s.rough = 0.85;
    } else if q.x < 17.0 {
        // Ferrule with two crimped rings.
        s.albedo = vec3<f32>(0.78, 0.76, 0.7);
        s.metal = 1.0;
        s.rough = 0.3;
        let ring = min(abs(q.x - 10.5), abs(q.x - 14.5));
        s.cavity = 1.0 - 0.4 * smoothstep(0.5, 0.0, ring);
    } else if q.x < 167.5 {
        // Lacquered yellow paint, scuffed a little; the maker's name in dark green foil.
        s.albedo = rgb8(242.0, 186.0, 24.0) * (0.96 + 0.06 * fbm(vec2<f32>(q.x * 0.2, q.y)));
        s.rough = 0.28 + 0.15 * smoothstep(0.6, 0.8, fbm(vec2<f32>(q.x * 0.5, q.y * 3.0)));
        let facing_up = n.z > 0.85;
        if facing_up && q.x > 40.0 && q.x < 78.0 && abs(q.y) < 1.1 {
            let g = step(0.45, vnoise(vec2<f32>(q.x * 2.2, q.y * 3.0)));
            s.albedo = mix(s.albedo, vec3<f32>(0.03, 0.12, 0.06), 0.8 * g);
        }
    } else if q.x < 182.0 {
        // Cedar, cut by the sharpener: fine rings across the cone.
        s.albedo = rgb8(214.0, 170.0, 122.0) * (0.9 + 0.15 * vnoise(vec2<f32>(q.x * 4.0, atan2(q.z, q.y) * 3.0)));
        s.rough = 0.8;
    } else {
        s.albedo = vec3<f32>(0.05, 0.05, 0.055);
        s.rough = 0.4;
        s.metal = 0.35;
    }
    return s;
}

// Double wall socket (German Schuko frame, 151 × 80 mm) on the wall above the trunking. Local coordinates: x along
// the wall, z up from the socket's centre, d out of the wall.
const WB_SOCK_Z: f32 = 120.0;

fn wb_socket_sdf(q: vec3<f32>) -> f32 {
    // The frame: a rounded slab 9 mm proud of the wall.
    var d = wb_extrude(wb_rrect(q.xz, vec2<f32>(75.5, 40.0), 8.0), q.y - 4.5, 4.5, 2.0);
    for (var k = 0; k < 2; k++) {
        let c = vec2<f32>(select(-35.5, 35.5, k == 1), 0.0);
        let l = q.xz - c;
        // The round recess, 17.5 mm deep in the insert, and its two pin holes.
        d = max(d, -max(length(l) - 19.5, 9.5 - q.y - 6.0));
        d = max(d, -max(length(l - vec2<f32>(9.75, 0.0)) - 2.4, 9.5 - q.y - 14.0));
        d = max(d, -max(length(l + vec2<f32>(9.75, 0.0)) - 2.4, 9.5 - q.y - 14.0));
    }
    return d;
}

fn wb_socket_origin() -> vec3<f32> {
    let c = print_center().xy;
    let h = wb_half();
    return vec3<f32>(c.x + 0.25 * h.x + 40.0, wb_wall_world_y(), WB_SOCK_Z);
}

fn wb_socket_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    let so = wb_socket_origin();
    // Local: x along the wall, y out of the wall (−world y), z up.
    let o = vec3<f32>(ro.x - so.x, so.y - ro.y, ro.z - so.z);
    let dir = vec3<f32>(rd.x, -rd.y, rd.z);
    let r = wb_slab(o, dir, vec3<f32>(-76.0, 0.0, -40.5), vec3<f32>(76.0, 9.5, 40.5));
    if r.x > r.y || r.x > tmax { return h; }
    var t = r.x;
    let tend = min(r.y, tmax);
    for (var i = 0; i < 96; i++) {
        let q = o + dir * t;
        let d = wb_socket_sdf(q.xyz);
        if d < 0.0005 + 0.00005 * t {
            let e = vec2<f32>(0.006, 0.0);
            let g = vec3<f32>(
                wb_socket_sdf(q + e.xyy) - wb_socket_sdf(q - e.xyy),
                wb_socket_sdf(q + e.yxy) - wb_socket_sdf(q - e.yxy),
                wb_socket_sdf(q + e.yyx) - wb_socket_sdf(q - e.yyx));
            h.t = t;
            h.mat = WB_M_SOCKET;
            h.n = normalize(vec3<f32>(g.x, -g.y, g.z));
            return h;
        }
        t += d;
        if t > tend { break; }
    }
    return h;
}

fn wb_trunk_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    let wy = wb_wall_world_y();
    let c = print_center().xy;
    return ray_box(ro, rd, vec3<f32>(c.x - 2000.0, wy - WB_TRUNK_D, -WB_MAT_T), vec3<f32>(c.x + 2000.0, wy, WB_TRUNK_TOP), tmax, WB_M_TRUNK);
}

fn wb_clutter_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    if !wb_clutter() { return h; }
    h = closer(h, wb_tape_trace(ro, rd, tmax));
    h = closer(h, wb_pencil_trace(ro, rd, min(h.t, tmax)));
    h = closer(h, wb_trunk_trace(ro, rd, min(h.t, tmax)));
    h = closer(h, wb_socket_trace(ro, rd, min(h.t, tmax)));
    return h;
}

fn wb_white_plastic(p: vec3<f32>, n: vec3<f32>, yellowed: f32) -> Surf {
    var s: Surf;
    s.n = n;
    s.cavity = 1.0;
    s.albedo = mix(rgb8(236.0, 236.0, 230.0), rgb8(232.0, 226.0, 204.0), yellowed) * (0.97 + 0.05 * fbm(p.xz * 0.08 + p.xy * 0.05));
    s.rough = 0.38 + 0.1 * fbm(p.xz * 0.2);
    return s;
}

// ---- wear (IMPROVEMENT.md R8) -------------------------------------------------------------------------------
// scene_params[5]: mat warp (mm), lifted mat edges (mm), fingerprints and smudges on the mat, dust on the desk.

// The mat's height above flat at mat coordinates m: a slow warp of a few tenths of a millimetre and edges that
// curl up within a couple of centimetres. Only the shading normal follows it.
fn wb_mat_height(m: vec2<f32>) -> f32 {
    let w = scene_params[5];
    let warp = w.x * (vnoise(m * 0.018 + vec2<f32>(3.1, 7.7)) + 0.5 * vnoise(m * 0.041 + vec2<f32>(11.0, 2.0)) - 0.75);
    let de = min(min(m.x + WB_BAND, WB_GW + WB_BAND - m.x), min(m.y + WB_BAND, wb_gh() + WB_BAND - m.y));
    return warp + w.y * exp(-max(de, 0.0) / 14.0);
}

// Fingerprints and greasy smudges on the mat: a 0–1 mask (ridges fade to their mean once smaller than a pixel).
fn wb_smudge(m: vec2<f32>, fp: f32) -> f32 {
    let g = 55.0;
    let c0 = vec2<i32>(floor(m / g - 0.5));
    var best = 0.0;
    for (var k = 0; k < 4; k++) {
        let c = c0 + vec2<i32>(k & 1, k >> 1);
        if hash21(c + vec2<i32>(71, 13)) > 0.55 { continue; }
        let o = (vec2<f32>(c) + vec2<f32>(hash21(c + vec2<i32>(2, 9)), hash21(c + vec2<i32>(8, 3)))) * g;
        let a = hash21(c + vec2<i32>(4, 4)) * PI;
        let d = m - o;
        let uv = vec2<f32>(dot(d, vec2<f32>(cos(a), sin(a))), dot(d, vec2<f32>(-sin(a), cos(a))));
        // A print (7 × 10 mm) or, one time in three, a long wipe (30 × 6 mm).
        let wipe = hash21(c + vec2<i32>(6, 1)) < 0.33;
        let ax = select(vec2<f32>(7.0, 10.0), vec2<f32>(30.0, 6.0), wipe);
        let e = length(uv / ax);
        if e >= 1.0 { continue; }
        let lines = select(length(uv - vec2<f32>(0.0, -1.5)), uv.y, wipe);
        let ridge = mix(0.5 + 0.5 * sin(2.0 * PI * lines / 0.5 + 2.0 * vnoise(uv * 0.5)), 0.5, smoothstep(0.12, 0.35, fp));
        let skin = smoothstep(0.2, 0.6, vnoise(uv * 0.45 + vec2<f32>(f32(c.x), f32(c.y)) * 3.7));
        best = max(best, (1.0 - smoothstep(0.55, 1.0, e)) * skin * mix(0.4, 1.0, ridge));
    }
    return best * scene_params[5].z;
}

// ---- mat --------------------------------------------------------------------------------------------------------

// A centimetre number in a band: m relative to the band's centre line, numbers at every 10 mm.
fn wb_number(m: vec2<f32>, fp: f32) -> f32 {
    let k = round(m.x / 10.0);
    if k < 0.0 || k > WB_GW / 10.0 || fp > 1.2 { return 0.0; }
    let n = i32(k);
    let lx = m.x - k * 10.0;
    let nd = select(1, 2, n >= 10);
    var cov = 0.0;
    for (var di = 0; di < nd; di++) {
        var digit = n;
        if nd == 2 { digit = select(n % 10, n / 10, di == 0); }
        let cx = (f32(di) - 0.5 * f32(nd - 1)) * 2.95;
        let u = (lx - cx) / 4.7 + 0.5;
        let v = 0.5 - m.y / 6.3;
        if u > 0.0 && u < 1.0 && v > 0.0 && v < 1.0 {
            cov = max(cov, textureSampleLevel(scene_tex0, scene_samp, vec2<f32>((f32(digit) + u) / 10.0, v), 0.0).r);
        }
    }
    return cov * (1.0 - smoothstep(0.4, 1.2, fp));
}

// Ink coverage of the mat's print at mat coordinates m.
fn wb_ink(m: vec2<f32>, fp: f32) -> f32 {
    var ink = 0.0;
    let inside = m.x > -0.5 && m.x < WB_GW + 0.5 && m.y > -0.5 && m.y < wb_gh() + 0.5;
    if inside {
        // Fade the grid to its mean coverage once the footprint approaches the spacing.
        let far = smoothstep(1.2, 3.0, fp);
        // Solid 1 cm lines (the outer frame heavier).
        let g = m - 10.0 * round(m / 10.0);
        var lines = max(wb_line(g.x, 0.24, fp), wb_line(g.y, 0.24, fp));
        let frame = min(min(m.x, WB_GW - m.x), min(m.y, wb_gh() - m.y));
        lines = max(lines, wb_line(frame, 0.5, fp));
        // Dashed half-cm lines: a short cross at each cell centre, a dash across each cm line.
        let h = m - 5.0 - 10.0 * round((m - 5.0) / 10.0);
        let ax = abs(g.x);
        let ay = abs(g.y);
        let seg_x = max(wb_line(ax, 1.7, fp), wb_line(5.0 - ax, 1.0, fp));
        let seg_y = max(wb_line(ay, 1.7, fp), wb_line(5.0 - ay, 1.0, fp));
        let dashes = max(wb_line(h.y, 0.2, fp) * seg_x, wb_line(h.x, 0.2, fp) * seg_y);
        // Angle lines: 30°, 45° and 60° from the grid's corner, 45° from the opposite corner.
        var ang = 0.0;
        ang = max(ang, wb_line(m.x * 0.5 - m.y * 0.8660254, 0.38, fp));
        ang = max(ang, wb_line((m.x - m.y) * 0.70710678, 0.38, fp));
        ang = max(ang, wb_line(m.x * 0.8660254 - m.y * 0.5, 0.38, fp));
        ang = max(ang, wb_line((WB_GW - m.x - m.y) * 0.70710678, 0.38, fp));
        let near = max(max(lines, dashes), ang);
        ink = mix(near, 0.12, far);
    }
    // Number bands.
    if m.y < 0.0 && m.y > -WB_BAND {
        ink = max(ink, wb_number(vec2<f32>(m.x, m.y + 7.5), fp));
    } else if m.y > wb_gh() && m.y < wb_gh() + WB_BAND {
        ink = max(ink, wb_number(vec2<f32>(m.x, m.y - wb_gh() - 7.5), fp));
    }
    return ink;
}

// Knife cuts: short straight scores, most of them along the grid (people cut along the lines).
fn wb_cuts(m: vec2<f32>, fp: f32) -> f32 {
    var c = 0.0;
    let cell = vec2<i32>(floor(m / 40.0));
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let cc = cell + vec2<i32>(dx, dy);
            for (var k = 0; k < 3; k++) {
                let r0 = hash21(cc * 3 + vec2<i32>(k * 17, 5));
                if r0 > 0.55 { continue; }
                let r1 = hash21(cc * 5 + vec2<i32>(k * 13 + 1, 9));
                let r2 = hash21(cc * 7 + vec2<i32>(k * 11 + 2, 3));
                let r3 = hash21(cc * 11 + vec2<i32>(k * 7 + 3, 1));
                var a = (r1 - 0.5) * PI;
                if r2 < 0.6 { a = select(0.0, 0.5 * PI, r2 < 0.3) + (r1 - 0.5) * 0.04; }
                let dir = vec2<f32>(cos(a), sin(a));
                // On a grid line for the axis-aligned ones.
                var c0 = (vec2<f32>(cc) + vec2<f32>(r1, r3)) * 40.0;
                if r2 < 0.6 { c0 = round(c0 / 10.0) * 10.0 + vec2<f32>(r3 - 0.5) * 0.8; }
                let len = 8.0 + 40.0 * r3 * r3;
                let d = m - c0;
                let along = dot(d, dir);
                let across = dot(d, vec2<f32>(-dir.y, dir.x));
                let ends = clamp(0.5 + (0.5 * len - abs(along)) / max(fp, 0.05), 0.0, 1.0);
                c = max(c, wb_line(across, 0.05 + 0.04 * r1, fp) * ends * (0.4 + 0.6 * r0 / 0.55));
            }
        }
    }
    return c;
}

fn wb_mat_surface(p: vec3<f32>, n: vec3<f32>) -> Surf {
    var s: Surf;
    let m = wb_mat_coords(p.xy - print_center().xy);
    let fp = wb_footprint(p, n);
    let wear = scene_params[3];
    let base = scene_params[0];
    let inkc = scene_params[1];
    // PVC: faint mottling and a satin sheen that varies.
    let mott = fbm(m * 0.03);
    var col = base.rgb * (0.88 + 0.24 * mott);
    var rough = base.w + 0.1 * (fbm(m * 0.011 + vec2<f32>(7.0, 3.0)) - 0.5);
    // Scuffed patches: whitish smears of streaks along x (sliding things across the mat).
    // Patches of 2–5 cm; the streaks inside fade to their mean once they get smaller than a pixel.
    let scuff = smoothstep(0.6, 0.78, fbm(m * 0.03 + vec2<f32>(31.0, 17.0))) * wear.y;
    let streak = mix(vnoise(vec2<f32>(m.x * 0.12, m.y * 1.4)), 0.5, smoothstep(0.1, 0.5, fp));
    col += vec3<f32>(0.075) * scuff * (0.4 + streak);
    rough += 0.25 * scuff;
    // Ink, slightly worn.
    var ink = wb_ink(m, fp);
    ink *= 1.0 - wear.w * 0.25 * smoothstep(0.55, 0.9, vnoise(m * 1.7)) * (1.0 - smoothstep(0.5, 1.5, fp));
    col = mix(col, inkc.rgb * (0.95 + 0.05 * mott), ink);
    rough = mix(rough, inkc.w, ink);
    // Cuts: a pale, rough score with its own little bevel.
    let cut = wb_cuts(m, fp) * wear.x;
    col = mix(col, vec3<f32>(0.09, 0.09, 0.088), cut);
    rough = mix(rough, 0.85, cut);
    // Dust and specks.
    let dc = vec2<i32>(floor(m / 1.6));
    let dh = hash21(dc + vec2<i32>(101, 7));
    if dh > 1.0 - 0.012 * wear.z {
        let off = vec2<f32>(hash21(dc + vec2<i32>(3, 1)), hash21(dc + vec2<i32>(9, 4))) * 1.6;
        let r = 0.05 + 0.12 * hash21(dc + vec2<i32>(5, 5));
        let dd = length(m - (vec2<f32>(dc) * 1.6 + off));
        col = mix(col, vec3<f32>(0.55, 0.54, 0.5), 0.8 * clamp(0.5 + (r - dd) / fp, 0.0, 1.0));
    }
    // Fingerprints and smudges (R8): grease evens out the satin, so they read as glossier, hazier patches.
    let sm = wb_smudge(m, fp);
    rough = mix(rough, rough - 0.2, sm);
    col += vec3<f32>(0.006) * sm;
    // Surface: a very fine orange-peel from the calendering, on a mat that is slightly warped and curls up at its
    // edges (R8; the shading normal only: the print still rests on z = 0). m = origin − q, so ∇_q h = −∇_m h.
    let detail = 1.0 - smoothstep(0.05, 0.25, fp);
    let e = 0.5;
    let gh = vec2<f32>(wb_mat_height(m + vec2<f32>(e, 0.0)) - wb_mat_height(m - vec2<f32>(e, 0.0)),
                       wb_mat_height(m + vec2<f32>(0.0, e)) - wb_mat_height(m - vec2<f32>(0.0, e))) / (2.0 * e);
    s.n = normalize(n + vec3<f32>(wb_bump(m, 1.6, 0.04 * detail) + gh, 0.0));
    s.albedo = col;
    s.rough = clamp(rough, 0.2, 1.0);
    s.cavity = 1.0;
    return s;
}

// ---- scene interface --------------------------------------------------------------------------------------------

fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    let c = print_center().xy;
    let mo = wb_mat_origin();
    // Mat slab (axis aligned: the mat is turned by 180°).
    let mmin = vec3<f32>(c + mo - vec2<f32>(WB_GW + WB_BAND, wb_gh() + WB_BAND), -WB_MAT_T);
    let mmax = vec3<f32>(c + mo + vec2<f32>(WB_BAND), 0.0);
    let hm = ray_box(ro, rd, mmin, mmax, tmax, WB_M_MAT);
    if hm.t < BIG {
        h = hm;
        if hm.n.z < 0.5 { h.mat = WB_M_MAT_EDGE; }
    }
    // Desk below the mat, wall behind.
    let td = ray_plane_z(ro, rd, -WB_MAT_T, min(h.t, tmax));
    if td < h.t {
        h.t = td;
        h.n = vec3<f32>(0.0, 0.0, 1.0);
        h.mat = WB_M_DESK;
    }
    let wy = c.y + wb_wall_y();
    if rd.y > 0.0 && ro.y < wy {
        let tw = (wy - ro.y) / rd.y;
        if tw > 0.0 && tw < min(h.t, tmax) && ro.z + rd.z * tw > -WB_MAT_T {
            h.t = tw;
            h.n = vec3<f32>(0.0, -1.0, 0.0);
            h.mat = WB_M_WALL;
        }
    }
    h = closer(h, wb_lid_trace(ro, rd, min(h.t, tmax)));
    h = closer(h, wb_kit_trace(ro, rd, min(h.t, tmax)));
    h = closer(h, wb_clutter_trace(ro, rd, min(h.t, tmax)));
    return h;
}

fn scene_surface(p: vec3<f32>, n: vec3<f32>, m: u32) -> Surf {
    var s: Surf;
    s.n = n;
    s.cavity = 1.0;
    s.rough = 0.9;
    switch m {
        case WB_M_MAT: { return wb_mat_surface(p, n); }
        case WB_M_MAT_EDGE: {
            s.albedo = scene_params[0].rgb * 1.3;
            s.rough = 0.7;
        }
        case WB_M_DESK: {
            // White melamine desk top.
            s.albedo = rgb8(214.0, 212.0, 206.0) * (0.96 + 0.06 * fbm(p.xy * 0.02));
            s.rough = 0.45;
            // Dust (R8): a faint haze, dark crumbs and hairs, more of it along the wall.
            let dd = scene_params[5].w;
            let fp = wb_footprint(p, n);
            let haze = dd * smoothstep(0.35, 0.75, fbm(p.xy * 0.03 + vec2<f32>(9.0, 4.0)));
            s.rough = mix(s.rough, 0.8, 0.5 * haze);
            s.albedo *= 1.0 - 0.04 * haze;
            let crumbs = wb_dust(p.xy, 2.0, 0.05 * dd, fp, 23) + wb_lint(p.xy * 0.8, fp) * dd;
            s.albedo = mix(s.albedo, vec3<f32>(0.18, 0.16, 0.14), 0.7 * min(crumbs, 1.0));
        }
        case WB_M_WALL: {
            // Matte paint with a roller's orange peel.
            let w = scene_params[2];
            s.albedo = w.rgb * (0.97 + 0.05 * fbm(p.xz * 0.05));
            // A slight gradient across the wall (R7): paint and light are never even. Darker up high and to the left.
            let wx = p.x - print_center().x;
            s.albedo *= (0.93 + 0.09 * smoothstep(-500.0, 500.0, wx)) * (1.02 - 0.07 * smoothstep(0.0, 450.0, p.z));
            s.rough = w.w;
            s.n = normalize(n + vec3<f32>(wb_bump(p.xz, 0.8, 0.05).x, 0.0, wb_bump(p.xz, 0.8, 0.05).y));
        }
        case WB_M_TAPE: { return wb_tape_surface(p, n); }
        case WB_M_PENCIL: { return wb_pencil_surface(p, n); }
        case WB_M_SOCKET: {
            s = wb_white_plastic(p, n, 0.15);
            s.rough = 0.3;
            // The recesses are a touch darker inside (shade and grime).
            let depth = wb_wall_world_y() - p.y;
            s.cavity = mix(0.7, 1.0, smoothstep(2.0, 8.5, depth));
            // The earth clips: two metal tongues at the top and bottom of each recess.
            let so = wb_socket_origin();
            let lx = abs(abs(p.x - so.x) - 35.5);
            let lz = abs(p.z - so.z);
            if depth < 9.0 && lx < 3.5 && lz > 15.5 && lz < 19.6 {
                s.albedo = vec3<f32>(0.72, 0.7, 0.66);
                s.metal = 1.0;
                s.rough = 0.35;
            }
        }
        case WB_M_TRUNK: {
            s = wb_white_plastic(p, n, 0.35);
            // The trunking's lid seam, 4 mm below the top, and dust on its top.
            if abs(n.y) > 0.7 {
                s.cavity = 1.0 - 0.5 * wb_line(p.z - (WB_TRUNK_TOP - 4.0), 0.25, wb_footprint(p, n));
            }
            if n.z > 0.7 {
                s.albedo = mix(s.albedo, vec3<f32>(0.5, 0.48, 0.44), 0.25 * smoothstep(0.3, 0.7, fbm(p.xy * 0.05)));
                s.rough = 0.7;
            }
        }
        case WB_M_LID: { return wb_lid_surface(p, n); }
        case WB_M_KIT, 21u, 22u, 23u: { return wb_kit_surface(p, n, m - WB_M_KIT); }
        default: { s.albedo = vec3<f32>(0.5); }
    }
    return s;
}

fn scene_background(rd: vec3<f32>) -> vec3<f32> {
    // Looking away from the wall: a dim room.
    return P.backdrop.xyz * (0.5 + 0.5 * max(rd.z, 0.0));
}
