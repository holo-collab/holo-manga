//! Checks the self-hosted servers' request builders and reply readers against a real server.
//! Every test here is ignored: it needs a server of the person's own on 127.0.0.1 and reads
//! where it is, and its key, from environment variables. Run one with
//! `cargo test -p holo-track --test real_servers -- --ignored komga` after starting the server.
//! Set `HOLO_RECORD_DIR` to also save each reply (with no key in it) as a sample file.

use base64::Engine;
use holo_track::api::{Api, Remote};
use holo_track::entry::{ListEntry, Write};
use holo_track::trackers::{Media, Status};
use holo_track::{HttpReply, HttpRequest, Net, Token, UreqNet};

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} (see the top of this file)"))
}

/// Only a server on this machine is ever asked.
fn on_this_machine(url: &str) {
    assert!(url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:"), "only 127.0.0.1 is allowed: {url}");
}

fn send(extra: &[(String, String)], mut r: HttpRequest) -> HttpReply {
    on_this_machine(&r.url);
    r.headers.extend(extra.iter().cloned());
    UreqNet.send(&r).expect("the local server answers")
}

fn record(name: &str, body: &str) {
    if let Ok(dir) = std::env::var("HOLO_RECORD_DIR") {
        std::fs::write(std::path::Path::new(&dir).join(name), body).unwrap();
    }
}

fn read_chain(site: &dyn Api, r: &Remote, extra: &[(String, String)], t: &Token, names: &[&str]) -> ListEntry {
    let mut got = vec![send(extra, site.get_entry(r, Media::Manga, t))];
    while let Some(next) = site.entry_more(r, Media::Manga, &got, t) {
        got.push(send(extra, next));
        assert!(got.len() < 8, "the chain never ends");
    }
    for (i, g) in got.iter().enumerate() {
        assert!(g.status == 200 || g.status == 204, "step {i} answered {}: {}", g.status, g.body);
        if let Some(n) = names.get(i) {
            record(n, &g.body);
        }
    }
    site.read_entry_all(&got, Media::Manga).expect("the replies read").expect("an entry")
}

fn write_chain(site: &dyn Api, r: &Remote, extra: &[(String, String)], t: &Token, w: &Write, names: &[&str]) -> ListEntry {
    let mut got = vec![send(extra, site.save(r, Media::Manga, w, 0, t))];
    while let Some(next) = site.save_more(r, Media::Manga, w, 0, &got, t) {
        got.push(send(extra, next));
        assert!(got.len() < 12, "the chain never ends");
    }
    for (i, g) in got.iter().enumerate() {
        assert!(g.status < 300, "step {i} answered {}: {}", g.status, g.body);
        if let Some(n) = names.get(i) {
            record(n, &g.body);
        }
    }
    site.read_saved_all(&got, Media::Manga, w, r).expect("the replies read")
}

#[test]
#[ignore = "needs a real Komga on 127.0.0.1"]
fn komga() {
    let series = env("HOLO_KOMGA_SERIES");
    let auth = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(env("HOLO_KOMGA_AUTH")));
    let extra = [("Authorization".to_string(), auth)];
    let site = holo_track::api::api(holo_track::trackers::KOMGA).unwrap();
    let r = Remote { url: &series, source: 1, ..Default::default() };
    let t = Token::new(String::new());
    let before = read_chain(site, &r, &extra, &t, &["komga_series.json", "komga_progress_v2.json"]);
    assert_eq!((before.progress, before.status), (0, Some(Status::Planned)), "{before:?}");
    assert!(before.total > 1, "{before:?}");
    let after = write_chain(site, &r, &extra, &t, &Write { progress: Some(2), ..Default::default() }, &["komga_write.txt", "komga_series_after.json", "komga_progress_after.json"]);
    assert_eq!((after.progress, after.status, after.total), (2, Some(Status::Reading), before.total), "{after:?}");
    let all = write_chain(site, &r, &extra, &t, &Write { progress: Some(before.total), ..Default::default() }, &[]);
    assert_eq!((all.progress, all.status), (before.total, Some(Status::Completed)), "{all:?}");
}

#[test]
#[ignore = "needs a real Kavita on 127.0.0.1"]
fn kavita() {
    let api_url = env("HOLO_KAVITA_API");
    let key = Token::new(env("HOLO_KAVITA_KEY"));
    let series = format!("{}/Series/{}", api_url.trim_end_matches('/'), env("HOLO_KAVITA_SERIES"));
    let auth = holo_track::kavita::authenticate(&api_url, &key);
    let reply = send(&[], auth);
    assert_eq!(reply.status, 200, "the key is accepted");
    // The reply holds the person's own keys: nothing of it is saved. A sample keeps only the shape.
    let token = holo_track::kavita::read_token(&reply.body).expect("the token reads");
    let site = holo_track::api::api(holo_track::trackers::KAVITA).unwrap();
    let r = Remote { url: &series, ..Default::default() };
    let before = read_chain(site, &r, &[], &token, &["kavita_series.json", "kavita_volumes.json", "kavita_latest.json"]);
    assert_eq!((before.progress, before.status), (0, Some(Status::Planned)), "{before:?}");
    assert!(before.total > 1, "{before:?}");
    let after = write_chain(site, &r, &[], &token, &Write { progress: Some(2), ..Default::default() }, &["kavita_write.txt", "kavita_series_after.json", "kavita_volumes_after.json", "kavita_latest_after.json"]);
    assert_eq!((after.progress, after.status, after.total), (2, Some(Status::Reading), before.total), "{after:?}");
    let all = write_chain(site, &r, &[], &token, &Write { progress: Some(before.total), ..Default::default() }, &[]);
    assert_eq!((all.progress, all.status), (before.total, Some(Status::Completed)), "{all:?}");
}

#[test]
#[ignore = "needs a real Suwayomi on 127.0.0.1"]
fn suwayomi() {
    let base = env("HOLO_SUWA_BASE");
    let address = format!("{}/manga/{}", base.trim_end_matches('/'), env("HOLO_SUWA_MANGA"));
    let site = holo_track::api::api(holo_track::trackers::SUWAYOMI).unwrap();
    let r = Remote { url: &address, source: 1, ..Default::default() };
    let t = Token::new(String::new());
    let before = read_chain(site, &r, &[], &t, &["suwa_manga.json"]);
    assert_eq!((before.progress, before.status), (0, Some(Status::Planned)), "{before:?}");
    assert!(before.total > 1, "{before:?}");
    let after = write_chain(site, &r, &[], &t, &Write { progress: Some(2), ..Default::default() }, &["suwa_chapters.json", "suwa_mark.json", "suwa_track.json", "suwa_manga_after.json"]);
    assert_eq!((after.progress, after.status, after.total), (2, Some(Status::Reading), before.total), "{after:?}");
    // Marking again to the same place finds nothing to mark and only reads back.
    let again = write_chain(site, &r, &[], &t, &Write { progress: Some(2), ..Default::default() }, &["suwa_nothing_chapters.json"]);
    assert_eq!((again.progress, again.status), (2, Some(Status::Reading)), "{again:?}");
    let all = write_chain(site, &r, &[], &t, &Write { progress: Some(before.total), ..Default::default() }, &[]);
    assert_eq!((all.progress, all.status), (before.total, Some(Status::Completed)), "{all:?}");
}
