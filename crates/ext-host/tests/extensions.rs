//! Runs a real extension through the real Java helper. Needs `java`, the internet and the
//! helper built (`cd desktop/ext-helper && ./gradlew dist`):
//! `cargo test -p manga-ext-host --test extensions -- --ignored --nocapture`

use manga_ext_host::extensions::{Extensions, Feed};
use manga_ext_host::helper::{Handlers, Launch};
use manga_ext_host::repo;
use manga_ext_host::store::Store;
use std::sync::Arc;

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

    let popular = ext.feed(en.id, Feed::Popular, 1).unwrap();
    let first = &popular["items"][0];
    println!("popular: {} titles, first {}", popular["items"].as_array().unwrap().len(), first["title"]);
    let chapters = ext.chapters(en.id, first["url"].as_str().unwrap()).unwrap();
    let ch = chapters.as_array().unwrap().last().unwrap();
    let pages = ext.pages(en.id, ch["url"].as_str().unwrap()).unwrap();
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
