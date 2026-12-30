//! Pure-Rust Mihon / Tachiyomi `.tachibk` (gzip-compressed Protobuf) backup restore & export.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::Path;

use flate2::Compression;
use flate2::write::GzEncoder;
use rusqlite::params;

use crate::db::{BACK_CATALOG_AGE_MS, MangaDb};
use crate::model::{BackupStats, MangaItem};

#[path = "backup_wire.rs"]
mod wire;
#[path = "backup_sign_ins.rs"]
mod sign_ins;

use sign_ins::{sign_ins_in, write_sign_ins};
#[cfg(test)]
use sign_ins::{holo_sign_ins, read_mihon_sign_ins};
use wire::{
    EMPTY_BACKUP, NOT_A_BACKUP, as_str, decode_tachibk, for_each_field, le_f32, read_tachibk_clean, read_varint,
    write_bytes, write_f32, write_i64, write_str, write_str_always, write_tag, write_varint,
};

#[derive(Default)]
struct PbChapter {
    url: String,
    name: String,
    scanlator: String,
    read: bool,
    last_page_read: i32,
    date_fetch: i64,
    date_upload: i64,
    chapter_number: f32,
    source_order: i64,
    position_ms: i64,
    duration_ms: i64,
}

#[derive(Default)]
struct PbHistory {
    url: String,
    last_read: i64,
    read_duration: i64,
}

#[derive(Default)]
struct PbManga {
    source_id: i64,
    url: String,
    title: String,
    artist: String,
    author: String,
    description: String,
    genres: Vec<String>,
    status: i32,
    thumbnail_url: String,
    date_added: i64,
    favorite: bool,
    categories: Vec<i64>,
    chapters: Vec<PbChapter>,
    history: Vec<PbHistory>,
    tracks: Vec<crate::model::TrackLink>,
    kind: i32,
    /// From Aniyomi's anime list: its categories are Aniyomi's anime categories.
    aniyomi_anime: bool,
}

/// Top-level field holding Holo's anime entries (same layout as a manga entry). Mihon
/// and TachiyomiSY skip fields they do not know, so manga restores there unchanged.
const HOLO_ANIME: u32 = 1000;
/// Top-level mark on a backup of the private library, so a computer restoring it through
/// the plain "Restore backup" sends it behind the lock instead of into the open library.
const HOLO_PRIVATE: u32 = 1001;
/// Every extension list, as Holo keeps it (address and name). Field 106 only carries lists
/// whose website and signing key are known, because Mihon rejects the file otherwise.
const HOLO_REPOS: u32 = 1002;
/// One signed-in list site (Holo only, written only when the person asks).
const HOLO_SIGN_INS: u32 = 1003;
/// A tracking link of an anime entry, with its episode offset inside (field 1000 of the link).
/// Aniyomi keeps anime links in field 18 like Mihon, which Holo writes too; this field is the
/// same link with the offset, which Aniyomi skips.
const HOLO_ANIME_LINKS: u32 = 1010;
/// The episode offset inside a link in `HOLO_ANIME_LINKS`.
const LINK_EPISODE_OFFSET: u32 = 1000;
/// Episode fields inside an anime entry's chapter message.
const EP_POSITION: u32 = 1000;
const EP_DURATION: u32 = 1001;
/// Holo's media kind inside a `PbManga` entry (0 = Manga, 1 = Anime, 2 = Novel).
/// Mihon/TachiyomiSY skip unknown field numbers so backups stay backward-compatible.
const HOLO_MEDIA_KIND: u32 = 1000;
/// Compact Holo usage daily & habit records (Mihon skips fields >= 1000).
const HOLO_USAGE_DAILY: u32 = 1020;
const HOLO_USAGE_HABIT: u32 = 1021;

struct PbCategory {
    name: String,
    order: i64,
    /// One of Aniyomi's anime categories (its own list, numbered from 0 like the manga one).
    anime: bool,
}

/// Aniyomi's backup comes in two layouts. The new one (what released Aniyomi writes) has its
/// "old layout" mark (500) set to false, anime in 501, anime categories in 502, anime sources
/// in 503, manga lists in 106 and anime lists in 505. The old one has anime in 3, anime
/// categories in 4, anime sources in 103, installed extensions in 106, anime lists in 107 and
/// manga lists in 108. Aniyomi takes the old one when the mark is missing or true and a 103
/// list is there, so Holo writes the mark and no 103 list.
/// Episodes keep the spot and length in milliseconds, in fields named "seconds".
const ANIYOMI_ANIME: [u32; 2] = [501, 3];
const ANIYOMI_ANIME_CATEGORIES: [u32; 2] = [502, 4];
const ANIYOMI_ANIME_SOURCES: [u32; 2] = [503, 103];
const ANIYOMI_OLD_LAYOUT: u32 = 500;
/// Where Aniyomi keeps anime lists: new layout, old layout.
const ANIYOMI_ANIME_LISTS: [u32; 2] = [505, 107];
/// Where the old Aniyomi layout keeps manga lists (the new one uses Mihon's 106).
const ANIYOMI_OLD_MANGA_LISTS: u32 = 108;

struct PbSource {
    source_id: i64,
    name: String,
}

struct PbRepo {
    url: String,
    name: String,
    /// From field 106: what Mihon keeps about the list.
    meta: Option<crate::model::RepoMeta>,
    /// Which sides the list serves, as `MangaDb::set_repo_sides` stores them; 0 not known.
    sides: i64,
}

struct ParsedBackup {
    mangas: Vec<PbManga>,
    categories: Vec<PbCategory>,
    sources: Vec<PbSource>,
    repos: Vec<PbRepo>,
    usage_daily: Vec<crate::stats::UsageDailyExport>,
    usage_habits: Vec<crate::stats::UsageHabitExport>,
    marked_private: bool,
}

fn parse_chapter(buf: &[u8], aniyomi_episode: bool) -> PbChapter {
    let mut ch = PbChapter { chapter_number: -1.0, ..Default::default() };
    for_each_field(buf, |fn_num, wt, v, b| match (fn_num, wt) {
        (1, 2) => ch.url = as_str(b),
        (2, 2) => ch.name = as_str(b),
        (3, 2) => ch.scanlator = as_str(b),
        (4, 0) => ch.read = v != 0,
        // Aniyomi's "lastSecondSeen" / "totalSeconds" hold milliseconds.
        (6, 0) if aniyomi_episode => ch.position_ms = v as i64,
        (16, 0) if aniyomi_episode => ch.duration_ms = v as i64,
        (6, 0) => ch.last_page_read = v as i32,
        (7, 0) => ch.date_fetch = v as i64,
        (8, 0) => ch.date_upload = v as i64,
        (9, 5) if b.len() == 4 => ch.chapter_number = le_f32(b),
        (10, 0) => ch.source_order = v as i64,
        (EP_POSITION, 0) => ch.position_ms = v as i64,
        (EP_DURATION, 0) => ch.duration_ms = v as i64,
        _ => {}
    });
    ch
}

fn parse_history(buf: &[u8]) -> PbHistory {
    let mut h = PbHistory::default();
    for_each_field(buf, |fn_num, wt, v, b| match (fn_num, wt) {
        (1, 2) => h.url = as_str(b),
        (2, 0) => h.last_read = v as i64,
        (3, 0) => h.read_duration = v as i64,
        _ => {}
    });
    h
}

/// One tracking link as Mihon writes it (BackupTracking). The remote id is in field 100, or in
/// the old field 3 when 100 is not there.
fn parse_track(buf: &[u8]) -> crate::model::TrackLink {
    let mut t = crate::model::TrackLink::default();
    let mut old_remote = 0i64;
    for_each_field(buf, |fn_num, wt, v, b| match (fn_num, wt) {
        (1, 0) => t.tracker_id = v as i32,
        (2, 0) => t.library_id = v as i64,
        (3, 0) => old_remote = v as i32 as i64,
        (4, 2) => t.tracking_url = as_str(b),
        (5, 2) => t.title = as_str(b),
        (6, 5) if b.len() == 4 => t.last_chapter_read = le_f32(b),
        (7, 0) => t.total_chapters = v as i32,
        (8, 5) if b.len() == 4 => t.score = le_f32(b),
        (9, 0) => t.status = v as i32,
        (10, 0) => t.start_date = v as i64,
        (11, 0) => t.finish_date = v as i64,
        (12, 0) => t.private = v != 0,
        (100, 0) => t.remote_id = v as i64,
        // Holo's own: only in an anime entry's `HOLO_ANIME_LINKS`.
        (LINK_EPISODE_OFFSET, 0) => t.episode_offset = v as i32,
        _ => {}
    });
    if t.remote_id == 0 {
        t.remote_id = old_remote;
    }
    t
}

fn write_track(t: &crate::model::TrackLink) -> Vec<u8> {
    let mut b = Vec::new();
    // Mihon has no default for these two, so they are always written.
    write_tag(&mut b, 1, 0);
    write_varint(&mut b, t.tracker_id as i64 as u64);
    write_tag(&mut b, 2, 0);
    write_varint(&mut b, t.library_id as u64);
    write_str(&mut b, 4, &t.tracking_url);
    write_str(&mut b, 5, &t.title);
    if t.last_chapter_read != 0.0 {
        write_f32(&mut b, 6, t.last_chapter_read);
    }
    write_i64(&mut b, 7, t.total_chapters as i64);
    if t.score != 0.0 {
        write_f32(&mut b, 8, t.score);
    }
    write_i64(&mut b, 9, t.status as i64);
    write_i64(&mut b, 10, t.start_date);
    write_i64(&mut b, 11, t.finish_date);
    write_i64(&mut b, 12, t.private as i64);
    write_i64(&mut b, 100, t.remote_id);
    b
}

fn parse_manga(buf: &[u8], aniyomi_anime: bool) -> PbManga {
    let mut m = PbManga { favorite: true, aniyomi_anime, kind: aniyomi_anime as i32, ..Default::default() };
    let mut holo_links = Vec::new();
    for_each_field(buf, |fn_num, wt, v, b| match (fn_num, wt) {
        (1, 0) => m.source_id = v as i64,
        (2, 2) => m.url = as_str(b),
        (3, 2) => m.title = as_str(b),
        (4, 2) => m.artist = as_str(b),
        (5, 2) => m.author = as_str(b),
        (6, 2) => m.description = as_str(b),
        (7, 2) => m.genres.push(as_str(b)),
        (8, 0) => m.status = v as i32,
        (9, 2) => m.thumbnail_url = as_str(b),
        (13, 0) => m.date_added = v as i64,
        (16, 2) => m.chapters.push(parse_chapter(b, aniyomi_anime)),
        (17, 0) => m.categories.push(v as i64),
        (17, 2) => {
            // Packed repeated varint categories
            let mut p = 0usize;
            while let Some(c) = read_varint(b, &mut p) {
                m.categories.push(c as i64);
            }
        }
        (100, 0) => m.favorite = v != 0,
        // Mihon's field, and Aniyomi's too: its anime links use the same layout and ids.
        (18, 2) => m.tracks.push(parse_track(b)),
        (HOLO_ANIME_LINKS, 2) if aniyomi_anime => holo_links.push(parse_track(b)),
        (HOLO_MEDIA_KIND, 0) if !aniyomi_anime => m.kind = v as i32,
        (104, 2) => m.history.push(parse_history(b)),
        _ => {}
    });
    // Holo's own copy of an anime link carries the offset, so it stands in for the same
    // tracker's link in field 18 (written by Aniyomi, or by Holo as it did before).
    for h in holo_links {
        m.tracks.retain(|t| t.tracker_id != h.tracker_id);
        m.tracks.push(h);
    }
    m
}

fn parse_backup_pb(pb: &[u8]) -> Result<ParsedBackup, String> {
    let mut parsed = ParsedBackup {
        mangas: Vec::new(),
        categories: Vec::new(),
        sources: Vec::new(),
        repos: Vec::new(),
        usage_daily: Vec::new(),
        usage_habits: Vec::new(),
        marked_private: false,
    };

    // Released Aniyomi's own test for its old layout; Holo's own files carry HOLO_REPOS and
    // are never the old layout.
    let (mut old_mark, mut has_103, mut holo_file) = (true, false, false);
    for_each_field(pb, |fn_num, wt, v, _| match (fn_num, wt) {
        (ANIYOMI_OLD_LAYOUT, 0) => old_mark = v != 0,
        (103, 2) => has_103 = true,
        (HOLO_REPOS, 2) => holo_file = true,
        _ => {}
    });
    let old_aniyomi = old_mark && has_103 && !holo_file;
    let (manga_lists, anime_lists) = if old_aniyomi {
        (ANIYOMI_OLD_MANGA_LISTS, ANIYOMI_ANIME_LISTS[1])
    } else {
        (106, ANIYOMI_ANIME_LISTS[0])
    };

    for_each_field(pb, |fn_num, wt, v, b| match (fn_num, wt) {
        (HOLO_PRIVATE, 0) => parsed.marked_private = v == 1,
        (HOLO_USAGE_DAILY, 2) => {
            let mut u = crate::stats::UsageDailyExport {
                device_uuid: String::new(),
                device_name: String::new(),
                day_id: 0,
                source_id: 0,
                manga_url: String::new(),
                dur_s: 0,
                units: 0,
                pages: 0,
            };
            for_each_field(b, |ufn, uwt, uv, ub| match (ufn, uwt) {
                (1, 2) => u.device_uuid = as_str(ub),
                (2, 0) => u.day_id = uv as i64,
                (3, 0) => u.source_id = uv as i64,
                (4, 2) => u.manga_url = as_str(ub),
                (5, 0) => u.dur_s = uv as i64,
                (6, 0) => u.units = uv as i64,
                (7, 0) => u.pages = uv as i64,
                (8, 2) => u.device_name = as_str(ub),
                _ => {}
            });
            if !u.manga_url.is_empty() && (u.dur_s > 0 || u.units > 0 || u.pages > 0) {
                parsed.usage_daily.push(u);
            }
        }
        (HOLO_USAGE_HABIT, 2) => {
            let mut h = crate::stats::UsageHabitExport { device_uuid: String::new(), slot: 0, dur_s: 0 };
            for_each_field(b, |hfn, hwt, hv, hb| match (hfn, hwt) {
                (1, 2) => h.device_uuid = as_str(hb),
                (2, 0) => h.slot = hv as i64,
                (3, 0) => h.dur_s = hv as i64,
                _ => {}
            });
            if h.dur_s > 0 {
                parsed.usage_habits.push(h);
            }
        }
        (n, 2) if n == 1 || n == HOLO_ANIME || ANIYOMI_ANIME.contains(&n) => {
            let mut m = parse_manga(b, ANIYOMI_ANIME.contains(&n));
            if fn_num == HOLO_ANIME {
                m.kind = 1;
            }
            if !m.url.is_empty() && !m.title.is_empty() {
                parsed.mangas.push(m);
            }
        }
        (n, 2) if n == 2 || ANIYOMI_ANIME_CATEGORIES.contains(&n) => {
            let (mut name, mut order) = (String::new(), 0i64);
            for_each_field(b, |cfn, cwt, cv, cb| match (cfn, cwt) {
                (1, 2) => name = as_str(cb),
                (2, 0) => order = cv as i64,
                _ => {}
            });
            if !name.is_empty() {
                parsed.categories.push(PbCategory { name, order, anime: n != 2 });
            }
        }
        (n, 2) if n == 101 || ANIYOMI_ANIME_SOURCES.contains(&n) => {
            let (mut name, mut source_id) = (String::new(), 0i64);
            for_each_field(b, |sfn, swt, sv, sb| match (sfn, swt) {
                (1, 2) => name = as_str(sb),
                (2, 0) => source_id = sv as i64,
                _ => {}
            });
            if !name.is_empty() && source_id != 0 {
                parsed.sources.push(PbSource { source_id, name });
            }
        }
        (n, 2) if n == manga_lists || n == anime_lists || n == HOLO_REPOS => {
            let (mut url, mut name) = (String::new(), String::new());
            let mut meta = crate::model::RepoMeta::default();
            let mut sides = 0i64;
            for_each_field(b, |rfn, rwt, rv, rb| match (rfn, rwt) {
                (1, 2) => url = as_str(rb),
                (2, 2) => name = as_str(rb),
                (3, 2) => meta.short_name = as_str(rb),
                (3, 0) if n == HOLO_REPOS => sides = rv as i64,
                (4, 2) => meta.website = as_str(rb),
                (5, 2) => meta.signing_key = as_str(rb),
                _ => {}
            });
            if n != HOLO_REPOS {
                // Mihon writes the list's folder; Aniyomi's anime lists name its repo.json.
                url = crate::model::repo_base(&url).to_string();
                sides = if n == anime_lists { 2 } else { 1 };
            }
            if !url.is_empty() {
                if n != HOLO_REPOS && !meta.signing_key.is_empty() {
                    meta.name = name.clone();
                }
                let meta = (!meta.signing_key.is_empty()).then_some(meta);
                parsed.repos.push(PbRepo { url, name, meta, sides });
            }
        }
        _ => {}
    });

    if parsed.mangas.is_empty() && parsed.categories.is_empty() && parsed.sources.is_empty() && parsed.repos.is_empty() {
        return Err(if parsed.marked_private { EMPTY_BACKUP } else { NOT_A_BACKUP }.into());
    }
    Ok(parsed)
}

/// Restores a real Mihon / Tachiyomi `.tachibk` (or `.proto.gz`) backup file directly into SQLite
/// inside a single atomic transaction (Normal Library).
pub fn restore_tachibk_file(db: &mut MangaDb, path: &Path) -> Result<BackupStats, String> {
    restore_tachibk_file_to(db, path, false)
}

/// Restores a `.tachibk` backup file into either Normal (`to_private = false`) or Private (`to_private = true`) Library.
pub fn restore_tachibk_file_to(db: &mut MangaDb, path: &Path, to_private: bool) -> Result<BackupStats, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read backup: {e}"))?;
    restore_tachibk_bytes_to(db, &bytes, to_private)
}

pub fn restore_tachibk_bytes(db: &mut MangaDb, raw: &[u8]) -> Result<BackupStats, String> {
    restore_tachibk_bytes_to(db, raw, false)
}

pub fn restore_tachibk_bytes_to(db: &mut MangaDb, raw: &[u8], to_private: bool) -> Result<BackupStats, String> {
    let pb = decode_tachibk(raw)?;
    let mut parsed = parse_backup_pb(&pb)?;

    let local_dir = db.load_settings().local_dir;
    for m in parsed.mangas.iter_mut().filter(|m| m.source_id == crate::model::LOCAL_SOURCE_ID) {
        rebase_local(m, &local_dir);
    }
    apply_backup_tx(db, &parsed, to_private)
}

fn apply_backup_tx(db: &mut MangaDb, parsed: &ParsedBackup, to_private: bool) -> Result<BackupStats, String> {
    let mut stats = BackupStats::default();
    let tx = db.conn_mut().transaction().map_err(|e| e.to_string())?;

    // 1. Categories: map backup `order` -> DB `id` (kept isolated from Normal categories on Private restore)
    let mut cat_order_to_id: HashMap<i64, i64> = HashMap::new();
    let mut anime_cat_order_to_id: HashMap<i64, i64> = HashMap::new();
    if !to_private {
        for cat in &parsed.categories {
            tx.execute(
                "INSERT OR IGNORE INTO categories (name, sort_order) VALUES (?1, ?2)",
                params![cat.name, cat.order as i32],
            )
            .map_err(|e| e.to_string())?;
            let _ = tx.execute("DELETE FROM sync_tombstones WHERE kind = 'category' AND key = ?1", params![cat.name]);
            if let Ok(id) = tx.query_row("SELECT id FROM categories WHERE name = ?1", params![cat.name], |r| r.get::<_, i64>(0)) {
                if cat.anime { &mut anime_cat_order_to_id } else { &mut cat_order_to_id }.insert(cat.order, id);
                stats.category_count += 1;
            }
        }
    }

    // 2. Source names (so Browse -> Migrate & Manga Detail show real names even before installing extensions)
    for src in &parsed.sources {
        let _ = tx.execute(
            "INSERT OR REPLACE INTO backup_sources (source_id, name) VALUES (?1, ?2)",
            params![src.source_id, src.name],
        );
    }

    // 3. Extension repos: one per folder, whichever field and spelling it came in (Holo's own
    //    copy of the address first), and never a second copy of a list already added.
    let mut bases: HashSet<String> = HashSet::new();
    if let Ok(mut stmt) = tx.prepare("SELECT url FROM repos") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            bases.extend(rows.flatten().map(|u| crate::model::repo_base(&u).to_string()));
        }
    }
    let ordered = parsed.repos.iter().filter(|r| r.meta.is_none()).chain(parsed.repos.iter().filter(|r| r.meta.is_some()));
    for repo in ordered {
        let clean = repo.url.trim().trim_end_matches('/');
        let base = crate::model::repo_base(clean).to_string();
        if bases.insert(base.clone()) {
            let _ = tx.execute("INSERT OR REPLACE INTO repos (url, name, sides) VALUES (?1, ?2, ?3)", params![clean, repo.name, repo.sides]);
            let _ = tx.execute("DELETE FROM sync_tombstones WHERE kind = 'repo' AND key = ?1", params![clean]);
            stats.repo_count += 1;
        } else if repo.sides != 0 {
            let _ = tx.execute("UPDATE repos SET sides = sides | ?1 WHERE url = ?2 AND sides = 0", params![repo.sides, clean]);
        }
        if let Some(m) = &repo.meta {
            let _ = tx.execute(
                "INSERT OR REPLACE INTO repo_meta (base, name, short_name, website, signing_key) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![base, m.name, m.short_name, m.website, m.signing_key],
            );
        }
    }

    // 4. Manga + Chapters + History + Usage
    let mihon_dur_by_day_manga = apply_manga_and_chapters(
        &tx,
        &parsed.mangas,
        to_private,
        &cat_order_to_id,
        &anime_cat_order_to_id,
        parsed.usage_daily.is_empty(),
        &mut stats,
    )?;
    if !to_private {
        apply_usage_tx(&tx, &parsed.usage_daily, &parsed.usage_habits, &mihon_dur_by_day_manga)?;
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(stats)
}

fn apply_manga_and_chapters(
    tx: &rusqlite::Transaction<'_>,
    mangas: &[PbManga],
    to_private: bool,
    cat_order_to_id: &HashMap<i64, i64>,
    anime_cat_order_to_id: &HashMap<i64, i64>,
    collect_mihon_dur: bool,
    stats: &mut BackupStats,
) -> Result<HashMap<(i64, i64), i64>, String> {
    let restore_now_ms = crate::db_sync::now_ms();
    let mut upsert_manga = tx
        .prepare_cached(
            "INSERT INTO manga (source_id, url, title, author, artist, description, genre, status, thumbnail_url, in_library, is_private, category_id, date_added, kind, last_updated, library_updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(source_id, url) DO UPDATE SET
               title = CASE WHEN excluded.title != '' THEN excluded.title ELSE manga.title END,
               author = CASE WHEN excluded.author != '' THEN excluded.author ELSE manga.author END,
               artist = CASE WHEN excluded.artist != '' THEN excluded.artist ELSE manga.artist END,
               description = CASE WHEN excluded.description != '' THEN excluded.description ELSE manga.description END,
               genre = CASE WHEN excluded.genre != '' THEN excluded.genre ELSE manga.genre END,
               status = CASE WHEN excluded.status != 0 THEN excluded.status ELSE manga.status END,
               thumbnail_url = CASE WHEN excluded.thumbnail_url != '' THEN excluded.thumbnail_url ELSE manga.thumbnail_url END,
               in_library = MAX(manga.in_library, excluded.in_library),
               is_private = CASE WHEN excluded.is_private != 0 THEN 1 ELSE manga.is_private END,
               category_id = CASE WHEN excluded.category_id != 0 THEN excluded.category_id ELSE manga.category_id END,
               date_added = CASE WHEN excluded.date_added != 0 THEN excluded.date_added ELSE manga.date_added END,
               last_updated = MAX(manga.last_updated, excluded.last_updated),
               library_updated_ms = CASE WHEN excluded.in_library != 0 THEN MAX(manga.library_updated_ms, excluded.library_updated_ms) ELSE manga.library_updated_ms END",
        )
        .map_err(|e| e.to_string())?;
    let mut get_manga_id = tx
        .prepare_cached("SELECT id FROM manga WHERE source_id = ?1 AND url = ?2")
        .map_err(|e| e.to_string())?;
    let mut upsert_chapter = tx
        .prepare_cached(
            "INSERT INTO chapters (manga_id, url, name, scanlator, chapter_number, date_upload, date_fetch, read, last_page_read, source_order, position_ms, duration_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(manga_id, url) DO UPDATE SET
               read = MAX(chapters.read, excluded.read),
               last_page_read = MAX(chapters.last_page_read, excluded.last_page_read),
               position_ms = MAX(chapters.position_ms, excluded.position_ms),
               duration_ms = MAX(chapters.duration_ms, excluded.duration_ms),
               chapter_number = excluded.chapter_number,
               date_upload = excluded.date_upload,
               source_order = excluded.source_order",
        )
        .map_err(|e| e.to_string())?;
    let mut get_ch_id = tx
        .prepare_cached("SELECT id FROM chapters WHERE manga_id = ?1 AND url = ?2")
        .map_err(|e| e.to_string())?;
    let mut upsert_hist = tx
        .prepare_cached(
            "INSERT INTO history (chapter_id, manga_id, last_read_ms, read_duration_ms) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(chapter_id) DO UPDATE SET
               last_read_ms = MAX(history.last_read_ms, excluded.last_read_ms),
               read_duration_ms = MAX(history.read_duration_ms, excluded.read_duration_ms)",
        )
        .map_err(|e| e.to_string())?;
    let mut mihon_dur_by_day_manga: HashMap<(i64, i64), i64> = HashMap::new();

    for m in mangas {
        // Backups (e.g. TachiyomiSY) include thousands of non-library viewed/history entries
        // (`favorite = false`). Never import non-library history entries into Private Library
        // or let them overwrite existing Normal Library items on source/url collision.
        if to_private && !m.favorite {
            continue;
        }
        let cat_id = if to_private {
            0
        } else {
            let map = if m.aniyomi_anime { anime_cat_order_to_id } else { cat_order_to_id };
            m.categories.first().and_then(|ord| map.get(ord).copied()).unwrap_or(0)
        };
        let genre = m.genres.join(", ");
        // If the backup already carries this title's chapters, record a non-zero baseline
        // `last_updated` so the very first update check on the new device detects newly
        // released chapters instead of swallowing them as an initial back-catalog fetch.
        let restored_last_updated = if m.chapters.is_empty() {
            0
        } else {
            m.chapters
                .iter()
                .flat_map(|c| [c.date_fetch, c.date_upload])
                .chain(std::iter::once(m.date_added))
                .max()
                .unwrap_or(0)
                .max(1)
        };
        upsert_manga
            .execute(params![
                m.source_id,
                m.url,
                m.title,
                m.author,
                m.artist,
                m.description,
                genre,
                m.status,
                m.thumbnail_url,
                i32::from(m.favorite),
                i32::from(to_private),
                cat_id,
                m.date_added,
                m.kind,
                restored_last_updated,
                if m.favorite { restore_now_ms } else { 0 },
            ])
            .map_err(|e| e.to_string())?;
        if m.favorite {
            let mk = format!("{}:{}", m.source_id, m.url);
            let _ = tx.execute("DELETE FROM sync_tombstones WHERE kind = 'manga' AND key = ?1", params![mk]);
        }
        let manga_id: i64 = get_manga_id
            .query_row(params![m.source_id, m.url], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if to_private {
            let _ = tx.execute("DELETE FROM history WHERE manga_id = ?1", params![manga_id]);
        }
        // Only count actual library titles (`favorite == true`), not thousands of
        // non-library browsing/history rows included in Mihon/TachiyomiSY backups.
        if m.favorite {
            if m.kind == 1 {
                stats.anime_count += 1;
            } else {
                stats.manga_count += 1;
            }
        }
        // Links the title lacks are added and the ones it has only go further along; none is
        // lowered or removed, and the offset and sync time kept here stay. Nothing is sent.
        if !m.tracks.is_empty() {
            holo_track::store::merge_links(tx, manga_id, &m.tracks).map_err(|e| e.to_string())?;
        }

        // A backup leaves out a position of 0, which is the newest chapter. Only when no
        // chapter has a position at all does the backup's own list order stand in.
        let has_positions = m.chapters.iter().any(|c| c.source_order != 0);
        for (i, ch) in m.chapters.iter().enumerate() {
            if ch.url.is_empty() {
                continue;
            }
            let ord = if has_positions { ch.source_order } else { i as i64 };
            let clean_date_fetch = if ch.date_fetch > 0
                && ch.date_upload > 0
                && ch.date_fetch.saturating_sub(ch.date_upload) > BACK_CATALOG_AGE_MS
            {
                0
            } else {
                ch.date_fetch
            };
            upsert_chapter
                .execute(params![
                    manga_id,
                    ch.url,
                    ch.name,
                    ch.scanlator,
                    ch.chapter_number,
                    ch.date_upload,
                    clean_date_fetch,
                    i32::from(ch.read),
                    ch.last_page_read,
                    ord,
                    ch.position_ms,
                    ch.duration_ms,
                ])
                .map_err(|e| e.to_string())?;
            stats.chapter_count += 1;
        }

        if !to_private {
            for h in &m.history {
                if h.url.is_empty() || h.last_read <= 0 {
                    continue;
                }
                let dur_ms = h.read_duration.max(0);
                if let Ok(ch_id) = get_ch_id.query_row(params![manga_id, h.url], |r| r.get::<_, i64>(0)) {
                    let _ = upsert_hist.execute(params![ch_id, manga_id, h.last_read, dur_ms]);
                    stats.history_count += 1;
                }
                if dur_ms > 0 && collect_mihon_dur {
                    let day_id = h.last_read.div_euclid(86_400_000);
                    let dur_s = (dur_ms + 500) / 1000;
                    if dur_s > 0 {
                        *mihon_dur_by_day_manga.entry((day_id, manga_id)).or_insert(0) += dur_s;
                    }
                }
            }
        }
    }
    Ok(mihon_dur_by_day_manga)
}

fn apply_usage_tx(
    tx: &rusqlite::Transaction<'_>,
    usage_daily: &[crate::stats::UsageDailyExport],
    usage_habits: &[crate::stats::UsageHabitExport],
    mihon_dur_by_day_manga: &HashMap<(i64, i64), i64>,
) -> Result<(), String> {
    let mut get_manga_id = tx
        .prepare_cached("SELECT id FROM manga WHERE source_id = ?1 AND url = ?2")
        .map_err(|e| e.to_string())?;
    let ensure_dev = |uuid: &str, name: &str| -> Option<i64> {
        let clean = if uuid.trim().is_empty() { "local" } else { uuid.trim() };
        let clean_name = name.trim();
        let _ = tx.execute(
            "INSERT INTO usage_devices (uuid, name) VALUES (?1, ?2)
             ON CONFLICT(uuid) DO UPDATE SET
               name = CASE WHEN excluded.name != '' THEN excluded.name ELSE usage_devices.name END",
            params![clean, clean_name],
        );
        tx.query_row("SELECT id FROM usage_devices WHERE uuid = ?1", params![clean], |r| r.get(0)).ok()
    };
    if !usage_daily.is_empty() {
        for u in usage_daily {
            if let Ok(mid) = get_manga_id.query_row(params![u.source_id, u.manga_url], |r| r.get::<_, i64>(0)) {
                if let Some(dev_id) = ensure_dev(&u.device_uuid, &u.device_name) {
                    let _ = tx.execute(
                        "INSERT INTO usage_daily (day_id, manga_id, dev_id, dur_s, units, pages)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                         ON CONFLICT(day_id, manga_id, dev_id) DO UPDATE SET
                           dur_s = MAX(dur_s, excluded.dur_s),
                           units = MAX(units, excluded.units),
                           pages = MAX(pages, excluded.pages)",
                        params![u.day_id, mid, dev_id, u.dur_s.max(0), u.units.max(0), u.pages.max(0)],
                    );
                }
            }
        }
    } else if !mihon_dur_by_day_manga.is_empty() {
        if let Some(dev_id) = ensure_dev("mihon-import", "Mihon import") {
            for (&(day_id, mid), &dur_s) in mihon_dur_by_day_manga {
                let _ = tx.execute(
                    "INSERT INTO usage_daily (day_id, manga_id, dev_id, dur_s, units, pages)
                     VALUES (?1, ?2, ?3, ?4, 0, 0)
                     ON CONFLICT(day_id, manga_id, dev_id) DO UPDATE SET
                       dur_s = MAX(dur_s, excluded.dur_s)",
                    params![day_id, mid, dev_id, dur_s],
                );
            }
        }
    }
    for h in usage_habits {
        if let Some(dev_id) = ensure_dev(&h.device_uuid, "") {
            let _ = tx.execute(
                "INSERT INTO usage_habits (dev_id, slot, dur_s)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(dev_id, slot) DO UPDATE SET
                   dur_s = MAX(dur_s, excluded.dur_s)",
                params![dev_id, h.slot, h.dur_s.max(0)],
            );
        }
    }
    Ok(())
}

/// A local manga named by a folder this device doesn't have (a backup from the phone, from
/// Windows, or Mihon's bare folder name) moves to the folder of the same name under this
/// device's local manga folder, with its chapters, history and cover, when that folder is here.
fn rebase_local(m: &mut PbManga, local_dir: &str) {
    if local_dir.is_empty() || Path::new(&m.url).is_absolute() && Path::new(&m.url).exists() {
        return;
    }
    let is_sep = |c: char| c == '/' || c == '\\';
    let old = m.url.trim_end_matches(is_sep).to_string();
    let Some(name) = old.rsplit(is_sep).next().filter(|n| !n.is_empty()) else { return };
    let folder = Path::new(local_dir).join(name);
    if !folder.is_dir() {
        return;
    }
    let moved = |url: &str| -> Option<String> {
        let rest = url.strip_prefix(old.as_str())?;
        if !rest.is_empty() && !rest.starts_with(is_sep) {
            return None; // "One Piece 2" is not inside "One Piece"
        }
        let mut p = folder.clone();
        p.extend(rest.split(is_sep).filter(|s| !s.is_empty()));
        Some(p.to_string_lossy().into_owned())
    };
    m.url = folder.to_string_lossy().into_owned();
    if let Some(t) = moved(&m.thumbnail_url) {
        m.thumbnail_url = t;
    }
    for ch in &mut m.chapters {
        if let Some(u) = moved(&ch.url) {
            ch.url = u;
        }
    }
    for h in &mut m.history {
        if let Some(u) = moved(&h.url) {
            h.url = u;
        }
    }
}

pub fn backup_bytes_is_private(raw: &[u8]) -> bool {
    let Ok(pb) = decode_tachibk(raw) else { return false };
    let mut private = false;
    for_each_field(&pb, |fn_num, wt, v, _| {
        if fn_num == HOLO_PRIVATE && wt == 0 && v == 1 {
            private = true;
        }
    });
    private
}

/// True for a backup made from the private library (one made by this app since the mark
/// was added). Anything unreadable counts as not private.
pub fn backup_file_is_private(path: &Path) -> bool {
    let Some(pb) = read_tachibk_clean(path) else { return false };
    let mut private = false;
    for_each_field(&pb, |fn_num, wt, v, _| {
        if fn_num == HOLO_PRIVATE && wt == 0 && v == 1 {
            private = true;
        }
    });
    private
}

/// Inspects a `.tachibk` file without mutating the database, returning
/// `(favorite_manga_count, favorite_anime_count, marked_private)`.
pub fn inspect_tachibk_file(path: &Path) -> Result<(usize, usize, bool), String> {
    let raw = std::fs::read(path).map_err(|e| format!("Cannot read backup: {e}"))?;
    let pb = decode_tachibk(&raw)?;
    let parsed = parse_backup_pb(&pb)?;
    let mut manga = 0usize;
    let mut anime = 0usize;
    for m in &parsed.mangas {
        if !m.favorite {
            continue;
        }
        if m.kind == 1 {
            anime += 1;
        } else {
            manga += 1;
        }
    }
    Ok((manga, anime, parsed.marked_private))
}

/// Exports either the Normal (`is_private = false`) or Private (`is_private = true`) Library
/// into a valid Mihon-compatible gzip-protobuf `.tachibk` file.
pub fn create_tachibk_file(db: &MangaDb, path: &Path) -> Result<BackupStats, String> {
    create_tachibk_file_filtered(db, path, false)
}

pub fn create_tachibk_file_filtered(db: &MangaDb, path: &Path, is_private: bool) -> Result<BackupStats, String> {
    create_tachibk_file_with(db, path, is_private, &[])
}

/// The automatic backup of the phone: opens the database at `db_path`, and carries the list
/// sign-ins kept beside it only when the person turned that on (the setting is read from the
/// database now, so a change made a moment ago counts).
pub fn write_auto_backup(db_path: &Path, out: &Path) -> Result<BackupStats, String> {
    let db = MangaDb::open(db_path).map_err(|e| e.to_string())?;
    let sign_ins = match db_path.parent() {
        Some(dir) if db.load_settings().tracking_backup_sign_ins => holo_track::accounts::load_accounts(dir),
        _ => Vec::new(),
    };
    create_tachibk_file_with(&db, out, false, &sign_ins)
}

/// The list sign-ins a backup file brings: a Holo file's own (none unless the person asked for
/// them when it was made), or a Mihon file's where that site allows it. Anything unreadable gives none. No token is ever logged.
pub fn backup_sign_ins(path: &Path) -> Vec<holo_track::accounts::Account> {
    read_tachibk_clean(path).map(|pb| sign_ins_in(&pb)).unwrap_or_default()
}

/// Builds gzip-protobuf `.tachibk` backup bytes in memory.
/// When `compact` is true (for fast offline animated QR migration), keeps all library titles
/// (with covers, categories, tracker links, and extension repos) while stripping chapters,
/// reading history, long descriptions, genres, and usage stats to minimize QR shard count.
pub fn create_tachibk_bytes_with(
    db: &MangaDb,
    is_private: bool,
    sign_ins: &[holo_track::accounts::Account],
    compact: bool,
) -> Result<(Vec<u8>, BackupStats), String> {
    let mut pb = Vec::with_capacity(64 * 1024);
    let mut stats = BackupStats::default();

    let mut library = db.list_library_filtered(is_private, None, "", 0).map_err(|e| e.to_string())?;
    library.extend(db.list_library_filtered(is_private, None, "", 1).map_err(|e| e.to_string())?);
    library.extend(db.list_library_filtered(is_private, None, "", 2).map_err(|e| e.to_string())?);

    let (cat_orders, anime_cat_orders) = write_categories(&mut pb, db, &library, is_private, &mut stats)?;
    let hist_by_manga: HashMap<i64, Vec<(String, i64, i64)>> = if is_private || compact {
        HashMap::new()
    } else {
        library.iter().map(|m| (m.id, db.history_with_duration_of_manga(m.id).unwrap_or_default())).collect()
    };

    for m in &library {
        let orders = if m.kind == 1 { &anime_cat_orders } else { &cat_orders };
        write_library_entry(&mut pb, db, m, orders, hist_by_manga.get(&m.id), compact, &mut stats);
    }
    write_sources_and_repos(&mut pb, db, &library, compact, &mut stats);
    if !is_private && !compact {
        write_usage(&mut pb, db);
    }

    // Aniyomi's "old layout" mark, written out as false the way Aniyomi itself writes it. An
    // empty backup stays empty, so restoring it says so.
    if !pb.is_empty() {
        write_tag(&mut pb, ANIYOMI_OLD_LAYOUT, 0);
        write_varint(&mut pb, 0);
    }
    if is_private {
        write_i64(&mut pb, HOLO_PRIVATE, 1);
    } else if !pb.is_empty() {
        stats.sign_ins = write_sign_ins(&mut pb, sign_ins);
    }

    let level = if compact { Compression::best() } else { Compression::default() };
    let mut enc = GzEncoder::new(Vec::new(), level);
    enc.write_all(&pb).map_err(|e| e.to_string())?;
    let gz = enc.finish().map_err(|e| e.to_string())?;
    Ok((gz, stats))
}

/// Like `create_tachibk_file_filtered`, and also carries `sign_ins` in a Holo-only field. A
/// private-library backup never carries any.
pub fn create_tachibk_file_with(
    db: &MangaDb,
    path: &Path,
    is_private: bool,
    sign_ins: &[holo_track::accounts::Account],
) -> Result<BackupStats, String> {
    let (gz, stats) = create_tachibk_bytes_with(db, is_private, sign_ins, false)?;
    std::fs::write(path, gz).map_err(|e| format!("Cannot write backup: {e}"))?;
    Ok(stats)
}

fn write_categories(
    pb: &mut Vec<u8>,
    db: &MangaDb,
    library: &[MangaItem],
    is_private: bool,
    stats: &mut BackupStats,
) -> Result<(HashMap<i64, i64>, HashMap<i64, i64>), String> {
    // Mihon and Aniyomi keep manga categories (field 2) and Aniyomi keeps anime categories
    // (field 4) as separate lists. Holo has one list: a category goes to the anime list when
    // anime use it, and to the manga list unless only anime use it.
    let used_by = |kind: i32| -> HashSet<i64> { library.iter().filter(|m| m.kind == kind).map(|m| m.category_id).collect() };
    let (manga_used, anime_used) = (used_by(0), used_by(1));
    let cats = if is_private { Vec::new() } else { db.list_categories().map_err(|e| e.to_string())? };
    let mut cat_id_to_order = HashMap::new();
    let mut anime_cat_id_to_order = HashMap::new();
    for c in &cats {
        let lists = [(2, !anime_used.contains(&c.id) || manga_used.contains(&c.id)), (ANIYOMI_ANIME_CATEGORIES[0], anime_used.contains(&c.id))];
        for (field, wanted) in lists {
            if !wanted {
                continue;
            }
            let map = if field == 2 { &mut cat_id_to_order } else { &mut anime_cat_id_to_order };
            let ord = map.len() as i64;
            map.insert(c.id, ord);
            let mut cb = Vec::new();
            write_str(&mut cb, 1, &c.name);
            write_i64(&mut cb, 2, ord);
            write_bytes(pb, field, &cb);
        }
        stats.category_count += 1;
    }
    Ok((cat_id_to_order, anime_cat_id_to_order))
}

fn write_library_entry(
    pb: &mut Vec<u8>,
    db: &MangaDb,
    m: &MangaItem,
    cat_orders: &HashMap<i64, i64>,
    history: Option<&Vec<(String, i64, i64)>>,
    compact: bool,
    stats: &mut BackupStats,
) {
    let anime = m.kind == 1;
    let mut mb = Vec::new();
    write_i64(&mut mb, 1, m.source_id);
    write_str(&mut mb, 2, &m.url);
    write_str(&mut mb, 3, &m.title);
    if !compact {
        write_str(&mut mb, 4, &m.artist);
        write_str(&mut mb, 5, &m.author);
        write_str(&mut mb, 6, &m.description);
        for g in m.genre.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            write_str(&mut mb, 7, g);
        }
    }
    write_i64(&mut mb, 8, m.status as i64);
    write_str(&mut mb, 9, &m.thumbnail_url);
    if !compact {
        write_i64(&mut mb, 13, m.date_added);
    }
    write_i64(&mut mb, 100, 1);
    if !anime && m.kind == 2 {
        write_i64(&mut mb, HOLO_MEDIA_KIND, 2);
    }

    if let Some(&ord) = cat_orders.get(&m.category_id) {
        write_tag(&mut mb, 17, 0);
        write_varint(&mut mb, ord as u64);
    }

    if !compact {
        for (ci, ch) in db.list_chapters(m.id).unwrap_or_default().iter().enumerate() {
            let mut chb = Vec::new();
            write_str(&mut chb, 1, &ch.url);
            write_str(&mut chb, 2, &ch.name);
            write_str(&mut chb, 3, &ch.scanlator);
            if ch.read {
                write_i64(&mut chb, 4, 1);
            }
            // An episode's field 6 is where it was stopped, in milliseconds (Aniyomi's layout).
            write_i64(&mut chb, 6, if anime { ch.position_ms } else { ch.last_page_read as i64 });
            write_i64(&mut chb, 8, ch.date_upload);
            if ch.chapter_number >= 0.0 {
                write_f32(&mut chb, 9, ch.chapter_number);
            }
            write_i64(&mut chb, 10, ci as i64);
            if anime {
                write_i64(&mut chb, 16, ch.duration_ms);
                // Holo's own to-the-millisecond copy; Aniyomi skips it.
                write_i64(&mut chb, EP_POSITION, ch.position_ms);
                write_i64(&mut chb, EP_DURATION, ch.duration_ms);
            }
            write_bytes(&mut mb, 16, &chb);
            stats.chapter_count += 1;
        }
    }

    for t in db.list_tracks(m.id).unwrap_or_default() {
        let plain = write_track(&t);
        if anime {
            // Holo's own copy carries the offset; Aniyomi reads field 18 and skips this.
            let mut b = plain.clone();
            write_i64(&mut b, LINK_EPISODE_OFFSET, t.episode_offset as i64);
            write_bytes(&mut mb, HOLO_ANIME_LINKS, &b);
        }
        write_bytes(&mut mb, 18, &plain);
    }

    if let Some(hlist) = history {
        for (url, ts, dur_ms) in hlist {
            let mut hb = Vec::new();
            write_str(&mut hb, 1, url);
            write_i64(&mut hb, 2, *ts);
            if *dur_ms > 0 {
                write_i64(&mut hb, 3, *dur_ms);
            }
            write_bytes(&mut mb, 104, &hb);
            stats.history_count += 1;
        }
    }

    if anime {
        // Where Aniyomi keeps anime; Mihon skips it. Older Holo backups used HOLO_ANIME.
        write_bytes(pb, ANIYOMI_ANIME[0], &mb);
        stats.anime_count += 1;
    } else {
        write_bytes(pb, 1, &mb);
        stats.manga_count += 1;
    }
}

fn write_sources_and_repos(
    pb: &mut Vec<u8>,
    db: &MangaDb,
    library: &[MangaItem],
    compact: bool,
    stats: &mut BackupStats,
) {
    let names = db.list_source_names();
    let used_sources: BTreeSet<i64> = library.iter().map(|m| m.source_id).collect();
    let anime_sources: BTreeSet<i64> = library.iter().filter(|m| m.kind == 1).map(|m| m.source_id).collect();
    for (sid, name) in &names {
        if compact && !used_sources.contains(sid) {
            continue;
        }
        if !anime_sources.contains(sid) {
            let mut sb = Vec::new();
            write_str(&mut sb, 1, name);
            write_i64(&mut sb, 2, *sid);
            write_bytes(pb, 101, &sb);
        }
    }
    // Every anime title's site, named or not, where Aniyomi reads it. Mihon skips it.
    for sid in &anime_sources {
        let mut sb = Vec::new();
        write_str(&mut sb, 1, names.get(sid).map(String::as_str).unwrap_or(""));
        write_i64(&mut sb, 2, *sid);
        write_bytes(pb, ANIYOMI_ANIME_SOURCES[0], &sb);
    }

    let metas = db.repo_metas();
    let sides = db.repo_sides();
    for repo in db.list_repos().unwrap_or_default() {
        let side = sides.get(&repo.url).copied().unwrap_or(0);
        let mut rb = Vec::new();
        write_str(&mut rb, 1, &repo.url);
        write_str(&mut rb, 2, &repo.name);
        write_i64(&mut rb, 3, side);
        write_bytes(pb, HOLO_REPOS, &rb);
        if !compact {
            let base = crate::model::repo_base(&repo.url);
            if let Some(m) = metas.get(base) {
                let name = if m.name.is_empty() { &repo.name } else { &m.name };
                if side == 0 || side & 1 != 0 {
                    // Mihon's list record; its name, website and signing key must all be there.
                    let mut mb = Vec::new();
                    write_str(&mut mb, 1, base);
                    write_str_always(&mut mb, 2, name);
                    write_str(&mut mb, 3, &m.short_name);
                    write_str_always(&mut mb, 4, &m.website);
                    write_str_always(&mut mb, 5, &m.signing_key);
                    write_bytes(pb, 106, &mb);
                }
                if side & 2 != 0 {
                    // Aniyomi's anime list record, addressed by the list's repo.json.
                    let mut ab = Vec::new();
                    write_str(&mut ab, 1, &format!("{base}/repo.json"));
                    write_str_always(&mut ab, 2, name);
                    write_str(&mut ab, 3, &m.short_name);
                    write_str_always(&mut ab, 5, &m.signing_key);
                    write_str_always(&mut ab, 4, &m.website);
                    write_i64(&mut ab, 7, 1);
                    write_bytes(pb, ANIYOMI_ANIME_LISTS[0], &ab);
                }
            }
        }
        stats.repo_count += 1;
    }
}

fn write_usage(pb: &mut Vec<u8>, db: &MangaDb) {
    for u in db.export_usage_daily().unwrap_or_default() {
        let mut ub = Vec::new();
        write_str(&mut ub, 1, &u.device_uuid);
        write_i64(&mut ub, 2, u.day_id);
        write_i64(&mut ub, 3, u.source_id);
        write_str(&mut ub, 4, &u.manga_url);
        write_i64(&mut ub, 5, u.dur_s);
        write_i64(&mut ub, 6, u.units);
        write_i64(&mut ub, 7, u.pages);
        if !u.device_name.is_empty() {
            write_str(&mut ub, 8, &u.device_name);
        }
        write_bytes(pb, HOLO_USAGE_DAILY, &ub);
    }
    for h in db.export_usage_habits().unwrap_or_default() {
        let mut hb = Vec::new();
        write_str(&mut hb, 1, &h.device_uuid);
        write_i64(&mut hb, 2, h.slot);
        write_i64(&mut hb, 3, h.dur_s);
        write_bytes(pb, HOLO_USAGE_HABIT, &hb);
    }
}

#[cfg(test)]
#[path = "backup_tests.rs"]
mod tests;
