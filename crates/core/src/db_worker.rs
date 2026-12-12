//! Dedicated background SQLite worker so check saves and whole-library reads
//! never block the drawing thread.

use std::path::Path;
use std::sync::mpsc::{self, Sender};

use crate::db::MangaDb;
use crate::ui::{read_library, save_check_answer, AppCmd, CheckSaved, LibraryRead};

/// Reply from the background DB worker back to the platform event loop.
pub enum DbReply {
    CheckSaved(CheckSaved),
    LibraryRead(LibraryRead),
}

/// Runs `SaveCheckAnswer` and `ReadLibrary` sequentially on a dedicated worker thread.
pub struct DbWorker {
    tx: Sender<AppCmd>,
}

impl DbWorker {
    /// Opens a second SQLite connection to `db_path` and spawns the worker thread.
    pub fn start(db_path: &Path, send: impl Fn(DbReply) + Send + 'static) -> Option<Self> {
        let db = match MangaDb::open(db_path) {
            Ok(db) => db,
            Err(e) => {
                log::error!("db worker: cannot open the database: {e}");
                return None;
            }
        };
        let (tx, rx) = mpsc::channel::<AppCmd>();
        let spawned = std::thread::Builder::new().name("holo-db-worker".into()).spawn(move || {
            // Execute in FIFO order so any ReadLibrary queued after a save observes it.
            for job in rx {
                match job {
                    AppCmd::SaveCheckAnswer(a) => send(DbReply::CheckSaved(save_check_answer(&db, a))),
                    AppCmd::ReadLibrary(ask) => send(DbReply::LibraryRead(read_library(&db, &ask))),
                    _ => {}
                }
            }
        });
        spawned.ok().map(|_| Self { tx })
    }

    /// Dispatches `SaveCheckAnswer` and `ReadLibrary` off-thread; returns other commands unchanged.
    pub fn take(&self, cmd: AppCmd) -> Option<AppCmd> {
        match cmd {
            AppCmd::SaveCheckAnswer(_) | AppCmd::ReadLibrary(_) => {
                if self.tx.send(cmd).is_err() {
                    log::error!("db worker: channel closed, save or read dropped");
                }
                None
            }
            other => Some(other),
        }
    }
}
