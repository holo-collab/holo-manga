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

    /// The interval has passed since the last automatic check (`now_s` in seconds).
    pub fn auto_update_due(&self, now_s: i64) -> bool {
        let h = self.settings.auto_update_hours;
        h > 0 && now_s - self.settings.last_auto_update >= h as i64 * 3600
    }

    /// Checks the whole manga library, then the whole anime library, whichever side is
    /// showing and whatever the library search says. Returns how many titles the first
    /// step queued; `AutoUpdateFinished` follows once nothing is left.
    pub fn start_auto_update(&mut self, now_s: i64, db: &MangaDb) -> usize {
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
        let manga = oldest_checked_first(db.list_library(None, "", 0).unwrap_or_default(), db);
        let has_any = !manga.is_empty()
            || !db.list_library(None, "", 1).unwrap_or_default().is_empty();
        if has_any && !self.sources_loaded && self.sources.is_empty() {
            self.pending_auto_update = true;
            return 0;
        }
        self.pending_auto_update = false;
        self.settings.last_auto_update = now_s;
        let _ = db.save_settings(&self.settings);
        let n = self.queue_sync_of(manga, false);
        if n > 0 {
            self.auto_update = Some(true);
            return n;
        }
        self.auto_update = Some(false);
        self.start_auto_anime(db)
    }

    /// Runs an automatic update that was deferred until installed extensions finished loading.
    pub fn flush_pending_auto_update(&mut self, now_s: i64, db: &MangaDb) -> usize {
        if self.pending_auto_update && (self.sources_loaded || !self.sources.is_empty()) {
            self.pending_auto_update = false;
            return self.start_auto_update(now_s, db);
        }
        0
    }

    fn start_auto_anime(&mut self, db: &MangaDb) -> usize {
        let anime = oldest_checked_first(db.list_library(None, "", 1).unwrap_or_default(), db);
        let n = self.queue_sync_of(anime, true);
        if n == 0 {
            self.auto_update = None;
            {
                let retry = std::mem::take(&mut self.auto_update_retry);
                self.cmds.push(AppCmd::AutoUpdateFinished { retry });
            }
        }
        n
    }

    /// A library check just ended: go on to the anime side, or say the run is over.
    pub(crate) fn continue_auto_update(&mut self, db: &MangaDb) {
        match self.auto_update {
            Some(true) => {
                self.auto_update = Some(false);
                self.start_auto_anime(db);
            }
            Some(false) => {
                self.auto_update = None;
                {
                let retry = std::mem::take(&mut self.auto_update_retry);
                self.cmds.push(AppCmd::AutoUpdateFinished { retry });
            }
            }
            None => {}
        }
    }

    /// The desktop app's clock, called now and then while it is open.
    pub fn tick_auto_update(&mut self, now_s: i64, db: &MangaDb) {
        if self.desktop && (self.sources_loaded || !self.sources.is_empty()) && self.lib_sync.is_none() && self.auto_update_due(now_s) {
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
    pub(crate) fn set_auto_update_hours(&mut self, hours: u32, db: &MangaDb) {
        self.settings.auto_update_hours = hours;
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

/// Android stops background work after about ten minutes, so a big library may not
/// finish in one run. Checking the titles checked longest ago first means each run,
/// even a cut-short one, reaches the ones the last run missed.
fn oldest_checked_first(mut items: Vec<MangaItem>, db: &MangaDb) -> Vec<MangaItem> {
    let when = db.last_checked();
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
