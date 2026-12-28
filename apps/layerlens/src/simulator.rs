//! The MY PRINTER page: the left panel with the state of the calibration and the settings of the simulation config,
//! few of them in the simple mode and all in the advanced one.

use egui::{Align2, CursorIcon, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use layerlens_simulate::config::{Kinematics, Method, ShaperType, SimConfig};
use layerlens_simulate::params::Parameter;

use crate::calibrate::Wizard;
use crate::prefs::{self, Prefs};
use crate::sim::Sim;
use crate::theme::{self, Type, m, tok};
use crate::tour::Spot;

const BOX_W: f32 = 84.0;
/// The height of a row in the list of the calibration's steps.
const STEP_H: f32 = 30.0;
/// The groups that are unfolded at first.
const OPEN_AT_FIRST: [&str; 2] = ["METHOD", "EFFECTS"];

/// The effects the simple mode offers, by their names in plain words.
const FLAWS: [(&str, &str); 6] = [
    ("STRINGS", "effects.stringing"),
    ("SEAMS", "effects.seams"),
    ("LAYER LINES", "effects.layer_lines"),
    ("OVERHANGS (SAGGING)", "effects.sagging"),
    ("CORNERS AND FLOW", "effects.flow"),
    ("RIPPLES (GHOSTING)", "effects.ghosting"),
];

/// A setting's path in the config and a few words about it; none where the title says it all.
type Row = (&'static str, &'static str);

/// The settings by what they change.
const GROUPS: &[(&str, &[Row])] = &[
    ("METHOD", &[("method", "Move by move, or quick")]),
    (
        "EFFECTS",
        &[
            ("effects.ghosting", "Ripples after sharp corners"),
            ("effects.flow", "Too much or little plastic"),
            ("effects.seams", "Scars where loops start"),
            ("effects.layer_lines", "Layers out of line"),
            ("effects.top_surface", "Uneven solid tops"),
            ("effects.sagging", "Droop on overhangs"),
            ("effects.collapse", "Unheld plastic droops or falls"),
            ("effects.stringing", "Threads left across travels"),
            ("effects.curling", "Steep edges that bend up"),
            ("effects.soft_walls", "Lumps on thin, warm walls"),
            ("effects.wall_pull", "Bands where holes begin"),
            ("effects.warping", "Corners curling off the bed"),
            ("effects.gloss", "Slow and hot turns shiny"),
            ("seed", "Changes the random details"),
        ],
    ),
    (
        "MOTION",
        &[
            ("printer.input_shaper.type", "Vibration filter of the firmware"),
            ("printer.input_shaper.mistuning", "Tuning error adds ripples"),
            ("printer.x.frequency_hz", "Lower: wider ripples"),
            ("printer.x.damping", "Higher stops ripples sooner"),
            ("printer.y.frequency_hz", "Lower: wider ripples"),
            ("printer.y.damping", "Higher stops ripples sooner"),
            ("printer.acceleration", ""),
            ("printer.corner_velocity", "Speed in corners"),
            ("printer.backlash_mm", "Play when an axis turns"),
            ("printer.guide_friction_n", "Friction of the guides"),
            ("printer.head_mass_g", "Weight of the print head"),
            ("printer.kinematics", "How the toolhead moves"),
            ("printer.bed_mass_g", "Heavy prints slow light beds"),
        ],
    ),
    (
        "EXTRUSION",
        &[
            ("printer.pressure_advance_error_s", "Thin starts, thick corners"),
            ("printer.advance_curve", "Empty: as the printer"),
            ("printer.feeder_eccentricity", "Wobble of the drive gear"),
            ("printer.feeder_circumference_mm", "Spacing of flow ripples"),
            ("printer.filament_drift", "Uneven filament thickness"),
            ("printer.gear_ripple", "Fine pattern on walls"),
            ("printer.filament_wetness", "Bubbles and more strings"),
            ("printer.bowden_mm", "Tube before the nozzle"),
        ],
    ),
    (
        "WALLS",
        &[
            ("walls.softness", "0: stiff as if cold"),
            ("walls.nozzle_push_n_mm", "More: lumps grow sooner"),
            ("walls.tears_at", "Low: small lumps, high: large"),
            ("walls.end_bulge", "Plastic past the line's end"),
            ("walls.melt_shrink", "Empty: from the plastic"),
            ("walls.pull_share", "Rest lowers the top"),
        ],
    ),
    (
        "AIR",
        &[
            ("air.part_fan_m_s", "Cools what hangs free"),
            ("air.side_fan_m_s", "If the print uses it"),
            ("air.chamber_fan_m_s", "Stirs the air"),
            ("air.holds_from", "Low: steep overhangs hold"),
            ("air.link_mm", "Small: finer but slower"),
        ],
    ),
    (
        "MELT",
        &[
            ("fluid.face", "Wide: lines pressed flatter"),
            ("fluid.melt_zone_mm", "Empty: from the file"),
            ("fluid.cells", "More: finer but much slower"),
            ("printer.z_stiffness_n_mm", "Low: nozzle rides up"),
            ("printer.feeds", "Less: the feeder slips"),
        ],
    ),
    (
        "LAYERS",
        &[
            ("printer.z_wobble_mm", "Banding on tall walls"),
            ("printer.z_pitch_mm", "Height per screw turn"),
            ("printer.z_repeatability_mm", "Layer height error"),
            ("printer.bed_unevenness_mm", "First layer thick or thin"),
            ("printer.first_layer_offset_mm", "Minus: squeezed onto the bed"),
        ],
    ),
    (
        "HEAT",
        &[
            ("printer.nozzle_c", "Empty: as the file"),
            ("printer.ambient_c", ""),
            ("printer.chamber_c", "Empty: file, else room"),
            ("walls.heat_cell_mm", "Small: finer but slower"),
            ("printer.bed_adhesion", "Grip of the first layer"),
        ],
    ),
];

/// A number being typed; it counts when the box loses the focus.
pub struct Edit {
    path: &'static str,
    text: String,
}

/// What the panel shows and changes.
pub struct Panel<'a> {
    pub sim: &'a mut Sim,
    pub edit: &'a mut Option<Edit>,
    /// The calibration is on the screen.
    pub calibrating: &'a mut bool,
    pub wizard: &'a mut Wizard,
    pub prefs: &'a mut Prefs,
    /// Every setting instead of the usual ones.
    pub advanced: bool,
    /// Gets where the elements are that a tutorial points at.
    pub spots: &'a mut Vec<(Spot, Rect)>,
    /// Draws the end of the settings.
    pub foot: &'a mut dyn FnMut(&mut Ui),
}

/// Draws the panel. True when a change is complete (not in the middle of a drag) and the print must follow.
pub fn panel(ui: &mut Ui, rect: Rect, mut p: Panel) -> bool {
    p.wizard.restore(p.prefs);
    ui.painter().rect_filled(rect, 0.0, tok::BG);
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("simulator").max_rect(rect));
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    let mut done = false;
    egui::ScrollArea::vertical().id_salt("simulator_scroll").auto_shrink([false, false]).show(&mut ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: m::MARGIN as i8, right: m::MARGIN as i8, ..Default::default() }).show(ui, |ui| {
            ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            ui.add_space(18.0);
            theme::eyebrow(ui, "MY PRINTER");
            ui.add_space(12.0);
            if *p.calibrating {
                step_list(ui, p.wizard, p.calibrating);
            } else {
                done = settings(ui, &mut p);
            }
            ui.add_space(24.0);
        });
    });
    p.wizard.keep(p.prefs);
    done
}

/// Everything but the list of the calibration's steps.
fn settings(ui: &mut Ui, p: &mut Panel) -> bool {
    let card = ui.scope(|ui| status(ui, p.wizard, p.prefs, p.calibrating)).response.rect;
    p.spots.push((Spot::Calibrate, card));
    let mut done = undo(ui, p);
    ui.add_space(12.0);
    let top = ui.cursor().min;
    done |= head(ui, p.sim, p.advanced);
    if p.advanced {
        for (title, group) in GROUPS {
            done |= fold(ui, title, group, p.sim, p.edit);
        }
    } else {
        done |= simple(ui, p);
    }
    p.spots.push((Spot::Printer, Rect::from_min_max(top, Pos2::new(top.x + ui.available_width(), ui.min_rect().max.y))));
    ui.add_space(14.0);
    (p.foot)(ui);
    done
}

/// The offer to take back a calibration or a reset.
fn undo(ui: &mut Ui, p: &mut Panel) -> bool {
    // While the pointer is down the button stays, so that it does not move what is being dragged.
    let name = match ui.input(|i| i.pointer.any_down()) {
        true => p.wizard.undo_offered(),
        false => p.wizard.undo_name(&p.sim.config),
    };
    let Some(name) = name else {
        ui.skip_ahead_auto_ids(1); // the widgets below keep their ids, and with them a focus
        return false;
    };
    ui.add_space(8.0);
    let clicked = theme::button(ui, name, false, true, ui.available_width()).clicked();
    if clicked {
        p.wizard.undo(&mut p.sim.config, p.prefs);
    }
    clicked
}

/// Where the calibration stands, and the way into it.
fn status(ui: &mut Ui, wizard: &mut Wizard, prefs: &Prefs, calibrating: &mut bool) {
    let compared = wizard.parts().filter(|(_, level)| level.is_some()).count();
    let (title, color, note, action) = if wizard.started() {
        let title = format!("Calibration started: {compared} of {} parts compared", wizard.parts().count());
        (title, tok::ACCENT_INK, "Go on when the test print is done.", "GO ON")
    } else if let Some(then) = prefs.calibrated {
        let title = format!("Calibrated {}", prefs::ago(then, prefs::now()));
        (title, tok::GOOD, "Do it again for another filament or after repairs.", "CALIBRATE AGAIN")
    } else {
        let note = "The simulation guesses how your printer prints until you compare a test print with pictures.";
        ("Not calibrated yet".to_owned(), tok::WARN, note, "CALIBRATE")
    };
    egui::Frame::NONE.fill(tok::SUNKEN).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.add(egui::Label::new(egui::RichText::new(title).font(Type::Medium.font()).color(color)).wrap());
        theme::text(ui, note, tok::MUTED);
        let resp = theme::button(ui, action, true, true, ui.available_width());
        if resp.on_hover_text("Match the simulation to a real test print, step by step").clicked() {
            *calibrating = true;
        }
    });
}

/// The switch and what is wrong with the config file; with the file's name in the advanced mode.
fn head(ui: &mut Ui, sim: &mut Sim, advanced: bool) -> bool {
    let mut on = sim.is_on();
    let changed = theme::toggle(ui, "SIMULATION", &mut on).on_hover_text("Show the print as the simulation lays it down.").changed();
    if changed {
        sim.switch(on);
    }
    if advanced && let Some(file) = &sim.file {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        theme::readout(ui, "CONFIG", &name, tok::INK).on_hover_text(format!("Changes are saved to {}", file.display()));
    }
    if let Some(problem) = &sim.problem {
        theme::text(ui, problem, tok::WARN);
    }
    changed
}

/// The pages of the calibration: click one to go there.
fn step_list(ui: &mut Ui, wizard: &mut Wizard, calibrating: &mut bool) {
    let ready = ("Get ready", None, wizard.started());
    let parts: Vec<_> = wizard.parts().map(|(name, level)| (name, level, level.is_some())).collect();
    let rows = std::iter::once(ready).chain(parts).chain(std::iter::once(("Finish", None, false)));
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut go = None;
    for (page, (name, level, judged)) in rows.enumerate() {
        if step_row(ui, name, level, judged, page == wizard.page()).clicked() {
            go = Some(page);
        }
    }
    if let Some(page) = go {
        wizard.go_to(page);
    }
    ui.add_space(16.0);
    ui.spacing_mut().item_spacing.y = 8.0;
    if theme::button(ui, "START OVER", false, true, ui.available_width()).on_hover_text("Forget what was compared").clicked() {
        wizard.start_over();
    }
    if theme::button(ui, "CLOSE", false, true, ui.available_width()).on_hover_text("Go on later; nothing is lost").clicked() {
        *calibrating = false;
    }
}

fn step_row(ui: &mut Ui, name: &str, level: Option<&str>, judged: bool, here: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), STEP_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, here, name));
    if here || resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, tok::SUNKEN);
    }
    let square = Rect::from_center_size(Pos2::new(rect.min.x + 13.0, rect.center().y), Vec2::splat(10.0));
    if judged {
        ui.painter().rect_filled(square, 0.0, tok::ACCENT);
    } else {
        ui.painter().rect_stroke(square, 0.0, Stroke::new(1.0, tok::LINE_STRONG), StrokeKind::Inside);
    }
    let color = if here { tok::INK_STRONG } else { tok::INK };
    theme::text_at(ui, Pos2::new(rect.min.x + 28.0, rect.center().y), Align2::LEFT_CENTER, name, Type::Hud, color);
    let level = level.unwrap_or_default();
    theme::text_at(ui, Pos2::new(rect.max.x - 8.0, rect.center().y), Align2::RIGHT_CENTER, level, Type::Hud, tok::MUTED);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// The name of a few settings that belong together.
fn section(ui: &mut Ui, title: &str) {
    ui.add_space(14.0);
    theme::hud(ui, title, tok::ACCENT_INK);
    ui.add_space(4.0);
}

/// The few settings of the simple mode.
fn simple(ui: &mut Ui, p: &mut Panel) -> bool {
    let config = &mut p.sim.config;
    section(ui, "PRINTER TYPE");
    let mut done = printer_type(ui, &mut config.printer.kinematics);
    section(ui, "METHOD");
    done |= method(ui, config, ["ACCURATE", "BALANCED", "QUICK"]);
    section(ui, "HOW STRONG ARE THE FLAWS");
    for (name, path) in FLAWS {
        done |= flaw(ui, name, path, config);
    }
    ui.add_space(14.0);
    let defaults = SimConfig { enabled: config.enabled, ..SimConfig::default() };
    if theme::button(ui, "RESET TO THE DEFAULTS", false, *config != defaults, ui.available_width()).clicked() {
        let before = std::mem::replace(config, defaults);
        p.wizard.offer_undo("UNDO THE RESET", before, config, p.prefs.calibrated);
        p.prefs.calibrated = None;
        done = true;
    }
    done
}

/// The kind of printer in words. True when it was changed.
pub fn printer_type(ui: &mut Ui, kind: &mut Option<Kinematics>) -> bool {
    let kinds = [None, Some(Kinematics::Bedslinger), Some(Kinematics::Corexy)];
    let hints = [
        "Taken from the file, where it says so",
        "The bed carries the print back and forth: Bambu A1, Prusa MK, Ender 3",
        "The bed only goes down: Bambu P1 and X1, Prusa Core One, Voron",
    ];
    let sel = kinds.iter().position(|k| k == kind);
    let Some(i) = theme::cells_with_hints(ui, &["NOT SURE", "BED MOVES", "HEAD MOVES"], &hints, sel, true) else { return false };
    std::mem::replace(kind, kinds[i]) != kinds[i]
}

/// The three ways to simulate, under the given names.
fn method(ui: &mut Ui, config: &mut SimConfig, names: [&str; 3]) -> bool {
    let all = [Method::Fluid, Method::Process, Method::Fast];
    let clicked = theme::cells(ui, &names, all.iter().position(|m| *m == config.method), true).map(|i| all[i]);
    let changed = clicked.is_some_and(|m| m != config.method);
    config.method = clicked.unwrap_or(config.method);
    changed
}

/// How strong an effect is, in words.
fn strength(value: f32) -> String {
    match value {
        0.0 => "NONE".into(),
        1.0 => "NORMAL".into(),
        3.0 => "STRONG".into(),
        v => format!("{v:.1} \u{d7}"),
    }
}

/// One effect as a slider without a number box.
fn flaw(ui: &mut Ui, name: &str, path: &'static str, config: &mut SimConfig) -> bool {
    let Some(p) = SimConfig::parameters().iter().find(|p| p.path == path) else { return false };
    let mut value = config.get(path).unwrap_or(p.default);
    ui.add_space(4.0);
    theme::param_row(ui, name, &strength(value), value != p.default);
    let resp = theme::slider(ui, path, &mut value, p.min..=p.max, p.default, 0.1).on_hover_text(p.help);
    if resp.changed() {
        config.set(path, tidy(value, p));
    }
    slider_done(&resp)
}

/// A group of the advanced mode: its title folds it, RESET brings back its defaults.
fn fold(ui: &mut Ui, title: &str, group: &[Row], sim: &mut Sim, edit: &mut Option<Edit>) -> bool {
    let id = egui::Id::unique(("fold", title));
    let mut open = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| OPEN_AT_FIRST.contains(&title));
    ui.add_space(10.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, title));
    theme::text_at(ui, rect.left_center(), Align2::LEFT_CENTER, title, Type::Hud, tok::ACCENT_INK);
    let sign = if open { "\u{2212}" } else { "+" };
    let color = if resp.hovered() { tok::INK_STRONG } else { tok::MUTED };
    theme::text_at(ui, rect.right_center(), Align2::RIGHT_CENTER, sign, Type::Mono, color);
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    let mut done = false;
    let defaults = SimConfig::default();
    // Made even without the button: the ids of the rows below must not change while one of them is dragged.
    let place = Rect::from_min_max(rect.min, Pos2::new(rect.max.x - 24.0, rect.max.y));
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("reset", title)).max_rect(place).layout(layout));
    let changed = group.iter().any(|(path, _)| differs(&sim.config, &defaults, path));
    if changed && theme::text_button(&mut child, "RESET").clicked() {
        group.iter().for_each(|(path, _)| reset(&mut sim.config, &defaults, path));
        *edit = None;
        done = true;
    }
    if open {
        done |= rows(ui, group, sim, edit);
    }
    done
}

/// Whether a setting differs from its default.
fn differs(config: &SimConfig, defaults: &SimConfig, path: &str) -> bool {
    match path {
        "seed" => config.seed != defaults.seed,
        "method" => config.method != defaults.method,
        "printer.input_shaper.type" => config.printer.input_shaper.kind != defaults.printer.input_shaper.kind,
        "printer.kinematics" => config.printer.kinematics != defaults.printer.kinematics,
        _ => config.get(path) != defaults.get(path),
    }
}

/// Brings one setting back to its default.
fn reset(config: &mut SimConfig, defaults: &SimConfig, path: &str) {
    match path {
        "seed" => config.seed = defaults.seed,
        "method" => config.method = defaults.method,
        "printer.input_shaper.type" => config.printer.input_shaper.kind = defaults.printer.input_shaper.kind,
        "printer.kinematics" => config.printer.kinematics = defaults.printer.kinematics,
        _ => match defaults.get(path) {
            Some(value) => {
                config.set(path, value);
            }
            None => unset(config, path),
        },
    }
}

fn rows(ui: &mut Ui, rows: &[Row], sim: &mut Sim, edit: &mut Option<Edit>) -> bool {
    let mut done = false;
    for &(path, note) in rows {
        done |= ui
            .push_id(path, |ui| match SimConfig::parameters().iter().find(|p| p.path == path) {
                Some(p) => number(ui, p, note, &mut sim.config, edit),
                None => choice(ui, path, note, &mut sim.config),
            })
            .inner;
    }
    done
}

/// Title and description; leaves `right` points free beside them and returns the whole line.
fn heading(ui: &mut Ui, title: &str, note: &str, help: &str, right: f32) -> Rect {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), m::CONTROL_H), Sense::hover());
    let width = rect.width() - right;
    let title_y = if note.is_empty() { rect.center().y } else { rect.min.y + 8.0 };
    let title = theme::truncated(ui, title, Type::Hud, width);
    theme::text_at(ui, Pos2::new(rect.min.x, title_y), Align2::LEFT_CENTER, &title, Type::Hud, tok::INK);
    let note = theme::truncated(ui, note, Type::Body, width);
    theme::text_at(ui, Pos2::new(rect.min.x, rect.min.y + 25.0), Align2::LEFT_CENTER, &note, Type::Body, tok::MUTED);
    resp.on_hover_text(help);
    rect
}

fn number(ui: &mut Ui, p: &'static Parameter, note: &str, config: &mut SimConfig, edit: &mut Option<Edit>) -> bool {
    let note = [p.unit, note].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    let title = p.label.trim_end_matches(" override");
    let rect = heading(ui, title, &note, p.help, BOX_W + 8.0);
    let r = Rect::from_min_max(Pos2::new(rect.max.x - BOX_W, rect.min.y), rect.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
    let mut done = number_box(&mut child, p, config, edit);
    if p.path == "seed" {
        return done; // four billion values are no use on a slider
    }
    let mut value = config.get(p.path).unwrap_or(p.default);
    let resp = theme::slider(ui, p.path, &mut value, p.min..=p.max, p.default, 0.0);
    if resp.changed() {
        config.set(p.path, if resp.double_clicked() { value } else { tidy(value, p) });
    }
    if resp.double_clicked() {
        unset(config, p.path);
    }
    done |= slider_done(&resp);
    done
}

/// The end of a drag, a click, a key or a reset: not every step of a drag.
fn slider_done(resp: &Response) -> bool {
    resp.drag_stopped() || (resp.changed() && !resp.dragged()) || resp.double_clicked()
}

fn number_box(ui: &mut Ui, p: &'static Parameter, config: &mut SimConfig, edit: &mut Option<Edit>) -> bool {
    let mut text = match edit {
        Some(e) if e.path == p.path => e.text.clone(),
        _ => shown(config, p.path),
    };
    let resp = theme::text_input(ui, &mut text, BOX_W, true);
    if text.is_empty() && !resp.has_focus() {
        theme::text_at(ui, Pos2::new(resp.rect.min.x + 10.0, resp.rect.center().y), Align2::LEFT_CENTER, "AUTO", Type::Hud, tok::FAINT);
    }
    if resp.changed() {
        *edit = Some(Edit { path: p.path, text });
    }
    resp.lost_focus() && finish_edit(ui.ctx(), config, edit)
}

/// Takes the number being typed into the config, unless Escape was pressed or it is none. True when it did.
pub fn finish_edit(ctx: &egui::Context, config: &mut SimConfig, edit: &mut Option<Edit>) -> bool {
    let Some(Edit { path, text }) = edit.take() else { return false };
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return false;
    }
    let before = shown(config, path);
    let text = text.trim().replace(',', ".");
    if text.is_empty() {
        unset(config, path);
    } else if path == "seed" {
        // Not through f32, which would round a large seed.
        if let Ok(seed) = text.parse::<u32>() {
            config.seed = seed.into();
        }
    } else if let Some(v) = text.parse::<f32>().ok().filter(|v| v.is_finite()) {
        config.set(path, v);
    }
    shown(config, path) != before
}

/// The value as the box shows it: empty when it is not set.
fn shown(config: &SimConfig, path: &str) -> String {
    if path == "seed" { config.seed.to_string() } else { config.get(path).map(|v| v.to_string()).unwrap_or_default() }
}

/// Clears a setting that may be empty; any other keeps its value.
fn unset(config: &mut SimConfig, path: &str) {
    match path {
        "printer.chamber_c" => config.printer.chamber_c = None,
        "printer.nozzle_c" => config.printer.nozzle_c = None,
        "printer.advance_curve" => config.printer.advance_curve = None,
        "fluid.melt_zone_mm" => config.fluid.melt_zone_mm = None,
        "walls.melt_shrink" => config.walls.melt_shrink = None,
        "printer.acceleration" => config.printer.acceleration = None,
        "printer.corner_velocity" => config.printer.corner_velocity = None,
        _ => {}
    }
}

/// A slider's value with no more digits than the range needs.
fn tidy(value: f32, p: &Parameter) -> f32 {
    let digits = ((p.max - p.min) / 100.0).log10().floor();
    if digits >= 0.0 {
        let step = 10f32.powf(digits);
        return (value / step).round() * step;
    }
    format!("{value:.*}", -digits as usize).parse().unwrap_or(value)
}

fn choice(ui: &mut Ui, path: &str, note: &str, config: &mut SimConfig) -> bool {
    let Some(c) = SimConfig::choices().iter().find(|c| c.path == path) else { return false };
    heading(ui, c.label, note, c.help, 0.0);
    let changed = match path {
        "method" => method(ui, config, ["FLUID", "PROCESS", "FAST"]),
        "printer.input_shaper.type" => {
            let kinds = [ShaperType::None, ShaperType::Zv, ShaperType::Mzv];
            let kind = &mut config.printer.input_shaper.kind;
            let clicked = theme::cells(ui, &["NONE", "ZV", "MZV"], kinds.iter().position(|k| k == kind), true).map(|i| kinds[i]);
            let changed = clicked.is_some_and(|k| k != *kind);
            *kind = clicked.unwrap_or(*kind);
            changed
        }
        "printer.kinematics" => {
            let kinds = [None, Some(Kinematics::Bedslinger), Some(Kinematics::Corexy), Some(Kinematics::Cartesian)];
            theme::dropdown(ui, path, &mut config.printer.kinematics, &kinds, |k| k.map_or("AUTO".into(), |k| format!("{k:?}")))
        }
        _ => false,
    };
    ui.add_space(6.0);
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_has_one_row_with_a_short_note() {
        let mut rows: Vec<&str> = GROUPS.iter().flat_map(|g| g.1).map(|r| r.0).collect();
        let numbers = SimConfig::parameters().iter().map(|p| p.path);
        let mut all: Vec<&str> = numbers.chain(SimConfig::choices().iter().map(|c| c.path)).collect();
        all.retain(|p| !["version", "enabled"].contains(p)); // the version is fixed, and `enabled` is the switch
        rows.sort_unstable();
        all.sort_unstable();
        assert_eq!(rows, all);
        for (path, note) in GROUPS.iter().flat_map(|g| g.1) {
            assert!(note.split_whitespace().count() <= 5, "{path}: {note}");
        }
    }

    fn typed(config: &mut SimConfig, path: &'static str, text: &str) -> bool {
        finish_edit(&egui::Context::default(), config, &mut Some(Edit { path, text: text.into() }))
    }

    #[test]
    fn a_typed_number_is_clamped_and_a_bad_one_is_ignored() {
        let mut c = SimConfig::default();
        assert!(typed(&mut c, "effects.ghosting", "2,5"));
        assert_eq!(c.effects.ghosting, 2.5);
        assert!(typed(&mut c, "effects.ghosting", "99"));
        assert_eq!(c.effects.ghosting, 3.0);
        for bad in ["abc", "", "nan", "3"] {
            assert!(!typed(&mut c, "effects.ghosting", bad), "{bad}");
        }
        assert_eq!(c.effects.ghosting, 3.0);
        assert!(typed(&mut c, "printer.acceleration", "8000"));
        assert!(typed(&mut c, "printer.acceleration", ""));
        assert_eq!(c.printer.acceleration, None);
        assert!(typed(&mut c, "printer.nozzle_c", "240"));
        assert!(typed(&mut c, "printer.nozzle_c", ""));
        assert_eq!(c.printer.nozzle_c, None);
        assert!(typed(&mut c, "walls.melt_shrink", "0.1"));
        assert_eq!(c.walls.melt_shrink, Some(0.1));
        assert!(typed(&mut c, "walls.melt_shrink", ""));
        assert_eq!(c.walls.melt_shrink, None);
        assert!(typed(&mut c, "seed", "16777217"));
        assert_eq!(c.seed, 16_777_217);
    }

    /// What the panel works on.
    #[derive(Default)]
    struct State {
        sim: Sim,
        edit: Option<Edit>,
        calibrating: bool,
        wizard: Wizard,
        prefs: Prefs,
        advanced: bool,
    }

    /// Runs one frame of the panel with `events`.
    fn frame(ctx: &egui::Context, state: &mut State, events: Vec<egui::Event>) -> bool {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(m::LEFT_W, 3000.0));
        let mut done = false;
        let input = egui::RawInput { screen_rect: Some(rect), events, ..Default::default() };
        ctx.run_ui(input, |ui| {
            let State { sim, edit, calibrating, wizard, prefs, advanced } = state;
            done |= panel(ui, rect, Panel { sim, edit, calibrating, wizard, prefs, advanced: *advanced, spots: &mut Vec::new(), foot: &mut |_| () });
        })
        .drop_without_applying_deltas();
        done
    }

    fn button(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    #[test]
    fn a_drag_changes_the_config_at_once_but_is_complete_only_at_its_end() {
        for advanced in [true, false] {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut state = State { advanced, ..Default::default() };
            drag_the_first_slider(&ctx, &mut state);
        }
    }

    /// Finds the first slider (ghosting, or the strings of the simple mode) by dragging further and further down.
    fn drag_the_first_slider(ctx: &egui::Context, state: &mut State) {
        for y in (60..600).step_by(6) {
            let (a, b) = (Pos2::new(60.0, y as f32), Pos2::new(250.0, y as f32));
            frame(ctx, state, vec![egui::Event::PointerMoved(a)]);
            frame(ctx, state, vec![button(a, true)]);
            let during = frame(ctx, state, vec![egui::Event::PointerMoved(b)]);
            let effects = &state.sim.config.effects;
            let moved = if state.advanced { effects.ghosting } else { effects.stringing };
            let end = frame(ctx, state, vec![button(b, false)]);
            if moved != 1.0 {
                assert!(moved > 2.0, "{moved}");
                assert!(!during && end, "advanced {} y {y} during {during} end {end}", state.advanced);
                return;
            }
        }
        panic!("no slider found");
    }

    #[test]
    fn a_click_on_a_printer_type_chooses_it() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 100.0));
        let pos = Pos2::new(150.0, m::CONTROL_H * 0.5);
        let mut kind = None;
        for events in [vec![egui::Event::PointerMoved(pos)], vec![button(pos, true)], vec![button(pos, false)]] {
            let input = egui::RawInput { screen_rect: Some(rect), events, ..Default::default() };
            ctx.run_ui(input, |ui| {
                printer_type(ui, &mut kind);
            })
            .drop_without_applying_deltas();
        }
        assert_eq!(kind, Some(Kinematics::Bedslinger));
    }

    #[test]
    fn a_reset_brings_every_setting_back() {
        let defaults = SimConfig::default();
        let mut config = defaults.clone();
        for p in SimConfig::parameters() {
            config.set(p.path, if p.default == p.max { p.min } else { p.max });
        }
        config.method = Method::Fast;
        config.printer.kinematics = Some(Kinematics::Corexy);
        config.printer.input_shaper.kind = ShaperType::None;
        for (path, _) in GROUPS.iter().flat_map(|g| g.1) {
            reset(&mut config, &defaults, path);
            assert!(!differs(&config, &defaults, path), "{path}");
        }
        config.enabled = defaults.enabled;
        config.version = defaults.version;
        assert!(config == defaults);
    }
}
