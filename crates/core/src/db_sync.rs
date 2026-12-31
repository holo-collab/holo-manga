//! Optional DIY E2EE sync integration on [`MangaDb`].
//! Everything here is a zero-cost no-op unless `sync_active` is enabled (i.e. `sync_url` is set).

use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use holo_sync_client::{
    ApplyReport, OutboxRow, SnapshotPayload, SnapshotTrack, SyncConfig, SyncOp, apply_remote,
    enqueue_op, ensure_device_id, export_snapshot, get_dirty_ops, get_head_seq,
    get_needs_snapshot, get_private_synced, get_snapshot_uploaded, load_outbox,
    pending_outbox_count, set_needs_snapshot, set_snapshot_uploaded,
};
use rusqlite::{OptionalExtension, params};

use crate::db::MangaDb;

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl MangaDb {
    pub fn sync_active(&self) -> bool {
        self.sync_active.load(Ordering::Relaxed)
    }

    pub fn set_sync_active(&self, active: bool) {
        self.sync_active.store(active, Ordering::Relaxed);
    }

    pub fn sync_device_id(&self) -> String {
        ensure_device_id(self.conn())
    }

    pub fn sync_head_seq(&self) -> i64 {
        get_head_seq(self.conn())
    }

    pub fn sync_pending_count(&self) -> usize {
        pending_outbox_count(self.conn())
    }

    pub fn sync_dirty_ops(&self) -> i64 {
        get_dirty_ops(self.conn())
    }

    pub fn reset_sync_cursor(&self) {
        let _ = holo_sync_client::reset_sync_cursor(self.conn());
    }

    pub fn sync_needs_snapshot(&self) -> bool {
        get_needs_snapshot(self.conn())
    }

    pub fn set_sync_needs_snapshot(&self, needed: bool) {
        let _ = set_needs_snapshot(self.conn(), needed);
    }

    pub fn sync_private_synced(&self) -> bool {
        get_private_synced(self.conn())
    }

    pub fn sync_snapshot_uploaded(&self) -> bool {
        get_snapshot_uploaded(self.conn())
    }

    pub fn set_sync_snapshot_uploaded(&self, uploaded: bool) {
        let _ = set_snapshot_uploaded(self.conn(), uploaded);
    }

    pub fn has_private_sync_data(&self) -> bool {
        let has: i64 = self
            .conn()
            .query_row("SELECT EXISTS(SELECT 1 FROM manga WHERE is_private != 0)", [], |r| r.get(0))
            .unwrap_or(0);
        has != 0
    }

    pub fn has_sync_data(&self) -> bool {
        let count: i64 = self
            .conn()
            .query_row(
                "SELECT (SELECT COUNT(*) FROM categories)
                      + (SELECT COUNT(*) FROM repos)
                      + (SELECT COUNT(*) FROM manga WHERE in_library != 0)
                      + (SELECT COUNT(*) FROM history)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        count > 0
    }

    pub(crate) fn queue_sync_op(&self, op: SyncOp) {
        holo_sync_client::record_tombstone_for_op(self.conn(), &op);
        if !self.sync_active() {
            return;
        }
        let _ = enqueue_op(self.conn(), &op, now_ms());
    }

    pub(crate) fn queue_manga_sync(&self, manga_id: i64) {
        self.queue_manga_sync_at(manga_id, now_ms());
    }

    pub(crate) fn queue_manga_sync_at(&self, manga_id: i64, ts: i64) {
        if !self.sync_active() {
            if let Ok(Some((source_id, url, in_library))) = self.conn().query_row(
                "SELECT source_id, url, in_library != 0 FROM manga WHERE id = ?1",
                params![manga_id],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)),
            ).optional() {
                holo_sync_client::record_tombstone_for_op(
                    self.conn(),
                    &SyncOp::MangaLibrary {
                        source_id,
                        url,
                        title: String::new(),
                        author: String::new(),
                        artist: String::new(),
                        description: String::new(),
                        genre: String::new(),
                        status: 0,
                        thumbnail_url: String::new(),
                        in_library,
                        is_private: false,
                        kind: 0,
                        category_name: None,
                        reader_mode: None,
                        date_added: 0,
                        updated_ms: ts,
                    },
                );
            }
            return;
        }
        let row: Option<SyncOp> = self
            .conn()
            .query_row(
                "SELECT m.source_id, m.url, m.title, m.author, m.artist, m.description, m.genre,
                        m.status, m.thumbnail_url, m.in_library != 0, m.is_private != 0, m.kind,
                        (SELECT name FROM categories WHERE id = m.category_id),
                        m.reader_mode, m.date_added
                 FROM manga m WHERE m.id = ?1",
                params![manga_id],
                |r| {
                    Ok(SyncOp::MangaLibrary {
                        source_id: r.get(0)?,
                        url: r.get(1)?,
                        title: r.get(2)?,
                        author: r.get(3)?,
                        artist: r.get(4)?,
                        description: r.get(5)?,
                        genre: r.get(6)?,
                        status: r.get(7)?,
                        thumbnail_url: r.get(8)?,
                        in_library: r.get(9)?,
                        is_private: r.get(10)?,
                        kind: r.get(11)?,
                        category_name: r.get(12)?,
                        reader_mode: r.get(13)?,
                        date_added: r.get(14)?,
                        updated_ms: ts,
                    })
                },
            )
            .optional()
            .ok()
            .flatten();
        if let Some(op) = row {
            self.queue_sync_op(op);
        }
    }

    pub(crate) fn queue_chapter_sync(&self, chapter_id: i64, read_at_ms: i64) {
        if !self.sync_active() {
            return;
        }
        let ts = now_ms();
        let row: Option<SyncOp> = self
            .conn()
            .query_row(
                "SELECT m.source_id, m.url, m.title, m.kind, c.url, c.name, c.scanlator,
                        c.chapter_number, c.source_order, c.date_upload, c.date_fetch,
                        c.read != 0, c.last_page_read, c.total_pages, c.position_ms,
                        c.duration_ms, COALESCE(h.last_read_ms, 0)
                 FROM chapters c
                 JOIN manga m ON m.id = c.manga_id
                 LEFT JOIN history h ON h.chapter_id = c.id
                 WHERE c.id = ?1",
                params![chapter_id],
                |r| {
                    let h_ms: i64 = r.get(16)?;
                    Ok(SyncOp::ChapterProgress {
                        source_id: r.get(0)?,
                        manga_url: r.get(1)?,
                        manga_title: r.get(2)?,
                        kind: r.get(3)?,
                        chapter_url: r.get(4)?,
                        chapter_name: r.get(5)?,
                        scanlator: r.get(6)?,
                        chapter_number: r.get::<_, f64>(7)? as f32,
                        source_order: r.get(8)?,
                        date_upload: r.get(9)?,
                        date_fetch: r.get(10)?,
                        read: r.get(11)?,
                        last_page_read: r.get(12)?,
                        total_pages: r.get(13)?,
                        position_ms: r.get(14)?,
                        duration_ms: r.get(15)?,
                        last_read_ms: if read_at_ms > 0 { read_at_ms } else { h_ms },
                        updated_ms: ts,
                    })
                },
            )
            .optional()
            .ok()
            .flatten();
        if let Some(op) = row {
            self.queue_sync_op(op);
        }
    }

    /// Queues newly fetched update chapters (`date_fetch == fetch_ms`) for an in-library non-private
    /// title so other devices receive the same Updates feed and unread badges without re-scraping.
    pub(crate) fn queue_new_updates_sync(&self, manga_id: i64, fetch_ms: i64) {
        if !self.sync_active() || fetch_ms <= 0 {
            return;
        }
        let ts = now_ms();
        let Ok(mut stmt) = self.conn().prepare_cached(
            "SELECT m.source_id, m.url, m.title, m.kind, c.url, c.name, c.scanlator,
                    c.chapter_number, c.source_order, c.date_upload, c.date_fetch,
                    c.read != 0, c.last_page_read, c.total_pages, c.position_ms, c.duration_ms
             FROM chapters c
             JOIN manga m ON m.id = c.manga_id
             WHERE c.manga_id = ?1 AND m.in_library != 0 AND m.is_private = 0
               AND c.date_fetch = ?2
             ORDER BY c.source_order ASC, c.id DESC
             LIMIT 20",
        ) else {
            return;
        };
        let ops: Vec<SyncOp> = stmt
            .query_map(params![manga_id, fetch_ms], |r| {
                Ok(SyncOp::ChapterProgress {
                    source_id: r.get(0)?,
                    manga_url: r.get(1)?,
                    manga_title: r.get(2)?,
                    kind: r.get(3)?,
                    chapter_url: r.get(4)?,
                    chapter_name: r.get(5)?,
                    scanlator: r.get(6)?,
                    chapter_number: r.get::<_, f64>(7)? as f32,
                    source_order: r.get(8)?,
                    date_upload: r.get(9)?,
                    date_fetch: r.get(10)?,
                    read: r.get(11)?,
                    last_page_read: r.get(12)?,
                    total_pages: r.get(13)?,
                    position_ms: r.get(14)?,
                    duration_ms: r.get(15)?,
                    last_read_ms: 0,
                    updated_ms: ts,
                })
            })
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        for op in ops {
            self.queue_sync_op(op);
        }
    }

    pub(crate) fn queue_mark_chapters_sync(&self, ids: &[i64], read: bool) {
        if !self.sync_active() || ids.is_empty() {
            return;
        }
        let mut by_manga: std::collections::HashMap<(i64, String), Vec<String>> = std::collections::HashMap::new();
        for &cid in ids {
            if let Ok(Some((sid, murl, curl))) = self
                .conn()
                .query_row(
                    "SELECT m.source_id, m.url, c.url FROM chapters c JOIN manga m ON m.id = c.manga_id WHERE c.id = ?1",
                    params![cid],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
                )
                .optional()
            {
                by_manga.entry((sid, murl)).or_default().push(curl);
            }
        }
        let ts = now_ms();
        for ((source_id, manga_url), chapter_urls) in by_manga {
            self.queue_sync_op(SyncOp::MarkChapters {
                source_id,
                manga_url,
                chapter_urls,
                read,
                updated_ms: ts,
            });
        }
    }

    pub fn queue_tracks_sync(&self, manga_id: i64) {
        if !self.sync_active() {
            return;
        }
        let Ok(Some((source_id, manga_url))) = self
            .conn()
            .query_row("SELECT source_id, url FROM manga WHERE id = ?1", params![manga_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .optional()
        else {
            return;
        };
        let links = self.list_tracks(manga_id).unwrap_or_default();
        let tracks = links
            .into_iter()
            .map(|t| SnapshotTrack {
                tracker_id: t.tracker_id,
                remote_id: t.remote_id,
                library_id: t.library_id,
                title: t.title,
                last_chapter_read: t.last_chapter_read,
                total_chapters: t.total_chapters,
                score: t.score,
                status: t.status,
                start_date: t.start_date,
                finish_date: t.finish_date,
                tracking_url: t.tracking_url,
                private: t.private,
                episode_offset: t.episode_offset,
                synced_at: t.synced_at,
            })
            .collect();
        self.queue_sync_op(SyncOp::TracksReplace {
            source_id,
            manga_url,
            tracks,
            updated_ms: now_ms(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn queue_usage_sync(
        &self,
        device_id: &str,
        device_name: &str,
        day_id: i64,
        source_id: i64,
        manga_url: &str,
        dur_s: i64,
        units: i64,
        pages: i64,
        habit: Option<(i64, i64)>,
    ) {
        if !self.sync_active() {
            return;
        }
        self.queue_sync_op(SyncOp::UsageDaily {
            device_id: device_id.to_string(),
            device_name: device_name.to_string(),
            day_id,
            source_id,
            manga_url: manga_url.to_string(),
            dur_s,
            units,
            pages,
            habit,
            updated_ms: now_ms(),
        });
    }

    pub(crate) fn queue_stats_reset_sync(&self, reset_ms: i64) {
        if !self.sync_active() {
            return;
        }
        self.queue_sync_op(SyncOp::StatsReset { reset_ms });
    }

    pub fn prepare_sync_push(
        &self,
        include_private: bool,
        installed_pkgs: Vec<String>,
        force_snapshot: bool,
    ) -> (SyncConfig, i64, Vec<OutboxRow>, Option<SnapshotPayload>) {
        let s = self.load_settings();
        let cfg = SyncConfig {
            url: s.sync_url,
            lan_url: s.sync_lan_url,
            device_id: self.sync_device_id(),
            include_private,
        };
        let since = get_head_seq(self.conn());
        let mut outbox = load_outbox(self.conn(), 201).unwrap_or_default();
        let has_more_outbox = outbox.len() > 200;
        if has_more_outbox {
            outbox.truncate(200);
        }
        let dirty = get_dirty_ops(self.conn());
        // Never upload a compacted snapshot on an intermediate batch while more outbox deltas remain.
        let want_snapshot = !has_more_outbox && (force_snapshot || dirty >= 25);
        let snapshot = if want_snapshot {
            export_snapshot(self.conn(), include_private, installed_pkgs, now_ms()).ok()
        } else {
            None
        };
        (cfg, since, outbox, snapshot)
    }

    pub fn export_sync_snapshot(
        &self,
        include_private: bool,
        installed_pkgs: Vec<String>,
    ) -> rusqlite::Result<SnapshotPayload> {
        export_snapshot(self.conn(), include_private, installed_pkgs, now_ms())
    }

    pub fn apply_sync_result(
        &self,
        snapshot: Option<&SnapshotPayload>,
        deltas: &[SyncOp],
        include_private: bool,
        acked_outbox_ids: &[i64],
        new_head_seq: i64,
        uploaded_snapshot: bool,
    ) -> rusqlite::Result<ApplyReport> {
        apply_remote(
            self.conn(),
            snapshot,
            deltas,
            include_private,
            acked_outbox_ids,
            new_head_seq,
            uploaded_snapshot,
        )
    }
}
