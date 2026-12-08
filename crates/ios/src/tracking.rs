//! List-site tracking on iPhone: the worker that signs in and sends updates, made on the first
//! tracking command (a person who never signs in has no thread), its reports queued for the
//! frame loop, and the test for the links a sign-in comes back as (`holomanga://<site>-auth` for
//! most sites, `dev.mangareader.app:/comick-auth` for Comick). There is no listener on a phone.

use holo_track::{Lazy, Platform, UreqNet, WorkerConfig};
use manga_core::ui::AppCmd;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

static WORKER: OnceLock<Mutex<Lazy>> = OnceLock::new();
static REPORTS: Mutex<VecDeque<holo_track::Event>> = Mutex::new(VecDeque::new());

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Makes the worker's holder once the app knows its folder. Starts nothing. `wake` asks the loop for a frame when a report is waiting.
pub fn init(data_dir: &Path, wake: Arc<dyn Fn() + Send + Sync>) {
    let data: PathBuf = data_dir.to_path_buf();
    WORKER.get_or_init(|| {
        let make = move || WorkerConfig {
            data_dir: data.clone(),
            db_path: data.join("manga.db"),
            on: Platform::Phone,
            net: Box::new(UreqNet),
            clients: holo_track::client,
            clock: now_ms,
            loopback_port: 0,
            loopback_wait: holo_track::loopback::LOOPBACK_WAIT,
            // Self-hosted sites go through an extension; there is no way yet on iPhone.
            gate: None,
        };
        Mutex::new(Lazy::new(
            make,
            Arc::new(move |e| {
                if let Ok(mut q) = REPORTS.lock() {
                    q.push_back(e);
                }
                wake();
            }),
        ))
    });
}

/// Handles a tracking command. False for every other command. The phone's background job is not
/// scheduled here (nothing wakes the app later), so that command is taken and dropped.
pub fn handle(cmd: &AppCmd) -> bool {
    match cmd {
        AppCmd::Tracking(job) => {
            if let Some(Ok(mut w)) = WORKER.get().map(|w| w.lock()) {
                w.send(job.clone());
            }
            true
        }
        AppCmd::ScheduleTrackingJob { .. } => true,
        _ => false,
    }
}

/// What the worker reported since the last look.
pub fn reports() -> Vec<holo_track::Event> {
    REPORTS.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
}

/// The address as the tracking code registered it. iOS hands a link of the form `scheme:/path`
/// over as `scheme:///path`, so Comick's return (`dev.mangareader.app:/comick-auth`) arrives with
/// two more slashes than the sign-in expects.
pub fn normalize_return(url: &str) -> String {
    const COMICK: &str = "dev.mangareader.app:";
    let head = url.get(..COMICK.len()).filter(|h| h.eq_ignore_ascii_case(COMICK));
    match (head, url.get(COMICK.len()..)) {
        (Some(_), Some(rest)) if rest.starts_with("///") => format!("{COMICK}{}", &rest[2..]),
        _ => url.to_string(),
    }
}

/// Whether a link the phone was opened with is a sign-in coming back: one of the registered
/// return addresses' schemes. Anything else is not the tracking code's to read.
pub fn is_return(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("holomanga://") || lower.starts_with("dev.mangareader.app:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registered_return_addresses_are_recognised_and_others_are_not() {
        assert!(is_return("holomanga://anilist-auth?code=x"));
        assert!(is_return("HoloManga://hikka-auth?reference=r"));
        assert!(is_return("dev.mangareader.app:/comick-auth?code=x&state=y"));
        assert!(!is_return("https://example.com/holomanga://"));
        assert!(!is_return("file:///private/var/mobile/x.tachibk"));
        // Every return address the tracking code registers for a phone is one this recognises.
        for (_, address) in holo_track::clients::redirects() {
            if !address.starts_with("http://") {
                assert!(is_return(address), "{address}");
            }
        }
    }

    #[test]
    fn comicks_return_is_given_back_the_shape_it_was_registered_in() {
        assert_eq!(normalize_return("dev.mangareader.app:///comick-auth?code=x&state=y"), "dev.mangareader.app:/comick-auth?code=x&state=y");
        assert_eq!(normalize_return("dev.mangareader.app:/comick-auth?code=x"), "dev.mangareader.app:/comick-auth?code=x");
        assert_eq!(normalize_return("holomanga://hikka-auth?reference=r"), "holomanga://hikka-auth?reference=r");
        assert!(is_return(&normalize_return("dev.mangareader.app:///comick-auth")));
    }

    #[test]
    fn other_commands_are_not_trackings() {
        assert!(!handle(&AppCmd::Haptic));
        assert!(handle(&AppCmd::ScheduleTrackingJob { on: true }));
    }
}
