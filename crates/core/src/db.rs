//! SQLite persistence (`rusqlite`) for Library, Chapters, Categories, History, Updates, and Repos.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::model::{
    Category, ChapterItem, ExtensionRepo, HistoryEntry, MangaItem, ReaderMode, RepoExtension, TranslateRun, UpdateEntry,
};

/// A chapter/episode whose upload date is more than 30 days older than when it was fetched
/// is historical back-catalog (not a fresh release) and must not flood the Updates feed.
pub(crate) const BACK_CATALOG_AGE_MS: i64 = 30 * 86_400_000;

const MANGA_SELECT: &str = "SELECT m.id, m.source_id, m.url, m.title, m.author, m.artist, m.description,
        m.genre, m.status, m.thumbnail_url, m.in_library, m.category_id, m.reader_mode,
        COALESCE(SUM(CASE WHEN c.read = 0 THEN 1 ELSE 0 END), 0),
        COUNT(c.id),
        m.date_added,
        COALESCE((SELECT MAX(h.last_read_ms) FROM history h WHERE h.manga_id = m.id), 0),
        COALESCE(MAX(c.date_upload), 0),
        COALESCE(MAX(CASE WHEN c.read != 0 OR c.last_page_read > 0 THEN 1 ELSE 0 END), 0),
        m.is_private, m.kind, m.airing_notify
 FROM manga m
 LEFT JOIN chapters c ON c.manga_id = m.id";

const CHAPTER_SELECT: &str = "SELECT id, manga_id, url, name, scanlator, chapter_number, date_upload, read, last_page_read, total_pages, downloaded_path,
        position_ms, duration_ms
 FROM chapters";

/// Only unambiguous matches receive progress. Use the same plan for the
/// confirmation screen and the transaction, including partial episodes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ProgressMatch {
    Matched(usize),
    Uncertain,
    Missing,
}

pub(crate) fn progress_plan<'a>(old: &'a [ChapterItem], new: &[ChapterItem]) -> Vec<(&'a ChapterItem, ProgressMatch)> {
    chapter_match_plan(old.iter().filter(|c| c.read || c.last_page_read > 0 || c.position_ms > 0), new)
}

fn chapter_match_plan<'a>(
    old: impl Iterator<Item = &'a ChapterItem>,
    new: &[ChapterItem],
) -> Vec<(&'a ChapterItem, ProgressMatch)> {
    use ProgressMatch::*;
    let mut plan = Vec::new();
    let mut used = HashMap::new();
    for ch in old {
        let mut numbers = new.iter().enumerate().filter(|(_, n)| {
            ch.chapter_number >= 0.0 && n.chapter_number >= 0.0 && (ch.chapter_number - n.chapter_number).abs() < 0.005
        });
        let result = if let Some((i, _)) = numbers.next() {
            if numbers.next().is_some() { Uncertain } else { Matched(i) }
        } else {
            let name = ch.name.trim().to_lowercase();
            let mut names = new.iter().enumerate().filter(|(_, n)| !name.is_empty() && n.name.trim().to_lowercase() == name);
            match names.next() {
                None => Missing,
                Some((i, n)) if (ch.chapter_number < 0.0 || n.chapter_number < 0.0) && names.next().is_none() => Matched(i),
                Some(_) => Uncertain,
            }
        };
        plan.push((ch, result));
        if let Matched(i) = result {
            *used.entry(i).or_insert(0) += 1;
        }
    }
    for (_, result) in &mut plan {
        if let Matched(i) = *result {
            if used[&i] > 1 {
                *result = Uncertain;
            }
        }
    }
    plan
}

pub struct MangaDb {
    conn: Connection,
    pub(crate) sync_active: std::sync::atomic::AtomicBool,
}

/// The busy handler of every connection: tries again in a millisecond, for up to 5 s.
fn wait_for_the_write_lock(tries: i32) -> bool {
    if tries >= 5000 {
        return false;
    }
    std::thread::sleep(std::time::Duration::from_millis(1));
    true
}

impl MangaDb {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Self::configure(Connection::open(path)?);
        let db = Self { conn, sync_active: std::sync::atomic::AtomicBool::new(false) };
        db.init_schema()?;
        let url = db.get_setting("sync_url").unwrap_or_default();
        db.set_sync_active(!url.trim().is_empty());
        Ok(db)
    }

    pub fn open_in_memory() -> rusqlite::Result<Self> {
        let conn = Self::configure(Connection::open_in_memory()?);
        let db = Self { conn, sync_active: std::sync::atomic::AtomicBool::new(false) };
        db.init_schema()?;
        Ok(db)
    }

    /// Every transaction takes the write lock when it starts, and waits for it (up to the busy
    /// timeout). The library check saves on a thread of its own with its own connection, so two
    /// connections write to this file; a deferred transaction that has read and then writes
    /// fails at once with "database is locked" when the other one is writing, busy timeout or not.
    fn configure(mut conn: Connection) -> Connection {
        conn.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
        // SQLite's own wait backs off to 100 ms between tries, so a short write on the drawing
        // thread could sit out several of the check's saves, which follow each other with no gap
        // but a few microseconds. Trying again every millisecond gets it in at the first gap.
        // Gives up after 5 s, like the busy timeout it replaces.
        let _ = conn.busy_handler(Some(wait_for_the_write_lock));
        conn
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// Runs `f` inside an immediate SQLite transaction when not already in one.
    pub(crate) fn with_tx<T>(&self, f: impl FnOnce() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
        let tx = if self.conn.is_autocommit() { Some(self.conn.unchecked_transaction()?) } else { None };
        let res = f()?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(res)
    }

    fn chapter_fetch_dates(&self, manga_id: i64) -> rusqlite::Result<HashMap<i64, i64>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id, date_fetch FROM chapters WHERE manga_id = ?1 AND date_fetch > 0")?;
        let rows = stmt.query_map(params![manga_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        let mut out = HashMap::new();
        for r in rows {
            let (cid, df) = r?;
            out.insert(cid, df);
        }
        Ok(out)
    }

    fn init_schema(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA cache_size = -16000;
            PRAGMA temp_store = MEMORY;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS categories (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                sort_order INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS manga (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source_id INTEGER NOT NULL,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                author TEXT NOT NULL DEFAULT '',
                artist TEXT NOT NULL DEFAULT '',
                description TEXT NOT NULL DEFAULT '',
                genre TEXT NOT NULL DEFAULT '',
                status INTEGER NOT NULL DEFAULT 0,
                thumbnail_url TEXT NOT NULL DEFAULT '',
                in_library INTEGER NOT NULL DEFAULT 0,
                is_private INTEGER NOT NULL DEFAULT 0,
                category_id INTEGER NOT NULL DEFAULT 0,
                reader_mode TEXT,
                last_updated INTEGER NOT NULL DEFAULT 0,
                date_added INTEGER NOT NULL DEFAULT 0,
                library_updated_ms INTEGER NOT NULL DEFAULT 0,
                airing_notify INTEGER NOT NULL DEFAULT 0,
                UNIQUE(source_id, url)
            );

            CREATE TABLE IF NOT EXISTS chapters (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                manga_id INTEGER NOT NULL REFERENCES manga(id) ON DELETE CASCADE,
                url TEXT NOT NULL,
                name TEXT NOT NULL,
                scanlator TEXT NOT NULL DEFAULT '',
                chapter_number REAL NOT NULL DEFAULT -1.0,
                date_upload INTEGER NOT NULL DEFAULT 0,
                date_fetch INTEGER NOT NULL DEFAULT 0,
                read INTEGER NOT NULL DEFAULT 0,
                last_page_read INTEGER NOT NULL DEFAULT 0,
                total_pages INTEGER NOT NULL DEFAULT 0,
                downloaded_path TEXT NOT NULL DEFAULT '',
                source_order INTEGER NOT NULL DEFAULT 0,
                UNIQUE(manga_id, url)
            );

            CREATE TABLE IF NOT EXISTS history (
                chapter_id INTEGER PRIMARY KEY REFERENCES chapters(id) ON DELETE CASCADE,
                manga_id INTEGER NOT NULL REFERENCES manga(id) ON DELETE CASCADE,
                last_read_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS repos (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS repo_lists (
                url TEXT PRIMARY KEY,
                fetched_at INTEGER NOT NULL,
                entries TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS repo_meta (
                base TEXT PRIMARY KEY,
                name TEXT NOT NULL DEFAULT '',
                short_name TEXT NOT NULL DEFAULT '',
                website TEXT NOT NULL DEFAULT '',
                signing_key TEXT NOT NULL DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS backup_sources (
                source_id INTEGER PRIMARY KEY,
                name TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_manga_lib ON manga(in_library, category_id);
            CREATE INDEX IF NOT EXISTS idx_manga_source ON manga(source_id, in_library);
            CREATE INDEX IF NOT EXISTS idx_chapters_manga ON chapters(manga_id, source_order);
            CREATE INDEX IF NOT EXISTS idx_history_time ON history(last_read_ms DESC);
            CREATE INDEX IF NOT EXISTS idx_history_manga ON history(manga_id, last_read_ms DESC);
            ",
        )?;
        // Upgrade existing DBs cleanly if `date_added` column did not exist yet.
        let _ = self.conn.execute("ALTER TABLE manga ADD COLUMN date_added INTEGER NOT NULL DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE manga ADD COLUMN library_updated_ms INTEGER NOT NULL DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE manga ADD COLUMN is_private INTEGER NOT NULL DEFAULT 0", []);
        // Anime support: 0 manga, 1 anime. Old rows are manga.
        let _ = self.conn.execute("ALTER TABLE manga ADD COLUMN kind INTEGER NOT NULL DEFAULT 0", []);
        // Opt-in per-anime airing countdown alert bell.
        let _ = self.conn.execute("ALTER TABLE manga ADD COLUMN airing_notify INTEGER NOT NULL DEFAULT 0", []);
        // Which sides a list serves, learnt when it loads: 1 manga, 2 anime, 0 not known yet.
        let _ = self.conn.execute("ALTER TABLE repos ADD COLUMN sides INTEGER NOT NULL DEFAULT 0", []);
        // Where an episode was left off, and its length (milliseconds).
        let _ = self.conn.execute("ALTER TABLE chapters ADD COLUMN position_ms INTEGER NOT NULL DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE chapters ADD COLUMN duration_ms INTEGER NOT NULL DEFAULT 0", []);
        self.conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_manga_kind ON manga(kind, in_library, is_private);
             CREATE INDEX IF NOT EXISTS idx_chapters_agg ON chapters(manga_id, read, last_page_read, date_upload);
             CREATE INDEX IF NOT EXISTS idx_chapters_dedup ON chapters(manga_id, chapter_number, read);
             CREATE INDEX IF NOT EXISTS idx_chapters_updates ON chapters(date_fetch DESC, source_order ASC) WHERE date_fetch > 0;
             CREATE INDEX IF NOT EXISTS idx_chapters_manga_fetch ON chapters(manga_id, date_fetch DESC) WHERE date_fetch > 0;",
        )?;
        // Tracking links a Mihon backup carried: kept and written back out, shown nowhere.
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS manga_tracks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                manga_id INTEGER NOT NULL REFERENCES manga(id) ON DELETE CASCADE,
                tracker_id INTEGER NOT NULL,
                remote_id INTEGER NOT NULL DEFAULT 0,
                library_id INTEGER NOT NULL DEFAULT 0,
                title TEXT NOT NULL DEFAULT '',
                last_chapter_read REAL NOT NULL DEFAULT 0,
                total_chapters INTEGER NOT NULL DEFAULT 0,
                score REAL NOT NULL DEFAULT 0,
                status INTEGER NOT NULL DEFAULT 0,
                start_date INTEGER NOT NULL DEFAULT 0,
                finish_date INTEGER NOT NULL DEFAULT 0,
                tracking_url TEXT NOT NULL DEFAULT '',
                private INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_manga_tracks ON manga_tracks(manga_id);",
        )?;
        // The two added link columns, the updates waiting to go to a list site, and the sync log.
        holo_track::store::create_tables(&self.conn)?;
        holo_sync_client::create_tables(&self.conn)?;
        crate::stats::init_stats_schema(&self.conn)?;
        // Every translation pressed: its state, why it failed, and its log.
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS translate_runs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                chapter_id INTEGER NOT NULL,
                manga_id INTEGER NOT NULL,
                manga_title TEXT NOT NULL DEFAULT '',
                chapter_name TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL DEFAULT 'waiting',
                error TEXT NOT NULL DEFAULT '',
                lettered INTEGER NOT NULL DEFAULT 0,
                created_ms INTEGER NOT NULL DEFAULT 0,
                finished_ms INTEGER NOT NULL DEFAULT 0,
                log TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS third_party_meta (
                manga_id INTEGER PRIMARY KEY REFERENCES manga(id) ON DELETE CASCADE,
                fetched_at INTEGER NOT NULL DEFAULT 0,
                payload TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS third_party_cache (
                cache_key TEXT PRIMARY KEY,
                fetched_at INTEGER NOT NULL DEFAULT 0,
                payload TEXT NOT NULL DEFAULT ''
            );",
        )?;
        // One-time cleanup on existing databases: clear fake `date_fetch` stamps on historical
        // back-catalog episodes/chapters (both manga and anime) that flooded Updates after DIY
        // Sync, backup restore, or long-press add. Skip on empty DBs so `is_fresh()` stays true.
        let has_chapters: bool = self
            .conn
            .query_row("SELECT EXISTS(SELECT 1 FROM chapters)", [], |r| r.get::<_, i32>(0))
            .map(|v| v != 0)
            .unwrap_or(false);
        if has_chapters {
            let cleaned: Option<String> = self
                .conn
                .query_row("SELECT value FROM settings WHERE key = 'updates_backcatalog_cleaned_v2'", [], |r| r.get(0))
                .optional()?;
            if cleaned.is_none() {
                // 1. Titles whose entire chapter catalog (>=5 chapters) shares one bulk `date_fetch`
                //    timestamp (initial-fetch dump, including extensions with `date_upload = 0`).
                let _ = self.conn.execute(
                    "UPDATE chapters SET date_fetch = 0
                     WHERE manga_id IN (
                         SELECT manga_id FROM chapters
                         GROUP BY manga_id
                         HAVING COUNT(*) >= 5
                            AND MIN(date_fetch) > 0
                            AND MIN(date_fetch) = MAX(date_fetch)
                            AND (MAX(date_upload) = 0 OR (MAX(date_fetch) - MIN(date_upload)) > ?1)
                     )",
                    params![BACK_CATALOG_AGE_MS],
                );
                // 2. Large single-timestamp bulk backfills (>=20 chapters with identical `date_fetch`)
                //    where either no upload dates exist or >=10 chapters were already >30 days old.
                let _ = self.conn.execute(
                    "UPDATE chapters SET date_fetch = 0
                     WHERE date_fetch > 0 AND (manga_id, date_fetch) IN (
                         SELECT manga_id, date_fetch FROM chapters
                         WHERE date_fetch > 0
                         GROUP BY manga_id, date_fetch
                         HAVING COUNT(*) >= 20
                            AND (MAX(date_upload) = 0
                                 OR SUM(CASE WHEN date_upload > 0 AND (date_fetch - date_upload) > ?1 THEN 1 ELSE 0 END) >= 10)
                     )",
                    params![BACK_CATALOG_AGE_MS],
                );
                // 3. Any remaining individual chapter/episode whose `date_upload` was already >30 days
                //    older than `date_fetch` (e.g. a few unwatched episodes filled in after DIY Sync).
                let _ = self.conn.execute(
                    "UPDATE chapters SET date_fetch = 0
                     WHERE date_fetch > 0 AND date_upload > 0 AND (date_fetch - date_upload) > ?1",
                    params![BACK_CATALOG_AGE_MS],
                );
                let _ = self.conn.execute(
                    "INSERT OR REPLACE INTO settings (key, value) VALUES ('updates_backcatalog_cleaned_v2', '1')",
                    [],
                );
            }
        }
        Ok(())
    }

    /// Records a translation that was just pressed; returns its id.
    pub fn add_translate_run(&self, chapter_id: i64, manga_id: i64, manga_title: &str, chapter_name: &str, now_ms: i64) -> rusqlite::Result<i64> {
        self.conn.execute(
            "INSERT INTO translate_runs (chapter_id, manga_id, manga_title, chapter_name, created_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![chapter_id, manga_id, manga_title, chapter_name, now_ms],
        )?;
        let id = self.conn.last_insert_rowid();
        // Keep the newest 200.
        self.conn.execute("DELETE FROM translate_runs WHERE id <= ?1", params![id - 200])?;
        Ok(id)
    }

    /// Adds a line to a run's log; a waiting run is now running.
    pub fn log_translate_run(&self, id: i64, line: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE translate_runs SET log = log || ?2, status = CASE status WHEN 'waiting' THEN 'running' ELSE status END WHERE id = ?1",
            params![id, format!("{line}\n")],
        )?;
        Ok(())
    }

    /// Ends a run: "done", "failed" or "cancelled".
    pub fn finish_translate_run(&self, id: i64, status: &str, error: &str, lettered: usize, now_ms: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE translate_runs SET status = ?2, error = ?3, lettered = ?4, finished_ms = ?5 WHERE id = ?1",
            params![id, status, error, lettered as i64, now_ms],
        )?;
        Ok(())
    }

    /// Runs the app was closed in the middle of. Called once at start.
    pub fn stop_unfinished_translate_runs(&self, now_ms: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE translate_runs SET status = 'stopped', error = 'the app was closed before it finished', finished_ms = ?1
             WHERE status IN ('waiting', 'running')",
            params![now_ms],
        )?;
        Ok(())
    }

    /// Newest first.
    pub fn list_translate_runs(&self, limit: usize) -> rusqlite::Result<Vec<TranslateRun>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, chapter_id, manga_id, manga_title, chapter_name, status, error, lettered, created_ms, finished_ms, log
             FROM translate_runs ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(TranslateRun {
                id: r.get(0)?,
                chapter_id: r.get(1)?,
                manga_id: r.get(2)?,
                manga_title: r.get(3)?,
                chapter_name: r.get(4)?,
                status: r.get(5)?,
                error: r.get(6)?,
                lettered: r.get::<_, i64>(7)? as usize,
                created_ms: r.get(8)?,
                finished_ms: r.get(9)?,
                log: r.get(10)?,
            })
        })?;
        rows.collect()
    }

    pub fn get_chapter(&self, chapter_id: i64) -> rusqlite::Result<Option<ChapterItem>> {
        self.conn
            .prepare_cached(&format!("{CHAPTER_SELECT} WHERE id = ?1"))?
            .query_row(params![chapter_id], row_to_chapter)
            .optional()
    }

    pub fn upsert_manga(&self, m: &MangaItem) -> rusqlite::Result<MangaItem> {
        self.conn.execute(
            "INSERT INTO manga (source_id, url, title, author, artist, description, genre, status, thumbnail_url, in_library, is_private, category_id, reader_mode, kind)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(source_id, url) DO UPDATE SET
               title = CASE WHEN excluded.title != '' THEN excluded.title ELSE manga.title END,
               author = CASE WHEN excluded.author != '' THEN excluded.author ELSE manga.author END,
               artist = CASE WHEN excluded.artist != '' THEN excluded.artist ELSE manga.artist END,
               description = CASE WHEN excluded.description != '' THEN excluded.description ELSE manga.description END,
               genre = CASE WHEN excluded.genre != '' THEN excluded.genre ELSE manga.genre END,
               status = CASE WHEN excluded.status != 0 THEN excluded.status ELSE manga.status END,
               thumbnail_url = CASE WHEN excluded.thumbnail_url != '' THEN excluded.thumbnail_url ELSE manga.thumbnail_url END,
               kind = CASE WHEN excluded.kind != 0 THEN excluded.kind ELSE manga.kind END",
            params![
                m.source_id,
                m.url,
                m.title,
                m.author,
                m.artist,
                m.description,
                m.genre,
                m.status,
                m.thumbnail_url,
                if m.in_library { 1 } else { 0 },
                if m.is_private { 1 } else { 0 },
                m.category_id,
                m.reader_mode,
                m.kind,
            ],
        )?;
        self.get_manga_by_source_url(m.source_id, &m.url)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    pub fn get_manga_by_id(&self, id: i64) -> rusqlite::Result<Option<MangaItem>> {
        self.conn
            .prepare_cached(&format!("{MANGA_SELECT} WHERE m.id = ?1 GROUP BY m.id"))?
            .query_row(params![id], row_to_manga)
            .optional()
    }

    pub fn get_manga_by_source_url(&self, source_id: i64, url: &str) -> rusqlite::Result<Option<MangaItem>> {
        self.conn
            .prepare_cached(&format!("{MANGA_SELECT} WHERE m.source_id = ?1 AND m.url = ?2 GROUP BY m.id"))?
            .query_row(params![source_id, url], row_to_manga)
            .optional()
    }

    /// Lightweight `(id, title)` lookup without chapter-count subqueries (for background update saves).
    pub fn get_manga_id_title(&self, source_id: i64, url: &str) -> rusqlite::Result<Option<(i64, String)>> {
        self.conn
            .prepare_cached("SELECT id, title FROM manga WHERE source_id = ?1 AND url = ?2 LIMIT 1")?
            .query_row(params![source_id, url], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
    }

    /// Batch lookup of all saved titles for `source_id`: `url -> (id, is_private, in_library, unread_count)`
    /// so `on_source_feed_loaded` never issues 20-100 N+1 SQLite queries on the UI thread.
    pub fn saved_manga_map_for_source(&self, source_id: i64) -> rusqlite::Result<HashMap<String, (i64, bool, bool, i32)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT m.url, m.id, m.is_private, m.in_library,
                    COALESCE(SUM(CASE WHEN c.id IS NOT NULL AND c.read = 0 THEN 1 ELSE 0 END), 0)
             FROM manga m
             LEFT JOIN chapters c ON c.manga_id = m.id
             WHERE m.source_id = ?1
             GROUP BY m.id",
        )?;
        let rows = stmt.query_map(params![source_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, i64>(1)?,
                    r.get::<_, i32>(2)? != 0,
                    r.get::<_, i32>(3)? != 0,
                    r.get::<_, i32>(4)?,
                ),
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (url, meta) = row?;
            out.insert(url, meta);
        }
        Ok(out)
    }

    pub fn set_in_library(&self, manga_id: i64, in_library: bool, category_id: i64) -> rusqlite::Result<()> {
        let now = crate::db_sync::now_ms();
        self.conn.execute(
            "UPDATE manga SET in_library = ?1, category_id = ?2,
             is_private = CASE WHEN ?1 = 0 THEN 0 ELSE is_private END,
             airing_notify = CASE WHEN ?1 = 0 THEN 0 ELSE airing_notify END,
             date_added = CASE WHEN ?1 != 0 AND date_added = 0 THEN ?4 ELSE date_added END,
             library_updated_ms = MAX(library_updated_ms, ?4)
             WHERE id = ?3",
            params![if in_library { 1 } else { 0 }, category_id, manga_id, now],
        )?;
        self.queue_manga_sync_at(manga_id, now);
        Ok(())
    }

    pub fn set_airing_notify(&self, manga_id: i64, on: bool) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE manga SET airing_notify = ?1 WHERE id = ?2",
            params![if on { 1 } else { 0 }, manga_id],
        )?;
        Ok(())
    }

    /// Returns `(id, title)` for every non-private library anime with airing alerts enabled.
    pub fn list_airing_alert_anime(&self) -> rusqlite::Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title FROM manga WHERE in_library = 1 AND is_private = 0 AND kind = 1 AND airing_notify = 1 ORDER BY LOWER(title) ASC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub fn set_manga_private(&self, manga_id: i64, in_library: bool, is_private: bool) -> rusqlite::Result<()> {
        let now = crate::db_sync::now_ms();
        self.conn.execute(
            "UPDATE manga SET in_library = ?1, is_private = ?2,
             date_added = CASE WHEN ?1 != 0 AND date_added = 0 THEN ?4 ELSE date_added END,
             library_updated_ms = MAX(library_updated_ms, ?4)
             WHERE id = ?3",
            params![if in_library { 1 } else { 0 }, if is_private { 1 } else { 0 }, manga_id, now],
        )?;
        if is_private {
            let _ = self.conn.execute("DELETE FROM history WHERE manga_id = ?1", params![manga_id]);
        }
        self.queue_manga_sync_at(manga_id, now);
        Ok(())
    }

    /// Titles in the open (not private) library on side `kind`.
    pub fn count_library(&self, kind: i32) -> usize {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM manga WHERE in_library = 1 AND is_private = 0 AND kind = ?1",
                params![kind],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize
    }

    pub fn count_private_library(&self, kind: i32) -> usize {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM manga WHERE in_library = 1 AND is_private = 1 AND kind = ?1",
                params![kind],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize
    }

    /// Distinct non-zero `source_id`s referenced by library titles (open, or all when `include_private`).
    pub fn list_library_source_ids(&self, include_private: bool) -> Vec<i64> {
        let mut out = Vec::new();
        let sql = if include_private {
            "SELECT DISTINCT source_id FROM manga WHERE in_library != 0 AND source_id != 0 ORDER BY source_id"
        } else {
            "SELECT DISTINCT source_id FROM manga WHERE in_library != 0 AND is_private = 0 AND source_id != 0 ORDER BY source_id"
        };
        if let Ok(mut stmt) = self.conn.prepare(sql) {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, i64>(0)) {
                for row in rows.flatten() {
                    out.push(row);
                }
            }
        }
        out
    }

    pub fn set_manga_category(&self, manga_id: i64, category_id: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE manga SET category_id = ?1 WHERE id = ?2",
            params![category_id, manga_id],
        )?;
        self.queue_manga_sync(manga_id);
        Ok(())
    }

    pub fn set_manga_reader_mode(&self, manga_id: i64, mode: Option<ReaderMode>) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE manga SET reader_mode = ?1 WHERE id = ?2",
            params![mode.map(ReaderMode::as_str), manga_id],
        )?;
        self.queue_manga_sync(manga_id);
        Ok(())
    }

    /// Per library manga: (unread, total) after folding duplicate chapters together the
    /// way the chapter list's DEDUP does. A chapter counts as read when any copy is read.
    pub fn dedup_chapter_counts(&self) -> rusqlite::Result<HashMap<i64, (i32, i32)>> {
        let mut out: HashMap<i64, (i32, i32)> = HashMap::new();
        // Numbered chapters: fold in SQL so only one row per manga comes back.
        let mut stmt = self.conn.prepare_cached(
            "SELECT manga_id, COUNT(*), SUM(1 - r) FROM (
                 SELECT c.manga_id, CAST(ROUND(c.chapter_number * 100) AS INTEGER) AS k,
                        MAX(CASE WHEN c.read != 0 THEN 1 ELSE 0 END) AS r
                 FROM chapters c JOIN manga m ON m.id = c.manga_id
                 WHERE m.in_library = 1 AND c.chapter_number >= 0
                 GROUP BY c.manga_id, k)
             GROUP BY manga_id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i32>(1)?, r.get::<_, i32>(2)?)))?;
        for row in rows {
            let (id, total, unread) = row?;
            out.insert(id, (unread, total));
        }
        // Unnumbered chapters are rare: read the number out of the name, as the chapter list does.
        let mut stmt = self.conn.prepare_cached(
            "SELECT c.manga_id, c.name, c.read FROM chapters c JOIN manga m ON m.id = c.manga_id
             WHERE m.in_library = 1 AND (c.chapter_number IS NULL OR c.chapter_number < 0)",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? != 0)))?;
        let mut loose: HashMap<i64, Vec<(String, bool)>> = HashMap::new();
        for row in rows {
            let (id, name, read) = row?;
            loose.entry(id).or_default().push((name, read));
        }
        for (id, chs) in loose {
            let mut groups: HashMap<i64, bool> = HashMap::new();
            {
                let mut s = self.conn.prepare_cached(
                    "SELECT CAST(ROUND(chapter_number * 100) AS INTEGER),
                            MAX(CASE WHEN read != 0 THEN 1 ELSE 0 END)
                     FROM chapters WHERE manga_id = ?1 AND chapter_number >= 0 GROUP BY 1",
                )?;
                let rows = s.query_map(params![id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? != 0)))?;
                for row in rows {
                    let (k, read) = row?;
                    groups.insert(k, read);
                }
            }
            let (mut unread, mut total) = out.get(&id).copied().unwrap_or((0, 0));
            for (name, read) in chs {
                let probe = ChapterItem { name, chapter_number: -1.0, ..Default::default() };
                match crate::model::chapter_dedup_key(&probe) {
                    None => {
                        total += 1;
                        if !read {
                            unread += 1;
                        }
                    }
                    Some(k) => match groups.get_mut(&k) {
                        Some(g) => {
                            if read && !*g {
                                *g = true;
                                unread -= 1;
                            }
                        }
                        None => {
                            groups.insert(k, read);
                            total += 1;
                            if !read {
                                unread += 1;
                            }
                        }
                    },
                }
            }
            out.insert(id, (unread, total));
        }
        Ok(out)
    }

    pub fn list_library(&self, category_id: Option<i64>, query: &str, kind: i32) -> rusqlite::Result<Vec<MangaItem>> {
        self.list_library_filtered(false, category_id, query, kind)
    }

    pub fn list_private_library(&self, query: &str, kind: i32) -> rusqlite::Result<Vec<MangaItem>> {
        self.list_library_filtered(true, None, query, kind)
    }

    pub fn list_library_filtered(
        &self,
        is_private: bool,
        category_id: Option<i64>,
        query: &str,
        kind: i32,
    ) -> rusqlite::Result<Vec<MangaItem>> {
        let priv_i = if is_private { 1i32 } else { 0i32 };
        let q = format!("%{}%", query.trim().to_lowercase());
        let mut stmt = self.conn.prepare_cached(
            "WITH lib_ids AS (
                SELECT id FROM manga
                WHERE in_library = 1 AND is_private = ?1
                  AND (?2 IS NULL OR category_id = ?2)
                  AND LOWER(title) LIKE ?3 AND kind = ?4
            ),
            ch_agg AS (
                SELECT manga_id,
                       SUM(CASE WHEN read = 0 THEN 1 ELSE 0 END) AS unread_cnt,
                       COUNT(*) AS total_cnt,
                       MAX(date_upload) AS max_upload,
                       MAX(CASE WHEN read != 0 OR last_page_read > 0 THEN 1 ELSE 0 END) AS started
                FROM chapters
                WHERE manga_id IN (SELECT id FROM lib_ids)
                GROUP BY manga_id
            ),
            h_agg AS (
                SELECT manga_id, MAX(last_read_ms) AS max_read
                FROM history
                WHERE manga_id IN (SELECT id FROM lib_ids)
                GROUP BY manga_id
            )
            SELECT m.id, m.source_id, m.url, m.title, m.author, m.artist, m.description,
                   m.genre, m.status, m.thumbnail_url, m.in_library, m.category_id, m.reader_mode,
                   COALESCE(c.unread_cnt, 0),
                   COALESCE(c.total_cnt, 0),
                   m.date_added,
                   COALESCE(h.max_read, 0),
                   COALESCE(c.max_upload, 0),
                   COALESCE(c.started, 0),
                   m.is_private, m.kind, m.airing_notify
            FROM manga m
            LEFT JOIN ch_agg c ON c.manga_id = m.id
            LEFT JOIN h_agg h ON h.manga_id = m.id
            WHERE m.id IN (SELECT id FROM lib_ids)
            ORDER BY LOWER(m.title) ASC",
        )?;
        let rows = stmt.query_map(params![priv_i, category_id, q, kind], row_to_manga)?;
        rows.collect()
    }

    /// Gives a category a new name. False when another category already has it.
    pub fn rename_category(&self, id: i64, name: &str) -> rusqlite::Result<bool> {
        let old_name: Option<String> = self
            .conn
            .query_row("SELECT name FROM categories WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        match self.conn.execute("UPDATE categories SET name = ?2 WHERE id = ?1", params![id, name.trim()]) {
            Ok(n) => {
                if n > 0 {
                    self.queue_sync_op(holo_sync_client::SyncOp::CategoryUpsert {
                        name: name.trim().to_string(),
                        old_name,
                        sort_order: 0,
                        updated_ms: crate::db_sync::now_ms(),
                    });
                }
                Ok(n > 0)
            }
            Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::ConstraintViolation => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn delete_category(&self, id: i64) -> rusqlite::Result<()> {
        let old_name: Option<String> = self
            .conn
            .query_row("SELECT name FROM categories WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        self.conn.execute("UPDATE manga SET category_id = 0 WHERE category_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM categories WHERE id = ?1", params![id])?;
        if let Some(name) = old_name {
            self.queue_sync_op(holo_sync_client::SyncOp::CategoryDelete {
                name,
                updated_ms: crate::db_sync::now_ms(),
            });
        }
        Ok(())
    }

    pub fn upsert_source_name(&self, source_id: i64, name: &str) -> rusqlite::Result<()> {
        if !name.is_empty() {
            self.conn.execute(
                "INSERT OR REPLACE INTO backup_sources (source_id, name) VALUES (?1, ?2)",
                params![source_id, name],
            )?;
        }
        Ok(())
    }

    pub fn upsert_source_names_batch(&self, pairs: &[(i64, &str)]) -> rusqlite::Result<()> {
        if pairs.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO backup_sources (source_id, name) VALUES (?1, ?2)
                 ON CONFLICT(source_id) DO UPDATE SET name = excluded.name
                 WHERE backup_sources.name != excluded.name",
            )?;
            for &(source_id, name) in pairs {
                if !name.is_empty() {
                    stmt.execute(params![source_id, name])?;
                }
            }
        }
        tx.commit()
    }

    pub fn list_source_names(&self) -> HashMap<i64, String> {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare("SELECT source_id, name FROM backup_sources") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                for row in rows.flatten() {
                    map.insert(row.0, row.1);
                }
            }
        }
        map
    }

    /// Migrates read chapter progress, category, reader mode, and date_added from `old_manga_id`
    /// onto `new_manga` (chapter number with name fallback).
    pub fn migrate_manga(
        &self,
        old_manga_id: i64,
        new_manga: &MangaItem,
        new_chapters: &[ChapterItem],
        migrate_chapters: bool,
        migrate_categories: bool,
        delete_old: bool,
        now_ms: i64,
    ) -> rusqlite::Result<MangaItem> {
        // One transaction, database work only: a step that fails leaves the old title as it was
        // and no half-made copy of the new one next to it.
        self.with_tx(|| {
            let old_manga = self.get_manga_by_id(old_manga_id)?;
            let old_chapters = self.list_chapters(old_manga_id)?;

            let mut target = new_manga.clone();
            target.in_library = true;
            let is_priv = old_manga.as_ref().is_some_and(|om| om.is_private);
            target.is_private = is_priv;
            if let Some(ref om) = old_manga {
                if migrate_categories {
                    target.category_id = om.category_id;
                }
                target.reader_mode = om.reader_mode.clone();
            }
            let saved = self.upsert_manga(&target)?;
            if let Some(ref om) = old_manga {
                if om.date_added > 0 {
                    self.conn.execute("UPDATE manga SET date_added = ?1 WHERE id = ?2", params![om.date_added, saved.id])?;
                }
            }
            if is_priv {
                self.set_manga_private(saved.id, true, true)?;
            } else {
                self.set_in_library(saved.id, true, target.category_id)?;
            }
            let old_fetch_dates = self.chapter_fetch_dates(old_manga_id)?;
            // Historical chapters of a newly migrated title must not all look newly fetched at `now_ms`,
            // or they will flood the bounded Updates feed and push real updates out.
            self.sync_chapters_with_fetch(saved.id, new_chapters, now_ms, 0)?;

            let needs_chapter_map = (migrate_chapters && !old_chapters.is_empty()) || !old_fetch_dates.is_empty();
            let synced: HashMap<_, _> = if needs_chapter_map {
                self.list_chapters(saved.id)?.into_iter().map(|c| (c.url.clone(), c)).collect()
            } else {
                HashMap::new()
            };

            if migrate_chapters && !old_chapters.is_empty() {
                let mut read_ids = Vec::new();
                for (old, result) in progress_plan(&old_chapters, new_chapters) {
                    let ProgressMatch::Matched(i) = result else { continue };
                    let Some(next) = synced.get(&new_chapters[i].url).filter(|c| !c.read) else { continue };
                    if old.read {
                        read_ids.push(next.id);
                    } else if old.last_page_read > next.last_page_read {
                        self.update_chapter_progress(next.id, saved.id, old.last_page_read, 0, false, now_ms, false)?;
                    }
                    if old.position_ms > next.position_ms {
                        self.set_episode_position(next.id, old.position_ms, old.duration_ms)?;
                    }
                }
                if !read_ids.is_empty() {
                    self.set_chapters_read(&read_ids, true)?;
                }
            }

            if !old_fetch_dates.is_empty() {
                for (old, result) in chapter_match_plan(old_chapters.iter().filter(|c| old_fetch_dates.contains_key(&c.id)), new_chapters) {
                    let ProgressMatch::Matched(i) = result else { continue };
                    let Some(next) = synced.get(&new_chapters[i].url) else { continue };
                    if let Some(&df) = old_fetch_dates.get(&old.id) {
                        self.conn.execute(
                            "UPDATE chapters SET date_fetch = MAX(date_fetch, ?1) WHERE id = ?2",
                            params![df, next.id],
                        )?;
                    }
                }
            }

            // Every tracking link goes along (the old title's own stay too). Nothing is sent.
            if saved.id != old_manga_id {
                holo_track::store::copy_links(&self.conn, old_manga_id, saved.id)?;
                self.queue_tracks_sync(saved.id);
            }

            if delete_old {
                self.set_in_library(old_manga_id, false, 0)?;
            }

            self.get_manga_by_id(saved.id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
        })
    }

    pub fn sync_chapters(&self, manga_id: i64, chapters: &[ChapterItem], now_ms: i64) -> rusqlite::Result<usize> {
        // One save for the whole list: row-by-row saves cost a storage flush each on the phone.
        self.with_tx(|| self.sync_chapters_inner(manga_id, chapters, now_ms))
    }

    /// Saves a list fresh from the site, which replaces the old one: entries the site no
    /// longer lists go, and their progress (watched or read, where it stopped, history,
    /// download) moves to the new entry with the same number, or the same name when
    /// unnumbered. Sites such as AnimePahe change every episode's address now and then,
    /// which would otherwise list each episode twice. A dropped entry that is downloaded
    /// stays, and an empty list (a failed fetch) changes nothing. Returns how many entries
    /// are new to the person, not counting ones that only replaced an old address.
    /// When each title's chapter list was last fetched (ms; 0 if never), by title id.
    pub fn last_checked(&self) -> HashMap<i64, i64> {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare("SELECT id, last_updated FROM manga WHERE in_library = 1") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
                map.extend(rows.flatten());
            }
        }
        map
    }

    /// The newest time any title of side `kind` in the open library had its chapters fetched
    /// (ms; 0 if none): what "Checked … ago" falls back on before a check has been remembered.
    pub fn last_library_check(&self, kind: i32) -> i64 {
        self.conn
            .query_row(
                "SELECT COALESCE(MAX(last_updated), 0) FROM manga WHERE in_library = 1 AND is_private = 0 AND kind = ?1",
                params![kind],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// Stamps `manga.last_updated = now_ms` without modifying chapters (used when a valid
    /// empty-chapter response completes so resumable update cycles don't re-check the title).
    pub fn touch_last_updated(&self, manga_id: i64, now_ms: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE manga SET last_updated = ?1 WHERE id = ?2",
            params![now_ms, manga_id],
        )?;
        Ok(())
    }

    /// Stamps `manga.last_updated = now_ms` only when the title was already fetched at least once
    /// (`last_updated > 0`). Used on non-network source errors so broken/Cloudflare titles do not
    /// stay stuck at the front of resumable update queues, while preserving `last_updated == 0`
    /// so never-fetched titles still populate back-catalog silently on their first successful fetch.
    pub fn touch_last_updated_if_checked(&self, manga_id: i64, now_ms: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE manga SET last_updated = ?1 WHERE id = ?2 AND last_updated > 0",
            params![now_ms, manga_id],
        )?;
        Ok(())
    }

    pub fn refresh_chapters(&self, manga_id: i64, chapters: &[ChapterItem], now_ms: i64) -> rusqlite::Result<usize> {
        if chapters.is_empty() {
            return Ok(0);
        }
        // Read-only diff BEFORE acquiring the SQLite WAL `BEGIN IMMEDIATE` write lock.
        // On the 95%+ of titles whose chapter list is unchanged during a library check, this
        // avoids holding a write transaction across 3 table scans and N redundant UPDATE statements.
        let prev_last_updated: i64 = self
            .conn
            .prepare_cached("SELECT last_updated FROM manga WHERE id = ?1")?
            .query_row(params![manga_id], |r| r.get(0))
            .unwrap_or(0);
        let before = self.list_chapters(manga_id)?;
        let unchanged = prev_last_updated > 0
            && before.len() == chapters.len()
            && before.iter().zip(chapters.iter()).all(|(old, new)| {
                old.url == new.url
                    && old.name == new.name
                    && old.scanlator == new.scanlator
                    && (old.chapter_number - new.chapter_number).abs() <= f32::EPSILON
                    && old.date_upload == new.date_upload
            });
        if unchanged {
            self.conn.execute(
                "UPDATE manga SET last_updated = ?1 WHERE id = ?2",
                params![now_ms, manga_id],
            )?;
            return Ok(0);
        }
        self.with_tx(|| {
            let prev_last_updated: i64 = self
                .conn
                .prepare_cached("SELECT last_updated FROM manga WHERE id = ?1")?
                .query_row(params![manga_id], |r| r.get(0))
                .unwrap_or(0);
            let before = self.list_chapters(manga_id)?;
            // First fetch for a title on this device (whether browsed outside the library, added via
            // long-press, restored from backup, or synced via DIY Sync with only watched chapters)
            // populates its back-catalog silently (`date_fetch = 0`) instead of flooding Updates.
            let initial_fetch = prev_last_updated == 0;
            let old_fetch_dates = if before.is_empty() { HashMap::new() } else { self.chapter_fetch_dates(manga_id)? };
            let fresh_plain: HashSet<&str> = chapters.iter().map(|c| plain_chapter_url(&c.url)).collect();
            let known_plain: HashSet<&str> = before.iter().map(|c| plain_chapter_url(&c.url)).collect();
            let stale: Vec<&ChapterItem> = before.iter().filter(|c| !fresh_plain.contains(plain_chapter_url(&c.url))).collect();
            let (_, inserted_updates) = self.sync_chapters_with_policy(manga_id, chapters, now_ms, initial_fetch, prev_last_updated)?;
            let mut replaced_updates: HashSet<i64> = HashSet::new();
            let mut replaced_any: HashSet<i64> = HashSet::new();
            if !stale.is_empty() {
                let now = self.list_chapters(manga_id)?;
                let new_fetch_dates = self.chapter_fetch_dates(manga_id)?;
                let fresh: Vec<&ChapterItem> = now.iter().filter(|c| fresh_plain.contains(plain_chapter_url(&c.url))).collect();
                for old in stale {
                    let target = if old.chapter_number >= 0.0 {
                        fresh
                            .iter()
                            .find(|c| c.chapter_number == old.chapter_number && c.scanlator == old.scanlator)
                            .or_else(|| fresh.iter().find(|c| c.chapter_number == old.chapter_number))
                    } else {
                        fresh.iter().find(|c| c.name == old.name)
                    };
                    match target {
                        Some(new) if new.id == old.id => continue,
                        Some(new) => {
                            let old_df = old_fetch_dates.get(&old.id).copied().unwrap_or(0);
                            let is_fresh_replacement = !known_plain.contains(plain_chapter_url(&new.url)) && replaced_any.insert(new.id);
                            if is_fresh_replacement && new_fetch_dates.contains_key(&new.id) {
                                replaced_updates.insert(new.id);
                            }
                            self.conn.execute(
                                "UPDATE chapters SET read = MAX(read, ?2),
                                     last_page_read = CASE WHEN last_page_read = 0 THEN ?3 ELSE last_page_read END,
                                     total_pages = CASE WHEN total_pages = 0 THEN ?4 ELSE total_pages END,
                                     position_ms = CASE WHEN position_ms = 0 THEN ?5 ELSE position_ms END,
                                     duration_ms = CASE WHEN duration_ms = 0 THEN ?6 ELSE duration_ms END,
                                     downloaded_path = CASE WHEN downloaded_path = '' THEN ?7 ELSE downloaded_path END,
                                     date_fetch = CASE WHEN ?9 != 0 THEN ?8 ELSE MAX(date_fetch, ?8) END
                                 WHERE id = ?1",
                                params![
                                    new.id,
                                    old.read as i32,
                                    old.last_page_read,
                                    old.total_pages,
                                    old.position_ms,
                                    old.duration_ms,
                                    old.downloaded_path,
                                    old_df,
                                    is_fresh_replacement as i32,
                                ],
                            )?;
                            self.conn.execute("UPDATE OR IGNORE history SET chapter_id = ?2 WHERE chapter_id = ?1", params![old.id, new.id])?;
                            self.conn.execute("UPDATE translate_runs SET chapter_id = ?2 WHERE chapter_id = ?1", params![old.id, new.id])?;
                        }
                        None if !old.downloaded_path.is_empty() => continue,
                        None => {}
                    }
                    self.conn.execute("DELETE FROM history WHERE chapter_id = ?1", params![old.id])?;
                    self.conn.execute("DELETE FROM chapters WHERE id = ?1", params![old.id])?;
                }
            }
            let new_count = if initial_fetch { 0 } else { inserted_updates.saturating_sub(replaced_updates.len()) };
            if new_count > 0 {
                self.queue_new_updates_sync(manga_id, now_ms);
            }
            Ok(new_count)
        })
    }

    fn sync_chapters_inner(&self, manga_id: i64, chapters: &[ChapterItem], now_ms: i64) -> rusqlite::Result<usize> {
        self.sync_chapters_with_fetch(manga_id, chapters, now_ms, now_ms)
    }

    fn sync_chapters_with_fetch(&self, manga_id: i64, chapters: &[ChapterItem], now_ms: i64, new_date_fetch: i64) -> rusqlite::Result<usize> {
        let (inserted, _) = self.sync_chapters_with_policy(manga_id, chapters, now_ms, new_date_fetch == 0, 0)?;
        Ok(inserted)
    }

    /// Upserts `chapters` for `manga_id` and returns `(total_inserted, update_stamped_inserted)`.
    /// When `suppress_all_fetch` is true (initial fetch or migration) or a newly inserted chapter's
    /// `date_upload` is historical (>30 days old and predating `prev_last_updated`), `date_fetch`
    /// is stored as `0` so old back-catalog episodes never appear as new updates today.
    fn sync_chapters_with_policy(
        &self,
        manga_id: i64,
        chapters: &[ChapterItem],
        now_ms: i64,
        suppress_all_fetch: bool,
        prev_last_updated: i64,
    ) -> rusqlite::Result<(usize, usize)> {
        // Saved chapters by their plain address: an extension's carried details (see plain_chapter_url) may change
        // between refreshes, and the chapter, with its read marks, stays the same one.
        let mut existing: HashMap<String, String> = {
            let mut stmt = self.conn.prepare_cached("SELECT url FROM chapters WHERE manga_id = ?1")?;
            let rows = stmt.query_map(params![manga_id], |r| r.get::<_, String>(0))?;
            rows.map(|u| u.map(|u| (plain_chapter_url(&u).to_string(), u))).collect::<rusqlite::Result<HashMap<String, String>>>()?
        };
        let mut readdress_stmt = self.conn.prepare_cached("UPDATE chapters SET url = ?1 WHERE manga_id = ?2 AND url = ?3")?;
        let mut update_stmt = self.conn.prepare_cached(
            "UPDATE chapters SET name = ?1, scanlator = ?2, chapter_number = ?3, date_upload = ?4, source_order = ?5
             WHERE manga_id = ?6 AND url = ?7
               AND (name IS NOT ?1 OR scanlator IS NOT ?2 OR chapter_number IS NOT ?3 OR date_upload IS NOT ?4 OR source_order IS NOT ?5)",
        )?;
        let mut insert_stmt = self.conn.prepare_cached(
            "INSERT INTO chapters (manga_id, url, name, scanlator, chapter_number, date_upload, date_fetch, source_order, downloaded_path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        let mut inserted = 0usize;
        let mut inserted_updates = 0usize;
        for (idx, ch) in chapters.iter().enumerate() {
            let plain = plain_chapter_url(&ch.url).to_string();
            if let Some(saved) = existing.get(&plain).cloned() {
                if saved != ch.url {
                    readdress_stmt.execute(params![ch.url, manga_id, saved])?;
                    existing.insert(plain, ch.url.clone());
                }
                update_stmt.execute(params![ch.name, ch.scanlator, ch.chapter_number, ch.date_upload, idx as i64, manga_id, ch.url])?;
            } else {
                let historical_back_catalog = ch.date_upload > 0
                    && now_ms.saturating_sub(ch.date_upload) > BACK_CATALOG_AGE_MS
                    && (prev_last_updated == 0 || ch.date_upload < prev_last_updated);
                let ch_date_fetch = if suppress_all_fetch || historical_back_catalog { 0 } else { now_ms };
                insert_stmt.execute(params![
                    manga_id,
                    ch.url,
                    ch.name,
                    ch.scanlator,
                    ch.chapter_number,
                    ch.date_upload,
                    ch_date_fetch,
                    idx as i64,
                    ch.downloaded_path,
                ])?;
                existing.insert(plain, ch.url.clone());
                inserted += 1;
                if ch_date_fetch > 0 {
                    inserted_updates += 1;
                }
            }
        }
        self.conn.execute(
            "UPDATE manga SET last_updated = ?1 WHERE id = ?2",
            params![now_ms, manga_id],
        )?;
        Ok((inserted, inserted_updates))
    }

    /// Saves where an episode's playback stopped and how long it is.
    pub fn set_episode_position(&self, chapter_id: i64, position_ms: i64, duration_ms: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE chapters SET position_ms = ?2, duration_ms = CASE WHEN ?3 > 0 THEN ?3 ELSE duration_ms END WHERE id = ?1",
            params![chapter_id, position_ms.max(0), duration_ms],
        )?;
        self.queue_chapter_sync(chapter_id, 0);
        Ok(())
    }

    pub fn list_chapters(&self, manga_id: i64) -> rusqlite::Result<Vec<ChapterItem>> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!("{CHAPTER_SELECT} WHERE manga_id = ?1 ORDER BY source_order ASC"))?;
        let rows = stmt.query_map(params![manga_id], row_to_chapter)?;
        rows.collect()
    }

    pub fn update_chapter_progress(
        &self,
        chapter_id: i64,
        manga_id: i64,
        page: i32,
        total_pages: i32,
        mark_read: bool,
        now_ms: i64,
        record_history: bool,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE chapters SET last_page_read = ?1, total_pages = CASE WHEN ?2 > 0 THEN ?2 ELSE total_pages END,
             read = CASE WHEN ?3 != 0 THEN 1 ELSE read END WHERE id = ?4",
            params![page, total_pages, if mark_read { 1 } else { 0 }, chapter_id],
        )?;
        if record_history {
            self.conn.execute(
                "INSERT INTO history (chapter_id, manga_id, last_read_ms)
                 SELECT ?1, ?2, ?3 WHERE NOT EXISTS (SELECT 1 FROM manga WHERE id = ?2 AND is_private != 0)
                 ON CONFLICT(chapter_id) DO UPDATE SET last_read_ms = excluded.last_read_ms",
                params![chapter_id, manga_id, now_ms],
            )?;
        }
        self.queue_chapter_sync(chapter_id, if record_history { now_ms } else { 0 });
        Ok(())
    }

    pub fn set_chapter_read(&self, chapter_id: i64, read: bool) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE chapters SET read = ?1 WHERE id = ?2",
            params![if read { 1 } else { 0 }, chapter_id],
        )?;
        self.queue_mark_chapters_sync(&[chapter_id], read);
        Ok(())
    }

    /// Marks chapters read or unread in one go; unread also forgets the page reached.
    pub fn set_chapters_read(&self, ids: &[i64], read: bool) -> rusqlite::Result<()> {
        self.with_tx(|| {
            let mut stmt = self.conn.prepare_cached(if read {
                "UPDATE chapters SET read = 1 WHERE id = ?1"
            } else {
                "UPDATE chapters SET read = 0, last_page_read = 0 WHERE id = ?1"
            })?;
            for id in ids {
                stmt.execute(params![id])?;
            }
            Ok(())
        })?;
        self.queue_mark_chapters_sync(ids, read);
        Ok(())
    }

    pub fn set_chapter_downloaded(&self, chapter_id: i64, path: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE chapters SET downloaded_path = ?1 WHERE id = ?2",
            params![path, chapter_id],
        )?;
        Ok(())
    }

    pub fn list_downloaded_manga_ids(&self) -> std::collections::HashSet<i64> {
        let mut out = std::collections::HashSet::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT DISTINCT manga_id FROM chapters WHERE downloaded_path != ''")
        {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, i64>(0)) {
                for id in rows.flatten() {
                    out.insert(id);
                }
            }
        }
        out
    }

    pub fn clear_all_downloaded_paths(&self) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE chapters SET downloaded_path = '' WHERE downloaded_path != ''", [])?;
        Ok(())
    }

    pub fn list_history(&self, limit: usize, kind: i32) -> rusqlite::Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT m.id, m.source_id, m.url, m.title, m.thumbnail_url,
                    c.id, c.url, c.name, c.last_page_read, h.last_read_ms
             FROM history h
             JOIN chapters c ON c.id = h.chapter_id
             JOIN manga m ON m.id = h.manga_id
             WHERE m.is_private = 0 AND m.kind = ?2
             ORDER BY h.last_read_ms DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64, kind], |r| {
            Ok(HistoryEntry {
                manga_id: r.get(0)?,
                source_id: r.get(1)?,
                manga_url: r.get(2)?,
                manga_title: r.get(3)?,
                thumbnail_url: r.get(4)?,
                chapter_id: r.get(5)?,
                chapter_url: r.get(6)?,
                chapter_name: r.get(7)?,
                last_page_read: r.get(8)?,
                last_read_ms: r.get(9)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Takes one chapter out of history; its progress stays.
    pub fn remove_history(&self, chapter_id: i64) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM history WHERE chapter_id = ?1", params![chapter_id])?;
        Ok(())
    }

    /// Puts a removed history entry back with its old time.
    pub fn restore_history(&self, chapter_id: i64, manga_id: i64, last_read_ms: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO history (chapter_id, manga_id, last_read_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT(chapter_id) DO UPDATE SET last_read_ms = excluded.last_read_ms",
            params![chapter_id, manga_id, last_read_ms],
        )?;
        Ok(())
    }

    pub fn clear_history(&self) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        self.queue_sync_op(holo_sync_client::SyncOp::ClearHistory {
            kind: None,
            updated_ms: crate::db_sync::now_ms(),
        });
        Ok(())
    }

    /// Replaces a title's tracking links with these.
    pub fn set_tracks(&self, manga_id: i64, links: &[crate::model::TrackLink]) -> rusqlite::Result<()> {
        holo_track::store::replace_links(&self.conn, manga_id, links)?;
        self.queue_tracks_sync(manga_id);
        Ok(())
    }

    /// A title's tracking links, in the order they were saved.
    pub fn list_tracks(&self, manga_id: i64) -> rusqlite::Result<Vec<crate::model::TrackLink>> {
        holo_track::store::list_links(&self.conn, manga_id)
    }

    /// One title's history: (chapter url, when last read), every entry it has.
    pub fn history_of_manga(&self, manga_id: i64) -> rusqlite::Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.url, h.last_read_ms FROM history h JOIN chapters c ON c.id = h.chapter_id
             WHERE h.manga_id = ?1 ORDER BY h.last_read_ms DESC",
        )?;
        let rows = stmt.query_map(params![manga_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// One title's history including `read_duration_ms` for `.tachibk` export.
    pub fn history_with_duration_of_manga(&self, manga_id: i64) -> rusqlite::Result<Vec<(String, i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.url, h.last_read_ms, h.read_duration_ms FROM history h JOIN chapters c ON c.id = h.chapter_id
             WHERE h.manga_id = ?1 ORDER BY h.last_read_ms DESC",
        )?;
        let rows = stmt.query_map(params![manga_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect()
    }

    /// History entries: of one kind (0 manga, 1 anime) as the History tab shows them,
    /// private titles left out, or every entry when `kind` is None.
    pub fn count_history(&self, kind: Option<i32>) -> rusqlite::Result<usize> {
        let n: i64 = match kind {
            None => self.conn.query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))?,
            Some(k) => self.conn.query_row(
                "SELECT COUNT(*) FROM history h JOIN manga m ON m.id = h.manga_id WHERE m.kind = ?1 AND m.is_private = 0",
                params![k],
                |r| r.get(0),
            )?,
        };
        Ok(n as usize)
    }

    /// Deletes the history the History tab shows for one kind; private titles keep theirs.
    pub fn clear_history_of_kind(&self, kind: i32) -> rusqlite::Result<()> {
        self.conn.execute(
            "DELETE FROM history WHERE manga_id IN (SELECT id FROM manga WHERE kind = ?1 AND is_private = 0)",
            params![kind],
        )?;
        self.queue_sync_op(holo_sync_client::SyncOp::ClearHistory {
            kind: Some(kind),
            updated_ms: crate::db_sync::now_ms(),
        });
        Ok(())
    }

    pub fn clear_private_library(&self) -> rusqlite::Result<usize> {
        self.conn.execute(
            "DELETE FROM history WHERE manga_id IN (SELECT id FROM manga WHERE is_private = 1)",
            [],
        )?;
        let n = self.conn.execute("DELETE FROM manga WHERE is_private = 1", [])?;
        self.queue_sync_op(holo_sync_client::SyncOp::ClearPrivate {
            updated_ms: crate::db_sync::now_ms(),
        });
        Ok(n)
    }

    pub fn list_updates(&self, limit: usize, kind: i32) -> rusqlite::Result<Vec<UpdateEntry>> {
        // Cap by recent (series, day) groups rather than raw chapter rows, so a single series
        // adding 120+ chapters on one day never pushes older Updates history off the page.
        let mut stmt = self.conn.prepare_cached(
            "WITH recent_groups AS (
                 SELECT c.manga_id,
                        (c.date_fetch / 86400000) AS day_bucket,
                        MAX(c.date_fetch) AS max_fetch
                 FROM chapters c
                 JOIN manga m ON m.id = c.manga_id
                 WHERE m.in_library = 1 AND m.is_private = 0 AND m.kind = ?2 AND c.date_fetch > 0
                 GROUP BY c.manga_id, day_bucket
                 ORDER BY max_fetch DESC
                 LIMIT ?1
             )
             SELECT m.id, m.source_id, m.url, m.title, m.thumbnail_url,
                    c.id, c.url, c.name, c.date_fetch, c.read, c.downloaded_path <> ''
             FROM recent_groups g
             JOIN chapters c ON c.manga_id = g.manga_id
                            AND c.date_fetch > 0
                            AND (c.date_fetch / 86400000) = g.day_bucket
             JOIN manga m ON m.id = c.manga_id
             ORDER BY c.date_fetch DESC, c.source_order ASC",
        )?;
        let rows = stmt.query_map(params![limit as i64, kind], |r| {
            Ok(UpdateEntry {
                manga_id: r.get(0)?,
                source_id: r.get(1)?,
                manga_url: r.get(2)?,
                manga_title: r.get(3)?,
                thumbnail_url: r.get(4)?,
                chapter_id: r.get(5)?,
                chapter_url: r.get(6)?,
                chapter_name: r.get(7)?,
                date_fetch_ms: r.get(8)?,
                read: r.get::<_, i32>(9)? != 0,
                downloaded: r.get::<_, i32>(10)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_categories(&self) -> rusqlite::Result<Vec<Category>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id, name, sort_order FROM categories ORDER BY sort_order ASC, id ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok(Category { id: r.get(0)?, name: r.get(1)?, sort_order: r.get(2)? })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn add_category(&self, name: &str) -> rusqlite::Result<i64> {
        let trimmed = name.trim();
        let inserted = self.conn.execute(
            "INSERT OR IGNORE INTO categories (name, sort_order)
             VALUES (?1, COALESCE((SELECT MAX(sort_order) + 1 FROM categories), 0))",
            params![trimmed],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM categories WHERE name = ?1",
            params![trimmed],
            |r| r.get(0),
        )?;
        if inserted > 0 {
            self.queue_sync_op(holo_sync_client::SyncOp::CategoryUpsert {
                name: trimmed.to_string(),
                old_name: None,
                sort_order: 0,
                updated_ms: crate::db_sync::now_ms(),
            });
        }
        Ok(id)
    }

    /// Published rows only; installed state is supplied by the host after launch.
    pub fn save_repo_list(&self, url: &str, entries: &[RepoExtension], fetched_at: i64) -> rusqlite::Result<()> {
        let json = serde_json::to_string(entries).expect("serializable list");
        self.conn.execute("INSERT OR REPLACE INTO repo_lists (url, fetched_at, entries) VALUES (?1, ?2, ?3)",
            params![url, fetched_at, json])?;
        Ok(())
    }

    pub fn load_repo_list(&self, url: &str) -> Option<(i64, Vec<RepoExtension>)> {
        let (at, json): (i64, String) = self.conn.query_row(
            "SELECT fetched_at, entries FROM repo_lists WHERE url = ?1", [url],
            |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
        Some((at, serde_json::from_str(&json).ok()?))
    }

    pub fn list_repos(&self) -> rusqlite::Result<Vec<ExtensionRepo>> {
        let mut stmt = self.conn.prepare("SELECT id, url, name FROM repos ORDER BY id ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok(ExtensionRepo { id: r.get(0)?, url: r.get(1)?, name: r.get(2)? })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn add_repo(&self, url: &str, name: &str) -> rusqlite::Result<()> {
        let clean = url.trim().trim_end_matches('/');
        if clean.is_empty() {
            return Ok(());
        }
        self.conn.execute(
            "INSERT OR REPLACE INTO repos (url, name) VALUES (?1, ?2)",
            params![clean, name.trim()],
        )?;
        self.queue_sync_op(holo_sync_client::SyncOp::RepoUpsert {
            url: clean.to_string(),
            name: name.trim().to_string(),
            old_url: None,
            updated_ms: crate::db_sync::now_ms(),
        });
        Ok(())
    }

    pub fn update_repo(&self, id: i64, url: &str, name: &str) -> rusqlite::Result<bool> {
        let clean = url.trim().trim_end_matches('/');
        if clean.is_empty() {
            return Ok(false);
        }
        let old_url: Option<String> = self
            .conn
            .query_row("SELECT url FROM repos WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        let Some(old_url) = old_url else {
            return Ok(false);
        };
        let dup: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM repos WHERE url = ?1 AND id != ?2", params![clean, id], |r| r.get(0))
            .optional()?;
        if dup.is_some() {
            return Ok(false);
        }
        if old_url != clean {
            self.conn.execute("DELETE FROM repo_lists WHERE url = ?1", params![old_url])?;
            self.conn.execute(
                "UPDATE repos SET url = ?1, name = ?2, sides = 0 WHERE id = ?3",
                params![clean, name.trim(), id],
            )?;
        } else {
            self.conn.execute("UPDATE repos SET name = ?1 WHERE id = ?2", params![name.trim(), id])?;
        }
        self.queue_sync_op(holo_sync_client::SyncOp::RepoUpsert {
            url: clean.to_string(),
            name: name.trim().to_string(),
            old_url: if old_url != clean { Some(old_url) } else { None },
            updated_ms: crate::db_sync::now_ms(),
        });
        Ok(true)
    }

    /// Keeps what a list's `repo.json` says, by the list's folder.
    pub fn set_repo_meta(&self, url: &str, m: &crate::model::RepoMeta) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO repo_meta (base, name, short_name, website, signing_key) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![crate::model::repo_base(url), m.name, m.short_name, m.website, m.signing_key],
        )?;
        Ok(())
    }

    /// Records which sides a list gives extensions for, so a backup can put it where Mihon
    /// (manga) or Aniyomi (anime) keeps such lists.
    pub fn set_repo_sides(&self, url: &str, manga: bool, anime: bool) -> rusqlite::Result<()> {
        let sides = manga as i64 | (anime as i64) << 1;
        self.conn.execute("UPDATE repos SET sides = ?1 WHERE url = ?2", params![sides, url.trim()])?;
        Ok(())
    }

    /// Each list's sides (see `set_repo_sides`), by address.
    pub fn repo_sides(&self) -> HashMap<String, i64> {
        let mut out = HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare("SELECT url, sides FROM repos") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
                out.extend(rows.flatten());
            }
        }
        out
    }

    /// Every list's details, by folder.
    pub fn repo_metas(&self) -> HashMap<String, crate::model::RepoMeta> {
        let mut out = HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare("SELECT base, name, short_name, website, signing_key FROM repo_meta") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, crate::model::RepoMeta { name: r.get(1)?, short_name: r.get(2)?, website: r.get(3)?, signing_key: r.get(4)? }))
            }) {
                out.extend(rows.flatten());
            }
        }
        out
    }

    pub fn remove_repo(&self, id: i64) -> rusqlite::Result<()> {
        let url: Option<String> = self
            .conn
            .query_row("SELECT url FROM repos WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        self.conn.execute("DELETE FROM repo_lists WHERE url IN (SELECT url FROM repos WHERE id = ?1)", params![id])?;
        self.conn.execute("DELETE FROM repos WHERE id = ?1", params![id])?;
        if let Some(url) = url {
            self.queue_sync_op(holo_sync_client::SyncOp::RepoDelete {
                url,
                updated_ms: crate::db_sync::now_ms(),
            });
        }
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_third_party_meta(&self, manga_id: i64) -> Option<holo_track::TitleMetadata> {
        let payload: String = self
            .conn
            .query_row("SELECT payload FROM third_party_meta WHERE manga_id = ?1", params![manga_id], |r| r.get(0))
            .optional()
            .ok()??;
        serde_json::from_str(&payload).ok()
    }

    pub fn put_third_party_meta(&self, manga_id: i64, meta: &holo_track::TitleMetadata) -> rusqlite::Result<()> {
        let payload = serde_json::to_string(meta).unwrap_or_default();
        self.conn.execute(
            "INSERT OR REPLACE INTO third_party_meta (manga_id, fetched_at, payload) VALUES (?1, ?2, ?3)",
            params![manga_id, meta.fetched_at, payload],
        )?;
        Ok(())
    }

    /// Loads canonical + alternate titles from persisted `third_party_meta` rows so
    /// migration can reuse cached AniList/MangaUpdates synonyms offline across restarts.
    pub fn list_all_third_party_meta_titles(&self) -> std::collections::HashMap<i64, Vec<String>> {
        let mut out: std::collections::HashMap<i64, Vec<String>> = std::collections::HashMap::new();
        let Ok(mut stmt) = self.conn.prepare("SELECT manga_id, payload FROM third_party_meta") else {
            return out;
        };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) else {
            return out;
        };
        for row in rows.flatten() {
            let (manga_id, payload) = row;
            let Ok(meta) = serde_json::from_str::<holo_track::TitleMetadata>(&payload) else {
                continue;
            };
            let entry = out.entry(manga_id).or_default();
            for s in std::iter::once(meta.title.as_str())
                .chain(meta.alt_titles.iter().map(String::as_str))
                .chain(std::iter::once(meta.native_title.as_str()))
            {
                let trimmed = s.trim();
                if !trimmed.is_empty() && !entry.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
                    entry.push(trimmed.to_string());
                }
            }
        }
        out
    }

    pub fn get_third_party_cache(&self, cache_key: &str) -> Option<(i64, String)> {
        self.conn
            .query_row(
                "SELECT fetched_at, payload FROM third_party_cache WHERE cache_key = ?1",
                params![cache_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()?
    }

    pub fn put_third_party_cache(&self, cache_key: &str, fetched_at: i64, payload: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO third_party_cache (cache_key, fetched_at, payload) VALUES (?1, ?2, ?3)",
            params![cache_key, fetched_at, payload],
        )?;
        // Keep cache bounded to the 300 most recently fetched entries so browse metadata never bloats DB size.
        self.conn.execute(
            "DELETE FROM third_party_cache WHERE cache_key NOT IN (SELECT cache_key FROM third_party_cache ORDER BY fetched_at DESC LIMIT 300)",
            [],
        )?;
        Ok(())
    }

    /// No manga, no repos and no user settings saved: a first start.
    /// Auto-seeded device identity keys (`sync_device_id`, `local_device_name`) are written on
    /// startup before the user interacts with the welcome wizard and must not mark a fresh DB old.
    pub fn is_fresh(&self) -> bool {
        let count = |sql: &str| self.conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(1);
        count("SELECT COUNT(*) FROM manga") == 0
            && count("SELECT COUNT(*) FROM repos") == 0
            && count("SELECT COUNT(*) FROM settings WHERE key NOT IN ('sync_device_id', 'local_device_name')") == 0
    }

}

fn row_to_manga(r: &rusqlite::Row<'_>) -> rusqlite::Result<MangaItem> {
    Ok(MangaItem {
        id: r.get(0)?,
        source_id: r.get(1)?,
        url: r.get(2)?,
        title: r.get(3)?,
        author: r.get(4)?,
        artist: r.get(5)?,
        description: r.get(6)?,
        genre: r.get(7)?,
        status: r.get(8)?,
        thumbnail_url: r.get(9)?,
        in_library: r.get::<_, i32>(10)? != 0,
        category_id: r.get(11)?,
        reader_mode: r.get(12)?,
        unread_count: r.get(13)?,
        total_chapters: r.get(14)?,
        date_added: r.get(15)?,
        last_read_ms: r.get(16)?,
        latest_upload_ms: r.get(17)?,
        has_started: r.get::<_, i32>(18)? != 0,
        is_private: r.get::<_, i32>(19)? != 0,
        kind: r.get(20)?,
        airing_notify: r.get::<_, i32>(21)? != 0,
    })
}

fn row_to_chapter(r: &rusqlite::Row<'_>) -> rusqlite::Result<ChapterItem> {
    Ok(ChapterItem {
        id: r.get(0)?,
        manga_id: r.get(1)?,
        url: r.get(2)?,
        name: r.get(3)?,
        scanlator: r.get(4)?,
        chapter_number: r.get(5)?,
        date_upload: r.get(6)?,
        read: r.get::<_, i32>(7)? != 0,
        last_page_read: r.get(8)?,
        total_pages: r.get(9)?,
        downloaded_path: r.get(10)?,
        position_ms: r.get(11)?,
        duration_ms: r.get(12)?,
    })
}

/// A chapter address without the details an extension carries at its end ("#holo_memo=…", added by converted
/// extensions and by the Android host): the part that names the chapter.
pub fn plain_chapter_url(url: &str) -> &str {
    url.rfind("#holo_memo=").map_or(url, |i| &url[..i])
}

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "db_lock_tests.rs"]
mod db_lock_tests;
