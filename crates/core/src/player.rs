//! The anime player's state: which episode is open, the servers and videos the
//! extension offered, which one is playing, and the playback clock reported by
//! Android's MediaPlayer. Drawing lives in the app crate; this is plain data.

use crate::model::{ChapterItem, MangaItem};
use crate::ui::Screen;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub url: String,
    pub lang: String,
}

/// One playable video (a quality on a server) as the extension described it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoOption {
    /// Handle for Kotlin's cached `Video` object ("source|server|video").
    pub token: String,
    pub title: String,
    /// Empty until resolved for extensions that fill it in lazily.
    pub url: String,
    pub preferred: bool,
    pub headers: Vec<(String, String)>,
    pub subtitles: Vec<Track>,
    pub audio: Vec<Track>,
}

/// A server ("hoster") and its videos. A lazy server has no videos until loaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Server {
    pub name: String,
    pub token: String,
    pub lazy: bool,
    pub videos: Vec<VideoOption>,
}

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub manga: MangaItem,
    pub episodes: Vec<ChapterItem>,
    pub episode_idx: usize,
    /// The screen to go back to.
    pub return_to: Screen,
    pub servers: Vec<Server>,
    /// (server, video) now playing or being resolved.
    pub current: Option<(usize, usize)>,
    pub loading: bool,
    pub error: Option<String>,
    pub playing: bool,
    pub buffering: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub video_w: i32,
    pub video_h: i32,
    /// Where playback should start (saved position, or the old position on a server switch).
    pub resume_ms: i64,
}

impl PlayerState {
    pub fn new(manga: MangaItem, episodes: Vec<ChapterItem>, episode_idx: usize, return_to: Screen) -> Self {
        let resume_ms = episodes.get(episode_idx).map(|e| e.position_ms).unwrap_or(0);
        Self {
            manga,
            episodes,
            episode_idx,
            return_to,
            servers: Vec::new(),
            current: None,
            loading: true,
            error: None,
            playing: false,
            buffering: true,
            position_ms: 0,
            duration_ms: 0,
            video_w: 0,
            video_h: 0,
            resume_ms,
        }
    }

    pub fn episode(&self) -> &ChapterItem {
        &self.episodes[self.episode_idx.min(self.episodes.len().saturating_sub(1))]
    }

    pub fn current_video(&self) -> Option<&VideoOption> {
        let (s, v) = self.current?;
        self.servers.get(s)?.videos.get(v)
    }
}

/// The video to start with: the one the extension marks preferred, else the first
/// whose title contains the quality setting (e.g. "720p"), else the first video.
pub fn pick_video(servers: &[Server], quality: &str) -> Option<(usize, usize)> {
    let all = || servers.iter().enumerate().flat_map(|(si, s)| s.videos.iter().enumerate().map(move |(vi, v)| (si, vi, v)));
    if let Some((s, v, _)) = all().find(|(_, _, v)| v.preferred) {
        return Some((s, v));
    }
    let q = quality.trim().to_ascii_lowercase();
    if !q.is_empty()
        && let Some((s, v, _)) = all().find(|(_, _, v)| v.title.to_ascii_lowercase().contains(&q))
    {
        return Some((s, v));
    }
    all().next().map(|(s, v, _)| (s, v))
}

fn json_headers(v: &serde_json::Value) -> Vec<(String, String)> {
    v.get("headers")
        .and_then(|h| h.as_object())
        .map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect())
        .unwrap_or_default()
}

fn json_tracks(v: &serde_json::Value, key: &str) -> Vec<Track> {
    v.get(key)
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .map(|t| Track {
                    url: t.get("url").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
                    lang: t.get("lang").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_video(v: &serde_json::Value) -> VideoOption {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    VideoOption {
        token: s("token"),
        title: s("title"),
        url: s("url"),
        preferred: v.get("preferred").and_then(|x| x.as_bool()).unwrap_or(false),
        headers: json_headers(v),
        subtitles: json_tracks(v, "subtitles"),
        audio: json_tracks(v, "audio"),
    }
}

pub fn parse_videos(json: &str) -> Vec<VideoOption> {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|v| v.as_array().map(|a| a.iter().map(parse_video).collect()))
        .unwrap_or_default()
}

/// Parses Kotlin's `fetchVideos` JSON.
pub fn parse_servers(json: &str) -> Vec<Server> {
    let Ok(serde_json::Value::Array(arr)) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    arr.iter()
        .map(|s| Server {
            name: s.get("name").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
            token: s.get("token").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
            lazy: s.get("lazy").and_then(|x| x.as_bool()).unwrap_or(false),
            videos: s.get("videos").and_then(|x| x.as_array()).map(|a| a.iter().map(parse_video).collect()).unwrap_or_default(),
        })
        .collect()
}
