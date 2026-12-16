//! Desktop wrapper around `holo_sync_client::Lazy`. Starts no thread unless sync is used.

use std::path::Path;
use std::sync::Arc;

use holo_sync_client::{Job, Lazy};
use manga_core::db::MangaDb;
use manga_core::ui::{AppCmd, AppState};

use crate::host::{Msg, Sender};

pub struct SyncWorker {
    worker: Lazy,
}

impl SyncWorker {
    pub fn new(data: &Path, send: Sender) -> Self {
        let emit = Arc::new(move |ev| send(Msg::Sync(ev)));
        Self {
            worker: Lazy::new(data.to_path_buf(), emit),
        }
    }

    pub fn send(&mut self, job: Job) {
        self.worker.send(job);
    }

    pub fn handle(&mut self, cmd: &AppCmd) -> bool {
        let AppCmd::Sync(job) = cmd else { return false };
        self.send(job.clone());
        true
    }
}

pub fn start_up(state: &mut AppState, db: &MangaDb) {
    state.sync_startup_probe(db);
}
