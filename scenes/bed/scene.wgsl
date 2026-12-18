// Print bed (§8.3): a 256 × 256 mm plate at z = 0 with the print at its real G-code position, a dark frame around
// it and a soft dark enclosure behind (the gradient background).

const M_PLATE: u32 = 1u;
const M_FRAME: u32 = 2u;
const BED_SIZE: f32 = 256.0;

fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    var h = no_hit();
    let t = ray_plane_z(ro, rd, 0.0, tmax);
    if t < tmax {
        let p = ro + rd * t;
        h.t = t;
        h.n = vec3<f32>(0.0, 0.0, 1.0);
        h.mat = select(M_FRAME, M_PLATE, p.x >= 0.0 && p.x <= BED_SIZE && p.y >= 0.0 && p.y <= BED_SIZE);
    }
    return h;
}

fn scene_surface(p: vec3<f32>, n: vec3<f32>, m: u32) -> Surf {
    var s: Surf;
    s.n = n;
    s.cavity = 1.0;
    s.rough = 0.9;
    switch m {
        case M_PLATE: { return bed_plate(p, n, P.setting.y); }
        case M_FRAME: {
            s.albedo = vec3<f32>(0.012, 0.012, 0.013);
            s.rough = 0.6;
        }
        default: { s.albedo = vec3<f32>(0.5); }
    }
    return s;
}

fn scene_background(rd: vec3<f32>) -> vec3<f32> {
    let g = clamp(rd.z * 1.5 + 0.35, 0.0, 1.0);
    return P.backdrop.xyz * (0.5 + 1.2 * g);
}
