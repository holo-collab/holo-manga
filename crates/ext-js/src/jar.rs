//! Cookies the person earned in the app's own web view (a sign-in, a site's browser check) and
//! the identity of that web view, handed to the extension's requests.
//!
//! The extension builds its requests itself, with the cookies of its own jar. Cookies a person got
//! by passing a check or signing in inside the app's web view live in the system's web store, a
//! different place. When the web view closes, the app copies that site's cookies here; every
//! later request for the site (list, details, pages, covers) carries them, merged into the
//! `Cookie` line the extension made, and takes the web view's `User-Agent` (a check's cookie is
//! only good for the browser that passed it). Nothing here solves or skips a check: the person
//! passed it, in the view, and this only keeps what that gave.

use crate::net::{Net, Request, Response};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// One cookie as the web store held it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cookie {
    /// The store's domain: a leading dot means the site and every address under it, none means that address only.
    pub domain: String,
    pub path: String,
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub secure: bool,
    /// When it expires, in milliseconds since 1970; 0 for one that lasts while the app is open.
    #[serde(default)]
    pub expires_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Group {
    /// The address the web view was opened on.
    site: String,
    /// The web view's own `User-Agent`.
    ua: String,
    cookies: Vec<Cookie>,
}

/// The cookies and identities kept, one group per site the person opened, plus in-memory
/// session/bot cookies (`Set-Cookie`) learned automatically across HTTP responses.
pub struct Jar {
    groups: Mutex<Vec<Group>>,
    runtime: Mutex<Vec<Cookie>>,
    file: Option<PathBuf>,
}

const MAX_RUNTIME_COOKIES: usize = 512;

/// The address's host, in lower case, without port or sign-in part.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let auth = rest.split(['/', '?', '#']).next()?;
    let host = auth.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

fn path_of(url: &str) -> String {
    let rest = url.split_once("://").map_or("", |p| p.1);
    let p = rest.find(['/', '?', '#']).map_or("", |i| &rest[i..]);
    let p = p.split(['?', '#']).next().unwrap_or("");
    if p.is_empty() { "/".into() } else { p.to_string() }
}

fn domain_matches(cookie_domain: &str, host: &str) -> bool {
    match cookie_domain.strip_prefix('.') {
        Some(d) => host == d || host.ends_with(&format!(".{d}")),
        None => host == cookie_domain,
    }
}

fn path_matches(cookie_path: &str, path: &str) -> bool {
    let c = if cookie_path.is_empty() { "/" } else { cookie_path };
    path == c || (path.starts_with(c) && (c.ends_with('/') || path[c.len()..].starts_with('/')))
}

/// Whether a cookie of the web store belongs to the site the view was opened on (the site itself,
/// its parent domain, or a part of it): the store holds every site the person ever opened.
fn belongs_to(c: &Cookie, site_host: &str) -> bool {
    let d = c.domain.trim_start_matches('.').to_ascii_lowercase();
    site_host == d || site_host.ends_with(&format!(".{d}")) || d.ends_with(&format!(".{site_host}"))
}

/// Parses one HTTP `Set-Cookie` header value into `(Cookie, should_delete)` when valid for `req_host`.
fn parse_set_cookie(raw: &str, req_host: &str, now_ms: i64) -> Option<(Cookie, bool)> {
    let mut parts = raw.split(';');
    let first = parts.next()?.trim();
    let (name, value) = first.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let value = value.trim();
    let mut domain = req_host.to_ascii_lowercase();
    let mut path = "/".to_string();
    let mut secure = false;
    let mut expires_ms: i64 = 0;
    let mut delete = false;

    for attr in parts {
        let attr = attr.trim();
        if attr.is_empty() {
            continue;
        }
        if let Some((k, v)) = attr.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            if k.eq_ignore_ascii_case("domain") {
                let d = v.trim_start_matches('.').to_ascii_lowercase();
                if d.is_empty() || !d.contains('.') {
                    return None;
                }
                if req_host == d || req_host.ends_with(&format!(".{d}")) {
                    domain = format!(".{d}");
                } else {
                    // Reject cross-site cookie injection.
                    return None;
                }
            } else if k.eq_ignore_ascii_case("path") && v.starts_with('/') {
                path = v.to_string();
            } else if k.eq_ignore_ascii_case("max-age") {
                if let Ok(secs) = v.parse::<i64>() {
                    if secs <= 0 {
                        delete = true;
                    } else {
                        expires_ms = now_ms.saturating_add(secs.saturating_mul(1000));
                    }
                }
            }
        } else if attr.eq_ignore_ascii_case("secure") {
            secure = true;
        }
    }

    Some((
        Cookie {
            domain,
            path,
            name: name.to_string(),
            value: value.to_string(),
            secure,
            expires_ms,
        },
        delete,
    ))
}

impl Jar {
    pub fn new(file: Option<PathBuf>) -> Jar {
        let groups = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice::<Vec<Group>>(&b).ok())
            .unwrap_or_default();
        Jar { groups: Mutex::new(groups), runtime: Mutex::new(Vec::new()), file }
    }

    fn save(&self, groups: &[Group]) {
        let Some(f) = &self.file else { return };
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let part = f.with_extension("part");
        if let Ok(b) = serde_json::to_vec(groups)
            && std::fs::write(&part, b).is_ok()
        {
            let _ = std::fs::rename(&part, f);
        }
    }

    /// The web view opened on `site_url` closed: what it holds for that site replaces what was kept.
    /// Nothing at all for the site (the person signed out) clears it.
    pub fn replace_for_site(&self, site_url: &str, ua: &str, store: Vec<Cookie>) {
        let Some(host) = host_of(site_url) else { return };
        {
            let mut rt = self.runtime.lock().unwrap();
            rt.retain(|c| !belongs_to(c, &host));
        }
        let mut g = self.groups.lock().unwrap();
        g.retain(|x| host_of(&x.site).as_deref() != Some(host.as_str()));
        let mine: Vec<Cookie> = store.into_iter().filter(|c| !c.name.is_empty() && belongs_to(c, &host)).collect();
        if !mine.is_empty() {
            g.push(Group { site: site_url.to_string(), ua: ua.to_string(), cookies: mine });
        }
        self.save(&g);
    }

    /// Absorbs `Set-Cookie` headers from an HTTP response into the in-memory runtime cookie store
    /// so session, CSRF, and bot-management cookies (e.g. `__cf_bm`) carry across subsequent
    /// extension, image, and video-relay requests without overwriting WebView passes or UAs.
    pub fn absorb_set_cookies(&self, url: &str, resp_headers: &[(String, String)], now_ms: i64) {
        let Some(req_host) = host_of(url) else { return };
        let mut parsed: Vec<(Cookie, bool)> = Vec::new();
        for (k, v) in resp_headers {
            if !k.eq_ignore_ascii_case("set-cookie") {
                continue;
            }
            if let Some(entry) = parse_set_cookie(v, &req_host, now_ms) {
                parsed.push(entry);
            }
        }
        if parsed.is_empty() {
            return;
        }
        let mut rt = self.runtime.lock().unwrap();
        rt.retain(|c| c.expires_ms == 0 || c.expires_ms > now_ms);
        for (cookie, delete) in parsed {
            rt.retain(|c| {
                !(c.name == cookie.name
                    && c.domain.eq_ignore_ascii_case(&cookie.domain)
                    && c.path == cookie.path)
            });
            if !delete {
                rt.push(cookie);
            }
        }
        if rt.len() > MAX_RUNTIME_COOKIES {
            let excess = rt.len() - MAX_RUNTIME_COOKIES;
            rt.drain(0..excess);
        }
    }

    /// Adds what is kept for `url` to the request's headers: its cookies merged into the `Cookie`
    /// line (a cookie of the same name replaces the extension's: the person just earned it), and
    /// the web view's `User-Agent`. Returns whether anything was added.
    pub fn apply(&self, url: &str, headers: &mut Vec<(String, String)>, now_ms: i64) -> bool {
        let (Some(host), https) = (host_of(url), url.starts_with("https://")) else { return false };
        let path = path_of(url);
        let mut add: Vec<(String, String)> = Vec::new();
        {
            let rt = self.runtime.lock().unwrap();
            for c in rt.iter() {
                let alive = c.expires_ms == 0 || c.expires_ms > now_ms;
                if alive && (https || !c.secure) && domain_matches(&c.domain, &host) && path_matches(&c.path, &path) {
                    add.push((c.name.clone(), c.value.clone()));
                }
            }
        }
        let g = self.groups.lock().unwrap();
        let mut ua: Option<String> = None;
        for grp in g.iter() {
            let mut used = false;
            for c in &grp.cookies {
                let alive = c.expires_ms == 0 || c.expires_ms > now_ms;
                if alive && (https || !c.secure) && domain_matches(&c.domain, &host) && path_matches(&c.path, &path) {
                    add.push((c.name.clone(), c.value.clone()));
                    used = true;
                }
            }
            if used && !grp.ua.is_empty() {
                ua = Some(grp.ua.clone());
            }
        }
        drop(g);
        if add.is_empty() {
            return false;
        }
        let existing = headers.iter().position(|(k, _)| k.eq_ignore_ascii_case("cookie"));
        let mut pairs: Vec<(String, String)> = existing
            .map(|i| headers[i].1.split(';').filter_map(|p| p.trim().split_once('=')).map(|(a, b)| (a.to_string(), b.to_string())).collect())
            .unwrap_or_default();
        for (n, v) in add {
            match pairs.iter_mut().find(|(a, _)| a == &n) {
                Some(p) => p.1 = v,
                None => pairs.push((n, v)),
            }
        }
        let line = pairs.iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>().join("; ");
        match existing {
            Some(i) => headers[i].1 = line,
            None => headers.push(("Cookie".into(), line)),
        }
        if let Some(ua) = ua {
            match headers.iter().position(|(k, _)| k.eq_ignore_ascii_case("user-agent")) {
                Some(i) => headers[i].1 = ua,
                None => headers.push(("User-Agent".into(), ua)),
            }
        }
        true
    }

    /// How many sites have something kept (for the log, never the values).
    /// Every kept cookie that names a bare domain becomes one for the site and the addresses
    /// under it. The desktop's web view always writes cookies with a Domain attribute, which
    /// means the whole site, but builds before this one kept them for the one address. Returns
    /// how many were widened.
    pub fn widen_bare_domains(&self) -> usize {
        let mut g = self.groups.lock().unwrap();
        let mut n = 0;
        for c in g.iter_mut().flat_map(|grp| grp.cookies.iter_mut()) {
            if !c.domain.is_empty() && !c.domain.starts_with('.') {
                c.domain = format!(".{}", c.domain);
                n += 1;
            }
        }
        if n > 0 {
            self.save(&g);
        }
        n
    }

    pub fn sites(&self) -> usize {
        self.groups.lock().unwrap().len()
    }
}

/// The extension's web requests with the person's cookies added.
/// With a pass for the site in hand (`cf_clearance` sent), a 403 or 503 that is not a browser
/// check is the site refusing that address (a rule, a page gone). Some extensions treat any
/// Cloudflare refusal as a check and ask for a web view, which the app shows as its card; after
/// the person has passed, that only loops. Without the Cloudflare marks the extension sees a
/// plain refusal and takes its own way round (AnimePahe looks the title up again).
fn plain_refusal_after_pass(url: &str, sent: &[(String, String)], out: &mut Result<Response, String>) {
    let Ok(resp) = out.as_mut() else { return };
    if !matches!(resp.status, 403 | 503) { return; }
    let has_pass = sent.iter().any(|(k, v)| k.eq_ignore_ascii_case("cookie") && v.split(';').any(|p| p.trim().starts_with("cf_clearance=")));
    if !has_pass || crate::challenge::detect(url, resp).is_some() { return; }
    resp.headers.retain(|(k, v)| !(k.eq_ignore_ascii_case("cf-ray") || (k.eq_ignore_ascii_case("server") && v.to_ascii_lowercase().starts_with("cloudflare"))));
    log::info!("site request {}: refused even with the kept pass; passed on as a plain refusal", host_of(url).unwrap_or_default());
}

pub struct JarNet<N> {
    pub inner: N,
    pub jar: Arc<Jar>,
}

impl<N: Net> Net for JarNet<N> {
    fn send(&self, req: &Request) -> Result<Response, String> {
        let mut r = req.clone();
        let now = crate::net::now_ms();
        let added = self.jar.apply(&req.url, &mut r.headers, now);
        let mut out = self.inner.send(&r);
        if let Ok(ref resp) = out {
            self.jar.absorb_set_cookies(&req.url, &resp.headers, now);
        }
        plain_refusal_after_pass(&req.url, &r.headers, &mut out);
        if log::log_enabled!(log::Level::Debug) {
            if added {
                // Names only, never values.
                let names: Vec<String> = r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("cookie")).map(|(_, v)| v.split(';').filter_map(|p| p.trim().split_once('=').map(|(n, _)| n.to_string())).collect()).unwrap_or_default();
                let what = out.as_ref().map_or("failed".to_string(), |x| {
                    if x.status == 403 || x.status == 503 {
                        let h = |n: &str| x.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.clone()).unwrap_or_default();
                        let body = String::from_utf8_lossy(&x.body[..x.body.len().min(65536)]).to_ascii_lowercase();
                        format!("{} (server {:?}, cf-mitigated {:?}, type {:?}, {} bytes, challenge page markers: {})", x.status, h("server"), h("cf-mitigated"), h("content-type"), x.body.len(), body.contains("just a moment") || body.contains("cf-chl") || body.contains("challenge-platform"))
                    } else {
                        x.status.to_string()
                    }
                });
                log::debug!("site request {}: sent kept cookies {:?} with the web view's identity, answer {}", host_of(&req.url).unwrap_or_default(), names, what);
            } else if self.jar.sites() > 0 {
                log::debug!("site request {}: nothing kept for this address (kept sites: {})", host_of(&req.url).unwrap_or_default(), self.jar.sites());
            }
        }
        out
    }
}

/// The extension's web requests with the person's cookies added, over one of two clients: the app's own web code
/// (the default) or the phone's own network stack (`native`), which is used for a site once the person has passed a
/// browser check for it (a pass earned in the phone's web view does not carry over to another client). The choice is
/// this one rule; nothing here changes how either client talks.
pub struct RoutedNet {
    pub web: Arc<dyn Net>,
    pub native: Option<Arc<dyn Net>>,
    pub jar: Arc<Jar>,
    /// The phone's own client is the default for every site; the app's own web code is the fallback when there is no native client.
    /// With this off, only a site the person has passed a check for uses the native client.
    pub prefer_native: bool,
}

impl RoutedNet {
    /// The phone's own stack is used only when the person has kept a pass for this address.
    pub fn uses_native(&self, url: &str, now_ms: i64) -> bool {
        self.native.is_some() && (self.prefer_native || self.jar.apply(url, &mut Vec::new(), now_ms))
    }
}

impl Net for RoutedNet {
    fn send(&self, req: &Request) -> Result<Response, String> {
        let mut r = req.clone();
        let now = crate::net::now_ms();
        let native = self.uses_native(&req.url, now);
        self.jar.apply(&req.url, &mut r.headers, now);
        let mut out = match (&self.native, native) {
            (Some(n), true) => n.send(&r),
            _ => self.web.send(&r),
        };
        if let Ok(ref resp) = out {
            self.jar.absorb_set_cookies(&req.url, &resp.headers, now);
        }
        plain_refusal_after_pass(&req.url, &r.headers, &mut out);
        if log::log_enabled!(log::Level::Debug) {
            if !native {
                log::debug!("site request {}: through the app's own client, answer {}", host_of(&req.url).unwrap_or_default(), out.as_ref().map_or_else(|e| format!("failed ({e})"), |x| {
                    if x.status == 403 || x.status == 503 {
                        let h = |n: &str| x.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.clone()).unwrap_or_default();
                        let body = String::from_utf8_lossy(&x.body[..x.body.len().min(65536)]).to_ascii_lowercase();
                        format!("{} (server {:?}, cf-mitigated {:?}, type {:?}, {} bytes, challenge page markers: {})", x.status, h("server"), h("cf-mitigated"), h("content-type"), x.body.len(), body.contains("just a moment") || body.contains("cf-chl") || body.contains("challenge-platform"))
                    } else {
                        x.status.to_string()
                    }
                }));
            } else {
                // Names only, never values.
                let names: Vec<String> = r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("cookie")).map(|(_, v)| v.split(';').filter_map(|p| p.trim().split_once('=').map(|(n, _)| n.to_string())).collect()).unwrap_or_default();
                log::debug!("site request {}: through the phone's own network stack with kept cookies {:?}, answer {}", host_of(&req.url).unwrap_or_default(), names, out.as_ref().map_or("failed".to_string(), |x| x.status.to_string()));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_kept_for_one_address_are_widened_to_the_whole_site_once() {
        let dir = std::env::temp_dir().join(format!("holo_jar_widen_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("site-cookies.json");
        let j = Jar::new(Some(file.clone()));
        j.replace_for_site("https://animepahe.pw/", "UA", vec![c("animepahe.pw", "cf_clearance", "1")]);
        assert!(!j.apply("https://i.animepahe.pw/x.jpg", &mut Vec::new(), 1));
        assert_eq!(j.widen_bare_domains(), 1);
        assert_eq!(j.widen_bare_domains(), 0, "nothing left to widen");
        let again = Jar::new(Some(file));
        assert!(again.apply("https://i.animepahe.pw/x.jpg", &mut Vec::new(), 1), "saved, and the cover address now gets the pass");
        assert!(again.apply("https://animepahe.pw/api", &mut Vec::new(), 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    struct Fixed(Response);
    impl Net for Fixed {
        fn send(&self, _req: &Request) -> Result<Response, String> { Ok(self.0.clone()) }
    }

    fn refusal() -> Response {
        Response {
            status: 403,
            headers: vec![("Server".into(), "cloudflare".into()), ("CF-RAY".into(), "abc-SIN".into()), ("Content-Type".into(), "text/html".into())],
            body: b"<html><body><h1>403 Forbidden</h1>Request forbidden by administrative rules.<script src='/cdn-cgi/challenge-platform/scripts/precursor/main.js'></script></body></html>".to_vec(),
            ..Default::default()
        }
    }

    fn cf_marks(r: &Response) -> bool {
        r.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("cf-ray") || (k.eq_ignore_ascii_case("server") && v.to_ascii_lowercase().starts_with("cloudflare")))
    }

    #[test]
    fn after_a_pass_a_plain_refusal_reaches_the_extension_without_cloudflare_marks() {
        let jar = Arc::new(Jar::new(None));
        let get = Request { method: "GET".into(), url: "https://site.example/a/1".into(), ..Default::default() };
        // No pass yet: the extension sees the refusal as Cloudflare sent it (its own check may ask for the page).
        let before = JarNet { inner: Fixed(refusal()), jar: jar.clone() }.send(&get).unwrap();
        assert!(cf_marks(&before));
        jar.replace_for_site("https://site.example/", "WebView/1", vec![c("site.example", "cf_clearance", "ok")]);
        for net in [
            Box::new(JarNet { inner: Fixed(refusal()), jar: jar.clone() }) as Box<dyn Net>,
            Box::new(RoutedNet { web: Arc::new(Fixed(refusal())), native: None, jar: jar.clone(), prefer_native: false }),
        ] {
            let after = net.send(&get).unwrap();
            assert_eq!(after.status, 403, "the refusal itself is kept");
            assert!(!cf_marks(&after), "with a pass in hand, a refusal is not another check to ask the person for");
        }
        // A real check after the pass still looks like one.
        let mut check = refusal();
        check.headers.push(("cf-mitigated".into(), "challenge".into()));
        let after = JarNet { inner: Fixed(check), jar: jar.clone() }.send(&get).unwrap();
        assert!(cf_marks(&after), "a real check keeps its marks");
    }

    fn c(domain: &str, name: &str, value: &str) -> Cookie {
        Cookie { domain: domain.into(), path: "/".into(), name: name.into(), value: value.into(), secure: false, expires_ms: 0 }
    }

    fn hdr(h: &[(String, String)], k: &str) -> Option<String> {
        h.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|p| p.1.clone())
    }

    #[test]
    fn the_cookies_of_the_site_the_person_opened_go_with_its_requests() {
        let j = Jar::new(None);
        j.replace_for_site("https://site.example/", "WebView/1", vec![c(".site.example", "cf", "1"), c(".other.example", "x", "2"), c("api.site.example", "s", "3")]);
        let mut h = vec![("Cookie".to_string(), "a=b; cf=old".to_string()), ("User-Agent".to_string(), "Own/1".to_string())];
        assert!(j.apply("https://site.example/list?p=1", &mut h, 1));
        assert_eq!(hdr(&h, "cookie").unwrap(), "a=b; cf=1", "merged, and the earned cookie replaces the old one of that name");
        assert_eq!(hdr(&h, "user-agent").unwrap(), "WebView/1", "the identity that passed the check");
        // A part of the site gets the host-only cookie too; another site gets nothing.
        let mut h2 = Vec::new();
        assert!(j.apply("https://api.site.example/x", &mut h2, 1));
        assert_eq!(hdr(&h2, "cookie").unwrap(), "cf=1; s=3");
        let mut h3 = Vec::new();
        assert!(!j.apply("https://elsewhere.example/", &mut h3, 1));
        assert!(h3.is_empty(), "nothing is added for a site the person never opened");
        let mut h4 = Vec::new();
        assert!(j.apply("https://site.example/", &mut h4, 1));
        assert!(!hdr(&h4, "cookie").unwrap().contains("x=2"), "cookies of other sites in the web store are not taken");
    }

    #[test]
    fn expired_secure_and_path_rules_hold() {
        let j = Jar::new(None);
        let mut a = c(".s.example", "old", "1");
        a.expires_ms = 100;
        let mut b = c(".s.example", "sec", "2");
        b.secure = true;
        let mut p = c(".s.example", "deep", "3");
        p.path = "/app".into();
        j.replace_for_site("https://s.example/", "", vec![a, b, p, c(".s.example", "ok", "4")]);
        let mut h = Vec::new();
        j.apply("http://s.example/app/x", &mut h, 500);
        assert_eq!(hdr(&h, "cookie").unwrap(), "deep=3; ok=4", "not the expired one, not the secure one over http");
        let mut h = Vec::new();
        j.apply("https://s.example/application", &mut h, 500);
        assert_eq!(hdr(&h, "cookie").unwrap(), "sec=2; ok=4", "/app is not /application");
        assert!(hdr(&h, "user-agent").is_none(), "no identity was given, none is set");
    }

    #[test]
    fn opening_the_site_again_replaces_what_was_kept_and_nothing_left_clears_it() {
        let j = Jar::new(None);
        j.replace_for_site("https://s.example/", "A", vec![c(".s.example", "k", "1")]);
        j.replace_for_site("https://s.example/login", "B", vec![c(".s.example", "k", "2")]);
        assert_eq!(j.sites(), 1);
        let mut h = Vec::new();
        j.apply("https://s.example/", &mut h, 1);
        assert_eq!((hdr(&h, "cookie").unwrap().as_str(), hdr(&h, "user-agent").unwrap().as_str()), ("k=2", "B"));
        j.replace_for_site("https://s.example/", "B", vec![]);
        assert_eq!(j.sites(), 0, "signed out in the view");
    }

    #[test]
    fn what_was_kept_is_there_after_the_app_starts_again() {
        let d = std::env::temp_dir().join(format!("holo-jar-{}", std::process::id()));
        let f = d.join("sub/jar.json");
        Jar::new(Some(f.clone())).replace_for_site("https://s.example/", "A", vec![c(".s.example", "k", "1")]);
        let again = Jar::new(Some(f));
        let mut h = Vec::new();
        assert!(again.apply("https://s.example/", &mut h, 1));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_request_the_extension_sends_carries_them() {
        struct Echo(Mutex<Vec<(String, String)>>);
        impl Net for Echo {
            fn send(&self, r: &Request) -> Result<Response, String> {
                *self.0.lock().unwrap() = r.headers.clone();
                Ok(Response::default())
            }
        }
        let jar = Arc::new(Jar::new(None));
        jar.replace_for_site("https://s.example/", "V/1", vec![c(".s.example", "cf", "9")]);
        let net = JarNet { inner: Echo(Mutex::default()), jar };
        net.send(&Request { method: "GET".into(), url: "https://s.example/a".into(), ..Default::default() }).unwrap();
        let seen = net.inner.0.lock().unwrap().clone();
        assert_eq!(hdr(&seen, "cookie").unwrap(), "cf=9");
    }
    struct Said(&'static str, std::sync::Mutex<Vec<Request>>);
    impl Net for Said {
        fn send(&self, r: &Request) -> Result<Response, String> {
            self.1.lock().unwrap().push(r.clone());
            Ok(Response { status: 200, reason: self.0.into(), ..Default::default() })
        }
    }

    fn routed(native: bool) -> (RoutedNet, Arc<Said>, Arc<Said>) {
        let (web, nat) = (Arc::new(Said("web", Default::default())), Arc::new(Said("native", Default::default())));
        let r = RoutedNet { web: web.clone(), native: native.then(|| nat.clone() as Arc<dyn Net>), jar: Arc::new(Jar::new(None)), prefer_native: false };
        (r, web, nat)
    }

    fn get(url: &str) -> Request {
        Request { method: "GET".into(), url: url.into(), headers: vec![("User-Agent".into(), "Own/1".into())], body: vec![] }
    }

    #[test]
    fn a_site_the_person_passed_goes_through_the_phones_own_stack_with_the_pass_and_everything_else_stays_on_the_default() {
        let (r, web, nat) = routed(true);
        assert_eq!(r.send(&get("https://site.example/a")).unwrap().reason, "web", "no pass kept: the default client");
        r.jar.replace_for_site("https://site.example/", "WebView/1", vec![c(".site.example", "cf", "1")]);
        let a = r.send(&get("https://site.example/b")).unwrap();
        assert_eq!(a.reason, "native");
        let sent = nat.1.lock().unwrap()[0].clone();
        assert_eq!((hdr(&sent.headers, "cookie").unwrap().as_str(), hdr(&sent.headers, "user-agent").unwrap().as_str()), ("cf=1", "WebView/1"));
        assert_eq!(r.send(&get("https://elsewhere.example/")).unwrap().reason, "web", "another site stays on the default");
        assert_eq!(web.1.lock().unwrap().len(), 2);
        // Done with nothing for the site (signed out) clears the pass: back to the default.
        r.jar.replace_for_site("https://site.example/", "WebView/1", vec![]);
        assert_eq!(r.send(&get("https://site.example/c")).unwrap().reason, "web");
    }

    #[test]
    fn with_the_native_client_preferred_every_site_uses_it_and_without_one_the_default_serves() {
        let (mut r, web, nat) = routed(true);
        r.prefer_native = true;
        assert_eq!(r.send(&get("https://any.example/")).unwrap().reason, "native");
        assert_eq!(web.1.lock().unwrap().len() + nat.1.lock().unwrap().len(), 1);
        let (mut r, _web, _nat) = routed(false);
        r.prefer_native = true;
        assert_eq!(r.send(&get("https://any.example/")).unwrap().reason, "web", "no native client: the fallback");
    }

    #[test]
    fn without_a_native_client_every_site_uses_the_default() {
        let (r, _web, _nat) = routed(false);
        r.jar.replace_for_site("https://site.example/", "WebView/1", vec![c(".site.example", "cf", "1")]);
        assert_eq!(r.send(&get("https://site.example/")).unwrap().reason, "web");
        assert!(!r.uses_native("https://site.example/", 1));
    }

    #[test]
    fn set_cookie_headers_are_absorbed_and_sent_on_subsequent_requests_without_clobbering_webview_pass() {
        let jar = Arc::new(Jar::new(None));
        let now = 1_000_000;
        jar.absorb_set_cookies(
            "https://c.surrit.com/abc/video.m3u8",
            &[
                ("Set-Cookie".into(), "__cf_bm=bot_tok_1; Path=/; Domain=surrit.com; Secure; Max-Age=1800".into()),
                ("Set-Cookie".into(), "evil=1; Domain=other.example; Path=/".into()),
            ],
            now,
        );
        // Subdomain cookie absorbed and applied; cross-site cookie rejected.
        let mut h = Vec::new();
        assert!(jar.apply("https://d.surrit.com/abc/seg0.jpeg", &mut h, now + 5000));
        assert_eq!(hdr(&h, "cookie").as_deref(), Some("__cf_bm=bot_tok_1"));
        assert!(hdr(&h, "user-agent").is_none(), "runtime Set-Cookie must not override UA");
        assert!(!jar.apply("https://other.example/", &mut Vec::new(), now + 5000));

        // WebView pass overrides runtime cookie of same name and supplies WebView UA.
        jar.replace_for_site("https://c.surrit.com/", "Safari/18", vec![c(".surrit.com", "__cf_bm", "webview_tok")]);
        let mut h2 = Vec::new();
        assert!(jar.apply("https://c.surrit.com/abc/seg1.jpeg", &mut h2, now + 5000));
        assert_eq!(hdr(&h2, "cookie").as_deref(), Some("__cf_bm=webview_tok"));
        assert_eq!(hdr(&h2, "user-agent").as_deref(), Some("Safari/18"));

        // Max-Age=0 deletes the runtime cookie cleanly.
        jar.absorb_set_cookies(
            "https://site.example/login",
            &[("Set-Cookie".into(), "sid=abc; Path=/; Max-Age=60".into())],
            now,
        );
        assert!(jar.apply("https://site.example/page", &mut Vec::new(), now + 1000));
        jar.absorb_set_cookies(
            "https://site.example/logout",
            &[("Set-Cookie".into(), "sid=; Path=/; Max-Age=0".into())],
            now + 2000,
        );
        assert!(!jar.apply("https://site.example/page", &mut Vec::new(), now + 3000));
    }

}
