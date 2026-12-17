//! Answers the app's requests for extensions, titles, chapters, pages, covers, videos,
//! downloads, Torrentio and app updates on worker threads; answers come back as [`Msg`]s.
//! Extensions run in-process via `holo-ext-wasm` (QuickJS / Apple JavaScriptCore).

use crate::anime;
use crate::convert;
use crate::episodes::{self, Client as _};
use crate::torrentio::{self, Torrentio};
use holo_ext_wasm::engine::{Engine, Feed, Options, PageRef};
use holo_ext_wasm::index;
use holo_ext_wasm::jar::{Jar, RoutedNet};
use holo_ext_wasm::net::{Net, Request, Web};
use manga_core::addons::{Addon, TORRENTIO_TOKEN, is_torrentio_source};
use manga_core::model::{ChapterItem, MangaItem, PageInfo, RepoExtension, SourceInfo};
use manga_core::ui::{AppCmd, BrowseFeed};
use manga_ext_host::repo;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// An answer for the window to hand to the app.
pub enum Msg {
    /// A report from the list-site worker (tracking).
    Tracking(holo_track::Event),
    /// A report from the optional DIY sync worker.
    Sync(holo_sync_client::Event),
    /// A report from the translation worker.
    Translate(holo_translate::worker::Event),
    /// The translation pack was downloaded: look at it again.
    TranslatePackChanged,
    /// What RTX can do here: video super resolution and HDR through the player, and whether
    /// there is an RTX card at all (for pages).
    Rtx { video: bool, hdr: bool, card: bool },
    /// News of an add-on's download, delete or size.
    Addon(AddonNews),
    /// A sharpened page or chapter.
    Sharpened(crate::sharpen::Done),
    /// The top bar's battery and Wi-Fi, read away from the window's thread.
    BigStatus(manga_core::ui::BigStatus),
    Sources(Vec<SourceInfo>),
    Feed { source_id: i64, page: i32, items: Vec<MangaItem>, more: bool, err: Option<String> },
    GlobalSearch { source_id: i64, query: String, items: Vec<MangaItem>, err: Option<String> },
    Details { item: Box<MangaItem>, err: Option<String> },
    Chapters { source_id: i64, url: String, chapters: Vec<ChapterItem>, err: Option<String> },
    PageList { source_id: i64, url: String, pages: Vec<PageInfo>, err: Option<String> },
    DownloadProgress { chapter_id: i64, done: i32, total: i32 },
    Hoster { token: String, json: String, err: String },
    /// A source's settings entries (see settings_panel).
    Settings { source: i64, json: String, err: String },
    /// The answer to `ResolveVideo { token }`; the hosts hand it to `on_video_resolved_for`.
    Resolved { token: String, json: String, err: String },
    /// The add-on's stats answer for the version `hash` (asked for), whole.
    TorrentStats { hash: String, json: String },
    /// A video's address ready to play, with any HTTP headers/cookies and separate audio tracks.
    PlayAt { url: String, title: String, resume_ms: i64, headers: Vec<(String, String)>, audio: Vec<(String, String)> },
    /// News from the video playing in the window.
    #[cfg(video)]
    Video(holo_rtx_player::engine::Note),
    /// A subtitle file's text, or why it didn't load.
    Subtitle { url: String, text: String, err: String },
    /// The bot-check browser window finished for `url` (cookies + UA already stored in the jar).
    WebClosed { url: String, err: Option<String> },
    /// A title's page, from its extension or the joined fallback: open it like any site page.
    OpenPage { url: String, title: String },
    /// A backup file the person chose: to write (`create`) or to restore.
    BackupPicked { path: String, create: bool, private: bool },
    /// Background DB save / library read reply.
    Db(manga_core::db_worker::DbReply),
    FolderPicked(String),
    /// Where automatic backups go.
    BackupFolderPicked(String),
    /// The chapter's folder, or an empty one and why it failed.
    DownloadDone { chapter_id: i64, dir: String, err: Option<String> },
    Page { key: String, index: i32, w: u32, h: u32, rgba: Vec<u8> },
    PageFailed { key: String, index: i32, err: String },
    PageSaved { place: Option<String>, err: Option<String> },
    /// A cover's pixels; 0 x 0 when it couldn't be had.
    Cover { key: String, w: u32, h: u32, rgba: Vec<u8> },
    Repo(String, Result<Vec<RepoExtension>, String>),
    /// A list's repo.json: (list address, its text).
    RepoMeta(String, String),
    Installed { pkg: String, ok: bool, msg: String },
    Removed { pkg: String, ok: bool, msg: String },
    /// The installed extensions' version codes, names and unpacked module checksums, by package.
    Versions(HashMap<String, i64>, HashMap<String, String>, HashMap<String, String>),
    Filters { source_id: i64, json: String },
    Videos { json: String, err: String },
    Toast(String),
    /// What the system's Reduce motion switch says (asked on a worker, never the window's thread).
    ReduceMotion(bool),
    /// A controller event, for big-screen mode (see pad.rs).
    Pad(manga_core::ui::PadEvent),
    /// App self-update check, download, install, or failure news.
    AppUpdate(AppUpdateNews),
}

/// What the desktop self-updater reports to the window.
#[derive(Debug)]
pub enum AppUpdateNews {
    Checked {
        quiet: bool,
        result: Result<Option<manga_core::app_update::ReleaseInfo>, String>,
    },
    Progress {
        done: u64,
        total: u64,
    },
    Installing,
    Ready {
        restart_needed: bool,
        note: String,
    },
    Cancelled,
    Failed(String),
}

/// What an add-on's host work reports to the Add-ons page.
#[derive(Debug)]
pub enum AddonNews {
    /// Bytes that have arrived, of the total (0 if not known).
    Progress { addon: manga_core::addons::Addon, done: u64, total: u64 },
    /// It stopped, and why.
    Failed(manga_core::addons::Addon, String),
    /// Cancel went through and the partial file is gone.
    Cancelled(manga_core::addons::Addon),
    /// Everything arrived.
    Done(manga_core::addons::Addon),
    /// The files are deleted.
    Deleted(manga_core::addons::Addon),
    /// What the files take on disk.
    Disk(manga_core::addons::Addon, u64),
    /// Found already on the disk when the app started (no "ready" notice for this).
    Here(manga_core::addons::Addon),
    /// A page's key, the first time the add-on was fetched from it (empty: it offers none).
    SourceKey(String, String),
    /// The answer to "is there a later add-on?": one line of JSON from `addon_source::check_json`.
    UpdateChecked(String),
    /// The add-on's program was replaced (the text is "restart" when it was running in this run of the app).
    Updated(String),
}

pub type Sender = Arc<dyn Fn(Msg) + Send + Sync>;

/// A few threads taking jobs in turn.
struct Pool {
    jobs: mpsc::Sender<Box<dyn FnOnce() + Send>>,
}

impl Pool {
    fn new(threads: usize, name: &'static str) -> Pool {
        let (jobs, rx) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..threads {
            let rx = rx.clone();
            let _ = std::thread::Builder::new().name(format!("{name}-{i}")).spawn(move || {
                loop {
                    let job = rx.lock().unwrap().recv();
                    let Ok(job) = job else { break };
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                        log::error!("a {name} job crashed");
                    }
                }
            });
        }
        Pool { jobs }
    }

    fn run(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }
}

/// Idle module instances stop after this long unused, giving their memory back.
pub const IDLE_LIMIT: Duration = Duration::from_secs(5 * 60);

/// How long a source's cover request headers are reused before asking the extension again.
const COVER_HEADERS_FOR: Duration = Duration::from_secs(10 * 60);

/// Covers are kept as squares this many pixels a side: desktop cards are bigger than the
/// phone's, so they get more than its 192.
pub const COVER_PX: u32 = 320;

struct Shared {
    engine: Engine,
    jar: Arc<Jar>,
    #[allow(dead_code)]
    net: Arc<dyn Net>,
    pnet: Option<Arc<RoutedNet>>,
    pictures: ureq::Agent,
    video: episodes::JarClient,
    cover_headers: Mutex<HashMap<i64, (Instant, Vec<(String, String)>, bool)>>,
    cover_intercept_lock: Mutex<()>,
    cancelled: Mutex<HashSet<i64>>,
    send: Sender,
    data: PathBuf,
    /// The Torrentio add-on, running: started by the first call that needs it, never before.
    torrentio: Mutex<Option<Arc<Torrentio>>>,
    /// The file it is checked against (the release values, or a test's).
    tio_pin: Mutex<torrentio::Pin>,
    /// Its download is running, and the Cancel button for it.
    tio_getting: std::sync::atomic::AtomicBool,
    /// A test's folder or address for the old-way files, in place of the old release (None: the source).
    tio_base: Mutex<Option<String>>,
    tio_stop: crate::addons::Stop,
    /// The add-on's settings as the app last said them: posted when it starts and on change.
    tio_settings: Mutex<Option<Value>>,
    app_update_stop: crate::addons::Stop,
    /// Incremented whenever a new global/migrate search starts so older queued jobs skip immediately.
    search_epoch: std::sync::atomic::AtomicU64,
    /// Incremented when closing the reader or changing chapters so stale queued page jobs skip.
    page_epoch: std::sync::atomic::AtomicU64,
    /// Incremented on each fresh source feed request (page <= 1) so stale in-flight responses drop.
    feed_epoch: std::sync::atomic::AtomicU64,
}

pub struct Host {
    shared: Arc<Shared>,
    lists: Pool,
    search: Pool,
    images: Pool,
    /// Two chapters at a time, so a big queue doesn't crowd out browsing.
    downloads: Pool,
    /// The add-on's quick calls (numbers, close), apart from the busy lists.
    tio_calls: Pool,
    /// The player's close has a place of its own, so a stats call that hangs never holds it back.
    tio_close: Pool,
    db_worker: Option<manga_core::db_worker::DbWorker>,
}

fn image_ext(bytes: &[u8]) -> Result<&'static str, String> {
    manga_core::avif::image_ext(bytes)
}

fn decode(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    manga_core::avif::decode_rgba(bytes)
}

fn some_err<T>(r: &Result<T, String>) -> Option<String> {
    r.as_ref().err().cloned()
}

/// Chapters still downloading when the app last closed (`downloads/s*/m*/c*.part`).
fn remove_half_downloads(downloads: &Path) {
    let dirs = |p: &Path| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    for source in dirs(downloads) {
        for manga in dirs(&source) {
            for ch in dirs(&manga) {
                if ch.extension().is_some_and(|e| e == "part") {
                    let _ = std::fs::remove_dir_all(&ch);
                }
            }
        }
    }
}

impl Shared {
    fn send(&self, m: Msg) {
        (self.send)(m)
    }

    fn downloads(&self) -> PathBuf {
        self.data.join("downloads")
    }

    /// The Torrentio add-on, started first if it isn't running (and only if it is downloaded).
    fn tio(&self) -> Result<Arc<Torrentio>, String> {
        let mut slot = self.torrentio.lock().unwrap();
        if let Some(t) = &*slot {
            if t.alive() {
                return Ok(t.clone());
            }
            *slot = None;
        }
        let pin = torrentio::pinned_in(&self.data, *self.tio_pin.lock().unwrap());
        if !torrentio::present(&self.data, &pin) {
            return Err(Addon::Torrentio.needs_line());
        }
        log::info!("starting the Torrentio add-on");
        let t = Arc::new(Torrentio::start_with(&self.data, &pin)?);
        if let Some(want) = self.tio_settings.lock().unwrap().clone() {
            if let Err(e) = t.set_settings(&want) {
                log::warn!("the add-on did not take its settings: {e}");
            }
        }
        *slot = Some(t.clone());
        Ok(t)
    }

    /// The add-on is running now (never starts it).
    fn tio_running(&self) -> Option<Arc<Torrentio>> {
        self.torrentio.lock().unwrap().clone().filter(|t| t.alive())
    }

    /// A list from the add-on's own catalogue.
    fn tio_feed(&self, source: i64, feed: BrowseFeed, query: &str, page: i32) -> Result<(Vec<MangaItem>, bool), String> {
        let (kind, q) = match feed {
            BrowseFeed::Popular => ("popular", ""),
            BrowseFeed::Latest => ("latest", ""),
            BrowseFeed::Search => ("search", query),
        };
        let answer = self.tio()?.feed(source, kind, page.max(1) as u32, q)?;
        let items = answer["items"].as_array().cloned().unwrap_or_default();
        let items = items.into_iter().filter_map(|v| serde_json::from_value::<MangaItem>(v).ok()).collect();
        Ok((items, answer["more"].as_bool().unwrap_or(false)))
    }

    /// The installed extensions' sources, version codes, names and checksums from disk metadata
    /// (never starts any WASM module).
    fn send_installed(&self) {
        let installed = self.engine.installed_with_checksums();
        let sources: Vec<SourceInfo> = installed
            .iter()
            .flat_map(|d| d.sources.iter().map(move |s| convert::source_info(s, &d.pkg, d.nsfw != 0)))
            .collect();
        let codes = installed.iter().map(|d| (d.pkg.clone(), d.code)).collect();
        let names = installed.iter().map(|d| (d.pkg.clone(), d.version.clone())).collect();
        let checksums = installed.iter().filter_map(|d| d.module_sha256.clone().map(|sha| (d.pkg.clone(), sha))).collect();
        self.send(Msg::Sources(sources));
        self.send(Msg::Versions(codes, names, checksums));
    }

    /// A list of converted extensions, or marks a Mihon/Aniyomi APK list incompatible.
    fn repo(&self, url: &str) {
        if url == manga_core::ui::OFFICIAL_LIST {
            log::info!("extensions: fetching published list");
        }
        let ours = if url.trim_end_matches('/').ends_with(".json") { index::fetch(url) } else { Ok(None) };
        match ours {
            Ok(Some(entries)) => {
                let had_entries = !entries.is_empty();
                let supported: Vec<index::Entry> = entries
                    .into_iter()
                    .filter(|e| self.engine.supports_build(&e.build))
                    .collect();
                if had_entries && supported.is_empty() {
                    self.send(Msg::Repo(url.to_string(), Err(manga_core::ui::REPO_INCOMPATIBLE_MARKER.to_string())));
                    return;
                }
                self.engine.remember(url, &supported);
                let installed: HashMap<String, i64> = self.engine.installed().into_iter().map(|d| (d.pkg, d.code)).collect();
                let base = index::base_of(url);
                let list = supported
                    .iter()
                    .map(|e| RepoExtension {
                        name: e.name.clone(),
                        pkg: e.pkg.clone(),
                        apk: e.module.clone(),
                        lang: e.lang.clone(),
                        code: e.code,
                        version: e.version.clone(),
                        nsfw: e.nsfw,
                        repo_base_url: base.clone(),
                        repo_url: url.trim().trim_end_matches('/').to_string(),
                        installed_code: installed.get(&e.pkg).copied().unwrap_or(0),
                        installed_version: String::new(),
                        unpacked_sha256: (!e.unpacked_sha256.is_empty()).then(|| e.unpacked_sha256.clone()),
                        installed_sha256: None,
                        source_ids: e.sources.iter().map(|s| s.id).collect(),
                        kind: i32::from(e.kind == "anime"),
                        stand_in: false,
                    })
                    .collect();
                self.send(Msg::Repo(url.to_string(), Ok(list)));
            }
            Ok(None) => {
                match repo::fetch(url) {
                    Ok(_) => {
                        if let Ok(text) = repo::fetch_meta(&manga_core::ui::repo_meta_url(url)) {
                            self.send(Msg::RepoMeta(url.to_string(), text));
                        }
                        self.send(Msg::Repo(url.to_string(), Err(manga_core::ui::REPO_INCOMPATIBLE_MARKER.to_string())));
                    }
                    Err(e) => self.send(Msg::Repo(url.to_string(), Err(e))),
                }
            }
            Err(e) => self.send(Msg::Repo(url.to_string(), Err(e))),
        }
    }

    fn install(&self, module_url: &str, pkg: &str) {
        let t = Instant::now();
        let lower = module_url.split(['?', '#']).next().unwrap_or(module_url).to_ascii_lowercase();
        let is_converted = lower.ends_with(".js") || lower.ends_with(".js.gz");
        let r = if self.engine.entry_for(module_url).is_none() && !is_converted {
            Err("this extension has no converted version".to_string())
        } else {
            self.engine.install(module_url, pkg)
        };
        match r {
            Ok(d) => {
                log::info!("extension {pkg} {} installed in {} ms, {} sources", d.version, t.elapsed().as_millis(), d.sources.len());
                self.send(Msg::Installed { pkg: pkg.to_string(), ok: true, msg: d.code.to_string() });
                self.cover_headers.lock().unwrap().clear();
                self.send_installed();
            }
            Err(e) => {
                log::warn!("extension {pkg} not installed: {e}");
                self.send(Msg::Installed { pkg: pkg.to_string(), ok: false, msg: e });
            }
        }
    }

    fn remove(&self, pkg: &str) {
        match self.engine.remove(pkg) {
            Ok(()) => {
                self.send(Msg::Removed { pkg: pkg.to_string(), ok: true, msg: String::new() });
                self.cover_headers.lock().unwrap().clear();
                self.send_installed();
            }
            Err(e) => self.send(Msg::Removed { pkg: pkg.to_string(), ok: false, msg: e }),
        }
    }

    fn send_settings(&self, source: i64) {
        if is_torrentio_source(source) {
            return self.send(Msg::Settings { source, json: "[]".into(), err: String::new() });
        }
        let (json, err) = match self.engine.settings(source) {
            Ok(j) => (j, String::new()),
            Err(e) => ("[]".to_string(), e),
        };
        self.send(Msg::Settings { source, json, err });
    }

    /// Sends a picture or text request with the extension's headers and jar cookies, following redirects.
    fn fetch(&self, req: &Request) -> Result<Vec<u8>, String> {
        if let Some(net) = &self.pnet {
            return fetch_through(net.as_ref(), req);
        }
        let host = holo_ext_wasm::jar::host_of(&req.url).unwrap_or_else(|| "the site".into());
        let mut url = req.url.clone();
        for _ in 0..6 {
            let mut headers = req.headers.clone();
            self.jar.apply(&url, &mut headers, holo_ext_wasm::net::now_ms());
            let mut b = ureq::http::Request::builder().method("GET").uri(url.as_str());
            for (k, v) in &headers {
                if !k.eq_ignore_ascii_case("accept-encoding") && !k.eq_ignore_ascii_case("host") {
                    b = b.header(k.as_str(), v.as_str());
                }
            }
            let r = b.body(()).map_err(|e| e.to_string())?;
            let mut resp = self.pictures.run(r).map_err(|e| match e {
                ureq::Error::StatusCode(code) => format!("HTTP {code} from {host}"),
                other => format!("couldn't reach {host}: {other}"),
            })?;
            let status = resp.status().as_u16();
            let response_headers: Vec<(String, String)> = resp
                .headers()
                .iter()
                .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
                .collect();
            if matches!(status, 301 | 302 | 303 | 307 | 308)
                && let Some((_, loc)) = response_headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location"))
            {
                url = episodes::resolve_url(&url, loc);
                continue;
            }
            let body = resp.body_mut().with_config().limit(48 << 20).read_to_vec().map_err(|e| format!("the picture from {host} broke off: {e}"))?;
            let response = holo_ext_wasm::net::Response { status, headers: response_headers, body, ..Default::default() };
            if let Some(failure) = holo_ext_wasm::challenge::detect(&url, &response) {
                return Err(failure.wire());
            }
            if status >= 400 {
                return Err(format!("HTTP {status} from {host}"));
            }
            return Ok(response.body);
        }
        Err(format!("too many redirects from {host}"))
    }

    fn local_page(&self, key: String, index: i32, uri: &str) {
        match manga_core::local::decode_local_image(uri, 4096) {
            Ok((w, h, rgba)) => self.send(Msg::Page { key, index, w, h, rgba }),
            Err(err) => self.send(Msg::PageFailed { key, index, err }),
        }
    }

    fn fetch_page_bytes(&self, source: i64, index: i32, page_url: String, image_url: String) -> Result<Vec<u8>, String> {
        if source == manga_core::model::LOCAL_SOURCE_ID
            || image_url.starts_with("file://")
            || image_url.starts_with("cbz://")
        {
            return manga_core::local::read_local_image_bytes(&image_url);
        }
        let p = PageRef { index, url: page_url, image_url };
        let (req, intercept) = self.engine.image_request_info(source, &p)?;
        let cache_addr = if req.url.is_empty() { p.image_url.as_str() } else { req.url.as_str() };
        if cache_addr.starts_with("http") {
            let cf = self.data.join("pages").join(manga_core::disk_cache::page_cache_name(source, cache_addr));
            if let Some(cached) = manga_core::disk_cache::read_hit(&cf) {
                return Ok(cached);
            }
        }
        if intercept {
            self.engine.image_bytes(source, &p)
        } else {
            self.fetch(&req)
        }
    }

    fn page(&self, source: i64, key: String, index: i32, page_url: String, image_url: String, epoch: u64) {
        if self.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
            return;
        }
        let p = PageRef { index, url: page_url, image_url };
        let req_info = self.engine.image_request_info(source, &p);
        if self.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
            return;
        }
        let cache_addr = req_info.as_ref().map(|(r, _)| r.url.as_str()).unwrap_or(p.image_url.as_str());
        let pages_dir = self.data.join("pages");
        let cache_file = cache_addr
            .starts_with("http")
            .then(|| pages_dir.join(manga_core::disk_cache::page_cache_name(source, cache_addr)));
        if let Some(cf) = cache_file.as_ref()
            && let Some(cached) = manga_core::disk_cache::read_hit(cf)
            && let Ok((w, h, rgba)) = decode(&cached)
        {
            if self.page_epoch.load(std::sync::atomic::Ordering::Acquire) == epoch {
                self.send(Msg::Page { key, index, w, h, rgba });
            }
            return;
        }
        let fetched = req_info.and_then(|(req, intercept)| {
            if self.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                return Err(String::new());
            }
            if intercept {
                self.engine.image_bytes(source, &p)
            } else {
                self.fetch(&req)
            }
        });
        if self.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
            return;
        }
        let got = fetched.and_then(|b| {
            let decoded = decode(&b)?;
            if let Some(cf) = cache_file.as_ref() {
                let stored = manga_core::disk_cache::optimize_page_bytes(&b);
                if manga_core::disk_cache::write_atomic(cf, &stored).is_ok() {
                    manga_core::disk_cache::trim_lru(
                        &pages_dir,
                        manga_core::disk_cache::PAGE_CACHE_MAX_BYTES,
                        manga_core::disk_cache::PAGE_CACHE_TRIM_BYTES,
                    );
                }
            }
            Ok(decoded)
        });
        if self.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
            return;
        }
        match got {
            Ok((w, h, rgba)) => self.send(Msg::Page { key, index, w, h, rgba }),
            Err(err) => self.send(Msg::PageFailed { key, index, err }),
        }
    }

    fn cover_request_info(&self, source: i64, url: &str) -> (Request, bool) {
        let plain = Request { method: "GET".into(), url: url.to_string(), ..Default::default() };
        if is_torrentio_source(source) || source == manga_core::model::TRACKER_COVERS_SOURCE_ID {
            return (plain, false);
        }
        if !self.engine.installed().iter().any(|d| d.sources.iter().any(|s| s.id == source)) {
            return (plain, false);
        }
        if holo_ext_wasm::engine::Engine::is_loopback_cover_url(url) {
            return (plain, true);
        }
        if let Some((at, headers, intercept)) = self.cover_headers.lock().unwrap().get(&source) {
            if at.elapsed() < COVER_HEADERS_FOR {
                return (Request { headers: headers.clone(), ..plain }, *intercept);
            }
        }
        match self.engine.cover_request_info(source, url) {
            Ok((r, intercept)) => {
                let headers: Vec<(String, String)> = r.headers.into_iter().filter(|(k, _)| !k.eq_ignore_ascii_case("cookie")).collect();
                self.cover_headers.lock().unwrap().insert(source, (Instant::now(), headers.clone(), intercept));
                (Request { headers, ..plain }, intercept)
            }
            Err(e) => {
                log::info!("cover headers for {source}: {e}");
                (plain, false)
            }
        }
    }

    #[allow(dead_code)]
    fn cover_request(&self, source: i64, url: &str) -> Request {
        self.cover_request_info(source, url).0
    }

    fn fetch_cover_bytes(&self, source: i64, url: &str) -> Result<Vec<u8>, String> {
        if !url.starts_with("http") {
            return Err("no address".into());
        }
        let (req, intercept) = self.cover_request_info(source, url);
        if intercept {
            // Serialize intercepted cover fetches so 6 image workers don't queue ahead of reader pages.
            let _guard = self.cover_intercept_lock.lock().unwrap();
            let p = holo_ext_wasm::engine::PageRef { index: 0, url: String::new(), image_url: req.url.clone() };
            match self.engine.image_bytes(source, &p) {
                Ok(b) => return Ok(b),
                Err(err) => {
                    log::debug!("cover intercept fallback for {source} {url}: {err}");
                    if let Some(entry) = self.cover_headers.lock().unwrap().get_mut(&source) {
                        entry.2 = false;
                    }
                }
            }
        }
        self.fetch(&req)
    }

    fn cover(&self, source: i64, key: String, url: &str) {
        let dir = self.data.join("covers");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join(manga_core::disk_cache::cover_url_name(url));
        let key_file = key
            .starts_with("cov:")
            .then(|| dir.join(manga_core::disk_cache::cover_key_name(&key)));
        let cached = manga_core::disk_cache::read_hit(&file);
        let fresh = cached.is_none();
        let bytes = cached
            .ok_or_else(|| "cache miss".to_string())
            .or_else(|_| self.fetch_cover_bytes(source, url))
            .or_else(|err| {
                if let Some(kf) = key_file.as_ref()
                    && let Some(b) = manga_core::disk_cache::read_hit(kf)
                {
                    return Ok(b);
                }
                Err(err)
            });
        match bytes.and_then(|b| decode(&b)) {
            Ok((w, h, rgba)) => {
                if (w, h) != (COVER_PX, COVER_PX) || fresh {
                    let sq = manga_draw::shape::fit_cover_square(&rgba, w, h, COVER_PX);
                    if let Ok(encoded) = manga_core::disk_cache::encode_cover_jpeg(&sq, COVER_PX, 85) {
                        let _ = manga_core::disk_cache::write_atomic(&file, &encoded);
                        if let Some(kf) = key_file.as_ref() {
                            let _ = manga_core::disk_cache::write_atomic(kf, &encoded);
                        }
                    }
                    self.send(Msg::Cover { key, w: COVER_PX, h: COVER_PX, rgba: sq });
                } else {
                    self.send(Msg::Cover { key, w, h, rgba });
                }
            }
            Err(e) => {
                log::debug!("cover {url}: {e}");
                self.send(Msg::Cover { key, w: 0, h: 0, rgba: Vec::new() });
            }
        }
    }

    fn save_bytes(bytes: &[u8], part: &Path, index: usize) -> Result<(), String> {
        let ext = image_ext(bytes)?;
        std::fs::write(part.join(format!("{index:04}.{ext}")), bytes).map_err(|e| e.to_string())
    }

    fn save_page(&self, req: &Request, part: &Path, index: usize, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
        use std::io::{Read, Write};
        let mut response = self.video.open(req, 48 << 20)?;
        let mut prefix = Vec::new();
        response.body.by_ref().take(65536).read_to_end(&mut prefix).map_err(|e| e.to_string())?;
        let answer = holo_ext_wasm::net::Response { status: response.status, headers: response.headers, body: prefix, ..Default::default() };
        if let Some(failure) = holo_ext_wasm::challenge::detect(&req.url, &answer) {
            return Err(failure.wire());
        }
        if answer.status >= 400 {
            return Err(format!("HTTP {} from {}", answer.status, holo_ext_wasm::jar::host_of(&req.url).unwrap_or_else(|| "the site".into())));
        }
        let ext = image_ext(&answer.body)?;
        let mut file = std::fs::File::create(part.join(format!("{index:04}.{ext}"))).map_err(|e| e.to_string())?;
        if cancelled() {
            return Err("Cancelled".into());
        }
        file.write_all(&answer.body).map_err(|e| e.to_string())?;
        let mut buf = [0; 64 * 1024];
        loop {
            if cancelled() {
                return Err("Cancelled".into());
            }
            let n = response.body.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn download(&self, source: i64, manga: i64, chapter: i64, url: &str) -> Result<PathBuf, String> {
        let parent = self.downloads().join(format!("s{source}")).join(format!("m{manga}"));
        let done = parent.join(format!("c{chapter}"));
        let part = parent.join(format!("c{chapter}.part"));
        let _ = std::fs::remove_dir_all(&part);
        std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
        let r = (|| {
            let pages = self.engine.pages(source, url)?;
            if pages.is_empty() {
                return Err("No pages returned".to_string());
            }
            let total = pages.len() as i32;
            self.send(Msg::DownloadProgress { chapter_id: chapter, done: 0, total });
            for (i, p) in pages.into_iter().enumerate() {
                if self.cancelled.lock().unwrap().contains(&chapter) {
                    return Err("Cancelled".to_string());
                }
                let (req, intercept) = self.engine.image_request_info(source, &p).map_err(|e| format!("page {}: {e}", i + 1))?;
                if intercept {
                    let bytes = self.engine.image_bytes(source, &p).map_err(|e| format!("page {}: {e}", i + 1))?;
                    Self::save_bytes(&bytes, &part, i).map_err(|e| format!("page {}: {e}", i + 1))?;
                } else {
                    self.save_page(&req, &part, i, &|| self.cancelled.lock().unwrap().contains(&chapter))
                        .map_err(|e| format!("page {}: {e}", i + 1))?;
                }
                self.send(Msg::DownloadProgress { chapter_id: chapter, done: i as i32 + 1, total });
            }
            let _ = std::fs::remove_dir_all(&done);
            std::fs::rename(&part, &done).map_err(|e| e.to_string())
        })();
        if r.is_err() {
            let _ = std::fs::remove_dir_all(&part);
        }
        r.map(|_| done)
    }

    fn download_episode(&self, source: i64, manga: i64, chapter: i64, url: &str, quality: &str) -> Result<PathBuf, String> {
        if is_torrentio_source(source) {
            return Err("Saving episodes isn't available for this source.".to_string());
        }
        let (done, part) = episodes::dir_for(&self.downloads(), source, manga, chapter);
        std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
        let cancelled = || self.cancelled.lock().unwrap().contains(&chapter);
        let r = (|| {
            self.send(Msg::DownloadProgress { chapter_id: chapter, done: 0, total: 0 });
            let (mut cands, lazy) = episodes::candidates(&self.engine.videos(source, url)?);
            if cands.is_empty() {
                for tok in lazy {
                    if let Ok(j) = self.engine.hoster(source, &tok) {
                        cands.extend(episodes::videos_of(&serde_json::from_str(&j).unwrap_or_default()));
                    }
                }
            }
            let mut stream: Option<episodes::Chosen> = None;
            let progress = |d: i32, t: i32| self.send(Msg::DownloadProgress { chapter_id: chapter, done: d, total: t });
            for i in episodes::download_order(&cands, quality) {
                if cancelled() {
                    return Err("Cancelled".into());
                }
                let Some(ch) = self.engine.resolve(source, &cands[i].token).ok().and_then(|j| episodes::chosen_from(&j)) else { continue };
                if episodes::looks_hls(&ch.title, &ch.url) {
                    stream.get_or_insert(ch);
                    continue;
                }
                if episodes::download_file(&self.video, &ch, &part, &progress, &cancelled)? {
                    episodes::finish(&self.video, &ch, &part, "video.mp4")?;
                    let _ = std::fs::remove_dir_all(&done);
                    std::fs::rename(&part, &done).map_err(|e| e.to_string())?;
                    return Ok(done.clone());
                }
                let _ = std::fs::remove_file(part.join("video.mp4"));
                stream.get_or_insert(ch);
            }
            let Some(ch) = stream else { return Err("No downloadable video for this episode".to_string()) };
            let video_name = episodes::download_hls(&self.video, &ch, quality, &part, &progress, &cancelled)?;
            episodes::finish(&self.video, &ch, &part, video_name)?;
            let _ = std::fs::remove_dir_all(&done);
            std::fs::rename(&part, &done).map_err(|e| e.to_string())?;
            Ok(done.clone())
        })();
        if r.as_ref().is_err_and(|e| e == "Cancelled") {
            let _ = std::fs::remove_dir_all(&part);
        }
        r
    }
}

fn desktop_js_engines() -> (Arc<dyn holo_ext_wasm::js::JsEngine>, Arc<dyn holo_ext_wasm::vm::JsModuleRunner>) {
    #[cfg(target_os = "macos")]
    {
        let jsc = Arc::new(holo_ext_wasm::js::jsc::Jsc);
        (jsc.clone(), jsc)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let qjs = Arc::new(holo_ext_wasm::js::quickjs::QuickJsEngine);
        (qjs.clone(), qjs)
    }
}

impl Host {
    /// Ready to take requests. Converted extensions run in-process via `holo-ext-wasm`
    /// and stop idle instances after `idle_limit`.
    pub fn start(data: &Path, idle_limit: Duration, send: Sender) -> Host {
        let jar = Arc::new(Jar::new(Some(data.join("site-cookies.json"))));
        // Passes kept by older builds named the site without its dot (one address only).
        let widened = jar.widen_bare_domains();
        if widened > 0 {
            log::info!("site cookies: {widened} kept for one address now cover their whole site");
        }
        let rust_only = std::env::args().any(|a| a == "--rust-client");
        let native = (!rust_only).then(crate::native_net::Native::available).flatten();
        let route = Arc::new(RoutedNet {
            web: Arc::new(Web::default()),
            native,
            jar: jar.clone(),
            prefer_native: !rust_only,
        });
        let net: Arc<dyn Net> = route.clone();
        let opts = Options { idle_limit, ..Options::default() };
        let (js, js_module) = desktop_js_engines();
        let engine = Engine::new(data.join("extensions"), net.clone(), opts)
            .with_js(js)
            .with_js_module(js_module);
        Host::with_parts(data, engine, jar, net, Some(route), send)
    }

    #[cfg(test)]
    pub fn with_engine(data: &Path, engine: Engine, jar: Arc<Jar>, net: Arc<dyn Net>, send: Sender) -> Host {
        Host::with_parts(data, engine, jar, net, None, send)
    }

    fn with_parts(data: &Path, engine: Engine, jar: Arc<Jar>, net: Arc<dyn Net>, pnet: Option<Arc<RoutedNet>>, send: Sender) -> Host {
        let _ = std::fs::create_dir_all(data);
        remove_half_downloads(&data.join("downloads"));
        let pictures: ureq::Agent = holo_securedns::with_lookup(
            ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(60)))
                .max_redirects(0)
                .http_status_as_error(false),
        );
        let video_agent: ureq::Agent = holo_securedns::with_lookup(
            ureq::Agent::config_builder()
                .timeout_global(None)
                .timeout_connect(Some(Duration::from_secs(30)))
                .timeout_recv_response(Some(Duration::from_secs(60)))
                .max_redirects(0)
                .http_status_as_error(false),
        );
        let video = episodes::JarClient { agent: video_agent, jar: jar.clone() };
        let shared = Arc::new(Shared {
            engine,
            jar,
            net,
            pnet,
            pictures,
            video,
            cover_headers: Mutex::default(),
            cover_intercept_lock: Mutex::default(),
            cancelled: Mutex::default(),
            send,
            data: data.to_path_buf(),
            torrentio: Mutex::new(None),
            tio_pin: Mutex::new(torrentio::pinned()),
            tio_getting: std::sync::atomic::AtomicBool::new(false),
            tio_base: Mutex::new(torrentio::base_override()),
            tio_stop: crate::addons::Stop::default(),
            tio_settings: Mutex::new(None),
            app_update_stop: crate::addons::Stop::default(),
            search_epoch: std::sync::atomic::AtomicU64::new(0),
            page_epoch: std::sync::atomic::AtomicU64::new(0),
            feed_epoch: std::sync::atomic::AtomicU64::new(0),
        });
        let weak = Arc::downgrade(&shared);
        let _ = std::thread::Builder::new().name("ext-idle".into()).spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(30));
                let Some(s) = weak.upgrade() else { break };
                s.engine.stop_idle();
            }
        });
        Host {
            shared,
            lists: Pool::new(4, "lists"),
            search: Pool::new(8, "search"),
            images: Pool::new(6, "images"),
            downloads: Pool::new(2, "downloads"),
            tio_calls: Pool::new(1, "tio-calls"),
            tio_close: Pool::new(1, "tio-close"),
            db_worker: None,
        }
    }

    /// Starts the dedicated SQLite worker thread when the library is on disk.
    pub fn start_db(&mut self, db_path: &Path) -> bool {
        if self.db_worker.is_some() {
            return true;
        }
        let send = self.shared.send.clone();
        self.db_worker = manga_core::db_worker::DbWorker::start(db_path, move |r| send(Msg::Db(r)));
        self.db_worker.is_some()
    }

    /// The site cookie jar shared by extension requests, downloads, covers, and playback.
    pub fn site_cookies(&self) -> Arc<Jar> {
        self.shared.jar.clone()
    }

    /// Stops cached extension instances so the next request starts fresh with newly earned cookies.
    pub fn reset_extensions(&self) {
        self.shared.engine.stop_all();
    }

    /// Downloads the Torrentio add-on from its release (or the test override), checked against
    /// the pinned size and sum. Only the Add-ons page asks for it.
    fn get_torrentio(&self, source: String, keys: String) {
        let s = self.shared.clone();
        if s.tio_getting.swap(true, Ordering::SeqCst) {
            return;
        }
        s.tio_stop.clear();
        let _ = std::thread::Builder::new().name("torrentio-get".into()).spawn(move || {
            let base_pin = *s.tio_pin.lock().unwrap();
            let say = |done: u64, total: u64| s.send(Msg::Addon(AddonNews::Progress { addon: Addon::Torrentio, done, total }));
            let old = || {
                torrentio::clear_record(&s.data);
                if torrentio::present(&s.data, &base_pin) {
                    return Ok(());
                }
                let base = s.tio_base.lock().unwrap().clone().unwrap_or_else(|| torrentio::BASE.to_string());
                let fetch = torrentio::fetcher(&base, base_pin.asset);
                torrentio::download(&s.data, &base_pin, &fetch, &say, &s.tio_stop)
            };
            let over = s.tio_base.lock().unwrap().clone();
            let r = if let Some(base) = over {
                torrentio::get_from_source(
                    &s.data,
                    &source,
                    &keys,
                    &|url, limit| torrentio::base_get(&base, url.rsplit('/').next().unwrap_or(""), limit),
                    &|name| torrentio::base_file(&base, name),
                    &say,
                    &s.tio_stop,
                    &|src, key| s.send(Msg::Addon(AddonNews::SourceKey(src.to_string(), key.to_string()))),
                    &old,
                )
            } else if torrentio::present(&s.data, &torrentio::pinned_in(&s.data, base_pin)) && torrentio::recorded_source(&s.data).as_deref() == Some(source.as_str()) {
                Ok(())
            } else {
                torrentio::get_from_source(
                    &s.data,
                    &source,
                    &keys,
                    &torrentio::http_get,
                    &|name| torrentio::source_fetcher(&source, name)(name),
                    &say,
                    &s.tio_stop,
                    &|src, key| s.send(Msg::Addon(AddonNews::SourceKey(src.to_string(), key.to_string()))),
                    &old,
                )
            };
            s.tio_getting.store(false, Ordering::SeqCst);
            s.send(Msg::Addon(match r {
                Ok(()) => AddonNews::Done(Addon::Torrentio),
                Err(e) if e == crate::addons::CANCELLED => AddonNews::Cancelled(Addon::Torrentio),
                Err(e) => AddonNews::Failed(Addon::Torrentio, e),
            }));
            s.send(Msg::Addon(AddonNews::Disk(Addon::Torrentio, crate::addons::dir_bytes(&torrentio::dir(&s.data)))));
        });
    }

    fn check_torrentio_update(&self, source: String, keys: String) {
        let s = self.shared.clone();
        let _ = std::thread::Builder::new().name("torrentio-check".into()).spawn(move || {
            let base_pin = *s.tio_pin.lock().unwrap();
            let over = s.tio_base.lock().unwrap().clone();
            let answer = match over {
                Some(base) => torrentio::check_update(&s.data, &source, &keys, &|url, limit| torrentio::base_get(&base, url.rsplit('/').next().unwrap_or(""), limit), base_pin),
                None => torrentio::check_update(&s.data, &source, &keys, &torrentio::http_get, base_pin),
            };
            s.send(Msg::Addon(AddonNews::UpdateChecked(answer)));
        });
    }

    fn update_torrentio(&self, source: String, keys: String) {
        let s = self.shared.clone();
        if s.tio_getting.swap(true, Ordering::SeqCst) {
            return;
        }
        s.tio_stop.clear();
        let _ = std::thread::Builder::new().name("torrentio-update".into()).spawn(move || {
            let say = |done: u64, total: u64| s.send(Msg::Addon(AddonNews::Progress { addon: Addon::Torrentio, done, total }));
            let no_list = || Err("The page has no add-on list.".to_string());
            let learn = |src: &str, key: &str| s.send(Msg::Addon(AddonNews::SourceKey(src.to_string(), key.to_string())));
            if let Some(running) = s.torrentio.lock().unwrap().take() {
                running.stop();
            }
            let over = s.tio_base.lock().unwrap().clone();
            let r = match over {
                Some(base) => torrentio::get_from_source(
                    &s.data,
                    &source,
                    &keys,
                    &|url, limit| torrentio::base_get(&base, url.rsplit('/').next().unwrap_or(""), limit),
                    &|name| torrentio::base_file(&base, name),
                    &say,
                    &s.tio_stop,
                    &learn,
                    &no_list,
                ),
                None => torrentio::get_from_source(&s.data, &source, &keys, &torrentio::http_get, &|name| torrentio::source_fetcher(&source, name)(name), &say, &s.tio_stop, &learn, &no_list),
            };
            s.tio_getting.store(false, Ordering::SeqCst);
            s.send(Msg::Addon(match r {
                Ok(()) => AddonNews::Updated(String::new()),
                Err(e) if e == crate::addons::CANCELLED => AddonNews::Cancelled(Addon::Torrentio),
                Err(e) => AddonNews::Failed(Addon::Torrentio, e),
            }));
            s.send(Msg::Addon(AddonNews::Disk(Addon::Torrentio, crate::addons::dir_bytes(&torrentio::dir(&s.data)))));
        });
    }

    fn delete_torrentio(&self) {
        let s = self.shared.clone();
        let _ = std::thread::Builder::new().name("torrentio-delete".into()).spawn(move || {
            let running = s.torrentio.lock().unwrap().take();
            match torrentio::delete(&s.data, running) {
                Ok(()) => s.send(Msg::Addon(AddonNews::Deleted(Addon::Torrentio))),
                Err(e) => s.send(Msg::Toast(e)),
            }
        });
    }

    /// Changes one of a source's settings, then sends its entries again.
    pub fn set_setting(&self, source: i64, key: String, value: Value) {
        let s = self.shared.clone();
        self.lists.run(move || {
            if let Err(e) = s.engine.set_setting(source, &key, &value.to_string()) {
                s.send(Msg::Toast(format!("Couldn't change the setting: {e}")));
            }
            s.send_settings(source);
        });
    }

    /// Saves the reader's current page image to a chosen file or automatically to Pictures/Holo Manga.
    pub fn save_page_image(
        &self,
        source_id: i64,
        page_index: i32,
        page_url: String,
        image_url: String,
        suggested_name: String,
        auto_dir: bool,
        dialog_title: String,
        filter_label: String,
    ) {
        let s = self.shared.clone();
        self.images.run(move || {
            let bytes = match s.fetch_page_bytes(source_id, page_index, page_url, image_url) {
                Ok(b) => b,
                Err(e) => {
                    s.send(Msg::PageSaved { place: None, err: Some(e) });
                    return;
                }
            };
            let ext = manga_core::local::image_extension(&bytes);
            let direct_dir = std::env::var_os("HOLO_SAVE_PAGE_DIR")
                .map(PathBuf::from)
                .or_else(|| auto_dir.then(|| default_pictures_dir(&s.data)));
            if let Some(dir) = direct_dir {
                match write_unique_page(&dir, &suggested_name, ext, &bytes) {
                    Ok(path) => s.send(Msg::PageSaved { place: Some(short_save_place(&path)), err: None }),
                    Err(e) => s.send(Msg::PageSaved { place: None, err: Some(e) }),
                }
                return;
            }
            let send = s.send.clone();
            let file_name = format!("{suggested_name}.{ext}");
            let _ = std::thread::Builder::new().name("save-page".into()).spawn(move || {
                let Some(path) = rfd::FileDialog::new()
                    .set_title(&dialog_title)
                    .set_file_name(&file_name)
                    .add_filter(&filter_label, &[ext])
                    .save_file()
                else {
                    return;
                };
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match std::fs::write(&path, &bytes) {
                    Ok(()) => send(Msg::PageSaved { place: Some(short_save_place(&path)), err: None }),
                    Err(e) => send(Msg::PageSaved { place: None, err: Some(e.to_string()) }),
                }
            });
        });
    }

    /// The gate a self-hosted server's tracker updates go through.
    pub fn gate(&self) -> crate::tracking_gate::WasmGate {
        let s_has = self.shared.clone();
        let s_set = self.shared.clone();
        crate::tracking_gate::WasmGate::new(
            self.shared.net.clone(),
            Arc::new(move |id| s_has.engine.installed().iter().any(|d| d.sources.iter().any(|x| x.id == id))),
            Arc::new(move |id| s_set.engine.settings(id)),
        )
    }

    #[cfg(test)]
    pub fn use_torrentio(&self, pin: torrentio::Pin, base: &str) {
        *self.shared.tio_pin.lock().unwrap() = pin;
        *self.shared.tio_base.lock().unwrap() = Some(base.to_string());
    }

    /// Takes on a request about the local folder source (`root`); gives back every other request.
    pub fn handle_local(&self, cmd: AppCmd, root: &str) -> Option<AppCmd> {
        use manga_core::{local, model::LOCAL_SOURCE_ID};
        let s = self.shared.clone();
        match cmd {
            AppCmd::FetchSourceFeed { source_id: LOCAL_SOURCE_ID, query, page, .. } => {
                let (root, q) = (PathBuf::from(root), query.trim().to_lowercase());
                let epoch = if page <= 1 {
                    s.feed_epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
                } else {
                    s.feed_epoch.load(std::sync::atomic::Ordering::Acquire)
                };
                self.lists.run(move || {
                    if s.feed_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let mut items = local::scan_local_manga(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    if s.feed_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    s.send(Msg::Feed { source_id: LOCAL_SOURCE_ID, page, items, more: false, err: None });
                })
            }
            AppCmd::FetchGlobalSearch { source_id: LOCAL_SOURCE_ID, query } | AppCmd::FetchMigrateMatch { source_id: LOCAL_SOURCE_ID, query } => {
                let (root, q) = (PathBuf::from(root), query.trim().to_lowercase());
                let epoch = s.search_epoch.load(std::sync::atomic::Ordering::Acquire);
                self.search.run(move || {
                    if s.search_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let mut items = local::scan_local_manga(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    s.send(Msg::GlobalSearch { source_id: LOCAL_SOURCE_ID, query, items, err: None });
                })
            }
            AppCmd::FetchMangaDetails { source_id: LOCAL_SOURCE_ID, .. } => {}
            AppCmd::FetchChapters { source_id: LOCAL_SOURCE_ID, manga_url, .. } => self.lists.run(move || {
                let chapters = local::scan_local_chapters(Path::new(&manga_url));
                s.send(Msg::Chapters { source_id: LOCAL_SOURCE_ID, url: manga_url, chapters, err: None });
            }),
            AppCmd::FetchPageList { source_id: LOCAL_SOURCE_ID, chapter_url } => self.lists.run(move || {
                let pages = local::list_local_pages(Path::new(&chapter_url));
                let err = pages.is_empty().then(|| "No pages in this folder".to_string());
                s.send(Msg::PageList { source_id: LOCAL_SOURCE_ID, url: chapter_url, pages, err });
            }),
            other => return Some(other),
        }
        None
    }

    /// Takes on an app request about extensions; gives back the ones that are the window's.
    pub fn handle(&self, cmd: AppCmd) -> Option<AppCmd> {
        let s = self.shared.clone();
        match cmd {
            cmd @ (AppCmd::SaveCheckAnswer(_) | AppCmd::ReadLibrary(_)) => match self.db_worker.as_ref() {
                Some(w) => return w.take(cmd),
                None => return Some(cmd),
            },
            AppCmd::ReloadExtensions | AppCmd::CheckExtensions => self.lists.run(move || s.send_installed()),
            AppCmd::FetchRepoIndex { repo_url } => self.lists.run(move || s.repo(&repo_url)),
            AppCmd::RemoveExtension { pkg_name } => self.lists.run(move || s.remove(&pkg_name)),
            AppCmd::InstallExtension { apk_url, pkg_name } => self.lists.run(move || s.install(&apk_url, &pkg_name)),
            AppCmd::FetchSourceFeed { source_id, feed, query, page, filters } => {
                let epoch = if page <= 1 {
                    s.feed_epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
                } else {
                    s.feed_epoch.load(std::sync::atomic::Ordering::Acquire)
                };
                self.lists.run(move || {
                    if s.feed_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let got = if is_torrentio_source(source_id) {
                        s.tio_feed(source_id, feed, &query, page)
                    } else {
                        let f = match feed {
                            BrowseFeed::Popular => Feed::Popular,
                            BrowseFeed::Latest => Feed::Latest,
                            BrowseFeed::Search => Feed::Filtered(&query, &filters),
                        };
                        let anime = s.engine.is_anime(source_id);
                        s.engine.feed(source_id, f, page.max(1) as u32).map(|(items, more)| {
                            (items.iter().map(|t| convert::manga_item(source_id, anime, t)).collect(), more)
                        })
                    };
                    if s.feed_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let err = some_err(&got);
                    let (items, more) = got.unwrap_or_default();
                    s.send(Msg::Feed { source_id, page, items, more, err });
                })
            }
            AppCmd::CancelGlobalSearch => {
                s.search_epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            AppCmd::FetchGlobalSearch { source_id, query } | AppCmd::FetchMigrateMatch { source_id, query } => {
                let epoch = s.search_epoch.load(std::sync::atomic::Ordering::Acquire);
                self.search.run(move || {
                    if s.search_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let got = if is_torrentio_source(source_id) {
                        s.tio_feed(source_id, BrowseFeed::Search, &query, 1).map(|(i, _)| i)
                    } else {
                        let anime = s.engine.is_anime(source_id);
                        s.engine.feed_with_limit(source_id, Feed::Search(&query), 1, Duration::from_secs(20)).map(|(items, _)| {
                            items.iter().map(|t| convert::manga_item(source_id, anime, t)).collect()
                        })
                    };
                    if s.search_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let err = some_err(&got);
                    s.send(Msg::GlobalSearch { source_id, query, items: got.unwrap_or_default(), err });
                });
            }
            AppCmd::FetchSourceFilters { source_id } => self.lists.run(move || {
                let json = if is_torrentio_source(source_id) {
                    "[]".into()
                } else {
                    s.engine.filters(source_id).unwrap_or_else(|e| {
                        log::info!("filters for {source_id}: {e}");
                        "[]".into()
                    })
                };
                s.send(Msg::Filters { source_id, json });
            }),
            AppCmd::OpenTitleWebsite { source_id, url, title, fallback } => self.lists.run(move || {
                let page = if is_torrentio_source(source_id) { None } else { s.engine.web_url(source_id, &url, &title) };
                s.send(Msg::OpenPage { url: page.unwrap_or(fallback), title });
            }),
            AppCmd::FetchMangaDetails { source_id, manga_url, manga_title } => self.lists.run(move || {
                let got = if is_torrentio_source(source_id) {
                    s.tio()
                        .and_then(|t| t.details(source_id, &manga_url))
                        .and_then(|v| serde_json::from_value(v).map_err(|e| format!("The add-on's answer couldn't be read: {e}")))
                } else {
                    let anime = s.engine.is_anime(source_id);
                    s.engine.details_with_title(source_id, &manga_url, &manga_title).map(|t| convert::manga_item(source_id, anime, &t))
                };
                let err = some_err(&got);
                s.send(Msg::Details { item: Box::new(got.unwrap_or_default()), err });
            }),
            AppCmd::FetchChapters { source_id, manga_url, manga_title, .. } => self.lists.run(move || {
                let got = if is_torrentio_source(source_id) {
                    s.tio()
                        .and_then(|t| t.episodes(source_id, &manga_url))
                        .and_then(|v| serde_json::from_value(v).map_err(|e| format!("The add-on's answer couldn't be read: {e}")))
                } else {
                    s.engine.chapters_with_title(source_id, &manga_url, &manga_title).map(|list| list.iter().map(convert::chapter_item).collect())
                };
                let err = some_err(&got);
                s.send(Msg::Chapters { source_id, url: manga_url, chapters: got.unwrap_or_default(), err });
            }),
            AppCmd::FetchPageList { source_id, chapter_url } => self.lists.run(move || {
                let got = if is_torrentio_source(source_id) {
                    Err("This source has no pages.".to_string())
                } else {
                    s.engine.pages(source_id, &chapter_url).map(|list| list.iter().map(convert::page_info).collect())
                };
                let err = some_err(&got);
                s.send(Msg::PageList { source_id, url: chapter_url, pages: got.unwrap_or_default(), err });
            }),
            AppCmd::CancelReaderPages => {
                s.page_epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            AppCmd::FetchPageImage { source_id, page_key, page_index, image_url, .. }
                if source_id == manga_core::model::LOCAL_SOURCE_ID || image_url.starts_with("file://") || image_url.starts_with("cbz://") =>
            {
                let epoch = s.page_epoch.load(std::sync::atomic::Ordering::Acquire);
                self.images.run(move || {
                    if s.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    s.local_page(page_key, page_index, &image_url);
                })
            }
            AppCmd::LoadDownloadedPages { source_id, chapter_url, downloaded_path, translated } => self.lists.run(move || {
                let dir = if translated { holo_translate::chapter::translated_dir(Path::new(&downloaded_path)) } else { PathBuf::from(&downloaded_path) };
                let pages = manga_core::local::list_local_pages(&dir);
                let err = pages.is_empty().then(|| "The downloaded pages are missing".to_string());
                s.send(Msg::PageList { source_id, url: chapter_url, pages, err });
            }),
            AppCmd::DownloadChapter { source_id, manga_id, chapter_id, chapter_url, .. } => {
                s.cancelled.lock().unwrap().remove(&chapter_id);
                self.downloads.run(move || {
                    let (dir, err) = match s.download(source_id, manga_id, chapter_id, &chapter_url) {
                        Ok(d) => (d.display().to_string(), None),
                        Err(e) => (String::new(), Some(e)),
                    };
                    s.cancelled.lock().unwrap().remove(&chapter_id);
                    s.send(Msg::DownloadDone { chapter_id, dir, err });
                })
            }
            AppCmd::DownloadEpisode { source_id, manga_id, chapter_id, episode_url, quality, .. } => {
                s.cancelled.lock().unwrap().remove(&chapter_id);
                self.downloads.run(move || {
                    let (dir, err) = match s.download_episode(source_id, manga_id, chapter_id, &episode_url, &quality) {
                        Ok(d) => (d.display().to_string(), None),
                        Err(e) => (String::new(), Some(e)),
                    };
                    s.cancelled.lock().unwrap().remove(&chapter_id);
                    s.send(Msg::DownloadDone { chapter_id, dir, err });
                })
            }
            AppCmd::LoadDownloadedEpisode { path } => self.lists.run(move || {
                let (json, err) = match std::fs::read_to_string(Path::new(&path).join("episode.json")) {
                    Ok(desc) => match manga_core::player::downloaded_servers_json(&path, &desc) {
                        Some(j) => (j, String::new()),
                        None => ("[]".to_string(), "The download is damaged; delete it and download again".to_string()),
                    },
                    Err(_) => ("[]".to_string(), "The downloaded file is missing; delete it and download again".to_string()),
                };
                s.send(Msg::Videos { json, err });
            }),
            AppCmd::ClearCoverCache => self.lists.run(move || {
                let _ = std::fs::remove_dir_all(s.data.join("covers"));
                let _ = std::fs::remove_dir_all(s.data.join("pages"));
            }),
            AppCmd::CancelDownload { chapter_id } => {
                s.cancelled.lock().unwrap().insert(chapter_id);
            }
            AppCmd::DeleteDownloadedChapter { downloaded_path } => self.lists.run(move || {
                let p = PathBuf::from(&downloaded_path);
                if p.starts_with(s.downloads()) {
                    let _ = std::fs::remove_dir_all(&p);
                }
            }),
            AppCmd::ClearAllDownloads => self.lists.run(move || {
                let _ = std::fs::remove_dir_all(s.downloads());
            }),
            AppCmd::FetchPageImage { source_id, page_key, page_index, page_url, image_url } => {
                let epoch = s.page_epoch.load(std::sync::atomic::Ordering::Acquire);
                self.images.run(move || s.page(source_id, page_key, page_index, page_url, image_url, epoch))
            }
            AppCmd::FetchCoverImage { source_id, cover_key, url } if source_id == manga_core::model::LOCAL_SOURCE_ID => self.images.run(move || {
                let msg = match manga_core::local::decode_local_image(&url, COVER_PX * 3) {
                    Ok((w, h, rgba)) => Msg::Cover { key: cover_key, w: COVER_PX, h: COVER_PX, rgba: manga_draw::shape::fit_cover_square(&rgba, w, h, COVER_PX) },
                    Err(_) => Msg::Cover { key: cover_key, w: 0, h: 0, rgba: Vec::new() },
                };
                s.send(msg);
            }),
            AppCmd::FetchCoverImage { source_id, cover_key, url } => self.images.run(move || s.cover(source_id, cover_key, &url)),
            AppCmd::FetchVideos { source_id, episode_url } => self.lists.run(move || {
                let (json, err) = if is_torrentio_source(source_id) {
                    match s.tio().and_then(|t| t.videos(source_id, &episode_url)) {
                        Ok(v) => (v.to_string(), String::new()),
                        Err(e) => ("[]".to_string(), e),
                    }
                } else {
                    match s.engine.videos(source_id, &episode_url) {
                        Ok(j) => (anime::wrap_servers(source_id, &j), String::new()),
                        Err(e) => ("[]".to_string(), e),
                    }
                };
                s.send(Msg::Videos { json, err });
            }),
            AppCmd::GetTorrentio { source, keys } => self.get_torrentio(source, keys),
            AppCmd::CheckTorrentioUpdate { source, keys, .. } => self.check_torrentio_update(source, keys),
            AppCmd::UpdateTorrentio { source, keys } => self.update_torrentio(source, keys),
            AppCmd::CancelAddon(Addon::Torrentio) => s.tio_stop.press(),
            AppCmd::TorrentioSettings { store_limit_bytes, up_limit_bps, mobile_data, torrentio_base } => {
                let want = json!({"store_limit_bytes": store_limit_bytes, "up_limit_bps": up_limit_bps, "mobile_data": mobile_data, "torrentio_base": torrentio_base});
                *s.tio_settings.lock().unwrap() = Some(want.clone());
                self.lists.run(move || {
                    if let Some(t) = s.tio_running() {
                        if let Err(e) = t.set_settings(&want) {
                            s.send(Msg::Toast(e));
                        }
                    }
                });
            }
            AppCmd::DeleteAddon(Addon::Torrentio) => self.delete_torrentio(),
            AppCmd::OpenSourceSettings { source_id } => self.lists.run(move || s.send_settings(source_id)),
            AppCmd::SetSourceSetting { source_id, key, value_json } => self.lists.run(move || {
                if let Err(e) = s.engine.set_setting(source_id, &key, &value_json) {
                    s.send(Msg::Toast(format!("Couldn't change the setting: {e}")));
                }
                s.send_settings(source_id);
            }),
            AppCmd::LoadHoster { token } if token.starts_with(TORRENTIO_TOKEN) => s.send(Msg::Hoster { token, json: "[]".into(), err: String::new() }),
            AppCmd::LoadHoster { token } => self.lists.run(move || {
                let got = anime::unwrap(&token)
                    .ok_or_else(|| "the server isn't known".to_string())
                    .and_then(|(src, t)| s.engine.hoster(src, t).map(|j| anime::wrap_videos(src, &j)));
                let (json, err) = match got {
                    Ok(j) => (j, String::new()),
                    Err(e) => ("[]".to_string(), e),
                };
                s.send(Msg::Hoster { token, json, err });
            }),
            AppCmd::ResolveVideo { token } => self.lists.run(move || {
                let (json, err) = if token.starts_with(TORRENTIO_TOKEN) {
                    match s.tio().and_then(|t| t.resolve(&token)) {
                        Ok(v) => (v.to_string(), String::new()),
                        Err(e) => (String::new(), e),
                    }
                } else {
                    match anime::unwrap(&token)
                        .ok_or_else(|| "the video isn't known".to_string())
                        .and_then(|(src, t)| s.engine.resolve(src, t).map(|j| anime::wrap_one(src, &j)))
                    {
                        Ok(j) => (j, String::new()),
                        Err(e) => (String::new(), e),
                    }
                };
                s.send(Msg::Resolved { token, json, err });
            }),
            AppCmd::PollTorrentStats { hash } => self.tio_calls.run(move || {
                let Some(t) = s.tio_running() else { return };
                if let Ok(v) = t.stats(&hash) {
                    s.send(Msg::TorrentStats { hash: hash.clone(), json: v.to_string() });
                }
            }),
            AppCmd::CloseTorrent => self.tio_close.run(move || {
                if let Some(t) = s.tio_running() {
                    let _ = t.close();
                }
            }),
            AppCmd::FetchSubtitle { url, .. } if url.starts_with("file://") => self.images.run(move || {
                let rest = url.strip_prefix("file://").unwrap_or(&url);
                let after = rest.strip_prefix("localhost/").or_else(|| rest.strip_prefix('/'));
                let path = match after {
                    Some(p)
                        if p.as_bytes().len() >= 3
                            && p.as_bytes()[0].is_ascii_alphabetic()
                            && p.as_bytes()[1] == b':'
                            && (p.as_bytes()[2] == b'/' || p.as_bytes()[2] == b'\\') =>
                    {
                        p
                    }
                    _ => rest,
                };
                let (text, err) = match std::fs::read_to_string(path) {
                    Ok(t) => (t, String::new()),
                    Err(e) => (String::new(), e.to_string()),
                };
                s.send(Msg::Subtitle { url, text, err });
            }),
            AppCmd::FetchSubtitle { url, headers } => self.images.run(move || {
                let req = Request { method: "GET".into(), url: url.clone(), headers, body: Vec::new() };
                let (text, err) = match s.fetch(&req) {
                    Ok(b) => (String::from_utf8_lossy(&b).into_owned(), String::new()),
                    Err(e) => (String::new(), e),
                };
                s.send(Msg::Subtitle { url, text, err });
            }),
            AppCmd::PlayVideo { url, mut headers, resume_ms, title, audio } => self.lists.run(move || {
                if url.starts_with("file://") || url.starts_with('/') {
                    return s.send(Msg::PlayAt { url, title, resume_ms, headers: Vec::new(), audio: Vec::new() });
                }
                if s.tio_running().is_some_and(|t| t.owns_url(&url)) {
                    return s.send(Msg::PlayAt { url, title, resume_ms, headers: Vec::new(), audio: Vec::new() });
                }
                s.jar.apply(&url, &mut headers, holo_ext_wasm::net::now_ms());
                let audio: Vec<(String, String)> = audio
                    .into_iter()
                    .filter(|t| t.url.starts_with("http"))
                    .map(|t| (t.url, t.lang))
                    .collect();
                s.send(Msg::PlayAt { url, title, resume_ms, headers, audio });
            }),
            AppCmd::CheckAppUpdate { include_prerelease, quiet } => self.lists.run(move || {
                let result = crate::app_update::check_release(include_prerelease);
                s.send(Msg::AppUpdate(AppUpdateNews::Checked { quiet, result }));
            }),
            AppCmd::DownloadAppUpdate { version: _, url, asset_name, size, sha256, checksums_url } => {
                s.app_update_stop.clear();
                self.downloads.run(move || {
                    let stage = s.data.join("app-update");
                    match crate::app_update::download_and_verify(&stage, &url, &asset_name, size, &sha256, &checksums_url, &s.app_update_stop, |done, total| {
                        s.send(Msg::AppUpdate(AppUpdateNews::Progress { done, total }));
                    }) {
                        Ok(path) => {
                            s.send(Msg::AppUpdate(AppUpdateNews::Installing));
                            match crate::app_update::apply_update(&path, crate::app_update::detect_target()) {
                                Ok((restart_needed, note)) => s.send(Msg::AppUpdate(AppUpdateNews::Ready { restart_needed, note })),
                                Err(e) => s.send(Msg::AppUpdate(AppUpdateNews::Failed(e))),
                            }
                        }
                        Err(e) if e == crate::addons::CANCELLED => s.send(Msg::AppUpdate(AppUpdateNews::Cancelled)),
                        Err(e) => s.send(Msg::AppUpdate(AppUpdateNews::Failed(e))),
                    }
                });
            }
            AppCmd::CancelAppUpdate => self.shared.app_update_stop.press(),
            other => return Some(other),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use holo_ext_wasm::net::Response;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        let img = image::RgbaImage::from_pixel(40, 60, image::Rgba([10, 200, 30, 255]));
        image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    fn serve(files: HashMap<String, Vec<u8>>, heads: Arc<Mutex<Vec<String>>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let Ok(mut s) = s else { break };
                let mut buf = vec![0u8; 8192];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                heads.lock().unwrap().push(head);
                match files.get(&path) {
                    Some(body) => {
                        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = s.write_all(body);
                    }
                    None => {
                        let _ = write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            }
        });
        format!("http://{addr}")
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("holo-desktop-wasm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    struct Site {
        pictures: String,
        anime: bool,
    }

    impl Net for Site {
        fn send(&self, req: &Request) -> Result<Response, String> {
            let cmd = req.url.strip_prefix("fake://").unwrap_or("");
            let p = &self.pictures;
            let body = match cmd.split(' ').next().unwrap_or("") {
                "version" => "OK\n2\n".to_string(),
                "sources" if self.anime => "OK\n77\ten\tFake\ttrue\thttps://fake.example\ttrue\tanime\n".to_string(),
                "sources" => "OK\n77\ten\tFake\ttrue\thttps://fake.example\ttrue\n".to_string(),
                "episodes" if self.anime => "OK\n/e/2\tEpisode 2\t2.0\t1700000000000\t\n/e/1\tEpisode 1\t1.0\t1690000000000\t\n".to_string(),
                "videos" => format!("OK\n[{{\"name\":\"Direct\",\"token\":\"h|0\",\"lazy\":false,\"videos\":[{{\"token\":\"v|0\",\"title\":\"1080p\",\"url\":\"{p}/a.mp4\",\"headers\":{{}},\"subtitles\":[{{\"url\":\"{p}/en.vtt\",\"lang\":\"en\"}}]}}]}},{{\"name\":\"Later\",\"token\":\"h|1\",\"lazy\":true,\"videos\":[]}}]\n"),
                "hoster" => "OK\n[{\"token\":\"v|1\",\"title\":\"720p\",\"url\":\"\"}]\n".to_string(),
                "resolve" => format!("OK\n{{\"token\":\"v|1\",\"title\":\"720p\",\"url\":\"{p}/b.mp4\",\"headers\":{{\"Referer\":\"https://fake.example/\"}},\"subtitles\":[{{\"url\":\"{p}/en.vtt\",\"lang\":\"en\"}}]}}\n"),
                "popular" => format!("OK\nhasNextPage\tfalse\n/t/1\tFirst\t{p}/c.png\n"),
                "details" => "OK\ntitle\tFirst\nauthor\tSomeone\nstatus\t1\n".to_string(),
                "chapters" => "OK\n/c/2\tChapter 2\t2.0\t1700000000000\t\n/c/1\tChapter 1\t1.0\t1690000000000\t\n".to_string(),
                "pages" if cmd.contains("/c/4") => "OK\n0\t\t/scrambled.png\n".to_string(),
                "pages" => "OK\n0\t\t/p0.png\n1\t\t/missing.png\n".to_string(),
                "image" if cmd.contains("/scrambled.png") => format!("OK\nurl\t{p}/scrambled.png\nintercept\ttrue\n"),
                "image" => {
                    let path = cmd.rsplit('\t').next().unwrap_or("");
                    format!("OK\nurl\t{p}{path}\nheader\tReferer\thttps://fake.example/\n")
                }
                "image_bytes" => {
                    let mut out = b"OK\n".to_vec();
                    out.extend_from_slice(&png());
                    return Ok(Response { status: 200, reason: "OK".into(), body: out, ..Default::default() });
                }
                "search" => format!("OK\nhasNextPage\tfalse\n/t/9\tFound {}\t\n", cmd.matches('\t').count()),
                "filters" => "OK\n[{\"type\":\"checkbox\",\"name\":\"Safe\",\"state\":true}]\n".to_string(),
                "settings" => "OK\n[{\"kind\":\"switch\",\"key\":\"saver\",\"title\":\"Data saver\",\"enabled\":true,\"value\":false}]\n".to_string(),
                "setsetting" => "OK\nok\n".to_string(),
                "cover" => format!("OK\nurl\t{p}/c.png\nheader\tReferer\thttps://fake.example/\nheader\tCookie\tk=v\n"),
                _ => "ERROR java.lang.IllegalStateException: unknown command\n".to_string(),
            };
            Ok(Response { status: 200, reason: "OK".into(), body: body.into_bytes(), ..Default::default() })
        }
    }

    struct Rig {
        host: Host,
        rx: mpsc::Receiver<Msg>,
        heads: Arc<Mutex<Vec<String>>>,
        base: String,
        dir: PathBuf,
    }

    fn rig(name: &str, anime: bool) -> Rig {
        let dir = temp_dir(name);
        let module = holo_ext_wasm::testing::fake_module_js(0).into_bytes();
        let sha: String = {
            use sha2::Digest;
            sha2::Sha256::digest(&module).iter().map(|x| format!("{x:02x}")).collect()
        };
        let list = format!(
            r#"{{"format":"holo-wasm-extensions","version":1,"extensions":[{{"name":"Fake","pkg":"test.fake","version":"1.0.3","code":3,"lang":"en","module":"fake.js","sha256":"{sha}","unpacked_sha256":"{sha}","size":{},"runtime":2,"build":"jsc","sources":[{{"id":"77","lang":"en"}}]}}]}}"#,
            module.len()
        );
        let heads = Arc::new(Mutex::new(Vec::new()));
        let files = HashMap::from([
            ("/index.json".to_string(), list.into_bytes()),
            ("/fake.js".to_string(), module),
            ("/c.png".to_string(), png()),
            ("/p0.png".to_string(), png()),
            ("/en.vtt".to_string(), b"WEBVTT\n\n00:00.000 --> 00:01.000\nHello\n".to_vec()),
            ("/b.mp4".to_string(), (0..3000u32).flat_map(|i| i.to_le_bytes()).collect()),
        ]);
        let base = serve(files, heads.clone());
        let jar = Arc::new(Jar::new(None));
        let net: Arc<dyn Net> = Arc::new(Site { pictures: base.clone(), anime });
        let (js, js_module) = desktop_js_engines();
        let engine = Engine::new(dir.join("extensions"), net.clone(), Options::default())
            .with_js(js)
            .with_js_module(js_module);
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let host = Host::with_engine(&dir, engine, jar, net, Arc::new(move |m| { let _ = tx.lock().unwrap().send(m); }));
        Rig { host, rx, heads, base, dir }
    }

    impl Rig {
        fn next(&self) -> Msg {
            self.rx.recv_timeout(Duration::from_secs(20)).expect("an answer")
        }

        fn install_fake(&self) {
            let url = format!("{}/index.json", self.base);
            assert!(self.host.handle(AppCmd::FetchRepoIndex { repo_url: url }).is_none());
            let Msg::Repo(_, Ok(list)) = self.next() else { panic!("expected repo list") };
            assert!(self.host.handle(AppCmd::InstallExtension { apk_url: list[0].apk.clone(), pkg_name: "test.fake".into() }).is_none());
            let Msg::Installed { ok: true, .. } = self.next() else { panic!("expected installed") };
            let Msg::Sources(_) = self.next() else { panic!("expected sources") };
            let Msg::Versions(_, _, checksums) = self.next() else { panic!("expected versions") };
            assert!(checksums.contains_key("test.fake"));
        }
    }

    #[test]
    fn manga_extension_installs_browses_reads_intercepts_and_removes() {
        let r = rig("manga", false);
        r.install_fake();

        assert!(r.host.handle(AppCmd::FetchSourceFeed { source_id: 77, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() }).is_none());
        let Msg::Feed { items, err: None, .. } = r.next() else { panic!("expected feed") };
        assert_eq!(items[0].title, "First");

        assert!(r.host.handle(AppCmd::FetchCoverImage { source_id: 77, cover_key: "k".into(), url: items[0].thumbnail_url.clone() }).is_none());
        let Msg::Cover { w, .. } = r.next() else { panic!("expected cover") };
        assert_eq!(w, COVER_PX);

        assert!(r.host.handle(AppCmd::FetchPageImage { source_id: 77, page_key: "p0".into(), page_index: 0, page_url: String::new(), image_url: "/p0.png".into() }).is_none());
        let Msg::Page { w: 40, h: 60, .. } = r.next() else { panic!("expected page") };

        // Intercepted page runs through image_bytes without hitting HTTP.
        let before = r.heads.lock().unwrap().len();
        assert!(r.host.handle(AppCmd::FetchPageImage { source_id: 77, page_key: "sc".into(), page_index: 0, page_url: String::new(), image_url: "/scrambled.png".into() }).is_none());
        let Msg::Page { w: 40, h: 60, .. } = r.next() else { panic!("expected intercepted page") };
        assert_eq!(r.heads.lock().unwrap().len(), before);

        // APK URLs are rejected with a clear message.
        assert!(r.host.handle(AppCmd::InstallExtension { apk_url: "https://example.org/x.apk".into(), pkg_name: "x".into() }).is_none());
        let Msg::Installed { ok: false, msg, .. } = r.next() else { panic!("expected install error") };
        assert!(msg.contains("converted version"), "{msg}");

        assert!(r.host.handle(AppCmd::RemoveExtension { pkg_name: "test.fake".into() }).is_none());
        let Msg::Removed { ok: true, .. } = r.next() else { panic!("expected removed") };
        let Msg::Sources(s) = r.next() else { panic!("expected empty sources") };
        assert!(s.is_empty());
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[test]
    fn anime_videos_headers_subtitles_and_episode_downloads_work_via_js() {
        let r = rig("anime", true);
        r.install_fake();

        // Site cookies from holo-browser flow into PlayAt headers.
        r.host.site_cookies().replace_for_site(
            &r.base,
            "WebView/Desktop",
            vec![holo_ext_wasm::jar::Cookie { domain: "127.0.0.1".into(), path: "/".into(), name: "cf".into(), value: "ok".into(), secure: false, expires_ms: 0 }],
        );

        assert!(r.host.handle(AppCmd::FetchVideos { source_id: 77, episode_url: "/e/1".into() }).is_none());
        let Msg::Videos { json, err } = r.next() else { panic!("expected videos") };
        assert!(err.is_empty() && json.contains("s77|h|1"), "{json}");

        assert!(r.host.handle(AppCmd::LoadHoster { token: "s77|h|1".into() }).is_none());
        let Msg::Hoster { json, err, .. } = r.next() else { panic!("expected hoster") };
        assert!(err.is_empty() && json.contains("s77|v|1"), "{json}");

        assert!(r.host.handle(AppCmd::ResolveVideo { token: "s77|v|1".into() }).is_none());
        let Msg::Resolved { json, err, .. } = r.next() else { panic!("expected resolved") };
        assert!(err.is_empty() && json.contains("/b.mp4"), "{json}");

        assert!(r.host.handle(AppCmd::PlayVideo {
            url: format!("{}/b.mp4", r.base),
            headers: vec![("Referer".into(), "https://fake.example/".into())],
            resume_ms: 500,
            title: "Ep 1".into(),
            audio: vec![],
        }).is_none());
        let Msg::PlayAt { headers, resume_ms: 500, .. } = r.next() else { panic!("expected playat") };
        assert!(headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("cookie") && v.contains("cf=ok")), "{headers:?}");
        assert!(headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("user-agent") && v == "WebView/Desktop"), "{headers:?}");

        assert!(r.host.handle(AppCmd::DownloadEpisode {
            source_id: 77,
            manga_id: 4,
            chapter_id: 9,
            episode_url: "/e/1".into(),
            episode_name: "Episode 1".into(),
            quality: "720".into(),
        }).is_none());
        let done_dir = loop {
            match r.next() {
                Msg::DownloadDone { chapter_id: 9, dir, err } => {
                    assert_eq!(err, None);
                    break dir;
                }
                _ => {}
            }
        };
        let p = PathBuf::from(&done_dir);
        assert!(p.join("video.mp4").is_file());
        assert!(p.join("sub0.vtt").is_file());
        assert!(p.join("episode.json").is_file());

        // Local downloaded subtitle reads cleanly.
        assert!(r.host.handle(AppCmd::FetchSubtitle { url: format!("file://{}/sub0.vtt", p.display()), headers: vec![] }).is_none());
        let Msg::Subtitle { text, err, .. } = r.next() else { panic!("expected subtitle") };
        assert!(err.is_empty() && text.contains("Hello"), "{text} {err}");
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[test]
    fn local_folder_source_works_without_extensions() {
        let r = rig("local", false);
        let root = r.dir.join("local");
        let ch = root.join("Berserk/Chapter 1");
        std::fs::create_dir_all(&ch).unwrap();
        std::fs::write(ch.join("001.png"), png()).unwrap();
        assert!(r.host.handle_local(AppCmd::FetchSourceFeed {
            source_id: manga_core::model::LOCAL_SOURCE_ID,
            feed: BrowseFeed::Popular,
            query: String::new(),
            page: 1,
            filters: String::new(),
        }, &root.display().to_string()).is_none());
        let Msg::Feed { items, err: None, .. } = r.next() else { panic!("expected local feed") };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Berserk");
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[test]
    fn js_extension_installs_browses_reads_intercepts_and_removes() {
        let dir = temp_dir("js");
        let heads = Arc::new(Mutex::new(Vec::new()));
        let png_bytes = png();
        let png_js_array: String = png_bytes.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(",");
        let mut files = HashMap::from([
            ("/c.png".to_string(), png_bytes.clone()),
            ("/p0.png".to_string(), png_bytes.clone()),
        ]);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let actual_base = format!("http://{}", listener.local_addr().unwrap());
        let script = format!(
            r#"function holoMain() {{
                var png = [{png_js_array}];
                while (true) {{
                    var n = holoHost.nextCmd();
                    if (n < 0) break;
                    var buf = new Uint8Array(n);
                    holoHost.take(buf, n);
                    var cmd = "";
                    for (var i = 0; i < buf.length; i++) cmd += String.fromCharCode(buf[i]);
                    var op = cmd.split(" ")[0];
                    if (op === "version") {{
                        holoHost.result("OK\n2\n");
                    }} else if (op === "sources") {{
                        holoHost.result("OK\n77\ten\tFakeJS\ttrue\thttps://fake.example\ttrue\n");
                    }} else if (op === "popular") {{
                        holoHost.result("OK\nhasNextPage\tfalse\n/t/1\tFirst JS\t{actual_base}/c.png\n");
                    }} else if (op === "cover") {{
                        // Regression: JS extensions with OkHttp interceptors (e.g. MangaDex) mark covers
                        // `intercept: true`, even though their `imageRequest` rejects cover URLs.
                        holoHost.result("OK\nurl\t{actual_base}/c.png\nintercept\ttrue\n");
                    }} else if (op === "image") {{
                        var u = cmd.split("\t").pop();
                        if (u === "/scrambled.png") {{
                            holoHost.result("OK\nurl\t{actual_base}/scrambled.png\nintercept\ttrue\n");
                        }} else {{
                            holoHost.result("OK\nurl\t{actual_base}" + u + "\n");
                        }}
                    }} else if (op === "image_bytes") {{
                        if (cmd.indexOf("/c.png") >= 0) {{
                            holoHost.result("ERROR IndexOutOfBoundsException\n");
                        }} else {{
                            var out = new Uint8Array(3 + png.length);
                            out[0] = 79; out[1] = 75; out[2] = 10;
                            out.set(png, 3);
                            holoHost.result(out, out.byteLength);
                        }}
                    }} else {{
                        holoHost.result("ERROR unknown op: " + op + "\n");
                    }}
                }}
            }}"#
        );
        let js_bytes = script.into_bytes();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&js_bytes).unwrap();
        let js_gz = gz.finish().unwrap();
        let sha_hex = |data: &[u8]| -> String {
            use sha2::Digest;
            sha2::Sha256::digest(data).iter().map(|x| format!("{x:02x}")).collect()
        };
        let list = format!(
            r#"{{"format":"holo-wasm-extensions","version":1,"extensions":[{{"name":"FakeJS","pkg":"test.jsfake","version":"1.0.3","code":3,"lang":"en","module":"fake.js.gz","encoding":"gzip","sha256":"{}","unpacked_sha256":"{}","size":{},"unpacked_size":{},"runtime":2,"build":"jsc","sources":[{{"id":"77","lang":"en"}}]}}]}}"#,
            sha_hex(&js_gz),
            sha_hex(&js_bytes),
            js_gz.len(),
            js_bytes.len(),
        );
        files.insert("/index.json".into(), list.into_bytes());
        files.insert("/fake.js.gz".into(), js_gz);
        let heads_srv = heads.clone();
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let Ok(mut s) = s else { break };
                let mut buf = vec![0u8; 8192];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                heads_srv.lock().unwrap().push(head);
                match files.get(&path) {
                    Some(body) => {
                        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = s.write_all(body);
                    }
                    None => {
                        let _ = write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            }
        });
        let jar = Arc::new(Jar::new(None));
        let net: Arc<dyn Net> = Arc::new(Site { pictures: actual_base.clone(), anime: false });
        let (js, js_module) = desktop_js_engines();
        let engine = Engine::new(dir.join("extensions"), net.clone(), Options::default())
            .with_js(js)
            .with_js_module(js_module);
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let host = Host::with_engine(&dir, engine, jar, net, Arc::new(move |m| { let _ = tx.lock().unwrap().send(m); }));
        let r = Rig { host, rx, heads, base: actual_base, dir };

        let url = format!("{}/index.json", r.base);
        assert!(r.host.handle(AppCmd::FetchRepoIndex { repo_url: url }).is_none());
        let Msg::Repo(_, Ok(list)) = r.next() else { panic!("expected repo list") };
        assert_eq!(list.len(), 1);
        assert!(r.host.handle(AppCmd::InstallExtension { apk_url: list[0].apk.clone(), pkg_name: "test.jsfake".into() }).is_none());
        let Msg::Installed { ok: true, .. } = r.next() else { panic!("expected installed") };
        let Msg::Sources(srcs) = r.next() else { panic!("expected sources") };
        assert_eq!(srcs.len(), 1);
        let Msg::Versions(_, _, checksums) = r.next() else { panic!("expected versions") };
        assert!(checksums.contains_key("test.jsfake"));
        assert!(r.dir.join("extensions/test.jsfake.js").is_file());

        assert!(r.host.handle(AppCmd::FetchSourceFeed { source_id: 77, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() }).is_none());
        let Msg::Feed { items, err: None, .. } = r.next() else { panic!("expected feed") };
        assert_eq!(items[0].title, "First JS");

        assert!(r.host.handle(AppCmd::FetchCoverImage { source_id: 77, cover_key: "k".into(), url: items[0].thumbnail_url.clone() }).is_none());
        let Msg::Cover { w, .. } = r.next() else { panic!("expected cover") };
        assert_eq!(w, COVER_PX);

        assert!(r.host.handle(AppCmd::FetchPageImage { source_id: 77, page_key: "p0".into(), page_index: 0, page_url: String::new(), image_url: "/p0.png".into() }).is_none());
        let Msg::Page { w: 40, h: 60, .. } = r.next() else { panic!("expected page") };

        let before = r.heads.lock().unwrap().len();
        assert!(r.host.handle(AppCmd::FetchPageImage { source_id: 77, page_key: "sc".into(), page_index: 0, page_url: String::new(), image_url: "/scrambled.png".into() }).is_none());
        let Msg::Page { w: 40, h: 60, .. } = r.next() else { panic!("expected intercepted page") };
        assert_eq!(r.heads.lock().unwrap().len(), before);

        assert!(r.host.handle(AppCmd::RemoveExtension { pkg_name: "test.jsfake".into() }).is_none());
        let Msg::Removed { ok: true, .. } = r.next() else { panic!("expected removed") };
        let Msg::Sources(s) = r.next() else { panic!("expected empty sources") };
        assert!(s.is_empty());
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[test]
    fn android_apk_repo_is_marked_incompatible_and_keeps_meta() {
        let dir = temp_dir("apk_incompat");
        let apk_list = br#"[{"name":"Tachiyomi: FakeAPK","pkg":"eu.fake.apk","apk":"fake.apk","lang":"en","code":1,"version":"1.0","nsfw":0,"sources":[{"id":"101","name":"Fake","lang":"en"}]}]"#.to_vec();
        let meta = br#"{"meta":{"name":"Keiyoushi APK"}}"#.to_vec();
        let heads = Arc::new(Mutex::new(Vec::new()));
        let base = serve(
            HashMap::from([
                ("/index.min.json".to_string(), apk_list),
                ("/repo.json".to_string(), meta),
            ]),
            heads,
        );
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let host = Host::start(&dir, Duration::from_secs(30), Arc::new(move |m| { let _ = tx.lock().unwrap().send(m); }));
        let url = format!("{base}/index.min.json");
        assert!(host.handle(AppCmd::FetchRepoIndex { repo_url: url.clone() }).is_none());

        let mut got_err = None;
        let mut got_meta = None;
        for _ in 0..4 {
            if let Ok(m) = rx.recv_timeout(Duration::from_secs(5)) {
                match m {
                    Msg::Repo(u, Err(e)) if u == url => got_err = Some(e),
                    Msg::RepoMeta(u, text) if u == url => got_meta = Some(text),
                    _ => {}
                }
            }
            if got_err.is_some() && got_meta.is_some() {
                break;
            }
        }
        assert_eq!(got_err.as_deref(), Some(manga_core::ui::REPO_INCOMPATIBLE_MARKER));
        assert!(got_meta.as_deref().is_some_and(|s| s.contains("Keiyoushi APK")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unique_page_path_avoids_overwrites_and_saves_bytes() {
        let dir = std::env::temp_dir().join(format!("holo-save-page-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p1 = super::write_unique_page(&dir, "Frieren_p001", "png", b"img1").unwrap();
        let p2 = super::write_unique_page(&dir, "Frieren_p001", "png", b"img2").unwrap();
        assert_eq!(p1.file_name().unwrap(), "Frieren_p001.png");
        assert_eq!(p2.file_name().unwrap(), "Frieren_p001_2.png");
        assert_eq!(std::fs::read(&p1).unwrap(), b"img1");
        assert_eq!(std::fs::read(&p2).unwrap(), b"img2");
        assert_eq!(super::short_save_place(&p1), format!("{}/Frieren_p001.png", dir.file_name().unwrap().to_string_lossy()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn default_pictures_dir(data: &Path) -> PathBuf {
    if let Some(pic) = std::env::var_os("XDG_PICTURES_DIR").filter(|v| !v.is_empty()).map(PathBuf::from) {
        return pic.join("Holo Manga");
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    if let Some(pic) = home.map(|h| h.join("Pictures")).filter(|p| p.parent().is_some_and(Path::is_dir)) {
        return pic.join("Holo Manga");
    }
    data.join("saved_pages")
}

fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..=9999 {
        let cand = dir.join(format!("{stem}_{n}.{ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    first
}

fn write_unique_page(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = unique_path(dir, stem, ext);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

fn short_save_place(path: &Path) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("page");
    match path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
        Some(dir) if !dir.is_empty() => format!("{dir}/{name}"),
        _ => name.to_string(),
    }
}

/// Sends a picture or text request through the extensions' routed network stack, following up to 6 redirects.
fn fetch_through(net: &dyn Net, req: &Request) -> Result<Vec<u8>, String> {
    let host = holo_ext_wasm::jar::host_of(&req.url).unwrap_or_else(|| "the site".into());
    let mut url = req.url.clone();
    for _ in 0..6 {
        let r = Request {
            method: "GET".into(),
            url: url.clone(),
            headers: req.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("accept-encoding") && !k.eq_ignore_ascii_case("host")).cloned().collect(),
            body: Vec::new(),
        };
        let response = net.send(&r)?;
        if matches!(response.status, 301 | 302 | 303 | 307 | 308)
            && let Some((_, loc)) = response.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location"))
        {
            url = episodes::resolve_url(&url, loc);
            continue;
        }
        if let Some(failure) = holo_ext_wasm::challenge::detect(&url, &response) {
            return Err(failure.wire());
        }
        if response.status >= 400 {
            return Err(format!("HTTP {} from {host}", response.status));
        }
        return Ok(response.body);
    }
    Err(format!("too many redirects from {host}"))
}
