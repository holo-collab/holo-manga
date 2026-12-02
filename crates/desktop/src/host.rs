//! Answers the app's requests for extensions, titles, chapters, pages and covers through
//! the extension engine (`manga-ext-host`), on worker threads; answers come back as [Msg]s.

use crate::convert;
use crate::memos::Memos;
use manga_core::model::{ChapterItem, MangaItem, PageInfo, RepoExtension, SourceInfo};
use manga_core::ui::{AppCmd, BrowseFeed};
use manga_ext_host::extensions::{Extensions, Feed};
use manga_ext_host::helper::{Handlers, Launch};
use manga_ext_host::repo;
use manga_ext_host::store::Store;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};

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

struct Shared {
    ext: Mutex<Option<Result<Arc<Extensions>, String>>>,
    started: Condvar,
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
    /// The extension engine, once it has started.
    fn ext(&self) -> Result<Arc<Extensions>, String> {
        let mut ext = self.ext.lock().unwrap();
        while ext.is_none() {
            ext = self.started.wait(ext).unwrap();
        }
        ext.as_ref().unwrap().clone()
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

    fn reload(&self) {
        let ext = match self.ext() {
            Ok(e) => e,
            Err(e) => {
                self.send(Msg::Toast(format!("Extensions couldn't start: {e}")));
                return self.send(Msg::Sources(Vec::new()));
            }
        };
        let mut list = Vec::new();
        let mut installed = HashMap::new();
        for (info, loaded) in ext.load_installed() {
            installed.insert(info.pkg.clone(), info.code);
            match loaded {
                Ok(sources) => list.extend(sources.iter().map(|s| convert::source_info(s, &info.pkg, info.nsfw))),
                Err(e) => log::warn!("{} didn't load: {e}", info.pkg),
            }
        }
        *self.installed.lock().unwrap() = installed;
        *self.sources.lock().unwrap() = list.clone();
        self.send(Msg::Sources(list));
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
                self.installed.lock().unwrap().insert(info.pkg.clone(), info.code);
                let list = {
                    let mut all = self.sources.lock().unwrap();
                    all.retain(|s| s.pkg_name != info.pkg);
                    all.extend(sources.iter().map(|s| convert::source_info(s, &info.pkg, info.nsfw)));
                    all.clone()
                };
                self.send(Msg::Installed { pkg: pkg.to_string(), ok: true, msg: String::new() });
                self.send(Msg::Sources(list));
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
    /// Starts the extension engine in the background; requests wait for it.
    pub fn start(launch: Launch, handlers: Handlers, data: &Path, send: Sender) -> Host {
        let _ = std::fs::create_dir_all(data);
        let _ = std::fs::remove_dir_all(data.join("scratch"));
        let shared = Arc::new(Shared {
            ext: Mutex::new(None),
            started: Condvar::new(),
            memos: Mutex::new(Memos::open(&data.join("memos.json"))),
            installed: Mutex::new(HashMap::new()),
            sources: Mutex::new(Vec::new()),
            send,
            data: data.to_path_buf(),
            files: AtomicU64::new(0),
        });
        let s = shared.clone();
        let _ = std::thread::Builder::new().name("ext-start".into()).spawn(move || {
            let started = Extensions::start(&launch, handlers, Store::new(s.data.join("extensions"))).map(Arc::new);
            if let Err(e) = &started {
                log::error!("extensions couldn't start: {e}");
            }
            *s.ext.lock().unwrap() = Some(started);
            s.started.notify_all();
        });
        Host { shared, lists: Pool::new(4, "lists"), images: Pool::new(6, "images") }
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
