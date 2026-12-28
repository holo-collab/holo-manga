//! Reusable headless Holo Manga server library (used by both the standalone `holo-server`
//! binary and `holo-desktop --server-only`).

pub mod config;
pub mod e2ee_cache;
pub mod engine;
pub mod http;
pub mod sync_srv;
pub mod web;

use std::fs;
use std::path::{Path, PathBuf};

use holo_sync_client::{LAN_CACHE_TCP_PORT, local_lan_ipv4s};

use crate::config::ServerConfig;
use crate::engine::ServerEngine;

/// Path of the PID file written while `run_headless` is active.
pub fn pid_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("server.pid")
}

struct PidGuard(PathBuf);

impl Drop for PidGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Runs the headless Holo Server daemon until `POST /api/action/shutdown` stops it.
pub fn run_headless(
    data_dir: PathBuf,
    bind_override: Option<String>,
    sync_bind_override: Option<String>,
) -> Result<(), String> {
    fs::create_dir_all(&data_dir).map_err(|e| format!("create data dir: {e}"))?;
    let mut cfg = ServerConfig::load(&data_dir);
    if let Some(b) = bind_override
        && !b.trim().is_empty()
    {
        cfg.http_bind = b.trim().to_string();
    }
    if let Some(sb) = sync_bind_override {
        cfg.extra_sync_bind = sb.trim().to_string();
    }

    let engine = ServerEngine::start(data_dir.clone(), cfg.clone())?;
    let _ = cfg.save(&data_dir);
    let pid_path = pid_file_path(&data_dir);
    let _ = fs::write(&pid_path, format!("{}\n", std::process::id()));
    let _pid_guard = PidGuard(pid_path);

    engine.spawn_scheduler();
    if !cfg.extra_sync_bind.trim().is_empty()
        && let Err(e) = http::spawn_extra_sync_listener(cfg.extra_sync_bind.clone(), engine.clone())
    {
        engine.log_warn(format!("Extra sync bind failed: {e}"));
    }

    let lan_ip = local_lan_ipv4s().into_iter().next().unwrap_or_else(|| "127.0.0.1".into());
    let port = cfg.http_bind.rsplit(':').next().unwrap_or("48222");
    log::info!(
        "Holo Server v{} listening: dashboard=http://{lan_ip}:{port}/ sync_embedded={} lan_cache={lan_ip}:{LAN_CACHE_TCP_PORT} ({})",
        env!("CARGO_PKG_VERSION"),
        cfg.embedded_sync_enabled,
        cfg.lan_cache_share
    );

    http::serve_main(&cfg.http_bind, engine)
}
