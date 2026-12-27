//! Background work (loading, voxelising, exporting) with progress and cancellation.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use layerlens_gcode::{Cancel, Progress};

struct Shared<T> {
    stage: String,
    fraction: f32,
    result: Option<Result<T, String>>,
}

/// A poisoned lock is still good to use: every write to it is a single assignment. Skipping it would leave the
/// job without a result, and the progress on the screen forever.
fn lock<T>(shared: &Mutex<Shared<T>>) -> MutexGuard<'_, Shared<T>> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a panic said, as an error for the user.
pub fn panic_error(payload: Box<dyn std::any::Any + Send>) -> String {
    let text = payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(String::as_str));
    let text = text.unwrap_or("no message").trim_end_matches('.');
    format!("LayerLens ran into an internal error ({text})")
}

/// A job running on a worker thread.
pub struct Job<T> {
    shared: Arc<Mutex<Shared<T>>>,
    pub cancel: Cancel,
}

struct Reporter<T>(Arc<Mutex<Shared<T>>>);

impl<T: Send> Progress for Reporter<T> {
    fn report(&self, stage: &str, fraction: f32) {
        let mut s = lock(&self.0);
        s.stage = stage.to_string();
        s.fraction = fraction;
    }
}

impl<T: Send + 'static> Job<T> {
    /// Starts `work` on a thread; `repaint` is called when it finishes. A panic in `work` becomes its error.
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
            // Nothing `work` leaves half done is used again: an error throws its result away.
            let r = catch_unwind(AssertUnwindSafe(|| work(&rep, &c2))).unwrap_or_else(|p| Err(panic_error(p)));
            lock(&s2).result = Some(r);
            repaint();
        });
        Job { shared, cancel }
    }

    /// Runs `work` on the calling thread (for headless screenshots).
    pub fn run_now(label: &str, work: impl FnOnce(&dyn Progress, &Cancel) -> Result<T, String>) -> Job<T> {
        let shared = Arc::new(Mutex::new(Shared { stage: label.to_string(), fraction: 0.0, result: None }));
        let cancel = Cancel::new();
        let r = work(&Reporter(shared.clone()), &cancel);
        lock(&shared).result = Some(r);
        Job { shared, cancel }
    }

    /// Cancels the job and waits for its thread, but not beyond `until`. A thread that still uses the graphics card
    /// while the program ends would crash in the driver.
    pub fn stop(&self, until: Instant) {
        self.cancel.cancel();
        while Arc::strong_count(&self.shared) > 1 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Takes the result when the job is done.
    pub fn take(&self) -> Option<Result<T, String>> {
        lock(&self.shared).result.take()
    }

    /// Current stage and fraction.
    pub fn progress(&self) -> (String, f32) {
        let s = lock(&self.shared);
        (s.stage.clone(), s.fraction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn end(work: impl FnOnce(&dyn Progress, &Cancel) -> Result<u32, String> + Send + 'static) -> Result<u32, String> {
        let (tx, rx) = mpsc::channel();
        let job = Job::spawn("WORKING", move || _ = tx.send(()), work);
        rx.recv_timeout(Duration::from_secs(10)).expect("repaint is called");
        job.take().expect("a result")
    }

    #[test]
    fn a_panic_becomes_the_error_of_the_job() {
        assert_eq!(end(|_, _| Ok(7)), Ok(7));
        assert_eq!(end(|_, _| panic!("no layer {}.", 3)), Err("LayerLens ran into an internal error (no layer 3)".into()));
        assert_eq!(end(|_, _| panic!("plain")), Err("LayerLens ran into an internal error (plain)".into()));
    }

    #[test]
    fn a_poisoned_lock_does_not_hide_the_result() {
        let job = Job::run_now("WORKING", |_, _| Ok(1));
        let shared = job.shared.clone();
        let poison = std::thread::spawn(move || {
            let _held = shared.lock();
            panic!("while holding the lock");
        });
        assert!(poison.join().is_err() && job.shared.is_poisoned());
        assert_eq!((job.progress().0, job.take()), ("WORKING".to_string(), Some(Ok(1))));
    }

    #[test]
    fn stop_waits_for_the_thread() {
        let (done, finished) = mpsc::channel();
        let job = Job::spawn(
            "WAIT",
            || (),
            move |_, cancel| {
                while !cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                std::thread::sleep(Duration::from_millis(30));
                done.send(()).map_err(|e| e.to_string())
            },
        );
        job.stop(Instant::now() + Duration::from_secs(10));
        assert!(finished.try_recv().is_ok(), "the work has ended");
    }
}
