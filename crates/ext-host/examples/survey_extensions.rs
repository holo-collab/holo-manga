//! Tries many extensions at once to find the ones the desktop helper can't run yet:
//! installs a random sample from a repo and, for each, loads it, fetches its popular
//! list and one title's chapters or episodes. No browser window: sites behind a bot
//! check are counted as needing one. With --load-only it stops after loading, so it
//! visits no sites and can sweep a whole repo; "any" takes every language.
//!
//!     survey_extensions [--load-only] <repo address> <how many> [language, default en] [seed]
//!
//! Uses `java` and desktop/ext-helper/build/dist; keeps its files in ./survey-data.

use manga_ext_host::extensions::{Extensions, Feed};
use manga_ext_host::helper::{Handlers, Launch};
use manga_ext_host::repo;
use manga_ext_host::store::Store;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let load_only = args.iter().any(|a| a == "--load-only");
    args.retain(|a| a != "--load-only");
    if args.len() < 2 {
        eprintln!("usage: survey_extensions [--load-only] <repo address> <how many> [language] [seed]");
        std::process::exit(2);
    }
    let count: usize = args[1].parse().expect("how many");
    let lang = args.get(2).cloned().unwrap_or("en".into());
    let mut seed: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(7);

    let root = std::env::current_dir().unwrap().join("survey-data");
    let libs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../desktop/ext-helper/build/dist");
    let errors: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = errors.clone();
    let handlers = Handlers {
        // No window here: report the check instead of passing it.
        on_call: Arc::new(|_, msg| serde_json::json!({"url": msg["url"], "err": "no browser window in the survey"})),
        on_log: Arc::new(move |l| if l.starts_with("E/") || l.contains("Exception") || l.contains("Error:") { seen.lock().unwrap().push(l.to_string()) }),
        ..Handlers::default()
    };
    let mut ext = Extensions::start(&Launch::java("java".as_ref(), &libs, &root.join("data")), handlers, Store::new(root.join("extensions"))).unwrap();
    ext.limit = Duration::from_secs(45);

    let mut list: Vec<_> = repo::fetch(&args[0]).unwrap().into_iter().filter(|e| (lang == "any" || e.lang == lang) && e.nsfw == 0).collect();
    // A fixed-seed shuffle, so a run can be repeated.
    for i in (1..list.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        list.swap(i, (seed % (i as u64 + 1)) as usize);
    }
    let mut tally: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for e in list.iter().take(count) {
        errors.lock().unwrap().clear();
        let (verdict, note) = try_one(&ext, e, load_only);
        let first_error = errors.lock().unwrap().iter().find(|l| l.contains("Exception") || l.contains("Error")).cloned().unwrap_or_default();
        println!("{:<10} {:<28} {}{}", verdict, e.name.chars().take(28).collect::<String>(), note.chars().take(110).collect::<String>(),
            if verdict == "LOAD-FAIL" && !first_error.is_empty() { format!("\n           {}", first_error.chars().take(200).collect::<String>()) } else { String::new() });
        tally.entry(verdict).or_default().push(e.name.clone());
    }
    println!();
    for (k, v) in &tally {
        println!("{k}: {}", v.len());
    }
}

fn try_one(ext: &Extensions, e: &repo::RepoEntry, load_only: bool) -> (&'static str, String) {
    let sources = match ext.install(e) {
        Ok(s) => s,
        Err(err) if err.contains("HTTP") || err.contains("download") => return ("NO-DOWNLOAD", err),
        Err(err) => return ("LOAD-FAIL", err),
    };
    let Some(s) = sources.iter().find(|s| s.lang == e.lang).or(sources.first()) else { return ("LOAD-FAIL", "no sources".into()) };
    if load_only {
        return ("LOADED", format!("{} source(s)", sources.len()));
    }
    let site = |err: String| -> (&'static str, String) {
        let l = err.to_lowercase();
        if l.contains("cloudflare") || l.contains("browser") || l.contains("403") || l.contains("ddos") {
            ("NEEDS-CHECK", err)
        } else if l.contains("http 5") || l.contains("http 404") || l.contains("unknownhost") || l.contains("timeout") || l.contains("timed out") || l.contains("connect") || l.contains("no answer") {
            ("SITE-DOWN", err)
        } else {
            ("FAIL", err)
        }
    };
    let feed = match ext.feed(s.id, Feed::Popular, 1) {
        Ok(f) => f,
        Err(err) => return site(err),
    };
    let Some(first) = feed["items"].as_array().and_then(|a| a.first()).cloned() else { return ("EMPTY", "the popular list is empty".into()) };
    match ext.chapters(s.id, first["url"].as_str().unwrap_or_default()) {
        Ok(c) => ("OK", format!("{} ({} {})", first["title"].as_str().unwrap_or(""), c.as_array().map_or(0, Vec::len), if s.anime { "episodes" } else { "chapters" })),
        Err(err) => site(err),
    }
}
