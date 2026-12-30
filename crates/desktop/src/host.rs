//! Answers the app's requests for extensions, titles, chapters, pages, covers, videos,
//! downloads, Torrentio and app updates on worker threads; answers come back as [`Msg`]s.
//! Shared JS-extension worker logic lives in [`holo_js_host`].

use crate::episodes;
#[cfg(not(feature = "appstore"))]
use crate::torrentio::{self, Torrentio};
use holo_ext_js::engine::{Engine, Options};
use holo_ext_js::jar::{Jar, RoutedNet};
use holo_ext_js::net::{Net, Web};
use holo_ext_js::stream::Pool;
use holo_js_host::{HostConfig, HostCore, HostMsg, HostPaths, PoolSizes, SharedCore, write_unique_page};
use manga_core::addons::{Addon, TORRENTIO_TOKEN, is_torrentio_source};
use manga_core::model::{ChapterItem, MangaItem, PageInfo, RepoExtension, SourceInfo};
use manga_core::ui::{AppCmd, BrowseFeed};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// An answer for the window to hand to the app.
pub enum Msg {
    /// A report from the list-site worker (tracking).
    Tracking(holo_track::Event),
    /// A report from the optional DIY sync worker.
    Sync(holo_sync_client::Event),
    /// A live status update from the desktop embedded `holo-server` manager.
    DesktopServer(manga_core::ui::DesktopServerStatus),
    Ble(crate::ble::BleEvent),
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
    NovelChapter { source_id: i64, url: String, doc: Option<manga_core::novel::NovelDocument>, err: Option<String> },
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
    OpenPage { url: String, #[allow(dead_code)] title: String },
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
    ClipSaved { place: Option<String>, err: Option<String> },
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
    /// A website deep link (`holomanga://add-repo` or `holomanga://add-extension`).
    DeepLink(String),
    /// Live persistent cache pool usage + direct LAN cache peer status.
    CacheStatus {
        used_bytes: u64,
        files: usize,
        lan_key_set: bool,
        lan: holo_sync_client::LanCacheStatus,
        cloud: holo_sync_client::CloudCacheStatus,
    },
}

impl From<HostMsg> for Msg {
    fn from(m: HostMsg) -> Self {
        match m {
            HostMsg::Sources(v) => Msg::Sources(v),
            HostMsg::Versions(c, n, s) => Msg::Versions(c, n, s),
            HostMsg::Repo(u, r) => Msg::Repo(u, r),
            HostMsg::RepoMeta(u, t) => Msg::RepoMeta(u, t),
            HostMsg::Installed { pkg, ok, msg } => Msg::Installed { pkg, ok, msg },
            HostMsg::Removed { pkg, ok, msg } => Msg::Removed { pkg, ok, msg },
            HostMsg::Feed { source_id, page, items, more, err } => Msg::Feed { source_id, page, items, more, err },
            HostMsg::GlobalSearch { source_id, query, items, err } => Msg::GlobalSearch { source_id, query, items, err },
            HostMsg::Details { item, err } => Msg::Details { item, err },
            HostMsg::Chapters { source_id, url, chapters, err } => Msg::Chapters { source_id, url, chapters, err },
            HostMsg::PageList { source_id, url, pages, err } => Msg::PageList { source_id, url, pages, err },
            HostMsg::NovelChapter { source_id, url, doc, err } => Msg::NovelChapter { source_id, url, doc, err },
            HostMsg::Page { key, index, w, h, rgba } => Msg::Page { key, index, w, h, rgba },
            HostMsg::PageFailed { key, index, err } => Msg::PageFailed { key, index, err },
            HostMsg::Cover { key, w, h, rgba } => Msg::Cover { key, w, h, rgba },
            HostMsg::DownloadProgress { chapter_id, done, total } => Msg::DownloadProgress { chapter_id, done, total },
            HostMsg::DownloadDone { chapter_id, dir, err } => Msg::DownloadDone { chapter_id, dir, err },
            HostMsg::Filters { source_id, json } => Msg::Filters { source_id, json },
            HostMsg::Videos { json, err } => Msg::Videos { json, err },
            HostMsg::Hoster { token, json, err } => Msg::Hoster { token, json, err },
            HostMsg::Resolved { token, json, err } => Msg::Resolved { token, json, err },
            HostMsg::Subtitle { url, text, err } => Msg::Subtitle { url, text, err },
            HostMsg::Settings { source_id, json, err } => Msg::Settings { source: source_id, json, err },
            HostMsg::OpenPage { url, title } => Msg::OpenPage { url, title },
            HostMsg::CacheStatus { used_bytes, files, lan_key_set, lan, cloud } => {
                Msg::CacheStatus { used_bytes, files, lan_key_set, lan, cloud }
            }
            HostMsg::Toast(t) => Msg::Toast(t),
        }
    }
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
    Ready(crate::app_update::AppliedUpdate),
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

/// Idle module instances stop after this long unused, giving their memory back.
pub const IDLE_LIMIT: Duration = Duration::from_secs(5 * 60);

/// Covers are kept as squares this many pixels a side: desktop cards are bigger than the
/// phone's, so they get more than its 192.
pub const COVER_PX: u32 = 320;

struct DesktopExtra {
    core: Arc<SharedCore>,
    net: Arc<dyn Net>,
    send: Sender,
    data: PathBuf,
    #[cfg(not(feature = "appstore"))]
    /// The Torrentio add-on, running: started by the first call that needs it, never before.
    torrentio: Mutex<Option<Arc<Torrentio>>>,
    #[cfg(not(feature = "appstore"))]
    /// The file it is checked against (the release values, or a test's).
    tio_pin: Mutex<torrentio::Pin>,
    #[cfg(not(feature = "appstore"))]
    /// Its download is running, and the Cancel button for it.
    tio_getting: std::sync::atomic::AtomicBool,
    #[cfg(not(feature = "appstore"))]
    /// A test's folder or address for the old-way files, in place of the old release (None: the source).
    tio_base: Mutex<Option<String>>,
    #[cfg(not(feature = "appstore"))]
    tio_stop: crate::addons::Stop,
    #[cfg(not(feature = "appstore"))]
    /// The add-on's settings as the app last said them: posted when it starts and on change.
    tio_settings: Mutex<Option<Value>>,
    #[cfg(not(feature = "appstore"))]
    app_update_stop: crate::addons::Stop,
}

pub struct Host {
    core: HostCore,
    extra: Arc<DesktopExtra>,
    #[cfg(not(feature = "appstore"))]
    /// The add-on's quick calls (numbers, close), apart from the busy lists.
    tio_calls: Pool,
    #[cfg(not(feature = "appstore"))]
    /// The player's close has a place of its own, so a stats call that hangs never holds it back.
    tio_close: Pool,
    db_worker: Option<manga_core::db_worker::DbWorker>,
}

fn some_err<T>(r: &Result<T, String>) -> Option<String> {
    r.as_ref().err().cloned()
}

impl DesktopExtra {
    fn send(&self, m: Msg) {
        (self.send)(m)
    }

    fn downloads(&self) -> PathBuf {
        self.data.join("downloads")
    }

    #[cfg(not(feature = "appstore"))]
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

    #[cfg(not(feature = "appstore"))]
    /// The add-on is running now (never starts it).
    fn tio_running(&self) -> Option<Arc<Torrentio>> {
        self.torrentio.lock().unwrap().clone().filter(|t| t.alive())
    }

    #[cfg(not(feature = "appstore"))]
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

    fn download_episode(&self, source: i64, manga: i64, chapter: i64, url: &str, quality: &str) -> Result<PathBuf, String> {
        if is_torrentio_source(source) {
            return Err("Saving episodes isn't available for this source.".to_string());
        }
        let core = &self.core;
        let done = core.download_episode_with_hls(source, manga, chapter, url, quality, |ch, part, done, progress, cancelled| {
            let video_name = episodes::download_hls(core.video.as_ref(), ch, quality, part, progress, cancelled)?;
            episodes::finish(core.video.as_ref(), ch, part, video_name)?;
            let _ = std::fs::remove_dir_all(done);
            std::fs::rename(part, done).map_err(|e| e.to_string())?;
            Ok(Some(done.to_path_buf()))
        })?;
        done.ok_or_else(|| "No downloadable video for this episode".to_string())
    }
}

fn desktop_js_engines() -> (Arc<dyn holo_ext_js::js::JsEngine>, Arc<dyn holo_ext_js::vm::JsModuleRunner>) {
    #[cfg(target_os = "macos")]
    {
        let jsc = Arc::new(holo_ext_js::js::jsc::Jsc);
        (jsc.clone(), jsc)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let qjs = Arc::new(holo_ext_js::js::quickjs::QuickJsEngine);
        (qjs.clone(), qjs)
    }
}

impl Host {
    /// Ready to take requests. Converted extensions run in-process via `holo-ext-js`
    /// and stop idle instances after `idle_limit`.
    pub fn start(data: &Path, idle_limit: Duration, send: Sender) -> Host {
        let jar = Arc::new(Jar::new(Some(data.join("site-cookies.json"))));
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
        let opts = Options { idle_limit, max_running: Some(8), ..Options::default() };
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
        let video: Arc<dyn episodes::Client> = match pnet.as_ref() {
            Some(route) if route.native.is_some() => Arc::new(holo_ext_js::stream::Downloads {
                route: route.clone(),
                web: Arc::new(holo_ext_js::stream::RustClient(holo_js_host::video_agent())),
                native: route.native.clone().map(|n| {
                    Arc::new(holo_ext_js::stream::NetClient { net: n, max_bytes: 48 << 20 }) as Arc<dyn episodes::Client>
                }),
            }),
            _ => Arc::new(episodes::JarClient {
                agent: holo_js_host::video_agent(),
                jar: jar.clone(),
            }),
        };
        let cfg = HostConfig {
            paths: HostPaths {
                downloads: data.join("downloads"),
                pages: data.join("pages"),
                covers: data.join("covers"),
                persistent_covers: Some(data.join("covers-library")),
            },
            pools: PoolSizes { lists: 4, search: 8, images: 6, downloads: 2 },
            cover_px: COVER_PX,
            install_err_msg: "this extension has no converted version",
            toast_empty_settings: false,
            setting_err_prefix: "Couldn't change the setting: ",
            keep_stream_parts: false,
        };
        let host_send = {
            let s = send.clone();
            Arc::new(move |m: HostMsg| s(Msg::from(m)))
        };
        let pnet = pnet.map(|r| r as Arc<dyn Net>);
        let core = HostCore::new(engine, jar, pnet, video, cfg, host_send);
        core.shared.set_lan_cache_context(data.to_path_buf(), crate::detect_device_name());
        let extra = Arc::new(DesktopExtra {
            core: core.shared.clone(),
            net,
            send,
            data: data.to_path_buf(),
            #[cfg(not(feature = "appstore"))]
            torrentio: Mutex::new(None),
            #[cfg(not(feature = "appstore"))]
            tio_pin: Mutex::new(torrentio::pinned()),
            #[cfg(not(feature = "appstore"))]
            tio_getting: std::sync::atomic::AtomicBool::new(false),
            #[cfg(not(feature = "appstore"))]
            tio_base: Mutex::new(torrentio::base_override()),
            #[cfg(not(feature = "appstore"))]
            tio_stop: crate::addons::Stop::default(),
            #[cfg(not(feature = "appstore"))]
            tio_settings: Mutex::new(None),
            #[cfg(not(feature = "appstore"))]
            app_update_stop: crate::addons::Stop::default(),
        });
        Host {
            core,
            extra,
            #[cfg(not(feature = "appstore"))]
            tio_calls: Pool::new(1, "tio-calls"),
            #[cfg(not(feature = "appstore"))]
            tio_close: Pool::new(1, "tio-close"),
            db_worker: None,
        }
    }

    /// Starts the dedicated SQLite worker thread when the library is on disk.
    pub fn start_db(&mut self, db_path: &Path) -> bool {
        if self.db_worker.is_some() {
            return true;
        }
        let send = self.extra.send.clone();
        self.db_worker = manga_core::db_worker::DbWorker::start(db_path, move |r| send(Msg::Db(r)));
        self.db_worker.is_some()
    }

    /// The site cookie jar shared by extension requests, downloads, covers, and playback.
    pub fn site_cookies(&self) -> Arc<Jar> {
        self.core.site_cookies()
    }

    /// Network stack (`RoutedNet`: OS HTTP/2 + shared cookie `Jar` + fallback) for the local video relay.
    pub fn relay_net(&self) -> Arc<dyn Net> {
        self.extra.net.clone()
    }

    /// Optional zero-upload E2EE media & HLS cache client shared with the video relay.
    pub fn cloud_cache(&self) -> Arc<holo_sync_client::CloudCacheService> {
        self.core.shared.cloud_cache.clone()
    }

    /// Stops cached extension instances so the next request starts fresh with newly earned cookies.
    pub fn reset_extensions(&self) {
        self.core.reset_extensions();
    }

    pub fn reset_extensions_for_url(&self, url: &str) {
        self.core.reset_extensions_for_url(url);
    }

    #[cfg(not(feature = "appstore"))]
    /// Downloads the Torrentio add-on from its release (or the test override), checked against
    /// the pinned size and sum. Only the Add-ons page asks for it.
    fn get_torrentio(&self, source: String, keys: String) {
        let s = self.extra.clone();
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
            } else if torrentio::present(&s.data, &torrentio::pinned_in(&s.data, base_pin))
                && torrentio::recorded_source(&s.data).as_deref() == Some(source.as_str())
            {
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

    #[cfg(not(feature = "appstore"))]
    fn check_torrentio_update(&self, source: String, keys: String) {
        let s = self.extra.clone();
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

    #[cfg(not(feature = "appstore"))]
    fn update_torrentio(&self, source: String, keys: String) {
        let s = self.extra.clone();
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

    #[cfg(not(feature = "appstore"))]
    fn delete_torrentio(&self) {
        let s = self.extra.clone();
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
        self.core.set_source_setting(source, key, value.to_string());
    }

    /// Saves the reader's current page image (or cropped region) to a chosen file or Pictures/Holo Manga.
    #[allow(clippy::too_many_arguments)]
    pub fn save_page_image(
        &self,
        source_id: i64,
        page_index: i32,
        page_url: String,
        image_url: String,
        suggested_name: String,
        crop: Option<[f32; 4]>,
        auto_dir: bool,
        dialog_title: String,
        filter_label: String,
    ) {
        let s = self.extra.clone();
        self.core.images.run(move || {
            let mut bytes = match s.core.fetch_page_bytes(source_id, page_index, page_url, image_url, |raw| {
                manga_core::local::read_local_image_bytes(&format!("file://{raw}"))
            }) {
                Ok(b) => b,
                Err(e) => {
                    s.send(Msg::PageSaved { place: None, err: Some(e) });
                    return;
                }
            };
            if let Some(c) = crop {
                match manga_core::local::crop_image_bytes(&bytes, c) {
                    Ok(cropped) => bytes = cropped,
                    Err(e) => {
                        s.send(Msg::PageSaved { place: None, err: Some(e) });
                        return;
                    }
                }
            }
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

    /// Losslessly stream-copies `[start_ms..end_ms]` of a playing video into `Videos/Holo Manga`.
    #[allow(clippy::too_many_arguments)]
    pub fn export_video_clip(
        &self,
        holo_ffmpeg_lib: Option<PathBuf>,
        url: String,
        audio_url: Option<String>,
        mut headers: Vec<(String, String)>,
        start_ms: i64,
        end_ms: i64,
        suggested_name: String,
    ) {
        if url.starts_with("http://") || url.starts_with("https://") {
            self.core.shared.jar.apply(&url, &mut headers, holo_ext_js::net::now_ms());
        }
        let send = self.extra.send.clone();
        let data = self.extra.data.clone();
        let _ = std::thread::Builder::new().name("export-clip".into()).spawn(move || {
            let dir = std::env::var_os("HOLO_SAVE_CLIP_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| default_videos_dir(&data));
            if let Err(e) = std::fs::create_dir_all(&dir) {
                send(Msg::ClipSaved { place: None, err: Some(e.to_string()) });
                return;
            }
            let mp4_path = unique_clip_path(&dir, &suggested_name, "mp4");
            let res = holo_rtx_player::ff::export_clip(
                holo_ffmpeg_lib.as_deref(),
                &url,
                audio_url.as_deref(),
                &headers,
                start_ms,
                end_ms,
                &mp4_path,
            );
            match res {
                Ok(()) => send(Msg::ClipSaved { place: Some(short_save_place(&mp4_path)), err: None }),
                Err(mp4_err) => {
                    let _ = std::fs::remove_file(&mp4_path);
                    let source_err = mp4_err.starts_with("open clip source")
                        || mp4_err.starts_with("probe clip source")
                        || mp4_err.contains("no video stream")
                        || mp4_err.contains("no video frames")
                        || mp4_err.contains("too short");
                    if source_err {
                        send(Msg::ClipSaved { place: None, err: Some(mp4_err) });
                        return;
                    }
                    let mkv_path = unique_clip_path(&dir, &suggested_name, "mkv");
                    match holo_rtx_player::ff::export_clip(
                        holo_ffmpeg_lib.as_deref(),
                        &url,
                        audio_url.as_deref(),
                        &headers,
                        start_ms,
                        end_ms,
                        &mkv_path,
                    ) {
                        Ok(()) => send(Msg::ClipSaved { place: Some(short_save_place(&mkv_path)), err: None }),
                        Err(_) => {
                            let _ = std::fs::remove_file(&mkv_path);
                            send(Msg::ClipSaved { place: None, err: Some(mp4_err) });
                        }
                    }
                }
            }
        });
    }

    /// The gate a self-hosted server's tracker updates go through.
    pub fn gate(&self) -> crate::tracking_gate::WasmGate {
        let s_has = self.core.shared.clone();
        let s_set = self.core.shared.clone();
        crate::tracking_gate::WasmGate::new(
            self.extra.net.clone(),
            Arc::new(move |id| s_has.engine.has_source(id)),
            Arc::new(move |id| s_set.engine.settings(id)),
        )
    }

    #[cfg(test)]
    pub fn use_torrentio(&self, pin: torrentio::Pin, base: &str) {
        *self.extra.tio_pin.lock().unwrap() = pin;
        *self.extra.tio_base.lock().unwrap() = Some(base.to_string());
    }

    /// Takes on a request about the local folder source (`root`); gives back every other request.
    pub fn handle_local(&self, cmd: AppCmd, root: &str) -> Option<AppCmd> {
        self.core.handle_local(cmd, Path::new(root))
    }

    /// Takes on an app request about extensions; gives back the ones that are the window's.
    pub fn handle(&self, cmd: AppCmd) -> Option<AppCmd> {
        let s = self.extra.clone();
        match cmd {
            cmd @ (AppCmd::SaveCheckAnswer(_) | AppCmd::ReadLibrary(_)) => match self.db_worker.as_ref() {
                Some(w) => return w.take(cmd),
                None => return Some(cmd),
            },
            // Torrentio-specific overrides before delegating to the shared JS-extension core.
            #[cfg(not(feature = "appstore"))]
            AppCmd::FetchSourceFeed { source_id, feed, query, page, .. } if is_torrentio_source(source_id) => {
                let epoch = if page <= 1 {
                    s.core.feed_epoch.fetch_add(1, Ordering::SeqCst) + 1
                } else {
                    s.core.feed_epoch.load(Ordering::Acquire)
                };
                self.core.lists.run(move || {
                    if s.core.feed_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let got = s.tio_feed(source_id, feed, &query, page);
                    if s.core.feed_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let err = some_err(&got);
                    let (items, more) = got.unwrap_or_default();
                    s.send(Msg::Feed { source_id, page, items, more, err });
                })
            }
            #[cfg(not(feature = "appstore"))]
            AppCmd::FetchGlobalSearch { source_id, query } if is_torrentio_source(source_id) => {
                let epoch = s.core.search_epoch.load(Ordering::Acquire);
                self.core.search.run_interactive(move || {
                    if s.core.search_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let got = s.tio_feed(source_id, BrowseFeed::Search, &query, 1).map(|(i, _)| i);
                    if s.core.search_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let err = some_err(&got);
                    s.send(Msg::GlobalSearch { source_id, query, items: got.unwrap_or_default(), err });
                })
            }
            #[cfg(not(feature = "appstore"))]
            AppCmd::FetchMigrateMatch { source_id, query } if is_torrentio_source(source_id) => {
                let epoch = s.core.migrate_epoch.load(Ordering::Acquire);
                self.core.search.run_migrate(move || {
                    if s.core.migrate_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let got = s.tio_feed(source_id, BrowseFeed::Search, &query, 1).map(|(i, _)| i);
                    if s.core.migrate_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let err = some_err(&got);
                    s.send(Msg::GlobalSearch { source_id, query, items: got.unwrap_or_default(), err });
                })
            }
            #[cfg(not(feature = "appstore"))]
            AppCmd::FetchSourceFilters { source_id } if is_torrentio_source(source_id) => {
                self.core.lists.run(move || s.send(Msg::Filters { source_id, json: "[]".into() }))
            }
            #[cfg(not(feature = "appstore"))]
            AppCmd::OpenTitleWebsite { source_id, title, fallback, .. } if is_torrentio_source(source_id) => {
                self.core.lists.run(move || s.send(Msg::OpenPage { url: fallback, title }))
            }
            #[cfg(not(feature = "appstore"))]
            AppCmd::FetchMangaDetails { source_id, manga_url, .. } if is_torrentio_source(source_id) => self.core.lists.run(move || {
                let got = s
                    .tio()
                    .and_then(|t| t.details(source_id, &manga_url))
                    .and_then(|v| serde_json::from_value(v).map_err(|e| format!("The add-on's answer couldn't be read: {e}")));
                let err = some_err(&got);
                s.send(Msg::Details { item: Box::new(got.unwrap_or_default()), err });
            }),
            #[cfg(not(feature = "appstore"))]
            AppCmd::FetchChapters { source_id, manga_url, .. } if is_torrentio_source(source_id) => self.core.lists.run(move || {
                let got = s
                    .tio()
                    .and_then(|t| t.episodes(source_id, &manga_url))
                    .and_then(|v| serde_json::from_value(v).map_err(|e| format!("The add-on's answer couldn't be read: {e}")));
                let err = some_err(&got);
                s.send(Msg::Chapters { source_id, url: manga_url, chapters: got.unwrap_or_default(), err });
            }),
            #[cfg(not(feature = "appstore"))]
            AppCmd::FetchPageList { source_id, chapter_url } if is_torrentio_source(source_id) => self.core.lists.run(move || {
                s.send(Msg::PageList { source_id, url: chapter_url, pages: Vec::new(), err: Some("This source has no pages.".to_string()) });
            }),
            #[cfg(not(feature = "appstore"))]
            AppCmd::FetchVideos { source_id, episode_url } if is_torrentio_source(source_id) => self.core.lists.run(move || {
                let (json, err) = match s.tio().and_then(|t| t.videos(source_id, &episode_url)) {
                    Ok(v) => (v.to_string(), String::new()),
                    Err(e) => ("[]".to_string(), e),
                };
                s.send(Msg::Videos { json, err });
            }),
            #[cfg(not(feature = "appstore"))]
            AppCmd::OpenSourceSettings { source_id } if is_torrentio_source(source_id) => {
                self.core.lists.run(move || s.send(Msg::Settings { source: source_id, json: "[]".into(), err: String::new() }))
            }
            #[cfg(not(feature = "appstore"))]
            AppCmd::LoadHoster { token } if token.starts_with(TORRENTIO_TOKEN) => {
                s.send(Msg::Hoster { token, json: "[]".into(), err: String::new() })
            }
            #[cfg(not(feature = "appstore"))]
            AppCmd::ResolveVideo { token } if token.starts_with(TORRENTIO_TOKEN) => self.core.lists.run(move || {
                let (json, err) = match s.tio().and_then(|t| t.resolve(&token)) {
                    Ok(v) => (v.to_string(), String::new()),
                    Err(e) => (String::new(), e),
                };
                s.send(Msg::Resolved { token, json, err });
            }),
            #[cfg(not(feature = "appstore"))]
            AppCmd::GetTorrentio { source, keys } => self.get_torrentio(source, keys),
            #[cfg(not(feature = "appstore"))]
            AppCmd::CheckTorrentioUpdate { source, keys, .. } => self.check_torrentio_update(source, keys),
            #[cfg(not(feature = "appstore"))]
            AppCmd::UpdateTorrentio { source, keys } => self.update_torrentio(source, keys),
            #[cfg(not(feature = "appstore"))]
            AppCmd::CancelAddon(Addon::Torrentio) => s.tio_stop.press(),
            #[cfg(not(feature = "appstore"))]
            AppCmd::TorrentioSettings { store_limit_bytes, up_limit_bps, mobile_data, torrentio_base } => {
                let want = json!({"store_limit_bytes": store_limit_bytes, "up_limit_bps": up_limit_bps, "mobile_data": mobile_data, "torrentio_base": torrentio_base});
                *s.tio_settings.lock().unwrap() = Some(want.clone());
                self.core.lists.run(move || {
                    if let Some(t) = s.tio_running() {
                        if let Err(e) = t.set_settings(&want) {
                            s.send(Msg::Toast(e));
                        }
                    }
                });
            }
            #[cfg(not(feature = "appstore"))]
            AppCmd::DeleteAddon(Addon::Torrentio) => self.delete_torrentio(),
            #[cfg(not(feature = "appstore"))]
            AppCmd::PollTorrentStats { hash } => self.tio_calls.run(move || {
                let Some(t) = s.tio_running() else { return };
                if let Ok(v) = t.stats(&hash) {
                    s.send(Msg::TorrentStats { hash: hash.clone(), json: v.to_string() });
                }
            }),
            #[cfg(not(feature = "appstore"))]
            AppCmd::CloseTorrent => self.tio_close.run(move || {
                if let Some(t) = s.tio_running() {
                    let _ = t.close();
                }
            }),
            #[cfg(feature = "appstore")]
            AppCmd::GetTorrentio { .. }
            | AppCmd::CheckTorrentioUpdate { .. }
            | AppCmd::UpdateTorrentio { .. }
            | AppCmd::CancelAddon(Addon::Torrentio)
            | AppCmd::TorrentioSettings { .. }
            | AppCmd::DeleteAddon(Addon::Torrentio)
            | AppCmd::PollTorrentStats { .. }
            | AppCmd::CloseTorrent => {}
            // Desktop-specific download, subtitle, playback, and self-update handlers.
            AppCmd::LoadDownloadedPages { source_id, chapter_url, downloaded_path, translated } => self.core.lists.run(move || {
                let dir = if translated { holo_translate::chapter::translated_dir(Path::new(&downloaded_path)) } else { PathBuf::from(&downloaded_path) };
                let pages = manga_core::local::list_local_pages(&dir);
                let err = pages.is_empty().then(|| "The downloaded pages are missing".to_string());
                s.send(Msg::PageList { source_id, url: chapter_url, pages, err });
            }),
            AppCmd::DownloadEpisode { source_id, manga_id, chapter_id, episode_url, quality, .. } => {
                s.core.cancelled.lock().unwrap().remove(&chapter_id);
                self.core.downloads.run(move || {
                    let (dir, err) = match s.download_episode(source_id, manga_id, chapter_id, &episode_url, &quality) {
                        Ok(d) => (d.display().to_string(), None),
                        Err(e) => (String::new(), Some(e)),
                    };
                    s.core.cancelled.lock().unwrap().remove(&chapter_id);
                    s.send(Msg::DownloadDone { chapter_id, dir, err });
                })
            }
            AppCmd::LoadDownloadedEpisode { path } => self.core.lists.run(move || {
                let (json, err) = match std::fs::read_to_string(Path::new(&path).join("episode.json")) {
                    Ok(desc) => match manga_core::player::downloaded_servers_json(&path, &desc) {
                        Some(j) => (j, String::new()),
                        None => ("[]".to_string(), "The download is damaged; delete it and download again".to_string()),
                    },
                    Err(_) => ("[]".to_string(), "The downloaded file is missing; delete it and download again".to_string()),
                };
                s.send(Msg::Videos { json, err });
            }),
            AppCmd::DeleteDownloadedChapter { downloaded_path } => self.core.lists.run(move || {
                let p = PathBuf::from(&downloaded_path);
                if p.starts_with(s.downloads()) {
                    let _ = std::fs::remove_dir_all(&p);
                }
            }),
            AppCmd::FetchSubtitle { url, .. } if url.starts_with("file://") => self.core.images.run(move || {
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
            AppCmd::PlayVideo { url, mut headers, resume_ms, title, audio } => self.core.lists.run(move || {
                if url.starts_with("file://") || url.starts_with('/') {
                    return s.send(Msg::PlayAt { url, title, resume_ms, headers: Vec::new(), audio: Vec::new() });
                }
                #[cfg(not(feature = "appstore"))]
                if s.tio_running().is_some_and(|t| t.owns_url(&url)) {
                    return s.send(Msg::PlayAt { url, title, resume_ms, headers: Vec::new(), audio: Vec::new() });
                }
                s.core.jar.apply(&url, &mut headers, holo_ext_js::net::now_ms());
                let audio: Vec<(String, String)> = audio
                    .into_iter()
                    .filter(|t| t.url.starts_with("http"))
                    .map(|t| (t.url, t.lang))
                    .collect();
                s.send(Msg::PlayAt { url, title, resume_ms, headers, audio });
            }),
            #[cfg(not(feature = "appstore"))]
            AppCmd::CheckAppUpdate { include_prerelease, quiet } => self.core.lists.run(move || {
                let result = crate::app_update::check_release(include_prerelease);
                s.send(Msg::AppUpdate(AppUpdateNews::Checked { quiet, result }));
            }),
            #[cfg(not(feature = "appstore"))]
            AppCmd::DownloadAppUpdate { version: _, url, asset_name, size, sha256, checksums_url } => {
                s.app_update_stop.clear();
                self.core.downloads.run(move || {
                    let stage = s.data.join("app-update");
                    match crate::app_update::download_and_verify(&stage, &url, &asset_name, size, &sha256, &checksums_url, &s.app_update_stop, |done, total| {
                        s.send(Msg::AppUpdate(AppUpdateNews::Progress { done, total }));
                    }) {
                        Ok(path) => {
                            s.send(Msg::AppUpdate(AppUpdateNews::Installing));
                            match crate::app_update::apply_update(&path, crate::app_update::detect_target()) {
                                Ok(applied) => s.send(Msg::AppUpdate(AppUpdateNews::Ready(applied))),
                                Err(e) if e == crate::addons::CANCELLED => s.send(Msg::AppUpdate(AppUpdateNews::Cancelled)),
                                Err(e) => s.send(Msg::AppUpdate(AppUpdateNews::Failed(e))),
                            }
                        }
                        Err(e) if e == crate::addons::CANCELLED => s.send(Msg::AppUpdate(AppUpdateNews::Cancelled)),
                        Err(e) => s.send(Msg::AppUpdate(AppUpdateNews::Failed(e))),
                    }
                });
            }
            #[cfg(not(feature = "appstore"))]
            AppCmd::CancelAppUpdate => self.extra.app_update_stop.press(),
            #[cfg(feature = "appstore")]
            AppCmd::CheckAppUpdate { .. } | AppCmd::DownloadAppUpdate { .. } | AppCmd::CancelAppUpdate => {}
            other => return self.core.handle_common(other),
        }
        None
    }
}

fn default_pictures_dir(data: &Path) -> PathBuf {
    if cfg!(all(target_os = "macos", feature = "appstore")) {
        return data.join("Saved Pages");
    }
    if let Some(pic) = std::env::var_os("XDG_PICTURES_DIR").filter(|v| !v.is_empty()).map(PathBuf::from) {
        return pic.join("Holo Manga");
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    if let Some(pic) = home.map(|h| h.join("Pictures")).filter(|p| p.parent().is_some_and(Path::is_dir)) {
        return pic.join("Holo Manga");
    }
    data.join("saved_pages")
}

fn default_videos_dir(data: &Path) -> PathBuf {
    if cfg!(all(target_os = "macos", feature = "appstore")) {
        return data.join("Saved Clips");
    }
    if let Some(vid) = std::env::var_os("XDG_VIDEOS_DIR").filter(|v| !v.is_empty()).map(PathBuf::from) {
        return vid.join("Holo Manga");
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let sub = if cfg!(target_os = "macos") { "Movies" } else { "Videos" };
    if let Some(vid) = home.map(|h| h.join(sub)).filter(|p| p.parent().is_some_and(Path::is_dir)) {
        return vid.join("Holo Manga");
    }
    data.join("saved_clips")
}

fn unique_clip_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let base = if stem.is_empty() { "holo_clip" } else { stem };
    let first = dir.join(format!("{base}.{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..=9999u32 {
        let p = dir.join(format!("{base}_{n}.{ext}"));
        if !p.exists() {
            return p;
        }
    }
    first
}

fn short_save_place(path: &Path) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("page");
    match path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
        Some(dir) if !dir.is_empty() => format!("{dir}/{name}"),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use holo_ext_js::net::{Request, Response};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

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
        let module = holo_ext_js::testing::fake_module_js(0).into_bytes();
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

        assert!(r.host.handle(AppCmd::FetchCoverImage { source_id: 77, cover_key: "k".into(), url: items[0].thumbnail_url.clone(), prefetch_only: false }).is_none());
        let Msg::Cover { w, .. } = r.next() else { panic!("expected cover") };
        assert_eq!(w, COVER_PX);

        assert!(r.host.handle(AppCmd::FetchPageImage { source_id: 77, page_key: "p0".into(), page_index: 0, page_url: String::new(), image_url: "/p0.png".into() }).is_none());
        let Msg::Page { w: 40, h: 60, .. } = r.next() else { panic!("expected page") };

        let before = r.heads.lock().unwrap().len();
        assert!(r.host.handle(AppCmd::FetchPageImage { source_id: 77, page_key: "sc".into(), page_index: 0, page_url: String::new(), image_url: "/scrambled.png".into() }).is_none());
        let Msg::Page { w: 40, h: 60, .. } = r.next() else { panic!("expected intercepted page") };
        assert_eq!(r.heads.lock().unwrap().len(), before);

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

        r.host.site_cookies().replace_for_site(
            &r.base,
            "WebView/Desktop",
            vec![holo_ext_js::jar::Cookie { domain: "127.0.0.1".into(), path: "/".into(), name: "cf".into(), value: "ok".into(), secure: false, expires_ms: 0 }],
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

        assert!(r.host.handle(AppCmd::FetchCoverImage { source_id: 77, cover_key: "k".into(), url: items[0].thumbnail_url.clone(), prefetch_only: false }).is_none());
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
        let p1 = write_unique_page(&dir, "Frieren_p001", "png", b"img1").unwrap();
        let p2 = write_unique_page(&dir, "Frieren_p001", "png", b"img2").unwrap();
        assert_eq!(p1.file_name().unwrap(), "Frieren_p001.png");
        assert_eq!(p2.file_name().unwrap(), "Frieren_p001_2.png");
        assert_eq!(std::fs::read(&p1).unwrap(), b"img1");
        assert_eq!(std::fs::read(&p2).unwrap(), b"img2");
        assert_eq!(super::short_save_place(&p1), format!("{}/Frieren_p001.png", dir.file_name().unwrap().to_string_lossy()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
