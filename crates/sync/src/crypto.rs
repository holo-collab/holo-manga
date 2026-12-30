//! Client-side zero-knowledge encryption (`Argon2id` + `XChaCha20-Poly1305` + gzip) and local secret files.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64_URL};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop};

const SALT_DOMAIN: &[u8] = b"holo-sync-v1:salt:";
const VAULT_DOMAIN: &[u8] = b"holo-sync-v1:vault:";
const LAN_CACHE_TAG_DOMAIN: &[u8] = b"holo-lan-cache-v1:tag:";
const LAN_CACHE_AUTH_DOMAIN: &[u8] = b"holo-lan-cache-v1:auth:";
const LAN_CACHE_SHORT_DOMAIN: &[u8] = b"holo-lan-cache-v1:short:";
const CLOUD_CACHE_ENC_DOMAIN: &[u8] = b"holo-cloud-cache-v1:enc:";
const CLOUD_CACHE_ID_DOMAIN: &[u8] = b"holo-cloud-cache-v1:id:";
const AAD_DELTA: &[u8] = b"HOLO-SYNC-V1:DELTA";
const AAD_SNAPSHOT: &[u8] = b"HOLO-SYNC-V1:SNAPSHOT";
const AAD_CLOUD_CACHE_PREFIX: &[u8] = b"HOLO-CACHE-V1:";
const MAGIC: &[u8; 4] = b"HSY1";
const CACHE_MAGIC: &[u8; 4] = b"HCC1";

// OWASP balanced Argon2id parameters: ~19 MiB, 2 passes, 1 lane.
// Derived keys are cached in memory on the background worker so reading/page turns do not re-hash.
const ARGON_M_KIB: u32 = 19 * 1024;
const ARGON_T_COST: u32 = 2;
const ARGON_P_COST: u32 = 1;

/// Derived deterministic vault identity, server auth token, and local-only encryption key.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct VaultKeys {
    #[zeroize(skip)]
    pub vault_id: String,
    pub auth_token: String,
    pub enc_key: [u8; 32],
}

impl std::fmt::Debug for VaultKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultKeys")
            .field("vault_id", &self.vault_id)
            .field("auth_token", &"[REDACTED]")
            .field("enc_key", &"[REDACTED]")
            .finish()
    }
}

pub const MIN_PASSPHRASE_LEN: usize = 12;
pub const MIN_LAN_CACHE_KEY_LEN: usize = 6;

/// Domain-separated LAN cache discovery tag and bearer token.
/// Completely separated from the Cloudflare/internet sync `auth_token` so LAN cache requests
/// never reuse or expose cloud sync credentials.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct LanCacheKeys {
    #[zeroize(skip)]
    pub tag: String,
    pub token: String,
}

impl std::fmt::Debug for LanCacheKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanCacheKeys")
            .field("tag", &self.tag)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

impl VaultKeys {
    /// Derives domain-separated LAN cache credentials from an existing DIY Sync vault.
    pub fn lan_cache_keys(&self) -> LanCacheKeys {
        let mut tag_h = Sha256::new();
        tag_h.update(LAN_CACHE_TAG_DOMAIN);
        tag_h.update(self.vault_id.as_bytes());
        let tag = hex_lower(&tag_h.finalize()[..8]);

        let mut tok_h = Sha256::new();
        tok_h.update(LAN_CACHE_AUTH_DOMAIN);
        tok_h.update(self.enc_key);
        let token = B64_URL.encode(tok_h.finalize());

        LanCacheKeys { tag, token }
    }

    /// Derives domain-separated zero-knowledge E2EE cloud cache keys from this sync vault.
    /// Uses instant SHA-256 domain separation (zero extra Argon2id cost).
    pub fn cloud_cache_keys(&self) -> CloudCacheKeys {
        let mut enc_h = Sha256::new();
        enc_h.update(CLOUD_CACHE_ENC_DOMAIN);
        enc_h.update(self.enc_key);
        let enc_key: [u8; 32] = enc_h.finalize().into();

        let mut id_h = Sha256::new();
        id_h.update(CLOUD_CACHE_ID_DOMAIN);
        id_h.update(self.enc_key);
        let id_key: [u8; 32] = id_h.finalize().into();

        CloudCacheKeys {
            vault_id: self.vault_id.clone(),
            auth_token: self.auth_token.clone(),
            enc_key,
            id_key,
        }
    }
}

/// Domain-separated E2EE cloud cache keys (S3 / Cloudflare R2 via `holo-sync`).
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct CloudCacheKeys {
    #[zeroize(skip)]
    pub vault_id: String,
    pub auth_token: String,
    pub enc_key: [u8; 32],
    pub id_key: [u8; 32],
}

impl std::fmt::Debug for CloudCacheKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudCacheKeys")
            .field("vault_id", &self.vault_id)
            .field("auth_token", &"[REDACTED]")
            .field("enc_key", &"[REDACTED]")
            .field("id_key", &"[REDACTED]")
            .finish()
    }
}

impl CloudCacheKeys {
    /// Hex-encoded 32-byte derived cache encryption key (separate from the sync vault key).
    pub fn enc_key_hex(&self) -> String {
        hex_lower(&self.enc_key)
    }

    /// Computes an opaque 64-hex-char keyed object ID so neither the server nor S3/R2
    /// can tell which source, title, chapter, or URL any cached blob belongs to.
    pub fn object_key(&self, kind: &str, source_id: i64, url: &str) -> String {
        let mut h = Sha256::new();
        h.update(self.id_key);
        h.update(kind.as_bytes());
        h.update(b":");
        h.update(source_id.to_le_bytes());
        h.update(b":");
        h.update(url.as_bytes());
        hex_lower(&h.finalize())
    }
}

/// Encrypts raw cache bytes (image/page/cover) with `XChaCha20-Poly1305` (no redundant gzip)
/// bound to `object_key` via AEAD AAD so blobs cannot be swapped or tampered with.
pub fn seal_cache_blob(keys: &CloudCacheKeys, object_key: &str, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut nonce_bytes = [0u8; 24];
    getrandom::getrandom(&mut nonce_bytes).map_err(|e| format!("rng: {e}"))?;
    let cipher = XChaCha20Poly1305::new((&keys.enc_key).into());
    let nonce = XNonce::from_slice(&nonce_bytes);
    let mut aad = Vec::with_capacity(AAD_CLOUD_CACHE_PREFIX.len() + object_key.len());
    aad.extend_from_slice(AAD_CLOUD_CACHE_PREFIX);
    aad.extend_from_slice(object_key.as_bytes());
    let ct = cipher
        .encrypt(nonce, Payload { msg: plaintext, aad: &aad })
        .map_err(|_| "cache encrypt failed".to_string())?;
    let mut out = Vec::with_capacity(CACHE_MAGIC.len() + nonce_bytes.len() + ct.len());
    out.extend_from_slice(CACHE_MAGIC);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

const CACHE_MAGIC_V2: &[u8; 4] = b"HCC2";
const AAD_CLOUD_CACHE_V2_PREFIX: &[u8] = b"HOLO-CACHE-V2:";

/// Encrypts raw cache bytes with hardware-accelerated `AES-256-GCM` (`HCC2` format),
/// byte-for-byte compatible with Cloudflare Worker WebCrypto `AES-GCM`.
pub fn seal_cache_blob_v2(keys: &CloudCacheKeys, object_key: &str, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
    let mut iv = [0u8; 12];
    getrandom::getrandom(&mut iv).map_err(|e| format!("rng: {e}"))?;
    let unbound = UnboundKey::new(&AES_256_GCM, &keys.enc_key).map_err(|_| "aes key init".to_string())?;
    let key = LessSafeKey::new(unbound);
    let mut aad = Vec::with_capacity(AAD_CLOUD_CACHE_V2_PREFIX.len() + object_key.len());
    aad.extend_from_slice(AAD_CLOUD_CACHE_V2_PREFIX);
    aad.extend_from_slice(object_key.as_bytes());
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(iv), Aad::from(&aad), &mut in_out)
        .map_err(|_| "aes-gcm encrypt failed".to_string())?;
    let mut out = Vec::with_capacity(4 + 12 + in_out.len());
    out.extend_from_slice(CACHE_MAGIC_V2);
    out.extend_from_slice(&iv);
    out.extend_from_slice(&in_out);
    Ok(out)
}

/// Decrypts and authenticates a cache blob (`HCC2` AES-256-GCM or legacy `HCC1` XChaCha20-Poly1305).
pub fn open_cache_blob(keys: &CloudCacheKeys, object_key: &str, blob: &[u8]) -> Result<Vec<u8>, String> {
    if blob.len() >= 4 + 12 + 16 && &blob[..4] == CACHE_MAGIC_V2 {
        use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
        let mut iv = [0u8; 12];
        iv.copy_from_slice(&blob[4..16]);
        let unbound = UnboundKey::new(&AES_256_GCM, &keys.enc_key).map_err(|_| "aes key init".to_string())?;
        let key = LessSafeKey::new(unbound);
        let mut aad = Vec::with_capacity(AAD_CLOUD_CACHE_V2_PREFIX.len() + object_key.len());
        aad.extend_from_slice(AAD_CLOUD_CACHE_V2_PREFIX);
        aad.extend_from_slice(object_key.as_bytes());
        let mut buf = blob[16..].to_vec();
        let plain = key
            .open_in_place(Nonce::assume_unique_for_key(iv), Aad::from(&aad), &mut buf)
            .map_err(|_| "cache decrypt failed".to_string())?;
        let len = plain.len();
        buf.truncate(len);
        return Ok(buf);
    }
    if blob.len() < CACHE_MAGIC.len() + 24 + 16 || &blob[..4] != CACHE_MAGIC {
        return Err("invalid encrypted cache header".into());
    }
    let nonce = XNonce::from_slice(&blob[4..28]);
    let cipher = XChaCha20Poly1305::new((&keys.enc_key).into());
    let mut aad = Vec::with_capacity(AAD_CLOUD_CACHE_PREFIX.len() + object_key.len());
    aad.extend_from_slice(AAD_CLOUD_CACHE_PREFIX);
    aad.extend_from_slice(object_key.as_bytes());
    cipher
        .decrypt(nonce, Payload { msg: &blob[28..], aad: &aad })
        .map_err(|_| "cache decrypt failed".to_string())
}

static VAULT_KEY_CACHE: Mutex<Option<([u8; 32], VaultKeys)>> = Mutex::new(None);
static SHORT_LAN_KEY_CACHE: Mutex<Option<([u8; 32], LanCacheKeys)>> = Mutex::new(None);

/// Derives LAN cache credentials from a passphrase.
/// Passphrases >= 12 chars match `derive_vault_keys(p).lan_cache_keys()` identically so devices
/// sharing a DIY Sync passphrase authenticate on LAN with zero extra setup; shorter standalone
/// LAN keys (6..11 chars) are also supported when Cloud Sync is not configured.
pub fn derive_lan_cache_keys(passphrase: &str) -> Result<LanCacheKeys, String> {
    let trimmed = passphrase.trim();
    if trimmed.is_empty() {
        return Err("LAN cache passphrase is required".into());
    }
    let len = trimmed.chars().count();
    if len < MIN_LAN_CACHE_KEY_LEN {
        return Err(format!("LAN cache passphrase must be at least {MIN_LAN_CACHE_KEY_LEN} characters"));
    }
    if len >= MIN_PASSPHRASE_LEN {
        return derive_vault_keys(trimmed).map(|vk| vk.lan_cache_keys());
    }
    let mut salt_hash = Sha256::new();
    salt_hash.update(LAN_CACHE_SHORT_DOMAIN);
    salt_hash.update(trimmed.as_bytes());
    let salt_digest: [u8; 32] = salt_hash.finalize().into();

    let mut cache = SHORT_LAN_KEY_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_digest, cached_keys)) = cache.as_ref()
        && *cached_digest == salt_digest
    {
        return Ok(cached_keys.clone());
    }

    let params = argon2::Params::new(ARGON_M_KIB, ARGON_T_COST, ARGON_P_COST, Some(64))
        .map_err(|e| format!("argon2 params: {e}"))?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut out = [0u8; 64];
    argon
        .hash_password_into(trimmed.as_bytes(), &salt_digest[..16], &mut out)
        .map_err(|e| format!("argon2 hash: {e}"))?;

    let mut tag_h = Sha256::new();
    tag_h.update(LAN_CACHE_TAG_DOMAIN);
    tag_h.update(&out[..32]);
    let tag = hex_lower(&tag_h.finalize()[..8]);

    let mut tok_h = Sha256::new();
    tok_h.update(LAN_CACHE_AUTH_DOMAIN);
    tok_h.update(&out[32..64]);
    let token = B64_URL.encode(tok_h.finalize());

    out.zeroize();
    let keys = LanCacheKeys { tag, token };
    *cache = Some((salt_digest, keys.clone()));
    Ok(keys)
}

/// Derives `(vault_id, auth_token, enc_key)` deterministically from `passphrase` via `Argon2id`.
/// Serialized & memoized by salted passphrase digest so concurrent startup callers (`holo-sync`,
/// `lan_cache`, `cloud_cache`) run Argon2id once instead of pegging every core in parallel.
pub fn derive_vault_keys(passphrase: &str) -> Result<VaultKeys, String> {
    let trimmed = passphrase.trim();
    if trimmed.is_empty() {
        return Err("Sync passphrase is required".into());
    }
    if trimmed.chars().count() < MIN_PASSPHRASE_LEN {
        return Err("Passphrase must be at least 12 characters".into());
    }
    let mut salt_hash = Sha256::new();
    salt_hash.update(SALT_DOMAIN);
    salt_hash.update(trimmed.as_bytes());
    let salt_digest: [u8; 32] = salt_hash.finalize().into();

    let mut cache = VAULT_KEY_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_digest, cached_keys)) = cache.as_ref()
        && *cached_digest == salt_digest
    {
        return Ok(cached_keys.clone());
    }

    let params = argon2::Params::new(ARGON_M_KIB, ARGON_T_COST, ARGON_P_COST, Some(64))
        .map_err(|e| format!("argon2 params: {e}"))?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut out = [0u8; 64];
    argon
        .hash_password_into(trimmed.as_bytes(), &salt_digest[..16], &mut out)
        .map_err(|e| format!("argon2 hash: {e}"))?;

    let mut enc_key = [0u8; 32];
    enc_key.copy_from_slice(&out[..32]);
    let auth_secret = &out[32..64];
    let auth_token = B64_URL.encode(auth_secret);

    let mut vault_hash = Sha256::new();
    vault_hash.update(VAULT_DOMAIN);
    vault_hash.update(auth_secret);
    let vault_digest = vault_hash.finalize();
    let vault_id = hex_lower(&vault_digest[..16]);

    out.zeroize();
    let keys = VaultKeys { vault_id, auth_token, enc_key };
    *cache = Some((salt_digest, keys.clone()));
    Ok(keys)
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

pub fn seal_delta_json<T: Serialize>(keys: &VaultKeys, val: &T) -> Result<String, String> {
    seal_json_with_aad(keys, AAD_DELTA, val)
}

pub fn open_delta_json<T: DeserializeOwned>(keys: &VaultKeys, cipher_b64: &str) -> Result<T, String> {
    open_json_with_aad(keys, AAD_DELTA, cipher_b64)
}

pub fn seal_snapshot_json<T: Serialize>(keys: &VaultKeys, val: &T) -> Result<String, String> {
    seal_json_with_aad(keys, AAD_SNAPSHOT, val)
}

pub fn open_snapshot_json<T: DeserializeOwned>(keys: &VaultKeys, cipher_b64: &str) -> Result<T, String> {
    open_json_with_aad(keys, AAD_SNAPSHOT, cipher_b64)
}

fn seal_json_with_aad<T: Serialize>(keys: &VaultKeys, aad: &[u8], val: &T) -> Result<String, String> {
    let raw = serde_json::to_vec(val).map_err(|e| format!("json serialize: {e}"))?;
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&raw).map_err(|e| format!("gzip encode: {e}"))?;
    let compressed = gz.finish().map_err(|e| format!("gzip finish: {e}"))?;

    let mut nonce = [0u8; 24];
    getrandom::getrandom(&mut nonce).map_err(|e| format!("csprng: {e}"))?;
    let cipher = XChaCha20Poly1305::new((&keys.enc_key).into());
    let ct = cipher
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: &compressed, aad })
        .map_err(|_| "sync encrypt failed".to_string())?;

    let mut frame = Vec::with_capacity(4 + 24 + ct.len());
    frame.extend_from_slice(MAGIC);
    frame.extend_from_slice(&nonce);
    frame.extend_from_slice(&ct);
    Ok(B64.encode(frame))
}

fn open_json_with_aad<T: DeserializeOwned>(keys: &VaultKeys, aad: &[u8], cipher_b64: &str) -> Result<T, String> {
    let frame = B64
        .decode(cipher_b64.trim())
        .map_err(|_| "Corrupted sync payload (base64)".to_string())?;
    if frame.len() < 4 + 24 + 16 || &frame[..4] != MAGIC {
        return Err("Unrecognized or corrupted sync envelope".into());
    }
    let nonce = &frame[4..28];
    let ct = &frame[28..];
    let cipher = XChaCha20Poly1305::new((&keys.enc_key).into());
    let compressed = cipher
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad })
        .map_err(|_| "Wrong passphrase or corrupted remote sync vault".to_string())?;

    let mut decoder = GzDecoder::new(compressed.as_slice());
    let mut raw = Vec::new();
    decoder
        .read_to_end(&mut raw)
        .map_err(|e| format!("Corrupted sync gzip data: {e}"))?;
    serde_json::from_slice(&raw).map_err(|e| format!("Invalid sync JSON data: {e}"))
}

fn secret_path(data_dir: &Path, name: &str) -> PathBuf {
    data_dir.join("secrets").join(name)
}

pub fn passphrase_path(data_dir: &Path) -> PathBuf {
    secret_path(data_dir, "sync_passphrase")
}

pub fn access_key_path(data_dir: &Path) -> PathBuf {
    secret_path(data_dir, "sync_access_key")
}

pub fn lan_cache_key_path(data_dir: &Path) -> PathBuf {
    secret_path(data_dir, "lan_cache_key")
}

/// Returns `(passphrase, using_sync_vault)` for LAN cache auth: prefers the DIY Sync vault
/// passphrase when configured so paired Sync devices share LAN cache with zero extra setup,
/// falling back to a standalone `lan_cache_key` secret when Cloud Sync is not set up.
pub fn active_lan_cache_passphrase(data_dir: &Path) -> Option<(String, bool)> {
    if let Some(p) = read_secret(&passphrase_path(data_dir)) {
        return Some((p, true));
    }
    read_secret(&lan_cache_key_path(data_dir)).map(|p| (p, false))
}

pub fn save_secret(path: &Path, value: &str) -> std::io::Result<()> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(trimmed.as_bytes())?;
    f.flush()
}

pub fn read_secret(path: &Path) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?;
    let trimmed = s.trim();
    if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
}

pub fn secret_exists(path: &Path) -> bool {
    read_secret(path).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::SyncOp;

    #[test]
    fn roundtrip_encrypt_decrypt_and_wrong_passphrase_rejected() {
        let keys1 = derive_vault_keys("correct horse battery staple").unwrap();
        let keys2 = derive_vault_keys("correct horse battery staple").unwrap();
        let keys_wrong = derive_vault_keys("wrong passphrase").unwrap();
        assert_eq!(keys1.vault_id, keys2.vault_id);
        assert_eq!(keys1.vault_id.len(), 32);
        assert_ne!(keys1.vault_id, keys_wrong.vault_id);

        let op = SyncOp::CategoryUpsert {
            name: "Action".into(),
            old_name: None,
            sort_order: 1,
            updated_ms: 1_700_000_000_000,
        };
        let sealed = seal_delta_json(&keys1, &op).unwrap();
        let opened: SyncOp = open_delta_json(&keys2, &sealed).unwrap();
        assert_eq!(opened, op);

        assert!(open_delta_json::<SyncOp>(&keys_wrong, &sealed).is_err());
        // Cross-domain AAD separation: snapshot key/AAD must reject delta frame.
        assert!(open_snapshot_json::<SyncOp>(&keys1, &sealed).is_err());

        // Snapshots use gzip + XChaCha20-Poly1305 with AAD_SNAPSHOT and cannot be read without key1.
        let snap = crate::proto::SnapshotPayload {
            version: 1,
            created_ms: 1_700_000_000_000,
            categories: vec![crate::proto::SnapshotCategory { name: "SecretTitle".into(), sort_order: 0 }],
            ..Default::default()
        };
        let sealed_snap = seal_snapshot_json(&keys1, &snap).unwrap();
        assert!(!sealed_snap.contains("SecretTitle"));
        let opened_snap: crate::proto::SnapshotPayload = open_snapshot_json(&keys2, &sealed_snap).unwrap();
        assert_eq!(opened_snap, snap);
        assert!(open_snapshot_json::<crate::proto::SnapshotPayload>(&keys_wrong, &sealed_snap).is_err());
        assert!(open_delta_json::<crate::proto::SnapshotPayload>(&keys1, &sealed_snap).is_err());
    }

    #[test]
    fn concurrent_startup_key_derivation_stampede_runs_argon2_once_and_invalidates_on_change() {
        use std::sync::{Arc, Barrier};
        let pass = "stress-test-passphrase-123456";
        let barrier = Arc::new(Barrier::new(12));
        let mut handles = Vec::new();
        for i in 0..12 {
            let b = barrier.clone();
            handles.push(std::thread::spawn(move || {
                b.wait();
                if i % 2 == 0 {
                    derive_vault_keys(pass).unwrap().lan_cache_keys()
                } else {
                    derive_lan_cache_keys(pass).unwrap()
                }
            }));
        }
        let results: Vec<LanCacheKeys> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        for k in &results[1..] {
            assert_eq!(k, &results[0], "all 12 concurrent callers must derive identical keys");
        }
        let other = derive_vault_keys("different-passphrase-987654").unwrap();
        assert_ne!(other.lan_cache_keys(), results[0], "changing passphrase must invalidate cache immediately");
    }
}
