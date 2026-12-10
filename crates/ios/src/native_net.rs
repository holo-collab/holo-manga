//! The phone's own network stack for an extension's request (`csrc/nativenet.m`, NSURLSession). Used by
//! `holo_ext_wasm::jar::RoutedNet` for a site the person has passed a browser check for.

use holo_ext_wasm::net::{Net, Request, Response};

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

/// What the extension is allowed to ask for from the phone's own client, as from the default one.
const TIMEOUT_S: i32 = 30;
const MAX_BODY: usize = 48 << 20;

pub struct Native {
    /// The loopback lookup proxy's port when the secure lookup is on; 0 for the system's lookup.
    pub proxy_port: fn() -> i32,
}

impl Net for Native {
    fn send(&self, req: &Request) -> Result<Response, String> {
        let host = holo_ext_wasm::jar::host_of(&req.url).unwrap_or_else(|| "the site".into());
        // As the default client: identity encoding (the module undoes compression itself), no length/host/connection lines.
        let mut hdrs = String::new();
        let mut asked = false;
        for (k, v) in &req.headers {
            let kl = k.to_ascii_lowercase();
            if kl == "content-length" || kl == "host" || kl == "connection" {
                continue;
            }
            if kl == "accept-encoding" {
                asked = true;
                continue;
            }
            hdrs.push_str(&format!("{}\n{}\n", k.replace(['\r', '\n'], " "), v.replace(['\r', '\n'], " ")));
        }
        let _ = asked;
        hdrs.push_str("Accept-Encoding\nidentity\n");
        let sent_ms = holo_ext_wasm::net::now_ms();
        #[cfg(target_os = "ios")]
        {
            let (status, headers, body) = ffi::send(&req.method, &req.url, &hdrs, &req.body, TIMEOUT_S, MAX_BODY, (self.proxy_port)()).map_err(|e| format!("couldn't reach {host}: {e}"))?;
            Ok(Response { status, reason: String::new(), headers, body, sent_ms, received_ms: holo_ext_wasm::net::now_ms() })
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
}
