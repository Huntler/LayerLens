//! The picture of the print and the controls around it.

use egui::{Align2, Pos2, Rect, Sense, Ui, Vec2};

use super::{App, Page, Tab};
use crate::calibrate;
use crate::theme::{self, Icon, Type, m, tok};
use crate::tour::Spot;

impl App {
    pub(super) fn main_view(&mut self, ui: &mut Ui) {
        let full = ui.max_rect().shrink(m::MARGIN);
        let row = Rect::from_min_size(full.min, Vec2::new(full.width(), m::CONTROL_H));
        let calibrating = self.page == Page::Printer && (self.calibrating || self.doc.is_none());
        if !calibrating {
            self.picture_row(ui, row);
        }
        if calibrating {
            if calibrate::show(ui, full, &mut self.wizard, &mut self.calibrating, &mut self.sim.config, &mut self.prefs.prefs) {
                self.sim.switch(true);
                self.sim_changed(true);
                self.calibrating = false;
            }
            return;
        }
        // Viewport.
        let hint_h = 22.0;
        let vrect = Rect::from_min_max(Pos2::new(full.min.x, row.max.y + 12.0), Pos2::new(full.max.x, full.max.y - hint_h));
        let ppp = ui.ctx().pixels_per_point();
        self.viewport_px = [(vrect.width() * ppp) as u32, (vrect.height() * ppp) as u32];
        ui.painter().rect_filled(vrect, 0.0, tok::SUNKEN);
        let tab = self.shown_tab();
        let side_w = match tab {
            Tab::Layers if self.doc.is_some() => 46.0,
            _ => 0.0,
        };
        let img_rect = Rect::from_min_max(vrect.min, Pos2::new(vrect.max.x - side_w, vrect.max.y));
        self.mark(ui, Spot::Picture, img_rect);
        if let Some(scene) = self.shown_scene().cloned() {
            self.sv.max_samples = self.preview_samples();
            // The still image needs the GPU; keep the last viewport image meanwhile.
            self.sv.paused = self.export.is_some();
            self.sv.denoise = true;
            #[cfg(test)]
            {
                self.picture = Some(img_rect);
            }
            let mut lamp = self.lamp();
            let r = self.sv.show_in(ui, img_rect, &scene, &mut self.camera, lamp.as_mut().unwrap_or(&mut self.light));
            // The setting of the INSPECT page is not the user's.
            if r.focused.is_some() && self.page != Page::Check {
                self.setting = scene.setting();
                self.push_setting();
            }
            if self.page == Page::Check {
                self.inspect_view(ui, img_rect, &scene, &r.response);
            } else if let Some(h) = r.hover
                && ui.input(|i| i.pointer.is_still())
            {
                let fname = self.filaments.get(h.filament as usize).map(|f| f.name.clone()).unwrap_or_default();
                let part = h.part.and_then(|i| self.doc.as_ref()?.assembly.as_ref()?.parts.get(i as usize));
                let part = part.map(|p| format!("{} · ", p.name.to_uppercase())).unwrap_or_default();
                r.response.on_hover_ui_at_pointer(|ui| {
                    let text = format!("{part}LAYER {} · {} · {}", h.layer + 1, h.feature.label(), fname.to_uppercase());
                    theme::label(ui, &text, Type::Hud, tok::INK);
                });
            }
            if tab == Tab::Layers {
                self.layer_rail(ui, Rect::from_min_max(Pos2::new(img_rect.max.x, vrect.min.y), vrect.max));
            }
            self.corner_buttons(ui, img_rect);
        } else if self.assembly.shown {
            theme::text_at(ui, img_rect.center(), Align2::CENTER_CENTER, "Reading the plates…", Type::Display(26), tok::INK_STRONG);
        } else if self.page == Page::Improve {
            theme::text_at(ui, img_rect.center(), Align2::CENTER_CENTER, "Choose a project at the left", Type::Display(26), tok::INK_STRONG);
        }
        // Hint line.
        let hint = match (self.page, self.inspect.selected) {
            (Page::Check, None) if self.inspection().is_some() && self.sim.is_on() => {
                "CLICK A RING TO LOOK AT IT · POINT AT A LINE TO MEASURE IT · DRAG TO TURN · SCROLL TO ZOOM"
            }
            (Page::Check, Some(_)) => "N / P NEXT AND PREVIOUS · X CUTS IT OPEN · ESC GOES BACK · POINT AT A LINE TO MEASURE IT",
            (Page::Photo, _) => "DRAG TO TURN · RIGHT-DRAG TO MOVE · SCROLL TO ZOOM · SHIFT-DRAG MOVES THE LIGHT · ALT-CLICK FOCUSES",
            _ => "DRAG TO TURN · RIGHT-DRAG TO MOVE · SCROLL TO ZOOM · DOUBLE-CLICK TO RESET",
        };
        let hint = theme::truncated(ui, hint, Type::Hud, full.width());
        theme::text_at(ui, Pos2::new(full.min.x, full.max.y - hint_h * 0.5 + 4.0), Align2::LEFT_CENTER, &hint, Type::Hud, tok::FAINT);
    }

    pub(super) fn layer_rail(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(doc) = &self.doc else { return };
        let n = doc.scene.layer_count().max(1);
        let cur = self.view.max_layer.map_or(n, |m| m + 1);
        let track = Rect::from_min_max(Pos2::new(rect.center().x - 1.0, rect.min.y + 34.0), Pos2::new(rect.center().x + 1.0, rect.max.y - 34.0));
        let resp = ui.interact(rect, ui.scope_id().with("layer_rail"), Sense::click_and_drag());
        if (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let t = ((track.max.y - p.y) / track.height()).clamp(0.0, 1.0);
            let l = ((t * (n - 1) as f32).round() as u32 + 1).clamp(1, n);
            self.view.max_layer = if l >= n { None } else { Some(l - 1) };
            self.push_view();
        }
        if resp.double_clicked() {
            self.view.max_layer = None;
            self.push_view();
        }
        let y = track.max.y - (cur - 1) as f32 / (n - 1).max(1) as f32 * track.height();
        let p = ui.painter();
        p.rect_filled(track, 0.0, tok::LINE_STRONG);
        p.rect_filled(Rect::from_min_max(Pos2::new(track.min.x, y), track.max), 0.0, tok::ACCENT);
        p.rect_filled(
            Rect::from_center_size(Pos2::new(track.center().x, y), Vec2::new(18.0, 10.0)),
            0.0,
            if resp.hovered() { tok::INK_STRONG } else { tok::INVERT_BG },
        );
        theme::text_at(ui, Pos2::new(rect.center().x, rect.min.y + 14.0), Align2::CENTER_CENTER, &format!("{cur}"), Type::Hud, tok::OVERLAY);
        theme::text_at(ui, Pos2::new(rect.center().x, rect.max.y - 14.0), Align2::CENTER_CENTER, "1", Type::Hud, tok::FAINT);
    }

    /// Above the picture: planned or printed, plates or assembly, what is being worked on, and the layers.
    fn picture_row(&mut self, ui: &mut Ui, row: Rect) {
        let center = egui::Align::Center;
        let mut rc = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(center)));
        if self.page != Page::Check && !self.assembly.shown {
            let shown = self.tab == Tab::Layers;
            if theme::cells(&mut rc, &["LAYERS"], shown.then_some(0), false).is_some() {
                self.tab = if shown { Tab::View } else { Tab::Layers };
            }
        }
        let end = rc.min_rect().min.x;
        let rest = Rect::from_min_max(row.min, Pos2::new(end - 12.0, row.max.y));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rest).layout(egui::Layout::left_to_right(center)));
        let c = &mut c;
        let on = self.sim.is_on();
        let start = c.cursor().min;
        let hints = ["The print as the slicer planned it", "The print as a printer would lay it down, flaws included"];
        let picked = theme::cells_with_hints(c, &["AS SLICED", "AS PRINTED"], &hints, Some(usize::from(on)), false);
        self.mark(c, Spot::AsPrinted, Rect::from_two_pos(start, c.min_rect().max));
        if let Some(i) = picked
            && (i == 1) != on
        {
            self.simulate(i == 1);
        }
        if self.doc.as_ref().is_some_and(|d| d.assembly.is_some()) {
            c.add_space(4.0);
            let hints = ["One plate, as it lies on the bed", "All parts of the project put together"];
            if let Some(i) = theme::cells_with_hints(c, &["PLATES", "ASSEMBLY"], &hints, Some(usize::from(self.assembly.shown)), false) {
                self.show_assembly(i == 1);
            }
        }
        if let Some((stage, f)) = self.building().filter(|_| c.available_width() > 120.0) {
            c.add_space(4.0);
            let width = c.available_width().min(220.0);
            let (rect, _) = c.allocate_exact_size(Vec2::new(width, m::CONTROL_H), Sense::hover());
            let text = theme::truncated(c, &format!("{stage} {:.0}%", f * 100.0), Type::Hud, width);
            theme::text_at(c, rect.min + Vec2::new(0.0, 4.0), Align2::LEFT_TOP, &text, Type::Hud, tok::ACCENT_INK);
            let mut bar = c.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 8.0), rect.max)));
            theme::progress_bar(&mut bar, f);
        }
    }

    /// Icon buttons in the picture's top-right corner.
    fn corner_buttons(&mut self, ui: &mut Ui, picture: Rect) {
        let at = Rect::from_min_max(picture.min + Vec2::splat(12.0), Pos2::new(picture.max.x - 12.0, picture.min.y + 12.0 + m::CONTROL_H));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if theme::icon_button(&mut c, Icon::Camera, "Save a picture (Ctrl+E)").clicked() {
            self.save_image();
        }
        if theme::icon_button(&mut c, Icon::Fit, "See the whole print (Home)").clicked() {
            self.reset_view();
        }
    }
}
