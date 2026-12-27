//! The anime player's state: which episode is open, the servers and videos the
//! extension offered, which one is playing, and the playback clock reported by
//! Android's MediaPlayer. Drawing lives in the app crate; this is plain data.

use crate::model::{ChapterItem, MangaItem};
use crate::ui::Screen;

/// How long an episode's video link is reused when it is opened again.
pub const LINK_TTL: std::time::Duration = std::time::Duration::from_secs(3600);

/// The links an episode last played with, so opening it again skips the extension.
#[derive(Clone, Debug)]
pub struct SavedLinks {
    pub servers: Vec<Server>,
    pub current: (usize, usize),
    /// The resolved video (real address and headers).
    pub video: VideoOption,
    pub saved_at: std::time::Instant,
}

/// Token prefix of a downloaded episode's video: it plays as is, with no resolving.
pub const LOCAL_TOKEN: &str = "local|";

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
    /// The grey line under a version's title (the release name). Empty for other sources.
    pub detail: String,
    /// The size of a version in bytes, and how many are sharing it; 0 when not told.
    pub bytes: u64,
    pub sharers: u32,
    /// The add-on's marks of a version: the spoken languages (two-letter codes), how many it
    /// speaks ("single", "dual", "multi", "unknown") and the subtitle languages. All empty when
    /// the add-on says nothing (an older one, or another source).
    pub languages: Vec<String>,
    pub audio_kind: String,
    pub sub_languages: Vec<String>,
}

/// What a track inside the playing file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
    /// A subtitle track.
    Sub,
    /// A sound track (a spoken language).
    Audio,
}

/// A subtitle or sound track found inside the playing file, as its player lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct FileTrack {
    /// The player's own number for it (mpv's track id; on the phone, a number the host made up
    /// and understands again).
    pub id: i64,
    pub kind: TrackKind,
    /// The language the file tags it with ("jpn", "en"); empty when it has no tag.
    pub lang: String,
    /// The title the file gives it ("Signs and songs"); empty when it has none.
    pub label: String,
    /// The player can draw it. A subtitle that is a picture (PGS, VobSub, DVB) or in a format the
    /// phone cannot read is listed but cannot be shown.
    pub can_show: bool,
}

/// Where a loading version is, as the add-on says it (`stage` of its `/stats`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TorrentStage {
    /// Not said (an older add-on): the words are as they were.
    #[default]
    None,
    Finding,
    FileList,
    Connecting,
    Receiving,
}

impl TorrentStage {
    /// The add-on's word for it; a word the app does not know is no word.
    pub fn from_word(w: &str) -> TorrentStage {
        match w {
            "finding sharers" => TorrentStage::Finding,
            "getting file list" => TorrentStage::FileList,
            "connecting" => TorrentStage::Connecting,
            "receiving" => TorrentStage::Receiving,
            _ => TorrentStage::None,
        }
    }
}

/// What the Torrentio add-on says about the version being loaded (one answer of its `/stats`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TorrentStats {
    pub stage: TorrentStage,
    pub down_bps: u64,
    pub sharers: u32,
    pub have_bytes: u64,
    pub waited_ms: u64,
    /// The phone is on mobile data and the add-on may not use it.
    pub blocked: bool,
    /// How long ago a byte of the chosen file last arrived; 0 while nothing is chosen, for a
    /// complete file and on error. Over 30 seconds with the player waiting is a video that dried up.
    pub since_last_byte_ms: u64,
}

/// A server ("hoster") and its videos. A lazy server has no videos until loaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Server {
    pub name: String,
    pub token: String,
    pub lazy: bool,
    pub videos: Vec<VideoOption>,
}

/// What a finger on the player is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    None,
    Seek { start_pos: i64 },
    Brightness { start: f32 },
    /// Dragging the vertical Brightness rail in one-hand mode (Hold-to-Expand Focus).
    BrightnessBar { start: f32, start_y: f32 },
    /// Dragging the vertical Volume rail in one-hand mode (Hold-to-Expand Focus).
    VolumeBar { start: f32, start_y: f32 },
    Volume { start: f32 },
    /// Dragging the seek slider (`start_pos` / `start_y` used by one-hand vertical Timeline Focus).
    SeekBar { start_pos: i64, start_y: f32 },
    Drawer { last_y: f32 },
    /// Holding the Bed Lock pill to unlock (0.5s).
    UnlockHold,
    /// Touch landed inside the one-hand palm-rejection bezel strip: ignore completely (no tap or gesture).
    PalmIgnored,
    /// A drag that does nothing (up or down on the desktop).
    Done,
}

/// The big label in the middle while a gesture runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hud {
    Seek { target_ms: i64, delta_ms: i64 },
    Brightness(f32),
    Volume(f32),
    Speed(f32),
    /// "Upscaler: Off", from the U key.
    Upscaler(&'static str),
    /// "Smooth motion: 2x" (0 is off), from the I key.
    Smooth(u32),
}

/// What the side panel lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayerPanel {
    #[default]
    Quality,
    Speed,
    /// The picture settings: upscaler, smooth motion, its method and RTX HDR.
    Look,
    Upscaler,
    Smooth,
    SmoothMethod,
    /// Modern: the settings button's list, which leads to the others.
    Menu,
    /// Phone: choose Off / Right hand / Left hand one-hand controls right inside the player.
    OneHand,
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
    // Controls and gestures.
    pub osd_visible: bool,
    pub osd_until: u64,
    pub locked: bool,
    /// When locked, the unlock button shows until this time.
    pub lock_hint_until: u64,
    /// Epoch ms when the finger started holding the one-hand Bed Lock unlock pill (`None` when not held).
    pub unlock_hold_start: Option<u64>,
    pub drawer_open: bool,
    pub drawer_scroll: f32,
    /// What the side panel lists while it's open.
    pub panel: PlayerPanel,
    pub drag: Drag,
    pub hud: Option<(Hud, u64)>,
    /// A sentence the player tells the person (the card couldn't keep up and something was
    /// lowered), and when it goes away.
    pub note: Option<(String, u64)>,
    /// Finger down: x, y, time.
    pub down: Option<(f32, f32, u64)>,
    pub moved: bool,
    /// The last plain tap on the picture: x, time, whether the controls showed before it.
    pub last_tap: Option<(f32, u64, bool)>,
    pub brightness: f32,
    pub volume: f32,
    pub speed: f32,
    pub boosted: bool,
    /// A video was handed to the engine for this episode; reports before that
    /// can still come from the previous episode's engine and are ignored.
    pub started: bool,
    /// Position last written to the database.
    pub saved_pos: i64,
    /// This episode has been marked watched during this viewing.
    pub watched_marked: bool,
    /// Chosen subtitle track (index into the current video's subtitles), None = off.
    pub sub_track: Option<usize>,
    /// The chosen track's text once fetched; the app parses and draws it.
    pub sub_text: Option<String>,
    /// Bumped whenever `sub_text` changes, so the app re-parses only then.
    pub sub_gen: u64,
    /// The subtitle and sound tracks inside the playing file, as its player listed them.
    pub file_tracks: Vec<FileTrack>,
    /// The file's subtitle track being shown (`FileTrack::id`), None = none of the file's.
    pub file_sub: Option<i64>,
    /// The file's sound track being heard.
    pub file_audio: Option<i64>,
    /// The person (or the setting) has chosen the file's subtitles: the player's own pick no
    /// longer decides.
    pub file_sub_decided: bool,
    /// The same for the sound track.
    pub file_audio_decided: bool,
    /// Shown in Android's picture-in-picture window: no controls, no touches.
    pub pip: bool,
    /// The video list was asked for a second time after coming back empty.
    pub refetched: bool,
    /// On-demand servers already loaded while looking for something to play.
    pub tried_hosters: Vec<String>,
    /// Videos of this episode that could not play, by token: the next one is tried by itself.
    pub tried_videos: Vec<String>,
    /// Playing a link saved from an earlier viewing; if it fails, fresh ones are fetched.
    pub from_saved_links: bool,
    /// Already refreshed the episode list once after a 404 while opening this episode.
    pub refreshed_episodes: bool,
    /// Waiting for `FetchChapters` to refresh stale episode URLs after a 404.
    pub waiting_episodes_refresh: bool,
    /// Fallback error to show if refreshing the episode list doesn't change the episode URL.
    pub refresh_fallback_error: Option<String>,
    /// Where the opening starts and ends (ms), when the episode's source says. Nothing fills
    /// this in yet, so "Skip intro" shows only once something does.
    pub intro_ms: Option<(i64, i64)>,
    /// The elapsed and total time as the bar writes them, and the whole seconds they were made
    /// for: the words are made again only when a second changes.
    pub clock_text: (String, String),
    pub clock_key: (i64, i64),
    /// The orientation the viewer chose with the rotate button for this player session:
    /// `Some(true)` upright, `Some(false)` sideways, `None` as the player opened. It is kept
    /// from one episode to the next and dropped when the player closes.
    pub upright_lock: Option<bool>,
    /// The torrent being loaded or played (its hash), the last numbers the add-on gave, the
    /// words made from them, and when the numbers are asked for next.
    pub torrent_hash: Option<String>,
    pub torrent: Option<TorrentStats>,
    pub torrent_line: String,
    pub torrent_poll_at: u64,
    /// Active lossless video clip start position in milliseconds (`Some` while recording).
    pub clip_start_ms: Option<i64>,
    /// True while a background FFmpeg stream-copy clip export is running.
    pub clip_saving: bool,
}

impl PlayerState {
    pub fn new(manga: MangaItem, episodes: Vec<ChapterItem>, episode_idx: usize, return_to: Screen) -> Self {
        // A watched episode starts again from the top.
        let (resume_ms, read) = episodes
            .get(episode_idx)
            .map(|e| (if e.read { 0 } else { e.position_ms.max(0) }, e.read))
            .unwrap_or((0, false));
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
            osd_visible: false,
            osd_until: 0,
            locked: false,
            lock_hint_until: 0,
            unlock_hold_start: None,
            drawer_open: false,
            drawer_scroll: 0.0,
            panel: PlayerPanel::Quality,
            drag: Drag::None,
            hud: None,
            note: None,
            down: None,
            moved: false,
            last_tap: None,
            brightness: 0.5,
            volume: 0.5,
            speed: 1.0,
            boosted: false,
            started: false,
            saved_pos: resume_ms,
            watched_marked: read,
            sub_track: None,
            sub_text: None,
            sub_gen: 0,
            file_tracks: Vec::new(),
            file_sub: None,
            file_audio: None,
            file_sub_decided: false,
            file_audio_decided: false,
            pip: false,
            refetched: false,
            tried_hosters: Vec::new(),
            tried_videos: Vec::new(),
            from_saved_links: false,
            refreshed_episodes: false,
            waiting_episodes_refresh: false,
            refresh_fallback_error: None,
            intro_ms: None,
            upright_lock: None,
            clock_text: (String::new(), String::new()),
            clock_key: (-1, -1),
            torrent_hash: None,
            torrent: None,
            torrent_line: String::new(),
            torrent_poll_at: 0,
            clip_start_ms: None,
            clip_saving: false,
        }
    }

    /// The rows of the server / quality drawer: (server, None) for a server's name,
    /// (server, Some(video)) for one of its videos.
    pub fn drawer_rows(&self) -> Vec<(usize, Option<usize>)> {
        let mut rows = Vec::new();
        for (si, s) in self.servers.iter().enumerate() {
            rows.push((si, None));
            for vi in 0..s.videos.len() {
                rows.push((si, Some(vi)));
            }
        }
        rows
    }

    pub fn has_next_episode(&self) -> bool {
        self.next_episode_index().is_some()
    }

    /// Episodes are listed newest first, so the next one is the one above.
    pub fn next_episode_index(&self) -> Option<usize> {
        let cur = self.episodes.get(self.episode_idx)?.chapter_number;
        self.episodes
            .iter()
            .enumerate()
            .filter(|(_, e)| e.chapter_number > cur)
            .min_by(|a, b| a.1.chapter_number.total_cmp(&b.1.chapter_number))
            .map(|(i, _)| i)
            .or_else(|| self.episode_idx.checked_sub(1).filter(|_| cur < 0.0))
    }

    pub fn has_prev_episode(&self) -> bool {
        self.prev_episode_index().is_some()
    }

    /// The episode before this one: the highest-numbered one below it (below in the list when unnumbered).
    pub fn prev_episode_index(&self) -> Option<usize> {
        let cur = self.episodes.get(self.episode_idx)?.chapter_number;
        self.episodes
            .iter()
            .enumerate()
            .filter(|(_, e)| e.chapter_number >= 0.0 && e.chapter_number < cur)
            .max_by(|a, b| a.1.chapter_number.total_cmp(&b.1.chapter_number))
            .map(|(i, _)| i)
            .or_else(|| Some(self.episode_idx + 1).filter(|&i| cur < 0.0 && i < self.episodes.len()))
    }

    pub fn episode(&self) -> &ChapterItem {
        &self.episodes[self.episode_idx.min(self.episodes.len().saturating_sub(1))]
    }

    pub fn current_video(&self) -> Option<&VideoOption> {
        let (s, v) = self.current?;
        self.servers.get(s)?.videos.get(v)
    }
}

/// A subtitle that carries only signs, songs or the lines of a foreign tongue the sound already
/// leaves unexplained, not the dialogue: the file's forced flag, or "Forced", "Signs",
/// "Songs", "Signs & Songs" in its name. Whole words only ("Assigned" is not one).
pub fn is_signs_only(name: &str) -> bool {
    name.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| matches!(w, "forced" | "sign" | "signs" | "song" | "songs"))
}

fn is_english_name(lang: &str) -> bool {
    let l = lang.trim().to_ascii_lowercase();
    l.starts_with("english") || l == "en" || l.starts_with("en-") || l.starts_with("en_") || l == "eng"
}

/// Picks one of `n` tracks by the rule for what to show first: a full track in the language before
/// a forced (signs only) one; the forced one first only when the sound is already in the
/// language; a forced one when it is all there is in the language; else the first full track.
fn pick_first(n: usize, in_lang: impl Fn(usize) -> bool, signs: impl Fn(usize) -> bool, audio_in_lang: bool) -> Option<usize> {
    let full = (0..n).find(|&i| in_lang(i) && !signs(i));
    let forced = (0..n).find(|&i| in_lang(i) && signs(i));
    let pick = if audio_in_lang { forced.or(full) } else { full.or(forced) };
    pick.or_else(|| (0..n).find(|&i| !signs(i))).or(if n > 0 { Some(0) } else { None })
}

/// The subtitle track to show first, among the source's own files: English, a full track before a
/// forced one (see [`pick_first`]); `audio_is_english` says the sound is already English.
pub fn default_sub_track(tracks: &[Track], audio_is_english: bool) -> Option<usize> {
    pick_first(tracks.len(), |i| is_english_name(&tracks[i].lang), |i| is_signs_only(&tracks[i].lang), audio_is_english)
}

/// The same for the file's own subtitle tracks (`wanted` is a language code or empty for
/// English; `audio` the language of the sound track playing).
pub fn default_file_sub(tracks: &[FileTrack], wanted: &str, audio: Option<&str>) -> Option<i64> {
    let subs: Vec<&FileTrack> = tracks.iter().filter(|t| t.kind == TrackKind::Sub && t.can_show).collect();
    let want = if wanted.trim().is_empty() { "en" } else { wanted.trim() };
    let code = |l: &str| crate::ui::track_language_code_pub(l);
    let w = code(want);
    let in_lang = |i: usize| match w {
        Some(w) => code(&subs[i].lang) == Some(w) || (subs[i].lang.is_empty() && w == "en" && is_english_name(&subs[i].label)),
        None => is_english_name(&subs[i].lang),
    };
    let audio_in = audio.is_some_and(|a| w.is_some() && code(a) == w);
    let signs = |i: usize| is_signs_only(&subs[i].label) || is_signs_only(&subs[i].lang);
    pick_first(subs.len(), in_lang, signs, audio_in).map(|i| subs[i].id)
}

/// The video to start with: if the user set a quality (e.g. "720p"), pick a preferred match
/// first, then any video matching that quality; otherwise the extension's preferred video, else
/// the first video.
pub fn pick_video(servers: &[Server], quality: &str) -> Option<(usize, usize)> {
    let all = || servers.iter().enumerate().flat_map(|(si, s)| s.videos.iter().enumerate().map(move |(vi, v)| (si, vi, v)));
    let q = quality.trim().to_ascii_lowercase();
    if !q.is_empty() {
        if let Some((s, v, _)) = all().find(|(_, _, v)| v.preferred && v.title.to_ascii_lowercase().contains(&q)) {
            return Some((s, v));
        }
        if let Some((s, v, _)) = all().find(|(_, _, v)| v.title.to_ascii_lowercase().contains(&q)) {
            return Some((s, v));
        }
    }
    if let Some((s, v, _)) = all().find(|(_, _, v)| v.preferred) {
        return Some((s, v));
    }
    all().next().map(|(s, v, _)| (s, v))
}

/// The video to try after others failed: the usual pick order (preferred, the quality setting,
/// listing order) with the failed ones (by token) left out.
pub fn next_video(servers: &[Server], tried: &[String], quality: &str) -> Option<(usize, usize)> {
    let left: Vec<Server> = servers
        .iter()
        .map(|s| Server { videos: s.videos.iter().filter(|v| !tried.contains(&v.token)).cloned().collect(), ..s.clone() })
        .collect();
    // pick_video answers in the filtered lists; map the answer back to the real places.
    let (si, vi) = pick_video(&left, quality)?;
    let token = &left[si].videos[vi].token;
    servers.iter().enumerate().find_map(|(a, s)| s.videos.iter().position(|v| &v.token == token).map(|b| (a, b)))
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

/// Decodes a 32-character RFC 4648 Base32 BitTorrent info-hash into 40 lowercase hex characters.
fn base32_to_hex(s: &str) -> Option<String> {
    if s.len() != 32 {
        return None;
    }
    let mut bytes = Vec::with_capacity(20);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a',
            b'2'..=b'7' => b - b'2' + 26,
            _ => return None,
        };
        buf = (buf << 5) | u32::from(v);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push(((buf >> bits) & 0xff) as u8);
        }
    }
    if bytes.len() != 20 {
        return None;
    }
    let mut hex = String::with_capacity(40);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Some(hex)
}

/// Converts a `magnet:?xt=urn:btih:<hash>...[&index=<n>]` URI returned by an external torrent
/// extension (e.g. Torrentio Anime, NyaaTorrent) into our built-in Torrentio add-on token
/// `tio|<40-char-lowercase-hex>|<file_idx>` (with `-1` when no file index is specified).
pub fn magnet_to_tio_token(url: &str) -> Option<(String, String)> {
    let trimmed = url.trim();
    if trimmed.len() < 7 || !trimmed[..7].eq_ignore_ascii_case("magnet:") {
        return None;
    }
    let query = trimmed.split_once('?')?.1;
    let mut hash: Option<String> = None;
    let mut index: i64 = -1;
    for part in query.split('&') {
        let Some((k, v)) = part.split_once('=') else { continue };
        if k.eq_ignore_ascii_case("xt") && hash.is_none() {
            let decoded = v.replace("%3A", ":").replace("%3a", ":");
            if let Some(rest) = decoded.get(..9).filter(|p| p.eq_ignore_ascii_case("urn:btih:")).map(|_| &decoded[9..]) {
                let rest = rest.trim();
                if rest.len() == 40 && rest.chars().all(|c| c.is_ascii_hexdigit()) {
                    hash = Some(rest.to_ascii_lowercase());
                } else if let Some(h) = base32_to_hex(rest) {
                    hash = Some(h);
                }
            }
        } else if (k.eq_ignore_ascii_case("index") || k.eq_ignore_ascii_case("fileidx"))
            && let Ok(n) = v.trim().parse::<i64>()
            && n >= 0
        {
            index = n;
        }
    }
    let hash = hash?;
    Some((format!("{}{hash}|{index}", crate::addons::TORRENTIO_TOKEN), hash))
}

pub fn parse_video(v: &serde_json::Value) -> VideoOption {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let mut token = s("token");
    let mut url = s("url");
    if let Some((tio_token, _)) = magnet_to_tio_token(&url) {
        token = tio_token;
        url.clear();
    }
    VideoOption {
        token,
        title: s("title"),
        url,
        preferred: v.get("preferred").and_then(|x| x.as_bool()).unwrap_or(false),
        headers: json_headers(v),
        subtitles: json_tracks(v, "subtitles"),
        audio: json_tracks(v, "audio"),
        detail: s("detail"),
        bytes: v.get("bytes").and_then(|x| x.as_u64()).unwrap_or(0),
        sharers: v.get("sharers").and_then(|x| x.as_u64()).unwrap_or(0).min(u32::MAX as u64) as u32,
        languages: json_codes(v, "languages"),
        audio_kind: s("audio_kind"),
        sub_languages: json_codes(v, "sub_languages"),
    }
}

/// A list of language codes ("ja", "en"), lower-cased; anything else in the field is left out.
fn json_codes(v: &serde_json::Value, key: &str) -> Vec<String> {
    v.get(key).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|c| c.as_str()).map(|c| c.trim().to_ascii_lowercase()).filter(|c| !c.is_empty()).collect()).unwrap_or_default()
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

/// Turns a downloaded episode's `episode.json` (in folder `dir`) into the server list
/// `FetchVideos` would give: one server, "Downloaded", with the saved file and subtitles.
pub fn downloaded_servers_json(dir: &str, episode_json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(episode_json).ok()?;
    let file = |name: &str| {
        if name.starts_with("http://") || name.starts_with("https://") || name.starts_with("file://") {
            name.to_string()
        } else {
            format!("file://{}/{}", dir.trim_end_matches('/'), name)
        }
    };
    let video = v.get("video")?.as_str().filter(|s| !s.is_empty())?;
    let subs: Vec<serde_json::Value> = v
        .get("subtitles")
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|t| {
                    let f = t.get("file")?.as_str()?;
                    Some(serde_json::json!({ "url": file(f), "lang": t.get("lang").and_then(|l| l.as_str()).unwrap_or("") }))
                })
                .collect()
        })
        .unwrap_or_default();
    let out = serde_json::json!([{
        "name": "Downloaded",
        "lazy": false,
        "token": "local|0",
        "videos": [{
            "token": format!("{LOCAL_TOKEN}0|0"),
            "title": v.get("title").and_then(|t| t.as_str()).unwrap_or("Downloaded"),
            "url": file(video),
            "preferred": true,
            "headers": {},
            "subtitles": subs,
            "audio": [],
        }],
    }]);
    Some(out.to_string())
}
