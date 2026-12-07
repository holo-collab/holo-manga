pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl std::fmt::Debug for HttpRequest {
    /// Tokens ride in the Authorization header and in bodies, so neither is ever printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(k, v)| (k.as_str(), if k.eq_ignore_ascii_case("authorization") { "***" } else { v.as_str() }))
            .collect();
        let body = self.body.as_ref().map(|_| "***");
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body", &body)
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

/// The real network: 30 seconds for a whole request, a status is not an error, replies over
/// 32 MB are cut. Failures come back as a short fixed sentence, never the address.
pub struct UreqNet;

fn send_with(agent: &ureq::Agent, url: &str, r: &HttpRequest) -> Result<HttpReply, String> {
    let fail = |e: ureq::Error| match e {
        ureq::Error::Timeout(_) => "the site took too long to answer".to_string(),
        _ => "could not reach the site".to_string(),
    };
    let ua = concat!("Holo Manga/", env!("CARGO_PKG_VERSION"));
    let mut resp = match r.method {
        "GET" | "DELETE" => {
            let mut q = if r.method == "GET" { agent.get(url) } else { agent.delete(url) };
            q = q.header("User-Agent", ua);
            for (k, v) in &r.headers {
                q = q.header(k, v);
            }
            q.call().map_err(fail)?
        }
        "POST" | "PUT" => {
            let mut q = if r.method == "POST" { agent.post(url) } else { agent.put(url) };
            q = q.header("User-Agent", ua);
            for (k, v) in &r.headers {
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

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .into()
}

impl Net for UreqNet {
    fn send(&self, r: &HttpRequest) -> Result<HttpReply, String> {
        send_with(&agent(), &r.url, r)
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
        send_with(&agent(), &format!("http://{}{}", self.to, path), r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_never_prints_its_token() {
        let r = HttpRequest {
            method: "POST",
            url: "https://example.test/x".into(),
            headers: vec![("Authorization".into(), "Bearer tok-secret-1".into()), ("Accept".into(), "application/json".into())],
            body: Some("refresh_token=tok-secret-2".into()),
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
        let r = HttpRequest { method: "GET", url: "https://example.test/".into(), headers: vec![], body: None };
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
        let r = HttpRequest { method: "GET", url: format!("http://{addr}/a?b=1"), headers: vec![], body: None };
        let reply = UreqNet.send(&r).unwrap();
        assert_eq!((reply.status, reply.retry_after_s, reply.body.as_str()), (429, Some(42), "hi"));
        let seen = h.join().unwrap().to_lowercase();
        assert!(seen.contains(&format!("user-agent: holo manga/{}", env!("CARGO_PKG_VERSION"))), "{seen}");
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
        let r = HttpRequest { method: "PUT", url: "https://api.myanimelist.net/v2/manga/1/my_list_status?x=1".into(), headers: vec![], body: Some("a=b".into()) };
        let reply = RedirectNet { to: addr }.send(&r).unwrap();
        assert_eq!((reply.status, reply.body.as_str()), (200, "ok"));
        let seen = h.join().unwrap();
        assert!(seen.starts_with("PUT /v2/manga/1/my_list_status?x=1 "), "{seen}");
    }
}
