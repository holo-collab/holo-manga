//! SQLite outbox, tombstones, snapshot export, and conflict-safe remote merge.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use crate::proto::{
    OutboxRow, SnapshotCategory, SnapshotChapter, SnapshotManga, SnapshotPayload, SnapshotRepo,
    SnapshotSource, SnapshotTrack, SyncOp, SyncTombstone,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub titles_touched: usize,
    pub deltas_applied: usize,
    pub repos_added: usize,
    pub history_touched: usize,
    pub updates_touched: usize,
}

pub fn create_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_outbox (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            client_id TEXT NOT NULL UNIQUE,
            op_json TEXT NOT NULL,
            created_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sync_tombstones (
            kind TEXT NOT NULL,
            key TEXT NOT NULL,
            deleted_ms INTEGER NOT NULL,
            PRIMARY KEY (kind, key)
        );",
    )
}

fn get_meta(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_head_seq(conn: &Connection) -> i64 {
    get_meta(conn, "sync_head_seq").and_then(|v| v.parse().ok()).unwrap_or(0)
}

pub fn set_head_seq(conn: &Connection, seq: i64) -> rusqlite::Result<()> {
    set_meta(conn, "sync_head_seq", &seq.to_string())
}

pub fn get_dirty_ops(conn: &Connection) -> i64 {
    get_meta(conn, "sync_dirty_ops").and_then(|v| v.parse().ok()).unwrap_or(0)
}

pub fn set_dirty_ops(conn: &Connection, count: i64) -> rusqlite::Result<()> {
    set_meta(conn, "sync_dirty_ops", &count.max(0).to_string())
}

pub fn get_needs_snapshot(conn: &Connection) -> bool {
    get_meta(conn, "sync_needs_snapshot").as_deref() == Some("1")
}

pub fn set_needs_snapshot(conn: &Connection, needed: bool) -> rusqlite::Result<()> {
    set_meta(conn, "sync_needs_snapshot", if needed { "1" } else { "0" })
}

pub fn get_private_synced(conn: &Connection) -> bool {
    get_meta(conn, "sync_private_synced").as_deref() == Some("1")
}

pub fn set_private_synced(conn: &Connection, synced: bool) -> rusqlite::Result<()> {
    set_meta(conn, "sync_private_synced", if synced { "1" } else { "0" })
}

pub fn get_snapshot_uploaded(conn: &Connection) -> bool {
    get_meta(conn, "sync_snapshot_uploaded").as_deref() == Some("1")
}

pub fn set_snapshot_uploaded(conn: &Connection, uploaded: bool) -> rusqlite::Result<()> {
    set_meta(conn, "sync_snapshot_uploaded", if uploaded { "1" } else { "0" })
}

pub fn reset_sync_cursor(conn: &Connection) -> rusqlite::Result<()> {
    set_meta(conn, "sync_head_seq", "0")?;
    set_meta(conn, "sync_dirty_ops", "0")?;
    set_meta(conn, "sync_needs_snapshot", "0")?;
    set_meta(conn, "sync_private_synced", "0")?;
    set_meta(conn, "sync_snapshot_uploaded", "0")?;
    Ok(())
}

pub fn ensure_device_id(conn: &Connection) -> String {
    if let Some(existing) = get_meta(conn, "sync_device_id")
        && !existing.trim().is_empty()
    {
        return existing;
    }
    let mut rnd = [0u8; 8];
    let _ = getrandom::getrandom(&mut rnd);
    let mut id = String::with_capacity(16);
    for b in rnd {
        id.push_str(&format!("{b:02x}"));
    }
    let _ = set_meta(conn, "sync_device_id", &id);
    id
}

fn next_client_id(device_id: &str, now_ms: i64) -> String {
    let mut rnd = [0u8; 4];
    let _ = getrandom::getrandom(&mut rnd);
    let r = u32::from_le_bytes(rnd);
    format!("{device_id}-{now_ms}-{r:08x}")
}

fn upsert_tombstone(conn: &Connection, kind: &str, key: &str, deleted_ms: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO sync_tombstones (kind, key, deleted_ms) VALUES (?1, ?2, ?3)
         ON CONFLICT(kind, key) DO UPDATE SET deleted_ms = MAX(sync_tombstones.deleted_ms, excluded.deleted_ms)",
        params![kind, key, deleted_ms],
    )?;
    Ok(())
}

fn tombstone_time(conn: &Connection, kind: &str, key: &str) -> i64 {
    conn.query_row(
        "SELECT deleted_ms FROM sync_tombstones WHERE kind = ?1 AND key = ?2",
        params![kind, key],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
    .unwrap_or(0)
}

fn clear_tombstone(conn: &Connection, kind: &str, key: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM sync_tombstones WHERE kind = ?1 AND key = ?2",
        params![kind, key],
    )?;
    Ok(())
}

fn manga_key(source_id: i64, url: &str) -> String {
    format!("{source_id}:{url}")
}

fn parse_manga_key(key: &str) -> Option<(i64, &str)> {
    let (sid, url) = key.split_once(':')?;
    Some((sid.parse::<i64>().ok()?, url))
}

fn has_library_updated_col(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('manga') WHERE name = 'library_updated_ms')",
        [],
        |r| r.get::<_, i32>(0),
    )
    .unwrap_or(0)
        != 0
}

/// Records or clears the local sync tombstone for `op` even when sync is currently offline/disabled,
/// so offline deletions/migrations are preserved when sync is enabled or reconnected later.
pub fn record_tombstone_for_op(conn: &Connection, op: &SyncOp) {
    match op {
        SyncOp::MangaLibrary { source_id, url, in_library, updated_ms, .. } => {
            let k = manga_key(*source_id, url);
            if *in_library {
                let _ = clear_tombstone(conn, "manga", &k);
            } else {
                let _ = upsert_tombstone(conn, "manga", &k, *updated_ms);
            }
        }
        SyncOp::CategoryUpsert { name, .. } => {
            let _ = clear_tombstone(conn, "category", name);
        }
        SyncOp::CategoryDelete { name, updated_ms } => {
            let _ = upsert_tombstone(conn, "category", name, *updated_ms);
        }
        SyncOp::RepoUpsert { url, .. } => {
            let _ = clear_tombstone(conn, "repo", url);
        }
        SyncOp::RepoDelete { url, updated_ms } => {
            let _ = upsert_tombstone(conn, "repo", url, *updated_ms);
        }
        SyncOp::ClearHistory { kind, updated_ms } => {
            let k = match kind {
                Some(v) => format!("kind:{v}"),
                None => "all".to_string(),
            };
            let _ = upsert_tombstone(conn, "history", &k, *updated_ms);
        }
        SyncOp::ClearPrivate { updated_ms } => {
            let _ = upsert_tombstone(conn, "private", "all", *updated_ms);
        }
        SyncOp::StatsReset { reset_ms } => {
            let _ = upsert_tombstone(conn, "stats", "reset", *reset_ms);
        }
        _ => {}
    }
}

pub fn enqueue_op(conn: &Connection, op: &SyncOp, now_ms: i64) -> rusqlite::Result<()> {
    let device_id = ensure_device_id(conn);
    record_tombstone_for_op(conn, op);
    let mut coalesced = op.clone();
    match &mut coalesced {
        SyncOp::UsageDaily { device_id, day_id, source_id, manga_url, .. } => {
            // Coalesce pending UsageDaily ops for the exact same (device, day, source, url) so
            // sync_outbox holds at most one tiny op per title read per day.
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, op_json FROM sync_outbox WHERE op_json LIKE '%\"usage_daily\"%'",
            ) {
                let mut to_del = Vec::new();
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                    for (oid, raw) in rows.flatten() {
                        if let Ok(SyncOp::UsageDaily {
                            device_id: d,
                            day_id: day,
                            source_id: sid,
                            manga_url: u,
                            ..
                        }) = serde_json::from_str::<SyncOp>(&raw)
                        {
                            if d == *device_id && day == *day_id && sid == *source_id && u == *manga_url {
                                to_del.push(oid);
                            }
                        }
                    }
                }
                for oid in to_del {
                    let _ = conn.execute("DELETE FROM sync_outbox WHERE id = ?1", params![oid]);
                }
            }
        }
        SyncOp::ChapterProgress {
            source_id,
            manga_url,
            chapter_url,
            date_upload,
            date_fetch,
            read,
            last_page_read,
            total_pages,
            position_ms,
            duration_ms,
            last_read_ms,
            ..
        } => {
            // Coalesce rapid page turns and 5s video progress ticks for the same chapter into one
            // compact op so sync_outbox never explodes with hundreds of duplicate rows.
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, op_json FROM sync_outbox WHERE op_json LIKE '%\"chapter_progress\"%'",
            ) {
                let mut to_del = Vec::new();
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                    for (oid, raw) in rows.flatten() {
                        if let Ok(SyncOp::ChapterProgress {
                            source_id: sid,
                            manga_url: mu,
                            chapter_url: cu,
                            date_upload: du,
                            date_fetch: df,
                            read: r,
                            last_page_read: lpr,
                            total_pages: tp,
                            position_ms: pm,
                            duration_ms: dm,
                            last_read_ms: lrm,
                            ..
                        }) = serde_json::from_str::<SyncOp>(&raw)
                        {
                            if sid == *source_id && mu == *manga_url && cu == *chapter_url {
                                *read |= r;
                                *last_page_read = (*last_page_read).max(lpr);
                                *total_pages = (*total_pages).max(tp);
                                *position_ms = (*position_ms).max(pm);
                                *duration_ms = (*duration_ms).max(dm);
                                *last_read_ms = (*last_read_ms).max(lrm);
                                *date_upload = (*date_upload).max(du);
                                *date_fetch = (*date_fetch).max(df);
                                to_del.push(oid);
                            }
                        }
                    }
                }
                for oid in to_del {
                    let _ = conn.execute("DELETE FROM sync_outbox WHERE id = ?1", params![oid]);
                }
            }
        }
        SyncOp::MangaLibrary { source_id, url, .. } => {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, op_json FROM sync_outbox WHERE op_json LIKE '%\"manga_library\"%'",
            ) {
                let mut to_del = Vec::new();
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                    for (oid, raw) in rows.flatten() {
                        if let Ok(SyncOp::MangaLibrary { source_id: sid, url: u, .. }) = serde_json::from_str::<SyncOp>(&raw)
                            && sid == *source_id
                            && u == *url
                        {
                            to_del.push(oid);
                        }
                    }
                }
                for oid in to_del {
                    let _ = conn.execute("DELETE FROM sync_outbox WHERE id = ?1", params![oid]);
                }
            }
        }
        _ => {}
    }

    let json = serde_json::to_string(&coalesced).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let client_id = next_client_id(&device_id, now_ms);
    conn.execute(
        "INSERT INTO sync_outbox (client_id, op_json, created_ms) VALUES (?1, ?2, ?3)",
        params![client_id, json, now_ms],
    )?;
    let dirty = get_dirty_ops(conn) + 1;
    let _ = set_dirty_ops(conn, dirty);
    Ok(())
}

pub fn load_outbox(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<OutboxRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, client_id, op_json, created_ms FROM sync_outbox ORDER BY id ASC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |r| {
        let json: String = r.get(2)?;
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, json, r.get::<_, i64>(3)?))
    })?;
    let mut out = Vec::new();
    for item in rows.flatten() {
        if let Ok(op) = serde_json::from_str::<SyncOp>(&item.2) {
            out.push(OutboxRow {
                id: item.0,
                client_id: item.1,
                created_ms: item.3,
                op,
            });
        }
    }
    Ok(out)
}

pub fn pending_outbox_count(conn: &Connection) -> usize {
    conn.query_row("SELECT COUNT(*) FROM sync_outbox", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0)
        .max(0) as usize
}

pub fn export_snapshot(
    conn: &Connection,
    include_private: bool,
    installed_pkgs: Vec<String>,
    now_ms: i64,
) -> rusqlite::Result<SnapshotPayload> {
    let mut categories = Vec::new();
    let mut cat_names: HashMap<i64, String> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT id, name, sort_order FROM categories ORDER BY sort_order, id")?;
        for r in stmt
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i32>(2)?)))?
            .flatten()
        {
            cat_names.insert(r.0, r.1.clone());
            categories.push(SnapshotCategory { name: r.1, sort_order: r.2 });
        }
    }

    let mut repos = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT url, name, sides FROM repos ORDER BY id")?;
        for r in stmt
            .query_map([], |row| {
                Ok(SnapshotRepo {
                    url: row.get(0)?,
                    name: row.get(1)?,
                    sides: row.get(2)?,
                })
            })?
            .flatten()
        {
            repos.push(r);
        }
    }

    let mut backup_sources = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT source_id, name FROM backup_sources ORDER BY source_id")?;
        for r in stmt
            .query_map([], |row| Ok(SnapshotSource { source_id: row.get(0)?, name: row.get(1)? }))?
            .flatten()
        {
            backup_sources.push(r);
        }
    }

    let mut tombstones = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT kind, key, deleted_ms FROM sync_tombstones")?;
        for r in stmt
            .query_map([], |row| {
                Ok(SyncTombstone {
                    kind: row.get(0)?,
                    key: row.get(1)?,
                    deleted_ms: row.get(2)?,
                })
            })?
            .flatten()
        {
            tombstones.push(r);
        }
    }

    let has_usage_tables = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='usage_daily')",
            [],
            |r| r.get::<_, i32>(0),
        )
        .unwrap_or(0)
        != 0;

    let mut usage_devices: Vec<String> = Vec::new();
    let mut usage_device_names: Vec<String> = Vec::new();
    let mut dev_id_to_idx: HashMap<i64, i64> = HashMap::new();
    let mut usage_by_manga: HashMap<i64, Vec<[i64; 5]>> = HashMap::new();
    let mut usage_habits: Vec<[i64; 3]> = Vec::new();
    let stats_reset_ms: i64 = conn
        .query_row("SELECT value FROM settings WHERE key = 'stats_reset_ms'", [], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);

    if has_usage_tables {
        if let Ok(mut stmt) = conn.prepare("SELECT id, uuid, name FROM usage_devices ORDER BY id ASC") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
            }) {
                for (did, uuid, name) in rows.flatten() {
                    let idx = usage_devices.len() as i64;
                    usage_devices.push(uuid);
                    usage_device_names.push(name);
                    dev_id_to_idx.insert(did, idx);
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare(
            "SELECT u.manga_id, u.day_id, u.dev_id, u.dur_s, u.units, u.pages
             FROM usage_daily u
             JOIN manga m ON m.id = u.manga_id
             WHERE m.is_private = 0",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            }) {
                for (mid, day_id, did, dur_s, units, pages) in rows.flatten() {
                    if let Some(&didx) = dev_id_to_idx.get(&did) {
                        usage_by_manga.entry(mid).or_default().push([day_id, didx, dur_s, units, pages]);
                    }
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare("SELECT dev_id, slot, dur_s FROM usage_habits WHERE dur_s > 0") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))) {
                for (did, slot, dur_s) in rows.flatten() {
                    if let Some(&didx) = dev_id_to_idx.get(&did) {
                        usage_habits.push([didx, slot, dur_s]);
                    }
                }
            }
        }
    }

    let has_lib_updated = has_library_updated_col(conn);
    let lib_updated_expr = if has_lib_updated { "m.library_updated_ms" } else { "0" };
    let mut manga_rows = Vec::new();
    {
        let usage_clause = if has_usage_tables {
            " OR EXISTS (SELECT 1 FROM usage_daily u WHERE u.manga_id = m.id)"
        } else {
            ""
        };
        let sql = if include_private {
            format!(
                "SELECT m.id, m.source_id, m.url, m.title, m.author, m.artist, m.description, m.genre,
                        m.status, m.thumbnail_url, m.in_library, m.is_private, m.category_id, m.reader_mode,
                        m.last_updated, m.date_added, m.kind, {lib_updated_expr}
                 FROM manga m
                 WHERE m.in_library != 0
                    OR EXISTS (SELECT 1 FROM chapters c WHERE c.manga_id = m.id AND (c.read != 0 OR c.last_page_read > 0 OR c.position_ms > 0))
                    OR EXISTS (SELECT 1 FROM history h WHERE h.manga_id = m.id){usage_clause}
                 ORDER BY m.id"
            )
        } else {
            format!(
                "SELECT m.id, m.source_id, m.url, m.title, m.author, m.artist, m.description, m.genre,
                        m.status, m.thumbnail_url, m.in_library, m.is_private, m.category_id, m.reader_mode,
                        m.last_updated, m.date_added, m.kind, {lib_updated_expr}
                 FROM manga m
                 WHERE m.is_private = 0
                   AND (
                        m.in_library != 0
                     OR EXISTS (SELECT 1 FROM chapters c WHERE c.manga_id = m.id AND (c.read != 0 OR c.last_page_read > 0 OR c.position_ms > 0))
                     OR EXISTS (SELECT 1 FROM history h WHERE h.manga_id = m.id){usage_clause}
                   )
                 ORDER BY m.id"
            )
        };
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i32>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, i32>(10)? != 0,
                r.get::<_, i32>(11)? != 0,
                r.get::<_, i64>(12)?,
                r.get::<_, Option<String>>(13)?,
                r.get::<_, i64>(14)?,
                r.get::<_, i64>(15)?,
                r.get::<_, i32>(16)?,
                r.get::<_, i64>(17)?,
            ))
        })?;
        for row in mapped.flatten() {
            manga_rows.push(row);
        }
    }

    // Include recent unread Updates (fetched within the last 14 days) for in-library titles so
    // newly discovered chapters appear in the Updates feed across all synced devices.
    let recent_updates_cutoff = now_ms.saturating_sub(14 * 86_400_000).max(1);
    let mut ch_stmt = conn.prepare(
        "SELECT c.url, c.name, c.scanlator, c.chapter_number, c.date_upload, c.date_fetch,
                c.read, c.last_page_read, c.total_pages, c.source_order, c.position_ms, c.duration_ms,
                COALESCE(h.last_read_ms, 0)
         FROM chapters c
         LEFT JOIN history h ON h.chapter_id = c.id
         WHERE c.manga_id = ?1
           AND (c.read != 0 OR c.last_page_read > 0 OR c.position_ms > 0 OR h.last_read_ms IS NOT NULL
                OR (?2 != 0 AND c.date_fetch >= ?3))
         ORDER BY c.source_order ASC, c.id ASC",
    )?;
    let mut tr_stmt = conn.prepare(
        "SELECT tracker_id, remote_id, library_id, title, last_chapter_read, total_chapters, score,
                status, start_date, finish_date, tracking_url, private, episode_offset, synced_at
         FROM manga_tracks WHERE manga_id = ?1 ORDER BY id ASC",
    )?;

    let mut manga = Vec::with_capacity(manga_rows.len());
    for m in manga_rows {
        let manga_id = m.0;
        let include_recent_updates = i32::from(m.10 && !m.11);
        let chapters: Vec<SnapshotChapter> = ch_stmt
            .query_map(params![manga_id, include_recent_updates, recent_updates_cutoff], |c| {
                Ok(SnapshotChapter {
                    url: c.get(0)?,
                    name: c.get(1)?,
                    scanlator: c.get(2)?,
                    chapter_number: c.get::<_, f64>(3)? as f32,
                    date_upload: c.get(4)?,
                    date_fetch: c.get(5)?,
                    read: c.get::<_, i32>(6)? != 0,
                    last_page_read: c.get(7)?,
                    total_pages: c.get(8)?,
                    source_order: c.get(9)?,
                    position_ms: c.get(10)?,
                    duration_ms: c.get(11)?,
                    last_read_ms: c.get(12)?,
                })
            })?
            .flatten()
            .collect();

        let tracks: Vec<SnapshotTrack> = tr_stmt
            .query_map(params![manga_id], |t| {
                Ok(SnapshotTrack {
                    tracker_id: t.get(0)?,
                    remote_id: t.get(1)?,
                    library_id: t.get(2)?,
                    title: t.get(3)?,
                    last_chapter_read: t.get::<_, f64>(4)? as f32,
                    total_chapters: t.get(5)?,
                    score: t.get::<_, f64>(6)? as f32,
                    status: t.get(7)?,
                    start_date: t.get(8)?,
                    finish_date: t.get(9)?,
                    tracking_url: t.get(10)?,
                    private: t.get::<_, i32>(11)? != 0,
                    episode_offset: t.get(12)?,
                    synced_at: t.get(13)?,
                })
            })?
            .flatten()
            .collect();

        let mk = manga_key(m.1, &m.2);
        let del_ts = tombstone_time(conn, "manga", &mk);
        let lib_ts = m.17.max(m.15);
        // Never export a tombstoned title as `in_library: true` unless it was re-added after deletion.
        let in_library = m.10 && (del_ts == 0 || lib_ts > del_ts);
        let category_name = if in_library && m.12 > 0 { cat_names.get(&m.12).cloned() } else { None };
        let usage_daily = if m.11 {
            Vec::new()
        } else {
            usage_by_manga.remove(&manga_id).unwrap_or_default()
        };
        manga.push(SnapshotManga {
            source_id: m.1,
            url: m.2,
            title: m.3,
            author: m.4,
            artist: m.5,
            description: m.6,
            genre: m.7,
            status: m.8,
            thumbnail_url: m.9,
            in_library,
            is_private: in_library && m.11,
            category_name,
            reader_mode: m.13,
            last_updated: m.14,
            date_added: m.15,
            library_updated_ms: m.17,
            kind: m.16,
            chapters,
            tracks,
            usage_daily,
        });
    }

    Ok(SnapshotPayload {
        version: 1,
        created_ms: now_ms,
        categories,
        repos,
        backup_sources,
        installed_pkgs,
        manga,
        tombstones,
        usage_devices,
        usage_device_names,
        usage_habits,
        stats_reset_ms,
    })
}

pub fn apply_remote(
    conn: &Connection,
    snapshot: Option<&SnapshotPayload>,
    deltas: &[SyncOp],
    include_private: bool,
    acked_outbox_ids: &[i64],
    new_head_seq: i64,
    uploaded_snapshot: bool,
) -> rusqlite::Result<ApplyReport> {
    if snapshot.is_none()
        && deltas.is_empty()
        && acked_outbox_ids.is_empty()
        && !uploaded_snapshot
        && new_head_seq <= get_head_seq(conn)
    {
        return Ok(ApplyReport::default());
    }
    let tx = conn.unchecked_transaction()?;
    let mut report = ApplyReport::default();

    for id in acked_outbox_ids {
        let _ = tx.execute("DELETE FROM sync_outbox WHERE id = ?1", params![id]);
    }
    if uploaded_snapshot {
        let _ = set_dirty_ops(&tx, 0);
        let _ = set_needs_snapshot(&tx, false);
        let _ = set_snapshot_uploaded(&tx, true);
        if include_private {
            let _ = set_private_synced(&tx, true);
        }
    }

    if let Some(snap) = snapshot {
        apply_snapshot(&tx, snap, include_private, &mut report)?;
    }

    for op in deltas {
        apply_op(&tx, op, include_private, &mut report)?;
        report.deltas_applied += 1;
    }

    let cur_head = get_head_seq(&tx);
    if new_head_seq > cur_head {
        set_head_seq(&tx, new_head_seq)?;
    }

    tx.commit()?;
    Ok(report)
}

fn ensure_category(conn: &Connection, name: &str, sort_order: i32) -> rusqlite::Result<i64> {
    if let Some(id) = conn
        .query_row("SELECT id FROM categories WHERE name = ?1", params![name], |r| r.get(0))
        .optional()?
    {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO categories (name, sort_order) VALUES (?1, ?2)",
        params![name, sort_order],
    )?;
    Ok(conn.last_insert_rowid())
}

fn category_id_opt(conn: &Connection, name: Option<&str>) -> i64 {
    match name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) if tombstone_time(conn, "category", n) == 0 => ensure_category(conn, n, 0).unwrap_or(0),
        _ => 0,
    }
}

fn upsert_manga_row(
    conn: &Connection,
    source_id: i64,
    url: &str,
    title: &str,
    author: &str,
    artist: &str,
    description: &str,
    genre: &str,
    status: i32,
    thumbnail_url: &str,
    kind: i32,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO manga (source_id, url, title, author, artist, description, genre, status, thumbnail_url, kind)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(source_id, url) DO UPDATE SET
            title = CASE WHEN excluded.title != '' THEN excluded.title ELSE manga.title END,
            author = CASE WHEN excluded.author != '' THEN excluded.author ELSE manga.author END,
            artist = CASE WHEN excluded.artist != '' THEN excluded.artist ELSE manga.artist END,
            description = CASE WHEN excluded.description != '' THEN excluded.description ELSE manga.description END,
            genre = CASE WHEN excluded.genre != '' THEN excluded.genre ELSE manga.genre END,
            thumbnail_url = CASE WHEN excluded.thumbnail_url != '' THEN excluded.thumbnail_url ELSE manga.thumbnail_url END",
        params![source_id, url, title, author, artist, description, genre, status, thumbnail_url, kind],
    )?;
    conn.query_row(
        "SELECT id FROM manga WHERE source_id = ?1 AND url = ?2",
        params![source_id, url],
        |r| r.get(0),
    )
}

fn upsert_chapter_progress_row(
    conn: &Connection,
    manga_id: i64,
    is_private: bool,
    kind: i32,
    c: &SnapshotChapter,
    history_cleared_ms: i64,
    report: &mut ApplyReport,
) -> rusqlite::Result<()> {
    // Never propagate a polluted back-catalog `date_fetch` from an older device when the episode
    // itself was uploaded more than 30 days earlier.
    const BACK_CATALOG_AGE_MS: i64 = 30 * 86_400_000;
    let clean_date_fetch = if c.date_fetch > 0 && c.date_upload > 0 && c.date_fetch.saturating_sub(c.date_upload) > BACK_CATALOG_AGE_MS {
        0
    } else {
        c.date_fetch
    };
    conn.execute(
        "INSERT INTO chapters (manga_id, url, name, scanlator, chapter_number, date_upload, date_fetch,
                               read, last_page_read, total_pages, source_order, position_ms, duration_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(manga_id, url) DO UPDATE SET
            name = CASE WHEN chapters.name = '' THEN excluded.name ELSE chapters.name END,
            scanlator = CASE WHEN chapters.scanlator = '' THEN excluded.scanlator ELSE chapters.scanlator END,
            date_upload = CASE WHEN chapters.date_upload = 0 THEN excluded.date_upload ELSE chapters.date_upload END,
            date_fetch = CASE WHEN chapters.date_fetch = 0 THEN excluded.date_fetch ELSE chapters.date_fetch END,
            read = MAX(chapters.read, excluded.read),
            last_page_read = CASE
                WHEN chapters.read = 0 AND excluded.read != 0 THEN MAX(chapters.last_page_read, excluded.last_page_read)
                WHEN chapters.last_page_read = 0 THEN excluded.last_page_read
                ELSE MAX(chapters.last_page_read, excluded.last_page_read)
            END,
            total_pages = MAX(chapters.total_pages, excluded.total_pages),
            position_ms = MAX(chapters.position_ms, excluded.position_ms),
            duration_ms = MAX(chapters.duration_ms, excluded.duration_ms)",
        params![
            manga_id,
            c.url,
            c.name,
            c.scanlator,
            c.chapter_number as f64,
            c.date_upload,
            clean_date_fetch,
            if c.read { 1 } else { 0 },
            c.last_page_read,
            c.total_pages,
            c.source_order,
            c.position_ms,
            c.duration_ms
        ],
    )?;
    if clean_date_fetch > 0 {
        report.updates_touched += 1;
    }

    if !is_private && c.last_read_ms > 0 && c.last_read_ms > history_cleared_ms {
        let ch_id: i64 = conn.query_row(
            "SELECT id FROM chapters WHERE manga_id = ?1 AND url = ?2",
            params![manga_id, c.url],
            |r| r.get(0),
        )?;
        conn.execute(
            "INSERT INTO history (chapter_id, manga_id, last_read_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT(chapter_id) DO UPDATE SET last_read_ms = MAX(history.last_read_ms, excluded.last_read_ms)",
            params![ch_id, manga_id, c.last_read_ms],
        )?;
        report.history_touched += 1;
    }
    let _ = kind;
    Ok(())
}

fn merge_tracks(conn: &Connection, manga_id: i64, tracks: &[SnapshotTrack]) -> rusqlite::Result<()> {
    for t in tracks {
        let existing: Option<(i64, f64, i64)> = conn
            .query_row(
                "SELECT id, last_chapter_read, synced_at FROM manga_tracks WHERE manga_id = ?1 AND tracker_id = ?2 LIMIT 1",
                params![manga_id, t.tracker_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match existing {
            Some((id, cur_ch, cur_synced)) => {
                if t.synced_at > cur_synced || (t.last_chapter_read as f64) > cur_ch {
                    conn.execute(
                        "UPDATE manga_tracks SET remote_id = ?1, library_id = ?2, title = ?3,
                         last_chapter_read = MAX(last_chapter_read, ?4), total_chapters = MAX(total_chapters, ?5),
                         score = ?6, status = ?7, start_date = ?8, finish_date = ?9, tracking_url = ?10,
                         private = ?11, episode_offset = ?12, synced_at = MAX(synced_at, ?13)
                         WHERE id = ?14",
                        params![
                            t.remote_id,
                            t.library_id,
                            t.title,
                            t.last_chapter_read as f64,
                            t.total_chapters,
                            t.score as f64,
                            t.status,
                            t.start_date,
                            t.finish_date,
                            t.tracking_url,
                            if t.private { 1 } else { 0 },
                            t.episode_offset,
                            t.synced_at,
                            id
                        ],
                    )?;
                }
            }
            None => {
                conn.execute(
                    "INSERT INTO manga_tracks
                     (manga_id, tracker_id, remote_id, library_id, title, last_chapter_read, total_chapters,
                      score, status, start_date, finish_date, tracking_url, private, episode_offset, synced_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                    params![
                        manga_id,
                        t.tracker_id,
                        t.remote_id,
                        t.library_id,
                        t.title,
                        t.last_chapter_read as f64,
                        t.total_chapters,
                        t.score as f64,
                        t.status,
                        t.start_date,
                        t.finish_date,
                        t.tracking_url,
                        if t.private { 1 } else { 0 },
                        t.episode_offset,
                        t.synced_at
                    ],
                )?;
            }
        }
    }
    Ok(())
}

fn apply_snapshot(
    conn: &Connection,
    snap: &SnapshotPayload,
    include_private: bool,
    report: &mut ApplyReport,
) -> rusqlite::Result<()> {
    let has_lib_updated = has_library_updated_col(conn);
    for t in &snap.tombstones {
        let _ = upsert_tombstone(conn, &t.kind, &t.key, t.deleted_ms);
    }

    // Actively enforce every merged tombstone (both local and from `snap.tombstones`) against
    // existing local library rows, categories, and repos. Without this step, compacted snapshots
    // (whose server pruned earlier removal deltas) never removed migrated/deleted titles on other
    // devices, which then re-exported them in later snapshots.
    let all_tombstones: Vec<(String, String, i64)> = {
        let mut stmt = conn.prepare("SELECT kind, key, deleted_ms FROM sync_tombstones")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .flatten()
            .collect()
    };
    for (kind, key, del_ts) in &all_tombstones {
        match kind.as_str() {
            "manga" => {
                if let Some((sid, url)) = parse_manga_key(key) {
                    let sql = if has_lib_updated {
                        "UPDATE manga SET in_library = 0, is_private = 0, category_id = 0, airing_notify = 0
                         WHERE source_id = ?1 AND url = ?2 AND in_library != 0
                           AND MAX(date_added, library_updated_ms) <= ?3"
                    } else {
                        "UPDATE manga SET in_library = 0, is_private = 0, category_id = 0, airing_notify = 0
                         WHERE source_id = ?1 AND url = ?2 AND in_library != 0
                           AND date_added <= ?3"
                    };
                    if let Ok(changed) = conn.execute(sql, params![sid, url, del_ts])
                        && changed > 0
                    {
                        report.titles_touched += changed;
                    }
                }
            }
            "category" => {
                if let Some(cid) = conn
                    .query_row("SELECT id FROM categories WHERE name = ?1", params![key], |r| r.get::<_, i64>(0))
                    .optional()
                    .ok()
                    .flatten()
                {
                    let _ = conn.execute("UPDATE manga SET category_id = 0 WHERE category_id = ?1", params![cid]);
                    let _ = conn.execute("DELETE FROM categories WHERE id = ?1", params![cid]);
                }
            }
            "repo" => {
                let _ = conn.execute("DELETE FROM repos WHERE url = ?1", params![key]);
            }
            "private" if key == "all" => {
                let sql = if has_lib_updated {
                    "UPDATE manga SET in_library = 0, is_private = 0, category_id = 0, airing_notify = 0
                     WHERE is_private != 0 AND MAX(date_added, library_updated_ms) <= ?1"
                } else {
                    "UPDATE manga SET in_library = 0, is_private = 0, category_id = 0, airing_notify = 0
                     WHERE is_private != 0 AND date_added <= ?1"
                };
                if let Ok(changed) = conn.execute(sql, params![del_ts])
                    && changed > 0
                {
                    report.titles_touched += changed;
                }
            }
            "history" => {
                if key == "all" {
                    let _ = conn.execute("DELETE FROM history WHERE last_read_ms <= ?1", params![del_ts]);
                } else if let Some(k) = key.strip_prefix("kind:").and_then(|s| s.parse::<i32>().ok()) {
                    let _ = conn.execute(
                        "DELETE FROM history WHERE last_read_ms <= ?1 AND manga_id IN (SELECT id FROM manga WHERE kind = ?2)",
                        params![del_ts, k],
                    );
                }
            }
            _ => {}
        }
    }

    for cat in &snap.categories {
        if tombstone_time(conn, "category", &cat.name) == 0 {
            let _ = ensure_category(conn, &cat.name, cat.sort_order);
        }
    }

    for repo in &snap.repos {
        if tombstone_time(conn, "repo", &repo.url) == 0 {
            let inserted = conn.execute(
                "INSERT OR IGNORE INTO repos (url, name, sides) VALUES (?1, ?2, ?3)",
                params![repo.url, repo.name, repo.sides],
            )?;
            if inserted > 0 {
                report.repos_added += 1;
            }
        }
    }

    for bs in &snap.backup_sources {
        let _ = conn.execute(
            "INSERT OR IGNORE INTO backup_sources (source_id, name) VALUES (?1, ?2)",
            params![bs.source_id, bs.name],
        );
    }

    let priv_cleared = tombstone_time(conn, "private", "all");
    let hist_cleared_all = tombstone_time(conn, "history", "all");
    let has_usage_tables = has_usage_tables(conn);
    let mut local_stats_reset = get_stats_reset_ms(conn).max(tombstone_time(conn, "stats", "reset"));
    if snap.stats_reset_ms > local_stats_reset {
        apply_stats_reset(conn, snap.stats_reset_ms);
        local_stats_reset = snap.stats_reset_ms;
    }
    let allow_snap_usage = has_usage_tables && (snap.created_ms >= local_stats_reset || snap.stats_reset_ms >= local_stats_reset);
    let mut snap_dev_ids: Vec<i64> = Vec::new();
    if allow_snap_usage {
        for (idx, uuid) in snap.usage_devices.iter().enumerate() {
            let name = snap.usage_device_names.get(idx).map(String::as_str).unwrap_or("");
            snap_dev_ids.push(ensure_usage_device(conn, uuid, name).unwrap_or(0));
        }
        for &[didx, slot, dur_s] in &snap.usage_habits {
            if let Some(&dev_id) = snap_dev_ids.get(didx as usize) {
                if dev_id > 0 && dur_s > 0 {
                    let _ = merge_usage_habit(conn, dev_id, slot, dur_s);
                }
            }
        }
    }

    for m in &snap.manga {
        let manga_added_ts = m.library_updated_ms.max(m.date_added);
        if m.is_private && (!include_private || (priv_cleared > 0 && priv_cleared >= manga_added_ts)) {
            continue;
        }
        let mk = manga_key(m.source_id, &m.url);
        let del_ts = tombstone_time(conn, "manga", &mk);
        // Compare tombstones ONLY against actual library add/re-add time (`library_updated_ms` /
        // `date_added`). Never use `snap.created_ms` or `m.last_updated` (background chapter checks),
        // or any newer snapshot/update from another device will resurrect migrated/deleted titles.
        let allow_in_library = m.in_library && (del_ts == 0 || manga_added_ts > del_ts);
        let manga_id = upsert_manga_row(
            conn,
            m.source_id,
            &m.url,
            &m.title,
            &m.author,
            &m.artist,
            &m.description,
            &m.genre,
            m.status,
            &m.thumbnail_url,
            m.kind,
        )?;
        if allow_in_library {
            if del_ts > 0 {
                let _ = clear_tombstone(conn, "manga", &mk);
            }
            let cat_id = category_id_opt(conn, m.category_name.as_deref());
            if has_lib_updated {
                conn.execute(
                    "UPDATE manga SET in_library = 1,
                     is_private = CASE WHEN ?1 != 0 THEN 1 ELSE is_private END,
                     category_id = CASE WHEN category_id = 0 THEN ?2 ELSE category_id END,
                     reader_mode = COALESCE(reader_mode, ?3),
                     date_added = CASE WHEN date_added = 0 THEN ?4 ELSE date_added END,
                     library_updated_ms = MAX(library_updated_ms, ?5)
                     WHERE id = ?6",
                    params![
                        if m.is_private { 1 } else { 0 },
                        cat_id,
                        m.reader_mode,
                        m.date_added,
                        manga_added_ts,
                        manga_id
                    ],
                )?;
            } else {
                conn.execute(
                    "UPDATE manga SET in_library = 1,
                     is_private = CASE WHEN ?1 != 0 THEN 1 ELSE is_private END,
                     category_id = CASE WHEN category_id = 0 THEN ?2 ELSE category_id END,
                     reader_mode = COALESCE(reader_mode, ?3),
                     date_added = CASE WHEN date_added = 0 THEN ?4 ELSE date_added END
                     WHERE id = ?5",
                    params![if m.is_private { 1 } else { 0 }, cat_id, m.reader_mode, m.date_added, manga_id],
                )?;
            }
            report.titles_touched += 1;
        }
        let hist_cleared_kind = tombstone_time(conn, "history", &format!("kind:{}", m.kind)).max(hist_cleared_all);
        for c in &m.chapters {
            upsert_chapter_progress_row(conn, manga_id, m.is_private, m.kind, c, hist_cleared_kind, report)?;
        }
        merge_tracks(conn, manga_id, &m.tracks)?;
        if allow_snap_usage && !m.is_private && !m.usage_daily.is_empty() {
            for &[day_id, didx, dur_s, units, pages] in &m.usage_daily {
                if let Some(&dev_id) = snap_dev_ids.get(didx as usize) {
                    if dev_id > 0 {
                        let _ = merge_usage_daily(conn, day_id, manga_id, dev_id, dur_s, units, pages);
                    }
                }
            }
        }
    }
    Ok(())
}

fn has_usage_tables(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='usage_daily')",
        [],
        |r| r.get::<_, i32>(0),
    )
    .unwrap_or(0)
        != 0
}

fn get_stats_reset_ms(conn: &Connection) -> i64 {
    conn.query_row("SELECT value FROM settings WHERE key = 'stats_reset_ms'", [], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0)
}

fn apply_stats_reset(conn: &Connection, reset_ms: i64) {
    let _ = upsert_tombstone(conn, "stats", "reset", reset_ms);
    let _ = conn.execute(
        "INSERT INTO settings (key, value) VALUES ('stats_reset_ms', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![reset_ms.to_string()],
    );
    if has_usage_tables(conn) {
        let _ = conn.execute("DELETE FROM usage_daily", []);
        let _ = conn.execute("DELETE FROM usage_habits", []);
    }
    let _ = conn.execute("UPDATE history SET read_duration_ms = 0 WHERE read_duration_ms != 0", []);
}

fn ensure_usage_device(conn: &Connection, uuid: &str, name: &str) -> rusqlite::Result<i64> {
    let clean = if uuid.trim().is_empty() { "local" } else { uuid.trim() };
    let clean_name = name.trim();
    conn.execute(
        "INSERT INTO usage_devices (uuid, name) VALUES (?1, ?2)
         ON CONFLICT(uuid) DO UPDATE SET
           name = CASE WHEN excluded.name != '' THEN excluded.name ELSE usage_devices.name END",
        params![clean, clean_name],
    )?;
    conn.query_row("SELECT id FROM usage_devices WHERE uuid = ?1", params![clean], |r| r.get(0))
}

fn merge_usage_daily(
    conn: &Connection,
    day_id: i64,
    manga_id: i64,
    dev_id: i64,
    dur_s: i64,
    units: i64,
    pages: i64,
) -> rusqlite::Result<()> {
    let (dur_s, units, pages) = (dur_s.max(0), units.max(0), pages.max(0));
    if dur_s == 0 && units == 0 && pages == 0 {
        return Ok(());
    }
    conn.execute(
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

fn merge_usage_habit(conn: &Connection, dev_id: i64, slot: i64, dur_s: i64) -> rusqlite::Result<()> {
    let dur_s = dur_s.max(0);
    if dur_s == 0 {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO usage_habits (dev_id, slot, dur_s)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(dev_id, slot) DO UPDATE SET
           dur_s = MAX(dur_s, excluded.dur_s)",
        params![dev_id, slot, dur_s],
    )?;
    Ok(())
}

fn apply_op(
    conn: &Connection,
    op: &SyncOp,
    include_private: bool,
    report: &mut ApplyReport,
) -> rusqlite::Result<()> {
    match op {
        SyncOp::MangaLibrary {
            source_id,
            url,
            title,
            author,
            artist,
            description,
            genre,
            status,
            thumbnail_url,
            in_library,
            is_private,
            kind,
            category_name,
            reader_mode,
            date_added,
            updated_ms,
        } => {
            if *is_private && !include_private {
                return Ok(());
            }
            let mk = manga_key(*source_id, url);
            let has_lib_updated = has_library_updated_col(conn);
            if *in_library {
                if tombstone_time(conn, "manga", &mk) >= *updated_ms {
                    return Ok(());
                }
                let _ = clear_tombstone(conn, "manga", &mk);
                let id = upsert_manga_row(
                    conn,
                    *source_id,
                    url,
                    title,
                    author,
                    artist,
                    description,
                    genre,
                    *status,
                    thumbnail_url,
                    *kind,
                )?;
                let cat_id = category_id_opt(conn, category_name.as_deref());
                if has_lib_updated {
                    conn.execute(
                        "UPDATE manga SET in_library = 1, is_private = ?1, category_id = ?2,
                         reader_mode = COALESCE(?3, reader_mode),
                         date_added = CASE WHEN date_added = 0 THEN ?4 ELSE date_added END,
                         library_updated_ms = MAX(library_updated_ms, ?5)
                         WHERE id = ?6",
                        params![if *is_private { 1 } else { 0 }, cat_id, reader_mode, date_added, updated_ms, id],
                    )?;
                } else {
                    conn.execute(
                        "UPDATE manga SET in_library = 1, is_private = ?1, category_id = ?2,
                         reader_mode = COALESCE(?3, reader_mode),
                         date_added = CASE WHEN date_added = 0 THEN ?4 ELSE date_added END
                         WHERE id = ?5",
                        params![if *is_private { 1 } else { 0 }, cat_id, reader_mode, date_added, id],
                    )?;
                }
                if *is_private {
                    let _ = conn.execute("DELETE FROM history WHERE manga_id = ?1", params![id]);
                }
                report.titles_touched += 1;
            } else {
                let _ = upsert_tombstone(conn, "manga", &mk, *updated_ms);
                let sql = if has_lib_updated {
                    "UPDATE manga SET in_library = 0, is_private = 0, category_id = 0, airing_notify = 0
                     WHERE source_id = ?1 AND url = ?2
                       AND MAX(date_added, library_updated_ms) <= ?3"
                } else {
                    "UPDATE manga SET in_library = 0, is_private = 0, category_id = 0, airing_notify = 0
                     WHERE source_id = ?1 AND url = ?2
                       AND date_added <= ?3"
                };
                conn.execute(sql, params![source_id, url, updated_ms])?;
                report.titles_touched += 1;
            }
        }
        SyncOp::MangaCategory { source_id, url, category_name, .. } => {
            let cat_id = category_id_opt(conn, category_name.as_deref());
            conn.execute(
                "UPDATE manga SET category_id = ?1 WHERE source_id = ?2 AND url = ?3",
                params![cat_id, source_id, url],
            )?;
        }
        SyncOp::MangaReaderMode { source_id, url, reader_mode, .. } => {
            conn.execute(
                "UPDATE manga SET reader_mode = ?1 WHERE source_id = ?2 AND url = ?3",
                params![reader_mode, source_id, url],
            )?;
        }
        SyncOp::ChapterProgress {
            source_id,
            manga_url,
            manga_title,
            kind,
            chapter_url,
            chapter_name,
            scanlator,
            chapter_number,
            source_order,
            date_upload,
            date_fetch,
            read,
            last_page_read,
            total_pages,
            position_ms,
            duration_ms,
            last_read_ms,
            updated_ms,
        } => {
            let existing: Option<(i64, bool)> = conn
                .query_row(
                    "SELECT id, is_private != 0 FROM manga WHERE source_id = ?1 AND url = ?2",
                    params![source_id, manga_url],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (manga_id, is_private) = match existing {
                Some(pair) => pair,
                None => {
                    let id = upsert_manga_row(
                        conn,
                        *source_id,
                        manga_url,
                        manga_title,
                        "",
                        "",
                        "",
                        "",
                        0,
                        "",
                        *kind,
                    )?;
                    (id, false)
                }
            };
            if is_private && !include_private {
                return Ok(());
            }
            let hist_cleared = tombstone_time(conn, "history", "all")
                .max(tombstone_time(conn, "history", &format!("kind:{kind}")));
            let c = SnapshotChapter {
                url: chapter_url.clone(),
                name: chapter_name.clone(),
                scanlator: scanlator.clone(),
                chapter_number: *chapter_number,
                date_upload: *date_upload,
                date_fetch: *date_fetch,
                read: *read,
                last_page_read: *last_page_read,
                total_pages: *total_pages,
                source_order: *source_order,
                position_ms: *position_ms,
                duration_ms: *duration_ms,
                last_read_ms: if *last_read_ms > 0 { *last_read_ms } else { 0 },
            };
            upsert_chapter_progress_row(conn, manga_id, is_private, *kind, &c, hist_cleared, report)?;
            let _ = updated_ms;
        }
        SyncOp::MarkChapters { source_id, manga_url, chapter_urls, read, .. } => {
            if let Some(manga_id) = conn
                .query_row(
                    "SELECT id FROM manga WHERE source_id = ?1 AND url = ?2",
                    params![source_id, manga_url],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
            {
                for url in chapter_urls {
                    if *read {
                        let changed = conn.execute(
                            "UPDATE chapters SET read = 1 WHERE manga_id = ?1 AND url = ?2",
                            params![manga_id, url],
                        )?;
                        if changed == 0 {
                            conn.execute(
                                "INSERT OR IGNORE INTO chapters (manga_id, url, name, scanlator, chapter_number, date_upload, date_fetch, read, last_page_read, total_pages, source_order, position_ms, duration_ms)
                                 VALUES (?1, ?2, '', '', 0, 0, 0, 1, 0, 0, 0, 0, 0)",
                                params![manga_id, url],
                            )?;
                        }
                    } else {
                        conn.execute(
                            "UPDATE chapters SET read = 0, last_page_read = 0, position_ms = 0 WHERE manga_id = ?1 AND url = ?2",
                            params![manga_id, url],
                        )?;
                    }
                }
                if !chapter_urls.is_empty() {
                    report.updates_touched += 1;
                }
            }
        }
        SyncOp::CategoryUpsert { name, old_name, sort_order, updated_ms } => {
            if tombstone_time(conn, "category", name) <= *updated_ms {
                let _ = clear_tombstone(conn, "category", name);
                if let Some(old) = old_name
                    && !old.is_empty()
                {
                    let _ = conn.execute(
                        "UPDATE categories SET name = ?1 WHERE name = ?2",
                        params![name, old],
                    );
                }
                let _ = ensure_category(conn, name, *sort_order);
            }
        }
        SyncOp::CategoryDelete { name, updated_ms } => {
            let _ = upsert_tombstone(conn, "category", name, *updated_ms);
            if let Some(id) = conn
                .query_row("SELECT id FROM categories WHERE name = ?1", params![name], |r| r.get::<_, i64>(0))
                .optional()?
            {
                let _ = conn.execute("UPDATE manga SET category_id = 0 WHERE category_id = ?1", params![id]);
                let _ = conn.execute("DELETE FROM categories WHERE id = ?1", params![id]);
            }
        }
        SyncOp::RepoUpsert { url, name, old_url, updated_ms } => {
            if tombstone_time(conn, "repo", url) <= *updated_ms {
                let _ = clear_tombstone(conn, "repo", url);
                if let Some(old) = old_url
                    && !old.is_empty()
                {
                    let _ = conn.execute(
                        "UPDATE repos SET url = ?1, name = ?2 WHERE url = ?3",
                        params![url, name, old],
                    );
                }
                let inserted = conn.execute(
                    "INSERT OR IGNORE INTO repos (url, name) VALUES (?1, ?2)",
                    params![url, name],
                )?;
                if inserted > 0 {
                    report.repos_added += 1;
                }
            }
        }
        SyncOp::RepoDelete { url, updated_ms } => {
            let _ = upsert_tombstone(conn, "repo", url, *updated_ms);
            let _ = conn.execute("DELETE FROM repos WHERE url = ?1", params![url]);
        }
        SyncOp::ClearHistory { kind, updated_ms } => match kind {
            Some(k) => {
                let _ = upsert_tombstone(conn, "history", &format!("kind:{k}"), *updated_ms);
                let _ = conn.execute(
                    "DELETE FROM history WHERE manga_id IN (SELECT id FROM manga WHERE kind = ?1)",
                    params![k],
                );
            }
            None => {
                let _ = upsert_tombstone(conn, "history", "all", *updated_ms);
                let _ = conn.execute("DELETE FROM history", []);
            }
        },
        SyncOp::ClearPrivate { updated_ms } => {
            if include_private {
                let _ = upsert_tombstone(conn, "private", "all", *updated_ms);
                let _ = conn.execute(
                    "UPDATE manga SET in_library = 0, is_private = 0, category_id = 0 WHERE is_private != 0",
                    [],
                );
            }
        }
        SyncOp::TracksReplace { source_id, manga_url, tracks, .. } => {
            if let Some(manga_id) = conn
                .query_row(
                    "SELECT id FROM manga WHERE source_id = ?1 AND url = ?2",
                    params![source_id, manga_url],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
            {
                merge_tracks(conn, manga_id, tracks)?;
            }
        }
        SyncOp::UsageDaily {
            device_id,
            device_name,
            day_id,
            source_id,
            manga_url,
            dur_s,
            units,
            pages,
            habit,
            updated_ms,
        } => {
            if !has_usage_tables(conn) {
                return Ok(());
            }
            let local_reset = get_stats_reset_ms(conn).max(tombstone_time(conn, "stats", "reset"));
            if *updated_ms <= local_reset {
                return Ok(());
            }
            if let Some((manga_id, is_private)) = conn
                .query_row(
                    "SELECT id, is_private != 0 FROM manga WHERE source_id = ?1 AND url = ?2",
                    params![source_id, manga_url],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)),
                )
                .optional()?
            {
                if !is_private {
                    if let Ok(dev_id) = ensure_usage_device(conn, device_id, device_name) {
                        let _ = merge_usage_daily(conn, *day_id, manga_id, dev_id, *dur_s, *units, *pages);
                        if let Some((slot, h_dur)) = *habit {
                            let _ = merge_usage_habit(conn, dev_id, slot, h_dur);
                        }
                    }
                }
            }
        }
        SyncOp::StatsReset { reset_ms } => {
            let local_reset = get_stats_reset_ms(conn).max(tombstone_time(conn, "stats", "reset"));
            if *reset_ms > local_reset {
                apply_stats_reset(conn, *reset_ms);
            }
        }
    }
    Ok(())
}
