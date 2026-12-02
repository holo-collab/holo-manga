//! Helpers for the video playing inside the window: subtitle files for mpv's engine.

use crate::host::{Msg, Sender};
use std::path::{Path, PathBuf};

/// Writes subtitle text for mpv to read, named so mpv knows its kind, one file per version
/// so a new track is never mistaken for the old one. Returns where.
pub fn subtitle_file(dir: &Path, text: &str, version: u64) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let start = text.trim_start_matches('\u{feff}').trim_start();
    let ext = if start.starts_with("[Script Info]") {
        "ass"
    } else if start.starts_with("WEBVTT") {
        "vtt"
    } else {
        "srt"
    };
    // Old versions go; only the newest is in use.
    if let Ok(list) = std::fs::read_dir(dir) {
        for e in list.flatten() {
            if e.file_name().to_string_lossy().starts_with("subtitle-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let path = dir.join(format!("subtitle-{version}.{ext}"));
    std::fs::write(&path, text)?;
    Ok(path)
}

/// Downloads a subtitle file with the video's headers, answering with `Msg::Subtitle`.
pub fn fetch_subtitle(url: String, headers: Vec<(String, String)>, send: Sender) {
    std::thread::spawn(move || {
        let mut req = ureq::get(&url);
        for (k, v) in &headers {
            req = req.header(k, v);
        }
        let (text, err) = match req.call().and_then(|r| r.into_body().read_to_string()) {
            Ok(t) => (t, String::new()),
            Err(e) => (String::new(), e.to_string()),
        };
        send(Msg::Subtitle { url, text, err });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitles_are_written_with_their_kind_and_only_the_newest_kept() {
        let dir = std::env::temp_dir().join(format!("holo-subs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ass = subtitle_file(&dir, "\u{feff}[Script Info]\nTitle: x\n", 1).unwrap();
        assert_eq!(ass.extension().unwrap(), "ass");
        let vtt = subtitle_file(&dir, "WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n", 2).unwrap();
        assert_eq!(vtt.extension().unwrap(), "vtt");
        assert!(!ass.exists(), "the old track's file is gone");
        let srt = subtitle_file(&dir, "1\n00:00:01,000 --> 00:00:02,000\nHi\n", 3).unwrap();
        assert_eq!(srt.extension().unwrap(), "srt");
        assert_eq!(std::fs::read_to_string(&srt).unwrap(), "1\n00:00:01,000 --> 00:00:02,000\nHi\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
