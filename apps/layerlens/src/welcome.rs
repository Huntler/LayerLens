//! The welcome page, the sample prints that come with the app, and the question at the first start.

use std::path::{Path, PathBuf};

use egui::{Align2, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use layerlens_simulate::config::Kinematics;

use crate::prefs::Prefs;
use crate::simulator;
use crate::theme::{self, Icon, Type, m, tok};
use crate::tour::Spot;

/// The widest the page gets.
const WIDTH: f32 = 880.0;
/// So many recent files are listed.
const LISTED: usize = 5;

/// A print that comes with the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    /// A little boat that prints well.
    Boat,
    /// A slab that hangs in the air.
    Fails,
}

impl Sample {
    fn file(self) -> (&'static str, &'static [u8]) {
        match self {
            Sample::Boat => ("Benchy.gcode.3mf", include_bytes!("../../../assets/samples/benchy-medium.gcode.3mf")),
            Sample::Fails => ("Overhang that fails.gcode.3mf", include_bytes!("../../../assets/samples/overhang-fail.gcode.3mf")),
        }
    }
}

fn samples() -> PathBuf {
    let dirs = directories::ProjectDirs::from("de", "layerlens", "LayerLens");
    dirs.map_or_else(|| std::env::temp_dir().join("layerlens"), |d| d.cache_dir().to_path_buf()).join("samples")
}

/// Puts a sample on the disk, where the app can read it like any other file.
pub fn sample(which: Sample) -> std::io::Result<PathBuf> {
    let (name, bytes) = which.file();
    let path = samples().join(name);
    if std::fs::read(&path).is_ok_and(|b| b == bytes) {
        return Ok(path);
    }
    std::fs::create_dir_all(samples())?;
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Whether a file is one of the samples, which are not listed as recent.
pub fn is_sample(path: &Path) -> bool {
    path.starts_with(samples())
}

/// What a click on the page asks for.
pub enum Action {
    Open,
    Recent(PathBuf),
    Forget(PathBuf),
    Sample(Sample),
    Calibrate,
    /// Stop loading.
    Cancel,
}

/// The recent files that are still there. The disk is asked only when the list changes.
#[derive(Default)]
pub struct State {
    of: Option<Vec<PathBuf>>,
    there: Vec<PathBuf>,
}

impl State {
    pub fn look(&mut self, recent: &[PathBuf]) {
        if self.of.as_deref() != Some(recent) {
            self.there = recent.iter().filter(|p| p.exists()).take(LISTED).cloned().collect();
            self.of = Some(recent.to_vec());
        }
    }
}

/// The page before there is a print.
pub fn page(ui: &mut Ui, state: &State, loading: Option<(String, f32)>, spots: &mut Vec<(Spot, Rect)>) -> Option<Action> {
    if let Some((stage, f)) = loading {
        return wait(ui, &stage, f);
    }
    let mut action = None;
    egui::ScrollArea::vertical().id_salt("welcome").auto_shrink([false, false]).show(ui, |ui| {
        let width = (ui.available_width() - 4.0 * m::MARGIN).min(WIDTH);
        let side = (ui.available_width() - width) * 0.5;
        // In the middle of a tall window, at the top of a low one.
        let content = 470.0 + if state.there.is_empty() { 0.0 } else { 50.0 + 34.0 * state.there.len() as f32 };
        let above = ((ui.clip_rect().height() - content) * 0.4).max(24.0);
        ui.add_space(above);
        ui.horizontal_top(|ui| {
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(width);
                theme::label(ui, "See your print before you print it", Type::Display(34), tok::INK_STRONG);
                let about = "LayerLens reads the file your slicer made, shows it like a photo and finds what would go wrong.";
                theme::text(ui, about, tok::MUTED);
                ui.add_space(20.0);
                action = drop_field(ui, spots);
                ui.add_space(16.0);
                action = cards(ui, spots).or(action.take());
                action = recent(ui, &state.there).or(action.take());
                ui.add_space(24.0);
            });
        });
    });
    action
}

fn wait(ui: &mut Ui, stage: &str, f: f32) -> Option<Action> {
    let c = ui.max_rect().center();
    theme::text_at(ui, c - Vec2::new(0.0, 60.0), Align2::CENTER_CENTER, "Reading the print", Type::Display(26), tok::INK_STRONG);
    theme::text_at(ui, c - Vec2::new(0.0, 24.0), Align2::CENTER_CENTER, &format!("{stage} {:.0}%", f * 100.0), Type::Hud, tok::ACCENT_INK);
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(c, Vec2::new(320.0, 6.0))));
    theme::progress_bar(&mut bar, f);
    let mut b = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(c + Vec2::new(0.0, 40.0), Vec2::new(110.0, m::CONTROL_H))));
    theme::button(&mut b, "CANCEL", false, true, 110.0).clicked().then_some(Action::Cancel)
}

/// Where a file can be dropped, with the button to choose one.
fn drop_field(ui: &mut Ui, spots: &mut Vec<(Spot, Rect)>) -> Option<Action> {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 176.0), Sense::hover());
    let over = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    let line = Stroke::new(if over { 2.0 } else { 1.0 }, if over { tok::ACCENT } else { tok::LINE_STRONG });
    ui.painter().rect_filled(rect, 0.0, tok::SUNKEN);
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    ui.painter().extend(Shape::dashed_line(&corners, line, 6.0, 5.0));
    let c = rect.center();
    theme::text_at(ui, c - Vec2::new(0.0, 50.0), Align2::CENTER_CENTER, "Drop a sliced file here", Type::Display(22), tok::INK_STRONG);
    let kinds = "G-code (.gcode, .gcode.3mf) from Bambu Studio, OrcaSlicer, PrusaSlicer or Cura";
    theme::text_at(ui, c - Vec2::new(0.0, 20.0), Align2::CENTER_CENTER, kinds, Type::Body, tok::MUTED);
    let b = Rect::from_center_size(c + Vec2::new(0.0, 32.0), Vec2::new(160.0, m::CONTROL_H));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(b));
    let r = theme::button(&mut child, "OPEN A FILE", true, true, 160.0);
    spots.push((Spot::Open, r.rect));
    r.clicked().then_some(Action::Open)
}

fn cards(ui: &mut Ui, spots: &mut Vec<(Spot, Rect)>) -> Option<Action> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let size = Vec2::new((ui.available_width() - 24.0) / 3.0, 118.0);
        let boat = theme::card(ui, size, "Look at a sample", "Opens a little boat, the 3DBenchy.", false);
        let fails = theme::card(ui, size, "See a print that fails", "An overhang that falls down, and how LayerLens finds it.", false);
        spots.push((Spot::Samples, boat.rect.union(fails.rect)));
        let printer = theme::card(ui, size, "Set up my printer", "Compare a test print with pictures, so that the check fits your printer.", false);
        spots.push((Spot::Calibrate, printer.rect));
        if boat.clicked() {
            action = Some(Action::Sample(Sample::Boat));
        } else if fails.clicked() {
            action = Some(Action::Sample(Sample::Fails));
        } else if printer.clicked() {
            action = Some(Action::Calibrate);
        }
    });
    action
}

fn recent(ui: &mut Ui, files: &[PathBuf]) -> Option<Action> {
    if files.is_empty() {
        return None;
    }
    let mut action = None;
    ui.add_space(20.0);
    theme::eyebrow(ui, "RECENT FILES");
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    for path in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let folder = path.parent().unwrap_or(Path::new("")).to_string_lossy();
        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.as_ref()));
        let hot = ui.rect_contains_pointer(r);
        if hot {
            ui.painter().rect_filled(r, 0.0, tok::SUNKEN);
        }
        let shown = theme::truncated(ui, &name, Type::Body, r.width() * 0.5);
        let end = theme::text_at(ui, r.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, &shown, Type::Body, tok::INK).max.x;
        let folder = theme::truncated(ui, &folder, Type::Body, r.max.x - end - 60.0);
        theme::text_at(ui, Pos2::new(end + 16.0, r.center().y), Align2::LEFT_CENTER, &folder, Type::Body, tok::FAINT);
        if hot {
            let x = Rect::from_center_size(r.right_center() - Vec2::new(18.0, 0.0), Vec2::splat(24.0));
            let forget = ui.interact(x, resp.id.with("forget"), Sense::click()).on_hover_text("Take it off the list; the file stays");
            theme::draw_icon(ui, x, Icon::Close, if forget.hovered() { tok::INK_STRONG } else { tok::MUTED });
            if forget.clicked() {
                action = Some(Action::Forget(path.clone()));
            }
        }
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && action.is_none() {
            action = Some(Action::Recent(path.clone()));
        }
    }
    action
}

/// The answers of the first start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct First {
    pub advanced: bool,
    pub tips: bool,
    pub printer: Option<Kinematics>,
}

impl First {
    pub fn new(prefs: &Prefs, printer: Option<Kinematics>) -> First {
        First { advanced: prefs.advanced, tips: prefs.tips, printer }
    }
}

/// Asks how the user wants to work. True when it is answered.
pub fn first(ctx: &egui::Context, first: &mut First) -> bool {
    let frame = egui::Frame::NONE.fill(tok::BG).stroke(Stroke::new(1.0, tok::LINE_STRONG)).inner_margin(egui::Margin::same(28));
    let mut start = false;
    egui::Modal::new(egui::Id::unique("first")).frame(frame).show(ctx, |ui| {
        ui.set_width(560.0);
        theme::label(ui, "Welcome to LayerLens", Type::Display(26), tok::INK_STRONG);
        ui.add_space(4.0);
        theme::text(ui, "How do you want to work? You can change this at any time in the settings.", tok::MUTED);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let size = Vec2::new((ui.available_width() - 12.0) * 0.5, 96.0);
            if theme::card(ui, size, "Simple", "The usual options, explained. Best to start with.", !first.advanced).clicked() {
                first.advanced = false;
            }
            if theme::card(ui, size, "Advanced", "Every setting of the camera, the simulation and the optimizer.", first.advanced).clicked() {
                first.advanced = true;
            }
        });
        ui.add_space(18.0);
        theme::text(ui, "What kind of printer do you have?", tok::INK);
        ui.add_space(4.0);
        simulator::printer_type(ui, &mut first.printer);
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            theme::toggle(ui, "SHOW ME AROUND", &mut first.tips).on_hover_text("Short tips point at the buttons. You can close them at any time.");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                start = theme::button(ui, "START", true, true, 120.0).clicked();
            });
        });
    });
    start || ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_samples_can_be_read() {
        for which in [Sample::Boat, Sample::Fails] {
            let (_, bytes) = which.file();
            // Not a pointer of Git LFS.
            assert!(bytes.starts_with(b"PK"), "{which:?}");
        }
    }

    #[test]
    fn files_that_are_gone_are_not_listed() {
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let mut state = State::default();
        state.look(&[PathBuf::from("/no/such/print.gcode"), here.clone()]);
        assert_eq!(state.there, [here]);
    }
}
