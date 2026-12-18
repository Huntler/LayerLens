//! Times quick frames and progressive convergence: `bench_viewport file [WxH] [spp]`; `SCENE=<id>` picks a
//! built-in scene (default: studio).
use layerlens_gcode as gcode;
use layerlens_optics as optics;
use layerlens_render as render;
use layerlens_voxel as voxel;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let size: Vec<u32> = a.get(2).map(|s| s.split('x').filter_map(|x| x.parse().ok()).collect()).unwrap_or(vec![1920, 1080]);
    let spp: u32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(64);
    let t = Instant::now();
    let paths = gcode::read_path(&a[1], &Default::default(), &(), &gcode::Cancel::new()).expect("read");
    let tp = t.elapsed();
    let lib = optics::Library::builtin();
    let fils: Vec<optics::Filament> = paths.tools.iter().map(|t| lib.resolve(t.color.unwrap_or([240, 240, 240]), None)).collect();
    let (device, queue) = render::headless_device().expect("gpu");
    let t = Instant::now();
    let vol = voxel::build(&paths, voxel::Resolution::Standard, &render::budget(&device), &(), &gcode::Cancel::new()).expect("voxel");
    let tv = t.elapsed();
    let t = Instant::now();
    let setting = std::env::var("SCENE").ok().and_then(|id| render::Setting::named(&id)).unwrap_or_else(render::Setting::studio);
    let mut setting = setting;
    if std::env::var("NOIMP").is_ok() {
        setting.options_mut().imperfections = 0.0;
    }
    if std::env::var("NOGLOSS").is_ok() {
        setting.options_mut().reflections = false;
    }
    let t_scene = Instant::now();
    let scene = render::Scene::new(&device, &queue, &vol, &fils, setting);
    println!("Scene::new {:?}", t_scene.elapsed());
    if std::env::var("BOUNDS").is_ok() {
        println!("bounds {:?} full {:?}", scene.bounds(), scene.full_bounds());
        return;
    }
    if std::env::var("BYFEATURE").is_ok() {
        let mut v = scene.view();
        v.color_by = render::ColorBy::Feature;
        scene.set_view(v);
    }
    let mut vp = render::Viewport::new(&device, [size[0], size[1]]);
    vp.max_samples = spp;
    vp.denoise = std::env::var("NODENOISE").is_err();
    // BUDGET=<ms> sets the frame budget (row slices, separate filter frames) for INTERACTIVE runs.
    vp.frame_budget_ms = std::env::var("BUDGET").ok().and_then(|v| v.parse().ok());
    let cam = render::Camera::hero(&scene);
    let light = render::Light::default();
    vp.draw(&device, &queue, &scene, &cam, &light, render::Quality::Interactive { moving: true });
    device.poll(render::wgpu::PollType::wait_indefinitely()).ok();
    let first = t.elapsed();
    println!("parse {tp:?} voxelise {tv:?} upload+first quick frame {first:?}");
    let t = Instant::now();
    let n = 30;
    for i in 0..n {
        let mut c = cam;
        c.yaw += i as f32 * 0.01;
        vp.draw(&device, &queue, &scene, &c, &light, render::Quality::Interactive { moving: true });
        device.poll(render::wgpu::PollType::wait_indefinitely()).ok();
    }
    println!("quick preview: {:.1} fps", n as f64 / t.elapsed().as_secs_f64());
    let t = Instant::now();
    // SMALL_FIRST=1 first converges at 320×180, then resizes (the cost estimates must follow the size).
    if std::env::var("SMALL_FIRST").is_ok() {
        vp.resize([320, 180], 1.0);
        while !vp.draw(&device, &queue, &scene, &cam, &light, render::Quality::Interactive { moving: false }).done {
            device.poll(render::wgpu::PollType::wait_indefinitely()).ok();
        }
        vp.resize([size[0], size[1]], 1.0);
    }
    let verbose = std::env::var("FRAMES").is_ok();
    // INTERACTIVE=1 converges as the app does (frame budget, row slices, separate filter frames).
    let interactive = std::env::var("INTERACTIVE").is_ok();
    loop {
        let tf = Instant::now();
        let q = if interactive { render::Quality::Interactive { moving: false } } else { render::Quality::Progressive };
        let s = vp.draw(&device, &queue, &scene, &cam, &light, q);
        if std::env::var("VSYNC").is_ok() {
            // As in an app: no waiting on the GPU, just a frame interval and a non-blocking poll.
            std::thread::sleep(std::time::Duration::from_micros(16_667));
            device.poll(render::wgpu::PollType::Poll).ok();
        } else {
            device.poll(render::wgpu::PollType::wait_indefinitely()).ok();
        }
        if verbose {
            println!("  frame samples={} {:?}", s.samples, tf.elapsed());
        }
        if s.done {
            break;
        }
    }
    let mode = if interactive { "interactive" } else { "progressive" };
    let dn = if vp.denoise { " + denoise" } else { "" };
    println!("{mode} {spp} spp{dn} at {}x{}: {:?}", size[0], size[1], t.elapsed());
}
