//! Request shapes and reply reading for each service. No network.

use holo_translate::provider::{self, AskError, Kind, Provider};
use serde_json::Value;

fn p(kind: Kind, address: &str) -> Provider {
    Provider { kind, address: address.into(), key: "k".into(), model: "m".into(), effort: None }
}

fn header<'a>(r: &'a provider::HttpRequest, name: &str) -> Option<&'a str> {
    r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

fn body(r: &provider::HttpRequest) -> Value {
    serde_json::from_str(r.body.as_deref().unwrap()).unwrap()
}

#[test]
fn openai_request_shape() {
    for addr in ["https://example.test", "https://example.test/"] {
        let r = provider::build_ask(&p(Kind::OpenAi, addr), "SYS", "USER");
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "https://example.test/v1/chat/completions");
        assert_eq!(header(&r, "Authorization"), Some("Bearer k"));
        let b = body(&r);
        assert_eq!(b["model"], "m");
        assert_eq!(b["messages"][0]["role"], "system");
        assert_eq!(b["messages"][0]["content"], "SYS");
        assert_eq!(b["messages"][1]["role"], "user");
        assert_eq!(b["messages"][1]["content"], "USER");
        assert_eq!(b["messages"].as_array().unwrap().len(), 2);
    }
}

#[test]
fn anthropic_request_shape() {
    let r = provider::build_ask(&p(Kind::Anthropic, ""), "SYS", "USER");
    assert_eq!(r.url, "https://api.anthropic.com/v1/messages");
    assert_eq!(header(&r, "x-api-key"), Some("k"));
    assert_eq!(header(&r, "anthropic-version"), Some("2026-10-21"));
    let b = body(&r);
    assert_eq!(b["model"], "m");
    assert!(b["max_tokens"].as_u64().unwrap() > 0);
    assert_eq!(b["system"][0]["text"], "SYS");
    assert_eq!(b["messages"].as_array().unwrap().len(), 1);
    assert_eq!(b["messages"][0]["role"], "user");
    assert_eq!(b["messages"][0]["content"][0]["text"], "USER");
    assert!(b.get("temperature").is_none());
}

#[test]
fn gemini_request_shape() {
    let r = provider::build_ask(&p(Kind::Gemini, ""), "SYS", "USER");
    assert_eq!(r.url, "https://generativelanguage.googleapis.com/v1beta/models/m:generateContent");
    assert_eq!(header(&r, "x-goog-api-key"), Some("k"));
    let b = body(&r);
    assert_eq!(b["systemInstruction"]["parts"][0]["text"], "SYS");
    assert_eq!(b["contents"][0]["parts"][0]["text"], "USER");
}

#[test]
fn replies_are_read() {
    let ok = r#"{"choices":[{"message":{"role":"assistant","content":"1-1 Hello"},"finish_reason":"stop"}]}"#;
    assert_eq!(provider::parse_ask(Kind::OpenAi, 200, ok).unwrap(), "1-1 Hello");
    let ok = r#"{"content":[{"type":"text","text":"1-1 Hel"},{"type":"text","text":"lo"}],"stop_reason":"end_turn"}"#;
    assert_eq!(provider::parse_ask(Kind::Anthropic, 200, ok).unwrap(), "1-1 Hello");
    let ok = r#"{"candidates":[{"content":{"parts":[{"text":"1-1 Hello"}],"role":"model"},"finishReason":"STOP"}]}"#;
    assert_eq!(provider::parse_ask(Kind::Gemini, 200, ok).unwrap(), "1-1 Hello");

    let refused = r#"{"content":[],"stop_reason":"refusal"}"#;
    assert!(matches!(provider::parse_ask(Kind::Anthropic, 200, refused), Err(AskError::Refused(_))));

    let err = r#"{"error":{"message":"nope"}}"#;
    for kind in [Kind::OpenAi, Kind::Anthropic, Kind::Gemini] {
        assert!(matches!(provider::parse_ask(kind, 401, err), Err(AskError::Auth(_))));
        let e = provider::parse_ask(kind, 429, err).unwrap_err();
        assert!(matches!(e, AskError::RateLimited(_)) && e.is_retryable());
        let e = provider::parse_ask(kind, 503, err).unwrap_err();
        assert!(matches!(e, AskError::Service(503, _)) && e.is_retryable());
        let e = provider::parse_ask(kind, 400, err).unwrap_err();
        assert!(!e.is_retryable());
    }
    assert!(matches!(provider::parse_ask(Kind::OpenAi, 200, "not json"), Err(AskError::Garbled(_))));
}

#[test]
fn model_lists_are_read() {
    let openai = r#"{"object":"list","data":[{"id":"gpt-x"},{"id":"local-27b"}]}"#;
    assert_eq!(provider::parse_models(Kind::OpenAi, openai), vec!["gpt-x", "local-27b"]);
    let anthropic = r#"{"data":[{"type":"model","id":"claude-a"},{"type":"model","id":"claude-b"}],"has_more":false}"#;
    assert_eq!(provider::parse_models(Kind::Anthropic, anthropic), vec!["claude-a", "claude-b"]);
    let gemini = r#"{"models":[{"name":"models/gemini-a"},{"name":"models/gemini-b"}]}"#;
    assert_eq!(provider::parse_models(Kind::Gemini, gemini), vec!["gemini-a", "gemini-b"]);
    assert!(provider::parse_models(Kind::OpenAi, "garbage").is_empty());
}

#[test]
fn key_is_never_printed() {
    let secret = Provider { kind: Kind::OpenAi, address: "https://x".into(), key: "sk-very-secret".into(), model: "m".into(), effort: None };
    assert!(!format!("{secret:?}").contains("sk-very-secret"));
}

#[test]
fn http_talks_to_a_local_server() {
    use holo_translate::provider::{Ask, Http};
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for reply in [
            (503, r#"{"error":{"message":"busy"}}"#),
            (200, r#"{"choices":[{"message":{"content":"1-1 Hi"},"finish_reason":"stop"}]}"#),
        ] {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = vec![0u8; 65536];
            let mut got = Vec::new();
            // Read until the whole body has arrived.
            loop {
                let n = s.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if got.len() >= end + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            seen.push(String::from_utf8_lossy(&got).to_string());
            let (status, body) = reply;
            let head = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            s.write_all(head.as_bytes()).unwrap();
            s.write_all(body.as_bytes()).unwrap();
        }
        seen
    });
    let mut h = Http::new(p(Kind::OpenAi, &format!("http://localhost:{port}"))).unwrap();
    assert_eq!(h.ask("SYS", "USER").unwrap(), "1-1 Hi", "retries after 503");
    let seen = server.join().unwrap();
    assert!(seen[1].starts_with("POST /v1/chat/completions"));
    assert!(seen[1].contains("Bearer k") && seen[1].contains("USER"));
}

#[test]
fn remembered_address_is_used_when_lookup_fails() {
    use std::net::SocketAddr;
    let good: SocketAddr = "127.0.0.1:9".parse().unwrap();
    let found = provider::resolve_with("remember.test", 443, |_, _| Ok(vec![good])).unwrap();
    assert_eq!(found, vec![good]);
    let again = provider::resolve_with("remember.test", 443, |_, _| Err(std::io::Error::other("no lookups"))).unwrap();
    assert_eq!(again, vec![good], "the address seen before is used");
    let never = provider::resolve_with("never-seen.test", 443, |_, _| Err(std::io::Error::other("no lookups")));
    assert!(matches!(never, Err(AskError::Network(_))));
}

fn earlier() -> Vec<provider::Turn> {
    vec![provider::Turn { user: "U1".into(), assistant: "A1".into() }, provider::Turn { user: "U2".into(), assistant: "A2".into() }]
}

#[test]
fn openai_conversation_carries_earlier_turns_in_order() {
    let r = provider::build_conversation(&p(Kind::OpenAi, "https://example.test"), "SYS", &earlier(), "U3");
    let b = body(&r);
    let roles: Vec<&str> = b["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "user", "assistant", "user"]);
    let text: Vec<&str> = b["messages"].as_array().unwrap().iter().map(|m| m["content"].as_str().unwrap()).collect();
    assert_eq!(text, ["SYS", "U1", "A1", "U2", "A2", "U3"]);
}

#[test]
fn anthropic_conversation_marks_where_to_cache() {
    let r = provider::build_conversation(&p(Kind::Anthropic, ""), "SYS", &earlier(), "U3");
    let b = body(&r);
    assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral", "the instructions are the same for every chapter");
    let m = b["messages"].as_array().unwrap();
    let roles: Vec<&str> = m.iter().map(|x| x["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["user", "assistant", "user", "assistant", "user"]);
    assert_eq!(m[4]["content"][0]["text"], "U3");
    assert_eq!(m[4]["content"][0]["cache_control"]["type"], "ephemeral", "the newest turn ends what the next request reuses");
    assert!(m[0]["content"][0].get("cache_control").is_none(), "only two marks, well under the limit of four");
    assert_eq!(m[1]["content"][0]["text"], "A1");
}

#[test]
fn gemini_conversation_uses_model_turns() {
    let r = provider::build_conversation(&p(Kind::Gemini, ""), "SYS", &earlier(), "U3");
    let b = body(&r);
    let roles: Vec<&str> = b["contents"].as_array().unwrap().iter().map(|x| x["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["user", "model", "user", "model", "user"]);
    assert_eq!(b["contents"][3]["parts"][0]["text"], "A2");
}

#[test]
fn an_earlier_turn_is_sent_the_same_each_time() {
    // What the cache depends on: turn one reads the same in request two and request three.
    let one = &earlier()[..1];
    let two = &earlier()[..];
    for kind in [Kind::OpenAi, Kind::Anthropic, Kind::Gemini] {
        let a = body(&provider::build_conversation(&p(kind, "https://example.test"), "SYS", one, "U2"));
        let b = body(&provider::build_conversation(&p(kind, "https://example.test"), "SYS", two, "U3"));
        let list = |v: &serde_json::Value| v.get("messages").or(v.get("contents")).unwrap().as_array().unwrap().clone();
        let first = |v: &serde_json::Value| list(v).into_iter().take(if kind == Kind::OpenAi { 3 } else { 2 }).collect::<Vec<_>>();
        assert_eq!(first(&a), first(&b), "{kind:?}");
    }
}

fn pic() -> provider::Picture {
    provider::Picture { label: "3-2".into(), jpeg: vec![0xFF, 0xD8, 0xFF, 0xD9] }
}

#[test]
fn openai_sends_each_picture_after_its_label() {
    let r = provider::build_request(&p(Kind::OpenAi, "https://example.test"), "SYS", &earlier(), "USER", &[pic()]);
    let b = body(&r);
    let msgs = b["messages"].as_array().unwrap();
    assert_eq!(msgs[1]["content"], "U1", "earlier turns stay words only");
    let last = msgs.last().unwrap()["content"].as_array().unwrap();
    assert_eq!(last[0]["text"], "USER");
    assert_eq!(last[1]["text"], "Picture of 3-2:");
    assert_eq!(last[2]["type"], "image_url");
    assert_eq!(last[2]["image_url"]["url"], "data:image/jpeg;base64,/9j/2Q==");
}

#[test]
fn anthropic_sends_pictures_and_still_marks_the_end_for_the_cache() {
    let r = provider::build_request(&p(Kind::Anthropic, ""), "SYS", &earlier(), "USER", &[pic()]);
    let b = body(&r);
    let last = b["messages"].as_array().unwrap().last().unwrap()["content"].as_array().unwrap().clone();
    assert_eq!(last[0]["text"], "USER");
    assert_eq!(last[1]["text"], "Picture of 3-2:");
    assert_eq!(last[2]["type"], "image");
    assert_eq!(last[2]["source"]["type"], "base64");
    assert_eq!(last[2]["source"]["media_type"], "image/jpeg");
    assert_eq!(last[2]["source"]["data"], "/9j/2Q==");
    assert_eq!(last.last().unwrap()["cache_control"]["type"], "ephemeral");
}

#[test]
fn gemini_sends_pictures_inline() {
    let r = provider::build_request(&p(Kind::Gemini, ""), "SYS", &earlier(), "USER", &[pic()]);
    let b = body(&r);
    let parts = b["contents"].as_array().unwrap().last().unwrap()["parts"].as_array().unwrap().clone();
    assert_eq!(parts[0]["text"], "USER");
    assert_eq!(parts[1]["text"], "Picture of 3-2:");
    assert_eq!(parts[2]["inlineData"]["mimeType"], "image/jpeg");
    assert_eq!(parts[2]["inlineData"]["data"], "/9j/2Q==");
}

#[test]
fn without_pictures_the_request_is_unchanged() {
    for kind in [Kind::OpenAi, Kind::Anthropic, Kind::Gemini] {
        let a = provider::build_conversation(&p(kind, "https://example.test"), "SYS", &earlier(), "USER");
        let b = provider::build_request(&p(kind, "https://example.test"), "SYS", &earlier(), "USER", &[]);
        assert_eq!(a.body, b.body, "{kind:?}");
    }
}

fn with_effort(kind: Kind, effort: &str) -> Value {
    let mut q = p(kind, "https://x");
    q.effort = Some(effort.into());
    body(&provider::build_request(&q, "sys", &[], "hi", &[]))
}

/// Default sends nothing, so services that know no such setting keep working.
#[test]
fn reasoning_is_left_to_the_service_by_default() {
    for kind in [Kind::OpenAi, Kind::Anthropic, Kind::Gemini] {
        let b = body(&provider::build_request(&p(kind, "https://x"), "sys", &[], "hi", &[]));
        let text = b.to_string();
        for field in ["reasoning_effort", "output_config", "thinkingConfig"] {
            assert!(!text.contains(field), "{kind:?} sent {field}: {text}");
        }
    }
}

#[test]
fn openai_reasoning_effort() {
    assert_eq!(with_effort(Kind::OpenAi, "low")["reasoning_effort"], "low");
}

#[test]
fn anthropic_reasoning_effort() {
    assert_eq!(with_effort(Kind::Anthropic, "medium")["output_config"]["effort"], "medium");
}

#[test]
fn gemini_reasoning_effort() {
    assert_eq!(with_effort(Kind::Gemini, "high")["generationConfig"]["thinkingConfig"]["thinkingLevel"], "high");
}
