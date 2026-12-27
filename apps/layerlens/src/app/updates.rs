//! The app's side of an update: the dialog, what the settings ask for and the restart.

use egui::ViewportCommand;

use super::{App, StatusKind};
use crate::quit::Quit;
use crate::update::{self, Effect, Phase, dialog};

impl App {
    /// The user asked in the settings. Never without a window.
    pub(super) fn check_for_updates(&mut self) {
        if !self.headless {
            self.update.start_check(true, self.repaint.clone());
        }
    }

    /// Takes what the update's threads found, and restarts when that is due.
    pub(super) fn poll_update(&mut self, ctx: &egui::Context) {
        if self.update.poll_check(self.prefs.prefs.skipped_update.as_deref()) {
            // The dialog waits for the settings window.
            self.settings_open = false;
        }
        self.update.poll_install();
        self.restart_when_idle(ctx);
    }

    /// Closes the window for the restart once no export and no optimizer run would be lost.
    fn restart_when_idle(&mut self, ctx: &egui::Context) {
        let busy = self.export.is_some() || self.optimize.job.is_some() || self.quit != Quit::No;
        if !matches!(self.update.phase, Phase::Waiting) || busy {
            return;
        }
        // The window was closed during the installation: it only has to end.
        if std::mem::take(&mut self.update.close_after) {
            self.update.cancel_restart();
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if self.optimize.found.is_some() && self.optimize.saved.is_none() {
            self.update.cancel_restart();
            let text = "The new version runs from the next start. Save the result of the optimizer first.";
            self.notice = Some(["UPDATE INSTALLED".into(), text.into()]);
        } else if let Some(restart) = self.update.restart(self.current_path.as_deref()) {
            self.update.phase = Phase::Closing(restart);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// Drops a restart that the user's CANCEL to quitting speaks against.
    pub(super) fn keep_running(&mut self) {
        if self.update.cancel_restart() {
            self.status = (StatusKind::Ready, "UPDATE INSTALLED".into(), "The new version runs from the next start.".into());
        }
    }

    /// The dialog of the update. It waits while `asking`: another question has to be answered first.
    pub(super) fn show_update(&mut self, ctx: &egui::Context, asking: bool) {
        if asking {
            return;
        }
        let Some(view) = self.update.view() else { return };
        let Some(answer) = dialog::popup(ctx, &view) else { return };
        match self.update.answer(answer, self.repaint.clone()) {
            Effect::Open(page) => ctx.open_url(egui::OpenUrl::new_tab(page)),
            Effect::Skip(version) => self.prefs.prefs.skipped_update = Some(version),
            Effect::None => {}
        }
    }

    /// The new program to start, now that this one has ended.
    pub fn take_restart(&mut self) -> Option<update::Restart> {
        self.update.take_restart()
    }
}
