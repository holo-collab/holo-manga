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
        ];
        for (status, headers, body) in samples {
            assert!(detect("https://site.example/page", &Response { status, headers, body: body.as_bytes().to_vec(), ..Default::default() }).is_some());
        }
        for (status, body) in [(200, "<html>/cdn-cgi/challenge-platform/ _cf_chl_opt</html>"), (403, "Forbidden"), (503, "Maintenance"), (404, "Checking your browser"), (403, "<html>Cloudflare error: denied</html>"), (503, "<html><title>Checking your browser</title></html>"), (403, "{\"message\":\"/cdn-cgi/challenge-platform/\"}")] {
            assert!(detect("https://site.example/page", &Response { status, body: body.as_bytes().to_vec(), ..Default::default() }).is_none(), "{status}: {body}");
        }
    }
}

pub fn detect(url: &str, response: &Response) -> Option<Failure> {
    if !matches!(response.status, 403 | 503) {
        return None;
    }
    let tagged = response.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("cf-mitigated") && v.trim().eq_ignore_ascii_case("challenge"));
    // Inspect a bounded prefix. A provider name or an error status alone is never enough.
    let body = String::from_utf8_lossy(&response.body[..response.body.len().min(128 * 1024)]).to_ascii_lowercase();
    let html = body.contains("<html") || body.contains("<!doctype html");
    let marker = body.contains("/cdn-cgi/challenge-platform/") || body.contains("_cf_chl_opt");
    let page = body.contains("<script") && (body.contains("just a moment") || body.contains("checking your browser") || body.contains("cf-chl-"));
    (tagged || (html && marker && page)).then(|| Failure::BrowserChallenge { url: url.into() })
}
