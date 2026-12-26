//! Recognizing a site's browser check, without attempting to pass it.
use crate::net::Response;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    BrowserChallenge { url: String },
}

impl Failure {
    /// A tagged error crosses the existing extension command boundary (which carries strings).
    pub fn wire(&self) -> String {
        match self {
            Self::BrowserChallenge { url } => format!("HOLO_BROWSER_CHALLENGE {}", serde_json::to_string(url).unwrap()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_challenges_on_refusal_statuses_are_recognized() {
        let samples = [
            (403, vec![("Cf-Mitigated".into(), "challenge".into())], ""),
            (503, vec![], "<html><title>Just a moment...</title><script src='/cdn-cgi/challenge-platform/h/g/orchestrate/chl_page/v1'></script></html>"),
            (403, vec![], "<html><title>Checking your browser</title><script>window._cf_chl_opt = {};</script></html>"),
            (403, vec![], "<html><script src='https://challenges.cloudflare.com/turnstile/v0/api.js'></script><title>Just a moment...</title></html>"),
            (403, vec![], "<html><title>DDoS-Guard</title><script src='https://check.ddos-guard.net/check.js'></script></html>"),
            // Domain-agnostic POWBlock redirects
            (302, vec![("Server".into(), "OtherProxy".into()), ("Location".into(), "https://other.example/edge/challenge?src=x".into())], "Redirecting to bot challenge page..."),
            (302, vec![("Cache-Control".into(), "no-store".into()), ("Location".into(), "/edge/challenge?src=x".into())], ""),
            (307, vec![("Location".into(), "https://other.example/verify".into())], "Redirecting to bot challenge page... (if this isn't a browser, don't send a browser UA)"),
            // Domain-agnostic POWBlock HTML pages (stock and stripped-branding templates)
            (200, vec![], "<!doctype html><html><head><script src=\"challenge-assets/challenge.js\" defer></script><title>Example - Browser verification...</title></head></html>"),
            (200, vec![], "<!doctype html><html><head><script src=\"/verify.js\"></script></head><body><h1>Browser verification</h1><p>Checking that you're not a bot...</p><pre id=c>abc</pre><pre id=d>20</pre></body></html>"),
            (403, vec![], "<html><script src=\"/pow.js\"></script><footer><a href=\"https://github.com/8Protons/POWBlock\">POWBlock</a></footer></html>"),
        ];
        for (status, headers, body) in samples {
            assert!(detect("https://api.other.example/manga?limit=1", &Response { status, headers, body: body.as_bytes().to_vec(), ..Default::default() }).is_some(), "{status}: {body}");
        }
        for (status, headers, body) in [
            (200, vec![], "<html>/cdn-cgi/challenge-platform/ _cf_chl_opt</html>"),
            (302, vec![("Location".into(), "https://other.example/title/123".into())], ""),
            (200, vec![], "<!doctype html><html><head><title>Browser verification guide</title></head><body>Just an article</body></html>"),
            (403, vec![], "Forbidden"),
            (503, vec![], "Maintenance"),
            (404, vec![], "Checking your browser"),
            (403, vec![], "<html>Cloudflare error: denied</html>"),
            (503, vec![], "<html><title>Checking your browser</title></html>"),
            (403, vec![], "{\"message\":\"/cdn-cgi/challenge-platform/\"}"),
        ] {
            assert!(detect("https://site.example/page", &Response { status, headers, body: body.as_bytes().to_vec(), ..Default::default() }).is_none(), "{status}: {body}");
        }
    }
}

fn has_attr_id(body: &str, id: &str) -> bool {
    body.contains(&format!("id={id}>"))
        || body.contains(&format!("id={id} "))
        || body.contains(&format!("id=\"{id}\""))
        || body.contains(&format!("id='{id}'"))
}

fn header<'a>(response: &'a Response, name: &str) -> Option<&'a str> {
    response.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

fn is_powblock_redirect(response: &Response) -> bool {
    let loc = header(response, "location").unwrap_or("").to_ascii_lowercase();
    let head_body = String::from_utf8_lossy(&response.body[..response.body.len().min(4096)]).to_ascii_lowercase();
    let edge_loc = loc.contains("/edge/challenge")
        && (loc.contains("src=")
            || header(response, "cache-control").is_some_and(|v| v.to_ascii_lowercase().contains("no-store"))
            || head_body.contains("bot challenge"));
    edge_loc || head_body.contains("redirecting to bot challenge page")
}

fn is_powblock_html(body: &str) -> bool {
    if !body.contains("<script") {
        return false;
    }
    body.contains("github.com/8protons/powblock")
        || (body.contains("challenge-assets/challenge.js") && body.contains("browser verification"))
        || (body.contains("powblock") && body.contains("browser verification"))
        || (body.contains("browser verification") && body.contains("not a bot") && has_attr_id(body, "c") && has_attr_id(body, "d"))
}

fn content_type_is_binary(ct: &str) -> bool {
    let media = ct.split(';').next().unwrap_or("").trim();
    media.len() >= 6
        && (media.get(..6).is_some_and(|p| {
            p.eq_ignore_ascii_case("image/")
                || p.eq_ignore_ascii_case("video/")
                || p.eq_ignore_ascii_case("audio/")
        }) || media.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("font/"))
            || media.eq_ignore_ascii_case("application/octet-stream")
            || media.eq_ignore_ascii_case("application/wasm")
            || media.eq_ignore_ascii_case("application/pdf")
            || media.eq_ignore_ascii_case("application/zip"))
}

fn content_type_skips_200_html_scan(ct: &str) -> bool {
    if content_type_is_binary(ct) {
        return true;
    }
    let media = ct.split(';').next().unwrap_or("").trim();
    media.eq_ignore_ascii_case("application/json")
        || media.eq_ignore_ascii_case("application/javascript")
        || media.eq_ignore_ascii_case("text/javascript")
        || media.eq_ignore_ascii_case("text/css")
        || media.eq_ignore_ascii_case("application/x-mpegurl")
        || media.eq_ignore_ascii_case("application/vnd.apple.mpegurl")
}

pub fn detect(url: &str, response: &Response) -> Option<Failure> {
    if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
        return is_powblock_redirect(response).then(|| Failure::BrowserChallenge { url: url.into() });
    }
    if !matches!(response.status, 200 | 403 | 503) {
        return None;
    }
    let ct = header(response, "content-type");
    if response.status == 200 && ct.is_some_and(content_type_skips_200_html_scan) {
        return None;
    }
    let tagged = matches!(response.status, 403 | 503)
        && header(response, "cf-mitigated").is_some_and(|v| v.trim().eq_ignore_ascii_case("challenge"));
    if tagged {
        return Some(Failure::BrowserChallenge { url: url.into() });
    }
    if ct.is_some_and(content_type_is_binary) {
        return None;
    }
    // Inspect a bounded prefix. A provider name or an error status alone is never enough.
    let body = String::from_utf8_lossy(&response.body[..response.body.len().min(128 * 1024)]).to_ascii_lowercase();
    let html = body.contains("<html") || body.contains("<!doctype html");
    if html && is_powblock_html(&body) {
        return Some(Failure::BrowserChallenge { url: url.into() });
    }
    if !matches!(response.status, 403 | 503) {
        return None;
    }
    let marker = body.contains("/cdn-cgi/challenge-platform/")
        || body.contains("_cf_chl_opt")
        || body.contains("challenges.cloudflare.com/turnstile");
    let page = body.contains("<script")
        && (body.contains("just a moment")
            || body.contains("checking your browser")
            || body.contains("cf-chl-")
            || body.contains("turnstile"));
    let ddos_guard = html
        && body.contains("<script")
        && (body.contains("check.ddos-guard.net")
            || (body.contains("ddos-guard") && body.contains("checking your browser")));
    ((html && marker && page) || ddos_guard).then(|| Failure::BrowserChallenge { url: url.into() })
}
