//! Streams made of pieces (HLS), saved with the system's own downloader (`csrc/hls.m`). The
//! system keeps the pieces in a package it manages and goes on while the app is closed; the app
//! keeps, in the episode's folder, a note of where that package is (relative to the home folder).

use serde_json::Value;

#[cfg(target_os = "ios")]
mod sys {
    use std::ffi::{CString, c_char, c_int};
    unsafe extern "C" {
        fn hs_start(n: i64, url: *const c_char, headers: *const c_char, title: *const c_char, info: *const c_char, min_bps: i64) -> c_int;
        fn hs_list(dst: *mut c_char, cap: usize) -> c_int;
        fn hs_control(n: i64, what: c_int);
        fn hs_forget(n: i64);
        fn hs_home(dst: *mut c_char, cap: usize) -> c_int;
        fn hs_handle_events(block: *mut std::ffi::c_void);
        fn hs_events_ready() -> c_int;
        fn hs_events_waiting() -> c_int;
        fn hs_events_finish();
    }
    fn c(s: &str) -> CString {
        CString::new(s.replace('\0', "")).unwrap_or_default()
    }
    pub fn start(n: i64, url: &str, headers: &[(String, String)], title: &str, info: &str, min_bps: i64) -> i32 {
        let hs = headers.iter().map(|(k, v)| format!("{}: {}", k.replace(['\n', '\r'], " "), v.replace(['\n', '\r'], " "))).collect::<Vec<_>>().join("\n");
        unsafe { hs_start(n, c(url).as_ptr(), c(&hs).as_ptr(), c(title).as_ptr(), c(info).as_ptr(), min_bps) }
    }
    pub fn list() -> String {
        let mut b = vec![0 as c_char; 256 * 1024];
        unsafe { hs_list(b.as_mut_ptr(), b.len()) };
        unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned()
    }
    pub fn control(n: i64, what: i32) {
        unsafe { hs_control(n, what) }
    }
    pub fn forget(n: i64) {
        unsafe { hs_forget(n) }
    }
    pub fn handle_events(block: *mut std::ffi::c_void) {
        unsafe { hs_handle_events(block) }
    }
    pub fn events_ready() -> bool {
        unsafe { hs_events_ready() != 0 }
    }
    pub fn events_waiting() -> bool {
        unsafe { hs_events_waiting() != 0 }
    }
    pub fn events_finish() {
        unsafe { hs_events_finish() }
    }
    pub fn home() -> String {
        let mut b = vec![0 as c_char; 1024];
        unsafe { hs_home(b.as_mut_ptr(), b.len()) };
        unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned()
    }
}

#[cfg(not(target_os = "ios"))]
mod sys {
    pub fn start(_: i64, _: &str, _: &[(String, String)], _: &str, _: &str, _: i64) -> i32 {
        0
    }
    pub fn list() -> String {
        "[]".into()
    }
    pub fn control(_: i64, _: i32) {}
    pub fn forget(_: i64) {}
    pub fn handle_events(_: *mut std::ffi::c_void) {}
    pub fn events_ready() -> bool {
        false
    }
    pub fn events_waiting() -> bool {
        false
    }
    pub fn events_finish() {}
    pub fn home() -> String {
        std::env::var("HOME").unwrap_or_default()
    }
}

pub use sys::{events_finish, events_ready, events_waiting, forget, handle_events, home, list, start};

pub fn pause(n: i64) {
    sys::control(n, 0)
}
pub fn resume(n: i64) {
    sys::control(n, 1)
}
pub fn cancel(n: i64) {
    sys::control(n, 2)
}

/// One episode the system's downloader knows.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub n: i64,
    pub pct: f64,
    pub bytes: i64,
    /// Seconds of video saved so far.
    pub secs: f64,
    pub done: bool,
    pub err: String,
    /// The saved package, relative to the home folder (when it has finished).
    pub rel: String,
    /// The app's own note (`episode_note`).
    pub info: String,
}

pub fn parse_list(json: &str) -> Vec<Job> {
    let Ok(Value::Array(a)) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    a.iter()
        .map(|j| Job {
            n: j["n"].as_i64().unwrap_or(0),
            pct: j["pct"].as_f64().unwrap_or(0.0),
            bytes: j["bytes"].as_i64().unwrap_or(0),
            secs: j["secs"].as_f64().unwrap_or(0.0),
            done: j["done"].as_bool().unwrap_or(false),
            err: j["err"].as_str().unwrap_or("").to_string(),
            rel: j["rel"].as_str().unwrap_or("").to_string(),
            info: j["info"].as_str().unwrap_or("").to_string(),
        })
        .collect()
}

/// The note kept with a download: where the episode's folder is (under downloads), its title and its subtitle files.
pub fn episode_note(dir_rel: &str, title: &str, subs: &Value) -> String {
    serde_json::json!({"dir": dir_rel, "title": title, "subs": subs}).to_string()
}

/// The text of `episode.json` for a finished stream: the package's place, relative to the home folder.
pub fn episode_json(rel: &str, note: &Value) -> String {
    serde_json::json!({"hls": rel, "title": note["title"], "subtitles": note["subs"]}).to_string()
}

/// The size to show for a running stream, in KB: what has come, and a guess at the whole (negative means a guess).
pub fn progress_kb(pct: f64, bytes: i64) -> (i32, i32) {
    // The system gives no byte count for these downloads: the percent is shown as thousandths of a whole.
    if bytes == 0 && pct > 0.0 {
        return ((pct * 1000.0) as i32, 1000);
    }
    let done = (bytes / 1024) as i32;
    if pct > 0.01 && bytes > 0 { (done, -((bytes as f64 / pct / 1024.0) as i32).max(1)) } else { (done, 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_downloaders_list_is_read() {
        let j = parse_list(r#"[{"n":9,"pct":0.5,"bytes":2048,"done":false,"err":"","rel":"","info":"{}"},{"n":4,"pct":1,"bytes":1,"done":true,"err":"","rel":"Library/x/a.movpkg","info":"i"}]"#);
        assert_eq!((j.len(), j[0].n, j[0].done, j[1].rel.as_str()), (2, 9, false, "Library/x/a.movpkg"));
        assert!(parse_list("nope").is_empty());
    }

    #[test]
    fn the_note_and_the_episode_file_carry_what_the_player_needs() {
        let note: Value = serde_json::from_str(&episode_note("s7/m4/c9", "720p", &serde_json::json!([{"file": "sub0.vtt", "lang": "en"}]))).unwrap();
        assert_eq!(note["dir"], "s7/m4/c9");
        let doc: Value = serde_json::from_str(&episode_json("Library/a.movpkg", &note)).unwrap();
        assert_eq!((doc["hls"].as_str(), doc["title"].as_str(), doc["subtitles"][0]["file"].as_str()), (Some("Library/a.movpkg"), Some("720p"), Some("sub0.vtt")));
    }

    #[test]
    fn progress_shows_bytes_and_a_guessed_total() {
        assert_eq!(progress_kb(0.5, 10 * 1024 * 1024), (10240, -20480));
        assert_eq!(progress_kb(0.0, 0), (0, 0));
        assert_eq!(progress_kb(0.25, 0), (250, 1000));
    }
}
