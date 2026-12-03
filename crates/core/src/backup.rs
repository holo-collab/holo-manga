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
    kind: i32,
}

/// Top-level field holding Holo's anime entries (same layout as a manga entry). Mihon
/// and TachiyomiSY skip fields they do not know, so manga restores there unchanged.
const HOLO_ANIME: u32 = 1000;
/// Episode fields inside an anime entry's chapter message.
const EP_POSITION: u32 = 1000;
const EP_DURATION: u32 = 1001;

struct PbCategory {
    name: String,
    order: i64,
}

struct PbSource {
    source_id: i64,
    name: String,
}

struct PbRepo {
    url: String,
    name: String,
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

fn as_str(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn parse_chapter(buf: &[u8]) -> PbChapter {
    let mut ch = PbChapter { chapter_number: -1.0, ..Default::default() };
    for_each_field(buf, |fn_num, wt, v, b| match (fn_num, wt) {
        (1, 2) => ch.url = as_str(b),
        (2, 2) => ch.name = as_str(b),
        (3, 2) => ch.scanlator = as_str(b),
        (4, 0) => ch.read = v != 0,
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
        _ => {}
    });
    h
}

fn parse_manga(buf: &[u8]) -> PbManga {
    let mut m = PbManga { favorite: true, ..Default::default() };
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
        (16, 2) => m.chapters.push(parse_chapter(b)),
        (17, 0) => m.categories.push(v as i64),
        (17, 2) => {
            // Packed repeated varint categories
            let mut p = 0usize;
            while let Some(c) = read_varint(b, &mut p) {
                m.categories.push(c as i64);
            }
        }
        (100, 0) => m.favorite = v != 0,
        (104, 2) => m.history.push(parse_history(b)),
        _ => {}
    });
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
    let pb = if raw.len() >= 2 && raw[0] == 0x1F && raw[1] == 0x8B {
        let mut dec = GzDecoder::new(raw);
        let mut out = Vec::new();
        dec.read_to_end(&mut out)
            .map_err(|e| format!("Invalid gzip backup: {e}"))?;
        out
    } else {
        raw.to_vec()
    };

    let mut mangas = Vec::new();
    let mut categories = Vec::new();
    let mut sources = Vec::new();
    let mut repos = Vec::new();

    for_each_field(&pb, |fn_num, wt, _, b| match (fn_num, wt) {
        (1, 2) | (HOLO_ANIME, 2) => {
            let mut m = parse_manga(b);
            if fn_num == HOLO_ANIME {
                m.kind = 1;
            }
            if !m.url.is_empty() && !m.title.is_empty() {
                mangas.push(m);
            }
        }
        (2, 2) => {
            let mut name = String::new();
            let mut order = 0i64;
            for_each_field(b, |cfn, cwt, cv, cb| match (cfn, cwt) {
                (1, 2) => name = as_str(cb),
                (2, 0) => order = cv as i64,
                _ => {}
            });
            if !name.is_empty() {
                categories.push(PbCategory { name, order });
            }
        }
        (101, 2) => {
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
        (106, 2) => {
            let mut url = String::new();
            let mut name = String::new();
            for_each_field(b, |rfn, rwt, _, rb| match (rfn, rwt) {
                (1, 2) => url = as_str(rb),
                (2, 2) => name = as_str(rb),
                _ => {}
            });
            if !url.is_empty() {
                repos.push(PbRepo { url, name });
            }
        }
        _ => {}
    });

    let local_dir = db.load_settings().local_dir;
    for m in mangas.iter_mut().filter(|m| m.source_id == crate::model::LOCAL_SOURCE_ID) {
        rebase_local(m, &local_dir);
    }

    let mut stats = BackupStats::default();
    let tx = db.conn_mut().transaction().map_err(|e| e.to_string())?;

    // 1. Categories: map backup `order` -> DB `id` (kept isolated from Normal categories on Private restore)
    let mut cat_order_to_id: HashMap<i64, i64> = HashMap::new();
    if !to_private {
        for cat in &categories {
            tx.execute(
                "INSERT OR IGNORE INTO categories (name, sort_order) VALUES (?1, ?2)",
                params![cat.name, cat.order as i32],
            )
            .map_err(|e| e.to_string())?;
            if let Ok(id) = tx.query_row("SELECT id FROM categories WHERE name = ?1", params![cat.name], |r| r.get::<_, i64>(0)) {
                cat_order_to_id.insert(cat.order, id);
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

    // 3. Extension repos
    for repo in &repos {
        let clean = repo.url.trim().trim_end_matches('/');
        let _ = tx.execute(
            "INSERT OR REPLACE INTO repos (url, name) VALUES (?1, ?2)",
            params![clean, repo.name],
        );
        stats.repo_count += 1;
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
                "INSERT INTO history (chapter_id, manga_id, last_read_ms) VALUES (?1, ?2, ?3)
                 ON CONFLICT(chapter_id) DO UPDATE SET last_read_ms = MAX(history.last_read_ms, excluded.last_read_ms)",
            )
            .map_err(|e| e.to_string())?;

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
                m.categories
                    .first()
                    .and_then(|ord| cat_order_to_id.get(ord).copied())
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

            for (i, ch) in m.chapters.iter().enumerate() {
                if ch.url.is_empty() {
                    continue;
                }
                let ord = if ch.source_order != 0 { ch.source_order } else { i as i64 };
                upsert_chapter
                    .execute(params![
                        manga_id,
                        ch.url,
                        ch.name,
                        ch.scanlator,
                        ch.chapter_number,
                        ch.date_upload,
                        ch.date_fetch,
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
                    if let Ok(ch_id) = get_ch_id.query_row(params![manga_id, h.url], |r| r.get::<_, i64>(0)) {
                        let _ = upsert_hist.execute(params![ch_id, manga_id, h.last_read]);
                        stats.history_count += 1;
                    }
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

/// Exports either the Normal (`is_private = false`) or Private (`is_private = true`) Library
/// into a valid Mihon-compatible gzip-protobuf `.tachibk` file.
pub fn create_tachibk_file(db: &MangaDb, path: &Path) -> Result<BackupStats, String> {
    create_tachibk_file_filtered(db, path, false)
}

pub fn create_tachibk_file_filtered(db: &MangaDb, path: &Path, is_private: bool) -> Result<BackupStats, String> {
    let mut pb = Vec::with_capacity(64 * 1024);
    let mut stats = BackupStats::default();

    let cats = if is_private { Vec::new() } else { db.list_categories().map_err(|e| e.to_string())? };
    let mut cat_id_to_order = HashMap::new();
    for (idx, c) in cats.iter().enumerate() {
        let ord = idx as i64;
        cat_id_to_order.insert(c.id, ord);
        let mut cb = Vec::new();
        write_str(&mut cb, 1, &c.name);
        write_i64(&mut cb, 2, ord);
        write_bytes(&mut pb, 2, &cb);
        stats.category_count += 1;
    }

    let mut library = db.list_library_filtered(is_private, None, "", 0).map_err(|e| e.to_string())?;
    library.extend(db.list_library_filtered(is_private, None, "", 1).map_err(|e| e.to_string())?);
    // Each title's own history, all of it: a cap on the newest entries overall once let
    // browsing push a library title's reading history out of the backup.
    let hist_by_manga: HashMap<i64, Vec<(String, i64)>> = if is_private {
        HashMap::new()
    } else {
        library.iter().map(|m| (m.id, db.history_of_manga(m.id).unwrap_or_default())).collect()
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

        if let Some(&ord) = cat_id_to_order.get(&m.category_id) {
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
            write_i64(&mut chb, 6, ch.last_page_read as i64);
            write_i64(&mut chb, 8, ch.date_upload);
            if ch.chapter_number >= 0.0 {
                write_tag(&mut chb, 9, 5);
                chb.extend_from_slice(&ch.chapter_number.to_le_bytes());
            }
            write_i64(&mut chb, 10, ci as i64);
            if anime {
                write_i64(&mut chb, EP_POSITION, ch.position_ms);
                write_i64(&mut chb, EP_DURATION, ch.duration_ms);
            }
            write_bytes(&mut mb, 16, &chb);
            stats.chapter_count += 1;
        }

        if let Some(hlist) = hist_by_manga.get(&m.id) {
            for (url, ts) in hlist {
                let mut hb = Vec::new();
                write_str(&mut hb, 1, url);
                write_i64(&mut hb, 2, *ts);
                write_bytes(&mut mb, 104, &hb);
                stats.history_count += 1;
            }
        }

        if anime {
            write_bytes(&mut pb, HOLO_ANIME, &mb);
            stats.anime_count += 1;
        } else {
            write_bytes(&mut pb, 1, &mb);
            stats.manga_count += 1;
        }
    }

    for (sid, name) in db.list_source_names() {
        let mut sb = Vec::new();
        write_str(&mut sb, 1, &name);
        write_i64(&mut sb, 2, sid);
        write_bytes(&mut pb, 101, &sb);
    }

    for repo in db.list_repos().unwrap_or_default() {
        let mut rb = Vec::new();
        write_str(&mut rb, 1, &repo.url);
        write_str(&mut rb, 2, &repo.name);
        write_bytes(&mut pb, 106, &rb);
        stats.repo_count += 1;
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
                titles.push(parse_manga(b).title);
            }
        });
        assert_eq!(titles, vec!["Berserk".to_string()], "Mihon reading this file sees manga only");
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

}

