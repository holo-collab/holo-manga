//! SQLite persistence (`rusqlite`) for Library, Chapters, Categories, History, Updates, and Repos.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::model::{
    AppSettings, Category, ChapterItem, ExtensionRepo, HistoryEntry, MangaItem, ReaderMode,
    UpdateEntry,
};

pub struct MangaDb {
    conn: Connection,
}

impl MangaDb {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> rusqlite::Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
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
                category_id INTEGER NOT NULL DEFAULT 0,
                reader_mode TEXT,
                last_updated INTEGER NOT NULL DEFAULT 0,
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

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_manga_lib ON manga(in_library, category_id);
            CREATE INDEX IF NOT EXISTS idx_chapters_manga ON chapters(manga_id, source_order);
            CREATE INDEX IF NOT EXISTS idx_history_time ON history(last_read_ms DESC);
            ",
        )?;
        Ok(())
    }

    pub fn upsert_manga(&self, m: &MangaItem) -> rusqlite::Result<MangaItem> {
        self.conn.execute(
            "INSERT INTO manga (source_id, url, title, author, artist, description, genre, status, thumbnail_url, in_library, category_id, reader_mode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(source_id, url) DO UPDATE SET
               title = CASE WHEN excluded.title != '' THEN excluded.title ELSE manga.title END,
               author = CASE WHEN excluded.author != '' THEN excluded.author ELSE manga.author END,
               artist = CASE WHEN excluded.artist != '' THEN excluded.artist ELSE manga.artist END,
               description = CASE WHEN excluded.description != '' THEN excluded.description ELSE manga.description END,
               genre = CASE WHEN excluded.genre != '' THEN excluded.genre ELSE manga.genre END,
               status = CASE WHEN excluded.status != 0 THEN excluded.status ELSE manga.status END,
               thumbnail_url = CASE WHEN excluded.thumbnail_url != '' THEN excluded.thumbnail_url ELSE manga.thumbnail_url END",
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
                m.category_id,
                m.reader_mode,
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
                        (SELECT COUNT(*) FROM chapters c WHERE c.manga_id = m.id AND c.read = 0),
                        (SELECT COUNT(*) FROM chapters c WHERE c.manga_id = m.id)
                 FROM manga m WHERE m.id = ?1",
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
                        (SELECT COUNT(*) FROM chapters c WHERE c.manga_id = m.id AND c.read = 0),
                        (SELECT COUNT(*) FROM chapters c WHERE c.manga_id = m.id)
                 FROM manga m WHERE m.source_id = ?1 AND m.url = ?2",
                params![source_id, url],
                row_to_manga,
            )
            .optional()
    }

    pub fn set_in_library(&self, manga_id: i64, in_library: bool, category_id: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE manga SET in_library = ?1, category_id = ?2 WHERE id = ?3",
            params![if in_library { 1 } else { 0 }, category_id, manga_id],
        )?;
        Ok(())
    }

    pub fn set_manga_reader_mode(&self, manga_id: i64, mode: Option<ReaderMode>) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE manga SET reader_mode = ?1 WHERE id = ?2",
            params![mode.map(ReaderMode::as_str), manga_id],
        )?;
        Ok(())
    }

    pub fn list_library(&self, category_id: Option<i64>, query: &str) -> rusqlite::Result<Vec<MangaItem>> {
        let q = format!("%{}%", query.trim().to_lowercase());
        let mut stmt = if category_id.is_some() {
            self.conn.prepare(
                "SELECT m.id, m.source_id, m.url, m.title, m.author, m.artist, m.description,
                        m.genre, m.status, m.thumbnail_url, m.in_library, m.category_id, m.reader_mode,
                        (SELECT COUNT(*) FROM chapters c WHERE c.manga_id = m.id AND c.read = 0),
                        (SELECT COUNT(*) FROM chapters c WHERE c.manga_id = m.id)
                 FROM manga m
                 WHERE m.in_library = 1 AND m.category_id = ?1 AND LOWER(m.title) LIKE ?2
                 ORDER BY LOWER(m.title) ASC",
            )?
        } else {
            self.conn.prepare(
                "SELECT m.id, m.source_id, m.url, m.title, m.author, m.artist, m.description,
                        m.genre, m.status, m.thumbnail_url, m.in_library, m.category_id, m.reader_mode,
                        (SELECT COUNT(*) FROM chapters c WHERE c.manga_id = m.id AND c.read = 0),
                        (SELECT COUNT(*) FROM chapters c WHERE c.manga_id = m.id)
                 FROM manga m
                 WHERE m.in_library = 1 AND LOWER(m.title) LIKE ?1
                 ORDER BY LOWER(m.title) ASC",
            )?
        };
        let rows = if let Some(cid) = category_id {
            stmt.query_map(params![cid, q], row_to_manga)?
        } else {
            stmt.query_map(params![q], row_to_manga)?
        };
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn sync_chapters(&self, manga_id: i64, chapters: &[ChapterItem], now_ms: i64) -> rusqlite::Result<usize> {
        let mut inserted = 0usize;
        for (idx, ch) in chapters.iter().enumerate() {
            let exists: Option<i64> = self
                .conn
                .query_row(
                    "SELECT id FROM chapters WHERE manga_id = ?1 AND url = ?2",
                    params![manga_id, ch.url],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_some() {
                self.conn.execute(
                    "UPDATE chapters SET name = ?1, scanlator = ?2, chapter_number = ?3, date_upload = ?4, source_order = ?5
                     WHERE manga_id = ?6 AND url = ?7",
                    params![ch.name, ch.scanlator, ch.chapter_number, ch.date_upload, idx as i64, manga_id, ch.url],
                )?;
            } else {
                self.conn.execute(
                    "INSERT INTO chapters (manga_id, url, name, scanlator, chapter_number, date_upload, date_fetch, source_order, downloaded_path)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        manga_id,
                        ch.url,
                        ch.name,
                        ch.scanlator,
                        ch.chapter_number,
                        ch.date_upload,
                        now_ms,
                        idx as i64,
                        ch.downloaded_path,
                    ],
                )?;
                inserted += 1;
            }
        }
        self.conn.execute(
            "UPDATE manga SET last_updated = ?1 WHERE id = ?2",
            params![now_ms, manga_id],
        )?;
        Ok(inserted)
    }

    pub fn list_chapters(&self, manga_id: i64) -> rusqlite::Result<Vec<ChapterItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, manga_id, url, name, scanlator, chapter_number, date_upload, read, last_page_read, total_pages, downloaded_path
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
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE chapters SET last_page_read = ?1, total_pages = CASE WHEN ?2 > 0 THEN ?2 ELSE total_pages END,
             read = CASE WHEN ?3 != 0 THEN 1 ELSE read END WHERE id = ?4",
            params![page, total_pages, if mark_read { 1 } else { 0 }, chapter_id],
        )?;
        self.conn.execute(
            "INSERT INTO history (chapter_id, manga_id, last_read_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT(chapter_id) DO UPDATE SET last_read_ms = excluded.last_read_ms",
            params![chapter_id, manga_id, now_ms],
        )?;
        Ok(())
    }

    pub fn set_chapter_read(&self, chapter_id: i64, read: bool) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE chapters SET read = ?1 WHERE id = ?2",
            params![if read { 1 } else { 0 }, chapter_id],
        )?;
        Ok(())
    }

    pub fn set_chapter_downloaded(&self, chapter_id: i64, path: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE chapters SET downloaded_path = ?1 WHERE id = ?2",
            params![path, chapter_id],
        )?;
        Ok(())
    }

    pub fn list_history(&self, limit: usize) -> rusqlite::Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.source_id, m.url, m.title, m.thumbnail_url,
                    c.id, c.url, c.name, c.last_page_read, h.last_read_ms
             FROM history h
             JOIN chapters c ON c.id = h.chapter_id
             JOIN manga m ON m.id = h.manga_id
             ORDER BY h.last_read_ms DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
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

    pub fn clear_history(&self) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    pub fn list_updates(&self, limit: usize) -> rusqlite::Result<Vec<UpdateEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.source_id, m.url, m.title, m.thumbnail_url,
                    c.id, c.url, c.name, c.date_fetch, c.read
             FROM chapters c
             JOIN manga m ON m.id = c.manga_id
             WHERE m.in_library = 1
             ORDER BY c.date_fetch DESC, c.source_order ASC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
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
            .prepare("SELECT id, name, sort_order FROM categories ORDER BY sort_order ASC, id ASC")?;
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
        self.conn.execute(
            "INSERT OR IGNORE INTO categories (name, sort_order)
             VALUES (?1, COALESCE((SELECT MAX(sort_order) + 1 FROM categories), 0))",
            params![trimmed],
        )?;
        self.conn.query_row(
            "SELECT id FROM categories WHERE name = ?1",
            params![trimmed],
            |r| r.get(0),
        )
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
        Ok(())
    }

    pub fn remove_repo(&self, id: i64) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM repos WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn load_settings(&self) -> AppSettings {
        let mut s = AppSettings::default();
        if let Ok(mut stmt) = self.conn.prepare("SELECT key, value FROM settings") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                for row in rows.flatten() {
                    match row.0.as_str() {
                        "default_reader_mode" => s.default_reader_mode = ReaderMode::from_str(&row.1),
                        "show_nsfw_sources" => s.show_nsfw_sources = row.1 == "1",
                        "local_dir" => s.local_dir = row.1,
                        "library_columns" => {
                            if let Ok(n) = row.1.parse::<u32>() {
                                s.library_columns = n.clamp(2, 5);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        s
    }

    pub fn save_settings(&self, s: &AppSettings) -> rusqlite::Result<()> {
        for (k, v) in [
            ("default_reader_mode", s.default_reader_mode.as_str().to_string()),
            ("show_nsfw_sources", if s.show_nsfw_sources { "1" } else { "0" }.to_string()),
            ("local_dir", s.local_dir.clone()),
            ("library_columns", s.library_columns.to_string()),
        ] {
            self.conn.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                params![k, v],
            )?;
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
    })
}

#[cfg(test)]
mod tests {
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

        db.update_chapter_progress(list[1].id, m.id, 14, 18, true, 2000).unwrap();
        let lib = db.list_library(None, "").unwrap();
        assert_eq!(lib.len(), 1);
        assert_eq!(lib[0].unread_count, 1);

        let hist = db.list_history(10).unwrap();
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
}
