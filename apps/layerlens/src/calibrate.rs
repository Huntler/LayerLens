//! The CALIBRATE wizard on the SIMULATION page: compares a real test print with sample renders, step by step, and sets the simulation to match.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use egui::{Align, Align2, CursorIcon, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2};
use layerlens_simulate::config::SimConfig;

use crate::theme::{self, Type, m, tok};

/// Width of the instructions.
const WIDTH: f32 = 340.0;
/// Height of the small pictures below the large one.
const THUMB_H: f32 = 84.0;
const GAP: f32 = 12.0;
/// The positions of the slider.
const LEVELS: [&str; 5] = ["VERY GOOD", "GOOD", "FAIR", "POOR", "BAD"];

/// One part of the test print to judge.
#[derive(serde::Deserialize)]
struct Step {
    id: String,
    title: String,
    look: String,
    compare: String,
    /// Settings by path, one value per level.
    set: BTreeMap<String, [f32; LEVELS.len()]>,
}

#[derive(serde::Deserialize)]
struct Manifest {
    step: Vec<Step>,
}

static STEPS: LazyLock<Vec<Step>> = LazyLock::new(|| {
    let manifest: Manifest = toml::from_str(include_str!("../../../assets/calibration/steps.toml")).expect("steps.toml is valid (tested)");
    manifest.step
});

type Pictures = [&'static [u8]; LEVELS.len()];

static OVERVIEW: &[u8] = include_bytes!("../../../assets/calibration/overview.jpg");

/// The sample renders of a step, from good to bad.
fn pictures(id: &str) -> Option<Pictures> {
    macro_rules! table {
        ($($id:literal)*) => {
            match id {
                $($id => Some([
                    include_bytes!(concat!("../../../assets/calibration/", $id, "-0.jpg")),
                    include_bytes!(concat!("../../../assets/calibration/", $id, "-1.jpg")),
                    include_bytes!(concat!("../../../assets/calibration/", $id, "-2.jpg")),
                    include_bytes!(concat!("../../../assets/calibration/", $id, "-3.jpg")),
                    include_bytes!(concat!("../../../assets/calibration/", $id, "-4.jpg")),
                ]),)*
                _ => None,
            }
        };
    }
    table!("bridges" "overhangs" "strings" "flow" "ripples" "walls" "tops" "seams" "warping")
}

impl Step {
    /// The level whose values are closest to the config's.
    fn nearest(&self, config: &SimConfig) -> usize {
        let distance = |level: usize| -> f32 {
            let one = |(path, values): (&String, &[f32; LEVELS.len()])| {
                let range = values[LEVELS.len() - 1] - values[0];
                if range == 0.0 { 0.0 } else { ((config.get(path).unwrap_or(values[0]) - values[level]) / range).abs() }
            };
            self.set.iter().map(one).sum()
        };
        (0..LEVELS.len()).min_by(|a, b| distance(*a).total_cmp(&distance(*b))).unwrap_or(0)
    }

    fn apply(&self, level: usize, config: &mut SimConfig) {
        for (path, values) in &self.set {
            config.set(path, values[level]);
        }
    }
}

/// How far the user is, and what they chose. Nothing changes the config before the end.
#[derive(Default)]
pub struct Wizard {
    /// 0 is the introduction, then come the steps, then the summary.
    page: usize,
    /// The chosen level of each step; a skipped one has none.
    chosen: BTreeMap<usize, usize>,
    /// The slider of this page, until it is confirmed.
    level: Option<usize>,
    /// The large and small pictures of a page.
    shown: Option<(usize, Vec<[TextureHandle; 2]>)>,
}

impl Wizard {
    pub fn go_to(&mut self, page: usize) {
        self.page = page.min(STEPS.len() + 1);
        self.level = None;
    }

    /// The pictures of the page, decoded when it opens.
    fn textures(&mut self, ctx: &egui::Context) -> &[[TextureHandle; 2]] {
        if self.shown.as_ref().is_none_or(|(page, _)| *page != self.page) {
            let step = self.page.checked_sub(1).and_then(|i| STEPS.get(i));
            let files = step.and_then(|s| pictures(&s.id)).map_or_else(|| vec![OVERVIEW], |p| p.to_vec());
            let load = |img: image::DynamicImage| {
                let size = [img.width() as usize, img.height() as usize];
                let pixels = egui::ColorImage::from_rgb(size, &img.into_rgb8());
                ctx.load_texture("calibration", pixels, TextureOptions::LINEAR)
            };
            let decoded = files.iter().filter_map(|f| image::load_from_memory(f).ok());
            self.shown =
                Some((self.page, decoded.map(|img| [load(img.thumbnail(320, 240)), load(img)]).map(|[small, large]| [large, small]).collect()));
        }
        self.shown.as_ref().map_or(&[], |(_, t)| t)
    }
}

/// Draws the tab. True when the user applied the result: `config` then holds it.
pub fn show(ui: &mut Ui, rect: Rect, wizard: &mut Wizard, config: &mut SimConfig) -> bool {
    let side = Rect::from_min_max(Pos2::new(rect.max.x - WIDTH, rect.min.y), rect.max);
    let left = Rect::from_min_max(rect.min, Pos2::new(side.min.x - m::MARGIN, rect.max.y));
    let index = wizard.page.checked_sub(1);
    let step = index.and_then(|i| STEPS.get(i));
    let start = step.map_or(0, |s| index.and_then(|i| wizard.chosen.get(&i).copied()).unwrap_or_else(|| s.nearest(config)));
    let mut level = wizard.level.unwrap_or(start);

    samples(ui, left, wizard.textures(ui.ctx()), &mut level);

    // The buttons keep their place; the text above them scrolls in a low window.
    let foot = Rect::from_min_max(Pos2::new(side.min.x, side.max.y - m::CONTROL_H), side.max);
    let body = Rect::from_min_max(side.min, Pos2::new(side.max.x, foot.min.y - GAP));
    let mut ui_body = ui.new_child(egui::UiBuilder::new().id_salt(("calibrate", wizard.page)).max_rect(body));
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut ui_body, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        match step {
            Some(step) => instructions(ui, step, wizard.page, &mut level),
            None if wizard.page == 0 => introduction(ui),
            None => summary(ui, &wizard.chosen),
        }
    });
    wizard.level = Some(level);

    let mut ui_foot = ui.new_child(egui::UiBuilder::new().id_salt("calibrate_foot").max_rect(foot).layout(Layout::right_to_left(Align::Center)));
    buttons(&mut ui_foot, wizard, step.is_some(), level, config)
}

/// BACK, SKIP and NEXT. True when the last page applied the choices to the config.
fn buttons(ui: &mut Ui, wizard: &mut Wizard, judging: bool, level: usize, config: &mut SimConfig) -> bool {
    let page = wizard.page;
    let last = page > STEPS.len();
    let next = if last {
        "APPLY"
    } else if page == 0 {
        "START"
    } else {
        "NEXT"
    };
    let mut applied = false;
    if theme::button(ui, next, true, !last || !wizard.chosen.is_empty(), 0.0).clicked() {
        if last {
            for (step, level) in &wizard.chosen {
                STEPS[*step].apply(*level, config);
            }
            *wizard = Wizard::default();
            applied = true;
        } else {
            if judging {
                wizard.chosen.insert(page - 1, level);
            }
            wizard.go_to(page + 1);
        }
    }
    if judging && theme::button(ui, "SKIP", false, true, 0.0).on_hover_text("Can't tell: keep this setting as it is").clicked() {
        wizard.chosen.remove(&(page - 1));
        wizard.go_to(page + 1);
    }
    if page > 0 && !applied && theme::button(ui, "BACK", false, true, 0.0).clicked() {
        wizard.go_to(page - 1);
    }
    applied
}

/// The picture of the chosen level and, where there is a choice, all of them below it.
fn samples(ui: &mut Ui, rect: Rect, textures: &[[TextureHandle; 2]], level: &mut usize) {
    let strip = if textures.len() > 1 { THUMB_H + GAP } else { 0.0 };
    let Some([large, _]) = textures.get(*level).or(textures.first()) else { return };
    let place = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.max.y - strip));
    let size = large.size_vec2();
    let size = size * (place.width() / size.x).min(place.height() / size.y);
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    ui.painter().rect_filled(place, 0.0, tok::SUNKEN);
    ui.painter().image(large.id(), Rect::from_center_size(place.center(), size), uv, egui::Color32::WHITE);
    if textures.len() < 2 {
        return;
    }
    let width = (rect.width() - GAP * (textures.len() - 1) as f32) / textures.len() as f32;
    for (i, [_, small]) in textures.iter().enumerate() {
        let cell = Rect::from_min_size(Pos2::new(rect.min.x + i as f32 * (width + GAP), rect.max.y - THUMB_H), Vec2::new(width, THUMB_H));
        let resp = ui.interact(cell, ui.scope_id().with(("sample", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            *level = i;
        }
        // Cropped to the cell, not squeezed.
        let size = small.size_vec2();
        let scale = (cell.width() / size.x).max(cell.height() / size.y);
        let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), cell.size() / (size * scale));
        ui.painter().image(small.id(), cell, uv, egui::Color32::WHITE);
        let (line, color) = if i == *level { (2.0, tok::ACCENT) } else { (1.0, if resp.hovered() { tok::INK } else { tok::LINE_STRONG }) };
        ui.painter().rect_stroke(cell, 0.0, Stroke::new(line, color), StrokeKind::Inside);
    }
}

fn text(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).font(Type::Body.font()).color(color)).wrap());
}

fn heading(ui: &mut Ui, over: &str, title: &str) {
    theme::hud(ui, over, tok::ACCENT_INK);
    theme::label(ui, title, Type::Display(26), tok::INK_STRONG);
    ui.add_space(8.0);
}

fn introduction(ui: &mut Ui) {
    heading(ui, "CALIBRATE", "Match your printer");
    text(ui, "Make the simulation look like the prints that come off your own printer.", tok::INK);
    ui.add_space(8.0);
    let steps = [
        "Print the part shown here: \"All In One 3D Printer test\" by majda107 (thingiverse.com/thing:2656594), or \"Ultimate 3D Printer Test Plate\" by Sigala3D. Use the filament and settings you normally use, and leave supports off.",
        "Let it cool down and take it off the bed. Don't clean it: the flaws are what you compare.",
        "Have a lamp ready. Light from the side shows the most.",
    ];
    for (i, line) in steps.iter().enumerate() {
        theme::hud(ui, &format!("{}", i + 1), tok::FAINT);
        text(ui, line, tok::INK);
    }
    ui.add_space(8.0);
    let note = format!("Then compare {} parts of it with sample pictures. Your settings change only when you apply the result.", STEPS.len());
    text(ui, &note, tok::MUTED);
}

fn instructions(ui: &mut Ui, step: &Step, number: usize, level: &mut usize) {
    heading(ui, &format!("STEP {number} OF {}", STEPS.len()), &step.title);
    theme::hud(ui, "WHERE TO LOOK", tok::FAINT);
    text(ui, &step.look, tok::INK);
    ui.add_space(8.0);
    theme::hud(ui, "WHAT TO COMPARE", tok::FAINT);
    text(ui, &step.compare, tok::INK);
    ui.add_space(16.0);
    theme::param_row(ui, "MY PRINT LOOKS LIKE", LEVELS[*level], false);
    let mut value = *level as f32;
    theme::slider(ui, &step.id, &mut value, 0.0..=(LEVELS.len() - 1) as f32, *level as f32, 1.0);
    *level = value.round() as usize;
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
    theme::text_at(ui, row.left_center(), Align2::LEFT_CENTER, "GOOD", Type::Hud, tok::FAINT);
    theme::text_at(ui, row.right_center(), Align2::RIGHT_CENTER, "BAD", Type::Hud, tok::FAINT);
    ui.add_space(8.0);
    text(ui, "Pick the picture closest to your print. Only this flaw counts; ignore the colour and everything else.", tok::MUTED);
}

fn summary(ui: &mut Ui, chosen: &BTreeMap<usize, usize>) {
    heading(ui, "DONE", "Your printer");
    for (i, step) in STEPS.iter().enumerate() {
        let (value, color) = chosen.get(&i).map_or(("SKIPPED", tok::FAINT), |level| (LEVELS[*level], tok::INK));
        theme::readout(ui, &step.title, value, color);
    }
    ui.add_space(8.0);
    text(
        ui,
        "Apply turns the simulation on with these settings. Skipped parts stay as they are. You can fine-tune everything on the SIMULATION page.",
        tok::MUTED,
    );
    text(ui, "The result fits this printer with this filament. Calibrate again for another one.", tok::MUTED);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_sets_known_values_and_has_its_pictures() {
        assert!(image::load_from_memory(OVERVIEW).is_ok());
        for step in STEPS.iter() {
            for (path, values) in &step.set {
                let p = SimConfig::parameters().iter().find(|p| p.path == path).unwrap_or_else(|| panic!("{path}"));
                assert!(values.iter().all(|v| (p.min..=p.max).contains(v)), "{path}");
                assert!(values.is_sorted() || values.iter().rev().is_sorted(), "{path} goes from good to bad");
            }
            let files = pictures(&step.id).unwrap_or_else(|| panic!("no pictures for {}", step.id));
            assert!(files.iter().all(|f| image::load_from_memory(f).is_ok()), "{}", step.id);
        }
    }

    #[test]
    fn a_chosen_level_is_found_again() {
        for step in STEPS.iter() {
            for level in 0..LEVELS.len() {
                let mut config = SimConfig::default();
                step.apply(level, &mut config);
                assert_eq!(step.nearest(&config), level, "{}", step.id);
            }
        }
    }

    /// Clicks the foot of the panel at `x` and reports whether that applied the result.
    fn click(ctx: &egui::Context, wizard: &mut Wizard, config: &mut SimConfig, x: f32) -> bool {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0));
        let pos = Pos2::new(x, 700.0 - m::CONTROL_H * 0.5);
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut applied = false;
        for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]] {
            let input = egui::RawInput { screen_rect: Some(rect), events, ..Default::default() };
            ctx.run_ui(input, |ui| applied |= show(ui, rect, wizard, config)).drop_without_applying_deltas();
        }
        applied
    }

    #[test]
    fn only_apply_changes_the_config_and_only_what_was_judged() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let (mut wizard, mut config) = (Wizard::default(), SimConfig::default());
        let before = config.clone();
        let (next, skip) = (980.0, 900.0);
        assert!(!click(&ctx, &mut wizard, &mut config, next));
        wizard.level = Some(4);
        assert!(!click(&ctx, &mut wizard, &mut config, next));
        while wizard.page <= STEPS.len() {
            let page = wizard.page;
            assert!(!click(&ctx, &mut wizard, &mut config, skip));
            assert_eq!(wizard.page, page + 1);
        }
        assert_eq!(wizard.chosen, BTreeMap::from([(0, 4)]));
        assert!(config == before);
        assert!(click(&ctx, &mut wizard, &mut config, next));
        let mut expected = before;
        STEPS[0].apply(4, &mut expected);
        assert!(config == expected);
        assert_eq!(wizard.page, 0);
    }
}
