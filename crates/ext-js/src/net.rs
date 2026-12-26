//! The extension's web requests. The module builds each request itself (its headers, its
//! cookies, its user agent) and hands it over in one piece; the app sends it with its own web
//! code and hands back what came, unchanged except for transport compression. Redirects,
//! cookies and errors are the module's business, as in the extension on a phone.
//!
//! Wire format, both ways plain lines then the body:
//! - request: `method\nurl\ncount\n(name\nvalue\n)*bodylen\nbody`
//! - answer: `status\nreason\nsent_ms\nreceived_ms\ncount\n(name\nvalue\n)*body`

use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub sent_ms: i64,
    pub received_ms: i64,
}

/// Sends requests. The app's is [Web]; tests answer from memory.
pub trait Net: Send + Sync {
    fn send(&self, req: &Request) -> Result<Response, String>;
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Reads a request as the module encodes it.
pub fn decode_request(b: &[u8]) -> Option<Request> {
    let mut at = 0;
    let mut line = || -> Option<String> {
        let end = at + b.get(at..)?.iter().position(|c| *c == b'\n')?;
        let s = String::from_utf8_lossy(&b[at..end]).into_owned();
        at = end + 1;
        Some(s)
    };
    let method = line()?;
    let url = line()?;
    let n: usize = line()?.trim().parse().ok()?;
    let mut headers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        let k = line()?;
        let v = line()?;
        headers.push((k, v));
    }
    let len: usize = line()?.trim().parse().ok()?;
    let body = b.get(at..at.checked_add(len)?)?.to_vec();
    Some(Request { method, url, headers, body })
}

fn one_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

/// Writes an answer the way the module reads it.
pub fn encode_response(r: &Response) -> Vec<u8> {
    let mut out = format!("{}\n{}\n{}\n{}\n{}\n", r.status, one_line(&r.reason), r.sent_ms, r.received_ms, r.headers.len()).into_bytes();
    for (k, v) in &r.headers {
        out.extend_from_slice(one_line(k).as_bytes());
        out.push(b'\n');
        out.extend_from_slice(one_line(v).as_bytes());
        out.push(b'\n');
    }
    out.extend_from_slice(&r.body);
    out
}

/// Reads an answer in the module's encoding (recorded answers, tests).
pub fn decode_response(b: &[u8]) -> Option<Response> {
    let mut at = 0;
    let mut line = || -> Option<String> {
        let end = at + b.get(at..)?.iter().position(|c| *c == b'\n')?;
        let s = String::from_utf8_lossy(&b[at..end]).into_owned();
        at = end + 1;
        Some(s)
    };
    let status = line()?.trim().parse().ok()?;
    let reason = line()?;
    let sent_ms = line()?.trim().parse().ok()?;
    let received_ms = line()?.trim().parse().ok()?;
    let n: usize = line()?.trim().parse().ok()?;
    let mut headers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        let k = line()?;
        let v = line()?;
        headers.push((k, v));
    }
    Some(Response { status, reason, headers, body: b[at..].to_vec(), sent_ms, received_ms })
}

/// The app's web code (ureq, rustls with its built-in certificate list).
pub struct Web {
    agent: ureq::Agent,
}

/// Largest answer handed to an extension.
const MAX_BODY: u64 = 48 << 20;

impl Web {
    pub fn new(timeout: Duration) -> Web {
        // Address lookups follow the person's secure lookup setting (holo-securedns).
        let agent: ureq::Agent = holo_securedns::with_lookup(
            ureq::Agent::config_builder()
                .timeout_global(Some(timeout))
                // The module follows redirects itself (it must see each answer's cookies).
                .max_redirects(0)
                .max_redirects_will_error(false)
                // An error status is an answer like any other: the extension decides.
                .http_status_as_error(false),
        );
        Web { agent }
    }
}

impl Default for Web {
    fn default() -> Self {
        Web::new(Duration::from_secs(30))
    }
}

/// What may be asked of the server: compression is undone here, not in the interpreter, so only
/// gzip (which the app's web code reads) or none is offered.
fn accept_encoding(asked: &str) -> &'static str {
    if asked.split(',').any(|t| t.trim().starts_with("gzip")) { "gzip" } else { "identity" }
}

impl Net for Web {
    fn send(&self, req: &Request) -> Result<Response, String> {
        let host = req.url.split("://").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("the site").to_string();
        let has_range = req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("range"));
        let mut b = ureq::http::Request::builder().method(req.method.as_str()).uri(req.url.as_str());
        let mut asked_encoding = false;
        for (k, v) in &req.headers {
            if k.eq_ignore_ascii_case("accept-encoding") {
                asked_encoding = true;
                b = b.header(k.as_str(), if has_range { "identity" } else { accept_encoding(v) });
            } else if !k.eq_ignore_ascii_case("content-length") && !k.eq_ignore_ascii_case("host") && !k.eq_ignore_ascii_case("connection") {
                b = b.header(k.as_str(), v.as_str());
            }
        }
        if !asked_encoding {
            b = b.header("Accept-Encoding", if has_range { "identity" } else { "gzip" });
        }
        let sent_ms = now_ms();
        let resp = if req.body.is_empty() && !matches!(req.method.as_str(), "POST" | "PUT" | "PATCH") {
            let r = b.body(()).map_err(|e| format!("bad request for {host}: {e}"))?;
            self.agent.run(r)
        } else {
            let r = b.body(req.body.clone()).map_err(|e| format!("bad request for {host}: {e}"))?;
            self.agent.run(r)
        };
        let mut resp = resp.map_err(|e| format!("couldn't reach {host}: {e}"))?;
        let received_ms = now_ms();
        let status = resp.status();
        let mut headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
            .collect();
        let body = if req.method == "HEAD" {
            Vec::new()
        } else {
            resp.body_mut().with_config().limit(MAX_BODY).read_to_vec().map_err(|e| format!("the answer from {host} broke off: {e}"))?
        };
        // ureq transparently decompresses gzip responses; strip Content-Encoding/Content-Length so
        // extension OkHttp interceptors never attempt to decompress already-decoded bytes.
        if req.method != "HEAD"
            && headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-encoding") && !v.trim().eq_ignore_ascii_case("identity"))
        {
            headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-encoding") && !k.eq_ignore_ascii_case("content-length"));
        }
        Ok(Response { status: status.as_u16(), reason: status.canonical_reason().unwrap_or("").to_string(), headers, body, sent_ms, received_ms })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_reads_back_with_its_headers_and_body() {
        let wire = b"POST\nhttps://a.example/x?q=1\n2\nUser-Agent\nUA 1\nX-Two\nv\n5\nhello";
        let r = decode_request(wire).unwrap();
        assert_eq!((r.method.as_str(), r.url.as_str()), ("POST", "https://a.example/x?q=1"));
        assert_eq!(r.headers, vec![("User-Agent".into(), "UA 1".into()), ("X-Two".into(), "v".into())]);
        assert_eq!(r.body, b"hello");
        assert!(decode_request(b"GET\nhttps://a\n1\nk\n").is_none(), "cut off");
        assert!(decode_request(b"GET\nhttps://a\n0\n9\nshort").is_none(), "body shorter than said");
    }

    #[test]
    fn an_answer_is_written_as_the_module_reads_it() {
        let r = Response { status: 302, reason: "Found".into(), headers: vec![("Location".into(), "/b\r\nX: y".into())], body: b"ok".to_vec(), sent_ms: 1, received_ms: 2 };
        assert_eq!(encode_response(&r), b"302\nFound\n1\n2\n1\nLocation\n/b  X: y\nok".to_vec());
        let back = decode_response(&encode_response(&r)).unwrap();
        assert_eq!((back.status, back.headers.len(), back.body.as_slice()), (302, 1, &b"ok"[..]));
    }

    #[test]
    fn only_compression_the_app_undoes_is_offered() {
        assert_eq!(accept_encoding("gzip, deflate, br, zstd"), "gzip");
        assert_eq!(accept_encoding("br"), "identity");
    }
}
