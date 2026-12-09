//! A stream whose sound is listed as separate playlists (an anime source's "audio" list): Apple's
//! player only plays such sound when one master playlist names the picture and the sound
//! together. `with_audio` makes that master text from the picture's own playlist, with every
//! address made complete, so it can be saved as a file and opened in place of the stream.

use crate::player::Track;

const GROUP: &str = "holo-audio";

/// `rel` as a complete address, against the playlist's own address `base`.
pub fn absolute(base: &str, rel: &str) -> String {
    let rel = rel.trim();
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    if let Some(rest) = rel.strip_prefix("//") {
        let scheme = base[..scheme_end].trim_end_matches('/');
        return format!("{}//{rest}", if scheme.is_empty() { "https:" } else { scheme });
    }
    let origin_end = base[scheme_end..].find('/').map(|i| i + scheme_end).unwrap_or(base.len());
    if rel.starts_with('/') {
        return format!("{}{rel}", &base[..origin_end]);
    }
    let dir_end = base.rfind('/').filter(|i| *i >= origin_end).unwrap_or(origin_end);
    format!("{}/{rel}", &base[..dir_end])
}

/// A language name as the two-letter code the player lists it under ("" when not known).
fn code(lang: &str) -> &'static str {
    match lang.trim().to_lowercase().as_str() {
        "japanese" | "ja" | "jpn" | "jp" => "ja",
        "english" | "en" | "eng" => "en",
        "italian" | "it" | "ita" => "it",
        "spanish" | "es" | "spa" => "es",
        "french" | "fr" | "fra" => "fr",
        "german" | "de" | "deu" => "de",
        "portuguese" | "pt" | "por" => "pt",
        "indonesian" | "id" | "ind" => "id",
        "russian" | "ru" | "rus" => "ru",
        "korean" | "ko" | "kor" => "ko",
        "chinese" | "zh" | "zho" => "zh",
        "arabic" | "ar" | "ara" => "ar",
        _ => "",
    }
}

fn quoted(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '"' | '\n' | '\r' | ',')).collect()
}

/// Makes every `URI="..."` of a tag line a complete address.
fn absolute_uris(line: &str, base: &str) -> String {
    let Some(i) = line.find("URI=\"") else { return line.to_string() };
    let start = i + 5;
    let Some(len) = line[start..].find('"') else { return line.to_string() };
    format!("{}{}{}", &line[..start], absolute(base, &line[start..start + len]), absolute_uris(&line[start + len..], base))
}

/// The master playlist text naming `playlist` (fetched from `base`) and the `audio` playlists as
/// alternate sound. None when `playlist` isn't a playlist, has no sound to add, or already names
/// sound of its own (that sound is then left alone).
pub fn with_audio(playlist: &str, base: &str, audio: &[Track]) -> Option<String> {
    let audio: Vec<&Track> = audio.iter().filter(|t| t.url.starts_with("http")).collect();
    if audio.is_empty() || !playlist.trim_start().starts_with("#EXTM3U") || playlist.contains("TYPE=AUDIO") {
        return None;
    }
    let mut media = String::new();
    let mut names: Vec<String> = Vec::new();
    for (i, t) in audio.iter().enumerate() {
        let mut name = quoted(t.lang.trim());
        if name.is_empty() {
            name = format!("Audio {}", i + 1);
        }
        while names.contains(&name) {
            name.push('+');
        }
        names.push(name.clone());
        let lang = code(&t.lang);
        media.push_str(&format!(
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"{GROUP}\",NAME=\"{name}\",{}DEFAULT={},AUTOSELECT=YES,URI=\"{}\"\n",
            if lang.is_empty() { String::new() } else { format!("LANGUAGE=\"{lang}\",") },
            if i == 0 { "YES" } else { "NO" },
            absolute(base, &t.url),
        ));
    }
    let mut out = String::from("#EXTM3U\n");
    if playlist.contains("#EXT-X-STREAM-INF") {
        // The picture's own master: its variants gain the sound group.
        out.push_str(&media);
        let mut after_inf = false;
        for line in playlist.lines().map(str::trim_end).skip_while(|l| l.trim().is_empty() || l.starts_with("#EXTM3U")) {
            if line.starts_with("#EXT-X-STREAM-INF") {
                out.push_str(&format!("{line},AUDIO=\"{GROUP}\"\n"));
                after_inf = true;
            } else if line.starts_with('#') {
                out.push_str(&absolute_uris(line, base));
                out.push('\n');
            } else if !line.trim().is_empty() {
                out.push_str(&if after_inf { absolute(base, line) } else { line.to_string() });
                out.push('\n');
                after_inf = false;
            }
        }
    } else if playlist.contains("#EXTINF") {
        // The picture's own playlist is one stream: it becomes the one variant.
        out.push_str(&media);
        out.push_str(&format!("#EXT-X-STREAM-INF:BANDWIDTH=10000000,AUDIO=\"{GROUP}\"\n{}\n", base.trim()));
    } else {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(lang: &str, url: &str) -> Track {
        Track { url: url.into(), lang: lang.into() }
    }

    #[test]
    fn addresses_are_made_complete() {
        let b = "https://h.example/a/b/playlist.m3u8?x=1";
        assert_eq!(absolute(b, "https://o/z.m3u8"), "https://o/z.m3u8");
        assert_eq!(absolute(b, "seg/1.ts"), "https://h.example/a/b/seg/1.ts");
        assert_eq!(absolute(b, "/root.m3u8"), "https://h.example/root.m3u8");
        assert_eq!(absolute(b, "//cdn.example/q.ts"), "https://cdn.example/q.ts");
        assert_eq!(absolute("https://h.example", "x.m3u8"), "https://h.example/x.m3u8");
    }

    #[test]
    fn a_plain_stream_playlist_becomes_one_variant_with_both_languages() {
        let pl = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nseg0.ts\n#EXT-X-ENDLIST\n";
        let audio = [tr("Japanese", "https://h.example/a/ja.m3u8"), tr("English", "https://h.example/a/en.m3u8")];
        let m = with_audio(pl, "https://h.example/v/playlist.m3u8", &audio).unwrap();
        assert!(m.starts_with("#EXTM3U\n"));
        assert!(m.contains("NAME=\"Japanese\",LANGUAGE=\"ja\",DEFAULT=YES,AUTOSELECT=YES,URI=\"https://h.example/a/ja.m3u8\""), "{m}");
        assert!(m.contains("NAME=\"English\",LANGUAGE=\"en\",DEFAULT=NO"), "{m}");
        assert!(m.ends_with("AUDIO=\"holo-audio\"\nhttps://h.example/v/playlist.m3u8\n"), "{m}");
        assert!(!m.contains("seg0.ts"), "the picture's own playlist is named, not copied");
    }

    #[test]
    fn a_master_playlist_keeps_its_variants_and_gains_the_sound_group() {
        let pl = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\n360/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2000000\nhttps://c.example/720.m3u8\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"En\",URI=\"subs/en.m3u8\"\n";
        let m = with_audio(pl, "https://h.example/v/master.m3u8", &[tr("English", "https://h.example/a/en.m3u8")]).unwrap();
        assert!(m.contains("RESOLUTION=640x360,AUDIO=\"holo-audio\"\nhttps://h.example/v/360/index.m3u8\n"), "{m}");
        assert!(m.contains("BANDWIDTH=2000000,AUDIO=\"holo-audio\"\nhttps://c.example/720.m3u8\n"), "{m}");
        assert!(m.contains("URI=\"https://h.example/v/subs/en.m3u8\""), "{m}");
        assert_eq!(m.matches("#EXTM3U").count(), 1);
    }

    #[test]
    fn nothing_is_made_when_there_is_nothing_to_add() {
        let pl = "#EXTM3U\n#EXTINF:6,\ns.ts\n";
        assert!(with_audio(pl, "https://h/p.m3u8", &[]).is_none());
        assert!(with_audio("<html>blocked</html>", "https://h/p.m3u8", &[tr("English", "https://h/a.m3u8")]).is_none());
        let own = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x\",URI=\"x.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\"\nv.m3u8\n";
        assert!(with_audio(own, "https://h/p.m3u8", &[tr("English", "https://h/a.m3u8")]).is_none(), "the stream's own sound is left alone");
    }

    #[test]
    fn names_are_unique_and_safe() {
        let pl = "#EXTM3U\n#EXTINF:6,\ns.ts\n";
        let m = with_audio(pl, "https://h/p.m3u8", &[tr("English", "https://h/a.m3u8"), tr("English", "https://h/b.m3u8"), tr("", "https://h/c.m3u8"), tr("a\"b,c", "https://h/d.m3u8")]).unwrap();
        assert!(m.contains("NAME=\"English\"") && m.contains("NAME=\"English+\"") && m.contains("NAME=\"Audio 3\"") && m.contains("NAME=\"abc\""), "{m}");
    }
}
