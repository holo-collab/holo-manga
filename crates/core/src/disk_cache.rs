//! Persistent disk cache helpers for square cover thumbnails and bounded-LRU + sliding-TTL
//! reader page / browse cover pools.

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// Default bounded capacity for the managed persistent cache pool (512 MiB).
pub const DEFAULT_CACHE_POOL_MB: u32 = 512;
/// Default sliding expiry for unused cache entries (30 days; `0` = never expire).
pub const DEFAULT_CACHE_TTL_DAYS: u32 = 30;
/// Legacy constant: default bounded capacity for cached online reader pages (256 MiB).
pub const PAGE_CACHE_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Legacy constant: target size after an LRU trim pass (200 MiB).
pub const PAGE_CACHE_TRIM_BYTES: u64 = 200 * 1024 * 1024;
/// Minimum new bytes written before re-scanning the cache pool for TTL/LRU eviction.
const PAGE_CACHE_TRIM_EVERY_BYTES: u64 = 16 * 1024 * 1024;
/// Only touch file mtime on cache hits when older than this (10 min), keeping sliding TTL
/// accurate while avoiding redundant APFS/ext4/NTFS metadata writes on rapid re-reads.
const READ_HIT_TOUCH_INTERVAL: Duration = Duration::from_secs(600);

/// Live process-wide cache pool size cap (`0` = unlimited), updated whenever Settings change.
static POLICY_MAX_BYTES: AtomicU64 = AtomicU64::new(DEFAULT_CACHE_POOL_MB as u64 * 1024 * 1024);
/// Live process-wide sliding TTL in seconds (`0` = never expire), updated whenever Settings change.
static POLICY_TTL_SECS: AtomicU64 = AtomicU64::new(DEFAULT_CACHE_TTL_DAYS as u64 * 86_400);
/// Tracks bytes written since the last throttled LRU scan (starts at threshold so the first write trims stale files).
static TRIM_PENDING_BYTES: AtomicU64 = AtomicU64::new(PAGE_CACHE_TRIM_EVERY_BYTES);

/// Active policy governing persistent cache eviction and sliding TTL expiry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CachePolicy {
    /// Maximum combined bytes across managed pool directories (`0` = unlimited).
    pub max_bytes: u64,
    /// Sliding expiry in seconds since last access (`0` = never expire).
    pub ttl_secs: u64,
}

impl CachePolicy {
    pub fn from_settings(pool_mb: u32, ttl_days: u32) -> Self {
        Self {
            max_bytes: (pool_mb as u64).saturating_mul(1024 * 1024),
            ttl_secs: (ttl_days as u64).saturating_mul(86_400),
        }
    }

    /// Hysteresis trim target (85% of `max_bytes`) so eviction does not run on every subsequent write.
    pub fn target_bytes(self) -> u64 {
        if self.max_bytes == 0 {
            0
        } else {
            (self.max_bytes / 20).saturating_mul(17).max(1)
        }
    }
}

/// Updates the process-wide persistent cache policy immediately (zero restart needed).
pub fn set_cache_policy(max_bytes: u64, ttl_secs: u64) {
    POLICY_MAX_BYTES.store(max_bytes, Ordering::Relaxed);
    POLICY_TTL_SECS.store(ttl_secs, Ordering::Relaxed);
}

/// Updates the process-wide cache policy from `AppSettings` values (`cache_pool_mb`, `cache_ttl_days`).
pub fn set_cache_policy_from_settings(pool_mb: u32, ttl_days: u32) {
    let p = CachePolicy::from_settings(pool_mb, ttl_days);
    set_cache_policy(p.max_bytes, p.ttl_secs);
}

/// Returns the current live persistent cache policy.
pub fn cache_policy() -> CachePolicy {
    CachePolicy {
        max_bytes: POLICY_MAX_BYTES.load(Ordering::Relaxed),
        ttl_secs: POLICY_TTL_SECS.load(Ordering::Relaxed),
    }
}

/// Formats a byte count cleanly for Settings summaries (`"0 MB"`, `"142 MB"`, `"1.4 GB"`).
pub fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    if bytes >= (1024 * 1024 * 1024) {
        format!("{:.1} GB", bytes as f64 / GIB)
    } else if bytes >= (1024 * 1024) {
        format!("{} MB", (bytes as f64 / MIB).round() as u64)
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else if bytes == 0 {
        "0 MB".into()
    } else {
        "1 KB".into()
    }
}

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

/// Reads a non-trivial cached file (`> 64` bytes) under the active sliding TTL policy.
/// Expired entries are removed lazily and return `None`; valid hits refresh `mtime` (sliding TTL).
pub fn read_hit(path: &Path) -> Option<Vec<u8>> {
    read_hit_with_ttl(path, cache_policy().ttl_secs)
}

/// Reads a pinned persistent cache entry (e.g., Library covers) that never expires by TTL,
/// while still lazily refreshing its `mtime`.
pub fn read_hit_pinned(path: &Path) -> Option<Vec<u8>> {
    read_hit_with_ttl(path, 0)
}

/// Reads a non-trivial cached file (`> 64` bytes), enforcing `ttl_secs` (`0` = no expiry)
/// and refreshing its modification time on hit so active entries stay warm.
pub fn read_hit_with_ttl(path: &Path, ttl_secs: u64) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() <= 64 {
        return None;
    }
    let now = SystemTime::now();
    let age = meta.modified().ok().and_then(|m| now.duration_since(m).ok());
    if ttl_secs > 0 && age.is_some_and(|a| a.as_secs() >= ttl_secs) {
        let _ = fs::remove_file(path);
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.len() <= 64 {
        return None;
    }
    let stale_mtime = age.is_none_or(|a| a >= READ_HIT_TOUCH_INTERVAL);
    if stale_mtime
        && let Ok(f) = fs::File::options().write(true).open(path)
    {
        let _ = f.set_modified(now);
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

/// Keeps compact WebP/JPEG/AVIF payloads as-is with zero copy; only transcodes oversized
/// uncompressed/giant PNGs (> 1.5 MiB) into q90 JPEG directly from the already-decoded `rgba`
/// buffer (avoiding a second full PNG decode on CPU).
pub fn optimize_page_bytes_with_rgba<'a>(bytes: &'a [u8], w: u32, h: u32, rgba: &[u8]) -> Cow<'a, [u8]> {
    const REENCODE_THRESHOLD: usize = 1_572_864;
    if bytes.len() <= REENCODE_THRESHOLD {
        return Cow::Borrowed(bytes);
    }
    if matches!(image::guess_format(bytes), Ok(image::ImageFormat::Png))
        && w > 0
        && h > 0
        && rgba.len() == (w as usize * h as usize * 4)
    {
        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for px in rgba.chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
        }
        let mut out = Vec::new();
        if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
            .encode(&rgb, w, h, image::ExtendedColorType::Rgb8)
            .is_ok()
            && !out.is_empty()
            && out.len() < bytes.len()
        {
            return Cow::Owned(out);
        }
    }
    Cow::Borrowed(bytes)
}

/// Returns `true` when `bytes` is an oversized PNG (> 1.5 MiB) worth transcoding to q90 JPEG on
/// a background cache-writer thread.
pub fn should_reencode_page_png(bytes: &[u8]) -> bool {
    const REENCODE_THRESHOLD: usize = 1_572_864;
    bytes.len() > REENCODE_THRESHOLD && matches!(image::guess_format(bytes), Ok(image::ImageFormat::Png))
}

/// Encodes an already-decoded RGB8 buffer as q90 JPEG when smaller than `orig_len` (zero second PNG decode).
pub fn optimize_page_rgb_to_jpeg(orig: Vec<u8>, rgb: &[u8], w: u32, h: u32) -> Vec<u8> {
    if w > 0 && h > 0 && rgb.len() == (w as usize * h as usize * 3) {
        let mut out = Vec::new();
        if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
            .encode(rgb, w, h, image::ExtendedColorType::Rgb8)
            .is_ok()
            && !out.is_empty()
            && out.len() < orig.len()
        {
            return out;
        }
    }
    orig
}

/// Keeps compact WebP/JPEG/AVIF payloads as-is (zero generation loss); only transcodes oversized
/// uncompressed/giant PNGs (> 1.5 MiB) into q90 JPEG when smaller.
pub fn optimize_page_bytes(bytes: &[u8]) -> Vec<u8> {
    const REENCODE_THRESHOLD: usize = 1_572_864;
    if bytes.len() <= REENCODE_THRESHOLD {
        return bytes.to_vec();
    }
    if matches!(image::guess_format(bytes), Ok(image::ImageFormat::Png))
        && let Ok(img) = image::load_from_memory(bytes)
    {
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
    bytes.to_vec()
}

/// Returns `(total_bytes, file_count)` across all managed cache pool directories (ignoring `.tmp`).
pub fn pool_stats(dirs: &[&Path]) -> (u64, usize) {
    let mut total: u64 = 0;
    let mut count: usize = 0;
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name.starts_with('.') && name.ends_with(".tmp") {
                continue;
            }
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                total = total.saturating_add(meta.len());
                count += 1;
            }
        }
    }
    (total, count)
}

/// Throttled multi-directory pool trim using the live [`cache_policy`].
/// Pass `added_bytes = u64::MAX` to force an immediate trim (e.g. after lowering limits in Settings).
pub fn trim_pool_throttled(dirs: &[&Path], added_bytes: u64) {
    let force = added_bytes == u64::MAX;
    if !force {
        let prev = TRIM_PENDING_BYTES.fetch_add(added_bytes.max(1), Ordering::AcqRel);
        if prev.saturating_add(added_bytes.max(1)) < PAGE_CACHE_TRIM_EVERY_BYTES {
            return;
        }
    }
    TRIM_PENDING_BYTES.store(0, Ordering::Release);
    let _ = trim_pool(dirs, cache_policy());
}

/// Enforces `policy` across all managed `dirs` (e.g. `pages/` + ephemeral `covers/`, never
/// `persistent_covers/` or `downloads/`):
/// 1. Cleans stale `.tmp` files.
/// 2. Deletes entries whose `mtime` age exceeds `policy.ttl_secs` (when `ttl_secs > 0`).
/// 3. If `policy.max_bytes > 0` and remaining total exceeds `policy.max_bytes`, deletes the
///    oldest-unused entries across all `dirs` down to `policy.target_bytes()`.
/// Returns remaining `(total_bytes, file_count)`.
pub fn trim_pool(dirs: &[&Path], policy: CachePolicy) -> (u64, usize) {
    let now = SystemTime::now();
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;

    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else { continue };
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
            if policy.ttl_secs > 0
                && now
                    .duration_since(mtime)
                    .is_ok_and(|age| age.as_secs() >= policy.ttl_secs)
            {
                let _ = fs::remove_file(&p);
                continue;
            }
            total = total.saturating_add(len);
            files.push((p, len, mtime));
        }
    }

    let mut remaining = files.len();
    if policy.max_bytes > 0 && total > policy.max_bytes {
        let target = policy.target_bytes();
        files.sort_by_key(|(_, _, m)| *m);
        for (p, len, _) in files {
            if total <= target {
                break;
            }
            if fs::remove_file(&p).is_ok() {
                total = total.saturating_sub(len);
                remaining = remaining.saturating_sub(1);
            }
        }
    }
    (total, remaining)
}

/// Throttled variant of [`trim_lru`] for hot page-fetch workers: uses the live [`cache_policy`]
/// when called with default caps, or the explicit `(max_bytes, target_bytes)` otherwise.
pub fn trim_lru_throttled(dir: &Path, max_bytes: u64, target_bytes: u64, added_bytes: u64) {
    let prev = TRIM_PENDING_BYTES.fetch_add(added_bytes.max(1), Ordering::AcqRel);
    if prev.saturating_add(added_bytes.max(1)) >= PAGE_CACHE_TRIM_EVERY_BYTES {
        TRIM_PENDING_BYTES.store(0, Ordering::Release);
        trim_lru(dir, max_bytes, target_bytes);
    }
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
        write_atomic(&f2, &[2u8; 200]).unwrap();
        write_atomic(&f3, &[3u8; 200]).unwrap();
        // Backdate f1 (3h) and f2 (2h) so f1 is stale enough for read_hit to refresh its mtime.
        let now = SystemTime::now();
        let _ = fs::File::options().write(true).open(&f1).unwrap().set_modified(now - Duration::from_secs(3 * 3600));
        let _ = fs::File::options().write(true).open(&f2).unwrap().set_modified(now - Duration::from_secs(2 * 3600));
        // Touch f1 via read_hit so f2 becomes oldest.
        assert_eq!(read_hit_with_ttl(&f1, 0).unwrap().len(), 200);

        trim_lru(&dir, 500, 400);
        assert!(f1.exists(), "touched entry must be retained");
        assert!(!f2.exists(), "oldest untouched entry must be evicted");
        assert!(f3.exists(), "newest entry must be retained");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sliding_ttl_refreshes_used_entries_and_expires_stale_ones() {
        let dir = std::env::temp_dir().join(format!("holo-disk-cache-ttl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let used = dir.join("used_page");
        let expired = dir.join("expired_page");
        let pinned = dir.join("pinned_cover");
        write_atomic(&used, &[7u8; 128]).unwrap();
        write_atomic(&expired, &[8u8; 128]).unwrap();
        write_atomic(&pinned, &[9u8; 128]).unwrap();

        let now = SystemTime::now();
        // `used` is 20 min old (< 1h TTL, >= 10 min touch interval) -> read_hit refreshes mtime to now.
        let _ = fs::File::options().write(true).open(&used).unwrap().set_modified(now - Duration::from_secs(1200));
        // `expired` is 2h old (> 1h TTL) -> read_hit returns None and deletes it.
        let _ = fs::File::options().write(true).open(&expired).unwrap().set_modified(now - Duration::from_secs(7200));
        // `pinned` is 20 days old -> read_hit_pinned must still return it without expiring.
        let _ = fs::File::options().write(true).open(&pinned).unwrap().set_modified(now - Duration::from_secs(20 * 86_400));

        assert_eq!(read_hit_with_ttl(&used, 3600).unwrap().len(), 128);
        let used_age = fs::metadata(&used).unwrap().modified().unwrap().elapsed().unwrap();
        assert!(used_age < Duration::from_secs(30), "sliding TTL must refresh mtime on read hit");

        assert!(read_hit_with_ttl(&expired, 3600).is_none());
        assert!(!expired.exists(), "expired file must be cleaned up on read");

        assert_eq!(read_hit_pinned(&pinned).unwrap().len(), 128);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn trim_pool_evicts_across_pages_and_browse_covers_while_protecting_pinned_dir() {
        let base = std::env::temp_dir().join(format!("holo-disk-cache-pool-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let pages = base.join("pages");
        let browse = base.join("covers");
        let pinned = base.join("covers-library");
        fs::create_dir_all(&pages).unwrap();
        fs::create_dir_all(&browse).unwrap();
        fs::create_dir_all(&pinned).unwrap();

        let p_old = pages.join("p_old");
        let c_mid = browse.join("c_mid");
        let p_new = pages.join("p_new");
        let c_expired = browse.join("c_expired");
        let lib_cov = pinned.join("k_library");
        for f in [&p_old, &c_mid, &p_new, &c_expired, &lib_cov] {
            write_atomic(f, &[4u8; 200]).unwrap();
        }
        let now = SystemTime::now();
        let _ = fs::File::options().write(true).open(&c_expired).unwrap().set_modified(now - Duration::from_secs(10 * 86_400));
        let _ = fs::File::options().write(true).open(&p_old).unwrap().set_modified(now - Duration::from_secs(3600));
        let _ = fs::File::options().write(true).open(&c_mid).unwrap().set_modified(now - Duration::from_secs(1800));
        let _ = fs::File::options().write(true).open(&lib_cov).unwrap().set_modified(now - Duration::from_secs(90 * 86_400));

        // Managed pool = pages + browse (cap = 450 bytes -> target ~382 bytes, TTL = 7 days).
        // `c_expired` is dropped by TTL (remaining = 600 > 450), then `p_old` and `c_mid` are
        // evicted in LRU order until remaining <= 382 (leaving `p_new` = 200 bytes).
        let (rem_bytes, rem_count) = trim_pool(
            &[pages.as_path(), browse.as_path()],
            CachePolicy { max_bytes: 450, ttl_secs: 7 * 86_400 },
        );
        assert_eq!(rem_bytes, 200);
        assert_eq!(rem_count, 1);
        assert!(!c_expired.exists());
        assert!(!p_old.exists());
        assert!(!c_mid.exists());
        assert!(p_new.exists());
        assert!(lib_cov.exists(), "pinned library covers must never be evicted by pool trim");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn optimize_page_bytes_with_rgba_borrows_small_payloads() {
        let raw = vec![0xFFu8, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4];
        let out = optimize_page_bytes_with_rgba(&raw, 1, 1, &[10, 20, 30, 255]);
        assert!(matches!(out, Cow::Borrowed(_)), "small payloads must not copy");
        assert_eq!(out.as_ref(), raw.as_slice());
    }
}
