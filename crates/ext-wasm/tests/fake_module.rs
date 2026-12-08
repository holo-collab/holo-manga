//! The engine with a small hand-written module in place of a converted extension. The module
//! speaks the real protocol (next_cmd, take, http, result) but knows nothing: it sends every
//! command to the web as `fake://<command>` and answers with whatever comes back, so the test's
//! network plays the extension. Two endings are its own: a command ending in `!` hits
//! `unreachable`, and one ending in `+` takes memory a megabyte at a time until refused, then
//! traps, as a runtime out of memory would.

use holo_ext_wasm::engine::{Engine, Feed, Options, PageRef};
use holo_ext_wasm::index;
use holo_ext_wasm::net::{Net, Request, Response};
use holo_ext_wasm::vm::Limits;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const OFFLINE: &str = "ERROR java.io.IOException: offline";

fn fake_module(pages: u32) -> Vec<u8> {
    let wat = format!(
        r#"(module
  (import "holo" "next_cmd" (func $next (result i32)))
  (import "holo" "take" (func $take (param i32 i32)))
  (import "holo" "result" (func $result (param i32 i32)))
  (import "holo" "http" (func $http (param i32 i32) (result i32)))
  (memory (export "memory") {pages})
  (data (i32.const 0) "GET\0afake://")
  (data (i32.const 2048) "{OFFLINE}")
  (func (export "_start")
    (local $n i32) (local $end i32) (local $r i32) (local $i i32) (local $nl i32)
    (block $done
      (loop $cmds
        (local.set $n (call $next))
        (br_if $done (i32.lt_s (local.get $n) (i32.const 0)))
        (call $take (i32.const 11) (local.get $n))
        (local.set $end (i32.add (i32.const 11) (local.get $n)))
        ;; a command ending in "!" traps
        (if (i32.eq (i32.load8_u (i32.sub (local.get $end) (i32.const 1))) (i32.const 33)) (then unreachable))
        ;; one ending in "+" takes memory until refused
        (if (i32.eq (i32.load8_u (i32.sub (local.get $end) (i32.const 1))) (i32.const 43))
          (then
            (loop $g (br_if $g (i32.ne (memory.grow (i32.const 16)) (i32.const -1))))
            unreachable))
        ;; the request: "GET\nfake://<command>\n0\n0\n"
        (i32.store8 (local.get $end) (i32.const 10))
        (i32.store8 (i32.add (local.get $end) (i32.const 1)) (i32.const 48))
        (i32.store8 (i32.add (local.get $end) (i32.const 2)) (i32.const 10))
        (i32.store8 (i32.add (local.get $end) (i32.const 3)) (i32.const 48))
        (i32.store8 (i32.add (local.get $end) (i32.const 4)) (i32.const 10))
        (local.set $r (call $http (i32.const 0) (i32.add (local.get $end) (i32.const 5))))
        (if (i32.lt_s (local.get $r) (i32.const 0))
          (then (call $result (i32.const 2048) (i32.const {offline_len})))
          (else
            (call $take (i32.const 4096) (local.get $r))
            ;; no headers: the body starts after five line ends
            (local.set $i (i32.const 4096))
            (local.set $nl (i32.const 0))
            (block $found
              (loop $scan
                (if (i32.eq (i32.load8_u (local.get $i)) (i32.const 10))
                  (then (local.set $nl (i32.add (local.get $nl) (i32.const 1)))))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br_if $found (i32.eq (local.get $nl) (i32.const 5)))
                (br $scan)))
            (call $result (local.get $i) (i32.sub (i32.add (i32.const 4096) (local.get $r)) (local.get $i)))))
        (br $cmds)))))
"#,
        offline_len = OFFLINE.len()
    );
    wat::parse_str(&wat).expect("the test module")
}

/// The extension's behaviour: answers by command.
#[derive(Default)]
struct FakeSite {
    asked: Mutex<Vec<String>>,
    offline: Mutex<bool>,
}

impl Net for FakeSite {
    fn send(&self, req: &Request) -> Result<Response, String> {
        let cmd = req.url.strip_prefix("fake://").ok_or("unexpected address")?.to_string();
        self.asked.lock().unwrap().push(cmd.clone());
        if *self.offline.lock().unwrap() {
            return Err("offline".into());
        }
        let word = cmd.split(' ').next().unwrap_or("");
        let body = match word {
            "version" => "OK\n2\n".to_string(),
            "sources" => "OK\n77\ten\tFake\ttrue\thttps://fake.example\n78\tja\tFake\tfalse\thttps://fake.example\n".to_string(),
            "popular" => "time_total_ms\t1\nOK\nhasNextPage\ttrue\n/t/1\tFirst\thttps://fake.example/c/1.jpg\n/t/2\tSecond\t\n".to_string(),
            "details" => "OK\ntitle\tFirst\nauthor\tSomeone\nstatus\t1\ndescription\ttwo\\nlines\n".to_string(),
            "chapters" => (1..=300).rev().map(|i| format!("/c/{i}\tChapter {i}\t{i}.0\t1700000000000\tTeam\n")).fold("OK\n".to_string(), |a, l| a + &l),
            "pages" => "OK\n0\t\thttps://fake.example/p/0.jpg\n1\t\thttps://fake.example/p/1.jpg\n".to_string(),
            "image" => "OK\nurl\thttps://fake.example/p/0.jpg\nheader\tReferer\thttps://fake.example/\n".to_string(),
            "cover" => "OK\nurl\thttps://fake.example/c/1.jpg\nheader\tReferer\thttps://fake.example/\n".to_string(),
            _ => "ERROR java.lang.IllegalStateException: unknown command\n".to_string(),
        };
        Ok(Response { status: 200, reason: "OK".into(), headers: vec![], body: body.into_bytes(), sent_ms: 0, received_ms: 0 })
    }
}

/// Serves [files] by path over local HTTP for as long as the test runs.
fn serve(files: HashMap<String, Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { break };
            let mut buf = vec![0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = head.split(' ').nth(1).unwrap_or("/").to_string();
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

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn list_json(entries: &[(&str, &str, &[u8])]) -> Vec<u8> {
    let ext: Vec<String> = entries
        .iter()
        .map(|(pkg, file, bytes)| {
            format!(
                r#"{{"name":"Fake","pkg":"{pkg}","version":"1.0.1","code":3,"lang":"all","module":"{file}","sha256":"{}","size":{},"runtime":2,"sources":[{{"id":"77","name":"Fake","lang":"en"}}]}}"#,
                sha(bytes),
                bytes.len()
            )
        })
        .collect();
    format!(r#"{{"format":"holo-wasm-extensions","version":1,"name":"Test","extensions":[{}]}}"#, ext.join(",")).into_bytes()
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("holo-wasm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn engine(d: &PathBuf, site: Arc<FakeSite>, memory: u64) -> Engine {
    let opts = Options { limits: Limits { memory, ..Limits::default() }, ask_limit: Duration::from_secs(20), ..Options::default() };
    Engine::new(d.clone(), site, opts)
}

/// Reads the list, installs the one extension in it; returns the engine.
fn installed(name: &str, site: Arc<FakeSite>, memory: u64, module: Vec<u8>) -> (Engine, PathBuf) {
    let d = dir(name);
    let mut files = HashMap::new();
    files.insert("/list/index.json".to_string(), list_json(&[("test.fake", "fake.wasm", &module)]));
    files.insert("/list/fake.wasm".to_string(), module);
    let base = serve(files);
    let e = engine(&d, site, memory);
    let url = format!("{base}/list/index.json");
    let entries = index::fetch(&url).unwrap().expect("a list of converted extensions");
    e.remember(&url, &entries);
    let got = e.install(&entries[0].module, "test.fake").expect("installed");
    assert_eq!(got.sources.iter().map(|s| (s.id, s.lang.as_str(), s.latest)).collect::<Vec<_>>(), vec![(77, "en", true), (78, "ja", false)]);
    (e, d)
}

#[test]
fn a_module_installs_from_a_list_and_answers_every_screen() {
    let site = Arc::new(FakeSite::default());
    let (e, d) = installed("all", site.clone(), 64 << 20, fake_module(2));
    assert_eq!(e.installed().len(), 1);
    assert_eq!(e.running_count(), 0, "installing checked it with a copy of its own");

    let (items, more) = e.feed(77, Feed::Popular, 1).unwrap();
    assert!(more);
    assert_eq!((items[0].url.as_str(), items[0].title.as_str(), items[0].thumbnail_url.as_str()), ("/t/1", "First", "https://fake.example/c/1.jpg"));
    let t = e.details(77, "/t/1").unwrap();
    assert_eq!((t.title.as_str(), t.author.as_str(), t.status, t.description.as_str()), ("First", "Someone", 1, "two\nlines"));
    let ch = e.chapters(77, "/t/1").unwrap();
    assert_eq!((ch.len(), ch[0].number, ch[0].date), (300, 300.0, 1700000000000));
    let pages = e.pages(77, &ch[0].url).unwrap();
    assert_eq!(pages.len(), 2);
    let req = e.image_request(78, &pages[0]).unwrap();
    assert_eq!(req.url, "https://fake.example/p/0.jpg");
    assert_eq!(req.headers, vec![("Referer".to_string(), "https://fake.example/".to_string())]);
    assert!(e.cover_request(77, "https://fake.example/c/1.jpg").is_ok());
    assert_eq!(e.running_count(), 1, "one instance serves both languages");

    // The language goes with each command.
    let asked = site.asked.lock().unwrap().clone();
    assert!(asked.contains(&"popular en 1".to_string()), "{asked:?}");
    assert!(asked.contains(&"image ja 0\t\thttps://fake.example/p/0.jpg".to_string()), "{asked:?}");

    // An error from the extension is an answer, not the end of it.
    *site.offline.lock().unwrap() = true;
    assert_eq!(e.feed(77, Feed::Latest, 2).unwrap_err(), "offline");
    *site.offline.lock().unwrap() = false;
    assert!(e.feed(77, Feed::Search("a b"), 1).is_err(), "unknown to this fake: an error line");
    assert!(e.details(77, "/t/1").is_ok());

    e.remove("test.fake").unwrap();
    assert!(e.installed().is_empty());
    assert_eq!(std::fs::read_dir(&d).unwrap().flatten().filter(|f| f.file_name() != "lists.json").count(), 0, "nothing of it is left");
    assert_eq!(e.feed(77, Feed::Popular, 1).unwrap_err(), "this source's extension isn't installed");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_trap_is_an_error_and_the_next_request_starts_a_fresh_module() {
    let site = Arc::new(FakeSite::default());
    let (e, d) = installed("trap", site.clone(), 64 << 20, fake_module(2));
    assert!(e.feed(77, Feed::Popular, 1).is_ok());
    let err = e.details(77, "/t/boom!").unwrap_err();
    assert_eq!(err, "the extension stopped (unreachable)");
    assert_eq!(e.running_count(), 0, "the stopped one is let go");
    assert!(e.feed(77, Feed::Popular, 1).is_ok(), "a fresh module answers");
    assert_eq!(e.running_count(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_module_that_wants_more_memory_than_allowed_fails_cleanly() {
    let site = Arc::new(FakeSite::default());
    let (e, d) = installed("grow", site, 8 << 20, fake_module(2));
    let err = e.details(77, "/t/more+").unwrap_err();
    assert_eq!(err, "the extension ran out of memory (8 MB allowed)");
    assert!(e.feed(77, Feed::Popular, 1).is_ok(), "and the next request works");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn commands_waiting_behind_a_trap_fail_with_its_reason() {
    use holo_ext_wasm::instance::{Code, Instance, Prefs, Setup};
    let setup = Setup {
        name: "fake".into(),
        code: Arc::new(Code::Owned(fake_module(2))),
        limits: Limits::default(),
        net: Arc::new(FakeSite::default()),
        prefs: Prefs::default(),
        thread_stack: 16 << 20,
        max_sleep: Duration::from_secs(1),
    };
    let inst = Instance::start(setup).unwrap();
    assert_eq!(inst.ask("version", Duration::from_secs(20)).unwrap(), "2\n");
    assert_eq!(inst.ask("boom!", Duration::from_secs(20)).unwrap_err(), "the extension stopped (unreachable)");
    assert!(!inst.alive());
    assert_eq!(inst.ask("version", Duration::from_secs(5)).unwrap_err(), "the extension stopped (unreachable)");
}

#[test]
fn a_module_bigger_than_the_limit_from_the_start_does_not_start() {
    let site = Arc::new(FakeSite::default());
    let d = dir("big");
    let module = fake_module(200); // 12.5 MB to begin with
    let mut files = HashMap::new();
    files.insert("/index.json".to_string(), list_json(&[("test.big", "big.wasm", &module)]));
    files.insert("/big.wasm".to_string(), module);
    let base = serve(files);
    let e = engine(&d, site, 8 << 20);
    let url = format!("{base}/index.json");
    let entries = index::fetch(&url).unwrap().unwrap();
    e.remember(&url, &entries);
    let err = e.install(&entries[0].module, "test.big").unwrap_err();
    assert!(err.contains("couldn't start") && err.contains("memory limit"), "{err}");
    assert!(e.installed().is_empty(), "nothing was installed");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_download_that_does_not_match_the_list_is_not_installed() {
    let d = dir("sha");
    let module = fake_module(2);
    let mut other = module.clone();
    other.push(0);
    let mut files = HashMap::new();
    files.insert("/index.json".to_string(), list_json(&[("test.sha", "m.wasm", &module), ("test.size", "s.wasm", &module)]));
    let mut flipped = module.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    files.insert("/m.wasm".to_string(), flipped);
    files.insert("/s.wasm".to_string(), other);
    let base = serve(files);
    let e = engine(&d, Arc::new(FakeSite::default()), 64 << 20);
    let url = format!("{base}/index.json");
    let entries = index::fetch(&url).unwrap().unwrap();
    e.remember(&url, &entries);
    assert_eq!(e.install(&entries[0].module, "test.sha").unwrap_err(), "the download doesn't match the list's checksum");
    assert_eq!(e.install(&entries[1].module, "test.size").unwrap_err(), "the download is bigger than the list says");
    assert!(e.install("http://elsewhere/x.wasm", "test.sha").is_err(), "only what a list named");
    assert!(e.installed().is_empty());
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "only the kept lists: {:?}", std::fs::read_dir(&d).unwrap().flatten().map(|f| f.file_name()).collect::<Vec<_>>());
    // A list read before is still known after a restart.
    let again = engine(&d, Arc::new(FakeSite::default()), 64 << 20);
    assert!(again.entry_for(&entries[0].module).is_some());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_mihon_repo_list_is_not_taken_for_one() {
    let mut files = HashMap::new();
    files.insert("/index.min.json".to_string(), br#"[{"name":"Tachiyomi: X","pkg":"x","apk":"x.apk","lang":"en","code":1,"version":"1.0","nsfw":0}]"#.to_vec());
    let base = serve(files);
    assert_eq!(index::fetch(&format!("{base}/index.min.json")).unwrap(), None);
    let _ = PageRef::default();
}
