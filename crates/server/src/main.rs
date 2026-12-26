//! `holo-server` — Headless self-hosted Holo Manga server.
//!
//! Combines:
//! - Built-in zero-knowledge E2EE `holo-sync` v1 relay (`/v1/health`, `/v1/sync`)
//! - `.tachibk` backup creation & restoration
//! - Scheduled headless library updater + auto-downloader (manga chapters & anime episodes) with storage cap
//! - Direct LAN Cache Peer (`UDP 48220` + `TCP 48221`) sharing downloads, covers & pages on local Wi-Fi / Tailscale
//! - Minimal LAN Web Dashboard (`http://<lan-ip>:48222`)

mod config;
mod engine;
mod http;
mod sync_srv;
mod web;

use std::path::PathBuf;
use std::process::ExitCode;

use holo_sync_client::{LAN_CACHE_TCP_PORT, local_lan_ipv4s, save_secret};

use crate::config::{
    ServerConfig, admin_key_path, default_data_dir, embedded_sync_access_key_path,
};
use crate::engine::ServerEngine;

struct SimpleLogger;

impl log::Log for SimpleLogger {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        meta.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("[{}] {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

static LOGGER: SimpleLogger = SimpleLogger;

fn print_usage() {
    println!(
        "holo-server {} — Headless Holo Manga Server (embedded holo-sync + updater + LAN cache)\n\n\
USAGE:\n  \
  holo-server [OPTIONS]                    Run daemon (Web UI + embedded holo-sync + scheduler + LAN cache)\n  \
  holo-server backup [--out FILE] [--private]  Export a .tachibk backup and exit\n  \
  holo-server restore <FILE.tachibk>       Restore a .tachibk backup and exit\n  \
  holo-server update                       Run one library update + auto-download pass and exit\n\n\
OPTIONS:\n  \
  --data <DIR>          Data directory (env: HOLO_SERVER_DATA)\n  \
  --bind <ADDR:PORT>    Web UI + embedded holo-sync bind (default 0.0.0.0:48222, env: HOLO_SERVER_BIND)\n  \
  --sync-bind <A:P>     Optional extra holo-sync-only bind (e.g. 0.0.0.0:8787, env: HOLO_SERVER_SYNC_BIND)\n  \
  -h, --help            Show help\n  \
  -V, --version         Show version",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(log::LevelFilter::Info);

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data_dir: Option<PathBuf> = None;
    let mut bind_override: Option<String> = None;
    let mut sync_bind_override: Option<String> = None;
    let mut subcmd: Option<String> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut restore_path: Option<PathBuf> = None;
    let mut flag_private = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("holo-server {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--data" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    data_dir = Some(PathBuf::from(v));
                }
            }
            "--bind" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    bind_override = Some(v.clone());
                }
            }
            "--sync-bind" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    sync_bind_override = Some(v.clone());
                }
            }
            "--out" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    out_path = Some(PathBuf::from(v));
                }
            }
            "--private" => {
                flag_private = true;
            }
            "backup" | "restore" | "update" if subcmd.is_none() => {
                subcmd = Some(args[i].clone());
            }
            other if subcmd.as_deref() == Some("restore") && restore_path.is_none() => {
                restore_path = Some(PathBuf::from(other));
            }
            unknown => {
                eprintln!("Unknown argument: {unknown}");
                print_usage();
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    let data_dir = data_dir.unwrap_or_else(default_data_dir);
    let mut cfg = ServerConfig::load(&data_dir);

    if let Ok(v) = std::env::var("HOLO_SERVER_BIND")
        && !v.trim().is_empty()
    {
        cfg.http_bind = v.trim().to_string();
    }
    if let Ok(v) = std::env::var("HOLO_SERVER_SYNC_BIND")
        && !v.trim().is_empty()
    {
        cfg.extra_sync_bind = v.trim().to_string();
    }
    if let Some(b) = bind_override {
        cfg.http_bind = b;
    }
    if let Some(sb) = sync_bind_override {
        cfg.extra_sync_bind = sb;
    }
    if let Ok(k) = std::env::var("HOLO_SERVER_ADMIN_KEY")
        && !k.trim().is_empty()
    {
        let _ = save_secret(&admin_key_path(&data_dir), k.trim());
    }
    if let Ok(k) = std::env::var("HOLO_SERVER_SYNC_ACCESS_KEY")
        && !k.trim().is_empty()
    {
        let _ = save_secret(&embedded_sync_access_key_path(&data_dir), k.trim());
    }

    // One-shot subcommands don't need LAN cache server port binding.
    if subcmd.is_some() {
        cfg.lan_cache_share = false;
    }

    let engine = match ServerEngine::start(data_dir.clone(), cfg.clone()) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Failed to start holo-server: {e}");
            return ExitCode::FAILURE;
        }
    };

    match subcmd.as_deref() {
        Some("backup") => {
            if flag_private {
                match engine.export_backup_bytes(true) {
                    Ok((bytes, stats)) => {
                        let out = out_path.unwrap_or_else(|| PathBuf::from("holo-server-private.tachibk"));
                        if let Err(e) = std::fs::write(&out, bytes) {
                            eprintln!("Write failed: {e}");
                            return ExitCode::FAILURE;
                        }
                        println!("Wrote {} ({} titles, {} chapters)", out.display(), stats.manga_count + stats.anime_count, stats.chapter_count);
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("Backup failed: {e}");
                        ExitCode::FAILURE
                    }
                }
            } else if let Some(out) = out_path {
                match engine.export_backup_bytes(false) {
                    Ok((bytes, stats)) => {
                        if let Err(e) = std::fs::write(&out, bytes) {
                            eprintln!("Write failed: {e}");
                            return ExitCode::FAILURE;
                        }
                        println!("Wrote {} ({} titles, {} chapters)", out.display(), stats.manga_count + stats.anime_count, stats.chapter_count);
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("Backup failed: {e}");
                        ExitCode::FAILURE
                    }
                }
            } else {
                match engine.write_scheduled_backup() {
                    Ok((path, stats)) => {
                        println!("Wrote {} ({} titles, {} chapters)", path.display(), stats.manga_count + stats.anime_count, stats.chapter_count);
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("Backup failed: {e}");
                        ExitCode::FAILURE
                    }
                }
            }
        }
        Some("restore") => {
            let Some(file) = restore_path else {
                eprintln!("Usage: holo-server restore <FILE.tachibk>");
                return ExitCode::FAILURE;
            };
            let raw = match std::fs::read(&file) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Cannot read {}: {e}", file.display());
                    return ExitCode::FAILURE;
                }
            };
            match engine.restore_backup_bytes(&raw) {
                Ok(stats) => {
                    println!(
                        "Restored {}: {} titles, {} chapters, {} repos",
                        file.display(),
                        stats.manga_count + stats.anime_count,
                        stats.chapter_count,
                        stats.repo_count
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Restore failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("update") => {
            let s = engine.update_now();
            println!(
                "Update complete: checked {}, {} new, {} manga downloaded, {} anime downloaded, {} errors",
                s.titles_checked, s.new_chapters_found, s.chapters_downloaded, s.episodes_downloaded, s.errors
            );
            ExitCode::SUCCESS
        }
        _ => {
            let _ = cfg.save(&data_dir);
            engine.spawn_scheduler();

            if !cfg.extra_sync_bind.trim().is_empty()
                && let Err(e) = http::spawn_extra_sync_listener(cfg.extra_sync_bind.clone(), engine.clone())
            {
                eprintln!("Warning: extra sync bind failed: {e}");
            }

            let lan_ip = local_lan_ipv4s().into_iter().next().unwrap_or_else(|| "127.0.0.1".into());
            let port = cfg.http_bind.rsplit(':').next().unwrap_or("48222");
            eprintln!("Holo Server v{}", env!("CARGO_PKG_VERSION"));
            eprintln!("  Data dir       : {}", data_dir.display());
            eprintln!("  Web Dashboard  : http://{lan_ip}:{port}/");
            eprintln!("  holo-sync URL  : http://{lan_ip}:{port}  (embedded={})", cfg.embedded_sync_enabled);
            eprintln!("  LAN Cache Peer : {lan_ip}:{LAN_CACHE_TCP_PORT}  (sharing={})", cfg.lan_cache_share);

            if let Err(e) = http::serve_main(&cfg.http_bind, engine) {
                eprintln!("Server error: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
    }
}
