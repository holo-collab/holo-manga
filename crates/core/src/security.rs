//! Holo Security Vault (`Argon2id` + `XChaCha20-Poly1305`) for Private Library.
//!
//! Uses a random 256-bit Master Key (`VaultKey`) wrapped by an Argon2id-derived KEK
//! (matching `files-rs`, `gallery-rs`, and `video-rs`), so changing passwords or binding
//! Android Hardware TEE `BiometricPrompt` wraps the same Master Key seamlessly.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::db::MangaDb;

pub const VAULT_META_SETTING: &str = "private_vault_meta";
const WRAP_AAD: &[u8] = b"HMANGA-MK-WRAP-V1";
const CHECK_AAD: &[u8] = b"HMANGA-MK-CHECK-V1";
const CHECK_PLAIN: &[u8] = b"HOLO-MANGA-PRIVATE-OK";

/// 256-bit Master Key wiped automatically from RAM when dropped.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct VaultKey([u8; 32]);

impl std::fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultKey([REDACTED])")
    }
}

impl VaultKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn generate() -> Result<Self, String> {
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes).map_err(|e| format!("csprng failed: {e}"))?;
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VaultMeta {
    pub v: u32,
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub salt_b64: String,
    pub wrap_nonce_b64: String,
    pub wrapped_mk_b64: String,
    pub check_b64: String,
}

fn random_bytes(out: &mut [u8]) -> Result<(), String> {
    getrandom::getrandom(out).map_err(|e| format!("csprng failed: {e}"))
}

fn derive_kek(password: &str, salt: &[u8], m_cost_kib: u32, t_cost: u32, p_cost: u32) -> Result<VaultKey, String> {
    let params = argon2::Params::new(m_cost_kib, t_cost, p_cost, Some(32))
        .map_err(|e| format!("argon2 params: {e}"))?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut out = [0u8; 32];
    argon
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|e| format!("argon2 hash: {e}"))?;
    Ok(VaultKey(out))
}

fn seal_blob(key: &VaultKey, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = XChaCha20Poly1305::new(key.as_bytes().into());
    let mut nonce = [0u8; 24];
    random_bytes(&mut nonce)?;
    let ct = cipher
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: plaintext, aad })
        .map_err(|_| "aead encrypt failed".to_string())?;
    let mut out = Vec::with_capacity(24 + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn open_blob(key: &VaultKey, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, String> {
    if sealed.len() < 24 + 16 {
        return Err("Corrupted vault metadata".into());
    }
    let cipher = XChaCha20Poly1305::new(key.as_bytes().into());
    cipher
        .decrypt(
            XNonce::from_slice(&sealed[..24]),
            Payload { msg: &sealed[24..], aad },
        )
        .map_err(|_| "Wrong password or tampered key".to_string())
}

fn wrap_key(kek: &VaultKey, mk: &VaultKey) -> Result<([u8; 24], Vec<u8>), String> {
    let cipher = XChaCha20Poly1305::new(kek.as_bytes().into());
    let mut nonce = [0u8; 24];
    random_bytes(&mut nonce)?;
    let wrapped = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload { msg: mk.as_bytes(), aad: WRAP_AAD },
        )
        .map_err(|_| "key wrap failed".to_string())?;
    Ok((nonce, wrapped))
}

fn unwrap_key(kek: &VaultKey, nonce: &[u8; 24], wrapped: &[u8]) -> Result<VaultKey, String> {
    let cipher = XChaCha20Poly1305::new(kek.as_bytes().into());
    let mut plain = cipher
        .decrypt(
            XNonce::from_slice(nonce),
            Payload { msg: wrapped, aad: WRAP_AAD },
        )
        .map_err(|_| "Wrong password".to_string())?;
    if plain.len() != 32 {
        plain.zeroize();
        return Err("Invalid master key length".into());
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&plain);
    plain.zeroize();
    Ok(VaultKey(arr))
}

fn load_meta(db: &MangaDb) -> Option<VaultMeta> {
    let raw = db.get_setting(VAULT_META_SETTING)?;
    serde_json::from_str(&raw).ok()
}

fn save_meta(db: &MangaDb, meta: &VaultMeta) -> Result<(), String> {
    let raw = serde_json::to_string(meta).map_err(|e| e.to_string())?;
    db.set_setting(VAULT_META_SETTING, &raw)
        .map_err(|e| format!("Failed to save vault metadata: {e}"))
}

pub fn has_vault(db: &MangaDb) -> bool {
    load_meta(db).is_some()
}

/// Initializes a brand-new Private Library password & Master Key in SQLite settings.
pub fn setup_vault(db: &MangaDb, password: &str) -> Result<VaultKey, String> {
    if password.chars().count() < 4 {
        return Err("Password must be at least 4 characters".into());
    }
    let mk = VaultKey::generate()?;
    let (m_cost_kib, t_cost, p_cost) = (19456, 2, 1);
    let mut salt = [0u8; 16];
    random_bytes(&mut salt)?;
    let kek = derive_kek(password, &salt, m_cost_kib, t_cost, p_cost)?;
    let (wrap_nonce, wrapped_mk) = wrap_key(&kek, &mk)?;
    let check_blob = seal_blob(&mk, CHECK_AAD, CHECK_PLAIN)?;
    let meta = VaultMeta {
        v: 1,
        m_cost_kib,
        t_cost,
        p_cost,
        salt_b64: B64.encode(salt),
        wrap_nonce_b64: B64.encode(wrap_nonce),
        wrapped_mk_b64: B64.encode(wrapped_mk),
        check_b64: B64.encode(check_blob),
    };
    save_meta(db, &meta)?;
    Ok(mk)
}

/// Verifies `password` with Argon2id and unwraps/verifies the Master Key.
pub fn unlock_with_password(db: &MangaDb, password: &str) -> Result<VaultKey, String> {
    let meta = load_meta(db).ok_or_else(|| "Private Library password is not set up".to_string())?;
    let salt = B64.decode(&meta.salt_b64).map_err(|_| "Corrupt vault salt".to_string())?;
    let wrap_nonce_v = B64.decode(&meta.wrap_nonce_b64).map_err(|_| "Corrupt vault nonce".to_string())?;
    if wrap_nonce_v.len() != 24 {
        return Err("Corrupt vault nonce length".into());
    }
    let mut wrap_nonce = [0u8; 24];
    wrap_nonce.copy_from_slice(&wrap_nonce_v);
    let wrapped_mk = B64.decode(&meta.wrapped_mk_b64).map_err(|_| "Corrupt wrapped key".to_string())?;
    let check_blob = B64.decode(&meta.check_b64).map_err(|_| "Corrupt verification tag".to_string())?;

    let kek = derive_kek(password, &salt, meta.m_cost_kib, meta.t_cost, meta.p_cost)?;
    let mk = unwrap_key(&kek, &wrap_nonce, &wrapped_mk)?;
    let plain = open_blob(&mk, CHECK_AAD, &check_blob)?;
    if plain.as_slice() != CHECK_PLAIN {
        return Err("Vault integrity check failed".into());
    }
    Ok(mk)
}

/// Verifies a raw 32-byte Master Key (unsealed from Android Hardware TEE BiometricPrompt).
pub fn unlock_with_master_key(db: &MangaDb, key32: &[u8; 32]) -> Result<VaultKey, String> {
    let meta = load_meta(db).ok_or_else(|| "Private Library password is not set up".to_string())?;
    let check_blob = B64.decode(&meta.check_b64).map_err(|_| "Corrupt verification tag".to_string())?;
    let mk = VaultKey::from_bytes(*key32);
    let plain = open_blob(&mk, CHECK_AAD, &check_blob)
        .map_err(|_| "Biometric key no longer matches. Unlock with your password.".to_string())?;
    if plain.as_slice() != CHECK_PLAIN {
        return Err("Biometric key mismatch".into());
    }
    Ok(mk)
}

/// Re-wraps the existing Master Key with a new password after verifying `old_password`.
pub fn change_password(db: &MangaDb, old_password: &str, new_password: &str) -> Result<VaultKey, String> {
    if new_password.chars().count() < 4 {
        return Err("New password must be at least 4 characters".into());
    }
    let mk = unlock_with_password(db, old_password)?;
    let (m_cost_kib, t_cost, p_cost) = (19456, 2, 1);
    let mut salt = [0u8; 16];
    random_bytes(&mut salt)?;
    let kek = derive_kek(new_password, &salt, m_cost_kib, t_cost, p_cost)?;
    let (wrap_nonce, wrapped_mk) = wrap_key(&kek, &mk)?;
    let check_blob = seal_blob(&mk, CHECK_AAD, CHECK_PLAIN)?;
    let meta = VaultMeta {
        v: 1,
        m_cost_kib,
        t_cost,
        p_cost,
        salt_b64: B64.encode(salt),
        wrap_nonce_b64: B64.encode(wrap_nonce),
        wrapped_mk_b64: B64.encode(wrapped_mk),
        check_b64: B64.encode(check_blob),
    };
    save_meta(db, &meta)?;
    Ok(mk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_setup_unlock_biometric_and_change_password_work() {
        let db = MangaDb::open_in_memory().unwrap();
        assert!(!has_vault(&db));

        let mk1 = setup_vault(&db, "secret123").unwrap();
        assert!(has_vault(&db));

        assert!(unlock_with_password(&db, "wrong").is_err());
        let mk2 = unlock_with_password(&db, "secret123").unwrap();
        assert_eq!(mk1.as_bytes(), mk2.as_bytes());

        let mk_bio = unlock_with_master_key(&db, mk1.as_bytes()).unwrap();
        assert_eq!(mk1.as_bytes(), mk_bio.as_bytes());
        assert!(unlock_with_master_key(&db, &[7u8; 32]).is_err());

        let mk3 = change_password(&db, "secret123", "newpass456").unwrap();
        assert_eq!(mk1.as_bytes(), mk3.as_bytes());
        assert!(unlock_with_password(&db, "secret123").is_err());
        assert!(unlock_with_password(&db, "newpass456").is_ok());
    }
}
