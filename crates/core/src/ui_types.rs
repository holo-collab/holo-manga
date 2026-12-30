//! Core UI enums, screens, outbound host commands, and prompt/rail constants.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainTab {
    Library,
    Updates,
    History,
    Browse,
    More,
}

impl MainTab {
    pub const ALL: [MainTab; 5] = [
        MainTab::Library,
        MainTab::Updates,
        MainTab::History,
        MainTab::Browse,
        MainTab::More,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MainTab::Library => "Library",
            MainTab::Updates => "Updates",
            MainTab::History => "History",
            MainTab::Browse => "Browse",
            MainTab::More => "More",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowseSubTab {
    Sources,
    Extensions,
    Migrate,
}

impl BrowseSubTab {
    /// Migrate isn't a tab any more: it lives in More as "Switch sources".
    pub const ALL: [BrowseSubTab; 2] = [BrowseSubTab::Sources, BrowseSubTab::Extensions];

    pub fn label(self) -> &'static str {
        match self {
            BrowseSubTab::Sources => "Sources",
            BrowseSubTab::Extensions => "Extensions",
            BrowseSubTab::Migrate => "Migrate",
        }
    }
}

/// Which glass segmented pill control is currently being held or scrubbed under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegDragKind {
    MediaSwitch,
    ExtKindTabs,
    SourceFeed,
    DiscoverMedia,
    DiscoverKind,
    ThemeMode,
    StatsMedia,
    LibPanelTab,
    LibPanelDisplay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibSheetTab {
    Filter,
    Sort,
    Display,
}

impl LibSheetTab {
    pub const ALL: [LibSheetTab; 3] = [LibSheetTab::Filter, LibSheetTab::Sort, LibSheetTab::Display];
    pub fn label(self) -> &'static str {
        match self {
            LibSheetTab::Filter => "Filter",
            LibSheetTab::Sort => "Sort",
            LibSheetTab::Display => "Display",
        }
    }
}

/// "1 title", "387 titles".
pub fn titles_label(n: usize) -> String {
    if n == 1 { "1 title".into() } else { format!("{n} titles") }
}

/// Converts Light Novel permille scroll progress (`0..=1000` stored in `last_page_read`) to a
/// clamped `1..=99` display percentage for in-progress chapters.
pub fn novel_progress_pct(permille: i32) -> i32 {
    ((permille as f32) / 10.0).round().clamp(1.0, 99.0) as i32
}

impl AppState {
    pub fn titles_label_tr(&self, n: usize) -> String {
        if n == 1 {
            self.tr("1 title").into()
        } else {
            crate::i18n::interpolate(self.tr("{n} titles"), &[("n", &n.to_string())])
        }
    }
}

/// What the button on a message does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToastAction {
    /// Opens Settings → Translation.
    TranslateSettings,
    /// Opens the Add-ons page.
    Addons,
    /// Puts back the History entry just removed.
    UndoHistory,
    /// Marks the chapters just marked read as unread again.
    UndoMarkRead,
    /// Opens an available app update confirmation or release dialog.
    AppUpdate,
    /// Opens Extension Repositories so the person can add a compatible repo list.
    ExtensionRepos,
}

impl ToastAction {
    /// The words on the button.
    pub fn label(self) -> &'static str {
        match self {
            ToastAction::TranslateSettings => "Settings",
            ToastAction::Addons => "Add-ons",
            ToastAction::UndoHistory | ToastAction::UndoMarkRead => "Undo",
            ToastAction::AppUpdate => "Update",
            ToastAction::ExtensionRepos => "Repos",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    Appearance,
    Library,
    Reader,
    Player,
    Browse,
    DataStorage,
    Translation,
    /// Signing in to list sites; the one place the feature shows while nothing is signed in.
    Tracking,
    /// The AI service a translation is sent to; opened from Translation.
    AiService,
    /// The Torrentio add-on's page; opened from its row on Add-ons, never in `HUB`.
    Torrentio,
    /// One extension's own settings (named by `ext_settings`); never in `HUB`.
    Extension,
    /// Unified Sync & Cache hub (setup checklist, E2EE sync, server media cache, LAN peer sharing).
    DiySync,
    /// Ephemeral local Wi-Fi QR/code transfer; opened from Data and storage.
    LanTransfer,
    About,
}

impl SettingsSection {
    /// A page that is its own screen on every layout (never a section of the one wide Settings
    /// page): the AI service form, the Torrentio add-on's page, Sync & cache, and Wi-Fi transfer.
    pub fn own_page(self) -> bool {
        matches!(self, SettingsSection::AiService | SettingsSection::Torrentio | SettingsSection::Extension | SettingsSection::DiySync | SettingsSection::LanTransfer)
    }

    pub const HUB: [SettingsSection; 8] = [
        SettingsSection::Appearance,
        SettingsSection::Library,
        SettingsSection::Reader,
        SettingsSection::Player,
        SettingsSection::Browse,
        SettingsSection::DataStorage,
        SettingsSection::Translation,
        SettingsSection::Tracking,
    ];

    /// The sections of the Settings list for a platform that lacks some things: `HUB` less the
    /// sections whose whole point it cannot do.
    pub fn hub_for(lacks: &[Lacks]) -> Vec<SettingsSection> {
        Self::HUB.iter().copied().filter(|s| !(*s == SettingsSection::Translation && lacks.contains(&Lacks::Translation))).collect()
    }

    pub fn title(self) -> &'static str {
        match self {
            SettingsSection::Appearance => "Appearance",
            SettingsSection::Library => "Library",
            SettingsSection::Reader => "Reader",
            SettingsSection::Player => "Player",
            SettingsSection::Browse => "Browse",
            SettingsSection::DataStorage => "Data and storage",
            SettingsSection::Translation => "Translation",
            SettingsSection::Tracking => "Tracking",
            SettingsSection::AiService => "AI service",
            SettingsSection::Torrentio => "Torrentio",
            SettingsSection::Extension => "Extension settings",
            SettingsSection::DiySync => "Sync & cache",
            SettingsSection::LanTransfer => "Nearby & Wi-Fi transfer",
            SettingsSection::About => "About",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowseFeed {
    Popular,
    Latest,
    Search,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    Main(MainTab),
    PrivateLibrary,
    SourceBrowse,
    GlobalSearch,
    MangaDetail,
    Reader,
    NovelReader,
    Extensions,
    Categories,
    MigrateSource,
    MigrateSearch,
    /// More > "Switch sources": each source the library uses.
    MigrateList,
    /// Choosing & prioritizing replacement sources before or during migration.
    MigrateTargets,
    Settings,
    SettingsSub(SettingsSection),
    Player,
    /// Why titles failed in the last library update.
    UpdateErrors,
    /// A source's filters (genres, status, order...).
    SourceFilters,
    /// Which languages of sources and extensions to show.
    Languages,
    /// Many manga being matched and moved at once.
    BulkMigrate,
    /// Every translation pressed, newest first.
    /// More > Downloads: running, failed and finished downloads.
    Downloads,
    /// More > Add-ons: the extra downloads (NVIDIA's video files, Qualcomm's AI chip files, the translation pack).
    Addons,
    /// Settings > Tracking > Sync log: what was sent to each list site and what waits.
    TrackingLog,
    /// Settings > Tracking > Link library: find library titles on a list site and link them.
    TrackingLinkLibrary,
    /// Settings > Tracking > Import from tracker: pull remote list and add to Holo library.
    TrackingImport,
    /// Opt-in weekly anime airing calendar (AniList).
    AiringSchedule,
    /// Opt-in scraper-free Browse discovery charts (Trending / Seasonal / Top Rated).
    Discover,
    Translations,
    /// More > Statistics: reading/watching time, daily charts, leaderboard, library & habits.
    Statistics,
    /// Drill-down "See all" list opened from Statistics (Titles, Genres, or Sources).
    StatisticsList(crate::stats::StatsListKind),
    /// One translation's step-by-step log.
    TranslationLog,
    /// The translation service's models, to pick one.
    TranslateModels,
    /// The languages a chapter can be translated into, to pick one.
    TranslateLanguages,
    /// The first-start guide; a root screen.
    Setup(SetupPage),
}

/// Where the library's category tabs are; see [AppState::category_strip].
#[derive(Clone, Copy, Debug)]
pub struct CategoryStrip {
    /// Where the first shown tab starts (after the left arrow, if any).
    pub left: f32,
    pub tab_w: f32,
    pub first: usize,
    pub shown: usize,
    pub arrows: bool,
    pub arrow_w: f32,
    /// The strip's right edge.
    pub right: f32,
}

impl CategoryStrip {
    /// Where tab `i` (counting All as 0) starts.
    pub fn tab_x(&self, i: usize) -> f32 {
        self.left + (i as f32 - self.first as f32) * self.tab_w
    }
}

/// A thing a platform cannot do at all, so nothing for it is offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lacks {
    /// Running by itself on a timer (automatic backups to a chosen folder).
    BackgroundBackup,
    /// The first-run guide has no Storage step (the platform's folders are fixed).
    SetupStorage,
    /// Sharpening pages (and the files and chip that do it).
    PageSharpening,
    /// Translating pages (the queue, the Translation settings): needs the translation pack.
    Translation,
    /// A screen that unfolds into two pages (the "Two pages when unfolded" row).
    Unfolding,
    /// Library updates started by the system on a timer (the automatic update rows).
    AutoUpdate,
    /// The secure address lookup rows (the app's own lookup through a chosen service).
    SecureDns,
    /// Unlocking the private library with the device's face or fingerprint.
    Biometric,
    /// A Qualcomm AI chip: the Reader's row for it says where sharpening runs instead.
    QualcommChip,
    /// The Android phone's own video shaders (Anime4K and Snapdragon GSR).
    PhoneVideoShaders,
    /// wgpu compute/fragment video shaders (Anime4K, NIS); direct GLES3 still supports GSR/FSR.
    WgpuVideoShaders,
    /// Frames drawn in between the video's own (smooth motion).
    SmoothMotion,
    /// In-app self-update download/install (e.g. iOS opens the release page instead).
    AppSelfInstall,
    /// Modern rounded/frosted glass look: locked to Classic flat UI in Lite builds.
    ModernLook,
    /// Video upscaler row and shader options (hidden in Lite builds).
    VideoUpscaling,
}

/// One opted-in upcoming anime episode airing countdown synced to the host OS.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiringAlert {
    pub manga_id: i64,
    pub anilist_id: i64,
    pub title: String,
    pub episode: i32,
    /// Airing timestamp in Unix seconds.
    pub airing_at: i64,
    /// Lead time in minutes before `airing_at` to display the alert / Live Update.
    pub lead_mins: u32,
}

#[derive(Clone, Debug)]
pub enum AppCmd {
    /// Desktop: big-screen mode went on (fill the screen) or off (put the window back).
    BigScreen { on: bool },
    /// Desktop: edit the host's open text field (from the big-screen keyboard).
    KeyboardEdit(KeyboardEdit),
    /// Save one library-check answer on the host's writing thread (only with
    /// `check_writes_elsewhere`); the result goes to `on_check_saved`.
    SaveCheckAnswer(CheckAnswer),
    /// Read the library lists on the host's writing thread, after what it saved before; the
    /// result goes to `on_library_read`.
    ReadLibrary(LibraryReadAsk),
    /// Something for the tracking worker. Only made while a tracker is signed in or signing in.
    Tracking(holo_track::Job),
    /// Open an address in the browser (a sign-in page). Printed as `***`.
    OpenInBrowser { url: Secret },
    /// Phone: ask for a background job that sends waiting updates (or cancel it).
    ScheduleTrackingJob { on: bool },
    /// Phone: a short buzz (a hold picked a chapter).
    Haptic,
    /// Desktop: the window in or out of full screen (a double click on a video).
    ToggleFullscreen,
    ReloadExtensions,
    /// Download the Torrentio add-on (its row's Download button).
    /// Download the add-on from `source` ("owner/repo"); `keys` is what the app remembers of each page's key.
    GetTorrentio { source: String, keys: String },
    /// The Add-ons page asks the host to read the source's list and say whether it names a later
    /// version than the installed one (answer: `on_torrentio_update_checked`, or
    /// `on_torrentio_update_skipped` when the host did not make the check). `mobile_data` is
    /// the add-on's "Use mobile data" rule: on a metered connection the host makes no check without it.
    CheckTorrentioUpdate { source: String, keys: String, mobile_data: bool },
    /// Replaces the add-on's program file with the source's later one, keeping its data and settings.
    UpdateTorrentio { source: String, keys: String },
    /// Ask the Torrentio add-on how the version being loaded is doing (`GET /stats?hash=`) and
    /// answer with `on_torrent_stats`. The core asks about once a second while a version loads
    /// or buffers and stops when it plays smoothly.
    PollTorrentStats { hash: String },
    /// The player closed: tell the Torrentio add-on (`POST /close`).
    CloseTorrent,
    /// Show (or, with None, turn off) a subtitle track inside the playing file, or play one of
    /// its sound tracks. `id` is `FileTrack::id`.
    SetFileTrack { kind: crate::player::TrackKind, id: Option<i64> },
    /// The add-on's settings as they are now: the host posts them to the running add-on
    /// (`POST /settings`, the same four names) and again every time the add-on starts. Sent
    /// when the add-on becomes present and on every change; never while it is missing.
    TorrentioSettings { store_limit_bytes: u64, up_limit_bps: u64, mobile_data: bool, torrentio_base: String },
    FetchSourceFeed {
        source_id: i64,
        feed: BrowseFeed,
        query: String,
        page: i32,
        /// The source's filters with their states, as JSON; empty for none.
        filters: String,
    },
    /// Ask a source for its filter list.
    FetchSourceFilters {
        source_id: i64,
    },
    /// A bulk migration's search for one manga on one source.
    FetchMigrateMatch {
        source_id: i64,
        query: String,
    },
    FetchGlobalSearch {
        source_id: i64,
        query: String,
    },
    /// Drops any still-queued older global search jobs on the host before starting a new search.
    CancelGlobalSearch,
    /// Drops any still-queued bulk migration search jobs when leaving or restarting bulk migration.
    CancelMigrateSearch,
    /// Drops any still-queued reader page fetches when closing the reader or changing chapters.
    CancelReaderPages,
    FetchMangaDetails {
        source_id: i64,
        manga_url: String,
        manga_title: String,
    },
    FetchChapters {
        source_id: i64,
        manga_url: String,
        manga_title: String,
        /// Part of a library update: may wait behind the site's other requests.
        background: bool,
    },
    FetchPageList {
        source_id: i64,
        chapter_url: String,
    },
    /// Fetches a Light Novel chapter's parsed rich-text document (local EPUB/TXT or LNReader JS plugin).
    FetchNovelChapter {
        source_id: i64,
        chapter_url: String,
    },
    LoadDownloadedPages {
        source_id: i64,
        chapter_url: String,
        downloaded_path: String,
        /// List the translated pages in `<downloaded_path>/.tl` instead.
        translated: bool,
    },
    /// Translate a downloaded chapter's pages into `<dir>/.tl`; reports progress and `ChapterTranslated`.
    TranslateChapter {
        chapter_id: i64,
        dir: String,
        script: holo_translate::lines::Script,
        language: String,
        pages: u32,
        /// Send pictures of the text boxes with the words.
        pictures: bool,
    },
    /// Stop a running translation.
    CancelTranslate {
        chapter_id: i64,
    },
    /// Show or update the notification for a chapter's translation. `active`
    /// while it runs (with a progress bar from `done`/`total`); otherwise it
    /// is the result, which the person can swipe away.
    TranslateNotice {
        chapter_id: i64,
        title: String,
        text: String,
        active: bool,
        done: usize,
        total: usize,
    },
    /// Ask the translation service which models it offers; answered by `on_translate_models`.
    ListTranslateModels,
    /// Take a chapter's translation notification away.
    TranslateNoticeGone {
        chapter_id: i64,
    },
    DownloadChapter {
        source_id: i64,
        manga_id: i64,
        chapter_id: i64,
        chapter_url: String,
        chapter_name: String,
    },
    DeleteDownloadedChapter {
        downloaded_path: String,
    },
    /// Stop a queued or running chapter / episode download and throw away what it fetched.
    CancelDownload {
        chapter_id: i64,
    },
    /// Save one episode's video (and its subtitles) for offline viewing.
    DownloadEpisode {
        source_id: i64,
        manga_id: i64,
        chapter_id: i64,
        episode_url: String,
        episode_name: String,
        quality: String,
    },
    /// Read a downloaded episode's description and answer like `FetchVideos`.
    LoadDownloadedEpisode {
        path: String,
    },
    ClearAllDownloads,
    FetchPageImage {
        source_id: i64,
        page_key: String,
        page_index: i32,
        page_url: String,
        image_url: String,
    },
    FetchCoverImage {
        source_id: i64,
        cover_key: String,
        url: String,
        prefetch_only: bool,
    },
    /// Save the current reader page image (or a normalized `[x, y, w, h]` crop) to Photos/Pictures or a file.
    SavePageImage {
        source_id: i64,
        page_index: i32,
        page_url: String,
        image_url: String,
        suggested_name: String,
        crop: Option<[f32; 4]>,
    },
    /// Losslessly stream-copy `[start_ms..end_ms]` of the active video into Movies/Videos/Files.
    ExportVideoClip {
        url: String,
        audio_url: Option<String>,
        headers: Vec<(String, String)>,
        start_ms: i64,
        end_ms: i64,
        suggested_name: String,
    },
    OpenWebView {
        url: String,
        title: String,
    },
    /// Opens a title's page on its site. The host asks the extension for the address (Mihon's
    /// getMangaUrl / getAnimeUrl: some keep only an id, such as MangaDot's "175" for
    /// /manga/175) and opens `fallback` when it cannot.
    OpenTitleWebsite {
        source_id: i64,
        url: String,
        title: String,
        fallback: String,
    },
    /// Sharpen a downloaded chapter's pages in place (2x), then report `ChapterSharpened`.
    SharpenChapter {
        chapter_id: i64,
        downloaded_path: String,
        realesrgan: bool,
    },
    FetchRepoIndex {
        repo_url: String,
    },
    /// Opens an extension's own settings page (quality, language and so on).
    OpenSourceSettings { source_id: i64 },
    /// Saves one of the extension's settings (the value as JSON); the host then sends the
    /// screen again with `on_source_settings`. Only where extensions run in the app.
    SetSourceSetting { source_id: i64, key: String, value_json: String },
    /// Asks an anime extension for an episode's servers and videos.
    FetchVideos { source_id: i64, episode_url: String },
    /// Loads the videos of a server the extension lists lazily.
    LoadHoster { token: String },
    /// Makes a listed video playable (its final address and headers).
    ResolveVideo { token: String },
    /// Starts Android's player on an address with the extension's request headers. `audio` lists the
    /// separate sound playlists or files the source names for this video (often none); a player that
    /// can play them next to the picture does.
    PlayVideo { url: String, headers: Vec<(String, String)>, resume_ms: i64, title: String, audio: Vec<crate::player::Track> },
    /// The player screen opened (true) or closed (false): Android turns landscape
    /// on a folded phone and allows picture-in-picture only while it is open.
    PlayerScreen { on: bool },
    /// The rotate button: lock the screen upright (true) or sideways (false) until the player
    /// closes. Closing needs no request of its own: `PlayerScreen { on: false }` restores it.
    PlayerOrientation { upright: bool },
    /// Download a subtitle file with the video's headers; answered by `on_subtitle_loaded`.
    FetchSubtitle { url: String, headers: Vec<(String, String)> },
    /// Stops playback and releases the player.
    StopPlayer,
    PausePlayer,
    ResumePlayer,
    SeekPlayer { ms: i64 },
    SetPlayerSpeed { speed: f32 },
    /// Screen brightness for this window, 0..1.
    SetBrightness { frac: f32 },
    /// The drawn look turned dark or light, so the phone's bar icons can be light or dark.
    SystemBars { dark: bool },
    /// The colours of the typing box's text and hint (0xRRGGBB), so it reads on the page the
    /// drawn look has now. Sent at the start and again whenever they change.
    SearchBoxInk { text: u32, hint: u32 },
    /// Media volume, 0..1.
    SetVolume { frac: f32 },
    /// Take an installed extension off the phone (or the computer).
    /// Look again at which extensions are really installed (cheap when nothing changed).
    CheckExtensions,
    RemoveExtension {
        pkg_name: String,
    },
    InstallExtension {
        apk_url: String,
        pkg_name: String,
    },
    ShowTextPrompt {
        kind: i32,
        title: String,
        hint: String,
        initial: String,
    },
    /// Phone: the typing line the keyboard writes into, laid over the field of the app's own
    /// question box (`show` false takes it away). `focus` raises the keyboard into it; `reset`
    /// empties it to `initial` (a new question or step; otherwise its letters are left alone);
    /// `class` is the keyboard (`InputClass`); the rectangle is in pixels; `text` and `hint_ink`
    /// are 0xRRGGBB.
    ShowPromptInput {
        show: bool,
        focus: bool,
        reset: bool,
        class: i32,
        initial: String,
        hint: String,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        text: u32,
        hint_ink: u32,
    },
    ShowInlineSearch {
        show: bool,
        /// Raise the keyboard into the box (false keeps the box, keyboard down).
        focus: bool,
        initial: String,
        hint: String,
        top_px: i32,
        height_px: i32,
        left_px: i32,
        right_px: i32,
    },
    PickLocalFolder,
    PickBackupToRestore {
        preset_private: bool,
    },
    /// Executes a backup restore after the user chose Normal vs Private in `RestoreDestDialog`.
    RestoreBackupFile {
        path: String,
        to_private: bool,
    },
    /// Phone: keep Android's backup schedule in step (at start and after each change).
    /// Carries everything the job needs, as it runs without the engine.
    ScheduleAutoBackup {
        hours: u32,
        folder: String,
        keep: u32,
    },
    /// Ask where automatic backups go.
    PickAutoBackupFolder,
    PickBackupToCreate {
        is_private: bool,
    },
    ClearCoverCache,
    /// Apply updated persistent cache size limit (MiB, 0 = unlimited) & sliding TTL (days, 0 = never),
    /// trigger immediate off-thread trim, and report updated usage back to `AppState`.
    UpdateCachePolicy {
        pool_mb: u32,
        ttl_days: u32,
    },
    /// Live-reconfigure direct LAN cache sharing/reuse and optional E2EE server media cache.
    ConfigureLanCache {
        share: bool,
        reuse: bool,
        manual_peer: String,
        incognito: bool,
        set_key: Option<Secret>,
        cloud_cache: bool,
        sync_url: String,
        sync_lan_url: String,
        hls_cache: bool,
        server_cache_backend: String,
        server_hls_supported: bool,
        server_episodes_remote: bool,
    },
    /// Ask host for live cache pool usage + LAN cache peer/hit status (and trigger a LAN probe).
    RefreshCacheStatus,
    /// A library update is running: show or refresh its progress notification.
    LibraryUpdateProgress {
        done: usize,
        total: usize,
        title: String,
        /// Anime side: the words say episodes, not chapters.
        anime: bool,
    },
    /// Run the automatic library check every `hours` (0 = cancel it), only on Wi-Fi
    /// and only while charging if asked. The phone hands the timing to Android.
    ScheduleAutoUpdate {
        hours: u32,
        wifi_only: bool,
        charging: bool,
    },
    /// Android 16+: open the system's Live Updates / promoted ongoing notifications settings screen.
    OpenLiveUpdateSettings,
    /// Sync upcoming opted-in anime airing alerts to the platform scheduler (Android Live Alerts / iOS Live Activity + local reminder).
    SyncAiringAlerts(Vec<AiringAlert>),
    /// The automatic check is over on both sides (or had nothing to do).
    /// `retry`: the run could not start for lack of a network; ask the system to try again later.
    AutoUpdateFinished { retry: bool },
    /// The library update finished: replace the progress notification with a summary.
    LibraryUpdateDone {
        new_chapters: usize,
        updated_manga: usize,
        failed: usize,
        /// Each title that got new items, with how many.
        titles: Vec<(String, usize)>,
        anime: bool,
        /// Nothing could be checked because the phone had no network.
        no_connection: bool,
        /// Titles the connection was lost for part-way (not checked, can be continued); 0 when all were reached.
        unreached: usize,
        /// How many titles this run was to check.
        total: usize,
        /// The person stopped the run: `checked` of `total` had answered.
        stopped: bool,
        checked: usize,
    },
    /// The secure address lookup setting (mode 0 off, 1 when the normal one fails, 2 always; provider 0 to 2).
    SetSecureDns { mode: u8, provider: u8 },
    /// The check was stopped: titles still waiting to be fetched are dropped.
    StopLibraryFetch,
    SetKeepScreenOn(bool),
    InstallNpuRuntime,
    /// Keep the translation service's key in the app's private files.
    SetTranslateKey {
        key: Secret,
    },
    /// Send one small request to the translation service and report `TranslateChecked`.
    CheckTranslateProvider,
    /// Download the translation pack for these source languages ("ja,ko,zh").
    DownloadTranslatePack {
        langs: String,
    },
    DeleteTranslatePack,
    /// Desktop on Linux and Windows: download NVIDIA's video libraries. Only the Add-ons page sends it.
    GetRtxFiles,
    /// Stop an add-on's download and remove what it saved.
    CancelAddon(Addon),
    /// Remove an add-on's files (the translation pack has its own command).
    DeleteAddon(Addon),
    /// The picture settings changed while a video plays: apply them to it.
    PlayerLookChanged,
    PromptPrivateSetup {
        error: String,
    },
    PromptPrivateUnlock {
        has_bio: bool,
        error: String,
    },
    PromptPrivateChangePwd {
        error: String,
    },
    /// The box that asks a password site for a name and then a password (Kitsu: "Email",
    /// MangaUpdates: "Username"). `error` is empty, or the red line of a wrong try.
    PromptTrackerSignIn {
        tracker: i32,
        name: String,
        user_hint: String,
        error: String,
    },
    EnrollPrivateBiometric {
        master_key: Vec<u8>,
    },
    UnlockPrivateBiometric,
    ClearPrivateBiometric,
    SetSecureScreen(bool),
    CopyToClipboard {
        label: String,
        text: String,
    },
    ShowSelectableText {
        title: String,
        body: String,
    },
    /// Check GitHub Releases (`holo-collab/holo-manga`) for a newer app version.
    CheckAppUpdate {
        include_prerelease: bool,
        quiet: bool,
    },
    /// Download and install (or stage) the chosen release asset.
    DownloadAppUpdate {
        version: String,
        url: String,
        asset_name: String,
        size: u64,
        sha256: String,
        checksums_url: String,
    },
    /// Cancel an active app update download.
    CancelAppUpdate,
    /// Relaunch the app to switch to an already staged update.
    RestartForAppUpdate,
    /// Optional non-blocking DIY cloud sync job.
    Sync(holo_sync_client::Job),
    /// Desktop only: manage the embedded `holo-server` daemon (`holo-desktop --server-only`).
    DesktopServer(DesktopServerCmd),
    /// Mobile: launch camera QR scanner (`on_qr_scanned` / `open_lan_code_prompt`). Desktop: opens code prompt.
    ScanQrCode,
    /// Secure BLE Nearby Transfer: advertise GATT service and accept one incoming sender.
    BleStartReceive { device_name: String },
    /// Secure BLE Nearby Transfer: scan for nearby Holo Manga BLE receivers.
    BleStartScan,
    /// Secure BLE Nearby Transfer: connect to a discovered peer (`BlePeer.id`), negotiate MTU, enable TX notify.
    BleConnectPeer { peer_id: String },
    /// Secure BLE Nearby Transfer: send framed GATT packets (Central->RX write or Peripheral->TX notify).
    BleSendPackets { packets: Vec<Vec<u8>> },
    /// Secure BLE Nearby Transfer: stop scanning, advertising, and disconnect any active BLE session.
    BleStop,
    ExitApp,
}

/// Commands emitted to the desktop host to manage the embedded `holo-server` daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopServerCmd {
    Probe,
    Start {
        sync_passphrase: Option<String>,
    },
    Stop,
    SetAutostart(bool),
    Configure {
        cache_backend: String,
        cache_cap_mb: u64,
        hls_cache_enabled: bool,
        sync_passphrase: Option<String>,
    },
}

/// Live status of the desktop-hosted `holo-server` daemon (refreshed on events, never polled).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DesktopServerStatus {
    pub running: bool,
    pub starting: bool,
    pub autostart: bool,
    pub dashboard_url: String,
    pub lan_url: String,
    pub setup_uri: String,
    pub cache_backend: String,
    pub cache_cap_mb: u64,
    pub hls_cache_enabled: bool,
    pub error: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreDestDialog {
    pub path: String,
    pub manga_count: usize,
    pub anime_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingPrivateAction {
    /// Open More > Private library (its settings page).
    OpenPrivateLibrary,
    /// Choose the Private chip in the Library once it is unlocked.
    ChoosePrivateChip,
    ToggleMangaPrivate(i64),
    /// Move selected library titles to or from the private library once unlocked.
    MoveTitlesPrivate { ids: Vec<i64>, to_private: bool },
    RestoreBackup(String),
    CreateBackup(String),
    PickPrivateBackupCreate,
    PickPrivateBackupRestore,
    ClearPrivateLibrary,
}

/// A tall unfolded phone (580 to 900 dp wide) in Modern: true gives the restyled glass side rail
/// beside the tab pages (B), false the phone's layout with the floating bar (A). One constant.
pub const UNFOLDED_RAIL: bool = true;
/// One step of an activity indicator, in seconds of its own clock.
pub(crate) const INDICATOR_STEP_S: f32 = 1.0 / glass_parts::INDICATOR_STEPS_S;
/// A screen lower than this many dp always keeps the side rail. A phone on its side is about 400
/// dp tall and the floating bar plus the header would take a third of it; the tall Fold shape
/// is over 690, so 500 sits well between the two.
pub const RAIL_ALWAYS_BELOW_DP: f32 = 500.0;
/// The glass rail's strip: a 68 dp panel with 12 dp round it.
/// The strip of screen the rail takes: the bar and 10 dp of the page's colour each side.
pub const RAIL_GLASS_W_DP: f32 = 68.0;
/// Apple's upright tab bar: 48 wide, 50 for each tab, 5 of padding at both ends.
pub const RAIL_BAR_W_DP: f32 = 48.0;
pub const RAIL_TAB_H_DP: f32 = 50.0;
pub const RAIL_BAR_PAD_DP: f32 = 5.0;
/// The chosen tab's own capsule: 45 wide, its tab's height and 8 more.
pub const RAIL_MARK_W_DP: f32 = 45.0;
pub const RAIL_MARK_EXTRA_H_DP: f32 = 8.0;
pub const PROMPT_ADD_REPO: i32 = 1;
pub const PROMPT_ADD_CATEGORY: i32 = 2;
pub const PROMPT_TRANSLATE_ADDRESS: i32 = 3;
pub const PROMPT_TRANSLATE_KEY: i32 = 4;
pub const PROMPT_TRANSLATE_MODEL: i32 = 5;
pub const PROMPT_FILTER_TEXT: i32 = 6;
pub const PROMPT_SETUP_MANGA_LIST: i32 = 7;
pub const PROMPT_SETUP_ANIME_LIST: i32 = 8;
pub const PROMPT_SETUP_LANG_SEARCH: i32 = 9;
pub const PROMPT_TORRENTIO_LINK: i32 = 10;
pub const PROMPT_ADDON_SOURCE: i32 = 11;
/// The address a computer pastes to finish a sign-in (a secret: it holds the sign-in code).
pub const PROMPT_TRACK_PASTE: i32 = 12;
pub const PROMPT_TRACK_PROGRESS: i32 = 13;
pub const PROMPT_TRACK_SCORE: i32 = 14;
pub const PROMPT_TRACK_DATE: i32 = 15;
pub const PROMPT_TRACK_SEARCH: i32 = 16;
/// The name-then-password box of a password sign-in (answered by `on_tracker_sign_in_answer`).
pub const PROMPT_TRACK_SIGN_IN: i32 = 17;
/// The new name of a category (which one: `renaming_category`).
pub const PROMPT_RENAME_CATEGORY: i32 = 18;
/// The value of one of an extension's own text settings (which: `ext_settings.typing`).
pub const PROMPT_EXT_SETTING: i32 = 19;
/// The new address of an extension repo being edited (which one: `editing_repo`).
pub const PROMPT_EDIT_REPO: i32 = 20;
/// Optional DIY sync server address.
pub const PROMPT_SYNC_URL: i32 = 21;
/// Optional DIY sync encryption passphrase (never sent to server).
pub const PROMPT_SYNC_PASSPHRASE: i32 = 22;
/// Optional DIY sync server access key (`SYNC_ACCESS_KEY`).
pub const PROMPT_SYNC_ACCESS_KEY: i32 = 23;
/// Manual pairing code (`IP:PORT-PIN`) or QR URI fallback for LAN library transfer.
pub const PROMPT_LAN_CODE: i32 = 24;
/// Standalone local LAN cache key (used only when DIY Sync passphrase is not set).
pub const PROMPT_LAN_CACHE_KEY: i32 = 25;
/// Optional explicit LAN / Tailscale peer IP:port (strictly private/local IPs; never Cloudflare).
pub const PROMPT_LAN_CACHE_PEER: i32 = 26;
/// Optional local Wi-Fi fast-path URL for Holo Sync / Holo Server.
pub const PROMPT_SYNC_LAN_URL: i32 = 27;
/// Pasted `holosync://setup?...` link on Desktop (or manual fallback).
pub const PROMPT_SYNC_SETUP_LINK: i32 = 28;
pub const PROMPT_SETUP_NOVEL_LIST: i32 = 29;

/// A list gliding faster than this (dp a second) is only stopped by a tap.
pub(crate) const STOP_NOT_TAP: f32 = 150.0;
/// The chapter list never starts higher than this on a phone-width manga page (dp).
pub const DETAIL_CH_HDR_MIN: f32 = 290.0;

/// A key or password: shown as `***` when printed, so it never reaches a log.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}
