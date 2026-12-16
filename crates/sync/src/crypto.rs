//! Client-side zero-knowledge encryption (`Argon2id` + `XChaCha20-Poly1305` + gzip) and local secret files.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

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
const AAD_DELTA: &[u8] = b"HOLO-SYNC-V1:DELTA";
const AAD_SNAPSHOT: &[u8] = b"HOLO-SYNC-V1:SNAPSHOT";
const MAGIC: &[u8; 4] = b"HSY1";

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

/// Derives `(vault_id, auth_token, enc_key)` deterministically from `passphrase` via `Argon2id`.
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
    let salt_digest = salt_hash.finalize();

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
    Ok(VaultKeys { vault_id, auth_token, enc_key })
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
}
