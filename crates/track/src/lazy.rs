//! The worker that starts only when the first job arrives, for the two shells to hold. Until
//! then nothing runs for a person who never signs in: no thread, no database, no listener.

use crate::worker::{Event, Job, Worker, WorkerConfig};
use std::sync::Arc;

pub struct Lazy {
    make: Box<dyn Fn() -> WorkerConfig + Send>,
    events: Arc<dyn Fn(Event) + Send + Sync>,
    worker: Option<Worker>,
}

impl Lazy {
    /// Starts nothing. `make` builds the worker's settings when (and only when) it is needed.
    pub fn new(make: impl Fn() -> WorkerConfig + Send + 'static, events: Arc<dyn Fn(Event) + Send + Sync>) -> Lazy {
        Lazy { make: Box::new(make), events, worker: None }
    }

    /// Whether the worker thread has been started.
    pub fn running(&self) -> bool {
        self.worker.is_some()
    }

    /// Hands the job over, starting the worker first if this is the first one. A `Stop` with
    /// no worker running is dropped: nothing is started only to be stopped.
    pub fn send(&mut self, job: Job) {
        if self.worker.is_none() {
            if matches!(job, Job::Stop) {
                return;
            }
            let events = self.events.clone();
            self.worker = Some(Worker::spawn((self.make)(), move |e| events(e)));
        }
        if let Some(w) = self.worker.as_ref() {
            w.send(job);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::CountingNet;
    use crate::trackers::Platform;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn config(dir: &std::path::Path) -> WorkerConfig {
        WorkerConfig {
            data_dir: dir.to_path_buf(),
            db_path: dir.join("manga.db"),
            on: Platform::Desktop,
            net: Box::new(CountingNet::default()),
            clients: |_, _| None,
            clock: || 1_741_780_800_000,
            loopback_port: 0,
            loopback_wait: crate::loopback::LOOPBACK_WAIT,
            gate: None,
        }
    }

    #[test]
    fn a_lazy_worker_starts_on_its_first_job_and_not_before() {
        let dir = std::env::temp_dir().join(format!("holo-lazy-worker-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let d = dir.clone();
        let mut lazy = Lazy::new(
            move || {
                MADE.fetch_add(1, Ordering::SeqCst);
                config(&d)
            },
            Arc::new(|_e| {}),
        );
        assert!(!lazy.running());
        assert_eq!(MADE.load(Ordering::SeqCst), 0, "making it builds no settings");
        lazy.send(Job::Stop);
        assert!(!lazy.running(), "nothing is started only to be stopped");
        lazy.send(Job::Poke);
        assert!(lazy.running());
        lazy.send(Job::Poke);
        assert_eq!(MADE.load(Ordering::SeqCst), 1, "started once");
        drop(lazy);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
