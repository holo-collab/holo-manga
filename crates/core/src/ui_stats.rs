//! Active reading/watching time tracker and the Statistics screen layout & interaction logic.
//!
//! All geometry (`StatsLayout` / `StatsListLayout`) is computed once here and shared between
//! pointer/controller hit-testing and `crates/ui/src/draw_ui.rs`.

use std::collections::HashMap;

use super::*;
use super::ui_player::wall_ms;
use crate::stats::{
    DailyMetric, StatsFilter, StatsListKind, StatsMedia, StatsRange, StatsSnapshot, StatsSort,
    local_time_parts,
};

/// Pause manga reading timer after 60 seconds without scroll/tap/key input.
pub const READER_IDLE_CUTOFF_MS: i64 = 60_000;
/// Cap any single video playback heartbeat delta (protects against OS sleep jumps).
pub const PLAYER_MAX_TICK_MS: i64 = 10_000;
/// Flush locally to SQLite once this many active milliseconds accumulate.
pub const USAGE_LOCAL_FLUSH_MS: i64 = 30_000;

/// Tracks active reading & watching sessions in RAM and flushes compact buckets to SQLite.
#[derive(Clone, Debug, Default)]
pub struct UsageTracker {
    // Manga / Novel reader session
    reader_manga_id: Option<i64>,
    reader_chapter_id: Option<i64>,
    reader_kind: i32,
    reader_last_activity_ms: Option<i64>,
    reader_last_page: Option<usize>,
    reader_pending_ms: i64,
    reader_pending_pages: i64,

    // Anime player session
    player_manga_id: Option<i64>,
    player_chapter_id: Option<i64>,
    player_last_tick_ms: Option<i64>,
    player_pending_ms: i64,
}

impl UsageTracker {
    /// Starts tracking a newly opened manga/novel reader chapter in RAM (no DB write required).
    pub fn start_reader_session(
        &mut self,
        now_ms: i64,
        manga_id: i64,
        chapter_id: i64,
        page_idx: usize,
        is_private: bool,
        incognito: bool,
    ) {
        self.start_reader_session_kind(now_ms, manga_id, chapter_id, 0, page_idx, is_private, incognito);
    }

    /// Starts tracking a newly opened reader chapter with an explicit media kind (`0` = manga, `2` = novel).
    #[allow(clippy::too_many_arguments)]
    pub fn start_reader_session_kind(
        &mut self,
        now_ms: i64,
        manga_id: i64,
        chapter_id: i64,
        kind: i32,
        page_idx: usize,
        is_private: bool,
        incognito: bool,
    ) {
        if is_private || incognito || manga_id <= 0 {
            self.reader_manga_id = None;
            self.reader_chapter_id = None;
            self.reader_kind = 0;
            self.reader_last_activity_ms = None;
            self.reader_last_page = None;
            self.reader_pending_ms = 0;
            self.reader_pending_pages = 0;
            return;
        }
        self.reader_manga_id = Some(manga_id);
        self.reader_chapter_id = Some(chapter_id);
        self.reader_kind = kind;
        self.reader_last_activity_ms = Some(now_ms);
        self.reader_last_page = Some(page_idx);
    }

    /// Records a user interaction in the manga reader (open, page change, scroll, tap, key).
    #[allow(clippy::too_many_arguments)]
    pub fn note_reader_activity(
        &mut self,
        now_ms: i64,
        tz_offset_ms: i64,
        manga_id: i64,
        chapter_id: i64,
        page_idx: usize,
        is_private: bool,
        incognito: bool,
        db: &MangaDb,
    ) {
        self.note_reader_activity_kind(now_ms, tz_offset_ms, manga_id, chapter_id, 0, page_idx, is_private, incognito, db);
    }

    /// Records a user interaction in the manga (`kind = 0`) or novel (`kind = 2`) reader.
    #[allow(clippy::too_many_arguments)]
    pub fn note_reader_activity_kind(
        &mut self,
        now_ms: i64,
        tz_offset_ms: i64,
        manga_id: i64,
        chapter_id: i64,
        kind: i32,
        page_idx: usize,
        is_private: bool,
        incognito: bool,
        db: &MangaDb,
    ) {
        if is_private || incognito || manga_id <= 0 {
            self.flush_reader(now_ms, tz_offset_ms, db, true);
            self.reader_manga_id = None;
            self.reader_chapter_id = None;
            self.reader_kind = 0;
            self.reader_last_activity_ms = None;
            self.reader_last_page = None;
            return;
        }
        // Switching title or chapter: flush previous session first (coalesced sync op).
        if self.reader_manga_id.is_some_and(|m| m != manga_id)
            || self.reader_chapter_id.is_some_and(|c| c != chapter_id)
        {
            self.flush_reader(now_ms, tz_offset_ms, db, true);
            self.reader_last_activity_ms = None;
            self.reader_last_page = None;
        }
        self.reader_manga_id = Some(manga_id);
        self.reader_chapter_id = Some(chapter_id);
        self.reader_kind = kind;

        if let Some(prev_ms) = self.reader_last_activity_ms {
            if now_ms > prev_ms {
                let delta = (now_ms - prev_ms).min(READER_IDLE_CUTOFF_MS);
                self.reader_pending_ms += delta;
            }
        }
        self.reader_last_activity_ms = Some(now_ms);

        // Count discrete page turns only for manga (`kind == 0`); novels use continuous permille scroll.
        if kind == 0 {
            match self.reader_last_page {
                Some(prev_page) if prev_page != page_idx => {
                    self.reader_pending_pages += 1;
                    self.reader_last_page = Some(page_idx);
                }
                None => {
                    self.reader_last_page = Some(page_idx);
                }
                _ => {}
            }
        } else {
            self.reader_last_page = Some(page_idx);
        }

        if self.reader_pending_ms >= USAGE_LOCAL_FLUSH_MS {
            self.flush_reader(now_ms, tz_offset_ms, db, false);
        }
    }

    /// Flushes any accumulated manga or novel reading time/pages to SQLite.
    pub fn flush_reader(&mut self, now_ms: i64, tz_offset_ms: i64, db: &MangaDb, queue_sync: bool) {
        let Some(manga_id) = self.reader_manga_id else {
            self.reader_pending_ms = 0;
            self.reader_pending_pages = 0;
            return;
        };
        let dur_s = self.reader_pending_ms / 1000;
        let pages = self.reader_pending_pages;
        if dur_s > 0 || pages > 0 {
            let (day_id, dow, hour) = local_time_parts(now_ms, tz_offset_ms);
            let _ = db.record_usage(
                day_id,
                manga_id,
                self.reader_kind,
                dow,
                hour,
                dur_s,
                0,
                pages,
                self.reader_chapter_id,
                queue_sync,
            );
            self.reader_pending_ms %= 1000;
            self.reader_pending_pages = 0;
        }
    }

    /// Ends the current manga reader session (closing reader or entering background).
    pub fn pause_reader(&mut self, now_ms: i64, tz_offset_ms: i64, db: &MangaDb, clear_target: bool) {
        if let Some(prev_ms) = self.reader_last_activity_ms.take() {
            if now_ms > prev_ms {
                let delta = (now_ms - prev_ms).min(READER_IDLE_CUTOFF_MS);
                self.reader_pending_ms += delta;
            }
        }
        self.flush_reader(now_ms, tz_offset_ms, db, true);
        if clear_target {
            self.reader_manga_id = None;
            self.reader_chapter_id = None;
            self.reader_kind = 0;
            self.reader_last_page = None;
            self.reader_pending_ms = 0;
            self.reader_pending_pages = 0;
        }
    }

    /// Records a heartbeat from the anime player (`on_playback_state`).
    /// Counts wall-clock time strictly while `playing && !buffering` and not incognito/private.
    #[allow(clippy::too_many_arguments)]
    pub fn note_player_state(
        &mut self,
        now_ms: i64,
        tz_offset_ms: i64,
        playing: bool,
        buffering: bool,
        manga_id: i64,
        chapter_id: i64,
        is_private: bool,
        incognito: bool,
        db: &MangaDb,
    ) {
        let active = playing && !buffering && !is_private && !incognito && manga_id > 0;
        if !active {
            self.pause_player(now_ms, tz_offset_ms, db, is_private || incognito);
            return;
        }
        if self.player_manga_id.is_some_and(|m| m != manga_id)
            || self.player_chapter_id.is_some_and(|c| c != chapter_id)
        {
            self.flush_player(now_ms, tz_offset_ms, db, true);
            self.player_last_tick_ms = None;
        }
        self.player_manga_id = Some(manga_id);
        self.player_chapter_id = Some(chapter_id);

        if let Some(prev_ms) = self.player_last_tick_ms {
            if now_ms > prev_ms {
                let delta = (now_ms - prev_ms).min(PLAYER_MAX_TICK_MS);
                self.player_pending_ms += delta;
            }
        }
        self.player_last_tick_ms = Some(now_ms);

        if self.player_pending_ms >= USAGE_LOCAL_FLUSH_MS {
            self.flush_player(now_ms, tz_offset_ms, db, false);
        }
    }

    /// Flushes accumulated anime watch time to SQLite.
    pub fn flush_player(&mut self, now_ms: i64, tz_offset_ms: i64, db: &MangaDb, queue_sync: bool) {
        let Some(manga_id) = self.player_manga_id else {
            self.player_pending_ms = 0;
            return;
        };
        let dur_s = self.player_pending_ms / 1000;
        if dur_s > 0 {
            let (day_id, dow, hour) = local_time_parts(now_ms, tz_offset_ms);
            let _ = db.record_usage(
                day_id,
                manga_id,
                1,
                dow,
                hour,
                dur_s,
                0,
                0,
                self.player_chapter_id,
                queue_sync,
            );
            self.player_pending_ms %= 1000;
        }
    }

    /// Pauses the anime timer and flushes pending watch time.
    pub fn pause_player(&mut self, now_ms: i64, tz_offset_ms: i64, db: &MangaDb, clear_target: bool) {
        if let Some(prev_ms) = self.player_last_tick_ms.take() {
            if now_ms > prev_ms {
                let delta = (now_ms - prev_ms).min(PLAYER_MAX_TICK_MS);
                self.player_pending_ms += delta;
            }
        }
        self.flush_player(now_ms, tz_offset_ms, db, true);
        if clear_target {
            self.player_manga_id = None;
            self.player_chapter_id = None;
            self.player_pending_ms = 0;
        }
    }

    /// Records a newly completed chapter or episode (`units = 1`).
    #[allow(clippy::too_many_arguments)]
    pub fn record_unit_completed(
        &self,
        now_ms: i64,
        tz_offset_ms: i64,
        manga_id: i64,
        kind: i32,
        chapter_id: Option<i64>,
        is_private: bool,
        incognito: bool,
        db: &MangaDb,
    ) {
        if is_private || incognito || manga_id <= 0 {
            return;
        }
        let (day_id, dow, hour) = local_time_parts(now_ms, tz_offset_ms);
        let _ = db.record_usage(day_id, manga_id, kind, dow, hour, 0, 1, 0, chapter_id, true);
    }
}

/// UI state for the Statistics dashboard and its "See all" drill-down subpages.
#[derive(Clone, Debug, Default)]
pub struct StatsUiState {
    pub filter: StatsFilter,
    pub user_picked_sort: bool,
    pub daily_metric: DailyMetric,
    pub selected_bar: Option<usize>,
    pub selected_heatmap: Option<usize>,
    pub snapshot: StatsSnapshot,
}

/// Geometry for the Statistics dashboard (in scrolled screen coordinates for taps/drawing).
#[derive(Clone, Debug, Default)]
pub struct StatsLayout {
    pub content_h: f32,
    pub media_pills: [(StatsMedia, Rect); 4],
    pub range_pills: [(StatsRange, Rect); 4],
    pub device_pills: Vec<(Option<i64>, Rect)>,
    pub overview_cards: [Rect; 4],

    pub daily_card: Rect,
    pub daily_metric_pills: [(DailyMetric, Rect); 2],
    pub daily_plot: Rect,
    pub daily_bars: Vec<Rect>,

    pub heatmap_card: Rect,
    pub heatmap_cells: Vec<Rect>,

    pub titles_card: Rect,
    pub titles_sort_pills: [(StatsSort, Rect); 2],
    pub titles_see_all: Option<Rect>,
    pub title_rows: Vec<(usize, Rect)>,

    pub library_card: Rect,

    pub genres_card: Rect,
    pub genres_see_all: Option<Rect>,
    pub genre_rows: Vec<(usize, Rect)>,

    pub sources_card: Rect,
    pub sources_see_all: Option<Rect>,
    pub source_rows: Vec<(usize, Rect)>,

    pub devices_card: Option<Rect>,
    pub device_rows: Vec<(i64, Rect)>,

    pub habits_card: Rect,
    pub hourly_plot: Rect,
    pub dow_plot: Rect,
}

/// Geometry for the "See all" drill-down list (`Titles`, `Genres`, `Sources`).
#[derive(Clone, Debug, Default)]
pub struct StatsListLayout {
    pub content_h: f32,
    pub sort_pills: [(StatsSort, Rect); 2],
    pub rows: Vec<(usize, Rect)>,
}

const STATS_TOP_TITLES_PREVIEW: usize = 5;
const STATS_TOP_BREAKDOWN_PREVIEW: usize = 5;

impl AppState {
    /// Opens the Statistics screen (respecting the wide two-column More pane on desktop).
    pub fn open_statistics(&mut self, db: &MangaDb) {
        self.flush_active_usage(db, true);
        self.stats_ui.selected_bar = None;
        self.stats_ui.selected_heatmap = None;
        self.reload_statistics(db);
        self.open_in_more_col(|s| s.push_screen(Screen::Statistics));
    }

    /// Reloads the Statistics snapshot from SQLite using current filters and local clock.
    pub fn reload_statistics(&mut self, db: &MangaDb) {
        let (today_id, _, _) = local_time_parts(wall_ms(), self.tz_offset_ms);
        let source_names: HashMap<i64, String> = self
            .sources
            .iter()
            .map(|s| (s.id, s.name.clone()))
            .collect();
        // On Day 1 (when no durations have been recorded yet), auto-select Count unless the user picked Time.
        if !self.stats_ui.user_picked_sort {
            self.stats_ui.filter.sort = StatsSort::Time;
        }
        if let Ok(mut snap) = db.compute_statistics(self.stats_ui.filter, today_id, &source_names) {
            if let Some(did) = self.stats_ui.filter.dev_id {
                if !snap.devices.iter().any(|dev| dev.dev_id == did) {
                    self.stats_ui.filter.dev_id = None;
                    if let Ok(snap_all) = db.compute_statistics(self.stats_ui.filter, today_id, &source_names) {
                        snap = snap_all;
                    }
                }
            }
            if !self.stats_ui.user_picked_sort && !snap.has_any_time {
                self.stats_ui.filter.sort = StatsSort::Count;
                if let Ok(snap2) = db.compute_statistics(self.stats_ui.filter, today_id, &source_names) {
                    snap = snap2;
                }
            }
            self.stats_ui.snapshot = snap;
        }
        // Clamp any selected bar/heatmap index.
        if let Some(i) = self.stats_ui.selected_bar {
            if i >= self.stats_ui.snapshot.daily_bars.len() {
                self.stats_ui.selected_bar = None;
            }
        }
        if let Some(i) = self.stats_ui.selected_heatmap {
            if i >= self.stats_ui.snapshot.heatmap.len() {
                self.stats_ui.selected_heatmap = None;
            }
        }
    }

    /// Flushes active reading/watching session time (e.g. before opening stats or leaving app).
    pub fn flush_active_usage(&mut self, db: &MangaDb, queue_sync: bool) {
        let now = wall_ms();
        self.usage_tracker.flush_reader(now, self.tz_offset_ms, db, queue_sync);
        self.usage_tracker.flush_player(now, self.tz_offset_ms, db, queue_sync);
    }

    /// Called by Desktop/Android/iOS when the app loses focus, minimizes, or goes to background.
    pub fn on_usage_pause(&mut self, now_ms: i64, db: &MangaDb) {
        self.usage_tracker.pause_reader(now_ms, self.tz_offset_ms, db, false);
        self.usage_tracker.pause_player(now_ms, self.tz_offset_ms, db, false);
    }

    /// Convenience wrapper using wall-clock Unix epoch ms.
    pub fn on_usage_pause_now(&mut self, db: &MangaDb) {
        self.on_usage_pause(wall_ms(), db);
    }

    /// Called from reader interaction hooks (open, page turn, scroll, tap, key).
    pub(crate) fn note_reader_usage(&mut self, now_ms: i64, db: &MangaDb) {
        let Some(r) = self.reader.as_ref() else { return };
        let Some(ch) = r.chapters.get(r.chapter_idx) else { return };
        let manga_id = r.manga.id;
        let chapter_id = ch.id;
        let page_idx = r.current_page;
        let is_private = r.manga.is_private;
        let incognito = self.settings.incognito_mode;
        self.usage_tracker.note_reader_activity(
            now_ms,
            self.tz_offset_ms,
            manga_id,
            chapter_id,
            page_idx,
            is_private,
            incognito,
            db,
        );
    }

    /// Called from novel reader interaction hooks (open, scroll settle, page turn, chapter switch).
    pub(crate) fn note_novel_reader_usage(&mut self, now_ms: i64, db: &MangaDb) {
        let Some(nr) = self.novel_reader.as_ref() else { return };
        let Some(ch) = nr.chapters.get(nr.chapter_idx) else { return };
        let manga_id = nr.manga.id;
        let chapter_id = ch.id;
        let page_idx = nr.current_page;
        let is_private = nr.manga.is_private;
        let incognito = self.settings.incognito_mode;
        self.usage_tracker.note_reader_activity_kind(
            now_ms,
            self.tz_offset_ms,
            manga_id,
            chapter_id,
            2,
            page_idx,
            is_private,
            incognito,
            db,
        );
    }

    /// Called when closing the manga or novel reader screen.
    pub(crate) fn close_reader_usage(&mut self, now_ms: i64, db: &MangaDb) {
        self.usage_tracker.pause_reader(now_ms, self.tz_offset_ms, db, true);
    }

    /// Opens the confirmation dialog to reset all Statistics.
    pub fn ask_reset_statistics(&mut self) {
        self.history_dialog = Some(HistoryDialog {
            count: 0,
            title: self.tr("Reset statistics?").to_string(),
            text: self
                .tr("Clears all recorded reading and watching time, daily activity, and habits. Your library and history stay untouched. Synced devices will also clear their statistics.")
                .to_string(),
            go: self.tr("Reset").to_string(),
            ext_pkg: None,
            library_id: None,
            category_id: None,
            confirm: Some(Confirm::ResetStatistics),
        });
    }

    /// Computes all card and control rectangles for `Screen::Statistics` (in page-local scrolled coordinates).
    pub fn statistics_layout(&self) -> StatsLayout {
        let d = self.density;
        let margin = 16.0 * d;
        let gap = 12.0 * d;
        let left = margin;
        let avail_w = (self.width - 2.0 * margin).max(200.0 * d);
        let two_col = avail_w >= 680.0 * d;
        let top_start = self.header_bottom() + 10.0 * d;
        let scroll = self.scroll_y;

        let mut layout = StatsLayout::default();
        let mut y = top_start;

        // 1. Media switcher (All | Manga | Anime | Novels) — matches Liquid Glass segmented geometry in Modern
        let seg_w = avail_w.min(460.0 * d);
        let medias = [StatsMedia::All, StatsMedia::Manga, StatsMedia::Anime, StatsMedia::Novel];
        let seg_h = if self.glass_page() { glass_parts::SEG_H_DP * d } else { 36.0 * d };
        let sw = seg_w / medias.len() as f32;
        for (i, m) in medias.iter().enumerate() {
            layout.media_pills[i] = (*m, Rect::new(left + i as f32 * sw, y - scroll, sw, seg_h));
        }
        y += seg_h + 12.0 * d;

        // 2. Range pills (7D | 30D | Year | All) — aligned flush with the media switcher width
        let pill_h = 32.0 * d;
        let pill_gap = 8.0 * d;
        let pill_w = ((seg_w - 3.0 * pill_gap) / 4.0).max(56.0 * d);
        let ranges = [StatsRange::Days7, StatsRange::Days30, StatsRange::Year, StatsRange::AllTime];
        for (i, r) in ranges.iter().enumerate() {
            layout.range_pills[i] = (
                *r,
                Rect::new(left + i as f32 * (pill_w + pill_gap), y - scroll, pill_w, pill_h),
            );
        }
        y += pill_h + if self.stats_ui.snapshot.devices.len() > 1 { 10.0 * d } else { 16.0 * d };

        // 2b. Per-device filter pills (shown automatically when synced across 2+ devices)
        if self.stats_ui.snapshot.devices.len() > 1 {
            let dp_h = 30.0 * d;
            let dp_gap = 8.0 * d;
            let mut cx = left;
            let mut cy = y;
            let all_lbl = self.tr("All devices");
            let mut items: Vec<(Option<i64>, usize)> = Vec::with_capacity(self.stats_ui.snapshot.devices.len().min(6) + 1);
            items.push((None, all_lbl.chars().count()));
            for dev in self.stats_ui.snapshot.devices.iter().take(6) {
                items.push((Some(dev.dev_id), dev.name.chars().count()));
            }
            for (opt_id, char_len) in items {
                let w = ((char_len as f32 * 7.4 + 30.0).clamp(72.0, 160.0) * d).min(avail_w);
                if cx > left && cx + w > left + avail_w {
                    cx = left;
                    cy += dp_h + dp_gap;
                }
                layout.device_pills.push((opt_id, Rect::new(cx, cy - scroll, w, dp_h)));
                cx += w + dp_gap;
            }
            y = cy + dp_h + 16.0 * d;
        }

        // 3. Four Overview Hero Cards (4-across on wide, 2x2 on narrow)
        let hero_h = 96.0 * d;
        if two_col {
            let cw = (avail_w - 3.0 * gap) / 4.0;
            for i in 0..4 {
                layout.overview_cards[i] = Rect::new(left + i as f32 * (cw + gap), y - scroll, cw, hero_h);
            }
            y += hero_h + gap;
        } else {
            let cw = (avail_w - gap) / 2.0;
            for i in 0..4 {
                let col = (i % 2) as f32;
                let row = (i / 2) as f32;
                layout.overview_cards[i] = Rect::new(
                    left + col * (cw + gap),
                    y + row * (hero_h + gap) - scroll,
                    cw,
                    hero_h,
                );
            }
            y += 2.0 * hero_h + 2.0 * gap;
        }

        // Helper heights (generous inner margins so text & bars clear Modern's rounded card corners)
        let daily_h = 236.0 * d;
        let heatmap_h = 180.0 * d;
        let title_cnt = self.stats_ui.snapshot.top_titles.len().min(STATS_TOP_TITLES_PREVIEW);
        let title_row_h = 56.0 * d;
        let titles_h = 56.0 * d + if title_cnt == 0 { 44.0 * d } else { title_cnt as f32 * title_row_h + 14.0 * d };
        let library_h = 164.0 * d;
        let genre_cnt = self.stats_ui.snapshot.top_genres.len().min(STATS_TOP_BREAKDOWN_PREVIEW);
        let bd_row_h = 34.0 * d;
        let genres_h = 52.0 * d + if genre_cnt == 0 { 40.0 * d } else { genre_cnt as f32 * bd_row_h + 14.0 * d };
        let source_cnt = self.stats_ui.snapshot.top_sources.len().min(STATS_TOP_BREAKDOWN_PREVIEW);
        let sources_h = 52.0 * d + if source_cnt == 0 { 40.0 * d } else { source_cnt as f32 * bd_row_h + 14.0 * d };
        let show_devices = !self.stats_ui.snapshot.devices.is_empty() && self.stats_ui.snapshot.has_any_time;
        let dev_cnt = if show_devices { self.stats_ui.snapshot.devices.len().min(8) } else { 0 };
        let dev_row_h = 44.0 * d;
        let devices_h = if dev_cnt > 0 { 52.0 * d + dev_cnt as f32 * dev_row_h + 14.0 * d } else { 0.0 };
        let habits_h = 262.0 * d;

        let (col_l_x, col_l_w, col_r_x, col_r_w) = if two_col {
            let cw = (avail_w - gap) / 2.0;
            (left, cw, left + cw + gap, cw)
        } else {
            (left, avail_w, left, avail_w)
        };

        let mut yl = y;
        let mut yr = y;

        // Left column (or sequential on phone): Daily Activity -> Heatmap -> Habits -> Library
        let daily_rect = Rect::new(col_l_x, yl - scroll, col_l_w, daily_h);
        layout.daily_card = daily_rect;
        yl += daily_h + gap;

        let hm_rect = Rect::new(col_l_x, yl - scroll, col_l_w, heatmap_h);
        layout.heatmap_card = hm_rect;
        yl += heatmap_h + gap;

        if !two_col {
            yr = yl;
        }

        // Right column (or below Heatmap on phone): Most Time Spent -> Library -> Genres -> Sources -> Habits
        let titles_rect = Rect::new(col_r_x, yr - scroll, col_r_w, titles_h);
        layout.titles_card = titles_rect;
        yr += titles_h + gap;

        let place = |cy: &mut f32, cx: f32, cw: f32, ch: f32| -> Rect {
            let r = Rect::new(cx, *cy - scroll, cw, ch);
            *cy += ch + gap;
            r
        };
        if two_col {
            layout.library_card = place(&mut yl, col_l_x, col_l_w, library_h);
            layout.habits_card = place(&mut yl, col_l_x, col_l_w, habits_h);
        } else {
            layout.library_card = place(&mut yr, col_r_x, col_r_w, library_h);
        }
        layout.genres_card = place(&mut yr, col_r_x, col_r_w, genres_h);
        layout.sources_card = place(&mut yr, col_r_x, col_r_w, sources_h);
        if dev_cnt > 0 {
            layout.devices_card = Some(place(&mut yr, col_r_x, col_r_w, devices_h));
        }
        if !two_col {
            layout.habits_card = place(&mut yr, col_r_x, col_r_w, habits_h);
            yl = yr;
        }

        // Sub-rects inside Daily Activity Card
        {
            let c = layout.daily_card;
            let mw = 60.0 * d;
            let mh = 26.0 * d;
            let mg = 6.0 * d;
            let mx = c.x + c.w - 16.0 * d - 2.0 * mw - mg;
            let my = c.y + 15.0 * d;
            layout.daily_metric_pills = [
                (DailyMetric::Time, Rect::new(mx, my, mw, mh)),
                (DailyMetric::Units, Rect::new(mx + mw + mg, my, mw, mh)),
            ];
            let plot = Rect::new(c.x + 16.0 * d, c.y + 68.0 * d, c.w - 32.0 * d, 114.0 * d);
            layout.daily_plot = plot;
            let n = self.stats_ui.snapshot.daily_bars.len();
            if n > 0 {
                let slot_w = plot.w / n as f32;
                let bar_gap = (slot_w * 0.22).clamp(2.0 * d, 10.0 * d);
                let bar_w = (slot_w - bar_gap).max(3.0 * d);
                for i in 0..n {
                    let bx = plot.x + i as f32 * slot_w + (slot_w - bar_w) * 0.5;
                    layout.daily_bars.push(Rect::new(bx, plot.y, bar_w, plot.h));
                }
            }
        }

        // Sub-rects inside Heatmap Card (18 columns x 7 rows)
        {
            let c = layout.heatmap_card;
            let cols = 18usize;
            let rows = 7usize;
            let pad_x = 16.0 * d;
            let top_y = c.y + 48.0 * d;
            let avail_hm_w = c.w - 2.0 * pad_x;
            let avail_hm_h = (c.h - 78.0 * d).max(60.0 * d);
            let cell_gap = 3.0 * d;
            let cw = ((avail_hm_w - (cols as f32 - 1.0) * cell_gap) / cols as f32).min(
                (avail_hm_h - (rows as f32 - 1.0) * cell_gap) / rows as f32,
            );
            let cell_s = cw.max(6.0 * d);
            let grid_w = cols as f32 * cell_s + (cols as f32 - 1.0) * cell_gap;
            let start_x = c.x + (c.w - grid_w) * 0.5;
            for (idx, _) in self.stats_ui.snapshot.heatmap.iter().enumerate() {
                let col = idx / 7;
                let row = idx % 7;
                let cx = start_x + col as f32 * (cell_s + cell_gap);
                let cy = top_y + row as f32 * (cell_s + cell_gap);
                layout.heatmap_cells.push(Rect::new(cx, cy, cell_s, cell_s));
            }
        }

        // Sub-rects inside Top Titles Card
        {
            let c = layout.titles_card;
            let sw = 58.0 * d;
            let sh = 26.0 * d;
            let sg = 6.0 * d;
            let has_more = self.stats_ui.snapshot.top_titles.len() > STATS_TOP_TITLES_PREVIEW;
            let see_w = if has_more { 64.0 * d } else { 0.0 };
            let right_edge = c.x + c.w - 16.0 * d;
            if has_more {
                layout.titles_see_all = Some(Rect::new(right_edge - see_w, c.y + 15.0 * d, see_w, sh));
            }
            let sort_right = if has_more { right_edge - see_w - 8.0 * d } else { right_edge };
            let sx = sort_right - 2.0 * sw - sg;
            layout.titles_sort_pills = [
                (StatsSort::Time, Rect::new(sx, c.y + 15.0 * d, sw, sh)),
                (StatsSort::Count, Rect::new(sx + sw + sg, c.y + 15.0 * d, sw, sh)),
            ];
            let mut ry = c.y + 52.0 * d;
            for i in 0..title_cnt {
                layout.title_rows.push((i, Rect::new(c.x + 12.0 * d, ry, c.w - 24.0 * d, title_row_h)));
                ry += title_row_h;
            }
        }

        // Sub-rects inside Genres & Sources Cards
        {
            let c = layout.genres_card;
            if self.stats_ui.snapshot.top_genres.len() > STATS_TOP_BREAKDOWN_PREVIEW {
                layout.genres_see_all = Some(Rect::new(c.x + c.w - 80.0 * d, c.y + 15.0 * d, 64.0 * d, 24.0 * d));
            }
            let mut ry = c.y + 48.0 * d;
            for i in 0..genre_cnt {
                layout.genre_rows.push((i, Rect::new(c.x + 16.0 * d, ry, c.w - 32.0 * d, bd_row_h)));
                ry += bd_row_h;
            }
        }
        {
            let c = layout.sources_card;
            if self.stats_ui.snapshot.top_sources.len() > STATS_TOP_BREAKDOWN_PREVIEW {
                layout.sources_see_all = Some(Rect::new(c.x + c.w - 80.0 * d, c.y + 15.0 * d, 64.0 * d, 24.0 * d));
            }
            let mut ry = c.y + 48.0 * d;
            for i in 0..source_cnt {
                layout.source_rows.push((i, Rect::new(c.x + 16.0 * d, ry, c.w - 32.0 * d, bd_row_h)));
                ry += bd_row_h;
            }
        }

        if let Some(c) = layout.devices_card {
            let mut ry = c.y + 48.0 * d;
            for dev in self.stats_ui.snapshot.devices.iter().take(dev_cnt) {
                layout.device_rows.push((dev.dev_id, Rect::new(c.x + 12.0 * d, ry, c.w - 24.0 * d, dev_row_h)));
                ry += dev_row_h;
            }
        }

        // Sub-rects inside Habits Card
        {
            let c = layout.habits_card;
            let pad = 16.0 * d;
            let inner_w = c.w - 2.0 * pad;
            layout.hourly_plot = Rect::new(c.x + pad, c.y + 64.0 * d, inner_w, 64.0 * d);
            layout.dow_plot = Rect::new(c.x + pad, c.y + 162.0 * d, inner_w, 54.0 * d);
        }

        let bottom = yl.max(yr) + 28.0 * d;
        layout.content_h = (bottom - top_start).max(0.0);
        layout
    }

    /// Computes layout for the "See all" drill-down list (`Screen::StatisticsList`).
    pub fn statistics_list_layout(&self, kind: StatsListKind) -> StatsListLayout {
        let d = self.density;
        let margin = 16.0 * d;
        let left = margin;
        let avail_w = (self.width - 2.0 * margin).max(200.0 * d);
        let top_start = self.header_bottom() + 10.0 * d;
        let scroll = self.scroll_y;

        let mut layout = StatsListLayout::default();
        let mut y = top_start;

        let pill_w = 88.0 * d;
        let pill_h = 30.0 * d;
        layout.sort_pills = [
            (StatsSort::Time, Rect::new(left, y - scroll, pill_w, pill_h)),
            (StatsSort::Count, Rect::new(left + pill_w + 8.0 * d, y - scroll, pill_w, pill_h)),
        ];
        y += pill_h + 12.0 * d;

        let (count, row_h) = match kind {
            StatsListKind::Titles => (self.stats_ui.snapshot.top_titles.len(), 62.0 * d),
            StatsListKind::Genres => (self.stats_ui.snapshot.top_genres.len(), 44.0 * d),
            StatsListKind::Sources => (self.stats_ui.snapshot.top_sources.len(), 44.0 * d),
        };
        for i in 0..count {
            layout.rows.push((i, Rect::new(left, y - scroll, avail_w, row_h)));
            y += row_h + 4.0 * d;
        }
        layout.content_h = (y + 24.0 * d - top_start).max(0.0);
        layout
    }

    /// Maximum vertical scroll on `Screen::Statistics` or `Screen::StatisticsList`.
    pub fn statistics_max_scroll(&self) -> f32 {
        let top = self.header_bottom() + 10.0 * self.density;
        let content_h = match self.screen {
            Screen::Statistics => self.statistics_layout().content_h,
            Screen::StatisticsList(k) => self.statistics_list_layout(k).content_h,
            _ => 0.0,
        };
        self.scroll_max_from(content_h, top)
    }

    /// Handles taps/clicks on `Screen::Statistics`.
    pub(crate) fn handle_statistics_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if y < self.header_bottom() {
            return;
        }

        let lay = self.statistics_layout();

        for (m, r) in lay.media_pills {
            if r.contains(x, y) {
                if self.stats_ui.filter.media != m {
                    self.stats_ui.filter.media = m;
                    self.stats_ui.selected_bar = None;
                    self.stats_ui.selected_heatmap = None;
                    self.reload_statistics(db);
                }
                return;
            }
        }
        for (rg, r) in lay.range_pills {
            if r.contains(x, y) {
                if self.stats_ui.filter.range != rg {
                    self.stats_ui.filter.range = rg;
                    self.stats_ui.selected_bar = None;
                    self.reload_statistics(db);
                }
                return;
            }
        }
        for (dev_opt, r) in lay.device_pills {
            if r.contains(x, y) {
                if self.stats_ui.filter.dev_id != dev_opt {
                    self.stats_ui.filter.dev_id = dev_opt;
                    self.stats_ui.selected_bar = None;
                    self.stats_ui.selected_heatmap = None;
                    self.reload_statistics(db);
                }
                return;
            }
        }
        for (dev_id, r) in lay.device_rows {
            if r.contains(x, y) {
                if self.stats_ui.snapshot.devices.len() > 1 {
                    let next = if self.stats_ui.filter.dev_id == Some(dev_id) {
                        None
                    } else {
                        Some(dev_id)
                    };
                    self.stats_ui.filter.dev_id = next;
                    self.stats_ui.selected_bar = None;
                    self.stats_ui.selected_heatmap = None;
                    self.reload_statistics(db);
                }
                return;
            }
        }
        for (dm, r) in lay.daily_metric_pills {
            if r.contains(x, y) {
                self.stats_ui.daily_metric = dm;
                return;
            }
        }
        for (i, r) in lay.daily_bars.iter().enumerate() {
            if r.contains(x, y) {
                self.stats_ui.selected_bar = if self.stats_ui.selected_bar == Some(i) { None } else { Some(i) };
                return;
            }
        }
        for (i, r) in lay.heatmap_cells.iter().enumerate() {
            if r.contains(x, y) {
                if self.stats_ui.snapshot.heatmap.get(i).is_some_and(|c| !c.future) {
                    self.stats_ui.selected_heatmap =
                        if self.stats_ui.selected_heatmap == Some(i) { None } else { Some(i) };
                }
                return;
            }
        }
        for (st, r) in lay.titles_sort_pills {
            if r.contains(x, y) {
                self.stats_ui.user_picked_sort = true;
                if self.stats_ui.filter.sort != st {
                    self.stats_ui.filter.sort = st;
                    self.reload_statistics(db);
                }
                return;
            }
        }
        if lay.titles_see_all.is_some_and(|r| r.contains(x, y)) {
            self.push_screen(Screen::StatisticsList(StatsListKind::Titles));
            return;
        }
        if lay.genres_see_all.is_some_and(|r| r.contains(x, y)) {
            self.push_screen(Screen::StatisticsList(StatsListKind::Genres));
            return;
        }
        if lay.sources_see_all.is_some_and(|r| r.contains(x, y)) {
            self.push_screen(Screen::StatisticsList(StatsListKind::Sources));
            return;
        }
        for (idx, r) in lay.title_rows {
            if r.contains(x, y) {
                if let Some(t) = self.stats_ui.snapshot.top_titles.get(idx).cloned() {
                    self.open_stats_title(t.manga_id, db);
                }
                return;
            }
        }
    }

    /// Handles taps/clicks on `Screen::StatisticsList`.
    pub(crate) fn handle_statistics_list_tap(&mut self, kind: StatsListKind, x: f32, y: f32, db: &MangaDb) {
        if y < self.header_bottom() {
            return;
        }
        let lay = self.statistics_list_layout(kind);
        for (st, r) in lay.sort_pills {
            if r.contains(x, y) {
                self.stats_ui.user_picked_sort = true;
                if self.stats_ui.filter.sort != st {
                    self.stats_ui.filter.sort = st;
                    self.reload_statistics(db);
                }
                return;
            }
        }
        if kind == StatsListKind::Titles {
            for (idx, r) in lay.rows {
                if r.contains(x, y) {
                    if let Some(t) = self.stats_ui.snapshot.top_titles.get(idx).cloned() {
                        self.open_stats_title(t.manga_id, db);
                    }
                    return;
                }
            }
        }
    }

    fn open_stats_title(&mut self, manga_id: i64, db: &MangaDb) {
        if let Ok(Some(m)) = db.get_manga_by_id(manga_id) {
            if !m.is_private {
                self.open_manga_detail(m, db);
            }
        }
    }
}
