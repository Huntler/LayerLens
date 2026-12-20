// Custom: the splats of an imported capture. The capture carries its own light; the print adds its shadow.

fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {
    let p = vec4<f32>(ro - vec3<f32>(print_center().xy, 0.0), 1.0);
    let o = vec3<f32>(dot(scene_params[0], p), dot(scene_params[1], p), dot(scene_params[2], p));
    let d = vec3<f32>(dot(scene_params[0].xyz, rd), dot(scene_params[1].xyz, rd), dot(scene_params[2].xyz, rd));
    return splat_trace(o, d, tmax);
}

fn scene_surface(p: vec3<f32>, n: vec3<f32>, m: u32) -> Surf {
    var s: Surf;
    s.n = n;
    s.cavity = 1.0;
    s.rough = 1.0;
    s.albedo = splat_color(m);
    return s;
}

fn scene_background(rd: vec3<f32>) -> vec3<f32> {
    return P.backdrop.xyz;
}
