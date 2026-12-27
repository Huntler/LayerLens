//! The filament library.

use egui::{Align2, CursorIcon, Frame, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use layerlens_optics::{self as optics, Filament, Surface};

use super::{App, Page, color32, marked_after_click, td_estimate, td_range};
use crate::theme::{self, Type, m, tok};

impl App {
    pub(super) fn left_library(&mut self, ui: &mut Ui) {
        let margin = Frame::NONE.inner_margin(egui::Margin::symmetric(m::MARGIN as i8, 0));
        let added = margin.show(ui, |ui| self.library_tools(ui)).inner;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            margin.show(ui, |ui| {
                ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
                for (i, f) in self.library.filaments.clone().iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                    let sel = i == self.lib_sel;
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sel, &f.name));
                    if sel && added {
                        resp.scroll_to_me(None);
                    }
                    let marked = self.lib_marked.contains(&i);
                    if sel || marked {
                        ui.painter().rect_filled(r, 0.0, tok::SUNKEN);
                        if sel {
                            ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(2.0, r.height())), 0.0, tok::ACCENT);
                        }
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r, 0.0, tok::SUNKEN);
                    }
                    theme::swatch(ui, Rect::from_min_size(Pos2::new(r.min.x + 8.0, r.min.y + 7.0), Vec2::splat(20.0)), color32(f.color));
                    let n = theme::truncated(ui, &f.name, Type::Body, r.width() - 110.0);
                    theme::text_at(
                        ui,
                        Pos2::new(r.min.x + 38.0, r.center().y),
                        Align2::LEFT_CENTER,
                        &n,
                        Type::Body,
                        if sel || marked { tok::INK_STRONG } else { tok::INK },
                    );
                    theme::text_at(
                        ui,
                        Pos2::new(r.max.x - 4.0, r.center().y),
                        Align2::RIGHT_CENTER,
                        &format!("TD {:.2}", f.td_mm),
                        Type::Hud,
                        tok::FAINT,
                    );
                    if resp.clicked() {
                        let (cmd, shift) = ui.ctx().input(|i| (i.modifiers.command, i.modifiers.shift));
                        let (sel, marked) = marked_after_click(self.lib_sel, &self.lib_marked, i, cmd, shift);
                        self.lib_sel = sel;
                        self.lib_marked = marked;
                        if let Some(f) = self.library.filaments.get(sel) {
                            self.lib_hex = f.hex();
                        }
                    }
                    resp.on_hover_cursor(CursorIcon::PointingHand);
                }
                ui.add_space(24.0);
            });
        });
    }

    /// What can be done with the library. It stays in place above the list. True when a filament was added.
    fn library_tools(&mut self, ui: &mut Ui) -> bool {
        ui.set_width(m::LEFT_W - 2.0 * m::MARGIN);
        ui.add_space(18.0);
        if theme::button(ui, "BACK TO THE PRINT", false, true, ui.available_width()).clicked() {
            self.page = Page::Preview;
        }
        ui.add_space(14.0);
        theme::eyebrow(ui, "LIBRARY");
        ui.add_space(12.0);
        let mut added = false;
        ui.horizontal(|ui| {
            if theme::button(ui, "NEW", false, true, 0.0).clicked() {
                self.library.filaments.push(Filament::from_color("New filament", [200, 200, 200]));
                self.lib_sel = self.library.filaments.len() - 1;
                self.lib_hex = "#C8C8C8".into();
                self.lib_marked.clear();
                self.lib_dirty = true;
                added = true;
            }
            if theme::button(ui, "DELETE", false, !self.library.filaments.is_empty(), 0.0).clicked() && !self.library.filaments.is_empty() {
                self.library.filaments.remove(self.lib_sel.min(self.library.filaments.len() - 1));
                self.lib_sel = self.lib_sel.saturating_sub(1);
                self.lib_marked.clear();
                self.lib_dirty = true;
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if theme::button(ui, "IMPORT", false, true, 0.0).clicked() {
                self.import_dialog();
            }
            let n = self.lib_marked.len().max(1);
            let label = if n > 1 { format!("EXPORT {n}") } else { "EXPORT".to_string() };
            if theme::button(ui, &label, false, !self.library.filaments.is_empty(), 0.0).clicked() {
                self.export_library();
            }
        });
        ui.add_space(6.0);
        let hint =
            if self.is_mac { "⌘-click or Shift-click chooses several to export." } else { "Ctrl-click or Shift-click chooses several to export." };
        theme::label(ui, hint, Type::Body, tok::FAINT);
        ui.add_space(8.0);
        added
    }

    pub(super) fn main_library(&mut self, ui: &mut Ui) {
        let full = ui.max_rect().shrink(m::MARGIN);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(full).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut c;
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        theme::eyebrow(ui, "EDITOR");
        ui.add_space(12.0);
        if self.library.filaments.is_empty() {
            theme::label(ui, "The library is empty.", Type::Body, tok::MUTED);
            return;
        }
        let i = self.lib_sel.min(self.library.filaments.len() - 1);
        let col = 420.0f32.min(full.width() * 0.5);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(col);
                let f = &mut self.library.filaments[i];
                theme::hud(ui, "NAME", tok::MUTED);
                if theme::text_input(ui, &mut f.name, col, false).changed() {
                    self.lib_dirty = true;
                }
                theme::hud(ui, "COLOUR", tok::MUTED);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(m::CONTROL_H), Sense::hover());
                    theme::swatch(ui, r, color32(f.color));
                    if theme::text_input(ui, &mut self.lib_hex, 120.0, true).changed()
                        && let Some(c) = optics::parse_hex(&self.lib_hex)
                    {
                        f.color = c;
                        self.lib_dirty = true;
                    }
                    let mut rgb = f.color;
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        f.color = rgb;
                        self.lib_hex = optics::to_hex(rgb);
                        self.lib_dirty = true;
                    }
                });
                theme::param_row(ui, "TD", &format!("{:.2} MM{}", f.td_mm, if f.td_estimated { " · ESTIMATED" } else { "" }), f.td_estimated);
                let est = td_estimate(f.color, f.surface);
                if theme::slider(ui, "lib_td", &mut f.td_mm, td_range(f.surface), est, 0.05).changed() {
                    f.td_estimated = false;
                    self.lib_dirty = true;
                }
                theme::hud(ui, "SURFACE", tok::MUTED);
                let sel = Surface::ALL.iter().position(|s| *s == f.surface);
                let labels: Vec<&str> = Surface::ALL.iter().map(|s| s.label()).collect();
                if let Some(k) = theme::cells(ui, &labels, sel, true) {
                    f.surface = Surface::ALL[k];
                    self.lib_dirty = true;
                }
                let src = f.source.clone().unwrap_or_else(|| "user".into());
                theme::readout(ui, "SOURCE", &src.to_uppercase(), tok::INK);
                theme::label(ui, "TD: the thickness at which 5% of the light still gets through.", Type::Body, tok::FAINT);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let can = self.lib_dirty && self.library_path.is_some();
                    if theme::button(ui, "SAVE LIBRARY", true, can, 0.0).clicked() {
                        let _ = self.save_library(); // the footer says how it went
                    }
                    if self.lib_dirty {
                        theme::hud(ui, "UNSAVED CHANGES", tok::WARN);
                    }
                });
            });
            ui.add_space(32.0);
            ui.vertical(|ui| {
                theme::hud(ui, "LAYER WEDGE", tok::MUTED);
                let f = self.library.filaments[i].clone();
                // Twelve layers have to fit beside the editor, in the smallest window too.
                let cell = (ui.available_width() / 12.0).floor().min(30.0);
                for (label, under) in [("OVER BLACK", [0.0f32; 3]), ("OVER WHITE", [1.0f32; 3])] {
                    theme::hud(ui, label, tok::FAINT);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(cell * 12.0, cell), Sense::hover());
                    for k in 0..12 {
                        let t = (k + 1) as f32 * 0.2;
                        let c = optics::column_color(&[(&f, t)], under);
                        let s = optics::linear_to_srgb8(c);
                        let rr = Rect::from_min_size(Pos2::new(r.min.x + k as f32 * cell, r.min.y), Vec2::splat(cell));
                        ui.painter().rect_filled(rr, 0.0, color32(s));
                    }
                    ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, tok::LINE_STRONG), StrokeKind::Inside);
                }
                let (r, _) = ui.allocate_exact_size(Vec2::new(cell * 12.0, 14.0), Sense::hover());
                for k in [0usize, 4, 8, 11] {
                    theme::text_at(
                        ui,
                        Pos2::new(r.min.x + (k as f32 + 0.5) * cell, r.center().y),
                        Align2::CENTER_CENTER,
                        &format!("{}", k + 1),
                        Type::Hud,
                        tok::FAINT,
                    );
                }
                let note = egui::RichText::new("Layers of 0.20 mm, computed with the optics model.").font(Type::Body.font()).color(tok::FAINT);
                ui.add(egui::Label::new(note).wrap());
            });
        });
    }
}
