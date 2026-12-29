//! Persistent configuration and secret paths for `holo-server`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DEFAULT_HTTP_BIND: &str = "0.0.0.0:48222";
pub const DEFAULT_UPDATE_INTERVAL_MINS: u32 = 60;
pub const DEFAULT_SYNC_INTERVAL_MINS: u32 = 5;
pub const DEFAULT_AUTO_BACKUP_HOURS: u32 = 24;
pub const DEFAULT_AUTO_BACKUP_KEEP: usize = 7;
pub const DEFAULT_DOWNLOAD_CAP_MB: u64 = 10_240; // 10 GB
pub const DEFAULT_MAX_DOWNLOADS_PER_UPDATE: usize = 20;
pub const DEFAULT_CACHE_POOL_MB: u32 = 1024; // 1 GB
pub const DEFAULT_CACHE_TTL_DAYS: u32 = 30;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    /// Display name advertised over LAN cache discovery beacons.
    pub device_name: String,
    /// Primary HTTP bind (`<ip>:<port>`): serves BOTH the minimal Web UI and the embedded `holo-sync` v1 endpoints.
    pub http_bind: String,
    /// Optional extra HTTP bind dedicated solely to `holo-sync` v1 (e.g. `0.0.0.0:8787`), empty = disabled.
    pub extra_sync_bind: String,
    /// Enable the built-in zero-knowledge E2EE `holo-sync` v1 server (`/v1/health`, `/v1/sync`).
    pub embedded_sync_enabled: bool,
    /// Allow new E2EE vaults to be initialized on the embedded sync server.
    pub embedded_sync_allow_new_vaults: bool,
    /// Maximum number of vaults on the embedded sync server (`0` = unlimited).
    pub embedded_sync_max_vaults: usize,
    /// Optional external `holo-sync` URL (e.g. Cloudflare Workers). When empty, `holo-server` syncs
    /// directly against its own embedded `holo-sync` vault (when a sync passphrase is configured).
    pub external_sync_url: String,
    /// Optional public/remote URL pointing ONLY at the sync-only port (`extra_sync_bind`, e.g. `:8787`)
    /// for Tailscale or Cloudflare Tunnel access. Keeps the Web Dashboard strictly LAN-only.
    pub public_sync_url: String,
    /// Embedded E2EE media cache backend: `"none"`, `"disk"`, or `"s3"`.
    pub cache_backend: String,
    /// Custom folder for NAS Local Disk E2EE cache (empty = `<data>/e2ee_cache`).
    pub e2ee_cache_dir: String,
    /// Storage cap for covers & manga pages in MiB (default `5120` = 5 GB).
    pub e2ee_cache_cap_mb: u64,
    /// Opt-in: cache anime HLS video segments in the E2EE media cache (separate cap).
    pub hls_cache_enabled: bool,
    /// Separate storage cap for HLS video segments in MiB (default `20480` = 20 GB).
    pub hls_cache_cap_mb: u64,
    /// Optional S3 / Cloudflare R2 configuration for `cache_backend = "s3"`.
    pub s3_endpoint: String,
    pub s3_bucket: String,
    pub s3_region: String,
    /// Share covers, reader pages, manga downloads, and anime episodes on LAN / Tailscale (`TCP 48221`, `UDP 48220`).
    pub lan_cache_share: bool,
    /// Opt-in: populate and reuse personal zero-knowledge E2EE cloud cache (S3 / R2) via `external_sync_url`.
    pub cloud_cache_enabled: bool,
    /// Scheduled library update interval in minutes (`0` = manual only).
    pub update_interval_mins: u32,
    /// Scheduled sync interval in minutes (`0` = manual only).
    pub sync_interval_mins: u32,
    /// Scheduled `.tachibk` backup interval in hours (`0` = off).
    pub auto_backup_hours: u32,
    /// Maximum number of automatic `.tachibk` files kept in `<data>/backups/`.
    pub auto_backup_keep: usize,
    /// Automatically download newly discovered unread manga chapters during updates.
    pub auto_download_manga: bool,
    /// Automatically download newly discovered unwatched anime episodes during updates.
    pub auto_download_anime: bool,
    /// Automatically download newly discovered unread Light Novel chapters during updates.
    #[serde(default = "default_true")]
    pub auto_download_novel: bool,
    /// Preferred anime download quality (`"1080p"`, `"720p"`, `"best"`, `"480p"`).
    pub anime_quality: String,
    /// Safety cap on how many new chapters/episodes are downloaded in a single update cycle.
    pub max_downloads_per_update: usize,
    /// Maximum storage pool for downloaded chapters & episodes in MiB (`0` = unlimited).
    pub download_cap_mb: u64,
    /// Automatically delete downloaded chapters/episodes once marked read/watched (including via Sync).
    pub delete_read_downloads: bool,
    /// Bounded cache pool limit for reader pages & browse covers in MiB (`0` = unlimited).
    pub cache_pool_mb: u32,
    /// Sliding TTL expiry in days for unused cache pool entries (`0` = never expire).
    pub cache_ttl_days: u32,
    /// Include Private Vault titles in sync, updates, auto-downloads, backups, and LAN cache serving.
    /// Strictly `false` by default; explicit opt-in only.
    pub include_private: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            device_name: default_hostname(),
            http_bind: DEFAULT_HTTP_BIND.to_string(),
            extra_sync_bind: String::new(),
            embedded_sync_enabled: true,
            embedded_sync_allow_new_vaults: true,
            embedded_sync_max_vaults: 0,
            external_sync_url: String::new(),
            public_sync_url: String::new(),
            cache_backend: "none".to_string(),
            e2ee_cache_dir: String::new(),
            e2ee_cache_cap_mb: 5120,
            hls_cache_enabled: false,
            hls_cache_cap_mb: 20_480,
            s3_endpoint: String::new(),
            s3_bucket: String::new(),
            s3_region: "auto".to_string(),
            lan_cache_share: true,
            cloud_cache_enabled: false,
            update_interval_mins: DEFAULT_UPDATE_INTERVAL_MINS,
            sync_interval_mins: DEFAULT_SYNC_INTERVAL_MINS,
            auto_backup_hours: DEFAULT_AUTO_BACKUP_HOURS,
            auto_backup_keep: DEFAULT_AUTO_BACKUP_KEEP,
            auto_download_manga: true,
            auto_download_anime: true,
            auto_download_novel: true,
            anime_quality: "1080p".to_string(),
            max_downloads_per_update: DEFAULT_MAX_DOWNLOADS_PER_UPDATE,
            download_cap_mb: DEFAULT_DOWNLOAD_CAP_MB,
            delete_read_downloads: true,
            cache_pool_mb: DEFAULT_CACHE_POOL_MB,
            cache_ttl_days: DEFAULT_CACHE_TTL_DAYS,
            include_private: false,
        }
    }
}

impl ServerConfig {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("server-config.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        let p = Self::path(data_dir);
        let Ok(raw) = fs::read_to_string(&p) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let p = Self::path(data_dir);
        let tmp = data_dir.join("server-config.json.tmp");
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&tmp, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &p).map_err(|e| e.to_string())
    }
}

/// Optional admin key protecting the Web Dashboard & `/api/*` endpoints.
pub fn admin_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join("secrets").join("server_admin_key")
}

/// Optional access key (`X-Holo-Access`) protecting the embedded `holo-sync` v1 server.
pub fn embedded_sync_access_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join("secrets").join("embedded_sync_access_key")
}

/// Secret keys for optional S3 / Cloudflare R2 E2EE media cache on `holo-server`.
pub fn s3_access_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join("secrets").join("s3_access_key")
}

pub fn s3_secret_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join("secrets").join("s3_secret_key")
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("HOLO_SERVER_DATA")
        && !d.trim().is_empty()
    {
        return PathBuf::from(d);
    }
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Holo Server")
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library/Application Support/Holo Server")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("holo-server")
    }
}

pub fn default_hostname() -> String {
    if let Ok(h) = std::env::var("HOSTNAME")
        && !h.trim().is_empty()
    {
        return format!("{} (Server)", h.trim());
    }
    if let Ok(h) = std::env::var("COMPUTERNAME")
        && !h.trim().is_empty()
    {
        return format!("{} (Server)", h.trim());
    }
    #[cfg(unix)]
    if let Ok(h) = fs::read_to_string("/etc/hostname")
        && !h.trim().is_empty()
    {
        return format!("{} (Server)", h.trim());
    }
    "Holo Server".to_string()
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod novel_config_tests {
    use super::*;

    #[test]
    fn auto_download_novel_defaults_true_and_roundtrips() {
        let cfg = ServerConfig::default();
        assert!(cfg.auto_download_novel);
        let raw = serde_json::to_value(&cfg).unwrap();
        let mut without = raw.clone();
        without.as_object_mut().unwrap().remove("auto_download_novel");
        let parsed_missing: ServerConfig = serde_json::from_value(without).unwrap();
        assert!(parsed_missing.auto_download_novel);
        let mut off = cfg;
        off.auto_download_novel = false;
        let round: ServerConfig = serde_json::from_str(&serde_json::to_string(&off).unwrap()).unwrap();
        assert!(!round.auto_download_novel);
    }
}
