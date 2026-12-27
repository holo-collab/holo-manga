//! Streaming GET client, redirect + cookie handling, size capping, and URL resolution
//! shared across desktop and iOS extension hosts.

use std::io::{self, Read};
use std::sync::Arc;

use crate::challenge;
use crate::jar::{Jar, RoutedNet, host_of};
use crate::net::{Net, Request, now_ms};

pub struct StreamResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read>,
}

impl StreamResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// Streaming HTTP client (each hop applies jar cookies and strips sensitive headers across origins).
pub trait Client: Send + Sync {
    /// Whether this client can handle a transfer capped at `limit` bytes (buffered clients decline huge single-file streams).
    fn accepts(&self, _limit: u64) -> bool {
        true
    }
    fn open(&self, req: &Request, limit: u64) -> Result<StreamResponse, String>;
}

/// Adapts a whole-response `Net` (Desktop OS HTTP/2 or Android OkHttp) as a `Client` for
/// transfers up to `max_bytes` (manga pages, HLS playlists, HLS segments, subtitles).
pub struct NetClient {
    pub net: Arc<dyn Net>,
    pub max_bytes: u64,
}

impl Client for NetClient {
    fn accepts(&self, limit: u64) -> bool {
        limit <= self.max_bytes
    }

    fn open(&self, req: &Request, _: u64) -> Result<StreamResponse, String> {
        let r = self.net.send(req)?;
        Ok(StreamResponse {
            status: r.status,
            headers: r.headers,
            body: Box::new(io::Cursor::new(r.body)),
        })
    }
}

/// Single-hop `ureq` streaming client (no redirect following; wrapped by `JarClient` or `Downloads`).
pub struct RustClient(pub ureq::Agent);

impl Client for RustClient {
    fn open(&self, req: &Request, _: u64) -> Result<StreamResponse, String> {
        let mut b = ureq::http::Request::builder().method("GET").uri(&req.url);
        for (k, v) in &req.headers {
            if !["host", "connection", "content-length", "accept-encoding"].iter().any(|n| k.eq_ignore_ascii_case(n)) {
                b = b.header(k.as_str(), v.as_str());
            }
        }
        let r = self
            .0
            .run(b.body(()).map_err(|e| e.to_string())?)
            .map_err(|e| format!("couldn't reach the video: {e}"))?;
        Ok(StreamResponse {
            status: r.status().as_u16(),
            headers: r
                .headers()
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_string()))
                .collect(),
            body: Box::new(r.into_body().into_reader()),
        })
    }
}

/// Desktop streaming client: `ureq` with manual redirect hops applying jar cookies per hop.
pub struct JarClient {
    pub agent: ureq::Agent,
    pub jar: Arc<Jar>,
}

impl Client for JarClient {
    fn open(&self, req: &Request, limit: u64) -> Result<StreamResponse, String> {
        let rust = RustClient(self.agent.clone());
        follow_redirects(req, limit, |hop, _| {
            let now = now_ms();
            self.jar.apply(&hop.url, &mut hop.headers, now);
            let answer = rust.open(hop, limit)?;
            self.jar.absorb_set_cookies(&hop.url, &answer.headers, now);
            Ok(answer)
        })
    }
}

/// Streaming client that chooses the OS HTTP/2 native stack vs `ureq` per hop using `RoutedNet`'s rule.
pub struct Downloads {
    pub route: Arc<RoutedNet>,
    pub web: Arc<dyn Client>,
    pub native: Option<Arc<dyn Client>>,
}

impl Client for Downloads {
    fn open(&self, req: &Request, limit: u64) -> Result<StreamResponse, String> {
        follow_redirects(req, limit, |hop, lim| {
            let now = now_ms();
            let native = self.route.uses_native(&hop.url, now)
                && self.native.as_ref().is_some_and(|n| n.accepts(lim));
            self.route.jar.apply(&hop.url, &mut hop.headers, now);
            let client = if native { self.native.as_ref().unwrap() } else { &self.web };
            let answer = client.open(hop, lim);
            if let Ok(resp) = answer.as_ref() {
                self.route.jar.absorb_set_cookies(&hop.url, &resp.headers, now);
            }
            log::debug!(
                "download client {} status {}",
                if native { "native" } else { "rust" },
                answer.as_ref().map_or_else(|_| "failed".into(), |r| r.status.to_string())
            );
            answer
        })
    }
}

fn follow_redirects(
    req: &Request,
    limit: u64,
    mut send_hop: impl FnMut(&mut Request, u64) -> Result<StreamResponse, String>,
) -> Result<StreamResponse, String> {
    let mut current = req.clone();
    for _ in 0..6 {
        let mut hop = current.clone();
        let mut response = send_hop(&mut hop, limit)?;
        if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            let loc = response.header("location").ok_or("redirect has no address")?;
            let next = resolve_url(&current.url, loc);
            if !next.starts_with("https://") && !next.starts_with("http://") {
                return Err("bad address".into());
            }
            if origin(&next) != origin(&current.url) {
                current.headers.retain(|(k, _)| {
                    !["cookie", "authorization", "proxy-authorization"]
                        .iter()
                        .any(|n| k.eq_ignore_ascii_case(n))
                });
            }
            current.url = next;
            continue;
        }
        response.body = Box::new(Capped { inner: response.body, left: limit });
        return Ok(response);
    }
    Err("too many redirects from the video's address".into())
}

pub fn origin(url: &str) -> Option<(String, String)> {
    let uri = url.parse::<ureq::http::Uri>().ok()?;
    Some((uri.scheme_str()?.to_ascii_lowercase(), uri.authority()?.as_str().to_ascii_lowercase()))
}

struct Capped<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(self.left.saturating_add(1).min(usize::MAX as u64) as usize);
        let n = self.inner.read(&mut buf[..len])?;
        if n as u64 > self.left {
            return Err(io::Error::other("the answer is too large"));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

/// Resolves a relative or absolute redirect/playlist URL against `base`, normalizing `.` and `..`.
pub fn resolve_url(base: &str, rel: &str) -> String {
    let rel = rel.trim();
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    let auth = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if let Some(p) = rel.strip_prefix("//") {
        return format!("{scheme}://{p}");
    }
    if rel.starts_with('/') {
        return format!("{scheme}://{auth}{rel}");
    }
    let dir = rest[auth.len()..].split(['?', '#']).next().unwrap_or("");
    let dir = dir.rsplit_once('/').map_or("", |(d, _)| d);
    let mut parts: Vec<&str> = dir.split('/').filter(|x| !x.is_empty()).collect();
    let (path, tail) = rel.split_once(['?', '#']).map_or((rel, ""), |(p, _)| (p, &rel[p.len()..]));
    for seg in path.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            x => parts.push(x),
        }
    }
    format!("{scheme}://{auth}/{}{tail}", parts.join("/"))
}

/// Fetches bytes through an extension `Net` client, following redirects (up to 6 hops) and detecting challenges.
pub fn fetch_through(net: &dyn Net, req: &Request) -> Result<Vec<u8>, String> {
    let host = host_of(&req.url).unwrap_or_else(|| "the site".into());
    let mut url = req.url.clone();
    for _ in 0..6 {
        let r = Request {
            method: "GET".into(),
            url: url.clone(),
            headers: req
                .headers
                .iter()
                .filter(|(k, _)| !k.eq_ignore_ascii_case("accept-encoding") && !k.eq_ignore_ascii_case("host"))
                .cloned()
                .collect(),
            body: Vec::new(),
        };
        let response = net.send(&r)?;
        if matches!(response.status, 301 | 302 | 303 | 307 | 308)
            && let Some((_, loc)) = response.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location"))
        {
            url = resolve_url(&url, loc);
            continue;
        }
        if let Some(failure) = challenge::detect(&url, &response) {
            return Err(failure.wire());
        }
        if response.status >= 400 {
            return Err(format!("HTTP {} from {host}", response.status));
        }
        return Ok(response.body);
    }
    Err(format!("too many redirects from {host}"))
}

/// Sends a picture or text request via `ureq` with jar cookies applied on every redirect hop (up to 6 hops),
/// detecting bot/Cloudflare challenges and capping body size at 48 MiB.
pub fn fetch_with_jar(agent: &ureq::Agent, jar: &Jar, req: &Request) -> Result<Vec<u8>, String> {
    let host = host_of(&req.url).unwrap_or_else(|| "the site".into());
    let mut url = req.url.clone();
    for _ in 0..6 {
        let mut headers = req.headers.clone();
        jar.apply(&url, &mut headers, now_ms());
        let mut b = ureq::http::Request::builder().method("GET").uri(url.as_str());
        for (k, v) in &headers {
            if !k.eq_ignore_ascii_case("accept-encoding") && !k.eq_ignore_ascii_case("host") {
                b = b.header(k.as_str(), v.as_str());
            }
        }
        let r = b.body(()).map_err(|e| e.to_string())?;
        let mut resp = agent.run(r).map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("HTTP {code} from {host}"),
            other => format!("couldn't reach {host}: {other}"),
        })?;
        let status = resp.status().as_u16();
        let response_headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
            .collect();
        jar.absorb_set_cookies(&url, &response_headers, now_ms());
        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some((_, loc)) = response_headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location"))
        {
            url = resolve_url(&url, loc);
            continue;
        }
        let body = resp
            .body_mut()
            .with_config()
            .limit(48 << 20)
            .read_to_vec()
            .map_err(|e| format!("the picture from {host} broke off: {e}"))?;
        let response = crate::net::Response { status, headers: response_headers, body, ..Default::default() };
        if let Some(failure) = challenge::detect(&url, &response) {
            return Err(failure.wire());
        }
        if status >= 400 {
            return Err(format!("HTTP {status} from {host}"));
        }
        return Ok(response.body);
    }
    Err(format!("too many redirects from {host}"))
}

/// Fixed-size worker pool taking boxed jobs in turn with panic isolation.
/// Hints the OS scheduler to place the current worker thread onto efficiency cores / lower priority
/// so background work (library updates, disk caching, cover fetches, downloads) never triggers
/// high-wattage P-core thermal spikes on mobile or laptop CPUs.
pub fn set_thread_qos(background: bool) {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        // Apple Darwin <sys/qos.h>: QOS_CLASS_BACKGROUND = 0x09, QOS_CLASS_UTILITY = 0x11.
        const QOS_CLASS_BACKGROUND: u32 = 0x09;
        const QOS_CLASS_UTILITY: u32 = 0x11;
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        let qos = if background { QOS_CLASS_BACKGROUND } else { QOS_CLASS_UTILITY };
        unsafe {
            let _ = pthread_set_qos_class_self_np(qos, 0);
        }
    }
    #[cfg(target_os = "android")]
    {
        let nice = if background { 10 } else { 6 };
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, nice);
        }
    }
    #[cfg(windows)]
    {
        // Win32 THREAD_PRIORITY_LOWEST = -2, THREAD_PRIORITY_BELOW_NORMAL = -1.
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
        }
        let prio = if background { -2 } else { -1 };
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), prio);
        }
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android", windows)))]
    {
        let _ = background;
    }
}

pub struct Pool {
    jobs: std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>,
}

impl Pool {
    pub fn new(threads: usize, name: &'static str) -> Self {
        // Default to utility QoS so pools spawned from a high-priority render thread never
        // inherit urgent-display (`nice = -8`) priority and boost big/prime CPU clocks.
        Self::build(threads, name, Some(false))
    }

    pub fn new_utility(threads: usize, name: &'static str) -> Self {
        Self::build(threads, name, Some(false))
    }

    pub fn new_background(threads: usize, name: &'static str) -> Self {
        Self::build(threads, name, Some(true))
    }

    fn build(threads: usize, name: &'static str, qos_background: Option<bool>) -> Self {
        let (jobs, rx) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let rx = Arc::new(std::sync::Mutex::new(rx));
        for i in 0..threads {
            let rx = rx.clone();
            let _ = std::thread::Builder::new().name(format!("{name}-{i}")).spawn(move || {
                if let Some(bg) = qos_background {
                    set_thread_qos(bg);
                }
                loop {
                    let Ok(job) = rx.lock().unwrap().recv() else { break };
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                        log::error!("a {name} job crashed");
                    }
                }
            });
        }
        Self { jobs }
    }

    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jar::Cookie;
    use crate::net::Response as Whole;
    use std::sync::Mutex;

    struct Fake(Mutex<Vec<Request>>);
    impl Client for Fake {
        fn open(&self, req: &Request, _: u64) -> Result<StreamResponse, String> {
            self.0.lock().unwrap().push(req.clone());
            let redirect = req.url.ends_with("/redirect");
            Ok(StreamResponse {
                status: if redirect { 302 } else { 206 },
                headers: if redirect {
                    vec![("Location".into(), "https://other.example/file".into())]
                } else {
                    vec![]
                },
                body: Box::new(io::Cursor::new(b"pieces".to_vec())),
            })
        }
    }
    impl Net for Fake {
        fn send(&self, _: &Request) -> Result<Whole, String> {
            unreachable!()
        }
    }

    #[test]
    fn routing_and_redirects_apply_the_same_jar_rule() {
        let web = Arc::new(Fake(Mutex::default()));
        let native = Arc::new(Fake(Mutex::default()));
        let jar = Arc::new(Jar::new(None));
        jar.replace_for_site(
            "https://site.example/",
            "WebView",
            vec![Cookie {
                domain: "site.example".into(),
                path: "/".into(),
                name: "pass".into(),
                value: "earned".into(),
                secure: true,
                expires_ms: 0,
            }],
        );
        for prefer_native in [false, true] {
            let route = Arc::new(RoutedNet {
                web: web.clone(),
                native: Some(native.clone()),
                jar: jar.clone(),
                prefer_native,
            });
            let net = Downloads { route, web: web.clone(), native: Some(native.clone()) };
            let req = Request {
                method: "GET".into(),
                url: "https://site.example/redirect".into(),
                headers: vec![("Range".into(), "bytes=3-".into()), ("Authorization".into(), "private".into())],
                ..Default::default()
            };
            let mut response = net.open(&req, 6).unwrap();
            let mut body = Vec::new();
            response.body.read_to_end(&mut body).unwrap();
            assert_eq!(body, b"pieces");
        }
        assert!(web.0.lock().unwrap().iter().any(|r| r.url == "https://other.example/file" && !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization"))));
    }

    #[test]
    fn resolve_url_normalizes_dot_segments() {
        assert_eq!(resolve_url("https://a.example/x/y/z.m3u8", "../seg.ts?k=1"), "https://a.example/x/seg.ts?k=1");
        assert_eq!(resolve_url("https://a.example/x/y/z.m3u8", "/abs/seg.ts"), "https://a.example/abs/seg.ts");
        assert_eq!(resolve_url("https://a.example/x/y/z.m3u8", "//cdn.example/s.ts"), "https://cdn.example/s.ts");
        assert_eq!(resolve_url("https://a.example/x/y/z.m3u8", "seg.ts"), "https://a.example/x/y/seg.ts");
    }

    #[test]
    fn downloads_uses_net_client_within_limit_and_absorbs_set_cookie() {
        struct CountingNet(Mutex<Vec<Request>>);
        impl Net for CountingNet {
            fn send(&self, req: &Request) -> Result<Whole, String> {
                self.0.lock().unwrap().push(req.clone());
                Ok(Whole {
                    status: 200,
                    headers: vec![("Set-Cookie".into(), "cdn_tok=xyz; Path=/".into())],
                    body: b"ok".to_vec(),
                    ..Default::default()
                })
            }
        }
        let web = Arc::new(Fake(Mutex::default()));
        let native_net = Arc::new(CountingNet(Mutex::default()));
        let jar = Arc::new(Jar::new(None));
        let route = Arc::new(RoutedNet {
            web: web.clone(),
            native: Some(native_net.clone()),
            jar: jar.clone(),
            prefer_native: true,
        });
        let dl = Downloads {
            route,
            web: web.clone(),
            native: Some(Arc::new(NetClient { net: native_net.clone(), max_bytes: 1024 })),
        };
        let req = Request { method: "GET".into(), url: "https://cdn.example/page.jpg".into(), ..Default::default() };
        let r1 = dl.open(&req, 512).unwrap();
        assert_eq!(r1.status, 200);
        // Oversized single-file download falls back to streaming web client instead of buffering.
        let r2 = dl.open(&req, 4096).unwrap();
        assert_eq!(r2.status, 206);
        assert_eq!(native_net.0.lock().unwrap().len(), 1);
        let web_reqs = web.0.lock().unwrap();
        assert_eq!(web_reqs.len(), 1);
        // Second hop received the runtime Set-Cookie absorbed from the first native hop!
        let cookie = web_reqs[0].headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("cookie")).map(|(_, v)| v.as_str());
        assert_eq!(cookie, Some("cdn_tok=xyz"));
    }
}
