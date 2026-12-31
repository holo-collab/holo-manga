//! Checking the whole library for new chapters and episodes on a schedule. The phone
//! hands the timing to Android, so a check can run with the app closed; the desktop
//! app keeps its own clock while it is open.
use super::{AppCmd, AppState};
use crate::db::MangaDb;
use crate::model::MangaItem;

/// The intervals offered, in hours; 0 is off.
pub const AUTO_UPDATE_HOURS: [u32; 6] = [0, 12, 24, 48, 72, 168];

pub fn auto_update_label(hours: u32) -> &'static str {
    match hours {
        0 => "Off",
        12 => "Every 12 hours",
        24 => "Daily",
        48 => "Every 2 days",
        72 => "Every 3 days",
        168 => "Weekly",
        _ => "Custom",
    }
}

impl AppState {
    /// Work that goes on for minutes and stops if the phone's screen locks: chapter downloads, pages being
    /// sharpened, a translation (running or waiting for its download), a pack download, a library check.
    /// The phone app keeps its screen awake while this is true.
    pub fn long_work_running(&self) -> bool {
        !self.downloading_chapters.is_empty()
            || !self.sharpening_chapters.is_empty()
            || !self.translating.is_empty()
            || !self.translate_after.is_empty()
            || !self.translate_jobs.is_empty()
            || self.translate_pack_busy
            || self.lib_sync.is_some()
    }

    /// The interval has passed since the last automatic check (`now_s` in seconds), or an
    /// earlier automatic check cycle was interrupted mid-run and still has unchecked titles.
    pub fn auto_update_due(&self, now_s: i64) -> bool {
        if self.platform_lacks.contains(&crate::ui::Lacks::AutoUpdate) {
            return false;
        }
        let h = self.settings.auto_update_hours;
        if h == 0 {
            return false;
        }
        if self.settings.auto_update_cycle_ms > 0 {
            return true;
        }
        now_s - self.settings.last_auto_update >= h as i64 * 3600
    }

    /// True only when a brand-new scheduled automatic update interval has elapsed (`now_s` in
    /// seconds). Used on foreground open / desktop ticks so an interrupted or partially-failing
    /// update never restarts every single time the user opens the app.
    pub fn foreground_auto_update_due(&self, now_s: i64) -> bool {
        if self.platform_lacks.contains(&crate::ui::Lacks::AutoUpdate) {
            return false;
        }
        let h = self.settings.auto_update_hours;
        if h == 0 {
            return false;
        }
        now_s - self.settings.last_auto_update >= h as i64 * 3600
    }

    /// Clears a leftover `manual_sync_resume_ms` checkpoint when the user opens the app fresh
    /// so an abandoned/force-quit manual check does not unexpectedly start updating on launch.
    pub fn clear_abandoned_manual_sync_resume(&mut self, db: &MangaDb) {
        if self.lib_sync.is_none() && self.settings.manual_sync_resume_ms != 0 {
            self.settings.manual_sync_resume_ms = 0;
            let _ = db.save_settings(&self.settings);
        }
    }

    /// True when either a scheduled auto-update cycle or an interrupted foreground manual update
    /// still has unchecked titles waiting to resume in background or on next open.
    pub fn has_pending_update_resume(&self, now_s: i64) -> bool {
        if self.platform_lacks.contains(&crate::ui::Lacks::AutoUpdate) {
            return false;
        }
        let now_ms = now_s.saturating_mul(1000);
        let manual = self.settings.manual_sync_resume_ms > 0
            && now_ms.saturating_sub(self.settings.manual_sync_resume_ms) < 6 * 3_600_000;
        let period_ms = (self.settings.auto_update_hours.max(1) as i64).saturating_mul(3_600_000);
        let auto = self.settings.auto_update_hours > 0
            && self.settings.auto_update_cycle_ms > 0
            && now_ms.saturating_sub(self.settings.auto_update_cycle_ms) < period_ms;
        manual || auto
    }

    /// Checks the whole manga library, then the whole anime library, whichever side is
    /// showing and whatever the library search says. When resuming an interrupted cycle
    /// (`auto_update_cycle_ms > 0`), skips titles already updated during this cycle so
    /// time-bounded mobile background runs always make forward progress to 100%.
    pub fn start_auto_update(&mut self, now_s: i64, db: &MangaDb) -> usize {
        if self.platform_lacks.contains(&crate::ui::Lacks::AutoUpdate) {
            self.pending_auto_update = false;
            self.cmds.push(AppCmd::AutoUpdateFinished { retry: false });
            return 0;
        }
        if self.lib_sync.is_some() || self.auto_update.is_some() {
            {
                let retry = std::mem::take(&mut self.auto_update_retry);
                self.cmds.push(AppCmd::AutoUpdateFinished { retry });
            }
            return 0;
        }
        // Cold launch or headless background wake before extensions finish loading: defer instead
        // of queuing 0 titles and stamping `last_auto_update = now_s` for another 24 hours.
        // Only genuinely empty libraries finish immediately without waiting for sources.
        let mut manga_all = db.list_library(None, "", 0).unwrap_or_default();
        let anime_all = db.list_library(None, "", 1).unwrap_or_default();
        let novel_all = db.list_library(None, "", 2).unwrap_or_default();
        let has_any = !manga_all.is_empty() || !anime_all.is_empty() || !novel_all.is_empty();
        manga_all.extend(novel_all);
        let waiting_sources = !self.sources_loaded && (self.hybrid_extensions || self.sources.is_empty());
        if has_any && waiting_sources {
            self.pending_auto_update = true;
            return 0;
        }
        self.pending_auto_update = false;
        let now_ms = now_s.saturating_mul(1000).max(1);
        let period_ms = (self.settings.auto_update_hours.max(1) as i64).saturating_mul(3_600_000);
        let resuming = self.settings.auto_update_cycle_ms > 0
            && now_ms.saturating_sub(self.settings.auto_update_cycle_ms) < period_ms;
        let cycle_ms = if resuming { self.settings.auto_update_cycle_ms } else { now_ms };
        self.settings.last_auto_update = now_s;
        self.settings.auto_update_cycle_ms = if has_any { cycle_ms } else { 0 };
        let _ = db.save_settings(&self.settings);

        let manga = oldest_unchecked_first(manga_all, db, if resuming { cycle_ms } else { 0 });
        let n = self.queue_sync_of(manga, false);
        if n > 0 {
            if let Some(sync) = self.lib_sync.as_mut() {
                sync.started_ms = cycle_ms;
            }
            self.auto_update = Some(true);
            return n;
        }
        self.auto_update = Some(false);
        self.start_auto_anime(db, resuming)
    }

    /// Resumes a foreground-initiated manual update that was interrupted by OS background
    /// expiration/kill, queuing only titles not yet updated since `manual_sync_resume_ms`.
    pub fn resume_interrupted_manual_sync(&mut self, now_s: i64, db: &MangaDb) -> usize {
        if self.lib_sync.is_some() || self.auto_update.is_some() {
            return 0;
        }
        let since_ms = self.settings.manual_sync_resume_ms;
        if since_ms <= 0 {
            return 0;
        }
        let now_ms = now_s.saturating_mul(1000);
        if now_ms.saturating_sub(since_ms) >= 6 * 3_600_000 {
            self.settings.manual_sync_resume_ms = 0;
            let _ = db.save_settings(&self.settings);
            return 0;
        }
        if !self.sources_loaded && self.sources.is_empty() {
            return 0;
        }
        let anime = self.settings.manual_sync_resume_anime;
        let items = db.list_library(None, "", i32::from(anime)).unwrap_or_default();
        let remaining = oldest_unchecked_first(items, db, since_ms);
        let n = self.queue_sync_of(remaining, anime);
        if n == 0 {
            self.settings.manual_sync_resume_ms = 0;
            if anime {
                self.settings.last_checked_anime = now_ms;
            } else {
                self.settings.last_checked_manga = now_ms;
            }
            let _ = db.save_settings(&self.settings);
            self.refresh_checked_ms(db);
        } else if let Some(sync) = self.lib_sync.as_mut() {
            sync.started_ms = since_ms;
        }
        n
    }

    /// Checkpoints an in-progress library update when the OS expires a background task window
    /// (iOS `BGTask` / `BGContinuedProcessingTask` expiration, Android `JobService.onStopJob`).
    /// Keeps all saved chapter updates in SQLite, stops in-flight network fetches cleanly, and
    /// leaves the resumable checkpoint set so the next wake finishes only the remaining titles.
    pub fn pause_library_sync_for_background(&mut self, now_ms: i64, db: &MangaDb) -> usize {
        let Some(sync) = self.lib_sync.take() else { return 0 };
        let remaining = sync.pending.len();
        self.cmds.push(AppCmd::StopLibraryFetch);
        if self.check_writes_elsewhere {
            self.stopped_pending = sync.pending;
        }
        if self.auto_update.take().is_some() {
            // Keep `auto_update_cycle_ms` non-zero so the next wake resumes unchecked titles.
            if self.settings.auto_update_cycle_ms == 0 {
                self.settings.auto_update_cycle_ms = if sync.started_ms > 0 { sync.started_ms } else { now_ms.max(1) };
                let _ = db.save_settings(&self.settings);
            }
        } else if !sync.retry && remaining > 0 {
            let since = if self.settings.manual_sync_resume_ms > 0
                && self.settings.manual_sync_resume_anime == sync.anime
            {
                self.settings.manual_sync_resume_ms
            } else if sync.started_ms > 0 {
                sync.started_ms
            } else {
                now_ms.max(1)
            };
            self.settings.manual_sync_resume_ms = since;
            self.settings.manual_sync_resume_anime = sync.anime;
            let _ = db.save_settings(&self.settings);
        }
        if sync.updates_dirty {
            if self.check_writes_elsewhere {
                self.ask_library_read(true);
            } else {
                self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
                self.updates_generation += 1;
                self.reload_library(db);
            }
        }
        remaining
    }

    /// Resets the foreground stall timer when returning from OS background sleep so time spent
    /// suspended never trips the active watchdog immediately upon resume.
    pub fn touch_sync_progress(&mut self, now_ms: u64) {
        if let Some(sync) = self.lib_sync.as_mut() {
            sync.last_progress_ms = now_ms;
        }
    }

    /// Watchdog for active foreground updates: if zero titles answer for 90 consecutive active
    /// seconds, cancels stuck host fetches and finishes the check cleanly with timeout errors so
    /// the progress pill can never spin forever.
    pub fn check_sync_stall(&mut self, now_ms: u64, db: &MangaDb) -> bool {
        const STALL_MS: u64 = 90_000;
        let stalled = self.lib_sync.as_ref().is_some_and(|s| {
            !s.pending.is_empty() && now_ms.saturating_sub(s.last_progress_ms) >= STALL_MS
        });
        if !stalled {
            return false;
        }
        let Some(mut sync) = self.lib_sync.take() else { return false };
        let stuck_keys: Vec<(i64, String)> = sync.pending.drain().collect();
        log::warn!(
            "library sync stalled for >=90s ({}/{} done, {} stuck); finishing cleanly",
            sync.done,
            sync.total,
            stuck_keys.len()
        );
        self.cmds.push(AppCmd::StopLibraryFetch);
        for (sid, url) in stuck_keys {
            let (manga_id, title) = db
                .get_manga_by_source_url(sid, &url)
                .ok()
                .flatten()
                .map(|m| (m.id, m.title))
                .unwrap_or_default();
            sync.done += 1;
            sync.failed += 1;
            sync.errors.push(crate::ui::UpdateError {
                manga_id,
                source_id: sid,
                title,
                source: self.source_label(sid),
                reason: "Timed out waiting for source".into(),
                anime: sync.anime,
            });
        }
        self.finish_library_sync(sync, db);
        self.continue_auto_update(db);
        true
    }

    /// Runs an automatic update that was deferred until installed extensions finished loading.
    pub fn flush_pending_auto_update(&mut self, now_s: i64, db: &MangaDb) -> usize {
        let ready = self.sources_loaded || (!self.hybrid_extensions && !self.sources.is_empty());
        if self.pending_auto_update && ready {
            self.pending_auto_update = false;
            return self.start_auto_update(now_s, db);
        }
        0
    }

    fn start_auto_anime(&mut self, db: &MangaDb, filter_since_cycle: bool) -> usize {
        let cycle_ms = if filter_since_cycle { self.settings.auto_update_cycle_ms } else { 0 };
        let anime = oldest_unchecked_first(db.list_library(None, "", 1).unwrap_or_default(), db, cycle_ms);
        let n = self.queue_sync_of(anime, true);
        if n == 0 {
            self.auto_update = None;
            let retry = std::mem::take(&mut self.auto_update_retry);
            if self.settings.auto_update_cycle_ms != 0 {
                self.settings.auto_update_cycle_ms = 0;
                let _ = db.save_settings(&self.settings);
            }
            self.cmds.push(AppCmd::AutoUpdateFinished { retry });
        } else if let Some(sync) = self.lib_sync.as_mut()
            && self.settings.auto_update_cycle_ms > 0
        {
            sync.started_ms = self.settings.auto_update_cycle_ms;
        }
        n
    }

    /// A library check just ended: go on to the anime side, or say the run is over.
    pub(crate) fn continue_auto_update(&mut self, db: &MangaDb) {
        match self.auto_update {
            Some(true) => {
                self.auto_update = Some(false);
                self.start_auto_anime(db, true);
            }
            Some(false) => {
                self.auto_update = None;
                let retry = std::mem::take(&mut self.auto_update_retry);
                if self.settings.auto_update_cycle_ms != 0 {
                    self.settings.auto_update_cycle_ms = 0;
                    let _ = db.save_settings(&self.settings);
                }
                self.cmds.push(AppCmd::AutoUpdateFinished { retry });
            }
            None => {}
        }
    }

    /// The desktop app's clock, called now and then while it is open.
    pub fn tick_auto_update(&mut self, now_s: i64, db: &MangaDb) {
        if self.desktop && (self.sources_loaded || !self.sources.is_empty()) && self.lib_sync.is_none() && self.foreground_auto_update_due(now_s) {
            self.start_auto_update(now_s, db);
        }
    }

    /// Tells the phone the current schedule (at start, and after each change).
    pub fn announce_secure_dns(&mut self) {
        self.cmds.push(AppCmd::SetSecureDns { mode: self.settings.secure_dns_mode, provider: self.settings.secure_dns_provider });
    }

    pub fn announce_auto_update(&mut self) {
        self.announce_secure_dns();
        let s = &self.settings;
        self.cmds.push(AppCmd::ScheduleAutoUpdate {
            hours: s.auto_update_hours,
            wifi_only: s.auto_update_wifi_only,
            charging: s.auto_update_charging,
        });
    }

    /// Sets the automatic update interval, saves it, and announces the schedule.
    /// When enabling automatic updates for the first time (`last_auto_update == 0`), seeds
    /// `last_auto_update = now` so the first scheduled run waits for the chosen interval instead
    /// of firing an immediate surprise check.
    pub(crate) fn set_auto_update_hours(&mut self, hours: u32, db: &MangaDb) {
        self.settings.auto_update_hours = hours;
        if hours > 0 && self.settings.last_auto_update == 0 {
            self.settings.last_auto_update = crate::time::now_ms() / 1000;
        } else if hours == 0 {
            self.settings.auto_update_cycle_ms = 0;
        }
        let _ = db.save_settings(&self.settings);
        self.announce_auto_update();
    }

    /// The next interval in the list, saved and passed on.
    pub(crate) fn cycle_auto_update(&mut self, db: &MangaDb) {
        let cur = AUTO_UPDATE_HOURS.iter().position(|&h| h == self.settings.auto_update_hours).unwrap_or(0);
        self.set_auto_update_hours(AUTO_UPDATE_HOURS[(cur + 1) % AUTO_UPDATE_HOURS.len()], db);
    }
}

impl AppCmd {
    /// Still has a job to do when the engine runs an automatic update with the app
    /// closed: there is no window to answer anything else.
    pub fn needed_in_background(&self) -> bool {
        matches!(
            self,
            AppCmd::FetchChapters { .. }
                | AppCmd::SaveCheckAnswer(_)
                | AppCmd::ReadLibrary(_)
                | AppCmd::LibraryUpdateProgress { .. }
                | AppCmd::LibraryUpdateDone { .. }
                | AppCmd::AutoUpdateFinished { .. }
                | AppCmd::ScheduleAutoUpdate { .. }
                | AppCmd::SetSecureDns { .. }
                | AppCmd::StopLibraryFetch
                | AppCmd::ScheduleTrackingJob { .. }
        )
    }
}

/// Mobile background tasks are time-bounded (~30s on iOS `BGAppRefreshTask`, ~10 min on Android).
/// Checking the titles checked longest ago first — and filtering out titles already checked since
/// `skip_since_ms` when resuming an interrupted cycle — guarantees every wake advances the library
/// toward 100% completion instead of restarting from title 0.
fn oldest_unchecked_first(mut items: Vec<MangaItem>, db: &MangaDb, skip_since_ms: i64) -> Vec<MangaItem> {
    let when = db.last_checked();
    if skip_since_ms > 0 {
        items.retain(|m| when.get(&m.id).copied().unwrap_or(0) < skip_since_ms);
    }
    items.sort_by_key(|m| when.get(&m.id).copied().unwrap_or(0));
    items
}

#[cfg(test)]
mod long_work_tests {
    use super::*;

    #[test]
    fn the_screen_is_wanted_awake_only_while_long_work_runs() {
        let mut st = AppState::new(2.0);
        assert!(!st.long_work_running());
        st.translating.insert(5, (0, 3));
        assert!(st.long_work_running());
        st.translating.clear();
        st.downloading_chapters.insert(7, (1, 20));
        assert!(st.long_work_running());
        st.downloading_chapters.clear();
        st.sharpening_chapters.insert(7);
        assert!(st.long_work_running());
        st.sharpening_chapters.clear();
        st.translate_pack_busy = true;
        assert!(st.long_work_running());
        st.translate_pack_busy = false;
        assert!(!st.long_work_running());
    }
}
