// SVGF-style denoiser (demodulate, à-trous with edge stopping) and develop (remodulate, blend, vignette, tone).
// The à-trous chain ends in `src` (buffer b), so develop may use `dst` (buffer a) for the linear still output.

@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> accum: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> albedo_buf: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> gbuf: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> src: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> dst: array<vec4<f32>>;
@group(0) @binding(6) var out_tex: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(7) var<uniform> pass_info: vec4<u32>; // step, 0, 0, 0

fn tw() -> i32 { return i32(P.screen.x); }
fn th() -> i32 { return i32(P.screen.y); }
fn total() -> f32 { return f32(max(P.frame.x + P.frame.y, 1u)); }
fn pidx(x: i32, y: i32) -> u32 { return u32(y * tw() + x); }
fn backdrop(i: u32) -> bool { return gbuf[i].w >= BIG * 0.5; }

fn demod_at(i: u32) -> vec3<f32> {
    let n = total();
    let mean = accum[i].xyz / n;
    let alb = albedo_buf[i].xyz / n;
    return mean / max(alb, vec3<f32>(0.03));
}

@compute @workgroup_size(8, 8, 1)
fn demodulate(@builtin(global_invocation_id) gid: vec3<u32>) {
    let x = i32(gid.x);
    let y = i32(gid.y);
    if x >= tw() || y >= th() { return; }
    let i = pidx(x, y);
    let n = total();
    let a = accum[i];
    let mean = a.xyz / n;
    let alb = albedo_buf[i].xyz / n;
    let l = demod_at(i);
    var variance = 0.0;
    let la = max(luminance(alb), 0.03);
    if n >= 4.0 {
        let m1 = luminance(mean);
        let m2 = a.w / n;
        variance = max(m2 - m1 * m1, 0.0) / n / (la * la);
    } else {
        // Few samples: estimate from the 5 × 5 neighbourhood on the same surface.
        let nc = gbuf[i].xyz;
        let zc = gbuf[i].w;
        var s1 = 0.0;
        var s2 = 0.0;
        var sw = 0.0;
        for (var dy = -2; dy <= 2; dy++) {
            for (var dx = -2; dx <= 2; dx++) {
                let qx = x + dx;
                let qy = y + dy;
                if qx < 0 || qy < 0 || qx >= tw() || qy >= th() { continue; }
                let q = pidx(qx, qy);
                var wgt = 1.0;
                if !backdrop(i) {
                    wgt = pow(max(dot(nc, gbuf[q].xyz), 0.0), 32.0) * exp(-abs(zc - gbuf[q].w) / (0.004 * zc));
                } else if !backdrop(q) {
                    wgt = 0.0;
                }
                let lq = luminance(demod_at(q));
                s1 += wgt * lq;
                s2 += wgt * lq * lq;
                sw += wgt;
            }
        }
        let m1 = s1 / max(sw, 1e-6);
        variance = max(s2 / max(sw, 1e-6) - m1 * m1, 0.0) / n;
    }
    dst[i] = vec4<f32>(l, variance);
}

const KERNEL: array<f32, 5> = array<f32, 5>(0.0625, 0.25, 0.375, 0.25, 0.0625);

@compute @workgroup_size(8, 8, 1)
fn atrous(@builtin(global_invocation_id) gid: vec3<u32>) {
    let x = i32(gid.x);
    let y = i32(gid.y);
    if x >= tw() || y >= th() { return; }
    let i = pidx(x, y);
    let step = i32(pass_info.x);
    let c = src[i];
    let nc = gbuf[i].xyz;
    let zc = gbuf[i].w;
    let bc = backdrop(i);
    // Variance prefiltered over 3 × 3.
    var vp = 0.0;
    var vw = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let qx = clamp(x + dx, 0, tw() - 1);
            let qy = clamp(y + dy, 0, th() - 1);
            let k = select(0.25, 0.5, dx == 0) * select(0.25, 0.5, dy == 0);
            vp += k * src[pidx(qx, qy)].w;
            vw += k;
        }
    }
    let sigma = 4.0 * sqrt(max(vp / vw, 0.0)) + 1e-4;
    let lc = luminance(c.xyz);
    var sum = vec3<f32>(0.0);
    var sv = 0.0;
    var sw = 0.0;
    for (var j = -2; j <= 2; j++) {
        for (var k = -2; k <= 2; k++) {
            let qx = x + k * step;
            let qy = y + j * step;
            if qx < 0 || qy < 0 || qx >= tw() || qy >= th() { continue; }
            let q = pidx(qx, qy);
            let s = src[q];
            let bq = backdrop(q);
            var wgt = KERNEL[j + 2] * KERNEL[k + 2];
            if bc != bq { continue; }
            if !bc {
                let wn = pow(max(dot(nc, gbuf[q].xyz), 0.0), 32.0);
                let wz = exp(-abs(zc - gbuf[q].w) / (0.004 * zc * f32(step)));
                let wl = exp(-abs(lc - luminance(s.xyz)) / sigma);
                wgt *= wn * wz * wl;
            }
            sum += wgt * s.xyz;
            sv += wgt * wgt * s.w;
            sw += wgt;
        }
    }
    if sw <= 1e-8 {
        dst[i] = c;
        return;
    }
    dst[i] = vec4<f32>(sum / sw, sv / (sw * sw));
}

fn final_color(x: i32, y: i32) -> vec3<f32> {
    let i = pidx(clamp(x, 0, tw() - 1), clamp(y, 0, th() - 1));
    let n = total();
    let raw = accum[i].xyz / n;
    if (P.setting.z & F_DENOISE) == 0u { return raw; }
    let alb = max(albedo_buf[i].xyz / n, vec3<f32>(0.03));
    let clean = src[i].xyz * alb;
    return mix(clean, raw, smoothstep(0.0, 1.0, n / max(P.misc.z, 1.0)));
}

@compute @workgroup_size(8, 8, 1)
fn develop(@builtin(global_invocation_id) gid: vec3<u32>) {
    let ow = u32(P.out_size.x);
    let oh = u32(P.out_size.y);
    if gid.x >= ow || gid.y >= oh { return; }
    // Linear upscale from the trace resolution.
    let fx = (f32(gid.x) + 0.5) * f32(tw()) / f32(ow) - 0.5;
    let fy = (f32(gid.y) + 0.5) * f32(th()) / f32(oh) - 0.5;
    let x0 = i32(floor(fx));
    let y0 = i32(floor(fy));
    let ax = fx - f32(x0);
    let ay = fy - f32(y0);
    var c: vec3<f32>;
    if tw() == i32(ow) && th() == i32(oh) {
        c = final_color(i32(gid.x), i32(gid.y));
    } else {
        c = mix(mix(final_color(x0, y0), final_color(x0 + 1, y0), ax), mix(final_color(x0, y0 + 1), final_color(x0 + 1, y0 + 1), ax), ay);
    }
    if (P.setting.z & F_VIGNETTE) != 0u {
        let full = vec2<f32>(f32(gid.x), f32(gid.y)) + 0.5 + vec2<f32>(P.full_size.z, P.full_size.w);
        let uv = full / vec2<f32>(P.full_size.x, P.full_size.y) * 2.0 - 1.0;
        let pr = abs(uv.x) * abs(uv.y);
        let m = 1.0 - P.misc.x * (0.45 * pow(pr, 1.3) + 0.22 * pow(length(uv) / sqrt(2.0), 2.6));
        c *= max(m, 0.0);
    }
    // Stills developed with a look: keep the linear colour (before the tone curve) in the free filter buffer. Only
    // set when the output is the trace size, so the index stays inside the buffer.
    if (P.setting.z & F_LINEAR_OUT) != 0u {
        dst[gid.y * ow + gid.x] = vec4<f32>(c, 1.0);
    }
    // Film shoulder.
    let sh = 0.8 + 0.2 * (1.0 - exp(-(c - 0.8) / 0.2));
    c = select(c, sh, c > vec3<f32>(0.8));
    textureStore(out_tex, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(lin_to_srgb(c), 1.0));
}
