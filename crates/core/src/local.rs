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
        out.push(MangaItem {
            source_id: LOCAL_SOURCE_ID,
            url: path.to_string_lossy().into_owned(),
            title: name.to_string(),
            thumbnail_url: cover,
            ..Default::default()
        });
    }
    out.sort_by(|a, b| natural_key(&a.title).cmp(&natural_key(&b.title)));
    out
}

fn find_local_cover(dir: &Path) -> Option<String> {
    for candidate in ["cover.jpg", "cover.jpeg", "cover.png", "cover.webp"] {
        let p = dir.join(candidate);
        if p.is_file() {
            return Some(format!("file://{}", p.to_string_lossy()));
        }
    }
    None
}

pub fn scan_local_chapters(manga_dir: &Path) -> Vec<ChapterItem> {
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
            let label = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(name)
                .to_string();
            raw.push((label, path));
        }
    }
    raw.sort_by(|a, b| natural_key(&b.0).cmp(&natural_key(&a.0)));
    raw.into_iter()
        .enumerate()
        .map(|(i, (name, path))| ChapterItem {
            url: path.to_string_lossy().into_owned(),
            name,
            chapter_number: (i + 1) as f32,
            downloaded_path: path.to_string_lossy().into_owned(),
            ..Default::default()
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
/// and blurry; the whole picture stays under 16 million pixels (64 MB).
pub fn fit_page(w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (w, h);
    }
    let (wf, hf) = (w as f64, h as f64);
    if hf > 2.0 * wf {
        // rounded down, so the pixel limit holds
        let scale = (1440.0 / wf).min((16_000_000.0 / (wf * hf)).sqrt()).min(1.0);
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

/// Decodes a page; `max_dim > 0` sizes it with [`fit_page`], 0 keeps it as is.
pub fn decode_local_image(uri: &str, max_dim: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = read_local_image_bytes(uri)?;
    let img = crate::avif::decode_dynamic(&bytes)?;
    let (tw, th) = if max_dim == 0 {
        (img.width(), img.height())
    } else if max_dim < 2400 {
        // small sizes (covers): plain fit in a square
        let s = (max_dim as f64 / img.width().max(img.height()) as f64).min(1.0);
        ((img.width() as f64 * s).round() as u32, (img.height() as f64 * s).round() as u32)
    } else {
        fit_page(img.width(), img.height())
    };
    let img = if (tw, th) != (img.width(), img.height()) {
        img.resize_exact(tw.max(1), th.max(1), image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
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
}
