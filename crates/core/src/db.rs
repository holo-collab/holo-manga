//! SQLite persistence (`rusqlite`) for Library, Chapters, Categories, History, Updates, and Repos.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::model::{
    AppSettings, Look, ThemeMode, Category, ChapterItem, ExtensionRepo, RepoExtension, HistoryEntry, LibraryDisplay, LibrarySort,
    MangaItem, MediaKind, ReaderMode, TranslateRun, UpdateEntry,
};

/// A chapter/episode whose upload date is more than 30 days older than when it was fetched
/// is historical back-catalog (not a fresh release) and must not flood the Updates feed.
const BACK_CATALOG_AGE_MS: i64 = 30 * 86_400_000;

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
        let _ = self.conn.execute("ALTER TABLE manga ADD COLUMN is_private INTEGER NOT NULL DEFAULT 0", []);
        // Anime support: 0 manga, 1 anime. Old rows are manga.
        let _ = self.conn.execute("ALTER TABLE manga ADD COLUMN kind INTEGER NOT NULL DEFAULT 0", []);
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
        let manga_id: Option<i64> =
            self.conn.query_row("SELECT manga_id FROM chapters WHERE id = ?1", params![chapter_id], |r| r.get(0)).optional()?;
        let Some(mid) = manga_id else { return Ok(None) };
        Ok(self.list_chapters(mid)?.into_iter().find(|c| c.id == chapter_id))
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
            .query_row(
                "SELECT m.id, m.source_id, m.url, m.title, m.author, m.artist, m.description,
                        m.genre, m.status, m.thumbnail_url, m.in_library, m.category_id, m.reader_mode,
                        COALESCE(SUM(CASE WHEN c.read = 0 THEN 1 ELSE 0 END), 0),
                        COUNT(c.id),
                        m.date_added,
                        COALESCE((SELECT MAX(h.last_read_ms) FROM history h WHERE h.manga_id = m.id), 0),
                        COALESCE(MAX(c.date_upload), 0),
                        COALESCE(MAX(CASE WHEN c.read != 0 OR c.last_page_read > 0 THEN 1 ELSE 0 END), 0),
                        m.is_private, m.kind
                 FROM manga m
                 LEFT JOIN chapters c ON c.manga_id = m.id
                 WHERE m.id = ?1
                 GROUP BY m.id",
                params![id],
                row_to_manga,
            )
            .optional()
    }

    pub fn get_manga_by_source_url(&self, source_id: i64, url: &str) -> rusqlite::Result<Option<MangaItem>> {
        self.conn
            .query_row(
                "SELECT m.id, m.source_id, m.url, m.title, m.author, m.artist, m.description,
                        m.genre, m.status, m.thumbnail_url, m.in_library, m.category_id, m.reader_mode,
                        COALESCE(SUM(CASE WHEN c.read = 0 THEN 1 ELSE 0 END), 0),
                        COUNT(c.id),
                        m.date_added,
                        COALESCE((SELECT MAX(h.last_read_ms) FROM history h WHERE h.manga_id = m.id), 0),
                        COALESCE(MAX(c.date_upload), 0),
                        COALESCE(MAX(CASE WHEN c.read != 0 OR c.last_page_read > 0 THEN 1 ELSE 0 END), 0),
                        m.is_private, m.kind
                 FROM manga m
                 LEFT JOIN chapters c ON c.manga_id = m.id
                 WHERE m.source_id = ?1 AND m.url = ?2
                 GROUP BY m.id",
                params![source_id, url],
                row_to_manga,
            )
            .optional()
    }

    pub fn set_in_library(&self, manga_id: i64, in_library: bool, category_id: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE manga SET in_library = ?1, category_id = ?2,
             is_private = CASE WHEN ?1 = 0 THEN 0 ELSE is_private END,
             date_added = CASE WHEN ?1 != 0 AND date_added = 0 THEN strftime('%s','now') * 1000 ELSE date_added END
             WHERE id = ?3",
            params![if in_library { 1 } else { 0 }, category_id, manga_id],
        )?;
        self.queue_manga_sync(manga_id);
        Ok(())
    }

    pub fn set_manga_private(&self, manga_id: i64, in_library: bool, is_private: bool) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE manga SET in_library = ?1, is_private = ?2,
             date_added = CASE WHEN ?1 != 0 AND date_added = 0 THEN strftime('%s','now') * 1000 ELSE date_added END
             WHERE id = ?3",
            params![if in_library { 1 } else { 0 }, if is_private { 1 } else { 0 }, manga_id],
        )?;
        if is_private {
            let _ = self.conn.execute("DELETE FROM history WHERE manga_id = ?1", params![manga_id]);
        }
        self.queue_manga_sync(manga_id);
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
                match crate::ui::chapter_dedup_key(&probe) {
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
        let sql_with_cat = "
            WITH lib_ids AS (
                SELECT id FROM manga
                WHERE in_library = 1 AND is_private = ?1 AND category_id = ?2 AND LOWER(title) LIKE ?3 AND kind = ?4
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
                   m.is_private, m.kind
            FROM manga m
            LEFT JOIN ch_agg c ON c.manga_id = m.id
            LEFT JOIN h_agg h ON h.manga_id = m.id
            WHERE m.in_library = 1 AND m.is_private = ?1 AND m.category_id = ?2 AND LOWER(m.title) LIKE ?3 AND m.kind = ?4
            ORDER BY LOWER(m.title) ASC";
        let sql_all = "
            WITH lib_ids AS (
                SELECT id FROM manga
                WHERE in_library = 1 AND is_private = ?1 AND LOWER(title) LIKE ?2 AND kind = ?3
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
                   m.is_private, m.kind
            FROM manga m
            LEFT JOIN ch_agg c ON c.manga_id = m.id
            LEFT JOIN h_agg h ON h.manga_id = m.id
            WHERE m.in_library = 1 AND m.is_private = ?1 AND LOWER(m.title) LIKE ?2 AND m.kind = ?3
            ORDER BY LOWER(m.title) ASC";
        let mut stmt = if category_id.is_some() {
            self.conn.prepare_cached(sql_with_cat)?
        } else {
            self.conn.prepare_cached(sql_all)?
        };
        let rows = if let Some(cid) = category_id {
            stmt.query_map(params![priv_i, cid, q, kind], row_to_manga)?
        } else {
            stmt.query_map(params![priv_i, q, kind], row_to_manga)?
        };
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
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
        let tx = if self.conn.is_autocommit() { Some(self.conn.unchecked_transaction()?) } else { None };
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
        self.set_in_library(saved.id, true, target.category_id)?;
        if is_priv {
            self.set_manga_private(saved.id, true, true)?;
        }
        if let Some(ref om) = old_manga {
            if om.date_added > 0 {
                self.conn.execute("UPDATE manga SET date_added = ?1 WHERE id = ?2", params![om.date_added, saved.id])?;
            }
        }
        let mut old_fetch_dates: HashMap<i64, i64> = HashMap::new();
        {
            let mut stmt = self.conn.prepare("SELECT id, date_fetch FROM chapters WHERE manga_id = ?1 AND date_fetch > 0")?;
            let rows = stmt.query_map(params![old_manga_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
            for r in rows {
                let (cid, df) = r?;
                old_fetch_dates.insert(cid, df);
            }
        }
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
            for (old, result) in progress_plan(&old_chapters, new_chapters) {
                let ProgressMatch::Matched(i) = result else { continue };
                let Some(next) = synced.get(&new_chapters[i].url).filter(|c| !c.read) else { continue };
                if old.read {
                    self.set_chapter_read(next.id, true)?;
                } else if old.last_page_read > next.last_page_read {
                    self.update_chapter_progress(next.id, saved.id, old.last_page_read, 0, false, now_ms, false)?;
                }
                if old.position_ms > next.position_ms {
                    self.set_episode_position(next.id, old.position_ms, old.duration_ms)?;
                }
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
        }

        if delete_old {
            self.set_in_library(old_manga_id, false, 0)?;
        }

        let migrated = self.get_manga_by_id(saved.id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(migrated)
    }

    pub fn sync_chapters(&self, manga_id: i64, chapters: &[ChapterItem], now_ms: i64) -> rusqlite::Result<usize> {
        // One save for the whole list: row-by-row saves cost a storage flush each on the phone.
        let tx = if self.conn.is_autocommit() { Some(self.conn.unchecked_transaction()?) } else { None };
        let inserted = self.sync_chapters_inner(manga_id, chapters, now_ms)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(inserted)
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

    pub fn refresh_chapters(&self, manga_id: i64, chapters: &[ChapterItem], now_ms: i64) -> rusqlite::Result<usize> {
        if chapters.is_empty() {
            return Ok(0);
        }
        let tx = if self.conn.is_autocommit() { Some(self.conn.unchecked_transaction()?) } else { None };
        let prev_last_updated: i64 = self
            .conn
            .query_row("SELECT last_updated FROM manga WHERE id = ?1", params![manga_id], |r| r.get(0))
            .unwrap_or(0);
        let before = self.list_chapters(manga_id)?;
        // First fetch for a title on this device (whether browsed outside the library, added via
        // long-press, restored from backup, or synced via DIY Sync with only watched chapters)
        // populates its back-catalog silently (`date_fetch = 0`) instead of flooding Updates.
        let initial_fetch = prev_last_updated == 0;
        let mut old_fetch_dates: HashMap<i64, i64> = HashMap::new();
        if !before.is_empty() {
            let mut stmt = self.conn.prepare_cached("SELECT id, date_fetch FROM chapters WHERE manga_id = ?1 AND date_fetch > 0")?;
            let rows = stmt.query_map(params![manga_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
            for r in rows {
                let (cid, df) = r?;
                old_fetch_dates.insert(cid, df);
            }
        }
        let fresh_plain: HashSet<&str> = chapters.iter().map(|c| plain_chapter_url(&c.url)).collect();
        let known_plain: HashSet<&str> = before.iter().map(|c| plain_chapter_url(&c.url)).collect();
        let stale: Vec<&ChapterItem> = before.iter().filter(|c| !fresh_plain.contains(plain_chapter_url(&c.url))).collect();
        let (_, inserted_updates) = self.sync_chapters_with_policy(manga_id, chapters, now_ms, initial_fetch, prev_last_updated)?;
        let mut replaced_updates: HashSet<i64> = HashSet::new();
        let mut replaced_any: HashSet<i64> = HashSet::new();
        if !stale.is_empty() {
            let now = self.list_chapters(manga_id)?;
            let mut new_fetch_dates: HashMap<i64, i64> = HashMap::new();
            {
                let mut stmt = self.conn.prepare_cached("SELECT id, date_fetch FROM chapters WHERE manga_id = ?1 AND date_fetch > 0")?;
                let rows = stmt.query_map(params![manga_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
                for r in rows {
                    let (cid, df) = r?;
                    new_fetch_dates.insert(cid, df);
                }
            }
            let fresh: Vec<&ChapterItem> = now.iter().filter(|c| fresh_plain.contains(plain_chapter_url(&c.url))).collect();
            for old in stale {
                let numbered = old.chapter_number >= 0.0;
                let target = if numbered {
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
                        if is_fresh_replacement {
                            if new_fetch_dates.contains_key(&new.id) {
                                replaced_updates.insert(new.id);
                            }
                            self.conn.execute(
                                "UPDATE chapters SET read = MAX(read, ?2),
                                     last_page_read = CASE WHEN last_page_read = 0 THEN ?3 ELSE last_page_read END,
                                     total_pages = CASE WHEN total_pages = 0 THEN ?4 ELSE total_pages END,
                                     position_ms = CASE WHEN position_ms = 0 THEN ?5 ELSE position_ms END,
                                     duration_ms = CASE WHEN duration_ms = 0 THEN ?6 ELSE duration_ms END,
                                     downloaded_path = CASE WHEN downloaded_path = '' THEN ?7 ELSE downloaded_path END,
                                     date_fetch = ?8
                                 WHERE id = ?1",
                                params![
                                    new.id,
                                    old.read as i32,
                                    old.last_page_read,
                                    old.total_pages,
                                    old.position_ms,
                                    old.duration_ms,
                                    old.downloaded_path,
                                    old_df
                                ],
                            )?;
                        } else {
                            self.conn.execute(
                                "UPDATE chapters SET read = MAX(read, ?2),
                                     last_page_read = CASE WHEN last_page_read = 0 THEN ?3 ELSE last_page_read END,
                                     total_pages = CASE WHEN total_pages = 0 THEN ?4 ELSE total_pages END,
                                     position_ms = CASE WHEN position_ms = 0 THEN ?5 ELSE position_ms END,
                                     duration_ms = CASE WHEN duration_ms = 0 THEN ?6 ELSE duration_ms END,
                                     downloaded_path = CASE WHEN downloaded_path = '' THEN ?7 ELSE downloaded_path END,
                                     date_fetch = MAX(date_fetch, ?8)
                                 WHERE id = ?1",
                                params![
                                    new.id,
                                    old.read as i32,
                                    old.last_page_read,
                                    old.total_pages,
                                    old.position_ms,
                                    old.duration_ms,
                                    old.downloaded_path,
                                    old_df
                                ],
                            )?;
                        }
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
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(if initial_fetch { 0 } else { inserted_updates.saturating_sub(replaced_updates.len()) })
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
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, manga_id, url, name, scanlator, chapter_number, date_upload, read, last_page_read, total_pages, downloaded_path,
                    position_ms, duration_ms
             FROM chapters WHERE manga_id = ?1 ORDER BY source_order ASC",
        )?;
        let rows = stmt.query_map(params![manga_id], |r| {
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
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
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
        let tx = if self.conn.is_autocommit() { Some(self.conn.unchecked_transaction()?) } else { None };
        {
            let mut stmt = self.conn.prepare_cached(if read {
                "UPDATE chapters SET read = 1 WHERE id = ?1"
            } else {
                "UPDATE chapters SET read = 0, last_page_read = 0 WHERE id = ?1"
            })?;
            for id in ids {
                stmt.execute(params![id])?;
            }
        }
        match tx {
            Some(tx) => tx.commit()?,
            None => {}
        }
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
        set_tracks_on(&self.conn, manga_id, links)?;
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

    /// No manga, no repos and no settings saved: a first start.
    pub fn is_fresh(&self) -> bool {
        let count = |sql: &str| self.conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(1);
        count("SELECT COUNT(*) FROM manga") == 0 && count("SELECT COUNT(*) FROM repos") == 0 && count("SELECT COUNT(*) FROM settings") == 0
    }

    pub fn load_settings(&self) -> AppSettings {
        let mut s = AppSettings::default();
        // A database that never saved a look is new (Modern, with the guide) or old (Classic).
        if self.get_setting("look").is_none() && self.is_fresh() {
            s.look = Look::Modern;
            s.setup_done = false;
            s.setup_langs_seeded = false;
        }
        let (mut old_anime4k, mut saw_upscaler) = (false, false);
        if let Ok(mut stmt) = self.conn.prepare("SELECT key, value FROM settings") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                for row in rows.flatten() {
                    match row.0.as_str() {
                        "look" => s.look = Look::from_str(&row.1),
                        "app_language" if crate::i18n::LANGUAGES.iter().any(|(code, _)| *code == row.1) => s.app_language = row.1,
                        "theme_mode" => s.theme_mode = ThemeMode::from_str(&row.1),
                        "frosted_glass" => s.frosted_glass = row.1 == "1",
                        "glass_chosen" => s.glass_chosen = row.1 == "1",
                        "big_screen" => s.big_screen = row.1 == "1",
                        "big_screen_chosen" => s.big_screen_chosen = row.1 == "1",
                        "reduce_motion" => s.reduce_motion = row.1 == "1",
                        "reduce_chosen" => s.reduce_chosen = row.1 == "1",
                        "setup_done" => s.setup_done = row.1 == "1",
                        "setup_page" => s.setup_page = row.1.parse().unwrap_or(0),
                        "setup_langs_seeded" => s.setup_langs_seeded = row.1 == "1",
                        "new_look_note_seen" => s.new_look_note_seen = row.1 == "1",
                        "default_reader_mode" => s.default_reader_mode = ReaderMode::from_str(&row.1),
                        "show_nsfw_sources" => s.show_nsfw_sources = row.1 == "1",
                        "all_ages_pkgs" => s.all_ages_pkgs = row.1.split(',').filter(|p| !p.is_empty()).map(str::to_string).collect(),
                        "source_langs" => {
                            s.source_langs = row.1.split(',').map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
                        }
                        "source_langs_before_all" => {
                            s.source_langs_before_all = row.1.split(',').map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
                        }
                        "local_dir" => s.local_dir = row.1,
                        "library_columns" => {
                            if let Ok(n) = row.1.parse::<u32>() {
                                s.library_columns = n.clamp(2, 5);
                            }
                        }
                        "library_sort" => s.library_sort = LibrarySort::from_str(&row.1),
                        "library_sort_asc" => s.library_sort_asc = row.1 == "1",
                        "library_display" => s.library_display = LibraryDisplay::from_str(&row.1),
                        "show_unread_badges" => s.show_unread_badges = row.1 == "1",
                        "ui_scale" => s.ui_scale = row.1.parse().unwrap_or(0.0),
                        "show_category_tabs" => s.show_category_tabs = row.1 == "1",
                        "incognito_mode" => s.incognito_mode = row.1 == "1",
                        "tracking_after_reading" => s.tracking_after_reading = row.1 == "1",
                        "tracking_after_mark_read" => s.tracking_after_mark_read = row.1 == "1",
                        "tracking_backup_sign_ins" => s.tracking_backup_sign_ins = row.1 == "1",
                        "downloaded_only" => s.downloaded_only = row.1 == "1",
                        "keep_screen_on" => s.keep_screen_on = row.1 == "1",
                        "auto_dual_page" => s.auto_dual_page = row.1 == "1",
                        "auto_webtoon" => s.auto_webtoon = row.1 == "1",
                        "dedup_chapters" => s.dedup_chapters = row.1 == "1",
                        "media_kind" => s.media_kind = MediaKind::from_i32(row.1.parse().unwrap_or(0)),
                        "update_skip_completed" => s.update_skip_completed = row.1 == "1",
                        "update_skip_not_started" => s.update_skip_not_started = row.1 == "1",
                        "update_skip_unread" => s.update_skip_unread = row.1 == "1",
                        "auto_update_hours" => s.auto_update_hours = row.1.parse().unwrap_or(0),
                        "auto_update_wifi_only" => s.auto_update_wifi_only = row.1 == "1",
                        "auto_update_charging" => s.auto_update_charging = row.1 == "1",
                        "secure_dns_mode" => s.secure_dns_mode = row.1.parse::<u8>().map_or(1, |v| v.min(2)),
                        "secure_dns_provider" => s.secure_dns_provider = row.1.parse::<u8>().map_or(0, |v| v.min(2)),
                        "last_auto_update" => s.last_auto_update = row.1.parse().unwrap_or(0),
                        "last_checked_manga" => s.last_checked_manga = row.1.parse().unwrap_or(0),
                        "last_checked_anime" => s.last_checked_anime = row.1.parse().unwrap_or(0),
                        "auto_backup_hours" => s.auto_backup_hours = row.1.parse().unwrap_or(0),
                        "auto_backup_keep" => s.auto_backup_keep = row.1.parse().unwrap_or(5),
                        "auto_backup_folder" => s.auto_backup_folder = row.1.clone(),
                        "last_auto_backup" => s.last_auto_backup = row.1.parse().unwrap_or(0),
                        "player_quality" => s.player_quality = row.1.clone(),
                        "player_skip_s" => s.player_skip_s = row.1.parse().unwrap_or(10).clamp(1, 120),
                        "player_watched_pct" => s.player_watched_pct = row.1.parse().unwrap_or(90).clamp(50, 100),
                        "player_subs_on" => s.player_subs_on = row.1 == "1",
                        "player_rtx_hdr" => s.player_rtx_hdr = row.1 == "1",
                        "player_smooth" => {
                            // "1" is the old on/off switch.
                            s.player_smooth = match row.1.as_str() {
                                "1" | "2" => 2,
                                n @ ("3" | "4" | "5") => n.parse().unwrap_or(2),
                                _ => 0,
                            }
                        }
                        "player_smooth_method" => s.player_smooth_method = crate::model::SmoothMethod::from_key(&row.1),
                        "player_gives_way" => s.player_gives_way = crate::model::GiveWay::from_key(&row.1),
                        "player_upscaler" => {
                            s.player_upscaler = row.1.clone();
                            saw_upscaler = true;
                        }
                        // Before there was a choice, Anime4K was an on/off switch.
                        "player_anime4k" => old_anime4k = row.1 == "1",
                        "npu_upscale" => s.npu_upscale = row.1 == "1",
                        "npu_model_realesrgan" => s.npu_model_realesrgan = row.1 == "1",
                        "sharpen_rtx" => s.sharpen_rtx = row.1 == "1",
                        "sharpen_apple" => s.sharpen_apple = row.1 == "1",
                        "download_sharpen" => s.download_sharpen = row.1 == "1",
                        "translate_language" => s.translate_language = row.1.clone(),
                        "translate_from" => {
                            s.translate_from = row
                                .1
                                .split(',')
                                .filter_map(|p| p.split_once(':'))
                                .filter_map(|(id, c)| Some((id.parse::<i64>().ok()?, c.to_string())))
                                .filter(|(_, c)| matches!(c.as_str(), "ja" | "ko" | "zh" | "latin"))
                                .collect()
                        }
                        "translate_sources" => s.translate_sources = row.1.clone(),
                        "torrentio_store_gb" => s.torrentio_store_gb = row.1.parse().unwrap_or(0),
                        "torrentio_up_kbps" => s.torrentio_up_kbps = row.1.parse().unwrap_or(500),
                        "torrentio_mobile_data" => s.torrentio_mobile_data = row.1 == "1",
                        "torrentio_link" => s.torrentio_link = row.1.clone(),
                        "addon_source" => s.addon_source = row.1.clone(),
                        "addon_keys" => s.addon_keys = row.1.clone(),
                        "torrentio_notice_seen" => s.torrentio_notice_seen = row.1 == "1",
                        "torrentio_show_langs" => s.torrentio_show_langs = row.1.clone(),
                        "torrentio_sound_lang" => s.torrentio_sound_lang = row.1.clone(),
                        "torrentio_sub_lang" => s.torrentio_sub_lang = row.1.clone(),
                        "translate_kind" => s.translate_kind = row.1.clone(),
                        "translate_address" => s.translate_address = row.1.clone(),
                        "translate_model" => s.translate_model = row.1.clone(),
                        "translate_checked" => s.translate_checked = row.1 == "1",
                        "translate_pages" => s.translate_pages = row.1.parse().unwrap_or(4).clamp(1, 16),
                        "translate_pictures" => s.translate_pictures = row.1 == "1",
                        "translate_effort" => s.translate_effort = row.1.clone(),
                        "show_translated" => s.show_translated = row.1 == "1",
                        "reader_hint_seen" => s.reader_hint_seen = row.1 == "1",
                        "select_tip_seen" => s.select_tip_seen = row.1 == "1",
                        "recent_sources" => s.recent_sources = row.1.split(',').filter_map(|v| v.trim().parse().ok()).collect(),
                        "pinned_sources" => s.pinned_sources = row.1.split(',').filter_map(|v| v.trim().parse().ok()).collect(),
                        "migrate_sources" => s.migrate_sources = row.1.split(',').filter_map(|v| v.trim().parse().ok()).collect(),
                        "migrate_anime_sources" => s.migrate_anime_sources = row.1.split(',').filter_map(|v| v.trim().parse().ok()).collect(),
                        "app_update_prerelease" => s.app_update_prerelease = row.1 == "1",
                        "app_update_last_check" => s.app_update_last_check = row.1.parse().unwrap_or(0),
                        "sync_url" => s.sync_url = row.1.clone(),
                        "sync_auto" => s.sync_auto = row.1 != "0",
                        "sync_include_private" => s.sync_include_private = row.1 == "1",
                        "sync_last_ok_ms" => s.sync_last_ok_ms = row.1.parse().unwrap_or(0),
                        "sync_last_err" => s.sync_last_err = row.1.clone(),
                        _ => {}
                    }
                }
            }
        }
        self.set_sync_active(!s.sync_url.trim().is_empty());
        if old_anime4k && !saw_upscaler {
            s.player_upscaler = "anime4k".into();
        }
        // Glass is part of Modern's look: on until the user sets the switch themselves.
        if !s.glass_chosen {
            s.frosted_glass = true;
        }
        s
    }

    pub fn save_settings(&self, s: &AppSettings) -> rusqlite::Result<()> {
        // One transaction: each row on its own was a commit (and a flush to storage) of its own,
        // about eighty of them, on the drawing thread.
        let tx = if self.conn.is_autocommit() { Some(self.conn.unchecked_transaction()?) } else { None };
        for (k, v) in [
            ("look", s.look.as_str().to_string()),
            ("app_language", s.app_language.clone()),
            ("theme_mode", s.theme_mode.as_str().to_string()),
            ("frosted_glass", if s.frosted_glass { "1" } else { "0" }.to_string()),
            ("glass_chosen", if s.glass_chosen { "1" } else { "0" }.to_string()),
            ("big_screen", if s.big_screen { "1" } else { "0" }.to_string()),
            ("big_screen_chosen", if s.big_screen_chosen { "1" } else { "0" }.to_string()),
            ("reduce_motion", if s.reduce_motion { "1" } else { "0" }.to_string()),
            ("reduce_chosen", if s.reduce_chosen { "1" } else { "0" }.to_string()),
            ("setup_done", if s.setup_done { "1" } else { "0" }.to_string()),
            ("setup_page", s.setup_page.to_string()),
            ("setup_langs_seeded", if s.setup_langs_seeded { "1" } else { "0" }.to_string()),
            ("new_look_note_seen", if s.new_look_note_seen { "1" } else { "0" }.to_string()),
            ("default_reader_mode", s.default_reader_mode.as_str().to_string()),
            ("show_nsfw_sources", if s.show_nsfw_sources { "1" } else { "0" }.to_string()),
            ("source_langs", s.source_langs.join(",")),
            ("source_langs_before_all", s.source_langs_before_all.join(",")),
            ("local_dir", s.local_dir.clone()),
            ("library_columns", s.library_columns.to_string()),
            ("library_sort", s.library_sort.as_str().to_string()),
            ("library_sort_asc", if s.library_sort_asc { "1" } else { "0" }.to_string()),
            ("library_display", s.library_display.as_str().to_string()),
            ("show_unread_badges", if s.show_unread_badges { "1" } else { "0" }.to_string()),
            ("ui_scale", s.ui_scale.to_string()),
            ("all_ages_pkgs", s.all_ages_pkgs.join(",")),
            ("show_category_tabs", if s.show_category_tabs { "1" } else { "0" }.to_string()),
            ("incognito_mode", if s.incognito_mode { "1" } else { "0" }.to_string()),
            ("tracking_after_reading", if s.tracking_after_reading { "1" } else { "0" }.to_string()),
            ("tracking_after_mark_read", if s.tracking_after_mark_read { "1" } else { "0" }.to_string()),
            ("tracking_backup_sign_ins", if s.tracking_backup_sign_ins { "1" } else { "0" }.to_string()),
            ("downloaded_only", if s.downloaded_only { "1" } else { "0" }.to_string()),
            ("keep_screen_on", if s.keep_screen_on { "1" } else { "0" }.to_string()),
            ("auto_dual_page", if s.auto_dual_page { "1" } else { "0" }.to_string()),
            ("auto_webtoon", if s.auto_webtoon { "1" } else { "0" }.to_string()),
            ("dedup_chapters", if s.dedup_chapters { "1" } else { "0" }.to_string()),
            ("media_kind", s.media_kind.as_i32().to_string()),
            ("update_skip_completed", if s.update_skip_completed { "1" } else { "0" }.to_string()),
            ("update_skip_not_started", if s.update_skip_not_started { "1" } else { "0" }.to_string()),
            ("update_skip_unread", if s.update_skip_unread { "1" } else { "0" }.to_string()),
            ("auto_update_hours", s.auto_update_hours.to_string()),
            ("auto_update_wifi_only", if s.auto_update_wifi_only { "1" } else { "0" }.to_string()),
            ("auto_update_charging", if s.auto_update_charging { "1" } else { "0" }.to_string()),
            ("secure_dns_mode", s.secure_dns_mode.to_string()),
            ("secure_dns_provider", s.secure_dns_provider.to_string()),
            ("last_auto_update", s.last_auto_update.to_string()),
            ("last_checked_manga", s.last_checked_manga.to_string()),
            ("last_checked_anime", s.last_checked_anime.to_string()),
            ("auto_backup_hours", s.auto_backup_hours.to_string()),
            ("auto_backup_keep", s.auto_backup_keep.to_string()),
            ("auto_backup_folder", s.auto_backup_folder.clone()),
            ("last_auto_backup", s.last_auto_backup.to_string()),
            ("player_quality", s.player_quality.clone()),
            ("player_skip_s", s.player_skip_s.to_string()),
            ("player_watched_pct", s.player_watched_pct.to_string()),
            ("player_subs_on", if s.player_subs_on { "1" } else { "0" }.to_string()),
            ("player_upscaler", s.player_upscaler.clone()),
            ("player_smooth", s.player_smooth.to_string()),
            ("player_smooth_method", s.player_smooth_method.key().to_string()),
            ("player_gives_way", s.player_gives_way.key().to_string()),
            ("player_rtx_hdr", if s.player_rtx_hdr { "1" } else { "0" }.to_string()),
            ("npu_upscale", if s.npu_upscale { "1" } else { "0" }.to_string()),
            ("npu_model_realesrgan", if s.npu_model_realesrgan { "1" } else { "0" }.to_string()),
            ("sharpen_rtx", if s.sharpen_rtx { "1" } else { "0" }.to_string()),
            ("sharpen_apple", if s.sharpen_apple { "1" } else { "0" }.to_string()),
            ("download_sharpen", if s.download_sharpen { "1" } else { "0" }.to_string()),
            ("translate_language", s.translate_language.clone()),
            ("translate_from", s.translate_from.iter().map(|(id, c)| format!("{id}:{c}")).collect::<Vec<_>>().join(",")),
            ("translate_sources", s.translate_sources.clone()),
            ("torrentio_store_gb", s.torrentio_store_gb.to_string()),
            ("torrentio_up_kbps", s.torrentio_up_kbps.to_string()),
            ("torrentio_mobile_data", if s.torrentio_mobile_data { "1" } else { "0" }.to_string()),
            ("torrentio_link", s.torrentio_link.clone()),
            ("addon_source", s.addon_source.clone()),
            ("addon_keys", s.addon_keys.clone()),
            ("torrentio_notice_seen", if s.torrentio_notice_seen { "1" } else { "0" }.to_string()),
            ("torrentio_show_langs", s.torrentio_show_langs.clone()),
            ("torrentio_sound_lang", s.torrentio_sound_lang.clone()),
            ("torrentio_sub_lang", s.torrentio_sub_lang.clone()),
            ("translate_kind", s.translate_kind.clone()),
            ("translate_address", s.translate_address.clone()),
            ("translate_model", s.translate_model.clone()),
            ("translate_checked", if s.translate_checked { "1" } else { "0" }.to_string()),
            ("translate_pages", s.translate_pages.to_string()),
            ("translate_pictures", if s.translate_pictures { "1" } else { "0" }.to_string()),
            ("translate_effort", s.translate_effort.clone()),
            ("show_translated", if s.show_translated { "1" } else { "0" }.to_string()),
            ("reader_hint_seen", if s.reader_hint_seen { "1" } else { "0" }.to_string()),
            ("select_tip_seen", if s.select_tip_seen { "1" } else { "0" }.to_string()),
            ("recent_sources", s.recent_sources.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")),
            ("pinned_sources", s.pinned_sources.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")),
            ("migrate_sources", s.migrate_sources.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")),
            ("migrate_anime_sources", s.migrate_anime_sources.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")),
            ("app_update_prerelease", if s.app_update_prerelease { "1" } else { "0" }.to_string()),
            ("app_update_last_check", s.app_update_last_check.to_string()),
            ("sync_url", s.sync_url.clone()),
            ("sync_auto", if s.sync_auto { "1" } else { "0" }.to_string()),
            ("sync_include_private", if s.sync_include_private { "1" } else { "0" }.to_string()),
            ("sync_last_ok_ms", s.sync_last_ok_ms.to_string()),
            ("sync_last_err", s.sync_last_err.clone()),
        ] {
            self.conn.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                params![k, v],
            )?;
        }
        self.set_sync_active(!s.sync_url.trim().is_empty());
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(())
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
    })
}

/// A chapter address without the details an extension carries at its end ("#holo_memo=…", added by converted
/// extensions and by the Android host): the part that names the chapter.
pub fn plain_chapter_url(url: &str) -> &str {
    url.rfind("#holo_memo=").map_or(url, |i| &url[..i])
}

#[cfg(test)]
mod tests {
    fn memo_title(db: &MangaDb) -> i64 {
        db.upsert_manga(&MangaItem { source_id: 9, url: "/title/a/".into(), title: "A".into(), in_library: true, ..Default::default() }).unwrap().id
    }

    fn chapter(url: &str, n: f32) -> ChapterItem {
        ChapterItem { url: url.into(), name: format!("Chapter {n}"), chapter_number: n, ..Default::default() }
    }

    /// An extension that starts keeping details on its chapters (or changes them) gives the same chapters new
    /// addresses: they are the saved chapters, with their read marks, not new ones.
    #[test]
    fn a_chapter_whose_carried_details_change_is_the_same_chapter() {
        let db = MangaDb::open_in_memory().unwrap();
        let id = memo_title(&db);
        assert_eq!(db.sync_chapters(id, &[chapter("chapter-2", 2.0), chapter("chapter-1", 1.0)], 1).unwrap(), 2);
        let first = db.list_chapters(id).unwrap().into_iter().find(|c| c.url == "chapter-1").unwrap();
        db.set_chapter_read(first.id, true).unwrap();

        let with_memo = [chapter("chapter-2#holo_memo=eyJhIjoxfQ", 2.0), chapter("chapter-1#holo_memo=eyJhIjoxfQ", 1.0)];
        assert_eq!(db.sync_chapters(id, &with_memo, 2).unwrap(), 0, "no new chapters");
        let again = [chapter("chapter-2#holo_memo=eyJhIjoyfQ", 2.0), chapter("chapter-1#holo_memo=eyJhIjoyfQ", 1.0), chapter("chapter-3", 3.0)];
        assert_eq!(db.sync_chapters(id, &again, 3).unwrap(), 1, "only the really new chapter");

        let list = db.list_chapters(id).unwrap();
        assert_eq!(list.len(), 3);
        let one = list.iter().find(|c| c.id == first.id).unwrap();
        assert_eq!(one.url, "chapter-1#holo_memo=eyJhIjoyfQ", "the newest address is kept, for the extension");
        assert!(one.read, "the read mark stays");
    }

    /// Every "seen once" or "chosen" flag must survive a restart, or its note comes back every launch.
    #[test]
    fn every_seen_once_flag_is_saved_and_loaded() {
        let db = MangaDb::open_in_memory().unwrap();
        let mut s = crate::model::AppSettings::default();
        s.new_look_note_seen = true;
        s.reader_hint_seen = true;
        s.select_tip_seen = true;
        s.torrentio_notice_seen = true;
        s.glass_chosen = true;
        s.big_screen_chosen = true;
        s.reduce_chosen = true;
        s.setup_done = true;
        s.setup_langs_seeded = true;
        db.save_settings(&s).unwrap();
        let l = db.load_settings();
        assert!(l.new_look_note_seen && l.reader_hint_seen && l.select_tip_seen && l.torrentio_notice_seen, "a note comes back");
        assert!(l.glass_chosen && l.big_screen_chosen && l.reduce_chosen && l.setup_done && l.setup_langs_seeded);
        // The other way round: switched off stays off.
        let mut off = crate::model::AppSettings::default();
        off.reader_hint_seen = false;
        off.setup_done = false;
        db.save_settings(&off).unwrap();
        let l = db.load_settings();
        assert!(!l.reader_hint_seen && !l.setup_done);
    }

    use super::*;

    #[test]
    fn library_chapters_history_and_settings_round_trip() {
        let db = MangaDb::open_in_memory().unwrap();
        let m = db
            .upsert_manga(&MangaItem {
                source_id: 12345,
                url: "/manga/one-piece".into(),
                title: "One Piece".into(),
                author: "Eiichiro Oda".into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        assert!(m.id > 0);
        assert!(m.in_library);

        let chapters = vec![
            ChapterItem { url: "/ch/2".into(), name: "Ch 2".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: "/ch/1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() },
        ];
        assert_eq!(db.sync_chapters(m.id, &chapters, 1000).unwrap(), 2);
        let list = db.list_chapters(m.id).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Ch 2");

        db.update_chapter_progress(list[1].id, m.id, 14, 18, true, 2000, true).unwrap();
        let lib = db.list_library(None, "", 0).unwrap();
        assert_eq!(lib.len(), 1);
        assert_eq!(lib[0].unread_count, 1);

        let hist = db.list_history(10, 0).unwrap();
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].chapter_name, "Ch 1");
        assert_eq!(hist[0].last_page_read, 14);

        let mut st = AppSettings::default();
        st.default_reader_mode = ReaderMode::Webtoon;
        st.library_columns = 4;
        db.save_settings(&st).unwrap();
        let loaded = db.load_settings();
        assert_eq!(loaded.default_reader_mode, ReaderMode::Webtoon);
        assert_eq!(loaded.library_columns, 4);
    }

    #[test]
    fn private_manga_isolated_from_library_updates_and_history() {
        let db = MangaDb::open_in_memory().unwrap();
        let norm = db
            .upsert_manga(&MangaItem {
                source_id: 1,
                url: "/norm".into(),
                title: "Normal".into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        let priv_m = db
            .upsert_manga(&MangaItem {
                source_id: 2,
                url: "/secret".into(),
                title: "Secret".into(),
                in_library: true,
                is_private: true,
                ..Default::default()
            })
            .unwrap();
        db.sync_chapters(priv_m.id, &[ChapterItem { url: "/c1".into(), name: "Ch 1".into(), ..Default::default() }], 500).unwrap();
        let chs = db.list_chapters(priv_m.id).unwrap();
        db.update_chapter_progress(chs[0].id, priv_m.id, 5, 10, true, 900, true).unwrap();

        assert_eq!(db.list_library(None, "", 0).unwrap().len(), 1);
        assert_eq!(db.list_private_library("", 0).unwrap().len(), 1);
        assert_eq!(db.count_private_library(0), 1);
        assert!(db.list_updates(20, 0).unwrap().is_empty());
        assert!(db.list_history(20, 0).unwrap().is_empty());
        let saved_chs = db.list_chapters(priv_m.id).unwrap();
        assert!(saved_chs[0].read);
        assert_eq!(saved_chs[0].last_page_read, 5);

        // Moving normal manga to private wipes prior history
        db.sync_chapters(norm.id, &[ChapterItem { url: "/nc1".into(), name: "Ch 1".into(), ..Default::default() }], 600).unwrap();
        let nchs = db.list_chapters(norm.id).unwrap();
        db.update_chapter_progress(nchs[0].id, norm.id, 3, 10, false, 1000, true).unwrap();
        assert_eq!(db.list_history(20, 0).unwrap().len(), 1);
        db.set_manga_private(norm.id, true, true).unwrap();
        assert!(db.list_history(20, 0).unwrap().is_empty());
        assert_eq!(db.count_private_library(0), 2);

        // Moving one back to normal and clearing private leaves normal intact
        db.set_manga_private(norm.id, true, false).unwrap();
        assert_eq!(db.clear_private_library().unwrap(), 1);
        assert_eq!(db.count_private_library(0), 0);
        assert_eq!(db.list_library(None, "", 0).unwrap().len(), 1);
    }

    #[test]
    fn a_title_saved_without_its_kind_becomes_an_anime_when_the_source_says_so() {
        let db = MangaDb::open_in_memory().unwrap();
        let old = db.upsert_manga(&MangaItem { source_id: 92, url: "/a/1".into(), title: "Test Anime".into(), ..Default::default() }).unwrap();
        assert_eq!(old.kind, 0);
        let now = db.upsert_manga(&MangaItem { source_id: 92, url: "/a/1".into(), title: "Test Anime".into(), kind: 1, ..Default::default() }).unwrap();
        assert_eq!(now.kind, 1, "the source's word on the kind wins over an old row");
        let again = db.upsert_manga(&MangaItem { source_id: 92, url: "/a/1".into(), title: "Test Anime".into(), ..Default::default() }).unwrap();
        assert_eq!(again.kind, 1, "an item that does not say keeps what is known");
    }

    fn show_with_two_episodes(db: &MangaDb) -> (i64, Vec<ChapterItem>) {
        let m = db
            .upsert_manga(&MangaItem { source_id: 7, url: "/anime/1".into(), title: "Show".into(), in_library: true, kind: 1, ..Default::default() })
            .unwrap();
        let eps = |a: &str| {
            vec![
                ChapterItem { url: format!("/play/{a}/2"), name: "Episode 2".into(), chapter_number: 2.0, ..Default::default() },
                ChapterItem { url: format!("/play/{a}/1"), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() },
            ]
        };
        db.sync_chapters(m.id, &eps("old"), 1000).unwrap();
        (m.id, eps("new"))
    }

    #[test]
    fn when_the_site_renames_its_episodes_the_old_ones_go_and_their_progress_moves() {
        let db = MangaDb::open_in_memory().unwrap();
        let (mid, fresh) = show_with_two_episodes(&db);
        let old = db.list_chapters(mid).unwrap();
        let ep1 = old.iter().find(|c| c.name == "Episode 1").unwrap().id;
        db.update_chapter_progress(ep1, mid, 0, 0, true, 5000, true).unwrap();
        db.set_episode_position(ep1, 45_000, 1_420_000).unwrap();

        assert_eq!(db.refresh_chapters(mid, &fresh, 2000).unwrap(), 0, "nothing new to the person");
        let list = db.list_chapters(mid).unwrap();
        assert_eq!(list.len(), 2, "no doubles: {:?}", list.iter().map(|c| &c.url).collect::<Vec<_>>());
        assert!(list.iter().all(|c| c.url.starts_with("/play/new/")));
        let new1 = list.iter().find(|c| c.name == "Episode 1").unwrap();
        assert!(new1.read);
        assert_eq!((new1.position_ms, new1.duration_ms), (45_000, 1_420_000));
        let h = db.list_history(10, 1).unwrap();
        assert_eq!(h.iter().map(|e| e.chapter_id).collect::<Vec<_>>(), vec![new1.id], "history follows the episode");
    }

    #[test]
    fn episodes_the_site_dropped_go_unless_downloaded_and_an_empty_answer_changes_nothing() {
        let db = MangaDb::open_in_memory().unwrap();
        let (mid, _) = show_with_two_episodes(&db);
        let old = db.list_chapters(mid).unwrap();
        let ep2 = old.iter().find(|c| c.name == "Episode 2").unwrap().id;
        db.set_chapter_downloaded(ep2, "/downloads/ep2").unwrap();

        assert_eq!(db.refresh_chapters(mid, &[], 2000).unwrap(), 0);
        assert_eq!(db.list_chapters(mid).unwrap().len(), 2, "an empty answer is a failed fetch, not an empty show");

        let only3 = [ChapterItem { url: "/play/x/3".into(), name: "Episode 3".into(), chapter_number: 3.0, ..Default::default() }];
        assert_eq!(db.refresh_chapters(mid, &only3, 3000).unwrap(), 1);
        let names: Vec<String> = db.list_chapters(mid).unwrap().into_iter().map(|c| c.name).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&"Episode 3".to_string()) && names.contains(&"Episode 2".to_string()), "the download stays: {names:?}");
    }

    #[test]
    fn the_tracking_tables_are_made_with_the_database() {
        let db = MangaDb::open_in_memory().unwrap();
        assert_eq!(holo_track::store::waiting(db.conn()).unwrap(), 0);
        assert!(holo_track::store::log_rows(db.conn(), 10).unwrap().is_empty());
        assert!(db.list_tracks(1).unwrap().is_empty());
    }

    #[test]
    fn migration_keeps_skipped_chapters_unread_and_copies_partial_progress() {
        let db = MangaDb::open_in_memory().unwrap();
        let old = linked_title(&db);
        let chapters = |prefix: &str| (1..=3).map(|n| ChapterItem {
            name: format!("{prefix} {n}"), url: format!("/{prefix}/{n}"), chapter_number: n as f32, ..Default::default()
        }).collect::<Vec<_>>();
        db.sync_chapters(old.id, &chapters("Chapter"), 1).unwrap();
        for ch in db.list_chapters(old.id).unwrap() {
            if ch.chapter_number == 3.0 {
                db.set_chapter_read(ch.id, true).unwrap();
            } else if ch.chapter_number == 2.0 {
                db.update_chapter_progress(ch.id, old.id, 7, 12, false, 1, false).unwrap();
            }
        }
        let dest = MangaItem { source_id: 6, url: "/new".into(), title: old.title, ..Default::default() };
        let saved = db.migrate_manga(old.id, &dest, &chapters("Part"), true, true, false, 2).unwrap();
        let rows = db.list_chapters(saved.id).unwrap();
        assert_eq!(rows.len(), 3);
        for ch in rows {
            assert_eq!(ch.read, ch.chapter_number == 3.0);
            assert_eq!(ch.last_page_read, if ch.chapter_number == 2.0 { 7 } else { 0 });
        }
    }

    fn linked_title(db: &MangaDb) -> MangaItem {
        let old = db.upsert_manga(&MangaItem { source_id: 5, url: "/old".into(), title: "Frieren".into(), in_library: true, ..Default::default() }).unwrap();
        db.set_in_library(old.id, true, 0).unwrap();
        for (tracker, remote) in [(2, 1234), (1, 99)] {
            let l = crate::model::TrackLink { tracker_id: tracker, remote_id: remote, title: "Frieren".into(), last_chapter_read: 7.0, episode_offset: 12, ..Default::default() };
            holo_track::store::save_link(db.conn(), old.id, &l).unwrap();
        }
        old
    }

    fn moved(db: &MangaDb, old: &MangaItem, delete_old: bool) -> MangaItem {
        let new = MangaItem { source_id: 6, url: "/new".into(), title: "Frieren".into(), ..Default::default() };
        db.migrate_manga(old.id, &new, &[], true, true, delete_old, 1000).unwrap()
    }

    #[test]
    fn migration_copies_every_link_to_the_new_entry() {
        let db = MangaDb::open_in_memory().unwrap();
        let old = linked_title(&db);
        let new = moved(&db, &old, true);
        let links = db.list_tracks(new.id).unwrap();
        assert_eq!(links.len(), 2, "{links:?}");
        assert_eq!(links.iter().map(|l| (l.tracker_id, l.remote_id, l.episode_offset)).collect::<Vec<_>>(), vec![(2, 1234, 12), (1, 99, 12)]);
        assert!(!db.get_manga_by_id(old.id).unwrap().is_some_and(|m| m.in_library), "the old title is out of the library");
    }

    #[test]
    fn migration_copy_keeps_the_old_links_too() {
        let db = MangaDb::open_in_memory().unwrap();
        let old = linked_title(&db);
        let new = moved(&db, &old, false);
        assert_eq!(db.list_tracks(new.id).unwrap().len(), 2);
        assert_eq!(db.list_tracks(old.id).unwrap().len(), 2);
    }

    #[test]
    fn migration_keeps_a_link_the_new_entry_already_had_when_it_is_further_along() {
        let db = MangaDb::open_in_memory().unwrap();
        let old = linked_title(&db);
        let existing = db.upsert_manga(&MangaItem { source_id: 6, url: "/new".into(), title: "Frieren".into(), ..Default::default() }).unwrap();
        let l = crate::model::TrackLink { tracker_id: 2, remote_id: 1234, last_chapter_read: 30.0, ..Default::default() };
        holo_track::store::save_link(db.conn(), existing.id, &l).unwrap();
        let new = moved(&db, &old, true);
        assert_eq!(new.id, existing.id);
        let ani = db.list_tracks(new.id).unwrap().into_iter().find(|l| l.tracker_id == 2).unwrap();
        assert_eq!(ani.last_chapter_read, 30.0, "progress never goes down by a move");
    }

    #[test]
    fn migration_preserves_existing_updates_and_does_not_flood_with_old_chapters() {
        let db = MangaDb::open_in_memory().unwrap();
        // Other library manga with recent real updates.
        let other = db.upsert_manga(&MangaItem { source_id: 5, url: "/other".into(), title: "Other".into(), in_library: true, ..Default::default() }).unwrap();
        db.set_in_library(other.id, true, 0).unwrap();
        db.sync_chapters(other.id, &[ChapterItem { url: "/other/10".into(), name: "Ch. 10".into(), chapter_number: 10.0, ..Default::default() }], 5_000).unwrap();

        // Migrated manga: chapters 1..=199 fetched earlier (date_fetch = 0), chapter 200 fetched at 6_000.
        let old = db.upsert_manga(&MangaItem { source_id: 5, url: "/old-big".into(), title: "Big Manga".into(), in_library: true, ..Default::default() }).unwrap();
        db.set_in_library(old.id, true, 0).unwrap();
        let old_chs: Vec<ChapterItem> = (1..=200)
            .map(|n| ChapterItem { url: format!("/old/{n}"), name: format!("Ch. {n}"), chapter_number: n as f32, ..Default::default() })
            .collect();
        db.sync_chapters_with_fetch(old.id, &old_chs[..199], 1_000, 0).unwrap();
        db.sync_chapters(old.id, &old_chs, 6_000).unwrap();

        let dest = MangaItem { source_id: 6, url: "/new-big".into(), title: "Big Manga".into(), ..Default::default() };
        let new_chs: Vec<ChapterItem> = (1..=200)
            .map(|n| ChapterItem { url: format!("/new/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
            .collect();
        let migrated = db.migrate_manga(old.id, &dest, &new_chs, true, true, true, 9_999).unwrap();

        let updates = db.list_updates(120, 0).unwrap();
        assert!(updates.iter().any(|u| u.manga_id == other.id && u.chapter_url == "/other/10"), "existing updates stay visible: {updates:?}");
        assert!(
            updates.iter().any(|u| u.manga_id == migrated.id && u.chapter_url == "/new/200" && u.date_fetch_ms == 6_000),
            "genuine recent update on migrated manga keeps its original date_fetch: {updates:?}"
        );
        assert_eq!(updates.len(), 2, "old 199 chapters must not flood list_updates: {}", updates.len());
    }

    #[test]
    fn refresh_chapters_preserves_date_fetch_when_site_changes_chapter_urls() {
        let db = MangaDb::open_in_memory().unwrap();
        let other = db.upsert_manga(&MangaItem { source_id: 5, url: "/other".into(), title: "Other".into(), in_library: true, ..Default::default() }).unwrap();
        db.sync_chapters(other.id, &[ChapterItem { url: "/other/10".into(), name: "Ch. 10".into(), chapter_number: 10.0, ..Default::default() }], 5_000).unwrap();

        let big = db.upsert_manga(&MangaItem { source_id: 5, url: "/secret-class".into(), title: "Secret Class".into(), in_library: true, ..Default::default() }).unwrap();
        let old_chs: Vec<ChapterItem> = (1..=200)
            .rev()
            .map(|n| ChapterItem { url: format!("/old-slug/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
            .collect();
        // Chapters 1..=199 had date_fetch = 0 (back-catalog), chapter 200 was fetched at 6_000.
        db.sync_chapters_with_fetch(big.id, &old_chs[1..], 1_000, 0).unwrap();
        db.sync_chapters(big.id, &old_chs, 6_000).unwrap();
        for ch in db.list_chapters(big.id).unwrap() {
            db.set_chapter_read(ch.id, true).unwrap();
        }

        // Site re-addresses all 200 chapters and adds 1 genuinely new chapter 201.
        let new_chs: Vec<ChapterItem> = (1..=201)
            .rev()
            .map(|n| ChapterItem { url: format!("/new-slug/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
            .collect();
        let added = db.refresh_chapters(big.id, &new_chs, 9_999).unwrap();
        assert_eq!(added, 1, "only chapter 201 is genuinely new");

        let updates = db.list_updates(120, 0).unwrap();
        assert_eq!(updates.len(), 3, "re-addressed chapters must not flood Updates: {updates:?}");
        assert_eq!(updates[0].chapter_url, "/new-slug/201");
        assert_eq!(updates[0].date_fetch_ms, 9_999);
        assert!(!updates[0].read);
        assert_eq!(updates[1].chapter_url, "/new-slug/200");
        assert_eq!(updates[1].date_fetch_ms, 6_000);
        assert!(updates[1].read);
        assert_eq!(updates[2].chapter_url, "/other/10");
    }

    #[test]
    fn refresh_chapters_initial_backcatalog_does_not_flood_updates() {
        let db = MangaDb::open_in_memory().unwrap();
        // Browsing a title outside the library loads its back-catalog, then the user adds it.
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/fresh".into(), title: "Fresh".into(), in_library: false, ..Default::default() }).unwrap();
        let back: Vec<ChapterItem> = (1..=200)
            .rev()
            .map(|n| ChapterItem { url: format!("/fresh/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
            .collect();
        assert_eq!(db.refresh_chapters(m.id, &back, 5_000).unwrap(), 0, "browsed back-catalog is not a new update");
        db.set_in_library(m.id, true, 0).unwrap();
        assert!(db.list_updates(120, 0).unwrap().is_empty(), "adding a browsed title must not flood Updates");

        // Next refresh adds chapter 201: this genuine update appears in Updates.
        let next: Vec<ChapterItem> = (1..=201)
            .rev()
            .map(|n| ChapterItem { url: format!("/fresh/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
            .collect();
        assert_eq!(db.refresh_chapters(m.id, &next, 6_000).unwrap(), 1);
        let updates = db.list_updates(120, 0).unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].chapter_url, "/fresh/201");
        assert_eq!(updates[0].date_fetch_ms, 6_000);
    }

    #[test]
    fn refresh_chapters_plain_url_readdress_keeps_chapter_and_date_fetch() {
        let db = MangaDb::open_in_memory().unwrap();
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/memo".into(), title: "Memo".into(), in_library: true, ..Default::default() }).unwrap();
        let old = [ChapterItem { url: "/ch/1#holo_memo=old".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }];
        db.sync_chapters(m.id, &old, 4_000).unwrap();
        let id = db.list_chapters(m.id).unwrap()[0].id;
        db.set_chapter_read(id, true).unwrap();

        let fresh = [ChapterItem { url: "/ch/1#holo_memo=new".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }];
        assert_eq!(db.refresh_chapters(m.id, &fresh, 9_000).unwrap(), 0);
        let rows = db.list_chapters(m.id).unwrap();
        assert_eq!(rows.len(), 1, "in-place readdress must not delete the chapter");
        assert_eq!(rows[0].id, id);
        assert_eq!(rows[0].url, "/ch/1#holo_memo=new");
        assert!(rows[0].read);
        let updates = db.list_updates(120, 0).unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].date_fetch_ms, 4_000);
    }

    #[test]
    fn list_updates_limits_by_series_day_so_bulk_release_never_hides_older_history() {
        let db = MangaDb::open_in_memory().unwrap();
        let day = 86_400_000i64;
        let today = 1_796_328_000_000i64;

        let older = db.upsert_manga(&MangaItem { source_id: 5, url: "/older".into(), title: "Older".into(), in_library: true, ..Default::default() }).unwrap();
        db.sync_chapters(older.id, &[ChapterItem { url: "/older/1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }], today - day).unwrap();

        let single = db.upsert_manga(&MangaItem { source_id: 5, url: "/single".into(), title: "Single".into(), in_library: true, ..Default::default() }).unwrap();
        db.sync_chapters(single.id, &[ChapterItem { url: "/single/41".into(), name: "Ch 41.5".into(), chapter_number: 41.5, ..Default::default() }], today).unwrap();

        let bulk = db.upsert_manga(&MangaItem { source_id: 5, url: "/bulk".into(), title: "Secret Class".into(), in_library: true, ..Default::default() }).unwrap();
        let bulk_chs: Vec<ChapterItem> = (1..=250)
            .rev()
            .map(|n| ChapterItem { url: format!("/bulk/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
            .collect();
        db.sync_chapters(bulk.id, &bulk_chs, today - 1_000).unwrap();

        let updates = db.list_updates(120, 0).unwrap();
        assert_eq!(updates.len(), 252, "1 single + 250 bulk + 1 older");
        assert!(updates.iter().any(|u| u.manga_id == older.id), "older history stays visible despite 250-chapter bulk entry");
        assert!(updates.iter().any(|u| u.manga_id == single.id));
        assert_eq!(updates.iter().filter(|u| u.manga_id == bulk.id).count(), 250);
    }

    #[test]
    fn refresh_chapters_after_sync_does_not_mark_missing_unwatched_episodes_as_new() {
        let db = MangaDb::open_in_memory().unwrap();
        let now = 1_796_328_000_000i64;
        let year_ago = now - 400 * 86_400_000;
        let anime = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: "/anime/natsume-s7".into(),
                title: "Natsume's Book of Friends Season 7".into(),
                in_library: true,
                kind: 1,
                ..Default::default()
            })
            .unwrap();
        // Simulate DIY Sync restoring only the 9 watched/started episodes (leaving 5, 6, 11 absent
        // and `manga.last_updated = 0`).
        for n in [1, 2, 3, 4, 7, 8, 9, 10, 12] {
            db.conn
                .execute(
                    "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, read, source_order)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, 1, ?6)",
                    params![anime.id, format!("/ep/{n}"), format!("Episode {n}"), n as f64, year_ago, n],
                )
                .unwrap();
        }
        let all_twelve: Vec<ChapterItem> = (1..=12)
            .rev()
            .map(|n| ChapterItem {
                url: format!("/ep/{n}"),
                name: format!("Episode {n}"),
                chapter_number: n as f32,
                date_upload: year_ago,
                ..Default::default()
            })
            .collect();
        // First library update fills in Episodes 5, 6, 11 silently (not "3 new episodes Today").
        assert_eq!(db.refresh_chapters(anime.id, &all_twelve, now).unwrap(), 0);
        assert_eq!(db.list_chapters(anime.id).unwrap().len(), 12);
        assert!(db.list_updates(120, 1).unwrap().is_empty(), "synced unwatched episodes must not flood Updates");

        // A genuinely new Episode 13 released today still appears in Updates.
        let mut with_ep13 = all_twelve;
        with_ep13.insert(
            0,
            ChapterItem {
                url: "/ep/13".into(),
                name: "Episode 13".into(),
                chapter_number: 13.0,
                date_upload: now - 3_600_000,
                ..Default::default()
            },
        );
        assert_eq!(db.refresh_chapters(anime.id, &with_ep13, now + 60_000).unwrap(), 1);
        let updates = db.list_updates(120, 1).unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].chapter_name, "Episode 13");
    }

    #[test]
    fn refresh_chapters_ignores_historical_back_catalog_even_after_prior_check() {
        let db = MangaDb::open_in_memory().unwrap();
        let now = 1_796_328_000_000i64;
        let year_ago = now - 400 * 86_400_000;
        let anime = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: "/anime/old".into(),
                title: "Old Completed Anime".into(),
                in_library: true,
                kind: 1,
                ..Default::default()
            })
            .unwrap();
        // Prior check saw Episode 12 (setting last_updated = now - 1 day).
        let ep12 = [ChapterItem {
            url: "/old/12".into(),
            name: "Episode 12".into(),
            chapter_number: 12.0,
            date_upload: year_ago,
            ..Default::default()
        }];
        assert_eq!(db.refresh_chapters(anime.id, &ep12, now - 86_400_000).unwrap(), 0);

        // Next check brings back missing Episode 5 (uploaded over a year ago) plus a brand-new OVA today.
        let next = [
            ChapterItem { url: "/old/ova".into(), name: "OVA".into(), chapter_number: 13.0, date_upload: now - 1_000, ..Default::default() },
            ep12[0].clone(),
            ChapterItem { url: "/old/5".into(), name: "Episode 5".into(), chapter_number: 5.0, date_upload: year_ago, ..Default::default() },
        ];
        assert_eq!(db.refresh_chapters(anime.id, &next, now).unwrap(), 1);
        let updates = db.list_updates(120, 1).unwrap();
        assert_eq!(updates.len(), 1, "only the genuinely new OVA appears in Updates: {updates:?}");
        assert_eq!(updates[0].chapter_name, "OVA");
    }

    #[test]
    fn reopen_cleans_polluted_back_catalog_updates_and_preserves_fresh_db() {
        let fresh = MangaDb::open_in_memory().unwrap();
        assert!(fresh.is_fresh(), "cleanup migration must not break is_fresh() on empty DB");

        let path = std::env::temp_dir().join(format!("holo-backcatalog-clean-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let now = 1_796_328_000_000i64;
        let year_ago = now - 400 * 86_400_000;
        {
            let db = MangaDb::open(&path).unwrap();
            let anime = db
                .upsert_manga(&MangaItem {
                    source_id: 5,
                    url: "/anime/polluted".into(),
                    title: "Polluted".into(),
                    in_library: true,
                    kind: 1,
                    ..Default::default()
                })
                .unwrap();
            db.conn
                .execute(
                    "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, source_order)
                     VALUES (?1, '/p/5', 'Episode 5', 5.0, ?2, ?3, 1),
                            (?1, '/p/13', 'Episode 13', 13.0, ?4, ?3, 0)",
                    params![anime.id, year_ago, now, now - 3_600_000],
                )
                .unwrap();
            // Manga 1: bulk initial dump with date_upload = 0 (all 12 chapters share one date_fetch).
            let undated = db
                .upsert_manga(&MangaItem {
                    source_id: 5,
                    url: "/manga/undated".into(),
                    title: "Undated Dump".into(),
                    in_library: true,
                    kind: 0,
                    ..Default::default()
                })
                .unwrap();
            for n in 1..=12 {
                db.conn
                    .execute(
                        "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, source_order)
                         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
                        params![undated.id, format!("/u/{n}"), format!("Ch {n}"), n as f64, now, 12 - n],
                    )
                    .unwrap();
            }
            // Manga 2: partial backfill of 25 chapters (20 old + 5 recent) alongside 10 older read chapters.
            let partial = db
                .upsert_manga(&MangaItem {
                    source_id: 5,
                    url: "/manga/partial".into(),
                    title: "Secret Class Dump".into(),
                    in_library: true,
                    kind: 0,
                    ..Default::default()
                })
                .unwrap();
            for n in 1..=25 {
                let up = if n <= 20 { year_ago } else { now - 5 * 86_400_000 };
                db.conn
                    .execute(
                        "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, source_order)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![partial.id, format!("/sc/{n}"), format!("Ch {n}"), n as f64, up, now, 35 - n],
                    )
                    .unwrap();
            }
            for n in 26..=35 {
                db.conn
                    .execute(
                        "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, read, source_order)
                         VALUES (?1, ?2, ?3, ?4, ?5, 0, 1, ?6)",
                        params![partial.id, format!("/sc/{n}"), format!("Ch {n}"), n as f64, now - 86_400_000, 35 - n],
                    )
                    .unwrap();
            }
            // Manga 3: genuine single new chapter alongside older chapters.
            let fresh_manga = db
                .upsert_manga(&MangaItem {
                    source_id: 5,
                    url: "/manga/genuine".into(),
                    title: "Genuine Manga".into(),
                    in_library: true,
                    kind: 0,
                    ..Default::default()
                })
                .unwrap();
            db.conn
                .execute(
                    "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, source_order)
                     VALUES (?1, '/g/40', 'Ch 40', 40.0, ?2, 0, 1),
                            (?1, '/g/41.5', 'Ch 41.5', 41.5, ?3, ?4, 0)",
                    params![fresh_manga.id, year_ago, now - 3_600_000, now],
                )
                .unwrap();
            // Ensure migration hasn't run yet (DB had no chapters on first open).
            assert_eq!(db.list_updates(120, 1).unwrap().len(), 2);
            assert!(db.list_updates(120, 0).unwrap().len() >= 38);
        }
        // Re-opening cleans polluted anime & manga bulk dumps while keeping genuine updates.
        let db2 = MangaDb::open(&path).unwrap();
        let anime_updates = db2.list_updates(120, 1).unwrap();
        assert_eq!(anime_updates.len(), 1, "polluted anime row cleaned on reopen: {anime_updates:?}");
        assert_eq!(anime_updates[0].chapter_name, "Episode 13");
        let manga_updates = db2.list_updates(120, 0).unwrap();
        assert_eq!(manga_updates.len(), 1, "polluted manga dumps cleaned on reopen: {manga_updates:?}");
        assert_eq!(manga_updates[0].chapter_name, "Ch 41.5");
        let _ = std::fs::remove_file(&path);
    }
}

/// Replaces a title's tracking links with these (also used inside a restore's transaction).
pub(crate) fn set_tracks_on(conn: &Connection, manga_id: i64, links: &[crate::model::TrackLink]) -> rusqlite::Result<()> {
    holo_track::store::replace_links(conn, manga_id, links)
}


#[cfg(test)]
#[path = "db_lock_tests.rs"]
mod db_lock_tests;
