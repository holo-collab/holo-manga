//! What the app asks of the phone around it: lists of extensions and cover pictures from the
//! web, and the cover cache. Work runs on a few threads; answers come back through `poll`.

use crate::paths::Paths;
use manga_core::model::RepoExtension;
use manga_core::ui::AppCmd;
use manga_ext_host::repo;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

/// Covers are kept as squares this many pixels a side.
pub const COVER_PX: u32 = 256;

/// An answer for the app.
pub enum Msg {
    Repo(String, Result<Vec<RepoExtension>, String>),
    /// A list's repo.json text.
    RepoMeta(String, String),
    /// A cover's pixels; 0 x 0 when it couldn't be had.
    Cover { key: String, w: u32, h: u32, rgba: Vec<u8> },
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
                while let Ok(job) = rx.lock().unwrap().recv() {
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

pub struct Host {
    covers: PathBuf,
    lists: Pool,
    images: Pool,
    send: Sender<Msg>,
    got: Receiver<Msg>,
    /// Called from a worker thread when an answer is waiting.
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Host {
    pub fn new(paths: &Paths, wake: Arc<dyn Fn() + Send + Sync>) -> Host {
        let (send, got) = channel();
        Host { covers: paths.covers(), lists: Pool::new(2, "lists"), images: Pool::new(4, "images"), send, got, wake }
    }

    /// Takes the requests that are the web's; gives back the rest.
    pub fn handle(&self, cmd: AppCmd) -> Option<AppCmd> {
        let (send, wake) = (self.send.clone(), self.wake.clone());
        match cmd {
            AppCmd::FetchRepoIndex { repo_url } => self.lists.run(move || {
                let list = repo::fetch(&repo_url).map(|entries| entries.iter().map(repo_extension).collect());
                let _ = send.send(Msg::Repo(repo_url.clone(), list));
                // Its details, kept for backups that Mihon and Aniyomi can restore.
                if let Ok(text) = repo::fetch_meta(&manga_core::ui::repo_meta_url(&repo_url)) {
                    let _ = send.send(Msg::RepoMeta(repo_url, text));
                }
                wake();
            }),
            AppCmd::FetchCoverImage { cover_key, url, .. } => {
                let dir = self.covers.clone();
                self.images.run(move || {
                    let _ = send.send(cover(&dir, cover_key, &url));
                    wake();
                })
            }
            AppCmd::ClearCoverCache => {
                let dir = self.covers.clone();
                self.images.run(move || {
                    let _ = std::fs::remove_dir_all(dir);
                })
            }
            other => return Some(other),
        }
        None
    }

    pub fn poll(&self) -> Vec<Msg> {
        self.got.try_iter().collect()
    }
}

fn repo_extension(e: &repo::RepoEntry) -> RepoExtension {
    RepoExtension {
        name: e.name.clone(),
        pkg: e.pkg.clone(),
        apk: e.apk.clone(),
        lang: e.lang.clone(),
        code: e.code,
        version: e.version.clone(),
        nsfw: e.nsfw,
        repo_base_url: e.repo_base_url.clone(),
        installed_code: 0,
        installed_version: String::new(),
        source_ids: e.source_ids.clone(),
        kind: e.kind,
    }
}

/// A short, steady name for a cover's address (FNV-1a).
fn file_name(url: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    if !url.starts_with("http") {
        return Err("no address".into());
    }
    let mut resp = ureq::get(url).call().map_err(|e| e.to_string())?;
    resp.body_mut().with_config().limit(32 << 20).read_to_vec().map_err(|e| e.to_string())
}

fn decode(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("Couldn't read the picture: {e}"))?.to_rgba8();
    Ok((img.width(), img.height(), img.into_raw()))
}

/// Keeps a square RGBA picture as a small JPEG (covers are opaque).
fn save_jpeg(file: &Path, rgba: &[u8], size: u32) {
    let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut out = Vec::new();
    let r = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode(&rgb, size, size, image::ExtendedColorType::Rgb8);
    if let Err(e) = r.map_err(|e| e.to_string()).and_then(|_| std::fs::write(file, &out).map_err(|e| e.to_string())) {
        log::debug!("couldn't keep cover {}: {e}", file.display());
    }
}

/// A cover from the cache folder, or from the web and then kept there.
fn cover(dir: &Path, key: String, url: &str) -> Msg {
    let _ = std::fs::create_dir_all(dir);
    let file = dir.join(file_name(url));
    let cached = std::fs::read(&file);
    let fresh = cached.is_err();
    match cached.or_else(|_| get(url)).and_then(|b| decode(&b)) {
        Ok((w, h, rgba)) if (w, h) != (COVER_PX, COVER_PX) || fresh => {
            let sq = manga_draw::shape::fit_cover_square(&rgba, w, h, COVER_PX);
            save_jpeg(&file, &sq, COVER_PX);
            Msg::Cover { key, w: COVER_PX, h: COVER_PX, rgba: sq }
        }
        Ok((w, h, rgba)) => Msg::Cover { key, w, h, rgba },
        Err(e) => {
            log::info!("cover {url}: {e}");
            Msg::Cover { key, w: 0, h: 0, rgba: Vec::new() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        let img = image::RgbaImage::from_pixel(40, 60, image::Rgba([10, 200, 30, 255]));
        image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    /// Answers `times` requests with the picture, then stops listening.
    fn serve(times: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let body = png();
        std::thread::spawn(move || {
            for _ in 0..times {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        format!("http://{addr}/c.png")
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("holo-ios-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_cover_is_fetched_squared_and_kept_in_the_cache_folder() {
        let (d, url) = (dir("cover"), serve(1));
        let Msg::Cover { w, h, rgba, .. } = cover(&d, "k".into(), &url) else { panic!() };
        assert_eq!((w, h, rgba.len()), (COVER_PX, COVER_PX, (COVER_PX * COVER_PX * 4) as usize));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        // The server has stopped: the second answer comes from the file.
        std::thread::sleep(Duration::from_millis(100));
        let Msg::Cover { w, .. } = cover(&d, "k".into(), &url) else { panic!() };
        assert_eq!(w, COVER_PX);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_cover_that_cannot_be_had_is_reported_empty() {
        let d = dir("nocover");
        let Msg::Cover { w, h, .. } = cover(&d, "k".into(), "http://127.0.0.1:1/none.png") else { panic!() };
        assert_eq!((w, h), (0, 0));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cover_requests_go_through_the_host_and_the_cache_can_be_cleared() {
        let (d, url) = (dir("host"), serve(1));
        let paths = Paths { data: d.join("d"), caches: d.join("c"), documents: d.join("f") };
        let (tx, rx) = channel();
        let host = Host::new(&paths, Arc::new(move || {
            let _ = tx.send(());
        }));
        assert!(host.handle(AppCmd::FetchCoverImage { source_id: 1, cover_key: "k".into(), url }).is_none());
        rx.recv_timeout(Duration::from_secs(10)).expect("an answer");
        assert!(matches!(host.poll().as_slice(), [Msg::Cover { w, .. }] if *w == COVER_PX));
        assert!(paths.covers().exists());
        host.handle(AppCmd::ClearCoverCache);
        for _ in 0..100 {
            if !paths.covers().exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!paths.covers().exists());
        assert!(host.handle(AppCmd::Haptic).is_some(), "other requests are not the host's");
        let _ = std::fs::remove_dir_all(&d);
    }
}
