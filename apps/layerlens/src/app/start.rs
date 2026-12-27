//! What is shown before there is a print: the welcome page, the samples and the question at the first start.

use egui::Ui;

use super::{App, Page};
use crate::tour::Spot;
use crate::welcome::{self, Action, Sample};

impl App {
    /// The welcome page takes the place of a page that would be empty without a print.
    pub(super) fn at_start(&self) -> bool {
        self.doc.is_none() && matches!(self.page, Page::Preview | Page::Check | Page::Photo)
    }

    pub(super) fn main_start(&mut self, ui: &mut Ui) {
        self.welcome.look(&self.prefs.prefs.recent);
        let loading = self.load.as_ref().map(|j| j.progress()).map(|(stage, f)| (stage.to_string(), f));
        let mut spots = Vec::new();
        let action = welcome::page(ui, &self.welcome, loading, &mut spots);
        for (spot, rect) in spots {
            self.mark(ui, spot, rect);
        }
        match action {
            Some(Action::Open) => self.open_dialog(),
            Some(Action::Recent(path)) => self.open(path, None),
            Some(Action::Forget(path)) => self.prefs.prefs.forget(&path),
            Some(Action::Sample(which)) => self.open_sample(which),
            Some(Action::Calibrate) => {
                self.page = Page::Printer;
                self.calibrating = true;
            }
            Some(Action::Cancel) => {
                if let Some(j) = &self.load {
                    j.cancel.cancel();
                }
            }
            None => {}
        }
    }

    pub(super) fn open_sample(&mut self, which: Sample) {
        match welcome::sample(which) {
            Ok(path) => {
                self.page = Page::Preview;
                if which == Sample::Fails {
                    self.sim.switch(true);
                    self.sim.save();
                    self.page = Page::Check;
                }
                self.open(path, None);
            }
            Err(e) => self.tell("NO SAMPLE", format!("Couldn't write the sample to the disk: {e}.")),
        }
    }

    /// Asks at the first start how the user wants to work.
    pub(super) fn ask_first(&mut self, ctx: &egui::Context) {
        let Some(first) = &mut self.first else { return };
        if !welcome::first(ctx, first) {
            return;
        }
        let first = self.first.take().unwrap_or_default();
        let p = &mut self.prefs.prefs;
        (p.advanced, p.tips, p.welcomed) = (first.advanced, first.tips, true);
        if self.sim.config.printer.kinematics != first.printer {
            self.sim.config.printer.kinematics = first.printer;
            self.sim_changed(false);
        }
    }

    /// The elements a page of its own drew, for the tutorials.
    pub(super) fn mark_all(&mut self, ui: &Ui, spots: &[(Spot, egui::Rect)]) {
        spots.iter().for_each(|(spot, rect)| self.mark(ui, *spot, *rect));
    }
}
