// Book on a pillow (§8.2): an open book with typeset pages on a knitted pillow on an oak table.
// The print rests on the pages across the spine. Everything is a procedural height field around the print centre.

const M_PAGE: u32 = 2u;
const M_BLOCK: u32 = 3u;
const M_COVER: u32 = 4u;
const M_KNIT: u32 = 5u;
const M_PIPING: u32 = 6u;
const M_OAK: u32 = 7u;
const PAGE_W: f32 = 128.0;
const PAGE_H: f32 = 98.0;
const BLOCK_BOTTOM: f32 = -14.0;
const COVER_W: f32 = 132.0;
const COVER_H: f32 = 102.0;
const COVER_BOTTOM: f32 = -16.5;
const TABLE_Z: f32 = -60.0;
const PILLOW_X: f32 = 212.0;
const PILLOW_Y: f32 = 196.0;
const BOOK_HMAX: f32 = 0.5;

fn page_height(q: vec2<f32>) -> f32 {
    let ax = abs(q.x);
    let ay = abs(q.y);
    return -2.4 * exp(-ax / 7.0) - 1.8 * smoothstep(100.0, 128.0, ax) - 0.8 * smoothstep(86.0, 98.0, ay);
}

fn pillow_r(q: vec2<f32>) -> f32 {
    let a = pow(abs(q.x) / PILLOW_X, 4.0) + pow(abs(q.y) / PILLOW_Y, 4.0);
    return pow(a, 0.25);
}

fn book_field(q: vec2<f32>) -> vec2<f32> {
    let ax = abs(q.x);
    let ay = abs(q.y);
    if ax < PAGE_W && ay < PAGE_H {
        return vec2<f32>(page_height(q), f32(M_PAGE));
    }
    if ax < COVER_W && ay < COVER_H {
        return vec2<f32>(BLOCK_BOTTOM, f32(M_COVER));
    }
    let rr = pillow_r(q);
    if rr < 1.0 {
        var h = TABLE_Z + 70.0 * pow(max(1.0 - pow(rr, 2.2), 0.0), 0.8);
        let pip = 2.2 * exp(-pow((rr - 0.975) / 0.012, 2.0));
        h += pip;
        // Pressed down round the book.
        let d = length(max(vec2<f32>(ax - COVER_W, ay - COVER_H), vec2<f32>(0.0)));
        let pressed = COVER_BOTTOM + (h - COVER_BOTTOM) * smoothstep(0.0, 34.0, d);
        h = min(h, pressed);
        let m = select(M_KNIT, M_PIPING, pip > 0.6);
        return vec2<f32>(h, f32(m));
    }
    return vec2<f32>(TABLE_Z, f32(M_OAK));
}

fn book_normal(q: vec2<f32>) -> vec3<f32> {
    let e = 0.08;
    let hx = book_field(q + vec2<f32>(e, 0.0)).x - book_field(q - vec2<f32>(e, 0.0)).x;
    let hy = book_field(q + vec2<f32>(0.0, e)).x - book_field(q - vec2<f32>(0.0, e)).x;
    return normalize(vec3<f32>(-hx, -hy, 2.0 * e));
}

fn trace_book(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h: SHit;
    h.t = BIG;
    let c = P.center.xy;
    if rd.z >= 0.0 && ro.z > BOOK_HMAX { return h; }
    var t = 0.0;
    if ro.z > BOOK_HMAX { t = (BOOK_HMAX - ro.z) / rd.z; }
    var tprev = t;
    let lxy = length(rd.xy);
    for (var i = 0; i < 320; i++) {
        if t > tmax { return h; }
        let p = ro + rd * t;
        if p.z < TABLE_Z - 0.5 || (rd.z >= 0.0 && p.z > BOOK_HMAX) { break; }
        let f = book_field(p.xy - c);
        let gap = p.z - f.x;
        if gap < 0.0 {
            var lo = tprev;
            var hi = t;
            for (var k = 0; k < 14; k++) {
                let tm = 0.5 * (lo + hi);
                let pm = ro + rd * tm;
                if pm.z - book_field(pm.xy - c).x < 0.0 { hi = tm; } else { lo = tm; }
            }
            let ph = ro + rd * hi;
            let q = ph.xy - c;
            let fm = book_field(q);
            h.t = hi;
            h.n = book_normal(q);
            h.mat = u32(fm.y);
            // Steep faces of the page block and cover are their edges.
            if h.n.z < 0.5 && u32(fm.y) == M_COVER && ph.z > BLOCK_BOTTOM + 0.2 {
                h.mat = M_BLOCK;
            }
            if h.n.z < 0.5 && u32(fm.y) == M_PAGE && ph.z < -2.0 {
                h.mat = M_BLOCK;
            }
            return h;
        }
        tprev = t;
        t += max(gap / (abs(rd.z) + 2.5 * lxy), 0.04);
    }
    // Beyond the march: the oak table plane.
    if rd.z < 0.0 {
        let tt = (TABLE_Z - ro.z) / rd.z;
        if tt > 0.0 && tt < tmax {
            h.t = tt;
            h.n = vec3<f32>(0.0, 0.0, 1.0);
            h.mat = M_OAK;
        }
    }
    return h;
}

fn ink_coverage(q: vec2<f32>) -> f32 {
    let uv = vec2<f32>((q.x + PAGE_W) / (2.0 * PAGE_W), (PAGE_H - q.y) / (2.0 * PAGE_H));
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) { return 0.0; }
    return textureSampleLevel(scene_tex0, scene_samp, uv, 0.0).r;
}

fn knit(q: vec2<f32>, n: vec3<f32>) -> Surf {
    var s: Surf;
    // Stripes across the pillow, repeating every 190 mm.
    let sy = q.y - 190.0 * floor(q.y / 190.0);
    var c = rgb8(146.0, 158.0, 132.0);
    if sy < 34.0 { c = rgb8(164.0, 94.0, 70.0); } else if sy < 92.0 { c = rgb8(226.0, 214.0, 192.0); } else if sy < 114.0 {
        c = rgb8(200.0, 158.0, 86.0);
    } else if sy < 160.0 { c = rgb8(226.0, 214.0, 192.0); }
    // V-stitches: 5.2 × 4.2 mm cells, two slanted loops each.
    let cell = vec2<f32>(q.x / 5.2, q.y / 4.2);
    let ci = vec2<i32>(floor(cell));
    let f = fract(cell);
    let side = select(1.0, -1.0, f.x < 0.5);
    let lx = fract(f.x * 2.0) - 0.5;
    let ly = f.y - 0.5;
    let slant = lx - side * 0.35 * ly;
    let loop_h = 1.4 * (1.0 - min(abs(slant) * 2.2, 1.0)) * (1.0 - 0.6 * ly * ly * 4.0);
    let shade = 1.0 + 0.24 * (hash21(ci * vec2<i32>(2, 1) + vec2<i32>(select(0, 1, side < 0.0), 0)) - 0.5);
    let gx = -side * sign(slant) * 2.0;
    let gy = side * 0.35 * sign(slant) * 2.0;
    s.n = normalize(n + 0.35 * vec3<f32>(-gx, -gy * 0.5, 0.0) * (loop_h / 1.4));
    s.cavity = mix(0.62, 1.0, clamp(loop_h / 1.4, 0.0, 1.0));
    s.albedo = c * shade;
    s.rough = 0.95;
    return s;
}

fn oak(q: vec2<f32>, n: vec3<f32>) -> Surf {
    var s: Surf;
    let plank = floor(q.y / 145.0);
    let py = q.y - plank * 145.0;
    let shade = 1.0 + 0.28 * (hash11(i32(plank) + 31) - 0.5);
    let grain = fbm(vec2<f32>(q.x * 0.012 + plank * 7.3, py * 0.22 + 2.0 * fbm(vec2<f32>(q.x * 0.004, py * 0.02))));
    let rings = 0.5 + 0.5 * sin(py * 0.9 + 9.0 * grain);
    var c = rgb8(206.0, 170.0, 126.0) * shade * (0.86 + 0.16 * rings);
    let joint = 1.0 - 0.75 * (1.0 - smoothstep(0.0, 0.8, min(py, 145.0 - py)));
    c *= joint;
    s.albedo = c;
    s.rough = 0.55;
    s.n = n;
    s.cavity = 1.0;
    return s;
}

fn paper(q: vec2<f32>, n: vec3<f32>) -> Surf {
    var s: Surf;
    let cloud = fbm(q * 0.35);
    let fibre = vnoise(vec2<f32>(q.x * 0.6, q.y * 6.0));
    let f = 0.6 * cloud + 0.4 * fibre;
    var c = rgb8(243.0, 234.0, 214.0) * (0.94 + 0.08 * f);
    // Fanned sheet edges near the fore edge.
    let ax = abs(q.x);
    if ax > 116.0 {
        let lines = smoothstep(0.75, 1.0, fract(ax * 2.3 + vnoise(vec2<f32>(q.y * 0.05, ax)) * 3.0));
        c *= 1.0 - 0.12 * lines * smoothstep(116.0, 126.0, ax);
    }
    let ink = ink_coverage(q);
    c = mix(c, rgb8(34.0, 30.0, 28.0), 0.92 * ink);
    // Paper tooth.
    let e = 0.2;
    let gx = fbm((q + vec2<f32>(e, 0.0)) * 3.0) - fbm((q - vec2<f32>(e, 0.0)) * 3.0);
    let gy = fbm((q + vec2<f32>(0.0, e)) * 3.0) - fbm((q - vec2<f32>(0.0, e)) * 3.0);
    s.n = normalize(n - 0.035 * vec3<f32>(gx, gy, 0.0) / (2.0 * e) * 3.0);
    s.albedo = c;
    s.rough = 0.85 + 0.1 * ink;
    s.cavity = 1.0;
    return s;
}

// ---- scene interface ------------------------------------------------------------------------------------------

fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    return trace_book(ro, rd, tmax);
}

fn scene_surface(p: vec3<f32>, n: vec3<f32>, m: u32) -> Surf {
    var s: Surf;
    s.n = n;
    s.cavity = 1.0;
    s.rough = 0.9;
    let q = p.xy - P.center.xy;
    switch m {
        case M_PAGE: { return paper(q, n); }
        case M_BLOCK: {
            let sheet = hash11(i32(floor(p.z * 11.0)) + 7);
            s.albedo = rgb8(236.0, 226.0, 204.0) * (0.9 + 0.1 * sheet);
            s.rough = 0.9;
        }
        case M_COVER: {
            s.albedo = rgb8(82.0, 52.0, 36.0) * (0.92 + 0.12 * fbm(q * 0.8));
            s.rough = 0.5;
        }
        case M_KNIT: { return knit(q, n); }
        case M_PIPING: {
            let tw = 0.5 + 0.5 * sin(atan2(q.y, q.x) * 900.0 + p.z * 3.0);
            s.albedo = rgb8(150.0, 84.0, 62.0) * (0.8 + 0.25 * tw);
            s.rough = 0.95;
            s.cavity = 0.8 + 0.2 * tw;
        }
        case M_OAK: { return oak(q, n); }
        default: { s.albedo = vec3<f32>(0.5); }
    }
    return s;
}

fn scene_background(rd: vec3<f32>) -> vec3<f32> {
    // Rays that miss see the oak at 70%.
    return oak(vec2<f32>(rd.x, rd.y) * 600.0, vec3<f32>(0.0, 0.0, 1.0)).albedo * 0.7;
}
