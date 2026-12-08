//! The thread that saves a library check's answers and reads the library lists for the
//! drawing thread, with its own connection to the database (see `manga_core::ui`'s
//! `ui_check_writes`). Measured on phones, that work cost 2-37 ms per answer and 60-117 ms
//! every 1.5 s on the drawing thread, so lists stopped gliding for whole refreshes during a check.

use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};

use manga_core::db::MangaDb;
use manga_core::ui::{read_library, save_check_answer, AppCmd};

use crate::{send, Msg};

static JOBS: OnceLock<Mutex<Sender<AppCmd>>> = OnceLock::new();

/// Opens the second connection and starts the thread. False when the database could not be
/// opened again: the drawing thread then keeps doing this work itself, as before.
pub(crate) fn start(db_path: &Path) -> bool {
    if JOBS.get().is_some() {
        return true;
    }
    let db = match MangaDb::open(db_path) {
        Ok(db) => db,
        Err(e) => {
            log::error!("check writer: cannot open the database: {e}");
            return false;
        }
    };
    let (tx, rx) = mpsc::channel::<AppCmd>();
    let spawned = std::thread::Builder::new().name("holo-check-writer".into()).spawn(move || {
        // In order: a read asked after a save sees it.
        for job in rx {
            match job {
                AppCmd::SaveCheckAnswer(a) => send(Msg::CheckSaved(save_check_answer(&db, a))),
                AppCmd::ReadLibrary(ask) => send(Msg::LibraryRead(read_library(&db, &ask))),
                _ => {}
            }
        }
    });
    if spawned.is_err() {
        return false;
    }
    JOBS.set(Mutex::new(tx)).is_ok()
}

/// Takes the commands this thread runs; gives back every other one.
pub(crate) fn take(cmd: AppCmd) -> Option<AppCmd> {
    match cmd {
        AppCmd::SaveCheckAnswer(_) | AppCmd::ReadLibrary(_) => {
            match JOBS.get() {
                Some(tx) => {
                    if tx.lock().unwrap().send(cmd).is_err() {
                        log::error!("check writer: the thread is gone, a save or read was dropped");
                    }
                }
                None => log::error!("check writer: not started, a save or read was dropped"),
            }
            None
        }
        other => Some(other),
    }
}
