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
    /// `anime` for a list of anime sources (absent: manga).
    #[serde(default)]
    pub kind: String,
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

/// Whether [bytes] look like this kind of list (rather than a Mihon repo's).
pub fn is_index(bytes: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(bytes).ok().is_some_and(|v| v["format"].as_str() == Some(FORMAT))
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
}
