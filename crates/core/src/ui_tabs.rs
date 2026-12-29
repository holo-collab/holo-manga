//! Every main tab keeps its own place. Pressing another tab sets aside what the tab being left
//! has open (the page and the pages under it, their scroll, the picked rows, the loaded
//! results and the search words); pressing the tab again puts all of it back, with nothing
//! asked of the network for a page that was already loaded. A second press on the tab you are
//! on goes to its first page, at the top.
//!
//! Only data and places are kept (no pictures: the covers sit in the shared cover cache and are
//! drawn again from it), and every part is bounded, so a hidden tab cannot grow without limit.
//! Big-screen mode uses the same mechanism: its highlight, scroll and page states ride along in
//! `TabStash::big` (one list, one set of functions for both ways of using the app).
#![allow(dead_code)]

use super::*;

/// Most pages a hidden tab keeps in its stack (its first page and the latest below the one open).
pub const TAB_STACK_MAX: usize = 16;
/// Most results of a site's list a hidden tab keeps.
pub const TAB_RESULTS_MAX: usize = 600;
/// Most site groups of the all-sites results a hidden tab keeps.
pub const TAB_GROUPS_MAX: usize = 60;

/// What big-screen mode adds to a place: the page's own scroll, the highlight and the states of
/// its pages. Only kept when the tab was left while the mode was on.
#[derive(Clone, Debug)]
pub struct BigPlace {
    scroll: f32,
    scroll_to: f32,
    scroll_key: u64,
    focus: Option<u64>,
    focus_rect: Rect,
    focus_page: u64,
    browse: big_browse::BrowseState,
    search: big_search::SearchState,
    title: big_title::TitleState,
}

/// What one tab had open when it was left.
pub struct TabStash {
    screen: Screen,
    back_stack: Vec<(Screen, f32)>,
    scroll_y: f32,
    detail_manga: Option<MangaItem>,
    detail_chapters: Vec<ChapterItem>,
    detail_chapters_asc: bool,
    detail_unread_only: bool,
    detail_desc_expanded: bool,
    detail_error: Option<String>,
    detail_return: Vec<(usize, MangaItem)>,
    chapter_selection: Option<ChapterSelection>,
    lib_selection: Option<BTreeSet<i64>>,
    title_left: (i64, f32),
    title_search: Option<TitleSearch>,
    browse_subtab: BrowseSubTab,
    active_source: Option<SourceInfo>,
    browse_feed: BrowseFeed,
    browse_query: String,
    browse_page: i32,
    browse_has_next: bool,
    browse_last_page_start: usize,
    browse_filters: Vec<SourceFilter>,
    browse_filters_default: Vec<SourceFilter>,
    browse_filters_source: i64,
    browse_filters_applied: bool,
    browse_items: Vec<MangaItem>,
    browse_error: Option<String>,
    global_query: String,
    global_results: Vec<SearchGroup>,
    search_row_offsets: HashMap<i64, f32>,
    search_text: String,
    big: Option<BigPlace>,
}

/// How a main tab is entered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabEntry {
    /// The person pressed the tab: its kept place comes back.
    Press,
    /// The app sends the person to the tab's first page; whatever the tab kept is dropped.
    Fresh,
}

impl AppState {
    /// The main tab whose pages are showing: the tab itself, or the one at the bottom of the
    /// pages opened from it.
    pub(crate) fn tab_owner(&self) -> Option<MainTab> {
        match &self.screen {
            Screen::Main(t) => Some(*t),
            _ => self.back_stack.iter().rev().find_map(|(s, _)| if let Screen::Main(t) = s { Some(*t) } else { None }),
        }
    }

    /// Something that is not a tab's page is open (the reader, the video player, a sheet, a
    /// panel, a menu or a question): its buttons are its own and no tab changes.
    pub(crate) fn tab_switch_blocked(&self) -> bool {
        matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player)
            || self.modal_open()
            || self.phone_prompt.is_some()
            || self.history_dialog.is_some()
            || self.torrentio_notice
            || self.title_menu.is_some()
            || self.choice_menu.is_some()
            || self.cover_menu.is_some()
            || self.lib_sheet_open
            || self.jump_open
            || self.reader_sheet_open
            || self.addons.asking_delete.is_some()
            || self.addons.asking_source.is_some()
            || self.migrate_confirm.is_some()
            || (self.screen == Screen::BulkMigrate && self.bulk.as_ref().is_some_and(|b| b.migrating()))
            || self.big_layer().is_some()
            || self.big.host_owns
    }

    /// The tab shows its first page and nothing of its own is open.
    fn tab_at_root(&self, tab: MainTab) -> bool {
        // On a computer's two-column More page the list's chosen section is the tab's first page.
        let first = if self.more_page_is_root() { tab == MainTab::More } else { self.screen == Screen::Main(tab) && self.back_stack.is_empty() };
        first
            && self.lib_selection.is_none()
            && !(tab == MainTab::Browse && self.browse_subtab != BrowseSubTab::Sources)
    }

    /// Where a tab's place is kept: per side (Manga or Anime), except More, whose pages are the
    /// same on both sides and so are one place.
    pub(crate) fn tab_place_key(&self, tab: MainTab) -> (MainTab, i32) {
        (tab, if tab == MainTab::More { 0 } else { self.kind() })
    }

    /// Sets aside what the tab showing has open, or forgets it when the tab is at its first page.
    pub(crate) fn tab_stash_current(&mut self) {
        let Some(tab) = self.tab_owner() else { return };
        let key = self.tab_place_key(tab);
        self.tab_stash.retain(|(k, _)| *k != key);
        if self.tab_at_root(tab) {
            return;
        }
        let mut back_stack = self.back_stack.clone();
        let mut detail_return = self.detail_return.clone();
        if back_stack.len() > TAB_STACK_MAX {
            // The first page stays at the bottom; the oldest pages above it go.
            let cut = back_stack.len() - (TAB_STACK_MAX - 1);
            back_stack.drain(1..1 + cut);
            detail_return.clear();
        }
        let mut browse_items = self.browse_items.clone();
        let (mut browse_page, mut browse_has_next) = (self.browse_page, self.browse_has_next);
        let per_page = (browse_items.len() / browse_page.max(1) as usize).max(1);
        if browse_items.len() > TAB_RESULTS_MAX && per_page <= TAB_RESULTS_MAX {
            // Whole pages only, so the next page asked for follows the last one kept.
            let pages = TAB_RESULTS_MAX / per_page;
            browse_items.truncate(pages * per_page);
            browse_page = pages as i32;
            browse_has_next = true;
        }
        let mut global_results = self.global_results.clone();
        global_results.truncate(TAB_GROUPS_MAX);
        let stash = TabStash {
            screen: self.screen.clone(),
            back_stack,
            scroll_y: self.scroll_y,
            detail_manga: self.detail_manga.clone(),
            detail_chapters: self.detail_chapters.clone(),
            detail_chapters_asc: self.detail_chapters_asc,
            detail_unread_only: self.detail_unread_only,
            detail_desc_expanded: self.detail_desc_expanded,
            detail_error: self.detail_error.clone(),
            detail_return,
            chapter_selection: self.chapter_selection.take(),
            lib_selection: self.lib_selection.take(),
            title_left: self.title_left,
            title_search: self.title_search.take(),
            browse_subtab: self.browse_subtab,
            active_source: self.active_source.clone(),
            browse_feed: self.browse_feed,
            browse_query: self.browse_query.clone(),
            browse_page,
            browse_has_next,
            browse_last_page_start: self.browse_last_page_start.min(browse_items.len()),
            browse_filters: self.browse_filters.clone(),
            browse_filters_default: self.browse_filters_default.clone(),
            browse_filters_source: self.browse_filters_source,
            browse_filters_applied: self.browse_filters_applied,
            browse_items,
            browse_error: self.browse_error.clone(),
            global_query: self.global_query.clone(),
            global_results,
            search_row_offsets: self.search_row_offsets.clone(),
            search_text: self.search_text.clone(),
            big: self.big.on.then(|| BigPlace {
                scroll: self.big.scroll,
                scroll_to: self.big.scroll_to,
                scroll_key: self.big.scroll_key,
                focus: self.big.focus,
                focus_rect: self.big.focus_rect,
                focus_page: self.big.focus_page,
                browse: self.big.browse.clone(),
                search: self.big.search.clone(),
                title: self.big.title.clone(),
            }),
        };
        self.tab_stash.push((key, stash));
    }

    /// A page that is not a main tab was just drawn with its place past its own end (it got
    /// shorter under a remembered place: a stashed tab put back, a window made smaller, a list
    /// that emptied). The main tabs have their own check; the finger's own moves are held inside
    /// the range as they happen.
    pub fn past_end_of_subpage(&self) -> bool {
        !matches!(self.screen, Screen::Main(_) | Screen::Reader | Screen::NovelReader | Screen::Player | Screen::Setup(_))
            && !self.big_on()
            && !self.touch.active
            && self.scroll_y > self.max_scroll.max(0.0) + 0.5
    }

    /// A title's page that came back from a hidden tab: its chapters take what the database says
    /// now (a chapter read or watched meanwhile, from another tab or the same title opened there),
    /// not what they said when the tab was left. Nothing is asked of the network.
    pub(crate) fn refresh_kept_title(&mut self, db: &MangaDb) {
        let Some(id) = self.detail_manga.as_ref().map(|m| m.id) else { return };
        if let Ok(chapters) = db.list_chapters(id) {
            self.detail_chapters = chapters;
        }
        // Added to the library (or taken out) from another tab meanwhile.
        if let Ok(Some(fresh)) = db.get_manga_by_id(id) {
            self.detail_manga = Some(fresh);
        }
    }

    /// Puts back what `tab` had open, if it had anything. True when it did.
    pub(crate) fn tab_unstash(&mut self, tab: MainTab) -> bool {
        let key = self.tab_place_key(tab);
        let Some(i) = self.tab_stash.iter().position(|(k, _)| *k == key) else { return false };
        let (_, s) = self.tab_stash.remove(i);
        // A private title does not come back while the private library is locked.
        if !self.private_unlocked && s.detail_manga.as_ref().is_some_and(|m| m.is_private) && s.screen == Screen::MangaDetail {
            return false;
        }
        self.screen = s.screen;
        self.back_stack = s.back_stack;
        self.scroll_y = s.scroll_y;
        self.max_scroll = self.max_scroll.max(s.scroll_y);
        self.detail_manga = s.detail_manga;
        self.detail_chapters = s.detail_chapters;
        self.detail_chapters_asc = s.detail_chapters_asc;
        self.detail_unread_only = s.detail_unread_only;
        self.detail_desc_expanded = s.detail_desc_expanded;
        self.detail_error = s.detail_error;
        self.detail_return = s.detail_return;
        self.chapter_selection = s.chapter_selection;
        self.lib_selection = s.lib_selection;
        self.title_left = s.title_left;
        self.title_search = s.title_search;
        // A fetch still running when the tab was left ended with nobody to hear it: what is
        // here is what there is, and the page's own refresh asks again on request.
        self.detail_loading = false;
        self.browse_subtab = s.browse_subtab;
        self.active_source = s.active_source;
        self.browse_feed = s.browse_feed;
        self.browse_query = s.browse_query;
        self.browse_page = s.browse_page;
        self.browse_has_next = s.browse_has_next;
        self.browse_last_page_start = s.browse_last_page_start;
        self.browse_filters = s.browse_filters;
        self.browse_filters_default = s.browse_filters_default;
        self.browse_filters_source = s.browse_filters_source;
        self.browse_filters_applied = s.browse_filters_applied;
        self.browse_items = s.browse_items;
        self.browse_error = s.browse_error;
        self.browse_loading = false;
        self.global_query = s.global_query;
        self.global_results = s.global_results;
        self.search_row_offsets = s.search_row_offsets;
        self.search_text = s.search_text;
        match s.big {
            Some(b) => {
                self.big.scroll = b.scroll;
                self.big.scroll_to = b.scroll_to;
                self.big.scroll_key = b.scroll_key;
                self.big.focus = b.focus;
                self.big.focus_rect = b.focus_rect;
                self.big.focus_page = b.focus_page;
                self.big.browse = b.browse;
                self.big.search = b.search;
                self.big.title = b.title;
            }
            // Kept by the normal views: the highlight starts afresh.
            None => {
                self.big.focus = None;
                self.big.scroll = 0.0;
                self.big.scroll_to = 0.0;
            }
        }
        self.big.menu_origin = None;
        self.refresh_secure_screen();
        true
    }

    /// Big-screen mode's Updates and Browse tabs are not of one side: when the place the tab
    /// kept was left on the other side, the tab is entered on that side so it comes back whole.
    pub(crate) fn tab_kept_kind(&self, tab: MainTab) -> Option<MediaKind> {
        if self.tab_stash.iter().any(|(k, _)| *k == self.tab_place_key(tab)) {
            return None;
        }
        self.tab_stash.iter().find(|((t, _), _)| *t == tab).map(|((_, k), _)| MediaKind::from_i32(*k))
    }

    /// The tab's kept place is dropped (its first page is shown instead).
    pub(crate) fn tab_forget(&mut self, tab: MainTab) {
        let key = self.tab_place_key(tab);
        self.tab_stash.retain(|(k, _)| *k != key);
    }
}
