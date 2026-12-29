//! Reads Mihon and Aniyomi extension repo lists: the older `index.min.json` and the
//! gzipped protobuf `index.pb` that Keiyoushi now serves. Follows the phone app's
//! `ExtensionHost.fetchRepoIndex`, so both apps list a repo the same way.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Read;
use std::time::Duration;

/// One extension in a repo, with the same fields as manga-core's `RepoExtension`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoEntry {
    pub name: String,
    pub pkg: String,
    /// A file name inside `<repo>/apk/`, or a full address.
    pub apk: String,
    pub lang: String,
    pub code: i64,
    pub version: String,
    pub nsfw: i32,
    #[serde(default)]
    pub cloudflare: bool,
    pub repo_base_url: String,
    pub installed_code: i64,
    pub source_ids: Vec<i64>,
    /// 0 manga, 1 anime.
    pub kind: i32,
}

/// The index to fetch for a repo address, and the base its APK names are relative to.
/// A bare repo address means its `index.pb`.
pub fn index_url(repo_url: &str) -> (String, String) {
    let clean = repo_url.trim().trim_end_matches('/');
    let url = if clean.ends_with(".pb") || clean.ends_with(".json") { clean.to_string() } else { format!("{clean}/index.pb") };
    let base = url.rsplit_once('/').map_or(String::new(), |(b, _)| b.to_string());
    (url, base)
}

/// Where to download an extension from.
pub fn apk_url(e: &RepoEntry) -> String {
    if e.apk.starts_with("http://") || e.apk.starts_with("https://") {
        e.apk.clone()
    } else {
        format!("{}/apk/{}", e.repo_base_url.trim_end_matches('/'), e.apk)
    }
}

fn clean_name(name: &str) -> String {
    name.trim_start_matches("Tachiyomi: ").trim_start_matches("Aniyomi: ").to_string()
}

fn kind_of(pkg: &str) -> i32 {
    i32::from(pkg.contains(".animeextension."))
}

/// Keiyoushi answers old apps' `index.min.json` with a one-entry "Outdated App" list.
pub fn is_outdated_stub(bytes: &[u8]) -> bool {
    let Ok(Value::Array(list)) = serde_json::from_slice::<Value>(bytes) else { return false };
    list.len() <= 3 && String::from_utf8_lossy(bytes).to_lowercase().contains("outdated app")
}

/// Reads an `index.min.json`. Torrent anime extensions are left out, as on the phone.
pub fn parse_json(bytes: &[u8], base: &str) -> Result<Vec<RepoEntry>, String> {
    let list: Vec<Value> = serde_json::from_slice(bytes).map_err(|e| format!("the repo list isn't readable: {e}"))?;
    Ok(list
        .iter()
        .filter(|o| o["torrent"].as_i64() != Some(1))
        .map(|o| {
            let text = |k: &str| o[k].as_str().unwrap_or_default().to_string();
            let pkg = text("pkg");
            RepoEntry {
                name: clean_name(&text("name")),
                kind: kind_of(&pkg),
                apk: text("apk"),
                lang: text("lang"),
                code: o["code"].as_i64().unwrap_or(0),
                version: text("version"),
                nsfw: o["nsfw"].as_i64().unwrap_or(0) as i32,
                cloudflare: o["cloudflare"]
                    .as_bool()
                    .or_else(|| o["cloudflare"].as_i64().map(|n| n != 0))
                    .unwrap_or(false),
                repo_base_url: base.to_string(),
                installed_code: 0,
                source_ids: o["sources"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s["id"].as_str().and_then(|v| v.parse().ok()).or_else(|| s["id"].as_i64()))
                    .collect(),
                pkg,
            }
        })
        .collect())
}

/// One protobuf field: its number and either a whole number or a byte range.
enum Field<'a> {
    Int(u64),
    Bytes(&'a [u8]),
    Other,
}

fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*at)?;
        *at += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// The fields of one protobuf message, stopping quietly at anything cut off.
fn fields(b: &[u8]) -> Vec<(u64, Field<'_>)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let Some(tag) = varint(b, &mut at) else { break };
        let field = match tag & 7 {
            0 => match varint(b, &mut at) {
                Some(v) => Field::Int(v),
                None => break,
            },
            1 | 5 => {
                let n = if tag & 7 == 1 { 8 } else { 4 };
                if at + n > b.len() {
                    break;
                }
                at += n;
                Field::Other
            }
            2 => {
                let Some(len) = varint(b, &mut at) else { break };
                let Some(end) = at.checked_add(len as usize).filter(|e| *e <= b.len()) else { break };
                let f = Field::Bytes(&b[at..end]);
                at = end;
                f
            }
            _ => break,
        };
        out.push((tag >> 3, field));
    }
    out
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Reads an `index.pb` (gzipped or not). Field 101 holds the extensions: 1 name, 2 package,
/// 3 downloads {1 APK address}, 5 code, 6 version, 7 rating (3 = adult), 8 sources {1 id, 3 language}.
pub fn parse_pb(bytes: &[u8], base: &str) -> Result<Vec<RepoEntry>, String> {
    let data = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(bytes).read_to_end(&mut out).map_err(|e| format!("the repo list isn't readable: {e}"))?;
        out
    } else {
        bytes.to_vec()
    };
    let mut out = Vec::new();
    for (n, f) in fields(&data) {
        let (101, Field::Bytes(list)) = (n, f) else { continue };
        for (n, f) in fields(list) {
            let (1, Field::Bytes(ext)) = (n, f) else { continue };
            let mut e = RepoEntry { repo_base_url: base.to_string(), ..Default::default() };
            let mut rating = 1;
            let mut langs = BTreeSet::new();
            let mut lang_order = Vec::new();
            for (n, f) in fields(ext) {
                match (n, f) {
                    (1, Field::Bytes(b)) => e.name = clean_name(&text(b)),
                    (2, Field::Bytes(b)) => e.pkg = text(b),
                    (3, Field::Bytes(b)) => {
                        for (n, f) in fields(b) {
                            if let (1, Field::Bytes(u)) = (n, f) {
                                e.apk = text(u);
                            }
                        }
                    }
                    (5, Field::Int(v)) => e.code = v as i64,
                    (6, Field::Bytes(b)) => e.version = text(b),
                    (7, Field::Int(v)) => rating = v,
                    (8, Field::Bytes(b)) => {
                        for (n, f) in fields(b) {
                            match (n, f) {
                                (1, Field::Int(id)) if id != 0 => e.source_ids.push(id as i64),
                                (3, Field::Bytes(l)) => {
                                    if langs.insert(text(l)) {
                                        lang_order.push(text(l));
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            if e.pkg.is_empty() || e.apk.is_empty() {
                continue;
            }
            e.lang = match lang_order.len() {
                0 => "all".into(),
                1 => lang_order[0].clone(),
                _ if langs.contains("all") => "all".into(),
                _ if langs.contains("en") => "en".into(),
                _ => lang_order[0].clone(),
            };
            e.nsfw = i32::from(rating >= 3);
            e.kind = kind_of(&e.pkg);
            out.push(e);
        }
    }
    Ok(out)
}

fn download(url: &str, limit: Duration) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(limit)).build().into();
    let mut resp = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    resp.body_mut().with_config().limit(64 << 20).read_to_vec().map_err(|e| format!("{url}: {e}"))
}

/// A list's `repo.json` (its name, website and signing key), as text.
pub fn fetch_meta(meta_url: &str) -> Result<String, String> {
    String::from_utf8(download(meta_url, Duration::from_secs(20))?).map_err(|e| e.to_string())
}

/// Downloads and reads a repo's extension list. Falls back from `index.pb` to
/// `index.min.json`, and from Keiyoushi's "Outdated App" stub to `index.pb`.
pub fn fetch(repo_url: &str) -> Result<Vec<RepoEntry>, String> {
    let limit = Duration::from_secs(30);
    let (url, base) = index_url(repo_url);
    let bytes = match download(&url, limit) {
        Ok(b) => b,
        Err(_) if url.ends_with("/index.pb") => download(&format!("{base}/index.min.json"), limit)?,
        Err(e) => return Err(e),
    };
    if url.ends_with(".pb") || bytes.starts_with(&[0x1f, 0x8b]) {
        return parse_pb(&bytes, &base);
    }
    if is_outdated_stub(&bytes) {
        return parse_pb(&download(&format!("{base}/index.pb"), limit)?, &base);
    }
    parse_json(&bytes, &base)
}
