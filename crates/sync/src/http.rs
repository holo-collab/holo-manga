//! HTTP `v1` transport for `holo-sync` (Cloudflare Worker + D1 or self-hosted Rust server).

use std::time::Duration;

use crate::crypto::VaultKeys;
use crate::proto::{HealthResponseWire, PushSyncRequest, SyncConfig, SyncResponseWire};

pub trait Transport: Send + Sync {
    fn health(&self, url: &str) -> Result<HealthResponseWire, String>;
    fn pull(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
    ) -> Result<SyncResponseWire, String>;
    fn push(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        req: &PushSyncRequest,
    ) -> Result<SyncResponseWire, String>;
}

pub struct UreqTransport {
    agent: ureq::Agent,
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
        Self { agent }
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
    if status == 401 || status == 403 {
        if body.contains("access key") {
            return "Invalid server access key".into();
        }
        return "Wrong passphrase or unauthorized".into();
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body)
        && let Some(msg) = v.get("error").and_then(|e| e.as_str())
    {
        return format!("Server error ({status}): {msg}");
    }
    format!("Sync server returned HTTP {status}")
}

impl Transport for UreqTransport {
    fn health(&self, url: &str) -> Result<HealthResponseWire, String> {
        let base = validate_url(url)?;
        let mut resp = self
            .agent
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

    fn pull(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
    ) -> Result<SyncResponseWire, String> {
        let base = validate_url(url)?;
        let full = format!("{base}/v1/sync?since={since}&device={}", pct_encode(device_id));
        let mut q = self
            .agent
            .get(&full)
            .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
            .header("X-Holo-Vault", &keys.vault_id)
            .header("Authorization", &format!("Bearer {}", keys.auth_token));
        if let Some(ak) = access_key.filter(|k| !k.trim().is_empty()) {
            q = q.header("X-Holo-Access", ak.trim());
        }
        let mut resp = q.call().map_err(map_ureq_err)?;
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .with_config()
            .limit(32 << 20)
            .read_to_string()
            .map_err(map_ureq_err)?;
        if !(200..300).contains(&status) {
            return Err(parse_error_status(status, &body));
        }
        serde_json::from_str(&body).map_err(|e| format!("Invalid sync pull response: {e}"))
    }

    fn push(
        &self,
        url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        req: &PushSyncRequest,
    ) -> Result<SyncResponseWire, String> {
        let base = validate_url(url)?;
        let json = serde_json::to_string(req).map_err(|e| format!("json serialize: {e}"))?;
        let mut q = self
            .agent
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
        let body = resp
            .body_mut()
            .with_config()
            .limit(32 << 20)
            .read_to_string()
            .map_err(map_ureq_err)?;
        if !(200..300).contains(&status) {
            return Err(parse_error_status(status, &body));
        }
        serde_json::from_str(&body).map_err(|e| format!("Invalid sync push response: {e}"))
    }
}

pub fn config_ready(cfg: &SyncConfig, passphrase_set: bool) -> Result<(), String> {
    validate_url(&cfg.url)?;
    if !passphrase_set {
        return Err("Set a sync passphrase first".into());
    }
    Ok(())
}
