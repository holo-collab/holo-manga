//! Answers the app's requests for extensions, titles, chapters, pages and covers through
//! the extension engine (`manga-ext-host`), on worker threads; answers come back as [Msg]s.

use crate::convert;
use crate::memos::Memos;
use crate::source_list::{Loaded, SourceList};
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
    Sources(Vec<SourceInfo>),
    Feed { source_id: i64, page: i32, items: Vec<MangaItem>, more: bool, err: Option<String> },
    GlobalSearch { source_id: i64, query: String, items: Vec<MangaItem>, err: Option<String> },
    Details { item: Box<MangaItem>, err: Option<String> },
    Chapters { source_id: i64, url: String, chapters: Vec<ChapterItem>, err: Option<String> },
    PageList { source_id: i64, url: String, pages: Vec<PageInfo>, err: Option<String> },
    Page { key: String, index: i32, w: u32, h: u32, rgba: Vec<u8> },
    PageFailed { key: String, index: i32, err: String },
    /// A cover's pixels; 0 x 0 when it couldn't be had.
    Cover { key: String, w: u32, h: u32, rgba: Vec<u8> },
    Repo(Result<Vec<RepoExtension>, String>),
    Installed { pkg: String, ok: bool, msg: String },
    Filters { source_id: i64, json: String },
    Videos { json: String, err: String },
    Toast(String),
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
    Failed(String),
}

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
    memos: Mutex<Memos>,
    /// Installed extensions' version numbers, for the repo list.
    installed: Mutex<HashMap<String, i64>>,
    sources: Mutex<Vec<SourceInfo>>,
    send: Sender,
    data: PathBuf,
    files: AtomicU64,
}

pub struct Host {
    shared: Arc<Shared>,
    lists: Pool,
    images: Pool,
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
                Engine::On(e) => {
                    self.busy.fetch_add(1, Ordering::SeqCst);
                    return Ok(InUse { ext: e.clone(), shared: self });
                }
                Engine::Failed(e) => return Err(e.clone()),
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
                            Engine::Failed(e)
                        }
                    };
                    self.changed.notify_all();
                }
            }
        }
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
        self.list.save(&loaded);
        self.use_list(&loaded, false);
        Ok(Arc::new(ext))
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
            self.send(Msg::Sources(list));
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
                self.list.save(&loaded);
                self.use_list(&loaded, true);
            }
            Err(e) => {
                self.send(Msg::Toast(format!("Extensions couldn't start: {e}")));
                self.send(Msg::Sources(Vec::new()));
            }
        }
    }

    fn install(&self, apk_url: &str, pkg: &str) {
        let done = self.ext().and_then(|ext| {
            let info = ext.store().install_from(apk_url, pkg)?;
            let apk = ext.store().installed().into_iter().find(|(i, _)| i.pkg == info.pkg).map(|(_, p)| p).ok_or("the installed copy went missing")?;
            let sources = ext.load(&info, &apk)?;
            Ok((info, sources))
        });
        match done {
            Ok((info, sources)) => {
                let installed: Vec<(String, i64)> = {
                    let mut i = self.installed.lock().unwrap();
                    i.insert(info.pkg.clone(), info.code);
                    i.iter().map(|(p, c)| (p.clone(), *c)).collect()
                };
                // The kept list gains this one, so the next start still needs no Java.
                let mut kept = self.list.matching(&installed.iter().filter(|(p, _)| *p != info.pkg).cloned().collect::<Vec<_>>()).unwrap_or_default();
                kept.retain(|l| l.pkg != info.pkg);
                kept.push(Loaded { pkg: info.pkg.clone(), code: info.code, nsfw: info.nsfw, sources });
                self.list.save(&kept);
                self.send(Msg::Installed { pkg: pkg.to_string(), ok: true, msg: String::new() });
                self.use_list(&kept, true);
            }
            Err(e) => self.send(Msg::Installed { pkg: pkg.to_string(), ok: false, msg: e }),
        }
    }

    fn repo(&self, url: &str) {
        let list = repo::fetch(url).map(|entries| {
            let installed = self.installed.lock().unwrap().clone();
            entries.iter().map(|e| convert::repo_extension(e, &installed)).collect()
        });
        self.send(Msg::Repo(list));
    }

    /// A feed page: its titles (notes kept) and whether there are more.
    fn feed(&self, source: i64, feed: Feed, page: i32) -> Result<(Vec<MangaItem>, bool), String> {
        let answer = self.ext()?.feed(source, feed, page.max(1) as u32)?;
        let items = answer["items"].as_array().cloned().unwrap_or_default();
        self.memos.lock().unwrap().remember(source, &items);
        Ok((items.iter().map(|v| convert::manga_item(source, v)).collect(), answer["more"].as_bool().unwrap_or(false)))
    }

    fn details(&self, source: i64, url: &str) -> Result<MangaItem, String> {
        let about = self.memos.lock().unwrap().about(source, url);
        let mut answer = self.ext()?.details(source, &about)?;
        answer["url"] = json!(url);
        self.memos.lock().unwrap().remember(source, std::slice::from_ref(&answer));
        Ok(convert::manga_item(source, &answer))
    }

    fn chapters(&self, source: i64, url: &str) -> Result<Vec<ChapterItem>, String> {
        let about = self.memos.lock().unwrap().about(source, url);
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

    fn cover(&self, source: i64, key: String, url: &str) {
        let dir = self.data.join("covers");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join(file_name(url));
        let cached = std::fs::read(&file);
        let fresh = cached.is_err();
        let bytes = cached.or_else(|_| {
            let tmp = self.scratch();
            let got = self
                .ext()
                .and_then(|ext| ext.cover(source, url, &tmp))
                .and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()))
                // A source that isn't installed: ask the site directly.
                .or_else(|_| plain_get(url));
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

impl Host {
    /// Ready to take requests. The extension helper starts when one first needs it and
    /// stops after [IDLE_LIMIT] without use.
    pub fn start(launch: Launch, handlers: Handlers, data: &Path, send: Sender) -> Host {
        let _ = std::fs::create_dir_all(data);
        let _ = std::fs::remove_dir_all(data.join("scratch"));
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
            memos: Mutex::new(Memos::open(&data.join("memos.json"))),
            installed: Mutex::new(HashMap::new()),
            sources: Mutex::new(Vec::new()),
            send,
            data: data.to_path_buf(),
            files: AtomicU64::new(0),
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
        Host { shared, lists: Pool::new(4, "lists"), images: Pool::new(6, "images") }
    }

    /// Whether the extension helper is running now.
    pub fn engine_running(&self) -> bool {
        matches!(*self.shared.engine.lock().unwrap(), Engine::On(_) | Engine::Starting)
    }

    pub fn set_idle_limit(&self, limit: Duration) {
        *self.shared.idle_limit.lock().unwrap() = limit;
        self.shared.idle_changed.notify_all();
    }

    /// Takes on an app request about extensions; gives back the ones that are the window's.
    pub fn handle(&self, cmd: AppCmd) -> Option<AppCmd> {
        let s = self.shared.clone();
        match cmd {
            AppCmd::ReloadExtensions => self.lists.run(move || s.reload()),
            AppCmd::FetchRepoIndex { repo_url } => self.lists.run(move || s.repo(&repo_url)),
            AppCmd::InstallExtension { apk_url, pkg_name } => self.lists.run(move || s.install(&apk_url, &pkg_name)),
            AppCmd::FetchSourceFeed { source_id, feed, query, page, .. } => self.lists.run(move || {
                let feed = match feed {
                    BrowseFeed::Popular => Feed::Popular,
                    BrowseFeed::Latest => Feed::Latest,
                    BrowseFeed::Search => Feed::Search(&query),
                };
                let got = s.feed(source_id, feed, page);
                let err = some_err(&got);
                let (items, more) = got.unwrap_or_default();
                s.send(Msg::Feed { source_id, page, items, more, err });
            }),
            AppCmd::FetchGlobalSearch { source_id, query } | AppCmd::FetchMigrateMatch { source_id, query } => self.lists.run(move || {
                let got = s.feed(source_id, Feed::Search(&query), 1);
                let err = some_err(&got);
                s.send(Msg::GlobalSearch { source_id, query, items: got.map(|g| g.0).unwrap_or_default(), err });
            }),
            AppCmd::FetchSourceFilters { source_id } => s.send(Msg::Filters { source_id, json: "[]".into() }),
            AppCmd::FetchMangaDetails { source_id, manga_url } => self.lists.run(move || {
                let got = s.details(source_id, &manga_url);
                let err = some_err(&got);
                s.send(Msg::Details { item: Box::new(got.unwrap_or_default()), err });
            }),
            AppCmd::FetchChapters { source_id, manga_url, .. } => self.lists.run(move || {
                let got = s.chapters(source_id, &manga_url);
                let err = some_err(&got);
                s.send(Msg::Chapters { source_id, url: manga_url, chapters: got.unwrap_or_default(), err });
            }),
            AppCmd::FetchPageList { source_id, chapter_url } => self.lists.run(move || {
                let got = s.page_list(source_id, &chapter_url);
                let err = some_err(&got);
                s.send(Msg::PageList { source_id, url: chapter_url, pages: got.unwrap_or_default(), err });
            }),
            AppCmd::FetchPageImage { source_id, page_key, page_index, page_url, image_url } => {
                self.images.run(move || s.page(source_id, page_key, page_index, &page_url, &image_url))
            }
            AppCmd::FetchCoverImage { source_id, cover_key, url } => self.images.run(move || s.cover(source_id, cover_key, &url)),
            AppCmd::FetchVideos { .. } => s.send(Msg::Videos { json: "[]".into(), err: "Anime can't be played on desktop yet".into() }),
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
                Msg::Sources(_) => continue,
                m => return m,
            }
        }
    }

    fn feed(host: &Host) {
        host.handle(AppCmd::FetchSourceFeed { source_id: 9, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() });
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
    fn a_feed_lists_titles_and_their_notes_go_back_for_the_chapters() {
        let dir = data("feed");
        let (host, rx) = fake(&dir);
        assert!(host.handle(AppCmd::FetchSourceFeed { source_id: 9, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() }).is_none());
        let Msg::Feed { source_id, page, items, more, err } = next(&rx) else { panic!("not a feed") };
        assert_eq!((source_id, page, more, err), (9, 1, true, None));
        assert_eq!((items[0].source_id, items[0].url.as_str(), items[0].title.as_str()), (9, "/t/1", "One"));

        host.handle(AppCmd::FetchChapters { source_id: 9, manga_url: "/t/1".into(), background: false });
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
    fn the_window_keeps_requests_that_are_not_about_extensions() {
        let dir = data("other");
        let (host, _rx) = fake(&dir);
        assert!(matches!(host.handle(AppCmd::ExitApp), Some(AppCmd::ExitApp)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
