// Scene API prelude: what every scene (scenes/<id>/scene.wgsl) can use. See scenes/README.md.

// Resources from the scene's manifest (group 2): up to four textures, one linear sampler, eight vec4 parameters.
@group(2) @binding(0) var scene_tex0: texture_2d<f32>;
@group(2) @binding(1) var scene_tex1: texture_2d<f32>;
@group(2) @binding(2) var scene_tex2: texture_2d<f32>;
@group(2) @binding(3) var scene_tex3: texture_2d<f32>;
@group(2) @binding(4) var scene_samp: sampler;
@group(2) @binding(5) var<uniform> scene_params: array<vec4<f32>, 8>;

// A hit on the scene's geometry: distance along the ray (BIG = miss), geometric normal, material id (scene-defined).
struct SHit { t: f32, n: vec3<f32>, mat: u32 }

// A surface for shading: linear albedo, GGX roughness, shading normal, cavity (ambient/indirect darkening, 0–1),
// metal (0 = dielectric with F0 0.04, 1 = conductor: albedo is the reflectance colour F0, no diffuse).
// `var s: Surf;` zero-initialises every field, so metal defaults to 0.
struct Surf { albedo: vec3<f32>, rough: f32, n: vec3<f32>, cavity: f32, metal: f32 }

fn no_hit() -> SHit {
    var h: SHit;
    h.t = BIG;
    h.n = vec3<f32>(0.0, 0.0, 1.0);
    h.mat = 0u;
    return h;
}

// Distance to the horizontal plane z = `z` when the ray comes down onto it from above, else BIG.
fn ray_plane_z(ro: vec3<f32>, rd: vec3<f32>, z: f32, tmax: f32) -> f32 {
    if rd.z < 0.0 && ro.z > z - 0.001 {
        let t = (z - ro.z) / rd.z;
        if t > 0.0 && t < tmax { return t; }
    }
    return BIG;
}

// The closer of two hits.
fn closer(a: SHit, b: SHit) -> SHit {
    if b.t < a.t { return b; }
    return a;
}

// Ray against an axis-aligned box: SHit with the entry distance and face normal (mat = `mat`), or no_hit().
fn ray_box(ro: vec3<f32>, rd: vec3<f32>, bmin: vec3<f32>, bmax: vec3<f32>, tmax: f32, mat: u32) -> SHit {
    var h = no_hit();
    let inv = 1.0 / select(rd, vec3<f32>(1e-12), abs(rd) < vec3<f32>(1e-12));
    let t0 = (bmin - ro) * inv;
    let t1 = (bmax - ro) * inv;
    let tn = min(t0, t1);
    let tf = max(t0, t1);
    let t_in = max(max(tn.x, tn.y), tn.z);
    let t_out = min(min(tf.x, tf.y), tf.z);
    if t_in > 1e-4 && t_in <= t_out && t_in < tmax {
        h.t = t_in;
        h.mat = mat;
        if t_in == tn.x { h.n = vec3<f32>(-sign(rd.x), 0.0, 0.0); } else if t_in == tn.y { h.n = vec3<f32>(0.0, -sign(rd.y), 0.0); } else {
            h.n = vec3<f32>(0.0, 0.0, -sign(rd.z));
        }
    }
    return h;
}

// Ray against a sphere: SHit with the entry distance and outward normal (mat = `mat`), or no_hit().
fn ray_sphere(ro: vec3<f32>, rd: vec3<f32>, center: vec3<f32>, radius: f32, tmax: f32, mat: u32) -> SHit {
    var h = no_hit();
    let oc = ro - center;
    let b = dot(oc, rd);
    let c = dot(oc, oc) - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 { return h; }
    let t = -b - sqrt(disc);
    if t > 1e-4 && t < tmax {
        h.t = t;
        h.n = normalize(oc + rd * t);
        h.mat = mat;
    }
    return h;
}

// The print: bounding-box centre (x, y, z), size, and the z of its top. Its bottom face rests on z = 0.
fn print_center() -> vec3<f32> { return P.center.xyz; }
fn print_size() -> vec3<f32> { return P.size.xyz; }
fn print_top() -> f32 { return P.center.w; }

fn bed_plate(p: vec3<f32>, n: vec3<f32>, plate: u32) -> Surf {
    var s: Surf;
    s.albedo = rgb8(40.0, 40.0, 42.0);
    s.n = n;
    s.cavity = 1.0;
    if plate == 1u {
        // Textured PEI: pebbles in 0.3 mm cells.
        let q = p.xy / 0.3;
        let e = 0.1;
        let gx = vnoise(q + vec2<f32>(e, 0.0)) - vnoise(q - vec2<f32>(e, 0.0));
        let gy = vnoise(q + vec2<f32>(0.0, e)) - vnoise(q - vec2<f32>(0.0, e));
        s.n = normalize(n - 0.25 * vec3<f32>(gx, gy, 0.0) / (2.0 * e));
        s.rough = 0.7;
        s.albedo *= 1.25;
    } else if plate == 2u {
        s.rough = 0.35;
    } else {
        s.rough = 0.2;
        let scratch = smoothstep(0.985, 1.0, vnoise(vec2<f32>(p.x * 0.05 + p.y * 2.0, p.y * 0.05)));
        s.rough += 0.2 * scratch;
    }
    return s;
}
