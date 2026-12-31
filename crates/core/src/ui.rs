//! Complete 1:1 Mihon UI & Reader state machine for Holo Manga (`manga-reader-rs`).
//! Pure Rust and fully host-testable; emits `AppCmd` actions executed by the Android host.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use manga_draw::Rect;

use crate::holo_translate;

use crate::addons::{Addon, AddonsState, Feature, is_torrentio_source, torrentio_sources};
use crate::db::MangaDb;
use crate::model::{
    AppSettings, GlassQuality, Look, ThemeMode, Category, ChapterItem, ExtensionRepo, HistoryEntry, LOCAL_SOURCE_ID,
    LibraryDisplay, LibraryFilter, LibrarySort, MangaItem, MediaKind, MigrateSourceSummary, PageInfo,
    ReaderMode, RepoExtension, SourceInfo, UpdateEntry,
};
use crate::security::{self, VaultKey};


pub const VERTICAL_BAR_NONE: u8 = 0;
pub const VERTICAL_BAR_LEADING: u8 = 1;
pub const VERTICAL_BAR_TRAILING: u8 = 2;
/// Top clearance (dp) on iPhone Duo's vertical-bar edge so the upright navigation rail never
/// collides with Apple's vertical status bar (camera pill + clock + signal/battery gauge).
pub const DUO_STATUS_CLEAR_DP: f32 = 156.0;

#[path = "ui_types.rs"]
mod ui_types;
pub use ui_types::*;
pub(crate) use ui_types::{INDICATOR_STEP_S, STOP_NOT_TAP};
#[path = "ui_private_vault.rs"]
mod ui_private_vault;
#[path = "ui_repos.rs"]
mod ui_repos;
pub use ui_repos::repo_label;
pub use ui_sync::{
    cache_pool_label, cache_ttl_label, CACHE_POOL_MB_CHOICES, CACHE_TTL_DAYS_CHOICES,
};
#[path = "ui_deeplink.rs"]
mod ui_deeplink;
#[path = "ui_nav.rs"]
mod ui_nav;
#[path = "ui_sync_lib.rs"]
mod ui_sync_lib;
pub use ui_sync_lib::{LibrarySync, UpdatesRow};
#[path = "ui_layout.rs"]
mod ui_layout;
pub use ui_layout::GridMetrics;
#[path = "ui_settings_actions.rs"]
mod ui_settings_actions;
#[path = "ui_reader.rs"]
mod ui_reader;
pub use ui_reader::{
    chapter_failure_words, webtoon_by_tags_or_source, ChapterFailure, NextStripChapter, ReaderState,
};
pub(crate) use ui_reader::PAGE_REQUEST_TIMEOUT_MS;
pub use ui_choices::{airing_alert_label, AIRING_ALERT_MINS};
#[cfg(test)]
pub(crate) use ui_reader::{format_page_key, PAGE_PICTURE_RELOAD_INTERVAL_MS};
#[path = "ui_touch.rs"]
mod ui_touch;
pub use ui_touch::{glide_step, reader_glide_step, TouchTracker, CARRY_MIN_DP, LIFT_TRAVEL_DP, LIFT_WINDOW_MS, MIN_FLING_DP};
pub(crate) use ui_touch::fling_after;
#[cfg(test)]
pub(crate) use ui_touch::glide_distance;
#[path = "ui_tap.rs"]
mod ui_tap;
pub use ui_tap::{MigrateConfirmState, MigrationPreview};

#[path = "ui_update_errors.rs"]
mod ui_update_errors;
#[path = "ui_check_writes.rs"]
mod ui_check_writes;
pub use ui_check_writes::{library_list, read_library, save_check_answer, CheckAnswer, CheckSaved, LibraryRead, LibraryReadAsk};
#[path = "ui_bulk_migrate.rs"]
mod ui_bulk_migrate;
pub use ui_bulk_migrate::{
    title_match, BulkItem, BulkMigrate, BulkState, MigrateNsfwFilter, MigrateTargetRow,
    MigrateTargetsNext, MigrateTargetsState, BULK_MIGRATE_CONCURRENCY, BULK_ROW_H,
    BULK_SEARCH_CONCURRENCY, MIGRATE_TARGET_FILTER_H, MIGRATE_TARGET_QUICK_H, MIGRATE_TARGET_ROW_H,
    MIGRATE_TARGET_SEARCH_H, MIGRATE_TARGET_SEC_H,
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
#[path = "ui_third_party.rs"]
mod ui_third_party;
pub use ui_third_party::*;
#[cfg(test)]
#[path = "third_party_tests.rs"]
mod third_party_tests;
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
pub use ui_sync::{
    LanQrPhase, LanQrUiState, OfflineQrRects, OfflineQrRestorePhase, OfflineQrRestoreUiState,
    OfflineQrUiState,
};
#[path = "ui_ble.rs"]
mod ui_ble;
pub use ui_ble::{BleModalMode, BleNearbyPhase, BleNearbyRects, BleNearbyUiState, BleTransport};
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
/// The label over the card: its own box and the room under it (the shared label's).
pub const REPO_LABEL_H: f32 = glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP;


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
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// Heading for the day `ts_ms` falls on, seen from `now_ms`, both shifted by
/// the phone's UTC offset: Today, Tomorrow, weekday + date within a week ahead,
/// Yesterday, "3 days ago" within a week back, else a full date.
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
        0 => tr("Today").into(),
        -1 => tr("Tomorrow").into(),
        -7..=-2 => {
            let (_, m, dd) = civil_from_days(d);
            let wd = WEEKDAYS[(d + 3).rem_euclid(7) as usize];
            tr("{weekday}, {month} {day}")
                .replace("{weekday}", tr(wd))
                .replace("{month}", tr(MONTHS[(m - 1) as usize]))
                .replace("{day}", &dd.to_string())
        }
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
    /// Apple iPhone Duo (iOS 27.1+) vertical bar edge from `UITraitCollection.verticalBarEdge`:
    /// 0 = Unspecified, 1 = Leading (left edge), 2 = Trailing (right edge).
    pub vertical_bar_edge: u8,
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
    /// Extensions waiting to install automatically once their repo index loads after a confirmed deep link.
    pub pending_deeplink_installs: Vec<crate::deeplink::PendingDeepLinkInstall>,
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
    /// Active horizontal inertial fling `(source_id, vel_px_per_s)` for a Global/Migrate Search carousel.
    pub search_row_fling: Option<(i64, f32)>,

    // Migration state (1:1 Mihon Browse -> Migrate)
    pub migrate_source_id: i64,
    pub migrate_source_name: String,
    pub migrate_manga: Option<MangaItem>,
    pub migrate_query: String,
    /// Fallback alternate titles/synonyms from linked trackers for single-title migration.
    pub migrate_fallbacks: Vec<String>,
    /// Next fallback query index tried per source in single-title migration.
    pub migrate_source_fallback: HashMap<i64, usize>,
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
    /// Cached third-party metadata (loaded on demand when the user taps Info; Arc-shared for zero-clone 120Hz draws).
    pub detail_meta: Option<std::sync::Arc<holo_track::TitleMetadata>>,
    /// Key `(source_id, url)` of the title `detail_meta` belongs to (works even for Browse previews with `id == 0`).
    pub detail_meta_key: Option<(i64, String)>,
    pub detail_meta_loading: bool,
    pub detail_meta_ticket: u64,
    /// On-demand Title Info modal (multi-site ratings, details, characters, related, recommendations).
    pub title_info_modal: Option<crate::ui::TitleInfoModal>,
    /// Interactive swipe-down-to-dismiss state shared across all grabber bottom sheets.
    pub sheet_drag: SheetDrag,
    /// Opt-in weekly anime airing schedule state.
    pub airing_schedule: Option<Result<Vec<holo_track::AiringEntry>, String>>,
    /// Cached library-match IDs per airing entry, keyed by `(airing_ticket, anime_library_hash)`,
    /// avoiding O(N_airing * N_library) string similarity matching on every 120 Hz frame.
    pub airing_matches_cache: std::cell::RefCell<Option<(u64, Vec<Option<i64>>)>>,
    pub airing_fetched_at: i64,
    pub airing_ticket: u64,
    pub airing_loading: bool,
    /// Last airing alerts payload emitted via `AppCmd::SyncAiringAlerts` (deduplicates host IPC).
    pub last_airing_alerts: Option<Vec<AiringAlert>>,
    /// Opt-in Browse discovery chart state.
    pub discover: crate::ui::DiscoverState,

    // Active Reader state
    pub reader: Option<ReaderState>,
    pub player: Option<crate::player::PlayerState>,
    /// Video links by (source, episode url), reused for an hour when an episode is opened again.
    pub video_links: HashMap<(i64, String), crate::player::SavedLinks>,

    // Cover fetch dedupe & chapter downloads
    /// Covers asked for and not answered yet.
    pub requested_covers: HashSet<String>,
    /// In-flight covers started before a LAN peer was discovered; if their remote attempt fails,
    /// skip backoff and immediately retry against the newly available LAN peer.
    pub lan_retry_inflight_covers: HashSet<String>,
    /// Covers that failed: `key -> (failures, retry not before clock_ms)`.
    pub cover_failures: HashMap<String, (u32, u64)>,
    /// Per-host consecutive cover failures: `host -> (failures, cooldown_until clock_ms)`.
    pub cover_host_failures: HashMap<String, (u32, u64)>,
    /// Active cover request host lookup: `cover_key -> normalized host`.
    pub cover_key_hosts: HashMap<String, String>,
    /// Covers that arrived but had no place in the graphics store. Not asked for again until
    /// `cover_room_changed` (the page was touched, or the store grew).
    pub unplaced_covers: HashSet<String>,
    /// Bounded background prefetch queue for library covers (e.g. right after backup restore,
    /// extension installation, or solving a site's Cloudflare check) so off-screen covers are
    /// fetched and saved to persistent storage before sites block again.
    pub cover_prefetch_queue: VecDeque<(i64, String, String)>,
    /// Cover keys currently in flight from `cover_prefetch_queue`.
    pub cover_prefetch_inflight: HashSet<String>,
    /// Cover keys requested by an active screen (not purely background-prefetched).
    pub cover_wanted_visible: HashSet<String>,
    /// Restored library covers `(cover_key, thumbnail_url)` waiting for their source extension
    /// to finish installing/loading (`source_id -> items`), covering both Manga and Anime sides.
    pub(crate) pending_source_covers: HashMap<i64, Vec<(String, String)>>,
    /// Wall clock in ms, set by the host before each batch of work.
    pub clock_ms: u64,
    /// Library manga the last update left out because of the skip settings.
    pub lib_sync_skipped: usize,
    /// An automatic check is running; `true` inside means the anime side is still to come.
    pub auto_update: Option<bool>,
    /// True once the host has delivered the initial installed extension/source list.
    pub sources_loaded: bool,
    /// An automatic update was requested before `sources_loaded` became true and must run as soon as sources arrive.
    pub pending_auto_update: bool,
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
    /// Kept separately for Manga and Anime until the next check on that side starts.
    pub update_stopped: Option<(usize, usize)>,
    pub update_stopped_anime: Option<(usize, usize)>,
    /// The phone's offset from UTC in ms, for grouping updates by local day.
    pub tz_offset_ms: i64,
    /// Tracking: which list sites are signed in. Empty for people who never sign in.
    pub tracking: TrackingState,
    /// The running library update, if any.
    pub lib_sync: Option<LibrarySync>,
    /// Titles the last finished library update could not check, and why (tagged per side via `anime`).
    pub update_errors: Vec<UpdateError>,
    /// How many titles the last whole update was to check (for "Checked 199 of 389"), per side.
    pub update_run_total: usize,
    pub update_run_total_anime: usize,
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
    /// Cached fitted extension row subtitles keyed by `(meta_key, (row_idx, room_px_rounded))`.
    pub ext_sub_cache: (u64, HashMap<(usize, u32), String>),
    /// Cached Browse -> Sources row cells (avoids sorting/grouping all sources 20x per scroll frame).
    pub source_cells_cache: Option<(u64, std::sync::Arc<Vec<ui_sources::SrcCell>>)>,
    /// Precomputed O(1) index of Cloudflare-tagged packages and source IDs from `repo_extensions`.
    pub cf_repo_pkgs: HashSet<String>,
    pub cf_repo_source_ids: HashSet<i64>,
    pub cf_repo_indexed_len: usize,
    /// Monotonic generation bumped whenever `sources` reloads so sync only writes changed names.
    pub sources_gen: u64,
    pub sync_sources_persisted_gen: u64,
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
    /// Set when `maybe_auto_sync` is requested while another sync is in flight so queued edits
    /// are pushed immediately once the active request finishes.
    pub sync_rerun_after: bool,
    /// Wall-clock ms of the last auto-sync attempt (for foreground resume cooldown & live polling).
    pub sync_last_auto_ms: u64,
    /// Wall-clock ms of the last failed auto-sync (backs off polling while offline/unreachable).
    pub sync_last_err_ms: u64,
    /// Guard against infinite drain loops if the server rejects an outbox op without erroring.
    pub sync_drain_passes: u8,
    /// Foreground/background lifecycle gate for live sync polling & long-poll watcher.
    pub sync_foreground: bool,
    /// True once the connected server advertises `X-Holo-LongPoll: 1` / `"long_poll": true`.
    pub sync_long_poll: bool,
    /// True while a foreground `Job::WatchStart` long-poll stream is active (suppresses UI poll wakes).
    pub sync_watching: bool,
    /// Wall-clock ms of last user/sync activity (drives adaptive stateless polling `5s -> 15s -> 30s`).
    pub sync_last_change_ms: u64,
    /// Persistent cache pool + direct LAN cache peer live status (reported by host).
    pub cache_pool_used_bytes: u64,
    pub cache_pool_files: usize,
    pub lan_cache_key_set: bool,
    pub lan_cache_sharing: bool,
    pub lan_cache_listen_addr: String,
    pub lan_cache_peers: Vec<String>,
    pub lan_cache_hits_served: u64,
    pub lan_cache_bytes_served: u64,
    pub lan_cache_hits_reused: u64,
    pub lan_cache_bytes_reused: u64,
    /// Personal zero-knowledge E2EE server media cache (Disk / S3 / R2) + setup verification state.
    pub cloud_cache_ready: bool,
    pub cloud_cache_unsupported: bool,
    pub cloud_cache_backend: String,
    pub cloud_cache_via_lan: bool,
    pub cloud_cache_hits: u64,
    pub cloud_cache_uploads: u64,
    pub cloud_cache_bytes_fetched: u64,
    pub cloud_cache_bytes_uploaded: u64,
    pub hls_cache_active: bool,
    pub hls_cache_paused_cf_tunnel: bool,
    pub hls_cache_hits: u64,
    pub hls_cache_cached: u64,
    pub hls_cache_bytes_fetched: u64,
    pub sync_verified: bool,
    pub sync_verify_report: Option<holo_sync_client::SetupVerifyReport>,
    pub sync_auto_verified_key: String,
    pub server_cache_caps: holo_sync_client::CacheCapabilitiesWire,
    pub server_access_key_required: Option<bool>,
    pub server_episodes_remote: bool,
    /// Desktop only (non-App-Store): whether this build can host an embedded `holo-server`.
    pub can_host_server: bool,
    /// Live status of the embedded `holo-server` daemon (updated on events only).
    pub desktop_server: DesktopServerStatus,
    /// Local Wi-Fi QR pairing overlay state (when receiving library from phone/another device).
    pub lan_qr: Option<LanQrUiState>,
    /// Interactive crop overlay while saving a selected panel in the manga reader.
    pub reader_crop: Option<ReaderCropState>,
    /// Offline animated multi-QR fountain backup modal state.
    pub offline_qr: Option<OfflineQrUiState>,
    /// Offline QR restore progress / completion dialog state.
    pub offline_qr_restore: Option<OfflineQrRestoreUiState>,
    /// Destination picker shown after picking a `.tachibk` backup ("My library" vs "Private library").
    pub restore_dest: Option<RestoreDestDialog>,
    /// Secure Bluetooth Low Energy (BLE) Nearby Transfer modal state.
    pub ble_nearby: Option<BleNearbyUiState>,
    /// Include Private Vault entries in LAN QR transfer.
    pub lan_include_private: bool,
    /// Include DIY sync URL, passphrase and access key in LAN QR transfer.
    pub lan_include_sync: bool,
    /// Active outgoing LAN transfer in progress.
    pub lan_sending: bool,
    /// Source IDs imported over LAN waiting for repo index fetches so matching extensions auto-install.
    pub lan_pending_sources: Vec<i64>,
    /// Source IDs already reported as "Not in your repos" this session so sync never spams repeated toasts.
    pub sync_warned_missing_sources: HashSet<i64>,
    /// Exact drawn `(lang_chip, optional_sources_chip)` rects for `Screen::MigrateSearch` hit-testing.
    pub migrate_search_chips: Option<(Rect, Option<Rect>)>,
    /// Last measured minimum button widths (in dp) for extension rows: `[open, install, update, installing, removing]`.
    pub ext_btn_min_w_dp: [f32; 5],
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
    /// This platform supports both native `.apk` extensions and in-app `.js` / `.js.gz` extensions
    /// side-by-side (Android).
    pub hybrid_extensions: bool,
    pub browser_check: Option<ui_browser_check::BrowserCheck>,
    /// The open page of an extension's own settings (iPhone, where extensions run in the app).
    pub ext_settings: Option<ExtSettings>,
    /// The platform hands each video picture over to draw (as the computer does) instead of
    /// showing the video behind the app's window (set at start-up).
    pub video_as_pictures: bool,
    /// Display aspect dimensions `(w, h)` of the native hardware video overlay (`SurfaceView` /
    /// `AVSampleBufferDisplayLayer`) when `video_as_pictures == false`, used to position subtitles.
    pub hw_video_size: (u32, u32),
    /// Normalized `[x, y, w, h]` placement inside the fitted video rect for the cropped
    /// `SUBTITLE_FRAME` texture when rendering subtitles over a native hardware video overlay.
    pub sub_overlay_rect: Option<[f32; 4]>,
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
    /// Effective glass tier chosen by Auto GPU detection + runtime guard (`Full`, `Lite`, or `Fast`).
    pub auto_glass_tier: GlassQuality,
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
    pub private_bio_busy: bool,
    /// Android 16+ (API 36+): whether Live Updates / promoted ongoing notifications exist and are allowed.
    pub live_updates_supported: bool,
    pub live_updates_enabled: bool,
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
    /// Counts across all three media kinds (`[manga, anime, novel]`) in the open library.
    pub library_kind_counts: [usize; 3],
    /// Counts across all three media kinds (`[manga, anime, novel]`) in the private library.
    pub private_kind_counts: [usize; 3],
    /// Number of local novel files/folders discovered under the local folder.
    pub local_novel_count: usize,
    /// Active Light Novel chapter fetch / parsed document (ready for GPU Novel Reader).
    pub novel_chapter_loading: Option<String>,
    pub novel_chapter_doc: Option<crate::novel::NovelDocument>,
    pub novel_chapter_err: Option<String>,
    pub novel_reader: Option<ui_novel_reader::NovelReaderState>,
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
    /// Active horizontal inertial fling speed (px/s) for Modern's category chip strip.
    pub cat_scroll_vel: f32,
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
    pub installed_apk_versions: HashMap<String, i64>,
    pub installed_js_versions: HashMap<String, i64>,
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
            vertical_bar_edge: VERTICAL_BAR_NONE,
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
            pending_deeplink_installs: Vec::new(),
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
            search_row_fling: None,
            migrate_source_id: 0,
            migrate_selected: HashSet::new(),
            migrate_sources_selected: HashSet::new(),
            bulk: None,
            migrate_targets: None,
            migrate_source_name: String::new(),
            migrate_manga: None,
            migrate_query: String::new(),
            migrate_fallbacks: Vec::new(),
            migrate_source_fallback: HashMap::new(),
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
            detail_meta: None,
            detail_meta_key: None,
            detail_meta_loading: false,
            detail_meta_ticket: 0,
            title_info_modal: None,
            sheet_drag: SheetDrag::default(),
            airing_schedule: None,
            airing_matches_cache: std::cell::RefCell::new(None),
            airing_fetched_at: 0,
            airing_ticket: 0,
            airing_loading: false,
            last_airing_alerts: None,
            discover: crate::ui::DiscoverState::default(),
            reader: None,
            player: None,
            video_links: HashMap::new(),
            requested_covers: HashSet::new(),
            lan_retry_inflight_covers: HashSet::new(),
            cover_failures: HashMap::new(),
            cover_host_failures: HashMap::new(),
            cover_key_hosts: HashMap::new(),
            unplaced_covers: HashSet::new(),
            cover_prefetch_queue: VecDeque::new(),
            cover_prefetch_inflight: HashSet::new(),
            cover_wanted_visible: HashSet::new(),
            pending_source_covers: HashMap::new(),
            clock_ms: 0,
            lib_sync_skipped: 0,
            auto_update: None,
            sources_loaded: false,
            pending_auto_update: false,
            repo_remove_armed: None,
            lib_reload_ms: 0,
            check_writes_elsewhere: false,
            lib_read_out: false,
            lib_read_again: None,
            stopped_pending: HashSet::new(),
            update_stopped: None,
            update_stopped_anime: None,
            tz_offset_ms: 0,
            tracking: TrackingState::default(),
            lib_sync: None,
            update_errors: Vec::new(),
            update_run_total: 0,
            update_run_total_anime: 0,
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
            ext_sub_cache: (0, HashMap::new()),
            source_cells_cache: None,
            cf_repo_pkgs: HashSet::new(),
            cf_repo_source_ids: HashSet::new(),
            cf_repo_indexed_len: usize::MAX,
            sources_gen: 0,
            sync_sources_persisted_gen: 0,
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
            sync_rerun_after: false,
            sync_last_auto_ms: 0,
            sync_last_err_ms: 0,
            sync_drain_passes: 0,
            sync_foreground: true,
            sync_long_poll: false,
            sync_watching: false,
            sync_last_change_ms: 0,
            cache_pool_used_bytes: 0,
            cache_pool_files: 0,
            lan_cache_key_set: false,
            lan_cache_sharing: false,
            lan_cache_listen_addr: String::new(),
            lan_cache_peers: Vec::new(),
            lan_cache_hits_served: 0,
            lan_cache_bytes_served: 0,
            lan_cache_hits_reused: 0,
            lan_cache_bytes_reused: 0,
            cloud_cache_ready: false,
            cloud_cache_unsupported: false,
            cloud_cache_backend: "none".to_string(),
            cloud_cache_via_lan: false,
            cloud_cache_hits: 0,
            cloud_cache_uploads: 0,
            cloud_cache_bytes_fetched: 0,
            cloud_cache_bytes_uploaded: 0,
            hls_cache_active: false,
            hls_cache_paused_cf_tunnel: false,
            hls_cache_hits: 0,
            hls_cache_cached: 0,
            hls_cache_bytes_fetched: 0,
            sync_verified: false,
            sync_verify_report: None,
            sync_auto_verified_key: String::new(),
            server_cache_caps: holo_sync_client::CacheCapabilitiesWire::default(),
            server_access_key_required: None,
            server_episodes_remote: false,
            can_host_server: false,
            desktop_server: DesktopServerStatus::default(),
            lan_qr: None,
            reader_crop: None,
            offline_qr: None,
            offline_qr_restore: None,
            restore_dest: None,
            ble_nearby: None,
            lan_include_private: false,
            lan_include_sync: true,
            lan_sending: false,
            lan_pending_sources: Vec::new(),
            sync_warned_missing_sources: HashSet::new(),
            migrate_search_chips: None,
            ext_btn_min_w_dp: [0.0; 5],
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
            hybrid_extensions: false,
            browser_check: None,
            ext_settings: None,
            video_as_pictures: false,
            hw_video_size: (0, 0),
            sub_overlay_rect: None,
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
            auto_glass_tier: GlassQuality::Full,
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
            private_bio_busy: false,
            live_updates_supported: false,
            live_updates_enabled: false,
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
            library_kind_counts: [0; 3],
            private_kind_counts: [0; 3],
            local_novel_count: 0,
            novel_chapter_loading: None,
            novel_chapter_doc: None,
            novel_chapter_err: None,
            novel_reader: None,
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
            cat_scroll_vel: 0.0,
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
            installed_apk_versions: HashMap::new(),
            installed_js_versions: HashMap::new(),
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
        let dark = if self.screen == Screen::NovelReader {
            matches!(self.novel_theme(), NovelTheme::Dark | NovelTheme::Amoled)
        } else {
            self.dark()
        };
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
        self.refresh_local_novels();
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
        if self.settings.third_party_airing && self.settings.airing_alert_mins > 0 {
            self.sync_airing_alerts(db);
        }
    }

    pub fn resolve_source_info(&self, source_id: i64) -> Option<&SourceInfo> {
        if let Some(s) = self.sources.iter().find(|s| s.id == source_id) {
            return Some(s);
        }
        #[cfg(not(feature = "appstore"))]
        {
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
        #[cfg(feature = "appstore")]
        {
            None
        }
    }

    pub fn has_installed_source(&self, source_id: i64) -> bool {
        source_id == LOCAL_SOURCE_ID || source_id == crate::model::LOCAL_NOVEL_SOURCE_ID || self.resolve_source_info(source_id).is_some()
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
        if source_id == LOCAL_SOURCE_ID || source_id == crate::model::LOCAL_NOVEL_SOURCE_ID || self.resolve_source_info(source_id).is_some() {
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
        if source_id == LOCAL_SOURCE_ID || source_id == crate::model::LOCAL_NOVEL_SOURCE_ID {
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

    fn cover_url_host(url: &str) -> String {
        url.split_once("://")
            .map(|(_, r)| r)
            .unwrap_or(url)
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    }

    pub fn request_cover_if_needed(&mut self, source_id: i64, cover_key: &str, url: &str) {
        if url.is_empty() || self.unplaced_covers.contains(cover_key) {
            return;
        }
        if self.requested_covers.contains(cover_key) {
            // Promote an in-flight background prefetch so its arrival uploads to the GPU atlas.
            self.cover_wanted_visible.insert(cover_key.to_string());
            return;
        }
        if self.cover_failures.get(cover_key).is_some_and(|&(_, retry_at)| self.clock_ms < retry_at) {
            return;
        }
        let host = Self::cover_url_host(url);
        if !host.is_empty()
            && self.cover_host_failures.get(&host).is_some_and(|&(fails, retry_at)| fails >= 2 && self.clock_ms < retry_at)
        {
            return;
        }
        self.requested_covers.insert(cover_key.to_string());
        self.cover_wanted_visible.insert(cover_key.to_string());
        if !host.is_empty() {
            self.cover_key_hosts.insert(cover_key.to_string(), host);
        }
        self.cmds.push(AppCmd::FetchCoverImage {
            source_id,
            cover_key: cover_key.to_string(),
            url: url.to_string(),
            prefetch_only: false,
        });
    }

    /// True when a cover key is only an off-screen background prefetch (already saved to disk by
    /// the host) and does not need GPU atlas upload or a UI redraw on arrival.
    pub fn is_cover_prefetch_only(&self, cover_key: &str) -> bool {
        self.cover_prefetch_inflight.contains(cover_key) && !self.cover_wanted_visible.contains(cover_key)
    }

    /// A cover answer came back. Either way it is no longer in flight, so a
    /// cover later pushed out of the image atlas is simply asked for again
    /// (the host keeps a copy on disk). A failure waits 30 s, doubling up to 10 min.
    /// After 3 consecutive failures on the same host, cool down that host for 10 min.
    pub fn on_cover_result(&mut self, cover_key: &str, ok: bool) {
        self.requested_covers.remove(cover_key);
        self.cover_prefetch_inflight.remove(cover_key);
        self.cover_wanted_visible.remove(cover_key);
        let host = self.cover_key_hosts.remove(cover_key);
        if ok {
            self.lan_retry_inflight_covers.remove(cover_key);
            self.cover_failures.remove(cover_key);
            if let Some(h) = host {
                self.cover_host_failures.remove(&h);
            }
        } else if self.lan_retry_inflight_covers.remove(cover_key) {
            self.needs_redraw = true;
        } else {
            let fails = self.cover_failures.get(cover_key).map_or(0, |f| f.0) + 1;
            let wait = (30_000u64 << (fails - 1).min(5)).min(600_000);
            self.cover_failures.insert(cover_key.to_string(), (fails, self.clock_ms + wait));
            if let Some(h) = host {
                let hf = self.cover_host_failures.get(&h).map_or(0, |f| f.0) + 1;
                let h_wait = if hf >= 2 { 600_000 } else { 0 };
                self.cover_host_failures.insert(h, (hf, self.clock_ms + h_wait));
            }
        }
        self.pump_cover_prefetch();
    }

    /// A cover came back but the graphics store has no place for it: it is no longer in flight,
    /// and the page does not ask again until there may be room.
    pub fn on_cover_unplaced(&mut self, cover_key: &str) {
        self.requested_covers.remove(cover_key);
        self.cover_prefetch_inflight.remove(cover_key);
        self.cover_wanted_visible.remove(cover_key);
        self.unplaced_covers.insert(cover_key.to_string());
        self.pump_cover_prefetch();
    }

    /// The page moved, or the store grew: covers that had no room may be asked for again.
    pub fn cover_room_changed(&mut self) {
        self.unplaced_covers.clear();
    }

    /// Clears backoff state after events that can unblock cover fetches (backup restore,
    /// extension installation, solving Cloudflare in WebView, or clearing cache).
    pub fn clear_cover_failures(&mut self) {
        if !self.cover_failures.is_empty() || !self.unplaced_covers.is_empty() || !self.cover_host_failures.is_empty() {
            self.cover_failures.clear();
            self.cover_host_failures.clear();
            self.unplaced_covers.clear();
            self.needs_redraw = true;
        }
    }

    /// Clears cover failure backoff only for the specified source IDs so unrelated blocked or
    /// 410 cover hosts do not retry repeatedly when another source loads or clears Cloudflare.
    pub fn clear_cover_failures_for_sources(&mut self, source_ids: &HashSet<i64>) {
        if source_ids.is_empty() {
            return;
        }
        let matches = |k: &str| {
            k.strip_prefix("cov:")
                .and_then(|rest| rest.split_once(':'))
                .and_then(|(id, _)| id.parse::<i64>().ok())
                .is_some_and(|id| source_ids.contains(&id))
        };
        let before = self.cover_failures.len() + self.unplaced_covers.len();
        self.cover_failures.retain(|k, _| !matches(k));
        self.unplaced_covers.retain(|k| !matches(k));
        if self.cover_failures.len() + self.unplaced_covers.len() != before {
            self.needs_redraw = true;
        }
    }

    /// Queues bounded background cover fetches for library titles so covers persist on disk
    /// even before the user scrolls through the entire library.
    pub fn queue_library_cover_prefetch(&mut self, db: Option<&MangaDb>, only_sources: Option<&HashSet<i64>>) {
        let mut items: Vec<(i64, String, String)> = Vec::new();
        if let Some(db) = db {
            for kind in [0, 1, 2] {
                for m in db.list_library(None, "", kind).unwrap_or_default() {
                    if !m.thumbnail_url.is_empty() {
                        items.push((m.source_id, m.cover_key(), m.thumbnail_url));
                    }
                }
            }
            if self.private_unlocked {
                for kind in [0, 1, 2] {
                    for m in db.list_private_library("", kind).unwrap_or_default() {
                        if !m.thumbnail_url.is_empty() {
                            items.push((m.source_id, m.cover_key(), m.thumbnail_url));
                        }
                    }
                }
            }
        } else {
            for m in &self.library {
                if !m.thumbnail_url.is_empty() {
                    items.push((m.source_id, m.cover_key(), m.thumbnail_url.clone()));
                }
            }
            if self.private_unlocked {
                for m in &self.private_library {
                    if !m.thumbnail_url.is_empty() {
                        items.push((m.source_id, m.cover_key(), m.thumbnail_url.clone()));
                    }
                }
            }
        }
        let mut queued: HashSet<String> = self.cover_prefetch_queue.iter().map(|(_, k, _)| k.clone()).collect();
        for (sid, key, url) in items {
            if let Some(filter) = only_sources
                && !filter.contains(&sid)
            {
                continue;
            }
            if self.requested_covers.contains(&key)
                || self.cover_prefetch_inflight.contains(&key)
                || !queued.insert(key.clone())
            {
                continue;
            }
            self.cover_prefetch_queue.push_back((sid, key, url));
        }
        self.pump_cover_prefetch();
    }

    /// Retries failed or source-matching library covers right after a WebView / Cloudflare solve
    /// while fresh clearance cookies are in the jar.
    pub(crate) fn retry_library_covers_after_webview(&mut self, site_url: Option<&str>) {
        let had_failures = !self.cover_failures.is_empty();
        let failed_keys: HashSet<String> = self.cover_failures.keys().cloned().collect();
        let mut target_sources: HashSet<i64> = HashSet::new();
        if let Some(src) = self.active_source.as_ref() {
            target_sources.insert(src.id);
        }
        if let Some(m) = self.detail_manga.as_ref() {
            target_sources.insert(m.source_id);
        }
        if let Some(url) = site_url {
            let host = url
                .split_once("://")
                .map(|(_, r)| r)
                .unwrap_or(url)
                .split(['/', '?', '#'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if !host.is_empty() {
                for s in &self.sources {
                    let sh = s
                        .base_url
                        .split_once("://")
                        .map(|(_, r)| r)
                        .unwrap_or(&s.base_url)
                        .split(['/', '?', '#'])
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if !sh.is_empty() && (sh == host || host.ends_with(&format!(".{sh}")) || sh.ends_with(&format!(".{host}"))) {
                        target_sources.insert(s.id);
                    }
                }
            }
        }
        if site_url.is_some() && !target_sources.is_empty() {
            self.clear_cover_failures_for_sources(&target_sources);
            if let Some(u) = site_url {
                let h = Self::cover_url_host(u);
                if !h.is_empty() {
                    self.cover_host_failures.retain(|k, _| k != &h && !k.ends_with(&format!(".{h}")) && !h.ends_with(&format!(".{k}")));
                }
            }
        } else {
            self.clear_cover_failures();
        }
        if !had_failures && target_sources.is_empty() {
            return;
        }
        let mut queued: HashSet<String> = self.cover_prefetch_queue.iter().map(|(_, k, _)| k.clone()).collect();
        let mut to_add: Vec<(i64, String, String)> = Vec::new();
        for m in self.library.iter().chain(self.private_library.iter().filter(|_| self.private_unlocked)) {
            if m.thumbnail_url.is_empty() {
                continue;
            }
            let key = m.cover_key();
            if (failed_keys.contains(&key) || target_sources.contains(&m.source_id))
                && !self.requested_covers.contains(&key)
                && !self.cover_prefetch_inflight.contains(&key)
                && queued.insert(key.clone())
            {
                to_add.push((m.source_id, key, m.thumbnail_url.clone()));
            }
        }
        for sid in &target_sources {
            if let Some(pending) = self.pending_source_covers.get(sid) {
                for (key, url) in pending {
                    if !self.requested_covers.contains(key)
                        && !self.cover_prefetch_inflight.contains(key)
                        && queued.insert(key.clone())
                    {
                        to_add.push((*sid, key.clone(), url.clone()));
                    }
                }
            }
        }
        for item in to_add {
            self.cover_prefetch_queue.push_back(item);
        }
        self.pump_cover_prefetch();
    }

    /// Keeps up to 2 background library cover prefetches in flight (paused during active scrolls)
    /// so covers persist to disk without flooding CPU, network, or Cloudflare-protected hosts.
    pub fn pump_cover_prefetch(&mut self) {
        const MAX_PREFETCH_INFLIGHT: usize = 2;
        if self.needs_scroll_frame() {
            return;
        }
        while self.cover_prefetch_inflight.len() < MAX_PREFETCH_INFLIGHT {
            let Some((source_id, cover_key, url)) = self.cover_prefetch_queue.pop_front() else {
                break;
            };
            if url.is_empty() || self.requested_covers.contains(&cover_key) {
                continue;
            }
            if self.cover_failures.get(&cover_key).is_some_and(|&(_, retry_at)| self.clock_ms < retry_at) {
                continue;
            }
            let host = Self::cover_url_host(&url);
            if !host.is_empty()
                && self.cover_host_failures.get(&host).is_some_and(|&(fails, retry_at)| fails >= 2 && self.clock_ms < retry_at)
            {
                continue;
            }
            self.requested_covers.insert(cover_key.clone());
            self.cover_prefetch_inflight.insert(cover_key.clone());
            if !host.is_empty() {
                self.cover_key_hosts.insert(cover_key.clone(), host);
            }
            self.cmds.push(AppCmd::FetchCoverImage { source_id, cover_key, url, prefetch_only: true });
        }
    }

    pub fn set_local_dir(&mut self, path: String, db: &MangaDb) {
        self.settings.local_dir = path;
        let _ = db.save_settings(&self.settings);
        self.toast(self.tr("Local manga folder updated"));
        self.add_local_source();
        self.refresh_local_novels();
    }

    pub fn refresh_local_novels(&mut self) {
        let dir = self.settings.local_dir.trim();
        if dir.is_empty() || dir.starts_with("content://") {
            self.local_novel_count = 0;
            self.sources.retain(|s| s.id != crate::model::LOCAL_NOVEL_SOURCE_ID);
            return;
        }
        let count = crate::novel::scan_local_novels(std::path::Path::new(dir)).len();
        self.local_novel_count = count;
        if count > 0 {
            self.add_local_novel_source();
        } else {
            self.sources.retain(|s| s.id != crate::model::LOCAL_NOVEL_SOURCE_ID);
        }
    }

    /// The installed extensions' sources, with the local folder's in front when one is chosen.
    pub fn on_sources_loaded(&mut self, list: Vec<SourceInfo>) {
        self.sources_loaded = true;
        self.sources_gen = self.sources_gen.wrapping_add(1);
        let prev_ids: HashSet<i64> = self.sources.iter().map(|s| s.id).collect();
        // The add-on's sources are ours to add, only while it is here: never taken from the host's list.
        self.sources = list
            .into_iter()
            .filter(|s| s.id != LOCAL_SOURCE_ID && s.id != crate::model::LOCAL_NOVEL_SOURCE_ID && !is_torrentio_source(s.id))
            .collect();
        if self.torrentio_ready {
            self.sources.extend(torrentio_sources());
        }
        if !self.settings.local_dir.is_empty() {
            self.add_local_source();
            self.refresh_local_novels();
        }
        self.sync_installed_flags();
        let newly_loaded: HashSet<i64> = self
            .sources
            .iter()
            .map(|s| s.id)
            .filter(|id| !prev_ids.contains(id))
            .collect();
        if !newly_loaded.is_empty() {
            self.clear_cover_failures_for_sources(&newly_loaded);
            let mut queued: HashSet<String> = self.cover_prefetch_queue.iter().map(|(_, k, _)| k.clone()).collect();
            for sid in &newly_loaded {
                if let Some(items) = self.pending_source_covers.remove(sid) {
                    for (key, url) in items {
                        if !self.requested_covers.contains(&key)
                            && !self.cover_prefetch_inflight.contains(&key)
                            && queued.insert(key.clone())
                        {
                            self.cover_prefetch_queue.push_back((*sid, key, url));
                        }
                    }
                }
            }
            self.queue_library_cover_prefetch(None, Some(&newly_loaded));
            self.needs_redraw = true;
        }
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

    /// Handles a loaded Light Novel chapter (local EPUB/TXT or online LNReader JS plugin).
    pub fn on_novel_chapter_loaded(
        &mut self,
        source_id: i64,
        chapter_url: String,
        doc: Option<crate::novel::NovelDocument>,
        error: Option<String>,
    ) {
        if self.novel_chapter_loading.as_deref() == Some(chapter_url.as_str()) {
            self.novel_chapter_loading = None;
        }
        let err = error.filter(|s| !s.trim().is_empty());
        if let Some(d) = doc.clone() {
            self.novel_chapter_doc = Some(d);
            self.novel_chapter_err = None;
        } else {
            self.novel_chapter_doc = None;
            self.novel_chapter_err = err.clone().or_else(|| Some("Couldn't load chapter".into()));
        }
        self.on_novel_chapter_doc(source_id, &chapter_url, doc, err);
        self.needs_redraw = true;
    }

    pub fn add_local_novel_source(&mut self) {
        let id = crate::model::LOCAL_NOVEL_SOURCE_ID;
        if !self.sources.iter().any(|s| s.id == id) {
            self.sources.insert(
                0,
                SourceInfo {
                    id,
                    name: "Local novels".into(),
                    lang: "local".into(),
                    pkg_name: "local.novel".into(),
                    supports_latest: false,
                    is_nsfw: false,
                    is_local: true,
                    base_url: String::new(),
                    kind: MediaKind::Novel.as_i32(),
                    configurable: false,
                },
            );
        }
    }

    /// Handles a reply from the shared background `DbWorker`.
    pub fn on_db_reply(&mut self, reply: crate::db_worker::DbReply, db: &MangaDb) {
        match reply {
            crate::db_worker::DbReply::CheckSaved(s) => self.on_check_saved(s, db),
            crate::db_worker::DbReply::LibraryRead(r) => self.on_library_read(r),
        }
    }

    /// Handles a repo index fetch result uniformly across platforms.
    pub fn on_repo_result(&mut self, url: &str, result: Result<Vec<RepoExtension>, String>, db: &MangaDb) {
        match result {
            Ok(list) => {
                self.on_repo_list_loaded(url, list, db, Self::repo_now());
                self.remember_repo_sides(db);
                self.save_settings_if_changed(db);
                self.on_setup_repo_loaded(url, None);
            }
            Err(err) => {
                if err == REPO_INCOMPATIBLE_MARKER {
                    self.on_repo_incompatible(url, Some(db));
                } else {
                    self.on_setup_repo_loaded(url, Some(err.clone()));
                    let message = self.tr("Repo error: {error}").replace("{error}", &err);
                    self.toast(message);
                }
            }
        }
    }

    /// Dispatches a translation worker event into `AppState`.
    #[cfg(feature = "translate")]
    pub fn on_translate_event(&mut self, ev: holo_translate::worker::Event, db: &MangaDb) {
        use holo_translate::worker::Event;
        match ev {
            Event::Progress { chapter_id, done, total } => self.on_chapter_translate_progress(chapter_id, done, total),
            Event::Translated { chapter_id, error, translated } => self.on_chapter_translated(chapter_id, error, translated, db),
            Event::Log { chapter_id, line } => self.on_chapter_translate_log(chapter_id, line, db),
            Event::Checked { ok, message } => self.on_translate_checked(ok, message, db),
            Event::Models { models } => self.on_translate_models(models),
            Event::Pack { installed, key_set } => self.on_translate_pack(installed, key_set),
        }
    }
}

#[cfg(test)]
#[path = "ui_core_tests.rs"]
mod tests;

#[cfg(test)]
use crate::model::repo_base;

pub use crate::model::deduplicate_chapters;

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
pub use ui_player::{BED_UNLOCK_HOLD_MS, ClipPillRects, ONE_HAND_PALM_DP, OneHandFocus, OneHandRects};
pub use ui_reader_sheet::{CropBarRects, CropHandle, ReaderCropState, SheetRow};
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
#[path = "ui_novel_reader.rs"]
pub mod ui_novel_reader;
pub use ui_novel_reader::{
    LaidBlock, LaidBlockKind, LaidLine, LaidSpan, LaidTableCell, LaidTableRow, NovelHudBot,
    NovelHudTop, NovelLayout, NovelLayoutKey, NovelPage, NovelPalette, NovelReaderState,
    NovelSelPill, NovelSelection, NovelSheetControl, NovelTextMetrics, NovelTheme,
};
pub use ui_modal::{ModalKind, SheetDrag};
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
#[path = "novel_reader_tests.rs"]
mod novel_reader_tests;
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
#[cfg(test)]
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
