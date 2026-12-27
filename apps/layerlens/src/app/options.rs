//! The settings window: what it shows of the app, and what its answers do.

use layerlens_render::{self as render, Camera, Light, Setting};

use super::{App, Page, library_path};
use crate::dialogs::{Kind, Purpose};
use crate::settings::{self, Action, Model};

impl App {
    pub(super) fn show_settings(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let stats = self.stats();
        let downgrade = self.doc.as_ref().and_then(|d| d.volume.downgrade.clone());
        let info = self.rs.adapter.get_info();
        let graphics = format!("{} · {}", info.name, info.backend);
        let folder = library_path().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let budget = render::budget(&self.rs.device);
        let model = Model {
            prefs: &mut self.prefs.prefs,
            resolution: self.resolution,
            custom_mm: &mut self.custom_r,
            nozzle: self.doc.as_ref().map_or(0.4, |d| d.paths.nozzle()),
            budget_bytes: budget.max_bytes,
            downgrade: downgrade.as_deref(),
            simulation: self.sim.is_on(),
            method: self.sim.config.method,
            filaments: self.library.filaments.len(),
            library_unsaved: self.lib_dirty,
            folder: folder.as_deref(),
            graphics: &graphics,
            stats: &stats,
            update_status: &self.update.status,
        };
        for action in settings::show(ctx, &mut self.settings, model) {
            self.settings_action(action);
        }
    }

    fn settings_action(&mut self, action: Action) {
        match action {
            Action::SetResolution(r) => self.set_detail(r),
            Action::SwitchSimulation(on) => self.simulate(on),
            Action::SetMethod(method) => {
                self.sim.config.method = method;
                self.sim_changed(false);
            }
            Action::OpenPrinter => self.page = Page::Printer,
            Action::OpenLibrary => self.page = Page::Filaments,
            Action::Import => self.import_dialog(),
            Action::ExportAll => self.ask(Purpose::ExportAll, Kind::Save, ("Filaments", &["toml"]), Some("filaments.toml".into())),
            Action::ResetCamera => self.reset_camera(),
            Action::ClearRecent => self.prefs.prefs.recent.clear(),
            Action::CheckUpdates => self.check_for_updates(),
            Action::Close => self.settings_open = false,
        }
    }

    /// Scene, camera, light and lens as they came.
    fn reset_camera(&mut self) {
        let first = self.catalog.get("studio").or_else(|| self.catalog.all().first().cloned());
        self.setting = first.map(Setting::new).unwrap_or_default();
        self.light = Light::default();
        self.reset_view();
        self.push_setting();
    }

    /// The camera back to where it sees everything.
    pub(super) fn reset_view(&mut self) {
        self.camera = match &self.doc {
            Some(doc) if !self.assembly.shown => Camera::hero(&doc.scene),
            _ => Camera::hero_for(&self.setting.def),
        };
    }
}
