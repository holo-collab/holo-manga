//! iOS-specific offline episode helpers (`.movpkg` HLS packages); shared file/subtitle download
//! logic lives in `holo_ext_wasm::episodes`.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub use holo_ext_wasm::episodes::{
    Candidate, Chosen, candidates, chosen_from, dir_for, download_file, download_order, fetch_text,
    hls_min_bitrate, looks_hls, save_subtitles, subtitle_ext, videos_of,
};

/// The subtitle files into `part`, and `episode.json` naming `video.mp4`.
pub fn finish(agent: &dyn crate::download_net::Client, c: &Chosen, part: &Path) -> Result<(), String> {
    holo_ext_wasm::episodes::finish(agent, c, part, "video.mp4")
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download_net::Client;
    use holo_ext_wasm::net::Request;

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
