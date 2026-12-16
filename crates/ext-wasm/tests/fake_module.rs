//! The engine with a small hand-written module in place of a converted extension (see
//! `holo_ext_wasm::testing`): the test's network plays the extension.

use holo_ext_wasm::engine::{Engine, Feed, Options, PageRef};
use holo_ext_wasm::index;
use holo_ext_wasm::js::quickjs::QuickJsEngine;
use holo_ext_wasm::net::{Net, Request, Response};
use holo_ext_wasm::vm::Limits;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn fake_module(initial_mb: u32) -> Vec<u8> {
    holo_ext_wasm::testing::fake_module_js(initial_mb).into_bytes()
}

/// One filter of every kind the app knows, as a module is asked to give them.
const FILTERS: &str = r#"[{"type":"header","name":"Pick"},{"type":"separator","name":""},{"type":"text","name":"Author","state":""},{"type":"checkbox","name":"Safe","state":true},{"type":"tristate","name":"Action","state":0},{"type":"select","name":"Status","values":["Any","Ongoing"],"state":0},{"type":"sort","name":"Order","values":["Title","Updated"],"index":null,"ascending":false},{"type":"group","name":"Genres","filters":[{"type":"tristate","name":"Drama","state":0}]}]"#;

/// An extension's preference screen with one row of every kind.
const SETTINGS: &str = r#"[{"kind":"group","title":"Images"},{"kind":"switch","key":"data_saver","title":"Data saver","summary":"","enabled":true,"value":false},{"kind":"list","key":"quality","title":"Quality","summary":"High","enabled":true,"value":"high","entries":["High","Low"],"values":["high","low"]},{"kind":"text","key":"user","title":"Name","summary":"","enabled":true,"value":""},{"kind":"multi","key":"langs","title":"Languages","summary":"","enabled":true,"value":["en"],"entries":["English","Japanese"],"values":["en","ja"]}]"#;

/// An episode's servers: one with its videos listed, one that lists them when asked.
const VIDEOS: &str = r#"[{"name":"Direct","token":"h|0","lazy":false,"videos":[{"token":"v|0","title":"1080p","url":"https://fake.example/a.mp4","preferred":true,"headers":{"Referer":"https://fake.example/"},"subtitles":[{"url":"https://fake.example/en.vtt","lang":"en"}],"audio":[]}]},{"name":"Later","token":"h|1","lazy":true,"videos":[]}]"#;

/// The extension's behaviour: answers by command.
#[derive(Default)]
struct FakeSite {
    asked: Mutex<Vec<String>>,
    offline: Mutex<bool>,
    /// Answers as a module of the older command set does.
    unknown: Mutex<bool>,
    /// Its sources are anime ones.
    anime: Mutex<bool>,
    /// Responds to details2/chapters2/episodes2 with echoed title when true.
    v2_titles: Mutex<bool>,
}

impl Net for FakeSite {
    fn send(&self, req: &Request) -> Result<Response, String> {
        let cmd = req.url.strip_prefix("fake://").ok_or("unexpected address")?.to_string();
        self.asked.lock().unwrap().push(cmd.clone());
        if *self.offline.lock().unwrap() {
            return Err("offline".into());
        }
        let word = cmd.split(' ').next().unwrap_or("");
        let v2 = *self.v2_titles.lock().unwrap();
        let body = match word {
            "version" => "OK\n2\n".to_string(),
            "sources" if *self.anime.lock().unwrap() => "OK\n77\ten\tFake\ttrue\thttps://fake.example\tfalse\tanime\n78\tja\tFake\tfalse\thttps://fake.example\tfalse\tanime\n".to_string(),
            "sources" => "OK\n77\ten\tFake\ttrue\thttps://fake.example\n78\tja\tFake\tfalse\thttps://fake.example\n".to_string(),
            "weburl" if v2 => {
                let url = cmd.splitn(3, ' ').nth(2).unwrap_or("").split('\t').next().unwrap_or("");
                format!("OK\nurl\thttps://fake.example/manga/{url}\n")
            }
            "details2" if v2 => {
                let title = cmd.split('\t').nth(1).unwrap_or("");
                format!("OK\ntitle\tEcho:{title}\nauthor\tSomeone\nstatus\t1\ndescription\ttwo\\nlines\n")
            }
            "chapters2" if v2 && !*self.anime.lock().unwrap() => {
                let title = cmd.split('\t').nth(1).unwrap_or("");
                format!("OK\n/c/1\t{title}\t1.0\t1700000000000\tTeam\n")
            }
            "episodes2" if v2 && *self.anime.lock().unwrap() => {
                let title = cmd.split('\t').nth(1).unwrap_or("");
                format!("OK\n/ep/1\t{title}\t1.0\t1700000000000\t\n")
            }
            "details2" | "chapters2" | "episodes2" => "OK\nunknown command\n".to_string(),
            "episodes" if !*self.anime.lock().unwrap() => "ERROR java.lang.IllegalStateException: unknown command\n".to_string(),
            "episodes" => "OK\n/ep/2\tEpisode 2\t2.0\t1700000000000\t\n/ep/1\tEpisode 1\t1.0\t1700000000000\t\n".to_string(),
            "videos" | "hoster" | "resolve" if *self.unknown.lock().unwrap() => "ERROR java.lang.IllegalStateException: unknown command\n".to_string(),
            "videos" => format!("OK\n{VIDEOS}\n"),
            "hoster" => "OK\n[{\"token\":\"v|1\",\"title\":\"720p\",\"url\":\"\"}]\n".to_string(),
            "resolve" => "OK\n{\"token\":\"v|1\",\"title\":\"720p\",\"url\":\"https://fake.example/v.mp4\",\"headers\":{\"Referer\":\"https://fake.example/\"}}\n".to_string(),
            "popular" => "time_total_ms\t1\nOK\nhasNextPage\ttrue\n/t/1\tFirst\thttps://fake.example/c/1.jpg\n/t/2\tSecond\t\n".to_string(),
            "details" => "OK\ntitle\tFirst\nauthor\tSomeone\nstatus\t1\ndescription\ttwo\\nlines\n".to_string(),
            "chapters" => (1..=300).rev().map(|i| format!("/c/{i}\tChapter {i}\t{i}.0\t1700000000000\tTeam\n")).fold("OK\n".to_string(), |a, l| a + &l),
            "pages" => "OK\n0\t\thttps://fake.example/p/0.jpg\n1\t\thttps://fake.example/p/1.jpg\n".to_string(),
            "image" => "OK\nurl\thttps://fake.example/p/0.jpg\nheader\tReferer\thttps://fake.example/\n".to_string(),
            "cover" => "OK\nurl\thttps://fake.example/c/1.jpg\nheader\tReferer\thttps://fake.example/\n".to_string(),
            "search" => "OK\nhasNextPage\tfalse\n/t/9\tFound\t\n".to_string(),
            // The older command set listed the filters' names only, and knew no settings.
            "filters" if *self.unknown.lock().unwrap() => "OK\nGenres\nStatus\n".to_string(),
            "filters" => format!("OK\n{}\n", FILTERS),
            "settings" | "setsetting" if *self.unknown.lock().unwrap() => "ERROR java.lang.IllegalStateException: unknown command\n".to_string(),
            "settings" => format!("OK\n{}\n", SETTINGS),
            "setsetting" => "OK\n".to_string(),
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
                r#"{{"name":"Fake","pkg":"{pkg}","version":"1.0.1","code":3,"lang":"all","module":"{file}","sha256":"{}","size":{},"runtime":2,"build":"jsc","sources":[{{"id":"77","name":"Fake","lang":"en"}}]}}"#,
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
    Engine::new(d.clone(), site, opts).with_js_module(Arc::new(QuickJsEngine))
}

/// Reads the list, installs the one extension in it; returns the engine.
fn installed(name: &str, site: Arc<FakeSite>, memory: u64, module: Vec<u8>) -> (Engine, PathBuf) {
    let d = dir(name);
    let mut files = HashMap::new();
    files.insert("/list/index.json".to_string(), list_json(&[("test.fake", "fake.js", &module)]));
    files.insert("/list/fake.js".to_string(), module);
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
    let (e, d) = installed("all", site.clone(), 64 << 20, fake_module(0));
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
    assert_eq!(e.feed(77, Feed::Search("a b"), 1).unwrap().0[0].title, "Found");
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
    let (e, d) = installed("trap", site.clone(), 64 << 20, fake_module(0));
    assert!(e.feed(77, Feed::Popular, 1).is_ok());
    let err = e.details(77, "/t/boom!").unwrap_err();
    assert!(err.contains("unreachable"), "{err}");
    assert_eq!(e.running_count(), 0, "the stopped one is let go");
    assert!(e.feed(77, Feed::Popular, 1).is_ok(), "a fresh module answers");
    assert_eq!(e.running_count(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_module_that_wants_more_memory_than_allowed_fails_cleanly() {
    let site = Arc::new(FakeSite::default());
    let (e, d) = installed("grow", site, 8 << 20, fake_module(0));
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
        code: Arc::new(Code::Owned(fake_module(0))),
        limits: Limits::default(),
        net: Arc::new(FakeSite::default()),
        prefs: Prefs::default(),
        thread_stack: 16 << 20,
        max_sleep: Duration::from_secs(1),
        js: None,
        js_limits: Default::default(),
        js_module: Some(Arc::new(QuickJsEngine)),
    };
    let inst = Instance::start(setup).unwrap();
    assert_eq!(inst.ask("version", Duration::from_secs(20)).unwrap(), "2\n");
    let err = inst.ask("boom!", Duration::from_secs(20)).unwrap_err();
    assert!(err.contains("unreachable"), "{err}");
    assert!(!inst.alive());
    assert!(inst.ask("version", Duration::from_secs(5)).unwrap_err().contains("unreachable"));
}

fn instance_with(limits: Limits) -> holo_ext_wasm::instance::Instance {
    use holo_ext_wasm::instance::{Code, Instance, Prefs, Setup};
    Instance::start(Setup {
        name: "fake".into(),
        code: Arc::new(Code::Owned(fake_module(0))),
        limits,
        net: Arc::new(FakeSite::default()),
        prefs: Prefs::default(),
        thread_stack: 16 << 20,
        max_sleep: Duration::from_secs(1),
        js: None,
        js_limits: Default::default(),
        js_module: Some(Arc::new(QuickJsEngine)),
    })
    .unwrap()
}

fn finishes_within(inst: &holo_ext_wasm::instance::Instance, secs: u64) -> bool {
    let t = std::time::Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if inst.finished() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    inst.finished()
}

#[test]
fn a_module_that_never_stops_is_stopped_by_its_work_limit() {
    let inst = instance_with(Limits { gas: 40_000_000_000, ..Limits::default() });
    assert_eq!(inst.ask("version", Duration::from_secs(20)).unwrap(), "2\n");
    let t = std::time::Instant::now();
    // The caller would wait this long; the limit must end the loop well before.
    let err = inst.ask("spin~", Duration::from_secs(30)).unwrap_err();
    assert_eq!(err, "the extension worked for too long");
    assert!(t.elapsed() < Duration::from_secs(25), "stopped by the limit, not by the wait: {:?}", t.elapsed());
    assert!(!inst.alive());
    assert!(finishes_within(&inst, 5), "its thread is gone");
}

#[test]
fn a_command_given_up_on_does_not_leave_its_module_running() {
    // This one asks the app for something over and over, never stopping by itself.
    let inst = instance_with(Limits::default());
    assert_eq!(inst.ask("version", Duration::from_secs(20)).unwrap(), "2\n");
    let err = inst.ask("again@", Duration::from_secs(1)).unwrap_err();
    assert!(err.starts_with("the extension didn't answer"), "{err}");
    assert!(!inst.alive(), "an instance whose command was given up on is not used again");
    assert!(finishes_within(&inst, 5), "its thread ended at its next call to the app instead of running on");
}

#[test]
fn a_module_bigger_than_the_limit_from_the_start_does_not_start() {
    let site = Arc::new(FakeSite::default());
    let d = dir("big");
    let module = fake_module(16); // exceeds the 8 MB limit right away
    let mut files = HashMap::new();
    files.insert("/index.json".to_string(), list_json(&[("test.big", "big.js", &module)]));
    files.insert("/big.js".to_string(), module);
    let base = serve(files);
    let e = engine(&d, site, 8 << 20);
    let url = format!("{base}/index.json");
    let entries = index::fetch(&url).unwrap().unwrap();
    e.remember(&url, &entries);
    let err = e.install(&entries[0].module, "test.big").unwrap_err();
    assert!(err.contains("out of memory") || err.contains("couldn't start"), "{err}");
    assert!(e.installed().is_empty(), "nothing was installed");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_download_that_does_not_match_the_list_is_not_installed() {
    let d = dir("sha");
    let module = fake_module(0);
    let mut other = module.clone();
    other.push(0);
    let mut files = HashMap::new();
    files.insert("/index.json".to_string(), list_json(&[("test.sha", "m.js", &module), ("test.size", "s.js", &module)]));
    let mut flipped = module.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    files.insert("/m.js".to_string(), flipped);
    files.insert("/s.js".to_string(), other);
    let base = serve(files);
    let e = engine(&d, Arc::new(FakeSite::default()), 64 << 20);
    let url = format!("{base}/index.json");
    let entries = index::fetch(&url).unwrap().unwrap();
    e.remember(&url, &entries);
    assert_eq!(e.install(&entries[0].module, "test.sha").unwrap_err(), "the download doesn't match the list's checksum");
    assert_eq!(e.install(&entries[1].module, "test.size").unwrap_err(), "the download is bigger than the list says");
    assert!(e.install("http://elsewhere/x.js", "test.sha").is_err(), "only what a list named");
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

#[test]
fn filters_and_settings_go_through_the_module_in_the_agreed_shape() {
    let site = Arc::new(FakeSite::default());
    let (e, d) = installed("filters", site.clone(), 64 << 20, fake_module(0));
    let filters = e.filters(77).unwrap();
    let v: serde_json::Value = serde_json::from_str(&filters).unwrap();
    let kinds: Vec<&str> = v.as_array().unwrap().iter().map(|f| f["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["header", "separator", "text", "checkbox", "tristate", "select", "sort", "group"]);

    // The list comes back with the person's states, in a search; tabs and line ends in the query never split the line.
    let mut sent = v.clone();
    sent[4]["state"] = 1.into();
    let (items, _) = e.feed(77, Feed::Filtered("one\ttwo", &sent.to_string()), 2).unwrap();
    assert_eq!(items[0].url, "/t/9");
    let asked = site.asked.lock().unwrap().clone();
    let search = asked.iter().rev().find(|c| c.starts_with("search en 2\t")).expect("a search with its page");
    let parts: Vec<&str> = search.splitn(3, '\t').collect();
    assert_eq!(parts[1], "one two");
    assert_eq!(serde_json::from_str::<serde_json::Value>(parts[2]).unwrap()[4]["state"], 1);
    // No filters set: the plain search line.
    e.feed(77, Feed::Filtered("q", ""), 1).unwrap();
    assert!(site.asked.lock().unwrap().contains(&"search en 1\tq".to_string()));

    let rows: serde_json::Value = serde_json::from_str(&e.settings(77).unwrap()).unwrap();
    let kinds: Vec<&str> = rows.as_array().unwrap().iter().map(|f| f["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["group", "switch", "list", "text", "multi"]);
    e.set_setting(77, "langs", "[\"en\",\"ja\"]").unwrap();
    assert!(site.asked.lock().unwrap().contains(&"setsetting en langs\t[\"en\",\"ja\"]".to_string()));

    // A module that does not know the commands (or answers something else) gives no filters and no settings.
    *site.unknown.lock().unwrap() = true;
    assert_eq!(e.filters(77).unwrap(), "[]");
    assert!(e.settings(77).is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn an_anime_source_lists_episodes_servers_and_videos_through_its_module() {
    let site = Arc::new(FakeSite::default());
    *site.anime.lock().unwrap() = true;
    let d = dir("anime");
    let module = fake_module(0);
    let mut files = HashMap::new();
    files.insert("/list/index.json".to_string(), list_json(&[("test.fake", "fake.js", &module)]));
    files.insert("/list/fake.js".to_string(), module);
    let base = serve(files);
    let e = engine(&d, site.clone(), 64 << 20);
    let url = format!("{base}/list/index.json");
    let entries = index::fetch(&url).unwrap().expect("a list");
    e.remember(&url, &entries);
    let got = e.install(&entries[0].module, "test.fake").expect("installed");
    assert!(got.sources.iter().all(|s| s.anime), "the module said its sources are anime ones: {:?}", got.sources);
    assert!(e.is_anime(77) && !e.is_anime(5));

    // The episode list is asked for by its own word, and read like a chapter list.
    let eps = e.chapters(77, "/a/1").unwrap();
    assert_eq!(eps.iter().map(|c| (c.url.as_str(), c.name.as_str(), c.number)).collect::<Vec<_>>(), vec![("/ep/2", "Episode 2", 2.0), ("/ep/1", "Episode 1", 1.0)]);
    // The servers of an episode come back as the module's own JSON, the lazy server's videos and a video's address as further asks.
    let servers: serde_json::Value = serde_json::from_str(&e.videos(77, "/ep/1").unwrap()).unwrap();
    assert_eq!(servers[0]["videos"][0]["url"], "https://fake.example/a.mp4");
    assert_eq!(servers[1]["lazy"], true);
    let later: serde_json::Value = serde_json::from_str(&e.hoster(77, "h|1").unwrap()).unwrap();
    assert_eq!(later[0]["token"], "v|1");
    let video: serde_json::Value = serde_json::from_str(&e.resolve(77, "v|1").unwrap()).unwrap();
    assert_eq!((video["url"].as_str(), video["headers"]["Referer"].as_str()), (Some("https://fake.example/v.mp4"), Some("https://fake.example/")));
    let asked = site.asked.lock().unwrap().clone();
    for want in ["episodes en /a/1", "videos en /ep/1", "hoster en h|1", "resolve en v|1"] {
        assert!(asked.contains(&want.to_string()), "{want} in {asked:?}");
    }
    assert!(!asked.iter().any(|a| a.starts_with("chapters")), "an anime source is never asked for chapters: {asked:?}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_manga_source_is_asked_for_chapters_and_an_older_module_has_no_videos() {
    let site = Arc::new(FakeSite::default());
    let (e, d) = installed("notanime", site.clone(), 64 << 20, fake_module(0));
    assert!(!e.is_anime(77));
    assert_eq!(e.chapters(77, "/t/1").unwrap().len(), 300);
    assert!(site.asked.lock().unwrap().iter().all(|a| !a.starts_with("episodes")));
    *site.unknown.lock().unwrap() = true;
    // A module of the older set answers an error for the anime commands: it is an error, not an empty list.
    for got in [e.videos(77, "/ep/1"), e.hoster(77, "h|1"), e.resolve(77, "v|1")] {
        assert!(got.unwrap_err().contains("unknown command"));
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn details_and_chapters_pass_title_via_v2_and_fall_back_on_unknown_command() {
    let site = Arc::new(FakeSite::default());
    let (e, d) = installed("titles-fallback", site.clone(), 64 << 20, fake_module(0));
    // Old module returns "unknown command" for details2/chapters2 -> seamlessly falls back to v4 commands.
    let t = e.details_with_title(77, "/t/1", "My Manga").unwrap();
    assert_eq!(t.title, "First");
    assert_eq!(e.chapters_with_title(77, "/t/1", "My Manga").unwrap().len(), 300);
    let asked = site.asked.lock().unwrap().clone();
    assert!(asked.contains(&"details2 en /t/1\tMy Manga".to_string()), "{asked:?}");
    assert!(asked.contains(&"details en /t/1".to_string()), "{asked:?}");
    assert!(asked.contains(&"chapters2 en /t/1\tMy Manga".to_string()), "{asked:?}");
    assert!(asked.contains(&"chapters en /t/1".to_string()), "{asked:?}");

    // New manga module supporting details2/chapters2 receives the title directly without fallback.
    site.asked.lock().unwrap().clear();
    *site.v2_titles.lock().unwrap() = true;
    assert_eq!(e.details_with_title(77, "/t/1", "My Manga").unwrap().title, "Echo:My Manga");
    assert_eq!(e.chapters_with_title(77, "/t/1", "My Manga").unwrap()[0].name, "My Manga");
    let asked = site.asked.lock().unwrap().clone();
    assert!(!asked.iter().any(|a| a.starts_with("chapters ") || a.starts_with("details ")), "{asked:?}");
    let _ = std::fs::remove_dir_all(&d);

    // New anime module supporting details2/episodes2 receives the title directly without fallback.
    let anime_site = Arc::new(FakeSite::default());
    *anime_site.anime.lock().unwrap() = true;
    *anime_site.v2_titles.lock().unwrap() = true;
    let (ae, ad) = installed("titles-anime", anime_site.clone(), 64 << 20, fake_module(0));
    assert_eq!(ae.details_with_title(77, "/a/6863", "Aristocrat S3").unwrap().title, "Echo:Aristocrat S3");
    assert_eq!(ae.chapters_with_title(77, "/a/6863", "Aristocrat S3").unwrap()[0].name, "Aristocrat S3");
    let asked = anime_site.asked.lock().unwrap().clone();
    assert!(asked.contains(&"episodes2 en /a/6863\tAristocrat S3".to_string()), "{asked:?}");
    assert!(!asked.iter().any(|a| a.starts_with("episodes ") || a.starts_with("details ")), "{asked:?}");
    let _ = std::fs::remove_dir_all(&ad);
}

fn entry_of(pkg: &str, module_url: &str, bytes: &[u8]) -> index::Entry {
    let json = format!(
        r#"{{"name":"Fake","pkg":"{pkg}","version":"1","lang":"all","module":"{module_url}","sha256":"{}","size":{},"runtime":2,"build":"jsc"}}"#,
        sha(bytes),
        bytes.len()
    );
    serde_json::from_str(&json).unwrap()
}

#[test]
fn a_module_or_list_on_plain_http_is_refused_before_anything_is_sent() {
    use holo_ext_wasm::store::Store;
    let d = dir("http");
    let store = Store::new(&d);
    let module = fake_module(0);
    // Not a local address: no request is made at all, and the reason says why.
    let err = store.download(&entry_of("test.http", "http://example.invalid/m.js", &module)).unwrap_err();
    assert!(err.contains("https"), "{err}");
    let err = index::fetch("http://example.invalid/index.json").unwrap_err();
    assert!(err.contains("https"), "{err}");
    // The address's own tricks do not pass for a local one.
    let err = store.download(&entry_of("test.http", "http://127.0.0.1@example.invalid/m.js", &module)).unwrap_err();
    assert!(err.contains("https"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn two_downloads_of_one_package_do_not_share_a_partial_file() {
    use holo_ext_wasm::store::Store;
    let d = dir("part");
    let store = Store::new(&d);
    let module = fake_module(0);
    let base = serve(HashMap::from([("/m.js".to_string(), module.clone())]));
    let e = entry_of("test.part", &format!("{base}/m.js"), &module);
    let (a, b) = (store.download(&e).unwrap(), store.download(&e).unwrap());
    assert_ne!(a, b, "each install has its own file to write");
    assert_eq!(std::fs::read(&a).unwrap(), module);
    assert_eq!(std::fs::read(&b).unwrap(), module);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn package_names_that_would_share_a_file_are_refused() {
    use holo_ext_wasm::store::{Description, Store};
    let d = dir("names");
    let store = Store::new(&d);
    let module = fake_module(0);
    let base = serve(HashMap::from([("/m.js".to_string(), module.clone())]));
    let url = format!("{base}/m.js");
    // A name with characters a file name cannot hold would be turned into others: "a/b" and "a_b" would meet.
    let err = store.download(&entry_of("a/b", &url, &module)).unwrap_err();
    assert!(err.contains("package name"), "{err}");
    assert!(store.download(&entry_of("", &url, &module)).is_err());
    // A name that differs from an installed one only in capitals is the same file on a phone.
    let first = entry_of("Test.Names", &url, &module);
    let part = store.download(&first).unwrap();
    store.put(&part, &Description::from_entry(&first, vec![])).unwrap();
    let err = store.download(&entry_of("test.names", &url, &module)).unwrap_err();
    assert!(err.contains("package name"), "{err}");
    assert!(store.download(&first).is_ok(), "the same package again is an update");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn memory_cap_evicts_oldest_idle_modules() {
    use holo_ext_wasm::net::{Net, Request, Response};
    struct MultiNet {
        inner: FakeSite,
        next_id: std::sync::atomic::AtomicI64,
    }
    impl Net for MultiNet {
        fn send(&self, req: &Request) -> Result<Response, String> {
            let mut r = self.inner.send(req)?;
            if req.url == "fake://sources" {
                let id = self.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                r.body = format!("OK\n{id}\ten\tFake\ttrue\thttps://fake.example\n").into_bytes();
            }
            Ok(r)
        }
    }
    let d = dir("cap");
    let module = fake_module(0);
    let list = format!(
        r#"{{"format":"holo-wasm-extensions","version":1,"extensions":[{{"name":"F1","pkg":"test.cap1","version":"1.0","code":1,"lang":"all","module":"m1.js","sha256":"{}","size":{},"runtime":2,"build":"jsc"}},{{"name":"F2","pkg":"test.cap2","version":"1.0","code":1,"lang":"all","module":"m2.js","sha256":"{}","size":{},"runtime":2,"build":"jsc"}},{{"name":"F3","pkg":"test.cap3","version":"1.0","code":1,"lang":"all","module":"m3.js","sha256":"{}","size":{},"runtime":2,"build":"jsc"}}]}}"#,
        sha(&module), module.len(), sha(&module), module.len(), sha(&module), module.len(),
    );
    let base = serve(HashMap::from([
        ("/index.json".to_string(), list.into_bytes()),
        ("/m1.js".to_string(), module.clone()),
        ("/m2.js".to_string(), module.clone()),
        ("/m3.js".to_string(), module.clone()),
    ]));
    let opts = Options { max_running: Some(2), ..Options::default() };
    let net = Arc::new(MultiNet { inner: FakeSite::default(), next_id: std::sync::atomic::AtomicI64::new(101) });
    let e = Engine::new(&d, net, opts).with_js_module(Arc::new(QuickJsEngine));
    let entries = holo_ext_wasm::index::fetch(&format!("{base}/index.json")).unwrap().unwrap();
    e.remember(&format!("{base}/index.json"), &entries);
    for entry in &entries {
        e.install(&entry.module, &entry.pkg).unwrap();
    }
    assert_eq!(e.running_count(), 0);
    // Asking 3 different modules keeps at most 2 resident, and every module still answers afterwards.
    for id in [101i64, 102, 103, 101] {
        e.feed(id, Feed::Popular, 1).unwrap();
        assert!(e.running_count() <= 2, "running_count={}", e.running_count());
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn jsc_modules_require_a_runner_and_refuse_retired_wasm() {
    use flate2::{Compression, write::GzEncoder};
    use holo_ext_wasm::vm::{Ended, Imports, JsModuleRunner};
    use std::io::Write;

    struct FakeJsRunner(&'static str);
    impl JsModuleRunner for FakeJsRunner {
        fn run(&self, script: &str, _name: &str, _limits: Limits, imports: &mut dyn Imports) -> Result<Ended, String> {
            assert!(script.contains("// fake-jsc-module"));
            loop {
                let len = imports.next_cmd();
                if len < 0 {
                    break;
                }
                let mut cmd = vec![0u8; len as usize];
                assert!(imports.take(&mut cmd));
                let cmd = String::from_utf8_lossy(&cmd);
                let out = match cmd.as_ref() {
                    "version" => "OK\n3\n".to_string(),
                    "sources" => "OK\n777\ten\tJsMock\tfalse\thttps://fake.example\n".to_string(),
                    "popular en 1" => format!("OK\nhasNextPage\tfalse\n/m/1\t{}\thttps://fake.example/c.jpg\n", self.0),
                    _ => format!("ERROR unknown {cmd}\n"),
                };
                imports.result(out.as_bytes());
            }
            Ok(Ended { error: None, memory: 0, gas_peak: 0 })
        }
    }

    let js1 = b"// fake-jsc-module v1\n".to_vec();
    let mut gz1 = GzEncoder::new(Vec::new(), Compression::best());
    gz1.write_all(&js1).unwrap();
    let js1_gz = gz1.finish().unwrap();

    let js2 = b"// fake-jsc-module v2\n".to_vec();
    let mut gz2 = GzEncoder::new(Vec::new(), Compression::best());
    gz2.write_all(&js2).unwrap();
    let js2_gz = gz2.finish().unwrap();

    let wasm = b"\0asm\x01\0\0\0".to_vec();
    let list = format!(
        r#"{{"format":"holo-wasm-extensions","version":1,"extensions":[{{"name":"JsMock","pkg":"test.jsmock","version":"1.0","code":1,"lang":"en","module":"m1.js.gz","sha256":"{}","size":{},"encoding":"gzip","unpacked_sha256":"{}","unpacked_size":{},"runtime":3,"build":"jsc"}},{{"name":"JsMock","pkg":"test.jsmock","version":"2.0","code":2,"lang":"en","module":"m2.js.gz","sha256":"{}","size":{},"encoding":"gzip","unpacked_sha256":"{}","unpacked_size":{},"runtime":3,"build":"jsc"}},{{"name":"JsMock","pkg":"test.jsmock","version":"3.0","code":3,"lang":"en","module":"m.wasm","sha256":"{}","size":{},"runtime":2,"build":"exnref"}}]}}"#,
        sha(&js1_gz),
        js1_gz.len(),
        sha(&js1),
        js1.len(),
        sha(&js2_gz),
        js2_gz.len(),
        sha(&js2),
        js2.len(),
        sha(&wasm),
        wasm.len(),
    );
    let base = serve(HashMap::from([
        ("/index.json".to_string(), list.into_bytes()),
        ("/m1.js.gz".to_string(), js1_gz),
        ("/m2.js.gz".to_string(), js2_gz),
        ("/m.wasm".to_string(), wasm),
    ]));
    let entries = holo_ext_wasm::index::fetch(&format!("{base}/index.json")).unwrap().unwrap();

    // Without a JS runner, a `jsc` entry is refused at install time.
    let d_no_js = dir("jsc-none");
    let no_js = Engine::new(&d_no_js, Arc::new(FakeSite::default()), Options::default());
    no_js.remember(&format!("{base}/index.json"), &entries);
    let err = no_js.install(&format!("{base}/m1.js.gz"), "test.jsmock").unwrap_err();
    assert!(err.contains("jsc"), "{err}");
    let _ = std::fs::remove_dir_all(&d_no_js);

    // Even with a JS runner, retired legacy `.wasm` (`exnref`) entries are refused.
    let d = dir("jsc-ok");
    let e = Engine::new(&d, Arc::new(FakeSite::default()), Options::default()).with_js_module(Arc::new(FakeJsRunner("From JS")));
    e.remember(&format!("{base}/index.json"), &entries);
    let wasm_err = e.install(&format!("{base}/m.wasm"), "test.jsmock").unwrap_err();
    assert!(wasm_err.contains("no longer supported"), "{wasm_err}");

    // Installing `.js.gz`, running commands, upgrading while cleaning stale `.wasm`, and removing cleanly.
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("test.jsmock.wasm"), b"stale").unwrap();
    let installed = e.install(&format!("{base}/m1.js.gz"), "test.jsmock").unwrap();
    assert_eq!(installed.build, "jsc");
    assert!(d.join("test.jsmock.js").exists());
    assert!(!d.join("test.jsmock.wasm").exists());
    assert_eq!(e.installed_with_checksums()[0].module_sha256, Some(sha(&js1)));

    let (items, _) = e.feed(777, Feed::Popular, 1).unwrap();
    assert_eq!(items[0].title, "From JS");

    let upgraded = e.install(&format!("{base}/m2.js.gz"), "test.jsmock").unwrap();
    assert_eq!(upgraded.version, "2.0");
    assert_eq!(e.installed_with_checksums()[0].module_sha256, Some(sha(&js2)));

    e.remove("test.jsmock").unwrap();
    assert!(e.installed().is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_titles_page_comes_from_the_module_and_older_modules_answer_none() {
    let site = Arc::new(FakeSite::default());
    let (e, d) = installed("weburl", site.clone(), 64 << 20, fake_module(0));
    // A module from before the command: no address, so the app opens its own joined one.
    assert_eq!(e.web_url(77, "175", "Omniscient Reader's Viewpoint"), None);
    *site.v2_titles.lock().unwrap() = true;
    assert_eq!(e.web_url(77, "175", "Omniscient Reader's Viewpoint").as_deref(), Some("https://fake.example/manga/175"));
    let asked = site.asked.lock().unwrap().clone();
    assert!(asked.contains(&"weburl en 175\tOmniscient Reader's Viewpoint".to_string()), "{asked:?}");
    let _ = std::fs::remove_dir_all(&d);
}
