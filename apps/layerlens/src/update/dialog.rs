//! The question about a new version, its progress and what went wrong.

use egui::{Frame, Key, Margin, RichText, Stroke, Ui};

use super::Offer;
use crate::theme::{self, Type, m, tok};

/// The width of the dialog.
const WIDTH: f32 = 560.0;
/// The height of the release notes, when the screen has room for it.
const NOTES: f32 = 220.0;
/// The notes are cut after so many characters.
const NOTES_LIMIT: usize = 8000;

/// What the dialog shows.
pub enum View<'a> {
    Offer(&'a Offer),
    Working {
        stage: String,
        fraction: f32,
        cancel: bool,
    },
    Failed(&'a str),
    /// Installed, and something still runs.
    Waiting,
}

/// What the user answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Update,
    Later,
    Skip,
    Cancel,
    Retry,
    OpenPage,
}

/// Draws the dialog over the app and gives the answer.
pub fn popup(ctx: &egui::Context, view: &View<'_>) -> Option<Answer> {
    let frame = Frame::NONE.fill(tok::BG).stroke(Stroke::new(1.0, tok::LINE_STRONG)).inner_margin(Margin::same(m::MARGIN as i8));
    let mut answer = None;
    let resp = egui::Modal::new(egui::Id::unique("update")).frame(frame).show(ctx, |ui| {
        ui.set_width(WIDTH - 2.0 * m::MARGIN);
        answer = match view {
            View::Offer(o) => offer(ui, o),
            View::Working { stage, fraction, cancel } => working(ui, stage, *fraction, *cancel),
            View::Failed(why) => failed(ui, why),
            View::Waiting => waiting(ui),
        };
    });
    // Escape and a click beside it put the question off; they never stop a download.
    let off = resp.should_close() && !matches!(view, View::Working { .. });
    answer.or(off.then_some(Answer::Later))
}

fn title(ui: &mut Ui, text: &str, color: egui::Color32) {
    theme::label(ui, text, Type::Label, color);
    ui.add_space(8.0);
}

fn wrapped(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).font(Type::Body.font()).color(color)).wrap());
}

/// Buttons side by side; the first one that was clicked.
fn buttons(ui: &mut Ui, all: &[(&str, bool, Answer)]) -> Option<Answer> {
    ui.add_space(14.0);
    let mut answer = None;
    ui.horizontal_wrapped(|ui| {
        for &(label, primary, a) in all {
            if theme::button(ui, label, primary, true, 0.0).clicked() {
                answer = Some(a);
            }
        }
    });
    answer
}

fn offer(ui: &mut Ui, offer: &Offer) -> Option<Answer> {
    title(ui, "UPDATE AVAILABLE", tok::ACCENT_INK);
    wrapped(ui, &format!("LayerLens {} → {}", offer.running, offer.release.version), tok::INK_STRONG);
    wrapped(ui, &format!("Engine {}", offer.engine), tok::INK);
    if let Some(ahead) = &offer.ahead {
        wrapped(ui, ahead, tok::MUTED);
    }
    if let Some(size) = offer.size {
        wrapped(ui, &format!("Download: {:.1} MB", size as f64 / 1e6), tok::MUTED);
    }
    notes(ui, &offer.release.notes);
    ui.add_space(12.0);
    let update = ("UPDATE AND RESTART", true, Answer::Update);
    let page = ("OPEN DOWNLOAD PAGE", true, Answer::OpenPage);
    wrapped(ui, offer.manual.unwrap_or("Download it, install it and restart LayerLens now?"), tok::INK);
    let first = if offer.manual.is_some() { page } else { update };
    buttons(ui, &[first, ("LATER", false, Answer::Later), ("SKIP THIS VERSION", false, Answer::Skip)])
}

/// The notes of the release, scrolled when they are long.
fn notes(ui: &mut Ui, text: &str) {
    let text = tidy(text);
    if text.is_empty() {
        return;
    }
    ui.add_space(12.0);
    // The rest of the dialog needs about 300 points.
    let height = (ui.ctx().content_rect().height() - 340.0).clamp(60.0, NOTES);
    Frame::NONE.fill(tok::SUNKEN).inner_margin(Margin::same(10)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("notes").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
            wrapped(ui, &text, tok::INK);
        });
    });
}

/// Markdown made plain: headings in capitals, table rows without their bars, no marks of emphasis, and the lines
/// of a paragraph or list item joined, so that they wrap with the dialog.
fn tidy(notes: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    // Whether the next line may go on the last one.
    let mut open = false;
    for line in notes.lines() {
        let line = line.trim_end().replace("**", "").replace('`', "");
        let text = line.trim_start();
        let rule = text.starts_with('|') && text.chars().all(|c| "|-: ".contains(c));
        if rule || (text.is_empty() && out.last().is_none_or(String::is_empty)) {
            continue;
        }
        let heading = text.starts_with('#');
        let row = text.starts_with('|');
        let item = text.starts_with("- ") || text.starts_with("* ");
        match out.last_mut() {
            Some(last) if open && !(text.is_empty() || heading || row || item) => {
                last.push(' ');
                last.push_str(text);
                continue;
            }
            _ => out.push(if heading {
                text.trim_start_matches('#').trim().to_uppercase()
            } else if row {
                text.trim_matches('|').split('|').map(str::trim).collect::<Vec<_>>().join("  ·  ")
            } else {
                line.clone()
            }),
        }
        open = !(text.is_empty() || heading || row);
    }
    out.join("\n").trim().chars().take(NOTES_LIMIT).collect()
}

fn working(ui: &mut Ui, stage: &str, fraction: f32, cancel: bool) -> Option<Answer> {
    title(ui, "UPDATING LAYERLENS", tok::ACCENT_INK);
    theme::hud(ui, &format!("{stage} {:.0}%", fraction * 100.0), tok::INK);
    ui.add_space(8.0);
    theme::progress_bar(ui, fraction);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    if cancel { buttons(ui, &[("CANCEL", false, Answer::Cancel)]) } else { None }
}

fn failed(ui: &mut Ui, why: &str) -> Option<Answer> {
    title(ui, "THE UPDATE FAILED", tok::BAD);
    wrapped(ui, &format!("{}.", why.trim_end_matches('.')), tok::INK);
    // A failure that leaves something else behind says so itself.
    if !why.contains("could not be put back") {
        wrapped(ui, "The old version is still in place.", tok::INK);
    }
    let answer = buttons(ui, &[("TRY AGAIN", true, Answer::Retry), ("OPEN DOWNLOAD PAGE", false, Answer::OpenPage), ("CLOSE", false, Answer::Later)]);
    answer.or(ui.input(|i| i.key_pressed(Key::Escape)).then_some(Answer::Later))
}

fn waiting(ui: &mut Ui) -> Option<Answer> {
    title(ui, "UPDATE INSTALLED", tok::GOOD);
    wrapped(ui, "LayerLens restarts when the export or the optimizer run that is going on has ended.", tok::INK);
    buttons(ui, &[("RESTART LATER", false, Answer::Later)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_made_plain() {
        let notes = "## New\n\n\n- **A** `thing`\n  that goes\non\n- B\n\n| rc.1 | rc.2 |\n|---|---|\n| VIEW | PREVIEW |\n";
        assert_eq!(tidy(notes), "NEW\n\n- A thing that goes on\n- B\n\nrc.1  ·  rc.2\nVIEW  ·  PREVIEW");
        assert_eq!(tidy(&"x".repeat(NOTES_LIMIT * 2)).len(), NOTES_LIMIT);
    }
}
