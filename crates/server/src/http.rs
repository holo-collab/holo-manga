//! Bounded multi-threaded HTTP/1.1 server for `holo-server`:
//! - Serves the embedded `holo-sync` v1 E2EE endpoints (`/v1/health`, `/v1/sync`)
//! - Serves the minimal Web Dashboard (`/`) and JSON/backup API (`/api/*`)
//! - Strictly protects `/api/*`: requires `X-Holo-Admin` when an admin key is configured, or
//!   enforces private LAN/Tailscale source IP (`is_private_lan_ip`) when no admin key is set.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use holo_sync_client::{is_private_lan_ip, read_secret};
use serde::Deserialize;
use subtle::ConstantTimeEq;

use crate::config::admin_key_path;
use crate::engine::{ConfigPatch, ServerEngine};
use crate::sync_srv::EmbeddedSyncServer;
use crate::web::DASHBOARD_HTML;

const MAX_CONCURRENT_CONNS: usize = 64;
const MAX_RESTORE_BYTES: usize = 64 * 1024 * 1024;
const MAX_JSON_BYTES: usize = 1024 * 1024;

#[derive(Deserialize)]
struct CookieImportBody {
    url: String,
    #[serde(default)]
    cookie: String,
    #[serde(default)]
    user_agent: String,
}

pub fn serve_main(bind: &str, engine: Arc<ServerEngine>) -> Result<(), String> {
    let listener = TcpListener::bind(bind).map_err(|e| format!("bind {bind}: {e}"))?;
    let local = listener.local_addr().map_err(|e| e.to_string())?;
    engine.register_listener(local);
    engine.log_info(format!("HTTP dashboard + embedded holo-sync listening on http://{local}"));
    accept_loop(listener, engine, false);
    Ok(())
}

/// Optional secondary sync-only listener (e.g. classic `:8787` port) exposing only `/v1/health` and `/v1/sync`.
pub fn spawn_extra_sync_listener(bind: String, engine: Arc<ServerEngine>) -> Result<SocketAddr, String> {
    let listener = TcpListener::bind(&bind).map_err(|e| format!("bind {bind}: {e}"))?;
    let local = listener.local_addr().map_err(|e| e.to_string())?;
    engine.register_listener(local);
    engine.log_info(format!("Extra holo-sync v1 listener active on http://{local}"));
    std::thread::Builder::new()
        .name("holo-srv-sync-port".into())
        .spawn(move || accept_loop(listener, engine, true))
        .map_err(|e| format!("spawn sync listener: {e}"))?;
    Ok(local)
}

fn accept_loop(listener: TcpListener, engine: Arc<ServerEngine>, sync_only: bool) {
    let active = Arc::new(AtomicUsize::new(0));
    while !engine.is_stopped() {
        match listener.accept() {
            Ok((stream, peer)) => {
                if engine.is_stopped() {
                    break;
                }
                if active.load(Ordering::Acquire) >= MAX_CONCURRENT_CONNS {
                    continue;
                }
                active.fetch_add(1, Ordering::AcqRel);
                let act = active.clone();
                let eng = engine.clone();
                let _ = std::thread::Builder::new()
                    .name("holo-srv-req".into())
                    .spawn(move || {
                        handle_conn(stream, peer, &eng, sync_only);
                        act.fetch_sub(1, Ordering::AcqRel);
                    });
            }
            Err(_) => {
                if engine.is_stopped() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn shutdown_allowed_for(peer_ip: IpAddr) -> bool {
    peer_ip.is_loopback()
}

fn handle_conn(stream: TcpStream, peer: SocketAddr, engine: &Arc<ServerEngine>, sync_only: bool) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let Ok(mut out) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("/");

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut content_len: usize = 0;
    for _ in 0..64 {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let t = line.trim();
                if t.is_empty() {
                    break;
                }
                if let Some((k, v)) = t.split_once(':') {
                    let k_trim = k.trim();
                    let v_trim = v.trim();
                    if k_trim.eq_ignore_ascii_case("content-length") {
                        content_len = v_trim.parse().unwrap_or(0);
                    }
                    headers.push((k_trim.to_string(), v_trim.to_string()));
                }
            }
        }
    }

    let (path, query) = raw_target.split_once('?').unwrap_or((raw_target, ""));
    let norm_path = if path.len() > 1 { path.trim_end_matches('/') } else { path };

    // 1. Embedded `holo-sync` v1 endpoints (`/v1/health`, `/v1/verify`, `/v1/sync`, `/v1/cache/*`).
    if norm_path == "/v1/health"
        || norm_path == "/v1/verify"
        || norm_path == "/v1/sync"
        || norm_path.starts_with("/v1/cache/")
        || (sync_only && norm_path == "/")
    {
        let max_len = if norm_path.starts_with("/v1/cache/") {
            64 * 1024
        } else {
            EmbeddedSyncServer::max_body_bytes()
        };
        if content_len > max_len {
            let _ = write_json(&mut out, 413, br#"{"error":"Request body exceeds limit"}"#);
            return;
        }
        let body = if method == "POST" {
            match read_exact_capped(&mut reader, content_len, max_len) {
                Ok(b) => b,
                Err(_) => {
                    let _ = write_json(&mut out, 400, br#"{"error":"Unreadable request body"}"#);
                    return;
                }
            }
        } else {
            Vec::new()
        };
        let sync_url = if sync_only && norm_path == "/" { "/v1/health" } else { raw_target };
        let resp = engine.embedded_sync.handle_http(
            method,
            sync_url,
            &headers,
            &body,
            Some(&peer.ip().to_string()),
        );
        let _ = write_sync_resp(&mut out, &resp);
        return;
    }

    // 1b. Authenticated remote pre-downloaded episode streaming (`/v1/episodes/stream`).
    if norm_path == "/v1/episodes/stream" && (method == "GET" || method == "HEAD") {
        handle_episode_stream(&mut out, method == "HEAD", engine, peer.ip(), &headers, query);
        return;
    }

    if sync_only {
        let _ = write_json(&mut out, 404, br#"{"error":"Not found"}"#);
        return;
    }

    // 2. Minimal Web Dashboard HTML (`GET /`).
    if method == "GET" && (norm_path == "/" || norm_path == "/index.html") {
        let _ = write_resp(&mut out, 200, "text/html; charset=utf-8", DASHBOARD_HTML.as_bytes(), None);
        return;
    }

    // 3. Dashboard & Server Management API (`/api/*`): require Admin Key or strict private LAN IP.
    if !norm_path.starts_with("/api/") {
        let _ = write_json(&mut out, 404, br#"{"error":"Not found"}"#);
        return;
    }
    if let Err((code, msg)) = check_admin_access(engine, peer.ip(), &headers, query) {
        let _ = write_json(&mut out, code, &serde_json::to_vec(&serde_json::json!({ "error": msg })).unwrap_or_default());
        return;
    }

    match (method, norm_path) {
        ("GET", "/api/status") => {
            let st = engine.status();
            let body = serde_json::to_vec(&st).unwrap_or_else(|_| b"{}".to_vec());
            let _ = write_json(&mut out, 200, &body);
        }
        ("POST", "/api/config") => {
            let Ok(body) = read_exact_capped(&mut reader, content_len, MAX_JSON_BYTES) else {
                let _ = write_json(&mut out, 400, br#"{"error":"Invalid request body"}"#);
                return;
            };
            let patch: ConfigPatch = match serde_json::from_slice(&body) {
                Ok(p) => p,
                Err(e) => {
                    let msg = serde_json::to_vec(&serde_json::json!({ "error": format!("Invalid JSON: {e}") })).unwrap_or_default();
                    let _ = write_json(&mut out, 400, &msg);
                    return;
                }
            };
            match engine.update_config(patch) {
                Ok(cfg) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "ok": true, "config": cfg })).unwrap_or_default();
                    let _ = write_json(&mut out, 200, &body);
                }
                Err(e) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "error": e })).unwrap_or_default();
                    let _ = write_json(&mut out, 400, &body);
                }
            }
        }
        ("POST", "/api/action/update") => {
            let eng = Arc::clone(engine);
            let _ = std::thread::Builder::new()
                .name("holo-srv-update".into())
                .spawn(move || {
                    let _ = eng.update_now();
                });
            let _ = write_json(&mut out, 200, br#"{"ok":true,"message":"Library update & auto-download started"}"#);
        }
        ("POST", "/api/action/sync") => {
            let force = query_val(query, "force").is_some_and(|v| v == "1" || v == "true");
            match engine.sync_now(force) {
                Ok(msg) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "ok": true, "message": msg })).unwrap_or_default();
                    let _ = write_json(&mut out, 200, &body);
                }
                Err(e) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "error": e })).unwrap_or_default();
                    let _ = write_json(&mut out, 400, &body);
                }
            }
        }
        ("POST", "/api/action/backup") => {
            match engine.write_scheduled_backup() {
                Ok((path, stats)) => {
                    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("backup.tachibk");
                    let body = serde_json::to_vec(&serde_json::json!({
                        "ok": true,
                        "file": name,
                        "message": format!("Saved {} ({} titles, {} chapters)", name, stats.manga_count + stats.anime_count, stats.chapter_count)
                    }))
                    .unwrap_or_default();
                    let _ = write_json(&mut out, 200, &body);
                }
                Err(e) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "error": e })).unwrap_or_default();
                    let _ = write_json(&mut out, 500, &body);
                }
            }
        }
        ("POST", "/api/cache/test") => {
            match engine.test_e2ee_cache() {
                Ok(msg) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "ok": true, "message": msg })).unwrap_or_default();
                    let _ = write_json(&mut out, 200, &body);
                }
                Err(e) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "ok": false, "error": e })).unwrap_or_default();
                    let _ = write_json(&mut out, 400, &body);
                }
            }
        }
        ("POST", "/api/action/shutdown") => {
            if !shutdown_allowed_for(peer.ip()) {
                let _ = write_json(&mut out, 403, br#"{"error":"Shutdown is only allowed from localhost"}"#);
                return;
            }
            let _ = write_json(&mut out, 200, br#"{"ok":true,"message":"Shutting down"}"#);
            let _ = out.flush();
            let eng = Arc::clone(engine);
            let _ = std::thread::Builder::new()
                .name("holo-srv-stop".into())
                .spawn(move || {
                    eng.stop();
                });
        }
        ("POST", "/api/action/enforce-cap") => {
            let freed = engine.enforce_download_cap();
            let body = serde_json::to_vec(&serde_json::json!({
                "ok": true,
                "freed_bytes": freed,
                "message": format!("Freed {}", manga_core::disk_cache::format_bytes(freed))
            }))
            .unwrap_or_default();
            let _ = write_json(&mut out, 200, &body);
        }
        ("GET", "/api/backup/download") => {
            if let Some(file_name) = query_val(query, "file") {
                if file_name.contains('/')
                    || file_name.contains('\\')
                    || file_name.contains("..")
                    || !file_name.ends_with(".tachibk")
                {
                    let _ = write_json(&mut out, 400, br#"{"error":"Invalid backup filename"}"#);
                    return;
                }
                let p = engine.data_dir.join("backups").join(&file_name);
                match std::fs::read(&p) {
                    Ok(bytes) => {
                        let disp = format!("attachment; filename=\"{file_name}\"");
                        let _ = write_resp(&mut out, 200, "application/octet-stream", &bytes, Some(&disp));
                    }
                    Err(_) => {
                        let _ = write_json(&mut out, 404, br#"{"error":"Backup file not found"}"#);
                    }
                }
            } else {
                let priv_only = query_val(query, "private").is_some_and(|v| v == "1" || v == "true");
                match engine.export_backup_bytes(priv_only) {
                    Ok((bytes, _)) => {
                        let fname = if priv_only { "holo-server-private.tachibk" } else { "holo-server.tachibk" };
                        let disp = format!("attachment; filename=\"{fname}\"");
                        let _ = write_resp(&mut out, 200, "application/octet-stream", &bytes, Some(&disp));
                    }
                    Err(e) => {
                        let body = serde_json::to_vec(&serde_json::json!({ "error": e })).unwrap_or_default();
                        let _ = write_json(&mut out, 403, &body);
                    }
                }
            }
        }
        ("POST", "/api/backup/restore") => {
            if content_len == 0 || content_len > MAX_RESTORE_BYTES {
                let _ = write_json(&mut out, 413, br#"{"error":"Backup upload empty or exceeds 64 MB limit"}"#);
                return;
            }
            let Ok(raw) = read_exact_capped(&mut reader, content_len, MAX_RESTORE_BYTES) else {
                let _ = write_json(&mut out, 400, br#"{"error":"Failed reading backup upload"}"#);
                return;
            };
            match engine.restore_backup_bytes(&raw) {
                Ok(stats) => {
                    let body = serde_json::to_vec(&serde_json::json!({
                        "ok": true,
                        "manga_added": stats.manga_count + stats.anime_count,
                        "chapters_added": stats.chapter_count,
                        "repos_added": stats.repo_count
                    }))
                    .unwrap_or_default();
                    let _ = write_json(&mut out, 200, &body);
                }
                Err(e) => {
                    let body = serde_json::to_vec(&serde_json::json!({ "error": e })).unwrap_or_default();
                    let _ = write_json(&mut out, 400, &body);
                }
            }
        }
        ("POST", "/api/cookies") => {
            let Ok(body) = read_exact_capped(&mut reader, content_len, MAX_JSON_BYTES) else {
                let _ = write_json(&mut out, 400, br#"{"error":"Invalid request body"}"#);
                return;
            };
            let parsed: CookieImportBody = match serde_json::from_slice(&body) {
                Ok(p) => p,
                Err(_) => {
                    let _ = write_json(&mut out, 400, br#"{"error":"Invalid JSON"}"#);
                    return;
                }
            };
            match engine.import_cookies(&parsed.url, &parsed.cookie, &parsed.user_agent) {
                Ok(n) => {
                    let resp = serde_json::to_vec(&serde_json::json!({ "ok": true, "imported": n })).unwrap_or_default();
                    let _ = write_json(&mut out, 200, &resp);
                }
                Err(e) => {
                    let resp = serde_json::to_vec(&serde_json::json!({ "error": e })).unwrap_or_default();
                    let _ = write_json(&mut out, 400, &resp);
                }
            }
        }
        _ => {
            let _ = write_json(&mut out, 404, br#"{"error":"Not found"}"#);
        }
    }
}

fn check_admin_access(
    engine: &ServerEngine,
    peer_ip: IpAddr,
    headers: &[(String, String)],
    query: &str,
) -> Result<(), (u16, &'static str)> {
    if let Some(required) = read_secret(&admin_key_path(&engine.data_dir)) {
        let provided = hdr(headers, "x-holo-admin")
            .or_else(|| hdr(headers, "authorization").and_then(|v| v.strip_prefix("Bearer ")))
            .map(str::trim)
            .map(String::from)
            .or_else(|| query_val(query, "admin"))
            .unwrap_or_default();
        if provided.len() == required.len()
            && bool::from(provided.as_bytes().ct_eq(required.as_bytes()))
        {
            return Ok(());
        }
        return Err((401, "Admin key required"));
    }

    // No admin key set: strictly enforce local LAN/Tailscale IP and reject proxied public callers
    // (such as Cloudflare Tunnel forwarding public traffic to this port).
    if hdr(headers, "cf-connecting-ip").is_some() {
        return Err((403, "Dashboard access over public tunnel requires setting an Admin Key"));
    }
    if let Some(xff) = hdr(headers, "x-forwarded-for") {
        let first = xff.split(',').next().unwrap_or("").trim();
        let ok = first.parse::<IpAddr>().is_ok_and(is_private_lan_ip);
        if !ok {
            return Err((403, "Dashboard access from non-LAN IP requires setting an Admin Key"));
        }
    }
    if !is_private_lan_ip(peer_ip) {
        return Err((403, "Dashboard is restricted to local network unless an Admin Key is set"));
    }
    Ok(())
}

fn read_exact_capped<R: Read>(r: &mut R, len: usize, max_len: usize) -> Result<Vec<u8>, ()> {
    if len > max_len {
        return Err(());
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).map_err(|_| ())?;
    Ok(buf)
}

fn hdr<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn query_val(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
        {
            return Some(pct_decode(v));
        }
    }
    None
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(hi), Some(lo)) = (hex_v(b[i + 1]), hex_v(b[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_v(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "200 OK",
        206 => "206 Partial Content",
        307 => "307 Temporary Redirect",
        400 => "400 Bad Request",
        401 => "401 Unauthorized",
        403 => "403 Forbidden",
        404 => "404 Not Found",
        405 => "405 Method Not Allowed",
        413 => "413 Payload Too Large",
        416 => "416 Range Not Satisfiable",
        429 => "429 Too Many Requests",
        501 => "501 Not Implemented",
        502 => "502 Bad Gateway",
        503 => "503 Service Unavailable",
        _ => "500 Internal Server Error",
    }
}

fn write_sync_resp(out: &mut TcpStream, resp: &crate::sync_srv::SyncHttpResponse) -> std::io::Result<()> {
    let has_ct = resp.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type"));
    let has_cc = resp.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cache-control"));
    let mut head = format!(
        "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        status_text(resp.status),
        resp.body.len()
    );
    if !has_ct {
        head.push_str("Content-Type: application/json; charset=utf-8\r\n");
    }
    if !has_cc {
        head.push_str("Cache-Control: no-store\r\n");
    }
    for (k, v) in &resp.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    out.write_all(head.as_bytes())?;
    out.write_all(&resp.body)
}

fn handle_episode_stream(
    out: &mut TcpStream,
    head_only: bool,
    engine: &Arc<ServerEngine>,
    peer_ip: IpAddr,
    headers: &[(String, String)],
    query: &str,
) {
    if let Err(resp) = engine.embedded_sync.verify_vault_headers(headers, Some(&peer_ip.to_string())) {
        let _ = write_sync_resp(out, &resp);
        return;
    }
    let Some(source_id) = query_val(query, "source").and_then(|s| s.parse::<i64>().ok()) else {
        let _ = write_json(out, 400, br#"{"error":"Missing source"}"#);
        return;
    };
    let Some(ep_url) = query_val(query, "url").filter(|s| !s.is_empty()) else {
        let _ = write_json(out, 400, br#"{"error":"Missing url"}"#);
        return;
    };
    let file_param = query_val(query, "file").unwrap_or_default();
    let Some(dir) = engine.resolve_downloaded_episode(source_id, &ep_url) else {
        let _ = write_json(out, 404, br#"{"error":"Episode not downloaded"}"#);
        return;
    };
    let Some((path, mime, is_pl)) = resolve_ep_file(&dir, &file_param) else {
        let _ = write_json(out, 404, br#"{"error":"Stream file not found"}"#);
        return;
    };
    if is_pl {
        let Ok(text) = std::fs::read_to_string(&path) else {
            let _ = write_json(out, 500, br#"{"error":"Unreadable playlist"}"#);
            return;
        };
        let enc_url = pct_encode_url(&ep_url);
        let prefix = format!("/v1/episodes/stream?source={source_id}&url={enc_url}&file=");
        let mut rewritten = String::with_capacity(text.len() + 256);
        for line in text.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') || t.starts_with("http://") || t.starts_with("https://") {
                rewritten.push_str(line);
            } else {
                rewritten.push_str(&prefix);
                rewritten.push_str(&pct_encode_url(t));
            }
            rewritten.push('\n');
        }
        let body = if head_only { &[][..] } else { rewritten.as_bytes() };
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            rewritten.len()
        );
        let _ = out.write_all(head.as_bytes());
        let _ = out.write_all(body);
        return;
    }
    let Ok(mut f) = std::fs::File::open(&path) else {
        let _ = write_json(out, 404, br#"{"error":"File unreadable"}"#);
        return;
    };
    let Ok(meta) = f.metadata() else { return };
    let total = meta.len();
    let range_hdr = hdr(headers, "range");
    let (code, start, len, range_out) = if let Some(rh) = range_hdr.and_then(|r| r.strip_prefix("bytes=")) {
        let (a, b) = rh.split_once('-').unwrap_or((rh, ""));
        let s = a.trim().parse::<u64>().unwrap_or(0).min(total);
        let e = if b.trim().is_empty() {
            total.saturating_sub(1)
        } else {
            b.trim().parse::<u64>().unwrap_or(total.saturating_sub(1)).min(total.saturating_sub(1))
        };
        if total == 0 || s > e {
            let _ = out.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nConnection: close\r\n\r\n").as_bytes());
            return;
        }
        (206u16, s, e - s + 1, Some(format!("bytes {s}-{e}/{total}")))
    } else {
        (200u16, 0u64, total, None)
    };
    let mut head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        status_text(code)
    );
    if let Some(cr) = range_out {
        head.push_str(&format!("Content-Range: {cr}\r\n"));
    }
    head.push_str("\r\n");
    if out.write_all(head.as_bytes()).is_err() || head_only {
        return;
    }
    use std::io::Seek;
    if start > 0 && f.seek(std::io::SeekFrom::Start(start)).is_err() {
        return;
    }
    let mut remaining = len;
    let mut buf = [0u8; 64 * 1024];
    while remaining > 0 {
        let want = (remaining as usize).min(buf.len());
        match f.read(&mut buf[..want]) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if out.write_all(&buf[..n]).is_err() {
                    break;
                }
                remaining -= n as u64;
            }
        }
    }
}

fn resolve_ep_file(dir: &std::path::Path, file_param: &str) -> Option<(std::path::PathBuf, &'static str, bool)> {
    if !file_param.is_empty() {
        if file_param.contains("..") || file_param.contains('/') || file_param.contains('\\') {
            return None;
        }
        let p = dir.join(file_param);
        if !p.is_file() {
            return None;
        }
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let mime = match ext.as_str() {
            "m3u8" => "application/vnd.apple.mpegurl",
            "mp4" | "m4s" | "m4v" => "video/mp4",
            "mkv" => "video/x-matroska",
            "ts" => "video/mp2t",
            _ => "application/octet-stream",
        };
        return Some((p, mime, ext == "m3u8"));
    }
    for (name, mime, is_pl) in [
        ("video.mp4", "video/mp4", false),
        ("video.mkv", "video/x-matroska", false),
        ("index.m3u8", "application/vnd.apple.mpegurl", true),
    ] {
        let p = dir.join(name);
        if p.is_file() {
            return Some((p, mime, is_pl));
        }
    }
    None
}

fn pct_encode_url(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn write_json(out: &mut TcpStream, code: u16, body: &[u8]) -> std::io::Result<()> {
    write_resp(out, code, "application/json; charset=utf-8", body, None)
}

fn write_resp(
    out: &mut TcpStream,
    code: u16,
    content_type: &str,
    body: &[u8],
    disposition: Option<&str>,
) -> std::io::Result<()> {
    let mut hdr = format!(
        "HTTP/1.1 {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        status_text(code),
        body.len()
    );
    if let Some(d) = disposition {
        hdr.push_str(&format!("Content-Disposition: {d}\r\n"));
    }
    hdr.push_str("\r\n");
    out.write_all(hdr.as_bytes())?;
    out.write_all(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;
    use holo_sync_client::{
        Event, Job, Transport, UreqTransport, WorkerStateRef, handle_job, passphrase_path,
        save_secret,
    };
    use manga_core::backup::{backup_bytes_is_private, create_tachibk_bytes_with};
    use manga_core::db::MangaDb;
    use manga_core::model::MangaItem;

    fn http_exchange(addr: SocketAddr, req_bytes: &[u8]) -> (u16, Vec<u8>) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(req_bytes).unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).unwrap();
        let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&raw[..sep]);
        let code: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (code, raw[sep + 4..].to_vec())
    }

    #[test]
    fn http_dashboard_backup_restore_embedded_sync_and_cf_guard_live_tcp() {
        let base = std::env::temp_dir().join(format!("holo-srv-http-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let srv_dir = base.join("srv");
        let dev_dir = base.join("dev");
        std::fs::create_dir_all(&dev_dir).unwrap();

        let mut cfg = ServerConfig::default();
        cfg.lan_cache_share = false;
        let engine = ServerEngine::start(srv_dir.clone(), cfg).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let _ = listener.set_nonblocking(true);
        let eng_bg = engine.clone();
        let handle = std::thread::spawn(move || accept_loop(listener, eng_bg, false));

        // 1. Dashboard HTML loads cleanly.
        let (code, body) = http_exchange(addr, b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        assert_eq!(code, 200);
        assert!(String::from_utf8_lossy(&body).contains("Holo Server"));

        // 2. Cloudflare-proxied caller is rejected on /api/status when no Admin Key is set.
        let (code, _) = http_exchange(
            addr,
            b"GET /api/status HTTP/1.1\r\nHost: 127.0.0.1\r\nCF-Connecting-IP: 203.0.113.5\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 403);

        // 3. Direct LAN/loopback caller reaches /api/status.
        let (code, status_raw) = http_exchange(addr, b"GET /api/status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        assert_eq!(code, 200);
        let st: serde_json::Value = serde_json::from_slice(&status_raw).unwrap();
        assert_eq!(st["embedded_sync"]["enabled"], true);

        // 4. Upload a .tachibk backup via POST /api/backup/restore and download it back via GET /api/backup/download.
        let src_db = MangaDb::open(&dev_dir.join("src.db")).unwrap();
        src_db
            .upsert_manga(&MangaItem {
                source_id: 555,
                url: "/m/http-bak".into(),
                title: "HTTP Backup Title".into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        let (bak_bytes, _) = create_tachibk_bytes_with(&src_db, false, &[], false).unwrap();
        let mut req = format!(
            "POST /api/backup/restore HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bak_bytes.len()
        )
        .into_bytes();
        req.extend_from_slice(&bak_bytes);
        let (code, res_body) = http_exchange(addr, &req);
        assert_eq!(code, 200, "restore failed: {}", String::from_utf8_lossy(&res_body));
        let res_json: serde_json::Value = serde_json::from_slice(&res_body).unwrap();
        assert_eq!(res_json["manga_added"], 1);

        let (code, dl_bak) = http_exchange(
            addr,
            b"GET /api/backup/download HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 200);
        assert!(dl_bak.len() > 20);
        assert!(!backup_bytes_is_private(&dl_bak));

        // 5. Real UreqTransport holo-sync v1 health + push + pull over live HTTP TCP!
        let sync_url = format!("http://{addr}");
        let transport = UreqTransport::new();
        let health = transport.health(&sync_url).unwrap();
        assert!(health.ok);
        assert_eq!(health.server, "holo-sync");

        let pass = "holo-server-http-live-e2ee-pass";
        save_secret(&passphrase_path(&dev_dir), pass).unwrap();
        let sync_cfg = holo_sync_client::SyncConfig {
            url: sync_url.clone(),
            lan_url: String::new(),
            device_id: src_db.sync_device_id(),
            include_private: false,
        };
        let (sync_cfg, since, outbox, snap) = src_db.prepare_sync_push(sync_cfg, false, Vec::new, true);
        let mut ws = WorkerStateRef::default();
        let ev = std::cell::RefCell::new(None);
        handle_job(
            &dev_dir,
            &mut ws,
            Job::Sync { config: sync_cfg, since, outbox, snapshot: snap, manual: true },
            &transport,
            &|e| *ev.borrow_mut() = Some(e),
        );
        assert!(matches!(ev.into_inner(), Some(Event::Synced { ok: true, uploaded_snapshot: true, .. })));

        // 6. Setting Admin Key locks /api/status with 401 until X-Holo-Admin is provided.
        save_secret(&admin_key_path(&srv_dir), "top-secret-admin").unwrap();
        let (code, _) = http_exchange(addr, b"GET /api/status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        assert_eq!(code, 401);
        let (code, _) = http_exchange(
            addr,
            b"GET /api/status HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Holo-Admin: top-secret-admin\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 200);

        // 7. Shutdown rejects non-loopback IPs and loopback POST /api/action/shutdown exits cleanly < 500 ms.
        assert!(!shutdown_allowed_for("192.168.1.50".parse().unwrap()));
        assert!(!shutdown_allowed_for("100.64.1.2".parse().unwrap()));
        assert!(shutdown_allowed_for("127.0.0.1".parse().unwrap()));
        assert!(shutdown_allowed_for("::1".parse().unwrap()));

        let t0 = std::time::Instant::now();
        let (code, body) = http_exchange(
            addr,
            b"POST /api/action/shutdown HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Holo-Admin: top-secret-admin\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(code, 200, "body={}", String::from_utf8_lossy(&body));
        let _ = handle.join();
        assert!(t0.elapsed() < Duration::from_millis(1000), "shutdown took {:?}", t0.elapsed());
        let _ = std::fs::remove_dir_all(&base);
    }
}
