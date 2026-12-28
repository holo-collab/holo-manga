//! Installed converted extensions, in one folder of the app's data: per extension the module
//! `<pkg>.js`, its description `<pkg>.json` (what the list said, and the sources the module
//! itself listed when it was installed) and the settings it saved, `<pkg>.prefs.json`. A new
//! module is downloaded beside the old one, checked, and only then renamed over it.

use crate::index::Entry;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One source a module provides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceDesc {
    pub id: i64,
    pub name: String,
    pub lang: String,
    #[serde(default)]
    pub latest: bool,
    #[serde(default)]
    pub site: String,
    /// The module has a preference screen (the sixth field of the line; absent means none).
    #[serde(default)]
    pub settings: bool,
    /// The source lists anime (the seventh field of the line: `anime`; absent means manga).
    #[serde(default)]
    pub anime: bool,
    /// Media kind: `0` manga, `1` anime, `2` novel (falls back to `anime` flag when absent).
    #[serde(default)]
    pub kind: i32,
}

impl SourceDesc {
    pub fn effective_kind(&self) -> i32 {
        if self.kind != 0 { self.kind } else if self.anime { 1 } else { 0 }
    }
}

/// What is kept about an installed extension.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description {
    pub name: String,
    pub pkg: String,
    pub version: String,
    #[serde(default)]
    pub code: i64,
    pub lang: String,
    #[serde(default)]
    pub nsfw: i32,
    pub sha256: String,
    /// The installed module's own checksum; never the checksum of its packed download.
    #[serde(skip)]
    pub module_sha256: Option<String>,
    pub size: u64,
    #[serde(default)]
    pub icon: String,
    /// Where the module came from, and the list that named it.
    #[serde(default)]
    pub module_url: String,
    #[serde(default)]
    pub list: String,
    #[serde(default = "crate::index::build_default")]
    pub build: String,
    pub sources: Vec<SourceDesc>,
}

impl Description {
    pub fn from_entry(e: &Entry, sources: Vec<SourceDesc>) -> Description {
        Description {
            name: e.name.clone(),
            pkg: e.pkg.clone(),
            version: e.version.clone(),
            code: e.code,
            lang: e.lang.clone(),
            nsfw: e.nsfw,
            sha256: e.sha256.clone(),
            module_sha256: None,
            size: e.size,
            icon: e.icon.clone(),
            module_url: e.module.clone(),
            list: e.list.clone(),
            build: if e.build.is_empty() { crate::index::build_default() } else { e.build.clone() },
            sources,
        }
    }
}

/// Largest module accepted.
pub const MAX_MODULE: u64 = 64 << 20;

pub fn safe(pkg: &str) -> String {
    pkg.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect()
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("the list").to_string()
}

struct ModuleChecksum {
    len: u64,
    modified: Option<std::time::SystemTime>,
    sha256: Option<String>,
}

struct InstalledCache {
    dir_mtime: Option<std::time::SystemTime>,
    checked_at: std::time::Instant,
    list: std::sync::Arc<Vec<Description>>,
    by_source: std::collections::HashMap<i64, (String, String, i32, String)>,
}

const INSTALLED_STAT_TTL: Duration = Duration::from_secs(2);

pub struct Store {
    dir: PathBuf,
    checksums: std::sync::Mutex<std::collections::HashMap<String, ModuleChecksum>>,
    installed_cache: std::sync::Mutex<Option<InstalledCache>>,
}

/// Makes each download's file name its own, so two installs of one package never write to the same file.
static DOWNLOADS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A module published gzip-packed (first bytes 1f 8b) is unpacked in place after its download checked out: never more
/// than [MAX_MODULE] bytes, and against the list's unpacked checksum and size when it gives them. Anything else
/// must be a module as it is (the list's `encoding` claims gzip but the bytes are not: refused).
fn unpack_if_packed(part: &Path, e: &Entry) -> Result<(), String> {
    let mut magic = [0u8; 2];
    let n = std::fs::File::open(part).and_then(|mut f| f.read(&mut magic)).map_err(|err| err.to_string())?;
    let packed = n == 2 && magic == [0x1f, 0x8b];
    if !packed {
        if e.encoding == "gzip" {
            return Err("the list says the module is gzip-packed but the file is not".to_string());
        }
        return Ok(());
    }
    let tmp = part.with_extension("unpack");
    let r = (|| {
        let mut z = flate2::read::GzDecoder::new(std::fs::File::open(part).map_err(|err| err.to_string())?).take(MAX_MODULE + 1);
        let mut out = std::fs::File::create(&tmp).map_err(|err| err.to_string())?;
        let mut sha = Sha256::new();
        let mut got = 0u64;
        let mut buf = vec![0u8; 64 << 10];
        loop {
            let n = z.read(&mut buf).map_err(|err| format!("the packed module is damaged: {err}"))?;
            if n == 0 {
                break;
            }
            got += n as u64;
            if got > MAX_MODULE {
                return Err(format!("the unpacked module is too big (over {} MB)", MAX_MODULE >> 20));
            }
            sha.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|err| err.to_string())?;
        }
        out.sync_all().map_err(|err| err.to_string())?;
        if e.unpacked_size != 0 && got != e.unpacked_size {
            return Err(format!("the unpacked module is {got} bytes, the list says {}", e.unpacked_size));
        }
        let hex: String = sha.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if !e.unpacked_sha256.is_empty() && hex != e.unpacked_sha256 {
            return Err("the unpacked module doesn't match the list's checksum".to_string());
        }
        std::fs::rename(&tmp, part).map_err(|err| err.to_string())
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into(), checksums: Default::default(), installed_cache: Default::default() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn module_path(&self, pkg: &str, build: &str) -> PathBuf {
        let ext = if build == crate::index::BUILD_JSC || build == crate::index::BUILD_LNREADER { "js" } else { "wasm" };
        self.dir.join(format!("{}.{ext}", safe(pkg)))
    }

    pub fn module(&self, pkg: &str) -> PathBuf {
        let js = self.module_path(pkg, crate::index::BUILD_JSC);
        let wasm = self.module_path(pkg, crate::index::BUILD);
        if let Ok(bytes) = std::fs::read(self.description(pkg)) {
            if let Ok(d) = serde_json::from_slice::<Description>(&bytes) {
                return self.module_path(pkg, &d.build);
            }
        }
        if js.exists() && !wasm.exists() { js } else { wasm }
    }

    fn description(&self, pkg: &str) -> PathBuf {
        self.dir.join(format!("{}.json", safe(pkg)))
    }

    pub fn bytecode_cache(&self, pkg: &str) -> PathBuf {
        self.dir.join(format!("{}.qjsb", safe(pkg)))
    }

    pub fn prefs(&self, pkg: &str) -> PathBuf {
        self.dir.join(format!("{}.prefs.json", safe(pkg)))
    }

    // Host workers call this when reporting installed modules. Cache legacy installs too;
    // refreshing a list only checks metadata, while put/remove invalidate replacements.
    fn module_checksum(&self, pkg: &str) -> Option<String> {
        let path = self.module(pkg);
        let metadata = std::fs::metadata(&path).ok()?;
        let mut cache = self.checksums.lock().unwrap();
        let modified = metadata.modified().ok();
        if let Some(known) = cache.get(pkg) {
            if known.len == metadata.len() && known.modified == modified {
                return known.sha256.clone();
            }
        }
        let sha256 = (|| {
            let mut file = std::fs::File::open(&path).ok()?;
            let mut sha = Sha256::new();
            let mut buf = vec![0u8; 64 << 10];
            loop {
                let n = file.read(&mut buf).ok()?;
                if n == 0 {
                    break;
                }
                sha.update(&buf[..n]);
            }
            Some(sha.finalize().iter().map(|b| format!("{b:02x}")).collect())
        })();
        cache.insert(pkg.to_string(), ModuleChecksum { len: metadata.len(), modified, sha256: sha256.clone() });
        sha256
    }

    fn installed_snapshot(&self) -> (std::sync::Arc<Vec<Description>>, std::collections::HashMap<i64, (String, String, i32, String)>) {
        let now = std::time::Instant::now();
        {
            let mut guard = self.installed_cache.lock().unwrap();
            if let Some(c) = guard.as_mut() {
                if now.saturating_duration_since(c.checked_at) < INSTALLED_STAT_TTL {
                    return (c.list.clone(), c.by_source.clone());
                }
                let dir_mtime = std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
                if dir_mtime.is_some() && c.dir_mtime == dir_mtime {
                    c.checked_at = now;
                    return (c.list.clone(), c.by_source.clone());
                }
            }
        }
        let dir_mtime = std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
        let mut out: Vec<Description> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json") && !p.to_string_lossy().ends_with(".prefs.json") && p.file_name().is_some_and(|n| n != "lists.json"))
            .filter_map(|p| serde_json::from_slice::<Description>(&std::fs::read(&p).ok()?).ok())
            .filter(|d| self.module_path(&d.pkg, &d.build).exists())
            .collect();
        out.sort_by(|a, b| a.pkg.cmp(&b.pkg));
        let mut by_source = std::collections::HashMap::with_capacity(out.len() * 2);
        for d in &out {
            for s in &d.sources {
                by_source.entry(s.id).or_insert_with(|| (d.pkg.clone(), s.lang.clone(), s.effective_kind(), s.site.clone()));
            }
        }
        let list = std::sync::Arc::new(out);
        let mut guard = self.installed_cache.lock().unwrap();
        *guard = Some(InstalledCache { dir_mtime, checked_at: now, list: list.clone(), by_source: by_source.clone() });
        (list, by_source)
    }

    fn lookup_source_meta(&self, source: i64) -> Option<(String, String, i32, String)> {
        let now = std::time::Instant::now();
        {
            let mut guard = self.installed_cache.lock().unwrap();
            if let Some(c) = guard.as_mut() {
                if now.saturating_duration_since(c.checked_at) < INSTALLED_STAT_TTL {
                    return c.by_source.get(&source).cloned();
                }
                let dir_mtime = std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
                if dir_mtime.is_some() && c.dir_mtime == dir_mtime {
                    c.checked_at = now;
                    return c.by_source.get(&source).cloned();
                }
            }
        }
        let (_, by_source) = self.installed_snapshot();
        by_source.get(&source).cloned()
    }

    /// O(1) cached lookup for a source id -> `(pkg, lang, is_anime)`.
    pub fn find_source(&self, source: i64) -> Option<(String, String, bool)> {
        self.lookup_source_meta(source).map(|(pkg, lang, kind, _)| (pkg, lang, kind == 1))
    }

    /// O(1) cached lookup for a source id -> `(pkg, lang, kind)` (`0` manga, `1` anime, `2` novel).
    pub fn find_source_kind(&self, source: i64) -> Option<(String, String, i32)> {
        self.lookup_source_meta(source).map(|(pkg, lang, kind, _)| (pkg, lang, kind))
    }

    /// O(1) cached lookup for a source's base site URL.
    pub fn source_site(&self, source: i64) -> Option<String> {
        self.lookup_source_meta(source).map(|(_, _, _, site)| site).filter(|s| !s.is_empty())
    }

    /// The installed extensions, by package name. A description without its module is skipped.
    pub fn installed(&self) -> Vec<Description> {
        (*self.installed_snapshot().0).clone()
    }

    /// The installed extensions with each module's own checksum, for the report to the app only. Per-request
    /// lookups use `installed()`, which touches no module file.
    pub fn installed_with_checksums(&self) -> Vec<Description> {
        let mut out = self.installed();
        for d in &mut out {
            d.module_sha256 = self.module_checksum(&d.pkg);
        }
        out
    }

    /// A package name becomes file names here (see [safe]); it must be one that two packages
    /// cannot share: nothing changed by [safe], and not the same as an installed package's name
    /// but for capitals (phone file systems do not tell them apart).
    fn check_package(&self, pkg: &str) -> Result<(), String> {
        if pkg.is_empty() || safe(pkg) != pkg || pkg.starts_with('.') {
            return Err(format!("the package name {pkg:?} has characters that can't be used in a file name"));
        }
        if self.installed().iter().any(|d| d.pkg != pkg && d.pkg.eq_ignore_ascii_case(pkg)) {
            return Err(format!("the package name {pkg:?} is too like one that is installed"));
        }
        Ok(())
    }

    /// Downloads [e]'s module next to the installed ones and checks its size and checksum.
    /// Returns the downloaded file, which the caller puts in place with [put] or deletes.
    pub fn download(&self, e: &Entry) -> Result<PathBuf, String> {
        self.check_package(&e.pkg)?;
        crate::index::secure(&e.module)?;
        std::fs::create_dir_all(&self.dir).map_err(|err| err.to_string())?;
        if e.size > MAX_MODULE {
            return Err(format!("the module is too big ({} MB)", e.size >> 20));
        }
        let host = host_of(&e.module);
        let part = self.dir.join(format!("{}.{}.{}.part", safe(&e.pkg), std::process::id(), DOWNLOADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let r = (|| {
            // https only, also after a redirect (the list may be served from this device, for tests).
            let https_only = e.module.starts_with("https://");
            let agent: ureq::Agent = holo_securedns::with_lookup(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(180))).https_only(https_only));
            let mut resp = agent.get(&e.module).call().map_err(|err| match err {
                ureq::Error::StatusCode(code) => format!("HTTP {code} from {host}"),
                other => format!("couldn't download from {host}: {other}"),
            })?;
            let is_lnreader = e.build == crate::index::BUILD_LNREADER;
            let limit = if is_lnreader && e.size == 0 { MAX_MODULE } else { e.size };
            let mut reader = resp.body_mut().with_config().limit(limit + 1).reader();
            let mut buf = vec![0u8; 64 << 10];
            if is_lnreader {
                let mut raw = Vec::new();
                loop {
                    let n = reader.read(&mut buf).map_err(|err| format!("the download from {host} broke off: {err}"))?;
                    if n == 0 {
                        break;
                    }
                    if raw.len() as u64 + n as u64 > limit {
                        return Err("the download is bigger than the allowed limit".to_string());
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                let raw_str = String::from_utf8(raw).map_err(|_| "the LNReader plugin is not valid UTF-8".to_string())?;
                let plugin_id = e.pkg.strip_prefix("lnreader.").unwrap_or(&e.pkg);
                let src = e.sources.first();
                let source_id = src.map(|s| s.id).unwrap_or_else(|| crate::index::lnreader_source_id(plugin_id));
                let site = src.map(|s| s.name.as_str()).unwrap_or("");
                let wrapped = crate::lnreader::wrap_plugin_js(&raw_str, plugin_id, &e.name, &e.lang, "", source_id);
                let _ = site;
                let mut f = std::fs::File::create(&part).map_err(|err| err.to_string())?;
                f.write_all(wrapped.as_bytes()).map_err(|err| err.to_string())?;
                return f.sync_all().map_err(|err| err.to_string());
            }
            let mut f = std::fs::File::create(&part).map_err(|err| err.to_string())?;
            let mut sha = Sha256::new();
            let mut got = 0u64;
            loop {
                let n = reader.read(&mut buf).map_err(|err| format!("the download from {host} broke off: {err}"))?;
                if n == 0 {
                    break;
                }
                got += n as u64;
                if got > e.size {
                    return Err("the download is bigger than the list says".to_string());
                }
                sha.update(&buf[..n]);
                f.write_all(&buf[..n]).map_err(|err| err.to_string())?;
            }
            f.sync_all().map_err(|err| err.to_string())?;
            if got != e.size {
                return Err(format!("the download is {got} bytes, the list says {}", e.size));
            }
            let hex: String = sha.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if hex != e.sha256 {
                return Err("the download doesn't match the list's checksum".to_string());
            }
            unpack_if_packed(&part, e)
        })();
        match r {
            Ok(()) => Ok(part),
            Err(err) => {
                let _ = std::fs::remove_file(&part);
                Err(err)
            }
        }
    }

    /// Puts a checked download in place with its description.
    pub fn put(&self, part: &Path, d: &Description) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(d).map_err(|e| e.to_string())?;
        let tmp = self.dir.join(format!("{}.{}.json.tmp", safe(&d.pkg), DOWNLOADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        let mut cache = self.checksums.lock().unwrap();
        cache.remove(&d.pkg);
        *self.installed_cache.lock().unwrap() = None;
        let target = self.module_path(&d.pkg, &d.build);
        let is_js = d.build == crate::index::BUILD_JSC || d.build == crate::index::BUILD_LNREADER;
        let other = self.module_path(&d.pkg, if is_js { crate::index::BUILD } else { crate::index::BUILD_JSC });
        std::fs::rename(part, &target).map_err(|e| format!("couldn't replace the old copy: {e}"))?;
        let _ = std::fs::remove_file(&other);
        let _ = std::fs::remove_file(self.bytecode_cache(&d.pkg));
        let res = std::fs::rename(&tmp, self.description(&d.pkg)).map_err(|e| e.to_string());
        *self.installed_cache.lock().unwrap() = None;
        res
    }

    /// Removes an extension: its module, description and saved settings.
    pub fn remove(&self, pkg: &str) -> Result<(), String> {
        let mut cache = self.checksums.lock().unwrap();
        cache.remove(pkg);
        *self.installed_cache.lock().unwrap() = None;
        // The description goes first: without it the extension no longer counts as installed.
        for p in [
            self.description(pkg),
            self.module_path(pkg, crate::index::BUILD),
            self.module_path(pkg, crate::index::BUILD_JSC),
            self.bytecode_cache(pkg),
            self.prefs(pkg),
        ] {
            match std::fs::remove_file(&p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        *self.installed_cache.lock().unwrap() = None;
        Ok(())
    }

    /// The list entries seen last, so an install works after the app was closed in between.
    pub fn known(&self) -> Vec<Entry> {
        std::fs::read(self.dir.join("lists.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn keep_known(&self, entries: &[Entry]) {
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(text) = serde_json::to_vec(entries) {
            let tmp = self.dir.join("lists.json.tmp");
            if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, self.dir.join("lists.json"))).is_err() {
                log::warn!("couldn't keep the extension lists");
            }
        }
    }
}

#[cfg(test)]
mod download_tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::net::TcpListener;

    fn module() -> Vec<u8> {
        let mut m = b"// fake js module\n".to_vec();
        m.extend(std::iter::repeat_n(b' ', 20_000));
        m
    }

    fn gz(b: &[u8]) -> Vec<u8> {
        let mut z = GzEncoder::new(Vec::new(), Compression::best());
        z.write_all(b).unwrap();
        z.finish().unwrap()
    }

    fn sha(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    /// Serves `body` once on a loopback port; the entry points at it.
    fn serve(body: Vec<u8>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = l.accept() {
                let mut req = [0u8; 2048];
                let _ = c.read(&mut req);
                let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = c.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}/m.js")
    }

    fn store() -> (Store, PathBuf) {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("holo-store-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        (Store::new(&d), d)
    }

    fn entry(served: &[u8], url: String) -> Entry {
        Entry { pkg: "x.y".into(), module: url, sha256: sha(served), size: served.len() as u64, build: crate::index::BUILD_JSC.into(), ..Default::default() }
    }

    #[test]
    fn installed_checksum_comes_from_module_and_refreshes_after_replacement() {
        let (s, dir) = store();
        std::fs::create_dir_all(&dir).unwrap();
        let packed = gz(b"installed module");
        let e = entry(&packed, String::new());
        let d = Description::from_entry(&e, Vec::new());
        let part = dir.join("download.part");
        std::fs::write(&part, packed).unwrap();
        unpack_if_packed(&part, &e).unwrap();
        s.put(&part, &d).unwrap();
        assert_eq!(s.installed_with_checksums()[0].module_sha256, Some(sha(b"installed module")));
        assert_eq!(s.installed_with_checksums()[0].module_sha256, Some(sha(b"installed module")));
        assert_eq!(s.checksums.lock().unwrap().len(), 1);
        // Older descriptions also get the installed file's checksum.
        let reopened = Store::new(&dir);
        assert_eq!(reopened.installed_with_checksums()[0].module_sha256, Some(sha(b"installed module")));
        std::fs::write(&part, b"corrected module").unwrap();
        s.put(&part, &d).unwrap();
        assert_eq!(s.installed_with_checksums()[0].module_sha256, Some(sha(b"corrected module")));
        s.remove(&e.pkg).unwrap();
        assert!(s.installed().is_empty());
        assert!(s.checksums.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn find_source_uses_cache_and_invalidates_on_put_and_remove() {
        let (s, dir) = store();
        std::fs::create_dir_all(&dir).unwrap();
        let m = module();
        let e = entry(&m, String::new());
        let src = SourceDesc { id: 4242, name: "FastExt".into(), lang: "en".into(), anime: true, ..Default::default() };
        let d = Description::from_entry(&e, vec![src]);
        let part = dir.join("fast.part");
        std::fs::write(&part, &m).unwrap();
        assert_eq!(s.find_source(4242), None);
        s.put(&part, &d).unwrap();
        assert_eq!(s.find_source(4242), Some(("x.y".into(), "en".into(), true)));
        // Second lookup hits the in-memory cache cleanly.
        assert_eq!(s.find_source(4242), Some(("x.y".into(), "en".into(), true)));
        s.remove(&e.pkg).unwrap();
        assert_eq!(s.find_source(4242), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_plain_module_downloads_as_before() {
        let m = module();
        let (s, d) = store();
        let part = s.download(&entry(&m, serve(m.clone()))).unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), m);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_gzip_module_is_checked_as_packed_then_unpacked_and_checked_again() {
        let m = module();
        let g = gz(&m);
        let (s, d) = store();
        let mut e = entry(&g, serve(g.clone()));
        e.encoding = "gzip".into();
        e.unpacked_sha256 = sha(&m);
        e.unpacked_size = m.len() as u64;
        let part = s.download(&e).unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), m, "the stored file is the module itself");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_packed_module_is_recognised_by_its_bytes_even_without_the_unpacked_fields() {
        let m = module();
        let g = gz(&m);
        let (s, d) = store();
        let part = s.download(&entry(&g, serve(g.clone()))).unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), m);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn wrong_checksums_and_lies_about_the_packing_are_refused_and_leave_nothing_behind() {
        let m = module();
        let g = gz(&m);
        let (s, d) = store();
        let mut e = entry(&g, serve(g.clone()));
        e.unpacked_sha256 = sha(b"something else");
        assert!(s.download(&e).unwrap_err().contains("unpacked module doesn't match"));
        let mut e = entry(&g, serve(g.clone()));
        e.unpacked_size = 3;
        assert!(s.download(&e).unwrap_err().contains("the list says 3"));
        let mut e = entry(&g, serve(g.clone()));
        e.sha256 = sha(b"nope");
        assert!(s.download(&e).unwrap_err().contains("list's checksum"));
        let mut e = entry(&m, serve(m.clone()));
        e.encoding = "gzip".into();
        assert!(s.download(&e).unwrap_err().contains("not"));
        let left: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_packed_bomb_is_stopped_at_the_module_size_limit() {
        let big = vec![0u8; (MAX_MODULE + 1024) as usize];
        let g = gz(&big);
        assert!(g.len() < 1 << 20, "a bomb: small packed");
        let (s, d) = store();
        let err = s.download(&entry(&g, serve(g.clone()))).unwrap_err();
        assert!(err.contains("too big"), "{err}");
        let _ = std::fs::remove_dir_all(d);
    }
}
