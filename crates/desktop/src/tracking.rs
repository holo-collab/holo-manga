//! List-site tracking on the computer: the worker that sends updates and signs in, started
//! only when the first tracking command arrives, and the start-up that reads the account
//! files. Until someone signs in nothing here runs.

use crate::host::{Msg, Sender};
use holo_track::{Job, Lazy, Platform, UreqNet, WorkerConfig};
use manga_core::db::MangaDb;
use manga_core::ui::{AppCmd, AppState};
use std::path::Path;
use std::sync::Arc;

pub struct Tracking {
    worker: Lazy,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Tracking {
    /// Starts nothing: the worker is made on the first tracking command, with the sign-in
    /// listener on the registered port (it opens only while someone signs in).
    pub fn new(data: &Path, send: Sender, gate: Option<Arc<dyn holo_track::http::SourceGate>>) -> Tracking {
        let data = data.to_path_buf();
        let make = move || WorkerConfig {
            data_dir: data.clone(),
            db_path: data.join("manga.db"),
            on: Platform::Desktop,
            net: Box::new(UreqNet),
            clients: holo_track::client,
            clock: now_ms,
            loopback_port: holo_track::loopback::LOOPBACK_PORT,
            loopback_wait: holo_track::loopback::LOOPBACK_WAIT,
            gate: gate.clone(),
        };
        Tracking { worker: Lazy::new(make, Arc::new(move |e| send(Msg::Tracking(e)))) }
    }

    /// Whether the worker thread is running.
    pub fn running(&self) -> bool {
        self.worker.running()
    }

    /// Hands a job to the worker, starting it first if this is the first.
    pub fn send(&mut self, job: Job) {
        self.worker.send(job);
    }

    /// Handles a tracking command. False for every other command; `ScheduleTrackingJob` is the
    /// phone's and is taken and ignored.
    pub fn handle(&mut self, cmd: &AppCmd) -> bool {
        match cmd {
            AppCmd::Tracking(job) => self.send(job.clone()),
            AppCmd::ScheduleTrackingJob { .. } => {}
            _ => return false,
        }
        true
    }
}

/// At start: the app learns who is signed in by reading the account files. No thread, no
/// network.
pub fn start_up(state: &mut AppState, data: &Path, db: &MangaDb) {
    state.on_tracking_start(data, holo_track::clients::usable(Platform::Desktop), db);
}

#[cfg(test)]
mod tests {
    use super::*;
    use holo_track::accounts::{save_account, Account};
    use holo_track::Token;
    use std::path::PathBuf;
    use std::sync::Mutex;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("holo-desktop-tracking-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn quiet() -> Sender {
        Arc::new(|_m: Msg| {})
    }

    #[test]
    fn no_worker_runs_until_a_tracking_command_arrives() {
        let dir = temp("lazy");
        let mut t = Tracking::new(&dir, quiet(), None);
        assert!(!t.running(), "making it starts nothing");
        assert!(!t.handle(&AppCmd::ExitApp), "other commands are not its own");
        assert!(!t.running());
        assert!(t.handle(&AppCmd::ScheduleTrackingJob { on: true }), "the phone's job is taken and ignored");
        assert!(!t.running());
        assert!(t.handle(&AppCmd::Tracking(Job::Poke)));
        assert!(t.running(), "the first tracking command starts it");
        drop(t);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_up_reports_sign_in_from_the_files() {
        let db = MangaDb::open_in_memory().unwrap();
        // One account file: signed in, and still no thread.
        let dir = temp("signed");
        save_account(&dir, &Account { tracker: 2, token: Token::new("made-up".into()), renew: None, expires_ms: 0, expired: false, user: String::new(), client: None }).unwrap();
        let mut st = AppState::new(1.0);
        start_up(&mut st, &dir, &db);
        assert!(st.tracking_on());
        let t = Tracking::new(&dir, quiet(), None);
        assert!(!t.running());
        // An empty folder: not signed in.
        let empty = temp("empty");
        let mut st = AppState::new(1.0);
        start_up(&mut st, &empty, &db);
        assert!(!st.tracking_on());
        let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&empty));
    }

    #[test]
    fn the_listener_is_never_opened_by_starting_or_asking_for_nothing() {
        // Port 47821 is free to bind now, and stays free after a start with no sign-in.
        let dir = temp("port");
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        start_up(&mut st, &dir, &db);
        let mut t = Tracking::new(&dir, quiet(), None);
        t.handle(&AppCmd::Tracking(Job::Poke));
        let bind = std::net::TcpListener::bind(("127.0.0.1", holo_track::loopback::LOOPBACK_PORT));
        assert!(bind.is_ok(), "nothing listens before a sign-in: {:?}", bind.err());
        drop(bind);
        let _ = Mutex::new(0);
        drop(t);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
