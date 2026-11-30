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
pub fn decode_local_image(uri: &str, max_dim: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = if let Some(rest) = uri.strip_prefix("cbz://") {
        let (zip_path, inner) = rest.split_once('#').ok_or("invalid cbz uri")?;
        let file = File::open(zip_path).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let mut entry = zip.by_name(inner).map_err(|e| e.to_string())?;
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        buf
    } else {
        let p = uri.strip_prefix("file://").unwrap_or(uri);
        std::fs::read(p).map_err(|e| e.to_string())?
    };
    let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
    let img = if max_dim > 0 && (img.width() > max_dim || img.height() > max_dim) {
        img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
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
    fn natural_sorting_orders_numbers_humanly() {
        let mut names = vec!["ch10.cbz", "ch2.cbz", "ch1.cbz", "ch20.cbz"];
        names.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)));
        assert_eq!(names, vec!["ch1.cbz", "ch2.cbz", "ch10.cbz", "ch20.cbz"]);
    }
}
