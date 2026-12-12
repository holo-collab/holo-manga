//! Saving an anime episode for offline viewing on desktop: plain video files (resumed from
//! what an earlier try left) and HLS playlists (concatenated into one file for mpv), plus
//! subtitle files and `episode.json` beside them in `downloads/s<source>/m<anime>/c<episode>/`.

use holo_ext_wasm::jar::Jar;
use holo_ext_wasm::net::{Request, now_ms};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_VIDEO_BYTES: u64 = 64 << 30;
const MAX_PLAYLIST_BYTES: u64 = 2 << 20;
const MAX_SUBTITLE_BYTES: u64 = 8 << 20;

pub struct StreamResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read>,
}

impl StreamResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub trait Client: Send + Sync {
    fn open(&self, req: &Request, limit: u64) -> Result<StreamResponse, String>;
}

pub struct JarClient {
    pub agent: ureq::Agent,
    pub jar: Arc<Jar>,
}

impl Client for JarClient {
    fn open(&self, req: &Request, limit: u64) -> Result<StreamResponse, String> {
        let mut current = req.clone();
        for _ in 0..6 {
            let mut hop = current.clone();
            self.jar.apply(&hop.url, &mut hop.headers, now_ms());
            let mut b = ureq::http::Request::builder().method("GET").uri(&hop.url);
            for (k, v) in &hop.headers {
                if !["host", "connection", "content-length", "accept-encoding"].iter().any(|n| k.eq_ignore_ascii_case(n)) {
                    b = b.header(k.as_str(), v.as_str());
                }
            }
            let r = self.agent.run(b.body(()).map_err(|e| e.to_string())?).map_err(|e| format!("couldn't reach the video: {e}"))?;
            let status = r.status().as_u16();
            let headers: Vec<(String, String)> = r.headers().iter().map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_string())).collect();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let loc = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location")).map(|(_, v)| v.as_str()).ok_or("redirect has no address")?;
                let next = resolve_url(&current.url, loc);
                if !next.starts_with("https://") && !next.starts_with("http://") {
                    return Err("bad address".into());
                }
                if origin(&next) != origin(&current.url) {
                    current.headers.retain(|(k, _)| !["cookie", "authorization", "proxy-authorization"].iter().any(|n| k.eq_ignore_ascii_case(n)));
                }
                current.url = next;
                continue;
            }
            return Ok(StreamResponse {
                status,
                headers,
                body: Box::new(Capped { inner: r.into_body().into_reader(), left: limit }),
            });
        }
        Err("too many redirects from the video's address".into())
    }
}

fn origin(url: &str) -> Option<(String, String)> {
    let uri = url.parse::<ureq::http::Uri>().ok()?;
    Some((uri.scheme_str()?.to_ascii_lowercase(), uri.authority()?.as_str().to_ascii_lowercase()))
}

struct Capped<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(self.left.saturating_add(1).min(usize::MAX as u64) as usize);
        let n = self.inner.read(&mut buf[..len])?;
        if n as u64 > self.left {
            return Err(io::Error::other("the answer is too large"));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

pub fn resolve_url(base: &str, rel: &str) -> String {
    let rel = rel.trim();
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    let auth = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if let Some(p) = rel.strip_prefix("//") {
        return format!("{scheme}://{p}");
    }
    if rel.starts_with('/') {
        return format!("{scheme}://{auth}{rel}");
    }
    let path = rest.strip_prefix(auth).unwrap_or("").split(['?', '#']).next().unwrap_or("");
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
    format!("{scheme}://{auth}{dir}/{rel}")
}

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
        let mut headers: Vec<_> = c.headers.iter().filter(|(k, _)| !["range", "accept-encoding", "host"].iter().any(|n| k.eq_ignore_ascii_case(n))).cloned().collect();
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
                let start = resp.header("content-range").and_then(|s| s.strip_prefix("bytes ")).and_then(|s| s.split_once('-')).and_then(|(s, _)| s.parse::<i64>().ok());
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
        let get = |key: &str| {
            let at = attrs.find(&format!("{key}="))?;
            if at > 0 && !attrs[..at].ends_with(',') {
                return None;
            }
            Some(attrs[at + key.len() + 1..].split(',').next().unwrap_or("").to_string())
        };
        let bw = get("BANDWIDTH").and_then(|b| b.parse::<i64>().ok()).unwrap_or(0);
        let height = get("RESOLUTION").and_then(|r| r.split('x').nth(1).and_then(|h| h.parse::<i64>().ok())).unwrap_or(0);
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

fn fetch_bytes(agent: &dyn Client, url: &str, headers: &[(String, String)], limit: u64) -> Result<Vec<u8>, String> {
    let headers = headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("range") && !k.eq_ignore_ascii_case("host")).cloned().collect();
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
    use std::collections::HashMap;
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
        let dir = std::env::temp_dir().join(format!("holo-desk-hls-{}", std::process::id()));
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
        let dir = std::env::temp_dir().join(format!("holo-desk-plain-{}", std::process::id()));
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
