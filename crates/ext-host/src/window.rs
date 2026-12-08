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
const CHECKING: [&str; 6] = ["just a moment", "checking your browser", "ddos-guard", "attention required", "please wait", "performing security verification"];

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

/// Sites whose window the person closed (and when), and sites that blocked us: those stay
/// blocked until the app is restarted.
#[derive(Default)]
struct Refusals {
    closed: std::collections::HashMap<String, Instant>,
    blocked: std::collections::HashSet<String>,
}

impl Refusals {
    fn remember(&mut self, host: &str, now: Instant) {
        self.closed.insert(host.to_string(), now);
    }

    fn block(&mut self, host: &str) {
        self.blocked.insert(host.to_string());
    }

    fn recently(&self, host: &str, now: Instant) -> bool {
        self.blocked.contains(host) || self.closed.get(host).is_some_and(|&t| now.saturating_duration_since(t) <= QUIET)
    }
}

pub enum Ask {
    /// Open [url]; answer on [reply] with `{"url", "cookies": [{"url", "set"}]}` (and "err" if it gave up).
    Open { url: String, headers: Value, user_agent: String, reply: Sender<Value> },
    Quit,
}

struct Open {
    url: String,
    host: String,
    /// Everyone waiting on this page: later requests for the same site wait on the window already open.
    replies: Vec<Sender<Value>>,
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
    let mut refused = Refusals::default();
    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(500));
        match event {
            // The extension's wished-for identity (user_agent) is not used; see make().
            Event::UserEvent(Ask::Open { url, headers, user_agent: _, reply }) => {
                let host = host_of(&url);
                if refused.recently(&host, Instant::now()) {
                    let _ = reply.send(json!({"url": url, "cookies": [], "err": "this site was closed or blocked a moment ago"}));
                    return;
                }
                if let Some(o) = open.iter_mut().find(|o| o.host == host) {
                    o.replies.push(reply);
                    return;
                }
                match make(target, &url, &headers) {
                    Ok((window, webview)) => open.push(Open { url, host, replies: vec![reply], started: Instant::now(), shown: false, title: Arc::default(), engine_ua: Arc::default(), webview, _window: window }),
                    Err(e) => {
                        let _ = reply.send(json!({"url": url, "cookies": [], "err": e}));
                    }
                }
            }
            Event::UserEvent(Ask::Quit) => *flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } => {
                // The person closed it: give up on that page.
                open.retain(|o| {
                    if o._window.id() != window_id {
                        return true;
                    }
                    refused.remember(&o.host, Instant::now());
                    for r in &o.replies {
                        let _ = r.send(json!({"url": o.url, "cookies": [], "err": "the window was closed"}));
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
                        refused.block(&o.host);
                        for r in &o.replies {
                            let _ = r.send(json!({"url": o.url, "cookies": [], "err": "the site blocked this computer"}));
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
                        for r in &o.replies {
                            let _ = r.send(out.clone());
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

/// A call handler for the helper that opens "page" calls in this window loop and waits
/// for the result (at most [LIMIT] and a little).
pub fn page_handler(proxy: Proxy) -> crate::helper::CallHandler {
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
}
