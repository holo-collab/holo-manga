//! The SQL for tracking: a title's links, the updates waiting to be sent, and the sync log.
//! Core calls this on its own connection; the worker calls it on one of its own to the same file.

use crate::error::TrackError;
use crate::entry::CrossIds;
use crate::link::TrackLink;
use crate::queue::{LOG_KEEP, STUCK_AFTER_MS, retry_wait_ms};
use crate::trackers::Media;
pub use rusqlite::Connection;
use rusqlite::{OptionalExtension, Row, params};

type R<T> = rusqlite::Result<T>;

/// What a waiting update changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Progress,
    Status,
    Score,
    Start,
    Finish,
    Private,
    Add,
    Remove,
}

impl Field {
    fn code(self) -> i64 {
        self as i64
    }
    fn from_code(c: i64) -> Field {
        match c {
            0 => Field::Progress,
            1 => Field::Status,
            2 => Field::Score,
            3 => Field::Start,
            4 => Field::Finish,
            5 => Field::Private,
            6 => Field::Add,
            _ => Field::Remove,
        }
    }
}

/// One thing the person wants on the site: one field of one title on one site.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub manga_id: i64,
    pub tracker: i32,
    pub media: Media,
    pub field: Field,
    pub value: f64,
    pub by_hand: bool,
    pub title: String,
    /// Not before this time (a Mark read waits while its Undo message shows).
    pub not_before_ms: i64,
    /// When the title first showed in history (0 if unknown), for the start date.
    pub first_read_ms: i64,
    /// The person's zone, so a date is their own day.
    pub tz_offset_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueueItem {
    pub id: i64,
    pub wish: Wish,
    pub made_ms: i64,
    pub tries: u32,
    pub next_ms: i64,
    pub last_error: String,
    pub stuck: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogResult {
    Sent,
    Waiting,
    Skipped,
    Failed,
    Stuck,
}

impl LogResult {
    fn code(self) -> i64 {
        self as i64
    }
    fn from_code(c: i64) -> LogResult {
        match c {
            0 => LogResult::Sent,
            1 => LogResult::Waiting,
            2 => LogResult::Skipped,
            3 => LogResult::Failed,
            _ => LogResult::Stuck,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogRow {
    pub at_ms: i64,
    pub tracker: i32,
    pub title: String,
    pub what: String,
    pub result: LogResult,
    pub why: String,
}

/// Adds the two columns to the links table (which the app's own setup makes first) and makes
/// the waiting list and the log.
pub fn create_tables(conn: &Connection) -> R<()> {
    // An error here means the column is already there.
    let _ = conn.execute("ALTER TABLE manga_tracks ADD COLUMN episode_offset INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE manga_tracks ADD COLUMN synced_at INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE manga_tracks ADD COLUMN alt_titles TEXT NOT NULL DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE manga_tracks ADD COLUMN cross_ids TEXT NOT NULL DEFAULT ''", []);
    // The progress a held "Mark read" covered, so Undo can bring it back (older files lack these).
    let _ = conn.execute("ALTER TABLE track_queue ADD COLUMN before_value REAL", []);
    let _ = conn.execute("ALTER TABLE track_queue ADD COLUMN before_by_hand INTEGER NOT NULL DEFAULT 0", []);
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS track_queue (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            manga_id INTEGER NOT NULL REFERENCES manga(id) ON DELETE CASCADE,
            tracker_id INTEGER NOT NULL,
            media INTEGER NOT NULL DEFAULT 0,
            field INTEGER NOT NULL,
            value REAL NOT NULL DEFAULT 0,
            by_hand INTEGER NOT NULL DEFAULT 0,
            title TEXT NOT NULL DEFAULT '',
            not_before_ms INTEGER NOT NULL DEFAULT 0,
            first_read_ms INTEGER NOT NULL DEFAULT 0,
            tz_offset_ms INTEGER NOT NULL DEFAULT 0,
            made_ms INTEGER NOT NULL DEFAULT 0,
            tries INTEGER NOT NULL DEFAULT 0,
            next_ms INTEGER NOT NULL DEFAULT 0,
            last_error TEXT NOT NULL DEFAULT '',
            stuck INTEGER NOT NULL DEFAULT 0,
            paused INTEGER NOT NULL DEFAULT 0,
            before_value REAL,
            before_by_hand INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_track_queue_next ON track_queue(next_ms);
        CREATE TABLE IF NOT EXISTS track_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at_ms INTEGER NOT NULL,
            tracker_id INTEGER NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            what TEXT NOT NULL DEFAULT '',
            result INTEGER NOT NULL DEFAULT 0,
            why TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_track_log_at ON track_log(at_ms);",
    )
}

/// The source a title belongs to and its address there (what a self-hosted tracker reads from).
/// None when the title is not in the database.
pub fn title_source(conn: &Connection, manga_id: i64) -> R<Option<(i64, String)>> {
    conn.query_row("SELECT source_id, url FROM manga WHERE id = ?1", params![manga_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()
}

/// A title's name, for what a self-hosted look says about it.
pub fn title_name(conn: &Connection, manga_id: i64) -> R<Option<String>> {
    conn.query_row("SELECT title FROM manga WHERE id = ?1", params![manga_id], |r| r.get(0)).optional()
}

// ---- links ----

const LINK_COLS: &str = "tracker_id, remote_id, library_id, title, last_chapter_read, total_chapters, score, status, start_date, finish_date, tracking_url, private, episode_offset, synced_at";

fn link_of(r: &Row) -> R<TrackLink> {
    Ok(TrackLink {
        tracker_id: r.get(0)?,
        remote_id: r.get(1)?,
        library_id: r.get(2)?,
        title: r.get(3)?,
        last_chapter_read: r.get::<_, f64>(4)? as f32,
        total_chapters: r.get(5)?,
        score: r.get::<_, f64>(6)? as f32,
        status: r.get(7)?,
        start_date: r.get(8)?,
        finish_date: r.get(9)?,
        tracking_url: r.get(10)?,
        private: r.get(11)?,
        episode_offset: r.get(12)?,
        synced_at: r.get(13)?,
    })
}

/// A title's links, in the order they were saved.
pub fn list_links(conn: &Connection, manga_id: i64) -> R<Vec<TrackLink>> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {LINK_COLS} FROM manga_tracks WHERE manga_id = ?1 ORDER BY id"))?;
    let rows = stmt.query_map(params![manga_id], link_of)?;
    rows.collect()
}

pub fn get_link(conn: &Connection, manga_id: i64, tracker: i32) -> R<Option<TrackLink>> {
    conn.query_row(
        &format!("SELECT {LINK_COLS} FROM manga_tracks WHERE manga_id = ?1 AND tracker_id = ?2 ORDER BY id LIMIT 1"),
        params![manga_id, tracker],
        link_of,
    )
    .optional()
}

fn insert_link(conn: &Connection, manga_id: i64, l: &TrackLink) -> R<()> {
    conn.prepare_cached(
        "INSERT INTO manga_tracks (manga_id, tracker_id, remote_id, library_id, title, last_chapter_read, total_chapters, score, status, start_date, finish_date, tracking_url, private, episode_offset, synced_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
    )?
    .execute(params![
        manga_id,
        l.tracker_id,
        l.remote_id,
        l.library_id,
        l.title,
        l.last_chapter_read as f64,
        l.total_chapters,
        l.score as f64,
        l.status,
        l.start_date,
        l.finish_date,
        l.tracking_url,
        l.private,
        l.episode_offset,
        l.synced_at
    ])?;
    Ok(())
}

/// Saves a link, keeping one row per title per tracker (an older row for the same tracker is
/// updated in place and any extra ones are removed).
pub fn save_link(conn: &Connection, manga_id: i64, l: &TrackLink) -> R<()> {
    // Joins the caller's transaction when there is one (a migration moves links inside its own).
    let tx = if conn.is_autocommit() { Some(conn.unchecked_transaction()?) } else { None };
    let first: Option<i64> = conn
        .query_row("SELECT id FROM manga_tracks WHERE manga_id = ?1 AND tracker_id = ?2 ORDER BY id LIMIT 1", params![manga_id, l.tracker_id], |r| r.get(0))
        .optional()?;
    match first {
        None => insert_link(conn, manga_id, l)?,
        Some(id) => {
            conn.execute("DELETE FROM manga_tracks WHERE manga_id = ?1 AND tracker_id = ?2 AND id <> ?3", params![manga_id, l.tracker_id, id])?;
            conn.execute(
                "UPDATE manga_tracks SET remote_id=?2, library_id=?3, title=?4, last_chapter_read=?5, total_chapters=?6, score=?7, status=?8, start_date=?9, finish_date=?10, tracking_url=?11, private=?12, episode_offset=?13, synced_at=?14 WHERE id=?1",
                params![
                    id,
                    l.remote_id,
                    l.library_id,
                    l.title,
                    l.last_chapter_read as f64,
                    l.total_chapters,
                    l.score as f64,
                    l.status,
                    l.start_date,
                    l.finish_date,
                    l.tracking_url,
                    l.private,
                    l.episode_offset,
                    l.synced_at
                ],
            )?;
        }
    }
    match tx {
        Some(tx) => tx.commit(),
        None => Ok(()),
    }
}

/// Replaces all of a title's links with these (a restore from a backup the person chose to replace with).
pub fn replace_links(conn: &Connection, manga_id: i64, links: &[TrackLink]) -> R<()> {
    conn.execute("DELETE FROM manga_tracks WHERE manga_id = ?1", params![manga_id])?;
    for l in links {
        insert_link(conn, manga_id, l)?;
    }
    Ok(())
}

pub fn remove_link(conn: &Connection, manga_id: i64, tracker: i32) -> R<()> {
    conn.execute("DELETE FROM manga_tracks WHERE manga_id = ?1 AND tracker_id = ?2", params![manga_id, tracker])?;
    Ok(())
}

/// Restore: a tracker the title has no link for is added; for one it has, only the progress
/// rises when the incoming is higher. The offset and sync time stay.
pub fn merge_links(conn: &Connection, manga_id: i64, incoming: &[TrackLink]) -> R<()> {
    for l in incoming {
        match get_link(conn, manga_id, l.tracker_id)? {
            None => insert_link(conn, manga_id, l)?,
            Some(have) if l.last_chapter_read > have.last_chapter_read => {
                conn.execute(
                    "UPDATE manga_tracks SET last_chapter_read = ?3 WHERE manga_id = ?1 AND tracker_id = ?2",
                    params![manga_id, l.tracker_id, l.last_chapter_read as f64],
                )?;
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// Migration: every link of `from` goes onto `to`, replacing `to`'s link for the same tracker
/// but never with less progress than that link had. Says how many links `from` has.
pub fn copy_links(conn: &Connection, from: i64, to: i64) -> R<usize> {
    let links = list_links(conn, from)?;
    for l in &links {
        let meta: Option<(String, String)> = conn
            .query_row(
                "SELECT alt_titles, cross_ids FROM manga_tracks WHERE manga_id = ?1 AND tracker_id = ?2 ORDER BY id LIMIT 1",
                params![from, l.tracker_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let mut l = l.clone();
        if let Some(have) = get_link(conn, to, l.tracker_id)? {
            l.last_chapter_read = l.last_chapter_read.max(have.last_chapter_read);
        }
        save_link(conn, to, &l)?;
        if let Some((alts, cids)) = meta {
            if !alts.is_empty() || !cids.is_empty() {
                let _ = conn.execute(
                    "UPDATE manga_tracks SET alt_titles = ?3, cross_ids = ?4 WHERE manga_id = ?1 AND tracker_id = ?2",
                    params![to, l.tracker_id, alts, cids],
                );
            }
        }
    }
    Ok(links.len())
}

/// Saves alternate titles and cross-tracker IDs alongside an existing link row.
pub fn save_link_meta(conn: &Connection, manga_id: i64, tracker_id: i32, alt_titles: &[String], cross_ids: &CrossIds) -> R<()> {
    let alts_json = if alt_titles.is_empty() { String::new() } else { serde_json::to_string(alt_titles).unwrap_or_default() };
    let cids_json = if cross_ids.is_empty() { String::new() } else { serde_json::to_string(cross_ids).unwrap_or_default() };
    conn.execute(
        "UPDATE manga_tracks SET alt_titles = CASE WHEN ?3 <> '' THEN ?3 ELSE alt_titles END, cross_ids = CASE WHEN ?4 <> '' THEN ?4 ELSE cross_ids END WHERE manga_id = ?1 AND tracker_id = ?2",
        params![manga_id, tracker_id, alts_json, cids_json],
    )?;
    Ok(())
}

/// All deduplicated alternate titles known for `manga_id` from its tracker links (remote titles + synonyms).
pub fn alt_titles_for_manga(conn: &Connection, manga_id: i64) -> R<Vec<String>> {
    let mut stmt = conn.prepare_cached("SELECT title, alt_titles FROM manga_tracks WHERE manga_id = ?1 ORDER BY id")?;
    let rows = stmt.query_map(params![manga_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut raw = Vec::new();
    for row in rows {
        let (title, alts_json) = row?;
        if !title.trim().is_empty() {
            raw.push(title);
        }
        if !alts_json.is_empty() {
            if let Ok(alts) = serde_json::from_str::<Vec<String>>(&alts_json) {
                raw.extend(alts);
            }
        }
    }
    Ok(crate::entry::dedup_alt_titles("", raw))
}

/// Bulk-loads deduplicated alternate titles for every tracked manga in one query.
pub fn alt_titles_all(conn: &Connection) -> R<std::collections::HashMap<i64, Vec<String>>> {
    let mut stmt = conn.prepare_cached("SELECT manga_id, title, alt_titles FROM manga_tracks ORDER BY id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    let mut grouped: std::collections::HashMap<i64, Vec<String>> = std::collections::HashMap::new();
    for row in rows {
        let (mid, title, alts_json) = row?;
        let list = grouped.entry(mid).or_default();
        if !title.trim().is_empty() {
            list.push(title);
        }
        if !alts_json.is_empty() {
            if let Ok(alts) = serde_json::from_str::<Vec<String>>(&alts_json) {
                list.extend(alts);
            }
        }
    }
    Ok(grouped.into_iter().map(|(k, v)| (k, crate::entry::dedup_alt_titles("", v))).collect())
}

/// Merged cross-tracker IDs known for `manga_id` across all of its tracker links.
pub fn cross_ids_for_manga(conn: &Connection, manga_id: i64) -> R<CrossIds> {
    let mut stmt = conn.prepare_cached("SELECT tracker_id, remote_id, cross_ids FROM manga_tracks WHERE manga_id = ?1 ORDER BY id")?;
    let rows = stmt.query_map(params![manga_id], |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
    let mut merged = CrossIds::default();
    for row in rows {
        let (tid, rid, cids_json) = row?;
        merged.set_for_tracker(tid, rid);
        if !cids_json.is_empty() {
            if let Ok(c) = serde_json::from_str::<CrossIds>(&cids_json) {
                merged.merge(&c);
            }
        }
    }
    Ok(merged)
}

/// After a title moved to another source: its self-hosted links stay only for the sites in `keep`,
/// with the address given there (progress and the rest are kept); every other self-hosted link is
/// removed. Links to other sites are not touched. Says how many were removed or rewritten.
pub fn fix_self_hosted_links(conn: &Connection, manga_id: i64, keep: &[(i32, String)]) -> R<usize> {
    let mut changed = 0;
    for l in list_links(conn, manga_id)? {
        if !crate::trackers::self_hosted(l.tracker_id) {
            continue;
        }
        match keep.iter().find(|(t, _)| *t == l.tracker_id) {
            Some((_, url)) if *url == l.tracking_url => {}
            Some((_, url)) => {
                save_link(conn, manga_id, &TrackLink { tracking_url: url.clone(), ..l })?;
                changed += 1;
            }
            None => {
                remove_link(conn, manga_id, l.tracker_id)?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

// ---- the waiting list ----

const ITEM_COLS: &str = "id, manga_id, tracker_id, media, field, value, by_hand, title, not_before_ms, first_read_ms, tz_offset_ms, made_ms, tries, next_ms, last_error, stuck";

fn item_of(r: &Row) -> R<QueueItem> {
    Ok(QueueItem {
        id: r.get(0)?,
        wish: Wish {
            manga_id: r.get(1)?,
            tracker: r.get(2)?,
            media: match r.get::<_, i64>(3)? {
                1 => Media::Anime,
                2 => Media::Novel,
                _ => Media::Manga,
            },
            field: Field::from_code(r.get(4)?),
            value: r.get(5)?,
            by_hand: r.get(6)?,
            title: r.get(7)?,
            not_before_ms: r.get(8)?,
            first_read_ms: r.get(9)?,
            tz_offset_ms: r.get(10)?,
        },
        made_ms: r.get(11)?,
        tries: r.get::<_, i64>(12)? as u32,
        next_ms: r.get(13)?,
        last_error: r.get(14)?,
        stuck: r.get(15)?,
    })
}

/// Adds a wish. One row per title, tracker and field: a new wish replaces the old row's value,
/// hand flag and hold time, starts its tries again and keeps the time of the first. For progress
/// the higher number wins unless the new one was typed. An add and a remove replace each other.
pub fn put_wish(conn: &Connection, w: &Wish, now_ms: i64) -> R<()> {
    let tx = conn.unchecked_transaction()?;
    let kind_clause = if matches!(w.field, Field::Add | Field::Remove) { "field IN (6, 7)" } else { "field = ?3" };
    let sql = format!("SELECT {ITEM_COLS} FROM track_queue WHERE manga_id = ?1 AND tracker_id = ?2 AND {kind_clause} ORDER BY id LIMIT 1");
    let old = if kind_clause.contains("?3") {
        tx.query_row(&sql, params![w.manga_id, w.tracker, w.field.code()], item_of).optional()?
    } else {
        tx.query_row(&sql.replace(" ?3", " 0"), params![w.manga_id, w.tracker], item_of).optional()?
    };
    let media = match w.media {
        Media::Anime => 1,
        Media::Novel => 2,
        Media::Manga => 0,
    };
    match old {
        None => {
            tx.execute(
                "INSERT INTO track_queue (manga_id, tracker_id, media, field, value, by_hand, title, not_before_ms, first_read_ms, tz_offset_ms, made_ms, next_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0)",
                params![w.manga_id, w.tracker, media, w.field.code(), w.value, w.by_hand, w.title, w.not_before_ms, w.first_read_ms, w.tz_offset_ms, now_ms],
            )?;
        }
        Some(o) => {
            // The higher progress stays (with the wish it came from) unless the new one was typed.
            let keep_old = w.field == Field::Progress && o.wish.field == Field::Progress && !w.by_hand && o.wish.value > w.value;
            let (value, by_hand, not_before) =
                if keep_old { (o.wish.value, o.wish.by_hand, o.wish.not_before_ms) } else { (w.value, w.by_hand, w.not_before_ms) };
            let first_read = if o.wish.first_read_ms != 0 { o.wish.first_read_ms } else { w.first_read_ms };
            // A held mark that lands on an earlier progress remembers it, so Undo can bring it back.
            let held = w.field == Field::Progress && !keep_old && !w.by_hand && not_before > 0;
            let (before, before_hand): (Option<f64>, bool) = if keep_old {
                tx.query_row("SELECT before_value, before_by_hand FROM track_queue WHERE id = ?1", params![o.id], |r| Ok((r.get(0)?, r.get(1)?)))?
            } else if held && o.wish.field == Field::Progress {
                if o.wish.not_before_ms > 0 && !o.wish.by_hand {
                    // The old row was itself a held mark: what it covered is what Undo restores.
                    tx.query_row("SELECT before_value, before_by_hand FROM track_queue WHERE id = ?1", params![o.id], |r| Ok((r.get(0)?, r.get(1)?)))?
                } else {
                    (Some(o.wish.value), o.wish.by_hand)
                }
            } else {
                (None, false)
            };
            tx.execute(
                "UPDATE track_queue SET field=?2, media=?3, value=?4, by_hand=?5, title=?6, not_before_ms=?7, first_read_ms=?8, tz_offset_ms=?9, tries=0, stuck=0, before_value=?10, before_by_hand=?11 WHERE id=?1",
                params![o.id, w.field.code(), media, value, by_hand, w.title, not_before, first_read, w.tz_offset_ms, before, before_hand],
            )?;
        }
    }
    tx.commit()
}

/// What can be sent now: not stuck, not paused, its wait over and its hold over; oldest first.
pub fn due(conn: &Connection, now_ms: i64) -> R<Vec<QueueItem>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {ITEM_COLS} FROM track_queue WHERE stuck = 0 AND paused = 0 AND next_ms <= ?1 AND not_before_ms <= ?1 ORDER BY made_ms, id"
    ))?;
    let rows = stmt.query_map(params![now_ms], item_of)?;
    rows.collect()
}

/// When the next item will be due (never for stuck or paused ones), or None.
pub fn next_wake_ms(conn: &Connection) -> R<Option<i64>> {
    conn.query_row(
        "SELECT MIN(MAX(next_ms, not_before_ms)) FROM track_queue WHERE stuck = 0 AND paused = 0",
        [],
        |r| r.get::<_, Option<i64>>(0),
    )
}

/// For each site with something that could be sent, when its first item is ready (never counting
/// stuck or paused items).
pub fn wake_by_tracker(conn: &Connection) -> R<Vec<(i32, i64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT tracker_id, MIN(MAX(next_ms, not_before_ms)) FROM track_queue WHERE stuck = 0 AND paused = 0 GROUP BY tracker_id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?)))?;
    rows.collect()
}

/// Everything waiting, stuck and paused ones included.
pub fn waiting(conn: &Connection) -> R<usize> {
    conn.query_row("SELECT COUNT(*) FROM track_queue", [], |r| r.get::<_, i64>(0)).map(|n| n as usize)
}

pub fn done(conn: &Connection, id: i64) -> R<()> {
    conn.execute("DELETE FROM track_queue WHERE id = ?1", params![id])?;
    Ok(())
}

/// A send failed: count it, wait (what the site said for "too many requests"), and mark the item
/// stuck once it has failed for fourteen days. Being signed out pauses every item of that site.
pub fn failed(conn: &Connection, id: i64, e: &TrackError, now_ms: i64) -> R<()> {
    let row: Option<(i64, i64, i64)> =
        conn.query_row("SELECT tracker_id, made_ms, tries FROM track_queue WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let Some((tracker, made_ms, tries)) = row else { return Ok(()) };
    let tries = (tries + 1) as u32;
    let wait = match e {
        TrackError::TooMany { wait_s } => (*wait_s as i64).saturating_mul(1000),
        _ => retry_wait_ms(tries),
    };
    let stuck = now_ms - made_ms >= STUCK_AFTER_MS;
    conn.execute(
        "UPDATE track_queue SET tries = ?2, next_ms = ?3, last_error = ?4, stuck = ?5 WHERE id = ?1",
        params![id, tries as i64, now_ms.saturating_add(wait), e.words(), stuck],
    )?;
    if *e == TrackError::SignedOut {
        pause_tracker(conn, tracker as i32)?;
    }
    Ok(())
}

/// Holds every item of this site until the person signs in again.
pub fn pause_tracker(conn: &Connection, tracker: i32) -> R<()> {
    conn.execute("UPDATE track_queue SET paused = 1 WHERE tracker_id = ?1", params![tracker])?;
    Ok(())
}

/// Lets this site's items go again, at once.
pub fn resume_tracker(conn: &Connection, tracker: i32, now_ms: i64) -> R<()> {
    conn.execute("UPDATE track_queue SET paused = 0, next_ms = MIN(next_ms, ?2) WHERE tracker_id = ?1", params![tracker, now_ms])?;
    Ok(())
}

/// Signing out: drops this site's waiting items and says how many.
pub fn drop_tracker(conn: &Connection, tracker: i32) -> R<usize> {
    conn.execute("DELETE FROM track_queue WHERE tracker_id = ?1", params![tracker])
}

/// Undo: drops the progress wishes still being held for these titles. A held mark that covered
/// an earlier unsent read gives that read back; it is sent as before. Says how many rows changed.
pub fn drop_held(conn: &Connection, manga_ids: &[i64]) -> R<usize> {
    let mut n = 0;
    for id in manga_ids {
        n += conn.execute(
            "UPDATE track_queue SET value = before_value, by_hand = before_by_hand, not_before_ms = 0, before_value = NULL, before_by_hand = 0, tries = 0
             WHERE manga_id = ?1 AND field = 0 AND not_before_ms > 0 AND by_hand = 0 AND before_value IS NOT NULL",
            params![id],
        )?;
        n += conn.execute("DELETE FROM track_queue WHERE manga_id = ?1 AND field = 0 AND not_before_ms > 0 AND by_hand = 0", params![id])?;
    }
    Ok(n)
}

/// Try everything again now, stuck items included (a paused site stays paused).
pub fn retry_now(conn: &Connection, now_ms: i64) -> R<()> {
    conn.execute("UPDATE track_queue SET next_ms = ?1, stuck = 0 WHERE paused = 0", params![now_ms])?;
    Ok(())
}

pub fn drop_item(conn: &Connection, id: i64) -> R<()> {
    conn.execute("DELETE FROM track_queue WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn queue_items(conn: &Connection) -> R<Vec<QueueItem>> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {ITEM_COLS} FROM track_queue ORDER BY made_ms, id"))?;
    let rows = stmt.query_map([], item_of)?;
    rows.collect()
}

// ---- the log ----

/// Adds a log row and drops the oldest beyond the newest `LOG_KEEP`.
pub fn log(conn: &Connection, r: &LogRow) -> R<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO track_log (at_ms, tracker_id, title, what, result, why) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![r.at_ms, r.tracker, r.title, r.what, r.result.code(), r.why],
    )?;
    tx.execute("DELETE FROM track_log WHERE id <= (SELECT MAX(id) FROM track_log) - ?1", params![LOG_KEEP as i64])?;
    tx.commit()
}

/// Newest first.
pub fn log_rows(conn: &Connection, limit: usize) -> R<Vec<LogRow>> {
    let mut stmt = conn.prepare_cached("SELECT at_ms, tracker_id, title, what, result, why FROM track_log ORDER BY at_ms DESC, id DESC LIMIT ?1")?;
    let rows = stmt.query_map(params![limit as i64], |r| {
        Ok(LogRow { at_ms: r.get(0)?, tracker: r.get(1)?, title: r.get(2)?, what: r.get(3)?, result: LogResult::from_code(r.get(4)?), why: r.get(5)? })
    })?;
    rows.collect()
}

fn wait_for_the_write_lock(tries: i32) -> bool {
    if tries >= 5000 {
        return false;
    }
    std::thread::sleep(std::time::Duration::from_millis(1));
    true
}

/// The tracker worker's own connection to the app's database file.
pub fn open_connection(path: &std::path::Path) -> R<Connection> {
    let mut c = Connection::open(path)?;
    // A save that reads first and writes after must take the write lock when it starts: a
    // deferred one fails at once, whatever the busy timeout, when the app's other connection
    // is writing (the busy wait only applies to a lock asked for at the start).
    c.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
    // Tries again every millisecond (up to 5 s) rather than backing off to 100 ms between
    // tries, so it gets in at the first gap between the library check's saves.
    let _ = c.busy_handler(Some(wait_for_the_write_lock));
    let _ = c.execute_batch("PRAGMA foreign_keys = ON;");
    Ok(c)
}

/// A small database the way the app makes it, for tests here and in the worker.
#[cfg(any(test, feature = "fakes"))]
pub mod test_support {
    use super::*;

    /// A database with manga rows 1 to 60 and the links and tracking tables. In memory, or in a file.
    pub fn open(path: Option<&std::path::Path>) -> Connection {
        let c = match path {
            Some(p) => Connection::open(p).expect("open test database"),
            None => Connection::open_in_memory().expect("open test database"),
        };
        let mut c = c;
        if path.is_some() {
            let _ = c.pragma_update(None, "journal_mode", "WAL");
        }
        let _ = c.busy_timeout(std::time::Duration::from_secs(5));
        c.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
        c.execute_batch(
            "PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS manga (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL DEFAULT '', source_id INTEGER NOT NULL DEFAULT 0, url TEXT NOT NULL DEFAULT '');
            CREATE TABLE IF NOT EXISTS manga_tracks (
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
        )
        .expect("test tables");
        let have: i64 = c.query_row("SELECT COUNT(*) FROM manga", [], |r| r.get(0)).unwrap_or(0);
        if have == 0 {
            for i in 1..=60 {
                c.execute("INSERT INTO manga (id, title) VALUES (?1, ?2)", params![i, format!("Title {i}")]).expect("test manga");
            }
        }
        create_tables(&c).expect("create_tables");
        c
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
