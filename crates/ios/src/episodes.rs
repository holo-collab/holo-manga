//! Saving an anime episode for offline viewing: which of its videos to take, the file itself
//! (resumed from what an earlier try left), its subtitle files, and `episode.json` beside them,
//! in `downloads/s<source>/m<anime>/c<episode>/` (the same layout the Android app writes). The
//! shared player reads the folder back through `manga_core::player::downloaded_servers_json`.
//!
use serde_json::{Value, json};
use std::io::{Read, Write};
use crate::download_net::Client;
use holo_ext_wasm::net::Request;
use std::path::{Path, PathBuf};

const MAX_VIDEO_BYTES: u64 = 64 << 30;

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

/// A plain file into `part/video.mp4`, resumed from what is there. Reads have an idle timeout.
/// `progress(done_kb, total_kb)`; `cancelled()` is asked between pieces. Returns Ok(false) when the
/// address turns out to be a playlist (a stream, not a file).
pub fn download_file(
    agent: &dyn Client,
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
        if cancelled() { return Err("Cancelled".into()); }
        let mut headers: Vec<_> = c.headers.iter().filter(|(k, _)| !["range", "accept-encoding", "host"].iter().any(|n| k.eq_ignore_ascii_case(n))).cloned().collect();
        if have > 0 { headers.push(("Range".into(), format!("bytes={have}-"))); }
        let req = Request { method: "GET".into(), url: c.url.clone(), headers, ..Default::default() };
        let step = (|| -> Result<(), String> {
            let resp = agent.open(&req, MAX_VIDEO_BYTES)?;
            let code = resp.status;
            if !(200..300).contains(&code) {
                return Err(format!("HTTP {code} from the video's address"));
            }
            if resp.header("content-type").is_some_and(|t| t.to_lowercase().contains("mpegurl")) {
                return Err("PLAYLIST".into());
            }
            let resumed = code == 206 && have > 0;
            if code == 206 {
                let start = resp.header("content-range").and_then(|s| s.strip_prefix("bytes ")).and_then(|s| s.split_once('-')).and_then(|(s, _)| s.parse::<i64>().ok());
                if start != Some(have) { return Err("the video returned a different range".into()); }
            }
            let total: i64 = if resumed {
                resp.header("content-range").and_then(|s| s.rsplit('/').next()).and_then(|s| s.parse().ok()).unwrap_or(-1)
            } else {
                resp.header("content-length").and_then(|s| s.parse().ok()).unwrap_or(-1)
            };
            if total > MAX_VIDEO_BYTES as i64 { return Err("the answer is too large".into()); }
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
            let mut prefix = Vec::new();
            let mut first = !resumed;
            let mut body = resp.body;
            loop {
                let n = body.read(&mut buf).map_err(|e| {
                    if e.to_string() == "the answer is too large" { e.to_string() } else { format!("the video broke off: {e}") }
                })?;
                if n == 0 {
                    break;
                }
                if cancelled() {
                    return Err("Cancelled".into());
                }
                if written as u64 + prefix.len() as u64 + n as u64 > MAX_VIDEO_BYTES { return Err("the answer is too large".into()); }
                if first {
                    prefix.extend_from_slice(&buf[..n]);
                    if prefix.len() < b"#EXTM3U".len() { continue; }
                    first = false;
                    if prefix.starts_with(b"#EXTM3U") { return Err("PLAYLIST".into()); }
                    f.write_all(&prefix).map_err(|e| e.to_string())?;
                    written += prefix.len() as i64;
                    prefix.clear();
                } else {
                    f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    written += n as i64;
                }
                if written - last >= 1 << 20 {
                    last = written;
                    progress((written / 1024) as i32, (expected.max(0) / 1024) as i32);
                }
            }
            if !prefix.is_empty() {
                f.write_all(&prefix).map_err(|e| e.to_string())?;
                written += prefix.len() as i64;
            }
            if expected > 0 && written < expected { return Err("the video broke off".into()); }
            if expected <= 0 {
                expected = written;
            }
            progress((written / 1024) as i32, (expected.max(0) / 1024) as i32);
            Ok(())
        })();
        match step {
            Ok(()) if expected == 0 => return Ok(true),
            Ok(()) => {}
            Err(e) if e == "PLAYLIST" => return Ok(false),
            Err(e) if e == "Cancelled" || e == "the answer is too large" => return Err(e),
            Err(e) => {
                tries += 1;
                if tries >= 5 {
                    return Err(e);
                }
            }
        }
    }
}

/// A small text file (a playlist) fetched with the video's headers; None when it can't be had.
pub fn fetch_text(agent: &dyn Client, url: &str, headers: &[(String, String)]) -> Option<String> {
    fetch_limited(agent, url, headers, 2 << 20).ok()
}

fn fetch_limited(agent: &dyn Client, url: &str, headers: &[(String, String)], limit: u64) -> Result<String, String> {
    let headers = headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("range") && !k.eq_ignore_ascii_case("host")).cloned().collect();
    let req = Request { method: "GET".into(), url: url.into(), headers, ..Default::default() };
    let mut r = agent.open(&req, limit)?;
    if !(200..300).contains(&r.status) { return Err(format!("HTTP {}", r.status)); }
    let mut text = String::new();
    r.body.by_ref().take(limit + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
    if text.len() as u64 > limit { return Err("the answer is too large".into()); }
    Ok(text)
}

/// The subtitle files into `part`; what was saved, as `[{"file","lang"}]`.
pub fn save_subtitles(agent: &dyn Client, c: &Chosen, part: &Path) -> Value {
    let mut subs = Vec::new();
    for (i, (url, lang)) in c.subtitles.iter().enumerate() {
        let got = fetch_limited(agent, url, &c.headers, 8 << 20);
        match got {
            Ok(text) => {
                let name = format!("sub{i}.{}", subtitle_ext(url, &text));
                if std::fs::write(part.join(&name), text).is_ok() {
                    subs.push(json!({"file": name, "lang": lang}));
                }
            }
            Err(_) => log::info!("download subtitle status failed"),
        }
    }
    Value::Array(subs)
}

/// The subtitle files into `part`, and `episode.json` naming everything.
pub fn finish(agent: &dyn Client, c: &Chosen, part: &Path) -> Result<(), String> {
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

#[cfg(test)]
mod stream_tests {
    use super::*;
    use crate::download_net::Response;
    use std::sync::Mutex;

    struct Fake {
        calls: Mutex<Vec<Request>>,
        status: u16,
        headers: Vec<(String, String)>,
        bytes: Vec<u8>,
    }
    struct Pieces(std::io::Cursor<Vec<u8>>);
    impl Read for Pieces {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let len = b.len().min(1);
            self.0.read(&mut b[..len])
        }
    }
    impl Client for Fake {
        fn open(&self, req: &Request, _: u64) -> Result<Response, String> {
            self.calls.lock().unwrap().push(req.clone());
            Ok(Response { status: self.status, headers: self.headers.clone(), body: Box::new(Pieces(std::io::Cursor::new(self.bytes.clone()))) })
        }
    }
    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("episode-stream-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Folder { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    fn chosen() -> Chosen {
        Chosen { title: String::new(), url: "https://site.example/video".into(), headers: vec![], subtitles: vec![] }
    }
    fn fake(status: u16, bytes: &[u8], headers: &[(&str, &str)]) -> Fake {
        Fake { calls: Mutex::default(), status, bytes: bytes.to_vec(), headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }
    }
    #[test]
    fn partial_files_append_only_for_the_requested_range() {
        let dir = Folder::new("resume");
        std::fs::write(dir.0.join("video.mp4"), b"abc").unwrap();
        std::fs::write(dir.0.join("size"), "6").unwrap();
        let net = fake(206, b"def", &[("Content-Range", "bytes 3-5/6")]);
        assert!(download_file(&net, &chosen(), &dir.0, &|_, _| {}, &|| false).unwrap());
        assert_eq!(std::fs::read(dir.0.join("video.mp4")).unwrap(), b"abcdef");
        assert!(net.calls.lock().unwrap()[0].headers.contains(&("Range".into(), "bytes=3-".into())));
    }
    #[test]
    fn ignored_ranges_restart_the_file_and_report_progress() {
        let dir = Folder::new("restart");
        std::fs::write(dir.0.join("video.mp4"), b"old").unwrap();
        std::fs::write(dir.0.join("size"), "6").unwrap();
        let net = fake(200, b"abcdef", &[("Content-Length", "6")]);
        let progress = Mutex::new(Vec::new());
        assert!(download_file(&net, &chosen(), &dir.0, &|d, t| progress.lock().unwrap().push((d, t)), &|| false).unwrap());
        assert_eq!(std::fs::read(dir.0.join("video.mp4")).unwrap(), b"abcdef");
        assert!(!progress.lock().unwrap().is_empty());
    }
    #[test]
    fn a_changed_total_discards_the_old_file_before_retrying() {
        let dir = Folder::new("changed");
        std::fs::write(dir.0.join("video.mp4"), b"old").unwrap();
        std::fs::write(dir.0.join("size"), "6").unwrap();
        let net = fake(200, b"new-file", &[("Content-Length", "8")]);
        assert!(download_file(&net, &chosen(), &dir.0, &|_, _| {}, &|| false).unwrap());
        assert_eq!(std::fs::read(dir.0.join("video.mp4")).unwrap(), b"new-file");
        let calls = net.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(!calls[1].headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("range")));
    }
    #[test]
    fn wrong_ranges_never_append_and_cancellation_never_opens() {
        let dir = Folder::new("wrong-range");
        std::fs::write(dir.0.join("video.mp4"), b"abc").unwrap();
        std::fs::write(dir.0.join("size"), "6").unwrap();
        let net = fake(206, b"bad", &[("Content-Range", "bytes 0-2/6")]);
        assert_eq!(download_file(&net, &chosen(), &dir.0, &|_, _| {}, &|| false).unwrap_err(), "the video returned a different range");
        assert_eq!(std::fs::read(dir.0.join("video.mp4")).unwrap(), b"abc");
        net.calls.lock().unwrap().clear();
        assert_eq!(download_file(&net, &chosen(), &dir.0, &|_, _| {}, &|| true).unwrap_err(), "Cancelled");
        assert!(net.calls.lock().unwrap().is_empty());
    }
    #[test]
    fn playlist_detection_handles_fragmented_signatures() {
        let dir = Folder::new("playlist");
        let net = fake(200, b"#EXTM3U\n", &[]);
        assert!(!download_file(&net, &chosen(), &dir.0, &|_, _| {}, &|| false).unwrap());
        assert!(std::fs::read(dir.0.join("video.mp4")).unwrap().is_empty());
    }
    #[test]
    fn cancellation_between_chunks_drops_the_response() {
        use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
        struct Body { cancel: Arc<AtomicBool>, dropped: Arc<AtomicBool> }
        impl Read for Body {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                b[0] = b'x';
                self.cancel.store(true, Ordering::Relaxed);
                Ok(1)
            }
        }
        impl Drop for Body { fn drop(&mut self) { self.dropped.store(true, Ordering::Relaxed); } }
        struct Cancelling { cancel: Arc<AtomicBool>, dropped: Arc<AtomicBool> }
        impl Client for Cancelling {
            fn open(&self, _: &Request, _: u64) -> Result<Response, String> {
                Ok(Response { status: 200, headers: vec![], body: Box::new(Body { cancel: self.cancel.clone(), dropped: self.dropped.clone() }) })
            }
        }
        let dir = Folder::new("cancel-chunk");
        let net = Cancelling { cancel: Arc::new(AtomicBool::new(false)), dropped: Arc::new(AtomicBool::new(false)) };
        assert_eq!(download_file(&net, &chosen(), &dir.0, &|_, _| {}, &|| net.cancel.load(Ordering::Relaxed)).unwrap_err(), "Cancelled");
        assert!(net.dropped.load(Ordering::Relaxed));
    }
    #[test]
    fn advertised_sizes_over_the_cap_are_rejected_before_writing() {
        let dir = Folder::new("cap");
        let mut net = fake(200, b"", &[]);
        net.headers.push(("Content-Length".into(), (MAX_VIDEO_BYTES + 1).to_string()));
        assert_eq!(download_file(&net, &chosen(), &dir.0, &|_, _| {}, &|| false).unwrap_err(), "the answer is too large");
        assert!(!dir.0.join("video.mp4").exists());
    }
    #[test]
    fn text_fetches_reject_oversized_answers_from_test_clients_too() {
        let net = fake(200, b"text", &[]);
        assert_eq!(fetch_limited(&net, &chosen().url, &[], 3).unwrap_err(), "the answer is too large");
    }
}
