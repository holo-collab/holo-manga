use super::*;
use crate::accounts::{Account, load_accounts, save_account, test_dir};
use crate::date::from_ymd;
use crate::fake_site::{FakeAnswer, FakeSite};
use crate::http::{CountingNet, HttpReply, HttpRequest, RedirectNet};
use crate::link::TrackLink;
use crate::queue::STUCK_AFTER_MS;
use crate::store::{self, Field, LogResult, Wish};
use crate::trackers::{ANILIST, MYANIMELIST};
use rusqlite::Connection;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

/// 2025-03-12 12:00 UTC.
const T0: i64 = 1_741_780_800_000;
const DAY: i64 = 86_400_000;

const ENTRY_5: &str = r#"{"data":{"Media":{"id":1001,"chapters":120,"episodes":null,"mediaListEntry":{"id":5001,"status":"CURRENT","progress":5,"scoreRaw":0,"private":false,"startedAt":{"year":2025,"month":3,"day":1},"completedAt":{"year":null,"month":null,"day":null}}}}}"#;
const ENTRY_50: &str = r#"{"data":{"Media":{"id":1001,"chapters":120,"episodes":null,"mediaListEntry":{"id":5001,"status":"CURRENT","progress":50,"scoreRaw":0,"private":false,"startedAt":{"year":2025,"month":3,"day":1},"completedAt":{"year":null,"month":null,"day":null}}}}}"#;
const ENTRY_100: &str = r#"{"data":{"Media":{"id":1001,"chapters":120,"episodes":null,"mediaListEntry":{"id":5001,"status":"CURRENT","progress":100,"scoreRaw":0,"private":false,"startedAt":{"year":2025,"month":3,"day":1},"completedAt":{"year":null,"month":null,"day":null}}}}}"#;
const ENTRY_REPEATING: &str = r#"{"data":{"Media":{"id":1001,"chapters":120,"episodes":null,"mediaListEntry":{"id":5001,"status":"REPEATING","progress":60,"scoreRaw":0,"private":false,"startedAt":{"year":2025,"month":3,"day":1},"completedAt":{"year":2024,"month":1,"day":1}}}}}"#;
const ENTRY_PLANNED: &str = r#"{"data":{"Media":{"id":1001,"chapters":120,"episodes":null,"mediaListEntry":{"id":5001,"status":"PLANNING","progress":0,"scoreRaw":0,"private":false,"startedAt":{"year":null,"month":null,"day":null},"completedAt":{"year":null,"month":null,"day":null}}}}}"#;
const ENTRY_NONE: &str = include_str!("../testdata/anilist_entry_none.json");
const SAVED: &str = include_str!("../testdata/anilist_saved.json");
const VIEWER: &str = include_str!("../testdata/anilist_viewer.json");
const MAL_ENTRY: &str = include_str!("../testdata/mal_entry_manga.json");
const MAL_SAVED: &str = include_str!("../testdata/mal_saved_manga.json");
const MAL_TOKENS: &str = include_str!("../testdata/mal_tokens.json");
const MAL_ME: &str = include_str!("../testdata/mal_me.json");
/// Reads as a list entry and as a saved entry, so one repeated answer serves a whole run.
const ANI_BOTH: &str = r#"{"data":{"Media":{"id":1001,"chapters":120,"episodes":null,"mediaListEntry":{"id":5001,"status":"CURRENT","progress":5,"scoreRaw":0,"private":false,"startedAt":{"year":2025,"month":3,"day":1},"completedAt":{"year":null,"month":null,"day":null}}},"SaveMediaListEntry":{"id":5001,"status":"CURRENT","progress":10,"scoreRaw":0,"private":false,"startedAt":{"year":2025,"month":3,"day":1},"completedAt":{"year":null,"month":null,"day":null},"media":{"chapters":120,"episodes":null}}}}"#;

#[derive(Clone, Copy)]
struct Clk {
    now: fn() -> i64,
    set: fn(i64),
}

/// A clock of the test's own that only the test moves.
macro_rules! clk {
    () => {{
        static T: AtomicI64 = AtomicI64::new(T0);
        fn now() -> i64 {
            T.load(Ordering::SeqCst)
        }
        fn set(v: i64) {
            T.store(v, Ordering::SeqCst)
        }
        Clk { now, set }
    }};
}

fn test_clients(t: i32, on: Platform) -> Option<Client> {
    let (id, secret, redirect) = match (t, on) {
        (ANILIST, Platform::Phone) => ("test-client", "", "holomanga://anilist-auth"),
        (ANILIST, Platform::Desktop) => ("test-client", "", "http://127.0.0.1:47821/anilist"),
        (MYANIMELIST, Platform::Phone) => ("test-client", "", "holomanga://myanimelist-auth"),
        (MYANIMELIST, Platform::Desktop) => ("test-client", "", "http://127.0.0.1:47821/myanimelist"),
        (crate::trackers::KITSU, _) => ("test-client", "test-secret", ""),
        // The real sites hold one registration per platform, with its own id and secret.
        (crate::trackers::SHIKIMORI, Platform::Phone) => ("shiki-phone", "secret-phone", "holomanga://shikimori-auth"),
        (crate::trackers::SHIKIMORI, Platform::Desktop) => ("shiki-desktop", "secret-desktop", "http://127.0.0.1:47821/shikimori"),
        (crate::trackers::BANGUMI, Platform::Phone) => ("bgm-phone", "secret-phone", "holomanga://bangumi-auth"),
        (crate::trackers::BANGUMI, Platform::Desktop) => ("bgm-desktop", "secret-desktop", "http://127.0.0.1:47821/bangumi"),
        (crate::trackers::COMICK, Platform::Phone) => ("test-client", "", "dev.mangareader.app:/comick-auth"),
        (crate::trackers::COMICK, Platform::Desktop) => ("test-client", "", "http://127.0.0.1:47821/comick"),
        (crate::trackers::MANGABAKA, Platform::Phone) => ("test-client", "", "holomanga://mangabaka-auth"),
        (crate::trackers::MANGABAKA, Platform::Desktop) => ("test-client", "", "http://127.0.0.1:47821/mangabaka"),
        (crate::trackers::HIKKA, Platform::Phone) => ("test-ref", "test-secret", "holomanga://hikka-auth"),
        (crate::trackers::HIKKA, Platform::Desktop) => ("test-ref", "test-secret", "http://127.0.0.1:47821/hikka"),
        _ => return None,
    };
    Some(Client { id, secret: crate::clients::Scrambled::plain(secret), redirect })
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
}

struct Shared(Arc<CountingNet>);
impl Net for Shared {
    fn send(&self, r: &HttpRequest) -> Result<HttpReply, String> {
        self.0.send(r)
    }
}

struct H {
    dir: std::path::PathBuf,
    site: FakeSite,
    conn: Connection,
    w: Option<Worker>,
    rx: Receiver<Event>,
    clk: Clk,
    on: Platform,
    port: u16,
    counting: Option<Arc<CountingNet>>,
    /// The settings a test gate answers with (`{addr}` stands for the fake site) and its call count; None for no gate.
    gate: Option<(Vec<(i64, String, String)>, Arc<std::sync::atomic::AtomicUsize>)>,
    /// How long the listener waits for a return.
    wait: Duration,
}

impl H {
    fn new(clk: Clk, answers: Vec<FakeAnswer>) -> H {
        H::build(clk, answers, Platform::Phone, 0, None)
    }

    fn build(clk: Clk, answers: Vec<FakeAnswer>, on: Platform, port: u16, counting: Option<Arc<CountingNet>>) -> H {
        let dir = test_dir("worker");
        let conn = store::test_support::open(Some(&dir.join("manga.db")));
        let (_tx, rx) = std::sync::mpsc::channel();
        let mut h = H { dir, site: FakeSite::start(answers), conn, w: None, rx, clk, on, port, counting, gate: None, wait: crate::loopback::LOOPBACK_WAIT };
        (h.clk.set)(T0);
        h.spawn();
        h
    }

    /// Starts a worker on the same files and waits for its first round; gives back what it said.
    fn spawn(&mut self) -> Vec<Event> {
        let (tx, rx) = std::sync::mpsc::channel();
        let net: Box<dyn Net> = match &self.counting {
            Some(c) => Box::new(Shared(c.clone())),
            None => Box::new(RedirectNet { to: self.site.addr }),
        };
        let cfg = WorkerConfig {
            data_dir: self.dir.clone(),
            db_path: self.dir.join("manga.db"),
            on: self.on,
            net,
            clients: test_clients,
            clock: self.clk.now,
            loopback_port: self.port,
            loopback_wait: self.wait,
            gate: self.gate.as_ref().map(|(settings, calls)| {
                let addr = self.site.addr.to_string();
                Arc::new(crate::http::FakeGate {
                    to: self.site.addr,
                    settings: settings.iter().map(|(s, k, v)| (*s, k.clone(), v.replace("{addr}", &addr))).collect(),
                    calls: calls.clone(),
                }) as Arc<dyn crate::http::SourceGate>
            }),
        };
        self.w = Some(Worker::spawn(cfg, move |e| {
            let _ = tx.send(e);
        }));
        self.rx = rx;
        self.until_idle()
    }

    fn until_idle(&self) -> Vec<Event> {
        let mut out = Vec::new();
        loop {
            match self.rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Event::Idle) => return out,
                Ok(e) => out.push(e),
                Err(RecvTimeoutError::Timeout) => panic!("the worker never went idle; it said {out:?}"),
                Err(RecvTimeoutError::Disconnected) => panic!("the worker stopped; it said {out:?}"),
            }
        }
    }

    fn wait_for(&self, what: &str, pred: impl Fn(&Event) -> bool) -> Event {
        loop {
            match self.rx.recv_timeout(Duration::from_secs(10)) {
                Ok(e) if pred(&e) => return e,
                Ok(_) => {}
                Err(_) => panic!("never saw {what}"),
            }
        }
    }

    /// Sends a job and gives back everything the worker said until it was idle again.
    fn job(&mut self, j: Job) -> Vec<Event> {
        while self.rx.try_recv().is_ok() {}
        self.w.as_ref().unwrap().send(j);
        self.until_idle()
    }

    fn poke(&mut self) -> Vec<Event> {
        self.job(Job::Poke)
    }

    fn account(&self, tracker: i32, token: &str) {
        let renew = (tracker == MYANIMELIST).then(|| Token::new("ren-1".into()));
        save_account(&self.dir, &Account { tracker, token: Token::new(token.into()), renew, expires_ms: 0, expired: false, user: String::new(), client: None }).unwrap();
    }

    /// An account that already knows the site's name for the person.
    fn account_of(&self, tracker: i32, token: &str, user: &str) {
        save_account(&self.dir, &Account { tracker, token: Token::new(token.into()), renew: None, expires_ms: 0, expired: false, user: user.into(), client: None }).unwrap();
    }

    fn link(&self, manga: i64, tracker: i32, total: i32) {
        let l = TrackLink { tracker_id: tracker, remote_id: 1001, title: "Frieren".into(), total_chapters: total, ..Default::default() };
        store::save_link(&self.conn, manga, &l).unwrap();
    }

    fn wish(&self, manga: i64, tracker: i32, field: Field, value: f64, at: i64) -> Wish {
        let w = Wish {
            manga_id: manga,
            tracker,
            media: Media::Manga,
            field,
            value,
            by_hand: false,
            title: "Frieren".into(),
            not_before_ms: 0,
            first_read_ms: 0,
            tz_offset_ms: 0,
        };
        store::put_wish(&self.conn, &w, at).unwrap();
        w
    }

    fn put(&self, w: &Wish, at: i64) {
        store::put_wish(&self.conn, w, at).unwrap();
    }

    /// Puts a gate in front of the extension requests and starts the worker again; gives back the count of what went through it.
    fn with_gate(&mut self, settings: &[(i64, &str, &str)]) -> Arc<std::sync::atomic::AtomicUsize> {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        self.gate = Some((settings.iter().map(|(s, k, v)| (*s, k.to_string(), v.to_string())).collect(), calls.clone()));
        self.spawn();
        calls
    }

    /// Where a title is kept: its extension source and its address there.
    fn title(&self, manga: i64, source: i64, url: &str) {
        self.conn.execute("UPDATE manga SET source_id = ?2, url = ?3 WHERE id = ?1", rusqlite::params![manga, source, url]).unwrap();
    }

    fn bodies(&self) -> Vec<String> {
        self.site.bodies.lock().unwrap().clone()
    }

    fn seen(&self) -> Vec<String> {
        self.site.seen.lock().unwrap().clone()
    }

    fn log(&self) -> Vec<store::LogRow> {
        store::log_rows(&self.conn, 100).unwrap()
    }
}

impl Drop for H {
    fn drop(&mut self) {
        self.w = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn has(evs: &[Event], f: impl Fn(&Event) -> bool) -> bool {
    evs.iter().any(f)
}

fn state_of(address: &str) -> String {
    address.split("state=").nth(1).unwrap().split('&').next().unwrap().to_string()
}

#[test]
fn a_worker_with_no_account_sends_nothing() {
    let net = Arc::new(CountingNet::default());
    let mut h = H::build(clk!(), vec![], Platform::Phone, 0, Some(net.clone()));
    for m in 1..=3 {
        h.link(m, ANILIST, 120);
        h.wish(m, ANILIST, Field::Progress, 10.0, T0);
    }
    let evs = h.poke();
    assert_eq!(net.count(), 0);
    assert_eq!(h.site.count(), 0);
    assert!(has(&evs, |e| matches!(e, Event::Waiting { count: 3 })), "{evs:?}");
    assert_eq!(store::waiting(&h.conn).unwrap(), 3, "nothing is dropped");
}

#[test]
fn offline_then_online_sends_once_it_can() {
    let clk = clk!();
    let mut h = H::new(clk, vec![FakeAnswer::Offline, FakeAnswer::Json(200, ENTRY_5), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Progress, 43.0, T0);
    let evs = h.poke();
    assert!(has(&evs, |e| matches!(e, Event::Waiting { count: 1 })), "{evs:?}");
    assert_eq!(h.log()[0].result, LogResult::Waiting);
    assert_eq!(h.log()[0].why, "no connection or the site had a problem");
    assert_eq!(h.site.count(), 1);
    // too early: still waiting its minute
    assert!(h.poke().iter().all(|e| !matches!(e, Event::Changed { .. })));
    assert_eq!(h.site.count(), 1);
    (clk.set)(T0 + 60_001);
    let evs = h.poke();
    assert!(has(&evs, |e| matches!(e, Event::Waiting { count: 0 })), "{evs:?}");
    assert!(has(&evs, |e| matches!(e, Event::Changed { manga_id: 1 })));
    assert_eq!(h.seen(), vec!["POST /", "POST /", "POST /"]);
    assert!(h.bodies()[2].contains("SaveMediaListEntry") && h.bodies()[2].contains("\"progress\":43"), "{}", h.bodies()[2]);
    assert_eq!(h.log()[0].result, LogResult::Sent);
    let l = store::get_link(&h.conn, 1, ANILIST).unwrap().unwrap();
    assert_eq!((l.last_chapter_read, l.synced_at), (43.0, T0 + 60_001));
}

#[test]
fn too_many_requests_waits_what_the_site_says() {
    let mut h = H::new(clk!(), vec![FakeAnswer::TooMany(42)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(store::queue_items(&h.conn).unwrap()[0].next_ms, T0 + 42_000);
    assert_eq!(h.log()[0].why, "the site asked to slow down");
}

#[test]
fn signed_out_pauses_one_tracker_not_the_other() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(401, "{}"), FakeAnswer::Json(200, MAL_ENTRY), FakeAnswer::Json(200, MAL_SAVED)]);
    h.account(ANILIST, "tok-a");
    h.account(MYANIMELIST, "tok-m");
    h.link(1, ANILIST, 120);
    h.link(2, MYANIMELIST, 120);
    h.wish(1, ANILIST, Field::Progress, 43.0, T0);
    h.wish(2, MYANIMELIST, Field::Progress, 43.0, T0 + 1);
    let evs = h.poke();
    assert!(has(&evs, |e| matches!(e, Event::NeedsSignIn { tracker: 2 })), "{evs:?}");
    assert_eq!(h.seen().len(), 3);
    assert!(h.seen()[2].starts_with("PUT /v2/manga/1001/my_list_status"), "{:?}", h.seen());
    let items = store::queue_items(&h.conn).unwrap();
    assert_eq!(items.len(), 1, "the other tracker's was sent");
    assert_eq!(items[0].wish.tracker, ANILIST);
    assert!(store::due(&h.conn, T0 + 100 * DAY).unwrap().is_empty(), "the signed-out tracker is paused");
    let accts = load_accounts(&h.dir);
    assert!(accts.iter().find(|a| a.tracker == ANILIST).unwrap().expired);
    assert!(!accts.iter().find(|a| a.tracker == MYANIMELIST).unwrap().expired);
}

#[test]
fn a_list_ahead_of_the_app_is_never_lowered() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_50)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Progress, 42.0, T0);
    h.poke();
    assert_eq!(h.site.count(), 1, "only the read, no save");
    let row = &h.log()[0];
    assert_eq!((row.result, row.why.as_str()), (LogResult::Skipped, "the list is already further"));
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
    assert_eq!(store::get_link(&h.conn, 1, ANILIST).unwrap().unwrap().last_chapter_read, 50.0, "the link shows where the list is");
}

#[test]
fn a_typed_lower_number_is_sent() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_50), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    let mut w = h.wish(1, ANILIST, Field::Progress, 42.0, T0);
    w.by_hand = true;
    h.put(&w, T0);
    h.poke();
    assert_eq!(h.site.count(), 2);
    assert!(h.bodies()[1].contains("\"progress\":42"), "{}", h.bodies()[1]);
}

#[test]
fn a_restart_keeps_waiting_items() {
    let clk = clk!();
    let mut h = H::new(clk, vec![FakeAnswer::Json(200, ENTRY_5), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    let mut w = h.wish(1, ANILIST, Field::Progress, 43.0, T0);
    w.not_before_ms = T0 + 10_000;
    h.put(&w, T0);
    h.poke();
    assert_eq!(h.site.count(), 0);
    h.w = None; // stops it
    (clk.set)(T0 + 10_001);
    let evs = h.spawn();
    assert_eq!(h.site.count(), 2, "{evs:?}");
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
}

#[test]
fn the_same_field_twice_sends_once() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_5), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Progress, 10.0, T0);
    h.wish(1, ANILIST, Field::Progress, 12.0, T0 + 1);
    h.poke();
    assert_eq!(h.seen().len(), 2);
    assert!(h.bodies()[1].contains("\"progress\":12"), "{}", h.bodies()[1]);
}

#[test]
fn first_progress_starts_reading_and_sets_the_start_date() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_PLANNED), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    let mut w = h.wish(1, ANILIST, Field::Progress, 1.0, T0);
    w.first_read_ms = from_ymd(2025, 3, 5, 0) + 3_600_000;
    h.put(&w, T0);
    h.poke();
    let body = &h.bodies()[1];
    assert!(body.contains("\"status\":\"CURRENT\""), "{body}");
    assert!(body.contains("\"startedAt\":{\"year\":2025,\"month\":3,\"day\":5}"), "{body}");
}

#[test]
fn a_start_date_set_by_progress_is_the_local_day() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_PLANNED), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    let mut w = h.wish(1, ANILIST, Field::Progress, 1.0, T0);
    // 17:30 on 11 March in UTC is 00:30 on 12 March at +7 hours
    w.first_read_ms = from_ymd(2025, 3, 11, 0) + 17 * 3_600_000 + 1_800_000;
    w.tz_offset_ms = 7 * 3_600_000;
    h.put(&w, T0);
    h.poke();
    let body = &h.bodies()[1];
    assert!(body.contains("\"startedAt\":{\"year\":2025,\"month\":3,\"day\":12}"), "{body}");
}

#[test]
fn reaching_the_total_completes_and_sets_the_finish_date() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_100), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Progress, 120.0, T0);
    h.poke();
    let body = &h.bodies()[1];
    assert!(body.contains("\"status\":\"COMPLETED\""), "{body}");
    assert!(body.contains("\"completedAt\":{\"year\":2025,\"month\":3,\"day\":12}"), "{body}");

    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_REPEATING), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Progress, 120.0, T0);
    h.poke();
    let body = &h.bodies()[1];
    assert!(body.contains("\"status\":\"COMPLETED\""), "{body}");
    assert!(!body.contains("completedAt\":{\"year\":2025"), "a finish date that is already there stays: {body}");
}

#[test]
fn a_film_is_one_episode() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_NONE), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 1);
    let mut w = h.wish(1, ANILIST, Field::Progress, 1.0, T0);
    w.media = Media::Anime;
    h.put(&w, T0);
    h.poke();
    let body = &h.bodies()[1];
    assert!(body.contains("mediaId") && body.contains("\"status\":\"COMPLETED\""), "{body}");
}

#[test]
fn stuck_after_fourteen_days_stays_visible() {
    let clk = clk!();
    let mut h = H::new(clk, vec![FakeAnswer::Offline]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Progress, 12.0, T0);
    (clk.set)(T0 + STUCK_AFTER_MS);
    let evs = h.poke();
    let item = &store::queue_items(&h.conn).unwrap()[0];
    assert!(item.stuck);
    assert_eq!(store::waiting(&h.conn).unwrap(), 1);
    assert!(has(&evs, |e| matches!(e, Event::Waiting { count: 1 })), "{evs:?}");
    assert_eq!(h.log()[0].result, LogResult::Stuck);
    // it is not tried again by itself, but a hand retry sends it
    let n = h.site.count();
    (clk.set)(T0 + STUCK_AFTER_MS + 30 * DAY);
    h.poke();
    assert_eq!(h.site.count(), n);
    h.job(Job::RetryNow);
    assert!(h.site.count() > n);
    h.job(Job::DropItem { id: item.id });
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
}

#[test]
fn signing_out_drops_that_trackers_items() {
    let net = Arc::new(CountingNet::default());
    let mut h = H::build(clk!(), vec![], Platform::Phone, 0, Some(net.clone()));
    h.account(ANILIST, "tok-a");
    for m in 1..=3 {
        h.link(m, ANILIST, 120);
        let mut w = h.wish(m, ANILIST, Field::Progress, 10.0, T0);
        w.not_before_ms = T0 + 100 * DAY; // held, so nothing is sent before the sign-out
        h.put(&w, T0);
    }
    h.wish(4, MYANIMELIST, Field::Progress, 10.0, T0 + 100 * DAY);
    let evs = h.job(Job::SignOut { tracker: ANILIST });
    assert!(has(&evs, |e| matches!(e, Event::SignedOut { tracker: 2, dropped: 3 })), "{evs:?}");
    assert!(load_accounts(&h.dir).is_empty(), "the account file is gone");
    assert_eq!(store::waiting(&h.conn).unwrap(), 1, "the other site's item stays");
    assert_eq!(net.count(), 0);
}

#[test]
fn a_phone_sign_in_ends_signed_in() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, VIEWER)]);
    let evs = h.job(Job::SignIn { tracker: ANILIST });
    let address = evs
        .iter()
        .find_map(|e| match e {
            Event::OpenAddress { tracker: 2, address } => Some(address.expose().to_string()),
            _ => None,
        })
        .expect("an address to open");
    assert!(address.starts_with("https://anilist.co/api/v2/oauth/authorize?client_id=test-client"));
    let back = format!("holomanga://anilist-auth#access_token=tok-9&token_type=Bearer&expires_in=31536000&state={}", state_of(&address));
    let evs = h.job(Job::Returned { address: Token::new(back) });
    match evs.iter().find(|e| matches!(e, Event::SignedIn { .. })) {
        Some(Event::SignedIn { tracker, name, score }) => assert_eq!((*tracker, name.as_str(), *score), (2, "Holo Tester", crate::trackers::ScoreFormat::Point10Decimal)),
        _ => panic!("not signed in: {evs:?}"),
    }
    let accts = load_accounts(&h.dir);
    assert_eq!(accts.len(), 1);
    assert_eq!(accts[0].token.expose(), "tok-9");
    assert_eq!(accts[0].expires_ms, T0 + 31_536_000_000);
}

#[test]
fn a_return_that_does_not_match_fails_in_plain_words() {
    let mut h = H::new(clk!(), vec![]);
    h.job(Job::SignIn { tracker: ANILIST });
    let evs = h.job(Job::Returned { address: Token::new("holomanga://anilist-auth#access_token=tok-9&state=wrong".into()) });
    match evs.iter().find(|e| matches!(e, Event::SignInFailed { .. })) {
        Some(Event::SignInFailed { tracker, why }) => {
            assert_eq!(*tracker, 2);
            assert!(!why.is_empty() && !why.contains("tok-9") && !why.contains("wrong") && !why.contains("://"), "{why}");
        }
        _ => panic!("{evs:?}"),
    }
    assert!(load_accounts(&h.dir).is_empty());
    assert_eq!(h.site.count(), 0);
}

#[test]
fn a_desktop_sign_in_comes_back_through_the_listener() {
    let port = free_port();
    let mut h = H::build(clk!(), vec![FakeAnswer::Json(200, MAL_TOKENS), FakeAnswer::Json(200, MAL_ME)], Platform::Desktop, port, None);
    let evs = h.job(Job::SignIn { tracker: MYANIMELIST });
    let address = evs
        .iter()
        .find_map(|e| match e {
            Event::OpenAddress { address, .. } => Some(address.expose().to_string()),
            _ => None,
        })
        .expect("an address to open");
    let st = state_of(&address);
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("the listener is open during a sign-in");
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "GET /myanimelist?code=code-1&state={st} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
    let mut page = String::new();
    let _ = s.read_to_string(&mut page);
    assert!(page.contains(crate::loopback::SIGNED_IN_PAGE_WORDS), "{page}");
    match h.wait_for("a sign-in", |e| matches!(e, Event::SignedIn { .. })) {
        Event::SignedIn { tracker, name, .. } => assert_eq!((tracker, name.as_str()), (1, "Holo Tester")),
        _ => unreachable!(),
    }
    assert_eq!(load_accounts(&h.dir)[0].token.expose(), "tok-mal-1");
    assert!(h.seen()[0].starts_with("POST /v1/oauth2/token"), "{:?}", h.seen());
    // it closed after the return
    std::thread::sleep(Duration::from_millis(300));
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

/// A desktop sign-in through the real listener: the browser's own request shape goes to the port,
/// and the worker must end signed in having sent the exchange the site's docs describe.
fn listener_sign_in(tracker: i32, answers: Vec<FakeAnswer>, shape: &str) -> (H, String) {
    let port = free_port();
    let mut h = H::build(clk!(), answers, Platform::Desktop, port, None);
    let evs = h.job(Job::SignIn { tracker });
    let address = evs.iter().find_map(|e| match e { Event::OpenAddress { address, .. } => Some(address.expose().to_string()), _ => None }).expect("an address to open");
    let target = if shape.contains("{st}") { shape.replace("{st}", &state_of(&address)) } else { shape.to_string() };
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("the listener is open during a sign-in");
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: keep-alive\r\nAccept: text/html\r\n\r\n").unwrap();
    let mut page = String::new();
    let _ = s.read_to_string(&mut page);
    (h, page)
}

const HIKKA_REFERENCE: &str = "5f1c1f0e-8d3a-4c52-9a53-0c8f2f6f9a11";

#[test]
fn a_hikka_return_without_state_comes_back_through_the_listener() {
    let (h, page) = listener_sign_in(crate::trackers::HIKKA, vec![FakeAnswer::Json(200, include_str!("../testdata/hikka_token.json")), FakeAnswer::Json(200, include_str!("../testdata/hikka_me.json"))], &format!("/hikka?reference={HIKKA_REFERENCE}"));
    assert!(page.starts_with("HTTP/1.1 200") && page.contains(crate::loopback::SIGNED_IN_PAGE_WORDS), "{page}");
    h.wait_for("a sign-in", |e| matches!(e, Event::SignedIn { tracker: 10, .. }));
    assert_eq!(h.seen()[0], "POST /auth/token");
    let b: serde_json::Value = serde_json::from_str(&h.bodies()[0]).unwrap();
    assert_eq!((b["request_reference"].as_str(), b["client_secret"].as_str()), (Some(HIKKA_REFERENCE), Some("test-secret")));
    assert_eq!(load_accounts(&h.dir)[0].token.expose(), "tok-hk-1");
}

#[test]
fn a_comick_return_with_the_issuer_comes_back_through_the_listener() {
    let (h, page) = listener_sign_in(crate::trackers::COMICK, vec![FakeAnswer::Json(200, include_str!("../testdata/comick_tokens.json")), FakeAnswer::Json(200, include_str!("../testdata/comick_me.json"))], "/comick?code=made-up-code&state={st}&iss=https%3A%2F%2Fcomick.dev%2Fapi%2Fauth");
    assert!(page.contains(crate::loopback::SIGNED_IN_PAGE_WORDS), "{page}");
    h.wait_for("a sign-in", |e| matches!(e, Event::SignedIn { tracker: 12, .. }));
    assert_eq!(h.seen()[0], "POST /api/auth/oauth2/token");
    assert!(h.bodies()[0].contains("code=made-up-code") && h.bodies()[0].contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A47821%2Fcomick"), "{}", h.bodies()[0]);
}

#[test]
fn a_mangabaka_return_with_the_issuer_comes_back_through_the_listener() {
    let (h, page) = listener_sign_in(crate::trackers::MANGABAKA, vec![FakeAnswer::Json(200, include_str!("../testdata/baka_tokens.json")), FakeAnswer::Json(200, include_str!("../testdata/baka_profile.json"))], "/mangabaka?code=made-up-code&state={st}&iss=https%3A%2F%2Fmangabaka.org%2Fauth");
    assert!(page.contains(crate::loopback::SIGNED_IN_PAGE_WORDS), "{page}");
    h.wait_for("a sign-in", |e| matches!(e, Event::SignedIn { .. }));
    assert!(h.bodies()[0].contains("code=made-up-code") && h.bodies()[0].contains("code_verifier="), "{}", h.bodies()[0]);
}

#[test]
fn a_bangumi_return_comes_back_through_the_listener() {
    let (h, page) = listener_sign_in(crate::trackers::BANGUMI, vec![FakeAnswer::Json(200, MAL_TOKENS), FakeAnswer::Json(200, r#"{"username":"holo","nickname":"Holo"}"#)], "/bangumi?code=made-up-code&state={st}");
    assert!(page.contains(crate::loopback::SIGNED_IN_PAGE_WORDS), "{page}");
    h.wait_for("a sign-in", |e| matches!(e, Event::SignedIn { .. }));
    assert!(h.bodies()[0].contains("client_secret=secret-desktop") && h.bodies()[0].contains("code=made-up-code"), "{}", h.bodies()[0]);
}

#[test]
fn a_shikimori_return_comes_back_through_the_listener() {
    let (h, page) = listener_sign_in(crate::trackers::SHIKIMORI, vec![FakeAnswer::Json(200, include_str!("../testdata/shiki_tokens.json")), FakeAnswer::Json(200, include_str!("../testdata/shiki_user.json"))], "/shikimori?code=made-up-code&state={st}");
    assert!(page.contains(crate::loopback::SIGNED_IN_PAGE_WORDS), "{page}");
    h.wait_for("a sign-in", |e| matches!(e, Event::SignedIn { .. }));
}

#[test]
fn a_pasted_hikka_address_without_state_signs_in() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/hikka_token.json")), FakeAnswer::Json(200, include_str!("../testdata/hikka_me.json"))]);
    h.job(Job::SignIn { tracker: crate::trackers::HIKKA });
    let evs = h.job(Job::Returned { address: Token::new(format!("http://127.0.0.1:47821/hikka?reference={HIKKA_REFERENCE}")) });
    assert!(has(&evs, |e| matches!(e, Event::SignedIn { tracker: 10, .. })), "{evs:?}");
}

#[test]
fn the_listener_is_not_opened_on_the_phone_and_not_without_a_sign_in() {
    let port = free_port();
    let mut h = H::build(clk!(), vec![], Platform::Desktop, port, None);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "nothing listens before a sign-in");
    h.job(Job::SignIn { tracker: MYANIMELIST });
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
    h.job(Job::CancelSignIn);
    std::thread::sleep(Duration::from_millis(200));
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "cancelling closes it");

    let port = free_port();
    let mut p = H::build(clk!(), vec![], Platform::Phone, port, None);
    p.job(Job::SignIn { tracker: MYANIMELIST });
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn a_taken_port_is_told_in_one_plain_line_and_opens_no_browser() {
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let mut h = H::build(clk!(), vec![], Platform::Desktop, port, None);
    let evs = h.job(Job::SignIn { tracker: MYANIMELIST });
    assert!(!has(&evs, |e| matches!(e, Event::OpenAddress { .. })), "{evs:?}");
    match evs.iter().find(|e| matches!(e, Event::SignInFailed { .. })) {
        Some(Event::SignInFailed { tracker: 1, why }) => assert!(why.contains(&port.to_string()) && why.ends_with("try again.") && !why.contains('\n'), "{why}"),
        _ => panic!("{evs:?}"),
    }
    // nothing is left waiting
    let evs = h.job(Job::Returned { address: Token::new("http://127.0.0.1:47821/myanimelist?code=c&state=x".into()) });
    assert!(has(&evs, |e| matches!(e, Event::SignInFailed { .. })), "{evs:?}");
}

#[test]
fn a_listener_that_runs_out_of_time_says_so_with_a_way_to_try_again() {
    let port = free_port();
    let mut h = H::build(clk!(), vec![], Platform::Desktop, port, None);
    h.wait = Duration::from_millis(300);
    h.spawn();
    h.job(Job::SignIn { tracker: crate::trackers::COMICK });
    match h.wait_for("a timeout", |e| matches!(e, Event::SignInFailed { .. })) {
        Event::SignInFailed { tracker, why } => assert_eq!((tracker, why.as_str()), (12, "The sign-in took too long. Try again.")),
        _ => unreachable!(),
    }
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "the port is free again");
}

#[test]
fn a_cancelled_sign_in_does_not_report_a_timeout() {
    let port = free_port();
    let mut h = H::build(clk!(), vec![], Platform::Desktop, port, None);
    h.wait = Duration::from_millis(300);
    h.spawn();
    h.job(Job::SignIn { tracker: crate::trackers::COMICK });
    h.job(Job::CancelSignIn);
    std::thread::sleep(Duration::from_millis(600));
    let said: Vec<Event> = h.rx.try_iter().collect();
    assert!(!said.iter().any(|e| matches!(e, Event::SignInFailed { .. })), "{said:?}");
}

#[test]
fn mal_renews_once_then_sends() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, MAL_TOKENS), FakeAnswer::Json(200, MAL_ENTRY), FakeAnswer::Json(200, MAL_SAVED)]);
    save_account(&h.dir, &Account { tracker: MYANIMELIST, token: Token::new("tok-old".into()), renew: Some(Token::new("ren-1".into())), expires_ms: T0 - 1000, expired: false, user: String::new(), client: None }).unwrap();
    h.link(1, MYANIMELIST, 120);
    h.wish(1, MYANIMELIST, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(h.seen().len(), 3, "{:?}", h.seen());
    assert!(h.seen()[0].starts_with("POST /v1/oauth2/token"));
    assert!(h.seen()[2].starts_with("PUT /v2/manga/1001/my_list_status"));
    assert!(h.bodies()[0].contains("grant_type=refresh_token"));
    let a = &load_accounts(&h.dir)[0];
    assert_eq!(a.token.expose(), "tok-mal-1");
    assert!(a.expires_ms > T0);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
}

#[test]
fn a_token_ending_within_five_minutes_is_renewed_first() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, MAL_TOKENS), FakeAnswer::Json(200, MAL_ENTRY), FakeAnswer::Json(200, MAL_SAVED)]);
    save_account(&h.dir, &Account { tracker: MYANIMELIST, token: Token::new("tok-old".into()), renew: Some(Token::new("ren-1".into())), expires_ms: T0 + 240_000, expired: false, user: String::new(), client: None }).unwrap();
    h.link(1, MYANIMELIST, 120);
    h.wish(1, MYANIMELIST, Field::Progress, 43.0, T0);
    h.poke();
    assert!(h.seen()[0].starts_with("POST /v1/oauth2/token"), "{:?}", h.seen());
    assert!(h.seen()[2].starts_with("PUT /v2/manga/1001/my_list_status"), "{:?}", h.seen());
}

#[test]
fn a_token_with_more_than_five_minutes_left_is_not_renewed() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, MAL_ENTRY), FakeAnswer::Json(200, MAL_SAVED)]);
    save_account(&h.dir, &Account { tracker: MYANIMELIST, token: Token::new("tok-old".into()), renew: Some(Token::new("ren-1".into())), expires_ms: T0 + 400_000, expired: false, user: String::new(), client: None }).unwrap();
    h.link(1, MYANIMELIST, 120);
    h.wish(1, MYANIMELIST, Field::Progress, 43.0, T0);
    h.poke();
    assert!(h.seen()[0].starts_with("GET /v2/manga/1001"), "{:?}", h.seen());
    assert_eq!(h.seen().len(), 2);
}

#[test]
fn a_password_job_prints_no_password() {
    assert!(!format!("{:?}", Job::SignInPassword { tracker: 3, user: Token::new("u-leak".into()), password: Token::new("pw-leak".into()) }).contains("leak"));
}

#[test]
fn a_sign_in_keeps_the_sites_user() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, VIEWER)]);
    let evs = h.job(Job::SignIn { tracker: ANILIST });
    let address = evs.iter().find_map(|e| match e { Event::OpenAddress { address, .. } => Some(address.expose().to_string()), _ => None }).unwrap();
    let st = state_of(&address);
    h.job(Job::Returned { address: Token::new(format!("holomanga://anilist-auth#access_token=tok-9&expires_in=60&state={st}")) });
    assert_eq!(load_accounts(&h.dir)[0].user, "2001");
}

#[test]
fn a_refused_renewal_asks_for_a_new_sign_in() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(400, r#"{"error":"invalid_grant"}"#)]);
    save_account(&h.dir, &Account { tracker: MYANIMELIST, token: Token::new("tok-old".into()), renew: Some(Token::new("ren-1".into())), expires_ms: T0 - 1000, expired: false, user: String::new(), client: None }).unwrap();
    h.link(1, MYANIMELIST, 120);
    h.wish(1, MYANIMELIST, Field::Progress, 43.0, T0);
    let evs = h.poke();
    assert!(has(&evs, |e| matches!(e, Event::NeedsSignIn { tracker: 1 })), "{evs:?}");
    assert_eq!(store::waiting(&h.conn).unwrap(), 1, "kept");
    assert!(load_accounts(&h.dir)[0].expired);
}

#[test]
fn a_search_by_id_asks_for_that_one() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/anilist_search_manga.json"))]);
    h.account(ANILIST, "tok-a");
    let evs = h.job(Job::Search { tracker: ANILIST, media: Media::Manga, query: "id:1001".into(), ticket: 7 });
    match evs.iter().find(|e| matches!(e, Event::Found { .. })) {
        Some(Event::Found { ticket, tracker, results }) => {
            assert_eq!((*ticket, *tracker), (7, 2));
            assert!(!results.as_ref().unwrap().is_empty());
        }
        _ => panic!("{evs:?}"),
    }
    assert!(h.bodies()[0].contains("1001") && !h.bodies()[0].contains("\"search\""), "{}", h.bodies()[0]);
}

#[test]
fn a_search_by_words_asks_with_the_words_and_not_signed_in_says_so() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/anilist_search_manga.json"))]);
    let evs = h.job(Job::Search { tracker: ANILIST, media: Media::Manga, query: "frieren".into(), ticket: 1 });
    assert!(has(&evs, |e| matches!(e, Event::Found { results: Err(_), .. })), "{evs:?}");
    assert_eq!(h.site.count(), 0);
    h.account(ANILIST, "tok-a");
    h.job(Job::Search { tracker: ANILIST, media: Media::Manga, query: "frieren".into(), ticket: 2 });
    assert!(h.bodies()[0].contains("frieren"));
}

#[test]
fn looking_at_a_title_reads_its_entry() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_5), FakeAnswer::Json(500, "{}")]);
    h.account(ANILIST, "tok-a");
    let found = Found { remote_id: 1001, title: "Frieren".into(), ..Default::default() };
    let evs = h.job(Job::Look { manga_id: 1, tracker: ANILIST, media: Media::Manga, found: found.clone() });
    match evs.iter().find(|e| matches!(e, Event::Looked { .. })) {
        Some(Event::Looked { manga_id, entry, .. }) => assert_eq!((*manga_id, entry.as_ref().unwrap().progress), (1, 5)),
        _ => panic!("{evs:?}"),
    }
    let evs = h.job(Job::Look { manga_id: 1, tracker: ANILIST, media: Media::Manga, found });
    assert!(has(&evs, |e| matches!(e, Event::LookFailed { manga_id: 1, tracker: 2, .. })), "{evs:?}");
}

#[test]
fn a_remove_wish_removes_the_entry_even_after_the_link_is_gone() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_5), FakeAnswer::Json(200, r#"{"data":{"DeleteMediaListEntry":{"deleted":true}}}"#)]);
    h.account(ANILIST, "tok-a");
    // no link row: the wish carries the site's own number
    h.wish(1, ANILIST, Field::Remove, 1001.0, T0);
    h.poke();
    assert!(h.bodies()[1].contains("DeleteMediaListEntry") && h.bodies()[1].contains("5001"), "{}", h.bodies()[1]);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
}

const KITSU_HELD: &str = r#"{"data":{"findMangaById":{"id":"1001","chapterCount":120,"myLibraryEntry":{"id":"5001","private":true,"progress":42,"rating":16,"status":"ON_HOLD","startedAt":"2025-03-12T12:00:00Z","finishedAt":null}}}}"#;
const KITSU_HELD_SAVED: &str = r#"{"data":{"libraryEntry":{"update":{"errors":null,"libraryEntry":{"id":"5001","private":true,"progress":43,"rating":16,"status":"ON_HOLD","startedAt":"2025-03-12T12:00:00Z","finishedAt":null}}}}}"#;

#[test]
fn a_kitsu_progress_change_keeps_the_lists_status_and_privacy_through_the_worker() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, KITSU_HELD), FakeAnswer::Json(200, KITSU_HELD_SAVED)]);
    h.account(crate::trackers::KITSU, "tok-k");
    h.link(1, crate::trackers::KITSU, 120);
    h.wish(1, crate::trackers::KITSU, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["POST /api/graphql", "POST /api/graphql"]);
    let b = &h.bodies()[1];
    assert!(b.contains("\"progress\":43") && b.contains("\"status\":\"ON_HOLD\"") && b.contains("\"private\":true") && b.contains("\"id\":\"5001\""), "{b}");
    let l = store::get_link(&h.conn, 1, crate::trackers::KITSU).unwrap().unwrap();
    assert_eq!((l.last_chapter_read, l.status, l.library_id, l.private), (43.0, 3, 5001, true));
    assert_eq!(h.log()[0].result, LogResult::Sent);
}

#[test]
fn removing_a_kitsu_entry_that_is_already_gone_is_done() {
    let gone = include_str!("../testdata/kitsu_remove_gone.json");
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, KITSU_HELD), FakeAnswer::Json(500, gone)]);
    h.account(crate::trackers::KITSU, "tok-k");
    h.wish(1, crate::trackers::KITSU, Field::Remove, 1001.0, T0);
    h.poke();
    assert!(h.bodies()[1].contains("delete") && h.bodies()[1].contains("5001"), "{}", h.bodies()[1]);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0, "nothing is left waiting");
    assert_eq!(h.log()[0].result, LogResult::Sent);
}

const MU_ITEM: &str = include_str!("../testdata/mu_list_item.json");
const MU_RATING: &str = include_str!("../testdata/mu_rating.json");

#[test]
fn a_404_list_item_means_add_it() {
    let mu = crate::trackers::MANGAUPDATES;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(404, r#"{"status":"exception","reason":"not on the list"}"#), FakeAnswer::Json(200, "{}"), FakeAnswer::Json(200, "{}")]);
    h.account(mu, "tok-m");
    h.link(1, mu, 0);
    h.wish(1, mu, Field::Progress, 3.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /v1/lists/series/1001", "POST /v1/lists/series", "POST /v1/lists/series/update"]);
    assert!(h.bodies()[1].contains("\"list_id\":0") && h.bodies()[1].contains("1001"), "{}", h.bodies()[1]);
    assert!(h.bodies()[2].contains("\"chapter\":3"), "{}", h.bodies()[2]);
    assert_eq!(h.log()[0].result, LogResult::Sent);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0, "added, not stuck");
    let l = store::get_link(&h.conn, 1, mu).unwrap().unwrap();
    assert_eq!((l.status, l.last_chapter_read), (0, 3.0), "the Reading list is a real status");
}

#[test]
fn an_entry_and_its_score_are_read_and_written_in_their_own_steps() {
    let mu = crate::trackers::MANGAUPDATES;
    let mut h = H::new(
        clk!(),
        vec![FakeAnswer::Json(200, MU_ITEM), FakeAnswer::Json(200, MU_RATING), FakeAnswer::Json(200, "{}"), FakeAnswer::Json(200, "{}")],
    );
    h.account(mu, "tok-m");
    h.link(1, mu, 0);
    h.wish(1, mu, Field::Progress, 43.0, T0);
    h.wish(1, mu, Field::Score, 7.5, T0 + 1);
    h.poke();
    assert_eq!(
        h.seen(),
        vec!["GET /v1/lists/series/1001", "GET /v1/series/1001/rating", "POST /v1/lists/series/update", "PUT /v1/series/1001/rating"],
        "in order"
    );
    assert!(h.bodies()[2].contains("\"chapter\":43") && h.bodies()[3].contains("\"rating\":7.5"), "{:?}", h.bodies());
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
    let l = store::get_link(&h.conn, 1, mu).unwrap().unwrap();
    assert_eq!((l.last_chapter_read, l.score, l.status), (43.0, 7.5, 0));
    assert!(h.log().iter().all(|r| r.result == LogResult::Sent), "{:?}", h.log());
}

#[test]
fn extra_requests_of_a_chain_are_sent_in_order_and_count_against_the_pace() {
    let mu = crate::trackers::MANGAUPDATES;
    // One body reads as a list item and shrugs as a rating and as a save: every request of every title gets it.
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, MU_ITEM), FakeAnswer::Same]);
    h.account(mu, "tok-m");
    for m in 1..=11 {
        h.link(m, mu, 0);
        h.wish(m, mu, Field::Progress, 43.0, T0 + m);
    }
    let evs = h.poke();
    // Three requests a title (item, rating, update) and thirty a minute: ten titles fit, the eleventh waits.
    assert_eq!(h.site.count(), 30, "{:?}", h.seen());
    assert_eq!(&h.seen()[..3], ["GET /v1/lists/series/1001", "GET /v1/series/1001/rating", "POST /v1/lists/series/update"]);
    assert!(has(&evs, |e| matches!(e, Event::Waiting { count: 1 })), "{evs:?}");
    assert_eq!(store::waiting(&h.conn).unwrap(), 1);
    (h.clk.set)(T0 + 60_001);
    h.poke();
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
    assert_eq!(h.site.count(), 33);
}

#[test]
fn a_score_the_site_refuses_does_not_hold_the_progress_back() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_5), FakeAnswer::Json(400, "{}"), FakeAnswer::Json(400, "{}"), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Score, 250.0, T0);
    h.wish(1, ANILIST, Field::Progress, 43.0, T0 + 1);
    h.poke();
    // read, the two together (refused), the score alone (refused), the progress alone (sent)
    assert_eq!(h.site.count(), 4, "{:?}", h.bodies());
    assert!(h.bodies()[3].contains("\"progress\":43") && !h.bodies()[3].contains("\"scoreRaw\":"), "{}", h.bodies()[3]);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0, "the refused one is not kept for retrying");
    let log = h.log();
    let failed: Vec<_> = log.iter().filter(|r| r.result == LogResult::Failed).collect();
    assert_eq!(failed.len(), 1, "{log:?}");
    assert_eq!((failed[0].what.as_str(), failed[0].why.as_str()), ("score 250", "the site refused it"));
    assert!(log.iter().any(|r| r.result == LogResult::Sent && r.what == "chapter 43"), "{log:?}");
    assert_eq!(store::get_link(&h.conn, 1, ANILIST).unwrap().unwrap().last_chapter_read, 43.0);
}

#[test]
fn a_lone_refused_change_is_failed_once_and_never_retried() {
    let clk = clk!();
    let mut h = H::new(clk, vec![FakeAnswer::Json(200, ENTRY_5), FakeAnswer::Json(400, "{}")]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Score, 250.0, T0);
    h.poke();
    assert_eq!(h.site.count(), 2);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
    assert_eq!(h.log()[0].result, LogResult::Failed);
    (clk.set)(T0 + 10 * DAY);
    h.poke();
    assert_eq!(h.site.count(), 2, "nothing is asked again");
}

#[test]
fn a_temporary_trouble_while_sending_one_by_one_keeps_the_rest_waiting() {
    let clk = clk!();
    let mut h = H::new(clk, vec![FakeAnswer::Json(200, ENTRY_5), FakeAnswer::Json(400, "{}"), FakeAnswer::Json(400, "{}"), FakeAnswer::Json(500, "{}")]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 120);
    h.wish(1, ANILIST, Field::Score, 250.0, T0);
    h.wish(1, ANILIST, Field::Progress, 43.0, T0 + 1);
    h.poke();
    let q = store::queue_items(&h.conn).unwrap();
    assert_eq!(q.len(), 1, "only the progress waits");
    assert_eq!((q[0].wish.field, q[0].tries), (Field::Progress, 1));
}

#[test]
fn a_wish_for_a_link_that_is_gone_is_logged_not_lost_silently() {
    let mut h = H::new(clk!(), vec![]);
    h.account(ANILIST, "tok-a");
    h.wish(1, ANILIST, Field::Progress, 10.0, T0);
    h.poke();
    assert_eq!(h.site.count(), 0);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
    assert_eq!(h.log()[0].result, LogResult::Skipped);
}

#[test]
fn sends_keep_to_the_trackers_rate() {
    let clk = clk!();
    let mut h = H::new(clk, vec![FakeAnswer::Json(200, ANI_BOTH)]);
    h.account(ANILIST, "tok-a");
    for m in 1..=30 {
        h.link(m, ANILIST, 120);
        h.wish(m, ANILIST, Field::Progress, 10.0, T0 + m);
    }
    h.poke();
    let first = h.site.count();
    assert!((20..=25).contains(&first), "sent {first} in a minute");
    let saves = h.bodies().iter().filter(|b| b.contains("SaveMediaListEntry")).count();
    assert_eq!(saves * 2, first);
    assert!(store::waiting(&h.conn).unwrap() > 0, "the rest wait");
    (clk.set)(T0 + 60_001);
    h.poke();
    assert!(h.site.count() > first);
    (clk.set)(T0 + 130_000);
    h.poke();
    assert_eq!(store::waiting(&h.conn).unwrap(), 0, "everything went in the end");
}

struct Capture;
static LOGS: Mutex<Vec<String>> = Mutex::new(Vec::new());
impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        LOGS.lock().unwrap().push(format!("{} {}", r.target(), r.args()));
    }
    fn flush(&self) {}
}

#[test]
fn no_log_line_carries_a_token() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = log::set_logger(&Capture);
        // Debug, not Trace: the network library prints the bytes of every request at Trace, which
        // includes the bearer token. The app's own loggers run at Info unless a developer asks.
        log::set_max_level(log::LevelFilter::Debug);
    });
    let clk = clk!();
    let mut h = H::new(
        clk,
        vec![
            FakeAnswer::Json(200, MAL_TOKENS), // the code swapped for tokens
            FakeAnswer::Json(200, MAL_ME),
            FakeAnswer::Json(200, MAL_ENTRY), // a send
            FakeAnswer::Json(200, MAL_SAVED),
            FakeAnswer::Json(200, MAL_TOKENS), // a renewal
            FakeAnswer::Json(200, MAL_ENTRY),
            FakeAnswer::Json(200, MAL_SAVED),
            FakeAnswer::Json(401, "{}"), // and a refusal
        ],
    );
    let evs = h.job(Job::SignIn { tracker: MYANIMELIST });
    let address = evs
        .iter()
        .find_map(|e| match e {
            Event::OpenAddress { address, .. } => Some(address.expose().to_string()),
            _ => None,
        })
        .unwrap();
    let st = state_of(&address);
    let pending = std::fs::read_to_string(h.dir.join("secrets/trackers/pending.json")).unwrap();
    let verifier = serde_json::from_str::<serde_json::Value>(&pending).unwrap()["verifier"].as_str().unwrap().to_string();
    h.job(Job::Returned { address: Token::new(format!("holomanga://myanimelist-auth?code=code-secret-1&state={st}")) });
    h.link(1, MYANIMELIST, 120);
    h.wish(1, MYANIMELIST, Field::Progress, 43.0, T0);
    h.poke();
    (clk.set)(T0 + 40 * DAY); // the access token has run out
    h.wish(1, MYANIMELIST, Field::Progress, 44.0, T0 + 40 * DAY);
    h.poke();
    h.wish(1, MYANIMELIST, Field::Progress, 45.0, T0 + 40 * DAY);
    h.poke();
    assert!(h.site.count() >= 7, "the whole run happened: {:?}", h.seen());
    let logs = LOGS.lock().unwrap().join("\n");
    for secret in ["tok-mal-1", "ref-mal-1", "code-secret-1", verifier.as_str(), st.as_str(), "tok-a"] {
        if let Some(l) = logs.lines().find(|l| l.contains(secret)) {
            let shown: String = l.chars().take(60).collect();
            panic!("a log line carried a secret (starts: {shown})");
        }
    }
}

#[test]
fn the_events_and_jobs_print_no_token() {
    let j = Job::Returned { address: Token::new("holomanga://x?code=tok-leak".into()) };
    let e = Event::OpenAddress { tracker: 1, address: Token::new("https://x/?state=tok-leak".into()) };
    assert!(!format!("{j:?} {e:?}").contains("tok-leak"));
}

// ---- Link library: the titles are searched one at a time at the site's pace ----

fn titles(n: usize) -> Vec<(i64, String)> {
    (1..=n as i64).map(|i| (i, format!("Title {i}"))).collect()
}

/// Reads events until none comes for `quiet` (the worker is waiting on the clock).
fn matched_until_quiet(h: &H, quiet: Duration) -> (Vec<i64>, bool) {
    let (mut ids, mut done) = (Vec::new(), false);
    while let Ok(e) = h.rx.recv_timeout(quiet) {
        match e {
            Event::Matched { manga_id, .. } => ids.push(manga_id),
            Event::MatchDone => done = true,
            _ => {}
        }
    }
    (ids, done)
}

#[test]
fn library_matching_keeps_to_the_trackers_rate() {
    let clk = clk!();
    let mut h = H::new(clk, vec![FakeAnswer::Json(200, include_str!("../testdata/anilist_search_manga.json")), FakeAnswer::Same]);
    h.account(ANILIST, "tok-a");
    while h.rx.try_recv().is_ok() {}
    h.w.as_ref().unwrap().send(Job::MatchLibrary { tracker: ANILIST, media: Media::Manga, titles: titles(30) });
    let (ids, done) = matched_until_quiet(&h, Duration::from_millis(600));
    assert_eq!(ids, (1..=25).collect::<Vec<i64>>(), "the first 25 go out in order");
    assert!(!done, "not done while five wait");
    assert_eq!(h.site.count(), 25, "at most 25 searches before the clock moves");
    (h.clk.set)(T0 + 61_000);
    h.w.as_ref().unwrap().send(Job::Poke);
    let (ids, done) = matched_until_quiet(&h, Duration::from_millis(600));
    assert_eq!(ids, (26..=30).collect::<Vec<i64>>());
    assert!(done, "the last event is MatchDone");
}

#[test]
fn library_matching_says_each_title_once_with_its_results_and_then_done() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/anilist_search_manga.json")), FakeAnswer::Same]);
    h.account(ANILIST, "tok-a");
    while h.rx.try_recv().is_ok() {}
    h.w.as_ref().unwrap().send(Job::MatchLibrary { tracker: ANILIST, media: Media::Manga, titles: vec![(7, "Frieren".into()), (9, "Berserk".into())] });
    let first = h.wait_for("the first match", |e| matches!(e, Event::Matched { .. }));
    assert!(matches!(first, Event::Matched { manga_id: 7, ref results } if !results.is_empty()), "{first:?}");
    let second = h.wait_for("the second match", |e| matches!(e, Event::Matched { .. }));
    assert!(matches!(second, Event::Matched { manga_id: 9, .. }), "{second:?}");
    h.wait_for("done", |e| matches!(e, Event::MatchDone));
    assert!(h.bodies()[0].contains("Frieren") && h.bodies()[1].contains("Berserk"), "{:?}", h.bodies());
}

#[test]
fn a_job_with_no_titles_stops_the_rest() {
    let clk = clk!();
    let mut h = H::new(clk, vec![FakeAnswer::Json(200, include_str!("../testdata/anilist_search_manga.json")), FakeAnswer::Same]);
    h.account(ANILIST, "tok-a");
    while h.rx.try_recv().is_ok() {}
    h.w.as_ref().unwrap().send(Job::MatchLibrary { tracker: ANILIST, media: Media::Manga, titles: titles(30) });
    let (ids, _) = matched_until_quiet(&h, Duration::from_millis(600));
    assert_eq!(ids.len(), 25);
    h.w.as_ref().unwrap().send(Job::MatchLibrary { tracker: ANILIST, media: Media::Manga, titles: Vec::new() });
    (h.clk.set)(T0 + 61_000);
    h.w.as_ref().unwrap().send(Job::Poke);
    let (ids, done) = matched_until_quiet(&h, Duration::from_millis(600));
    assert!(ids.is_empty() && !done, "nothing more is searched: {ids:?}");
    assert_eq!(h.site.count(), 25);
}

#[test]
fn library_matching_not_signed_in_stops_and_says_why() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, "{}")]);
    while h.rx.try_recv().is_ok() {}
    h.w.as_ref().unwrap().send(Job::MatchLibrary { tracker: ANILIST, media: Media::Manga, titles: titles(3) });
    let e = h.wait_for("the stop", |e| matches!(e, Event::MatchFailed { .. }));
    assert!(matches!(e, Event::MatchFailed { ref why } if !why.is_empty()), "{e:?}");
    assert_eq!(h.site.count(), 0);
}

#[test]
fn many_looks_keep_to_the_trackers_rate_and_all_get_answered() {
    let clk = clk!();
    let mut h = H::new(clk, vec![FakeAnswer::Json(200, ENTRY_5), FakeAnswer::Same]);
    h.account(ANILIST, "tok-a");
    while h.rx.try_recv().is_ok() {}
    for i in 1..=30 {
        h.w.as_ref().unwrap().send(Job::Look { manga_id: i, tracker: ANILIST, media: Media::Manga, found: Found { remote_id: 1001, title: "Frieren".into(), ..Default::default() } });
    }
    let count = |h: &H| {
        let mut n = 0;
        while let Ok(e) = h.rx.recv_timeout(Duration::from_millis(600)) {
            if matches!(e, Event::Looked { .. }) {
                n += 1;
            }
        }
        n
    };
    assert_eq!(count(&h), 25, "no more than the site's pace before the clock moves");
    assert_eq!(h.site.count(), 25);
    (h.clk.set)(T0 + 61_000);
    h.w.as_ref().unwrap().send(Job::Poke);
    assert_eq!(count(&h), 5, "the rest follow once the pace frees up");
}

const SHIKI_USER: &str = include_str!("../testdata/shiki_user.json");
const SHIKI_ENTRY: &str = include_str!("../testdata/shiki_entry.json");
const SHIKI_SAVED: &str = include_str!("../testdata/shiki_saved.json");

#[test]
fn a_site_user_is_asked_for_once_before_the_first_send() {
    let shiki = crate::trackers::SHIKIMORI;
    let mut h = H::new(
        clk!(),
        vec![FakeAnswer::Json(200, SHIKI_USER), FakeAnswer::Json(200, SHIKI_ENTRY), FakeAnswer::Json(200, SHIKI_SAVED), FakeAnswer::Json(200, SHIKI_ENTRY), FakeAnswer::Json(200, SHIKI_SAVED)],
    );
    h.account(shiki, "tok-s");
    h.link(1, shiki, 140);
    h.wish(1, shiki, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["POST /api/graphql", "POST /api/graphql", "PUT /api/v2/user_rates/7001"]);
    assert!(h.bodies()[0].contains("currentUser"), "who-am-I comes first: {}", h.bodies()[0]);
    assert!(h.bodies()[1].contains("userRate"), "{}", h.bodies()[1]);
    assert_eq!(h.log()[0].result, LogResult::Sent);
    assert_eq!(load_accounts(&h.dir).iter().find(|a| a.tracker == shiki).unwrap().user, "4242", "the answer is kept");
    // The next title does not ask again.
    h.wish(1, shiki, Field::Progress, 44.0, T0 + 1);
    h.poke();
    assert_eq!(h.site.count(), 5, "{:?}", h.seen());
    assert!(h.bodies()[3].contains("userRate") && !h.bodies()[3].contains("currentUser"), "{}", h.bodies()[3]);
}

#[test]
fn a_known_site_user_is_not_asked_for_again() {
    let shiki = crate::trackers::SHIKIMORI;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, SHIKI_ENTRY), FakeAnswer::Json(200, SHIKI_SAVED)]);
    h.account_of(shiki, "tok-s", "4242");
    h.link(1, shiki, 140);
    h.wish(1, shiki, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["POST /api/graphql", "PUT /api/v2/user_rates/7001"]);
}

#[test]
fn a_title_not_collected_is_added() {
    let bgm = crate::trackers::BANGUMI;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(404, r#"{"title":"Not Found","description":"subject is not collected by user"}"#), FakeAnswer::Json(202, "")]);
    h.account_of(bgm, "tok-b", "holo");
    h.link(1, bgm, 140);
    h.wish(1, bgm, Field::Progress, 3.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /v0/users/holo/collections/1001", "POST /v0/users/-/collections/1001"]);
    let b: serde_json::Value = serde_json::from_str(&h.bodies()[1]).unwrap();
    assert_eq!((b["type"].as_i64(), b["ep_status"].as_i64(), b["rate"].as_i64(), b["private"].as_bool()), (Some(3), Some(3), Some(0), Some(false)), "{b}");
    assert_eq!(h.log()[0].result, LogResult::Sent);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0, "added, not stuck");
    let l = store::get_link(&h.conn, 1, bgm).unwrap().unwrap();
    assert_eq!((l.status, l.last_chapter_read), (3, 3.0));
}

#[test]
fn a_collected_title_is_changed_with_the_whole_body() {
    let bgm = crate::trackers::BANGUMI;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/bgm_collection.json")), FakeAnswer::Json(204, "")]);
    h.account_of(bgm, "tok-b", "holo");
    h.link(1, bgm, 140);
    h.wish(1, bgm, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /v0/users/holo/collections/1001", "PATCH /v0/users/-/collections/1001"]);
    let b: serde_json::Value = serde_json::from_str(&h.bodies()[1]).unwrap();
    assert_eq!((b["type"].as_i64(), b["ep_status"].as_i64(), b["rate"].as_i64(), b["private"].as_bool()), (Some(3), Some(43), Some(7), Some(true)), "{b}");
    let l = store::get_link(&h.conn, 1, bgm).unwrap().unwrap();
    assert_eq!((l.last_chapter_read, l.score, l.private), (43.0, 7.0, true));
}

#[test]
fn bangumi_asks_who_i_am_when_the_user_is_missing() {
    let bgm = crate::trackers::BANGUMI;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/bgm_me.json")), FakeAnswer::Json(404, "{}"), FakeAnswer::Json(202, "")]);
    h.account(bgm, "tok-b");
    h.link(1, bgm, 140);
    h.wish(1, bgm, Field::Progress, 3.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /v0/me", "GET /v0/users/holo/collections/1001", "POST /v0/users/-/collections/1001"]);
}

// ---- Password sign-in (Kitsu, MangaUpdates) ----

const MU_LOGIN: &str = include_str!("../testdata/mu_login.json");
const MU_PROFILE: &str = include_str!("../testdata/mu_profile.json");

fn password_job(tracker: i32) -> Job {
    Job::SignInPassword { tracker, user: Token::new("holo".into()), password: Token::new("pw-secret-1".into()) }
}

#[test]
fn a_password_sign_in_ends_signed_in() {
    let mu = crate::trackers::MANGAUPDATES;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, MU_LOGIN), FakeAnswer::Json(200, MU_PROFILE)]);
    let evs = h.job(password_job(mu));
    assert!(has(&evs, |e| matches!(e, Event::SignedIn { tracker: 7, name, score: ScoreFormat::Decimal10 } if name == "Holo Tester")), "{evs:?}");
    assert_eq!(h.seen(), vec!["PUT /v1/account/login", "GET /v1/account/profile"]);
    assert!(h.bodies()[0].contains("pw-secret-1"), "the password goes to the site once");
    let a = load_accounts(&h.dir);
    let a = a.iter().find(|a| a.tracker == mu).unwrap();
    assert_eq!((a.token.expose(), a.user.as_str(), a.expires_ms, a.renew.is_none()), ("tok-mu-1", "4242", 0, true));
    let saved = std::fs::read_to_string(h.dir.join("secrets/trackers/7.json")).unwrap();
    assert!(!saved.contains("pw-secret-1") && !saved.contains("holo\""), "only the token is kept: {saved}");
}

#[test]
fn a_kitsu_password_sign_in_sends_the_pair_and_keeps_both_tokens() {
    let kitsu = crate::trackers::KITSU;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/kitsu_tokens.json")), FakeAnswer::Json(200, include_str!("../testdata/kitsu_account.json"))]);
    let evs = h.job(Job::SignInPassword { tracker: kitsu, user: Token::new("a@b.test".into()), password: Token::new("pw-secret-1".into()) });
    assert!(has(&evs, |e| matches!(e, Event::SignedIn { tracker: 3, .. })), "{evs:?}");
    assert_eq!(h.seen(), vec!["POST /api/oauth/token", "POST /api/graphql"]);
    let b = &h.bodies()[0];
    assert!(b.contains("grant_type=password") && b.contains("client_secret=test-secret") && b.contains("password=pw-secret-1"), "{b}");
    let a = load_accounts(&h.dir);
    let a = a.iter().find(|a| a.tracker == kitsu).unwrap();
    assert_eq!((a.token.expose(), a.renew.as_ref().map(|t| t.expose().to_string())), ("tok-kitsu-1", Some("ref-kitsu-1".to_string())));
    assert!(!a.user.is_empty(), "the site's number for the person comes from who-am-I");
}

#[test]
fn a_wrong_password_asks_again() {
    let mu = crate::trackers::MANGAUPDATES;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(401, r#"{"status":"exception","reason":"Invalid"}"#)]);
    let evs = h.job(password_job(mu));
    assert!(has(&evs, |e| matches!(e, Event::SignInRefused { tracker: 7 })), "{evs:?}");
    assert!(!has(&evs, |e| matches!(e, Event::SignInFailed { .. } | Event::SignedIn { .. })), "{evs:?}");
    assert!(load_accounts(&h.dir).is_empty(), "no account file");
    // Kitsu answers a wrong password with 400.
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(400, r#"{"error":"invalid_grant"}"#)]);
    let evs = h.job(Job::SignInPassword { tracker: crate::trackers::KITSU, user: Token::new("a@b.test".into()), password: Token::new("x".into()) });
    assert!(has(&evs, |e| matches!(e, Event::SignInRefused { tracker: 3 })), "{evs:?}");
    assert!(load_accounts(&h.dir).is_empty());
}

#[test]
fn no_connection_during_sign_in_says_so() {
    let mu = crate::trackers::MANGAUPDATES;
    let mut h = H::new(clk!(), vec![FakeAnswer::Offline]);
    let evs = h.job(password_job(mu));
    let why = evs.iter().find_map(|e| match e {
        Event::SignInFailed { tracker: 7, why } => Some(why.clone()),
        _ => None,
    });
    assert!(why.is_some_and(|w| w.to_lowercase().starts_with("no connection")), "{evs:?}");
    assert!(load_accounts(&h.dir).is_empty());
}

#[test]
fn a_site_that_is_down_during_sign_in_is_a_failure_not_a_wrong_password() {
    let mu = crate::trackers::MANGAUPDATES;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(503, "{}")]);
    let evs = h.job(password_job(mu));
    assert!(has(&evs, |e| matches!(e, Event::SignInFailed { tracker: 7, .. })) && !has(&evs, |e| matches!(e, Event::SignInRefused { .. })), "{evs:?}");
}

#[test]
fn a_site_with_no_password_sign_in_says_so() {
    let mut h = H::new(clk!(), vec![]);
    let evs = h.job(password_job(ANILIST));
    assert!(has(&evs, |e| matches!(e, Event::SignInFailed { tracker: t, .. } if *t == ANILIST)), "{evs:?}");
    assert_eq!(h.site.count(), 0);
}

#[test]
fn cancelling_drops_a_late_answer() {
    let mu = crate::trackers::MANGAUPDATES;
    let mut h = H::new(clk!(), vec![FakeAnswer::Late(300, 200, MU_LOGIN), FakeAnswer::Json(200, MU_PROFILE)]);
    while h.rx.try_recv().is_ok() {}
    h.w.as_ref().unwrap().send(password_job(mu));
    h.w.as_ref().unwrap().send(Job::CancelSignIn);
    let evs = h.until_idle();
    assert!(!has(&evs, |e| matches!(e, Event::SignedIn { .. } | Event::SignInFailed { .. } | Event::SignInRefused { .. })), "{evs:?}");
    assert!(load_accounts(&h.dir).is_empty(), "nothing saved");
    assert_eq!(h.site.count(), 1, "who-am-I was never asked: {:?}", h.seen());
    // A later job is still heard, in order.
    let evs = h.poke();
    assert!(!has(&evs, |e| matches!(e, Event::SignedIn { .. })));
}

#[test]
fn no_log_line_carries_a_password() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = log::set_logger(&Capture);
        log::set_max_level(log::LevelFilter::Debug);
    });
    let mut h = H::new(
        clk!(),
        vec![FakeAnswer::Json(401, "{}"), FakeAnswer::Offline, FakeAnswer::Json(200, include_str!("../testdata/kitsu_tokens.json")), FakeAnswer::Json(200, include_str!("../testdata/kitsu_account.json"))],
    );
    let job = |tracker| Job::SignInPassword { tracker, user: Token::new("a@b.test".into()), password: Token::new("pw-secret-1".into()) };
    assert!(format!("{:?}", job(7)).contains("***"));
    assert!(!format!("{:?}", job(7)).contains("pw-secret") && !format!("{:?}", job(7)).contains("a@b.test"));
    h.job(job(crate::trackers::MANGAUPDATES));
    h.job(job(crate::trackers::MANGAUPDATES));
    h.job(job(crate::trackers::KITSU));
    assert!(h.site.count() >= 3, "{:?}", h.seen());
    let logs = LOGS.lock().unwrap().join("\n");
    for secret in ["pw-secret", "a@b.test", "tok-kitsu-1", "ref-kitsu-1"] {
        if let Some(l) = logs.lines().find(|l| l.contains(secret)) {
            let shown: String = l.chars().take(60).collect();
            panic!("a log line carried a secret (starts: {shown})");
        }
    }
}

#[test]
fn kitsu_renews_with_its_pair() {
    let kitsu = crate::trackers::KITSU;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/kitsu_tokens.json")), FakeAnswer::Json(200, KITSU_HELD), FakeAnswer::Json(200, KITSU_HELD_SAVED)]);
    save_account(&h.dir, &Account { tracker: kitsu, token: Token::new("old".into()), renew: Some(Token::new("ren-k".into())), expires_ms: T0 - 1, expired: false, user: "5001".into(), client: None }).unwrap();
    h.link(1, kitsu, 120);
    h.wish(1, kitsu, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(h.seen()[0], "POST /api/oauth/token", "{:?}", h.seen());
    let b = &h.bodies()[0];
    assert!(b.contains("grant_type=refresh_token") && b.contains("refresh_token=ren-k") && b.contains("client_secret=test-secret") && b.contains("client_id=test-client"), "{b}");
    assert_eq!(h.seen().len(), 3);
    let a = load_accounts(&h.dir);
    assert_eq!(a.iter().find(|a| a.tracker == kitsu).unwrap().token.expose(), "tok-kitsu-1");
}

fn entry_json(status: &str, progress: i32, total: i32) -> &'static str {
    Box::leak(
        format!(
            r#"{{"data":{{"Media":{{"id":1001,"chapters":{total},"episodes":null,"mediaListEntry":{{"id":5001,"status":"{status}","progress":{progress},"scoreRaw":0,"private":false,"startedAt":{{"year":null,"month":null,"day":null}},"completedAt":{{"year":null,"month":null,"day":null}}}}}}}}}}"#
        )
        .into_boxed_str(),
    )
}

#[test]
fn a_list_behind_the_app_is_brought_up_to_what_was_read() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, entry_json("CURRENT", 36, 107)), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 107);
    h.wish(1, ANILIST, Field::Progress, 106.0, T0);
    h.poke();
    let body = &h.bodies()[1];
    assert!(body.contains("\"progress\":106"), "{body}");
    assert!(!body.contains("COMPLETED"), "{body}");
}

#[test]
fn a_title_not_on_the_list_is_added_where_it_was_read_to() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, ENTRY_NONE), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 107);
    h.wish(1, ANILIST, Field::Add, 106.0, T0);
    h.poke();
    let body = &h.bodies()[1];
    assert!(body.contains("\"progress\":106") && body.contains("\"status\":\"CURRENT\""), "{body}");
}

#[test]
fn more_read_than_the_site_knows_is_capped_at_its_total_and_completes() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, entry_json("PLANNING", 0, 107)), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 107);
    h.wish(1, ANILIST, Field::Progress, 109.0, T0);
    h.poke();
    let body = &h.bodies()[1];
    assert!(body.contains("\"progress\":107") && body.contains("\"status\":\"COMPLETED\""), "{body}");
}

#[test]
fn an_entry_put_on_hold_stays_on_hold_when_the_total_is_reached() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, entry_json("PAUSED", 100, 107)), FakeAnswer::Json(200, SAVED)]);
    h.account(ANILIST, "tok-a");
    h.link(1, ANILIST, 107);
    h.wish(1, ANILIST, Field::Progress, 107.0, T0);
    h.poke();
    let body = &h.bodies()[1];
    assert!(body.contains("\"progress\":107") && !body.contains("COMPLETED"), "{body}");
}


// ---- Stage 4: self-hosted servers through the source gate ----

use crate::trackers::{KAVITA, KOMGA, SUWAYOMI};

const KOMGA_SERIES: &str = include_str!("../testdata/komga_series.json");
const KOMGA_V2: &str = include_str!("../testdata/komga_progress_v2.json");
const KAVITA_SERIES: &str = include_str!("../testdata/kavita_series.json");
const KAVITA_VOLUMES: &str = include_str!("../testdata/kavita_volumes.json");
const KAVITA_LATEST: &str = include_str!("../testdata/kavita_latest.json");
const KAVITA_TOKEN: &str = include_str!("../testdata/kavita_token.json");

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn komga_v2_at(n: u32) -> &'static str {
    leak(KOMGA_V2.replace("\"lastReadContinuousNumberSort\":2.0", &format!("\"lastReadContinuousNumberSort\":{n}.0")))
}

/// What Komga says for one read of a title: the series, then its progress.
fn komga_reads(n: u32) -> Vec<FakeAnswer> {
    vec![FakeAnswer::Json(200, KOMGA_SERIES), FakeAnswer::Json(200, komga_v2_at(n))]
}

#[test]
fn requests_for_an_extension_go_through_the_gate() {
    let net = Arc::new(CountingNet::default());
    let mut answers = komga_reads(2);
    answers.push(FakeAnswer::Json(204, ""));
    answers.extend(komga_reads(4));
    let mut h = H::build(clk!(), answers, Platform::Phone, 0, Some(net.clone()));
    let calls = h.with_gate(&[]);
    h.account(KOMGA, "");
    h.title(1, 42, "http://k.test/api/v1/series/0A1");
    h.link(1, KOMGA, 5);
    h.wish(1, KOMGA, Field::Progress, 4.0, T0);
    let evs = h.poke();
    assert_eq!(
        h.seen(),
        vec![
            "GET /api/v1/series/0A1",
            "GET /api/v2/series/0A1/read-progress/tachiyomi",
            "PUT /api/v2/series/0A1/read-progress/tachiyomi",
            "GET /api/v1/series/0A1",
            "GET /api/v2/series/0A1/read-progress/tachiyomi"
        ]
    );
    assert_eq!(h.bodies()[2], "{\"lastBookNumberSortRead\":4.0}");
    assert_eq!(calls.load(Ordering::SeqCst), 5, "every request went through the gate");
    assert_eq!(net.count(), 0, "none went over the plain network");
    assert!(has(&evs, |e| matches!(e, Event::Changed { manga_id: 1 })), "{evs:?}");
    assert_eq!(store::get_link(&h.conn, 1, KOMGA).unwrap().unwrap().last_chapter_read, 4.0);
    assert_eq!(h.log()[0].result, LogResult::Sent);
}

#[test]
fn no_gate_means_the_update_waits() {
    let net = Arc::new(CountingNet::default());
    let mut h = H::build(clk!(), vec![], Platform::Phone, 0, Some(net.clone()));
    h.account(KOMGA, "");
    h.title(1, 42, "http://k.test/api/v1/series/0A1");
    h.link(1, KOMGA, 5);
    h.wish(1, KOMGA, Field::Progress, 4.0, T0);
    let evs = h.poke();
    assert!(has(&evs, |e| matches!(e, Event::Waiting { count: 1 })), "{evs:?}");
    let row = &h.log()[0];
    assert_eq!((row.result, row.why.as_str()), (LogResult::Waiting, "extension not available"));
    assert_eq!((net.count(), h.site.count()), (0, 0));
    assert_eq!(store::waiting(&h.conn).unwrap(), 1, "never dropped");
}

#[test]
fn a_gate_that_says_the_extension_is_missing_waits_the_same() {
    struct Missing;
    impl crate::http::SourceGate for Missing {
        fn send(&self, _s: i64, _r: &HttpRequest) -> Result<HttpReply, String> {
            Err(crate::error::EXTENSION_MISSING.into())
        }
        fn setting(&self, _s: i64, _k: &str) -> Option<Token> {
            None
        }
    }
    let h = H::new(clk!(), vec![]);
    h.account(KOMGA, "");
    h.title(1, 42, "http://k.test/api/v1/series/0A1");
    h.link(1, KOMGA, 5);
    h.wish(1, KOMGA, Field::Progress, 4.0, T0);
    // a worker of its own with that gate
    let (tx, rx) = std::sync::mpsc::channel();
    let cfg = WorkerConfig {
        data_dir: h.dir.clone(),
        db_path: h.dir.join("manga.db"),
        on: Platform::Phone,
        net: Box::new(CountingNet::default()),
        clients: test_clients,
        clock: h.clk.now,
        loopback_port: 0,
        loopback_wait: crate::loopback::LOOPBACK_WAIT,
        gate: Some(Arc::new(Missing)),
    };
    let w = Worker::spawn(cfg, move |e| {
        let _ = tx.send(e);
    });
    loop {
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Event::Idle) => break,
            Ok(_) => {}
            Err(_) => panic!("never idle"),
        }
    }
    drop(w);
    let row = &h.log()[0];
    assert_eq!((row.result, row.why.as_str()), (LogResult::Waiting, "extension not available"));
    assert_eq!(store::waiting(&h.conn).unwrap(), 1);
}

fn kavita_read(latest: &'static str) -> Vec<FakeAnswer> {
    vec![FakeAnswer::Json(200, KAVITA_SERIES), FakeAnswer::Json(200, KAVITA_VOLUMES), FakeAnswer::Json(200, latest)]
}

const KAVITA_SETTINGS: [(i64, &str, &str); 2] = [(7, "APIURL", "http://{addr}/api"), (7, "APIKEY", "k-1")];

#[test]
fn kavita_asks_for_a_token_with_the_extensions_key_once() {
    let latest4 = leak(KAVITA_LATEST.replace("\"number\":\"2\"", "\"number\":\"4\""));
    let mut answers = vec![FakeAnswer::Json(200, KAVITA_TOKEN)];
    for _ in 0..2 {
        answers.extend(kavita_read(KAVITA_LATEST));
        answers.push(FakeAnswer::Json(200, "{}"));
        answers.extend(kavita_read(latest4));
    }
    let mut h = H::new(clk!(), answers);
    let calls = h.with_gate(&KAVITA_SETTINGS);
    h.account(KAVITA, "");
    for m in [1, 2] {
        h.title(m, 7, &format!("http://kv.test/api/Series/1{m}"));
        h.link(m, KAVITA, 5);
        h.wish(m, KAVITA, Field::Progress, 4.0, T0 + m);
    }
    h.poke();
    let seen = h.seen();
    assert_eq!(seen[0], "POST /api/Plugin/authenticate?apiKey=k-1&pluginName=Tachiyomi-Kavita", "{seen:?}");
    assert_eq!(seen.iter().filter(|l| l.contains("authenticate")).count(), 1, "one token for both titles: {seen:?}");
    assert_eq!(seen[1..4], ["GET /api/Series/11", "GET /api/Series/volumes?seriesId=11", "GET /api/Tachiyomi/latest-chapter?seriesId=11"]);
    assert_eq!(seen[4], "POST /api/Tachiyomi/mark-chapter-until-as-read?seriesId=11&chapterNumber=4");
    assert!(seen.iter().any(|l| l == "POST /api/Tachiyomi/mark-chapter-until-as-read?seriesId=12&chapterNumber=4"), "{seen:?}");
    assert_eq!(seen.len(), 1 + 7 + 7, "{seen:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "Kavita goes over the plain network, not the gate");
    assert_eq!(store::get_link(&h.conn, 1, KAVITA).unwrap().unwrap().last_chapter_read, 4.0);
}

#[test]
fn a_refused_kavita_token_is_asked_again_once() {
    // the token, a refusal, a new token, then the reads (the list is ahead: nothing to write)
    let mut answers = vec![FakeAnswer::Json(200, KAVITA_TOKEN), FakeAnswer::Json(401, "{}"), FakeAnswer::Json(200, KAVITA_TOKEN)];
    answers.extend(kavita_read(KAVITA_LATEST));
    let mut h = H::new(clk!(), answers);
    h.with_gate(&KAVITA_SETTINGS);
    h.account(KAVITA, "");
    h.title(1, 7, "http://kv.test/api/Series/12");
    h.link(1, KAVITA, 5);
    h.wish(1, KAVITA, Field::Progress, 2.0, T0);
    h.poke();
    let seen = h.seen();
    assert_eq!(seen.iter().filter(|l| l.contains("authenticate")).count(), 2, "{seen:?}");
    assert_eq!(seen.len(), 3 + 3, "{seen:?}");
    assert_eq!(store::waiting(&h.conn).unwrap(), 0, "the read was enough");
    assert_eq!(h.log()[0].result, LogResult::Skipped);
}

#[test]
fn a_token_refused_twice_waits_and_does_not_sign_the_switch_out() {
    let answers = vec![FakeAnswer::Json(200, KAVITA_TOKEN), FakeAnswer::Json(401, "{}"), FakeAnswer::Json(200, KAVITA_TOKEN), FakeAnswer::Json(401, "{}")];
    let mut h = H::new(clk!(), answers);
    h.with_gate(&KAVITA_SETTINGS);
    h.account(KAVITA, "");
    h.title(1, 7, "http://kv.test/api/Series/12");
    h.link(1, KAVITA, 5);
    h.wish(1, KAVITA, Field::Progress, 4.0, T0);
    let evs = h.poke();
    assert_eq!(h.seen().len(), 4, "{:?}", h.seen());
    assert!(!has(&evs, |e| matches!(e, Event::NeedsSignIn { .. })), "{evs:?}");
    assert!(!load_accounts(&h.dir)[0].expired);
    assert_eq!(store::waiting(&h.conn).unwrap(), 1);
    assert_eq!(h.log()[0].result, LogResult::Waiting);
}

#[test]
fn a_switch_counts_as_signed_in_without_a_token() {
    let d = test_dir("switch");
    save_account(&d, &Account { tracker: KOMGA, token: Token::new(String::new()), renew: None, expires_ms: 0, expired: false, user: String::new(), client: None }).unwrap();
    save_account(&d, &Account { tracker: ANILIST, token: Token::new(String::new()), renew: None, expires_ms: 0, expired: false, user: String::new(), client: None }).unwrap();
    let got = load_accounts(&d);
    assert_eq!(got.iter().map(|a| a.tracker).collect::<Vec<_>>(), vec![KOMGA], "an empty token is a switch only for a self-hosted site");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn matching_reads_by_the_titles_own_address() {
    let mut h = H::new(clk!(), komga_reads(3));
    let calls = h.with_gate(&[]);
    h.account(KOMGA, "");
    h.title(1, 42, "http://k.test/api/v1/series/0A1");
    let evs = h.job(Job::MatchExtension { manga_id: 1, tracker: KOMGA });
    assert_eq!(h.seen(), vec!["GET /api/v1/series/0A1", "GET /api/v2/series/0A1/read-progress/tachiyomi"]);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let Some(Event::Looked { manga_id, tracker, found, entry }) = evs.iter().find(|e| matches!(e, Event::Looked { .. })).cloned() else { panic!("no Looked: {evs:?}") };
    assert_eq!((manga_id, tracker), (1, KOMGA));
    assert_eq!((found.url.as_str(), found.total, found.title.as_str()), ("http://k.test/api/v1/series/0A1", 4, "Title 1"));
    let e = entry.unwrap();
    assert_eq!((e.progress, e.total), (3, 4));
}

#[test]
fn matching_with_no_extension_says_why() {
    let mut h = H::new(clk!(), vec![]);
    h.account(KOMGA, "");
    h.title(1, 42, "http://k.test/api/v1/series/0A1");
    let evs = h.job(Job::MatchExtension { manga_id: 1, tracker: KOMGA });
    let Some(Event::LookFailed { why, .. }) = evs.iter().find(|e| matches!(e, Event::LookFailed { .. })).cloned() else { panic!("{evs:?}") };
    assert_eq!(why, "Extension not available.");
    assert_eq!(h.site.count(), 0);
}

#[test]
fn matching_a_title_with_no_address_fails_plainly() {
    let mut h = H::new(clk!(), vec![]);
    h.with_gate(&[]);
    h.account(KOMGA, "");
    let evs = h.job(Job::MatchExtension { manga_id: 1, tracker: KOMGA });
    assert!(has(&evs, |e| matches!(e, Event::LookFailed { manga_id: 1, .. })), "{evs:?}");
    assert_eq!(h.site.count(), 0);
}

#[test]
fn self_hosted_sites_take_progress_only() {
    let mut h = H::new(clk!(), vec![]);
    let calls = h.with_gate(&[]);
    h.account(KOMGA, "");
    h.title(1, 42, "http://k.test/api/v1/series/0A1");
    h.link(1, KOMGA, 5);
    h.wish(1, KOMGA, Field::Status, 3.0, T0);
    h.wish(1, KOMGA, Field::Score, 8.0, T0 + 1);
    h.wish(1, KOMGA, Field::Add, 0.0, T0 + 2);
    h.wish(1, KOMGA, Field::Remove, 1001.0, T0 + 3);
    h.poke();
    assert_eq!((h.site.count(), calls.load(Ordering::SeqCst)), (0, 0));
    let rows = h.log();
    assert_eq!(rows.len(), 3, "a status, a score, and the remove that replaced the add");
    assert!(rows.iter().all(|r| r.result == LogResult::Skipped && r.why == "this site keeps progress only"), "{rows:?}");
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
}

#[test]
fn a_worker_with_no_switch_touches_no_gate() {
    let net = Arc::new(CountingNet::default());
    let mut h = H::build(clk!(), vec![], Platform::Phone, 0, Some(net.clone()));
    let calls = h.with_gate(&KAVITA_SETTINGS);
    for (m, t) in [(1, KOMGA), (2, KAVITA), (3, SUWAYOMI)] {
        h.title(m, 7, "http://x.test/api/Series/1");
        h.link(m, t, 5);
        h.wish(m, t, Field::Progress, 4.0, T0);
    }
    let evs = h.poke();
    assert_eq!((calls.load(Ordering::SeqCst), net.count(), h.site.count()), (0, 0, 0));
    assert!(has(&evs, |e| matches!(e, Event::Waiting { count: 3 })), "{evs:?}");
}

#[test]
fn no_log_line_carries_the_kavita_key() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = log::set_logger(&Capture);
        log::set_max_level(log::LevelFilter::Debug);
    });
    let token = leak(KAVITA_TOKEN.replace("jwt-1", "jwt-secret-9"));
    let mut answers = vec![FakeAnswer::Json(200, token), FakeAnswer::Json(401, "{}"), FakeAnswer::Json(200, token)];
    answers.extend(kavita_read(KAVITA_LATEST));
    answers.push(FakeAnswer::Json(200, "{}"));
    answers.extend(kavita_read(KAVITA_LATEST));
    let mut h = H::new(clk!(), answers);
    h.with_gate(&[(7, "APIURL", "http://{addr}/api"), (7, "APIKEY", "k-secret-9")]);
    h.account(KAVITA, "");
    h.title(1, 7, "http://kv.test/api/Series/12");
    h.link(1, KAVITA, 5);
    h.wish(1, KAVITA, Field::Progress, 4.0, T0);
    h.poke();
    assert!(h.seen().iter().any(|l| l.contains("apiKey=k-secret-9")), "the key really was sent: {:?}", h.seen());
    let logs = LOGS.lock().unwrap().join("\n");
    for secret in ["k-secret-9", "jwt-secret-9"] {
        if let Some(l) = logs.lines().find(|l| l.contains(secret)) {
            let shown: String = l.chars().take(80).collect();
            panic!("a log line carried a secret (starts: {shown})");
        }
    }
    let rows = format!("{:?}", h.log());
    assert!(!rows.contains("k-secret-9") && !rows.contains("jwt-secret-9"), "{rows}");
}

// ---- Hikka ----

const HIKKA_SLUG_URL: &str = "https://hikka.io/manga/berserk-5a1e7d";
const HIKKA_READ: &str = include_str!("../testdata/hikka_read.json");

fn hikka_link(h: &H, manga: i64) {
    let l = TrackLink { tracker_id: crate::trackers::HIKKA, remote_id: crate::ids::hikka_id("berserk-5a1e7d"), title: "Berserk".into(), total_chapters: 380, tracking_url: HIKKA_SLUG_URL.into(), ..Default::default() };
    store::save_link(&h.conn, manga, &l).unwrap();
}

#[test]
fn a_hikka_token_near_its_end_is_extended() {
    let hk = crate::trackers::HIKKA;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/hikka_me.json")), FakeAnswer::Json(200, include_str!("../testdata/hikka_token_info.json")), FakeAnswer::Json(200, HIKKA_READ), FakeAnswer::Json(200, leak(HIKKA_READ.replace("\"chapters\":42,", "\"chapters\":43,")))]);
    save_account(&h.dir, &Account { tracker: hk, token: Token::new("tok-old".into()), renew: None, expires_ms: T0 + 240_000, expired: false, user: String::new(), client: None }).unwrap();
    hikka_link(&h, 1);
    h.wish(1, hk, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /user/me", "GET /auth/token/info", "GET /read/manga/berserk-5a1e7d", "PUT /read/manga/berserk-5a1e7d"]);
    let a = load_accounts(&h.dir).into_iter().find(|a| a.tracker == hk).unwrap();
    assert_eq!((a.token.expose(), a.expires_ms, a.expired), ("tok-old", 1_741_867_200_000, false), "the same token, a new end");
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
    let l = store::get_link(&h.conn, 1, hk).unwrap().unwrap();
    assert_eq!(l.last_chapter_read, 43.0);
}

#[test]
fn a_hikka_token_with_time_left_is_not_extended() {
    let hk = crate::trackers::HIKKA;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, HIKKA_READ)]);
    save_account(&h.dir, &Account { tracker: hk, token: Token::new("tok-old".into()), renew: None, expires_ms: T0 + 400_000, expired: false, user: String::new(), client: None }).unwrap();
    hikka_link(&h, 1);
    h.wish(1, hk, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /read/manga/berserk-5a1e7d", "PUT /read/manga/berserk-5a1e7d"]);
}

#[test]
fn a_refused_hikka_extension_asks_for_a_new_sign_in() {
    let hk = crate::trackers::HIKKA;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(401, r#"{"code":"auth:invalid_token","message":"x"}"#)]);
    save_account(&h.dir, &Account { tracker: hk, token: Token::new("tok-old".into()), renew: None, expires_ms: T0 + 240_000, expired: false, user: String::new(), client: None }).unwrap();
    hikka_link(&h, 1);
    h.wish(1, hk, Field::Progress, 43.0, T0);
    let evs = h.poke();
    assert!(has(&evs, |e| matches!(e, Event::NeedsSignIn { tracker: 10 })), "{evs:?}");
    assert_eq!(store::waiting(&h.conn).unwrap(), 1, "kept");
    assert!(load_accounts(&h.dir).iter().find(|a| a.tracker == hk).unwrap().expired);
}

#[test]
fn a_hikka_sign_in_ends_signed_in() {
    let hk = crate::trackers::HIKKA;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/hikka_token.json")), FakeAnswer::Json(200, include_str!("../testdata/hikka_me.json"))]);
    let evs = h.job(Job::SignIn { tracker: hk });
    let address = evs.iter().find_map(|e| match e { Event::OpenAddress { address, .. } => Some(address.expose().to_string()), _ => None }).unwrap();
    assert!(address.starts_with("https://hikka.io/oauth?reference=test-ref"), "{address}");
    let st = state_of(&address);
    let evs = h.job(Job::Returned { address: Token::new(format!("holomanga://hikka-auth?reference=r-1&state={st}")) });
    assert!(has(&evs, |e| matches!(e, Event::SignedIn { tracker: 10, name, .. } if name == "holo_tester")), "{evs:?}");
    assert_eq!(h.seen(), vec!["POST /auth/token", "GET /user/me"]);
    let b = &h.bodies()[0];
    assert!(b.contains("\"request_reference\":\"r-1\"") && b.contains("\"client_secret\":\"test-secret\""), "{b}");
    let a = load_accounts(&h.dir).into_iter().find(|a| a.tracker == hk).unwrap();
    assert_eq!((a.token.expose(), a.user.as_str(), a.expires_ms, a.renew.is_none()), ("tok-hk-1", "user-ref-1", 1_700_086_400_000, true));
}

#[test]
fn a_hikka_title_not_on_the_list_is_added() {
    let hk = crate::trackers::HIKKA;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(404, include_str!("../testdata/hikka_read_none.json")), FakeAnswer::Json(200, HIKKA_READ)]);
    h.account_of(hk, "tok-1", "user-ref-1");
    hikka_link(&h, 1);
    h.wish(1, hk, Field::Progress, 3.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /read/manga/berserk-5a1e7d", "PUT /read/manga/berserk-5a1e7d"]);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
}

// ---- MangaBaka ----

#[test]
fn a_mangabaka_sign_in_ends_signed_in_with_its_score_steps() {
    let mb = crate::trackers::MANGABAKA;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/baka_tokens.json")), FakeAnswer::Json(200, include_str!("../testdata/baka_profile.json"))]);
    let evs = h.job(Job::SignIn { tracker: mb });
    let address = evs.iter().find_map(|e| match e { Event::OpenAddress { address, .. } => Some(address.expose().to_string()), _ => None }).unwrap();
    assert!(address.starts_with("https://mangabaka.org/auth/oauth2/authorize?client_id=test-client"), "{address}");
    let st = state_of(&address);
    let evs = h.job(Job::Returned { address: Token::new(format!("holomanga://mangabaka-auth?code=c-1&state={st}")) });
    assert!(has(&evs, |e| matches!(e, Event::SignedIn { tracker: 11, name, score: ScoreFormat::Step20 } if name == "Holo Tester")), "{evs:?}");
    assert_eq!(h.seen(), vec!["POST /auth/oauth2/token", "GET /v1/my/profile"]);
    let b = &h.bodies()[0];
    assert!(b.contains("code_verifier=") && b.contains("code=c-1") && !b.contains("secret"), "{b}");
    let a = load_accounts(&h.dir).into_iter().find(|a| a.tracker == mb).unwrap();
    assert_eq!((a.token.expose(), a.renew.map(|t| t.expose().to_string()), a.user.as_str()), ("tok-baka-1", Some("ren-baka-1".to_string()), "user-baka-1"));
}

#[test]
fn a_mangabaka_token_near_its_end_is_renewed_and_the_entry_is_written() {
    let mb = crate::trackers::MANGABAKA;
    let mut h = H::new(
        clk!(),
        vec![
            FakeAnswer::Json(200, include_str!("../testdata/baka_tokens.json")),
            FakeAnswer::Json(200, include_str!("../testdata/baka_library.json")),
            FakeAnswer::Json(200, include_str!("../testdata/baka_series.json")),
            FakeAnswer::Json(200, r#"{"status":200,"data":true}"#),
        ],
    );
    save_account(&h.dir, &Account { tracker: mb, token: Token::new("tok-old".into()), renew: Some(Token::new("ren-1".into())), expires_ms: T0 + 240_000, expired: false, user: String::new(), client: None }).unwrap();
    h.link(1, mb, 0);
    h.wish(1, mb, Field::Progress, 43.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["POST /auth/oauth2/token", "GET /v1/my/library/1001", "GET /v1/series/1001", "PUT /v1/my/library/1001"]);
    assert!(h.bodies()[0].contains("grant_type=refresh_token"));
    let put: serde_json::Value = serde_json::from_str(&h.bodies()[3]).unwrap();
    assert_eq!((put["progress_chapter"].as_f64(), put["state"].as_str(), put["rating"].as_i64()), (Some(43.0), Some("reading"), Some(85)), "{put}");
    let l = store::get_link(&h.conn, 1, mb).unwrap().unwrap();
    assert_eq!(l.last_chapter_read, 43.0);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
}

#[test]
fn a_mangabaka_title_not_on_the_list_is_added_with_a_post() {
    let mb = crate::trackers::MANGABAKA;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(404, r#"{"status":404}"#), FakeAnswer::Json(201, r#"{"status":201,"data":true}"#)]);
    h.account_of(mb, "tok-1", "user-baka-1");
    h.link(1, mb, 0);
    h.wish(1, mb, Field::Progress, 3.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /v1/my/library/1001", "POST /v1/my/library/1001"]);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
}

// ---- Comick ----

fn comick_sign_in_to_return(h: &mut H) -> Vec<Event> {
    let evs = h.job(Job::SignIn { tracker: crate::trackers::COMICK });
    let address = evs.iter().find_map(|e| match e { Event::OpenAddress { address, .. } => Some(address.expose().to_string()), _ => None }).unwrap();
    assert!(address.starts_with("https://comick.dev/api/auth/oauth2/authorize?"), "{address}");
    assert!(address.contains("redirect_uri=dev.mangareader.app%3A%2Fcomick-auth"), "{address}");
    let st = state_of(&address);
    h.job(Job::Returned { address: Token::new(format!("dev.mangareader.app:/comick-auth?code=c-1&state={st}")) })
}

#[test]
fn a_comick_sign_in_ends_signed_in() {
    let ck = crate::trackers::COMICK;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/comick_tokens.json")), FakeAnswer::Json(200, include_str!("../testdata/comick_me.json"))]);
    let evs = comick_sign_in_to_return(&mut h);
    assert!(has(&evs, |e| matches!(e, Event::SignedIn { tracker: 12, name, score: ScoreFormat::Mal10 } if name == "holo")), "{evs:?}");
    assert_eq!(h.seen(), vec!["POST /api/auth/oauth2/token", "GET /integrations/v1/me"]);
    let b = &h.bodies()[0];
    assert!(b.contains("code_verifier=") && b.contains("resource=") && !b.contains("secret"), "{b}");
    let a = load_accounts(&h.dir).into_iter().find(|a| a.tracker == ck).unwrap();
    assert_eq!((a.token.expose(), a.renew.map(|t| t.expose().to_string()), a.user.as_str()), ("tok-comick-1", Some("ren-comick-1".to_string()), "user-comick-1"));
}

#[test]
fn a_comick_sign_in_that_lacks_a_permission_says_so_in_plain_words() {
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/comick_tokens_no_write.json"))]);
    let evs = comick_sign_in_to_return(&mut h);
    assert!(has(&evs, |e| matches!(e, Event::SignInFailed { tracker: 12, why } if why == "Allow every permission and try again.")), "{evs:?}");
    assert!(load_accounts(&h.dir).iter().all(|a| a.tracker != crate::trackers::COMICK), "nothing is kept");
    assert_eq!(h.seen(), vec!["POST /api/auth/oauth2/token"], "no who-am-I after a refusal");
}

#[test]
fn a_comick_progress_change_is_a_patch_by_the_id() {
    let ck = crate::trackers::COMICK;
    let hid_number = crate::ids::comick_id("AbCdEfGh").unwrap();
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/comick_library.json")), FakeAnswer::Json(200, "{}")]);
    h.account_of(ck, "tok-1", "user-comick-1");
    let l = TrackLink { tracker_id: ck, remote_id: hid_number, title: "Test Journey".into(), ..Default::default() };
    store::save_link(&h.conn, 1, &l).unwrap();
    h.wish(1, ck, Field::Progress, 13.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /integrations/v1/me/library/AbCdEfGh", "PATCH /integrations/v1/me/library/AbCdEfGh"]);
    assert!(h.bodies()[1].contains("\"progress\":{\"number\":\"13\"}"), "{}", h.bodies()[1]);
    assert_eq!(store::get_link(&h.conn, 1, ck).unwrap().unwrap().last_chapter_read, 13.0);
    assert_eq!(store::waiting(&h.conn).unwrap(), 0);
}

#[test]
fn a_comick_title_not_on_the_list_is_added_with_a_put() {
    let ck = crate::trackers::COMICK;
    let hid_number = crate::ids::comick_id("AbCdEfGh").unwrap();
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(404, "{}"), FakeAnswer::Json(200, "{}")]);
    h.account_of(ck, "tok-1", "user-comick-1");
    store::save_link(&h.conn, 1, &TrackLink { tracker_id: ck, remote_id: hid_number, title: "Test Journey".into(), ..Default::default() }).unwrap();
    h.wish(1, ck, Field::Progress, 3.0, T0);
    h.poke();
    assert_eq!(h.seen(), vec!["GET /integrations/v1/me/library/AbCdEfGh", "PUT /integrations/v1/me/library/AbCdEfGh"]);
}

#[test]
fn a_taken_sign_in_is_checked_with_the_site_and_fills_its_name() {
    use crate::trackers::MANGAUPDATES;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/mu_profile.json")), FakeAnswer::Json(401, "{}")]);
    h.account_of(MANGAUPDATES, "tok-mu", "4242");
    let evs = h.job(Job::CheckAccount { tracker: MANGAUPDATES });
    assert!(has(&evs, |e| matches!(e, Event::SignedIn { tracker: 7, name, .. } if name == "Holo Tester")), "{evs:?}");
    assert_eq!(h.site.count(), 1);
    assert_eq!(load_accounts(&h.dir)[0].user, "4242", "the user the backup gave stays");
    // The site refusing the token asks for a new sign-in.
    let evs = h.job(Job::CheckAccount { tracker: MANGAUPDATES });
    assert!(has(&evs, |e| matches!(e, Event::NeedsSignIn { tracker: 7 })), "{evs:?}");
    assert!(load_accounts(&h.dir)[0].expired);
    // Nobody signed in to that site: nothing is asked.
    let before = h.site.count();
    let evs = h.job(Job::CheckAccount { tracker: ANILIST });
    assert!(!has(&evs, |e| matches!(e, Event::SignedIn { .. })));
    assert_eq!(h.site.count(), before);
}

const SHIKI_TOKENS: &str = include_str!("../testdata/shiki_tokens.json");

fn expired_shiki(h: &H, client: Option<Platform>) {
    save_account(&h.dir, &Account { tracker: crate::trackers::SHIKIMORI, token: Token::new("old".into()), renew: Some(Token::new("ren-s".into())), expires_ms: T0 - 1, expired: false, user: "4242".into(), client }).unwrap();
}

#[test]
fn a_site_that_refuses_the_renewal_client_asks_for_a_new_sign_in() {
    let shiki = crate::trackers::SHIKIMORI;
    // Known to belong to this device's registration: nothing else to try.
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(401, r#"{"error":"invalid_client"}"#)]);
    expired_shiki(&h, Some(Platform::Phone));
    let evs = h.job(Job::CheckAccount { tracker: shiki });
    assert!(has(&evs, |e| matches!(e, Event::NeedsSignIn { tracker } if *tracker == shiki)), "{evs:?}");
    assert!(load_accounts(&h.dir)[0].expired);
    assert_eq!(h.site.count(), 1);
}

#[test]
fn a_sign_in_from_a_computer_renews_on_a_phone_with_the_computers_registration() {
    let shiki = crate::trackers::SHIKIMORI;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(200, SHIKI_TOKENS), FakeAnswer::Json(200, SHIKI_USER)]);
    expired_shiki(&h, Some(Platform::Desktop));
    let evs = h.job(Job::CheckAccount { tracker: shiki });
    assert!(has(&evs, |e| matches!(e, Event::SignedIn { .. })), "{evs:?}");
    let b = &h.bodies()[0];
    assert!(b.contains("client_id=shiki-desktop") && b.contains("client_secret=secret-desktop") && !b.contains("phone"), "{b}");
    let a = &load_accounts(&h.dir)[0];
    assert!(!a.expired && a.token.expose() != "old");
    assert_eq!(a.client, Some(Platform::Desktop), "still the computer's");
}

#[test]
fn a_sign_in_from_a_phone_renews_on_a_computer_with_the_phones_registration() {
    let bgm = crate::trackers::BANGUMI;
    let mut h = H::build(clk!(), vec![FakeAnswer::Json(200, SHIKI_TOKENS), FakeAnswer::Json(200, r#"{"username":"holo","nickname":"Holo"}"#)], Platform::Desktop, 0, None);
    save_account(&h.dir, &Account { tracker: bgm, token: Token::new("old".into()), renew: Some(Token::new("ren-b".into())), expires_ms: T0 - 1, expired: false, user: "holo".into(), client: Some(Platform::Phone) }).unwrap();
    h.job(Job::CheckAccount { tracker: bgm });
    let b = &h.bodies()[0];
    assert!(b.contains("client_id=bgm-phone") && b.contains("client_secret=secret-phone") && b.contains("redirect_uri=holomanga%3A%2F%2Fbangumi-auth"), "{b}");
    assert_eq!(load_accounts(&h.dir)[0].client, Some(Platform::Phone));
}

#[test]
fn a_sign_in_of_unknown_origin_tries_the_other_registration_once() {
    let shiki = crate::trackers::SHIKIMORI;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(401, r#"{"error":"invalid_client"}"#), FakeAnswer::Json(200, SHIKI_TOKENS), FakeAnswer::Json(200, SHIKI_USER)]);
    expired_shiki(&h, None);
    let evs = h.job(Job::CheckAccount { tracker: shiki });
    assert!(has(&evs, |e| matches!(e, Event::SignedIn { .. })), "{evs:?}");
    assert!(h.bodies()[0].contains("client_id=shiki-phone"), "this device's first: {}", h.bodies()[0]);
    assert!(h.bodies()[1].contains("client_id=shiki-desktop"), "then the other: {}", h.bodies()[1]);
    assert_eq!(load_accounts(&h.dir)[0].client, Some(Platform::Desktop), "remembered");
}

#[test]
fn a_sign_in_of_unknown_origin_that_neither_registration_renews_asks_for_a_new_one() {
    let shiki = crate::trackers::SHIKIMORI;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(401, r#"{"error":"invalid_client"}"#), FakeAnswer::Same]);
    expired_shiki(&h, None);
    let evs = h.job(Job::CheckAccount { tracker: shiki });
    assert!(has(&evs, |e| matches!(e, Event::NeedsSignIn { tracker } if *tracker == shiki)), "{evs:?}");
    assert_eq!(h.site.count(), 2, "two asks, no more");
}

#[test]
fn a_new_sign_in_remembers_which_registration_it_was_made_with() {
    let (h, _page) = listener_sign_in(crate::trackers::SHIKIMORI, vec![FakeAnswer::Json(200, SHIKI_TOKENS), FakeAnswer::Json(200, include_str!("../testdata/shiki_user.json"))], "/shikimori?code=made-up-code&state={st}");
    h.wait_for("a sign-in", |e| matches!(e, Event::SignedIn { .. }));
    assert_eq!(load_accounts(&h.dir)[0].client, Some(Platform::Desktop));
}

// The shape of a backup made before the registration was kept: refresh tokens, no platform.
#[test]
fn an_unmarked_bangumi_sign_in_from_a_computer_renews_on_a_phone_by_trying_the_other_registration() {
    let bgm = crate::trackers::BANGUMI;
    let mut h = H::new(clk!(), vec![FakeAnswer::Json(401, r#"{"error":"invalid_client"}"#), FakeAnswer::Json(200, MAL_TOKENS), FakeAnswer::Json(200, r#"{"username":"holo","nickname":"Holo"}"#)]);
    save_account(&h.dir, &Account { tracker: bgm, token: Token::new("old".into()), renew: Some(Token::new("ren-b".into())), expires_ms: T0 - 1, expired: false, user: "holo".into(), client: None }).unwrap();
    h.job(Job::CheckAccount { tracker: bgm });
    assert!(h.bodies()[0].contains("client_id=bgm-phone") && h.bodies()[1].contains("client_id=bgm-desktop") && h.bodies()[1].contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A47821%2Fbangumi"), "{:?}", h.bodies());
    let a = &load_accounts(&h.dir)[0];
    assert!(!a.expired && a.client == Some(Platform::Desktop) && a.token.expose() != "old");
}

#[test]
fn an_unmarked_sign_in_on_the_computer_that_made_it_renews_with_one_ask() {
    let comick = crate::trackers::COMICK;
    let mut h = H::build(clk!(), vec![FakeAnswer::Json(200, include_str!("../testdata/comick_tokens.json")), FakeAnswer::Json(200, include_str!("../testdata/comick_me.json"))], Platform::Desktop, 0, None);
    save_account(&h.dir, &Account { tracker: comick, token: Token::new("old".into()), renew: Some(Token::new("ren-c".into())), expires_ms: T0 - 1, expired: false, user: "u".into(), client: None }).unwrap();
    h.job(Job::CheckAccount { tracker: comick });
    assert_eq!(h.bodies().iter().filter(|b| b.contains("grant_type=refresh_token")).count(), 1, "{:?}", h.bodies());
    assert!(h.bodies()[0].contains("client_id=test-client"));
    assert!(!load_accounts(&h.dir)[0].expired);
}

#[test]
fn superseded_discover_and_meta_tickets_skip_stale_http_work() {
    let disc_ok = r#"{"data":{"Page":{"pageInfo":{"hasNextPage":false},"media":[{"id":101,"title":{"userPreferred":"Frieren","romaji":"Frieren","english":"Frieren"},"coverImage":{"large":"https://img/1.jpg"},"averageScore":91,"format":"TV","episodes":28,"chapters":null}]}}}"#;
    let h = H::new(clk!(), vec![FakeAnswer::Json(200, disc_ok), FakeAnswer::Same]);
    while h.rx.try_recv().is_ok() {}
    // Send 4 rapid Discover switches; tickets 1..=3 are superseded by ticket 4 immediately.
    for ticket in 1..=4u64 {
        h.w.as_ref().unwrap().send(Job::FetchDiscover {
            kind: crate::extras::DiscoverKind::Trending,
            media: Media::Anime,
            page: 1,
            season: None,
            ticket,
        });
    }
    let ev = h.wait_for("latest discover ticket", |e| matches!(e, Event::Discover { ticket: 4, .. }));
    assert!(matches!(ev, Event::Discover { ticket: 4, result: Ok((ref items, false)), .. } if items.len() == 1), "{ev:?}");
    // Superseded tickets must never all run through HTTP; ticket 4 completes cleanly.
    assert!(h.site.count() <= 2, "expected stale discover tickets to be skipped, saw {} HTTP calls", h.site.count());

    // An idle worker with nothing due must not emit spurious Waiting/Idle wakeups.
    let mut spurious = Vec::new();
    while let Ok(e) = h.rx.recv_timeout(Duration::from_millis(120)) {
        if matches!(e, Event::Waiting { .. } | Event::Idle) {
            spurious.push(e);
        }
    }
    assert!(spurious.is_empty(), "idle worker emitted spurious events: {spurious:?}");
}

#[test]
fn meta_proxy_hit_serves_title_airing_and_discover_in_one_request_without_direct_fanout() {
    let clk = clk!();
    (clk.set)(T0);
    let title_reply = r#"{
        "found": true,
        "meta": {
            "anilist_id": 154587,
            "mal_id": 52991,
            "title": "Sousou no Frieren",
            "average_score": 91,
            "total": 28,
            "scores": [
                {"site":"MyAnimeList","score_x100":930,"rank":1,"votes":500000},
                {"site":"AniList","score_x100":910,"rank":2,"votes":null}
            ],
            "scores_complete": true,
            "fetched_at": 1741780800000
        }
    }"#;
    let airing_reply = r#"{
        "entries": [{"anilist_id":154587,"mal_id":52991,"title":"Sousou no Frieren","episode":12,"airing_at":1800000000,"total_episodes":28,"score":91,"format":"TV"}]
    }"#;
    let discover_reply = r#"{
        "items": [{"anilist_id":154587,"mal_id":52991,"title":"Sousou no Frieren","media":1,"cover_url":"https://img/f.jpg","score":91,"year":2023,"format":"TV","total":28}],
        "has_more": true
    }"#;
    let site = FakeSite::start(vec![
        FakeAnswer::Json(200, title_reply),
        FakeAnswer::Json(200, airing_reply),
        FakeAnswer::Json(200, discover_reply),
    ]);
    let dir = test_dir("worker-proxy-hit");
    let _conn = store::test_support::open(Some(&dir.join("manga.db")));
    let (tx, rx) = std::sync::mpsc::channel();
    let cfg = WorkerConfig {
        data_dir: dir.clone(),
        db_path: dir.join("manga.db"),
        on: Platform::Desktop,
        net: Box::new(RedirectNet { to: site.addr }),
        clients: test_clients,
        clock: clk.now,
        loopback_port: 0,
        loopback_wait: crate::loopback::LOOPBACK_WAIT,
        gate: None,
    };
    let w = Worker::spawn_with_meta_proxy(cfg, Some(("https://meta.example".into(), Some("secret-k".into()))), move |e| {
        let _ = tx.send(e);
    });
    // Wait initial Idle
    loop {
        if matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Event::Idle) {
            break;
        }
    }

    w.send(Job::FetchTitleMeta { manga_id: 0, media: Media::Anime, anilist_id: Some(154587), mal_id: None, title: "Frieren".into(), alt_titles: vec![], ticket: 1 });
    let ev = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    match ev {
        Event::TitleMeta { ticket: 1, manga_id: 0, result: Ok(Some(m)) } => {
            assert_eq!(m.anilist_id, 154587);
            assert!(m.scores_complete);
            assert_eq!(m.scores.len(), 2);
        }
        other => panic!("expected proxy TitleMeta hit, got {other:?}"),
    }

    w.send(Job::FetchAiringSchedule { from_s: 1000, to_s: 2000, ticket: 2 });
    let ev = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(ev, Event::AiringSchedule { ticket: 2, result: Ok(ref list) } if list.len() == 1), "{ev:?}");

    w.send(Job::FetchDiscover { kind: crate::extras::DiscoverKind::Trending, media: Media::Anime, page: 1, season: None, ticket: 3 });
    let ev = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(ev, Event::Discover { ticket: 3, result: Ok((ref items, true)), .. } if items.len() == 1), "{ev:?}");

    // Exactly 3 HTTP requests total: zero secondary-site fan-out and zero AniList GraphQL calls.
    assert_eq!(site.count(), 3, "expected exactly 3 proxy requests, saw {}", site.count());
    let seen = site.seen.lock().unwrap().clone();
    assert!(seen[0].starts_with("GET /v1/title?media=anime&al=154587"), "{seen:?}");
    assert!(seen[1].starts_with("GET /v1/airing"), "{seen:?}");
    assert!(seen[2].starts_with("GET /v1/discover?media=anime&kind=trending&page=1"), "{seen:?}");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn meta_proxy_failure_falls_back_to_direct_api_and_cools_proxy_down() {
    let clk = clk!();
    (clk.set)(T0);
    let disc_direct = r#"{"data":{"Page":{"pageInfo":{"hasNextPage":false},"media":[{"id":101,"title":{"userPreferred":"Frieren","romaji":"Frieren","english":"Frieren"},"coverImage":{"large":"https://img/1.jpg"},"averageScore":91,"format":"TV","episodes":28,"chapters":null}]}}}"#;
    let site = FakeSite::start(vec![
        // 1st call: proxy returns 503 -> must fall back immediately to direct AniList GraphQL
        FakeAnswer::Json(503, r#"{"error":"upstream busy"}"#),
        // 2nd call: direct AniList discover succeeds
        FakeAnswer::Json(200, disc_direct),
        // 3rd call (during 2-min proxy cooldown): skips proxy entirely and goes straight to AniList
        FakeAnswer::Json(200, disc_direct),
    ]);
    let dir = test_dir("worker-proxy-fallback");
    let _conn = store::test_support::open(Some(&dir.join("manga.db")));
    let (tx, rx) = std::sync::mpsc::channel();
    let cfg = WorkerConfig {
        data_dir: dir.clone(),
        db_path: dir.join("manga.db"),
        on: Platform::Desktop,
        net: Box::new(RedirectNet { to: site.addr }),
        clients: test_clients,
        clock: clk.now,
        loopback_port: 0,
        loopback_wait: crate::loopback::LOOPBACK_WAIT,
        gate: None,
    };
    let w = Worker::spawn_with_meta_proxy(cfg, Some(("https://meta.example".into(), None)), move |e| {
        let _ = tx.send(e);
    });
    loop {
        if matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Event::Idle) {
            break;
        }
    }

    w.send(Job::FetchDiscover { kind: crate::extras::DiscoverKind::Trending, media: Media::Anime, page: 1, season: None, ticket: 1 });
    let ev = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(ev, Event::Discover { ticket: 1, result: Ok((ref items, false)), .. } if items.len() == 1), "{ev:?}");

    // Second request 10 s later (inside 2-minute proxy cooldown) should bypass proxy directly to POST /
    (clk.set)(T0 + 10_000);
    w.send(Job::FetchDiscover { kind: crate::extras::DiscoverKind::TopRated, media: Media::Manga, page: 1, season: None, ticket: 2 });
    let ev = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(ev, Event::Discover { ticket: 2, result: Ok((ref items, false)), .. } if items.len() == 1), "{ev:?}");

    let seen = site.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "expected [proxy 503, direct POST, direct POST while cooled], saw {seen:?}");
    assert!(seen[0].starts_with("GET /v1/discover"), "{seen:?}");
    assert!(seen[1].starts_with("POST /"), "{seen:?}");
    assert!(seen[2].starts_with("POST /"), "{seen:?}");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn novel_title_meta_resolves_via_manga_adaptation_relation_when_novel_search_misses() {
    let clk = clk!();
    (clk.set)(T0);
    let empty_novel = r#"{"data":{"Page":{"media":[]}}}"#;
    let manga_with_novel_rel = r#"{
        "data": { "Page": { "media": [{
            "id": 151360,
            "idMal": 151183,
            "format": "MANGA",
            "popularity": 6595,
            "title": { "userPreferred": "Douka Ore wo Houtte Oitekure", "english": "Let Me Be Single in Peace!" },
            "relations": { "edges": [{
                "relationType": "ADAPTATION",
                "node": { "id": 142243, "type": "MANGA", "format": "NOVEL", "title": { "userPreferred": "Douka Ore wo Houtte Oitekure" }, "coverImage": { "large": "" }, "startDate": { "year": 2021 } }
            }] }
        }] } }
    }"#;
    let novel_detail = r#"{
        "data": { "Media": {
            "id": 142243,
            "idMal": 145372,
            "format": "NOVEL",
            "title": { "userPreferred": "Douka Ore wo Houtte Oitekure" },
            "genres": ["Comedy", "Romance"],
            "status": "RELEASING",
            "volumes": 4
        } }
    }"#;
    let site = FakeSite::start(vec![
        // 1. Direct format_in:[NOVEL] search misses
        FakeAnswer::Json(200, empty_novel),
        // 2. Unfiltered MANGA fallback returns Manga with NOVEL relation 142243
        FakeAnswer::Json(200, manga_with_novel_rel),
        // 3. Follow NOVEL relation ID 142243
        FakeAnswer::Json(200, novel_detail),
        // 4. Secondary score lookups (return 404/empty quickly)
        FakeAnswer::Json(404, "{}"),
        FakeAnswer::Json(404, "{}"),
        FakeAnswer::Json(404, "{}"),
        FakeAnswer::Json(404, "{}"),
        FakeAnswer::Json(404, "{}"),
        FakeAnswer::Json(404, "{}"),
    ]);
    let dir = test_dir("worker-novel-rel-fallback");
    let _conn = store::test_support::open(Some(&dir.join("manga.db")));
    let (tx, rx) = std::sync::mpsc::channel();
    let cfg = WorkerConfig {
        data_dir: dir.clone(),
        db_path: dir.join("manga.db"),
        on: Platform::Desktop,
        net: Box::new(RedirectNet { to: site.addr }),
        clients: test_clients,
        clock: clk.now,
        loopback_port: 0,
        loopback_wait: crate::loopback::LOOPBACK_WAIT,
        gate: None,
    };
    let w = Worker::spawn(cfg, move |e| {
        let _ = tx.send(e);
    });
    loop {
        if matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Event::Idle) {
            break;
        }
    }
    w.send(Job::FetchTitleMeta {
        manga_id: 0,
        media: Media::Novel,
        anilist_id: None,
        mal_id: None,
        title: "Please Leave Me Alone".into(),
        alt_titles: vec![],
        ticket: 1,
    });
    let mut got_id = None;
    let mut got_fmt = String::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while std::time::Instant::now() < deadline {
        if let Ok(Event::TitleMeta { ticket: 1, result: Ok(Some(m)), .. }) = rx.recv_timeout(Duration::from_secs(2)) {
            got_id = Some(m.anilist_id);
            got_fmt = m.format.clone();
            if m.scores_complete {
                break;
            }
        }
    }
    assert_eq!(got_id, Some(142243));
    assert_eq!(got_fmt, "Novel");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}
