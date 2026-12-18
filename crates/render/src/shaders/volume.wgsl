// Scene resources and the sparse brick volume: lookups, two-level DDA, sub-voxel wall surfaces.

@group(0) @binding(0) var<storage, read> grid: array<u32>;
@group(0) @binding(1) var<storage, read> records: array<u32>;   // 16 mask words + 16 prefix offsets per record
@group(0) @binding(2) var<storage, read> attrs0: array<u32>;
@group(0) @binding(3) var<storage, read> attrs1: array<u32>;
@group(0) @binding(4) var<storage, read> attrs2: array<u32>;
@group(0) @binding(5) var<storage, read> attrs3: array<u32>;
@group(0) @binding(6) var<storage, read> mips: array<u32>;
@group(0) @binding(7) var<storage, read> layers: array<vec4<f32>>; // z_top, height, time (0–1), 0
@group(0) @binding(8) var<storage, read> mats: array<vec4<f32>>;   // per filament: (linear rgb, roughness), (k rgb, surface)

@group(1) @binding(0) var<uniform> P: Params;

const EMPTY: u32 = 0xFFFFFFFFu;
// Brightness of an enclosed air pocket relative to the surrounding plastic (translucency march).
const AIR_POCKET: f32 = 0.93;

fn vr() -> f32 { return P.vol0.z; }
fn nl() -> i32 { return i32(P.vol1.z); }
fn z_top(l: i32) -> f32 { return layers[l].x; }
fn z_bot(l: i32) -> f32 { return layers[l].x - layers[l].y; }
fn cell_bot(l: i32) -> f32 {
    if l <= 0 { return z_bot(0); }
    return layers[l - 1].x;
}

// First layer whose top is ≥ z (may return nl()).
fn layer_at(z: f32) -> i32 {
    var lo = 0;
    var hi = nl();
    loop {
        if lo >= hi { break; }
        let mid = (lo + hi) / 2;
        if layers[mid].x < z { lo = mid + 1; } else { hi = mid; }
    }
    return lo;
}

// Layer containing z, walking from a nearby layer (cheap when the hint is close; falls back to the search).
fn layer_near(z: f32, hint: i32) -> i32 {
    var l = clamp(hint, 0, nl() - 1);
    for (var k = 0; k < 12; k++) {
        if z > layers[l].x {
            if l + 1 >= nl() { return nl(); }
            l += 1;
        } else if l > 0 && z <= layers[l - 1].x {
            l -= 1;
        } else {
            return l;
        }
    }
    return layer_at(z);
}

fn attr_at(i: u32) -> u32 {
    let chunk = P.vol1.w;
    let b = i / chunk;
    let o = i - b * chunk;
    switch b {
        case 0u: { return attrs0[o]; }
        case 1u: { return attrs1[o]; }
        case 2u: { return attrs2[o]; }
        default: { return attrs3[o]; }
    }
}

fn brick_index(ix: i32, iy: i32, iz: i32) -> u32 {
    return (u32(iz >> 3u) * P.vol2.y + u32(iy >> 3u)) * P.vol2.x + u32(ix >> 3u);
}

fn in_volume(ix: i32, iy: i32, iz: i32) -> bool {
    return ix >= 0 && iy >= 0 && iz >= 0 && ix < i32(P.vol1.x) && iy < i32(P.vol1.y) && iz < nl();
}

fn max_layer() -> i32 { return i32(P.frame.w); }

// Stored attribute at a voxel, or EMPTY. CORE bricks return a synthetic solid attribute. Hidden features and
// layers above the clip read as EMPTY.
fn voxel(ix: i32, iy: i32, iz: i32) -> u32 {
    if iz > max_layer() { return EMPTY; }
    let a = voxel_raw(ix, iy, iz);
    if a != EMPTY && ((P.setting.w >> ((a >> FEATURE_SHIFT) & 15u)) & 1u) != 0u { return EMPTY; }
    return a;
}

// The stored attribute regardless of hidden features and the layer clip (support scars look for supports the user
// has hidden).
fn voxel_raw(ix: i32, iy: i32, iz: i32) -> u32 {
    if !in_volume(ix, iy, iz) { return EMPTY; }
    let e = grid[brick_index(ix, iy, iz)];
    if e == 0u { return EMPTY; }
    if (e & BRICK_CORE) != 0u {
        return (e & 15u) | (5u << FEATURE_SHIFT) | (127u << EDGE_SHIFT);
    }
    let rec = (e - 1u) * 32u;
    let li = u32(ix & 7) + 8u * u32(iy & 7) + 64u * u32(iz & 7);
    let w = li >> 5u;
    let bit = li & 31u;
    let m = records[rec + w];
    if ((m >> bit) & 1u) == 0u { return EMPTY; }
    return attr_at(records[rec + 16u + w] + countOneBits(m & ((1u << bit) - 1u)));
}

fn is_solid(a: u32) -> bool { return a != EMPTY && (a & SHELL) == 0u; }

fn edge_of(a: u32) -> f32 {
    if a == EMPTY { return -EDGE_RANGE * vr(); }
    return (f32((a >> EDGE_SHIFT) & 127u) - 63.5) / 63.5 * EDGE_RANGE * vr();
}

struct Hit {
    t: f32,
    n: vec3<f32>,
    kind: u32,      // 0 miss, 1 print, 2 setting
    attr: u32,
    cell: vec3<i32>,
    mat: u32,       // setting material
    face: u32,      // print: 0 side, 1 top, 2 bottom
    lod: u32,
}

fn miss() -> Hit {
    var h: Hit;
    h.t = BIG;
    h.kind = 0u;
    h.attr = EMPTY;
    h.n = vec3<f32>(0.0, 0.0, 1.0);
    return h;
}

// 3 × 3 edge distances around a voxel in its layer (index = (dy+1)*3 + (dx+1)).
struct Edges { e: array<f32, 9> }

fn load_edges(ix: i32, iy: i32, iz: i32) -> Edges {
    var E: Edges;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            E.e[(dy + 1) * 3 + dx + 1] = edge_of(voxel(ix + dx, iy + dy, iz));
        }
    }
    return E;
}

// Bilinear edge distance and its gradient at local position (lx, ly) ∈ [0,1)² inside the centre voxel.
fn edge_eval(E: ptr<function, Edges>, l: vec2<f32>) -> vec3<f32> {
    let u = l - 0.5;
    let cx = select(0, -1, u.x < 0.0);
    let cy = select(0, -1, u.y < 0.0);
    let fx = u.x - f32(cx);
    let fy = u.y - f32(cy);
    let i00 = (cy + 1) * 3 + cx + 1;
    let e00 = (*E).e[i00];
    let e10 = (*E).e[i00 + 1];
    let e01 = (*E).e[i00 + 3];
    let e11 = (*E).e[i00 + 4];
    let v = mix(mix(e00, e10, fx), mix(e01, e11, fx), fy);
    let gx = mix(e10 - e00, e11 - e01, fy) / vr();
    let gy = mix(e01 - e00, e11 - e10, fx) / vr();
    return vec3<f32>(v, gx, gy);
}

fn bulge(u: f32, h: f32) -> f32 {
    let x = clamp(2.0 * u - 1.0, -1.0, 1.0);
    return 0.5 * h * (1.0 - sqrt(max(1.0 - x * x, 0.0)));
}

fn dbulge_dz(u: f32, h: f32) -> f32 {
    let x = clamp(2.0 * u - 1.0, -0.98, 0.98);
    // d/du of (h/2)(1 − √(1 − x²)) with dx/du = 2, then / h for d/dz.
    return x / sqrt(1.0 - x * x);
}

// Z-banding (IMPROVEMENT.md R5): each layer sits 0.02–0.05 mm off in XY at full strength, the amount drifting
// slowly with height. A lead-screw wobble (one turn per 4 mm) plus a per-layer jitter.
fn band_offset(iz: i32) -> vec2<f32> {
    let w = P.imp0.x;
    if w <= 0.0 { return vec2<f32>(0.0); }
    let l = clamp(iz, 0, nl() - 1);
    let z = layers[l].x;
    let amp = mix(0.02, 0.05, vnoise(vec2<f32>(z / 7.0, 3.7)));
    let ph = 2.0 * PI * z / 4.0;
    let j = vec2<f32>(hash11(l * 13 + 5), hash11(l * 13 + 6)) - 0.5;
    return w * amp * (0.7 * vec2<f32>(cos(ph), sin(ph)) + 0.8 * j);
}

// Signed distance (positive inside) at world p inside voxel (ix, iy, iz); `bo` shifts the layer in XY (banding).
fn wall_sdf(E: ptr<function, Edges>, p: vec3<f32>, ix: i32, iy: i32, iz: i32, close: bool, bo: vec2<f32>) -> vec4<f32> {
    let r = vr();
    let l = vec2<f32>((p.x - P.vol0.x) / r - f32(ix), (p.y - P.vol0.y) / r - f32(iy));
    let eg = edge_eval(E, clamp(l, vec2<f32>(0.0), vec2<f32>(0.9999)));
    let zb = z_bot(iz);
    let h = layers[iz].y;
    let u = (p.z - zb) / h;
    if u < 0.0 { return vec4<f32>(-1.0, eg.y, eg.z, 0.0); }
    // The field moved by bo: e(p − bo) ≈ e(p) − ∇e·bo.
    var s = eg.x - dot(eg.yz, bo);
    var gz = 0.0;
    if close {
        s -= bulge(u, h);
        gz = dbulge_dz(u, h);
    }
    return vec4<f32>(s, eg.y, eg.z, gz);
}

fn axis_normal(axis: u32, step: vec3<i32>) -> vec3<f32> {
    if axis == 0u { return vec3<f32>(-f32(step.x), 0.0, 0.0); }
    if axis == 1u { return vec3<f32>(0.0, -f32(step.y), 0.0); }
    return vec3<f32>(0.0, 0.0, -f32(step.z));
}

fn face_of(n: vec3<f32>) -> u32 {
    if n.z > 0.7 { return 1u; }
    if n.z < -0.7 { return 2u; }
    return 0u;
}

// Finds the surface inside one voxel between t0 and t1.
fn voxel_surface(ro: vec3<f32>, rd: vec3<f32>, t0: f32, t1: f32, c: vec3<i32>, a: u32, axis: u32, step: vec3<i32>, shadow: bool) -> Hit {
    var h = miss();
    let wall = (a & (WALL | SHELL)) != 0u;
    if !wall {
        if (a & SHELL) == 0u {
            h.t = t0;
            h.kind = 1u;
            h.attr = a;
            h.cell = c;
            h.n = axis_normal(axis, step);
            h.face = face_of(h.n);
        }
        return h;
    }
    let footprint = t0 * P.cam_up.w;
    let close = footprint < 0.5 * vr() && !shadow;
    var E = load_edges(c.x, c.y, c.z);
    let bo = band_offset(c.z);
    let s0 = wall_sdf(&E, ro + rd * t0, c.x, c.y, c.z, close, bo);
    if s0.x >= 0.0 {
        h.t = t0;
        h.kind = 1u;
        h.attr = a;
        h.cell = c;
        if axis == 2u {
            h.n = axis_normal(axis, step);
        } else {
            let g = vec3<f32>(-s0.y, -s0.z, s0.w);
            h.n = select(axis_normal(axis, step), normalize(g), length(g) > 1e-4);
        }
        h.face = select(0u, face_of(h.n), axis == 2u);
        return h;
    }
    let n = select(5, 9, close);
    var ta = t0;
    for (var i = 1; i <= n; i++) {
        let tb = mix(t0, t1, f32(i) / f32(n));
        let sb = wall_sdf(&E, ro + rd * tb, c.x, c.y, c.z, close, bo);
        if sb.x >= 0.0 {
            var lo = ta;
            var hi = tb;
            for (var k = 0; k < 10; k++) {
                let tm = 0.5 * (lo + hi);
                if wall_sdf(&E, ro + rd * tm, c.x, c.y, c.z, close, bo).x >= 0.0 { hi = tm; } else { lo = tm; }
            }
            let sh = wall_sdf(&E, ro + rd * hi, c.x, c.y, c.z, close, bo);
            let g = vec3<f32>(-sh.y, -sh.z, sh.w);
            h.t = hi;
            h.kind = 1u;
            h.attr = a;
            h.cell = c;
            h.n = select(axis_normal(axis, step), normalize(g), length(g) > 1e-4);
            h.face = 0u;
            return h;
        }
        ta = tb;
    }
    return h;
}

fn safe_inv(x: f32) -> f32 {
    if abs(x) < 1e-12 { return select(-1e12, 1e12, x >= 0.0); }
    return 1.0 / x;
}

// Two-level DDA through bricks and voxels. `lod` allows stopping at brick mips when a pixel covers a brick.
// mode: 0 = full detail, 1 = shadow (any hit), 2 = coarse (closest hit; voxel boxes away from the origin).
fn trace_volume(ro: vec3<f32>, rd: vec3<f32>, tmax: f32, lod: bool, mode: u32, rng: ptr<function, Rng>) -> Hit {
    let shadow = mode == 1u;
    let coarse = mode != 0u;
    var res = miss();
    let r = vr();
    let n_l = nl();
    if n_l <= 0 { return res; }
    let bmin = vec3<f32>(P.vol0.x, P.vol0.y, z_bot(0));
    let bmax = vec3<f32>(P.vol0.x + f32(P.vol1.x) * r, P.vol0.y + f32(P.vol1.y) * r, z_top(min(n_l - 1, max_layer())));
    let inv = vec3<f32>(safe_inv(rd.x), safe_inv(rd.y), safe_inv(rd.z));
    let ta = (bmin - ro) * inv;
    let tb = (bmax - ro) * inv;
    let tn = min(ta, tb);
    let tf = max(ta, tb);
    let t_in = max(max(tn.x, tn.y), tn.z);
    let t_out = min(min(min(tf.x, tf.y), tf.z), tmax);
    if t_out < max(t_in, 0.0) { return res; }
    var t = max(t_in, 0.0);
    var axis = 2u;
    if t_in > 0.0 {
        if tn.x >= tn.y && tn.x >= tn.z { axis = 0u; } else if tn.y >= tn.z { axis = 1u; }
    }
    let step = vec3<i32>(select(-1, 1, rd.x > 0.0), select(-1, 1, rd.y > 0.0), select(-1, 1, rd.z > 0.0));
    var p = ro + rd * (t + 1e-5);
    var c = vec3<i32>(i32(floor((p.x - P.vol0.x) / r)), i32(floor((p.y - P.vol0.y) / r)), layer_at(p.z));
    c = clamp(c, vec3<i32>(0), vec3<i32>(i32(P.vol1.x) - 1, i32(P.vol1.y) - 1, n_l - 1));
    let pix = P.cam_up.w;
    // Brick mips know nothing of hidden features or the layer clip.
    let lod_ok = lod && !shadow && P.setting.w == 0u && max_layer() >= n_l - 1;
    for (var it = 0; it < 3000; it++) {
        if t > t_out { break; }
        let bi = brick_index(c.x, c.y, c.z);
        let e = grid[bi];
        let bc = vec3<i32>(c.x >> 3u, c.y >> 3u, c.z >> 3u);
        var skip = e == 0u;
        if !skip && lod_ok && t * pix > 8.0 * r {
            let m = mips[bi];
            let cov = f32((m >> 8u) & 255u) / 255.0;
            if rng_next(rng) < cov {
                res.t = t;
                res.kind = 1u;
                res.lod = 1u;
                res.attr = (m & 15u) | (5u << FEATURE_SHIFT) | (127u << EDGE_SHIFT);
                res.cell = c;
                res.n = axis_normal(axis, step);
                res.face = face_of(res.n);
                return res;
            }
            skip = true;
        }
        if skip {
            // Leave the brick.
            let xb = P.vol0.x + f32(bc.x * 8 + select(0, 8, step.x > 0)) * r;
            let yb = P.vol0.y + f32(bc.y * 8 + select(0, 8, step.y > 0)) * r;
            let l_lo = bc.z * 8;
            let l_hi = min(bc.z * 8 + 7, n_l - 1);
            let zb = select(cell_bot(l_lo), z_top(l_hi), step.z > 0);
            let tx = (xb - ro.x) * inv.x;
            let ty = (yb - ro.y) * inv.y;
            let tz = (zb - ro.z) * inv.z;
            var tm = tx;
            axis = 0u;
            if ty < tm { tm = ty; axis = 1u; }
            if tz < tm { tm = tz; axis = 2u; }
            t = max(tm, t);
            p = ro + rd * t;
            var nc = vec3<i32>(i32(floor((p.x - P.vol0.x) / r)), i32(floor((p.y - P.vol0.y) / r)), c.z);
            nc.x = clamp(nc.x, bc.x * 8, bc.x * 8 + 7);
            nc.y = clamp(nc.y, bc.y * 8, bc.y * 8 + 7);
            nc.z = clamp(layer_near(p.z, c.z), l_lo, l_hi);
            if axis == 0u { nc.x = bc.x * 8 + select(-1, 8, step.x > 0); }
            if axis == 1u { nc.y = bc.y * 8 + select(-1, 8, step.y > 0); }
            if axis == 2u { nc.z = select(l_lo - 1, l_hi + 1, step.z > 0); }
            c = nc;
            if !in_volume(c.x, c.y, c.z) { break; }
            continue;
        }
        // Voxel exit.
        let xn = P.vol0.x + f32(c.x + select(0, 1, step.x > 0)) * r;
        let yn = P.vol0.y + f32(c.y + select(0, 1, step.y > 0)) * r;
        let zn = select(cell_bot(c.z), z_top(c.z), step.z > 0);
        let tx = (xn - ro.x) * inv.x;
        let ty = (yn - ro.y) * inv.y;
        let tz = (zn - ro.z) * inv.z;
        var tm = tx;
        var nax = 0u;
        if ty < tm { tm = ty; nax = 1u; }
        if tz < tm { tm = tz; nax = 2u; }
        let a = voxel(c.x, c.y, c.z);
        if a != EMPTY {
            // Shadow rays: away from their origin, solid voxels are opaque boxes and shells are empty; only near the
            // start does the sub-voxel surface matter (it keeps a surface from shadowing itself).
            let far = t > 1.5 * r;
            if coarse && (a & SHELL) == 0u && ((a & WALL) == 0u || far) {
                res.t = t;
                res.kind = 1u;
                res.attr = a;
                res.cell = c;
                res.n = axis_normal(axis, step);
                res.face = face_of(res.n);
                return res;
            }
            if coarse && far {
                t = max(tm, t);
                axis = nax;
                if nax == 0u { c.x += step.x; } else if nax == 1u { c.y += step.y; } else { c.z += step.z; }
                if !in_volume(c.x, c.y, c.z) { break; }
                continue;
            }
            let h = voxel_surface(ro, rd, t, max(tm, t), c, a, axis, step, shadow);
            if h.kind != 0u { return h; }
        }
        t = max(tm, t);
        axis = nax;
        if nax == 0u { c.x += step.x; } else if nax == 1u { c.y += step.y; } else { c.z += step.z; }
        if !in_volume(c.x, c.y, c.z) { break; }
    }
    return res;
}

// Linear colour and absorption of a filament.
fn mat_color(f: u32) -> vec3<f32> { return mats[f * 2u].xyz; }
fn mat_rough(f: u32) -> f32 { return mats[f * 2u].w; }
fn mat_k(f: u32) -> vec3<f32> { return mats[f * 2u + 1u].xyz; }
fn mat_surface(f: u32) -> u32 { return u32(mats[f * 2u + 1u].w); }

// Translucency: the front-lit fold of the stack below the surface, marching inward from p along dir.
// Light diffuses sideways inside the plastic, so what lies below shows through as a soft glow, not as crisp
// voxel-shaped patches: each sample starts its column at a random point within DIFFUSE_RADIUS mm in the surface
// plane, with a random step phase. The path length is unchanged, so flat colour stacks keep the closed-form fold.
const DIFFUSE_RADIUS: f32 = 0.6;

fn inward_color(p0: vec3<f32>, dir: vec3<f32>, fil0: u32, rng: ptr<function, Rng>) -> vec3<f32> {
    let r = vr();
    let b = basis(dir);
    let u1 = rng_next(rng);
    let u2 = rng_next(rng);
    let rad = DIFFUSE_RADIUS * sqrt(u1);
    let ang = 2.0 * PI * u2;
    let p = p0 + b[0] * (rad * cos(ang)) + b[1] * (rad * sin(ang));
    var acc = vec3<f32>(0.0);
    var tr = vec3<f32>(1.0);
    var cur = fil0;
    var s = 0.3 * min(r, layers[0].y);
    var dist = -s * rng_next(rng);
    var under = mat_color(fil0);
    let cap = P.size.w;
    var ended = false;
    var hint = layer_at(p.z);
    for (var i = 0; i < 40; i++) {
        let q = p + dir * (dist + 0.5 * s);
        if q.z < z_bot(0) {
            under = P.under.xyz;
            ended = true;
            break;
        }
        let ix = i32(floor((q.x - P.vol0.x) / r));
        let iy = i32(floor((q.y - P.vol0.y) / r));
        let iz = layer_near(q.z, hint);
        hint = iz;
        let a = voxel(ix, iy, iz);
        // The surface lies up to about one voxel outside the solid voxels (sub-voxel walls), so the first stretch
        // counts as plastic of the surface filament.
        let near_surface = dist < 1.2 * r;
        if !is_solid(a) && !near_surface {
            // An air pocket (sparse infill) enclosed in translucent plastic is lit from all sides by light scattered
            // through the surrounding plastic, so it is almost as bright as the plastic itself; only a faint trace of
            // the infill shows through a wall under front light.
            under = AIR_POCKET * mat_color(cur);
            ended = true;
            break;
        }
        if is_solid(a) { cur = a & 15u; }
        let c = mat_color(cur);
        let t2 = exp(-2.0 * mat_k(cur) * s);
        acc += tr * c * (1.0 - t2);
        tr *= t2;
        dist += s;
        // Grow the step, but resolve single layers near the surface (colour-layered prints).
        s = min(s * 1.3, max(layers[clamp(iz, 0, nl() - 1)].y, 0.15 * dist));
        if dist > cap || max(tr.x, max(tr.y, tr.z)) < 0.004 {
            under = c;
            ended = true;
            break;
        }
    }
    if !ended { under = mat_color(cur); }
    return acc + tr * under;
}
