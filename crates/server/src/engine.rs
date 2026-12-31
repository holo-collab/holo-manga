//! Headless Holo Manga server engine:
//! - Manages `manga.db`, QuickJS extensions (`holo-js-host`), `LanCacheService`, and `EmbeddedSyncServer`
//! - Creates and restores Mihon/Holo `.tachibk` backups (excluding Private Vault unless opted in)
//! - Syncs library/read-progress via E2EE `holo-sync` (embedded or external)
//! - Periodically checks library sources for new manga chapters & anime episodes, downloads new
//!   updates so every device on LAN/Tailscale can reuse them instantly, and enforces the
//!   configurable download storage cap (evicting read downloads first, then oldest downloads).

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use holo_ext_js::engine::{Engine, Options};
use holo_ext_js::episodes;
use holo_ext_js::index;
use holo_ext_js::jar::{Cookie, Jar, RoutedNet, host_of};
use holo_ext_js::net::{Net, Web};
use holo_ext_js::stream::{Client, JarClient};
use holo_js_host::{HostConfig, HostCore, HostPaths, PoolSizes, convert};
use holo_sync_client::{
    Event as SyncEvent, Job as SyncJob, LanCacheStatus, UreqTransport, WorkerStateRef,
    access_key_path, active_lan_cache_passphrase, handle_job, lan_cache_key_path,
    passphrase_path, save_secret, secret_exists,
};
use manga_core::backup::{
    backup_bytes_is_private, create_tachibk_bytes_with, restore_tachibk_bytes_to,
};
use manga_core::db::MangaDb;
use manga_core::disk_cache::{format_bytes, pool_stats, set_cache_policy_from_settings, trim_pool};
use manga_core::model::{BackupStats, ChapterItem, MangaItem};
use manga_core::ui::{OFFICIAL_ADULT_LIST, OFFICIAL_LIST};
use serde::{Deserialize, Serialize};

use crate::config::{
    ServerConfig, admin_key_path, embedded_sync_access_key_path, s3_access_key_path,
    s3_secret_key_path,
};
use crate::e2ee_cache::{E2eeBackend, PoolDir, S3Cfg};
use crate::sync_srv::{EmbeddedSyncPolicy, EmbeddedSyncServer, EmbeddedSyncStats};

const MAX_LOG_ENTRIES: usize = 120;

#[derive(Clone, Debug, Serialize)]
pub struct LogEntry {
    pub ts_ms: i64,
    pub level: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct BackupFileInfo {
    pub name: String,
    pub size_bytes: u64,
    pub modified_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct UpdateSummary {
    pub titles_checked: usize,
    pub titles_skipped_missing_ext: usize,
    pub new_chapters_found: usize,
    pub chapters_downloaded: usize,
    pub episodes_downloaded: usize,
    pub covers_prefetched: usize,
    pub errors: usize,
    pub bytes_freed_by_cap: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RuntimeState {
    pub updating: bool,
    pub syncing: bool,
    pub current_task: String,
    pub last_update_ms: i64,
    pub last_sync_ms: i64,
    pub last_backup_ms: i64,
    pub last_sync_error: String,
    pub last_update: UpdateSummary,
}

#[derive(Clone, Debug, Serialize)]
pub struct SetupChecklistItem {
    pub id: &'static str,
    pub label: &'static str,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ServerStatus {
    pub version: String,
    pub device_name: String,
    pub lan_ips: Vec<String>,
    pub http_bind: String,
    pub extra_sync_bind: String,
    pub setup_uri: String,
    pub setup_qr_svg: String,
    pub setup_checklist: Vec<SetupChecklistItem>,
    pub config: ServerConfig,
    pub secrets: SecretsFlags,
    pub library: LibraryStats,
    pub storage: StorageStats,
    pub lan_cache: LanCacheStatusWire,
    pub cloud_cache: CloudCacheStatusWire,
    pub e2ee_cache_caps: holo_sync_client::CacheCapabilitiesWire,
    pub e2ee_media_used_bytes: u64,
    pub e2ee_hls_used_bytes: u64,
    pub embedded_sync: EmbeddedSyncStats,
    pub runtime: RuntimeState,
    pub backups: Vec<BackupFileInfo>,
    pub logs: Vec<LogEntry>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SecretsFlags {
    pub sync_passphrase_set: bool,
    pub external_sync_access_key_set: bool,
    pub lan_cache_key_set: bool,
    pub embedded_sync_access_key_set: bool,
    pub admin_key_set: bool,
    pub s3_keys_set: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct LibraryStats {
    pub manga_count: usize,
    pub anime_count: usize,
    pub private_manga_count: usize,
    pub private_anime_count: usize,
    pub installed_extensions: usize,
    pub downloaded_chapters: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct StorageStats {
    pub downloads_bytes: u64,
    pub downloads_cap_bytes: u64,
    pub cache_pool_bytes: u64,
    pub cache_pool_files: usize,
    pub cache_pool_cap_bytes: u64,
    pub persistent_covers_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct LanCacheStatusWire {
    pub sharing: bool,
    pub listen_addr: String,
    pub peer_count: usize,
    pub peer_names: Vec<String>,
    pub hits_served: u64,
    pub bytes_served: u64,
    pub hits_reused: u64,
    pub bytes_reused: u64,
}

impl From<LanCacheStatus> for LanCacheStatusWire {
    fn from(s: LanCacheStatus) -> Self {
        Self {
            sharing: s.sharing,
            listen_addr: s.listen_addr,
            peer_count: s.peer_count,
            peer_names: s.peer_names,
            hits_served: s.hits_served,
            bytes_served: s.bytes_served,
            hits_reused: s.hits_reused,
            bytes_reused: s.bytes_reused,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CloudCacheStatusWire {
    pub enabled: bool,
    pub ready: bool,
    pub unsupported: bool,
    pub hits: u64,
    pub uploads: u64,
    pub bytes_fetched: u64,
    pub bytes_uploaded: u64,
}

impl From<holo_sync_client::CloudCacheStatus> for CloudCacheStatusWire {
    fn from(s: holo_sync_client::CloudCacheStatus) -> Self {
        Self {
            enabled: s.enabled,
            ready: s.ready,
            unsupported: s.unsupported,
            hits: s.hits,
            uploads: s.uploads,
            bytes_fetched: s.bytes_fetched,
            bytes_uploaded: s.bytes_uploaded,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ConfigPatch {
    pub config: Option<ServerConfig>,
    pub sync_passphrase: Option<String>,
    pub external_sync_access_key: Option<String>,
    pub lan_cache_key: Option<String>,
    pub embedded_sync_access_key: Option<String>,
    pub admin_key: Option<String>,
    pub s3_access_key: Option<String>,
    pub s3_secret_key: Option<String>,
}

pub struct ServerEngine {
    pub data_dir: PathBuf,
    pub db: Mutex<MangaDb>,
    pub host: HostCore,
    pub embedded_sync: EmbeddedSyncServer,
    pub config: Mutex<ServerConfig>,
    sync_worker_state: Mutex<WorkerStateRef>,
    runtime: Mutex<RuntimeState>,
    logs: Mutex<VecDeque<LogEntry>>,
    update_lock: Mutex<()>,
    sync_lock: Mutex<()>,
    shutdown: AtomicBool,
    shutdown_mu: Mutex<bool>,
    shutdown_cv: Condvar,
    bound_addrs: Mutex<Vec<SocketAddr>>,
}

impl ServerEngine {
    pub fn start(data_dir: PathBuf, config: ServerConfig) -> Result<Arc<Self>, String> {
        fs::create_dir_all(&data_dir).map_err(|e| format!("create data dir: {e}"))?;
        let backups_dir = data_dir.join("backups");
        let _ = fs::create_dir_all(&backups_dir);

        let db = MangaDb::open(&data_dir.join("manga.db"))
            .map_err(|e| format!("open manga.db: {e}"))?;
        let _ = db.set_local_device_name(&config.device_name);
        db.set_sync_active(!config.external_sync_url.trim().is_empty() || config.embedded_sync_enabled);

        let embedded_sync = EmbeddedSyncServer::open(
            &data_dir,
            EmbeddedSyncPolicy {
                enabled: config.embedded_sync_enabled,
                allow_new_vaults: config.embedded_sync_allow_new_vaults,
                max_vaults: config.embedded_sync_max_vaults,
            },
        )?;

        let jar = Arc::new(Jar::new(Some(data_dir.join("site-cookies.json"))));
        let _ = jar.widen_bare_domains();
        let route = Arc::new(RoutedNet {
            web: Arc::new(Web::default()),
            native: None,
            jar: jar.clone(),
            prefer_native: false,
        });
        let net: Arc<dyn Net> = route.clone();
        let opts = Options {
            idle_limit: Duration::from_secs(5 * 60),
            ..Options::default()
        };
        let engine = Engine::new(data_dir.join("extensions"), net, opts);
        #[cfg(target_os = "macos")]
        let engine = {
            let jsc = Arc::new(holo_ext_js::js::jsc::Jsc);
            engine.with_js(jsc.clone()).with_js_module(jsc)
        };
        #[cfg(not(target_os = "macos"))]
        let engine = {
            let qjs = Arc::new(holo_ext_js::js::quickjs::QuickJsEngine);
            engine.with_js(qjs.clone()).with_js_module(qjs)
        };
        let video: Arc<dyn Client> = Arc::new(JarClient {
            agent: holo_js_host::video_agent(),
            jar: jar.clone(),
        });

        let cfg = HostConfig {
            paths: HostPaths {
                downloads: data_dir.join("downloads"),
                pages: data_dir.join("pages"),
                covers: data_dir.join("covers"),
                persistent_covers: Some(data_dir.join("covers-library")),
            },
            pools: PoolSizes { lists: 4, search: 4, images: 4, downloads: 2 },
            cover_px: 320,
            install_err_msg: "This extension has no JS version",
            toast_empty_settings: false,
            setting_err_prefix: "Setting error: ",
            keep_stream_parts: false,
        };
        holo_js_host::remove_half_downloads(&cfg.paths.downloads, false);

        let host = HostCore::new(engine, jar, Some(route), video, cfg, Arc::new(|_| {}));
        host.shared.set_lan_cache_context(data_dir.clone(), config.device_name.clone());

        let svc = Arc::new(Self {
            data_dir,
            db: Mutex::new(db),
            host,
            embedded_sync,
            config: Mutex::new(config),
            sync_worker_state: Mutex::new(WorkerStateRef::default()),
            runtime: Mutex::new(RuntimeState::default()),
            logs: Mutex::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)),
            update_lock: Mutex::new(()),
            sync_lock: Mutex::new(()),
            shutdown: AtomicBool::new(false),
            shutdown_mu: Mutex::new(false),
            shutdown_cv: Condvar::new(),
            bound_addrs: Mutex::new(Vec::new()),
        });

        svc.apply_runtime_config();
        svc.log_info("holo-server initialized");
        Ok(svc)
    }

    pub fn register_listener(&self, addr: SocketAddr) {
        self.bound_addrs.lock().unwrap_or_else(|e| e.into_inner()).push(addr);
    }

    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.embedded_sync.notify_shutdown();
        {
            let mut stopped = self.shutdown_mu.lock().unwrap_or_else(|e| e.into_inner());
            *stopped = true;
            self.shutdown_cv.notify_all();
        }
        // Release LAN cache sockets cleanly.
        self.host.shared.configure_lan_cache(
            false,
            false,
            String::new(),
            false,
            None,
            false,
            String::new(),
            String::new(),
            false,
            String::new(),
            false,
            false,
        );
        // Wake blocking accept() loops immediately with a brief loopback connect.
        let addrs: Vec<SocketAddr> = self.bound_addrs.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect();
        for addr in addrs {
            let wake_ip = if addr.ip().is_unspecified() {
                if addr.is_ipv6() {
                    IpAddr::V6(Ipv6Addr::LOCALHOST)
                } else {
                    IpAddr::V4(Ipv4Addr::LOCALHOST)
                }
            } else {
                addr.ip()
            };
            let wake_addr = SocketAddr::new(wake_ip, addr.port());
            let _ = TcpStream::connect_timeout(&wake_addr, Duration::from_millis(200));
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.shutdown.load(Ordering::Relaxed)
    }

    pub fn log_info(&self, msg: impl Into<String>) {
        self.push_log("info", msg.into());
    }

    pub fn log_warn(&self, msg: impl Into<String>) {
        self.push_log("warn", msg.into());
    }

    fn push_log(&self, level: &str, message: String) {
        if level == "warn" {
            log::warn!("{message}");
        } else {
            log::info!("{message}");
        }
        let mut logs = self.logs.lock().unwrap_or_else(|e| e.into_inner());
        if logs.len() >= MAX_LOG_ENTRIES {
            logs.pop_front();
        }
        logs.push_back(LogEntry { ts_ms: now_ms(), level: level.to_string(), message });
    }

    pub fn apply_runtime_config(&self) {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        set_cache_policy_from_settings(cfg.cache_pool_mb, cfg.cache_ttl_days);
        self.embedded_sync.set_policy(EmbeddedSyncPolicy {
            enabled: cfg.embedded_sync_enabled,
            allow_new_vaults: cfg.embedded_sync_allow_new_vaults,
            max_vaults: cfg.embedded_sync_max_vaults,
        });
        let e2ee_backend = match cfg.cache_backend.trim().to_ascii_lowercase().as_str() {
            "disk" | "local" => {
                let root = if cfg.e2ee_cache_dir.trim().is_empty() {
                    self.data_dir.join("e2ee_cache")
                } else {
                    PathBuf::from(cfg.e2ee_cache_dir.trim())
                };
                let media_cap = cfg.e2ee_cache_cap_mb.saturating_mul(1024 * 1024);
                let hls_cap = cfg.hls_cache_cap_mb.saturating_mul(1024 * 1024);
                match (
                    PoolDir::open(root.join("media"), media_cap),
                    PoolDir::open(root.join("hls"), hls_cap),
                ) {
                    (Ok(m), Ok(h)) => E2eeBackend::Disk {
                        media: Arc::new(m),
                        hls: Arc::new(h),
                        hls_enabled: cfg.hls_cache_enabled,
                    },
                    (Err(e), _) | (_, Err(e)) => {
                        self.log_warn(format!("E2EE local disk cache unavailable: {e}"));
                        E2eeBackend::None
                    }
                }
            }
            "s3" | "r2" => {
                let ak = holo_sync_client::read_secret(&s3_access_key_path(&self.data_dir)).unwrap_or_default();
                let sk = holo_sync_client::read_secret(&s3_secret_key_path(&self.data_dir)).unwrap_or_default();
                match S3Cfg::new(&cfg.s3_endpoint, &cfg.s3_bucket, &cfg.s3_region, &ak, &sk) {
                    Ok(s3) => E2eeBackend::S3 {
                        cfg: Arc::new(s3),
                        hls_enabled: cfg.hls_cache_enabled,
                    },
                    Err(e) => {
                        self.log_warn(format!("E2EE S3/R2 cache config incomplete: {e}"));
                        E2eeBackend::None
                    }
                }
            }
            _ => E2eeBackend::None,
        };
        self.embedded_sync.cache.set_backend(e2ee_backend);
        self.host.shared.set_lan_cache_context(self.data_dir.clone(), cfg.device_name.clone());
        self.host.shared.set_lan_allow_private(cfg.include_private);
        // Server acts as a LAN cache provider (share = cfg.lan_cache_share, reuse = false)
        // and optionally populates/reuses the user's external holo-sync S3/R2 cloud cache.
        self.host.shared.configure_lan_cache(
            cfg.lan_cache_share,
            false,
            String::new(),
            false,
            None,
            cfg.cloud_cache_enabled && !cfg.external_sync_url.trim().is_empty(),
            cfg.external_sync_url.clone(),
            String::new(),
            false,
            "none".to_string(),
            false,
            false,
        );
        if let Ok(db) = self.db.lock() {
            let _ = db.set_local_device_name(&cfg.device_name);
            let mut s = db.load_settings();
            s.sync_url = cfg.external_sync_url.clone();
            s.sync_include_private = cfg.include_private;
            s.cache_pool_mb = cfg.cache_pool_mb;
            s.cache_ttl_days = cfg.cache_ttl_days;
            s.lan_cache_share = cfg.lan_cache_share;
            s.lan_cache_use = false;
            s.cloud_cache_enabled = cfg.cloud_cache_enabled;
            let _ = db.save_settings(&s);
        }
        let dirs = self.host.shared.managed_cache_dirs();
        let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
        let _ = trim_pool(&refs, manga_core::disk_cache::cache_policy());
    }

    pub fn update_config(&self, patch: ConfigPatch) -> Result<ServerConfig, String> {
        if let Some(p) = patch.sync_passphrase {
            let trimmed = p.trim();
            if !trimmed.is_empty() && trimmed.chars().count() < 12 {
                return Err("Sync passphrase must be at least 12 characters".into());
            }
            let prev = holo_sync_client::read_secret(&passphrase_path(&self.data_dir)).unwrap_or_default();
            save_secret(&passphrase_path(&self.data_dir), trimmed).map_err(|e| e.to_string())?;
            if prev != trimmed {
                let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
                db.reset_sync_cursor();
            }
            self.log_info(if trimmed.is_empty() {
                "Cleared sync passphrase"
            } else {
                "Updated sync passphrase"
            });
        }
        if let Some(k) = patch.external_sync_access_key {
            save_secret(&access_key_path(&self.data_dir), k.trim()).map_err(|e| e.to_string())?;
        }
        if let Some(k) = patch.lan_cache_key {
            let trimmed = k.trim();
            if !trimmed.is_empty() && trimmed.chars().count() < holo_sync_client::MIN_LAN_CACHE_KEY_LEN {
                return Err(format!(
                    "LAN cache key must be at least {} characters",
                    holo_sync_client::MIN_LAN_CACHE_KEY_LEN
                ));
            }
            save_secret(&lan_cache_key_path(&self.data_dir), trimmed).map_err(|e| e.to_string())?;
        }
        if let Some(k) = patch.embedded_sync_access_key {
            save_secret(&embedded_sync_access_key_path(&self.data_dir), k.trim())
                .map_err(|e| e.to_string())?;
        }
        if let Some(k) = patch.admin_key {
            save_secret(&admin_key_path(&self.data_dir), k.trim()).map_err(|e| e.to_string())?;
        }
        if let Some(k) = patch.s3_access_key {
            save_secret(&s3_access_key_path(&self.data_dir), k.trim()).map_err(|e| e.to_string())?;
        }
        if let Some(k) = patch.s3_secret_key {
            save_secret(&s3_secret_key_path(&self.data_dir), k.trim()).map_err(|e| e.to_string())?;
        }

        let updated = {
            let mut cur = self.config.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(mut next) = patch.config {
                // Keep bind addresses from being blanked accidentally.
                if next.http_bind.trim().is_empty() {
                    next.http_bind = cur.http_bind.clone();
                }
                if next.device_name.trim().is_empty() {
                    next.device_name = cur.device_name.clone();
                }
                if next.anime_quality.trim().is_empty() {
                    next.anime_quality = "1080p".into();
                }
                *cur = next;
            }
            cur.save(&self.data_dir)?;
            cur.clone()
        };

        self.apply_runtime_config();
        self.log_info("Saved server configuration");
        Ok(updated)
    }

    pub fn status(&self) -> ServerStatus {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (manga_count, anime_count, private_manga_count, private_anime_count, downloaded_chapters) = {
            let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
            let dl_count: i64 = db
                .conn()
                .query_row(
                    "SELECT COUNT(*) FROM chapters WHERE COALESCE(downloaded_path, '') != ''",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            (
                db.count_library(0),
                db.count_library(1),
                db.count_private_library(0),
                db.count_private_library(1),
                dl_count.max(0) as usize,
            )
        };
        let installed_extensions = self.host.shared.engine.installed().len();
        let managed = self.host.shared.managed_cache_dirs();
        let refs: Vec<&Path> = managed.iter().map(PathBuf::as_path).collect();
        let (cache_pool_bytes, cache_pool_files) = pool_stats(&refs);
        let downloads_bytes = dir_size_bytes(&self.host.shared.cfg.paths.downloads);
        let persistent_covers_bytes = self
            .host
            .shared
            .cfg
            .paths
            .persistent_covers
            .as_deref()
            .map(dir_size_bytes)
            .unwrap_or(0);

        let secrets = SecretsFlags {
            sync_passphrase_set: secret_exists(&passphrase_path(&self.data_dir)),
            external_sync_access_key_set: secret_exists(&access_key_path(&self.data_dir)),
            lan_cache_key_set: active_lan_cache_passphrase(&self.data_dir).is_some(),
            embedded_sync_access_key_set: secret_exists(&embedded_sync_access_key_path(&self.data_dir)),
            admin_key_set: secret_exists(&admin_key_path(&self.data_dir)),
            s3_keys_set: secret_exists(&s3_access_key_path(&self.data_dir))
                && secret_exists(&s3_secret_key_path(&self.data_dir)),
        };

        let lan_cache = LanCacheStatusWire::from(self.host.shared.lan_cache.status());
        let cloud_cache = CloudCacheStatusWire::from(self.host.shared.cloud_cache.status());
        let e2ee_cache_caps = self.embedded_sync.cache.caps();
        let (e2ee_media_used_bytes, e2ee_hls_used_bytes) = self.embedded_sync.cache.disk_usage();
        let embedded_sync = self.embedded_sync.stats();
        let lan_ips = holo_sync_client::local_lan_ipv4s();
        let sync_port = if !cfg.extra_sync_bind.trim().is_empty() {
            cfg.extra_sync_bind.rsplit_once(':').map(|(_, p)| p).unwrap_or("8787")
        } else {
            cfg.http_bind.rsplit_once(':').map(|(_, p)| p).unwrap_or("48222")
        };
        let lan_url = format!(
            "http://{}:{sync_port}",
            lan_ips.first().map(String::as_str).unwrap_or("127.0.0.1")
        );
        let primary_url = if !cfg.public_sync_url.trim().is_empty() {
            cfg.public_sync_url.trim().trim_end_matches('/').to_string()
        } else {
            lan_url.clone()
        };
        let emb_key = holo_sync_client::read_secret(&embedded_sync_access_key_path(&self.data_dir));
        let setup_uri = holo_sync_client::SetupQrPayload {
            url: primary_url.clone(),
            lan_url: if primary_url != lan_url { lan_url.clone() } else { String::new() },
            access_key: emb_key,
        }
        .encode()
        .unwrap_or_default();
        let setup_qr_svg = if setup_uri.is_empty() {
            String::new()
        } else {
            holo_sync_client::render_qr_svg(&setup_uri).unwrap_or_default()
        };
        let setup_checklist = vec![
            SetupChecklistItem {
                id: "passphrase",
                label: "Sync passphrase",
                ok: secrets.sync_passphrase_set,
                detail: if secrets.sync_passphrase_set {
                    "Configured (E2EE active)".into()
                } else {
                    "Set >= 12 chars below to unlock sync & LAN sharing".into()
                },
            },
            SetupChecklistItem {
                id: "vault",
                label: "Embedded sync vault",
                ok: embedded_sync.enabled && embedded_sync.vaults > 0,
                detail: if !embedded_sync.enabled {
                    "Disabled".into()
                } else if embedded_sync.vaults > 0 {
                    format!("{} vault(s) · {} snap · {} deltas", embedded_sync.vaults, embedded_sync.snapshots, embedded_sync.deltas)
                } else {
                    "Waiting for first device sync".into()
                },
            },
            SetupChecklistItem {
                id: "cache",
                label: "E2EE media cache",
                ok: e2ee_cache_caps.enabled,
                detail: match e2ee_cache_caps.backend.as_str() {
                    "disk" => format!(
                        "NAS Local Disk ({} GB manga{})",
                        e2ee_cache_caps.cap_mb / 1024,
                        if e2ee_cache_caps.hls_enabled {
                            format!(" + {} GB HLS", e2ee_cache_caps.hls_cap_mb / 1024)
                        } else {
                            String::new()
                        }
                    ),
                    "r2" => format!(
                        "Cloudflare R2{}",
                        if e2ee_cache_caps.hls_enabled { " + HLS" } else { "" }
                    ),
                    "s3" => format!(
                        "S3 bucket{}",
                        if e2ee_cache_caps.hls_enabled { " + HLS" } else { "" }
                    ),
                    _ => "Off (sync only — select Disk or S3/R2 below)".into(),
                },
            },
            SetupChecklistItem {
                id: "remote",
                label: "Remote access",
                ok: !cfg.public_sync_url.trim().is_empty() && !cfg.extra_sync_bind.trim().is_empty(),
                detail: if !cfg.public_sync_url.trim().is_empty() && !cfg.extra_sync_bind.trim().is_empty() {
                    format!("{} -> sync port {}", cfg.public_sync_url.trim(), cfg.extra_sync_bind.trim())
                } else {
                    format!("LAN only ({lan_url}) — set Remote Sync URL + :8787 for away access")
                },
            },
        ];
        let runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let backups = self.list_backups();
        let logs: Vec<LogEntry> = self
            .logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .rev()
            .cloned()
            .collect();

        ServerStatus {
            version: env!("CARGO_PKG_VERSION").to_string(),
            device_name: cfg.device_name.clone(),
            lan_ips,
            http_bind: cfg.http_bind.clone(),
            extra_sync_bind: cfg.extra_sync_bind.clone(),
            setup_uri,
            setup_qr_svg,
            setup_checklist,
            config: cfg.clone(),
            secrets,
            library: LibraryStats {
                manga_count,
                anime_count,
                private_manga_count,
                private_anime_count,
                installed_extensions,
                downloaded_chapters,
            },
            storage: StorageStats {
                downloads_bytes,
                downloads_cap_bytes: cfg.download_cap_mb.saturating_mul(1024 * 1024),
                cache_pool_bytes,
                cache_pool_files,
                cache_pool_cap_bytes: (cfg.cache_pool_mb as u64).saturating_mul(1024 * 1024),
                persistent_covers_bytes,
            },
            lan_cache,
            cloud_cache,
            e2ee_cache_caps,
            e2ee_media_used_bytes,
            e2ee_hls_used_bytes,
            embedded_sync,
            runtime,
            backups,
            logs,
        }
    }

    pub fn test_e2ee_cache(&self) -> Result<String, String> {
        let now_secs = (now_ms() / 1000).max(0) as u64;
        self.embedded_sync.cache.test_probe(now_secs)
    }

    /// Resolves a pre-downloaded anime episode directory on `holo-server` for authenticated
    /// `/v1/episodes/stream` playback (strictly hides Private Vault unless `include_private` is on).
    pub fn resolve_downloaded_episode(&self, source_id: i64, chapter_url: &str) -> Option<PathBuf> {
        let include_private = self.config.lock().unwrap_or_else(|e| e.into_inner()).include_private;
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let sql = if include_private {
            "SELECT c.downloaded_path FROM chapters c JOIN manga m ON m.id = c.manga_id \
             WHERE m.source_id = ?1 AND c.url = ?2 AND COALESCE(c.downloaded_path, '') != '' LIMIT 1"
        } else {
            "SELECT c.downloaded_path FROM chapters c JOIN manga m ON m.id = c.manga_id \
             WHERE m.source_id = ?1 AND c.url = ?2 AND COALESCE(m.is_private, 0) = 0 AND COALESCE(c.downloaded_path, '') != '' LIMIT 1"
        };
        let path_str: String = db.conn().query_row(sql, rusqlite::params![source_id, chapter_url], |r| r.get(0)).ok()?;
        let p = PathBuf::from(path_str);
        p.exists().then_some(p)
    }

    pub fn list_backups(&self) -> Vec<BackupFileInfo> {
        let dir = self.data_dir.join("backups");
        let Ok(rd) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            let Some(name) = p.file_name().and_then(|s| s.to_str()).map(String::from) else {
                continue;
            };
            if !name.ends_with(".tachibk") {
                continue;
            }
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                let modified_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                out.push(BackupFileInfo { name, size_bytes: meta.len(), modified_ms });
            }
        }
        out.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms));
        out
    }

    /// Exports a `.tachibk` backup byte buffer. Refuses private backups unless `include_private` is enabled.
    pub fn export_backup_bytes(&self, private_only: bool) -> Result<(Vec<u8>, BackupStats), String> {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if private_only && !cfg.include_private {
            return Err("Private vault is excluded on this server (enable 'Include Private Vault' to export it)".into());
        }
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        create_tachibk_bytes_with(&db, private_only, &[], false)
    }

    /// Creates a timestamped `.tachibk` backup in `<data>/backups/` and prunes old snapshots.
    pub fn write_scheduled_backup(&self) -> Result<(PathBuf, BackupStats), String> {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (bytes, stats) = self.export_backup_bytes(false)?;
        let dir = self.data_dir.join("backups");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let name = format!("holo-server-{}.tachibk", now_ms() / 1000);
        let path = dir.join(&name);
        fs::write(&path, bytes).map_err(|e| format!("write backup: {e}"))?;

        let keep = cfg.auto_backup_keep.max(1);
        let backups = self.list_backups();
        for old in backups.into_iter().skip(keep) {
            let _ = fs::remove_file(dir.join(old.name));
        }
        self.runtime.lock().unwrap_or_else(|e| e.into_inner()).last_backup_ms = now_ms();
        self.log_info(format!(
            "Created backup {} ({} titles, {} chapters)",
            name,
            stats.manga_count + stats.anime_count,
            stats.chapter_count
        ));
        Ok((path, stats))
    }

    /// Restores a `.tachibk` backup into `holo-server`, installs missing JS extensions, prefetches
    /// covers, and pushes a sync snapshot if sync is configured.
    pub fn restore_backup_bytes(&self, raw: &[u8]) -> Result<BackupStats, String> {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let is_private = backup_bytes_is_private(raw);
        if is_private && !cfg.include_private {
            return Err("This is a Private Vault backup; enable 'Include Private Vault' in server settings first".into());
        }
        let stats = {
            let mut db = self.db.lock().unwrap_or_else(|e| e.into_inner());
            restore_tachibk_bytes_to(&mut db, raw, is_private)?
        };
        self.log_info(format!(
            "Restored backup: {} titles, {} chapters, {} repos (private={})",
            stats.manga_count + stats.anime_count,
            stats.chapter_count,
            stats.repo_count,
            is_private
        ));

        // Best-effort install missing JS extensions for restored titles and prefetch their covers.
        let installed = self.ensure_missing_extensions();
        if installed > 0 {
            self.log_info(format!("Auto-installed {installed} JS extension(s) for restored library"));
        }
        let covers = self.prefetch_library_covers(cfg.include_private);
        if covers > 0 {
            self.log_info(format!("Prefetched {covers} library cover(s) onto LAN cache"));
        }
        if secret_exists(&passphrase_path(&self.data_dir)) {
            let _ = self.sync_now(true);
        }
        Ok(stats)
    }

    /// Imports Cloudflare / site cookies into `holo-server`'s extension cookie jar.
    pub fn import_cookies(&self, url: &str, raw_cookie_header: &str, user_agent: &str) -> Result<usize, String> {
        let Some(host) = host_of(url) else {
            return Err("Invalid site URL".into());
        };
        let domain = format!(".{host}");
        let mut cookies = Vec::new();
        for pair in raw_cookie_header.split(';') {
            let trimmed = pair.trim();
            let Some((name, value)) = trimmed.split_once('=') else { continue };
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            cookies.push(Cookie {
                domain: domain.clone(),
                path: "/".into(),
                name: name.to_string(),
                value: value.trim().to_string(),
                secure: url.starts_with("https://"),
                expires_ms: 0,
            });
        }
        let count = cookies.len();
        if count == 0 && user_agent.trim().is_empty() {
            return Err("Provide at least a Cookie header or User-Agent".into());
        }
        self.host.shared.jar.replace_for_site(url, user_agent.trim(), cookies);
        self.log_info(format!("Imported {count} cookie(s) for {host}"));
        Ok(count)
    }

    /// Runs a full E2EE sync cycle against either `external_sync_url` or the embedded `holo-sync` vault.
    pub fn sync_now(&self, force_snapshot: bool) -> Result<String, String> {
        let _guard = self.sync_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !secret_exists(&passphrase_path(&self.data_dir)) {
            return Err("Sync passphrase is not set".into());
        }
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let use_external = !cfg.external_sync_url.trim().is_empty();
        if !use_external && !cfg.embedded_sync_enabled {
            return Err("Configure an external holo-sync URL or enable the embedded sync server".into());
        }

        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.syncing = true;
            rt.current_task = "Syncing library".into();
        }

        let installed_pkgs: Vec<String> = self
            .host
            .shared
            .engine
            .installed()
            .into_iter()
            .map(|d| d.pkg)
            .collect();

        let mut next_force_snapshot = force_snapshot;
        let mut seed_tried = false;
        let mut total_deltas = 0usize;
        let mut total_touched = 0usize;
        let mut total_repos = 0usize;
        let mut final_head_seq = 0i64;
        let mut res: Result<String, String> = Err("No sync response received".into());

        for _pass in 0..8 {
            let (sync_cfg, since, outbox, snapshot) = {
                let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
                let base_cfg = holo_sync_client::SyncConfig {
                    url: if use_external {
                        cfg.external_sync_url.trim().trim_end_matches('/').to_string()
                    } else {
                        "http://127.0.0.1/embedded".to_string()
                    },
                    lan_url: String::new(),
                    device_id: db.sync_device_id(),
                    include_private: cfg.include_private,
                };
                db.prepare_sync_push(base_cfg, cfg.include_private, || installed_pkgs.clone(), next_force_snapshot)
            };

            let mut ws = self.sync_worker_state.lock().unwrap_or_else(|e| e.into_inner());
            let out_event: RefCell<Option<SyncEvent>> = RefCell::new(None);
            let job = SyncJob::Sync {
                config: sync_cfg,
                since,
                outbox,
                snapshot,
                manual: true,
            };
            if use_external {
                let http = UreqTransport::new();
                handle_job(&self.data_dir, &mut ws, job, &http, &|ev| *out_event.borrow_mut() = Some(ev));
            } else {
                let local = self.embedded_sync.local_transport();
                handle_job(&self.data_dir, &mut ws, job, &local, &|ev| *out_event.borrow_mut() = Some(ev));
            }
            drop(ws);

            match out_event.into_inner() {
                Some(SyncEvent::Synced {
                    ok: true,
                    head_seq,
                    acked_outbox_ids,
                    uploaded_snapshot,
                    snapshot,
                    deltas,
                    ..
                }) => {
                    let (had_local_before, has_data, prev_head) = {
                        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
                        (db.has_sync_data(), db.has_sync_data(), db.sync_head_seq())
                    };
                    if !uploaded_snapshot && head_seq == 0 && snapshot.is_none() && !seed_tried && has_data {
                        seed_tried = true;
                        next_force_snapshot = true;
                        continue;
                    }
                    let push_merged_after = !uploaded_snapshot && snapshot.is_some() && prev_head == 0 && had_local_before;
                    let snap_ref = if uploaded_snapshot { None } else { snapshot.as_ref().map(|(_, s)| s) };
                    let (apply, more_outbox, needs_snap) = {
                        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
                        if push_merged_after {
                            db.set_sync_needs_snapshot(true);
                        }
                        let r = db
                            .apply_sync_result(
                                snap_ref,
                                &deltas,
                                cfg.include_private,
                                &acked_outbox_ids,
                                head_seq,
                                uploaded_snapshot,
                            )
                            .map_err(|e| format!("apply sync: {e}"));
                        let more = !acked_outbox_ids.is_empty() && db.sync_pending_count() > 0;
                        let ns = !uploaded_snapshot
                            && (push_merged_after
                                || db.sync_needs_snapshot()
                                || db.sync_dirty_ops() >= 25);
                        (r, more, ns)
                    };
                    match apply {
                        Ok(report) => {
                            final_head_seq = head_seq;
                            total_deltas += deltas.len();
                            total_touched += report.titles_touched;
                            total_repos += report.repos_added;
                            if more_outbox {
                                next_force_snapshot = false;
                                continue;
                            }
                            if needs_snap && !seed_tried {
                                seed_tried = true;
                                next_force_snapshot = true;
                                continue;
                            }
                            let summary = format!(
                                "Synced (seq {}, {} delta(s), {} title(s) touched)",
                                final_head_seq, total_deltas, total_touched
                            );
                            {
                                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                                rt.syncing = false;
                                rt.current_task.clear();
                                rt.last_sync_ms = now_ms();
                                rt.last_sync_error.clear();
                            }
                            self.log_info(summary.clone());
                            if total_touched > 0 || total_repos > 0 {
                                let _ = self.ensure_missing_extensions();
                                let _ = self.prefetch_library_covers(cfg.include_private);
                            }
                            if cfg.delete_read_downloads {
                                let _ = self.enforce_download_cap();
                            }
                            res = Ok(summary);
                            break;
                        }
                        Err(e) => {
                            res = Err(e);
                            break;
                        }
                    }
                }
                Some(SyncEvent::Synced { ok: false, error, .. }) => {
                    res = Err(error.unwrap_or_else(|| "Sync failed".into()));
                    break;
                }
                _ => {
                    res = Err("No sync response received".into());
                    break;
                }
            }
        }

        if let Err(ref e) = res {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.syncing = false;
            rt.current_task.clear();
            rt.last_sync_error = e.clone();
            self.log_warn(format!("Sync failed: {e}"));
        }
        res
    }

    /// Scans library titles for missing JS extensions and installs matching ones from configured
    /// (and official) extension repos.
    pub fn ensure_missing_extensions(&self) -> usize {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let needed: HashSet<i64> = {
            let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
            db.list_library_source_ids(cfg.include_private).into_iter().collect()
        };
        if needed.is_empty() {
            return 0;
        }
        let installed_ids: HashSet<i64> = self
            .host
            .shared
            .engine
            .installed()
            .into_iter()
            .flat_map(|d| d.sources.into_iter().map(|s| s.id))
            .collect();
        let missing: HashSet<i64> = needed.difference(&installed_ids).copied().collect();
        if missing.is_empty() {
            return 0;
        }

        let mut repo_urls: Vec<String> = {
            let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
            db.list_repos().unwrap_or_default().into_iter().map(|r| r.url).collect()
        };
        if !repo_urls.iter().any(|u| u.contains("holo-ext-convert-js")) {
            repo_urls.push(OFFICIAL_LIST.to_string());
            if cfg.include_private {
                repo_urls.push(OFFICIAL_ADULT_LIST.to_string());
            }
        }

        let mut installed_count = 0usize;
        let mut remaining = missing;
        for repo_url in repo_urls {
            if remaining.is_empty() {
                break;
            }
            let trimmed = repo_url.trim().trim_end_matches('/');
            let json_url = if trimmed.ends_with(".json") {
                trimmed.to_string()
            } else {
                format!("{trimmed}/index.json")
            };
            let Ok(Some(entries)) = index::fetch(&json_url) else {
                continue;
            };
            let base = index::base_of(&json_url);
            for entry in entries {
                if !self.host.shared.engine.supports_build(&entry.build) {
                    continue;
                }
                let matches_any = entry.sources.iter().any(|s| remaining.contains(&s.id));
                if !matches_any {
                    continue;
                }
                let module_url = if entry.module.starts_with("http://") || entry.module.starts_with("https://") {
                    entry.module.clone()
                } else {
                    format!("{base}{}", entry.module.trim_start_matches('/'))
                };
                match self.host.shared.engine.install(&module_url, &entry.pkg) {
                    Ok(_) => {
                        installed_count += 1;
                        for s in &entry.sources {
                            remaining.remove(&s.id);
                        }
                        self.log_info(format!("Installed JS extension {}", entry.pkg));
                    }
                    Err(e) => {
                        self.log_warn(format!("Could not install {}: {e}", entry.pkg));
                    }
                }
            }
        }
        installed_count
    }

    pub fn prefetch_library_covers(&self, include_private: bool) -> usize {
        let items = self.collect_library_titles(include_private);
        let mut fetched = 0usize;
        for m in items {
            if self.is_stopped() {
                break;
            }
            if m.thumbnail_url.is_empty() || !m.thumbnail_url.starts_with("http") {
                continue;
            }
            let key = m.cover_key();
            if let Some(dir) = self.host.shared.cfg.paths.persistent_covers.as_deref() {
                let f = dir.join(manga_core::disk_cache::cover_url_name(&m.thumbnail_url));
                let kf = dir.join(manga_core::disk_cache::cover_key_name(&key));
                if (f.is_file() && f.metadata().map(|x| x.len()).unwrap_or(0) > 64)
                    || (kf.is_file() && kf.metadata().map(|x| x.len()).unwrap_or(0) > 64)
                {
                    continue;
                }
            }
            let msg = self.host.shared.cover_opt(m.source_id, key, &m.thumbnail_url, false);
            if matches!(msg, holo_js_host::HostMsg::Cover { w, h, .. } if w > 0 && h > 0) {
                fetched += 1;
            }
        }
        fetched
    }

    fn collect_library_titles(&self, include_private: bool) -> Vec<MangaItem> {
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = Vec::new();
        for kind in [0, 1, 2] {
            items.extend(db.list_library(None, "", kind).unwrap_or_default());
        }
        if include_private {
            for kind in [0, 1, 2] {
                items.extend(db.list_private_library("", kind).unwrap_or_default());
            }
        }
        items
    }

    /// Runs a complete library update cycle: checks sources for new chapters/episodes, downloads
    /// new unread manga chapters and anime episodes (respecting storage cap), and syncs changes back.
    pub fn update_now(&self) -> UpdateSummary {
        let _guard = self.update_lock.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut summary = UpdateSummary::default();

        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.updating = true;
            rt.current_task = "Starting library update".into();
        }
        self.log_info("Starting scheduled library update");

        // Sync first so read-status from phones/desktops is up to date before deciding what to download/delete.
        if secret_exists(&passphrase_path(&self.data_dir)) {
            let _ = self.sync_now(false);
        }
        let _ = self.ensure_missing_extensions();

        let installed_sources: HashSet<i64> = self
            .host
            .shared
            .engine
            .installed()
            .into_iter()
            .flat_map(|d| d.sources.into_iter().map(|s| s.id))
            .collect();

        let titles = self.collect_library_titles(cfg.include_private);
        let mut downloads_this_run = 0usize;

        for (idx, m) in titles.iter().enumerate() {
            if self.is_stopped() {
                break;
            }
            {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.current_task = format!("Checking ({}/{}) {}", idx + 1, titles.len(), m.title);
            }

            // Ensure persistent library cover is cached for LAN peers.
            if m.thumbnail_url.starts_with("http") {
                let key = m.cover_key();
                let have_cover = self.host.shared.cfg.paths.persistent_covers.as_deref().is_some_and(|dir| {
                    dir.join(manga_core::disk_cache::cover_url_name(&m.thumbnail_url)).is_file()
                        || dir.join(manga_core::disk_cache::cover_key_name(&key)).is_file()
                });
                if !have_cover {
                    let msg = self.host.shared.cover_opt(m.source_id, key, &m.thumbnail_url, false);
                    if matches!(msg, holo_js_host::HostMsg::Cover { w, h, .. } if w > 0 && h > 0) {
                        summary.covers_prefetched += 1;
                    }
                }
            }

            if !installed_sources.contains(&m.source_id) {
                summary.titles_skipped_missing_ext += 1;
                continue;
            }

            let existing_urls: HashSet<String> = {
                let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
                db.list_chapters(m.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|c| c.url)
                    .collect()
            };
            let had_baseline = !existing_urls.is_empty();

            let fetched_raw = match self.host.shared.engine.chapters(m.source_id, &m.url) {
                Ok(chs) => chs,
                Err(e) => {
                    summary.errors += 1;
                    self.log_warn(format!("Update failed for '{}': {e}", m.title));
                    continue;
                }
            };
            summary.titles_checked += 1;

            let converted: Vec<ChapterItem> = fetched_raw.iter().map(convert::chapter_item).collect();
            let now = now_ms();
            let new_count = {
                let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
                db.refresh_chapters(m.id, &converted, now).unwrap_or(0)
            };
            if new_count == 0 {
                continue;
            }
            summary.new_chapters_found += new_count;
            self.log_info(format!("Found {new_count} new release(s) for '{}'", m.title));

            let want_dl = match m.kind {
                1 => cfg.auto_download_anime,
                2 => cfg.auto_download_novel,
                _ => cfg.auto_download_manga,
            };
            if !want_dl || downloads_this_run >= cfg.max_downloads_per_update {
                continue;
            }

            let refreshed: Vec<ChapterItem> = {
                let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
                db.list_chapters(m.id).unwrap_or_default()
            };

            // Pick newly discovered unread chapters/episodes. If a title had NO baseline chapter list
            // before this check (e.g. brand-new addition), only auto-download the single newest unread
            // release so we don't flood disk or sources with hundreds of back-catalog chapters.
            let mut to_download: Vec<ChapterItem> = refreshed
                .into_iter()
                .filter(|c| !c.read && c.downloaded_path.is_empty() && !existing_urls.contains(&c.url))
                .collect();
            if !had_baseline && to_download.len() > 1 {
                to_download.truncate(1);
            }

            for ch in to_download {
                if self.is_stopped() || downloads_this_run >= cfg.max_downloads_per_update {
                    break;
                }
                {
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.current_task = format!("Downloading {} — {}", m.title, ch.name);
                }
                let dl_res = if m.kind == 1 {
                    self.download_anime_episode(m.source_id, m.id, ch.id, &ch.url, &cfg.anime_quality)
                } else {
                    self.host
                        .shared
                        .download_chapter(m.source_id, m.id, ch.id, &ch.url)
                };
                match dl_res {
                    Ok(dir) => {
                        let dir_str = dir.to_string_lossy().to_string();
                        if let Ok(db) = self.db.lock() {
                            let _ = db.set_chapter_downloaded(ch.id, &dir_str);
                        }
                        downloads_this_run += 1;
                        if m.kind == 1 {
                            summary.episodes_downloaded += 1;
                        } else {
                            summary.chapters_downloaded += 1;
                        }
                        self.log_info(format!("Downloaded '{}' — {} (ready on LAN)", m.title, ch.name));
                    }
                    Err(e) => {
                        summary.errors += 1;
                        self.log_warn(format!("Download failed for '{}' — {}: {e}", m.title, ch.name));
                    }
                }
            }
        }

        // Enforce download storage cap + read-download cleanup after every update pass.
        summary.bytes_freed_by_cap = self.enforce_download_cap();

        // Trim managed cover/page cache pool too.
        let dirs = self.host.shared.managed_cache_dirs();
        let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
        let _ = trim_pool(&refs, manga_core::disk_cache::cache_policy());

        // Push newly discovered chapters to sync so phones/desktops see them immediately.
        if summary.new_chapters_found > 0 && secret_exists(&passphrase_path(&self.data_dir)) {
            let _ = self.sync_now(false);
        }

        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.updating = false;
            rt.current_task.clear();
            rt.last_update_ms = now_ms();
            rt.last_update = summary.clone();
        }
        self.log_info(format!(
            "Update complete: checked {}, {} new, {} manga dl, {} anime dl, freed {}",
            summary.titles_checked,
            summary.new_chapters_found,
            summary.chapters_downloaded,
            summary.episodes_downloaded,
            format_bytes(summary.bytes_freed_by_cap)
        ));
        summary
    }

    fn download_anime_episode(
        &self,
        source_id: i64,
        manga_id: i64,
        chapter_id: i64,
        episode_url: &str,
        quality: &str,
    ) -> Result<PathBuf, String> {
        let s = self.host.shared.clone();
        let q = quality.to_string();
        let res = s.download_episode_with_hls(
            source_id,
            manga_id,
            chapter_id,
            episode_url,
            &q,
            |chosen, part, done, progress, cancelled| {
                let video_name = episodes::download_hls(s.video.as_ref(), chosen, &q, part, progress, cancelled)?;
                episodes::finish(s.video.as_ref(), chosen, part, video_name)?;
                let _ = fs::remove_dir_all(done);
                fs::rename(part, done).map_err(|e| e.to_string())?;
                Ok(Some(done.to_path_buf()))
            },
        )?;
        res.ok_or_else(|| "No downloadable stream found for episode".into())
    }

    /// Enforces `delete_read_downloads` and `download_cap_mb` across all downloaded manga chapters
    /// and anime episodes. Evicts read downloads first, then oldest downloads down to 90% hysteresis.
    pub fn enforce_download_cap(&self) -> u64 {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let cap_bytes = cfg.download_cap_mb.saturating_mul(1024 * 1024);

        #[derive(Clone)]
        struct DlRow {
            chapter_id: i64,
            read: bool,
            path: PathBuf,
            size_bytes: u64,
            mtime_secs: u64,
        }

        let rows: Vec<(i64, bool, String)> = {
            let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
            let mut stmt = match db.conn().prepare(
                "SELECT id, read, downloaded_path FROM chapters WHERE COALESCE(downloaded_path, '') != ''",
            ) {
                Ok(s) => s,
                Err(_) => return 0,
            };
            stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? != 0, r.get::<_, String>(2)?)))
                .ok()
                .map(|it| it.flatten().collect())
                .unwrap_or_default()
        };

        let mut items = Vec::with_capacity(rows.len());
        let mut stale_ids = Vec::new();
        for (chapter_id, read, path_str) in rows {
            let path = PathBuf::from(&path_str);
            if !path.exists() {
                stale_ids.push(chapter_id);
                continue;
            }
            let size_bytes = dir_size_bytes(&path);
            let mtime_secs = path_mtime_secs(&path);
            items.push(DlRow { chapter_id, read, path, size_bytes, mtime_secs });
        }

        if !stale_ids.is_empty()
            && let Ok(db) = self.db.lock()
        {
            for id in stale_ids {
                let _ = db.set_chapter_downloaded(id, "");
            }
        }

        let mut freed = 0u64;
        let mut remaining = Vec::with_capacity(items.len());
        for item in items {
            if cfg.delete_read_downloads && item.read {
                let _ = fs::remove_dir_all(&item.path);
                if let Ok(db) = self.db.lock() {
                    let _ = db.set_chapter_downloaded(item.chapter_id, "");
                }
                freed = freed.saturating_add(item.size_bytes);
            } else {
                remaining.push(item);
            }
        }

        if cap_bytes > 0 {
            let mut total: u64 = remaining.iter().map(|r| r.size_bytes).sum();
            if total > cap_bytes {
                // Evict down to 90% of cap; read entries first, then oldest mtime first.
                let target = (cap_bytes / 10).saturating_mul(9);
                remaining.sort_by(|a, b| {
                    b.read
                        .cmp(&a.read)
                        .then_with(|| a.mtime_secs.cmp(&b.mtime_secs))
                        .then_with(|| a.chapter_id.cmp(&b.chapter_id))
                });
                for item in remaining {
                    if total <= target {
                        break;
                    }
                    let _ = fs::remove_dir_all(&item.path);
                    if let Ok(db) = self.db.lock() {
                        let _ = db.set_chapter_downloaded(item.chapter_id, "");
                    }
                    total = total.saturating_sub(item.size_bytes);
                    freed = freed.saturating_add(item.size_bytes);
                }
            }
        }

        if freed > 0 {
            self.log_info(format!("Download storage cap freed {}", format_bytes(freed)));
        }
        freed
    }

    /// Spawns the background scheduler for periodic sync, library updates, and `.tachibk` backups.
    pub fn spawn_scheduler(self: &Arc<Self>) {
        let svc = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("holo-server-sched".into())
            .spawn(move || {
                let mut last_sync = Instant::now();
                let mut last_update = Instant::now();
                let mut last_backup = Instant::now();

                // Brief startup sync if passphrase is already configured.
                if secret_exists(&passphrase_path(&svc.data_dir)) {
                    let _ = svc.sync_now(false);
                }

                while !svc.is_stopped() {
                    let g = svc.shutdown_mu.lock().unwrap_or_else(|e| e.into_inner());
                    if *g || svc.is_stopped() {
                        break;
                    }
                    let (g, _) = svc
                        .shutdown_cv
                        .wait_timeout(g, Duration::from_secs(60))
                        .unwrap_or_else(|e| e.into_inner());
                    let stopped = *g || svc.is_stopped();
                    drop(g);
                    if stopped {
                        break;
                    }
                    let cfg = svc.config.lock().unwrap_or_else(|e| e.into_inner()).clone();

                    if cfg.sync_interval_mins > 0
                        && secret_exists(&passphrase_path(&svc.data_dir))
                        && last_sync.elapsed() >= Duration::from_secs(u64::from(cfg.sync_interval_mins) * 60)
                    {
                        last_sync = Instant::now();
                        let _ = svc.sync_now(false);
                    }

                    if cfg.update_interval_mins > 0
                        && last_update.elapsed() >= Duration::from_secs(u64::from(cfg.update_interval_mins) * 60)
                    {
                        last_update = Instant::now();
                        let _ = svc.update_now();
                    }

                    if cfg.auto_backup_hours > 0
                        && last_backup.elapsed() >= Duration::from_secs(u64::from(cfg.auto_backup_hours) * 3600)
                    {
                        last_backup = Instant::now();
                        let _ = svc.write_scheduled_backup();
                    }
                }
            });
    }
}

pub fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    let Ok(rd) = fs::read_dir(path) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in rd.flatten() {
        sum = sum.saturating_add(dir_size_bytes(&entry.path()));
    }
    sum
}

fn path_mtime_secs(path: &Path) -> u64 {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use manga_core::backup::create_tachibk_bytes_with;

    #[test]
    fn backup_restore_private_guard_and_download_storage_cap_eviction() {
        let base = std::env::temp_dir().join(format!("holo-srv-engine-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let srv_dir = base.join("srv");
        fs::create_dir_all(&src_dir).unwrap();

        // Create both a normal backup and a private backup from a source DB.
        let src_db = MangaDb::open(&src_dir.join("manga.db")).unwrap();
        let pub_m = src_db
            .upsert_manga(&MangaItem {
                source_id: 901,
                url: "/m/pub".into(),
                title: "Public Series".into(),
                in_library: true,
                is_private: false,
                ..Default::default()
            })
            .unwrap();
        let priv_m = src_db
            .upsert_manga(&MangaItem {
                source_id: 902,
                url: "/m/secret".into(),
                title: "Secret Series".into(),
                in_library: true,
                is_private: true,
                ..Default::default()
            })
            .unwrap();
        let _ = (pub_m, priv_m);

        let (pub_bak, _) = create_tachibk_bytes_with(&src_db, false, &[], false).unwrap();
        let (priv_bak, _) = create_tachibk_bytes_with(&src_db, true, &[], false).unwrap();

        // Start holo-server with default include_private=false and lan_cache_share=false for unit test.
        let mut cfg = ServerConfig::default();
        cfg.lan_cache_share = false;
        cfg.download_cap_mb = 1; // 1 MiB cap
        cfg.delete_read_downloads = true;
        cfg.include_private = false;

        let engine = ServerEngine::start(srv_dir.clone(), cfg).unwrap();

        // Private backup must be rejected when include_private=false.
        assert!(engine.restore_backup_bytes(&priv_bak).is_err());
        // Public backup restores cleanly.
        let st = engine.restore_backup_bytes(&pub_bak).unwrap();
        assert_eq!(st.manga_count, 1);
        assert_eq!(engine.status().library.manga_count, 1);

        // Opt-in include_private=true allows private backup restore + private export.
        let mut next_cfg = engine.config.lock().unwrap().clone();
        next_cfg.include_private = true;
        engine
            .update_config(ConfigPatch { config: Some(next_cfg), ..Default::default() })
            .unwrap();
        let st_priv = engine.restore_backup_bytes(&priv_bak).unwrap();
        assert_eq!(st_priv.manga_count, 1);
        assert_eq!(engine.status().library.private_manga_count, 1);
        let (exported_priv, _) = engine.export_backup_bytes(true).unwrap();
        assert!(backup_bytes_is_private(&exported_priv));

        // Download storage cap test: create 3 fake chapter downloads (700 KiB each = 2.1 MiB > 1 MiB cap):
        // ch1 = read (must be evicted first), ch2 = unread older, ch3 = unread newer.
        let manga_id = engine.db.lock().unwrap().list_library(None, "", 0).unwrap()[0].id;
        let dl_root = engine.host.shared.cfg.paths.downloads.clone();
        let mut ch_items = Vec::new();
        for i in 1..=3 {
            ch_items.push(ChapterItem {
                url: format!("/c/{i}"),
                name: format!("Chapter {i}"),
                chapter_number: i as f32,
                ..Default::default()
            });
        }
        engine.db.lock().unwrap().refresh_chapters(manga_id, &ch_items, now_ms()).unwrap();
        let chapters = engine.db.lock().unwrap().list_chapters(manga_id).unwrap();
        assert_eq!(chapters.len(), 3);

        let payload = vec![0xABu8; 700 * 1024];
        for (idx, ch) in chapters.iter().enumerate() {
            let d = dl_root.join(format!("c{}", ch.id));
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("0000.jpg"), &payload).unwrap();
            engine.db.lock().unwrap().set_chapter_downloaded(ch.id, &d.to_string_lossy()).unwrap();
            if idx == 0 {
                engine.db.lock().unwrap().set_chapter_read(ch.id, true).unwrap();
            }
        }

        let freed = engine.enforce_download_cap();
        assert!(freed >= 1_400 * 1024, "expected read + oldest unread evicted, freed={freed}");
        let remaining_dl = engine
            .db
            .lock()
            .unwrap()
            .list_chapters(manga_id)
            .unwrap()
            .into_iter()
            .filter(|c| !c.downloaded_path.is_empty())
            .count();
        assert_eq!(remaining_dl, 1, "only 1 download (~700 KiB) fits under 1 MiB cap");

        engine.stop();
        let _ = fs::remove_dir_all(&base);
    }
}
