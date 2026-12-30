//! The phone's own network stack for an extension's request (`csrc/nativenet.m`, NSURLSession). Used by
//! `holo_ext_js::jar::RoutedNet` for a site the person has passed a browser check for.

use holo_ext_js::net::{Net, Request, Response};

#[cfg(target_os = "ios")]
mod ffi {
    use std::ffi::{CStr, CString, c_char, c_int};

    #[repr(C)]
    pub struct Result_ {
        pub status: c_int,
        pub headers: *mut c_char,
        pub body: *mut u8,
        pub body_len: usize,
        pub handle: *mut std::ffi::c_void,
        pub error: *mut c_char,
    }

    unsafe extern "C" {
        fn hn_send(method: *const c_char, url: *const c_char, hdrs: *const c_char, body: *const u8, blen: usize, timeout_s: c_int, max_body: usize, proxy_port: c_int, out: *mut Result_);
        fn hn_free(r: *mut Result_);
        fn hn_reset_sessions();
    }

    pub fn reset_sessions() {
        unsafe { hn_reset_sessions() };
    }

    unsafe extern "C" {
        fn hn_stream_open(url: *const c_char, hdrs: *const c_char, timeout_s: c_int, limit: u64, proxy_port: c_int, out: *mut Result_) -> *mut std::ffi::c_void;
        fn hn_stream_read(handle: *mut std::ffi::c_void, dst: *mut u8, cap: usize, error: *mut *mut c_char) -> isize;
        fn hn_stream_close(handle: *mut std::ffi::c_void);
        fn hn_stream_error_free(error: *mut c_char);
    }

    struct Stream(*mut std::ffi::c_void);
    impl std::io::Read for Stream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let mut error = std::ptr::null_mut();
            // The handle remains owned until Drop; the native side copies into this slice.
            let n = unsafe { hn_stream_read(self.0, buf.as_mut_ptr(), buf.len(), &mut error) };
            if n < 0 {
                let message = if error.is_null() { "the video broke off".into() } else { unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned() };
                unsafe { hn_stream_error_free(error) };
                return Err(std::io::Error::other(message));
            }
            Ok(n as usize)
        }
    }
    impl Drop for Stream {
        fn drop(&mut self) { unsafe { hn_stream_close(self.0) }; }
    }

    pub fn open(url: &str, headers: &str, limit: u64, proxy_port: i32) -> Result<crate::download_net::Response, String> {
        let url = CString::new(url).map_err(|_| "bad address")?;
        let headers = CString::new(headers).map_err(|_| "bad request")?;
        let mut out = Result_ { status: 0, headers: std::ptr::null_mut(), body: std::ptr::null_mut(), body_len: 0, handle: std::ptr::null_mut(), error: std::ptr::null_mut() };
        let handle = unsafe { hn_stream_open(url.as_ptr(), headers.as_ptr(), 60, limit, proxy_port, &mut out) };
        let result = if handle.is_null() {
            Err(if out.error.is_null() { "no answer".into() } else { unsafe { CStr::from_ptr(out.error) }.to_string_lossy().into_owned() })
        } else {
            let text = if out.headers.is_null() { String::new() } else { unsafe { CStr::from_ptr(out.headers) }.to_string_lossy().into_owned() };
            Ok(crate::download_net::Response { status: out.status as u16, headers: super::split_headers(&text), body: Box::new(Stream(handle)) })
        };
        unsafe { hn_free(&mut out) };
        result
    }

    pub fn send(method: &str, url: &str, hdrs: &str, body: &[u8], timeout_s: i32, max_body: usize, proxy_port: i32) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
        let (Ok(m), Ok(u), Ok(h)) = (CString::new(method.replace('\0', "")), CString::new(url.replace('\0', "")), CString::new(hdrs.replace('\0', ""))) else { return Err("bad request".into()) };
        let mut out = Result_ { status: 0, headers: std::ptr::null_mut(), body: std::ptr::null_mut(), body_len: 0, handle: std::ptr::null_mut(), error: std::ptr::null_mut() };
        // Safety: valid strings; the result's buffers are freed by hn_free below.
        unsafe { hn_send(m.as_ptr(), u.as_ptr(), h.as_ptr(), body.as_ptr(), body.len(), timeout_s, max_body, proxy_port, &mut out) };
        let r = if !out.error.is_null() {
            Err(unsafe { CStr::from_ptr(out.error) }.to_string_lossy().into_owned())
        } else {
            let text = if out.headers.is_null() { String::new() } else { unsafe { CStr::from_ptr(out.headers) }.to_string_lossy().into_owned() };
            let body = if out.body.is_null() { Vec::new() } else { unsafe { std::slice::from_raw_parts(out.body, out.body_len) }.to_vec() };
            Ok((out.status as u16, super::split_headers(&text), body))
        };
        unsafe { hn_free(&mut out) };
        r
    }
}

/// Splits the "name\nvalue\n" pairs the native side wrote. The system joins several `Set-Cookie` lines into one
/// comma-separated value; they are cut apart again here (a comma inside an `Expires` date is not a cut).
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

/// "a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT; Path=/, b=2; Path=/" -> two cookies.
pub fn split_set_cookie(joined: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0;
    let b = joined.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if c != b',' {
            continue;
        }
        let rest = joined[i + 1..].trim_start();
        let before = joined[start..i].to_ascii_lowercase();
        // A comma that belongs to a date: the text before it ends in "expires=<weekday>".
        let in_date = before.rsplit(';').next().is_some_and(|last| {
            let l = last.trim();
            l.strip_prefix("expires=").is_some_and(|d| d.len() <= 9 && !d.contains(' '))
        });
        // A new cookie starts with name=value before any space or semicolon.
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

/// Resets pooled iOS `NSURLSession` instances after returning from background suspension so
/// zombie kernel-reclaimed TCP connections unblock immediately instead of hanging.
pub fn reset_sessions() {
    #[cfg(target_os = "ios")]
    ffi::reset_sessions();
}

/// Per-attempt timeout and total wall-clock budget (across direct + SecureDNS fallback retries)
/// so a single network call never exceeds `feed_with_limit(20s)` and abandons a healthy JSC VM.
const TIMEOUT_S: i32 = 16;
const TOTAL_BUDGET_S: i32 = 18;
const MAX_BODY: usize = 48 << 20;

/// Whether `url` should ever be routed through our HTTPS CONNECT lookup proxy.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) fn should_proxy_url(url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    let Some(host) = holo_ext_js::jar::host_of(url) else {
        return false;
    };
    !matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

/// Whether an error string looks like a stale/dead local CONNECT proxy or interrupted connection.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) fn looks_like_proxy_failure(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    const PATS: &[&str] = &[
        "proxy",
        "310",
        "307",
        "308",
        "-1004",
        "-1005",
        "cannot connect",
        "could not connect",
        "connection refused",
        "connection lost",
        "no answer",
    ];
    PATS.iter().any(|p| low.contains(p))
}

/// Runs a native iOS HTTP request according to the `holo_securedns` mode:
/// - `Mode::Off`: always direct (`proxy = 0`).
/// - `Mode::Fallback`: try direct first so healthy connections never touch the loopback proxy; on
///   failure for an external HTTPS host, distrust the system DNS answer for that host and retry via
///   the loopback proxy (recreating the proxy once if the proxy port itself appears stale).
/// - `Mode::Always`: route external HTTPS through the proxy immediately (and recreate once if stale).
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) fn send_with_mode<T, F, P, R, D>(
    url: &str,
    mode: holo_securedns::Mode,
    proxy_port: P,
    reset_proxy: R,
    distrust: D,
    mut attempt: F,
) -> Result<T, String>
where
    F: FnMut(i32) -> Result<T, String>,
    P: Fn() -> i32,
    R: Fn(),
    D: Fn(&str),
{
    if mode == holo_securedns::Mode::Off || !should_proxy_url(url) {
        return attempt(0);
    }
    if mode == holo_securedns::Mode::Fallback {
        match attempt(0) {
            Ok(v) => return Ok(v),
            Err(first_err) => {
                // Intentional session cancellation after OS suspension: don't cascade into proxy retries.
                let low = first_err.to_ascii_lowercase();
                if low.contains("-999") || low.contains("cancelled") || low.contains("canceled") {
                    return Err(first_err);
                }
                if let Some(host) = holo_ext_js::jar::host_of(url) {
                    distrust(&host);
                }
                let port = proxy_port();
                if port <= 0 {
                    return Err(first_err);
                }
                return match attempt(port) {
                    Ok(v) => Ok(v),
                    Err(e) if looks_like_proxy_failure(&e) => {
                        reset_proxy();
                        let fresh = proxy_port();
                        if fresh > 0 && fresh != port {
                            attempt(fresh)
                        } else {
                            Err(e)
                        }
                    }
                    Err(e) => Err(e),
                };
            }
        }
    }
    // Mode::Always
    let port = proxy_port();
    if port <= 0 {
        return attempt(0);
    }
    match attempt(port) {
        Ok(v) => Ok(v),
        Err(e) if looks_like_proxy_failure(&e) => {
            reset_proxy();
            let fresh = proxy_port();
            if fresh > 0 && fresh != port {
                attempt(fresh)
            } else {
                Err(e)
            }
        }
        Err(e) => Err(e),
    }
}

pub struct Native {
    /// The loopback lookup proxy's port when the secure lookup is on; 0 for the system's lookup.
    pub proxy_port: fn() -> i32,
}

impl Net for Native {
    fn send(&self, req: &Request) -> Result<Response, String> {
        let host = holo_ext_js::jar::host_of(&req.url).unwrap_or_else(|| "the site".into());
        // Let NSURLSession negotiate gzip/deflate/br and decompress transparently except on Range requests.
        let mut hdrs = String::new();
        let mut has_range = false;
        for (k, v) in &req.headers {
            let kl = k.to_ascii_lowercase();
            if kl == "content-length" || kl == "host" || kl == "connection" || kl == "accept-encoding" {
                continue;
            }
            if kl == "range" {
                has_range = true;
            }
            hdrs.push_str(&format!("{}\n{}\n", k.replace(['\r', '\n'], " "), v.replace(['\r', '\n'], " ")));
        }
        if has_range {
            hdrs.push_str("Accept-Encoding\nidentity\n");
        }
        let sent_ms = holo_ext_js::net::now_ms();
        #[cfg(target_os = "ios")]
        {
            let started = std::time::Instant::now();
            let mut tries = 0usize;
            let (status, mut headers, body) = send_with_mode(
                &req.url,
                holo_securedns::mode(),
                self.proxy_port,
                crate::web::ensure_lookup_proxy_alive,
                |h| {
                    holo_securedns::shared().distrust(h);
                },
                |port| {
                    let elapsed_s = started.elapsed().as_secs() as i32;
                    let rem_s = TOTAL_BUDGET_S.saturating_sub(elapsed_s);
                    if tries > 0 && rem_s < 3 {
                        return Err(format!("couldn't reach {host}: timed out"));
                    }
                    tries += 1;
                    let per_try = rem_s.clamp(2, TIMEOUT_S);
                    ffi::send(&req.method, &req.url, &hdrs, &req.body, per_try, MAX_BODY, port)
                        .map_err(|e| format!("couldn't reach {host}: {e}"))
                },
            )?;
            if !has_range
                && !req.method.eq_ignore_ascii_case("HEAD")
                && headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-encoding") && !v.trim().eq_ignore_ascii_case("identity"))
            {
                headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-encoding") && !k.eq_ignore_ascii_case("content-length"));
            }
            Ok(Response { status, reason: String::new(), headers, body, sent_ms, received_ms: holo_ext_js::net::now_ms() })
        }
        #[cfg(not(target_os = "ios"))]
        {
            let _ = (hdrs, sent_ms, TIMEOUT_S, MAX_BODY, &self.proxy_port, host);
            Err("the phone's own network stack is only on the phone".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn the_native_sides_header_lines_are_read_in_pairs() {
        assert_eq!(split_headers("Server\ncloudflare\nSet-Cookie\na=1, b=2\n"), vec![("Server".to_string(), "cloudflare".to_string()), ("Set-Cookie".to_string(), "a=1".to_string()), ("Set-Cookie".to_string(), "b=2".to_string())]);
        assert!(split_headers("").is_empty());
    }

    #[test]
    fn several_cookies_joined_by_the_system_are_kept_apart() {
        let joined = "a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT; Path=/, b=2; Path=/; Secure, c=3";
        assert_eq!(split_set_cookie(joined), vec!["a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT; Path=/", "b=2; Path=/; Secure", "c=3"]);
        let h = split_headers(&format!("Set-Cookie\n{joined}\nServer\nx\n"));
        assert_eq!(h.iter().filter(|(k, _)| k == "Set-Cookie").count(), 3);
        assert_eq!(split_set_cookie("only=1"), vec!["only=1"]);
        assert_eq!(split_set_cookie("x=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT"), vec!["x=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT"]);
    }

    #[test]
    fn fallback_mode_uses_direct_first_without_touching_proxy() {
        let proxy_calls = Rc::new(RefCell::new(0));
        let distrusted = Rc::new(RefCell::new(Vec::new()));
        let seen_ports = Rc::new(RefCell::new(Vec::new()));
        let pc = proxy_calls.clone();
        let dc = distrusted.clone();
        let sp = seen_ports.clone();
        let r = send_with_mode(
            "https://example.org/manga",
            holo_securedns::Mode::Fallback,
            || {
                *pc.borrow_mut() += 1;
                9001
            },
            || {},
            |h| dc.borrow_mut().push(h.to_string()),
            |port| {
                sp.borrow_mut().push(port);
                Ok("ok")
            },
        );
        assert_eq!(r, Ok("ok"));
        assert_eq!(*seen_ports.borrow(), vec![0]);
        assert_eq!(*proxy_calls.borrow(), 0);
        assert!(distrusted.borrow().is_empty());
    }

    #[test]
    fn fallback_mode_distrusts_host_and_retries_proxy_reset_on_stale_port() {
        let cur_port = Rc::new(RefCell::new(9001));
        let resets = Rc::new(RefCell::new(0));
        let distrusted = Rc::new(RefCell::new(Vec::new()));
        let attempts = Rc::new(RefCell::new(Vec::new()));
        let cp = cur_port.clone();
        let cp2 = cur_port.clone();
        let rs = resets.clone();
        let dc = distrusted.clone();
        let at = attempts.clone();
        let r = send_with_mode(
            "https://blocked.example/list",
            holo_securedns::Mode::Fallback,
            || *cp.borrow(),
            || {
                *rs.borrow_mut() += 1;
                *cp2.borrow_mut() = 9002;
            },
            |h| dc.borrow_mut().push(h.to_string()),
            |port| {
                at.borrow_mut().push(port);
                match port {
                    0 => Err("couldn't reach blocked.example: NSURLErrorDomain -1004: Could not connect to the server.".into()),
                    9001 => Err("couldn't reach blocked.example: kCFErrorDomainCFNetwork 310: There was a problem communicating with the secure web proxy server (HTTPS).".into()),
                    9002 => Ok("recovered"),
                    _ => Err("unexpected".into()),
                }
            },
        );
        assert_eq!(r, Ok("recovered"));
        assert_eq!(*attempts.borrow(), vec![0, 9001, 9002]);
        assert_eq!(distrusted.borrow().as_slice(), ["blocked.example"]);
        assert_eq!(*resets.borrow(), 1);
    }

    #[test]
    fn always_mode_resets_dead_proxy_and_skips_http_or_loopback() {
        let cur_port = Rc::new(RefCell::new(9010));
        let resets = Rc::new(RefCell::new(0));
        let attempts = Rc::new(RefCell::new(Vec::new()));
        let cp = cur_port.clone();
        let cp2 = cur_port.clone();
        let rs = resets.clone();
        let at = attempts.clone();
        let r = send_with_mode(
            "https://site.example/page",
            holo_securedns::Mode::Always,
            || *cp.borrow(),
            || {
                *rs.borrow_mut() += 1;
                *cp2.borrow_mut() = 9011;
            },
            |_| {},
            |port| {
                at.borrow_mut().push(port);
                if port == 9010 {
                    Err("NSURLErrorDomain -1004: Could not connect to the server.".into())
                } else {
                    Ok("ok")
                }
            },
        );
        assert_eq!(r, Ok("ok"));
        assert_eq!(*attempts.borrow(), vec![9010, 9011]);
        assert_eq!(*resets.borrow(), 1);

        // Plain HTTP and loopback URLs never route through proxy even in Always mode.
        for direct_url in ["http://site.example/ch1", "https://127.0.0.1:8765/index.json", "https://localhost:8080/a"] {
            let mut ports = Vec::new();
            let res = send_with_mode(
                direct_url,
                holo_securedns::Mode::Always,
                || 9999,
                || panic!("reset should not run for {direct_url}"),
                |_| panic!("distrust should not run for {direct_url}"),
                |p| {
                    ports.push(p);
                    Ok(())
                },
            );
            assert_eq!(res, Ok(()));
            assert_eq!(ports, vec![0], "unexpected proxy port for {direct_url}");
        }
    }
}

impl crate::download_net::Client for Native {
    fn open(&self, req: &Request, limit: u64) -> Result<crate::download_net::Response, String> {
        let mut headers = String::new();
        let mut has_range = false;
        for (k, v) in &req.headers {
            if ["content-length", "host", "connection", "accept-encoding"].iter().any(|n| k.eq_ignore_ascii_case(n)) { continue; }
            if k.eq_ignore_ascii_case("range") {
                has_range = true;
            }
            headers.push_str(&format!("{}\n{}\n", k.replace(['\r', '\n', '\0'], " "), v.replace(['\r', '\n', '\0'], " ")));
        }
        if has_range {
            headers.push_str("Accept-Encoding\nidentity\n");
        }
        #[cfg(target_os = "ios")]
        {
            let mut resp = send_with_mode(
                &req.url,
                holo_securedns::mode(),
                self.proxy_port,
                crate::web::ensure_lookup_proxy_alive,
                |h| {
                    holo_securedns::shared().distrust(h);
                },
                |port| ffi::open(&req.url, &headers, limit, port),
            )?;
            if !has_range
                && resp.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-encoding") && !v.trim().eq_ignore_ascii_case("identity"))
            {
                resp.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-encoding") && !k.eq_ignore_ascii_case("content-length"));
            }
            Ok(resp)
        }
        #[cfg(not(target_os = "ios"))]
        { let _ = (headers, limit); Err("the phone's own network stack is only on the phone".into()) }
    }
}
