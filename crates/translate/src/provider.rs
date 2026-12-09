//! The translation services people can bring: anything that speaks the
//! OpenAI chat format, Anthropic, and Google Gemini.
//!
//! Requests are built and replies read as plain data, so both can be tested
//! without a network. `Http` does the sending.

use serde_json::{Value, json};
use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    OpenAi,
    Anthropic,
    Gemini,
}

#[derive(Clone)]
pub struct Provider {
    pub kind: Kind,
    /// Base address, OpenAI-compatible services only, e.g. `https://openrouter.ai/api`.
    pub address: String,
    pub key: String,
    pub model: String,
    /// How hard the model should think before answering: "low", "medium" or
    /// "high". None leaves it to the service, and nothing is sent.
    pub effort: Option<String>,
}

impl std::fmt::Debug for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Provider")
            .field("kind", &self.kind)
            .field("address", &self.address)
            .field("key", &"***")
            .field("model", &self.model)
            .field("effort", &self.effort)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskError {
    /// The key was refused.
    Auth(String),
    RateLimited(String),
    /// The model declined to answer.
    Refused(String),
    Network(String),
    /// No answer within the time allowed. Not tried again: the same request
    /// would take just as long.
    TimedOut(Duration),
    Service(u16, String),
    /// A reply that could not be read.
    Garbled(String),
    /// The service answered, with no words in it.
    Empty,
}

impl AskError {
    /// Worth trying again after a pause.
    pub fn is_retryable(&self) -> bool {
        match self {
            AskError::RateLimited(_) | AskError::Network(_) => true,
            AskError::Service(s, _) => *s >= 500,
            _ => false,
        }
    }
}

impl std::fmt::Display for AskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AskError::Auth(m) => write!(f, "the service refused the key: {m}"),
            AskError::RateLimited(m) => write!(f, "the service asked us to slow down: {m}"),
            AskError::Refused(m) => write!(f, "the model declined to translate: {m}"),
            AskError::Network(m) => write!(f, "could not reach the service: {m}"),
            AskError::TimedOut(t) => {
                let s = t.as_secs();
                if s >= 120 {
                    write!(f, "the service took too long to answer (over {} minutes)", s / 60)
                } else {
                    write!(f, "the service took too long to answer (over {s} seconds)")
                }
            }
            AskError::Service(s, m) => write!(f, "the service answered {s}: {m}"),
            AskError::Garbled(m) => write!(f, "could not read the service's answer: {m}"),
            AskError::Empty => write!(f, "the service's answer had no text"),
        }
    }
}

impl std::error::Error for AskError {}

const ANTHROPIC: &str = "https://api.anthropic.com/v1";
const ANTHROPIC_VERSION: &str = "2026-10-21";
const GEMINI: &str = "https://generativelanguage.googleapis.com/v1beta";
/// Room for several pages of translated lines.
const MAX_TOKENS: u32 = 8192;

/// `{address}/v1`, without a doubled slash, and without a doubled `/v1` when
/// the address people pasted already ends in it.
fn openai_base(address: &str) -> String {
    let a = address.trim().trim_end_matches('/');
    if a.ends_with("/v1") { a.to_string() } else { format!("{a}/v1") }
}

fn headers(p: &Provider) -> Vec<(String, String)> {
    let mut h = vec![("Content-Type".to_string(), "application/json".to_string())];
    match p.kind {
        Kind::OpenAi => h.push(("Authorization".into(), format!("Bearer {}", p.key))),
        Kind::Anthropic => {
            h.push(("x-api-key".into(), p.key.clone()));
            h.push(("anthropic-version".into(), ANTHROPIC_VERSION.into()));
        }
        Kind::Gemini => h.push(("x-goog-api-key".into(), p.key.clone())),
    }
    h
}

/// One earlier exchange in a chapter: the pages sent, and the model's answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub user: String,
    pub assistant: String,
}

/// A picture of one text box, sent so the service can read the box itself.
#[derive(Clone, PartialEq)]
pub struct Picture {
    /// The box's number, as in the text: "3-2".
    pub label: String,
    pub jpeg: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}, {} bytes)", self.label, self.jpeg.len())
    }
}

pub fn build_ask(p: &Provider, system: &str, user: &str) -> HttpRequest {
    build_conversation(p, system, &[], user)
}

/// The next request in a chapter's conversation: the instructions, every
/// earlier exchange exactly as it was, then the new pages. Earlier turns are
/// never changed, so a service that keeps the start of a request it has seen
/// (OpenAI and Gemini on their own, Anthropic where it is marked, local
/// servers that reuse their cache) only has to read the new pages.
pub fn build_conversation(p: &Provider, system: &str, earlier: &[Turn], user: &str) -> HttpRequest {
    build_request(p, system, earlier, user, &[])
}

/// As `build_conversation`, with pictures of the newest pages' text boxes
/// after the words, each one after a line naming its box. Earlier turns are
/// words only: their pictures are not sent again.
pub fn build_request(p: &Provider, system: &str, earlier: &[Turn], user: &str, pictures: &[Picture]) -> HttpRequest {
    use base64::Engine as _;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let label = |pic: &Picture| format!("Picture of {}:", pic.label);
    let (url, body) = match p.kind {
        Kind::OpenAi => {
            let mut messages = vec![json!({"role": "system", "content": system})];
            for t in earlier {
                messages.push(json!({"role": "user", "content": t.user}));
                messages.push(json!({"role": "assistant", "content": t.assistant}));
            }
            if pictures.is_empty() {
                messages.push(json!({"role": "user", "content": user}));
            } else {
                let mut content = vec![json!({"type": "text", "text": user})];
                for pic in pictures {
                    content.push(json!({"type": "text", "text": label(pic)}));
                    content.push(json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{}", b64(&pic.jpeg))}}));
                }
                messages.push(json!({"role": "user", "content": content}));
            }
            let mut body = json!({"model": p.model, "messages": messages});
            if let Some(e) = &p.effort {
                body["reasoning_effort"] = json!(e);
            }
            (format!("{}/chat/completions", openai_base(&p.address)), body)
        }
        Kind::Anthropic => {
            let text = |t: &str| json!([{"type": "text", "text": t}]);
            let mut messages = Vec::new();
            for t in earlier {
                messages.push(json!({"role": "user", "content": text(&t.user)}));
                messages.push(json!({"role": "assistant", "content": text(&t.assistant)}));
            }
            // Mark the end of this request: the next one starts the same way
            // and is read from the cache up to here.
            let mut content = vec![json!({"type": "text", "text": user})];
            for pic in pictures {
                content.push(json!({"type": "text", "text": label(pic)}));
                content.push(json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": b64(&pic.jpeg)}}));
            }
            content.last_mut().unwrap()["cache_control"] = json!({"type": "ephemeral"});
            messages.push(json!({"role": "user", "content": content}));
            let mut body = json!({
                "model": p.model,
                "max_tokens": MAX_TOKENS,
                "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
                "messages": messages,
            });
            if let Some(e) = &p.effort {
                body["output_config"] = json!({"effort": e});
            }
            (format!("{ANTHROPIC}/messages"), body)
        }
        Kind::Gemini => {
            let mut contents = Vec::new();
            for t in earlier {
                contents.push(json!({"role": "user", "parts": [{"text": t.user}]}));
                contents.push(json!({"role": "model", "parts": [{"text": t.assistant}]}));
            }
            let mut parts = vec![json!({"text": user})];
            for pic in pictures {
                parts.push(json!({"text": label(pic)}));
                parts.push(json!({"inlineData": {"mimeType": "image/jpeg", "data": b64(&pic.jpeg)}}));
            }
            contents.push(json!({"role": "user", "parts": parts}));
            let mut body = json!({"systemInstruction": {"parts": [{"text": system}]}, "contents": contents});
            if let Some(e) = &p.effort {
                body["generationConfig"] = json!({"thinkingConfig": {"thinkingLevel": e}});
            }
            (format!("{GEMINI}/models/{}:generateContent", p.model), body)
        }
    };
    HttpRequest { method: "POST", url, headers: headers(p), body: Some(body.to_string()) }
}

pub fn build_models(p: &Provider) -> HttpRequest {
    let url = match p.kind {
        Kind::OpenAi => format!("{}/models", openai_base(&p.address)),
        Kind::Anthropic => format!("{ANTHROPIC}/models?limit=1000"),
        Kind::Gemini => format!("{GEMINI}/models?pageSize=1000"),
    };
    let mut h = headers(p);
    h.retain(|(k, _)| k != "Content-Type");
    HttpRequest { method: "GET", url, headers: h, body: None }
}

/// The service's own words about what went wrong, kept short.
fn message(body: &str) -> String {
    let from_json = serde_json::from_str::<Value>(body).ok().and_then(|v| {
        let e = v.get("error").cloned().unwrap_or(Value::Null);
        e.get("message").and_then(Value::as_str).map(str::to_string).or_else(|| e.as_str().map(str::to_string))
    });
    let m = from_json.unwrap_or_else(|| body.trim().to_string());
    m.chars().take(300).collect()
}

pub fn parse_ask(kind: Kind, status: u16, body: &str) -> Result<String, AskError> {
    if !(200..300).contains(&status) {
        let m = message(body);
        return Err(match status {
            401 | 403 => AskError::Auth(m),
            // Gemini answers a wrong key with 400.
            400 if kind == Kind::Gemini && body.contains("API_KEY_INVALID") => AskError::Auth(m),
            429 => AskError::RateLimited(m),
            s => AskError::Service(s, m),
        });
    }
    let v: Value = serde_json::from_str(body).map_err(|e| AskError::Garbled(e.to_string()))?;
    let text = match kind {
        Kind::OpenAi => {
            let c = &v["choices"][0];
            if let Some(r) = c["message"]["refusal"].as_str() {
                return Err(AskError::Refused(r.to_string()));
            }
            if c["finish_reason"] == "content_filter" {
                return Err(AskError::Refused("content filter".into()));
            }
            c["message"]["content"].as_str().map(str::to_string)
        }
        Kind::Anthropic => {
            if v["stop_reason"] == "refusal" {
                return Err(AskError::Refused("stop_reason refusal".into()));
            }
            v["content"].as_array().map(|blocks| {
                blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<String>()
            })
        }
        Kind::Gemini => {
            if let Some(r) = v["promptFeedback"]["blockReason"].as_str() {
                return Err(AskError::Refused(r.to_string()));
            }
            let c = &v["candidates"][0];
            let t: Option<String> = c["content"]["parts"]
                .as_array()
                .map(|ps| ps.iter().filter(|p| p["thought"] != true).filter_map(|p| p["text"].as_str()).collect());
            match (t, c["finishReason"].as_str()) {
                (Some(t), _) if !t.is_empty() => Some(t),
                (_, Some(r @ ("SAFETY" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII" | "RECITATION"))) => {
                    return Err(AskError::Refused(r.to_string()));
                }
                (t, _) => t,
            }
        }
    };
    match text {
        Some(t) if !t.trim().is_empty() => Ok(t),
        _ => Err(AskError::Empty),
    }
}

pub fn parse_models(kind: Kind, body: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(body) else { return vec![] };
    let (list, field) = match kind {
        Kind::OpenAi | Kind::Anthropic => (&v["data"], "id"),
        Kind::Gemini => (&v["models"], "name"),
    };
    list.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m[field].as_str())
                .map(|s| s.strip_prefix("models/").unwrap_or(s).to_string())
                .collect()
        })
        .unwrap_or_default()
}

pub trait Ask {
    fn ask(&mut self, system: &str, user: &str) -> Result<String, AskError>;

    /// The next request in a chapter, carrying the earlier exchanges. Stand-ins
    /// that do not care about them answer as `ask` would.
    fn ask_after(&mut self, system: &str, earlier: &[Turn], user: &str) -> Result<String, AskError> {
        let _ = earlier;
        self.ask(system, user)
    }

    /// As `ask_after`, with pictures of the new pages' text boxes. Stand-ins
    /// that cannot look at them answer from the words.
    fn ask_seeing(&mut self, system: &str, earlier: &[Turn], user: &str, pictures: &[Picture]) -> Result<String, AskError> {
        let _ = pictures;
        self.ask_after(system, earlier, user)
    }
}

/// Hands out the addresses looked up when `Http` was made. On some phones,
/// opening a model on the neural unit breaks name lookups for the rest of the
/// app's life, so the lookup happens first and never again.
#[derive(Debug)]
struct Fixed(Vec<SocketAddr>);

impl ureq::unversioned::resolver::Resolver for Fixed {
    fn resolve(
        &self,
        _uri: &ureq::http::Uri,
        _config: &ureq::config::Config,
        _timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let mut out = self.empty();
        for a in self.0.iter().take(16) {
            out.push(*a);
        }
        Ok(out)
    }
}

/// Addresses seen for each host, kept for the life of the process.
static SEEN: std::sync::Mutex<Vec<(String, u16, Vec<SocketAddr>)>> = std::sync::Mutex::new(Vec::new());

/// Look `host` up with `lookup`, remembering what it found. When the lookup
/// fails, the addresses found earlier are used instead: on some phones,
/// opening a model on the neural unit breaks lookups for good.
pub fn resolve_with(
    host: &str,
    port: u16,
    lookup: impl Fn(&str, u16) -> std::io::Result<Vec<SocketAddr>>,
) -> Result<Vec<SocketAddr>, AskError> {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    match lookup(host, port) {
        Ok(found) if !found.is_empty() => {
            seen.retain(|(h, p, _)| !(h == host && *p == port));
            seen.push((host.to_string(), port, found.clone()));
            Ok(found)
        }
        other => {
            if let Some((_, _, a)) = seen.iter().find(|(h, p, _)| h == host && *p == port) {
                return Ok(a.clone());
            }
            let why = match other {
                Err(e) => e.to_string(),
                Ok(_) => "no addresses".into(),
            };
            Err(AskError::Network(format!("cannot find {host}: {why}")))
        }
    }
}

fn system_lookup(host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
    Ok((host, port).to_socket_addrs()?.collect())
}

/// Where requests for `p` go: (host, port).
fn endpoint(p: &Provider) -> Result<(String, u16), AskError> {
    let url = build_ask(p, "", "").url;
    let uri: ureq::http::Uri = url.parse().map_err(|_| AskError::Network(format!("not a web address: {url}")))?;
    let host = uri.host().ok_or_else(|| AskError::Network(format!("no host in {url}")))?.to_string();
    let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("http") { 80 } else { 443 });
    Ok((host, port))
}

/// Look the service up now and keep its addresses, so later requests still
/// reach it if lookups stop working. Call before any model opens.
pub fn remember(p: &Provider) -> Result<(), AskError> {
    let (host, port) = endpoint(p)?;
    resolve_with(&host, port, system_lookup).map(|_| ())
}

pub struct Http {
    p: Provider,
    agent: ureq::Agent,
    timeout: Duration,
}

/// A failed request as the person should hear it. Not getting connected at all
/// (a firewall, a wrong address) is a network problem, not a slow model.
fn from_ureq(e: ureq::Error, timeout: Duration) -> AskError {
    match e {
        ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => {
            AskError::Network("no answer from that address; check it, and that this computer may connect to it".into())
        }
        ureq::Error::Timeout(_) => AskError::TimedOut(timeout),
        e => AskError::Network(e.to_string()),
    }
}

/// Room for a model that thinks before it answers, on a few pages at once.
const TIMEOUT: Duration = Duration::from_secs(300);
const RETRIES: usize = 2;

impl Http {
    /// Look the service up now; call this before opening any model.
    pub fn new(p: Provider) -> Result<Http, AskError> {
        Self::with_timeout(p, TIMEOUT)
    }

    fn with_timeout(p: Provider, timeout: Duration) -> Result<Http, AskError> {
        let (host, port) = endpoint(&p)?;
        let addrs = resolve_with(&host, port, system_lookup)?;
        let config = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(timeout)).build();
        let agent = ureq::Agent::with_parts(config, ureq::unversioned::transport::DefaultConnector::new(), Fixed(addrs));
        Ok(Http { p, agent, timeout })
    }

    fn send(&self, r: &HttpRequest) -> Result<(u16, String), AskError> {
        let net = |e: ureq::Error| from_ureq(e, self.timeout);
        let mut resp = if r.method == "GET" {
            let mut q = self.agent.get(&r.url);
            for (k, v) in &r.headers {
                q = q.header(k, v);
            }
            q.call().map_err(net)?
        } else {
            let mut q = self.agent.post(&r.url);
            for (k, v) in &r.headers {
                q = q.header(k, v);
            }
            q.send(r.body.as_deref().unwrap_or("")).map_err(net)?
        };
        let status = resp.status().as_u16();
        let body = resp.body_mut().with_config().limit(32 << 20).read_to_string().map_err(net)?;
        Ok((status, body))
    }

    /// The models the service offers, for the settings screen.
    pub fn models(&mut self) -> Result<Vec<String>, AskError> {
        let (status, body) = self.send(&build_models(&self.p))?;
        if !(200..300).contains(&status) {
            return Err(parse_ask(self.p.kind, status, &body).unwrap_err());
        }
        Ok(parse_models(self.p.kind, &body))
    }
}

impl Ask for Http {
    fn ask(&mut self, system: &str, user: &str) -> Result<String, AskError> {
        self.ask_after(system, &[], user)
    }

    fn ask_after(&mut self, system: &str, earlier: &[Turn], user: &str) -> Result<String, AskError> {
        self.ask_seeing(system, earlier, user, &[])
    }

    fn ask_seeing(&mut self, system: &str, earlier: &[Turn], user: &str, pictures: &[Picture]) -> Result<String, AskError> {
        let r = build_request(&self.p, system, earlier, user, pictures);
        let mut last = None;
        for attempt in 0..=RETRIES {
            if attempt > 0 {
                std::thread::sleep(Duration::from_secs(2 * attempt as u64));
            }
            match self.send(&r).and_then(|(s, b)| parse_ask(self.p.kind, s, &b)) {
                Ok(t) => return Ok(t),
                Err(e) if e.is_retryable() => last = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap())
    }
}

/// Send one tiny request to prove the address, key and model work.
pub fn check(p: &Provider) -> Result<(), AskError> {
    Http::new(p.clone())?.ask("Answer with the single word OK.", "Are you there?").map(|_| ())
}

#[cfg(test)]
mod timeout_tests {
    use super::*;

    /// A service that takes the request and never answers.
    fn silent_server() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for s in l.incoming().flatten() {
                held.push(s);
            }
        });
        port
    }

    #[test]
    fn a_slow_service_times_out_once() {
        let port = silent_server();
        let p = Provider { kind: Kind::OpenAi, address: format!("http://127.0.0.1:{port}"), key: "k".into(), model: "m".into(), effort: None };
        let mut h = Http::with_timeout(p, Duration::from_millis(300)).unwrap();
        let t = std::time::Instant::now();
        let e = h.ask("s", "u").unwrap_err();
        assert!(matches!(e, AskError::TimedOut(_)), "{e:?}");
        assert!(!e.is_retryable());
        assert!(t.elapsed() < Duration::from_secs(2), "retried: {:?}", t.elapsed());
        assert!(e.to_string().contains("took too long"), "{e}");
    }

    /// A computer that can't reach the service at all (a firewall that drops the
    /// connection) is told so, not that the model was slow.
    #[test]
    fn a_service_that_cannot_be_reached_is_not_called_slow() {
        let e = from_ureq(ureq::Error::Timeout(ureq::Timeout::Connect), Duration::from_secs(300));
        assert!(matches!(e, AskError::Network(_)), "{e:?}");
        assert!(e.is_retryable());
        assert!(e.to_string().starts_with("could not reach the service"), "{e}");
        let slow = from_ureq(ureq::Error::Timeout(ureq::Timeout::Global), Duration::from_secs(300));
        assert_eq!(slow.to_string(), "the service took too long to answer (over 5 minutes)");
    }
}
