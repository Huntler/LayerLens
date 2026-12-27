//! The PHOTO page: scene, light, lens and the picture that is saved.

use egui::{Rect, Ui};
use layerlens_render::{self as render, Light, SettingDef, SettingOptions};

use super::{App, OutputSize};
use crate::theme::{self, Type, tok};
use crate::tour::Spot;

impl App {
    pub(super) fn left_photo(&mut self, ui: &mut Ui) {
        self.column(ui, "left_photo", |app, ui| {
            app.sec_scene(ui);
            app.sec_light(ui);
            app.sec_lens(ui);
            app.sec_output(ui);
            let tuned = app.light_tuned() || app.lens_tuned() || app.output_tuned();
            ui.add_space(12.0);
            app.mode_switch(ui, tuned);
        });
    }

    fn sec_scene(&mut self, ui: &mut Ui) {
        let start = ui.cursor().min;
        ui.add_space(18.0);
        theme::eyebrow(ui, "SCENE");
        ui.add_space(12.0);
        // Cells for up to four, a dropdown beyond that.
        let defs: Vec<std::sync::Arc<SettingDef>> = self.catalog.all().to_vec();
        let sel = defs.iter().position(|d| d.id == self.setting.id());
        if defs.len() <= 4 {
            let labels: Vec<&str> = defs.iter().map(|d| d.label.as_str()).collect();
            if let Some(i) = theme::cells(ui, &labels, sel, true) {
                self.set_scene(defs[i].clone());
            }
        } else {
            let mut cur = sel.unwrap_or(0);
            let all: Vec<usize> = (0..defs.len()).collect();
            if theme::dropdown(ui, "scene_pick", &mut cur, &all, |i| defs[*i].label.clone()) {
                self.set_scene(defs[cur].clone());
            }
        }
        self.mark(ui, Spot::Scenes, Rect::from_two_pos(start, ui.min_rect().max));
        self.section_end(ui);
    }

    fn light_tuned(&self) -> bool {
        let (o, d) = (*self.setting.options(), *self.setting.defaults().options());
        o.backlit || !o.reflections || (o.imperfections - d.imperfections).abs() > 1e-3
    }

    fn sec_light(&mut self, ui: &mut Ui) {
        let start = ui.cursor().min;
        let d = *self.setting.defaults().options();
        let open = self.section_head(ui, 4, "LIGHT", self.light_tuned());
        theme::text(ui, "Shift-drag in the picture moves it too.", tok::MUTED);
        let usual = Light::default();
        let l = &mut self.light;
        theme::param_row(ui, "DIRECTION", &format!("{:.0}°", l.azimuth_deg), (l.azimuth_deg - usual.azimuth_deg).abs() > 0.5);
        theme::slider(ui, "light_azimuth", &mut l.azimuth_deg, 0.0..=360.0, usual.azimuth_deg, 1.0);
        theme::param_row(ui, "LIGHT HEIGHT", &format!("{:.0}°", l.elevation_deg), (l.elevation_deg - usual.elevation_deg).abs() > 0.5);
        if theme::slider(ui, "light_elevation", &mut l.elevation_deg, 5.0..=90.0, usual.elevation_deg, 1.0).changed() {
            *l = l.clamped();
        }
        if open {
            let s = self.setting.options_mut();
            theme::hud(ui, "BED PLATE", tok::MUTED);
            let sel = render::Plate::ALL.iter().position(|p| *p == s.plate);
            let labels: Vec<&str> = render::Plate::ALL.iter().map(|p| p.label()).collect();
            if let Some(i) = theme::cells(ui, &labels, sel, true) {
                s.plate = render::Plate::ALL[i];
            }
            theme::toggle(ui, "BACKLIT", &mut s.backlit);
            theme::toggle(ui, "REFLECTIONS", &mut s.reflections)
                .on_hover_text("Shiny non-metals (mat, plastic, the print) reflect their surroundings, not only the light");
            let mut pct = s.imperfections * 100.0;
            theme::param_row(ui, "IMPERFECTIONS", &format!("{pct:.0}%"), (s.imperfections - d.imperfections).abs() > 1e-3);
            theme::slider(ui, "imperfections", &mut pct, 0.0..=100.0, d.imperfections * 100.0, 5.0)
                .on_hover_text("Banding, strings, support scars, layer colour shifts, dust, fingerprints, overhang bloom");
            s.imperfections = pct / 100.0;
        }
        self.push_setting();
        self.mark(ui, Spot::Light, Rect::from_two_pos(start, ui.min_rect().max));
        self.section_end(ui);
    }

    fn lens_tuned(&self) -> bool {
        let (o, d) = (self.setting.options().lens, self.setting.defaults().options().lens);
        o.vignette != d.vignette || (o.vignette_strength - d.vignette_strength).abs() > 1e-3 || o.model != d.model || o.focus_shift_mm.abs() > 1e-3
    }

    /// The lens for beginners: what is blurred, and what is sharp.
    fn simple_lens(&mut self, ui: &mut Ui) {
        let usual = self.setting.defaults().options().lens.aperture_mm;
        let lens = &mut self.setting.options_mut().lens;
        theme::toggle(ui, "BLURRED BACKGROUND", &mut lens.dof).on_hover_text("Only a part of the print is sharp, as in a close-up photo");
        if lens.dof {
            theme::param_row(ui, "STRENGTH", &format!("{:.1} MM", lens.aperture_mm), (lens.aperture_mm - usual).abs() > 1e-3);
            theme::slider(ui, "aperture", &mut lens.aperture_mm, 0.0..=15.0, usual, 0.1);
            let armed = self.sv.pick_focus;
            let text = if armed { "CLICK IN THE PICTURE…" } else { "PICK WHAT IS SHARP" };
            if theme::button(ui, text, false, self.doc.is_some(), ui.available_width()).clicked() {
                self.sv.pick_focus = !armed;
            }
        }
    }

    fn output_tuned(&self) -> bool {
        self.samples != 512 || !self.denoise || !self.adaptive || !self.png_meta || self.look_strength < 1.0
    }

    pub(super) fn sec_lens(&mut self, ui: &mut Ui) {
        let start = ui.cursor().min;
        let (o, d) = (*self.setting.options(), *self.setting.defaults().options());
        let open = self.section_head(ui, 5, "LENS", self.lens_tuned());
        if !self.advanced() {
            self.simple_lens(ui);
        } else {
            self.full_lens(ui, o, d, open);
        }
        self.push_setting();
        self.mark(ui, Spot::Lens, Rect::from_two_pos(start, ui.min_rect().max));
        self.section_end(ui);
    }

    /// Everything about the lens.
    fn full_lens(&mut self, ui: &mut Ui, o: SettingOptions, d: SettingOptions, open: bool) {
        // Lens model.
        theme::param_row(ui, "LENS", "", false);
        let mut model = o.lens.model;
        theme::dropdown(ui, "lens_model", &mut model, &render::LensModel::ALL, |m| m.label().to_string());
        if model != o.lens.model {
            self.setting.options_mut().lens.model = model;
        }
        let note = if model == render::LensModel::None { "Fitted camera, no distortion." } else { "Full-frame equivalent; zoom moves the camera." };
        theme::label(ui, note, Type::Body, tok::FAINT);

        // Depth of field: on/off and strength (aperture radius).
        let s = self.setting.options_mut();
        theme::toggle(ui, "DEPTH OF FIELD", &mut s.lens.dof);
        theme::param_row(ui, "STRENGTH", &format!("{:.1} MM", s.lens.aperture_mm), (s.lens.aperture_mm - d.lens.aperture_mm).abs() > 1e-3);
        if theme::slider(ui, "aperture", &mut s.lens.aperture_mm, 0.0..=15.0, d.lens.aperture_mm, 0.1).changed() && s.lens.aperture_mm > 0.0 {
            s.lens.dof = true;
        }

        // What is in focus.
        theme::hud(ui, "FOCUS", tok::MUTED);
        let sel = if s.lens.focus.is_some() { 1 } else { 0 };
        if let Some(i) = theme::cells(ui, &["AUTO", "PICKED"], Some(sel), true) {
            if i == 0 {
                s.lens.focus = None;
            } else if s.lens.focus.is_none() {
                self.sv.pick_focus = true;
            }
        }
        let auto_target = if self.setting.def.manifest.camera.focus.eq_ignore_ascii_case("top") { "TOP OF THE PRINT" } else { "PRINT CENTRE" };
        let s = self.setting.options_mut();
        let target = match s.lens.focus {
            Some(p) => format!("{:.0}, {:.0}, {:.0} MM", p[0], p[1], p[2]),
            None => auto_target.to_string(),
        };
        theme::readout(ui, "ON", &target, if s.lens.focus.is_some() { tok::ACCENT_INK } else { tok::INK });
        let armed = self.sv.pick_focus;
        let w = ui.available_width();
        if theme::button(ui, if armed { "CLICK IN THE VIEW…" } else { "PICK IN VIEW" }, false, self.doc.is_some(), w).clicked() {
            self.sv.pick_focus = !armed;
        }
        let range = self
            .shown_scene()
            .map(|s| {
                let b = s.bounds().size();
                b[0].max(b[1]).max(b[2]).max(10.0)
            })
            .unwrap_or(50.0)
            .ceil();
        let s = self.setting.options_mut();
        let shift = s.lens.focus_shift_mm;
        theme::param_row(ui, "FOCUS SHIFT", &format!("{}{:.1} MM", if shift > 0.0 { "+" } else { "" }, shift), shift.abs() > 1e-3);
        theme::slider(ui, "focus_shift", &mut s.lens.focus_shift_mm, -range..=range, 0.0, 0.5);
        theme::label(ui, "Nearer ← → farther. Alt-click also focuses.", Type::Body, tok::FAINT);

        if open {
            let s = self.setting.options_mut();
            theme::toggle(ui, "VIGNETTE", &mut s.lens.vignette);
            theme::param_row(ui, "VIGNETTE STRENGTH", &format!("{:.2}", s.lens.vignette_strength), (s.lens.vignette_strength - 1.0).abs() > 1e-3);
            theme::slider(ui, "vig", &mut s.lens.vignette_strength, 0.0..=2.0, 1.0, 0.05);
        }
    }

    /// The look dropdown (always shown, next to SAVE IMAGE) and, in the advanced view, its strength.
    pub(super) fn look_picker(&mut self, ui: &mut Ui, advanced: bool) {
        let defs = self.looks.all().to_vec();
        if defs.is_empty() {
            return;
        }
        let mut sel = defs.iter().position(|d| d.id.eq_ignore_ascii_case(&self.look)).unwrap_or(0);
        let resp_changed = theme::dropdown(ui, "look", &mut sel, &(0..defs.len()).collect::<Vec<_>>(), |i| format!("LOOK · {}", defs[*i].label));
        if resp_changed {
            self.look = defs[sel].id.clone();
        }
        if advanced && !defs[sel].look.is_identity() {
            let mut pct = self.look_strength * 100.0;
            theme::param_row(ui, "LOOK STRENGTH", &format!("{pct:.0}%"), self.look_strength < 1.0);
            if theme::slider(ui, "look_strength", &mut pct, 0.0..=100.0, 100.0, 5.0).changed() {
                self.look_strength = (pct / 100.0).clamp(0.0, 1.0);
            }
        }
    }

    pub(super) fn sec_output(&mut self, ui: &mut Ui) {
        let start = ui.cursor().min;
        let open = self.section_head(ui, 6, "PICTURE", self.output_tuned());
        let sel = match self.output {
            OutputSize::S1080 => 0,
            OutputSize::S2048 => 1,
            OutputSize::S4096 => 2,
            OutputSize::View => 3,
        };
        if let Some(i) = theme::cells(ui, &["1080", "2048", "4096", "WINDOW"], Some(sel), true) {
            self.output = [OutputSize::S1080, OutputSize::S2048, OutputSize::S4096, OutputSize::View][i];
        }
        // The look may change the aspect (Phone 4:3, DSLR 3:2).
        let s = self.develop().framing(self.output_size()).size;
        theme::readout(ui, "IMAGE", &format!("{} × {} PX", s[0], s[1]), tok::INK);
        self.look_picker(ui, open);
        let w = ui.available_width();
        if let Some((f, text)) = self.export_progress() {
            theme::readout(ui, "RENDERING IMAGE", &text, tok::ACCENT_INK);
            theme::progress_bar(ui, f);
            if theme::button(ui, "CANCEL", false, true, w).on_hover_text("Stop rendering; nothing is saved (Esc)").clicked() {
                self.cancel_export();
            }
        } else if theme::button(ui, "SAVE IMAGE", true, self.doc.is_some(), w).clicked() {
            self.save_image();
        }
        self.mark(ui, Spot::SaveImage, Rect::from_two_pos(start, ui.min_rect().max));
        let hint = "A .lens file with the print and all settings, to go on later (Ctrl+S)";
        if theme::button(ui, "SAVE SCENE", false, self.doc.is_some(), w).on_hover_text(hint).clicked() {
            self.save_scene(false);
        }
        if open {
            let mut sp = self.samples as f32;
            theme::param_row(ui, "SAMPLES", &format!("{}", self.samples), self.samples != 512);
            if theme::slider(ui, "spp", &mut sp, 64.0..=2048.0, 512.0, 64.0).changed() {
                self.samples = sp as u32;
            }
            theme::toggle(ui, "DENOISE", &mut self.denoise);
            theme::toggle(ui, "ADAPTIVE", &mut self.adaptive).on_hover_text(
                "Stop tracing 8 × 8 tiles whose luminance has converged: the same quality for less time at high sample counts. Off traces every tile to the full count.",
            );
            theme::toggle(ui, "PNG METADATA", &mut self.png_meta);
        }
        self.section_end(ui);
    }
}
