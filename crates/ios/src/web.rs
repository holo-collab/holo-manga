//! The app's own web view (`csrc/web.m`): the page of a source for signing in or passing a
//! browser check by hand. The person does it all in the view; when Done is pressed the view's
//! cookies for that site and its identity come back and are kept for the extension's requests
//! (`holo_ext_wasm::jar`). Nothing is solved or skipped here.

use holo_ext_wasm::jar::Cookie;

/// What the view hands back: the address it was opened on, its `User-Agent`, and the web store's cookies.
pub struct Closed {
    pub url: String,
    pub ua: String,
    pub cookies: Vec<Cookie>,
}

/// Reads what `hw_open`'s callback gave (JSON). None when it is not that.
pub fn read_closed(json: &str) -> Option<Closed> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let cookies = v["cookies"]
        .as_array()?
        .iter()
        .filter_map(|c| {
            Some(Cookie {
                domain: c["domain"].as_str()?.to_string(),
                path: c["path"].as_str().unwrap_or("/").to_string(),
                name: c["name"].as_str()?.to_string(),
                value: c["value"].as_str().unwrap_or("").to_string(),
                secure: c["secure"].as_bool().unwrap_or(false),
                expires_ms: c["expires_ms"].as_i64().unwrap_or(0),
            })
        })
        .collect();
    Some(Closed { url: v["url"].as_str()?.to_string(), ua: v["ua"].as_str().unwrap_or("").to_string(), cookies })
}

/// The page to show for a request of the shared app: a web address as it is, the licence page
/// (the phone app asks for its bundled copy by the name the Android build uses) from the app's own
/// folder. None for anything else.
pub fn page_for(url: &str, resources: &std::path::Path) -> Option<String> {
    if url.starts_with("https://") || url.starts_with("http://") {
        return Some(url.to_string());
    }
    let name = url.strip_prefix("file:///android_asset/")?;
    (!name.contains("..") && !name.contains('/')).then(|| resources.join(name).to_string_lossy().into_owned())
}

#[cfg(target_os = "ios")]
mod show {
    use std::ffi::{CStr, CString, c_char, c_int};

    unsafe extern "C" {
        fn hw_open(url: *const c_char, title: *const c_char, done: extern "C" fn(*const c_char)) -> c_int;
    }

    extern "C" fn done(json: *const c_char) {
        let s = if json.is_null() { String::new() } else { unsafe { CStr::from_ptr(json) }.to_string_lossy().into_owned() };
        crate::uikit::post(crate::uikit::Ev::WebClosed(s));
        crate::uikit::wake();
    }

    /// Shows the page; false when it cannot (another view is open).
    pub fn open(url: &str, title: &str) -> bool {
        let (Ok(u), Ok(t)) = (CString::new(url.replace('\0', "")), CString::new(title.replace('\0', ""))) else { return false };
        // Safety: called on the main thread with valid strings; the callback is a plain function.
        unsafe { hw_open(u.as_ptr(), t.as_ptr(), done) != 0 }
    }
}

#[cfg(target_os = "ios")]
pub use show::open;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_views_answer_is_read_with_its_cookies() {
        let c = read_closed(r#"{"url":"https://s.example/","ua":"Mozilla/5.0 X","cookies":[{"domain":".s.example","path":"/","name":"cf","value":"1","secure":true,"expires_ms":0},{"name":"no domain"}]}"#).unwrap();
        assert_eq!((c.url.as_str(), c.ua.as_str(), c.cookies.len()), ("https://s.example/", "Mozilla/5.0 X", 1), "a cookie without a domain is left out");
        assert!(c.cookies[0].secure);
        assert!(read_closed("").is_none() && read_closed("{}").is_none());
    }

    #[test]
    fn only_web_addresses_and_the_bundled_licence_page_are_shown() {
        let r = std::path::Path::new("/app/res");
        assert_eq!(page_for("https://s.example/x", r).unwrap(), "https://s.example/x");
        assert_eq!(page_for("file:///android_asset/licenses.html", r).unwrap(), "/app/res/licenses.html");
        for bad in ["file:///etc/passwd", "file:///android_asset/../x", "file:///android_asset/a/b.html", "javascript:alert(1)", "holomanga://x", ""] {
            assert!(page_for(bad, r).is_none(), "{bad}");
        }
    }
}
