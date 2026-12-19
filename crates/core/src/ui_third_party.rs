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
use super::ui_bulk_migrate::title_match;
use super::ui_tracking::{media_of, tracker_name_or_empty};
use super::*;
use holo_track::extras::{self, AiringEntry, DiscoverItem, DiscoverKind, RemoteListItem, TitleMetadata};
use holo_track::{Job, Media, Status, trackers};

/// Metadata cache TTL: 24 hours in ms.
const TITLE_META_TTL_MS: i64 = 24 * 60 * 60 * 1000;
/// Airing schedule cache TTL: 30 minutes in ms.
const AIRING_TTL_MS: i64 = 30 * 60 * 1000;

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
            items: Vec::new(),
        }
    }
}

/// Carousel layout constants for Related / Recommendations strips on Title Detail.
pub const DETAIL_CAROUSEL_CARD_W_DP: f32 = 96.0;
pub const DETAIL_CAROUSEL_COVER_H_DP: f32 = 134.0;
pub const DETAIL_CAROUSEL_GAP_DP: f32 = 10.0;
pub const DETAIL_CAROUSEL_TEXT_H_DP: f32 = 46.0;
pub const DETAIL_CAROUSEL_TOTAL_H_DP: f32 = gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP + DETAIL_CAROUSEL_COVER_H_DP + DETAIL_CAROUSEL_TEXT_H_DP;

/// Row height on `Screen::AiringSchedule`.
pub const AIRING_ROW_H_DP: f32 = 72.0;
pub const AIRING_HDR_H_DP: f32 = 34.0;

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
        let want_kind = if item.media == 1 { MediaKind::Anime } else { MediaKind::Manga };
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
                end: PageEnd::Value(self.tr(if anime { "Anime" } else { "Manga" }).into()),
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
    // #4: Title Detail Enrichment (Opt-in: `third_party_metadata` / `third_party_airing`)
    // =========================================================================

    /// Triggers an opt-in AniList metadata lookup for `manga` if enabled and cache is missing/stale.
    /// Zero API calls when both `third_party_metadata` and `third_party_airing` are off.
    pub(crate) fn request_title_meta_if_needed(&mut self, manga: &MangaItem, db: &MangaDb) {
        let want_meta = self.settings.third_party_metadata;
        let want_airing = self.settings.third_party_airing && manga.kind == 1;
        if (!want_meta && !want_airing) || manga.is_private {
            self.detail_meta = None;
            self.detail_meta_loading = false;
            return;
        }
        self.detail_rel_scroll = 0.0;
        self.detail_rec_scroll = 0.0;
        let now = self.tracking_now();
        if let Some(cached) = db.get_third_party_meta(manga.id) {
            let fresh = now.saturating_sub(cached.fetched_at) < TITLE_META_TTL_MS;
            self.detail_meta = Some(cached);
            if fresh {
                self.detail_meta_loading = false;
                return;
            }
        } else {
            self.detail_meta = None;
        }
        let cids = holo_track::store::cross_ids_for_manga(db.conn(), manga.id).unwrap_or_default();
        self.detail_meta_ticket += 1;
        let ticket = self.detail_meta_ticket;
        self.detail_meta_loading = true;
        self.cmds.push(AppCmd::Tracking(Job::FetchTitleMeta {
            manga_id: manga.id,
            media: media_of(manga),
            anilist_id: cids.anilist,
            mal_id: cids.mal,
            title: manga.title.clone(),
            ticket,
        }));
    }

    pub(crate) fn on_title_meta_loaded(
        &mut self,
        ticket: u64,
        manga_id: i64,
        result: Result<Option<TitleMetadata>, String>,
        db: &MangaDb,
    ) {
        if let Ok(Some(meta)) = &result {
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
        if self.detail_meta_ticket != ticket {
            return;
        }
        self.detail_meta_loading = false;
        if self.detail_manga.as_ref().is_some_and(|m| m.id == manga_id) {
            if let Ok(Some(meta)) = result {
                self.detail_meta = Some(meta);
            }
        }
    }

    /// Banner `(cover_key, url)` for the open title when `third_party_metadata` is enabled.
    pub fn title_banner_info(&self) -> Option<(String, String)> {
        if !self.settings.third_party_metadata {
            return None;
        }
        let meta = self.detail_meta.as_ref()?;
        if meta.banner_url.is_empty() {
            return None;
        }
        Some((format!("meta_ban:{}", meta.anilist_id), meta.banner_url.clone()))
    }

    /// High-res fallback cover URL from AniList when `third_party_metadata` is enabled and local cover is missing.
    pub fn title_fallback_cover_url(&self) -> Option<(String, String)> {
        if !self.settings.third_party_metadata {
            return None;
        }
        let meta = self.detail_meta.as_ref()?;
        if meta.cover_url.is_empty() {
            return None;
        }
        Some((format!("meta_cov:{}", meta.anilist_id), meta.cover_url.clone()))
    }

    /// Compact metadata + airing countdown line for Title Detail (returns `None` when opt-in settings are off).
    pub fn title_extra_meta_line(&self) -> Option<String> {
        let meta = self.detail_meta.as_ref()?;
        let anime = self.detail_manga.as_ref().is_some_and(|m| m.kind == 1);
        let mut parts: Vec<String> = Vec::new();
        if self.settings.third_party_metadata {
            if let Some(score) = meta.average_score.filter(|s| *s > 0) {
                parts.push(format!("\u{2605} {:.1}", score as f32 / 10.0));
            }
            if meta.total > 0 {
                parts.push(format!("{} {}", meta.total, if anime { "ep" } else { "ch" }));
            }
            if !meta.status.is_empty() {
                let status_lbl = match meta.status.as_str() {
                    "Releasing" => self.tr("Releasing"),
                    "Finished" => self.tr("Finished"),
                    "Not yet released" => self.tr("Not yet released"),
                    "Hiatus" => self.tr("Hiatus"),
                    "Cancelled" => self.tr("Cancelled"),
                    other => other,
                };
                parts.push(status_lbl.to_string());
            }
        }
        if self.settings.third_party_airing && anime {
            if let (Some(ep), Some(at)) = (meta.next_airing_ep, meta.next_airing_at) {
                let now_s = self.tracking_now() / 1000;
                let cd = extras::format_countdown(at, now_s);
                parts.push(format!("Ep {ep} \u{b7} {cd}"));
            }
        }
        if parts.is_empty() { None } else { Some(parts.join(" \u{b7} ")) }
    }

    pub fn title_has_related(&self) -> bool {
        self.settings.third_party_metadata
            && self.detail_meta.as_ref().is_some_and(|m| !m.relations.is_empty())
    }

    pub fn title_has_recs(&self) -> bool {
        self.settings.third_party_metadata
            && self.detail_meta.as_ref().is_some_and(|m| !m.recommendations.is_empty())
    }

    pub fn title_carousel_max(&self, count: usize, avail_w: f32) -> f32 {
        if count == 0 {
            return 0.0;
        }
        let d = self.density;
        let step = (DETAIL_CAROUSEL_CARD_W_DP + DETAIL_CAROUSEL_GAP_DP) * d;
        let total = count as f32 * step - DETAIL_CAROUSEL_GAP_DP * d;
        (total - avail_w).max(0.0)
    }

    /// Taps on Related (`kind == 1`) or Recommendations (`kind == 2`) horizontal carousels on Title Detail.
    pub(crate) fn title_carousel_tap(&mut self, rect: Rect, kind: u8, x: f32, y: f32, db: &MangaDb) -> bool {
        let d = self.density;
        let cards_top = rect.y + (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d;
        if y < cards_top || y > rect.y + rect.h || x < rect.x || x > rect.x + rect.w {
            return false;
        }
        let scroll = if kind == 1 { self.detail_rel_scroll } else { self.detail_rec_scroll };
        let step = (DETAIL_CAROUSEL_CARD_W_DP + DETAIL_CAROUSEL_GAP_DP) * d;
        let card_w = DETAIL_CAROUSEL_CARD_W_DP * d;
        let rel_x = x - rect.x + scroll;
        if rel_x < 0.0 {
            return false;
        }
        let idx = (rel_x / step).floor() as usize;
        if rel_x - idx as f32 * step > card_w {
            return false;
        }
        let picked = self.detail_meta.as_ref().and_then(|meta| {
            if kind == 1 {
                meta.relations.get(idx).map(|r| (r.title.clone(), r.media))
            } else {
                meta.recommendations.get(idx).map(|r| (r.title.clone(), r.media))
            }
        });
        let Some((title, media)) = picked else { return false };
        self.open_third_party_title(title, media, db);
        true
    }

    /// Opens a third-party title (from Related, Recommendations, Airing Schedule, or Discover):
    /// opens it directly if already in the user's library, otherwise launches global search across
    /// installed extensions on the matching Manga/Anime side.
    pub fn open_third_party_title(&mut self, title: String, media: u8, db: &MangaDb) {
        let kind_i32 = if media == 1 { 1 } else { 0 };
        let lib = db.list_library(None, "", kind_i32).unwrap_or_default();
        if let Some(m) = lib.into_iter().find(|m| title_match(&title, &m.title) >= 0.92) {
            self.open_manga_detail(m, db);
            return;
        }
        let want_kind = if media == 1 { MediaKind::Anime } else { MediaKind::Manga };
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
        self.push_screen(Screen::AiringSchedule);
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

    pub(crate) fn on_airing_schedule_loaded(&mut self, ticket: u64, result: Result<Vec<AiringEntry>, String>) {
        if self.airing_ticket != ticket {
            return;
        }
        self.airing_loading = false;
        self.airing_fetched_at = self.tracking_now();
        self.airing_schedule = Some(result);
    }

    /// Groups upcoming anime episodes by local day (`Today`, `Tomorrow`, weekday) for `Screen::AiringSchedule`.
    pub fn airing_rows(&self) -> Vec<AiringRow> {
        let Some(Ok(entries)) = self.airing_schedule.as_ref() else { return Vec::new() };
        let now_ms = self.tracking_now();
        let mut out = Vec::new();
        let mut last_day: Option<i64> = None;
        for (idx, e) in entries.iter().enumerate() {
            let ms = e.airing_at * 1000;
            let day = (ms + self.tz_offset_ms).div_euclid(86_400_000);
            if last_day != Some(day) {
                last_day = Some(day);
                let today = (now_ms + self.tz_offset_ms).div_euclid(86_400_000);
                let heading = if day <= today {
                    self.tr("Today").to_string()
                } else if day == today + 1 {
                    self.tr("Tomorrow").to_string()
                } else {
                    self.day_heading(ms, now_ms)
                };
                out.push(AiringRow::Header(heading));
            }
            let in_lib = self
                .library
                .iter()
                .find(|m| {
                    m.kind == 1
                        && (title_match(&e.title, &m.title) >= 0.90
                            || e.alt_titles.iter().any(|a| title_match(a, &m.title) >= 0.90))
                })
                .map(|m| m.id);
            out.push(AiringRow::Item { idx, in_library: in_lib });
        }
        out
    }

    pub fn airing_countdown(&self, airing_at: i64) -> String {
        extras::format_countdown(airing_at, self.tracking_now() / 1000)
    }

    pub fn airing_row_height(&self, row: &AiringRow) -> f32 {
        let d = self.density;
        match row {
            AiringRow::Header(_) => AIRING_HDR_H_DP * d,
            AiringRow::Item { .. } => AIRING_ROW_H_DP * d,
        }
    }

    pub fn airing_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let hb = self.header_bottom();
        if y < hb {
            return;
        }
        let d = self.density;
        let x0 = self.content_left() + gp::SIDE_DP * d;
        if x < x0 || x > self.content_left() + self.content_width() - gp::SIDE_DP * d {
            return;
        }
        let rows = self.airing_rows();
        let mut cy = hb + 8.0 * d - self.scroll_y;
        for row in rows {
            let h = self.airing_row_height(&row);
            if y >= cy && y < cy + h {
                if let AiringRow::Item { idx, in_library } = row {
                    if let Some(mid) = in_library {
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
            cy += h;
        }
    }

    // =========================================================================
    // #5: Scraper-Free Browse Discovery (`Screen::Discover`, opt-in)
    // =========================================================================

    pub fn discover_is_anime(&self) -> bool {
        self.discover.media == Media::Anime
    }

    pub fn discover_banner_shown(&self) -> bool {
        self.settings.third_party_discovery
    }

    pub fn open_discover(&mut self) {
        let media = if self.kind() == 1 { Media::Anime } else { Media::Manga };
        let need_fetch = self.discover.items.is_empty() || self.discover.media != media;
        self.discover.media = media;
        if media == Media::Manga && self.discover.kind == DiscoverKind::Seasonal {
            self.discover.kind = DiscoverKind::Trending;
        }
        self.push_screen(Screen::Discover);
        if need_fetch {
            self.discover_fetch(1);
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
                (DiscoverKind::TopRated, self.tr("Top Rated")),
            ]
        }
    }

    pub fn discover_switch_kind(&mut self, kind: DiscoverKind) {
        if self.discover.kind == kind && !self.discover.items.is_empty() {
            return;
        }
        self.discover.kind = kind;
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        self.discover_fetch(1);
    }

    pub fn discover_switch_media(&mut self, media: Media) {
        if self.discover.media == media {
            return;
        }
        self.discover.media = media;
        if media == Media::Manga && self.discover.kind == DiscoverKind::Seasonal {
            self.discover.kind = DiscoverKind::Trending;
        }
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        self.discover_fetch(1);
    }

    pub fn discover_fetch(&mut self, page: u32) {
        self.discover.ticket += 1;
        let ticket = self.discover.ticket;
        self.discover.loading = true;
        self.discover.error = None;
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
    ) {
        if self.discover.ticket != ticket || self.discover.kind != kind || self.discover.media != media {
            return;
        }
        self.discover.loading = false;
        match result {
            Ok((mut items, has_more)) => {
                if page <= 1 {
                    self.discover.items = items;
                } else {
                    let existing: HashSet<i64> = self.discover.items.iter().map(|x| x.anilist_id).collect();
                    items.retain(|x| !existing.contains(&x.anilist_id));
                    self.discover.items.extend(items);
                }
                self.discover.page = page;
                self.discover.has_more = has_more;
                self.discover.error = None;
            }
            Err(why) => {
                self.discover.error = Some(why);
            }
        }
    }

    /// Top control strip geometry on `Screen::Discover`: chart segment tabs + Manga/Anime pill.
    pub fn discover_controls_rect(&self) -> (Rect, Rect) {
        let d = self.density;
        let x0 = self.content_left() + gp::SIDE_DP * d;
        let y = self.header_bottom() + 8.0 * d;
        let h = gp::SEG_H_DP * d;
        let media_w = if self.content_width() / d < 460.0 { 74.0 * d } else { 96.0 * d };
        let gap = 8.0 * d;
        let seg_w = (self.content_width() - 2.0 * gp::SIDE_DP * d - media_w - gap).max(120.0 * d);
        (Rect::new(x0, y, seg_w, h), Rect::new(x0 + seg_w + gap, y, media_w, h))
    }

    pub fn discover_grid_top(&self) -> f32 {
        let (seg, _) = self.discover_controls_rect();
        seg.y + seg.h + 12.0 * self.density
    }

    pub fn discover_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let (seg, media_btn) = self.discover_controls_rect();
        if seg.contains(x, y) {
            let tabs = self.discover_tabs();
            if !tabs.is_empty() {
                let idx = (((x - seg.x) / seg.w) * tabs.len() as f32).floor().clamp(0.0, (tabs.len() - 1) as f32) as usize;
                self.discover_switch_kind(tabs[idx].0);
            }
            return;
        }
        if media_btn.contains(x, y) {
            let next = if self.discover.media == Media::Manga { Media::Anime } else { Media::Manga };
            self.discover_switch_media(next);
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
