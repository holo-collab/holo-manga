//! Anime on iPhone: what sits between the app's shared player screens and a converted module.
//! The module lists an episode's servers and videos as JSON (see `holo_ext_wasm::engine`); the
//! app asks later for a lazy server's videos and for a video's address by its token only, so the
//! tokens it is given carry the source they came from.

use serde_json::{Value, json};

/// A module's token with the source it belongs to (`s<source>|<token>`).
pub fn wrap(source: i64, token: &str) -> String {
    format!("s{source}|{token}")
}

/// The source and the module's own token of a wrapped one.
pub fn unwrap(token: &str) -> Option<(i64, &str)> {
    let (s, rest) = token.strip_prefix('s')?.split_once('|')?;
    Some((s.parse().ok()?, rest))
}

fn wrap_video(source: i64, v: &mut Value) {
    if let Some(t) = v["token"].as_str().map(String::from) {
        v["token"] = json!(wrap(source, &t));
    }
}

/// The servers of an episode with every token wrapped; text that is not the JSON array of servers is left as it is.
pub fn wrap_servers(source: i64, text: &str) -> String {
    let Ok(Value::Array(mut servers)) = serde_json::from_str::<Value>(text) else { return text.to_string() };
    for s in servers.iter_mut() {
        wrap_video(source, s);
        if let Some(videos) = s["videos"].as_array_mut() {
            videos.iter_mut().for_each(|v| wrap_video(source, v));
        }
    }
    Value::Array(servers).to_string()
}

/// The videos of a lazy server with their tokens wrapped.
pub fn wrap_videos(source: i64, text: &str) -> String {
    let Ok(Value::Array(mut videos)) = serde_json::from_str::<Value>(text) else { return text.to_string() };
    videos.iter_mut().for_each(|v| wrap_video(source, v));
    Value::Array(videos).to_string()
}

/// One resolved video with its token wrapped.
pub fn wrap_one(source: i64, text: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(text) else { return text.to_string() };
    wrap_video(source, &mut v);
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_keeps_its_source_and_gives_the_modules_own_back() {
        assert_eq!(wrap(91, "h|0"), "s91|h|0");
        assert_eq!(unwrap("s91|h|0"), Some((91, "h|0")));
        assert_eq!(unwrap("s-5|x"), Some((-5, "x")));
        assert_eq!(unwrap("tio|abc"), None);
        assert_eq!(unwrap("s9"), None);
        assert_eq!(unwrap("sx|a"), None);
    }

    #[test]
    fn servers_videos_and_a_resolved_video_carry_wrapped_tokens() {
        let servers = r#"[{"name":"A","token":"h|0","lazy":false,"videos":[{"token":"v|0","url":"u"}]},{"name":"B","token":"h|1","lazy":true,"videos":[]}]"#;
        let v: Value = serde_json::from_str(&wrap_servers(7, servers)).unwrap();
        assert_eq!((v[0]["token"].as_str(), v[0]["videos"][0]["token"].as_str(), v[1]["token"].as_str()), (Some("s7|h|0"), Some("s7|v|0"), Some("s7|h|1")));
        assert_eq!(v[0]["videos"][0]["url"], "u", "the rest is as the module gave it");
        let l: Value = serde_json::from_str(&wrap_videos(7, r#"[{"token":"v|1","title":"720p"}]"#)).unwrap();
        assert_eq!(l[0]["token"], "s7|v|1");
        let one: Value = serde_json::from_str(&wrap_one(7, r#"{"token":"v|1","url":"u"}"#)).unwrap();
        assert_eq!(one["token"], "s7|v|1");
        // Not JSON: left alone, so the app sees the module's own words.
        assert_eq!(wrap_servers(7, "nope"), "nope");
    }
}
