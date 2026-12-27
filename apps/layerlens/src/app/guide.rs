//! The tutorials: which one belongs to what is on the screen, and when it shows up by itself.

use layerlens_inspect::Severity;

use super::{App, Page};
use crate::tour::{Event, Tour};
use crate::tours;

impl App {
    /// The tutorial for what is on the screen.
    fn tour_here(&self) -> Option<&'static Tour> {
        let flaws = || self.inspection().is_some_and(|i| i.report.count(Severity::Severe) + i.report.count(Severity::Moderate) > 0);
        let id = match self.page {
            _ if self.at_start() => "welcome",
            Page::Preview => "preview",
            Page::Check if flaws() => "flaws",
            Page::Check => "check",
            Page::Improve => "improve",
            Page::Photo => "photo",
            Page::Printer => "printer",
            Page::Filaments => return None,
        };
        tours::all().into_iter().find(|t| t.id == id)
    }

    /// Starts, shows and ends the tutorials. Called when everything else is drawn.
    pub(super) fn show_guide(&mut self, ctx: &egui::Context) {
        let here = self.tour_here();
        // It pointed at things that are no longer there.
        if self.guide.running().is_some_and(|id| here.is_none_or(|t| t.id != id)) {
            self.guide.stop();
        }
        if self.blocked() {
            return;
        }
        let asked = std::mem::take(&mut self.ask_help);
        let p = &self.prefs.prefs;
        let quiet = self.load.is_none() && self.rebuild.is_none() && self.assembly.job.is_none();
        if let Some(tour) = here
            && (asked || p.tips && p.welcomed && quiet && self.guide.running().is_none() && !p.seen.contains(tour.id))
        {
            self.guide.start(tour);
        } else if asked {
            self.settings_open = true;
        }
        match self.guide.show(ctx) {
            Some(Event::Done(id)) => _ = self.prefs.prefs.seen.insert(id.to_string()),
            Some(Event::NoMore(id)) => {
                self.prefs.prefs.seen.insert(id.to_string());
                self.prefs.prefs.tips = false;
            }
            None => {}
        }
    }
}
