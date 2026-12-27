//! The INSPECT page: what is wrong with the print and how the parts fit, found by `layerlens-inspect`. A list on the left,
//! rings in the picture, and a close look at the chosen one, cut open where it hides.

use std::sync::Arc;

use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use layerlens_beads::{self as beads, BeadPrint, Bvh, Part, Placement};
use layerlens_gcode::{Bounds, Cancel, Progress};
use layerlens_inspect::{self as inspect, Finding, Joint, Kind, Patch, Probe, Report, Severity, Tolerances, Verdict};
use layerlens_render::{Camera, CameraFrame, ColorBy, View};

use crate::theme::{self, Type, m, tok};
use crate::tour::Spot;

/// How coarsely a large print was simulated: the size of its cells, mm, where the simulation made them larger.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Coarse {
    /// The cells the heat was followed in, mm.
    pub heat: Option<f32>,
    /// The cells the stress (warping, layer splitting) was solved in, mm.
    pub stress: Option<f32>,
}

impl Coarse {
    /// From the notes of a print; a print that was not simulated has none.
    pub fn of(print: &BeadPrint) -> Coarse {
        let cell = |kind: beads::NoteKind| print.notes.iter().find(|n| n.kind == kind).map(|n| n.value);
        Coarse { heat: cell(beads::NoteKind::CoarseHeat), stress: cell(beads::NoteKind::CoarseStress) }
    }

    /// Several prints together: per field the larger of the cells.
    pub fn and(self, other: Coarse) -> Coarse {
        let most = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, None) => a,
            (None, b) => b,
        };
        Coarse { heat: most(self.heat, other.heat), stress: most(self.stress, other.stress) }
    }

    /// A short sentence for users; `None` when the print was followed finely enough.
    pub fn text(&self) -> Option<String> {
        let mm = |v: f32| format!("{v:.1} mm");
        let followed = match (self.heat, self.stress) {
            (Some(h), Some(s)) => format!("heat was followed in cells of {} and stress in cells of {}", mm(h), mm(s)),
            (Some(h), None) => format!("heat was followed in cells of {}", mm(h)),
            (None, Some(s)) => format!("stress was followed in cells of {}", mm(s)),
            (None, None) => return None,
        };
        let last = if self.heat.is_some() && self.stress.is_some() {
            "Small details of both are less certain."
        } else {
            "Its small details are less certain."
        };
        Some(format!("This print is large: {followed}. {last}"))
    }
}

/// What was found, and the plastic it was found in.
pub struct Inspection {
    pub report: Report,
    /// How coarsely a large print was simulated.
    pub coarse: Coarse,
    /// How firmly supports hold on to the part, as a share of solid plastic; `None` without supports or a simulation.
    pub support: Option<f32>,
    /// The printed parts; a plate is one.
    pub prints: Vec<Part>,
    /// Their planned lines and the top and height of every layer.
    pub plans: Vec<(Arc<Bvh>, Vec<[f32; 2]>)>,
    /// Their names; empty for a plate.
    pub names: Vec<String>,
}

/// Looks a simulated print over, marks its beads and builds its tree. `plan` is the print as sliced, in the same coordinates.
pub fn look_over(print: &mut BeadPrint, plan: &BeadPrint, progress: &dyn Progress, cancel: &Cancel) -> Result<Inspection, String> {
    progress.report("INSPECTING", 0.0);
    let plan = beads::build(plan, &Default::default(), cancel).ok_or("cancelled")?;
    let found = inspect::find(print, &plan, cancel).ok_or("cancelled")?;
    print.beads.iter_mut().zip(&found.marks).for_each(|(b, mark)| b.mark(*mark));
    progress.report("INSPECTING", 0.5);
    let tree = beads::build(print, &Default::default(), cancel).ok_or("cancelled")?;
    let part = Part { bvh: Arc::new(tree), placement: Placement::IDENTITY };
    let mut report = Report { findings: found.findings, joints: Vec::new() };
    if !part.bvh.beads.is_empty() {
        inspect::look_all(std::slice::from_ref(&part), &mut report.findings);
    }
    report.sort();
    progress.report("INSPECTING", 1.0);
    let coarse = Coarse::of(print);
    let support = print.notes.iter().find(|n| n.kind == beads::NoteKind::Support).map(|n| n.value);
    Ok(Inspection { report, coarse, support, prints: vec![part], plans: vec![(Arc::new(plan), print.layers.clone())], names: Vec::new() })
}

impl Inspection {
    pub fn name(&self, part: u32) -> &str {
        self.names.get(part as usize).map_or("PART", String::as_str)
    }

    /// The line a ray meets first: its part and its measures.
    fn probe(&self, o: [f32; 3], d: [f32; 3], hidden: u16) -> Option<(u32, [f32; 3], Probe)> {
        let mut far = 1e5;
        let mut best = None;
        for (i, part) in self.prints.iter().enumerate().filter(|(_, p)| !p.bvh.nodes.is_empty()) {
            let to = part.placement.inverse();
            let shown = |b: &beads::GpuBead| hidden >> b.unpack().feature & 1 == 0;
            if let Some(h) = beads::trace(&part.bvh, to.apply(o), to.turn(d), 0.0, far, shown) {
                far = h.t;
                best = Some(i);
            }
        }
        let i = best?;
        let world = [0, 1, 2].map(|k| o[k] + d[k] * far);
        let (plan, layers) = self.plans.get(i)?;
        let probe = inspect::probe(&self.prints[i].bvh, plan, layers, self.prints[i].placement.inverse().apply(world))?;
        Some((i as u32, world, probe))
    }

    /// The box around the patches of a joint.
    fn extent(joint: &Joint) -> Bounds {
        let mut b = Bounds::EMPTY;
        joint.patches.iter().for_each(|p| b.add(p.at));
        b
    }
}

/// One entry of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Finding(usize),
    Joint(usize),
}

/// What the page shows.
pub struct State {
    pub selected: Option<Item>,
    /// Minor flaws and joints that fit are listed as well.
    pub all: bool,
    /// The print is grey and its flaws are coloured.
    pub marks: bool,
    pub cut: bool,
    /// How far in front of the spot the cut lies, mm.
    pub depth: f32,
    /// The whole extent of the chosen one, not only its worst spot.
    pub whole: bool,
    pub tolerances: Tolerances,
    /// The camera of the whole print while a spot is looked at.
    pub home: Option<Camera>,
    /// Where the elements a tutorial points at were drawn in the last frame of the panel.
    #[allow(dead_code)] // read by the tutorials
    pub spots: Vec<(Spot, Rect)>,
}

impl Default for State {
    fn default() -> Self {
        State {
            selected: None,
            all: false,
            marks: true,
            cut: false,
            depth: 0.0,
            whole: false,
            tolerances: Tolerances::default(),
            home: None,
            spots: Vec::new(),
        }
    }
}

pub fn color(severity: Option<Severity>) -> Color32 {
    match severity {
        Some(Severity::Severe) => tok::BAD,
        Some(Severity::Moderate) => tok::WARN,
        Some(Severity::Minor) => tok::MUTED,
        None => tok::GOOD,
    }
}

/// Half the size of what a close look frames, mm.
const CLOSE: [f32; 2] = [3.0, 10.0];

fn around(at: [f32; 3], r: f32) -> Bounds {
    Bounds { min: at.map(|v| v - r), max: at.map(|v| v + r) }
}

fn grown(b: Bounds, by: f32) -> Bounds {
    Bounds { min: b.min.map(|v| v - by), max: b.max.map(|v| v + by) }
}

/// The spot of a joint worth looking at.
fn spot(joint: &Joint, t: &Tolerances) -> [f32; 3] {
    if joint.verdict(t) == Verdict::Open { joint.open_at } else { joint.at }
}

/// The axis that lies most along the faces of a joint that are closest around `at`, so that a cut across it shows their gap.
fn along_faces(joint: &Joint, at: [f32; 3]) -> [f32; 3] {
    let near = |p: &&Patch| (0..3).all(|i| (p.at[i] - at[i]).abs() < CLOSE[1]);
    let faces: Vec<([f32; 3], f32)> =
        joint.patches.iter().filter(near).filter_map(|p| p.print.map(|g| (p.normal, (0.1 - g).max(0.0) + 0.01))).collect();
    let across = |d: &[f32; 3]| faces.iter().map(|(n, w)| w * (d[0] * n[0] + d[1] * n[1] + d[2] * n[2]).abs()).sum::<f32>();
    let ways = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    ways.into_iter().min_by(|a, b| across(a).total_cmp(&across(b))).unwrap_or(ways[0])
}

impl State {
    /// The entries as listed: joints first, the worst on top.
    pub fn items(&self, report: &Report) -> Vec<Item> {
        let mut joints: Vec<(usize, Option<Severity>, f32)> = report
            .joints
            .iter()
            .enumerate()
            .map(|(i, j)| (i, j.verdict(&self.tolerances).severity(), j.print.press.max(j.open)))
            .filter(|(_, s, _)| self.all || s.is_some_and(|s| s > Severity::Minor))
            .collect();
        joints.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.total_cmp(&a.2)));
        let findings = report.findings.iter().enumerate().filter(|(_, f)| self.all || f.severity > Severity::Minor);
        joints.into_iter().map(|j| Item::Joint(j.0)).chain(findings.map(|(i, _)| Item::Finding(i))).collect()
    }

    /// Goes to an entry, or back to the whole print. Moves the camera.
    pub fn select(&mut self, item: Option<Item>, report: &Report, camera: &mut Camera) {
        self.selected = item;
        (self.depth, self.whole) = (0.0, false);
        let view = match item {
            Some(Item::Finding(i)) => report.findings.get(i).map(|f| {
                self.cut = f.hidden;
                f.view
            }),
            Some(Item::Joint(i)) => report.joints.get(i).map(|j| {
                self.cut = true;
                along_faces(j, spot(j, &self.tolerances))
            }),
            None => None,
        };
        let Some(d) = view else {
            self.selected = None;
            if let Some(home) = self.home.take() {
                *camera = home;
            }
            return;
        };
        self.home.get_or_insert(*camera);
        // A little from the side: straight on, a cut looks flat.
        let aside = if self.cut { [0.25, 0.2] } else { [0.0, 0.0] };
        let yaw = if d[0].abs().max(d[1].abs()) < 0.01 { 0.0 } else { d[0].atan2(-d[1]) + aside[0] };
        *camera = Camera { yaw, pitch: d[2].clamp(-1.0, 1.0).asin() + aside[1], zoom: 1.0, pan: [0.0; 2] }.clamped();
    }

    /// The entry after or before the chosen one.
    pub fn step(&mut self, by: isize, report: &Report, camera: &mut Camera) {
        let items = self.items(report);
        if items.is_empty() {
            return;
        }
        let at = self.selected.and_then(|s| items.iter().position(|i| *i == s));
        let next = match at {
            Some(at) => (at as isize + by).rem_euclid(items.len() as isize) as usize,
            None if by < 0 => items.len() - 1,
            None => 0,
        };
        self.select(Some(items[next]), report, camera);
    }

    /// The spot of the chosen entry, the direction the cut faces and the whole extent.
    fn chosen(&self, report: &Report) -> Option<([f32; 3], [f32; 3], Bounds)> {
        match self.selected? {
            Item::Finding(i) => report.findings.get(i).map(|f| (f.at, f.view, f.bounds)),
            Item::Joint(i) => report.joints.get(i).map(|j| {
                let at = spot(j, &self.tolerances);
                (at, along_faces(j, at), Inspection::extent(j))
            }),
        }
    }

    /// The view of the print with what the page adds to it.
    pub fn view(&self, mut view: View, report: &Report) -> View {
        // The parts of a joint keep their colours, to tell them apart.
        if self.marks && !matches!(self.selected, Some(Item::Joint(_))) {
            view.color_by = ColorBy::Findings;
        }
        view.max_layer = None;
        let Some((at, facing, extent)) = self.chosen(report) else { return view };
        let s = extent.size();
        let r = (0.6 * s[0].max(s[1]).max(s[2])).clamp(CLOSE[0], CLOSE[1]);
        let r = if matches!(self.selected, Some(Item::Joint(_))) { CLOSE[0] } else { r };
        view.frame = Some(if self.whole { grown(extent, 3.0) } else { around(at, r) });
        view.section =
            (self.cut && !self.whole).then(|| [facing[0], facing[1], facing[2], (0..3).map(|i| at[i] * facing[i]).sum::<f32>() + self.depth]);
        view
    }
}

/// What a click in the panel asks for.
pub enum Action {
    Select(Option<Item>),
    Step(isize),
    TurnOnSimulation,
    /// Stop the running check: the simulation goes off.
    StopSimulation,
    Calibrate,
    ShowAssembly,
}

/// What the panel has to know besides the inspection.
pub struct Status {
    pub loaded: bool,
    pub simulated: bool,
    pub busy: bool,
    /// The project has an assembly, and whether it is shown.
    pub assembly: Option<bool>,
    /// How long ago the printer was calibrated, in words ("12 days ago"); `None` when it never was.
    pub calibrated: Option<String>,
    /// The stage and the share done of the job that simulates the print.
    pub progress: Option<(String, f32)>,
}

/// The left column. In `advanced` mode it shows all numbers; `foot` draws what the app adds at its end.
pub fn panel(
    ui: &mut Ui,
    state: &mut State,
    found: Option<&Inspection>,
    status: &Status,
    advanced: bool,
    foot: &mut dyn FnMut(&mut Ui),
) -> Option<Action> {
    let mut action = None;
    state.spots.clear();
    egui::ScrollArea::vertical().id_salt("left_inspect").auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(m::MARGIN as i8, 0)).show(ui, |ui| {
            ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            ui.add_space(18.0);
            theme::eyebrow(ui, "CHECK");
            ui.add_space(8.0);
            match found {
                Some(found) => {
                    action = summary(ui, state, found, status, advanced);
                    action = card(ui, state, found).or(action.take());
                    action = lists(ui, state, found, advanced).or(action.take());
                }
                None => action = nothing_yet(ui, state, status),
            }
            ui.add_space(14.0);
            foot(ui);
            ui.add_space(24.0);
        });
    });
    action
}

impl State {
    /// Notes where an element of a tutorial is, as far as it can be seen.
    fn spot_at(&mut self, ui: &Ui, spot: Spot, rect: Rect) {
        let seen = rect.intersect(ui.clip_rect());
        if seen.is_positive() {
            self.spots.push((spot, seen));
        }
    }
}

fn text(ui: &mut Ui, s: &str, color: Color32) {
    theme::text(ui, s, color);
}

/// A large title that wraps.
pub fn heading(ui: &mut Ui, s: &str, color: Color32) {
    ui.add(egui::Label::new(theme::job(s, Type::Display(20), color)).wrap());
}

fn nothing_yet(ui: &mut Ui, state: &mut State, status: &Status) -> Option<Action> {
    if status.simulated
        && let Some((stage, done)) = &status.progress
    {
        return running(ui, stage, *done);
    }
    let mut action = None;
    if !status.loaded {
        text(ui, "Open a G-code file first.", tok::MUTED);
    } else if !status.simulated {
        heading(ui, "Will it print well?", tok::INK_STRONG);
        let what = "LayerLens lays down every line like a real printer and shows what goes wrong: plastic that falls, \
                    strings, gaps, lifted corners. This takes seconds to two minutes.";
        text(ui, what, tok::MUTED);
        ui.add_space(6.0);
        action = check_button(ui, state);
    } else if status.busy {
        text(ui, "The check follows when the print is simulated.", tok::MUTED);
    } else {
        text(ui, "There is nothing to check.", tok::MUTED);
    }
    fit_button(ui, status).or(action)
}

fn check_button(ui: &mut Ui, state: &mut State) -> Option<Action> {
    let button = theme::button(ui, "CHECK THIS PRINT", true, true, ui.available_width());
    state.spot_at(ui, Spot::CheckButton, button.rect);
    button.clicked().then_some(Action::TurnOnSimulation)
}

/// The check while it runs.
fn running(ui: &mut Ui, stage: &str, done: f32) -> Option<Action> {
    heading(ui, "Printing it in the computer…", tok::INK_STRONG);
    ui.add_space(4.0);
    theme::param_row(ui, stage, &format!("{:.0} %", done * 100.0), false);
    theme::progress_bar(ui, done);
    ui.add_space(6.0);
    theme::button(ui, "CANCEL", false, true, ui.available_width()).clicked().then_some(Action::StopSimulation)
}

fn fit_button(ui: &mut Ui, status: &Status) -> Option<Action> {
    let ask = status.assembly == Some(false) && {
        let b = theme::button(ui, "CHECK HOW THE PARTS FIT", false, true, ui.available_width());
        b.on_hover_text("Prints all plates and puts the parts together").clicked()
    };
    ask.then_some(Action::ShowAssembly)
}

/// How many joints are worse than a small thing.
fn bad_joints(report: &Report, t: &Tolerances) -> usize {
    report.joints.iter().filter(|j| j.verdict(t).severity().is_some_and(|s| s > Severity::Minor)).count()
}

/// The flaws and joints worth a look, as one sentence.
fn counts(report: &Report, t: &Tolerances) -> String {
    let (severe, moderate) = (report.count(Severity::Severe), report.count(Severity::Moderate));
    let flaws = |n: usize| if n == 1 { "flaw" } else { "flaws" };
    let found = match (severe, moderate) {
        (0, 0) => "No severe or moderate flaws".to_string(),
        (s, 0) => format!("{s} severe {}", flaws(s)),
        (0, n) => format!("{n} moderate {}", flaws(n)),
        (s, n) => format!("{s} severe and {n} moderate flaws"),
    };
    match bad_joints(report, t) {
        0 => format!("{found}."),
        1 => format!("{found}, and 1 joint to look at."),
        k => format!("{found}, and {k} joints to look at."),
    }
}

/// The counts as a table, with what the simulation measured of the supports.
fn readouts(ui: &mut Ui, state: &State, found: &Inspection) {
    let report = &found.report;
    for s in Severity::ALL {
        let n = report.count(s);
        theme::readout(ui, &format!("{} FLAWS", s.label()), &n.to_string(), if n > 0 { color(Some(s)) } else { tok::FAINT });
    }
    if !report.joints.is_empty() {
        let bad = bad_joints(report, &state.tolerances);
        theme::readout(ui, "JOINTS TO CHECK", &format!("{bad} OF {}", report.joints.len()), if bad > 0 { tok::WARN } else { tok::GOOD });
    }
    if let Some(holds) = found.support {
        theme::readout(ui, "SUPPORTS HOLD BY", &format!("{:.0} % OF SOLID", holds * 100.0), tok::MUTED);
    }
}

/// How far the verdicts can be trusted, said where they are read.
fn trust(ui: &mut Ui, calibrated: Option<&str>) -> Option<Action> {
    let Some(when) = calibrated else {
        text(ui, "A guess: your printer is not calibrated yet.", tok::WARN);
        return theme::text_button(ui, "CALIBRATE").clicked().then_some(Action::Calibrate);
    };
    text(ui, &format!("Calibrated {when}; the limits are still estimates."), tok::MUTED);
    None
}

/// The headline and what stands behind it.
fn verdict(ui: &mut Ui, state: &State, found: &Inspection, status: &Status, advanced: bool) -> Option<Action> {
    let report = &found.report;
    let joints = report.joints.iter().filter_map(|j| j.verdict(&state.tolerances).severity());
    let worst = joints.chain(report.findings.iter().map(|f| f.severity)).max();
    let headline = match worst {
        Some(Severity::Severe) if status.assembly == Some(true) => "Will not go together well",
        Some(Severity::Severe) => "This print fails",
        Some(Severity::Moderate) if status.assembly == Some(true) => "Goes together, with flaws",
        Some(Severity::Moderate) => "Works, with flaws",
        _ => "Looks good",
    };
    let headline = if status.simulated { headline } else { "As planned, not simulated" };
    heading(ui, headline, color(worst.filter(|s| *s > Severity::Minor)));
    if advanced {
        readouts(ui, state, found);
    } else {
        text(ui, &counts(report, &state.tolerances), tok::INK);
    }
    let action = status.simulated.then(|| trust(ui, status.calibrated.as_deref())).flatten();
    if let Some(large) = found.coarse.text() {
        text(ui, &large, tok::MUTED);
    }
    action
}

fn summary(ui: &mut Ui, state: &mut State, found: &Inspection, status: &Status, advanced: bool) -> Option<Action> {
    let top = ui.cursor().min;
    let mut action = verdict(ui, state, found, status, advanced);
    state.spot_at(ui, Spot::Verdict, Rect::from_min_max(top, Pos2::new(top.x + ui.available_width(), ui.min_rect().max.y)));
    ui.add_space(4.0);
    if !status.simulated {
        action = check_button(ui, state).or(action);
    } else if state.selected.is_none() && !state.items(&found.report).is_empty() {
        let worst = theme::button(ui, "START WITH THE WORST", true, true, ui.available_width());
        action = worst.clicked().then_some(Action::Step(1)).or(action);
    }
    ui.add_space(2.0);
    theme::toggle(ui, "COLOUR THE FLAWS", &mut state.marks).on_hover_text("The print in grey, its flaws in yellow, orange and red");
    theme::toggle(ui, "LIST MINOR ONES AND GOOD JOINTS", &mut state.all);
    fit_button(ui, status).or(action)
}

/// Everything about the chosen entry.
fn card(ui: &mut Ui, state: &mut State, found: &Inspection) -> Option<Action> {
    let selected = state.selected?;
    let mut action = None;
    ui.add_space(8.0);
    egui::Frame::NONE.fill(tok::SUNKEN).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        match selected {
            Item::Finding(i) => {
                if let Some(f) = found.report.findings.get(i) {
                    finding_card(ui, f, found);
                }
            }
            Item::Joint(i) => {
                if let Some(j) = found.report.joints.get(i) {
                    joint_card(ui, j, found, &state.tolerances);
                }
            }
        }
        ui.add_space(4.0);
        if let Some(i) = theme::cells(ui, &["SPOT", "WHOLE"], Some(usize::from(state.whole)), true) {
            state.whole = i == 1;
        }
        if !state.whole {
            theme::toggle(ui, "CUT OPEN", &mut state.cut).on_hover_text("Take away what is in front of the spot (X)");
            if state.cut {
                theme::param_row(ui, "CUT IN FRONT", &format!("{:+.1} MM", state.depth), state.depth != 0.0);
                theme::slider(ui, "cut_depth", &mut state.depth, -10.0..=10.0, 0.0, 0.1);
            }
        }
        ui.horizontal(|ui| {
            for (label, a) in [("BACK", Action::Select(None)), ("PREV", Action::Step(-1)), ("NEXT", Action::Step(1))] {
                if theme::button(ui, label, label == "NEXT", true, 0.0).clicked() {
                    action = Some(a);
                }
            }
        });
    });
    action
}

fn title(ui: &mut Ui, title: &str, badge: &str, severity: Option<Severity>) {
    theme::hud(ui, badge, color(severity));
    text(ui, title, tok::INK_STRONG);
}

fn advice(ui: &mut Ui, [why, help]: [&str; 2]) {
    text(ui, why, tok::MUTED);
    if !help.is_empty() {
        text(ui, help, tok::INK);
    }
}

fn finding_card(ui: &mut Ui, f: &Finding, found: &Inspection) {
    title(ui, &sentence(f.kind.label()), f.severity.label(), Some(f.severity));
    if let Some(p) = f.part {
        theme::readout(ui, "PART", &found.name(p).to_uppercase(), tok::INK);
    }
    theme::readout(ui, "WORST", &f.kind.describe(f.value).to_uppercase(), tok::INK);
    let [a, b] = f.layers.map(|l| l + 1);
    theme::readout(ui, "LAYERS", &if a == b { a.to_string() } else { format!("{a} – {b}") }, tok::INK);
    theme::readout(ui, "LINES CONCERNED", &format!("{:.0} MM", f.length), tok::INK);
    if f.hidden {
        theme::readout(ui, "WHERE", "INSIDE", tok::MUTED);
    }
    advice(ui, f.kind.advice());
}

/// A gap or an overlap; deeper than the measurement reaches is shown as such.
fn mm(v: f32) -> String {
    let most = inspect::DEEPEST;
    if v.abs() < most - 0.01 {
        format!("{:.2}", if v.abs() < 0.005 { 0.0 } else { v })
    } else if v < 0.0 {
        format!("< -{most:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// An overlap that is left.
fn over(v: f32) -> String {
    if v < inspect::DEEPEST - 0.01 { format!("{v:.2}") } else { format!("> {:.1}", inspect::DEEPEST) }
}

fn joint_card(ui: &mut Ui, j: &Joint, found: &Inspection, t: &Tolerances) {
    let verdict = j.verdict(t);
    title(ui, &format!("{} and {}", found.name(j.parts[0]), found.name(j.parts[1])), verdict.label(), verdict.severity());
    theme::readout(ui, "MM", "PLANNED → PRINTED", tok::FAINT);
    let mut row = |label: &str, plan: String, print: String, help: &str| {
        theme::readout(ui, label, &format!("{plan} → {print}"), tok::INK).on_hover_text(help);
    };
    row("SMALLEST GAP", mm(j.plan.gap[0]), mm(j.print.gap[0]), "Where the model puts the parts; below 0 they overlap");
    row("MEDIAN GAP", mm(j.plan.gap[1]), mm(j.print.gap[1]), "Over all faces that are close to each other");
    row("OVERLAP LEFT", over(j.plan.press), over(j.print.press), "What still overlaps when the second part has moved to its best place");
    for (k, axis) in ["PLAY IN X", "PLAY IN Y", "PLAY IN Z"].iter().enumerate() {
        let show = |v: Option<f32>| v.map_or("–".into(), mm);
        if j.plan.play[k].is_some() || j.print.play[k].is_some() {
            row(axis, show(j.plan.play[k]), show(j.print.play[k]), "How far the second part can slide between its stops");
        }
    }
    theme::readout(ui, "FACES THAT OVERLAP", &format!("{:.0} %", 100.0 * j.blocked(t)), tok::INK);
    theme::readout(ui, "WIDEST OPEN FACE", &mm(j.open), tok::INK).on_hover_text("Where the plan has the faces touch");
    let seat = j.print.seat.iter().map(|v| v * v).sum::<f32>().sqrt();
    theme::readout(ui, "MOVED TO SEAT", &mm(seat), tok::INK).on_hover_text("How far the second part gives way until nothing overlaps");
    theme::readout(ui, "FACES", &format!("{:.0} MM²", j.area), tok::INK);
    if j.flexible {
        theme::readout(ui, "MATERIAL", "ONE IS SOFT", tok::MUTED);
    }
    advice(ui, verdict.advice());
}

/// `WALL OUT OF PLACE` as `Wall out of place`.
fn sentence(label: &str) -> String {
    let mut c = label.chars();
    c.next().map(|f| f.to_string() + &c.as_str().to_lowercase()).unwrap_or_default()
}

fn row(ui: &mut Ui, name: &str, value: &str, severity: Option<Severity>, selected: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    if selected || resp.hovered() {
        ui.painter().rect_filled(r, 0.0, tok::SUNKEN);
    }
    ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(if selected { 4.0 } else { 2.0 }, r.height())), 0.0, color(severity));
    let vw = theme::text_size(ui, value, Type::Hud).x;
    let name = theme::truncated(ui, name, Type::Body, r.width() - vw - 24.0);
    theme::text_at(
        ui,
        Pos2::new(r.min.x + 10.0, r.center().y),
        Align2::LEFT_CENTER,
        &name,
        Type::Body,
        if selected { tok::INK_STRONG } else { tok::INK },
    );
    theme::text_at(ui, Pos2::new(r.max.x - 4.0, r.center().y), Align2::RIGHT_CENTER, value, Type::Hud, tok::MUTED);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn lists(ui: &mut Ui, state: &mut State, found: &Inspection, advanced: bool) -> Option<Action> {
    let top = ui.cursor().min;
    let mut action = None;
    let items = state.items(&found.report);
    ui.spacing_mut().item_spacing.y = 2.0;
    if !found.report.joints.is_empty() {
        ui.add_space(14.0);
        theme::eyebrow(ui, "FIT");
        ui.add_space(8.0);
        for &item in &items {
            let Item::Joint(i) = item else { continue };
            let j = &found.report.joints[i];
            let v = j.verdict(&state.tolerances);
            let value = match v {
                Verdict::Clash | Verdict::Blocked | Verdict::Overlap | Verdict::Tight | Verdict::Squeezed => {
                    format!("{} {}", short(v), over(j.print.press))
                }
                Verdict::Open => format!("{} {:.2}", short(v), j.open),
                Verdict::Loose => format!("{} {:.2}", short(v), j.print.play.iter().flatten().copied().fold(f32::INFINITY, f32::min)),
                Verdict::Good => short(v).into(),
            };
            let name = format!("{} · {}", found.name(j.parts[0]), found.name(j.parts[1]));
            if row(ui, &name, &value, v.severity(), state.selected == Some(item)) {
                action = Some(Action::Select(Some(item)));
            }
        }
        if !items.iter().any(|i| matches!(i, Item::Joint(_))) {
            text(ui, "Every joint goes together.", tok::GOOD);
        }
        if advanced {
            tolerances(ui, &mut state.tolerances);
        }
    }
    ui.add_space(14.0);
    theme::eyebrow(ui, "FLAWS");
    for kind in Kind::ALL {
        let own: Vec<(usize, &Finding)> = items
            .iter()
            .filter_map(|i| if let Item::Finding(i) = i { Some((*i, &found.report.findings[*i])) } else { None })
            .filter(|(_, f)| f.kind == kind)
            .collect();
        if own.is_empty() {
            continue;
        }
        ui.add_space(8.0);
        theme::readout(ui, kind.label(), &own.len().to_string(), tok::FAINT);
        for (i, f) in own {
            let place = f.part.map_or_else(|| format!("Layer {}", f.layers[0] + 1), |p| found.name(p).to_string());
            let item = Item::Finding(i);
            if row(ui, &place, &f.kind.describe(f.value), Some(f.severity), state.selected == Some(item)) {
                action = Some(Action::Select(Some(item)));
            }
        }
    }
    if !items.iter().any(|i| matches!(i, Item::Finding(_))) {
        ui.add_space(8.0);
        text(ui, "Nothing worth a look.", tok::GOOD);
    }
    state.spot_at(ui, Spot::Flaws, Rect::from_min_max(top, Pos2::new(top.x + ui.available_width(), ui.min_rect().max.y)));
    action
}

fn short(v: Verdict) -> &'static str {
    match v {
        Verdict::Overlap => "OVERLAPS",
        Verdict::Clash => "NO FIT",
        Verdict::Blocked => "SPOT",
        _ => v.label(),
    }
}

fn tolerances(ui: &mut Ui, t: &mut Tolerances) {
    let d = Tolerances::default();
    ui.add_space(10.0);
    let rows: [(&str, &str, &mut f32, f32, f32, &str); 4] = [
        ("tol_tight", "TIGHT ABOVE", &mut t.tight, 0.2, d.tight, "Overlap that takes force"),
        ("tol_clash", "DOES NOT FIT ABOVE", &mut t.clash, 0.5, d.clash, "Overlap that force does not overcome"),
        ("tol_loose", "LOOSE ABOVE", &mut t.loose, 1.5, d.loose, "Play between two stops"),
        ("tol_open", "GAP ABOVE", &mut t.open, 1.0, d.open, "Distance of faces that should touch"),
    ];
    for (id, label, value, most, default, help) in rows {
        theme::param_row(ui, label, &format!("{value:.2} MM"), *value != default);
        theme::slider(ui, id, value, 0.0..=most, default, 0.01).on_hover_text(help);
    }
}

/// Where a world point is in the picture.
struct Lens<'a> {
    frame: &'a CameraFrame,
    rect: Rect,
    ppp: f32,
}

impl Lens<'_> {
    fn at(&self, p: [f32; 3]) -> Option<Pos2> {
        let [x, y] = self.frame.project(p)?;
        let q = Pos2::new(self.rect.min.x + x / self.ppp, self.rect.min.y + y / self.ppp);
        self.rect.contains(q).then_some(q)
    }
}

/// The most rings in the picture.
const RINGS: usize = 80;

/// Draws the rings over the picture; a click on one gives its entry.
pub fn overlay(ui: &Ui, rect: Rect, frame: &CameraFrame, state: &State, found: &Inspection, click: Option<Pos2>) -> Option<Item> {
    let lens = Lens { frame, rect, ppp: ui.ctx().pixels_per_point() };
    let p = ui.painter().with_clip_rect(rect);
    let report = &found.report;
    if let Some(item) = state.selected {
        if let Item::Joint(i) = item
            && let Some(j) = report.joints.get(i)
        {
            // On a cut, only what is near its face.
            let (at, facing, _) = state.chosen(report)?;
            let near = |p: &&Patch| state.whole || !state.cut || (0..3).map(|i| (p.at[i] - at[i]) * facing[i]).sum::<f32>().abs() < 1.5;
            for patch in j.patches.iter().filter(near) {
                if let (Some(gap), Some(at)) = (patch.print, lens.at(patch.at)) {
                    p.circle_filled(at, if state.whole { 2.0 } else { 3.0 }, gap_color(gap, &state.tolerances));
                }
            }
            legend(ui, rect, &state.tolerances);
        }
        let (at, ..) = state.chosen(report)?;
        let c = lens.at(at)?;
        // A bracket, so the spot itself stays free.
        let s = Stroke::new(1.5, tok::INK_STRONG);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let k = c + Vec2::new(x, y) * 26.0;
            p.line_segment([k, k - Vec2::new(x * 9.0, 0.0)], s);
            p.line_segment([k, k - Vec2::new(0.0, y * 9.0)], s);
        }
        return None;
    }
    let mut hit = None;
    for item in state.items(report).into_iter().take(RINGS) {
        let (at, severity, joint) = match item {
            Item::Finding(i) => (report.findings[i].at, Some(report.findings[i].severity), false),
            Item::Joint(i) => (spot(&report.joints[i], &state.tolerances), report.joints[i].verdict(&state.tolerances).severity(), true),
        };
        let Some(c) = lens.at(at) else { continue };
        // What lies inside or behind is drawn fainter.
        let seen = inspect::sees(&found.prints, at, frame.eye, 1.0);
        let tint = if seen { color(severity) } else { color(severity).gamma_multiply(0.6) };
        let near = ui.input(|i| i.pointer.hover_pos()).is_some_and(|q| q.distance(c) < 11.0);
        let s = Stroke::new(if near { 3.0 } else { 1.75 }, tint);
        if joint {
            let k = 8.0;
            let corners = [Vec2::new(0.0, -k), Vec2::new(k, 0.0), Vec2::new(0.0, k), Vec2::new(-k, 0.0)].map(|v| c + v);
            p.add(egui::Shape::closed_line(corners.to_vec(), s));
        } else {
            p.circle_stroke(c, 8.0, s);
        }
        if hit.is_none() && click.is_some_and(|q| q.distance(c) < 11.0) {
            hit = Some(item);
        }
    }
    hit
}

fn gap_color(gap: f32, t: &Tolerances) -> Color32 {
    if gap < -t.tight {
        tok::BAD
    } else if gap < t.tight {
        tok::WARN
    } else if gap < t.open {
        tok::GOOD
    } else {
        tok::ACCENT_INK
    }
}

fn legend(ui: &Ui, rect: Rect, t: &Tolerances) {
    let rows = [(-1.0, "OVERLAPS"), (0.0, "TOUCHES"), (0.5 * (t.tight + t.open), "CLEAR"), (9.0, "WIDE")];
    for (i, (gap, label)) in rows.iter().enumerate() {
        let y = rect.min.y + 22.0 + 18.0 * i as f32;
        ui.painter().circle_filled(Pos2::new(rect.min.x + 18.0, y), 4.0, gap_color(*gap, t));
        theme::text_at(ui, Pos2::new(rect.min.x + 30.0, y), Align2::LEFT_CENTER, label, Type::Hud, tok::OVERLAY);
    }
}

/// The measures of the line under the pointer, a line of text each.
pub fn measures(found: &Inspection, o: [f32; 3], d: [f32; 3], hidden: u16) -> Option<Vec<String>> {
    let (part, _, p) = found.probe(o, d, hidden)?;
    let mut out = Vec::new();
    if !found.names.is_empty() {
        out.push(found.name(part).to_uppercase());
    }
    out.push(format!("LAYER {} · {}", p.layer + 1, p.feature.label()));
    match p.plan {
        Some(plan) => {
            out.push(format!("WIDTH {:.2} OF {:.2} MM · HEIGHT {:.2} OF {:.2} MM", p.size[0], plan.size[0], p.size[1], plan.size[1]));
            out.push(format!("PLASTIC {:+.0} % · ASIDE {:.2} MM · UP {:+.2} MM", plan.flow * 100.0, plan.aside, plan.up));
        }
        None => out.push(format!("WIDTH {:.2} MM · NOT PLANNED HERE", p.size[0])),
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(severity: Severity, hidden: bool) -> Finding {
        Finding {
            kind: Kind::Sag,
            severity,
            value: 0.4,
            at: [10.0, 20.0, 5.0],
            spots: Vec::new(),
            bounds: around([10.0, 20.0, 5.0], 1.0),
            layers: [3, 4],
            length: 9.0,
            facing: [1.0, 0.0, 0.0],
            view: [1.0, 0.0, 0.0],
            hidden,
            part: None,
        }
    }

    #[test]
    fn going_through_the_list_and_back_keeps_the_camera() {
        let report = Report {
            findings: vec![finding(Severity::Severe, false), finding(Severity::Moderate, true), finding(Severity::Minor, false)],
            joints: Vec::new(),
        };
        let mut state = State::default();
        let mut camera = Camera { yaw: 0.9, ..Default::default() };
        let home = camera;
        assert_eq!(state.items(&report).len(), 2, "minor ones are not listed");
        state.step(1, &report, &mut camera);
        assert_eq!(state.selected, Some(Item::Finding(0)));
        assert!((camera.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-3 && !state.cut);
        let v = state.view(View::default(), &report);
        assert!(v.section.is_none() && v.frame.is_some_and(|f| (f.center()[0] - 10.0).abs() < 1e-3) && v.color_by == ColorBy::Findings);
        state.step(1, &report, &mut camera);
        assert_eq!(state.view(View::default(), &report).section, Some([1.0, 0.0, 0.0, 10.0]), "a hidden one is cut open");
        state.step(1, &report, &mut camera);
        assert_eq!(state.selected, Some(Item::Finding(0)), "around");
        state.select(None, &report, &mut camera);
        assert_eq!((camera, state.home), (home, None));
        // A list that changed under the selection shows the whole print.
        state.select(Some(Item::Finding(9)), &report, &mut camera);
        assert!(state.selected.is_none() && state.view(View::default(), &report).frame.is_none());
    }

    fn note(kind: beads::NoteKind, value: f32) -> beads::Note {
        beads::Note { kind, value, at: [0.0; 3], layers: [0, 0] }
    }

    #[test]
    fn a_coarse_print_says_so() {
        assert_eq!(Coarse::of(&BeadPrint::default()), Coarse::default(), "a print that was not simulated has no notes");
        assert_eq!(Coarse::default().text(), None);
        let heat_notes = BeadPrint { notes: vec![note(beads::NoteKind::Crack, 0.3), note(beads::NoteKind::CoarseHeat, 0.9)], ..Default::default() };
        let both_notes =
            BeadPrint { notes: vec![note(beads::NoteKind::CoarseHeat, 0.9), note(beads::NoteKind::CoarseStress, 2.6)], ..Default::default() };
        assert_eq!(Coarse::of(&heat_notes), Coarse { heat: Some(0.9), stress: None }, "a note that is no coarse one is left out");
        assert_eq!(Coarse::of(&both_notes), Coarse { heat: Some(0.9), stress: Some(2.6) });

        let heat_only = Coarse { heat: Some(0.9), stress: None };
        let stress_only = Coarse { heat: None, stress: Some(2.6) };
        assert_eq!(heat_only.and(stress_only), Coarse { heat: Some(0.9), stress: Some(2.6) });
        assert_eq!(stress_only.and(heat_only), Coarse { heat: Some(0.9), stress: Some(2.6) }, "either way round");
        assert_eq!(
            Coarse { heat: Some(0.4), stress: Some(1.0) }.and(Coarse { heat: Some(0.9), stress: Some(2.6) }),
            Coarse { heat: Some(0.9), stress: Some(2.6) },
            "the larger cell wins"
        );
        assert_eq!(Coarse::default().and(Coarse { heat: Some(1.2), stress: None }), Coarse { heat: Some(1.2), stress: None });

        assert_eq!(
            Coarse { heat: Some(0.9), stress: Some(2.6) }.text().as_deref(),
            Some("This print is large: heat was followed in cells of 0.9 mm and stress in cells of 2.6 mm. Small details of both are less certain.")
        );
        assert_eq!(
            heat_only.text().as_deref(),
            Some("This print is large: heat was followed in cells of 0.9 mm. Its small details are less certain.")
        );
        assert_eq!(
            stress_only.text().as_deref(),
            Some("This print is large: stress was followed in cells of 2.6 mm. Its small details are less certain.")
        );
    }

    /// The panel for a frame, with `events`; gives the action and whether `foot` was drawn.
    fn frame(ctx: &egui::Context, state: &mut State, found: Option<&Inspection>, status: &Status, events: Vec<egui::Event>) -> Option<Action> {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(m::LEFT_W, 900.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let (mut action, mut foot) = (None, false);
        ctx.run_ui(input, |ui| action = panel(ui, state, found, status, false, &mut |_| foot = true).or(action.take()))
            .drop_without_applying_deltas();
        assert!(foot, "the end of the column is the caller's");
        action
    }

    fn click(ctx: &egui::Context, state: &mut State, found: Option<&Inspection>, status: &Status, at: Pos2) -> Option<Action> {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(ctx, state, found, status, vec![egui::Event::PointerMoved(at)]);
        frame(ctx, state, found, status, vec![button(true)]);
        frame(ctx, state, found, status, vec![button(false)])
    }

    fn at(state: &State, spot: Spot) -> Option<Rect> {
        state.spots.iter().find(|s| s.0 == spot).map(|s| s.1)
    }

    #[test]
    fn the_panel_starts_a_check_and_shows_where_things_are() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut state = State::default();
        let mut status = Status { loaded: true, simulated: false, busy: false, assembly: None, calibrated: None, progress: None };
        frame(&ctx, &mut state, None, &status, Vec::new());
        let button = at(&state, Spot::CheckButton).expect("a check button");
        assert!(matches!(click(&ctx, &mut state, None, &status, button.center()), Some(Action::TurnOnSimulation)));
        (status.simulated, status.busy, status.progress) = (true, true, Some(("SIMULATING".into(), 0.5)));
        frame(&ctx, &mut state, None, &status, Vec::new());
        assert!(state.spots.is_empty(), "spots are those of this frame");

        (status.busy, status.progress) = (false, None);
        let report = Report { findings: vec![finding(Severity::Severe, false)], joints: Vec::new() };
        let found = Inspection { report, coarse: Coarse::default(), support: None, prints: Vec::new(), plans: Vec::new(), names: Vec::new() };
        frame(&ctx, &mut state, Some(&found), &status, Vec::new());
        assert!(at(&state, Spot::Verdict).is_some_and(|v| at(&state, Spot::Flaws).is_some_and(|f| f.min.y >= v.max.y)));
    }

    #[test]
    fn the_counts_are_a_sentence() {
        let report = |severities: &[Severity]| Report { findings: severities.iter().map(|s| finding(*s, false)).collect(), joints: Vec::new() };
        let said = |s: &[Severity]| counts(&report(s), &Tolerances::default());
        assert_eq!(said(&[Severity::Minor]), "No severe or moderate flaws.");
        assert_eq!(said(&[Severity::Severe]), "1 severe flaw.");
        assert_eq!(said(&[Severity::Moderate, Severity::Moderate]), "2 moderate flaws.");
        assert_eq!(said(&[Severity::Severe, Severity::Moderate]), "1 severe and 1 moderate flaws.");
    }

    #[test]
    fn a_cut_goes_across_the_faces_that_clash() {
        let patch = |normal: [f32; 3], gap: f32| Patch { at: [0.0; 3], normal, plan: Some(0.2), print: Some(gap) };
        let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let fit = inspect::Fit::default();
        let mut joint = Joint {
            parts: [0, 1],
            area: 9.0,
            plan: fit,
            print: fit,
            open: 0.0,
            flexible: false,
            at: [0.0; 3],
            normal: x,
            open_at: [0.0; 3],
            patches: vec![patch(x, -0.3), patch(y, -0.2), patch(z, 0.2)],
        };
        assert_eq!(along_faces(&joint, [0.0; 3]), z);
        joint.patches = vec![patch(z, -0.3)];
        assert_eq!(along_faces(&joint, [0.0; 3]), [0.0, -1.0, 0.0]);
        joint.patches = vec![patch(z, -0.3), patch(y, -0.1), patch(x, 0.3)];
        assert_eq!(along_faces(&joint, [0.0; 3]), x);
    }
}
