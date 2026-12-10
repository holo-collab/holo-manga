//! Streaming GETs for offline files, using the extension's routing and cookie rule.
use holo_ext_wasm::jar::RoutedNet;
use holo_ext_wasm::net::{Request, now_ms};
use std::io::{self, Read};
use std::sync::Arc;

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// One response only. The router owns redirects, so each address gets its own cookies.
pub trait Client: Send + Sync {
    fn open(&self, req: &Request, limit: u64) -> Result<Response, String>;
}

pub struct RustClient(pub ureq::Agent);
impl Client for RustClient {
    fn open(&self, req: &Request, _: u64) -> Result<Response, String> {
        let mut b = ureq::http::Request::builder().method("GET").uri(&req.url);
        for (k, v) in &req.headers {
            if !["host", "connection", "content-length", "accept-encoding"].iter().any(|n| k.eq_ignore_ascii_case(n)) {
                b = b.header(k.as_str(), v.as_str());
            }
        }
        let r = self.0.run(b.body(()).map_err(|e| e.to_string())?).map_err(|e| format!("couldn't reach the video: {e}"))?;
        Ok(Response {
            status: r.status().as_u16(),
            headers: r.headers().iter().map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_string())).collect(),
            body: Box::new(r.into_body().into_reader()),
        })
    }
}

pub struct Downloads {
    pub route: Arc<RoutedNet>,
    pub web: Arc<dyn Client>,
    pub native: Option<Arc<dyn Client>>,
}
impl Client for Downloads {
    fn open(&self, req: &Request, limit: u64) -> Result<Response, String> {
        let mut current = req.clone();
        for _ in 0..6 {
            let mut hop = current.clone();
            let now = now_ms();
            let native = self.route.uses_native(&hop.url, now) && self.native.is_some();
            self.route.jar.apply(&hop.url, &mut hop.headers, now);
            let client = if native { self.native.as_ref().unwrap() } else { &self.web };
            let answer = client.open(&hop, limit);
            log::info!("download client {} status {}", if native { "native" } else { "rust" }, answer.as_ref().map_or_else(|_| "failed".into(), |r| r.status.to_string()));
            let mut response = answer?;
            if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
                let loc = response.header("location").ok_or("redirect has no address")?;
                let next = crate::host::resolve_location(&current.url, loc);
                if !next.starts_with("https://") && !next.starts_with("http://") {
                    return Err("bad address".into());
                }
                if origin(&next) != origin(&current.url) {
                    current.headers.retain(|(k, _)| !["cookie", "authorization", "proxy-authorization"].iter().any(|n| k.eq_ignore_ascii_case(n)));
                }
                current.url = next;
                continue;
            }
            response.body = Box::new(Capped { inner: response.body, left: limit });
            return Ok(response);
        }
        Err("too many redirects from the video's address".into())
    }
}

fn origin(url: &str) -> Option<(String, String)> {
    let uri = url.parse::<ureq::http::Uri>().ok()?;
    Some((uri.scheme_str()?.to_ascii_lowercase(), uri.authority()?.as_str().to_ascii_lowercase()))
}

struct Capped<R> { inner: R, left: u64 }
impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() { return Ok(0); }
        let len = buf.len().min(self.left.saturating_add(1).min(usize::MAX as u64) as usize);
        let n = self.inner.read(&mut buf[..len])?;
        if n as u64 > self.left { return Err(io::Error::other("the answer is too large")); }
        self.left -= n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use holo_ext_wasm::{jar::{Cookie, Jar}, net::{Net, Response as Whole}};
    use std::sync::Mutex;
    struct Fake(Mutex<Vec<Request>>);
    impl Client for Fake {
        fn open(&self, req: &Request, _: u64) -> Result<Response, String> {
            self.0.lock().unwrap().push(req.clone());
            let redirect = req.url.ends_with("/redirect");
            Ok(Response { status: if redirect { 302 } else { 206 }, headers: if redirect { vec![("Location".into(), "https://other.example/file".into())] } else { vec![] }, body: Box::new(io::Cursor::new(b"pieces".to_vec())) })
        }
    }
    impl Net for Fake { fn send(&self, _: &Request) -> Result<Whole, String> { unreachable!() } }
    #[test]
    fn routing_and_redirects_apply_the_same_jar_rule() {
        let web = Arc::new(Fake(Mutex::default()));
        let native = Arc::new(Fake(Mutex::default()));
        let jar = Arc::new(Jar::new(None));
        jar.replace_for_site("https://site.example/", "WebView", vec![Cookie { domain: "site.example".into(), path: "/".into(), name: "pass".into(), value: "earned".into(), secure: true, expires_ms: 0 }]);
        for prefer_native in [false, true] {
            let route = Arc::new(RoutedNet { web: web.clone(), native: Some(native.clone()), jar: jar.clone(), prefer_native });
            let net = Downloads { route, web: web.clone(), native: Some(native.clone()) };
            let req = Request { method: "GET".into(), url: "https://site.example/redirect".into(), headers: vec![("Range".into(), "bytes=3-".into()), ("Authorization".into(), "private".into())], ..Default::default() };
            let mut response = net.open(&req, 6).unwrap();
            let mut body = Vec::new();
            response.body.read_to_end(&mut body).unwrap();
            assert_eq!(body, b"pieces");
            let calls = native.0.lock().unwrap();
            let first = calls.iter().find(|r| r.url == req.url).unwrap();
            assert!(first.headers.contains(&("Cookie".into(), "pass=earned".into())));
            assert!(first.headers.contains(&("User-Agent".into(), "WebView".into())));
            drop(calls);
            let calls = if prefer_native { &native } else { &web }.0.lock().unwrap();
            let last = calls.last().unwrap();
            assert_eq!(last.url, "https://other.example/file");
            assert!(!last.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie") || k.eq_ignore_ascii_case("authorization")));
            assert!(last.headers.iter().any(|(k, _)| k == "Range"));
        }
    }
    #[test]
    fn redirect_targets_get_their_own_cookies_and_identity() {
        let client = Arc::new(Fake(Mutex::default()));
        let jar = Arc::new(Jar::new(None));
        for (host, identity, value) in [("site.example", "SourceView", "source"), ("other.example", "TargetView", "target")] {
            jar.replace_for_site(&format!("https://{host}/"), identity, vec![Cookie { domain: host.into(), path: "/".into(), name: "pass".into(), value: value.into(), secure: true, expires_ms: 0 }]);
        }
        let route = Arc::new(RoutedNet { web: client.clone(), native: Some(client.clone()), jar, prefer_native: true });
        let net = Downloads { route, web: client.clone(), native: Some(client.clone()) };
        net.open(&Request { url: "https://site.example/redirect".into(), ..Default::default() }, 6).unwrap();
        let calls = client.0.lock().unwrap();
        assert!(calls[1].headers.contains(&("Cookie".into(), "pass=target".into())));
        assert!(calls[1].headers.contains(&("User-Agent".into(), "TargetView".into())));
        assert_ne!(origin("https://site.example/"), origin("https://site.example:8443/"));
    }
    #[test]
    fn unavailable_native_client_falls_back_to_the_bundled_client() {
        let web = Arc::new(Fake(Mutex::default()));
        let route = Arc::new(RoutedNet { web: web.clone(), native: None, jar: Arc::new(Jar::new(None)), prefer_native: true });
        let net = Downloads { route, web: web.clone(), native: None };
        net.open(&Request { url: "https://site.example/file".into(), ..Default::default() }, 6).unwrap();
        assert_eq!(web.0.lock().unwrap().len(), 1);
    }
    #[test]
    fn chunks_are_assembled_and_the_cap_is_enforced_at_eof() {
        let mut r = Capped { inner: io::Cursor::new(b"pieces"), left: 6 };
        let mut out = Vec::new();
        let mut buf = [0; 2];
        loop { let n = r.read(&mut buf).unwrap(); if n == 0 { break; } out.extend_from_slice(&buf[..n]); }
        assert_eq!(out, b"pieces");
        let mut r = Capped { inner: io::Cursor::new(b"pieces"), left: 5 };
        assert_eq!(r.read_to_end(&mut Vec::new()).unwrap_err().to_string(), "the answer is too large");
    }
}
