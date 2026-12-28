//! Local manga source: scans a directory for manga folders containing CBZ/ZIP archives
//! or chapter subdirectories of JPEG/PNG/WebP images, and decodes pages directly in Rust.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::model::{ChapterItem, LOCAL_SOURCE_ID, MangaItem, PageInfo};

fn is_image_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.ends_with(".jpg")
        || low.ends_with(".jpeg")
        || low.ends_with(".png")
        || low.ends_with(".webp")
        || low.ends_with(".avif")
        || low.ends_with(".gif")
        || low.ends_with(".bmp")
}

fn is_archive_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.ends_with(".cbz") || low.ends_with(".zip")
}

/// Natural numeric sort key so `ch2` sorts before `ch10`.
fn natural_key(s: &str) -> Vec<(bool, u64, String)> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            let mut n = 0u64;
            while let Some(&d) = chars.peek() {
                if let Some(v) = d.to_digit(10) {
                    n = n.saturating_mul(10).saturating_add(v as u64);
                    chars.next();
                } else {
                    break;
                }
            }
            out.push((true, n, String::new()));
        } else {
            let mut txt = String::new();
            while let Some(&ch) = chars.peek() {
                if ch.is_ascii_digit() {
                    break;
                }
                txt.push(ch.to_ascii_lowercase());
                chars.next();
            }
            out.push((false, 0, txt));
        }
    }
    out
}

pub fn scan_local_manga(root: &Path) -> Vec<MangaItem> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let cover = find_local_cover(&path).unwrap_or_default();
        let mut item = MangaItem {
            source_id: LOCAL_SOURCE_ID,
            url: path.to_string_lossy().into_owned(),
            title: name.to_string(),
            thumbnail_url: cover,
            ..Default::default()
        };
        apply_details_json(&path, &mut item);
        out.push(item);
    }
    out.sort_by(|a, b| natural_key(&a.title).cmp(&natural_key(&b.title)));
    out
}

/// Applies Mihon/Tachiyomi `details.json` metadata if present in the manga folder.
pub fn apply_details_json(dir: &Path, item: &mut MangaItem) {
    let Ok(raw) = std::fs::read_to_string(dir.join("details.json")) else {
        return;
    };
    apply_details_json_str(&raw, item);
}

/// Parses Mihon/Tachiyomi `details.json` text into a [`MangaItem`].
pub fn apply_details_json_str(raw: &str, item: &mut MangaItem) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return;
    };
    let str_field = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty());
    if let Some(t) = str_field("title") {
        item.title = t.to_string();
    }
    if let Some(a) = str_field("author") {
        item.author = a.to_string();
    }
    if let Some(a) = str_field("artist") {
        item.artist = a.to_string();
    }
    if let Some(d) = str_field("description") {
        item.description = d.to_string();
    }
    if let Some(g) = v.get("genre") {
        if let Some(arr) = g.as_array() {
            let joined: Vec<&str> = arr.iter().filter_map(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()).collect();
            if !joined.is_empty() {
                item.genre = joined.join(", ");
            }
        } else if let Some(s) = g.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            item.genre = s.to_string();
        }
    }
    if let Some(st) = v.get("status") {
        if let Some(n) = st.as_i64() {
            item.status = n as i32;
        } else if let Some(s) = st.as_str().map(str::trim) {
            item.status = match s.to_ascii_lowercase().as_str() {
                "1" | "ongoing" => 1,
                "2" | "completed" => 2,
                "3" | "licensed" => 3,
                "4" | "publishing finished" => 4,
                "5" | "cancelled" | "canceled" => 5,
                "6" | "on hiatus" | "hiatus" => 6,
                _ => s.parse().unwrap_or(item.status),
            };
        }
    }
}

fn find_local_cover(dir: &Path) -> Option<String> {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let low = name.to_ascii_lowercase();
            if low.starts_with("cover.") && is_image_name(&low) {
                return Some(format!("file://{}", p.to_string_lossy()));
            }
        }
    }
    // Fallback: first image of the first chapter (in natural ascending order).
    let mut chapters = collect_chapter_paths(dir);
    chapters.sort_by(|a, b| natural_key(&a.0).cmp(&natural_key(&b.0)));
    for (_, path) in chapters {
        if let Some(first) = list_local_pages(&path).into_iter().next() {
            return Some(first.image_url);
        }
    }
    None
}

fn collect_chapter_paths(manga_dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(manga_dir) else {
        return Vec::new();
    };
    let mut raw: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() || (path.is_file() && is_archive_name(name)) {
            // Directories have no archive extension; calling `file_stem` on "Ch. 01" would strip ". 01"!
            let label = if path.is_dir() {
                name.to_string()
            } else {
                path.file_stem().and_then(|s| s.to_str()).unwrap_or(name).to_string()
            };
            raw.push((label, path));
        }
    }
    raw
}

/// Parses a chapter number from a local chapter filename/folder name (e.g. `Ch. 12.5` -> `12.5`,
/// `Vol.1 Chapter 4` -> `4.0`). Falls back to `fallback` when no number is present.
pub fn parse_chapter_number(name: &str, fallback: f32) -> f32 {
    let low = name.to_ascii_lowercase();
    // Prefer a number right after `ch`, `chap`, `chapter`, `ep`, `episode`, or `#`.
    for marker in ["chapter", "chap", "ch.", "ch", "episode", "ep.", "ep", "#"] {
        if let Some(idx) = low.find(marker) {
            let rest = &low[idx + marker.len()..];
            if let Some(n) = first_number(rest) {
                return n;
            }
        }
    }
    // Otherwise use the last number in the label (avoids volume numbers like `Vol 2 - 14`).
    last_number(&low).unwrap_or(fallback)
}

fn first_number(s: &str) -> Option<f32> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !bytes[i].is_ascii_digit() {
        if bytes[i].is_ascii_alphabetic() {
            return None;
        }
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    s[start..i].parse::<f32>().ok()
}

fn last_number(s: &str) -> Option<f32> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut last = None;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if let Ok(v) = s[start..i].parse::<f32>() {
                last = Some(v);
            }
        } else {
            i += 1;
        }
    }
    last
}

pub fn scan_local_chapters(manga_dir: &Path) -> Vec<ChapterItem> {
    let mut raw = collect_chapter_paths(manga_dir);
    raw.sort_by(|a, b| natural_key(&b.0).cmp(&natural_key(&a.0)));
    let total = raw.len();
    raw.into_iter()
        .enumerate()
        .map(|(i, (name, path))| {
            let mtime_ms = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let ch_num = parse_chapter_number(&name, (total - i) as f32);
            ChapterItem {
                url: path.to_string_lossy().into_owned(),
                name,
                chapter_number: ch_num,
                date_upload: mtime_ms,
                downloaded_path: path.to_string_lossy().into_owned(),
                ..Default::default()
            }
        })
        .collect()
}

pub fn list_local_pages(chapter_path: &Path) -> Vec<PageInfo> {
    if chapter_path.is_dir() {
        let Ok(entries) = std::fs::read_dir(chapter_path) else {
            return Vec::new();
        };
        let mut imgs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.file_name().and_then(|n| n.to_str()).is_some_and(is_image_name))
            .collect();
        imgs.sort_by(|a, b| {
            natural_key(&a.to_string_lossy()).cmp(&natural_key(&b.to_string_lossy()))
        });
        return imgs
            .into_iter()
            .enumerate()
            .map(|(i, p)| PageInfo {
                index: i as i32,
                url: p.to_string_lossy().into_owned(),
                image_url: format!("file://{}", p.to_string_lossy()),
            })
            .collect();
    }
    if chapter_path.is_file() {
        let Ok(file) = File::open(chapter_path) else {
            return Vec::new();
        };
        let Ok(mut zip) = zip::ZipArchive::new(file) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for i in 0..zip.len() {
            if let Ok(entry) = zip.by_index(i) {
                if !entry.is_dir() && is_image_name(entry.name()) && !entry.name().starts_with("__MACOSX") {
                    names.push(entry.name().to_string());
                }
            }
        }
        names.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)));
        let base = chapter_path.to_string_lossy();
        return names
            .into_iter()
            .enumerate()
            .map(|(i, inner)| PageInfo {
                index: i as i32,
                url: format!("cbz://{base}#{inner}"),
                image_url: format!("cbz://{base}#{inner}"),
            })
            .collect();
    }
    Vec::new()
}

/// Read raw image bytes for a local `file://` or `cbz://path#entry` page, then decode to RGBA8.
/// The size a page is decoded at. Ordinary pages fit in 2400 x 2400. Long
/// webtoon strips (over twice as tall as wide) keep their width, up to 1440,
/// because fitting their height into 2400 left them a few hundred pixels wide
/// and blurry; the whole picture stays under 8 million pixels (32 MB) on mobile
/// to match `crates/core/src/avif.rs`, or 16 million pixels (64 MB) on desktop.
pub fn fit_page(w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (w, h);
    }
    let (wf, hf) = (w as f64, h as f64);
    if hf > 2.0 * wf {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let max_pixels = 8_000_000.0;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let max_pixels = 16_000_000.0;
        // rounded down, so the pixel limit holds
        let scale = (1440.0 / wf).min((max_pixels / (wf * hf)).sqrt()).min(1.0);
        return (((wf * scale) as u32).max(1), ((hf * scale) as u32).max(1));
    }
    let scale = (2400.0 / wf.max(hf)).min(1.0);
    (((wf * scale).round() as u32).max(1), ((hf * scale).round() as u32).max(1))
}

/// Reads raw image bytes for a local `file://`, `cbz://path#entry`, or filesystem path.
pub fn read_local_image_bytes(uri: &str) -> Result<Vec<u8>, String> {
    if let Some(rest) = uri.strip_prefix("cbz://") {
        let (zip_path, inner) = rest.split_once('#').ok_or("invalid cbz uri")?;
        let file = File::open(zip_path).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let mut entry = zip.by_name(inner).map_err(|e| e.to_string())?;
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        Ok(buf)
    } else {
        let p = uri.strip_prefix("file://").unwrap_or(uri);
        std::fs::read(p).map_err(|e| e.to_string())
    }
}

/// File extension for image bytes (`png`, `jpg`, `webp`, `gif`, `avif`, `bmp`), defaulting to `"png"`.
pub fn image_extension(bytes: &[u8]) -> &'static str {
    crate::avif::image_ext(bytes).unwrap_or("png")
}

/// MIME type for a saved image extension.
pub fn image_mime(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        _ => "image/png",
    }
}

/// Crops encoded image bytes (PNG/JPEG/WebP/GIF/BMP/AVIF) by normalized `[x, y, w, h]` in `0.0..=1.0`,
/// encoding the cropped region as lossless PNG.
pub fn crop_image_bytes(bytes: &[u8], crop: [f32; 4]) -> Result<Vec<u8>, String> {
    let img = crate::avif::decode_dynamic(bytes)?;
    let (iw, ih) = (img.width(), img.height());
    if iw == 0 || ih == 0 {
        return Err("Image has zero dimensions".into());
    }
    let u0 = crop[0].clamp(0.0, 1.0);
    let v0 = crop[1].clamp(0.0, 1.0);
    let u1 = (u0 + crop[2].clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let v1 = (v0 + crop[3].clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let px = ((u0 * iw as f32).floor() as u32).min(iw.saturating_sub(1));
    let py = ((v0 * ih as f32).floor() as u32).min(ih.saturating_sub(1));
    let px2 = ((u1 * iw as f32).ceil() as u32).clamp(px + 1, iw);
    let py2 = ((v1 * ih as f32).ceil() as u32).clamp(py + 1, ih);
    let cropped = img.crop_imm(px, py, (px2 - px).max(1), (py2 - py).max(1));
    let mut out = std::io::Cursor::new(Vec::new());
    cropped
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("Failed to encode cropped image: {e}"))?;
    Ok(out.into_inner())
}

/// Decodes image bytes; `max_dim >= 2400` uses [`crate::avif::decode_page_rgba`] (skipping CPU
/// downscaling unless the page exceeds GPU memory/dimension limits), smaller non-zero values fit
/// inside a cover square, and `0` keeps native resolution.
pub fn decode_local_bytes(bytes: &[u8], max_dim: u32) -> Result<(u32, u32, Vec<u8>), String> {
    if max_dim >= 2400 {
        return crate::avif::decode_page_rgba(bytes);
    }
    if max_dim == 0 {
        return crate::avif::decode_rgba(bytes);
    }
    let img = crate::avif::decode_dynamic(bytes)?;
    let s = (max_dim as f64 / img.width().max(img.height()) as f64).min(1.0);
    let tw = ((img.width() as f64 * s).round() as u32).max(1);
    let th = ((img.height() as f64 * s).round() as u32).max(1);
    let img = if (tw, th) != (img.width(), img.height()) {
        img.resize_exact(tw, th, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
}

/// Decodes a page; `max_dim > 0` sizes it with [`fit_page`], 0 keeps it as is.
pub fn decode_local_image(uri: &str, max_dim: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = read_local_image_bytes(uri)?;
    decode_local_bytes(&bytes, max_dim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_a_folder_and_a_loose_archive_at_the_top_is_not_one() {
        let root = std::env::temp_dir().join(format!("holo-local-rule-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Series A")).unwrap();
        std::fs::write(root.join("Series A").join("Chapter 1.cbz"), b"zip").unwrap();
        std::fs::write(root.join("Loose Book.cbz"), b"zip").unwrap();
        let titles: Vec<String> = scan_local_manga(&root).into_iter().map(|m| m.title).collect();
        assert_eq!(titles, vec!["Series A".to_string()], "the loose file is not listed");
        let chapters = scan_local_chapters(&root.join("Series A"));
        assert_eq!(chapters.len(), 1, "an archive inside a title folder is a chapter");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn normal_pages_fit_in_2400() {
        assert_eq!(fit_page(1000, 1450), (1000, 1450));
        assert_eq!(fit_page(3000, 4350), (1655, 2400));
        assert_eq!(fit_page(4800, 2400), (2400, 1200), "a wide spread");
    }

    #[test]
    fn webtoon_strips_keep_their_width() {
        assert_eq!(fit_page(800, 10000), (800, 10000), "a long strip is not shrunk to 2400 tall");
        assert_eq!(fit_page(720, 20000), (720, 20000));
        assert_eq!(fit_page(1600, 9000), (1440, 8100), "very wide strips are narrowed to 1440");
        let (w, h) = fit_page(1200, 40000);
        assert!(w as u64 * h as u64 <= 16_000_000, "the whole picture stays under 16 million pixels");
        assert!(w >= 600, "still sharp: {w}");
    }

    #[test]
    fn natural_sorting_orders_numbers_humanly() {
        let mut names = vec!["ch10.cbz", "ch2.cbz", "ch1.cbz", "ch20.cbz"];
        names.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)));
        assert_eq!(names, vec!["ch1.cbz", "ch2.cbz", "ch10.cbz", "ch20.cbz"]);
    }

    #[test]
    fn image_extension_and_mime_detect_formats_and_local_bytes() {
        assert_eq!(image_extension(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"), "png");
        assert_eq!(image_extension(b"\xFF\xD8\xFF\xE0\x00\x10JFIF"), "jpg");
        assert_eq!(image_extension(b"RIFF\x24\x00\x00\x00WEBPVP8 "), "webp");
        assert_eq!(image_extension(b"GIF89a\x01\x00\x01\x00"), "gif");
        assert_eq!(image_extension(b"\x00\x00\x00\x18ftypavif\x00\x00\x00\x00avif"), "avif");
        assert_eq!(image_extension(b"BM\x1e\x00\x00\x00\x00\x00\x00\x00"), "bmp");
        assert_eq!(image_extension(b"unknown"), "png");
        assert_eq!(image_mime("jpg"), "image/jpeg");
        assert_eq!(image_mime("webp"), "image/webp");
        assert_eq!(image_mime("avif"), "image/avif");
        assert_eq!(image_mime("other"), "image/png");

        let root = std::env::temp_dir().join(format!("holo-local-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("p1.png");
        std::fs::write(&file, b"\x89PNG\r\n\x1a\ntest").unwrap();
        let uri = format!("file://{}", file.display());
        assert_eq!(read_local_image_bytes(&uri).unwrap(), b"\x89PNG\r\n\x1a\ntest");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn details_json_fallback_cover_and_chapter_numbering_work_end_to_end() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("holo-local-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        // Minimal valid 2x2 PNG bytes.
        let mut png_bytes = Vec::new();
        {
            let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 120, 220, 255]));
            let mut cur = std::io::Cursor::new(&mut png_bytes);
            img.write_to(&mut cur, image::ImageFormat::Png).unwrap();
        }

        // Title 1: has details.json + CBZ chapters (no cover.* -> auto-fallback to page 1 of Ch 1 CBZ).
        let t1 = root.join("Manga One");
        std::fs::create_dir_all(&t1).unwrap();
        std::fs::write(
            t1.join("details.json"),
            r#"{"title":"Custom Title One","author":"Jane Doe","artist":"John Art","description":"A local test.","genre":["Action","Fantasy"],"status":"Completed"}"#,
        )
        .unwrap();
        for (fname, page_name) in [("Chapter 1.cbz", "001.png"), ("Chapter 2.5.cbz", "001.png"), ("Chapter 10.cbz", "001.png")] {
            let f = File::create(t1.join(fname)).unwrap();
            let mut z = zip::ZipWriter::new(f);
            z.start_file(page_name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(&png_bytes).unwrap();
            z.finish().unwrap();
        }

        // Title 2: image folder chapter (no cover.* -> auto-fallback to file:// image).
        let t2 = root.join("Manga Two");
        let ch_dir = t2.join("Ch. 01");
        std::fs::create_dir_all(&ch_dir).unwrap();
        std::fs::write(ch_dir.join("01.png"), &png_bytes).unwrap();
        std::fs::write(ch_dir.join("02.png"), &png_bytes).unwrap();

        let manga = scan_local_manga(&root);
        assert_eq!(manga.len(), 2);
        let m1 = manga.iter().find(|m| m.title == "Custom Title One").expect("details.json title applied");
        assert_eq!(m1.author, "Jane Doe");
        assert_eq!(m1.artist, "John Art");
        assert_eq!(m1.genre, "Action, Fantasy");
        assert_eq!(m1.status, 2);
        assert!(m1.thumbnail_url.starts_with("cbz://") && m1.thumbnail_url.contains("Chapter 1.cbz#001.png"), "cbz fallback cover: {}", m1.thumbnail_url);
        let (cw, ch, rgba) = decode_local_image(&m1.thumbnail_url, 360).unwrap();
        assert_eq!((cw, ch, rgba.len()), (2, 2, 16));

        let m2 = manga.iter().find(|m| m.title == "Manga Two").unwrap();
        assert!(m2.thumbnail_url.starts_with("file://") && m2.thumbnail_url.ends_with("01.png"), "folder fallback cover: {}", m2.thumbnail_url);
        let chs2 = scan_local_chapters(&t2);
        assert_eq!(chs2.len(), 1);
        assert_eq!(chs2[0].name, "Ch. 01", "dots in chapter folder names must not be stripped as extensions");

        // Chapter ordering is newest first, with real parsed chapter numbers (not reversed!).
        let chs = scan_local_chapters(&t1);
        let nums: Vec<f32> = chs.iter().map(|c| c.chapter_number).collect();
        assert_eq!(nums, vec![10.0, 2.5, 1.0]);
        let pages = list_local_pages(Path::new(&chs[2].url));
        assert_eq!(pages.len(), 1);
        let (pw, ph, _) = decode_local_image(&pages[0].image_url, 2400).unwrap();
        assert_eq!((pw, ph), (2, 2));

        let _ = std::fs::remove_dir_all(&root);
    }
}
