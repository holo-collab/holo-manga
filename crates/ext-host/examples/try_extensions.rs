//! Installs extensions from a repo and walks each through what the app does: browse,
//! open, list chapters or episodes, then download a page or get a playable video.
//! Sites with a bot check open in a browser window.
//!
//!     try_extensions <repo address> <package>...
//!
//! Uses `java` (or HOLO_JAVA) and the helper in desktop/ext-helper/build/dist (or
//! HOLO_HELPER_LIBS); keeps its files in ./ext-data.

use manga_ext_host::extensions::{Extensions, Feed, Source};
use manga_ext_host::helper::{Handlers, Launch};
use manga_ext_host::store::Store;
use manga_ext_host::{repo, window};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: try_extensions <repo address> <package>...");
        std::process::exit(2);
    }
    let event_loop = window::event_loop();
    let proxy = event_loop.create_proxy();
    let quit = proxy.clone();
    std::thread::spawn(move || {
        if let Err(e) = run(&args[0], &args[1..], proxy) {
            println!("STOPPED: {e}");
        }
        let _ = quit.send_event(window::Ask::Quit);
    });
    window::run(event_loop);
}

fn run(repo_url: &str, pkgs: &[String], proxy: window::Proxy) -> Result<(), String> {
    let root = std::env::current_dir().unwrap().join("ext-data");
    let libs = std::env::var_os("HOLO_HELPER_LIBS")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../desktop/ext-helper/build/dist"), PathBuf::from);
    let java = std::env::var_os("HOLO_JAVA").map_or("java".into(), PathBuf::from);
    let handlers = Handlers {
        on_call: window::page_handler(proxy),
        on_event: Arc::new(|e| println!("  [extension says] {e}")),
        // Warnings and errors, with the extension's part of an error's trail.
        on_log: Arc::new(|l| {
            if l.starts_with("E/") || l.starts_with("W/") || l.starts_with("I/Net") || l.starts_with("Caused by") || (l.starts_with("\tat ") && !l.contains("\tat java.") && !l.contains("\tat kotlin")) {
                println!("  [helper] {l}")
            }
        }),
    };
    let ext = Extensions::start(&Launch::java(&java, &libs, &root.join("data")), handlers, Store::new(root.join("extensions")))?;
    let list = repo::fetch(repo_url)?;
    println!("{} extensions in the repo", list.len());
    for pkg in pkgs {
        let entry = list.iter().find(|e| &e.pkg == pkg).ok_or(format!("{pkg} isn't in that repo"))?;
        let t = Instant::now();
        let sources = ext.install(entry)?;
        println!("\n== {} {}: {} source(s), installed in {:.1} s", entry.name, entry.version, sources.len(), t.elapsed().as_secs_f32());
        let source = sources.iter().find(|s| s.lang == "en").or(sources.first()).ok_or("no sources")?;
        if let Err(e) = walk(&ext, source) {
            println!("STOPPED: {e}");
        }
    }
    Ok(())
}

fn timed<T>(what: &str, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let t = Instant::now();
    let r = f().map_err(|e| format!("{what}: {e}"));
    println!("  ({what}: {:.1} s)", t.elapsed().as_secs_f32());
    r
}

fn walk(ext: &Extensions, s: &Source) -> Result<(), String> {
    let feed = timed("popular", || ext.feed(s.id, Feed::Popular, 1))?;
    let items = feed["items"].as_array().cloned().unwrap_or_default();
    println!("  popular: {} titles", items.len());
    let first = items.first().ok_or("the popular list is empty")?;
    let url = first["url"].as_str().unwrap_or_default();
    let d = timed("details", || ext.details(s.id, url))?;
    println!("  {}", d["title"]);
    let list = timed("chapters", || ext.chapters(s.id, url))?;
    let ch = list.as_array().and_then(|l| l.last().cloned()).ok_or("no chapters or episodes")?;
    let ch_url = ch["url"].as_str().unwrap_or_default();
    println!("  {}: {}", if s.anime { "first episode" } else { "first chapter" }, ch["name"]);
    if s.anime {
        let servers = timed("videos", || ext.videos(s.id, ch_url))?;
        let video: Value = servers.as_array().into_iter().flatten().flat_map(|sv| sv["videos"].as_array().cloned().unwrap_or_default()).next().ok_or("no videos")?;
        println!("  video: {}", video["title"]);
        let v = timed("resolve", || ext.resolve(video["token"].as_str().unwrap_or_default()))?;
        let addr = v["url"].as_str().unwrap_or_default();
        println!("  playable: {}…", &addr[..addr.len().min(80)]);
        let local = timed("relay", || ext.relay(&v))?;
        println!("  through the relay: {local}");
        check_playback(&local);
    } else {
        let pages = timed("pages", || ext.pages(s.id, ch_url))?;
        let out = std::env::current_dir().unwrap().join("ext-data/page0");
        // TRY_PAGE picks another page than the first, to look at it in ext-data/page0.
        let which = std::env::var("TRY_PAGE").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
        let page = pages.get(which).ok_or("no such page")?;
        let img = timed("page", || ext.image(s.id, page, &out))?;
        println!("  {} pages, first {} bytes", pages.as_array().map_or(0, Vec::len), img["bytes"]);
    }
    Ok(())
}

/// Has ffmpeg (if installed) decode 10 seconds through the relay, as a player would.
fn check_playback(url: &str) {
    let t = Instant::now();
    let out = std::process::Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-i", url, "-t", "10", "-f", "null", "-"]).output();
    let Ok(out) = out else {
        println!("  (ffmpeg isn't installed: playback not checked)");
        return;
    };
    let log = String::from_utf8_lossy(&out.stderr).replace('\r', "\n");
    let streams: Vec<&str> = log.lines().filter(|l| l.contains("Stream #")).map(str::trim).collect();
    let last = log.lines().rev().find(|l| l.contains("frame=")).unwrap_or("").trim();
    println!("  ffmpeg ({:.1} s, exit {}):", t.elapsed().as_secs_f32(), out.status.code().unwrap_or(-1));
    for s in streams.iter().take(2) {
        println!("    {}", &s[..s.len().min(110)]);
    }
    println!("    {}", &last[..last.len().min(110)]);
}
