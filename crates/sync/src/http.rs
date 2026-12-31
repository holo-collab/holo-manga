//! HTTP `v1` transport for `holo-sync` (Cloudflare Worker + D1 or self-hosted Rust server).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::crypto::VaultKeys;
use crate::proto::{HealthResponseWire, PushSyncRequest, SyncConfig, SyncResponseWire, VerifyResponseWire};

const LAN_FAST_CONNECT_TIMEOUT: Duration = Duration::from_millis(450);
const LAN_FAST_GLOBAL_TIMEOUT: Duration = Duration::from_secs(3);
const LAN_DOWN_COOLDOWN: Duration = Duration::from_secs(60);

/// Returns true for local LAN, loopback, Tailscale CGNAT (`100.64.0.0/10`), `.local`, `.lan`, or `.ts.net` URLs.
/// Public URLs (e.g. Cloudflare Tunnel / internet hosts) return false.
pub fn is_private_or_tailscale_url(url: &str) -> bool {
    let Some(rest) = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.split('@').next_back().unwrap_or("");
    let host = if let Some(s) = host_port.strip_prefix('[') {
        s.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let h = host.trim().to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }
    if h == "localhost"
        || h.ends_with(".local")
        || h.ends_with(".lan")
        || h.ends_with(".internal")
        || h.ends_with(".ts.net")
        || h.ends_with(".home.arpa")
    {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return crate::lan_cache::is_private_lan_ip(ip);
    }
    false
}

/// Manages optional LAN fast-path routing with automatic 60-second negative caching when away from home.
/// Spawns zero background threads or polling timers.
#[derive(Debug)]
pub struct EffectiveEndpoint {
    primary_url: Mutex<String>,
    lan_url: Mutex<String>,
    lan_down_until: Mutex<Option<Instant>>,
}

impl Default for EffectiveEndpoint {
    fn default() -> Self {
        Self::new("", "")
    }
}

impl EffectiveEndpoint {
    pub fn new(primary_url: &str, lan_url: &str) -> Self {
        Self {
            primary_url: Mutex::new(primary_url.trim().trim_end_matches('/').to_string()),
            lan_url: Mutex::new(lan_url.trim().trim_end_matches('/').to_string()),
            lan_down_until: Mutex::new(None),
        }
    }

    pub fn update(&self, primary_url: &str, lan_url: &str) {
        let p = primary_url.trim().trim_end_matches('/').to_string();
        let l = lan_url.trim().trim_end_matches('/').to_string();
        let mut pg = self.primary_url.lock().unwrap_or_else(|e| e.into_inner());
        let mut lg = self.lan_url.lock().unwrap_or_else(|e| e.into_inner());
        if *pg != p || *lg != l {
            *pg = p;
            *lg = l;
            *self.lan_down_until.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    pub fn reset_lan_cooldown(&self) {
        *self.lan_down_until.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn mark_lan_down(&self) {
        *self.lan_down_until.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Instant::now() + LAN_DOWN_COOLDOWN);
    }

    pub fn mark_lan_up(&self) {
        *self.lan_down_until.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Returns candidate `(url, is_lan)` pairs in priority order (LAN first if configured and not in cooldown).
    pub fn candidates(&self) -> Vec<(String, bool)> {
        let primary = self.primary_url.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let lan = self.lan_url.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let lan_ready = !lan.is_empty()
            && lan != primary
            && self
                .lan_down_until
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_none_or(|until| Instant::now() >= until);
        let mut out = Vec::with_capacity(2);
        if lan_ready {
            out.push((lan.clone(), true));
        }
        if !primary.is_empty() {
            out.push((primary, false));
        } else if !lan.is_empty() && !lan_ready {
            // If only a LAN URL was configured, still allow attempting it directly.
            out.push((lan, true));
        }
        out
    }

    /// Returns the currently preferred `(url, is_lan)` without doing network I/O.
    pub fn preferred(&self) -> Option<(String, bool)> {
        self.candidates().into_iter().next()
    }
}

pub trait Transport: Send + Sync {
    fn health(&self, url: &str) -> Result<HealthResponseWire, String>;
    fn health_on(&self, url: &str, _is_lan: bool) -> Result<HealthResponseWire, String> {
        self.health(url)
    }
    fn verify(
        &self,
        _url: &str,
        _keys: Option<&VaultKeys>,
        _access_key: Option<&str>,
    ) -> Result<VerifyResponseWire, String> {
        Err("VERIFY_UNSUPPORTED".into())
    }
    fn verify_on(
        &self,
        url: &str,
        keys: Option<&VaultKeys>,
        access_key: Option<&str>,
        _is_lan: bool,
    ) -> Result<VerifyResponseWire, String> {
        self.verify(url, keys, access_key)
    }
    fn pull(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
    ) -> Result<SyncResponseWire, String>;
    fn pull_on(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
        _is_lan: bool,
    ) -> Result<SyncResponseWire, String> {
        self.pull(url, keys, access_key, since, device_id)
    }
    fn pull_wait_on(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
        _wait_secs: u64,
        is_lan: bool,
    ) -> Result<SyncResponseWire, String> {
        self.pull_on(url, keys, access_key, since, device_id, is_lan)
    }
    fn push(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        req: &PushSyncRequest,
    ) -> Result<SyncResponseWire, String>;
    fn push_on(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        req: &PushSyncRequest,
        _is_lan: bool,
    ) -> Result<SyncResponseWire, String> {
        self.push(url, keys, access_key, req)
    }
}

pub struct UreqTransport {
    agent: ureq::Agent,
    lan_agent: ureq::Agent,
    watch_agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqTransport {
    pub fn new() -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(90)))
            .build()
            .into();
        let lan_agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(LAN_FAST_CONNECT_TIMEOUT))
            .timeout_global(Some(LAN_FAST_GLOBAL_TIMEOUT))
            .build()
            .into();
        let watch_agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(40)))
            .build()
            .into();
        Self { agent, lan_agent, watch_agent }
    }

    pub fn health_fast(&self, url: &str, is_lan: bool) -> Result<HealthResponseWire, String> {
        let agent = if is_lan { &self.lan_agent } else { &self.agent };
        self.health_with(agent, url)
    }

    fn health_with(&self, agent: &ureq::Agent, url: &str) -> Result<HealthResponseWire, String> {
        let base = validate_url(url)?;
        let mut resp = agent
            .get(&format!("{base}/v1/health"))
            .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
            .call()
            .map_err(map_ureq_err)?;
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()
            .map_err(map_ureq_err)?;
        if !(200..300).contains(&status) {
            return Err(parse_error_status(status, &body));
        }
        let h: HealthResponseWire =
            serde_json::from_str(&body).map_err(|_| "Unexpected response from sync server".to_string())?;
        if !h.ok || h.server != "holo-sync" {
            return Err("Server does not look like a holo-sync server".into());
        }
        Ok(h)
    }

    pub fn verify_fast(
        &self,
        url: &str,
        keys: Option<&VaultKeys>,
        access_key: Option<&str>,
        is_lan: bool,
    ) -> Result<VerifyResponseWire, String> {
        let agent = if is_lan { &self.lan_agent } else { &self.agent };
        self.verify_with(agent, url, keys, access_key)
    }

    fn verify_with(
        &self,
        agent: &ureq::Agent,
        url: &str,
        keys: Option<&VaultKeys>,
        access_key: Option<&str>,
    ) -> Result<VerifyResponseWire, String> {
        let base = validate_url(url)?;
        let mut q = agent
            .get(&format!("{base}/v1/verify"))
            .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")));
        if let Some(ak) = access_key.filter(|k| !k.trim().is_empty()) {
            q = q.header("X-Holo-Access", ak.trim());
        }
        if let Some(k) = keys {
            q = q
                .header("X-Holo-Vault", &k.vault_id)
                .header("Authorization", &format!("Bearer {}", k.auth_token));
        }
        let mut resp = q.call().map_err(map_ureq_err)?;
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()
            .map_err(map_ureq_err)?;
        if status == 404 || status == 405 {
            return Err("VERIFY_UNSUPPORTED".into());
        }
        if status == 403 {
            return Ok(VerifyResponseWire {
                ok: false,
                access_key_required: true,
                access_key_ok: false,
                vault_status: "access_key_invalid".into(),
                ..VerifyResponseWire::default()
            });
        }
        if status == 401 {
            return Ok(VerifyResponseWire {
                ok: false,
                access_key_ok: true,
                vault_status: "wrong_passphrase".into(),
                ..VerifyResponseWire::default()
            });
        }
        if !(200..300).contains(&status) {
            return Err(parse_error_status(status, &body));
        }
        serde_json::from_str(&body).map_err(|_| "Unexpected /v1/verify response from server".to_string())
    }
}

fn validate_url(raw: &str) -> Result<String, String> {
    let base = raw.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("Sync server address is not set".into());
    }
    if !base.starts_with("https://") && !base.starts_with("http://") {
        return Err("Server address must start with https:// or http://".into());
    }
    Ok(base.to_string())
}

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn map_ureq_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "Sync server timed out".into(),
        _ => "Could not reach sync server".into(),
    }
}

fn parse_error_status(status: u16, body: &str) -> String {
    let server_err = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::trim).map(str::to_string))
        .filter(|s| !s.is_empty());
    let body_lower = body.to_ascii_lowercase();
    if status == 401 || status == 403 {
        if body_lower.contains("access key") {
            return "Invalid server access key".into();
        }
        if let Some(msg) = server_err {
            return msg;
        }
        if status == 403 {
            return "Request forbidden by sync server (HTTP 403)".into();
        }
        return "Wrong passphrase or unauthorized".into();
    }
    if let Some(msg) = server_err {
        return format!("Server error ({status}): {msg}");
    }
    format!("Sync server returned HTTP {status}")
}

impl Transport for UreqTransport {
    fn health(&self, url: &str) -> Result<HealthResponseWire, String> {
        self.health_with(&self.agent, url)
    }

    fn health_on(&self, url: &str, is_lan: bool) -> Result<HealthResponseWire, String> {
        self.health_fast(url, is_lan)
    }

    fn verify(
        &self,
        url: &str,
        keys: Option<&VaultKeys>,
        access_key: Option<&str>,
    ) -> Result<VerifyResponseWire, String> {
        self.verify_with(&self.agent, url, keys, access_key)
    }

    fn verify_on(
        &self,
        url: &str,
        keys: Option<&VaultKeys>,
        access_key: Option<&str>,
        is_lan: bool,
    ) -> Result<VerifyResponseWire, String> {
        self.verify_fast(url, keys, access_key, is_lan)
    }

    fn pull(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
    ) -> Result<SyncResponseWire, String> {
        self.pull_on(url, keys, access_key, since, device_id, false)
    }

    fn pull_on(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
        is_lan: bool,
    ) -> Result<SyncResponseWire, String> {
        self.pull_wait_on(url, keys, access_key, since, device_id, 0, is_lan)
    }

    fn pull_wait_on(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
        wait_secs: u64,
        is_lan: bool,
    ) -> Result<SyncResponseWire, String> {
        let base = validate_url(url)?;
        let agent = if wait_secs > 0 {
            &self.watch_agent
        } else if is_lan {
            &self.lan_agent
        } else {
            &self.agent
        };
        let full = if wait_secs > 0 {
            format!("{base}/v1/sync?since={since}&device={}&wait={wait_secs}", pct_encode(device_id))
        } else {
            format!("{base}/v1/sync?since={since}&device={}", pct_encode(device_id))
        };
        let mut q = agent
            .get(&full)
            .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
            .header("X-Holo-Vault", &keys.vault_id)
            .header("Authorization", &format!("Bearer {}", keys.auth_token));
        if let Some(ak) = access_key.filter(|k| !k.trim().is_empty()) {
            q = q.header("X-Holo-Access", ak.trim());
        }
        let mut resp = q.call().map_err(map_ureq_err)?;
        let status = resp.status().as_u16();
        let long_poll = resp
            .headers()
            .get("x-holo-longpoll")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.trim() == "1");
        let body = resp
            .body_mut()
            .with_config()
            .limit(32 << 20)
            .read_to_string()
            .map_err(map_ureq_err)?;
        if !(200..300).contains(&status) {
            return Err(parse_error_status(status, &body));
        }
        let mut parsed: SyncResponseWire =
            serde_json::from_str(&body).map_err(|e| format!("Invalid sync pull response: {e}"))?;
        if long_poll {
            parsed.long_poll = true;
        }
        Ok(parsed)
    }

    fn push(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        req: &PushSyncRequest,
    ) -> Result<SyncResponseWire, String> {
        self.push_on(url, keys, access_key, req, false)
    }

    fn push_on(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        req: &PushSyncRequest,
        is_lan: bool,
    ) -> Result<SyncResponseWire, String> {
        let base = validate_url(url)?;
        let agent = if is_lan { &self.lan_agent } else { &self.agent };
        let json = serde_json::to_string(req).map_err(|e| format!("json serialize: {e}"))?;
        let mut q = agent
            .post(&format!("{base}/v1/sync"))
            .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
            .header("Content-Type", "application/json")
            .header("X-Holo-Vault", &keys.vault_id)
            .header("Authorization", &format!("Bearer {}", keys.auth_token));
        if let Some(ak) = access_key.filter(|k| !k.trim().is_empty()) {
            q = q.header("X-Holo-Access", ak.trim());
        }
        let mut resp = q.send(json.as_str()).map_err(map_ureq_err)?;
        let status = resp.status().as_u16();
        let long_poll = resp
            .headers()
            .get("x-holo-longpoll")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.trim() == "1");
        let body = resp
            .body_mut()
            .with_config()
            .limit(32 << 20)
            .read_to_string()
            .map_err(map_ureq_err)?;
        if !(200..300).contains(&status) {
            return Err(parse_error_status(status, &body));
        }
        let mut parsed: SyncResponseWire =
            serde_json::from_str(&body).map_err(|e| format!("Invalid sync push response: {e}"))?;
        if long_poll {
            parsed.long_poll = true;
        }
        Ok(parsed)
    }
}

pub fn config_ready(cfg: &SyncConfig, passphrase_set: bool) -> Result<(), String> {
    validate_url(&cfg.url)?;
    if !passphrase_set {
        return Err("Set a sync passphrase first".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{SetupQrPayload, render_qr_svg, render_qr_terminal};

    #[test]
    fn setup_qr_payload_roundtrip_and_validation() {
        let p = SetupQrPayload {
            url: "https://sync.example.com/".into(),
            lan_url: "http://192.168.1.50:8787/".into(),
            access_key: Some("abc+123/xyz=".into()),
        };
        let uri = p.encode().unwrap();
        assert!(uri.starts_with("holosync://setup?"));
        let decoded = SetupQrPayload::parse(&uri).unwrap();
        assert_eq!(decoded.url, "https://sync.example.com");
        assert_eq!(decoded.lan_url, "http://192.168.1.50:8787");
        assert_eq!(decoded.access_key.as_deref(), Some("abc+123/xyz="));
        assert!(SetupQrPayload::parse("holosync://setup?url=javascript:alert(1)").is_err());
        assert!(render_qr_terminal(&uri).unwrap().contains('█'));
        assert!(render_qr_svg(&uri).unwrap().starts_with("<svg "));
    }

    #[test]
    fn effective_endpoint_and_private_url_detection() {
        assert!(is_private_or_tailscale_url("http://192.168.1.10:8787"));
        assert!(is_private_or_tailscale_url("http://100.88.12.5:8787"));
        assert!(is_private_or_tailscale_url("https://nas.tailnet.ts.net"));
        assert!(!is_private_or_tailscale_url("https://sync.example.com"));
        assert!(!is_private_or_tailscale_url("https://foo.trycloudflare.com"));

        let ep = EffectiveEndpoint::new("https://sync.example.com", "http://192.168.1.10:8787");
        assert_eq!(ep.candidates()[0], ("http://192.168.1.10:8787".into(), true));
        ep.mark_lan_down();
        assert_eq!(ep.candidates(), vec![("https://sync.example.com".into(), false)]);
        ep.reset_lan_cooldown();
        assert_eq!(ep.candidates().len(), 2);
    }

    #[test]
    fn parse_error_status_preserves_vault_policy_and_auth_messages() {
        assert_eq!(
            parse_error_status(403, r#"{"error":"Maximum vault limit reached on this server"}"#),
            "Maximum vault limit reached on this server"
        );
        assert_eq!(
            parse_error_status(403, r#"{"error":"New vault creation is disabled on this server"}"#),
            "New vault creation is disabled on this server"
        );
        assert_eq!(
            parse_error_status(403, r#"{"error":"Invalid server access key"}"#),
            "Invalid server access key"
        );
        assert_eq!(
            parse_error_status(401, r#"{"error":"Wrong sync passphrase for this vault"}"#),
            "Wrong sync passphrase for this vault"
        );
        assert_eq!(
            parse_error_status(401, ""),
            "Wrong passphrase or unauthorized"
        );
        assert_eq!(
            parse_error_status(403, "Forbidden"),
            "Request forbidden by sync server (HTTP 403)"
        );
    }
}
