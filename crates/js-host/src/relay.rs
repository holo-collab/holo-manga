//! A small loopback HTTP relay for video streams (shared by desktop and iOS).
//!
//! FFmpeg's built-in HTTP/TLS client only speaks HTTP/1.1 with a non-browser TLS fingerprint, and
//! Cloudflare / strict video CDNs (AnimePahe's owocdn.top, MissAV's surrit.com, etc.) reject that
//! with "403 Forbidden" even when all headers are set. The app's own network layer uses the OS
//! HTTP/2 + TLS stack (NSURLSession on iOS/macOS, WinHTTP on Windows, curl on Linux) with the
//! shared cookie jar and Secure DNS. Pointing the player at this loopback relay routes playlists,
//! keys, and segments through that native stack with the extension's exact headers.

use holo_ext_js::net::{Net, Request};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Maximum upstream range request size. Fast CDNs ramp up to this; slow/throttled MP4 CDNs
/// stay near `FIRST_CHUNK`..`MIN_CHUNK` so FFmpeg's 15s read timeout never fires waiting for 8 MiB.
const CHUNK: u64 = 8 << 20;
const FIRST_CHUNK: u64 = 1 << 20;
const MIN_CHUNK: u64 = 128 << 10;
const TARGET_CHUNK_MS: u64 = 2_500;
const MAX_SESSIONS: usize = 32;
const MAX_REDIRECTS: usize = 6;
const MAX_PLAYLIST: usize = 4 << 20;
#[cfg(target_os = "ios")]
const DEFAULT_AGENT: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
#[cfg(target_os = "macos")]
const DEFAULT_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";
#[cfg(target_os = "windows")]
const DEFAULT_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";
#[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "windows")))]
const DEFAULT_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

#[derive(Default)]
struct Sessions {
    order: Vec<String>,
    headers: HashMap<String, Vec<(String, String)>>,
}

struct Inner {
    net: Arc<dyn Net>,
    cloud_cache: Option<Arc<holo_sync_client::CloudCacheService>>,
    chunk: u64,
    port: u16,
    alive: AtomicBool,
    stop: AtomicBool,
    sessions: Mutex<Sessions>,
}

fn is_fatal_accept_error(e: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        matches!(
            e.raw_os_error(),
            Some(libc::EBADF | libc::EINVAL | libc::ENOTSOCK | libc::EOPNOTSUPP | libc::ESHUTDOWN)
        )
    }
    #[cfg(windows)]
    {
        matches!(e.raw_os_error(), Some(10009 | 10022 | 10038 | 10045 | 10058))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = e;
        false
    }
}

pub struct Relay {
    inner: Arc<Inner>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Relay {
    pub fn start(net: Arc<dyn Net>) -> std::io::Result<Relay> {
        Relay::start_with_chunk(net, CHUNK, None)
    }

    pub fn start_with_cache(
        net: Arc<dyn Net>,
        cloud_cache: Option<Arc<holo_sync_client::CloudCacheService>>,
    ) -> std::io::Result<Relay> {
        Relay::start_with_chunk(net, CHUNK, cloud_cache)
    }

    fn start_with_chunk(
        net: Arc<dyn Net>,
        chunk: u64,
        cloud_cache: Option<Arc<holo_sync_client::CloudCacheService>>,
    ) -> std::io::Result<Relay> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let inner = Arc::new(Inner {
            net,
            cloud_cache,
            chunk,
            port,
            alive: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            sessions: Mutex::new(Sessions::default()),
        });
        let accept = inner.clone();
        std::thread::Builder::new().name("video-relay".into()).spawn(move || {
            holo_ext_js::stream::set_thread_qos(false);
            let mut consec_err = 0u32;
            loop {
                if accept.stop.load(Ordering::Acquire) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        consec_err = 0;
                        if accept.stop.load(Ordering::Acquire) {
                            break;
                        }
                        let inner = accept.clone();
                        let _ = std::thread::Builder::new().name("video-relay-conn".into()).spawn(move || {
                            holo_ext_js::stream::set_thread_qos(false);
                            let _ = serve(&inner, stream);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        consec_err += 1;
                        if accept.stop.load(Ordering::Acquire) || is_fatal_accept_error(&e) || consec_err >= 5 {
                            log::warn!("video-relay accept failed ({e}); stopping listener on port {}", accept.port);
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
            }
            accept.alive.store(false, Ordering::Release);
        })?;
        Ok(Relay { inner })
    }

    /// Signals the accept loop to stop and unblocks `accept()` so the thread exits immediately.
    pub fn shutdown(&self) {
        self.inner.stop.store(true, Ordering::Release);
        if self.inner.alive.load(Ordering::Acquire) {
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], self.inner.port));
            let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(80));
        }
    }

    /// Probes whether the loopback listener is still accepting connections (iOS can silently
    /// reclaim listening sockets while suspended in the background).
    pub fn is_alive(&self) -> bool {
        if !self.inner.alive.load(Ordering::Acquire) || self.inner.stop.load(Ordering::Acquire) {
            return false;
        }
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], self.inner.port));
        if TcpStream::connect_timeout(&addr, Duration::from_millis(80)).is_ok() {
            true
        } else {
            self.shutdown();
            false
        }
    }

    /// The address to give the player in place of `url`; the relay asks the server with `headers`.
    pub fn wrap(&self, url: &str, headers: &[(String, String)]) -> String {
        let id = token();
        let mut s = self.inner.sessions.lock().unwrap();
        s.order.push(id.clone());
        s.headers.insert(id.clone(), headers.to_vec());
        while s.order.len() > MAX_SESSIONS {
            let old = s.order.remove(0);
            s.headers.remove(&old);
        }
        local_url(self.inner.port, &id, url)
    }
}

/// Only web addresses go through: files, torrent streams and the relay's own addresses stay as they are.
pub fn is_relayable(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    (u.starts_with("http://") || u.starts_with("https://")) && !u.starts_with("http://127.0.0.1") && !u.starts_with("http://localhost")
}

fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, Ordering::Relaxed));
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    format!("{:016x}", h.finish())
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<String> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect();
    String::from_utf8(bytes?).ok()
}

/// The last part of the address's path ("seg1.ts"), kept at the end of the local address so the player
/// still sees the file type it would have seen.
fn tail(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let name = path.rsplit('/').next().unwrap_or("");
    if name.is_empty() || name.contains("//") { "stream" } else { name }
}

fn local_url(port: u16, id: &str, url: &str) -> String {
    format!("http://127.0.0.1:{port}/{id}/{}/{}", hex(url), tail(url))
}

fn local_base_url(port: u16, id: &str, base_dir: &str) -> String {
    let dir = if base_dir.ends_with('/') { base_dir.to_string() } else { format!("{base_dir}/") };
    format!("http://127.0.0.1:{port}/b/{id}/{}/", hex(&dir))
}

/// `base` followed by `reference`, as a browser would read a link in a page at `base`.
fn resolve(base: &str, reference: &str) -> String {
    let r = reference.trim();
    if r.starts_with("http://") || r.starts_with("https://") {
        return r.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    if let Some(r) = r.strip_prefix("//") {
        return format!("{scheme}://{r}");
    }
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let path = path.split(['?', '#']).next().unwrap_or("/");
    let joined = if r.starts_with('/') {
        r.to_string()
    } else if r.starts_with('?') {
        format!("{path}{r}")
    } else {
        let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
        format!("{dir}{r}")
    };
    let (joined_path, query) = match joined.find(['?', '#']) {
        Some(i) => (&joined[..i], &joined[i..]),
        None => (joined.as_str(), ""),
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in joined_path.split('/') {
        match seg {
            "." => {}
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            s => parts.push(s),
        }
    }
    let mut out = parts.join("/");
    if !out.starts_with('/') {
        out.insert(0, '/');
    }
    format!("{scheme}://{host}{out}{query}")
}

/// A playlist with every address in it pointing back through the relay.
fn rewrite_playlist(text: &str, base: &str, to_local: &dyn Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len() + 256);
    for line in text.trim_start_matches('\u{feff}').lines() {
        if line.starts_with('#') {
            let mut rest = line;
            while let Some(i) = rest.find("URI=\"") {
                let (head, tail) = rest.split_at(i + 5);
                out.push_str(head);
                match tail.find('"') {
                    Some(end) => {
                        out.push_str(&to_local(&resolve(base, &tail[..end])));
                        rest = &tail[end..];
                    }
                    None => {
                        rest = tail;
                        break;
                    }
                }
            }
            out.push_str(rest);
        } else if line.trim().is_empty() {
            out.push_str(line);
        } else {
            out.push_str(&to_local(&resolve(base, line)));
        }
        out.push('\n');
    }
    out
}

fn fnv1a_hex(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn is_playlist(body: &[u8]) -> bool {
    let b = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    b.starts_with(b"#EXTM3U")
}

fn is_dash_mpd(body: &[u8]) -> bool {
    let b = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    let head_len = b.len().min(1024);
    let head = String::from_utf8_lossy(&b[..head_len]);
    let trimmed = head.trim_start();
    trimmed.starts_with("<MPD") || (trimmed.starts_with("<?xml") && trimmed.contains("<MPD"))
}

fn xml_unescape_url(s: &str) -> String {
    s.replace("&amp;", "&")
}

fn rewrite_abs_dash_url(raw_xml_url: &str, manifest_base: &str, to_base: &dyn Fn(&str) -> String, to_local: &dyn Fn(&str) -> String) -> Option<String> {
    let trimmed = raw_xml_url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://") || trimmed.starts_with("//")) {
        return None;
    }
    let resolved = resolve(manifest_base, &xml_unescape_url(trimmed));
    // If the URL contains DASH template placeholders ($Number$, $Time$, etc.), split at the last `/`
    // before any `$` or `?` so FFmpeg's DASH demuxer still expands templates cleanly against `/b/...`.
    if resolved.contains('$') {
        let stop = resolved.find(['$', '?']).unwrap_or(resolved.len());
        let split = resolved[..stop].rfind('/').map_or(stop, |i| i + 1);
        let prefix = &resolved[..split];
        let suffix = &resolved[split..];
        let escaped_suffix = suffix.replace('&', "&amp;");
        return Some(format!("{}{}", to_base(prefix), escaped_suffix));
    }
    if resolved.ends_with('/') {
        Some(to_base(&resolved))
    } else {
        Some(to_local(&resolved))
    }
}

/// Rewrites an MPEG-DASH `.mpd` manifest so every segment request flows back through the relay
/// with the session's headers and HTTP/2 transport (supporting relative templates, nested `<BaseURL>`,
/// and absolute segment/base URLs).
fn rewrite_mpd(text: &str, manifest_url: &str, to_base: &dyn Fn(&str) -> String, to_local: &dyn Fn(&str) -> String) -> String {
    let manifest_base = resolve(manifest_url, "./");
    let src = text.trim_start_matches('\u{feff}');

    // 1. Rewrite any absolute `<BaseURL>...</BaseURL>` elements (relative ones resolve via root BaseURL).
    let mut pass1 = String::with_capacity(src.len() + 256);
    let mut rest = src;
    while let Some(open) = rest.find("<BaseURL") {
        pass1.push_str(&rest[..open]);
        let after_open = &rest[open..];
        let Some(gt) = after_open.find('>') else {
            pass1.push_str(after_open);
            rest = "";
            break;
        };
        let tag_head = &after_open[..=gt];
        let after_gt = &after_open[gt + 1..];
        let Some(close) = after_gt.find("</BaseURL>") else {
            pass1.push_str(after_open);
            rest = "";
            break;
        };
        let inner_val = &after_gt[..close];
        pass1.push_str(tag_head);
        if let Some(rewritten) = rewrite_abs_dash_url(inner_val, &manifest_base, to_base, to_local) {
            pass1.push_str(&rewritten);
        } else {
            pass1.push_str(inner_val);
        }
        pass1.push_str("</BaseURL>");
        rest = &after_gt[close + "</BaseURL>".len()..];
    }
    pass1.push_str(rest);

    // 2. Rewrite any absolute `initialization="..."`, `media="..."`, `sourceURL="..."` attributes.
    let mut pass2 = pass1;
    for attr in ["initialization=\"", "media=\"", "sourceURL=\""] {
        let mut next = String::with_capacity(pass2.len() + 128);
        let mut cur = pass2.as_str();
        while let Some(i) = cur.find(attr) {
            let (head, tail) = cur.split_at(i + attr.len());
            next.push_str(head);
            match tail.find('"') {
                Some(end) => {
                    let val = &tail[..end];
                    if let Some(rewritten) = rewrite_abs_dash_url(val, &manifest_base, to_base, to_local) {
                        next.push_str(&rewritten);
                    } else {
                        next.push_str(val);
                    }
                    cur = &tail[end..];
                }
                None => {
                    cur = tail;
                    break;
                }
            }
        }
        next.push_str(cur);
        pass2 = next;
    }

    // 3. Inject a root `<BaseURL>` pointing to the manifest's directory via `/b/...` if `<MPD>`
    // does not already have a top-level absolute `<BaseURL>` before the first `<Period`.
    if let Some(mpd_pos) = pass2.find("<MPD")
        && let Some(gt_rel) = pass2[mpd_pos..].find('>')
    {
        let insert_at = mpd_pos + gt_rel + 1;
        let before_period = pass2[insert_at..]
            .find("<Period")
            .map_or(&pass2[insert_at..], |p| &pass2[insert_at..insert_at + p]);
        let has_top_local_base = before_period.contains("<BaseURL") && before_period.contains("http://127.0.0.1:");
        if !has_top_local_base {
            let root_base = format!("<BaseURL>{}</BaseURL>", to_base(&manifest_base));
            pass2.insert_str(insert_at, &root_base);
        }
    }
    pass2
}

/// What the player asked for with `Range: bytes=a-b`: where to start and, when it said, the last byte.
fn parse_range(v: &str) -> Option<(u64, Option<u64>)> {
    let spec = v.trim().strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    if a.is_empty() || spec.contains(',') {
        return None; // "the last N bytes": not asked for by players; answered as the whole thing
    }
    Some((a.trim().parse().ok()?, if b.trim().is_empty() { None } else { Some(b.trim().parse().ok()?) }))
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    url: String,
}

fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    if host.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host}"))
}

fn build_request_headers(session: &[(String, String)], range: Option<(u64, Option<u64>)>) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = session
        .iter()
        .filter(|(k, _)| !["host", "accept-encoding", "connection", "content-length", "range"].iter().any(|n| k.eq_ignore_ascii_case(n)))
        .map(|(k, v)| {
            if k.eq_ignore_ascii_case("origin") {
                (k.clone(), v.trim().trim_end_matches('/').to_string())
            } else {
                (k.clone(), v.clone())
            }
        })
        .collect();
    // The system's own name for itself is what some servers turn away; a browser's name is not.
    if header(&headers, "user-agent").is_none() {
        headers.push(("User-Agent".into(), DEFAULT_AGENT.into()));
    }
    if header(&headers, "accept").is_none() {
        headers.push(("Accept".into(), "*/*".into()));
    }
    if header(&headers, "accept-language").is_none() {
        headers.push(("Accept-Language".into(), "en-US,en;q=0.9".into()));
    }
    if let Some((a, b)) = range {
        headers.push(("Range".into(), format!("bytes={a}-{}", b.map(|b| b.to_string()).unwrap_or_default())));
    }
    headers
}

/// One request to the real server, following redirects, with the session's headers and generic
/// 403 `Origin`/`Referer` recovery for strict video CDNs (persisted onto the session on success
/// so subsequent HLS segments / chunks never pay double 403 round-trips).
fn fetch(
    inner: &Inner,
    session_id: &str,
    method: &str,
    url: &str,
    session: &mut Vec<(String, String)>,
    range: Option<(u64, Option<u64>)>,
) -> Result<Answer, String> {
    let mut url = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let headers = build_request_headers(session, range);
        let mut r = inner.net.send(&Request { method: method.into(), url: url.clone(), headers: headers.clone(), body: Vec::new() })?;
        if r.status == 403 && holo_ext_js::challenge::detect(&url, &r).is_none() {
            let has_ref = header(&headers, "referer").map(|s| s.to_string());
            let has_ori = header(&headers, "origin").is_some();
            enum Patch {
                AddOrigin(String),
                AddSameOrigin(String),
                DropOrigin,
            }
            let patch = match (has_ref, has_ori) {
                // Extension gave Referer without Origin (many CDNs require matching Origin).
                (Some(ref_url), false) => origin_of(&ref_url).map(Patch::AddOrigin),
                // Extension gave neither Referer nor Origin (try same-origin).
                (None, false) => origin_of(&url).map(Patch::AddSameOrigin),
                // Both were sent and refused: some CDNs reject Origin on GET video streams.
                (Some(_), true) => Some(Patch::DropOrigin),
                _ => None,
            };
            if let Some(patch) = patch {
                let mut rh = headers.clone();
                match &patch {
                    Patch::AddOrigin(ori) => rh.push(("Origin".into(), ori.clone())),
                    Patch::AddSameOrigin(ori) => {
                        rh.push(("Referer".into(), format!("{ori}/")));
                        rh.push(("Origin".into(), ori.clone()));
                    }
                    Patch::DropOrigin => rh.retain(|(k, _)| !k.eq_ignore_ascii_case("origin")),
                }
                if let Ok(r2) = inner.net.send(&Request { method: method.into(), url: url.clone(), headers: rh, body: Vec::new() })
                    && r2.status != 403
                {
                    let apply = |h: &mut Vec<(String, String)>| match &patch {
                        Patch::AddOrigin(ori) => {
                            if header(h, "origin").is_none() {
                                h.push(("Origin".into(), ori.clone()));
                            }
                        }
                        Patch::AddSameOrigin(ori) => {
                            if header(h, "referer").is_none() {
                                h.push(("Referer".into(), format!("{ori}/")));
                            }
                            if header(h, "origin").is_none() {
                                h.push(("Origin".into(), ori.clone()));
                            }
                        }
                        Patch::DropOrigin => h.retain(|(k, _)| !k.eq_ignore_ascii_case("origin")),
                    };
                    apply(session);
                    if let Some(stored) = inner.sessions.lock().unwrap().headers.get_mut(session_id) {
                        apply(stored);
                    }
                    r = r2;
                }
            }
        }
        if matches!(r.status, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = header(&r.headers, "location")
        {
            url = resolve(&url, loc);
            continue;
        }
        return Ok(Answer { status: r.status, headers: r.headers, body: r.body, url });
    }
    Err("too many redirects".into())
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        502 => "Bad Gateway",
        _ => "Answer",
    }
}

fn respond(s: &mut TcpStream, status: u16, headers: &[(String, String)], body: &[u8], send_body: bool) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status} {}\r\nConnection: close\r\n", reason(status));
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    if send_body {
        s.write_all(body)?;
    }
    s.flush()
}

fn serve(inner: &Inner, mut s: TcpStream) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut r = BufReader::new(s.try_clone()?);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (mut host, mut range) = (String::new(), None);
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("host") {
                host = v.trim().to_string();
            } else if k.eq_ignore_ascii_case("range") {
                range = parse_range(v);
            }
        }
    }
    let text = |s: &mut TcpStream, status: u16, msg: &str| respond(s, status, &[("Content-Type".into(), "text/plain".into())], msg.as_bytes(), true);
    // A web page can't use this to reach the relay under another name.
    if host != format!("127.0.0.1:{}", inner.port) && host != format!("localhost:{}", inner.port) {
        return text(&mut s, 400, "wrong host");
    }
    if method != "GET" && method != "HEAD" {
        return text(&mut s, 400, "GET only");
    }
    let raw_path = target.trim_start_matches('/');
    let (raw_id, url) = if let Some(after_b) = raw_path.strip_prefix("b/") {
        let mut parts = after_b.splitn(3, '/');
        let id = parts.next().unwrap_or("");
        let enc_base = parts.next().unwrap_or("");
        let rel = parts.next().unwrap_or("");
        let Some(base) = unhex(enc_base) else {
            return text(&mut s, 404, "unknown video");
        };
        let resolved = if rel.is_empty() { base } else { resolve(&base, rel) };
        (id, resolved)
    } else {
        let mut seg = raw_path.split('/');
        let (id, enc) = (seg.next().unwrap_or(""), seg.next().unwrap_or(""));
        let Some(u) = unhex(enc) else {
            return text(&mut s, 404, "unknown video");
        };
        (id, u)
    };
    let (id, hls_ep) = match raw_id.split_once('~') {
        Some((sid, ep)) if !ep.is_empty() => (sid, Some(ep)),
        _ => (raw_id, None),
    };
    let session = inner.sessions.lock().unwrap().headers.get(id).cloned();
    let Some(mut session) = session else {
        return text(&mut s, 404, "unknown video");
    };
    let send_body = method == "GET";
    let to_local = |u: &str| local_url(inner.port, id, u);
    let to_base = |u: &str| local_base_url(inner.port, id, u);

    // Optional zero-upload E2EE HLS video segment cache (holo-server Local Disk / opt-in R2/S3).
    if send_body
        && range.is_none()
        && let Some(ep_hash) = hls_ep
        && let Some(ref cc) = inner.cloud_cache
        && cc.is_hls_active()
        && let Some(bytes) = cc.fetch_hls_segment_or_tee(0, ep_hash, &url, &url, &session)
    {
        let h = vec![
            ("Content-Type".to_string(), "application/octet-stream".to_string()),
            ("Content-Length".to_string(), bytes.len().to_string()),
            ("X-Holo-Cache".to_string(), "HIT".to_string()),
        ];
        return respond(&mut s, 200, &h, &bytes, true);
    }

    if method == "HEAD" {
        let ans = match fetch(inner, id, "HEAD", &url, &mut session, range) {
            Ok(a) if a.status == 405 => match fetch(inner, id, "GET", &url, &mut session, Some((0, Some(0)))) {
                Ok(b) => b,
                Err(e) => return text(&mut s, 502, &e),
            },
            Ok(a) => a,
            Err(e) => return text(&mut s, 502, &e),
        };
        let ctype = header(&ans.headers, "content-type").unwrap_or("application/octet-stream").to_string();
        let mut h = vec![("Content-Type".to_string(), ctype), ("Accept-Ranges".to_string(), "bytes".to_string())];
        if let Some(cl) = header(&ans.headers, "content-length") {
            h.push(("Content-Length".into(), cl.to_string()));
        } else if let Some(total) = header(&ans.headers, "content-range")
            .and_then(|v| v.rsplit('/').next())
            .filter(|t| t.trim().chars().all(|c| c.is_ascii_digit()))
        {
            h.push(("Content-Length".into(), total.trim().to_string()));
        }
        return respond(&mut s, if ans.status == 206 && range.is_none() { 200 } else { ans.status }, &h, &[], false);
    }

    let (start, wanted_end) = range.unwrap_or((0, None));
    let first_cap = inner.chunk.min(FIRST_CHUNK).max(1);
    let min_cap = inner.chunk.min(MIN_CHUNK).max(1);
    let first_end = wanted_end.map_or(start + first_cap - 1, |e| e.min(start + first_cap - 1));
    let path_low = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    let looks_manifest = path_low.ends_with(".m3u8") || path_low.ends_with(".m3u") || path_low.ends_with(".mpd");
    let initial_range = if range.is_none() && looks_manifest { None } else { Some((start, Some(first_end))) };
    let t0 = Instant::now();
    let mut first = match fetch(inner, id, "GET", &url, &mut session, initial_range) {
        Ok(a) if a.status == 416 && range.is_none() && initial_range.is_some() => match fetch(inner, id, "GET", &url, &mut session, None) {
            Ok(b) => b,
            Err(e) => return text(&mut s, 502, &e),
        },
        Ok(a) => a,
        Err(e) => return text(&mut s, 502, &e),
    };
    let first_ms = t0.elapsed().as_millis().max(1) as u64;
    let ctype = header(&first.headers, "content-type").unwrap_or("application/octet-stream").to_string();

    if !(200..300).contains(&first.status) {
        let h = vec![("Content-Type".to_string(), ctype)];
        return respond(&mut s, first.status, &h, &first.body, send_body);
    }

    // Playlists (HLS `#EXTM3U` and MPEG-DASH `.mpd`) are small and whole: if a large manifest exceeded
    // `first_cap`, pull the remainder up to `MAX_PLAYLIST` before rewriting and answering in one piece.
    let is_hls = start == 0 && is_playlist(&first.body);
    let is_mpd = !is_hls && start == 0 && is_dash_mpd(&first.body);
    if (is_hls || is_mpd) && first.body.len() <= MAX_PLAYLIST {
        if first.status == 206 && (first.body.len() as u64) >= first_cap {
            let total_manifest = header(&first.headers, "content-range")
                .and_then(|v| v.rsplit('/').next())
                .and_then(|t| t.trim().parse::<u64>().ok());
            while (first.body.len() as u64) < total_manifest.unwrap_or(MAX_PLAYLIST as u64).min(MAX_PLAYLIST as u64) {
                let pos = first.body.len() as u64;
                let end = (pos + first_cap - 1).min(MAX_PLAYLIST as u64 - 1);
                match fetch(inner, id, "GET", &first.url, &mut session, Some((pos, Some(end)))) {
                    Ok(a) if a.status == 206 && !a.body.is_empty() => {
                        let got = a.body.len() as u64;
                        first.body.extend_from_slice(&a.body);
                        if got < end + 1 - pos {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        }
        let (text_body, mime) = if is_hls {
            let body_s = String::from_utf8_lossy(&first.body);
            let is_media = body_s.contains("#EXTINF");
            if is_media {
                let ep_tag = fnv1a_hex(&first.url);
                let seg_id = format!("{id}~{ep_tag}");
                let to_seg = |u: &str| {
                    let clean = u.split(['?', '#']).next().unwrap_or(u).to_ascii_lowercase();
                    if clean.ends_with(".m3u8") || clean.ends_with(".m3u") {
                        local_url(inner.port, id, u)
                    } else {
                        local_url(inner.port, &seg_id, u)
                    }
                };
                (rewrite_playlist(&body_s, &first.url, &to_seg), "application/vnd.apple.mpegurl")
            } else {
                (rewrite_playlist(&body_s, &first.url, &to_local), "application/vnd.apple.mpegurl")
            }
        } else {
            (rewrite_mpd(&String::from_utf8_lossy(&first.body), &first.url, &to_base, &to_local), "application/dash+xml")
        };
        let h = vec![
            ("Content-Type".to_string(), mime.to_string()),
            ("Content-Length".to_string(), text_body.len().to_string()),
        ];
        return respond(&mut s, 200, &h, text_body.as_bytes(), send_body);
    }

    // A server that ignores ranges sent everything: answer from it.
    if first.status == 200 {
        let all = first.body;
        let total = all.len() as u64;
        let (from, to) = (start.min(total), wanted_end.map_or(total, |e| (e + 1).min(total)));
        let slice = &all[from as usize..to.max(from) as usize];
        let mut h = vec![("Content-Type".to_string(), ctype), ("Accept-Ranges".to_string(), "bytes".to_string()), ("Content-Length".to_string(), slice.len().to_string())];
        let status = if range.is_some() {
            h.push(("Content-Range".into(), format!("bytes {from}-{}/{total}", to.max(from + 1) - 1)));
            206
        } else {
            200
        };
        return respond(&mut s, status, &h, slice, send_body);
    }

    // Partial answers: the whole length from the first one, then the rest fetched piece by piece.
    let total = header(&first.headers, "content-range").and_then(|v| v.rsplit('/').next()).and_then(|t| t.trim().parse::<u64>().ok());
    let last = match (wanted_end, total) {
        (Some(e), Some(t)) => Some(e.min(t - 1)),
        (Some(e), None) => Some(e),
        (None, Some(t)) => Some(t - 1),
        (None, None) => None,
    };
    let mut h = vec![("Content-Type".to_string(), ctype), ("Accept-Ranges".to_string(), "bytes".to_string())];
    if let Some(last) = last {
        h.push(("Content-Length".into(), (last + 1 - start).to_string()));
    }
    let status = if range.is_some() {
        if let (Some(last), Some(t)) = (last, total) {
            h.push(("Content-Range".into(), format!("bytes {start}-{last}/{t}")));
        } else if let Some(last) = last {
            h.push(("Content-Range".into(), format!("bytes {start}-{last}/*")));
        }
        206
    } else {
        200
    };
    let mut head = format!("HTTP/1.1 {status} {}\r\nConnection: close\r\n", reason(status));
    for (k, v) in &h {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    if !send_body {
        return Ok(());
    }
    let (mut pos, mut piece, mut asked) = (start, first.body, first_end + 1 - start);
    let mut cur_chunk = if first_ms < 1500 {
        (first_cap * 2).min(inner.chunk)
    } else {
        ((piece.len() as u64).saturating_mul(TARGET_CHUNK_MS) / first_ms).clamp(min_cap, inner.chunk)
    };
    loop {
        // Cut to the end the player asked for.
        let keep = last.map_or(piece.len() as u64, |l| (l + 1 - pos).min(piece.len() as u64));
        if s.write_all(&piece[..keep as usize]).is_err() {
            return Ok(()); // the player went away
        }
        pos += keep;
        let short = (piece.len() as u64) < asked;
        if short || last.is_none_or(|l| pos > l) || keep == 0 {
            return s.flush();
        }
        let end = last.map_or(pos + cur_chunk - 1, |l| l.min(pos + cur_chunk - 1));
        asked = end + 1 - pos;
        let ct0 = Instant::now();
        match fetch(inner, id, "GET", &first.url, &mut session, Some((pos, Some(end)))) {
            Ok(a) if a.status == 206 && !a.body.is_empty() => {
                let got = a.body.len() as u64;
                let dt_ms = ct0.elapsed().as_millis().max(1) as u64;
                cur_chunk = if dt_ms < 1500 {
                    (cur_chunk * 2).min(inner.chunk)
                } else {
                    (got.saturating_mul(TARGET_CHUNK_MS) / dt_ms).clamp(min_cap, inner.chunk)
                };
                piece = a.body;
            }
            _ => return s.flush(), // the connection ends short; the player will ask again from where it got to
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use holo_ext_js::net::Response;

    enum Route {
        /// A server that answers ranges.
        Bytes(Vec<u8>, &'static str),
        /// A server that ignores ranges and always sends everything.
        Whole(Vec<u8>),
        Redirect(&'static str),
        Refuse,
    }

    #[derive(Default)]
    struct Fake {
        routes: Mutex<HashMap<String, Route>>,
        seen: Mutex<Vec<Request>>,
    }

    impl Fake {
        fn route(&self, url: &str, r: Route) {
            self.routes.lock().unwrap().insert(url.to_string(), r);
        }
        fn requests(&self) -> Vec<Request> {
            self.seen.lock().unwrap().clone()
        }
    }

    impl Net for Fake {
        fn send(&self, req: &Request) -> Result<Response, String> {
            self.seen.lock().unwrap().push(req.clone());
            let routes = self.routes.lock().unwrap();
            let h = |k: &str, v: String| (k.to_string(), v);
            Ok(match routes.get(&req.url) {
                Some(Route::Bytes(data, ctype)) => {
                    let total = data.len() as u64;
                    match header(&req.headers, "range").and_then(parse_range) {
                        Some((a, b)) => {
                            let e = b.map_or(total - 1, |b| b.min(total - 1));
                            Response {
                                status: 206,
                                headers: vec![h("Content-Type", ctype.to_string()), h("Content-Range", format!("bytes {a}-{e}/{total}"))],
                                body: data[a as usize..=e as usize].to_vec(),
                                ..Default::default()
                            }
                        }
                        None => Response { status: 200, headers: vec![h("Content-Type", ctype.to_string())], body: data.clone(), ..Default::default() },
                    }
                }
                Some(Route::Whole(data)) => Response { status: 200, body: data.clone(), ..Default::default() },
                Some(Route::Redirect(to)) => Response { status: 302, headers: vec![h("Location", to.to_string())], ..Default::default() },
                Some(Route::Refuse) | None => Response { status: 403, body: b"nope".to_vec(), ..Default::default() },
            })
        }
    }

    fn relay(chunk: u64) -> (Relay, Arc<Fake>) {
        let fake = Arc::new(Fake::default());
        (Relay::start_with_chunk(fake.clone(), chunk, None).unwrap(), fake)
    }

    fn session() -> Vec<(String, String)> {
        vec![("Referer".into(), "https://kwik.cx/e/abc".into()), ("User-Agent".into(), "Test/1".into())]
    }

    /// What the player does: asks the relay's address over plain HTTP/1.1 and reads to the end.
    fn get(local: &str, extra: &str) -> (u16, Vec<(String, String)>, Vec<u8>) {
        let rest = local.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut c = TcpStream::connect(host).unwrap();
        c.write_all(format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n").as_bytes()).unwrap();
        let mut raw = Vec::new();
        c.read_to_end(&mut raw).unwrap();
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&raw[..split]).to_string();
        let mut lines = head.lines();
        let status = lines.next().unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
        let headers = lines.filter_map(|l| l.split_once(": ").map(|(k, v)| (k.to_string(), v.to_string()))).collect();
        (status, headers, raw[split + 4..].to_vec())
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn the_player_gets_the_video_and_the_server_gets_the_headers_the_extension_gave() {
        let (r, fake) = relay(1024);
        fake.route("https://cdn.example/v/1/uwu.m3u8", Route::Refuse);
        fake.route("https://cdn.example/v/clip.mp4", Route::Bytes(data(500), "video/mp4"));
        let local = r.wrap("https://cdn.example/v/clip.mp4", &session());
        assert!(local.starts_with("http://127.0.0.1:") && local.ends_with("/clip.mp4"), "{local}");
        let (status, h, body) = get(&local, "");
        assert_eq!((status, body), (200, data(500)));
        assert_eq!(header(&h, "content-type"), Some("video/mp4"));
        let sent = &fake.requests()[0];
        assert_eq!(header(&sent.headers, "referer"), Some("https://kwik.cx/e/abc"));
        assert_eq!(header(&sent.headers, "user-agent"), Some("Test/1"));
    }

    #[test]
    fn a_browser_name_is_sent_when_the_extension_gave_none_and_the_extensions_own_is_kept() {
        let (r, fake) = relay(1000);
        fake.route("https://cdn.example/x.mp4", Route::Bytes(data(10), "video/mp4"));
        get(&r.wrap("https://cdn.example/x.mp4", &[("Referer".into(), "https://a/".into())]), "");
        get(&r.wrap("https://cdn.example/x.mp4", &session()), "");
        let sent = fake.requests();
        assert!(header(&sent[0].headers, "user-agent").is_some_and(|u| u.starts_with("Mozilla/5.0")));
        assert_eq!(header(&sent[1].headers, "user-agent"), Some("Test/1"));
    }

    #[test]
    fn a_long_video_is_fetched_piece_by_piece_and_comes_back_whole() {
        let (r, fake) = relay(1000);
        let video = data(3500);
        fake.route("https://cdn.example/big.mp4", Route::Bytes(video.clone(), "video/mp4"));
        let local = r.wrap("https://cdn.example/big.mp4", &session());
        let (status, h, body) = get(&local, "");
        assert_eq!(status, 200);
        assert_eq!(header(&h, "content-length"), Some("3500"));
        assert_eq!(body, video);
        assert_eq!(fake.requests().len(), 4, "3500 bytes in pieces of 1000");
    }

    #[test]
    fn a_player_that_seeks_gets_exactly_the_bytes_it_asked_for() {
        let (r, fake) = relay(1000);
        let video = data(3500);
        fake.route("https://cdn.example/big.mp4", Route::Bytes(video.clone(), "video/mp4"));
        let local = r.wrap("https://cdn.example/big.mp4", &session());
        let (status, h, body) = get(&local, "Range: bytes=2200-\r\n");
        assert_eq!((status, header(&h, "content-range")), (206, Some("bytes 2200-3499/3500")));
        assert_eq!(body, video[2200..]);
        let (status, h, body) = get(&local, "Range: bytes=100-1499\r\n");
        assert_eq!((status, header(&h, "content-range")), (206, Some("bytes 100-1499/3500")));
        assert_eq!(body, video[100..1500]);
    }

    #[test]
    fn a_server_that_ignores_ranges_still_answers_a_seek() {
        let (r, fake) = relay(1000);
        let video = data(300);
        fake.route("https://cdn.example/a.mp4", Route::Whole(video.clone()));
        let local = r.wrap("https://cdn.example/a.mp4", &session());
        let (status, h, body) = get(&local, "Range: bytes=50-99\r\n");
        assert_eq!((status, header(&h, "content-range")), (206, Some("bytes 50-99/300")));
        assert_eq!(body, video[50..100]);
        let (status, _, body) = get(&local, "");
        assert_eq!((status, body), (200, video));
    }

    #[test]
    fn a_playlist_comes_back_with_every_address_pointing_through_the_relay() {
        let (r, fake) = relay(1 << 20);
        let playlist = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://cdn.example/v/1/mon.key\",IV=0x01\n#EXTINF:2.0,\nseg-1.ts\n#EXTINF:2.0,\n/v/2/seg-2.ts?x=1\n#EXTINF:2.0,\nhttps://other.example/seg-3.ts\n#EXT-X-ENDLIST\n";
        fake.route("https://cdn.example/v/1/uwu.m3u8", Route::Bytes(playlist.as_bytes().to_vec(), "application/vnd.apple.mpegurl"));
        fake.route("https://cdn.example/v/1/seg-1.ts", Route::Bytes(data(40), "video/mp2t"));
        let local = r.wrap("https://cdn.example/v/1/uwu.m3u8", &session());
        let (status, h, body) = get(&local, "");
        assert_eq!(status, 200);
        assert_eq!(header(&h, "content-type"), Some("application/vnd.apple.mpegurl"));
        let text = String::from_utf8(body).unwrap();
        assert!(!text.contains("cdn.example/v/1/mon.key"), "{text}");
        assert!(text.contains("IV=0x01") && text.contains("#EXT-X-ENDLIST"), "{text}");
        let local_lines: Vec<&str> = text.lines().filter(|l| l.starts_with("http://127.0.0.1")).collect();
        assert_eq!(local_lines.len(), 3, "{text}");
        assert!(local_lines[0].ends_with("/seg-1.ts") && local_lines[1].ends_with("/seg-2.ts"), "{local_lines:?}");
        // A piece asked for through its rewritten address is fetched with the same headers.
        let (status, _, body) = get(local_lines[0], "");
        assert_eq!((status, body), (200, data(40)));
        let sent = fake.requests().into_iter().find(|q| q.url.ends_with("seg-1.ts")).unwrap();
        assert_eq!(header(&sent.headers, "referer"), Some("https://kwik.cx/e/abc"));
    }

    #[test]
    fn addresses_in_a_playlist_are_read_the_way_a_browser_reads_links() {
        let base = "https://cdn.example/stream/17/uwu.m3u8?t=1";
        assert_eq!(resolve(base, "seg.ts"), "https://cdn.example/stream/17/seg.ts");
        assert_eq!(resolve(base, "../x/seg.ts?a=b"), "https://cdn.example/stream/x/seg.ts?a=b");
        assert_eq!(resolve(base, "./seg.ts"), "https://cdn.example/stream/17/seg.ts");
        assert_eq!(resolve(base, "/root.ts"), "https://cdn.example/root.ts");
        assert_eq!(resolve(base, "//other.example/a.ts"), "https://other.example/a.ts");
        assert_eq!(resolve(base, "http://plain.example/a.ts"), "http://plain.example/a.ts");
        assert_eq!(resolve("https://cdn.example", "a.ts"), "https://cdn.example/a.ts");
    }

    #[test]
    fn a_redirect_is_followed_and_a_playlist_after_it_resolves_against_where_it_ended() {
        let (r, fake) = relay(1 << 20);
        fake.route("https://short.example/go", Route::Redirect("https://cdn.example/deep/p.m3u8"));
        fake.route("https://cdn.example/deep/p.m3u8", Route::Bytes(b"#EXTM3U\n#EXTINF:1,\nseg.ts\n".to_vec(), "application/x-mpegURL"));
        let local = r.wrap("https://short.example/go", &session());
        let (status, _, body) = get(&local, "");
        assert_eq!(status, 200);
        let line = String::from_utf8(body).unwrap().lines().last().unwrap().to_string();
        let enc = line.split('/').nth(4).unwrap();
        assert_eq!(unhex(enc).as_deref(), Some("https://cdn.example/deep/seg.ts"));
    }

    #[test]
    fn a_server_refusing_is_passed_on_as_it_is() {
        let (r, fake) = relay(1000);
        fake.route("https://cdn.example/x.mp4", Route::Refuse);
        let local = r.wrap("https://cdn.example/x.mp4", &session());
        let (status, _, body) = get(&local, "");
        assert_eq!((status, body), (403, b"nope".to_vec()));
    }

    #[test]
    fn the_relay_answers_nothing_for_a_video_it_was_not_given_or_under_another_name() {
        let (r, fake) = relay(1000);
        fake.route("https://cdn.example/x.mp4", Route::Bytes(data(10), "video/mp4"));
        let local = r.wrap("https://cdn.example/x.mp4", &session());
        let guess = local.replacen(local.split('/').nth(3).unwrap(), "0000000000000000", 1);
        assert_eq!(get(&guess, "").0, 404);
        let before = fake.requests().len();
        let rest = local.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut c = TcpStream::connect(host).unwrap();
        c.write_all(format!("GET /{path} HTTP/1.1\r\nHost: evil.example\r\n\r\n").as_bytes()).unwrap();
        let mut raw = String::new();
        c.read_to_string(&mut raw).unwrap();
        assert!(raw.starts_with("HTTP/1.1 400"), "{raw}");
        assert_eq!(fake.requests().len(), before, "the server was never asked");
    }

    /// Against the real server, with the real system network layer and a real ffmpeg:
    /// `HOLO_RELAY_URL=... HOLO_RELAY_REFERER=... cargo test -p holo-desktop live_relay -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_relay_plays_a_video_from_a_server_that_only_answers_http2() {
        let (Ok(url), Ok(referer)) = (std::env::var("HOLO_RELAY_URL"), std::env::var("HOLO_RELAY_REFERER")) else { return };
        let net: Arc<dyn Net> = Arc::new(holo_ext_js::net::Web::default());
        let r = Relay::start(net).unwrap();
        let local = r.wrap(&url, &[("Referer".into(), referer), ("User-Agent".into(), "Mozilla/5.0 (X11; Linux x86_64) Chrome/140.0".into())]);
        let out = std::process::Command::new("mpv")
            .args(["--no-config", "--vo=null", "--ao=null", "--start=20", "--frames=30", "--msg-level=all=warn", &local])
            .output()
            .expect("mpv");
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        println!("mpv exit {:?}\n{text}", out.status.code());
        assert!(out.status.success(), "{text}");
    }

    #[test]
    fn only_web_addresses_go_through_and_the_oldest_videos_are_forgotten() {
        assert!(is_relayable("https://cdn.example/a.m3u8") && is_relayable("HTTP://cdn.example/a.mp4"));
        for no in ["/home/me/ep1.mkv", "file:///x.mkv", "magnet:?xt=urn:btih:1", "http://127.0.0.1:9000/s/1", "http://localhost:8000/x"] {
            assert!(!is_relayable(no), "{no}");
        }
        let (r, fake) = relay(1000);
        fake.route("https://cdn.example/x.mp4", Route::Bytes(data(10), "video/mp4"));
        let first = r.wrap("https://cdn.example/x.mp4", &session());
        for _ in 0..MAX_SESSIONS {
            r.wrap("https://cdn.example/x.mp4", &session());
        }
        assert_eq!(get(&first, "").0, 404);
    }

    #[test]
    fn dash_mpd_is_rewritten_and_relative_and_absolute_segments_keep_session_headers() {
        let (r, fake) = relay(1 << 20);
        let mpd = r#"<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static">
  <Period>
    <AdaptationSet mimeType="video/mp4">
      <SegmentTemplate initialization="init-$RepresentationID$.mp4" media="chunk-$RepresentationID$-$Number$.m4s"/>
      <Representation id="1080p" bandwidth="4000000"/>
    </AdaptationSet>
    <AdaptationSet mimeType="audio/mp4">
      <SegmentTemplate initialization="https://audio.example/a/init.mp4" media="https://audio.example/a/seg-$Number$.m4s?k=1&amp;v=2"/>
      <Representation id="jpn" bandwidth="128000"/>
    </AdaptationSet>
  </Period>
</MPD>"#;
        fake.route("https://cdn.example/video/ep1/manifest.mpd", Route::Bytes(mpd.as_bytes().to_vec(), "application/dash+xml"));
        fake.route("https://cdn.example/video/ep1/init-1080p.mp4", Route::Bytes(data(64), "video/mp4"));
        fake.route("https://audio.example/a/seg-1.m4s?k=1&v=2", Route::Bytes(data(32), "audio/mp4"));

        let local = r.wrap("https://cdn.example/video/ep1/manifest.mpd", &session());
        let (status, h, body) = get(&local, "");
        assert_eq!(status, 200);
        assert_eq!(header(&h, "content-type"), Some("application/dash+xml"));
        let xml = String::from_utf8(body).unwrap();
        // Root <BaseURL> injected pointing through /b/<id>/<hex>/
        let b_start = xml.find("<BaseURL>").unwrap() + "<BaseURL>".len();
        let b_end = xml[b_start..].find("</BaseURL>").unwrap() + b_start;
        let root_base = &xml[b_start..b_end];
        assert!(root_base.starts_with("http://127.0.0.1:") && root_base.contains("/b/") && root_base.ends_with('/'), "{root_base}");

        // Relative SegmentTemplate resolved by FFmpeg against root_base flows through /b/... with session headers.
        let rel_init = format!("{root_base}init-1080p.mp4");
        let (st2, _, body2) = get(&rel_init, "");
        assert_eq!((st2, body2), (200, data(64)));
        let sent_v = fake.requests().into_iter().find(|q| q.url.ends_with("init-1080p.mp4")).unwrap();
        assert_eq!(header(&sent_v.headers, "referer"), Some("https://kwik.cx/e/abc"));

        // Absolute media URL with $Number$ template rewritten to /b/.../seg-$Number$.m4s?k=1&amp;v=2
        let m_pos = xml.find("media=\"http://127.0.0.1:").expect(&xml) + "media=\"".len();
        let m_end = xml[m_pos..].find('"').unwrap() + m_pos;
        let audio_tmpl = xml[m_pos..m_end].replace("&amp;", "&");
        assert!(audio_tmpl.contains("/b/") && audio_tmpl.ends_with("seg-$Number$.m4s?k=1&v=2"), "{audio_tmpl}");
        let audio_seg1 = audio_tmpl.replace("$Number$", "1");
        let (st3, _, body3) = get(&audio_seg1, "");
        assert_eq!((st3, body3), (200, data(32)));
        let sent_a = fake.requests().into_iter().find(|q| q.url == "https://audio.example/a/seg-1.m4s?k=1&v=2").unwrap();
        assert_eq!(header(&sent_a.headers, "referer"), Some("https://kwik.cx/e/abc"));
    }

    #[test]
    fn large_default_chunk_starts_with_small_initial_probe_so_slow_mp4_cdns_do_not_timeout() {
        let (r, fake) = relay(CHUNK);
        let video = data((FIRST_CHUNK as usize) + 12345);
        fake.route("https://slow.example/video.mp4", Route::Bytes(video.clone(), "video/mp4"));
        let local = r.wrap("https://slow.example/video.mp4", &session());
        let (status, _, body) = get(&local, "");
        assert_eq!((status, body), (200, video));
        let reqs = fake.requests();
        assert!(reqs.len() >= 2, "expected small initial chunk followed by continuation");
        assert_eq!(header(&reqs[0].headers, "range"), Some(format!("bytes=0-{}", FIRST_CHUNK - 1).as_str()));
    }

    #[test]
    fn relay_recovers_from_403_when_cdn_requires_origin_matching_referer() {
        struct StrictOriginCdn;
        impl Net for StrictOriginCdn {
            fn send(&self, req: &Request) -> Result<holo_ext_js::net::Response, String> {
                let ref_ok = header(&req.headers, "referer") == Some("https://site.example/watch/1");
                let ori_ok = header(&req.headers, "origin") == Some("https://site.example");
                if ref_ok && ori_ok {
                    Ok(holo_ext_js::net::Response {
                        status: 200,
                        headers: vec![("Content-Type".into(), "video/mp2t".into())],
                        body: b"TSDATA".to_vec(),
                        ..Default::default()
                    })
                } else {
                    Ok(holo_ext_js::net::Response { status: 403, body: b"forbidden".to_vec(), ..Default::default() })
                }
            }
        }
        let r = Relay::start(Arc::new(StrictOriginCdn)).unwrap();
        assert!(r.is_alive());
        // Extension provided Referer only (no Origin): relay auto-adds Origin from Referer on 403,
        // and persists Origin onto the session so the next request succeeds on the very first attempt!
        let local = r.wrap("https://cdn.example/seg0.ts", &[("Referer".into(), "https://site.example/watch/1".into())]);
        let (st, _, body) = get(&local, "");
        assert_eq!((st, body), (200, b"TSDATA".to_vec()));
        let (st2, _, body2) = get(&local, "");
        assert_eq!((st2, body2), (200, b"TSDATA".to_vec()));
    }

    #[test]
    fn relay_persists_403_recovery_and_serves_head_without_body() {
        use std::sync::atomic::{AtomicUsize, Ordering as AOrd};
        struct CountingCdn {
            fours: AtomicUsize,
            heads: AtomicUsize,
        }
        impl Net for CountingCdn {
            fn send(&self, req: &Request) -> Result<holo_ext_js::net::Response, String> {
                if req.method == "HEAD" {
                    self.heads.fetch_add(1, AOrd::SeqCst);
                    return Ok(holo_ext_js::net::Response {
                        status: 200,
                        headers: vec![("Content-Type".into(), "video/mp4".into()), ("Content-Length".into(), "123456".into())],
                        body: Vec::new(),
                        ..Default::default()
                    });
                }
                let ori_ok = header(&req.headers, "origin") == Some("https://site.example");
                if !ori_ok {
                    self.fours.fetch_add(1, AOrd::SeqCst);
                    return Ok(holo_ext_js::net::Response { status: 403, body: b"no".to_vec(), ..Default::default() });
                }
                Ok(holo_ext_js::net::Response {
                    status: 200,
                    headers: vec![("Content-Type".into(), "video/mp2t".into())],
                    body: b"OK".to_vec(),
                    ..Default::default()
                })
            }
        }
        let cdn = Arc::new(CountingCdn { fours: AtomicUsize::new(0), heads: AtomicUsize::new(0) });
        let r = Relay::start(cdn.clone()).unwrap();
        let local = r.wrap("https://cdn.example/s.ts", &[("Referer".into(), "https://site.example/e/1".into())]);
        assert_eq!(get(&local, "").0, 200);
        assert_eq!(get(&local, "").0, 200);
        assert_eq!(get(&local, "").0, 200);
        assert_eq!(cdn.fours.load(AOrd::SeqCst), 1, "403 recovery must persist onto the session after first hit");

        // Send a HEAD request directly to the relay and confirm upstream saw HEAD with zero body transfer.
        let url_rest = local.strip_prefix("http://").unwrap();
        let (addr, path) = url_rest.split_once('/').unwrap();
        let mut s = TcpStream::connect(addr).unwrap();
        write!(s, "HEAD /{path} HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).unwrap();
        let txt = String::from_utf8_lossy(&raw);
        assert!(txt.starts_with("HTTP/1.1 200 OK\r\n"), "{txt}");
        assert!(txt.contains("Content-Length: 123456\r\n"), "{txt}");
        assert_eq!(cdn.heads.load(AOrd::SeqCst), 1);
    }

    #[test]
    fn relay_shutdown_and_drop_stop_accept_thread_cleanly() {
        let (r, _fake) = relay(1024);
        assert!(r.is_alive());
        let inner = r.inner.clone();
        drop(r);
        let deadline = Instant::now() + Duration::from_secs(2);
        while inner.alive.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!inner.alive.load(Ordering::Acquire), "accept thread must exit on Drop without spinning");
    }

    #[cfg(unix)]
    #[test]
    fn fatal_accept_errors_are_detected() {
        assert!(is_fatal_accept_error(&std::io::Error::from_raw_os_error(libc::EBADF)));
        assert!(is_fatal_accept_error(&std::io::Error::from_raw_os_error(libc::EINVAL)));
        assert!(is_fatal_accept_error(&std::io::Error::from_raw_os_error(libc::ENOTSOCK)));
        assert!(!is_fatal_accept_error(&std::io::Error::from_raw_os_error(libc::EINTR)));
    }
}
