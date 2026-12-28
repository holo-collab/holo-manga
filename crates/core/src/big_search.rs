//! Big-screen mode: Search. A text box at the top (the host's ordinary text field, laid over the
//! box this page draws), the app's own keyboard under it while the person types, and under the
//! box the results as cover tiles from the home grid, in sections: your library first, then each
//! site in the order the normal Search page puts them.
#![allow(dead_code)]

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BigSearchKind {
    #[default]
    All,
    Manga,
    Anime,
}

#[derive(Clone, Debug, Default)]
pub struct SearchState {
    /// Searching one site (the Site page's Search) instead of the library and every site.
    pub site: Option<SourceInfo>,
    /// Filter for global search: All (Manga & Anime), Manga only, or Anime only.
    pub kind: BigSearchKind,
    /// Library entries from the opposite side (`1 - self.kind()`), loaded on open so All/switched filters match both.
    pub other_library: Vec<MangaItem>,
    /// The words last searched for: what the library part of the results answers.
    pub asked: Option<String>,
    /// Where the results stood when a title was opened: that tile's id and the scroll.
    pub opened: Option<(u64, f32)>,
}

use super::big_parts::{grid_geom, hints_geom, keyboard_geom, list_geom, state_geom};
use super::*;

/// What the page shows under the box.
#[derive(Clone, Debug, PartialEq)]
pub enum SearchView {
    /// Nothing asked yet.
    Idle,
    /// Asked, every site still working (how many sites).
    Searching(usize),
    /// Asked, answered, nothing found (the words).
    Nothing(String),
    /// Covers to show.
    Results,
}

/// The results laid out in sections: a line of words, then rows of covers.
#[derive(Clone, Debug, Default)]
pub struct SearchLayout {
    pub items: Vec<MangaItem>,
    /// Each cover's id, in the order of `items`: from the title's site and address, so it stays
    /// the same when another site's answer comes in above it.
    pub ids: Vec<u64>,
    pub labels: Vec<(Rect, String)>,
    /// Each cover's rect and its place in `items`.
    pub tiles: Vec<(Rect, usize)>,
    /// From the top of the room under the box to the foot of the last row, with the padding.
    pub content_h: f32,
}

pub const SEARCH_EMPTY: (&str, &str) = ("Search your library and the sites", "");
pub const SEARCH_EDIT: &str = "Edit search";
pub const SEARCH_LIBRARY: &str = "In your library";

/// "0 sites", "1 site", "5 sites".
pub fn site_count_words(n: usize) -> String {
    format!("{n} {}", if n == 1 { "site" } else { "sites" })
}

const FIELD_ID: u64 = 1;
const BUTTON_ID: u64 = 2;
const TILE_ID: u64 = 1 << 62;

/// A result cover's id: named by what it is (library or site, source, address), never by its place.
fn tile_id(in_library: bool, item: &MangaItem) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (in_library, item.source_id, &item.url).hash(&mut h);
    TILE_ID | (h.finish() & (TILE_ID - 1))
}

/// The page's text box, and the line of text inside it that the host's text field is laid over.
pub fn big_search_field_rects(w: f32, h: f32) -> (Rect, Rect) {
    let f = keyboard_geom(w, h).field;
    let inset = grid_geom(w, h).gap_x;
    (f, Rect::new(f.x + inset, f.y, f.w - 2.0 * inset, f.h))
}

impl AppState {
    /// The text box is wanted while the page shows it: not under the side menu, whose dim and
    /// panel the host's text would be drawn over.
    fn bs_search_field_wanted(&self) -> bool {
        self.big_on() && self.screen == Screen::GlobalSearch && matches!(self.big_layer(), None | Some(BigLayer::Keyboard))
    }

    /// Shows the host's text field over the page's box; `focus` lets it take typing.
    pub(crate) fn bs_search_show_field(&mut self, focus: bool) {
        let (w, h) = (self.window_w(), self.height);
        let (_, line) = big_search_field_rects(w, h);
        let hint = match &self.big.search.site {
            Some(s) => format!("Search {}...", s.name),
            None => "Search all sources...".to_string(),
        };
        let initial = self.global_query.clone();
        self.search_active = true;
        self.search_text = initial.clone();
        self.search_wait = None;
        self.cmds.push(AppCmd::ShowInlineSearch {
            show: true,
            focus,
            initial,
            hint,
            top_px: line.y.round() as i32,
            height_px: line.h.round() as i32,
            left_px: line.x.round() as i32,
            right_px: (w - line.x - line.w).round() as i32,
        });
    }

    /// What `sync_inline_search` does on the big Search page: the box shows (keyboard down unless
    /// it is open) or, with the side menu over it, goes.
    pub(crate) fn big_search_sync_inline(&mut self) {
        if self.bs_search_field_wanted() {
            self.bs_search_show_field(self.big.keyboard.is_some());
        } else {
            self.close_inline_search();
        }
    }

    /// Brings the text box in line with the page: away while the menu is over it, back after.
    /// The drawing calls this every frame; it does nothing when nothing changed.
    pub fn big_search_field_sync(&mut self) {
        if self.big_on() && self.screen == Screen::GlobalSearch && self.bs_search_field_wanted() != self.search_active {
            self.big_search_sync_inline();
        }
    }

    /// Opens Search: a fresh page and box, and the keyboard. With a site the words go to that
    /// site's own Search.
    pub(crate) fn bs_open_search(&mut self, site: Option<SourceInfo>, db: &MangaDb) {
        if !self.big_on() {
            return;
        }
        let kind = if site.is_some() {
            BigSearchKind::All
        } else {
            match self.big_tab() {
                Some(BigTab::Manga) => BigSearchKind::Manga,
                Some(BigTab::Anime) => BigSearchKind::Anime,
                _ => BigSearchKind::All,
            }
        };
        let other_library = if site.is_none() {
            let cur = self.kind();
            let mut out = Vec::new();
            for k in [0, 1, 2] {
                if k != cur {
                    out.extend(library_list(db, k, self.settings.dedup_chapters, false));
                }
            }
            out
        } else {
            Vec::new()
        };
        self.big.search = SearchState { site, kind, other_library, ..Default::default() };
        self.global_query.clear();
        self.global_results.clear();
        self.search_row_offsets.clear();
        self.search_pinned_only = false;
        self.big.scroll = 0.0;
        self.big.scroll_to = 0.0;
        self.big.focus = None;
        if self.screen != Screen::GlobalSearch {
            self.push_screen(Screen::GlobalSearch);
        }
        self.big_open_keyboard(KeyboardFor::Search);
    }

    /// The words were submitted (Done, Enter, the Menu button). True when this page dealt with
    /// them: a site's search goes to that site's grid. Otherwise the normal global search runs.
    pub(crate) fn big_search_submit(&mut self, q: &str) -> bool {
        if !self.big_on() || self.screen != Screen::GlobalSearch {
            return false;
        }
        self.big_close_keyboard();
        if let Some(site) = self.big.search.site.clone() {
            if !q.is_empty() {
                self.open_source_search(site, q.to_string());
            }
            return true;
        }
        if !q.is_empty() {
            self.big.search.asked = Some(q.to_string());
            self.big.search.opened = None;
            self.big.scroll = 0.0;
            self.big.scroll_to = 0.0;
            self.big.focus = None;
        }
        false
    }

    /// The covers for the words asked: the library's titles that hold them, then each site's.
    fn bs_search_sections(&self) -> Vec<(String, bool, Vec<MangaItem>)> {
        let mut out = Vec::new();
        if let Some(q) = self.big.search.asked.as_deref().map(str::to_lowercase).filter(|q| !q.is_empty()) {
            let kind_filter: Option<i32> = match self.big.search.kind {
                BigSearchKind::All => None,
                BigSearchKind::Manga => Some(0),
                BigSearchKind::Anime => Some(1),
            };
            let mine: Vec<MangaItem> = self
                .library
                .iter()
                .chain(self.big.search.other_library.iter())
                .filter(|m| kind_filter.is_none_or(|k| m.kind == k) && m.title.to_lowercase().contains(&q) && (self.torrentio_ready || !crate::addons::is_torrentio_source(m.source_id)))
                .cloned()
                .collect();
            if !mine.is_empty() {
                out.push((SEARCH_LIBRARY.to_string(), true, mine));
            }
        }
        for g in self.shown_search_groups_ref(false) {
            if !g.items.is_empty() {
                out.push((g.name.clone(), false, g.items.clone()));
            }
        }
        out
    }

    /// The room under the text box where results and notes go: from a gap under the box to the
    /// hints strip (or, with the keyboard up, to its top).
    fn bs_search_room(&self) -> Rect {
        let (w, h) = (self.window_w(), self.height);
        let g = keyboard_geom(w, h);
        let top = g.field.y + g.field.h + grid_geom(w, h).gap_y;
        let bottom = if self.big.keyboard.is_some() { g.panel.y } else { hints_geom(w, h).strip.y };
        Rect::new(0.0, top, w, (bottom - top).max(0.0))
    }

    /// Where an empty, searching or nothing-found block sits: the room with the page's margins.
    pub fn big_search_state_area(&self) -> Rect {
        let room = self.bs_search_room();
        let m = hints_geom(self.window_w(), self.height).left;
        Rect::new(room.x + m, room.y, room.w - 2.0 * m, room.h)
    }

    /// How many sites this search asks: the ones answering once it is asked, else the ones it
    /// would ask. The header and the page's own line read this one number.
    pub fn big_search_site_count(&self) -> usize {
        if self.big.search.asked.is_some() { self.shown_search_groups_ref(false).len() } else { self.global_search_sources().len() }
    }

    /// Scope subtitle shown in the big-screen Search header.
    pub fn big_search_scope_label(&self) -> String {
        if let Some(src) = &self.big.search.site {
            if self.filters_changed() && self.active_source.as_ref().is_some_and(|a| a.id == src.id) {
                return format!("{} · Filtered", src.name);
            }
            return src.name.clone();
        }
        let kind_word = match self.big.search.kind {
            BigSearchKind::All => "All",
            BigSearchKind::Manga => "Manga",
            BigSearchKind::Anime => "Anime",
        };
        let pinned = if self.search_pinned_only { " · Pinned" } else { "" };
        format!("{kind_word}{pinned} · Library and {}", site_count_words(self.big_search_site_count()))
    }

    /// The results as sections of covers, with the page scrolled `scroll` pixels.
    pub fn big_search_layout(&self, scroll: f32) -> SearchLayout {
        let (w, h) = (self.window_w(), self.height);
        let (g, lg) = (grid_geom(w, h), list_geom(w, h));
        let top = self.bs_search_room().y;
        // The results line up with the text box above them (not centred like the home grid).
        let (left, used) = {
            let f = keyboard_geom(w, h).field;
            (f.x, f.w)
        };
        let mut lay = SearchLayout::default();
        let mut y = g.gap_x;
        let loading = self.shown_search_groups_ref(false).iter().filter(|r| r.loading).count();
        let sections = self.bs_search_sections();
        let label = |lay: &mut SearchLayout, y: &mut f32, text: String| {
            lay.labels.push((Rect::new(left, top + *y - scroll, used, lg.section_h), text));
            *y += lg.section_h + lg.row_gap;
        };
        if loading > 0 && !sections.is_empty() {
            label(&mut lay, &mut y, format!("Still searching {}...", site_count_words(loading)));
        }
        for (n, (name, in_library, items)) in sections.into_iter().enumerate() {
            if n > 0 || !lay.labels.is_empty() {
                y += g.gap_y;
            }
            label(&mut lay, &mut y, name);
            for i in 0..items.len() {
                let (col, row) = (i % g.cols, i / g.cols);
                let r = Rect::new(left + col as f32 * (g.tile_w + g.gap_x), top + y + row as f32 * (g.tile_h + g.gap_y) - scroll, g.tile_w, g.tile_h);
                lay.tiles.push((r, lay.items.len() + i));
            }
            let rows = items.len().div_ceil(g.cols) as f32;
            y += rows * g.tile_h + (rows - 1.0) * g.gap_y;
            lay.ids.extend(items.iter().map(|m| tile_id(in_library, m)));
            lay.items.extend(items);
        }
        lay.content_h = if lay.items.is_empty() { 0.0 } else { y + g.gap_x };
        lay
    }

    /// What the page shows under the box now.
    pub fn big_search_view(&self) -> SearchView {
        let Some(q) = self.big.search.asked.clone() else { return SearchView::Idle };
        let shown = self.shown_search_groups_ref(false);
        if !self.bs_search_sections().is_empty() {
            SearchView::Results
        } else if shown.iter().any(|g| g.loading) {
            SearchView::Searching(shown.len())
        } else {
            SearchView::Nothing(q)
        }
    }

    pub(crate) fn bs_search_targets(&self) -> Vec<Target> {
        let (field, _) = big_search_field_rects(self.window_w(), self.height);
        let mut out = vec![Target { id: FIELD_ID, rect: field }];
        match self.big_search_view() {
            SearchView::Results => {
                let lay = self.big_search_layout(self.big.scroll);
                out.extend(lay.tiles.iter().map(|(r, i)| Target { id: lay.ids[*i], rect: *r }));
            }
            SearchView::Nothing(_) => out.push(Target { id: BUTTON_ID, rect: state_geom(self.big_search_state_area(), self.height, true).button }),
            _ => {}
        }
        out
    }

    pub(crate) fn bs_search_press(&mut self, b: PadButton, _now_ms: u64, db: &MangaDb) -> bool {
        match b {
            PadButton::A => {
                let Some(id) = self.big_focus_target().map(|t| t.id) else { return true };
                if id == FIELD_ID || id == BUTTON_ID {
                    if self.big.from_key {
                        // Enter on the box: the real keyboard types in it and Enter searches.
                        self.bs_search_show_field(true);
                    } else {
                        self.big_open_keyboard(KeyboardFor::Search);
                    }
                } else if id & TILE_ID != 0 {
                    let lay = self.big_search_layout(self.big.scroll);
                    if let Some(item) = lay.ids.iter().position(|i| *i == id).and_then(|i| lay.items.get(i)).cloned() {
                        self.big.search.opened = Some((id, self.big.scroll_to));
                        self.open_manga_detail(item, db);
                    }
                }
                true
            }
            PadButton::Y | PadButton::View => {
                self.close_inline_search();
                if let Some(site) = self.big.search.site.clone() {
                    self.active_source = Some(site);
                    self.open_source_filters();
                } else {
                    self.big_open_options(OptionsFor::SearchFilter);
                }
                true
            }
            PadButton::Menu => {
                // The side menu covers the box: its text goes while the menu is open.
                self.close_inline_search();
                self.big.menu = Some(MenuEntry::Search);
                true
            }
            _ => false,
        }
    }

    pub(crate) fn bs_search_hints(&self) -> Vec<(PadButton, &'static str)> {
        let a = match self.big.focus {
            Some(FIELD_ID) | None => "Type",
            Some(BUTTON_ID) => SEARCH_EDIT,
            Some(_) => "Open",
        };
        let y = if self.big.search.site.is_some() { "Filters" } else { "Filter" };
        vec![(PadButton::A, a), (PadButton::B, "Back"), (PadButton::Y, y), (PadButton::Menu, "Menu")]
    }

    pub(crate) fn bs_search_scroll_room(&self) -> ScrollRoom {
        let area = self.bs_search_room();
        let max = if self.big_search_view() == SearchView::Results { (self.big_search_layout(0.0).content_h - area.h).max(0.0) } else { 0.0 };
        ScrollRoom { max, area }
    }

    /// Called by the drawing before it draws: puts the box in line with the page, the scroll in
    /// range and, coming back from a title, the scroll and the highlight where they were.
    pub fn big_search_arrive(&mut self) {
        if self.big_page() != Some(BigPage::Search) {
            return;
        }
        self.big_search_field_sync();
        self.big_settle_scroll();
        let max = self.bs_search_scroll_room().max;
        if let Some((id, scroll)) = self.big.search.opened.take() {
            self.big.scroll = scroll.clamp(0.0, max);
            self.big.scroll_to = self.big.scroll;
            let _ = self.big_focus_target();
            if let Some(t) = self.bs_search_targets().into_iter().find(|t| t.id == id) {
                self.big.focus = Some(t.id);
                self.big.focus_rect = t.rect;
            }
        }
        self.big.scroll = self.big.scroll.clamp(0.0, max);
        self.big.scroll_to = self.big.scroll_to.clamp(0.0, max);
    }
}

/// The state for one of this page's samples: titles are made up. Keyboard samples show the
/// page with the keyboard open; the results samples with it put away.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn search_sample(kind: super::big_samples::BigKind, s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    use super::big_samples::BigKind::*;
    if !matches!(kind, Search | SearchTyped | SearchSymbols | SearchPassword | SearchResults | SearchLoading | SearchEmpty) {
        return None;
    }
    let (db, mut st) = super::modal_samples::base(s);
    for (i, name) in ["Moonlit Garden", "Silver Moon Station", "Paper Lantern"].iter().enumerate() {
        db.upsert_manga(&MangaItem { source_id: 4, url: format!("/lib/{i}"), title: (*name).into(), in_library: true, kind: 0, ..Default::default() }).unwrap();
    }
    st.load_from_db(&db);
    st.sources = vec![
        SourceInfo { id: 5, name: "Sample manga".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 6, name: "Sample anime".into(), lang: "en".into(), kind: 1, ..Default::default() },
    ];
    st.screen = Screen::Main(MainTab::Library);
    st.settings.big_screen = true;
    st.big.on = true;
    let group = |id: i64, name: &str, n: usize, words: &[&str], anime: bool| SearchGroup {
        source_id: id,
        name: name.into(),
        loading: false,
        items: (0..n)
            .map(|i| MangaItem { source_id: id, url: format!("/s{id}/{i}"), title: format!("{} {}", words[i % words.len()], i + 1), kind: anime as i32, ..Default::default() })
            .collect(),
        error: None,
    };
    if kind == SearchPassword {
        st.big_open_keyboard(KeyboardFor::Dialog);
        if let Some(k) = st.big.keyboard.as_mut() {
            k.secret = true;
            k.title = "Password".into();
        }
    } else {
        st.big_open_search(None, &db);
        match kind {
            SearchTyped => {
                st.global_query = "moon tide".into();
                st.search_text = st.global_query.clone();
                st.big.keyboard.as_mut().unwrap().shift = true;
            }
            SearchSymbols => {
                st.global_query = "my-tag_1".into();
                st.search_text = st.global_query.clone();
                st.big.keyboard.as_mut().unwrap().symbols = true;
            }
            SearchResults | SearchLoading | SearchEmpty => {
                st.big_close_keyboard();
                let q = match kind {
                    SearchEmpty => "zzqx",
                    // A word none of the library titles hold, so only the sites are still working.
                    SearchLoading => "tide",
                    _ => "moon",
                };
                st.global_query = q.into();
                st.search_text = q.into();
                st.big.search.asked = Some(q.into());
                st.global_results = match kind {
                    SearchResults => vec![
                        group(5, "Sample manga (EN)", 9, &["Moon Harbor", "Tidal Moon", "Moon Orchard"], false),
                        group(6, "Sample anime (EN)", 4, &["Moonlit Express", "Copper Moon"], true),
                    ],
                    SearchLoading => (0..5).map(|i| SearchGroup::waiting(10 + i, format!("Sample site {} (EN)", i + 1))).collect(),
                    _ => vec![SearchGroup { source_id: 5, name: "Sample manga (EN)".into(), loading: false, items: Vec::new(), error: None }],
                };
            }
            _ => {}
        }
    }
    st.take_cmds();
    Some((db, st))
}
