//! Native OS HTTP/2 network stack for desktop JS extensions:
//! - macOS: `NSURLSession` (`csrc/nativenet_macos.m`), matching `WKWebView` in `holo-browser`
//! - Linux: `libsoup-3.0` (`csrc/nativenet_linux.c`, loaded via `dlopen`), matching `WebKitGTK` in `holo-browser`
//! - Windows: `WinHTTP` with HTTP/2 (`csrc/nativenet_windows.c`)
//!
//! Used by `holo_ext_js::jar::RoutedNet` so Cloudflare/DDoS-Guard sites receive HTTP/2
//! on the OS stack and accept cookies earned in `holo-browser` instead of rejecting HTTP/1.1 `ureq`.

use holo_ext_js::net::{Net, Request, Response};
use std::ffi::{CStr, CString, c_char, c_int};
use std::sync::OnceLock;

#[repr(C)]
struct NativeResult {
    status: c_int,
    headers: *mut c_char,
    body: *mut u8,
    body_len: usize,
    handle: *mut std::ffi::c_void,
    error: *mut c_char,
}

unsafe extern "C" {
    fn hdn_available() -> c_int;
    fn hdn_send(
        method: *const c_char,
        url: *const c_char,
        hdrs: *const c_char,
        body: *const u8,
        blen: usize,
        timeout_s: c_int,
        max_body: usize,
        proxy_port: c_int,
        out: *mut NativeResult,
    );
    fn hdn_free(r: *mut NativeResult);
}

const TIMEOUT_S: c_int = 20;
const TOTAL_BUDGET_S: c_int = 28;
const MAX_BODY: usize = 48 << 20;

fn secure_proxy_port(url: &str) -> c_int {
    if !url.starts_with("https://") {
        return 0;
    }
    if let Some(host) = holo_ext_js::jar::host_of(url) {
        if host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "[::1]" {
            return 0;
        }
    }
    static PORT: OnceLock<c_int> = OnceLock::new();
    *PORT.get_or_init(|| holo_securedns::start_proxy().map(|p| p as c_int).unwrap_or(0))
}

fn send_once(m: &CString, u: &CString, h: &CString, body: &[u8], host: &str, timeout_s: c_int, proxy: c_int, strip_decoded_encoding: bool) -> Result<Response, String> {
    let sent_ms = holo_ext_js::net::now_ms();
    let mut out = NativeResult {
        status: 0,
        headers: std::ptr::null_mut(),
        body: std::ptr::null_mut(),
        body_len: 0,
        handle: std::ptr::null_mut(),
        error: std::ptr::null_mut(),
    };
    unsafe {
        hdn_send(m.as_ptr(), u.as_ptr(), h.as_ptr(), body.as_ptr(), body.len(), timeout_s, MAX_BODY, proxy, &mut out);
    }
    let received_ms = holo_ext_js::net::now_ms();
    let res = if !out.error.is_null() {
        let e = unsafe { CStr::from_ptr(out.error) }.to_string_lossy().into_owned();
        Err(format!("couldn't reach {host}: {e}"))
    } else {
        let text = if out.headers.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(out.headers) }.to_string_lossy().into_owned()
        };
        let body = if out.body.is_null() || out.body_len == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(out.body, out.body_len) }.to_vec()
        };
        let status = out.status as u16;
        let reason = ureq::http::StatusCode::from_u16(status)
            .ok()
            .and_then(|s| s.canonical_reason())
            .unwrap_or("")
            .to_string();
        let mut headers = split_headers(&text);
        if strip_decoded_encoding
            && headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-encoding") && !v.trim().eq_ignore_ascii_case("identity"))
        {
            headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-encoding") && !k.eq_ignore_ascii_case("content-length"));
        }
        Ok(Response { status, reason, headers, body, sent_ms, received_ms })
    };
    unsafe { hdn_free(&mut out) };
    res
}

/// Splits `"name\nvalue\n"` pairs returned by the native C/ObjC shim.
/// `NSURLSession` joins multiple `Set-Cookie` headers with commas, so they are split back apart
/// without splitting on commas inside `Expires=Wed, 21 Oct ...` dates.
pub fn split_headers(text: &str) -> Vec<(String, String)> {
    let mut lines = text.split('\n');
    let mut out = Vec::new();
    while let (Some(k), Some(v)) = (lines.next(), lines.next()) {
        if k.is_empty() {
            continue;
        }
        if k.eq_ignore_ascii_case("set-cookie") {
            out.extend(split_set_cookie(v).into_iter().map(|c| (k.to_string(), c)));
        } else {
            out.push((k.to_string(), v.to_string()));
        }
    }
    out
}

pub fn split_set_cookie(joined: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, &c) in joined.as_bytes().iter().enumerate() {
        if c != b',' {
            continue;
        }
        let rest = joined[i + 1..].trim_start();
        let before = joined[start..i].to_ascii_lowercase();
        let in_date = before.rsplit(';').next().is_some_and(|last| {
            let l = last.trim();
            l.strip_prefix("expires=").is_some_and(|d| d.len() <= 9 && !d.contains(' '))
        });
        let starts_cookie = rest.split([';', ' ']).next().is_some_and(|t| t.contains('=') && !t.starts_with('='));
        if !in_date && starts_cookie {
            out.push(joined[start..i].trim().to_string());
            start = i + 1;
        }
    }
    let last = joined[start..].trim();
    if !last.is_empty() {
        out.push(last.to_string());
    }
    out
}

pub struct Native;

impl Native {
    /// Returns the OS native HTTP/2 client if available on this system.
    pub fn available() -> Option<std::sync::Arc<dyn Net>> {
        if unsafe { hdn_available() } != 0 {
            Some(std::sync::Arc::new(Native))
        } else {
            log::info!("native HTTP/2 client unavailable; falling back to ureq");
            None
        }
    }
}

/// Serializes request headers into `"name\nvalue\n"` pairs for the native shim.
/// Skips transport-managed headers (`Content-Length`, `Host`, `Connection`, `Accept-Encoding`),
/// coalesces multiple `Cookie` headers with `"; "`, and lets the last value win for any other
/// repeated header (such as a request overriding a client's default `Referer`, which otherwise
/// triggers WinHTTP error 183 / HTTP/2 header errors).
pub fn serialize_headers(headers: &[(String, String)]) -> String {
    let mut deduped: Vec<(String, String)> = Vec::with_capacity(headers.len() + 1);
    let mut has_range = false;
    for (k, v) in headers {
        let kl = k.to_ascii_lowercase();
        if kl == "content-length" || kl == "host" || kl == "connection" || kl == "accept-encoding" {
            continue;
        }
        if kl == "range" {
            has_range = true;
        }
        let clean_k = k.replace(['\r', '\n', '\0'], " ");
        let clean_v = v.replace(['\r', '\n', '\0'], " ");
        if let Some(pos) = deduped.iter().position(|(ek, _)| ek.eq_ignore_ascii_case(&clean_k)) {
            if kl == "cookie" {
                if !clean_v.is_empty() {
                    if !deduped[pos].1.is_empty() {
                        deduped[pos].1.push_str("; ");
                    }
                    deduped[pos].1.push_str(&clean_v);
                }
            } else {
                deduped[pos] = (clean_k, clean_v);
            }
        } else {
            deduped.push((clean_k, clean_v));
        }
    }
    let mut hdrs = String::new();
    for (k, v) in deduped {
        hdrs.push_str(&k);
        hdrs.push('\n');
        hdrs.push_str(&v);
        hdrs.push('\n');
    }
    // Only force identity on Range requests (compressed byte ranges break seeking);
    // otherwise let the OS HTTP stack negotiate gzip/deflate/br and decompress transparently.
    if has_range {
        hdrs.push_str("Accept-Encoding\nidentity\n");
    }
    hdrs
}

impl Net for Native {
    fn send(&self, req: &Request) -> Result<Response, String> {
        let host = holo_ext_js::jar::host_of(&req.url).unwrap_or_else(|| "the site".into());
        let has_range = req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("range"));
        let strip_decoded = !has_range && !req.method.eq_ignore_ascii_case("HEAD");
        let hdrs = serialize_headers(&req.headers);

        let (Ok(m), Ok(u), Ok(h)) = (
            CString::new(req.method.replace('\0', "")),
            CString::new(req.url.replace('\0', "")),
            CString::new(hdrs.replace('\0', "")),
        ) else {
            return Err("bad request".into());
        };

        let started = std::time::Instant::now();
        let mode = holo_securedns::mode();
        let initial_proxy = if mode == holo_securedns::Mode::Always { secure_proxy_port(&req.url) } else { 0 };
        let res = send_once(&m, &u, &h, &req.body, &host, TIMEOUT_S, initial_proxy, strip_decoded);
        if res.is_err() && mode == holo_securedns::Mode::Fallback {
            let rem_s = TOTAL_BUDGET_S.saturating_sub(started.elapsed().as_secs() as c_int);
            if rem_s >= 4 {
                let fallback_proxy = secure_proxy_port(&req.url);
                if fallback_proxy > 0 {
                    return send_once(&m, &u, &h, &req.body, &host, rem_s.min(TIMEOUT_S), fallback_proxy, strip_decoded);
                }
            }
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn serialize_headers_dedups_referer_and_coalesces_cookies() {
        let raw = serialize_headers(&[
            ("Referer".into(), "https://anikototv.bz/".into()),
            ("Cookie".into(), "a=1".into()),
            ("Host".into(), "ignored".into()),
            ("referer".into(), "https://anikototv.bz/watch/solo".into()),
            ("Cookie".into(), "b=2".into()),
        ]);
        assert_eq!(
            raw,
            "referer\nhttps://anikototv.bz/watch/solo\nCookie\na=1; b=2\n"
        );
        let range_raw = serialize_headers(&[("Range".into(), "bytes=0-100".into())]);
        assert_eq!(range_raw, "Range\nbytes=0-100\nAccept-Encoding\nidentity\n");
    }

    #[test]
    fn native_client_transparently_decompresses_gzip_and_strips_encoding_header() {
        use flate2::{Compression, write::GzEncoder};
        let Some(net) = Native::available() else { return };
        let plain = "Hello gzipped chapter list! ".repeat(200);
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(plain.as_bytes()).unwrap();
        let gz_bytes = enc.finish().unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let gz_clone = gz_bytes.clone();
        let srv = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req_text = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            assert!(req_text.contains("accept-encoding:") && req_text.contains("gzip"), "expected gzip negotiation: {req_text}");
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                gz_clone.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&gz_clone).unwrap();
        });
        let r = net
            .send(&Request { method: "GET".into(), url: format!("http://{addr}/chapters"), headers: vec![], body: vec![] })
            .unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, plain.as_bytes());
        assert!(
            !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-encoding")),
            "decoded response must strip Content-Encoding to avoid double-decompression: {:?}",
            r.headers
        );
        srv.join().unwrap();
    }

    #[test]
    fn split_set_cookie_keeps_expires_commas_intact() {
        let joined = "a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT; Path=/, b=2; Path=/; HttpOnly";
        assert_eq!(
            split_set_cookie(joined),
            vec!["a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT; Path=/", "b=2; Path=/; HttpOnly"]
        );
    }

    #[test]
    fn native_client_sends_headers_post_body_and_returns_302_unfollowed() {
        let Some(net) = Native::available() else { return };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            for i in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut raw_bytes = Vec::new();
                let mut buf = [0u8; 4096];
                let head_end = loop {
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    raw_bytes.extend_from_slice(&buf[..n]);
                    if let Some(p) = raw_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break p + 4;
                    }
                };
                if i == 0 {
                    let head = String::from_utf8_lossy(&raw_bytes[..head_end]).into_owned();
                    let clen: usize = head
                        .lines()
                        .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse().ok()))
                        .unwrap_or(0);
                    while raw_bytes.len() < head_end + clen {
                        let n = stream.read(&mut buf).unwrap();
                        if n == 0 { break; }
                        raw_bytes.extend_from_slice(&buf[..n]);
                    }
                    let raw = String::from_utf8_lossy(&raw_bytes).into_owned();
                    assert!(raw.starts_with("POST /echo HTTP/1.1"), "{raw}");
                    assert!(raw.to_ascii_lowercase().contains("x-test: hello"), "{raw}");
                    assert!(raw.to_ascii_lowercase().contains("cookie: cf=ok"), "{raw}");
                    assert!(raw.ends_with("payload=1"), "{raw}");
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nSet-Cookie: a=1; Path=/\r\nSet-Cookie: b=2; Path=/\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong";
                    stream.write_all(resp.as_bytes()).unwrap();
                } else {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    stream.write_all(resp.as_bytes()).unwrap();
                }
            }
        });
        let r = net
            .send(&Request {
                method: "POST".into(),
                url: format!("http://{addr}/echo"),
                headers: vec![
                    ("X-Test".into(), "hello".into()),
                    ("Cookie".into(), "cf=ok".into()),
                    ("Content-Type".into(), "application/x-www-form-urlencoded".into()),
                ],
                body: b"payload=1".to_vec(),
            })
            .unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, b"pong");
        let cookies: Vec<&str> = r.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).map(|(_, v)| v.as_str()).collect();
        assert_eq!(cookies.len(), 2, "{cookies:?}");

        let redir = net
            .send(&Request { method: "GET".into(), url: format!("http://{addr}/jump"), headers: vec![], body: vec![] })
            .unwrap();
        assert_eq!(redir.status, 302, "redirects must be returned directly, not followed");
        assert!(redir.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("location") && v == "/next"));
        srv.join().unwrap();
    }

    #[test]
    #[ignore]
    fn live_animepahe_js_returns_browser_challenge_via_native_http2_without_webview_error() {
        let js_path = std::env::var("HOLO_TEST_JS").expect("set HOLO_TEST_JS");
        let native = Native::available().expect("native HTTP/2 client");
        let jar = std::sync::Arc::new(holo_ext_js::jar::Jar::new(None));
        let net: std::sync::Arc<dyn Net> = std::sync::Arc::new(holo_ext_js::jar::RoutedNet {
            web: std::sync::Arc::new(holo_ext_js::net::Web::default()),
            native: Some(native),
            jar,
            prefer_native: true,
        });
        #[cfg(target_os = "macos")]
        let qjs = std::sync::Arc::new(holo_ext_js::js::jsc::Jsc);
        #[cfg(not(target_os = "macos"))]
        let qjs = std::sync::Arc::new(holo_ext_js::js::quickjs::QuickJsEngine);
        let setup = holo_ext_js::instance::Setup {
            name: "animepahe".into(),
            code: std::sync::Arc::new(holo_ext_js::instance::Code::map(std::path::Path::new(&js_path)).unwrap()),
            limits: holo_ext_js::vm::Limits::default(),
            net,
            prefs: holo_ext_js::instance::Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: std::time::Duration::from_secs(5),
            js: Some(qjs.clone()),
            js_limits: holo_ext_js::js::JsLimits::default(),
            js_module: Some(qjs),
        };
        let inst = holo_ext_js::instance::Instance::start(setup).unwrap();
        for attempt in 1..=2 {
            let res = inst.ask("popular en 1", std::time::Duration::from_secs(30));
            eprintln!("attempt {attempt}: {res:?}");
            match res {
                Ok(body) => assert!(!body.is_empty()),
                Err(e) => {
                    assert!(e.contains("HOLO_BROWSER_CHALLENGE"), "attempt {attempt} expected HOLO_BROWSER_CHALLENGE, got: {e}");
                    assert!(!e.contains("web view is not available"), "attempt {attempt} leaked WebView error: {e}");
                }
            }
        }
    }
}
