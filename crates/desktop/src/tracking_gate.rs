//! How a self-hosted server's tracker updates leave the computer: through the extension
//! helper, with the loaded source's own connection, and its saved settings read the same way.
//! Nothing here starts the helper by itself: only a request for an installed source does.

use holo_track::error::EXTENSION_MISSING;
use holo_track::http::{reply_from_gate, COULD_NOT_REACH, HttpReply, HttpRequest, SourceGate};
use holo_track::Token;
use serde_json::{json, Value};
use std::sync::Arc;

/// One request to the helper: the op's name and body, its answer. `Err(EXTENSION_MISSING)` when the
/// helper could not be started; any other text means it did not answer.
pub type Ask = Arc<dyn Fn(&str, Value) -> Result<Value, String> + Send + Sync>;
/// Whether an installed extension gives this source (read from the kept list; never starts the helper).
pub type HasSource = Arc<dyn Fn(i64) -> bool + Send + Sync>;

pub struct HelperGate {
    ask: Ask,
    has_source: HasSource,
}

impl HelperGate {
    pub fn new(ask: Ask, has_source: HasSource) -> HelperGate {
        HelperGate { ask, has_source }
    }

    fn plain(e: String) -> String {
        if e == EXTENSION_MISSING { e } else { COULD_NOT_REACH.to_string() }
    }
}

impl SourceGate for HelperGate {
    fn send(&self, source: i64, r: &HttpRequest) -> Result<HttpReply, String> {
        if !(self.has_source)(source) {
            return Err(EXTENSION_MISSING.to_string());
        }
        let headers: serde_json::Map<String, Value> = r.headers.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
        let body = json!({"source": source, "method": r.method, "url": r.url, "headers": Value::Object(headers).to_string(), "body": r.body});
        let answer = (self.ask)("track_request", body).map_err(Self::plain)?;
        reply_from_gate(&answer.to_string())
    }

    fn setting(&self, source: i64, key: &str) -> Option<Token> {
        if !(self.has_source)(source) {
            return None;
        }
        let answer = (self.ask)("track_setting", json!({"source": source, "key": key})).ok()?;
        answer.get("value").and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(|v| Token::new(v.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    fn get() -> HttpRequest {
        HttpRequest { method: "GET", url: "http://server.invalid/api".into(), headers: vec![("X-Api-Key".into(), "k".into())], body: None, via_source: Some(5) }
    }

    fn gate(answer: Result<Value, String>) -> (HelperGate, Arc<Mutex<Vec<(String, Value)>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        let ask: Ask = Arc::new(move |op, body| {
            s.lock().unwrap().push((op.to_string(), body));
            answer.clone()
        });
        (HelperGate::new(ask, Arc::new(|_| true)), seen)
    }

    #[test]
    fn the_helper_gate_turns_answers_into_replies() {
        let (g, seen) = gate(Ok(json!({"status": 429, "retry_after": 9, "body": "slow"})));
        let r = g.send(5, &get()).unwrap();
        assert_eq!((r.status, r.retry_after_s, r.body.as_str()), (429, Some(9), "slow"));
        let sent = seen.lock().unwrap();
        assert_eq!(sent[0].0, "track_request");
        assert_eq!(sent[0].1["source"], 5);
        assert_eq!(sent[0].1["method"], "GET");
        assert_eq!(sent[0].1["url"], "http://server.invalid/api");
        assert!(sent[0].1["headers"].as_str().unwrap().contains("X-Api-Key"));
        drop(sent);
        // The helper's own "no such extension" is that exact error.
        let (g, _) = gate(Ok(json!({"error": "extension not available"})));
        assert_eq!(g.send(5, &get()).unwrap_err(), "extension not available");
        // A helper that could not start is the same words; one that did not answer is not.
        let (g, _) = gate(Err(EXTENSION_MISSING.to_string()));
        assert_eq!(g.send(5, &get()).unwrap_err(), "extension not available");
        let (g, _) = gate(Err("send got no answer within 35 s at http://server.invalid/api".to_string()));
        assert_eq!(g.send(5, &get()).unwrap_err(), "could not reach the server");
        // A setting comes back as a token; none is None.
        let (g, seen) = gate(Ok(json!({"value": "http://kavita.invalid"})));
        assert_eq!(g.setting(5, "APIURL").unwrap().expose(), "http://kavita.invalid");
        assert_eq!(seen.lock().unwrap()[0].0, "track_setting");
        let (g, _) = gate(Ok(json!({"value": null})));
        assert!(g.setting(5, "APIKEY").is_none());
    }

    #[test]
    fn the_gate_never_starts_the_helper_while_nothing_is_switched_on() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let ask: Ask = Arc::new(move |_, _| {
            c.fetch_add(1, Ordering::SeqCst);
            Ok(json!({}))
        });
        // Making the gate asks nothing, and a source no installed extension gives is refused
        // before the helper is asked (which would start it).
        let g = HelperGate::new(ask, Arc::new(|id| id == 5));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(g.send(6, &get()).unwrap_err(), "extension not available");
        assert!(g.setting(6, "APIURL").is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 0, "no installed extension, no helper");
    }
}
