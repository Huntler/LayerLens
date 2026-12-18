// The path tracer: camera rays, surface detail, shading, accumulation and the G-buffer.

@group(1) @binding(1) var<storage, read_write> accum: array<vec4<f32>>;
@group(1) @binding(2) var<storage, read_write> albedo_buf: array<vec4<f32>>;
@group(1) @binding(3) var<storage, read_write> gbuf: array<vec4<f32>>;

fn sky(d: vec3<f32>) -> vec3<f32> {
    if d.z < 0.0 { return P.ground.xyz; }
    return P.horizon.xyz + (P.zenith.xyz - P.horizon.xyz) * sqrt(max(d.z, 0.0));
}

fn basis(n: vec3<f32>) -> mat3x3<f32> {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    let t = vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    let bt = vec3<f32>(b, s + n.y * n.y * a, -n.y);
    return mat3x3<f32>(t, bt, n);
}

fn cosine_sample(n: vec3<f32>, rng: ptr<function, Rng>) -> vec3<f32> {
    let u1 = rng_next(rng);
    let u2 = rng_next(rng);
    let r = sqrt(u1);
    let phi = 2.0 * PI * u2;
    let local = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(max(1.0 - u1, 0.0)));
    return normalize(basis(n) * local);
}

fn cone_sample(d: vec3<f32>, radius: f32, rng: ptr<function, Rng>) -> vec3<f32> {
    let u1 = rng_next(rng);
    let u2 = rng_next(rng);
    let r = radius * sqrt(u1);
    let phi = 2.0 * PI * u2;
    return normalize(basis(d) * vec3<f32>(r * cos(phi), r * sin(phi), 1.0));
}

// Lambert + GGX for a dielectric (F0 = 0.04), blended towards a conductor (F0 = albedo) by `metal`;
// pre-multiplied by π.
fn brdf(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, albedo: vec3<f32>, rough: f32, metal: f32) -> vec3<f32> {
    let h = normalize(v + l);
    let a = max(rough * rough, 1e-3);
    let nh = max(dot(n, h), 0.0);
    let nv = max(dot(n, v), 1e-4);
    let nl = max(dot(n, l), 1e-4);
    let vh = max(dot(v, h), 0.0);
    let a2 = a * a;
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let D = a2 / (PI * dd * dd);
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let G = (nv / (nv * (1.0 - k) + k)) * (nl / (nl * (1.0 - k) + k));
    let F = 0.04 + 0.96 * pow(1.0 - vh, 5.0);
    if metal > 0.0 {
        let fm = albedo + (vec3<f32>(1.0) - albedo) * pow(1.0 - vh, 5.0);
        let spec = mix(vec3<f32>(F), fm, metal) * (PI * D * G / (4.0 * nv * nl));
        return albedo * (1.0 - F) * (1.0 - metal) + spec;
    }
    return albedo * (1.0 - F) + vec3<f32>(PI * D * G * F / (4.0 * nv * nl));
}

// A reflection direction for a metal: the mirror direction about a GGX-distributed microfacet normal, and the
// throughput weight F·G·(v·h)/((n·v)(n·h)). The weight is zero when the direction leaves below the surface.
struct Lobe { d: vec3<f32>, w: vec3<f32> }

fn metal_sample(n: vec3<f32>, ng: vec3<f32>, v: vec3<f32>, f0: vec3<f32>, rough: f32, rng: ptr<function, Rng>) -> Lobe {
    let a = max(rough * rough, 1e-3);
    let u1 = rng_next(rng);
    let u2 = rng_next(rng);
    let ct = sqrt((1.0 - u1) / (1.0 + (a * a - 1.0) * u1));
    let st = sqrt(max(1.0 - ct * ct, 0.0));
    let phi = 2.0 * PI * u2;
    let h = normalize(basis(n) * vec3<f32>(st * cos(phi), st * sin(phi), ct));
    var o: Lobe;
    o.d = reflect(-v, h);
    o.w = vec3<f32>(0.0);
    let nl = dot(n, o.d);
    let nv = max(dot(n, v), 1e-4);
    if nl <= 0.0 || dot(o.d, ng) <= 0.0 { return o; }
    let vh = max(dot(v, h), 0.0);
    let nh = max(dot(n, h), 1e-4);
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let G = (nv / (nv * (1.0 - k) + k)) * (nl / (nl * (1.0 - k) + k));
    let F = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    o.w = F * G * vh / (nv * nh);
    return o;
}

// A key light sample from `p`: direction (xyz) and weight (w). The area light is sampled uniformly over its
// rectangle; the weight is the normalised radiance · cos at the light / d² (1 at the print's centre, facing it).
fn key_sample(p: vec3<f32>, rng: ptr<function, Rng>) -> vec4<f32> {
    if P.light_c.w < 0.5 {
        return vec4<f32>(cone_sample(P.light_dir.xyz, P.light_dir.w, rng), 1.0);
    }
    let a = rng_next(rng) * 2.0 - 1.0;
    let b = rng_next(rng) * 2.0 - 1.0;
    let y = P.light_c.xyz + P.light_u.xyz * a + P.light_v.xyz * b;
    let dv = y - p;
    let d2 = max(dot(dv, dv), 1e-6);
    let l = dv * inverseSqrt(d2);
    let cl = max(-dot(P.light_n.xyz, l), 0.0);
    return vec4<f32>(l, P.light_u.w * cl / d2);
}

// Strings (IMPROVEMENT.md R5): thin wires left by travels without retraction, stored after the 32 material entries
// as (a, radius), (b, sag), (filament, chance, weight, 0). Each hangs as a parabola, drawn as four capsules.
const WIRE_BASE: u32 = 32u;
const WIRE_SHOW: f32 = 0.35;

// Ray against a capsule; the caller moves the ray origin close first so f32 keeps the thin radius. NO_T on a miss
// (the distance may be negative: behind the moved origin).
const NO_T: f32 = -1e30;

fn capsule_t(ro: vec3<f32>, rd: vec3<f32>, pa: vec3<f32>, pb: vec3<f32>, ra: f32) -> f32 {
    let ba = pb - pa;
    let oa = ro - pa;
    let baba = dot(ba, ba);
    let bard = dot(ba, rd);
    let baoa = dot(ba, oa);
    let rdoa = dot(rd, oa);
    let oaoa = dot(oa, oa);
    let a = baba - bard * bard;
    let b = baba * rdoa - baoa * bard;
    let c = baba * oaoa - baoa * baoa - ra * ra * baba;
    let h = b * b - a * c;
    if h < 0.0 || a < 1e-12 { return NO_T; }
    let t = (-b - sqrt(h)) / a;
    let y = baoa + t * bard;
    if y > 0.0 && y < baba { return t; }
    let oc = select(ro - pb, oa, y <= 0.0);
    let b2 = dot(rd, oc);
    let h2 = b2 * b2 - (dot(oc, oc) - ra * ra);
    if h2 > 0.0 { return -b2 - sqrt(h2); }
    return NO_T;
}

fn wire_point(a: vec3<f32>, b: vec3<f32>, sag: f32, f: f32) -> vec3<f32> {
    return mix(a, b, f) - vec3<f32>(0.0, 0.0, 4.0 * sag * f * (1.0 - f));
}

fn wire_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> Hit {
    var h = miss();
    h.t = tmax;
    let n = u32(P.imp1.w);
    let show = P.imp0.y * WIRE_SHOW;
    for (var i = 0u; i < n; i++) {
        let k = WIRE_BASE + 3u * i;
        let m = mats[k + 2u];
        // Sorted likeliest first: once one stays hidden, so do the rest.
        if m.y >= show * m.z { break; }
        let A = mats[k];
        let B = mats[k + 1u];
        // Bounding sphere around the hanging wire.
        let mid = 0.5 * (A.xyz + B.xyz) - vec3<f32>(0.0, 0.0, 0.5 * B.w);
        let rad = 0.5 * length(B.xyz - A.xyz) + B.w + A.w;
        let tc = dot(mid - ro, rd);
        if tc < -rad || tc - rad > h.t { continue; }
        let q = ro + rd * tc - mid;
        if dot(q, q) > rad * rad { continue; }
        var pa = A.xyz;
        for (var j = 1; j <= 4; j++) {
            let pb = wire_point(A.xyz, B.xyz, B.w, f32(j) / 4.0);
            // Trace from the ray's closest approach to this piece.
            let t0 = dot(0.5 * (pa + pb) - ro, rd);
            let o = ro + rd * t0;
            let t = capsule_t(o, rd, pa, pb, A.w);
            if t > NO_T && t0 + t > 1e-3 && t0 + t < h.t {
                let p = o + rd * t;
                let ba = pb - pa;
                let hh = clamp(dot(p - pa, ba) / dot(ba, ba), 0.0, 1.0);
                h.t = t0 + t;
                h.n = normalize(p - pa - ba * hh);
                h.kind = 3u;
                h.attr = u32(m.x);
            }
            pa = pb;
        }
    }
    if h.kind == 0u { h.t = BIG; }
    return h;
}

fn world_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32, lod: bool, coarse: bool, rng: ptr<function, Rng>) -> Hit {
    var hv = trace_volume(ro, rd, tmax, lod, select(0u, 2u, coarse), rng);
    if !coarse && P.imp1.w > 0.0 {
        let hw = wire_trace(ro, rd, min(tmax, hv.t));
        if hw.kind != 0u { hv = hw; }
    }
    let hs = scene_trace(ro, rd, min(tmax, hv.t));
    if hs.t < hv.t {
        var h = miss();
        h.t = hs.t;
        h.n = hs.n;
        h.kind = 2u;
        h.mat = hs.mat;
        return h;
    }
    return hv;
}

fn occluded(p: vec3<f32>, l: vec3<f32>, dist: f32, rng: ptr<function, Rng>) -> bool {
    if trace_volume(p, l, dist, false, 1u, rng).kind != 0u { return true; }
    return scene_trace(p, l, dist).t < dist;
}

fn feature_color(f: u32) -> vec3<f32> {
    switch f {
        case 0u: { return rgb8(255.0, 140.0, 60.0); }
        case 1u: { return rgb8(255.0, 214.0, 102.0); }
        case 2u: { return rgb8(235.0, 70.0, 80.0); }
        case 3u: { return rgb8(150.0, 110.0, 230.0); }
        case 4u: { return rgb8(150.0, 40.0, 40.0); }
        case 5u: { return rgb8(170.0, 60.0, 200.0); }
        case 6u: { return rgb8(90.0, 150.0, 250.0); }
        case 7u: { return rgb8(70.0, 200.0, 120.0); }
        case 8u: { return rgb8(220.0, 220.0, 230.0); }
        case 9u: { return rgb8(110.0, 110.0, 120.0); }
        case 10u: { return rgb8(30.0, 180.0, 180.0); }
        default: { return rgb8(160.0, 160.0, 160.0); }
    }
}

fn time_ramp(x: f32) -> vec3<f32> {
    let c0 = rgb8(40.0, 70.0, 200.0);
    let c1 = rgb8(60.0, 200.0, 170.0);
    let c2 = rgb8(250.0, 210.0, 70.0);
    let c3 = rgb8(230.0, 60.0, 50.0);
    if x < 0.33 { return mix(c0, c1, x / 0.33); }
    if x < 0.66 { return mix(c1, c2, (x - 0.33) / 0.33); }
    return mix(c2, c3, clamp((x - 0.66) / 0.34, 0.0, 1.0));
}

// A string: the filament colour, thin enough that light passes through it and lifts it a little.
fn wire_surface(h: Hit) -> Surf {
    var s: Surf;
    s.n = h.n;
    s.albedo = mat_color(h.attr & 15u) * 1.08;
    s.rough = 0.3;
    s.cavity = 1.0;
    s.metal = 0.0;
    return s;
}

const DUST: vec3<f32> = vec3<f32>(0.40, 0.385, 0.36);
const SUPPORT: u32 = 7u;

fn is_support(a: u32) -> bool {
    return a != EMPTY && (a & SHELL) == 0u && ((a >> FEATURE_SHIFT) & 15u) == SUPPORT;
}

// A fingerprint near p on a surface with normal n: 0 outside, up to 1 on its ridges. Sites sit on a 30 mm grid,
// about half of them carrying a print: an ellipsoid of 6 × 8 × 6 mm, so a face passing through it gets an oval
// patch, with ridges 0.45 mm apart around a core.
fn fingerprint(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let g = 30.0;
    let c0 = vec3<i32>(floor(p / g - 0.5));
    let bs = basis(n);
    var best = 0.0;
    for (var k = 0; k < 8; k++) {
        let c = c0 + vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1);
        let seed = hash_u(u32(c.x) * 73856093u ^ u32(c.y) * 19349663u ^ u32(c.z) * 83492791u);
        if f32(seed >> 8u) / 16777216.0 > 0.5 { continue; }
        let r1 = f32(hash_u(seed + 1u) >> 8u) / 16777216.0;
        let r2 = f32(hash_u(seed + 2u) >> 8u) / 16777216.0;
        let r3 = f32(hash_u(seed + 3u) >> 8u) / 16777216.0;
        let r4 = f32(hash_u(seed + 4u) >> 8u) / 16777216.0;
        let q = p - (vec3<f32>(c) + vec3<f32>(r1, r2, r3)) * g;
        if dot(q, q) > 100.0 { continue; }
        let ang = r4 * PI;
        let uv0 = vec2<f32>(dot(q, bs[0]), dot(q, bs[1]));
        let uv = vec2<f32>(cos(ang) * uv0.x + sin(ang) * uv0.y, -sin(ang) * uv0.x + cos(ang) * uv0.y);
        let e = length(vec3<f32>(uv / vec2<f32>(6.0, 8.0), dot(q, n) / 6.0));
        if e >= 1.0 { continue; }
        // Ridges: loops around a core a little below the centre, broken up by the skin's patchiness.
        let core = uv - vec2<f32>(0.0, -1.5);
        let ridge = 0.5 + 0.5 * sin(2.0 * PI * length(core * vec2<f32>(1.0, 0.8)) / 0.45 + 2.0 * vnoise(uv * 0.6));
        let skin = smoothstep(0.25, 0.7, vnoise(uv * 0.5 + vec2<f32>(r1 * 50.0, r2 * 50.0)));
        best = max(best, (1.0 - smoothstep(0.6, 1.0, e)) * skin * mix(0.35, 1.0, ridge));
    }
    return best;
}

// Print imperfections (IMPROVEMENT.md R5), all keyed to world position or the voxel, never to the sample, so the
// denoiser sees stable texture: tiny colour shifts between layers, support scars, overhang bloom, dust and
// fingerprints. Banding and strings happen in the geometry.
fn imperfect(s: ptr<function, Surf>, h: Hit, p: vec3<f32>, iz: i32, feature: u32, fil: u32, bounce: u32) {
    let a = h.attr;
    // Layer colour: each layer of each filament a little lighter or darker and off in hue.
    let lc = P.imp0.w;
    if lc > 0.0 {
        let k = iz * 31 + i32(fil) * 7;
        let c = vec3<f32>(hash11(k + 1), hash11(k + 2), hash11(k + 3)) - 0.5;
        (*s).albedo *= max(vec3<f32>(1.0) + lc * (0.035 * (hash11(k) - 0.5) + 0.016 * c), vec3<f32>(0.0));
    }
    let model = feature != SUPPORT;
    // Support scars: below the model where supports held it (one layer of air between), or on a top supports
    // stood on. Rougher and lighter, with flecks of support left behind.
    let sc = P.imp0.z;
    if sc > 0.0 && model {
        var touched = false;
        if (a & BOTTOM) != 0u && iz > 0 {
            touched = is_support(voxel_raw(h.cell.x, h.cell.y, iz - 1)) || is_support(voxel_raw(h.cell.x, h.cell.y, iz - 2));
        }
        if !touched && (a & TOP) != 0u {
            touched = is_support(voxel_raw(h.cell.x, h.cell.y, iz + 1)) || is_support(voxel_raw(h.cell.x, h.cell.y, iz + 2));
        }
        if touched {
            let fleck = step(0.8, hash21(vec2<i32>(floor(p.xy / 0.12))));
            let m = min(sc * (0.6 + 0.4 * vnoise(p.xy * 3.0)), 1.0);
            (*s).albedo = mix((*s).albedo, (*s).albedo * 0.75 + vec3<f32>(0.2), 0.45 * m + 0.3 * fleck * m);
            (*s).rough += 0.35 * m;
            (*s).n = normalize((*s).n + m * 0.35 * vec3<f32>(vnoise(p.xy * 9.0) - 0.5, vnoise(p.yx * 9.0 + 4.0) - 0.5, 0.0));
            (*s).cavity *= 1.0 - 0.15 * m;
        }
    }
    // Bloom: stress whitening where an overhang (nothing below, above the first layer) sagged and stretched.
    let bl = P.imp1.z;
    if bl > 0.0 && model && (a & BOTTOM) != 0u && iz > 0 {
        let m = min(bl * 0.3 * (0.4 + 0.6 * vnoise(vec2<f32>(dot(p.xy, vec2<f32>(0.7, 0.7)) * 1.5, p.z * 2.0))), 0.8);
        (*s).albedo = mix((*s).albedo, (*s).albedo * 0.55 + vec3<f32>(0.33, 0.33, 0.32), m);
        (*s).rough += 0.2 * m;
    }
    // Dust settles on what faces up, thicker in grooves, as a film and as specks.
    let du = P.imp1.x;
    if du > 0.0 {
        let up = smoothstep(0.5, 0.95, h.n.z) * smoothstep(0.3, 0.9, (*s).n.z);
        if up > 0.0 {
            let d = du * up * (0.3 + 0.7 * fbm(p.xy * 0.12 + vec2<f32>(5.3, 1.7))) * (1.0 + 0.8 * (1.0 - (*s).cavity));
            (*s).albedo = mix((*s).albedo, DUST, min(0.05 * d, 0.4));
            (*s).rough = mix((*s).rough, 0.95, min(0.35 * d, 0.8));
            let cell = vec2<i32>(floor(p.xy / 0.06));
            let sp = hash21(cell);
            if sp > 1.0 - 0.012 * d {
                let dark = hash21(cell + vec2<i32>(91, 7)) < 0.25;
                (*s).albedo = mix((*s).albedo, select(vec3<f32>(0.75, 0.74, 0.72), vec3<f32>(0.06, 0.055, 0.05), dark), 0.75);
            }
        }
    }
    // Fingerprints: oil smooths a matte face and smears a glossy one (only where they are seen directly).
    let fp = P.imp1.y;
    if fp > 0.0 && bounce == 0u && model {
        let m = fp * fingerprint(p, h.n);
        if m > 0.0 {
            (*s).rough += select(0.22, -0.25, (*s).rough > 0.45) * min(m, 1.5);
        }
    }
}

fn print_surface(h: Hit, p: vec3<f32>, rd: vec3<f32>, bounce: u32, rng: ptr<function, Rng>) -> Surf {
    let a = h.attr;
    let fil = a & 15u;
    let feature = (a >> FEATURE_SHIFT) & 15u;
    var s: Surf;
    s.n = h.n;
    s.cavity = 1.0;
    s.rough = mat_rough(fil);
    let iz = clamp(h.cell.z, 0, nl() - 1);
    let hl = layers[iz].y;
    let r = vr();
    let footprint = max(h.t * P.cam_up.w, 1e-4);
    let flags = P.setting.z;

    // Base colour: the translucency fold on primary hits, the filament colour elsewhere.
    if (flags & F_BY_FEATURE) != 0u {
        s.albedo = feature_color(feature);
    } else if (flags & F_BY_TIME) != 0u {
        s.albedo = time_ramp(layers[iz].z);
    } else if bounce == 0u && h.lod == 0u {
        var inward = -h.n;
        if h.face == 0u {
            inward = -normalize(vec3<f32>(h.n.xy, 0.0));
        }
        s.albedo = inward_color(p + inward * 0.004, inward, fil, rng);
    } else {
        s.albedo = mat_color(fil);
    }
    if h.lod != 0u { return s; }

    let u = clamp((p.z - z_bot(iz)) / hl, 0.0, 1.0);
    let lh = hash11(iz * 7 + 3);
    if h.face == 0u {
        // Walls: rounded beads as a normal map, layer creases, banding, wobble, seams.
        let strength = smoothstep(0.75, 1.5, hl / footprint);
        let close = footprint < 0.5 * r;
        var nxy = normalize(vec3<f32>(h.n.xy + vec2<f32>(1e-6, 0.0), 0.0));
        let tang = vec3<f32>(-nxy.y, nxy.x, 0.0);
        let along = dot(p.xy, tang.xy);
        let wob = vnoise(vec2<f32>(along / 5.0, f32(iz) * 0.37)) - 0.5;
        nxy = normalize(nxy + tang * wob * 0.06);
        // Banding (R5): a layer standing out further than its neighbours tilts its face.
        let band = dot(nxy.xy, band_offset(iz + 1) - band_offset(iz - 1)) / (2.0 * hl);
        var n = nxy;
        if !close {
            let ub = clamp(u + 0.06 * (lh - 0.5), 0.0, 1.0);
            let tilt = 0.85 * asin(clamp(2.0 * ub - 1.0, -1.0, 1.0)) * strength;
            n = nxy * cos(tilt) + vec3<f32>(0.0, 0.0, sin(tilt));
        } else {
            n = normalize(mix(nxy, h.n, 0.85));
        }
        let cav = 1.0 - 0.45 * exp(-pow(min(u, 1.0 - u) / 0.12, 2.0));
        // Up close the crease is real geometry already; keep only a hint of the cavity term.
        s.cavity = mix(1.0, cav, strength * select(1.0, 0.35, close));
        s.rough += 0.15 * (1.0 - strength);
        s.albedo *= 1.0 + 0.02 * (lh - 0.5);
        n = normalize(n - vec3<f32>(0.0, 0.0, band * strength));
        if (a & SEAM) != 0u {
            let bump = vnoise(vec2<f32>(along * 3.0, p.z * 6.0));
            n = normalize(n + tang * (bump - 0.5) * 0.6 + vec3<f32>(0.0, 0.0, 0.1));
            s.rough -= 0.12;
            s.cavity *= 0.93;
        }
        s.n = n;
    } else if h.face == 1u {
        // Tops: ridges along the stored line direction.
        var relief = 0.18 * hl;
        if feature == 8u {
            relief *= 0.15;
            s.rough -= 0.15;
        }
        if feature == 4u || feature == 7u {
            relief *= 0.5;
        }
        let th = (f32((a >> DIR_SHIFT) & 63u) + 0.5) / 64.0 * PI;
        let sc = f32((a >> LINE_SHIFT) & 63u) / 63.0 * 2.0 - 1.0;
        let w = P.vol0.w * 1.125;
        let np = vec2<f32>(sin(th), -cos(th));
        let cc = vec2<f32>(P.vol0.x + (f32(h.cell.x) + 0.5) * r, P.vol0.y + (f32(h.cell.y) + 0.5) * r);
        let sl = sc + dot(p.xy - cc, np) / (0.5 * w);
        let sw = sl - 2.0 * floor((sl + 1.0) * 0.5);
        let st = 1.0 - smoothstep(0.35 * w, 1.4 * w, footprint);
        let dh = relief * (-sw / sqrt(max(1.0 - sw * sw, 0.2)));
        let g = dh * np / (0.5 * w) * st;
        s.n = normalize(vec3<f32>(-g.x, -g.y, 1.0));
        let groove = smoothstep(0.8, 1.0, abs(sw)) * st;
        s.cavity = 1.0 - 0.3 * groove;
        s.rough += 0.15 * groove;
        if (a & SEAM) != 0u { s.rough -= 0.1; }
    } else {
        if iz == 0 {
            // The first layer copies the plate.
            let bp = bed_plate(p, vec3<f32>(0.0, 0.0, -1.0), P.setting.y);
            s.n = vec3<f32>(bp.n.xy, -bp.n.z);
            s.rough = bp.rough;
        } else {
            s.rough += 0.2;
            let nn = vnoise(p.xy * 2.0) - 0.5;
            s.n = normalize(h.n + vec3<f32>(nn * 0.3, (vnoise(p.yx * 2.0) - 0.5) * 0.3, 0.0));
        }
    }
    imperfect(&s, h, p, iz, feature, fil, bounce);
    if (flags & F_CUT) != 0u && iz == max_layer() && max_layer() < nl() - 1 && h.face == 1u {
        s.albedo = mix(s.albedo, vec3<f32>(0.26, 0.11, 0.92), 0.35);
    }
    s.rough = clamp(s.rough, 0.05, 1.0);
    return s;
}

// Transmission along the view ray through the print, for backlit mode.
fn backlit(p: vec3<f32>, rd: vec3<f32>) -> vec3<f32> {
    let r = vr();
    var tr = vec3<f32>(1.0);
    let s = 0.4 * min(r, layers[0].y);
    var t = 0.5 * s;
    var hint = layer_at(p.z);
    for (var i = 0; i < 400; i++) {
        let q = p + rd * t;
        hint = layer_near(q.z, hint);
        let a = voxel(i32(floor((q.x - P.vol0.x) / r)), i32(floor((q.y - P.vol0.y) / r)), hint);
        if !is_solid(a) || q.z < z_bot(0) { break; }
        tr *= exp(-mat_k(a & 15u) * s);
        t += s;
    }
    return tr;
}

struct PathOut { rad: vec3<f32>, alb: vec3<f32> }

fn path(ro0: vec3<f32>, rd0: vec3<f32>, rng: ptr<function, Rng>, quick: bool, idx: u32, write_g: bool) -> PathOut {
    var o: PathOut;
    o.rad = vec3<f32>(0.0);
    o.alb = vec3<f32>(1.0);
    var ro = ro0;
    var rd = rd0;
    var thr = vec3<f32>(1.0);
    // Path vertices: the primary hit, then (through the sky/AO sample) the occluder it found within 30 mm.
    let max_b = select(3u, 1u, quick);
    let is_backlit = (P.setting.z & F_BACKLIT) != 0u;
    let key_scale = select(1.0, 0.25, is_backlit);
    var hit = world_trace(ro, rd, BIG, quick, false, rng);
    for (var b = 0u; b < max_b; b++) {
        if hit.kind == 0u {
            o.rad += scene_background(rd);
            if write_g { gbuf[idx] = vec4<f32>(0.0, 0.0, 0.0, BIG); }
            break;
        }
        let p = ro + rd * hit.t;
        var s: Surf;
        if hit.kind == 1u {
            s = print_surface(hit, p, rd, b, rng);
        } else if hit.kind == 3u {
            s = wire_surface(hit);
        } else {
            s = scene_surface(p, hit.n, hit.mat);
        }
        var ng = hit.n;
        if dot(ng, rd) > 0.0 { ng = -ng; }
        var n = s.n;
        if dot(n, -rd) < 0.02 { n = ng; }
        if b == 0u {
            o.alb = s.albedo;
            if write_g { gbuf[idx] = vec4<f32>(n, hit.t); }
            let dbg = u32(P.misc.w);
            if dbg == 1u { o.rad = n * 0.5 + 0.5; return o; }
            if dbg == 2u { o.rad = s.albedo; return o; }
            if dbg == 3u {
                var fc = vec3<f32>(0.5);
                if hit.kind == 1u { fc = select(select(vec3<f32>(1.0, 0.2, 0.2), vec3<f32>(0.2, 1.0, 0.2), hit.face == 1u), vec3<f32>(0.2, 0.2, 1.0), hit.face == 2u); }
                if hit.kind == 1u && (hit.attr & (WALL | SHELL)) != 0u { fc *= 0.6; }
                o.rad = fc;
                return o;
            }
        }
        let v = -rd;
        let pe = p + ng * 0.004;
        // Key light: one point on the area light (with distance falloff) or in the distant cone; shadow rays reach
        // P.light_n.w mm.
        let kl = key_sample(pe, rng);
        let l = kl.xyz;
        let nl_ = dot(n, l);
        if kl.w > 0.0 && nl_ > 0.0 && dot(ng, l) > 0.0 && !occluded(pe, l, P.light_n.w, rng) {
            o.rad += thr * brdf(n, v, l, s.albedo, s.rough, s.metal) * P.key.xyz * kl.w * key_scale * nl_ * mix(1.0, s.cavity, 0.5);
        }
        if is_backlit && b == 0u && hit.kind == 1u {
            o.rad += backlit(p - ng * 0.004, rd) * P.misc.y;
        }
        if quick {
            o.rad += thr * s.albedo * s.cavity * sky(normalize(n + vec3<f32>(0.0, 0.0, 0.6))) * select(1.0, 0.3, is_backlit);
            break;
        }
        let surf = thr * s.albedo * s.cavity;
        if b == max_b - 1u {
            // Out of bounces: what a blocked sky sample sees, roughly.
            o.rad += surf * 0.18 * P.zenith.xyz;
            break;
        }
        // One cosine-weighted sky sample with occlusion out to 30 mm; if it is blocked, the path continues there.
        // Metals pick their specular lobe with probability `metal` instead and look further (120 mm).
        // With F_GLOSS, dielectrics also pick a GGX reflection lobe (F0 = 0.04) with a Fresnel-driven probability,
        // so shiny non-metals reflect their surroundings (the sky, the scene, the print), not only the key light;
        // the diffuse branch then carries (1 − F).
        var d: vec3<f32>;
        var next = surf;
        var reach = 30.0;
        let gloss = (P.setting.z & F_GLOSS) != 0u;
        let fv = 0.04 + 0.96 * pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 5.0);
        let ps = select(0.0, 0.1 + 0.5 * fv, gloss);
        if s.metal > 0.0 && rng_next(rng) < s.metal {
            let lobe = metal_sample(n, ng, v, s.albedo, s.rough, rng);
            if all(lobe.w == vec3<f32>(0.0)) { break; }
            d = lobe.d;
            next = thr * lobe.w;
            reach = 120.0;
        } else if gloss && rng_next(rng) < ps {
            let lobe = metal_sample(n, ng, v, vec3<f32>(0.04), s.rough, rng);
            if all(lobe.w == vec3<f32>(0.0)) { break; }
            d = lobe.d;
            next = thr * lobe.w * mix(1.0, s.cavity, 0.5) / ps;
            reach = 120.0;
        } else {
            d = cosine_sample(n, rng);
            if dot(d, ng) <= 0.0 { d = reflect(d, ng); }
            if gloss { next = surf * (1.0 - fv) / (1.0 - ps); }
        }
        let h2 = world_trace(pe, d, reach, true, true, rng);
        if h2.kind == 0u {
            o.rad += next * sky(d);
            break;
        }
        thr = next;
        ro = pe;
        rd = d;
        hit = h2;
        if b >= 1u {
            let q = clamp(max(thr.x, max(thr.y, thr.z)), 0.05, 1.0);
            if rng_next(rng) > q { break; }
            thr /= q;
        }
    }
    return o;
}

@compute @workgroup_size(8, 8, 1)
fn trace_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u32(P.screen.x);
    let hgt = u32(P.screen.y);
    // Row slices: a sample too slow for one frame is traced over several dispatches, each taking every k-th band of
    // 8 rows (one workgroup tall, so workgroups stay compact tiles).
    let row = ((gid.y >> 3u) * max(u32(P.lens.z), 1u) + u32(P.lens.w)) * 8u + (gid.y & 7u);
    if gid.x >= w || row >= hgt { return; }
    let idx = row * w + gid.x;
    let quick = (P.setting.z & F_QUICK) != 0u;
    var sum = vec3<f32>(0.0);
    var lum2 = 0.0;
    var alb = vec3<f32>(0.0);
    let spp = max(P.frame.y, 1u);
    for (var s = 0u; s < spp; s++) {
        var rng: Rng;
        rng.s = hash_u(idx * 9781u + hash_u(P.frame.x + s + P.frame.z * 7919u));
        var jit = vec2<f32>(0.5);
        if !quick { jit = vec2<f32>(rng_next(&rng), rng_next(&rng)); }
        let px = f32(gid.x) + jit.x + P.out_size.z;
        let py = f32(row) + jit.y + P.out_size.w;
        var dp = vec2<f32>(px - P.screen.z, py - P.screen.w);
        if P.lens.x != 0.0 {
            // Lens distortion: undistort r_d = r_u (1 + k1 r_u²).
            let rdn = length(dp) / P.lens.y;
            if rdn > 1e-6 {
                var ru = rdn;
                for (var k = 0; k < 6; k++) { ru = rdn / (1.0 + P.lens.x * ru * ru); }
                dp *= ru / rdn;
            }
        }
        let x = dp.x / P.cam_right.w;
        let y = -dp.y / P.cam_right.w;
        var rd = normalize(P.cam_fwd.xyz + P.cam_right.xyz * x + P.cam_up.xyz * y);
        var ro = P.cam_pos.xyz;
        if (P.setting.z & F_DOF) != 0u && P.cam_pos.w > 0.0 && !quick {
            let fp = ro + rd * (P.cam_fwd.w / dot(rd, P.cam_fwd.xyz));
            let u1 = rng_next(&rng);
            let u2 = rng_next(&rng);
            let rr = P.cam_pos.w * sqrt(u1);
            let ph = 2.0 * PI * u2;
            ro = ro + P.cam_right.xyz * (rr * cos(ph)) + P.cam_up.xyz * (rr * sin(ph));
            rd = normalize(fp - ro);
        }
        let po = path(ro, rd, &rng, quick, idx, P.frame.x == 0u && s == 0u);
        let rad = min(po.rad, vec3<f32>(24.0));
        sum += rad;
        let lu = luminance(rad);
        lum2 += lu * lu;
        alb += po.alb;
    }
    if P.frame.x == 0u {
        accum[idx] = vec4<f32>(sum, lum2);
        albedo_buf[idx] = vec4<f32>(alb, 0.0);
    } else {
        accum[idx] += vec4<f32>(sum, lum2);
        albedo_buf[idx] += vec4<f32>(alb, 0.0);
    }
}
