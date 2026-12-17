//! A real browser window, for sites whose bot check (Cloudflare, DDoS-Guard) has to be
//! passed in a browser. Uses the system's own engine (WebKitGTK on Linux, WebView2 on
//! Windows, WebKit on macOS). The person may have to tick a box; when the page is no
//! longer a check page, its cookies and the engine's identity go back to the extension
//! and the window closes. Requests for a site whose window is already open wait on it.
//!
//! [run] must own the main thread; the app talks to it through a [Proxy], for example
//! with [page_handler] as the helper's call handler.

use serde_json::{Value, json};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder};
use wry::{WebView, WebViewBuilder};

/// Page titles that mean a bot check is still showing.
const CHECKING: [&str; 8] = ["just a moment", "checking your browser", "ddos-guard", "attention required", "please wait", "performing security verification", "browser verification", "checking that you're not a bot"];

/// Words on a page that means the site has refused this computer outright: there is no
/// box to tick, so waiting on it only leaves a window in the way.
const BLOCKED: [&str; 4] = ["you have been blocked", "error 1020", "error 1006", "access denied"];

/// The window opens hidden; if the page still says nothing after this long, it is shown so
/// the person can see why.
const SHOW_AFTER: Duration = Duration::from_secs(4);

/// How long the person gets to pass a check.
const LIMIT: Duration = Duration::from_secs(300);

/// After the person closed a site's window, its next requests fail at once for this long instead of opening another window (a library of covers would otherwise
/// reopen it after every close).
const QUIET: Duration = Duration::from_secs(600);

/// After a check ended (passed, or given up on), later requests for the same site get its answer
/// again for this long instead of opening another window: the extension retries its request with
/// the cookies the answer carried, and a library of covers must not ask a second time.
const COOL_OFF: Duration = Duration::from_secs(60);

/// The site a request belongs to for a check: its registrable domain, so `animepahe.si` and
/// `i.animepahe.si` (the picture host) share one check and one answer, as they share cookies.
pub(crate) fn scope_of(host: &str) -> String {
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h).trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() <= 2 || host.parse::<std::net::IpAddr>().is_ok() {
        return host;
    }
    // A country code with a generic second level (co.uk, com.au) takes one label more.
    let second_level = ["co", "com", "org", "net", "gov", "edu", "ac", "or", "ne", "go"];
    let n = labels.len();
    let keep = if labels[n - 1].len() == 2 && second_level.contains(&labels[n - 2]) { 3 } else { 2 };
    labels[n - keep..].join(".")
}

/// Sites whose window the person closed (and when), sites that blocked us (those stay blocked
/// until the app is restarted), and the answer of the check that ended last for each site.
/// All keyed by the site's scope.
#[derive(Default)]
struct Refusals {
    closed: std::collections::HashMap<String, Instant>,
    blocked: std::collections::HashSet<String>,
    answered: std::collections::HashMap<String, (Instant, Value)>,
}

impl Refusals {
    fn remember(&mut self, host: &str, now: Instant) {
        self.closed.insert(scope_of(host), now);
    }

    fn block(&mut self, host: &str) {
        self.blocked.insert(scope_of(host));
    }

    fn recently(&self, host: &str, now: Instant) -> bool {
        let scope = scope_of(host);
        self.blocked.contains(&scope) || self.closed.get(&scope).is_some_and(|&t| now.saturating_duration_since(t) <= QUIET)
    }

    /// A check for this site ended with `answer`.
    fn answered(&mut self, host: &str, answer: Value, now: Instant) {
        self.answered.insert(scope_of(host), (now, answer));
    }

    /// The answer of a check that ended a moment ago for this site, if one did.
    fn just_answered(&self, host: &str, now: Instant) -> Option<Value> {
        self.answered.get(&scope_of(host)).filter(|(t, _)| now.saturating_duration_since(*t) <= COOL_OFF).map(|(_, a)| a.clone())
    }
}

/// How a check ended.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Outcome {
    /// Past the check: the answer carries the cookies.
    Passed,
    /// The person closed the window.
    Closed,
    /// The site turned this computer away.
    Blocked,
    /// Nothing worked in the time allowed, or no window could be made.
    GaveUp,
}

/// What a new request for a check is to do.
enum Next<R> {
    /// Answer it now with this (a recent check's answer, or a refusal).
    Answer(R, Value),
    /// Another request of the site is already being checked: it will be answered with that one.
    Joined,
    /// Nothing is checking this site: open the window.
    Open,
}

/// The rules for who may open a check window: one at a time per site (all hosts of a registrable
/// domain are one site), later requests wait on it and get its answer, and a check that just ended
/// is not asked for again for a while. `R` is how an answer reaches the one waiting.
struct Checks<R> {
    refused: Refusals,
    /// The site's checks being run, with everyone who waits on each and the address they asked for.
    running: std::collections::HashMap<String, Vec<(String, R)>>,
}

impl<R> Default for Checks<R> {
    fn default() -> Self {
        Checks { refused: Refusals::default(), running: Default::default() }
    }
}

impl<R> Checks<R> {
    fn ask(&mut self, url: &str, reply: R, now: Instant) -> Next<R> {
        let host = host_of(url);
        if self.refused.recently(&host, now) {
            return Next::Answer(reply, json!({"url": url, "cookies": [], "err": "this site was closed or blocked a moment ago"}));
        }
        if let Some(a) = self.refused.just_answered(&host, now) {
            return Next::Answer(reply, answer_for(&a, url));
        }
        match self.running.get_mut(&scope_of(&host)) {
            Some(waiters) => {
                waiters.push((url.to_string(), reply));
                Next::Joined
            }
            None => {
                self.running.insert(scope_of(&host), vec![(url.to_string(), reply)]);
                Next::Open
            }
        }
    }

    /// The check for `host`'s site ended: everyone who waited on it, each with its own answer.
    fn finish(&mut self, host: &str, outcome: Outcome, answer: Value, now: Instant) -> Vec<(R, Value)> {
        match outcome {
            Outcome::Closed => self.refused.remember(host, now),
            Outcome::Blocked => self.refused.block(host),
            Outcome::Passed | Outcome::GaveUp => self.refused.answered(host, answer.clone(), now),
        }
        self.running.remove(&scope_of(host)).unwrap_or_default().into_iter().map(|(u, r)| (r, answer_for(&answer, &u))).collect()
    }
}

/// An answer for another request of the same site: the same cookies, with that request's own address.
fn answer_for(answer: &Value, url: &str) -> Value {
    let mut a = answer.clone();
    a["url"] = json!(url);
    a
}

pub enum Ask {
    /// Open [url]; answer on [reply] with `{"url", "cookies": [{"url", "set"}]}` (and "err" if it gave up).
    Open { url: String, headers: Value, user_agent: String, reply: Sender<Value> },
    Quit,
}

struct Open {
    url: String,
    host: String,
    started: Instant,
    /// Whether the window is on screen yet (it opens hidden).
    shown: bool,
    /// The page's latest title and the engine's real User-Agent, filled in by a script callback.
    title: Arc<Mutex<Option<String>>>,
    engine_ua: Arc<Mutex<String>>,
    // Dropping these closes the window.
    webview: WebView,
    _window: Window,
}

pub fn event_loop() -> EventLoop<Ask> {
    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<Ask>::with_user_event().build();
    // On the Mac a program outside an app bundle otherwise gets its own Dock icon (the
    // generic "exec" one) and an app-switcher entry. As an accessory it has neither; its
    // window still comes to the front when a check needs a click.
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }
    event_loop
}

pub type Proxy = EventLoopProxy<Ask>;

/// Runs the windows until [Ask::Quit]. Must be called on the main thread.
pub fn run(event_loop: EventLoop<Ask>) -> ! {
    let mut open: Vec<Open> = Vec::new();
    let mut checks: Checks<Sender<Value>> = Checks::default();
    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(500));
        match event {
            // The extension's wished-for identity (user_agent) is not used; see make().
            Event::UserEvent(Ask::Open { url, headers, user_agent: _, reply }) => match checks.ask(&url, reply, Instant::now()) {
                Next::Answer(reply, answer) => {
                    let _ = reply.send(answer);
                }
                Next::Joined => {}
                Next::Open => match make(target, &url, &headers) {
                    Ok((window, webview)) => open.push(Open { url: url.clone(), host: host_of(&url), started: Instant::now(), shown: false, title: Arc::default(), engine_ua: Arc::default(), webview, _window: window }),
                    Err(e) => {
                        for (reply, answer) in checks.finish(&host_of(&url), Outcome::GaveUp, json!({"url": url, "cookies": [], "err": e}), Instant::now()) {
                            let _ = reply.send(answer);
                        }
                    }
                },
            },
            Event::UserEvent(Ask::Quit) => *flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } => {
                // The person closed it: give up on that page.
                open.retain(|o| {
                    if o._window.id() != window_id {
                        return true;
                    }
                    let gone = json!({"url": o.url, "cookies": [], "err": "the window was closed"});
                    for (reply, answer) in checks.finish(&o.host, Outcome::Closed, gone, Instant::now()) {
                        let _ = reply.send(answer);
                    }
                    false
                });
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                open.retain_mut(|o| {
                    let title = o.title.lock().unwrap().clone();
                    if !o.shown && should_show(title.as_deref(), o.started.elapsed()) {
                        o._window.set_visible(true);
                        o._window.set_focus();
                        o.shown = true;
                    }
                    if title.as_deref().is_some_and(blocked) {
                        let gone = json!({"url": o.url, "cookies": [], "err": "the site blocked this computer"});
                        for (reply, answer) in checks.finish(&o.host, Outcome::Blocked, gone, Instant::now()) {
                            let _ = reply.send(answer);
                        }
                        return false;
                    }
                    // A page that isn't the check (by title and by its first words) means it was passed.
                    // Plain responses such as JSON have no title, so the text counts too.
                    let passed = title.as_deref().is_some_and(past_the_check);
                    let timed_out = o.started.elapsed() > LIMIT;
                    if passed || timed_out {
                        let ua = o.engine_ua.lock().unwrap().clone();
                        let mut out = json!({"url": o.url, "cookies": cookies(&o.webview, &o.url), "title": title.as_deref().map(|t| t.chars().take(60).collect::<String>()), "ua": ua});
                        if !passed {
                            out["err"] = json!(format!("the site's check wasn't passed within {} s", LIMIT.as_secs()));
                        }
                        for (reply, answer) in checks.finish(&o.host, if passed { Outcome::Passed } else { Outcome::GaveUp }, out, Instant::now()) {
                            let _ = reply.send(answer);
                        }
                        return false;
                    }
                    let (slot, ua_slot) = (o.title.clone(), o.engine_ua.clone());
                    let js = "[document.contentType || '', document.title, document.body ? document.body.innerText.slice(0, 300) : '', navigator.userAgent]";
                    let _ = o.webview.evaluate_script_with_callback(js, move |t| {
                        if let Ok((kind, title, text, ua)) = serde_json::from_str::<(String, String, String, String)>(&t) {
                            *slot.lock().unwrap() = Some(seen(&kind, &title, &text));
                            *ua_slot.lock().unwrap() = ua;
                        }
                    });
                    true
                });
            }
            _ => {}
        }
    })
}

fn make(target: &tao::event_loop::EventLoopWindowTarget<Ask>, url: &str, headers: &Value) -> Result<(Window, WebView), String> {
    let window = WindowBuilder::new()
        .with_title("Holo Manga — site check")
        // Hidden until the page turns out to need a person (see should_show).
        .with_visible(false)
        .with_inner_size(tao::dpi::LogicalSize::new(900.0, 800.0))
        .build(target)
        .map_err(|e| format!("couldn't open a window: {e}"))?;
    let mut map = http::HeaderMap::new();
    for (k, v) in headers.as_object().into_iter().flatten() {
        if let (Ok(k), Some(Ok(v))) = (k.parse::<http::HeaderName>(), v.as_str().map(http::HeaderValue::from_str)) {
            map.insert(k, v);
        }
    }
    // The engine keeps its own identity: pretending to be another browser (the extension
    // asks for Android Chrome) makes Cloudflare repeat its check forever. The caller gets
    // the real identity back ("ua") so the extension's requests can match the cookie.
    let builder = WebViewBuilder::new().with_url_and_headers(url, map);
    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().ok_or("no window box")?)
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window);
    let webview = webview.map_err(|e| format!("couldn't start the browser engine: {e}"))?;
    Ok((window, webview))
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or_default().to_string()
}

/// The page's cookies, as `Set-Cookie` lines with the address each belongs to.
fn cookies(webview: &WebView, url: &str) -> Vec<Value> {
    let host = host_of(url);
    webview
        .cookies_for_url(url)
        .unwrap_or_default()
        .into_iter()
        .map(|c| {
            let domain = c.domain().map(|d| d.trim_start_matches('.').to_string()).unwrap_or_else(|| host.clone());
            let path = c.path().unwrap_or("/").to_string();
            json!({"url": format!("https://{domain}{path}"), "set": c.to_string()})
        })
        .collect()
}

/// Callback invoked for `"page"` browser-check requests from the desktop app.
pub type CallHandler = std::sync::Arc<dyn Fn(&str, &serde_json::Value) -> serde_json::Value + Send + Sync>;

/// A call handler that opens `"page"` calls in this window loop and waits
/// for the result (at most [LIMIT] and a little).
pub fn page_handler(proxy: Proxy) -> CallHandler {
    let proxy = std::sync::Mutex::new(proxy);
    std::sync::Arc::new(move |kind, msg| {
        if kind != "page" {
            return json!({"err": format!("{kind} isn't supported")});
        }
        let url = msg["url"].as_str().unwrap_or_default().to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        let ask = Ask::Open { url: url.clone(), headers: msg["headers"].clone(), user_agent: msg["ua"].as_str().unwrap_or_default().into(), reply: tx };
        if proxy.lock().unwrap().send_event(ask).is_err() {
            return json!({"url": url, "err": "the app is closing"});
        }
        rx.recv_timeout(LIMIT + Duration::from_secs(20)).unwrap_or_else(|_| json!({"url": url, "err": "no answer from the browser window"}))
    })
}

/// What the page shows, in words: a picture or other file has no title in WebKitGTK, so
/// its kind stands in for one (WebView2 titles pictures by their name and size).
fn seen(kind: &str, title: &str, text: &str) -> String {
    if !kind.is_empty() && !kind.starts_with("text/html") {
        return kind.to_string();
    }
    format!("{title} {text}")
}

/// Whether the hidden window should now be shown: only for a check a person has to pass
/// (never for a block page or a page that got through by itself), or a page that has
/// shown nothing for [SHOW_AFTER].
fn should_show(seen: Option<&str>, elapsed: Duration) -> bool {
    match seen {
        Some(s) => !blocked(s) && !past_the_check(s),
        None => elapsed >= SHOW_AFTER,
    }
}

/// The page is the site turning us away for good, not a check to pass.
fn blocked(seen: &str) -> bool {
    let t = seen.to_lowercase();
    BLOCKED.iter().any(|b| t.contains(b))
}

/// What the page shows (its kind when it isn't a web page, else its title and first
/// words) says the site's check was passed: something is there, and it isn't the check.
fn past_the_check(seen: &str) -> bool {
    let t = seen.to_lowercase();
    !t.trim().is_empty() && !CHECKING.iter().any(|c| t.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_page_is_final_and_is_not_a_check_to_wait_on() {
        let cf = seen("text/html", "Attention Required! | Cloudflare", "Sorry, you have been blocked\nYou are unable to access 2xstorage.com");
        assert!(blocked(&cf));
        assert!(blocked(&seen("text/html", "Access denied | example.com used Cloudflare to restrict access", "Error 1020")));
        assert!(!blocked(&seen("text/html", "Just a moment...", "Verifying you are human")));
        assert!(!blocked(&seen("image/jpeg", "", "")));
    }

    #[test]
    fn a_site_whose_window_was_closed_or_blocked_is_left_alone_for_a_while() {
        let t0 = Instant::now();
        let mut r = Refusals::default();
        assert!(!r.recently("2xstorage.com", t0));
        r.remember("2xstorage.com", t0);
        assert!(r.recently("2xstorage.com", t0 + Duration::from_secs(60)));
        assert!(!r.recently("other.com", t0 + Duration::from_secs(60)));
        assert!(!r.recently("2xstorage.com", t0 + QUIET + Duration::from_secs(1)), "asked again later");
        r.block("blocked.com");
        assert!(r.recently("blocked.com", t0 + QUIET * 10), "a site that blocked us stays left alone");
    }

    #[test]
    fn a_picture_or_a_page_counts_as_past_the_check_but_the_check_does_not() {
        assert!(past_the_check(&seen("image/jpeg", "", "")));
        assert!(past_the_check(&seen("application/json", "", "{\"ok\":1}")));
        assert!(past_the_check(&seen("text/html", "AnimePahe", "Latest releases")));
        assert!(!past_the_check(&seen("text/html", "Just a moment...", "")));
        assert!(!past_the_check(&seen("text/html", "MangaDex - Browser verification...", "Checking that you're not a bot...")));
        assert!(!past_the_check(&seen("text/html", "DDoS-Guard", "Checking your browser")));
        assert!(!past_the_check(&seen("text/html", "", "")));
    }

    #[test]
    fn the_window_shows_only_when_a_person_is_needed() {
        let check = seen("text/html", "Just a moment...", "Verifying you are human");
        let block = seen("text/html", "Attention Required! | Cloudflare", "Sorry, you have been blocked");
        let page = seen("text/html", "AnimePahe", "Latest releases");
        let early = Duration::from_millis(800);
        assert!(should_show(Some(&check), early), "a check to pass");
        assert!(!should_show(Some(&block), early), "a block page is never shown");
        assert!(!should_show(Some(&page), early), "a page that passed by itself is never shown");
        assert!(!should_show(None, early), "still loading");
        assert!(should_show(None, SHOW_AFTER + early), "nothing after a while: let the person see why");
    }

    /// A fake site: every request is refused with a challenge until its one check has run.
    /// Returns how many checks (windows) it took and the answers each request got.
    fn cover_run(urls: &[&str]) -> (usize, Vec<Value>) {
        let t = Instant::now();
        let mut checks: Checks<usize> = Checks::default();
        let mut windows = 0;
        let mut answers: Vec<Option<Value>> = vec![None; urls.len()];
        let mut first: Option<&str> = None;
        for (i, u) in urls.iter().enumerate() {
            match checks.ask(u, i, t) {
                Next::Open => {
                    windows += 1;
                    first = Some(u);
                }
                Next::Joined => {}
                Next::Answer(i, a) => answers[i] = Some(a),
            }
        }
        // The one window passes its check.
        if let Some(u) = first {
            let out = json!({"url": u, "cookies": [{"url": "https://animepahe.example/", "set": "cf=1"}], "ua": "Engine/1"});
            for (i, a) in checks.finish(&host_of(u), Outcome::Passed, out, t + Duration::from_secs(5)) {
                answers[i] = Some(a);
            }
        }
        (windows, answers.into_iter().map(|a| a.expect("every request was answered")).collect())
    }

    #[test]
    fn a_list_of_covers_asks_for_one_check_and_every_cover_retries_after_it() {
        let urls = ["https://i.animepahe.example/a.jpg", "https://i.animepahe.example/b.jpg", "https://animepahe.example/api", "https://i.animepahe.example/c.jpg", "https://i.animepahe.example/d.jpg", "https://i.animepahe.example/e.jpg"];
        let (windows, answers) = cover_run(&urls);
        assert_eq!(windows, 1, "one check for the whole list");
        for (u, a) in urls.iter().zip(&answers) {
            assert_eq!(a["url"], *u, "each request gets its own address back");
            assert_eq!(a["cookies"][0]["set"], "cf=1", "and the cookies, to retry with");
        }
    }

    #[test]
    fn a_check_that_just_ended_or_was_closed_is_not_asked_again_for_a_while() {
        let t = Instant::now();
        let mut c: Checks<u8> = Checks::default();
        assert!(matches!(c.ask("https://animepahe.example/", 0, t), Next::Open));
        let done = c.finish("animepahe.example", Outcome::Passed, json!({"url": "https://animepahe.example/", "cookies": [], "ua": "E"}), t);
        assert_eq!(done.len(), 1);
        // The picture host, a moment later: answered from the check, no window.
        match c.ask("https://i.animepahe.example/x.jpg", 1, t + Duration::from_secs(10)) {
            Next::Answer(1, a) => assert_eq!(a["url"], "https://i.animepahe.example/x.jpg"),
            _ => panic!("expected the recent answer"),
        }
        // After the cool-off it may check again.
        assert!(matches!(c.ask("https://i.animepahe.example/x.jpg", 2, t + COOL_OFF + Duration::from_secs(1)), Next::Open));
        // A window the person closed: every host of the site is left alone.
        let mut c: Checks<u8> = Checks::default();
        assert!(matches!(c.ask("https://other.example/", 0, t), Next::Open));
        c.finish("other.example", Outcome::Closed, json!({"err": "the window was closed"}), t);
        assert!(matches!(c.ask("https://i.other.example/a.jpg", 1, t + Duration::from_secs(30)), Next::Answer(1, _)));
    }

    #[test]
    fn hosts_of_one_site_share_a_scope_and_other_sites_do_not() {
        assert_eq!(scope_of("i.animepahe.si"), scope_of("animepahe.si"));
        assert_eq!(scope_of("www.animepahe.si:443"), "animepahe.si");
        assert_eq!(scope_of("img.site.co.uk"), "site.co.uk");
        assert_ne!(scope_of("a.co.uk"), scope_of("b.co.uk"));
        assert_ne!(scope_of("animepahe.si"), scope_of("animepahe.ru"));
        assert_eq!(scope_of("localhost"), "localhost");
        assert_eq!(scope_of("127.0.0.1"), "127.0.0.1");
    }
}
