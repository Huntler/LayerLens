//! The columns of the CHECK and IMPROVE pages, and where they lead.

use egui::Ui;

use super::{App, Page};
use crate::tour::Spot;
use crate::{inspect, optimize, prefs, theme};

impl App {
    pub(super) fn left_inspect(&mut self, ui: &mut Ui) {
        let found = self.inspection();
        let status = inspect::Status {
            loaded: self.doc.is_some(),
            simulated: self.sim.is_on(),
            busy: self.load.is_some() || self.rebuild.is_some() || self.assembly.job.is_some(),
            assembly: self.doc.as_ref().and_then(|d| d.assembly.as_ref()).map(|_| self.assembly.shown),
            calibrated: self.prefs.prefs.calibrated.map(|then| prefs::ago(then, prefs::now())),
            progress: self.building(),
        };
        let advanced = self.advanced();
        let improvable = self.doc.as_ref().is_some_and(|d| d.improvable);
        let checked = found.is_some() && status.simulated;
        let (mut next, mut switch) = (None, false);
        let mut foot = |ui: &mut Ui| {
            if checked {
                let (title, text) = if improvable {
                    ("Improve this print", "Let LayerLens find better settings")
                } else {
                    ("Take a photo", "Light, lens and scene for a picture")
                };
                next = Some(theme::next(ui, title, text));
            }
            switch = App::mode_button(ui, advanced, false);
        };
        let action = inspect::panel(ui, &mut self.inspect, found.as_deref(), &status, advanced, &mut foot);
        for (spot, rect) in std::mem::take(&mut self.inspect.spots) {
            self.mark(ui, spot, rect);
        }
        if let Some(r) = next {
            self.mark(ui, Spot::Next, r.rect);
            if r.clicked() {
                self.page = if improvable { Page::Improve } else { Page::Photo };
            }
        }
        if switch {
            self.prefs.prefs.advanced = !advanced;
        }
        match action {
            Some(inspect::Action::Select(item)) => self.look_at(item),
            Some(inspect::Action::Step(by)) => self.look_further(by),
            Some(inspect::Action::TurnOnSimulation) => self.simulate(true),
            Some(inspect::Action::StopSimulation) => self.simulate(false),
            Some(inspect::Action::Calibrate) => (self.page, self.calibrating) = (Page::Printer, true),
            Some(inspect::Action::ShowAssembly) => self.show_assembly(true),
            None => {}
        }
    }

    pub(super) fn left_optimize(&mut self, ui: &mut Ui) {
        // Plain G-code can't be sliced again.
        let open = self.doc.as_ref().filter(|d| d.improvable).map(|d| (d.name.clone(), d.source.clone(), d.plate.unwrap_or(1)));
        let advanced = self.advanced();
        let mut switch = false;
        let action = optimize::panel(ui, &mut self.optimize, &open, advanced, &mut |ui| switch = App::mode_button(ui, advanced, false));
        for (spot, rect) in std::mem::take(&mut self.optimize.spots) {
            self.mark(ui, spot, rect);
        }
        if switch {
            self.prefs.prefs.advanced = !advanced;
        }
        match action {
            Some(optimize::Action::Choose) => self.choose_project(),
            Some(optimize::Action::Start) => {
                self.optimize.start(open, self.optimize.bambu(), &self.sim.config, self.repaint.clone());
            }
            Some(optimize::Action::Cancel) => {
                if let Some(j) = &self.optimize.job {
                    j.cancel.cancel();
                }
            }
            Some(optimize::Action::Save | optimize::Action::Open(_)) | None => {}
        }
    }
}
