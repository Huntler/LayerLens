//! A CPU reference of the volume trace and the optics fold. Used for picking and tests; not a runtime fallback.

use layerlens_voxel::{self as voxel, Volume};

/// A CPU hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CpuHit {
    /// Ray distance.
    pub t: f32,
    /// World point.
    pub point: [f32; 3],
    /// Voxel cell (x, y, layer).
    pub cell: [i64; 3],
    /// Attribute.
    pub attr: u32,
}

fn layer_cell_bot(v: &Volume, l: usize) -> f32 {
    if l == 0 { v.z_bottom(0) } else { v.layers[l - 1][0] }
}

/// Traces a ray through solid voxels (box hits, no sub-voxel surface). `max_layer` and `hidden` clip like the GPU.
pub fn trace(v: &Volume, o: [f32; 3], d: [f32; 3], tmax: f32, max_layer: Option<u32>, hidden: u16) -> Option<CpuHit> {
    let nl = v.layers.len();
    if nl == 0 {
        return None;
    }
    let top_l = max_layer.map_or(nl - 1, |m| (m as usize).min(nl - 1));
    let bmin = [v.origin[0], v.origin[1], v.z_bottom(0)];
    let bmax = [v.origin[0] + v.dims[0] as f32 * v.r, v.origin[1] + v.dims[1] as f32 * v.r, v.layers[top_l][0]];
    let inv = d.map(|x| if x.abs() < 1e-12 { 1e12f32.copysign(x) } else { 1.0 / x });
    let mut t0 = 0f32;
    let mut t1 = tmax;
    for i in 0..3 {
        let a = (bmin[i] - o[i]) * inv[i];
        let b = (bmax[i] - o[i]) * inv[i];
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    }
    if t1 < t0 {
        return None;
    }
    let mut t = t0;
    let p = |t: f32| [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
    let q = p(t + 1e-5);
    let mut c = [
        (((q[0] - v.origin[0]) / v.r).floor() as i64).clamp(0, v.dims[0] as i64 - 1),
        (((q[1] - v.origin[1]) / v.r).floor() as i64).clamp(0, v.dims[1] as i64 - 1),
        (v.layers.partition_point(|l| l[0] < q[2]).min(nl - 1)) as i64,
    ];
    let step = d.map(|x| if x > 0.0 { 1i64 } else { -1 });
    for _ in 0..100_000 {
        if c[2] as usize <= top_l
            && let Some(a) = v.voxel(c[0], c[1], c[2])
            && a & voxel::SHELL == 0
            && hidden & (1 << ((a >> voxel::attr::FEATURE_SHIFT) & 15)) == 0
        {
            return Some(CpuHit { t, point: p(t), cell: c, attr: a });
        }
        let xn = v.origin[0] + (c[0] + (step[0] > 0) as i64) as f32 * v.r;
        let yn = v.origin[1] + (c[1] + (step[1] > 0) as i64) as f32 * v.r;
        let zn = if step[2] > 0 { v.layers[c[2] as usize][0] } else { layer_cell_bot(v, c[2] as usize) };
        let tx = (xn - o[0]) * inv[0];
        let ty = (yn - o[1]) * inv[1];
        let tz = (zn - o[2]) * inv[2];
        if tx <= ty && tx <= tz {
            t = tx;
            c[0] += step[0];
        } else if ty <= tz {
            t = ty;
            c[1] += step[1];
        } else {
            t = tz;
            c[2] += step[2];
        }
        if t > t1 || c.iter().zip([v.dims[0] as i64, v.dims[1] as i64, nl as i64]).any(|(&x, n)| x < 0 || x >= n) {
            return None;
        }
    }
    None
}

/// The front-lit colour of the solid column under voxel (x, y), from the top down (reference for the shader's
/// inward march on flat prints). Returns linear RGB.
pub fn column_color(v: &Volume, filaments: &[layerlens_optics::Filament], x: i64, y: i64, under: [f32; 3]) -> Option<[f32; 3]> {
    let mut stack = Vec::new();
    for z in 0..v.layers.len() {
        if let Some(a) = v.voxel(x, y, z as i64)
            && a & voxel::SHELL == 0
        {
            let f = (a & 15) as usize;
            stack.push((filaments.get(f)?, v.layers[z][1]));
        }
    }
    if stack.is_empty() {
        return None;
    }
    Some(layerlens_optics::column_color(&stack, under))
}

/// Reference of the shading model (§7.1, §8) for an unshadowed flat top with normal +Z: the displayed linear colour
/// of a surface with diffuse `albedo` and `roughness`, seen along `view` (unit vector from the surface to the eye),
/// under the studio key light and sky, after exposure normalisation (before the tone curve).
pub fn shade_flat_top(albedo: [f32; 3], roughness: f32, light: &crate::Light, view: [f32; 3]) -> [f32; 3] {
    shade_flat_top_with(albedo, roughness, light, view, false)
}

/// [`shade_flat_top`] with the non-metal environment reflections of R1 (`reflections`): the diffuse sky light
/// carries (1 − F) and the surface adds F times the sky it reflects (the sky seen along the mirror direction,
/// averaged by the rough lobe to the sky's mean upper-hemisphere colour).
pub fn shade_flat_top_with(albedo: [f32; 3], roughness: f32, light: &crate::Light, view: [f32; 3], reflections: bool) -> [f32; 3] {
    let l = light.clamped();
    let ld = l.direction();
    let el = l.elevation_deg.to_radians();
    let key = KeyAt { dir: ld, flat: ld[2].max(0.0), flat_center: el.sin().max(0.05) };
    shade_flat_top_lit(albedo, roughness, view, reflections, &key)
}

/// The key light as seen from one point of a flat top (see [`key_at`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyAt {
    /// Unit direction towards the light (its centre, for an area light).
    pub dir: [f32; 3],
    /// Irradiance on the flat top at this point, in units of the key radiance.
    pub flat: f32,
    /// The same at the print's centre (exposure is normalised there), at least 0.05.
    pub flat_center: f32,
}

/// The key light of a scene's `[light]` at point `p` of a flat top, for a print centred on `center`: the area
/// light with its distance falloff (R2), or the infinitely distant light.
pub fn key_at(m: &crate::settings::LightManifest, light: &crate::Light, center: [f32; 3], p: [f32; 3]) -> KeyAt {
    let l = light.clamped();
    match crate::AreaLight::new(m, &l, center) {
        Some(a) => {
            KeyAt { dir: crate::camera::normalize(crate::camera::sub(a.center, p)), flat: a.flat_at(p), flat_center: a.flat_at(center).max(0.05) }
        }
        None => {
            let ld = l.direction();
            KeyAt { dir: ld, flat: ld[2].max(0.0), flat_center: l.elevation_deg.to_radians().sin().max(0.05) }
        }
    }
}

/// [`shade_flat_top_with`] for a key light given as a [`KeyAt`] (under the default studio light colours).
pub fn shade_flat_top_lit(albedo: [f32; 3], roughness: f32, view: [f32; 3], reflections: bool, key_at: &KeyAt) -> [f32; 3] {
    let key = [2.2f32, 2.1, 1.95];
    let horizon = [0.62f32, 0.58, 0.52];
    let zenith = [0.78f32, 0.82, 0.88];
    let ld = key_at.dir;
    let n = [0.0, 0.0, 1.0];
    let v = view;
    let hv = crate::camera::normalize(crate::camera::add(v, ld));
    let a = (roughness * roughness).max(1e-3);
    let dot = crate::camera::dot;
    let (nh, nv, nl, vh) = (dot(n, hv).max(0.0), dot(n, v).max(1e-4), dot(n, ld).max(0.0), dot(v, hv).max(0.0));
    let a2 = a * a;
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let d = a2 / (std::f32::consts::PI * dd * dd);
    let k = (roughness + 1.0).powi(2) / 8.0;
    let g = (nv / (nv * (1.0 - k) + k)) * (nl.max(1e-4) / (nl.max(1e-4) * (1.0 - k) + k));
    let f = 0.04 + 0.96 * (1.0 - vh).powi(5);
    let spec = std::f32::consts::PI * d * g * f / (4.0 * nv * nl.max(1e-4));
    let fv = 0.04 + 0.96 * (1.0 - nv).powi(5);
    [0, 1, 2].map(|i| {
        let flat = key[i] * key_at.flat_center + horizon[i] + 0.8 * (zenith[i] - horizon[i]);
        let sky = horizon[i] + 0.8 * (zenith[i] - horizon[i]);
        let ambient = if reflections { albedo[i] * sky * (1.0 - fv) + fv * sky } else { albedo[i] * sky };
        ((albedo[i] * (1.0 - f) + spec) * key[i] * key_at.flat + ambient) / flat
    })
}
