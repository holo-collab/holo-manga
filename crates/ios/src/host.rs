//! What the app asks of the phone around it: extension lists, converted extensions run inside
//! the app (`holo_ext_wasm`), cover and page pictures from the web, and the cover cache. These are
//! the same requests the desktop's extension helper and Android's extension host answer, so every
//! screen works unchanged. Work runs on a few threads, never the drawing one; answers come back
//! through `poll`.

use crate::paths::Paths;
use holo_ext_wasm::engine::{Engine, Feed, PageRef, Title};
use holo_ext_wasm::index;
use holo_ext_wasm::net::Request;
use manga_core::model::{ChapterItem, LOCAL_SOURCE_ID, MangaItem, PageInfo, RepoExtension, SourceInfo};
use manga_core::ui::{AppCmd, BrowseFeed};
use manga_ext_host::repo;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Covers are kept as squares this many pixels a side.
pub const COVER_PX: u32 = 256;

/// An answer for the app.
pub enum Msg {
    Repo(String, Result<Vec<RepoExtension>, String>),
    /// A list's repo.json text.
    RepoMeta(String, String),
    /// A cover's pixels; 0 x 0 when it couldn't be had.
    Cover { key: String, w: u32, h: u32, rgba: Vec<u8> },
    Sources(Vec<SourceInfo>),
    /// The installed extensions' version codes, names and module checksums, by package.
    Versions(HashMap<String, i64>, HashMap<String, String>, HashMap<String, String>),
    Installed { pkg: String, ok: bool, msg: String },
    Removed { pkg: String, ok: bool, msg: String },
    Feed { source_id: i64, page: i32, items: Vec<MangaItem>, more: bool, err: Option<String> },
    GlobalSearch { source_id: i64, query: String, items: Vec<MangaItem>, err: Option<String> },
    Details { item: Box<MangaItem>, err: Option<String> },
    /// A title's page, from its extension or the joined fallback: open it like any site page.
    OpenPage { url: String, title: String },
    Chapters { source_id: i64, url: String, chapters: Vec<ChapterItem>, err: Option<String> },
    PageList { source_id: i64, url: String, pages: Vec<PageInfo>, err: Option<String> },
    Page { key: String, index: i32, w: u32, h: u32, rgba: Vec<u8> },
    PageFailed { key: String, index: i32, err: String },
    PageSaved { place: Option<String>, err: Option<String> },
    Filters { source_id: i64, json: String },
    /// An extension's preference screen (rows as JSON), to show or to refresh; `err` says why not.
    Settings { source_id: i64, json: String, err: String },
    Toast(String),
    DownloadProgress { chapter_id: i64, done: i32, total: i32 },
    DownloadDone { chapter_id: i64, dir: String, err: Option<String> },
    /// An episode's servers and videos as JSON (tokens wrapped, see `anime`), or why not.
    Videos { json: String, err: String },
    /// The videos of a lazy server.
    Hoster { token: String, json: String, err: String },
    /// One video made playable (its address and headers), or why not.
    Resolved { token: String, json: String, err: String },
    /// A stream with separate sound playlists, made ready to play: the master playlist's text (None when it
    /// couldn't be made: the stream plays as it is).
    StreamReady { url: String, master: Option<String>, headers: Vec<(String, String)>, resume_ms: i64 },
    /// A subtitle file's text.
    Subtitle { url: String, text: String, err: String },
    /// The translation worker's report.
    Translate(holo_translate::worker::Event),
    /// The model pack arrived or was deleted: the worker looks at it again.
    TranslatePackChanged,
    /// A add-on download's news (the translation pack).
    Addon(AddonNews),
    /// A sharpened page or chapter.
    Sharpened(holo_sharpen::Done),
    /// GitHub release check result for iOS self-update notifications.
    AppUpdateChecked {
        quiet: bool,
        result: Result<Option<manga_core::app_update::ReleaseInfo>, String>,
    },
    /// Background DB save / library read reply.
    Db(manga_core::db_worker::DbReply),
}

/// How a download of the translation pack goes.
pub enum AddonNews {
    Progress { addon: manga_core::addons::Addon, done: u64, total: u64 },
    Failed(manga_core::addons::Addon, String),
    Cancelled(manga_core::addons::Addon),
    Done(manga_core::addons::Addon),
    Deleted(manga_core::addons::Addon),
    /// What the files take on disk.
    Disk(manga_core::addons::Addon, u64),
}

type Job = Box<dyn FnOnce() + Send>;

struct Pool {
    jobs: Sender<Job>,
}

impl Pool {
    fn new(threads: usize, name: &'static str) -> Pool {
        let (jobs, rx) = channel::<Job>();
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

/// How long a source's cover request headers are reused before asking the extension again.
const COVER_HEADERS_FOR: Duration = Duration::from_secs(10 * 60);

/// What the worker threads share.
struct Shared {
    engine: Engine,
    covers: PathBuf,
    persistent_covers: PathBuf,
    pages: PathBuf,
    send: Sender<Msg>,
    /// Called from a worker thread when an answer is waiting.
    wake: Arc<dyn Fn() + Send + Sync>,
    /// The headers a source sends with a cover request, and when they were asked for.
    cover_headers: Mutex<HashMap<i64, (Instant, Vec<(String, String)>, bool)>>,
    cover_intercept_lock: Mutex<()>,
    pictures: ureq::Agent,
    /// For whole video files: no overall time limit.
    video: crate::download_net::Downloads,
    /// The watcher of the system's stream downloads is running.
    hls_watching: std::sync::atomic::AtomicBool,
    /// Where downloaded chapters go (Documents, so they show in the Files app).
    downloads: PathBuf,
    /// App Documents directory (used for Files fallback when Photos permission is declined).
    documents: PathBuf,
    /// Chapters whose download was cancelled.
    cancelled: Mutex<HashSet<i64>>,
    /// The person's own manga files (Documents/Local), which the local source lists.
    local: PathBuf,
    /// Cookies and the identity from the app's web view, for the pictures (the extension's other requests get them in its own web code).
    jar: Arc<holo_ext_wasm::jar::Jar>,
    /// The extensions' own client (phone stack by default): pictures go through it too. None in tests (the pictures agent serves).
    pnet: Option<Arc<dyn holo_ext_wasm::net::Net>>,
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
    /// Separate pool for global search so slow sources don't block details/chapters and stale searches drain immediately.
    search: Pool,
    images: Pool,
    downloads: Pool,
    got: Receiver<Msg>,
    translator: crate::translator::Translator,
    sharpen: holo_sharpen::Worker,
    db_worker: Option<manga_core::db_worker::DbWorker>,
}

impl Host {
    pub fn new(paths: &Paths, wake: Arc<dyn Fn() + Send + Sync>) -> Host {
        // The extensions' requests carry the cookies the person earned in the app's web view.
        let jar = Arc::new(holo_ext_wasm::jar::Jar::new(Some(paths.data.join("site-cookies.json"))));
        // The phone client is the default; the launch flag selects the bundled client.
        let native: Option<Arc<dyn holo_ext_wasm::net::Net>> = (cfg!(target_os = "ios") && !std::env::args().any(|a| a == "--rust-client")).then(|| Arc::new(crate::native_net::Native { proxy_port: crate::web::lookup_proxy_port }) as Arc<dyn holo_ext_wasm::net::Net>);
        let net = Arc::new(holo_ext_wasm::jar::RoutedNet { web: Arc::new(holo_ext_wasm::net::Web::default()), native, jar: jar.clone(), prefer_native: !std::env::args().any(|a| a == "--rust-client") });
        let engine = Engine::new(paths.data.join("extensions"), net.clone(), holo_ext_wasm::engine::Options { max_running: Some(6), ..holo_ext_wasm::engine::Options::default() })
            .with_js(Arc::new(crate::js::Jsc))
            .with_js_module(Arc::new(crate::js::Jsc));
        Host::with_jar(paths, wake, engine, jar, Some(net))
    }

    pub fn with_engine(paths: &Paths, wake: Arc<dyn Fn() + Send + Sync>, engine: Engine) -> Host {
        Host::with_jar(paths, wake, engine, Arc::new(holo_ext_wasm::jar::Jar::new(None)), None)
    }

    fn with_jar(paths: &Paths, wake: Arc<dyn Fn() + Send + Sync>, engine: Engine, jar: Arc<holo_ext_wasm::jar::Jar>, pnet: Option<Arc<holo_ext_wasm::jar::RoutedNet>>) -> Host {
        let (send, got) = channel();
        let pictures: ureq::Agent = holo_securedns::with_lookup(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false));
        // Chapters that were still coming in when the app last closed are not complete.
        remove_half_downloads(&paths.downloads());
        let video: ureq::Agent = holo_securedns::with_lookup(ureq::Agent::config_builder().timeout_global(None).timeout_connect(Some(Duration::from_secs(30))).timeout_recv_response(Some(Duration::from_secs(60))).max_redirects(0).http_status_as_error(false));
        let route = pnet.clone().unwrap_or_else(|| Arc::new(holo_ext_wasm::jar::RoutedNet {
            web: Arc::new(holo_ext_wasm::net::Web::default()), native: None, jar: jar.clone(), prefer_native: true,
        }));
        let native = route.native.as_ref().map(|_| Arc::new(crate::native_net::Native { proxy_port: crate::web::lookup_proxy_port }) as Arc<dyn crate::download_net::Client>);
        let video = crate::download_net::Downloads { route, web: Arc::new(crate::download_net::RustClient(video)), native };
        let pnet = pnet.map(|n| n as Arc<dyn holo_ext_wasm::net::Net>);
        let shared = Arc::new(Shared { engine, covers: paths.covers(), persistent_covers: paths.persistent_covers(), pages: paths.pages(), send, wake, cover_headers: Mutex::default(), cover_intercept_lock: Mutex::default(), pictures, video, hls_watching: Default::default(), downloads: paths.downloads(), documents: paths.documents.clone(), cancelled: Mutex::default(), local: paths.local(), jar, pnet, search_epoch: std::sync::atomic::AtomicU64::new(0), page_epoch: std::sync::atomic::AtomicU64::new(0), feed_epoch: std::sync::atomic::AtomicU64::new(0) });
        // Stream downloads that went on while the app was closed are picked up (and finished).
        shared.watch_hls();
        // Extensions left unused give their memory back.
        let weak = Arc::downgrade(&shared);
        let _ = std::thread::Builder::new().name("ext-idle".into()).spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(30));
                let Some(s) = weak.upgrade() else { break };
                s.engine.stop_idle();
            }
        });
        let (tx, woken) = (shared.send.clone(), shared.wake.clone());
        let say: crate::translator::Say = Arc::new(move |m| {
            let _ = tx.send(m);
            woken();
        });
        let sharp_say = say.clone();
        let translator = crate::translator::Translator::new(&paths.data, &paths.downloads(), say);
        let sharpen = holo_sharpen::Worker::start(move |d| sharp_say(Msg::Sharpened(d)));
        Host { shared, lists: Pool::new(4, "lists"), search: Pool::new(6, "search"), images: Pool::new(4, "images"), downloads: Pool::new(2, "downloads"), got, translator, sharpen, db_worker: None }
    }

    /// Starts the dedicated SQLite worker thread when the library is on disk.
    pub fn start_db(&mut self, db_path: &Path) -> bool {
        if self.db_worker.is_some() {
            return true;
        }
        let s = self.shared.clone();
        self.db_worker = manga_core::db_worker::DbWorker::start(db_path, move |r| s.say(Msg::Db(r)));
        self.db_worker.is_some()
    }

    /// Once the settings are known: the translation service is looked up and the pack reported.
    /// Test aid (`--hls-save=URL`): saves a stream with the system's downloader, as an episode would be.
    pub fn test_hls_save(&self, url: &str, quality: &str) -> i32 {
        self.shared.test_hls(url, quality)
    }

    /// Test aid (`--plain-save=URL`): saves a plain video file the way an episode is (downloads/test/plain/c1), and logs how it went.
    pub fn test_plain_save(&self, url: &str) {
        let s = self.shared.clone();
        let url = url.to_string();
        let _ = std::thread::Builder::new().name("plain-test".into()).spawn(move || {
            use crate::episodes as ep;
            let (done, part) = ep::dir_for(&s.downloads, 0, 0, 1);
            let (done, part) = (done.with_file_name("plain1"), part.with_file_name("plain1.part"));
            let _ = std::fs::create_dir_all(&part);
            let ch = ep::Chosen { title: "Plain test".into(), url, headers: vec![], subtitles: vec![] };
            let t0 = std::time::Instant::now();
            let last = std::sync::atomic::AtomicI32::new(-1);
            let progress = |d: i32, t: i32| {
                if d / 10240 != last.swap(d / 10240, std::sync::atomic::Ordering::Relaxed) {
                    log::info!("plain download: {} MB of {}", d / 1024, if t > 0 { format!("{} MB", t / 1024) } else { "?".into() });
                }
            };
            let r = ep::download_file(&s.video, &ch, &part, &progress, &|| false).and_then(|file| if file { ep::finish(&s.video, &ch, &part) } else { Err("a playlist, not a file".into()) });
            match r {
                Ok(()) => {
                    let _ = std::fs::remove_dir_all(&done);
                    let moved = std::fs::rename(&part, &done);
                    let size = std::fs::metadata(done.join("video.mp4")).map(|m| m.len()).unwrap_or(0);
                    log::info!("plain download: done {:?}, {} bytes in {:.1} s", moved.is_ok(), size, t0.elapsed().as_secs_f32());
                }
                Err(e) => log::info!("plain download: failed: {e}"),
            }
        });
    }

    pub fn start_translation(&self, state: &manga_core::ui::AppState) {
        self.translator.start(state);
    }

    /// Stops all cached extension instances so freshly earned cookies start clean modules.
    pub fn reset_extensions(&self) {
        self.shared.engine.stop_all();
    }

    /// The cookies from the app's web view.
    pub fn site_cookies(&self) -> Arc<holo_ext_wasm::jar::Jar> {
        self.shared.jar.clone()
    }

    /// Hands a page or a chapter to the sharpener (`first` puts it ahead of the others).
    pub fn sharpen(&self, job: holo_sharpen::Job, first: bool) {
        self.sharpen.add(job, first);
    }

    /// The pack changed: the worker looks at it again.
    pub fn pack_changed(&self) {
        self.translator.pack_changed();
    }

    /// Handles a translation command (it needs the settings, so it is not part of `handle`).
    pub fn translate(&self, cmd: &AppCmd, state: &manga_core::ui::AppState) -> bool {
        self.translator.handle(cmd, state)
    }

    /// Takes the requests that are the phone's; gives back the rest.
    pub fn handle(&self, cmd: AppCmd) -> Option<AppCmd> {
        let s = self.shared.clone();
        match cmd {
            cmd @ (AppCmd::SaveCheckAnswer(_) | AppCmd::ReadLibrary(_)) => match self.db_worker.as_ref() {
                Some(w) => return w.take(cmd),
                None => return Some(cmd),
            },
            // The person's own files: no extension is asked.
            AppCmd::FetchSourceFeed { source_id: LOCAL_SOURCE_ID, query, page, .. } => {
                let epoch = if page <= 1 {
                    s.feed_epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
                } else {
                    s.feed_epoch.load(std::sync::atomic::Ordering::Acquire)
                };
                self.lists.run(move || {
                    if s.feed_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let q = query.trim().to_lowercase();
                    let mut items = manga_core::local::scan_local_manga(&s.local);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    if s.feed_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    s.say(Msg::Feed { source_id: LOCAL_SOURCE_ID, page, items, more: false, err: None });
                })
            }
            // The folder's name is all there is to know about a title.
            AppCmd::FetchMangaDetails { source_id: LOCAL_SOURCE_ID, .. } => {}
            AppCmd::FetchChapters { source_id: LOCAL_SOURCE_ID, manga_url, .. } => self.lists.run(move || {
                let chapters = manga_core::local::scan_local_chapters(Path::new(&manga_url));
                s.say(Msg::Chapters { source_id: LOCAL_SOURCE_ID, url: manga_url, chapters, err: None });
            }),
            AppCmd::FetchPageList { source_id: LOCAL_SOURCE_ID, chapter_url } => self.lists.run(move || {
                let pages = manga_core::local::list_local_pages(Path::new(&chapter_url));
                let err = pages.is_empty().then(|| "No pages in this folder".to_string());
                s.say(Msg::PageList { source_id: LOCAL_SOURCE_ID, url: chapter_url, pages, err });
            }),
            AppCmd::ReloadExtensions | AppCmd::CheckExtensions => self.lists.run(move || s.send_installed()),
            AppCmd::FetchRepoIndex { repo_url } => self.lists.run(move || s.repo(&repo_url)),
            AppCmd::InstallExtension { apk_url, pkg_name } => self.lists.run(move || s.install(&apk_url, &pkg_name)),
            AppCmd::RemoveExtension { pkg_name } => self.lists.run(move || s.remove(&pkg_name)),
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
                    let feed = match feed {
                        BrowseFeed::Popular => Feed::Popular,
                        BrowseFeed::Latest => Feed::Latest,
                        BrowseFeed::Search => Feed::Filtered(&query, &filters),
                    };
                    let t = Instant::now();
                    let anime = s.engine.is_anime(source_id);
                    let got = s.engine.feed(source_id, feed, page.max(1) as u32);
                    if s.feed_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    log::info!("feed {source_id} page {page}: {} in {} ms", got.as_ref().map_or_else(|e| e.clone(), |g| format!("{} titles", g.0.len())), t.elapsed().as_millis());
                    let err = got.as_ref().err().cloned();
                    let (items, more) = got.unwrap_or_default();
                    let items = items.iter().map(|t| manga_item(source_id, anime, t)).collect();
                    s.say(Msg::Feed { source_id, page, items, more, err });
                })
            }
            AppCmd::CancelGlobalSearch => {
                s.search_epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            // The person's own files are searched by folder name, with no extension.
            AppCmd::FetchGlobalSearch { source_id: LOCAL_SOURCE_ID, query } | AppCmd::FetchMigrateMatch { source_id: LOCAL_SOURCE_ID, query } => {
                let epoch = s.search_epoch.load(std::sync::atomic::Ordering::Acquire);
                self.search.run(move || {
                    if s.search_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let q = query.trim().to_lowercase();
                    let mut items = manga_core::local::scan_local_manga(&s.local);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    s.say(Msg::GlobalSearch { source_id: LOCAL_SOURCE_ID, query, items, err: None });
                });
            }
            AppCmd::FetchGlobalSearch { source_id, query } | AppCmd::FetchMigrateMatch { source_id, query } => {
                let epoch = s.search_epoch.load(std::sync::atomic::Ordering::Acquire);
                self.search.run(move || {
                    if s.search_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let anime = s.engine.is_anime(source_id);
                    let got = s.engine.feed_with_limit(source_id, Feed::Search(&query), 1, Duration::from_secs(20));
                    if s.search_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let err = got.as_ref().err().cloned();
                    let items = got.map(|(i, _)| i.iter().map(|t| manga_item(source_id, anime, t)).collect()).unwrap_or_default();
                    s.say(Msg::GlobalSearch { source_id, query, items, err });
                });
            }
            // A module that has no filters, or does not know the command yet, gives none.
            AppCmd::FetchSourceFilters { source_id } => self.lists.run(move || {
                let json = s.engine.filters(source_id).unwrap_or_else(|e| {
                    log::info!("filters {source_id}: {e}");
                    "[]".into()
                });
                s.say(Msg::Filters { source_id, json });
            }),
            AppCmd::OpenTitleWebsite { source_id, url, title, fallback } => self.lists.run(move || {
                let page = s.engine.web_url(source_id, &url, &title);
                s.say(Msg::OpenPage { url: page.unwrap_or(fallback), title });
            }),
            AppCmd::FetchMangaDetails { source_id, manga_url, manga_title } => self.lists.run(move || {
                let t = Instant::now();
                let anime = s.engine.is_anime(source_id);
                let got = s.engine.details_with_title(source_id, &manga_url, &manga_title);
                log::info!("details {source_id}: {} in {} ms", if got.is_ok() { "ok" } else { "failed" }, t.elapsed().as_millis());
                let err = got.as_ref().err().cloned();
                s.say(Msg::Details { item: Box::new(got.map(|t| manga_item(source_id, anime, &t)).unwrap_or_default()), err });
            }),
            AppCmd::FetchChapters { source_id, manga_url, manga_title, .. } => self.lists.run(move || {
                let t = Instant::now();
                let got = s.engine.chapters_with_title(source_id, &manga_url, &manga_title);
                log::info!("chapters {source_id}: {} in {} ms", got.as_ref().map_or_else(|e| e.clone(), |c| c.len().to_string()), t.elapsed().as_millis());
                let err = got.as_ref().err().cloned();
                let chapters = got
                    .unwrap_or_default()
                    .into_iter()
                    .map(|c| ChapterItem { url: c.url, name: c.name, scanlator: c.scanlator, chapter_number: c.number, date_upload: c.date, ..Default::default() })
                    .collect();
                s.say(Msg::Chapters { source_id, url: manga_url, chapters, err });
            }),
            AppCmd::FetchPageList { source_id, chapter_url } => self.lists.run(move || {
                let t = Instant::now();
                let got = s.engine.pages(source_id, &chapter_url);
                log::info!("page list {source_id}: {} in {} ms", got.as_ref().map_or_else(|e| e.clone(), |p| p.len().to_string()), t.elapsed().as_millis());
                let err = got.as_ref().err().cloned();
                let pages = got.unwrap_or_default().into_iter().map(|p| PageInfo { index: p.index, url: p.url, image_url: p.image_url }).collect();
                s.say(Msg::PageList { source_id, url: chapter_url, pages, err });
            }),
            AppCmd::DownloadChapter { source_id, manga_id, chapter_id, chapter_url, .. } => {
                s.cancelled.lock().unwrap().remove(&chapter_id);
                self.downloads.run(move || {
                    let (dir, err) = match s.download(source_id, manga_id, chapter_id, &chapter_url) {
                        Ok(d) => (d.display().to_string(), None),
                        Err(e) => (String::new(), Some(e)),
                    };
                    s.cancelled.lock().unwrap().remove(&chapter_id);
                    s.say(Msg::DownloadDone { chapter_id, dir, err });
                })
            }
            AppCmd::DownloadEpisode { source_id, manga_id, chapter_id, episode_url, quality, .. } => {
                s.cancelled.lock().unwrap().remove(&chapter_id);
                self.downloads.run(move || {
                    let (dir, err) = match s.download_episode(source_id, manga_id, chapter_id, &episode_url, &quality) {
                        Ok(Some(d)) => (d.display().to_string(), None),
                        // Handed to the system's downloader: the watcher says when it is done.
                        Ok(None) => return,
                        Err(e) => (String::new(), Some(e)),
                    };
                    s.cancelled.lock().unwrap().remove(&chapter_id);
                    s.say(Msg::DownloadDone { chapter_id, dir, err });
                })
            }
            // A saved episode: its folder says which file and which subtitles; answered like `FetchVideos`.
            AppCmd::LoadDownloadedEpisode { path } => self.lists.run(move || {
                let dir = crate::paths::rebase_download(&path, &s.downloads);
                let got = std::fs::read_to_string(dir.join("episode.json"))
                    .map_err(|_| "The downloaded episode is missing".to_string())
                    .and_then(|j| {
                        crate::episodes::hls_servers_json(&crate::hls::home(), &dir.display().to_string(), &j)
                            .or_else(|| manga_core::player::downloaded_servers_json(&dir.display().to_string(), &j))
                            .ok_or_else(|| "The downloaded episode can't be read".to_string())
                    });
                s.say(match got {
                    Ok(json) => Msg::Videos { json, err: String::new() },
                    Err(err) => Msg::Videos { json: "[]".into(), err },
                });
            }),
            AppCmd::CancelDownload { chapter_id } => {
                s.cancelled.lock().unwrap().insert(chapter_id);
                crate::hls::cancel(chapter_id);
            }
            AppCmd::DeleteDownloadedChapter { downloaded_path } => self.lists.run(move || {
                // Only ever inside the downloads folder.
                let p = crate::paths::rebase_download(&downloaded_path, &s.downloads);
                if p.starts_with(&s.downloads) {
                    // A saved stream is a package the system keeps elsewhere in the app's folders.
                    if let Some(pkg) = crate::episodes::hls_package(&p, &crate::hls::home()) {
                        let _ = std::fs::remove_dir_all(pkg);
                    }
                    let _ = std::fs::remove_dir_all(&p);
                }
            }),
            AppCmd::ClearAllDownloads => self.lists.run(move || {
                let _ = std::fs::remove_dir_all(&s.downloads);
            }),
            AppCmd::LoadDownloadedPages { source_id, chapter_url, downloaded_path, translated } => self.lists.run(move || {
                // Translated pages are not made on iPhone.
                let base = crate::paths::rebase_download(&downloaded_path, &s.downloads);
                let dir = if translated { base.join(".tl") } else { base };
                let pages = manga_core::local::list_local_pages(&dir);
                let err = pages.is_empty().then(|| "The downloaded pages are missing".to_string());
                s.say(Msg::PageList { source_id, url: chapter_url, pages, err });
            }),
            AppCmd::CancelReaderPages => {
                s.page_epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            AppCmd::FetchPageImage { page_key, page_index, image_url, .. } if image_url.starts_with("file://") || image_url.starts_with("cbz://") => {
                let epoch = s.page_epoch.load(std::sync::atomic::Ordering::Acquire);
                self.images.run(move || {
                    if s.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    let m = match manga_core::local::decode_local_image(&image_url, 4096) {
                        Ok((w, h, rgba)) => Msg::Page { key: page_key, index: page_index, w, h, rgba },
                        Err(err) => Msg::PageFailed { key: page_key, index: page_index, err },
                    };
                    if s.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
                        return;
                    }
                    s.say(m);
                });
            }
            AppCmd::FetchPageImage { source_id, page_key, page_index, page_url, image_url } => {
                let epoch = s.page_epoch.load(std::sync::atomic::Ordering::Acquire);
                self.images.run(move || s.page(source_id, page_key, page_index, page_url, image_url, epoch))
            }
            AppCmd::SavePageImage { source_id, page_index, page_url, image_url, suggested_name } => {
                self.images.run(move || s.save_page_image(source_id, page_index, page_url, image_url, suggested_name))
            }
            AppCmd::FetchCoverImage { source_id, cover_key, url } => self.images.run(move || {
                let m = s.cover(source_id, cover_key, &url);
                s.say(m);
            }),
            AppCmd::ClearCoverCache => {
                let c1 = s.covers.clone();
                let c2 = s.persistent_covers.clone();
                let p = s.pages.clone();
                self.images.run(move || {
                    let _ = std::fs::remove_dir_all(c1);
                    let _ = std::fs::remove_dir_all(c2);
                    let _ = std::fs::remove_dir_all(p);
                })
            }
            AppCmd::FetchVideos { source_id, episode_url } => self.lists.run(move || {
                let t = Instant::now();
                let got = s.engine.videos(source_id, &episode_url);
                log::info!("videos {source_id}: {} in {} ms", got.as_ref().map_or_else(|e| e.clone(), |_| "ok".into()), t.elapsed().as_millis());
                s.say(match got {
                    Ok(json) => Msg::Videos { json: crate::anime::wrap_servers(source_id, &json), err: String::new() },
                    Err(err) => Msg::Videos { json: "[]".into(), err },
                });
            }),
            AppCmd::LoadHoster { token } => self.lists.run(move || {
                let got = crate::anime::unwrap(&token).ok_or_else(|| "the server isn't known".to_string()).and_then(|(src, t)| s.engine.hoster(src, t).map(|j| crate::anime::wrap_videos(src, &j)));
                s.say(match got {
                    Ok(json) => Msg::Hoster { token, json, err: String::new() },
                    Err(err) => Msg::Hoster { token, json: "[]".into(), err },
                });
            }),
            AppCmd::ResolveVideo { token } => self.lists.run(move || {
                let got = if token.starts_with(manga_core::addons::TORRENTIO_TOKEN) {
                    Err("Torrent links aren't supported on iOS. Configure a Debrid provider in the extension's settings.".to_string())
                } else {
                    crate::anime::unwrap(&token).ok_or_else(|| "the video isn't known".to_string()).and_then(|(src, t)| s.engine.resolve(src, t).map(|j| crate::anime::wrap_one(src, &j)))
                };
                s.say(match got {
                    Ok(json) => Msg::Resolved { token, json, err: String::new() },
                    Err(err) => Msg::Resolved { token, json: String::new(), err },
                });
            }),
            // A saved episode's subtitle file.
            AppCmd::FetchSubtitle { url, .. } if url.starts_with("file://") => self.images.run(move || {
                let path = crate::paths::rebase_download(url.trim_start_matches("file://"), &s.downloads);
                s.say(match std::fs::read_to_string(&path) {
                    Ok(text) => Msg::Subtitle { url, text, err: String::new() },
                    Err(e) => Msg::Subtitle { url, text: String::new(), err: e.to_string() },
                });
            }),
            AppCmd::FetchSubtitle { url, headers } => self.images.run(move || {
                let req = Request { method: "GET".into(), url: url.clone(), headers, body: Vec::new() };
                s.say(match s.fetch(&req) {
                    Ok(b) => Msg::Subtitle { url, text: String::from_utf8_lossy(&b).into_owned(), err: String::new() },
                    Err(err) => Msg::Subtitle { url, text: String::new(), err },
                });
            }),
            // A stream that names its sound as separate playlists: one master playlist is made that names the picture
            // and the sound together, so the system's player plays the sound and lists each language.
            AppCmd::PlayVideo { url, headers, resume_ms, audio, .. } if !audio.is_empty() && url.starts_with("http") => self.images.run(move || {
                let req = Request { method: "GET".into(), url: url.clone(), headers: headers.clone(), body: Vec::new() };
                let made = s.fetch(&req).ok().and_then(|b| manga_core::hls_audio::with_audio(&String::from_utf8_lossy(&b), &url, &audio));
                log::info!("video: separate sound ({} lists): {}", audio.len(), if made.is_some() { "master playlist made" } else { "no master playlist, playing the stream as it is" });
                s.say(Msg::StreamReady { url, master: made, headers, resume_ms });
            }),
            AppCmd::OpenSourceSettings { source_id } => self.lists.run(move || s.send_settings(source_id)),
            AppCmd::SetSourceSetting { source_id, key, value_json } => self.set_source_setting(source_id, key, value_json),
            AppCmd::CheckAppUpdate { include_prerelease, quiet } => self.lists.run(move || {
                use std::io::Read;
                let url = manga_core::app_update::api_url(include_prerelease);
                let result = match s
                    .pictures
                    .get(&url)
                    .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
                    .header("Accept", "application/vnd.github+json")
                    .call()
                {
                    Ok(resp) => {
                        let status = resp.status().as_u16();
                        if status == 404 {
                            Ok(None)
                        } else if !(200..300).contains(&status) {
                            Err(format!("Update server returned HTTP {status}"))
                        } else {
                            let mut body = String::new();
                            match resp
                                .into_body()
                                .into_reader()
                                .take(manga_core::app_update::MAX_RELEASE_JSON_BYTES)
                                .read_to_string(&mut body)
                            {
                                Ok(_) => manga_core::app_update::parse_release_json(
                                    &body,
                                    include_prerelease,
                                    manga_core::app_update::UpdateTarget::Ios,
                                ),
                                Err(e) => Err(format!("Couldn't read update response: {e}")),
                            }
                        }
                    }
                    Err(e) => Err(format!("Couldn't check for updates: {e}")),
                };
                s.say(Msg::AppUpdateChecked { quiet, result });
            }),
            AppCmd::DownloadAppUpdate { .. } | AppCmd::CancelAppUpdate | AppCmd::RestartForAppUpdate => {}
            other => return Some(other),
        }
        None
    }

    /// Saves one setting of an extension (its value as JSON), then sends its screen again.
    pub fn set_source_setting(&self, source_id: i64, key: String, value_json: String) {
        let s = self.shared.clone();
        self.lists.run(move || {
            if let Err(e) = s.engine.set_setting(source_id, &key, &value_json) {
                s.say(Msg::Toast(e));
            }
            s.send_settings(source_id);
        });
    }

    pub fn poll(&self) -> Vec<Msg> {
        self.got.try_iter().collect()
    }
}

impl Shared {
    /// The bitrate to ask the system's downloader for (see `hls_min_bitrate`), logged.
    fn stream_min_bitrate(&self, url: &str, headers: &[(String, String)], quality: &str) -> i64 {
        use crate::episodes as ep;
        let min_bps = ep::fetch_text(&self.video, url, headers).map_or(0, |m| ep::hls_min_bitrate(&m, quality));
        log::info!("saving a stream: quality '{quality}', minimum bitrate {min_bps}");
        min_bps
    }

    pub fn test_hls(self: &Arc<Self>, url: &str, quality: &str) -> i32 {
        let _ = std::fs::create_dir_all(self.downloads.join("test/hls/c1.part"));
        let _ = std::fs::write(self.downloads.join("test/hls/c1.part/stream"), "");
        let ok = crate::hls::start(1, url, &[], "Test stream", &crate::hls::episode_note("test/hls/c1", "Test stream", &serde_json::json!([])), self.stream_min_bitrate(url, &[], quality));
        self.watch_hls();
        ok
    }

    fn say(&self, m: Msg) {
        let _ = self.send.send(m);
        (self.wake)();
    }

    fn send_settings(&self, source_id: i64) {
        match self.engine.settings(source_id) {
            Ok(json) if json != "[]" => self.say(Msg::Settings { source_id, json, err: String::new() }),
            Ok(_) => self.say(Msg::Toast("No settings".into())),
            Err(err) => self.say(Msg::Settings { source_id, json: "[]".into(), err }),
        }
    }

    /// The installed extensions' sources and versions, from what was kept at install (no module
    /// is started for this).
    fn send_installed(&self) {
        let installed = self.engine.installed_with_checksums();
        let sources: Vec<SourceInfo> = installed
            .iter()
            .flat_map(|d| {
                d.sources.iter().map(move |s| SourceInfo {
                    id: s.id,
                    name: s.name.clone(),
                    lang: s.lang.clone(),
                    pkg_name: d.pkg.clone(),
                    supports_latest: s.latest,
                    is_nsfw: d.nsfw != 0,
                    is_local: false,
                    base_url: s.site.clone(),
                    kind: i32::from(s.anime),
                    configurable: s.settings,
                })
            })
            .collect();
        let codes = installed.iter().map(|d| (d.pkg.clone(), d.code)).collect();
        let names = installed.iter().map(|d| (d.pkg.clone(), d.version.clone())).collect();
        let _ = self.send.send(Msg::Sources(sources));
        let checksums = installed.iter().filter_map(|d| d.module_sha256.clone().map(|sha| (d.pkg.clone(), sha))).collect();
        self.say(Msg::Versions(codes, names, checksums));
    }

    /// A list of converted extensions, or marks a Mihon/Aniyomi APK list incompatible.
    fn repo(&self, url: &str) {
        if url == manga_core::ui::OFFICIAL_LIST { log::info!("extensions: fetching published list"); }
        let ours = if url.trim_end_matches('/').ends_with(".json") { index::fetch(url) } else { Ok(None) };
        match ours {
            Ok(Some(entries)) => {
                let had_entries = !entries.is_empty();
                let supported: Vec<index::Entry> = entries
                    .into_iter()
                    .filter(|e| self.engine.supports_build(&e.build))
                    .collect();
                if had_entries && supported.is_empty() {
                    self.say(Msg::Repo(url.to_string(), Err(manga_core::ui::REPO_INCOMPATIBLE_MARKER.to_string())));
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
                self.say(Msg::Repo(url.to_string(), Ok(list)));
            }
            Ok(None) => {
                match repo::fetch(url) {
                    Ok(_) => {
                        // Its details, kept for backups that Mihon and Aniyomi can restore.
                        if let Ok(text) = repo::fetch_meta(&manga_core::ui::repo_meta_url(url)) {
                            let _ = self.send.send(Msg::RepoMeta(url.to_string(), text));
                        }
                        self.say(Msg::Repo(url.to_string(), Err(manga_core::ui::REPO_INCOMPATIBLE_MARKER.to_string())));
                    }
                    Err(e) => self.say(Msg::Repo(url.to_string(), Err(e))),
                }
            }
            Err(e) => self.say(Msg::Repo(url.to_string(), Err(e))),
        }
    }

    fn install(&self, module_url: &str, pkg: &str) {
        let t = Instant::now();
        let url_path = module_url.split(['?', '#']).next().unwrap_or(module_url);
        let r = if self.engine.entry_for(module_url).is_none()
            && !url_path.ends_with(".js")
            && !url_path.ends_with(".js.gz")
        {
            Err("this extension has no iPhone version".to_string())
        } else {
            self.engine.install(module_url, pkg)
        };
        match r {
            Ok(d) => {
                log::info!("extension {pkg} {} installed in {} ms, {} sources", d.version, t.elapsed().as_millis(), d.sources.len());
                let _ = self.send.send(Msg::Installed { pkg: pkg.to_string(), ok: true, msg: d.code.to_string() });
                self.cover_headers.lock().unwrap().clear();
                self.send_installed();
            }
            Err(e) => {
                log::warn!("extension {pkg} not installed: {e}");
                self.say(Msg::Installed { pkg: pkg.to_string(), ok: false, msg: e });
            }
        }
    }

    fn remove(&self, pkg: &str) {
        match self.engine.remove(pkg) {
            Ok(()) => {
                let _ = self.send.send(Msg::Removed { pkg: pkg.to_string(), ok: true, msg: String::new() });
                self.send_installed();
            }
            Err(e) => self.say(Msg::Removed { pkg: pkg.to_string(), ok: false, msg: e }),
        }
    }

    /// Sends a picture request as the extension made it, following redirects.
    fn fetch(&self, req: &Request) -> Result<Vec<u8>, String> {
        if let Some(net) = &self.pnet {
            return fetch_through(net.as_ref(), req);
        }
        let host = req.url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or("the site").to_string();
        let mut b = ureq::http::Request::builder().method("GET").uri(req.url.as_str());
        let mut headers = req.headers.clone();
        self.jar.apply(&req.url, &mut headers, holo_ext_wasm::net::now_ms());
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
        let response_headers = resp.headers().iter().map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect();
        let body = resp.body_mut().with_config().limit(48 << 20).read_to_vec().map_err(|e| format!("the picture from {host} broke off: {e}"))?;
        let response = holo_ext_wasm::net::Response { status, headers: response_headers, body, ..Default::default() };
        if let Some(failure) = holo_ext_wasm::challenge::detect(&req.url, &response) { return Err(failure.wire()); }
        if status >= 400 { return Err(format!("HTTP {status} from {host}")); }
        Ok(response.body)
    }

    fn save_page_image(&self, source: i64, index: i32, page_url: String, image_url: String, suggested_name: String) {
        let bytes_res: Result<Vec<u8>, String> = if let Some(raw_path) = image_url.strip_prefix("file://") {
            let rebased = crate::paths::rebase_download(raw_path, &self.downloads);
            std::fs::read(&rebased).or_else(|_| std::fs::read(raw_path)).map_err(|e| e.to_string())
        } else if source == manga_core::model::LOCAL_SOURCE_ID || image_url.starts_with("cbz://") {
            manga_core::local::read_local_image_bytes(&image_url)
        } else {
            let p = PageRef { index, url: page_url, image_url };
            self.engine.image_request_info(source, &p).and_then(|(req, intercept)| {
                let cache_addr = if req.url.is_empty() { p.image_url.as_str() } else { req.url.as_str() };
                if cache_addr.starts_with("http") {
                    let cf = self.pages.join(manga_core::disk_cache::page_cache_name(source, cache_addr));
                    if let Some(cached) = manga_core::disk_cache::read_hit(&cf) {
                        return Ok(cached);
                    }
                }
                if intercept { self.engine.image_bytes(source, &p) } else { self.fetch(&req) }
            })
        };
        let bytes = match bytes_res {
            Ok(b) => b,
            Err(e) => {
                self.say(Msg::PageSaved { place: None, err: Some(e) });
                return;
            }
        };
        let ext = manga_core::local::image_extension(&bytes);
        let file_name = format!("{suggested_name}.{ext}");
        let force_files = std::env::var_os("HOLO_SAVE_PAGE_TO_FILES").is_some();
        if !force_files && crate::save_image::save_to_photos(&bytes, &file_name).is_ok() {
            self.say(Msg::PageSaved { place: Some("Photos".to_string()), err: None });
            return;
        }
        let dir = self.documents.join("Saved Pages");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.say(Msg::PageSaved { place: None, err: Some(e.to_string()) });
            return;
        }
        let mut dest = dir.join(&file_name);
        if dest.exists() {
            for n in 2..=9999 {
                let cand = dir.join(format!("{suggested_name}_{n}.{ext}"));
                if !cand.exists() {
                    dest = cand;
                    break;
                }
            }
        }
        match std::fs::write(&dest, &bytes) {
            Ok(()) => self.say(Msg::PageSaved { place: Some("Files / Saved Pages".to_string()), err: None }),
            Err(e) => self.say(Msg::PageSaved { place: None, err: Some(e.to_string()) }),
        }
    }

    fn page(&self, source: i64, key: String, index: i32, url: String, image_url: String, epoch: u64) {
        if self.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
            return;
        }
        let p = PageRef { index, url, image_url };
        let req_info = self.engine.image_request_info(source, &p);
        if self.page_epoch.load(std::sync::atomic::Ordering::Acquire) != epoch {
            return;
        }
        let cache_addr = req_info.as_ref().map(|(r, _)| r.url.as_str()).unwrap_or(p.image_url.as_str());
        let cache_file = cache_addr
            .starts_with("http")
            .then(|| self.pages.join(manga_core::disk_cache::page_cache_name(source, cache_addr)));
        if let Some(cf) = cache_file.as_ref()
            && let Some(cached) = manga_core::disk_cache::read_hit(cf)
            && let Ok((w, h, rgba)) = decode(&cached)
        {
            if self.page_epoch.load(std::sync::atomic::Ordering::Acquire) == epoch {
                self.say(Msg::Page { key, index, w, h, rgba });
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
                        &self.pages,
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
            Ok((w, h, rgba)) => self.say(Msg::Page { key, index, w, h, rgba }),
            Err(err) => self.say(Msg::PageFailed { key, index, err }),
        }
    }

    fn save_bytes(bytes: &[u8], part: &Path, index: usize) -> Result<(), String> {
        let ext = image_ext(bytes)?;
        std::fs::write(part.join(format!("{index:04}.{ext}")), bytes).map_err(|e| e.to_string())
    }

    fn save_page(&self, req: &Request, part: &Path, index: usize, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
        use crate::download_net::Client;
        use std::io::{Read, Write};
        let mut response = self.video.open(req, 48 << 20)?;
        let mut prefix = Vec::new();
        response.body.by_ref().take(65536).read_to_end(&mut prefix).map_err(|e| e.to_string())?;
        let answer = holo_ext_wasm::net::Response { status: response.status, headers: response.headers, body: prefix, ..Default::default() };
        if let Some(failure) = holo_ext_wasm::challenge::detect(&req.url, &answer) { return Err(failure.wire()); }
        if answer.status >= 400 {
            return Err(format!("HTTP {} from {}", answer.status, holo_ext_wasm::jar::host_of(&req.url).unwrap_or_else(|| "the site".into())));
        }
        let ext = image_ext(&answer.body)?;
        let mut file = std::fs::File::create(part.join(format!("{index:04}.{ext}"))).map_err(|e| e.to_string())?;
        if cancelled() { return Err("Cancelled".into()); }
        file.write_all(&answer.body).map_err(|e| e.to_string())?;
        let mut buf = [0; 64 * 1024];
        loop {
            if cancelled() { return Err("Cancelled".into()); }
            let n = response.body.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 { break; }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Saves a chapter's pages one by one into `downloads/s<source>/m<manga>/c<chapter>`, through
    /// a `.part` folder that only becomes the chapter when every page is in.
    fn download(&self, source: i64, manga: i64, chapter: i64, url: &str) -> Result<PathBuf, String> {
        let parent = self.downloads.join(format!("s{source}")).join(format!("m{manga}"));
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
            self.say(Msg::DownloadProgress { chapter_id: chapter, done: 0, total });
            for (i, p) in pages.into_iter().enumerate() {
                if self.cancelled.lock().unwrap().contains(&chapter) {
                    return Err("Cancelled".to_string());
                }
                let pref = PageRef { index: p.index, url: p.url, image_url: p.image_url };
                let (req, intercept) = self.engine.image_request_info(source, &pref)
                    .map_err(|e| format!("page {}: {e}", i + 1))?;
                if intercept {
                    let bytes = self.engine.image_bytes(source, &pref)
                        .map_err(|e| format!("page {}: {e}", i + 1))?;
                    Self::save_bytes(&bytes, &part, i)
                        .map_err(|e| format!("page {}: {e}", i + 1))?;
                } else {
                    self.save_page(&req, &part, i, &|| self.cancelled.lock().unwrap().contains(&chapter))
                        .map_err(|e| format!("page {}: {e}", i + 1))?;
                }
                self.say(Msg::DownloadProgress { chapter_id: chapter, done: i as i32 + 1, total });
            }
            let _ = std::fs::remove_dir_all(&done);
            std::fs::rename(&part, &done).map_err(|e| e.to_string())
        })();
        if r.is_err() {
            let _ = std::fs::remove_dir_all(&part);
        }
        r.map(|_| done)
    }

    /// Saves one episode's video file and subtitles into `downloads/s<source>/m<anime>/c<episode>`
    /// (see `episodes.rs`), through a `.part` folder kept after a failure so the next try resumes.
    fn download_episode(self: &Arc<Self>, source: i64, manga: i64, chapter: i64, url: &str, quality: &str) -> Result<Option<PathBuf>, String> {
        use crate::episodes as ep;
        let (done, part) = ep::dir_for(&self.downloads, source, manga, chapter);
        std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
        let cancelled = || self.cancelled.lock().unwrap().contains(&chapter);
        let r = (|| {
            self.say(Msg::DownloadProgress { chapter_id: chapter, done: 0, total: 0 });
            let (mut cands, lazy) = ep::candidates(&self.engine.videos(source, url)?);
            if cands.is_empty() {
                for tok in lazy {
                    if let Ok(j) = self.engine.hoster(source, &tok) {
                        cands.extend(ep::videos_of(&serde_json::from_str(&j).unwrap_or_default()));
                    }
                }
            }
            let mut stream: Option<ep::Chosen> = None;
            for i in ep::download_order(&cands, quality) {
                if cancelled() {
                    return Err("Cancelled".to_string());
                }
                let Some(ch) = self.engine.resolve(source, &cands[i].token).ok().and_then(|j| ep::chosen_from(&j)) else { continue };
                if ep::looks_hls(&ch.title, &ch.url) {
                    stream.get_or_insert(ch);
                    continue;
                }
                let progress = |d: i32, t: i32| self.say(Msg::DownloadProgress { chapter_id: chapter, done: d, total: t });
                if ep::download_file(&self.video, &ch, &part, &progress, &cancelled)? {
                    ep::finish(&self.video, &ch, &part)?;
                    let _ = std::fs::remove_dir_all(&done);
                    return std::fs::rename(&part, &done).map(|_| Some(done.clone())).map_err(|e| e.to_string());
                }
                let _ = std::fs::remove_file(part.join("video.mp4"));
                stream.get_or_insert(ch);
            }
            // Only streams made of pieces: the system's downloader takes it from here.
            let Some(ch) = stream else { return Err("No downloadable video for this episode".to_string()) };
            let _ = std::fs::write(part.join("stream"), "");
            let subs = ep::save_subtitles(&self.video, &ch, &part);
            let rel = format!("s{source}/m{manga}/c{chapter}");
            let note = crate::hls::episode_note(&rel, &ch.title, &subs);
            // The quality chosen for playback decides which stream of the playlist is saved.
            let min_bps = self.stream_min_bitrate(&ch.url, &ch.headers, quality);
            let started = crate::hls::start(chapter, &ch.url, &ch.headers, &ch.title, &note, min_bps);
            if started <= 0 {
                return Err(format!("The system couldn't start saving this stream ({started})"));
            }
            self.watch_hls();
            Ok(None)
        })();
        match &r {
            Err(e) if e == "Cancelled" => {
                let _ = std::fs::remove_dir_all(&part);
            }
            Err(_) | Ok(_) => {}
        }
        r
    }

    /// Watches the system's stream downloads: tells their progress, and when one ends writes its
    /// `episode.json` (where the package is) and says it is done. Also picks up downloads that went on
    /// while the app was closed. Stops when nothing is left.
    fn watch_hls(self: &Arc<Self>) {
        if self.hls_watching.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let s = self.clone();
        let _ = std::thread::Builder::new().name("hls-watch".into()).spawn(move || {
            let mut quiet = 0;
            let mut ticks = 0u32;
            loop {
                ticks += 1;
                let jobs = crate::hls::parse_list(&crate::hls::list());
                for j in &jobs {
                    if j.done || ticks % 5 == 0 {
                        log::info!("hls job {}: secs {:.1} pct {:.3} bytes {} done {} err '{}' rel '{}'", j.n, j.secs, j.pct, j.bytes, j.done, j.err, j.rel);
                    }
                    if !j.done {
                        let (d, t) = crate::hls::progress_kb(j.pct, j.bytes);
                        s.say(Msg::DownloadProgress { chapter_id: j.n, done: d, total: t });
                        continue;
                    }
                    let note: serde_json::Value = serde_json::from_str(&j.info).unwrap_or_default();
                    let rel = note["dir"].as_str().unwrap_or("");
                    let (done, part) = if rel.is_empty() { (PathBuf::new(), PathBuf::new()) } else {
                        let d = s.downloads.join(rel);
                        let p = d.with_file_name(format!("{}.part", d.file_name().and_then(|n| n.to_str()).unwrap_or("c")));
                        (d, p)
                    };
                    let (dir, err) = if !j.err.is_empty() {
                        let _ = std::fs::remove_dir_all(&part);
                        (String::new(), Some(j.err.clone()))
                    } else if rel.is_empty() || j.rel.is_empty() {
                        (String::new(), Some("The saved stream can't be found".to_string()))
                    } else {
                        let _ = std::fs::create_dir_all(&part);
                        let _ = std::fs::remove_file(part.join("stream"));
                        match std::fs::write(part.join("episode.json"), crate::hls::episode_json(&j.rel, &note)) {
                            Ok(()) => {
                                let _ = std::fs::remove_dir_all(&done);
                                match std::fs::rename(&part, &done) {
                                    Ok(()) => (done.display().to_string(), None),
                                    Err(e) => (String::new(), Some(e.to_string())),
                                }
                            }
                            Err(e) => (String::new(), Some(e.to_string())),
                        }
                    };
                    s.cancelled.lock().unwrap().remove(&j.n);
                    // Said before it is forgotten: an empty list then means every answer is already on its way.
                    s.say(Msg::DownloadDone { chapter_id: j.n, dir, err });
                    crate::hls::forget(j.n);
                }
                // A download from before the app was closed shows up a moment after the system is asked.
                // A relaunch from the system is being served: stay until it has been answered.
                if jobs.is_empty() && !crate::hls::events_waiting() {
                    quiet += 1;
                    if quiet >= 5 {
                        // Asked again just before, in case a download was started in the last moment.
                        let n = if crate::hls::parse_list(&crate::hls::list()).is_empty() { crate::episodes::sweep_packages(&crate::hls::home(), &s.downloads) } else { 0 };
                        if n > 0 {
                            log::info!("hls: {n} unused saved stream(s) removed");
                        }
                        break;
                    }
                } else {
                    quiet = 0;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            s.hls_watching.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    /// The request for a cover: with its source's headers when an installed extension has it
    /// (asked once in a while, not per cover), else plain.
    fn cover_request_info(&self, source: i64, url: &str) -> (Request, bool) {
        let plain = Request { method: "GET".into(), url: url.to_string(), ..Default::default() };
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
                // Cookies belong to one address; the rest is the source's own.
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
            return Err("no address".to_string());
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

    /// A cover from the persistent folder (falling back to Caches or stable cover_key), or from the web and kept there.
    fn cover(&self, source: i64, key: String, url: &str) -> Msg {
        let persistent = key.starts_with("cov:");
        let dir = if persistent { &self.persistent_covers } else { &self.covers };
        let _ = std::fs::create_dir_all(dir);
        let url_name = manga_core::disk_cache::cover_url_name(url);
        let file = dir.join(&url_name);
        let legacy = self.covers.join(&url_name);
        let key_file = persistent.then(|| self.persistent_covers.join(manga_core::disk_cache::cover_key_name(&key)));
        // The person's own files: a picture in a folder or inside an archive, read here.
        if url.starts_with("file://") || url.starts_with("cbz://") {
            return match manga_core::local::decode_local_image(url, COVER_PX * 3) {
                Ok((w, h, rgba)) => {
                    let sq = manga_draw::shape::fit_cover_square(&rgba, w, h, COVER_PX);
                    Msg::Cover { key, w: COVER_PX, h: COVER_PX, rgba: sq }
                }
                Err(e) => {
                    log::info!("cover {url}: {e}");
                    Msg::Cover { key, w: 0, h: 0, rgba: Vec::new() }
                }
            };
        }
        let cached = manga_core::disk_cache::read_hit(&file)
            .or_else(|| if persistent { manga_core::disk_cache::read_hit(&legacy) } else { None });
        let fresh = cached.is_none();
        let got = cached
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
        match got.and_then(|b| decode(&b)) {
            Ok((w, h, rgba)) if (w, h) != (COVER_PX, COVER_PX) || fresh => {
                let sq = manga_draw::shape::fit_cover_square(&rgba, w, h, COVER_PX);
                if let Ok(encoded) = manga_core::disk_cache::encode_cover_jpeg(&sq, COVER_PX, 85) {
                    let _ = manga_core::disk_cache::write_atomic(&file, &encoded);
                    if let Some(kf) = key_file.as_ref() {
                        let _ = manga_core::disk_cache::write_atomic(kf, &encoded);
                    }
                }
                Msg::Cover { key, w: COVER_PX, h: COVER_PX, rgba: sq }
            }
            Ok((w, h, rgba)) => Msg::Cover { key, w, h, rgba },
            Err(e) => {
                log::info!("cover {url}: {e}");
                Msg::Cover { key, w: 0, h: 0, rgba: Vec::new() }
            }
        }
    }
}

/// Chapters still downloading when the app last closed (`downloads/s*/m*/c*.part`).
fn remove_half_downloads(downloads: &Path) {
    let dirs = |p: &Path| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    for source in dirs(downloads) {
        for manga in dirs(&source) {
            for ch in dirs(&manga) {
                // A stream being saved by the system keeps its folder (its subtitles wait there).
                if ch.extension().is_some_and(|e| e == "part") && !ch.join("stream").exists() {
                    let _ = std::fs::remove_dir_all(&ch);
                }
            }
        }
    }
}

fn manga_item(source_id: i64, anime: bool, t: &Title) -> MangaItem {
    MangaItem {
        source_id,
        kind: i32::from(anime),
        url: t.url.clone(),
        title: t.title.clone(),
        author: t.author.clone(),
        artist: t.artist.clone(),
        description: t.description.clone(),
        genre: t.genre.clone(),
        status: t.status,
        thumbnail_url: t.thumbnail_url.clone(),
        ..Default::default()
    }
}

fn image_ext(bytes: &[u8]) -> Result<&'static str, String> {
    manga_core::avif::image_ext(bytes)
}

fn decode(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    manga_core::avif::decode_rgba(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use holo_ext_wasm::engine::Options;
    use holo_ext_wasm::net::{Net, Response};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        let img = image::RgbaImage::from_pixel(40, 60, image::Rgba([10, 200, 30, 255]));
        image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    /// Serves [files] by path on [bind]; every request's head is kept in [heads].
    fn serve_on(bind: &str, files: HashMap<String, Vec<u8>>, heads: Arc<Mutex<Vec<String>>>) -> String {
        let listener = TcpListener::bind(bind).unwrap();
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

    /// Serves [files] by path on IPv4 loopback; every request's head is kept in [heads].
    fn serve(files: HashMap<String, Vec<u8>>, heads: Arc<Mutex<Vec<String>>>) -> String {
        serve_on("127.0.0.1:0", files, heads)
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("holo-ios-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// Plays the extension behind the test module (see holo_ext_wasm::testing).
    struct Site {
        pictures: String,
        covers: String,
        anime: bool,
    }

    impl Net for Site {
        fn send(&self, req: &Request) -> Result<Response, String> {
            let cmd = req.url.strip_prefix("fake://").unwrap_or("");
            let p = &self.pictures;
            let body = match cmd.split(' ').next().unwrap_or("") {
                "version" => "OK\n2\n".to_string(),
                "sources" if self.anime => "OK\n77\ten\tFake\ttrue\thttps://fake.example\tfalse\tanime\n".to_string(),
                "sources" => "OK\n77\ten\tFake\ttrue\thttps://fake.example\n".to_string(),
                "episodes" if self.anime => "OK\n/e/2\tEpisode 2\t2.0\t1700000000000\t\n/e/1\tEpisode 1\t1.0\t1690000000000\t\n".to_string(),
                "videos" => format!("OK\n[{{\"name\":\"Direct\",\"token\":\"h|0\",\"lazy\":false,\"videos\":[{{\"token\":\"v|0\",\"title\":\"1080p\",\"url\":\"{p}/a.mp4\",\"headers\":{{}},\"subtitles\":[{{\"url\":\"{p}/en.vtt\",\"lang\":\"en\"}}]}}]}},{{\"name\":\"Later\",\"token\":\"h|1\",\"lazy\":true,\"videos\":[]}}]\n"),
                "hoster" => "OK\n[{\"token\":\"v|1\",\"title\":\"720p\",\"url\":\"\"}]\n".to_string(),
                "resolve" => format!("OK\n{{\"token\":\"v|1\",\"title\":\"720p\",\"url\":\"{p}/b.mp4\",\"headers\":{{\"Referer\":\"https://fake.example/\"}},\"subtitles\":[{{\"url\":\"{p}/en.vtt\",\"lang\":\"en\"}}]}}\n"),
                "popular" => format!("OK\nhasNextPage\tfalse\n/t/1\tFirst\t{}/c.png\n", self.covers),
                "details" => "OK\ntitle\tFirst\nauthor\tSomeone\nstatus\t1\n".to_string(),
                "chapters" => "OK\n/c/2\tChapter 2\t2.0\t1700000000000\t\n/c/1\tChapter 1\t1.0\t1690000000000\t\n".to_string(),
                "pages" if cmd.contains("/c/4") => "OK\n0\t\t/scrambled.png\n".to_string(),
                "pages" if cmd.contains("/c/3") => "OK\n0\t\t/p0.png\n1\t\t/p0.png\n".to_string(),
                "pages" => "OK\n0\t\t/p0.png\n1\t\t/missing.png\n".to_string(),
                "image" if cmd.contains("/scrambled.png") => {
                    format!("OK\nurl\t{p}/scrambled.png\nintercept\ttrue\n")
                }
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
                "cover" => format!("OK\nurl\t{}/c.png\nheader\tReferer\thttps://fake.example/\nheader\tCookie\tk=v\n", self.covers),
                _ => "ERROR java.lang.IllegalStateException: unknown command\n".to_string(),
            };
            Ok(Response { status: 200, reason: "OK".into(), body: body.into_bytes(), ..Default::default() })
        }
    }

    struct Rig {
        host: Host,
        paths: Paths,
        woke: Receiver<()>,
        heads: Arc<Mutex<Vec<String>>>,
        base: String,
        d: PathBuf,
    }

    fn rig(name: &str) -> Rig {
        rig_with(name, false)
    }

    fn rig_with(name: &str, anime: bool) -> Rig {
        let d = dir(name);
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
            ("/v.m3u8".to_string(), b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nseg0.ts\n#EXT-X-ENDLIST\n".to_vec()),
            ("/en.vtt".to_string(), b"WEBVTT\n\n00:00.000 --> 00:01.000\nHello\n".to_vec()),
            ("/b.mp4".to_string(), (0..3000u32).flat_map(|i| i.to_le_bytes()).collect()),
        ]);
        let base = serve(files, heads.clone());
        let covers = serve_on("[::1]:0", HashMap::from([("/c.png".to_string(), png())]), heads.clone());
        let paths = Paths { data: d.join("d"), caches: d.join("c"), documents: d.join("f") };
        #[cfg(target_os = "macos")]
        let js_runner: Arc<dyn holo_ext_wasm::vm::JsModuleRunner> = Arc::new(crate::js::Jsc);
        #[cfg(not(target_os = "macos"))]
        let js_runner: Arc<dyn holo_ext_wasm::vm::JsModuleRunner> = Arc::new(holo_ext_wasm::js::quickjs::QuickJsEngine);
        let engine = Engine::new(paths.data.join("extensions"), Arc::new(Site { pictures: base.clone(), covers, anime }), Options::default())
            .with_js_module(js_runner);
        let (tx, woke) = channel();
        let host = Host::with_engine(&paths, Arc::new(move || {
            let _ = tx.send(());
        }), engine);
        Rig { host, paths, woke, heads, base, d }
    }

    impl Rig {
        /// The next answers, waiting for at least one.
        fn answers(&self) -> Vec<Msg> {
            self.woke.recv_timeout(Duration::from_secs(20)).expect("an answer");
            std::thread::sleep(Duration::from_millis(50));
            self.host.poll()
        }

        fn ask_none(&self, cmd: AppCmd) {
            assert!(self.host.handle(cmd).is_none(), "the host's request");
            std::thread::sleep(Duration::from_millis(300));
        }

        fn ask(&self, cmd: AppCmd) -> Vec<Msg> {
            assert!(self.host.handle(cmd).is_none(), "the host's request");
            self.answers()
        }
    }

    #[test]
    fn translation_commands_are_the_translators_and_a_chapter_without_a_service_says_what_to_set_up() {
        use holo_translate::worker::Event;
        let r = rig("translate");
        let state = manga_core::ui::AppState::new(3.0);
        assert!(!r.host.translate(&AppCmd::ReloadExtensions, &state), "other commands are not its");
        let chapter = AppCmd::TranslateChapter { chapter_id: 5, dir: r.paths.downloads().join("s1").display().to_string(), script: holo_translate::lines::Script::Japanese, language: "English".into(), pages: 4, pictures: false };
        assert!(r.host.translate(&chapter, &state));
        let got = r.answers();
        let said = got.iter().find_map(|m| match m {
            Msg::Translate(Event::Translated { chapter_id: 5, error, .. }) => error.clone(),
            _ => None,
        });
        assert_eq!(said.as_deref(), Some("Set up a translation service in Settings"), "{}", got.len());
        // The pack is reported, with nothing in it yet.
        r.host.start_translation(&state);
        let mut seen = false;
        for _ in 0..3 {
            seen |= r.answers().iter().any(|m| matches!(m, Msg::Translate(Event::Pack { installed, .. }) if installed.is_empty()));
            if seen {
                break;
            }
        }
        assert!(seen, "the pack is reported");
    }

    #[test]
    fn a_converted_extension_installs_from_a_list_and_answers_every_screen() {
        let r = rig("ext");
        let url = format!("{}/index.json", r.base);
        let got = r.ask(AppCmd::FetchRepoIndex { repo_url: url.clone() });
        let [Msg::Repo(u, Ok(list))] = got.as_slice() else { panic!("a list") };
        assert_eq!(u, &url);
        assert_eq!((list[0].pkg.as_str(), list[0].apk.as_str(), list[0].installed_code), ("test.fake", format!("{}/fake.js", r.base).as_str(), 0));
        assert!(list[0].unpacked_sha256.is_some());
        assert!(list[0].installed_sha256.is_none());
        assert_eq!(list[0].repo_base_url, r.base);
        assert_eq!(list[0].source_ids, vec![77]);

        let got = r.ask(AppCmd::InstallExtension { apk_url: list[0].apk.clone(), pkg_name: "test.fake".into() });
        assert!(matches!(&got[0], Msg::Installed { ok: true, msg, .. } if msg == "3"), "installed at its version code");
        let Some(Msg::Sources(sources)) = got.iter().find(|m| matches!(m, Msg::Sources(_))) else { panic!("the sources") };
        assert_eq!((sources[0].id, sources[0].pkg_name.as_str(), sources[0].supports_latest, sources[0].base_url.as_str()), (77, "test.fake", true, "https://fake.example"));
        assert!(got.iter().any(|m| matches!(m, Msg::Versions(c, n, checksums) if c["test.fake"] == 3 && n["test.fake"] == "1.0.3" && Some(&checksums["test.fake"]) == list[0].unpacked_sha256.as_ref())));

        let got = r.ask(AppCmd::FetchSourceFeed { source_id: 77, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
        let [Msg::Feed { items, more: false, err: None, .. }] = got.as_slice() else { panic!("a feed") };
        assert_eq!((items[0].source_id, items[0].title.as_str()), (77, "First"));
        let cover = items[0].thumbnail_url.clone();
        let got = r.ask(AppCmd::FetchCoverImage { source_id: 77, cover_key: "k".into(), url: cover });
        assert!(matches!(got.as_slice(), [Msg::Cover { w, .. }] if *w == COVER_PX));
        let heads = r.heads.lock().unwrap().clone();
        let cover_head = heads.iter().find(|h| h.starts_with("GET /c.png")).unwrap();
        assert!(cover_head.contains("eferer: https://fake.example/"), "the source's headers: {cover_head}");
        assert!(!cover_head.contains("k=v"), "a cookie for one address is not reused for others");

        let got = r.ask(AppCmd::FetchMangaDetails { source_id: 77, manga_url: "/t/1".into(), manga_title: String::new() });
        assert!(matches!(got.as_slice(), [Msg::Details { item, err: None }] if item.author == "Someone" && item.url == "/t/1"));
        let got = r.ask(AppCmd::FetchChapters { source_id: 77, manga_url: "/t/1".into(), manga_title: String::new(), background: false });
        assert!(matches!(got.as_slice(), [Msg::Chapters { chapters, err: None, .. }] if chapters.len() == 2 && chapters[0].chapter_number == 2.0));
        let got = r.ask(AppCmd::FetchPageList { source_id: 77, chapter_url: "/c/2".into() });
        let [Msg::PageList { pages, err: None, .. }] = got.as_slice() else { panic!("pages") };
        assert_eq!(pages.len(), 2);
        let got = r.ask(AppCmd::FetchPageImage { source_id: 77, page_key: "p0".into(), page_index: 0, page_url: String::new(), image_url: pages[0].image_url.clone() });
        assert!(matches!(got.as_slice(), [Msg::Page { w: 40, h: 60, .. }]), "the picture's own size");
        assert!(r.heads.lock().unwrap().iter().any(|h| h.starts_with("GET /p0.png") && h.contains("eferer: https://fake.example/")));
        // Repeated fetch hits the LRU page cache without another HTTP request until cleared.
        let n_cached = r.heads.lock().unwrap().len();
        let got = r.ask(AppCmd::FetchPageImage { source_id: 77, page_key: "p0cached".into(), page_index: 0, page_url: String::new(), image_url: pages[0].image_url.clone() });
        assert!(matches!(got.as_slice(), [Msg::Page { w: 40, h: 60, .. }]));
        assert_eq!(r.heads.lock().unwrap().len(), n_cached, "cached page did not re-hit network");
        r.host.handle(AppCmd::ClearCoverCache);
        std::thread::sleep(Duration::from_millis(50));
        // A cookie the person earned in the web view goes with the extension's picture request, with the view's identity.
        let jar = r.host.site_cookies();
        let ck = |name: &str, value: &str| holo_ext_wasm::jar::Cookie { domain: "127.0.0.1".into(), path: "/".into(), name: name.into(), value: value.into(), secure: false, expires_ms: 0 };
        jar.replace_for_site(&r.base, "WebView/9", vec![ck("cf", "earned")]);
        let n = r.heads.lock().unwrap().len();
        let got = r.ask(AppCmd::FetchPageImage { source_id: 77, page_key: "p0b".into(), page_index: 0, page_url: String::new(), image_url: pages[0].image_url.clone() });
        assert!(matches!(got.as_slice(), [Msg::Page { .. }]));
        let heads = r.heads.lock().unwrap().clone();
        let sent = heads[n..].iter().find(|h| h.starts_with("GET /p0.png")).expect("the request");
        let low = sent.to_lowercase();
        assert!(low.contains("cookie: cf=earned") && low.contains("user-agent: webview/9"), "the web view's cookie and identity: {sent}");
        jar.replace_for_site(&r.base, "", vec![]);
        let got = r.ask(AppCmd::FetchPageImage { source_id: 77, page_key: "p1".into(), page_index: 1, page_url: String::new(), image_url: pages[1].image_url.clone() });
        assert!(matches!(got.as_slice(), [Msg::PageFailed { err, .. }] if err.contains("404")), "a missing page says why");

        let got = r.ask(AppCmd::RemoveExtension { pkg_name: "test.fake".into() });
        assert!(matches!(&got[0], Msg::Removed { ok: true, .. }));
        assert!(got.iter().any(|m| matches!(m, Msg::Sources(s) if s.is_empty())));
        let got = r.ask(AppCmd::FetchSourceFeed { source_id: 77, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
        assert!(matches!(got.as_slice(), [Msg::Feed { err: Some(_), .. }]), "a removed source answers with an error line");
        assert!(r.host.handle(AppCmd::Haptic).is_some(), "other requests are not the host's");
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn filters_a_filtered_search_and_the_extensions_settings_reach_the_screens() {
        let r = rig("filters");
        let got = r.ask(AppCmd::FetchRepoIndex { repo_url: format!("{}/index.json", r.base) });
        let [Msg::Repo(_, Ok(list))] = got.as_slice() else { panic!("a list") };
        r.ask(AppCmd::InstallExtension { apk_url: list[0].apk.clone(), pkg_name: "test.fake".into() });

        let got = r.ask(AppCmd::FetchSourceFilters { source_id: 77 });
        let [Msg::Filters { source_id: 77, json }] = got.as_slice() else { panic!("filters") };
        assert!(json.contains("Safe"));
        // The filters go with the search (two tabs: query and filters), and not with a plain one.
        let with = r.ask(AppCmd::FetchSourceFeed { source_id: 77, feed: BrowseFeed::Search, query: "q".into(), page: 1, filters: json.clone() });
        assert!(matches!(&with[0], Msg::Feed { items, .. } if items[0].title == "Found 2"));
        let without = r.ask(AppCmd::FetchSourceFeed { source_id: 77, feed: BrowseFeed::Search, query: "q".into(), page: 1, filters: String::new() });
        assert!(matches!(&without[0], Msg::Feed { items, .. } if items[0].title == "Found 1"));

        let got = r.ask(AppCmd::OpenSourceSettings { source_id: 77 });
        assert!(matches!(got.as_slice(), [Msg::Settings { source_id: 77, json, err }] if json.contains("saver") && err.is_empty()));
        // The page asks through the shared request; the module saves it and the screen comes again.
        assert!(r.host.handle(AppCmd::SetSourceSetting { source_id: 77, key: "saver".into(), value_json: "true".into() }).is_none());
        let got = r.answers();
        assert!(matches!(got.as_slice(), [Msg::Settings { source_id: 77, .. }]), "the screen is sent again after a change");
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn an_anime_source_lists_episodes_and_gives_videos_servers_and_subtitles_to_the_player() {
        let r = rig_with("anime", true);
        let got = r.ask(AppCmd::FetchRepoIndex { repo_url: format!("{}/index.json", r.base) });
        let [Msg::Repo(_, Ok(list))] = got.as_slice() else { panic!("a list") };
        let got = r.ask(AppCmd::InstallExtension { apk_url: list[0].apk.clone(), pkg_name: "test.fake".into() });
        let Some(Msg::Sources(sources)) = got.iter().find(|m| matches!(m, Msg::Sources(_))) else { panic!("the sources") };
        assert_eq!(sources[0].kind, 1, "the app lists it as an anime source");
        // Its titles are anime titles (the app opens the player for them, not the reader).
        let got = r.ask(AppCmd::FetchSourceFeed { source_id: 77, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
        assert!(matches!(got.as_slice(), [Msg::Feed { items, .. }] if items[0].kind == 1));
        let got = r.ask(AppCmd::FetchMangaDetails { source_id: 77, manga_url: "/t/1".into(), manga_title: String::new() });
        assert!(matches!(got.as_slice(), [Msg::Details { item, .. }] if item.kind == 1));
        // The episodes come as the chapter list does.
        let got = r.ask(AppCmd::FetchChapters { source_id: 77, manga_url: "/t/1".into(), manga_title: String::new(), background: false });
        assert!(matches!(got.as_slice(), [Msg::Chapters { chapters, err: None, .. }] if chapters.len() == 2 && chapters[0].name == "Episode 2"));
        // The servers: a ready one and a lazy one; the tokens say which source they came from.
        let got = r.ask(AppCmd::FetchVideos { source_id: 77, episode_url: "/e/1".into() });
        let [Msg::Videos { json, err }] = got.as_slice() else { panic!("videos") };
        assert!(err.is_empty());
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!((v[0]["videos"][0]["token"].as_str(), v[1]["token"].as_str(), v[1]["lazy"].as_bool()), (Some("s77|v|0"), Some("s77|h|1"), Some(true)));
        let got = r.ask(AppCmd::LoadHoster { token: "s77|h|1".into() });
        assert!(matches!(got.as_slice(), [Msg::Hoster { token, json, err }] if token == "s77|h|1" && json.contains("s77|v|1") && err.is_empty()));
        let got = r.ask(AppCmd::ResolveVideo { token: "s77|v|1".into() });
        let [Msg::Resolved { token, json, err }] = got.as_slice() else { panic!("resolved") };
        assert!(err.is_empty() && token == "s77|v|1" && json.contains("/b.mp4") && json.contains("Referer"), "{json}");
        // A token from nowhere is an error the player can show, not a crash.
        let got = r.ask(AppCmd::ResolveVideo { token: "tio|x".into() });
        assert!(matches!(got.as_slice(), [Msg::Resolved { err, .. }] if !err.is_empty()));
        // The subtitle file is fetched with the video's headers.
        let got = r.ask(AppCmd::FetchSubtitle { url: format!("{}/en.vtt", r.base), headers: vec![("Referer".into(), "https://fake.example/".into())] });
        assert!(matches!(got.as_slice(), [Msg::Subtitle { text, err, .. }] if text.contains("Hello") && err.is_empty()));
        assert!(r.heads.lock().unwrap().iter().any(|h| h.starts_with("GET /en.vtt") && h.contains("eferer: https://fake.example/")));
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn a_stream_with_separate_sound_gets_a_master_playlist_made_with_the_streams_headers() {
        let r = rig_with("sndmaster", true);
        let audio = vec![manga_core::player::Track { url: format!("{}/ja.m3u8", r.base), lang: "Japanese".into() }, manga_core::player::Track { url: format!("{}/en.m3u8", r.base), lang: "English".into() }];
        let url = format!("{}/v.m3u8", r.base);
        let got = r.ask(AppCmd::PlayVideo { url: url.clone(), headers: vec![("Referer".into(), "https://fake.example/".into())], resume_ms: 7, title: "Ep".into(), audio: audio.clone() });
        let [Msg::StreamReady { url: u, master: Some(text), headers, resume_ms }] = got.as_slice() else { panic!("a master playlist is made, got {} messages", got.len()) };
        assert_eq!((u, *resume_ms, headers.len()), (&url, 7, 1));
        assert!(text.contains("NAME=\"Japanese\"") && text.contains("NAME=\"English\"") && text.contains(&format!("AUDIO=\"holo-audio\"\n{url}")), "{text}");
        assert!(r.heads.lock().unwrap().iter().any(|h| h.starts_with("GET /v.m3u8") && h.contains("eferer: https://fake.example/")));
        // A page that is no playlist leaves the stream to play as it is.
        let got = r.ask(AppCmd::PlayVideo { url: format!("{}/en.vtt", r.base), headers: vec![], resume_ms: 0, title: "Ep".into(), audio });
        assert!(matches!(got.as_slice(), [Msg::StreamReady { master: None, .. }]));
        // No separate sound: the host leaves it to the app.
        assert!(r.host.handle(AppCmd::PlayVideo { url, headers: vec![], resume_ms: 0, title: "Ep".into(), audio: vec![] }).is_some());
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn an_episode_is_saved_with_its_subtitles_read_back_for_the_player_and_deleted() {
        let r = rig_with("epdl", true);
        let got = r.ask(AppCmd::FetchRepoIndex { repo_url: format!("{}/index.json", r.base) });
        let [Msg::Repo(_, Ok(list))] = got.as_slice() else { panic!("a list") };
        r.ask(AppCmd::InstallExtension { apk_url: list[0].apk.clone(), pkg_name: "test.fake".into() });
        let dl = AppCmd::DownloadEpisode { source_id: 77, manga_id: 4, chapter_id: 9, episode_url: "/e/1".into(), episode_name: "Episode 1".into(), quality: "720".into() };
        assert!(r.host.handle(dl).is_none());
        let mut done = None;
        for _ in 0..8 {
            for m in r.answers() {
                if let Msg::DownloadDone { chapter_id: 9, dir, err } = m {
                    done = Some((dir, err));
                }
            }
            if done.is_some() {
                break;
            }
        }
        let (dir, err) = done.expect("the download ends");
        assert_eq!(err, None);
        let dir = PathBuf::from(dir);
        assert!(dir.ends_with("s77/m4/c9") && !dir.with_file_name("c9.part").exists());
        let file = std::fs::read(dir.join("video.mp4")).unwrap();
        assert_eq!(file.len(), 12000, "the whole file");
        assert!(r.heads.lock().unwrap().iter().any(|h| h.starts_with("GET /b.mp4") && h.contains("eferer: https://fake.example/")), "with the source's headers");
        assert!(std::fs::read_to_string(dir.join("sub0.vtt")).unwrap().contains("Hello"));
        // The player reads the folder back: one server, the saved file, the saved subtitle.
        let got = r.ask(AppCmd::LoadDownloadedEpisode { path: dir.display().to_string() });
        let [Msg::Videos { json, err }] = got.as_slice() else { panic!("videos") };
        assert!(err.is_empty(), "{err}");
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(v[0]["videos"][0]["url"], format!("file://{}/video.mp4", dir.display()));
        let sub = v[0]["videos"][0]["subtitles"][0]["url"].as_str().unwrap().to_string();
        let got = r.ask(AppCmd::FetchSubtitle { url: sub, headers: vec![] });
        assert!(matches!(got.as_slice(), [Msg::Subtitle { text, err, .. }] if text.contains("Hello") && err.is_empty()), "a saved subtitle file is read from disk");
        // A folder with nothing in it says so.
        let got = r.ask(AppCmd::LoadDownloadedEpisode { path: r.paths.downloads().join("s77/m4/c1").display().to_string() });
        assert!(matches!(got.as_slice(), [Msg::Videos { err, .. }] if !err.is_empty()));
        r.ask_none(AppCmd::DeleteDownloadedChapter { downloaded_path: dir.display().to_string() });
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn the_persons_own_files_are_listed_and_read_without_any_extension() {
        let r = rig("local");
        let png = |c: u8| {
            let mut b = Vec::new();
            image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(30, 45, image::Rgb([c, c, c]))).write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png).unwrap();
            b
        };
        let title = r.paths.local().join("Berserk");
        std::fs::create_dir_all(title.join("Chapter 1")).unwrap();
        std::fs::write(title.join("cover.png"), png(200)).unwrap();
        std::fs::write(title.join("Chapter 1/001.png"), png(10)).unwrap();
        std::fs::write(title.join("Chapter 1/002.png"), png(20)).unwrap();

        let got = r.ask(AppCmd::FetchSourceFeed { source_id: LOCAL_SOURCE_ID, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
        let [Msg::Feed { items, more: false, err: None, .. }] = got.as_slice() else { panic!("a feed") };
        assert_eq!((items.len(), items[0].title.as_str()), (1, "Berserk"));
        let found = r.ask(AppCmd::FetchSourceFeed { source_id: LOCAL_SOURCE_ID, feed: BrowseFeed::Search, query: "zzz".into(), page: 1, filters: String::new() });
        assert!(matches!(found.as_slice(), [Msg::Feed { items, .. }] if items.is_empty()), "the search narrows the list");
        // The search across all sources asks the folder too, not an extension.
        let all = r.ask(AppCmd::FetchGlobalSearch { source_id: LOCAL_SOURCE_ID, query: "berserk".into() });
        assert!(matches!(all.as_slice(), [Msg::GlobalSearch { items, err: None, .. }] if items.len() == 1), "the folder is searched");
        let none = r.ask(AppCmd::FetchGlobalSearch { source_id: LOCAL_SOURCE_ID, query: "zzz".into() });
        assert!(matches!(none.as_slice(), [Msg::GlobalSearch { items, err: None, .. }] if items.is_empty()));

        let got = r.ask(AppCmd::FetchCoverImage { source_id: LOCAL_SOURCE_ID, cover_key: "k".into(), url: items[0].thumbnail_url.clone() });
        assert!(matches!(got.as_slice(), [Msg::Cover { w, .. }] if *w == COVER_PX), "the folder's cover.png is read from the file");
        let got = r.ask(AppCmd::FetchChapters { source_id: LOCAL_SOURCE_ID, manga_url: items[0].url.clone(), manga_title: String::new(), background: false });
        let [Msg::Chapters { chapters, err: None, .. }] = got.as_slice() else { panic!("chapters") };
        assert_eq!(chapters.len(), 1);
        let got = r.ask(AppCmd::FetchPageList { source_id: LOCAL_SOURCE_ID, chapter_url: chapters[0].url.clone() });
        let [Msg::PageList { pages, err: None, .. }] = got.as_slice() else { panic!("pages") };
        assert_eq!(pages.len(), 2);
        let got = r.ask(AppCmd::FetchPageImage { source_id: LOCAL_SOURCE_ID, page_key: "p".into(), page_index: 0, page_url: pages[0].url.clone(), image_url: pages[0].image_url.clone() });
        assert!(matches!(got.as_slice(), [Msg::Page { w: 30, h: 45, .. }]), "the picture's own size");
        assert!(r.heads.lock().unwrap().is_empty(), "nothing went to the web");
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn an_extension_from_a_mihon_list_is_not_installed_here() {
        let r = rig("apk");
        let got = r.ask(AppCmd::InstallExtension { apk_url: "https://repo.example/apk/x.apk".into(), pkg_name: "x".into() });
        assert!(matches!(got.as_slice(), [Msg::Installed { ok: false, msg, .. }] if msg == "this extension has no iPhone version"));
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn a_cover_is_fetched_squared_and_kept_and_the_cache_can_be_cleared() {
        let r = rig("cover");
        let url = format!("{}/c.png", r.base);
        let got = r.ask(AppCmd::FetchCoverImage { source_id: 1, cover_key: "k".into(), url: url.clone() });
        assert!(matches!(got.as_slice(), [Msg::Cover { w, h, rgba, .. }] if (*w, *h, rgba.len()) == (COVER_PX, COVER_PX, (COVER_PX * COVER_PX * 4) as usize)));
        assert_eq!(std::fs::read_dir(r.paths.covers()).unwrap().count(), 1);
        let asked = r.heads.lock().unwrap().len();
        let got = r.ask(AppCmd::FetchCoverImage { source_id: 1, cover_key: "k".into(), url });
        assert!(matches!(got.as_slice(), [Msg::Cover { w, .. }] if *w == COVER_PX));
        assert_eq!(r.heads.lock().unwrap().len(), asked, "the second came from the file");
        let got = r.ask(AppCmd::FetchCoverImage { source_id: 1, cover_key: "k".into(), url: "http://127.0.0.1:1/none.png".into() });
        assert!(matches!(got.as_slice(), [Msg::Cover { w: 0, h: 0, .. }]), "one that can't be had is empty");
        r.host.handle(AppCmd::ClearCoverCache);
        for _ in 0..100 {
            if !r.paths.covers().exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!r.paths.covers().exists());
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn a_chapter_downloads_into_documents_and_reads_back_from_the_files() {
        let r = rig("download");
        let url = format!("{}/index.json", r.base);
        let got = r.ask(AppCmd::FetchRepoIndex { repo_url: url });
        let [Msg::Repo(_, Ok(list))] = got.as_slice() else { panic!("a list") };
        r.ask(AppCmd::InstallExtension { apk_url: list[0].apk.clone(), pkg_name: "test.fake".into() });
        assert!(r.host.handle(AppCmd::DownloadChapter { source_id: 77, manga_id: 4, chapter_id: 5, chapter_url: "/c/3".into(), chapter_name: "Ch".into() }).is_none());
        let mut progress = Vec::new();
        loop {
            for m in r.answers() {
                match m {
                    Msg::DownloadProgress { chapter_id: 5, done, total } => progress.push((done, total)),
                    Msg::DownloadDone { chapter_id: 5, dir, err } => {
                        assert_eq!(progress.last(), Some(&(2, 2)));
                        return finish(&r, dir, err);
                    }
                    _ => {}
                }
            }
        }
    }

    fn finish(r: &Rig, dir: String, err: Option<String>) {
        assert_eq!(err, None);
        let folder = PathBuf::from(&dir);
        assert_eq!(folder, r.paths.documents.join("downloads/s77/m4/c5"), "inside Documents, where the Files app shows it");
        let mut names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["0000.png", "0001.png"]);
        // Read back from the files alone: the site is not asked again.
        let asked = r.heads.lock().unwrap().len();
        let got = r.ask(AppCmd::LoadDownloadedPages { source_id: 77, chapter_url: "/c/3".into(), downloaded_path: dir.clone(), translated: false });
        let [Msg::PageList { pages, err: None, .. }] = got.as_slice() else { panic!("pages from the folder") };
        assert_eq!(pages.len(), 2);
        let got = r.ask(AppCmd::FetchPageImage { source_id: 77, page_key: "k".into(), page_index: 0, page_url: pages[0].url.clone(), image_url: pages[0].image_url.clone() });
        assert!(matches!(got.as_slice(), [Msg::Page { w: 40, h: 60, .. }]));
        assert_eq!(r.heads.lock().unwrap().len(), asked, "no request to the site");
        // Only what is inside the downloads folder is ever deleted.
        let outside = r.d.join("keep");
        std::fs::create_dir_all(&outside).unwrap();
        r.host.handle(AppCmd::DeleteDownloadedChapter { downloaded_path: outside.display().to_string() });
        r.host.handle(AppCmd::DeleteDownloadedChapter { downloaded_path: dir });
        for _ in 0..100 {
            if !folder.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!folder.exists() && outside.exists());
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn half_downloaded_chapters_from_a_closed_app_are_cleared_at_the_next_start() {
        let d = dir("leftover");
        let left = d.join("downloads/s9/m4/c6.part");
        let kept = d.join("downloads/s9/m4/c7");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::create_dir_all(&kept).unwrap();
        let stream = d.join("downloads/s9/m4/c8.part");
        std::fs::create_dir_all(&stream).unwrap();
        std::fs::write(stream.join("stream"), "").unwrap();
        remove_half_downloads(&d.join("downloads"));
        assert!(!left.exists() && kept.exists());
        assert!(stream.exists(), "a stream the system is still saving keeps its folder");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn intercepted_pages_fetch_and_download_through_the_extension() {
        let r = rig("intercept");
        let url = format!("{}/index.json", r.base);
        let got = r.ask(AppCmd::FetchRepoIndex { repo_url: url });
        let [Msg::Repo(_, Ok(list))] = got.as_slice() else { panic!("a list") };
        r.ask(AppCmd::InstallExtension { apk_url: list[0].apk.clone(), pkg_name: "test.fake".into() });
        let before = r.heads.lock().unwrap().len();
        let got = r.ask(AppCmd::FetchPageImage { source_id: 77, page_key: "k0".into(), page_index: 0, page_url: String::new(), image_url: "/scrambled.png".into() });
        assert!(matches!(got.as_slice(), [Msg::Page { w: 40, h: 60, .. }]));
        assert_eq!(r.heads.lock().unwrap().len(), before, "intercepted page skips direct HTTP fetch");
        assert!(r.host.handle(AppCmd::DownloadChapter { source_id: 77, manga_id: 4, chapter_id: 9, chapter_url: "/c/4".into(), chapter_name: "Ch4".into() }).is_none());
        let dir = loop {
            if let Some(Msg::DownloadDone { chapter_id: 9, dir, err }) = r.answers().into_iter().find(|m| matches!(m, Msg::DownloadDone { chapter_id: 9, .. })) {
                assert_eq!(err, None);
                break dir;
            }
        };
        assert_eq!(r.heads.lock().unwrap().len(), before, "intercepted download skips direct HTTP fetch");
        assert!(PathBuf::from(&dir).join("0000.png").exists());
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn stale_global_search_jobs_are_skipped_after_cancel() {
        let r = rig("cancel_search");
        let hold = Arc::new(std::sync::Barrier::new(7));
        for _ in 0..6 {
            let h = hold.clone();
            r.host.search.run(move || {
                h.wait();
            });
        }
        assert!(r.host.handle(AppCmd::FetchGlobalSearch { source_id: LOCAL_SOURCE_ID, query: "stale".into() }).is_none());
        assert!(r.host.handle(AppCmd::CancelGlobalSearch).is_none());
        assert!(r.host.handle(AppCmd::FetchGlobalSearch { source_id: LOCAL_SOURCE_ID, query: "fresh".into() }).is_none());
        hold.wait();
        let got = r.answers();
        let queries: Vec<String> = got
            .into_iter()
            .filter_map(|m| match m {
                Msg::GlobalSearch { query, .. } => Some(query),
                _ => None,
            })
            .collect();
        assert_eq!(queries, vec!["fresh".to_string()]);
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn stale_reader_page_jobs_are_skipped_after_cancel() {
        let r = rig("cancel_pages");
        let hold = Arc::new(std::sync::Barrier::new(5));
        for _ in 0..4 {
            let h = hold.clone();
            r.host.images.run(move || {
                h.wait();
            });
        }
        assert!(r.host.handle(AppCmd::FetchPageImage { source_id: 77, page_key: "stale".into(), page_index: 0, page_url: String::new(), image_url: "/p0.png".into() }).is_none());
        assert!(r.host.handle(AppCmd::CancelReaderPages).is_none());
        assert!(r.host.handle(AppCmd::FetchPageImage { source_id: 77, page_key: "fresh".into(), page_index: 1, page_url: String::new(), image_url: "/p0.png".into() }).is_none());
        hold.wait();
        let got = r.answers();
        let keys: Vec<String> = got
            .into_iter()
            .filter_map(|m| match m {
                Msg::Page { key, .. } | Msg::PageFailed { key, .. } => Some(key),
                _ => None,
            })
            .collect();
        assert_eq!(keys, vec!["fresh".to_string()]);
        let _ = std::fs::remove_dir_all(&r.d);
    }

    #[test]
    fn android_apk_repo_is_marked_incompatible_and_keeps_meta() {
        let d = dir("apk_incompat");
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
        let paths = Paths { data: d.join("d"), caches: d.join("c"), documents: d.join("f") };
        #[cfg(target_os = "macos")]
        let js_runner: Arc<dyn holo_ext_wasm::vm::JsModuleRunner> = Arc::new(crate::js::Jsc);
        #[cfg(not(target_os = "macos"))]
        let js_runner: Arc<dyn holo_ext_wasm::vm::JsModuleRunner> = Arc::new(holo_ext_wasm::js::quickjs::QuickJsEngine);
        let engine = Engine::new(paths.data.join("extensions"), Arc::new(Site { pictures: base.clone(), covers: base.clone(), anime: false }), Options::default())
            .with_js_module(js_runner);
        let (tx, woke) = channel();
        let host = Host::with_engine(&paths, Arc::new(move || { let _ = tx.send(()); }), engine);
        let url = format!("{base}/index.min.json");
        assert!(host.handle(AppCmd::FetchRepoIndex { repo_url: url.clone() }).is_none());
        woke.recv_timeout(Duration::from_secs(5)).expect("repo answer");
        std::thread::sleep(Duration::from_millis(50));
        let got = host.poll();
        assert!(got.iter().any(|m| matches!(m, Msg::Repo(u, Err(e)) if u == &url && e == manga_core::ui::REPO_INCOMPATIBLE_MARKER)));
        assert!(got.iter().any(|m| matches!(m, Msg::RepoMeta(u, s) if u == &url && s.contains("Keiyoushi APK"))));
        let _ = std::fs::remove_dir_all(&d);
    }
}


/// A picture request through the extensions' own client, following redirects here (each hop is sent, and given its cookies, on its own).
pub fn fetch_through(net: &dyn holo_ext_wasm::net::Net, req: &Request) -> Result<Vec<u8>, String> {
    let host = holo_ext_wasm::jar::host_of(&req.url).unwrap_or_else(|| "the site".into());
    let mut url = req.url.clone();
    for _ in 0..6 {
        let r = holo_ext_wasm::net::Request { method: "GET".into(), url: url.clone(), headers: req.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("accept-encoding") && !k.eq_ignore_ascii_case("host")).cloned().collect(), body: Vec::new() };
        let response = net.send(&r)?;
        if matches!(response.status, 301 | 302 | 303 | 307 | 308)
            && let Some((_, loc)) = response.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location"))
        {
            url = resolve_location(&url, loc);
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

pub(crate) fn resolve_location(base: &str, loc: &str) -> String {
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return loc.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    let auth = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if let Some(p) = loc.strip_prefix("//") {
        return format!("{scheme}://{p}");
    }
    if loc.starts_with('/') {
        return format!("{scheme}://{auth}{loc}");
    }
    let dir = rest[auth.len()..].split(['?', '#']).next().unwrap_or("");
    let dir = dir.rsplit_once('/').map_or("", |(d, _)| d);
    let mut parts: Vec<&str> = dir.split('/').filter(|x| !x.is_empty()).collect();
    let (path, tail) = loc.split_once(['?', '#']).map_or((loc, ""), |(p, _)| (p, &loc[p.len()..]));
    let mut file = "";
    for seg in path.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            x => {
                file = x;
                parts.push(x);
            }
        }
    }
    let _ = file;
    format!("{scheme}://{auth}/{}{tail}", parts.join("/"))
}

#[cfg(test)]
mod fetch_through_tests {
    use super::*;
    use holo_ext_wasm::net::{Net, Request as NetRequest, Response};
    use std::sync::Mutex;

    struct Hops(Mutex<Vec<String>>);
    impl Net for Hops {
        fn send(&self, r: &NetRequest) -> Result<Response, String> {
            self.0.lock().unwrap().push(r.url.clone());
            Ok(match r.url.as_str() {
                "https://a.example/x/p.jpg" => Response { status: 302, headers: vec![("Location".into(), "../y/q.jpg".into())], ..Default::default() },
                "https://a.example/y/q.jpg" => Response { status: 302, headers: vec![("location".into(), "https://cdn.example/z.jpg".into())], ..Default::default() },
                "https://cdn.example/z.jpg" => Response { status: 200, body: b"pic".to_vec(), ..Default::default() },
                _ => Response { status: 404, ..Default::default() },
            })
        }
    }

    #[test]
    fn a_picture_follows_redirects_hop_by_hop_through_the_extensions_client() {
        let net = Hops(Mutex::default());
        let req = Request { url: "https://a.example/x/p.jpg".into(), headers: vec![("Referer".into(), "https://a.example/".into())], ..Default::default() };
        assert_eq!(fetch_through(&net, &req).unwrap(), b"pic");
        assert_eq!(net.0.lock().unwrap().len(), 3, "each hop is its own request (and so gets its own cookies)");
        let missing = Request { url: "https://a.example/none".into(), ..Default::default() };
        assert_eq!(fetch_through(&net, &missing).unwrap_err(), "HTTP 404 from a.example");
        assert_eq!(resolve_location("https://a.example/x/y?q=1", "z.jpg"), "https://a.example/x/z.jpg");
        assert_eq!(resolve_location("https://a.example/x/y", "/r"), "https://a.example/r");
        assert_eq!(resolve_location("https://a.example/x/y", "//c.example/r"), "https://c.example/r");
    }
}
