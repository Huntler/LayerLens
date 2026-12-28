//! The settings window: a popup over the app with tabs at the left and one row per setting at the right.
//!
//! It does not know the app. It gets what it shows in a [`Model`], changes the plain preferences in place and hands
//! everything else back as [`Action`]s. Everything counts at once, so there is no OK.

use std::path::Path;

use egui::{Align, Align2, CursorIcon, Frame, Key, Layout, Margin, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use layerlens_simulate::config::Method;
use layerlens_voxel::Resolution;

use crate::prefs::Prefs;
use crate::theme::{self, Icon, Type, m, tok};
use crate::update::check::ENGINE_REV;

/// The size of the window, when the screen has room for it.
const SIZE: Vec2 = Vec2::new(760.0, 540.0);
/// What stays free around the window on a small screen.
const AROUND: f32 = 32.0;
/// The column of the tabs.
const TABS_W: f32 = 180.0;
/// The text of a row needs at least this much; a wider control goes below it.
const WORDS_W: f32 = 220.0;
/// The space between the text of a row and its control.
const GAP: f32 = 16.0;
/// The column of the key names.
const KEY_W: f32 = 170.0;

/// The text sizes to choose from.
const SCALES: [(&str, f32); 5] = [("90 %", 0.9), ("100 %", 1.0), ("115 %", 1.15), ("130 %", 1.3), ("150 %", 1.5)];
/// The levels of detail by their plain names.
const DETAILS: [(&str, Resolution); 3] = [("FAST", Resolution::Draft), ("NORMAL", Resolution::Standard), ("FINE", Resolution::Hero)];
/// The samples of the picture while you work.
const SAMPLES: [(&str, u32); 3] = [("QUICK", 16), ("BALANCED", 64), ("BEST", 256)];
/// The two ways to simulate.
const METHODS: [(&str, Method); 3] = [("ACCURATE", Method::Fluid), ("BALANCED", Method::Process), ("QUICK", Method::Fast)];

#[cfg(not(target_os = "macos"))]
macro_rules! cmd {
    ($k:literal) => {
        concat!("Ctrl + ", $k)
    };
}
#[cfg(target_os = "macos")]
macro_rules! cmd {
    ($k:literal) => {
        concat!("Cmd + ", $k)
    };
}

/// A key or mouse action as the KEYS tab lists it.
struct Shortcut {
    shown: &'static str,
    does: &'static str,
    /// The keys behind `shown`; none for the mouse.
    #[cfg_attr(not(test), allow(dead_code))]
    keys: &'static [Key],
}

const fn key(shown: &'static str, does: &'static str, keys: &'static [Key]) -> Shortcut {
    Shortcut { shown, does, keys }
}

/// Every key and mouse action of the app.
const KEYS: &[Shortcut] = &[
    key("Drag", "Turn the view", &[]),
    key("Right-drag", "Move the view", &[]),
    key("Scroll", "Zoom", &[]),
    key("Shift + drag", "Move the light", &[]),
    key("Alt + click", "Focus on a point", &[]),
    key("1 … 9", "Choose the scene", &[Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9]),
    key("[  ]", "One layer down or up", &[Key::OpenBracket, Key::CloseBracket]),
    key("Home, double-click", "Reset the camera", &[Key::Home]),
    key(cmd!("O"), "Open a file", &[Key::O]),
    key(cmd!("S"), "Save the scene", &[Key::S]),
    key(cmd!("E"), "Save a picture", &[Key::E]),
    key("I", "Look for flaws", &[Key::I]),
    key("N, P", "Next or previous flaw", &[Key::N, Key::P]),
    key("X", "Cut the print open at a flaw", &[Key::X]),
    key("A", "All plates put together", &[Key::A]),
    key("R, Shift + R", "Turn the print by 90°", &[Key::R]),
    key("Esc", "Go back, close or stop", &[Key::Escape]),
    key("F1", "Help for this page", &[Key::F1]),
    key(cmd!(","), "Settings", &[Key::Comma]),
];

/// The tabs of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    General,
    Picture,
    Simulation,
    Filaments,
    Keys,
    About,
}

impl Tab {
    pub const ALL: [Tab; 6] = [Tab::General, Tab::Picture, Tab::Simulation, Tab::Filaments, Tab::Keys, Tab::About];

    fn name(self) -> &'static str {
        match self {
            Tab::General => "GENERAL",
            Tab::Picture => "PICTURE",
            Tab::Simulation => "SIMULATION",
            Tab::Filaments => "FILAMENTS",
            Tab::Keys => "KEYS",
            Tab::About => "ABOUT",
        }
    }
}

/// What the window remembers while the app runs.
#[derive(Debug, Default)]
pub struct State {
    pub tab: Tab,
    /// The zoom factor last given to or read from egui.
    zoom: Option<f32>,
}

/// What the window shows and changes.
pub struct Model<'a> {
    pub prefs: &'a mut Prefs,
    /// How finely the print is built now.
    pub resolution: Resolution,
    /// The position of the slider of the custom size, in mm.
    pub custom_mm: &'a mut f32,
    /// The nozzle of the open print, or 0.4 without one.
    pub nozzle: f32,
    /// The memory the print may use on the graphics card.
    pub budget_bytes: u64,
    /// Why the print is coarser than asked for.
    pub downgrade: Option<&'a str>,
    /// Prints are shown as printed.
    pub simulation: bool,
    pub method: Method,
    /// How many filaments the library has.
    pub filaments: usize,
    /// The library has changes that are not saved.
    pub library_unsaved: bool,
    /// The folder of the settings files.
    pub folder: Option<&'a Path>,
    /// The graphics card and its backend.
    pub graphics: &'a str,
    /// The numbers of the open print; empty without one.
    pub stats: &'a [String],
    /// What the last look for updates found; empty before one.
    pub update_status: &'a str,
}

/// What the app has to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Build the print with this detail.
    SetResolution(Resolution),
    /// Show prints as printed, or not.
    SwitchSimulation(bool),
    SetMethod(Method),
    /// Go to the page of the printer. [`Action::Close`] comes with it.
    OpenPrinter,
    /// Go to the filament library. [`Action::Close`] comes with it.
    OpenLibrary,
    /// Ask for filament files. [`Action::Close`] comes with it.
    Import,
    /// Save all filaments to a file.
    ExportAll,
    /// Put scene, camera, light and lens back to how they came.
    ResetCamera,
    ClearRecent,
    /// Ask GitHub for a newer version now.
    CheckUpdates,
    Close,
}

/// Keeps egui's zoom and the text size of the settings the same. Call it once at the start of every frame.
///
/// A change of the preference goes to egui; a change in egui (Ctrl + plus or minus) goes into the preference.
pub fn sync_zoom(ctx: &egui::Context, state: &mut State, prefs: &mut Prefs) {
    let now = ctx.zoom_factor();
    if state.zoom.is_some_and(|z| (z - now).abs() > 1e-3) {
        prefs.ui_scale = now;
    }
    let want = prefs.scale();
    if (want - now).abs() > 1e-3 {
        ctx.set_zoom_factor(want);
    }
    state.zoom = Some(want);
}

/// Draws the window over the app and gives what the user asked for.
pub fn show(ctx: &egui::Context, state: &mut State, mut model: Model<'_>) -> Vec<Action> {
    let screen = ctx.content_rect();
    let size = SIZE.min(screen.size() - Vec2::splat(AROUND));
    let frame = Frame::NONE.fill(tok::BG).stroke(Stroke::new(1.0, tok::LINE_STRONG)).inner_margin(Margin::ZERO);
    let mut out = Vec::new();
    let resp = egui::Modal::new(egui::Id::unique("settings")).frame(frame).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let below = rect.min.y + m::HEADER_H;
        head(ui, Rect::from_min_max(rect.min, Pos2::new(rect.max.x, below)), &mut out);
        theme::hrule(ui, below - 1.0, rect.min.x, rect.max.x);
        let tabs = Rect::from_min_max(Pos2::new(rect.min.x, below), Pos2::new(rect.min.x + TABS_W, rect.max.y));
        tab_column(&mut ui.new_child(UiBuilder::new().max_rect(tabs)), &mut state.tab);
        theme::vrule(ui, tabs.max.x, below, rect.max.y);
        let content = Rect::from_min_max(Pos2::new(tabs.max.x + m::MARGIN, below), rect.max - Vec2::new(4.0, 4.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(content));
        scroll(&mut child, state.tab, &mut model, &mut out);
    });
    if resp.should_close() {
        out.push(Action::Close);
    }
    out
}

/// The title and the × at the top.
fn head(ui: &mut Ui, rect: Rect, out: &mut Vec<Action>) {
    let at = Pos2::new(rect.min.x + m::MARGIN, rect.center().y);
    theme::text_at(ui, at, Align2::LEFT_CENTER, "Settings", Type::Display(22), tok::INK_STRONG);
    let cross = Rect::from_center_size(Pos2::new(rect.max.x - m::MARGIN - 8.0, rect.center().y), Vec2::splat(m::CONTROL_H));
    let resp = ui.interact(cross, ui.scope_id().with("close"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
    let hot = resp.hovered() || resp.has_focus();
    theme::draw_icon(ui, cross, Icon::Close, if hot { tok::INK_STRONG } else { tok::MUTED });
    if resp.on_hover_text("Close (Esc)").on_hover_cursor(CursorIcon::PointingHand).clicked() {
        out.push(Action::Close);
    }
}

/// The tabs, one below the other.
fn tab_column(ui: &mut Ui, chosen: &mut Tab) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(8.0);
    for tab in Tab::ALL {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(TABS_W, m::CONTROL_H), Sense::click());
        let selected = *chosen == tab;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, tab.name()));
        let hot = resp.hovered() || resp.has_focus();
        if selected || hot {
            ui.painter().rect_filled(rect, 0.0, tok::SUNKEN);
        }
        if selected {
            ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), 0.0, tok::ACCENT);
        }
        let color = if selected || hot { tok::INK_STRONG } else { tok::MUTED };
        theme::text_at(ui, Pos2::new(rect.min.x + m::MARGIN, rect.center().y), Align2::LEFT_CENTER, tab.name(), Type::Hud, color);
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *chosen = tab;
        }
    }
}

/// The rows of the tab, in an area that scrolls; every tab keeps its own place.
fn scroll(ui: &mut Ui, tab: Tab, model: &mut Model<'_>, out: &mut Vec<Action>) {
    egui::ScrollArea::vertical().id_salt(("settings", tab.name())).auto_shrink(false).show(ui, |ui| {
        ui.set_width(ui.available_width() - 16.0);
        ui.add_space(16.0);
        match tab {
            Tab::General => general(ui, model, out),
            Tab::Picture => picture(ui, model, out),
            Tab::Simulation => simulation(ui, model, out),
            Tab::Filaments => filaments(ui, model, out),
            Tab::Keys => keys(ui),
            Tab::About => about(ui, model),
        }
        ui.add_space(8.0);
    });
}

// -------------------------------------------------------------------- the parts of a row

/// The name of a setting and one short sentence about it.
fn words(ui: &mut Ui, name: &str, hint: &str) {
    ui.spacing_mut().item_spacing.y = 2.0;
    theme::text(ui, name, tok::INK);
    if !hint.is_empty() {
        theme::text(ui, hint, tok::MUTED);
    }
}

/// One setting: the words at the left and the control, `width` wide, at the right; below them when it is too wide.
fn row(ui: &mut Ui, name: &str, hint: &str, width: f32, control: impl FnOnce(&mut Ui)) {
    let left = ui.available_width() - width - GAP;
    if left >= WORDS_W {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.vertical(|ui| {
                ui.set_width(left);
                words(ui, name, hint);
            });
            ui.vertical(|ui| {
                ui.set_width(width);
                control(ui);
            });
        });
    } else {
        words(ui, name, hint);
        ui.add_space(8.0);
        control(ui);
    }
    line(ui);
}

/// The hairline between two rows.
fn line(ui: &mut Ui) {
    ui.add_space(12.0);
    let x = ui.max_rect().x_range();
    theme::hrule(ui, ui.cursor().min.y, x.min, x.max);
    ui.add_space(12.0);
}

/// The width of [`theme::cells`] with these names.
fn cells_width(ui: &Ui, names: &[&str]) -> f32 {
    names.iter().map(|n| theme::text_size(ui, n, Type::Hud).x + 2.0 * m::CELL_PAD).sum()
}

/// A row with a segmented choice. Returns the value of the clicked cell.
fn choice<T: Copy + PartialEq>(ui: &mut Ui, name: &str, hint: &str, options: &[(&str, T)], now: impl Fn(T) -> bool) -> Option<T> {
    let names: Vec<&str> = options.iter().map(|o| o.0).collect();
    let selected = options.iter().position(|o| now(o.1));
    let mut clicked = None;
    let width = cells_width(ui, &names);
    row(ui, name, hint, width, |ui| clicked = theme::cells(ui, &names, selected, false));
    clicked.map(|i| options[i].1)
}

/// The width of the buttons of [`buttons`].
fn buttons_width(ui: &Ui, names: &[&str]) -> f32 {
    let each: f32 = names.iter().map(|n| theme::text_size(ui, n, Type::Label).x + 2.0 * m::BUTTON_PAD).sum();
    each + 8.0 * names.len().saturating_sub(1) as f32
}

/// Buttons side by side, going on in the next line when they do not fit. Returns the clicked one.
fn buttons(ui: &mut Ui, names: &[&str]) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        for (i, name) in names.iter().enumerate() {
            if theme::button(ui, name, false, true, 0.0).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// A row with one button. True when it was clicked.
fn button_row(ui: &mut Ui, name: &str, hint: &str, button: &str) -> bool {
    let width = buttons_width(ui, &[button]);
    let mut clicked = false;
    row(ui, name, hint, width, |ui| clicked = buttons(ui, &[button]).is_some());
    clicked
}

/// A row with an on/off switch. True when it was flipped.
fn switch_row(ui: &mut Ui, name: &str, hint: &str, on: &mut bool) -> bool {
    let text = if *on { "ON" } else { "OFF" };
    let width = theme::text_size(ui, "OFF", Type::Hud).x + 24.0;
    let mut changed = false;
    row(ui, name, hint, width, |ui| changed = theme::toggle(ui, text, on).changed());
    changed
}

fn megabytes(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / (1024.0 * 1024.0))
}

// -------------------------------------------------------------------- the tabs

fn general(ui: &mut Ui, model: &mut Model<'_>, out: &mut Vec<Action>) {
    let prefs = &mut *model.prefs;
    let modes = [("SIMPLE", false), ("ADVANCED", true)];
    if let Some(v) = choice(ui, "Mode", "Advanced shows every setting.", &modes, |v| v == prefs.advanced) {
        prefs.advanced = v;
    }
    let scale = prefs.scale();
    let near = |v: f32| (v - scale).abs() < 0.005;
    if let Some(v) = choice(ui, "Text size", "Makes texts and buttons smaller or larger.", &SCALES, near) {
        prefs.ui_scale = v;
    }
    tutorials(ui, prefs);
    let hint = "Forgets the list of files you opened last.";
    if button_row(ui, "Recent files", hint, "CLEAR") {
        out.push(Action::ClearRecent);
    }
    let hint = "Asks GitHub whether there is a newer version.";
    switch_row(ui, "Look for updates at the start", hint, &mut prefs.updates);
    let status = if model.update_status.is_empty() { "Looks for a newer version now." } else { model.update_status };
    if button_row(ui, "Updates", status, "CHECK NOW") {
        out.push(Action::CheckUpdates);
    }
}

fn tutorials(ui: &mut Ui, prefs: &mut Prefs) {
    const AGAIN: &str = "SHOW THEM ALL AGAIN";
    let toggle = theme::text_size(ui, "OFF", Type::Hud).x + 24.0;
    let width = toggle + 8.0 + buttons_width(ui, &[AGAIN]);
    row(ui, "Tutorials", "Short tips that show up beside new things.", width, |ui| {
        ui.horizontal_wrapped(|ui| {
            let text = if prefs.tips { "ON" } else { "OFF" };
            theme::toggle(ui, text, &mut prefs.tips);
            if theme::button(ui, AGAIN, false, true, 0.0).clicked() {
                prefs.seen.clear();
                prefs.tips = true;
            }
        });
    });
}

fn picture(ui: &mut Ui, model: &mut Model<'_>, out: &mut Vec<Action>) {
    let now = model.resolution;
    let hint = "How finely the print is built. Fine takes longer and more memory.";
    if let Some(r) = choice(ui, "Detail", hint, &DETAILS, |r| r == now)
        && r != now
    {
        out.push(Action::SetResolution(r));
    }
    if model.prefs.advanced {
        custom_size(ui, model, out);
    }
    if let Some(why) = model.downgrade {
        theme::text(ui, &format!("The print was made coarser to fit. {why}"), tok::WARN);
        line(ui);
    }
    let samples = model.prefs.preview_samples;
    let hint = "Quick settles at once but looks grainy. Saved pictures are not affected.";
    if let Some(v) = choice(ui, "Picture while you work", hint, &SAMPLES, |v| v == samples) {
        model.prefs.preview_samples = v;
    }
    let hint = "Puts scene, camera, light and lens back to how they came.";
    if button_row(ui, "Camera and light", hint, "RESET CAMERA AND LIGHT") {
        out.push(Action::ResetCamera);
    }
}

/// The custom size and the memory budget, for the advanced mode.
fn custom_size(ui: &mut Ui, model: &mut Model<'_>, out: &mut Vec<Action>) {
    words(ui, "Custom size", "The edge of the smallest cube the print is built from.");
    ui.add_space(8.0);
    let tuned = matches!(model.resolution, Resolution::Custom(_));
    theme::param_row(ui, "CUSTOM", &format!("{:.2} MM", model.custom_mm), tuned);
    let resp = theme::slider(ui, "custom_size", model.custom_mm, 0.05..=1.0, model.nozzle / 2.0, 0.01);
    if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
        out.push(Action::SetResolution(Resolution::Custom(*model.custom_mm)));
    }
    theme::readout(ui, "MEMORY BUDGET", &megabytes(model.budget_bytes), tok::INK);
    line(ui);
}

fn simulation(ui: &mut Ui, model: &mut Model<'_>, out: &mut Vec<Action>) {
    let mut on = model.simulation;
    if switch_row(ui, "Show prints as printed", "New files are simulated when they open.", &mut on) {
        out.push(Action::SwitchSimulation(on));
    }
    let now = model.method;
    let hint =
        "Accurate solves how the melt flows: seconds for a small print, minutes for a big one. Balanced takes less than half as long, quick seconds.";
    if let Some(v) = choice(ui, "Method", hint, &METHODS, |v| v == now)
        && v != now
    {
        out.push(Action::SetMethod(v));
    }
    let hint = "Matches the pictures to your own printer with a test print.";
    if button_row(ui, "My printer", hint, "CALIBRATE AND FINE-TUNE") {
        out.extend([Action::OpenPrinter, Action::Close]);
    }
}

fn filaments(ui: &mut Ui, model: &mut Model<'_>, out: &mut Vec<Action>) {
    let count = model.filaments;
    let many = if count == 1 { "" } else { "s" };
    theme::text(ui, &format!("Your library has {count} filament{many}."), tok::INK);
    if model.library_unsaved {
        theme::text(ui, "Its changes are not saved yet.", tok::WARN);
    }
    line(ui);
    if button_row(ui, "Library", "Colours, surfaces and how much light shines through.", "OPEN THE LIBRARY") {
        out.extend([Action::OpenLibrary, Action::Close]);
    }
    if button_row(ui, "Import", "Adds filaments from a file.", "IMPORT") {
        out.extend([Action::Import, Action::Close]);
    }
    if button_row(ui, "Export", "Saves every filament to a file, to keep or to share.", "EXPORT ALL") {
        out.push(Action::ExportAll);
    }
}

fn keys(ui: &mut Ui) {
    let width = KEY_W.min(ui.available_width() * 0.45);
    for shortcut in KEYS {
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::hover());
            theme::text_at(ui, rect.left_center(), Align2::LEFT_CENTER, shortcut.shown, Type::Mono, tok::INK);
            ui.with_layout(Layout::top_down(Align::Min), |ui| theme::text(ui, shortcut.does, tok::MUTED));
        });
    }
}

fn about(ui: &mut Ui, model: &mut Model<'_>) {
    words(ui, &format!("LayerLens {}", env!("CARGO_PKG_VERSION")), "Free for non-commercial use, CC BY-NC-SA 4.0");
    line(ui);
    words(ui, "Engine", ENGINE_REV.trim());
    line(ui);
    folder(ui, model.folder);
    words(ui, "Graphics card", model.graphics);
    line(ui);
    words(ui, "The open print", if model.stats.is_empty() { "No print is open." } else { "" });
    for stat in model.stats {
        theme::hud(ui, stat, tok::MUTED);
    }
}

/// Where the settings are kept, with a button that copies the path.
fn folder(ui: &mut Ui, folder: Option<&Path>) {
    let Some(folder) = folder else {
        words(ui, "Settings folder", "There is none on this computer, so nothing is kept.");
        line(ui);
        return;
    };
    let path = folder.display().to_string();
    if button_row(ui, "Settings folder", &path, "COPY PATH") {
        ui.ctx().copy_text(path.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the window shows in a test.
    struct Fixture {
        prefs: Prefs,
        custom: f32,
        stats: Vec<String>,
        state: State,
        screen: Vec2,
    }

    impl Fixture {
        fn new(screen: Vec2) -> (egui::Context, Fixture) {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let stats = vec!["120 LAYERS".to_string(), "48 K SEGMENTS".to_string(), "STANDARD 0.20 MM".to_string()];
            (ctx, Fixture { prefs: Prefs::default(), custom: 0.2, stats, state: State::default(), screen })
        }

        fn frame(&mut self, ctx: &egui::Context, events: Vec<egui::Event>) -> (egui::FullOutput, Vec<Action>) {
            let screen = Rect::from_min_size(Pos2::ZERO, self.screen);
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut actions = Vec::new();
            let output = ctx.run_ui(input, |ui| {
                let model = Model {
                    prefs: &mut self.prefs,
                    resolution: Resolution::Standard,
                    custom_mm: &mut self.custom,
                    nozzle: 0.4,
                    budget_bytes: 2 << 30,
                    downgrade: Some("Hero needs more memory than the card has."),
                    simulation: false,
                    method: Method::Fluid,
                    filaments: 12,
                    library_unsaved: true,
                    folder: Some(Path::new("/home/someone/.config/layerlens/with/a/rather/long/way/to/it")),
                    graphics: "A graphics card with a long name · Vulkan",
                    stats: &self.stats,
                    update_status: "Version 9.9.9 is available. Engine v9.9.9 is out. It comes with a later LayerLens version.",
                };
                actions.extend(show(ui.ctx(), &mut self.state, model));
            });
            (output, actions)
        }

        /// The last of a few frames; the first one of a popup only measures.
        fn settled(&mut self, ctx: &egui::Context) -> egui::FullOutput {
            for _ in 0..3 {
                self.frame(ctx, vec![]).0.drop_without_applying_deltas();
            }
            self.frame(ctx, vec![]).0
        }

        /// Where `text` is drawn.
        fn find(&mut self, ctx: &egui::Context, text: &str) -> Pos2 {
            let output = self.settled(ctx);
            let found = texts(&output).into_iter().find(|t| t.0 == text).unwrap_or_else(|| panic!("no {text}"));
            output.drop_without_applying_deltas();
            found.1.center()
        }

        /// Clicks at `pos` and gives what was asked for.
        fn click(&mut self, ctx: &egui::Context, pos: Pos2) -> Vec<Action> {
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let mut all = Vec::new();
            for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![]] {
                let (output, actions) = self.frame(ctx, events);
                output.drop_without_applying_deltas();
                all.extend(actions);
            }
            all
        }

        fn press(&mut self, ctx: &egui::Context, text: &str) -> Vec<Action> {
            let pos = self.find(ctx, text);
            self.click(ctx, pos)
        }
    }

    /// Every text of a frame, with where it is and what it is clipped to.
    fn texts(output: &egui::FullOutput) -> Vec<(String, Rect, Rect)> {
        fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<(String, Rect, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()), clip)),
                egui::Shape::Vec(all) => all.iter().for_each(|s| walk(s, clip, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        output.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut out));
        out
    }

    /// The outlines of the controls of a frame.
    fn outlines(output: &egui::FullOutput) -> Vec<(Rect, Rect)> {
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.stroke.width > 0.0 => Some((r.rect, s.clip_rect)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_tab_fits_the_window() {
        // The two sizes of the app, and the smallest one with the largest text.
        for screen in [Vec2::new(1100.0, 640.0), Vec2::new(1440.0, 900.0), Vec2::new(1100.0, 640.0) / 1.5] {
            for (tab, advanced) in Tab::ALL.into_iter().flat_map(|t| [(t, false), (t, true)]) {
                let (ctx, mut fixture) = Fixture::new(screen);
                fixture.state.tab = tab;
                fixture.prefs.advanced = advanced;
                let output = fixture.settled(&ctx);
                let window = Rect::from_min_size(Pos2::ZERO, screen);
                let inside = |r: Rect, clip: Rect| {
                    let x = window.x_range().intersection(clip.x_range());
                    r.min.x >= x.min - 0.5 && r.max.x <= x.max + 0.5
                };
                let texts = texts(&output);
                for (text, rect, clip) in &texts {
                    assert!(inside(*rect, *clip), "{tab:?} at {screen}: {text:?} at {rect} leaves {clip}");
                }
                for (rect, clip) in outlines(&output) {
                    // The backdrop's own shapes are as large as the screen.
                    assert!(inside(rect, clip), "{tab:?} at {screen}: a box at {rect} leaves {clip}");
                }
                // The title and the tabs never scroll away.
                for name in ["Settings"].into_iter().chain(Tab::ALL.map(Tab::name)) {
                    assert!(texts.iter().any(|t| t.0 == name && window.contains_rect(t.1) && t.2.contains_rect(t.1)), "{name} at {screen}");
                }
                output.drop_without_applying_deltas();
            }
        }
    }

    #[test]
    fn a_click_on_advanced_sets_the_mode() {
        let (ctx, mut fixture) = Fixture::new(Vec2::new(1100.0, 640.0));
        fixture.press(&ctx, "ADVANCED");
        assert!(fixture.prefs.advanced);
        fixture.press(&ctx, "SIMPLE");
        assert!(!fixture.prefs.advanced);
        fixture.press(&ctx, "130 %");
        assert_eq!(fixture.prefs.ui_scale, 1.3);
    }

    #[test]
    fn the_tutorials_can_be_shown_again() {
        let (ctx, mut fixture) = Fixture::new(Vec2::new(1100.0, 640.0));
        fixture.prefs.tips = false;
        fixture.prefs.seen.insert("view".into());
        fixture.press(&ctx, "SHOW THEM ALL AGAIN");
        assert!(fixture.prefs.tips && fixture.prefs.seen.is_empty());
    }

    #[test]
    fn the_buttons_ask_the_app() {
        let (ctx, mut fixture) = Fixture::new(Vec2::new(1440.0, 900.0));
        assert_eq!(fixture.press(&ctx, "CLEAR"), [Action::ClearRecent]);
        assert_eq!(fixture.press(&ctx, "PICTURE"), []);
        assert_eq!(fixture.state.tab, Tab::Picture);
        assert_eq!(fixture.press(&ctx, "FINE"), [Action::SetResolution(Resolution::Hero)]);
        assert_eq!(fixture.press(&ctx, "NORMAL"), [], "it is that already");
        assert_eq!(fixture.press(&ctx, "RESET CAMERA AND LIGHT"), [Action::ResetCamera]);
        fixture.press(&ctx, "QUICK");
        assert_eq!(fixture.prefs.preview_samples, 16);
        fixture.state.tab = Tab::General;
        assert_eq!(fixture.press(&ctx, "CHECK NOW"), [Action::CheckUpdates]);
        fixture.press(&ctx, "ON");
        fixture.state.tab = Tab::Simulation;
        assert_eq!(fixture.press(&ctx, "OFF"), [Action::SwitchSimulation(true)]);
        assert_eq!(fixture.press(&ctx, "QUICK"), [Action::SetMethod(Method::Fast)]);
        assert_eq!(fixture.press(&ctx, "CALIBRATE AND FINE-TUNE"), [Action::OpenPrinter, Action::Close]);
        fixture.state.tab = Tab::Filaments;
        assert_eq!(fixture.press(&ctx, "OPEN THE LIBRARY"), [Action::OpenLibrary, Action::Close]);
        assert_eq!(fixture.press(&ctx, "EXPORT ALL"), [Action::ExportAll]);
    }

    #[test]
    fn escape_the_cross_and_a_click_beside_it_close() {
        let (ctx, mut fixture) = Fixture::new(Vec2::new(1440.0, 900.0));
        fixture.settled(&ctx).drop_without_applying_deltas();
        let esc = egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        let (output, actions) = fixture.frame(&ctx, vec![esc]);
        output.drop_without_applying_deltas();
        assert_eq!(actions, [Action::Close]);
        assert_eq!(fixture.click(&ctx, Pos2::new(20.0, 20.0)), [Action::Close]);
        // The × sits at the right end of the title row.
        let corner = (Vec2::new(1440.0, 900.0) - SIZE) * 0.5;
        let cross = Pos2::new(corner.x + SIZE.x - m::MARGIN - 8.0, corner.y + m::HEADER_H * 0.5);
        assert_eq!(fixture.click(&ctx, cross), [Action::Close]);
    }

    #[test]
    fn the_zoom_and_the_text_size_follow_each_other() {
        let ctx = egui::Context::default();
        let (mut state, mut prefs) = (State::default(), Prefs { ui_scale: 1.3, ..Prefs::default() });
        let mut frame = |prefs: &mut Prefs, ctx: &egui::Context| {
            ctx.run_ui(Default::default(), |ui| sync_zoom(ui.ctx(), &mut state, prefs)).drop_without_applying_deltas();
        };
        frame(&mut prefs, &ctx);
        frame(&mut prefs, &ctx);
        assert_eq!((ctx.zoom_factor(), prefs.ui_scale), (1.3, 1.3), "applied at the start");
        prefs.ui_scale = 0.9;
        frame(&mut prefs, &ctx);
        frame(&mut prefs, &ctx);
        assert_eq!((ctx.zoom_factor(), prefs.ui_scale), (0.9, 0.9), "applied when it changes");
        // As egui does for Ctrl and plus.
        ctx.set_zoom_factor(1.1);
        frame(&mut prefs, &ctx);
        assert_eq!(prefs.ui_scale, 1.1);
        ctx.set_zoom_factor(4.0);
        frame(&mut prefs, &ctx);
        frame(&mut prefs, &ctx);
        assert_eq!((ctx.zoom_factor(), prefs.scale()), (2.0, 2.0), "kept inside what works");
    }

    /// The app handles every key of the list. F1 and the comma open the help and these settings.
    #[test]
    fn every_listed_key_is_handled() {
        let app = include_str!("app.rs");
        let new = [Key::F1, Key::Comma];
        for key in KEYS.iter().flat_map(|s| s.keys) {
            assert!(new.contains(key) || app.contains(&format!("Key::{key:?}")), "{key:?} is listed but not handled");
        }
    }

    /// Pictures of every tab, to look at: `cargo test --release -p layerlens -- --ignored settings_pictures`.
    #[test]
    #[ignore = "needs a GPU and only draws pictures"]
    fn settings_pictures() {
        let rs = crate::screenshot::gpu().expect("a GPU");
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/settings-shots");
        std::fs::create_dir_all(&dir).expect("a folder for the pictures");
        for (name, screen, zoom) in [("large", [1440, 900], 1.0), ("small", [1100, 640], 1.0), ("zoomed", [1100, 640], 1.5)] {
            for tab in Tab::ALL {
                let (ctx, mut fixture) = Fixture::new(Vec2::new(screen[0] as f32, screen[1] as f32) / zoom);
                (fixture.state.tab, fixture.prefs.advanced) = (tab, true);
                let file = dir.join(format!("{name}-{}.png", tab.name().to_lowercase()));
                picture_of(&rs, &ctx, &mut fixture, screen, zoom, &file);
            }
        }
    }

    fn picture_of(rs: &egui_wgpu::RenderState, ctx: &egui::Context, fixture: &mut Fixture, px: [u32; 2], ppp: f32, file: &Path) {
        use egui_wgpu::wgpu;
        let mut output = None;
        // Enough frames for the popup to fade in.
        for _ in 0..30 {
            let frame = fixture.frame(ctx, vec![]).0;
            let mut renderer = rs.renderer.write();
            for (id, deltas) in &frame.textures_delta.set {
                deltas.iter().for_each(|d| renderer.update_texture(&rs.device, &rs.queue, *id, d));
            }
            if let Some(old) = output.replace(frame) {
                egui::FullOutput::drop_without_applying_deltas(old);
            }
        }
        let output = output.expect("a frame");
        let jobs = ctx.tessellate(output.shapes.clone(), ppp);
        output.drop_without_applying_deltas();
        let size = wgpu::Extent3d { width: px[0], height: px[1], depth_or_array_layers: 1 };
        let texture = rs.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: rs.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: px, pixels_per_point: ppp };
        let mut encoder = rs.device.create_command_encoder(&Default::default());
        {
            let mut renderer = rs.renderer.write();
            rs.queue.submit(renderer.update_buffers(&rs.device, &rs.queue, &mut encoder, &jobs, &screen));
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        let row = (px[0] * 4).div_ceil(256) * 256;
        let buffer = rs.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * px[1]),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(px[1]) };
        encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, size);
        rs.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("mapped"));
        rs.device.poll(wgpu::PollType::wait_indefinitely()).expect("drawn");
        let data = slice.get_mapped_range().expect("readable");
        let pixels = data.chunks(row as usize).flat_map(|l| &l[..px[0] as usize * 4]).copied().collect();
        let image = layerlens_render::Image { width: px[0], height: px[1], pixels, metadata: Vec::new() };
        image.save_png(file).expect("saved");
    }
}
