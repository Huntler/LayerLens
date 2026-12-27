//! The file dialogs. One of them stops whoever opens it until the user has answered, so it runs on a thread of
//! its own and the window keeps drawing. The answer comes back through a channel.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

/// What a dialog was opened for, so that an answer is used for the right thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Open,
    SaveImage,
    SaveScene,
    Import,
    Export,
    /// The whole filament library.
    ExportAll,
    Project,
    SaveProject,
}

/// What the user may do in the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One file that is already there.
    Open,
    /// Several files at once.
    OpenMany,
    /// A file that is not there yet.
    Save,
}

/// One dialog to open.
pub struct Ask {
    pub purpose: Purpose,
    pub kind: Kind,
    /// The filters, each with a name and the file types behind it.
    pub filters: Vec<(&'static str, &'static [&'static str])>,
    /// The name the dialog starts with; only useful for saving.
    pub name: Option<String>,
}

/// The answer of a dialog: what it was for and the files it chose. Nothing when the user cancelled.
type Answer = Option<(Purpose, Vec<PathBuf>)>;

/// A dialog that was asked for: how long it is up, and where its answer comes from.
struct Running {
    /// True while the dialog is up. The thread clears it when it ends, also after a panic.
    up: Arc<AtomicBool>,
    /// The answer. A thread that died without one leaves the channel empty.
    done: mpsc::Receiver<Answer>,
}

/// Opens one dialog after the other, so that the app asks for the next one only when it is free.
#[derive(Default)]
pub struct Dialogs {
    /// The dialog that is up, or has just ended and waits to be taken.
    running: Option<Running>,
    /// The answer of a dialog that ran on the main thread, where no thread may take its place.
    answer: Option<(Purpose, Vec<PathBuf>)>,
}

impl Dialogs {
    /// Opens a dialog, unless one is open already. `repaint` is called when it closes.
    pub fn ask(&mut self, ask: Ask, repaint: Arc<dyn Fn() + Send + Sync>) {
        let (purpose, ask) = (ask.purpose, ask);
        self.start(purpose, repaint, move || real::show(&ask));
    }

    /// True while a dialog is up. One that was cancelled, or that broke, is not up.
    pub fn is_open(&self) -> bool {
        self.running.as_ref().is_some_and(|running| running.up.load(Ordering::Acquire))
    }

    /// The answer of a dialog that was closed; a cancelled one gives nothing.
    pub fn take(&mut self) -> Option<(Purpose, Vec<PathBuf>)> {
        if let Some(answer) = self.answer.take() {
            return Some(answer);
        }
        if self.is_open() {
            return None;
        }
        self.running.take().and_then(|running| running.done.try_recv().ok().flatten())
    }

    /// Starts `work`, which is the dialog, or a fake one in the tests, and waits for its answer.
    fn start(&mut self, purpose: Purpose, repaint: Arc<dyn Fn() + Send + Sync>, work: impl FnOnce() -> Vec<PathBuf> + Send + 'static) {
        if self.is_open() {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            // A dialog has to stay on the main thread there, so the window waits for it.
            let files = pick(work);
            self.answer = (!files.is_empty()).then_some((purpose, files));
            repaint();
        }
        #[cfg(not(target_os = "macos"))]
        {
            let (up, done) = (Arc::new(AtomicBool::new(true)), mpsc::channel::<Answer>());
            let (flag, sender, notify) = (up.clone(), done.0.clone(), repaint.clone());
            let start = std::thread::Builder::new().name("LayerLens dialog".into()).spawn(move || {
                let files = pick(work);
                let _ = sender.send((!files.is_empty()).then_some((purpose, files)));
                // The sender goes before the flag: an answer is never missed by a window that looks.
                drop(sender);
                flag.store(false, Ordering::Release);
                notify();
            });
            match start {
                // A thread that could not start is a dialog nobody sees: it counts as cancelled.
                Err(e) => {
                    log::warn!("Couldn't open the file dialog: {e}.");
                    repaint();
                }
                Ok(_) => self.running = Some(Running { up, done: done.1 }),
            }
        }
    }
}

/// Runs the dialog and gives back the files it chose; an empty list means the user cancelled. A dialog that
/// breaks gives an empty list as well, so that the window does not wait for it for ever.
fn pick(work: impl FnOnce() -> Vec<PathBuf>) -> Vec<PathBuf> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(files) => files,
        Err(_) => {
            log::warn!("The file dialog stopped before it was answered.");
            Vec::new()
        }
    }
}

/// The window itself. It is made here and nowhere else, so that the tests never need a display.
mod real {
    use std::path::PathBuf;

    use rfd::FileDialog;

    use super::{Ask, Kind};

    /// Shows the dialog and gives back the files it chose; nothing when the user cancelled.
    pub fn show(ask: &Ask) -> Vec<PathBuf> {
        let mut dialog = FileDialog::new();
        for (name, kinds) in ask.filters.iter().copied() {
            dialog = dialog.add_filter(name, kinds);
        }
        if let Some(name) = &ask.name {
            dialog = dialog.set_file_name(name);
        }
        match ask.kind {
            Kind::Open => dialog.pick_file().into_iter().collect(),
            Kind::OpenMany => dialog.pick_files().unwrap_or_default(),
            Kind::Save => dialog.save_file().into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    /// A `repaint` that counts, and the count, so that a test can wait for the dialog to close.
    fn signal() -> (Arc<dyn Fn() + Send + Sync>, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let shown = count.clone();
        let repaint = Arc::new(move || {
            shown.fetch_add(1, Ordering::Relaxed);
        });
        (repaint, count)
    }

    /// Waits for the repaint of a dialog that has closed.
    fn waited(count: &AtomicUsize) -> bool {
        for _ in 0..500 {
            if count.load(Ordering::Relaxed) > 0 {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// A dialog as the app would ask for one.
    fn ask(purpose: Purpose) -> Ask {
        Ask { purpose, kind: Kind::Open, filters: vec![("G-code", &["gcode", "3mf"])], name: None }
    }

    #[test]
    fn an_answer_comes_once_and_with_its_purpose() {
        let mut dialogs = Dialogs::default();
        let (repaint, painted) = signal();
        let path = std::env::temp_dir().join("layerlens-dialog.gcode");
        let wanted = path.clone();
        dialogs.start(Purpose::Import, repaint, move || vec![wanted]);
        assert!(waited(&painted), "the repaint comes");
        assert!(!dialogs.is_open());
        assert_eq!(dialogs.take(), Some((Purpose::Import, vec![path])));
        assert!(dialogs.take().is_none(), "the answer is gone");
        assert!(!dialogs.is_open());
    }

    /// On macOS the dialog runs where it was asked for, so nothing can be open while it waits.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_second_ask_while_one_is_open_is_ignored() {
        let mut dialogs = Dialogs::default();
        let (release, held) = mpsc::channel::<()>();
        let (repaint, painted) = signal();
        let path = std::env::temp_dir().join("layerlens-dialog-many.gcode");
        let wanted = path.clone();
        dialogs.start(Purpose::Open, repaint, move || {
            let _ = held.recv();
            vec![wanted]
        });
        assert!(dialogs.is_open());
        // A second one must not run at all.
        dialogs.start(Purpose::Export, Arc::new(|| {}), || panic!("only one dialog at a time"));
        assert!(dialogs.is_open());
        release.send(()).expect("the first dialog goes on");
        assert!(waited(&painted), "the repaint comes");
        assert_eq!(dialogs.take(), Some((Purpose::Open, vec![path])));
    }

    #[test]
    fn a_cancelled_and_a_broken_dialog_close_without_an_answer() {
        let mut dialogs = Dialogs::default();
        let (repaint, painted) = signal();
        dialogs.start(Purpose::SaveImage, repaint, Vec::new);
        assert!(waited(&painted), "the repaint comes");
        assert!(!dialogs.is_open());
        assert!(dialogs.take().is_none());

        let (repaint, painted) = signal();
        dialogs.start(Purpose::Export, repaint, || panic!("the dialog broke"));
        assert!(waited(&painted), "the repaint comes");
        assert!(!dialogs.is_open());
        assert!(dialogs.take().is_none());

        // After a cancel the next dialog still opens.
        let (repaint, painted) = signal();
        let path = std::env::temp_dir().join("layerlens-dialog-again.gcode");
        let wanted = path.clone();
        dialogs.start(Purpose::Project, repaint, move || vec![wanted]);
        assert!(waited(&painted), "the repaint comes");
        assert_eq!(dialogs.take(), Some((Purpose::Project, vec![path])));
    }
}
