//! Complete 1:1 Mihon UI & Reader state machine for Holo Manga (`manga-reader-rs`).
//! Pure Rust and fully host-testable; emits `AppCmd` actions executed by the Android host.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use manga_draw::Rect;

use crate::holo_translate;

use crate::addons::{Addon, AddonsState, Feature, is_torrentio_source, torrentio_sources};
use crate::db::MangaDb;
use crate::model::{
    AppSettings, Look, ThemeMode, Category, ChapterItem, ExtensionRepo, HistoryEntry, LOCAL_SOURCE_ID,
    LibraryDisplay, LibraryFilter, LibrarySort, MangaItem, MediaKind, MigrateSourceSummary, PageInfo,
    ReaderMode, RepoExtension, SourceInfo, UpdateEntry,
};
use crate::security::{self, VaultKey};

const PAGE_REQUEST_TIMEOUT_MS: u64 = 150_000;
const PAGE_PICTURE_RELOAD_INTERVAL_MS: u64 = 1_000;
const PAGE_MAX_ATTEMPTS: u8 = 3;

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
    /// Optional zero-knowledge DIY sync setup and controls; opened from Data and storage.
    DiySync,
    /// Ephemeral local Wi-Fi QR/code transfer; opened from Data and storage.
    LanTransfer,
    About,
}

impl SettingsSection {
    /// A page that is its own screen on every layout (never a section of the one wide Settings
    /// page): the AI service form, the Torrentio add-on's page, DIY cloud sync, and Wi-Fi transfer.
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
            SettingsSection::DiySync => "DIY cloud sync",
            SettingsSection::LanTransfer => "Wi-Fi transfer",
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
    /// Frames drawn in between the video's own (smooth motion).
    SmoothMotion,
    /// In-app self-update download/install (e.g. iOS opens the release page instead).
    AppSelfInstall,
    /// Modern rounded/frosted glass look: locked to Classic flat UI in Lite builds.
    ModernLook,
    /// Video upscaler row and shader options (hidden in Lite builds).
    VideoUpscaling,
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
    },
    /// Save the current reader page image to Photos/Pictures or a user-chosen file.
    SavePageImage {
        source_id: i64,
        page_index: i32,
        page_url: String,
        image_url: String,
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
    /// Mobile: launch camera QR scanner (`on_qr_scanned` / `open_lan_code_prompt`). Desktop: opens code prompt.
    ScanQrCode,
    ExitApp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingPrivateAction {
    /// Open More > Private library (its settings page).
    OpenPrivateLibrary,
    /// Choose the Private chip in the Library once it is unlocked.
    ChoosePrivateChip,
    ToggleMangaPrivate(i64),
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
const INDICATOR_STEP_S: f32 = 1.0 / glass_parts::INDICATOR_STEPS_S;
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

/// A list gliding faster than this (dp a second) is only stopped by a tap.
const STOP_NOT_TAP: f32 = 150.0;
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

#[path = "ui_update_errors.rs"]
mod ui_update_errors;
#[path = "ui_check_writes.rs"]
mod ui_check_writes;
pub use ui_check_writes::{library_list, read_library, save_check_answer, CheckAnswer, CheckSaved, LibraryRead, LibraryReadAsk};
#[path = "ui_bulk_migrate.rs"]
mod ui_bulk_migrate;
pub use ui_bulk_migrate::{
    title_match, BulkItem, BulkMigrate, BulkState, MigrateTargetRow, MigrateTargetsNext,
    MigrateTargetsState, BULK_MIGRATE_CONCURRENCY, BULK_ROW_H, BULK_SEARCH_CONCURRENCY,
    MIGRATE_TARGET_QUICK_H, MIGRATE_TARGET_ROW_H, MIGRATE_TARGET_SEC_H,
};
/// The "Select all" line on a source's migrate list.
pub const MIGRATE_ALL_ROW_H: f32 = 48.0;
#[path = "ui_languages.rs"]
mod ui_languages;
pub use ui_languages::{language_name, LangRow, LANG_CHIP_EM, LANG_CHIP_RIGHT, LANG_RESULTS_CHIP_EM, LANG_ROW_H};
#[path = "ui_filters.rs"]
mod ui_filters;
pub use ui_filters::{FilterRow, SourceFilter};
#[path = "ui_search_page.rs"]
mod ui_search_page;
pub use ui_search_page::{search_failure_words, SearchGroup, SearchRow, CARD_W as SEARCH_CARD_W, COVER_H as SEARCH_COVER_H};
pub use ui_update_errors::*;
pub use ui_more::TRANSLATIONS_TITLE;
#[path = "ui_backup.rs"]
mod ui_backup;
#[path = "ui_private.rs"]
mod ui_private;
#[path = "ui_prompt.rs"]
mod ui_prompt;
pub use ui_prompt::{InputClass, PhonePrompt};
#[cfg(test)]
#[path = "prompt_phone_tests.rs"]
mod prompt_phone_tests;
#[cfg(test)]
#[path = "private_chip_tests.rs"]
mod private_chip_tests;
pub use ui_private::PrivateRow;
#[path = "ui_empty.rs"]
mod ui_empty;
pub use ui_empty::{empty_text_lines, EmptyIcon, EmptyPage};
pub const SCROLL_BOTTOM_GAP_DP: f32 = glass_parts::SIDE_DP;

#[path = "ui_setup.rs"]
mod ui_setup;
pub use ui_setup::{OFFICIAL_LIST, OFFICIAL_ADULT_LIST, OFFICIAL_LIST_LABEL, disk_free_bytes, free_text, tree_uri_to_path, DoneMark, ListCounts, ListStatus, SetupDoneRow, SetupHit, SetupLang, SetupLayout, SetupPage, SetupRestored, SETUP_EVERY, SETUP_STEPS};
#[path = "ui_scale.rs"]
mod ui_scale;
pub use ui_scale::{ui_scale_label, UI_SCALES, UI_SCALE_MAX, UI_SCALE_MIN};
#[path = "ui_extensions.rs"]
mod ui_extensions;
pub use ui_extensions::{repo_meta_url, ExtMetaSnap, ExtRow, EXT_BANNER_H, EXT_CHIPS, EXT_MANAGE_H, EXT_ROW_H, EXT_GROUPS, EXT_MORE_GAP_DP, EXT_MORE_W_DP, EXT_ROW_MORE_GAP_DP, REPO_INCOMPATIBLE_MARKER};
#[path = "ui_hover.rs"]
mod ui_hover;
#[path = "ui_tip.rs"]
mod ui_tip;
pub use ui_tip::tip_box;
#[path = "ui_reader_hud.rs"]
mod ui_reader_hud;
pub use ui_hover::HoverSpot;
#[path = "ui_keys.rs"]
mod ui_keys;
#[path = "ui_tabs.rs"]
mod ui_tabs;
pub use ui_keys::{ReaderKey, Shortcut};
#[path = "ui_translate.rs"]
mod ui_translate;
pub use ui_translate::*;
#[path = "ui_model_picker.rs"]
mod ui_model_picker;
pub use ui_model_picker::{ModelRow, TL_MODEL_ROW_H};
#[path = "ui_translate_runs.rs"]
mod ui_translate_runs;
#[path = "ui_sync.rs"]
mod ui_sync;
pub use ui_sync::{LanQrPhase, LanQrUiState};
#[path = "ui_stats.rs"]
mod ui_stats;
pub use ui_stats::{
    PLAYER_MAX_TICK_MS, READER_IDLE_CUTOFF_MS, StatsLayout, StatsListLayout, StatsUiState,
    USAGE_LOCAL_FLUSH_MS, UsageTracker,
};
pub use ui_translate_runs::{clock_hms, run_status_line, TlLogButton, TL_RUN_ROW_H};

/// Widths in points of the chapter list's header buttons (see [AppState::detail_chip]).
pub const DETAIL_CHIP_W: [f32; 3] = [86.0, 70.0, 86.0];

/// The extension list's filter chips: 36 tall, with a little room under them.
pub const EXT_CHIP_ROW_H: f32 = 40.0;
/// A repository's card on the Extension repositories page.
pub const REPO_CARD_H: f32 = 124.0;
/// Modern's repositories page (dp): a list's row, its buttons, the field above them and the
/// label over the card.
/// A list's row: the text card's height and 4 more, so its buttons can stand 20 from the card's right and foot (the card's corner curve is 25).
pub const REPO_ROW_H: f32 = glass_parts::TEXT_CARD_H_DP + 4.0;
pub const REPO_BUTTON_INSET_DP: f32 = 20.0;
/// ... and their right end is on the card's one trailing edge, 16 dp in, like every other trailing control and the rules.
pub const REPO_BUTTON_RIGHT_DP: f32 = 16.0;
/// The words stand this far lower than in a plain text card, so the card's top padding matches its foot's.
pub const REPO_TEXT_DROP_DP: f32 = REPO_ROW_H - glass_parts::TEXT_CARD_H_DP;
pub const REPO_BUTTON_H: f32 = glass_parts::TEXT_CARD_BUTTON_DP;
pub const REPO_PASTE_H: f32 = glass_parts::TEXT_FIELD_H_DP;
/// The label over the card: its own box and the room under it (the shared label's).
pub const REPO_LABEL_H: f32 = glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP;

/// One running library update.
#[derive(Clone, Debug, Default)]
pub struct LibrarySync {
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    pub new_chapters: usize,
    /// Titles of manga that got new chapters, in the order they came in.
    pub updated_titles: Vec<(String, usize)>,
    /// `(source_id, manga_url)` still waiting for an answer.
    pub pending: HashSet<(i64, String)>,
    /// Title of the manga that answered last, for the notification.
    pub last_title: String,
    /// Started on the Anime side.
    pub anime: bool,
    /// Titles that failed, and why.
    pub errors: Vec<UpdateError>,
    /// Titles that were checked without a problem.
    pub ok: usize,
    /// Titles not tried for lack of any network (never listed as that title's error).
    pub no_conn: usize,
    /// Errors of other titles kept when only one cause is checked again.
    pub kept_errors: Vec<UpdateError>,
    /// Titles the connection was lost for; listed as errors only when the run got part-way.
    pub lost: Vec<UpdateError>,
    /// A check of some earlier titles again (not the whole library).
    pub retry: bool,
}

/// A line in the Updates list: a day heading or an update (index into `updates`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatesRow {
    Header(String),
    Item(usize),
    /// The glass page's note line: when the library was last checked.
    Note,
    /// The glass page's line that says some titles failed to update.
    Errors,
}

/// Whether a manga reads as a long vertical strip, by its tags and its site's
/// name. The same rules and site lists as TachiyomiSY's auto webtoon mode
/// (`exh/util/MangaType.kt`): a "Manga" tag wins, then webtoon tags or sites,
/// then comics and manhua (read as pages), then manhwa tags or sites.
pub fn webtoon_by_tags_or_source(genre: &str, source_name: &str) -> bool {
    const WEBTOON_SITES: [&str; 6] = ["mangatoon", "manmanga", "toomics", "webcomics", "webtoons", "webtoon"];
    const COMIC_SITES: [&str; 23] = [
        "8muses", "allporncomic", "ciayo comics", "comicextra", "comicpunch", "cyanide", "dilbert",
        "eggporncomics", "existential comics", "hiveworks comics", "milftoon", "myhentaicomics",
        "myhentaigallery", "gunnerkrigg", "oglaf", "patch friday", "porncomix", "questionable content",
        "readcomiconline", "read comics online", "swords comic", "teabeer comics", "xkcd",
    ];
    const MANHUA_SITES: [&str; 9] = [
        "1st kiss manhua", "hero manhua", "manhuabox", "manhuaus", "manhuas world", "manhuas.net",
        "readmanhua", "wuxiaworld", "manhua",
    ];
    const MANHWA_SITES: [&str; 16] = [
        "hiperdex", "hmanhwa", "instamanhwa", "manhwa18", "manhwa68", "manhwa365", "manhwahentaime",
        "manhwamanga", "manhwatop", "manhwa club", "manytoon", "manwha", "readmanhwa", "skymanga",
        "toonily", "webtoonxyz",
    ];
    let tags: Vec<String> = genre.split(',').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).collect();
    let tag = |words: &[&str]| tags.iter().any(|t| words.iter().any(|w| t.contains(w)));
    let src = source_name.to_lowercase();
    let site = |names: &[&str]| names.iter().any(|n| src.contains(n));
    if tag(&["manga", "манга"]) {
        false
    } else if tag(&["long strip", "webtoon"]) || site(&WEBTOON_SITES) {
        true
    } else if tag(&["comic", "комикс"]) || site(&COMIC_SITES) {
        false
    } else if tag(&["manhua", "маньхуа"]) || site(&MANHUA_SITES) {
        false
    } else {
        tag(&["manhwa", "манхва"]) || site(&MANHWA_SITES)
    }
}

/// Whether the loaded page sizes look like a long strip: at least two pages
/// over 2.2 times taller than wide, and most of them. Manga pages are about 1.45.
fn pages_look_like_webtoon(sizes: &HashMap<usize, (u32, u32)>) -> bool {
    let tall = sizes.values().filter(|&&(w, h)| h as f32 >= 2.2 * w.max(1) as f32).count();
    tall >= 2 && tall * 2 > sizes.len()
}

/// Installed source ids and how many library manga each source has.
struct NeedIndex {
    installed: HashSet<i64>,
    per_source: HashMap<i64, usize>,
}

impl NeedIndex {
    /// Library manga that need this (not installed) extension.
    fn count(&self, ext: &RepoExtension) -> usize {
        if ext.installed_code > 0 {
            return 0;
        }
        let mut seen = HashSet::new();
        ext.source_ids
            .iter()
            .filter(|id| !self.installed.contains(id) && seen.insert(**id))
            .map(|id| self.per_source.get(id).copied().unwrap_or(0))
            .sum()
    }
}

/// Two taps closer together than this are a double tap.
const DOUBLE_TAP_MS: u64 = 300;

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Heading for the day `ts_ms` falls on, seen from `now_ms`, both shifted by
/// the phone's UTC offset: Today, Yesterday, "3 days ago" within a week, else a date.
pub fn day_label(ts_ms: i64, now_ms: i64, tz_offset_ms: i64) -> String {
    day_words(ts_ms, now_ms, tz_offset_ms, |s| s)
}

impl AppState {
    fn day_heading(&self, ms: i64, now: i64) -> String {
        day_words(ms, now, self.tz_offset_ms, |s| self.tr(s))
    }
}

fn day_words(ts_ms: i64, now_ms: i64, offset: i64, tr: impl Fn(&'static str) -> &'static str) -> String {
    let day = 86_400_000i64;
    let d = (ts_ms + offset).div_euclid(day);
    let today = (now_ms + offset).div_euclid(day);
    match today - d {
        i64::MIN..=0 => tr("Today").into(),
        1 => tr("Yesterday").into(),
        n @ 2..=6 => tr("{n} days ago").replace("{n}", &n.to_string()),
        _ => {
            let (y, m, dd) = civil_from_days(d);
            tr("{month} {day}, {year}").replace("{year}", &y.to_string())
                .replace("{day}", &dd.to_string()).replace("{month}", tr(MONTHS[(m - 1) as usize]))
        }
    }
}

/// Days since 1970-01-01 to (year, month 1-12, day 1-31), proleptic Gregorian.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

pub(crate) fn format_page_key(source_id: i64, ch_url: &str, page_idx: usize, tl: bool) -> String {
    format!("pg:{source_id}:{ch_url}:{page_idx}{}", if tl { ":tl" } else { "" })
}

/// Preloaded next chapter in `ReaderMode::Webtoon`, drawn directly under the current
/// chapter's transition banner so scrolling continues seamlessly across chapters.
#[derive(Clone, Debug, Default)]
pub struct NextStripChapter {
    pub chapter_idx: usize,
    pub chapter_url: String,
    pub loading: bool,
    page_list_since: Option<u64>,
    pub error: Option<String>,
    pub raw_error: Option<String>,
    pub pages: Vec<PageInfo>,
    pub visible_page: usize,
    pub page_sizes: HashMap<usize, (u32, u32)>,
    pub requested_pages: HashSet<String>,
    pub page_pending: HashMap<usize, u64>,
    pub page_retry_at: HashMap<usize, u64>,
    pub page_attempts: HashMap<usize, u8>,
    pub page_reload_after: HashMap<usize, u64>,
    pub page_progress: HashMap<usize, u8>,
    pub page_errors: HashMap<usize, String>,
}

impl NextStripChapter {
    pub fn page_key(&self, source_id: i64, page_idx: usize) -> String {
        let tl = self.pages.get(page_idx).is_some_and(|p| p.url.contains("/.tl/"));
        format_page_key(source_id, &self.chapter_url, page_idx, tl)
    }
}

#[derive(Clone, Debug)]
pub struct ReaderState {
    pub manga: MangaItem,
    pub chapters: Vec<ChapterItem>,
    pub chapter_idx: usize,
    pub pages: Vec<PageInfo>,
    pub current_page: usize,
    pub open_at_end: bool,
    pub mode: ReaderMode,
    pub hud_visible: bool,
    /// On a computer, when the bars shown by the mouse hide again (ms); None while they stay.
    pub hud_until: Option<u64>,
    /// On a computer, the mouse is resting on a bar.
    pub hud_over: bool,
    /// The one-time guide over the first chapter ever opened.
    pub hint: bool,
    pub loading_pages: bool,
    page_list_since: Option<u64>,
    pub error: Option<String>,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    /// Live horizontal drag / settle offset in px for 120Hz ViewPager-style page swiping.
    pub page_drag_x: f32,
    pub strip_scroll: f32,
    pub strip_max_scroll: f32,
    pub strip_vel: f32,
    pub page_sizes: HashMap<usize, (u32, u32)>,
    pub requested_pages: HashSet<String>,
    page_pending: HashMap<usize, u64>,
    page_retry_at: HashMap<usize, u64>,
    page_attempts: HashMap<usize, u8>,
    page_reload_after: HashMap<usize, u64>,
    /// Download progress in percent for pages still on their way.
    pub page_progress: HashMap<usize, u8>,
    /// Pages whose download failed, with the reason; shown with a Retry button.
    pub page_errors: HashMap<usize, String>,
    /// Still watching page shapes to spot a webtoon (no mode chosen, not detected yet).
    pub auto_webtoon: bool,
    /// Webtoon mode: keep this page at the top of the screen until you scroll
    /// yourself (resuming, or switching mode mid-chapter).
    pub strip_anchor: Option<usize>,
    /// Paged past the last page: the card between chapters is showing.
    pub end_card: bool,
    /// Webtoon mode: preloaded next chapter stitched directly below the transition footer.
    pub next_chapter: Option<NextStripChapter>,
    /// Webtoon mode: content Y where the current chapter's pages end (before the footer).
    pub strip_chapter_end_y: f32,
    /// Webtoon mode: content Y where the next chapter's pages begin (None if not stitched).
    pub next_strip_start_y: Option<f32>,
    /// Webtoon mode: top pull distance at `strip_scroll == 0` to open the previous chapter.
    pub strip_pull_top: f32,
    /// Chapters finished during continuous Webtoon scroll awaiting DB/tracker persistence.
    pub pending_finished_chapters: Vec<usize>,
    /// Current chapter progress needs DB/history persistence after seamless promotion.
    pub pending_progress_save: bool,
}

impl ReaderState {
    pub fn chapter(&self) -> Option<&ChapterItem> {
        self.chapters.get(self.chapter_idx)
    }

    pub fn page_key(&self, page_idx: usize) -> String {
        let ch_url = self.chapter().map(|c| c.url.as_str()).unwrap_or("");
        // A translated page must not reuse the original's remembered picture.
        let tl = self.pages.get(page_idx).is_some_and(|p| p.url.contains("/.tl/"));
        format_page_key(self.manga.source_id, ch_url, page_idx, tl)
    }

    pub fn wants_page_key(&self, key: &str) -> bool {
        self.requested_pages.contains(key)
            || self.next_chapter.as_ref().is_some_and(|n| n.requested_pages.contains(key))
    }

    pub fn record_page_size(&mut self, key: &str, idx: usize, w: u32, h: u32) {
        if self.pages.get(idx).is_some() && self.page_key(idx) == key {
            self.page_sizes.insert(idx, (w, h));
        } else if let Some(next) = self.next_chapter.as_mut() {
            let sid = self.manga.source_id;
            if next.pages.get(idx).is_some() && next.page_key(sid, idx) == key {
                next.page_sizes.insert(idx, (w, h));
            }
        }
    }

    pub fn should_promote_webtoon_next(&self) -> bool {
        let Some(start_y) = self.next_strip_start_y else { return false };
        let ready = self.next_chapter.as_ref().is_some_and(|n| !n.loading && n.error.is_none() && !n.pages.is_empty());
        self.mode == ReaderMode::Webtoon && ready && self.strip_scroll + 0.5 >= start_y
    }
}

#[derive(Clone, Debug)]
pub struct MigrationPreview {
    pub chapters: Vec<ChapterItem>,
    pub matched: usize,
    pub uncertain: usize,
    pub missing: usize,
}

#[derive(Clone, Debug, Default)]
pub struct MigrateConfirmState {
    pub old_manga: MangaItem,
    pub new_manga: MangaItem,
    pub new_source_name: String,
    pub migrate_chapters: bool,
    pub migrate_categories: bool,
    pub delete_old: bool,
    pub preview: Option<MigrationPreview>,
    /// The search result that was tapped (the glass question grows out of it).
    pub from: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct TouchTracker {
    pub active: bool,
    pub start_x: f32,
    pub start_y: f32,
    pub last_x: f32,
    pub last_y: f32,
    pub moved: bool,
    pub last_ms: u64,
    pub vel_x: f32,
    pub vel_y: f32,
    pub prev_fling_vel: f32,
    /// The finger's last 16 points (y, ms): a glide needs the finger to have really travelled
    /// over its last `LIFT_WINDOW_MS` (see `LIFT_TRAVEL_DP`).
    pub recent: [(f32, u64); 16],
    pub recent_n: usize,
    pub last_tap_ms: u64,
    pub last_tap_x: f32,
    pub last_tap_y: f32,
    /// When the finger went down, and whether it has been held long enough to pick a row.
    pub down_ms: u64,
    pub long_fired: bool,
}

/// See [AppState::grid_metrics]: margins, gaps, card size, and the room under each cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridMetrics {
    pub pad: f32,
    pub pad_top: f32,
    pub gap_x: f32,
    pub gap_y: f32,
    pub card_w: f32,
    pub cover_h: f32,
    pub below: f32,
}

pub struct AppState {
    pub width: f32,
    /// The desktop window's whole width; `width` is what the page gets beside the sidebar.
    /// 0 on the phone, where the two are the same.
    pub window_width: f32,
    /// A press that started on the sidebar beside a page.
    side_press: bool,
    pub height: f32,
    pub density: f32,
    pub top_ins: f32,
    pub left_ins: f32,
    pub right_ins: f32,
    /// The top inset the host set, kept apart from what `fit_frame` wrote over it, and the
    /// value `fit_frame` last wrote, so a changed `top_ins` is known to come from the host.
    host_top_ins: f32,
    host_bot_ins: f32,
    fit_bot_ins: f32,
    fit_big_height: f32,
    fit_big_active: bool,
    fit_top_ins: f32,
    pub bot_ins: f32,

    pub screen: Screen,
    /// Big-screen mode's state; nothing in it runs while the mode is off.
    pub big: big::BigState,
    /// Screens to go back to, each with where it was scrolled to.
    pub back_stack: Vec<(Screen, f32)>,
    pub settings: AppSettings,
    /// The system is in dark mode (the shell sets this).
    pub system_dark: bool,
    /// The system's language code, such as "en".
    pub system_lang: String,
    /// The setup guide's pasted lists: which box, what was pasted, how loading went.
    pub setup_lists: Vec<(MediaKind, String, ListStatus)>,
    /// Lists saved before the app was opened again in the middle of the guide, asked once more
    /// so the last page can count them (an address and how loading went).
    pub setup_resumed: Vec<(String, ListStatus)>,
    /// Lines the guide's title, paragraph and notes take at their real width (set by drawing).
    pub setup_lines: [u8; 4],
    /// Bytes free where the guide's last page says storage is; asked once as that page opens.
    pub setup_free_bytes: Option<u64>,
    /// What a backup restored from Welcome brought back; shown on the guide's result page.
    pub setup_restored: Option<SetupRestored>,
    /// Lists the guide itself added in this run (addresses as the list keeps them).
    pub setup_added: Vec<String>,
    /// What the guide's language search looks for.
    pub setup_lang_query: String,
    /// Something outside a touch changed what is drawn; the shell clears this after redrawing.
    pub needs_redraw: bool,
    /// What the phone's bars were last told: true when the drawn look is dark.
    pub bars_dark: Option<bool>,
    /// The typing box's ink last handed to the window.
    pub search_ink_sent: Option<(u32, u32)>,
    /// Phone: the app's own question box (a password, a name, an address) while one is open.
    pub phone_prompt: Option<PhonePrompt>,
    /// How tall the phone's keyboard is now, in pixels (0 when it is down).
    pub keyboard_h: f32,
    /// A password answered in the box, waiting for the app to hand it to the private library:
    /// (what, first, second).
    pub private_submit: Option<(i32, String, String)>,
    prompt_gen: u32,
    prompt_sent: Option<ui_prompt::PromptSent>,

    // Inline top-bar live search (Mihon UX — no modal popups!)
    pub search_active: bool,
    /// The Search page's "Pinned" chip is on: only the pinned sites are asked.
    pub search_pinned_only: bool,
    pub search_text: String,

    // Library + Categories + Filter/Sort/Display Sheet
    pub library: Vec<MangaItem>,
    pub categories: Vec<Category>,
    /// `None` = All, `Some(0)` = Default (uncategorized), `Some(id)` = specific category
    pub active_category: Option<i64>,
    pub library_query: String,
    pub library_filter: LibraryFilter,
    pub lib_sheet_open: bool,
    pub lib_sheet_tab: LibSheetTab,

    // Updates, History, Sources, Extensions
    pub updates: Vec<UpdateEntry>,
    pub history: Vec<HistoryEntry>,
    pub sources: Vec<SourceInfo>,
    pub backup_source_names: HashMap<i64, String>,
    pub repos: Vec<ExtensionRepo>,
    pub repo_extensions: Vec<RepoExtension>,
    pub(crate) repo_refresh: HashMap<String, (i64, bool)>,
    pub(crate) repo_fetched_at: HashMap<String, i64>,
    /// Lists whose last fetch failed (their address as the guide normalises it), with the reason: the
    /// repositories page says so instead of showing "Loading" for ever. A refresh or an answer clears it.
    pub repo_failed: HashMap<String, String>,
    /// Lists marked incompatible on this platform (e.g. desktop/iOS Wasm/JS repos on Android).
    pub repo_incompatible: HashSet<String>,
    /// An extension's Open was pressed before the list of installed sites had it (right after an
    /// install): its package, the page it was pressed on and when. The list opens it when it comes, within a few seconds.
    pub open_when_listed: Option<(String, Screen, u64)>,
    pub ext_query: String,
    pub ext_lang_filter: String,
    pub browse_subtab: BrowseSubTab,
    /// The language page changed the list (searches underneath run again).
    pub langs_changed: bool,
    /// Typed on the language page to find one.
    pub lang_query: String,
    pub source_query: String,

    // Active Source Browse state
    pub active_source: Option<SourceInfo>,
    pub browse_feed: BrowseFeed,
    browse_row_focus: Option<usize>,
    pub browse_query: String,
    pub browse_page: i32,
    pub browse_has_next: bool,
    /// Where the newest page of results starts in `browse_items`. Once it is
    /// on screen the page after it is fetched, so one page is always ready.
    pub browse_last_page_start: usize,
    /// The active source's filters as the person has set them.
    pub browse_filters: Vec<SourceFilter>,
    /// The same list as the source first gave it (for "Reset").
    pub browse_filters_default: Vec<SourceFilter>,
    /// Which source `browse_filters` belongs to.
    pub browse_filters_source: i64,
    /// "Filter" was pressed: searches use the filters.
    pub browse_filters_applied: bool,
    pub filters_loading: bool,
    /// Choice lists and groups opened on the filter page.
    pub filters_open: HashSet<usize>,
    /// The text filter a typed value is for.
    pub filter_prompt: Option<(usize, Option<usize>)>,
    pub browse_loading: bool,
    /// First-page requests still in flight that were asked again (a web view was closed while the
    /// page was loading): the next failure of the first page is theirs and is not shown.
    pub browse_stale: u8,
    pub browse_items: Vec<MangaItem>,
    pub browse_error: Option<String>,

    // Search all sources: one group per source, answers to `global_query` only.
    pub global_query: String,
    pub global_results: Vec<SearchGroup>,
    /// How far each source's row of covers has been swiped.
    pub search_row_offsets: HashMap<i64, f32>,
    /// The row a finger went down on, and its offset then.
    pub search_row_drag: Option<(i64, f32)>,
    /// Whether that finger is swiping sideways (decided on the first move).
    pub search_row_sideways: Option<bool>,

    // Migration state (1:1 Mihon Browse -> Migrate)
    pub migrate_source_id: i64,
    pub migrate_source_name: String,
    pub migrate_manga: Option<MangaItem>,
    pub migrate_query: String,
    pub migrate_results: Vec<SearchGroup>,
    pub migrate_confirm: Option<MigrateConfirmState>,
    /// Manga ticked on a source's migrate list.
    pub migrate_selected: HashSet<i64>,
    /// Sources ticked on the Migrate tab, to move all their manga.
    pub migrate_sources_selected: HashSet<i64>,
    pub bulk: Option<BulkMigrate>,
    pub migrate_targets: Option<MigrateTargetsState>,

    // Active Manga Detail state
    pub detail_manga: Option<MangaItem>,
    pub detail_chapters: Vec<ChapterItem>,
    pub detail_chapters_asc: bool,
    pub detail_unread_only: bool,
    pub detail_desc_expanded: bool,
    pub detail_desc_bottom_y: f32,
    pub detail_ch_hdr_y: f32,
    pub detail_genre_chips: Vec<(Rect, String)>,
    pub detail_loading: bool,
    pub detail_error: Option<String>,

    // Active Reader state
    pub reader: Option<ReaderState>,
    pub player: Option<crate::player::PlayerState>,
    /// Video links by (source, episode url), reused for an hour when an episode is opened again.
    pub video_links: HashMap<(i64, String), crate::player::SavedLinks>,

    // Cover fetch dedupe & chapter downloads
    /// Covers asked for and not answered yet.
    pub requested_covers: HashSet<String>,
    /// Covers that failed: `key -> (failures, retry not before clock_ms)`.
    pub cover_failures: HashMap<String, (u32, u64)>,
    /// Covers that arrived but had no place in the graphics store. Not asked for again until
    /// `cover_room_changed` (the page was touched, or the store grew).
    pub unplaced_covers: HashSet<String>,
    /// Wall clock in ms, set by the host before each batch of work.
    pub clock_ms: u64,
    /// Library manga the last update left out because of the skip settings.
    pub lib_sync_skipped: usize,
    /// An automatic check is running; `true` inside means the anime side is still to come.
    pub auto_update: Option<bool>,
    /// The repo whose Remove button was tapped once, and until when a second tap removes it.
    pub repo_remove_armed: Option<(i64, u64)>,
    /// When the library list was last rebuilt during an update.
    lib_reload_ms: u64,
    /// The host saves a check's answers and reads the library on a thread of its own
    /// (see `ui_check_writes`); off, both happen here as before.
    pub check_writes_elsewhere: bool,
    /// A library read asked of the host and not back yet, and whether another is wanted
    /// after it (`Some(updates too)`).
    lib_read_out: bool,
    lib_read_again: Option<bool>,
    /// Titles a stopped check had asked for and not heard back from: their answers still go to
    /// the host's thread.
    stopped_pending: HashSet<(i64, String)>,
    /// The last check was stopped by the person: (titles that had answered, titles it was to check).
    /// Kept until the next check starts.
    pub update_stopped: Option<(usize, usize)>,
    /// The phone's offset from UTC in ms, for grouping updates by local day.
    pub tz_offset_ms: i64,
    /// Tracking: which list sites are signed in. Empty for people who never sign in.
    pub tracking: TrackingState,
    /// The running library update, if any.
    pub lib_sync: Option<LibrarySync>,
    /// Titles the last finished library update could not check, and why.
    pub update_errors: Vec<UpdateError>,
    /// How many titles the last whole update was to check (for "Checked 199 of 389").
    pub update_run_total: usize,
    /// The update errors page: the opened cause, its technical details, and its full title list.
    pub ue_open: Option<String>,
    pub ue_details: bool,
    pub ue_all: bool,
    /// The finished run could not start for lack of a network: the host should retry later.
    pub auto_update_retry: bool,
    /// Set while drawing when the page wants to be drawn again at once (a layout just measured,
    /// a note that times out). Activity indicators set `indicator_drawn` instead.
    pub spinner_drawn: bool,
    /// The activity indicators' clock (seconds, wrapping), moved by the frame clock's steps.
    pub spin_t: f32,
    /// Set while drawing when an activity indicator is on screen. It changes a whole step at a
    /// time (eight a second at most), so on its own it is drawn once a step, not every refresh.
    pub indicator_drawn: bool,
    /// When a shown indicator next moves a step while nothing else moves (the host's clock, ms).
    pub spin_next_ms: Option<u64>,
    /// A lone tap in the reader's middle, waiting to see if a second tap makes
    /// it a double tap (zoom). `(x, y, time ms)`.
    pub pending_center_tap: Option<(f32, f32, u64)>,
    /// How far a pull-to-refresh on the manga page has been dragged, in px.
    pub pull_dist: f32,
    /// How far a finger has pulled down on the Library or Updates at its top, in px of
    /// finger travel. The page follows by `pull_offset`.
    pub lib_pull: f32,
    /// The finger went down with the page already at its top: only such a touch can pull.
    pub lib_pull_armed: bool,
    /// The spring-back after letting go: where it began (px of page offset) and how long it
    /// has run (seconds). None when the page is at rest, so nothing is drawn while idle.
    pub lib_spring: Option<(f32, f32)>,
    /// The tab bar is shrunk to the current tab (the phone Library, scrolled down), and the
    /// scroll it last changed at.
    pub bar_mini: bool,
    pub(crate) bar_scroll: f32,
    /// The titles picked on the Library, by id.
    pub lib_selection: Option<BTreeSet<i64>>,
    /// A cover's key, built here so a frame allocates nothing.
    pub key_buf: String,
    /// The question History's trash asks, while it is up.
    pub history_dialog: Option<ui_history::HistoryDialog>,
    /// The category whose new name the open question asks for.
    pub renaming_category: Option<i64>,
    /// The extension repository whose address the open question edits.
    pub editing_repo: Option<i64>,
    /// The widest the message pill's words and its button's word are, with the key they were
    /// measured for.
    pub message_text: std::cell::Cell<(u64, f32, f32)>,
    /// How many lines the message's words took in the pill (key, lines).
    pub message_lines: std::cell::Cell<(u64, u8)>,
    /// When this side's library was last checked (ms since 1970; 0 = not known).
    pub updates_checked_ms: i64,
    /// The Updates note's words, kept: the minute and the check time they were made for.
    pub updates_note_cache: (i64, i64, String),
    /// How many times the note's words were built (for tests: a frame inside the same minute
    /// builds nothing).
    pub updates_note_builds: u32,
    /// The Updates list as drawn (groups and layout), kept until the data or the width changes.
    pub updates_view_cache: Option<(u64, std::sync::Arc<ui_updates::UpdatesView>)>,
    /// How many times it was built (for tests).
    pub updates_view_builds: u32,
    /// The History list as drawn, kept the same way.
    pub history_view_cache: Option<(u64, std::sync::Arc<ui_history::HistoryView>)>,
    pub history_view_builds: u32,
    /// The hold menu (or the category list), while open.
    pub cover_menu: Option<ui_library::CoverMenu>,
    /// The widest the pill's words and its button's word are, with the key they were measured for.
    pub pill_text: std::cell::Cell<(u64, f32, f32)>,
    /// The shrunk bar's word, measured, with its key.
    pub mini_text: std::cell::Cell<(u64, f32)>,
    /// Wrapped cover names, by title, width and size.
    pub name_lines: HashMap<u64, ui_library::NameLines>,
    /// Measured widths of short words (badges, a note's button), by text and size.
    pub text_w: HashMap<u64, f32>,
    /// Text built for the notes and the pill, kept so nothing is allocated per frame.
    pub note_buf: String,
    /// A finger is dragging the reader's page bar.
    pub scrubbing: bool,
    /// The page the reader was on when a scrub began (where a cancelled scrub puts it back).
    scrub_from: Option<usize>,
    /// How wide the system's gesture strip is at the left and right edge, once the phone said.
    gesture_inset: Option<(f32, f32)>,
    /// The finger went down in the system's gesture strip: the page's sideways gestures are not its.
    edge_down: bool,
    /// The reader's page count as the bar says it (long words, then "3 / 22"), made again only
    /// when the page, the count or the spread changes.
    pub reader_texts: (String, String),
    pub(crate) reader_text_key: [usize; 7],
    /// The extensions list as last built, with the key of what it was built from.
    pub ext_view_cache: Option<(u64, std::sync::Arc<Vec<(RepoExtension, usize)>>)>,
    /// Cached summary + header layout for the Extensions body (avoids rescanning all titles on every frame).
    pub ext_meta_cache: Option<(u64, std::sync::Arc<ExtMetaSnap>)>,
    /// Cached Browse -> Sources row cells (avoids sorting/grouping all sources 20x per scroll frame).
    pub source_cells_cache: Option<(u64, std::sync::Arc<Vec<ui_sources::SrcCell>>)>,
    /// Active chapter downloads: `chapter_id -> (done_pages, total_pages)`
    pub downloading_chapters: HashMap<i64, (i32, i32)>,
    /// Downloaded chapters whose pages are being sharpened; they read online meanwhile.
    pub sharpening_chapters: HashSet<i64>,
    /// A running download whose button was tapped once: (chapter id, time); a second tap soon after cancels it.
    pub download_cancel_armed: Option<(i64, u64)>,
    /// Manga IDs that currently have at least one downloaded chapter on disk
    pub downloaded_manga_ids: HashSet<i64>,

    // Qualcomm QNN NPU / LiteRT runtime state
    pub npu_status_text: String,
    /// Languages the downloaded translation pack can read.
    pub translate_pack: Vec<holo_translate::lines::Script>,
    /// A key for the translation service is saved (the key itself stays with the app).
    pub translate_key_set: bool,
    /// A pack download or delete is running.
    pub translate_pack_busy: bool,
    /// Check connection is running.
    pub translate_checking: bool,
    /// When the pack row was last tapped, so a second tap within 4 s deletes it.
    pub translate_delete_armed: Option<u64>,
    /// Chapters translating now: `chapter_id -> (pages done, pages)`.
    pub translating: HashMap<i64, (usize, usize)>,
    /// Chapters whose translate button was pressed, waiting for their download or sharpening.
    pub translate_after: HashSet<i64>,
    /// What each pressed chapter (waiting or running) will be translated with.
    pub translate_jobs: HashMap<i64, TranslateJob>,
    /// A translate button tapped once: (chapter id, time); a second tap soon after cancels or re-runs.
    pub translate_armed: Option<(i64, u64)>,
    /// The Translations page's rows, newest first.
    pub translate_runs: Vec<crate::model::TranslateRun>,
    /// The run whose log is open.
    pub translate_log_run: Option<crate::model::TranslateRun>,
    /// Runs left open by a closed app were marked this session.
    pub translate_runs_checked: bool,
    /// The service's models: None while asking.
    pub translate_models: Option<Result<Vec<String>, String>>,
    /// What is typed in the model page's search.
    pub translate_model_query: String,
    /// Whether each chapter has a finished translation on disk, as last read;
    /// forgotten when a chapter is downloaded, translated or deleted.
    pub translated_marks: std::cell::RefCell<HashMap<i64, bool>>,
    /// DIY sync secret presence + transient worker flags.
    pub sync_passphrase_set: bool,
    pub sync_access_key_set: bool,
    pub sync_busy: bool,
    pub sync_checking: bool,
    pub sync_health_note: String,
    pub sync_startup_done: bool,
    pub sync_seed_tried: bool,
    /// Local Wi-Fi QR pairing overlay state (when receiving library from phone/another device).
    pub lan_qr: Option<LanQrUiState>,
    /// Include Private Vault entries in LAN QR transfer.
    pub lan_include_private: bool,
    /// Include DIY sync URL, passphrase and access key in LAN QR transfer.
    pub lan_include_sync: bool,
    /// Active outgoing LAN transfer in progress.
    pub lan_sending: bool,
    /// Source IDs imported over LAN waiting for repo index fetches so matching extensions auto-install.
    pub lan_pending_sources: Vec<i64>,
    /// The last visible Library list and the fingerprint of what it was made from.
    list_cache: std::cell::RefCell<Option<(u64, std::sync::Arc<Vec<MangaItem>>)>>,
    private_list_cache: std::cell::RefCell<Option<(u64, std::sync::Arc<Vec<MangaItem>>)>>,
    list_search_index: std::cell::RefCell<Option<(u64, crate::lib_search::LibrarySearchIndex)>>,
    private_search_index: std::cell::RefCell<Option<(u64, crate::lib_search::LibrarySearchIndex)>>,
    list_rebuilds: std::cell::Cell<usize>,
    /// Bumped whenever a Library list is reloaded, so the cached view is dropped.
    list_generation: u64,
    /// Bumped when the Updates rows change here (read marks, downloads, a reload): a read of the
    /// list asked for before is older than they are and is not put in place.
    updates_generation: u64,
    pub npu_ready: bool,
    pub npu_installing: bool,
    /// The Add-ons page's state: downloads going, sizes, the delete question.
    pub addons: AddonsState,
    /// App self-update check/download/install state.
    pub app_update: crate::app_update::AppUpdateState,
    /// Add-ons this platform can never run (the platform says so at start-up): not listed, and
    /// nothing that needs them shows.
    pub addons_unavailable: Vec<crate::addons::Addon>,
    /// Things this platform cannot do (it says so at start-up): the Settings rows for them are not listed.
    pub platform_lacks: Vec<Lacks>,
    /// This platform installs the published converted extension format.
    pub converted_extensions: bool,
    pub browser_check: Option<ui_browser_check::BrowserCheck>,
    /// The open page of an extension's own settings (iPhone, where extensions run in the app).
    pub ext_settings: Option<ExtSettings>,
    /// The platform hands each video picture over to draw (as the computer does) instead of
    /// showing the video behind the app's window (set at start-up).
    pub video_as_pictures: bool,
    /// What Data and storage shows for the local manga folder instead of its address, when the
    /// address means nothing to the person (empty: show the address).
    pub local_dir_label: String,
    /// The platform's keyboard lets the page show through it (iPhone's), so the bottom bar and
    /// the wash behind it are not drawn while it is up. Off: the bar is drawn as always.
    pub keyboard_shows_page: bool,
    /// The platform's top edge and bottom edge need the header's wash and the bar's strip drawn all
    /// the way to the screen's edges (iPhone: a tall status area, the home indicator). Off: the
    /// design's fixed header fade and no strip under the bar.
    pub bands_to_screen_edges: bool,

    // Scrolling & Touch
    pub scroll_y: f32,
    pub max_scroll: f32,
    pub fling_vel: f32,
    /// The wide title page's left pane: the title it is scrolled for and by how much, its glide, and
    /// whether the finger now down began on it.
    pub title_left: (i64, f32),
    pub title_left_fling: f32,
    pub left_gesture: bool,
    pub touch: TouchTracker,
    pub last_frame: Instant,
    /// Where each glide's time step comes from (see `frame_clock`).
    pub frame_clock: crate::frame_clock::FrameClock,
    /// Modern's springs (press, menu, page, tab mark, ...); Classic never moves them.
    pub motion: crate::motion::Motion,
    /// Set by the drawing: the pointer is on a small piece of glass (Some(true) for a bar).
    pub press_over: Option<bool>,
    /// Where the inline search's field grew from (the search button), kept while it shrinks back.
    pub search_from: Option<Rect>,
    /// The next close of the inline search shrinks its field back into the button.
    pub(crate) search_shrink: bool,
    /// The typing box's command, held while the field grows (the native box would show at its
    /// final place over the growing glass); sent when the field has mostly grown.
    pub(crate) search_wait: Option<AppCmd>,
    /// The device asks for less motion (told by the host); the Appearance switch can override it.
    pub system_reduced: bool,
    /// The title menu that is shrinking back into its button after a tap closed it.
    pub menu_ghost: Option<MenuView>,
    /// The glass list from a control (a Settings row's) as it was, shrinking back after it closed.
    pub pop_ghost: Option<PopView>,
    /// The panel and the list inside it as of the last frame (told apart so a change of list
    /// starts a cross-fade).
    pub(crate) pop_sub_seen: Option<(u64, u64)>,
    pub(crate) pop_view_seen: Option<ui_pop::PopView>,
    pub(crate) pop_swap_prev: Option<ui_pop::PopView>,
    /// The tab bar was on screen last frame (so the tab mark slides rather than jumps).
    pub bar_seen: bool,
    /// The page drawn last frame (see `page_change_seen`), and how the page change now under
    /// way goes: back or forward, from and to a main page.
    pub page_seen: Option<(u64, bool, bool)>,
    pub page_back_hint: bool,
    pub page_going: PageGo,
    /// The control the mouse light is on, and the one it just left (each has its own fade).
    pub hover_shown: Option<(Rect, bool, bool)>,
    pub hover_left: Option<(Rect, bool, bool)>,
    pub pinching: bool,
    pub pinch_base_zoom: f32,

    // Private Library & Holo Security Vault
    pub private_vault_exists: bool,
    pub private_unlocked: bool,
    pub private_has_bio: bool,
    pub private_can_bio: bool,
    pub private_count: usize,
    pub private_library: Vec<MangaItem>,
    /// The Library's Private chip is the chosen one. It is never saved, so the app starts on
    /// the first chip, and it is only ever true while the private library is unlocked.
    pub private_chip: bool,
    pub private_master_key: Option<VaultKey>,
    pub usage_tracker: UsageTracker,
    pub stats_ui: StatsUiState,
    pub pending_private_action: Option<PendingPrivateAction>,
    pub clear_private_armed: bool,
    /// The player's volume before M muted it.
    pub unmute_volume: f32,
    /// The upscaler and smooth-motion strength before the U and I keys turned them off.
    pub last_upscaler: String,
    pub last_smooth: u32,
    /// Desktop: the button under the mouse, and since when.
    pub hover: Option<(HoverSpot, u64)>,
    /// Chapters picked on the title page (see ui_select.rs).
    pub chapter_selection: Option<ChapterSelection>,
    /// Shift is held (computer): a click while picking takes a whole range.
    pub shift_down: bool,
    /// The reader's settings list is open.
    pub reader_sheet_open: bool,
    pub reader_sheet_scroll: f32,
    /// The chapter (or episode) list of the reader (or player) is open: what it lists, how far
    /// it is scrolled, the glide after a flick, and the finger on it.
    pub jump_open: bool,
    pub(crate) jump_list: Option<std::sync::Arc<JumpList>>,
    /// The version pick of an add-on title over the page that asked for it (no player yet).
    pub(crate) pre_pick: Option<ui_versions::PrePick>,
    /// A list of the add-on's language settings is open over its settings page.
    pub(crate) lang_pick: Option<ui_tio_lang::LangPick>,
    /// "Show hidden versions" was pressed in the open version list.
    pub(crate) versions_show_all: bool,
    /// The pick's panel height while it eases down to a short list's, and where it is going.
    pub(crate) pick_h: Option<f32>,
    pub(crate) pick_to: f32,
    pub jump_scroll: f32,
    pub(crate) jump_vel: f32,
    pub(crate) jump_touch: Option<ui_jump::JumpTouch>,
    /// Browse: the site (its first source id) showing all its languages.
    pub source_langs_open: Option<i64>,
    /// Where each main tab was scrolled to, per side (manga / anime) and Browse tab.
    pub tab_scroll: Vec<((MainTab, i32, BrowseSubTab), f32)>,
    /// What each main tab had open when it was left, per side (manga / anime); see `ui_tabs`.
    pub(crate) tab_stash: Vec<((MainTab, i32), ui_tabs::TabStash)>,
    /// Titles in the library on the other side (anime when showing manga, and back).
    pub other_side_count: usize,
    /// A site's failure page shows the raw error.
    pub browse_error_details_open: bool,
    /// The title page's open pop-up list (Download, More, or Filter & sort).
    pub title_menu: Option<TitleMenu>,
    /// The Download sheet's five lines as they were when it opened.
    pub dl_snapshot: Option<std::sync::Arc<Vec<DlChoiceRow>>>,
    /// The title's rows, built again only when the chapters or the filters change (ui_title.rs).
    pub title_rows_cache: std::cell::RefCell<Option<(u64, std::sync::Arc<TitleRows>)>>,
    pub title_row_builds: std::cell::Cell<usize>,
    /// How many lines the description needs at this width, with the key it was measured for.
    pub desc_lines_measured: std::cell::Cell<(u64, usize)>,
    /// How many lines the title's name takes at the width it was last drawn at.
    pub name_lines_measured: std::cell::Cell<(u64, usize)>,
    /// The genre chips laid out at this width: (key, rows, chips).
    pub title_genre: std::cell::RefCell<(u64, std::sync::Arc<GenreLayout>)>,
    /// Where each author name sits in the author line, with the key it was measured for.
    pub title_authors: std::cell::RefCell<(u64, std::sync::Arc<Vec<AuthorSpan>>)>,
    /// The open "search for this" menu: the words, whether they are an author, and the chip
    /// or name it hangs from (ui_title_search.rs).
    pub title_search: Option<TitleSearch>,
    /// Title pages left behind when a title is opened from a search that was started on one:
    /// (index in the back stack, the title to show again).
    pub detail_return: Vec<(usize, MangaItem)>,
    /// Classic's "+N" chip and author names, as last drawn (screen places).
    pub detail_genre_more: Option<(Rect, usize)>,
    /// Classic: "Show less" after the open tags, where the drawing put it.
    pub detail_genre_less: Option<Rect>,
    pub detail_author_names: Vec<(Rect, String)>,
    /// "N selected", made once per count.
    pub sel_words: std::cell::RefCell<(usize, std::sync::Arc<str>)>,
    /// Text wrapped to lines, kept by text, width and size (the title's big name).
    pub wrap_cache: HashMap<u64, std::sync::Arc<Vec<String>>>,
    /// The title's cover key and status line, with the key they were made for.
    pub title_static: (u64, std::sync::Arc<TitleStatic>),
    /// The Library's Continue reading row (wide windows only).
    pub continue_items: Vec<ContinueItem>,
    /// The wide Settings page's layout, and the section a link asked to scroll to.
    pub settings_wide_cache: std::cell::RefCell<Option<(u64, std::rc::Rc<ui_settings_wide::SettingsWide>)>>,
    pub settings_focus: Option<SettingsSection>,
    /// The wide touch layout's Settings: the section open in the right pane (the last one
    /// shown), and how far the list of sections is scrolled.
    pub settings_pane: SettingsSection,
    pub settings_list_scroll: f32,
    /// The few titles the wide History page offers to carry on (see `reload_history_pickups`).
    pub history_pickups: Vec<ContinueItem>,
    /// What the pickups were built from (the history's entries), and how many times they were
    /// built (for tests); a narrow window or the phone builds none.
    pub history_pickups_key: Option<u64>,
    pub history_pickup_builds: usize,
    /// The History entry the last Remove took out, for Undo.
    pub history_undo: Option<HistoryEntry>,
    /// The chapters the last Mark all read changed, for Undo.
    pub read_undo: Vec<i64>,
    /// What the Updates and History searches typed in the header say (rows are filtered by it).
    pub updates_query: String,
    pub history_query: String,
    /// Downloads started this session, for the Downloads page.
    pub download_jobs: Vec<DownloadJob>,
    /// A settings row's open list of values, and the row it hangs from.
    pub choice_menu: Option<(Choice, Rect)>,
    /// How far the open list's lines are scrolled, and which list that was told for (a list
    /// that does not fit its place scrolls; a new list starts with its set line in view).
    pub(crate) choice_scroll: (u64, f32),
    /// Phone: what is lit up under the finger right now.
    pub pressed: Option<Rect>,
    /// Wheel travel not yet turned into a page, so small touchpad steps add up.
    pub reader_wheel_acc: f32,
    /// The first category tab shown when they don't all fit.
    pub cat_first: usize,
    /// Modern's chip strip scrolls sideways by this many pixels; the drawing side sets the
    /// total width of the chips, where each chip is, and which choice it last scrolled to.
    pub cat_scroll: f32,
    pub cat_total_w: f32,
    pub cat_chip_spans: Vec<(f32, f32)>,
    pub cat_revealed: Option<Option<i64>>,
    pub cat_drag_start: Option<f32>,
    /// Who owns the gesture that began on the strip (true: the strip), once it has moved.
    pub cat_gesture: Option<bool>,
    /// Touch began on Modern's glass navigation bar: lifts the pill on touch-down and
    /// scrubs horizontally across tabs if dragged without scrolling the page behind it.
    pub nav_drag_active: bool,
    pub nav_drag_scrubbed: bool,
    pub nav_drag_place: Option<f32>,
    /// Touch began on the compact icon-only navbar pill: expands cleanly on release even if the
    /// list behind it is still flinging or the thumb wobbled slightly.
    pub mini_bar_press: bool,
    /// Touch began on a glass segmented pill (Manga | Anime, Popular | Latest, Theme, Statistics,
    /// or Library sheet tabs/display): lifts into glass on touch-down and scrubs cleanly.
    pub seg_drag_active: bool,
    pub seg_drag_kind: Option<SegDragKind>,
    pub seg_drag_scrubbed: bool,
    pub seg_drag_place: Option<f32>,
    /// A touch began where a sideways swipe switches Manga | Anime, and who owns it once it has
    /// moved (true: the swipe; false: the page's scroll). See `ui_media_swipe.rs`.
    pub media_swipe_start: bool,
    pub media_swipe: Option<bool>,
    /// Where the category tabs were drawn last frame (All, Default, then each category;
    /// a tab scrolled out of view is an empty rect). Empty until drawn: then the
    /// equal-width [AppState::category_strip] is used.
    pub cat_tab_hits: Vec<Rect>,
    /// True when the drawn category tabs don't fit and arrows scroll them (set by the drawing).
    pub cat_strip_overflow: bool,
    /// Measured widths of the category labels, kept while the names, width, density and look
    /// stay the same (the key), so the strip doesn't re-measure every frame.
    pub cat_label_widths: (u64, Vec<f32>),
    /// The width of Classic's "CONTINUE" word, measured once per density: (density, width).
    pub continue_head_w: (f32, f32),
    /// The Modern header title's width at its full size, with the key (title, width,
    /// density) it was measured for, so the header doesn't re-measure it every frame.
    pub header_title_width: (u64, f32),
    /// The widest of the four main tabs' names as drawn (what a computer's switch leaves room for), with its key.
    pub main_title_widest: (u64, f32),
    /// How many lines the player's error reason takes, as last measured by the drawing.
    pub(crate) player_error_fit: std::cell::Cell<usize>,
    /// How many lines each question's words really took when drawn (keyed by the words and the room), so the box is as tall as its words.
    pub(crate) dialog_fit: std::cell::RefCell<Vec<(u64, usize)>>,
    /// Measured descriptions, and the rows' layout built from them (see ui_more.rs).
    pub desc_measured: std::cell::RefCell<HashMap<u64, (usize, usize)>>,
    /// What the measured descriptions were measured at (width, density, look): when it
    /// changes (a resize, a new size setting) the old entries can never be asked for again,
    /// so they are dropped instead of piling up.
    pub desc_epoch: std::cell::Cell<u64>,
    /// The measured width of the header's text-capsule words, with the key of those words.
    pub header_text: std::cell::Cell<(u64, f32)>,
    /// Classic: where the header's text control (Clear, Languages, Website...) was last drawn,
    /// with the key of the page it was drawn on (see [AppState::hover_key]).
    pub drawn_ctl: std::cell::Cell<(u64, Rect)>,
    pub measure_gen: std::cell::Cell<u32>,
    pub row_cache: std::cell::RefCell<ui_more::RowCache>,
    /// The Downloads page's lines, kept until the downloads or the window change.
    pub dl_cache: std::cell::RefCell<Option<std::rc::Rc<ui_downloads::DlView>>>,
    /// How many times the Downloads page's lines were worked out (tests count it).
    pub dl_builds: std::cell::Cell<u32>,
    /// More's app row line, made again only when the counts change.
    pub more_summary: std::cell::RefCell<Option<(usize, usize, i32, std::rc::Rc<str>)>>,
    /// How wide the Downloads heading's two actions are (pixels), as the drawing side measured them.
    pub dl_action_w: std::cell::Cell<(f32, f32)>,
    pub last_secure_screen: bool,

    // Toast
    pub toast_msg: String,
    /// Extensions being downloaded right now, by package name.
    pub ext_installing: HashSet<String>,
    /// Of those, the ones that were installed when asked: an update, not a first install.
    pub ext_updating: HashSet<String>,
    /// Extensions being removed right now.
    pub ext_removing: HashSet<String>,
    /// The extension versions really loaded right now, as the phone or computer last reported them; None until then.
    pub installed_versions: Option<HashMap<String, i64>>,
    pub installed_version_names: HashMap<String, String>,
    pub installed_checksums: HashMap<String, String>,
    /// The screen's own scale; `density` is this times the interface size.
    pub base_density: f32,
    /// The phone's text size setting, 1.0 when it is the default.
    pub system_text_scale: f32,
    /// The settings changed without a tap (see `save_settings_if_changed`).
    pub settings_unsaved: bool,
    pub toast_until: Option<Instant>,
    /// When the "updates ready" row last appeared on a page that was already showing.
    pub ext_banner_since: Option<Instant>,
    /// What the button on the current message does, if it has one.
    pub toast_action: Option<ToastAction>,
    /// A finger came down on the message's button.
    toast_pressed: bool,

    // Outbound commands for Android host
    pub cmds: Vec<AppCmd>,
    /// Running in the desktop window: layouts for a wide window and a mouse.
    pub desktop: bool,
    /// Which layout a tall unfolded phone gets: true the restyled side rail, false the phone's
    /// own layout with the floating bar. Starts at `UNFOLDED_RAIL`; tests flip it.
    pub unfolded_rail: bool,
    /// The computer's graphics card and video player can run NVIDIA RTX Super Resolution.
    pub rtx_video: bool,
    /// ...and RTX Video HDR, which turns ordinary video into HDR.
    pub rtx_hdr: bool,
    /// Whether the screen is showing HDR now (Windows' HDR switch); None when unknown.
    pub hdr_screen: Option<bool>,
    /// The graphics system a computer started with ("Vulkan", "DirectX 12", "Metal"); the host sets it.
    pub graphics_name: String,
    /// A computer's window fills the screen now (told by the host; draws the player's mark).
    pub window_full: bool,
    /// RTX video needs NVIDIA's libraries downloaded first (Linux).
    pub rtx_files_needed: bool,
    /// The Torrentio add-on is on this device (the host says so); its sources are listed only then.
    pub torrentio_ready: bool,
    /// How many players have been opened; each starts its subtitle numbers where the last stopped.
    pub(crate) player_sessions: u64,
    /// The first-use notice of the add-on's sources is open.
    pub torrentio_notice: bool,
    /// The computer can sharpen pages with NVIDIA's RTX Video Super Resolution.
    pub rtx_pages: bool,
    /// The video player makes in-between frames with NVIDIA's RTX Video Frame Generation.
    pub rtx_frames: bool,
    /// The computer can run Apple's MetalFX upscaler (a Mac or iPhone).
    pub metalfx: bool,
    /// Apple (macOS 26+ / iOS 26+): VideoToolbox low-latency AI video upscaler is available.
    pub apple_ai_video: bool,
    /// Apple (macOS 26+ / iOS 26+): VideoToolbox 4x AI page upscaler is available.
    pub apple_ai_pages: bool,
    /// Desktop: the name of the key that leaves big-screen mode, shown on the menu's Leave row
    /// ("" shows none).
    pub big_leave_key: &'static str,
    /// Desktop: where pages were last sharpened, a graphics card's name or "" for the
    /// processor; None before the first page.
    pub sharpen_device: Option<String>,
    /// Lite build flag: locks Classic UI and strips translation/upscaler settings even after restore.
    pub lite_mode: bool,
}

/// A quick, allocation-free fingerprint (not for security): mixes numbers in.
#[derive(Default)]
struct Fingerprint(u64);

impl Fingerprint {
    fn num(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn bytes(&mut self, b: &[u8]) {
        self.num(b.len() as u64);
        let mut chunks = b.chunks_exact(8);
        for c in &mut chunks {
            self.num(u64::from_le_bytes(c.try_into().unwrap()));
        }
        let mut tail = 0u64;
        for &x in chunks.remainder() {
            tail = tail << 8 | x as u64;
        }
        self.num(tail);
    }
}

const EXT_BANNER_SETTLE: Duration = Duration::from_millis(600);

impl AppState {
    pub fn new(density: f32) -> Self {
        Self {
            width: 1080.0,
            window_width: 0.0,
            side_press: false,
            height: 2160.0,
            density: density.max(1.0),
            top_ins: 0.0,
            left_ins: 0.0,
            right_ins: 0.0,
            host_top_ins: 0.0,
            host_bot_ins: 0.0,
            fit_bot_ins: 0.0,
            fit_big_height: 0.0,
            fit_big_active: false,
            fit_top_ins: 0.0,
            bot_ins: 0.0,
            screen: Screen::Main(MainTab::Library),
            big: big::BigState::default(),
            back_stack: Vec::new(),
            settings: AppSettings::default(),
            system_dark: true,
            system_lang: "en".into(),
            setup_lists: Vec::new(),
            setup_resumed: Vec::new(),
            setup_lines: [2, 3, 2, 1],
            setup_free_bytes: None,
            setup_restored: None,
            setup_added: Vec::new(),
            setup_lang_query: String::new(),
            needs_redraw: false,
            bars_dark: None,
            search_ink_sent: None,
            phone_prompt: None,
            keyboard_h: 0.0,
            private_submit: None,
            prompt_gen: 0,
            prompt_sent: None,
            search_active: false,
            search_pinned_only: false,
            search_text: String::new(),
            library: Vec::new(),
            categories: Vec::new(),
            active_category: None,
            library_query: String::new(),
            library_filter: LibraryFilter::default(),
            lib_sheet_open: false,
            lib_sheet_tab: LibSheetTab::Sort,
            updates: Vec::new(),
            history: Vec::new(),
            sources: Vec::new(),
            backup_source_names: HashMap::new(),
            repos: Vec::new(),
            repo_extensions: Vec::new(),
            repo_refresh: HashMap::new(),
            repo_fetched_at: HashMap::new(),
            repo_failed: HashMap::new(),
            repo_incompatible: HashSet::new(),
            open_when_listed: None,
            ext_query: String::new(),
            ext_lang_filter: "LANG".into(),
            browse_subtab: BrowseSubTab::Sources,
            langs_changed: false,
            lang_query: String::new(),
            source_query: String::new(),
            active_source: None,
            browse_feed: BrowseFeed::Popular,
            browse_row_focus: None,
            browse_query: String::new(),
            browse_page: 1,
            browse_has_next: false,
            browse_last_page_start: 0,
            browse_filters: Vec::new(),
            browse_filters_default: Vec::new(),
            browse_filters_source: 0,
            browse_filters_applied: false,
            filters_loading: false,
            filters_open: HashSet::new(),
            filter_prompt: None,
            browse_loading: false,
            browse_stale: 0,
            browse_items: Vec::new(),
            browse_error: None,
            global_query: String::new(),
            global_results: Vec::new(),
            search_row_offsets: HashMap::new(),
            search_row_drag: None,
            search_row_sideways: None,
            migrate_source_id: 0,
            migrate_selected: HashSet::new(),
            migrate_sources_selected: HashSet::new(),
            bulk: None,
            migrate_targets: None,
            migrate_source_name: String::new(),
            migrate_manga: None,
            migrate_query: String::new(),
            migrate_results: Vec::new(),
            migrate_confirm: None,
            detail_manga: None,
            detail_chapters: Vec::new(),
            detail_chapters_asc: false,
            detail_unread_only: false,
            detail_desc_expanded: false,
            detail_desc_bottom_y: 316.0,
            detail_ch_hdr_y: 356.0,
            detail_genre_chips: Vec::new(),
            detail_loading: false,
            detail_error: None,
            reader: None,
            player: None,
            video_links: HashMap::new(),
            requested_covers: HashSet::new(),
            cover_failures: HashMap::new(),
            unplaced_covers: HashSet::new(),
            clock_ms: 0,
            lib_sync_skipped: 0,
            auto_update: None,
            repo_remove_armed: None,
            lib_reload_ms: 0,
            check_writes_elsewhere: false,
            lib_read_out: false,
            lib_read_again: None,
            stopped_pending: HashSet::new(),
            update_stopped: None,
            tz_offset_ms: 0,
            tracking: TrackingState::default(),
            lib_sync: None,
            update_errors: Vec::new(),
            update_run_total: 0,
            ue_open: None,
            ue_details: false,
            ue_all: false,
            auto_update_retry: false,
            spinner_drawn: false,
            spin_t: 0.0,
            indicator_drawn: false,
            spin_next_ms: None,
            pending_center_tap: None,
            pull_dist: 0.0,
            lib_pull: 0.0,
            lib_pull_armed: false,
            lib_spring: None,
            bar_mini: false,
            bar_scroll: 0.0,
            lib_selection: None,
            key_buf: String::new(),
            history_dialog: None,
            renaming_category: None,
            editing_repo: None,
            message_text: Default::default(),
            message_lines: Default::default(),
            updates_checked_ms: 0,
            updates_note_cache: (i64::MIN, 0, String::new()),
            updates_note_builds: 0,
            updates_view_cache: None,
            updates_view_builds: 0,
            history_view_cache: None,
            history_view_builds: 0,
            cover_menu: None,
            pill_text: Default::default(),
            mini_text: Default::default(),
            name_lines: HashMap::new(),
            text_w: HashMap::new(),
            note_buf: String::new(),
            scrubbing: false,
            scrub_from: None,
            gesture_inset: None,
            edge_down: false,
            reader_texts: (String::new(), String::new()),
            reader_text_key: [usize::MAX; 7],
            ext_view_cache: None,
            ext_meta_cache: None,
            source_cells_cache: None,
            downloading_chapters: HashMap::new(),
            sharpening_chapters: HashSet::new(),
            download_cancel_armed: None,
            downloaded_manga_ids: HashSet::new(),
            npu_status_text: "Using the phone's main processor".into(),
            translate_pack: Vec::new(),
            translate_key_set: false,
            translate_pack_busy: false,
            translate_checking: false,
            translate_delete_armed: None,
            translating: HashMap::new(),
            translate_after: HashSet::new(),
            translate_jobs: HashMap::new(),
            translate_armed: None,
            translate_runs: Vec::new(),
            translate_log_run: None,
            translate_runs_checked: false,
            translate_models: None,
            translate_model_query: String::new(),
            translated_marks: Default::default(),
            sync_passphrase_set: false,
            sync_access_key_set: false,
            sync_busy: false,
            sync_checking: false,
            sync_health_note: String::new(),
            sync_startup_done: false,
            sync_seed_tried: false,
            lan_qr: None,
            lan_include_private: false,
            lan_include_sync: true,
            lan_sending: false,
            lan_pending_sources: Vec::new(),
            list_cache: Default::default(),
            private_list_cache: Default::default(),
            list_search_index: Default::default(),
            private_search_index: Default::default(),
            list_rebuilds: Default::default(),
            list_generation: 0,
            updates_generation: 0,
            npu_ready: false,
            npu_installing: false,
            addons: AddonsState::default(),
            app_update: crate::app_update::AppUpdateState::Idle,
            addons_unavailable: Vec::new(),
            platform_lacks: Vec::new(),
            converted_extensions: false,
            browser_check: None,
            ext_settings: None,
            video_as_pictures: false,
            local_dir_label: String::new(),
            keyboard_shows_page: false,
            bands_to_screen_edges: false,
            scroll_y: 0.0,
            max_scroll: 0.0,
            fling_vel: 0.0,
            title_left: (0, 0.0),
            title_left_fling: 0.0,
            left_gesture: false,
            touch: TouchTracker::default(),
            last_frame: Instant::now(),
            frame_clock: crate::frame_clock::FrameClock::default(),
            motion: crate::motion::Motion::default(),
            press_over: None,
            search_from: None,
            search_shrink: false,
            search_wait: None,
            system_reduced: false,
            menu_ghost: None,
            pop_ghost: None,
            pop_sub_seen: None,
            pop_view_seen: None,
            pop_swap_prev: None,
            bar_seen: false,
            page_seen: None,
            page_back_hint: false,
            page_going: PageGo::default(),
            hover_shown: None,
            hover_left: None,
            pinching: false,
            pinch_base_zoom: 1.0,
            private_vault_exists: false,
            private_unlocked: false,
            private_has_bio: false,
            private_can_bio: false,
            private_count: 0,
            private_library: Vec::new(),
            private_chip: false,
            private_master_key: None,
            pending_private_action: None,
            clear_private_armed: false,
            usage_tracker: UsageTracker::default(),
            stats_ui: StatsUiState::default(),
            unmute_volume: 1.0,
            last_upscaler: String::new(),
            last_smooth: 0,
            hover: None,
            chapter_selection: None,
            shift_down: false,
            reader_sheet_open: false,
            reader_sheet_scroll: 0.0,
            jump_open: false,
            jump_list: None,
            pre_pick: None,
            lang_pick: None,
            versions_show_all: false,
            pick_h: None,
            pick_to: 0.0,
            jump_scroll: 0.0,
            jump_vel: 0.0,
            jump_touch: None,
            source_langs_open: None,
            tab_scroll: Vec::new(),
            tab_stash: Vec::new(),
            other_side_count: 0,
            browse_error_details_open: false,
            title_menu: None,
            dl_snapshot: None,
            title_rows_cache: Default::default(),
            title_row_builds: Default::default(),
            desc_lines_measured: Default::default(),
            name_lines_measured: Default::default(),
            title_genre: std::cell::RefCell::new((0, Default::default())),
            title_authors: std::cell::RefCell::new((0, Default::default())),
            title_search: None,
            detail_return: Vec::new(),
            detail_genre_more: None,
            detail_genre_less: None,
            detail_author_names: Vec::new(),
            sel_words: std::cell::RefCell::new((0, std::sync::Arc::from(""))),
            wrap_cache: HashMap::new(),
            title_static: (0, std::sync::Arc::new(TitleStatic { cover_key: String::new(), status: String::new(), name: std::sync::Arc::from("") })),
            continue_items: Vec::new(),
            settings_wide_cache: std::cell::RefCell::new(None),
            settings_pane: SettingsSection::Appearance,
            settings_list_scroll: 0.0,
            settings_focus: None,
            history_pickups: Vec::new(),
            history_pickups_key: None,
            history_pickup_builds: 0,
            history_undo: None,
            read_undo: Vec::new(),
            updates_query: String::new(),
            history_query: String::new(),
            download_jobs: Vec::new(),
            choice_menu: None,
            choice_scroll: (0, 0.0),
            pressed: None,
            reader_wheel_acc: 0.0,
            cat_first: 0,
            cat_scroll: 0.0,
            cat_total_w: 0.0,
            cat_chip_spans: Vec::new(),
            cat_revealed: None,
            cat_drag_start: None,
            cat_gesture: None,
            nav_drag_active: false,
            nav_drag_scrubbed: false,
            nav_drag_place: None,
            mini_bar_press: false,
            seg_drag_active: false,
            seg_drag_kind: None,
            seg_drag_scrubbed: false,
            seg_drag_place: None,
            media_swipe_start: false,
            media_swipe: None,
            cat_tab_hits: Vec::new(),
            cat_strip_overflow: false,
            cat_label_widths: (0, Vec::new()),
            continue_head_w: (0.0, 0.0),
            header_title_width: (0, 0.0),
            main_title_widest: (0, 0.0),
            player_error_fit: std::cell::Cell::new(1),
            dialog_fit: std::cell::RefCell::new(Vec::new()),
            desc_measured: Default::default(),
            desc_epoch: Default::default(),
            header_text: Default::default(),
            drawn_ctl: Default::default(),
            measure_gen: Default::default(),
            row_cache: Default::default(),
            dl_cache: Default::default(),
            dl_builds: Default::default(),
            more_summary: Default::default(),
            dl_action_w: Default::default(),
            last_secure_screen: false,
            toast_msg: String::new(),
            ext_installing: HashSet::new(),
            ext_updating: HashSet::new(),
            ext_removing: HashSet::new(),
            installed_versions: None,
            installed_version_names: HashMap::new(),
            installed_checksums: HashMap::new(),
            base_density: density,
            system_text_scale: 1.0,
            settings_unsaved: false,
            toast_until: None,
            ext_banner_since: None,
            toast_action: None,
            toast_pressed: false,
            cmds: Vec::new(),
            desktop: false,
            unfolded_rail: UNFOLDED_RAIL,
            rtx_video: false,
            rtx_hdr: false,
            graphics_name: String::new(),
            hdr_screen: None,
            window_full: false,
            rtx_files_needed: false,
            torrentio_ready: false,
            player_sessions: 0,
            torrentio_notice: false,
            rtx_pages: false,
            rtx_frames: false,
            metalfx: false,
            apple_ai_video: false,
            apple_ai_pages: false,
            big_leave_key: "",
            sharpen_device: None,
            lite_mode: false,
        }
    }

    /// Enables Holo Manga Lite restrictions: locks Classic flat UI and hides translation,
    /// page/video upscaler, NPU, and Modern glass controls.
    pub fn enable_lite_mode(&mut self) {
        self.lite_mode = true;
        for l in [
            Lacks::PageSharpening,
            Lacks::Translation,
            Lacks::QualcommChip,
            Lacks::PhoneVideoShaders,
            Lacks::SmoothMotion,
            Lacks::VideoUpscaling,
            Lacks::ModernLook,
        ] {
            if !self.platform_lacks.contains(&l) {
                self.platform_lacks.push(l);
            }
        }
        for a in [crate::addons::Addon::TranslationPack, crate::addons::Addon::QualcommAi] {
            if !self.addons_unavailable.contains(&a) {
                self.addons_unavailable.push(a);
            }
        }
        self.clamp_lite_settings();
    }

    fn clamp_lite_settings(&mut self) {
        if !self.lite_mode {
            return;
        }
        self.settings.look = Look::Classic;
        self.settings.frosted_glass = false;
        self.settings.new_look_note_seen = true;
        self.settings.npu_upscale = false;
        self.settings.download_sharpen = false;
        self.settings.player_upscaler = "none".into();
        self.settings.player_smooth = 0;
    }

    /// The look the screens are drawn in: Classic while big-screen mode or `Lacks::ModernLook` is on
    /// (the saved choice is not touched), else the person's choice. Everything that draws or sizes by
    /// look reads this; only the Appearance choice and saving read `settings.look`.
    pub fn shown_look(&self) -> Look {
        if self.big_on() || self.platform_lacks.contains(&Lacks::ModernLook) { Look::Classic } else { self.settings.look }
    }

    /// Whether the interface is dark: Classic always is; Modern follows its theme choice.
    pub fn dark(&self) -> bool {
        match (self.shown_look(), self.settings.theme_mode) {
            (Look::Classic, _) | (_, ThemeMode::Dark) => true,
            (_, ThemeMode::Light) => false,
            (_, ThemeMode::System) => self.system_dark,
        }
    }

    /// The system's dark setting or language changed (or was read at start).
    /// `lang` may be a full locale such as "id_ID.UTF-8"; only the two-letter code is kept.
    pub fn on_system_look(&mut self, dark: bool, lang: &str) {
        self.system_dark = dark;
        let code: String = lang.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_lowercase();
        self.system_lang = match code.as_str() {
            "in" => "id".into(), // Legacy Android locale for Indonesian.
            _ if code.len() == 2 => code,
            _ => "en".into(),
        };
        self.needs_redraw = true;
    }

    /// Queues one bar-icon command when the drawn look's darkness differs from what the bars were last told.
    pub fn note_bars(&mut self) {
        let dark = self.dark();
        if self.bars_dark != Some(dark) {
            self.bars_dark = Some(dark);
            self.cmds.push(AppCmd::SystemBars { dark });
        }
    }

    /// A new window took over, so the next `note_bars` tells it the bar colour again.
    pub fn forget_bars(&mut self) {
        self.bars_dark = None;
        self.search_ink_sent = None;
        self.forget_prompt_input();
    }

    /// The typing box's text and hint colours in the drawn look: light on dark pages (Classic
    /// and Modern dark), dark on the Modern light page. The same values as the palettes' text
    /// and dimmed text (a test in manga-ui keeps them equal).
    pub fn search_ink(&self) -> (u32, u32) {
        match (self.shown_look(), self.dark()) {
            (Look::Classic, _) => (0xF5F5F5, 0x7A7A7A),
            (_, true) => (0xFFFFFF, 0x98989F),
            (_, false) => (0x000000, 0x636366),
        }
    }

    /// Queues one command when the typing box's ink differs from what the window was last told.
    pub fn note_search_ink(&mut self) {
        let ink = self.search_ink();
        if self.search_ink_sent != Some(ink) {
            self.search_ink_sent = Some(ink);
            self.cmds.push(AppCmd::SearchBoxInk { text: ink.0, hint: ink.1 });
        }
    }

    pub fn load_from_db(&mut self, db: &MangaDb) {
        self.settings = db.load_settings();
        self.apply_ui_scale();
        self.stop_runs_left_open(db);
        self.categories = db.list_categories().unwrap_or_default();
        self.reload_library(db);
        self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
        self.updates_generation += 1;
        self.refresh_checked_ms(db);
        self.reload_history(db, self.kind());
        self.repos = db.list_repos().unwrap_or_default();
        for repo in self.repos.clone() {
            if let Some((at, mut rows)) = db.load_repo_list(&repo.url) {
                let key = ui_setup::norm_repo_url(&repo.url);
                for e in &mut rows {
                    if e.repo_url.is_empty() {
                        e.repo_url = key.clone();
                    }
                }
                self.repo_fetched_at.insert(repo.url.clone(), at);
                if at < 0 && rows.is_empty() {
                    self.repo_incompatible.insert(key);
                } else {
                    self.merge_repo_extensions(rows);
                }
            }
        }
        self.backup_source_names = db.list_source_names();
        self.downloaded_manga_ids = db.list_downloaded_manga_ids();
        self.private_vault_exists = security::has_vault(db);
        self.private_count = db.count_private_library(self.kind());
        if let Some(cid) = self.active_category {
            if cid != 0 && !self.categories.iter().any(|c| c.id == cid) {
                self.active_category = None;
            }
        }
        if self.private_unlocked {
            self.reload_private_library(db);
        } else {
            self.private_library.clear();
        }
        self.clamp_lite_settings();
    }

    pub fn resolve_source_info(&self, source_id: i64) -> Option<&SourceInfo> {
        if let Some(s) = self.sources.iter().find(|s| s.id == source_id) {
            return Some(s);
        }
        // TachiyomiSY built-in E-Hentai (6901) & ExHentai (6902) alias to installed E-Hentai extension
        match source_id {
            6901 => self
                .sources
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case("E-Hentai") && s.lang.eq_ignore_ascii_case("all"))
                .or_else(|| {
                    self.sources
                        .iter()
                        .find(|s| s.name.eq_ignore_ascii_case("E-Hentai") || s.pkg_name.contains("ehentai"))
                }),
            6902 => self
                .sources
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case("ExHentai") && s.lang.eq_ignore_ascii_case("all"))
                .or_else(|| self.sources.iter().find(|s| s.name.eq_ignore_ascii_case("ExHentai")))
                .or_else(|| self.resolve_source_info(6901)),
            _ => None,
        }
    }

    pub fn has_installed_source(&self, source_id: i64) -> bool {
        source_id == LOCAL_SOURCE_ID || self.resolve_source_info(source_id).is_some()
    }

    pub(crate) fn repo_source_entry(&self, source_id: i64) -> Option<(String, String)> {
        self.repo_extensions.iter().find(|e| e.source_ids.contains(&source_id)).and_then(|e| {
            let clean = e.name.trim().trim_start_matches("Tachiyomi: ").trim_start_matches("Aniyomi: ").trim();
            (!clean.is_empty()).then(|| (clean.to_string(), e.lang.clone()))
        })
    }

    /// An error from a title's site, in words: when the site isn't installed that is the
    /// whole story, whatever the helper said.
    pub fn site_error(&self, source_id: i64, err: String) -> String {
        if source_id == LOCAL_SOURCE_ID || self.resolve_source_info(source_id).is_some() {
            return plain_module_error(&err);
        }
        // One of the add-on's sources while the add-on is not here: Torrentio is what is needed.
        if crate::addons::is_torrentio_source(source_id) {
            return "Needs Torrentio. Get it in Add-ons.".into();
        }
        let known = self
            .backup_source_names
            .get(&source_id)
            .cloned()
            .or_else(|| self.repo_source_entry(source_id).map(|(n, _)| n));
        match known {
            Some(name) => format!("{name} isn't installed. Install it in Browse > Extensions to read this"),
            None => "This title's site isn't installed. Install it in Browse > Extensions to read this".into(),
        }
    }

    pub fn source_display_name(&self, source_id: i64) -> String {
        if source_id == LOCAL_SOURCE_ID {
            return "Local source".into();
        }
        if let Some(s) = self.resolve_source_info(source_id) {
            return format!("{} ({})", s.name, s.lang.to_ascii_uppercase());
        }
        if let Some(name) = self.backup_source_names.get(&source_id) {
            return name.clone();
        }
        if let Some(name) = crate::addons::torrentio_source_name(source_id) {
            return name;
        }
        if let Some((name, lang)) = self.repo_source_entry(source_id) {
            return if lang.is_empty() { name } else { format!("{name} ({})", lang.to_ascii_uppercase()) };
        }
        format!("Source {source_id}")
    }

    /// Returns the Library items filtered by active category, search query, Mihon filter sheet,
    /// and sorted by the user's chosen `LibrarySort` + direction!
    pub fn visible_library(&self) -> Vec<MangaItem> {
        (*self.visible_library_shared()).clone()
    }

    /// The same list, shared: worked out once and handed out again until something it
    /// depends on changes. Drawing uses this every frame.
    pub fn visible_library_shared(&self) -> std::sync::Arc<Vec<MangaItem>> {
        if self.private_chip {
            // The Private chip: the unlocked private titles through the Library's own search,
            // filters and sort. Locked, nothing at all.
            return self.cached_list(&self.private_library, None, &self.library_query, false, !self.private_unlocked);
        }
        self.cached_list(&self.library, self.active_category, &self.library_query, true, false)
    }

    /// True while the Library is showing the private titles: the Private chip is chosen and the
    /// private library is unlocked.
    pub fn private_view(&self) -> bool {
        self.private_chip && self.private_unlocked
    }

    /// The titles the Library page is about (to tell an empty page from a filtered one):
    /// the private ones under the Private chip, else the library's own.
    pub fn lib_titles(&self) -> &[MangaItem] {
        if self.private_view() {
            &self.private_library
        } else {
            &self.library
        }
    }

    /// How many titles are showing, without copying any of them.
    pub fn visible_library_count(&self) -> usize {
        self.visible_library_shared().len()
    }

    /// How many times a visible list has been worked out from scratch.
    #[cfg(test)]
    pub(crate) fn library_rebuilds(&self) -> usize {
        self.list_rebuilds.get()
    }

    /// Reuses the last result while a fingerprint of every input (the list, category,
    /// search, filters, sort, downloaded-only and the downloaded ids) is unchanged.
    /// The fingerprint is a few number mixes, whatever the list's size, and allocates nothing.
    fn cached_list(
        &self,
        items: &[MangaItem],
        category: Option<i64>,
        query: &str,
        open_side: bool,
        hidden: bool,
    ) -> std::sync::Arc<Vec<MangaItem>> {
        let mut fp = Fingerprint::default();
        fp.num(hidden as u64);
        fp.num(category.map_or(u64::MAX, |c| c as u64));
        fp.bytes(query.trim().as_bytes());
        let f = &self.library_filter;
        fp.num(f.unread_only as u64 | (f.started_only as u64) << 1 | (f.completed_only as u64) << 2);
        fp.num(self.settings.downloaded_only as u64);
        fp.num(self.settings.library_sort as u64);
        fp.num(self.settings.library_sort_asc as u64);
        if self.settings.downloaded_only {
            let (mut sum, mut xor) = (0u64, 0u64);
            for id in &self.downloaded_manga_ids {
                sum = sum.wrapping_add(*id as u64);
                xor ^= (*id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            }
            fp.num(self.downloaded_manga_ids.len() as u64);
            fp.num(sum);
            fp.num(xor);
        }
        // The lists are only ever replaced whole (a reload bumps `list_generation`, a
        // new list has a new place in memory); nothing edits a title inside one.
        fp.num(self.list_generation);
        fp.num(items.len() as u64);
        fp.num(items.as_ptr() as u64);
        fp.num(self.sources.len() as u64);
        fp.num(self.sources.as_ptr() as u64);
        let fp = fp.0;
        let slot = if open_side { &self.list_cache } else { &self.private_list_cache };
        if let Some((key, list)) = &*slot.borrow() {
            if *key == fp {
                return list.clone();
            }
        }
        let list = std::sync::Arc::new(if hidden {
            Vec::new()
        } else {
            self.list_rebuilds.set(self.list_rebuilds.get() + 1);
            self.filter_and_sort_manga(items, category, query, open_side)
        });
        *slot.borrow_mut() = Some((fp, list.clone()));
        list
    }

    fn filter_and_sort_manga(
        &self,
        items: &[MangaItem],
        category: Option<i64>,
        query: &str,
        open_side: bool,
    ) -> Vec<MangaItem> {
        let parsed = crate::lib_search::parse_query(query);
        let scored: Vec<(u32, &MangaItem)> = if parsed.is_empty() {
            items
                .iter()
                .filter(|m| match category {
                    None => true,
                    Some(cid) => m.category_id == cid,
                })
                .filter(|m| !self.library_filter.unread_only || m.unread_count > 0)
                .filter(|m| !self.library_filter.started_only || m.has_started)
                .filter(|m| !self.library_filter.completed_only || m.status == 2 || m.status == 4)
                .filter(|m| !self.settings.downloaded_only || self.downloaded_manga_ids.contains(&m.id))
                .map(|m| (0u32, m))
                .collect()
        } else {
            let mut idx_fp = Fingerprint::default();
            idx_fp.num(self.list_generation);
            idx_fp.num(items.len() as u64);
            idx_fp.num(items.as_ptr() as u64);
            idx_fp.num(self.sources.len() as u64);
            idx_fp.num(self.sources.as_ptr() as u64);
            let idx_key = idx_fp.0;
            let idx_slot = if open_side { &self.list_search_index } else { &self.private_search_index };
            {
                let mut cache = idx_slot.borrow_mut();
                if !cache.as_ref().is_some_and(|(k, _)| *k == idx_key) {
                    let built = crate::lib_search::LibrarySearchIndex::build(items, |sid| self.source_display_name(sid));
                    *cache = Some((idx_key, built));
                }
            }
            let cache = idx_slot.borrow();
            let index = &cache.as_ref().unwrap().1;
            items
                .iter()
                .enumerate()
                .filter(|(_, m)| match category {
                    None => true,
                    Some(cid) => m.category_id == cid,
                })
                .filter(|(_, m)| !self.library_filter.unread_only || m.unread_count > 0)
                .filter(|(_, m)| !self.library_filter.started_only || m.has_started)
                .filter(|(_, m)| !self.library_filter.completed_only || m.status == 2 || m.status == 4)
                .filter(|(_, m)| !self.settings.downloaded_only || self.downloaded_manga_ids.contains(&m.id))
                .filter_map(|(i, m)| index.score(i, &parsed).map(|score| (score, m)))
                .collect()
        };

        let mut pairs: Vec<(u32, MangaItem)> = scored.into_iter().map(|(s, m)| (s, m.clone())).collect();
        let asc = self.settings.library_sort_asc;
        pairs.sort_by(|(sa, a), (sb, b)| {
            let rel = if parsed.is_empty() {
                std::cmp::Ordering::Equal
            } else {
                sb.cmp(sa)
            };
            rel.then_with(|| {
                let ord = match self.settings.library_sort {
                    LibrarySort::Alphabetical => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
                    LibrarySort::LastRead => a.last_read_ms.cmp(&b.last_read_ms),
                    LibrarySort::UnreadCount => a.unread_count.cmp(&b.unread_count),
                    LibrarySort::TotalChapters => a.total_chapters.cmp(&b.total_chapters),
                    LibrarySort::LatestChapter => a.latest_upload_ms.cmp(&b.latest_upload_ms),
                    LibrarySort::DateAdded => a.date_added.cmp(&b.date_added),
                };
                let directed = if asc { ord } else { ord.reverse() };
                directed.then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            })
        });
        pairs.into_iter().map(|(_, m)| m).collect()
    }

    pub fn should_secure_screen(&self) -> bool {
        // The Library under its Private chip shows the private covers; the private library's
        // settings page stays blocked as it always was.
        // A password being typed is not for screenshots either.
        self.phone_prompt.as_ref().is_some_and(|p| p.secret())
            || self.screen == Screen::PrivateLibrary
            || (self.screen == Screen::Main(MainTab::Library) && self.private_view())
            || (self.screen == Screen::MangaDetail
                && self.detail_manga.as_ref().is_some_and(|m| m.is_private))
            || (self.screen == Screen::Reader
                && self.reader.as_ref().is_some_and(|r| r.manga.is_private))
            || (self.screen == Screen::Player
                && self.player.as_ref().is_some_and(|p| p.manga.is_private))
    }

    /// Why the screen is (or is not) kept out of screenshots, for the log.
    pub fn secure_reason(&self) -> &'static str {
        match self.screen {
            Screen::PrivateLibrary => "the private library is open",
            Screen::Main(MainTab::Library) if self.private_view() => "the private library is open",
            Screen::MangaDetail if self.should_secure_screen() => "a private title is open",
            Screen::Reader if self.should_secure_screen() => "a private title is being read",
            Screen::Player if self.should_secure_screen() => "a private title is playing",
            Screen::MangaDetail => "the title page is not private",
            Screen::Reader => "the title being read is not private",
            Screen::Player => "the title playing is not private",
            _ => "nothing private is open",
        }
    }

    /// Takes the app's requests for the host, once per turn. The block on screenshots is
    /// re-checked here first, so no screen change can leave it out of step, and it goes out
    /// only when the answer changed.
    pub fn take_cmds(&mut self) -> Vec<AppCmd> {
        self.refresh_secure_screen();
        self.cmds.drain(..).collect()
    }

    pub fn refresh_secure_screen(&mut self) {
        let now = self.should_secure_screen();
        if now != self.last_secure_screen {
            self.last_secure_screen = now;
            self.cmds.push(AppCmd::SetSecureScreen(now));
        }
    }

    pub fn request_private_unlock(&mut self, action: PendingPrivateAction) {
        if self.private_unlocked {
            self.pending_private_action = Some(action);
            return;
        }
        self.pending_private_action = Some(action);
        if !self.private_vault_exists {
            self.cmds.push(AppCmd::PromptPrivateSetup { error: String::new() });
        } else if self.private_has_bio {
            self.cmds.push(AppCmd::UnlockPrivateBiometric);
        } else {
            self.cmds.push(AppCmd::PromptPrivateUnlock {
                has_bio: false,
                error: String::new(),
            });
        }
    }

    pub fn on_private_password_submit(&mut self, kind: i32, p1: String, p2: String, db: &MangaDb) {
        match kind {
            1 => {
                // Setup new password
                match security::setup_vault(db, &p1) {
                    Ok(mk) => {
                        let enroll_bytes = if self.private_can_bio {
                            Some(mk.as_bytes().to_vec())
                        } else {
                            None
                        };
                        self.private_vault_exists = true;
                        self.private_unlocked = true;
                        self.private_master_key = Some(mk);
                        self.reload_private_library(db);
                        self.private_count = self.private_library.len();
                        self.toast(self.tr("Private Library password created"));
                        if let Some(bytes) = enroll_bytes {
                            self.cmds.push(AppCmd::EnrollPrivateBiometric { master_key: bytes });
                        }
                        self.execute_pending_private_action(db);
                    }
                    Err(err) => {
                        self.cmds.push(AppCmd::PromptPrivateSetup { error: err });
                    }
                }
            }
            2 => {
                // Unlock with password
                match security::unlock_with_password(db, &p1) {
                    Ok(mk) => {
                        self.private_unlocked = true;
                        self.private_master_key = Some(mk);
                        self.reload_private_library(db);
                        self.private_count = self.private_library.len();
                        self.execute_pending_private_action(db);
                    }
                    Err(err) => {
                        self.cmds.push(AppCmd::PromptPrivateUnlock {
                            has_bio: self.private_has_bio,
                            error: err,
                        });
                    }
                }
            }
            3 => {
                // Change password
                match security::change_password(db, &p1, &p2) {
                    Ok(mk) => {
                        let enroll_bytes = if self.private_has_bio && self.private_can_bio {
                            Some(mk.as_bytes().to_vec())
                        } else {
                            None
                        };
                        self.private_master_key = Some(mk);
                        self.toast(self.tr("Private Library password updated"));
                        if let Some(bytes) = enroll_bytes {
                            self.cmds.push(AppCmd::EnrollPrivateBiometric { master_key: bytes });
                        }
                    }
                    Err(err) => {
                        self.cmds.push(AppCmd::PromptPrivateChangePwd { error: err });
                    }
                }
            }
            _ => {}
        }
    }

    pub fn on_private_bio_result(&mut self, kind: i32, key32: Option<Vec<u8>>, err: String, db: &MangaDb) {
        match kind {
            1 => {
                self.private_has_bio = true;
                self.toast(self.tr("Fingerprint unlock enabled for Private Library"));
            }
            2 => {
                if let Some(raw) = key32.filter(|v| v.len() == 32) {
                    let mut arr = [0u8; 32];
                    arr.copy_from_slice(&raw);
                    match security::unlock_with_master_key(db, &arr) {
                        Ok(mk) => {
                            self.private_unlocked = true;
                            self.private_master_key = Some(mk);
                            self.reload_private_library(db);
                            self.private_count = self.private_library.len();
                            self.execute_pending_private_action(db);
                            return;
                        }
                        Err(e) => {
                            self.cmds.push(AppCmd::PromptPrivateUnlock {
                                has_bio: false,
                                error: e,
                            });
                            return;
                        }
                    }
                }
                self.cmds.push(AppCmd::PromptPrivateUnlock {
                    has_bio: self.private_has_bio,
                    error: "Fingerprint unlock failed".into(),
                });
            }
            3 => {
                self.cmds.push(AppCmd::PromptPrivateUnlock {
                    has_bio: self.private_has_bio,
                    error: err,
                });
            }
            _ => {
                self.pending_private_action = None;
                if !err.is_empty() {
                    self.toast(err);
                }
            }
        }
    }

    pub fn execute_pending_private_action(&mut self, db: &MangaDb) {
        let Some(action) = self.pending_private_action.take() else {
            return;
        };
        if !self.private_unlocked {
            self.request_private_unlock(action);
            return;
        }
        match action {
            PendingPrivateAction::OpenPrivateLibrary => {
                self.reload_private_library(db);
                self.private_count = self.private_library.len();
                self.open_in_more_col(|st| st.push_screen(Screen::PrivateLibrary));
            }
            PendingPrivateAction::ChoosePrivateChip => {
                // Only if the Library is still what is showing: the person may have gone on.
                if self.screen == Screen::Main(MainTab::Library) {
                    self.enter_private_chip();
                }
            }
            PendingPrivateAction::ToggleMangaPrivate(manga_id) => {
                if self.detail_manga.as_ref().is_some_and(|m| m.id == manga_id) {
                    self.apply_toggle_detail_private(db);
                }
            }
            PendingPrivateAction::PickPrivateBackupCreate => {
                self.cmds.push(AppCmd::PickBackupToCreate { is_private: true });
            }
            PendingPrivateAction::PickPrivateBackupRestore => {
                self.cmds.push(AppCmd::PickBackupToRestore { preset_private: true });
            }
            PendingPrivateAction::ClearPrivateLibrary => {
                self.apply_clear_private_library(db);
            }
            PendingPrivateAction::RestoreBackup(_) | PendingPrivateAction::CreateBackup(_) => {
                // Handled in crates/app/src/lib.rs where backup I/O runs
                self.pending_private_action = Some(action);
            }
        }
    }

    pub fn click_word(&self) -> &'static str {
        if self.big_on() {
            "Press A on"
        } else if self.desktop {
            "Click"
        } else {
            "Tap"
        }
    }

    /// Words written for a finger or a mouse, said for the pad when big-screen mode is on:
    /// "Tap to retry" becomes "Press A to retry", "tap the bin" becomes "press A on the bin".
    /// With the mode off the words come back as they were.
    pub fn neutral_words(&self, s: &str) -> String {
        if !self.big_on() {
            return s.to_string();
        }
        let mut t = s.replace("right-click", "\u{1}");
        for (from, to) in [
            ("Tap to ", "Press A to "),
            ("tap to ", "press A to "),
            ("Click to ", "Press A to "),
            ("click to ", "press A to "),
            ("Tap again", "Press A again"),
            ("tap again", "press A again"),
            ("Click here and ", "Press A and "),
            ("Tap here and ", "Press A and "),
            ("Tap ", "Press A on "),
            ("tap ", "press A on "),
            ("Click ", "Press A on "),
            ("click ", "press A on "),
            ("Press A on again", "Press A again"),
            ("Press A on to ", "Press A to "),
        ] {
            t = t.replace(from, to);
        }
        t.replace('\u{1}', "right-click")
    }

    /// Clear on the History tab (`everything` false) empties the history it shows, manga or
    /// anime; the one in Data and storage empties all of it. Both ask first, in the shared
    /// question, and say how many.
    pub fn clear_history_asked(&mut self, db: &MangaDb, everything: bool) {
        let kind = self.kind();
        let n = db.count_history((!everything).then_some(kind)).unwrap_or(0);
        if n == 0 {
            self.toast(if everything { self.tr("History is already empty") } else { self.tr("This history is already empty") });
            return;
        }
        let title = if everything { self.tr("Clear all history?").to_string() } else if kind == 1 { self.tr("Clear anime history?").to_string() } else { self.tr("Clear manga history?").to_string() };
        let text = if n == 1 { self.tr("This removes 1 entry.").to_string() } else { self.tr("This removes {n} entries.").replace("{n}", &n.to_string()) };
        self.ask_wipe(title, text, self.tr("Clear"), ui_history::Confirm::ClearHistory { everything });
    }

    pub fn clear_downloads_asked(&mut self, _db: &MangaDb) {
        self.ask_wipe(self.tr("Delete every download?").into(), String::new(), self.tr("Delete"), ui_history::Confirm::ClearDownloads);
    }

    /// The red button of a wipe's question.
    pub(crate) fn run_confirmed(&mut self, what: ui_history::Confirm, db: &MangaDb) {
        use ui_history::Confirm;
        match what {
            Confirm::ClearHistory { everything } => {
                let kind = self.kind();
                let n = db.count_history((!everything).then_some(kind)).unwrap_or(0);
                let _ = if everything { db.clear_history() } else { db.clear_history_of_kind(kind) };
                self.reload_history(db, kind);
                self.toast(self.tr("Deleted {n} history entries").replace("{n}", &n.to_string()));
            }
            Confirm::ClearDownloads => {
                let _ = db.clear_all_downloaded_paths();
                self.downloaded_manga_ids.clear();
                for dc in &mut self.detail_chapters {
                    dc.downloaded_path.clear();
                }
                self.cmds.push(AppCmd::ClearAllDownloads);
                self.toast(self.tr("Downloaded chapters cleared"));
            }
            Confirm::DeleteDownload(id) => {
                if let Some(ch) = self.detail_chapters.iter().find(|c| c.id == id).cloned() {
                    self.delete_chapter_download(&ch, db);
                }
            }
            Confirm::DeleteSelectedDownloads(ids) => self.delete_selected_downloads(&ids, db),
            Confirm::RemoveTitles { ids, picked } => {
                let titles: Vec<MangaItem> = self.library.iter().filter(|m| ids.contains(&m.id)).cloned().collect();
                self.remove_titles(&titles, db);
                if picked {
                    self.clear_title_selection();
                }
            }
            Confirm::InstallAppUpdate => self.start_app_update_download(),
            Confirm::OpenAppRelease => {
                if let crate::app_update::AppUpdateState::Available(info) = &self.app_update {
                    if !info.html_url.is_empty() {
                        self.cmds.push(AppCmd::OpenInBrowser { url: Secret(info.html_url.clone()) });
                    }
                }
            }
            Confirm::RestartApp => {
                self.cmds.push(AppCmd::RestartForAppUpdate);
            }
            Confirm::ResetStatistics => {
                let now = ui_player::wall_ms();
                self.usage_tracker.pause_reader(now, self.tz_offset_ms, db, true);
                self.usage_tracker.pause_player(now, self.tz_offset_ms, db, true);
                let _ = db.reset_statistics(now, true);
                self.stats_ui.selected_bar = None;
                self.stats_ui.selected_heatmap = None;
                self.stats_ui.filter.dev_id = None;
                self.stats_ui.user_picked_sort = false;
                self.reload_statistics(db);
                self.maybe_auto_sync(db);
                self.toast(self.tr("Statistics reset"));
            }
        }
    }

    pub fn apply_clear_private_library(&mut self, db: &MangaDb) {
        self.clear_private_armed = false;
        let removed = db.clear_private_library().unwrap_or(0);
        self.private_library.clear();
        self.private_count = db.count_private_library(self.kind());
        self.scroll_y = 0.0;
        let titles = self.titles_label_tr(removed);
        self.toast(crate::i18n::interpolate(self.tr("Removed {titles} from the private library"), &[("titles", &titles)]));
    }

    pub fn lock_private_library(&mut self, db: &MangaDb) {
        self.private_master_key = None;
        self.private_unlocked = false;
        self.private_library.clear();
        // The worked-out list of private titles goes with them.
        *self.private_list_cache.borrow_mut() = None;
        *self.private_search_index.borrow_mut() = None;
        if self.private_chip {
            // The Private chip was chosen: the Library goes back to its first chip, and what was
            // typed in its search (it may be a private title's name) goes too.
            self.private_chip = false;
            self.active_category = None;
            self.library_query.clear();
            self.close_inline_search();
            self.lib_sheet_open = false;
            if self.screen == Screen::Main(MainTab::Library) {
                self.scroll_y = 0.0;
            }
        }
        self.pending_private_action = None;
        self.clear_private_armed = false;
        self.private_count = db.count_private_library(self.kind());

        if self.player.as_ref().is_some_and(|p| p.manga.is_private) {
            self.player = None;
            self.cmds.push(AppCmd::StopPlayer);
            self.cmds.push(AppCmd::PlayerScreen { on: false });
        }
        let reading_private = self.reader.as_ref().is_some_and(|r| r.manga.is_private);
        if reading_private {
            self.reader = None;
            self.cmds.push(AppCmd::CancelReaderPages);
            self.cmds.push(AppCmd::SetKeepScreenOn(false));
        }
        let detail_private = self.detail_manga.as_ref().is_some_and(|m| m.is_private);
        if detail_private {
            self.detail_manga = None;
            self.detail_chapters.clear();
        }
        if detail_private {
            // Its words are the private title's own (a name, a tag).
            self.close_title_menu();
        }
        self.forget_private_titles_in_back_list(detail_private, db);
        if self.screen == Screen::PrivateLibrary
            || (reading_private && self.screen == Screen::Reader)
            || (detail_private && self.screen == Screen::MangaDetail)
        {
            self.close_inline_search();
            self.lib_sheet_open = false;
            self.back_stack.clear();
            self.detail_return.clear();
            self.screen = Screen::Main(MainTab::Library);
            self.scroll_y = 0.0;
        }
        self.refresh_secure_screen();
    }

    /// Takes every way Back could show a private title out of the back list: the private
    /// library's own page, the pages of titles that are private (the open one too, when
    /// `drop_all_title_pages`), and the remembered titles that point at them. The places the
    /// other remembered titles point at move up with the entries in front of them.
    fn forget_private_titles_in_back_list(&mut self, drop_all_title_pages: bool, db: &MangaDb) {
        let returns = std::mem::take(&mut self.detail_return);
        let is_private = |m: &MangaItem| m.is_private || db.get_manga_by_id(m.id).ok().flatten().is_some_and(|f| f.is_private);
        let private_places: Vec<usize> = returns.iter().filter(|(_, m)| is_private(m)).map(|(i, _)| *i).collect();
        let mut kept_before = Vec::with_capacity(self.back_stack.len());
        let mut kept = 0usize;
        let mut index = 0usize;
        self.back_stack.retain(|(s, _)| {
            let keep = !matches!(s, Screen::PrivateLibrary)
                && !(drop_all_title_pages && matches!(s, Screen::MangaDetail))
                && !private_places.contains(&index);
            kept_before.push(if keep { Some(kept) } else { None });
            kept += usize::from(keep);
            index += 1;
            keep
        });
        self.detail_return = returns
            .into_iter()
            .filter(|(_, m)| !is_private(m))
            .filter_map(|(i, m)| kept_before.get(i).copied().flatten().map(|n| (n, m)))
            .collect();
    }

    fn apply_toggle_detail_private(&mut self, db: &MangaDb) {
        let Some(m) = self.detail_manga.as_mut() else { return };
        let next_private = !(m.in_library && m.is_private);
        if db.set_manga_private(m.id, true, next_private).is_ok() {
            m.in_library = true;
            m.is_private = next_private;
            self.reload_library(db);
            self.reload_history(db, self.kind());
            self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
            self.updates_generation += 1;
            self.private_count = db.count_private_library(self.kind());
            if self.private_unlocked {
                self.reload_private_library(db);
            }
            self.refresh_secure_screen();
            self.toast(if next_private {
                "Moved to the private library. It stays out of your history"
            } else {
                "Moved back to your library"
            });
        }
    }

    pub fn refresh_detail_manga(&mut self) {
        let Some(m) = self.detail_manga.as_ref() else { return };
        let sid = m.source_id;
        let url = m.url.clone();
        let title = m.title.clone();
        self.detail_loading = true;
        self.detail_error = None;
        self.cmds.push(AppCmd::FetchMangaDetails { source_id: sid, manga_url: url.clone(), manga_title: title.clone() });
        self.cmds.push(AppCmd::FetchChapters { source_id: sid, manga_url: url, manga_title: title, background: false });
        self.toast(self.tr("Refreshing details & chapters..."));
    }

    /// With 18+ off, an adult source still shows when the library reads from it.
    fn source_shown_for_age(&self, s: &SourceInfo) -> bool {
        // The extension list's rating wins over the extension's own label when it is known.
        let adult = match self.repo_extensions.iter().find(|e| e.pkg == s.pkg_name && !s.pkg_name.is_empty()) {
            Some(e) => e.nsfw != 0,
            None => s.is_nsfw && !self.settings.all_ages_pkgs.contains(&s.pkg_name),
        };
        self.settings.show_nsfw_sources || !adult || self.library.iter().any(|m| m.source_id == s.id)
    }

    pub fn filtered_sources(&self) -> Vec<SourceInfo> {
        self.filtered_sources_of(self.kind())
    }

    /// The sites shown for side `kind` (0 manga, 1 anime), after the language, age and search
    /// filters.
    pub fn filtered_sources_of(&self, kind: i32) -> Vec<SourceInfo> {
        let q = self.source_query.trim().to_ascii_lowercase();
        let mut out: Vec<SourceInfo> = self
            .sources
            .iter()
            .filter(|s| self.source_shown_for_age(s))
            .filter(|s| s.kind == kind)
            .filter(|s| {
                if !(s.is_local || is_torrentio_source(s.id) || self.lang_ok(&s.lang)) {
                    return false;
                }
                if !q.is_empty() {
                    return s.name.to_ascii_lowercase().contains(&q)
                        || s.lang.to_ascii_lowercase().contains(&q)
                        || s.base_url.to_ascii_lowercase().contains(&q);
                }
                true
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            let rank = |s: &SourceInfo| -> u8 {
                if s.is_local {
                    0
                } else if s.lang.eq_ignore_ascii_case("en") {
                    1
                } else if s.lang.eq_ignore_ascii_case("all") {
                    2
                } else {
                    3
                }
            };
            rank(a).cmp(&rank(b)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        out
    }

    /// Whether `ext` is a converted desktop/iOS module package (`.wasm` or `.js`).
    pub fn is_converted_ext(ext: &RepoExtension) -> bool {
        let path = ext.apk.split(['?', '#']).next().unwrap_or(&ext.apk).to_ascii_lowercase();
        path.ends_with(".wasm") || path.ends_with(".wasm.gz") || path.ends_with(".js") || path.ends_with(".js.gz")
    }

    /// Whether `ext` can be installed on this platform (or has an empty filename in unit fixtures).
    pub fn is_compatible_ext(&self, ext: &RepoExtension) -> bool {
        if ext.apk.trim().is_empty() {
            return true;
        }
        Self::is_converted_ext(ext) == self.converted_extensions
    }

    /// Merges extensions from multiple repos (e.g. Keiyoushi + Yuzono) by package name.
    /// When a platform runs converted modules (`.wasm`/`.js`), a converted entry always beats an `.apk`
    /// entry so adding a Mihon/Aniyomi repo alongside the converted list never hides installable
    /// extensions; otherwise `.apk` beats converted modules.
    pub fn merge_repo_extensions(&mut self, incoming: Vec<RepoExtension>) {
        let had_updates = !self.extension_updates().is_empty();
        let wants_converted = self.converted_extensions;
        let is_converted = |e: &RepoExtension| Self::is_converted_ext(e);
        let mut by_pkg: HashMap<String, RepoExtension> = self
            .repo_extensions
            .drain(..)
            .map(|e| (e.pkg.clone(), e))
            .collect();
        for ext in incoming {
            let ext_ok = is_converted(&ext) == wants_converted;
            let keep_old = match by_pkg.get(&ext.pkg) {
                Some(old) => {
                    let old_ok = is_converted(old) == wants_converted;
                    (old_ok && !ext_ok) || (old_ok == ext_ok && old.code > ext.code)
                }
                None => false,
            };
            if !keep_old {
                by_pkg.insert(ext.pkg.clone(), ext);
            }
        }
        self.repo_extensions = by_pkg.into_values().collect();
        self.sync_installed_flags();
        self.note_banner_appeared(had_updates);
    }

    /// The "updates ready" row just came into a page that was showing: it moves the rows under
    /// the pointer, so taps on it wait a moment (see `EXT_BANNER_SETTLE`).
    fn note_banner_appeared(&mut self, had_updates: bool) {
        if !had_updates && !self.extension_updates().is_empty() {
            self.ext_banner_since = Some(Instant::now());
        }
    }

    /// The versions of the extensions really loaded: the page's Installed marks follow them.
    pub fn on_installed_versions(&mut self, versions: HashMap<String, i64>) {
        let had_updates = !self.extension_updates().is_empty();
        self.installed_versions = Some(versions);
        self.sync_installed_flags();
        self.note_banner_appeared(had_updates);
    }

    /// Installed converted module checksums, read and cached by the host outside drawing.
    pub fn on_installed_checksums(&mut self, checksums: HashMap<String, String>) {
        let had_updates = !self.extension_updates().is_empty();
        self.installed_checksums = checksums;
        self.sync_installed_flags();
        self.note_banner_appeared(had_updates);
    }

    /// The computer reads each installed file's own version name: kept for the rows.
    pub fn on_installed_version_names(&mut self, names: HashMap<String, String>) {
        for e in &mut self.repo_extensions {
            e.installed_version = names.get(&e.pkg).cloned().unwrap_or_default();
        }
        self.installed_version_names = names;
    }

    pub fn sync_installed_flags(&mut self) {
        // The page lists installed extensions from the lists' entries; with no list loaded (no network)
        // each installed one stands in for its own entry, so it can still be opened, set up or removed.
        // A stand-in has no list address and no file to fetch; it goes when its extension does or when
        // the real entry comes.
        let have_sources: HashSet<String> = self.sources.iter().filter(|s| !s.is_local && !s.pkg_name.is_empty()).map(|s| s.pkg_name.clone()).collect();
        self.repo_extensions.retain(|e| !e.stand_in || have_sources.contains(&e.pkg));
        for src in self.sources.iter().filter(|s| !s.is_local && !s.pkg_name.is_empty()) {
            if self.repo_extensions.iter().any(|e| e.pkg == src.pkg_name) {
                continue;
            }
            self.repo_extensions.push(RepoExtension {
                name: src.name.clone(),
                pkg: src.pkg_name.clone(),
                lang: src.lang.clone(),
                version: self.installed_version_names.get(&src.pkg_name).cloned().unwrap_or_default(),
                nsfw: i32::from(src.is_nsfw && !self.settings.all_ages_pkgs.contains(&src.pkg_name)),
                installed_code: 1,
                source_ids: vec![src.id],
                kind: src.kind,
                stand_in: true,
                ..Default::default()
            });
        }
        let installed_pkgs: HashSet<&str> = self.sources.iter().map(|s| s.pkg_name.as_str()).collect();
        let installed_sids: HashSet<i64> = self.sources.iter().map(|s| s.id).collect();
        let real = self.installed_versions.as_ref();
        for ext in &mut self.repo_extensions {
            ext.installed_sha256 = self.installed_checksums.get(&ext.pkg).cloned();
            ext.installed_version = self.installed_version_names.get(&ext.pkg).cloned().unwrap_or_default();
            let pkg_match = installed_pkgs.contains(ext.pkg.as_str());
            let sid_match = !ext.source_ids.is_empty() && ext.source_ids.iter().any(|id| installed_sids.contains(id));
            if let Some(v) = real {
                // Reality wins: an extension removed or changed outside the app is noticed here.
                if let Some(&c) = v.get(&ext.pkg) {
                    ext.installed_code = c;
                } else if sid_match {
                    ext.installed_code = ext.installed_code.max(ext.code.max(1));
                } else {
                    ext.installed_code = 0;
                }
            } else if (pkg_match || sid_match) && ext.installed_code == 0 {
                ext.installed_code = ext.code.max(1);
            }
        }
        self.remember_list_ratings();
    }

    /// Installed extensions that call themselves 18+ while the extension list rates them for
    /// all ages (MangaDex does): kept in the settings, so they stay shown before the list
    /// is fetched again.
    fn remember_list_ratings(&mut self) {
        let mut all_ages = self.settings.all_ages_pkgs.clone();
        for e in &self.repo_extensions {
            // A stand-in row (no list address, no file) says nothing about the list's verdict.
            if e.stand_in {
                continue;
            }
            let flagged = self.sources.iter().any(|s| s.pkg_name == e.pkg && s.is_nsfw);
            all_ages.retain(|p| *p != e.pkg);
            if flagged && e.nsfw == 0 {
                all_ages.push(e.pkg.clone());
            }
        }
        all_ages.sort();
        if all_ages != self.settings.all_ages_pkgs {
            self.settings.all_ages_pkgs = all_ages;
            self.settings_unsaved = true;
        }
    }

    /// Saves the settings if something the app worked out on its own changed them.
    pub fn save_settings_if_changed(&mut self, db: &MangaDb) {
        if std::mem::take(&mut self.settings_unsaved) {
            let _ = db.save_settings(&self.settings);
        }
    }

    /// Returns how many Library manga need this uninstalled extension (matched by exact 64-bit source_id).
    pub fn needed_manga_count(&self, ext: &RepoExtension) -> usize {
        self.need_index().count(ext)
    }

    /// Installed sources and library manga per source, built once so a whole
    /// extension list can be counted without rescanning the library per row.
    fn need_index(&self) -> NeedIndex {
        let mut per_source: HashMap<i64, usize> = HashMap::new();
        for m in &self.library {
            *per_source.entry(m.source_id).or_default() += 1;
        }
        NeedIndex { installed: self.sources.iter().map(|s| s.id).collect(), per_source }
    }

    /// All uninstalled extensions from configured repos needed by Library manga, sorted by manga count desc.
    pub fn missing_extensions(&self) -> Vec<(RepoExtension, usize)> {
        let idx = self.need_index();
        let mut out: Vec<(RepoExtension, usize)> = self
            .repo_extensions
            .iter()
            .filter(|e| e.kind == self.kind() && self.is_compatible_ext(e))
            .filter_map(|e| {
                let cnt = idx.count(e);
                (cnt > 0).then(|| (e.clone(), cnt))
            })
            .collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase())));
        out
    }

    /// Distinct library sources on the active side that are neither installed nor available in any
    /// loaded compatible repo list: `(source_id, known_name, library_title_count)` sorted by count
    /// descending, then name.
    pub fn unmatched_library_sources(&self) -> Vec<(i64, String, usize)> {
        let installed: HashSet<i64> = self.sources.iter().map(|s| s.id).collect();
        let kind = self.kind();
        let covered: HashSet<i64> = self
            .repo_extensions
            .iter()
            .filter(|e| e.kind == kind && self.is_compatible_ext(e))
            .flat_map(|e| e.source_ids.iter().copied())
            .collect();
        let mut counts: HashMap<i64, usize> = HashMap::new();
        for m in &self.library {
            if m.source_id != 0
                && m.source_id != LOCAL_SOURCE_ID
                && !is_torrentio_source(m.source_id)
                && !installed.contains(&m.source_id)
                && !covered.contains(&m.source_id)
            {
                *counts.entry(m.source_id).or_default() += 1;
            }
        }
        let mut out: Vec<(i64, String, usize)> = counts
            .into_iter()
            .map(|(sid, cnt)| {
                let name = self.backup_source_names.get(&sid).cloned().unwrap_or_default();
                (sid, name, cnt)
            })
            .collect();
        out.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
                .then_with(|| a.0.cmp(&b.0))
        });
        out
    }

    pub fn extension_apk_url(ext: &RepoExtension) -> String {
        if ext.apk.starts_with("http://") || ext.apk.starts_with("https://") {
            ext.apk.clone()
        } else {
            format!("{}/apk/{}", ext.repo_base_url.trim_end_matches('/'), ext.apk)
        }
    }

    pub fn install_all_missing_extensions(&mut self) {
        let missing = self.missing_extensions();
        if missing.is_empty() {
            self.toast(self.tr("All installed"));
            return;
        }
        let n = missing.len();
        for (ext, _) in missing {
            if self.begin_install(&ext) {
                let apk_url = Self::extension_apk_url(&ext);
                self.cmds.push(AppCmd::InstallExtension { apk_url, pkg_name: ext.pkg });
            }
        }
        self.toast(self.tr("Installing {n} missing extensions...").replace("{n}", &n.to_string()));
    }

    pub fn filtered_repo_extensions(&self) -> Vec<RepoExtension> {
        self.filtered_repo_extensions_counted().into_iter().map(|(e, _)| e).collect()
    }

    fn ext_view_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&self.ext_query, &self.ext_lang_filter, &self.settings.source_langs, self.settings.show_nsfw_sources, self.kind(), self.glass_page(), self.big_on()).hash(&mut h);
        for e in &self.repo_extensions {
            (&e.pkg, e.code, e.installed_code, &e.unpacked_sha256, &e.installed_sha256).hash(&mut h);
        }
        for s in &self.sources {
            s.id.hash(&mut h);
        }
        for m in &self.library {
            m.source_id.hash(&mut h);
        }
        h.finish()
    }

    pub(crate) fn extensions_view_cached(&self) -> std::sync::Arc<Vec<(RepoExtension, usize)>> {
        let key = self.ext_view_key();
        if let Some((k, list)) = &self.ext_view_cache {
            if *k == key {
                return list.clone();
            }
        }
        std::sync::Arc::new(self.filtered_repo_extensions_counted())
    }

    /// The extensions list as shown, with each one's "needed for N manga" count,
    /// kept between frames and rebuilt only when what it depends on changes.
    pub fn extensions_view(&mut self) -> std::sync::Arc<Vec<(RepoExtension, usize)>> {
        let key = self.ext_view_key();
        if let Some((k, list)) = &self.ext_view_cache {
            if *k == key {
                return list.clone();
            }
        }
        let list = std::sync::Arc::new(self.filtered_repo_extensions_counted());
        self.ext_view_cache = Some((key, list.clone()));
        list
    }

    fn ext_meta_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.ext_view_key().hash(&mut h);
        (self.width.to_bits(), self.density.to_bits(), self.desktop, self.side_frame().to_bits(), self.repos.len()).hash(&mut h);
        for r in &self.repos {
            r.url.hash(&mut h);
        }
        h.finish()
    }

    /// Cached Extensions-screen summary, banners, group counts, and filtered list so scrolling is O(visible rows).
    pub fn ext_meta_cached(&mut self) -> std::sync::Arc<ExtMetaSnap> {
        let key = self.ext_meta_key();
        if let Some((k, snap)) = &self.ext_meta_cache {
            if *k == key {
                return snap.clone();
            }
        }
        let filtered = self.extensions_view();
        let updates = self.extension_updates();
        let missing = self.missing_extensions();
        let top_rows = self.ext_top_rows();
        let group_counts = Self::ext_group_counts(&filtered);
        let manage_y = self.ext_manage_row_y(filtered.len());
        let list_start = top_rows.last().map_or(0.0, |(y, h, _)| y + h);
        let empty_reason = if filtered.is_empty() { self.ext_empty_reason() } else { None };
        let kind = self.kind();
        let kind_count = self.repo_extensions.iter().filter(|e| e.kind == kind).count();
        let installed_count = self.repo_extensions.iter().filter(|e| e.kind == kind && e.installed_code > 0).count();
        let snap = std::sync::Arc::new(ExtMetaSnap {
            filtered,
            updates,
            missing,
            top_rows,
            group_counts,
            empty_reason,
            manage_y,
            list_start,
            kind_count,
            installed_count,
        });
        self.ext_meta_cache = Some((key, snap.clone()));
        snap
    }

    pub fn filtered_repo_extensions_counted(&self) -> Vec<(RepoExtension, usize)> {
        let q = self.ext_query.trim().to_ascii_lowercase();
        // The glass page has no chips: it shows what the language choice and the library call for.
        let lang = if self.glass_page() { "LANG" } else { self.ext_lang_filter.as_str() };
        let idx = self.need_index();
        let mut out: Vec<(RepoExtension, usize)> = self
            .repo_extensions
            .iter()
            // Filter to the active Manga or Anime tab (both in normal and big-screen mode).
            .filter(|e| e.kind == self.kind())
            .filter(|e| self.settings.show_nsfw_sources || e.nsfw == 0 || idx.count(e) > 0)
            // A search looks through everything; the chips only narrow the plain list.
            .filter(|e| !q.is_empty() || match lang {
                "NEED" => idx.count(e) > 0,
                "ALL" => true,
                "INST" => e.installed_code > 0,
                // What is installed is always there, whatever its language: the page counts it.
                // A source that covers many languages covers the ticked ones too.
                "LANG" => self.lang_ok(&e.lang) || e.lang.eq_ignore_ascii_case("all") || idx.count(e) > 0 || e.installed_code > 0,
                other => e.lang.eq_ignore_ascii_case(other),
            })
            .filter(|e| {
                q.is_empty()
                    || e.name.to_ascii_lowercase().contains(&q)
                    || e.pkg.to_ascii_lowercase().contains(&q)
                    || e.lang.to_ascii_lowercase().contains(&q)
            })
            .map(|e| (e.clone(), idx.count(e)))
            .collect();
        // Updates first, then extensions your library needs, then installed, then by name.
        let has_update = |e: &RepoExtension| e.has_update();
        out.sort_by(|(a, a_need), (b, b_need)| {
            has_update(b)
                .cmp(&has_update(a))
                .then_with(|| (*b_need > 0).cmp(&(*a_need > 0)))
                .then_with(|| b_need.cmp(a_need))
                .then_with(|| (b.installed_code > 0).cmp(&(a.installed_code > 0)))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        if self.glass_page() {
            // Installed, then needed by the library, then the rest (each keeps the order above).
            out.sort_by_key(|(e, n)| Self::ext_group_of(e, *n));
        }
        out
    }

    /// Groups current library manga by source for **Browse → MIGRATE** (1:1 Mihon).
    pub fn migrate_sources(&self) -> Vec<MigrateSourceSummary> {
        let mut counts: HashMap<i64, usize> = HashMap::new();
        for m in &self.library {
            *counts.entry(m.source_id).or_insert(0) += 1;
        }
        let mut out: Vec<MigrateSourceSummary> = counts
            .into_iter()
            .map(|(sid, cnt)| {
                let installed = self.has_installed_source(sid);
                MigrateSourceSummary {
                    source_id: sid,
                    name: self.source_display_name(sid),
                    manga_count: cnt,
                    is_installed: installed,
                }
            })
            .collect();
        out.sort_by(|a, b| a.is_installed.cmp(&b.is_installed).then_with(|| b.manga_count.cmp(&a.manga_count)).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// Top of the "Migrate N sources" bar on the Migrate tab.
    pub fn migrate_source_mangas(&self) -> Vec<MangaItem> {
        let mut out: Vec<MangaItem> = self
            .library
            .iter()
            .filter(|m| m.source_id == self.migrate_source_id)
            .cloned()
            .collect();
        out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        out
    }

    // --- Inline live search bar (zero modal popups!) ---

    /// Opens the box with the keyboard up, ready to type.
    pub fn open_inline_search(&mut self, initial: String, hint: &str) {
        self.show_inline_search(initial, hint, true);
    }

    /// Shows the box over the top bar; `focus` raises the keyboard into it.
    fn show_inline_search(&mut self, initial: String, hint: &str, focus: bool) {
        if self.big_on() && self.screen == Screen::SourceBrowse {
            return;
        }
        let d = self.density;
        let growing = self.begin_search_motion(focus);
        self.search_active = true;
        self.search_text = initial.clone();
        // A phone's box is placed on the screen, so it needs the rail's shift; a computer's
        // window adds its side panel itself.
        let shift = if self.desktop { 0.0 } else { self.frame_shift() };
        let (top_px, height_px, left_px, right_px) = match (self.search_field_rect(), self.search_clear_rect()) {
            // The Search page's pill: the box sits between its magnifier and its cross.
            (Some(f), Some(c)) => ((f.y).round() as i32, f.h.round() as i32, (f.x + 46.0 * d + shift).round() as i32, (self.width - c.x).round() as i32),
            _ => (
                (self.top_ins + 4.0 * d).round() as i32,
                (46.0 * d).round() as i32,
                // Modern: between Back's round button and the cross (each 44 dp, 16 from the edge).
                (self.content_left() + shift + if self.modern() { 72.0 } else { 48.0 } * d).round() as i32,
                (if self.modern() { 72.0 } else { 48.0 } * d + self.col_inset()).round() as i32,
            ),
        };
        let cmd = AppCmd::ShowInlineSearch { show: true, focus, initial, hint: hint.to_string(), top_px, height_px, left_px, right_px };
        if growing && self.animate_ui() && !self.motion.reduced {
            self.search_wait = Some(cmd);
        } else {
            self.search_wait = None;
            self.cmds.push(cmd);
        }
        // Big-screen mode: a box a controller opened on a kept page (Extensions, Find a
        // language, Find a model) gets the on-screen keyboard, as the big Search does.
        if self.big_on() && focus && self.screen != Screen::GlobalSearch && self.big.last_input == BigInput::Pad && !self.big.from_key && self.big.keyboard.is_none() {
            self.big_open_keyboard(KeyboardFor::Search);
        }
    }

    /// The search applied to the screen showing now, and the box's hint
    /// there; None where the screen has no search box.
    fn screen_search(&self) -> Option<(String, &'static str)> {
        match self.screen {
            Screen::Main(MainTab::Library) if self.private_chip => Some((self.library_query.clone(), self.tr("Search private library..."))),
            Screen::Main(MainTab::Library) => Some((self.library_query.clone(), self.tr("Search library..."))),
            Screen::PrivateLibrary => None,
            Screen::Main(MainTab::Updates) if self.glass_page() => Some((self.updates_query.clone(), self.tr("Search updates..."))),
            Screen::Main(MainTab::History) if self.glass_page() => Some((self.history_query.clone(), self.tr("Search history..."))),
            Screen::Main(MainTab::Browse) if self.browse_subtab == BrowseSubTab::Extensions => {
                Some((self.ext_query.clone(), self.tr("Search extensions...")))
            }
            Screen::SourceBrowse => {
                let q = if self.browse_feed == BrowseFeed::Search { self.browse_query.clone() } else { String::new() };
                Some((q, self.tr("Search source...")))
            }
            Screen::GlobalSearch => Some((self.global_query.clone(), self.tr("Search all sources..."))),
            Screen::MigrateSearch => Some((self.migrate_query.clone(), self.tr("Search migration target..."))),
            Screen::Languages => Some((self.lang_query.clone(), "Find a language...")),
            Screen::TranslateModels => Some((self.translate_model_query.clone(), "Find a model...")),
            _ => None,
        }
    }

    /// After moving to a screen: the box shows (keyboard down) while that
    /// screen has a search applied, so nothing is ever filtered out of sight.
    /// The search pages always keep theirs.
    pub fn sync_inline_search(&mut self) {
        if self.big_on() && self.screen == Screen::GlobalSearch {
            // Big-screen Search lays its own box and keeps it (see `big_search.rs`).
            return self.big_search_sync_inline();
        }
        if self.big_on() && self.screen == Screen::SourceBrowse {
            // A site's page in big-screen mode shows the searched words on a line of its own.
            return self.close_inline_search();
        }
        let always = matches!(self.screen, Screen::GlobalSearch | Screen::MigrateSearch);
        match self.screen_search() {
            Some((q, hint)) if always || !q.trim().is_empty() => self.show_inline_search(q, hint, false),
            _ => self.close_inline_search(),
        }
    }

    /// The box's back arrow, or the phone's Back while it shows: clears this
    /// screen's search and closes the box. On the search pages it leaves the page.
    fn dismiss_inline_search(&mut self, db: &MangaDb) {
        match self.screen {
            Screen::GlobalSearch | Screen::MigrateSearch => {
                self.close_inline_search();
                self.handle_back(db);
            }
            Screen::SourceBrowse if self.source_opened_from_all_results() || self.source_opened_from_title() => {
                // Straight back to the results (or the title page) it was opened from, as they
                // were left.
                self.close_inline_search();
                self.handle_back(db);
            }
            Screen::SourceBrowse => {
                self.search_shrink = true;
                self.close_inline_search();
                if self.browse_feed == BrowseFeed::Search {
                    self.set_browse_feed(BrowseFeed::Popular, String::new());
                }
                self.browse_query.clear();
            }
            Screen::Main(MainTab::Library) if self.back_stack.last().is_some_and(|(s, _)| *s == Screen::MangaDetail) => {
                // The Library search was begun from a title's tag or author: back to that title.
                self.on_inline_search_changed(String::new());
                self.close_inline_search();
                self.handle_back(db);
            }
            _ => {
                self.on_inline_search_changed(String::new());
                self.search_shrink = true;
                self.close_inline_search();
            }
        }
    }

    /// A source page that sits right on top of the all-sources results and still shows their
    /// words: its search was applied from there, not typed here.
    fn source_opened_from_all_results(&self) -> bool {
        self.screen == Screen::SourceBrowse
            && self.back_stack.last().is_some_and(|(s, _)| *s == Screen::GlobalSearch)
            && self.browse_feed == BrowseFeed::Search
            && !self.browse_query.trim().is_empty()
            && self.browse_query.trim() == self.global_query.trim()
    }

    /// A source page that sits right on top of a title page, showing a search made from one of
    /// the title's tags or its author.
    fn source_opened_from_title(&self) -> bool {
        self.screen == Screen::SourceBrowse
            && self.back_stack.last().is_some_and(|(s, _)| *s == Screen::MangaDetail)
            && self.browse_feed == BrowseFeed::Search
            && !self.browse_query.trim().is_empty()
    }

    /// Starts the field's growth out of the search button the finger just tapped (a tap that
    /// opens the box); any other way in (a page that arrives with its search applied) has the
    /// field whole at once.
    fn begin_search_motion(&mut self, tapped: bool) -> bool {
        if !self.animate_ui() {
            let m = &mut self.motion.search;
            (m.x, m.v, m.to) = (1.0, 0.0, 1.0);
            return false;
        }
        if self.search_active || self.inline_field_rect().is_none() {
            return false;
        }
        let at = (self.touch.start_x, self.touch.start_y);
        let from = if tapped { self.header_rects().boxes.iter().take(self.header_rects().n_boxes).find(|b| b.contains(at.0, at.1)).copied() } else { None };
        let m = &mut self.motion.search;
        match from {
            Some(b) => {
                self.search_from = Some(b);
                (m.x, m.v, m.to) = (0.0, 0.0, 0.0);
                true
            }
            None => {
                (m.x, m.v, m.to) = (1.0, 0.0, 1.0);
                false
            }
        }
    }

    pub fn close_inline_search(&mut self) {
        // The on-screen keyboard that was typing into the box goes with it (the big Search page
        // manages its own).
        if self.big_on() && self.screen != Screen::GlobalSearch && self.big.keyboard.as_ref().is_some_and(|k| k.for_ == KeyboardFor::Search) {
            self.big_close_keyboard();
        }
        if !std::mem::take(&mut self.search_shrink) {
            // Left with the page, not by Back: no field shrinking over another page's header.
            let m = &mut self.motion.search;
            (m.x, m.v, m.to) = (0.0, 0.0, 0.0);
        }
        self.search_wait = None;
        if self.search_active {
            self.search_active = false;
            self.cmds.push(AppCmd::ShowInlineSearch {
                show: false,
                focus: false,
                initial: String::new(),
                hint: String::new(),
                top_px: 0,
                height_px: 0,
                left_px: 0,
                right_px: 0,
            });
        }
    }

    pub fn on_inline_search_changed(&mut self, text: String) {
        self.search_text = text.clone();
        match self.screen {
            Screen::Languages => {
                self.lang_query = text;
                self.scroll_y = 0.0;
            }
            Screen::TranslateModels => {
                self.translate_model_query = text;
                self.scroll_y = 0.0;
            }
            Screen::Main(MainTab::Library) => {
                self.library_query = text;
                self.scroll_y = 0.0;
            }
            Screen::Main(MainTab::Updates) if self.glass_page() => {
                self.updates_query = text;
                self.scroll_y = 0.0;
            }
            Screen::Main(MainTab::History) if self.glass_page() => {
                self.history_query = text;
                self.scroll_y = 0.0;
            }
            Screen::Main(MainTab::Browse) => match self.browse_subtab {
                BrowseSubTab::Sources => {
                    self.source_query = text;
                    self.scroll_y = 0.0;
                }
                BrowseSubTab::Extensions => {
                    self.ext_query = text;
                    self.scroll_y = 0.0;
                }
                BrowseSubTab::Migrate => {}
            },
            Screen::SourceBrowse => {
                self.browse_query = text;
            }
            Screen::GlobalSearch => {
                self.global_query = text;
            }
            Screen::MigrateSearch => {
                self.migrate_query = text;
            }
            _ => {}
        }
    }

    pub fn on_inline_search_submit(&mut self, text: String) {
        let q = text.trim().to_string();
        self.on_inline_search_changed(q.clone());
        let before = self.screen.clone();
        self.submit_search(q);
        if self.screen == before {
            self.sync_inline_search();
        }
    }

    fn submit_search(&mut self, q: String) {
        match self.screen {
            Screen::Main(MainTab::Browse) if self.browse_subtab == BrowseSubTab::Sources => {
                if !q.is_empty() {
                    self.start_global_search(q);
                }
            }
            Screen::SourceBrowse => {
                if !q.is_empty() {
                    self.set_browse_feed(BrowseFeed::Search, q);
                } else {
                    self.set_browse_feed(BrowseFeed::Popular, String::new());
                }
            }
            Screen::GlobalSearch => {
                // Big-screen Search puts the keyboard away and sends a site's search to its grid.
                if self.big_search_submit(&q) {
                    return;
                }
                if !q.is_empty() {
                    self.start_global_search(q);
                }
            }
            Screen::MigrateSearch => {
                if !q.is_empty() {
                    self.run_migrate_search(q);
                }
            }
            _ => {}
        }
    }

    /// Returns all installed sources matching NSFW + language filters (ignoring `source_query`),
    /// so Global Search & Migrate Search show ALL installed extensions without an artificial cap.
    pub fn all_searchable_sources(&self) -> Vec<SourceInfo> {
        let mut out = self.all_searchable_sources_any_lang();
        out.retain(|s| s.is_local || is_torrentio_source(s.id) || self.lang_ok(&s.lang));
        out
    }

    /// Installed sources of this kind in every language, best first.
    pub fn all_searchable_sources_any_lang(&self) -> Vec<SourceInfo> {
        let kind_filter: Option<i32> = if self.big_on() && self.screen == Screen::GlobalSearch && self.big.search.site.is_none() {
            match self.big.search.kind {
                big_search::BigSearchKind::All => None,
                big_search::BigSearchKind::Manga => Some(0),
                big_search::BigSearchKind::Anime => Some(1),
            }
        } else {
            Some(self.kind())
        };
        let mut out: Vec<SourceInfo> = self
            .sources
            .iter()
            .filter(|s| self.source_shown_for_age(s))
            .filter(|s| kind_filter.is_none_or(|k| s.kind == k))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            let rank = |s: &SourceInfo| -> u8 {
                if s.is_local {
                    0
                } else if s.lang.eq_ignore_ascii_case("en") {
                    1
                } else if s.lang.eq_ignore_ascii_case("all") {
                    2
                } else {
                    3
                }
            };
            rank(a).cmp(&rank(b)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        out
    }

    pub fn copy_text(&mut self, label: &str, text: &str) {
        let clean = text.trim();
        if clean.is_empty() {
            return;
        }
        self.cmds.push(AppCmd::CopyToClipboard {
            label: label.to_string(),
            text: clean.to_string(),
        });
        self.toast(self.tr("Copied {label}").replace("{label}", &label));
    }

    pub fn open_detail_select_text(&mut self) {
        let Some(m) = self.detail_manga.as_ref() else { return };
        let mut body = String::new();
        body.push_str(&m.title);
        let author = shown_author(&m.author);
        if !author.is_empty() {
            body.push_str("\n\nAuthor: ");
            body.push_str(author);
        }
        if !m.artist.trim().is_empty() && m.artist.trim() != author {
            body.push_str("\nArtist: ");
            body.push_str(m.artist.trim());
        }
        body.push_str("\nSource: ");
        body.push_str(&self.source_display_name(m.source_id));
        if !m.genre.trim().is_empty() {
            body.push_str("\nGenres: ");
            body.push_str(m.genre.trim());
        }
        if !m.description.trim().is_empty() {
            body.push_str("\n\n");
            body.push_str(m.description.trim());
        }
        self.cmds.push(AppCmd::ShowSelectableText {
            title: self.tr("Select & Copy Text").into(),
            body,
        });
    }

    pub fn detail_is_two_pane(&self) -> bool {
        self.is_unfolded_wide()
    }

    pub fn detail_left_pane_w(&self) -> f32 {
        (self.width * 0.42).clamp(320.0 * self.density, 440.0 * self.density)
    }

    pub fn deduped_detail_chapters(&self) -> Vec<ChapterItem> {
        if !self.settings.dedup_chapters {
            return self.detail_chapters.clone();
        }
        deduplicate_chapters(&self.detail_chapters)
    }

    pub fn visible_detail_chapters(&self) -> Vec<ChapterItem> {
        let base = self.deduped_detail_chapters();
        let mut list: Vec<ChapterItem> = base
            .into_iter()
            .filter(|c| !self.detail_unread_only || !c.read)
            .collect();
        if self.detail_chapters_asc {
            list.reverse();
        }
        list
    }

    /// Round-robin interleaves library updates across different sources so `updatePool`
    /// updates up to 6 distinct websites in parallel while respecting per-source rate limits.
    /// Height of the "Updating library" strip on the Updates screen.
    pub fn updates_banner_h(&self) -> f32 {
        if self.glass_page() || self.updates.is_empty() {
            // The pill says how far the check is, and a failure is a line in the page.
            0.0
        } else {
            // Classic's strip is always there while the list has rows: it says how far a check
            // is, what failed, or when the last one ran, in the same place.
            52.0 * self.density
        }
    }

    /// Starts checking every library manga for new chapters (none if one is
    /// already running). Returns how many manga were queued.
    pub fn queue_library_sync(&mut self) -> usize {
        if self.lib_sync.is_some() {
            return 0;
        }
        let anime = self.kind() == 1;
        self.queue_sync_of(self.visible_library(), anime)
    }

    /// Starts checking `items` for new chapters, minus what the skip settings leave out.
    pub(crate) fn queue_sync_of(&mut self, items: Vec<MangaItem>, anime: bool) -> usize {
        let installed: HashSet<i64> = self.sources.iter().map(|s| s.id).collect();
        let mut by_source: HashMap<i64, Vec<(String, String)>> = HashMap::new();
        let s = &self.settings;
        let mut skipped = 0usize;
        for m in items {
            if !installed.contains(&m.source_id) {
                continue;
            }
            let skip = (s.update_skip_completed && m.status == 2)
                || (s.update_skip_not_started && !m.has_started)
                || (s.update_skip_unread && m.unread_count > 0);
            if skip {
                skipped += 1;
                continue;
            }
            by_source.entry(m.source_id).or_default().push((m.url, m.title));
        }
        self.lib_sync_skipped = skipped;
        self.update_errors.clear();
        self.ue_open = None;
        self.start_sync(by_source, anime)
    }

    /// Queues these titles (by source, their addresses and titles) for a check, one request per title.
    pub(crate) fn start_sync(&mut self, by_source: HashMap<i64, Vec<(String, String)>>, anime: bool) -> usize {
        let mut queues: Vec<(i64, std::collections::VecDeque<(String, String)>)> = by_source
            .into_iter()
            .map(|(sid, items)| (sid, items.into()))
            .collect();
        let mut count = 0usize;
        let mut pending = HashSet::new();
        loop {
            let mut progressed = false;
            for (sid, q) in &mut queues {
                if let Some((url, title)) = q.pop_front() {
                    pending.insert((*sid, url.clone()));
                    self.cmds.push(AppCmd::FetchChapters { source_id: *sid, manga_url: url, manga_title: title, background: true });
                    count += 1;
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
        if count > 0 {
            // Titles an earlier, stopped check never heard from are not waited for any more.
            self.stopped_pending.clear();
            self.update_stopped = None;
            self.lib_sync = Some(LibrarySync { total: count, pending, anime, ..Default::default() });
            self.cmds.push(AppCmd::LibraryUpdateProgress { done: 0, total: count, title: String::new(), anime });
        }
        count
    }

    /// What to tell the user after pressing update; `n` is what `queue_library_sync` returned.
    pub fn library_sync_message(&self, n: usize) -> String {
        let k = self.lib_sync_skipped;
        let (what, new) = if self.kind() == 1 { ("anime", "episodes") } else { ("manga", "chapters") };
        if n > 0 && k > 0 {
            format!("Checking {n} {what} for new {new} ({k} skipped by your settings)")
        } else if n > 0 {
            format!("Checking {n} {what} for new {new}")
        } else if self.lib_sync.is_some() {
            format!("Already checking for new {new}")
        } else if k > 0 {
            format!("Nothing to check: all {k} {what} are skipped by your settings")
        } else {
            "Install matching extensions to check updates".into()
        }
    }

    /// The check is over (all answered, or stopped): keep what it found, refresh the lists and
    /// tell the host so its notification ends.
    pub(crate) fn finish_library_sync(&mut self, done: LibrarySync, db: &MangaDb) {
        self.finish_library_sync_as(done, db, false);
    }

    /// The check is over; `stopped` when the person ended it, which the card and the notification say.
    pub(crate) fn finish_library_sync_as(&mut self, done: LibrarySync, db: &MangaDb, stopped: bool) {
        self.update_stopped = stopped.then_some((done.done, done.total));
        let no_connection = done.ok == 0 && done.failed == 0 && done.no_conn > 0;
        // Part-way connection loss: those titles were NOT checked, and the run says so and can continue them.
        let partial = done.no_conn > 0 && done.ok + done.failed > 0;
        self.update_errors = done.kept_errors.iter().chain(done.errors.iter()).chain(done.lost.iter().filter(|_| partial)).cloned().collect();
        if !done.retry {
            self.update_run_total = done.total;
        }
        let unreached = self.unreached_count();
        self.auto_update_retry |= done.no_conn > 0;
        if !self.check_writes_elsewhere {
            self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
            self.updates_generation += 1;
        }
        // The side that was checked remembers when, for the note on Updates.
        // Only a check that got to the end counts: a stopped one leaves the earlier time.
        if done.pending.is_empty() && !no_connection && unreached == 0 {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            if done.anime {
                self.settings.last_checked_anime = now;
            } else {
                self.settings.last_checked_manga = now;
            }
            let _ = db.save_settings(&self.settings);
        }
        self.refresh_checked_ms(db);
        if self.check_writes_elsewhere {
            // The lists and Updates are read on the host's thread, after the last answer was saved.
            self.ask_library_read(true);
        } else {
            self.reload_library(db);
            if self.private_unlocked {
                self.reload_private_library(db);
            }
        }
        self.cmds.push(AppCmd::LibraryUpdateDone {
            new_chapters: done.new_chapters,
            updated_manga: done.updated_titles.len(),
            failed: done.failed,
            titles: done.updated_titles,
            anime: done.anime,
            no_connection,
            unreached,
            total: if unreached > 0 { self.update_run_total.max(unreached) } else { done.total },
            stopped,
            checked: done.done,
        });
    }

    /// One manga of the running library update answered.
    fn note_library_sync(
        &mut self,
        source_id: i64,
        manga_url: &str,
        manga_id: i64,
        title: String,
        result: Result<usize, String>,
        db: &MangaDb,
    ) {
        let label = self.source_label(source_id);
        let Some(sync) = self.lib_sync.as_mut() else { return };
        if !sync.pending.remove(&(source_id, manga_url.to_string())) {
            return;
        }
        sync.done += 1;
        match result {
            Ok(n) => {
                sync.ok += 1;
                sync.new_chapters += n;
                if n > 0 && !title.is_empty() {
                    sync.updated_titles.push((title.clone(), n));
                }
            }
            Err(reason) => {
                let reason = if reason.trim().is_empty() { "Unknown error".to_string() } else { reason.trim().to_string() };
                if ErrorCause::classify(&reason) == ErrorCause::NoConnection {
                    // Not this title's fault: said once for the whole run.
                    sync.no_conn += 1;
                    let anime = sync.anime;
                    sync.lost.push(UpdateError { manga_id, source_id, title: title.clone(), source: label, reason, anime });
                } else {
                    sync.failed += 1;
                    let anime = sync.anime;
                    sync.errors.push(UpdateError { manga_id, source_id, title: title.clone(), source: label, reason, anime });
                }
            }
        }
        sync.last_title = title;
        if sync.pending.is_empty() {
            let done = self.lib_sync.take().unwrap_or_default();
            self.finish_library_sync(done, db);
            self.continue_auto_update(db);
        } else {
            self.cmds.push(AppCmd::LibraryUpdateProgress {
                done: sync.done,
                total: sync.total,
                title: sync.last_title.clone(),
                anime: sync.anime,
            });
        }
    }

    pub fn start_global_search(&mut self, query: String) {
        if self.screen != Screen::GlobalSearch {
            // A search begun from elsewhere asks every source again.
            self.search_pinned_only = false;
        }
        self.global_query = query.clone();
        self.global_results.clear();
        self.search_row_offsets.clear();
        if self.screen == Screen::GlobalSearch {
            self.scroll_y = 0.0;
        }
        self.cmds.retain(|c| !matches!(c, AppCmd::FetchGlobalSearch { .. }));
        self.cmds.push(AppCmd::CancelGlobalSearch);
        self.search_missing_global_sources(&query);
        if self.screen != Screen::GlobalSearch {
            self.push_screen(Screen::GlobalSearch);
        } else {
            self.sync_inline_search();
        }
    }

    fn search_missing_global_sources(&mut self, query: &str) {
        let existing: HashSet<i64> = self.global_results.iter().map(|g| g.source_id).collect();
        let mut added = false;
        for src in self.global_search_sources() {
            if existing.contains(&src.id) {
                continue;
            }
            self.global_results.push(SearchGroup::waiting(src.id, format!("{} ({})", src.name, src.lang.to_ascii_uppercase())));
            self.cmds.push(AppCmd::FetchGlobalSearch { source_id: src.id, query: query.to_string() });
            added = true;
        }
        if added {
            ui_search_page::sort_groups(&mut self.global_results);
        }
    }

    /// Names (lowercase) of pinned sources so a pinned site shows all of its active languages.
    pub fn pinned_source_names(&self) -> Vec<String> {
        self.settings
            .pinned_sources
            .iter()
            .filter_map(|id| self.sources.iter().find(|s| s.id == *id))
            .map(|s| s.name.to_lowercase())
            .collect()
    }

    /// The sources the Search page asks: every searchable one, or with the Pinned chip on only
    /// the pinned sites (a pinned site brings its other languages that are shown).
    pub fn global_search_sources(&self) -> Vec<SourceInfo> {
        let mut out = self.all_searchable_sources();
        if self.search_pinned_only {
            let pinned = self.pinned_source_names();
            out.retain(|s| pinned.contains(&s.name.to_lowercase()));
        }
        out
    }

    /// The Pinned (or All sources) chip: keeps any results already fetched/queued for the same
    /// words, and only asks sources that have not been queried yet (never re-searching on toggle).
    pub fn set_search_pinned_only(&mut self, pinned_only: bool) {
        let changed = self.search_pinned_only != pinned_only;
        self.search_pinned_only = pinned_only;
        if !changed {
            return;
        }
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        let q = self.global_query.clone();
        if q.trim().is_empty() {
            return;
        }
        self.search_missing_global_sources(&q);
    }

    pub fn start_migrate_for_manga(&mut self, manga: MangaItem) {
        self.close_inline_search();
        let q = manga.title.clone();
        self.migrate_query = q.clone();
        self.migrate_manga = Some(manga);
        self.migrate_confirm = None;
        self.push_screen(Screen::MigrateSearch);
        self.run_migrate_search(q);
    }

    pub fn run_migrate_search(&mut self, query: String) {
        self.migrate_query = query.clone();
        self.migrate_results.clear();
        self.search_row_offsets.clear();
        self.scroll_y = 0.0;
        let old_sid = self.migrate_manga.as_ref().map(|m| m.source_id).unwrap_or(-1);
        let configured = self.active_migrate_target_ids();
        let targets: Vec<SourceInfo> = if !configured.is_empty() {
            let avail: HashMap<i64, SourceInfo> = self
                .migrate_available_sources()
                .into_iter()
                .filter(|s| s.id != old_sid)
                .map(|s| (s.id, s))
                .collect();
            configured.into_iter().filter_map(|sid| avail.get(&sid).cloned()).collect()
        } else {
            self.all_searchable_sources()
                .into_iter()
                .filter(|s| s.id != old_sid && !is_torrentio_source(s.id))
                .collect()
        };
        if targets.is_empty() {
            return;
        }
        self.cmds.retain(|c| !matches!(c, AppCmd::FetchGlobalSearch { .. }));
        self.cmds.push(AppCmd::CancelGlobalSearch);
        for src in &targets {
            self.migrate_results.push(SearchGroup::waiting(src.id, format!("{} ({})", src.name, src.lang.to_ascii_uppercase())));
            self.cmds.push(AppCmd::FetchGlobalSearch { source_id: src.id, query: query.clone() });
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        let msg: String = msg.into();
        self.toast_msg = self.neutral_words(&msg);
        self.toast_until = Some(Instant::now() + Duration::from_secs(Self::toast_secs(&self.toast_msg)));
        self.toast_action = None;
    }

    /// A message with a button that takes the person where it points. It
    /// stays up longer, so there is time to reach the button.
    pub fn toast_with(&mut self, msg: impl Into<String>, action: ToastAction) {
        self.toast(msg);
        let secs = Self::toast_secs(&self.toast_msg).max(8);
        self.toast_until = Some(Instant::now() + Duration::from_secs(secs));
        self.toast_action = Some(action);
    }

    pub fn toast_action(&self) -> Option<ToastAction> {
        self.active_toast().and(self.toast_action)
    }

    /// The message box and its button, when the message has one. Drawing and
    /// taps both use these.
    pub fn toast_action_rects(&self) -> Option<(Rect, Rect)> {
        self.toast_action()?;
        let d = self.density;
        if self.toast_is_pill() {
            return self.toast_pill_rects().and_then(|(p, a)| a.map(|a| (p, a)));
        }
        let (bh, bw) = (64.0 * d, 96.0 * d);
        let w = self.content_width() - 32.0 * d;
        let x = self.content_left() + 16.0 * d;
        // Modern's phone bar floats over the page: the message sits above it.
        let y = if self.floating_bar() { self.nav_bar_rect().y - 12.0 * d - bh } else { self.height - self.bot_ins - 120.0 * d };
        Some((Rect::new(x, y, w, bh), Rect::new(x + w - bw, y, bw, bh)))
    }

    /// Whether the message is drawn as the glass pill: Modern, for every message (plain colour
    /// with Frosted glass off); and the Message board's Undo on a glass page, as it always was. Everything else
    /// keeps its card.
    pub fn toast_is_pill(&self) -> bool {
        self.active_toast().is_some() && (self.undo_pill_page() || self.modern())
    }

    fn undo_pill_page(&self) -> bool {
        self.glass_page() && matches!(self.toast_action(), Some(ToastAction::UndoHistory | ToastAction::UndoMarkRead))
    }

    /// The pill and its button (when the message has one). The words' widths come from the
    /// drawing (a guess on the first frame); a message that does not fit on one line wraps.
    pub fn toast_pill_rects(&self) -> Option<(Rect, Option<Rect>)> {
        if !self.toast_is_pill() {
            return None;
        }
        let d = self.density;
        let (t, a) = self.message_words_w();
        let (left, width) = if self.undo_pill_page() { (0.0, self.width) } else { (self.content_left(), self.content_width()) };
        let room = (width - 32.0 * d - glass_parts::toast_pill_chrome(a, d)).max(40.0 * d);
        let key = self.message_words_key_now();
        let lines = match self.message_lines.get() {
            (k, n) if k == key => n as usize,
            _ => ((t / room).ceil() as usize).clamp(1, 3),
        };
        Some(glass_parts::toast_pill(left, width, self.toast_bottom(), t.min(room * lines as f32), a, lines, d))
    }

    /// The width the pill leaves for its words.
    pub fn toast_pill_room(&self) -> f32 {
        let d = self.density;
        let (_, a) = self.message_words_w();
        let width = if self.undo_pill_page() { self.width } else { self.content_width() };
        (width - 32.0 * d - glass_parts::toast_pill_chrome(a, d)).max(40.0 * d)
    }

    /// The drawing tells how many lines the words took in the pill.
    pub fn set_message_lines(&self, key: u64, n: usize) {
        self.message_lines.set((key, n.clamp(1, 3) as u8));
    }

    /// The key the pill's measured words are kept under: the message, its button's word and
    /// the size.
    pub fn message_words_key_now(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&self.toast_msg, self.toast_action().map(|a| self.tr(a.label())), self.density.to_bits()).hash(&mut h);
        h.finish()
    }

    /// The drawing side tells how wide the pill's words and its button's word are.
    pub fn set_message_words_w(&self, key: u64, text_w: f32, action_w: f32) {
        self.message_text.set((key, text_w, action_w));
    }

    /// What the pill's words measured, else a guess for the first frame.
    fn message_words_w(&self) -> (f32, f32) {
        let (key, t, a) = self.message_text.get();
        if key == self.message_words_key_now() && t > 0.0 {
            return (t, a);
        }
        let d = self.density;
        let label = self.toast_action().map_or("", |a| self.tr(a.label()));
        (self.toast_msg.chars().count() as f32 * 0.55 * 13.0 * d, label.chars().count() as f32 * 0.6 * 13.0 * d)
    }

    /// Taps on the message's button. Returns true when the touch was its.
    fn toast_touch(&mut self, kind: i32, x: f32, y: f32, db: &MangaDb) -> bool {
        if kind == 0 {
            self.toast_pressed = self.toast_action_rects().is_some_and(|(_, b)| b.contains(x, y));
            return self.toast_pressed;
        }
        if !self.toast_pressed {
            return false;
        }
        if kind == 2 {
            self.toast_pressed = false;
            let action = self.toast_action();
            self.toast_until = None;
            self.toast_msg.clear();
            self.toast_action = None;
            match action {
                Some(ToastAction::TranslateSettings) => {
                    if self.screen != Screen::SettingsSub(SettingsSection::Translation) {
                        self.push_screen(Screen::SettingsSub(SettingsSection::Translation));
                    }
                }
                Some(ToastAction::Addons) => {
                    if self.screen != Screen::Addons {
                        self.open_addons();
                    }
                }
                Some(ToastAction::UndoHistory) => self.undo_history_removal(db),
                Some(ToastAction::UndoMarkRead) => self.undo_mark_read(db),
                Some(ToastAction::AppUpdate) => self.open_app_update_dialog(),
                Some(ToastAction::ExtensionRepos) => self.open_extension_repos(),
                None => {}
            }
        }
        true
    }

    pub fn active_toast(&self) -> Option<&str> {
        if let Some(until) = self.toast_until {
            if Instant::now() < until && !self.toast_msg.is_empty() {
                return Some(&self.toast_msg);
            }
        }
        None
    }

    /// Where the list of a sub-page (Categories, the language and model pickers) starts: 11 dp
    /// under the header row, so its card is 16 under the header's buttons like every other page's
    /// first card. The big-screen mode keeps the header's bottom.
    pub fn subpage_list_top(&self) -> f32 {
        self.header_bottom() + if self.big_on() { 0.0 } else { glass_parts::PAGE_TOP_DP * self.density }
    }

    pub fn header_bottom(&self) -> f32 {
        // The glass phone's tab pages have a one-row header: the switch under it scrolls with
        // the page (see `page_top`).
        self.top_ins + 54.0 * self.density + self.desk_switch_extra()
    }

    /// A computer's Modern header puts the Manga | Anime switch beside the title. When title,
    /// switch and buttons do not fit on the one row, the switch drops to a row of its own
    /// under it (never over the title).
    pub fn desk_switch_wraps(&self) -> bool {
        if !(self.desk_modern_page() && self.shows_media_switch()) || self.ext_has_back() || self.narrow_desk() {
            return false;
        }
        let d = self.density;
        let Screen::Main(tab) = self.screen else { return false };
        let right = self.header_rects().trailing.map_or(self.content_left() + self.content_width() - glass_parts::SIDE_DP * d, |t| t.x);
        let title_w = ((self.tr(tab.label()).chars().count() as f32 * 15.0).max(DESK_TITLE_SLOT_DP) * d).max(self.main_title_widest.1);
        let need = glass_parts::SIDE_DP * d + title_w + glass_parts::HEADER_GAP_DP * d + DESK_SWITCH_W_DP * d + glass_parts::HEADER_GAP_DP * d;
        self.content_left() + need > right
    }

    /// The extra header height while the switch has a row of its own.
    fn desk_switch_extra(&self) -> f32 {
        if self.desk_switch_wraps() { (DESK_WRAP_GAP_DP + glass_parts::SEG_H_DP) * self.density } else { 0.0 }
    }

    /// Modern on a phone: the Manga | Anime switch is a full-width segmented control on a row
    /// of its own under the title row (the boards' tab header). On a computer, and in
    /// Classic, it stays in the title row.
    pub fn media_switch_below(&self) -> bool {
        self.modern() && self.phone_layout() && (!self.use_nav_rail() || self.rail_glass()) && self.shows_media_switch()
    }

    pub fn tab_bar_height(&self) -> f32 {
        56.0 * self.density
    }

    pub fn is_unfolded_wide(&self) -> bool {
        (self.width / self.density.max(1.0)) >= 580.0
    }

    /// The wide touch layout: Modern on a phone or tablet, the glass rail beside the page, and
    /// at least 560 dp of room beside it (the opened Fold and anything wider). Cover grids,
    /// the title page, Settings and the lists arrange themselves for the room when this holds.
    pub fn wide_touch(&self) -> bool {
        self.modern() && !self.desktop && self.rail_on() && self.content_width() / self.density.max(1.0) >= 560.0
    }

    /// Mihon-style adaptive navigation rail on unfolded Fold / tablet top-level screens.
    pub fn use_nav_rail(&self) -> bool {
        // Big-screen mode has no side panel or tab rail on its kept pages.
        if self.big_on() {
            return false;
        }
        if !self.desktop && self.modern() {
            // Modern on a phone or tablet: the rail is the computer's frame (`side_frame`), on
            // every page that shows the tab bar on a folded phone.
            return self.rail_on();
        }
        matches!(self.screen, Screen::Main(_)) && self.is_unfolded_wide() && !self.narrow_desk() && !self.unfolded_glass()
    }

    /// Modern on a phone or tablet whose screen is wide enough (580 dp and over) for the side
    /// rail instead of the floating bar: 900 dp and over, a screen too low for the bar, or the
    /// tall Fold with `unfolded_rail` on. Measured on the whole screen, not the page beside the rail.
    pub fn phone_rail_layout(&self) -> bool {
        let w = self.window_w() / self.density.max(1.0);
        self.modern() && !self.desktop && w >= 580.0 && (w >= 900.0 || self.too_low_for_bar() || self.unfolded_rail)
    }

    /// The rail is beside this page: the layout has it (`phone_rail_layout`), the host has told
    /// the window's width, and the page is not one that takes the whole screen.
    pub fn rail_on(&self) -> bool {
        !self.desktop && self.window_width > 0.0 && self.phone_rail_layout() && self.rail_screen()
    }

    /// Every page keeps the rail beside it, as a computer keeps its side panel, so the pages
    /// look alike (Categories and Translations beside the rail like Downloads). Only the
    /// reader, the player and the first-start pages take the whole screen.
    pub fn rail_screen(&self) -> bool {
        !matches!(self.screen, Screen::Reader | Screen::Player | Screen::Setup(_))
    }

    /// An unfolded phone (not a computer) in Modern, 580 to 900 dp wide, on a screen tall enough
    /// for the bar, and with `unfolded_rail` off: the phone's glass pages and floating tab bar,
    /// as a computer's window of that width has, instead of the side rail. Classic, tablets of
    /// 900 dp and over and short screens always keep the rail.
    pub fn unfolded_glass(&self) -> bool {
        self.modern() && !self.desktop && self.window_w() / self.density.max(1.0) < 900.0 && !self.too_low_for_bar() && !self.unfolded_rail
    }

    /// Lower than `RAIL_ALWAYS_BELOW_DP` a screen is too low for the floating bar.
    pub fn too_low_for_bar(&self) -> bool {
        self.height / self.density.max(1.0) < RAIL_ALWAYS_BELOW_DP
    }

    /// Modern on an unfolded phone or tablet with the side rail: the rail is an inset glass
    /// panel, and the tab pages are the phone's glass pages in the room beside it.
    pub fn rail_glass(&self) -> bool {
        self.modern() && !self.desktop && self.use_nav_rail()
    }

    pub fn nav_rail_width(&self) -> f32 {
        if !self.use_nav_rail() || self.framed_main() || self.rail_on() {
            0.0
        } else if self.wide_sidebar() {
            232.0 * self.density
        } else if self.rail_glass() {
            RAIL_GLASS_W_DP * self.density
        } else {
            80.0 * self.density
        }
    }

    /// Modern's rail on an unfolded phone: Apple's upright tab bar, one capsule 48 dp wide, 10 dp
    /// in from the strip's edges, only as tall as its five tabs (50 dp each, 5 dp of padding
    /// at both ends), in the middle of the screen's height. When the five do not fit, it takes
    /// the height there is, 8 dp from the safe edges, and the tabs shrink to fit.
    pub fn rail_panel_rect(&self) -> Rect {
        let d = self.density;
        let top = self.top_ins + 8.0 * d;
        let avail = (self.height - self.bot_ins - 8.0 * d - top).max(1.0);
        let h = (self.rail_item_h() * MainTab::ALL.len() as f32 + 2.0 * RAIL_BAR_PAD_DP * d).min(avail);
        Rect::new((RAIL_GLASS_W_DP - RAIL_BAR_W_DP) * 0.5 * d, top + (avail - h) * 0.5, RAIL_BAR_W_DP * d, h.max(1.0))
    }

    /// Tab `i`'s slot in the rail: as wide as the bar, 50 dp tall.
    pub fn rail_tab_rect(&self, i: usize) -> Rect {
        let p = self.rail_panel_rect();
        let h = self.rail_item_h();
        Rect::new(p.x, p.y + RAIL_BAR_PAD_DP * self.density + i as f32 * h, p.w, h)
    }

    /// The chosen tab's own capsule when the mark is at `place` (a tab number, between tabs
    /// while it travels): 45 dp wide, 8 dp taller than its tab, centred on it.
    pub fn rail_mark_rect(&self, place: f32) -> Rect {
        let d = self.density;
        let p = self.rail_panel_rect();
        let h = self.rail_item_h();
        let (w, mh) = (RAIL_MARK_W_DP * d, h + RAIL_MARK_EXTRA_H_DP * d);
        let cy = p.y + RAIL_BAR_PAD_DP * d + (place + 0.5) * h;
        Rect::new(p.x + (p.w - w) * 0.5, cy - mh * 0.5, w, mh)
    }

    /// The tab under a point of the rail's bar: the padding above the first and below the last
    /// belongs to them. Nothing outside the bar.
    pub fn rail_tab_at(&self, x: f32, y: f32) -> Option<MainTab> {
        let p = self.rail_panel_rect();
        if !p.contains(x, y) {
            return None;
        }
        let first = self.rail_tab_rect(0).y;
        let i = (((y - first) / self.rail_item_h()).floor().max(0.0) as usize).min(MainTab::ALL.len() - 1);
        MainTab::ALL.get(i).copied()
    }

    /// One tab of the rail: 50 dp, less when the screen is short.
    fn rail_item_h(&self) -> f32 {
        let d = self.density;
        let avail = (self.height - self.bot_ins - 8.0 * d - (self.top_ins + 8.0 * d)).max(1.0);
        (RAIL_TAB_H_DP * d).min((avail - 2.0 * RAIL_BAR_PAD_DP * d) / MainTab::ALL.len() as f32)
    }

    /// The desktop's labelled sidebar (the app's name, then each tab's icon and name), for
    /// windows wide enough to spare it; narrower ones get the phone's icon rail.
    /// A tap on row `idx` of the player settings.
    pub fn player_settings_tap(&mut self, idx: usize, db: &MangaDb) {
        match idx {
            0 => {
                const Q: [&str; 5] = ["", "1080p", "720p", "480p", "360p"];
                let cur = Q.iter().position(|q| *q == self.settings.player_quality).unwrap_or(0);
                self.settings.player_quality = Q[(cur + 1) % Q.len()].to_string();
            }
            1 => {
                const S: [i32; 5] = [5, 10, 15, 20, 30];
                let cur = S.iter().position(|v| *v == self.settings.player_skip_s).unwrap_or(1);
                self.settings.player_skip_s = S[(cur + 1) % S.len()];
            }
            2 => {
                const W: [i32; 5] = [80, 85, 90, 95, 100];
                let cur = W.iter().position(|v| *v == self.settings.player_watched_pct).unwrap_or(2);
                self.settings.player_watched_pct = W[(cur + 1) % W.len()];
            }
            3 => self.settings.player_subs_on = !self.settings.player_subs_on,
            4 => self.cycle_player_upscaler(db),
            5 => {
                self.settings.player_smooth = match self.settings.player_smooth {
                    0 => 2,
                    n @ 2..=4 => n + 1,
                    _ => 0,
                }
            }
            i if i == self.player_hdr_row() && self.desktop && self.rtx_hdr => self.toggle_rtx_hdr(db),
            _ => return,
        }
        let _ = db.save_settings(&self.settings);
    }

    /// RTX HDR on or off. Turning it on without NVIDIA's files opens Add-ons instead.
    pub(crate) fn toggle_rtx_hdr(&mut self, db: &MangaDb) {
        if !self.settings.player_rtx_hdr
            && let Some(a) = self.feature_blocked(Feature::RtxHdr)
        {
            self.needs_addon(a, db);
            return;
        }
        self.settings.player_rtx_hdr = !self.settings.player_rtx_hdr;
        let _ = db.save_settings(&self.settings);
    }

    /// Desktop: where sharpening runs, as (short value, sentence).
    pub fn sharpen_where(&self) -> (String, String) {
        match self.sharpen_device.as_deref() {
            None => ("Graphics card".into(), String::new()),
            Some("") => ("None".into(), "No graphics card found, so pages aren't sharpened".into()),
            Some(card) => ("GPU".into(), format!("On the graphics card: {card}")),
        }
    }

    /// Whether videos play in HDR made by NVIDIA RTX Video HDR.
    pub fn rtx_hdr_on(&self) -> bool {
        self.desktop && self.rtx_hdr && self.settings.player_rtx_hdr
    }

    /// What the HDR row says when it cannot work as it stands: what it still needs.
    pub fn rtx_hdr_note(&self) -> String {
        let place = if cfg!(windows) { "Windows' display settings" } else { "the display settings" };
        if let Some(note) = self.feature_note(Feature::RtxHdr) {
            note
        } else if self.hdr_screen == Some(false) {
            format!("This screen isn't showing HDR now: turn on HDR in {place}")
        } else {
            String::new()
        }
    }

    /// Whether pages are sharpened by NVIDIA RTX.
    pub fn sharpen_with_rtx(&self) -> bool {
        self.desktop && self.rtx_pages && self.settings.sharpen_rtx
    }

    /// Whether pages are sharpened by Apple's VideoToolbox AI super-resolution.
    pub fn sharpen_with_apple(&self) -> bool {
        self.apple_ai_pages && self.settings.sharpen_apple
    }

    /// The page upscaler's short name.
    pub fn page_upscaler_name(&self) -> &'static str {
        if self.sharpen_with_rtx() {
            "NVIDIA RTX"
        } else if self.sharpen_with_apple() {
            "Apple AI"
        } else if self.settings.npu_model_realesrgan {
            "Real-ESRGAN"
        } else {
            "XLSR"
        }
    }

    /// Sets the page upscaler by its short name ("XLSR", "Real-ESRGAN", "NVIDIA RTX" or "Apple AI"),
    /// saves it and says which one it is.
    pub(crate) fn set_page_upscaler(&mut self, name: &str, db: &MangaDb) {
        let s = &mut self.settings;
        match name {
            "NVIDIA RTX" => (s.sharpen_rtx, s.sharpen_apple) = (true, false),
            "Apple AI" => (s.sharpen_apple, s.sharpen_rtx) = (true, false),
            "Real-ESRGAN" => (s.sharpen_rtx, s.sharpen_apple, s.npu_model_realesrgan) = (false, false, true),
            _ => (s.sharpen_rtx, s.sharpen_apple, s.npu_model_realesrgan) = (false, false, false),
        }
        let _ = db.save_settings(&self.settings);
        self.toast(match self.page_upscaler_name() {
            "NVIDIA RTX" => "Model: NVIDIA RTX Video Super Resolution",
            "Apple AI" => "Model: Apple AI Super Resolution",
            "Real-ESRGAN" => "Model: Real-ESRGAN General x4v3",
            _ => "Model: XLSR 4x",
        });
    }

    /// The next page upscaler: XLSR, Real-ESRGAN, and NVIDIA RTX / Apple AI where supported.
    /// Stepping steps over a greyed NVIDIA RTX; it never opens Add-ons.
    pub fn cycle_page_upscaler(&mut self, db: &MangaDb) {
        let mut all = vec!["XLSR", "Real-ESRGAN"];
        if self.desktop && self.rtx_pages && self.feature_blocked(Feature::RtxPages).is_none() {
            all.push("NVIDIA RTX");
        }
        if self.apple_ai_pages {
            all.push("Apple AI");
        }
        let cur = all.iter().position(|n| *n == self.page_upscaler_name()).unwrap_or(0);
        self.set_page_upscaler(all[(cur + 1) % all.len()], db);
    }

    /// The player settings' next upscaler. The desktop has no Snapdragon GSR. A greyed NVIDIA RTX
    /// (its files missing) is stepped over; stepping never opens Add-ons.
    /// Whether this device has the video upscaler `key`.
    pub(crate) fn upscaler_offered(&self, key: &str) -> bool {
        let phone_shaders = !self.platform_lacks.contains(&Lacks::PhoneVideoShaders);
        match key {
            "anime4k" => phone_shaders,
            "gsr" => !self.desktop && phone_shaders,
            "rtx" => self.desktop && self.rtx_video,
            "metalfx" => self.metalfx,
            "apple_ai" => self.apple_ai_video,
            _ => true,
        }
    }

    pub fn cycle_player_upscaler(&mut self, _db: &MangaDb) {
        let all: Vec<&str> = crate::model::PLAYER_UPSCALERS
            .iter()
            .map(|(k, _)| *k)
            .filter(|k| self.upscaler_offered(k))
            .filter(|k| Self::upscaler_feature(k).and_then(|f| self.feature_blocked(f)).is_none())
            .collect();
        if all.is_empty() {
            return;
        }
        let cur = all.iter().position(|k| *k == self.settings.player_upscaler);
        // When the current one is not in the list (RTX gone), start from the first.
        let next = all[cur.map_or(0, |c| (c + 1) % all.len())];
        self.settings.player_upscaler = next.to_string();
    }

    /// What to call the device in the app's words.
    pub fn device_word(&self) -> &'static str {
        if self.desktop { "computer" } else { "phone" }
    }

    /// The desktop window was resized to `w` pixels across.
    pub fn set_window_width(&mut self, w: f32) {
        self.cover_room_changed();
        let was_narrow = self.narrow_desk();
        let was_two_pane = self.title_two_pane();
        self.window_width = w;
        self.fit_frame();
        if self.title_two_pane() != was_two_pane {
            // Folded or unfolded on a title page: the chapter list's end moved (the cover and
            // buttons are above it folded, beside it unfolded), so it is held inside its range.
            self.scroll_y = self.scroll_y.min(self.title_max_scroll());
            self.fling_vel = 0.0;
        }
        if self.narrow_desk() != was_narrow {
            // The page changed layout under the reader: it keeps its place, held inside the
            // old range until the next frame measures the new one and clamps it exactly.
            self.scroll_y = self.scroll_y.min(self.max_scroll.max(0.0));
            self.fling_vel = 0.0;
        }
    }

    /// The window's whole width, sidebar included.
    pub fn window_w(&self) -> f32 {
        if self.window_width > 0.0 { self.window_width } else { self.width }
    }

    /// On the desktop, pages opened from a tab (a title's page, settings, search...) keep
    /// the sidebar beside them; this is its width, 0 when it isn't there. The reader and the
    /// video player keep the whole window, and so does a window too narrow for labels. The
    /// Updates, History, Browse and More tabs are laid out the same way (the sidebar beside
    /// a page of their own); the Library keeps the sidebar inside its own layout.
    pub fn side_frame(&self) -> f32 {
        // Big-screen mode: pages kept from the normal interface have no side panel.
        if self.big_on() {
            return 0.0;
        }
        if !self.desktop {
            // A phone or tablet with the glass rail: the same frame, the rail's strip.
            return if self.rail_on() { RAIL_GLASS_W_DP * self.density } else { 0.0 };
        }
        if self.window_width <= 0.0 || matches!(self.screen, Screen::Reader | Screen::Player | Screen::Setup(_)) {
            return 0.0;
        }
        // Classic's Library keeps the sidebar inside its own layout; Modern's is framed like
        // every other page, beside the panel.
        if matches!(self.screen, Screen::Main(t) if t == MainTab::Library) && !self.modern() {
            return 0.0;
        }
        if self.window_width / self.density.max(0.01) < 900.0 {
            return 0.0;
        }
        // Modern: the panel (232 wide) sits 16 in from the window's edges, and the page starts
        // 16 past it, so the page's own 16 margin makes the board's 32.
        if self.modern() { ui_parts::DESK_SIDE_DP * self.density } else { 232.0 * self.density }
    }

    /// Modern's computer pages leave the same 16 dp at the right of the window as they do at
    /// the left of the page, so with the page's own margin the window edge is 32 away.
    pub fn desk_right_gap(&self) -> f32 {
        if self.desktop && self.modern() && self.side_frame() > 0.0 { ui_parts::MARGIN_DP * self.density } else { 0.0 }
    }

    /// Modern in a computer's window, on a page that keeps the window's chrome (not the reader,
    /// the player or setup).
    /// Modern in a computer's window narrower than 900 dp, where the side panel has gone: the
    /// pages are the phone's, with its header and floating tab bar, as in a phone-sized
    /// window. The reader, the player and setup keep their own layouts.
    pub fn narrow_desk(&self) -> bool {
        self.desk_modern_page() && self.window_width / self.density.max(0.01) < 900.0
    }

    /// The phone's layouts: on a phone, and in a narrow Modern window on a computer.
    pub fn phone_layout(&self) -> bool {
        !self.desktop || self.narrow_desk()
    }

    pub fn desk_modern_page(&self) -> bool {
        self.desktop && self.modern() && self.window_width > 0.0 && !matches!(self.screen, Screen::Reader | Screen::Player | Screen::Setup(_))
    }

    /// The room a page and its column share: the window less the panel and the right gap.
    fn frame_room(&self) -> f32 {
        self.window_width - self.side_frame() - self.desk_right_gap()
    }

    /// Modern on a computer's window gives the top of every page 23 dp above its 54 dp header
    /// row, so the controls sit where the boards have them (28 down, 44 high). Elsewhere 0.
    pub fn desk_top_pad(&self) -> f32 {
        if self.desk_modern_page() { ui_parts::DESK_TOP_DP * self.density } else { 0.0 }
    }

    /// A tab page beside the desktop's sidebar, drawn in the frame like a sub-page.
    pub fn framed_main(&self) -> bool {
        matches!(self.screen, Screen::Main(_)) && self.side_frame() > 0.0
    }

    /// The pages that are lists or settings: on a computer they share one centred column.
    fn column_screen(&self) -> bool {
        matches!(
            self.screen,
            Screen::Main(MainTab::Updates | MainTab::History | MainTab::Browse | MainTab::More)
                | Screen::Settings
                | Screen::SettingsSub(_)
                | Screen::Downloads
                | Screen::Addons
                | Screen::Translations
                | Screen::Statistics
                | Screen::StatisticsList(_)
                | Screen::TranslationLog
                | Screen::TrackingLog
                | Screen::TrackingLinkLibrary
                | Screen::TranslateModels
                | Screen::TranslateLanguages
                | Screen::Languages
                | Screen::SourceFilters
                | Screen::UpdateErrors
                | Screen::Extensions
                | Screen::Categories
                | Screen::MigrateList
                | Screen::MigrateSource
                | Screen::MigrateTargets
        )
    }

    /// How far the page's column starts in from the sidebar's edge: 0 in Modern (a page starts
    /// right beside the panel); Classic centres its column; `frame_shift` adds it.
    pub fn col_inset(&self) -> f32 {
        // Modern's pages start beside the panel and use the room. Classic keeps its one
        // centred column of cards at most 720 dp wide.
        let side = self.side_frame();
        if self.modern() || side <= 0.0 || !self.column_screen() {
            return 0.0;
        }
        ui_parts::list_column(self.frame_room(), self.density, false).0
    }

    /// The most the page is wide on a computer (dp of cards): the pages that lay their items
    /// out in columns use the room up to 1560; every other list page keeps its rows to 760.
    pub fn desk_page_cap_dp(&self) -> f32 {
        // Modern: a page of separate things uses the whole room (its columns are kept to a
        // comfortable width instead); Classic keeps its caps.
        if self.modern() && self.desk_columns_page() {
            return f32::MAX / 4.0;
        }
        if self.desk_columns_page() { ui_flow::PAGE_MAX_DP } else { ui_flow::LIST_MAX_DP }
    }

    /// Modern on a computer, on a page beside the side panel: its top row spans the whole room
    /// even where its rows are kept to a list at the left, so the buttons are always in the same
    /// place.
    pub fn desk_wide_top(&self) -> bool {
        // Off: a page's header, banners and rows share the page's one width (a list page's column is capped, and
        // its header ends where the column ends, not at the window's far edge).
        false
    }

    /// How wide the header's row is: the page, or the whole room when the page's rows are kept
    /// narrower (`desk_wide_top`).
    pub fn header_span(&self) -> f32 {
        if self.desk_wide_top() { self.width.max(self.frame_room()) } else { self.content_width() }
    }

    /// The pages whose items flow into columns on a wide window.
    pub fn desk_columns_page(&self) -> bool {
        matches!(
            self.screen,
            Screen::Main(MainTab::Updates | MainTab::History | MainTab::Browse | MainTab::More) | Screen::Settings | Screen::Categories | Screen::Languages | Screen::Downloads
        )
    }

    /// The page's width beside the sidebar: the room, up to `desk_page_cap_dp`.
    fn desk_page_width(&self) -> f32 {
        // The two-column More page: the section's column is what the list leaves, capped.
        if self.more_two_col() {
            return self.more_column_width(self.frame_room());
        }
        ui_flow::page_width(self.frame_room(), self.density, self.modern(), self.desk_page_cap_dp())
    }

    /// Where a page's own left edge is in the window: past the sidebar and the column's gutter.
    /// Drawing shifts by it, and every position coming in is moved back by it.
    pub fn frame_shift(&self) -> f32 {
        self.side_frame() + self.col_inset() + self.pane_left()
    }

    /// Gives the page its width: the window less the sidebar and the column's gutters.
    pub fn fit_frame(&mut self) {
        // The wide touch layout's Settings: the open section beside the list of sections.
        self.settings_pane_sync();
        // A section's page in a window that became wide is the one Settings page, scrolled there.
        if let Screen::SettingsSub(sec) = self.screen {
            if !sec.own_page() && self.settings_one_page() && !self.more_two_layout() {
                self.screen = Screen::Settings;
                self.settings_focus = Some(sec);
            }
        }
        if self.window_width > 0.0 {
            self.width = if self.desktop && self.modern() && self.side_frame() > 0.0 && self.column_screen() { self.desk_page_width() } else { (self.frame_room() - 2.0 * self.col_inset() - self.pane_left()).max(1.0) };
            if self.desktop {
                // A value the host set is never lost: the page uses the larger of it and the
                // Modern desktop's own top pad.
                if self.top_ins != self.fit_top_ins {
                    self.host_top_ins = self.top_ins;
                }
                self.top_ins = self.host_top_ins.max(self.desk_top_pad());
                self.fit_top_ins = self.top_ins;
            }
        }
        self.fit_big_screen();
    }

    /// Big-screen mode: the size follows the window's height, and the pages kept from the
    /// normal interface leave room at the bottom for the hints strip. The host's own bottom
    /// value is remembered the way its top one is and comes back when the mode is off.
    fn fit_big_screen(&mut self) {
        if !self.big_on() && !self.fit_big_active {
            return;
        }
        if self.bot_ins != self.fit_bot_ins {
            self.host_bot_ins = self.bot_ins;
        }
        if self.big_on() {
            if self.height != self.fit_big_height {
                self.fit_big_height = self.height;
                self.apply_ui_scale();
            }
            self.bot_ins = if self.big_page() == Some(BigPage::Kept) || self.big_kept_panel_over_page() { self.host_bot_ins.max(64.0 * self.bs_scale()) } else { self.host_bot_ins };
        } else {
            self.bot_ins = self.host_bot_ins;
            self.fit_big_height = 0.0;
        }
        self.fit_bot_ins = self.bot_ins;
        self.fit_big_active = self.big_on();
    }

    /// The tab a page was opened from, which the sidebar beside it shows as current.
    pub fn home_tab(&self) -> MainTab {
        // The two-column page is the More tab, whichever way it was opened.
        if self.more_two_col() {
            return MainTab::More;
        }
        if let Screen::Main(t) = self.screen {
            return t;
        }
        self.back_stack.iter().rev().find_map(|(s, _)| if let Screen::Main(t) = s { Some(*t) } else { None }).unwrap_or(MainTab::Library)
    }

    /// Where the labelled sidebar's tabs start and how tall each is.
    pub fn sidebar_layout(&self) -> (f32, f32) {
        if self.rail_on() {
            // The upright bar: the five tabs from the bar's top padding down, 50 dp each (fewer
            // when the screen is short).
            return (self.rail_tab_rect(0).y, self.rail_item_h());
        }
        if self.modern() {
            // Inside the inset glass panel (top at 10 dp): rows 44 high with 4 between.
            return (20.0 * self.density, 48.0 * self.density);
        }
        (16.0 * self.density, 48.0 * self.density)
    }

    /// The Modern layout is in use: always. The Modern look has it, and the Classic look takes the
    /// very same places, sizes and arrangement at every size and only draws them in its own
    /// square, flat style. Every place that asks where
    /// something goes asks this; the look itself (round or square, glass or flat) is `modern_look`.
    pub fn modern(&self) -> bool {
        true
    }

    /// The Modern look is chosen (round shapes, glass), whatever the window.
    pub fn modern_look(&self) -> bool {
        self.shown_look() == Look::Modern
    }

    /// The Classic look. It takes Modern's layout at every size and on every page (phone, folded
    /// phone, narrow or wide computer window, reader, player, setup) and draws it in its own
    /// square, flat style: no rounding, no glass, no shadows. All layout questions are answered
    /// by `modern()`; material (round or square, glass or flat) by `modern_look()`.
    pub fn classic_flat(&self) -> bool {
        self.shown_look() == Look::Classic
    }

    /// The glass pages: Modern on a phone, where Updates, History, Browse, Extensions and the
    /// rest of this group are laid out as the boards' rows and cards; on a computer, beside the
    /// side panel for the pages in `desk_glass_screen`, and in every page of a window too narrow
    /// for the panel. A wide tablet keeps the older layout of these pages, and so does Classic.
    pub fn glass_page(&self) -> bool {
        if !self.modern() {
            return false;
        }
        if self.desktop {
            return self.narrow_desk() || self.desk_glass_screen();
        }
        !self.use_nav_rail() || self.rail_glass()
    }

    /// The pages that, on a Modern computer beside the side panel, use the glass page layouts
    /// of the phone, in the 720 dp column. The one layout per page is the phone's: the column's
    /// rectangle (`content_left`, `content_width`, `top_ins`) is what differs.
    pub fn desk_glass_screen(&self) -> bool {
        self.side_frame() > 0.0 && matches!(self.screen, Screen::Main(MainTab::Updates | MainTab::History | MainTab::Browse) | Screen::SourceBrowse | Screen::GlobalSearch)
    }

    /// The desktop sidebar's panel: Modern sets it 12 dp in from the window's edges with
    /// rounded corners; Classic fills the strip at the left.
    pub fn sidebar_rect(&self) -> Rect {
        if self.rail_on() {
            return self.rail_panel_rect();
        }
        let w = self.nav_rail_width().max(self.side_frame());
        if self.modern() {
            // Apple's sidebar: a flat column from the top of the window to the bottom, as wide
            // as the strip the page is moved past (no card, no inset).
            Rect::new(0.0, 0.0, ui_parts::DESK_SIDE_DP * self.density, self.height)
        } else {
            Rect::new(0.0, 0.0, w, self.height)
        }
    }

    /// Row `i` of the computer's side panel in the Modern look: a capsule 44 high with round ends,
    /// inset from the column's edges. The one rectangle the drawing, the pointer's light and a
    /// click all read.
    pub fn side_row(&self, i: usize) -> Rect {
        let d = self.density;
        let p = self.sidebar_rect();
        let (start, item) = self.sidebar_layout();
        Rect::new(p.x + ui_parts::SIDE_ROW_INSET_DP * d, start + i as f32 * item, p.w - 2.0 * ui_parts::SIDE_ROW_INSET_DP * d, 44.0 * d)
    }

    pub fn wide_sidebar(&self) -> bool {
        self.desktop && self.use_nav_rail() && self.window_w() / self.density.max(0.01) >= 900.0
    }

    /// True whenever the desktop sidebar is visible alongside the current page (both main tabs
    /// and subpages like More/Settings or Title detail).
    pub fn desktop_sidebar_shown(&self) -> bool {
        self.desktop && (self.wide_sidebar() || self.side_frame() > 0.0)
    }

    /// Returns `(start_y, item_h)` for the 5 vertically centered navigation rail tabs.
    pub fn nav_rail_layout(&self) -> (f32, f32) {
        let d = self.density;
        if self.wide_sidebar() {
            return self.sidebar_layout();
        }
        if self.rail_on() {
            return self.sidebar_layout();
        }
        let item_h = 72.0 * d;
        let total_h = item_h * MainTab::ALL.len() as f32;
        let avail_h = (self.height - self.top_ins - self.bot_ins).max(total_h);
        let start_y = self.top_ins + ((avail_h - total_h) * 0.5).max(12.0 * d);
        (start_y, item_h)
    }

    pub fn content_left(&self) -> f32 {
        self.nav_rail_width()
    }

    pub fn content_width(&self) -> f32 {
        (self.width - self.nav_rail_width()).max(1.0)
    }

    /// The bottom tab bar (and the wash behind it) is not drawn while the keyboard is up, on a
    /// platform whose keyboard lets the page show through (iPhone's: it must not show the bar
    /// through it). Everywhere else the bar is drawn as always.
    pub fn bottom_bar_hidden_by_keyboard(&self) -> bool {
        self.keyboard_shows_page && self.keyboard_h > 0.0 && self.phone_layout() && !self.use_nav_rail() && !self.wide_sidebar()
    }

    /// Modern on the phone: the tab bar floats as a rounded pill over the page.
    pub fn floating_bar(&self) -> bool {
        self.modern() && self.bar_tab().is_some() && !self.use_nav_rail()
    }

    /// The tab the bar lights on this page: a main tab's own, Browse on a source's page and the
    /// search page, More on the private library (the glass phone shows the bar there too).
    pub fn bar_tab(&self) -> Option<MainTab> {
        if self.big_on() {
            return None;
        }
        match &self.screen {
            Screen::Main(t) => Some(*t),
            Screen::SourceBrowse | Screen::GlobalSearch if self.glass_page() && self.phone_layout() => Some(MainTab::Browse),
            Screen::PrivateLibrary if self.glass_page() && self.phone_layout() => Some(MainTab::More),
            // Every page the More list opens (and every page in Settings): More stays lit.
            Screen::Settings | Screen::SettingsSub(_) | Screen::Downloads | Screen::Addons | Screen::Categories | Screen::Translations | Screen::Statistics | Screen::StatisticsList(_) | Screen::TrackingLog | Screen::TrackingLinkLibrary if self.glass_page() && self.phone_layout() => Some(MainTab::More),
            // The pages a main tab opens (its lists, its languages, what went wrong): the tab they came from stays lit.
            Screen::Extensions | Screen::Languages | Screen::UpdateErrors if self.glass_page() && self.phone_layout() => Some(self.home_tab()),
            // The tab the title was opened from stays lit.
            Screen::MangaDetail if self.glass_page() && self.phone_layout() => Some(self.home_tab()),
            _ => None,
        }
    }

    /// True on the pages that borrow the bar (not a main tab).
    pub fn subpage_bar(&self) -> bool {
        !matches!(self.screen, Screen::Main(_)) && self.bar_tab().is_some() && !self.use_nav_rail()
    }

    /// Where a page's rows must end: above the bar on the pages that show one.
    pub fn page_bottom(&self) -> f32 {
        if self.subpage_bar() { self.bottom_bar_top() } else { self.height - self.bot_ins }
    }

    /// Bottom gap kept between the last row/card of a scrolling page and the bottom bar.
    pub fn scroll_bottom_gap(&self) -> f32 {
        SCROLL_BOTTOM_GAP_DP * self.density
    }

    /// Bottom edge of the scrollable viewport: the bar's top when a bar is shown, else the safe-area foot.
    pub fn scroll_view_bottom(&self) -> f32 {
        if self.bar_tab().is_some() { self.bottom_bar_top() } else { self.height - self.bot_ins }
    }

    /// Maximum vertical scroll so `content_end` (measured from `top`) stops `scroll_bottom_gap()` above `scroll_view_bottom()`.
    pub fn scroll_max_from(&self, content_end: f32, top: f32) -> f32 {
        (content_end + self.scroll_bottom_gap() - (self.scroll_view_bottom() - top)).max(0.0)
    }

    /// The bar with the main tabs: the floating pill (Modern, phone), else the full-width
    /// strip along the bottom (or, with a side rail, an empty strip).
    pub fn nav_bar_rect(&self) -> Rect {
        if self.floating_bar() {
            // Shrunk to the current tab while the Library scrolls down (see `bar_is_mini`).
            return if self.bar_is_mini() { self.mini_bar_rect() } else { self.full_bar_rect() };
        }
        let top = self.bottom_bar_top();
        Rect::new(0.0, top, self.width, (self.height - top).max(0.0))
    }

    /// Where the page's scroll range ends: the bar's top.
    pub fn bottom_bar_top(&self) -> f32 {
        if self.big_on() {
            // Big-screen mode has no tab bar: a page runs to the hints strip.
            self.height - self.bot_ins
        } else if self.floating_bar() {
            self.full_bar_rect().y
        } else if self.use_nav_rail() {
            // Picking covers beside the glass rail: the tray takes the bar's place at the foot of the page.
            if self.rail_glass() && (self.library_tray_drawn() || self.title_tray_on()) { self.full_bar_rect().y } else { self.height - self.bot_ins }
        } else {
            self.height - self.bot_ins - self.tab_bar_height()
        }
    }

    /// How far down the page's rows are drawn: under the floating pill, to the screen's
    /// bottom; otherwise the bar's top.
    pub fn content_bottom(&self) -> f32 {
        if self.floating_bar() { self.height } else { self.bottom_bar_top() }
    }

    /// Height of the category chips strip.
    /// The chip under (`x`, `y`), by the places the drawing left. Chips that have slid under the
    /// Continue card are hidden by the page colour, and take no taps.
    pub fn chip_at(&self, x: f32, y: f32) -> Option<usize> {
        let limit = match self.continue_card() {
            Some(c) if self.continue_on_strip() => c.x - ui_parts::MARGIN_DP * self.density,
            _ => f32::MAX,
        };
        if x >= limit {
            return None;
        }
        self.cat_tab_hits.iter().position(|r| r.contains(x, y))
    }

    /// Modern's chip row: how far under the header it starts, and how high it is (the Continue
    /// card's 82 when it is on the row, else a chip's 36).
    pub fn strip_top_pad(&self) -> f32 {
        glass_parts::PAGE_TOP_DP * self.density - self.gap_tight()
    }

    pub fn strip_row_h(&self) -> f32 {
        if self.continue_on_strip() { ui_library::CONTINUE_H_DP * self.density } else { glass_parts::SEG_H_DP * self.density }
    }

    pub fn cat_strip_h(&self) -> f32 {
        if self.library_flow() {
            48.0 * self.density
        } else if self.modern() {
            // 11 under the header row, the row (the Continue card, or the chips alone) and 4
            // more before the covers' own 16 margin. A short window gives up 4 dp above and
            // below the row.
            self.strip_top_pad() + self.strip_row_h() + 4.0 * self.density - self.gap_tight()
        } else {
            38.0 * self.density
        }
    }

    /// True when the reader should display a 2-page spread:
    /// - Explicitly in `ReaderMode::DualPage`, OR
    /// - Automatically when `settings.auto_dual_page` is enabled and unfolded (`>= 580 dp` wide) in Paged RTL/LTR mode!
    /// Returns `false` if the current page itself is already a wide double-page spread (`w > h * 1.15`).
    pub fn is_dual_page_active(&self) -> bool {
        let Some(r) = self.reader.as_ref() else { return false };
        if r.mode == ReaderMode::Webtoon {
            return false;
        }
        let wide_enough = r.mode == ReaderMode::DualPage
            || (self.settings.auto_dual_page && self.is_unfolded_wide());
        if !wide_enough {
            return false;
        }
        if let Some(&(pw, ph)) = r.page_sizes.get(&r.current_page) {
            if pw as f32 > ph.max(1) as f32 * 1.15 {
                return false;
            }
        }
        true
    }

    /// Which page (or pair of pages) is on screen, out of how many: "Pages 3-4 of 52" in the
    /// reader's bar, "3-4 / 52" in the small corner count.
    pub fn reader_page_label(&self, long: bool) -> String {
        let Some((a, partner, n)) = self.reader_page_numbers() else { return String::new() };
        match (partner, long) {
            (Some(b), true) => format!("Pages {a}-{b} of {n}"),
            (Some(b), false) => format!("{a}-{b} / {n}"),
            (None, true) => format!("Page {a} of {n}"),
            (None, false) => format!("{a} / {n}"),
        }
    }

    /// The page number shown (from 1), its partner's number in a two-page spread, and the
    /// chapter's page count. None when there is nothing to count.
    pub(crate) fn reader_page_numbers(&self) -> Option<(usize, Option<usize>, usize)> {
        let r = self.reader.as_ref().filter(|r| !r.pages.is_empty() && !r.end_card)?;
        let (n, a) = (r.pages.len(), r.current_page + 1);
        let partner_is_wide = r.page_sizes.get(&a).is_some_and(|&(w, h)| w as f32 > h.max(1) as f32 * 1.15);
        let pair = self.is_dual_page_active() && a < n && !partner_is_wide;
        Some((a, pair.then_some(a + 1), n))
    }

    /// The wide touch layout's cover rule: a cover is never narrower than a folded phone's
    /// (the Display setting's columns across 390 dp, 16 dp margins and 12 dp gaps), less a
    /// twelfth so the opened Fold fits five. Columns fill the row and the covers grow to fill it.
    /// `(columns, cover width)` for a row of `inner` pixels with `gap` between covers.
    pub fn wide_cover_row(&self, inner: f32, gap: f32) -> (usize, f32) {
        let d = self.density;
        let n = self.settings.library_columns.clamp(2, 5) as f32;
        let min_w = ((390.0 - 32.0 - 12.0 * (n - 1.0)) / n) * 0.93 * d;
        let cols = (((inner + gap) / (min_w + gap)).floor() as usize).max(1);
        (cols, ((inner - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0))
    }

    pub fn grid_cols(&self) -> usize {
        if self.wide_touch() {
            return self.wide_cover_row(self.content_width() - 2.0 * ui_parts::MARGIN_DP * self.density, 12.0 * self.density).0;
        }
        if self.desktop {
            let (pad, _, gap, _) = self.desktop_grid_spacing();
            return self.desk_grid(pad, gap).0;
        }
        let base = self.settings.library_columns.clamp(2, 5) as usize;
        let dp_w = self.content_width() / self.density;
        if dp_w >= 600.0 {
            (base + 2).min(6)
        } else {
            base
        }
    }

    /// A computer's cover grid: Modern's covers grow with the room, Classic's keep today's rule.
    pub(crate) fn desk_grid(&self, pad: f32, gap: f32) -> (usize, f32, f32) {
        if self.modern() {
            ui_parts::desktop_grid_modern(self.content_width(), self.density, pad, gap)
        } else {
            ui_parts::desktop_grid_classic(self.content_width(), self.density, pad, gap)
        }
    }

    /// A computer's grid margin, least gap across, top margin and gap down, in pixels: the
    /// Modern board's 16 across and 20 down, Classic's 8 all round.
    fn desktop_grid_spacing(&self) -> (f32, f32, f32, f32) {
        let d = self.density;
        if self.modern() {
            (ui_parts::MARGIN_DP * d, ui_parts::MARGIN_DP * d, 16.0 * d, 20.0 * d)
        } else {
            (8.0 * d, 8.0 * d, 8.0 * d, 8.0 * d)
        }
    }

    /// The library's category tabs (All, Default, then each category): their width, which
    /// are shown, and whether arrows at the ends scroll them.
    pub fn category_strip(&self) -> CategoryStrip {
        let d = self.density;
        let (cx, cw) = (self.content_left(), self.content_width() - self.continue_reserve());
        let n = self.chip_count();
        let tab_w = (cw / n.min(5) as f32).max(64.0 * d);
        if n as f32 * tab_w <= cw + 0.5 {
            return CategoryStrip { left: cx, tab_w, first: 0, shown: n, arrows: false, arrow_w: 0.0, right: cx + cw };
        }
        let arrow_w = 36.0 * d;
        let shown = (((cw - 2.0 * arrow_w) / tab_w).floor() as usize).max(1).min(n);
        let first = self.cat_first.min(n - shown);
        CategoryStrip { left: cx + arrow_w, tab_w, first, shown, arrows: true, arrow_w, right: cx + cw }
    }

    /// The Library's row of chips: the categories when they are on and there are some, and the
    /// Private chip as soon as a private password exists.
    pub fn has_category_tabs(&self) -> bool {
        (self.settings.show_category_tabs && !self.categories.is_empty()) || self.private_vault_exists
    }

    pub fn has_library_banner(&self) -> bool {
        self.settings.downloaded_only || self.library_filter.any_active()
    }

    pub fn clear_library_filters(&mut self, db: &MangaDb) {
        self.settings.downloaded_only = false;
        self.library_filter = LibraryFilter::default();
        self.scroll_y = 0.0;
        let _ = db.save_settings(&self.settings);
    }

    pub fn push_screen(&mut self, next: Screen) {
        self.browser_check = None;
        // A computer's window has one Settings page of every section: a link to a section's
        // page scrolls there. (The AI service form is its own page.)
        // The two-column More page shows every section itself: a link to one chooses it there
        // (in place when the page is already showing), and Settings is the last one looked at.
        let next = match next {
            Screen::Settings if self.more_two_layout() => Screen::SettingsSub(self.settings_pane),
            other => other,
        };
        if let Screen::SettingsSub(sec) = next {
            if self.more_two_col() && Self::in_more_list(sec) && matches!(self.screen, Screen::SettingsSub(_)) {
                self.more_show_in_col(next);
                return;
            }
        }
        let next = match next {
            Screen::SettingsSub(sec) if !sec.own_page() && self.settings_one_page() && !self.more_two_layout() => {
                self.settings_focus = Some(sec);
                Screen::Settings
            }
            other => other,
        };
        // The wide touch layout opens the last section beside the list instead.
        let next = match next {
            Screen::Settings if self.rail_on() && self.pane_room_ok() => Screen::SettingsSub(self.settings_pane),
            other => other,
        };
        self.close_inline_search();
        self.lib_sheet_open = false;
        self.clear_private_armed = false;
        if self.screen != next {
            self.back_stack.push((self.screen.clone(), self.scroll_y));
            self.screen = next;
            self.scroll_y = 0.0;
            self.fling_vel = 0.0;
        }
        self.refresh_secure_screen();
        self.sync_inline_search();
    }

    /// The person pressed a tab: its kept place comes back (the page, its scroll, the picked
    /// rows, the loaded results); the tab already shown goes to its first page, at the top.
    /// Nothing changes while a sheet, a question, the reader or the player is open.
    pub fn switch_main_tab(&mut self, tab: MainTab, db: &MangaDb) {
        if self.tab_switch_blocked() {
            return;
        }
        self.enter_main_tab(tab, db, ui_tabs::TabEntry::Press, None);
    }

    /// A press on a tab that also chooses manga or anime (big-screen mode's Manga and Anime tabs
    /// are the Library of one side or the other): the place of the tab being left is kept under
    /// its own side and the one of the tab entered comes back from its side.
    pub(crate) fn switch_main_tab_of_kind(&mut self, tab: MainTab, kind: MediaKind, db: &MangaDb) {
        if self.tab_switch_blocked() {
            return;
        }
        self.enter_main_tab(tab, db, ui_tabs::TabEntry::Press, Some(kind));
    }

    /// The app sends the person to a tab's first page (a button that says "Browse", a library
    /// search begun from a title): what the tab kept is dropped.
    pub fn open_main_tab_fresh(&mut self, tab: MainTab, db: &MangaDb) {
        self.enter_main_tab(tab, db, ui_tabs::TabEntry::Fresh, None);
    }

    fn enter_main_tab(&mut self, tab: MainTab, db: &MangaDb, entry: ui_tabs::TabEntry, kind: Option<MediaKind>) {
        // A page still springing back from a pull is at rest before it is left.
        self.lib_pull = 0.0;
        self.stop_pull_spring();
        self.history_dialog = None;
        self.close_inline_search();
        self.lib_sheet_open = false;
        // Remember the place in the tab being left (under any inner screen); tapping the
        // tab you're already on goes to its top.
        let leaving = match &self.screen {
            Screen::Main(t) => Some((*t, self.scroll_y)),
            _ => self.back_stack.iter().rev().find_map(|(s, y)| if let Screen::Main(t) = s { Some((*t, *y)) } else { None }),
        };
        let from_tab = self.tab_owner().or_else(|| leaving.map(|(t, _)| t));
        let same_tab = self.tab_owner() == Some(tab) && kind.is_none_or(|k| k == self.settings.media_kind);
        if let Some((t, y)) = leaving {
            let key = self.tab_scroll_key(t);
            self.tab_scroll.retain(|(k, _)| *k != key);
            self.tab_scroll.push((key, y));
        }
        // What the tab being left has open is set aside; what the tab being entered had comes back.
        let mut restored = false;
        if same_tab || entry == ui_tabs::TabEntry::Fresh {
            self.tab_forget(tab);
            if !same_tab {
                self.tab_stash_current();
            }
        } else {
            self.tab_stash_current();
            // The side is chosen after what the tab being left has open is set aside under its
            // own side, and before the one being entered is put back from its side.
            if let Some(k) = kind.filter(|k| *k != self.settings.media_kind) {
                self.set_media_kind(k, db);
            }
            restored = self.tab_unstash(tab);
            if restored {
                self.refresh_kept_title(db);
            }
        }
        if !restored {
            // The Extensions page is a page of Browse: the tab itself brings the sources back.
            if tab == MainTab::Browse && self.browse_subtab == BrowseSubTab::Extensions {
                self.browse_subtab = BrowseSubTab::Sources;
            }
            self.back_stack.clear();
            self.detail_return.clear();
            self.chapter_selection = None;
            self.screen = Screen::Main(tab);
            self.lib_selection = None;
            // Big-screen mode: the tab's first page starts with no highlight, at the top.
            self.big.focus = None;
            self.big.scroll = 0.0;
            self.big.scroll_to = 0.0;
        }
        self.bar_mini = false;
        self.close_cover_menu();
        if !restored {
            let key = self.tab_scroll_key(tab);
            let saved = if same_tab { 0.0 } else { self.tab_scroll.iter().find(|(k, _)| *k == key).map_or(0.0, |(_, y)| *y) };
            // The next frame re-measures the page and clamps this.
            self.scroll_y = saved;
            self.max_scroll = self.max_scroll.max(saved);
        }
        self.bar_scroll = self.scroll_y;
        self.fling_vel = 0.0;
        match tab {
            MainTab::Library => {
                if self.check_writes_elsewhere {
                    self.ask_library_read(false);
                } else {
                    self.categories = db.list_categories().unwrap_or_default();
                    self.reload_library(db);
                }
            }
            MainTab::Updates => {
                if self.check_writes_elsewhere {
                    self.ask_library_read(true);
                } else {
                    self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
                    self.updates_generation += 1;
                }
            }
            MainTab::History => {
                self.reload_history(db, self.kind());
            }
            MainTab::Browse => {
                if self.browse_subtab == BrowseSubTab::Extensions {
                    self.refresh_repo_lists(Self::repo_now(), false);
                }
            }
            MainTab::More => {
                self.private_vault_exists = security::has_vault(db);
                self.private_count = db.count_private_library(self.kind());
            }
        }
        // On a computer's two-column More page the tab is that page.
        self.settings_pane_sync();
        self.refresh_secure_screen();
        self.sync_inline_search();
        if !same_tab {
            self.enter_tab_motion(from_tab, tab);
        }
    }

    fn tab_scroll_key(&self, tab: MainTab) -> (MainTab, i32, BrowseSubTab) {
        let sub = if tab == MainTab::Browse { self.browse_subtab } else { BrowseSubTab::Sources };
        (tab, self.tab_place_key(tab).1, sub)
    }

    pub fn open_source(&mut self, source: SourceInfo) {
        self.open_source_with_feed(source, BrowseFeed::Popular);
    }

    pub fn open_source_with_feed(&mut self, source: SourceInfo, feed: BrowseFeed) {
        let sid = source.id;
        self.maybe_show_torrentio_notice(sid);
        self.active_source = Some(source);
        self.browse_row_focus = None;
        self.browse_feed = feed;
        self.browse_query.clear();
        self.browse_page = 1;
        self.browse_has_next = false;
        self.browse_items.clear();
        self.browse_error = None;
        self.browse_error_details_open = false;
        self.browse_loading = true;
        self.browse_stale = 0;
        if self.browse_filters_source != sid {
            self.browse_filters.clear();
            self.browse_filters_default.clear();
        }
        self.browse_filters_applied = false;
        self.push_screen(Screen::SourceBrowse);
        self.cmds.push(AppCmd::FetchSourceFeed {
            source_id: sid,
            feed,
            query: String::new(),
            page: 1,
            filters: String::new(),
        });
    }

    /// Open a source already searching for `query` (a heading on the search-all page).
    pub fn open_source_search(&mut self, source: SourceInfo, query: String) {
        self.maybe_show_torrentio_notice(source.id);
        self.close_inline_search();
        self.active_source = Some(source);
        self.browse_row_focus = None;
        self.push_screen(Screen::SourceBrowse);
        self.set_browse_feed(BrowseFeed::Search, query);
        self.sync_inline_search();
    }

    pub fn set_browse_feed(&mut self, feed: BrowseFeed, query: String) {
        let Some(src) = self.active_source.as_ref() else { return };
        let sid = src.id;
        self.browse_feed = feed;
        self.browse_query = query.clone();
        self.browse_page = 1;
        self.browse_has_next = false;
        self.browse_items.clear();
        self.browse_error = None;
        self.browse_loading = true;
        self.browse_stale = 0;
        self.scroll_y = 0.0;
        if feed != BrowseFeed::Search {
            self.browse_filters_applied = false;
            self.search_text.clear();
            self.close_inline_search();
        }
        let filters = self.filters_for(feed);
        self.cmds.push(AppCmd::FetchSourceFeed { source_id: sid, feed, query, page: 1, filters });
    }

    pub fn load_more_browse(&mut self) {
        if self.browse_loading || !self.browse_has_next {
            return;
        }
        let Some(src) = self.active_source.as_ref() else { return };
        self.browse_loading = true;
        self.browse_page += 1;
        let filters = self.filters_for(self.browse_feed);
        self.cmds.push(AppCmd::FetchSourceFeed {
            source_id: src.id,
            feed: self.browse_feed,
            query: self.browse_query.clone(),
            page: self.browse_page,
            filters,
        });
    }

    /// Endless scrolling, one page ahead: as soon as the newest page comes into
    /// view, the page after it is fetched. Results are laid out evenly, so the
    /// newest page starts at its share of the full height.
    pub fn maybe_load_more_browse(&mut self, view_h: f32) {
        if self.screen != Screen::SourceBrowse || self.browse_error.is_some() || self.browse_items.is_empty() {
            return;
        }
        let total_h = self.max_scroll.max(0.0) + view_h;
        let start = self.browse_last_page_start.min(self.browse_items.len()) as f32;
        let newest_top = total_h * start / self.browse_items.len() as f32;
        if self.scroll_y + view_h >= newest_top {
            self.load_more_browse();
        }
    }

    /// The "Couldn't load more, tap to retry" line was tapped.
    /// The Retry button under the message when a source's page failed and nothing loaded.
    pub fn retry_browse(&mut self) {
        self.browse_error = None;
        self.load_more_browse();
    }

    /// The phone's web view was closed (DONE). Same as [on_webview_closed], and when the first page of
    /// a list is still on its spinner it is asked for again too: the check the person just passed
    /// was not there for the request that is waiting, and that request's answer is dropped quietly.
    pub fn on_webview_done(&mut self) {
        if self.screen == Screen::SourceBrowse && self.browse_loading && self.browse_items.is_empty() && self.browse_page <= 1 {
            let (feed, query) = (self.browse_feed, self.browse_query.clone());
            self.set_browse_feed(feed, query);
            self.browse_stale = 1;
        } else {
            self.on_webview_closed();
        }
    }

    /// The web view was closed. People open it to get past a site check (Cloudflare,
    /// a login), so whatever failed to load on the screen underneath is asked for again.
    pub fn on_webview_closed(&mut self) {
        if self.browser_check.is_some() { return; }
        match self.screen {
            Screen::SourceBrowse if self.browse_error.is_some() && !self.browse_loading => {
                if self.browse_items.is_empty() {
                    let (feed, query) = (self.browse_feed, self.browse_query.clone());
                    self.set_browse_feed(feed, query);
                } else {
                    self.retry_browse();
                }
            }
            Screen::MangaDetail if self.detail_error.is_some() && !self.detail_loading => {
                self.refresh_detail_manga();
            }
            _ => {}
        }
    }

    /// Top of the line under the results that shows loading / retry.
    pub fn browse_footer_y(&self, grid_top: f32) -> f32 {
        let n = self.browse_items.len();
        if n == 0 {
            return grid_top;
        }
        let comfortable = self.browse_comfortable();
        let last = self.grid_card_rect(n - 1, grid_top, comfortable);
        last.y + last.h + self.grid_metrics(comfortable).below + 10.0 * self.density
    }

    /// What the technical details say for a first page that came back empty with no error: which
    /// site and language asked for which list, so an empty answer is never a mystery.
    fn empty_answer_note(&self) -> String {
        let feed = match self.browse_feed {
            BrowseFeed::Popular => "Popular",
            BrowseFeed::Latest => "Latest",
            BrowseFeed::Search => "Search",
        };
        let (name, lang, pkg) = self.active_source.as_ref().map_or((String::new(), String::new(), String::new()), |s| (s.name.clone(), s.lang.clone(), s.pkg_name.clone()));
        let version = self.repo_extensions.iter().find(|e| !pkg.is_empty() && e.pkg == pkg).map_or(String::new(), |e| format!(", extension {}", e.version));
        format!("{EMPTY_ANSWER}: {name} (language {lang}{version}) answered {feed} page 1 with no titles and no error")
    }

    pub fn on_source_feed_loaded(
        &mut self,
        source_id: i64,
        page: i32,
        mut items: Vec<MangaItem>,
        has_next: bool,
        error: Option<String>,
        db: &MangaDb,
    ) {
        items.iter_mut().for_each(MangaItem::decode_site_text);
        if self.active_source.as_ref().map(|s| s.id) != Some(source_id) {
            return;
        }
        if error.is_some() && page <= 1 && self.browse_stale > 0 {
            self.browse_stale -= 1;
            return;
        }
        if let Some(raw) = error.as_deref() {
            let retry = AppCmd::FetchSourceFeed { source_id, feed: self.browse_feed, query: self.browse_query.clone(), page, filters: self.filters_for(self.browse_feed) };
            if self.capture_browser_check(raw, retry) { return; }
        }
        self.browse_loading = false;
        self.browse_has_next = has_next;
        if error.is_some() && page > 1 {
            // Keep what's shown; a retry asks for the same page again.
            self.browse_page = page - 1;
            self.browse_has_next = true;
        }
        // A first page with nothing and no reason is never shown as a blank page: an extension
        // that was removed or can no longer load looks exactly like that.
        let blank = source_id != LOCAL_SOURCE_ID && !is_torrentio_source(source_id) && error.is_none() && page <= 1 && items.is_empty() && self.browse_query.trim().is_empty() && self.browse_feed != BrowseFeed::Search;
        self.browse_error = if blank { Some(self.empty_answer_note()) } else { error };
        if page <= 1 {
            self.browse_items.clear();
        }
        if !items.is_empty() {
            self.browse_last_page_start = self.browse_items.len();
        }
        for mut m in items {
            if let Ok(Some(saved)) = db.get_manga_by_source_url(m.source_id, &m.url) {
                m.id = saved.id;
                m.is_private = saved.is_private;
                m.in_library = saved.in_library && (!saved.is_private || self.private_unlocked);
                m.unread_count = saved.unread_count;
            }
            self.browse_items.push(m);
        }
        // A big-screen page that lands with the highlight already in its last rows asks for the
        // next one by itself (not after a page that failed: that waits for a press).
        if self.big_page() == Some(BigPage::Site) && self.browse_error.is_none() {
            self.bs_site_more();
        }
    }

    /// Opens a migration candidate's full Manga Detail page to inspect its chapters and
    /// latest upload dates before committing to it. Always fetches fresh details & chapters.
    pub fn open_manga_detail_preview(&mut self, manga: MangaItem) {
        self.remember_title_before_opening();
        let source_id = manga.source_id;
        let manga_url = manga.url.clone();
        let manga_title = manga.title.clone();
        self.detail_manga = Some(manga);
        self.detail_chapters = Vec::new();
        self.chapter_selection = None;
        self.close_title_menu();
        self.detail_desc_expanded = false;
        self.detail_unread_only = false;
        let missing_addon = is_torrentio_source(source_id) && !self.torrentio_ready;
        self.detail_loading = !missing_addon;
        self.detail_error = None;
        self.push_screen(Screen::MangaDetail);
        if missing_addon {
            self.toast_with(Addon::Torrentio.title_needs_line(), ToastAction::Addons);
        } else {
            self.cmds.push(AppCmd::FetchMangaDetails { source_id, manga_url: manga_url.clone(), manga_title: manga_title.clone() });
            self.cmds.push(AppCmd::FetchChapters { source_id, manga_url, manga_title, background: false });
        }
    }

    pub fn open_manga_detail(&mut self, manga: MangaItem, db: &MangaDb) {
        self.remember_title_before_opening();
        let saved = db.upsert_manga(&manga).unwrap_or(manga);
        let chapters = db.list_chapters(saved.id).unwrap_or_default();
        let is_priv = saved.is_private;
        let source_id = saved.source_id;
        let manga_url = saved.url.clone();
        let manga_title = saved.title.clone();
        self.detail_manga = Some(saved);
        self.detail_chapters = chapters;
        self.chapter_selection = None;
        self.close_title_menu();
        self.detail_desc_expanded = false;
        self.detail_unread_only = false;
        // A title saved from the add-on while it is not here: what was saved stays, nothing is
        // asked of it, and the message says where to get it.
        let missing_addon = is_torrentio_source(source_id) && !self.torrentio_ready;
        // Cached titles open immediately from local storage without hitting the source;
        // only unpopulated titles fetch on open (pull-to-refresh or Refresh updates cached ones).
        let needs_fetch = !is_priv && !missing_addon && self.detail_chapters.is_empty();
        self.detail_loading = needs_fetch;
        self.detail_error = None;
        self.push_screen(Screen::MangaDetail);
        if missing_addon {
            self.toast_with(Addon::Torrentio.title_needs_line(), ToastAction::Addons);
        } else if is_priv {
            if self.detail_chapters.is_empty() {
                self.toast(self.tr("Private manga"));
            }
        } else if needs_fetch {
            self.cmds.push(AppCmd::FetchMangaDetails { source_id, manga_url: manga_url.clone(), manga_title: manga_title.clone() });
            self.cmds.push(AppCmd::FetchChapters { source_id, manga_url, manga_title, background: false });
        }
        self.refresh_tracking_count(db);
        self.maybe_show_select_tip(db);
    }

    pub fn on_manga_details_loaded(&mut self, mut manga: MangaItem, error: Option<String>, db: &MangaDb) {
        manga.decode_site_text();
        if let Some(err) = error {
            if let Some(m) = self.detail_manga.as_ref() {
                let retry = AppCmd::FetchMangaDetails { source_id: m.source_id, manga_url: m.url.clone(), manga_title: m.title.clone() };
                if self.capture_browser_check(&err, retry) { return; }
            }
            self.detail_error = Some(plain_module_error(&err));
            return;
        }
        if let Ok(saved) = db.upsert_manga(&manga) {
            if self.detail_manga.as_ref().is_some_and(|d| d.source_id == saved.source_id && d.url == saved.url) {
                self.detail_manga = Some(saved);
                self.refresh_secure_screen();
            }
        }
    }

    pub fn on_chapters_loaded(
        &mut self,
        source_id: i64,
        manga_url: &str,
        mut chapters: Vec<ChapterItem>,
        error: Option<String>,
        now_ms: i64,
        db: &MangaDb,
    ) {
        if self.screen == Screen::MangaDetail && self.detail_manga.as_ref().is_some_and(|m| m.source_id == source_id && m.url == manga_url) {
            if let Some(raw) = error.as_deref() {
                let title = self.detail_manga.as_ref().map(|m| m.title.clone()).unwrap_or_default();
                if self.capture_browser_check(raw, AppCmd::FetchChapters { source_id, manga_url: manga_url.into(), manga_title: title, background: false }) { return; }
            }
        }
        chapters.iter_mut().for_each(ChapterItem::decode_site_text);
        if self.bulk_on_chapters(source_id, manga_url, &chapters, &error, now_ms, db) {
            return;
        }
        // Fetching a candidate only prepares a preview. Even a late response
        // cannot commit a migration after the reader dismissed the sheet.
        if let Some(mc) = self.migrate_confirm.as_mut().filter(|mc| {
            mc.preview.is_none() && mc.new_manga.source_id == source_id && mc.new_manga.url == manga_url
        }) {
            if let Some(err) = error {
                self.migrate_confirm = None;
                self.toast(self.tr("Could not check the new source. {error}").replace("{error}", &plain_module_error(&err)));
                return;
            }
            if chapters.is_empty() {
                self.migrate_confirm = None;
                self.toast(self.tr("The new source returned no chapters or episodes. Your library is unchanged."));
                return;
            }
            let Ok(old) = db.list_chapters(mc.old_manga.id) else {
                self.migrate_confirm = None;
                self.toast(self.tr("Could not check your saved progress. Your library is unchanged."));
                return;
            };
            let mut preview = MigrationPreview { chapters, matched: 0, uncertain: 0, missing: 0 };
            for (_, result) in crate::db::progress_plan(&old, &preview.chapters) {
                use crate::db::ProgressMatch::*;
                match result {
                    Matched(_) => preview.matched += 1,
                    Uncertain => preview.uncertain += 1,
                    Missing => preview.missing += 1,
                }
            }
            mc.preview = Some(preview);
            return;
        }

        let is_detail = self.detail_manga.as_ref().is_some_and(|m| m.source_id == source_id && m.url == manga_url);
        if self.check_writes_elsewhere && !is_detail && self.awaits_check_answer(source_id, manga_url) {
            // Saved on the host's own thread; the drawing thread does not wait for the database.
            self.cmds.push(AppCmd::SaveCheckAnswer(CheckAnswer { source_id, manga_url: manga_url.to_string(), chapters, error, now_ms }));
            return;
        }
        if let Some(err) = error {
            if is_detail {
                self.detail_loading = false;
                self.detail_error = Some(plain_module_error(&err));
            }
            if let Some(p) = self.player.as_mut().filter(|p| p.waiting_episodes_refresh && p.manga.source_id == source_id && p.manga.url == manga_url) {
                p.waiting_episodes_refresh = false;
                p.loading = false;
                p.error = p.refresh_fallback_error.take().or_else(|| Some(plain_module_error(&err)));
                p.osd_visible = true;
            }
            let (id, title) =
                db.get_manga_by_source_url(source_id, manga_url).ok().flatten().map(|m| (m.id, m.title)).unwrap_or_default();
            self.note_library_sync(source_id, manga_url, id, title, Err(err), db);
            return;
        }
        if is_detail {
            self.detail_loading = false;
        }
        if let Ok(Some(saved)) = db.get_manga_by_source_url(source_id, manga_url) {
            let saved_id = saved.id;
            let added = db.refresh_chapters(saved_id, &chapters, now_ms).map_err(|e| {
                log::warn!("a title's chapters could not be saved: {e}");
                format!("Could not save the chapters: {e}")
            });
            if let Err(reason) = &added {
                if is_detail {
                    self.detail_error = Some(reason.clone());
                }
            }
            self.note_library_sync(source_id, manga_url, saved_id, saved.title.clone(), added, db);
            let detail_open = self.detail_manga.as_ref().is_some_and(|d| d.id == saved_id || (d.source_id == source_id && d.url == manga_url));
            let player_open = self.player.as_ref().is_some_and(|p| p.manga.id == saved_id || (p.manga.source_id == source_id && p.manga.url == manga_url));
            let fresh_chapters = if detail_open || player_open { Some(db.list_chapters(saved_id).unwrap_or_default()) } else { None };
            if detail_open {
                self.detail_chapters = fresh_chapters.clone().unwrap_or_default();
                self.detail_manga = db.get_manga_by_id(saved_id).unwrap_or(Some(saved));
                self.refresh_secure_screen();
                self.maybe_show_select_tip(db);
            }
            if player_open {
                let mut retry_video = false;
                let mut old_url = String::new();
                if let (Some(fresh), Some(p)) = (fresh_chapters, self.player.as_mut()) {
                    let old_ep = p.episode().clone();
                    let matched = fresh
                        .iter()
                        .position(|c| c.id == old_ep.id)
                        .or_else(|| fresh.iter().position(|c| c.url == old_ep.url))
                        .or_else(|| (old_ep.chapter_number >= 0.0).then(|| fresh.iter().position(|c| c.chapter_number == old_ep.chapter_number && c.scanlator == old_ep.scanlator)).flatten())
                        .or_else(|| (old_ep.chapter_number >= 0.0).then(|| fresh.iter().position(|c| c.chapter_number == old_ep.chapter_number)).flatten())
                        .or_else(|| fresh.iter().position(|c| c.name == old_ep.name));
                    if let Some(ni) = matched {
                        p.episodes = fresh;
                        p.episode_idx = ni;
                    }
                    if p.waiting_episodes_refresh {
                        p.waiting_episodes_refresh = false;
                        let fallback = p.refresh_fallback_error.take();
                        if matched.is_some_and(|ni| p.episodes[ni].url != old_ep.url) {
                            old_url = old_ep.url;
                            p.servers.clear();
                            p.current = None;
                            p.refetched = false;
                            p.tried_hosters.clear();
                            p.tried_videos.clear();
                            p.error = None;
                            p.loading = true;
                            retry_video = true;
                        } else {
                            p.loading = false;
                            p.error = fallback.or_else(|| Some("HTTP error 404".into()));
                            p.osd_visible = true;
                        }
                    }
                }
                if retry_video {
                    self.video_links.remove(&(source_id, old_url));
                    self.request_episode_videos();
                }
            }
            // A library update answers hundreds of times; rebuilding the whole list for
            // each answer stalls the screen, so do it at most every 1.5 s (and on the writer
            // thread when available so opening a title never freezes the UI thread).
            let throttled = self.lib_sync.is_some() && self.clock_ms.saturating_sub(self.lib_reload_ms) < 1500;
            if !throttled {
                self.lib_reload_ms = self.clock_ms;
                if self.check_writes_elsewhere {
                    self.ask_library_read(false);
                } else {
                    self.reload_library(db);
                    if self.private_unlocked {
                        self.reload_private_library(db);
                    }
                    self.private_count = db.count_private_library(self.kind());
                }
            }
        } else if is_detail {
            // Preview opened without pre-upserting (e.g. hold-click on MigrateSearch):
            // persist now as non-library and show fresh chapters immediately.
            if let Some(m) = self.detail_manga.clone() {
                if let Ok(saved) = db.upsert_manga(&m) {
                    let _ = db.refresh_chapters(saved.id, &chapters, now_ms);
                    self.detail_chapters = db.list_chapters(saved.id).unwrap_or(chapters);
                    self.detail_manga = db.get_manga_by_id(saved.id).unwrap_or(Some(saved));
                } else {
                    self.detail_chapters = chapters;
                }
                self.refresh_secure_screen();
                self.maybe_show_select_tip(db);
            }
        }
    }

    pub fn toggle_detail_library(&mut self, db: &MangaDb) {
        let Some(m) = self.detail_manga.as_mut() else { return };
        let next = !m.in_library;
        let cat = if next { self.active_category.unwrap_or(0) } else { 0 };
        let id = m.id;
        if db.set_in_library(m.id, next, cat).is_ok() {
            m.in_library = next;
            m.category_id = cat;
            if !next {
                m.is_private = false;
            }
            self.reload_library(db);
            if self.private_unlocked {
                self.reload_private_library(db);
            }
            self.private_count = db.count_private_library(self.kind());
            self.refresh_secure_screen();
            self.toast(if next { self.tr("Added to Library") } else { self.tr("Removed from Library") });
            if next {
                self.tracking_after_library_add(id, db);
            }
        }
    }

    /// 0 while the Manga side is showing, 1 for Anime.
    pub fn kind(&self) -> i32 {
        self.settings.media_kind.as_i32()
    }

    pub fn media_kind(&self) -> MediaKind {
        self.settings.media_kind
    }

    /// Flips the whole app between its Manga and Anime sides and saves the choice.
    pub fn set_media_kind(&mut self, kind: MediaKind, db: &MangaDb) {
        self.settings.media_kind = kind;
        let _ = db.save_settings(&self.settings);
        self.reload_library(db);
        if self.private_unlocked {
            self.reload_private_library(db);
        }
        self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
        self.updates_generation += 1;
        self.refresh_checked_ms(db);
        self.reload_history(db, self.kind());
        self.private_count = db.count_private_library(self.kind());
        self.scroll_y = 0.0;
        self.ext_view_cache = None;
        self.ext_meta_cache = None;
        // A search typed on one side's extensions means nothing on the other's, unless the side is
        // switched on the Extensions page itself (its tabs): there the typed text stays.
        if !self.ext_query.is_empty() && !self.ext_page_open() {
            self.ext_query.clear();
            self.close_inline_search();
        }
    }

    /// The MANGA | ANIME pill that takes the title's place on the main headers.
    /// Room for a main tab's name ("Library", "History"...) at the left of its header.
    pub fn main_title_slot(&self) -> f32 {
        let d = self.density;
        if self.media_switch_below() || self.desk_switch_wraps() {
            // The switch has its own row: the title has what the controls leave.
            let right = self.header_rects().trailing.map_or(self.content_left() + self.content_width(), |t| t.x);
            return (right - self.content_left()).max(1.0);
        }
        if self.modern() || self.desktop {
            // Modern: the big title only when the switch, set against the buttons, leaves it
            // room. Classic on a computer sets it there too, the board's way.
            let _ = d;
            return (self.media_switch_rect().x - self.content_left()).max(1.0);
        }
        // Too narrow for name, switch and icons (a small phone at a large interface
        // size): the name goes, since the bottom tabs already show which page this is.
        if self.content_width() < 358.0 * d {
            0.0
        } else {
            100.0 * d
        }
    }

    /// Modern header title size in dp: 26, else 22, else 20, the largest that fits beside
    /// the switch. `w26` is the title's width when drawn at 26 dp.
    pub fn header_title_dp(&self, w26: f32) -> f32 {
        let d = self.density;
        // From the title's line (16 in) to the switch, less the 12 dp gap.
        let room = (self.main_title_slot() - 28.0 * d).max(0.0);
        if w26 <= room {
            glass_parts::MAIN_TITLE_DP
        } else if w26 * 22.0 / 26.0 <= room {
            22.0
        } else {
            20.0
        }
    }

    /// Width of the buttons at the right of a main header (Classic; Modern's come from
    /// [AppState::header_rects]).
    fn header_right_w(&self) -> f32 {
        let d = self.density;
        match self.screen {
            Screen::Main(MainTab::Library) if !self.desktop => 106.0 * d,
            Screen::Main(MainTab::Library) => 158.0 * d,
            Screen::Main(MainTab::Updates) => 56.0 * d,
            Screen::Main(MainTab::History) => 86.0 * d,
            Screen::Main(MainTab::Browse) if self.browse_subtab != BrowseSubTab::Migrate => 140.0 * d,
            _ => 12.0 * d,
        }
    }

    /// The Manga | Anime switch, just right of the screen's name (Modern: a 36 dp segmented
    /// control just left of the header's controls, 12 dp from them).
    pub fn media_switch_rect(&self) -> Rect {
        let d = self.density;
        if let Some(sw) = self.library_flow_layout().and_then(|f| f.switch) {
            return sw;
        }
        if self.media_switch_below() {
            // The segmented control under the title row: 12 under the controls (8 on a short
            // screen), margins 16. It scrolls away with the page.
            let h = glass_parts::SEG_H_DP * d;
            return Rect::new(self.content_left() + glass_parts::SIDE_DP * d, self.header_bottom() + self.switch_gap() - self.pin_scroll(), (self.content_width() - 2.0 * glass_parts::SIDE_DP * d).max(1.0), h);
        }
        if self.desk_modern_page() {
            // A computer: the switch right after the title (the board's), 220 wide; on a row of
            // its own under the header when there is no room.
            let h = glass_parts::SEG_H_DP * d;
            let w = DESK_SWITCH_W_DP * d;
            // On the main tabs it goes up with the title.
            let dy = self.big_title_dy();
            if self.desk_switch_wraps() {
                return Rect::new(self.content_left() + glass_parts::SIDE_DP * d, self.top_ins + 54.0 * d + DESK_WRAP_GAP_DP * d + dy, w, h);
            }
            let hr = self.header_rects();
            let title_w = match self.header_title_width.1 {
                m if m > 0.0 => m,
                _ => match self.screen { Screen::Main(t) => self.tr(t.label()).chars().count() as f32 * 15.0 * d, _ => 0.0 },
            };
            // On the main tabs the title has one slot for every tab, so the switch never moves.
            let title_w = if matches!(self.screen, Screen::Main(_)) { title_w.max(DESK_TITLE_SLOT_DP * d).max(self.main_title_widest.1) } else { title_w };
            return Rect::new(hr.title_x + title_w + glass_parts::HEADER_GAP_DP * d + 1.0, glass_parts::header_cy(self.top_ins, d) - h * 0.5 + dy, w, h);
        }
        if self.modern() {
            let (w, h) = (MODERN_SWITCH_W_DP * d, glass_parts::SEG_H_DP * d);
            let right = self.header_rects().trailing.map_or(self.content_left() + self.content_width() - glass_parts::SIDE_DP * d, |t| t.x) - glass_parts::HEADER_GAP_DP * d;
            let x = (right - w).max(self.content_left() + 12.0 * d);
            return Rect::new(x, glass_parts::header_cy(self.top_ins, d) - h * 0.5, w, h);
        }
        if self.desktop {
            // The board's Classic computer header: the switch at the right, 6 dp before the buttons.
            let w = 132.0 * d;
            let x = (self.content_left() + self.content_width() - self.header_right_w() - 6.0 * d - w).max(self.content_left() + 12.0 * d);
            return Rect::new(x, self.top_ins + 12.0 * d, w, 30.0 * d);
        }
        let x = self.main_title_slot().max(12.0 * d);
        Rect::new(self.content_left() + x, self.top_ins + 12.0 * d, 108.0 * d, 30.0 * d)
    }

    /// True on the screens whose header shows the Manga / Anime pill.
    pub fn shows_media_switch(&self) -> bool {
        // The Extensions page is an opened page: Back and its name, no Manga | Anime control.
        if self.ext_page_open() {
            return false;
        }
        matches!(
            self.screen,
            Screen::Main(MainTab::Library) | Screen::Main(MainTab::Updates) | Screen::Main(MainTab::History) | Screen::Main(MainTab::Browse)
        )
    }

    /// "episodes" on an anime's page, "chapters" on a manga's.
    pub fn detail_unit_plural(&self) -> &'static str {
        if self.detail_manga.as_ref().is_some_and(|m| m.kind == 1) { "episodes" } else { "chapters" }
    }

    /// The chapter the Start / Continue button opens: the one left part way (the latest in the
    /// series when there are several), else the oldest unread one.
    pub fn detail_fab_target(&self) -> Option<(Vec<ChapterItem>, usize)> {
        let chs = self.deduped_detail_chapters();
        if chs.is_empty() {
            return None;
        }
        // The list is newest first, so the first hit is the latest in the series.
        let part_way = chs.iter().position(|c| !c.read && (c.last_page_read > 0 || c.position_ms > 0));
        let target = part_way.or_else(|| chs.iter().rposition(|c| !c.read)).unwrap_or(0);
        Some((chs, target))
    }

    /// The words on that button: what it does and which chapter, with the page when the
    /// chapter was left part way: "Continue reading · Ch 1, page 4".
    pub fn detail_fab_label(&self) -> String {
        let (start, end) = self.detail_fab_label_parts();
        start + &end
    }

    /// The button's words split where a long chapter name may be shortened: the end
    /// (", page 4", or nothing) is always shown whole.
    pub fn detail_fab_label_parts(&self) -> (String, String) {
        let started = self.detail_chapters.iter().any(|c| c.last_page_read > 0 || c.read || c.position_ms > 0);
        let anime = self.detail_manga.as_ref().is_some_and(|m| m.kind == 1);
        let verb = match (started, anime) {
            (true, false) => self.tr("Continue reading"),
            (true, true) => self.tr("Continue watching"),
            (false, false) => self.tr("Start reading"),
            (false, true) => self.tr("Start watching"),
        };
        let Some((chs, i)) = self.detail_fab_target() else { return (verb.to_string(), String::new()) };
        let ch = &chs[i];
        // An episode called only "3" reads better as "Episode 3".
        let name = if anime && ch.name.trim().parse::<f32>().is_ok() { format!("Episode {}", ch.name.trim()) } else { ch.name.clone() };
        let end = if !anime && !ch.read && ch.last_page_read > 0 { format!(", page {}", ch.last_page_read + 1) } else { String::new() };
        (format!("{verb} · {name}"), end)
    }

    /// Where the Start / Continue button sits, if the title has chapters. A wide window
    /// puts it under the cover in the left panel; a phone docks it full width along the
    /// bottom, so it never sits on top of a row's buttons (the list stops above it).
    pub fn detail_fab_rect(&self) -> Option<Rect> {
        // The glass page has its main button in the page, not docked.
        if self.detail_chapters.is_empty() || self.selecting_chapters() || self.title_flow_on() {
            return None;
        }
        let d = self.density;
        if self.detail_is_two_pane() {
            let bottom = self.height - self.bot_ins - 16.0 * d;
            let w = self.detail_left_pane_w() - 32.0 * d;
            return Some(Rect::new(16.0 * d, bottom - 48.0 * d, w, 48.0 * d));
        }
        let h = 56.0 * d;
        Some(Rect::new(0.0, self.height - self.bot_ins - h, self.width, h))
    }

    /// The lower edge of a short message: above the Start button on a title's page,
    /// near the bottom everywhere else.
    pub fn toast_bottom(&self) -> f32 {
        let d = self.density;
        let low = if self.floating_bar() { self.nav_bar_rect().y - 12.0 * d } else { self.height - self.bot_ins - 60.0 * d };
        match (self.screen == Screen::MangaDetail).then(|| self.detail_fab_rect()).flatten() {
            Some(fab) => low.min(fab.y - 12.0 * d),
            None => low,
        }
    }

    /// How long a message stays up: longer ones and errors get time to be read.
    pub fn toast_secs(msg: &str) -> u64 {
        let lower = msg.to_lowercase();
        let error = ["fail", "couldn't", "can't", "cannot", "error", "http ", "not found", "too long"]
            .iter()
            .any(|w| lower.contains(w));
        let by_length = 3 + msg.chars().count().saturating_sub(40) as u64 / 20;
        by_length.max(if error { 6 } else { 3 }).min(10)
    }

    /// Left edge of the settings gear on a Browse → Sources row (40dp wide),
    /// just left of the Latest button or the arrow.
    /// MANGA, ANIME or MANGA + ANIME for a repo, from the extensions it lists;
    /// empty while its list has not loaded.
    pub fn repo_kind_label(&self, repo: &ExtensionRepo) -> &'static str {
        let (mut manga, mut anime) = (false, false);
        for e in self.repo_extensions.iter().filter(|e| e.belongs_to_repo(&repo.url)) {
            if e.kind == 1 { anime = true } else { manga = true }
        }
        match (manga, anime) {
            (true, true) => "Manga + anime",
            (true, false) => "Manga",
            (false, true) => "Anime",
            (false, false) => "",
        }
    }

    /// Whether an added list gives extensions for the side showing. A list that hasn't
    /// loaded yet counts, so the box doesn't flash up while lists come in.
    pub fn side_has_repo(&self) -> bool {
        let anime = self.media_kind() == MediaKind::Anime;
        self.repos.iter().filter(|r| !self.repo_is_incompatible(r)).any(|r| match self.repo_kind_label(r) {
            "" | "Manga + anime" => true,
            "Anime" => anime,
            _ => !anime,
        })
    }

    /// Goes up each time the library list is read again (for the host's timing log).
    pub fn list_generation(&self) -> u64 {
        self.list_generation
    }

    /// Reloads the library; with DEDUP on, badges count each chapter once.
    pub(crate) fn reload_library(&mut self, db: &MangaDb) {
        // The same read the host's thread makes during a check (`read_library`).
        self.library = library_list(db, self.kind(), self.settings.dedup_chapters, false);
        self.list_generation += 1;
        self.other_side_count = db.count_library(1 - self.kind());
        self.reload_continue_items(db);
    }

    /// "2 manga · 1 anime", for the More page: both sides, whichever shows. Only the counts and
    /// their labels, so a big library still fits the line.
    pub fn library_summary(&self) -> String {
        let (here, there) = (self.library.len(), self.other_side_count);
        let (manga, anime) = if self.kind() == 1 { (there, here) } else { (here, there) };
        match (manga, anime) {
            (0, 0) => "Nothing in your library yet".into(),
            (m, 0) => format!("{m} manga"),
            (0, a) => format!("{a} anime"),
            (m, a) => format!("{m} manga · {a} anime"),
        }
    }

    /// [AppState::library_summary], kept until the counts change (More draws it every frame).
    pub fn library_summary_words(&self) -> std::rc::Rc<str> {
        let key = (self.library.len(), self.other_side_count, self.kind());
        if let Some((a, b, c, s)) = self.more_summary.borrow().as_ref() {
            if (*a, *b, *c) == key {
                return s.clone();
            }
        }
        let s: std::rc::Rc<str> = self.library_summary().into();
        *self.more_summary.borrow_mut() = Some((key.0, key.1, key.2, s.clone()));
        s
    }

    /// On an empty side, the button that switches to the side with titles.
    pub fn other_side_label(&self) -> Option<String> {
        (self.other_side_count > 0).then(|| {
            let side = if self.kind() == 1 { "Manga" } else { "Anime" };
            format!("Switch to {side} · {}", titles_label(self.other_side_count))
        })
    }

    /// The two buttons under an empty Library: Browse sources, then the other side (or
    /// Restore backup when both sides are empty).
    pub fn empty_library_buttons(&self) -> [Rect; 2] {
        if let Some(e) = self.empty_library_layout() {
            return [e.open, e.second];
        }
        let d = self.density;
        let top = self.library_grid_top();
        let view_h = (self.bottom_bar_top() - top).max(1.0);
        let (cx, cw) = (self.content_left(), self.content_width());
        let y = top + view_h * 0.40 + 64.0 * d;
        if cw / d < 480.0 {
            // A narrow phone: one above the other, so the longer label fits.
            let w = cw - 32.0 * d;
            return [Rect::new(cx + 16.0 * d, y, w, 44.0 * d), Rect::new(cx + 16.0 * d, y + 56.0 * d, w, 44.0 * d)];
        }
        let w = (cw - 48.0 * d) * 0.5;
        [Rect::new(cx + 16.0 * d, y, w, 44.0 * d), Rect::new(cx + 32.0 * d + w, y, w, 44.0 * d)]
    }

    fn reload_private_library(&mut self, db: &MangaDb) {
        self.private_library = library_list(db, self.kind(), self.settings.dedup_chapters, true);
        self.list_generation += 1;
    }

    pub fn set_dedup_chapters(&mut self, on: bool, db: &MangaDb) {
        self.settings.dedup_chapters = on;
        let _ = db.save_settings(&self.settings);
        self.reload_library(db);
        if self.private_unlocked {
            self.reload_private_library(db);
        }
    }

    /// Opens the player on an anime episode and asks the extension for its servers. An add-on
    /// episode started from a page lists its versions over that page first.
    pub fn open_player(&mut self, manga: MangaItem, episodes: Vec<ChapterItem>, idx: usize) {
        if episodes.get(idx).is_some_and(|ep| self.pick_on_page(&manga, ep)) {
            self.open_pre_pick(manga, episodes, idx);
            return;
        }
        self.open_player_with(manga, episodes, idx, None);
    }

    /// The player opens at once, whatever the title is (the version list, if any, is in it).
    pub(crate) fn open_player_now(&mut self, manga: MangaItem, episodes: Vec<ChapterItem>, idx: usize) {
        self.open_player_with(manga, episodes, idx, None);
    }

    /// Opens the player; with `servers` (the versions the page's pick fetched) nothing is
    /// fetched again.
    pub(crate) fn open_player_with(&mut self, manga: MangaItem, episodes: Vec<ChapterItem>, idx: usize, servers: Option<Vec<crate::player::Server>>) {
        let Some(ep) = episodes.get(idx) else { return };
        self.close_jump_list();
        let url = ep.url.clone();
        let downloaded = ep.downloaded_path.clone();
        let source_id = manga.source_id;
        let back = if self.screen == Screen::Player {
            self.player.as_ref().map(|p| p.return_to.clone()).unwrap_or(Screen::MangaDetail)
        } else {
            self.screen.clone()
        };
        let was_pip = self.player.as_ref().is_some_and(|p| p.pip);
        // The next episode in the same session keeps what the rotate button chose.
        let upright_lock = self.player.as_ref().and_then(|p| p.upright_lock);
        if self.player.is_some() {
            self.cmds.push(AppCmd::StopPlayer);
        } else {
            self.cmds.push(AppCmd::PlayerScreen { on: true });
        }
        let mut player = crate::player::PlayerState::new(manga, episodes, idx, back);
        // The drawing keeps the last subtitle it parsed under its number: a new player must not
        // count its numbers from zero again and meet one it still holds.
        self.player_sessions += 1;
        player.sub_gen = self.player_sessions << 32;
        self.player = Some(player);
        if let Some(p) = self.player.as_mut() {
            p.pip = was_pip;
            p.upright_lock = upright_lock;
        }
        self.screen = Screen::Player;
        self.refresh_secure_screen();
        if let (Some(servers), Some(p)) = (servers, self.player.as_mut()) {
            p.servers = servers;
            p.loading = false;
            return;
        }
        let saved = self
            .video_links
            .get(&(source_id, url.clone()))
            .filter(|s| s.saved_at.elapsed() < crate::player::LINK_TTL)
            .cloned();
        if downloaded.is_empty()
            && let Some(saved) = saved
            && let Some(p) = self.player.as_mut()
        {
            p.servers = saved.servers;
            p.current = Some(saved.current);
            p.from_saved_links = true;
            self.start_video(saved.video);
        } else if downloaded.is_empty() {
            self.cmds.push(AppCmd::FetchVideos { source_id, episode_url: url });
        } else {
            self.cmds.push(AppCmd::LoadDownloadedEpisode { path: downloaded });
        }
    }

    /// An upscaler is worth running when the picture is shown at 1.2x its height or more
    /// (the rule Anime4K's own shaders use).
    pub fn anime4k_worth_it(video_h: i32, shown_h: f32) -> bool {
        video_h > 0 && shown_h >= video_h as f32 * 1.2
    }

    fn is_not_found_error(raw: &str) -> bool {
        let low = raw.to_ascii_lowercase();
        if low.contains("not found") {
            return true;
        }
        let bytes = low.as_bytes();
        let mut i = 0;
        while let Some(pos) = low[i..].find("404") {
            let start = i + pos;
            let end = start + 3;
            let prev_digit = start > 0 && bytes[start - 1].is_ascii_digit();
            let next_digit = end < bytes.len() && bytes[end].is_ascii_digit();
            if !prev_digit && !next_digit {
                return true;
            }
            i = end;
        }
        false
    }

    /// Kotlin's answer to `FetchVideos`: pick a video and resolve it.
    pub fn on_videos_loaded(&mut self, json: &str, err: &str) {
        if let Some(p) = self.player.as_ref() {
            let retry = AppCmd::FetchVideos { source_id: p.manga.source_id, episode_url: p.episode().url.clone() };
            if self.capture_browser_check(err, retry) { return; }
        }
        if self.on_pre_pick_answer(json, err) {
            return;
        }
        if !err.is_empty() {
            let refresh_cmd = self
                .player
                .as_mut()
                .filter(|p| {
                    !p.refreshed_episodes
                        && !crate::addons::is_torrentio_source(p.manga.source_id)
                        && p.episode().downloaded_path.is_empty()
                        && Self::is_not_found_error(err)
                })
                .map(|p| {
                    p.refreshed_episodes = true;
                    p.waiting_episodes_refresh = true;
                    p.refresh_fallback_error = Some(plain_module_error(err));
                    p.error = None;
                    p.loading = true;
                    AppCmd::FetchChapters {
                        source_id: p.manga.source_id,
                        manga_url: p.manga.url.clone(),
                        manga_title: p.manga.title.clone(),
                        background: false,
                    }
                });
            if let Some(cmd) = refresh_cmd {
                self.cmds.push(cmd);
                return;
            }
        }
        let Some(p) = self.player.as_mut() else { return };
        p.servers = crate::player::parse_servers(json);
        p.loading = false;
        if !err.is_empty() {
            p.error = Some(plain_module_error(err));
            p.osd_visible = true;
            return;
        }
        self.play_or_look_further();
    }

    /// Starts the best video on offer. With none: loads an on-demand server not yet
    /// tried, else asks for the list once more (sites hide their own failures behind an
    /// empty list), else says so and waits for a tap on the message.
    pub(crate) fn play_or_look_further(&mut self) {
        // The Torrentio add-on's episodes list the versions first and wait for a pick.
        if self.versions_first() && !self.version_rows().is_empty() {
            if let Some(p) = self.player.as_mut() {
                p.error = None;
                p.loading = false;
            }
            self.open_versions_list();
            return;
        }
        let quality = self.settings.player_quality.clone();
        let Some(p) = self.player.as_mut() else { return };
        if let Some((s, v)) = crate::player::pick_video(&p.servers, &quality) {
            p.error = None;
            p.loading = true;
            p.current = Some((s, v));
            let video = p.servers[s].videos[v].clone();
            if video.token.starts_with(crate::player::LOCAL_TOKEN) {
                self.start_video(video);
            } else {
                p.torrent_hash = ui_versions::token_hash(&video.token).map(str::to_string);
                p.torrent = None;
                p.torrent_line.clear();
                p.torrent_poll_at = 0;
                self.cmds.push(AppCmd::ResolveVideo { token: video.token });
            }
            return;
        }
        if let Some(token) = p
            .servers
            .iter()
            .find(|s| s.lazy && s.videos.is_empty() && !p.tried_hosters.contains(&s.token))
            .map(|s| s.token.clone())
        {
            p.tried_hosters.push(token.clone());
            p.loading = true;
            self.cmds.push(AppCmd::LoadHoster { token });
            return;
        }
        if !p.refetched {
            p.refetched = true;
            p.loading = true;
            p.tried_hosters.clear();
            p.tried_videos.clear();
            self.request_episode_videos();
            return;
        }
        p.loading = false;
        p.error = Some("The site sent no video for this episode. It may be busy.".into());
        p.osd_visible = true;
    }

    /// Asks for the open episode's videos: from disk when downloaded, else from the extension.
    pub(crate) fn request_episode_videos(&mut self) {
        let Some(p) = self.player.as_ref() else { return };
        let ep = p.episode();
        let cmd = if ep.downloaded_path.is_empty() {
            AppCmd::FetchVideos { source_id: p.manga.source_id, episode_url: ep.url.clone() }
        } else {
            AppCmd::LoadDownloadedEpisode { path: ep.downloaded_path.clone() }
        };
        self.cmds.push(cmd);
    }

    /// A saved link (or a server handle saved with it) stopped working: forget it and
    /// fetch fresh links, carrying on from where playback was.
    fn replace_saved_links(&mut self) {
        let Some(p) = self.player.as_mut() else { return };
        self.video_links.remove(&(p.manga.source_id, p.episode().url.clone()));
        p.from_saved_links = false;
        if p.position_ms > 0 {
            p.resume_ms = p.position_ms;
        }
        p.started = false;
        p.servers.clear();
        p.current = None;
        p.error = None;
        p.loading = true;
        p.refetched = false;
        p.tried_hosters.clear();
        p.tried_videos.clear();
        self.request_episode_videos();
    }

    /// Kotlin's answer to `ResolveVideo`: start playing it.
    pub fn on_video_resolved(&mut self, json: &str, err: &str) {
        if let Some(token) = self.player.as_ref().and_then(|p| p.current_video()).map(|v| v.token.clone()) {
            if self.capture_browser_check(err, AppCmd::ResolveVideo { token }) { return; }
        }
        if !err.is_empty() && self.player.as_ref().is_some_and(|p| p.from_saved_links) {
            self.replace_saved_links();
            return;
        }
        let Some(p) = self.player.as_mut() else { return };
        p.loading = false;
        if !err.is_empty() {
            p.error = Some(plain_module_error(err));
            p.osd_visible = true;
            p.buffering = false;
            return;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return };
        let video = crate::player::parse_video(&v);
        // An external extension resolved to a magnet: URI (`parse_video` rewrote it to a `tio|`
        // token with empty URL): hand it to the built-in Torrentio add-on to stream.
        if Self::is_addon_token(&video.token) && video.url.is_empty() {
            if let Some((si, vi)) = p.current {
                p.servers[si].videos[vi].token = video.token.clone();
            }
            p.loading = true;
            p.torrent_hash = ui_versions::token_hash(&video.token).map(str::to_string);
            p.torrent = None;
            p.torrent_line.clear();
            p.torrent_poll_at = 0;
            self.cmds.push(AppCmd::ResolveVideo { token: video.token });
            return;
        }
        // A version that was picked and then left for another: its answer is not wanted.
        if Self::is_addon_token(&video.token) && p.current_video().is_some_and(|c| c.token != video.token) {
            p.loading = true;
            return;
        }
        self.start_video(video);
    }

    /// Plays a video that has its address: a resolved one, or a downloaded file.
    pub(crate) fn start_video(&mut self, video: crate::player::VideoOption) {
        let Some(p) = self.player.as_mut() else { return };
        p.loading = false;
        if video.url.is_empty() {
            p.error = Some("The server gave no video address".into());
            p.osd_visible = true;
            return;
        }
        let pos = p.servers.iter().enumerate().find_map(|(si, s)| {
            s.videos.iter().position(|x| x.token == video.token).map(|vi| (si, vi))
        });
        // The add-on names the file; the list keeps the row's own words (quality, size, sharers).
        let mut video = video;
        if Self::is_addon_token(&video.token)
            && let Some((si, vi)) = pos
        {
            let row = &p.servers[si].videos[vi];
            (video.title, video.detail, video.bytes, video.sharers) = (row.title.clone(), row.detail.clone(), row.bytes, row.sharers);
            // The marks of the row (language, sound, subtitles) are the list's, not the file's.
            (video.languages, video.audio_kind, video.sub_languages) = (row.languages.clone(), row.audio_kind.clone(), row.sub_languages.clone());
        }
        if let Some((si, vi)) = pos {
            p.servers[si].videos[vi] = video.clone();
            p.current = Some((si, vi));
        }
        p.error = None;
        p.buffering = true;
        p.started = true;
        let title = format!("{} · {}", p.manga.title, p.episode().name);
        // Subtitles: the setting decides whether a track starts on; English first.
        p.sub_track = if self.settings.player_subs_on { crate::player::default_sub_track(&video.subtitles, false) } else { None };
        p.sub_text = None;
        p.sub_gen += 1;
        // What the last file held is not what this one holds: its player will say.
        p.file_tracks.clear();
        (p.file_sub, p.file_audio, p.file_sub_decided, p.file_audio_decided) = (None, None, false, false);
        if let Some(t) = p.sub_track.and_then(|i| video.subtitles.get(i)) {
            self.cmds.push(AppCmd::FetchSubtitle { url: t.url.clone(), headers: video.headers.clone() });
        }
        // An add-on's address is good for this run of the add-on only: it is never kept.
        if !video.token.starts_with(crate::player::LOCAL_TOKEN)
            && !Self::is_addon_token(&video.token)
            && let Some(current) = p.current
        {
            let key = (p.manga.source_id, p.episode().url.clone());
            // A link reused from before keeps its age, so it is not trusted for ever.
            let saved_at = self
                .video_links
                .get(&key)
                .filter(|s| s.video.url == video.url)
                .map(|s| s.saved_at)
                .unwrap_or_else(std::time::Instant::now);
            let servers = p.servers.clone();
            if self.video_links.len() >= 64
                && let Some(oldest) = self.video_links.iter().min_by_key(|(_, s)| s.saved_at).map(|(k, _)| k.clone())
            {
                self.video_links.remove(&oldest);
            }
            self.video_links.insert(key, crate::player::SavedLinks { servers, current, video: video.clone(), saved_at });
        }
        let Some(p) = self.player.as_ref() else { return };
        self.cmds.push(AppCmd::PlayVideo { url: video.url, headers: video.headers, resume_ms: p.resume_ms, title, audio: video.audio });
    }

    /// Android's player reporting its clock and picture size.
    pub fn on_playback_state(&mut self, playing: bool, buffering: bool, pos_ms: i64, dur_ms: i64, w: i32, h: i32, db: &MangaDb) {
        let Some(p) = self.player.as_mut() else { return };
        if !p.started {
            return;
        }
        p.playing = playing;
        // Numbers from an earlier stall are not today's: the next poll brings fresh ones.
        if p.buffering && !buffering && p.torrent.is_some() {
            p.torrent = None;
            p.torrent_line.clear();
            p.torrent_poll_at = 0;
            self.needs_redraw = true;
        }
        let Some(p) = self.player.as_mut() else { return };
        p.buffering = buffering;
        if pos_ms >= 0 {
            p.position_ms = pos_ms;
        }
        if dur_ms > 0 {
            p.duration_ms = dur_ms;
        }
        if w > 0 && h > 0 {
            p.video_w = w;
            p.video_h = h;
        }
        let idx = p.episode_idx.min(p.episodes.len().saturating_sub(1));
        let manga_id = p.manga.id;
        let ch_id = p.episodes.get(idx).map_or(0, |e| e.id);
        let is_private = p.manga.is_private;
        let incognito = self.settings.incognito_mode;
        self.usage_tracker.note_player_state(
            ui_player::wall_ms(),
            self.tz_offset_ms,
            playing,
            buffering,
            manga_id,
            ch_id,
            is_private,
            incognito,
            db,
        );
        self.player_progress(db, false);
    }

    /// The video engine's own short phrases, in words for the person.
    pub fn plain_playback_reason(msg: &str) -> String {
        match msg.trim().to_ascii_lowercase().as_str() {
            "loading failed" => "The video would not load".to_string(),
            "unrecognized file format" => "The video is in a format the player can't read".to_string(),
            _ => msg.to_string(),
        }
    }

    pub fn on_playback_error(&mut self, msg: &str) {
        let plain = Self::plain_playback_reason(msg);
        let msg = plain.as_str();
        if self.player.as_ref().is_some_and(|p| p.from_saved_links) {
            self.replace_saved_links();
            return;
        }
        // Another version of this episode may play: try it before showing a failure.
        let quality = self.settings.player_quality.clone();
        let addon = self.player.as_ref().is_some_and(|p| p.torrent_hash.is_some() || p.current_video().is_some_and(|v| Self::is_addon_token(&v.token)));
        if !addon
            && let Some(p) = self.player.as_mut()
            && let Some(cur) = p.current_video().map(|v| v.token.clone())
            && !cur.starts_with(crate::player::LOCAL_TOKEN)
        {
            if !p.tried_videos.contains(&cur) {
                p.tried_videos.push(cur);
            }
            if let Some((s, v)) = crate::player::next_video(&p.servers, &p.tried_videos, &quality) {
                if p.position_ms > 0 {
                    p.resume_ms = p.position_ms;
                }
                p.error = None;
                p.playing = false;
                p.buffering = false;
                p.loading = true;
                p.current = Some((s, v));
                let token = p.servers[s].videos[v].token.clone();
                self.cmds.push(AppCmd::ResolveVideo { token });
                return;
            }
        }
        let Some(p) = self.player.as_mut() else { return };
        p.error = Some(plain_module_error(msg));
        p.playing = false;
        p.buffering = false;
        p.loading = false;
        // The card comes with the way back showing, not behind a tap.
        p.osd_visible = true;
    }

    /// Leaves the player, saving where it stopped, and stops playback.
    /// The window is closing: the page being read and the spot in the episode are kept.
    pub fn on_closing(&mut self, db: &MangaDb) {
        let now = ui_player::wall_ms();
        self.player_progress(db, true);
        if self.screen == Screen::Reader && self.reader.as_ref().is_some_and(|r| !r.pages.is_empty()) {
            self.save_reader_progress(now, db);
        }
        self.on_usage_pause(now, db);
    }

    /// The chapter list's header buttons, left to right: hide repeats, unread only, sort.
    /// Their x and width in pixels; drawing and clicking both use this.
    pub fn detail_chip(&self, i: usize) -> (f32, f32) {
        let d = self.density;
        let widths = [DETAIL_CHIP_W[0] * d, DETAIL_CHIP_W[1] * d, DETAIL_CHIP_W[2] * d];
        let gap = 6.0 * d;
        let mut x = self.width - 14.0 * d;
        for j in (i..3).rev() {
            x -= widths[j];
            if j > i {
                x -= gap;
            }
        }
        (x, widths[i])
    }

    /// The words on those buttons.
    pub fn detail_chip_label(&self, i: usize) -> &'static str {
        let episodes = self.detail_unit_plural() == "episodes";
        match i {
            0 => "Hide repeats",
            1 if episodes => "Unwatched",
            1 => "Unread",
            _ if self.detail_chapters_asc => "Oldest first",
            _ => "Newest first",
        }
    }

    pub fn close_player(&mut self, db: &MangaDb) {
        self.close_jump_list();
        self.torrent_close();
        self.usage_tracker.pause_player(ui_player::wall_ms(), self.tz_offset_ms, db, true);
        self.player_progress(db, true);
        if self.converted_extensions { log::info!("video: progress saved before leaving player"); }
        if let Some(p) = self.player.take() {
            self.screen = p.return_to;
        }
        self.refresh_secure_screen();
        self.cmds.push(AppCmd::StopPlayer);
        self.cmds.push(AppCmd::PlayerScreen { on: false });
        self.refresh_after_watching(db);
        self.maybe_auto_sync(db);
    }

    pub fn open_reader(&mut self, manga: MangaItem, chapters: Vec<ChapterItem>, chapter_idx: usize) {
        if manga.kind == 1 {
            self.open_player(manga, chapters, chapter_idx);
            return;
        }
        let Some(ch) = chapters.get(chapter_idx) else { return };
        self.close_jump_list();
        // A mode picked for this manga wins; otherwise detect webtoons if allowed.
        let auto = manga.reader_mode.is_none() && self.settings.auto_webtoon;
        let mode = match manga.reader_mode.as_deref() {
            Some(m) => ReaderMode::from_str(m),
            None if auto && webtoon_by_tags_or_source(&manga.genre, &self.source_display_name(manga.source_id)) => {
                ReaderMode::Webtoon
            }
            None => self.settings.default_reader_mode,
        };
        let start_page = ch.last_page_read.max(0) as usize;
        let source_id = manga.source_id;
        let ch_url = ch.url.clone();
        let dl_path = ch.downloaded_path.clone();
        let from_download = self.read_from_download(ch.id, &dl_path);
        self.usage_tracker.start_reader_session(
            ui_player::wall_ms(),
            manga.id,
            ch.id,
            start_page,
            manga.is_private,
            self.settings.incognito_mode,
        );
        self.reader = Some(ReaderState {
            manga,
            chapters,
            chapter_idx,
            pages: Vec::new(),
            current_page: start_page,
            open_at_end: false,
            mode,
            hud_visible: false,
            hud_until: None,
            hud_over: false,
            hint: !self.settings.reader_hint_seen,
            loading_pages: true,
            page_list_since: Some(self.clock_ms),
            error: None,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            page_drag_x: 0.0,
            strip_scroll: 0.0,
            strip_max_scroll: 0.0,
            strip_vel: 0.0,
            page_sizes: HashMap::new(),
            requested_pages: HashSet::new(),
            page_pending: HashMap::new(),
            page_retry_at: HashMap::new(),
            page_attempts: HashMap::new(),
            page_reload_after: HashMap::new(),
            page_progress: HashMap::new(),
            page_errors: HashMap::new(),
            auto_webtoon: auto && mode != ReaderMode::Webtoon,
            strip_anchor: None,
            end_card: false,
            next_chapter: None,
            strip_chapter_end_y: 0.0,
            next_strip_start_y: None,
            strip_pull_top: 0.0,
            pending_finished_chapters: Vec::new(),
            pending_progress_save: false,
        });
        self.push_screen(Screen::Reader);
        if self.settings.keep_screen_on {
            self.cmds.push(AppCmd::SetKeepScreenOn(true));
        }
        self.cmds.push(AppCmd::CancelReaderPages);
        if from_download {
            let cmd = self.downloaded_pages_cmd(source_id, ch_url, dl_path);
            self.cmds.push(cmd);
        } else {
            self.cmds.push(AppCmd::FetchPageList { source_id, chapter_url: ch_url });
        }
    }

    pub fn queue_chapter_download(&mut self, ch: &ChapterItem) {
        if ch.id <= 0 || !ch.downloaded_path.is_empty() || self.downloading_chapters.contains_key(&ch.id) {
            return;
        }
        let Some(m) = self.detail_manga.as_ref() else { return };
        if m.source_id == LOCAL_SOURCE_ID {
            self.toast(self.tr("Local chapters are already on device"));
            return;
        }
        // The add-on streams and keeps no files: nothing of it ever reaches the queue.
        if !Self::source_keeps_files(m.source_id) {
            return;
        }
        if !self.has_installed_source(m.source_id) {
            self.toast(self.tr("Extension not installed"));
            return;
        }
        self.downloading_chapters.insert(ch.id, (0, 0));
        let m = m.clone();
        self.track_download(&m, ch);
        if m.kind == 1 {
            self.cmds.push(self.episode_download_cmd(m.source_id, m.id, ch));
            self.toast(self.tr("Downloading {name}...").replace("{name}", &ch.name));
            return;
        }
        self.cmds.push(AppCmd::DownloadChapter {
            source_id: m.source_id,
            manga_id: m.id,
            chapter_id: ch.id,
            chapter_url: ch.url.clone(),
            chapter_name: ch.name.clone(),
        });
        self.toast(self.tr("Downloading {name}...").replace("{name}", &ch.name));
    }

    /// Downloads the next `limit` unread chapters (oldest first) that aren't downloaded yet.
    pub fn queue_batch_download_unread(&mut self, limit: usize) {
        let Some(m) = self.detail_manga.as_ref() else { return };
        let anime = m.kind == 1;
        if m.source_id == LOCAL_SOURCE_ID {
            self.toast(self.tr("Local chapters are already on device"));
            return;
        }
        if !Self::source_keeps_files(m.source_id) {
            return;
        }
        if !self.has_installed_source(m.source_id) {
            self.toast(self.tr("Extension not installed"));
            return;
        }
        let source_id = m.source_id;
        let manga_id = m.id;
        let targets: Vec<ChapterItem> = self
            .deduped_detail_chapters()
            .into_iter()
            .rev()
            .filter(|c| c.id > 0 && !c.read && c.downloaded_path.is_empty() && !self.downloading_chapters.contains_key(&c.id))
            .take(limit)
            .collect();
        if targets.is_empty() {
            self.toast(if anime { self.tr("No unwatched episodes left to download") } else { self.tr("No unread chapters left to download") });
            return;
        }
        let n = targets.len();
        if anime {
            let m = self.detail_manga.clone().unwrap_or_default();
            for ch in &targets {
                self.downloading_chapters.insert(ch.id, (0, 0));
                self.track_download(&m, ch);
                self.cmds.push(self.episode_download_cmd(source_id, manga_id, ch));
            }
            self.toast(if n == 1 { self.tr("Downloading 1 unwatched episode...").to_string() } else { self.tr("Downloading {n} unwatched episodes...").replace("{n}", &n.to_string()) });
            return;
        }
        let m = self.detail_manga.clone().unwrap_or_default();
        for ch in targets {
            self.downloading_chapters.insert(ch.id, (0, 0));
            self.track_download(&m, &ch);
            self.cmds.push(AppCmd::DownloadChapter {
                source_id,
                manga_id,
                chapter_id: ch.id,
                chapter_url: ch.url,
                chapter_name: ch.name,
            });
        }
        self.toast(if n == 1 { self.tr("Downloading 1 unread chapter...").to_string() } else { self.tr("Downloading {n} unread chapters...").replace("{n}", &n.to_string()) });
    }

    pub fn delete_chapter_download(&mut self, ch: &ChapterItem, db: &MangaDb) {
        if ch.downloaded_path.is_empty() {
            return;
        }
        if self.translate_jobs.contains_key(&ch.id) {
            self.cancel_translate(ch.id, db);
        }
        self.translated_marks.borrow_mut().remove(&ch.id);
        self.cmds.push(AppCmd::DeleteDownloadedChapter {
            downloaded_path: ch.downloaded_path.clone(),
        });
        let _ = db.set_chapter_downloaded(ch.id, "");
        for dc in &mut self.detail_chapters {
            if dc.id == ch.id {
                dc.downloaded_path.clear();
            }
        }
        if let Some(r) = self.reader.as_mut() {
            for rc in &mut r.chapters {
                if rc.id == ch.id {
                    rc.downloaded_path.clear();
                }
            }
        }
        self.downloaded_manga_ids = db.list_downloaded_manga_ids();
        self.toast(self.tr("Deleted download: {name}").replace("{name}", &ch.name));
    }

    fn episode_download_cmd(&self, source_id: i64, manga_id: i64, ch: &ChapterItem) -> AppCmd {
        AppCmd::DownloadEpisode {
            source_id,
            manga_id,
            chapter_id: ch.id,
            episode_url: ch.url.clone(),
            episode_name: ch.name.clone(),
            quality: self.settings.player_quality.clone(),
        }
    }

    /// An episode row's download progress, reported in KB: (button label, line under the name).
    /// A negative `total_kb` is a guess (a stream's size is not known up front): it still
    /// gives the percent, but is not printed, since it drifts while the download runs.
    pub fn episode_download_text(done_kb: i32, total_kb: i32) -> (String, String) {
        let mb = |kb: i32| (kb.max(0) as f64 / 1024.0).round() as i64;
        if total_kb < 0 {
            let pct = (done_kb.max(0) as f64 * 100.0 / -(total_kb as f64)).floor().min(100.0) as i64;
            (format!("{pct}%"), format!("Downloading · {} MB", mb(done_kb)))
        } else if total_kb > 0 {
            let pct = (done_kb.max(0) as f64 * 100.0 / total_kb as f64).floor().min(100.0) as i64;
            (format!("{pct}%"), format!("Downloading · {} of {} MB", mb(done_kb), mb(total_kb)))
        } else if done_kb > 0 {
            ("...".into(), format!("Downloading · {} MB", mb(done_kb)))
        } else {
            ("...".into(), "Downloading".into())
        }
    }

    pub fn episode_download_text_tr(&self, done_kb: i32, total_kb: i32) -> (String, String) {
        let mb = |kb: i32| (kb.max(0) as f64 / 1024.0).round() as i64;
        let done_mb = mb(done_kb).to_string();
        if total_kb < 0 {
            let pct = (done_kb.max(0) as f64 * 100.0 / -(total_kb as f64)).floor().min(100.0) as i64;
            (format!("{pct}%"), crate::i18n::interpolate(self.tr("Downloading · {mb} MB"), &[("mb", &done_mb)]))
        } else if total_kb > 0 {
            let pct = (done_kb.max(0) as f64 * 100.0 / total_kb as f64).floor().min(100.0) as i64;
            (
                format!("{pct}%"),
                crate::i18n::interpolate(self.tr("Downloading · {done} of {total} MB"), &[("done", &done_mb), ("total", &mb(total_kb).to_string())]),
            )
        } else if done_kb > 0 {
            ("...".into(), crate::i18n::interpolate(self.tr("Downloading · {mb} MB"), &[("mb", &done_mb)]))
        } else {
            ("...".into(), self.tr("Downloading").into())
        }
    }

    /// The download button at the end of a chapter / episode row: download, delete, or
    /// for a running download show its progress, and cancel it on a second tap within 4 s.
    pub fn on_download_button(&mut self, ch: &ChapterItem, db: &MangaDb, now_ms: u64) {
        if !ch.downloaded_path.is_empty() {
            let question = if self.detail_unit_plural() == "episodes" { self.tr("Delete this downloaded episode?") } else { self.tr("Delete this downloaded chapter?") };
            self.ask_wipe(question.into(), ch.name.clone(), self.tr("Delete"), ui_history::Confirm::DeleteDownload(ch.id));
            return;
        }
        let Some(&(done, total)) = self.downloading_chapters.get(&ch.id) else {
            self.download_cancel_armed = None;
            self.queue_chapter_download(ch);
            return;
        };
        if let Some((id, t)) = self.download_cancel_armed
            && id == ch.id
            && now_ms.saturating_sub(t) <= 4_000
        {
            self.cancel_download(ch.id, db);
            return;
        }
        self.download_cancel_armed = Some((ch.id, now_ms));
        let progress = if self.detail_manga.as_ref().is_some_and(|m| m.kind == 1) {
            format!("{}: {}", ch.name, self.episode_download_text_tr(done, total).1)
        } else if total > 0 {
            crate::i18n::interpolate(self.tr("Downloading {name} ({done}/{total})"), &[("name", &ch.name), ("done", &done.to_string()), ("total", &total.to_string())])
        } else {
            crate::i18n::interpolate(self.tr("Downloading {name}"), &[("name", &ch.name)])
        };
        self.toast(self.tr("{progress} · tap again to cancel").replace("{progress}", &progress));
    }

    pub fn cancel_download(&mut self, chapter_id: i64, db: &MangaDb) {
        self.download_cancel_armed = None;
        self.drop_waiting_translate(chapter_id, "the download was cancelled", db);
        self.download_ended(chapter_id, None);
        if self.downloading_chapters.remove(&chapter_id).is_some() {
            self.cmds.push(AppCmd::CancelDownload { chapter_id });
            self.toast(self.tr("Download cancelled"));
        }
    }

    /// A download's progress. True when what is on screen changes: the percent a row shows
    /// (or the Downloads page's count), so a report that changes nothing draws nothing.
    pub fn on_chapter_download_progress(&mut self, chapter_id: i64, done: i32, total: i32) -> bool {
        // Only rows still downloading: a report can arrive just after a cancel.
        let Some(p) = self.downloading_chapters.get_mut(&chapter_id) else { return false };
        let before = *p;
        *p = (done, total);
        let (a, b) = (title_pct(before), title_pct(*p));
        a != b || (self.screen == Screen::Downloads && before != *p)
    }

    pub fn on_chapter_download_done(&mut self, chapter_id: i64, local_dir: String, error: Option<String>, db: &MangaDb) {
        let was_running = self.downloading_chapters.remove(&chapter_id).is_some();
        if let Some(err) = error {
            self.drop_waiting_translate(chapter_id, &format!("the download failed: {err}"), db);
            if !was_running {
                return; // cancelled: the user already saw "Download cancelled"
            }
            self.download_ended(chapter_id, Some(Err(err.clone())));
            self.toast(self.tr("Download failed: {error}. See More > Downloads").replace("{error}", &err));
            return;
        }
        self.download_ended(chapter_id, Some(Ok(())));
        let _ = db.set_chapter_downloaded(chapter_id, &local_dir);
        for u in self.updates.iter_mut().filter(|u| u.chapter_id == chapter_id) {
            u.downloaded = true;
        }
        self.updates_generation += 1;
        self.translated_marks.borrow_mut().remove(&chapter_id);
        self.downloaded_manga_ids = db.list_downloaded_manga_ids();
        for dc in &mut self.detail_chapters {
            if dc.id == chapter_id {
                dc.downloaded_path = local_dir.clone();
            }
        }
        if let Some(m) = self.detail_manga.as_ref() {
            self.detail_chapters = db.list_chapters(m.id).unwrap_or_else(|_| self.detail_chapters.clone());
        }
        if let Some(r) = self.reader.as_mut() {
            for rc in &mut r.chapters {
                if rc.id == chapter_id {
                    rc.downloaded_path = local_dir.clone();
                }
            }
        }
        let anime = self.detail_manga.as_ref().is_some_and(|m| m.kind == 1);
        if self.translate_after.contains(&chapter_id) {
            // Translate first, then sharpen the original and translated pages together.
            if let Some(job) = self.translate_jobs.get_mut(&chapter_id) {
                job.dir = local_dir;
                job.sharpen_after = !anime && self.settings.download_sharpen;
            }
            self.start_translate(chapter_id);
            self.toast(self.tr("Chapter downloaded. Translating it..."));
            return;
        }
        if !anime && self.settings.download_sharpen {
            self.sharpening_chapters.insert(chapter_id);
            self.cmds.push(AppCmd::SharpenChapter {
                chapter_id,
                downloaded_path: local_dir,
                realesrgan: self.settings.npu_model_realesrgan,
            });
            self.toast(self.tr("Sharpening pages"));
            return;
        }
        self.toast(if anime { self.tr("Episode downloaded for offline viewing") } else { self.tr("Chapter downloaded for offline reading") });
    }

    /// A downloaded chapter finished sharpening (`pages` changed), or stopped with `error`.
    pub fn on_chapter_sharpened(&mut self, chapter_id: i64, pages: usize, error: Option<String>) {
        self.sharpening_chapters.remove(&chapter_id);
        match error {
            None => self.toast(self.tr("Sharpened {pages} pages").replace("{pages}", &pages.to_string())),
            Some(e) => self.toast(self.tr("Sharpening stopped: {error}").replace("{error}", &e)),
        }
        if self.translate_after.contains(&chapter_id) {
            self.start_translate(chapter_id);
        }
    }

    /// The open chapter's pages were sharpened when it downloaded: no need to upscale them.
    pub fn reader_chapter_presharpened(&self) -> bool {
        self.reader
            .as_ref()
            .and_then(|r| r.chapter())
            .is_some_and(|c| !c.downloaded_path.is_empty() && crate::sharpen::is_sharpened(std::path::Path::new(&c.downloaded_path)))
    }

    /// Read a chapter from its download, unless it is missing or still being sharpened.
    fn read_from_download(&self, chapter_id: i64, dl_path: &str) -> bool {
        !dl_path.is_empty() && std::path::Path::new(dl_path).is_dir() && !self.sharpening_chapters.contains(&chapter_id)
    }

    pub fn on_page_list_loaded(
        &mut self,
        source_id: i64,
        chapter_url: &str,
        pages: Vec<PageInfo>,
        error: Option<String>,
        now_ms: i64,
        db: &MangaDb,
    ) {
        let dual_when_loaded = self.reader.as_ref().is_some_and(|r| {
            r.mode != ReaderMode::Webtoon
                && (r.mode == ReaderMode::DualPage || (self.settings.auto_dual_page && self.is_unfolded_wide()))
        });
        let Some(r) = self.reader.as_mut() else { return };
        if r.manga.source_id != source_id {
            return;
        }
        let is_current = r.chapter().map(|c| c.url.as_str()) == Some(chapter_url);
        let is_next = !is_current && r.next_chapter.as_ref().is_some_and(|n| n.chapter_url == chapter_url);
        if !is_current && !is_next {
            return;
        }
        if is_next {
            let site_err = error.as_ref().map(|e| self.site_error(source_id, e.clone()));
            let Some(r) = self.reader.as_mut() else { return };
            let Some(next) = r.next_chapter.as_mut().filter(|n| n.chapter_url == chapter_url) else { return };
            next.loading = false;
            next.page_list_since = None;
            next.pages = pages;
            next.raw_error = error;
            next.error = site_err;
            next.requested_pages.clear();
            next.page_pending.clear();
            next.page_retry_at.clear();
            next.page_attempts.clear();
            next.page_reload_after.clear();
            next.page_sizes.clear();
            next.page_progress.clear();
            next.page_errors.clear();
            next.visible_page = 0;
            self.queue_next_chapter_preloads();
            return;
        }
        if let Some(raw) = error.as_deref() {
            if self.capture_browser_check(raw, AppCmd::FetchPageList { source_id, chapter_url: chapter_url.into() }) { return; }
        }
        let Some(r) = self.reader.as_mut() else { return };
        r.loading_pages = false;
        r.page_list_since = None;
        r.pages = pages;
        let error = error.map(|e| self.site_error(source_id, e));
        let Some(r) = self.reader.as_mut() else { return };
        r.error = error;
        if !r.pages.is_empty() {
            if r.open_at_end {
                r.open_at_end = false;
                let last = r.pages.len() - 1;
                r.current_page = if dual_when_loaded { last & !1 } else { last };
            } else if r.current_page >= r.pages.len() {
                r.current_page = 0;
            }
        } else {
            r.open_at_end = false;
        }
        r.requested_pages.clear();
        r.page_pending.clear();
        r.page_retry_at.clear();
        r.page_attempts.clear();
        r.page_reload_after.clear();
        r.page_sizes.clear();
        r.page_progress.clear();
        r.page_errors.clear();
        r.next_chapter = None;
        r.strip_chapter_end_y = 0.0;
        r.next_strip_start_y = None;
        r.strip_pull_top = 0.0;
        r.strip_anchor = (r.mode == ReaderMode::Webtoon && r.current_page > 0).then_some(r.current_page);
        self.save_reader_progress(now_ms, db);
        self.queue_reader_preloads();
    }

    pub(crate) fn ensure_webtoon_next_chapter(&mut self) {
        let cmd = {
            let Some(r) = self.reader.as_mut() else { return };
            if r.mode != ReaderMode::Webtoon || r.pages.is_empty() {
                return;
            }
            let Some(next_idx) = r.chapter_idx.checked_sub(1) else {
                r.next_chapter = None;
                return;
            };
            if r.next_chapter.as_ref().is_some_and(|n| n.chapter_idx == next_idx) {
                return;
            }
            let near_end = r.current_page + 6 >= r.pages.len()
                || (r.strip_chapter_end_y > 0.0 && r.strip_scroll + self.height * 2.5 >= r.strip_chapter_end_y);
            if !near_end {
                return;
            }
            let ch = &r.chapters[next_idx];
            let next_url = ch.url.clone();
            let dl_path = ch.downloaded_path.clone();
            let next_id = ch.id;
            let source_id = r.manga.source_id;
            r.next_chapter = Some(NextStripChapter {
                chapter_idx: next_idx,
                chapter_url: next_url.clone(),
                loading: true,
                page_list_since: Some(self.clock_ms),
                ..Default::default()
            });
            if self.read_from_download(next_id, &dl_path) {
                self.downloaded_pages_cmd(source_id, next_url, dl_path)
            } else {
                AppCmd::FetchPageList { source_id, chapter_url: next_url }
            }
        };
        self.cmds.push(cmd);
    }

    pub(crate) fn retry_webtoon_next_chapter(&mut self) {
        let cmd = {
            let Some(r) = self.reader.as_mut() else { return };
            let Some(next_idx) = r.chapter_idx.checked_sub(1) else { return };
            let ch = &r.chapters[next_idx];
            let next_url = ch.url.clone();
            let dl_path = ch.downloaded_path.clone();
            let next_id = ch.id;
            let source_id = r.manga.source_id;
            if let Some(raw) = r.next_chapter.as_ref().and_then(|n| n.raw_error.clone()) {
                let cmd = AppCmd::FetchPageList { source_id, chapter_url: next_url.clone() };
                if self.capture_browser_check(&raw, cmd) {
                    return;
                }
            }
            let Some(r) = self.reader.as_mut() else { return };
            r.next_chapter = Some(NextStripChapter {
                chapter_idx: next_idx,
                chapter_url: next_url.clone(),
                loading: true,
                page_list_since: Some(self.clock_ms),
                ..Default::default()
            });
            if self.read_from_download(next_id, &dl_path) {
                self.downloaded_pages_cmd(source_id, next_url, dl_path)
            } else {
                AppCmd::FetchPageList { source_id, chapter_url: next_url }
            }
        };
        self.cmds.push(cmd);
    }

    pub fn queue_next_chapter_preloads(&mut self) {
        let Some(r) = self.reader.as_mut() else { return };
        if r.mode != ReaderMode::Webtoon {
            return;
        }
        let source_id = r.manga.source_id;
        let near_boundary = r.current_page + 4 >= r.pages.len()
            || (r.strip_chapter_end_y > 0.0 && r.strip_scroll + self.height * 2.0 >= r.strip_chapter_end_y);
        let Some(next) = r.next_chapter.as_mut() else { return };
        if next.loading || next.error.is_some() || next.pages.is_empty() {
            return;
        }
        let cur = next.visible_page.min(next.pages.len() - 1);
        let lo = if near_boundary { cur.saturating_sub(2) } else { 0 };
        let hi = if near_boundary { (cur + 5).min(next.pages.len() - 1) } else { 2.min(next.pages.len() - 1) };
        let mut to_fetch = Vec::new();
        for idx in std::iter::once(cur).chain(lo..=hi).filter(|idx| *idx < next.pages.len()) {
            let key = next.page_key(source_id, idx);
            if !next.page_errors.contains_key(&idx) && !next.page_retry_at.contains_key(&idx) && next.requested_pages.insert(key.clone()) {
                next.page_pending.insert(idx, self.clock_ms);
                *next.page_attempts.entry(idx).or_default() += 1;
                let p = &next.pages[idx];
                to_fetch.push(AppCmd::FetchPageImage {
                    source_id,
                    page_key: key,
                    page_index: idx as i32,
                    page_url: p.url.clone(),
                    image_url: p.image_url.clone(),
                });
            }
        }
        self.cmds.extend(to_fetch);
    }

    pub(crate) fn maybe_promote_webtoon_next_chapter(&mut self) -> bool {
        let Some(r) = self.reader.as_mut() else { return false };
        if !r.should_promote_webtoon_next() {
            return false;
        }
        let start_y = r.next_strip_start_y.unwrap_or(0.0);
        let Some(next) = r.next_chapter.take() else { return false };
        let finished_idx = r.chapter_idx;
        let finished_len = r.pages.len();
        if let Some(ch) = r.chapters.get_mut(finished_idx) {
            ch.last_page_read = (finished_len as i32 - 1).max(0);
            if finished_len > 0 {
                ch.total_pages = finished_len as i32;
            }
        }
        r.pending_finished_chapters.push(finished_idx);
        r.pending_progress_save = true;

        r.chapter_idx = next.chapter_idx;
        r.current_page = next.visible_page.min(next.pages.len().saturating_sub(1));
        r.end_card = false;
        r.open_at_end = false;
        r.pages = next.pages;
        r.page_sizes = next.page_sizes;
        r.requested_pages = next.requested_pages;
        r.page_pending = next.page_pending;
        r.page_retry_at = next.page_retry_at;
        r.page_attempts = next.page_attempts;
        r.page_reload_after = next.page_reload_after;
        r.page_progress = next.page_progress;
        r.page_errors = next.page_errors;
        r.strip_scroll = (r.strip_scroll - start_y).max(0.0);
        r.strip_max_scroll = (r.strip_max_scroll - start_y).max(0.0);
        r.strip_chapter_end_y = 0.0;
        r.next_strip_start_y = None;
        r.strip_anchor = None;
        r.loading_pages = false;
        r.page_list_since = None;
        r.error = None;
        let next_name = r.chapters.get(r.chapter_idx).map(|c| c.name.clone()).unwrap_or_default();
        self.toast(next_name);
        self.queue_reader_preloads();
        true
    }

    pub fn queue_reader_preloads(&mut self) {
        let Some(r) = self.reader.as_mut() else { return };
        if r.pages.is_empty() {
            return;
        }
        let cur = r.current_page;
        let lo = cur.saturating_sub(3);
        let hi = (cur + 5).min(r.pages.len() - 1);
        let source_id = r.manga.source_id;
        let mut to_fetch = Vec::new();
        for idx in std::iter::once(cur).chain(lo..=hi).filter(|idx| *idx < r.pages.len()) {
            let key = r.page_key(idx);
            if !r.page_errors.contains_key(&idx) && !r.page_retry_at.contains_key(&idx) && r.requested_pages.insert(key.clone()) {
                r.page_pending.insert(idx, self.clock_ms);
                *r.page_attempts.entry(idx).or_default() += 1;
                let p = &r.pages[idx];
                to_fetch.push(AppCmd::FetchPageImage {
                    source_id,
                    page_key: key,
                    page_index: idx as i32,
                    page_url: p.url.clone(),
                    image_url: p.image_url.clone(),
                });
            }
        }
        self.cmds.extend(to_fetch);
        self.ensure_webtoon_next_chapter();
        self.queue_next_chapter_preloads();
    }

    /// Reconcile remembered successes with the renderer's bounded picture cache.
    pub fn reconcile_reader_pictures(&mut self, mut has: impl FnMut(&str) -> bool) {
        let Some(r) = self.reader.as_mut() else { return };
        // Only the current page may recover an evicted success. A rejected neighbour
        // stays requested until navigation makes it current.
        let idx = r.current_page;
        if idx < r.pages.len() && !r.page_pending.contains_key(&idx)
            && r.page_reload_after.get(&idx).is_none_or(|at| self.clock_ms >= *at)
        {
            let key = r.page_key(idx);
            if r.requested_pages.contains(&key) && !has(&key) {
                r.requested_pages.remove(&key);
                r.page_reload_after.insert(idx, self.clock_ms.saturating_add(PAGE_PICTURE_RELOAD_INTERVAL_MS));
            }
        }
        if r.mode == ReaderMode::Webtoon {
            let sid = r.manga.source_id;
            if let Some(next) = r.next_chapter.as_mut().filter(|n| !n.pages.is_empty()) {
                let n_idx = next.visible_page.min(next.pages.len() - 1);
                if !next.page_pending.contains_key(&n_idx)
                    && next.page_reload_after.get(&n_idx).is_none_or(|at| self.clock_ms >= *at)
                {
                    let key = next.page_key(sid, n_idx);
                    if next.requested_pages.contains(&key) && !has(&key) {
                        next.requested_pages.remove(&key);
                        next.page_reload_after.insert(n_idx, self.clock_ms.saturating_add(PAGE_PICTURE_RELOAD_INTERVAL_MS));
                    }
                }
            }
        }
        self.queue_reader_preloads();
    }

    fn reader_page_watch(&mut self, now: u64) -> bool {
        let Some(r) = self.reader.as_mut() else { return false };
        if r.loading_pages && r.page_list_since.is_some_and(|at| now.saturating_sub(at) >= PAGE_REQUEST_TIMEOUT_MS) {
            r.loading_pages = false;
            r.page_list_since = None;
            r.error = Some("The chapter took too long to load".into());
            return true;
        }
        let mut changed = false;
        if let Some(next) = r.next_chapter.as_mut()
            && next.loading
            && next.page_list_since.is_some_and(|at| now.saturating_sub(at) >= PAGE_REQUEST_TIMEOUT_MS)
        {
            next.loading = false;
            next.page_list_since = None;
            next.error = Some("The chapter took too long to load".into());
            changed = true;
        }
        let mut expired: Vec<_> = r.page_pending.iter()
            .filter(|(_, since)| now.saturating_sub(**since) >= PAGE_REQUEST_TIMEOUT_MS)
            .map(|(idx, _)| (*idx, r.page_key(*idx))).collect();
        if let Some(next) = r.next_chapter.as_ref() {
            let sid = r.manga.source_id;
            expired.extend(
                next.page_pending.iter()
                    .filter(|(_, since)| now.saturating_sub(**since) >= PAGE_REQUEST_TIMEOUT_MS)
                    .map(|(idx, _)| (*idx, next.page_key(sid, *idx))),
            );
        }
        changed |= !expired.is_empty();
        let reloads = r.page_reload_after.len();
        r.page_reload_after.retain(|_, at| now < *at);
        changed |= reloads != r.page_reload_after.len();
        if let Some(next) = r.next_chapter.as_mut() {
            let n_reloads = next.page_reload_after.len();
            next.page_reload_after.retain(|_, at| now < *at);
            changed |= n_reloads != next.page_reload_after.len();
        }
        for (idx, key) in expired {
            self.page_failed_outcome(&key, idx as i32, "The page took too long to load".into(), "timeout", now);
        }
        let Some(r) = self.reader.as_mut() else { return changed };
        let ready: Vec<_> = r.page_retry_at.iter().filter(|(_, at)| now >= **at).map(|(idx, _)| *idx).collect();
        for idx in ready {
            r.page_retry_at.remove(&idx);
            // Keep the budget across automatic retries; only the Retry action resets it.
            r.page_errors.remove(&idx);
            changed = true;
        }
        if let Some(next) = r.next_chapter.as_mut() {
            let n_ready: Vec<_> = next.page_retry_at.iter().filter(|(_, at)| now >= **at).map(|(idx, _)| *idx).collect();
            for idx in n_ready {
                next.page_retry_at.remove(&idx);
                next.page_errors.remove(&idx);
                changed = true;
            }
        }
        if changed { self.queue_reader_preloads(); }
        changed
    }

    /// Which chapter inside the open reader owns `(page_key, page_index)`:
    /// `Ok(idx)` for current chapter, `Err(idx)` for preloaded `next_chapter`.
    fn reader_target_for(&self, page_key: &str, page_index: i32) -> Option<Result<usize, usize>> {
        let r = self.reader.as_ref()?;
        let idx = usize::try_from(page_index).ok()?;
        if idx < r.pages.len() && r.page_key(idx) == page_key {
            return Some(Ok(idx));
        }
        let next = r.next_chapter.as_ref()?;
        if idx < next.pages.len() && next.page_key(r.manga.source_id, idx) == page_key {
            return Some(Err(idx));
        }
        None
    }

    /// A page's size is known. Records it, and while watching for a webtoon,
    /// switches to webtoon mode (and remembers it for the manga) when the
    /// pages turn out to be long strips. Gives up after six pages.
    pub fn on_page_size(&mut self, page_key: &str, page_index: i32, w: u32, h: u32, db: &MangaDb) {
        let Some(target) = self.reader_target_for(page_key, page_index) else { return };
        let Some(r) = self.reader.as_mut() else { return };
        let idx = match target {
            Ok(idx) => {
                r.page_sizes.insert(idx, (w, h));
                idx
            }
            Err(idx) => {
                if let Some(next) = r.next_chapter.as_mut() {
                    next.page_sizes.insert(idx, (w, h));
                }
                return;
            }
        };
        let _ = idx;
        if !r.auto_webtoon || r.mode == ReaderMode::Webtoon {
            return;
        }
        if pages_look_like_webtoon(&r.page_sizes) {
            r.auto_webtoon = false;
            r.mode = ReaderMode::Webtoon;
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            r.page_drag_x = 0.0;
            r.strip_scroll = 0.0;
            r.strip_anchor = (r.current_page > 0).then_some(r.current_page);
            let id = r.manga.id;
            let _ = db.set_manga_reader_mode(id, Some(ReaderMode::Webtoon));
            self.toast(self.tr("Webtoon mode"));
            self.queue_reader_preloads();
        } else if r.page_sizes.len() >= 6 {
            r.auto_webtoon = false;
        }
    }

    pub fn on_page_progress(&mut self, page_key: &str, page_index: i32, percent: i32) {
        let Some(target) = self.reader_target_for(page_key, page_index) else { return };
        let Some(r) = self.reader.as_mut() else { return };
        let pct = percent.clamp(0, 100) as u8;
        match target {
            Ok(idx) => { r.page_progress.insert(idx, pct); }
            Err(idx) => if let Some(next) = r.next_chapter.as_mut() { next.page_progress.insert(idx, pct); }
        }
    }

    /// The page arrived (or was handed to the screen): no more progress to show.
    pub fn on_page_arrived(&mut self, page_key: &str, page_index: i32) {
        log::info!("page {page_index} success");
        let Some(target) = self.reader_target_for(page_key, page_index) else { return };
        let Some(r) = self.reader.as_mut() else { return };
        match target {
            Ok(idx) => {
                r.page_progress.remove(&idx);
                r.page_errors.remove(&idx);
                r.page_pending.remove(&idx);
                r.page_retry_at.remove(&idx);
                r.page_attempts.remove(&idx);
            }
            Err(idx) => if let Some(next) = r.next_chapter.as_mut() {
                next.page_progress.remove(&idx);
                next.page_errors.remove(&idx);
                next.page_pending.remove(&idx);
                next.page_retry_at.remove(&idx);
                next.page_attempts.remove(&idx);
            }
        }
    }

    pub fn on_page_failed(&mut self, page_key: &str, page_index: i32, error: String) {
        self.page_failed_outcome(page_key, page_index, error, "failure", self.clock_ms);
    }

    fn page_failed_outcome(&mut self, page_key: &str, page_index: i32, error: String, kind: &str, now: u64) {
        log::info!("page {page_index} {kind}");
        let Some(target) = self.reader_target_for(page_key, page_index) else { return };
        match target {
            Ok(idx) => {
                if let Some(r) = self.reader.as_mut() {
                    // A delayed failure must not replace a picture that has already arrived.
                    if !r.page_pending.contains_key(&idx) && r.requested_pages.contains(page_key) { return; }
                    if let Some(page) = r.pages.get(idx) {
                        let retry = AppCmd::FetchPageImage { source_id: r.manga.source_id, page_key: page_key.into(), page_index, page_url: page.url.clone(), image_url: page.image_url.clone() };
                        if self.capture_browser_check(&error, retry) { return; }
                    }
                }
                if let Some(r) = self.reader.as_mut() {
                    r.page_progress.remove(&idx);
                    r.requested_pages.remove(page_key);
                    r.page_pending.remove(&idx);
                    let attempts = r.page_attempts.get(&idx).copied().unwrap_or(1);
                    if attempts < PAGE_MAX_ATTEMPTS {
                        r.page_retry_at.insert(idx, now.saturating_add(1_000 << attempts));
                    } else {
                        r.page_errors.insert(idx, if error.is_empty() { "Couldn't load this page".into() } else { error });
                    }
                }
            }
            Err(idx) => {
                if let Some(next) = self.reader.as_mut().and_then(|r| r.next_chapter.as_mut()) {
                    if !next.page_pending.contains_key(&idx) && next.requested_pages.contains(page_key) { return; }
                    next.page_progress.remove(&idx);
                    next.requested_pages.remove(page_key);
                    next.page_pending.remove(&idx);
                    let attempts = next.page_attempts.get(&idx).copied().unwrap_or(1);
                    if attempts < PAGE_MAX_ATTEMPTS {
                        next.page_retry_at.insert(idx, now.saturating_add(1_000 << attempts));
                    } else {
                        next.page_errors.insert(idx, if error.is_empty() { "Couldn't load this page".into() } else { error });
                    }
                }
            }
        }
    }

    /// Retry button on a failed page.
    pub fn retry_reader_page(&mut self, idx: usize) {
        let Some(r) = self.reader.as_mut() else { return };
        if idx >= r.pages.len() {
            return;
        }
        r.page_errors.remove(&idx);
        r.page_retry_at.remove(&idx);
        r.page_attempts.insert(idx, 1);
        r.page_pending.insert(idx, self.clock_ms);
        let key = r.page_key(idx);
        r.requested_pages.insert(key.clone());
        let p = &r.pages[idx];
        let cmd = AppCmd::FetchPageImage {
            source_id: r.manga.source_id,
            page_key: key,
            page_index: idx as i32,
            page_url: p.url.clone(),
            image_url: p.image_url.clone(),
        };
        self.cmds.push(cmd);
    }

    /// A chapter whose page list never came: what the reader says in place of the pages.
    /// The words are plain (no server address), and Retry is offered only where asking again
    /// can help.
    pub fn reader_chapter_failure(&self) -> Option<ChapterFailure> {
        let r = self.reader.as_ref()?;
        if r.loading_pages || !r.pages.is_empty() {
            return None;
        }
        // No pages and no reason given (a download whose folder is gone, a site that answers
        // with nothing) is a failure too: the reader never sits on a blank screen.
        let err = r.error.as_deref().unwrap_or("");
        let installed = self.has_installed_source(r.manga.source_id);
        Some(ChapterFailure {
            title: "Couldn't load this chapter",
            detail: if installed || err.is_empty() { chapter_failure_words(err) } else { err.to_string() },
            retry: installed,
        })
    }

    /// Retry on a chapter that would not load: ask for its pages again, spinner back.
    pub fn retry_reader_chapter(&mut self) {
        let Some(r) = self.reader.as_ref() else { return };
        let Some(ch) = r.chapter() else { return };
        let (source_id, url, id, dl_path) = (r.manga.source_id, ch.url.clone(), ch.id, ch.downloaded_path.clone());
        let cmd = if self.read_from_download(id, &dl_path) {
            self.downloaded_pages_cmd(source_id, url, dl_path)
        } else {
            AppCmd::FetchPageList { source_id, chapter_url: url }
        };
        if let Some(r) = self.reader.as_mut() {
            r.error = None;
            r.loading_pages = true;
            r.page_list_since = Some(self.clock_ms);
        }
        self.cmds.push(cmd);
    }

    /// Where the Retry button on a failed page sits, centred on the screen.
    pub fn reader_retry_rect(&self) -> Rect {
        let d = self.density;
        let (w, h) = (140.0 * d, 48.0 * d);
        Rect::new((self.width - w) * 0.5, self.height * 0.5 + 48.0 * d, w, h)
    }

    pub fn save_reader_progress(&mut self, now_ms: i64, db: &MangaDb) {
        self.flush_reader_progress_internal(true, now_ms, db);
    }

    pub fn needs_reader_progress_flush(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| r.pending_progress_save || !r.pending_finished_chapters.is_empty())
    }

    pub fn flush_reader_progress(&mut self, now_ms: i64, db: &MangaDb) {
        if self.needs_reader_progress_flush() {
            self.flush_reader_progress_internal(false, now_ms, db);
        }
    }

    fn flush_reader_progress_internal(&mut self, save_current_always: bool, now_ms: i64, db: &MangaDb) {
        let tracking = self.tracking_on();
        let (finished_list, save_cur) = {
            let Some(r) = self.reader.as_mut() else { return };
            if self.settings.incognito_mode && !r.manga.is_private {
                r.pending_finished_chapters.clear();
                r.pending_progress_save = false;
                return;
            }
            let fin = std::mem::take(&mut r.pending_finished_chapters);
            let cur = std::mem::take(&mut r.pending_progress_save) || save_current_always;
            (fin, cur)
        };
        let record_history = {
            let Some(r) = self.reader.as_ref() else { return };
            !r.manga.is_private && !self.settings.incognito_mode
        };
        let mut tracked: Vec<(MangaItem, f32)> = Vec::new();
        let mut read_ids: Vec<i64> = Vec::new();
        let mut newly_completed: Vec<(i64, i64)> = Vec::new();
        let reader_is_private = self.reader.as_ref().is_some_and(|r| r.manga.is_private);
        if let Some(r) = self.reader.as_mut() {
            for idx in finished_list {
                if let Some(ch) = r.chapters.get_mut(idx) {
                    let total = ch.total_pages.max(1);
                    let cur = (total - 1).max(0);
                    ch.last_page_read = cur;
                    if !ch.read {
                        newly_completed.push((r.manga.id, ch.id));
                        if tracking {
                            tracked.push((r.manga.clone(), Self::tracking_number(ch)));
                        }
                    }
                    ch.read = true;
                    read_ids.push(ch.id);
                    let _ = db.update_chapter_progress(ch.id, r.manga.id, cur, total, true, now_ms, record_history);
                }
            }
            if save_cur {
                let total = r.pages.len() as i32;
                let cur = r.current_page as i32;
                let mark_read = total > 0 && cur >= total - 1;
                if let Some(ch) = r.chapters.get_mut(r.chapter_idx) {
                    ch.last_page_read = cur;
                    if total > 0 {
                        ch.total_pages = total;
                    }
                    if mark_read {
                        // Tracking hears of a chapter only when it turns from unread to read.
                        if !ch.read {
                            newly_completed.push((r.manga.id, ch.id));
                            if tracking {
                                tracked.push((r.manga.clone(), Self::tracking_number(ch)));
                            }
                        }
                        ch.read = true;
                        read_ids.push(ch.id);
                    }
                    let _ = db.update_chapter_progress(ch.id, r.manga.id, cur, total, mark_read, now_ms, record_history);
                }
            }
        }
        self.note_reader_usage(now_ms, db);
        let incognito = self.settings.incognito_mode;
        for (mid, cid) in newly_completed {
            self.usage_tracker.record_unit_completed(now_ms, self.tz_offset_ms, mid, 0, Some(cid), reader_is_private, incognito, db);
        }
        for (m, number) in tracked {
            self.tracking_read(&m, number, db);
        }
        for id in read_ids {
            self.mark_update_rows_read(id);
        }
    }

    /// The Updates rows of chapter `id` turn read at once (the host's own read of the lists, when it
    /// has one, follows later and agrees).
    pub(crate) fn mark_update_rows_read(&mut self, id: i64) {
        let mut any = false;
        for u in self.updates.iter_mut().filter(|u| u.chapter_id == id && !u.read) {
            u.read = true;
            any = true;
        }
        if any {
            self.updates_generation += 1;
        }
    }

    /// Steps the reader page by `delta * (2 if dual else 1)`.
    /// Returns `true` ONLY when `current_page` actually changed within the same chapter
    /// (so swipe animations glide cleanly for page turns, and rubber-band back at chapter/manga boundaries!).
    pub fn reader_step_page(&mut self, delta: isize, now_ms: i64, db: &MangaDb) -> bool {
        let step = if self.is_dual_page_active() { 2 } else { 1 };
        let Some(r) = self.reader.as_mut() else { return false };
        if r.pages.is_empty() {
            return false;
        }
        // On the card between chapters: on to the next chapter, or back to the last page.
        if r.end_card {
            r.end_card = false;
            if delta > 0 {
                self.reader_switch_chapter_at(-1, false, now_ms, db);
                return false;
            }
            return true;
        }
        let cur = r.current_page as isize;
        let next = cur + delta * step;
        if next < 0 {
            if cur > 0 && delta < 0 {
                r.current_page = 0;
                r.zoom = 1.0;
                r.pan_x = 0.0;
                r.pan_y = 0.0;
                self.save_reader_progress(now_ms, db);
                self.queue_reader_preloads();
                return true;
            }
            // Swiping back from page 1 opens the PREVIOUS chapter at its LAST page for continuous reading!
            self.reader_switch_chapter_at(1, true, now_ms, db);
            return false;
        }
        if next >= r.pages.len() as isize {
            // The long strip scrolls on into the next chapter; pages stop at the card first.
            if r.mode == ReaderMode::Webtoon {
                self.reader_switch_chapter_at(-1, false, now_ms, db);
                return false;
            }
            r.end_card = true;
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            return true;
        }
        r.current_page = next as usize;
        r.zoom = 1.0;
        r.pan_x = 0.0;
        r.pan_y = 0.0;
        self.save_reader_progress(now_ms, db);
        self.queue_reader_preloads();
        true
    }

    pub fn reader_switch_chapter(&mut self, delta_idx: isize, now_ms: i64, db: &MangaDb) {
        self.reader_switch_chapter_at(delta_idx, false, now_ms, db);
    }

    pub fn reader_switch_chapter_at(&mut self, delta_idx: isize, open_at_end: bool, now_ms: i64, db: &MangaDb) {
        let (source_id, next_url, next_name, dl_path, next_id) = {
            let Some(r) = self.reader.as_mut() else { return };
            let target = r.chapter_idx as isize + delta_idx;
            if target < 0 || target >= r.chapters.len() as isize {
                let msg = if delta_idx < 0 {
                    "Last chapter".to_string()
                } else if r.mode.reads_rtl() {
                    let side = if self.desktop { "click" } else { "tap" };
                    format!("This is the first chapter. Pages go right to left: {side} the left side to go forward")
                } else {
                    "First chapter".to_string()
                };
                self.toast(msg);
                return;
            }
            r.chapter_idx = target as usize;
            r.current_page = 0;
            r.end_card = false;
            r.open_at_end = open_at_end;
            r.pages.clear();
            r.page_sizes.clear();
            r.requested_pages.clear();
            r.page_pending.clear();
            r.page_retry_at.clear();
            r.page_attempts.clear();
            r.page_reload_after.clear();
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            r.page_drag_x = 0.0;
            r.strip_scroll = 0.0;
            r.strip_max_scroll = 0.0;
            r.strip_vel = 0.0;
            r.next_chapter = None;
            r.strip_chapter_end_y = 0.0;
            r.next_strip_start_y = None;
            r.strip_pull_top = 0.0;
            r.loading_pages = true;
            r.page_list_since = Some(self.clock_ms);
            r.error = None;
            let ch = &r.chapters[r.chapter_idx];
            (r.manga.source_id, ch.url.clone(), ch.name.clone(), ch.downloaded_path.clone(), ch.id)
        };
        self.toast(next_name);
        self.save_reader_progress(now_ms, db);
        self.cmds.push(AppCmd::CancelReaderPages);
        if self.read_from_download(next_id, &dl_path) {
            let cmd = self.downloaded_pages_cmd(source_id, next_url, dl_path);
            self.cmds.push(cmd);
        } else {
            self.cmds.push(AppCmd::FetchPageList { source_id, chapter_url: next_url });
        }
    }

    pub fn request_cover_if_needed(&mut self, source_id: i64, cover_key: &str, url: &str) {
        if url.is_empty() || self.requested_covers.contains(cover_key) || self.unplaced_covers.contains(cover_key) {
            return;
        }
        if self.cover_failures.get(cover_key).is_some_and(|&(_, retry_at)| self.clock_ms < retry_at) {
            return;
        }
        self.requested_covers.insert(cover_key.to_string());
        self.cmds.push(AppCmd::FetchCoverImage {
            source_id,
            cover_key: cover_key.to_string(),
            url: url.to_string(),
        });
    }

    /// A cover answer came back. Either way it is no longer in flight, so a
    /// cover later pushed out of the image atlas is simply asked for again
    /// (the host keeps a copy on disk). A failure waits 30 s, doubling up to 10 min.
    pub fn on_cover_result(&mut self, cover_key: &str, ok: bool) {
        self.requested_covers.remove(cover_key);
        if ok {
            self.cover_failures.remove(cover_key);
        } else {
            let fails = self.cover_failures.get(cover_key).map_or(0, |f| f.0) + 1;
            let wait = (30_000u64 << (fails - 1).min(5)).min(600_000);
            self.cover_failures.insert(cover_key.to_string(), (fails, self.clock_ms + wait));
        }
    }

    /// A cover came back but the graphics store has no place for it: it is no longer in flight,
    /// and the page does not ask again until there may be room.
    pub fn on_cover_unplaced(&mut self, cover_key: &str) {
        self.requested_covers.remove(cover_key);
        self.unplaced_covers.insert(cover_key.to_string());
    }

    /// The page moved, or the store grew: covers that had no room may be asked for again.
    pub fn cover_room_changed(&mut self) {
        self.unplaced_covers.clear();
    }

    pub fn handle_back(&mut self, db: &MangaDb) {
        self.browser_check = None;
        // Back closes a question box first (the keyboard itself goes with the first Back).
        if self.phone_prompt.is_some() {
            self.prompt_cancel();
            return;
        }
        if self.lan_qr.is_some() {
            self.close_lan_qr_receive(db);
            return;
        }
        self.page_back_hint = true;
        if self.history_dialog.take().is_some() {
            return;
        }
        if self.torrentio_notice {
            self.close_torrentio_notice(db);
            return;
        }
        if self.addons.asking_delete.take().is_some() || self.addons.asking_source.take().is_some() {
            return;
        }
        if self.title_menu.is_some() {
            self.close_title_menu_animated();
            return;
        }
        if self.choice_menu.take().is_some() {
            return;
        }
        if self.ext_settings_back() {
            return;
        }
        if self.tracking_panel_back(db) {
            return;
        }
        if self.cover_menu.is_some() {
            self.close_cover_menu();
            return;
        }
        if self.lib_selection.is_some() {
            self.clear_title_selection();
            return;
        }
        if self.jump_open {
            self.dismiss_jump_list(db);
            return;
        }
        if self.reader_sheet_open {
            self.reader_sheet_open = false;
            return;
        }
        if self.screen == Screen::Player {
            // Back puts a list that is open away first; the video goes on the next one.
            if let Some(p) = self.player.as_mut().filter(|p| p.drawer_open) {
                p.drawer_open = false;
                return;
            }
            self.close_player(db);
            return;
        }
        if self.search_active {
            self.dismiss_inline_search(db);
            return;
        }
        if self.lib_sheet_open {
            self.lib_sheet_open = false;
            return;
        }
        if self.ext_page_open() {
            self.close_extensions_page();
            return;
        }
        if self.migrate_confirm.is_some() {
            self.migrate_confirm = None;
            return;
        }
        if self.bulk_back() {
            return;
        }
        if self.setup_handle_back(db) {
            return;
        }
        if self.chapter_selection.is_some() {
            self.clear_chapter_selection();
            return;
        }
        if self.screen == Screen::TrackingLinkLibrary {
            self.tracking_library_left();
        }
        if self.screen == Screen::Reader {
            self.cmds.push(AppCmd::CancelReaderPages);
            self.cmds.push(AppCmd::SetKeepScreenOn(false));
            // A scrolled strip moves the page shown without saving; keep the place now.
            let now = ui_player::wall_ms();
            if self.reader.as_ref().is_some_and(|r| !r.pages.is_empty()) {
                self.save_reader_progress(now, db);
            }
            self.close_reader_usage(now, db);
            self.reader = None;
            if let Some(m) = self.detail_manga.as_ref() {
                self.detail_chapters = db.list_chapters(m.id).unwrap_or_default();
                self.detail_manga = db.get_manga_by_id(m.id).unwrap_or_else(|_| self.detail_manga.clone());
            }
            self.reload_library_after_marks(db);
            if !self.check_writes_elsewhere {
                if self.private_unlocked {
                    self.reload_private_library(db);
                }
                self.private_count = db.count_private_library(self.kind());
            }
            self.reload_history(db, self.kind());
            self.maybe_auto_sync(db);
        }
        // The two-column page, with only the tab under it: Back leaves the tab.
        if self.more_page_is_root() {
            self.enter_main_tab(MainTab::Library, db, ui_tabs::TabEntry::Press, None);
            return;
        }
        let mut popped = self.back_stack.pop();
        // The wide touch layout has no page of sections to go back to: Settings is left whole.
        if matches!(popped, Some((Screen::Settings, _))) && self.pane_room_ok() {
            popped = self.back_stack.pop().or(popped);
        }
        if let Some((prev, prev_scroll)) = popped {
            let from_languages = self.screen == Screen::Languages;
            let back_to_title = prev == Screen::MangaDetail;
            self.screen = prev;
            if back_to_title {
                let at = self.back_stack.len();
                self.restore_title_after_back(at, db);
            }
            // Back where you were; the next frame re-measures and clamps it.
            self.scroll_y = prev_scroll;
            self.max_scroll = self.max_scroll.max(prev_scroll);
            self.bar_mini = false;
            self.bar_scroll = self.scroll_y;
            self.fling_vel = 0.0;
            self.refresh_secure_screen();
            self.sync_inline_search();
            if from_languages {
                self.after_languages_closed();
            }
            return;
        }
        if !matches!(self.screen, Screen::Main(MainTab::Library)) {
            self.enter_main_tab(MainTab::Library, db, ui_tabs::TabEntry::Press, None);
            return;
        }
        // A window closes by its own button; Esc or a mouse's back button never quits.
        if !self.desktop {
            self.cmds.push(AppCmd::ExitApp);
        }
    }

    /// Where the activity indicators are (seconds on their own clock).
    pub fn spin_phase(&self) -> f32 {
        self.spin_t
    }

    /// When the host should next wake for an indicator or a reader request deadline.
    /// Reader retries also wake while the screen has no activity indicator.
    pub fn indicator_wake_ms(&self) -> Option<u64> {
        let pages = self.reader.as_ref().and_then(|r| {
            r.page_pending.values().map(|at| at.saturating_add(PAGE_REQUEST_TIMEOUT_MS))
                .chain(r.page_retry_at.values().copied())
                .chain(r.page_reload_after.values().copied())
                .chain(r.page_list_since.filter(|_| r.loading_pages).map(|at| at.saturating_add(PAGE_REQUEST_TIMEOUT_MS))).min()
        });
        let spin = (self.indicator_drawn && !self.needs_scroll_frame())
            .then_some(self.spin_next_ms.unwrap_or(0));
        spin.into_iter().chain(pages).min()
    }

    /// Turns a shown indicator by one whole step when its time has come and nothing else moves;
    /// true when it moved (draw the page again). Its own clock moves by exactly one step, so it
    /// turns at the same speed as when frames step it, and the whole page is drawn eight times a
    /// second (two under Reduce motion) instead of at every refresh.
    pub fn tick_indicator(&mut self, now_ms: u64) -> bool {
        if self.screen == Screen::Main(MainTab::Browse) && self.browse_subtab == BrowseSubTab::Extensions {
            self.refresh_repo_lists(Self::repo_now(), false);
        }
        let pages_changed = self.reader_page_watch(now_ms);
        if pages_changed {
            return true;
        }
        if !self.indicator_drawn || self.needs_scroll_frame() {
            // Nothing shown, or a glide steps it with every frame.
            self.spin_next_ms = None;
            return false;
        }
        let speed = if self.reduced_motion() { 0.25 } else { 1.0 };
        let every_ms = (INDICATOR_STEP_S / speed * 1000.0).round() as u64;
        match self.spin_next_ms {
            Some(at) if now_ms >= at => {
                self.spin_t = (self.spin_t + INDICATOR_STEP_S) % 600.0;
                self.spin_next_ms = Some(now_ms + every_ms);
                true
            }
            Some(_) => false,
            None => {
                self.spin_next_ms = Some(now_ms + every_ms);
                false
            }
        }
    }

    pub fn needs_scroll_frame(&self) -> bool {
        // A page that asked to be drawn again at once (a measured layout, a timed note) and the
        // version pick easing to its height. A shown indicator alone does not count: it turns by
        // whole steps (`tick_indicator`), and a frame every refresh only for it kept a phone
        // drawing the whole page 120 times a second for as long as a library check ran.
        if self.spinner_drawn || self.pick_h.is_some() || self.big_moving() {
            return true;
        }
        if let Some(r) = self.reader.as_ref() {
            if r.mode == ReaderMode::Webtoon && (r.strip_vel.abs() > 12.0 || r.should_promote_webtoon_next()) {
                return true;
            }
            if !self.touch.active && r.page_drag_x.abs() > 0.8 {
                return true;
            }
        }
        self.jump_vel.abs() > 12.0 || self.lib_spring.is_some() || self.fling_vel.abs() > 12.0 || self.title_left_fling.abs() > 12.0 || self.motion.moving() || self.motion_goals_pending() || self.glass_press_goal() != self.motion.press[0].to
    }

    /// Where the press light should be heading: lit while the pointer is held on a small piece of
    /// glass (Modern only).
    fn glass_press_goal(&self) -> f32 {
        if self.animate_ui() && self.touch.active && !self.touch.moved && self.press_over.is_some() { 1.0 } else { 0.0 }
    }

    /// Aims the press springs: the glass lights at once and grows 2.7% (a button) or 1% (a bar);
    /// reduced motion and the reader or player keep the light but not the growth.
    fn aim_press(&mut self) {
        if !self.animate_ui() {
            self.motion.press[0].x = 0.0;
            self.motion.press[0].to = 0.0;
            self.motion.press[0].v = 0.0;
            self.motion.scale[0].x = 1.0;
            self.motion.scale[0].to = 1.0;
            self.motion.scale[0].v = 0.0;
            return;
        }
        let on = self.glass_press_goal();
        let grow = match self.press_over {
            Some(true) => 0.01,
            _ => 0.027,
        } * self.pointer_calm();
        let still = self.motion.reduced || matches!(self.screen, Screen::Reader | Screen::Player) || self.on_glass_tab_bar(self.touch.start_x, self.touch.start_y);
        self.motion.press[0].go(on);
        self.motion.scale[0].go(if on > 0.5 && !still { 1.0 + grow } else { 1.0 });
    }

    pub fn step_scroll(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.001, 0.033);
        self.last_frame = now;
        self.step_scroll_by(dt);
    }

    /// One step for a frame the display stamped `frame_ns` (Android's vsync time): the time step is
    /// the difference between consecutive frame times, not the wall clock at this moment.
    pub fn step_frame(&mut self, frame_ns: i64) {
        let dt = self.frame_clock.dt_from_frame_time(frame_ns);
        self.last_frame = Instant::now();
        self.step_scroll_by(dt);
    }

    /// One step where only the wall clock (`now_ns`) is known: whole refresh periods, phase-locked.
    pub fn step_scroll_locked(&mut self, now_ns: i64) {
        let dt = self.frame_clock.dt_from_wall(now_ns);
        self.last_frame = Instant::now();
        self.step_scroll_by(dt);
    }

    /// One step of every glide and spring for `dt` seconds (the host passes the time since the
    /// last frame; tests pass a fixed one).
    pub fn step_scroll_by(&mut self, dt: f32) {
        self.big_step(dt);
        // The indicators turn by the display's own steps; Reduce motion slows them to a quarter.
        self.spin_t = (self.spin_t + dt * if self.reduced_motion() { 0.25 } else { 1.0 }) % 600.0;
        self.aim_press();
        self.aim_motion();
        self.step_jump(dt);
        self.motion.step(dt);
        self.drop_settled_ghost();
        self.drop_settled_pop();
        self.step_pull_spring(dt);
        if let Some(r) = self.reader.as_mut() {
            if !self.touch.active && r.page_drag_x.abs() > 0.8 {
                r.page_drag_x *= (-18.0 * dt).exp();
                if r.page_drag_x.abs() <= 0.8 {
                    r.page_drag_x = 0.0;
                }
            }
            if r.mode == ReaderMode::Webtoon && r.strip_vel.abs() > 14.0 && !self.touch.active {
                r.strip_scroll = (r.strip_scroll - glide_distance(r.strip_vel, dt)).clamp(0.0, r.strip_max_scroll.max(0.0));
                r.strip_vel = glide_step(r.strip_vel, dt, self.density);
                if r.strip_scroll <= 0.0 || r.strip_scroll >= r.strip_max_scroll {
                    r.strip_vel = 0.0;
                }
            } else if !self.touch.active {
                r.strip_vel = 0.0;
            }
            if !self.touch.active {
                r.strip_pull_top = 0.0;
            }
            let _ = self.maybe_promote_webtoon_next_chapter();
            return;
        }
        if self.title_left_fling.abs() > 14.0 && !self.touch.active {
            self.scroll_title_left(glide_distance(self.title_left_fling, dt));
            self.title_left_fling = glide_step(self.title_left_fling, dt, self.density);
            let (now, max) = (self.title_left_scroll(), self.title_left_max());
            if now <= 0.0 || now >= max {
                self.title_left_fling = 0.0;
            }
        } else if !self.touch.active {
            self.title_left_fling = 0.0;
        }
        if self.fling_vel.abs() > 14.0 && !self.touch.active {
            self.scroll_y = (self.scroll_y - glide_distance(self.fling_vel, dt)).clamp(0.0, self.max_scroll.max(0.0));
            self.track_bar_scroll();
            self.fling_vel = glide_step(self.fling_vel, dt, self.density);
            if self.scroll_y <= 0.0 || self.scroll_y >= self.max_scroll {
                self.fling_vel = 0.0;
            }
        } else if !self.touch.active {
            self.fling_vel = 0.0;
        }
    }

    fn reader_pan_bounds(&self) -> (f32, f32, f32) {
        let Some(r) = self.reader.as_ref() else {
            return (0.0, 0.0, 0.0);
        };
        if r.zoom <= 1.01 {
            return (0.0, 0.0, 0.0);
        }
        let w = self.width;
        let h = self.height;
        if r.mode == ReaderMode::Webtoon {
            return (-w * (r.zoom - 1.0) * 0.5, w * (r.zoom - 1.0) * 0.5, 0.0);
        }
        if self.is_dual_page_active() {
            let half_w = w * 0.5;
            let i0 = r.current_page;
            let i1 = i0 + 1;
            let is_rtl = r.mode.reads_rtl();
            let next_is_wide = r
                .page_sizes
                .get(&i1)
                .is_some_and(|&(pw, ph)| pw as f32 > ph.max(1) as f32 * 1.15);
            let slot_size = |idx: usize| -> Option<(f32, f32)> {
                if idx >= r.pages.len() || (idx == i1 && next_is_wide) {
                    return None;
                }
                let (pw, ph) = r
                    .page_sizes
                    .get(&idx)
                    .copied()
                    .unwrap_or((half_w.max(1.0) as u32, h.max(1.0) as u32));
                let scale = (half_w / pw.max(1) as f32).min(h / ph.max(1) as f32) * r.zoom;
                Some((pw as f32 * scale, ph as f32 * scale))
            };
            let (left_idx, right_idx) = if is_rtl { (i1, i0) } else { (i0, i1) };
            let left_sz = slot_size(left_idx);
            let right_sz = slot_size(right_idx);
            let max_px = match (left_sz, right_sz) {
                (Some((dw_l, _)), _) => (dw_l - half_w).max(0.0),
                (None, Some(_)) => half_w * 0.5,
                (None, None) => w * (r.zoom - 1.0) * 0.5,
            };
            let min_px = match (left_sz, right_sz) {
                (_, Some((dw_r, _))) => -(dw_r - half_w).max(0.0),
                (Some(_), None) => -half_w * 0.5,
                (None, None) => -w * (r.zoom - 1.0) * 0.5,
            };
            let max_dh = left_sz
                .map(|(_, dh)| dh)
                .unwrap_or(0.0)
                .max(right_sz.map(|(_, dh)| dh).unwrap_or(0.0));
            let max_py = ((max_dh - h) * 0.5).max(0.0);
            (min_px.min(max_px), max_px.max(min_px), max_py)
        } else {
            let (pw, ph) = r
                .page_sizes
                .get(&r.current_page)
                .copied()
                .unwrap_or((w.max(1.0) as u32, h.max(1.0) as u32));
            let scale = (w / pw.max(1) as f32).min(h / ph.max(1) as f32) * r.zoom;
            let dw = pw as f32 * scale;
            let dh = ph as f32 * scale;
            let max_px = ((dw - w) * 0.5).max(0.0);
            let max_py = ((dh - h) * 0.5).max(0.0);
            (-max_px, max_px, max_py)
        }
    }

    fn clamp_reader_pan(&mut self) {
        let (min_px, max_px, max_py) = self.reader_pan_bounds();
        if let Some(r) = self.reader.as_mut() {
            if r.zoom <= 1.01 {
                r.pan_x = 0.0;
                r.pan_y = 0.0;
            } else {
                r.pan_x = r.pan_x.clamp(min_px, max_px);
                r.pan_y = r.pan_y.clamp(-max_py, max_py);
            }
        }
    }

    pub fn on_pinch(&mut self, phase: i32, scale: f32, fx: f32, fy: f32) {
        let cx = self.width * 0.5;
        let cy = self.height * 0.5;
        let Some(r) = self.reader.as_mut() else { return };
        if phase == 0 {
            self.pinching = true;
            self.pinch_base_zoom = r.zoom;
        } else if phase == 1 && self.pinching {
            let factor = if scale.is_finite() { scale.clamp(0.5, 2.0) } else { 1.0 };
            let old = r.zoom.max(0.01);
            let new = (old * factor).clamp(1.0, 4.0);
            let ratio = new / old;
            r.pan_x = (fx - cx) * (1.0 - ratio) + r.pan_x * ratio;
            r.pan_y = (fy - cy) * (1.0 - ratio) + r.pan_y * ratio;
            r.zoom = new;
            self.clamp_reader_pan();
        } else if phase == 2 {
            self.pinching = false;
            if r.zoom <= 1.03 {
                r.zoom = 1.0;
                r.pan_x = 0.0;
                r.pan_y = 0.0;
            } else {
                self.clamp_reader_pan();
            }
        }
    }

    pub fn on_touch_up_with_vel(&mut self, x: f32, y: f32, vx: f32, vy: f32, now_ms: u64, db: &MangaDb) {
        if vx.is_finite() {
            self.touch.vel_x = vx;
        }
        // The platform's reading remembers the last 100 ms or more, so just after a turn it can
        // still point the old way. The finger's own latest speed wins when they disagree.
        if vy.is_finite() && !(vy.signum() != self.touch.vel_y.signum() && self.touch.vel_y.abs() > 60.0) {
            self.touch.vel_y = vy;
        }
        self.on_touch(2, x, y, now_ms, db);
    }

    pub fn on_touch(&mut self, kind: i32, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
        if self.big_owns_input() && self.big_touch(kind, x, y, now_ms, db) {
            return;
        }
        // The app's question box keeps every touch to itself.
        if self.phone_prompt.is_some() {
            self.prompt_touch(kind, x, y, db);
            return;
        }
        // A touch the system took away (Back from the side, Home from the bottom) ends with
        // nothing done, wherever it was.
        if kind == 3 {
            self.cancel_touch();
            if self.screen == Screen::Player {
                self.player_touch(3, x, y, now_ms, db);
            }
            return;
        }
        // The page may move now: covers that had no room get another go.
        self.cover_room_changed();
        // A page beside the desktop's sidebar: presses on the sidebar pick a tab, and the
        // page gets its own positions, as it was drawn shifted right.
        self.fit_frame();
        let side = self.side_frame();
        if side > 0.0 {
            if kind == 0 {
                self.side_press = x < side;
                self.nav_drag_active = self.side_press && self.can_scrub_glass_rail(x, y);
                self.nav_drag_scrubbed = false;
                self.nav_drag_place = None;
                if self.nav_drag_active {
                    self.last_frame = Instant::now();
                    self.touch.start_x = x;
                    self.touch.start_y = y;
                    self.touch.moved = false;
                }
            }
            if self.side_press && self.pick_open() {
                // The pick over the page owns every press: one on the sidebar only closes it.
                if kind == 2 {
                    self.side_press = false;
                    self.nav_drag_active = false;
                    self.nav_drag_scrubbed = false;
                    self.nav_drag_place = None;
                    self.dismiss_jump_list(db);
                }
                return;
            }
            if self.side_press {
                if kind == 1 && self.nav_drag_active {
                    let slop = 10.0 * self.density;
                    if self.nav_drag_scrubbed || (y - self.touch.start_y).abs() > slop * 0.6 {
                        self.nav_drag_scrubbed = true;
                        self.touch.moved = true;
                        let (first_cy, step) = if self.rail_on() {
                            let r0 = self.rail_tab_rect(0);
                            (r0.y + r0.h * 0.5, r0.h)
                        } else {
                            let r0 = self.side_row(0);
                            let (_, item) = self.sidebar_layout();
                            (r0.y + r0.h * 0.5, item)
                        };
                        self.nav_drag_place = Some(Self::scrub_place_along(y, first_cy, step, (MainTab::ALL.len() - 1) as f32, 0.12));
                        self.last_frame = Instant::now();
                    }
                } else if kind == 2 {
                    self.side_press = false;
                    let was_scrub = std::mem::take(&mut self.nav_drag_scrubbed);
                    self.nav_drag_active = false;
                    self.nav_drag_place = None;
                    if was_scrub {
                        let (top_y, step) = if self.rail_on() {
                            let r0 = self.rail_tab_rect(0);
                            (r0.y, r0.h)
                        } else {
                            self.sidebar_layout()
                        };
                        let idx = (((y - top_y) / step.max(1.0)).floor().max(0.0) as usize).min(MainTab::ALL.len() - 1);
                        let tab = MainTab::ALL[idx];
                        if self.tab_owner() != Some(tab) {
                            self.switch_main_tab(tab, db);
                            self.fit_frame();
                        }
                        return;
                    }
                    let (start, item) = self.sidebar_layout();
                    // The opened phone's rail has its own tab places.
                    let rail_tab = self.rail_on().then(|| self.rail_tab_at(x, y)).flatten();
                    // Modern's rows are capsules inset in the column: the margin round them is not a tab.
                    let row = if y >= start { ((y - start) / item) as usize } else { usize::MAX };
                    let on_panel = !self.modern() || (row < MainTab::ALL.len() && self.side_row(row).contains(x, y));
                    let tab = if self.rail_on() { rail_tab } else if on_panel && y >= start { MainTab::ALL.get(row).copied() } else { None };
                    if let Some(tab) = tab {
                        self.switch_main_tab(tab, db);
                        self.fit_frame();
                    } else if self.lib_sheet_open {
                        // A touch outside the panel only closes it, the sidebar's blank part too.
                        self.lib_sheet_open = false;
                    }
                }
                return;
            }
        }
        let x = x - self.frame_shift();
        if self.toast_touch(kind, x, y, db) {
            return;
        }
        match kind {
            0 => self.pressed = self.press_target(x, y),
            2 => self.pressed = None,
            _ => {}
        }
        // The chapter list keeps every touch to itself while it is open.
        if self.jump_open && self.jump_touch(kind, x, y, now_ms, db) {
            return;
        }
        if self.screen == Screen::Player {
            // The browser-check card covers the video and its controls: its buttons get the taps.
            if self.browser_check_layout().is_some() {
                if kind == 2 {
                    self.handle_tap(x, y, now_ms, db);
                }
                return;
            }
            self.player_touch(kind, x, y, now_ms, db);
            return;
        }
        let slop = 10.0 * self.density;
        match kind {
            0 => {
                self.last_frame = Instant::now();
                self.touch.active = true;
                self.pull_dist = 0.0;
                self.lib_pull = 0.0;
                self.stop_pull_spring();
                self.lib_pull_armed = self.scroll_y <= 0.0;
                if let Some(r) = self.reader.as_mut() {
                    r.strip_anchor = None;
                    r.strip_pull_top = 0.0;
                }
                self.touch.start_x = x;
                self.touch.start_y = y;
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.recent_n = 0;
                self.touch.push_recent(y, now_ms);
                self.touch.moved = false;
                self.touch.last_ms = now_ms;
                self.touch.down_ms = now_ms;
                self.touch.long_fired = false;
                self.edge_down = self.in_gesture_strip(x + self.frame_shift());
                self.cat_drag_start = self.cat_strip_hit(x, y).then_some(self.cat_scroll);
                self.cat_gesture = None;
                self.nav_drag_active = self.can_scrub_glass_nav(x, y);
                self.nav_drag_scrubbed = false;
                self.nav_drag_place = None;
                self.seg_drag_kind = if self.nav_drag_active { None } else { self.hit_scrub_seg(x, y) };
                self.seg_drag_active = self.seg_drag_kind.is_some();
                self.seg_drag_scrubbed = false;
                self.seg_drag_place = None;
                self.mini_bar_press = !self.nav_drag_active
                    && !self.seg_drag_active
                    && self.bar_is_mini()
                    && !self.modal_open()
                    && !self.jump_open
                    && self.mini_bar_hit_rect().contains(x, y);
                if self.nav_drag_active || self.seg_drag_active || self.mini_bar_press {
                    self.cat_drag_start = None;
                    self.media_swipe_start = false;
                    self.search_row_drag = None;
                    self.lib_pull_armed = false;
                } else {
                    self.media_swipe_start = self.media_swipe_allowed(x, y);
                    self.search_row_drag = self.search_row_at(y).map(|id| (id, self.search_row_offset(id)));
                }
                self.media_swipe = None;
                self.search_row_sideways = None;
                self.touch.vel_x = 0.0;
                self.touch.vel_y = 0.0;
                // Preserve running momentum for rapid consecutive flicks in the same direction (like Android RecyclerView/Mihon!)
                self.touch.prev_fling_vel = if self.screen == Screen::Reader {
                    self.reader.as_ref().map(|r| r.strip_vel).unwrap_or(0.0)
                } else {
                    self.fling_vel
                };
                self.fling_vel = 0.0;
                // A finger on the wide title page's left pane scrolls that pane, and stops its glide.
                self.left_gesture = self.in_title_left_pane(x);
                if self.left_gesture {
                    self.touch.prev_fling_vel = self.title_left_fling;
                }
                self.title_left_fling = 0.0;
                if let Some(r) = self.reader.as_mut() {
                    r.strip_vel = 0.0;
                    r.page_drag_x = 0.0;
                }
                // A finger on the page bar starts scrubbing through the chapter.
                if let Some(p) = self.reader_bar_page_at(x, y).filter(|_| !self.reader_sheet_open) {
                    self.scrubbing = true;
                    self.scrub_from = self.reader.as_ref().map(|r| r.current_page);
                    self.scrub_to(p);
                }
            }
            1 if self.scrubbing => {
                if let Some(p) = self.reader_bar_page_at_x(x) {
                    self.scrub_to(p);
                }
            }
            1 if self.seg_drag_active => {
                if !self.touch.active || self.pinching {
                    return;
                }
                if (x - self.touch.start_x).hypot(y - self.touch.start_y) > slop {
                    self.touch.moved = true;
                    self.pressed = None;
                }
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.last_ms = now_ms;
                self.last_frame = Instant::now();
                if self.touch.moved || (x - self.touch.start_x).abs() > slop * 0.5 {
                    self.seg_drag_scrubbed = true;
                    if let Some(kind) = self.seg_drag_kind {
                        self.seg_drag_place = self.scrub_seg_place(kind, x);
                    }
                }
            }
            1 if self.mini_bar_press => {
                if !self.touch.active || self.pinching {
                    return;
                }
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.last_ms = now_ms;
                self.last_frame = Instant::now();
            }
            1 if self.title_menu == Some(TitleMenu::Search) && self.touch.active && (x - self.touch.start_x).hypot(y - self.touch.start_y) > slop => {
                // Scrolling puts the little list away (the finger's lift after it is no tap).
                self.close_title_menu();
                self.touch.moved = true;
            }
            // Whatever is open over the page keeps the drag: nothing under it scrolls, and the
            // lift after it is no tap (a computer's wheel is such a drag).
            1 if self.modal_open() => {
                if self.touch.active && (x - self.touch.start_x).hypot(y - self.touch.start_y) > slop {
                    self.touch.moved = true;
                    self.pressed = None;
                }
                // A list too long for its place follows the finger inside its box.
                if self.touch.active && self.choice_menu.is_some() {
                    let dy = y - self.touch.last_y;
                    if self.touch.moved {
                        self.choice_scroll_by(-dy);
                    }
                    self.touch.last_y = y;
                }
                // A long tracking sheet follows the finger.
                if self.touch.active && self.choice_menu.is_none() && self.tracking_panel().is_some() {
                    let dy = y - self.touch.last_y;
                    if self.touch.moved {
                        self.tracking_scroll_by(-dy);
                    }
                    self.touch.last_y = y;
                }
                // A short screen's reader settings sheet follows the finger.
                if self.touch.active && self.reader_sheet_open && self.screen == Screen::Reader {
                    let dy = y - self.touch.last_y;
                    if self.touch.moved {
                        self.reader_sheet_scroll = (self.reader_sheet_scroll - dy).clamp(0.0, self.reader_sheet_max_scroll());
                    }
                    self.touch.last_y = y;
                }
            }
            1 => {
                if !self.touch.active || self.pinching {
                    return;
                }
                let dx = x - self.touch.last_x;
                let dy = y - self.touch.last_y;
                if (x - self.touch.start_x).hypot(y - self.touch.start_y) > slop {
                    self.touch.moved = true;
                    self.pressed = None;
                }
                let dt = ((now_ms.saturating_sub(self.touch.last_ms)) as f32 / 1000.0).max(0.004);
                let inst_vx = dx / dt;
                let inst_vy = dy / dt;
                self.touch.vel_x = self.touch.vel_x * 0.45 + inst_vx * 0.55;
                self.touch.vel_y = self.touch.vel_y * 0.45 + inst_vy * 0.55;
                self.touch.push_recent(y, now_ms);
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.last_ms = now_ms;
                self.last_frame = Instant::now();

                // While the settings list is open the page stays put under the finger.
                if self.nav_drag_active {
                    if self.touch.moved || (x - self.touch.start_x).abs() > slop * 0.6 {
                        self.nav_drag_scrubbed = true;
                        let bar = self.nav_bar_rect();
                        let it0 = self.tab_item_rect(bar, 0);
                        self.nav_drag_place = Some(Self::scrub_place_along(x, it0.x + it0.w * 0.5, it0.w, (MainTab::ALL.len() - 1) as f32, 0.12));
                    }
                } else if self.screen == Screen::Reader && !self.reader_sheet_open {
                    let dual = self.is_dual_page_active();
                    let mut zoomed_pan = false;
                    if let Some(r) = self.reader.as_mut() {
                        if r.zoom > 1.01 {
                            zoomed_pan = true;
                            r.pan_x += dx;
                            if r.mode == ReaderMode::Webtoon {
                                r.strip_scroll = (r.strip_scroll - dy).clamp(0.0, r.strip_max_scroll.max(0.0));
                            } else {
                                r.pan_y += dy;
                            }
                        } else if r.mode == ReaderMode::Webtoon {
                            if r.strip_scroll <= 0.5 && dy > 0.0 && r.chapter_idx + 1 < r.chapters.len() && self.touch.moved {
                                r.strip_scroll = 0.0;
                                r.strip_pull_top = (r.strip_pull_top + dy * 0.5).clamp(0.0, 140.0 * self.density);
                            } else if r.strip_pull_top > 0.0 && dy < 0.0 {
                                let eat = (-dy).min(r.strip_pull_top);
                                r.strip_pull_top -= eat;
                                let rem = dy + eat;
                                if rem < 0.0 {
                                    r.strip_scroll = (r.strip_scroll - rem).clamp(0.0, r.strip_max_scroll.max(0.0));
                                }
                            } else {
                                r.strip_scroll = (r.strip_scroll - dy).clamp(0.0, r.strip_max_scroll.max(0.0));
                            }
                        } else if self.touch.moved && !self.edge_down {
                            // 1:1 live horizontal page drag under the finger, with gentle rubber-band resistance at edges!
                            let mut raw = (x - self.touch.start_x).clamp(-self.width, self.width);
                            let is_rtl = r.mode.reads_rtl();
                            let step = if dual { 2usize } else { 1usize };
                            let at_end = r.pages.is_empty() || r.current_page + step >= r.pages.len();
                            let at_start = r.current_page == 0;
                            let no_next_ch = r.chapter_idx == 0;
                            let no_prev_ch = r.chapter_idx + 1 >= r.chapters.len();
                            let blocked_right = if is_rtl { at_end && no_next_ch } else { at_start && no_prev_ch };
                            let blocked_left = if is_rtl { at_start && no_prev_ch } else { at_end && no_next_ch };
                            if (raw > 0.0 && blocked_right) || (raw < 0.0 && blocked_left) {
                                raw *= 0.28;
                            }
                            r.page_drag_x = raw;
                        }
                    }
                    if zoomed_pan {
                        self.clamp_reader_pan();
                    }
                    if self.maybe_promote_webtoon_next_chapter() {
                        self.flush_reader_progress(now_ms as i64, db);
                    }
                } else if self.touch.moved && self.media_swipe_move(x, y) {
                    // A sideways swipe on the Library: the page stays put under the finger.
                } else if self.touch.moved && self.drag_cat_strip(x, y) {
                    // The chips follow the finger; the page stays put.
                } else if self.touch.moved && self.drag_search_row(x, y) {
                    // A row of covers follows the finger; the page stays put.
                } else if self.touch.moved {
                    if self.touch_on_settings_list(self.touch.start_x) {
                        // The list of sections scrolls by itself; the section's page stays.
                        self.settings_list_drag(dy);
                    } else if !(self.use_nav_rail() && self.touch.start_x < self.nav_rail_width()) {
                        // Pull to refresh: dragging down at the top of a manga page.
                        let can_pull = self.screen == Screen::MangaDetail && !self.detail_loading && !self.left_gesture;
                        if self.left_gesture {
                            self.scroll_title_left(dy);
                        } else if can_pull && (self.pull_dist > 0.0 || (self.scroll_y <= 0.0 && dy > 0.0)) {
                            self.pull_dist = (self.pull_dist + dy * 0.5).max(0.0);
                        } else if self.library_pull_move(dy) {
                            // Pulling the Library or Updates down at its top: the page follows.
                        } else {
                            self.scroll_y = (self.scroll_y - dy).clamp(0.0, self.max_scroll.max(0.0));
                            self.track_bar_scroll();
                        }
                    }
                }
            }
            2 => {
                if !self.touch.active {
                    return;
                }
                self.touch.active = false;
                let strip_slid = self.cat_gesture == Some(true);
                self.cat_drag_start = None;
                self.cat_gesture = None;
                let nav_was_active = std::mem::take(&mut self.nav_drag_active);
                let nav_scrubbed = std::mem::take(&mut self.nav_drag_scrubbed);
                self.nav_drag_place = None;
                let seg_was_active = std::mem::take(&mut self.seg_drag_active);
                let seg_kind = self.seg_drag_kind.take();
                let seg_scrubbed = std::mem::take(&mut self.seg_drag_scrubbed);
                self.seg_drag_place = None;
                let mini_was_pressed = std::mem::take(&mut self.mini_bar_press);
                // A finger that rested before lifting has no speed left: an old reading must
                // not start a glide.
                if now_ms.saturating_sub(self.touch.last_ms) > 100 {
                    self.touch.vel_x = 0.0;
                    self.touch.vel_y = 0.0;
                }
                // A finger that has hardly travelled over its last moments (it slowed to a stop,
                // or jumped a pixel or two as it lifted) has no speed, whatever the readings say.
                if self.touch.travel_in_window(LIFT_WINDOW_MS) < LIFT_TRAVEL_DP * self.density {
                    self.touch.vel_y = 0.0;
                }
                // If the finger/mouse stayed down past LONG_PRESS_MS before releasing, fire the
                // hold-click action now even if no intermediate frame tick fired yet.
                if !self.touch.moved && !self.touch.long_fired && !self.modal_open() {
                    self.touch.active = true;
                    self.check_long_press(now_ms);
                    self.touch.active = false;
                }
                if std::mem::take(&mut self.touch.long_fired) {
                    // The hold already picked the row; letting go does nothing more.
                    self.last_frame = Instant::now();
                    return;
                }
                self.last_frame = Instant::now();
                if self.scrubbing {
                    // Let go on a page: remember it and load the pages around it.
                    self.scrubbing = false;
                    self.save_reader_progress(now_ms as i64, db);
                    self.queue_reader_preloads();
                    return;
                }
                if self.pinching {
                    return;
                }
                if mini_was_pressed && self.bar_is_mini() {
                    let pad = 28.0 * self.density;
                    let mr = self.mini_bar_rect();
                    let near = Rect::new(mr.x - pad, mr.y - pad, mr.w + 2.0 * pad, mr.h + 2.0 * pad);
                    if near.contains(x, y) {
                        self.bar_mini = false;
                        self.bar_scroll = self.scroll_y;
                        self.fling_vel = 0.0;
                    }
                    return;
                }
                if seg_was_active && seg_scrubbed {
                    if let Some(kind) = seg_kind {
                        self.finish_seg_scrub(kind, x, db);
                    }
                    return;
                }
                if self.touch.moved && self.modal_open() {
                    if self.choice_menu.is_none() && self.tracking_panel().is_some() {
                        self.tracking_settle();
                    }
                    return;
                }
                if self.media_swipe_finish(x, y, db) {
                    return;
                }
                if self.pull_dist > 0.0 {
                    let go = self.pull_dist >= self.pull_threshold();
                    self.pull_dist = 0.0;
                    if go {
                        self.refresh_detail_manga();
                    }
                    return;
                }
                if self.lib_pull > 0.0 {
                    // Let go of a pull: the check starts if it was deliberate; the page springs back.
                    self.library_pull_release(now_ms);
                    return;
                }
                if nav_was_active && nav_scrubbed {
                    let bar = self.nav_bar_rect();
                    let idx = glass_parts::bar_column_at(bar, x, MainTab::ALL.len(), self.density);
                    let target_tab = MainTab::ALL[idx];
                    if self.tab_owner() != Some(target_tab) {
                        self.switch_main_tab(target_tab, db);
                    }
                    return;
                }
                if self.touch.moved && !self.lib_sheet_open && self.migrate_confirm.is_none() {
                    if self.screen == Screen::Reader {
                        let flip = self.reader.as_ref().and_then(|r| {
                            if r.mode == ReaderMode::Webtoon || r.zoom > 1.01 {
                                return None;
                            }
                            let drag = r.page_drag_x;
                            let vx = self.touch.vel_x;
                            let dist_thresh = self.width * 0.14;
                            let vel_thresh = 360.0 * self.density;
                            let swiped_right = drag > dist_thresh || (vx > vel_thresh && drag > 12.0 * self.density);
                            let swiped_left = drag < -dist_thresh || (vx < -vel_thresh && drag < -12.0 * self.density);
                            let is_rtl = r.mode.reads_rtl();
                            if swiped_right {
                                Some((if is_rtl { 1isize } else { -1isize }, drag))
                            } else if swiped_left {
                                Some((if is_rtl { -1isize } else { 1isize }, drag))
                            } else {
                                None
                            }
                        });
                        let pull_thresh = self.pull_threshold();
                        if let Some((delta, prev_drag)) = flip {
                            let step_w = self.width + 16.0 * self.density;
                            if self.reader_step_page(delta, now_ms as i64, db) {
                                if let Some(r) = self.reader.as_mut() {
                                    // Smoothly glide the newly arrived page from its dragged edge to center!
                                    r.page_drag_x = if prev_drag > 0.0 {
                                        prev_drag - step_w
                                    } else {
                                        prev_drag + step_w
                                    };
                                }
                            }
                        } else if let Some(r) = self.reader.as_mut() {
                            if r.mode == ReaderMode::Webtoon && r.zoom <= 1.01 {
                                let pull_top = std::mem::take(&mut r.strip_pull_top);
                                if pull_top >= pull_thresh {
                                    r.strip_vel = 0.0;
                                    self.reader_switch_chapter_at(1, true, now_ms as i64, db);
                                    return;
                                }
                                r.strip_vel = fling_after(self.touch.vel_y, self.touch.prev_fling_vel, self.density);
                                let _ = self.maybe_promote_webtoon_next_chapter();
                                self.flush_reader_progress(now_ms as i64, db);
                            } else {
                                r.strip_pull_top = 0.0;
                            }
                        }
                    } else if self.search_row_sideways == Some(true) || strip_slid || self.touch_on_settings_list(self.touch.start_x) {
                        self.fling_vel = 0.0;
                    } else if std::mem::take(&mut self.left_gesture) {
                        self.fling_vel = 0.0;
                        self.title_left_fling = fling_after(self.touch.vel_y, self.touch.prev_fling_vel, self.density);
                    } else {
                        self.fling_vel = fling_after(self.touch.vel_y, self.touch.prev_fling_vel, self.density);
                    }
                    return;
                }
                // A finger put down on a gliding list only stops it, as on Android — except taps
                // on the floating navbar chrome, which always respond immediately.
                if self.screen != Screen::Reader
                    && !self.on_glass_tab_bar(x, y)
                    && self.touch.prev_fling_vel.abs() > STOP_NOT_TAP * self.density
                {
                    return;
                }
                self.handle_tap(x, y, now_ms, db);
            }
            4 => {
                self.last_frame = Instant::now();
                self.touch.active = true;
                self.touch.start_x = x;
                self.touch.start_y = y;
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.moved = true;
                self.touch.last_ms = now_ms;
                self.touch.vel_x = 0.0;
                self.touch.vel_y = 0.0;
            }
            _ => {
                self.touch.active = false;
            }
        }
    }

    fn scrub_place_along(pos: f32, first_center: f32, step: f32, max_c: f32, edge: f32) -> f32 {
        let col = (pos - first_center) / step.max(1.0);
        if col < 0.0 {
            (col * 0.35).max(-edge)
        } else if col > max_c {
            max_c + ((col - max_c) * 0.35).min(edge)
        } else {
            col
        }
    }

    /// Live drag state `(place, held)` for a specific segmented pill control.
    pub fn seg_drag_state(&self, kind: SegDragKind) -> (Option<f32>, bool) {
        if self.seg_drag_active && self.seg_drag_kind == Some(kind) {
            (self.seg_drag_place, true)
        } else {
            (None, false)
        }
    }

    /// Screen-space rect of the Extensions screen's `Manga | Anime` pill, when shown.
    pub fn ext_kind_tabs_rect(&self) -> Option<Rect> {
        if self.screen != Screen::Main(MainTab::Browse)
            || self.browse_subtab != BrowseSubTab::Extensions
            || self.extensions_empty_page().is_some()
        {
            return None;
        }
        let d = self.density;
        let (cx, cw) = (self.content_left(), self.content_width());
        let y0 = self.page_top() - self.scroll_y;
        self.ext_top_rows()
            .into_iter()
            .find(|(_, _, r)| *r == ExtRow::KindTabs)
            .map(|(ry, rh, _)| Rect::new(cx + 16.0 * d, y0 + ry, cw - 32.0 * d, rh))
    }

    /// Screen-space rect of the `Dark | Light | System` Theme segmented track, when shown.
    pub fn theme_track_rect(&self) -> Option<Rect> {
        if !self.look_rows_shown() {
            return None;
        }
        if self.screen == Screen::SettingsSub(SettingsSection::Appearance) {
            let opts = self.theme_option_rects();
            if opts[0].w > 0.0 {
                return Some(Rect::new(opts[0].x, opts[0].y, (opts[2].x + opts[2].w) - opts[0].x, opts[0].h));
            }
        } else if self.settings_wide() {
            let top = self.header_bottom() - self.scroll_y;
            let lay = self.settings_wide_layout();
            return lay.boxes.iter().find_map(|b| {
                b.theme.as_ref().map(|(_, opts)| {
                    Rect::new(opts[0].x, opts[0].y + top, (opts[2].x + opts[2].w) - opts[0].x, opts[0].h)
                })
            });
        }
        None
    }

    /// Screen-space rect of the Statistics `All | Manga | Anime` segmented track, when shown.
    pub fn stats_media_track_rect(&self) -> Option<Rect> {
        if self.screen != Screen::Statistics {
            return None;
        }
        let lay = self.statistics_layout();
        let first = lay.media_pills[0].1;
        let last = lay.media_pills[2].1;
        let w = (last.x + last.w) - first.x;
        (w > 0.0 && first.h > 0.0).then(|| Rect::new(first.x, first.y, w, first.h))
    }

    pub(crate) fn hit_scrub_seg(&self, x: f32, y: f32) -> Option<SegDragKind> {
        if !self.animate_ui() || !self.modern() || !self.settings.frosted_glass || self.jump_open {
            return None;
        }
        // Library glass sheet pills live inside the sheet modal.
        if self.lib_sheet_open && self.choice_menu.is_none() && self.cover_menu.is_none() {
            if let Some(p) = self.lib_panel() {
                if p.tabs.track.contains(x, y) {
                    return Some(SegDragKind::LibPanelTab);
                }
                if p.modes.is_some_and(|m| m.track.contains(x, y)) {
                    return Some(SegDragKind::LibPanelDisplay);
                }
            }
            return None;
        }
        if self.modal_open() {
            return None;
        }
        if self.can_scrub_media_switch(x, y) {
            return Some(SegDragKind::MediaSwitch);
        }
        let hb = self.header_bottom();
        if self.screen == Screen::SourceBrowse && self.local_empty_page().is_none() {
            let (pop, lat, _) = self.browse_bar_parts();
            if lat.w > 0.0 && (pop.contains(x, y) || lat.contains(x, y)) {
                return Some(SegDragKind::SourceFeed);
            }
        }
        if y >= hb {
            if self.ext_kind_tabs_rect().is_some_and(|r| r.contains(x, y)) {
                return Some(SegDragKind::ExtKindTabs);
            }
            if self.theme_track_rect().is_some_and(|r| r.contains(x, y)) {
                return Some(SegDragKind::ThemeMode);
            }
            if self.stats_media_track_rect().is_some_and(|r| r.contains(x, y)) {
                return Some(SegDragKind::StatsMedia);
            }
        }
        None
    }

    fn seg_scrub_metrics(&self, kind: SegDragKind) -> Option<(f32, f32, usize)> {
        match kind {
            SegDragKind::MediaSwitch => {
                let p = self.media_switch_rect();
                let step = p.w * 0.5;
                Some((p.x + step * 0.5, step, 2))
            }
            SegDragKind::ExtKindTabs => {
                let p = self.ext_kind_tabs_rect()?;
                let step = p.w * 0.5;
                Some((p.x + step * 0.5, step, 2))
            }
            SegDragKind::SourceFeed => {
                let (pop, lat, _) = self.browse_bar_parts();
                if lat.w <= 0.0 {
                    return None;
                }
                Some((pop.x + pop.w * 0.5, pop.w, 2))
            }
            SegDragKind::ThemeMode => {
                let p = self.theme_track_rect()?;
                let step = p.w / 3.0;
                Some((p.x + step * 0.5, step, 3))
            }
            SegDragKind::StatsMedia => {
                let p = self.stats_media_track_rect()?;
                let step = p.w / 3.0;
                Some((p.x + step * 0.5, step, 3))
            }
            SegDragKind::LibPanelTab => {
                let p = self.lib_panel()?.tabs.track;
                let n = LibSheetTab::ALL.len();
                let step = p.w / n as f32;
                Some((p.x + step * 0.5, step, n))
            }
            SegDragKind::LibPanelDisplay => {
                let p = self.lib_panel()?.modes?.track;
                let n = LibraryDisplay::ALL.len();
                let step = p.w / n as f32;
                Some((p.x + step * 0.5, step, n))
            }
        }
    }

    fn scrub_seg_place(&self, kind: SegDragKind, x: f32) -> Option<f32> {
        let (first_center, step, count) = self.seg_scrub_metrics(kind)?;
        Some(Self::scrub_place_along(x, first_center, step, (count - 1) as f32, 0.08))
    }

    fn finish_seg_scrub(&mut self, kind: SegDragKind, x: f32, db: &MangaDb) {
        let Some((first_center, step, count)) = self.seg_scrub_metrics(kind) else { return };
        let start_x = first_center - step * 0.5;
        let idx = (((x - start_x) / step.max(1.0)).floor().max(0.0) as usize).min(count - 1);
        match kind {
            SegDragKind::MediaSwitch | SegDragKind::ExtKindTabs => {
                let m = if idx == 0 { MediaKind::Manga } else { MediaKind::Anime };
                if m != self.media_kind() {
                    self.set_media_kind(m, db);
                }
            }
            SegDragKind::SourceFeed => {
                let feed = if idx == 0 { BrowseFeed::Popular } else { BrowseFeed::Latest };
                if !self.browse_feed_selected(feed) {
                    self.set_browse_feed(feed, String::new());
                }
            }
            SegDragKind::ThemeMode => {
                let modes = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System];
                self.set_theme_mode(modes[idx], db);
            }
            SegDragKind::StatsMedia => {
                let modes = [crate::stats::StatsMedia::All, crate::stats::StatsMedia::Manga, crate::stats::StatsMedia::Anime];
                let m = modes[idx];
                if self.stats_ui.filter.media != m {
                    self.stats_ui.filter.media = m;
                    self.stats_ui.selected_bar = None;
                    self.stats_ui.selected_heatmap = None;
                    self.reload_statistics(db);
                }
            }
            SegDragKind::LibPanelTab => {
                self.lib_sheet_tab = LibSheetTab::ALL[idx];
            }
            SegDragKind::LibPanelDisplay => {
                self.lib_sheet_row(0, idx, db);
                self.scroll_y = 0.0;
            }
        }
    }

    fn can_scrub_media_switch(&self, x: f32, y: f32) -> bool {
        self.animate_ui()
            && self.modern()
            && self.settings.frosted_glass
            && self.shows_media_switch()
            && self.media_switch_tappable()
            && !self.modal_open()
            && !self.jump_open
            && !(self.library_flow() && self.selecting_titles())
            && self.media_switch_rect().contains(x, y)
    }

    fn can_scrub_glass_rail(&self, x: f32, y: f32) -> bool {
        if !self.animate_ui() || !self.settings.frosted_glass || self.modal_open() || self.jump_open {
            return false;
        }
        if self.rail_glass() {
            return self.rail_panel_rect().contains(x, y);
        }
        if self.desktop_sidebar_shown() {
            let first = self.side_row(0);
            let last = self.side_row(MainTab::ALL.len() - 1);
            let band = Rect::new(first.x, first.y, first.w, (last.y + last.h - first.y).max(0.0));
            return band.contains(x, y);
        }
        false
    }

    fn can_scrub_glass_nav(&self, x: f32, y: f32) -> bool {
        self.animate_ui() && self.on_glass_tab_bar(x, y) && !self.modal_open() && !self.bar_is_mini() && !self.jump_open
    }

    fn handle_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
        self.browse_row_focus = None;
        if let Some(layout) = self.browser_check_layout() {
            if y < self.header_bottom() && x < self.back_zone_right() { self.handle_back(db); }
            else if layout.open.contains(x, y) { self.open_browser_check(); }
            else if layout.second.contains(x, y) { self.handle_back(db); }
            return;
        }
        // The empty strips either side of a list page's column are not part of the page.
        if self.side_frame() > 0.0 && self.column_screen() && (x < 0.0 || x >= self.width) && !self.touch_on_settings_list(x) {
            return;
        }
        let d = self.density;
        let hb = self.header_bottom();

        if self.screen == Screen::Reader {
            self.handle_reader_tap(x, y, now_ms, db);
            return;
        }
        if self.lan_qr.is_some() {
            self.lan_qr_tap(x, y, db);
            return;
        }
        if self.history_dialog.is_some() {
            self.history_dialog_tap(x, y, db);
            return;
        }
        if self.torrentio_notice {
            self.torrentio_notice_tap(x, y, db);
            return;
        }
        if self.tracking.question.is_some() {
            self.tracking_alert_tap(x, y, db);
            return;
        }
        if self.addons.asking_delete.is_some() || self.addons.asking_source.is_some() {
            self.addon_dialog_tap(x, y, db);
            return;
        }
        if self.screen == Screen::MangaDetail && self.selecting_chapters() {
            self.selection_tap(x, y, db);
            return;
        }
        if self.screen == Screen::MangaDetail && self.title_menu.is_some() {
            self.title_menu_tap(x, y, db);
            return;
        }
        if self.choice_menu.is_some() {
            self.choice_tap(x, y, db);
            return;
        }
        if self.cover_menu.is_some() {
            self.cover_menu_tap(x, y, db);
            return;
        }
        if self.tracking_panel_tap(x, y, db) {
            return;
        }
        // The wide touch layout's list of sections, left of the section's page: its Back
        // button (the page's) and its rows.
        if self.touch_on_settings_list(x) {
            if self.more_two_col() {
                self.more_list_tap(x, y, db);
            } else if y < hb {
                if self.settings_list_back().contains(x, y) || x < self.back_zone_right() {
                    self.handle_back(db);
                }
            } else {
                self.settings_list_tap(x, y);
            }
            return;
        }
        if matches!(self.screen, Screen::Setup(_)) {
            self.setup_tap(x, y, db);
            return;
        }

        // Modal bottom sheets first (Mihon Filter/Sort/Display sheet & Migration Confirm sheet)
        if self.lib_sheet_open {
            self.handle_lib_sheet_tap(x, y, db);
            return;
        }
        if self.migrate_confirm.is_some() {
            self.handle_migrate_confirm_tap(x, y, now_ms as i64, db);
            return;
        }

        // Unfolded Left Navigation Rail OR Folded Bottom 5-tab bar on Main screens
        if self.use_nav_rail() && x < self.nav_rail_width() {
            // Modern's sidebar is an inset panel: the margin around it is not a tab.
            if self.modern() && self.wide_sidebar() {
                // The capsules are the tabs; the margin round them is not.
                let (start, item) = self.sidebar_layout();
                let row = if y >= start { ((y - start) / item) as usize } else { usize::MAX };
                if row >= MainTab::ALL.len() || !self.side_row(row).contains(x, y) {
                    return;
                }
            }
            // So is the glass rail's: the strip round its panel is not a tab.
            if self.rail_glass() && !self.rail_panel_rect().contains(x, y) {
                return;
            }
            let (start_y, item_h) = self.nav_rail_layout();
            if y >= start_y && y < start_y + item_h * MainTab::ALL.len() as f32 {
                let idx = ((y - start_y) / item_h).floor() as usize;
                if let Some(&tab) = MainTab::ALL.get(idx) {
                    self.switch_main_tab(tab, db);
                }
            }
            return;
        }
        // The pill's Stop, over the bar.
        if self.library_pill_tap(x, y, db) {
            return;
        }
        // Picking covers: the tray is where the bar was, and covers are picked, not opened.
        if self.library_flow() && self.selecting_titles() && y >= self.header_bottom() && self.title_selection_tap(x, y, db) {
            return;
        }
        if (matches!(self.screen, Screen::Main(_)) || self.subpage_bar()) && !self.use_nav_rail() {
            let bar = self.nav_bar_rect();
            let hit = if self.bar_is_mini() {
                self.mini_bar_hit_rect().contains(x, y)
            } else if self.floating_bar() {
                bar.contains(x, y)
            } else {
                y >= bar.y
            };
            if hit && self.bar_is_mini() {
                // The shrunk bar: a tap brings the whole bar back and stops residual fling from re-shrinking it.
                self.bar_mini = false;
                self.bar_scroll = self.scroll_y;
                self.fling_vel = 0.0;
                return;
            }
            if hit {
                let idx = if self.floating_bar() {
                    glass_parts::bar_column_at(bar, x, MainTab::ALL.len(), d)
                } else {
                    let tab_w = bar.w / MainTab::ALL.len() as f32;
                    (((x - bar.x) / tab_w).floor().max(0.0) as usize).min(MainTab::ALL.len() - 1)
                };
                self.switch_main_tab(MainTab::ALL[idx], db);
                return;
            }
        }

        let cx = self.content_left();

        // Header interactions (including inline search back/clear!)
        if y < hb {
            if self.search_active {
                // Modern's Back and Clear are 44 dp round buttons 16 dp in from the edges.
                let (back_to, clear_from) = if self.modern() { (cx + 66.0 * d, self.width - 66.0 * d) } else { (cx + 48.0 * d, self.width - 48.0 * d) };
                if x < back_to {
                    self.dismiss_inline_search(db);
                } else if x > clear_from {
                    self.on_inline_search_changed(String::new());
                    let hint = self.screen_search().map_or(self.tr("Search..."), |s| s.1);
                    self.open_inline_search(String::new(), hint);
                }
                return;
            }
            if (!matches!(self.screen, Screen::Main(_)) || self.ext_has_back()) && x < self.back_zone_right() {
                self.handle_back(db);
                return;
            }
            if self.shows_media_switch() && !self.top_scrolls() && self.media_switch_tappable() {
                let p = self.media_switch_rect();
                if p.contains(x, y) {
                    let kind = if x < p.x + p.w * 0.5 { MediaKind::Manga } else { MediaKind::Anime };
                    if kind != self.media_kind() {
                        self.set_media_kind(kind, db);
                    }
                    return;
                }
            }
            match self.screen {
                Screen::Main(MainTab::Library) if self.library_flow() && self.selecting_titles() => {
                    self.title_selection_header_tap(x, y);
                }
                Screen::Main(MainTab::Library) => {
                    // A phone has two buttons (search, filter): pulling the page down is the
                    // refresh. A computer keeps its three.
                    // The Private chip adds a lock button (on a computer it takes the refresh
                    // button's place): the phone's two icons make room for it.
                    let lock = self.lock_button_shown();
                    let (filter_from, search_from) = if self.desktop || lock { (106.0, 158.0) } else { (54.0, 106.0) };
                    if lock && self.header_box_hit(2, x, y, x > self.width - 54.0 * d) {
                        self.header_lock_tap(db);
                    } else if self.desktop && !lock && self.header_box_hit(2, x, y, x > self.width - 54.0 * d) {
                        let n = self.queue_library_sync();
                        let msg = self.library_sync_message(n);
                        self.toast(msg);
                    } else if self.header_box_hit(1, x, y, x > self.width - filter_from * d) {
                        // The funnel always opens Filter, even after visiting Sort or Display.
                        self.lib_sheet_tab = LibSheetTab::Filter;
                        self.lib_sheet_open = true;
                    } else if self.header_box_hit(0, x, y, x > self.width - search_from * d) {
                        // Live inline Library search!
                        let cur = self.library_query.clone();
                        self.open_inline_search(cur, self.tr("Search library..."));
                    }
                }
                Screen::Main(MainTab::Updates) if self.glass_page() => {
                    if self.desktop && self.header_box_hit(2, x, y, false) {
                        // A computer has no pulling: refresh is the capsule's third button.
                        let n = self.queue_library_sync();
                        let msg = self.library_sync_message(n);
                        self.toast(msg);
                    } else if self.header_box_hit(1, x, y, false) {
                        self.mark_updates_read(db);
                    } else if self.header_box_hit(0, x, y, false) {
                        let cur = self.updates_query.clone();
                        self.open_inline_search(cur, self.tr("Search updates..."));
                    }
                }
                Screen::Main(MainTab::Updates) => {
                    // Only a computer has the button; a phone pulls the page down instead.
                    if self.desktop && self.header_box_hit(0, x, y, x > self.width - 56.0 * d) {
                        let n = self.queue_library_sync();
                        let msg = self.library_sync_message(n);
                        self.toast(msg);
                    }
                }
                Screen::Main(MainTab::History) if self.glass_page() => {
                    if self.header_box_hit(1, x, y, false) {
                        self.request_clear_history(db);
                    } else if self.header_box_hit(0, x, y, false) {
                        let cur = self.history_query.clone();
                        self.open_inline_search(cur, self.tr("Search history..."));
                    }
                }
                Screen::Main(MainTab::History) => {
                    if self.header_box_hit(0, x, y, x > self.classic_zone_left(86.0)) {
                        self.request_clear_history(db);
                    }
                }
                Screen::Main(MainTab::Browse) => match self.browse_subtab {
                    BrowseSubTab::Sources => {
                        if self.header_box_hit(2, x, y, x > self.classic_zone_left(110.0)) {
                            // The Extensions button opens the page of extensions.
                            self.open_extensions_tab();
                        } else if self.header_box_hit(1, x, y, x > self.width - 144.0 * d) {
                            self.open_language_picker();
                        } else if self.header_box_hit(0, x, y, x > self.width - 184.0 * d) {
                            // As in Mihon: the magnifier searches every source.
                            self.source_query.clear();
                            self.global_query.clear();
                            self.global_results.clear();
                            self.search_pinned_only = false;
                            self.push_screen(Screen::GlobalSearch);
                            self.open_inline_search(String::new(), self.tr("Search all sources..."));
                        }
                    }
                    BrowseSubTab::Extensions => {
                        if self.header_box_hit(1, x, y, x > self.classic_zone_left(84.0)) {
                            self.open_language_picker();
                        } else if self.header_box_hit(0, x, y, x > self.width - 140.0 * d) {
                            let cur = self.ext_query.clone();
                            self.open_inline_search(cur, self.tr("Search 1,700+ extensions..."));
                        }
                    }
                    BrowseSubTab::Migrate => {}
                },
                Screen::SourceBrowse if self.glass_page() => {
                    let h = self.header_rects();
                    if h.boxes[0].contains(x, y) {
                        let cur = self.browse_query.clone();
                        self.open_inline_search(cur, self.tr("Search source..."));
                    } else if h.boxes[1].contains(x, y) {
                        if let Some(src) = self.active_source.as_ref() {
                            if !src.base_url.is_empty() {
                                self.cmds.push(AppCmd::OpenWebView { url: src.base_url.clone(), title: src.name.clone() });
                            }
                        }
                    } else if h.n_boxes > 2 && h.boxes[2].contains(x, y) {
                        self.open_site_error_menu(h.boxes[2]);
                    }
                }
                Screen::SourceBrowse => {
                    if self.header_box_hit(1, x, y, x > self.width - 60.0 * d) {
                        let cur = self.browse_query.clone();
                        self.open_inline_search(cur, self.tr("Search source..."));
                    } else if self.header_box_hit(0, x, y, x > self.width - 128.0 * d) {
                        if self.active_source_has_saved_titles() {
                            self.open_site_error_menu(Rect::new(self.width - 128.0 * d, self.top_ins, 112.0 * d, 48.0 * d));
                        } else if let Some(src) = self.active_source.as_ref() {
                            if !src.base_url.is_empty() {
                                self.cmds.push(AppCmd::OpenWebView { url: src.base_url.clone(), title: src.name.clone() });
                            }
                        }
                    }
                }
                Screen::Languages => {
                    if self.header_box_hit(0, x, y, x > self.width - 60.0 * d) {
                        let cur = self.lang_query.clone();
                        self.open_inline_search(cur, "Find a language...");
                    }
                }
                Screen::TranslateModels => {
                    if self.header_box_hit(0, x, y, x > self.width - 60.0 * d) {
                        let cur = self.translate_model_query.clone();
                        self.open_inline_search(cur, "Find a model...");
                    }
                }
                Screen::Statistics => {
                    if self.header_box_hit(0, x, y, x > self.classic_zone_left(86.0)) {
                        self.ask_reset_statistics();
                    }
                }
                Screen::GlobalSearch if self.glass_page() => {
                    if self.search_clear_rect().is_some_and(|c| c.contains(x, y)) {
                        // The cross: a new, empty search.
                        self.open_inline_search(String::new(), "Global search...");
                    } else if self.search_field_rect().is_some_and(|f| f.contains(x, y)) {
                        let cur = self.global_query.clone();
                        self.open_inline_search(cur, "Global search...");
                    }
                }
                Screen::GlobalSearch => {
                    if self.header_box_hit(1, x, y, x > self.width - 60.0 * d) {
                        let cur = self.global_query.clone();
                        self.open_inline_search(cur, "Global search...");
                    } else if self.header_box_hit(0, x, y, x > self.width - LANG_CHIP_RIGHT * d - self.lang_chip_dp(LANG_CHIP_EM) * d) {
                        self.open_language_picker();
                    }
                }
                Screen::MigrateSearch => {
                    if self.header_box_hit(1, x, y, x > self.width - 60.0 * d) {
                        let cur = self.migrate_query.clone();
                        self.open_inline_search(cur, self.tr("Search migration target..."));
                    } else if self.header_box_hit(0, x, y, x > self.width - LANG_CHIP_RIGHT * d - self.lang_chip_dp(LANG_CHIP_EM) * d) {
                        self.open_language_picker();
                    }
                }
                Screen::MangaDetail if self.desk_title() => {
                    if self.header_box_hit(0, x, y, false) {
                        self.refresh_detail_manga();
                    } else if self.header_box_hit(1, x, y, false) {
                        self.open_more_menu(db);
                    }
                }
                Screen::MangaDetail if self.title_flow_on() => {
                    if self.header_box_hit(0, x, y, false) {
                        self.open_more_menu(db);
                    }
                }
                Screen::MangaDetail => {
                    if self.header_box_hit(0, x, y, x > self.width - 60.0 * d) {
                        self.refresh_detail_manga();
                    }
                }
                Screen::Extensions => {
                    if self.header_box_hit(0, x, y, x > self.width - 78.0 * d) {
                        self.cmds.push(AppCmd::ShowTextPrompt {
                            kind: PROMPT_ADD_REPO,
                            title: self.tr("Add Extension Repo").into(),
                            hint: "https://.../index.pb or index.min.json".into(),
                            initial: String::new(),
                        });
                    }
                }
                Screen::TrackingLinkLibrary => {
                    if self.header_box_hit(0, x, y, x > self.width - 100.0 * d) {
                        self.tracking_header_tap(db);
                    }
                }
                Screen::MigrateList | Screen::MigrateSource => {
                    if self.header_box_hit(0, x, y, x > self.width - 96.0 * d) {
                        self.open_migrate_targets(MigrateTargetsNext::Configure);
                    }
                }
                Screen::Categories => {
                    if self.header_box_hit(0, x, y, x > self.width - 80.0 * d) {
                        self.cmds.push(AppCmd::ShowTextPrompt {
                            kind: PROMPT_ADD_CATEGORY,
                            title: self.tr("Add category").into(),
                            hint: self.tr("Category name (e.g. Reading)...").into(),
                            initial: String::new(),
                        });
                    }
                }
                _ => {}
            }
            return;
        }

        // The Manga | Anime control is pinned: it is tapped where it is now.
        if self.top_scrolls() && !self.library_flow() && self.media_switch_tappable() && self.media_switch_rect().contains(x, y) {
            let p = self.media_switch_rect();
            let kind = if x < p.x + p.w * 0.5 { MediaKind::Manga } else { MediaKind::Anime };
            if kind != self.media_kind() {
                self.set_media_kind(kind, db);
            }
            return;
        }
        // What has gone up under the pinned block takes no taps.
        if self.top_pinned() && !self.library_flow() && y < self.pinned_bottom() {
            return;
        }

        // Body tap dispatch per screen
        match self.screen.clone() {
            Screen::Main(MainTab::Library) if self.library_flow() => self.library_flow_tap(x, y, db),
            Screen::Main(MainTab::Library) => {
                let mut content_top = hb;
                // Category tabs strip if categories exist
                if self.library_strip() {
                    let cat_h = self.cat_strip_h();
                    if y < content_top + cat_h {
                        if self.continue_card().is_some_and(|r| self.modern() && r.contains(x, y)) {
                            self.open_continue(db);
                            return;
                        }
                        if !self.has_category_tabs() {
                            return;
                        }
                        let strip = self.category_strip();
                        let drawn = !self.cat_tab_hits.is_empty();
                        let arrows = if drawn { self.cat_strip_overflow } else { strip.arrows };
                        let arrow_w = 36.0 * d;
                        if arrows && x < self.content_left() + arrow_w {
                            self.cat_first = if drawn { self.cat_first.saturating_sub(1) } else { strip.first.saturating_sub(1) };
                            return;
                        }
                        if arrows && x >= strip.right - arrow_w {
                            if drawn {
                                // Step one tab at a time, until the last one is fully shown.
                                if self.cat_tab_hits.last().is_some_and(|r| r.w <= 0.0) {
                                    self.cat_first += 1;
                                }
                            } else {
                                self.cat_first = strip.first + 1;
                            }
                            return;
                        }
                        let idx = if self.cat_tab_hits.is_empty() {
                            let idx = strip.first + ((x - strip.left).max(0.0) / strip.tab_w).floor() as usize;
                            if idx >= strip.first + strip.shown {
                                return;
                            }
                            idx
                        } else {
                            match self.chip_at(x, y) {
                                Some(i) => i,
                                None => return,
                            }
                        };
                        self.choose_chip(idx);
                        return;
                    }
                    content_top += cat_h;
                }

                if self.has_library_banner() && !self.lib_titles().is_empty() {
                    let bh = 32.0 * d;
                    if y < content_top + bh {
                        self.clear_library_filters(db);
                        self.toast(self.tr("Filters cleared"));
                        return;
                    }
                }
                if self.continue_row_tap(x, y, db) {
                    return;
                }
                content_top = self.library_grid_top();

                let visible = self.visible_library_shared();
                if visible.is_empty() && self.lib_titles().is_empty() {
                    if let Some(layout) = self.empty_library_layout() {
                        self.empty_library_tap(layout, x, y, db);
                    }
                    return;
                }
                if visible.is_empty() {
                    let view_h = (self.bottom_bar_top() - content_top).max(1.0);
                    let btn_y = content_top + view_h * 0.42 + 44.0 * d;
                    if y >= btn_y && y <= btn_y + 42.0 * d {
                        self.library_query.clear();
                        self.close_inline_search();
                        self.clear_library_filters(db);
                        self.toast(self.tr("Showing all library manga"));
                    }
                    return;
                }

                if self.settings.library_display == LibraryDisplay::List {
                    let row_h = 68.0 * d;
                    let rel_y = y - content_top + self.scroll_y;
                    if rel_y >= 0.0 {
                        let idx = (rel_y / row_h) as usize;
                        if let Some(m) = visible.get(idx).cloned() {
                            self.open_manga_detail(m, db);
                        }
                    }
                } else {
                    let comfortable = self.library_comfortable();
                    if let Some(idx) = self.hit_manga_grid(x, y, content_top, visible.len(), comfortable) {
                        let m = visible[idx].clone();
                        self.open_manga_detail(m, db);
                    }
                }
            }
            Screen::PrivateLibrary => {
                if self.private_vault_exists && !self.private_unlocked {
                    self.lock_private_library(db);
                    return;
                }
                if let Some(i) = self.private_row_at(y) {
                    self.private_row_tap(i, db);
                }
            }
            Screen::Main(MainTab::Updates) => {
                if self.shows_update_errors_strip() && y < self.page_top() + self.updates_banner_h() {
                    if self.update_errors_has_reasons() {
                        self.push_screen(Screen::UpdateErrors);
                    }
                    return;
                }
                self.updates_tap(x, y, db);
            }
            Screen::Main(MainTab::History) => self.history_tap(x, y, db),
            Screen::Main(MainTab::Browse) => {
                // Sources only: the Extensions page is reached from the header.
                let sub_h = 0.0;
                let content_top = self.page_top() + sub_h;
                match self.browse_subtab {
                    BrowseSubTab::Sources => {
                        let rel_y = y - content_top + self.scroll_y;
                        if !self.source_query.trim().is_empty() {
                            let g_h = 48.0 * d;
                            if rel_y >= 0.0 && rel_y < g_h {
                                let q = self.source_query.trim().to_string();
                                self.start_global_search(q);
                                return;
                            }
                        }
                        let visible_sources = self.filtered_sources();
                        if !visible_sources.is_empty() && self.empty_page_tap(x, y, db) {
                            return;
                        }
                        if visible_sources.is_empty() {
                            self.empty_page_tap(x, y, db);
                            return;
                        }
                        self.sources_tap(x, y, db);
                    }
                    BrowseSubTab::Extensions => {
                        if self.extensions_empty_tap(x, y) {
                            return;
                        }
                        self.handle_extensions_tap(x, y, content_top, db);
                    }
                    BrowseSubTab::Migrate => {}
                }
            }
            Screen::MigrateList => self.migrate_list_tap(x, y),
            Screen::Main(MainTab::More) => self.more_tap(x, y, db),
            Screen::Settings if self.settings_wide() => self.settings_wide_tap(x, y, db),
            Screen::Settings => {
                let rel_y = y - hb + self.scroll_y;
                if rel_y >= 0.0 {
                    if let Some(idx) = self.hub_row_at(rel_y) {
                        if let Some(sec) = self.hub_sections().get(idx).copied() {
                            self.push_screen(Screen::SettingsSub(sec));
                        }
                    }
                }
            }
            Screen::SettingsSub(sec) => {
                let modern = self.modern();
                let mut rel_y = y - hb + self.scroll_y;
                if rel_y < 0.0 {
                    return;
                }
                if sec == SettingsSection::Appearance {
                    if self.appearance_head_tap(x, y, db) {
                        return;
                    }
                    if !modern {
                        rel_y -= self.appearance_head_h();
                    }
                }
                let idx = if modern && sec == SettingsSection::Appearance {
                    // The glass page's rows are not all one height: find the one tapped.
                    let g = self.appearance_geom();
                    let Some(i) = g.rows[..g.n_rows].iter().position(|&(top, h)| rel_y >= top && rel_y < top + h) else { return };
                    i
                } else {
                    // Rows are as tall as their notes need: find the one tapped, whichever of
                    // its lines was hit.
                    let r = if modern { rel_y - glass_parts::PAGE_TOP_DP * d } else { rel_y };
                    let Some(i) = self.settings_row_at(sec, r) else { return };
                    i
                };
                self.settings_row_tap(sec, idx, db);
            }
            Screen::Categories => {
                let row_h = glass_parts::ROW_MIN_ONE_DP * d;
                let rel_y = y - self.subpage_list_top() + self.scroll_y;
                if rel_y >= 0.0 {
                    let hit = self.deep_hit(x, rel_y, self.categories.len(), row_h);
                    if let Some((idx, cat)) = hit.and_then(|idx| self.categories.get(idx).cloned().map(|c| (idx, c))) {
                        // The three dots are at the end of the row's own column.
                        let (fx, fw, _) = self.deep_cell(idx, row_h);
                        if x > fx + fw - 56.0 * d {
                            let dots = self.category_dots(idx);
                            self.open_category_menu(cat.id, dots);
                        }
                    }
                }
            }
            Screen::MigrateSource => {
                // "Select all" line, then one row per manga: the tick box on the
                // right selects it, the rest migrates just that one. With any
                // ticked, a bar at the bottom starts the bulk migration.
                if !self.migrate_selected.is_empty() && y >= self.bulk_bar_top() {
                    self.prepare_bulk_migrate();
                    return;
                }
                let list = self.migrate_source_mangas();
                let row_h = 68.0 * d;
                let rel_y = y - hb + self.scroll_y;
                let all_h = MIGRATE_ALL_ROW_H * d;
                if rel_y < 0.0 {
                    return;
                }
                if rel_y < all_h {
                    self.select_all_for_migrate();
                    return;
                }
                let idx = ((rel_y - all_h) / row_h) as usize;
                if let Some(m) = list.get(idx).cloned() {
                    if x > self.width - 82.0 * d {
                        self.toggle_migrate_select(m.id);
                    } else if !self.migrate_selected.is_empty() {
                        self.toggle_migrate_select(m.id);
                    } else {
                        self.start_migrate_for_manga(m);
                    }
                }
            }
            Screen::MigrateSearch => self.search_page_tap(x, y, true, db),
            Screen::GlobalSearch => self.search_page_tap(x, y, false, db),
            Screen::SourceBrowse => {
                if self.local_empty_tap(x, y) {
                    return;
                }
                let bar_h = self.browse_bar_h();
                // The bar is sticky below the header: taps in its band belong to the bar, and
                // covers scrolled under it never intercept them.
                let bar_bottom = hb + bar_h;
                if y < bar_bottom {
                    let (popular, latest, filter) = self.browse_bar_parts();
                    if popular.contains(x, y) {
                        self.set_browse_feed(BrowseFeed::Popular, String::new());
                    } else if latest.contains(x, y) {
                        if self.active_source.as_ref().is_some_and(|s| s.supports_latest) {
                            self.set_browse_feed(BrowseFeed::Latest, String::new());
                        }
                    } else if filter.contains(x, y) {
                        self.open_source_filters();
                    }
                    return;
                }
                if self.browse_error_tap(x, y) {
                    return;
                }
                if self.source_empty_tap(x, y) {
                    return;
                }
                let grid_top = hb + bar_h;
                if let Some(idx) = self.hit_manga_grid_from(x, y, grid_top, bar_bottom, self.browse_items.len(), self.browse_comfortable()) {
                    let m = self.browse_items[idx].clone();
                    self.open_manga_detail(m, db);
                    return;
                }
                let fy = self.browse_footer_y(grid_top) - self.scroll_y;
                if self.browse_error.is_some() && !self.browse_items.is_empty() && y >= fy && y <= fy + 56.0 * d {
                    self.retry_browse();
                }
            }
            Screen::MangaDetail if self.title_flow_on() => self.title_flow_tap(x, y, now_ms, db),
            Screen::MangaDetail => {
                if self.title_body() == TitleBody::Failed && self.title_error_tap(x, y) {
                    return;
                }
                if self.detail_fab_rect().is_some_and(|f| f.contains(x, y)) {
                    if let (Some(m), Some((chs, target))) = (self.detail_manga.clone(), self.detail_fab_target()) {
                        self.open_reader(m, chs, target);
                    }
                    return;
                }

                let two_pane = self.detail_is_two_pane();
                let left_w = if two_pane { self.detail_left_pane_w() } else { self.width };
                let in_info_pane = !two_pane || x < left_w;

                if in_info_pane {
                    let info_y = if two_pane { y - hb } else { y - hb + self.scroll_y };

                    // An author's name opens the search list.
                    if let Some((rect, name)) = self.detail_author_names.iter().find(|(r, _)| r.contains(x, y)).cloned() {
                        self.open_title_search(name, true, rect);
                        return;
                    }

                    // Copyable Title & Author right of cover (x >= 124dp)
                    if info_y >= 10.0 * d && info_y < 166.0 * d && x >= 124.0 * d {
                        if let Some(m) = self.detail_manga.clone() {
                            if info_y < 86.0 * d {
                                self.copy_text("title", &m.title);
                            } else if info_y < 120.0 * d && !shown_author(&m.author).is_empty() {
                                self.copy_text("author", &shown_author(&m.author).to_string());
                            } else {
                                self.copy_text("title", &m.title);
                            }
                        }
                        return;
                    }

                    // In library | Download | More
                    if let Some(b) = self.title_action_buttons().into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, b)| b) {
                        self.press_title_button(b, db);
                        return;
                    }

                    // A tag opens the search list; "+N" opens the rest of them.
                    if let Some((rect, tag)) = self.detail_genre_chips.iter().find(|(r, _)| r.contains(x, y)).cloned() {
                        self.open_title_search(tag, false, rect);
                        return;
                    }
                    if self.detail_genre_more.is_some_and(|(r, _)| r.contains(x, y)) {
                        self.detail_desc_expanded = true;
                        return;
                    }
                    if self.detail_genre_less.is_some_and(|r| r.contains(x, y)) {
                        self.detail_desc_expanded = false;
                        return;
                    }

                    // Description / Synopsis (tap pill to select/copy partial text, or tap body to expand/collapse!)
                    let desc_top = 244.0 * d;
                    let desc_bot = self.detail_desc_bottom_y.max(desc_top + 48.0 * d);
                    if info_y >= desc_top && info_y <= desc_bot {
                        if let Some(m) = self.detail_manga.clone() {
                            if !m.description.trim().is_empty() {
                                if two_pane || x > left_w - 130.0 * d {
                                    self.open_detail_select_text();
                                } else {
                                    self.detail_desc_expanded = !self.detail_desc_expanded;
                                }
                            }
                        }
                        return;
                    }
                    if two_pane {
                        return;
                    }
                }

                // Chapters Pane (Right pane on unfolded Fold, or below info on folded phone)
                let (ch_hdr_top, ch_top, ch_rel_y) = if two_pane {
                    (0.0f32, 48.0 * d, y - hb)
                } else {
                    let hdr = self.detail_ch_hdr_y.max(DETAIL_CH_HDR_MIN * d);
                    (hdr, hdr + 48.0 * d, y - hb + self.scroll_y)
                };

                if ch_rel_y >= ch_hdr_top && ch_rel_y < ch_top {
                    if let Some(b) = self.detail_filter_button() {
                        if x >= b.x - 3.0 * d {
                            self.open_title_menu(TitleMenu::Filter);
                        }
                        return;
                    }
                    let hit = |i: usize| {
                        let (cx, cw) = self.detail_chip(i);
                        x >= cx - 3.0 * d && x < cx + cw + 3.0 * d
                    };
                    if hit(2) {
                        self.detail_chapters_asc = !self.detail_chapters_asc;
                    } else if hit(1) {
                        self.detail_unread_only = !self.detail_unread_only;
                        self.scroll_y = 0.0;
                    } else if hit(0) {
                        self.toggle_detail_dedup(db);
                    }
                    return;
                }

                let list_y = if two_pane {
                    (y - (hb + ch_top)) + self.scroll_y
                } else {
                    ch_rel_y - ch_top
                };
                let ch_h = 60.0 * d;
                if list_y >= 0.0 {
                    let line = (list_y / ch_h) as usize;
                    // Columns (a computer's right pane): which one the tap is in, none in a gap.
                    let (cols, col_w) = if two_pane { self.title_cols() } else { (1, self.width) };
                    let (mut col, mut right) = (0usize, self.width);
                    if cols > 1 {
                        let gap = ui_flow::GAP_DP * d;
                        let rel = x - (left_w + d);
                        col = if rel < 0.0 { cols } else { (rel / (col_w + gap)) as usize };
                        if col >= cols || rel - col as f32 * (col_w + gap) >= col_w {
                            return;
                        }
                        right = left_w + d + col as f32 * (col_w + gap) + col_w;
                    }
                    let row = line * cols + col;
                    let visible = self.visible_detail_chapters();
                    if let Some(target_ch) = visible.get(row).cloned() {
                        if x > right - 58.0 * d {
                            self.on_download_button(&target_ch, db, now_ms);
                        } else if self.shows_translate_circle() && x > right - 106.0 * d {
                            self.on_translate_button(&target_ch, db, now_ms);
                        } else {
                            let reader_chs = self.deduped_detail_chapters();
                            if let Some(actual_idx) = reader_chs.iter().position(|c| c.id == target_ch.id && c.url == target_ch.url) {
                                if let Some(m) = self.detail_manga.clone() {
                                    self.open_reader(m, reader_chs, actual_idx);
                                }
                            }
                        }
                    }
                }
            }
            Screen::Extensions => {
                self.handle_repos_tap(x, y, db);
            }
            Screen::UpdateErrors => self.handle_update_errors_tap(x, y, db),
            Screen::SourceFilters => self.handle_filters_tap(x, y),
            Screen::Languages => self.handle_languages_tap(x, y, db),
            Screen::BulkMigrate => self.handle_bulk_tap(x, y, db),
            Screen::MigrateTargets => self.handle_migrate_targets_tap(x, y, db),
            Screen::Translations => self.handle_translations_tap(x, y, db),
            Screen::Statistics => self.handle_statistics_tap(x, y, db),
            Screen::StatisticsList(kind) => self.handle_statistics_list_tap(kind, x, y, db),
            Screen::Downloads => self.downloads_tap(x, y, db),
            Screen::Addons => self.addons_tap(x, y, db),
            Screen::TranslationLog => self.handle_translate_log_tap(x, y, db),
            Screen::TrackingLog | Screen::TrackingLinkLibrary => self.handle_tracking_page_tap(x, y, db),
            Screen::TranslateModels => self.handle_model_picker_tap(y, db),
            Screen::TranslateLanguages => self.handle_language_picker_tap(y, db),
            Screen::Setup(_) => {}
            Screen::Reader | Screen::Player => {}
        }
    }

    /// Where the library sheet's tab row ends and its rows start, from the sheet's top:
    /// `(tab zone, first row)`. Drawing and taps both use these (Modern's tab chips need
    /// more room and its rows start lower).
    pub fn lib_sheet_offsets(&self) -> (f32, f32) {
        let d = self.density;
        if self.modern() { (48.0 * d, 56.0 * d) } else { (44.0 * d, 50.0 * d) }
    }

    /// The migrate sheet's layout from the screen: `(title shift, first option row, option
    /// row height, button top, button height)`. Drawing and taps both use these.
    pub fn migrate_confirm_layout(&self) -> (f32, f32, f32, f32, f32) {
        let d = self.density;
        let top = self.migrate_panel().y;
        if self.pop_glass() {
            // The glass sheet: the header's buttons are the "buttons" row, the options follow the
            // line that says where to.
            let bar = glass_parts::sheet_bar(self.migrate_panel(), d);
            return (0.0, top + (glass_parts::SHEET_BAR_DP + ui_pop::MIGRATE_SUB_DP) * d, self.migrate_row_dp() * d, bar.close.y, glass_parts::CONTROL_DP * d);
        }
        let shift = if self.modern() { 12.0 * d } else { 0.0 };
        let body = top + 64.0 * d + shift;
        let row = 46.0 * d;
        (shift, body, row, body + row * 3.0 + 16.0 * d, if self.modern() { 44.0 * d } else { 48.0 * d })
    }

    /// The Migrate question's two buttons, Cancel then Migrate, where they are drawn.
    pub fn migrate_confirm_buttons(&self) -> (Rect, Rect) {
        let d = self.density;
        let panel = self.migrate_panel();
        if self.pop_glass() {
            // Cancel is the header's round X; Migrate is the action capsule at its right.
            let bar = glass_parts::sheet_bar(panel, d);
            let w = 112.0 * d;
            return (bar.close, Rect::new(panel.x + panel.w - 16.0 * d - w, bar.close.y + (bar.close.h - glass_parts::BTN_ROW_DP * d) * 0.5, w, glass_parts::BTN_ROW_DP * d));
        }
        let (_, _, _, top, h) = self.migrate_confirm_layout();
        let bw = (panel.w - 44.0 * d) * 0.5;
        (Rect::new(panel.x + 16.0 * d, top, bw, h), Rect::new(panel.x + 28.0 * d + bw, top, bw, h))
    }

    fn handle_lib_sheet_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        // Modern's sheet has the same places with Frosted glass on or off.
        if self.modern() {
            self.lib_panel_tap(x, y, db);
            return;
        }
        let d = self.density;
        let sheet_h = 372.0 * d + self.bot_ins;
        let sheet_top = self.height - sheet_h;
        if y < sheet_top {
            self.lib_sheet_open = false;
            return;
        }
        // Top 3 tabs: FILTER | SORT | DISPLAY
        let (tab_h, body_off) = self.lib_sheet_offsets();
        if y < sheet_top + tab_h {
            let third = self.width / 3.0;
            let idx = ((x / third).floor() as usize).min(2);
            self.lib_sheet_tab = LibSheetTab::ALL[idx];
            return;
        }
        let body_y = y - (sheet_top + body_off);
        if body_y < 0.0 {
            return;
        }
        let row_h = 48.0 * d;
        let idx = (body_y / row_h) as usize;
        let third = self.width / 3.0;
        self.lib_sheet_row(idx, ((x / third).floor() as usize).min(2), db);
    }

    /// One line of the Library sheet was tapped: line `idx` of the tab that shows. On Display's
    /// first line `mode` is the one of the three display modes that was tapped.
    pub(crate) fn lib_sheet_row(&mut self, idx: usize, mode: usize, db: &MangaDb) {
        match self.lib_sheet_tab {
            LibSheetTab::Filter => match idx {
                0 => self.library_filter.unread_only = !self.library_filter.unread_only,
                1 => self.library_filter.started_only = !self.library_filter.started_only,
                2 => self.library_filter.completed_only = !self.library_filter.completed_only,
                3 => self.library_filter = LibraryFilter::default(),
                _ => {}
            },
            LibSheetTab::Sort => {
                if let Some(&sort) = LibrarySort::ALL.get(idx) {
                    if self.settings.library_sort == sort {
                        self.settings.library_sort_asc = !self.settings.library_sort_asc;
                    } else {
                        self.settings.library_sort = sort;
                        self.settings.library_sort_asc = sort == LibrarySort::Alphabetical;
                    }
                    let _ = db.save_settings(&self.settings);
                }
            }
            LibSheetTab::Display => match idx {
                0 => {
                    // Display mode 3 chips
                    self.settings.library_display = LibraryDisplay::ALL[mode.min(2)];
                    let _ = db.save_settings(&self.settings);
                }
                1 => {
                    self.settings.library_columns = match self.settings.library_columns {
                        2 => 3,
                        3 => 4,
                        _ => 2,
                    };
                    let _ = db.save_settings(&self.settings);
                }
                2 => {
                    self.settings.show_unread_badges = !self.settings.show_unread_badges;
                    let _ = db.save_settings(&self.settings);
                }
                3 => {
                    self.settings.show_category_tabs = !self.settings.show_category_tabs;
                    let _ = db.save_settings(&self.settings);
                }
                _ => {}
            },
        }
        self.scroll_y = 0.0;
    }

    fn handle_migrate_confirm_tap(&mut self, x: f32, y: f32, now_ms: i64, db: &MangaDb) {
        let panel = self.migrate_panel();
        if y < panel.y || (self.pop_glass() && !panel.contains(x, y)) {
            self.migrate_confirm = None;
            return;
        }
        let (_, body_top, row_h, btn_top, btn_h) = self.migrate_confirm_layout();
        if y >= body_top && y < body_top + row_h * 3.0 {
            let idx = ((y - body_top) / row_h) as usize;
            if let Some(mc) = self.migrate_confirm.as_mut() {
                match idx {
                    0 => mc.migrate_chapters = !mc.migrate_chapters,
                    1 => mc.migrate_categories = !mc.migrate_categories,
                    2 => mc.delete_old = !mc.delete_old,
                    _ => {}
                }
            }
            return;
        }
        let _ = (btn_top, btn_h);
        {
            // Each button answers on its own face; the gap between them does nothing.
            let (cancel, go) = self.migrate_confirm_buttons();
            let on = |b: Rect| b.contains(x, y);
            if on(cancel) {
                self.migrate_confirm = None;
            } else if on(go) && self.migrate_confirm.as_ref().is_some_and(|mc| mc.preview.is_some()) {
                let mc = self.migrate_confirm.take().unwrap();
                let chapters = mc.preview.unwrap().chapters;
                match db.migrate_manga(
                    mc.old_manga.id,
                    &mc.new_manga,
                    &chapters,
                    mc.migrate_chapters,
                    mc.migrate_categories,
                    mc.delete_old,
                    now_ms,
                ) {
                    Ok(migrated) => {
                        self.tracking_after_migration(migrated.id, db);
                        self.reload_library(db);
                        self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
                        self.updates_generation += 1;
                        if self.private_unlocked {
                            self.reload_private_library(db);
                        }
                        self.private_count = db.count_private_library(self.kind());
                        self.toast(crate::i18n::interpolate(self.tr("Migrated \"{title}\" ({n} chapters)"), &[("title", &migrated.title), ("n", &chapters.len().to_string())]));
                        self.handle_back(db);
                        // The page behind the search was the old title's: it shows the one that is there now.
                        if self.screen == Screen::MangaDetail && self.detail_manga.as_ref().is_some_and(|d| d.id == mc.old_manga.id) {
                            self.detail_chapters = db.list_chapters(migrated.id).unwrap_or_default();
                            self.detail_manga = Some(migrated.clone());
                            self.chapter_selection = None;
                        }
                    }
                    Err(e) => self.toast(crate::i18n::interpolate(self.tr("Migration error: {error}"), &[("error", &e.to_string())])),
                }
            }
        }
    }

    fn handle_extensions_tap(&mut self, x: f32, y: f32, top: f32, db: &MangaDb) {
        let d = self.density;
        let rel_y = y - top + self.scroll_y;
        for (ry, rh, row) in self.ext_top_rows() {
            if rel_y < ry || rel_y > ry + rh {
                continue;
            }
            match row {
                ExtRow::KindTabs => {
                    let (cx, cw) = (self.content_left() + 16.0 * d, self.content_width() - 32.0 * d);
                    let kind = if x < cx + cw * 0.5 { MediaKind::Manga } else { MediaKind::Anime };
                    if kind != self.media_kind() {
                        self.set_media_kind(kind, db);
                    }
                }
                ExtRow::RepoCard => self.cmds.push(AppCmd::ShowTextPrompt {
                    kind: PROMPT_ADD_REPO,
                    title: self.tr("Add Extension Repo").into(),
                    hint: "https://.../index.pb or index.min.json".into(),
                    initial: String::new(),
                }),
                ExtRow::Chips => {
                    let cx = self.content_left();
                    let chip_w = (self.content_width() - 32.0 * d) / EXT_CHIPS.len() as f32;
                    let cidx = ((((x - cx) - 16.0 * d) / chip_w).floor().max(0.0) as usize).min(EXT_CHIPS.len() - 1);
                    self.ext_lang_filter = EXT_CHIPS[cidx].to_string();
                    self.scroll_y = 0.0;
                }
                ExtRow::Updates => {
                    // The row has just come in and pushed the list down under the pointer: this
                    // tap was meant for what was there a moment ago.
                    if self.ext_banner_since.is_some_and(|t| t.elapsed() < EXT_BANNER_SETTLE) {
                        return;
                    }
                    if self.ext_banner_button(ry).contains(x, ry + rh * 0.5) || x > self.width - 134.0 * d {
                        self.update_all_extensions();
                    } else if self.ext_lang_filter == "INST" && !self.missing_extensions().is_empty() {
                        // The one summary row also speaks for the sites the library needs:
                        // a second tap on its words shows those.
                        self.ext_lang_filter = "NEED".into();
                        self.scroll_y = 0.0;
                    } else {
                        // The updates sort to the top of the plain list.
                        self.ext_lang_filter = "INST".into();
                        self.scroll_y = 0.0;
                    }
                }
                ExtRow::Missing => {
                    if !self.missing_extensions().is_empty() {
                        if x > self.width - 134.0 * d {
                            self.install_all_missing_extensions();
                        } else {
                            self.ext_lang_filter = "NEED".into();
                            self.scroll_y = 0.0;
                        }
                    } else {
                        self.open_extension_repos();
                    }
                }
                ExtRow::Summary => {}
                ExtRow::Header => {
                    if !self.ext_query.is_empty() && x > self.width - 90.0 * d {
                        self.ext_query.clear();
                        self.scroll_y = 0.0;
                    }
                }
            }
            return;
        }
        let list_start = self.ext_list_start();
        if rel_y < list_start {
            return;
        }
        let view = self.extensions_view();
        let manage_y = self.ext_manage_row_y(view.len());
        if rel_y >= manage_y {
            let (mx, mw) = self.ext_manage_frame();
            if rel_y <= manage_y + EXT_MANAGE_H * d && x >= mx && x < mx + mw {
                self.open_extension_repos();
            }
            return;
        }
        let counts = if self.glass_page() { Self::ext_group_counts(&view) } else { (0, 0) };
        let Some(idx) = self.ext_item_at_xy(x, rel_y - list_start, view.len(), counts) else { return };
        if let Some((ext, _)) = view.get(idx).cloned() {
            if ext.installed_code > 0 {
                let (fx, fw) = self.ext_item_frame(idx, counts);
                let row_top = list_start + self.ext_item_y(idx, counts);
                let (_, more) = self.ext_row_buttons(fx, fw, row_top, true);
                // A thumb's room round the small button (44 dp at least).
                let hit = more.map(|m| {
                    let (px, py) = (((44.0 * self.density - m.w) * 0.5).max(0.0), ((44.0 * self.density - m.h) * 0.5).max(0.0));
                    Rect::new(m.x - px, m.y - py, m.w + 2.0 * px, m.h + 2.0 * py)
                });
                if let (Some(m), Some(h)) = (more, hit) {
                    if h.contains(x, rel_y) {
                        // The menu hangs from the button in page positions.
                        let from = Rect::new(m.x, m.y + top - self.scroll_y, m.w, m.h);
                        self.open_extension_menu(ext, from);
                        return;
                    }
                }
            }
            // A row with an update pending updates from its button only; the rest of the row
            // does what it does on a current row.
            if ext.has_update() {
                let room = |b: Rect| {
                    let (px, py) = (((44.0 * self.density - b.w) * 0.5).max(0.0), ((44.0 * self.density - b.h) * 0.5).max(0.0));
                    Rect::new(b.x - px, b.y - py, b.w + 2.0 * px, b.h + 2.0 * py)
                };
                let (fx, fw) = self.ext_item_frame(idx, counts);
                let (main, _) = self.ext_row_buttons(fx, fw, list_start + self.ext_item_y(idx, counts), true);
                if !room(main).contains(x, rel_y) {
                    self.open_repo_extension(&ext);
                    return;
                }
            }
            // An available extension is installed only from the visible Install button. The
            // rest of its row is still useful as a detail surface, but must never start a
            // download from an incidental tap.
            if ext.installed_code == 0 {
                let (fx, fw) = self.ext_item_frame(idx, counts);
                let (main, _) = self.ext_row_buttons(fx, fw, list_start + self.ext_item_y(idx, counts), false);
                let (px, py) = (((44.0 * self.density - main.w) * 0.5).max(0.0), ((44.0 * self.density - main.h) * 0.5).max(0.0));
                let hit = Rect::new(main.x - px, main.y - py, main.w + 2.0 * px, main.h + 2.0 * py);
                if hit.contains(x, rel_y) {
                    self.tap_repo_extension(ext);
                } else {
                    self.toast(crate::i18n::interpolate(
                        self.tr("{name} · v{version} · {lang}. Tap Install to add it."),
                        &[("name", &ext.name), ("version", &ext.version), ("lang", &language_name(&ext.lang))],
                    ));
                }
                return;
            }
            self.tap_repo_extension(ext);
        }
    }

    /// A tap on row `idx` of settings page `sec`: opens its list, flips it, or does what it says.
    /// A section's own page and the wide Settings page both come here.
    pub(crate) fn settings_row_tap(&mut self, sec: SettingsSection, idx: usize, db: &MangaDb) {
    // The rows the platform leaves out shift the rest up: the row tapped is the one that is listed.
    let idx = self.listed_row_to_real(sec, idx);
    if self.settings_row_choice(sec, idx) {
        return;
    }
    match sec {
        // A computer sizes its cards to the window, so the phone's column count isn't offered.
        SettingsSection::Appearance => match self.appearance_rows().get(idx) {
            Some(AppearanceRow::Language) => unreachable!("handled by settings_row_choice"),
            Some(AppearanceRow::Display) => {
                self.settings.library_display = match self.settings.library_display {
                    LibraryDisplay::CompactGrid => LibraryDisplay::ComfortableGrid,
                    LibraryDisplay::ComfortableGrid => LibraryDisplay::List,
                    LibraryDisplay::List => LibraryDisplay::CompactGrid,
                };
                let _ = db.save_settings(&self.settings);
            }
            Some(AppearanceRow::Columns) => {
                self.settings.library_columns = match self.settings.library_columns {
                    2 => 3,
                    3 => 4,
                    _ => 2,
                };
                let _ = db.save_settings(&self.settings);
            }
            Some(AppearanceRow::Badges) => {
                self.settings.show_unread_badges = !self.settings.show_unread_badges;
                let _ = db.save_settings(&self.settings);
            }
            Some(AppearanceRow::Size) => self.cycle_ui_scale(db),
            Some(AppearanceRow::BigScreen) => self.set_big_screen(!self.big.on, true, db),
            None => {}
        },
        SettingsSection::Library => match idx {
            0 => {
                self.categories = db.list_categories().unwrap_or_default();
                self.push_screen(Screen::Categories);
            }
            1 => {
                let cur = LibrarySort::ALL
                    .iter()
                    .position(|&s| s == self.settings.library_sort)
                    .unwrap_or(0);
                self.settings.library_sort = LibrarySort::ALL[(cur + 1) % LibrarySort::ALL.len()];
                let _ = db.save_settings(&self.settings);
            }
            2 => {
                self.settings.library_sort_asc = !self.settings.library_sort_asc;
                let _ = db.save_settings(&self.settings);
            }
            3 => {
                self.settings.show_category_tabs = !self.settings.show_category_tabs;
                let _ = db.save_settings(&self.settings);
            }
            4 => {
                self.settings.update_skip_completed = !self.settings.update_skip_completed;
                let _ = db.save_settings(&self.settings);
            }
            5 => {
                self.settings.update_skip_not_started = !self.settings.update_skip_not_started;
                let _ = db.save_settings(&self.settings);
            }
            6 => {
                self.settings.update_skip_unread = !self.settings.update_skip_unread;
                let _ = db.save_settings(&self.settings);
            }
            7 => self.cycle_auto_update(db),
            8 if !self.desktop => {
                self.settings.auto_update_wifi_only = !self.settings.auto_update_wifi_only;
                let _ = db.save_settings(&self.settings);
                self.announce_auto_update();
            }
            9 if !self.desktop => {
                self.settings.auto_update_charging = !self.settings.auto_update_charging;
                let _ = db.save_settings(&self.settings);
                self.announce_auto_update();
            }
            10 if !self.desktop => {
                self.settings.secure_dns_mode = (self.settings.secure_dns_mode + 1) % 3;
                let _ = db.save_settings(&self.settings);
                self.announce_secure_dns();
            }
            11 if !self.desktop => {
                self.settings.secure_dns_provider = (self.settings.secure_dns_provider + 1) % 3;
                let _ = db.save_settings(&self.settings);
                self.announce_secure_dns();
            }
            _ => {}
        },
        SettingsSection::Reader => match idx {
            0 => {
                self.settings.default_reader_mode = self.settings.default_reader_mode.next();
                let _ = db.save_settings(&self.settings);
            }
            1 => {
                self.settings.auto_dual_page = !self.settings.auto_dual_page;
                let _ = db.save_settings(&self.settings);
                self.toast(if self.settings.auto_dual_page {
                    self.tr("Two pages side by side on a wide screen")
                } else {
                    self.tr("One page at a time")
                });
            }
            2 => {
                self.settings.keep_screen_on = !self.settings.keep_screen_on;
                let _ = db.save_settings(&self.settings);
            }
            3 => {
                self.toggle_npu_upscale(db);
            }
            4 => self.cycle_page_upscaler(db),
            5 if self.desktop => {
                let t = self.sharpen_where().1;
                self.toast(if t.is_empty() { self.tr("Not checked yet").to_string() } else { t })
            }
            5 => {
                // The files are managed on the Add-ons page: downloading, cancelling, deleting.
                if self.npu_ready {
                    self.toast(self.tr("AI chip ready: {status}").replace("{status}", &self.npu_status_text));
                } else if self.addon_usable(Addon::QualcommAi) {
                    self.open_addons();
                } else {
                    self.toast(self.npu_status_text.clone());
                }
            }
            7 => {
                self.settings.download_sharpen = !self.settings.download_sharpen;
                let _ = db.save_settings(&self.settings);
                self.toast(if self.settings.download_sharpen {
                    "New downloads will be sharpened and saved at 2x"
                } else {
                    "Downloads are saved as they are"
                });
            }
            6 => {
                self.settings.auto_webtoon = !self.settings.auto_webtoon;
                let _ = db.save_settings(&self.settings);
                self.toast(if self.settings.auto_webtoon {
                    "Webtoons open in webtoon mode"
                } else {
                    "Webtoon detection off"
                });
            }
            _ => {}
        },
        SettingsSection::Browse => match idx {
            0 => self.open_extension_repos(),
            1 => {
                self.settings.show_nsfw_sources = !self.settings.show_nsfw_sources;
                let _ = db.save_settings(&self.settings);
            }
            2 => {
                self.open_language_picker();
            }
            3 => {
                self.cmds.push(AppCmd::ReloadExtensions);
                self.toast(self.tr("Reloading Mihon extensions..."));
            }
            _ => {}
        },
        SettingsSection::Translation => self.on_translation_row(idx, db),
        SettingsSection::Tracking => self.on_tracking_row(idx, db),
        SettingsSection::AiService => self.on_ai_service_row(idx, db),
        SettingsSection::Torrentio => self.on_torrentio_row(idx, db),
        SettingsSection::Extension => self.on_ext_setting_row(idx),
        SettingsSection::DiySync => self.on_sync_row(idx, db),
        SettingsSection::LanTransfer => self.on_lan_transfer_row(idx, db),
        SettingsSection::DataStorage => match DataRow::from_index(idx) {
            Some(DataRow::CreateBackup) => self.cmds.push(AppCmd::PickBackupToCreate { is_private: false }),
            Some(DataRow::PrivateBackup) => self.ask_to_create_private_backup(db),
            Some(DataRow::RestoreBackup) => self.cmds.push(AppCmd::PickBackupToRestore { preset_private: false }),
            Some(DataRow::AutoBackup) => self.cycle_auto_backup(db),
            Some(DataRow::BackupFolder) => self.cmds.push(AppCmd::PickAutoBackupFolder),
            Some(DataRow::BackupKeep) => self.cycle_auto_backup_keep(db),
            Some(DataRow::LocalFolder) => self.cmds.push(AppCmd::PickLocalFolder),
            Some(DataRow::ClearCovers) => {
                self.requested_covers.clear();
                self.cmds.push(AppCmd::ClearCoverCache);
                self.toast(self.tr("Cover cache cleared"));
            }
            Some(DataRow::ClearHistory) => self.clear_history_asked(db, true),
            Some(DataRow::ClearDownloads) => self.clear_downloads_asked(db),
            Some(DataRow::DiySync) => self.push_screen(Screen::SettingsSub(SettingsSection::DiySync)),
            Some(DataRow::LanTransfer) => self.push_screen(Screen::SettingsSub(SettingsSection::LanTransfer)),
            Some(DataRow::ClearPrivate) => {
                if self.private_count == 0 {
                    self.clear_private_armed = false;
                    self.toast(self.tr("Private Library is already empty"));
                } else if !self.clear_private_armed {
                    self.clear_private_armed = true;
                    self.toast(format!(
                        "{} Clear private library again to remove {} private manga",
                        self.click_word(),
                        self.private_count
                    ));
                } else {
                    self.clear_private_armed = false;
                    if self.private_unlocked {
                        self.apply_clear_private_library(db);
                    } else {
                        self.request_private_unlock(PendingPrivateAction::ClearPrivateLibrary);
                    }
                }
            }
            _ => {}
        },
        SettingsSection::Player => self.player_settings_tap(idx, db),
        SettingsSection::About => match idx {
            3 => {
                self.cmds.push(AppCmd::OpenWebView {
                    url: "file:///android_asset/licenses.html".into(),
                    title: self.tr("Open-source licenses").into(),
                });
            }
            4 => self.rerun_setup(db),
            5 => self.tap_app_update_row(),
            6 => {
                self.settings.app_update_prerelease = !self.settings.app_update_prerelease;
                if matches!(self.app_update, crate::app_update::AppUpdateState::UpToDate | crate::app_update::AppUpdateState::Failed(_)) {
                    self.app_update = crate::app_update::AppUpdateState::Idle;
                }
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            _ => {}
        },
    }
    }

    pub(crate) fn app_update_about_row(&self) -> (&'static str, String, SetRowKind) {
        use crate::app_update::{AppUpdateState, progress_words};
        let install_btn = if self.platform_lacks.contains(&Lacks::AppSelfInstall) { self.tr("View") } else { self.tr("Update") };
        match &self.app_update {
            AppUpdateState::Idle => (self.tr("Check for updates"), String::new(), SetRowKind::Action(self.tr("Check"))),
            AppUpdateState::Checking { .. } => (self.tr("Check for updates"), self.tr("Checking...").into(), SetRowKind::Info),
            AppUpdateState::UpToDate => (self.tr("Check for updates"), self.tr("You're up to date").into(), SetRowKind::Action(self.tr("Check"))),
            AppUpdateState::Available(info) => (self.tr("Check for updates"), self.tr("Version {version} available").replace("{version}", &info.version), SetRowKind::Action(install_btn)),
            AppUpdateState::Downloading { done, total, .. } => (self.tr("Check for updates"), progress_words(*done, *total), SetRowKind::Action(self.tr("Cancel"))),
            AppUpdateState::Installing(_) => (self.tr("Check for updates"), self.tr("Installing update...").into(), SetRowKind::Info),
            AppUpdateState::ReadyToRestart(info) => (self.tr("Check for updates"), self.tr("Version {version} ready").replace("{version}", &info.version), SetRowKind::Action(self.tr("Restart"))),
            AppUpdateState::Failed(err) => (self.tr("Check for updates"), err.clone(), SetRowKind::Action(self.tr("Retry"))),
        }
    }

    /// Quietly checks once per day on startup when setup has finished and incognito is off.
    pub fn maybe_auto_check_app_update(&mut self, now_s: i64) {
        if !self.settings.setup_done || self.settings.incognito_mode {
            return;
        }
        if !matches!(self.app_update, crate::app_update::AppUpdateState::Idle) {
            return;
        }
        if now_s.saturating_sub(self.settings.app_update_last_check) < crate::app_update::AUTO_CHECK_INTERVAL_S {
            return;
        }
        self.request_app_update_check(true);
    }

    pub fn request_app_update_check(&mut self, quiet: bool) {
        if matches!(
            self.app_update,
            crate::app_update::AppUpdateState::Checking { .. }
                | crate::app_update::AppUpdateState::Downloading { .. }
                | crate::app_update::AppUpdateState::Installing(_)
        ) {
            return;
        }
        self.app_update = crate::app_update::AppUpdateState::Checking { quiet };
        self.cmds.push(AppCmd::CheckAppUpdate {
            include_prerelease: self.settings.app_update_prerelease,
            quiet,
        });
        self.needs_redraw = true;
    }

    fn tap_app_update_row(&mut self) {
        use crate::app_update::AppUpdateState;
        match &self.app_update {
            AppUpdateState::Idle | AppUpdateState::UpToDate | AppUpdateState::Failed(_) => self.request_app_update_check(false),
            AppUpdateState::Available(_) | AppUpdateState::ReadyToRestart(_) => self.open_app_update_dialog(),
            AppUpdateState::Downloading { .. } => {
                self.app_update = AppUpdateState::Idle;
                self.cmds.push(AppCmd::CancelAppUpdate);
                self.toast(self.tr("Update cancelled"));
                self.needs_redraw = true;
            }
            AppUpdateState::Checking { .. } | AppUpdateState::Installing(_) => {}
        }
    }

    pub fn open_app_update_dialog(&mut self) {
        use crate::app_update::{AppUpdateState, short_notes};
        match &self.app_update {
            AppUpdateState::Available(info) => {
                let text = if info.notes.is_empty() {
                    format!("Holo Manga {} is ready.", info.version)
                } else {
                    short_notes(&info.notes)
                };
                let direct = !self.platform_lacks.contains(&Lacks::AppSelfInstall) && info.asset.is_some();
                let (title, go, confirm) = if direct {
                    (format!("Update to {}?", info.version), "Update", ui_history::Confirm::InstallAppUpdate)
                } else {
                    (self.tr("Version {version} available").replace("{version}", &info.version), "Open", ui_history::Confirm::OpenAppRelease)
                };
                self.history_dialog = Some(ui_history::HistoryDialog {
                    count: 0,
                    title,
                    text,
                    go: go.into(),
                    ext_pkg: None,
                    library_id: None,
                    category_id: None,
                    confirm: Some(confirm),
                });
                self.needs_redraw = true;
            }
            AppUpdateState::ReadyToRestart(info) => {
                self.history_dialog = Some(ui_history::HistoryDialog {
                    count: 0,
                    title: format!("Restart for {}?", info.version),
                    text: "The update is ready. Restart Holo Manga to finish.".into(),
                    go: "Restart".into(),
                    ext_pkg: None,
                    library_id: None,
                    category_id: None,
                    confirm: Some(ui_history::Confirm::RestartApp),
                });
                self.needs_redraw = true;
            }
            _ => {}
        }
    }

    fn start_app_update_download(&mut self) {
        use crate::app_update::AppUpdateState;
        let info = match &self.app_update {
            AppUpdateState::Available(info) => info.clone(),
            _ => return,
        };
        let Some(asset) = info.asset.clone() else {
            if !info.html_url.is_empty() {
                self.cmds.push(AppCmd::OpenInBrowser { url: Secret(info.html_url.clone()) });
            }
            return;
        };
        self.app_update = AppUpdateState::Downloading { info: info.clone(), done: 0, total: asset.size };
        self.cmds.push(AppCmd::DownloadAppUpdate {
            version: info.version,
            url: asset.url,
            asset_name: asset.name,
            size: asset.size,
            sha256: asset.sha256,
            checksums_url: info.checksums_url,
        });
        self.toast(self.tr("Downloading update..."));
        self.needs_redraw = true;
    }

    pub fn on_app_update_checked(
        &mut self,
        quiet: bool,
        now_s: i64,
        res: Result<Option<crate::app_update::ReleaseInfo>, String>,
        db: &MangaDb,
    ) {
        use crate::app_update::AppUpdateState;
        match res {
            Ok(Some(info)) => {
                self.settings.app_update_last_check = now_s;
                let _ = db.save_settings(&self.settings);
                let msg = format!("Holo Manga {} is available", info.version);
                self.app_update = AppUpdateState::Available(info);
                self.toast_with(msg, ToastAction::AppUpdate);
            }
            Ok(None) => {
                self.settings.app_update_last_check = now_s;
                let _ = db.save_settings(&self.settings);
                self.app_update = AppUpdateState::UpToDate;
                if !quiet {
                    self.toast(self.tr("Holo Manga is up to date"));
                }
            }
            Err(err) => {
                if quiet {
                    self.app_update = AppUpdateState::Idle;
                } else {
                    self.app_update = AppUpdateState::Failed(err.clone());
                    self.toast(err);
                }
            }
        }
        self.needs_redraw = true;
    }

    pub fn on_app_update_progress(&mut self, done: u64, total: u64) {
        if let crate::app_update::AppUpdateState::Downloading { info, .. } = &self.app_update {
            let info = info.clone();
            self.app_update = crate::app_update::AppUpdateState::Downloading { info, done, total };
            self.needs_redraw = true;
        }
    }

    pub fn on_app_update_installing(&mut self) {
        if let crate::app_update::AppUpdateState::Downloading { info, .. } = &self.app_update {
            self.app_update = crate::app_update::AppUpdateState::Installing(info.clone());
            self.needs_redraw = true;
        }
    }

    pub fn on_app_update_ready(&mut self, restart_needed: bool, note: String) {
        use crate::app_update::AppUpdateState;
        let info = match &self.app_update {
            AppUpdateState::Downloading { info, .. }
            | AppUpdateState::Installing(info)
            | AppUpdateState::Available(info) => Some(info.clone()),
            _ => None,
        };
        if restart_needed {
            if let Some(info) = info {
                self.app_update = AppUpdateState::ReadyToRestart(info);
                self.toast_with(note, ToastAction::AppUpdate);
                self.needs_redraw = true;
                return;
            }
        }
        self.app_update = AppUpdateState::Idle;
        self.toast(note);
        self.needs_redraw = true;
    }

    pub fn on_app_update_cancelled(&mut self) {
        if matches!(self.app_update, crate::app_update::AppUpdateState::Downloading { .. } | crate::app_update::AppUpdateState::Installing(_)) {
            self.app_update = crate::app_update::AppUpdateState::Idle;
            self.needs_redraw = true;
        }
    }

    pub fn on_app_update_failed(&mut self, err: String) {
        self.app_update = crate::app_update::AppUpdateState::Failed(err.clone());
        self.toast(err);
        self.needs_redraw = true;
    }

    /// Opens an installed extension. One with several languages opens the one the language
    /// setting picks, else the first.
    fn open_repo_extension(&mut self, ext: &RepoExtension) {
        let mine: Vec<SourceInfo> = self.sources.iter().filter(|s| s.pkg_name == ext.pkg).cloned().collect();
        match self.pick_language_source(&mine) {
            Some(src) => self.open_source(src.clone()),
            // Just installed: the list of installed sites comes a moment after the row turns to
            // Open. It opens the site when it arrives.
            None => self.open_when_listed = Some((ext.pkg.clone(), self.screen.clone(), self.clock_ms)),
        }
    }

    /// The button on an extension's row: install or update it, once.
    pub fn tap_repo_extension(&mut self, ext: RepoExtension) {
        if ext.installed_code > 0 && !ext.has_update() {
            self.open_repo_extension(&ext);
            return;
        }
        if !self.begin_install(&ext) {
            self.toast(self.tr("{name} is still installing").replace("{name}", &ext.name));
            return;
        }
        let text = if ext.installed_code > 0 { self.tr("Updating {name}...") } else { self.tr("Installing {name}...") };
        self.toast(text.replace("{name}", &ext.name));
        let apk_url = Self::extension_apk_url(&ext);
        self.cmds.push(AppCmd::InstallExtension { apk_url, pkg_name: ext.pkg });
    }

    /// The phone finished (or gave up on) installing `pkg`. On success `why` may carry the version
    /// code now in use (the phone reads it back from the file it loaded); the row then reads as
    /// installed at that version. A success note only appears when that version is the one asked for.
    /// Marks an install or update as started; false when one is already running for it.
    pub fn begin_install(&mut self, ext: &RepoExtension) -> bool {
        if !self.ext_installing.insert(ext.pkg.clone()) {
            return false;
        }
        if ext.installed_code > 0 {
            self.ext_updating.insert(ext.pkg.clone());
        }
        true
    }

    pub fn on_extension_installed(&mut self, pkg: &str, ok: bool, why: &str) {
        // Judged when it was asked: by now the app may already know the new file is there.
        let asked = self.ext_installing.remove(pkg);
        let kept_mark = self.ext_updating.remove(pkg);
        let was_installed = if asked { kept_mark } else { self.repo_extensions.iter().any(|e| e.pkg == pkg && e.installed_code > 0) };
        let name = self.repo_extensions.iter().find(|e| e.pkg == pkg).map_or_else(|| pkg.rsplit('.').next().unwrap_or(pkg).to_string(), |e| e.name.clone());
        if !ok {
            let verb = if was_installed { "update" } else { "install" };
            // The reason only when it tells a person what to do; never a path or a code.
            self.toast(match Self::ext_short_reason(why) {
                Some(r) => format!("Couldn't {verb} {name}: {r}. Nothing changed."),
                None => format!("Couldn't {verb} {name}. Nothing changed."),
            });
            return;
        }
        let in_use: Option<i64> = why.trim().parse().ok();
        let mut stale = false;
        for e in self.repo_extensions.iter_mut().filter(|e| e.pkg == pkg) {
            let now = in_use.unwrap_or(e.code);
            stale |= now < e.code;
            e.installed_code = now;
        }
        let version = self.repo_extensions.iter().find(|e| e.pkg == pkg).map(|e| e.version.clone()).unwrap_or_default();
        self.toast(match (stale, was_installed) {
            (true, _) => format!("{name} is still the older version. Nothing changed."),
            (false, true) => format!("{name} updated to v{version}"),
            (false, false) => format!("{name} installed"),
        });
    }

    /// The few reasons worth saying: what a person can act on.
    fn ext_short_reason(why: &str) -> Option<&'static str> {
        let w = why.to_ascii_lowercase();
        let has = |ws: &[&str]| ws.iter().any(|x| w.contains(x));
        if has(&["no room", "enospc", "no space"]) {
            Some("no storage space")
        } else if has(&["unable to resolve", "unknownhost", "timeout", "timed out", "failed to connect", "connection", "network", "couldn't download", "broke off"]) {
            Some("no connection")
        } else if has(&["no iphone version"]) {
            Some("no iPhone version")
        } else if has(&["newer version"]) {
            Some("needs a newer app version")
        } else {
            None
        }
    }

    /// The row's more button asks first: "Remove X?" with Cancel and a red Remove. Nothing is
    /// removed by this call.
    /// Where the three dots of category row `i` are, on the page as it is scrolled now.
    pub fn category_dots(&self, i: usize) -> Rect {
        let d = self.density;
        let row_h = glass_parts::ROW_MIN_ONE_DP * d;
        let sh = if self.modern() { ui_parts::OLD_ROW_SHIFT_DP * d } else { 0.0 };
        let (fx, fw, ry) = self.deep_cell(i, row_h);
        let y = self.header_bottom() + ry - self.scroll_y;
        let (cx, cy) = (fx + fw - 28.0 * d - sh, y + row_h * 0.5);
        Rect::new(cx - 11.0 * d, cy - 11.0 * d, 22.0 * d, 22.0 * d)
    }

    /// The three dots of a category row: its menu (Rename, Delete).
    pub fn open_category_menu(&mut self, id: i64, dots: Rect) {
        let mut menu = CoverMenu { target: MenuFor::Category(id), from: dots, categories: false, on_page: true, entries: Vec::new(), layout: CoverMenuLayout::default() };
        self.fill_menu(&mut menu);
        self.cover_menu = Some(menu);
    }

    /// A line of a category's menu was tapped.
    pub(crate) fn category_menu_act(&mut self, id: i64, act: CoverAct) {
        let Some(cat) = self.categories.iter().find(|c| c.id == id).cloned() else { return };
        match act {
            CoverAct::RenameCategory => {
                self.renaming_category = Some(id);
                self.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_RENAME_CATEGORY, title: self.tr("Rename category").into(), hint: self.tr("Category name").into(), initial: cat.name });
            }
            CoverAct::DeleteCategory => {
                self.history_dialog = Some(ui_history::HistoryDialog { count: 0, title: format!("Delete \"{}\"?", cat.name), text: String::new(), go: self.tr("Delete").into(), ext_pkg: None, library_id: None, category_id: Some(id), confirm: None });
            }
            _ => {}
        }
    }

    /// The red Delete of that question: the category goes, its titles stay in the library.
    pub fn delete_category_now(&mut self, id: i64, db: &MangaDb) {
        let name = self.categories.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_default();
        let _ = db.delete_category(id);
        self.categories = db.list_categories().unwrap_or_default();
        if self.active_category == Some(id) {
            self.active_category = None;
        }
        self.toast(self.tr("Deleted category \"{name}\"").replace("{name}", &name));
    }

    pub fn ask_remove_extension(&mut self, ext: &RepoExtension) {
        self.history_dialog = Some(ui_history::HistoryDialog {
            count: 0,
            title: self.tr("Remove {name}?").replace("{name}", &ext.name),
            text: String::new(),
            go: self.tr("Remove").into(),
            ext_pkg: Some(ext.pkg.clone()),
            library_id: None,
            category_id: None,
            confirm: None,
        });
    }

    /// The red Remove of that question: takes the extension off.
    pub fn confirm_remove_extension(&mut self, pkg: &str) {
        let name = self.repo_extensions.iter().find(|e| e.pkg == pkg).map_or_else(|| pkg.rsplit('.').next().unwrap_or(pkg).to_string(), |e| e.name.clone());
        if self.ext_removing.contains(pkg) || self.ext_installing.contains(pkg) {
            self.toast(self.tr("{name} is busy, try again in a moment").replace("{name}", &name));
            return;
        }
        self.ext_removing.insert(pkg.to_string());
        self.toast(self.tr("Removing {name}...").replace("{name}", &name));
        self.cmds.push(AppCmd::RemoveExtension { pkg_name: pkg.to_string() });
    }

    /// The row's more button: opens the menu (Open when an update waits, and Remove) from it.
    pub fn open_extension_menu(&mut self, ext: RepoExtension, from: Rect) {
        let mut menu = CoverMenu { target: MenuFor::Extension(ext), from, categories: false, on_page: true, entries: Vec::new(), layout: CoverMenuLayout::default() };
        self.fill_menu(&mut menu);
        self.cover_menu = Some(menu);
    }

    /// Which of an extension's language sources Open shows. The languages the person chose, in
    /// the order they chose them; with All chosen, the extension's own all-languages list when it
    /// has one, then the device language, then English, then the first. The phone lists sources
    /// sorted by code, so "first" alone used to open Afrikaans, which is often empty.
    fn pick_language_source(&self, mine: &[SourceInfo]) -> Option<SourceInfo> {
        let by = |code: &str| mine.iter().find(|s| s.lang.eq_ignore_ascii_case(code));
        let chosen = &self.settings.source_langs;
        let picked = if chosen.is_empty() {
            by("all").or_else(|| by(&self.system_lang)).or_else(|| by("en"))
        } else {
            chosen.iter().find_map(|l| by(l))
        };
        picked.or_else(|| by("all")).or_else(|| by("en")).or_else(|| mine.first()).cloned()
    }

    /// Opens an installed extension's site (the row's Open).
    pub fn tap_open_extension(&mut self, ext: RepoExtension) {
        let mine: Vec<SourceInfo> = self.sources.iter().filter(|s| s.pkg_name == ext.pkg).cloned().collect();
        match self.pick_language_source(&mine) {
            Some(src) => self.open_source(src.clone()),
            None => self.toast(self.tr("{name} has no site to open").replace("{name}", &ext.name)),
        }
    }

    /// The phone finished (or gave up on) removing `pkg`.
    pub fn on_extension_removed(&mut self, pkg: &str, ok: bool, why: &str) {
        self.ext_removing.remove(pkg);
        let name = self.repo_extensions.iter().find(|e| e.pkg == pkg).map_or_else(|| pkg.rsplit('.').next().unwrap_or(pkg).to_string(), |e| e.name.clone());
        if !ok {
            self.toast(if why.contains("through Android") {
                format!("{name} came from Android. Remove it in Android's app settings.")
            } else {
                format!("Couldn't remove {name}. Nothing changed.")
            });
            return;
        }
        for e in self.repo_extensions.iter_mut().filter(|e| e.pkg == pkg) {
            e.installed_code = 0;
            e.installed_sha256 = None;
        }
        self.installed_checksums.remove(pkg);
        self.sources.retain(|s| s.pkg_name != pkg);
        self.toast(self.tr("{name} removed").replace("{name}", &name));
    }

    /// What the list's card says when its fetch failed and nothing of it is known: the words, else `None`
    /// (still loading, or loaded).
    pub fn repo_load_failure(&self, repo: &ExtensionRepo) -> Option<String> {
        if self.repo_extension_count(repo) > 0 || self.repo_is_incompatible(repo) {
            return None;
        }
        self.repo_failed.get(&ui_setup::norm_repo_url(&repo.url)).map(|why| format!("Couldn't load this list ({why}). Tap Refresh to try again"))
    }

    /// Marks `url` as incompatible on this platform so the Extension repositories page shows it as
    /// disabled/not compatible instead of popping an error toast or spinning forever.
    pub fn on_repo_incompatible(&mut self, url: &str, db: Option<&MangaDb>) {
        let norm = ui_setup::norm_repo_url(url);
        if let Some(d) = db {
            let _ = d.save_repo_list(url, &[], -1);
        }
        self.clear_repo_busy(&norm);
        self.repo_fetched_at.insert(url.to_string(), -1);
        self.repo_failed.remove(&norm);
        self.repo_extensions.retain(|e| !e.belongs_to_repo(url));
        let incompatible_status = ListStatus::Failed(self.tr("Not available on this device").into());
        if let Some(entry) = self.setup_resumed.iter_mut().find(|(u, s)| *s == ListStatus::Loading && ui_setup::norm_repo_url(u) == norm) {
            entry.1 = incompatible_status.clone();
        }
        if let Some(entry) = self.setup_lists.iter_mut().find(|(_, u, s)| *s == ListStatus::Loading && ui_setup::norm_repo_url(u) == norm) {
            entry.2 = incompatible_status;
        }
        self.repo_incompatible.insert(norm);
        self.maybe_report_pending_sources_done();
        self.needs_redraw = true;
    }

    pub fn repo_is_incompatible(&self, repo: &ExtensionRepo) -> bool {
        self.repo_extension_count(repo) == 0
            && self.repo_incompatible.contains(&ui_setup::norm_repo_url(&repo.url))
    }

    pub fn repo_extension_count_for_url(&self, url: &str) -> usize {
        self.repo_extensions.iter().filter(|e| e.belongs_to_repo(url)).count()
    }

    pub fn repo_extension_count(&self, repo: &ExtensionRepo) -> usize {
        self.repo_extension_count_for_url(&repo.url)
    }

    /// Modern's repositories page: the board's rows, sections and grey buttons (Classic keeps
    /// its cards).
    pub fn repos_glass(&self) -> bool {
        self.modern()
    }

    /// Where the repositories page's content starts: under the header, less the scroll.
    fn repos_top(&self) -> f32 {
        self.header_bottom() - self.scroll_y
    }

    /// Adding a list is handled by the `+` button in the header; no inline field row on the page.
    pub fn repo_paste_rect(&self) -> Option<Rect> {
        None
    }

    /// A one-tap list suggestion on platforms using converted extensions.
    pub fn official_repo_rect(&self) -> Option<Rect> {
        if !self.converted_extensions || !self.repos.is_empty() {
            return None;
        }
        let r = if self.repos_glass() { self.repo_list_rect() } else { self.repo_card_rect(0) };
        Some(Rect::new(r.x, r.y, r.w, 56.0 * self.density))
    }

    /// Top of the label above the glass page's card of lists.
    pub fn repo_label_y(&self) -> f32 {
        self.repos_top() + glass_parts::PAGE_TOP_DP * self.density
    }

    /// The glass page's card holding the rows (with no list, the one sentence's height).
    pub fn repo_list_rect(&self) -> Rect {
        let d = self.density;
        let top = if self.repos.is_empty() {
            self.repos_top() + glass_parts::PAGE_TOP_DP * d
        } else {
            self.repo_label_y() + REPO_LABEL_H * d
        };
        let h = if self.repos.is_empty() { 56.0 * d } else { self.repo_rows_total_h() * self.density };
        Rect::new(self.content_left() + 16.0 * d, top, self.content_width() - 32.0 * d, h)
    }

    /// The height of the glass page's rows together, in dp (0 with no list).
    pub fn repo_rows_total_h(&self) -> f32 {
        self.repos.len() as f32 * REPO_ROW_H
    }

    /// How far the page's content reaches below the header when unscrolled (pixels).
    pub fn repos_content_h(&self) -> f32 {
        let d = self.density;
        if self.repos_glass() {
            let l = self.repo_list_rect();
            return l.y + l.h + self.scroll_y - self.header_bottom() + 16.0 * d;
        }
        8.0 * d + self.repos.len() as f32 * (REPO_CARD_H + 8.0) * d + 16.0 * d
    }

    /// One repo's card on the Extension repositories page (Modern: its row in the one card).
    pub fn repo_card_rect(&self, i: usize) -> Rect {
        let d = self.density;
        if self.repos_glass() {
            let l = self.repo_list_rect();
            return Rect::new(l.x, l.y + i as f32 * REPO_ROW_H * d, l.w, REPO_ROW_H * d);
        }
        // Name, address and the status line each have their own line; the two buttons sit
        // on a row of their own under them.
        let h = REPO_CARD_H * d;
        let top = self.header_bottom() + 8.0 * d + i as f32 * (h + 8.0 * d) - self.scroll_y;
        Rect::new(self.content_left() + 16.0 * d, top, self.content_width() - 32.0 * d, h)
    }

    pub fn repo_remove_rect(&self, i: usize) -> Rect {
        let d = self.density;
        let c = self.repo_card_rect(i);
        if self.repos_glass() {
            return Rect::new(c.x + c.w - (REPO_BUTTON_RIGHT_DP + 88.0) * d, c.y + c.h - (REPO_BUTTON_INSET_DP + REPO_BUTTON_H) * d, 88.0 * d, REPO_BUTTON_H * d);
        }
        Rect::new(c.x + c.w - 100.0 * d, c.y + c.h - (8.0 + ui_parts::BUTTON_H_DP) * d, 92.0 * d, ui_parts::BUTTON_H_DP * d)
    }

    pub fn repo_refresh_rect(&self, i: usize) -> Rect {
        let d = self.density;
        let r = self.repo_remove_rect(i);
        if self.repos_glass() {
            return Rect::new(r.x - 96.0 * d, r.y, 88.0 * d, r.h);
        }
        Rect::new(r.x - 96.0 * d, r.y, 92.0 * d, r.h)
    }

    pub fn repo_edit_rect(&self, i: usize) -> Rect {
        let d = self.density;
        let r = self.repo_refresh_rect(i);
        Rect::new(r.x - (76.0 + 8.0) * d, r.y, 76.0 * d, r.h)
    }

    /// True while a repo's Remove button is waiting for its second tap.
    pub fn repo_remove_pending(&self, repo_id: i64) -> bool {
        self.repo_remove_armed.is_some_and(|(id, until)| id == repo_id && self.clock_ms <= until)
    }

    fn handle_repos_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if self.official_repo_rect().is_some_and(|r| r.contains(x, y)) {
            self.on_prompt_result(PROMPT_ADD_REPO, ui_setup::OFFICIAL_LIST.into(), db);
            return;
        }
        for i in 0..self.repos.len() {
            let repo = self.repos[i].clone();
            if self.repo_edit_rect(i).contains(x, y) {
                self.repo_remove_armed = None;
                self.editing_repo = Some(repo.id);
                self.cmds.push(AppCmd::ShowTextPrompt {
                    kind: PROMPT_EDIT_REPO,
                    title: self.tr("Edit Extension Repo").into(),
                    hint: "https://.../index.pb or index.min.json".into(),
                    initial: repo.url.clone(),
                });
                return;
            }
            if self.repo_remove_rect(i).contains(x, y) {
                let name = repo_label(&repo.url);
                if self.repo_remove_pending(repo.id) {
                    self.repo_remove_armed = None;
                    let _ = db.remove_repo(repo.id);
                    self.repos = db.list_repos().unwrap_or_default();
                    self.repo_extensions.clear();
                    for r in self.repos.clone() {
                        self.request_repo_list(r.url);
                    }
                    self.toast(self.tr("Removed {name}").replace("{name}", &name));
                } else {
                    self.repo_remove_armed = Some((repo.id, self.clock_ms + 4_000));
                    self.toast(crate::i18n::interpolate(self.tr("{action} again to remove {name}"), &[("action", self.click_word()), ("name", &name)]));
                }
                return;
            }
            if self.repo_refresh_rect(i).contains(x, y) {
                if self.repo_is_incompatible(&repo) {
                    return;
                }
                self.repo_failed.remove(&ui_setup::norm_repo_url(&repo.url));
                self.request_repo_list(repo.url.clone());
                self.toast(self.tr("Refreshing {name}...").replace("{name}", &repo_label(&repo.url)));
                return;
            }
        }
    }

    pub fn toggle_npu_upscale(&mut self, db: &MangaDb) {
        self.settings.npu_upscale = !self.settings.npu_upscale;
        let _ = db.save_settings(&self.settings);
        if let Some(r) = self.reader.as_mut() {
            r.requested_pages.clear();
            r.page_pending.clear();
            r.page_retry_at.clear();
            r.page_attempts.clear();
            r.page_reload_after.clear();
            self.queue_reader_preloads();
        }
        if self.settings.npu_upscale {
            self.toast(self.tr("Sharpening pages while you read"));
        } else {
            self.toast(self.tr("Sharpening off"));
        }
    }

    /// Where the one-time reader guide puts its labels: the tap zones of the page, or one
    /// line for the strip, which scrolls. Empty once the guide has been put away.
    pub fn reader_hint_zones(&self) -> Vec<(Rect, String)> {
        let Some(r) = self.reader.as_ref().filter(|r| r.hint) else { return Vec::new() };
        let (w, h) = (self.width, self.height);
        if r.mode == ReaderMode::Webtoon {
            return vec![(Rect::new(0.0, 0.0, w, h), "Menu".to_string())];
        }
        let (fwd, back) = ("Next page".to_string(), "Previous page".to_string());
        let (left, right) = if r.mode.reads_rtl() { (fwd, back) } else { (back, fwd) };
        vec![
            (Rect::new(0.0, 0.0, w * 0.28, h), left),
            (Rect::new(w * 0.28, 0.0, w * 0.44, h), "Menu".to_string()),
            (Rect::new(w * 0.72, 0.0, w * 0.28, h), right),
        ]
    }

    /// The guide's one state label: how this title reads ("Right to left", "Left to right"...).
    pub fn reader_hint_state(&self) -> &'static str {
        self.reader.as_ref().map_or("", |r| r.mode.label())
    }

    /// Puts the reader guide away for good. True when it was showing.
    pub(crate) fn dismiss_reader_hint(&mut self, db: &MangaDb) -> bool {
        let Some(r) = self.reader.as_mut().filter(|r| r.hint) else { return false };
        r.hint = false;
        self.settings.reader_hint_seen = true;
        let _ = db.save_settings(&self.settings);
        true
    }

    fn handle_reader_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
        if self.dismiss_reader_hint(db) {
            return;
        }
        if self.reader_sheet_open {
            self.reader_sheet_tap(x, y, db);
            return;
        }
        let d = self.density;
        let hud = self.reader.as_ref().is_some_and(|r| r.hud_visible);
        if hud && let Some(hit) = self.reader_hud_at(x, y) {
            // The chapter buttons sit at the ends and swap sides for right-to-left, like the
            // bar between them. (The bar itself is dragged, see on_touch.)
            let rtl = self.reader_bar_rtl();
            match hit {
                ReaderHit::Translate => self.toggle_show_translated(db),
                ReaderHit::Back => self.handle_back(db),
                ReaderHit::Settings => self.open_reader_settings(),
                ReaderHit::Chapters => self.open_jump_list(),
                ReaderHit::ChapterLeft => self.reader_switch_chapter(if rtl { -1 } else { 1 }, now_ms as i64, db),
                ReaderHit::ChapterRight => self.reader_switch_chapter(if rtl { 1 } else { -1 }, now_ms as i64, db),
                ReaderHit::Bar => {}
            }
            return;
        }

        if self.chapter_card_tap(x, y, now_ms as i64, db) {
            return;
        }
        if self.webtoon_footer_tap(x, y, db) {
            return;
        }

        // A chapter that would not load: Retry asks for it again.
        if self.reader_chapter_failure().is_some_and(|f| f.retry) && self.reader_retry_rect().contains(x, y) {
            self.retry_reader_chapter();
            return;
        }

        // The page shown, or in a two-page spread its partner, that failed.
        let failed_here = self.reader.as_ref().and_then(|r| {
            let cur = r.current_page;
            [cur, cur + 1].into_iter().find(|i| r.page_errors.contains_key(i))
        });
        if let Some(cur) = failed_here {
            if self.reader_retry_rect().contains(x, y) {
                self.retry_reader_page(cur);
                return;
            }
        }

        let (mode, is_zoomed) = match self.reader.as_ref() {
            Some(r) => (r.mode, r.zoom > 1.01),
            None => return,
        };

        // Edge taps turn the page at once and never take part in a double tap,
        // so tapping quickly always turns pages.
        let paged = !is_zoomed && mode != ReaderMode::Webtoon;
        if paged && (x < self.width * 0.28 || x > self.width * 0.72) {
            self.flush_center_tap();
            let forward = x > self.width * 0.72;
            let delta = if forward == mode.reads_rtl() { -1 } else { 1 };
            self.reader_step_page(delta, now_ms as i64, db);
            return;
        }

        // The middle (or anywhere while zoomed or in webtoon): a double tap zooms,
        // a lone tap toggles the bars once the double-tap window has passed.
        if let Some((px, py, t)) = self.pending_center_tap.take() {
            if now_ms.saturating_sub(t) < DOUBLE_TAP_MS && (x - px).hypot(y - py) < 48.0 * d {
                self.toggle_reader_zoom(x, y);
                return;
            }
            self.toggle_reader_hud();
        }
        self.pending_center_tap = Some((x, y, now_ms));
    }

    /// Right-to-left reading puts page 1 at the right end of the page bar.
    /// Two-page mode reads right to left here; webtoon reads top to bottom.
    pub fn reader_bar_rtl(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| r.mode.reads_rtl())
    }

    /// The draggable page bar in the reader's bottom bar (its touch area).
    pub fn reader_bar(&self) -> Rect {
        if self.modern() {
            return self.reader_slider_modern();
        }
        let d = self.density;
        let top = self.height - self.bot_ins - 74.0 * d;
        let left_x = self.left_ins + 60.0 * d;
        let right_x = self.width - self.right_ins - 60.0 * d;
        Rect::new(left_x, top + 10.0 * d, (right_x - left_x).max(40.0), 32.0 * d)
    }

    /// The page under a finger at `x` along the bar, following the reading direction.
    fn reader_bar_page_at_x(&self, x: f32) -> Option<usize> {
        let r = self.reader.as_ref()?;
        if r.pages.is_empty() {
            return None;
        }
        let bar = self.reader_bar();
        let mut frac = ((x - bar.x) / bar.w).clamp(0.0, 1.0);
        if self.reader_bar_rtl() {
            frac = 1.0 - frac;
        }
        Some(((frac * (r.pages.len() - 1) as f32).round() as usize).min(r.pages.len() - 1))
    }

    /// The page for a finger going down on the bar (only while the bars show).
    fn reader_bar_page_at(&self, x: f32, y: f32) -> Option<usize> {
        let visible = self.screen == Screen::Reader && self.reader.as_ref().is_some_and(|r| r.hud_visible);
        let bar = self.reader_bar();
        (visible && bar.contains(x, y)).then(|| self.reader_bar_page_at_x(x)).flatten()
    }

    fn scrub_to(&mut self, page: usize) {
        if let Some(r) = self.reader.as_mut() {
            r.current_page = page;
            r.end_card = false;
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            if r.mode == ReaderMode::Webtoon {
                r.strip_anchor = Some(page);
            }
        }
    }

    /// How far the manga page must be pulled down to refresh it.
    pub fn pull_threshold(&self) -> f32 {
        64.0 * self.density
    }

    /// Called by the host every frame: a lone middle tap toggles the bars
    /// once no second tap came in time.
    pub fn tick_taps(&mut self, now_ms: u64) {
        self.check_long_press(now_ms);
        if self.pending_center_tap.is_some_and(|(_, _, t)| now_ms.saturating_sub(t) >= DOUBLE_TAP_MS) {
            self.flush_center_tap();
        }
    }

    fn flush_center_tap(&mut self) {
        if self.pending_center_tap.take().is_some() {
            self.toggle_reader_hud();
        }
    }

    fn toggle_reader_hud(&mut self) {
        if let Some(r) = self.reader.as_mut() {
            r.hud_visible = !r.hud_visible;
            // Shown or hidden by a click, the bars stay as they are until the next click.
            r.hud_until = None;
        }
    }

    fn toggle_reader_zoom(&mut self, x: f32, y: f32) {
        let zoom_in = if let Some(r) = self.reader.as_mut() {
            if r.zoom > 1.1 {
                r.zoom = 1.0;
                r.pan_x = 0.0;
                r.pan_y = 0.0;
                false
            } else {
                r.zoom = 2.0;
                r.pan_x = self.width * 0.5 - x;
                r.pan_y = self.height * 0.5 - y;
                true
            }
        } else {
            false
        };
        if zoom_in {
            self.clamp_reader_pan();
        }
    }

    /// The cover grid's measurements, the same in both looks: Comfort puts the title in a box
    /// under the cover; Compact draws it on the cover's foot, leaves no box and closes the rows.
    pub fn grid_metrics(&self, comfortable: bool) -> GridMetrics {
        let d = self.density;
        let cols = self.grid_cols() as f32;
        if self.desktop {
            // Covers 140 to 160 dp wide; Modern's titles sit under them (two lines, no site
            // name), Classic's on a band over the bottom unless the setting asks for room below.
            let (pad, pad_top, gap, gap_y) = self.desktop_grid_spacing();
            let (_, card_w, gap_x) = self.desk_grid(pad, gap);
            // Modern's covers are the boards' 2:3 with the name 6 under in a box 34 high.
            let below = if comfortable { (NAME_GAP_DP + NAME_BOX_DP) * d } else { 0.0 };
            // Compact has no name box to leave room for: the rows sit as close as the columns.
            let gap_y = if comfortable || !self.modern() { gap_y } else { gap_x };
            let ratio = if self.modern() { 1.5 } else { 1.48 };
            return GridMetrics { pad, pad_top, gap_x, gap_y, card_w, cover_h: card_w * ratio, below };
        }
        let (pad, pad_top, gap_x, gap_y, below) = if self.modern() {
            // The board: a 16 dp margin on every side, 12 across and 16 down, the name 6 under
            // the cover in a box 34 high.
            // Compact (the name on the cover) leaves no box under it and closes the rows to 12.
            let (below, gap_y) = if comfortable { ((NAME_GAP_DP + NAME_BOX_DP) * d, 16.0 * d) } else { (0.0, 12.0 * d) };
            (ui_parts::MARGIN_DP * d, ui_parts::MARGIN_DP * d, 12.0 * d, gap_y, below)
        } else {
            // Classic's board: 6 dp margin and gaps.
            (6.0 * d, 6.0 * d, 6.0 * d, 6.0 * d, if comfortable { 36.0 * d } else { 0.0 })
        };
        let card_w = ((self.content_width() - pad * 2.0 - gap_x * (cols - 1.0)) / cols).max(40.0);
        // Modern's covers are 2:3 (the board's); Classic keeps its 1.48.
        let ratio = if self.modern() { 1.5 } else { 1.48 };
        GridMetrics { pad, pad_top, gap_x, gap_y, card_w, cover_h: card_w * ratio, below }
    }

    pub fn grid_card_rect(&self, idx: usize, grid_top: f32, comfortable: bool) -> Rect {
        let g = self.grid_metrics(comfortable);
        let cols = self.grid_cols();
        let (col, row) = (idx % cols, idx / cols);
        let x = self.content_left() + g.pad + col as f32 * (g.card_w + g.gap_x);
        let y = grid_top + g.pad_top + row as f32 * (g.cover_h + g.below + g.gap_y) - self.scroll_y;
        Rect::new(x, y, g.card_w, g.cover_h)
    }

    fn hit_manga_grid(&self, x: f32, y: f32, grid_top: f32, count: usize, comfortable: bool) -> Option<usize> {
        self.hit_manga_grid_from(x, y, grid_top, grid_top, count, comfortable)
    }

    /// The same, answering from `min_y` down (the covers that have come up under a bar that
    /// went up with the page are tappable from the header on).
    fn hit_manga_grid_from(&self, x: f32, y: f32, grid_top: f32, min_y: f32, count: usize, comfortable: bool) -> Option<usize> {
        if y < min_y || count == 0 {
            return None;
        }
        let extra = self.grid_metrics(comfortable).below;
        for i in 0..count {
            let r = self.grid_card_rect(i, grid_top, comfortable);
            if x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h + extra {
                return Some(i);
            }
        }
        None
    }

    pub fn on_prompt_result(&mut self, kind: i32, text: String, db: &MangaDb) {
        if kind == PROMPT_FILTER_TEXT {
            self.on_filter_text(text);
            return;
        }
        if kind == PROMPT_SETUP_LANG_SEARCH {
            self.setup_lang_query = text.trim().to_string();
            self.scroll_y = 0.0;
            return;
        }
        if kind == PROMPT_TRACK_PASTE {
            self.on_tracking_pasted(text);
            return;
        }
        if kind == PROMPT_TRACK_SEARCH {
            self.on_tracking_search_typed(&text, db);
            return;
        }
        if matches!(kind, PROMPT_TRACK_PROGRESS | PROMPT_TRACK_SCORE | PROMPT_TRACK_DATE) {
            self.on_tracking_typed(kind, &text, db);
            return;
        }
        if kind == PROMPT_ADDON_SOURCE {
            self.on_addon_source_typed(&text, db);
            return;
        }
        if kind == PROMPT_EXT_SETTING {
            self.on_ext_setting_typed(&text);
            return;
        }
        if kind == PROMPT_TORRENTIO_LINK {
            // An empty answer is a real one here: it puts Torrentio's own defaults back.
            self.on_torrentio_link(&text, db);
            return;
        }
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        match kind {
            PROMPT_ADD_REPO => {
                let name = repo_label(&trimmed);
                let _ = db.add_repo(&trimmed, &name);
                self.repos = db.list_repos().unwrap_or_default();
                self.request_repo_list(trimmed);
                self.toast(self.tr("Repo added — fetching index..."));
            }
            PROMPT_EDIT_REPO => {
                let Some(id) = self.editing_repo.take() else { return };
                let clean = trimmed.trim_end_matches('/').to_string();
                let old_url = self
                    .repos
                    .iter()
                    .find(|r| r.id == id)
                    .map(|r| r.url.trim().trim_end_matches('/').to_string())
                    .unwrap_or_default();
                if old_url == clean {
                    return;
                }
                let name = repo_label(&clean);
                match db.update_repo(id, &clean, &name) {
                    Ok(true) => {
                        self.repo_failed.remove(&ui_setup::norm_repo_url(&old_url));
                        self.repo_failed.remove(&ui_setup::norm_repo_url(&clean));
                        self.repo_incompatible.remove(&ui_setup::norm_repo_url(&old_url));
                        self.repo_incompatible.remove(&ui_setup::norm_repo_url(&clean));
                        self.repo_refresh.remove(&old_url);
                        self.repo_extensions.retain(|e| !e.belongs_to_repo(&old_url));
                        self.repos = db.list_repos().unwrap_or_default();
                        self.request_repo_list(clean);
                        self.toast(self.tr("Repo updated — fetching index..."));
                    }
                    _ => self.toast(self.tr("That list is already added")),
                }
            }
            PROMPT_SETUP_MANGA_LIST => self.setup_add_list(MediaKind::Manga, trimmed, db),
            PROMPT_SETUP_ANIME_LIST => self.setup_add_list(MediaKind::Anime, trimmed, db),
            PROMPT_TRANSLATE_ADDRESS | PROMPT_TRANSLATE_KEY | PROMPT_TRANSLATE_MODEL => {
                self.on_translate_prompt(kind, trimmed, db);
            }
            PROMPT_SYNC_URL | PROMPT_SYNC_PASSPHRASE | PROMPT_SYNC_ACCESS_KEY => {
                self.on_sync_prompt(kind, trimmed, db);
            }
            PROMPT_LAN_CODE => {
                self.on_qr_scanned(trimmed, db);
            }
            PROMPT_ADD_CATEGORY => {
                if db.add_category(&trimmed).is_ok() {
                    self.categories = db.list_categories().unwrap_or_default();
                    self.toast(self.tr("Added category \"{trimmed}\"").replace("{trimmed}", &trimmed));
                }
            }
            PROMPT_RENAME_CATEGORY => {
                let Some(id) = self.renaming_category.take() else { return };
                if self.categories.iter().any(|c| c.id == id && c.name == trimmed) {
                    return;
                }
                match db.rename_category(id, &trimmed) {
                    Ok(true) => {
                        self.categories = db.list_categories().unwrap_or_default();
                        self.toast(self.tr("Renamed to \"{trimmed}\"").replace("{trimmed}", &trimmed));
                    }
                    _ => self.toast(self.tr("\"{trimmed}\" is taken").replace("{trimmed}", &trimmed)),
                }
            }
            _ => {}
        }
    }

    pub fn set_local_dir(&mut self, path: String, db: &MangaDb) {
        self.settings.local_dir = path;
        let _ = db.save_settings(&self.settings);
        self.toast(self.tr("Local manga folder updated"));
        self.add_local_source();
    }

    /// The installed extensions' sources, with the local folder's in front when one is chosen.
    pub fn on_sources_loaded(&mut self, list: Vec<SourceInfo>) {
        // The add-on's sources are ours to add, only while it is here: never taken from the host's list.
        self.sources = list.into_iter().filter(|s| s.id != LOCAL_SOURCE_ID && !is_torrentio_source(s.id)).collect();
        if self.torrentio_ready {
            self.sources.extend(torrentio_sources());
        }
        if !self.settings.local_dir.is_empty() {
            self.add_local_source();
        }
        self.sync_installed_flags();
        // An Open pressed before the sites were here: once, and only if the person is still on that page.
        if let Some((pkg, screen, at)) = self.open_when_listed.take() {
            if self.screen == screen && self.clock_ms.saturating_sub(at) <= 10_000 {
                if let Some(ext) = self.repo_extensions.iter().find(|e| e.pkg == pkg).cloned() {
                    self.tap_open_extension(ext);
                }
            }
        }
    }

    fn add_local_source(&mut self) {
        if !self.sources.iter().any(|s| s.id == LOCAL_SOURCE_ID) {
            self.sources.insert(
                0,
                SourceInfo {
                    id: LOCAL_SOURCE_ID,
                    name: "Local source".into(),
                    lang: "local".into(),
                    pkg_name: "local".into(),
                    supports_latest: false,
                    is_nsfw: false,
                    is_local: true,
                    base_url: String::new(),
                    ..Default::default()
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtl_tap_zones_and_chapter_progress_work() {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(3.0);
        st.width = 1080.0;
        st.height = 2400.0;
        let m = db
            .upsert_manga(&MangaItem {
                source_id: 99,
                url: "/m/1".into(),
                title: "Test Manga".into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        db.sync_chapters(
            m.id,
            &[
                ChapterItem { url: "/c/2".into(), name: "Ch 2".into(), ..Default::default() },
                ChapterItem { url: "/c/1".into(), name: "Ch 1".into(), ..Default::default() },
            ],
            100,
        )
        .unwrap();
        let chs = db.list_chapters(m.id).unwrap();
        st.settings.reader_hint_seen = true;
        st.open_reader(m.clone(), chs, 1);
        st.on_page_list_loaded(
            99,
            "/c/1",
            vec![
                PageInfo { index: 0, url: "p0".into(), image_url: "i0".into() },
                PageInfo { index: 1, url: "p1".into(), image_url: "i1".into() },
            ],
            None,
            200,
            &db,
        );
        assert_eq!(st.reader.as_ref().unwrap().current_page, 0);
        st.on_touch(0, 100.0, 1200.0, 300, &db);
        st.on_touch(2, 100.0, 1200.0, 350, &db);
        assert_eq!(st.reader.as_ref().unwrap().current_page, 1);
        let updated = db.list_chapters(m.id).unwrap();
        assert!(updated[1].read);
    }

    #[test]
    fn library_sort_and_migration_work() {
        let db = MangaDb::open_in_memory().unwrap();
        let m1 = db
            .upsert_manga(&MangaItem {
                source_id: 1,
                url: "/a".into(),
                title: "Alpha".into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        db.sync_chapters(
            m1.id,
            &[
                ChapterItem { url: "/a/2".into(), name: "Ch 2".into(), chapter_number: 2.0, ..Default::default() },
                ChapterItem { url: "/a/1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() },
            ],
            10,
        )
        .unwrap();
        let chs = db.list_chapters(m1.id).unwrap();
        db.set_chapter_read(chs[1].id, true).unwrap();

        let new_m = MangaItem { source_id: 2, url: "/a-new".into(), title: "Alpha".into(), ..Default::default() };
        let new_chs = vec![
            ChapterItem { url: "/n/2".into(), name: "Episode 2".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: "/n/1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() },
        ];
        let migrated = db.migrate_manga(m1.id, &new_m, &new_chs, true, true, true, 20).unwrap();
        assert_eq!(migrated.source_id, 2);
        assert_eq!(migrated.unread_count, 1);
        let lib = db.list_library(None, "", 0).unwrap();
        assert_eq!(lib.len(), 1);
        assert_eq!(lib[0].source_id, 2);
    }

    #[test]
    fn deduplicate_chapters_collapses_scanlators_and_preserves_progress() {
        let chs = vec![
            ChapterItem {
                id: 1,
                url: "/c2-a".into(),
                name: "Ch. 2".into(),
                scanlator: "Group A".into(),
                chapter_number: 2.0,
                date_upload: 100,
                read: false,
                ..Default::default()
            },
            ChapterItem {
                id: 2,
                url: "/c2-b".into(),
                name: "Chapter 2".into(),
                scanlator: "Group B".into(),
                chapter_number: 2.0,
                date_upload: 200,
                read: true,
                last_page_read: 18,
                ..Default::default()
            },
            ChapterItem {
                id: 3,
                url: "/c1-a".into(),
                name: "Ch. 1".into(),
                scanlator: "Group A".into(),
                chapter_number: 1.0,
                date_upload: 50,
                read: false,
                ..Default::default()
            },
            ChapterItem {
                id: 4,
                url: "/c1-b".into(),
                name: "Ch. 1".into(),
                scanlator: "Group B".into(),
                chapter_number: 1.0,
                date_upload: 90,
                read: false,
                ..Default::default()
            },
        ];
        let deduped = deduplicate_chapters(&chs);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].id, 2);
        assert!(deduped[0].read);
        assert_eq!(deduped[1].id, 4);

        // Ensure "Vol.12 Ch.106" vs "Vol.12 Ch.105" with chapter_number = -1.0 parses Ch.106/105 (NOT Vol.12!)
        let vol_chs = vec![
            ChapterItem { id: 10, url: "/106a".into(), name: "Vol.12 Ch.106".into(), scanlator: "Group A".into(), chapter_number: -1.0, ..Default::default() },
            ChapterItem { id: 11, url: "/106b".into(), name: "Vol.12 Ch.106 - Finale".into(), scanlator: "Group B".into(), chapter_number: -1.0, ..Default::default() },
            ChapterItem { id: 12, url: "/105a".into(), name: "Vol.12 Ch.105".into(), scanlator: "Group A".into(), chapter_number: -1.0, ..Default::default() },
        ];
        let vol_dedup = deduplicate_chapters(&vol_chs);
        assert_eq!(vol_dedup.len(), 2);
        assert_eq!(vol_dedup[0].name.contains("106"), true);
        assert_eq!(vol_dedup[1].name.contains("105"), true);
    }

    #[test]
    fn downloaded_chapters_filter_library_and_open_offline() {
        let db = MangaDb::open_in_memory().unwrap();
        let m1 = db
            .upsert_manga(&MangaItem {
                source_id: 99,
                url: "/dl-manga".into(),
                title: "Downloaded Title".into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        let m2 = db
            .upsert_manga(&MangaItem {
                source_id: 99,
                url: "/online-manga".into(),
                title: "Online Only".into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        db.sync_chapters(
            m1.id,
            &[ChapterItem { url: "/c1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }],
            100,
        )
        .unwrap();
        let ch = db.list_chapters(m1.id).unwrap().pop().unwrap();
        let tmp_dir = std::env::temp_dir().join(format!("holo_dl_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        db.set_chapter_downloaded(ch.id, tmp_dir.to_str().unwrap()).unwrap();

        let mut st = AppState::new(3.0);
        st.load_from_db(&db);
        assert!(st.downloaded_manga_ids.contains(&m1.id));
        assert!(!st.downloaded_manga_ids.contains(&m2.id));

        st.settings.downloaded_only = true;
        let vis = st.visible_library();
        assert_eq!(vis.len(), 1);
        assert_eq!(vis[0].id, m1.id);

        let chs = db.list_chapters(m1.id).unwrap();
        st.settings.reader_hint_seen = true;
        st.open_reader(m1, chs, 0);
        assert!(st.cmds.iter().any(|c| matches!(
            c,
            AppCmd::LoadDownloadedPages { downloaded_path, .. } if downloaded_path == tmp_dir.to_str().unwrap()
        )));
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn dual_page_pinch_zoom_and_pan_work() {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(3.0);
        st.width = 2504.0;
        st.height = 2256.0;
        let m = db
            .upsert_manga(&MangaItem {
                source_id: 99,
                url: "/dual".into(),
                title: "Dual Test".into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        db.sync_chapters(
            m.id,
            &[ChapterItem { url: "/c/1".into(), name: "Ch 1".into(), ..Default::default() }],
            100,
        )
        .unwrap();
        let chs = db.list_chapters(m.id).unwrap();
        st.settings.reader_hint_seen = true;
        st.open_reader(m, chs, 0);
        st.on_page_list_loaded(
            99,
            "/c/1",
            vec![
                PageInfo { index: 0, url: "p0".into(), image_url: "i0".into() },
                PageInfo { index: 1, url: "p1".into(), image_url: "i1".into() },
                PageInfo { index: 2, url: "p2".into(), image_url: "i2".into() },
            ],
            None,
            200,
            &db,
        );
        {
            let r = st.reader.as_mut().unwrap();
            r.page_sizes.insert(0, (836, 1200));
            r.page_sizes.insert(1, (836, 1200));
            r.hud_visible = false;
        }
        assert!(st.is_dual_page_active());

        // Simulate incremental Android ScaleGestureDetector factors zooming in on right page
        st.on_pinch(0, 1.0, 1800.0, 600.0);
        for _ in 0..8 {
            st.on_pinch(1, 1.09, 1800.0, 600.0);
        }
        st.on_pinch(2, 1.0, 1800.0, 600.0);

        let r = st.reader.as_ref().unwrap();
        assert!(r.zoom > 1.9, "expected accumulated zoom > 1.9, got {}", r.zoom);
        assert!(r.pan_x < 0.0, "expected focal zoom on right page to pan left, got {}", r.pan_x);

        // Single-tap on outer edge while zoomed must NOT turn the page
        st.on_touch(0, 100.0, 1000.0, 400, &db);
        st.on_touch(2, 100.0, 1000.0, 450, &db);
        assert_eq!(st.reader.as_ref().unwrap().current_page, 0);

        // Double-tap anywhere while zoomed zooms cleanly back out to 1.0
        st.on_touch(0, 100.0, 1000.0, 520, &db);
        st.on_touch(2, 100.0, 1000.0, 560, &db);
        let r = st.reader.as_ref().unwrap();
        assert_eq!(r.zoom, 1.0);
        assert_eq!(r.pan_x, 0.0);
        assert_eq!(r.pan_y, 0.0);
        assert_eq!(r.current_page, 0);
    }

    #[test]
    fn private_library_lock_unlock_manual_refresh_and_no_history() {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(3.0);
        st.load_from_db(&db);
        assert!(!st.private_vault_exists);

        // Request Private Library before vault setup -> prompts setup
        st.request_private_unlock(PendingPrivateAction::OpenPrivateLibrary);
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PromptPrivateSetup { .. })));
        st.cmds.clear();

        // Create password -> unlocks and opens PrivateLibrary with FLAG_SECURE
        st.on_private_password_submit(1, "pass1234".into(), "".into(), &db);
        assert!(st.private_vault_exists);
        assert!(st.private_unlocked);
        assert_eq!(st.screen, Screen::PrivateLibrary);
        assert!(st.last_secure_screen);
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetSecureScreen(true))));

        // Add private manga and verify it stays isolated from normal library & global sync
        let pm = db
            .upsert_manga(&MangaItem {
                source_id: 99,
                url: "/priv/1".into(),
                title: "Private Title".into(),
                in_library: true,
                is_private: true,
                ..Default::default()
            })
            .unwrap();
        db.sync_chapters(
            pm.id,
            &[ChapterItem { url: "/pc/1".into(), name: "Ch 1".into(), ..Default::default() }],
            100,
        )
        .unwrap();
        st.load_from_db(&db);
        assert!(st.library.is_empty());
        assert_eq!(st.private_library.len(), 1);
        assert_eq!(st.queue_library_sync(), 0);

        // Opening private manga detail must NOT auto-fetch; manual refresh DOES fetch
        st.cmds.clear();
        st.open_manga_detail(pm.clone(), &db);
        assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
        st.refresh_detail_manga();
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id: 99, .. })));

        // Reading private manga saves chapter progress without adding history
        let chs = db.list_chapters(pm.id).unwrap();
        st.settings.reader_hint_seen = true;
        st.open_reader(pm.clone(), chs, 0);
        st.on_page_list_loaded(
            99,
            "/pc/1",
            vec![
                PageInfo { index: 0, url: "p0".into(), image_url: "i0".into() },
                PageInfo { index: 1, url: "p1".into(), image_url: "i1".into() },
            ],
            None,
            200,
            &db,
        );
        st.save_reader_progress(500, &db);
        assert!(db.list_history(10, 0).unwrap().is_empty());

        // Locking clears in-memory private state, exits private screens, and clears FLAG_SECURE
        st.cmds.clear();
        st.lock_private_library(&db);
        assert!(!st.private_unlocked);
        assert!(st.private_library.is_empty());
        assert!(st.private_master_key.is_none());
        assert!(st.reader.is_none());
        assert!(st.detail_manga.is_none());
        assert_eq!(st.screen, Screen::Main(MainTab::Library));
        assert!(!st.last_secure_screen);
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetSecureScreen(false))));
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

/// A readable name for an extension repo: "owner/project" for GitHub, otherwise the site name.
pub fn repo_label(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let host = parts.next().unwrap_or("").to_string();
    if host == "github.com" || host == "raw.githubusercontent.com" {
        if let (Some(owner), Some(project)) = (parts.next(), parts.next()) {
            return format!("{owner}/{project}");
        }
    }
    if host.is_empty() { url.to_string() } else { host }
}

#[cfg(test)]
use crate::model::repo_base;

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
    let mut seen: HashMap<i64, usize> = HashMap::new();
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
#[path = "ui_fix_tests.rs"]
mod fix_tests;
#[cfg(test)]
#[path = "basic_actions_tests.rs"]
mod basic_actions_tests;

#[cfg(test)]
#[path = "anime_tests.rs"]
mod anime_tests;
#[cfg(test)]
#[path = "player_tests.rs"]
mod player_tests;
#[cfg(test)]
#[path = "player_rotate_tests.rs"]
mod player_rotate_tests;
#[path = "ui_player.rs"]
mod ui_player;
pub use ui_player::{PLAYER_ERROR_LINES_MAX, PLAYER_ERROR_LINE_DP};
#[path = "ui_auto_update.rs"]
mod ui_auto_update;
#[path = "ui_auto_backup.rs"]
mod ui_auto_backup;
pub use ui_auto_backup::{auto_backup_label, auto_backup_name, backup_folder_label, old_auto_backups, AUTO_BACKUP_HOURS, AUTO_BACKUP_KEEP};
pub use ui_auto_update::{auto_update_label, AUTO_UPDATE_HOURS};
#[path = "ui_player_panel.rs"]
mod ui_player_panel;
pub use ui_player_panel::{speed_label, PanelAct};
#[cfg(test)]
#[path = "translate_tests.rs"]
mod translate_tests;
#[cfg(test)]
#[path = "search_tests.rs"]
mod search_tests;
#[cfg(test)]
#[path = "search_chips_tests.rs"]
mod search_chips_tests;
#[cfg(test)]
#[path = "visible_library_tests.rs"]
mod visible_library_tests;
#[cfg(test)]
#[path = "update_errors_tests.rs"]
mod update_errors_tests;
#[cfg(test)]
#[path = "check_writes_tests.rs"]
mod check_writes_tests;
#[cfg(test)]
#[path = "save_failure_tests.rs"]
mod save_failure_tests;
#[cfg(test)]
#[path = "ext_install_tests.rs"]
mod ext_install_tests;
#[cfg(test)]
#[path = "filters_tests.rs"]
mod filters_tests;
#[cfg(test)]
#[path = "lang_tests.rs"]
mod lang_tests;
#[cfg(test)]
#[path = "model_picker_tests.rs"]
mod model_picker_tests;
#[cfg(test)]
#[path = "bulk_migrate_tests.rs"]
mod bulk_migrate_tests;

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod desktop_tests;

#[cfg(test)]
#[path = "wording_tests.rs"]
mod wording_tests;

#[path = "ui_select.rs"]
mod ui_select;
#[path = "ui_reader_sheet.rs"]
mod ui_reader_sheet;
pub use ui_reader_sheet::SheetRow;
#[cfg(test)]
#[path = "title_bar_tests.rs"]
mod title_bar_tests;
#[path = "ui_jump.rs"]
mod ui_jump;
pub use ui_jump::{JumpLayout, JumpList, JumpRow};
#[cfg(test)]
#[path = "jump_tests.rs"]
mod jump_tests;
#[cfg(test)]
#[path = "incognito_tests.rs"]
mod incognito_tests;
#[path = "ui_media_bars.rs"]
mod ui_media_bars;
pub use ui_media_bars::*;
#[cfg(test)]
#[path = "media_bars_tests.rs"]
mod media_bars_tests;
#[path = "ui_motion.rs"]
mod ui_motion;
#[path = "ui_pop.rs"]
mod ui_pop;
pub use ui_pop::{LibPanel, LibWords, MigrateWords, PanelKind, PopCover, PopLine, PopView};
#[cfg(test)]
#[path = "pop_menu_tests.rs"]
mod pop_menu_tests;
#[cfg(test)]
#[path = "panel_grow_tests.rs"]
mod panel_grow_tests;
#[cfg(test)]
#[path = "motion_ui_tests.rs"]
mod motion_ui_tests;
#[cfg(test)]
#[path = "unfolded_rail_tests.rs"]
mod unfolded_rail_tests;
#[cfg(test)]
#[path = "rail_bar_tests.rs"]
mod rail_bar_tests;
pub use ui_motion::{page_key, MenuView, PageGo};
#[path = "ui_title_search.rs"]
mod ui_title_search;
pub use ui_title::GENRE_ROW_DP;
pub use ui_title_search::{SHOW_LESS, author_names, fold_chips, lay_out_names, tag_words, AuthorSpan, ChipHit, GenreLayout, TitleSearch};
#[cfg(test)]
#[path = "title_search_tests.rs"]
mod title_search_tests;
#[path = "ui_title_menu.rs"]
mod ui_title_menu;
pub use ui_title_menu::{shown_author, shown_scanlator, TitleAct, TitleButton, TitleMenu, TitleMenuItem};
#[path = "ui_title.rs"]
mod ui_title;
pub(crate) use ui_title::title_pct;
pub use ui_title::{
    cap_name_lines, chapter_age, site_error_tip, ChapterEnd, DlChoice, DlChoiceRow, DlSheet, GenreChip, RowStatus, TitleBody, TitleFlow, TitleRowGeom, TitleRows, TitleStatic, TITLE_COVER_H_DP, TITLE_COVER_W_DP,
    TITLE_DESC_FOLDED_LINES, TITLE_DESC_LINE_DP, TITLE_DESC_MAX_LINES, TITLE_NAME_LINE_DP, TITLE_NAME_MAX_LINES,
};
#[path = "ui_continue.rs"]
mod ui_continue;
pub use ui_continue::ContinueItem;
#[cfg(test)]
#[path = "updates_glass_tests.rs"]
mod updates_glass_tests;
#[path = "ui_top.rs"]
mod ui_top;
pub use ui_top::{top_fade_at, TopFade, GAP_TIGHTEN_DP, SHORT_SCREEN_DP, SWITCH_TOP_DP, TITLE_SWAP_DP};
#[cfg(test)]
#[path = "top_scroll_tests.rs"]
mod top_scroll_tests;
#[cfg(test)]
#[path = "library_swipe_tests.rs"]
mod library_swipe_tests;
#[path = "ui_library.rs"]
mod ui_library;
pub use ui_library::{
    badge_str, badge_text, LibListRow, LIST_COVER_H_DP, LIST_COVER_W_DP, LIST_ROW_DP, CoverAct, CoverMenu, CoverMenuItem, CoverMenuLayout, EmptyLayout, LibFlow, LibNote, MenuFor, NameLines, TrayAct, CONTINUE_THUMB_H_DP, CONTINUE_THUMB_W_DP, EMPTY_TITLE,
    LibChip, PRIVATE_EMPTY_TITLE, LIBRARY_PILL_ACTION, LIB_SCROLLED_DP, MINI_BAR_H_DP, MINI_PAD_DP, MINI_ICON_DP, MINI_GAP_DP, mini_bar_w, mini_word_x, mini_icon_cx, mini_words_estimate, NAME_BOX_DP, NAME_GAP_DP, NAME_LINE_DP,
};
#[cfg(test)]
#[path = "library_tests.rs"]
mod library_tests;
#[cfg(test)]
#[path = "spin_tests.rs"]
mod spin_tests;
#[cfg(test)]
#[path = "history_glass_tests.rs"]
mod history_glass_tests;
#[cfg(test)]
#[path = "browse_glass_tests.rs"]
mod browse_glass_tests;
#[path = "ui_history.rs"]
mod ui_history;
pub use ui_history::{Confirm, HistCell, HistoryDialog, HistoryRow};
#[path = "ui_downloads.rs"]
mod ui_downloads;
#[path = "ui_addons.rs"]
mod ui_addons;
#[path = "ui_tracking.rs"]
mod ui_tracking;
pub use ui_tracking::{TrackerAccount, TrackingState};
#[path = "ui_tracking_settings.rs"]
mod ui_tracking_settings;
pub use ui_tracking_settings::{TrackAlert, TrackingQuestion};
#[path = "ui_tracking_pages.rs"]
mod ui_tracking_pages;
pub use ui_tracking_pages::{fit_line2, LibraryMatch, LinkLibrary, LogSource, PageAct, PageEnd, PageGeo, PageRow, PageView, Rank, Seg};
#[path = "ui_tracking_sheet.rs"]
mod ui_tracking_sheet;
pub use ui_tracking_sheet::{Edit, TrackEnd, TrackingAct, TrackingLayout, TrackingPanel, TrackingRow, TrackingSearch, TrackingSheet};
#[path = "ui_torrentio.rs"]
mod ui_torrentio;
#[path = "ui_ext_settings.rs"]
mod ui_ext_settings;
pub use ui_ext_settings::{ExtSettingRow, ExtSettings, parse_ext_rows};
pub use ui_torrentio::{TORRENTIO_NOTICE_OK, TORRENTIO_NOTICE_TEXT, TORRENTIO_NOTICE_TITLE};
pub use ui_addons::{AddonRowAt, AddonSourceRowAt, AddonSourceButton, ADDON_ROW_DP, QUALCOMM_DOWNLOAD_BYTES, SOURCE_ROW_DP, SOURCE_TITLE};
#[cfg(test)]
#[path = "addons_tests.rs"]
mod addons_tests;
#[cfg(test)]
#[path = "torrentio_hidden_tests.rs"]
mod torrentio_hidden_tests;

#[cfg(test)]
#[path = "versions_tests.rs"]
mod versions_tests;
#[cfg(test)]
#[path = "pick_page_tests.rs"]
mod pick_page_tests;
#[path = "ui_versions.rs"]
mod ui_versions;
#[path = "ui_file_tracks.rs"]
mod ui_file_tracks;
#[path = "ui_tio_lang.rs"]
mod ui_tio_lang;
pub use ui_tio_lang::track_language_code as track_language_code_pub;
pub use ui_tio_lang::{ROW_SHOW, place_language, row_language_text, start_track, version_hidden};
#[cfg(test)]
#[path = "tio_lang_tests.rs"]
mod tio_lang_tests;
pub use ui_file_tracks::SubtitleRow;
pub use ui_versions::VersionRow;
#[cfg(test)]
#[path = "addon_source_ui_tests.rs"]
mod addon_source_ui_tests;
#[cfg(test)]
#[path = "torrentio_settings_tests.rs"]
mod torrentio_settings_tests;
#[cfg(test)]
#[path = "settings_notes_tests.rs"]
mod settings_notes_tests;
#[cfg(test)]
#[path = "settings_seam_tests.rs"]
mod settings_seam_tests;
#[cfg(test)]
#[path = "grid_fill_tests.rs"]
mod grid_fill_tests;
#[cfg(test)]
#[path = "list_insets_tests.rs"]
mod list_insets_tests;
pub use ui_downloads::{DlButton, DlJobParts, DlRow, DlRowAt, DlState, DlView, DownloadJob};
#[path = "ui_choices.rs"]
mod ui_choices;
pub use ui_choices::{AppearanceRow, Choice, DataRow, BIG_ROW_NAME, BIG_ROW_NOTE, CATEGORIES_ADD_WORD};
#[path = "ui_site_error.rs"]
mod ui_site_error;
#[path = "ui_browser_check.rs"]
mod ui_browser_check;
pub use ui_browser_check::SiteFailure;
pub use ui_site_error::{plain_module_error, ErrButton, EMPTY_ANSWER};
/// A computer's Manga | Anime switch, and the gap above it when it has a row of its own.
pub const DESK_SWITCH_W_DP: f32 = 220.0;
/// The room the title of a main tab gets before the Manga | Anime switch on a computer: the same
/// for every tab (the widest of their names), so the switch stays put as the tabs are changed.
pub const DESK_TITLE_SLOT_DP: f32 = 124.0;
const DESK_WRAP_GAP_DP: f32 = 7.0;
/// Modern's Manga | Anime switch in a header row (two parts and the track's padding).
pub const MODERN_SWITCH_W_DP: f32 = 110.0;
#[path = "ui_parts.rs"]
pub mod ui_parts;
#[path = "ui_flow.rs"]
pub mod ui_flow;
#[path = "ui_deep.rs"]
mod ui_deep;
#[path = "ui_settings_wide.rs"]
mod ui_settings_wide;
#[path = "ui_settings_pane.rs"]
mod ui_settings_pane;
#[path = "ui_more_two.rs"]
mod ui_more_two;
#[path = "ui_media_swipe.rs"]
mod ui_media_swipe;
pub use ui_more_two::{MoreItem, MoreListRow, MORE_COLUMN_MAX_DP, MORE_PANE_W_DP};
#[cfg(test)]
#[path = "more_two_col_tests.rs"]
mod more_two_col_tests;
#[cfg(test)]
#[path = "desk_wide_tests.rs"]
mod desk_wide_tests;
#[cfg(test)]
#[path = "classic_layout_tests.rs"]
mod classic_layout_tests;
#[cfg(test)]
#[path = "classic_motion_tests.rs"]
mod classic_motion_tests;
pub use ui_settings_pane::SETTINGS_PANE_W_DP;
#[cfg(test)]
#[path = "settings_pane_tests.rs"]
mod settings_pane_tests;
#[cfg(test)]
#[path = "wide_lists_tests.rs"]
mod wide_lists_tests;
pub use ui_settings_wide::{CLASSIC_NAME_LINE_DP, SecBox, SetRowKind, SettingsWide, NAME_MAX_LINES, NOTE_MAX_LINES, QUALCOMM_ROW, WIDE_SECTIONS};
#[cfg(test)]
#[path = "desk_room_tests.rs"]
mod desk_room_tests;
#[cfg(test)]
#[path = "title_cols_tests.rs"]
mod title_cols_tests;
#[cfg(test)]
#[path = "title_wide_tests.rs"]
mod title_wide_tests;
#[path = "glass_parts.rs"]
pub mod glass_parts;
#[cfg(test)]
#[path = "glass_tests.rs"]
mod glass_tests;
#[path = "ui_header.rs"]
mod ui_header;
#[path = "ui_script.rs"]
pub mod ui_script;
pub use ui_header::header_words_key;
#[path = "ui_strip.rs"]
mod ui_strip;
#[path = "ui_more.rs"]
mod ui_more;
pub use ui_more::{desc_key, HubInfo, MoreRow, MoreRowInfo, DESC_LINE_DP as MORE_DESC_LINE_DP};
#[path = "ui_sources.rs"]
mod ui_sources;
pub use ui_sources::{FeedRowKey, SourceButton, SourceRow, SrcCell};
#[path = "ui_updates.rs"]
mod ui_updates;
pub use ui_updates::{ago_words, UpdButton, UpdCell, UpdGlyph, UpdRowParts};
#[path = "ui_chapter_card.rs"]
mod ui_chapter_card;
pub use ui_chapter_card::{CardButton, ChapterCard, WebtoonFooter, WebtoonFooterButton, WebtoonNextState};
#[path = "ui_pressed.rs"]
mod ui_pressed;
#[path = "big.rs"]
pub mod big;
pub use big::*;
#[path = "big_route.rs"]
mod big_route;
#[path = "big_parts.rs"]
pub mod big_parts;
#[path = "big_focus.rs"]
mod big_focus;
#[path = "big_nav.rs"]
pub mod big_nav;
#[cfg(test)]
#[path = "big_nav_tests.rs"]
mod big_nav_tests;
#[path = "big_input.rs"]
pub mod big_input;
#[path = "big_grid.rs"]
pub mod big_grid;
#[cfg(test)]
#[path = "big_grid_tests.rs"]
mod big_grid_tests;
#[path = "big_updates.rs"]
pub mod big_updates;
#[path = "big_browse.rs"]
pub mod big_browse;
#[path = "big_search.rs"]
pub mod big_search;
#[path = "big_keyboard.rs"]
pub mod big_keyboard;
#[path = "big_title.rs"]
pub mod big_title;
#[path = "big_menu.rs"]
pub mod big_menu;
#[cfg(test)]
#[path = "big_menu_tests.rs"]
mod big_menu_tests;
#[cfg(test)]
#[path = "big_search_tests.rs"]
mod big_search_tests;
#[path = "big_kept.rs"]
pub mod big_kept;
#[cfg(any(test, feature = "samples"))]
#[path = "big_kept_samples.rs"]
pub mod big_kept_samples;
#[cfg(test)]
#[path = "big_tracking_tests.rs"]
mod big_tracking_tests;
#[cfg(test)]
#[path = "big_kept_tests.rs"]
mod big_kept_tests;
#[cfg(test)]
#[path = "big_bs3_tests.rs"]
mod big_bs3_tests;

#[cfg(test)]
#[path = "big_site_error_tests.rs"]
mod big_site_error_tests;
#[path = "big_media.rs"]
pub mod big_media;
#[cfg(any(test, feature = "samples"))]
#[path = "big_samples.rs"]
pub mod big_samples;
#[cfg(test)]
#[path = "big_walk_tests.rs"]
mod big_walk_tests;
#[cfg(test)]
#[path = "big_tests.rs"]
mod big_tests;
#[cfg(test)]
#[path = "big_updates_tests.rs"]
mod big_updates_tests;
#[cfg(test)]
#[path = "big_title_tests.rs"]
mod big_title_tests;
#[cfg(test)]
#[path = "big_tabs_tests.rs"]
mod big_tabs_tests;
#[cfg(test)]
#[path = "big_review_tests.rs"]
mod big_review_tests;
#[path = "ui_modal.rs"]
mod ui_modal;
pub use ui_modal::ModalKind;
#[cfg(any(test, feature = "samples"))]
#[path = "modal_samples.rs"]
pub mod modal_samples;
pub use ui_select::{ChapterSelection, SelAction, LONG_PRESS_MS};

#[cfg(test)]
#[path = "select_tests.rs"]
mod select_tests;
#[cfg(test)]
#[path = "reader_sheet_tests.rs"]
mod reader_sheet_tests;
#[cfg(test)]
#[path = "title_page_tests.rs"]
mod title_page_tests;
#[cfg(test)]
#[path = "title_glass_tests.rs"]
mod title_glass_tests;
#[cfg(test)]
#[path = "settings_glass_tests.rs"]
mod settings_glass_tests;
#[cfg(test)]
#[path = "continue_tests.rs"]
mod continue_tests;
#[cfg(test)]
#[path = "history_tests.rs"]
mod history_tests;
#[cfg(test)]
#[path = "downloads_tests.rs"]
mod downloads_tests;
#[cfg(test)]
#[path = "choices_tests.rs"]
mod choices_tests;
#[cfg(test)]
#[path = "chapter_card_tests.rs"]
mod chapter_card_tests;
#[cfg(test)]
#[path = "pressed_tests.rs"]
mod pressed_tests;
#[cfg(test)]
#[path = "modal_tests.rs"]
mod modal_tests;
#[cfg(test)]
#[path = "motion_press_tests.rs"]
mod motion_press_tests;
#[cfg(test)]
#[path = "updates_group_tests.rs"]
mod updates_group_tests;
#[cfg(test)]
#[path = "browse_sources_tests.rs"]
mod browse_sources_tests;
#[cfg(test)]
#[path = "migrate_list_tests.rs"]
mod migrate_list_tests;
#[cfg(test)]
#[path = "tab_memory_tests.rs"]
mod tab_memory_tests;
#[cfg(test)]
#[cfg(test)]
#[path = "glide_tests.rs"]
mod glide_tests;
#[cfg(test)]
#[path = "fling_frames_tests.rs"]
mod fling_frames_tests;
#[cfg(test)]
#[path = "motion_120hz_tests.rs"]
mod motion_120hz_tests;
#[cfg(test)]
#[path = "other_side_tests.rs"]
mod other_side_tests;
#[cfg(test)]
#[path = "site_error_tests.rs"]
mod site_error_tests;
#[path = "site_error_fix_tests.rs"]
mod site_error_fix_tests;

#[cfg(test)]
#[path = "ext_tab_tests.rs"]
mod ext_tab_tests;
#[cfg(test)]
#[path = "ext_kind_tabs_tests.rs"]
mod ext_kind_tabs_tests;

#[cfg(test)]
#[path = "ui_scale_tests.rs"]
mod ui_scale_tests;
#[cfg(test)]
#[path = "auto_update_tests.rs"]
mod auto_update_tests;
#[cfg(test)]
#[path = "auto_backup_tests.rs"]
mod auto_backup_tests;

/// One frame of a list gliding after a flick: the speed falls by a share each moment, as on
/// Android, plus a little steady friction, so it comes to a clean stop instead of crawling a
/// pixel at a time for a second or two at the end.
pub fn glide_step(v: f32, dt: f32, density: f32) -> f32 {
    let decay = if v.abs() > 2400.0 * density { 1.35 } else { 1.65 };
    let slowed = v * (-decay * dt).exp();
    let friction = 90.0 * density * dt;
    if slowed.abs() <= friction { 0.0 } else { slowed - friction * slowed.signum() }
}

/// The iPhone glides as far as every other platform: a flick must carry the list the same
/// distance on both phones.
fn glide_distance(v: f32, dt: f32) -> f32 {
    v * dt
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod look_tests;
#[cfg(test)]
#[path = "bars_motion_tests.rs"]
mod bars_motion_tests;
#[cfg(test)]
#[path = "message_pill_tests.rs"]
mod message_pill_tests;
#[cfg(test)]
#[path = "desktop_glass_tests.rs"]
mod desktop_glass_tests;
#[cfg(test)]
#[path = "desktop_pages_tests.rs"]
mod desktop_pages_tests;

#[cfg(test)]
#[path = "setup_tests.rs"]
mod setup_tests;
#[cfg(test)]
#[path = "empty_page_tests.rs"]
mod empty_page_tests;
#[cfg(test)]
#[path = "setup_glass_tests.rs"]
mod setup_glass_tests;
#[cfg(test)]
#[path = "back_tests.rs"]
mod back_tests;
#[cfg(test)]
#[path = "hover_tests.rs"]
mod hover_tests;
#[cfg(test)]
#[path = "reader_hud_tests.rs"]
mod reader_hud_tests;
#[cfg(test)]
#[path = "secure_screen_tests.rs"]
mod secure_screen_tests;
#[cfg(test)]
#[path = "player_fullscreen_tests.rs"]
mod player_fullscreen_tests;
#[cfg(test)]
#[path = "file_tracks_tests.rs"]
mod file_tracks_tests;
#[cfg(test)]
#[path = "tracking_tests.rs"]
mod tracking_tests;
#[cfg(test)]
#[path = "tracking_settings_tests.rs"]
mod tracking_settings_tests;
#[cfg(test)]
#[path = "restore_signins_tests.rs"]
mod restore_signins_tests;
#[cfg(test)]
#[path = "tracking_hidden_tests.rs"]
mod tracking_hidden_tests;
#[cfg(test)]
#[path = "tracking_sheet_tests.rs"]
mod tracking_sheet_tests;
#[cfg(test)]
#[path = "tracking_search_tests.rs"]
mod tracking_search_tests;
#[cfg(test)]
#[path = "tracking_pages_tests.rs"]
mod tracking_pages_tests;
#[cfg(test)]
#[path = "sync_tests.rs"]
mod sync_tests;

/// The speed a list glides at after a finger lifts. `vel` is the finger's speed at the lift and
/// `prev` the glide it put its finger down on. Below Android's usual minimum fling speed (50 dp/s)
/// the lift adds nothing, and leaves the list still if a glide had been running. Only a real flick
/// (over `CARRY_MIN_DP`) adds 70% of the old glide, and only when the old glide was fast too and
/// both point the same way. A gentle drag after catching a glide never relaunches it.
pub(crate) fn fling_after(vel: f32, prev: f32, density: f32) -> f32 {
    // UIKit's lift velocity has no Android-style boost or accumulated flick carry.
    #[cfg(target_os = "ios")]
    {
        let _ = prev;
        if vel.abs() < MIN_FLING_DP * density { 0.0 } else { vel.clamp(-28000.0, 28000.0) }
    }
    #[cfg(not(target_os = "ios"))]
    {
        let mut v = vel * 1.15;
        if v.abs() < MIN_FLING_DP * density {
            return 0.0;
        }
        let real_flick = CARRY_MIN_DP * density;
        if v.abs() > real_flick && prev.abs() > real_flick && v * prev > 0.0 {
            v += prev * 0.70;
        }
        v.clamp(-28000.0, 28000.0)
    }
}

/// A lift must be at least this fast (dp/s) to carry the old glide's momentum.
pub const CARRY_MIN_DP: f32 = 100.0;
/// Android's usual minimum fling speed (dp/s).
pub const MIN_FLING_DP: f32 = 50.0;
/// The finger must have travelled this far (dp) over its last `LIFT_WINDOW_MS` for the lift to glide.
pub const LIFT_TRAVEL_DP: f32 = 6.0;
/// The window the lift looks back over: at least 60 ms of recent points, 100 ms at most.
pub const LIFT_WINDOW_MS: u64 = 100;

impl TouchTracker {
    pub(crate) fn push_recent(&mut self, y: f32, ms: u64) {
        let n = self.recent_n.min(16);
        if n == 16 {
            self.recent.copy_within(1.., 0);
            self.recent[15] = (y, ms);
        } else {
            self.recent[n] = (y, ms);
            self.recent_n = n + 1;
        }
    }

    /// How far the finger went from its oldest point within the last `window_ms`, to its latest.
    pub(crate) fn travel_in_window(&self, window_ms: u64) -> f32 {
        let n = self.recent_n.min(16);
        if n == 0 {
            return 0.0;
        }
        let (ly, lms) = self.recent[n - 1];
        let first = self.recent[..n].iter().find(|(_, ms)| lms.saturating_sub(*ms) <= window_ms).copied().unwrap_or(self.recent[n - 1]);
        (ly - first.0).abs()
    }
}

/// What the reader shows when a chapter's pages never came.
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterFailure {
    pub title: &'static str,
    pub detail: String,
    pub retry: bool,
}

/// A site's failure to hand over a chapter, in plain words: a network fault says what to do
/// about it and never shows a server's address; anything else keeps the site's own short answer.
pub fn chapter_failure_words(error: &str) -> String {
    let e = error.trim();
    let low = e.to_lowercase();
    if ui_site_error::is_unreachable(&low) {
        return "Couldn't reach this site. Check your connection, then try again.".into();
    }
    if let Some(rest) = e.strip_prefix("Failed to ") {
        return format!("Couldn't {rest}");
    }
    if e.is_empty() {
        return "No pages came back for it.".into();
    }
    format!("The site answered: {e}")
}
#[cfg(test)]
#[path = "tab_places_tests.rs"]
mod tab_places_tests;
#[cfg(test)]
#[path = "late_rows_tests.rs"]
mod late_rows_tests;
#[cfg(test)]
#[path = "updates_read_state_tests.rs"]
mod updates_read_state_tests;
#[cfg(test)]
#[path = "question_window_tests.rs"]
mod question_window_tests;
#[cfg(all(test, feature = "samples"))]
#[path = "screen_shape_tests.rs"]
mod screen_shape_tests;
#[cfg(test)]
#[path = "bar_clearance_tests.rs"]
mod bar_clearance_tests;

#[cfg(test)]
#[path = "list_refresh_tests.rs"]
mod list_refresh_tests;
#[cfg(test)]
#[path = "desk_shape_tests.rs"]
mod desk_shape_tests;
