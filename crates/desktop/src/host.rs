//! Answers the app's requests for extensions, titles, chapters, pages and covers through
//! the extension engine (`manga-ext-host`), on worker threads; answers come back as [Msg]s.

use crate::convert;
use crate::memos::Memos;
use crate::source_list::{Loaded, SourceList};
use crate::torrentio::{self, Torrentio};
use manga_core::addons::{Addon, TORRENTIO_TOKEN, is_torrentio_source};
use manga_core::model::{ChapterItem, MangaItem, PageInfo, RepoExtension, SourceInfo};
use manga_core::ui::{AppCmd, BrowseFeed};
use manga_ext_host::extensions::{Extensions, Feed};
use manga_ext_host::helper::{Handlers, Launch};
use manga_ext_host::repo;
use manga_ext_host::store::Store;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

/// An answer for the window to hand to the app.
pub enum Msg {
    /// A report from the list-site worker (tracking).
    Tracking(holo_track::Event),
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
    /// The add-on's numbers for the version that loads (the loading line).
    /// The add-on's `GET /stats` answer as text; the hosts give it to `on_torrent_stats_json`.
    /// The add-on's stats answer for the version `hash` (asked for), whole.
    TorrentStats { hash: String, json: String },
    /// A video's address ready to play, and the hold that keeps its relay up.
    PlayAt { url: String, title: String, resume_ms: i64, hold: Option<Hold>, audio: Vec<(String, String)> },
    PlayFailed(String),
    /// News from the video playing in the window.
    #[cfg(video)]
    Video(holo_rtx_player::engine::Note),
    /// A subtitle file's text, or why it didn't load.
    Subtitle { url: String, text: String, err: String },
    /// A backup file the person chose: to write (`create`) or to restore.
    BackupPicked { path: String, create: bool, private: bool },
    FolderPicked(String),
    /// Where automatic backups go.
    BackupFolderPicked(String),
    /// The chapter's folder, or an empty one and why it failed.
    DownloadDone { chapter_id: i64, dir: String, err: Option<String> },
    Page { key: String, index: i32, w: u32, h: u32, rgba: Vec<u8> },
    PageFailed { key: String, index: i32, err: String },
    /// A cover's pixels; 0 x 0 when it couldn't be had.
    Cover { key: String, w: u32, h: u32, rgba: Vec<u8> },
    Repo(String, Result<Vec<RepoExtension>, String>),
    /// A list's repo.json: (list address, its text).
    RepoMeta(String, String),
    Installed { pkg: String, ok: bool, msg: String },
    Removed { pkg: String, ok: bool, msg: String },
    /// The extension versions really loaded: {package: version code}.
    Versions(std::collections::HashMap<String, i64>),
    /// The same extensions' own version names: {package: name}.
    VersionNames(std::collections::HashMap<String, String>),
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

/// The extension helper (Java): off until something needs it, stopped again when idle.
enum Engine {
    Off,
    Starting,
    On(Arc<Extensions>),
    /// Why it didn't start, and when: the next request tries again after [RETRY_AFTER].
    Failed(String, Instant),
}

/// How long a helper that failed to start is left before the next request tries again.
const RETRY_AFTER: Duration = Duration::from_secs(15);

/// The helper, held while a request uses it; it isn't stopped while any are held.
pub struct InUse<'a> {
    ext: Arc<Extensions>,
    shared: &'a Shared,
}

impl std::ops::Deref for InUse<'_> {
    type Target = Extensions;
    fn deref(&self) -> &Extensions {
        &self.ext
    }
}

impl Drop for InUse<'_> {
    fn drop(&mut self) {
        *self.shared.last_used.lock().unwrap() = Instant::now();
        self.shared.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Keeps the extension helper running while held (a video playing through its relay).
pub struct Hold(Arc<Shared>);

impl Drop for Hold {
    fn drop(&mut self) {
        *self.0.last_used.lock().unwrap() = Instant::now();
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Shared {
    engine: Mutex<Engine>,
    changed: Condvar,
    launch: Launch,
    handlers: Handlers,
    /// Requests using the helper right now, and when the last one finished.
    busy: AtomicUsize,
    last_used: Mutex<Instant>,
    idle_limit: Mutex<Duration>,
    /// Wakes the idle watcher when the limit changes.
    idle_changed: Condvar,
    list: SourceList,
    /// Downloads asked to stop.
    cancelled: Mutex<std::collections::HashSet<i64>>,
    memos: Mutex<Memos>,
    /// Installed extensions' version numbers, for the repo list.
    installed: Mutex<HashMap<String, i64>>,
    sources: Mutex<Vec<SourceInfo>>,
    send: Sender,
    data: PathBuf,
    files: AtomicU64,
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
}

pub struct Host {
    shared: Arc<Shared>,
    lists: Pool,
    images: Pool,
    /// Two chapters at a time, so a big queue doesn't crowd out browsing.
    downloads: Pool,
    /// The add-on's quick calls (numbers, close), apart from the busy lists.
    tio_calls: Pool,
    /// The player's close has a place of its own, so a stats call that hangs never holds it back.
    tio_close: Pool,
}

/// The extension helper stops after this long unused, giving its memory back.
pub const IDLE_LIMIT: Duration = Duration::from_secs(5 * 60);

/// A short, steady name for a cover's address (FNV-1a).
fn file_name(url: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// Covers are kept as squares this many pixels a side: desktop cards are bigger than the
/// phone's, so they get more than its 192.
pub const COVER_PX: u32 = 320;

/// Keeps a square RGBA picture as a small JPEG (covers are opaque).
fn save_jpeg(file: &Path, rgba: &[u8], size: u32) {
    let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut out = Vec::new();
    let r = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode(&rgb, size, size, image::ExtendedColorType::Rgb8);
    if let Err(e) = r.map_err(|e| e.to_string()).and_then(|_| std::fs::write(file, &out).map_err(|e| e.to_string())) {
        log::debug!("couldn't keep cover {}: {e}", file.display());
    }
}

fn decode(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("Couldn't read the picture: {e}"))?.to_rgba8();
    Ok((img.width(), img.height(), img.into_raw()))
}

fn some_err<T>(r: &Result<T, String>) -> Option<String> {
    r.as_ref().err().cloned()
}

impl Shared {
    /// The extension helper, started first if it's off. Callers wait while it starts.
    fn ext(&self) -> Result<InUse<'_>, String> {
        let mut engine = self.engine.lock().unwrap();
        loop {
            match &*engine {
                // It crashed or was killed: start a fresh one.
                Engine::On(e) if !e.alive() => {
                    log::warn!("the extension helper stopped; starting it again");
                    *engine = Engine::Off;
                }
                Engine::On(e) => {
                    self.busy.fetch_add(1, Ordering::SeqCst);
                    return Ok(InUse { ext: e.clone(), shared: self });
                }
                Engine::Failed(_, at) if at.elapsed() >= RETRY_AFTER => *engine = Engine::Off,
                Engine::Failed(e, _) => return Err(e.clone()),
                Engine::Starting => engine = self.changed.wait(engine).unwrap(),
                Engine::Off => {
                    *engine = Engine::Starting;
                    drop(engine);
                    let started = self.start_engine();
                    engine = self.engine.lock().unwrap();
                    *engine = match started {
                        Ok(e) => Engine::On(e),
                        Err(e) => {
                            log::error!("extensions couldn't start: {e}");
                            Engine::Failed(e, Instant::now())
                        }
                    };
                    self.changed.notify_all();
                }
            }
        }
    }

    /// The Torrentio add-on, started first if it isn't running (and only if it is downloaded).
    /// Callers wait while it starts. A copy that ended is started again.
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
        // What the app shows for its settings is what the add-on works with, from the start.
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
    fn tio_feed(&self, source: i64, feed: Feed, page: i32) -> Result<(Vec<MangaItem>, bool), String> {
        let (kind, query) = match feed {
            Feed::Popular => ("popular", ""),
            Feed::Latest => ("latest", ""),
            Feed::Search(q) => ("search", q),
        };
        let answer = self.tio()?.feed(source, kind, page.max(1) as u32, query)?;
        let items = answer["items"].as_array().cloned().unwrap_or_default();
        let items = items.into_iter().filter_map(|v| serde_json::from_value::<MangaItem>(v).ok()).collect();
        Ok((items, answer["more"].as_bool().unwrap_or(false)))
    }

    /// Starts Java and loads every installed extension into it.
    fn start_engine(&self) -> Result<Arc<Extensions>, String> {
        log::info!("starting the extension helper");
        let ext = Extensions::start(&self.launch, self.handlers.clone(), Store::new(self.data.join("extensions")))?;
        let loaded: Vec<Loaded> = ext
            .load_installed()
            .into_iter()
            .filter_map(|(info, r)| match r {
                Ok(sources) => Some(Loaded { pkg: info.pkg, code: info.code, nsfw: info.nsfw, sources }),
                Err(e) => {
                    log::warn!("{} didn't load: {e}", info.pkg);
                    None
                }
            })
            .collect();
        self.keep_and_use(loaded, false);
        Ok(Arc::new(ext))
    }

    /// Keeps and uses what the helper read, completed from the kept record for any installed
    /// extension it did not give. An empty answer while files are installed is not "nothing
    /// installed": it changes nothing and is never written over the record.
    fn keep_and_use(&self, loaded: Vec<Loaded>, always: bool) {
        match self.list.settled(loaded, &self.on_disk()) {
            Some(all) => {
                self.list.save(&all);
                self.use_list(&all, always);
            }
            None => log::warn!("the helper gave no sources though extensions are installed: keeping the record as it is"),
        }
    }

    /// Takes on a fresh source list; tells the app when it differs (or always, if asked).
    fn use_list(&self, loaded: &[Loaded], always: bool) {
        let list: Vec<SourceInfo> = loaded.iter().flat_map(|l| l.sources.iter().map(|s| convert::source_info(s, &l.pkg, l.nsfw))).collect();
        *self.installed.lock().unwrap() = loaded.iter().map(|l| (l.pkg.clone(), l.code)).collect();
        let changed = {
            let mut now = self.sources.lock().unwrap();
            let same = |a: &Vec<SourceInfo>| serde_json::to_string(a).ok();
            let changed = same(&now) != same(&list);
            *now = list.clone();
            changed
        };
        if changed || always {
            // Real files decide what is installed, not what happened to load.
            let files = Store::new(self.data.join("extensions")).installed();
            let versions = files.iter().map(|(i, _)| (i.pkg.clone(), i.code)).collect();
            let names = files.iter().map(|(i, _)| (i.pkg.clone(), i.version.clone())).collect();
            self.send(Msg::Sources(list));
            self.send(Msg::Versions(versions));
            self.send(Msg::VersionNames(names));
        }
    }

    /// Stops the helper if nothing has used it for the idle limit; true if it stopped.
    fn stop_if_idle(&self) -> bool {
        let mut engine = self.engine.lock().unwrap();
        let idle = self.last_used.lock().unwrap().elapsed() >= *self.idle_limit.lock().unwrap();
        if matches!(*engine, Engine::On(_)) && idle && self.busy.load(Ordering::SeqCst) == 0 {
            log::info!("the extension helper was idle, stopping it");
            *engine = Engine::Off;
            return true;
        }
        false
    }

    fn send(&self, m: Msg) {
        (self.send)(m)
    }

    /// A file to download into, removed by the caller.
    fn scratch(&self) -> PathBuf {
        let dir = self.data.join("scratch");
        let _ = std::fs::create_dir_all(&dir);
        dir.join(format!("f{}", self.files.fetch_add(1, Ordering::Relaxed)))
    }

    /// The installed sources: from the kept list while it still matches what's installed,
    /// so opening the app doesn't need Java; otherwise from the helper.
    fn reload(&self) {
        let installed: Vec<(String, i64)> = Store::new(self.data.join("extensions")).installed().into_iter().map(|(i, _)| (i.pkg, i.code)).collect();
        if let Some(kept) = self.list.matching(&installed) {
            return self.use_list(&kept, true);
        }
        let was_on = matches!(*self.engine.lock().unwrap(), Engine::On(_));
        match self.ext() {
            // Just started: it loaded everything and sent the list.
            Ok(_) if !was_on => {}
            Ok(ext) => {
                let loaded: Vec<Loaded> = ext
                    .load_installed()
                    .into_iter()
                    .filter_map(|(info, r)| r.ok().map(|sources| Loaded { pkg: info.pkg, code: info.code, nsfw: info.nsfw, sources }))
                    .collect();
                self.keep_and_use(loaded, true);
            }
            Err(e) => {
                self.send(Msg::Toast(format!("Extensions couldn't start: {e}")));
                self.send(Msg::Sources(Vec::new()));
            }
        }
    }

    /// What is really installed, from the files on disk: (package, version code).
    fn on_disk(&self) -> Vec<(String, i64)> {
        Store::new(self.data.join("extensions")).installed().into_iter().map(|(i, _)| (i.pkg, i.code)).collect()
    }

    /// The list of everything installed now, decided by the files on disk. Kept entries are
    /// reused for every extension whose file and version are unchanged; `fresh` is the one just
    /// installed; anything else is read through the helper (started if need be).
    fn loaded_now(&self, fresh: Option<Loaded>) -> Vec<Loaded> {
        let (mut got, mut missing) = self.list.reusable(&self.on_disk());
        if let Some(f) = fresh {
            got.retain(|l| l.pkg != f.pkg);
            missing.retain(|p| *p != f.pkg);
            got.push(f);
        }
        if !missing.is_empty() {
            if let Ok(ext) = self.ext() {
                for (info, r) in ext.load_installed() {
                    if let (true, Ok(sources)) = (missing.contains(&info.pkg), r) {
                        got.retain(|l| l.pkg != info.pkg);
                        got.push(Loaded { pkg: info.pkg, code: info.code, nsfw: info.nsfw, sources });
                    }
                }
            }
        }
        got
    }

    /// Stops the helper so the next use starts a fresh one that reads what is installed now:
    /// an updated extension runs its new code, a removed one is not there at all.
    fn stop_engine(&self) {
        let mut engine = self.engine.lock().unwrap();
        if matches!(*engine, Engine::On(_)) {
            log::info!("restarting the extension helper so it reads what is installed now");
            *engine = Engine::Off;
        }
        self.changed.notify_all();
    }

    fn install(&self, apk_url: &str, pkg: &str) {
        // The new file goes in first; a failed or damaged download leaves the old one working.
        let store = Store::new(self.data.join("extensions"));
        let was_installed = self.installed.lock().unwrap().contains_key(pkg);
        let put = store.install_from(apk_url, pkg);
        if put.is_ok() && was_installed {
            // The running helper may still hold the old code: a fresh one reads the new file.
            self.stop_engine();
        }
        let done = put.and_then(|info| {
            let ext = self.ext()?;
            let apk = ext.store().installed().into_iter().find(|(i, _)| i.pkg == info.pkg).map(|(_, p)| p).ok_or("the installed copy went missing")?;
            let sources = ext.load(&info, &apk)?;
            Ok((info, sources))
        });
        match done {
            Ok((info, sources)) => {
                // The kept list gains this one; the others stay as the files on disk say.
                let kept = self.loaded_now(Some(Loaded { pkg: info.pkg.clone(), code: info.code, nsfw: info.nsfw, sources }));
                self.list.save(&kept);
                self.send(Msg::Installed { pkg: pkg.to_string(), ok: true, msg: info.code.to_string() });
                self.use_list(&kept, true);
            }
            Err(e) => self.send(Msg::Installed { pkg: pkg.to_string(), ok: false, msg: e }),
        }
    }

    /// Takes an extension off the computer: its file and converted code, and its sources from the list.
    fn remove(&self, pkg: &str) {
        let store = Store::new(self.data.join("extensions"));
        // The helper holds the files open (Windows will not delete them then) and still has the
        // code loaded: stop it first, so the files can go and a removed extension cannot be
        // opened by a title saved from it. The next use starts one without it.
        self.stop_engine();
        match store.remove(pkg) {
            Ok(()) => {
                let kept = self.loaded_now(None);
                self.list.save(&kept);
                self.send(Msg::Removed { pkg: pkg.to_string(), ok: true, msg: String::new() });
                self.use_list(&kept, true);
            }
            Err(e) => self.send(Msg::Removed { pkg: pkg.to_string(), ok: false, msg: e }),
        }
    }

    fn repo(&self, url: &str) {
        let list = repo::fetch(url).map(|entries| {
            let installed = self.installed.lock().unwrap().clone();
            entries.iter().map(|e| convert::repo_extension(e, &installed)).collect()
        });
        self.send(Msg::Repo(url.to_string(), list));
        // Its details, kept for backups that Mihon and Aniyomi can restore.
        if let Ok(text) = repo::fetch_meta(&manga_core::ui::repo_meta_url(url)) {
            self.send(Msg::RepoMeta(url.to_string(), text));
        }
    }

    /// A feed page: its titles (notes kept) and whether there are more.
    fn feed(&self, source: i64, feed: Feed, page: i32, filters: &str) -> Result<(Vec<MangaItem>, bool), String> {
        if is_torrentio_source(source) {
            return self.tio_feed(source, feed, page);
        }
        let answer = self.ext()?.feed(source, feed, page.max(1) as u32, filters)?;
        let items = answer["items"].as_array().cloned().unwrap_or_default();
        self.memos.lock().unwrap().remember(source, &items);
        let kind = self.kind_of(source);
        Ok((items.iter().map(|v| convert::manga_item(source, kind, v)).collect(), answer["more"].as_bool().unwrap_or(false)))
    }

    fn details(&self, source: i64, url: &str, title: &str) -> Result<MangaItem, String> {
        if is_torrentio_source(source) {
            let v = self.tio()?.details(source, url)?;
            return serde_json::from_value(v).map_err(|e| format!("The add-on's answer couldn't be read: {e}"));
        }
        let mut about = self.memos.lock().unwrap().about(source, url);
        if !title.is_empty() {
            about["title"] = json!(title);
        }
        let mut answer = self.ext()?.details(source, &about)?;
        answer["url"] = json!(url);
        self.memos.lock().unwrap().remember(source, std::slice::from_ref(&answer));
        Ok(convert::manga_item(source, self.kind_of(source), &answer))
    }

    fn chapters(&self, source: i64, url: &str, title: &str) -> Result<Vec<ChapterItem>, String> {
        if is_torrentio_source(source) {
            let v = self.tio()?.episodes(source, url)?;
            return serde_json::from_value(v).map_err(|e| format!("The add-on's answer couldn't be read: {e}"));
        }
        let mut about = self.memos.lock().unwrap().about(source, url);
        if !title.is_empty() {
            about["title"] = json!(title);
        }
        let answer = self.ext()?.chapters(source, &about)?;
        let list = answer.as_array().cloned().unwrap_or_default();
        let mut memos = self.memos.lock().unwrap();
        memos.remember(source, &list);
        memos.save();
        Ok(list.iter().map(convert::chapter_item).collect())
    }

    fn page_list(&self, source: i64, url: &str) -> Result<Vec<PageInfo>, String> {
        let about = self.memos.lock().unwrap().about(source, url);
        let answer = self.ext()?.pages(source, &about)?;
        Ok(answer.as_array().map(|l| l.iter().map(convert::page_info).collect()).unwrap_or_default())
    }

    /// Downloads a picture through the source (its headers, cookies and unscrambling).
    fn picture(&self, source: i64, page: &Value, out: &Path) -> Result<Vec<u8>, String> {
        self.ext()?.image(source, page, out).and_then(|_| std::fs::read(out).map_err(|e| e.to_string()))
    }

    fn page(&self, source: i64, key: String, index: i32, page_url: &str, image_url: &str) {
        let out = self.scratch();
        let got = self.picture(source, &json!({"index": index, "url": page_url, "image_url": image_url}), &out);
        let _ = std::fs::remove_file(&out);
        match got.and_then(|b| decode(&b)) {
            Ok((w, h, rgba)) => self.send(Msg::Page { key, index, w, h, rgba }),
            Err(err) => self.send(Msg::PageFailed { key, index, err }),
        }
    }

    fn send_settings(&self, source: i64) {
        if is_torrentio_source(source) {
            // It has no source settings of its own to show here.
            return self.send(Msg::Settings { source, json: "[]".into(), err: String::new() });
        }
        let (json, err) = match self.ext().and_then(|e| e.settings(source)) {
            Ok(v) => (v.to_string(), String::new()),
            Err(e) => ("[]".to_string(), e),
        };
        self.send(Msg::Settings { source, json, err });
    }

    /// 1 if the source is an anime one, else 0.
    fn kind_of(&self, source: i64) -> i32 {
        self.sources.lock().unwrap().iter().find(|s| s.id == source).map(|s| s.kind).unwrap_or(0)
    }

    fn downloads(&self) -> PathBuf {
        self.data.join("downloads")
    }

    /// Saves every page of a chapter, through the source, into
    /// `downloads/s<source>/m<manga>/c<chapter>` (the phone's layout).
    fn download(&self, source: i64, manga: i64, chapter: i64, url: &str) -> Result<PathBuf, String> {
        let parent = self.downloads().join(format!("s{source}")).join(format!("m{manga}"));
        let done = parent.join(format!("c{chapter}"));
        let part = parent.join(format!("c{chapter}.part"));
        let _ = std::fs::remove_dir_all(&part);
        std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
        let r = (|| {
            let pages = self.page_list(source, url)?;
            if pages.is_empty() {
                return Err("No pages returned".to_string());
            }
            let total = pages.len() as i32;
            self.send(Msg::DownloadProgress { chapter_id: chapter, done: 0, total });
            for (i, p) in pages.iter().enumerate() {
                if self.cancelled.lock().unwrap().contains(&chapter) {
                    return Err("Cancelled".to_string());
                }
                let tmp = self.scratch();
                let got = self.picture(source, &json!({"index": p.index, "url": p.url, "image_url": p.image_url}), &tmp);
                let _ = std::fs::remove_file(&tmp);
                let bytes = got.map_err(|e| format!("page {}: {e}", i + 1))?;
                let ext = match image::guess_format(&bytes) {
                    Ok(image::ImageFormat::Png) => "png",
                    Ok(image::ImageFormat::WebP) => "webp",
                    Ok(image::ImageFormat::Gif) => "gif",
                    Ok(image::ImageFormat::Jpeg) => "jpg",
                    _ => return Err(format!("page {} isn't a picture this app reads", i + 1)),
                };
                std::fs::write(part.join(format!("{i:04}.{ext}")), &bytes).map_err(|e| e.to_string())?;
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

    /// A downloaded or local page, read from disk.
    fn local_page(&self, key: String, index: i32, uri: &str) {
        match manga_core::local::decode_local_image(uri, 4096) {
            Ok((w, h, rgba)) => self.send(Msg::Page { key, index, w, h, rgba }),
            Err(err) => self.send(Msg::PageFailed { key, index, err }),
        }
    }

    fn cover(&self, source: i64, key: String, url: &str) {
        let dir = self.data.join("covers");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join(file_name(url));
        let cached = std::fs::read(&file);
        let fresh = cached.is_err();
        let bytes = cached.or_else(|_| {
            let tmp = self.scratch();
            // The add-on's pictures and a list site's search results are plain addresses: no extension
            // (and no Java) for them.
            let got = if is_torrentio_source(source) || source == manga_core::model::TRACKER_COVERS_SOURCE_ID {
                plain_get(url)
            } else {
                self.ext()
                    .and_then(|ext| ext.cover(source, url, &tmp))
                    .and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()))
                    // A source that isn't installed: ask the site directly.
                    .or_else(|_| plain_get(url))
            };
            let _ = std::fs::remove_file(&tmp);
            got
        });
        match bytes.and_then(|b| decode(&b)) {
            Ok((w, h, rgba)) => {
                // Shrunk here, so only the card-size square travels and stays on disk.
                if (w, h) != (COVER_PX, COVER_PX) || fresh {
                    let sq = manga_draw::shape::fit_cover_square(&rgba, w, h, COVER_PX);
                    save_jpeg(&file, &sq, COVER_PX);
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
}

fn plain_get(url: &str) -> Result<Vec<u8>, String> {
    if !url.starts_with("http") {
        return Err("no address".into());
    }
    let mut resp = ureq::get(url).call().map_err(|e| e.to_string())?;
    resp.body_mut().with_config().limit(32 << 20).read_to_vec().map_err(|e| e.to_string())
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

impl Host {
    /// Ready to take requests. The extension helper starts when one first needs it and
    /// stops after [IDLE_LIMIT] without use.
    pub fn start(launch: Launch, handlers: Handlers, data: &Path, send: Sender) -> Host {
        let _ = std::fs::create_dir_all(data);
        let _ = std::fs::remove_dir_all(data.join("scratch"));
        remove_half_downloads(&data.join("downloads"));
        let shared = Arc::new(Shared {
            engine: Mutex::new(Engine::Off),
            changed: Condvar::new(),
            launch,
            handlers,
            busy: AtomicUsize::new(0),
            last_used: Mutex::new(Instant::now()),
            idle_limit: Mutex::new(IDLE_LIMIT),
            idle_changed: Condvar::new(),
            list: SourceList::new(&data.join("sources.json")),
            cancelled: Mutex::default(),
            memos: Mutex::new(Memos::open(&data.join("memos.json"))),
            installed: Mutex::new(HashMap::new()),
            sources: Mutex::new(Vec::new()),
            send,
            data: data.to_path_buf(),
            files: AtomicU64::new(0),
            torrentio: Mutex::new(None),
            tio_pin: Mutex::new(torrentio::pinned()),
            tio_getting: std::sync::atomic::AtomicBool::new(false),
            tio_base: Mutex::new(torrentio::base_override()),
            tio_stop: crate::addons::Stop::default(),
            tio_settings: Mutex::new(None),
            app_update_stop: crate::addons::Stop::default(),
        });
        let watch = Arc::downgrade(&shared);
        let _ = std::thread::Builder::new().name("ext-idle".into()).spawn(move || {
            while let Some(s) = watch.upgrade() {
                s.stop_if_idle();
                let limit = s.idle_limit.lock().unwrap();
                let every = (*limit / 4).clamp(Duration::from_millis(50), Duration::from_secs(15));
                let _ = s.idle_changed.wait_timeout(limit, every);
            }
        });
        Host { shared, lists: Pool::new(4, "lists"), images: Pool::new(6, "images"), downloads: Pool::new(2, "downloads"), tio_calls: Pool::new(1, "tio-calls"), tio_close: Pool::new(1, "tio-close") }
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
            // The old way: the pinned file of the old release (or a test's folder). TEMPORARY, see torrentio.rs.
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
            // The tester's address or folder replaces the source: the list and the file are both read from there.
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

    /// Reads the source's list (once per run, the page asks) and says whether it names a later add-on.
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

    /// Replaces the add-on's program with the source's later one. The running add-on is stopped first (a
    /// program in use cannot be replaced on Windows); its data and settings are not touched, and the
    /// old program stays until the new one has arrived whole with the list's size and sum.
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
                // The add-on is a separate program here: the next start runs the new one.
                Ok(()) => AddonNews::Updated(String::new()),
                Err(e) if e == crate::addons::CANCELLED => AddonNews::Cancelled(Addon::Torrentio),
                Err(e) => AddonNews::Failed(Addon::Torrentio, e),
            }));
            s.send(Msg::Addon(AddonNews::Disk(Addon::Torrentio, crate::addons::dir_bytes(&torrentio::dir(&s.data)))));
        });
    }

    /// Stops the add-on and takes its folder, and the videos it kept, off the disk.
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
            match s.ext().and_then(|e| e.set_setting(source, &key, value)) {
                Ok(true) => {}
                Ok(false) => s.send(Msg::Toast("The source didn't take that value".into())),
                Err(e) => s.send(Msg::Toast(format!("Couldn't change the setting: {e}"))),
            }
            s.send_settings(source);
        });
    }

    /// The gate a self-hosted server's updates go through. It asks the helper (starting it) only for
    /// a source an installed extension gives, judged from the kept list, so nothing starts the
    /// helper while no such extension is there.
    pub fn gate(&self) -> crate::tracking_gate::HelperGate {
        let s = self.shared.clone();
        self.gate_with(Arc::new(move |id| s.sources.lock().unwrap().iter().any(|x| x.id == id)))
    }

    fn gate_with(&self, has_source: crate::tracking_gate::HasSource) -> crate::tracking_gate::HelperGate {
        let s = self.shared.clone();
        let ask: crate::tracking_gate::Ask = Arc::new(move |op, body| {
            let ext = s.ext().map_err(|_| holo_track::error::EXTENSION_MISSING.to_string())?;
            let source = body["source"].as_i64().unwrap_or(0);
            match op {
                "track_request" => ext.track_request(source, body),
                _ => ext.track_setting(source, body["key"].as_str().unwrap_or("")),
            }
        });
        crate::tracking_gate::HelperGate::new(ask, has_source)
    }

    /// Keeps the helper from stopping while held; None if it isn't running.
    #[cfg(test)]
    pub fn hold(&self) -> Option<Hold> {
        let engine = self.shared.engine.lock().unwrap();
        matches!(*engine, Engine::On(_)).then(|| {
            self.shared.busy.fetch_add(1, Ordering::SeqCst);
            Hold(self.shared.clone())
        })
    }

    #[cfg(test)]
    pub fn helper_pid(&self) -> Option<u32> {
        match &*self.shared.engine.lock().unwrap() {
            Engine::On(e) => Some(e.helper_pid()),
            _ => None,
        }
    }

    /// Test aid: check the add-on against this file, and fetch it from here.
    #[cfg(test)]
    pub fn use_torrentio(&self, pin: torrentio::Pin, base: &str) {
        *self.shared.tio_pin.lock().unwrap() = pin;
        *self.shared.tio_base.lock().unwrap() = Some(base.to_string());
    }

    /// Whether the extension helper is running now.
    #[cfg(test)]
    pub fn engine_running(&self) -> bool {
        matches!(*self.shared.engine.lock().unwrap(), Engine::On(_) | Engine::Starting)
    }

    pub fn set_idle_limit(&self, limit: Duration) {
        *self.shared.idle_limit.lock().unwrap() = limit;
        self.shared.idle_changed.notify_all();
    }

    /// Takes on a request about the local folder source (`root`), read here as the phone app
    /// reads it; gives back every other request.
    pub fn handle_local(&self, cmd: AppCmd, root: &str) -> Option<AppCmd> {
        use manga_core::{local, model::LOCAL_SOURCE_ID};
        let s = self.shared.clone();
        match cmd {
            AppCmd::FetchSourceFeed { source_id: LOCAL_SOURCE_ID, query, page, .. } => {
                let (root, q) = (PathBuf::from(root), query.trim().to_lowercase());
                self.lists.run(move || {
                    let mut items = local::scan_local_manga(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    s.send(Msg::Feed { source_id: LOCAL_SOURCE_ID, page, items, more: false, err: None });
                })
            }
            // The search across all sources, and the migrate match: the folder's names, with no extension.
            AppCmd::FetchGlobalSearch { source_id: LOCAL_SOURCE_ID, query } | AppCmd::FetchMigrateMatch { source_id: LOCAL_SOURCE_ID, query } => {
                let (root, q) = (PathBuf::from(root), query.trim().to_lowercase());
                self.lists.run(move || {
                    let mut items = local::scan_local_manga(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    s.send(Msg::GlobalSearch { source_id: LOCAL_SOURCE_ID, query, items, err: None });
                })
            }
            // The folder's name is all there is to know; the phone asks nothing more either.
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
            AppCmd::ReloadExtensions => self.lists.run(move || s.reload()),
            AppCmd::FetchRepoIndex { repo_url } => self.lists.run(move || s.repo(&repo_url)),
            AppCmd::CheckExtensions => self.lists.run(move || s.reload()),
            AppCmd::RemoveExtension { pkg_name } => self.lists.run(move || s.remove(&pkg_name)),
            AppCmd::InstallExtension { apk_url, pkg_name } => self.lists.run(move || s.install(&apk_url, &pkg_name)),
            AppCmd::FetchSourceFeed { source_id, feed, query, page, filters } => self.lists.run(move || {
                let feed = match feed {
                    BrowseFeed::Popular => Feed::Popular,
                    BrowseFeed::Latest => Feed::Latest,
                    BrowseFeed::Search => Feed::Search(&query),
                };
                let got = s.feed(source_id, feed, page, &filters);
                let err = some_err(&got);
                let (items, more) = got.unwrap_or_default();
                s.send(Msg::Feed { source_id, page, items, more, err });
            }),
            AppCmd::FetchGlobalSearch { source_id, query } | AppCmd::FetchMigrateMatch { source_id, query } => self.lists.run(move || {
                let got = s.feed(source_id, Feed::Search(&query), 1, "");
                let err = some_err(&got);
                s.send(Msg::GlobalSearch { source_id, query, items: got.map(|g| g.0).unwrap_or_default(), err });
            }),
            AppCmd::FetchSourceFilters { source_id } => self.lists.run(move || {
                let json = if is_torrentio_source(source_id) { Ok(json!([])) } else { s.ext().and_then(|e| e.filters(source_id)) };
                let json = json.map(|v| v.to_string()).unwrap_or_else(|e| {
                    log::warn!("filters for {source_id}: {e}");
                    "[]".into()
                });
                s.send(Msg::Filters { source_id, json });
            }),
            AppCmd::FetchMangaDetails { source_id, manga_url, manga_title } => self.lists.run(move || {
                let got = s.details(source_id, &manga_url, &manga_title);
                let err = some_err(&got);
                s.send(Msg::Details { item: Box::new(got.unwrap_or_default()), err });
            }),
            AppCmd::FetchChapters { source_id, manga_url, manga_title, .. } => self.lists.run(move || {
                let got = s.chapters(source_id, &manga_url, &manga_title);
                let err = some_err(&got);
                s.send(Msg::Chapters { source_id, url: manga_url, chapters: got.unwrap_or_default(), err });
            }),
            AppCmd::FetchPageList { source_id, chapter_url } => self.lists.run(move || {
                let got = if is_torrentio_source(source_id) { Err("This source has no pages.".to_string()) } else { s.page_list(source_id, &chapter_url) };
                let err = some_err(&got);
                s.send(Msg::PageList { source_id, url: chapter_url, pages: got.unwrap_or_default(), err });
            }),
            AppCmd::FetchPageImage { source_id, page_key, page_index, image_url, .. }
                if source_id == manga_core::model::LOCAL_SOURCE_ID || image_url.starts_with("file://") || image_url.starts_with("cbz://") =>
            {
                self.images.run(move || s.local_page(page_key, page_index, &image_url))
            }
            AppCmd::LoadDownloadedPages { source_id, chapter_url, downloaded_path, translated } => self.lists.run(move || {
                // The translated pages sit in a folder inside the chapter's.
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
                    let about = s.memos.lock().unwrap().about(source_id, &episode_url);
                    let root = s.downloads();
                    let saved = if is_torrentio_source(source_id) {
                        Err("Saving episodes isn't available for this source.".to_string())
                    } else {
                        s.ext().and_then(|e| e.download_episode(source_id, &about, manga_id, chapter_id, &quality, &root))
                    };
                    let (dir, err) = match saved {
                        Ok(v) => {
                            let err = v["err"].as_str().unwrap_or("").to_string();
                            (v["dir"].as_str().unwrap_or("").to_string(), (!err.is_empty()).then_some(err))
                        }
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
                // The covers come back from their sources as the library is shown again.
                if let Ok(files) = std::fs::read_dir(s.data.join("covers")) {
                    for f in files.flatten() {
                        let _ = std::fs::remove_file(f.path());
                    }
                }
            }),
            AppCmd::CancelDownload { chapter_id } => {
                s.cancelled.lock().unwrap().insert(chapter_id);
                // An episode downloads inside the helper: tell it too, if it's running.
                if matches!(*s.engine.lock().unwrap(), Engine::On(_)) {
                    self.lists.run(move || {
                        if let Ok(e) = s.ext() {
                            let _ = e.cancel_episode(chapter_id);
                        }
                    });
                }
            }
            AppCmd::DeleteDownloadedChapter { downloaded_path } => self.lists.run(move || {
                // Only ever inside the downloads folder.
                let p = PathBuf::from(&downloaded_path);
                if p.starts_with(s.downloads()) {
                    let _ = std::fs::remove_dir_all(&p);
                }
            }),
            AppCmd::ClearAllDownloads => self.lists.run(move || {
                let _ = std::fs::remove_dir_all(s.downloads());
            }),
            AppCmd::FetchPageImage { source_id, page_key, page_index, page_url, image_url } => {
                self.images.run(move || s.page(source_id, page_key, page_index, &page_url, &image_url))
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
                let videos = if is_torrentio_source(source_id) {
                    s.tio().and_then(|t| t.videos(source_id, &episode_url))
                } else {
                    let about = s.memos.lock().unwrap().about(source_id, &episode_url);
                    s.ext().and_then(|e| e.videos(source_id, &about))
                };
                let (json, err) = match videos {
                    Ok(v) => (v.to_string(), String::new()),
                    Err(e) => ("[]".to_string(), e),
                };
                s.send(Msg::Videos { json, err });
            }),
            AppCmd::GetTorrentio { source, keys } => self.get_torrentio(source, keys),
            AppCmd::CheckTorrentioUpdate { source, keys, .. } => self.check_torrentio_update(source, keys),
            AppCmd::UpdateTorrentio { source, keys } => self.update_torrentio(source, keys),
            AppCmd::CancelAddon(Addon::Torrentio) => s.tio_stop.press(),
            // Kept for its next start; sent now only if it is running (settings never start it).
            AppCmd::TorrentioSettings { store_limit_bytes, up_limit_bps, mobile_data, torrentio_base } => {
                let want = json!({"store_limit_bytes": store_limit_bytes, "up_limit_bps": up_limit_bps, "mobile_data": mobile_data, "torrentio_base": torrentio_base});
                *s.tio_settings.lock().unwrap() = Some(want.clone());
                self.lists.run(move || {
                    if let Some(t) = s.tio_running() {
                        match t.set_settings(&want) {
                            Ok(_) => {}
                            Err(e) => s.send(Msg::Toast(e)),
                        }
                    }
                });
            }
            AppCmd::DeleteAddon(Addon::Torrentio) => self.delete_torrentio(),
            AppCmd::OpenSourceSettings { source_id } => self.lists.run(move || s.send_settings(source_id)),
            // The add-on lists every version at once: there is no server left to open.
            AppCmd::LoadHoster { token } if token.starts_with(TORRENTIO_TOKEN) => s.send(Msg::Hoster { token, json: "[]".into(), err: String::new() }),
            AppCmd::LoadHoster { token } => self.lists.run(move || {
                let (json, err) = match s.ext().and_then(|e| e.hoster(&token)) {
                    Ok(v) => (v.to_string(), String::new()),
                    Err(e) => ("[]".to_string(), e),
                };
                s.send(Msg::Hoster { token, json, err });
            }),
            AppCmd::ResolveVideo { token } => self.lists.run(move || {
                let resolved = if token.starts_with(TORRENTIO_TOKEN) { s.tio().and_then(|t| t.resolve(&token)) } else { s.ext().and_then(|e| e.resolve(&token)) };
                let (json, err) = match resolved {
                    Ok(v) => (v.to_string(), String::new()),
                    Err(e) => (String::new(), e),
                };
                s.send(Msg::Resolved { token, json, err });
            }),
            // The loading line's numbers: only asked of an add-on that is already running, on a
            // place of their own so a long resolve never holds them back.
            AppCmd::PollTorrentStats { hash } => self.tio_calls.run(move || {
                let Some(t) = s.tio_running() else { return };
                // The add-on's answer goes on whole: the core reads every field (state "error",
                // `since_last_byte_ms`, ...), so none can be lost on the way.
                if let Ok(v) = t.stats(&hash) {
                    s.send(Msg::TorrentStats { hash: hash.clone(), json: v.to_string() });
                }
            }),
            // The player closed: a running add-on pauses what it was fetching and stops sharing.
            AppCmd::CloseTorrent => self.tio_close.run(move || {
                if let Some(t) = s.tio_running() {
                    let _ = t.close();
                }
            }),
            AppCmd::PlayVideo { url, headers, resume_ms, title, audio } => self.lists.run(move || {
                // Saved files play as they are; anything online goes through the relay, which
                // adds the extension's headers and cookies for the player.
                if url.starts_with("file://") || url.starts_with('/') {
                    return s.send(Msg::PlayAt { url, title, resume_ms, hold: None, audio: Vec::new() });
                }
                // The add-on's own stream address plays as it is: it already answers a player.
                if s.tio_running().is_some_and(|t| t.owns_url(&url)) {
                    return s.send(Msg::PlayAt { url, title, resume_ms, hold: None, audio: Vec::new() });
                }
                let headers: serde_json::Map<String, Value> = headers.into_iter().map(|(k, v)| (k, json!(v))).collect();
                // The picture and the source's separate sound playlists go through the relay as one group (a failed
                // sound one is left out: the picture still plays).
                let sound_urls: Vec<String> = audio.iter().filter(|t| t.url.starts_with("http")).map(|t| t.url.clone()).collect();
                let sound_langs: Vec<String> = audio.iter().filter(|t| t.url.starts_with("http")).map(|t| t.lang.clone()).collect();
                let mut audio: Vec<(String, String)> = Vec::new();
                let relayed = s.ext().and_then(|e| e.relay_group(&json!({"url": url, "headers": headers}), &sound_urls).map(|(local, sound)| {
                    // Each sound playlist keeps the language the source gave it (when every one was prepared, in the source's order).
                    audio = if sound.len() == sound_langs.len() { sound.into_iter().zip(sound_langs).collect() } else { sound.into_iter().map(|u| (u, String::new())).collect() };
                    s.busy.fetch_add(1, Ordering::SeqCst);
                    (local, Hold(s.clone()))
                }));
                match relayed {
                    Ok((local, hold)) => s.send(Msg::PlayAt { url: local, title, resume_ms, hold: Some(hold), audio }),
                    Err(e) => s.send(Msg::PlayFailed(e)),
                }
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
    use manga_core::ui::BrowseFeed;
    use std::sync::mpsc;
    use std::time::Duration;

    fn fake(data: &Path) -> (Host, mpsc::Receiver<Msg>) {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/fake_helper.py");
        let launch = Launch { program: "python3".into(), args: vec![script.display().to_string()], ready_limit: Duration::from_secs(10) };
        let (tx, rx) = mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let host = Host::start(launch, Handlers::default(), data, Arc::new(move |m| { let _ = tx.lock().unwrap().send(m); }));
        (host, rx)
    }

    fn next(rx: &mpsc::Receiver<Msg>) -> Msg {
        rx.recv_timeout(Duration::from_secs(10)).expect("no answer in 10 s")
    }

    fn data(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("holo-host-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// The next answer that isn't a source list (the engine sends one when it starts).
    fn next_not_sources(rx: &mpsc::Receiver<Msg>) -> Msg {
        loop {
            match next(rx) {
                Msg::Sources(_) | Msg::Versions(_) | Msg::VersionNames(_) => continue,
                m => return m,
            }
        }
    }

    /// The local folder is read by the app itself, as on the phone: the extension helper
    /// knows nothing of it.
    #[test]
    fn the_local_folder_lists_its_manga_chapters_and_pages() {
        let d = data("local");
        let root = d.join("manga");
        let ch = root.join("Some Manga").join("Chapter 1");
        std::fs::create_dir_all(&ch).unwrap();
        for i in 1..=3 {
            image::RgbaImage::new(4, 6).save(ch.join(format!("0{i}.png"))).unwrap();
        }
        let (host, rx) = fake(&d);
        let local = manga_core::model::LOCAL_SOURCE_ID;
        let root_s = root.display().to_string();
        let cmd = AppCmd::FetchSourceFeed { source_id: local, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() };
        assert!(host.handle_local(cmd, &root_s).is_none());
        let Msg::Feed { source_id, items, more, err, .. } = next_not_sources(&rx) else { panic!("no list") };
        assert_eq!((source_id, items.len(), more, err), (local, 1, false, None));
        assert_eq!(items[0].title, "Some Manga");
        let cmd = AppCmd::FetchChapters { source_id: local, manga_url: items[0].url.clone(), manga_title: String::new(), background: false };
        assert!(host.handle_local(cmd, &root_s).is_none());
        let Msg::Chapters { chapters, err, .. } = next_not_sources(&rx) else { panic!("no chapters") };
        assert_eq!((chapters.len(), err), (1, None));
        let cmd = AppCmd::FetchPageList { source_id: local, chapter_url: chapters[0].url.clone() };
        assert!(host.handle_local(cmd, &root_s).is_none());
        let Msg::PageList { pages, err, .. } = next_not_sources(&rx) else { panic!("no pages") };
        assert_eq!((pages.len(), err), (3, None));
        // The search across all sources, and the migrate match, ask the folder too (the helper knows no such source).
        for migrate in [false, true] {
            let ask = |q: &str| {
                let query = q.to_string();
                if migrate { AppCmd::FetchMigrateMatch { source_id: local, query } } else { AppCmd::FetchGlobalSearch { source_id: local, query } }
            };
            assert!(host.handle_local(ask("some"), &root_s).is_none());
            let Msg::GlobalSearch { source_id, items, err, .. } = next_not_sources(&rx) else { panic!("no search answer") };
            assert_eq!((source_id, items.len(), err), (local, 1, None), "the folder is searched by its names");
            assert!(host.handle_local(ask("zzz"), &root_s).is_none());
            let Msg::GlobalSearch { items, err, .. } = next_not_sources(&rx) else { panic!("no search answer") };
            assert_eq!((items.len(), err), (0, None));
        }
        let other = AppCmd::FetchChapters { source_id: 9, manga_url: "/t/1".into(), manga_title: String::new(), background: false };
        assert!(host.handle_local(other, &root_s).is_some(), "other sources go on to the helper");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn feed(host: &Host) {
        host.handle(AppCmd::FetchSourceFeed { source_id: 9, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
    }

    /// Removing an extension stops the helper that still holds its code, so a title saved from
    /// it cannot be opened through it; the next use starts a helper without it.
    #[test]
    fn removing_an_extension_stops_the_helper_that_still_holds_its_code() {
        let dir = data("remove");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::ReloadExtensions);
        let _ = next(&rx);
        feed(&host);
        let _ = next_not_sources(&rx);
        assert!(host.engine_running(), "browsing started the helper");
        host.handle(AppCmd::RemoveExtension { pkg_name: "p.gone".into() });
        let Msg::Removed { pkg, ok, .. } = next_not_sources(&rx) else { panic!("not the answer to Remove") };
        assert_eq!((pkg.as_str(), ok), ("p.gone", true));
        assert!(!host.engine_running(), "the helper that held the old code is gone");
    }

    /// A damaged download of an update says so and changes nothing: the old file stays, the
    /// helper keeps running with the old code.
    #[test]
    fn a_damaged_update_download_leaves_the_old_copy_and_the_helper_alone() {
        use std::io::{Read, Write};
        let dir = data("damaged");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::ReloadExtensions);
        let _ = next(&rx);
        feed(&host);
        let _ = next_not_sources(&rx);
        host.shared.installed.lock().unwrap().insert("p.old".into(), 3);
        let old = dir.join("extensions").join("p.old.apk");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, b"old copy").unwrap();
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/p.apk", srv.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = srv.accept() {
                let mut buf = [0u8; 512];
                let _ = c.read(&mut buf);
                let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nJUNK");
            }
        });
        host.handle(AppCmd::InstallExtension { apk_url: url, pkg_name: "p.old".into() });
        let Msg::Installed { ok, msg, .. } = next_not_sources(&rx) else { panic!("not the answer to Install") };
        assert!(!ok, "a damaged file is not an update");
        assert!(msg.contains("not an extension"), "{msg}");
        assert_eq!(std::fs::read(&old).unwrap(), b"old copy", "the old copy is untouched");
        assert!(host.engine_running(), "the helper was not restarted for nothing");
    }

    #[test]
    fn opening_the_app_lists_sources_without_starting_java() {
        let dir = data("lazy");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::ReloadExtensions);
        let Msg::Sources(list) = next(&rx) else { panic!("not the source list") };
        assert!(list.is_empty());
        assert!(!host.engine_running(), "nothing needed the helper yet");
        feed(&host);
        let Msg::Feed { err, .. } = next_not_sources(&rx) else { panic!("not a feed") };
        assert_eq!(err, None);
        assert!(host.engine_running(), "browsing a source started it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_self_hosted_request_goes_through_the_helper_and_only_for_an_installed_source() {
        use holo_track::http::{HttpRequest, SourceGate};
        let dir = data("gate");
        let (host, _rx) = fake(&dir);
        // Made and asked about a source no extension gives: the helper never starts.
        let r = HttpRequest { method: "GET", url: "http://server.invalid/api".into(), headers: vec![], body: None, via_source: Some(5) };
        let g = host.gate();
        assert_eq!(g.send(5, &r).unwrap_err(), "extension not available");
        assert!(g.setting(5, "APIURL").is_none());
        assert!(!host.engine_running(), "nothing installed, nothing started");
        // With the source listed, the request reaches the helper and its answer comes back whole.
        let g = host.gate_with(Arc::new(|_| true));
        let reply = g.send(5, &r).unwrap();
        assert_eq!((reply.status, reply.retry_after_s, reply.body.as_str()), (200, Some(4), "echo:GET"));
        assert_eq!(g.setting(5, "APIURL").unwrap().expose(), "setting:APIURL");
        assert!(host.engine_running());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_helper_that_died_is_started_again_by_the_next_request() {
        let dir = data("died");
        let (host, rx) = fake(&dir);
        feed(&host);
        assert!(matches!(next_not_sources(&rx), Msg::Feed { err: None, .. }));
        let pid = host.helper_pid().expect("running");
        let _ = std::process::Command::new("kill").arg("-9").arg(pid.to_string()).status();
        std::thread::sleep(Duration::from_millis(300));
        feed(&host);
        assert!(matches!(next_not_sources(&rx), Msg::Feed { err: None, .. }), "a fresh helper answered");
        assert_ne!(host.helper_pid(), Some(pid));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_idle_helper_stops_and_comes_back_when_needed() {
        let dir = data("idle");
        let (host, rx) = fake(&dir);
        host.set_idle_limit(Duration::from_millis(300));
        feed(&host);
        assert!(matches!(next_not_sources(&rx), Msg::Feed { err: None, .. }));
        let give_up = std::time::Instant::now() + Duration::from_secs(5);
        while host.engine_running() {
            assert!(std::time::Instant::now() < give_up, "still running after 5 s idle");
            std::thread::sleep(Duration::from_millis(50));
        }
        feed(&host);
        assert!(matches!(next_not_sources(&rx), Msg::Feed { err: None, .. }), "started again for the next request");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_episode_downloads_through_the_helper_and_plays_from_its_folder() {
        let dir = data("episode");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::DownloadEpisode { source_id: 9, manga_id: 4, chapter_id: 6, episode_url: "/e/6".into(), episode_name: "Ep 6".into(), quality: "720".into() });
        let Msg::DownloadDone { chapter_id: 6, dir: got, err: None } = next_not_sources(&rx) else { panic!("not done") };
        assert!(got.ends_with("s9/m4/c6") && Path::new(&got).starts_with(dir.join("downloads")), "{got}");
        host.handle(AppCmd::LoadDownloadedEpisode { path: got.clone() });
        let Msg::Videos { json, err } = next_not_sources(&rx) else { panic!("not the videos") };
        assert_eq!(err, "");
        assert!(json.contains(&format!("file://{got}/video.mp4")), "{json}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn download(host: &Host, chapter_id: i64, url: &str) {
        host.handle(AppCmd::DownloadChapter { source_id: 9, manga_id: 4, chapter_id, chapter_url: url.into(), chapter_name: "Ch".into() });
    }

    #[test]
    fn a_chapter_downloads_page_by_page_into_its_own_folder() {
        let dir = data("download");
        let (host, rx) = fake(&dir);
        download(&host, 5, "/c/5");
        let mut progress = Vec::new();
        let done = loop {
            match next_not_sources(&rx) {
                Msg::DownloadProgress { chapter_id: 5, done, total } => progress.push((done, total)),
                Msg::DownloadDone { chapter_id: 5, dir, err } => break (dir, err),
                m => panic!("unexpected {}", std::any::type_name_of_val(&m)),
            }
        };
        assert_eq!(done.1, None);
        let folder = PathBuf::from(&done.0);
        assert_eq!(folder, dir.join("downloads/s9/m4/c5"));
        assert_eq!(progress.last(), Some(&(3, 3)));
        let mut names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["0000.png", "0001.png", "0002.png"]);

        // Reading it back needs no site, and the pages come from the files.
        host.handle(AppCmd::LoadDownloadedPages { source_id: 9, chapter_url: "/c/5".into(), downloaded_path: done.0.clone(), translated: false });
        let Msg::PageList { pages, err, .. } = next_not_sources(&rx) else { panic!("not a page list") };
        assert_eq!((pages.len(), err), (3, None));
        host.handle(AppCmd::FetchPageImage { source_id: 9, page_key: "k".into(), page_index: 0, page_url: pages[0].url.clone(), image_url: pages[0].image_url.clone() });
        let Msg::Page { w, h, .. } = next_not_sources(&rx) else { panic!("not a page") };
        assert_eq!((w, h), (2, 3));

        host.handle(AppCmd::DeleteDownloadedChapter { downloaded_path: done.0.clone() });
        let give_up = std::time::Instant::now() + Duration::from_secs(5);
        while folder.exists() {
            assert!(std::time::Instant::now() < give_up, "still there");
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn half_downloaded_chapters_from_a_closed_app_are_cleared_at_the_next_start() {
        let dir = data("download-leftover");
        let left = dir.join("downloads/s9/m4/c6.part");
        let kept = dir.join("downloads/s9/m4/c7");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("001.jpg"), b"x").unwrap();
        std::fs::create_dir_all(&kept).unwrap();
        let (_host, _rx) = fake(&dir);
        assert!(!left.exists(), "the half-done chapter is gone");
        assert!(kept.exists(), "finished chapters stay");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_download_says_why_and_leaves_nothing_behind() {
        let dir = data("download-fail");
        let (host, rx) = fake(&dir);
        download(&host, 6, "/broken");
        let m = next_not_sources(&rx);
        let Msg::DownloadDone { chapter_id, dir: got, err } = m else { panic!("not done: {}", match m { Msg::PageList { err, .. } => format!("{err:?}"), Msg::DownloadProgress { .. } => "progress".into(), _ => "other".into() }) };
        assert_eq!((chapter_id, got.as_str()), (6, ""));
        assert!(err.unwrap().contains("the site said no"));
        assert!(!dir.join("downloads/s9/m4/c6").exists() && !dir.join("downloads/s9/m4/c6.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_download_stops() {
        let dir = data("download-cancel");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::CancelDownload { chapter_id: 7 });
        download(&host, 7, "/c/7");
        // A cancel before the download starts is forgotten: the new request wins.
        loop {
            if let Msg::DownloadDone { err, .. } = next_not_sources(&rx) {
                assert_eq!(err, None);
                break;
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_local_title_s_cover_is_read_from_its_file() {
        let dir = data("local-cover");
        let (host, rx) = fake(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("cover.png");
        image::save_buffer(&file, &[0, 0, 255, 255].repeat(6), 2, 3, image::ColorType::Rgba8).unwrap();
        host.handle(AppCmd::FetchCoverImage { source_id: 0, cover_key: "local".into(), url: format!("file://{}", file.display()) });
        let Msg::Cover { w, rgba, .. } = next_not_sources(&rx) else { panic!("not a cover") };
        assert_eq!((w, &rgba[..4]), (COVER_PX, &[0u8, 0, 255, 255][..]));
        assert!(!host.engine_running(), "no extension needed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_playing_video_keeps_the_helper_up_until_it_ends() {
        let dir = data("hold");
        let (host, rx) = fake(&dir);
        host.set_idle_limit(Duration::from_millis(100));
        feed(&host);
        assert!(matches!(next_not_sources(&rx), Msg::Feed { .. }));
        let hold = host.hold().expect("running");
        std::thread::sleep(Duration::from_millis(500));
        assert!(host.engine_running(), "a video is still playing through it");
        drop(hold);
        let give_up = std::time::Instant::now() + Duration::from_secs(5);
        while host.engine_running() {
            assert!(std::time::Instant::now() < give_up, "kept running after the video ended");
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_source_s_filters_come_from_its_extension_and_go_back_with_a_search() {
        let dir = data("filters");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::FetchSourceFilters { source_id: 9 });
        let Msg::Filters { source_id, json } = next_not_sources(&rx) else { panic!("not filters") };
        assert_eq!(source_id, 9);
        assert!(json.contains("Genre"), "{json}");
        let chosen = r#"[{"type":"select","name":"Genre","state":1}]"#;
        host.handle(AppCmd::FetchSourceFeed { source_id: 9, feed: BrowseFeed::Search, query: String::new(), page: 1, filters: chosen.into() });
        let Msg::Feed { items, .. } = next_not_sources(&rx) else { panic!("not a feed") };
        assert_eq!(items[0].title, chosen, "the choices reached the extension");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_feed_lists_titles_and_their_notes_go_back_for_the_chapters() {
        let dir = data("feed");
        let (host, rx) = fake(&dir);
        assert!(host.handle(AppCmd::FetchSourceFeed { source_id: 9, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() }).is_none());
        let Msg::Feed { source_id, page, items, more, err } = next(&rx) else { panic!("not a feed") };
        assert_eq!((source_id, page, more, err), (9, 1, true, None));
        assert_eq!((items[0].source_id, items[0].url.as_str(), items[0].title.as_str()), (9, "/t/1", "One"));

        host.handle(AppCmd::FetchChapters { source_id: 9, manga_url: "/t/1".into(), manga_title: String::new(), background: false });
        let Msg::Chapters { source_id, url, chapters, err } = next(&rx) else { panic!("not chapters") };
        assert_eq!((source_id, url.as_str(), err), (9, "/t/1", None));
        assert_eq!(chapters[0].name, r#"{"slug": "one"}"#, "the helper got the title's notes");
        assert_eq!((chapters[0].chapter_number, chapters[0].date_upload), (1.0, 5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_page_arrives_as_pixels() {
        let dir = data("page");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::FetchPageImage { source_id: 9, page_key: "k".into(), page_index: 4, page_url: "/p".into(), image_url: String::new() });
        let Msg::Page { key, index, w, h, rgba } = next(&rx) else { panic!("not a page") };
        assert_eq!((key.as_str(), index, w, h, rgba.len()), ("k", 4, 2, 3, 24));
        assert_eq!(&rgba[..4], &[255, 0, 0, 255]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cover_is_kept_on_disk_for_next_time() {
        let dir = data("cover");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::FetchCoverImage { source_id: 9, cover_key: "cov:9:/t/1".into(), url: "https://c/1.png".into() });
        let Msg::Cover { key, w, h, rgba } = next(&rx) else { panic!("not a cover") };
        assert_eq!((key.as_str(), w, h), ("cov:9:/t/1", COVER_PX, COVER_PX), "arrives as its card-size square");
        assert_eq!(&rgba[..4], &[0, 255, 0, 255], "fetched as a cover (green), not as a page (red)");
        let kept: Vec<_> = std::fs::read_dir(dir.join("covers")).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(kept.len(), 1);
        let small = image::load_from_memory(&std::fs::read(&kept[0]).unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (COVER_PX, COVER_PX), "only the small square is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_the_cover_cache_empties_the_covers_folder() {
        let dir = data("clearcov");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::FetchCoverImage { source_id: 9, cover_key: "k".into(), url: "https://c/1.png".into() });
        let _ = next(&rx);
        assert_eq!(std::fs::read_dir(dir.join("covers")).unwrap().count(), 1);
        assert!(host.handle(AppCmd::ClearCoverCache).is_none(), "handled here");
        let deadline = Instant::now() + Duration::from_secs(5);
        while dir.join("covers").exists() && std::fs::read_dir(dir.join("covers")).unwrap().count() > 0 {
            assert!(Instant::now() < deadline, "the covers are still there");
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- the Torrentio add-on's route ----

    const TIO: i64 = manga_core::addons::TORRENTIO_ANIME;

    /// A host with the add-on downloaded (the fake one), and the helper's own fake beside it.
    fn with_addon(name: &str) -> (Host, mpsc::Receiver<Msg>, PathBuf) {
        let dir = data(name);
        let pin = torrentio::install_fake(&dir);
        let (host, rx) = fake(&dir);
        host.use_torrentio(pin, "unused");
        (host, rx, dir)
    }

    fn started(dir: &Path) -> usize {
        std::fs::read_to_string(torrentio::dir(dir).join("data/started.log")).map(|t| t.lines().count()).unwrap_or(0)
    }

    #[test]
    fn a_reserved_source_goes_to_the_addon_and_java_never_starts() {
        let (host, rx, dir) = with_addon("tio-route");
        host.handle(AppCmd::FetchSourceFeed { source_id: TIO, feed: BrowseFeed::Search, query: "frieren".into(), page: 1, filters: String::new() });
        let Msg::Feed { source_id, items, more, err, .. } = next_not_sources(&rx) else { panic!("not a feed") };
        assert_eq!((source_id, err, more), (TIO, None, false));
        assert_eq!((items[0].title.as_str(), items[0].url.as_str(), items[0].source_id), ("Frieren", "kitsu:1", TIO));
        host.handle(AppCmd::FetchGlobalSearch { source_id: TIO, query: "frieren".into() });
        let Msg::GlobalSearch { items, err, .. } = next_not_sources(&rx) else { panic!("not a search") };
        assert_eq!((items.len(), err), (1, None));
        host.handle(AppCmd::FetchMangaDetails { source_id: TIO, manga_url: "kitsu:1".into(), manga_title: String::new() });
        let Msg::Details { item, err } = next_not_sources(&rx) else { panic!("not details") };
        assert_eq!((item.title.as_str(), item.status, err), ("Frieren", 2, None));
        host.handle(AppCmd::FetchChapters { source_id: TIO, manga_url: "kitsu:1".into(), manga_title: String::new(), background: true });
        let Msg::Chapters { chapters, err, .. } = next_not_sources(&rx) else { panic!("not chapters") };
        assert_eq!((chapters.len(), chapters[0].url.as_str(), err), (2, "series/kitsu:1:2", None));
        host.handle(AppCmd::FetchVideos { source_id: TIO, episode_url: "series/kitsu:1:1".into() });
        let Msg::Videos { json, err } = next_not_sources(&rx) else { panic!("not videos") };
        assert_eq!(err, "");
        assert!(json.contains("1080p") && json.contains("tio|"), "{json}");
        assert!(!host.engine_running(), "the extension helper (Java) was never needed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reserved_source_without_the_addon_says_where_to_get_it() {
        let dir = data("tio-missing");
        let (host, rx) = fake(&dir);
        host.handle(AppCmd::FetchSourceFeed { source_id: TIO, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
        let Msg::Feed { err, items, .. } = next_not_sources(&rx) else { panic!("not a feed") };
        assert_eq!(err.as_deref(), Some("Needs Torrentio. Get it in Add-ons."));
        assert!(items.is_empty() && !host.engine_running());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tio_token_resolves_through_the_addon() {
        let (host, rx, dir) = with_addon("tio-resolve");
        host.handle(AppCmd::ResolveVideo { token: format!("tio|{}|3", "a".repeat(40)) });
        let Msg::Resolved { token, json, err } = next_not_sources(&rx) else { panic!("not resolved") };
        // The answer names the pick it belongs to, so a stale one can be dropped.
        assert_eq!(token, format!("tio|{}|3", "a".repeat(40)));
        assert_eq!(err, "");
        let v: Value = serde_json::from_str(&json).unwrap();
        assert!(v["url"].as_str().unwrap().contains("/stream/"), "{json}");
        host.handle(AppCmd::ResolveVideo { token: "tio|bad|1".into() });
        let Msg::Resolved { token, err, .. } = next_not_sources(&rx) else { panic!("not resolved") };
        assert_eq!(token, "tio|bad|1");
        assert_eq!(err, "Nobody is sharing this version right now. Pick another one.");
        // The version list has nothing lazy to open.
        host.handle(AppCmd::LoadHoster { token: "tio|series/kitsu:1:1".into() });
        let Msg::Hoster { json, err, .. } = next_not_sources(&rx) else { panic!("not a hoster") };
        assert_eq!((json.as_str(), err.as_str()), ("[]", ""));
        assert!(!host.engine_running());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_addon_address_plays_without_the_relay() {
        let (host, rx, dir) = with_addon("tio-play");
        host.handle(AppCmd::ResolveVideo { token: format!("tio|{}|3", "a".repeat(40)) });
        let Msg::Resolved { json, .. } = next_not_sources(&rx) else { panic!("not resolved") };
        let url = serde_json::from_str::<Value>(&json).unwrap()["url"].as_str().unwrap().to_string();
        host.handle(AppCmd::PlayVideo { url: url.clone(), headers: Vec::new(), resume_ms: 5, title: "Ep".into(), audio: Vec::new() });
        let Msg::PlayAt { url: played, hold, resume_ms, .. } = next_not_sources(&rx) else { panic!("not playing") };
        assert_eq!((played, resume_ms), (url, 5), "the player gets the add-on's own address");
        assert!(hold.is_none(), "nothing of the extension helper is held");
        assert!(!host.engine_running(), "no relay, so no Java");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn asked(dir: &Path) -> String {
        std::fs::read_to_string(torrentio::dir(dir).join("data/requests.log")).unwrap_or_default()
    }

    #[test]
    fn asking_for_the_numbers_gives_the_players_loading_line_its_words() {
        let (host, rx, dir) = with_addon("tio-stats");
        // Nothing running, nothing asked: the poll never wakes the add-on.
        host.handle(AppCmd::PollTorrentStats { hash: "a".repeat(40) });
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(started(&dir), 0, "a poll alone never starts the add-on");
        host.handle(AppCmd::ResolveVideo { token: format!("tio|{}|3", "a".repeat(40)) });
        assert!(matches!(next_not_sources(&rx), Msg::Resolved { .. }));
        host.handle(AppCmd::PollTorrentStats { hash: "a".repeat(40) });
        let Msg::TorrentStats { hash: for_hash, json: got } = next_not_sources(&rx) else { panic!("not stats") };
        assert_eq!(for_hash, "a".repeat(40), "the answer says which version it is about");
        // Whole, as the add-on said it: the dry-spell number and the state are in it.
        let v: Value = serde_json::from_str(&got).unwrap();
        assert_eq!((v["down_bps"].as_u64(), v["sharers"].as_u64(), v["have_bytes"].as_u64(), v["waited_ms"].as_u64()), (Some(2048), Some(3), Some(4096), Some(1500)));
        assert_eq!((v["since_last_byte_ms"].as_u64(), v["state"].as_str()), (Some(40), Some("loading")));
        host.handle(AppCmd::PollTorrentStats { hash: "b".repeat(40) });
        let Msg::TorrentStats { json: got, .. } = next_not_sources(&rx) else { panic!("not stats") };
        assert!(got.contains(r#""state":"blocked""#), "a metered connection with mobile data off says blocked: {got}");
        assert!(asked(&dir).contains(&format!("stats?hash={}", "a".repeat(40))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_the_player_tells_the_addon_and_only_a_running_one() {
        let (host, rx, dir) = with_addon("tio-close");
        host.handle(AppCmd::CloseTorrent);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(started(&dir), 0, "closing never starts the add-on");
        host.handle(AppCmd::ResolveVideo { token: format!("tio|{}|3", "a".repeat(40)) });
        assert!(matches!(next_not_sources(&rx), Msg::Resolved { .. }));
        host.handle(AppCmd::CloseTorrent);
        for _ in 0..100 {
            if asked(&dir).contains("/close ") {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(asked(&dir).lines().any(|l| l.starts_with("POST /") && l.contains("/close ")), "{}", asked(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_does_not_wait_behind_a_stats_call_that_hangs() {
        let (host, rx, dir) = with_addon("tio-close-fast");
        host.handle(AppCmd::ResolveVideo { token: format!("tio|{}|3", "a".repeat(40)) });
        assert!(matches!(next_not_sources(&rx), Msg::Resolved { .. }));
        // The add-on holds this answer back for six seconds.
        host.handle(AppCmd::PollTorrentStats { hash: "c".repeat(40) });
        std::thread::sleep(Duration::from_millis(400));
        host.handle(AppCmd::CloseTorrent);
        let give_up = std::time::Instant::now() + Duration::from_millis(2500);
        while std::time::Instant::now() < give_up && !asked(&dir).contains("/close ") {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(asked(&dir).contains("/close "), "the close waited behind the stats call");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_films_and_series_sources_go_to_the_addon_too() {
        let (host, rx, dir) = with_addon("tio-films");
        for (id, title, episode) in [(manga_core::addons::TORRENTIO_FILMS, "tt1254207", "movie/tt1254207"), (manga_core::addons::TORRENTIO_SERIES, "tt0903747", "series/tt0903747:1:1")] {
            host.handle(AppCmd::FetchSourceFeed { source_id: id, feed: BrowseFeed::Search, query: "big".into(), page: 1, filters: String::new() });
            let Msg::Feed { err, .. } = next_not_sources(&rx) else { panic!("not a feed") };
            assert_eq!(err, None);
            host.handle(AppCmd::FetchMangaDetails { source_id: id, manga_url: title.into(), manga_title: String::new() });
            assert!(matches!(next_not_sources(&rx), Msg::Details { err: None, .. }));
            host.handle(AppCmd::FetchChapters { source_id: id, manga_url: title.into(), manga_title: String::new(), background: false });
            assert!(matches!(next_not_sources(&rx), Msg::Chapters { err: None, .. }));
            host.handle(AppCmd::FetchVideos { source_id: id, episode_url: episode.into() });
            let Msg::Videos { json, err } = next_not_sources(&rx) else { panic!("not videos") };
            assert!(err.is_empty() && json.contains("tio|"), "{err} {json}");
            let seen = asked(&dir);
            assert!(seen.contains(&format!("source={id}")), "{seen}");
        }
        assert!(!host.engine_running(), "the extension helper (Java) was never needed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reserved_source_cover_is_fetched_directly() {
        let (host, rx, dir) = with_addon("tio-cover");
        host.handle(AppCmd::FetchSourceFeed { source_id: TIO, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
        let Msg::Feed { items, .. } = next_not_sources(&rx) else { panic!("not a feed") };
        host.handle(AppCmd::FetchCoverImage { source_id: TIO, cover_key: "k".into(), url: items[0].thumbnail_url.clone() });
        let Msg::Cover { w, rgba, .. } = next_not_sources(&rx) else { panic!("not a cover") };
        assert_eq!((w, &rgba[..4]), (COVER_PX, &[0u8, 255, 0, 255][..]));
        assert!(!host.engine_running(), "a plain download, no extension");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reserved_source_has_no_filters() {
        let (host, rx, dir) = with_addon("tio-filters");
        host.handle(AppCmd::FetchSourceFilters { source_id: TIO });
        let Msg::Filters { source_id, json } = next_not_sources(&rx) else { panic!("not filters") };
        assert_eq!((source_id, json.as_str()), (TIO, "[]"));
        host.handle(AppCmd::OpenSourceSettings { source_id: TIO });
        let Msg::Settings { json, err, .. } = next_not_sources(&rx) else { panic!("not settings") };
        assert_eq!((json.as_str(), err.as_str()), ("[]", ""));
        assert!(!host.engine_running());
        assert_eq!(started(&dir), 0, "asking for filters does not wake the add-on");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_addon_starts_on_first_use_only() {
        let (host, rx, dir) = with_addon("tio-lazy");
        host.handle(AppCmd::ReloadExtensions);
        let Msg::Sources(_) = next(&rx) else { panic!("not the source list") };
        feed(&host); // an ordinary source: not the add-on's
        assert!(matches!(next_not_sources(&rx), Msg::Feed { .. }));
        assert_eq!(started(&dir), 0, "opening the app and browsing other sources never starts it");
        for _ in 0..2 {
            host.handle(AppCmd::FetchSourceFeed { source_id: TIO, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
            assert!(matches!(next_not_sources(&rx), Msg::Feed { err: None, .. }));
        }
        assert_eq!(started(&dir), 1, "the first use started it once, the second used the same");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_download_runs_to_ready_and_delete_takes_it_away() {
        use crate::host::AddonNews;
        let dir = data("tio-get");
        let src = data("tio-get-src");
        let pin = torrentio::install_fake(&src);
        std::fs::rename(torrentio::dir(&src).join(torrentio::EXE), src.join(pin.asset)).unwrap();
        let (host, rx) = fake(&dir);
        host.use_torrentio(pin, src.to_str().unwrap());
        host.handle(AppCmd::GetTorrentio { source: manga_core::addon_source::ADDON_SOURCE.into(), keys: String::new() });
        let mut last = (0, 0);
        loop {
            match next_not_sources(&rx) {
                Msg::Addon(AddonNews::Progress { addon: Addon::Torrentio, done, total }) => last = (done, total),
                Msg::Addon(AddonNews::Done(Addon::Torrentio)) => break,
                Msg::Addon(AddonNews::Failed(_, why)) => panic!("failed: {why}"),
                _ => {}
            }
        }
        assert_eq!(last, (pin.size, pin.size));
        assert!(torrentio::present(&dir, &pin));
        host.handle(AppCmd::FetchSourceFeed { source_id: TIO, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
        loop {
            match next_not_sources(&rx) {
                Msg::Feed { err, .. } => break assert_eq!(err, None),
                _ => {}
            }
        }
        let pid = host.shared.tio_running().expect("it is running").pid();
        host.handle(AppCmd::DeleteAddon(Addon::Torrentio));
        loop {
            if let Msg::Addon(AddonNews::Deleted(Addon::Torrentio)) = next_not_sources(&rx) {
                break;
            }
        }
        assert!(!torrentio::dir(&dir).exists());
        assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1, "the add-on's process is gone");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&src);
    }

    fn requests(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(torrentio::dir(dir).join("data/requests.log")).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default()
    }

    fn change(store: u64) -> AppCmd {
        AppCmd::TorrentioSettings { store_limit_bytes: store, up_limit_bps: 0, mobile_data: false, torrentio_base: "stremio://torrentio.strem.fun/qualityfilter=4k/manifest.json".into() }
    }

    fn waits_for(what: &str, mut ok: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < end, "gave up after 10 s waiting for {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn a_changed_setting_reaches_the_running_addon() {
        let (host, rx, dir) = with_addon("tio-set");
        host.handle(AppCmd::FetchSourceFeed { source_id: TIO, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
        assert!(matches!(next_not_sources(&rx), Msg::Feed { err: None, .. }));
        host.handle(change(10_000_000_000));
        waits_for("the add-on to be told", || requests(&dir).iter().any(|r| r.starts_with("POST /") && r.contains("/settings ")));
        let line = requests(&dir).into_iter().find(|r| r.contains("/settings ")).unwrap();
        let body: Value = serde_json::from_str(line.split_once("/settings ").unwrap().1).unwrap();
        assert_eq!(body["store_limit_bytes"], 10_000_000_000u64);
        assert_eq!(body["up_limit_bps"], 0);
        assert_eq!(body["mobile_data"], false);
        assert_eq!(body["torrentio_base"], "stremio://torrentio.strem.fun/qualityfilter=4k/manifest.json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_alone_never_start_the_addon_and_are_sent_when_it_starts() {
        let (host, rx, dir) = with_addon("tio-set-late");
        host.handle(change(5_000_000_000));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(started(&dir), 0, "settings do not wake it");
        host.handle(AppCmd::FetchSourceFeed { source_id: TIO, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
        assert!(matches!(next_not_sources(&rx), Msg::Feed { err: None, .. }));
        assert!(requests(&dir).iter().any(|r| r.contains("/settings ") && r.contains("5000000000")), "{:?}", requests(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_window_keeps_requests_that_are_not_about_extensions() {
        let dir = data("other");
        let (host, _rx) = fake(&dir);
        assert!(matches!(host.handle(AppCmd::ExitApp), Some(AppCmd::ExitApp)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
