//! The PREVIEW page: what the print is made of and what of it is shown.

use egui::{Align2, CursorIcon, Frame, Pos2, Rect, Sense, Ui, Vec2};
use layerlens_gcode::Feature;
use layerlens_optics::{self as optics, Surface};
use layerlens_render::ColorBy;

use super::{App, Page, color32, fmt_count, td_estimate, td_range};
use crate::theme::{self, Type, tok};
use crate::tour::Spot;

/// Seconds as "3 H 12 MIN".
fn duration(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round().max(1.0) as u32;
    if minutes < 60 { format!("{minutes} MIN") } else { format!("{} H {:02} MIN", minutes / 60, minutes % 60) }
}

impl App {
    pub(super) fn left_preview(&mut self, ui: &mut Ui) {
        self.column(ui, "left_preview", |app, ui| {
            app.sec_print(ui);
            app.sec_filaments(ui);
            app.sec_show(ui);
            let r = theme::next(ui, "Check this print", "Find flaws before you print it");
            app.mark(ui, Spot::Next, r.rect);
            if r.clicked() {
                app.page = Page::Check;
            }
            let tuned = app.fil_diameter_tuned() || app.view.color_by != ColorBy::Filament || app.view.cut_highlight;
            app.mode_switch(ui, tuned);
        });
    }

    fn fil_diameter_tuned(&self) -> bool {
        (self.fil_diameter - 1.75).abs() > 1e-3
    }

    fn sec_print(&mut self, ui: &mut Ui) {
        let start = ui.cursor().min;
        let open = self.section_head(ui, 0, "PRINT", self.fil_diameter_tuned());
        let Some(doc) = &self.doc else { return };
        let r = &doc.paths.report;
        let (name, flavour, warnings) = (doc.name.clone(), r.flavour.label(), r.warnings.clone());
        let (time, height, layers) = (doc.time.unwrap_or(r.time_s), doc.paths.model_bounds.size()[2], doc.paths.layers.len());
        let hint = if doc.time.is_some() { "As the slicer says" } else { "Estimated from the speeds in the file" };
        theme::readout(ui, "FILE", &name, tok::INK).on_hover_text(&name);
        if time > 0.0 {
            theme::readout(ui, "PRINT TIME", &duration(time), tok::INK).on_hover_text(hint);
        }
        theme::readout(ui, "HEIGHT", &format!("{height:.1} MM · {layers} LAYERS"), tok::INK);
        if self.advanced() {
            theme::readout(ui, "SLICER", flavour, tok::INK);
        }
        self.plate_picker(ui);
        self.part_list(ui, open);
        if !warnings.is_empty() {
            let resp = theme::readout(ui, "WARNINGS", &format!("{}", warnings.len()), tok::WARN).interact(Sense::click());
            if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Click to read them").clicked() {
                self.warnings_open = !self.warnings_open;
            }
            if self.warnings_open {
                warnings.iter().for_each(|w| _ = theme::text(ui, w, tok::MUTED));
            }
        }
        if open {
            self.reading_details(ui);
        }
        self.mark(ui, Spot::File, Rect::from_two_pos(start, ui.min_rect().max));
        self.section_end(ui);
    }

    /// How the file was read, and the filament diameter it was read with.
    fn reading_details(&mut self, ui: &mut Ui) {
        if let Some(doc) = &self.doc {
            let r = &doc.paths.report;
            theme::readout(ui, "ESTIMATED WIDTHS", &fmt_count(r.estimated_widths), tok::INK);
            theme::readout(ui, "DEPOSITED", &format!("{:.0} MM³", r.deposited_mm3), tok::INK);
            let unknown: u32 = r.unknown_commands.values().sum();
            theme::readout(ui, "UNKNOWN COMMANDS", &fmt_count(unknown as u64), tok::INK);
            let mut top: Vec<(&String, &u32)> = r.unknown_commands.iter().collect();
            top.sort_by(|a, b| b.1.cmp(a.1));
            if !top.is_empty() {
                let top: Vec<String> = top.into_iter().take(6).map(|(k, n)| format!("{k} ×{n}")).collect();
                theme::text(ui, &top.join("  ·  "), tok::FAINT);
            }
        }
        theme::param_row(ui, "FILAMENT DIAMETER", &format!("{:.2} MM", self.fil_diameter), self.fil_diameter_tuned());
        let resp = theme::slider(ui, "fil_d", &mut self.fil_diameter, 1.5..=3.0, 1.75, 0.05);
        if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
            self.reopen_current();
        }
    }

    /// The layers, the parts of the print that can be hidden, and its rotation.
    fn sec_show(&mut self, ui: &mut Ui) {
        let start = ui.cursor().min;
        let tuned = self.view.color_by != ColorBy::Filament || self.view.cut_highlight;
        let open = self.section_head(ui, 3, "SHOW", tuned);
        let mut changed = self.layer_slider(ui);
        let has = self.doc.as_ref().map_or(0, |d| d.features);
        for (label, f) in [("SUPPORTS", Feature::Support), ("SKIRT / BRIM", Feature::SkirtBrim), ("WIPE TOWER", Feature::WipeTower)] {
            // In an assembly another plate may have it.
            if !self.assembly.shown && has >> f as u16 & 1 == 0 {
                continue;
            }
            let mut on = !self.view.is_hidden(f);
            if theme::toggle(ui, label, &mut on).changed() {
                self.view.set_hidden(f, !on);
                changed = true;
            }
        }
        if open {
            theme::hud(ui, "COLOUR BY", tok::MUTED);
            let sel = match self.view.color_by {
                ColorBy::Filament | ColorBy::Findings => 0,
                ColorBy::Feature => 1,
                ColorBy::LayerTime => 2,
            };
            if let Some(i) = theme::cells(ui, &["FILAMENT", "FEATURE", "LAYER TIME"], Some(sel), true) {
                self.view.color_by = [ColorBy::Filament, ColorBy::Feature, ColorBy::LayerTime][i];
                changed = true;
            }
            changed |= theme::toggle(ui, "CUT-FACE HIGHLIGHT", &mut self.view.cut_highlight).changed();
        }
        if changed {
            self.push_view();
        }
        self.mark(ui, Spot::Show, Rect::from_two_pos(start, ui.min_rect().max));
        if !self.assembly.shown {
            self.turn(ui);
        }
        self.section_end(ui);
        ui.add_space(12.0);
    }

    fn layer_slider(&mut self, ui: &mut Ui) -> bool {
        let Some(doc) = self.doc.as_ref().filter(|_| !self.assembly.shown) else { return false };
        let n = doc.scene.layer_count();
        let cur = self.view.max_layer.map_or(n, |m| m + 1);
        let start = ui.cursor().min;
        theme::param_row(ui, "LAYERS", &format!("1–{cur} OF {n}"), cur != n);
        let mut v = cur as f32;
        let changed = theme::slider(ui, "layers", &mut v, 1.0..=n as f32, n as f32, 1.0)
            .on_hover_text("Look inside: take layers off the top ([ and ])")
            .changed();
        self.mark(ui, Spot::Layers, Rect::from_two_pos(start, ui.min_rect().max));
        if changed {
            let l = v.round() as u32;
            self.view.max_layer = if l >= n { None } else { Some(l.saturating_sub(1)) };
        }
        changed
    }

    /// The rotation of the print on the plate.
    fn turn(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        theme::param_row(ui, "TURN THE PRINT", &format!("{:+.0}°", self.rotation_z), self.rotation_z != 0.0);
        let resp = theme::slider(ui, "rot_z", &mut self.rotation_z, -180.0..=180.0, 0.0, 1.0);
        if resp.drag_stopped() || (resp.changed() && !resp.dragged()) || resp.double_clicked() {
            self.set_model_rotation(self.rotation_z);
        }
        if let Some(i) = theme::cells(ui, &["−90°", "0°", "+90°"], None, true) {
            match i {
                0 => self.rotate_model_by(-90.0),
                1 => self.set_model_rotation(0.0),
                _ => self.rotate_model_by(90.0),
            }
        }
    }

    /// A cell per plate, in rows that fit the column. A click also leaves the assembly.
    pub(super) fn plate_picker(&mut self, ui: &mut Ui) {
        let Some(doc) = self.doc.as_ref().filter(|d| d.plates.len() > 1) else { return };
        let (plates, current) = (doc.plates.clone(), doc.plate);
        let many = plates.len() > 4;
        let mut chosen = None;
        for row in plates.chunks(if many { 6 } else { 4 }) {
            let labels: Vec<String> = row.iter().map(|p| if many { format!("{p}") } else { format!("PLATE {p}") }).collect();
            let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
            let sel = row.iter().position(|p| Some(*p) == current && !self.assembly.shown);
            chosen = chosen.or(theme::cells(ui, &refs, sel, true).map(|i| row[i]));
        }
        if let Some(plate) = chosen {
            self.show_assembly(false);
            if Some(plate) != current {
                self.reopen_plate(plate);
            }
        }
    }

    /// What the plate or the assembly is made of; in full in the advanced view.
    pub(super) fn part_list(&self, ui: &mut Ui, full: bool) {
        let Some(doc) = &self.doc else { return };
        let Some(plan) = &doc.assembly else { return };
        let shown: Vec<_> = plan.parts.iter().filter(|p| self.assembly.shown || Some(p.plate) == doc.plate).collect();
        theme::readout(ui, "PARTS", &format!("{}", shown.len()), tok::INK);
        for part in shown.iter().filter(|_| full) {
            theme::readout(ui, &format!("PLATE {}", part.plate), &part.name.to_uppercase(), tok::MUTED);
        }
    }

    pub(super) fn reopen_plate(&mut self, plate: u32) {
        if let Some(doc) = &self.doc
            && let Some(p) = doc.lens_path.clone().or_else(|| self.current_path.clone())
        {
            self.open_rotated(p, Some(plate), Some(self.rotation_z));
        }
    }

    pub(super) fn reopen_current(&mut self) {
        if let Some(p) = self.current_path.clone() {
            let plate = self.doc.as_ref().and_then(|d| d.plate);
            self.open_rotated(p, plate, Some(self.rotation_z));
        }
    }

    pub(super) fn sec_filaments(&mut self, ui: &mut Ui) {
        let start = ui.cursor().min;
        let advanced = self.section_head(ui, 1, "COLOURS", false);
        if self.filaments.is_empty() {
            theme::readout(ui, "TOOLS", "NONE", tok::MUTED);
        }
        let mut changed = false;
        let used: Vec<bool> = match (self.assembly.shown, &self.doc) {
            (true, _) => self.assembly.used.map(Vec::from).unwrap_or_default(),
            (false, doc) => doc.as_ref().map(|d| d.paths.tools.iter().map(|t| t.used).collect()).unwrap_or_default(),
        };
        for i in 0..self.filaments.len() {
            if !used.get(i).copied().unwrap_or(true) {
                continue;
            }
            let f = self.filaments[i].clone();
            let w = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, 0.0, tok::SUNKEN);
            }
            let sw = Rect::from_min_size(Pos2::new(rect.min.x, rect.min.y + 3.0), Vec2::splat(34.0));
            theme::swatch(ui, sw, color32(f.color));
            let tx = sw.max.x + 12.0;
            let name = theme::truncated(ui, &f.name, Type::Body, w - 46.0);
            theme::text_at(ui, Pos2::new(tx, rect.min.y + 4.0), Align2::LEFT_TOP, &name, Type::Body, tok::INK);
            let about = if advanced { format!("TD {:.2} MM · {}", f.td_mm, f.hex()) } else { f.surface.label().to_string() };
            let mut j = theme::job(&about, Type::Hud, tok::FAINT);
            if advanced && f.td_estimated {
                theme::append(&mut j, "  ESTIMATED", Type::Hud, tok::WARN);
            }
            let g = ui.painter().layout_job(j);
            ui.painter().galley(Pos2::new(tx, rect.min.y + 24.0), g, tok::FAINT);
            if resp.clicked() {
                self.fil_open = if self.fil_open == Some(i) { None } else { Some(i) };
            }
            resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Choose another filament");
            let unfolded = self.fil_open == Some(i);
            let sel = Surface::ALL.iter().position(|s| *s == f.surface);
            let labels: Vec<&str> = Surface::ALL.iter().map(|s| s.label()).collect();
            if (advanced || unfolded)
                && let Some(k) = theme::cells(ui, &labels, sel, true)
            {
                let f = &mut self.filaments[i];
                if f.surface != Surface::ALL[k] && f.td_estimated {
                    f.td_mm = td_estimate(f.color, Surface::ALL[k]);
                }
                f.surface = Surface::ALL[k];
                changed = true;
            }
            if self.fil_open == Some(i) {
                // Unfolding list from the library.
                Frame::NONE.fill(tok::SUNKEN).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().id_salt(("lib", i)).max_height(220.0).show(ui, |ui| {
                        for (k, lf) in self.library.filaments.clone().iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, 0.0, tok::BG);
                            }
                            theme::swatch(ui, Rect::from_min_size(Pos2::new(r.min.x + 4.0, r.min.y + 5.0), Vec2::splat(16.0)), color32(lf.color));
                            let n = theme::truncated(ui, &lf.name, Type::Body, r.width() - 120.0);
                            theme::text_at(ui, Pos2::new(r.min.x + 28.0, r.center().y), Align2::LEFT_CENTER, &n, Type::Body, tok::INK);
                            theme::text_at(
                                ui,
                                Pos2::new(r.max.x - 6.0, r.center().y),
                                Align2::RIGHT_CENTER,
                                &format!("TD {:.2}", lf.td_mm),
                                Type::Hud,
                                tok::FAINT,
                            );
                            if resp.clicked() {
                                let mut nf = lf.clone();
                                nf.source = Some("library".into());
                                self.filaments[i] = nf;
                                self.hex_edit[i] = self.filaments[i].hex();
                                self.fil_open = None;
                                changed = true;
                                let _ = k;
                            }
                            resp.on_hover_cursor(CursorIcon::PointingHand);
                        }
                    });
                });
            }
            if advanced {
                let mut td = self.filaments[i].td_mm;
                theme::param_row(ui, "TD", &format!("{td:.2} MM"), self.filaments[i].td_estimated);
                if theme::slider(ui, &format!("td{i}"), &mut td, td_range(f.surface), f.td_mm, 0.05).changed() {
                    self.filaments[i].td_mm = td;
                    self.filaments[i].td_estimated = false;
                    changed = true;
                }
                ui.horizontal(|ui| {
                    if i >= self.hex_edit.len() {
                        self.hex_edit.resize(i + 1, String::new());
                    }
                    let r = theme::text_input(ui, &mut self.hex_edit[i], 110.0, true);
                    if r.changed()
                        && let Some(c) = optics::parse_hex(&self.hex_edit[i])
                    {
                        self.filaments[i].color = c;
                        changed = true;
                    }
                    if theme::button(ui, "SAVE TO LIBRARY", false, true, 0.0).clicked() {
                        let mut nf = self.filaments[i].clone();
                        nf.source = Some("user".into());
                        match self.library.filaments.iter_mut().find(|x| x.name == nf.name) {
                            Some(x) => *x = nf,
                            None => self.library.filaments.push(nf),
                        }
                        self.lib_dirty = true;
                        let _ = self.save_library(); // the footer says how it went
                    }
                });
            }
            ui.add_space(6.0);
        }
        if changed {
            self.push_filaments();
        }
        if theme::button(ui, "MANAGE FILAMENTS", false, true, ui.available_width()).on_hover_text("Your library of filaments").clicked() {
            self.page = Page::Filaments;
        }
        self.mark(ui, Spot::Filaments, Rect::from_two_pos(start, ui.min_rect().max));
        self.section_end(ui);
    }
}
