//! Pure-Rust Mihon / Tachiyomi `.tachibk` (gzip-compressed Protobuf) backup restore & export.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rusqlite::params;

use crate::db::MangaDb;
use crate::model::BackupStats;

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

// --- Protobuf wire reader ---

fn read_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() {
        let b = buf[*pos];
        *pos += 1;
        val |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Some(val);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
    None
}

fn for_each_field<'a, F: FnMut(u32, u8, u64, &'a [u8])>(buf: &'a [u8], mut f: F) {
    let mut pos = 0usize;
    while pos < buf.len() {
        let Some(tag) = read_varint(buf, &mut pos) else { break };
        let fn_num = (tag >> 3) as u32;
        let wt = (tag & 7) as u8;
        match wt {
            0 => {
                let Some(v) = read_varint(buf, &mut pos) else { break };
                f(fn_num, wt, v, &[]);
            }
            1 => {
                if pos + 8 > buf.len() {
                    break;
                }
                let slice = &buf[pos..pos + 8];
                pos += 8;
                f(fn_num, wt, 0, slice);
            }
            2 => {
                let Some(len) = read_varint(buf, &mut pos) else { break };
                let end = pos.saturating_add(len as usize).min(buf.len());
                let slice = &buf[pos..end];
                pos = end;
                f(fn_num, wt, 0, slice);
            }
            5 => {
                if pos + 4 > buf.len() {
                    break;
                }
                let slice = &buf[pos..pos + 4];
                pos += 4;
                f(fn_num, wt, 0, slice);
            }
            _ => break,
        }
    }
}

/// True when `buf` reads as a whole message from start to end: a picture or a text file
/// renamed to .tachibk falls apart somewhere along the way.
fn wire_is_clean(buf: &[u8]) -> bool {
    let mut pos = 0usize;
    while pos < buf.len() {
        let Some(tag) = read_varint(buf, &mut pos) else { return false };
        if tag >> 3 == 0 {
            return false;
        }
        let skip = match tag & 7 {
            0 => {
                if read_varint(buf, &mut pos).is_none() {
                    return false;
                }
                0
            }
            1 => 8,
            2 => match read_varint(buf, &mut pos) {
                Some(len) => len as usize,
                None => return false,
            },
            5 => 4,
            _ => return false,
        };
        match pos.checked_add(skip).filter(|&end| end <= buf.len()) {
            Some(end) => pos = end,
            None => return false,
        }
    }
    true
}

const EMPTY_BACKUP: &str = "This backup is empty: it was made from a library with nothing in it";
const NOT_A_BACKUP: &str = "This file isn't a backup. Pick a .tachibk file made by Holo Manga, Mihon, Aniyomi or Tachiyomi";

fn as_str(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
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
        (9, 5) if b.len() == 4 => ch.chapter_number = f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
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

fn le_f32(b: &[u8]) -> f32 {
    f32::from_le_bytes([b[0], b[1], b[2], b[3]])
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
    let write_f32 = |b: &mut Vec<u8>, field: u32, v: f32| {
        if v != 0.0 {
            write_tag(b, field, 5);
            b.extend_from_slice(&v.to_le_bytes());
        }
    };
    write_f32(&mut b, 6, t.last_chapter_read);
    write_i64(&mut b, 7, t.total_chapters as i64);
    write_f32(&mut b, 8, t.score);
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
    let zipped = raw.len() >= 2 && raw[0] == 0x1F && raw[1] == 0x8B;
    let pb = if zipped {
        let mut dec = GzDecoder::new(raw);
        let mut out = Vec::new();
        dec.read_to_end(&mut out)
            .map_err(|_| "This backup file is damaged or incomplete".to_string())?;
        out
    } else {
        raw.to_vec()
    };
    if pb.is_empty() && zipped {
        return Err(EMPTY_BACKUP.into());
    }
    if pb.is_empty() || !wire_is_clean(&pb) {
        return Err(NOT_A_BACKUP.into());
    }

    let mut mangas = Vec::new();
    let mut categories = Vec::new();
    let mut sources = Vec::new();
    let mut repos = Vec::new();
    let mut usage_daily: Vec<crate::stats::UsageDailyExport> = Vec::new();
    let mut usage_habits: Vec<crate::stats::UsageHabitExport> = Vec::new();
    let mut marked_private = false;

    // Released Aniyomi's own test for its old layout; Holo's own files carry HOLO_REPOS and
    // are never the old layout.
    let (mut old_mark, mut has_103, mut holo_file) = (true, false, false);
    for_each_field(&pb, |fn_num, wt, v, _| match (fn_num, wt) {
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

    for_each_field(&pb, |fn_num, wt, v, b| match (fn_num, wt) {
        (HOLO_PRIVATE, 0) => marked_private = v == 1,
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
                usage_daily.push(u);
            }
        }
        (HOLO_USAGE_HABIT, 2) => {
            let mut h = crate::stats::UsageHabitExport {
                device_uuid: String::new(),
                slot: 0,
                dur_s: 0,
            };
            for_each_field(b, |hfn, hwt, hv, hb| match (hfn, hwt) {
                (1, 2) => h.device_uuid = as_str(hb),
                (2, 0) => h.slot = hv as i64,
                (3, 0) => h.dur_s = hv as i64,
                _ => {}
            });
            if h.dur_s > 0 {
                usage_habits.push(h);
            }
        }
        (n, 2) if n == 1 || n == HOLO_ANIME || ANIYOMI_ANIME.contains(&n) => {
            let mut m = parse_manga(b, ANIYOMI_ANIME.contains(&n));
            if fn_num == HOLO_ANIME {
                m.kind = 1;
            }
            if !m.url.is_empty() && !m.title.is_empty() {
                mangas.push(m);
            }
        }
        (n, 2) if n == 2 || ANIYOMI_ANIME_CATEGORIES.contains(&n) => {
            let mut name = String::new();
            let mut order = 0i64;
            for_each_field(b, |cfn, cwt, cv, cb| match (cfn, cwt) {
                (1, 2) => name = as_str(cb),
                (2, 0) => order = cv as i64,
                _ => {}
            });
            if !name.is_empty() {
                categories.push(PbCategory { name, order, anime: n != 2 });
            }
        }
        (n, 2) if n == 101 || ANIYOMI_ANIME_SOURCES.contains(&n) => {
            let mut name = String::new();
            let mut source_id = 0i64;
            for_each_field(b, |sfn, swt, sv, sb| match (sfn, swt) {
                (1, 2) => name = as_str(sb),
                (2, 0) => source_id = sv as i64,
                _ => {}
            });
            if !name.is_empty() && source_id != 0 {
                sources.push(PbSource { source_id, name });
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
                repos.push(PbRepo { url, name, meta, sides });
            }
        }
        _ => {}
    });

    if mangas.is_empty() && categories.is_empty() && sources.is_empty() && repos.is_empty() {
        if marked_private {
            return Err(EMPTY_BACKUP.into());
        }
        return Err(NOT_A_BACKUP.into());
    }

    let local_dir = db.load_settings().local_dir;
    for m in mangas.iter_mut().filter(|m| m.source_id == crate::model::LOCAL_SOURCE_ID) {
        rebase_local(m, &local_dir);
    }

    let mut stats = BackupStats::default();
    let tx = db.conn_mut().transaction().map_err(|e| e.to_string())?;

    // 1. Categories: map backup `order` -> DB `id` (kept isolated from Normal categories on Private restore)
    let mut cat_order_to_id: HashMap<i64, i64> = HashMap::new();
    let mut anime_cat_order_to_id: HashMap<i64, i64> = HashMap::new();
    if !to_private {
        for cat in &categories {
            tx.execute(
                "INSERT OR IGNORE INTO categories (name, sort_order) VALUES (?1, ?2)",
                params![cat.name, cat.order as i32],
            )
            .map_err(|e| e.to_string())?;
            if let Ok(id) = tx.query_row("SELECT id FROM categories WHERE name = ?1", params![cat.name], |r| r.get::<_, i64>(0)) {
                if cat.anime { &mut anime_cat_order_to_id } else { &mut cat_order_to_id }.insert(cat.order, id);
                stats.category_count += 1;
            }
        }
    }

    // 2. Source names (so Browse -> Migrate & Manga Detail show real names even before installing extensions)
    for src in &sources {
        let _ = tx.execute(
            "INSERT OR REPLACE INTO backup_sources (source_id, name) VALUES (?1, ?2)",
            params![src.source_id, src.name],
        );
    }

    // 3. Extension repos: one per folder, whichever field and spelling it came in (Holo's own
    //    copy of the address first), and never a second copy of a list already added.
    let mut bases: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Ok(mut stmt) = tx.prepare("SELECT url FROM repos") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            bases.extend(rows.flatten().map(|u| crate::model::repo_base(&u).to_string()));
        }
    }
    let mut ordered: Vec<&PbRepo> = repos.iter().filter(|r| r.meta.is_none()).collect();
    ordered.extend(repos.iter().filter(|r| r.meta.is_some()));
    for repo in ordered {
        let clean = repo.url.trim().trim_end_matches('/');
        let base = crate::model::repo_base(clean).to_string();
        if bases.insert(base.clone()) {
            let _ = tx.execute("INSERT OR REPLACE INTO repos (url, name, sides) VALUES (?1, ?2, ?3)", params![clean, repo.name, repo.sides]);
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

    // 4. Manga + Chapters + History
    {
        let mut upsert_manga = tx
            .prepare_cached(
                "INSERT INTO manga (source_id, url, title, author, artist, description, genre, status, thumbnail_url, in_library, is_private, category_id, date_added, kind)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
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
                   date_added = CASE WHEN excluded.date_added != 0 THEN excluded.date_added ELSE manga.date_added END",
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

        for m in &mangas {
            // Backups (e.g. TachiyomiSY) include thousands of non-library viewed/history entries
            // (`favorite = false`). Never import non-library history entries into Private Library
            // or let them overwrite existing Normal Library items on source/url collision.
            if to_private && !m.favorite {
                continue;
            }
            let cat_id = if to_private {
                0
            } else {
                let map = if m.aniyomi_anime { &anime_cat_order_to_id } else { &cat_order_to_id };
                m.categories
                    .first()
                    .and_then(|ord| map.get(ord).copied())
                    .unwrap_or(0)
            };
            let genre = m.genres.join(", ");
            let in_lib = if m.favorite { 1 } else { 0 };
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
                    in_lib,
                    if to_private { 1 } else { 0 },
                    cat_id,
                    m.date_added,
                    m.kind,
                ])
                .map_err(|e| e.to_string())?;
            let manga_id: i64 = get_manga_id
                .query_row(params![m.source_id, m.url], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            if to_private {
                let _ = tx.execute("DELETE FROM history WHERE manga_id = ?1", params![manga_id]);
            }
            if m.kind == 1 {
                stats.anime_count += 1;
            } else {
                stats.manga_count += 1;
            }
            // Links the title lacks are added and the ones it has only go further along; none is
            // lowered or removed, and the offset and sync time kept here stay. Nothing is sent.
            if !m.tracks.is_empty() {
                holo_track::store::merge_links(&tx, manga_id, &m.tracks).map_err(|e| e.to_string())?;
            }

            // A backup leaves out a position of 0, which is the newest chapter. Only when no
            // chapter has a position at all does the backup's own list order stand in.
            let has_positions = m.chapters.iter().any(|c| c.source_order != 0);
            for (i, ch) in m.chapters.iter().enumerate() {
                if ch.url.is_empty() {
                    continue;
                }
                let ord = if has_positions { ch.source_order } else { i as i64 };
                const BACK_CATALOG_AGE_MS: i64 = 30 * 86_400_000;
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
                        if ch.read { 1 } else { 0 },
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
                    if dur_ms > 0 && usage_daily.is_empty() {
                        let day_id = h.last_read.div_euclid(86_400_000);
                        let dur_s = (dur_ms + 500) / 1000;
                        if dur_s > 0 {
                            *mihon_dur_by_day_manga.entry((day_id, manga_id)).or_insert(0) += dur_s;
                        }
                    }
                }
            }
        }
        if !to_private {
            let ensure_dev = |tx: &rusqlite::Transaction, uuid: &str, name: &str| -> Option<i64> {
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
                for u in &usage_daily {
                    if let Ok(mid) = get_manga_id.query_row(params![u.source_id, u.manga_url], |r| r.get::<_, i64>(0)) {
                        if let Some(dev_id) = ensure_dev(&tx, &u.device_uuid, &u.device_name) {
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
                if let Some(dev_id) = ensure_dev(&tx, "mihon-import", "Mihon import") {
                    for ((day_id, mid), dur_s) in mihon_dur_by_day_manga {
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
            for h in &usage_habits {
                if let Some(dev_id) = ensure_dev(&tx, &h.device_uuid, "") {
                    let _ = tx.execute(
                        "INSERT INTO usage_habits (dev_id, slot, dur_s)
                         VALUES (?1, ?2, ?3)
                         ON CONFLICT(dev_id, slot) DO UPDATE SET
                           dur_s = MAX(dur_s, excluded.dur_s)",
                        params![dev_id, h.slot, h.dur_s.max(0)],
                    );
                }
            }
        }
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(stats)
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

// --- Protobuf wire writer (Create valid Mihon `.tachibk` backup) ---

fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn write_tag(out: &mut Vec<u8>, fn_num: u32, wt: u8) {
    write_varint(out, ((fn_num as u64) << 3) | (wt as u64));
}

fn write_str(out: &mut Vec<u8>, fn_num: u32, s: &str) {
    if !s.is_empty() {
        write_tag(out, fn_num, 2);
        write_varint(out, s.len() as u64);
        out.extend_from_slice(s.as_bytes());
    }
}

/// Like write_str, but an empty string is still written: for fields Mihon requires.
fn write_str_always(out: &mut Vec<u8>, fn_num: u32, s: &str) {
    write_tag(out, fn_num, 2);
    write_varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn write_bytes(out: &mut Vec<u8>, fn_num: u32, b: &[u8]) {
    write_tag(out, fn_num, 2);
    write_varint(out, b.len() as u64);
    out.extend_from_slice(b);
}

fn write_i64(out: &mut Vec<u8>, fn_num: u32, v: i64) {
    if v != 0 {
        write_tag(out, fn_num, 0);
        write_varint(out, v as u64);
    }
}

/// True for a backup made from the private library (one made by this app since the mark
/// was added). Anything unreadable counts as not private.
pub fn backup_file_is_private(path: &Path) -> bool {
    let Ok(raw) = std::fs::read(path) else { return false };
    let pb = if raw.starts_with(&[0x1F, 0x8B]) {
        let mut out = Vec::new();
        if GzDecoder::new(&raw[..]).read_to_end(&mut out).is_err() {
            return false;
        }
        out
    } else {
        raw
    };
    if !wire_is_clean(&pb) {
        return false;
    }
    let mut private = false;
    for_each_field(&pb, |fn_num, wt, v, _| {
        if fn_num == HOLO_PRIVATE && wt == 0 && v == 1 {
            private = true;
        }
    });
    private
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
    let Ok(raw) = std::fs::read(path) else { return Vec::new() };
    let pb = if raw.starts_with(&[0x1F, 0x8B]) {
        let mut out = Vec::new();
        if GzDecoder::new(&raw[..]).read_to_end(&mut out).is_err() {
            return Vec::new();
        }
        out
    } else {
        raw
    };
    if !wire_is_clean(&pb) {
        return Vec::new();
    }
    sign_ins_in(&pb)
}

/// Mihon's text value of one preference: in kotlinx-serialization's polymorphic form
/// (`{1: class name, 2: {1: text}}`) or a plain string. Only called for a key that is wanted.
fn pref_text(value: &[u8]) -> Option<String> {
    let mut inner = None;
    if wire_is_clean(value) {
        for_each_field(value, |n, wt, _, b| {
            if (n, wt) == (2, 2) && inner.is_none() && wire_is_clean(b) {
                for_each_field(b, |n2, wt2, _, t| {
                    if (n2, wt2) == (1, 2) && inner.is_none() {
                        inner = Some(as_str(t));
                    }
                });
            }
        });
    }
    inner.or_else(|| std::str::from_utf8(value).ok().map(str::to_string)).filter(|t| !t.is_empty())
}

/// The sign-ins of a Mihon backup's private preferences (top-level field 104) for the sites
/// `allow` says may be taken, each read from where Mihon keeps it. Every other key and every
/// other site's password is skipped without its value being read.
fn read_mihon_sign_ins(pb: &[u8], allow: impl Fn(i32) -> bool) -> Vec<holo_track::accounts::Account> {
    use holo_track::trackers::{KITSU, MANGAUPDATES};
    const TOKEN: &str = "__PRIVATE_track_token_";
    // MangaUpdates keeps its session token and the person's number in the account's "password"
    // and "name" preferences, Kitsu its person's number in the "password" one. Those two keys
    // are read for those two sites only; every other password stays unread.
    const PASSWORD: &str = "__PRIVATE_pref_mangasync_password_";
    const NAME: &str = "__PRIVATE_pref_mangasync_username_";
    let (mut tokens, mut passwords, mut names): (Vec<(i32, String)>, Vec<(i32, String)>, Vec<(i32, String)>) = (Vec::new(), Vec::new(), Vec::new());
    for_each_field(pb, |n, wt, _, b| {
        if (n, wt) != (104, 2) {
            return;
        }
        let (mut key, mut value) = (String::new(), None);
        for_each_field(b, |fn_num, wt, _, fb| match (fn_num, wt) {
            (1, 2) => key = as_str(fb),
            (2, 2) => value = Some(fb),
            _ => {}
        });
        let id_after = |prefix: &str| key.strip_prefix(prefix).and_then(|r| r.parse::<i32>().ok()).filter(|id| allow(*id));
        let (list, id) = if let Some(id) = id_after(TOKEN) {
            (&mut tokens, id)
        } else if let Some(id) = id_after(PASSWORD).filter(|id| matches!(*id, MANGAUPDATES | KITSU)) {
            (&mut passwords, id)
        } else if let Some(id) = id_after(NAME).filter(|id| *id == MANGAUPDATES) {
            (&mut names, id)
        } else {
            return;
        };
        if let Some(text) = value.and_then(pref_text) {
            list.push((id, text));
        }
    });
    let find = |list: &[(i32, String)], id: i32| list.iter().find(|(i, _)| *i == id).map(|(_, t)| t.clone());
    let account = |tracker: i32, token: String, renew: Option<String>, expires_ms: i64, user: String| holo_track::accounts::Account {
        tracker,
        token: holo_track::Token::new(token),
        renew: renew.map(holo_track::Token::new),
        expires_ms,
        expired: false,
        user,
        client: None,
    };
    let mut out = Vec::new();
    if let Some(token) = find(&passwords, MANGAUPDATES) {
        out.push(account(MANGAUPDATES, token, None, 0, find(&names, MANGAUPDATES).unwrap_or_default()));
    }
    if let Some(json) = find(&tokens, KITSU) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) {
            if let Some(access) = v["access_token"].as_str().filter(|t| !t.is_empty()) {
                let expires = (v["created_at"].as_i64().unwrap_or(0) + v["expires_in"].as_i64().unwrap_or(0)) * 1000;
                let renew = v["refresh_token"].as_str().filter(|t| !t.is_empty()).map(str::to_string);
                out.push(account(KITSU, access.to_string(), renew, expires, find(&passwords, KITSU).unwrap_or_default()));
            }
        }
    }
    // Any other allowed site keeps a plain token under its own key.
    for (id, token) in tokens.into_iter().filter(|(id, _)| !matches!(*id, MANGAUPDATES | KITSU)) {
        out.push(account(id, token, None, 0, String::new()));
    }
    out
}

/// The sign-ins a restored file brings: a Holo file's own, or, from a Mihon or Aniyomi file,
/// only those of sites that allow it.
fn sign_ins_in(pb: &[u8]) -> Vec<holo_track::accounts::Account> {
    let mut holo_file = false;
    for_each_field(pb, |n, wt, _, _| holo_file |= (n, wt) == (HOLO_SIGN_INS, 2));
    if holo_file {
        return holo_sign_ins(pb);
    }
    read_mihon_sign_ins(pb, holo_track::accounts::takes_mihon_sign_in)
}

fn holo_sign_ins(pb: &[u8]) -> Vec<holo_track::accounts::Account> {
    let mut out = Vec::new();
    for_each_field(pb, |n, wt, _, b| {
        if (n, wt) != (HOLO_SIGN_INS, 2) {
            return;
        }
        let (mut tracker, mut token, mut renew, mut expires, mut user, mut client) = (0i64, String::new(), String::new(), 0i64, String::new(), None);
        for_each_field(b, |fn_num, wt, v, fb| match (fn_num, wt) {
            (1, 0) => tracker = v as i64,
            (2, 2) => token = as_str(fb),
            (3, 2) => renew = as_str(fb),
            (4, 0) => expires = v as i64,
            (5, 2) => user = as_str(fb),
            // Which of the app's registrations the token was issued to, so it is renewed with it.
            (6, 0) => client = match v {
                1 => Some(holo_track::Platform::Phone),
                2 => Some(holo_track::Platform::Desktop),
                _ => None,
            },
            _ => {}
        });
        // A site this build does not know, or a message with no token, is no sign-in.
        if token.is_empty() || holo_track::trackers::tracker(tracker as i32).is_none() {
            return;
        }
        out.push(holo_track::accounts::Account {
            tracker: tracker as i32,
            token: holo_track::Token::new(token),
            renew: (!renew.is_empty()).then(|| holo_track::Token::new(renew)),
            expires_ms: expires,
            expired: false,
            user,
            client,
        });
    });
    out
}

/// Writes the sign-ins the person asked to carry. A switch (self-hosted site, no token) and a
/// sign-in the site already refused are left out.
fn write_sign_ins(pb: &mut Vec<u8>, sign_ins: &[holo_track::accounts::Account]) -> usize {
    let mut n = 0;
    for a in sign_ins.iter().filter(|a| !a.expired && !a.token.expose().is_empty() && !holo_track::trackers::self_hosted(a.tracker)) {
        let mut m = Vec::new();
        write_i64(&mut m, 1, a.tracker as i64);
        write_str(&mut m, 2, a.token.expose());
        if let Some(r) = &a.renew {
            write_str(&mut m, 3, r.expose());
        }
        write_i64(&mut m, 4, a.expires_ms);
        write_str(&mut m, 5, &a.user);
        if let Some(p) = a.client {
            write_i64(&mut m, 6, if p == holo_track::Platform::Phone { 1 } else { 2 });
        }
        write_bytes(pb, HOLO_SIGN_INS, &m);
        n += 1;
    }
    n
}

/// Like `create_tachibk_file_filtered`, and also carries `sign_ins` in a Holo-only field. A
/// private-library backup never carries any.
pub fn create_tachibk_file_with(db: &MangaDb, path: &Path, is_private: bool, sign_ins: &[holo_track::accounts::Account]) -> Result<BackupStats, String> {
    let mut pb = Vec::with_capacity(64 * 1024);
    let mut stats = BackupStats::default();

    let mut library = db.list_library_filtered(is_private, None, "", 0).map_err(|e| e.to_string())?;
    library.extend(db.list_library_filtered(is_private, None, "", 1).map_err(|e| e.to_string())?);

    // Mihon and Aniyomi keep manga categories (field 2) and Aniyomi keeps anime categories
    // (field 4) as separate lists. Holo has one list: a category goes to the anime list when
    // anime use it, and to the manga list unless only anime use it.
    let used_by = |kind: i32| -> std::collections::HashSet<i64> { library.iter().filter(|m| m.kind == kind).map(|m| m.category_id).collect() };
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
            write_bytes(&mut pb, field, &cb);
        }
        stats.category_count += 1;
    }
    // Each title's own history, all of it: a cap on the newest entries overall once let
    // browsing push a library title's reading history out of the backup.
    let hist_by_manga: HashMap<i64, Vec<(String, i64, i64)>> = if is_private {
        HashMap::new()
    } else {
        library.iter().map(|m| (m.id, db.history_with_duration_of_manga(m.id).unwrap_or_default())).collect()
    };

    for m in &library {
        let anime = m.kind == 1;
        let mut mb = Vec::new();
        write_i64(&mut mb, 1, m.source_id);
        write_str(&mut mb, 2, &m.url);
        write_str(&mut mb, 3, &m.title);
        write_str(&mut mb, 4, &m.artist);
        write_str(&mut mb, 5, &m.author);
        write_str(&mut mb, 6, &m.description);
        for g in m.genre.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            write_str(&mut mb, 7, g);
        }
        write_i64(&mut mb, 8, m.status as i64);
        write_str(&mut mb, 9, &m.thumbnail_url);
        write_i64(&mut mb, 13, m.date_added);
        write_i64(&mut mb, 100, 1);

        let cat_orders = if anime { &anime_cat_id_to_order } else { &cat_id_to_order };
        if let Some(&ord) = cat_orders.get(&m.category_id) {
            write_tag(&mut mb, 17, 0);
            write_varint(&mut mb, ord as u64);
        }

        let chs = db.list_chapters(m.id).unwrap_or_default();
        for (ci, ch) in chs.iter().enumerate() {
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
                write_tag(&mut chb, 9, 5);
                chb.extend_from_slice(&ch.chapter_number.to_le_bytes());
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

        if let Some(hlist) = hist_by_manga.get(&m.id) {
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
            write_bytes(&mut pb, ANIYOMI_ANIME[0], &mb);
            stats.anime_count += 1;
        } else {
            write_bytes(&mut pb, 1, &mb);
            stats.manga_count += 1;
        }
    }

    let names = db.list_source_names();
    let anime_sources: std::collections::BTreeSet<i64> = library.iter().filter(|m| m.kind == 1).map(|m| m.source_id).collect();
    for (sid, name) in &names {
        if !anime_sources.contains(sid) {
            let mut sb = Vec::new();
            write_str(&mut sb, 1, name);
            write_i64(&mut sb, 2, *sid);
            write_bytes(&mut pb, 101, &sb);
        }
    }
    // Every anime title's site, named or not, where Aniyomi reads it. Mihon skips it.
    for sid in &anime_sources {
        let mut sb = Vec::new();
        write_str(&mut sb, 1, names.get(sid).map(String::as_str).unwrap_or(""));
        write_i64(&mut sb, 2, *sid);
        write_bytes(&mut pb, ANIYOMI_ANIME_SOURCES[0], &sb);
    }

    let metas = db.repo_metas();
    let sides = db.repo_sides();
    for repo in db.list_repos().unwrap_or_default() {
        let side = sides.get(&repo.url).copied().unwrap_or(0);
        let mut rb = Vec::new();
        write_str(&mut rb, 1, &repo.url);
        write_str(&mut rb, 2, &repo.name);
        write_i64(&mut rb, 3, side);
        write_bytes(&mut pb, HOLO_REPOS, &rb);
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
                write_bytes(&mut pb, 106, &mb);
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
                write_bytes(&mut pb, ANIYOMI_ANIME_LISTS[0], &ab);
            }
        }
        stats.repo_count += 1;
    }

    if !is_private {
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
            write_bytes(&mut pb, HOLO_USAGE_DAILY, &ub);
        }
        for h in db.export_usage_habits().unwrap_or_default() {
            let mut hb = Vec::new();
            write_str(&mut hb, 1, &h.device_uuid);
            write_i64(&mut hb, 2, h.slot);
            write_i64(&mut hb, 3, h.dur_s);
            write_bytes(&mut pb, HOLO_USAGE_HABIT, &hb);
        }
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

    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&pb).map_err(|e| e.to_string())?;
    let gz = enc.finish().map_err(|e| e.to_string())?;
    std::fs::write(path, gz).map_err(|e| format!("Cannot write backup: {e}"))?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_create_and_restore_round_trip() {
        let db1 = MangaDb::open_in_memory().unwrap();
        let cat_id = db1.add_category("Reading").unwrap();
        let m = db1
            .upsert_manga(&crate::model::MangaItem {
                source_id: 777,
                url: "/m/berserk".into(),
                title: "Berserk".into(),
                author: "Kentaro Miura".into(),
                genre: "Action, Fantasy".into(),
                in_library: true,
                category_id: cat_id,
                ..Default::default()
            })
            .unwrap();
        db1.sync_chapters(
            m.id,
            &[crate::model::ChapterItem {
                url: "/c/1".into(),
                name: "Ch. 1".into(),
                chapter_number: 1.0,
                ..Default::default()
            }],
            500,
        )
        .unwrap();
        let chs = db1.list_chapters(m.id).unwrap();
        db1.update_chapter_progress(chs[0].id, m.id, 12, 20, true, 9000, true).unwrap();
        db1.add_repo("https://example.com/index.pb", "TestRepo").unwrap();

        let tmp = std::env::temp_dir().join("holo_manga_test.tachibk");
        let created = create_tachibk_file(&db1, &tmp).unwrap();
        assert_eq!(created.manga_count, 1);
        assert_eq!(created.chapter_count, 1);

        let mut db2 = MangaDb::open_in_memory().unwrap();
        let restored = restore_tachibk_file(&mut db2, &tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(restored.manga_count, 1);
        assert_eq!(restored.chapter_count, 1);
        assert_eq!(restored.repo_count, 1);
        let lib = db2.list_library(None, "", 0).unwrap();
        assert_eq!(lib.len(), 1);
        assert_eq!(lib[0].title, "Berserk");
        assert_eq!(lib[0].unread_count, 0);
    }

    #[test]
    fn separated_private_backup_and_restore_isolate_libraries() {
        let db1 = MangaDb::open_in_memory().unwrap();
        let norm = db1
            .upsert_manga(&crate::model::MangaItem {
                source_id: 1,
                url: "/norm".into(),
                title: "Normal Manga".into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        let priv_m = db1
            .upsert_manga(&crate::model::MangaItem {
                source_id: 2,
                url: "/priv".into(),
                title: "Private SY Manga".into(),
                in_library: true,
                is_private: true,
                ..Default::default()
            })
            .unwrap();
        db1.sync_chapters(
            priv_m.id,
            &[crate::model::ChapterItem {
                url: "/pc/1".into(),
                name: "Ch 1".into(),
                chapter_number: 1.0,
                ..Default::default()
            }],
            500,
        )
        .unwrap();
        let pchs = db1.list_chapters(priv_m.id).unwrap();
        db1.update_chapter_progress(pchs[0].id, priv_m.id, 7, 15, true, 9000, false).unwrap();
        assert_eq!(db1.list_history(10, 0).unwrap().len(), 0);
        let _ = norm;

        let p_normal = std::env::temp_dir().join("holo_test_norm.tachibk");
        let p_priv = std::env::temp_dir().join("holo_test_priv.tachibk");
        let c_norm = create_tachibk_file_filtered(&db1, &p_normal, false).unwrap();
        let c_priv = create_tachibk_file_filtered(&db1, &p_priv, true).unwrap();
        assert_eq!(c_norm.manga_count, 1);
        assert_eq!(c_priv.manga_count, 1);

        let mut db2 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_file_to(&mut db2, &p_normal, false).unwrap();
        restore_tachibk_file_to(&mut db2, &p_priv, true).unwrap();
        let _ = std::fs::remove_file(&p_normal);
        let _ = std::fs::remove_file(&p_priv);

        let norm_lib = db2.list_library(None, "", 0).unwrap();
        let priv_lib = db2.list_private_library("", 0).unwrap();
        assert_eq!(norm_lib.len(), 1);
        assert_eq!(norm_lib[0].title, "Normal Manga");
        assert!(!norm_lib[0].is_private);
        assert_eq!(priv_lib.len(), 1);
        assert_eq!(priv_lib[0].title, "Private SY Manga");
        assert!(priv_lib[0].is_private);
        assert_eq!(priv_lib[0].unread_count, 0);
        assert_eq!(db2.list_history(10, 0).unwrap().len(), 0);
    }

    #[test]
    fn private_restore_skips_non_favorite_history_and_preserves_normal_library() {
        let db = MangaDb::open_in_memory().unwrap();
        let existing = db
            .upsert_manga(&crate::model::MangaItem {
                source_id: 6901,
                url: "/g/999".into(),
                title: "Existing Normal Title".into(),
                in_library: true,
                is_private: false,
                ..Default::default()
            })
            .unwrap();
        assert!(!existing.is_private);

        // Craft a raw Tachiyomi-style protobuf backup with:
        // - Category "Secret Cat" (order 0) -> must NOT leak into normal categories on private restore
        // - Manga 1: favorite = false (field 100 = 0), same (source_id, url) as existing Normal manga -> must be skipped
        // - Manga 2: favorite = true (field 100 unset), private manga -> must restore into Private Library
        let mut pb = Vec::new();
        let mut cb = Vec::new();
        write_str(&mut cb, 1, "Secret Cat");
        write_tag(&mut cb, 2, 0);
        write_varint(&mut cb, 0);
        write_bytes(&mut pb, 2, &cb);

        let mut m1 = Vec::new();
        write_i64(&mut m1, 1, 6901);
        write_str(&mut m1, 2, "/g/999");
        write_str(&mut m1, 3, "Non-Fav History Entry");
        write_tag(&mut m1, 100, 0);
        write_varint(&mut m1, 0);
        write_bytes(&mut pb, 1, &m1);

        let mut m2 = Vec::new();
        write_i64(&mut m2, 1, 6901);
        write_str(&mut m2, 2, "/g/777");
        write_str(&mut m2, 3, "Fav Private Entry");
        write_tag(&mut m2, 17, 0);
        write_varint(&mut m2, 0);
        write_bytes(&mut pb, 1, &m2);

        let mut db_mut = db;
        let stats = restore_tachibk_bytes_to(&mut db_mut, &pb, true).unwrap();
        assert_eq!(stats.manga_count, 1);
        assert_eq!(stats.category_count, 0);
        assert!(db_mut.list_categories().unwrap().is_empty());

        let norm = db_mut.list_library(None, "", 0).unwrap();
        assert_eq!(norm.len(), 1);
        assert_eq!(norm[0].title, "Existing Normal Title");
        assert!(!norm[0].is_private);

        let priv_lib = db_mut.list_private_library("", 0).unwrap();
        assert_eq!(priv_lib.len(), 1);
        assert_eq!(priv_lib[0].title, "Fav Private Entry");
    }

    /// An Aniyomi backup keeps manga in field 1 and anime in field 3 or 501 (which one depends on
    /// the version), with separate anime categories (4 / 502) and anime source names (103 / 503).
    /// An episode's "lastSecondSeen" and "totalSeconds" are in fact milliseconds.
    #[test]
    fn aniyomi_backup_brings_its_anime_to_the_anime_side() {
        let cat = |name: &str| {
            let mut c = Vec::new();
            write_str(&mut c, 1, name);
            write_tag(&mut c, 2, 0);
            write_varint(&mut c, 0);
            c
        };
        let mut pb = Vec::new();
        write_bytes(&mut pb, 2, &cat("Reading"));
        write_bytes(&mut pb, 4, &cat("Watching"));
        let mut manga = Vec::new();
        write_i64(&mut manga, 1, 11);
        write_str(&mut manga, 2, "/m/1");
        write_str(&mut manga, 3, "Some Manga");
        write_tag(&mut manga, 17, 0);
        write_varint(&mut manga, 0);
        write_bytes(&mut pb, 1, &manga);
        let ep = |url: &str, num: f32, seen: bool, at_s: u64, total_s: u64| {
            let mut e = Vec::new();
            write_str(&mut e, 1, url);
            write_str(&mut e, 2, &format!("Episode {num}"));
            write_tag(&mut e, 4, 0);
            write_varint(&mut e, seen as u64);
            write_tag(&mut e, 6, 0);
            write_varint(&mut e, at_s);
            write_tag(&mut e, 9, 5);
            e.extend_from_slice(&num.to_le_bytes());
            write_tag(&mut e, 16, 0);
            write_varint(&mut e, total_s);
            e
        };
        let mut anime = Vec::new();
        write_i64(&mut anime, 1, 77);
        write_str(&mut anime, 2, "/a/1");
        write_str(&mut anime, 3, "Frieren");
        write_bytes(&mut anime, 16, &ep("/e/1", 1.0, true, 0, 1_440_000));
        write_bytes(&mut anime, 16, &ep("/e/2", 2.0, false, 754_000, 1_440_000));
        write_tag(&mut anime, 17, 0);
        write_varint(&mut anime, 0);
        let mut h = Vec::new();
        write_str(&mut h, 1, "/e/1");
        write_i64(&mut h, 2, 1_700_000_000_000);
        write_bytes(&mut anime, 104, &h);
        write_bytes(&mut pb, 3, &anime);
        let mut src = Vec::new();
        write_str(&mut src, 1, "AniZone");
        write_i64(&mut src, 2, 77);
        write_bytes(&mut pb, 103, &src);
        let mut legacy = Vec::new();
        write_i64(&mut legacy, 1, 78);
        write_str(&mut legacy, 2, "/a/2");
        write_str(&mut legacy, 3, "Older Aniyomi Anime");
        write_bytes(&mut pb, 501, &legacy);

        let mut db = MangaDb::open_in_memory().unwrap();
        let stats = restore_tachibk_bytes_to(&mut db, &pb, false).unwrap();
        assert_eq!((stats.manga_count, stats.anime_count), (1, 2));
        let cats = db.list_categories().unwrap();
        let id_of = |n: &str| cats.iter().find(|c| c.name == n).map(|c| c.id).unwrap();
        let mangas = db.list_library(None, "", 0).unwrap();
        assert_eq!(mangas.iter().map(|m| m.title.as_str()).collect::<Vec<_>>(), ["Some Manga"]);
        assert_eq!(mangas[0].category_id, id_of("Reading"));
        let animes = db.list_library(None, "", 1).unwrap();
        let fr = animes.iter().find(|a| a.title == "Frieren").expect("anime restored");
        assert!(animes.iter().any(|a| a.title == "Older Aniyomi Anime"), "the older layout too");
        assert_eq!(fr.category_id, id_of("Watching"), "anime categories are Aniyomi's own list");
        let eps = db.list_chapters(fr.id).unwrap();
        let e2 = eps.iter().find(|e| e.url == "/e/2").unwrap();
        assert_eq!((e2.position_ms, e2.duration_ms, e2.last_page_read), (754_000, 1_440_000, 0), "Aniyomi keeps milliseconds, despite the field names");
        assert!(eps.iter().find(|e| e.url == "/e/1").unwrap().read);
        assert_eq!(db.list_history(10, 1).unwrap().len(), 1);
        assert_eq!(db.list_source_names().get(&77).map(String::as_str), Some("AniZone"));
    }

    fn two_kinds(private_anime: bool) -> MangaDb {
        let db = MangaDb::open_in_memory().unwrap();
        let m = db
            .upsert_manga(&crate::model::MangaItem { source_id: 5, url: "/m".into(), title: "Berserk".into(), in_library: true, ..Default::default() })
            .unwrap();
        db.sync_chapters(m.id, &[crate::model::ChapterItem { url: "/c/1".into(), name: "Ch. 1".into(), chapter_number: 1.0, ..Default::default() }], 1)
            .unwrap();
        let a = db
            .upsert_manga(&crate::model::MangaItem {
                source_id: 9,
                url: "/a".into(),
                title: "Frieren".into(),
                in_library: true,
                kind: 1,
                ..Default::default()
            })
            .unwrap();
        db.sync_chapters(
            a.id,
            &[
                crate::model::ChapterItem { url: "/e/2".into(), name: "Episode 2".into(), chapter_number: 2.0, ..Default::default() },
                crate::model::ChapterItem { url: "/e/1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() },
            ],
            1,
        )
        .unwrap();
        let eps = db.list_chapters(a.id).unwrap();
        let e1 = eps.iter().find(|e| e.url == "/e/1").unwrap();
        db.set_chapter_read(e1.id, true).unwrap();
        let e2 = eps.iter().find(|e| e.url == "/e/2").unwrap();
        db.set_episode_position(e2.id, 418_000, 1_471_000).unwrap();
        db.update_chapter_progress(e2.id, a.id, 0, 0, false, 9000, true).unwrap();
        if private_anime {
            db.set_manga_private(a.id, true, true).unwrap();
        }
        db
    }

    #[test]
    fn anime_round_trip_keeps_kind_and_positions() {
        let db1 = two_kinds(false);
        let tmp = std::env::temp_dir().join("holo_anime_round_trip.tachibk");
        let created = create_tachibk_file(&db1, &tmp).unwrap();
        assert_eq!((created.manga_count, created.anime_count), (1, 1));
        let mut db2 = MangaDb::open_in_memory().unwrap();
        let restored = restore_tachibk_file(&mut db2, &tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!((restored.manga_count, restored.anime_count), (1, 1));
        assert_eq!(db2.list_library(None, "", 0).unwrap().len(), 1, "manga stays manga");
        let anime = db2.list_library(None, "", 1).unwrap();
        assert_eq!(anime.len(), 1);
        assert_eq!(anime[0].title, "Frieren");
        let eps = db2.list_chapters(anime[0].id).unwrap();
        let e1 = eps.iter().find(|e| e.url == "/e/1").unwrap();
        let e2 = eps.iter().find(|e| e.url == "/e/2").unwrap();
        assert!(e1.read, "watched episode stays watched");
        assert_eq!((e2.position_ms, e2.duration_ms), (418_000, 1_471_000), "the stopped-at spot comes back");
        assert_eq!(db2.list_history(10, 1).unwrap().len(), 1, "anime history comes back");
    }

    #[test]
    fn field_one_holds_manga_only() {
        let db1 = two_kinds(false);
        let tmp = std::env::temp_dir().join("holo_anime_field_one.tachibk");
        create_tachibk_file(&db1, &tmp).unwrap();
        let gz = std::fs::read(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        let mut pb = Vec::new();
        GzDecoder::new(&gz[..]).read_to_end(&mut pb).unwrap();
        let mut titles = Vec::new();
        for_each_field(&pb, |f, wt, _, b| {
            if (f, wt) == (1, 2) {
                titles.push(parse_manga(b, false).title);
            }
        });
        assert_eq!(titles, vec!["Berserk".to_string()], "Mihon reading this file sees manga only");
    }

    /// Released Aniyomi (0.18) reads anime from 501, anime categories from 502 and anime sources
    /// from 503, and takes that layout when field 103 lists anime sources; an episode's spot and
    /// length go in 6 and 16, in milliseconds. Mihon skips all of it. Checked on a phone with
    /// Aniyomi 0.18.2.1 and Mihon 0.21.3.
    #[test]
    fn our_backup_is_laid_out_the_way_aniyomi_reads_anime() {
        let db1 = two_kinds(false);
        let cat = db1.add_category("Watching").unwrap();
        db1.upsert_source_name(9, "AniZone").unwrap();
        let fr = db1.list_library(None, "", 1).unwrap()[0].clone();
        db1.set_manga_category(fr.id, cat).unwrap();
        let tmp = std::env::temp_dir().join("holo_anime_aniyomi_layout.tachibk");
        create_tachibk_file(&db1, &tmp).unwrap();
        let gz = std::fs::read(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        let mut pb = Vec::new();
        GzDecoder::new(&gz[..]).read_to_end(&mut pb).unwrap();
        let (mut anime, mut anime_cats, mut sources_503, mut sources_103, mut elsewhere) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), false);
        let ids = |b: &[u8], out: &mut Vec<i64>| for_each_field(b, |sf, swt, sv, _| if (sf, swt) == (2, 0) { out.push(sv as i64) });
        for_each_field(&pb, |f, wt, _, b| match (f, wt) {
            (501, 2) => anime.push(b.to_vec()),
            (502, 2) => for_each_field(b, |cf, cwt, _, cb| if (cf, cwt) == (1, 2) { anime_cats.push(as_str(cb)) }),
            (503, 2) => ids(b, &mut sources_503),
            (103, 2) => ids(b, &mut sources_103),
            (3 | 4 | HOLO_ANIME, _) => elsewhere = true,
            _ => {}
        });
        assert!(!elsewhere, "anime only where released Aniyomi looks");
        assert_eq!(anime.len(), 1);
        assert_eq!(anime_cats, vec!["Watching".to_string()]);
        assert_eq!(sources_503, vec![9]);
        assert!(sources_103.is_empty(), "a 103 list makes released Aniyomi read the file the old way");
        assert!(!aniyomi_reads_it_the_old_way(&pb));
        let mut seconds = Vec::new();
        let mut cats = Vec::new();
        for_each_field(&anime[0], |f, wt, v, b| match (f, wt) {
            (16, 2) => {
                let (mut url, mut at, mut total) = (String::new(), 0, 0);
                for_each_field(b, |ef, ewt, ev, eb| match (ef, ewt) {
                    (1, 2) => url = as_str(eb),
                    (6, 0) => at = ev,
                    (16, 0) => total = ev,
                    _ => {}
                });
                seconds.push((url, at, total));
            }
            (17, 0) => cats.push(v),
            _ => {}
        });
        seconds.sort();
        assert_eq!(seconds, vec![("/e/1".to_string(), 0, 0), ("/e/2".to_string(), 418_000, 1_471_000)], "milliseconds");
        assert_eq!(cats, vec![0], "first of Aniyomi's anime categories");
    }

    #[test]
    fn older_holo_backups_with_anime_in_holos_own_field_still_restore() {
        let mut anime = Vec::new();
        write_i64(&mut anime, 1, 9);
        write_str(&mut anime, 2, "/a");
        write_str(&mut anime, 3, "Frieren");
        let mut ep = Vec::new();
        write_str(&mut ep, 1, "/e/2");
        write_str(&mut ep, 2, "Episode 2");
        write_i64(&mut ep, 6, 0);
        write_i64(&mut ep, EP_POSITION, 418_000);
        write_i64(&mut ep, EP_DURATION, 1_471_000);
        write_bytes(&mut anime, 16, &ep);
        let mut pb = Vec::new();
        write_bytes(&mut pb, HOLO_ANIME, &anime);
        let mut db = MangaDb::open_in_memory().unwrap();
        assert_eq!(restore_tachibk_bytes_to(&mut db, &pb, false).unwrap().anime_count, 1);
        let a = &db.list_library(None, "", 1).unwrap()[0];
        let e = &db.list_chapters(a.id).unwrap()[0];
        assert_eq!((e.position_ms, e.duration_ms), (418_000, 1_471_000));
    }

    #[test]
    fn a_new_backup_restored_into_holo_keeps_anime_categories_and_spots() {
        let db1 = two_kinds(false);
        let cat = db1.add_category("Watching").unwrap();
        let fr = db1.list_library(None, "", 1).unwrap()[0].clone();
        db1.set_manga_category(fr.id, cat).unwrap();
        let tmp = std::env::temp_dir().join("holo_anime_cat_round_trip.tachibk");
        create_tachibk_file(&db1, &tmp).unwrap();
        let mut db2 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_file(&mut db2, &tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        let cats = db2.list_categories().unwrap();
        assert_eq!(cats.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Watching"], "one category, not one per list");
        let a = &db2.list_library(None, "", 1).unwrap()[0];
        assert_eq!(a.category_id, cats[0].id);
        assert_eq!(db2.list_library(None, "", 0).unwrap()[0].category_id, 0, "the manga stays uncategorised");
        let e2 = db2.list_chapters(a.id).unwrap().into_iter().find(|e| e.url == "/e/2").unwrap();
        assert_eq!((e2.position_ms, e2.duration_ms), (418_000, 1_471_000), "to the millisecond, not rounded to seconds");
    }

    const YUZONO_META: &str = r#"{"meta":{"name":"Yūzōnō","shortName":"YZN","website":"https://yuzono.github.io","signingKeyFingerprint":"0ab1"}}"#;
    const KEIYOUSHI_META: &str = r#"{"index_v2":"https://github.com/keiyoushi/extensions/raw/repo/index.pb","meta":{"name":"Keiyoushi","website":"https://keiyoushi.github.io","signingKeyFingerprint":"9add655a"}}"#;

    #[test]
    fn a_lists_details_are_read_from_its_repo_json() {
        let m = crate::model::parse_repo_meta(KEIYOUSHI_META).unwrap();
        assert_eq!((m.name.as_str(), m.short_name.as_str(), m.website.as_str(), m.signing_key.as_str()), ("Keiyoushi", "", "https://keiyoushi.github.io", "9add655a"));
        assert!(crate::model::parse_repo_meta(r#"{"meta":{"name":"x"}}"#).is_none(), "no signing key: not usable by Mihon");
        assert!(crate::model::parse_repo_meta("<html>").is_none());
    }

    /// Mihon and Aniyomi reject the whole file ("Backup file is corrupted") when a list in field
    /// 106 lacks its website (4) or signing key (5). Lists whose details Holo knows go there in
    /// full; every list also goes into Holo's own field, so Holo restores all of them.
    #[test]
    fn only_lists_with_full_details_go_where_mihon_reads_them() {
        let db1 = MangaDb::open_in_memory().unwrap();
        db1.add_repo("https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json", "keiyoushi/extensions").unwrap();
        db1.add_repo("https://example.org/repo/index.min.json", "example/repo").unwrap();
        db1.set_repo_meta("https://raw.githubusercontent.com/keiyoushi/extensions/repo", &crate::model::parse_repo_meta(KEIYOUSHI_META).unwrap()).unwrap();
        let tmp = std::env::temp_dir().join("holo_repo_meta.tachibk");
        create_tachibk_file(&db1, &tmp).unwrap();
        let mut pb = Vec::new();
        GzDecoder::new(&std::fs::read(&tmp).unwrap()[..]).read_to_end(&mut pb).unwrap();
        let (mut mihon, mut holo) = (Vec::new(), Vec::new());
        for_each_field(&pb, |f, wt, _, b| {
            let mut entry = Vec::new();
            for_each_field(b, |ef, ewt, _, eb| if ewt == 2 { entry.push((ef, as_str(eb))) });
            match (f, wt) {
                (106, 2) => mihon.push(entry),
                (HOLO_REPOS, 2) => holo.push(entry),
                _ => {}
            }
        });
        assert_eq!(
            mihon,
            vec![vec![(1, "https://raw.githubusercontent.com/keiyoushi/extensions/repo".to_string()), (2, "Keiyoushi".into()), (4, "https://keiyoushi.github.io".into()), (5, "9add655a".into())]]
        );
        assert_eq!(holo.len(), 2, "Holo keeps both lists");

        let mut db2 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_file(&mut db2, &tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(db2.list_repos().unwrap().len(), 2, "no list twice although Keiyoushi is in both fields");
        assert_eq!(db2.repo_metas().get("https://raw.githubusercontent.com/keiyoushi/extensions/repo").map(|m| m.website.as_str()), Some("https://keiyoushi.github.io"));
    }

    /// Released Aniyomi's own check (BackupDetector): the old layout when the "old" mark (500)
    /// is missing or true and a 103 list is there. The old layout reads anime from 3, anime
    /// categories from 4, and lists from 107 / 108, so ours would lose all of them.
    fn aniyomi_reads_it_the_old_way(pb: &[u8]) -> bool {
        let (mut legacy, mut sources) = (true, false);
        for_each_field(pb, |f, wt, v, _| match (f, wt) {
            (500, 0) => legacy = v != 0,
            (103, 2) => sources = true,
            _ => {}
        });
        legacy && sources
    }

    fn repo_fields(pb: &[u8], field: u32) -> Vec<Vec<(u32, String)>> {
        let mut out = Vec::new();
        for_each_field(pb, |f, wt, _, b| {
            if (f, wt) == (field, 2) {
                let mut entry = Vec::new();
                for_each_field(b, |ef, ewt, ev, eb| match ewt {
                    2 => entry.push((ef, as_str(eb))),
                    0 => entry.push((ef, ev.to_string())),
                    _ => {}
                });
                out.push(entry);
            }
        });
        out
    }

    #[test]
    fn our_backup_says_it_is_the_new_aniyomi_layout() {
        let db1 = two_kinds(false);
        let tmp = std::env::temp_dir().join("holo_anime_new_mark.tachibk");
        create_tachibk_file(&db1, &tmp).unwrap();
        let mut pb = Vec::new();
        GzDecoder::new(&std::fs::read(&tmp).unwrap()[..]).read_to_end(&mut pb).unwrap();
        let _ = std::fs::remove_file(&tmp);
        let mut mark = None;
        for_each_field(&pb, |f, wt, v, _| if (f, wt) == (500, 0) { mark = Some(v) });
        assert_eq!(mark, Some(0), "written out, as Aniyomi itself does");
    }

    /// Mihon keeps manga lists in 106; released Aniyomi keeps anime lists in 505, addressed by
    /// their repo.json. A list nobody has loaded yet (side unknown) goes to 106 as before.
    #[test]
    fn anime_lists_go_where_aniyomi_keeps_them() {
        let db1 = MangaDb::open_in_memory().unwrap();
        let manga = "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json";
        let anime = "https://raw.githubusercontent.com/yuzono/anime-repo/repo/index.min.json";
        db1.add_repo(manga, "keiyoushi").unwrap();
        db1.add_repo(anime, "yuzono").unwrap();
        db1.set_repo_meta(manga, &crate::model::parse_repo_meta(KEIYOUSHI_META).unwrap()).unwrap();
        db1.set_repo_meta(anime, &crate::model::parse_repo_meta(YUZONO_META).unwrap()).unwrap();
        db1.set_repo_sides(manga, true, false).unwrap();
        db1.set_repo_sides(anime, false, true).unwrap();
        let tmp = std::env::temp_dir().join("holo_repo_sides.tachibk");
        create_tachibk_file(&db1, &tmp).unwrap();
        let mut pb = Vec::new();
        GzDecoder::new(&std::fs::read(&tmp).unwrap()[..]).read_to_end(&mut pb).unwrap();
        let mihon = repo_fields(&pb, 106);
        assert_eq!(mihon.len(), 1);
        assert_eq!(mihon[0][0], (1, "https://raw.githubusercontent.com/keiyoushi/extensions/repo".to_string()));
        assert_eq!(
            repo_fields(&pb, 505),
            vec![vec![
                (1, "https://raw.githubusercontent.com/yuzono/anime-repo/repo/repo.json".to_string()),
                (2, "Yūzōnō".into()),
                (3, "YZN".into()),
                (5, "0ab1".into()),
                (4, "https://yuzono.github.io".into()),
                (7, "1".into()),
            ]]
        );

        let mut db2 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_file(&mut db2, &tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(db2.list_repos().unwrap().len(), 2);
        assert_eq!(db2.repo_metas().get("https://raw.githubusercontent.com/yuzono/anime-repo/repo").map(|m| m.signing_key.as_str()), Some("0ab1"));
    }

    #[test]
    fn an_aniyomi_anime_list_restores_as_a_list_holo_can_load() {
        let mut store = Vec::new();
        write_str(&mut store, 1, "https://raw.githubusercontent.com/yuzono/anime-repo/repo/repo.json");
        write_str(&mut store, 2, "Yūzōnō");
        write_str(&mut store, 5, "0ab1");
        write_str(&mut store, 4, "https://yuzono.github.io");
        let mut pb = Vec::new();
        write_i64(&mut pb, 500, 0);
        write_bytes(&mut pb, 505, &store);
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &pb).unwrap();
        let urls: Vec<String> = db.list_repos().unwrap().into_iter().map(|r| r.url).collect();
        assert_eq!(urls, vec!["https://raw.githubusercontent.com/yuzono/anime-repo/repo".to_string()], "the folder, not repo.json");
        assert_eq!(db.repo_metas().get("https://raw.githubusercontent.com/yuzono/anime-repo/repo").map(|m| m.name.as_str()), Some("Yūzōnō"));
    }

    /// An old-layout Aniyomi file uses 106 for installed extensions (package name and the app
    /// itself), 107 for anime lists and 108 for manga lists.
    #[test]
    fn an_old_aniyomi_backup_brings_its_lists_not_its_extensions() {
        let mut src = Vec::new();
        write_str(&mut src, 1, "AniZone");
        write_i64(&mut src, 2, 9);
        let mut ext = Vec::new();
        write_str(&mut ext, 1, "eu.kanade.tachiyomi.animeextension.en.anizone");
        write_bytes(&mut ext, 2, b"PK-apk");
        let mut anime_store = Vec::new();
        write_str(&mut anime_store, 1, "https://example.org/anime/repo.json");
        write_str(&mut anime_store, 2, "Anime list");
        write_str(&mut anime_store, 5, "aa");
        write_str(&mut anime_store, 4, "https://example.org");
        let mut manga_repo = Vec::new();
        write_str(&mut manga_repo, 1, "https://example.org/manga");
        write_str(&mut manga_repo, 2, "Manga list");
        write_str(&mut manga_repo, 4, "https://example.org");
        write_str(&mut manga_repo, 5, "bb");
        let mut pb = Vec::new();
        write_bytes(&mut pb, 103, &src);
        write_bytes(&mut pb, 106, &ext);
        write_bytes(&mut pb, 107, &anime_store);
        write_bytes(&mut pb, 108, &manga_repo);
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &pb).unwrap();
        let mut urls: Vec<String> = db.list_repos().unwrap().into_iter().map(|r| r.url).collect();
        urls.sort();
        assert_eq!(urls, vec!["https://example.org/anime".to_string(), "https://example.org/manga".to_string()]);
    }

    #[test]
    fn private_backup_carries_private_anime_only() {
        let db1 = two_kinds(true);
        let tmp = std::env::temp_dir().join("holo_anime_private.tachibk");
        let normal = create_tachibk_file_filtered(&db1, &tmp, false).unwrap();
        assert_eq!((normal.manga_count, normal.anime_count), (1, 0));
        let private = create_tachibk_file_filtered(&db1, &tmp, true).unwrap();
        assert_eq!((private.manga_count, private.anime_count), (0, 1));
        let mut db2 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_file_to(&mut db2, &tmp, true).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(db2.list_private_library("", 1).unwrap().len(), 1);
        assert!(db2.list_library(None, "", 1).unwrap().is_empty());
    }

    #[test]
    fn stats_label_names_anime_only_when_there_is_some() {
        let mut st = BackupStats { manga_count: 3, ..Default::default() };
        assert_eq!(st.titles_label(), "3 manga");
        st.anime_count = 1;
        assert_eq!(st.titles_label(), "3 manga and 1 anime");
        st.manga_count = 0;
        assert_eq!(st.titles_label(), "1 anime");
    }

    /// A backup made on another device names local manga by that device's folders. The
    /// same folder name under this device's local manga folder takes their place.
    fn local_manga_from(other_dir: &str, sep: char) {
        let here = std::env::temp_dir().join(format!("holo-local-{}-{}-{}", std::process::id(), sep as u32, other_dir.len()));
        let _ = std::fs::remove_dir_all(&here);
        std::fs::create_dir_all(here.join("One Piece")).unwrap();
        let theirs = if other_dir.is_empty() { "One Piece".to_string() } else { format!("{other_dir}{sep}One Piece") };
        let ch_theirs = format!("{theirs}{sep}Ch 1.cbz");

        let db1 = MangaDb::open_in_memory().unwrap();
        let m = db1
            .upsert_manga(&crate::model::MangaItem {
                source_id: crate::model::LOCAL_SOURCE_ID,
                url: theirs.clone(),
                title: "One Piece".into(),
                thumbnail_url: format!("{theirs}{sep}cover.jpg"),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        db1.sync_chapters(m.id, &[crate::model::ChapterItem { url: ch_theirs.clone(), name: "Ch 1".into(), ..Default::default() }], 500)
            .unwrap();
        let chs = db1.list_chapters(m.id).unwrap();
        db1.update_chapter_progress(chs[0].id, m.id, 5, 5, true, 9000, true).unwrap();
        let file = here.join("b.tachibk");
        create_tachibk_file(&db1, &file).unwrap();

        let mut db2 = MangaDb::open_in_memory().unwrap();
        let mut st = db2.load_settings();
        st.local_dir = here.to_string_lossy().into_owned();
        db2.save_settings(&st).unwrap();
        restore_tachibk_file(&mut db2, &file).unwrap();
        let lib = db2.list_library(None, "", 0).unwrap();
        let folder = here.join("One Piece");
        assert_eq!(lib[0].url, folder.to_string_lossy(), "points at this device's folder");
        assert_eq!(lib[0].thumbnail_url, folder.join("cover.jpg").to_string_lossy());
        let ch = db2.list_chapters(lib[0].id).unwrap();
        assert_eq!(ch[0].url, folder.join("Ch 1.cbz").to_string_lossy());
        assert!(ch[0].read, "the read mark comes along");
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn local_manga_from_a_phone_backup_find_their_folder_here() {
        local_manga_from("/storage/emulated/0/Manga", '/');
    }

    #[test]
    fn local_manga_from_a_windows_backup_find_their_folder_here() {
        local_manga_from(r"C:\Users\me\Manga", '\\');
    }

    #[test]
    fn local_manga_from_mihon_named_by_folder_alone_find_it_here() {
        local_manga_from("", '/');
    }

    #[test]
    fn a_library_title_keeps_its_history_however_much_else_was_browsed() {
        use crate::model::{ChapterItem, MangaItem};
        let db1 = MangaDb::open_in_memory().unwrap();
        let kept = db1
            .upsert_manga(&MangaItem { source_id: 1, url: "/lib".into(), title: "In library".into(), in_library: true, ..Default::default() })
            .unwrap();
        db1.sync_chapters(kept.id, &[ChapterItem { url: "/lib/1".into(), name: "1".into(), ..Default::default() }], 10).unwrap();
        let ch = db1.list_chapters(kept.id).unwrap();
        db1.update_chapter_progress(ch[0].id, kept.id, 2, 10, false, 1_000, true).unwrap();
        // Browsing afterwards: 5,000 newer history entries on a title not in the library.
        let browsed = db1
            .upsert_manga(&MangaItem { source_id: 1, url: "/seen".into(), title: "Only browsed".into(), ..Default::default() })
            .unwrap();
        let many: Vec<ChapterItem> = (0..5000).map(|i| ChapterItem { url: format!("/seen/{i}"), name: i.to_string(), ..Default::default() }).collect();
        db1.sync_chapters(browsed.id, &many, 10).unwrap();
        for (i, c) in db1.list_chapters(browsed.id).unwrap().iter().enumerate() {
            db1.update_chapter_progress(c.id, browsed.id, 1, 10, false, 2_000 + i as i64, true).unwrap();
        }
        let path = std::env::temp_dir().join(format!("holo-hist-{}.tachibk", std::process::id()));
        let made = create_tachibk_file(&db1, &path).unwrap();
        assert_eq!(made.history_count, 1, "the library title's history is in the backup");
        let mut db2 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_file(&mut db2, &path).unwrap();
        let _ = std::fs::remove_file(&path);
        let h = db2.list_history(10, 0).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].chapter_url, "/lib/1");
    }

    /// A library with two categories, a title in the second one with every detail filled
    /// in, two chapters with progress and history, a source name and a repo.
    fn detailed_library() -> MangaDb {
        use crate::model::{ChapterItem, MangaItem};
        let db = MangaDb::open_in_memory().unwrap();
        db.add_category("Reading").unwrap();
        let later = db.add_category("Later").unwrap();
        let m = db
            .upsert_manga(&MangaItem {
                source_id: 4242,
                url: "/m/vinland".into(),
                title: "Vinland Saga".into(),
                author: "Makoto Yukimura".into(),
                artist: "Yukimura".into(),
                description: "Thorfinn grows up.".into(),
                genre: "Action, History".into(),
                status: 2,
                thumbnail_url: "https://example.com/v.jpg".into(),
                in_library: true,
                category_id: later,
                ..Default::default()
            })
            .unwrap();
        db.sync_chapters(
            m.id,
            &[
                ChapterItem { url: "/c/2".into(), name: "Ch. 12.5".into(), scanlator: "Team A".into(), chapter_number: 12.5, date_upload: 1_700_000_000_000, ..Default::default() },
                ChapterItem { url: "/c/1".into(), name: "Ch. 1".into(), scanlator: "Team A".into(), chapter_number: 1.0, date_upload: 1_600_000_000_000, ..Default::default() },
            ],
            500,
        )
        .unwrap();
        let chs = db.list_chapters(m.id).unwrap();
        let c1 = chs.iter().find(|c| c.url == "/c/1").unwrap();
        let c2 = chs.iter().find(|c| c.url == "/c/2").unwrap();
        db.update_chapter_progress(c1.id, m.id, 30, 31, true, 1_000_000, true).unwrap();
        db.update_chapter_progress(c2.id, m.id, 7, 40, false, 2_000_000, true).unwrap();
        db.upsert_source_name(4242, "MangaSite (EN)").unwrap();
        db.add_repo("https://example.com/repo/index.min.json", "Example repo").unwrap();
        db
    }

    fn temp_backup(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("holo-{}-{name}", std::process::id()))
    }

    #[test]
    fn a_restored_backup_keeps_every_detail() {
        let db1 = detailed_library();
        let path = temp_backup("detail.tachibk");
        create_tachibk_file(&db1, &path).unwrap();
        let mut db2 = MangaDb::open_in_memory().unwrap();
        let got = restore_tachibk_file(&mut db2, &path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!((got.manga_count, got.chapter_count, got.history_count, got.repo_count), (1, 2, 2, 1));

        let lib = db2.list_library(None, "", 0).unwrap();
        assert_eq!(lib.len(), 1);
        let m = &lib[0];
        assert_eq!(m.title, "Vinland Saga");
        assert_eq!(m.author, "Makoto Yukimura");
        assert_eq!(m.artist, "Yukimura");
        assert_eq!(m.description, "Thorfinn grows up.");
        assert_eq!(m.genre, "Action, History");
        assert_eq!(m.status, 2);
        assert_eq!(m.thumbnail_url, "https://example.com/v.jpg");
        let cats = db2.list_categories().unwrap();
        let names: Vec<&str> = cats.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"Reading") && names.contains(&"Later"), "{names:?}");
        let later = cats.iter().find(|c| c.name == "Later").unwrap();
        assert_eq!(m.category_id, later.id, "the title stays in its own category");

        let chs = db2.list_chapters(m.id).unwrap();
        let c1 = chs.iter().find(|c| c.url == "/c/1").unwrap();
        let c2 = chs.iter().find(|c| c.url == "/c/2").unwrap();
        assert!(c1.read && !c2.read);
        assert_eq!(c2.last_page_read, 7, "half-read chapter keeps its page");
        assert_eq!(c2.chapter_number, 12.5);
        assert_eq!(c2.scanlator, "Team A");
        assert_eq!(c2.date_upload, 1_700_000_000_000);
        let order: Vec<&str> = chs.iter().map(|c| c.url.as_str()).collect();
        let before: Vec<String> = db1.list_chapters(db1.list_library(None, "", 0).unwrap()[0].id).unwrap().into_iter().map(|c| c.url).collect();
        assert_eq!(order, before, "chapter order is kept");

        let mut hist: Vec<(String, i64)> = db2.history_of_manga(m.id).unwrap();
        hist.sort();
        assert_eq!(hist, vec![("/c/1".to_string(), 1_000_000), ("/c/2".to_string(), 2_000_000)]);
        assert_eq!(db2.list_source_names().get(&4242).map(String::as_str), Some("MangaSite (EN)"));
        let repos = db2.list_repos().unwrap();
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].url, "https://example.com/repo/index.min.json");
    }

    fn snapshot(db: &MangaDb) -> (usize, usize, usize, usize, usize, Vec<(String, bool, i32)>) {
        let lib = db.list_library(None, "", 0).unwrap();
        let mut chs = Vec::new();
        let mut hist = 0;
        for m in &lib {
            for c in db.list_chapters(m.id).unwrap() {
                chs.push((c.url, c.read, c.last_page_read));
            }
            hist += db.history_of_manga(m.id).unwrap().len();
        }
        chs.sort();
        (lib.len(), chs.len(), hist, db.list_categories().unwrap().len(), db.list_repos().unwrap().len(), chs)
    }

    #[test]
    fn restoring_the_same_backup_twice_adds_nothing() {
        let db1 = detailed_library();
        let path = temp_backup("twice.tachibk");
        create_tachibk_file(&db1, &path).unwrap();
        let mut db2 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_file(&mut db2, &path).unwrap();
        let once = snapshot(&db2);
        restore_tachibk_file(&mut db2, &path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(snapshot(&db2), once);
        // And a backup restored onto the library it came from changes nothing either.
        let mut db1 = db1;
        let path = temp_backup("self.tachibk");
        create_tachibk_file(&db1, &path).unwrap();
        let before = snapshot(&db1);
        restore_tachibk_file(&mut db1, &path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(snapshot(&db1), before);
    }

    #[test]
    fn an_older_backup_never_undoes_newer_reading() {
        let mut db = detailed_library();
        let path = temp_backup("old.tachibk");
        create_tachibk_file(&db, &path).unwrap();
        // After the backup: chapter 12.5 finished, read later than before.
        let m = db.list_library(None, "", 0).unwrap()[0].clone();
        let c2 = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.url == "/c/2").unwrap();
        db.update_chapter_progress(c2.id, m.id, 39, 40, true, 9_000_000, true).unwrap();
        restore_tachibk_file(&mut db, &path).unwrap();
        let _ = std::fs::remove_file(&path);
        let c2 = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.url == "/c/2").unwrap();
        assert!(c2.read, "still read");
        assert_eq!(c2.last_page_read, 39, "still on the later page");
        let h: HashMap<String, i64> = db.history_of_manga(m.id).unwrap().into_iter().collect();
        assert_eq!(h["/c/2"], 9_000_000, "history keeps the newer time");
    }

    #[test]
    fn a_file_that_is_not_a_backup_is_refused_and_changes_nothing() {
        let mut db = detailed_library();
        let before = snapshot(&db);
        let png = [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, b'I', b'H', b'D', b'R', 0, 0, 1, 0, 0, 0, 1, 0, 8, 6, 0, 0, 0];
        let text = b"Hello, this is a text file and not a backup at all.\n".to_vec();
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(b"plain words inside a zip").unwrap();
        let zipped_text = gz.finish().unwrap();
        let good = {
            let p = temp_backup("cut.tachibk");
            create_tachibk_file(&db, &p).unwrap();
            let b = std::fs::read(&p).unwrap();
            let _ = std::fs::remove_file(&p);
            b
        };
        let cut = good[..good.len() / 2].to_vec();
        for (what, bytes) in [("picture", png.to_vec()), ("text", text), ("empty", Vec::new()), ("zipped text", zipped_text), ("cut short", cut)] {
            let r = restore_tachibk_bytes(&mut db, &bytes);
            assert!(r.is_err(), "{what}: should be refused, got {r:?}");
            assert_eq!(snapshot(&db), before, "{what}: library unchanged");
        }
    }

    #[test]
    fn a_backup_saved_in_a_folder_with_spaces_and_accents_restores() {
        let db1 = detailed_library();
        let dir = temp_backup("Mes sauvegardes été 漫画");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("holo manga backup (1).tachibk");
        create_tachibk_file(&db1, &path).unwrap();
        let mut db2 = MangaDb::open_in_memory().unwrap();
        let got = restore_tachibk_file(&mut db2, &path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got.manga_count, 1);
    }

    #[test]
    fn a_mihon_backup_with_parts_we_do_not_use_still_restores() {
        // Built the way Mihon writes one: tracking, flags, preferences and source
        // settings around the parts this app reads.
        let mut ch = Vec::new();
        write_str(&mut ch, 1, "/chapter/10");
        write_str(&mut ch, 2, "Chapter 10");
        write_i64(&mut ch, 4, 1);
        write_i64(&mut ch, 5, 1); // bookmark
        write_i64(&mut ch, 6, 0);
        write_i64(&mut ch, 7, 1_650_000_000_000); // date fetched
        write_tag(&mut ch, 9, 5);
        ch.extend_from_slice(&10.0f32.to_le_bytes());
        write_i64(&mut ch, 11, 1_700_000_000); // last modified
        // Mihon's real layout: field 4 is the address, field 10 a whole-number date.
        let track = mihon_track(2, 1234, false);
        let mut hist = Vec::new();
        write_str(&mut hist, 1, "/chapter/10");
        write_i64(&mut hist, 2, 1_690_000_000_000);
        write_i64(&mut hist, 3, 600_000); // time read
        let mut m = Vec::new();
        write_i64(&mut m, 1, 2499283573021220255);
        write_str(&mut m, 2, "/title/abc");
        write_str(&mut m, 3, "Frieren");
        write_i64(&mut m, 13, 1_640_000_000_000);
        write_i64(&mut m, 14, 1); // viewer
        write_bytes(&mut m, 16, &ch);
        write_tag(&mut m, 17, 0);
        write_varint(&mut m, 1);
        write_bytes(&mut m, 18, &track);
        write_i64(&mut m, 100, 1);
        write_i64(&mut m, 101, 0); // chapter flags
        write_bytes(&mut m, 104, &hist);
        write_str(&mut m, 105, "Excluded group");
        let mut pb = Vec::new();
        write_bytes(&mut pb, 1, &m);
        for (name, order) in [("Default-ish", 0i64), ("Fantasy", 1)] {
            let mut c = Vec::new();
            write_str(&mut c, 1, name);
            write_i64(&mut c, 2, order);
            write_i64(&mut c, 100, 0); // flags
            write_bytes(&mut pb, 2, &c);
        }
        let mut src = Vec::new();
        write_str(&mut src, 1, "MangaDex (EN)");
        write_i64(&mut src, 2, 2499283573021220255);
        write_bytes(&mut pb, 101, &src);
        let mut pref = Vec::new();
        write_str(&mut pref, 1, "pref_theme");
        write_bytes(&mut pref, 2, b"\x0a\x04dark");
        write_bytes(&mut pb, 104, &pref);
        write_bytes(&mut pb, 105, b"\x0a\x03abc");
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&pb).unwrap();
        let bytes = gz.finish().unwrap();

        let mut db = MangaDb::open_in_memory().unwrap();
        let got = restore_tachibk_bytes(&mut db, &bytes).unwrap();
        assert_eq!((got.manga_count, got.chapter_count, got.history_count), (1, 1, 1));
        let lib = db.list_library(None, "", 0).unwrap();
        assert_eq!(lib[0].title, "Frieren");
        let fantasy = db.list_categories().unwrap().into_iter().find(|c| c.name == "Fantasy").unwrap();
        assert_eq!(lib[0].category_id, fantasy.id);
        let chs = db.list_chapters(lib[0].id).unwrap();
        assert!(chs[0].read);
        assert_eq!(chs[0].chapter_number, 10.0);
        assert_eq!(db.list_source_names().get(&2499283573021220255).map(String::as_str), Some("MangaDex (EN)"));
        let links = db.list_tracks(lib[0].id).unwrap();
        assert_eq!((links.len(), links[0].tracker_id, links[0].remote_id), (1, 2, 1234));
    }

    #[test]
    fn the_newest_chapter_keeps_its_place_when_its_position_is_left_out() {
        // Backups leave out a position of 0 (the newest chapter). Chapter 3 comes last in
        // the backup's list, but it is the newest and must stay at the top.
        let chapter = |url: &str, name: &str, order: i64| {
            let mut ch = Vec::new();
            write_str(&mut ch, 1, url);
            write_str(&mut ch, 2, name);
            if order != 0 {
                write_i64(&mut ch, 10, order);
            }
            ch
        };
        let mut m = Vec::new();
        write_i64(&mut m, 1, 7);
        write_str(&mut m, 2, "/t");
        write_str(&mut m, 3, "Ichika");
        for (url, name, order) in [("/c2", "Chapter 2", 1), ("/c1", "Chapter 1", 2), ("/c3", "Chapter 3", 0)] {
            write_bytes(&mut m, 16, &chapter(url, name, order));
        }
        let mut pb = Vec::new();
        write_bytes(&mut pb, 1, &m);
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&pb).unwrap();
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &gz.finish().unwrap()).unwrap();
        let id = db.list_library(None, "", 0).unwrap()[0].id;
        let names: Vec<String> = db.list_chapters(id).unwrap().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Chapter 3", "Chapter 2", "Chapter 1"]);
    }

    #[test]
    fn a_backup_with_no_positions_keeps_its_own_order() {
        let mut m = Vec::new();
        write_i64(&mut m, 1, 7);
        write_str(&mut m, 2, "/t");
        write_str(&mut m, 3, "Old");
        for (url, name) in [("/c2", "Chapter 2"), ("/c1", "Chapter 1")] {
            let mut ch = Vec::new();
            write_str(&mut ch, 1, url);
            write_str(&mut ch, 2, name);
            write_bytes(&mut m, 16, &ch);
        }
        let mut pb = Vec::new();
        write_bytes(&mut pb, 1, &m);
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&pb).unwrap();
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &gz.finish().unwrap()).unwrap();
        let id = db.list_library(None, "", 0).unwrap()[0].id;
        let names: Vec<String> = db.list_chapters(id).unwrap().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Chapter 2", "Chapter 1"]);
    }

    /// A real backup file named by HOLO_BACKUP restores, and how long it took.
    #[test]
    #[ignore]
    fn real_backup_file_restores() {
        let Ok(path) = std::env::var("HOLO_BACKUP") else { return };
        let mut db = MangaDb::open_in_memory().unwrap();
        let t = std::time::Instant::now();
        let got = restore_tachibk_file(&mut db, Path::new(&path)).unwrap();
        println!("{path}: {got:?} in {:?}", t.elapsed());
        let out = temp_backup("again.tachibk");
        let t = std::time::Instant::now();
        let made = create_tachibk_file(&db, &out).unwrap();
        println!("made again: {made:?} in {:?}", t.elapsed());
        let _ = std::fs::remove_file(&out);
        assert_eq!(made.manga_count + made.anime_count, got.manga_count + got.anime_count);
    }

    #[test]
    fn a_private_backup_says_so_and_a_normal_one_does_not() {
        use crate::model::MangaItem;
        let db = MangaDb::open_in_memory().unwrap();
        db.upsert_manga(&MangaItem { source_id: 1, url: "/open".into(), title: "Open".into(), in_library: true, ..Default::default() }).unwrap();
        db.upsert_manga(&MangaItem { source_id: 1, url: "/hidden".into(), title: "Hidden".into(), in_library: true, is_private: true, ..Default::default() }).unwrap();
        let normal = temp_backup("normal.tachibk");
        let private = temp_backup("private.tachibk");
        create_tachibk_file_filtered(&db, &normal, false).unwrap();
        create_tachibk_file_filtered(&db, &private, true).unwrap();
        let junk = temp_backup("junk.tachibk");
        std::fs::write(&junk, b"not a backup").unwrap();
        let answers = (backup_file_is_private(&normal), backup_file_is_private(&private), backup_file_is_private(&junk), backup_file_is_private(&temp_backup("missing")));
        // The mark doesn't get in the way of restoring it.
        let mut db2 = MangaDb::open_in_memory().unwrap();
        let got = restore_tachibk_file_to(&mut db2, &private, true).unwrap();
        for p in [normal, private, junk] {
            let _ = std::fs::remove_file(p);
        }
        assert_eq!(answers, (false, true, false, false));
        assert_eq!(got.manga_count, 1);
    }

    #[test]
    fn a_backup_of_an_empty_library_says_it_is_empty() {
        let empty = MangaDb::open_in_memory().unwrap();
        let path = temp_backup("empty.tachibk");
        create_tachibk_file(&empty, &path).unwrap();
        let mut db = detailed_library();
        let before = snapshot(&db);
        let e = restore_tachibk_file(&mut db, &path).unwrap_err();
        let _ = std::fs::remove_file(&path);
        assert!(e.starts_with("This backup is empty"), "{e}");
        assert_eq!(snapshot(&db), before);
        // Same for a backup of a private library with nothing in it.
        create_tachibk_file_filtered(&empty, &path, true).unwrap();
        let e = restore_tachibk_file_to(&mut db, &path, true).unwrap_err();
        let _ = std::fs::remove_file(&path);
        assert!(e.starts_with("This backup is empty"), "{e}");
    }

    #[test]
    fn saving_where_the_app_cannot_write_says_why() {
        let db = detailed_library();
        let path = temp_backup("no-such-folder").join("x.tachibk");
        let e = create_tachibk_file(&db, &path).unwrap_err();
        assert!(e.starts_with("Cannot write backup"), "{e}");
    }


    /// One tracking link written the way Mihon writes it (floats as 4 bytes).
    fn mihon_track(tracker: i64, remote: i64, extra: bool) -> Vec<u8> {
        let mut t = Vec::new();
        write_tag(&mut t, 1, 0);
        write_varint(&mut t, tracker as u64);
        write_tag(&mut t, 2, 0);
        write_varint(&mut t, 31337);
        write_str(&mut t, 4, &format!("https://tracker.example/{remote}"));
        write_str(&mut t, 5, "Frieren on a tracker");
        write_tag(&mut t, 6, 5);
        t.extend_from_slice(&7.5f32.to_le_bytes());
        write_i64(&mut t, 7, 28);
        write_tag(&mut t, 8, 5);
        t.extend_from_slice(&8.5f32.to_le_bytes());
        write_i64(&mut t, 9, 3);
        write_i64(&mut t, 10, 1_600_000_000_000);
        write_i64(&mut t, 11, 1_650_000_000_000);
        if extra {
            write_i64(&mut t, 12, 1);
        }
        write_i64(&mut t, 100, remote);
        t
    }

    fn mihon_backup_with_tracks(tracks: &[Vec<u8>]) -> Vec<u8> {
        let mut m = Vec::new();
        write_i64(&mut m, 1, 2499283573021220255);
        write_str(&mut m, 2, "/title/abc");
        write_str(&mut m, 3, "Frieren");
        write_i64(&mut m, 100, 1);
        for t in tracks {
            write_bytes(&mut m, 18, t);
        }
        let mut pb = Vec::new();
        write_bytes(&mut pb, 1, &m);
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&pb).unwrap();
        gz.finish().unwrap()
    }

    fn frieren_id(db: &MangaDb) -> i64 {
        db.list_library(None, "", 0).unwrap()[0].id
    }

    #[test]
    fn a_mihon_backup_restores_every_tracking_link_of_a_title() {
        let bytes = mihon_backup_with_tracks(&[mihon_track(2, 1234, false), mihon_track(1, 99, true)]);
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &bytes).unwrap();
        let links = db.list_tracks(frieren_id(&db)).unwrap();
        assert_eq!(links.len(), 2);
        assert_eq!(
            links[0],
            crate::model::TrackLink {
                tracker_id: 2,
                remote_id: 1234,
                library_id: 31337,
                title: "Frieren on a tracker".into(),
                last_chapter_read: 7.5,
                total_chapters: 28,
                score: 8.5,
                status: 3,
                start_date: 1_600_000_000_000,
                finish_date: 1_650_000_000_000,
                tracking_url: "https://tracker.example/1234".into(),
                private: false,
                ..Default::default()
            }
        );
        assert_eq!((links[1].tracker_id, links[1].remote_id, links[1].private), (1, 99, true));
    }

    #[test]
    fn tracking_links_survive_backup_restore_backup_field_for_field() {
        let bytes = mihon_backup_with_tracks(&[mihon_track(2, 1234, false), mihon_track(1, 99, true)]);
        let mut db1 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db1, &bytes).unwrap();
        let before = db1.list_tracks(frieren_id(&db1)).unwrap();
        let p1 = temp_backup("tracks1.tachibk");
        create_tachibk_file(&db1, &p1).unwrap();
        let mut db2 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_file(&mut db2, &p1).unwrap();
        assert_eq!(db2.list_tracks(frieren_id(&db2)).unwrap(), before);
        let p2 = temp_backup("tracks2.tachibk");
        create_tachibk_file(&db2, &p2).unwrap();
        let mut raw = Vec::new();
        GzDecoder::new(&std::fs::read(&p2).unwrap()[..]).read_to_end(&mut raw).unwrap();
        let _ = std::fs::remove_file(&p1);
        let _ = std::fs::remove_file(&p2);
        // What Mihon reads from field 18 of the title is what Mihon wrote.
        let mut written = Vec::new();
        for_each_field(&raw, |f, w, _, b| {
            if (f, w) == (1, 2) {
                for_each_field(b, |f2, w2, _, b2| {
                    if (f2, w2) == (18, 2) {
                        written.push(b2.to_vec());
                    }
                });
            }
        });
        assert_eq!(written, vec![mihon_track(2, 1234, false), mihon_track(1, 99, true)]);
    }

    #[test]
    fn a_backup_with_no_tracking_links_restores_and_writes_none() {
        let bytes = mihon_backup_with_tracks(&[]);
        let mut db = MangaDb::open_in_memory().unwrap();
        let got = restore_tachibk_bytes(&mut db, &bytes).unwrap();
        assert_eq!(got.manga_count, 1);
        assert!(db.list_tracks(frieren_id(&db)).unwrap().is_empty());
        let p = temp_backup("notracks.tachibk");
        create_tachibk_file(&db, &p).unwrap();
        let mut raw = Vec::new();
        GzDecoder::new(&std::fs::read(&p).unwrap()[..]).read_to_end(&mut raw).unwrap();
        let _ = std::fs::remove_file(&p);
        let mut field18 = 0;
        for_each_field(&raw, |f, w, _, b| {
            if (f, w) == (1, 2) {
                for_each_field(b, |f2, _, _, _| field18 += (f2 == 18) as usize);
            }
        });
        assert_eq!(field18, 0);
    }

    #[test]
    fn a_tracker_this_app_does_not_know_is_kept() {
        let bytes = mihon_backup_with_tracks(&[mihon_track(987_654, 5, false)]);
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &bytes).unwrap();
        let links = db.list_tracks(frieren_id(&db)).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].tracker_id, 987_654);
    }

    /// A tracking link the way Mihon writes it, with the progress chosen.
    fn track_at(tracker: i64, remote: i64, last: f32) -> Vec<u8> {
        let mut t = Vec::new();
        write_tag(&mut t, 1, 0);
        write_varint(&mut t, tracker as u64);
        write_tag(&mut t, 2, 0);
        write_varint(&mut t, 5000 + remote as u64);
        write_str(&mut t, 4, &format!("https://tracker.example/{remote}"));
        write_str(&mut t, 5, "Frieren on a tracker");
        write_tag(&mut t, 6, 5);
        t.extend_from_slice(&last.to_le_bytes());
        write_i64(&mut t, 100, remote);
        t
    }

    #[test]
    fn restoring_adds_new_links_and_only_raises_progress() {
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &mihon_backup_with_tracks(&[track_at(2, 1234, 10.0)])).unwrap();
        let id = frieren_id(&db);
        // The person's own link: further along, with an episode offset the backup cannot know.
        let mut mine = db.list_tracks(id).unwrap().remove(0);
        mine.last_chapter_read = 40.0;
        mine.episode_offset = 12;
        mine.synced_at = 777;
        holo_track::store::save_link(db.conn(), id, &mine).unwrap();
        // A backup with older progress on AniList and a MyAnimeList link the title lacks.
        restore_tachibk_bytes(&mut db, &mihon_backup_with_tracks(&[track_at(2, 1234, 30.0), track_at(1, 99, 5.0)])).unwrap();
        let links = db.list_tracks(id).unwrap();
        assert_eq!(links.len(), 2, "{links:?}");
        let ani = links.iter().find(|l| l.tracker_id == 2).unwrap();
        assert_eq!((ani.last_chapter_read, ani.episode_offset, ani.synced_at), (40.0, 12, 777));
        let mal = links.iter().find(|l| l.tracker_id == 1).unwrap();
        assert_eq!((mal.remote_id, mal.last_chapter_read), (99, 5.0));
        // A backup further along raises it; a backup with no links removes nothing.
        restore_tachibk_bytes(&mut db, &mihon_backup_with_tracks(&[track_at(2, 1234, 45.0)])).unwrap();
        restore_tachibk_bytes(&mut db, &mihon_backup_with_tracks(&[])).unwrap();
        let links = db.list_tracks(id).unwrap();
        assert_eq!(links.len(), 2);
        let ani = links.iter().find(|l| l.tracker_id == 2).unwrap();
        assert_eq!((ani.last_chapter_read, ani.episode_offset), (45.0, 12));
    }

    #[test]
    fn a_link_for_a_tracker_we_do_not_know_survives_a_restore_that_raises_it() {
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &mihon_backup_with_tracks(&[track_at(987_654, 5, 3.0), track_at(2, 1, 1.0)])).unwrap();
        restore_tachibk_bytes(&mut db, &mihon_backup_with_tracks(&[track_at(2, 1, 9.0)])).unwrap();
        let links = db.list_tracks(frieren_id(&db)).unwrap();
        assert_eq!(links.iter().map(|l| l.tracker_id).collect::<Vec<_>>(), vec![987_654, 2]);
        assert_eq!(links[0].last_chapter_read, 3.0);
    }

    fn anime_backup_bytes(field: u32, tracks: &[Vec<u8>]) -> Vec<u8> {
        let mut a = Vec::new();
        write_i64(&mut a, 1, 77);
        write_str(&mut a, 2, "/a/1");
        write_str(&mut a, 3, "Frieren");
        for t in tracks {
            write_bytes(&mut a, field, t);
        }
        let mut pb = Vec::new();
        write_bytes(&mut pb, 501, &a);
        pb
    }

    fn the_anime_title(db: &MangaDb) -> i64 {
        db.list_library(None, "", 1).unwrap()[0].id
    }

    #[test]
    fn holo_keeps_anime_links_in_its_own_field_with_their_offset() {
        let mut db1 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db1, &anime_backup_bytes(HOLO_ANIME_LINKS, &[])).unwrap();
        let id = the_anime_title(&db1);
        let mut l = crate::model::TrackLink { tracker_id: 2, remote_id: 1234, title: "Frieren".into(), last_chapter_read: 3.0, episode_offset: 12, ..Default::default() };
        holo_track::store::save_link(db1.conn(), id, &l).unwrap();
        l.tracker_id = 1;
        holo_track::store::save_link(db1.conn(), id, &l).unwrap();
        let p = temp_backup("anime-links.tachibk");
        create_tachibk_file(&db1, &p).unwrap();
        let mut raw = Vec::new();
        GzDecoder::new(&std::fs::read(&p).unwrap()[..]).read_to_end(&mut raw).unwrap();
        let _ = std::fs::remove_file(&p);
        let (mut in_18, mut in_holo) = (0, 0);
        for_each_field(&raw, |f, w, _, b| {
            if (f, w) == (501, 2) {
                for_each_field(b, |f2, _, _, _| {
                    in_18 += (f2 == 18) as usize;
                    in_holo += (f2 == HOLO_ANIME_LINKS) as usize;
                });
            }
        });
        assert_eq!((in_18, in_holo), (2, 2), "Aniyomi reads field 18 of an anime entry, Holo keeps the offset in its own field too");
        // A fresh install gets them back, offset included.
        let mut db2 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db2, &raw).unwrap();
        let got = db2.list_tracks(the_anime_title(&db2)).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].tracker_id, got[0].remote_id, got[0].episode_offset, got[0].last_chapter_read), (2, 1234, 12, 3.0));
    }

    #[test]
    fn an_aniyomi_anime_backup_brings_its_links() {
        // Aniyomi's BackupAnimeTracking is Mihon's layout in field 18 (ids 1 MyAnimeList, 2 AniList).
        // Backups made by the earlier storage-only code look the same, so they restore too.
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &anime_backup_bytes(18, &[track_at(2, 1234, 3.0), track_at(1, 99, 7.0)])).unwrap();
        let got = db.list_tracks(the_anime_title(&db)).unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        let ani = got.iter().find(|l| l.tracker_id == 2).unwrap();
        assert_eq!((ani.remote_id, ani.last_chapter_read, ani.episode_offset), (1234, 3.0, 0));
        // Restoring again only raises progress, and sends nothing.
        restore_tachibk_bytes(&mut db, &anime_backup_bytes(18, &[track_at(2, 1234, 1.0)])).unwrap();
        let got = db.list_tracks(the_anime_title(&db)).unwrap();
        assert_eq!(got.iter().find(|l| l.tracker_id == 2).unwrap().last_chapter_read, 3.0);
    }

    #[test]
    fn holo_writes_anime_links_where_aniyomi_reads_them() {
        let mut db1 = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db1, &anime_backup_bytes(HOLO_ANIME_LINKS, &[])).unwrap();
        let id = the_anime_title(&db1);
        let l = crate::model::TrackLink { tracker_id: 2, remote_id: 1234, library_id: 6234, tracking_url: "https://tracker.example/1234".into(), title: "Frieren on a tracker".into(), last_chapter_read: 3.0, episode_offset: 12, ..Default::default() };
        holo_track::store::save_link(db1.conn(), id, &l).unwrap();
        let p = temp_backup("anime-links-aniyomi.tachibk");
        create_tachibk_file(&db1, &p).unwrap();
        let mut raw = Vec::new();
        GzDecoder::new(&std::fs::read(&p).unwrap()[..]).read_to_end(&mut raw).unwrap();
        let _ = std::fs::remove_file(&p);
        let mut in_18 = Vec::new();
        for_each_field(&raw, |f, w, _, b| {
            if (f, w) == (501, 2) {
                for_each_field(b, |f2, w2, _, b2| {
                    if (f2, w2) == (18, 2) {
                        in_18.push(b2.to_vec());
                    }
                });
            }
        });
        assert_eq!(in_18, vec![track_at(2, 1234, 3.0)], "exactly what Aniyomi would write, without the offset");
    }

    #[test]
    fn a_link_in_both_anime_fields_is_one_link_with_the_offset() {
        let mut db = MangaDb::open_in_memory().unwrap();
        let mut holo = track_at(2, 1234, 3.0);
        write_i64(&mut holo, LINK_EPISODE_OFFSET, 12);
        let mut a = Vec::new();
        write_i64(&mut a, 1, 77);
        write_str(&mut a, 2, "/a/1");
        write_str(&mut a, 3, "Frieren");
        write_bytes(&mut a, 18, &track_at(2, 1234, 3.0));
        write_bytes(&mut a, HOLO_ANIME_LINKS, &holo);
        let mut pb = Vec::new();
        write_bytes(&mut pb, 501, &a);
        restore_tachibk_bytes(&mut db, &pb).unwrap();
        let got = db.list_tracks(the_anime_title(&db)).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].episode_offset, 12);
    }

    #[test]
    fn simkl_and_jellyfin_links_are_kept_as_data() {
        // Aniyomi's trackers 101 (Simkl) and 102 (Jellyfin) are not Holo's; their links ride along
        // untouched through a restore and back out into field 18.
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &anime_backup_bytes(18, &[track_at(101, 555, 4.0), track_at(102, 777, 2.0), track_at(2, 1234, 3.0)])).unwrap();
        let id = the_anime_title(&db);
        let got = db.list_tracks(id).unwrap();
        assert_eq!(got.iter().map(|l| (l.tracker_id, l.remote_id)).collect::<Vec<_>>(), vec![(101, 555), (102, 777), (2, 1234)]);
        let p = temp_backup("anime-links-unknown.tachibk");
        create_tachibk_file(&db, &p).unwrap();
        let mut raw = Vec::new();
        GzDecoder::new(&std::fs::read(&p).unwrap()[..]).read_to_end(&mut raw).unwrap();
        let _ = std::fs::remove_file(&p);
        let mut in_18 = Vec::new();
        for_each_field(&raw, |f, w, _, b| {
            if (f, w) == (501, 2) {
                for_each_field(b, |f2, w2, _, b2| {
                    if (f2, w2) == (18, 2) {
                        in_18.push(b2.to_vec());
                    }
                });
            }
        });
        assert!(in_18.contains(&track_at(101, 555, 4.0)) && in_18.contains(&track_at(102, 777, 2.0)), "kept and written back");
    }

    #[test]
    fn manga_links_stay_in_mihons_field_without_the_offset() {
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &mihon_backup_with_tracks(&[track_at(2, 1234, 3.0)])).unwrap();
        let id = frieren_id(&db);
        let mut l = db.list_tracks(id).unwrap().remove(0);
        l.episode_offset = 12;
        l.synced_at = 5;
        holo_track::store::save_link(db.conn(), id, &l).unwrap();
        let p = temp_backup("manga-links.tachibk");
        create_tachibk_file(&db, &p).unwrap();
        let mut raw = Vec::new();
        GzDecoder::new(&std::fs::read(&p).unwrap()[..]).read_to_end(&mut raw).unwrap();
        let _ = std::fs::remove_file(&p);
        let mut written = Vec::new();
        for_each_field(&raw, |f, w, _, b| {
            if (f, w) == (1, 2) {
                for_each_field(b, |f2, w2, _, b2| {
                    if (f2, w2) == (18, 2) {
                        written.push(b2.to_vec());
                    }
                });
            }
        });
        assert_eq!(written, vec![track_at(2, 1234, 3.0)], "exactly what Mihon would write");
    }

    #[test]
    fn the_old_remote_id_field_is_read_when_the_new_one_is_missing() {
        // Older Mihon backups put the remote id in field 3.
        let mut t = Vec::new();
        write_i64(&mut t, 1, 3);
        write_i64(&mut t, 2, 1);
        write_i64(&mut t, 3, 4321);
        let bytes = mihon_backup_with_tracks(&[t]);
        let mut db = MangaDb::open_in_memory().unwrap();
        restore_tachibk_bytes(&mut db, &bytes).unwrap();
        assert_eq!(db.list_tracks(frieren_id(&db)).unwrap()[0].remote_id, 4321);
    }

    // ---- sign-ins in a backup (Holo-only field, only when asked) ----

    fn one_title_db() -> MangaDb {
        let db = MangaDb::open_in_memory().unwrap();
        let m = db.upsert_manga(&crate::model::MangaItem { source_id: 9, url: "/m".into(), title: "Frieren".into(), in_library: true, ..Default::default() }).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
        db
    }

    fn account(tracker: i32, token: &str) -> holo_track::accounts::Account {
        holo_track::accounts::Account {
            tracker,
            token: holo_track::Token::new(token.into()),
            renew: Some(holo_track::Token::new("ren-secret".into())),
            expires_ms: 1_800_000_000_000,
            expired: false,
            user: "4242".into(),
            client: Some(holo_track::Platform::Desktop),
        }
    }

    fn unzipped(path: &Path) -> Vec<u8> {
        let raw = std::fs::read(path).unwrap();
        let mut out = Vec::new();
        GzDecoder::new(&raw[..]).read_to_end(&mut out).unwrap();
        out
    }

    fn holds(bytes: &[u8], needle: &str) -> bool {
        bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
    }

    fn file_of(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("holo-signins-{name}-{}.tachibk", std::process::id()))
    }

    #[test]
    fn sign_ins_go_into_a_backup_only_when_asked() {
        let db = one_title_db();
        let (off, on) = (file_of("off"), file_of("on"));
        let st = create_tachibk_file_with(&db, &off, false, &[]).unwrap();
        assert_eq!(st.sign_ins, 0);
        // Nothing of an account anywhere in the produced bytes, zipped or not.
        let raw = unzipped(&off);
        assert!(!holds(&raw, "tok-secret") && !holds(&raw, "ren-secret"));
        assert!(!holds(&std::fs::read(&off).unwrap(), "tok-secret"));
        let mut fields = Vec::new();
        for_each_field(&raw, |n, _, _, _| fields.push(n));
        assert!(!fields.contains(&HOLO_SIGN_INS));
        assert!(backup_sign_ins(&off).is_empty());
        // The old entry points never carry one either.
        create_tachibk_file_filtered(&db, &off, false).unwrap();
        assert!(!holds(&unzipped(&off), "tok-secret"));
        // Asked for: one message per account.
        let st = create_tachibk_file_with(&db, &on, false, &[account(2, "tok-secret"), account(7, "tok-mu")]).unwrap();
        assert_eq!(st.sign_ins, 2);
        let mut count = 0;
        for_each_field(&unzipped(&on), |n, wt, _, _| count += (n == HOLO_SIGN_INS && wt == 2) as usize);
        assert_eq!(count, 2);
        let got = backup_sign_ins(&on);
        assert_eq!(got.iter().map(|a| a.tracker).collect::<Vec<_>>(), vec![2, 7]);
        assert_eq!((got[0].token.expose(), got[0].renew.as_ref().unwrap().expose(), got[0].expires_ms, got[0].user.as_str()), ("tok-secret", "ren-secret", 1_800_000_000_000, "4242"));
        // The titles still restore from the same file, and Mihon's reader skips the extra field.
        let mut db2 = MangaDb::open_in_memory().unwrap();
        assert_eq!(restore_tachibk_file(&mut db2, &on).unwrap().manga_count, 1);
        let _ = (std::fs::remove_file(&off), std::fs::remove_file(&on));
    }

    #[test]
    fn a_private_backup_never_carries_sign_ins() {
        let db = MangaDb::open_in_memory().unwrap();
        let m = db.upsert_manga(&crate::model::MangaItem { source_id: 9, url: "/p".into(), title: "Secret".into(), in_library: true, is_private: true, ..Default::default() }).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
        let path = file_of("private");
        let st = create_tachibk_file_with(&db, &path, true, &[account(2, "tok-secret")]).unwrap();
        assert_eq!(st.sign_ins, 0);
        assert!(!holds(&unzipped(&path), "tok-secret"));
        assert!(backup_sign_ins(&path).is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_sign_in_in_a_backup_with_no_token_is_not_read() {
        let mut m = Vec::new();
        write_i64(&mut m, 1, 2);
        let mut pb = Vec::new();
        write_bytes(&mut pb, HOLO_SIGN_INS, &m);
        assert!(holo_sign_ins(&pb).is_empty());
    }

    // ---- sign-ins in a Mihon backup (field 104, only where allowed) ----

    /// One of Mihon's preferences, its value in kotlinx-serialization's polymorphic form.
    fn mihon_pref(key: &str, value: &str) -> Vec<u8> {
        let mut text = Vec::new();
        write_str(&mut text, 1, value);
        let mut poly = Vec::new();
        write_str(&mut poly, 1, "eu.kanade.tachiyomi.data.backup.models.StringPreferenceValue");
        write_bytes(&mut poly, 2, &text);
        let mut pref = Vec::new();
        write_str(&mut pref, 1, key);
        write_bytes(&mut pref, 2, &poly);
        pref
    }

    fn mihon_backup_with_prefs(prefs: &[Vec<u8>]) -> Vec<u8> {
        let mut m = Vec::new();
        write_i64(&mut m, 1, 2499283573021220255);
        write_str(&mut m, 2, "/title/abc");
        write_str(&mut m, 3, "Frieren");
        write_i64(&mut m, 100, 1);
        write_bytes(&mut m, 18, &mihon_track(2, 1234, false));
        let mut pb = Vec::new();
        write_bytes(&mut pb, 1, &m);
        for p in prefs {
            write_bytes(&mut pb, 104, p);
        }
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&pb).unwrap();
        gz.finish().unwrap()
    }

    fn unzip(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        GzDecoder::new(bytes).read_to_end(&mut out).unwrap();
        out
    }

    #[test]
    fn mihon_anilist_and_mal_sign_ins_are_never_taken() {
        let bytes = mihon_backup_with_prefs(&[mihon_pref("__PRIVATE_track_token_2", "tok-anilist"), mihon_pref("__PRIVATE_track_token_1", "tok-mal")]);
        let dir = std::env::temp_dir().join(format!("holo-mihon-signins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.tachibk");
        std::fs::write(&path, &bytes).unwrap();
        let mut db = MangaDb::open_in_memory().unwrap();
        let mut st = crate::ui::AppState::new(3.0);
        st.on_tracking_start(&dir, vec![2, 1], &db);
        st.restore_backup(&mut db, &path, false);
        assert!(holo_track::accounts::load_accounts(&dir).is_empty());
        assert!(!st.tracking_on());
        assert_eq!(db.list_tracks(frieren_id(&db)).unwrap().len(), 1, "the links still come back");
        assert!(!st.toast_msg.contains("sign-in"), "{}", st.toast_msg);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_allowed_tracker_sign_in_would_be_read() {
        let bytes = unzip(&mihon_backup_with_prefs(&[mihon_pref("__PRIVATE_track_token_7", "tok-mu"), mihon_pref("__PRIVATE_track_token_2", "tok-anilist")]));
        let got = read_mihon_sign_ins(&bytes, |id| id == 7);
        assert!(got.is_empty(), "MangaUpdates keeps its sign-in in the password key, not here");
        let bytes = unzip(&mihon_backup_with_prefs(&[mihon_pref("__PRIVATE_track_token_5", "tok-other"), mihon_pref("__PRIVATE_track_token_2", "tok-anilist")]));
        let got = read_mihon_sign_ins(&bytes, |id| id == 5);
        assert_eq!(got.iter().map(|a| (a.tracker, a.token.expose().to_string())).collect::<Vec<_>>(), vec![(5, "tok-other".to_string())]);
        // A plain string value is read too.
        let mut pref = Vec::new();
        write_str(&mut pref, 1, "__PRIVATE_track_token_5");
        write_str(&mut pref, 2, "tok-plain");
        let mut pb = Vec::new();
        write_bytes(&mut pb, 104, &pref);
        assert_eq!(read_mihon_sign_ins(&pb, |id| id == 5)[0].token.expose(), "tok-plain");
        // A key that is not a sign-in, or has no number, is no sign-in.
        for key in ["track_token_7", "__PRIVATE_track_token_", "__PRIVATE_track_token_x", "__PRIVATE_something_7"] {
            let mut pb = Vec::new();
            write_bytes(&mut pb, 104, &mihon_pref(key, "tok"));
            assert!(read_mihon_sign_ins(&pb, |_| true).is_empty(), "{key}");
        }
        // Nothing is read when nothing is allowed.
        assert!(read_mihon_sign_ins(&bytes, |_| false).is_empty());
    }

    #[test]
    fn a_mihon_password_is_never_kept() {
        let bytes = mihon_backup_with_prefs(&[
            mihon_pref("__PRIVATE_pref_mangasync_password_2", "pw-secret-7"),
            mihon_pref("__PRIVATE_pref_mangasync_username_2", "user-7"),
            mihon_pref("__PRIVATE_pref_mangasync_password_5", "pw-secret-5"),
            mihon_pref("__PRIVATE_track_token_2", "tok-mu"),
        ]);
        let dir = std::env::temp_dir().join(format!("holo-mihon-pw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.tachibk");
        std::fs::write(&path, &bytes).unwrap();
        let mut db = MangaDb::open_in_memory().unwrap();
        let mut st = crate::ui::AppState::new(3.0);
        st.on_tracking_start(&dir, vec![2, 5, 7], &db);
        st.restore_backup(&mut db, &path, false);
        // Nothing of the password anywhere it could have landed: files, settings, the message.
        let mut all = String::new();
        for e in walk(&dir) {
            if e != path {
                all.push_str(&String::from_utf8_lossy(&std::fs::read(&e).unwrap()));
            }
        }
        for (k, v) in db.conn().prepare("select key, value from settings").unwrap().query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).unwrap().flatten() {
            all.push_str(&k);
            all.push_str(&v);
        }
        all.push_str(&st.toast_msg);
        assert!(!all.contains("pw-secret-7") && !all.contains("pw-secret-5") && !all.contains("tok-mu"), "{all}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mihon_mangaupdates_sign_in_is_taken_from_its_password_key() {
        let bytes = unzip(&mihon_backup_with_prefs(&[
            mihon_pref("__PRIVATE_pref_mangasync_password_7", "tok-mu"),
            mihon_pref("__PRIVATE_pref_mangasync_username_7", "4242"),
            mihon_pref("__PRIVATE_track_token_7", "not-this"),
        ]));
        let got = read_mihon_sign_ins(&bytes, |id| id == 7);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].tracker, got[0].token.expose(), got[0].user.as_str(), got[0].renew.is_none()), (7, "tok-mu", "4242", true));
        // The key with no user still gives the sign-in; with no token it gives none.
        let only = unzip(&mihon_backup_with_prefs(&[mihon_pref("__PRIVATE_pref_mangasync_password_7", "tok-mu")]));
        assert_eq!(read_mihon_sign_ins(&only, |id| id == 7)[0].user, "");
        let none = unzip(&mihon_backup_with_prefs(&[mihon_pref("__PRIVATE_pref_mangasync_username_7", "4242")]));
        assert!(read_mihon_sign_ins(&none, |id| id == 7).is_empty());
    }

    #[test]
    fn a_mihon_kitsu_sign_in_reads_its_json_and_its_user() {
        let json = r#"{"access_token":"tok-kitsu","created_at":1700000000,"expires_in":2592000,"refresh_token":"ren-kitsu","token_type":"bearer"}"#;
        let bytes = unzip(&mihon_backup_with_prefs(&[mihon_pref("__PRIVATE_track_token_3", json), mihon_pref("__PRIVATE_pref_mangasync_password_3", "77001")]));
        assert!(read_mihon_sign_ins(&bytes, |id| id == 7).is_empty(), "not allowed: not read");
        let got = read_mihon_sign_ins(&bytes, |id| id == 3);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].tracker, got[0].token.expose(), got[0].renew.as_ref().unwrap().expose(), got[0].expires_ms, got[0].user.as_str()), (3, "tok-kitsu", "ren-kitsu", (1_700_000_000 + 2_592_000) * 1000, "77001"));
        // Text that is not that JSON is no sign-in.
        let bad = unzip(&mihon_backup_with_prefs(&[mihon_pref("__PRIVATE_track_token_3", "not json")]));
        assert!(read_mihon_sign_ins(&bad, |id| id == 3).is_empty());
    }

    #[test]
    fn other_sites_sign_ins_and_passwords_are_left() {
        let bytes = mihon_backup_with_prefs(&[
            mihon_pref("__PRIVATE_track_token_2", "tok-anilist-x"),
            mihon_pref("__PRIVATE_pref_mangasync_password_2", "pw-anilist-x"),
            mihon_pref("__PRIVATE_pref_mangasync_username_2", "user-anilist-x"),
            mihon_pref("__PRIVATE_pref_mangasync_password_1", "pw-mal-x"),
        ]);
        let raw = unzip(&bytes);
        assert!(read_mihon_sign_ins(&raw, holo_track::accounts::takes_mihon_sign_in).is_empty());
        let dir = std::env::temp_dir().join(format!("holo-mihon-others-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.tachibk");
        std::fs::write(&path, &bytes).unwrap();
        let mut db = MangaDb::open_in_memory().unwrap();
        let mut st = crate::ui::AppState::new(3.0);
        st.on_tracking_start(&dir, vec![2, 1, 7], &db);
        st.restore_backup(&mut db, &path, false);
        assert!(holo_track::accounts::load_accounts(&dir).is_empty());
        let mut all = st.toast_msg.clone();
        for e in walk(&dir).into_iter().filter(|e| *e != path) {
            all.push_str(&String::from_utf8_lossy(&std::fs::read(e).unwrap()));
        }
        assert!(!all.contains("anilist-x") && !all.contains("mal-x"), "{all}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_taken_sign_in_is_checked_once() {
        let bytes = mihon_backup_with_prefs(&[mihon_pref("__PRIVATE_pref_mangasync_password_7", "tok-mu-restore"), mihon_pref("__PRIVATE_pref_mangasync_username_7", "4242")]);
        let dir = std::env::temp_dir().join(format!("holo-mihon-mu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.tachibk");
        std::fs::write(&path, &bytes).unwrap();
        let mut db = MangaDb::open_in_memory().unwrap();
        let mut st = crate::ui::AppState::new(3.0);
        st.on_tracking_start(&dir, vec![2, 5, 7], &db);
        st.take_cmds();
        st.restore_backup(&mut db, &path, false);
        let got = holo_track::accounts::load_accounts(&dir);
        assert_eq!((got.len(), got[0].tracker, got[0].token.expose(), got[0].user.as_str()), (1, 7, "tok-mu-restore", "4242"));
        assert!(st.tracking_on());
        let checks: Vec<_> = st.take_cmds().into_iter().filter(|c| matches!(c, crate::ui::AppCmd::Tracking(holo_track::Job::CheckAccount { tracker: 7 }))).collect();
        assert_eq!(checks.len(), 1);
        // The site's answer fills the name.
        st.on_tracking_event(holo_track::Event::SignedIn { tracker: 7, name: "Holo Tester".into(), score: holo_track::trackers::ScoreFormat::Decimal10 }, &db);
        assert_eq!(st.tracking_rows().iter().find(|r| r.0 == "MangaUpdates").map(|r| r.2.clone()), Some(crate::ui::SetRowKind::Value("Holo Tester".into())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                out.extend(walk(&e.path()));
            } else {
                out.push(e.path());
            }
        }
        out
    }
}
