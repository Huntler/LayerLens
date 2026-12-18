//! The orbit camera.

use layerlens_toolpath::Bounds;

use crate::{LensModel, SettingDef};

/// An orbit camera around the print's bounding-box centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Yaw in radians.
    pub yaw: f32,
    /// Pitch in radians, clamped to ±1.45.
    pub pitch: f32,
    /// Zoom factor on the fitted focal length, 0.15–30.
    pub zoom: f32,
    /// Screen-space pan in points.
    pub pan: [f32; 2],
}

impl Default for Camera {
    fn default() -> Self {
        Camera { yaw: 0.55, pitch: 0.42, zoom: 1.3, pan: [0.0; 2] }
    }
}

/// A camera resolved for an image size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraFrame {
    /// Eye position.
    pub eye: [f32; 3],
    /// Forward unit vector.
    pub fwd: [f32; 3],
    /// Right unit vector.
    pub right: [f32; 3],
    /// Up unit vector.
    pub up: [f32; 3],
    /// Focal length in pixels.
    pub focal: f32,
    /// Principal point in pixels.
    pub principal: [f32; 2],
    /// Orbit target.
    pub target: [f32; 3],
    /// Radial distortion coefficient (0 = none).
    pub k1: f32,
    /// Half the image diagonal in pixels (the distortion radius unit).
    pub half_diag: f32,
}

/// Changes to a still's framing that a look asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    /// Output size in pixels.
    pub size: [u32; 2],
    /// Camera roll in radians.
    pub roll: f32,
    /// The pixel the print's centre is aimed at, if off-centre.
    pub aim: Option<[f32; 2]>,
}

pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub(crate) fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub(crate) fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-12);
    scale(a, 1.0 / l)
}

impl Camera {
    /// Pitch limit.
    pub const MAX_PITCH: f32 = 1.45;

    /// The hero camera of a setting.
    pub fn hero_for(def: &SettingDef) -> Camera {
        let c = &def.manifest.camera;
        Camera { yaw: c.yaw, pitch: c.pitch, zoom: c.zoom, pan: [0.0; 2] }.clamped()
    }

    /// The hero camera for a scene's current setting.
    pub fn hero(scene: &crate::Scene) -> Camera {
        Camera::hero_for(&scene.setting().def)
    }

    /// The camera with pitch and zoom clamped.
    pub fn clamped(self) -> Camera {
        Camera { yaw: self.yaw, pitch: self.pitch.clamp(-Camera::MAX_PITCH, Camera::MAX_PITCH), zoom: self.zoom.clamp(0.15, 30.0), pan: self.pan }
    }

    fn basis(yaw: f32, pitch: f32, target: [f32; 3], dist: f32) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        let dir = [pitch.cos() * yaw.sin(), -pitch.cos() * yaw.cos(), pitch.sin()];
        let eye = add(target, scale(dir, dist));
        let fwd = scale(dir, -1.0);
        let hint = if pitch.abs() > 1.4 { [yaw.sin() * -pitch.signum(), yaw.cos() * pitch.signum(), 0.0] } else { [0.0, 0.0, 1.0] };
        let hint = if pitch.abs() > 1.4 { normalize(hint) } else { hint };
        let right = normalize(cross(fwd, hint));
        let up = cross(right, fwd);
        (eye, fwd, right, up)
    }

    /// Resolves the camera for an image of `size` pixels. `bounds` are the print's framing bounds, `def` selects
    /// the default angle the focal length is fitted at, `points_to_px` converts the pan to pixels.
    pub fn frame(&self, bounds: &Bounds, def: &SettingDef, size: [u32; 2], points_to_px: f32) -> CameraFrame {
        self.frame_lens(bounds, def, size, points_to_px, LensModel::None)
    }

    /// Like [`Camera::frame`] through a lens model: the focal length is the lens's (full-frame equivalent) and zoom
    /// moves the camera instead, so framing matches the pinhole camera while perspective follows the lens.
    pub fn frame_lens(&self, bounds: &Bounds, def: &SettingDef, size: [u32; 2], points_to_px: f32, lens: LensModel) -> CameraFrame {
        let c = self.clamped();
        // A scene can ask to frame at least a minimum box (the book: a bookmark), so small prints still show it.
        let grown;
        let bounds = if let Some([mx, my]) = def.manifest.camera.frame_min {
            let ctr = bounds.center();
            let s = bounds.size();
            let hx = s[0].max(mx) * 0.5;
            let hy = s[1].max(my) * 0.5;
            grown = Bounds { min: [ctr[0] - hx, ctr[1] - hy, bounds.min[2]], max: [ctr[0] + hx, ctr[1] + hy, bounds.max[2]] };
            &grown
        } else {
            bounds
        };
        let target = bounds.center();
        let s = bounds.size();
        let dist = 2.2 * s[0].max(s[1]).max(s[2] * 0.6).max(5.0);
        let (w, h) = (size[0].max(1) as f32, size[1].max(1) as f32);
        // Fit the focal length so the box fills 86% of the view from the default angle.
        let hero = Camera::hero_for(def);
        let (heye, hf, hr, hu) = Camera::basis(hero.yaw, hero.pitch, target, dist);
        let mut mx = 1e-4f32;
        let mut my = 1e-4f32;
        for i in 0..8 {
            let p = [
                if i & 1 == 0 { bounds.min[0] } else { bounds.max[0] },
                if i & 2 == 0 { bounds.min[1] } else { bounds.max[1] },
                if i & 4 == 0 { bounds.min[2] } else { bounds.max[2] },
            ];
            let v = sub(p, heye);
            let z = dot(v, hf).max(1e-3);
            mx = mx.max((dot(v, hr) / z).abs());
            my = my.max((dot(v, hu) / z).abs());
        }
        let fit = 0.86 * (w * 0.5 / mx).min(h * 0.5 / my);
        let half_diag = 0.5 * (w * w + h * h).sqrt();
        let (focal, dist) = match lens.focal_mm() {
            // Full-frame equivalent: the image diagonal spans the 43.27 mm sensor diagonal.
            Some(f) => {
                let f_px = 2.0 * half_diag * f / 43.267;
                (f_px, dist * f_px / (fit * c.zoom))
            }
            None => (fit * c.zoom, dist),
        };
        let (eye, fwd, right, up) = Camera::basis(c.yaw, c.pitch, target, dist);
        CameraFrame {
            eye,
            fwd,
            right,
            up,
            focal,
            principal: [w * 0.5 + c.pan[0] * points_to_px, h * 0.5 + c.pan[1] * points_to_px],
            target,
            k1: lens.k1(),
            half_diag,
        }
    }
}

/// Rotates `v` about the unit axis `k` by `angle` radians (Rodrigues).
fn rotate(v: [f32; 3], k: [f32; 3], angle: f32) -> [f32; 3] {
    let (s, c) = angle.sin_cos();
    add(add(scale(v, c), scale(cross(k, v), s)), scale(k, dot(k, v) * (1.0 - c)))
}

impl CameraFrame {
    /// The camera rolled about its view axis by `angle` radians (positive = counter-clockwise in the image), as a
    /// hand-held camera that isn't held level.
    pub fn rolled(self, angle: f32) -> CameraFrame {
        if angle == 0.0 {
            return self;
        }
        CameraFrame { right: rotate(self.right, self.fwd, angle), up: rotate(self.up, self.fwd, angle), ..self }
    }

    /// The camera turned (from the same eye point) so world point `p` lands on pixel `px`, e.g. a rule-of-thirds
    /// point. The perspective stays a real camera's; nothing is shifted or cropped. Returns `self` when `p` is
    /// behind the camera.
    pub fn aimed(self, p: [f32; 3], px: [f32; 2]) -> CameraFrame {
        let mut f = self;
        for _ in 0..4 {
            let Some(q) = f.project(p) else { return self };
            // The angles of the current and the wanted pixel from the principal point, about up and right.
            let ang = |a: f32| (a / f.focal).atan();
            let dyaw = ang(q[0] - f.principal[0]) - ang(px[0] - f.principal[0]);
            let dpitch = ang(q[1] - f.principal[1]) - ang(px[1] - f.principal[1]);
            // Turn right by dyaw (about −up), then down by dpitch (about −right).
            let (fwd, right) = (rotate(f.fwd, scale(f.up, -1.0), dyaw), rotate(f.right, scale(f.up, -1.0), dyaw));
            let up = f.up;
            let (fwd, up) = (rotate(fwd, scale(right, -1.0), dpitch), rotate(up, scale(right, -1.0), dpitch));
            f = CameraFrame { fwd: normalize(fwd), right: normalize(right), up: normalize(up), ..f };
        }
        f
    }

    /// The primary ray (origin, unit direction) through pixel coordinates `px`.
    pub fn ray(&self, px: [f32; 2]) -> ([f32; 3], [f32; 3]) {
        let mut d = [px[0] - self.principal[0], px[1] - self.principal[1]];
        if self.k1 != 0.0 {
            // Undistort: solve r_d = r_u (1 + k1 r_u²) for r_u.
            let rd = (d[0] * d[0] + d[1] * d[1]).sqrt() / self.half_diag;
            if rd > 1e-6 {
                let mut ru = rd;
                for _ in 0..6 {
                    ru = rd / (1.0 + self.k1 * ru * ru);
                }
                d = [d[0] * ru / rd, d[1] * ru / rd];
            }
        }
        let x = d[0] / self.focal;
        let y = -d[1] / self.focal;
        (self.eye, normalize(add(self.fwd, add(scale(self.right, x), scale(self.up, y)))))
    }

    /// Projects a world point to pixel coordinates (None when behind the camera).
    pub fn project(&self, p: [f32; 3]) -> Option<[f32; 2]> {
        let v = sub(p, self.eye);
        let z = dot(v, self.fwd);
        if z <= 1e-4 {
            return None;
        }
        let mut d = [dot(v, self.right) / z * self.focal, -dot(v, self.up) / z * self.focal];
        if self.k1 != 0.0 {
            let ru2 = (d[0] * d[0] + d[1] * d[1]) / (self.half_diag * self.half_diag);
            let f = 1.0 + self.k1 * ru2;
            d = [d[0] * f, d[1] * f];
        }
        Some([self.principal[0] + d[0], self.principal[1] + d[1]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio() -> std::sync::Arc<SettingDef> {
        crate::Setting::studio().def
    }

    #[test]
    fn hero_frames_the_box() {
        let b = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 20.0, 20.0] };
        let f = Camera { zoom: 1.0, ..Camera::hero_for(&studio()) }.frame(&b, &studio(), [800, 600], 1.0);
        let mut mn = [f32::MAX; 2];
        let mut mx = [f32::MIN; 2];
        for i in 0..8 {
            let p = [if i & 1 == 0 { 0.0 } else { 20.0 }, if i & 2 == 0 { 0.0 } else { 20.0 }, if i & 4 == 0 { 0.0 } else { 20.0 }];
            let q = f.project(p).expect("in front");
            mn = [mn[0].min(q[0]), mn[1].min(q[1])];
            mx = [mx[0].max(q[0]), mx[1].max(q[1])];
        }
        assert!(mn[0] >= -1.0 && mx[0] <= 801.0 && mn[1] >= -1.0 && mx[1] <= 601.0);
        let fill = ((mx[0] - mn[0]) / 800.0).max((mx[1] - mn[1]) / 600.0);
        assert!(fill > 0.6, "fill {fill}");
        let (_, d) = f.ray([400.0, 300.0]);
        assert!((dot(d, f.fwd) - 1.0).abs() < 1e-4);
        // Aiming puts the target on the wanted pixel; rolling keeps the view axis.
        let aim = f.aimed(f.target, [800.0 / 3.0, 600.0 * 2.0 / 3.0]);
        let q = aim.project(f.target).expect("in front");
        assert!((q[0] - 800.0 / 3.0).abs() < 0.5 && (q[1] - 400.0).abs() < 0.5, "{q:?}");
        let r = f.rolled(0.03);
        assert!((dot(r.fwd, f.fwd) - 1.0).abs() < 1e-6 && (dot(r.right, r.up)).abs() < 1e-5);
        let side = r.project([f.target[0] + 5.0 * f.right[0], f.target[1] + 5.0 * f.right[1], f.target[2] + 5.0 * f.right[2]]).expect("in front");
        let level = f.project([f.target[0] + 5.0 * f.right[0], f.target[1] + 5.0 * f.right[1], f.target[2] + 5.0 * f.right[2]]).expect("in front");
        assert!((level[1] - side[1]).abs() > 1.0, "a point on the horizon line moves vertically when rolled: {level:?} {side:?}");
        // A distorted lens: project and ray are inverse to each other.
        let fl = Camera::hero_for(&studio()).frame_lens(&b, &studio(), [800, 600], 1.0, LensModel::Mm23);
        for p in [[0.0, 0.0, 0.0], [20.0, 20.0, 20.0], [0.0, 20.0, 10.0]] {
            let q = fl.project(p).expect("in front");
            let (o, d) = fl.ray(q);
            let v = normalize(sub(p, o));
            assert!(dot(v, d) > 0.99999, "{p:?}");
        }
    }
}
