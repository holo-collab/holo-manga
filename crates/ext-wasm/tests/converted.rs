//! Real converted extensions, run on answers recorded from their sites (no network). The modules
//! and recordings are not part of the source: set `HOLO_WASM_TEST_DIR` to a folder holding
//! `mangadex.wasm` and `replay-mdx/`, and optionally `comichubfree.wasm` and `replay-chf/`
//! (recordings are named by a hash of method and address, as the converter's test host wrote
//! them). Without it these tests pass without doing anything.

use holo_ext_wasm::engine::{Engine, Feed, Options};
use holo_ext_wasm::index;
use holo_ext_wasm::net::{self, Net, Request, Response};
use holo_ext_wasm::vm::Limits;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn test_dir() -> Option<PathBuf> {
    std::env::var_os("HOLO_WASM_TEST_DIR").map(PathBuf::from).filter(|d| d.join("mangadex.wasm").exists())
}

/// Answers from recorded files only.
struct Replay(PathBuf);

impl Net for Replay {
    fn send(&self, req: &Request) -> Result<Response, String> {
        // The recording host's starting value (one digit short of FNV's usual one).
        let mut h: u64 = 1469598103934665603;
        for b in req.method.bytes().chain(req.url.bytes()) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        let file = self.0.join(format!("{h:016x}.bin"));
        let bytes = std::fs::read(&file).map_err(|_| {
            eprintln!("no recording {} for {} {}", file.display(), req.method, req.url);
            format!("no recording for {}", req.url)
        })?;
        net::decode_response(&bytes).ok_or_else(|| "a recording couldn't be read".into())
    }
}

fn serve(files: HashMap<String, Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { break };
            let mut buf = vec![0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let path = String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).unwrap_or("/").to_string();
            let body = files.get(&path).cloned().unwrap_or_default();
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(&body);
        }
    });
    format!("http://{addr}")
}

/// An engine with [module] installed as [pkg] through a list, as the app does it.
fn with_installed(name: &str, module: &Path, pkg: &str, replay: &Path, memory: u64) -> (Engine, PathBuf) {
    let bytes = std::fs::read(module).unwrap();
    let sha: String = Sha256::digest(&bytes).iter().map(|x| format!("{x:02x}")).collect();
    let list = format!(
        r#"{{"format":"holo-wasm-extensions","version":1,"extensions":[{{"name":"{name}","pkg":"{pkg}","version":"1","lang":"all","module":"m.wasm","sha256":"{sha}","size":{},"runtime":2}}]}}"#,
        bytes.len()
    );
    let base = serve(HashMap::from([("/index.json".to_string(), list.into_bytes()), ("/m.wasm".to_string(), bytes)]));
    let d = std::env::temp_dir().join(format!("holo-wasm-real-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let opts = Options { limits: Limits { memory, ..Limits::default() }, ask_limit: Duration::from_secs(60), ..Options::default() };
    let e = Engine::new(d.clone(), Arc::new(Replay(replay.to_path_buf())), opts);
    let url = format!("{base}/index.json");
    let entries = index::fetch(&url).unwrap().unwrap();
    e.remember(&url, &entries);
    let t = Instant::now();
    e.install(&entries[0].module, pkg).expect("installs");
    eprintln!("{name}: installed (download, check, load, sources) in {:?}", t.elapsed());
    (e, d)
}

fn english(e: &Engine) -> i64 {
    e.installed()[0].sources.iter().find(|s| s.lang == "en").expect("an English source").id
}

#[test]
fn mangadex_lists_titles_chapters_and_pages() {
    let Some(dir) = test_dir() else { return };
    let (e, d) = with_installed("MangaDex", &dir.join("mangadex.wasm"), "eu.kanade.tachiyomi.extension.all.mangadex", &dir.join("replay-mdx"), 128 << 20);
    let en = english(&e);
    let t = Instant::now();
    let (items, more) = e.feed(en, Feed::Popular, 1).unwrap();
    eprintln!("MangaDex popular: {} titles in {:?} (first command, with start-up)", items.len(), t.elapsed());
    assert!(items.len() >= 10 && more);
    assert!(items.iter().all(|i| i.url.starts_with("/manga/") && !i.title.is_empty()));
    assert!(items[0].thumbnail_url.starts_with("https://"), "{:?}", items[0]);
    let url = "/manga/de2bb316-0533-4f1a-b789-4776ef673dd4";
    let t = Instant::now();
    let title = e.details(en, url).unwrap();
    eprintln!("MangaDex details in {:?}: {}", t.elapsed(), title.title);
    assert!(!title.title.is_empty() && !title.description.is_empty());
    let t = Instant::now();
    let chapters = e.chapters(en, url).unwrap();
    eprintln!("MangaDex chapters: {} in {:?}", chapters.len(), t.elapsed());
    assert!(!chapters.is_empty());
    let t = Instant::now();
    let pages = e.pages(en, "/chapter/6b9338b8-b468-4e01-a146-1965fa01c852").unwrap();
    eprintln!("MangaDex pages: {} in {:?}", pages.len(), t.elapsed());
    assert!(pages.len() > 1);
    // MangaDex lists a path and its image server separately; its own request puts them together.
    let req = e.image_request(en, &pages[0]).unwrap();
    assert!(req.url.starts_with("https://") && req.url.ends_with(&pages[0].image_url), "{} {:?}", req.url, pages[0]);
    assert!(req.headers.iter().any(|(k, v)| k == "User-Agent" && !v.is_empty()), "{:?}", req.headers);
    let cover = e.cover_request(en, &items[0].thumbnail_url).unwrap();
    assert!(cover.headers.iter().any(|(k, _)| k == "Referer"), "{:?}", cover.headers);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn comichubfree_reads_its_pages_with_jsoup() {
    let Some(dir) = test_dir().filter(|d| d.join("comichubfree.wasm").exists()) else { return };
    let (e, d) = with_installed("ComicHubFree", &dir.join("comichubfree.wasm"), "eu.kanade.tachiyomi.extension.en.comichubfree", &dir.join("replay-chf"), 128 << 20);
    let en = english(&e);
    let (items, _) = e.feed(en, Feed::Popular, 1).unwrap();
    assert!(!items.is_empty());
    let t = Instant::now();
    // Like many extensions it leaves the title to the list (the app keeps the one it had).
    let title = e.details(en, "/comic/hellblazer").unwrap();
    assert!(!title.description.is_empty() || !title.thumbnail_url.is_empty(), "{title:?}");
    let chapters = e.chapters(en, "/comic/hellblazer").unwrap();
    eprintln!("ComicHubFree details + {} chapters in {:?}", chapters.len(), t.elapsed());
    // The most memory the test process held (Linux only).
    if let Ok(st) = std::fs::read_to_string("/proc/self/status") {
        eprintln!("{}", st.lines().find(|l| l.starts_with("VmHWM")).unwrap_or(""));
    }
    assert!(chapters.len() > 100);
    let _ = std::fs::remove_dir_all(&d);
}

/// The real runtime with less memory than it needs: an error line, and the app goes on.
#[test]
fn mangadex_with_too_little_memory_fails_cleanly() {
    let Some(dir) = test_dir() else { return };
    let (e, d) = with_installed("MangaDexSmall", &dir.join("mangadex.wasm"), "eu.kanade.tachiyomi.extension.all.mangadex", &dir.join("replay-mdx"), 10 << 20);
    let en = english(&e);
    let got = e.chapters(en, "/manga/de2bb316-0533-4f1a-b789-4776ef673dd4");
    eprintln!("MangaDex chapters with 10 MB: {:?}", got.as_ref().map(|c| c.len()));
    assert_eq!(got.unwrap_err(), "the extension ran out of memory (10 MB allowed)");
    // A later request starts it again (and fails the same way, without harm).
    assert!(e.feed(en, Feed::Popular, 1).is_err());
    let _ = std::fs::remove_dir_all(&d);
}
