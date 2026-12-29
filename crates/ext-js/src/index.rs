//! The list of converted extensions an app can install from: one JSON file.
//!
//! ```json
//! {
//!   "format": "holo-wasm-extensions",
//!   "version": 1,
//!   "name": "A list",
//!   "extensions": [{
//!     "name": "MangaDex",
//!     "pkg": "eu.kanade.tachiyomi.extension.all.mangadex",
//!     "version": "1.4.200",
//!     "code": 200,
//!     "lang": "all",
//!     "nsfw": 1,
//!     "module": "mangadex.wasm",
//!     "sha256": "<64 hex digits of the module file>",
//!     "size": 9000000,
//!     "icon": "icon/mangadex.png",
//!     "encoding": "gzip",
//!     "unpacked_sha256": "<64 hex digits of the module after unpacking>",
//!     "unpacked_size": 21000000,
//!     "runtime": 2,
//!     "build": "exnref",
//!     "sources": [{"id": "2499283573021220255", "name": "MangaDex", "lang": "en"}]
//!   }]
//! }
//! ```
//!
//! `sha256` and `size` always describe the file at the `module` address exactly as the server sends it (for a
//! gzip-packed module the packed file), so the download can be checked while it arrives. A packed module is
//! recognised by its first two bytes (1f 8b; a module itself starts with 00 61 73 6d). The app unpacks it, refuses
//! more than the module size limit, and when `unpacked_sha256` / `unpacked_size` are given checks the unpacked
//! module against them too. `encoding` is a note for readers of the list ("gzip"); the bytes decide.
//!
//! Required: format, extensions, and for each: name, pkg, version, lang, module, sha256, size.
//! `module` and `icon` are full addresses or relative to the list file's folder. `runtime` is the
//! command set the module answers (see `engine`); `build` how its exceptions are encoded (this
//! app's interpreter runs "exnref"). Source ids are strings because they do not fit in a
//! JavaScript number; plain numbers are read too.

use serde::{Deserialize, Deserializer, Serialize};

pub const FORMAT: &str = "holo-wasm-extensions";
/// The oldest command set this app runs (a module's `version` must be at least this).
pub const RUNTIME: u32 = 2;
/// The newest it knows: 3 adds `filters`, `settings`, `setsetting` and filters in `search`; 4 lets a
/// module send scripts to the app (`holo.js_eval`, see `js`); 5 adds host-side `Bitmap` / `Canvas`
/// image codec (`holo.img`, see `img`).
pub const MAX_RUNTIME: u32 = 5;
/// Retired legacy WebAssembly exception build tag (retained so older repos without `"build": "jsc"` are rejected cleanly).
pub const BUILD: &str = "exnref";
/// JavaScript bundle target run through QuickJS / Apple JavaScriptCore.
pub const BUILD_JSC: &str = "jsc";
/// LNReader v3.0.0 CommonJS plugin bundle (wrapped with Holo's JS adapter on download).
pub const BUILD_LNREADER: &str = "lnreader";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexSource {
    #[serde(deserialize_with = "id_from_any")]
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub lang: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub pkg: String,
    pub version: String,
    #[serde(default)]
    pub code: i64,
    pub lang: String,
    #[serde(default)]
    pub nsfw: i32,
    /// Optional repo-provided hint that this site is gated by Cloudflare.
    #[serde(default)]
    pub cloudflare: bool,
    /// `anime` for a list of anime sources, `novel` for LNReader sources (absent: manga).
    #[serde(default)]
    pub kind: String,
    /// Optional upstream site URL (used by LNReader plugins for Referer / relative URLs).
    #[serde(default)]
    pub site: String,
    /// The module's address (made absolute when read).
    pub module: String,
    pub sha256: String,
    pub size: u64,
    /// "gzip" when the file at `module` is gzip-packed (informational: the file's first bytes decide).
    #[serde(default)]
    pub encoding: String,
    /// Checksum and size of the module after unpacking (empty / 0: not given).
    #[serde(default)]
    pub unpacked_sha256: String,
    #[serde(default)]
    pub unpacked_size: u64,
    #[serde(default)]
    pub icon: String,
    #[serde(default = "runtime_one")]
    pub runtime: u32,
    #[serde(default = "build_default")]
    pub build: String,
    #[serde(default)]
    pub sources: Vec<IndexSource>,
    /// The list it came from (filled in when read).
    #[serde(default)]
    pub list: String,
}

fn runtime_one() -> u32 {
    1
}

pub(crate) fn build_default() -> String {
    BUILD.into()
}

fn id_from_any<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        Text(String),
        Num(i64),
        Big(u64),
    }
    match Id::deserialize(d)? {
        Id::Text(s) => s.trim().parse::<i64>().or_else(|_| s.trim().parse::<u64>().map(|u| u as i64)).map_err(serde::de::Error::custom),
        Id::Num(n) => Ok(n),
        Id::Big(u) => Ok(u as i64),
    }
}

#[derive(Debug, Deserialize)]
struct Index {
    format: String,
    #[serde(default)]
    version: u32,
    extensions: Vec<serde_json::Value>,
}

/// Whether [bytes] look like an LNReader v3.0.0 `plugins.min.json` repository manifest.
pub fn is_lnreader_index(bytes: &[u8]) -> bool {
    let Ok(serde_json::Value::Array(arr)) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return false;
    };
    let Some(first) = arr.first().and_then(|v| v.as_object()) else {
        return false;
    };
    if first.contains_key("pkg") || first.contains_key("apk") {
        return false;
    }
    ["id", "name", "site", "lang", "version", "url"]
        .iter()
        .all(|k| first.get(*k).is_some_and(|v| v.is_string()))
}

/// Whether [bytes] look like a Holo converted extension list OR an LNReader plugin manifest.
pub fn is_index(bytes: &[u8]) -> bool {
    if is_lnreader_index(bytes) {
        return true;
    }
    serde_json::from_slice::<serde_json::Value>(bytes).ok().is_some_and(|v| v["format"].as_str() == Some(FORMAT))
}

/// Deterministic positive 63-bit source id for an LNReader plugin id.
pub fn lnreader_source_id(plugin_id: &str) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in b"lnreader:".iter().chain(plugin_id.trim().as_bytes()) {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    ((h & 0x7fff_ffff_ffff_ffff) as i64).max(1)
}

fn lnreader_lang_code(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '\u{200E}'
                    | '\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{FEFF}'
            )
        })
        .collect();
    let t = cleaned.trim();
    let lower = t.to_ascii_lowercase();
    match lower.as_str() {
        "english" | "en" => "en".into(),
        "indonesian" | "bahasa indonesia" | "id" => "id".into(),
        "japanese" | "ja" => "ja".into(),
        "chinese" | "zh" | "zh-cn" | "zh-tw" => "zh".into(),
        "korean" | "ko" => "ko".into(),
        "spanish" | "español" | "espanol" | "es" => "es".into(),
        "french" | "français" | "francais" | "fr" => "fr".into(),
        "russian" | "русский" | "ru" => "ru".into(),
        "ukrainian" | "українська" | "uk" => "uk".into(),
        "vietnamese" | "tiếng việt" | "tieng viet" | "vi" => "vi".into(),
        "arabic" | "العربية" | "ar" => "ar".into(),
        "portuguese" | "português" | "portugues" | "pt" | "pt-br" => "pt".into(),
        "german" | "deutsch" | "de" => "de".into(),
        "turkish" | "türkçe" | "turkce" | "tr" => "tr".into(),
        "thai" | "ไทย" | "th" => "th".into(),
        "polish" | "polski" | "pl" => "pl".into(),
        "bengali" | "bangla" | "বাংলা" | "bn" => "bn".into(),
        "italian" | "italiano" | "it" => "it".into(),
        "malay" | "bahasa melayu" | "ms" => "ms".into(),
        "multi" | "all" => "all".into(),
        _ if t == "日本語" => "ja".into(),
        _ if t.starts_with("中文") || t.contains("汉语") || t.contains("漢語") => "zh".into(),
        _ if t.contains("한국어") || t.contains("조선말") => "ko".into(),
        _ if t == "Русский" => "ru".into(),
        _ if t == "Українська" => "uk".into(),
        _ if t == "العربية" => "ar".into(),
        _ if t == "ไทย" => "th".into(),
        _ if t == "বাংলা" => "bn".into(),
        other => other.to_string(),
    }
}

/// Percent-encodes unsafe characters in a URL's path (such as `[`, `]`, spaces, and non-ASCII
/// UTF-8 characters found in LNReader multisrc filenames like `AllNovel[readnovelfull].js`) so
/// strict RFC 3986 HTTP clients (`ureq` / `http::Uri`) accept them cleanly.
pub fn percent_encode_url_path(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_string();
    };
    let after_scheme = scheme_end + 3;
    let Some(path_rel) = url[after_scheme..].find('/') else {
        return url.to_string();
    };
    let path_start = after_scheme + path_rel;
    let path_end = url[path_start..]
        .find(['?', '#'])
        .map(|i| path_start + i)
        .unwrap_or(url.len());
    let path = &url[path_start..path_end];
    let needs_enc = path.bytes().any(|b| {
        b <= 0x20 || b >= 0x7F || matches!(b, b'[' | b']' | b'{' | b'}' | b'<' | b'>' | b'"' | b'^' | b'`' | b'\\' | b'|')
    });
    if !needs_enc {
        return url.to_string();
    }
    let mut out = String::with_capacity(url.len() + 16);
    out.push_str(&url[..path_start]);
    for &b in path.as_bytes() {
        let unsafe_byte = b <= 0x20
            || b >= 0x7F
            || matches!(b, b'[' | b']' | b'{' | b'}' | b'<' | b'>' | b'"' | b'^' | b'`' | b'\\' | b'|');
        if unsafe_byte {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        } else {
            out.push(b as char);
        }
    }
    out.push_str(&url[path_end..]);
    out
}

fn lnreader_version_code(ver: &str) -> i64 {
    let mut parts = ver
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['.', '-', '+'])
        .filter_map(|p| p.parse::<i64>().ok());
    let major = parts.next().unwrap_or(0).clamp(0, 999);
    let minor = parts.next().unwrap_or(0).clamp(0, 999);
    let patch = parts.next().unwrap_or(0).clamp(0, 999);
    (major * 1_000_000 + minor * 1_000 + patch).max(1)
}

fn lnreader_absolute(list_url: &str, base: &str, addr: &str) -> String {
    let trimmed = addr.trim();
    if trimmed.is_empty() || trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return percent_encode_url_path(trimmed);
    }
    let rel = trimmed.trim_start_matches("./").trim_start_matches('/');
    if (rel.starts_with("dist/") || rel.starts_with("plugins/") || rel.starts_with(".dist/"))
        && let Some((parent, _)) = list_url.split_once("/.dist/")
    {
        return percent_encode_url_path(&format!("{}/{}", parent.trim_end_matches('/'), rel));
    }
    percent_encode_url_path(&absolute(base, trimmed))
}

fn parse_lnreader(bytes: &[u8], list_url: &str) -> Result<Vec<Entry>, String> {
    let arr: Vec<serde_json::Value> = serde_json::from_slice(bytes).map_err(|e| format!("the list isn't readable: {e}"))?;
    let base = base_of(list_url);
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        let Some(obj) = v.as_object() else { continue };
        let str_of = |k: &str| obj.get(k).and_then(|x| x.as_str()).map(str::trim).unwrap_or("");
        let id = str_of("id");
        let name = str_of("name");
        let version = str_of("version");
        let lang_raw = str_of("lang");
        let url = str_of("url");
        let icon = str_of("iconUrl");
        let site = str_of("site");
        if id.is_empty() || name.is_empty() || url.is_empty() {
            continue;
        }
        let lang = lnreader_lang_code(lang_raw);
        let source_id = lnreader_source_id(id);
        out.push(Entry {
            name: name.to_string(),
            pkg: format!("lnreader.{id}"),
            version: if version.is_empty() { "1.0.0".into() } else { version.to_string() },
            code: lnreader_version_code(version),
            lang: lang.clone(),
            nsfw: 0,
            cloudflare: obj
                .get("cloudflare")
                .and_then(|x| x.as_bool().or_else(|| x.as_i64().map(|n| n != 0)))
                .unwrap_or(false),
            kind: "novel".into(),
            site: site.to_string(),
            module: lnreader_absolute(list_url, &base, url),
            sha256: String::new(),
            size: 0,
            encoding: String::new(),
            unpacked_sha256: String::new(),
            unpacked_size: 0,
            icon: lnreader_absolute(list_url, &base, icon),
            runtime: 3,
            build: BUILD_LNREADER.into(),
            sources: vec![IndexSource {
                id: source_id,
                name: if site.is_empty() { name.to_string() } else { name.to_string() },
                lang,
            }],
            list: list_url.to_string(),
        });
    }
    Ok(out)
}

/// The folder a list file is in: where its relative addresses start.
pub fn base_of(list_url: &str) -> String {
    let clean = list_url.trim().split(['?', '#']).next().unwrap_or("");
    match clean.rsplit_once('/') {
        Some((base, last)) if last.contains('.') && !base.ends_with(':') && !base.ends_with('/') => base.to_string(),
        _ => clean.trim_end_matches('/').to_string(),
    }
}

/// The host part of an address: after any `user@`, before the port, path, query or fragment.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or("", |x| x.1);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or("").to_string(),
        None => host.split(':').next().unwrap_or("").to_string(),
    }
}

/// Whether the extension traffic may use [url]: an https address, or one on this very device
/// (a list served locally). Over plain http the checksum a list gives proves nothing, because
/// whoever can change the module on the way can change the list too.
pub fn secure(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        return Ok(());
    }
    let local = url.starts_with("http://") && matches!(host_of(url).to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1");
    if local { Ok(()) } else { Err(format!("{url}: extensions are only taken from https addresses")) }
}

fn absolute(base: &str, addr: &str) -> String {
    if addr.is_empty() || addr.starts_with("http://") || addr.starts_with("https://") {
        addr.to_string()
    } else {
        format!("{}/{}", base.trim_end_matches('/'), addr.trim_start_matches("./").trim_start_matches('/'))
    }
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Reads a list fetched from [list_url]. An entry that is incomplete is left out (and logged); a
/// file that is not such a list at all is an error.
pub fn parse(bytes: &[u8], list_url: &str) -> Result<Vec<Entry>, String> {
    if is_lnreader_index(bytes) {
        return parse_lnreader(bytes, list_url);
    }
    let index: Index = serde_json::from_slice(bytes).map_err(|e| format!("the list isn't readable: {e}"))?;
    if index.format != FORMAT {
        return Err("the list isn't a list of converted extensions".into());
    }
    if index.version > 1 {
        return Err("the list needs a newer version of the app".into());
    }
    let base = base_of(list_url);
    let mut out = Vec::new();
    for v in index.extensions {
        let mut e: Entry = match serde_json::from_value(v.clone()) {
            Ok(e) => e,
            Err(err) => {
                log::warn!("list {list_url}: an entry was left out ({err}): {}", v["pkg"]);
                continue;
            }
        };
        if e.pkg.is_empty() || e.module.is_empty() || !is_hex64(&e.sha256) || e.size == 0 {
            log::warn!("list {list_url}: {} was left out: no module, size or checksum", e.pkg);
            continue;
        }
        e.sha256 = e.sha256.to_ascii_lowercase();
        e.unpacked_sha256 = e.unpacked_sha256.to_ascii_lowercase();
        e.module = absolute(&base, &e.module);
        e.icon = absolute(&base, &e.icon);
        e.list = list_url.to_string();
        out.push(e);
    }
    Ok(out)
}

/// Downloads [url]; the list's entries if it is a list of converted extensions, None if it is
/// some other kind of file (a Mihon repo's list, say).
pub fn fetch(url: &str) -> Result<Option<Vec<Entry>>, String> {
    secure(url)?;
    let agent: ureq::Agent = holo_securedns::with_lookup(ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).https_only(url.starts_with("https://")));
    let mut resp = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let bytes = resp.body_mut().with_config().limit(16 << 20).read_to_vec().map_err(|e| format!("{url}: {e}"))?;
    if !is_index(&bytes) {
        return Ok(None);
    }
    parse(&bytes, url).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789ABCDEF";

    fn list(ext: &str) -> Vec<u8> {
        format!(r#"{{"format":"holo-wasm-extensions","version":1,"name":"t","extensions":[{ext}]}}"#).into_bytes()
    }

    #[test]
    fn an_entry_reads_with_its_addresses_made_whole() {
        let b = list(&format!(
            r#"{{"name":"MangaDex","pkg":"p.md","version":"1.4.2","code":7,"lang":"all","nsfw":1,"module":"m/md.wasm","sha256":"{SHA}","size":10,
            "icon":"https://i.example/md.png","sources":[{{"id":"6404943692147160087","name":"MangaDex","lang":"all"}},{{"id":-5,"lang":"en"}}]}}"#
        ));
        assert!(is_index(&b));
        let e = &parse(&b, "http://127.0.0.1:8000/lists/index.json").unwrap()[0];
        assert_eq!(e.module, "http://127.0.0.1:8000/lists/m/md.wasm");
        assert_eq!(e.icon, "https://i.example/md.png");
        assert_eq!((e.code, e.nsfw, e.size, e.runtime, e.build.as_str()), (7, 1, 10, 1, "exnref"));
        assert_eq!(e.sha256, SHA.to_ascii_lowercase());
        assert_eq!(e.sources.iter().map(|s| s.id).collect::<Vec<_>>(), vec![6404943692147160087, -5]);
        assert_eq!(e.list, "http://127.0.0.1:8000/lists/index.json");
    }

    #[test]
    fn incomplete_entries_are_left_out_and_other_files_refused() {
        let b = list(&format!(
            r#"{{"name":"A","pkg":"a","version":"1","lang":"en","module":"a.wasm","sha256":"short","size":1}},
               {{"name":"B","pkg":"b","version":"1","lang":"en","module":"b.wasm","sha256":"{SHA}","size":0}},
               {{"name":"C","pkg":"c","version":"1","lang":"en","module":"c.wasm","sha256":"{SHA}","size":3}},
               {{"name":"D"}}"#
        ));
        let got = parse(&b, "https://x.example/index.json").unwrap();
        assert_eq!(got.iter().map(|e| e.pkg.as_str()).collect::<Vec<_>>(), vec!["c"]);
        assert!(!is_index(b"[{\"pkg\":\"mihon\"}]"));
        assert!(parse(b"[]", "https://x.example/index.min.json").is_err());
        assert!(parse(br#"{"format":"holo-wasm-extensions","version":9,"extensions":[]}"#, "u").is_err());
    }

    #[test]
    fn the_base_is_the_list_files_folder() {
        assert_eq!(base_of("http://127.0.0.1:8000/index.json"), "http://127.0.0.1:8000");
        assert_eq!(base_of("https://a.example/x/"), "https://a.example/x");
        assert_eq!(base_of("https://a.example/x/list.json?v=2"), "https://a.example/x");
    }

    #[test]
    fn lnreader_plugins_min_json_is_auto_detected_and_parsed() {
        let bytes = br#"[
            {
                "id": "royalroad",
                "name": "Royal Road",
                "site": "https://www.royalroad.com/",
                "lang": "English",
                "version": "1.2.3",
                "url": "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/public/static/en/royalroad/royalroad.js",
                "iconUrl": "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/public/static/src/en/royalroad/icon.png"
            },
            {
                "id": "baca-id",
                "name": "Baca Light Novel",
                "site": "https://bacalightnovel.co/",
                "lang": "Bahasa Indonesia",
                "version": "2.0.1",
                "url": "dist/id/baca.js",
                "iconUrl": "icons/baca.png"
            }
        ]"#;
        assert!(is_lnreader_index(bytes));
        assert!(is_index(bytes));
        let entries = parse(bytes, "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/.dist/plugins.min.json").unwrap();
        assert_eq!(entries.len(), 2);
        let rr = &entries[0];
        assert_eq!(rr.pkg, "lnreader.royalroad");
        assert_eq!(rr.lang, "en");
        assert_eq!(rr.kind, "novel");
        assert_eq!(rr.build, BUILD_LNREADER);
        assert_eq!(rr.code, 1_002_003);
        assert!(rr.sources[0].id > 0);
        assert_eq!(rr.sources[0].id, lnreader_source_id("royalroad"));
        assert_eq!(rr.sources[0].lang, "en");
        let id = &entries[1];
        assert_eq!(id.lang, "id");
        assert_eq!(id.module, "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/dist/id/baca.js");
        assert_eq!(id.icon, "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/.dist/icons/baca.png");
    }

    #[test]
    fn lnreader_percent_encodes_brackets_and_normalizes_real_langs() {
        let bytes = r#"[
            {
                "id": "allnovel",
                "name": "AllNovel",
                "site": "https://novelfull.com/",
                "lang": "English",
                "version": "2.4.0",
                "url": "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/.js/src/plugins/english/AllNovel[readnovelfull].js",
                "iconUrl": "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/public/static/multisrc/readnovelfull/allnovel/icon.png"
            },
            {
                "id": "arnovel",
                "name": "ArNovel",
                "site": "https://ar-no.com/",
                "lang": "\u200eالعربية",
                "version": "2.5.0",
                "url": "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/.js/src/plugins/arabic/ArNovel[madara].js",
                "iconUrl": ""
            },
            {
                "id": "zh1",
                "name": "ZH",
                "site": "https://zh.example/",
                "lang": "中文, 汉语, 漢語",
                "version": "1.0.0",
                "url": "https://example.com/СвободныйМирРанобэ[ifreedom].js",
                "iconUrl": ""
            },
            {
                "id": "ko1",
                "name": "KO",
                "site": "https://ko.example/",
                "lang": "조선말, 한국어",
                "version": "1.0.0",
                "url": "https://example.com/ko.js",
                "iconUrl": ""
            }
        ]"#.as_bytes();
        let entries = parse(bytes, "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/.dist/plugins.min.json").unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].site, "https://novelfull.com/");
        assert!(entries[0].module.ends_with("AllNovel%5Breadnovelfull%5D.js"), "{}", entries[0].module);
        assert_eq!(entries[1].lang, "ar");
        assert_eq!(entries[2].lang, "zh");
        assert!(!entries[2].module.contains('['), "{}", entries[2].module);
        assert!(entries[2].module.is_ascii(), "{}", entries[2].module);
        assert_eq!(entries[3].lang, "ko");
    }

    #[test]
    fn parses_optional_cloudflare_hint_in_converted_and_lnreader_indexes() {
        let sha = "a".repeat(64);
        let converted = format!(
            r#"{{"format":"holo-wasm-extensions","version":1,"extensions":[
                {{"name":"CF Site","pkg":"p.cf","version":"1.0","code":1,"lang":"en","module":"cf.js","sha256":"{sha}","size":10,"cloudflare":true}},
                {{"name":"Open Site","pkg":"p.open","version":"1.0","code":1,"lang":"en","module":"open.js","sha256":"{sha}","size":10}}
            ]}}"#
        );
        let list = parse(converted.as_bytes(), "https://repo.example/index.json").unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].cloudflare);
        assert!(!list[1].cloudflare);

        let ln = br#"[
            {"id":"cfnov","name":"CF Novel","site":"https://cf.example/","lang":"English","version":"1.0.0","url":"https://repo.example/cf.js","iconUrl":"","cloudflare":true},
            {"id":"opnov","name":"Open Novel","site":"https://op.example/","lang":"English","version":"1.0.0","url":"https://repo.example/op.js","iconUrl":""}
        ]"#;
        let ln_list = parse(ln, "https://repo.example/.dist/plugins.min.json").unwrap();
        assert_eq!(ln_list.len(), 2);
        assert!(ln_list[0].cloudflare);
        assert!(!ln_list[1].cloudflare);
    }
}
