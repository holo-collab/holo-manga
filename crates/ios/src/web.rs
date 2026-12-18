//! The app's own web view (`csrc/web.m`): the page of a source for signing in or passing a
//! browser check by hand. The person does it all in the view; when Done is pressed the view's
//! cookies for that site and its identity come back and are kept for the extension's requests
//! (`holo_ext_js::jar`). Nothing is solved or skipped here.

use holo_ext_js::jar::Cookie;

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

/// Import the visible web view's result before releasing a pending site request.
pub fn handover(closed: Closed, jar: &holo_ext_js::jar::Jar, state: &mut manga_core::ui::AppState) -> Result<bool, &'static str> {
    if closed.ua.trim().is_empty() {
        state.browser_check_open_failed();
        return Err("Couldn't read the web view identity. Open the site again");
    }
    let _names: Vec<String> = closed.cookies.iter().map(|c| format!("{}@{}", c.name, c.domain)).collect();
    jar.replace_for_site(&closed.url, &closed.ua, closed.cookies);
    log::info!("web view: site cookies and browser identity imported");
    Ok(state.on_browser_check_done(&closed.url))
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

static PROXY: std::sync::Mutex<Option<holo_securedns::ProxyHandle>> = std::sync::Mutex::new(None);

/// Probes whether the loopback listener at `port` is still accepting connections (iOS can
/// silently reclaim listening sockets while suspended in the background).
fn probe_proxy_alive(port: u16) -> bool {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(80)).is_ok()
}

/// The loopback port of the lookup proxy (rebound automatically only if the kernel reclaimed the
/// socket while backgrounded) when the secure lookup setting is not Off; 0 otherwise or when it
/// cannot start. Keeping the same live port across foreground resumes avoids breaking
/// `WKWebsiteDataStore.defaultDataStore.proxyConfigurations` in WebKit's Networking Process.
pub fn lookup_proxy_port() -> i32 {
    if holo_securedns::mode() == holo_securedns::Mode::Off || std::env::args().any(|a| a == "--no-web-proxy") {
        return 0;
    }
    let mut slot = PROXY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref h) = *slot {
        if h.is_alive() && probe_proxy_alive(h.port()) {
            return h.port() as i32;
        }
        log::info!("lookup proxy port {} reclaimed by iOS; rebinding", h.port());
    }
    if let Some(old) = slot.take() {
        old.shutdown();
    }
    match holo_securedns::start_managed_proxy() {
        Ok(h) => {
            let p = h.port() as i32;
            *slot = Some(h);
            p
        }
        Err(e) => {
            log::warn!("lookup proxy did not start: {e}");
            *slot = None;
            0
        }
    }
}

/// Checks the loopback proxy after returning from background, rebinding ONLY if iOS reclaimed
/// the listening socket (never yanking a live proxy out from under WKWebView).
pub fn ensure_lookup_proxy_alive() {
    if holo_securedns::mode() == holo_securedns::Mode::Off || std::env::args().any(|a| a == "--no-web-proxy") {
        return;
    }
    let mut slot = PROXY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref h) = *slot {
        if h.is_alive() && probe_proxy_alive(h.port()) {
            return;
        }
        log::info!("lookup proxy port {} dead after background; restarting", h.port());
        if let Some(old) = slot.take() {
            old.shutdown();
        }
        if let Ok(fresh) = holo_securedns::start_managed_proxy() {
            *slot = Some(fresh);
        }
    }
}

#[cfg(target_os = "ios")]
mod show {
    use std::ffi::{CStr, CString, c_char, c_int};

    unsafe extern "C" {
        fn hw_open(url: *const c_char, title: *const c_char, messages: *const c_char, proxy_port: c_int, done: extern "C" fn(*const c_char)) -> c_int;
        fn hw_set_log(cb: extern "C" fn(*const c_char));
    }

    extern "C" fn said(line: *const c_char) {
        if !line.is_null() {
            log::info!("{}", unsafe { CStr::from_ptr(line) }.to_string_lossy());
        }
    }

    fn proxy_port() -> c_int {
        super::lookup_proxy_port()
    }

    extern "C" fn done(json: *const c_char) {
        let s = if json.is_null() { String::new() } else { unsafe { CStr::from_ptr(json) }.to_string_lossy().into_owned() };
        crate::uikit::post(crate::uikit::Ev::WebClosed(s));
        crate::uikit::wake();
    }

    /// Shows the page; false when it cannot (another view is open).
    pub fn open(url: &str, title: &str, language: &str) -> bool {
        let messages = CString::new(manga_core::i18n::native_messages(language)).expect("JSON escapes NUL");
        let (Ok(u), Ok(t)) = (CString::new(url.replace('\0', "")), CString::new(title.replace('\0', ""))) else { return false };
        // Safety: called on the main thread with valid strings; the callback is a plain function.
        unsafe {
            hw_set_log(said);
            hw_open(u.as_ptr(), t.as_ptr(), messages.as_ptr(), proxy_port(), done) != 0
        }
    }
}

#[cfg(target_os = "ios")]
pub use show::open;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_imports_cookies_and_identity_before_releasing_one_retry() {
        use manga_core::{db::MangaDb, model::SourceInfo, ui::{AppCmd, AppState, Screen}};
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        st.converted_extensions = true;
        st.screen = Screen::SourceBrowse;
        st.active_source = Some(SourceInfo { id: 9, ..Default::default() });
        let error = holo_ext_js::challenge::Failure::BrowserChallenge { url: "https://site.example/list".into() }.wire();
        st.on_source_feed_loaded(9, 1, vec![], false, Some(error), &db);
        st.open_browser_check();
        st.take_cmds();
        let jar = holo_ext_js::jar::Jar::new(None);
        let json = r#"{"url":"https://site.example/list","ua":"WebView/earned","cookies":[{"domain":"site.example","path":"/","name":"clearance","value":"earned","secure":true,"expires_ms":5000},{"domain":"other.example","path":"/","name":"private","value":"other"}]}"#;
        assert!(handover(read_closed(json).unwrap(), &jar, &mut st).unwrap());
        assert!(matches!(st.take_cmds().as_slice(), [AppCmd::FetchSourceFeed { source_id: 9, .. }]));
        let mut headers = vec![("User-Agent".into(), "Extension/old".into())];
        assert!(jar.apply("https://site.example/list", &mut headers, 1000));
        assert!(headers.contains(&("User-Agent".into(), "WebView/earned".into())));
        assert!(headers.contains(&("Cookie".into(), "clearance=earned".into())));
        assert!(!handover(read_closed(json).unwrap(), &jar, &mut st).unwrap());
        assert!(st.take_cmds().is_empty(), "Done cannot retry twice");
        let mut expired = vec![];
        assert!(!jar.apply("https://site.example/list", &mut expired, 5000));
        assert!(expired.is_empty(), "expired cookies stop pinning the browser identity");
        assert!(handover(read_closed(r#"{"url":"https://site.example/list","ua":"","cookies":[]}"#).unwrap(), &jar, &mut st).is_err());
    }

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
