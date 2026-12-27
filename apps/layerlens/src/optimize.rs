//! The OPTIMIZE page: finds the slicer settings that print a part best. The search is `layerlens-optimize`; Bambu Studio slices
//! ([`crate::bambu`]). What matters and what may change stand on the left, the versions and the result where the picture is.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use egui::{Align2, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use layerlens_gcode::{Cancel, Progress};
use layerlens_optimize::{self as optimize, Change, Event, Found, Goals, Measures, Project, SETTINGS, Setting, Trial};
use layerlens_simulate::config::SimConfig;

use crate::bambu::{self, Bambu};
use crate::inspect::heading;
use crate::jobs::Job;
use crate::theme::{self, Type, m, tok};
use crate::tour::Spot;

/// What the search has done so far, for the page to show while it runs.
#[derive(Clone, Default)]
pub struct Live {
    settings: Vec<(Setting, f64)>,
    trials: Vec<Trial>,
    /// Only the lowest layers of so many are simulated.
    cut: Option<(usize, usize)>,
    checking: bool,
    /// It looks where the print fails without supports.
    scouting: bool,
}

impl Live {
    fn hear(&mut self, event: &Event) {
        match event {
            Event::Settings(s) => self.settings = s.to_vec(),
            Event::Cut(layers, of) => self.cut = Some((*layers, *of)),
            Event::Scouting => self.scouting = true,
            Event::Tried(t) => {
                self.trials.push((*t).clone());
                self.scouting = false;
            }
            Event::Checking => self.checking = true,
            Event::Trying(..) => {}
        }
    }

    /// The best version so far.
    fn best(&self) -> Option<&Trial> {
        self.trials.iter().filter(|t| t.measures.is_some()).min_by(|a, b| a.cost.total_cmp(&b.cost))
    }

    fn changes(&self, trial: &Trial) -> Vec<Change> {
        let all = self.settings.iter().zip(&trial.values).map(|((s, from), to)| Change { setting: *s, from: *from, to: *to });
        all.filter(|c| c.from != c.to).collect()
    }
}

/// A project of its own to work on, instead of the open file.
struct Other {
    name: String,
    bytes: Arc<Vec<u8>>,
    plates: u32,
}

/// What the page holds.
pub struct State {
    goals: Goals,
    keys: BTreeSet<&'static str>,
    tries: f32,
    seeds: f32,
    plate: f32,
    other: Option<Other>,
    /// The name of what is worked on.
    name: String,
    pub job: Option<Job<Found>>,
    live: Arc<Mutex<Live>>,
    pub found: Option<Found>,
    pub saved: Option<PathBuf>,
    /// The search for Bambu Studio, run once on a thread; empty while it still looks.
    bambu: Option<Arc<OnceLock<Option<Bambu>>>>,
    /// Where the elements a tutorial points at were drawn in the last frame of the panel.
    pub spots: Vec<(Spot, Rect)>,
}

impl Default for State {
    fn default() -> Self {
        let job = optimize::Job::default();
        State {
            goals: job.goals,
            keys: SETTINGS.iter().map(|s| s.key).collect(),
            tries: job.tries as f32,
            seeds: job.seeds as f32,
            plate: 1.0,
            other: None,
            name: String::new(),
            job: None,
            live: Arc::default(),
            found: None,
            saved: None,
            bambu: None,
            spots: Vec::new(),
        }
    }
}

/// What a click asks the app to do.
pub enum Action {
    Choose,
    Start,
    Cancel,
    Save,
    Open(PathBuf),
}

/// The open file, if there is one: its name, its bytes and the plate shown.
pub type Source = Option<(String, Arc<Vec<u8>>, u32)>;

/// Searches. Whatever goes wrong comes back as a sentence for the user.
pub fn search(
    bambu: Option<Bambu>,
    project: Vec<u8>,
    job: &optimize::Job,
    hear: &mut dyn FnMut(Event),
    progress: &dyn Progress,
    cancel: &Cancel,
) -> Result<Found, String> {
    let bambu = bambu.ok_or(bambu::MISSING)?;
    progress.report("OPTIMIZING", 0.0);
    let project = Project::read(project).map_err(|e| sentence(&e.to_string()))?;
    let mut watch = |e: Event| {
        if let Event::Trying(k, of) = &e {
            progress.report("OPTIMIZING", (*k as f32 - 1.0) / *of as f32);
        }
        hear(e);
    };
    optimize::optimize(&project, job, &bambu, &mut watch, cancel).map_err(|e| match e {
        optimize::Error::Cancelled => "cancelled".into(),
        e => sentence(&e.to_string()),
    })
}

fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
    format!("{first}{}{}", letters.as_str(), if text.ends_with(['.', ')']) { "" } else { "." })
}

impl State {
    /// Takes a project to work on.
    pub fn choose(&mut self, name: String, bytes: Vec<u8>) -> Result<(), String> {
        let project = Project::read(bytes.clone()).map_err(|e| sentence(&e.to_string()))?;
        self.other = Some(Other { name, bytes: Arc::new(bytes), plates: project.plates() });
        self.plate = 1.0;
        Ok(())
    }

    /// Starts a search on the chosen project or the open file, with a printer like `config` says.
    pub fn start(&mut self, open: Source, bambu: Option<Bambu>, config: &SimConfig, repaint: Arc<dyn Fn() + Send + Sync>) {
        let source = match &self.other {
            Some(o) => Some((o.name.clone(), o.bytes.clone(), self.plate as u32)),
            None => open,
        };
        let Some((name, bytes, plate)) = source else { return };
        let job = optimize::Job {
            plate,
            goals: self.goals,
            keys: self.keys.iter().map(|k| k.to_string()).collect(),
            tries: self.tries as u32,
            seeds: self.seeds as u32,
            config: config.clone(),
            ..Default::default()
        };
        (self.name, self.found, self.saved) = (name, None, None);
        self.live = Arc::default();
        let live = self.live.clone();
        let done = repaint.clone();
        self.job = Some(Job::spawn(
            "OPTIMIZING",
            move || done(),
            move |progress, cancel| {
                let mut hear = |e: Event| {
                    if let Ok(mut l) = live.lock() {
                        l.hear(&e);
                    }
                    repaint();
                };
                search(bambu, bytes.to_vec(), &job, &mut hear, progress, cancel)
            },
        ));
    }

    /// Bambu Studio, once the panel has found it.
    pub fn bambu(&self) -> Option<Bambu> {
        self.bambu.as_ref()?.get()?.clone()
    }

    /// Whether Bambu Studio is there; `None` while it still looks.
    fn installed(&self) -> Option<bool> {
        self.bambu.as_ref()?.get().map(Option::is_some)
    }

    /// Looks for Bambu Studio on a thread, unless that was done already: it may start a program.
    fn look_for_bambu(&mut self, ctx: &egui::Context) {
        if self.bambu.is_some() {
            return;
        }
        let answer = Arc::new(OnceLock::new());
        self.bambu = Some(answer.clone());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = answer.set(Bambu::find());
            ctx.request_repaint();
        });
    }

    /// Notes where an element of a tutorial is, as far as it can be seen.
    fn spot_at(&mut self, ui: &Ui, spot: Spot, rect: Rect) {
        let seen = rect.intersect(ui.clip_rect());
        if seen.is_positive() {
            self.spots.push((spot, seen));
        }
    }

    /// Whether there is something to show instead of the picture.
    pub fn shows(&self) -> bool {
        self.job.is_some() || self.found.is_some()
    }

    /// A name for the file with the new settings.
    pub fn file_name(&self) -> String {
        let stem = [".gcode.3mf", ".3mf"].iter().find_map(|e| self.name.strip_suffix(e)).unwrap_or(&self.name);
        format!("{stem}-optimized.gcode.3mf")
    }

    /// The page as it looks after a search.
    #[cfg(test)]
    pub fn show_found(&mut self, name: &str, live: Live, found: Found) {
        (self.name, self.live, self.found) = (name.into(), Arc::new(Mutex::new(live)), Some(found));
    }
}

fn text(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.add(egui::Label::new(egui::RichText::new(text).font(Type::Body.font()).color(color)).wrap());
}

/// Label left, value right, in letters that keep their size: "µm" in capitals would be "MM".
fn row(ui: &mut Ui, label: &str, value: &str, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
    theme::text_at(ui, rect.left_center(), Align2::LEFT_CENTER, label, Type::Hud, tok::FAINT);
    theme::text_at(ui, rect.right_center(), Align2::RIGHT_CENTER, value, Type::Mono, color);
}

/// The left column. In `advanced` mode it shows what may change; `foot` draws what the app adds at its end.
pub fn panel(ui: &mut Ui, state: &mut State, open: &Source, advanced: bool, foot: &mut dyn FnMut(&mut Ui)) -> Option<Action> {
    let mut action = None;
    state.spots.clear();
    state.look_for_bambu(ui.ctx());
    egui::ScrollArea::vertical().id_salt("left_optimize").auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(m::MARGIN as i8, 0)).show(ui, |ui| {
            ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            ui.add_space(18.0);
            theme::eyebrow(ui, "IMPROVE");
            ui.add_space(8.0);
            heading(ui, "Find better settings", tok::INK_STRONG);
            let what = "LayerLens slices your print again and again with other settings, checks each version and keeps \
                        the best. Your file stays as it is; the result is a new one.";
            text(ui, what, tok::MUTED);
            missing_slicer(ui, state);
            let running = state.job.is_some();
            ui.add_enabled_ui(!running, |ui| action = source(ui, state, open));
            ui.add_enabled_ui(!running, |ui| choices(ui, state, advanced));
            ui.add_space(10.0);
            action = start(ui, state, open.is_some()).or(action.take());
            ui.add_space(14.0);
            foot(ui);
            ui.add_space(24.0);
        });
    });
    action
}

/// Says that the slicer is missing, at the top where it is seen, and looks again when asked.
fn missing_slicer(ui: &mut Ui, state: &mut State) {
    if state.installed() != Some(false) {
        return;
    }
    let missing = "Bambu Studio is not installed. LayerLens needs it to slice each version. Install it from \
                   bambulab.com/download, then press LOOK AGAIN.";
    text(ui, missing, tok::WARN);
    if theme::button(ui, "LOOK AGAIN", false, true, ui.available_width()).clicked() {
        state.bambu = None;
        ui.ctx().request_repaint();
    }
}

/// The button that starts or stops the search, with what stands in its way.
fn start(ui: &mut Ui, state: &mut State, open: bool) -> Option<Action> {
    if state.job.is_some() {
        let cancel = theme::button(ui, "CANCEL", false, true, ui.available_width());
        return cancel.clicked().then_some(Action::Cancel);
    }
    let installed = state.installed();
    if state.keys.is_empty() {
        text(ui, "Nothing may change. Switch a setting on in the advanced mode.", tok::WARN);
    }
    if installed == Some(true) && state.other.is_none() && !open {
        text(ui, "Choose a project first.", tok::WARN);
    }
    let ready = installed == Some(true) && (state.other.is_some() || open) && !state.keys.is_empty();
    let button = theme::button(ui, "FIND BETTER SETTINGS", true, ready, ui.available_width());
    state.spot_at(ui, Spot::Optimize, button.rect);
    (ready && button.clicked()).then_some(Action::Start)
}

/// Which project and plate.
fn source(ui: &mut Ui, state: &mut State, open: &Source) -> Option<Action> {
    ui.add_space(8.0);
    theme::hud(ui, "PROJECT", tok::ACCENT_INK);
    let mut back = false;
    match (&state.other, open) {
        (Some(o), _) => {
            theme::readout(ui, "FILE", &o.name, tok::INK);
            if o.plates > 1 {
                theme::param_row(ui, "PLATE", &format!("{:.0} OF {}", state.plate, o.plates), false);
                theme::slider(ui, "optimize_plate", &mut state.plate, 1.0..=o.plates as f32, 1.0, 1.0);
            }
            back = open.is_some() && theme::button(ui, "USE THE OPEN FILE", false, true, ui.available_width()).clicked();
        }
        (None, Some((name, _, plate))) => {
            theme::readout(ui, "FILE", name, tok::INK);
            theme::readout(ui, "PLATE", &plate.to_string(), tok::INK);
        }
        (None, None) => text(ui, "This needs the project with the model in it, as Bambu Studio saves it. G-code alone is not enough.", tok::WARN),
    }
    if back {
        state.other = None;
    }
    let choose = theme::button(ui, "CHOOSE A PROJECT", false, true, ui.available_width());
    choose.on_hover_text("A .3mf saved by Bambu Studio, sliced or not").clicked().then_some(Action::Choose)
}

/// Switches for the settings of the supports, or for all others.
fn may_change(ui: &mut Ui, state: &mut State, of_supports: bool) {
    for s in SETTINGS.iter().filter(|s| s.of_supports() == of_supports) {
        let mut on = state.keys.contains(s.key);
        if theme::toggle(ui, &s.label.to_uppercase(), &mut on).changed() {
            if on {
                state.keys.insert(s.key)
            } else {
                state.keys.remove(s.key)
            };
        }
    }
}

/// The versions of the quick, the normal and the thorough search.
const LOOKS: [u32; 3] = [10, 30, 60];

/// What matters.
fn goals(ui: &mut Ui, state: &mut State) {
    let top = ui.cursor().min;
    theme::hud(ui, "WHAT MATTERS", tok::ACCENT_INK);
    let usual = Goals::default();
    let goals = [
        ("SMOOTH WALLS", &mut state.goals.smooth, usual.smooth, "Walls without lumps, ripples and steps"),
        ("STRENGTH", &mut state.goals.strength, usual.strength, "Layers that weld well to each other"),
        ("SHORT PRINT", &mut state.goals.time, usual.time, "Print time as the slicer says"),
        ("LITTLE SUPPORT", &mut state.goals.support, usual.support, "Little support material to print and to take off"),
    ];
    for (label, value, usual, help) in goals {
        theme::param_row(ui, label, &format!("{:.0} %", *value * 100.0), *value != usual);
        theme::slider(ui, label, value, 0.0..=1.0, usual, 0.05).on_hover_text(help);
    }
    text(ui, "Fallen plastic, strings and other flaws always count.", tok::FAINT);
    state.spot_at(ui, Spot::Goals, Rect::from_min_max(top, Pos2::new(top.x + ui.available_width(), ui.min_rect().max.y)));
}

/// How long to look, as three choices.
fn how_long(ui: &mut Ui, state: &mut State) {
    theme::hud(ui, "HOW LONG TO LOOK", tok::ACCENT_INK);
    let chosen = LOOKS.iter().position(|n| *n == state.tries as u32);
    if let Some(i) = theme::cells(ui, &["QUICK", "NORMAL", "THOROUGH"], chosen, true) {
        state.tries = LOOKS[i] as f32;
    }
    text(ui, &format!("Tries {:.0} versions. More take longer and find better settings.", state.tries), tok::FAINT);
}

/// What may change and how many versions, for those who want to say.
fn details(ui: &mut Ui, state: &mut State) {
    theme::hud(ui, "WHAT MAY CHANGE", tok::ACCENT_INK);
    may_change(ui, state, false);
    ui.add_space(8.0);
    theme::hud(ui, "SUPPORTS MAY CHANGE", tok::ACCENT_INK);
    may_change(ui, state, true);
    text(ui, "Painted supports stand only where the simulation says the print fails. Faces you painted stay as they are.", tok::FAINT);
    ui.add_space(8.0);
    theme::hud(ui, "HOW LONG TO LOOK", tok::ACCENT_INK);
    let usual = optimize::Job::default();
    theme::param_row(ui, "VERSIONS", &format!("{:.0}", state.tries), state.tries as u32 != usual.tries);
    let help = "More versions find better settings but take longer. With all settings free, 30 is a good start.";
    theme::slider(ui, "optimize_tries", &mut state.tries, 5.0..=100.0, usual.tries as f32, 1.0).on_hover_text(help);
    theme::param_row(ui, "RUNS PER VERSION", &format!("{:.0}", state.seeds), state.seeds as u32 != usual.seeds);
    let help = "Every print is partly luck. The mean of several runs tells good settings from lucky ones.";
    theme::slider(ui, "optimize_seeds", &mut state.seeds, 1.0..=6.0, usual.seeds as f32, 1.0).on_hover_text(help);
}

/// What matters, what may change, and how long to look.
fn choices(ui: &mut Ui, state: &mut State, advanced: bool) {
    ui.add_space(8.0);
    goals(ui, state);
    ui.add_space(8.0);
    if advanced {
        details(ui, state);
    } else {
        how_long(ui, state);
    }
}

/// The versions and the result, in place of the picture.
pub fn main(ui: &mut Ui, rect: Rect, state: &State) -> Option<Action> {
    let live = state.live.lock().map(|l| l.clone()).unwrap_or_default();
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("optimize_main").max_rect(rect));
    let ui = &mut ui;
    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
    theme::label(ui, &headline(state, &live), Type::Display(26), tok::INK_STRONG);
    text(ui, &explanation(state, &live), tok::MUTED);
    text(ui, "The scores are estimates: no real print has confirmed them yet.", tok::WARN);
    ui.add_space(10.0);
    let (plot, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), (rect.height() * 0.38).max(150.0)), Sense::hover());
    chart(ui, plot, &live);
    ui.add_space(14.0);
    let (before, after, changes) = match &state.found {
        Some(f) => (Some(f.before), Some(f.after), f.changes.clone()),
        None => {
            let best = live.best();
            (live.trials.first().and_then(|t| t.measures), best.and_then(|t| t.measures), best.map(|t| live.changes(t)).unwrap_or_default())
        }
    };
    let mut action = None;
    egui::ScrollArea::vertical().id_salt("optimize_result").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 48.0;
        ui.columns(2, |cols| {
            cols.iter_mut().for_each(|ui| ui.spacing_mut().item_spacing.x = 8.0);
            table(&mut cols[0], before, after);
            let ui = &mut cols[1];
            theme::hud(ui, if state.found.is_some() { "NEW SETTINGS" } else { "BEST SETTINGS SO FAR" }, tok::ACCENT_INK);
            for c in &changes {
                row(ui, &c.setting.label.to_uppercase(), &format!("{}  →  {}", c.setting.show(c.from), c.setting.show(c.to)), tok::INK);
            }
            if changes.is_empty() {
                text(ui, "As they are.", tok::MUTED);
            }
            if state.found.is_some() && !changes.is_empty() {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if theme::button(ui, "SAVE PROJECT", true, true, 0.0).on_hover_text("The project with the new settings, sliced").clicked() {
                        action = Some(Action::Save);
                    }
                    if let Some(p) = &state.saved
                        && theme::button(ui, "OPEN IT", false, true, 0.0).on_hover_text("Show the new print in LayerLens").clicked()
                    {
                        action = Some(Action::Open(p.clone()));
                    }
                });
            }
        });
    });
    action
}

fn headline(state: &State, live: &Live) -> String {
    match &state.found {
        Some(f) if f.changes.is_empty() => "Your settings are already the best".into(),
        Some(f) => format!("Better with {} change{}", f.changes.len(), if f.changes.len() == 1 { "" } else { "s" }),
        None if live.checking => "Checking the best on the whole print".into(),
        None if live.scouting => "Looking where it fails without supports".into(),
        None => format!("Trying version {}", live.trials.len() + 1),
    }
}

fn explanation(state: &State, live: &Live) -> String {
    let what = match &state.found {
        Some(f) if f.changes.is_empty() => format!("None of {} versions of {} was clearly better.", f.trials.len(), state.name),
        Some(f) => format!("The best of {} versions of {}, checked on the whole print. Save the project to print it.", f.trials.len(), state.name),
        None => format!("{}. Every dot is a version that was sliced and simulated.", state.name),
    };
    match live.cut {
        Some((layers, of)) => format!("{what} The print is large, so the search looks at its lowest {layers} of {of} layers."),
        None => what,
    }
}

/// How much better a version is than the settings as they were, %.
fn better(cost: f64) -> f32 {
    ((1.0 - cost.exp()) * 100.0) as f32
}

/// Every version as a dot, and the best so far as a line.
fn chart(ui: &Ui, rect: Rect, live: &Live) {
    let p = ui.painter();
    p.rect_filled(rect, 0.0, tok::SUNKEN);
    theme::text_at(ui, rect.min + Vec2::new(12.0, 14.0), Align2::LEFT_CENTER, "BETTER THAN NOW", Type::Hud, tok::MUTED);
    let plot = Rect::from_min_max(rect.min + Vec2::new(56.0, 34.0), rect.max - Vec2::new(20.0, 24.0));
    let tried: Vec<(usize, f32, &Trial)> = live.trials.iter().enumerate().map(|(i, t)| (i, better(t.cost), t)).collect();
    if tried.is_empty() {
        theme::text_at(ui, rect.center(), Align2::CENTER_CENTER, "Simulating the print as it is…", Type::Body, tok::MUTED);
        return;
    }
    // Hopeless versions stay at the lower rim: they say nothing about the good ones.
    let top = (tried.iter().map(|t| t.1).fold(10.0, f32::max) / 10.0).ceil() * 10.0;
    let low = (tried.iter().map(|t| t.1).fold(0.0, f32::min) / 10.0).floor() * 10.0;
    let low = low.max(-top);
    let x = |i: usize| plot.min.x + plot.width() * (i as f32 + 0.5) / tried.len().max(8) as f32;
    let y = |v: f32| plot.max.y - plot.height() * (v.clamp(low, top) - low) / (top - low);
    for v in [low, 0.0, top] {
        p.hline(plot.x_range(), y(v), Stroke::new(1.0, if v == 0.0 { tok::LINE_STRONG } else { tok::LINE }));
        theme::text_at(ui, Pos2::new(plot.min.x - 8.0, y(v)), Align2::RIGHT_CENTER, &format!("{v:.0} %"), Type::Hud, tok::FAINT);
    }
    theme::text_at(
        ui,
        Pos2::new(plot.max.x, rect.max.y - 11.0),
        Align2::RIGHT_CENTER,
        "VERSIONS IN THE ORDER THEY WERE TRIED",
        Type::Hud,
        tok::FAINT,
    );
    let mut line = Vec::new();
    let mut best = f32::NEG_INFINITY;
    for (i, v, t) in &tried {
        if t.measures.is_some() && *v > best {
            if best.is_finite() {
                line.push(Pos2::new(x(*i), y(best)));
            }
            best = *v;
        }
        line.push(Pos2::new(x(*i), y(best)));
    }
    let end = line.last().copied().unwrap_or(plot.center());
    p.add(egui::Shape::line(line, Stroke::new(2.0, tok::ACCENT)));
    for (i, v, t) in &tried {
        let at = Pos2::new(x(*i), y(*v));
        p.circle_filled(at, 6.0, tok::SUNKEN);
        if t.measures.is_some() {
            p.circle_filled(at, 4.0, tok::OVERLAY);
        } else {
            p.circle_stroke(at, 4.0, Stroke::new(1.0, tok::FAINT));
        }
    }
    theme::text_at(ui, end + Vec2::new(0.0, -14.0), Align2::CENTER_CENTER, &format!("BEST {best:.0} %"), Type::Hud, tok::INK);
    let Some(pointer) = ui.ctx().pointer_hover_pos().filter(|p| rect.contains(*p)) else { return };
    let Some((i, v, t)) = tried.iter().min_by(|a, b| (x(a.0) - pointer.x).abs().total_cmp(&(x(b.0) - pointer.x).abs())) else { return };
    p.vline(x(*i), plot.y_range(), Stroke::new(1.0, tok::LINE_STRONG));
    let resp = ui.interact(rect, ui.scope_id().with("optimize_chart"), Sense::hover());
    resp.on_hover_ui_at_pointer(|ui| {
        ui.set_width(300.0);
        theme::readout(ui, &format!("VERSION {}", i + 1), &format!("{v:+.0} %"), tok::INK_STRONG);
        let changes = live.changes(t);
        if changes.is_empty() {
            text(ui, "The settings as they were.", tok::MUTED);
        }
        for c in &changes {
            row(ui, &c.setting.label.to_uppercase(), &c.setting.show(c.to), tok::INK);
        }
        match &t.measures {
            Some(m) => rows(m).iter().for_each(|(label, value, _)| row(ui, label, value, tok::MUTED)),
            None => text(ui, "The slicer refused it.", tok::WARN),
        }
    });
}

/// The measures as text, each with its number; less is better but for the last one.
fn rows(m: &Measures) -> [(&'static str, String, f32); 7] {
    let minutes = (m.time_s / 60.0).round() as u32;
    [
        ("SEVERE FLAWS", format!("{:.1}", m.flaws[0]), m.flaws[0]),
        ("MODERATE FLAWS", format!("{:.1}", m.flaws[1]), m.flaws[1]),
        ("MINOR FLAWS", format!("{:.1}", m.flaws[2]), m.flaws[2]),
        ("WALLS UNEVEN BY", format!("{:.0} µm", m.uneven * 1000.0), m.uneven),
        ("SUPPORT MATERIAL", if m.support > 0.0 { format!("{:.1} %", m.support * 100.0) } else { "none".into() }, m.support),
        ("PRINT TIME", if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02} min", minutes / 60, minutes % 60) }, m.time_s),
        ("LAYERS WELDED TO", format!("{:.0} %", m.strength * 100.0), m.strength),
    ]
}

fn table(ui: &mut Ui, before: Option<Measures>, after: Option<Measures>) {
    theme::hud(ui, "BEFORE AND AFTER", tok::ACCENT_INK);
    let (Some(before), Some(after)) = (before, after) else { return };
    for ((label, was, a), (_, is, b)) in rows(&before).into_iter().zip(rows(&after)) {
        let gain = if label == "LAYERS WELDED TO" { b - a } else { a - b };
        // What the text does not show is no change.
        let color = if was == is {
            tok::MUTED
        } else if gain > 0.0 {
            tok::GOOD
        } else {
            tok::WARN
        };
        let sign = if was == is {
            ""
        } else if gain > 0.0 {
            "  better"
        } else {
            "  worse"
        };
        row(ui, label, &format!("{was}  →  {is}{sign}"), color);
    }
}

/// The result as text for the command line.
pub fn report(found: &Found) -> String {
    let mut out = String::new();
    for ((label, was, _), (_, is, _)) in rows(&found.before).into_iter().zip(rows(&found.after)) {
        out += &format!("{label:<18} {was:>12} -> {is}\n");
    }
    if found.changes.is_empty() {
        return out + "The settings are already the best.\n";
    }
    for c in &found.changes {
        out += &format!("{}: {} -> {}\n", c.setting.label, c.setting.show(c.from), c.setting.show(c.to));
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A search that ended well, without one.
    pub fn example() -> (Live, Found) {
        let settings: Vec<(Setting, f64)> =
            [("outer_wall_speed", 200.0), ("seam_position", 0.0)].map(|(k, v)| (*Setting::find(k).expect("known"), v)).to_vec();
        let measures = |uneven: f32, time_s: f32| Measures { uneven, strength: 0.8, flaws: [0.0, 1.0, 12.0], time_s, support: 0.0 };
        let costs = [0.0, 0.3, -0.1, 2.0, -0.35, -0.2, -0.45, -0.44];
        let trial = |(i, cost): (usize, &f64)| Trial {
            values: vec![200.0 - 20.0 * i as f64, (i % 3) as f64],
            measures: (i != 3).then(|| measures(0.02 - 0.002 * i as f32, 3000.0 + 100.0 * i as f32)),
            cost: *cost,
        };
        let trials: Vec<Trial> = costs.iter().enumerate().map(trial).collect();
        let live = Live { settings: settings.clone(), trials: trials.clone(), cut: Some((60, 200)), checking: true, scouting: false };
        let changes = live.changes(&trials[6]);
        let found = Found { settings, changes, before: measures(0.02, 3000.0), after: measures(0.008, 3600.0), file: Vec::new(), trials };
        (live, found)
    }

    #[test]
    fn the_panel_waits_for_bambu_studio() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        // Found to be missing, so that no test looks on this computer.
        let answer = Arc::new(OnceLock::new());
        answer.set(None).expect("empty");
        let mut state = State { bambu: Some(answer), ..Default::default() };
        let open = Some(("part.gcode.3mf".to_string(), Arc::new(Vec::new()), 1));
        for advanced in [false, true] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(m::LEFT_W, 2000.0));
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut foot = false;
            ctx.run_ui(input, |ui| assert!(panel(ui, &mut state, &open, advanced, &mut |_| foot = true).is_none())).drop_without_applying_deltas();
            let spots: Vec<Spot> = state.spots.iter().map(|s| s.0).collect();
            assert!(foot && spots == [Spot::Goals, Spot::Optimize], "{spots:?}");
        }
        assert!(state.bambu().is_none());
    }

    #[test]
    fn without_bambu_studio_it_says_what_is_missing() {
        let result = search(None, Vec::new(), &optimize::Job::default(), &mut |_| (), &(), &Cancel::new());
        let said = result.err().expect("an error");
        assert!(said.contains("Bambu Studio must be installed"), "{said}");
    }

    #[test]
    fn a_result_is_told_in_plain_words() {
        let (live, found) = example();
        assert_eq!(live.best().map(|t| t.cost), Some(-0.45));
        let propped = Measures { support: 0.123, ..found.after };
        assert!(rows(&propped)[4].1 == "12.3 %" && rows(&found.after)[4].1 == "none");
        let mut looks = Live::default();
        looks.hear(&Event::Scouting);
        assert_eq!(headline(&State::default(), &looks), "Looking where it fails without supports");
        looks.hear(&Event::Tried(&found.trials[0]));
        assert_eq!(headline(&State::default(), &looks), "Trying version 2");
        let text = report(&found);
        assert!(
            text.contains("20 µm -> 8 µm") && text.contains("50 min -> 1 h 00 min") && text.contains("Outer wall speed: 200 mm/s -> 80 mm/s"),
            "{text}"
        );
        assert_eq!(better(0.0), 0.0);
        assert!((better(-0.5) - 39.3).abs() < 0.1);
        let mut state = State::default();
        state.show_found("part.gcode.3mf", live, found);
        assert_eq!(state.file_name(), "part-optimized.gcode.3mf");
        assert_eq!(headline(&state, &Live::default()), "Better with 1 change");
        assert_eq!(sentence("the slicer failed: x"), "The slicer failed: x.");
    }
}
