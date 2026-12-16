//! The Translations page: every translation pressed, whether it worked, and
//! a step-by-step log of each so a person can see why one failed (a model
//! that refused, a service that timed out, a key that was turned down).
//! Also the notification that follows a running translation.

use super::*;
use crate::model::TranslateRun;
use super::glass_parts as gp;

/// Height of one run on the Translations page.
pub const TL_RUN_ROW_H: f32 = 76.0;
/// The gap between rows of cards when the page is in columns.
const TL_CARD_GAP_DP: f32 = 12.0;
/// How many runs the page shows.
const RUNS_SHOWN: usize = 100;

/// A button on a run's log page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TlLogButton {
    Copy,
    Retry,
    Cancel,
}

pub(crate) fn wall_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// "14:03:27" in local time.
pub fn clock_hms(ts_ms: i64, tz_offset_ms: i64) -> String {
    let s = (ts_ms + tz_offset_ms).div_euclid(1000).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// What a run's row says under its title.
pub fn run_status_line(st: &AppState, run: &TranslateRun, progress: Option<(usize, usize)>) -> String {
    match run.status.as_str() {
        "waiting" => st.tr("Waiting to translate").into(),
        "running" => match progress {
            Some((d, t)) if t > 0 => st.tr("Translating · page {done} of {total}").replace("{done}", &d.to_string()).replace("{total}", &t.to_string()),
            _ => st.tr("Translating · starting").into(),
        },
        "done" => st.tr("Done · {n} speech boxes").replace("{n}", &run.lettered.to_string()),
        "cancelled" => st.tr("Cancelled").into(),
        _ => match run_failure_words(st, &run.error) {
            why if why.is_empty() => st.tr("Failed").into(),
            why => st.tr("Failed · {reason}").replace("{reason}", &why),
        },
    }
}

/// Why a translation failed, in plain words for its row: never the service's raw answer (the
/// log page keeps that, for whoever wants to read it).
fn run_failure_words(st: &AppState, error: &str) -> String {
    let e = error.trim();
    let low = e.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(&["refused the key", "401", "403", "unauthor", "oauth", "invalid key", "api key"]) {
        return st.tr("the service refused the key").into();
    }
    if has(&["429", "rate limit", "too many requests", "overloaded"]) {
        return st.tr("the service is busy").into();
    }
    if has(&["timed out", "timeout", "connect", "resolve", "unreachable", "network", "dns"]) && !low.starts_with("the service did not answer") {
        return st.tr("couldn't reach the service").into();
    }
    // Our own sentence, without whatever the service sent after it.
    let cut = e.find('{').unwrap_or(e.len());
    let own = e[..cut].trim().trim_end_matches(':').trim();
    let own = match own.find("HTTP ") {
        Some(at) => own[..at].trim().trim_end_matches(':').trim(),
        None => own,
    };
    if own.is_empty() && !e.is_empty() {
        return st.tr("the service answered with an error").into();
    }
    own.to_string()
}

impl AppState {
    fn run_title(manga: &str, chapter: &str) -> String {
        if manga.is_empty() { chapter.to_string() } else { format!("{manga} · {chapter}") }
    }

    fn stamped(&self, line: &str) -> String {
        format!("{}  {line}", clock_hms(wall_ms(), self.tz_offset_ms))
    }

    /// Writes a line into a chapter's current run.
    pub(super) fn log_run(&mut self, chapter_id: i64, line: &str, db: &MangaDb) {
        let Some(id) = self.translate_jobs.get(&chapter_id).map(|j| j.run_id) else { return };
        let _ = db.log_translate_run(id, &self.stamped(line));
        self.refresh_translate_runs(db);
    }

    /// Ends a chapter's current run. A failure the worker already explained
    /// in the log is not written again.
    pub(super) fn finish_run(&mut self, run_id: i64, status: &str, error: &str, lettered: usize, db: &MangaDb) {
        self.finish_run_logged(run_id, status, error, lettered, false, db);
    }

    pub(super) fn finish_run_logged(&mut self, run_id: i64, status: &str, error: &str, lettered: usize, explained: bool, db: &MangaDb) {
        if run_id == 0 {
            return;
        }
        let line = match status {
            "done" => Some(self.tr("Finished").to_string()),
            "cancelled" => Some(self.tr("Cancelled").to_string()),
            _ if explained => None,
            _ => Some(self.tr("Failed: {error}").replace("{error}", error)),
        };
        if let Some(line) = line {
            let _ = db.log_translate_run(run_id, &self.stamped(&line));
        }
        let _ = db.finish_translate_run(run_id, status, error, lettered, wall_ms());
        self.refresh_translate_runs(db);
    }

    /// The pages show the newest state while they are open.
    fn refresh_translate_runs(&mut self, db: &MangaDb) {
        if matches!(self.screen, Screen::Translations | Screen::TranslationLog) {
            self.translate_runs = db.list_translate_runs(RUNS_SHOWN).unwrap_or_default();
            if let Some(open) = self.translate_log_run.as_ref().map(|r| r.id) {
                self.translate_log_run = self.translate_runs.iter().find(|r| r.id == open).cloned();
            }
        }
    }

    /// Runs the app was closed in the middle of; only once a session.
    pub(super) fn stop_runs_left_open(&mut self, db: &MangaDb) {
        if !std::mem::replace(&mut self.translate_runs_checked, true) {
            let _ = db.stop_unfinished_translate_runs(wall_ms());
        }
    }

    /// The notification for a running or finished translation.
    pub(super) fn translate_notice(&mut self, chapter_id: i64, title: String, text: String, active: bool) {
        let (done, total) = self.translating.get(&chapter_id).copied().unwrap_or((0, 0));
        self.cmds.push(AppCmd::TranslateNotice { chapter_id, title, text, active, done, total });
    }

    pub(super) fn notice_title(&self, chapter_id: i64) -> String {
        self.translate_jobs.get(&chapter_id).map(|j| j.title.clone()).unwrap_or_default()
    }

    /// A line from the worker about a running translation.
    pub fn on_chapter_translate_log(&mut self, chapter_id: i64, line: String, db: &MangaDb) {
        let first = match self.translate_jobs.get_mut(&chapter_id) {
            Some(job) => !std::mem::replace(&mut job.started, true),
            None => return,
        };
        self.log_run(chapter_id, &line, db);
        if first {
            let title = format!("Translating {}", self.notice_title(chapter_id));
            self.translate_notice(chapter_id, title, self.tr("Starting").into(), true);
        }
    }

    pub fn open_translations(&mut self, db: &MangaDb) {
        self.translate_log_run = None;
        self.push_screen(Screen::Translations);
        self.refresh_translate_runs(db);
    }

    pub fn open_translate_log(&mut self, run_id: i64, db: &MangaDb) {
        let run = db.list_translate_runs(RUNS_SHOWN).unwrap_or_default().into_iter().find(|r| r.id == run_id);
        let Some(run) = run else { return };
        self.translate_log_run = Some(run);
        self.push_screen(Screen::TranslationLog);
        self.refresh_translate_runs(db);
    }

    /// The Translations page's columns on the wide touch layout (cards side by side, as on
    /// Updates and History): `(columns, card width)`. None where it is one full-width list.
    pub fn tl_run_cols(&self) -> Option<(usize, f32)> {
        self.wide_touch().then(|| ui_flow::touch_columns(self.width - 2.0 * gp::SIDE_DP * self.density, self.density))
    }

    /// Where run `i` sits on the Translations page: one full-width list, or cards in columns
    /// that fill left to right, then down.
    pub fn tl_run_rect(&self, i: usize) -> Rect {
        let d = self.density;
        let row_h = TL_RUN_ROW_H * d;
        let top = self.header_bottom() - self.scroll_y;
        match self.tl_run_cols() {
            Some((cols, w)) => {
                let gap = ui_flow::TOUCH_GAP_DP * d;
                Rect::new(gp::SIDE_DP * d + (i % cols) as f32 * (w + gap), top + (i / cols) as f32 * (row_h + TL_CARD_GAP_DP * d), w, row_h)
            }
            None => Rect::new(0.0, top + i as f32 * row_h, self.width, row_h),
        }
    }

    /// The run under a point of the page, if any.
    pub fn tl_run_at(&self, x: f32, y: f32) -> Option<usize> {
        if y < self.header_bottom() {
            return None;
        }
        (0..self.translate_runs.len()).find(|&i| self.tl_run_rect(i).contains(x, y))
    }

    /// How far the Translations page scrolls.
    pub fn tl_runs_max_scroll(&self) -> f32 {
        let n = self.translate_runs.len();
        if n == 0 {
            return 0.0;
        }
        let last = self.tl_run_rect(n - 1);
        let view = (self.page_bottom() - self.header_bottom()).max(1.0);
        (last.y + last.h + self.scroll_y - self.header_bottom() + 16.0 * self.density - view).max(0.0)
    }

    /// A tap on the Translations page opens the run under it.
    pub(super) fn handle_translations_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if let Some(id) = self.tl_run_at(x, y).and_then(|i| self.translate_runs.get(i)).map(|r| r.id) {
            self.open_translate_log(id, db);
        }
    }

    /// The buttons at the top of a log page, in screen pixels.
    pub fn translate_log_buttons(&self) -> Vec<(Rect, TlLogButton, &'static str)> {
        let Some(run) = self.translate_log_run.as_ref() else { return vec![] };
        let d = self.density;
        let y = self.header_bottom() + 12.0 * d - self.scroll_y;
        let (w, h, gap) = (120.0 * d, 40.0 * d, 12.0 * d);
        let mut out = vec![(Rect::new(16.0 * d, y, w, h), TlLogButton::Copy, self.tr("Copy log"))];
        let second = match run.status.as_str() {
            "waiting" | "running" => (TlLogButton::Cancel, self.tr("Cancel")),
            _ => (TlLogButton::Retry, self.tr("Try again")),
        };
        out.push((Rect::new(16.0 * d + w + gap, y, w, h), second.0, second.1));
        out
    }

    pub(super) fn handle_translate_log_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let hit = self.translate_log_buttons().into_iter().find(|(r, _, _)| r.contains(x, y)).map(|(_, b, _)| b);
        match hit {
            Some(TlLogButton::Copy) => self.copy_translate_log(),
            Some(TlLogButton::Retry) => self.retry_translate_run(db),
            Some(TlLogButton::Cancel) => {
                if let Some(cid) = self.translate_log_run.as_ref().map(|r| r.chapter_id) {
                    self.cancel_translate(cid, db);
                }
            }
            None => {}
        }
    }

    /// Everything on the log page, as text someone can paste into a message.
    pub fn translate_log_text(run: &TranslateRun) -> String {
        let mut s = format!("{}\nStatus: {}\n", Self::run_title(&run.manga_title, &run.chapter_name), run.status);
        if !run.error.is_empty() {
            s.push_str(&format!("Reason: {}\n", run.error));
        }
        s.push('\n');
        s.push_str(&run.log);
        s
    }

    pub fn copy_translate_log(&mut self) {
        let Some(run) = self.translate_log_run.as_ref() else { return };
        let text = Self::translate_log_text(run);
        self.copy_text("translation log", &text);
    }

    /// Translates the log page's chapter again, from wherever the page was opened.
    pub fn retry_translate_run(&mut self, db: &MangaDb) {
        let Some(run) = self.translate_log_run.clone() else { return };
        let Ok(Some(ch)) = db.get_chapter(run.chapter_id) else {
            self.toast(self.tr("Not in the library"));
            return;
        };
        let Ok(Some(manga)) = db.get_manga_by_id(ch.manga_id) else {
            self.toast(self.tr("That manga is no longer in the library"));
            return;
        };
        self.press_translate(&ch, &manga, db, 0, true);
        // Show the new run in place of the old one.
        let newer = db.list_translate_runs(RUNS_SHOWN).unwrap_or_default().into_iter().find(|r| r.chapter_id == run.chapter_id && r.id > run.id);
        if newer.is_some() {
            self.translate_log_run = newer;
            self.scroll_y = 0.0;
            self.refresh_translate_runs(db);
        }
    }
}
