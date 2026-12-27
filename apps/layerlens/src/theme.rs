//! Design language: colour tokens, type, metrics and the hand-drawn components.
//! Widgets read tokens; nothing hard-codes a colour.

use egui::text::LayoutJob;
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Pos2, Rect, Response, Sense, Shadow, Stroke, StrokeKind, TextFormat, Ui, Vec2,
};

/// Colour tokens.
pub mod tok {
    use egui::Color32;

    const fn pm(c: u16, a: u8) -> u8 {
        ((c * a as u16 + 127) / 255) as u8
    }
    /// #F2F1EE at alpha `a` (unmultiplied), premultiplied for egui.
    const fn ink_a(a: u8) -> Color32 {
        Color32::from_rgba_premultiplied(pm(0xF2, a), pm(0xF1, a), pm(0xEE, a), a)
    }
    pub const BG: Color32 = Color32::from_rgb(0x12, 0x13, 0x16);
    pub const SUNKEN: Color32 = Color32::from_rgb(0x06, 0x06, 0x07);
    pub const INK: Color32 = Color32::from_rgb(0xF2, 0xF1, 0xEE);
    pub const INK_STRONG: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    pub const MUTED: Color32 = ink_a(153);
    pub const FAINT: Color32 = ink_a(128);
    pub const LINE: Color32 = ink_a(38);
    pub const LINE_STRONG: Color32 = ink_a(102);
    pub const ACCENT: Color32 = Color32::from_rgb(0x8B, 0x5C, 0xF6);
    pub const ACCENT_INK: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);
    pub const INVERT_BG: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    pub const INVERT_FG: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0C);
    pub const GOOD: Color32 = Color32::from_rgb(0x3F, 0xD6, 0xB8);
    pub const WARN: Color32 = Color32::from_rgb(0xFF, 0xC1, 0x4D);
    pub const BAD: Color32 = Color32::from_rgb(0xFF, 0x62, 0x59);
    pub const CLOSE_HOVER: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);
    pub const OVERLAY: Color32 = Color32::from_gray(200);
}

/// Metrics.
pub mod m {
    pub const CONTROL_H: f32 = 34.0;
    pub const HEADER_H: f32 = 56.0;
    pub const FOOTER_H: f32 = 32.0;
    pub const LEFT_W: f32 = 356.0;
    pub const MARGIN: f32 = 20.0;
    pub const BUTTON_PAD: f32 = 16.0;
    pub const CELL_PAD: f32 = 12.0;
    pub const MAC_TRAFFIC: f32 = 84.0;
}

/// Font roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    /// Archivo 620, width 118%.
    Display(u8),
    /// Inter 400, 14 px.
    Body,
    /// Inter 500, 13.5 px.
    #[allow(dead_code)]
    Medium,
    /// Geist Mono 500, 12 px, upper case, +0.08 em.
    Hud,
    /// Geist Mono 700, 12 px, upper case, +0.08 em.
    Label,
    /// Geist Mono 400, 13 px.
    Mono,
}

impl Type {
    pub fn font(self) -> FontId {
        match self {
            Type::Display(s) => FontId::new(s as f32, FontFamily::Name("display".into())),
            Type::Body => FontId::new(14.0, FontFamily::Proportional),
            Type::Medium => FontId::new(13.5, FontFamily::Name("medium".into())),
            Type::Hud => FontId::new(12.0, FontFamily::Name("hud".into())),
            Type::Label => FontId::new(12.0, FontFamily::Name("label".into())),
            Type::Mono => FontId::new(13.0, FontFamily::Monospace),
        }
    }
    pub fn spacing(self) -> f32 {
        match self {
            Type::Display(s) => -0.02 * s as f32,
            Type::Hud | Type::Label => 0.08 * 12.0,
            _ => 0.0,
        }
    }
    pub fn upper(self) -> bool {
        matches!(self, Type::Hud | Type::Label)
    }
}

/// A layout job for one run of text in a role.
pub fn job(text: &str, ty: Type, color: Color32) -> LayoutJob {
    let mut j = LayoutJob::default();
    append(&mut j, text, ty, color);
    j
}

pub fn append(j: &mut LayoutJob, text: &str, ty: Type, color: Color32) {
    let t = if ty.upper() { text.to_uppercase() } else { text.to_string() };
    j.append(&t, 0.0, TextFormat { font_id: ty.font(), color, extra_letter_spacing: ty.spacing(), ..Default::default() });
}

/// Paints text at an anchor; returns its rect.
pub fn text_at(ui: &Ui, pos: Pos2, align: Align2, text: &str, ty: Type, color: Color32) -> Rect {
    let g = ui.painter().layout_job(job(text, ty, color));
    let r = align.anchor_size(pos, g.size());
    ui.painter().galley(r.min, g, color);
    r
}

pub fn text_size(ui: &Ui, text: &str, ty: Type) -> Vec2 {
    ui.painter().layout_job(job(text, ty, tok::INK)).size()
}

/// Lays out text and truncates with "…" to fit `width`.
pub fn truncated(ui: &Ui, text: &str, ty: Type, width: f32) -> String {
    if text_size(ui, text, ty).x <= width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let s: String = chars[..mid].iter().collect::<String>() + "…";
        if text_size(ui, &s, ty).x <= width { lo = mid } else { hi = mid - 1 }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

/// Installs fonts and the visual style.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_string(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
    };
    add("archivo", include_bytes!("../../../assets/fonts/static/Archivo-Display.ttf"));
    add("inter", include_bytes!("../../../assets/fonts/static/Inter-400.ttf"));
    add("inter-500", include_bytes!("../../../assets/fonts/static/Inter-500.ttf"));
    add("inter-600", include_bytes!("../../../assets/fonts/static/Inter-600.ttf"));
    add("geist", include_bytes!("../../../assets/fonts/static/GeistMono-400.ttf"));
    add("geist-500", include_bytes!("../../../assets/fonts/static/GeistMono-500.ttf"));
    add("geist-700", include_bytes!("../../../assets/fonts/static/GeistMono-700.ttf"));
    let fallback: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fam = |first: &str| {
        let mut v = vec![first.to_string()];
        v.extend(fallback.iter().cloned());
        v
    };
    fonts.families.insert(FontFamily::Proportional, fam("inter"));
    fonts.families.insert(FontFamily::Monospace, fam("geist"));
    for (name, first) in [("display", "archivo"), ("medium", "inter-500"), ("semibold", "inter-600"), ("hud", "geist-500"), ("label", "geist-700")] {
        fonts.families.insert(FontFamily::Name(name.into()), fam(first));
    }
    ctx.set_fonts(fonts);

    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(m::BUTTON_PAD, 8.0);
        s.spacing.interact_size = Vec2::new(40.0, m::CONTROL_H);
        s.spacing.window_margin = egui::Margin::same(4);
        s.spacing.menu_margin = egui::Margin::same(4);
        s.interaction.tooltip_delay = 0.25;
        s.text_styles.insert(egui::TextStyle::Body, Type::Body.font());
        s.text_styles.insert(egui::TextStyle::Button, Type::Label.font());
        s.text_styles.insert(egui::TextStyle::Monospace, Type::Mono.font());
        s.text_styles.insert(egui::TextStyle::Small, Type::Hud.font());
        s.text_styles.insert(egui::TextStyle::Heading, Type::Display(22).font());
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = tok::BG;
        v.window_fill = tok::BG;
        v.faint_bg_color = tok::BG;
        v.extreme_bg_color = tok::SUNKEN;
        v.code_bg_color = tok::SUNKEN;
        v.override_text_color = Some(tok::INK);
        v.hyperlink_color = tok::ACCENT_INK;
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.window_stroke = Stroke::new(1.0, tok::LINE_STRONG);
        let shadow = Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(140) };
        v.window_shadow = shadow;
        v.popup_shadow = shadow;
        v.selection.bg_fill = tok::ACCENT;
        v.selection.stroke = Stroke::new(1.0, tok::INK_STRONG);
        v.text_cursor.stroke = Stroke::new(1.5, tok::ACCENT_INK);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::ZERO;
            w.bg_stroke = Stroke::new(1.0, tok::LINE_STRONG);
            w.weak_bg_fill = tok::SUNKEN;
            w.bg_fill = tok::SUNKEN;
            w.fg_stroke = Stroke::new(1.0, tok::INK);
            w.expansion = 0.0;
        }
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, tok::INK_STRONG);
        v.widgets.active.bg_stroke = Stroke::new(1.0, tok::ACCENT);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, tok::LINE);
    });
}

/// Contrast ratio of two opaque colours (WCAG).
#[cfg(test)]
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let f = |x: u8| {
            let v = x as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Blends a (premultiplied) colour over an opaque background.
#[cfg(test)]
pub fn over(fg: Color32, bg: Color32) -> Color32 {
    let a = fg.a() as f32 / 255.0;
    let c = |f: u8, b: u8| (f as f32 + b as f32 * (1.0 - a)).round().min(255.0) as u8;
    Color32::from_rgb(c(fg.r(), bg.r()), c(fg.g(), bg.g()), c(fg.b(), bg.b()))
}

fn dim(c: Color32, enabled: bool) -> Color32 {
    if enabled { c } else { c.gamma_multiply(0.5) }
}

/// A hairline rule (vertical).
pub fn vrule(ui: &Ui, x: f32, y0: f32, y1: f32) {
    ui.painter().line_segment([Pos2::new(x.round() + 0.5, y0), Pos2::new(x.round() + 0.5, y1)], Stroke::new(1.0, tok::LINE));
}

/// A hairline rule (horizontal).
pub fn hrule(ui: &Ui, y: f32, x0: f32, x1: f32) {
    ui.painter().line_segment([Pos2::new(x0, y.round() + 0.5), Pos2::new(x1, y.round() + 0.5)], Stroke::new(1.0, tok::LINE));
}

/// The name of a section.
pub fn eyebrow(ui: &mut Ui, name: &str) -> Response {
    hud(ui, name, tok::ACCENT_INK)
}

/// A paragraph that wraps.
pub fn text(ui: &mut Ui, text: &str, color: Color32) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(text).font(Type::Body.font()).color(color)).wrap())
}

/// A quiet button: only its text.
pub fn text_button(ui: &mut Ui, text: &str) -> Response {
    let size = text_size(ui, text, Type::Hud);
    let (rect, resp) = ui.allocate_exact_size(size + Vec2::new(0.0, 12.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    let hot = resp.hovered() || resp.has_focus();
    let r = text_at(ui, rect.left_center(), Align2::LEFT_CENTER, text, Type::Hud, if hot { tok::INK_STRONG } else { tok::MUTED });
    if hot {
        ui.painter().hline(r.x_range(), r.max.y + 1.0, Stroke::new(1.0, tok::MUTED));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A box that leads to the next step of the work: a title, a line of text and an arrow.
pub fn next(ui: &mut Ui, title: &str, text: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let hot = resp.hovered() || resp.has_focus();
    let p = ui.painter();
    p.rect_filled(rect, 0.0, tok::SUNKEN);
    p.rect_stroke(rect, 0.0, Stroke::new(1.0, if hot { tok::ACCENT } else { tok::LINE }), StrokeKind::Inside);
    p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), 0.0, tok::ACCENT);
    let c = Pos2::new(rect.max.x - 18.0, rect.center().y);
    let s = Stroke::new(1.5, if hot { tok::INK_STRONG } else { tok::ACCENT_INK });
    p.line_segment([c - Vec2::new(8.0, 0.0), c + Vec2::new(4.0, 0.0)], s);
    p.line_segment([c + Vec2::new(4.0, 0.0), c + Vec2::new(-1.0, -5.0)], s);
    p.line_segment([c + Vec2::new(4.0, 0.0), c + Vec2::new(-1.0, 5.0)], s);
    let width = rect.width() - 60.0;
    let title = truncated(ui, title, Type::Display(15), width);
    text_at(ui, rect.min + Vec2::new(16.0, 10.0), Align2::LEFT_TOP, &title, Type::Display(15), tok::INK_STRONG);
    let text = truncated(ui, text, Type::Body, width);
    text_at(ui, rect.min + Vec2::new(16.0, 32.0), Align2::LEFT_TOP, &text, Type::Body, tok::MUTED);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A box to choose: a title and a text that wraps. `selected` has an accent border.
pub fn card(ui: &mut Ui, size: Vec2, title: &str, text: &str, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, title));
    let hot = resp.hovered() || resp.has_focus();
    ui.painter().rect_filled(rect, 0.0, tok::SUNKEN);
    let line = match (selected, hot) {
        (true, _) => Stroke::new(2.0, tok::ACCENT),
        (_, true) => Stroke::new(1.0, tok::INK),
        _ => Stroke::new(1.0, tok::LINE_STRONG),
    };
    ui.painter().rect_stroke(rect, 0.0, line, StrokeKind::Inside);
    let inner = rect.shrink(16.0);
    let head = text_at(ui, inner.min, Align2::LEFT_TOP, title, Type::Display(17), tok::INK_STRONG);
    let mut j = job(text, Type::Body, tok::MUTED);
    j.wrap.max_width = inner.width();
    let g = ui.painter().layout_job(j);
    ui.painter().galley(Pos2::new(inner.min.x, head.max.y + 8.0), g, tok::MUTED);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// The steps of the work, like [`cells`] with a number before each name. Returns the clicked index.
pub fn steps(ui: &mut Ui, names: &[&str], selected: Option<usize>) -> Option<usize> {
    let numbered: Vec<String> = names.iter().enumerate().map(|(i, n)| format!("{} {n}", i + 1)).collect();
    let refs: Vec<&str> = numbered.iter().map(String::as_str).collect();
    cells(ui, &refs, selected, false)
}

/// A HUD label.
pub fn hud(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let g = ui.painter().layout_job(job(text, Type::Hud, color));
    let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().galley(rect.min, g, color);
    resp
}

/// Plain text in a role.
pub fn label(ui: &mut Ui, text: &str, ty: Type, color: Color32) -> Response {
    let g = ui.painter().layout_job(job(text, ty, color));
    let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().galley(rect.min, g, color);
    resp
}

/// Primary or secondary button, 34 px tall, square.
pub fn button(ui: &mut Ui, text: &str, primary: bool, enabled: bool, min_width: f32) -> Response {
    let ts = text_size(ui, text, Type::Label);
    let size = Vec2::new((ts.x + 2.0 * m::BUTTON_PAD).max(min_width), m::CONTROL_H);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let hot = enabled && (resp.hovered() || resp.has_focus());
    let p = ui.painter();
    let (fill, fg, stroke) = if primary {
        (if hot { tok::INVERT_BG.gamma_multiply(0.8) } else { tok::INVERT_BG }, tok::INVERT_FG, None)
    } else if hot {
        (tok::INVERT_BG, tok::INVERT_FG, None)
    } else {
        (tok::BG, tok::INK, Some(tok::LINE_STRONG))
    };
    p.rect_filled(rect, 0.0, dim(fill, enabled));
    if let Some(s) = stroke {
        p.rect_stroke(rect, 0.0, Stroke::new(1.0, dim(s, enabled)), StrokeKind::Inside);
    }
    text_at(ui, rect.center(), Align2::CENTER_CENTER, text, Type::Label, dim(fg, enabled));
    if enabled {
        resp.clone().on_hover_cursor(CursorIcon::PointingHand);
    }
    resp
}

/// Segmented choice. `fill` stretches the cells over the available width. Returns the clicked index.
pub fn cells(ui: &mut Ui, options: &[&str], selected: Option<usize>, fill: bool) -> Option<usize> {
    let widths: Vec<f32> = options.iter().map(|o| text_size(ui, o, Type::Hud).x + 2.0 * m::CELL_PAD).collect();
    let natural: f32 = widths.iter().sum();
    let total = if fill { ui.available_width().max(natural) } else { natural };
    let (rect, row) = ui.allocate_exact_size(Vec2::new(total, m::CONTROL_H), Sense::hover());
    let extra = (total - natural) / options.len().max(1) as f32;
    let mut x = rect.min.x;
    let mut clicked = None;
    for (i, o) in options.iter().enumerate() {
        let w = widths[i] + extra;
        let r = Rect::from_min_size(Pos2::new(x, rect.min.y), Vec2::new(w, m::CONTROL_H));
        // From the row's own id: two rows with the same labels in one panel must not share their clicks.
        let id = row.id.with(i);
        let resp = ui.interact(r, id, Sense::click());
        let sel = selected == Some(i);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sel, o));
        let (fill_c, fg) = if sel {
            (tok::INVERT_BG, tok::INVERT_FG)
        } else if resp.hovered() {
            (tok::SUNKEN, tok::INK_STRONG)
        } else {
            (Color32::TRANSPARENT, tok::MUTED)
        };
        ui.painter().rect_filled(r, 0.0, fill_c);
        text_at(ui, r.center(), Align2::CENTER_CENTER, o, Type::Hud, fg);
        if i > 0 {
            ui.painter().line_segment(
                [Pos2::new(r.min.x.round() + 0.5, r.min.y), Pos2::new(r.min.x.round() + 0.5, r.max.y)],
                Stroke::new(1.0, tok::LINE_STRONG),
            );
        }
        if resp.clicked() {
            clicked = Some(i);
        }
        resp.on_hover_cursor(CursorIcon::PointingHand);
        x += w;
    }
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, tok::LINE_STRONG), StrokeKind::Inside);
    clicked
}

/// A slider: hairline track, accent fill, rectangular handle, default tick; double-click resets, arrows step.
pub fn slider(ui: &mut Ui, id_salt: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, default: f32, step: f32) -> Response {
    let w = ui.available_width();
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, m::CONTROL_H), Sense::click_and_drag());
    let id = ui.scope_id().with(id_salt);
    let (lo, hi) = (*range.start(), *range.end());
    let track = rect.shrink2(Vec2::new(6.0, 0.0));
    let to_x = |v: f32| track.min.x + (v - lo) / (hi - lo).max(1e-6) * track.width();
    let old = *value;
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        let t = ((p.x - track.min.x) / track.width()).clamp(0.0, 1.0);
        *value = lo + t * (hi - lo);
        if step > 0.0 {
            *value = (*value / step).round() * step;
        }
        resp.request_focus();
    }
    if resp.double_clicked() {
        *value = default;
    }
    if resp.has_focus() {
        let (l, r) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp),
            )
        });
        let st = if step > 0.0 { step } else { (hi - lo) / 100.0 };
        if l {
            *value -= st;
        }
        if r {
            *value += st;
        }
    }
    *value = value.clamp(lo, hi);
    if *value != old {
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::slider(true, f64::from(*value), id_salt));
    let _ = id;
    let p = ui.painter();
    let cy = rect.center().y;
    p.line_segment([Pos2::new(track.min.x, cy), Pos2::new(track.max.x, cy)], Stroke::new(2.0, tok::LINE_STRONG));
    let hx = to_x(*value);
    p.line_segment([Pos2::new(track.min.x, cy), Pos2::new(hx, cy)], Stroke::new(2.0, tok::ACCENT));
    let dx = to_x(default.clamp(lo, hi));
    p.line_segment([Pos2::new(dx.round() + 0.5, cy - 6.0), Pos2::new(dx.round() + 0.5, cy + 6.0)], Stroke::new(1.0, tok::FAINT));
    let hot = resp.hovered() || resp.dragged() || resp.has_focus();
    p.rect_filled(Rect::from_center_size(Pos2::new(hx, cy), Vec2::new(10.0, 18.0)), 0.0, if hot { tok::INK_STRONG } else { tok::INVERT_BG });
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Label left (muted), value right (accent when it differs from the default).
pub fn param_row(ui: &mut Ui, label: &str, value: &str, differs: bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{label} {value}")));
    text_at(ui, rect.left_center(), Align2::LEFT_CENTER, label, Type::Hud, tok::MUTED);
    text_at(ui, rect.right_center(), Align2::RIGHT_CENTER, value, Type::Mono, if differs { tok::ACCENT_INK } else { tok::INK });
}

/// Label left (faint), value right, one line.
pub fn readout(ui: &mut Ui, label: &str, value: &str, value_color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    text_at(ui, rect.left_center(), Align2::LEFT_CENTER, label, Type::Hud, tok::FAINT);
    let vw = rect.width() - text_size(ui, label, Type::Hud).x - 12.0;
    let v = truncated(ui, value, Type::Hud, vw.max(20.0));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{label} {value}")));
    text_at(ui, rect.right_center(), Align2::RIGHT_CENTER, &v, Type::Hud, value_color);
    resp
}

/// "ADVANCED +/−", with a 3 px accent dot when closed and tuned.
pub fn advanced_switch(ui: &mut Ui, rect_right: Pos2, open: &mut bool, tuned: bool) {
    let text = if *open { "ADVANCED −" } else { "ADVANCED +" };
    let size = text_size(ui, text, Type::Hud);
    let r = Rect::from_min_size(Pos2::new(rect_right.x - size.x, rect_right.y - size.y * 0.5), size);
    let resp = ui.interact(r.expand(4.0), ui.scope_id().with(("adv", rect_right.y as i32)), Sense::click());
    let c = if resp.hovered() || *open { tok::INK_STRONG } else { tok::FAINT };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *open, text));
    text_at(ui, r.min, Align2::LEFT_TOP, text, Type::Hud, c);
    if !*open && tuned {
        ui.painter().rect_filled(Rect::from_center_size(Pos2::new(r.min.x - 8.0, r.center().y), Vec2::splat(3.0)), 0.0, tok::ACCENT);
    }
    if resp.clicked() {
        *open = !*open;
    }
    resp.on_hover_cursor(CursorIcon::PointingHand);
}

/// A popup that says something and waits until it is read. True when it is closed.
pub fn notice(ctx: &egui::Context, title: &str, text: &str) -> bool {
    let frame = egui::Frame::NONE.fill(tok::BG).stroke(Stroke::new(1.0, tok::LINE_STRONG)).inner_margin(egui::Margin::same(m::MARGIN as i8));
    let mut read = false;
    let resp = egui::Modal::new(egui::Id::unique("notice")).frame(frame).show(ctx, |ui| {
        ui.set_width(480.0 - 2.0 * m::MARGIN);
        label(ui, title, Type::Label, tok::BAD);
        ui.add_space(8.0);
        ui.add(egui::Label::new(egui::RichText::new(text).font(Type::Body.font()).color(tok::INK)).wrap());
        ui.add_space(14.0);
        read = button(ui, "OK", true, true, 0.0).clicked();
    });
    read || resp.should_close()
}

/// Line icons drawn in code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Icon {
    Fit,
    Rotate,
    Eye,
    Layers,
    Flip,
    Minimize,
    Maximize,
    Close,
    Settings,
    Help,
    Camera,
}

pub fn draw_icon(ui: &Ui, rect: Rect, icon: Icon, color: Color32) {
    let p = ui.painter();
    let s = Stroke::new(1.25, color);
    let c = rect.center();
    let h = 6.0;
    match icon {
        Icon::Fit => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = c + Vec2::new(sx * h, sy * h);
                p.line_segment([corner, corner - Vec2::new(sx * 3.5, 0.0)], s);
                p.line_segment([corner, corner - Vec2::new(0.0, sy * 3.5)], s);
            }
        }
        Icon::Rotate => {
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = 0.6 + i as f32 / 20.0 * 4.8;
                    c + Vec2::new(a.cos(), a.sin()) * h
                })
                .collect();
            p.add(egui::Shape::line(pts.clone(), s));
            let e = *pts.last().unwrap_or(&c);
            p.line_segment([e, e + Vec2::new(-3.0, -1.0)], s);
            p.line_segment([e, e + Vec2::new(0.5, -3.0)], s);
        }
        Icon::Eye => {
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.0 * std::f32::consts::TAU;
                    c + Vec2::new(t.cos() * 7.0, t.sin() * 3.5)
                })
                .collect();
            p.add(egui::Shape::line(pts, s));
            p.circle_stroke(c, 2.0, s);
        }
        Icon::Layers => {
            for k in 0..3 {
                let y = c.y - 4.0 + k as f32 * 4.0;
                p.line_segment([Pos2::new(c.x - h, y), Pos2::new(c.x + h, y)], s);
            }
        }
        Icon::Flip => {
            p.line_segment([Pos2::new(c.x, c.y - h), Pos2::new(c.x, c.y + h)], s);
            p.line_segment([Pos2::new(c.x - 2.0, c.y), Pos2::new(c.x - h, c.y - 4.0)], s);
            p.line_segment([Pos2::new(c.x - 2.0, c.y), Pos2::new(c.x - h, c.y + 4.0)], s);
            p.line_segment([Pos2::new(c.x + 2.0, c.y), Pos2::new(c.x + h, c.y - 4.0)], s);
            p.line_segment([Pos2::new(c.x + 2.0, c.y), Pos2::new(c.x + h, c.y + 4.0)], s);
        }
        Icon::Minimize => {
            p.line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x + 5.0, c.y)], Stroke::new(1.0, color));
        }
        Icon::Maximize => {
            p.rect_stroke(Rect::from_center_size(c, Vec2::splat(10.0)), 0.0, Stroke::new(1.0, color), StrokeKind::Inside);
        }
        Icon::Settings => {
            p.circle_stroke(c, 4.6, s);
            p.circle_stroke(c, 1.6, s);
            for k in 0..8 {
                let d = Vec2::angled(k as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([c + d * 4.6, c + d * 7.4], Stroke::new(2.4, color));
            }
        }
        Icon::Help => {
            text_at(ui, c, Align2::CENTER_CENTER, "?", Type::Display(16), color);
        }
        Icon::Camera => {
            p.rect_stroke(Rect::from_center_size(c + Vec2::new(0.0, 1.0), Vec2::new(15.0, 10.0)), 0.0, s, StrokeKind::Inside);
            p.circle_stroke(c + Vec2::new(0.0, 1.0), 2.6, s);
            p.line_segment([c + Vec2::new(-3.0, -5.5), c + Vec2::new(3.0, -5.5)], s);
        }
        Icon::Close => {
            p.line_segment([c + Vec2::new(-5.0, -5.0), c + Vec2::new(5.0, 5.0)], Stroke::new(1.0, color));
            p.line_segment([c + Vec2::new(5.0, -5.0), c + Vec2::new(-5.0, 5.0)], Stroke::new(1.0, color));
        }
    }
}

/// A 34 × 34 icon button, outlined, inverting on hover.
pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(m::CONTROL_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    let hot = resp.hovered();
    ui.painter().rect_filled(rect, 0.0, if hot { tok::INVERT_BG } else { tok::BG });
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, tok::LINE_STRONG), StrokeKind::Inside);
    draw_icon(ui, rect, icon, if hot { tok::INVERT_FG } else { tok::INK });
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tooltip)
}

/// A filled square with a hairline outline.
pub fn swatch(ui: &Ui, rect: Rect, color: Color32) {
    ui.painter().rect_filled(rect, 0.0, color);
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, tok::LINE_STRONG), StrokeKind::Inside);
}

/// A square on/off toggle with a HUD label.
pub fn toggle(ui: &mut Ui, text: &str, on: &mut bool) -> Response {
    let ts = text_size(ui, text, Type::Hud);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(ts.x + 24.0).max(ts.x + 24.0), 22.0), Sense::click());
    let b = Rect::from_min_size(Pos2::new(rect.min.x, rect.center().y - 6.0), Vec2::splat(12.0));
    if *on {
        ui.painter().rect_filled(b, 0.0, tok::ACCENT);
    }
    ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, if *on { tok::ACCENT } else { tok::LINE_STRONG }), StrokeKind::Inside);
    let c = if resp.hovered() {
        tok::INK_STRONG
    } else if *on {
        tok::INK
    } else {
        tok::MUTED
    };
    text_at(ui, Pos2::new(b.max.x + 10.0, rect.center().y), Align2::LEFT_CENTER, text, Type::Hud, c);
    let mut resp = resp;
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, text));
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A dropdown (full width, 34 px, hard edges, HUD labels). Returns true when the value changed.
pub fn dropdown<T: PartialEq + Copy>(ui: &mut Ui, id_salt: &str, value: &mut T, options: &[T], label: impl Fn(&T) -> String) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, m::CONTROL_H), Sense::click());
    let popup_id = ui.make_persistent_id(("dropdown", id_salt));
    let mut open = ui.data(|d| d.get_temp::<bool>(popup_id).unwrap_or(false));
    if resp.clicked() {
        open = !open;
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ComboBox, true, open, label(value)));
    let hot = resp.hovered() || open;
    ui.painter().rect_filled(rect, 0.0, if hot { tok::SUNKEN } else { tok::BG });
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, if open { tok::ACCENT } else { tok::LINE_STRONG }), StrokeKind::Inside);
    text_at(
        ui,
        Pos2::new(rect.min.x + m::CELL_PAD, rect.center().y),
        Align2::LEFT_CENTER,
        &label(value),
        Type::Hud,
        if hot { tok::INK_STRONG } else { tok::INK },
    );
    // Chevron, drawn with lines.
    let c = Pos2::new(rect.max.x - m::CELL_PAD - 4.0, rect.center().y);
    let dy = if open { -2.0 } else { 2.0 };
    let s = Stroke::new(1.25, tok::MUTED);
    ui.painter().line_segment([c + Vec2::new(-4.0, -dy), c + Vec2::new(0.0, dy)], s);
    ui.painter().line_segment([c + Vec2::new(0.0, dy), c + Vec2::new(4.0, -dy)], s);
    resp.on_hover_cursor(CursorIcon::PointingHand);
    let mut changed = false;
    if open {
        let area = egui::Area::new(popup_id.with("area")).order(egui::Order::Foreground).fixed_pos(Pos2::new(rect.min.x, rect.max.y - 1.0));
        let inner = area.show(ui.ctx(), |ui| {
            egui::Frame::NONE.fill(tok::BG).stroke(Stroke::new(1.0, tok::LINE_STRONG)).shadow(ui.visuals().popup_shadow).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for o in options {
                    let (r, ir) = ui.allocate_exact_size(Vec2::new(w - 2.0, m::CONTROL_H - 4.0), Sense::click());
                    let sel = o == value;
                    ir.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sel, label(o)));
                    let fill = if sel {
                        tok::INVERT_BG
                    } else if ir.hovered() {
                        tok::SUNKEN
                    } else {
                        tok::BG
                    };
                    ui.painter().rect_filled(r, 0.0, fill);
                    let fg = if sel {
                        tok::INVERT_FG
                    } else if ir.hovered() {
                        tok::INK_STRONG
                    } else {
                        tok::MUTED
                    };
                    text_at(ui, Pos2::new(r.min.x + m::CELL_PAD, r.center().y), Align2::LEFT_CENTER, &label(o), Type::Hud, fg);
                    if ir.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        if !sel {
                            *value = *o;
                            changed = true;
                        }
                        open = false;
                    }
                }
            });
        });
        // A press outside both the field and the list closes it (a press inside must survive until its release).
        let popup = inner.response.rect;
        let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !popup.contains(p) && !rect.contains(p)));
        if open && outside {
            open = false;
        }
    }
    ui.data_mut(|d| d.insert_temp(popup_id, open));
    changed
}

/// A thin progress bar: hairline track, accent fill.
pub fn progress_bar(ui: &mut Ui, fraction: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, tok::SUNKEN);
    let fill = Rect::from_min_size(rect.min, Vec2::new(rect.width() * fraction.clamp(0.0, 1.0), rect.height()));
    ui.painter().rect_filled(fill, 0.0, tok::ACCENT);
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, tok::LINE_STRONG), StrokeKind::Inside);
}

/// A single-line text input with hard edges.
pub fn text_input(ui: &mut Ui, text: &mut String, width: f32, mono: bool) -> Response {
    let font = if mono { Type::Mono.font() } else { Type::Body.font() };
    ui.add_sized(
        Vec2::new(width, m::CONTROL_H),
        egui::TextEdit::singleline(text).font(font).margin(egui::Margin::symmetric(10, 8)).background_color(tok::SUNKEN),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coloured_text_meets_wcag_aa() {
        for (name, c) in [
            ("ink", tok::INK),
            ("muted", tok::MUTED),
            ("accent_ink", tok::ACCENT_INK),
            ("good", tok::GOOD),
            ("warn", tok::WARN),
            ("bad", tok::BAD),
            ("overlay", tok::OVERLAY),
        ] {
            let ratio = contrast(over(c, tok::BG), tok::BG);
            assert!(ratio >= 4.5, "{name} has contrast {ratio:.2} on bg");
        }
        // Primary buttons and selected cells.
        assert!(contrast(tok::INVERT_FG, tok::INVERT_BG) >= 4.5);
    }
}

#[cfg(test)]
mod dropdown_tests {
    use super::*;

    /// Clicks at `pos` (press in one frame, release in the next) while running `ui_fn` every frame.
    fn click(ctx: &egui::Context, pos: Pos2, ui_fn: &mut dyn FnMut(&mut Ui)) {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 400.0));
        let frames: Vec<Vec<egui::Event>> = vec![
            vec![egui::Event::PointerMoved(pos)],
            vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }],
            vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }],
            vec![],
        ];
        for events in frames {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            ctx.run_ui(input, |ui| ui_fn(ui)).drop_without_applying_deltas();
        }
    }

    #[test]
    fn rows_with_the_same_labels_do_not_share_clicks() {
        let ctx = egui::Context::default();
        let mut picked = [None; 2];
        {
            let mut f = |ui: &mut Ui| {
                ui.set_width(200.0);
                for p in &mut picked {
                    if let Some(k) = cells(ui, &["A", "B"], None, true) {
                        *p = Some(k);
                    }
                }
            };
            click(&ctx, Pos2::new(150.0, 10.0), &mut f);
        }
        assert_eq!(picked, [Some(1), None]);
    }

    #[test]
    fn selecting_an_option_changes_the_value() {
        let ctx = egui::Context::default();
        let mut value = 0usize;
        let opts = [0usize, 1, 2, 3];
        {
            let mut f = |ui: &mut Ui| {
                ui.set_width(200.0);
                dropdown(ui, "t", &mut value, &opts, |v| format!("OPTION {v}"));
            };
            // Open: click the closed dropdown (top of the root ui), then click the third option below it.
            click(&ctx, Pos2::new(50.0, 10.0), &mut f);
            click(&ctx, Pos2::new(50.0, 34.0 + 30.0 * 2.0 + 10.0), &mut f);
        }
        assert_eq!(value, 2);
    }

    #[test]
    fn clicking_outside_closes_without_change() {
        let ctx = egui::Context::default();
        let mut value = 1usize;
        let opts = [0usize, 1, 2, 3];
        {
            let mut f = |ui: &mut Ui| {
                ui.set_width(200.0);
                dropdown(ui, "t", &mut value, &opts, |v| format!("OPTION {v}"));
            };
            click(&ctx, Pos2::new(50.0, 10.0), &mut f);
            click(&ctx, Pos2::new(350.0, 350.0), &mut f);
            // Closed now: where the third option was is empty space.
            click(&ctx, Pos2::new(50.0, 34.0 + 30.0 * 2.0 + 10.0), &mut f);
        }
        assert_eq!(value, 1);
    }
}
