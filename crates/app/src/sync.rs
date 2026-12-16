//! Android wrapper around `holo_sync_client::Lazy`. Starts no thread unless sync is used.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use holo_sync_client::Lazy;
use manga_core::ui::AppCmd;

use crate::{Msg, send};

static WORKER: OnceLock<Mutex<Lazy>> = OnceLock::new();

pub fn init(data_dir: &Path) {
    let dir = data_dir.to_path_buf();
    WORKER.get_or_init(|| {
        Mutex::new(Lazy::new(dir.clone(), Arc::new(|ev| send(Msg::Sync(ev)))))
    });
}

pub fn handle(cmd: &AppCmd) -> bool {
    let AppCmd::Sync(job) = cmd else { return false };
    if let Some(w) = WORKER.get()
        && let Ok(w) = w.lock()
    {
        w.send(job.clone());
    }
    true
}
