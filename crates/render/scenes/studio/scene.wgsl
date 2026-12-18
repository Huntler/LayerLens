// Studio (§8.1): a desk that fades into a dark backdrop over 260 mm from the print's centre.

const M_DESK: u32 = 1u;

fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    let t = ray_plane_z(ro, rd, 0.0, tmax);
    if t < tmax {
        h.t = t;
        h.n = vec3<f32>(0.0, 0.0, 1.0);
        h.mat = M_DESK;
    }
    return h;
}

fn scene_surface(p: vec3<f32>, n: vec3<f32>, m: u32) -> Surf {
    var s: Surf;
    s.n = n;
    s.cavity = 1.0;
    s.rough = 0.9;
    let q = p.xy - P.center.xy;
    switch m {
        case M_DESK: {
            let d = length(q);
            let k = exp(-d / 260.0);
            s.albedo = vec3<f32>(0.36, 0.34, 0.31) * k + P.backdrop.xyz * (1.0 - k);
            s.albedo *= 0.96 + 0.08 * fbm(q * 0.05);
        }
        default: { s.albedo = vec3<f32>(0.5); }
    }
    return s;
}

fn scene_background(rd: vec3<f32>) -> vec3<f32> {
    return P.backdrop.xyz;
}
