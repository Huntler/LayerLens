//! Renders a G-code file (or a built-in synthetic 4-colour print) to PNG without a window:
//! `cargo run --release -p layerlens --example headless -- [in.gcode] [out.png]`
use layerlens::{HeaderFilaments, gcode, optics, render, voxel};

fn main() -> Result<(), layerlens::Error> {
    let mut args = std::env::args().skip(1);
    let input = args.next();
    let out = args.next().unwrap_or_else(|| "layerlens-headless.png".into());
    let cancel = gcode::Cancel::new();
    let paths = match &input {
        Some(p) => layerlens::load(std::path::Path::new(p), None, &Default::default(), &(), &cancel)?.paths,
        None => gcode::read_bytes(gcode::synth::four_colour_fixture().as_bytes(), &Default::default(), &(), &cancel)?,
    };
    let filaments = paths.header_filaments(&optics::Library::builtin());
    let (device, queue) = render::headless_device()?;
    let volume = voxel::build(&paths, voxel::Resolution::Standard, &render::budget(&device), &(), &cancel)?;
    let scene = render::Scene::new(&device, &queue, &volume, &filaments, render::Setting::auto(paths.model_bounds.size()[2]));
    let image = render::still(
        &device,
        &queue,
        &scene,
        &render::Camera::hero(&scene),
        &render::Light::default(),
        [1024, 768],
        render::Still { samples: 128, denoise: true },
    )?;
    image.save_png(&out)?;
    println!("wrote {out}");
    Ok(())
}
