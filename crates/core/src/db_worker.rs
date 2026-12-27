//! Dedicated background SQLite worker so check saves and whole-library reads
//! never block the drawing thread.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::mpsc::{self, Sender};

use crate::db::MangaDb;
use crate::ui::{read_library, save_check_answer, AppCmd, CheckAnswer, CheckSaved, LibraryRead, LibraryReadAsk};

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
            // Keep background SQLite I/O on efficiency cores so check saves and library reads never
            // inherit urgent-display priority or wake big/prime CPU clusters.
            #[cfg(any(target_os = "ios", target_os = "macos"))]
            {
                unsafe extern "C" {
                    fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
                }
                unsafe { let _ = pthread_set_qos_class_self_np(0x09, 0); } // QOS_CLASS_BACKGROUND
            }
            #[cfg(target_os = "android")]
            unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10); }
            #[cfg(windows)]
            {
                unsafe extern "system" {
                    fn GetCurrentThread() -> isize;
                    fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
                }
                unsafe { let _ = SetThreadPriority(GetCurrentThread(), -1); }
            }
            // Drain incoming commands so a pending ReadLibrary runs promptly after the current
            // SaveCheckAnswer instead of sitting behind a burst of 30+ queued check saves, while
            // still observing every save that was already processed before it.
            let mut saves: VecDeque<CheckAnswer> = VecDeque::new();
            let mut pending_read: Option<LibraryReadAsk> = None;
            let push_cmd = |cmd: AppCmd, saves: &mut VecDeque<CheckAnswer>, read: &mut Option<LibraryReadAsk>| match cmd {
                AppCmd::SaveCheckAnswer(a) => saves.push_back(a),
                AppCmd::ReadLibrary(ask) => {
                    let updates = ask.updates || read.as_ref().is_some_and(|prev| prev.updates);
                    *read = Some(LibraryReadAsk { updates, ..ask });
                }
                _ => {}
            };
            loop {
                if saves.is_empty() && pending_read.is_none() {
                    let Ok(cmd) = rx.recv() else { break };
                    push_cmd(cmd, &mut saves, &mut pending_read);
                }
                while let Ok(cmd) = rx.try_recv() {
                    push_cmd(cmd, &mut saves, &mut pending_read);
                }
                if let Some(ask) = pending_read.take() {
                    send(DbReply::LibraryRead(read_library(&db, &ask)));
                } else if let Some(a) = saves.pop_front() {
                    send(DbReply::CheckSaved(save_check_answer(&db, a)));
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
