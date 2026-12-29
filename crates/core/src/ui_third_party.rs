//! Optional third-party API & tracker-import state, layout, and actions:
//! - #2 Import from tracker (`Screen::TrackingImport`)
//! - #3 Anime airing calendar & next-episode countdowns (`Screen::AiringSchedule`, opt-in)
//! - #4 Title Detail enrichment: banner, rating, status, relations & recommendations (opt-in)
//! - #5 Browse discovery charts: Trending, Seasonal, Top Rated (`Screen::Discover`, opt-in)
//!
//! When the three opt-in switches (`third_party_metadata`, `third_party_airing`,
//! `third_party_discovery`) are off, zero third-party API requests are emitted and main screens
//! stay untouched.

use super::glass_parts as gp;
use super::ui_bulk_migrate::{normalise, title_match};
use super::ui_tracking::{media_of, tracker_name_or_empty};
use super::*;
use holo_track::extras::{self, AiringEntry, DiscoverItem, DiscoverKind, RemoteListItem, TitleMetadata};
use holo_track::{Job, Media, Status, trackers};

/// Metadata cache TTL: 24 hours for active/releasing titles, 7 days for finished/cancelled titles.
const TITLE_META_TTL_MS: i64 = 24 * 60 * 60 * 1000;
const TITLE_META_FINISHED_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Airing schedule cache TTL: 30 minutes in ms.
const AIRING_TTL_MS: i64 = 30 * 60 * 1000;
/// Discover page-1 cache TTL: 2 hours in ms.
const DISCOVER_TTL_MS: i64 = 2 * 60 * 60 * 1000;

fn title_meta_fresh(meta: &TitleMetadata, now_ms: i64) -> bool {
    if !meta.scores_complete {
        return false;
    }
    let ttl = if meta.status == "Finished" || meta.status == "Cancelled" {
        TITLE_META_FINISHED_TTL_MS
    } else {
        TITLE_META_TTL_MS
    };
    now_ms.saturating_sub(meta.fetched_at) < ttl
}

fn title_meta_cache_key(media: u8, title: &str) -> Option<String> {
    let cleaned = extras::clean_search_title(title);
    let norm = normalise(if cleaned.is_empty() { title } else { &cleaned });
    if norm.is_empty() {
        return None;
    }
    Some(format!("meta:{media}:{norm}"))
}

fn discover_cache_key(kind: DiscoverKind, media: Media, now_ms: i64) -> String {
    let m = match media {
        Media::Anime => "anime",
        Media::Novel => "novel",
        Media::Manga => "manga",
    };
    let k = match kind {
        DiscoverKind::Trending => "trending",
        DiscoverKind::Seasonal => "seasonal",
        DiscoverKind::Popular => "popular",
        DiscoverKind::TopRated => "top",
    };
    if kind == DiscoverKind::Seasonal && media == Media::Anime {
        let (s, y) = extras::current_anime_season(now_ms);
        format!("discover:{m}:{k}:{s}:{y}")
    } else {
        format!("discover:{m}:{k}")
    }
}

/// Filter for the Import from tracker page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ImportFilter {
    #[default]
    NotInLibrary,
    All,
    Reading,
    Planned,
}

impl ImportFilter {
    pub fn next(self) -> Self {
        match self {
            ImportFilter::NotInLibrary => ImportFilter::All,
            ImportFilter::All => ImportFilter::Reading,
            ImportFilter::Reading => ImportFilter::Planned,
            ImportFilter::Planned => ImportFilter::NotInLibrary,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ImportFilter::NotInLibrary => "Not in library",
            ImportFilter::All => "All",
            ImportFilter::Reading => "Reading",
            ImportFilter::Planned => "Plan to read",
        }
    }
}

/// State of `Screen::TrackingImport` (Settings -> Tracking -> Import from tracker).
#[derive(Clone, Debug)]
pub struct TrackerImportState {
    pub tracker: i32,
    pub media: Media,
    pub filter: ImportFilter,
    pub ticket: u64,
    pub loading: bool,
    pub error: Option<String>,
    pub items: Vec<RemoteListItem>,
    /// Indices into `items` currently displayed (after applying `filter`), paired with matched local `manga_id` if already in library.
    pub shown: Vec<(usize, Option<i64>)>,
}

/// One row of `Screen::AiringSchedule`: a day heading or an airing anime entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiringRow {
    Header(String),
    Item { idx: usize, in_library: Option<i64> },
}

/// One laid-out cell on `Screen::AiringSchedule` (matching `UpdCell` geometry on Updates).
#[derive(Clone, Debug, PartialEq)]
pub struct AiringCell {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub row: AiringRow,
}

/// On-demand Title Info modal state (multi-site ratings, details, characters, related, recommendations).
#[derive(Clone, Debug, Default)]
pub struct TitleInfoModal {
    pub source_id: i64,
    pub manga_url: String,
    pub manga_id: i64,
    pub media: u8,
    pub title: String,
    pub cover_key: String,
    pub local_cover_url: String,
    pub scroll_y: f32,
    pub max_scroll: f32,
    pub scroll_vel: f32,
    pub score_scroll: f32,
    pub char_scroll: f32,
    pub rel_scroll: f32,
    pub rec_scroll: f32,
    pub score_vel: f32,
    pub char_vel: f32,
    pub rel_vel: f32,
    pub rec_vel: f32,
    /// Horizontal carousel drag state inside modal:
    /// 0=none, 1=char cand, 2=rel cand, 3=rec cand, 4=score cand,
    /// 11=char active, 12=rel active, 13=rec active, 14=score active, 15=vertical.
    pub carousel_drag: u8,
    pub desc_expanded: bool,
    pub error: Option<String>,
    pub not_found: bool,
    /// Screen-space (post-scroll) rects recorded during draw for exact tap & horizontal drag hit testing.
    pub score_rect: Option<Rect>,
    /// Screen-space hit rects for each visible rating circle (Modern) or tile (Classic), paired with its index in `meta.scores`.
    pub score_hits: Vec<(Rect, usize)>,
    pub char_rect: Option<Rect>,
    pub rel_rect: Option<Rect>,
    pub rec_rect: Option<Rect>,
    pub desc_rect: Option<Rect>,
    pub retry_rect: Option<Rect>,
}

/// Chrome geometry of the open Title Info modal (bottom sheet on phone, centered dialog on wide/desktop).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleInfoFrame {
    pub panel: Rect,
    pub bar: Option<gp::SheetBar>,
    pub head: Rect,
    pub close: Rect,
    pub refresh: Rect,
    pub body: Rect,
    pub hung: bool,
}

/// State of `Screen::Discover` (Browse -> Discover).
#[derive(Clone, Debug)]
pub struct DiscoverState {
    pub kind: DiscoverKind,
    pub media: Media,
    pub page: u32,
    pub has_more: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub ticket: u64,
    /// Cooldown deadline (ms) after a failed pagination fetch so scrolling near the bottom
    /// never hammers AniList on every scroll frame.
    pub retry_after_ms: u64,
    pub items: Vec<DiscoverItem>,
}

impl Default for DiscoverState {
    fn default() -> Self {
        Self {
            kind: DiscoverKind::Trending,
            media: Media::Manga,
            page: 0,
            has_more: false,
            loading: false,
            error: None,
            ticket: 0,
            retry_after_ms: 0,
            items: Vec::new(),
        }
    }
}

/// Carousel layout constants inside the Title Info modal.
pub const MODAL_SCORE_SLOT_W_DP: f32 = 84.0;
pub const MODAL_SCORE_GAP_DP: f32 = 8.0;
pub const MODAL_SCORE_PAD_X_DP: f32 = 12.0;

pub const MODAL_CHAR_CARD_W_DP: f32 = 100.0;
pub const MODAL_CHAR_IMG_H_DP: f32 = 126.0;
pub const MODAL_CHAR_GAP_DP: f32 = 12.0;
pub const MODAL_CHAR_TEXT_H_DP: f32 = 48.0;

pub const DETAIL_CAROUSEL_CARD_W_DP: f32 = 100.0;
pub const DETAIL_CAROUSEL_COVER_H_DP: f32 = 140.0;
pub const DETAIL_CAROUSEL_GAP_DP: f32 = 12.0;
pub const DETAIL_CAROUSEL_TEXT_H_DP: f32 = 48.0;
pub const DETAIL_CAROUSEL_TOTAL_H_DP: f32 = gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP + DETAIL_CAROUSEL_COVER_H_DP + DETAIL_CAROUSEL_TEXT_H_DP;

/// Row heights on `Screen::AiringSchedule` (matching Updates' glass & classic heights).
pub const AIRING_ROW_H_DP: f32 = gp::THUMB_ROW_DP;
pub const AIRING_DESK_ROW_H_DP: f32 = 74.0;
pub const AIRING_CLASSIC_ROW_H_DP: f32 = 68.0;
pub const AIRING_HDR_H_DP: f32 = 36.0;

impl AppState {
    // =========================================================================
    // #2: Import from tracker (`Screen::TrackingImport`)
    // =========================================================================

    /// Signed-in cloud trackers that support pulling the user's remote list.
    pub fn import_trackers(&self) -> Vec<i32> {
        trackers::known()
            .iter()
            .copied()
            .filter(|id| extras::supports_list_import(*id))
            .filter(|id| self.tracking.accounts.iter().any(|a| a.tracker == *id && !a.expired))
            .collect()
    }

    pub fn open_tracking_import(&mut self, db: &MangaDb) {
        let sites = self.import_trackers();
        let Some(&tracker) = sites.first() else { return };
        let media = if self.kind() == 1 && trackers::tracker(tracker).is_some_and(|t| t.media.contains(&Media::Anime)) {
            Media::Anime
        } else {
            Media::Manga
        };
        self.tracking.import = Some(TrackerImportState {
            tracker,
            media,
            filter: ImportFilter::NotInLibrary,
            ticket: 0,
            loading: false,
            error: None,
            items: Vec::new(),
            shown: Vec::new(),
        });
        self.push_screen(Screen::TrackingImport);
        self.import_fetch(db);
    }

    pub(crate) fn import_fetch(&mut self, _db: &MangaDb) {
        self.tracking.ticket += 1;
        let ticket = self.tracking.ticket;
        let Some(imp) = self.tracking.import.as_mut() else { return };
        imp.ticket = ticket;
        imp.loading = true;
        imp.error = None;
        imp.items.clear();
        imp.shown.clear();
        let (tracker, media) = (imp.tracker, imp.media);
        self.cmds.push(AppCmd::Tracking(Job::FetchUserList { tracker, media, ticket }));
        self.tracking_page_dirty();
    }

    pub(crate) fn import_flip_site(&mut self, db: &MangaDb) {
        let sites = self.import_trackers();
        if sites.len() <= 1 {
            return;
        }
        let Some(imp) = self.tracking.import.as_mut() else { return };
        let at = sites.iter().position(|t| *t == imp.tracker).unwrap_or(0);
        let next = sites[(at + 1) % sites.len()];
        imp.tracker = next;
        if !trackers::tracker(next).is_some_and(|t| t.media.contains(&imp.media)) {
            imp.media = Media::Manga;
        }
        self.import_fetch(db);
    }

    pub(crate) fn import_flip_media(&mut self, db: &MangaDb) {
        let Some(imp) = self.tracking.import.as_mut() else { return };
        let next = if imp.media == Media::Manga { Media::Anime } else { Media::Manga };
        if !trackers::tracker(imp.tracker).is_some_and(|t| t.media.contains(&next)) {
            return;
        }
        imp.media = next;
        self.import_fetch(db);
    }

    pub(crate) fn import_flip_filter(&mut self, db: &MangaDb) {
        if let Some(imp) = self.tracking.import.as_mut() {
            imp.filter = imp.filter.next();
        }
        self.rebuild_import_shown(db);
    }

    pub(crate) fn tracking_import_left(&mut self) {
        self.tracking.import = None;
        self.tracking_page_dirty();
    }

    pub(crate) fn on_tracking_user_list(
        &mut self,
        ticket: u64,
        tracker: i32,
        media: Media,
        results: Result<Vec<RemoteListItem>, String>,
        db: &MangaDb,
    ) {
        let Some(imp) = self.tracking.import.as_mut() else { return };
        if imp.ticket != ticket || imp.tracker != tracker || imp.media != media {
            return;
        }
        imp.loading = false;
        match results {
            Ok(mut list) => {
                // Sort Reading/Watching first, then Planned, then Completed, then alphabetical.
                list.sort_by(|a, b| {
                    let rank = |s: Option<Status>| match s {
                        Some(Status::Reading | Status::Rereading) => 0,
                        Some(Status::Planned | Status::Considering) => 1,
                        Some(Status::OnHold) => 2,
                        Some(Status::Completed) => 3,
                        Some(Status::Dropped) => 4,
                        None => 5,
                    };
                    rank(a.status_enum())
                        .cmp(&rank(b.status_enum()))
                        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                });
                imp.items = list;
                imp.error = None;
            }
            Err(why) => {
                imp.error = Some(why);
            }
        }
        self.rebuild_import_shown(db);
    }

    pub(crate) fn rebuild_import_shown(&mut self, db: &MangaDb) {
        let Some((tracker, media, filter, items)) = self.tracking.import.as_ref().map(|imp| (imp.tracker, imp.media, imp.filter, imp.items.clone())) else {
            return;
        };
        let kind_i32 = if media == Media::Anime { 1 } else { 0 };
        let lib = db.list_library(None, "", kind_i32).unwrap_or_default();
        let mut linked_by_remote: HashMap<i64, i64> = HashMap::new();
        for m in &lib {
            if let Ok(Some(l)) = holo_track::store::get_link(db.conn(), m.id, tracker) {
                linked_by_remote.insert(l.remote_id, m.id);
            }
        }
        let mut shown = Vec::new();
        for (idx, it) in items.iter().enumerate() {
            let local_id = linked_by_remote.get(&it.remote_id).copied().or_else(|| {
                lib.iter()
                    .find(|m| {
                        title_match(&it.title, &m.title) >= 0.92
                            || it.alt_titles.iter().any(|a| title_match(a, &m.title) >= 0.92)
                    })
                    .map(|m| m.id)
            });
            let keep = match filter {
                ImportFilter::NotInLibrary => local_id.is_none(),
                ImportFilter::All => true,
                ImportFilter::Reading => matches!(it.status_enum(), Some(Status::Reading | Status::Rereading)),
                ImportFilter::Planned => matches!(it.status_enum(), Some(Status::Planned | Status::Considering)),
            };
            if keep {
                shown.push((idx, local_id));
            }
        }
        if let Some(imp) = self.tracking.import.as_mut() {
            imp.shown = shown;
        }
        self.tracking_page_dirty();
    }

    /// Tapping an item on `Screen::TrackingImport`: opens it if already in library, or launches
    /// global search across installed extensions with `pending_import` armed for 1-tap auto-link.
    pub(crate) fn import_pick_row(&mut self, shown_idx: usize, db: &MangaDb) {
        let Some((item, local_id)) = self.tracking.import.as_ref().and_then(|imp| {
            let &(idx, lid) = imp.shown.get(shown_idx)?;
            Some((imp.items.get(idx)?.clone(), lid))
        }) else {
            return;
        };
        if let Some(mid) = local_id {
            if let Ok(Some(m)) = db.get_manga_by_id(mid) {
                self.open_manga_detail(m, db);
                return;
            }
        }
        self.tracking.pending_import = Some(item.clone());
        let want_kind = MediaKind::from_i32(item.media as i32);
        if self.settings.media_kind != want_kind {
            self.settings.media_kind = want_kind;
            let _ = db.save_settings(&self.settings);
            self.reload_library(db);
        }
        self.start_global_search(item.title);
    }

    pub(crate) fn build_import_view(&self) -> crate::ui::PageView {
        use crate::ui::{PageAct, PageEnd, PageRow, PageView};
        let Some(imp) = self.tracking.import.as_ref() else { return PageView::default() };
        let site = tracker_name_or_empty(imp.tracker);
        let anime = imp.media == Media::Anime;
        let media_lbl = match imp.media {
            Media::Anime => "Anime",
            Media::Novel => "Novels",
            Media::Manga => "Manga",
        };
        let can_flip_site = self.import_trackers().len() > 1;
        let can_flip_media = trackers::tracker(imp.tracker).is_some_and(|t| t.media.len() > 1);
        let mut top = vec![PageRow {
            name: self.tr("Site").into(),
            end: if can_flip_site { PageEnd::Value(site.to_string()) } else { PageEnd::None },
            sub: if can_flip_site { String::new() } else { site.to_string() },
            act: if can_flip_site { PageAct::Site } else { PageAct::None },
            ..Default::default()
        }];
        if can_flip_media {
            top.push(PageRow {
                name: self.tr("Titles").into(),
                end: PageEnd::Value(self.tr(media_lbl).into()),
                act: PageAct::Titles,
                ..Default::default()
            });
        }
        let filter_lbl = match imp.filter {
            ImportFilter::NotInLibrary => self.tr("Not in library"),
            ImportFilter::All => self.tr("All"),
            ImportFilter::Reading => self.tr("Reading"),
            ImportFilter::Planned => self.tr("Plan to read"),
        };
        top.push(PageRow {
            name: self.tr("Show").into(),
            end: PageEnd::Value(filter_lbl.into()),
            act: PageAct::ImportFilter,
            ..Default::default()
        });

        let mut states = Vec::new();
        let mut card = Vec::new();
        let mut note = String::new();
        if imp.loading {
            states.push(PageRow { name: self.tr("Loading list\u{2026}").into(), dim: true, ..Default::default() });
        } else if let Some(err) = imp.error.as_ref() {
            states.push(PageRow { name: err.clone(), error: true, ..Default::default() });
            top.push(PageRow { name: self.tr("Try again").into(), end: PageEnd::Button(self.tr("Retry")), act: PageAct::ImportRefresh, ..Default::default() });
        } else if imp.shown.is_empty() {
            let msg = if imp.items.is_empty() {
                self.tr("No titles on this list")
            } else {
                self.tr("Everything here is already in your library")
            };
            states.push(PageRow { name: msg.into(), dim: true, ..Default::default() });
        } else {
            note = self.tr("Tap a title to find it in your extensions and auto-link tracking").into();
            for (k, &(idx, local_id)) in imp.shown.iter().enumerate() {
                let it = &imp.items[idx];
                let status_str = it
                    .status_enum()
                    .map(|s| holo_track::status_word_on(imp.tracker, s, imp.media))
                    .unwrap_or("");
                let unit = if anime { "Ep." } else { "Ch." };
                let prog = if it.total > 0 {
                    format!("{unit} {}/{}", it.progress, it.total)
                } else if it.progress > 0 {
                    format!("{unit} {}", it.progress)
                } else {
                    String::new()
                };
                let mut parts: Vec<String> = Vec::new();
                if local_id.is_some() {
                    parts.push(self.tr("In library").into());
                }
                if !status_str.is_empty() {
                    parts.push(status_str.to_string());
                }
                if !prog.is_empty() {
                    parts.push(prog);
                }
                let cover = (!it.cover_url.is_empty()).then(|| (format!("trk:{}:{}", imp.tracker, it.remote_id), it.cover_url.clone()));
                card.push(PageRow {
                    name: it.title.clone(),
                    sub: parts.join(" \u{b7} "),
                    end: PageEnd::Chevron,
                    act: PageAct::ImportPick(k),
                    cover,
                    ..Default::default()
                });
            }
        }
        PageView::from_parts(states, top, card, note, None)
    }

    // =========================================================================
    // #4: On-Demand Title Info Modal (`ModalKind::TitleInfo`, opt-in: `third_party_metadata`)
    // =========================================================================

    /// True when the on-demand "Info" button should be shown on Title Detail
    /// (works for Library titles, Browse titles, and Search/Migration previews; hidden for private titles).
    pub fn info_button_shown(&self) -> bool {
        self.settings.third_party_metadata
            && self.screen == Screen::MangaDetail
            && self.detail_manga.as_ref().is_some_and(|m| !m.is_private)
    }

    /// Opens the on-demand Title Info modal for the currently open Title Detail item.
    /// Loads from SQLite / in-memory cache when fresh, or triggers a lazy third-party fetch on demand.
    pub fn open_title_info_modal(&mut self, db: &MangaDb) {
        if !self.info_button_shown() {
            return;
        }
        let Some(m) = self.detail_manga.clone() else { return };
        let key = (m.source_id, m.url.clone());
        let media_u8 = m.kind.clamp(0, 2) as u8;
        self.title_info_modal = Some(TitleInfoModal {
            source_id: m.source_id,
            manga_url: m.url.clone(),
            manga_id: m.id,
            media: media_u8,
            title: m.title.clone(),
            cover_key: m.cover_key(),
            local_cover_url: m.thumbnail_url.clone(),
            ..Default::default()
        });
        let now = self.tracking_now();
        let cids = if m.id > 0 {
            holo_track::store::cross_ids_for_manga(db.conn(), m.id).unwrap_or_default()
        } else {
            Default::default()
        };
        let has_explicit_id = cids.anilist.is_some_and(|n| n > 0) || cids.mal.is_some_and(|n| n > 0);
        let alt_titles = extras::extract_alt_titles_from_description(&m.description);
        let cache_valid = |meta: &TitleMetadata| -> bool {
            title_meta_fresh(meta, now)
                && (has_explicit_id || extras::cached_meta_matches_title(meta, &m.title, &alt_titles))
        };
        // Reuse in-memory metadata if it belongs to this exact title and is fresh + complete.
        if self.detail_meta_key.as_ref() == Some(&key) {
            if let Some(meta) = self.detail_meta.as_ref() {
                if cache_valid(meta) {
                    self.detail_meta_loading = false;
                    return;
                }
            }
        }
        // Check SQLite cache for BOTH library titles (`m.id > 0`) AND non-library browse titles (`m.id == 0`)
        // via normalized title key so browsing extensions never repeatedly hammers third-party APIs.
        let cached = if m.id > 0 {
            db.get_third_party_meta(m.id).or_else(|| {
                title_meta_cache_key(media_u8, &m.title)
                    .and_then(|k| db.get_third_party_cache(&k))
                    .and_then(|(_, raw)| serde_json::from_str::<TitleMetadata>(&raw).ok())
            })
        } else {
            title_meta_cache_key(media_u8, &m.title)
                .and_then(|k| db.get_third_party_cache(&k))
                .and_then(|(_, raw)| serde_json::from_str::<TitleMetadata>(&raw).ok())
        };
        if let Some(cached) = cached {
            if cache_valid(&cached) {
                self.detail_meta = Some(std::sync::Arc::new(cached));
                self.detail_meta_key = Some(key.clone());
                self.detail_meta_loading = false;
                return;
            }
            if has_explicit_id || extras::cached_meta_matches_title(&cached, &m.title, &alt_titles) {
                self.detail_meta = Some(std::sync::Arc::new(cached));
                self.detail_meta_key = Some(key.clone());
            } else {
                self.detail_meta = None;
            }
        } else if self.detail_meta_key.as_ref() != Some(&key) {
            self.detail_meta = None;
        }
        self.detail_meta_key = Some(key);
        self.fetch_title_info_now(&m, db);
    }

    /// Forces a fresh third-party fetch for the currently open Title Info modal.
    pub fn refresh_title_info_modal(&mut self, db: &MangaDb) {
        let Some(m) = self.detail_manga.clone() else { return };
        if let Some(mod_st) = self.title_info_modal.as_mut() {
            mod_st.error = None;
            mod_st.not_found = false;
        }
        self.fetch_title_info_now(&m, db);
    }

    fn fetch_title_info_now(&mut self, manga: &MangaItem, db: &MangaDb) {
        let cids = if manga.id > 0 {
            holo_track::store::cross_ids_for_manga(db.conn(), manga.id).unwrap_or_default()
        } else {
            Default::default()
        };
        let mut alt_titles = extras::extract_alt_titles_from_description(&manga.description);
        if manga.id > 0 {
            if let Some(tracked) = self.tracking.alt_titles_by_manga.get(&manga.id) {
                for t in tracked {
                    if !t.trim().is_empty() && !alt_titles.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                        alt_titles.push(t.clone());
                    }
                }
            }
        }
        self.detail_meta_ticket += 1;
        let ticket = self.detail_meta_ticket;
        self.detail_meta_loading = true;
        self.cmds.push(AppCmd::Tracking(Job::FetchTitleMeta {
            manga_id: manga.id,
            media: media_of(manga),
            anilist_id: cids.anilist,
            mal_id: cids.mal,
            title: manga.title.clone(),
            alt_titles,
            ticket,
        }));
    }

    pub fn close_title_info_modal(&mut self) {
        self.title_info_modal = None;
    }

    pub(crate) fn on_title_meta_loaded(
        &mut self,
        ticket: u64,
        manga_id: i64,
        result: Result<Option<TitleMetadata>, String>,
        db: &MangaDb,
    ) {
        if let Ok(Some(meta)) = &result {
            if manga_id > 0 {
                let _ = db.put_third_party_meta(manga_id, meta);
                if !meta.alt_titles.is_empty() || !meta.title.is_empty() {
                    let entry = self.tracking.alt_titles_by_manga.entry(manga_id).or_default();
                    for s in std::iter::once(&meta.title).chain(meta.alt_titles.iter()) {
                        let s = s.trim();
                        if !s.is_empty() && !entry.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                            entry.push(s.to_string());
                        }
                    }
                }
            }
            // Persist complete metadata to bounded SQLite browse cache (covers non-library `manga_id == 0` too).
            if meta.scores_complete {
                if let Ok(raw) = serde_json::to_string(meta) {
                    let media_u8 = self
                        .title_info_modal
                        .as_ref()
                        .map(|tm| tm.media)
                        .or_else(|| self.detail_manga.as_ref().map(|m| m.kind.clamp(0, 2) as u8))
                        .unwrap_or(0);
                    let mut keys = Vec::new();
                    if let Some(k) = title_meta_cache_key(media_u8, &meta.title) {
                        keys.push(k);
                    }
                    if let Some(tm_title) = self.title_info_modal.as_ref().map(|tm| tm.title.as_str()) {
                        if let Some(k) = title_meta_cache_key(media_u8, tm_title) {
                            if !keys.contains(&k) {
                                keys.push(k);
                            }
                        }
                    }
                    for k in keys {
                        let _ = db.put_third_party_cache(&k, meta.fetched_at, &raw);
                    }
                }
            }
        }
        if self.detail_meta_ticket != ticket {
            return;
        }
        match result {
            Ok(Some(meta)) => {
                // Progressive delivery: first event arrives right after AniList (`scores_complete == false`),
                // second arrives once parallel multi-site score lookups complete (`scores_complete == true`).
                if meta.scores_complete {
                    self.detail_meta_loading = false;
                }
                if let Some(m) = self.detail_manga.as_ref() {
                    let matches_open = (manga_id > 0 && m.id == manga_id)
                        || (manga_id == 0 && self.title_info_modal.as_ref().is_some_and(|tm| tm.source_id == m.source_id && tm.manga_url == m.url));
                    if matches_open {
                        self.detail_meta_key = Some((m.source_id, m.url.clone()));
                        self.detail_meta = Some(std::sync::Arc::new(meta));
                    }
                }
                if let Some(tm) = self.title_info_modal.as_mut() {
                    tm.error = None;
                    tm.not_found = false;
                }
            }
            Ok(None) => {
                self.detail_meta_loading = false;
                if let Some(tm) = self.title_info_modal.as_mut() {
                    tm.error = None;
                    tm.not_found = true;
                }
            }
            Err(why) => {
                self.detail_meta_loading = false;
                if let Some(tm) = self.title_info_modal.as_mut() {
                    tm.error = Some(why);
                }
            }
        }
    }

    /// Chrome geometry of the Title Info modal (None when closed).
    pub fn title_info_frame(&self) -> Option<TitleInfoFrame> {
        self.title_info_modal.as_ref()?;
        let d = self.density;
        let (x0, ww) = self.question_window();
        let hung = self.desktop || ww / d >= 600.0;
        if hung {
            let pw = (680.0 * d).min(ww - 48.0 * d).max(320.0 * d);
            let ph = (self.height * 0.84).min(780.0 * d).max(360.0 * d);
            let px = x0 + (ww - pw) * 0.5;
            let py = ((self.height - ph) * 0.5).max(self.top_ins + 16.0 * d);
            let panel = Rect::new(px, py, pw, ph);
            let head = Rect::new(panel.x, panel.y, panel.w, 60.0 * d);
            let close = Rect::new(panel.x + panel.w - 16.0 * d - 40.0 * d, panel.y + 10.0 * d, 40.0 * d, 40.0 * d);
            let refresh = Rect::new(close.x - 44.0 * d, panel.y + 10.0 * d, 40.0 * d, 40.0 * d);
            let bot_pad = 12.0 * d;
            let body = Rect::new(panel.x, head.y + head.h, panel.w, (panel.h - head.h - bot_pad).max(1.0));
            Some(TitleInfoFrame { panel, bar: None, head, close, refresh, body, hung: true })
        } else {
            let ph = (self.height * 0.88).min(self.height - self.top_ins - 16.0 * d).max(320.0 * d);
            let drag = self.sheet_drag_offset(ModalKind::TitleInfo);
            let panel = Rect::new(x0, self.height - ph + drag, ww, ph);
            let mut bar = gp::sheet_bar(panel, d);
            let head = Rect::new(panel.x, panel.y, panel.w, gp::SHEET_BAR_DP * d);
            let close = bar.close;
            let refresh = Rect::new(panel.x + panel.w - gp::SHEET_CONTENT_DP * d - 44.0 * d, bar.close.y, 44.0 * d, 44.0 * d);
            bar.title_w = (refresh.x - 10.0 * d - bar.title_x).max(40.0);
            let bot_pad = self.bot_ins.max(12.0 * d);
            let body = Rect::new(panel.x, head.y + head.h, panel.w, (panel.h - head.h - bot_pad).max(1.0));
            Some(TitleInfoFrame { panel, bar: Some(bar), head, close, refresh, body, hung: false })
        }
    }

    /// Scrolls the Title Info modal vertically by `dy` (positive scrolls down toward more content).
    pub fn title_info_scroll_by(&mut self, dy: f32) -> bool {
        let Some(tm) = self.title_info_modal.as_mut() else { return false };
        let next = (tm.scroll_y + dy).clamp(0.0, tm.max_scroll.max(0.0));
        let changed = (next - tm.scroll_y).abs() > 0.1;
        tm.scroll_y = next;
        changed
    }

    /// Desktop mouse wheel / trackpad scroll inside the Title Info modal:
    /// horizontal wheel scrolls Characters / Related / Recommendations carousels under the cursor;
    /// vertical wheel scrolls the modal body.
    pub fn title_info_wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        let Some(f) = self.title_info_frame() else { return false };
        let side_pad = if f.hung { 24.0 } else { gp::SIDE_DP };
        let avail = (f.body.w - 2.0 * side_pad * self.density).max(40.0);
        if dx.abs() > 0.1 && f.body.contains(x, y) {
            match self.title_info_carousel_at(x, y) {
                1 => {
                    let n = self.detail_meta.as_ref().map_or(0, |m| m.characters.len());
                    let max = self.char_carousel_max(n, avail);
                    if let Some(tm) = self.title_info_modal.as_mut() {
                        tm.char_scroll = (tm.char_scroll - dx).clamp(0.0, max);
                    }
                    return true;
                }
                2 => {
                    let n = self.detail_meta.as_ref().map_or(0, |m| m.relations.len());
                    let max = self.title_carousel_max(n, avail);
                    if let Some(tm) = self.title_info_modal.as_mut() {
                        tm.rel_scroll = (tm.rel_scroll - dx).clamp(0.0, max);
                    }
                    return true;
                }
                3 => {
                    let n = self.detail_meta.as_ref().map_or(0, |m| m.recommendations.len());
                    let max = self.title_carousel_max(n, avail);
                    if let Some(tm) = self.title_info_modal.as_mut() {
                        tm.rec_scroll = (tm.rec_scroll - dx).clamp(0.0, max);
                    }
                    return true;
                }
                4 => {
                    let n = self.detail_meta.as_ref().map_or(0, |m| m.scores.len());
                    let max = self.score_carousel_max(n, avail);
                    if let Some(tm) = self.title_info_modal.as_mut() {
                        tm.score_scroll = (tm.score_scroll - dx).clamp(0.0, max);
                    }
                    return true;
                }
                _ => {}
            }
        }
        if dy.abs() > 0.1 {
            self.title_info_scroll_by(-dy);
            return true;
        }
        false
    }

    pub fn title_carousel_max(&self, count: usize, avail_w: f32) -> f32 {
        self.carousel_max_for(count, DETAIL_CAROUSEL_CARD_W_DP, DETAIL_CAROUSEL_GAP_DP, avail_w)
    }

    pub fn char_carousel_max(&self, count: usize, avail_w: f32) -> f32 {
        self.carousel_max_for(count, MODAL_CHAR_CARD_W_DP, MODAL_CHAR_GAP_DP, avail_w)
    }

    pub fn score_carousel_max(&self, count: usize, avail_w: f32) -> f32 {
        let inner = (avail_w - 2.0 * MODAL_SCORE_PAD_X_DP * self.density).max(40.0);
        self.carousel_max_for(count, MODAL_SCORE_SLOT_W_DP, MODAL_SCORE_GAP_DP, inner)
    }

    fn carousel_max_for(&self, count: usize, card_w_dp: f32, gap_dp: f32, avail_w: f32) -> f32 {
        if count == 0 {
            return 0.0;
        }
        let d = self.density;
        let step = (card_w_dp + gap_dp) * d;
        let total = count as f32 * step - gap_dp * d;
        (total - avail_w).max(0.0)
    }

    /// Maximum horizontal scroll distance for modal carousel `kind`
    /// (`1`=Characters, `2`=Related, `3`=Recommendations, `4`=Ratings ring strip).
    pub(crate) fn title_info_carousel_max(&self, kind: u8) -> f32 {
        let Some(f) = self.title_info_frame() else { return 0.0 };
        let side_pad = if f.hung { 24.0 } else { gp::SIDE_DP };
        let avail = (f.body.w - 2.0 * side_pad * self.density).max(40.0);
        match kind {
            1 => {
                let n = self.detail_meta.as_ref().map_or(0, |m| m.characters.len());
                self.char_carousel_max(n, avail)
            }
            2 => {
                let n = self.detail_meta.as_ref().map_or(0, |m| m.relations.len());
                self.title_carousel_max(n, avail)
            }
            3 => {
                let n = self.detail_meta.as_ref().map_or(0, |m| m.recommendations.len());
                self.title_carousel_max(n, avail)
            }
            4 => {
                let n = self.detail_meta.as_ref().map_or(0, |m| m.scores.len());
                self.score_carousel_max(n, avail)
            }
            _ => 0.0,
        }
    }

    /// Detects which horizontal carousel inside the Title Info modal sits at `(x, y)`.
    /// Uses the full horizontal body band so thumb swipes starting near either screen edge catch cleanly.
    pub(crate) fn title_info_carousel_at(&self, x: f32, y: f32) -> u8 {
        let (Some(tm), Some(f)) = (self.title_info_modal.as_ref(), self.title_info_frame()) else { return 0 };
        if !f.body.contains(x, y) {
            return 0;
        }
        let in_band = |r: Rect| y >= r.y && y <= r.y + r.h;
        if tm.score_rect.is_some_and(in_band) {
            4
        } else if tm.char_rect.is_some_and(in_band) {
            1
        } else if tm.rel_rect.is_some_and(in_band) {
            2
        } else if tm.rec_rect.is_some_and(in_band) {
            3
        } else {
            0
        }
    }

    /// Handles touch drag inside the Title Info modal: horizontal swipes scroll overflowing carousels
    /// cleanly (zero edge dead-zone, zero swallowed initial motion), vertical drags scroll body.
    pub(crate) fn title_info_drag(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        let Some(drag) = self.title_info_modal.as_ref().map(|tm| tm.carousel_drag) else { return false };
        let mut mode = drag;
        let mut first_commit = false;
        if matches!(mode, 1..=4) {
            let max = self.title_info_carousel_max(mode);
            if max > 0.5 && (x - self.touch.start_x).abs() > (y - self.touch.start_y).abs() {
                mode += 10;
                first_commit = true;
            } else {
                mode = 15;
            }
            if let Some(tm) = self.title_info_modal.as_mut() {
                tm.carousel_drag = mode;
            }
        }
        let step_dx = if first_commit { x - self.touch.start_x } else { dx };
        match mode {
            11 => {
                let max = self.title_info_carousel_max(1);
                if let Some(tm) = self.title_info_modal.as_mut() {
                    tm.char_scroll = (tm.char_scroll - step_dx).clamp(0.0, max);
                }
                true
            }
            12 => {
                let max = self.title_info_carousel_max(2);
                if let Some(tm) = self.title_info_modal.as_mut() {
                    tm.rel_scroll = (tm.rel_scroll - step_dx).clamp(0.0, max);
                }
                true
            }
            13 => {
                let max = self.title_info_carousel_max(3);
                if let Some(tm) = self.title_info_modal.as_mut() {
                    tm.rec_scroll = (tm.rec_scroll - step_dx).clamp(0.0, max);
                }
                true
            }
            14 => {
                let max = self.title_info_carousel_max(4);
                if let Some(tm) = self.title_info_modal.as_mut() {
                    tm.score_scroll = (tm.score_scroll - step_dx).clamp(0.0, max);
                }
                true
            }
            _ => {
                self.title_info_scroll_by(-dy);
                true
            }
        }
    }

    /// Advances inertial 120 Hz horizontal glide for Title Info modal carousels.
    pub(crate) fn step_title_info_carousels(&mut self, dt: f32) {
        if self.title_info_modal.is_none() || self.touch.active {
            return;
        }
        let d = self.density;
        let max_s = self.title_info_carousel_max(4);
        let max_c = self.title_info_carousel_max(1);
        let max_r = self.title_info_carousel_max(2);
        let max_rec = self.title_info_carousel_max(3);
        let Some(tm) = self.title_info_modal.as_mut() else { return };
        let step_one = |scroll: &mut f32, vel: &mut f32, max: f32| {
            if vel.abs() > 14.0 && max > 0.0 {
                *scroll = (*scroll - ui_touch::glide_distance(*vel, dt)).clamp(0.0, max);
                *vel = ui_touch::glide_step(*vel, dt, d);
                if *scroll <= 0.0 || *scroll >= max {
                    *vel = 0.0;
                }
            } else {
                *vel = 0.0;
            }
        };
        step_one(&mut tm.score_scroll, &mut tm.score_vel, max_s);
        step_one(&mut tm.char_scroll, &mut tm.char_vel, max_c);
        step_one(&mut tm.rel_scroll, &mut tm.rel_vel, max_r);
        step_one(&mut tm.rec_scroll, &mut tm.rec_vel, max_rec);
    }

    /// Handles a tap while the Title Info modal is open. Always consumes the tap when open.
    pub(crate) fn title_info_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let Some(f) = self.title_info_frame() else { return false };
        if !f.panel.contains(x, y) {
            self.close_title_info_modal();
            return true;
        }
        if f.close.contains(x, y) {
            self.close_title_info_modal();
            return true;
        }
        if f.refresh.contains(x, y) {
            self.refresh_title_info_modal(db);
            return true;
        }
        if !f.body.contains(x, y) {
            return true;
        }
        let Some(tm) = self.title_info_modal.clone() else { return true };
        if tm.retry_rect.is_some_and(|r| r.contains(x, y)) {
            self.refresh_title_info_modal(db);
            return true;
        }
        if tm.desc_rect.is_some_and(|r| r.contains(x, y)) {
            if let Some(m) = self.title_info_modal.as_mut() {
                m.desc_expanded = !m.desc_expanded;
            }
            return true;
        }
        // Tap on a Ratings circle (Modern) or tile (Classic): open that site's title detail page in the browser.
        if let Some((_, idx)) = tm.score_hits.iter().find(|(r, _)| r.contains(x, y)).copied() {
            if let Some(meta) = self.detail_meta.as_ref() {
                if let Some(sc) = meta.scores.get(idx) {
                    let media = match tm.media {
                        1 => Media::Anime,
                        2 => Media::Novel,
                        _ => Media::Manga,
                    };
                    let title = if !meta.title.is_empty() { meta.title.as_str() } else { tm.title.as_str() };
                    if let Some(url) = sc.resolved_url(media, meta.anilist_id, meta.mal_id, title) {
                        self.cmds.push(AppCmd::OpenInBrowser { url: Secret(url) });
                        return true;
                    }
                }
            }
        }
        let d = self.density;
        // Tap on Related carousel card: close modal and search / open title.
        if let Some(rr) = tm.rel_rect.filter(|r| r.contains(x, y)) {
            let step = (DETAIL_CAROUSEL_CARD_W_DP + DETAIL_CAROUSEL_GAP_DP) * d;
            let card_w = DETAIL_CAROUSEL_CARD_W_DP * d;
            let rel_x = x - rr.x + tm.rel_scroll;
            if rel_x >= 0.0 {
                let idx = (rel_x / step).floor() as usize;
                if rel_x - idx as f32 * step <= card_w {
                    if let Some((title, media)) = self.detail_meta.as_ref().and_then(|m| m.relations.get(idx)).map(|r| (r.title.clone(), r.media)) {
                        self.close_title_info_modal();
                        self.open_third_party_title(title, media, db);
                        return true;
                    }
                }
            }
        }
        // Tap on Recommendations carousel card: close modal and search / open title.
        if let Some(rr) = tm.rec_rect.filter(|r| r.contains(x, y)) {
            let step = (DETAIL_CAROUSEL_CARD_W_DP + DETAIL_CAROUSEL_GAP_DP) * d;
            let card_w = DETAIL_CAROUSEL_CARD_W_DP * d;
            let rel_x = x - rr.x + tm.rec_scroll;
            if rel_x >= 0.0 {
                let idx = (rel_x / step).floor() as usize;
                if rel_x - idx as f32 * step <= card_w {
                    if let Some((title, media)) = self.detail_meta.as_ref().and_then(|m| m.recommendations.get(idx)).map(|r| (r.title.clone(), r.media)) {
                        self.close_title_info_modal();
                        self.open_third_party_title(title, media, db);
                        return true;
                    }
                }
            }
        }
        true
    }

    /// Compact formatted count for modal facts & score votes (e.g. `961923` -> `"962K"`).
    pub fn fmt_compact_count(n: i64) -> String {
        if n >= 1_000_000 {
            format!("{:.1}M", n as f64 / 1_000_000.0)
        } else if n >= 10_000 {
            format!("{}K", (n + 500) / 1_000)
        } else if n >= 1_000 {
            format!("{:.1}K", n as f64 / 1_000.0)
        } else {
            n.to_string()
        }
    }

    /// Opens a third-party title (from Related, Recommendations, Airing Schedule, or Discover):
    /// opens it directly if already in the user's library, otherwise launches global search across
    /// installed extensions on the matching Manga/Anime side.
    pub fn open_third_party_title(&mut self, title: String, media: u8, db: &MangaDb) {
        let kind_i32 = media as i32;
        let lib = db.list_library(None, "", kind_i32).unwrap_or_default();
        if let Some(m) = lib.into_iter().find(|m| title_match(&title, &m.title) >= 0.92) {
            self.open_manga_detail(m, db);
            return;
        }
        let want_kind = MediaKind::from_i32(kind_i32);
        if self.settings.media_kind != want_kind {
            self.settings.media_kind = want_kind;
            let _ = db.save_settings(&self.settings);
            self.reload_library(db);
        }
        self.start_global_search(title);
    }

    // =========================================================================
    // #3: Weekly Anime Airing Calendar (`Screen::AiringSchedule`, opt-in)
    // =========================================================================

    pub fn airing_banner_shown(&self) -> bool {
        self.settings.third_party_airing && self.kind() == 1
    }

    pub fn open_airing_schedule(&mut self) {
        self.open_airing_schedule_with_db(None);
    }

    pub fn open_airing_schedule_with_db(&mut self, db: Option<&MangaDb>) {
        self.push_screen(Screen::AiringSchedule);
        if self.airing_schedule.is_none() {
            if let Some((ts, raw)) = db.and_then(|d| d.get_third_party_cache("airing:7d")) {
                if let Ok(entries) = serde_json::from_str::<Vec<AiringEntry>>(&raw) {
                    self.airing_schedule = Some(Ok(entries));
                    self.airing_fetched_at = ts;
                    self.airing_matches_cache.borrow_mut().take();
                }
            }
        }
        self.refresh_airing_schedule(false);
    }

    pub fn refresh_airing_schedule(&mut self, force: bool) {
        let now_ms = self.tracking_now();
        if !force && self.airing_schedule.is_some() && now_ms.saturating_sub(self.airing_fetched_at) < AIRING_TTL_MS {
            return;
        }
        self.airing_ticket += 1;
        let ticket = self.airing_ticket;
        self.airing_loading = true;
        let from_s = (now_ms / 1000).saturating_sub(3600);
        let to_s = (now_ms / 1000) + 7 * 86_400;
        self.cmds.push(AppCmd::Tracking(Job::FetchAiringSchedule { from_s, to_s, ticket }));
    }

    pub(crate) fn on_airing_schedule_loaded(&mut self, ticket: u64, result: Result<Vec<AiringEntry>, String>, db: &MangaDb) {
        if self.airing_ticket != ticket {
            return;
        }
        self.airing_loading = false;
        let now_ms = self.tracking_now();
        self.airing_fetched_at = now_ms;
        if let Ok(entries) = &result {
            if let Ok(raw) = serde_json::to_string(entries) {
                let _ = db.put_third_party_cache("airing:7d", now_ms, &raw);
            }
        }
        self.airing_schedule = Some(result);
        self.airing_matches_cache.borrow_mut().take();
        self.sync_airing_alerts(db);
    }

    pub fn detail_airing_bell_shown(&self) -> bool {
        self.settings.third_party_airing
            && self
                .detail_manga
                .as_ref()
                .is_some_and(|m| m.kind == 1 && m.in_library && !m.is_private)
    }

    pub fn detail_airing_bell_on(&self) -> bool {
        self.detail_manga.as_ref().is_some_and(|m| m.airing_notify)
    }

    pub fn manga_airing_notify(&self, manga_id: i64) -> bool {
        if let Some(m) = self.detail_manga.as_ref().filter(|m| m.id == manga_id) {
            return m.airing_notify;
        }
        self.library
            .iter()
            .find(|m| m.id == manga_id)
            .is_some_and(|m| m.airing_notify)
    }

    pub fn toggle_airing_notify(&mut self, manga_id: i64, db: &MangaDb) {
        let next = !self.manga_airing_notify(manga_id);
        if db.set_airing_notify(manga_id, next).is_err() {
            return;
        }
        if let Some(m) = self.detail_manga.as_mut().filter(|m| m.id == manga_id) {
            m.airing_notify = next;
        }
        for m in &mut self.library {
            if m.id == manga_id {
                m.airing_notify = next;
            }
        }
        if next && self.settings.airing_alert_mins == 0 {
            self.settings.airing_alert_mins = 30;
            let _ = db.save_settings(&self.settings);
        }
        let msg = if next {
            format!(
                "{} · {}",
                self.tr("Airing alert on"),
                self.tr(airing_alert_label(self.settings.airing_alert_mins))
            )
        } else {
            self.tr("Airing alert off").to_string()
        };
        self.toast(msg);
        if next && self.airing_schedule.is_none() {
            if let Some((ts, raw)) = db.get_third_party_cache("airing:7d") {
                if let Ok(entries) = serde_json::from_str::<Vec<AiringEntry>>(&raw) {
                    self.airing_schedule = Some(Ok(entries));
                    self.airing_fetched_at = ts;
                    self.airing_matches_cache.borrow_mut().take();
                }
            }
            if self.airing_schedule.is_none() {
                self.refresh_airing_schedule(false);
            }
        }
        self.sync_airing_alerts(db);
    }

    /// Recomputes up to 8 upcoming airing alerts for opted-in library anime and emits
    /// `AppCmd::SyncAiringAlerts` only when the payload actually changed.
    /// Reads directly from SQLite so alerts stay synced regardless of whether Manga or Anime tab is active.
    pub fn sync_airing_alerts(&mut self, db: &MangaDb) {
        let lead_mins = self.settings.airing_alert_mins;
        let alerts: Vec<AiringAlert> = if !self.settings.third_party_airing || lead_mins == 0 {
            Vec::new()
        } else {
            let watched = db.list_airing_alert_anime().unwrap_or_default();
            if watched.is_empty() {
                Vec::new()
            } else {
                if self.airing_schedule.is_none() {
                    if let Some((ts, raw)) = db.get_third_party_cache("airing:7d") {
                        if let Ok(entries) = serde_json::from_str::<Vec<AiringEntry>>(&raw) {
                            self.airing_schedule = Some(Ok(entries));
                            self.airing_fetched_at = ts;
                            self.airing_matches_cache.borrow_mut().take();
                        }
                    }
                }
                let mut exact: HashMap<String, (i64, &str)> = HashMap::with_capacity(watched.len());
                for (id, title) in &watched {
                    let norm = normalise(title);
                    if !norm.is_empty() {
                        exact.entry(norm).or_insert((*id, title.as_str()));
                    }
                }
                let now_s = self.tracking_now() / 1000;
                let entries = match self.airing_schedule.as_ref() {
                    Some(Ok(v)) => v.as_slice(),
                    _ => &[],
                };
                let mut list: Vec<AiringAlert> = entries
                    .iter()
                    .filter_map(|e| {
                        if e.airing_at + 15 * 60 < now_s {
                            return None;
                        }
                        let hit = exact
                            .get(&normalise(&e.title))
                            .copied()
                            .or_else(|| e.alt_titles.iter().find_map(|a| exact.get(&normalise(a)).copied()))
                            .or_else(|| {
                                watched
                                    .iter()
                                    .find(|(_, mt)| {
                                        title_match(&e.title, mt) >= 0.90
                                            || e.alt_titles.iter().any(|a| title_match(a, mt) >= 0.90)
                                    })
                                    .map(|(id, mt)| (*id, mt.as_str()))
                            })?;
                        Some(AiringAlert {
                            manga_id: hit.0,
                            anilist_id: e.anilist_id,
                            title: hit.1.to_string(),
                            episode: e.episode,
                            airing_at: e.airing_at,
                            lead_mins,
                        })
                    })
                    .collect();
                list.sort_by_key(|a| (a.airing_at, a.anilist_id, a.episode));
                list.dedup_by_key(|a| (a.anilist_id, a.episode));
                list.truncate(8);
                list
            }
        };
        if self.last_airing_alerts.as_ref() != Some(&alerts) {
            self.last_airing_alerts = Some(alerts.clone());
            self.cmds.push(AppCmd::SyncAiringAlerts(alerts));
        }
    }

    pub fn airing_bell_rect(&self, cell: &AiringCell, y: f32) -> Rect {
        let d = self.density;
        let end_w = gp::END_BOX_DP * d;
        let size = 34.0 * d;
        let end_x = cell.x + cell.w - end_w - 4.0 * d;
        Rect::new(end_x - size - 4.0 * d, y + (cell.h - size) * 0.5, size, size)
    }

    /// Resolves and caches which airing entries match titles in the user's anime library.
    /// Uses an O(1) normalized exact-title HashMap first and caches the full result by
    /// `(airing_ticket, anime_library_fingerprint)` so 120 Hz redraws do zero string matching.
    fn airing_library_matches(&self, entries: &[AiringEntry]) -> Vec<Option<i64>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.airing_ticket.hash(&mut h);
        entries.len().hash(&mut h);
        let mut anime_count = 0usize;
        for m in &self.library {
            if m.kind == 1 {
                anime_count += 1;
                m.id.hash(&mut h);
                m.title.hash(&mut h);
            }
        }
        anime_count.hash(&mut h);
        let sig = h.finish();
        if let Some((cached_sig, cached)) = self.airing_matches_cache.borrow().as_ref() {
            if *cached_sig == sig && cached.len() == entries.len() {
                return cached.clone();
            }
        }
        let mut exact: HashMap<String, i64> = HashMap::with_capacity(anime_count);
        let mut anime_lib: Vec<(i64, &str)> = Vec::with_capacity(anime_count);
        for m in &self.library {
            if m.kind == 1 {
                let norm = normalise(&m.title);
                if !norm.is_empty() {
                    exact.entry(norm).or_insert(m.id);
                }
                anime_lib.push((m.id, m.title.as_str()));
            }
        }
        let out: Vec<Option<i64>> = entries
            .iter()
            .map(|e| {
                if anime_lib.is_empty() {
                    return None;
                }
                if let Some(&id) = exact.get(&normalise(&e.title)) {
                    return Some(id);
                }
                for a in &e.alt_titles {
                    if let Some(&id) = exact.get(&normalise(a)) {
                        return Some(id);
                    }
                }
                anime_lib
                    .iter()
                    .find(|(_, mt)| {
                        title_match(&e.title, mt) >= 0.90
                            || e.alt_titles.iter().any(|a| title_match(a, mt) >= 0.90)
                    })
                    .map(|(id, _)| *id)
            })
            .collect();
        *self.airing_matches_cache.borrow_mut() = Some((sig, out.clone()));
        out
    }

    /// Groups upcoming anime episodes by local day (`Today`, `Tomorrow`, weekday + date) for `Screen::AiringSchedule`.
    pub fn airing_rows(&self) -> Vec<AiringRow> {
        let Some(Ok(entries)) = self.airing_schedule.as_ref() else { return Vec::new() };
        let matches = self.airing_library_matches(entries);
        let now_ms = self.tracking_now();
        let mut out = Vec::with_capacity(entries.len() + 8);
        let mut last_day: Option<i64> = None;
        for (idx, e) in entries.iter().enumerate() {
            let ms = e.airing_at * 1000;
            let day = (ms + self.tz_offset_ms).div_euclid(86_400_000);
            if last_day != Some(day) {
                last_day = Some(day);
                out.push(AiringRow::Header(self.day_heading(ms, now_ms)));
            }
            let in_lib = matches.get(idx).copied().flatten();
            out.push(AiringRow::Item { idx, in_library: in_lib });
        }
        out
    }

    pub fn airing_countdown(&self, airing_at: i64) -> String {
        extras::format_countdown(airing_at, self.tracking_now() / 1000)
    }

    /// Airing row height in dp, matching Updates on mobile Modern (90 dp), desktop Modern (74 dp), and Classic (68 dp).
    pub fn airing_row_h_dp(&self) -> f32 {
        if !self.modern() {
            AIRING_CLASSIC_ROW_H_DP
        } else if self.desktop {
            AIRING_DESK_ROW_H_DP
        } else {
            AIRING_ROW_H_DP
        }
    }

    /// Multi-column flow on wide Modern screens (identical rule to Updates).
    pub fn airing_columns(&self) -> (usize, f32) {
        let d = self.density;
        let inner = if self.modern() {
            (self.content_width() - 2.0 * gp::SIDE_DP * d).max(1.0)
        } else {
            self.content_width().max(1.0)
        };
        if self.wide_touch() {
            return ui_flow::touch_columns(inner, d);
        }
        if !self.desktop || !self.modern() || self.side_frame() <= 0.0 {
            return (1, inner);
        }
        ui_flow::flow(inner, ui_flow::col_min_dp(self.modern(), ui_flow::UPDATES_COL_MIN_DP) * d, ui_flow::GAP_DP * d)
    }

    /// Laid-out Airing Schedule cells (in content coordinates from `0.0` below `header_bottom()`),
    /// matching Updates' day heading spacing, card margins, and multi-column desktop/tablet flow.
    pub fn airing_cells(&self) -> (Vec<AiringCell>, f32) {
        let rows = self.airing_rows();
        if rows.is_empty() {
            return (Vec::new(), 0.0);
        }
        let d = self.density;
        let modern = self.modern();
        let x0 = if modern { self.content_left() + gp::SIDE_DP * d } else { self.content_left() };
        let inner = if modern { (self.content_width() - 2.0 * gp::SIDE_DP * d).max(1.0) } else { self.content_width().max(1.0) };
        let (cols, col_w) = self.airing_columns();
        let gap = ui_flow::GAP_DP * d;
        let row_h = self.airing_row_h_dp() * d;

        // Group into `(heading, Vec<AiringRow::Item>)` so day sections lay out cleanly in 1 or N columns.
        let mut sections: Vec<(String, Vec<AiringRow>)> = Vec::new();
        for row in rows {
            match row {
                AiringRow::Header(lbl) => sections.push((lbl, Vec::new())),
                item @ AiringRow::Item { .. } => {
                    if sections.is_empty() {
                        sections.push((String::new(), Vec::new()));
                    }
                    sections.last_mut().unwrap().1.push(item);
                }
            }
        }

        let mut out = Vec::new();
        if !modern {
            let hdr_h = AIRING_HDR_H_DP * d;
            let mut y = 0.0;
            for (label, items) in sections {
                out.push(AiringCell { x: x0, y, w: inner, h: hdr_h, row: AiringRow::Header(label) });
                y += hdr_h;
                for item in items {
                    out.push(AiringCell { x: x0, y, w: inner, h: row_h, row: item });
                    y += row_h;
                }
            }
            return (out, y);
        }

        let (first_top, day_gap, label_bot, row_gap) = if self.desktop {
            (gp::PAGE_TOP_DP, 16.0, 6.0, 8.0 * d)
        } else {
            (gp::PAGE_TOP_DP, gp::LABEL_TOP_DP, gp::LABEL_BOTTOM_DP, gap)
        };
        let mut y = first_top * d;
        for (si, (label, items)) in sections.into_iter().enumerate() {
            if si > 0 {
                y += day_gap * d;
            }
            out.push(AiringCell { x: x0, y, w: inner, h: gp::LABEL_H_DP * d, row: AiringRow::Header(label) });
            y += (gp::LABEL_H_DP + label_bot) * d;
            if cols < 2 {
                for item in items {
                    out.push(AiringCell { x: x0, y, w: inner, h: row_h, row: item });
                    y += row_h;
                }
            } else {
                for line in items.chunks(cols) {
                    for (c, item) in line.iter().enumerate() {
                        out.push(AiringCell { x: x0 + ui_flow::col_x(c, col_w, gap), y, w: col_w, h: row_h, row: item.clone() });
                    }
                    y += row_h + row_gap;
                }
                if !items.is_empty() {
                    y -= row_gap;
                }
            }
        }
        (out, y)
    }

    pub fn airing_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let hb = self.header_bottom();
        if y < hb {
            return;
        }
        let (cells, _) = self.airing_cells();
        let top = hb - self.scroll_y;
        for cell in cells {
            let rect = Rect::new(cell.x, top + cell.y, cell.w, cell.h);
            if rect.contains(x, y) {
                if let AiringRow::Item { idx, in_library } = cell.row {
                    if let Some(mid) = in_library {
                        if self.airing_bell_rect(&cell, top + cell.y).contains(x, y) {
                            self.toggle_airing_notify(mid, db);
                            return;
                        }
                        if let Ok(Some(m)) = db.get_manga_by_id(mid) {
                            self.open_manga_detail(m, db);
                            return;
                        }
                    }
                    if let Some(e) = self.airing_schedule.as_ref().and_then(|r| r.as_ref().ok()).and_then(|v| v.get(idx)) {
                        let title = e.title.clone();
                        self.open_third_party_title(title, 1, db);
                    }
                }
                return;
            }
        }
    }

    // =========================================================================
    // #5: Scraper-Free Browse Discovery (`Screen::Discover`, opt-in)
    // =========================================================================

    pub fn discover_is_anime(&self) -> bool {
        self.discover.media == Media::Anime
    }

    pub fn discover_media_index(&self) -> usize {
        match self.discover.media {
            Media::Anime => 1,
            Media::Novel => 2,
            Media::Manga => 0,
        }
    }

    pub fn discover_banner_shown(&self) -> bool {
        self.settings.third_party_discovery
    }

    pub fn open_discover(&mut self) {
        self.open_discover_with_db(None);
    }

    pub fn open_discover_with_db(&mut self, db: Option<&MangaDb>) {
        let media = match self.kind() {
            1 => Media::Anime,
            2 => Media::Novel,
            _ => Media::Manga,
        };
        let need_fetch = self.discover.items.is_empty() || self.discover.media != media;
        self.discover.media = media;
        if media != Media::Anime && self.discover.kind == DiscoverKind::Seasonal {
            self.discover.kind = DiscoverKind::Popular;
        } else if media == Media::Anime && self.discover.kind == DiscoverKind::Popular {
            self.discover.kind = DiscoverKind::Seasonal;
        }
        self.push_screen(Screen::Discover);
        if need_fetch {
            self.discover_load_page1(db);
        }
    }

    pub fn discover_tabs(&self) -> Vec<(DiscoverKind, &'static str)> {
        if self.discover.media == Media::Anime {
            vec![
                (DiscoverKind::Trending, self.tr("Trending")),
                (DiscoverKind::Seasonal, self.tr("This Season")),
                (DiscoverKind::TopRated, self.tr("Top Rated")),
            ]
        } else {
            vec![
                (DiscoverKind::Trending, self.tr("Trending")),
                (DiscoverKind::Popular, self.tr("Popular")),
                (DiscoverKind::TopRated, self.tr("Top Rated")),
            ]
        }
    }

    pub fn discover_switch_kind(&mut self, kind: DiscoverKind) {
        self.discover_switch_kind_with_db(kind, None);
    }

    pub fn discover_switch_kind_with_db(&mut self, kind: DiscoverKind, db: Option<&MangaDb>) {
        if self.discover.kind == kind && !self.discover.items.is_empty() {
            return;
        }
        self.discover.kind = kind;
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        self.discover_load_page1(db);
    }

    pub fn discover_switch_media(&mut self, media: Media) {
        self.discover_switch_media_with_db(media, None);
    }

    pub fn discover_switch_media_with_db(&mut self, media: Media, db: Option<&MangaDb>) {
        if self.discover.media == media {
            return;
        }
        self.discover.media = media;
        if media != Media::Anime && self.discover.kind == DiscoverKind::Seasonal {
            self.discover.kind = DiscoverKind::Popular;
        } else if media == Media::Anime && self.discover.kind == DiscoverKind::Popular {
            self.discover.kind = DiscoverKind::Seasonal;
        }
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        self.discover_load_page1(db);
    }

    /// Loads page 1 of the active Discover chart from SQLite if fresh (< 2h), else fetches upstream.
    fn discover_load_page1(&mut self, db: Option<&MangaDb>) {
        if let Some(db) = db {
            let now_ms = self.tracking_now();
            let key = discover_cache_key(self.discover.kind, self.discover.media, now_ms);
            if let Some((ts, raw)) = db.get_third_party_cache(&key) {
                if now_ms.saturating_sub(ts) < DISCOVER_TTL_MS {
                    if let Ok((items, has_more)) = serde_json::from_str::<(Vec<DiscoverItem>, bool)>(&raw) {
                        if !items.is_empty() {
                            self.discover.ticket += 1;
                            self.discover.loading = false;
                            self.discover.error = None;
                            self.discover.retry_after_ms = 0;
                            self.discover.items = items;
                            self.discover.page = 1;
                            self.discover.has_more = has_more;
                            return;
                        }
                    }
                }
            }
        }
        self.discover_fetch(1);
    }

    pub fn discover_fetch(&mut self, page: u32) {
        self.discover.ticket += 1;
        let ticket = self.discover.ticket;
        self.discover.loading = true;
        self.discover.error = None;
        self.discover.retry_after_ms = 0;
        if page <= 1 {
            self.discover.items.clear();
            self.discover.page = 0;
            self.discover.has_more = false;
        }
        let season = (self.discover.kind == DiscoverKind::Seasonal && self.discover.media == Media::Anime).then(|| {
            let (s, y) = extras::current_anime_season(self.tracking_now());
            (s.to_string(), y)
        });
        self.cmds.push(AppCmd::Tracking(Job::FetchDiscover {
            kind: self.discover.kind,
            media: self.discover.media,
            page,
            season,
            ticket,
        }));
    }

    pub fn discover_maybe_load_more(&mut self) {
        if self.screen != Screen::Discover || self.discover.loading || !self.discover.has_more {
            return;
        }
        if self.discover.retry_after_ms > 0 && self.tracking_now() < self.discover.retry_after_ms as i64 {
            return;
        }
        if self.max_scroll > 0.0 && self.scroll_y >= self.max_scroll - 260.0 * self.density {
            let next = self.discover.page + 1;
            self.discover_fetch(next);
        }
    }

    pub(crate) fn on_discover_loaded(
        &mut self,
        ticket: u64,
        kind: DiscoverKind,
        media: Media,
        page: u32,
        result: Result<(Vec<DiscoverItem>, bool), String>,
        db: &MangaDb,
    ) {
        if self.discover.ticket != ticket || self.discover.kind != kind || self.discover.media != media {
            return;
        }
        self.discover.loading = false;
        match result {
            Ok((mut items, has_more)) => {
                if page <= 1 {
                    if !items.is_empty() {
                        let now_ms = self.tracking_now();
                        let key = discover_cache_key(kind, media, now_ms);
                        if let Ok(raw) = serde_json::to_string(&(&items, has_more)) {
                            let _ = db.put_third_party_cache(&key, now_ms, &raw);
                        }
                    }
                    self.discover.items = items;
                } else {
                    let existing: HashSet<i64> = self.discover.items.iter().map(|x| x.anilist_id).collect();
                    items.retain(|x| !existing.contains(&x.anilist_id));
                    self.discover.items.extend(items);
                }
                self.discover.page = page;
                self.discover.has_more = has_more;
                self.discover.error = None;
                self.discover.retry_after_ms = 0;
            }
            Err(why) => {
                self.discover.error = Some(why);
                if page > 1 {
                    // Back off for 10 s after a pagination error (e.g. 429 or offline) so
                    // scrolling near the bottom never retries in a tight loop.
                    self.discover.retry_after_ms = (self.tracking_now().max(0) as u64).saturating_add(10_000);
                }
            }
        }
    }

    /// Top control strip geometry on `Screen::Discover`: `(chart_tabs_rect, media_switch_rect)`.
    /// On narrow phones (< 520 dp), stacks `[Manga | Anime]` above `[Trending | This Season | Top Rated]`
    /// matching Library/Updates/Browse so labels never clip or crowd; on wide screens sits side-by-side.
    pub fn discover_controls_rect(&self) -> (Rect, Rect) {
        let d = self.density;
        let x0 = self.content_left() + gp::SIDE_DP * d;
        let avail = (self.content_width() - 2.0 * gp::SIDE_DP * d).max(160.0 * d);
        let y0 = self.header_bottom() + gp::PAGE_TOP_DP * d;
        let h = gp::SEG_H_DP * d;
        if self.content_width() / d < 520.0 {
            let media_rect = Rect::new(x0, y0, avail, h);
            let seg_rect = Rect::new(x0, y0 + h + 10.0 * d, avail, h);
            (seg_rect, media_rect)
        } else {
            let media_w = 270.0 * d;
            let gap = 14.0 * d;
            let seg_w = (avail - media_w - gap).max(200.0 * d);
            (Rect::new(x0, y0, seg_w, h), Rect::new(x0 + seg_w + gap, y0, media_w, h))
        }
    }

    pub fn discover_grid_top(&self) -> f32 {
        let (seg, media) = self.discover_controls_rect();
        let bottom = (seg.y + seg.h).max(media.y + media.h);
        bottom + 8.0 * self.density
    }

    pub fn discover_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let (seg, media_btn) = self.discover_controls_rect();
        if seg.contains(x, y) {
            let tabs = self.discover_tabs();
            if !tabs.is_empty() {
                let idx = (((x - seg.x) / seg.w) * tabs.len() as f32).floor().clamp(0.0, (tabs.len() - 1) as f32) as usize;
                self.discover_switch_kind_with_db(tabs[idx].0, Some(db));
            }
            return;
        }
        if media_btn.contains(x, y) {
            let idx = (((x - media_btn.x) / media_btn.w) * 3.0).floor().clamp(0.0, 2.0) as usize;
            let next = match idx {
                1 => Media::Anime,
                2 => Media::Novel,
                _ => Media::Manga,
            };
            self.discover_switch_media_with_db(next, Some(db));
            return;
        }
        let top = self.discover_grid_top();
        if y < top {
            return;
        }
        if self.discover.error.is_some() && self.discover.items.is_empty() {
            self.discover_fetch(1);
            return;
        }
        if let Some(idx) = self.hit_manga_grid(x, y, top, self.discover.items.len(), true) {
            if let Some(it) = self.discover.items.get(idx).cloned() {
                self.open_third_party_title(it.title, it.media, db);
            }
        }
    }
}
