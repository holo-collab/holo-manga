//! Real runtime-3 modules (filters, filtered search, settings). The modules are not part of the
//! source: set `HOLO_WASM_R3_DIR` to a folder holding the converted `.wasm` files (the converter's
//! `out/keiyoushi`); without it these tests pass without doing anything. The searches that need
//! the web only run with `HOLO_WASM_R3_LIVE=1` (a handful of requests per site).

use holo_ext_wasm::engine::{Engine, Feed, Options};
use holo_ext_wasm::index;
use holo_ext_wasm::net::Web;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use serde_json::{json, Value};

fn module_dir() -> Option<PathBuf> {
    std::env::var_os("HOLO_WASM_R3_DIR").map(PathBuf::from).filter(|d| d.is_dir())
}

/// The folder of converted anime modules (`out/yuzono`).
fn anime_dir() -> Option<PathBuf> {
    std::env::var_os("HOLO_WASM_ANIME_DIR").map(PathBuf::from).filter(|d| d.is_dir())
}

fn live() -> bool {
    std::env::var_os("HOLO_WASM_R3_LIVE").is_some()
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

struct Setup {
    engine: Engine,
    dir: PathBuf,
}

fn engine_in(dir: &PathBuf) -> Engine {
    Engine::new(dir.clone(), Arc::new(Web::default()), Options::default())
}

/// The package installed through a one-entry list, as the app does it; [None] without the module.
fn install(file_start: &str, pkg: &str, tag: &str) -> Option<Setup> {
    install_from(module_dir()?, file_start, pkg, tag)
}

fn install_from(dir: PathBuf, file_start: &str, pkg: &str, tag: &str) -> Option<Setup> {
    let file = std::fs::read_dir(&dir).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| {
        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(file_start) && n.ends_with(".wasm"))
    })?;
    let bytes = std::fs::read(&file).unwrap();
    let sha: String = Sha256::digest(&bytes).iter().map(|x| format!("{x:02x}")).collect();
    let list = format!(
        r#"{{"format":"holo-wasm-extensions","version":1,"extensions":[{{"name":"{tag}","pkg":"{pkg}","version":"1","lang":"all","module":"m.wasm","sha256":"{sha}","size":{},"runtime":3,"build":"exnref","kind":"{kind}"}}]}}"#,
        bytes.len(),
        kind = if pkg.contains("animeextension") { "anime" } else { "manga" }
    );
    let base = serve(HashMap::from([("/index.json".to_string(), list.into_bytes()), ("/m.wasm".to_string(), bytes)]));
    let d = std::env::temp_dir().join(format!("holo-wasm-r3-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let engine = engine_in(&d);
    let url = format!("{base}/index.json");
    let entries = index::fetch(&url).unwrap().unwrap();
    engine.remember(&url, &entries);
    engine.install(&entries[0].module, pkg).expect("installs");
    Some(Setup { engine, dir: d })
}

fn kinds_of(v: &Value, out: &mut Vec<String>) {
    for f in v.as_array().unwrap() {
        let k = f["type"].as_str().unwrap().to_string();
        if !out.contains(&k) {
            out.push(k);
        }
        if let Some(inner) = f.get("filters") {
            kinds_of(inner, out);
        }
    }
}

fn source(e: &Engine, lang: &str) -> i64 {
    e.installed()[0].sources.iter().find(|s| s.lang == lang).unwrap_or_else(|| panic!("no {lang} source")).id
}

fn setting<'a>(rows: &'a Value, key: &str) -> &'a Value {
    rows.as_array().unwrap().iter().find(|r| r["key"] == key).unwrap_or_else(|| panic!("no row {key}"))
}

#[test]
fn mangadex_filters_have_every_kind_and_a_filtered_search_works() {
    let Some(s) = install("eu.kanade.tachiyomi.extension.all.mangadex", "eu.kanade.tachiyomi.extension.all.mangadex", "mdx3") else { return };
    let e = &s.engine;
    let sources = e.installed()[0].sources.clone();
    assert!(sources.iter().all(|x| x.settings), "the sources line carries the settings flag: {sources:?}");
    let en = source(e, "en");
    let raw = e.filters(en).unwrap();
    let filters: Value = serde_json::from_str(&raw).unwrap();
    let mut kinds = Vec::new();
    kinds_of(&filters, &mut kinds);
    eprintln!("MangaDex filter kinds: {kinds:?}; {} at the top", filters.as_array().unwrap().len());
    for k in ["text", "checkbox", "tristate", "select", "sort", "group"] {
        assert!(kinds.iter().any(|x| x == k), "MangaDex has a {k} filter: {kinds:?}");
    }
    // The same list every time (it is matched by position).
    assert_eq!(e.filters(en).unwrap(), raw);
    if !live() {
        return;
    }
    // One tri-state set inside a group, the sort, and a plain search; two requests.
    let mut sent = filters.clone();
    'outer: for f in sent.as_array_mut().unwrap() {
        if f["type"] == "group" {
            for g in f["filters"].as_array_mut().unwrap() {
                if g["type"] == "tristate" {
                    g["state"] = 1.into();
                    break 'outer;
                }
            }
        }
    }
    let (items, _) = e.feed(en, Feed::Filtered("", &sent.to_string()), 1).unwrap();
    eprintln!("MangaDex filtered search: {} titles", items.len());
    assert!(!items.is_empty() && items.iter().all(|i| i.url.starts_with("/manga/")));
    let _ = std::fs::remove_dir_all(&s.dir);
}

#[test]
fn mangadex_settings_of_every_kind_change_and_survive_a_restart() {
    let Some(s) = install("eu.kanade.tachiyomi.extension.all.mangadex", "eu.kanade.tachiyomi.extension.all.mangadex", "mdx3s") else { return };
    let e = &s.engine;
    let en = source(e, "en");
    let rows: Value = serde_json::from_str(&e.settings(en).unwrap()).unwrap();
    let kinds: Vec<&str> = rows.as_array().unwrap().iter().map(|r| r["kind"].as_str().unwrap()).collect();
    eprintln!("MangaDex settings kinds: {kinds:?}");
    for k in ["switch", "list", "multi", "text"] {
        assert!(kinds.contains(&k), "a {k} row: {kinds:?}");
    }
    // Change one row of each kind.
    let mut changes: Vec<(String, Value, Value)> = Vec::new();
    for r in rows.as_array().unwrap() {
        let key = r["key"].as_str().unwrap_or("").to_string();
        match r["kind"].as_str().unwrap() {
            "switch" if !changes.iter().any(|c| c.1.is_boolean()) => {
                let now = r["value"].as_bool().unwrap();
                changes.push((key, json!(!now), r["value"].clone()));
            }
            "list" if !changes.iter().any(|c| c.1.is_string() && r["values"].as_array().unwrap().contains(&c.1)) => {
                let vals = r["values"].as_array().unwrap();
                let other = vals.iter().find(|v| **v != r["value"]).unwrap_or_else(|| panic!("a list with one value: {r}")).clone();
                changes.push((key, other, r["value"].clone()));
            }
            "multi" if !changes.iter().any(|c| c.1.is_array()) => {
                let vals = r["values"].as_array().unwrap();
                changes.push((key, json!([vals[0].clone()]), r["value"].clone()));
            }
            "text" if !changes.iter().any(|c| c.2 == r["value"] && c.1 == json!("holo-test")) => {
                changes.push((key, json!("holo-test"), r["value"].clone()));
            }
            _ => {}
        }
    }
    assert!(changes.len() >= 4, "{changes:?}");
    for (key, new, _) in &changes {
        e.set_setting(en, key, &new.to_string()).unwrap_or_else(|err| panic!("setsetting {key} {new}: {err:?}"));
    }
    let after: Value = serde_json::from_str(&e.settings(en).unwrap()).unwrap();
    for (key, new, _) in &changes {
        assert_eq!(&setting(&after, key)["value"], new, "{key} shows its new value");
    }
    // Stop the module and start the app's engine again on the same folder.
    drop(s.engine);
    let again = engine_in(&s.dir);
    let en2 = source(&again, "en");
    let back: Value = serde_json::from_str(&again.settings(en2).unwrap()).unwrap();
    for (key, new, _) in &changes {
        assert_eq!(&setting(&back, key)["value"], new, "{key} is kept after a restart");
    }
    // Put them back.
    for (key, _, old) in &changes {
        again.set_setting(en2, key, &old.to_string()).unwrap();
    }
    let _ = std::fs::remove_dir_all(&s.dir);
}

#[test]
fn mangaplus_and_mangakatana_answer_filters_and_settings() {
    for (start, pkg, lang, with_settings) in [
        ("eu.kanade.tachiyomi.extension.all.mangaplus", "eu.kanade.tachiyomi.extension.all.mangaplus", "en", true),
        ("eu.kanade.tachiyomi.extension.en.mangakatana", "eu.kanade.tachiyomi.extension.en.mangakatana", "en", true),
    ] {
        let Some(s) = install(start, pkg, &format!("t{}", &start[start.len() - 6..])) else { return };
        let e = &s.engine;
        let id = source(e, lang);
        let filters: Value = serde_json::from_str(&e.filters(id).unwrap()).unwrap();
        assert!(!filters.as_array().unwrap().is_empty(), "{pkg} has filters");
        let rows: Value = serde_json::from_str(&e.settings(id).unwrap()).unwrap();
        eprintln!("{pkg}: {} filters, {} settings rows", filters.as_array().unwrap().len(), rows.as_array().unwrap().len());
        assert_eq!(!rows.as_array().unwrap().is_empty(), with_settings);
        let _ = std::fs::remove_dir_all(&s.dir);
    }
}

#[test]
fn dump_for_reading() {
    if std::env::var_os("HOLO_WASM_R3_DUMP").is_none() {
        return;
    }
    let Some(s) = install("eu.kanade.tachiyomi.extension.all.mangadex", "eu.kanade.tachiyomi.extension.all.mangadex", "mdxd") else { return };
    let en = source(&s.engine, "en");
    println!("SETTINGS {}", s.engine.settings(en).unwrap());
    println!("FILTERS {}", s.engine.filters(en).unwrap());
}

/// The whole anime chain on a real site (live; a handful of requests): list, title, episodes,
/// the videos of the newest episode, and the lazy steps when the module has them.
fn anime_chain(start: &str, pkg: &str, tag: &str) {
    let Some(dir) = anime_dir() else { return };
    if !live() {
        return;
    }
    let Some(s) = install_from(dir, start, pkg, tag) else { return };
    let e = &s.engine;
    let en = source(e, "en");
    assert!(e.is_anime(en), "the sources line says anime");
    let (items, _) = e.feed(en, Feed::Popular, 1).unwrap();
    assert!(!items.is_empty(), "a list");
    eprintln!("{tag}: {} titles, first {:?}", items.len(), items[0]);
    let t = e.details(en, &items[0].url).unwrap();
    eprintln!("{tag}: details {:?} status {}", t.title, t.status);
    let eps = e.chapters(en, &items[0].url).unwrap();
    eprintln!("{tag}: {} episodes, first {:?}", eps.len(), eps[0]);
    assert!(!eps.is_empty());
    let servers: Value = serde_json::from_str(&e.videos(en, &eps[0].url).unwrap()).unwrap();
    eprintln!("{tag}: servers {}", servers);
    let mut video = None;
    for sv in servers.as_array().unwrap() {
        let mut vids = sv["videos"].clone();
        if sv["lazy"] == true {
            vids = serde_json::from_str(&e.hoster(en, sv["token"].as_str().unwrap()).unwrap()).unwrap();
            eprintln!("{tag}: lazy server {} gave {vids}", sv["name"]);
        }
        if let Some(v) = vids.as_array().and_then(|a| a.first()) {
            video = Some(v.clone());
            break;
        }
    }
    let mut v = video.expect("a video");
    if v["url"].as_str().unwrap_or("").is_empty() {
        v = serde_json::from_str(&e.resolve(en, v["token"].as_str().unwrap()).unwrap()).unwrap();
        eprintln!("{tag}: resolved {v}");
    }
    assert!(v["url"].as_str().unwrap().starts_with("http"), "{v}");
    let _ = std::fs::remove_dir_all(&s.dir);
}

#[test]
fn animegg_answers_the_whole_anime_chain() {
    anime_chain("eu.kanade.tachiyomi.animeextension.en.animegg", "eu.kanade.tachiyomi.animeextension.en.animegg", "agg");
}

#[test]
fn kickassanime_answers_the_whole_anime_chain() {
    anime_chain("eu.kanade.tachiyomi.animeextension.en.kickassanime", "eu.kanade.tachiyomi.animeextension.en.kickassanime", "kaa");
}

/// Does the source list a separate audio file next to a video? (live; one title, two episodes per source)
fn audio_census(file_start: &str, tag: &str) -> (usize, usize) {
    let Some(dir) = anime_dir() else { return (0, 0) };
    if !live() {
        return (0, 0);
    }
    let Some(s) = install_from(dir, file_start, file_start, tag) else { return (0, 0) };
    let e = &s.engine;
    let src = e.installed()[0].sources[0].id;
    let (items, _) = e.feed(src, Feed::Popular, 1).unwrap();
    let eps = e.chapters(src, &items[0].url).unwrap();
    let (mut videos, mut with_audio) = (0, 0);
    for ep in eps.iter().take(2) {
        let servers: Value = serde_json::from_str(&e.videos(src, &ep.url).unwrap()).unwrap();
        for sv in servers.as_array().unwrap() {
            let mut vids = sv["videos"].clone();
            if sv["lazy"] == true {
                vids = serde_json::from_str(&e.hoster(src, sv["token"].as_str().unwrap()).unwrap()).unwrap_or(Value::Null);
            }
            for v in vids.as_array().into_iter().flatten() {
                videos += 1;
                if v["audio"].as_array().is_some_and(|a| !a.is_empty()) {
                    with_audio += 1;
                    if with_audio == 1 {
                        eprintln!("AUDIO-SAMPLE {tag}: {} (video {})", v["audio"], v["title"]);
                    }
                }
            }
        }
    }
    eprintln!("AUDIO-CENSUS {tag}: {videos} videos, {with_audio} list a separate audio file");
    let _ = std::fs::remove_dir_all(&s.dir);
    (videos, with_audio)
}

#[test]
fn which_sample_sources_list_a_separate_audio_file() {
    for (f, t) in [
        ("eu.kanade.tachiyomi.animeextension.en.animeparadise", "animeparadise"),
        ("eu.kanade.tachiyomi.animeextension.it.animeunity", "animeunity"),
        ("eu.kanade.tachiyomi.animeextension.it.animesaturn", "animesaturn"),
        ("eu.kanade.tachiyomi.animeextension.en.kickassanime", "kickassanime"),
    ] {
        audio_census(f, t);
    }
}
