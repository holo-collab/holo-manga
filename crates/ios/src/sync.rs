//! iOS wrapper around `holo_sync_client::Lazy`. Starts no thread unless sync is used.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use holo_sync_client::{Event, Lazy};
use manga_core::ui::AppCmd;

static WORKER: OnceLock<Mutex<Lazy>> = OnceLock::new();
static REPORTS: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());

pub fn init(data_dir: &Path, wake: Arc<dyn Fn() + Send + Sync>) {
    let dir = data_dir.to_path_buf();
    WORKER.get_or_init(|| {
        let emit = Arc::new(move |ev| {
            if let Ok(mut q) = REPORTS.lock() {
                q.push_back(ev);
            }
            wake();
        });
        Mutex::new(Lazy::new(dir.clone(), emit))
    });
}

pub fn handle(cmd: &AppCmd) -> bool {
    let AppCmd::Sync(job) = cmd else { return false };
    if let Some(Ok(w)) = WORKER.get().map(|m| m.lock()) {
        w.send(job.clone());
    }
    true
}

pub fn reports() -> Vec<Event> {
    REPORTS.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
}
