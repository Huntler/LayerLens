//! The SCENES page: the left panel with the values of the shown scene and the capture behind CUSTOM.

use egui::{Align2, Pos2, Sense, Ui, Vec2};
use layerlens_optics as optics;

use crate::captures::{self, Capture, Control, Kind, Scenes, Up};
use crate::theme::{self, Type, m, tok};

/// What the page asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Values of the shown scene changed.
    Changed,
    /// Ask for a file and import it.
    Import,
    /// Forget the capture.
    Remove,
}

/// The values of scene `id`.
pub fn values(ui: &mut Ui, scenes: &mut Scenes, id: &str, now: &layerlens_render::settings::Manifest) -> Option<Action> {
    let base = scenes.base(id).cloned();
    let (Some(base), Some(_)) = (base, captures::controls(id).next()) else {
        note(ui, "The values of this scene are in its scene.toml.");
        return None;
    };
    let mut action = None;
    for c in captures::controls(id) {
        let (value, own) = (c.get(now), c.get(&base));
        if let Some(v) = ui.push_id(c.label, |ui| control(ui, c, &value, &own)).inner {
            scenes.tune(id, c, Some(v));
            action = Some(Action::Changed);
        }
    }
    ui.add_space(4.0);
    if theme::button(ui, "RESET", false, scenes.is_tuned(id), ui.available_width()).clicked() && scenes.is_tuned(id) {
        scenes.reset(id);
        action = Some(Action::Changed);
    }
    action
}

/// One value; the new one when it changed.
fn control(ui: &mut Ui, c: &Control, value: &[f32], own: &[f32]) -> Option<Vec<f32>> {
    let differs = value != own;
    match c.kind {
        Kind::Color => {
            let mut rgb = optics::linear_to_srgb8([value[0], value[1], value[2]]);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), m::CONTROL_H), Sense::hover());
            theme::text_at(ui, rect.left_center(), Align2::LEFT_CENTER, c.label, Type::Hud, tok::MUTED);
            let ink = if differs { tok::ACCENT_INK } else { tok::INK };
            theme::text_at(ui, Pos2::new(rect.max.x - 52.0, rect.center().y), Align2::RIGHT_CENTER, &optics::to_hex(rgb), Type::Mono, ink);
            let mut button = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
            button.color_edit_button_srgb(&mut rgb).changed().then(|| optics::srgb8_to_linear(rgb).to_vec())
        }
        Kind::Mm(lo, hi, step) => {
            let mut v = value[0];
            theme::param_row(ui, c.label, &format!("{v:.0} MM"), differs);
            theme::slider(ui, "value", &mut v, lo..=hi, own[0], step).changed().then(|| vec![v; value.len()])
        }
        Kind::Times(most) => {
            let mut k = value[0] / own[0].max(1e-6);
            theme::param_row(ui, c.label, &format!("× {k:.2}"), differs);
            theme::slider(ui, "value", &mut k, 0.0..=most, 1.0, 0.05).changed().then(|| own.iter().map(|v| v * k).collect())
        }
    }
}

/// The capture behind CUSTOM: its file and, while it is shown, how it lies around the print.
pub fn capture(ui: &mut Ui, scenes: &mut Scenes, shown: bool, loading: bool) -> Option<Action> {
    let mut action = None;
    let half = (ui.available_width() - 8.0) * 0.5;
    match scenes.active() {
        None => {
            theme::readout(ui, "CAPTURE", "NONE", tok::MUTED);
            note(ui, "Import a capture to use it as the CUSTOM scene: a textured mesh (.fbx), Gaussian splats (3DGS .ply) or a point cloud (.ply).");
        }
        Some(c) => {
            theme::readout(ui, "CAPTURE", &c.name, tok::INK);
            match &scenes.splats {
                Some(s) => {
                    let what = match s.kind() {
                        layerlens_render::Kind::Mesh => "TRIANGLES",
                        layerlens_render::Kind::Points => "POINTS",
                        layerlens_render::Kind::Splats => "SPLATS",
                    };
                    theme::readout(ui, what, &s.count().to_string(), tok::INK)
                }
                None if loading => theme::readout(ui, "SPLATS", "LOADING", tok::ACCENT_INK),
                None => theme::readout(ui, "SPLATS", "NOT READABLE", tok::WARN),
            };
            if scenes.splats.as_ref().is_some_and(|s| s.kind() == layerlens_render::Kind::Points) {
                note(
                    ui,
                    "This file is a point cloud, so it looks coarse up close and may have holes. A textured mesh (.fbx) of the same scan looks better.",
                );
            }
        }
    }
    ui.horizontal(|ui| {
        let some = scenes.active().is_some();
        if theme::button(ui, if some { "REPLACE" } else { "IMPORT" }, !some, !loading, half).clicked() && !loading {
            action = Some(Action::Import);
        }
        if some && theme::button(ui, "REMOVE", false, !loading, half).on_hover_text("Deletes LayerLens' copy, not your file").clicked() && !loading {
            action = Some(Action::Remove);
        }
    });
    let (Some(mut c), Some(splats), true) = (scenes.active().cloned(), scenes.splats.clone(), shown) else { return action };
    ui.add_space(8.0);
    theme::hud(ui, "UP AXIS OF THE FILE", tok::MUTED);
    if let Some(i) = theme::cells(ui, &["−Y", "+Y", "+Z"], Up::ALL.iter().position(|u| *u == c.up), true) {
        c.stand_up(Up::ALL[i], &splats);
    }
    placement(ui, &mut c);
    if Some(&c) != scenes.active() {
        scenes.place(c);
        action = Some(Action::Changed);
    }
    action
}

fn placement(ui: &mut Ui, c: &mut Capture) {
    // By powers of ten: captures range from a tabletop to a street.
    let mut size = c.width_mm.log10();
    theme::param_row(ui, "WIDTH OF THE CAPTURE", &format!("{:.2} M", c.width_mm / 1000.0), c.width_mm != Capture::WIDTH);
    let (lo, hi) = Capture::WIDTHS;
    if theme::slider(ui, "width", &mut size, lo.log10()..=hi.log10(), Capture::WIDTH.log10(), 0.01).changed() {
        c.resize(10f32.powf(size).clamp(lo, hi));
    }
    let reach = (c.width_mm * 0.5).ceil();
    for (i, label, reach) in [(0, "PRINT LEFT / RIGHT", reach), (1, "PRINT FRONT / BACK", reach), (2, "PRINT HEIGHT", (reach * 0.2).ceil())] {
        theme::param_row(ui, label, &format!("{:+.0} MM", c.foot[i]), c.foot[i] != 0.0);
        theme::slider(ui, label, &mut c.foot[i], -reach..=reach, 0.0, 1.0);
    }
    for (i, label, reach) in [(0, "TURN", 180.0), (1, "TILT FRONT / BACK", Capture::TILT), (2, "TILT LEFT / RIGHT", Capture::TILT)] {
        theme::param_row(ui, label, &format!("{:+.1}°", c.turn[i]), c.turn[i] != 0.0);
        theme::slider(ui, label, &mut c.turn[i], -reach..=reach, 0.0, 0.5);
    }
    note(ui, "Click a slider, then use the arrow keys for small steps.");
}

/// A hint over as many lines as it needs.
fn note(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).font(Type::Body.font()).color(tok::FAINT)).wrap());
}

/// The width and the margins of a left column.
pub fn column(ui: &mut Ui, id: &str, content: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(m::MARGIN as i8, 0)).show(ui, |ui| {
            ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            content(ui);
            ui.add_space(24.0);
        });
    });
}
