//! The SIMULATION page: the left panel with every setting of the simulation config.

use egui::{Align2, Pos2, Rect, Response, Sense, Ui, Vec2};
use layerlens_simulate::config::{Kinematics, Method, ShaperType, SimConfig};
use layerlens_simulate::params::Parameter;

use crate::sim::Sim;
use crate::theme::{self, Type, m, tok};

const BOX_W: f32 = 84.0;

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
            ("walls.melt_shrink", "Volume lost while setting"),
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

/// Draws the panel. True when a change is complete (not in the middle of a drag) and the print must follow.
pub fn panel(ui: &mut Ui, rect: Rect, sim: &mut Sim, edit: &mut Option<Edit>, calibrating: &mut bool) -> bool {
    ui.painter().rect_filled(rect, 0.0, tok::BG);
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("simulator").max_rect(rect));
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    let mut done = false;
    egui::ScrollArea::vertical().id_salt("simulator_scroll").auto_shrink([false, false]).show(&mut ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: m::MARGIN as i8, right: m::MARGIN as i8, ..Default::default() }).show(ui, |ui| {
            ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            ui.add_space(18.0);
            theme::eyebrow(ui, "SIMULATION");
            ui.add_space(12.0);
            done |= head(ui, sim, calibrating);
            for (title, group) in GROUPS {
                done |= rows(ui, title, group, sim, edit);
            }
            ui.add_space(24.0);
        });
    });
    done
}

/// The switch, the config file, what is wrong with it and the way into the calibration.
fn head(ui: &mut Ui, sim: &mut Sim, calibrating: &mut bool) -> bool {
    let mut on = sim.is_on();
    let changed = theme::toggle(ui, "SIMULATION", &mut on).on_hover_text("Show the print as the simulation lays it down.").changed();
    if changed {
        sim.switch(on);
    }
    if let Some(file) = &sim.file {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        theme::readout(ui, "CONFIG", &name, tok::INK).on_hover_text(format!("Changes are saved to {}", file.display()));
    }
    if let Some(problem) = &sim.problem {
        ui.add(egui::Label::new(egui::RichText::new(problem).font(Type::Body.font()).color(tok::WARN)).wrap());
    }
    let label = if *calibrating { "CLOSE CALIBRATION" } else { "CALIBRATE" };
    let resp = theme::button(ui, label, !*calibrating, true, ui.available_width());
    if resp.clicked() {
        *calibrating = !*calibrating;
    }
    resp.on_hover_text("Match the simulation to a real test print, step by step");
    changed
}

fn rows(ui: &mut Ui, title: &str, rows: &[Row], sim: &mut Sim, edit: &mut Option<Edit>) -> bool {
    ui.add_space(14.0);
    theme::hud(ui, title, tok::ACCENT_INK);
    ui.add_space(4.0);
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

fn choice(ui: &mut Ui, path: &str, note: &str, config: &mut SimConfig) -> bool {
    let Some(c) = SimConfig::choices().iter().find(|c| c.path == path) else { return false };
    heading(ui, c.label, note, c.help, 0.0);
    let changed = match path {
        "method" => {
            let all = [Method::Process, Method::Fast];
            let clicked = theme::cells(ui, &["PROCESS", "FAST"], all.iter().position(|m| *m == config.method), true).map(|i| all[i]);
            let changed = clicked.is_some_and(|m| m != config.method);
            config.method = clicked.unwrap_or(config.method);
            changed
        }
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
        assert!(typed(&mut c, "seed", "16777217"));
        assert_eq!(c.seed, 16_777_217);
    }

    /// Runs one frame of the panel with `events`.
    fn frame(ctx: &egui::Context, sim: &mut Sim, edit: &mut Option<Edit>, calibrating: &mut bool, events: Vec<egui::Event>) -> bool {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(m::LEFT_W, 3000.0));
        let mut done = false;
        let input = egui::RawInput { screen_rect: Some(rect), events, ..Default::default() };
        ctx.run_ui(input, |ui| done |= panel(ui, rect, sim, edit, calibrating)).drop_without_applying_deltas();
        done
    }

    #[test]
    fn a_drag_changes_the_config_at_once_but_is_complete_only_at_its_end() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let (mut sim, mut edit, mut calibrating) = (Sim::default(), None, false);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        // Finds the first slider (ghosting) by dragging further and further down.
        for y in (60..320).step_by(6) {
            let (a, b) = (Pos2::new(60.0, y as f32), Pos2::new(250.0, y as f32));
            frame(&ctx, &mut sim, &mut edit, &mut calibrating, vec![egui::Event::PointerMoved(a)]);
            frame(&ctx, &mut sim, &mut edit, &mut calibrating, vec![button(a, true)]);
            let during = frame(&ctx, &mut sim, &mut edit, &mut calibrating, vec![egui::Event::PointerMoved(b)]);
            let moved = sim.config.effects.ghosting;
            let end = frame(&ctx, &mut sim, &mut edit, &mut calibrating, vec![button(b, false)]);
            if moved != 1.0 {
                assert!(moved > 2.0, "{moved}");
                assert!(!during && end);
                return;
            }
        }
        panic!("no slider found");
    }
}
