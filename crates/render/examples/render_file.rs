//! Headless render: `cargo run --release -p layerlens-render --example render_file -- in.gcode.3mf out.png [studio|book|bed] [WxH] [spp] [yaw,pitch,zoom] [resolution]`
use layerlens_gcode as gcode;
use layerlens_optics as optics;
use layerlens_render as render;
use layerlens_voxel as voxel;

fn main() {
    env_logger_init();
    let a: Vec<String> = std::env::args().collect();
    let input = &a[1];
    let out = &a[2];
    let catalog = render::Catalog::builtin();
    let def = a.get(3).and_then(|s| catalog.get(s)).unwrap_or_else(|| render::Setting::studio().def);
    let size: Vec<u32> = a.get(4).map(|s| s.split('x').filter_map(|x| x.parse().ok()).collect()).unwrap_or(vec![960, 720]);
    let spp: u32 = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(64);
    let res = a.get(7).and_then(|s| voxel::Resolution::parse(s)).unwrap_or_default();
    let t = std::time::Instant::now();
    let paths = gcode::read_path(input, &Default::default(), &(), &gcode::Cancel::new()).expect("read");
    let lib = optics::Library::builtin();
    let fils: Vec<optics::Filament> = paths.tools.iter().map(|t| lib.resolve(t.color.unwrap_or([240, 240, 240]), t.name.as_deref())).collect();
    let (device, queue) = render::headless_device().expect("gpu");
    let vol = voxel::build(&paths, res, &render::budget(&device), &(), &gcode::Cancel::new()).expect("voxel");
    println!("prep {:?}", t.elapsed());
    let mut setting = render::Setting::new(def);
    if let Some(b) = &paths.header.bed_type {
        setting.options_mut().plate = render::Plate::from_bed_type(b);
    }
    let t = std::time::Instant::now();
    let scene = render::Scene::new(&device, &queue, &vol, &fils, setting);
    println!("scene {:?} bounds {:?} full {:?}", t.elapsed(), scene.bounds(), scene.full_bounds());
    let mut cam = render::Camera::hero(&scene);
    if let Some(c) = a.get(6) {
        let v: Vec<f32> = c.split(',').filter_map(|x| x.parse().ok()).collect();
        if v.len() >= 3 {
            cam.yaw = v[0];
            cam.pitch = v[1];
            cam.zoom = v[2];
        }
    }
    let t = std::time::Instant::now();
    let img =
        render::still(&device, &queue, &scene, &cam, &render::Light::default(), [size[0], size[1]], render::Still { samples: spp, denoise: true })
            .expect("render");
    println!("render {:?}", t.elapsed());
    img.save_png(out).expect("save");
}

fn env_logger_init() {}
