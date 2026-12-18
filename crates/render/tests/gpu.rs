//! GPU acceptance tests (§16 A3, A7, A8). They skip with a message when no GPU is available.

use layerlens_gcode::{self as gcode, synth};
use layerlens_optics::{self as optics, Library};
use layerlens_render::{self as render, Camera, Light, Scene, Setting};
use layerlens_voxel::{self as voxel, Resolution};

fn device() -> Option<(render::wgpu::Device, render::wgpu::Queue)> {
    match render::headless_device() {
        Ok(d) => Some(d),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

fn scene_for(
    g: &str,
    device: &render::wgpu::Device,
    queue: &render::wgpu::Queue,
    setting: Setting,
) -> (gcode::Toolpaths, Vec<optics::Filament>, Scene) {
    let paths = gcode::read_bytes(g.as_bytes(), &Default::default(), &(), &gcode::Cancel::new()).expect("parse");
    let lib = Library::builtin();
    let fils: Vec<optics::Filament> = paths.tools.iter().map(|t| lib.resolve(t.color.expect("colour"), None)).collect();
    scene_with(paths, fils, device, queue, setting)
}

fn scene_with(
    paths: gcode::Toolpaths,
    fils: Vec<optics::Filament>,
    device: &render::wgpu::Device,
    queue: &render::wgpu::Queue,
    setting: Setting,
) -> (gcode::Toolpaths, Vec<optics::Filament>, Scene) {
    let vol = voxel::build(&paths, Resolution::Standard, &render::budget(device), &(), &gcode::Cancel::new()).expect("voxel");
    let scene = Scene::new(device, queue, &vol, &fils, setting);
    (paths, fils, scene)
}

fn lab_of(px: &[u8]) -> [f32; 3] {
    optics::linear_to_lab(optics::srgb8_to_linear([px[0], px[1], px[2]]))
}

fn mean_de(a: &render::Image, b: &render::Image) -> f32 {
    let n = (a.width * a.height) as usize;
    (0..n).map(|i| optics::delta_e2000(lab_of(&a.pixels[i * 4..]), lab_of(&b.pixels[i * 4..]))).sum::<f32>() / n as f32
}

/// Box-downsamples by `f` in linear light (keeps systematic shifts, averages out per-pixel noise).
fn downsample(img: &render::Image, f: u32) -> render::Image {
    let (w, h) = (img.width / f, img.height / f);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 3];
            for dy in 0..f {
                for dx in 0..f {
                    let i = (((y * f + dy) * img.width + x * f + dx) * 4) as usize;
                    let l = optics::srgb8_to_linear([img.pixels[i], img.pixels[i + 1], img.pixels[i + 2]]);
                    for c in 0..3 {
                        acc[c] += l[c];
                    }
                }
            }
            let s = optics::linear_to_srgb8(acc.map(|v| v / (f * f) as f32));
            px.extend_from_slice(&[s[0], s[1], s[2], 255]);
        }
    }
    render::Image { width: w, height: h, pixels: px, metadata: Vec::new() }
}

fn tone(x: f32) -> f32 {
    if x <= 0.8 { x } else { 0.8 + 0.2 * (1.0 - (-(x - 0.8) / 0.2).exp()) }
}

#[test]
fn pipelines_build_and_render() {
    let Some((device, queue)) = device() else { return };
    let (_, _, scene) = scene_for(&synth::cylinder(20.0, 6.0, [128.0, 128.0]), &device, &queue, Setting::studio());
    let img = render::still(&device, &queue, &scene, &Camera::hero(&scene), &Light::default(), [96, 64], render::Still { samples: 4, denoise: true })
        .expect("render");
    assert_eq!(img.pixels.len(), 96 * 64 * 4);
    let first = &img.pixels[0..3];
    assert!(img.pixels.chunks(4).any(|p| &p[0..3] != first), "image is uniform");
}

/// A3: a flat 4-colour print, front-lit, top view: each plateau within ΔE 2 of the closed-form fold, with the
/// non-metal reflections of R1 on (the default) and off.
#[test]
fn flat_colours_match_the_optics_model() {
    let Some((device, queue)) = device() else { return };
    for reflections in [true, false] {
        let (worst, report) = a3_worst(&device, &queue, reflections);
        eprintln!("reflections {reflections}:\n{}", report.join("\n"));
        assert!(worst < 2.0, "reflections {reflections}:\n{}", report.join("\n"));
    }
}

fn a3_worst(device: &render::wgpu::Device, queue: &render::wgpu::Queue, reflections: bool) -> (f32, Vec<String>) {
    let (device, queue) = (device.clone(), queue.clone());
    let mut setting = Setting::studio();
    setting.options_mut().reflections = reflections;
    // A3 measures the optics model on a perfect print (R5's dust and layer colour shifts would land on the plateaus).
    setting.options_mut().imperfections = 0.0;
    setting.options_mut().lens.dof = false;
    setting.options_mut().lens.vignette = false;
    let g = synth::four_colour_fixture();
    let paths = gcode::read_bytes(g.as_bytes(), &Default::default(), &(), &gcode::Cancel::new()).expect("parse");
    let lib = Library::builtin();
    // Matte filaments: the fold describes diffuse colour; a basic surface adds a few percent of specular sheen.
    let fils: Vec<optics::Filament> =
        paths.tools.iter().map(|t| optics::Filament { surface: optics::Surface::Matte, ..lib.resolve(t.color.expect("colour"), None) }).collect();
    let (paths, fils, scene) = scene_with(paths, fils, &device, &queue, setting);
    let cam = Camera { yaw: 0.0, pitch: 1.45, zoom: 1.0, pan: [0.0, 0.0] };
    let light = Light::default();
    let size = [480, 200];
    let img = render::still(&device, &queue, &scene, &cam, &light, size, render::Still { samples: 96, denoise: true }).expect("render");
    let frame = cam.frame(&scene.bounds(), &scene.setting().def, size, 1.0);
    let under = [0.36, 0.34, 0.31];
    let mut worst = 0.0f32;
    let mut report = Vec::new();
    for (k, x) in [115.0f32, 145.0, 175.0, 205.0].into_iter().enumerate() {
        // Expected: the fold of this plateau's stack, as the tone curve shows it.
        let stack: Vec<(&optics::Filament, f32)> = paths
            .layers
            .iter()
            .filter_map(|l| {
                l.segments
                    .iter()
                    .find(|s| {
                        (s.a[0] - x).abs() < 15.5
                            && (s.b[0] - x).abs() < 15.5
                            && matches!(s.feature, gcode::Feature::SolidInfill | gcode::Feature::Top | gcode::Feature::Bottom)
                    })
                    .map(|s| (&fils[s.filament as usize], l.height))
            })
            .collect();
        let fold = optics::column_color(&stack, under);
        // The fold as the §7.1 shading model shows it on a flat lit top (diffuse·(1 − F) plus the GGX sheen).
        // The key light at this plateau: the area light's distance falloff (R2) relative to the print's centre.
        let key = layerlens_render::cpu::key_at(&scene.setting().def.manifest.light, &light, scene.bounds().center(), [x, 120.0, 1.2]);
        let view = layerlens_render::cpu::shade_flat_top_lit(fold, 0.75, [-frame.fwd[0], -frame.fwd[1], -frame.fwd[2]], reflections, &key);
        let want = optics::linear_to_lab(view.map(tone));
        let plain = optics::linear_to_lab(fold.map(tone));
        let p = frame.project([x, 120.0, 1.2]).expect("visible");
        let mut acc = [0f32; 3];
        let mut n = 0.0;
        for dy in -8..=8 {
            for dx in -8..=8 {
                let i = (((p[1] as i32 + dy) as u32 * size[0] + (p[0] as i32 + dx) as u32) * 4) as usize;
                let lin = optics::srgb8_to_linear([img.pixels[i], img.pixels[i + 1], img.pixels[i + 2]]);
                for ch in 0..3 {
                    acc[ch] += lin[ch];
                }
                n += 1.0;
            }
        }
        let got = optics::linear_to_lab(acc.map(|v| v / n));
        let de = optics::delta_e2000(want, got);
        let de_plain = optics::delta_e2000(plain, got);
        report.push(format!("plateau {k}: want {want:?} got {got:?} ΔE {de:.2} (vs the unshaded fold: {de_plain:.2})"));
        worst = worst.max(de);
    }
    img.save_png(std::env::temp_dir().join("layerlens_a3.png")).ok();
    (worst, report)
}

/// A7: same input and seed → identical image.
#[test]
fn rendering_is_deterministic() {
    let Some((device, queue)) = device() else { return };
    let (_, _, scene) = scene_for(&synth::cylinder(16.0, 4.0, [100.0, 100.0]), &device, &queue, Setting::studio());
    let cam = Camera::hero(&scene);
    let opts = render::Still { samples: 16, denoise: true };
    let a = render::still(&device, &queue, &scene, &cam, &Light::default(), [128, 96], opts).expect("a");
    let b = render::still(&device, &queue, &scene, &cam, &Light::default(), [128, 96], opts).expect("b");
    assert_eq!(a.pixels, b.pixels);
}

/// R5: imperfections change the print, are deterministic, and strength 0 is the perfect print. Two towers joined
/// by a travel without retraction leave a string candidate.
#[test]
fn imperfections_are_deterministic_and_switch_off() {
    let Some((device, queue)) = device() else { return };
    let mut g = String::from("; nozzle_diameter = 0.4\n; filament_colour = #D04020\nG90\nM83\n");
    for l in 1..=40 {
        let z = l as f32 * 0.2;
        g += &format!(";LAYER_CHANGE\n;Z:{z:.1}\n;HEIGHT:0.2\n;TYPE:Outer wall\nG1 X90 Y96 Z{z:.1}\n");
        for (x0, y0) in [(90.0f32, 96.0f32), (104.0, 96.0)] {
            g += &format!(
                "G1 X{x0} Y{y0}\nG1 X{} Y{y0} E0.3\nG1 X{} Y{} E0.3\nG1 X{x0} Y{} E0.3\nG1 X{x0} Y{y0} E0.3\n",
                x0 + 6.0,
                x0 + 6.0,
                y0 + 8.0,
                y0 + 8.0
            );
        }
    }
    let mut setting = Setting::studio();
    setting.options_mut().imperfections = 1.0;
    let (paths, fils, scene) = scene_for(&g, &device, &queue, setting.clone());
    let vol = voxel::build(&paths, Resolution::Standard, &render::budget(&device), &(), &gcode::Cancel::new()).expect("voxel");
    assert!(!vol.wires.is_empty(), "the hop between the towers is a string candidate");
    let cam = Camera::hero(&scene);
    let opts = render::Still { samples: 16, denoise: true };
    let size = [160, 120];
    let a = render::still(&device, &queue, &scene, &cam, &Light::default(), size, opts).expect("a");
    let b = render::still(&device, &queue, &scene, &cam, &Light::default(), size, opts).expect("b");
    assert_eq!(a.pixels, b.pixels);
    setting.options_mut().imperfections = 0.0;
    let (_, _, clean) = scene_with(paths, fils, &device, &queue, setting);
    let c = render::still(&device, &queue, &clean, &cam, &Light::default(), size, opts).expect("c");
    assert_ne!(a.pixels, c.pixels);
}

/// A8: at 1 spp the denoised image is closer to a converged reference than the raw one; at 256 spp the
/// denoiser adds no visible bias.
#[test]
fn denoiser_helps_and_is_unbiased() {
    let Some((device, queue)) = device() else { return };
    let (_, _, scene) = scene_for(&synth::cylinder(16.0, 6.0, [100.0, 100.0]), &device, &queue, Setting::studio());
    let cam = Camera::hero(&scene);
    let l = Light::default();
    let size = [160, 120];
    let reference = render::still(&device, &queue, &scene, &cam, &l, size, render::Still { samples: 1024, denoise: false }).expect("ref");
    let raw1 = render::still(&device, &queue, &scene, &cam, &l, size, render::Still { samples: 1, denoise: false }).expect("raw");
    let den1 = render::still(&device, &queue, &scene, &cam, &l, size, render::Still { samples: 1, denoise: true }).expect("den");
    let (e_raw, e_den) = (mean_de(&raw1, &reference), mean_de(&den1, &reference));
    assert!(e_den < e_raw, "denoised ΔE {e_den:.2} vs raw {e_raw:.2}");
    let raw256 = render::still(&device, &queue, &scene, &cam, &l, size, render::Still { samples: 256, denoise: false }).expect("raw256");
    let den256 = render::still(&device, &queue, &scene, &cam, &l, size, render::Still { samples: 256, denoise: true }).expect("den256");
    // Bias is a systematic shift: compare 4 × 4 averages so the raw image's remaining noise doesn't count as bias.
    let bias = mean_de(&downsample(&den256, 4), &downsample(&raw256, 4));
    assert!(bias < 0.5, "bias ΔE {bias:.3}");
}

/// Stills report progress up to 1 and stop with `Cancelled` when the token is set.
#[test]
fn still_progress_and_cancel() {
    let Some((device, queue)) = device() else { return };
    let (_, _, scene) = scene_for(&synth::cylinder(16.0, 4.0, [100.0, 100.0]), &device, &queue, Setting::studio());
    let cam = Camera::hero(&scene);
    let last = std::sync::Mutex::new(Vec::new());
    let progress = |_: &str, f: f32| last.lock().expect("lock").push(f);
    let img = render::still_with_progress(
        &device,
        &queue,
        &scene,
        &cam,
        &Light::default(),
        [64, 48],
        render::Still { samples: 48, denoise: true },
        &progress,
        &gcode::Cancel::new(),
    );
    assert!(img.is_ok());
    let seen = last.lock().expect("lock").clone();
    assert!(seen.windows(2).all(|w| w[1] >= w[0]) && (seen.last().copied().unwrap_or(0.0) - 1.0).abs() < 1e-6, "{seen:?}");
    let cancel = gcode::Cancel::new();
    cancel.cancel();
    let r = render::still_with_progress(
        &device,
        &queue,
        &scene,
        &cam,
        &Light::default(),
        [64, 48],
        render::Still { samples: 48, denoise: true },
        &(),
        &cancel,
    );
    assert!(matches!(r, Err(render::Error::Cancelled)));
}

fn scene_folder(name: &str, toml: &str, wgsl: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("layerlens-gpu-scenes-{}-{name}", std::process::id()));
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("scene.toml"), toml).expect("toml");
    std::fs::write(dir.join("scene.wgsl"), wgsl).expect("wgsl");
    root
}

/// Every built-in scene and the template compile.
#[test]
fn builtin_scenes_and_template_compile() {
    let Some((device, queue)) = device() else { return };
    for d in render::Catalog::builtin().all() {
        render::compile_setting(&device, &queue, d).unwrap_or_else(|e| panic!("{e}"));
    }
    let tmpl = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scenes/_template");
    let root = scene_folder(
        "template",
        &std::fs::read_to_string(tmpl.join("scene.toml")).expect("toml"),
        &std::fs::read_to_string(tmpl.join("scene.wgsl")).expect("wgsl"),
    );
    let mut c = render::Catalog::builtin();
    assert!(c.load_dir(&root).is_empty());
    render::compile_setting(&device, &queue, &c.get("template").expect("template")).unwrap_or_else(|e| panic!("{e}"));
}

/// A custom scene folder with a texture and parameters renders.
#[test]
fn custom_scene_renders() {
    let Some((device, queue)) = device() else { return };
    let root = scene_folder(
        "checker",
        "label = \"CHECKER\"\n[params]\nvalues = [[0.1, 0.0, 0.0, 0.0]]\n[[texture]]\nslot = 2\nfile = \"checker.png\"\n",
        "fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit {\n\
         var h = no_hit(); let t = ray_plane_z(ro, rd, 0.0, tmax);\n\
         if t < tmax { h.t = t; h.n = vec3<f32>(0.0, 0.0, 1.0); h.mat = 1u; }\n return h; }\n\
         fn scene_surface(p: vec3<f32>, n: vec3<f32>, m: u32) -> Surf {\n\
         var s: Surf; s.n = n; s.cavity = 1.0; s.rough = 0.8;\n\
         s.albedo = textureSampleLevel(scene_tex2, scene_samp, p.xy * scene_params[0].x, 0.0).rgb; return s; }\n\
         fn scene_background(rd: vec3<f32>) -> vec3<f32> { return vec3<f32>(0.2, 0.3, 0.5); }\n",
    );
    let img =
        image::RgbaImage::from_fn(8, 8, |x, y| if (x + y) % 2 == 0 { image::Rgba([230, 230, 230, 255]) } else { image::Rgba([30, 30, 30, 255]) });
    img.save(root.join("checker/checker.png")).expect("png");
    let mut c = render::Catalog::builtin();
    assert!(c.load_dir(&root).is_empty());
    let def = c.get("checker").expect("checker");
    render::compile_setting(&device, &queue, &def).unwrap_or_else(|e| panic!("{e}"));
    let (_, _, scene) = scene_for(&synth::cylinder(16.0, 4.0, [100.0, 100.0]), &device, &queue, Setting::new(def));
    assert!(scene.setting_error().is_none());
    let level = Camera { yaw: 0.0, pitch: 0.02, zoom: 1.0, pan: [0.0, 0.0] };
    let out =
        render::still(&device, &queue, &scene, &level, &Light::default(), [96, 64], render::Still { samples: 8, denoise: false }).expect("render");
    // Looking level, the top of the image is the scene's blue background.
    let p = &out.pixels[0..3];
    assert!(p[2] > p[0], "{p:?}");
}

/// A broken scene reports an error with scene-relative line numbers and renders with a fallback, never a panic.
#[test]
fn broken_scene_is_reported() {
    let Some((device, queue)) = device() else { return };
    let root = scene_folder(
        "broken",
        "label = \"BROKEN\"\n",
        "fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit { return no_hit(); }\n\n\
         fn scene_surface(p: vec3<f32>, n: vec3<f32>, m: u32) -> Surf { let x: f32 = undefined_thing; var s: Surf; return s; }\n\
         fn scene_background(rd: vec3<f32>) -> vec3<f32> { return vec3<f32>(0.0); }\n",
    );
    let mut c = render::Catalog::builtin();
    assert!(c.load_dir(&root).is_empty());
    let def = c.get("broken").expect("broken");
    let err = render::compile_setting(&device, &queue, &def).expect_err("must fail");
    let msg = err.to_string();
    assert!(msg.contains("undefined_thing") && msg.contains("scene.wgsl:3"), "{msg}");
    let (_, _, scene) = scene_for(&synth::cylinder(16.0, 4.0, [100.0, 100.0]), &device, &queue, Setting::new(def));
    assert!(scene.setting_error().is_some());
    render::still(&device, &queue, &scene, &Camera::hero(&scene), &Light::default(), [32, 32], render::Still { samples: 2, denoise: false })
        .expect("fallback renders");
}

#[cfg(feature = "looks")]
/// Looks: Clean takes the plain GPU path (identical bytes); the linear readback developed on the CPU at a vanishing
/// strength matches the GPU's own develop pass, across tile borders; a look with a seed is deterministic (A7).
#[test]
fn looks_develop_linear_stills() {
    let Some((device, queue)) = device() else { return };
    let (_, _, scene) = scene_for(&synth::cylinder(16.0, 4.0, [100.0, 100.0]), &device, &queue, Setting::studio());
    let cam = Camera::hero(&scene);
    let l = Light::default();
    let opts = render::Still { samples: 8, denoise: true };
    let size = [1100, 72];
    let run =
        |d: &render::Develop| render::still_developed(&device, &queue, &scene, &cam, &l, size, opts, d, &(), &gcode::Cancel::new()).expect("render");
    let plain = render::still(&device, &queue, &scene, &cam, &l, size, opts).expect("plain");
    assert_eq!(run(&render::Develop::clean()).pixels, plain.pixels);
    let looks = render::Looks::builtin();
    let phone = looks.get("phone").expect("phone");
    // Aspect and JPEG are on/off, not scaled by strength; leave them out to compare the continuous effects.
    let mut look = phone.look.clone();
    look.frame.aspect = None;
    look.processing.jpeg_quality = 0;
    let faint = run(&render::Develop { id: "faint".into(), look, strength: 1e-6, seed: 0 });
    let worst = faint.pixels.iter().zip(&plain.pixels).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    assert!(worst <= 1, "CPU develop differs from the GPU by {worst} levels");
    let a = run(&render::Develop::new(&phone, 1.0, 5));
    let b = run(&render::Develop::new(&phone, 1.0, 5));
    assert_eq!(a.pixels, b.pixels);
    assert_eq!((a.width, a.height), (1100, 825), "Phone frames 4:3");
}
