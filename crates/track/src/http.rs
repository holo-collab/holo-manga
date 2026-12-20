#[derive(Default)]
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    /// The extension source a self-hosted site's request must go through (sent by the source gate,
    /// never by `UreqNet`).
    pub via_source: Option<i64>,
    /// Optional short timeout override in seconds (e.g. 6 s for best-effort secondary rating lookups).
    pub timeout_s: Option<u64>,
}

/// Whether a header can carry a secret: Authorization, `auth`, anything named for a token or key.
fn secret_header(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "authorization" || n == "auth" || n.contains("token") || n.contains("key")
}

impl std::fmt::Debug for HttpRequest {
    /// Tokens ride in headers and bodies and keys in the address after `?`, so none of those
    /// is ever printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let headers: Vec<(&str, &str)> = self.headers.iter().map(|(k, v)| (k.as_str(), if secret_header(k) { "***" } else { v.as_str() })).collect();
        let body = self.body.as_ref().map(|_| "***");
        let url = self.url.split('?').next().unwrap_or("");
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &url)
            .field("headers", &headers)
            .field("body", &body)
            .field("via_source", &self.via_source)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpReply {
    pub status: u16,
    pub retry_after_s: Option<u64>,
    pub body: String,
}

pub trait Net: Send + Sync {
    fn send(&self, r: &HttpRequest) -> Result<HttpReply, String>;
}

/// What a self-hosted site's requests travel through: the extension that reads the title, in
/// the phone's or the desktop helper's own client. Anything not sent over the plain network goes here.
pub trait SourceGate: Send + Sync {
    /// Sends one request through the extension of `source`. `Err("extension not available")`
    /// (`error::EXTENSION_MISSING`) says the extension, or the helper that hosts it, is not there.
    fn send(&self, source: i64, r: &HttpRequest) -> Result<HttpReply, String>;
    /// One of the extension's saved settings (Kavita's `APIURL` and `APIKEY`), None when it has none.
    fn setting(&self, source: i64, key: &str) -> Option<crate::secret::Token>;
}

/// The real network: 30 seconds for a whole request, a status is not an error, replies over
/// 32 MB are cut. Failures come back as a short fixed sentence, never the address.
pub struct UreqNet;

fn send_with(agent: &ureq::Agent, url: &str, r: &HttpRequest) -> Result<HttpReply, String> {
    let fail = |e: ureq::Error| match e {
        ureq::Error::Timeout(_) => "the site took too long to answer".to_string(),
        _ => "could not reach the site".to_string(),
    };
    // A site that asks for its own name gets only that one.
    let own = r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("user-agent")).map(|(_, v)| v.as_str());
    let ua = own.unwrap_or(concat!("Holo Manga/", env!("CARGO_PKG_VERSION")));
    let mut resp = match r.method {
        "GET" | "DELETE" => {
            let mut q = if r.method == "GET" { agent.get(url) } else { agent.delete(url) };
            q = q.header("User-Agent", ua);
            for (k, v) in r.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("user-agent")) {
                q = q.header(k, v);
            }
            q.call().map_err(fail)?
        }
        "POST" | "PUT" | "PATCH" => {
            let mut q = match r.method {
                "POST" => agent.post(url),
                "PUT" => agent.put(url),
                _ => agent.patch(url),
            };
            q = q.header("User-Agent", ua);
            for (k, v) in r.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("user-agent")) {
                q = q.header(k, v);
            }
            q.send(r.body.as_deref().unwrap_or("")).map_err(fail)?
        }
        _ => return Err("unsupported request".to_string()),
    };
    let status = resp.status().as_u16();
    let retry_after_s = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
    let body = resp.body_mut().with_config().limit(32 << 20).read_to_string().map_err(fail)?;
    Ok(HttpReply { status, retry_after_s, body })
}

fn build_agent(timeout_s: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(timeout_s)))
        .build()
        .into()
}

/// Shared pooled HTTP agent (30 s timeout): reuses TLS config, root certs, and keep-alive pools
/// across tracker requests instead of rebuilding rustls state on every call.
fn shared_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| build_agent(30))
}

/// Short-timeout pooled HTTP agent (6 s) for best-effort secondary metadata/score lookups so a slow
/// or region-blocked site never stalls the tracker worker or keeps spinners alive for 30 s.
fn fast_agent() -> &'static ureq::Agent {
    static FAST: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    FAST.get_or_init(|| build_agent(6))
}

/// Pooled HTTP agent (8 s) for edge cache proxy title lookups (warm hits ~50 ms; cold misses up to ~6 s).
fn proxy_agent() -> &'static ureq::Agent {
    static PROXY: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    PROXY.get_or_init(|| build_agent(8))
}

impl Net for UreqNet {
    fn send(&self, r: &HttpRequest) -> Result<HttpReply, String> {
        let a = match r.timeout_s {
            Some(s) if s <= 6 => fast_agent(),
            Some(s) if s <= 10 => proxy_agent(),
            _ => shared_agent(),
        };
        send_with(a, &r.url, r)
    }
}

#[cfg(any(test, feature = "fakes"))]
#[derive(Default)]
pub struct CountingNet {
    sent: std::sync::atomic::AtomicUsize,
}

#[cfg(any(test, feature = "fakes"))]
impl CountingNet {
    /// How many requests were sent through it.
    pub fn count(&self) -> usize {
        self.sent.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(any(test, feature = "fakes"))]
impl Net for CountingNet {
    fn send(&self, _r: &HttpRequest) -> Result<HttpReply, String> {
        self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(HttpReply { status: 599, retry_after_s: None, body: String::new() })
    }
}

#[cfg(any(test, feature = "fakes"))]
pub struct RedirectNet {
    pub to: std::net::SocketAddr,
}

#[cfg(any(test, feature = "fakes"))]
impl Net for RedirectNet {
    /// Sends the request to the fake site, keeping the path and the query.
    fn send(&self, r: &HttpRequest) -> Result<HttpReply, String> {
        let rest = r.url.split_once("://").map_or(r.url.as_str(), |(_, rest)| rest);
        let path = rest.find(['/', '?']).map_or("/", |i| &rest[i..]);
        let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        send_with(shared_agent(), &format!("http://{}{}", self.to, path), r)
    }
}

/// A gate for tests: forwards what it is given to the fake site (keeping path and query),
/// counts the requests, and answers settings from a list of `(source, key, value)`.
#[cfg(any(test, feature = "fakes"))]
pub struct FakeGate {
    pub to: std::net::SocketAddr,
    pub settings: Vec<(i64, String, String)>,
    pub calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[cfg(any(test, feature = "fakes"))]
impl SourceGate for FakeGate {
    fn send(&self, _source: i64, r: &HttpRequest) -> Result<HttpReply, String> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        RedirectNet { to: self.to }.send(r)
    }
    fn setting(&self, source: i64, key: &str) -> Option<crate::secret::Token> {
        self.settings.iter().find(|(s, k, _)| *s == source && k == key).map(|(_, _, v)| crate::secret::Token::new(v.clone()))
    }
}

/// Reads what the phone's or the helper's gate answers, `{"status","retry_after","body"}`, into a
/// reply. `{"error":"extension not available"}` is that exact error; any other `error` (and
/// anything unreadable) says only that the server could not be reached: the text is dropped,
/// as it may carry an address.
pub fn reply_from_gate(text: &str) -> Result<HttpReply, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| COULD_NOT_REACH.to_string())?;
    if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
        return Err(if e == crate::error::EXTENSION_MISSING { e.to_string() } else { COULD_NOT_REACH.to_string() });
    }
    let status = v.get("status").and_then(|s| s.as_u64()).filter(|s| *s <= u16::MAX as u64).ok_or_else(|| COULD_NOT_REACH.to_string())?;
    Ok(HttpReply {
        status: status as u16,
        retry_after_s: v.get("retry_after").and_then(|r| r.as_u64()),
        body: v.get("body").and_then(|b| b.as_str()).unwrap_or("").to_string(),
    })
}

/// What a failed gate send says (the real reason may hold an address).
pub const COULD_NOT_REACH: &str = "could not reach the server";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gate_answer_becomes_a_reply_and_a_refusal_keeps_only_its_plain_words() {
        let r = reply_from_gate(r#"{"status":429,"retry_after":7,"body":"slow"}"#).unwrap();
        assert_eq!((r.status, r.retry_after_s, r.body.as_str()), (429, Some(7), "slow"));
        let r = reply_from_gate(r#"{"status":200,"retry_after":null,"body":"{}"}"#).unwrap();
        assert_eq!(r.retry_after_s, None);
        assert_eq!(reply_from_gate(r#"{"error":"extension not available"}"#).unwrap_err(), "extension not available");
        let e = reply_from_gate(r#"{"error":"failed http://10.0.0.5/x?key=abc"}"#).unwrap_err();
        assert_eq!(e, "could not reach the server");
        assert_eq!(reply_from_gate("not json").unwrap_err(), "could not reach the server");
        assert_eq!(reply_from_gate(r#"{"nothing":1}"#).unwrap_err(), "could not reach the server");
    }

    #[test]
    fn a_request_never_prints_its_token() {
        let r = HttpRequest {
            method: "POST",
            url: "https://example.test/x".into(),
            headers: vec![("Authorization".into(), "Bearer tok-secret-1".into()), ("Accept".into(), "application/json".into())],
            body: Some("refresh_token=tok-secret-2".into()),
            ..Default::default()
        };
        let s = format!("{r:?}");
        assert!(!s.contains("tok-secret"), "{s}");
        assert!(s.contains("***"));
        assert!(s.contains("application/json"));
        assert!(s.contains("https://example.test/x"));
    }

    #[test]
    fn the_counting_net_counts_and_answers_nothing_useful() {
        let n = CountingNet::default();
        let r = HttpRequest { method: "GET", url: "https://example.test/".into(), headers: vec![], body: None, via_source: None, timeout_s: None };
        assert_eq!(n.send(&r).unwrap().status, 599);
        assert_eq!(n.send(&r).unwrap().status, 599);
        assert_eq!(n.count(), 2);
    }

    /// One real round trip over the loopback to a tiny local server: the status is not an error,
    /// the Retry-After header is read, and the User-Agent carries the version.
    #[test]
    fn the_real_net_reads_status_retry_after_and_sends_its_name() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap();
            let seen = String::from_utf8_lossy(&buf[..n]).to_string();
            s.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 42\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi").unwrap();
            seen
        });
        let r = HttpRequest { method: "GET", url: format!("http://{addr}/a?b=1"), headers: vec![], body: None, via_source: None, timeout_s: None };
        let reply = UreqNet.send(&r).unwrap();
        assert_eq!((reply.status, reply.retry_after_s, reply.body.as_str()), (429, Some(42), "hi"));
        let seen = h.join().unwrap().to_lowercase();
        assert!(seen.contains(&format!("user-agent: holo manga/{}", env!("CARGO_PKG_VERSION"))), "{seen}");
    }

    #[test]
    fn a_request_never_prints_its_query_or_auth_headers() {
        let r = HttpRequest {
            method: "POST",
            url: "https://k.test/api/Plugin/authenticate?apiKey=k-secret-1".into(),
            headers: vec![
                ("auth".into(), "tok-secret-3".into()),
                ("X-Api-Key".into(), "k-secret-4".into()),
                ("X-Session-Token".into(), "tok-secret-5".into()),
                ("Accept".into(), "application/json".into()),
            ],
            body: Some("{}".into()),
            ..Default::default()
        };
        let s = format!("{r:?}");
        assert!(!s.contains("k-secret") && !s.contains("tok-secret"), "{s}");
        assert!(s.contains("https://k.test/api/Plugin/authenticate"), "{s}");
        assert!(!s.contains("apiKey") && !s.contains('?'), "the query is cut off: {s}");
        assert!(s.contains("application/json"));
    }

    /// A tiny server that answers once and gives back what it was sent.
    fn once() -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(i) = text.find("\r\n\r\n") {
                    let len = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    if buf.len() >= i + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
            String::from_utf8_lossy(&buf).to_string()
        });
        (format!("http://{addr}/x"), h)
    }

    #[test]
    fn patch_is_sent() {
        let (url, h) = once();
        let r = HttpRequest { method: "PATCH", url, headers: vec![("Content-Type".into(), "application/json".into())], body: Some("{\"a\":1}".into()), via_source: None, timeout_s: None };
        let reply = UreqNet.send(&r).unwrap();
        assert_eq!((reply.status, reply.body.as_str()), (200, "ok"));
        let seen = h.join().unwrap();
        assert!(seen.starts_with("PATCH /x "), "{seen}");
        assert!(seen.ends_with("{\"a\":1}"), "{seen}");
    }

    #[test]
    fn a_site_user_agent_replaces_ours() {
        let (url, h) = once();
        let r = HttpRequest {
            method: "GET",
            url,
            headers: vec![("User-Agent".into(), "holo-collab/HoloManga/0.6.1 (Linux) (x)".into())],
            body: None,
            via_source: None,
            timeout_s: None,
        };
        UreqNet.send(&r).unwrap();
        let seen = h.join().unwrap().to_lowercase();
        let agents: Vec<&str> = seen.lines().filter(|l| l.starts_with("user-agent:")).collect();
        assert_eq!(agents, vec!["user-agent: holo-collab/holomanga/0.6.1 (linux) (x)"], "{seen}");
    }

    #[test]
    fn the_redirect_net_keeps_path_and_query_but_goes_to_the_fake() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap();
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
            String::from_utf8_lossy(&buf[..n]).to_string()
        });
        let r = HttpRequest { method: "PUT", url: "https://api.myanimelist.net/v2/manga/1/my_list_status?x=1".into(), headers: vec![], body: Some("a=b".into()), via_source: None, timeout_s: None };
        let reply = RedirectNet { to: addr }.send(&r).unwrap();
        assert_eq!((reply.status, reply.body.as_str()), (200, "ok"));
        let seen = h.join().unwrap();
        assert!(seen.starts_with("PUT /v2/manga/1/my_list_status?x=1 "), "{seen}");
    }

    #[test]
    fn the_fake_gate_forwards_counts_and_answers_settings() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap();
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
            String::from_utf8_lossy(&buf[..n]).to_string()
        });
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let g = FakeGate { to: addr, settings: vec![(7, "APIKEY".into(), "k-1".into())], calls: calls.clone() };
        let r = HttpRequest { method: "GET", url: "http://k.test/api/v1/series/0A1?x=1".into(), via_source: Some(42), ..Default::default() };
        let reply = g.send(42, &r).unwrap();
        assert_eq!((reply.status, reply.body.as_str()), (200, "ok"));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(h.join().unwrap().starts_with("GET /api/v1/series/0A1?x=1 "));
        assert_eq!(g.setting(7, "APIKEY").unwrap().expose(), "k-1");
        assert!(g.setting(7, "APIURL").is_none() && g.setting(8, "APIKEY").is_none());
    }
}
