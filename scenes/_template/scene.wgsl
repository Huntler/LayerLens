// A minimal scene: a round grey table at z = 0 under the print, a dark backdrop beyond it.
// The three functions below are the whole interface; see scenes/README.md for what the prelude provides.
//
// Coordinates: millimetres, Z up. The print's bottom rests on z = 0; print_center() is its bounding-box centre in
// G-code coordinates, so place your geometry relative to it.

const M_TABLE: u32 = 1u;

// Closest hit of a ray with the scene's geometry, closer than `tmax`. Return no_hit() for a miss.
// Shadow and ambient-occlusion rays call this too, so keep it exact and reasonably fast.
fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    let t = ray_plane_z(ro, rd, 0.0, tmax);
    if t < tmax {
        let p = ro + rd * t;
        if length(p.xy - print_center().xy) < scene_params[1].x {
            h.t = t;
            h.n = vec3<f32>(0.0, 0.0, 1.0);
            h.mat = M_TABLE;
        }
    }
    return h;
}

// The material at a hit: linear albedo, roughness, shading normal (may differ from `n` for bumps), cavity, metal
// (0 = plastic, paint, wood …; 1 = bare metal, albedo is then its reflectance colour). `var s: Surf;` starts at 0.
fn scene_surface(p: vec3<f32>, n: vec3<f32>, m: u32) -> Surf {
    var s: Surf;
    s.n = n;
    s.cavity = 1.0;
    s.albedo = scene_params[0].xyz;
    s.rough = scene_params[0].w;
    if m == M_TABLE {
        // A little large-scale variation reads as a real surface instead of a CG plane.
        let q = (p.xy - print_center().xy) * 0.02;
        s.albedo *= 0.94 + 0.12 * fbm(q);
    }
    return s;
}

// What a camera ray sees when it hits nothing (the backdrop).
fn scene_background(rd: vec3<f32>) -> vec3<f32> {
    return P.backdrop.xyz * (0.6 + 0.8 * clamp(rd.z + 0.3, 0.0, 1.0));
}
