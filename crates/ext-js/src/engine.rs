//! Converted extensions inside the app: install and remove them, and ask their sources for
//! lists, titles, chapters, pages and the requests for pictures.
//!
//! One module instance per installed extension, started by the first request that needs it and
//! stopped after a while unused ([Engine::stop_idle]). An extension that covers many languages
//! (MangaDex lists one source per language) keeps them all in one instance: each instance holds
//! the whole Java runtime and costs tens of megabytes, and one per language would multiply that.
//! An instance takes one command at a time, in order; different extensions run side by side.
//!
//! Commands (runtime 2), one line each, answered by lines of tab-separated fields:
//! - `version` -> `2`
//! - `sources` -> `id lang name latest site settings` (the last is optional: `true` when the
//!   module answers `settings`)
//! - `popular|latest <lang> <page>`, `search <lang> <page>\t<query>` -> `hasNextPage <bool>`, then `url title thumbnail`
//! - `details <lang> <url>` / `details2 <lang> <url>\t<title>` -> `key value` lines (title, author, artist, status, genre, thumbnail, description)
//! - `weburl <lang> <url>\t<title>` -> `url\t<the title's page>` (modules from before it answer "unknown command")
//! - `chapters <lang> <url>` / `chapters2 <lang> <url>\t<title>` -> `url name number date scanlator`
//! - `pages <lang> <url>` -> `index url image_url`
//! - `image <lang> <index>\t<url>\t<image_url>`, `cover <lang> <url>` -> `url <address>`, `header <name> <value>`
//!   (the request the extension makes for that picture, with its cookies for the address)
//!
//! Tabs, newlines and backslashes inside fields come escaped as `\t`, `\n`, `\\`.
//!
//! Commands that need runtime 3 (a module that does not know them answers an error or
//! something that is not JSON, which the app takes as "none"); their answers are ONE line of
//! JSON, not tab fields:
//! - `filters <lang>` -> the source's filter list (see [Feed::Filtered])
//! - `search <lang> <page>\t<query>\t<filters json>` -> as `search` above, the filters applied
//!   (the third field is left out or empty: the source's own defaults)
//! - `settings <lang>` -> the extension's preference screen (see [Engine::settings])
//! - `setsetting <lang> <key>\t<value json>` -> `OK` with no body once saved through the `pref_set` import
//!
//! Anime (also runtime 3): a module whose sources list anime puts `anime` in the seventh field
//! of their `sources` line (the sixth is `settings`: `true` or `false`). Such a source is asked
//! for `episodes <lang> <url>` / `episodes2 <lang> <url>\t<title>` where a manga source is asked for `chapters` / `chapters2` (same answer: `url
//! name number date scanlator`); `popular`, `latest`, `search`, `details`, `details2`, `filters`,
//! `settings` and `setsetting` are as for manga. The videos of an episode:
//! - `videos <lang> <episode url>` -> ONE line, a JSON array of servers: `{"name": s, "token": s,
//!   "lazy": bool, "videos": [video]}`; a `lazy` server lists its videos only when asked
//! - `hoster <lang> <server token>` -> a JSON array of videos
//! - `resolve <lang> <video token>` -> ONE video as a JSON object, the address filled in
//!
//! A video is `{"token": s, "title": s, "url": s, "preferred": bool, "headers": {name: value},
//! "subtitles": [{"url": s, "lang": s}], "audio": [{"url": s, "lang": s}], "detail": s}`. A
//! token must describe the thing completely: the module may have been stopped and started again
//! between the asks, so nothing may depend on what an earlier call left in its memory.

use crate::index::{self, Entry};
use crate::instance::{Code, Instance, Prefs, Setup};
use crate::net::{Net, Request, Web};
use crate::store::{Description, SourceDesc, Store};
use crate::vm::Limits;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A title as a list or the details gave it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Title {
    pub url: String,
    pub title: String,
    pub thumbnail_url: String,
    pub author: String,
    pub artist: String,
    pub description: String,
    pub genre: String,
    pub status: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chapter {
    pub url: String,
    pub name: String,
    pub number: f32,
    pub date: i64,
    pub scanlator: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageRef {
    pub index: i32,
    pub url: String,
    pub image_url: String,
}

pub enum Feed<'a> {
    Popular,
    Latest,
    Search(&'a str),
    /// A search with the filters the person set: the same JSON array the `filters` command
    /// gave, with the new states filled in. Each filter is an object with `type` and `name`:
    /// `header`, `separator`; `text` {state: string}; `checkbox` {state: bool};
    /// `tristate` {state: 0 ignored, 1 included, 2 excluded}; `select` {values: display names,
    /// state: index}; `sort` {values, index: number or null, ascending: bool};
    /// `group` {filters: the same objects, one level}. The module matches them by position, so
    /// `filters` must give the same list every time.
    Filtered(&'a str, &'a str),
}

/// How the engine runs modules.
#[derive(Clone)]
pub struct Options {
    pub limits: Limits,
    pub thread_stack: usize,
    /// How long one command may take before the caller gives up on it.
    pub ask_limit: Duration,
    /// How long an instance may stay unused before [Engine::stop_idle] ends it.
    pub idle_limit: Duration,
    /// Optional cap on live module instances kept in memory (oldest idle instances are stopped
    /// once exceeded). `None` leaves only `idle_limit` in charge.
    pub max_running: Option<usize>,
    pub max_sleep: Duration,
    /// The script engine for modules that ask for one; None: their scripts fail with a clear text.
    pub js: Option<Arc<dyn crate::js::JsEngine>>,
    pub js_limits: crate::js::JsLimits,
    /// Optional runner for JavaScript-compiled modules (`build: "jsc"`).
    pub js_module: Option<Arc<dyn crate::vm::JsModuleRunner>>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            limits: Limits::default(),
            thread_stack: 16 << 20,
            ask_limit: Duration::from_secs(120),
            idle_limit: Duration::from_secs(5 * 60),
            max_running: None,
            max_sleep: Duration::from_secs(10),
            js: None,
            js_limits: crate::js::JsLimits::default(),
            js_module: None,
        }
    }
}

struct Running {
    inst: Instance,
    last_used: Mutex<Instant>,
    in_use: std::sync::atomic::AtomicUsize,
}

struct InUse<'a>(&'a Running);

impl Drop for InUse<'_> {
    fn drop(&mut self) {
        self.0.in_use.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

#[derive(Clone)]
enum InterceptState {
    /// Proved byte-for-byte identical on first `image_bytes` (1 HTTP 200, 0 `holo.img` ops, exact SHA-256).
    PassThrough(Vec<(String, String)>),
    /// Proved to modify image bytes, call `holo.img`, rewrite URLs, or fail direct fetch.
    Required,
}

pub struct Engine {
    store: Store,
    net: Arc<dyn Net>,
    opts: Options,
    running: Mutex<HashMap<String, Arc<Running>>>,
    /// Per-package startup lock so concurrent first calls share one cold boot instead of spawning duplicates.
    starting: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Signals the idle-reaper thread: `(running_count, dropped)`.
    idle_sig: Arc<(Mutex<(usize, bool)>, std::sync::Condvar)>,
    /// Entries of the lists read, by module address.
    known: Mutex<HashMap<String, Entry>>,
    /// Per `(source_id, image_host)` runtime audit of `intercept=true` modules.
    intercept_cache: Mutex<HashMap<(i64, String), InterceptState>>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Ok(mut g) = self.idle_sig.0.lock() {
            g.1 = true;
            self.idle_sig.1.notify_all();
        }
    }
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

fn fields(line: &str) -> Vec<String> {
    line.split('\t').map(unesc).collect()
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|l| !l.is_empty())
}

pub fn parse_sources(text: &str) -> Vec<SourceDesc> {
    lines(text)
        .filter_map(|l| {
            let f = fields(l);
            let (anime, kind) = match f.get(6).map(String::as_str) {
                Some("anime") => (true, 1),
                Some("novel") => (false, 2),
                _ => (false, 0),
            };
            Some(SourceDesc {
                id: f.first()?.parse().ok()?,
                lang: f.get(1)?.clone(),
                name: f.get(2).cloned().unwrap_or_default(),
                latest: f.get(3).is_some_and(|v| v == "true"),
                site: f.get(4).cloned().unwrap_or_default(),
                settings: f.get(5).is_some_and(|v| v == "true"),
                anime,
                kind,
            })
        })
        .collect()
}

pub fn parse_feed(text: &str) -> (Vec<Title>, bool) {
    let mut more = false;
    let mut items = Vec::new();
    for l in lines(text) {
        let f = fields(l);
        if f[0] == "hasNextPage" {
            more = f.get(1).is_some_and(|v| v == "true");
            continue;
        }
        items.push(Title { url: f[0].clone(), title: f.get(1).cloned().unwrap_or_default(), thumbnail_url: f.get(2).cloned().unwrap_or_default(), ..Default::default() });
    }
    (items, more)
}

pub fn parse_details(url: &str, text: &str) -> Title {
    let mut t = Title { url: url.to_string(), ..Default::default() };
    for l in lines(text) {
        let (k, v) = l.split_once('\t').unwrap_or((l, ""));
        let v = unesc(v);
        match k {
            "title" => t.title = v,
            "author" => t.author = v,
            "artist" => t.artist = v,
            "status" => t.status = v.trim().parse().unwrap_or(0),
            "genre" => t.genre = v,
            "thumbnail" => t.thumbnail_url = v,
            "description" => t.description = v,
            _ => {}
        }
    }
    t
}

pub fn parse_chapters(text: &str) -> Vec<Chapter> {
    lines(text)
        .map(|l| {
            let f = fields(l);
            Chapter {
                url: f[0].clone(),
                name: f.get(1).cloned().unwrap_or_default(),
                number: f.get(2).and_then(|n| n.parse().ok()).unwrap_or(-1.0),
                date: f.get(3).and_then(|n| n.parse().ok()).unwrap_or(0),
                scanlator: f.get(4).cloned().unwrap_or_default(),
            }
        })
        .collect()
}

pub fn parse_pages(text: &str) -> Vec<PageRef> {
    lines(text)
        .filter_map(|l| {
            let f = fields(l);
            Some(PageRef { index: f.first()?.parse().ok()?, url: f.get(1).cloned().unwrap_or_default(), image_url: f.get(2).cloned().unwrap_or_default() })
        })
        .collect()
}

pub fn parse_request_info(text: &str) -> Result<(Request, bool), String> {
    let mut r = Request { method: "GET".into(), ..Default::default() };
    let mut intercept = false;
    for l in lines(text) {
        let f = fields(l);
        match f[0].as_str() {
            "url" => r.url = f.get(1).cloned().unwrap_or_default(),
            "header" if f.len() >= 3 => r.headers.push((f[1].clone(), f[2].clone())),
            "intercept" if f.get(1).map(String::as_str) == Some("true") => intercept = true,
            _ => {}
        }
    }
    if r.url.is_empty() { Err("the extension gave no address for the picture".into()) } else { Ok((r, intercept)) }
}

pub fn parse_request(text: &str) -> Result<Request, String> {
    parse_request_info(text).map(|(r, _)| r)
}

/// A field inside a command's tab-separated line: no line breaks, no tabs.
fn field(s: &str) -> String {
    s.replace(['\n', '\r', '\t'], " ")
}

/// The answer if it is a JSON array, else "[]".
fn json_array(text: &str) -> String {
    let t = text.trim();
    match serde_json::from_str::<serde_json::Value>(t) {
        Ok(v) if v.is_array() => t.to_string(),
        _ => "[]".to_string(),
    }
}

/// The answer if it is the JSON array (or object) asked for; otherwise an error naming what the
/// module said (a module of the older set answers an error, which is passed on).
fn json_value(text: &str, array: bool) -> Result<String, String> {
    let t = text.trim();
    match serde_json::from_str::<serde_json::Value>(t) {
        Ok(v) if v.is_array() == array && (array || v.is_object()) => Ok(t.to_string()),
        _ => Err(if t.is_empty() { "the module gave no answer".to_string() } else { t.chars().take(200).collect() }),
    }
}

/// Fields of a command go on one line: no line breaks inside them.
fn arg(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

fn registrable_tail(host: &str) -> String {
    let parts: Vec<&str> = host.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        host.to_string()
    }
}

impl Engine {
    pub fn new(dir: impl Into<PathBuf>, net: Arc<dyn Net>, opts: Options) -> Engine {
        let store = Store::new(dir);
        let known = store.known().into_iter().map(|e| (e.module.clone(), e)).collect();
        Engine {
            store,
            net,
            opts,
            running: Mutex::default(),
            starting: Mutex::default(),
            idle_sig: Arc::new((Mutex::new((0, false)), std::sync::Condvar::new())),
            known: Mutex::new(known),
            intercept_cache: Mutex::default(),
        }
    }

    /// Condvar signal woken only when running extension count becomes >0 or `Engine` drops.
    pub fn idle_signal(&self) -> Arc<(Mutex<(usize, bool)>, std::sync::Condvar)> {
        self.idle_sig.clone()
    }

    fn sync_idle_sig(&self, count: usize) {
        if let Ok(mut g) = self.idle_sig.0.lock() {
            g.0 = count;
            if count > 0 {
                self.idle_sig.1.notify_one();
            }
        }
    }

    /// The app's own: requests through its web code.
    pub fn with_web(dir: impl Into<PathBuf>) -> Engine {
        Engine::new(dir, Arc::new(Web::default()), Options::default())
    }

    /// The same engine with a script engine for the modules that need one.
    pub fn with_js(mut self, js: Arc<dyn crate::js::JsEngine>) -> Engine {
        self.opts.js = Some(js);
        self
    }

    /// The same engine with a runner for JavaScript-compiled modules (`build: "jsc"`).
    pub fn with_js_module(mut self, js_module: Arc<dyn crate::vm::JsModuleRunner>) -> Engine {
        self.opts.js_module = Some(js_module);
        self
    }

    /// Whether [build] is supported by this engine.
    pub fn supports_build(&self, build: &str) -> bool {
        (build == index::BUILD_JSC || build == index::BUILD_LNREADER) && self.opts.js_module.is_some()
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Takes in the entries of a list just read, for installing from later.
    pub fn remember(&self, list_url: &str, entries: &[Entry]) {
        let mut known = self.known.lock().unwrap();
        known.retain(|_, e| e.list != list_url);
        for e in entries {
            known.insert(e.module.clone(), e.clone());
        }
        let all: Vec<Entry> = known.values().cloned().collect();
        drop(known);
        self.store.keep_known(&all);
    }

    /// The list entry for a module address, if a list named it.
    pub fn entry_for(&self, module_url: &str) -> Option<Entry> {
        self.known.lock().unwrap().get(module_url).cloned()
    }

    /// The installed extensions, as kept (no module is started for this).
    pub fn installed(&self) -> Vec<Description> {
        self.store.installed()
    }

    /// Like `installed`, with each module's checksum (cached by file size and time): for the app's report.
    pub fn installed_with_checksums(&self) -> Vec<Description> {
        self.store.installed_with_checksums()
    }

    fn setup(&self, pkg: &str, code: Code) -> Setup {
        Setup {
            name: pkg.rsplit('.').next().unwrap_or(pkg).to_string(),
            code: Arc::new(code),
            limits: self.opts.limits,
            net: self.net.clone(),
            prefs: Prefs::load(self.store.prefs(pkg)),
            thread_stack: self.opts.thread_stack,
            max_sleep: self.opts.max_sleep,
            js: self.opts.js.clone(),
            js_limits: self.opts.js_limits,
            js_module: self.opts.js_module.clone(),
        }
    }

    /// Downloads, checks and installs the module a list named at [module_url]; returns what was
    /// installed. The running copy of an older version is stopped, so the next request uses the new one.
    pub fn install(&self, module_url: &str, pkg: &str) -> Result<Description, String> {
        let e = self.entry_for(module_url).filter(|e| e.pkg == pkg).ok_or("the list that names it hasn't been read; open the list again")?;
        if e.runtime > index::MAX_RUNTIME {
            return Err("it needs a newer version of the app".into());
        }
        if !self.supports_build(&e.build) {
            if e.build == index::BUILD {
                return Err("WebAssembly extensions are no longer supported; install from a JavaScript extension repository".into());
            }
            return Err(format!("it was built for another interpreter ({})", e.build));
        }
        let part = self.store.download(&e)?;
        let part_cache = (e.build == index::BUILD_JSC || e.build == index::BUILD_LNREADER)
            .then(|| part.with_extension("qjsb.part"));
        let checked = (|| {
            // It must run here and list its sources before it replaces anything.
            let inst = Instance::start(self.setup(pkg, Code::map_with_cache(&part, part_cache.clone())?))?;
            let limit = Duration::from_secs(60);
            let v = inst.ask("version", limit)?;
            if v.trim().parse::<u32>().unwrap_or(0) < index::RUNTIME {
                return Err("the module is from an older converter".to_string());
            }
            let sources = parse_sources(&inst.ask("sources", limit)?);
            if sources.is_empty() {
                return Err("the module lists no sources".to_string());
            }
            Ok(sources)
        })();
        let sources = match checked {
            Ok(s) => s,
            Err(err) => {
                let _ = std::fs::remove_file(&part);
                if let Some(ref pc) = part_cache {
                    let _ = std::fs::remove_file(pc);
                }
                return Err(err);
            }
        };
        let d = Description::from_entry(&e, sources);
        self.running.lock().unwrap().remove(pkg);
        self.store.put(&part, &d).inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
            if let Some(ref pc) = part_cache {
                let _ = std::fs::remove_file(pc);
            }
        })?;
        if let Some(ref pc) = part_cache
            && pc.is_file()
        {
            let final_cache = self.store.bytecode_cache(pkg);
            if std::fs::rename(pc, &final_cache).is_err() {
                let _ = std::fs::remove_file(pc);
            }
        }
        Ok(d)
    }

    /// Removes an installed extension and stops it if it runs.
    pub fn remove(&self, pkg: &str) -> Result<(), String> {
        let len = {
            let mut map = self.running.lock().unwrap();
            map.remove(pkg);
            map.len()
        };
        self.sync_idle_sig(len);
        self.intercept_cache.lock().unwrap().clear();
        self.store.remove(pkg)
    }

    /// Which extension and language a source id belongs to (O(1) cached lookup).
    fn find(&self, source: i64) -> Result<(String, String), String> {
        self.store
            .find_source(source)
            .map(|(pkg, lang, _)| (pkg, lang))
            .ok_or_else(|| "this source's extension isn't installed".to_string())
    }

    /// True when any installed extension provides `source` (O(1) cached lookup).
    pub fn has_source(&self, source: i64) -> bool {
        self.store.find_source(source).is_some()
    }

    fn evict_excess(cap: usize, map: &mut HashMap<String, Arc<Running>>, keep: Option<&str>) -> Vec<Arc<Running>> {
        let mut evicted = Vec::new();
        while map.len() > cap {
            let victim = map
                .iter()
                .filter(|(k, r)| keep != Some(k.as_str()) && r.in_use.load(std::sync::atomic::Ordering::Acquire) == 0)
                .min_by_key(|(_, r)| *r.last_used.lock().unwrap())
                .map(|(k, _)| k.clone());
            let Some(k) = victim else { break };
            if let Some(r) = map.remove(&k) {
                log::info!("extension {k} stopped (memory cap)");
                evicted.push(r);
            }
        }
        evicted
    }

    fn running(&self, pkg: &str) -> Result<Arc<Running>, String> {
        {
            let map = self.running.lock().unwrap();
            if let Some(r) = map.get(pkg).filter(|r| r.inst.alive()) {
                *r.last_used.lock().unwrap() = Instant::now();
                return Ok(r.clone());
            }
        }
        let start_lock = {
            let mut starts = self.starting.lock().unwrap();
            starts.entry(pkg.to_string()).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
        };
        let _single_flight = start_lock.lock().unwrap();
        let mut evicted = Vec::new();
        let r = {
            let mut map = self.running.lock().unwrap();
            if let Some(r) = map.get(pkg).filter(|r| r.inst.alive()) {
                *r.last_used.lock().unwrap() = Instant::now();
                return Ok(r.clone());
            }
            // Drop any dead instance before spawning a replacement so its memory is released first.
            if let Some(dead) = map.remove(pkg) {
                evicted.push(dead);
            }
            if let Some(cap) = self.opts.max_running {
                evicted.extend(Self::evict_excess(cap.saturating_sub(1), &mut map, None));
            }
            drop(map);
            drop(evicted);
            evicted = Vec::new();
            let mod_path = self.store.module(pkg);
            let code = if pkg.starts_with("lnreader.") {
                if let Ok(bytes) = std::fs::read(&mod_path)
                    && let Some(fresh) = crate::lnreader::refresh_wrapped_js(&bytes)
                {
                    let tmp = mod_path.with_extension("js.tmp");
                    if std::fs::write(&tmp, &fresh).and_then(|_| std::fs::rename(&tmp, &mod_path)).is_ok() {
                        let _ = std::fs::remove_file(self.store.bytecode_cache(pkg));
                    } else {
                        let _ = std::fs::remove_file(&tmp);
                    }
                    Code::Owned(fresh)
                } else {
                    Code::map(&mod_path)?
                }
            } else {
                Code::map(&mod_path)?
            };
            let r = Arc::new(Running {
                inst: Instance::start(self.setup(pkg, code))?,
                last_used: Mutex::new(Instant::now()),
                in_use: std::sync::atomic::AtomicUsize::new(0),
            });
            let mut map = self.running.lock().unwrap();
            map.insert(pkg.to_string(), r.clone());
            if let Some(cap) = self.opts.max_running {
                evicted = Self::evict_excess(cap, &mut map, Some(pkg));
            }
            let len = map.len();
            drop(map);
            self.sync_idle_sig(len);
            r
        };
        drop(evicted);
        Ok(r)
    }

    /// Asks the extension of [source] one command (its language is put in after the command word),
    /// returning raw payload bytes after the `OK\n` marker.
    fn ask_bytes(&self, source: i64, word: &str, rest: &str) -> Result<Vec<u8>, String> {
        self.ask_bytes_with_limit(source, word, rest, self.opts.ask_limit)
    }

    fn ask_bytes_with_limit(&self, source: i64, word: &str, rest: &str, limit: Duration) -> Result<Vec<u8>, String> {
        self.ask_bytes_with_opts(source, word, rest, limit, false)
    }

    fn ask_bytes_with_opts(&self, source: i64, word: &str, rest: &str, limit: Duration, low_priority: bool) -> Result<Vec<u8>, String> {
        self.ask_bytes_audited_with_opts(source, word, rest, limit, low_priority).map(|(b, _)| b)
    }

    fn ask_bytes_audited_with_opts(
        &self,
        source: i64,
        word: &str,
        rest: &str,
        limit: Duration,
        low_priority: bool,
    ) -> Result<(Vec<u8>, Option<crate::instance::BytesAudit>), String> {
        let (pkg, lang) = self.find(source)?;
        let r = self.running(&pkg)?;
        r.in_use.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let guard = InUse(&r);
        let got = r.inst.ask_bytes_audited(&format!("{word} {lang} {}", arg(rest)), limit, low_priority);
        *r.last_used.lock().unwrap() = Instant::now();
        drop(guard);
        let mut evicted = Vec::new();
        {
            let mut map = self.running.lock().unwrap();
            if got.is_err() && !r.inst.alive() {
                // It stopped: the next request starts a fresh one.
                if map.get(&pkg).is_some_and(|x| Arc::ptr_eq(x, &r))
                    && let Some(dead) = map.remove(&pkg)
                {
                    evicted.push(dead);
                }
            }
            if let Some(cap) = self.opts.max_running {
                evicted.extend(Self::evict_excess(cap, &mut map, None));
            }
            let len = map.len();
            drop(map);
            self.sync_idle_sig(len);
        }
        drop(evicted);
        got
    }

    /// Asks the extension of [source] one command (its language is put in after the command word).
    fn ask(&self, source: i64, word: &str, rest: &str) -> Result<String, String> {
        self.ask_bytes(source, word, rest).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn ask_with_limit(&self, source: i64, word: &str, rest: &str, limit: Duration) -> Result<String, String> {
        self.ask_bytes_with_limit(source, word, rest, limit).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn ask_bg_limit(&self, source: i64, word: &str, rest: &str, limit: Duration) -> Result<String, String> {
        self.ask_bytes_with_opts(source, word, rest, limit.min(self.opts.ask_limit), true)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn ask_bg(&self, source: i64, word: &str, rest: &str) -> Result<String, String> {
        self.ask_bg_limit(source, word, rest, self.opts.ask_limit)
    }

    pub fn feed(&self, source: i64, feed: Feed, page: u32) -> Result<(Vec<Title>, bool), String> {
        self.feed_with_limit(source, feed, page, self.opts.ask_limit)
    }

    pub fn feed_with_limit(&self, source: i64, feed: Feed, page: u32, limit: Duration) -> Result<(Vec<Title>, bool), String> {
        let page = page.max(1);
        let text = match feed {
            Feed::Popular => self.ask_with_limit(source, "popular", &page.to_string(), limit)?,
            Feed::Latest => self.ask_with_limit(source, "latest", &page.to_string(), limit)?,
            Feed::Search(q) => self.ask_with_limit(source, "search", &format!("{page}\t{}", field(q)), limit)?,
            Feed::Filtered(q, f) if f.trim().is_empty() => self.ask_with_limit(source, "search", &format!("{page}\t{}", field(q)), limit)?,
            Feed::Filtered(q, f) => self.ask_with_limit(source, "search", &format!("{page}\t{}\t{}", field(q), field(f)), limit)?,
        };
        Ok(parse_feed(&text))
    }

    /// The source's filter list as JSON; "[]" when it has none or the module does not know the command.
    pub fn filters(&self, source: i64) -> Result<String, String> {
        Ok(json_array(&self.ask(source, "filters", "")?))
    }

    /// The extension's preference screen as a JSON array of rows `{kind, key, title, summary,
    /// enabled, value, entries, values}`: `group` (a heading), `info`, `switch` (value: bool),
    /// `text` (value: string), `list` (value: a stored string; entries: display names; values:
    /// stored strings), `multi` (value: array of stored strings). "[]" when it has none or the
    /// module is older.
    pub fn settings(&self, source: i64) -> Result<String, String> {
        Ok(json_array(&self.ask(source, "settings", "")?))
    }

    /// Saves one preference through the module (it writes it with `pref_set`, so it is kept per extension).
    pub fn set_setting(&self, source: i64, key: &str, value_json: &str) -> Result<(), String> {
        let got = self.ask(source, "setsetting", &format!("{}\t{}", field(key), field(value_json)))?;
        // The converter's answer is "OK" and nothing after it; "ok" is what older test modules said.
        let got = got.trim();
        if got.is_empty() || got.eq_ignore_ascii_case("ok") { Ok(()) } else { Err(got.to_string()) }
    }

    pub fn details(&self, source: i64, url: &str) -> Result<Title, String> {
        self.details_with_title(source, url, "")
    }

    pub fn details_with_title(&self, source: i64, url: &str, title: &str) -> Result<Title, String> {
        let text = if title.is_empty() {
            self.ask(source, "details", url)?
        } else {
            match self.ask(source, "details2", &format!("{}\t{}", field(url), field(title))) {
                Ok(got) if got.trim() == "unknown command" => self.ask(source, "details", url)?,
                Err(e) if e.contains("unknown command") => self.ask(source, "details", url)?,
                other => other?,
            }
        };
        Ok(parse_details(url, &text))
    }

    /// A title's page on its site, as the extension builds it (getMangaUrl / getAnimeUrl).
    /// None when the module predates the command or cannot say; the app then joins the
    /// site and the stored path itself.
    pub fn web_url(&self, source: i64, url: &str, title: &str) -> Option<String> {
        self.web_url_fast(source, url, title, self.opts.ask_limit)
    }

    /// Like [`Self::web_url`], but returns `None` immediately when the extension's runtime is
    /// already busy (e.g. during a library update check) and caps execution to `limit`, so
    /// "Open in browser" never stalls behind slow background fetches.
    pub fn web_url_fast(&self, source: i64, url: &str, title: &str, limit: Duration) -> Option<String> {
        if let Ok((pkg, _)) = self.find(source) {
            let busy = self
                .running
                .lock()
                .ok()
                .and_then(|map| map.get(&pkg).map(|r| r.in_use.load(std::sync::atomic::Ordering::Acquire) > 0))
                .unwrap_or(false);
            if busy {
                return None;
            }
        }
        let text = self.ask_with_limit(source, "weburl", &format!("{}\t{}", field(url), field(title)), limit).ok()?;
        text.lines()
            .find_map(|l| l.strip_prefix("url\t"))
            .map(|u| u.trim().to_string())
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
    }

    /// The chapters of a manga, or the episodes of an anime (asked for by its own word).
    pub fn chapters(&self, source: i64, url: &str) -> Result<Vec<Chapter>, String> {
        self.chapters_with_title(source, url, "")
    }

    pub fn chapters_with_title(&self, source: i64, url: &str, title: &str) -> Result<Vec<Chapter>, String> {
        self.chapters_with_title_opts(source, url, title, false)
    }

    /// Background library-update chapter fetch: runs in the extension VM's low-priority lane so
    /// foreground reader pages (`pages`, `image`, `image_bytes`) always preempt it immediately.
    pub fn chapters_with_title_bg(&self, source: i64, url: &str, title: &str) -> Result<Vec<Chapter>, String> {
        self.chapters_with_title_opts(source, url, title, true)
    }

    fn chapters_with_title_opts(&self, source: i64, url: &str, title: &str, low_priority: bool) -> Result<Vec<Chapter>, String> {
        let (w2, w1) = if self.is_anime(source) { ("episodes2", "episodes") } else { ("chapters2", "chapters") };
        let call = |word: &str, rest: &str| {
            if low_priority {
                self.ask_bg_limit(source, word, rest, Duration::from_secs(45))
            } else {
                self.ask(source, word, rest)
            }
        };
        let text = if title.is_empty() {
            call(w1, url)?
        } else {
            match call(w2, &format!("{}\t{}", field(url), field(title))) {
                Ok(got) if got.trim() == "unknown command" => call(w1, url)?,
                Err(e) if e.contains("unknown command") => call(w1, url)?,
                other => other?,
            }
        };
        let mut list = parse_chapters(&text);
        if self.source_kind(source) == 2 {
            normalize_novel_chapters_order(&mut list);
        }
        Ok(list)
    }

    /// Whether the source lists anime (as its module said when it was installed).
    pub fn is_anime(&self, source: i64) -> bool {
        self.store.find_source(source).is_some_and(|(_, _, anime)| anime)
    }

    /// Media kind of an installed source (`0` manga, `1` anime, `2` novel).
    pub fn source_kind(&self, source: i64) -> i32 {
        self.store.find_source_kind(source).map_or(0, |(_, _, k)| k)
    }

    /// Base site URL reported by an installed source.
    pub fn source_site(&self, source: i64) -> Option<String> {
        self.store.source_site(source)
    }

    /// Fetches the raw HTML of a Light Novel chapter (LNReader `chapter_html` command).
    pub fn chapter_html(&self, source: i64, chapter_url: &str) -> Result<String, String> {
        self.ask(source, "chapter_html", chapter_url)
    }

    /// An episode's servers and their videos as the module's JSON array (see the module
    /// contract in the header): `[{name, token, lazy, videos: [video]}]`.
    pub fn videos(&self, source: i64, episode_url: &str) -> Result<String, String> {
        json_value(&self.ask_with_limit(source, "videos", episode_url, Duration::from_secs(25))?, true)
    }

    /// The videos of a server that was listed as lazy: a JSON array of videos.
    pub fn hoster(&self, source: i64, token: &str) -> Result<String, String> {
        json_value(&self.ask_with_limit(source, "hoster", token, Duration::from_secs(25))?, true)
    }

    /// A listed video made playable: one video as a JSON object, its address and headers filled in.
    pub fn resolve(&self, source: i64, token: &str) -> Result<String, String> {
        json_value(&self.ask_with_limit(source, "resolve", token, Duration::from_secs(25))?, false)
    }

    pub fn pages(&self, source: i64, url: &str) -> Result<Vec<PageRef>, String> {
        let pages = parse_pages(&self.ask(source, "pages", url)?);
        if pages.is_empty() { Err("the chapter has no pages".into()) } else { Ok(pages) }
    }

    /// Fallback request for online novel inline illustrations (or already-installed LNReader plugins
    /// whose module only implements `cover` instead of `image`).
    fn novel_image_fallback(&self, source: i64, image_url: &str) -> Result<Request, String> {
        if let Ok(req) = self.cover_request(source, image_url) {
            if !req.url.is_empty() {
                return Ok(req);
            }
        }
        let mut headers = Vec::new();
        if let Some(site) = self.source_site(source) {
            if !site.is_empty() {
                headers.push(("Referer".into(), site));
            }
        }
        Ok(Request {
            method: "GET".into(),
            url: image_url.to_string(),
            headers,
            body: Vec::new(),
        })
    }

    /// The request for a page's picture, as the extension makes it.
    pub fn image_request(&self, source: i64, page: &PageRef) -> Result<Request, String> {
        let is_http = page.image_url.starts_with("http://") || page.image_url.starts_with("https://");
        if self.source_kind(source) == 2 && is_http {
            return self.novel_image_fallback(source, &page.image_url);
        }
        match self.ask(source, "image", &format!("{}\t{}\t{}", page.index, arg(&page.url), arg(&page.image_url))) {
            Ok(s) => parse_request(&s),
            Err(e) if e.contains("unknown command") && is_http => self.novel_image_fallback(source, &page.image_url),
            Err(e) => Err(e),
        }
    }

    fn image_host_key(url: &str) -> Option<String> {
        // Never bypass URLs with a fragment (`#scramble`, `#key=...`) or loopback addresses.
        if url.contains('#') || Self::is_loopback_cover_url(url) {
            return None;
        }
        let after = url.split_once("://")?.1;
        let authority = after.split(['/', '?', '#']).next()?;
        let host = authority.rsplit('@').next()?.split(':').next()?.trim();
        (!host.is_empty()).then(|| host.to_ascii_lowercase())
    }

    fn apply_intercept_cache(&self, source: i64, req: &mut Request, intercept: bool) -> bool {
        if !intercept {
            return false;
        }
        let Some(host) = Self::image_host_key(&req.url) else {
            return true;
        };
        let state = self.intercept_cache.lock().unwrap().get(&(source, host)).cloned();
        if let Some(InterceptState::PassThrough(extra)) = state {
            for (k, v) in extra {
                if !req.headers.iter().any(|(ek, _)| ek.eq_ignore_ascii_case(&k)) {
                    req.headers.push((k, v));
                }
            }
            return false;
        }
        true
    }

    fn record_intercept_audit(&self, source: i64, expected_url: &str, audit: &crate::instance::BytesAudit) {
        let Some(host) = Self::image_host_key(&audit.url) else { return };
        let mut cache = self.intercept_cache.lock().unwrap();
        if matches!(cache.get(&(source, host.clone())), Some(InterceptState::Required)) {
            return;
        }
        let same_url = expected_url.is_empty() || audit.url == expected_url;
        if audit.passthrough && same_url {
            let extra: Vec<(String, String)> = audit
                .headers
                .iter()
                .filter(|(k, _)| {
                    !matches!(
                        k.to_ascii_lowercase().as_str(),
                        "cookie" | "accept-encoding" | "host" | "content-length" | "connection" | "cache-control" | "pragma"
                    )
                })
                .cloned()
                .collect();
            let first = !matches!(cache.get(&(source, host.clone())), Some(InterceptState::PassThrough(_)));
            cache.insert((source, host.clone()), InterceptState::PassThrough(extra));
            if first {
                log::info!("ext-js source {source} host {host}: image interceptor is pass-through, enabling parallel native downloads");
            }
        } else {
            cache.insert((source, host), InterceptState::Required);
        }
    }

    /// True when `(source, host)` was dynamically promoted to parallel native downloads.
    pub fn is_intercept_bypassed(&self, source: i64, url: &str) -> bool {
        let Some(host) = Self::image_host_key(url) else { return false };
        matches!(self.intercept_cache.lock().unwrap().get(&(source, host)), Some(InterceptState::PassThrough(_)))
    }

    /// Permanently revokes pass-through bypass for `(source, host)` if a direct fetch/decode ever fails.
    pub fn mark_intercept_required(&self, source: i64, url: &str) {
        let Some(host) = Self::image_host_key(url) else { return };
        self.intercept_cache.lock().unwrap().insert((source, host.clone()), InterceptState::Required);
        log::info!("ext-js source {source} host {host}: reverting to intercepted image_bytes");
    }

    /// The request for a page's picture and whether the source runs OkHttp image interceptors.
    pub fn image_request_info(&self, source: i64, page: &PageRef) -> Result<(Request, bool), String> {
        let is_http = page.image_url.starts_with("http://") || page.image_url.starts_with("https://");
        if self.source_kind(source) == 2 && is_http {
            return Ok((self.novel_image_fallback(source, &page.image_url)?, false));
        }
        let limit = Duration::from_secs(30).min(self.opts.ask_limit);
        let raw = match self.ask_with_limit(
            source,
            "image",
            &format!("{}\t{}\t{}", page.index, arg(&page.url), arg(&page.image_url)),
            limit,
        ) {
            Ok(s) => s,
            Err(e) if e.contains("unknown command") && is_http => {
                return Ok((self.novel_image_fallback(source, &page.image_url)?, false));
            }
            Err(e) => return Err(e),
        };
        let (mut req, intercept) = parse_request_info(&raw)?;
        let intercept = self.apply_intercept_cache(source, &mut req, intercept);
        Ok((req, intercept))
    }

    /// Fetches (and runs interceptors on) a page's picture inside the extension module.
    pub fn image_bytes(&self, source: i64, page: &PageRef) -> Result<Vec<u8>, String> {
        let limit = Duration::from_secs(45).min(self.opts.ask_limit);
        let (bytes, audit) = self.ask_bytes_audited_with_opts(
            source,
            "image_bytes",
            &format!("{}\t{}\t{}", page.index, arg(&page.url), arg(&page.image_url)),
            limit,
            false,
        )?;
        if let Some(a) = audit.as_ref() {
            self.record_intercept_audit(source, &page.image_url, a);
        }
        Ok(bytes)
    }

    /// Low-priority variant for intercepted cover images so they never preempt reader pages.
    pub fn cover_image_bytes(&self, source: i64, page: &PageRef) -> Result<Vec<u8>, String> {
        let limit = Duration::from_secs(30).min(self.opts.ask_limit);
        let (bytes, audit) = self.ask_bytes_audited_with_opts(
            source,
            "image_bytes",
            &format!("{}\t{}\t{}", page.index, arg(&page.url), arg(&page.image_url)),
            limit,
            true,
        )?;
        if let Some(a) = audit.as_ref() {
            self.record_intercept_audit(source, &page.image_url, a);
        }
        Ok(bytes)
    }

    pub fn is_loopback_cover_url(url: &str) -> bool {
        let u = url.trim_start();
        u.starts_with("http://127.0.0.1")
            || u.starts_with("https://127.0.0.1")
            || u.starts_with("http://localhost")
            || u.starts_with("https://localhost")
    }

    /// The request for a cover, with the source's headers and whether interceptors must handle it.
    pub fn cover_request_info(&self, source: i64, url: &str) -> (Request, bool) {
        if Self::is_loopback_cover_url(url) {
            return (Request { method: "GET".into(), url: url.to_string(), ..Default::default() }, true);
        }
        match self.ask_bg(source, "cover", url) {
            Ok(s) => match parse_request_info(&s) {
                Ok((mut req, intercept)) => {
                    let intercept = self.apply_intercept_cache(source, &mut req, intercept);
                    (req, intercept)
                }
                Err(_) => (Request { method: "GET".into(), url: url.to_string(), ..Default::default() }, false),
            },
            Err(_) => (Request { method: "GET".into(), url: url.to_string(), ..Default::default() }, false),
        }
    }

    /// The request for a cover, with the source's headers.
    pub fn cover_request(&self, source: i64, url: &str) -> Result<Request, String> {
        parse_request(&self.ask(source, "cover", url)?)
    }

    /// Ends instances unused for the idle limit; how many are still running.
    pub fn stop_idle(&self) -> usize {
        let mut map = self.running.lock().unwrap();
        map.retain(|pkg, r| {
            let busy = r.in_use.load(std::sync::atomic::Ordering::Acquire) > 0;
            let keep = r.inst.alive() && (busy || r.last_used.lock().unwrap().elapsed() < self.opts.idle_limit);
            if !keep {
                log::info!("extension {pkg} stopped (unused)");
            }
            keep
        });
        let left = map.len();
        drop(map);
        self.sync_idle_sig(left);
        left
    }

    /// Stops all cached running instances so the next request starts fresh (e.g. after
    /// earning new site cookies in a browser check, clearing stale in-module state).
    pub fn stop_all(&self) {
        self.running.lock().unwrap().clear();
        self.sync_idle_sig(0);
    }

    /// Stops only running instances whose sources belong to `host` (or a subdomain/parent of it),
    /// keeping unrelated warm VMs alive when solving a Cloudflare challenge for one site.
    pub fn stop_for_host(&self, host: &str) {
        let target = host.trim().trim_start_matches('.').to_ascii_lowercase();
        if target.is_empty() {
            return;
        }
        let target_base = registrable_tail(&target);
        let matching: std::collections::HashSet<String> = self
            .store
            .installed()
            .into_iter()
            .filter(|d| {
                d.sources.iter().any(|s| {
                    let Some(sh) = crate::jar::host_of(&s.site) else { return false };
                    sh == target
                        || sh.ends_with(&format!(".{target}"))
                        || target.ends_with(&format!(".{sh}"))
                        || (!target_base.is_empty() && registrable_tail(&sh) == target_base)
                })
            })
            .map(|d| d.pkg)
            .collect();
        if matching.is_empty() {
            return;
        }
        let left = {
            let mut map = self.running.lock().unwrap();
            map.retain(|pkg, _| !matching.contains(pkg));
            map.len()
        };
        self.sync_idle_sig(left);
    }

    /// Extensions running now.
    pub fn running_count(&self) -> usize {
        self.running.lock().unwrap().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_into_their_fields() {
        let (items, more) = parse_feed("hasNextPage\ttrue\n/t/1\tA\\tB\thttps://c/1.jpg\n/t/2\tTwo\t\n");
        assert!(more);
        assert_eq!(items[0].title, "A\tB");
        assert_eq!(items[1].thumbnail_url, "");
        let d = parse_details("/t/1", "title\tOne\nstatus\t2\ndescription\tline\\nline\\\\x\n");
        assert_eq!((d.title.as_str(), d.status, d.description.as_str()), ("One", 2, "line\nline\\x"));
        let c = parse_chapters("/c/1\tCh. 1\t1.5\t1700000000000\tTeam\n/c/2\tExtra\t-1.0\t0\t\n");
        assert_eq!((c[0].number, c[0].date, c[1].number), (1.5, 1700000000000, -1.0));
        assert_eq!(parse_pages("0\t\thttps://i/0.jpg\n1\t/p/1\t\n")[1], PageRef { index: 1, url: "/p/1".into(), image_url: String::new() });
        let r = parse_request("url\thttps://i/0.jpg\nheader\tReferer\thttps://site/\nheader\tCookie\ta=b\n").unwrap();
        assert_eq!(r.headers.len(), 2);
        assert!(parse_request("header\tx\ty\n").is_err());
        let (r2, ic) = parse_request_info("url\thttps://i/0.jpg\nintercept\ttrue\n").unwrap();
        assert_eq!(r2.url, "https://i/0.jpg");
        assert!(ic);
        assert!(!parse_request_info("url\thttps://i/0.jpg\n").unwrap().1);
        let s = parse_sources("6404943692147160087\tall\tMangaDex\ttrue\thttps://mangadex.org\ttrue\n-3\ten\tOld\n");
        assert_eq!((s[0].id, s[0].latest, s[1].latest, s[1].site.as_str()), (6404943692147160087, true, false, ""));
        assert!(s[0].settings && !s[1].settings);
    }

    #[test]
    fn novel_chapters_normalize_oldest_first_to_newest_first() {
        let mut list = vec![
            Chapter { url: "ch1".into(), name: "Chapter 1 - Starting Over".into(), number: 5.0, ..Default::default() },
            Chapter { url: "ch2".into(), name: "Chapter 2 - Next".into(), number: 4.0, ..Default::default() },
            Chapter { url: "ch3".into(), name: "Chapter 3 - End".into(), number: 3.0, ..Default::default() },
            Chapter { url: "as1".into(), name: "Gentle Snow After Story 1".into(), number: 2.0, ..Default::default() },
            Chapter { url: "as2".into(), name: "Gentle Snow After Story 2".into(), number: 1.0, ..Default::default() },
        ];
        normalize_novel_chapters_order(&mut list);
        assert_eq!(list[0].url, "as2");
        assert_eq!(list[0].number, 5.0);
        assert_eq!(list[4].url, "ch1");
        assert_eq!(list[4].number, 1.0);

        // Already newest-first stays untouched.
        normalize_novel_chapters_order(&mut list);
        assert_eq!(list[0].url, "as2");
        assert_eq!(list[4].url, "ch1");
    }
}

fn parse_chapter_num_from_name(name: &str) -> Option<f32> {
    let low = name.to_ascii_lowercase();
    for kw in ["chapter ", "ch. ", "ch.", "ch "] {
        if let Some(pos) = low.find(kw) {
            let after = low[pos + kw.len()..].trim_start();
            let num_str: String = after
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(n) = num_str.trim_end_matches('.').parse::<f32>() {
                if n.is_finite() && n >= 0.0 {
                    return Some(n);
                }
            }
        }
    }
    None
}

/// Ensures already-installed LNReader plugins that omitted `chapterNumber` (returning oldest-first
/// lists such as `Chapter 1 ... Chapter 3956`) are ordered newest-first in Holo Manga.
pub(crate) fn normalize_novel_chapters_order(list: &mut [Chapter]) {
    if list.len() < 2 {
        return;
    }
    let Some(first_num) = list.iter().find_map(|c| parse_chapter_num_from_name(&c.name)) else {
        return;
    };
    let Some(last_num) = list.iter().rev().find_map(|c| parse_chapter_num_from_name(&c.name)) else {
        return;
    };
    if first_num < last_num {
        let synthetic_desc = list[0].number > list[list.len() - 1].number;
        list.reverse();
        if synthetic_desc {
            let n = list.len();
            for (i, ch) in list.iter_mut().enumerate() {
                ch.number = (n - i) as f32;
            }
        }
    }
}
