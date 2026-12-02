//! Runs a real extension through the real Java helper. Needs `java`, the internet and the
//! helper built (`cd desktop/ext-helper && ./gradlew dist`):
//! `cargo test -p manga-ext-host --test extensions -- --ignored --nocapture`

use manga_ext_host::extensions::{Extensions, Feed};
use manga_ext_host::helper::{Handlers, Launch};
use manga_ext_host::repo;
use manga_ext_host::store::Store;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

#[test]
fn titles_and_chapters_go_back_to_the_helper_with_their_memo() {
    // Some extensions keep extra data (a "memo") with each title and chapter they list, and
    // need it back when asked about that title or chapter, as Mihon does.
    let fake = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/fake_helper.py");
    let launch = Launch { program: "python3".into(), args: vec![fake.display().to_string()], ready_limit: Duration::from_secs(10) };
    let root = std::env::temp_dir().join(format!("ext-memo-{}", std::process::id()));
    let ext = Extensions::start(&launch, Handlers::default(), Store::new(root)).unwrap();
    let title = json!({"url": "/series/1", "title": "One", "memo": {"slug": "one-abc"}});
    let chapter = json!({"url": "/series/1/1", "name": "Chapter 1", "memo": {"id": 7}});
    for sent in [ext.details(3, &title).unwrap(), ext.chapters(3, &title).unwrap()] {
        assert_eq!((sent["source"].clone(), sent["url"].clone(), sent["memo"].clone()), (json!(3), json!("/series/1"), json!({"slug": "one-abc"})));
    }
    for sent in [ext.pages(3, &chapter).unwrap(), ext.videos(3, &chapter).unwrap()] {
        assert_eq!((sent["url"].clone(), sent["memo"].clone()), (json!("/series/1/1"), json!({"id": 7})));
    }
    // Without a memo, none is sent.
    assert!(ext.details(3, &json!({"url": "/series/2"})).unwrap().get("memo").is_none());
}

#[test]
#[ignore]
fn mangadex_installs_and_reads_a_page_on_desktop() {
    let root = std::env::temp_dir().join(format!("ext-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let libs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/ext-helper/build/dist");
    let launch = Launch::java("java".as_ref(), &libs, &root.join("data"));
    let handlers = Handlers { on_log: Arc::new(|l| if l.starts_with("E/") { eprintln!("  [helper] {l}") }), ..Handlers::default() };
    let ext = Extensions::start(&launch, handlers, Store::new(root.join("extensions"))).unwrap();

    let list = repo::fetch("https://github.com/keiyoushi/extensions/raw/repo/").unwrap();
    let entry = list.iter().find(|e| e.pkg == "eu.kanade.tachiyomi.extension.all.mangadex").unwrap();
    let sources = ext.install(entry).unwrap();
    let en = sources.iter().find(|s| s.lang == "en").unwrap();
    println!("installed {} {}: {} sources", entry.name, entry.version, sources.len());

    let popular = ext.feed(en.id, Feed::Popular, 1, "").unwrap();
    let first = &popular["items"][0];
    println!("popular: {} titles, first {}", popular["items"].as_array().unwrap().len(), first["title"]);
    let chapters = ext.chapters(en.id, first).unwrap();
    let ch = chapters.as_array().unwrap().last().unwrap();
    let pages = ext.pages(en.id, ch).unwrap();
    let out = root.join("page0");
    ext.image(en.id, &pages[0], &out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"\xff\xd8") || bytes.starts_with(b"\x89PNG") || bytes.get(8..12) == Some(b"WEBP"), "not a picture");
    println!("{}: {} pages, first page {} bytes", ch["name"], pages.as_array().unwrap().len(), bytes.len());

    // A restart loads it again from the store without downloading.
    drop(ext);
    let again = Extensions::start(&launch, Handlers::default(), Store::new(root.join("extensions"))).unwrap();
    let loaded = again.load_installed();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].1.as_ref().unwrap().len(), sources.len());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_cover_is_asked_for_by_its_address_with_the_source() {
    let fake = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/fake_helper.py");
    let launch = Launch { program: "python3".into(), args: vec![fake.display().to_string()], ready_limit: Duration::from_secs(10) };
    let root = std::env::temp_dir().join(format!("ext-cover-{}", std::process::id()));
    let ext = Extensions::start(&launch, Handlers::default(), Store::new(root)).unwrap();
    let sent = ext.cover(3, "https://c/1.jpg", std::path::Path::new("/tmp/c1")).unwrap();
    assert_eq!((sent["source"].clone(), sent["url"].clone(), sent["out"].clone()), (json!(3), json!("https://c/1.jpg"), json!("/tmp/c1")));
}

#[test]
fn a_source_carries_its_latest_list_and_website_and_older_answers_still_read() {
    let s: manga_ext_host::extensions::Source = serde_json::from_value(json!({
        "id": 7, "name": "X", "lang": "en", "anime": false, "settings": false,
        "latest": true, "site": "https://x.example"})).unwrap();
    assert!(s.latest);
    assert_eq!(s.site, "https://x.example");
    let old: manga_ext_host::extensions::Source = serde_json::from_value(json!({
        "id": 7, "name": "X", "lang": "en", "anime": false, "settings": false})).unwrap();
    assert!(!old.latest);
    assert_eq!(old.site, "");
}
