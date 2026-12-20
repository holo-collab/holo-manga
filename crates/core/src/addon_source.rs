//! Where the optional add-on comes from, and how its list file is read and trusted. Both hosts
//! (phone and computer) use this one place: the source address and the public key below are the
//! only two lines a fork changes. Nothing here downloads anything; the hosts fetch the bytes and
//! hand them over.
//!
//! The list file `addon.json` sits in the source's latest release. A source may also offer its own
//! public key (`addon.pub`) and sign the list (`addon.json.sig`, Ed25519 over the exact bytes), the
//! way a Mihon repository carries a signing key: the app keeps the key it saw when the source was
//! added, and from then on the list must verify against it. There is no key of ours and nobody
//! is shut out. See addon-json-format.md for the exact format.

use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::Value;

/// THE SOURCE: a GitHub page as "owner/repo". A fork changes this one line.
#[cfg(not(feature = "appstore"))]
pub const ADDON_SOURCE: &str = "holo-collab/holo-torrentio";
#[cfg(feature = "appstore")]
pub const ADDON_SOURCE: &str = "";

/// The list file may be this big, and the add-on file this big.
pub const LIST_LIMIT: u64 = 64 * 1024;
pub const FILE_LIMIT: u64 = 64 * 1024 * 1024;

/// Said when a source that gave a key when it was added now signs with another one (or not at all).
pub const KEY_CHANGED: &str = "This page's add-on is signed by a different key than when you added it. Remove the page and add it again if you trust the change.";
/// Said when a source names a key but its list does not match it.
pub const KEY_MISMATCH: &str = "This page's add-on list does not match the key the page gave, so it was not installed.";
/// What the app asks once when a source is added. A very long name is cut in the middle so the box holds it.
pub fn add_question(source: &str) -> String {
    format!("Add-ons from {} run on your device. Add it?", shown_name(source))
}

/// The page's name as it is shown: whole, or (over 28 letters, which a line of the box holds on the narrowest phone)
/// cut in the middle with an ellipsis.
pub fn shown_name(source: &str) -> String {
    let c: Vec<char> = source.chars().collect();
    if c.len() <= 28 {
        return source.to_string();
    }
    format!("{}\u{2026}{}", c[..13].iter().collect::<String>(), c[c.len() - 14..].iter().collect::<String>())
}

/// This device's name in the list file.
pub const fn platform() -> &'static str {
    if cfg!(target_os = "android") {
        "android-arm64"
    } else if cfg!(windows) {
        "windows-x64"
    } else if cfg!(target_os = "macos") {
        "macos-arm64"
    } else {
        "linux-x64"
    }
}

/// Reads what a person typed as a GitHub page: "owner/repo" or a github.com address. Gives the
/// "owner/repo" form, or a plain sentence.
pub fn read_source(text: &str) -> Result<String, String> {
    let t = text.trim();
    let bad = || "That is not a GitHub page. Type it as owner/repo, or paste its github.com address.".to_string();
    let lower = t.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") { Some(&t[t.len() - r.len()..]) } else if lower.contains("://") { None } else { Some(t) };
    let rest = rest.ok_or_else(bad)?;
    let rest = {
        let l = rest.to_ascii_lowercase();
        if let Some(r) = l.strip_prefix("www.github.com/") {
            &rest[rest.len() - r.len()..]
        } else if let Some(r) = l.strip_prefix("github.com/") {
            &rest[rest.len() - r.len()..]
        } else {
            if t.len() != rest.len() {
                return Err(bad());
            }
            rest
        }
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let (owner, repo) = rest.split_once('/').ok_or_else(bad)?;
    let owner_ok = !owner.is_empty()
        && owner.len() <= 39
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && owner.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let repo_ok = !repo.is_empty() && repo.len() <= 100 && repo != "." && repo != ".." && repo.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if owner_ok && repo_ok { Ok(format!("{owner}/{repo}")) } else { Err(bad()) }
}

/// This source is the built-in one.
pub fn is_builtin(source: &str) -> bool {
    source.eq_ignore_ascii_case(ADDON_SOURCE)
}

pub fn list_url(source: &str) -> String {
    file_url(source, "addon.json")
}

pub fn sig_url(source: &str) -> String {
    file_url(source, "addon.json.sig")
}

pub fn pub_url(source: &str) -> String {
    file_url(source, "addon.pub")
}

pub fn file_url(source: &str, name: &str) -> String {
    format!("https://github.com/{source}/releases/latest/download/{name}")
}

/// One platform's file in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// The list file, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonList {
    pub version: String,
    pub files: Vec<(String, AddonFile)>,
}

impl AddonList {
    pub fn file_for(&self, platform: &str) -> Option<&AddonFile> {
        self.files.iter().find(|(p, _)| p == platform).map(|(_, f)| f)
    }
}

pub fn parse_list(bytes: &[u8]) -> Result<AddonList, String> {
    let bad = || "The add-on list from this page could not be read.".to_string();
    if bytes.len() as u64 > LIST_LIMIT {
        return Err("The add-on list from this page is too big.".into());
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|_| bad())?;
    let version = v.get("version").and_then(Value::as_str).ok_or_else(bad)?.to_string();
    let files = v.get("files").and_then(Value::as_object).ok_or_else(bad)?;
    let mut out = Vec::new();
    for (platform, f) in files {
        let name = f.get("name").and_then(Value::as_str).ok_or_else(bad)?;
        let size = f.get("size").and_then(Value::as_u64).ok_or_else(bad)?;
        let sha = f.get("sha256").and_then(Value::as_str).ok_or_else(bad)?;
        if size == 0 || size > FILE_LIMIT {
            return Err(format!("The add-on for {platform} is empty or bigger than 64 MB, so it was refused."));
        }
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let name_ok = !name.is_empty() && name.len() <= 128 && !name.contains("..") && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        if !name_ok {
            return Err("The add-on list names a file that is not allowed.".into());
        }
        out.push((platform.clone(), AddonFile { name: name.to_string(), size, sha256: sha.to_ascii_lowercase() }));
    }
    Ok(AddonList { version, files: out })
}

/// True when `sig` (base64 of 64 bytes) is a valid signature of `bytes` by `key` (base64, 32 bytes).
pub fn signature_ok(key: &str, bytes: &[u8], sig: &[u8]) -> bool {
    let engine = base64::engine::general_purpose::STANDARD;
    let Ok(key) = engine.decode(key.trim()) else { return false };
    let Ok(sig) = engine.decode(String::from_utf8_lossy(sig).trim()) else { return false };
    let (Ok(key), Ok(sig)) = (<[u8; 32]>::try_from(key.as_slice()), <[u8; 64]>::try_from(sig.as_slice())) else { return false };
    let Ok(key) = VerifyingKey::from_bytes(&key) else { return false };
    key.verify_strict(bytes, &Signature::from_bytes(&sig)).is_ok()
}

/// What a host got when it asked for a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fetched {
    Got(Vec<u8>),
    /// The page answered "not found".
    Missing,
    /// Anything else went wrong, with the sentence for the person.
    Failed(String),
}

/// What to download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// This file from the same release. `learn` is the key to remember for this source (empty: it
    /// offers none); None when the source was known already.
    List { file: AddonFile, version: String, learn: Option<String> },
    /// The built-in source has no list yet: use the pins that are in the app. TEMPORARY: remove
    /// with the old pins once the add-on's release carries a list.
    OldPins,
}

/// The keys the app remembers are one text: `owner/repo|key` entries joined by `;` (the key is
/// empty for a source that offered none).
pub fn key_for(keys: &str, source: &str) -> Option<String> {
    keys.split(';').filter_map(|e| e.split_once('|')).find(|(s, _)| s.eq_ignore_ascii_case(source)).map(|(_, k)| k.to_string())
}

pub fn with_key(keys: &str, source: &str, key: &str) -> String {
    let mut out = without_key(keys, source);
    if !out.is_empty() {
        out.push(';');
    }
    out.push_str(&format!("{source}|{key}"));
    out
}

pub fn without_key(keys: &str, source: &str) -> String {
    keys.split(';').filter(|e| e.contains('|') && !e.split_once('|').is_some_and(|(s, _)| s.eq_ignore_ascii_case(source))).collect::<Vec<_>>().join(";")
}

/// A key file's bytes as the key to keep (base64 of 32 bytes), or None.
pub fn read_key(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let key = text.trim();
    let raw = base64::engine::general_purpose::STANDARD.decode(key).ok()?;
    (raw.len() == 32).then(|| key.to_string())
}

/// The whole decision, from what the host fetched. `known` is what the app remembers of this
/// source's key (None: never seen; Some(""): it offered none). The host fetches `sig` only when
/// the list came and a key may apply, and `pubkey` only for a source never seen.
pub fn plan(source: &str, known: Option<&str>, platform: &str, list: Fetched, sig: Fetched, pubkey: Fetched) -> Result<Plan, String> {
    let list_bytes = match list {
        Fetched::Got(b) => b,
        Fetched::Missing if is_builtin(source) => return Ok(Plan::OldPins),
        Fetched::Missing => return Err("That page has no add-on list. Check the address.".into()),
        Fetched::Failed(e) => return Err(e),
    };
    // The key that applies: the one remembered, or (first time) the one the page offers now.
    let key = match known {
        Some(k) => k.to_string(),
        None => match pubkey {
            Fetched::Got(b) => read_key(&b).ok_or("The key this page gave could not be read, so its add-on was not installed.")?,
            Fetched::Missing => String::new(),
            Fetched::Failed(e) => return Err(e),
        },
    };
    if !key.is_empty() {
        let ok = matches!(&sig, Fetched::Got(s) if signature_ok(&key, &list_bytes, s));
        if !ok {
            return Err(if known.is_some() { KEY_CHANGED } else { KEY_MISMATCH }.to_string());
        }
    }
    let list = parse_list(&list_bytes)?;
    let file = list.file_for(platform).ok_or("This page has no add-on for this device.")?.clone();
    Ok(Plan::List { file, version: list.version, learn: known.is_none().then_some(key) })
}

/// The same decision for the phone, whose Kotlin side fetches the files: one line of JSON, either
/// `{"mode":"list","name","size","sha256","version","learn"}` (`learn` is the key to remember, ""
/// for none, null when the page is known), `{"mode":"old"}`, or `{"error":"..."}`.
pub fn plan_json(source: &str, keys: &str, platform: &str, list: Fetched, sig: Fetched, pubkey: Fetched) -> String {
    let known = key_for(keys, source);
    let v = match plan(source, known.as_deref(), platform, list, sig, pubkey) {
        Ok(Plan::OldPins) => serde_json::json!({"mode": "old"}),
        Ok(Plan::List { file, version, learn }) => serde_json::json!({"mode": "list", "name": file.name, "size": file.size, "sha256": file.sha256, "version": version, "learn": learn}),
        Err(e) => serde_json::json!({"error": e}),
    };
    v.to_string()
}

/// What the app knows of the add-on that is installed: the version its list gave (empty when it
/// was installed before versions were kept, or the old way), and its size and sum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    pub size: u64,
    pub sha256: String,
}

/// The numbers of a version ("v0.10.1" gives 0, 10, 1), or None when it is not made of numbers.
fn version_numbers(v: &str) -> Option<Vec<u64>> {
    let v = v.trim();
    let v = v.strip_prefix(['v', 'V']).unwrap_or(v);
    v.split('.').map(|p| p.parse::<u64>().ok()).collect()
}

/// True when `new` is a later version than `old`. Versions made of numbers compare number by
/// number (1.0 and 1.0.0 are the same); any others count as later when they differ.
pub fn version_newer(new: &str, old: &str) -> bool {
    match (version_numbers(new), version_numbers(old)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => new.trim() != old.trim(),
    }
}

/// The version to offer as an update, or None. With the installed version known, only a later one is
/// offered. Without it (an add-on installed before versions were kept) a different size or sum
/// for this device is the sign.
pub fn update_offer(list_version: &str, file: &AddonFile, installed: &Installed) -> Option<String> {
    let newer = if installed.version.trim().is_empty() {
        file.size != installed.size || !file.sha256.eq_ignore_ascii_case(&installed.sha256)
    } else {
        version_newer(list_version, &installed.version)
    };
    newer.then(|| list_version.to_string())
}

/// The check for an update, from what the host fetched: one line of JSON, `{"update":"<version>"}`,
/// `{}` when there is none, or `{"error":"..."}` when the list could not be used (the host and the
/// page stay quiet about that). Reads the list exactly as a download does.
pub fn check_json(source: &str, keys: &str, platform: &str, list: Fetched, sig: Fetched, pubkey: Fetched, installed: &Installed) -> String {
    let known = key_for(keys, source);
    let v = match plan(source, known.as_deref(), platform, list, sig, pubkey) {
        Ok(Plan::List { file, version, .. }) => match update_offer(&version, &file, installed) {
            Some(v) => serde_json::json!({"update": v}),
            None => serde_json::json!({}),
        },
        Ok(Plan::OldPins) => serde_json::json!({"error": "The page has no list yet."}),
        Err(e) => serde_json::json!({"error": e}),
    };
    v.to_string()
}

#[cfg(test)]
#[path = "addon_source_tests.rs"]
mod tests;
