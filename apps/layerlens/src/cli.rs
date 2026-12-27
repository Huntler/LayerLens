//! The command line: `render`, `info`, `inspect`, `optimize` and `screenshot`. Exit codes: 0 success, 1 bad input, 2 GPU unavailable,
//! 3 out of budget at Draft. Progress goes to stderr; `--json` puts machine-readable output on stdout.

use std::io::Write;
use std::path::PathBuf;

use crate::lens;
use layerlens_gcode::HeaderFilaments;
use layerlens_gcode::{self as gcode, Feature};
use layerlens_optics::{self as optics, Library};
use layerlens_render::{self as render, Camera, Light, Setting};
use layerlens_voxel::{self as voxel, Resolution};

pub const USAGE: &str = "\
layerlens [FILE] [--scenes DIR] [--sim CONFIG.json] [--no-sim]
    open the GUI (optionally with a .gcode, .gcode.3mf or .lens file)

layerlens render <in.gcode|in.gcode.3mf|in.lens> --out shot.png
    [--size 2048x2048] [--samples 512] [--no-denoise] [--no-adaptive]
    [--setting studio|book|bed|<scene id>] [--scenes DIR] [--camera YAW,PITCH,ZOOM[,PANX,PANY]] [--light AZ,EL]
    [--resolution draft|standard|hero|<mm>] [--rotate DEG] [--max-layer N] [--hide wipe-tower,skirt,support]
    [--filament T0=#RRGGBB:TD[:matte|basic|silk|translucent]] ...
    [--sim CONFIG.json] [--no-sim]
    [--plate N | --assembly] [--backlit] [--no-reflections] [--imperfections PERCENT] [--json]
    [--lens none|23mm|27mm|35mm] [--aperture MM] [--focus-shift MM] [--no-dof]
    [--look clean|phone|<look id>] [--look-strength PERCENT] [--seed N] [--looks DIR]
layerlens scenes [--json] [--scenes DIR]   list scenes and compile each (validates scene folders)
layerlens looks [--json] [--looks DIR]     list post-processing looks (validates look files)
layerlens info <file> [--json]       layers, tools, colours, features, bounds, memory estimate
layerlens inspect <file> [--plate N | --assembly] [--sim CONFIG.json] [--no-sim] [--json]
    flaws of the simulated print, and with --assembly how its parts fit; --no-sim checks the fit as planned
layerlens optimize <project.3mf> --out better.gcode.3mf [--plate N] [--smooth PERCENT] [--strength PERCENT] [--time PERCENT] [--support PERCENT]
    [--settings outer_wall_speed,seam_position,...] [--tries N] [--seeds N] [--sim CONFIG.json]
    find slicer settings that print a plate better (needs Bambu Studio, which slices every version)
layerlens screenshot [file] --out ui.png [--size WxH] [--page preview|check|improve|photo|printer|calibrate|filaments] [--item N] [--step N] [--advanced] [--scale S] [--saving] [--quit]
    [--sim CONFIG.json] [--no-sim] [--assembly]
layerlens screenshot [file] --script steps.txt [--out DIR] [--settings FILE.toml] [--size WxH] [--scale S] [--page ..] [--sim CONFIG.json] [--no-sim]
    click through the GUI. One command per line, places in points, # starts a comment:
    click NAME [#N], clickat X,Y, hover X,Y, drag X1,Y1 X2,Y2, scroll X,Y DY (negative goes down), key [Ctrl+|Shift+|Alt+]NAME,
    type TEXT, open PATH, answer PATH (in the file dialog), wait SECONDS, settle [SECONDS], shot NAME.png, expect NAME, reject NAME, list, frames N

--assembly shows all printed parts of a .gcode.3mf put together; --plate, --rotate, --max-layer and --resolution do not apply.

Exit codes: 0 success, 1 bad input, 2 GPU unavailable, 3 out of budget at Draft.";

pub const EXIT_OK: i32 = 0;
pub const EXIT_INPUT: i32 = 1;
pub const EXIT_GPU: i32 = 2;
pub const EXIT_BUDGET: i32 = 3;

/// Parsed `--flag value` pairs and positionals.
pub struct Args {
    pub positional: Vec<String>,
    pub flags: Vec<(String, Option<String>)>,
}

const SWITCHES: &[&str] = &[
    "--no-denoise",
    "--no-adaptive",
    "--backlit",
    "--no-reflections",
    "--json",
    "--advanced",
    "--no-dof",
    "--saving",
    "--no-sim",
    "--assembly",
    "--quit",
];

impl Args {
    pub fn parse(a: &[String]) -> Args {
        let mut positional = Vec::new();
        let mut flags = Vec::new();
        let mut i = 0;
        while i < a.len() {
            let s = &a[i];
            if let Some(stripped) = s.strip_prefix("--") {
                if let Some((k, v)) = stripped.split_once('=') {
                    flags.push((format!("--{k}"), Some(v.to_string())));
                } else if SWITCHES.contains(&s.as_str()) || i + 1 >= a.len() {
                    flags.push((s.clone(), None));
                } else {
                    flags.push((s.clone(), Some(a[i + 1].clone())));
                    i += 1;
                }
            } else {
                positional.push(s.clone());
            }
            i += 1;
        }
        Args { positional, flags }
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.flags.iter().rev().find(|(f, _)| f == k).and_then(|(_, v)| v.as_deref())
    }
    pub fn all(&self, k: &str) -> Vec<&str> {
        self.flags.iter().filter(|(f, _)| f == k).filter_map(|(_, v)| v.as_deref()).collect()
    }
    pub fn has(&self, k: &str) -> bool {
        self.flags.iter().any(|(f, _)| f == k)
    }
}

fn floats(s: &str) -> Vec<f32> {
    s.split(',').filter_map(|x| x.trim().parse().ok()).collect()
}

pub fn parse_size(s: &str) -> Option<[u32; 2]> {
    let (w, h) = s.to_ascii_lowercase().split_once('x').map(|(a, b)| (a.trim().parse().ok(), b.trim().parse().ok()))?;
    Some([w?, h?])
}

fn progress(stage: &str, f: f32) {
    eprint!("\r{stage} {:>3.0}%   ", f * 100.0);
    let _ = std::io::stderr().flush();
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn parse_filament(spec: &str, base: &mut Vec<optics::Filament>) -> Result<(), String> {
    // T0=#RRGGBB:TD[:surface]
    let (tool, rest) = spec.split_once('=').ok_or_else(|| format!("bad --filament {spec:?}: expected T0=#RRGGBB:TD"))?;
    let t: usize = tool.trim().trim_start_matches(['T', 't']).parse().map_err(|_| format!("bad tool in --filament {spec:?}"))?;
    let mut parts = rest.split(':');
    let color = parts.next().and_then(optics::parse_hex).ok_or_else(|| format!("bad colour in --filament {spec:?}"))?;
    let td: Option<f32> = parts.next().and_then(|s| s.trim().parse().ok());
    let surface = parts.next().and_then(optics::Surface::parse);
    if t > 15 {
        return Err(format!("tool {t} out of range (0–15)"));
    }
    while base.len() <= t {
        base.push(optics::Filament::from_color("Filament", [240, 240, 240]));
    }
    let lib = Library::builtin();
    let mut f = lib.resolve(color, None);
    if let Some(td) = td {
        f.td_mm = td.clamp(0.1, 100.0);
        f.td_estimated = false;
    }
    if let Some(s) = surface {
        f.surface = s;
    }
    f.source = Some("user".into());
    base[t] = f;
    Ok(())
}

/// The simulation from `--sim CONFIG.json` and `--no-sim`; an error is printed and gives the exit code.
fn sim_flags(args: &Args) -> Result<crate::sim::Sim, i32> {
    let file = args.get("--sim");
    if file.is_none() && args.has("--sim") {
        eprintln!("--sim needs a config file.");
        return Err(EXIT_INPUT);
    }
    crate::sim::Sim::from_flags(file, args.has("--no-sim")).map_err(|e| {
        eprintln!("Bad --sim: {e}.");
        EXIT_INPUT
    })
}

/// Reads the print, with the motion log when it is to be simulated. An error is printed and gives the exit code.
fn open(input: &std::path::Path, plate: Option<u32>, args: &Args, cancel: &gcode::Cancel) -> Result<(crate::load::Loaded, crate::sim::Sim), i32> {
    let mut sim = sim_flags(args)?;
    let opts = gcode::Options { motion_log: !args.has("--no-sim"), ..Default::default() };
    let loaded = crate::load::load(input, plate, &opts, &progress, cancel).map_err(|e| fail(&format!("open {}", input.display()), &e.to_string()))?;
    eprintln!();
    // Without flags the scene file decides.
    if !sim.asked
        && !args.has("--no-sim")
        && let Some(of_scene) = loaded.scene.as_ref().and_then(lens::LensScene::simulation)
    {
        sim = of_scene;
    }
    Ok((loaded, sim))
}

/// Reports what could not be done; bad input is the cause.
fn fail(what: &str, why: &str) -> i32 {
    eprintln!("\nCouldn't {what}: {why}.");
    EXIT_INPUT
}

pub fn render(a: &[String]) -> i32 {
    let args = Args::parse(a);
    let Some(input) = args.positional.first().map(PathBuf::from) else {
        eprintln!("{USAGE}");
        return EXIT_INPUT;
    };
    let Some(out) = args.get("--out").map(PathBuf::from) else {
        eprintln!("Missing --out. {USAGE}");
        return EXIT_INPUT;
    };
    let plate = args.get("--plate").and_then(|s| s.parse().ok());
    let cancel = gcode::Cancel::new();
    let (mut loaded, sim) = match open(&input, plate, &args, &cancel) {
        Ok(l) => l,
        Err(code) => return code,
    };
    let lib = Library::builtin();
    let mut filaments = loaded.paths.header_filaments(&lib);
    let scene_file = loaded.scene.clone().unwrap_or_default();
    filaments = scene_file.filaments(&filaments);
    let rotation_z = match args.get("--rotate") {
        Some(r) => match r.trim_end_matches('°').parse::<f32>() {
            Ok(v) if v.is_finite() => lens::normalize_deg(v),
            _ => {
                eprintln!("Bad --rotate {r:?}; use degrees about the vertical axis (counter-clockwise from above).");
                return EXIT_INPUT;
            }
        },
        None => scene_file.rotation_z_deg(),
    };
    let plan = match (args.has("--assembly") || scene_file.source.assembly == Some(true) && plate.is_none(), &loaded.assembly) {
        (false, _) => None,
        (true, Some(plan)) => Some(plan.clone()),
        (true, None) => return fail("show the assembly", "the file has none, or none of its objects is sliced"),
    };
    // Before the rotation: the simulation works in the machine's axes.
    let alone = sim.active().filter(|_| plan.is_none());
    let print = match alone.map(|c| crate::sim::print(&loaded.paths, &c, rotation_z, &progress, &cancel)).transpose() {
        Ok(p) => p,
        Err(e) => return fail("simulate the print", &e),
    };
    loaded.paths.rotate_z(rotation_z.to_radians());
    for spec in args.all("--filament") {
        if let Err(e) = parse_filament(spec, &mut filaments) {
            eprintln!("{e}.");
            return EXIT_INPUT;
        }
    }
    let (catalog, scene_errors) = crate::scenes::load_catalog(&scene_dirs(&args));
    for e in &scene_errors {
        eprintln!("{e}");
    }
    let mut setting = catalog.auto(loaded.paths.model_bounds.size()[2]).map(Setting::new).unwrap_or_default();
    if let Some(b) = &loaded.paths.header.bed_type {
        setting.options_mut().plate = render::Plate::from_bed_type(b);
    }
    setting = scene_file.setting(setting, &catalog);
    if let Some(id) = scene_file.missing_scene(&catalog) {
        eprintln!("The scene file asks for scene {id:?}, which isn't installed; using {}.", setting.id());
    }
    if let Some(k) = args.get("--setting").or(args.get("--scene")) {
        match catalog.get(k) {
            Some(def) => setting = setting.with_def(def),
            None => {
                let ids: Vec<&str> = catalog.all().iter().map(|d| d.id.as_str()).collect();
                eprintln!("Unknown scene {k:?}; available: {}.", ids.join(", "));
                return EXIT_INPUT;
            }
        }
    }
    if let Some(l) = args.get("--lens") {
        match render::LensModel::parse(l) {
            Some(m) => setting.options_mut().lens.model = m,
            None => {
                eprintln!("Unknown lens {l:?}; use none, 23mm, 27mm or 35mm.");
                return EXIT_INPUT;
            }
        }
    }
    if let Some(a) = args.get("--aperture") {
        match a.parse::<f32>() {
            Ok(v) if v.is_finite() => {
                let lens = &mut setting.options_mut().lens;
                lens.aperture_mm = v.clamp(0.0, 15.0);
                lens.dof = v > 0.0;
            }
            _ => {
                eprintln!("Bad --aperture {a:?}; use a radius in mm (0–15).");
                return EXIT_INPUT;
            }
        }
    }
    if let Some(f) = args.get("--focus-shift") {
        match f.parse::<f32>() {
            Ok(v) if v.is_finite() => setting.options_mut().lens.focus_shift_mm = v,
            _ => {
                eprintln!("Bad --focus-shift {f:?}; use mm.");
                return EXIT_INPUT;
            }
        }
    }
    apply_switches(&args, &mut setting);
    let resolution = match args.get("--resolution") {
        Some(r) => match Resolution::parse(r) {
            Some(r) => r,
            None => {
                eprintln!("Unknown resolution {r:?}; use draft, standard, hero or a size in mm.");
                return EXIT_INPUT;
            }
        },
        None => scene_file.resolution().unwrap_or(Resolution::Standard),
    };
    let view = match view_options(&args, &scene_file, loaded.scene.is_some()) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let (device, queue) = match render::headless_device() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("No usable GPU: {e}.");
            return EXIT_GPU;
        }
    };
    let built = match plan {
        Some(plan) => {
            let (source, filaments) = (std::sync::Arc::new(std::mem::take(&mut loaded.source)), filaments.clone());
            let (device, queue, sim, setting) = (device.clone(), queue.clone(), sim.active(), setting.clone());
            let req = crate::assembly::Request { device, queue, source, plan, filament_diameter: None, sim, filaments, setting };
            put_together(&req, &cancel).map(|scene| (scene, None))
        }
        None => {
            let target = crate::sim::Target { device: &device, queue: &queue, filaments: &filaments, setting: setting.clone() };
            plate_scene(target, &loaded.paths, resolution, print.as_ref(), &cancel).map(|(scene, volume)| (scene, Some(volume)))
        }
    };
    let (scene, volume) = match built {
        Ok(b) => b,
        Err(code) => return code,
    };
    scene.set_view(view);
    let mut camera = scene_file.camera(Camera::hero(&scene));
    if let Some(c) = args.get("--camera") {
        let v = floats(c);
        if v.len() < 3 {
            eprintln!("--camera needs YAW,PITCH,ZOOM[,PANX,PANY].");
            return EXIT_INPUT;
        }
        camera = Camera { yaw: v[0], pitch: v[1], zoom: v[2], pan: [v.get(3).copied().unwrap_or(0.0), v.get(4).copied().unwrap_or(0.0)] }.clamped();
    }
    let mut light = scene_file.light();
    if let Some(l) = args.get("--light") {
        let v = floats(l);
        if v.len() < 2 {
            eprintln!("--light needs AZ,EL.");
            return EXIT_INPUT;
        }
        light = Light { azimuth_deg: v[0], elevation_deg: v[1] }.clamped();
    }
    let size = match args.get("--size") {
        Some(s) => match parse_size(s) {
            Some(s) => s,
            None => {
                eprintln!("Bad --size {s:?}; use WxH.");
                return EXIT_INPUT;
            }
        },
        None => [scene_file.output.width.unwrap_or(2048), scene_file.output.height.unwrap_or(2048)],
    };
    let samples = args.get("--samples").and_then(|s| s.parse().ok()).or(scene_file.output.samples).unwrap_or(512).clamp(1, 65536);
    let denoise = !args.has("--no-denoise") && scene_file.output.denoise.unwrap_or(true);
    let adaptive = !args.has("--no-adaptive") && scene_file.output.adaptive.unwrap_or(true);
    let develop = match develop_options(&args, &scene_file) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return EXIT_INPUT;
        }
    };
    // The look may change the aspect (Phone 4:3, DSLR 3:2); applying it again is a no-op.
    let size = develop.framing(size).size;
    eprintln!(
        "RENDERING {}×{} · {} SPP · {} · LOOK {} {:.0}%",
        size[0],
        size[1],
        samples,
        setting.label(),
        develop.id.to_uppercase(),
        develop.strength * 100.0
    );
    let t = std::time::Instant::now();
    let opts = render::Still { samples, denoise, adaptive };
    let image = match render::still_developed(&device, &queue, &scene, &camera, &light, size, opts, &develop, &(), &gcode::Cancel::new()) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("Rendering failed: {e}.");
            return EXIT_GPU;
        }
    };
    if let Err(e) = image.save_png(&out) {
        eprintln!("{e}.");
        return EXIT_INPUT;
    }
    let secs = t.elapsed().as_secs_f32();
    if args.has("--json") {
        println!(
            "{{\"out\":{},\"width\":{},\"height\":{},\"samples\":{},\"seconds\":{:.2},\"resolution\":{},\"voxel_mm\":{:.3},\"downgraded\":{}}}",
            json_str(&out.display().to_string()),
            size[0],
            size[1],
            samples,
            secs,
            json_str(&volume.as_ref().map_or("assembly".into(), |v| v.resolution.label())),
            volume.as_ref().map_or(0.0, |v| v.r),
            volume.as_ref().is_some_and(|v| v.downgrade.is_some())
        );
    } else {
        eprintln!("SAVED {} in {:.1} s", out.display(), secs);
    }
    EXIT_OK
}

/// The scene of a project's assembly. An error is printed and gives the exit code.
fn put_together(req: &crate::assembly::Request, cancel: &gcode::Cancel) -> Result<render::Scene, i32> {
    let built = crate::assembly::build(req, &progress, cancel, &mut |_| ()).map_err(|e| fail("build the assembly", &e))?;
    eprintln!();
    if !built.missing.is_empty() {
        eprintln!("Not on a sliced plate, so not in the assembly: {}.", built.missing.join(", "));
    }
    Ok(built.scene)
}

/// The scene of a plate and its volume. An error is printed and gives the exit code.
fn plate_scene(
    target: crate::sim::Target,
    paths: &gcode::Toolpaths,
    resolution: Resolution,
    print: Option<&layerlens_beads::BeadPrint>,
    cancel: &gcode::Cancel,
) -> Result<(render::Scene, std::sync::Arc<voxel::Volume>), i32> {
    let max_td = target.filaments.iter().map(|f| f.td_mm).fold(0.5f32, f32::max);
    let bopts = voxel::BuildOptions { core_depth_mm: 3.0 * max_td, ..Default::default() };
    let volume = match voxel::build_with(paths, resolution, &render::budget(target.device), &bopts, &progress, cancel) {
        Ok(v) => v,
        Err(voxel::Error::OutOfBudget { needed_mb, budget_mb }) => {
            eprintln!("\nThe print needs about {needed_mb} MB even at Draft; this GPU allows {budget_mb} MB.");
            return Err(EXIT_BUDGET);
        }
        Err(e) => {
            eprintln!("\nCouldn't build the volume: {e}.");
            return Err(EXIT_INPUT);
        }
    };
    eprintln!();
    if let Some(msg) = &volume.downgrade {
        eprintln!("{msg}");
    }
    // Shared, not copied: the volume can be hundreds of MB.
    let volume = std::sync::Arc::new(volume);
    let scene = target.scene(volume.clone(), print, cancel).map_err(|e| fail("build the scene", &e))?;
    Ok((scene, volume))
}

/// What is shown: the scene file's view, else without wipe tower and skirt, then `--hide` and `--max-layer`.
fn view_options(args: &Args, scene_file: &lens::LensScene, from_scene: bool) -> Result<render::View, i32> {
    let mut view = scene_file.view();
    if !from_scene {
        view.set_hidden(Feature::WipeTower, true);
        view.set_hidden(Feature::SkirtBrim, true);
    }
    if let Some(h) = args.get("--hide") {
        for name in h.split(',') {
            match lens::parse_feature(name) {
                Some(f) => view.set_hidden(f, true),
                None => {
                    eprintln!("Unknown feature {name:?} in --hide.");
                    return Err(EXIT_INPUT);
                }
            }
        }
    }
    if let Some(n) = args.get("--max-layer").and_then(|s| s.parse::<u32>().ok()) {
        view.max_layer = Some(n);
    }
    Ok(view)
}

/// The on/off switches `--backlit`, `--no-reflections`, `--no-dof`, and `--imperfections PERCENT` (a bad value
/// is reported and ignored).
fn apply_switches(args: &Args, setting: &mut Setting) {
    let o = setting.options_mut();
    if let Some(v) = args.get("--imperfections") {
        match v.trim_end_matches('%').trim().parse::<f32>() {
            Ok(p) if p.is_finite() => o.imperfections = (p / 100.0).clamp(0.0, 1.0),
            _ => eprintln!("Bad --imperfections {v:?}; use a percentage (0–100). Keeping {:.0} %.", o.imperfections * 100.0),
        }
    }
    if args.has("--backlit") {
        o.backlit = true;
    }
    if args.has("--no-reflections") {
        o.reflections = false;
    }
    if args.has("--no-dof") {
        o.lens.dof = false;
    }
}

/// The look from `--look`, `--look-strength` (percent) and `--seed`, falling back to the scene file's `[output]`
/// and then to Clean at full strength.
fn develop_options(args: &Args, scene_file: &lens::LensScene) -> Result<render::Develop, String> {
    let (looks, errors) = crate::scenes::load_looks(&look_dirs(args));
    for e in &errors {
        eprintln!("{e}");
    }
    let from_file = scene_file.look();
    let (id, mut strength) = match args.get("--look") {
        Some(id) => (id.to_string(), from_file.map_or(1.0, |f| f.1)),
        None => from_file.unwrap_or_else(|| ("clean".into(), 1.0)),
    };
    let def = match looks.get(&id) {
        Some(d) => d,
        None if args.get("--look").is_none() => {
            eprintln!("The scene file asks for look {id:?}, which isn't installed; using clean.");
            looks.get("clean").ok_or("The built-in clean look is missing.")?
        }
        None => {
            let ids: Vec<&str> = looks.all().iter().map(|d| d.id.as_str()).collect();
            return Err(format!("Unknown look {id:?}; available: {}.", ids.join(", ")));
        }
    };
    if let Some(v) = args.get("--look-strength") {
        match v.trim_end_matches('%').trim().parse::<f32>() {
            Ok(p) if p.is_finite() => strength = (p / 100.0).clamp(0.0, 1.0),
            _ => return Err(format!("Bad --look-strength {v:?}; use a percentage (0–100).")),
        }
    }
    let seed = match args.get("--seed") {
        Some(v) => v.parse::<u32>().map_err(|_| format!("Bad --seed {v:?}; use a whole number."))?,
        None => 0,
    };
    Ok(render::Develop::new(&def, strength, seed))
}

/// Look folders given with `--looks DIR` (repeatable).
fn look_dirs(args: &Args) -> Vec<PathBuf> {
    args.all("--looks").into_iter().map(PathBuf::from).collect()
}

/// `layerlens looks [--json] [--looks DIR]`: lists every look (the validation tool for look authors). Exit code 1
/// when any look file fails to load.
pub fn looks(a: &[String]) -> i32 {
    let args = Args::parse(a);
    let (looks, errors) = crate::scenes::load_looks(&look_dirs(&args));
    if args.has("--json") {
        let items: Vec<String> = looks
            .all()
            .iter()
            .map(|d| {
                let src = d.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "built-in".into());
                format!(
                    "{{\"id\":{},\"label\":{},\"description\":{},\"source\":{}}}",
                    json_str(&d.id),
                    json_str(&d.label),
                    json_str(&d.description),
                    json_str(&src)
                )
            })
            .collect();
        let errs: Vec<String> = errors.iter().map(|e| json_str(&e.to_string())).collect();
        println!("{{\"looks\":[{}],\"errors\":[{}]}}", items.join(","), errs.join(","));
    } else {
        for d in looks.all() {
            let src = d.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "built-in".into());
            println!("{:<14} {:<12} {src}\n               {}", d.id, d.label, d.description);
        }
        println!("\nSearch path (later folders override built-ins with the same id):");
        for d in crate::scenes::look_dirs(&look_dirs(&args)) {
            println!("  {}{}", d.display(), if d.is_dir() { "" } else { "  (missing)" });
        }
        for e in &errors {
            eprintln!("\n{e}");
        }
    }
    if errors.is_empty() { EXIT_OK } else { EXIT_INPUT }
}

/// Scene folders given with `--scenes DIR` (repeatable).
fn scene_dirs(args: &Args) -> Vec<PathBuf> {
    args.all("--scenes").into_iter().map(PathBuf::from).collect()
}

/// `layerlens scenes [--json] [--scenes DIR]`: lists every scene and compiles each on the GPU (the validation tool
/// for scene authors). Exit code 1 when any scene fails.
pub fn scenes(a: &[String]) -> i32 {
    let args = Args::parse(a);
    let (catalog, mut errors) = crate::scenes::load_catalog(&scene_dirs(&args));
    let gpu = render::headless_device();
    let mut rows = Vec::new();
    for d in catalog.all() {
        let status = match &gpu {
            Ok((device, queue)) => match render::compile_setting(device, queue, d) {
                Ok(()) => "ok".to_string(),
                Err(e) => {
                    errors.push(e.clone());
                    "error".to_string()
                }
            },
            Err(_) => "not compiled (no GPU)".to_string(),
        };
        let source = d.dir.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "built-in".into());
        rows.push((d.id.clone(), d.label.clone(), d.manifest.description.clone(), source, status));
    }
    if args.has("--json") {
        let items: Vec<String> = rows
            .iter()
            .map(|(id, label, desc, src, st)| {
                format!(
                    "{{\"id\":{},\"label\":{},\"description\":{},\"source\":{},\"status\":{}}}",
                    json_str(id),
                    json_str(label),
                    json_str(desc),
                    json_str(src),
                    json_str(st)
                )
            })
            .collect();
        let errs: Vec<String> = errors.iter().map(|e| json_str(&e.to_string())).collect();
        println!(
            "{{\"scenes\":[{}],\"errors\":[{}],\"search_path\":{:?}}}",
            items.join(","),
            errs.join(","),
            crate::scenes::scene_dirs(&scene_dirs(&args))
        );
    } else {
        for (id, label, desc, src, st) in &rows {
            println!("{id:<14} {label:<12} {st:<6} {src}\n               {desc}");
        }
        println!("\nSearch path (later folders override built-ins with the same id):");
        for d in crate::scenes::scene_dirs(&scene_dirs(&args)) {
            println!("  {}{}", d.display(), if d.is_dir() { "" } else { "  (missing)" });
        }
        for e in &errors {
            eprintln!("\n{e}");
        }
    }
    if errors.is_empty() { EXIT_OK } else { EXIT_INPUT }
}

/// `layerlens inspect <file>`: what is wrong with the print, and how the parts of an assembly fit.
pub fn inspect(a: &[String]) -> i32 {
    let args = Args::parse(a);
    let Some(input) = args.positional.first().map(PathBuf::from) else {
        eprintln!("{USAGE}");
        return EXIT_INPUT;
    };
    let cancel = gcode::Cancel::new();
    let (mut loaded, sim) = match open(&input, args.get("--plate").and_then(|s| s.parse().ok()), &args, &cancel) {
        Ok(l) => l,
        Err(code) => return code,
    };
    let config = (!args.has("--no-sim")).then(|| sim.active().unwrap_or_default());
    let found = if args.has("--assembly") {
        let Some(plan) = loaded.assembly.clone() else {
            return fail("show the assembly", "the file has none, or none of its objects is sliced");
        };
        let (device, queue) = match render::headless_device() {
            Ok(d) => d,
            Err(e) => {
                eprintln!("No usable GPU: {e}.");
                return EXIT_GPU;
            }
        };
        let filaments = loaded.paths.header_filaments(&Library::builtin());
        let source = std::sync::Arc::new(std::mem::take(&mut loaded.source));
        let req =
            crate::assembly::Request { device, queue, source, plan, filament_diameter: None, sim: config, filaments, setting: Setting::default() };
        crate::assembly::build(&req, &progress, &cancel, &mut |_| ()).map(|b| b.inspection)
    } else {
        let plan = layerlens_beads::nominal(&loaded.paths);
        let print = config.map_or_else(|| Ok(plan.clone()), |c| crate::sim::print(&loaded.paths, &c, 0.0, &progress, &cancel));
        print.and_then(|mut p| crate::inspect::look_over(&mut p, &plan, &progress, &cancel))
    };
    let found = match found {
        Ok(f) => f,
        Err(e) => return fail("inspect the print", &e),
    };
    eprintln!();
    if args.has("--json") {
        inspection_json(&found)
    } else {
        inspection_text(&found)
    }
    EXIT_OK
}

/// `layerlens optimize <project>`: better slicer settings for a plate.
pub fn optimize(a: &[String]) -> i32 {
    let args = Args::parse(a);
    let (Some(input), Some(out)) = (args.positional.first(), args.get("--out")) else {
        eprintln!("{USAGE}");
        return EXIT_INPUT;
    };
    let sim = match sim_flags(&args) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let mut job = layerlens_optimize::Job { config: sim.active().unwrap_or_default(), ..Default::default() };
    let number = |flag: &str| args.get(flag).and_then(|v| v.trim_end_matches('%').parse::<f32>().ok());
    job.plate = number("--plate").map_or(job.plate, |v| v as u32);
    job.tries = number("--tries").map_or(job.tries, |v| v as u32);
    job.seeds = number("--seeds").map_or(job.seeds, |v| v as u32);
    let goals = [
        ("--smooth", &mut job.goals.smooth),
        ("--strength", &mut job.goals.strength),
        ("--time", &mut job.goals.time),
        ("--support", &mut job.goals.support),
    ];
    for (flag, goal) in goals {
        *goal = number(flag).map_or(*goal, |v| v / 100.0);
    }
    if let Some(keys) = args.get("--settings") {
        job.keys = keys.split(',').map(|k| k.trim().to_string()).collect();
        if let Some(k) = job.keys.iter().find(|k| layerlens_optimize::Setting::find(k).is_none()) {
            let known: Vec<&str> = layerlens_optimize::SETTINGS.iter().map(|s| s.key).collect();
            eprintln!("{k:?} is no setting that can be tried. There are: {}.", known.join(", "));
            return EXIT_INPUT;
        }
    }
    let bytes = match std::fs::read(input) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Couldn't open {input}: {e}.");
            return EXIT_INPUT;
        }
    };
    let progress = |stage: &str, f: f32| progress(stage, f);
    let found = match crate::optimize::search(crate::bambu::Bambu::find(), bytes, &job, &mut |_| (), &progress, &gcode::Cancel::new()) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("\n{e}");
            return EXIT_INPUT;
        }
    };
    eprintln!();
    print!("{}", crate::optimize::report(&found));
    if let Err(e) = std::fs::write(out, &found.file) {
        eprintln!("Couldn't write {out}: {e}.");
        return EXIT_INPUT;
    }
    eprintln!("SAVED {out}");
    EXIT_OK
}

fn inspection_text(found: &crate::inspect::Inspection) {
    let (r, t) = (&found.report, layerlens_inspect::Tolerances::default());
    for j in &r.joints {
        let play: Vec<String> = j.print.play.iter().map(|p| p.map_or("-".into(), |v| format!("{v:.2}"))).collect();
        println!(
            "{:<14} {} + {}: gap {:.2} (planned {:.2}), overlap left {:.2} ({:.2}), play x/y/z {}, open {:.2}, {:.0} mm²",
            j.verdict(&t).label(),
            found.name(j.parts[0]),
            found.name(j.parts[1]),
            j.print.gap[0],
            j.plan.gap[0],
            j.print.press,
            j.plan.press,
            play.join("/"),
            j.open,
            j.area
        );
    }
    let counts = layerlens_inspect::Severity::ALL.map(|s| format!("{} {}", r.count(s), s.label().to_lowercase()));
    println!("Flaws: {}.", counts.join(", "));
    if let Some(holds) = found.support {
        println!("The supports hold on to the part by {:.0} % of the strength of solid plastic.", holds * 100.0);
    }
    if let Some(large) = found.coarse.text() {
        println!("{large}");
    }
    for f in &r.findings {
        let part = f.part.map_or(String::new(), |p| format!("{}: ", found.name(p)));
        let [x, y, z] = f.at;
        println!(
            "{:<9} {:<18} {part}{}, layers {}-{}, {:.0} mm of lines at {x:.1}, {y:.1}, {z:.1}{}",
            f.severity.label(),
            f.kind.label(),
            f.kind.describe(f.value),
            f.layers[0] + 1,
            f.layers[1] + 1,
            f.length,
            if f.hidden { ", inside" } else { "" }
        );
    }
}

fn inspection_json(found: &crate::inspect::Inspection) {
    let t = layerlens_inspect::Tolerances::default();
    let number = |v: f32| if v.is_finite() { format!("{v:.3}") } else { "null".into() };
    let list = |v: &[f32]| format!("[{}]", v.iter().map(|v| number(*v)).collect::<Vec<_>>().join(","));
    let fit = |f: &layerlens_inspect::Fit| {
        let play: Vec<String> = f.play.iter().map(|p| p.map_or("null".into(), number)).collect();
        format!("{{\"gap\":{},\"overlap\":{},\"seat\":{},\"play\":[{}]}}", list(&f.gap), number(f.press), list(&f.seat), play.join(","))
    };
    let joints: Vec<String> = found
        .report
        .joints
        .iter()
        .map(|j| {
            format!(
                "{{\"parts\":[{},{}],\"verdict\":{},\"planned\":{},\"printed\":{},\"open\":{},\"area\":{},\"flexible\":{},\"at\":{}}}",
                json_str(found.name(j.parts[0])),
                json_str(found.name(j.parts[1])),
                json_str(j.verdict(&t).label()),
                fit(&j.plan),
                fit(&j.print),
                number(j.open),
                number(j.area),
                j.flexible,
                list(&j.at)
            )
        })
        .collect();
    let flaws: Vec<String> = found
        .report
        .findings
        .iter()
        .map(|f| {
            format!(
                "{{\"kind\":{},\"severity\":{},\"part\":{},\"value\":{},\"layers\":[{},{}],\"length\":{},\"at\":{},\"hidden\":{}}}",
                json_str(f.kind.label()),
                json_str(f.severity.label()),
                f.part.map_or("null".into(), |p| json_str(found.name(p))),
                number(f.value),
                f.layers[0] + 1,
                f.layers[1] + 1,
                number(f.length),
                list(&f.at),
                f.hidden
            )
        })
        .collect();
    let coarse =
        format!("{{\"heat\":{},\"stress\":{}}}", found.coarse.heat.map_or("null".into(), number), found.coarse.stress.map_or("null".into(), number));
    let support = found.support.map_or("null".into(), number);
    println!("{{\"joints\":[{}],\"flaws\":[{}],\"coarse\":{coarse},\"support\":{support}}}", joints.join(","), flaws.join(","));
}

pub fn info(a: &[String]) -> i32 {
    let args = Args::parse(a);
    let Some(input) = args.positional.first().map(PathBuf::from) else {
        eprintln!("{USAGE}");
        return EXIT_INPUT;
    };
    let cancel = gcode::Cancel::new();
    let loaded = match crate::load::load(&input, args.get("--plate").and_then(|s| s.parse().ok()), &gcode::Options::default(), &(), &cancel) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Couldn't open {}: {e}.", input.display());
            return EXIT_INPUT;
        }
    };
    let p = &loaded.paths;
    let r = &p.report;
    let lib = Library::builtin();
    let fils = p.header_filaments(&lib);
    let mut features = std::collections::BTreeMap::new();
    for l in &p.layers {
        for s in &l.segments {
            *features.entry(s.feature).or_insert(0u64) += 1;
        }
    }
    let nozzle = p.nozzle();
    let presets = [Resolution::Draft, Resolution::Standard, Resolution::Hero];
    let estimates: Vec<(Resolution, f32, voxel::Estimate)> =
        presets.iter().map(|&res| (res, res.voxel_size(nozzle), voxel::estimate_bytes(p, res.voxel_size(nozzle)))).collect();
    let b = p.model_bounds;
    if args.has("--json") {
        let tools: Vec<String> = fils
            .iter()
            .enumerate()
            .map(|(i, f)| {
                format!(
                    "{{\"tool\":{i},\"used\":{},\"name\":{},\"color\":{},\"td_mm\":{:.2},\"td_estimated\":{},\"surface\":{}}}",
                    p.tools.get(i).is_some_and(|t| t.used),
                    json_str(&f.name),
                    json_str(&f.hex()),
                    f.td_mm,
                    f.td_estimated,
                    json_str(&f.surface.label().to_lowercase())
                )
            })
            .collect();
        let feats: Vec<String> = features.iter().map(|(f, n)| format!("{}:{n}", json_str(lens::feature_slug(*f)))).collect();
        let mem: Vec<String> = estimates
            .iter()
            .map(|(res, rr, e)| {
                format!("{{\"preset\":{},\"voxel_mm\":{rr:.3},\"voxels\":{},\"bytes\":{}}}", json_str(&res.label().to_lowercase()), e.voxels, e.total)
            })
            .collect();
        let warnings: Vec<String> = r.warnings.iter().map(|w| json_str(w)).collect();
        println!(
            "{{\"file\":{},\"flavour\":{},\"layers\":{},\"segments\":{},\"nozzle_mm\":{},\"filament_diameter_mm\":{},\"bounds\":{{\"min\":[{:.3},{:.3},{:.3}],\"max\":[{:.3},{:.3},{:.3}]}},\"tools\":[{}],\"features\":{{{}}},\"memory\":[{}],\"extruded_mm3\":{:.1},\"deposited_mm3\":{:.1},\"time_s\":{:.0},\"warnings\":[{}],\"plates\":{:?}}}",
            json_str(&loaded.source_name),
            json_str(r.flavour.label()),
            p.layers.len(),
            p.segment_count(),
            nozzle,
            p.header.filament_diameter,
            b.min[0],
            b.min[1],
            b.min[2],
            b.max[0],
            b.max[1],
            b.max[2],
            tools.join(","),
            feats.join(","),
            mem.join(","),
            r.extruded_mm3,
            r.deposited_mm3,
            r.time_s,
            warnings.join(","),
            loaded.plates
        );
    } else {
        println!("FILE       {}", loaded.source_name);
        println!("SLICER     {}", r.flavour.label());
        if !loaded.plates.is_empty() {
            println!("PLATES     {:?} (reading {})", loaded.plates, loaded.plate.unwrap_or(1));
        }
        println!("LAYERS     {}{}", p.layers.len(), r.header_layer_count.map(|n| format!(" (header: {n})")).unwrap_or_default());
        println!("SEGMENTS   {}", p.segment_count());
        println!("NOZZLE     {:.2} MM · FILAMENT {:.2} MM", nozzle, p.header.filament_diameter);
        println!("BOUNDS     {:.1}–{:.1} × {:.1}–{:.1} × {:.2}–{:.2} MM", b.min[0], b.max[0], b.min[1], b.max[1], b.min[2], b.max[2]);
        println!("VOLUME     {:.0} MM³ deposited · {:.0} MM³ extruded in total", r.deposited_mm3, r.extruded_mm3);
        println!("TIME       {:.0} MIN (from feed rates)", r.time_s / 60.0);
        for (i, f) in fils.iter().enumerate() {
            let used = p.tools.get(i).is_some_and(|t| t.used);
            println!(
                "TOOL T{i}    {} · {} · TD {:.2} MM{} · {}{}",
                f.hex(),
                f.name,
                f.td_mm,
                if f.td_estimated { " (ESTIMATED)" } else { "" },
                f.surface.label(),
                if used { "" } else { " · UNUSED" }
            );
        }
        for (f, n) in &features {
            println!("FEATURE    {:<14} {n}", f.label());
        }
        for (res, rr, e) in &estimates {
            println!("MEMORY     {:<9} {:.2} MM · ~{:.1} M VOXELS · ~{} MB", res.label(), rr, e.voxels as f64 / 1e6, e.total >> 20);
        }
        for w in &r.warnings {
            println!("WARNING    {w}");
        }
    }
    EXIT_OK
}

pub fn screenshot(a: &[String]) -> i32 {
    let args = Args::parse(a);
    let script = args.get("--script").map(PathBuf::from);
    let out = args.get("--out").map(PathBuf::from);
    if script.is_none() && (out.is_none() || args.has("--script")) {
        eprintln!("Missing --out or the script file. {USAGE}");
        return EXIT_INPUT;
    }
    // A script saves its pictures into a folder, this one unless told otherwise.
    let out = out.unwrap_or_else(|| PathBuf::from("."));
    let size = args.get("--size").and_then(parse_size).unwrap_or([1440, 900]);
    let page = match args.get("--page").unwrap_or("preview") {
        "filaments" => crate::app::Page::Filaments,
        "photo" | "camera" => crate::app::Page::Photo,
        "check" | "inspect" => crate::app::Page::Check,
        "improve" | "optimize" => crate::app::Page::Improve,
        "printer" | "simulation" | "simulator" | "calibrate" => crate::app::Page::Printer,
        _ => crate::app::Page::Preview,
    };
    let calibrating = args.get("--page").is_some_and(|p| p == "calibrate");
    let step = args.get("--step").and_then(|s| s.parse().ok()).unwrap_or(0);
    let scale: f32 = args.get("--scale").and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let file = args.positional.first().map(PathBuf::from);
    let sim = match sim_flags(&args) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let shot = crate::screenshot::Shot {
        size,
        page,
        calibrating,
        step,
        advanced: args.has("--advanced"),
        settings: args.get("--settings").map(PathBuf::from),
        scale,
        saving: args.has("--saving"),
        assembly: args.has("--assembly"),
        item: args.get("--item").and_then(|s| s.parse().ok()).unwrap_or(0),
        quit: args.has("--quit"),
        sim,
    };
    let done = match &script {
        Some(script) => crate::screenshot::run_script(file, script, &out, shot),
        None => crate::screenshot::take(file, &out, shot).map(|()| eprintln!("SAVED {}", out.display())),
    };
    match done {
        Ok(()) => EXIT_OK,
        Err((code, msg)) => {
            eprintln!("{msg}");
            code
        }
    }
}
