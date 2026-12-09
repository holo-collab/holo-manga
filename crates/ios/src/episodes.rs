//! Saving an anime episode for offline viewing: which of its videos to take, the file itself
//! (resumed from what an earlier try left), its subtitle files, and `episode.json` beside them,
//! in `downloads/s<source>/m<anime>/c<episode>/` (the same layout the Android app writes). The
//! shared player reads the folder back through `manga_core::player::downloaded_servers_json`.
//!
//! Only plain files are saved. A stream made of pieces (HLS) is not: the phone's player cannot
//! play the pieces joined into one file, so an episode that only streams says so.

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub title: String,
    pub url: String,
    pub preferred: bool,
    pub token: String,
}

pub fn looks_hls(title: &str, url: &str) -> bool {
    url.split('?').next().unwrap_or("").to_lowercase().ends_with(".m3u8") || title.to_lowercase().contains("hls")
}

/// The order to try an episode's videos: those matching the quality setting first, then plain
/// files before streams, then the extension's preferred one, then its own order.
pub fn download_order(videos: &[Candidate], quality: &str) -> Vec<usize> {
    let q = quality.trim().to_lowercase();
    let mut idx: Vec<usize> = (0..videos.len()).collect();
    idx.sort_by_key(|&i| {
        let v = &videos[i];
        (!(!q.is_empty() && v.title.to_lowercase().contains(&q)), looks_hls(&v.title, &v.url), !v.preferred)
    });
    idx
}

/// The bitrate to hand the system's downloader so a stream is saved at the quality the person chose for
/// playback: the BANDWIDTH of the largest variant whose height does not pass the quality (the smallest
/// variant when all are taller). 0 leaves the choice to the system (the largest), for a quality that is not
/// a number, a playlist with no variants, or one that already is a single stream.
pub fn hls_min_bitrate(master: &str, quality: &str) -> i64 {
    let digits: String = quality.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    let Ok(want) = digits.parse::<i64>() else { return 0 };
    let mut variants: Vec<(i64, i64)> = Vec::new();
    for line in master.lines() {
        let Some(attrs) = line.trim().strip_prefix("#EXT-X-STREAM-INF:") else { continue };
        let get = |key: &str| {
            let at = attrs.find(&format!("{key}="))?;
            if at > 0 && !attrs[..at].ends_with(',') {
                return None;
            }
            Some(attrs[at + key.len() + 1..].split(',').next().unwrap_or("").to_string())
        };
        let bw = get("BANDWIDTH").and_then(|b| b.parse::<i64>().ok()).unwrap_or(0);
        let height = get("RESOLUTION").and_then(|r| r.split('x').nth(1).and_then(|h| h.parse::<i64>().ok())).unwrap_or(0);
        if bw > 0 && height > 0 {
            variants.push((height, bw));
        }
    }
    let fit = variants.iter().filter(|v| v.0 <= want).max_by_key(|v| v.0);
    fit.or_else(|| variants.iter().min_by_key(|v| v.0)).map_or(0, |v| v.1)
}

pub fn subtitle_ext(url: &str, text: &str) -> &'static str {
    let ext = url.split('?').next().unwrap_or("").rsplit('/').next().unwrap_or("").rsplit_once('.').map(|p| p.1.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "vtt" => return "vtt",
        "ass" => return "ass",
        "ssa" => return "ssa",
        "srt" => return "srt",
        _ => {}
    }
    let head = text.trim_start_matches(['\u{feff}', ' ', '\n', '\r']);
    if head.starts_with("WEBVTT") {
        "vtt"
    } else if head.starts_with("[Script Info]") {
        "ass"
    } else {
        "srt"
    }
}

/// The candidates of a module's `videos` answer (servers with videos, lazy servers left for `hoster`).
pub fn candidates(servers_json: &str) -> (Vec<Candidate>, Vec<String>) {
    let Ok(Value::Array(servers)) = serde_json::from_str::<Value>(servers_json) else { return (Vec::new(), Vec::new()) };
    let (mut out, mut lazy) = (Vec::new(), Vec::new());
    for s in &servers {
        if s["lazy"].as_bool().unwrap_or(false) {
            lazy.push(s["token"].as_str().unwrap_or("").to_string());
        } else {
            out.extend(videos_of(&s["videos"]));
        }
    }
    (out, lazy)
}

pub fn videos_of(arr: &Value) -> Vec<Candidate> {
    arr.as_array()
        .map(|a| {
            a.iter()
                .map(|v| Candidate {
                    title: v["title"].as_str().unwrap_or("").to_string(),
                    url: v["url"].as_str().unwrap_or("").to_string(),
                    preferred: v["preferred"].as_bool().unwrap_or(false),
                    token: v["token"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What a resolved video asks for.
pub struct Chosen {
    pub title: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub subtitles: Vec<(String, String)>,
}

pub fn chosen_from(resolved_json: &str) -> Option<Chosen> {
    let v: Value = serde_json::from_str(resolved_json).ok()?;
    let url = v["url"].as_str().filter(|u| !u.is_empty())?.to_string();
    Some(Chosen {
        title: v["title"].as_str().unwrap_or("").to_string(),
        url,
        headers: v["headers"].as_object().map(|h| h.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default(),
        subtitles: v["subtitles"]
            .as_array()
            .map(|a| a.iter().filter_map(|t| Some((t["url"].as_str().filter(|u| !u.is_empty())?.to_string(), t["lang"].as_str().unwrap_or("").to_string()))).collect())
            .unwrap_or_default(),
    })
}

/// A plain file into `part/video.mp4`, resumed from what is there. `agent` has no overall time limit.
/// `progress(done_kb, total_kb)`; `cancelled()` is asked between pieces. Returns Ok(false) when the
/// address turns out to be a playlist (a stream, not a file).
pub fn download_file(
    agent: &ureq::Agent,
    c: &Chosen,
    part: &Path,
    progress: &dyn Fn(i32, i32),
    cancelled: &dyn Fn() -> bool,
) -> Result<bool, String> {
    let out = part.join("video.mp4");
    let state = part.join("size");
    let mut expected: i64 = std::fs::read_to_string(&state).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(-1);
    if expected < 0 {
        let _ = std::fs::remove_file(&out);
    }
    let mut tries = 0;
    loop {
        let have = std::fs::metadata(&out).map(|m| m.len() as i64).unwrap_or(0);
        if expected > 0 && have >= expected {
            return Ok(true);
        }
        let mut b = ureq::http::Request::builder().method("GET").uri(c.url.as_str());
        for (k, v) in &c.headers {
            if !k.eq_ignore_ascii_case("range") && !k.eq_ignore_ascii_case("accept-encoding") && !k.eq_ignore_ascii_case("host") {
                b = b.header(k.as_str(), v.as_str());
            }
        }
        if have > 0 {
            b = b.header("Range", format!("bytes={have}-"));
        }
        let req = b.body(()).map_err(|e| e.to_string())?;
        let step = (|| -> Result<(), String> {
            let resp = agent.run(req).map_err(|e| format!("couldn't reach the video: {e}"))?;
            let code = resp.status().as_u16();
            if !(200..300).contains(&code) {
                return Err(format!("HTTP {code} from the video's address"));
            }
            if resp.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.to_lowercase().contains("mpegurl")) {
                return Err("PLAYLIST".into());
            }
            let resumed = code == 206 && have > 0;
            let total: i64 = if resumed {
                resp.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(|s| s.rsplit('/').next()).and_then(|s| s.parse().ok()).unwrap_or(-1)
            } else {
                resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|s| s.parse().ok()).unwrap_or(-1)
            };
            if expected > 0 && total > 0 && total != expected {
                // A different file than last time: start over.
                let _ = std::fs::remove_file(&out);
                expected = -1;
                let _ = std::fs::remove_file(&state);
                return Ok(());
            }
            if total > 0 {
                expected = total;
                let _ = std::fs::write(&state, total.to_string());
            }
            let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(!resumed).open(&out).map_err(|e| e.to_string())?;
            if resumed {
                use std::io::Seek;
                f.seek(std::io::SeekFrom::Start(have as u64)).map_err(|e| e.to_string())?;
            }
            let mut written = if resumed { have } else { 0 };
            let mut last = written;
            let mut buf = vec![0u8; 256 * 1024];
            let mut first = !resumed;
            let mut body = resp.into_body().into_reader();
            loop {
                let n = body.read(&mut buf).map_err(|e| format!("the video broke off: {e}"))?;
                if n == 0 {
                    break;
                }
                if cancelled() {
                    return Err("Cancelled".into());
                }
                if first {
                    first = false;
                    if buf[..n.min(7)] == *b"#EXTM3U" {
                        return Err("PLAYLIST".into());
                    }
                }
                f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                written += n as i64;
                if written - last >= 1 << 20 {
                    last = written;
                    progress((written / 1024) as i32, (expected.max(0) / 1024) as i32);
                }
            }
            if expected <= 0 {
                expected = written;
            }
            progress((written / 1024) as i32, (expected.max(0) / 1024) as i32);
            Ok(())
        })();
        match step {
            Ok(()) => {}
            Err(e) if e == "PLAYLIST" => return Ok(false),
            Err(e) if e == "Cancelled" => return Err(e),
            Err(e) => {
                tries += 1;
                if tries >= 5 {
                    return Err(e);
                }
            }
        }
    }
}

/// The subtitle files into `part`; what was saved, as `[{"file","lang"}]`.
/// A small text file (a playlist) fetched with the video's headers; None when it can't be had.
pub fn fetch_text(agent: &ureq::Agent, url: &str, headers: &[(String, String)]) -> Option<String> {
    let mut b = ureq::http::Request::builder().method("GET").uri(url);
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("range") && !k.eq_ignore_ascii_case("host") {
            b = b.header(k.as_str(), v.as_str());
        }
    }
    let mut r = agent.run(b.body(()).ok()?).ok()?;
    if !r.status().is_success() {
        return None;
    }
    r.body_mut().with_config().limit(2 << 20).read_to_string().ok()
}

pub fn save_subtitles(agent: &ureq::Agent, c: &Chosen, part: &Path) -> Value {
    let mut subs = Vec::new();
    for (i, (url, lang)) in c.subtitles.iter().enumerate() {
        let mut b = ureq::http::Request::builder().method("GET").uri(url.as_str());
        for (k, v) in &c.headers {
            if !k.eq_ignore_ascii_case("range") && !k.eq_ignore_ascii_case("host") {
                b = b.header(k.as_str(), v.as_str());
            }
        }
        let got = b.body(()).map_err(|e| e.to_string()).and_then(|r| agent.run(r).map_err(|e| e.to_string())).and_then(|mut r| {
            if !r.status().is_success() {
                return Err(format!("HTTP {}", r.status().as_u16()));
            }
            r.body_mut().with_config().limit(8 << 20).read_to_string().map_err(|e| e.to_string())
        });
        match got {
            Ok(text) => {
                let name = format!("sub{i}.{}", subtitle_ext(url, &text));
                if std::fs::write(part.join(&name), text).is_ok() {
                    subs.push(json!({"file": name, "lang": lang}));
                }
            }
            Err(e) => log::info!("subtitle {lang} not saved: {e}"),
        }
    }
    Value::Array(subs)
}

/// The subtitle files into `part`, and `episode.json` naming everything.
pub fn finish(agent: &ureq::Agent, c: &Chosen, part: &Path) -> Result<(), String> {
    let subs = save_subtitles(agent, c, part);
    let doc = json!({"video": "video.mp4", "title": c.title, "subtitles": subs});
    std::fs::write(part.join("episode.json"), doc.to_string()).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(part.join("size"));
    Ok(())
}

/// The system's saved package for a downloaded stream (named in the folder's `episode.json`), if there is one.
pub fn hls_package(dir: &Path, home: &str) -> Option<PathBuf> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("episode.json")).ok()?).ok()?;
    let rel = v["hls"].as_str().filter(|r| !r.is_empty() && !r.contains(".."))?;
    Some(Path::new(home).join(rel))
}

/// Removes saved-stream packages that no episode names any more (what a failed or killed download left behind).
/// Call only when the system has no download running. Returns how many were removed.
pub fn sweep_packages(home: &str, downloads: &Path) -> usize {
    let mut kept = std::collections::HashSet::new();
    let dirs = |p: &Path| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    for source in dirs(downloads) {
        for manga in dirs(&source) {
            for ch in dirs(&manga) {
                if let Some(pkg) = hls_package(&ch, home) {
                    kept.insert(pkg);
                }
            }
        }
    }
    let mut removed = 0;
    for area in dirs(&Path::new(home).join("Library")) {
        if !area.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("com.apple.UserManagedAssets")) {
            continue;
        }
        for pkg in dirs(&area) {
            if pkg.extension().is_some_and(|e| e == "movpkg") && !kept.contains(&pkg) && std::fs::remove_dir_all(&pkg).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// A path as it goes into a `file://` address (the system names packages with a literal `%20`, so the `%` must be escaped).
fn file_url_path(p: &str) -> String {
    let mut o = String::new();
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) { o.push(b as char) } else { o.push_str(&format!("%{b:02X}")) }
    }
    o
}

/// What the player is given for a downloaded stream: the same shape as for a downloaded file, with the package's place as the video.
/// None when `episode.json` is not for a stream.
pub fn hls_servers_json(home: &str, dir: &str, episode_json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(episode_json).ok()?;
    let rel = v["hls"].as_str().filter(|r| !r.is_empty() && !r.contains(".."))?;
    let mut doc = v.clone();
    doc["video"] = json!("video");
    let mut out: Value = serde_json::from_str(&manga_core::player::downloaded_servers_json(dir, &doc.to_string())?).ok()?;
    out[0]["videos"][0]["url"] = json!(format!("file://{}/{}", file_url_path(home.trim_end_matches('/')), file_url_path(rel)));
    Some(out.to_string())
}

/// The folder an episode ends up in.
pub fn dir_for(downloads: &Path, source: i64, manga: i64, chapter: i64) -> (PathBuf, PathBuf) {
    let parent = downloads.join(format!("s{source}")).join(format!("m{manga}"));
    (parent.join(format!("c{chapter}")), parent.join(format!("c{chapter}.part")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_nobody_names_are_swept() {
        let t = std::env::temp_dir().join(format!("sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let area = t.join("Library/com.apple.UserManagedAssets.x");
        for n in ["a.movpkg", "b.movpkg"] {
            std::fs::create_dir_all(area.join(n)).unwrap();
        }
        let ch = t.join("Documents/downloads/s1/m2/c3");
        std::fs::create_dir_all(&ch).unwrap();
        std::fs::write(ch.join("episode.json"), r#"{"hls":"Library/com.apple.UserManagedAssets.x/a.movpkg"}"#).unwrap();
        assert_eq!(sweep_packages(&t.display().to_string(), &t.join("Documents/downloads")), 1);
        assert!(area.join("a.movpkg").exists() && !area.join("b.movpkg").exists());
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_saved_stream_opens_from_its_package() {
        let esc: Value = serde_json::from_str(&hls_servers_json("/h", "/d", r#"{"hls":"L/Test%20stream_1.movpkg"}"#).unwrap()).unwrap();
        assert_eq!(esc[0]["videos"][0]["url"], "file:///h/L/Test%2520stream_1.movpkg");
        let doc = r#"{"hls":"Library/a.movpkg","title":"720p","subtitles":[{"file":"sub0.vtt","lang":"en"}]}"#;
        let out: Value = serde_json::from_str(&hls_servers_json("/home/x/", "/d/s1/m2/c3", doc).unwrap()).unwrap();
        let v = &out[0]["videos"][0];
        assert_eq!(v["url"], "file:///home/x/Library/a.movpkg");
        assert_eq!(v["subtitles"][0]["url"], "file:///d/s1/m2/c3/sub0.vtt");
        assert!(hls_servers_json("/h", "/d", r#"{"video":"video.mp4"}"#).is_none());
        assert!(hls_servers_json("/h", "/d", r#"{"hls":"../x"}"#).is_none());
    }

    fn c(title: &str, url: &str, preferred: bool) -> Candidate {
        Candidate { title: title.into(), url: url.into(), preferred, token: String::new() }
    }

    #[test]
    fn the_quality_asked_for_comes_first_then_files_before_streams_then_the_preferred() {
        let v = [c("HLS auto", "https://x/a.m3u8", true), c("720p", "https://x/b.mp4", false), c("1080p", "https://x/c.mp4", true), c("480p", "https://x/d.mp4", false)];
        assert_eq!(download_order(&v, "720"), vec![1, 2, 3, 0]);
        assert_eq!(download_order(&v, ""), vec![2, 1, 3, 0]);
        assert!(looks_hls("x", "https://x/a.m3u8?t=1") && !looks_hls("720p", "https://x/b.mp4"));
    }

    #[test]
    fn subtitle_files_get_the_extension_their_text_says() {
        assert_eq!(subtitle_ext("https://x/s.VTT?a=1", ""), "vtt");
        assert_eq!(subtitle_ext("https://x/sub", "\u{feff}WEBVTT\n"), "vtt");
        assert_eq!(subtitle_ext("https://x/sub", "[Script Info]\n"), "ass");
        assert_eq!(subtitle_ext("https://x/sub", "1\n00:00"), "srt");
    }

    #[test]
    fn servers_and_a_resolved_video_are_read() {
        let (v, lazy) = candidates(r#"[{"name":"A","token":"h","lazy":false,"videos":[{"token":"t1","title":"720p","url":"u1","preferred":true}]},{"name":"B","token":"h2","lazy":true,"videos":[]}]"#);
        assert_eq!((v.len(), v[0].token.as_str(), lazy), (1, "t1", vec!["h2".to_string()]));
        let ch = chosen_from(r#"{"title":"720p","url":"https://x/v.mp4","headers":{"Referer":"https://s/"},"subtitles":[{"url":"https://x/e.vtt","lang":"en"},{"url":"","lang":"x"}]}"#).unwrap();
        assert_eq!((ch.headers.len(), ch.subtitles.len()), (1, 1));
        assert!(chosen_from(r#"{"url":""}"#).is_none());
    }

    #[test]
    fn a_stream_is_saved_at_the_quality_chosen_not_always_the_largest() {
        let m = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=3080000,RESOLUTION=1920x1080\nh.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=1500000,AVERAGE-BANDWIDTH=1400000,RESOLUTION=1280x720\nm.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=600000,RESOLUTION=640x360\nl.m3u8\n";
        assert_eq!(hls_min_bitrate(m, "720"), 1_500_000);
        assert_eq!(hls_min_bitrate(m, "720p"), 1_500_000);
        assert_eq!(hls_min_bitrate(m, "1080"), 3_080_000);
        assert_eq!(hls_min_bitrate(m, "480"), 600_000, "the largest that does not pass it");
        assert_eq!(hls_min_bitrate(m, "240"), 600_000, "all taller: the smallest");
        assert_eq!(hls_min_bitrate(m, ""), 0, "no choice: the system takes the largest as before");
        assert_eq!(hls_min_bitrate(m, "best"), 0);
        assert_eq!(hls_min_bitrate("#EXTM3U\n#EXTINF:4,\na.ts\n", "720"), 0, "not a master playlist");
    }
}
