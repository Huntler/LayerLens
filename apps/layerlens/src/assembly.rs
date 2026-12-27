//! A project's printed parts put together: every plate is simulated, taken apart into its objects, and each object goes
//! where the slicer's assembly view has it.

use std::sync::{Arc, Mutex};

use layerlens_beads::{self as beads, BeadPrint, Part, Placement};
use layerlens_gcode::{self as gcode, AssemblyPart, Bounds, Cancel, Progress, Toolpaths};
use layerlens_inspect::{FitPart, Report, look_again, measure};
use layerlens_optics::Filament;
use layerlens_render::{Scene, Setting, wgpu};
use layerlens_simulate::config::SimConfig;

use crate::inspect::{self, Inspection};
use crate::jobs::Job;
use crate::sim;

/// What an assembly is built from.
pub struct Request {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// The `.gcode.3mf`.
    pub source: Arc<Vec<u8>>,
    pub plan: Arc<gcode::Assembly>,
    /// The filament diameter, when not the file's.
    pub filament_diameter: Option<f32>,
    /// The simulation, or `None` for the lines as sliced.
    pub sim: Option<SimConfig>,
    pub filaments: Vec<Filament>,
    pub setting: Setting,
}

/// The parts put together, in the order of the plan.
pub struct Built {
    pub scene: Scene,
    /// The filaments the parts are printed with.
    pub used: [bool; 16],
    /// Names of parts that are not in the G-code.
    pub missing: Vec<String>,
    /// Flaws of the parts, and how they fit.
    pub inspection: Inspection,
}

/// The share of the bar that the printing takes; the rest is measuring.
const PRINTING: f32 = 0.95;

/// Whether most of a part is made of something soft.
fn is_soft(print: &BeadPrint, paths: &Toolpaths) -> bool {
    let mut beads = [0usize; 16];
    print.beads.iter().for_each(|b| beads[usize::from(b.filament & 15)] += 1);
    let most = (0..16).max_by_key(|i| beads[*i]).unwrap_or(0);
    let kind = paths.tools.get(most).and_then(|t| t.kind.as_deref()).unwrap_or_default().to_ascii_uppercase();
    ["TPU", "TPE", "TPC", "PEBA", "FLEX", "EVA"].iter().any(|k| kind.contains(k))
}

/// A plate with the parts on it.
struct Plate<'a> {
    number: u32,
    paths: Toolpaths,
    parts: &'a [AssemblyPart],
    /// Per part, what is printed for it; empty when the G-code does not have it.
    boxes: Vec<Bounds>,
}

/// Where the middle of the assembly stands, mm. Its lowest point is at 0.
const MIDDLE: [f32; 2] = [128.0, 128.0];

/// Prints and assembles plate after plate. `show` gets the scene of all parts so far, first without any.
pub fn build(req: &Request, progress: &dyn Progress, cancel: &Cancel, show: &mut dyn FnMut(&Scene)) -> Result<Built, String> {
    let mut plates = read_plates(req, cancel)?;
    let boxes = || plates.iter().flat_map(|p| p.parts.iter().zip(&p.boxes));
    let whole = boxes().fold(Bounds::EMPTY, |all, (part, b)| all.union(&Placement(part.placement).bounds(b)));
    if whole.is_empty() {
        return Err("none of its parts is in the G-code".into());
    }
    let missing = req.plan.missing.iter().chain(boxes().filter(|(_, b)| b.is_empty()).map(|(part, _)| &part.name)).cloned().collect();
    let [cx, cy, _] = whole.center();
    let offset = [MIDDLE[0] - cx, MIDDLE[1] - cy, -whole.min[2]];
    let stage = Placement::IDENTITY.moved(offset).bounds(&whole);

    let mut scene = Scene::assembly(&req.device, &req.queue, stage, &req.filaments, req.setting.clone());
    show(&scene);
    let mut done: Vec<Part> = Vec::new();
    let mut fits: Vec<FitPart> = Vec::new();
    let mut inspection = Inspection {
        report: Report::default(),
        coarse: inspect::Coarse::default(),
        support: None,
        prints: Vec::new(),
        plans: Vec::new(),
        names: Vec::new(),
    };
    let mut used = [false; 16];
    let count = plates.len() as f32;
    for (i, plate) in plates.drain(..).enumerate() {
        let label = label(&plate);
        // The simulation counts each of its stages from 0 again; the bar only goes forward.
        let most = Mutex::new(0.0f32);
        let report = |_: &str, f: f32| {
            let f = most.lock().map_or(f, |mut m| {
                *m = m.max(f.clamp(0.0, 1.0));
                *m
            });
            progress.report(&label, (i as f32 + f) / count * PRINTING);
        };
        report("", 0.0);
        let print = match &req.sim {
            Some(config) => sim::print(&plate.paths, config, 0.0, &report, cancel)?,
            None => beads::nominal(&plate.paths),
        };
        let plans = beads::nominal(&plate.paths).split(&plate.boxes);
        for ((part, mut own), plan) in plate.parts.iter().zip(print.split(&plate.boxes)).zip(plans) {
            own.beads.iter().for_each(|b| used[usize::from(b.filament & 15)] = true);
            let placement = Placement(part.placement).moved(offset);
            let mut looked = inspect::look_over(&mut own, &plan, &(), cancel)?;
            let at = done.len() as u32;
            inspection.report.findings.extend(looked.report.findings.drain(..).map(|f| f.placed(at, &placement)));
            // A large print is followed in larger cells; keep the largest of all the parts.
            inspection.coarse = inspection.coarse.and(looked.coarse);
            // The part whose supports come off worst counts.
            inspection.support = [inspection.support, looked.support].into_iter().flatten().reduce(f32::max);
            inspection.names.push(part.name.clone());
            let (plan, layers) = looked.plans.remove(0);
            let print = Part { placement, ..looked.prints.remove(0) };
            fits.push(FitPart { plan: Part { bvh: plan.clone(), placement }, print: print.clone(), flexible: is_soft(&own, &plate.paths) });
            inspection.plans.push((plan, layers));
            done.push(print);
        }
        if cancel.is_cancelled() {
            return Err("cancelled".into());
        }
        scene = scene.with_parts(&req.device, done.clone()).ok_or("it does not fit this GPU")?;
        show(&scene);
    }
    let measuring = |stage: &str, f: f32| progress.report(stage, PRINTING + (1.0 - PRINTING) * f);
    inspection.report.joints = measure(&fits, &measuring, cancel).ok_or("cancelled")?;
    // Put together, the parts stand in each other's way; a flaw is as bad as on its own.
    look_again(&done, &mut inspection.report.findings);
    inspection.report.sort();
    inspection.prints = done;
    Ok(Built { scene, used, missing, inspection })
}

/// Reads all plates with parts first: their boxes tell how large the assembly gets.
fn read_plates<'a>(req: &'a Request, cancel: &Cancel) -> Result<Vec<Plate<'a>>, String> {
    let opts = gcode::Options { filament_diameter_override: req.filament_diameter, motion_log: true, ..Default::default() };
    let read = |parts: &'a [AssemblyPart]| {
        let number = parts[0].plate;
        let paths = gcode::read_3mf(&req.source, number, &opts, &(), cancel).map_err(|e| e.to_string())?;
        let of = |part: &AssemblyPart| paths.objects.iter().find(|o| o.id == part.object).map_or(Bounds::EMPTY, |o| o.bounds);
        let boxes = parts.iter().map(of).collect();
        Ok(Plate { number, paths, parts, boxes })
    };
    req.plan.parts.chunk_by(|a, b| a.plate == b.plate).map(read).collect()
}

/// `PLATE 8 · ELECTRONICS POD, ROOF COVER +3`.
fn label(plate: &Plate) -> String {
    let names: Vec<String> = plate.parts.iter().take(2).map(|p| p.name.to_uppercase()).collect();
    let more = plate.parts.len().saturating_sub(2);
    let more = if more > 0 { format!(" +{more}") } else { String::new() };
    format!("PLATE {} · {}{more}", plate.number, names.join(", "))
}

/// What an assembly depends on besides the file: the simulation and the filament diameter.
pub type Key = (Option<SimConfig>, Option<f32>);

/// The assembly as the app holds it.
#[derive(Default)]
pub struct State {
    /// The view shows the assembly instead of a plate.
    pub shown: bool,
    /// The assembly, or as much of it as is printed.
    pub scene: Option<Scene>,
    /// The filaments it uses, known at the end.
    pub used: Option<[bool; 16]>,
    /// What is wrong with it, known at the end.
    pub inspection: Option<Arc<Inspection>>,
    /// What `scene` or the running job is built with.
    pub key: Option<Key>,
    pub job: Option<Job<Built>>,
    /// The latest picture from the job.
    live: Arc<Mutex<Option<Scene>>>,
}

impl State {
    /// Stops the job; what it still shows goes nowhere. The scene stays until there is a new one.
    pub fn stop(&mut self) {
        if let Some(j) = self.job.take() {
            j.cancel.cancel();
        }
        self.live = Arc::default();
        self.key = None;
    }

    /// Starts to build, in the background unless `headless`.
    pub fn start(&mut self, req: Request, headless: bool, repaint: Arc<dyn Fn() + Send + Sync>) {
        self.stop();
        self.key = Some((req.sim.clone(), req.filament_diameter));
        self.used = None;
        self.inspection = None;
        let (live, redraw) = (self.live.clone(), repaint.clone());
        let work = move |progress: &dyn Progress, cancel: &Cancel| {
            build(&req, progress, cancel, &mut |scene| {
                if let Ok(mut slot) = live.lock() {
                    *slot = Some(scene.clone());
                }
                redraw();
            })
        };
        let first = "READING THE PLATES";
        self.job = Some(if headless { Job::run_now(first, work) } else { Job::spawn(first, move || repaint(), work) });
    }

    /// The new picture, if there is one.
    pub fn take_live(&self) -> Option<Scene> {
        self.live.lock().ok().and_then(|mut s| s.take())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use layerlens_gcode::synth;

    /// A zip without compression.
    fn zip(files: &[(&str, String)]) -> Vec<u8> {
        let crc = |data: &[u8]| {
            !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }))
        };
        let (mut out, mut index) = (Vec::new(), Vec::new());
        for (name, text) in files {
            let (at, size) = (out.len() as u32, text.len() as u32);
            let mut common = vec![20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
            [crc(text.as_bytes()), size, size].iter().for_each(|v| common.extend(v.to_le_bytes()));
            common.extend((name.len() as u32).to_le_bytes()); // and no extra field
            out.extend([b"PK\x03\x04", &common[..], name.as_bytes(), text.as_bytes()].concat());
            index.extend([b"PK\x01\x02\x14\x00", &common[..], &[0; 10], &at.to_le_bytes(), name.as_bytes()].concat());
        }
        let (at, count) = (out.len() as u32, (files.len() as u16).to_le_bytes());
        let size = (index.len() as u32).to_le_bytes();
        out.extend([&index[..], b"PK\x05\x06\0\0\0\0", &count, &count, &size, &at.to_le_bytes(), &[0, 0]].concat());
        out
    }

    /// A project of two cylinders on two plates; the second one stands on the first, on its side.
    pub fn project() -> Vec<u8> {
        let plate = |id: u32| synth::cylinder(20.0, 6.0, [100.0, 100.0]).replace(";LAYER_CHANGE\n", &format!(";LAYER_CHANGE\n; OBJECT_ID: {id}\n"));
        let place = |k: u32| {
            format!(
                r#"<plate><metadata key="plater_id" value="{k}"/><model_instance><metadata key="object_id" value="{k}"/>
                <metadata key="instance_id" value="0"/><metadata key="identify_id" value="{}"/></model_instance></plate>"#,
                100 + k
            )
        };
        let item = |k: u32, x: f32| format!(r#"<item objectid="{k}" transform="1 0 0 0 1 0 0 0 1 {x} 100 0"/>"#);
        let settings = format!(
            r#"<config><object id="1"><metadata key="name" value="Base"/></object><object id="2"><metadata key="name" value="Top"/></object>{}{}
            <assemble><assemble_item object_id="1" instance_id="0" transform="1 0 0 0 1 0 0 0 1 0 0 0"/>
            <assemble_item object_id="2" instance_id="0" transform="1 0 0 0 0 1 0 -1 0 0 0 16"/></assemble></config>"#,
            place(1),
            place(2)
        );
        zip(&[
            ("3D/3dmodel.model", format!("<model><build>{}{}</build></model>", item(1, 100.0), item(2, 407.2))),
            ("Metadata/model_settings.config", settings),
            ("Metadata/plate_1.gcode", plate(101)),
            ("Metadata/plate_2.gcode", plate(102)),
        ])
    }

    #[test]
    fn plates_become_an_assembly() {
        let Ok((device, queue)) = layerlens_render::headless_device() else { return };
        let source = Arc::new(project());
        let plan = Arc::new(gcode::assembly_3mf(&source).expect("reads").expect("an assembly"));
        let filaments = vec![Filament::from_color("White", [240; 3])];
        let sim = Some(SimConfig { method: layerlens_simulate::config::Method::Process, ..Default::default() });
        let req = Request { device, queue, source, plan, filament_diameter: None, sim, filaments, setting: Setting::studio() };
        let (mut shown, last) = (0, Mutex::new(0.0f32));
        let forward = |_: &str, f: f32| {
            let mut last = last.lock().expect("progress");
            assert!(f >= *last - 1e-3 && f <= 1.0, "{f} after {last}");
            *last = f;
        };
        let built = build(&req, &forward, &Cancel::new(), &mut |_| shown += 1).expect("builds");
        assert_eq!(shown, 3, "the empty stage, then once per plate");
        // The second one stands on the first.
        let found = &built.inspection;
        assert_eq!(found.names, ["Base", "Top"]);
        let [joint] = &found.report.joints[..] else { panic!("{} joints", found.report.joints.len()) };
        assert!(joint.parts == [0, 1] && joint.print.press < 0.05 && joint.normal[2] > 0.9, "{joint:?}");
        assert!(built.missing.is_empty() && built.used[0] && !built.used[1]);
        let b = built.scene.bounds();
        // 6 mm lying, 20 mm standing on it.
        assert!(b.min[2].abs() < 0.01 && (b.max[2] - 26.0).abs() < 0.6, "{b:?}");
        assert!((b.center()[0] - 128.0).abs() < 0.01);
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(build(&req, &(), &cancel, &mut |_| ()).err().as_deref(), Some("cancelled"));
    }
}
