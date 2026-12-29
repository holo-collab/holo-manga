//! Notifications, and the system's background tasks for the automatic library update and the
//! automatic backup (`csrc/bg.m`). The system decides when a task runs; this side only asks.

use std::time::{SystemTime, UNIX_EPOCH};

/// Which background task.
pub const UPDATE: i32 = 0;
pub const BACKUP: i32 = 1;
/// Short daytime `BGAppRefreshTask` (`$id.refresh`) for incremental library update chunks on battery.
pub const REFRESH: i32 = 2;
/// iOS 26+ user-initiated `BGContinuedProcessingTask` (`$id.update.continue.*`).
pub const CONTINUED: i32 = 3;

#[cfg(target_os = "ios")]
mod sys {
    use std::ffi::{CString, c_char, c_int};
    unsafe extern "C" {
        fn hb_register(cb: extern "C" fn(c_int));
        fn hb_schedule(kind: c_int, secs: f64, power: c_int) -> c_int;
        fn hb_cancel(kind: c_int);
        fn hb_pending() -> c_int;
        fn hb_finish(kind: c_int, ok: c_int);
        fn hb_continue_begin(title: *const c_char, subtitle: *const c_char, total: c_int) -> c_int;
        fn hb_continue_progress(done: c_int, total: c_int, title: *const c_char, subtitle: *const c_char);
        fn hb_continue_end(ok: c_int);
        fn hb_continue_active() -> c_int;
        fn hb_metered() -> c_int;
        fn hb_main_async(f: extern "C" fn());
        fn hn_status() -> c_int;
        fn hn_ask();
        fn hn_post(id: *const c_char, title: *const c_char, body: *const c_char);
        fn hn_post_quiet(id: *const c_char, title: *const c_char, body: *const c_char);
        fn hn_remove(id: *const c_char);
        fn hla_sync_airing(json: *const c_char);
    }
    fn c(s: &str) -> CString {
        CString::new(s.replace('\0', "")).unwrap_or_default()
    }
    pub fn register(cb: extern "C" fn(i32)) {
        unsafe { hb_register(cb) }
    }
    pub fn schedule(kind: i32, secs: f64, power: bool) -> i32 {
        unsafe { hb_schedule(kind, secs, power as c_int) }
    }
    pub fn cancel(kind: i32) {
        unsafe { hb_cancel(kind) }
    }
    pub fn pending() -> i32 {
        unsafe { hb_pending() }
    }
    pub fn finish(kind: i32, ok: bool) {
        unsafe { hb_finish(kind, ok as c_int) }
    }
    pub fn continue_begin(title: &str, subtitle: &str, total: usize) -> i32 {
        unsafe { hb_continue_begin(c(title).as_ptr(), c(subtitle).as_ptr(), total.min(i32::MAX as usize) as c_int) }
    }
    pub fn continue_progress(done: usize, total: usize, title: &str, subtitle: &str) {
        unsafe {
            hb_continue_progress(
                done.min(i32::MAX as usize) as c_int,
                total.min(i32::MAX as usize) as c_int,
                c(title).as_ptr(),
                c(subtitle).as_ptr(),
            )
        }
    }
    pub fn continue_end(ok: bool) {
        unsafe { hb_continue_end(ok as c_int) }
    }
    pub fn continue_active() -> bool {
        unsafe { hb_continue_active() != 0 }
    }
    pub fn metered() -> i32 {
        unsafe { hb_metered() }
    }
    pub fn main_async(f: extern "C" fn()) {
        unsafe { hb_main_async(f) }
    }
    pub fn status() -> i32 {
        unsafe { hn_status() }
    }
    pub fn ask() {
        unsafe { hn_ask() }
    }
    pub fn post(id: &str, title: &str, body: &str) {
        unsafe { hn_post(c(id).as_ptr(), c(title).as_ptr(), c(body).as_ptr()) }
    }
    pub fn post_quiet(id: &str, title: &str, body: &str) {
        unsafe { hn_post_quiet(c(id).as_ptr(), c(title).as_ptr(), c(body).as_ptr()) }
    }
    pub fn remove(id: &str) {
        unsafe { hn_remove(c(id).as_ptr()) }
    }
    pub fn sync_airing_alerts(json: &str) {
        unsafe { hla_sync_airing(c(json).as_ptr()) }
    }
}

#[cfg(not(target_os = "ios"))]
mod sys {
    pub fn schedule(_: i32, _: f64, _: bool) -> i32 {
        0
    }
    pub fn cancel(_: i32) {}
    pub fn pending() -> i32 {
        0
    }
    pub fn finish(_: i32, _: bool) {}
    pub fn continue_begin(_: &str, _: &str, _: usize) -> i32 {
        -1
    }
    pub fn continue_progress(_: usize, _: usize, _: &str, _: &str) {}
    pub fn continue_end(_: bool) {}
    pub fn continue_active() -> bool {
        false
    }
    pub fn metered() -> i32 {
        -1
    }
    pub fn main_async(f: extern "C" fn()) {
        f()
    }
    pub fn status() -> i32 {
        -1
    }
    pub fn ask() {}
    pub fn post(_: &str, _: &str, _: &str) {}
    pub fn post_quiet(_: &str, _: &str, _: &str) {}
    pub fn remove(_: &str) {}
    pub fn sync_airing_alerts(_: &str) {}
}

pub use sys::{cancel, continue_active, continue_begin, continue_end, continue_progress, finish, main_async, metered, pending, post, post_quiet, remove, status, sync_airing_alerts};

#[cfg(target_os = "ios")]
extern "C" fn on_task(kind: i32) {
    crate::app::background_task(kind);
}

/// Registers the task names (the system needs this before the app has finished launching).
#[cfg(target_os = "ios")]
pub fn register() {
    sys::register(on_task);
}

/// Asks the system to run `kind` after `hours`. Returns 0 when it was taken, or the system's error code.
pub fn schedule(kind: i32, hours: u32, charging: bool) -> i32 {
    sys::schedule(kind, hours as f64 * 3600.0, charging)
}

/// Asks the system to run `kind` no earlier than `secs` seconds from now.
pub fn schedule_in_secs(kind: i32, secs: f64, charging: bool) -> i32 {
    sys::schedule(kind, secs.max(60.0), charging)
}

static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Asks to show notifications, once a run (the system itself asks only the first time).
/// True when this call is the one that asked.
pub fn ask_once() -> bool {
    let first = !ASKED.swap(true, std::sync::atomic::Ordering::SeqCst);
    if first {
        sys::ask();
    }
    first
}

/// Decides when the system's notification question may come. It comes the first time the person starts
/// something that needs it (a download, a translation, a library check, a schedule switched on), never
/// because of what the app does by itself: the schedules it announces at start, or a check that came due.
#[derive(Default)]
pub struct AskGate {
    /// Schedule announcements at start still to let pass without asking.
    quiet_schedules: u8,
    /// The next library check began by itself.
    quiet_check: bool,
}

impl AskGate {
    /// The app is about to announce its two schedules (update, backup) as it starts.
    pub fn announcing(&mut self) {
        self.quiet_schedules = 2;
    }

    /// A check is about to begin without the person asking (it came due, or the system woke the app).
    pub fn check_by_itself(&mut self) {
        self.quiet_check = true;
    }

    /// True when `cmd` is a reason to show the system's question.
    pub fn wants(&mut self, cmd: &manga_core::ui::AppCmd) -> bool {
        use manga_core::ui::AppCmd as C;
        match cmd {
            C::LibraryUpdateProgress { done: 0, .. } => !std::mem::take(&mut self.quiet_check),
            C::DownloadChapter { .. } | C::DownloadEpisode { .. } | C::TranslateChapter { .. } => true,
            C::ScheduleAutoUpdate { hours, .. } | C::ScheduleAutoBackup { hours, .. } => {
                let quiet = self.quiet_schedules > 0;
                self.quiet_schedules = self.quiet_schedules.saturating_sub(1);
                *hours > 0 && !quiet
            }
            _ => false,
        }
    }
}

pub fn now_s() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Local time (year, month, day, hour, minute) of `unix_s`, for naming a backup file.
#[allow(non_camel_case_types)]
pub fn local_time(unix_s: i64) -> (i32, u32, u32, u32, u32) {
    #[repr(C)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        wday: i32,
        yday: i32,
        isdst: i32,
        gmtoff: i64,
        zone: *const std::ffi::c_char,
    }
    unsafe extern "C" {
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let mut tm = Tm { sec: 0, min: 0, hour: 0, mday: 0, mon: 0, year: 0, wday: 0, yday: 0, isdst: 0, gmtoff: 0, zone: std::ptr::null() };
    unsafe { localtime_r(&unix_s, &mut tm) };
    (tm.year + 1900, (tm.mon + 1) as u32, tm.mday as u32, tm.hour as u32, tm.min as u32)
}

/// In-progress library update notification (title, body).
pub fn update_progress_text(st: &manga_core::ui::AppState, done: usize, total: usize, title: &str, anime: bool) -> (String, String) {
    let head = (if anime { st.tr("Updating anime") } else { st.tr("Updating library") }).to_string();
    let body = if total > 0 && !title.is_empty() {
        manga_core::i18n::interpolate(st.tr("{done} of {total} · {title}"), &[("done", &done.to_string()), ("total", &total.to_string()), ("title", title)])
    } else if total > 0 {
        manga_core::i18n::interpolate(st.tr("{done} of {total}"), &[("done", &done.to_string()), ("total", &total.to_string())])
    } else {
        st.tr("Checking...").into()
    };
    (head, body)
}

/// The finished library check as a notification (title, text), or None when there is nothing to say.
/// Same words as the Android notification.
pub fn update_text(st: &manga_core::ui::AppState, new_items: usize, updated_titles: usize, failed: usize, titles: &[(String, usize)], anime: bool, no_connection: bool, unreached: usize, total: usize, stopped: bool, checked: usize) -> Option<(String, String)> {
    let summary = match new_items {
        0 => (if anime { st.tr("No new episodes") } else { st.tr("No new chapters") }).to_string(),
        1 => (if anime { st.tr("1 new episode") } else { st.tr("1 new chapter") }).to_string(),
        n if updated_titles > 1 => {
            let tpl = if anime { st.tr("{n} new episodes in {titles} anime") } else { st.tr("{n} new chapters in {titles} titles") };
            manga_core::i18n::interpolate(tpl, &[("n", &n.to_string()), ("titles", &updated_titles.to_string())])
        }
        n => {
            let tpl = if anime { st.tr("{n} new episodes") } else { st.tr("{n} new chapters") };
            manga_core::i18n::interpolate(tpl, &[("n", &n.to_string())])
        }
    };
    let line = |(t, n): &(String, usize)| if *n > 0 { st.tr("{n} new · {title}").replace("{n}", &n.to_string()).replace("{title}", t) } else { t.clone() };
    if no_connection {
        return Some((st.tr("Couldn't check for updates").into(), st.tr("No connection").into()));
    }
    if !stopped && new_items == 0 && failed == 0 && unreached == 0 {
        return None;
    }
    let head = if stopped {
        st.tr("Stopped · checked {checked} of {total}").replace("{checked}", &checked.to_string()).replace("{total}", &total.to_string())
    } else if unreached > 0 {
        st.tr("Checked {checked} of {total} · connection lost").replace("{checked}", &total.saturating_sub(unreached).to_string()).replace("{total}", &total.to_string())
    } else {
        summary.clone()
    };
    let mut lines = Vec::new();
    if (stopped || unreached > 0) && new_items > 0 {
        lines.push(summary);
    }
    let room = 6usize.saturating_sub(usize::from(failed > 0)).saturating_sub(if unreached > 0 { if new_items > 0 { 2 } else { 1 } } else { 0 }).max(1);
    if titles.len() <= room {
        lines.extend(titles.iter().map(line));
    } else {
        lines.extend(titles.iter().take(room).map(line));
        lines.push(st.tr("+{n} more").replace("{n}", &(titles.len() - room).to_string()));
    }
    if failed > 0 {
        lines.push(st.tr("{n} couldn't be checked").replace("{n}", &failed.to_string()));
    }
    if unreached > 0 {
        lines.push(st.tr("The rest were not checked").into());
    }
    if lines.is_empty() {
        lines.push(head.clone());
    }
    Some((head, lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_update_summary_reads_like_androids() {
        let st = manga_core::ui::AppState::new(1.0);
        let t = vec![("One Piece".to_string(), 2), ("Bleach".to_string(), 1)];
        let (head, body) = update_text(&st, 3, 2, 0, &t, false, false, 0, 10, false, 10).unwrap();
        assert_eq!(head, "3 new chapters in 2 titles");
        assert_eq!(body, "2 new · One Piece\n1 new · Bleach");
        assert!(update_text(&st, 0, 0, 0, &[], true, false, 0, 4, false, 4).is_none(), "nothing new, nothing to say");
        assert_eq!(update_text(&st, 0, 0, 2, &[], true, false, 0, 4, false, 4).unwrap().1, "2 couldn't be checked");
        assert_eq!(update_text(&st, 0, 0, 0, &[], false, true, 0, 0, false, 0).unwrap().1, "No connection");
        assert_eq!(update_text(&st, 1, 1, 0, &t[..1], true, false, 0, 4, false, 4).unwrap().0, "1 new episode");
        let many: Vec<(String, usize)> = (0..9).map(|i| (format!("T{i}"), 1)).collect();
        assert!(update_text(&st, 9, 9, 0, &many, false, false, 0, 9, false, 9).unwrap().1.ends_with("+3 more"));
        assert_eq!(update_progress_text(&st, 69, 382, "Overgeared", true), ("Updating anime".into(), "69 of 382 · Overgeared".into()));
        assert_eq!(update_progress_text(&st, 0, 10, "", false), ("Updating library".into(), "0 of 10".into()));
        assert_eq!(update_progress_text(&st, 0, 0, "", false), ("Updating library".into(), "Checking...".into()));
    }

    #[test]
    fn local_time_is_a_real_date() {
        let (y, m, d, h, mi) = local_time(1_800_000_000);
        assert!((2027..=2027).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) && h < 24 && mi < 60);
    }

    #[test]
    fn the_question_waits_for_the_person_not_for_the_start() {
        use manga_core::ui::AppCmd as C;
        let mut g = AskGate::default();
        g.announcing();
        let upd = || C::ScheduleAutoUpdate { hours: 24, wifi_only: true, charging: false };
        let bak = || C::ScheduleAutoBackup { hours: 24, folder: "x".into(), keep: 5 };
        assert!(!g.wants(&upd()) && !g.wants(&bak()), "a schedule that was already on at start does not ask");
        assert!(g.wants(&upd()), "the person switching one on does");
        assert!(!g.wants(&C::ScheduleAutoUpdate { hours: 0, wifi_only: true, charging: false }), "switching one off does not");
        g.check_by_itself();
        let first = || C::LibraryUpdateProgress { done: 0, total: 3, title: String::new(), anime: false };
        assert!(!g.wants(&first()), "a check that began by itself does not ask");
        assert!(g.wants(&first()), "the next one, started by the person, does");
    }
}
