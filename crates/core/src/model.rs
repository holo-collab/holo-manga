//! Shared domain models for Holo Manga (`manga-reader-rs`).

use serde::{Deserialize, Serialize};

pub const LOCAL_SOURCE_ID: i64 = 0;
/// Local Light Novel source (`.epub` / `.txt` files & folders), kept separate from local manga.
pub const LOCAL_NOVEL_SOURCE_ID: i64 = -10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReaderMode {
    /// Right-to-left paged (classic manga default)
    Rtl,
    /// Left-to-right paged
    Ltr,
    /// Continuous vertical webtoon strip
    Webtoon,
    /// Two-page spread (great on Galaxy Z Fold / tablets)
    DualPage,
}

impl ReaderMode {
    pub fn label(self) -> &'static str {
        match self {
            ReaderMode::Rtl => "Right to left",
            ReaderMode::Ltr => "Left to right",
            ReaderMode::Webtoon => "Long strip",
            ReaderMode::DualPage => "Two pages",
        }
    }

    /// Pages go right to left: the explicit two-page mode is laid out that way too.
    pub fn reads_rtl(self) -> bool {
        matches!(self, ReaderMode::Rtl | ReaderMode::DualPage)
    }

    pub fn next(self) -> Self {
        match self {
            ReaderMode::Rtl => ReaderMode::Ltr,
            ReaderMode::Ltr => ReaderMode::Webtoon,
            ReaderMode::Webtoon => ReaderMode::DualPage,
            ReaderMode::DualPage => ReaderMode::Rtl,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ReaderMode::Rtl => "rtl",
            ReaderMode::Ltr => "ltr",
            ReaderMode::Webtoon => "webtoon",
            ReaderMode::DualPage => "dual",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "ltr" => ReaderMode::Ltr,
            "webtoon" => ReaderMode::Webtoon,
            "dual" => ReaderMode::DualPage,
            _ => ReaderMode::Rtl,
        }
    }
}

/// What gives way on a computer when the graphics card runs out of time for the video:
/// the sharpness of the RTX upscaler, or the smooth motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GiveWay {
    /// Keep the upscaler at full size; smooth motion steps down to what fits.
    #[default]
    Sharpness,
    /// Keep the chosen smooth motion; the upscaler enlarges to a smaller size instead.
    SmoothMotion,
}

impl GiveWay {
    pub fn key(self) -> &'static str {
        match self {
            GiveWay::Sharpness => "sharpness",
            GiveWay::SmoothMotion => "motion",
        }
    }

    /// Anything unknown (or never saved) counts as keeping sharpness, what the app always did.
    pub fn from_key(key: &str) -> Self {
        if key == "motion" { GiveWay::SmoothMotion } else { GiveWay::Sharpness }
    }
}

/// How smooth motion is made on a computer. The phone has only one way, so it has no choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SmoothMethod {
    /// The player picks: today that is NVIDIA's frames when RTX video is already in use, else blending.
    #[default]
    Automatic,
    /// NVIDIA RTX frame generation, falling back to blending where it can't run.
    Rtx,
    /// Frames blended by the video player, never NVIDIA's.
    Blend,
}

impl SmoothMethod {
    pub fn key(self) -> &'static str {
        match self {
            SmoothMethod::Automatic => "auto",
            SmoothMethod::Rtx => "rtx",
            SmoothMethod::Blend => "blend",
        }
    }

    /// Anything unknown (or never saved) counts as Automatic.
    pub fn from_key(key: &str) -> Self {
        match key {
            "rtx" => SmoothMethod::Rtx,
            "blend" => SmoothMethod::Blend,
            _ => SmoothMethod::Automatic,
        }
    }

    /// Whether the host should load NVIDIA's libraries: `other_rtx_use` is true when the
    /// upscaler or HDR already needs them.
    pub fn wants_rtx_libs(self, smooth: u32, other_rtx_use: bool) -> bool {
        other_rtx_use || (self == SmoothMethod::Rtx && smooth >= 2)
    }

    /// Whether the in-between frames come from NVIDIA: only with its libraries loaded,
    /// smooth motion on, and blending not asked for. Otherwise mpv blends.
    pub fn rtx_frames(self, smooth: u32, rtx_libs_loaded: bool) -> bool {
        rtx_libs_loaded && smooth >= 2 && self != SmoothMethod::Blend
    }
}

/// One-hand landscape video player mode on mobile phones (Option C+ bed-safe layout).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerOneHand {
    #[default]
    Off,
    Right,
    Left,
}

impl PlayerOneHand {
    pub const ALL: [PlayerOneHand; 3] = [PlayerOneHand::Off, PlayerOneHand::Right, PlayerOneHand::Left];

    pub fn as_str(self) -> &'static str {
        match self {
            PlayerOneHand::Off => "off",
            PlayerOneHand::Right => "right",
            PlayerOneHand::Left => "left",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "right" => PlayerOneHand::Right,
            "left" => PlayerOneHand::Left,
            _ => PlayerOneHand::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PlayerOneHand::Off => "Off",
            PlayerOneHand::Right => "Right hand",
            PlayerOneHand::Left => "Left hand",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            PlayerOneHand::Off => "Off",
            PlayerOneHand::Right => "Right",
            PlayerOneHand::Left => "Left",
        }
    }

    pub fn flipped(self) -> Self {
        match self {
            PlayerOneHand::Right => PlayerOneHand::Left,
            PlayerOneHand::Left => PlayerOneHand::Right,
            PlayerOneHand::Off => PlayerOneHand::Off,
        }
    }

    pub fn next(self) -> Self {
        match self {
            PlayerOneHand::Off => PlayerOneHand::Right,
            PlayerOneHand::Right => PlayerOneHand::Left,
            PlayerOneHand::Left => PlayerOneHand::Off,
        }
    }
}

/// The picture settings a playing video was set up with, as far as the player's host cares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoLook {
    /// A key from [`PLAYER_UPSCALERS`].
    pub upscaler: String,
    pub smooth: u32,
    pub method: SmoothMethod,
    /// RTX HDR is on and the screen can show it.
    pub hdr: bool,
}

impl VideoLook {
    /// Whether this look needs NVIDIA's libraries loaded in the player.
    pub fn needs_rtx(&self) -> bool {
        self.method.wants_rtx_libs(self.smooth, self.upscaler == "rtx" || self.hdr)
    }
}

/// What a change of picture settings asks of the player while a video plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookChange {
    /// Nothing that matters changed.
    Nothing,
    /// The running player takes it as it is.
    Live,
    /// The player has to start again at the same place: its NVIDIA part is only set up when it starts.
    Reopen,
}

/// What must happen when the look goes from `old` to `new`. `engine_rtx`: the running player
/// has NVIDIA's libraries loaded; `rtx_ready`: they could be loaded now (a card that can, files here).
pub fn look_change(old: &VideoLook, new: &VideoLook, engine_rtx: bool, rtx_ready: bool) -> LookChange {
    if old == new {
        LookChange::Nothing
    } else if new.needs_rtx() && !engine_rtx && rtx_ready {
        LookChange::Reopen
    } else {
        LookChange::Live
    }
}

/// Whether a title, source or extension is manga, anime, or light novel. Stored as 0 / 1 / 2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    #[default]
    Manga,
    Anime,
    Novel,
}

impl MediaKind {
    pub fn as_i32(self) -> i32 {
        match self {
            MediaKind::Manga => 0,
            MediaKind::Anime => 1,
            MediaKind::Novel => 2,
        }
    }

    pub fn from_i32(v: i32) -> MediaKind {
        match v {
            1 => MediaKind::Anime,
            2 => MediaKind::Novel,
            _ => MediaKind::Manga,
        }
    }

    pub fn is_novel(self) -> bool {
        self == MediaKind::Novel
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaKind::Manga => "Manga",
            MediaKind::Anime => "Anime",
            MediaKind::Novel => "Novels",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SourceInfo {
    pub id: i64,
    pub name: String,
    pub lang: String,
    pub pkg_name: String,
    pub supports_latest: bool,
    pub is_nsfw: bool,
    pub is_local: bool,
    pub base_url: String,
    /// 0 manga, 1 anime, 2 novel.
    #[serde(default)]
    pub kind: i32,
    /// The extension has its own settings screen.
    #[serde(default)]
    pub configurable: bool,
}

impl SourceInfo {
    pub fn is_novel(&self) -> bool {
        self.kind == MediaKind::Novel.as_i32()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MangaItem {
    #[serde(default)]
    pub id: i64,
    pub source_id: i64,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub status: i32,
    #[serde(default)]
    pub thumbnail_url: String,
    #[serde(default)]
    pub in_library: bool,
    #[serde(default)]
    pub is_private: bool,
    #[serde(default)]
    pub category_id: i64,
    #[serde(default)]
    pub unread_count: i32,
    #[serde(default)]
    pub total_chapters: i32,
    #[serde(default)]
    pub reader_mode: Option<String>,
    #[serde(default)]
    pub date_added: i64,
    #[serde(default)]
    pub last_read_ms: i64,
    #[serde(default)]
    pub latest_upload_ms: i64,
    #[serde(default)]
    pub has_started: bool,
    /// 0 manga, 1 anime, 2 novel.
    #[serde(default)]
    pub kind: i32,
    /// Opt-in per-anime airing alert bell (used when `settings.third_party_airing` is on).
    #[serde(default)]
    pub airing_notify: bool,
}

impl MangaItem {
    pub fn is_novel(&self) -> bool {
        self.kind == MediaKind::Novel.as_i32()
    }
    pub fn status_label(&self) -> &'static str {
        match self.status {
            1 => "Ongoing",
            2 => "Completed",
            3 => "Licensed",
            4 => "Finished",
            5 => "Cancelled",
            6 => "Hiatus",
            _ => "Unknown",
        }
    }

    /// The status and the site as one line ("Ongoing · MangaDex"). A status the site never gave
    /// says nothing, so the line is just the site.
    pub fn status_line(&self, site: &str, sep: &str) -> String {
        if self.status_label() == "Unknown" { site.to_string() } else { format!("{}{sep}{site}", self.status_label()) }
    }

    pub fn cover_key(&self) -> String {
        format!("cov:{}:{}", self.source_id, self.url)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChapterItem {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub manga_id: i64,
    pub url: String,
    pub name: String,
    #[serde(default)]
    pub scanlator: String,
    #[serde(default)]
    pub chapter_number: f32,
    #[serde(default)]
    pub date_upload: i64,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub last_page_read: i32,
    #[serde(default)]
    pub total_pages: i32,
    #[serde(default)]
    pub downloaded_path: String,
    /// Anime: where playback stopped and the episode's length, in milliseconds.
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default)]
    pub duration_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PageInfo {
    pub index: i32,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub image_url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub sort_order: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub manga_id: i64,
    pub source_id: i64,
    pub manga_url: String,
    pub manga_title: String,
    pub thumbnail_url: String,
    pub chapter_id: i64,
    pub chapter_url: String,
    pub chapter_name: String,
    pub last_page_read: i32,
    pub last_read_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdateEntry {
    pub manga_id: i64,
    pub source_id: i64,
    pub manga_url: String,
    pub manga_title: String,
    pub thumbnail_url: String,
    pub chapter_id: i64,
    pub chapter_url: String,
    pub chapter_name: String,
    pub date_fetch_ms: i64,
    pub read: bool,
    /// The chapter is saved on the phone.
    #[serde(default)]
    pub downloaded: bool,
}

/// What an extension list says about itself in the `repo.json` beside it. Mihon and Aniyomi
/// need the website and signing key of every list in a backup.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RepoMeta {
    pub name: String,
    pub short_name: String,
    pub website: String,
    pub signing_key: String,
}

/// Reads a `repo.json`; None unless it names a signing key.
pub fn parse_repo_meta(json: &str) -> Option<RepoMeta> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let m = v.get("meta")?;
    let s = |k: &str| m.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let meta = RepoMeta { name: s("name"), short_name: s("shortName"), website: s("website"), signing_key: s("signingKeyFingerprint") };
    (!meta.signing_key.is_empty()).then_some(meta)
}

/// The folder a list lives in: its address without `index.min.json` / `index.pb`.
pub fn repo_base(url: &str) -> &str {
    let u = url.trim().trim_end_matches('/');
    match u.rsplit_once('/') {
        Some((base, last)) if last.ends_with(".pb") || last.ends_with(".json") => base,
        _ => u,
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExtensionRepo {
    pub id: i64,
    pub url: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RepoExtension {
    pub name: String,
    pub pkg: String,
    pub apk: String,
    pub lang: String,
    pub code: i64,
    pub version: String,
    pub nsfw: i32,
    /// Optional repo hint that this extension's site is gated by Cloudflare.
    #[serde(default)]
    pub cloudflare: bool,
    pub repo_base_url: String,
    /// The list address this entry came from (e.g. `.../index.json` vs `.../index-adult.json`).
    /// Empty for legacy cached rows or synthetic test entries that only set `repo_base_url`.
    #[serde(default)]
    pub repo_url: String,
    pub installed_code: i64,
    /// The installed file's own version name, when the app could read it (the computer does).
    #[serde(default)]
    pub installed_version: String,
    /// Current converted module checksum, after unpacking. Package hosts leave this absent.
    #[serde(default)]
    pub unpacked_sha256: Option<String>,
    /// Checksum read from the installed converted module, supplied by its host.
    #[serde(default, skip)]
    pub installed_sha256: Option<String>,
    #[serde(default)]
    pub source_ids: Vec<i64>,
    /// 0 manga, 1 anime, 2 novel.
    #[serde(default)]
    pub kind: i32,
    /// Not from a list: made from an installed extension while its list entry is not known (no network).
    #[serde(default, skip)]
    pub stand_in: bool,
}

impl RepoExtension {
    pub fn is_novel(&self) -> bool {
        self.kind == MediaKind::Novel.as_i32()
    }
    /// Whether this entry belongs to the extension repo list at `url`.
    /// Matches the exact list URL when recorded so sibling indexes in the same directory
    /// (such as `index.json` and `index-adult.json`) never overwrite or miscount each other,
    /// falling back to `repo_base` only for legacy entries without `repo_url`.
    pub fn belongs_to_repo(&self, url: &str) -> bool {
        let target = url.trim().trim_end_matches('/');
        if target.is_empty() {
            return false;
        }
        if !self.repo_url.is_empty() {
            return self.repo_url.trim().trim_end_matches('/') == target;
        }
        let b = repo_base(target);
        !b.is_empty() && repo_base(&self.repo_base_url) == b
    }

    pub fn has_update(&self) -> bool {
        self.installed_code > 0
            && (self.code > self.installed_code
                || (self.code == self.installed_code
                    && matches!((&self.installed_sha256, &self.unpacked_sha256),
                        (Some(own), Some(listed)) if !own.is_empty() && !listed.is_empty() && !own.eq_ignore_ascii_case(listed))))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LibrarySort {
    Alphabetical,
    LastRead,
    UnreadCount,
    TotalChapters,
    LatestChapter,
    DateAdded,
}

impl LibrarySort {
    pub const ALL: [LibrarySort; 6] = [
        LibrarySort::Alphabetical,
        LibrarySort::LastRead,
        LibrarySort::UnreadCount,
        LibrarySort::TotalChapters,
        LibrarySort::LatestChapter,
        LibrarySort::DateAdded,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LibrarySort::Alphabetical => "Alphabetically",
            LibrarySort::LastRead => "Last read",
            LibrarySort::UnreadCount => "Unread count",
            LibrarySort::TotalChapters => "Total chapters",
            LibrarySort::LatestChapter => "Latest chapter",
            LibrarySort::DateAdded => "Date added",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LibrarySort::Alphabetical => "alpha",
            LibrarySort::LastRead => "last_read",
            LibrarySort::UnreadCount => "unread",
            LibrarySort::TotalChapters => "total",
            LibrarySort::LatestChapter => "latest",
            LibrarySort::DateAdded => "date_added",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "last_read" => LibrarySort::LastRead,
            "unread" => LibrarySort::UnreadCount,
            "total" => LibrarySort::TotalChapters,
            "latest" => LibrarySort::LatestChapter,
            "date_added" => LibrarySort::DateAdded,
            _ => LibrarySort::Alphabetical,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LibraryDisplay {
    CompactGrid,
    ComfortableGrid,
    List,
}

impl LibraryDisplay {
    pub const ALL: [LibraryDisplay; 3] = [
        LibraryDisplay::CompactGrid,
        LibraryDisplay::ComfortableGrid,
        LibraryDisplay::List,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LibraryDisplay::CompactGrid => "Compact grid",
            LibraryDisplay::ComfortableGrid => "Comfortable grid",
            LibraryDisplay::List => "List",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LibraryDisplay::CompactGrid => "compact",
            LibraryDisplay::ComfortableGrid => "comfortable",
            LibraryDisplay::List => "list",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "comfortable" => LibraryDisplay::ComfortableGrid,
            "list" => LibraryDisplay::List,
            _ => LibraryDisplay::CompactGrid,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LibraryFilter {
    pub unread_only: bool,
    pub started_only: bool,
    pub completed_only: bool,
}

impl LibraryFilter {
    pub fn any_active(self) -> bool {
        self.unread_only || self.started_only || self.completed_only
    }
}

#[derive(Clone, Debug, Default)]
pub struct MigrateSourceSummary {
    pub source_id: i64,
    pub name: String,
    pub manga_count: usize,
    pub is_installed: bool,
}

/// One tracking link of a title (the type lives in the tracker crate).
pub use holo_track::TrackLink;

/// The id covers of list-site search results travel under: a source that is not a source (just
/// outside the Torrentio range), so they are fetched as plain pictures.
pub const TRACKER_COVERS_SOURCE_ID: i64 = 7_340_000_100;

#[derive(Clone, Debug, Default)]
pub struct BackupStats {
    pub manga_count: usize,
    pub anime_count: usize,
    pub chapter_count: usize,
    pub category_count: usize,
    pub repo_count: usize,
    pub history_count: usize,
    /// List sign-ins written into (or read from) the file.
    pub sign_ins: usize,
}

impl BackupStats {
    /// "3 manga", "3 manga and 1 anime" or "1 anime", for the messages after a backup or restore.
    pub fn titles_label(&self) -> String {
        match (self.manga_count, self.anime_count) {
            (m, 0) => format!("{m} manga"),
            (0, a) => format!("{a} anime"),
            (m, a) => format!("{m} manga and {a} anime"),
        }
    }
}

/// Which interface look is in use. Existing libraries stay on Classic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Look {
    Classic,
    Modern,
}

impl Look {
    pub fn as_str(self) -> &'static str {
        match self {
            Look::Classic => "classic",
            Look::Modern => "modern",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s == "modern" { Look::Modern } else { Look::Classic }
    }
}

/// Dark, light, or whatever the system is set to (Modern look only).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Dark,
    Light,
    System,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
            ThemeMode::System => "system",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            _ => ThemeMode::System,
        }
    }
}

/// Visual/performance tier for Modern Liquid Glass surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum GlassQuality {
    /// Picks Full, Lite, or Fast automatically from GPU tier and runtime frame budget.
    #[default]
    Auto,
    /// Complete Liquid Glass: adaptive backdrop capture, 9-tap Gaussian blur, optical refraction.
    Full,
    /// Ultra-lite 1/8-res scissored blur + 1-tap frosted sample + specular rim & press glow.
    Lite,
    /// Zero-pass fake translucent specular glass (0 captures, 0 blurs, locked 120 Hz on weak GPUs).
    Fast,
}

impl GlassQuality {
    pub const ALL: [GlassQuality; 4] = [
        GlassQuality::Auto,
        GlassQuality::Full,
        GlassQuality::Lite,
        GlassQuality::Fast,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            GlassQuality::Auto => "auto",
            GlassQuality::Full => "full",
            GlassQuality::Lite => "lite",
            GlassQuality::Fast => "fast",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "full" => GlassQuality::Full,
            "lite" => GlassQuality::Lite,
            "fast" | "fake" => GlassQuality::Fast,
            _ => GlassQuality::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GlassQuality::Auto => "Auto",
            GlassQuality::Full => "Full",
            GlassQuality::Lite => "Lite",
            GlassQuality::Fast => "Fast",
        }
    }

    /// Lower quality rank (Fast=0, Lite=1, Full=2) for comparing effective resolved tiers.
    pub fn rank(self) -> u8 {
        match self {
            GlassQuality::Fast => 0,
            GlassQuality::Lite => 1,
            GlassQuality::Full | GlassQuality::Auto => 2,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppSettings {
    pub look: Look,
    pub theme_mode: ThemeMode,
    /// Empty follows the device, independently of source and content languages.
    #[serde(default)]
    pub app_language: String,
    pub frosted_glass: bool,
    /// The glass switch was set by the user. Until it was, glass is on (it is part of
    /// Modern's look); after it, their choice stands.
    pub glass_chosen: bool,
    /// Modern glass quality: Auto (GPU tier + runtime guard), Full, Lite, or Fast (zero-pass).
    #[serde(default)]
    pub glass_quality: GlassQuality,
    /// Persisted GPU+Hz fingerprint for a runtime-learned Auto tier step-down.
    #[serde(default)]
    pub auto_glass_gpu: String,
    /// Persisted runtime-learned Auto tier ("full", "lite", or "fast") for `auto_glass_gpu`.
    #[serde(default)]
    pub auto_glass_tier: String,
    /// Reduce motion: no bounce, no growing or sliding, only short fades. Until the person has
    /// set the switch themselves (`reduce_chosen`) the device's own setting decides.
    #[serde(default)]
    pub reduce_motion: bool,
    /// Big-screen mode (the controller-driven interface) is on.
    #[serde(default)]
    pub big_screen: bool,
    /// The person turned big-screen mode on or off themselves.
    #[serde(default)]
    pub big_screen_chosen: bool,
    #[serde(default)]
    pub reduce_chosen: bool,
    /// The first-start setup guide was finished or skipped.
    pub setup_done: bool,
    /// Which page of the setup guide was last shown.
    pub setup_page: u8,
    /// The guide has already ticked the phone's language and English once.
    pub setup_langs_seeded: bool,
    /// The one-time note about the new look was shown.
    pub new_look_note_seen: bool,
    pub default_reader_mode: ReaderMode,
    pub show_nsfw_sources: bool,
    /// Installed extensions the extension list rates for all ages though they call
    /// themselves 18+.
    pub all_ages_pkgs: Vec<String>,
    /// Runtime-detected Cloudflare-protected hosts (`host` or `pkg:<pkg>`) mapped to last-seen Unix seconds (30-day TTL).
    pub cloudflare_hosts: std::collections::HashMap<String, i64>,
    /// Languages of sources and extensions to show (lowercase codes); empty means all.
    pub source_langs: Vec<String>,
    /// The languages that were ticked when All languages was ticked, so unticking All brings them back.
    pub source_langs_before_all: Vec<String>,
    pub local_dir: String,
    pub library_columns: u32,
    pub library_sort: LibrarySort,
    pub library_sort_asc: bool,
    pub library_display: LibraryDisplay,
    pub show_unread_badges: bool,
    /// Interface size; 0 = Automatic (follow the phone's text size).
    pub ui_scale: f32,
    pub show_category_tabs: bool,
    pub incognito_mode: bool,
    /// Tracking: send progress after reading or watching a chapter or an episode.
    pub tracking_after_reading: bool,
    /// Tracking: send progress after Mark read (true = always, false = never).
    pub tracking_after_mark_read: bool,
    /// Tracking: carry the sign-ins in a backup the person makes.
    pub tracking_backup_sign_ins: bool,
    /// Tracking: automatically pull higher chapter/episode progress from linked trackers.
    pub tracking_pull_progress: bool,
    /// Optional 3rd-party API (AniList): enrich Title Detail with banners, ratings, status, relations & recommendations.
    pub third_party_metadata: bool,
    /// Optional 3rd-party API (AniList): show anime next-episode countdowns & weekly airing schedule.
    pub third_party_airing: bool,
    /// Minutes before an opted-in anime airs to show the airing alert / Live Update (0 = off).
    pub airing_alert_mins: u32,
    /// Optional 3rd-party API (AniList): show scraper-free Trending / Seasonal / Top Rated discovery in Browse.
    pub third_party_discovery: bool,
    pub downloaded_only: bool,
    pub keep_screen_on: bool,
    pub auto_dual_page: bool,
    /// Open webtoons / manhwa in webtoon mode when no mode was picked for the manga.
    pub auto_webtoon: bool,
    pub dedup_chapters: bool,
    /// Library update: leave out manga marked Completed.
    pub update_skip_completed: bool,
    /// Library update: leave out manga with no chapter read yet.
    pub update_skip_not_started: bool,
    /// Library update: leave out manga that still have unread chapters.
    pub update_skip_unread: bool,
    /// Check the whole library on its own every this many hours; 0 = never.
    pub auto_update_hours: u32,
    /// Phone: the automatic check waits for Wi-Fi.
    pub auto_update_wifi_only: bool,
    /// Phone: the automatic check waits until the phone is charging.
    pub auto_update_charging: bool,
    /// Secure address lookup: 0 off, 1 when the normal lookup fails (default), 2 always.
    pub secure_dns_mode: u8,
    /// Which lookup service: 0 Cloudflare, 1 Google, 2 Quad9.
    pub secure_dns_provider: u8,
    /// When the last automatic check started, in seconds since 1970.
    pub last_auto_update: i64,
    /// Non-zero (ms since 1970) while an automatic update cycle is still incomplete across
    /// background wakes or app restarts; resumed runs only check titles older than this timestamp.
    pub auto_update_cycle_ms: i64,
    /// Non-zero (ms since 1970) when a foreground manual library update was interrupted by OS
    /// background suspension/kill before reaching 100%; cleared on completion or explicit Stop.
    pub manual_sync_resume_ms: i64,
    /// Which side (`true` = Anime, `false` = Manga) `manual_sync_resume_ms` belongs to.
    pub manual_sync_resume_anime: bool,
    /// When a check of the whole library last finished, in milliseconds since 1970, for each
    /// side. Updates says it in words ("Checked 2 hours ago"). 0 = not remembered yet.
    pub last_checked_manga: i64,
    pub last_checked_anime: i64,
    /// Save a backup on its own every this many hours; 0 = never.
    pub auto_backup_hours: u32,
    /// How many automatic backups stay in the folder; older ones are deleted.
    pub auto_backup_keep: u32,
    /// Where automatic backups go: a folder path, or on a phone the folder Android granted.
    pub auto_backup_folder: String,
    /// When the last automatic backup was made, in seconds since 1970.
    pub last_auto_backup: i64,
    pub npu_upscale: bool,
    pub npu_model_realesrgan: bool,
    /// Desktop: pages are sharpened by NVIDIA's RTX Video Super Resolution instead.
    pub sharpen_rtx: bool,
    /// Apple (macOS 26+ / iOS 26+): pages are sharpened by Apple's VideoToolbox AI super-resolution.
    pub sharpen_apple: bool,
    /// Sharpen a chapter's pages once after it downloads, saving them at 2x.
    pub download_sharpen: bool,
    /// The Manga / Anime switch in the main screens.
    pub media_kind: MediaKind,
    /// Player: preferred quality ("" = the extension's choice / highest), e.g. "720p".
    pub player_quality: String,
    /// Player: seconds a double-tap skips.
    pub player_skip_s: i32,
    /// Player: an episode counts as watched past this percentage.
    pub player_watched_pct: i32,
    /// Player: show subtitles when the video has them.
    pub player_subs_on: bool,
    /// Player: automatically start the next episode when the current one finishes.
    pub player_autoplay_next: bool,
    /// Player: which upscaler enlarges low-resolution video on the graphics chip, a key
    /// from [`PLAYER_UPSCALERS`].
    pub player_upscaler: String,
    /// Draw frames in between the video's own so motion looks smoother:
    /// 0 is off, 2 to 5 shows that many pictures for each video frame.
    pub player_smooth: u32,
    /// Computer: how those pictures are made.
    pub player_smooth_method: SmoothMethod,
    /// Computer: what gives way when the graphics card runs out of time.
    pub player_gives_way: GiveWay,
    /// Desktop with an NVIDIA RTX card: turn video into HDR with RTX Video HDR.
    pub player_rtx_hdr: bool,
    /// Phone landscape: bed-safe one-hand controls anchored to the right or left thumb corner.
    pub player_one_hand: PlayerOneHand,
    /// Translation: the language to translate into ("English" or "Indonesian").
    pub translate_language: String,
    /// Translation: titles whose pages are read as a chosen script ("ja", "ko", "zh", "latin"), by title id.
    /// A title not listed follows its source's language.
    pub translate_from: std::collections::BTreeMap<i64, String>,
    /// Translation: source languages whose readers to download, e.g. "ja,ko,zh".
    pub translate_sources: String,
    /// Torrentio add-on: how much kept videos may take, in GB (0 = the device's own default:
    /// 5 on a phone, 20 on a computer).
    pub torrentio_store_gb: u32,
    /// Torrentio add-on: how fast others may take parts from us, KB a second (0 = no limit).
    pub torrentio_up_kbps: u32,
    /// Torrentio add-on: may it use mobile data (phones).
    pub torrentio_mobile_data: bool,
    /// Torrentio add-on: the link pasted from Torrentio's configure page ("" = its defaults).
    pub torrentio_link: String,
    /// Add-ons: the GitHub page ("owner/repo") they come from; "" = the built-in one.
    pub addon_source: String,
    /// Add-ons: the key each page offered when it was first used (see `addon_source::key_for`).
    pub addon_keys: String,
    /// Torrentio add-on: the first-use notice has been shown.
    pub torrentio_notice_seen: bool,
    /// Torrentio add-on: the languages whose versions show, two-letter codes in a comma list
    /// ("" = all languages).
    pub torrentio_show_langs: String,
    /// Torrentio add-on: the sound a video starts in ("" = the video's own choice).
    pub torrentio_sound_lang: String,
    /// Torrentio add-on: the subtitles a video starts in ("" = the video's own choice, "off").
    pub torrentio_sub_lang: String,
    /// Translation service: "openai", "anthropic", "gemini", or "" before one is picked.
    pub translate_kind: String,
    /// Translation service address (OpenAI-compatible services only).
    pub translate_address: String,
    pub translate_model: String,
    /// The service passed Check connection with the settings as they are now.
    pub translate_checked: bool,
    /// Pages sent to the service in one request.
    pub translate_pages: u32,
    /// Send a picture of each text box with the words, so the service reads
    /// the text itself. Off: only words leave the phone.
    pub translate_pictures: bool,
    /// How hard the translation model thinks: "low", "medium" or "high".
    /// Empty leaves it to the service.
    pub translate_effort: String,
    /// Read translated pages when a chapter has them.
    pub show_translated: bool,
    /// The reader's one-time guide (where to tap, which way pages go) was put away.
    pub reader_hint_seen: bool,
    /// The one-time tip about holding (or right-clicking) a chapter to select several was shown.
    pub select_tip_seen: bool,
    /// Sources opened from Browse, newest first (a few); each side shows its newest under
    /// "Last used".
    pub recent_sources: Vec<i64>,
    /// Sources pinned to the top of Browse.
    pub pinned_sources: Vec<i64>,
    /// Prioritized target source IDs for Manga migration (empty = all searchable sources).
    pub migrate_sources: Vec<i64>,
    /// Prioritized target source IDs for Anime migration (empty = all searchable sources).
    pub migrate_anime_sources: Vec<i64>,
    /// Check pre-release / preview app builds in addition to stable releases.
    pub app_update_prerelease: bool,
    /// Unix epoch seconds when the app last completed an update check.
    pub app_update_last_check: i64,
    /// Optional DIY E2EE sync server URL (empty = sync disabled / zero overhead).
    pub sync_url: String,
    /// Optional local Wi-Fi fast-path URL (tries LAN first at home, falls back to `sync_url`).
    pub sync_lan_url: String,
    /// Automatically sync when configured (startup pull & after reading).
    pub sync_auto: bool,
    /// Include Private Vault items in encrypted remote sync snapshots/deltas.
    pub sync_include_private: bool,
    /// Unix epoch ms when the last sync completed successfully.
    pub sync_last_ok_ms: i64,
    /// Last sync error shown on the Sync & cache settings page (cleared on success).
    pub sync_last_err: String,
    /// Dedicated persistent cache pool size limit in MiB (`0` = unlimited).
    pub cache_pool_mb: u32,
    /// Sliding expiry in days for unused persistent cache entries (`0` = never expire).
    pub cache_ttl_days: u32,
    /// Opt-in: share this device's cached covers/pages & non-private downloads with paired LAN peers.
    pub lan_cache_share: bool,
    /// Reuse cached covers/pages & downloaded chapters/episodes from paired LAN peers before network.
    pub lan_cache_use: bool,
    /// Optional explicit LAN / Tailscale peer IP:port (strictly local/private IPs only; never Cloudflare).
    pub lan_cache_peer: String,
    /// Opt-in: personal zero-knowledge E2EE server media cache (Disk / S3 / R2 via holo-sync / holo-server).
    pub cloud_cache_enabled: bool,
    /// Opt-in: cache anime HLS video segments when connected to a `holo-server` with HLS cache enabled.
    pub hls_cache_enabled: bool,
    /// Desktop only: run embedded `holo-server` on this PC (starts on launch when enabled).
    pub desktop_server_enabled: bool,
    /// Light Novel reader layout: `"scroll"` or `"paged"`.
    #[serde(default = "default_novel_mode")]
    pub novel_mode: String,
    /// Light Novel reader theme: `"auto"`, `"light"`, `"sepia"`, `"dark"`, or `"amoled"`.
    #[serde(default = "default_novel_theme")]
    pub novel_theme: String,
    /// Light Novel reader font family: `"serif"` or `"sans"`.
    #[serde(default = "default_novel_font")]
    pub novel_font: String,
    /// Light Novel reader font size in sp (`12.0..=32.0`).
    #[serde(default = "default_novel_font_size")]
    pub novel_font_size_sp: f32,
    /// Light Novel reader line height multiplier (`1.2..=2.2`).
    #[serde(default = "default_novel_line_height")]
    pub novel_line_height: f32,
    /// Light Novel reader horizontal margin in dp (`8.0..=64.0`).
    #[serde(default = "default_novel_margin_dp")]
    pub novel_margin_dp: f32,
    /// Light Novel reader paragraph gap in em (`0.2..=2.0`).
    #[serde(default = "default_novel_para_spacing")]
    pub novel_para_spacing_em: f32,
}

fn default_novel_mode() -> String { "scroll".into() }
fn default_novel_theme() -> String { "auto".into() }
fn default_novel_font() -> String { "serif".into() }
fn default_novel_font_size() -> f32 { 18.0 }
fn default_novel_line_height() -> f32 { 1.6 }
fn default_novel_margin_dp() -> f32 { 20.0 }
fn default_novel_para_spacing() -> f32 { 0.75 }

/// The player's upscalers, in the order the settings row cycles through them.
pub const PLAYER_UPSCALERS: [(&str, &str); 8] = [
    ("off", "Off"),
    ("anime4k", "Anime4K"),
    ("gsr", "Snapdragon GSR"),
    ("fsr", "AMD FSR"),
    ("nis", "NVIDIA NIS"),
    ("rtx", "NVIDIA RTX"),
    ("metalfx", "Apple MetalFX"),
    ("apple_ai", "Apple AI"),
];

/// The name shown for an upscaler key; anything unknown counts as off.
pub fn player_upscaler_name(key: &str) -> &'static str {
    PLAYER_UPSCALERS.iter().find(|(k, _)| *k == key).map_or("Off", |(_, n)| n)
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            look: Look::Classic,
            theme_mode: ThemeMode::System,
            app_language: String::new(),
            frosted_glass: true,
            glass_chosen: false,
            glass_quality: GlassQuality::Auto,
            auto_glass_gpu: String::new(),
            auto_glass_tier: String::new(),
            reduce_motion: false,
            big_screen: false,
            big_screen_chosen: false,
            reduce_chosen: false,
            setup_done: true,
            setup_page: 0,
            setup_langs_seeded: true,
            new_look_note_seen: false,
            default_reader_mode: ReaderMode::Rtl,
            // Show 18+ sources by default outside App Store builds; App Store builds default to off.
            show_nsfw_sources: !cfg!(feature = "appstore"),
            all_ages_pkgs: Vec::new(),
            cloudflare_hosts: std::collections::HashMap::new(),
            source_langs: vec!["en".into(), "all".into()],
            source_langs_before_all: Vec::new(),
            local_dir: String::new(),
            library_columns: 3,
            library_sort: LibrarySort::Alphabetical,
            library_sort_asc: true,
            library_display: LibraryDisplay::CompactGrid,
            show_unread_badges: true,
            ui_scale: 0.0,
            show_category_tabs: true,
            incognito_mode: false,
            tracking_after_reading: true,
            tracking_after_mark_read: true,
            tracking_backup_sign_ins: false,
            tracking_pull_progress: false,
            third_party_metadata: false,
            third_party_airing: false,
            airing_alert_mins: 30,
            third_party_discovery: false,
            downloaded_only: false,
            keep_screen_on: true,
            auto_dual_page: true,
            auto_webtoon: true,
            dedup_chapters: false,
            update_skip_completed: false,
            update_skip_not_started: false,
            update_skip_unread: false,
            auto_update_hours: 0,
            auto_update_wifi_only: true,
            auto_update_charging: false,
            secure_dns_mode: 1,
            secure_dns_provider: 0,
            last_auto_update: 0,
            auto_update_cycle_ms: 0,
            manual_sync_resume_ms: 0,
            manual_sync_resume_anime: false,
            last_checked_manga: 0,
            last_checked_anime: 0,
            auto_backup_hours: 0,
            auto_backup_keep: 5,
            auto_backup_folder: String::new(),
            last_auto_backup: 0,
            media_kind: MediaKind::Manga,
            player_quality: String::new(),
            player_skip_s: 10,
            player_watched_pct: 90,
            player_subs_on: true,
            player_autoplay_next: true,
            player_upscaler: "off".into(),
            player_smooth: 0,
            player_smooth_method: SmoothMethod::Automatic,
            player_gives_way: GiveWay::Sharpness,
            player_rtx_hdr: false,
            player_one_hand: PlayerOneHand::Off,
            npu_upscale: false,
            npu_model_realesrgan: cfg!(not(any(target_os = "android", target_os = "ios"))),
            sharpen_rtx: false,
            sharpen_apple: false,
            download_sharpen: false,
            translate_language: "English".into(),
            translate_from: Default::default(),
            translate_sources: "ja,ko,zh".into(),
            torrentio_store_gb: 0,
            torrentio_up_kbps: 500,
            torrentio_mobile_data: false,
            torrentio_link: String::new(),
            addon_source: String::new(),
            addon_keys: String::new(),
            torrentio_notice_seen: false,
            torrentio_show_langs: String::new(),
            torrentio_sound_lang: String::new(),
            torrentio_sub_lang: String::new(),
            translate_kind: String::new(),
            translate_address: String::new(),
            translate_model: String::new(),
            translate_checked: false,
            translate_pages: 4,
            translate_pictures: false,
            translate_effort: String::new(),
            show_translated: true,
            reader_hint_seen: false,
            select_tip_seen: false,
            recent_sources: Vec::new(),
            pinned_sources: Vec::new(),
            migrate_sources: Vec::new(),
            migrate_anime_sources: Vec::new(),
            app_update_prerelease: false,
            app_update_last_check: 0,
            sync_url: String::new(),
            sync_lan_url: String::new(),
            sync_auto: true,
            sync_include_private: true,
            sync_last_ok_ms: 0,
            sync_last_err: String::new(),
            cache_pool_mb: crate::disk_cache::DEFAULT_CACHE_POOL_MB,
            cache_ttl_days: crate::disk_cache::DEFAULT_CACHE_TTL_DAYS,
            lan_cache_share: false,
            lan_cache_use: true,
            lan_cache_peer: String::new(),
            cloud_cache_enabled: false,
            hls_cache_enabled: false,
            desktop_server_enabled: false,
            novel_mode: default_novel_mode(),
            novel_theme: default_novel_theme(),
            novel_font: default_novel_font(),
            novel_font_size_sp: default_novel_font_size(),
            novel_line_height: default_novel_line_height(),
            novel_margin_dp: default_novel_margin_dp(),
            novel_para_spacing_em: default_novel_para_spacing(),
        }
    }
}

/// One translation that was pressed, as the Translations page shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TranslateRun {
    pub id: i64,
    pub chapter_id: i64,
    pub manga_id: i64,
    pub manga_title: String,
    pub chapter_name: String,
    /// "waiting", "running", "done", "failed", "cancelled" or "stopped".
    pub status: String,
    pub error: String,
    pub lettered: usize,
    pub created_ms: i64,
    pub finished_ms: i64,
    /// One line per step, each starting with the time.
    pub log: String,
}

/// A site's description as plain words: HTML line breaks become line breaks, other tags go,
/// character references are decoded, and simple markup markers (`*`, `**`, a `_` that opens or
/// closes a word) are dropped. Line breaks are kept (one per source line; blank lines and
/// trailing spaces go). The one cleaner both title pages use.
pub fn plain_description(s: &str) -> String {
    let mut text = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('<') {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        let tag_end = rest.find('>').filter(|&n| n <= 40);
        let is_tag = tag_end.is_some() && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match (is_tag, tag_end) {
            (true, Some(n)) => {
                let tag = rest[1..n].trim_start_matches('/').trim().to_ascii_lowercase();
                if tag == "br" || tag.starts_with("br ") || tag.starts_with("br/") || rest.starts_with("</p") || rest.starts_with("</div") {
                    text.push('\n');
                }
                rest = &rest[n + 1..];
            }
            _ => {
                text.push('<');
                rest = &rest[1..];
            }
        }
    }
    text.push_str(rest);
    let text = decode_html_text(&text.replace("\r\n", "\n").replace('\r', "\n"));
    let mut out = String::with_capacity(text.len());
    let mut lines = 0;
    for line in text.lines() {
        let chars: Vec<char> = line.chars().collect();
        let mut clean = String::with_capacity(line.len());
        for (i, &c) in chars.iter().enumerate() {
            match c {
                '*' => {}
                '_' => {
                    let inside = i > 0 && i + 1 < chars.len() && chars[i - 1].is_alphanumeric() && chars[i + 1].is_alphanumeric();
                    if inside {
                        clean.push(c);
                    }
                }
                _ => clean.push(c),
            }
        }
        let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.is_empty() {
            continue;
        }
        if lines > 0 {
            out.push('\n');
        }
        out.push_str(&clean);
        lines += 1;
    }
    out
}

/// The story part of a plain description: the lines up to the first one that starts a block of
/// facts a site tacks on ("Japanese: ...", "Aired: ...", "External Links: ..."). The whole text
/// when it starts with such a line.
pub fn synopsis_of(plain: &str) -> &str {
    const LABELS: [&str; 14] = ["japanese", "synonyms", "synonym", "aired", "season", "external links", "links", "status", "type", "episodes", "studio", "studios", "source", "premiered"];
    let mut at = 0;
    for line in plain.split('\n') {
        let label = line.split_once(':').map(|(l, _)| l.trim().to_ascii_lowercase());
        if at > 0 && label.is_some_and(|l| LABELS.contains(&l.as_str())) {
            return plain[..at - 1].trim_end();
        }
        at += line.len() + 1;
    }
    plain
}

/// Turns HTML character references (`&#x2019;`, `&#39;`, `&amp;`, `&quot;`, ...) in text an
/// extension handed over into the characters themselves. A bare `&` or an unknown name stays.
pub fn decode_html_text(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest[1..].find(';').filter(|&n| n <= 10).and_then(|n| {
            let name = &rest[1..1 + n];
            let ch = if let Some(num) = name.strip_prefix('#') {
                let code = match num.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => num.parse::<u32>().ok(),
                };
                code.and_then(char::from_u32)
            } else {
                match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some('\u{a0}'),
                    "ndash" => Some('\u{2013}'),
                    "mdash" => Some('\u{2014}'),
                    "hellip" => Some('\u{2026}'),
                    "lsquo" => Some('\u{2018}'),
                    "rsquo" => Some('\u{2019}'),
                    "ldquo" => Some('\u{201c}'),
                    "rdquo" => Some('\u{201d}'),
                    _ => None,
                }
            };
            ch.map(|c| (c, n + 2))
        });
        match decoded {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

impl MangaItem {
    /// Plain text for every word that came from the site.
    pub fn decode_site_text(&mut self) {
        for f in [&mut self.title, &mut self.author, &mut self.artist, &mut self.description, &mut self.genre] {
            if f.contains('&') {
                *f = decode_html_text(f);
            }
        }
    }
}

impl ChapterItem {
    pub fn decode_site_text(&mut self) {
        for f in [&mut self.name, &mut self.scanlator] {
            if f.contains('&') {
                *f = decode_html_text(f);
            }
        }
    }
}

fn parse_leading_number(s: &str) -> Option<f32> {
    let trimmed = s.trim_start_matches(|c: char| !c.is_ascii_digit());
    let end = trimmed
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(trimmed.len());
    let tok = trimmed[..end].trim_end_matches('.');
    if tok.is_empty() {
        return None;
    }
    tok.parse::<f32>().ok().filter(|v| v.is_finite())
}

pub(crate) fn chapter_dedup_key(ch: &ChapterItem) -> Option<i64> {
    if ch.chapter_number >= 0.0 && ch.chapter_number.is_finite() {
        return Some((ch.chapter_number * 100.0).round() as i64);
    }
    let lower = ch.name.to_ascii_lowercase();
    // Prefer explicit chapter markers so "Vol.12 Ch.106" extracts 106 (never 12!)
    for marker in ["chapter", "ch.", "ch ", "episode", "ep.", "ep ", "#"] {
        if let Some(pos) = lower.find(marker) {
            let after = &lower[pos + marker.len()..];
            if let Some(v) = parse_leading_number(after) {
                return Some((v * 100.0).round() as i64);
            }
        }
    }
    // Fallback: skip any "vol.N" / "volume N" prefix before extracting a bare number
    let mut scan = lower.as_str();
    for vmark in ["volume", "vol.", "vol "] {
        if let Some(pos) = scan.find(vmark) {
            let after = scan[pos + vmark.len()..].trim_start();
            let skip = after
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(after.len());
            scan = &after[skip..];
            break;
        }
    }
    parse_leading_number(scan).map(|v| (v * 100.0).round() as i64)
}

/// Collapses duplicate chapters uploaded by multiple scanlation groups into a single chapter per
/// chapter number, preserving original chapter order and preferring read/in-progress or newest releases.
pub fn deduplicate_chapters(chapters: &[ChapterItem]) -> Vec<ChapterItem> {
    let mut out: Vec<ChapterItem> = Vec::with_capacity(chapters.len());
    let mut seen: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    for ch in chapters {
        let Some(key) = chapter_dedup_key(ch) else {
            out.push(ch.clone());
            continue;
        };
        if let Some(&idx) = seen.get(&key) {
            let existing = &mut out[idx];
            let any_read = existing.read || ch.read;
            let best_page = existing.last_page_read.max(ch.last_page_read);
            let cur_prio = (
                existing.read,
                existing.last_page_read,
                !existing.scanlator.trim().is_empty(),
                existing.date_upload,
            );
            let new_prio = (
                ch.read,
                ch.last_page_read,
                !ch.scanlator.trim().is_empty(),
                ch.date_upload,
            );
            if new_prio > cur_prio {
                *existing = ch.clone();
            }
            existing.read = any_read;
            existing.last_page_read = best_page;
        } else {
            seen.insert(key, out.len());
            out.push(ch.clone());
        }
    }
    out
}

#[cfg(test)]
mod html_text_tests {
    const SOURCE: &str = "Second part of **Mahou no Shimai** Lulutto Lilly.\n\nJapanese: 魔法の姉妹\nAired: Oct 04, 2026 to ?\nSeason: Fall 2026\n\n*External Links:*\n[Site](https://example.com)";

    #[test]
    fn a_site_description_loses_its_markers_and_keeps_its_line_breaks() {
        let plain = plain_description(SOURCE);
        assert_eq!(plain.lines().count(), 6, "{plain:?}");
        assert!(plain.starts_with("Second part of Mahou no Shimai Lulutto Lilly.\nJapanese: 魔法の姉妹\nAired"), "{plain:?}");
        assert!(!plain.contains('*'));
        assert_eq!(plain_description("_Hello_ snake_case and __bold__ <br>next &amp; <i>last</i>"), "Hello snake_case and bold\nnext & last");
        assert_eq!(plain_description("a < b and c > d"), "a < b and c > d");
        assert_eq!(plain_description(""), "");
    }

    #[test]
    fn the_synopsis_stops_before_the_facts_a_site_tacks_on() {
        let plain = plain_description(SOURCE);
        assert_eq!(synopsis_of(&plain), "Second part of Mahou no Shimai Lulutto Lilly.");
        // A text that starts with a label is shown whole; one with none is untouched.
        assert_eq!(synopsis_of("Aired: Oct 2026\nA story."), "Aired: Oct 2026\nA story.");
        assert_eq!(synopsis_of("One.\nTwo."), "One.\nTwo.");
    }

    use super::*;

    #[test]
    fn character_references_become_characters_and_a_bare_ampersand_stays() {
        assert_eq!(decode_html_text("It&#x2019;s"), "It\u{2019}s");
        assert_eq!(decode_html_text("Tom &amp; Jerry"), "Tom & Jerry");
        assert_eq!(decode_html_text("&quot;Hi&quot;"), "\"Hi\"");
        assert_eq!(decode_html_text("don&#39;t"), "don't");
        assert_eq!(decode_html_text("R & D; fish & chips &"), "R & D; fish & chips &");
        assert_eq!(decode_html_text("&unknown; &#xZZ; &#;"), "&unknown; &#xZZ; &#;");
        assert_eq!(decode_html_text("&amp;amp;"), "&amp;");
    }
}
