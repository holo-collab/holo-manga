//! Saving an anime episode for offline viewing: video candidate ordering, resumable file
//! download, HLS variant selection & segment download, subtitle saving, and `episode.json`
//! layout (`downloads/s<source>/m<anime>/c<episode>/`), shared across desktop and iOS.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::net::Request;
use crate::stream::{Client, resolve_url};

const MAX_VIDEO_BYTES: u64 = 64 << 30;
const MAX_PLAYLIST_BYTES: u64 = 2 << 20;
const MAX_SUBTITLE_BYTES: u64 = 8 << 20;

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

/// The bitrate to hand iOS's AVAssetDownloadTask so a stream is saved at the quality chosen for
/// playback: the BANDWIDTH of the largest variant whose height does not pass `quality`.
pub fn hls_min_bitrate(master: &str, quality: &str) -> i64 {
    let digits: String = quality.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    let Ok(want) = digits.parse::<i64>() else { return 0 };
    let mut variants: Vec<(i64, i64)> = Vec::new();
    for line in master.lines() {
        let Some(attrs) = line.trim().strip_prefix("#EXT-X-STREAM-INF:") else { continue };
        let bw = hls_attr(attrs, "BANDWIDTH").and_then(|b| b.parse::<i64>().ok()).unwrap_or(0);
        let height = hls_attr(attrs, "RESOLUTION")
            .and_then(|r| r.split('x').nth(1).and_then(|h| h.parse::<i64>().ok()))
            .unwrap_or(0);
        if bw > 0 && height > 0 {
            variants.push((height, bw));
        }
    }
    let fit = variants.iter().filter(|v| v.0 <= want).max_by_key(|v| v.0);
    fit.or_else(|| variants.iter().min_by_key(|v| v.0)).map_or(0, |v| v.1)
}

fn hls_attr(attrs: &str, key: &str) -> Option<String> {
    let at = attrs.find(&format!("{key}="))?;
    if at > 0 && !attrs[..at].ends_with(',') {
        return None;
    }
    Some(attrs[at + key.len() + 1..].split(',').next().unwrap_or("").to_string())
}

pub fn subtitle_ext(url: &str, text: &str) -> &'static str {
    let ext = url
        .split('?')
        .next()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .rsplit_once('.')
        .map(|p| p.1.to_lowercase())
        .unwrap_or_default();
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

pub fn candidates(servers_json: &str) -> (Vec<Candidate>, Vec<String>) {
    let Ok(Value::Array(servers)) = serde_json::from_str::<Value>(servers_json) else {
        return (Vec::new(), Vec::new());
    };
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
        headers: v["headers"]
            .as_object()
            .map(|h| h.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect())
            .unwrap_or_default(),
        subtitles: v["subtitles"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| Some((t["url"].as_str().filter(|u| !u.is_empty())?.to_string(), t["lang"].as_str().unwrap_or("").to_string())))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// Downloads a plain file into `part/video.mp4` with resume. Returns `Ok(false)` when the URL
/// turns out to be an HLS playlist.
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
        if cancelled() {
            return Err("Cancelled".into());
        }
        let mut headers: Vec<_> = c
            .headers
            .iter()
            .filter(|(k, _)| !["range", "accept-encoding", "host"].iter().any(|n| k.eq_ignore_ascii_case(n)))
            .cloned()
            .collect();
        if have > 0 {
            headers.push(("Range".into(), format!("bytes={have}-")));
        }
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
                let start = resp
                    .header("content-range")
                    .and_then(|s| s.strip_prefix("bytes "))
                    .and_then(|s| s.split_once('-'))
                    .and_then(|(s, _)| s.parse::<i64>().ok());
                if start != Some(have) {
                    return Err("the video returned a different range".into());
                }
            }
            let total: i64 = if resumed {
                resp.header("content-range").and_then(|s| s.rsplit('/').next()).and_then(|s| s.parse().ok()).unwrap_or(-1)
            } else {
                resp.header("content-length").and_then(|s| s.parse().ok()).unwrap_or(-1)
            };
            if total > MAX_VIDEO_BYTES as i64 {
                return Err("the answer is too large".into());
            }
            if expected > 0 && total > 0 && total != expected {
                let _ = std::fs::remove_file(&out);
                expected = -1;
                let _ = std::fs::remove_file(&state);
                return Ok(());
            }
            if total > 0 {
                expected = total;
                let _ = std::fs::write(&state, total.to_string());
            }
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(!resumed)
                .open(&out)
                .map_err(|e| e.to_string())?;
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
                    if e.to_string() == "the answer is too large" {
                        e.to_string()
                    } else {
                        format!("the video broke off: {e}")
                    }
                })?;
                if n == 0 {
                    break;
                }
                if cancelled() {
                    return Err("Cancelled".into());
                }
                if written as u64 + prefix.len() as u64 + n as u64 > MAX_VIDEO_BYTES {
                    return Err("the answer is too large".into());
                }
                if first {
                    prefix.extend_from_slice(&buf[..n]);
                    if prefix.len() < b"#EXTM3U".len() {
                        continue;
                    }
                    first = false;
                    if prefix.starts_with(b"#EXTM3U") {
                        return Err("PLAYLIST".into());
                    }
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
            if expected > 0 && written < expected {
                return Err("the video broke off".into());
            }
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

/// Picks the best variant URI from an HLS master playlist for `quality` (e.g. "720", "1080p").
/// Returns None if `master` is already a media playlist.
pub fn pick_hls_variant(master: &str, base_url: &str, quality: &str) -> Option<String> {
    let digits: String = quality.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    let want: Option<i64> = digits.parse().ok();
    let mut variants: Vec<(i64, i64, String)> = Vec::new();
    let mut lines = master.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(attrs) = line.trim().strip_prefix("#EXT-X-STREAM-INF:") else { continue };
        let uri = loop {
            match lines.next() {
                Some(l) if !l.trim().is_empty() && !l.trim().starts_with('#') => break Some(l.trim()),
                Some(_) => continue,
                None => break None,
            }
        };
        let Some(uri) = uri else { continue };
        let bw = hls_attr(attrs, "BANDWIDTH").and_then(|b| b.parse::<i64>().ok()).unwrap_or(0);
        let height = hls_attr(attrs, "RESOLUTION")
            .and_then(|r| r.split('x').nth(1).and_then(|h| h.parse::<i64>().ok()))
            .unwrap_or(0);
        variants.push((height, bw, resolve_url(base_url, uri)));
    }
    if variants.is_empty() {
        return None;
    }
    let chosen = match want {
        Some(w) => {
            let fit = variants.iter().filter(|v| v.0 > 0 && v.0 <= w).max_by_key(|v| (v.0, v.1));
            fit.or_else(|| variants.iter().filter(|v| v.0 > 0).min_by_key(|v| (v.0, v.1)))
                .or_else(|| variants.iter().max_by_key(|v| v.1))
        }
        None => variants.iter().max_by_key(|v| (v.0, v.1)),
    };
    chosen.map(|v| v.2.clone())
}

fn quoted_attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let start = line.find(&needle)? + needle.len();
    let end = line[start..].find('"')?;
    Some(&line[start..start + end])
}

/// Downloads an HLS stream (master or media playlist) into `part/video.ts` (or `video.mp4` for fMP4).
/// Returns the saved video file name.
pub fn download_hls(
    agent: &dyn Client,
    c: &Chosen,
    quality: &str,
    part: &Path,
    progress: &dyn Fn(i32, i32),
    cancelled: &dyn Fn() -> bool,
) -> Result<&'static str, String> {
    let mut playlist_url = c.url.clone();
    let mut text = fetch_limited(agent, &playlist_url, &c.headers, MAX_PLAYLIST_BYTES)?;
    if let Some(variant_url) = pick_hls_variant(&text, &playlist_url, quality) {
        playlist_url = variant_url;
        text = fetch_limited(agent, &playlist_url, &c.headers, MAX_PLAYLIST_BYTES)?;
    }
    let mut init_url: Option<String> = None;
    let mut segments: Vec<String> = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        if let Some(rest) = l.strip_prefix("#EXT-X-KEY:") {
            if !rest.contains("METHOD=NONE") {
                return Err("Encrypted HLS streams aren't supported for offline download yet".into());
            }
        } else if let Some(rest) = l.strip_prefix("#EXT-X-MAP:") {
            if let Some(uri) = quoted_attr(rest, "URI") {
                init_url = Some(resolve_url(&playlist_url, uri));
            }
        } else if !l.starts_with('#') {
            segments.push(resolve_url(&playlist_url, l));
        }
    }
    if segments.is_empty() {
        return Err("The stream playlist has no video segments".into());
    }
    let video_name = if init_url.is_some() { "video.mp4" } else { "video.ts" };
    let out_path = part.join(video_name);
    let mut out = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
    let total = segments.len() as i32;
    progress(0, total);
    if let Some(init) = init_url {
        let bytes = fetch_bytes(agent, &init, &c.headers, 32 << 20)?;
        out.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    for (i, seg) in segments.iter().enumerate() {
        if cancelled() {
            return Err("Cancelled".into());
        }
        let mut last_err = String::new();
        let mut ok = false;
        for _ in 0..3 {
            if cancelled() {
                return Err("Cancelled".into());
            }
            match fetch_bytes(agent, seg, &c.headers, 64 << 20) {
                Ok(bytes) => {
                    out.write_all(&bytes).map_err(|e| e.to_string())?;
                    ok = true;
                    break;
                }
                Err(e) => last_err = e,
            }
        }
        if !ok {
            return Err(format!("segment {}: {last_err}", i + 1));
        }
        progress(i as i32 + 1, total);
    }
    Ok(video_name)
}

/// Fetches a small text file (e.g. HLS playlist) with the video's headers; `None` on failure.
pub fn fetch_text(agent: &dyn Client, url: &str, headers: &[(String, String)]) -> Option<String> {
    fetch_limited(agent, url, headers, MAX_PLAYLIST_BYTES).ok()
}

fn fetch_bytes(agent: &dyn Client, url: &str, headers: &[(String, String)], limit: u64) -> Result<Vec<u8>, String> {
    let headers = headers
        .iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("range") && !k.eq_ignore_ascii_case("host"))
        .cloned()
        .collect();
    let req = Request { method: "GET".into(), url: url.into(), headers, ..Default::default() };
    let mut r = agent.open(&req, limit)?;
    if !(200..300).contains(&r.status) {
        return Err(format!("HTTP {}", r.status));
    }
    let mut bytes = Vec::new();
    r.body.by_ref().take(limit + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("the answer is too large".into());
    }
    Ok(bytes)
}

fn fetch_limited(agent: &dyn Client, url: &str, headers: &[(String, String)], limit: u64) -> Result<String, String> {
    let bytes = fetch_bytes(agent, url, headers, limit)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn save_subtitles(agent: &dyn Client, c: &Chosen, part: &Path) -> Value {
    let mut subs = Vec::new();
    for (i, (url, lang)) in c.subtitles.iter().enumerate() {
        match fetch_limited(agent, url, &c.headers, MAX_SUBTITLE_BYTES) {
            Ok(text) => {
                let name = format!("sub{i}.{}", subtitle_ext(url, &text));
                if std::fs::write(part.join(&name), text).is_ok() {
                    subs.push(json!({"file": name, "lang": lang}));
                }
            }
            Err(_) => log::info!("download subtitle failed"),
        }
    }
    Value::Array(subs)
}

pub fn finish(agent: &dyn Client, c: &Chosen, part: &Path, video_name: &str) -> Result<(), String> {
    let subs = save_subtitles(agent, c, part);
    let doc = json!({"video": video_name, "title": c.title, "subtitles": subs});
    std::fs::write(part.join("episode.json"), doc.to_string()).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(part.join("size"));
    Ok(())
}

pub fn dir_for(downloads: &Path, source: i64, manga: i64, chapter: i64) -> (PathBuf, PathBuf) {
    let parent = downloads.join(format!("s{source}")).join(format!("m{manga}"));
    (parent.join(format!("c{chapter}")), parent.join(format!("c{chapter}.part")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::StreamResponse;
    use std::collections::HashMap;
    use std::io;
    use std::sync::Mutex;

    struct FakeMap {
        files: HashMap<String, (u16, Vec<(String, String)>, Vec<u8>)>,
        calls: Mutex<Vec<Request>>,
    }

    impl Client for FakeMap {
        fn open(&self, req: &Request, _: u64) -> Result<StreamResponse, String> {
            self.calls.lock().unwrap().push(req.clone());
            match self.files.get(&req.url) {
                Some((s, h, b)) => Ok(StreamResponse { status: *s, headers: h.clone(), body: Box::new(io::Cursor::new(b.clone())) }),
                None => Ok(StreamResponse { status: 404, headers: vec![], body: Box::new(io::Cursor::new(vec![])) }),
            }
        }
    }

    #[test]
    fn quality_and_plain_files_are_ordered_first() {
        let c = |title: &str, url: &str, preferred: bool| Candidate { title: title.into(), url: url.into(), preferred, token: String::new() };
        let v = [c("HLS auto", "https://x/a.m3u8", true), c("720p", "https://x/b.mp4", false), c("1080p", "https://x/c.mp4", true)];
        assert_eq!(download_order(&v, "720"), vec![1, 2, 0]);
        assert_eq!(download_order(&v, ""), vec![2, 1, 0]);
    }

    #[test]
    fn master_playlist_picks_the_requested_quality_and_downloads_segments() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1920x1080\n1080.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=1500000,RESOLUTION=1280x720\n720.m3u8\n";
        assert_eq!(pick_hls_variant(master, "https://cdn.example/v/master.m3u8", "720").as_deref(), Some("https://cdn.example/v/720.m3u8"));
        assert_eq!(pick_hls_variant(master, "https://cdn.example/v/master.m3u8", "").as_deref(), Some("https://cdn.example/v/1080.m3u8"));

        let media = "#EXTM3U\n#EXTINF:4,\nseg0.ts\n#EXTINF:4,\nseg1.ts\n#EXT-X-ENDLIST\n";
        let net = FakeMap {
            files: HashMap::from([
                ("https://cdn.example/v/master.m3u8".into(), (200, vec![], master.as_bytes().to_vec())),
                ("https://cdn.example/v/720.m3u8".into(), (200, vec![], media.as_bytes().to_vec())),
                ("https://cdn.example/v/seg0.ts".into(), (200, vec![], b"AAA".to_vec())),
                ("https://cdn.example/v/seg1.ts".into(), (200, vec![], b"BBB".to_vec())),
            ]),
            calls: Mutex::default(),
        };
        let dir = std::env::temp_dir().join(format!("holo-ext-hls-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ch = Chosen { title: "720p".into(), url: "https://cdn.example/v/master.m3u8".into(), headers: vec![], subtitles: vec![] };
        let seen = Mutex::new(Vec::new());
        let name = download_hls(&net, &ch, "720", &dir, &|d, t| seen.lock().unwrap().push((d, t)), &|| false).unwrap();
        assert_eq!(name, "video.ts");
        assert_eq!(std::fs::read(dir.join("video.ts")).unwrap(), b"AAABBB");
        assert_eq!(*seen.lock().unwrap(), vec![(0, 2), (1, 2), (2, 2)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_download_resumes_and_detects_playlists() {
        let dir = std::env::temp_dir().join(format!("holo-ext-plain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("video.mp4"), b"abc").unwrap();
        std::fs::write(dir.join("size"), "6").unwrap();
        let net = FakeMap {
            files: HashMap::from([
                ("https://s.example/v.mp4".into(), (206, vec![("Content-Range".into(), "bytes 3-5/6".into())], b"def".to_vec())),
                ("https://s.example/p".into(), (200, vec![], b"#EXTM3U\n".to_vec())),
            ]),
            calls: Mutex::default(),
        };
        let ch = Chosen { title: "720p".into(), url: "https://s.example/v.mp4".into(), headers: vec![], subtitles: vec![] };
        assert!(download_file(&net, &ch, &dir, &|_, _| {}, &|| false).unwrap());
        assert_eq!(std::fs::read(dir.join("video.mp4")).unwrap(), b"abcdef");
        let _ = std::fs::remove_file(dir.join("video.mp4"));
        let _ = std::fs::remove_file(dir.join("size"));
        let ch2 = Chosen { title: "720p".into(), url: "https://s.example/p".into(), headers: vec![], subtitles: vec![] };
        assert!(!download_file(&net, &ch2, &dir, &|_, _| {}, &|| false).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;
    use crate::stream::StreamResponse as Response;
    use std::io::Read;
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
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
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
        impl Drop for Body {
            fn drop(&mut self) {
                self.dropped.store(true, Ordering::Relaxed);
            }
        }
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
