//! Quitting while the filament library has unsaved changes: nothing is written or thrown away unasked.

use egui::{Frame, Margin, Stroke};

use crate::theme::{self, Type, m, tok};

/// Where a wish to close the window stands.
#[derive(Debug, Default, PartialEq)]
pub enum Quit {
    #[default]
    No,
    /// The question is on screen, with why saving did not work if it was tried.
    Asking(Option<String>),
    /// The user has decided: the next close goes through.
    Yes,
}

/// What the user answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Save,
    Discard,
    Cancel,
}

/// The question. `error` is why the last try to save failed.
pub fn popup(ctx: &egui::Context, error: Option<&str>) -> Option<Answer> {
    let frame = Frame::NONE.fill(tok::BG).stroke(Stroke::new(1.0, tok::LINE_STRONG)).inner_margin(Margin::same(m::MARGIN as i8));
    let mut answer = None;
    let resp = egui::Modal::new(egui::Id::unique("quit")).frame(frame).show(ctx, |ui| {
        ui.set_width(480.0 - 2.0 * m::MARGIN);
        theme::label(ui, "UNSAVED FILAMENT LIBRARY", Type::Label, tok::WARN);
        ui.add_space(8.0);
        let mut text = |s: &str, color| ui.add(egui::Label::new(egui::RichText::new(s).font(Type::Body.font()).color(color)).wrap());
        text("Your changes to the filaments are not saved. Without saving they are lost.", tok::INK);
        if let Some(e) = error {
            text(e, tok::BAD);
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            for (label, primary, a) in
                [("SAVE AND QUIT", true, Answer::Save), ("QUIT WITHOUT SAVING", false, Answer::Discard), ("CANCEL", false, Answer::Cancel)]
            {
                if theme::button(ui, label, primary, true, 0.0).clicked() {
                    answer = Some(a);
                }
            }
        });
    });
    // Escape and a click beside it keep the app open.
    answer.or(resp.should_close().then_some(Answer::Cancel))
}
