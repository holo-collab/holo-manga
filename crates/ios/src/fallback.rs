//! Which player plays a video: Apple's (the default: battery, HLS downloads, AirPlay) or the fallback (libmpv with
//! FFmpeg and dav1d), which takes over for what Apple's cannot play. The rules here are plain functions so they can
//! be tested without a phone; `video.rs` and `app.rs` use them.

use serde_json::{Value, json};

/// Containers and sound formats Apple's player is not given a chance with (it can't open them).
const FALLBACK_EXTENSIONS: [&str; 12] = ["mkv", "mka", "webm", "mpd", "avi", "flv", "wmv", "ogv", "ogg", "oga", "opus", "flac"];

/// The file ending of an address (lower case, no query), "" when it has none.
fn extension(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let name = path.rsplit('/').next().unwrap_or("");
    name.rsplit_once('.').map(|p| p.1.to_lowercase()).unwrap_or_default()
}

/// True when the address is for a container Apple's player cannot open, so the fallback player starts it at once.
pub fn needs_fallback_from_start(url: &str) -> bool {
    FALLBACK_EXTENSIONS.contains(&extension(url).as_str())
}

/// True when external subtitle text is an ASS/SSA script that needs libass for full styling, animation, and CJK.
pub fn is_ass_subtitle(text: &str) -> bool {
    let head = text.trim_start_matches('\u{feff}');
    let end = head.floor_char_boundary(head.len().min(4096));
    let sample = &head[..end];
    sample.contains("[Script Info]")
        || sample.contains("[V4+ Styles]")
        || sample.contains("[V4 Styles]")
        || sample.contains("[Events]")
        || sample.starts_with("Dialogue:")
        || sample.contains("\nDialogue:")
}

/// True when Apple's player failed with something the fallback might get past: any refusal of the codec or container
/// (what it says varies: "Cannot Open", "Operation Stopped", the AV1 message of this app), but not a plain network
/// error (offline, timed out, host not found), which the fallback would meet too.
pub fn retry_with_fallback(error: &str) -> bool {
    let e = error.to_lowercase();
    if e.trim().is_empty() {
        return false;
    }
    !["offline", "timed out", "connection was lost", "could not be found", "cannot find host", "cancelled", "canceled", "server returned", "http 4", "http 5", "not allowed"]
        .iter()
        .any(|k| e.contains(k))
}

/// mpv's track list (its JSON) as the app's: `{"sub":id|null,"audio":id|null,"tracks":[{"id","kind","lang","label"}]}`
/// with sound numbered 1000 + position and subtitles 2000 + position (the same numbers Apple's player gives), the
/// forced-only subtitles left out and the track the player has selected marked.
pub fn tracks_json(raw: &str, external_names: &[String]) -> Option<String> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let list = v.as_array()?;
    let (mut tracks, mut audio, mut sub) = (Vec::new(), Value::Null, Value::Null);
    let (mut ai, mut si, mut ext) = (0, 0, 0);
    for t in list {
        let kind = t["type"].as_str().unwrap_or("");
        let selected = t["selected"].as_bool().unwrap_or(false);
        let (id, k) = match kind {
            "audio" => {
                ai += 1;
                (1000 + ai - 1, "audio")
            }
            "sub" => {
                if t["forced"].as_bool().unwrap_or(false) || t["external"].as_bool().unwrap_or(false) {
                    continue;
                }
                si += 1;
                (2000 + si - 1, "sub")
            }
            _ => continue,
        };
        let mut lang = t["lang"].as_str().unwrap_or("").to_string();
        // Sound the app added from separate lists (the stream's own names for them are just "m3u8").
        let named = (k == "audio" && t["external"].as_bool().unwrap_or(false)).then(|| {
            ext += 1;
            external_names.get(ext - 1).filter(|n| !n.is_empty()).cloned()
        });
        let label = if let Some(Some(n)) = named {
            if lang.is_empty() {
                lang = code_for_name(&n).to_string();
            }
            n
        } else { match (t["title"].as_str().filter(|s| !s.is_empty()), language_name(&lang)) {
            (Some(title), _) => title.to_string(),
            (None, Some(name)) => name.to_string(),
            (None, None) => format!("Track {}", if k == "audio" { ai } else { si }),
        } };
        if selected {
            if k == "audio" { audio = json!(id) } else { sub = json!(id) }
        }
        tracks.push(json!({"id": id, "kind": k, "lang": lang.as_str(), "label": label}));
    }
    Some(json!({"sub": sub, "audio": audio, "tracks": tracks}).to_string())
}

/// The two-letter code for a language's English name ("" when not one of the usual).
fn code_for_name(name: &str) -> &'static str {
    ["ja", "en", "es", "pt", "fr", "de", "it", "ru", "ar", "ko", "zh", "id", "th", "vi", "tr", "pl"]
        .into_iter()
        .find(|c| language_name(c).is_some_and(|n| n.eq_ignore_ascii_case(name)))
        .unwrap_or("")
}

/// mpv's own track number for the app's `id` (1000 + position for sound, 2000 + position for subtitles).
pub fn mpv_track_id(raw: &str, id: i64) -> Option<i64> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let want = if id >= 2000 { "sub" } else { "audio" };
    let pos = (if id >= 2000 { id - 2000 } else { id - 1000 }) as usize;
    v.as_array()?
        .iter()
        .filter(|t| {
            t["type"].as_str() == Some(want)
                && !(want == "sub" && (t["forced"].as_bool().unwrap_or(false) || t["external"].as_bool().unwrap_or(false)))
        })
        .nth(pos)
        .and_then(|t| t["id"].as_i64())
}

fn language_name(code: &str) -> Option<&'static str> {
    Some(match code.to_lowercase().as_str() {
        "ja" | "jpn" | "jp" => "Japanese",
        "en" | "eng" => "English",
        "it" | "ita" => "Italian",
        "es" | "spa" => "Spanish",
        "fr" | "fre" | "fra" => "French",
        "de" | "ger" | "deu" => "German",
        "pt" | "por" => "Portuguese",
        "id" | "ind" => "Indonesian",
        "ru" | "rus" => "Russian",
        "ko" | "kor" => "Korean",
        "zh" | "chi" | "zho" => "Chinese",
        "ar" | "ara" => "Arabic",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn containers_apple_cannot_open_go_to_the_fallback_at_once() {
        for u in ["https://h/a.mkv", "https://h/a.WEBM?x=1", "https://h/manifest.mpd", "https://h/s.flac", "https://h/s.opus#t=3"] {
            assert!(needs_fallback_from_start(u), "{u}");
        }
        for u in ["https://h/a.mp4", "https://h/a.m3u8?token=1", "https://h/stream", "file:///x/video.mov", "https://h/mkv/a.mp4"] {
            assert!(!needs_fallback_from_start(u), "{u}");
        }
    }

    #[test]
    fn applys_own_refusals_retry_but_network_errors_do_not() {
        assert!(retry_with_fallback("This iPhone can't play AV1 video. Try another server or quality"));
        assert!(retry_with_fallback("Cannot Open (The operation couldn't be completed.)"));
        assert!(retry_with_fallback("Cannot Decode"));
        assert!(retry_with_fallback("Operation Stopped"));
        assert!(!retry_with_fallback("The Internet connection appears to be offline."));
        assert!(!retry_with_fallback("The request timed out."));
        assert!(!retry_with_fallback("Server returned 403"));
        assert!(!retry_with_fallback(""));
    }

    const RAW: &str = r#"[
        {"id":1,"type":"video","codec":"av1","selected":true},
        {"id":1,"type":"audio","lang":"jpn","selected":true},
        {"id":2,"type":"audio","lang":"eng","title":"English 5.1","selected":false},
        {"id":1,"type":"sub","lang":"eng","selected":false},
        {"id":2,"type":"sub","lang":"fre","forced":true},
        {"id":3,"type":"sub","selected":true}]"#;

    #[test]
    fn sound_from_separate_lists_is_named_after_the_source_languages() {
        let raw = r#"[{"id":1,"type":"audio","external":true,"title":"m3u8"},{"id":2,"type":"audio","external":true,"title":"m3u8"}]"#;
        let j: Value = serde_json::from_str(&tracks_json(raw, &["Japanese".into(), "English".into()]).unwrap()).unwrap();
        let t = j["tracks"].as_array().unwrap();
        assert_eq!((t[0]["label"].as_str(), t[0]["lang"].as_str()), (Some("Japanese"), Some("ja")));
        assert_eq!((t[1]["label"].as_str(), t[1]["lang"].as_str()), (Some("English"), Some("en")));
    }

    #[test]
    fn mpv_tracks_get_the_apple_numbers_names_and_the_selection() {
        let j: Value = serde_json::from_str(&tracks_json(RAW, &[]).unwrap()).unwrap();
        assert_eq!((j["audio"].as_i64(), j["sub"].as_i64()), (Some(1000), Some(2001)));
        let t = j["tracks"].as_array().unwrap();
        assert_eq!(t.len(), 4, "the video and the forced subtitle are left out");
        assert_eq!((t[0]["id"].as_i64(), t[0]["kind"].as_str(), t[0]["label"].as_str()), (Some(1000), Some("audio"), Some("Japanese")));
        assert_eq!(t[1]["label"].as_str(), Some("English 5.1"));
        assert_eq!((t[2]["id"].as_i64(), t[2]["label"].as_str()), (Some(2000), Some("English")));
        assert_eq!(t[3]["label"].as_str(), Some("Track 2"));
        assert!(tracks_json("not json", &[]).is_none());
    }

    #[test]
    fn the_apps_track_number_maps_back_to_mpvs() {
        assert_eq!(mpv_track_id(RAW, 1000), Some(1));
        assert_eq!(mpv_track_id(RAW, 1001), Some(2));
        assert_eq!(mpv_track_id(RAW, 2000), Some(1));
        assert_eq!(mpv_track_id(RAW, 2001), Some(3), "the forced one is not counted");
        assert_eq!(mpv_track_id(RAW, 2002), None);
    }

    #[test]
    fn external_ass_is_detected_and_omitted_from_embedded_tracks() {
        assert!(is_ass_subtitle("\u{feff}[Script Info]\nTitle: Test\n"));
        assert!(is_ass_subtitle("[Events]\nDialogue: 0,0:00:00.00,0:00:05.00,Default,,0,0,0,,Hi"));
        assert!(!is_ass_subtitle("WEBVTT\n\n00:00:01.000 --> 00:00:04.000\nHello"));
        assert!(!is_ass_subtitle("1\n00:00:01,000 --> 00:00:04,000\nHello"));
        let raw = r#"[
            {"id":1,"type":"sub","lang":"eng","selected":false},
            {"id":2,"type":"sub","external":true,"title":"holo-ext-sub-1.ass","selected":true},
            {"id":3,"type":"sub","lang":"jpn","selected":false}]"#;
        let j: Value = serde_json::from_str(&tracks_json(raw, &[]).unwrap()).unwrap();
        let t = j["tracks"].as_array().unwrap();
        assert_eq!(t.len(), 2, "external sub-add track is omitted");
        assert_eq!(mpv_track_id(raw, 2000), Some(1));
        assert_eq!(mpv_track_id(raw, 2001), Some(3));
        assert_eq!(mpv_track_id(raw, 2002), None);
    }
}
