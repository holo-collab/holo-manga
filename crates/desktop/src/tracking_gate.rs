//! How a self-hosted server's tracker updates leave the computer: using the installed
//! converted extension's saved settings and the shared site HTTP client (with its cookies).
//! Nothing here starts a module until a request for an installed source arrives.

use holo_ext_js::net::{Net, Request};
use holo_track::Token;
use holo_track::error::EXTENSION_MISSING;
use holo_track::http::{COULD_NOT_REACH, HttpReply, HttpRequest, SourceGate};
use serde_json::Value;
use std::sync::Arc;

pub type HasSource = Arc<dyn Fn(i64) -> bool + Send + Sync>;
pub type ReadSettings = Arc<dyn Fn(i64) -> Result<String, String> + Send + Sync>;

pub struct WasmGate {
    net: Arc<dyn Net>,
    has_source: HasSource,
    read_settings: ReadSettings,
}

impl WasmGate {
    pub fn new(net: Arc<dyn Net>, has_source: HasSource, read_settings: ReadSettings) -> WasmGate {
        WasmGate { net, has_source, read_settings }
    }
}

impl SourceGate for WasmGate {
    fn send(&self, source: i64, r: &HttpRequest) -> Result<HttpReply, String> {
        if !(self.has_source)(source) {
            return Err(EXTENSION_MISSING.to_string());
        }
        let req = Request {
            method: r.method.to_string(),
            url: r.url.clone(),
            headers: r.headers.clone(),
            body: r.body.as_deref().unwrap_or_default().as_bytes().to_vec(),
        };
        let resp = self.net.send(&req).map_err(|_| COULD_NOT_REACH.to_string())?;
        let retry_after_s = resp
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
            .and_then(|(_, v)| v.trim().parse::<u64>().ok());
        Ok(HttpReply { status: resp.status, body: String::from_utf8_lossy(&resp.body).into_owned(), retry_after_s })
    }

    fn setting(&self, source: i64, key: &str) -> Option<Token> {
        if !(self.has_source)(source) {
            return None;
        }
        let json = (self.read_settings)(source).ok()?;
        let items: Vec<Value> = serde_json::from_str(&json).ok()?;
        items
            .iter()
            .find(|v| v["key"].as_str() == Some(key))
            .and_then(|v| v["value"].as_str())
            .filter(|v| !v.is_empty())
            .map(|v| Token::new(v.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use holo_ext_js::net::Response;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeNet(Mutex<Vec<Request>>, Result<Response, String>);
    impl Net for FakeNet {
        fn send(&self, req: &Request) -> Result<Response, String> {
            self.0.lock().unwrap().push(req.clone());
            self.1.clone()
        }
    }

    fn get() -> HttpRequest {
        HttpRequest { method: "GET", url: "http://server.invalid/api".into(), headers: vec![("X-Api-Key".into(), "k".into())], body: None, via_source: Some(5), timeout_s: None }
    }

    #[test]
    fn the_gate_sends_requests_and_reads_saved_settings() {
        let net = Arc::new(FakeNet(
            Mutex::default(),
            Ok(Response { status: 429, reason: "Too Many Requests".into(), headers: vec![("Retry-After".into(), "9".into())], body: b"slow".to_vec(), ..Default::default() }),
        ));
        let g = WasmGate::new(
            net.clone(),
            Arc::new(|id| id == 5),
            Arc::new(|_| Ok(r#"[{"key":"APIURL","value":"http://kavita.invalid"},{"key":"EMPTY","value":""}]"#.into())),
        );
        let r = g.send(5, &get()).unwrap();
        assert_eq!((r.status, r.retry_after_s, r.body.as_str()), (429, Some(9), "slow"));
        assert_eq!(net.0.lock().unwrap()[0].url, "http://server.invalid/api");
        assert_eq!(g.setting(5, "APIURL").unwrap().expose(), "http://kavita.invalid");
        assert!(g.setting(5, "EMPTY").is_none());
        assert!(g.setting(5, "MISSING").is_none());
    }

    #[test]
    fn missing_sources_never_start_a_module_or_hit_the_network() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let net = Arc::new(FakeNet(Mutex::default(), Err("network down".into())));
        let g = WasmGate::new(
            net.clone(),
            Arc::new(|id| id == 5),
            Arc::new(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
                Ok("[]".into())
            }),
        );
        assert_eq!(g.send(6, &get()).unwrap_err(), EXTENSION_MISSING);
        assert!(g.setting(6, "APIURL").is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(net.0.lock().unwrap().is_empty());
        assert_eq!(g.send(5, &get()).unwrap_err(), COULD_NOT_REACH);
    }
}
