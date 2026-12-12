//! Persistent disk cache helpers for square cover thumbnails and bounded-LRU reader pages.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Default bounded capacity for cached online reader pages (256 MiB).
pub const PAGE_CACHE_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Target size after an LRU trim pass (200 MiB).
pub const PAGE_CACHE_TRIM_BYTES: u64 = 200 * 1024 * 1024;

/// Stable 64-bit FNV-1a digest over `parts` separated by `\0`.
pub fn fnv1a64(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for (idx, p) in parts.iter().enumerate() {
        if idx > 0 {
            h = (h ^ 0xff).wrapping_mul(0x100000001b3);
        }
        for b in p.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

/// Primary filename for a cover image keyed by its resolved image URL.
pub fn cover_url_name(url: &str) -> String {
    fnv1a64(&[url])
}

/// Secondary persistent fallback filename keyed by stable `cover_key` (`cov:{source}:{manga_url}`).
pub fn cover_key_name(cover_key: &str) -> String {
    format!("k_{}", fnv1a64(&[cover_key]))
}

/// Stable filename for a cached reader page image.
pub fn page_cache_name(source_id: i64, image_url: &str) -> String {
    let src = source_id.to_string();
    format!("p_{}", fnv1a64(&[&src, image_url]))
}

/// Reads a non-trivial cached file (`> 64` bytes) and refreshes its modification time for LRU.
pub fn read_hit(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() <= 64 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.len() <= 64 {
        return None;
    }
    if let Ok(f) = fs::File::options().write(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
    Some(bytes)
}

/// Writes `bytes` atomically via a temporary sibling file so readers never observe partial files.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = tmp_path(path);
    fs::write(&tmp, bytes)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

fn tmp_path(path: &Path) -> PathBuf {
    let n = path.file_name().and_then(|s| s.to_str()).unwrap_or("cache");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    path.with_file_name(format!(".{n}.{pid}.{nanos}.tmp"))
}

/// Encodes square `size x size` RGBA pixels as a compact JPEG for persistent cover storage.
pub fn encode_cover_jpeg(rgba: &[u8], size: u32, quality: u8) -> Result<Vec<u8>, String> {
    if rgba.len() != (size * size * 4) as usize {
        return Err("invalid cover buffer size".into());
    }
    let mut rgb = Vec::with_capacity((size * size * 3) as usize);
    for px in rgba.chunks_exact(4) {
        rgb.extend_from_slice(&px[..3]);
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode(&rgb, size, size, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Keeps compact WebP/JPEG/AVIF payloads as-is (zero generation loss); only transcodes oversized
/// uncompressed/giant PNGs (> 1.5 MiB) into q90 JPEG when smaller.
pub fn optimize_page_bytes(bytes: &[u8]) -> Vec<u8> {
    const REENCODE_THRESHOLD: usize = 1_572_864;
    if bytes.len() <= REENCODE_THRESHOLD {
        return bytes.to_vec();
    }
    if matches!(
        image::guess_format(bytes),
        Ok(image::ImageFormat::Png)
    ) {
        if let Ok(img) = image::load_from_memory(bytes) {
            let rgb = img.to_rgb8();
            let mut out = Vec::new();
            if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
                .encode(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)
                .is_ok()
                && !out.is_empty()
                && out.len() < bytes.len()
            {
                return out;
            }
        }
    }
    bytes.to_vec()
}

/// Removes stale `.tmp` files and trims oldest-modified files when total size exceeds `max_bytes`.
pub fn trim_lru(dir: &Path, max_bytes: u64, target_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let p = entry.path();
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name.starts_with('.') && name.ends_with(".tmp") {
            let _ = fs::remove_file(&p);
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total = total.saturating_add(len);
        files.push((p, len, mtime));
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, _, m)| *m);
    for (p, len, _) in files {
        if total <= target_bytes {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn names_are_deterministic_and_distinct() {
        assert_eq!(cover_url_name("https://a.test/1.jpg"), cover_url_name("https://a.test/1.jpg"));
        assert_ne!(cover_url_name("https://a.test/1.jpg"), cover_url_name("https://a.test/2.jpg"));
        assert_ne!(cover_key_name("cov:1:/m/1"), cover_url_name("cov:1:/m/1"));
        assert_ne!(page_cache_name(1, "https://a.test/p0.webp"), page_cache_name(2, "https://a.test/p0.webp"));
    }

    #[test]
    fn write_atomic_and_lru_eviction_keep_newest_entries() {
        let dir = std::env::temp_dir().join(format!("holo-disk-cache-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let f1 = dir.join("old");
        let f2 = dir.join("mid");
        let f3 = dir.join("new");
        write_atomic(&f1, &[1u8; 200]).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        write_atomic(&f2, &[2u8; 200]).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        write_atomic(&f3, &[3u8; 200]).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        // Touch f1 via read_hit so f2 becomes oldest.
        assert_eq!(read_hit(&f1).unwrap().len(), 200);

        trim_lru(&dir, 500, 400);
        assert!(f1.exists(), "touched entry must be retained");
        assert!(!f2.exists(), "oldest untouched entry must be evicted");
        assert!(f3.exists(), "newest entry must be retained");
        let _ = fs::remove_dir_all(&dir);
    }
}
