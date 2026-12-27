//! The header, the footer and the edges of the window.

use egui::{Align2, CursorIcon, Pos2, Rect, Sense, Ui, Vec2, ViewportCommand};
use layerlens_voxel::Resolution;
use std::collections::BTreeSet;

use super::{App, Doc, Page, StatusKind, fmt_count, fmt_mb};
use crate::theme::{self, Icon, Type, m, tok};
use crate::tour::Spot;

impl App {
    /// What the header says about the print.
    pub(super) fn summary(&self, doc: &Doc) -> String {
        if let Some(plan) = doc.assembly.as_ref().filter(|_| self.assembly.shown) {
            let plates = plan.parts.iter().map(|p| p.plate).collect::<BTreeSet<_>>().len();
            return format!("{} PARTS · {plates} PLATE{}", plan.parts.len(), if plates == 1 { "" } else { "S" });
        }
        let p = &doc.paths;
        let used = p.tools.iter().filter(|t| t.used).count().max(1);
        format!("{} · {} TOOL{} · {} LAYERS", p.report.flavour.label(), used, if used == 1 { "" } else { "S" }, p.layers.len())
    }

    /// The pages in the order of the work, and the printer apart from them.
    fn page_cells(&mut self, ui: &mut Ui) {
        let pages = [Page::Preview, Page::Check, Page::Improve, Page::Photo];
        let sel = pages.iter().position(|p| *p == self.page);
        let start = ui.cursor().min;
        if let Some(i) = theme::cells(ui, &["PREVIEW", "CHECK", "IMPROVE", "PHOTO"], sel, false) {
            self.page = pages[i];
        }
        self.mark(ui, Spot::Steps, Rect::from_two_pos(start, ui.min_rect().max));
        ui.add_space(4.0);
        let start = ui.cursor().min;
        if theme::cells(ui, &["MY PRINTER"], (self.page == Page::Printer).then_some(0), false).is_some() {
            self.page = Page::Printer;
        }
        self.mark(ui, Spot::Printer, Rect::from_two_pos(start, ui.min_rect().max));
    }

    /// OPEN, the help and the settings; while a picture is saved, a way to stop it. From right to left.
    fn header_buttons(&mut self, ui: &mut Ui) {
        let r = theme::icon_button(ui, Icon::Settings, "Settings (Ctrl+,)");
        self.mark(ui, Spot::Settings, r.rect);
        if r.clicked() {
            self.settings_open = true;
        }
        let r = theme::icon_button(ui, Icon::Help, "Show the tutorial of this page (F1)");
        self.mark(ui, Spot::Help, r.rect);
        if r.clicked() {
            self.ask_help = true;
        }
        let r = theme::button(ui, "OPEN", false, !self.dialogs.is_open(), 0.0).on_hover_text("Open a sliced file (Ctrl+O)");
        if self.doc.is_some() {
            self.mark(ui, Spot::Open, r.rect);
        }
        if r.clicked() {
            self.open_dialog();
        }
        if let Some((f, _)) = self.export_progress() {
            let text = format!("STOP · {:.0} %", f * 100.0);
            if theme::button(ui, &text, false, true, 110.0).on_hover_text("Stop rendering the picture; nothing is saved (Esc)").clicked() {
                self.cancel_export();
            }
        }
    }

    pub(super) fn header(&mut self, ui: &mut Ui, maximized: bool) {
        let rect = ui.max_rect();
        // Empty header space drags the window; double-click maximises.
        let bg = ui.interact(rect, ui.scope_id().with("titlebar"), Sense::click_and_drag());
        if !self.headless {
            if bg.drag_started() {
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if bg.double_clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
        }
        let cy = rect.center().y;
        let mut x = rect.min.x + if self.is_mac { m::MAC_TRAFFIC } else { m::MARGIN };
        // Wordmark.
        let mut j = theme::job("Layer", Type::Display(22), tok::INK_STRONG);
        theme::append(&mut j, "Lens", Type::Display(22), tok::ACCENT_INK);
        for s in &mut j.sections {
            s.format.extra_letter_spacing = -0.03 * 22.0;
        }
        let g = ui.painter().layout_job(j);
        let gs = g.size();
        ui.painter().galley(Pos2::new(x, cy - gs.y * 0.5), g, tok::INK);
        x += gs.x + 20.0;
        theme::vrule(ui, x, rect.min.y, rect.max.y);
        x += 20.0;
        let line = |x0: f32, x1: f32| Rect::from_min_max(Pos2::new(x0, cy - m::CONTROL_H * 0.5), Pos2::new(x1, cy + m::CONTROL_H * 0.5));
        let center = egui::Align::Center;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(line(x, rect.max.x)).layout(egui::Layout::left_to_right(center)));
        self.page_cells(&mut child);
        x = child.min_rect().max.x + 20.0;
        // Right side: buttons, window controls.
        let mut right = rect.max.x - m::MARGIN;
        if !self.is_mac && !self.headless {
            right = rect.max.x - 3.0 * 46.0;
            self.window_buttons(ui, Rect::from_min_max(Pos2::new(right, rect.min.y), rect.max), maximized);
            right -= 8.0;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(line(x, right)).layout(egui::Layout::right_to_left(center)));
        self.header_buttons(&mut child);
        let end = child.min_rect().min.x - 20.0;
        // File name and metadata, where there is room.
        let Some(doc) = self.doc.as_ref().filter(|_| end - x > 80.0) else { return };
        theme::vrule(ui, x, rect.min.y, rect.max.y);
        x += 20.0;
        let name = theme::truncated(ui, &doc.name, Type::Hud, end - x);
        let r = theme::text_at(ui, Pos2::new(x, cy), Align2::LEFT_CENTER, &name, Type::Hud, tok::INK);
        if end - r.max.x > 96.0 {
            let meta = theme::truncated(ui, &self.summary(doc), Type::Hud, end - r.max.x - 16.0);
            theme::text_at(ui, Pos2::new(r.max.x + 16.0, cy), Align2::LEFT_CENTER, &meta, Type::Hud, tok::FAINT);
        }
    }

    pub(super) fn window_buttons(&mut self, ui: &mut Ui, rect: Rect, maximized: bool) {
        for (i, icon) in [Icon::Minimize, Icon::Maximize, Icon::Close].into_iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(rect.min.x + i as f32 * 46.0, rect.min.y), Vec2::new(46.0, rect.height()));
            let resp = ui.interact(r, ui.scope_id().with(("winbtn", i)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, 0.0, if icon == Icon::Close { tok::CLOSE_HOVER } else { tok::SUNKEN });
            }
            theme::draw_icon(ui, r, icon, if resp.hovered() { tok::INK_STRONG } else { tok::MUTED });
            if resp.clicked() {
                let cmd = match icon {
                    Icon::Minimize => ViewportCommand::Minimized(true),
                    Icon::Maximize => ViewportCommand::Maximized(!maximized),
                    _ => ViewportCommand::Close,
                };
                ui.ctx().send_viewport_cmd(cmd);
            }
        }
    }

    pub(super) fn resize_band(&mut self, ui: &mut Ui, screen: Rect) {
        use egui::viewport::ResizeDirection as D;
        let b = 5.0;
        let zones = [
            (Rect::from_min_max(screen.min, Pos2::new(screen.max.x, screen.min.y + b)), D::North, CursorIcon::ResizeVertical),
            (Rect::from_min_max(Pos2::new(screen.min.x, screen.max.y - b), screen.max), D::South, CursorIcon::ResizeVertical),
            (Rect::from_min_max(screen.min, Pos2::new(screen.min.x + b, screen.max.y)), D::West, CursorIcon::ResizeHorizontal),
            (Rect::from_min_max(Pos2::new(screen.max.x - b, screen.min.y), screen.max), D::East, CursorIcon::ResizeHorizontal),
        ];
        for (i, (r, dir, cursor)) in zones.into_iter().enumerate() {
            let resp = ui.interact(r, egui::Id::unique(("resize", i)), Sense::drag());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(cursor);
            }
            if resp.drag_started() {
                ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(dir));
            }
        }
    }

    pub(super) fn footer(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let cy = rect.center().y;
        let (kind, text, detail) = self.status.clone();
        let color = match kind {
            StatusKind::Ready => tok::GOOD,
            StatusKind::Work => tok::ACCENT_INK,
            StatusKind::Error => tok::BAD,
        };
        let x = rect.min.x + m::MARGIN;
        let r = theme::text_at(ui, Pos2::new(x, cy), Align2::LEFT_CENTER, &text, Type::Hud, color);
        if !detail.is_empty() {
            let resp = ui.interact(r.expand(4.0), ui.scope_id().with("status"), Sense::hover());
            resp.on_hover_ui(|ui| {
                ui.set_max_width(420.0);
                theme::label(ui, &detail, Type::Body, tok::INK);
            });
        }
        if !self.advanced() {
            theme::text_at(ui, Pos2::new(rect.max.x - m::MARGIN, cy), Align2::RIGHT_CENTER, "SIMPLE MODE", Type::Hud, tok::FAINT);
            return;
        }
        let stats = self.stats();
        if !stats.is_empty() {
            let s = format!("·  {}", stats.join("  ·  "));
            let s = theme::truncated(ui, &s, Type::Hud, rect.max.x - m::MARGIN - r.max.x - 12.0);
            theme::text_at(ui, Pos2::new(r.max.x + 12.0, cy), Align2::LEFT_CENTER, &s, Type::Hud, tok::FAINT);
        }
    }

    /// The numbers of the open print.
    pub(super) fn stats(&self) -> Vec<String> {
        let mut stats = Vec::new();
        if self.assembly.shown {
            stats.push(format!("{} SPP", self.samples_shown()));
        } else if let Some(doc) = &self.doc {
            let v = &doc.volume;
            stats.push(format!("{} LAYERS", doc.paths.layers.len()));
            stats.push(format!("{} SEGMENTS", fmt_count(doc.paths.segment_count() as u64)));
            stats.push(format!("{} VOXELS", fmt_count(v.stats.occupied + v.stats.core_voxels)));
            stats.push(fmt_mb(v.stats.bytes));
            stats.push(format!(
                "{} {:.2} MM",
                match v.resolution {
                    Resolution::Custom(_) => "CUSTOM".to_string(),
                    r => r.label(),
                },
                v.r
            ));
            stats.push(format!("{} SPP", self.samples_shown()));
        }
        stats
    }

    pub(super) fn samples_shown(&self) -> u32 {
        self.sv.viewport().map(|_| self.sv.max_samples).unwrap_or(self.preview_samples())
    }

    /// The viewport's sample limit.
    pub(super) fn preview_samples(&self) -> u32 {
        self.prefs.prefs.preview_samples.clamp(16, 1024)
    }
}
