//! Background work (loading, voxelising, exporting) with progress and cancellation.

use std::sync::{Arc, Mutex};

use layerlens::gcode::{Cancel, Progress};

struct Shared<T> {
    stage: String,
    fraction: f32,
    result: Option<Result<T, String>>,
}

/// A job running on a worker thread.
pub struct Job<T> {
    shared: Arc<Mutex<Shared<T>>>,
    pub cancel: Cancel,
}

struct Reporter<T>(Arc<Mutex<Shared<T>>>);

impl<T: Send> Progress for Reporter<T> {
    fn report(&self, stage: &str, fraction: f32) {
        if let Ok(mut s) = self.0.lock() {
            s.stage = stage.to_string();
            s.fraction = fraction;
        }
    }
}

impl<T: Send + 'static> Job<T> {
    /// Starts `work` on a thread; `repaint` is called when it finishes.
    pub fn spawn(
        label: &str,
        repaint: impl Fn() + Send + 'static,
        work: impl FnOnce(&dyn Progress, &Cancel) -> Result<T, String> + Send + 'static,
    ) -> Job<T> {
        let shared = Arc::new(Mutex::new(Shared { stage: label.to_string(), fraction: 0.0, result: None }));
        let cancel = Cancel::new();
        let (s2, c2) = (shared.clone(), cancel.clone());
        std::thread::spawn(move || {
            let rep = Reporter(s2.clone());
            let r = work(&rep, &c2);
            if let Ok(mut s) = s2.lock() {
                s.result = Some(r);
            }
            repaint();
        });
        Job { shared, cancel }
    }

    /// Runs `work` on the calling thread (for headless screenshots).
    pub fn run_now(label: &str, work: impl FnOnce(&dyn Progress, &Cancel) -> Result<T, String>) -> Job<T> {
        let shared = Arc::new(Mutex::new(Shared { stage: label.to_string(), fraction: 0.0, result: None }));
        let cancel = Cancel::new();
        let r = work(&Reporter(shared.clone()), &cancel);
        if let Ok(mut s) = shared.lock() {
            s.result = Some(r);
        }
        Job { shared, cancel }
    }

    /// Takes the result when the job is done.
    pub fn take(&self) -> Option<Result<T, String>> {
        self.shared.lock().ok().and_then(|mut s| s.result.take())
    }

    /// Current stage and fraction.
    pub fn progress(&self) -> (String, f32) {
        self.shared.lock().map(|s| (s.stage.clone(), s.fraction)).unwrap_or_default()
    }
}
