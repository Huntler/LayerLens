//! The CPU develop stage: a linear still in, a photo-like RGBA8 image out (see the module docs of [`super`]).

use rayon::prelude::*;

#[cfg(test)]
use super::Looks;
use super::{CLEAN_SHOULDER, Develop, GlareParams, LensParams, NoiseParams, ProcessingParams, ToneParams};
use crate::Image;
use crate::viewport::LinearImage;

type Rgb = [f32; 3];

fn lum(c: Rgb) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Develops a linear still with a look: the CPU counterpart of the GPU develop pass (see the module docs).
pub fn develop(img: &LinearImage, d: &Develop) -> Image {
    let (w, h) = (img.width as usize, img.height as usize);
    let s = if d.strength.is_finite() { d.strength.clamp(0.0, 1.0) } else { 1.0 };
    let look = &d.look;
    let geo = Geometry::new(img);
    let ev = 2f32.powf((look.tone.exposure_ev * s).clamp(-4.0, 4.0));
    let mut px: Vec<Rgb> = img.rgb.par_iter().map(|c| c.map(|v| v * ev)).collect();
    let shake = (look.frame.shake * s).max(0.0) * geo.diag;
    if shake > 0.25 {
        px = motion_blur(&px, &geo, shake, seed_hash(d.seed ^ 0x51ab));
    }
    lens_defects(&mut px, &geo, &look.lens, s);
    optics(&mut px, w, h, &look.glare, s);
    let sigma = NoiseModel::new(&look.noise, s);
    if sigma.active() {
        add_noise(&mut px, w, &sigma, d.seed);
    }
    let gains = wb_gains(look.tone.white_balance_k * s, look.tone.tint * s);
    px.par_iter_mut().for_each(|c| *c = [c[0] * gains[0], c[1] * gains[1], c[2] * gains[2]]);
    if sigma.active() && (look.noise.smooth_luma > 0.0 || look.noise.smooth_chroma > 0.0) {
        px = smooth(&px, w, h, &sigma, [look.noise.smooth_luma * s, look.noise.smooth_chroma * s]);
    }
    local_tone(&mut px, &geo, &look.processing, s);
    let curve = Curve::new(&look.tone, s);
    let sat = (look.tone.saturation_knee.max(1e-3), look.tone.saturation_compress.max(0.0) * s);
    // Display-referred (sRGB-encoded) values from here on: phones sharpen and compress the encoded image.
    let mut enc: Vec<Rgb> = px
        .par_iter()
        .map(|&c| {
            let t = curve.apply(c);
            let t = if sat.1 > 0.0 { compress_saturation(t, sat.0, sat.1) } else { t };
            t.map(srgb_encode)
        })
        .collect();
    sharpen(&mut enc, &geo, &look.processing, s);
    let mut pixels = vec![0u8; w * h * 4];
    pixels.par_chunks_mut(4).zip(enc.par_iter()).for_each(|(out, c)| {
        for i in 0..3 {
            out[i] = (c[i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
        out[3] = 255;
    });
    let mut out = Image { width: img.width, height: img.height, pixels, metadata: img.metadata.clone() };
    if s > 0.0 && look.processing.jpeg_quality > 0 {
        jpeg_roundtrip(&mut out, look.processing.jpeg_quality.min(100));
    }
    out
}

/// The image geometry the lens effects need: size, optical centre, focal length (pixels), half diagonal.
struct Geometry {
    w: usize,
    h: usize,
    center: [f32; 2],
    focal: f32,
    diag: f32,
}

impl Geometry {
    fn new(img: &LinearImage) -> Geometry {
        let (w, h) = (img.width as usize, img.height as usize);
        let diag = ((w * w + h * h) as f32).sqrt();
        let focal = if img.focal_px.is_finite() && img.focal_px > 0.0 { img.focal_px } else { diag };
        Geometry { w, h, center: img.center, focal, diag }
    }
    /// Radius from the centre, normalised to the half diagonal (1 at a centred image's corners).
    fn radius(&self, x: f32, y: f32) -> f32 {
        let (dx, dy) = (x - self.center[0], y - self.center[1]);
        (dx * dx + dy * dy).sqrt() / (0.5 * self.diag)
    }
}

/// Bilinear sample with clamped edges.
fn sample(px: &[Rgb], g: &Geometry, x: f32, y: f32) -> Rgb {
    let xf = x.clamp(0.0, (g.w - 1) as f32);
    let yf = y.clamp(0.0, (g.h - 1) as f32);
    let (x0, y0) = (xf.floor() as usize, yf.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(g.w - 1), (y0 + 1).min(g.h - 1));
    let (ax, ay) = (xf - x0 as f32, yf - y0 as f32);
    let at = |x: usize, y: usize| px[y * g.w + x];
    let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    [0, 1, 2].map(|i| mix(mix(a[i], b[i], ax), mix(c[i], d[i], ax), ay))
}

// ---- Framing (P6) and lens defects (P4) ----

/// A hand-held blur trail of `len` pixels: a slightly curved path in a direction picked from `h`.
fn motion_blur(px: &[Rgb], g: &Geometry, len: f32, h: u32) -> Vec<Rgb> {
    let ang = (h & 0xffff) as f32 / 65536.0 * std::f32::consts::PI;
    let (dx, dy) = (ang.cos(), ang.sin());
    let bend = 0.25 * len * (((h >> 16) & 0xff) as f32 / 255.0 - 0.5);
    let n = (len.ceil() as usize * 2 + 1).clamp(3, 64);
    let taps: Vec<[f32; 2]> = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32 - 0.5;
            // Along the trail, with a sideways bow (the hand turns as it moves).
            [dx * t * len - dy * bend * (1.0 - 4.0 * t * t), dy * t * len + dx * bend * (1.0 - 4.0 * t * t)]
        })
        .collect();
    let mut out = vec![[0f32; 3]; px.len()];
    out.par_chunks_mut(g.w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let mut acc = [0f32; 3];
            for t in &taps {
                let c = sample(px, g, x as f32 + t[0], y as f32 + t[1]);
                acc = [acc[0] + c[0], acc[1] + c[1], acc[2] + c[2]];
            }
            *o = acc.map(|v| v / taps.len() as f32);
        }
    });
    out
}

/// Colour fringing, corner softness and cos⁴ vignetting.
fn lens_defects(px: &mut [Rgb], g: &Geometry, l: &LensParams, s: f32) {
    let ca = (l.chromatic_aberration * s).clamp(-0.02, 0.02);
    let soft = (l.corner_softness * s).max(0.0) * g.diag;
    if soft > 0.2 {
        let blurred = gaussian(px, g.w, g.h, soft);
        px.par_chunks_mut(g.w).enumerate().for_each(|(y, row)| {
            for (x, c) in row.iter_mut().enumerate() {
                let r = g.radius(x as f32 + 0.5, y as f32 + 0.5);
                let t = (r * r).min(1.0);
                let b = blurred[y * g.w + x];
                *c = [0, 1, 2].map(|i| mix(c[i], b[i], t));
            }
        });
    }
    if ca != 0.0 {
        let src = px.to_vec();
        px.par_chunks_mut(g.w).enumerate().for_each(|(y, row)| {
            for (x, c) in row.iter_mut().enumerate() {
                let (dx, dy) = (x as f32 + 0.5 - g.center[0], y as f32 + 0.5 - g.center[1]);
                // Red is magnified (sampled closer to the centre), blue shrunk.
                let at = |m: f32| sample(&src, g, g.center[0] + dx / m - 0.5, g.center[1] + dy / m - 0.5);
                *c = [at(1.0 + ca)[0], c[1], at(1.0 - ca)[2]];
            }
        });
    }
    let vig = (l.vignette * s).clamp(0.0, 1.0);
    if vig > 0.0 {
        px.par_chunks_mut(g.w).enumerate().for_each(|(y, row)| {
            for (x, c) in row.iter_mut().enumerate() {
                let (dx, dy) = (x as f32 + 0.5 - g.center[0], y as f32 + 0.5 - g.center[1]);
                let cos2 = g.focal * g.focal / (g.focal * g.focal + dx * dx + dy * dy);
                let f = mix(1.0, cos2 * cos2, vig);
                *c = c.map(|v| v * f);
            }
        });
    }
}

// ---- Phone processing (P5) ----

/// Local tone mapping: each pixel is scaled by (surroundings / 18 % grey)^−amount, so dark areas lift and bright
/// ones hold, relative to a wide blur of the brightness.
fn local_tone(px: &mut [Rgb], g: &Geometry, p: &ProcessingParams, s: f32) {
    let amount = (p.local_tone * s).clamp(0.0, 1.0);
    if amount <= 0.0 {
        return;
    }
    let radius = if p.local_tone_radius > 0.0 { p.local_tone_radius } else { 0.03 };
    let l: Vec<Rgb> = px.par_iter().map(|c| [lum(*c).max(1e-5).ln(); 3]).collect();
    let base = gaussian(&l, g.w, g.h, radius * g.diag);
    px.par_iter_mut().zip(base.par_iter()).for_each(|(c, b)| {
        let gain = ((0.18f32.ln() - b[0]) * amount).exp().clamp(0.4, 3.0);
        *c = c.map(|v| v * gain);
    });
}

/// Unsharp mask on brightness, in display (encoded) values.
fn sharpen(enc: &mut [Rgb], g: &Geometry, p: &ProcessingParams, s: f32) {
    let amount = (p.sharpen * s).max(0.0);
    if amount <= 0.0 {
        return;
    }
    let sigma = if p.sharpen_radius > 0.0 { p.sharpen_radius } else { 1.2 };
    let y: Vec<Rgb> = enc.par_iter().map(|c| [lum(*c); 3]).collect();
    let blurred = gaussian(&y, g.w, g.h, sigma);
    enc.par_iter_mut().zip(y.par_iter().zip(blurred.par_iter())).for_each(|(c, (y, b))| {
        let d = amount * (y[0] - b[0]);
        *c = c.map(|v| v + d);
    });
}

/// Compresses to JPEG at `quality` and decodes again, so the saved image carries the artefacts.
fn jpeg_roundtrip(img: &mut Image, quality: u8) {
    use image::ImageEncoder;
    let rgb: Vec<u8> = img.pixels.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut bytes = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality.max(1));
    if enc.write_image(&rgb, img.width, img.height, image::ExtendedColorType::Rgb8).is_err() {
        log::warn!("JPEG compression failed; keeping the uncompressed image");
        return;
    }
    match image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg) {
        Ok(d) => {
            let d = d.to_rgba8();
            if d.width() == img.width && d.height() == img.height {
                img.pixels = d.into_raw();
            }
        }
        Err(e) => log::warn!("JPEG decoding failed ({e}); keeping the uncompressed image"),
    }
}

// ---- Optics (P2) ----

fn optics(px: &mut [Rgb], w: usize, h: usize, g: &GlareParams, s: f32) {
    let diag = ((w * w + h * h) as f32).sqrt();
    let glow = (g.glow * s).clamp(0.0, 0.5);
    let radii: Vec<f32> = g.glow_radii.iter().copied().filter(|r| r.is_finite() && *r > 0.0).collect();
    if glow > 0.0 && !radii.is_empty() {
        let mut sum = vec![[0f32; 3]; px.len()];
        for r in &radii {
            let b = gaussian(px, w, h, r * diag);
            sum.par_iter_mut().zip(b.par_iter()).for_each(|(a, b)| *a = [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
        }
        let k = glow / radii.len() as f32;
        px.par_iter_mut().zip(sum.par_iter()).for_each(|(c, b)| *c = [0, 1, 2].map(|i| c[i] * (1.0 - glow) + b[i] * k));
    }
    let hal = (g.halation * s).max(0.0);
    if hal > 0.0 {
        let t = g.halation_threshold;
        let bright: Vec<Rgb> = px.par_iter().map(|c| [(lum(*c) - t).max(0.0); 3]).collect();
        let b = gaussian(&bright, w, h, 0.003 * diag);
        px.par_iter_mut().zip(b.par_iter()).for_each(|(c, b)| *c = [c[0] + hal * b[0], c[1] + hal * 0.3 * b[0], c[2] + hal * 0.08 * b[0]]);
    }
    let veil = (g.veil * s).clamp(0.0, 0.5);
    if veil > 0.0 {
        let n = px.len().max(1) as f64;
        let mean = px.par_iter().map(|c| [c[0] as f64, c[1] as f64, c[2] as f64]).reduce(|| [0.0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
        let mean = mean.map(|m| (m / n) as f32);
        px.par_iter_mut().for_each(|c| *c = [0, 1, 2].map(|i| c[i] * (1.0 - veil) + mean[i] * veil));
    }
}

/// A Gaussian blur of σ pixels (three box passes per axis), clamped at the edges.
fn gaussian(src: &[Rgb], w: usize, h: usize, sigma: f32) -> Vec<Rgb> {
    let r = sigma.round().max(1.0) as usize;
    let mut a = src.to_vec();
    for _ in 0..3 {
        box_rows(&mut a, w, r);
    }
    let mut t = transpose(&a, w, h);
    for _ in 0..3 {
        box_rows(&mut t, h, r);
    }
    transpose(&t, h, w)
}

fn box_rows(img: &mut [Rgb], w: usize, r: usize) {
    img.par_chunks_mut(w).for_each(|row| {
        let src = row.to_vec();
        let n = src.len() as isize;
        let at = |i: isize| src[i.clamp(0, n - 1) as usize];
        let norm = 1.0 / (2 * r + 1) as f32;
        let mut acc = [0f32; 3];
        for i in -(r as isize)..=(r as isize) {
            let c = at(i);
            acc = [acc[0] + c[0], acc[1] + c[1], acc[2] + c[2]];
        }
        for (x, out) in row.iter_mut().enumerate() {
            *out = acc.map(|v| v * norm);
            let add = at(x as isize + r as isize + 1);
            let sub = at(x as isize - r as isize);
            acc = [0, 1, 2].map(|i| acc[i] + add[i] - sub[i]);
        }
    });
}

fn transpose(src: &[Rgb], w: usize, h: usize) -> Vec<Rgb> {
    let mut out = vec![[0f32; 3]; src.len()];
    out.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
        for (y, o) in col.iter_mut().enumerate() {
            *o = src[y * w + x];
        }
    });
    out
}

// ---- Noise (P1) ----

/// The per-pixel noise level of a look at a strength.
struct NoiseModel {
    /// Shot variance per unit signal.
    shot: f32,
    /// Read σ.
    read: f32,
    chroma: f32,
}

impl NoiseModel {
    fn new(n: &NoiseParams, s: f32) -> NoiseModel {
        let k = (n.iso / 100.0).max(0.0);
        // Strength scales the noise amplitude (σ), so the variance scales with s².
        NoiseModel { shot: n.shot.max(0.0) * k * s * s, read: n.read.max(0.0) * k * s, chroma: n.chroma.clamp(0.0, 1.0) }
    }
    fn active(&self) -> bool {
        self.shot > 0.0 || self.read > 0.0
    }
    /// σ at a linear signal level.
    fn sigma(&self, signal: f32) -> f32 {
        (self.shot * signal.max(0.0) + self.read * self.read).sqrt()
    }
}

/// A well-mixed hash of a seed (also picks the framing choices in [`Develop::framing`]).
pub(crate) fn seed_hash(seed: u32) -> u32 {
    hash(seed.wrapping_add(0x7f4a_7c15))
}

fn hash(mut v: u32) -> u32 {
    v = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let w = ((v >> ((v >> 28) + 4)) ^ v).wrapping_mul(277_803_737);
    (w >> 22) ^ w
}

/// Four independent standard normal numbers for a pixel, from the seed alone (no thread or order dependence).
fn normals(seed: u32, i: usize) -> [f32; 4] {
    let base = hash(seed ^ hash(i as u32 ^ hash(((i as u64) >> 32) as u32 + 0x9e37)));
    let u = [1u32, 2, 3, 4].map(|k| ((hash(base.wrapping_add(k.wrapping_mul(0x632b_e5ab))) >> 8) as f32 + 0.5) / 16_777_216.0);
    let (r0, r1) = ((-2.0 * u[0].ln()).sqrt(), (-2.0 * u[2].ln()).sqrt());
    let (a0, a1) = (std::f32::consts::TAU * u[1], std::f32::consts::TAU * u[3]);
    [r0 * a0.cos(), r0 * a0.sin(), r1 * a1.cos(), r1 * a1.sin()]
}

fn add_noise(px: &mut [Rgb], w: usize, m: &NoiseModel, seed: u32) {
    px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, c) in row.iter_mut().enumerate() {
            let n = normals(seed, y * w + x);
            let l = lum(*c);
            // Colour noise is strongest in the shadows.
            let shadow = 1.0 - smoothstep(0.0, 0.12, l);
            let wc = (m.chroma * (1.0 + shadow)).min(1.0);
            let (a, b) = ((1.0 - wc).sqrt(), wc.sqrt());
            for i in 0..3 {
                c[i] += m.sigma(c[i]) * (a * n[0] + b * n[i + 1]);
            }
        }
    });
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Phone-style noise reduction: a luma-guided bilateral filter; brightness takes `amount[0]` of the filtered
/// result (5 × 5), colour takes `amount[1]` of a wider (9 × 9, stride 2) filtered result.
fn smooth(px: &[Rgb], w: usize, h: usize, m: &NoiseModel, amount: [f32; 2]) -> Vec<Rgb> {
    let fine = bilateral(px, w, h, m, 1);
    let wide = bilateral(&fine, w, h, m, 2);
    px.par_iter()
        .zip(fine.par_iter().zip(wide.par_iter()))
        .map(|(&c, (&f, &g))| {
            let (yc, yf, yg) = (lum(c), lum(f), lum(g));
            let y = mix(yc, yf, amount[0].clamp(0.0, 1.0));
            [0, 1, 2].map(|i| y + mix(c[i] - yc, g[i] - yg, amount[1].clamp(0.0, 1.0)))
        })
        .collect()
}

fn bilateral(px: &[Rgb], w: usize, h: usize, m: &NoiseModel, stride: isize) -> Vec<Rgb> {
    const K: [f32; 5] = [0.3, 0.75, 1.0, 0.75, 0.3];
    let mut out = vec![[0f32; 3]; px.len()];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let c = px[y * w + x];
            let lc = lum(c);
            let sr = 2.5 * m.sigma(lc) + 1e-4;
            let mut acc = [0f32; 3];
            let mut wsum = 0.0;
            for (j, kj) in K.iter().enumerate() {
                let qy = (y as isize + (j as isize - 2) * stride).clamp(0, h as isize - 1) as usize;
                for (i, ki) in K.iter().enumerate() {
                    let qx = (x as isize + (i as isize - 2) * stride).clamp(0, w as isize - 1) as usize;
                    let q = px[qy * w + qx];
                    let d = (lum(q) - lc) / sr;
                    let wt = kj * ki * (-0.5 * d * d).exp();
                    acc = [acc[0] + wt * q[0], acc[1] + wt * q[1], acc[2] + wt * q[2]];
                    wsum += wt;
                }
            }
            *o = acc.map(|v| v / wsum);
        }
    });
    out
}

// ---- Tone and colour (P3) ----

/// Linear sRGB of a blackbody at `t` kelvin, normalised to luminance 1 (a fit of the Planckian locus).
fn blackbody(t: f32) -> Rgb {
    let t = t.clamp(1500.0, 20000.0) / 100.0;
    let r = if t <= 66.0 { 255.0 } else { 329.699 * (t - 60.0).powf(-0.133_204_76) };
    let g = if t <= 66.0 { 99.470_8 * t.ln() - 161.119_57 } else { 288.122_16 * (t - 60.0).powf(-0.075_514_85) };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_73 * (t - 10.0).ln() - 305.044_8
    };
    let c = [r, g, b].map(|v: f32| srgb_decode((v / 255.0).clamp(0.0, 1.0)));
    let l = lum(c).max(1e-6);
    c.map(|v| v / l)
}

/// Channel gains for a white balance error (`kelvin` > 0 = warmer) and a green tint, at constant luminance.
fn wb_gains(kelvin: f32, tint: f32) -> Rgb {
    if kelvin == 0.0 && tint == 0.0 {
        return [1.0; 3];
    }
    let reference = 6500.0;
    let (a, b) = (blackbody(reference - kelvin), blackbody(reference));
    let g = [a[0] / b[0], a[1] / b[1] * (1.0 + tint), a[2] / b[2]];
    let l = lum(g).max(1e-6);
    g.map(|v| v / l)
}

/// The camera tone curve: contrast about 18 % grey, a lifted toe and a soft highlight shoulder. At strength 0 it is
/// the Clean film shoulder.
struct Curve {
    contrast: f32,
    toe: f32,
    shoulder: f32,
}

impl Curve {
    fn new(t: &ToneParams, s: f32) -> Curve {
        Curve {
            contrast: mix(1.0, t.contrast.clamp(0.5, 2.0), s),
            toe: (t.toe * s).clamp(0.0, 0.2),
            shoulder: mix(CLEAN_SHOULDER, t.shoulder.clamp(0.2, 0.99), s),
        }
    }
    fn apply(&self, c: Rgb) -> Rgb {
        c.map(|x| {
            let x = x.max(0.0);
            let x = if self.contrast == 1.0 { x } else { 0.18 * (x / 0.18).powf(self.contrast) };
            let a = self.shoulder;
            let y = if x <= a { x } else { a + (1.0 - a) * (1.0 - (-(x - a) / (1.0 - a)).exp()) };
            y + self.toe * (1.0 - y).max(0.0).powi(6)
        })
    }
}

fn lin_to_oklab(c: Rgb) -> Rgb {
    let l = 0.412_221_46 * c[0] + 0.536_332_55 * c[1] + 0.051_445_995 * c[2];
    let m = 0.211_903_5 * c[0] + 0.680_699_5 * c[1] + 0.107_396_96 * c[2];
    let s = 0.088_302_46 * c[0] + 0.281_718_85 * c[1] + 0.629_978_7 * c[2];
    let (l, m, s) = (l.max(0.0).cbrt(), m.max(0.0).cbrt(), s.max(0.0).cbrt());
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn oklab_to_lin(c: Rgb) -> Rgb {
    let l = c[0] + 0.396_337_78 * c[1] + 0.215_803_76 * c[2];
    let m = c[0] - 0.105_561_346 * c[1] - 0.063_854_17 * c[2];
    let s = c[0] - 0.089_484_18 * c[1] - 1.291_485_5 * c[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

/// Compresses OkLCh chroma above `knee` (hue and lightness unchanged).
fn compress_saturation(c: Rgb, knee: f32, amount: f32) -> Rgb {
    let lab = lin_to_oklab(c);
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    if chroma <= knee {
        return c;
    }
    let e = chroma - knee;
    let k = (knee + e / (1.0 + amount * e / knee)) / chroma;
    oklab_to_lin([lab[0], lab[1] * k, lab[2] * k])
}

fn srgb_decode(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn srgb_encode(v: f32) -> f32 {
    let x = v.clamp(0.0, 1.0);
    if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: u32, h: u32) -> LinearImage {
        let rgb = (0..w * h).map(|i| [0, 1, 2].map(|c| ((i % w) as f32 / w as f32) * (0.4 + 0.3 * c as f32) + 0.01)).collect();
        LinearImage { width: w, height: h, rgb, metadata: Vec::new(), focal_px: w as f32, center: [w as f32 * 0.5, h as f32 * 0.5] }
    }

    fn phone() -> Develop {
        Develop::new(&Looks::builtin().get("phone").expect("phone look"), 1.0, 7)
    }

    #[test]
    fn builtins_parse() {
        let l = Looks::builtin();
        let ids: Vec<&str> = l.all().iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids.first(), Some(&"clean"));
        assert!(ids.contains(&"phone"));
        assert!(l.get("clean").expect("clean").look.is_identity());
        assert!(!phone().is_identity());
    }

    #[test]
    fn clean_curve_matches_gpu_shoulder() {
        let c = Curve::new(&ToneParams::default(), 1.0);
        for x in [0.0f32, 0.3, 0.8, 0.9, 1.5, 4.0] {
            let gpu = if x > 0.8 { 0.8 + 0.2 * (1.0 - (-(x - 0.8) / 0.2).exp()) } else { x };
            assert!((c.apply([x; 3])[0] - gpu).abs() < 1e-6, "{x}");
        }
        // Strength 0 of any look is Clean.
        assert!(Develop { strength: 0.0, ..phone() }.is_identity());
    }

    #[test]
    fn deterministic_and_seeded() {
        let img = ramp(64, 48);
        let a = develop(&img, &phone());
        let b = develop(&img, &phone());
        assert_eq!(a.pixels, b.pixels);
        let c = develop(&img, &Develop { seed: 8, ..phone() });
        assert_ne!(a.pixels, c.pixels);
    }

    #[test]
    fn noise_grows_with_signal() {
        let m = NoiseModel::new(&NoiseParams { iso: 400.0, shot: 1e-4, read: 5e-4, ..Default::default() }, 1.0);
        assert!(m.sigma(0.5) > m.sigma(0.05) && m.sigma(0.0) > 0.0);
        let n: Vec<f32> = (0..20000).map(|i| normals(3, i)[1]).collect();
        let mean = n.iter().sum::<f32>() / n.len() as f32;
        let var = n.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n.len() as f32;
        assert!(mean.abs() < 0.03 && (var - 1.0).abs() < 0.05, "{mean} {var}");
    }

    #[test]
    fn veil_lifts_black_and_glow_keeps_energy() {
        let mut px = vec![[0f32; 3]; 32 * 32];
        px[16 * 32 + 16] = [100.0; 3];
        let total: f32 = px.iter().map(|c| c[0]).sum();
        let g = GlareParams { glow: 0.03, veil: 0.0, ..Default::default() };
        optics(&mut px, 32, 32, &g, 1.0);
        let after: f32 = px.iter().map(|c| c[0]).sum();
        assert!((after - total).abs() / total < 0.02, "{total} {after}");
        assert!(px[16 * 32 + 20][0] > 0.0, "the glow reaches neighbours");
        let mut dark = vec![[0.0f32; 3]; 16];
        dark[0] = [1.6; 3];
        optics(&mut dark, 4, 4, &GlareParams { veil: 0.1, glow: 0.0, ..Default::default() }, 1.0);
        assert!((dark[5][0] - 0.01).abs() < 1e-6);
    }

    #[test]
    fn saturation_keeps_hue() {
        let orange = [0.9, 0.25, 0.02];
        let c = compress_saturation(orange, 0.1, 1.0);
        let (a, b) = (lin_to_oklab(orange), lin_to_oklab(c));
        let hue = |l: Rgb| l[2].atan2(l[1]);
        assert!((hue(a) - hue(b)).abs() < 1e-3);
        assert!((b[1].hypot(b[2])) < a[1].hypot(a[2]));
        assert!((a[0] - b[0]).abs() < 1e-3);
        let grey = compress_saturation([0.3; 3], 0.1, 1.0);
        assert!(grey.iter().all(|v| (v - 0.3).abs() < 1e-6));
    }

    #[test]
    fn white_balance_is_warm_and_luminance_neutral() {
        let g = wb_gains(300.0, 0.0);
        assert!(g[0] > 1.0 && g[2] < 1.0);
        assert!((lum(g) - 1.0).abs() < 1e-4);
        assert_eq!(wb_gains(0.0, 0.0), [1.0; 3]);
    }

    #[test]
    fn folders_override_and_reload() {
        let dir = std::env::temp_dir().join(format!("layerlens-looks-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("phone.toml"), "label = \"MY PHONE\"\n[noise]\niso = 100\n").expect("w");
        std::fs::write(dir.join("_draft.toml"), "label = \"X\"\n").expect("w");
        let mut l = Looks::builtin();
        assert!(l.load_dir(&dir).is_empty());
        assert_eq!(l.get("phone").expect("p").label, "MY PHONE");
        assert!(l.get("_draft").is_none());
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("phone.toml"), "label = \"EDITED\"\nfuture_effect = 3\n").expect("w");
        let (changed, errors) = l.reload_changed();
        assert!(errors.is_empty() && changed == ["phone"], "{changed:?} {errors:?}");
        assert_eq!(l.get("phone").expect("p").label, "EDITED");
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("phone.toml"), "label = [").expect("w");
        let (_, errors) = l.reload_changed();
        assert_eq!(errors.len(), 1);
        assert_eq!(l.get("phone").expect("p").label, "EDITED");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn with(look: super::super::Look) -> Develop {
        Develop { id: "t".into(), look, strength: 1.0, seed: 3 }
    }

    #[test]
    fn framing_follows_the_look() {
        let look = super::super::Look {
            frame: super::super::FrameParams { roll_deg: 1.5, composition: 1.0, aspect: Some([4.0, 3.0]), shake: 0.0 },
            ..Default::default()
        };
        let d = with(look);
        let f = d.framing([2048, 2048]);
        assert_eq!(f.size, [2048, 1536]);
        assert!((f.roll.abs() - 1.5f32.to_radians()).abs() < 1e-6);
        let a = f.aim.expect("off-centre");
        assert!([2048.0 / 3.0, 2048.0 * 2.0 / 3.0].iter().any(|x| (a[0] - x).abs() < 0.5));
        let none = Develop { strength: 0.0, ..d }.framing([2048, 2048]);
        assert_eq!((none.size, none.roll, none.aim), ([2048, 2048], 0.0, None));
    }

    #[test]
    fn lens_and_processing_effects() {
        let (w, h) = (64usize, 48usize);
        let flat = LinearImage {
            width: w as u32,
            height: h as u32,
            rgb: vec![[0.18; 3]; w * h],
            metadata: Vec::new(),
            focal_px: 40.0,
            center: [32.0, 24.0],
        };
        let geo = Geometry::new(&flat);
        // cos⁴ vignetting darkens the corners, not the centre.
        let mut px = flat.rgb.clone();
        lens_defects(&mut px, &geo, &LensParams { vignette: 1.0, ..Default::default() }, 1.0);
        assert!(px[0][0] < 0.12 && (px[24 * w + 32][0] - 0.18).abs() < 0.01);
        // Colour fringing: a white bar on the right splits into red outside, blue inside.
        let mut bar = vec![[0.0f32; 3]; w * h];
        for y in 0..h {
            for x in 56..60 {
                bar[y * w + x] = [1.0; 3];
            }
        }
        lens_defects(&mut bar, &geo, &LensParams { chromatic_aberration: 0.03, ..Default::default() }, 1.0);
        let row = &bar[24 * w..25 * w];
        assert!(row[60][0] > row[60][2] && row[55][2] > row[55][0], "{:?} {:?}", row[60], row[55]);
        // Local tone mapping lifts a dark area.
        let mut dark = vec![[0.02f32; 3]; w * h];
        local_tone(&mut dark, &geo, &ProcessingParams { local_tone: 0.3, local_tone_radius: 0.1, ..Default::default() }, 1.0);
        assert!(dark[24 * w + 32][0] > 0.03);
        // Sharpening overshoots at an edge.
        let mut edge: Vec<Rgb> = (0..w * h).map(|i| if i % w < 32 { [0.2; 3] } else { [0.8; 3] }).collect();
        sharpen(&mut edge, &geo, &ProcessingParams { sharpen: 1.0, sharpen_radius: 1.5, ..Default::default() }, 1.0);
        assert!(edge[24 * w + 32][0] > 0.8 && edge[24 * w + 31][0] < 0.2);
    }

    #[test]
    fn jpeg_and_shake_change_pixels() {
        let img = ramp(64, 48);
        let mut look = phone().look;
        look.processing.jpeg_quality = 0;
        look.frame.shake = 0.0;
        let base = develop(&img, &with(look.clone()));
        look.processing.jpeg_quality = 80;
        let j = develop(&img, &with(look.clone()));
        assert_eq!((j.width, j.height), (64, 48));
        assert_ne!(j.pixels, base.pixels);
        look.processing.jpeg_quality = 0;
        look.frame.shake = 0.1;
        assert_ne!(develop(&img, &with(look)).pixels, base.pixels);
    }
}
