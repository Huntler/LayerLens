//! Updating LayerLens from its releases on GitHub: look for a newer one, ask, download, check, install and restart.
//!
//! The engine is part of the program, so only a release of LayerLens is ever installed; the engine is looked up to say
//! which one comes with it. This module holds where the update stands; [`check`] talks to GitHub, [`fetch`] downloads,
//! [`install`] replaces the program, [`restart`] starts the new one and [`dialog`] asks.

pub mod check;
pub mod dialog;
pub mod fetch;
pub mod install;
pub mod restart;
#[cfg(test)]
pub mod testing;
mod unpack;

use std::sync::Arc;
use std::time::{Duration, Instant};

use layerlens_gcode::{Cancel, Progress};
use semver::Version;

use crate::jobs::Job;
use check::{ENGINE_REV, Engine, Release, Source, newer, version_of};
use dialog::{Answer, View};
use install::{Facts, Kind, Why};
pub use restart::{Launch, Restart};

/// The stage in which nothing can be cancelled any more.
const INSTALLING: &str = "INSTALLING";
/// So long the end of the program waits for an installation.
const INSTALL_END: Duration = Duration::from_secs(10 * 60);

type Repaint = Arc<dyn Fn() + Send + Sync>;

/// What one look at GitHub found.
#[derive(Debug)]
pub struct Found {
    pub release: Option<Release>,
    pub engine: Engine,
    pub kind: Kind,
}

/// A newer release, and what the dialog says about it.
#[derive(Clone, Debug)]
pub struct Offer {
    pub release: Release,
    pub kind: Kind,
    /// The version that runs now.
    pub running: Version,
    /// The change of the engine, in words.
    pub engine: String,
    /// A still newer engine that the release does not have.
    pub ahead: Option<String>,
    /// The size of the package, when LayerLens can install it.
    pub size: Option<u64>,
    /// Why it can't.
    pub manual: Option<&'static str>,
}

/// Where the update stands.
#[derive(Default)]
pub enum Phase {
    /// No question and nothing to do.
    #[default]
    Quiet,
    Offer,
    Working(Job<()>),
    Failed(String),
    /// Installed; an export or an optimizer run still goes on.
    Waiting,
    /// The window is closing, and this is started afterwards.
    Closing(Restart),
}

/// What the app has to do about an answer.
#[derive(Debug, PartialEq)]
pub enum Effect {
    None,
    Open(String),
    Skip(String),
}

pub struct State {
    pub launch: Launch,
    source: Source,
    /// Set by [`State::start`]; without it nothing is installed.
    facts: Option<Facts>,
    /// The running look at GitHub, and whether the user asked for it.
    check: Option<(Job<Found>, bool)>,
    /// What the last look found, for the settings.
    pub status: String,
    offer: Option<Offer>,
    pub phase: Phase,
    /// A version that is installed and runs from the next start.
    installed: Option<Version>,
    /// The window was asked to close during the installation.
    pub close_after: bool,
}

impl Default for State {
    fn default() -> Self {
        State {
            launch: Launch::default(),
            source: Source::github(),
            facts: None,
            check: None,
            status: String::new(),
            offer: None,
            phase: Phase::Quiet,
            installed: None,
            close_after: false,
        }
    }
}

/// The engine behind `current` in the release, in words.
fn engine_change(current: &str, in_release: Option<&str>) -> String {
    let current = current.trim();
    match in_release {
        None => "unknown".into(),
        Some(new) if new == current => "unchanged".into(),
        Some(new) => format!("{current} → {new}"),
    }
}

/// The sentence about an engine that is newer than what runs now and what the new release brings.
fn engine_ahead(current: &str, engine: &Engine, has_release: bool) -> Option<String> {
    let newest = engine.newest.as_ref()?;
    let current = version_of(current)?;
    let brought = engine.in_release.as_deref().and_then(version_of);
    // Without knowing what a new release brings, nothing can be said about it.
    if has_release && brought.is_none() {
        return None;
    }
    let best = brought.filter(|b| newer(b, &current)).unwrap_or(current);
    newer(newest, &best).then(|| format!("Engine v{newest} is out. It comes with a later LayerLens version."))
}

/// Asks GitHub. A failure of the engine does not hide a release.
fn look(source: &Source, facts: Option<&Facts>, running: &Version) -> Result<Found, String> {
    let release = source.newer_release(running)?;
    let engine = source.engine(ENGINE_REV, release.as_ref().map(|r| r.tag.as_str()));
    let kind = facts.map_or(Kind::Manual(Why::Unknown), |f| install::detect(f, install::writable));
    Ok(Found { release, engine, kind })
}

/// The package of `release` is downloaded, checked and put in the place of this installation.
fn update(source: &Source, offer: &Offer, progress: &dyn Progress, cancel: &Cancel) -> Result<(), String> {
    let Offer { release, kind, .. } = offer;
    let name = install::asset_name(kind, &release.version).ok_or("This installation can't update itself")?;
    let own = tempfile::tempdir().map_err(|e| format!("Couldn't make a temporary folder: {e}"))?;
    let folder = install::download_folder(kind).unwrap_or_else(|| own.path().to_path_buf());
    let package = fetch::download(source, release, &name, &folder, progress, cancel)?;
    if cancel.is_cancelled() {
        return Err("cancelled".into());
    }
    progress.report(INSTALLING, 1.0);
    install::install(kind, &package, &release.version, &install::run)
}

impl State {
    /// The start of the window: remembers how this program was installed, removes what an earlier update left and,
    /// if wanted, looks for a new version. Only the real app calls it.
    pub fn start(&mut self, wanted: bool, repaint: Repaint) {
        self.facts = Facts::here();
        if let Some(facts) = &self.facts {
            install::clean_up(&install::detect(facts, |_| true));
        }
        if wanted {
            self.start_check(false, repaint);
        }
    }

    /// The version that counts: the installed one, or else the running one.
    fn running(&self) -> Option<Version> {
        self.installed.clone().or_else(|| Version::parse(env!("CARGO_PKG_VERSION")).ok())
    }

    /// Looks for a new version; `manual` when the user asked.
    pub fn start_check(&mut self, manual: bool, repaint: Repaint) {
        if manual {
            self.status = "Looking…".into();
        }
        if let Some((_, asked)) = &mut self.check {
            *asked |= manual;
            return;
        }
        let Some(running) = self.running() else { return };
        let (source, facts) = (self.source.clone(), self.facts.clone());
        let job = Job::spawn("LOOKING", move || repaint(), move |_, _| look(&source, facts.as_ref(), &running));
        self.check = Some((job, manual));
    }

    /// Takes the result of a look. True when the user asked for it and there is something to install.
    pub fn poll_check(&mut self, skipped: Option<&str>) -> bool {
        let Some((result, manual)) = self.check.as_ref().and_then(|(job, manual)| Some((job.take()?, *manual))) else {
            return false;
        };
        self.check = None;
        match result {
            Ok(found) => self.found(found, manual, skipped),
            Err(e) => {
                log::warn!("Couldn't look for updates: {e}.");
                if manual {
                    self.status = format!("Couldn't look for updates: {e}.");
                }
                false
            }
        }
    }

    /// Notes what was found, and asks about it unless the user skipped that version before.
    fn found(&mut self, found: Found, manual: bool, skipped: Option<&str>) -> bool {
        // Not while another step of an update goes on.
        if !matches!(self.phase, Phase::Quiet | Phase::Offer) {
            return false;
        }
        let Found { release, engine, kind } = found;
        let current = ENGINE_REV.trim();
        let ahead = engine_ahead(current, &engine, release.is_some());
        let unknown = if engine.failed { " The engine couldn't be checked." } else { "" };
        let extra = ahead.as_ref().map_or(unknown.to_string(), |a| format!(" {a}"));
        let (Some(release), Some(running)) = (release, self.running()) else {
            self.status = match &self.installed {
                Some(v) => format!("Version {v} is installed. It runs from the next start.{extra}"),
                None => format!("You have the latest version.{extra}"),
            };
            return false;
        };
        self.status = format!("Version {} is available.{extra}", release.version);
        if !manual && skipped == Some(release.version.to_string().as_str()) {
            return false;
        }
        let name = install::asset_name(&kind, &release.version);
        let size = name.as_deref().and_then(|n| fetch::asset(&release, n)).map(|a| a.size);
        let complete = size.is_some() && fetch::asset(&release, fetch::SUMS).is_some();
        let manual_why = match &kind {
            Kind::Manual(why) => Some(why.text()),
            _ if !complete => Some("This release has no package for this installation. Get it from the download page."),
            _ => None,
        };
        let engine = engine_change(current, engine.in_release.as_deref());
        let size = size.filter(|_| manual_why.is_none());
        self.offer = Some(Offer { release, kind, running, engine, ahead, size, manual: manual_why });
        self.phase = Phase::Offer;
        manual
    }

    /// A dialog is wanted.
    pub fn shows(&self) -> bool {
        matches!(self.phase, Phase::Offer | Phase::Working(_) | Phase::Failed(_) | Phase::Waiting)
    }

    /// Whether the program is being replaced right now.
    pub fn installing(&self) -> bool {
        matches!(&self.phase, Phase::Working(job) if job.progress().0 == INSTALLING)
    }

    /// What the dialog shows.
    pub fn view(&self) -> Option<View<'_>> {
        Some(match &self.phase {
            Phase::Offer => View::Offer(self.offer.as_ref()?),
            Phase::Working(job) => {
                let (stage, fraction) = job.progress();
                let cancel = stage != INSTALLING && !job.cancel.is_cancelled();
                let stage = if job.cancel.is_cancelled() && stage != INSTALLING { "CANCELLING".into() } else { stage };
                View::Working { stage, fraction, cancel }
            }
            Phase::Failed(why) => View::Failed(why),
            Phase::Waiting => View::Waiting,
            Phase::Quiet | Phase::Closing(_) => return None,
        })
    }

    /// Acts on an answer of the dialog.
    pub fn answer(&mut self, answer: Answer, repaint: Repaint) -> Effect {
        match answer {
            Answer::Update | Answer::Retry => self.begin(repaint),
            Answer::Later => self.phase = Phase::Quiet,
            Answer::Skip => {
                self.phase = Phase::Quiet;
                if let Some(offer) = &self.offer {
                    return Effect::Skip(offer.release.version.to_string());
                }
            }
            Answer::Cancel => {
                if let Phase::Working(job) = &self.phase {
                    job.cancel.cancel();
                }
            }
            Answer::OpenPage => {
                if let Some(offer) = &self.offer {
                    let page = offer.release.page.clone();
                    if matches!(self.phase, Phase::Offer) {
                        self.phase = Phase::Quiet;
                    }
                    return Effect::Open(page);
                }
            }
        }
        Effect::None
    }

    fn begin(&mut self, repaint: Repaint) {
        let Some(offer) = self.offer.clone() else { return };
        self.close_after = false;
        let source = self.source.clone();
        let work = move |progress: &dyn Progress, cancel: &Cancel| update(&source, &offer, progress, cancel);
        self.phase = Phase::Working(Job::spawn(fetch::DOWNLOADING, move || repaint(), work));
    }

    /// Takes the result of the installation. A restart is then waiting, unless the user took back the wish for it.
    pub fn poll_install(&mut self) {
        let Phase::Working(job) = &self.phase else { return };
        let Some(result) = job.take() else { return };
        let cancelled = job.cancel.is_cancelled();
        self.phase = match result {
            Ok(()) => self.done(cancelled),
            Err(e) if e == "cancelled" => Phase::Quiet,
            Err(e) => {
                log::warn!("The update failed: {e}.");
                Phase::Failed(e)
            }
        };
    }

    fn done(&mut self, cancelled: bool) -> Phase {
        self.installed = self.offer.as_ref().map(|o| o.release.version.clone());
        if let Some(v) = &self.installed {
            self.status = format!("Version {v} is installed. It runs from the next start.");
        }
        if cancelled { Phase::Quiet } else { Phase::Waiting }
    }

    /// The restart of the installed version, with `open` in it.
    pub fn restart(&self, open: Option<&std::path::Path>) -> Option<Restart> {
        Restart::new(&self.offer.as_ref()?.kind, &self.launch, open)
    }

    /// Drops a restart that is due. True when there was one.
    pub fn cancel_restart(&mut self) -> bool {
        let due = matches!(self.phase, Phase::Waiting | Phase::Closing(_));
        if due {
            self.phase = Phase::Quiet;
        }
        due
    }

    /// The restart to do now that the window is gone.
    pub fn take_restart(&mut self) -> Option<Restart> {
        match std::mem::take(&mut self.phase) {
            Phase::Closing(restart) => Some(restart),
            other => {
                self.phase = other;
                None
            }
        }
    }

    /// The end of the program: a download is cancelled, an installation is finished first.
    pub fn stop(&self, until: Instant) {
        if let Phase::Working(job) = &self.phase {
            job.stop(if self.installing() { Instant::now() + INSTALL_END } else { until });
        }
    }
}

#[cfg(test)]
impl State {
    /// As after an installation of the Linux tree, for the tests of the app.
    pub fn installed_for_test(&mut self) {
        let release = Release { version: Version::new(9, 0, 0), tag: "v9.0.0".into(), notes: String::new(), page: String::new(), assets: Vec::new() };
        let kind = Kind::Tree { prefix: "/nonexistent".into(), unpacked: false };
        let running = Version::new(0, 1, 0);
        self.offer = Some(Offer { release, kind, running, engine: "unchanged".into(), ahead: None, size: Some(1), manual: None });
        self.phase = Phase::Waiting;
    }
}

#[cfg(test)]
mod tests;
