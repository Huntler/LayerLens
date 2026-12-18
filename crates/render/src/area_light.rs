//! The key light as a real area light (IMPROVEMENT.md R2): a rectangle at a distance, so light falls off with
//! distance and arrives at changing angles across the scene.
//!
//! The light sits at `distance` mm from the print's centre, in the direction of the user's azimuth and elevation
//! (Shift-drag still moves it). A `softbox` faces the print; a `window` is vertical, as in a wall. Its radiance is
//! normalised so a surface at the print's centre facing the light receives exactly `key`, as the old infinitely
//! distant light did; elsewhere it receives more or less.

use crate::Light;
use crate::camera::{add, cross, dot, normalize, scale, sub};
use crate::settings::LightManifest;

/// The kinds of area light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    /// A rectangle facing the print.
    Softbox,
    /// A vertical rectangle, as in a wall, facing the print horizontally.
    Window,
}

impl LightKind {
    /// Parses "softbox" or "window".
    pub fn parse(s: &str) -> Option<LightKind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "softbox" => Some(LightKind::Softbox),
            "window" => Some(LightKind::Window),
            _ => None,
        }
    }
}

/// The resolved key light rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaLight {
    /// Centre of the rectangle (mm).
    pub center: [f32; 3],
    /// Half-extent vector along the rectangle's width.
    pub u: [f32; 3],
    /// Half-extent vector along its height.
    pub v: [f32; 3],
    /// Unit normal of the emitting side.
    pub n: [f32; 3],
    /// Radiance scale: irradiance per unit `key` is `norm · mean(cosₗ · cosₛ / d²)` over the rectangle.
    pub norm: f32,
}

/// Grid size for the numerical integration over the rectangle.
const GRID: usize = 16;

impl AreaLight {
    /// The area light of a scene's `[light]` for the user's `light`, aimed at `target` (the print's centre);
    /// `None` when the scene uses the infinitely distant light (no `distance`).
    pub fn new(m: &LightManifest, light: &Light, target: [f32; 3]) -> Option<AreaLight> {
        let dist = m.distance.filter(|d| d.is_finite() && *d > 1.0)?;
        let size = m.size.unwrap_or([2.0 * m.angular_radius * dist; 2]).map(|s| s.max(1.0));
        let kind = m.kind.as_deref().and_then(LightKind::parse).unwrap_or(LightKind::Softbox);
        let dir = light.direction();
        let center = add(target, scale(dir, dist));
        let (n, ud, vd) = match kind {
            LightKind::Softbox => {
                let n = scale(dir, -1.0);
                let hint = if n[2].abs() > 0.99 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
                let ud = normalize(cross(hint, n));
                (n, ud, cross(n, ud))
            }
            LightKind::Window => {
                let h = [-dir[0], -dir[1], 0.0];
                let n = if dot(h, h) < 1e-8 { [1.0, 0.0, 0.0] } else { normalize(h) };
                ([n[0], n[1], 0.0], [-n[1], n[0], 0.0], [0.0, 0.0, 1.0])
            }
        };
        let mut a = AreaLight { center, u: scale(ud, 0.5 * size[0]), v: scale(vd, 0.5 * size[1]), n, norm: 1.0 };
        let to_light = normalize(sub(center, target));
        let e = a.integrate(target, |l| dot(l, to_light).max(0.0));
        a.norm = if e > 0.0 { 1.0 / e } else { 1.0 };
        Some(a)
    }

    /// mean over the rectangle of cosₗ · f(l) / d², with l the unit direction from `p` to the light point.
    fn integrate(&self, p: [f32; 3], f: impl Fn([f32; 3]) -> f32) -> f32 {
        let mut sum = 0.0;
        for i in 0..GRID {
            for j in 0..GRID {
                let (a, b) = ((i as f32 + 0.5) / GRID as f32 * 2.0 - 1.0, (j as f32 + 0.5) / GRID as f32 * 2.0 - 1.0);
                let y = add(self.center, add(scale(self.u, a), scale(self.v, b)));
                let dv = sub(y, p);
                let d2 = dot(dv, dv).max(1e-6);
                let l = scale(dv, 1.0 / d2.sqrt());
                let cl = (-dot(self.n, l)).max(0.0);
                sum += cl * f(l) / d2;
            }
        }
        sum / (GRID * GRID) as f32
    }

    /// Irradiance (in units of `key`) on an upward-facing surface at `p`, without shadows.
    pub fn flat_at(&self, p: [f32; 3]) -> f32 {
        self.norm * self.integrate(p, |l| l[2].max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(kind: &str) -> LightManifest {
        LightManifest { distance: Some(600.0), size: Some([400.0, 300.0]), kind: Some(kind.into()), ..Default::default() }
    }

    #[test]
    fn normalised_at_the_target_and_falls_off() {
        let light = Light::default();
        for kind in ["softbox", "window"] {
            let a = AreaLight::new(&manifest(kind), &light, [0.0; 3]).expect("area light");
            // Facing the light at the target: exactly `key`.
            let to = normalize(a.center);
            assert!((a.norm * a.integrate([0.0; 3], |l| dot(l, to).max(0.0)) - 1.0).abs() < 1e-4);
            // A flat top gets about sin(elevation) at the target, less farther from the light, more nearer.
            let flat = a.flat_at([0.0; 3]);
            assert!((flat - 40f32.to_radians().sin()).abs() < 0.12, "{kind}: {flat}");
            let dir = light.direction();
            let far = a.flat_at([-100.0 * dir[0], -100.0 * dir[1], 0.0]);
            let near = a.flat_at([100.0 * dir[0], 100.0 * dir[1], 0.0]);
            assert!(far < flat && flat < near, "{kind}: {far} {flat} {near}");
        }
        assert!(AreaLight::new(&LightManifest::default(), &light, [0.0; 3]).is_none());
    }
}
