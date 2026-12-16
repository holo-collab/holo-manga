//! Big-screen mode: the Browse tab (the installed sites as tiles, manga sites then anime sites)
//! and a site's own page (its list as the same grid of covers). The normal Browse page shows
//! one side at a time and is not touched.
#![allow(dead_code)]

use super::big_parts::{browse_list_geom, grid_geom, list_geom};
use super::big_updates::BUTTON_ID;
use super::*;

#[derive(Clone, Debug, Default)]
pub struct BrowseState {}

/// One site's row and where it is now (scrolled).
pub struct BrowseTile {
    pub source: SourceInfo,
    pub rect: Rect,
}

pub struct BrowseLayout {
    pub tiles: Vec<BrowseTile>,
    /// "MANGA SITES" and "ANIME SITES" with where their headings sit now.
    pub labels: Vec<(&'static str, Rect)>,
    /// Where the last row's room ends, before scrolling.
    pub end: f32,
}

impl AppState {
    /// The compact two-column extension list of the Browse tab: manga sites, then anime sites.
    /// Torrentio's sources are in `sources` only while the add-on is downloaded, so they are here
    /// only then.
    pub fn bs_browse_layout(&self) -> BrowseLayout {
        let g = browse_list_geom(self.window_w(), self.height);
        let mut y = g.top;
        let (mut tiles, mut labels) = (Vec::new(), Vec::new());
        for (kind, name) in [(0, "MANGA SITES"), (1, "ANIME SITES")] {
            let sites = self.filtered_sources_of(kind);
            if sites.is_empty() {
                continue;
            }
            labels.push((name, Rect::new(g.left, y - self.big.scroll, g.total_w, g.section_h)));
            y += g.section_h + g.section_gap;
            let n = sites.len();
            for (i, source) in sites.into_iter().enumerate() {
                let (col, row) = (i % g.cols, i / g.cols);
                let rect = Rect::new(
                    g.left + col as f32 * (g.row_w + g.gap_x),
                    y + row as f32 * (g.row_h + g.gap_y) - self.big.scroll,
                    g.row_w,
                    g.row_h,
                );
                tiles.push(BrowseTile { source, rect });
            }
            let rows = n.div_ceil(g.cols) as f32;
            y += rows * g.row_h + (rows - 1.0) * g.gap_y + g.group_gap;
        }
        BrowseLayout { tiles, labels, end: y }
    }

    pub(crate) fn bs_browse_targets(&self) -> Vec<Target> {
        let lay = self.bs_browse_layout();
        if lay.tiles.is_empty() {
            return vec![Target { id: BUTTON_ID, rect: self.bs_state_button() }];
        }
        let area = self.big_content_rect();
        lay.tiles
            .iter()
            .filter(|t| t.rect.y + t.rect.h > area.y && t.rect.y < area.y + area.h)
            .map(|t| Target { id: t.source.id as u64, rect: t.rect })
            .collect()
    }

    pub(crate) fn bs_browse_press(&mut self, b: PadButton, _now_ms: u64, db: &MangaDb) -> bool {
        match b {
            PadButton::A => {
                let Some(t) = self.big_focus_target() else { return true };
                if t.id == BUTTON_ID {
                    self.open_extensions_tab();
                    return true;
                }
                let site = self.bs_browse_layout().tiles.into_iter().map(|t| t.source).find(|s| s.id as u64 == t.id);
                if let Some(site) = site {
                    // A site of the other side: the whole app moves to that side first.
                    if site.kind != self.kind() {
                        self.set_media_kind(if site.kind == 1 { MediaKind::Anime } else { MediaKind::Manga }, db);
                    }
                    self.open_source(site);
                }
                true
            }
            PadButton::X => {
                self.big_open_search(None, db);
                true
            }
            // The normal app's Extensions page of Browse: where an extension is installed.
            PadButton::Y => {
                self.open_extensions_tab();
                true
            }
            _ => false,
        }
    }

    pub(crate) fn bs_browse_hints(&self) -> Vec<(PadButton, &'static str)> {
        vec![(PadButton::A, self.tr("Open")), (PadButton::B, self.tr("Back")), (PadButton::X, self.tr("Search")), (PadButton::Y, self.tr("Extensions")), (PadButton::Menu, self.tr("Menu"))]
    }

    pub(crate) fn bs_browse_scroll_room(&self) -> ScrollRoom {
        let area = self.big_content_rect();
        ScrollRoom { max: (self.bs_browse_layout().end - (area.y + area.h)).max(0.0), area }
    }

    // ---- A site's page ----

    /// What the site's page shows now.
    pub fn bs_site_phase(&self) -> SitePhase {
        if !self.browse_items.is_empty() {
            SitePhase::Tiles
        } else if self.browse_loading {
            SitePhase::Loading
        } else if self.browse_error.is_some() {
            SitePhase::Failed
        } else {
            SitePhase::Empty
        }
    }

    /// A failed page's words, the normal page's: the headline, the one reason line and the button.
    pub fn bs_site_state_words(&self) -> Option<(String, String, &'static str)> {
        let (head, why) = self.browse_error_words()?;
        Some((head, why, self.tr("Try again")))
    }

    /// The words searched on this site, when the page shows a search's results. They get a
    /// line of their own above the covers, so the host's search box is not used here.
    pub fn bs_site_query(&self) -> Option<&str> {
        let q = self.browse_query.trim();
        (self.browse_feed == BrowseFeed::Search && !q.is_empty()).then_some(q)
    }

    /// How far the covers sit lower for the query/filter line: the line has the same room under
    /// the top bar as a section heading on Browse, and the same gap under it.
    pub fn bs_site_query_room(&self) -> f32 {
        if self.bs_site_query_words().is_none() {
            return 0.0;
        }
        let (g, l) = (grid_geom(self.window_w(), self.height), list_geom(self.window_w(), self.height));
        l.top + l.section_h + g.gap_y - g.top
    }

    /// Where the query line sits now (scrolled with the covers).
    pub fn bs_site_query_rect(&self) -> Rect {
        let (g, l) = (grid_geom(self.window_w(), self.height), list_geom(self.window_w(), self.height));
        let used = g.cols as f32 * g.tile_w + (g.cols as f32 - 1.0) * g.gap_x;
        Rect::new(g.left, l.top - self.big.scroll, used, l.section_h)
    }

    /// Where site tile `i` sits now.
    pub fn bs_site_tile_rect(&self, i: usize) -> Rect {
        let mut r = grid_geom(self.window_w(), self.height).tile_rect(i, self.big.scroll);
        r.y += self.bs_site_query_room();
        r
    }

    pub(crate) fn bs_site_targets(&self) -> Vec<Target> {
        match self.bs_site_phase() {
            SitePhase::Loading => Vec::new(),
            SitePhase::Failed | SitePhase::Empty => vec![Target { id: BUTTON_ID, rect: self.bs_state_button() }],
            SitePhase::Tiles => {
                let area = self.big_content_rect();
                (0..self.browse_items.len())
                    .map(|i| (i, self.bs_site_tile_rect(i)))
                    .filter(|(_, r)| r.y + r.h > area.y && r.y < area.y + area.h)
                    .map(|(i, r)| Target { id: i as u64, rect: r })
                    .collect()
            }
        }
    }

    /// With the highlight in the last two rows of the site's list, asks for the next page.
    pub(crate) fn bs_site_more(&mut self) {
        let n = self.browse_items.len();
        if n == 0 || !self.browse_has_next || self.browse_loading {
            return;
        }
        let Some(t) = self.big_focus_target() else { return };
        let cols = grid_geom(self.window_w(), self.height).cols;
        let rows = n.div_ceil(cols);
        if t.id != BUTTON_ID && (t.id as usize / cols) + 2 >= rows {
            self.load_more_browse();
        }
    }

    pub(crate) fn bs_site_press(&mut self, b: PadButton, _now_ms: u64, db: &MangaDb) -> bool {
        match b {
            // The move is the engine's; this only looks at where the highlight landed.
            PadButton::Pad(d) => {
                self.big_move(d);
                self.bs_site_more();
                true
            }
            PadButton::LT | PadButton::RT => {
                self.big_page_jump(b == PadButton::RT);
                self.bs_site_more();
                true
            }
            PadButton::A => {
                let Some(t) = self.big_focus_target() else { return true };
                match self.bs_site_phase() {
                    SitePhase::Failed if t.id == BUTTON_ID => {
                        // Nothing loaded: ask for the first page again, as the normal page's
                        // Try again does. (`retry_browse` only asks for a page after the first,
                        // and a page after the first failing keeps its tiles, so the next
                        // press near the end asks again by itself.)
                        let (feed, query) = (self.browse_feed, self.browse_query.clone());
                        self.set_browse_feed(feed, query);
                    }
                    SitePhase::Empty if t.id == BUTTON_ID => {
                        let site = self.active_source.clone();
                        self.big_open_search(site, db);
                    }
                    SitePhase::Tiles => {
                        if let Some(item) = self.browse_items.get(t.id as usize).cloned() {
                            self.open_manga_detail(item, db);
                        }
                    }
                    _ => {}
                }
                true
            }
            PadButton::X => {
                let (site, words) = (self.active_source.clone(), self.bs_site_query().map(str::to_string));
                self.big_open_search(site, db);
                // With words already searched, the box opens holding them, to change.
                if let Some(q) = words.filter(|_| self.screen == Screen::GlobalSearch) {
                    self.global_query = q;
                    self.bs_search_show_field(true);
                }
                true
            }
            // On a cover, the same list a home cover gives (with a row for the site's own
            // list); on the buttons of an empty or failed page, the site's list.
            PadButton::Y => {
                let item = match (self.bs_site_phase(), self.big_focus_target()) {
                    (SitePhase::Tiles, Some(t)) => self.browse_items.get(t.id as usize).cloned(),
                    _ => None,
                };
                match item {
                    Some(m) => self.big_open_options(OptionsFor::Title(m)),
                    None if self.bs_site_phase() == SitePhase::Failed => self.big_open_options(OptionsFor::SiteError),
                    None => self.big_open_options(OptionsFor::Site),
                }
                true
            }
            PadButton::View => {
                self.open_source_filters();
                true
            }
            _ => false,
        }
    }

    pub(crate) fn bs_site_hints(&self) -> Vec<(PadButton, &'static str)> {
        let x = if self.bs_site_query().is_some() { self.tr("Edit search") } else { self.tr("Search") };
        let a = match self.bs_site_phase() {
            SitePhase::Failed => self.tr("Try again"),
            SitePhase::Empty => self.tr("Search"),
            _ => self.tr("Open"),
        };
        vec![(PadButton::A, a), (PadButton::B, self.tr("Back")), (PadButton::X, x), (PadButton::Y, self.tr("Options")), (PadButton::Menu, self.tr("Menu"))]
    }

    /// The heading over a search's or filter's results: the words, and the site they were asked of.
    pub fn bs_site_query_words(&self) -> Option<String> {
        let q = self.bs_site_query();
        let filtered = self.filters_changed();
        if q.is_none() && !filtered {
            return None;
        }
        let site = self.active_source.as_ref().map(|s| s.name.as_str()).filter(|n| !n.is_empty());
        Some(match (q, filtered, site) {
            (Some(q), true, Some(n)) => crate::i18n::interpolate(self.tr("Results for {query} on {site} · Filtered"), &[("query", q), ("site", n)]),
            (Some(q), true, None) => crate::i18n::interpolate(self.tr("Results for {query} · Filtered"), &[("query", q)]),
            (Some(q), false, Some(n)) => crate::i18n::interpolate(self.tr("Results for {query} on {site}"), &[("query", q), ("site", n)]),
            (Some(q), false, None) => crate::i18n::interpolate(self.tr("Results for {query}"), &[("query", q)]),
            (None, true, Some(n)) => crate::i18n::interpolate(self.tr("Filtered results on {site}"), &[("site", n)]),
            (None, true, None) => self.tr("Filtered results").to_string(),
            (None, false, _) => unreachable!(),
        })
    }

    pub(crate) fn bs_site_scroll_room(&self) -> ScrollRoom {
        let area = self.big_content_rect();
        let g = grid_geom(self.window_w(), self.height);
        ScrollRoom { max: (g.content_h(self.browse_items.len()) + self.bs_site_query_room() - area.h).max(0.0), area }
    }
}

/// What a site's page shows: its tiles, or why it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SitePhase {
    Tiles,
    Loading,
    Failed,
    Empty,
}

/// Made-up sites for the samples and the tests.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn sample_sites() -> Vec<SourceInfo> {
    let site = |id: i64, name: &str, lang: &str, kind: i32| SourceInfo { id, name: name.into(), lang: lang.into(), kind, supports_latest: true, ..Default::default() };
    vec![
        site(101, "Sample Reader", "en", 0),
        site(102, "Placeholder Scans", "en", 0),
        site(103, "Lorem Manga", "en", 0),
        site(104, "Another Placeholder Site With A Long Name", "en", 0),
        site(105, "Example Library", "all", 0),
        site(106, "Test Chapters", "en", 0),
        site(107, "Dummy Comics", "en", 0),
        site(201, "Sample Anime", "en", 1),
        site(202, "Placeholder Streams", "en", 1),
        site(203, "Lorem Episodes", "all", 1),
    ]
}

/// A site's items: made-up titles, the fourth very long.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn sample_items(source_id: i64, n: usize) -> Vec<MangaItem> {
    (0..n)
        .map(|i| MangaItem {
            source_id,
            url: format!("/item/{i}"),
            title: if i == 3 { "A very long placeholder title that does not fit in its bar at all".to_string() } else { format!("Sample title {}", i + 1) },
            ..Default::default()
        })
        .collect()
}

/// The state for one of this page's samples.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn browse_sample(kind: super::big_samples::BigKind, s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    use super::big_samples::BigKind;
    if !matches!(kind, BigKind::Browse | BigKind::BrowseNoSites | BigKind::Site | BigKind::SiteLoading | BigKind::SiteFailed | BigKind::SiteEmpty | BigKind::SiteSearched) {
        return None;
    }
    let (db, mut st) = super::modal_samples::base(s);
    st.screen = Screen::Main(MainTab::Browse);
    if kind != BigKind::BrowseNoSites {
        st.on_sources_loaded(sample_sites());
    }
    if matches!(kind, BigKind::Site | BigKind::SiteLoading | BigKind::SiteFailed | BigKind::SiteEmpty | BigKind::SiteSearched) {
        let site = st.sources[0].clone();
        st.open_source(site);
        st.take_cmds();
        st.browse_loading = kind == BigKind::SiteLoading;
        match kind {
            BigKind::Site | BigKind::SiteSearched => {
                if kind == BigKind::SiteSearched {
                    st.browse_feed = BrowseFeed::Search;
                    st.browse_query = "jan".into();
                }
                st.browse_items = sample_items(101, 14);
                st.browse_has_next = false;
            }
            BigKind::SiteFailed => st.browse_error = Some("Failed to connect to the site (timed out)".into()),
            _ => {}
        }
    }
    Some((db, st))
}
