//! Compact usage statistics storage (`usage_devices`, `usage_daily`, `usage_habits`) and
//! aggregation queries for the Statistics screen.
//!
//! Design goals:
//! - Small integer keys + `WITHOUT ROWID` tables keep disk footprint under ~50 KB/year.
//! - Per-device G-Counter buckets merge losslessly via `MAX` across DIY Holo Sync & QR transfers.
//! - Private Vault (`is_private != 0`) titles are strictly excluded from both recording and queries.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{Connection, OptionalExtension, params};

use crate::db::MangaDb;

/// Which media side the Statistics dashboard is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatsMedia {
    #[default]
    All,
    Manga,
    Anime,
    Novel,
}

impl StatsMedia {
    pub fn kind_filter(self) -> Option<i32> {
        match self {
            StatsMedia::All => None,
            StatsMedia::Manga => Some(0),
            StatsMedia::Anime => Some(1),
            StatsMedia::Novel => Some(2),
        }
    }
}

/// Time window for activity charts and top leaderboards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatsRange {
    Days7,
    #[default]
    Days30,
    Year,
    AllTime,
}

/// Ranking metric for Top Titles / Genres / Sources.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatsSort {
    #[default]
    Time,
    Count,
}

/// Metric shown on the Daily Activity bar chart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DailyMetric {
    #[default]
    Time,
    Units,
}

/// Which "See all" drill-down list is open (if any).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsListKind {
    Titles,
    Genres,
    Sources,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatsFilter {
    pub media: StatsMedia,
    pub range: StatsRange,
    pub sort: StatsSort,
    /// `None` = all synced devices combined; `Some(dev_id)` = filter to one device.
    pub dev_id: Option<i64>,
}

/// Per-device reading/watching summary inside the selected media & time range.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceStat {
    pub dev_id: i64,
    pub uuid: String,
    pub name: String,
    pub is_this_device: bool,
    pub dur_s: i64,
    pub manga_s: i64,
    pub anime_s: i64,
    pub novel_s: i64,
    pub units: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DailyBar {
    /// Start `day_id` of this bar (exact day for 7D/30D; first day of month for Year/AllTime).
    pub day_id: i64,
    pub label: String,
    pub detail_label: String,
    pub is_monthly: bool,
    pub manga_s: i64,
    pub anime_s: i64,
    pub novel_s: i64,
    pub manga_units: i64,
    pub anime_units: i64,
    pub novel_units: i64,
    pub pages: i64,
}

impl DailyBar {
    pub fn total_s(&self) -> i64 {
        self.manga_s + self.anime_s + self.novel_s
    }

    pub fn total_units(&self) -> i64 {
        self.manga_units + self.anime_units + self.novel_units
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeatmapCell {
    pub day_id: i64,
    pub dur_s: i64,
    pub units: i64,
    /// 0 = none, 1..=4 = relative intensity quartile.
    pub level: u8,
    pub future: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleStat {
    pub manga_id: i64,
    pub source_id: i64,
    pub url: String,
    pub title: String,
    pub thumbnail_url: String,
    pub kind: i32,
    pub dur_s: i64,
    pub units_done: i64,
    pub total_units: i64,
    pub pages: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BreakdownStat {
    pub id: i64,
    pub name: String,
    pub dur_s: i64,
    pub count: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryStats {
    pub in_library: i64,
    pub completed: i64,
    pub started: i64,
    pub unread: i64,
    pub downloaded_chapters: i64,
    pub tracked_titles: i64,
    pub mean_score: Option<f32>,
    pub scored_count: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatsSnapshot {
    pub read_time_s: i64,
    pub watch_time_s: i64,
    pub novel_time_s: i64,
    pub total_time_s: i64,
    pub chapters_read: i64,
    pub episodes_watched: i64,
    pub novel_chapters_read: i64,
    pub pages_read: i64,
    pub current_streak: u32,
    pub longest_streak: u32,
    pub active_days: u32,
    pub daily_bars: Vec<DailyBar>,
    pub daily_avg_s: i64,
    pub daily_avg_units: f32,
    pub best_day: Option<DailyBar>,
    pub heatmap: Vec<HeatmapCell>,
    pub top_titles: Vec<TitleStat>,
    pub library: LibraryStats,
    pub top_genres: Vec<BreakdownStat>,
    pub top_sources: Vec<BreakdownStat>,
    pub devices: Vec<DeviceStat>,
    pub hourly_s: [i64; 24],
    pub dow_s: [i64; 7],
    pub avg_pages_per_min: Option<f32>,
    pub avg_min_per_chapter: Option<f32>,
    /// True if any non-private recorded duration exists across the DB (drives Day-1 default sort).
    pub has_any_time: bool,
}

/// Raw daily bucket row used for Sync & backup export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageDailyExport {
    pub device_uuid: String,
    pub device_name: String,
    pub day_id: i64,
    pub source_id: i64,
    pub manga_url: String,
    pub dur_s: i64,
    pub units: i64,
    pub pages: i64,
}

/// Raw habit bucket row used for Sync & backup export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageHabitExport {
    pub device_uuid: String,
    pub slot: i64,
    pub dur_s: i64,
}

const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const DOW_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// Initializes the ultra-compact statistics tables and `history.read_duration_ms`.
pub(crate) fn init_stats_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS usage_devices (
            id   INTEGER PRIMARY KEY,
            uuid TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS usage_daily (
            day_id   INTEGER NOT NULL,
            manga_id INTEGER NOT NULL REFERENCES manga(id) ON DELETE CASCADE,
            dev_id   INTEGER NOT NULL,
            dur_s    INTEGER NOT NULL DEFAULT 0,
            units    INTEGER NOT NULL DEFAULT 0,
            pages    INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (day_id, manga_id, dev_id)
        ) WITHOUT ROWID;

        CREATE TABLE IF NOT EXISTS usage_habits (
            dev_id INTEGER NOT NULL,
            slot   INTEGER NOT NULL,
            dur_s  INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (dev_id, slot)
        ) WITHOUT ROWID;",
    )?;
    let _ = conn.execute(
        "ALTER TABLE usage_devices ADD COLUMN name TEXT NOT NULL DEFAULT ''",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE history ADD COLUMN read_duration_ms INTEGER NOT NULL DEFAULT 0",
        [],
    );
    Ok(())
}

/// Packs `(kind: 0=manga|1=anime|2=novel, dow: 0..6 Mon..Sun, hour: 0..23)` into a 10-bit integer.
/// Backward-compatible with legacy 9-bit slots (bits 8..10 = `0` for manga, `1` for anime, `2` for novel).
pub const fn pack_habit_slot(kind: i32, dow: u8, hour: u8) -> i64 {
    (((kind & 3) as i64) << 8) | (((dow % 7) as i64) << 5) | ((hour % 24) as i64)
}

/// Unpacks a habit slot into `(kind, dow_mon0, hour_0_23)`.
pub const fn unpack_habit_slot(slot: i64) -> (i32, usize, usize) {
    let kind = ((slot >> 8) & 3) as i32;
    let dow = ((slot >> 5) & 7) as usize;
    let hour = (slot & 31) as usize;
    (kind, if dow < 7 { dow } else { 6 }, if hour < 24 { hour } else { 23 })
}

/// Converts `(now_ms, tz_offset_ms)` into `(local_day_id, dow_mon0, hour_0_23)`.
pub fn local_time_parts(now_ms: i64, tz_offset_ms: i64) -> (i64, u8, u8) {
    let local_ms = now_ms.saturating_add(tz_offset_ms);
    let day_id = local_ms.div_euclid(86_400_000);
    // 1970-01-01 was Thursday (index 3 when Mon = 0 .. Sun = 6).
    let dow = (day_id + 3).rem_euclid(7) as u8;
    let hour = (local_ms.rem_euclid(86_400_000) / 3_600_000) as u8;
    (day_id, dow, hour)
}

/// Converts days since 1970-01-01 to proleptic Gregorian `(year, month 1..12, day 1..31)`.
pub fn civil_from_day_id(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// Converts proleptic Gregorian `(year, month 1..12, day 1..31)` to days since 1970-01-01.
pub fn day_id_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m_i = i64::from(m);
    let doy = (153 * (m_i + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Formats seconds cleanly for stat cards: e.g. `0m`, `42s`, `18m`, `3h 12m`, `124h 05m`.
pub fn format_duration_s(total_s: i64) -> String {
    let s = total_s.max(0);
    if s == 0 {
        return "0m".into();
    }
    if s < 60 {
        return format!("{s}s");
    }
    let total_m = s / 60;
    let h = total_m / 60;
    let m = total_m % 60;
    if h == 0 {
        format!("{m}m")
    } else if m == 0 {
        format!("{h}h")
    } else {
        format!("{h}h {m:02}m")
    }
}

/// Computes `(current_streak, longest_streak)` from a sorted, deduplicated list of active `day_id`s.
pub fn compute_streaks(active_days: &[i64], today_id: i64) -> (u32, u32) {
    if active_days.is_empty() {
        return (0, 0);
    }
    let mut longest = 1u32;
    let mut run = 1u32;
    for w in active_days.windows(2) {
        if w[1] == w[0] + 1 {
            run += 1;
            longest = longest.max(run);
        } else if w[1] > w[0] {
            run = 1;
        }
    }
    let last = *active_days.last().unwrap();
    let current = if last == today_id || last == today_id - 1 {
        let mut c = 1u32;
        for i in (1..active_days.len()).rev() {
            if active_days[i] == active_days[i - 1] + 1 {
                c += 1;
            } else {
                break;
            }
        }
        c
    } else {
        0
    };
    (current, longest)
}

fn day_short_label(day_id: i64, seven_day: bool) -> String {
    if seven_day {
        let dow = (day_id + 3).rem_euclid(7) as usize;
        DOW_SHORT[dow].into()
    } else {
        let (_, _, d) = civil_from_day_id(day_id);
        d.to_string()
    }
}

fn day_detail_label(day_id: i64) -> String {
    let dow = (day_id + 3).rem_euclid(7) as usize;
    let (y, m, d) = civil_from_day_id(day_id);
    format!("{} {} {}, {}", DOW_SHORT[dow], MONTHS_SHORT[(m - 1) as usize], d, y)
}

fn month_key(day_id: i64) -> i64 {
    let (y, m, _) = civil_from_day_id(day_id);
    y * 12 + i64::from(m - 1)
}

fn month_labels(ym: i64) -> (i64, String, String) {
    let y = ym.div_euclid(12);
    let m = (ym.rem_euclid(12) + 1) as u32;
    let first_day = day_id_from_civil(y, m, 1);
    let short = MONTHS_SHORT[(m - 1) as usize].to_string();
    let detail = format!("{short} {y}");
    (first_day, short, detail)
}

impl MangaDb {
    /// Looks up or inserts the compact integer id for `device_uuid`, optionally updating its name.
    pub fn ensure_usage_device(&self, uuid: &str) -> rusqlite::Result<i64> {
        self.ensure_usage_device_named(uuid, "")
    }

    pub fn ensure_usage_device_named(&self, uuid: &str, name: &str) -> rusqlite::Result<i64> {
        let clean = if uuid.trim().is_empty() { "local" } else { uuid.trim() };
        let clean_name = name.trim();
        self.conn().execute(
            "INSERT INTO usage_devices (uuid, name) VALUES (?1, ?2)
             ON CONFLICT(uuid) DO UPDATE SET
               name = CASE WHEN excluded.name != '' THEN excluded.name ELSE usage_devices.name END",
            params![clean, clean_name],
        )?;
        self.conn().query_row(
            "SELECT id FROM usage_devices WHERE uuid = ?1",
            params![clean],
            |r| r.get(0),
        )
    }

    /// Saves a friendly name for this device (used in Statistics & Sync).
    pub fn set_local_device_name(&self, name: &str) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let _ = self.set_setting("local_device_name", trimmed);
        let uuid = self.sync_device_id();
        let _ = self.ensure_usage_device_named(&uuid, trimmed);
    }

    /// Returns this device's saved friendly name (empty if unknown).
    pub fn local_device_name(&self) -> String {
        self.get_setting("local_device_name").unwrap_or_default()
    }

    /// Reads the synced statistics reset watermark (0 if never reset).
    pub fn stats_reset_ms(&self) -> i64 {
        self.get_setting("stats_reset_ms")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0)
    }

    /// Records active reading/watching time, completed units, and/or pages turned.
    /// Private Vault titles (`is_private != 0`) are silently ignored.
    #[allow(clippy::too_many_arguments)]
    pub fn record_usage(
        &self,
        day_id: i64,
        manga_id: i64,
        kind: i32,
        dow: u8,
        hour: u8,
        dur_s: i64,
        units: i64,
        pages: i64,
        chapter_id: Option<i64>,
        queue_sync: bool,
    ) -> rusqlite::Result<()> {
        let dur_s = dur_s.max(0);
        let units = units.max(0);
        let pages = pages.max(0);
        if dur_s == 0 && units == 0 && pages == 0 {
            return Ok(());
        }
        let meta: Option<(i64, String, i32, i32)> = self
            .conn()
            .query_row(
                "SELECT source_id, url, kind, is_private FROM manga WHERE id = ?1",
                params![manga_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((source_id, manga_url, db_kind, is_private)) = meta else {
            return Ok(());
        };
        if is_private != 0 {
            return Ok(());
        }
        let dev_uuid = self.sync_device_id();
        let dev_name = self.local_device_name();
        let dev_id = self.ensure_usage_device_named(&dev_uuid, &dev_name)?;
        self.conn().execute(
            "INSERT INTO usage_daily (day_id, manga_id, dev_id, dur_s, units, pages)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(day_id, manga_id, dev_id) DO UPDATE SET
               dur_s = dur_s + excluded.dur_s,
               units = units + excluded.units,
               pages = pages + excluded.pages",
            params![day_id, manga_id, dev_id, dur_s, units, pages],
        )?;
        let eff_kind = if matches!(db_kind, 1 | 2) {
            db_kind
        } else if matches!(kind, 1 | 2) {
            kind
        } else {
            0
        };
        let slot = pack_habit_slot(eff_kind, dow, hour);
        if dur_s > 0 {
            self.conn().execute(
                "INSERT INTO usage_habits (dev_id, slot, dur_s)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(dev_id, slot) DO UPDATE SET
                   dur_s = dur_s + excluded.dur_s",
                params![dev_id, slot, dur_s],
            )?;
            if let Some(cid) = chapter_id {
                let _ = self.conn().execute(
                    "UPDATE history SET read_duration_ms = read_duration_ms + ?1 WHERE chapter_id = ?2",
                    params![dur_s.saturating_mul(1000), cid],
                );
            }
        }
        if queue_sync && self.sync_active() {
            let (cur_dur, cur_units, cur_pages): (i64, i64, i64) = self.conn().query_row(
                "SELECT dur_s, units, pages FROM usage_daily WHERE day_id = ?1 AND manga_id = ?2 AND dev_id = ?3",
                params![day_id, manga_id, dev_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            let habit_dur: i64 = if dur_s > 0 {
                self.conn()
                    .query_row(
                        "SELECT dur_s FROM usage_habits WHERE dev_id = ?1 AND slot = ?2",
                        params![dev_id, slot],
                        |r| r.get(0),
                    )
                    .unwrap_or(0)
            } else {
                0
            };
            self.queue_usage_sync(
                &dev_uuid,
                &dev_name,
                day_id,
                source_id,
                &manga_url,
                cur_dur,
                cur_units,
                cur_pages,
                if dur_s > 0 { Some((slot, habit_dur)) } else { None },
            );
        }
        Ok(())
    }

    /// Merges a synced or backed-up daily usage bucket using CRDT `MAX` per `(day, manga, device)`.
    pub fn apply_usage_daily_max(
        &self,
        dev_uuid: &str,
        day_id: i64,
        manga_id: i64,
        dur_s: i64,
        units: i64,
        pages: i64,
    ) -> rusqlite::Result<()> {
        let dur_s = dur_s.max(0);
        let units = units.max(0);
        let pages = pages.max(0);
        if dur_s == 0 && units == 0 && pages == 0 {
            return Ok(());
        }
        let is_private: Option<i32> = self
            .conn()
            .query_row("SELECT is_private FROM manga WHERE id = ?1", params![manga_id], |r| r.get(0))
            .optional()?;
        if is_private != Some(0) {
            return Ok(());
        }
        let dev_id = self.ensure_usage_device(dev_uuid)?;
        self.conn().execute(
            "INSERT INTO usage_daily (day_id, manga_id, dev_id, dur_s, units, pages)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(day_id, manga_id, dev_id) DO UPDATE SET
               dur_s = MAX(dur_s, excluded.dur_s),
               units = MAX(units, excluded.units),
               pages = MAX(pages, excluded.pages)",
            params![day_id, manga_id, dev_id, dur_s, units, pages],
        )?;
        Ok(())
    }

    /// Merges a synced or backed-up habit bucket using CRDT `MAX` per `(device, slot)`.
    pub fn apply_usage_habit_max(&self, dev_uuid: &str, slot: i64, dur_s: i64) -> rusqlite::Result<()> {
        let dur_s = dur_s.max(0);
        if dur_s == 0 {
            return Ok(());
        }
        let dev_id = self.ensure_usage_device(dev_uuid)?;
        self.conn().execute(
            "INSERT INTO usage_habits (dev_id, slot, dur_s)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(dev_id, slot) DO UPDATE SET
               dur_s = MAX(dur_s, excluded.dur_s)",
            params![dev_id, slot, dur_s],
        )?;
        Ok(())
    }

    /// Clears all recorded usage statistics and records a synced reset watermark.
    pub fn reset_statistics(&self, now_ms: i64, queue_sync: bool) -> rusqlite::Result<()> {
        self.conn().execute("DELETE FROM usage_daily", [])?;
        self.conn().execute("DELETE FROM usage_habits", [])?;
        let _ = self.conn().execute("UPDATE history SET read_duration_ms = 0 WHERE read_duration_ms != 0", []);
        let prev = self.stats_reset_ms();
        let next = now_ms.max(prev);
        self.set_setting("stats_reset_ms", &next.to_string())?;
        if queue_sync && self.sync_active() {
            self.queue_stats_reset_sync(next);
        }
        Ok(())
    }

    /// Exports all non-private daily buckets (for backup / QR / sync).
    pub fn export_usage_daily(&self) -> rusqlite::Result<Vec<UsageDailyExport>> {
        let mut stmt = self.conn().prepare(
            "SELECT d.uuid, d.name, u.day_id, m.source_id, m.url, u.dur_s, u.units, u.pages
             FROM usage_daily u
             JOIN usage_devices d ON d.id = u.dev_id
             JOIN manga m ON m.id = u.manga_id
             WHERE m.is_private = 0
             ORDER BY u.day_id ASC, m.id ASC, d.id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(UsageDailyExport {
                device_uuid: r.get(0)?,
                device_name: r.get(1)?,
                day_id: r.get(2)?,
                source_id: r.get(3)?,
                manga_url: r.get(4)?,
                dur_s: r.get(5)?,
                units: r.get(6)?,
                pages: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Exports all habit buckets (for backup / QR / sync).
    pub fn export_usage_habits(&self) -> rusqlite::Result<Vec<UsageHabitExport>> {
        let mut stmt = self.conn().prepare(
            "SELECT d.uuid, h.slot, h.dur_s
             FROM usage_habits h
             JOIN usage_devices d ON d.id = h.dev_id
             WHERE h.dur_s > 0
             ORDER BY d.id ASC, h.slot ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(UsageHabitExport {
                device_uuid: r.get(0)?,
                slot: r.get(1)?,
                dur_s: r.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Computes the complete Statistics dashboard snapshot for the given filter and local `today_id`.
    pub fn compute_statistics(
        &self,
        filter: StatsFilter,
        today_id: i64,
        source_names: &HashMap<i64, String>,
    ) -> rusqlite::Result<StatsSnapshot> {
        let mut out = StatsSnapshot::default();
        let kind_opt = filter.media.kind_filter();

        // 1. Check whether any recorded time exists at all (non-private).
        let any_dur: i64 = self
            .conn()
            .query_row(
                "SELECT COALESCE(SUM(u.dur_s), 0)
                 FROM usage_daily u
                 JOIN manga m ON m.id = u.manga_id
                 WHERE m.is_private = 0",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        out.has_any_time = any_dur > 0;

        // Date window start (inclusive).
        let min_day_id: Option<i64> = match filter.range {
            StatsRange::Days7 => Some(today_id - 6),
            StatsRange::Days30 => Some(today_id - 29),
            StatsRange::Year => Some(today_id - 364),
            StatsRange::AllTime => None,
        };

        // 2. Scan usage_daily joined to non-private manga once: tiny table, <1ms in RAM.
        // Also collect per-device totals across ALL devices so the device switcher & breakdown card stay populated.
        let local_uuid = self.sync_device_id();
        let mut dev_meta: HashMap<i64, (String, String)> = HashMap::new(); // dev_id -> (uuid, name)
        if let Ok(mut stmt) = self.conn().prepare("SELECT id, uuid, name FROM usage_devices") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
            }) {
                for (id, uuid, name) in rows.flatten() {
                    dev_meta.insert(id, (uuid, name));
                }
            }
        }
        let mut dev_totals: HashMap<i64, (i64, i64, i64, i64)> = HashMap::new(); // dev_id -> (manga_s, anime_s, novel_s, units)
        let mut dev_seen_any: std::collections::HashSet<i64> = std::collections::HashSet::new();

        #[derive(Default)]
        struct DayAgg {
            manga_s: i64,
            anime_s: i64,
            novel_s: i64,
            manga_units: i64,
            anime_units: i64,
            novel_units: i64,
            pages: i64,
        }
        let mut all_days_filtered: BTreeMap<i64, DayAgg> = BTreeMap::new();
        let mut range_days: BTreeMap<i64, DayAgg> = BTreeMap::new();
        let mut title_usage: HashMap<i64, (i64, i64, i64)> = HashMap::new(); // manga_id -> (dur_s, units, pages)

        {
            let mut stmt = self.conn().prepare(
                "SELECT u.day_id, u.manga_id, u.dev_id, m.kind, u.dur_s, u.units, u.pages
                 FROM usage_daily u
                 JOIN manga m ON m.id = u.manga_id
                 WHERE m.is_private = 0",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i32>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })?;
            for r in rows {
                let (day_id, manga_id, dev_id, kind, dur_s, units, pages) = r?;
                dev_seen_any.insert(dev_id);
                if let Some(want) = kind_opt {
                    if kind != want {
                        continue;
                    }
                }
                let in_range = min_day_id.is_none_or(|lo| day_id >= lo) && day_id <= today_id;
                if in_range {
                    let dt = dev_totals.entry(dev_id).or_insert((0, 0, 0, 0));
                    match kind {
                        1 => dt.1 += dur_s,
                        2 => dt.2 += dur_s,
                        _ => dt.0 += dur_s,
                    }
                    dt.3 += units;
                }
                if let Some(want_dev) = filter.dev_id {
                    if dev_id != want_dev {
                        continue;
                    }
                }
                let e = all_days_filtered.entry(day_id).or_default();
                match kind {
                    1 => {
                        e.anime_s += dur_s;
                        e.anime_units += units;
                    }
                    2 => {
                        e.novel_s += dur_s;
                        e.novel_units += units;
                    }
                    _ => {
                        e.manga_s += dur_s;
                        e.manga_units += units;
                    }
                }
                e.pages += pages;

                if in_range {
                    let re = range_days.entry(day_id).or_default();
                    match kind {
                        1 => {
                            re.anime_s += dur_s;
                            re.anime_units += units;
                            out.watch_time_s += dur_s;
                        }
                        2 => {
                            re.novel_s += dur_s;
                            re.novel_units += units;
                            out.novel_time_s += dur_s;
                        }
                        _ => {
                            re.manga_s += dur_s;
                            re.manga_units += units;
                            out.read_time_s += dur_s;
                        }
                    }
                    re.pages += pages;
                    out.pages_read += pages;

                    let tu = title_usage.entry(manga_id).or_insert((0, 0, 0));
                    tu.0 += dur_s;
                    tu.1 += units;
                    tu.2 += pages;
                }
            }
        }
        out.total_time_s = out.read_time_s + out.watch_time_s + out.novel_time_s;

        // Build per-device breakdown list across all devices that have any recorded usage.
        let mut fallback_idx = 1usize;
        let mut dev_ids_sorted: Vec<i64> = dev_seen_any.into_iter().collect();
        dev_ids_sorted.sort_unstable();
        for did in dev_ids_sorted {
            let (uuid, raw_name) = dev_meta.get(&did).cloned().unwrap_or_default();
            let is_this = uuid == local_uuid;
            let name = if !raw_name.trim().is_empty() {
                raw_name
            } else if is_this {
                let ln = self.local_device_name();
                if ln.is_empty() { "This device".to_string() } else { ln }
            } else if uuid == "mihon-import" {
                "Mihon import".to_string()
            } else {
                fallback_idx += 1;
                format!("Device {fallback_idx}")
            };
            let (ms, ans, ns, un) = dev_totals.get(&did).copied().unwrap_or((0, 0, 0, 0));
            out.devices.push(DeviceStat {
                dev_id: did,
                uuid,
                name,
                is_this_device: is_this,
                dur_s: ms + ans + ns,
                manga_s: ms,
                anime_s: ans,
                novel_s: ns,
                units: un,
            });
        }
        out.devices.sort_by(|a, b| {
            b.dur_s
                .cmp(&a.dur_s)
                .then_with(|| b.is_this_device.cmp(&a.is_this_device))
                .then_with(|| a.name.cmp(&b.name))
        });

        // 3. Streaks & active days (across all time for this media scope: >= 60s OR >= 1 unit).
        let active_day_ids: Vec<i64> = all_days_filtered
            .iter()
            .filter(|(d, a)| {
                **d <= today_id
                    && ((a.manga_s + a.anime_s + a.novel_s) >= 60
                        || (a.manga_units + a.anime_units + a.novel_units) >= 1)
            })
            .map(|(&d, _)| d)
            .collect();
        out.active_days = active_day_ids.len() as u32;
        let (cur_s, long_s) = compute_streaks(&active_day_ids, today_id);
        out.current_streak = cur_s;
        out.longest_streak = long_s;

        // 4. Chapters read / episodes watched / novel chapters read.
        // For AllTime across all devices, show true lifetime totals from chapters table so Day-1 is populated immediately.
        // When filtering to a specific device or 7D/30D/Year, show recorded completions for that filter.
        if filter.range == StatsRange::AllTime && filter.dev_id.is_none() {
            let mut stmt = self.conn().prepare(
                "SELECT m.kind, COUNT(*)
                 FROM chapters c
                 JOIN manga m ON m.id = c.manga_id
                 WHERE m.is_private = 0 AND c.read != 0
                 GROUP BY m.kind",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?)))?;
            for r in rows {
                let (k, cnt) = r?;
                if kind_opt.is_none_or(|w| w == k) {
                    match k {
                        1 => out.episodes_watched = cnt,
                        2 => out.novel_chapters_read = cnt,
                        _ => out.chapters_read = cnt,
                    }
                }
            }
        } else {
            for a in range_days.values() {
                out.chapters_read += a.manga_units;
                out.episodes_watched += a.anime_units;
                out.novel_chapters_read += a.novel_units;
            }
        }

        // 5. Daily / monthly activity bars, average, and best day.
        let mut best_day: Option<DailyBar> = None;
        let mut total_range_units = 0i64;
        for (&d, a) in &range_days {
            let bar = DailyBar {
                day_id: d,
                label: day_short_label(d, false),
                detail_label: day_detail_label(d),
                is_monthly: false,
                manga_s: a.manga_s,
                anime_s: a.anime_s,
                novel_s: a.novel_s,
                manga_units: a.manga_units,
                anime_units: a.anime_units,
                novel_units: a.novel_units,
                pages: a.pages,
            };
            total_range_units += bar.total_units();
            let better = match &best_day {
                None => bar.total_s() > 0 || bar.total_units() > 0,
                Some(prev) => {
                    bar.total_s() > prev.total_s()
                        || (bar.total_s() == prev.total_s() && bar.total_units() > prev.total_units())
                }
            };
            if better {
                best_day = Some(bar);
            }
        }
        out.best_day = best_day;

        let span_days: i64 = match filter.range {
            StatsRange::Days7 => 7,
            StatsRange::Days30 => 30,
            StatsRange::Year => {
                if let Some((&first, _)) = range_days.iter().next() {
                    (today_id - first + 1).clamp(1, 365)
                } else {
                    1
                }
            }
            StatsRange::AllTime => {
                if let Some((&first, _)) = range_days.iter().next() {
                    (today_id - first + 1).max(1)
                } else {
                    1
                }
            }
        };
        out.daily_avg_s = out.total_time_s / span_days;
        out.daily_avg_units = total_range_units as f32 / span_days as f32;

        match filter.range {
            StatsRange::Days7 | StatsRange::Days30 => {
                let n = if filter.range == StatsRange::Days7 { 7 } else { 30 };
                let start = today_id - (n - 1);
                for d in start..=today_id {
                    let a = range_days.get(&d);
                    out.daily_bars.push(DailyBar {
                        day_id: d,
                        label: day_short_label(d, n == 7),
                        detail_label: day_detail_label(d),
                        is_monthly: false,
                        manga_s: a.map_or(0, |x| x.manga_s),
                        anime_s: a.map_or(0, |x| x.anime_s),
                        novel_s: a.map_or(0, |x| x.novel_s),
                        manga_units: a.map_or(0, |x| x.manga_units),
                        anime_units: a.map_or(0, |x| x.anime_units),
                        novel_units: a.map_or(0, |x| x.novel_units),
                        pages: a.map_or(0, |x| x.pages),
                    });
                }
            }
            StatsRange::Year | StatsRange::AllTime => {
                let cur_ym = month_key(today_id);
                let start_ym = if filter.range == StatsRange::Year {
                    cur_ym - 11
                } else if let Some((&first, _)) = range_days.iter().next() {
                    month_key(first).max(cur_ym - 23).min(cur_ym - 11)
                } else {
                    cur_ym - 11
                };
                let mut by_month: BTreeMap<i64, DayAgg> = BTreeMap::new();
                for (&d, a) in &range_days {
                    let ym = month_key(d);
                    if ym >= start_ym && ym <= cur_ym {
                        let e = by_month.entry(ym).or_default();
                        e.manga_s += a.manga_s;
                        e.anime_s += a.anime_s;
                        e.novel_s += a.novel_s;
                        e.manga_units += a.manga_units;
                        e.anime_units += a.anime_units;
                        e.novel_units += a.novel_units;
                        e.pages += a.pages;
                    }
                }
                for ym in start_ym..=cur_ym {
                    let (first_day, short, detail) = month_labels(ym);
                    let a = by_month.get(&ym);
                    out.daily_bars.push(DailyBar {
                        day_id: first_day,
                        label: short,
                        detail_label: detail,
                        is_monthly: true,
                        manga_s: a.map_or(0, |x| x.manga_s),
                        anime_s: a.map_or(0, |x| x.anime_s),
                        novel_s: a.map_or(0, |x| x.novel_s),
                        manga_units: a.map_or(0, |x| x.manga_units),
                        anime_units: a.map_or(0, |x| x.anime_units),
                        novel_units: a.map_or(0, |x| x.novel_units),
                        pages: a.map_or(0, |x| x.pages),
                    });
                }
            }
        }

        // 6. Heatmap: 18 weeks ending with the Mon..Sun week containing today_id (126 cells).
        let today_dow = (today_id + 3).rem_euclid(7);
        let this_week_mon = today_id - today_dow;
        let hm_start = this_week_mon - 17 * 7;
        let hm_end = this_week_mon + 6;
        let mut hm_max_s = 0i64;
        for d in hm_start..=today_id {
            if let Some(a) = all_days_filtered.get(&d) {
                hm_max_s = hm_max_s.max(a.manga_s + a.anime_s + a.novel_s);
            }
        }
        let scale_max = hm_max_s.max(600) as f32;
        for d in hm_start..=hm_end {
            let future = d > today_id;
            let (dur_s, units) = if future {
                (0, 0)
            } else {
                all_days_filtered.get(&d).map_or((0, 0), |a| {
                    (a.manga_s + a.anime_s + a.novel_s, a.manga_units + a.anime_units + a.novel_units)
                })
            };
            let level = if future || (dur_s == 0 && units == 0) {
                0
            } else if dur_s == 0 {
                1
            } else {
                let ratio = (dur_s as f32 / scale_max).clamp(0.0, 1.0);
                if ratio <= 0.25 {
                    1
                } else if ratio <= 0.50 {
                    2
                } else if ratio <= 0.75 {
                    3
                } else {
                    4
                }
            };
            out.heatmap.push(HeatmapCell { day_id: d, dur_s, units, level, future });
        }

        // 7. Library snapshot, Top Titles, Top Genres, Top Sources.
        let mut genre_map: HashMap<String, (i64, i64)> = HashMap::new(); // name -> (dur_s, count)
        let mut source_map: HashMap<i64, (i64, i64)> = HashMap::new(); // source_id -> (dur_s, count)

        {
            let mut stmt = self.conn().prepare(
                "SELECT m.id, m.source_id, m.url, m.title, m.thumbnail_url, m.kind, m.in_library, m.genre,
                        COUNT(c.id) AS total_ch,
                        SUM(CASE WHEN c.read != 0 THEN 1 ELSE 0 END) AS read_ch,
                        SUM(CASE WHEN c.last_page_read > 0 OR c.position_ms > 0 THEN 1 ELSE 0 END) AS partial_ch,
                        SUM(CASE WHEN c.downloaded_path != '' THEN 1 ELSE 0 END) AS dl_ch
                 FROM manga m
                 LEFT JOIN chapters c ON c.manga_id = m.id
                 WHERE m.is_private = 0
                 GROUP BY m.id",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i32>(5)?,
                    r.get::<_, i32>(6)? != 0,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9).unwrap_or(0),
                    r.get::<_, i64>(10).unwrap_or(0),
                    r.get::<_, i64>(11).unwrap_or(0),
                ))
            })?;
            for r in rows {
                let (
                    id,
                    source_id,
                    url,
                    title,
                    thumb,
                    kind,
                    in_lib,
                    genre_str,
                    total_ch,
                    read_ch,
                    partial_ch,
                    dl_ch,
                ) = r?;
                if let Some(want) = kind_opt {
                    if kind != want {
                        continue;
                    }
                }
                out.library.downloaded_chapters += dl_ch;
                if in_lib {
                    out.library.in_library += 1;
                    if total_ch > 0 && read_ch >= total_ch {
                        out.library.completed += 1;
                    } else if read_ch > 0 || partial_ch > 0 {
                        out.library.started += 1;
                    } else {
                        out.library.unread += 1;
                    }
                }
                let (u_dur, u_units, u_pages) = title_usage.get(&id).copied().unwrap_or((0, 0, 0));
                let display_units = if filter.range == StatsRange::AllTime && filter.dev_id.is_none() {
                    read_ch.max(u_units)
                } else {
                    u_units
                };

                // Include in Top Titles if it has usage in range, or (AllTime) has read chapters.
                if u_dur > 0 || display_units > 0 {
                    out.top_titles.push(TitleStat {
                        manga_id: id,
                        source_id,
                        url,
                        title,
                        thumbnail_url: thumb,
                        kind,
                        dur_s: u_dur,
                        units_done: display_units,
                        total_units: total_ch,
                        pages: u_pages,
                    });
                }

                // Genres & Sources aggregation: count = library titles (or active titles in range).
                let count_inc = if in_lib { 1 } else { 0 };
                if u_dur > 0 || count_inc > 0 {
                    let se = source_map.entry(source_id).or_insert((0, 0));
                    se.0 += u_dur;
                    se.1 += count_inc;

                    for raw in genre_str.split(',') {
                        let g = raw.trim();
                        if g.is_empty() {
                            continue;
                        }
                        let ge = genre_map.entry(g.to_string()).or_insert((0, 0));
                        ge.0 += u_dur;
                        ge.1 += count_inc;
                    }
                }
            }
        }

        // 8. Tracker stats (tracked titles & mean score normalized to 0..10).
        {
            let mut stmt = self.conn().prepare(
                "SELECT t.manga_id, m.kind, t.score
                 FROM manga_tracks t
                 JOIN manga m ON m.id = t.manga_id
                 WHERE m.is_private = 0",
            )?;
            let mut tracked_ids = std::collections::HashSet::new();
            let mut score_sum = 0.0f64;
            let mut score_n = 0i64;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i32>(1)?, r.get::<_, f64>(2)?))
            })?;
            for r in rows {
                let (mid, kind, sc) = r?;
                if let Some(want) = kind_opt {
                    if kind != want {
                        continue;
                    }
                }
                tracked_ids.insert(mid);
                if sc > 0.0 {
                    // Normalize 100-point scores (e.g. AniList) onto 0..10.
                    let norm = if sc > 10.0 { sc / 10.0 } else { sc };
                    score_sum += norm.clamp(0.0, 10.0);
                    score_n += 1;
                }
            }
            out.library.tracked_titles = tracked_ids.len() as i64;
            out.library.scored_count = score_n;
            if score_n > 0 {
                out.library.mean_score = Some((score_sum / score_n as f64) as f32);
            }
        }

        // 9. Resolve source names (live extensions + backup_sources fallback).
        let mut backup_src_names: HashMap<i64, String> = HashMap::new();
        if let Ok(mut stmt) = self.conn().prepare("SELECT source_id, name FROM backup_sources") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                for (sid, name) in rows.flatten() {
                    if !name.trim().is_empty() {
                        backup_src_names.insert(sid, name);
                    }
                }
            }
        }

        out.top_genres = genre_map
            .into_iter()
            .map(|(name, (dur_s, count))| BreakdownStat { id: 0, name, dur_s, count })
            .collect();
        out.top_sources = source_map
            .into_iter()
            .map(|(sid, (dur_s, count))| {
                let name = if sid == 0 {
                    "Local source".to_string()
                } else if sid == crate::model::LOCAL_NOVEL_SOURCE_ID {
                    "Local novels".to_string()
                } else {
                    source_names
                        .get(&sid)
                        .or_else(|| backup_src_names.get(&sid))
                        .cloned()
                        .unwrap_or_else(|| format!("Source {sid}"))
                };
                BreakdownStat { id: sid, name, dur_s, count }
            })
            .collect();

        // Sort Top Titles, Top Genres, Top Sources according to filter.sort.
        match filter.sort {
            StatsSort::Time => {
                out.top_titles.sort_by(|a, b| {
                    b.dur_s
                        .cmp(&a.dur_s)
                        .then_with(|| b.units_done.cmp(&a.units_done))
                        .then_with(|| a.title.cmp(&b.title))
                });
                out.top_genres.sort_by(|a, b| {
                    b.dur_s
                        .cmp(&a.dur_s)
                        .then_with(|| b.count.cmp(&a.count))
                        .then_with(|| a.name.cmp(&b.name))
                });
                out.top_sources.sort_by(|a, b| {
                    b.dur_s
                        .cmp(&a.dur_s)
                        .then_with(|| b.count.cmp(&a.count))
                        .then_with(|| a.name.cmp(&b.name))
                });
            }
            StatsSort::Count => {
                out.top_titles.sort_by(|a, b| {
                    b.units_done
                        .cmp(&a.units_done)
                        .then_with(|| b.dur_s.cmp(&a.dur_s))
                        .then_with(|| a.title.cmp(&b.title))
                });
                out.top_genres.sort_by(|a, b| {
                    b.count
                        .cmp(&a.count)
                        .then_with(|| b.dur_s.cmp(&a.dur_s))
                        .then_with(|| a.name.cmp(&b.name))
                });
                out.top_sources.sort_by(|a, b| {
                    b.count
                        .cmp(&a.count)
                        .then_with(|| b.dur_s.cmp(&a.dur_s))
                        .then_with(|| a.name.cmp(&b.name))
                });
            }
        }

        // 10. Habits: Time-of-day (24h) & Day-of-week (Mon..Sun) from usage_habits.
        {
            let mut stmt = self.conn().prepare("SELECT dev_id, slot, dur_s FROM usage_habits")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?;
            for r in rows {
                let (dev_id, slot, dur_s) = r?;
                if let Some(want_dev) = filter.dev_id {
                    if dev_id != want_dev {
                        continue;
                    }
                }
                let (kind, dow, hour) = unpack_habit_slot(slot);
                if let Some(want) = kind_opt {
                    if kind != want {
                        continue;
                    }
                }
                out.hourly_s[hour] += dur_s;
                out.dow_s[dow] += dur_s;
            }
        }

        // 11. Reading speed metrics (manga pages/min + manga & novel min/chapter when dur_s >= 60s).
        if out.read_time_s >= 60 && out.pages_read > 0 {
            out.avg_pages_per_min = Some(out.pages_read as f32 / (out.read_time_s as f32 / 60.0));
        }
        let reading_s = out.read_time_s + out.novel_time_s;
        if reading_s >= 60 {
            let reading_units_in_range: i64 = range_days.values().map(|a| a.manga_units + a.novel_units).sum();
            if reading_units_in_range > 0 {
                out.avg_min_per_chapter = Some((reading_s as f32 / 60.0) / reading_units_in_range as f32);
            }
        }

        Ok(out)
    }
}

#[cfg(test)]
#[path = "stats_tests.rs"]
mod stats_tests;
