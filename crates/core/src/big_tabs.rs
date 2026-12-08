//! Big-screen mode: every tab keeps its own place. LB and RB switch tab from any page that
//! belongs to a tab (a title, a site's list, search results, a page the menu opened); what the
//! tab was showing is set aside whole and put back when the tab is shown again: the page and
//! the pages under it, their scroll, the highlight, the loaded chapters and results, and the
//! search words. Nothing is asked of the network for a page that was already loaded.
//! Only what the tab had open is kept (one set aside per tab, data and places, no pictures: the
//! covers sit in the shared cover cache and are drawn again from it).
#![allow(dead_code)]

use super::*;

/// What one tab had open when it was left.
#[derive(Clone, Debug)]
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
    search_text: String,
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

impl AppState {
    /// The tab's own first page: what the tab shows when nothing is open in it.
    fn big_tab_root(&self, tab: BigTab) -> Screen {
        Screen::Main(match tab {
            BigTab::Manga | BigTab::Anime => MainTab::Library,
            BigTab::Updates => MainTab::Updates,
            BigTab::Browse => MainTab::Browse,
        })
    }

    /// Anything of the normal interface's own is open over the page (a question, a sheet, a
    /// panel, a pick): the buttons are theirs and a tab does not change.
    pub(crate) fn big_tab_switch_blocked(&self) -> bool {
        self.modal_open()
            || self.big_layer().is_some()
            || self.history_dialog.is_some()
            || self.phone_prompt.is_some()
            || self.torrentio_notice
            || self.title_menu.is_some()
            || self.choice_menu.is_some()
            || self.cover_menu.is_some()
            || self.lib_sheet_open
            || self.jump_open
            || self.big.host_owns
    }

    /// Sets aside what the lit tab has open (or forgets it when the tab is at its first page).
    pub(crate) fn big_tab_stash_current(&mut self) {
        let Some(tab) = self.big_tab() else { return };
        self.big.tabs.retain(|(t, _)| *t != tab);
        let at_root = self.screen == self.big_tab_root(tab) && self.back_stack.is_empty() && !(tab == BigTab::Browse && self.browse_subtab != BrowseSubTab::Sources);
        if at_root {
            return;
        }
        let stash = TabStash {
            screen: self.screen.clone(),
            back_stack: self.back_stack.clone(),
            scroll_y: self.scroll_y,
            detail_manga: self.detail_manga.clone(),
            detail_chapters: self.detail_chapters.clone(),
            detail_chapters_asc: self.detail_chapters_asc,
            detail_unread_only: self.detail_unread_only,
            detail_desc_expanded: self.detail_desc_expanded,
            detail_error: self.detail_error.clone(),
            detail_return: self.detail_return.clone(),
            browse_subtab: self.browse_subtab,
            active_source: self.active_source.clone(),
            browse_feed: self.browse_feed,
            browse_query: self.browse_query.clone(),
            browse_page: self.browse_page,
            browse_has_next: self.browse_has_next,
            browse_last_page_start: self.browse_last_page_start,
            browse_filters: self.browse_filters.clone(),
            browse_filters_default: self.browse_filters_default.clone(),
            browse_filters_source: self.browse_filters_source,
            browse_filters_applied: self.browse_filters_applied,
            browse_items: self.browse_items.clone(),
            browse_error: self.browse_error.clone(),
            global_query: self.global_query.clone(),
            global_results: self.global_results.clone(),
            search_text: self.search_text.clone(),
            scroll: self.big.scroll,
            scroll_to: self.big.scroll_to,
            scroll_key: self.big.scroll_key,
            focus: self.big.focus,
            focus_rect: self.big.focus_rect,
            focus_page: self.big.focus_page,
            browse: self.big.browse.clone(),
            search: self.big.search.clone(),
            title: self.big.title.clone(),
        };
        self.big.tabs.push((tab, stash));
    }

    /// Puts back what `tab` had open, if it had anything. True when it did.
    pub(crate) fn big_tab_unstash(&mut self, tab: BigTab) -> bool {
        let Some(i) = self.big.tabs.iter().position(|(t, _)| *t == tab) else { return false };
        let (_, s) = self.big.tabs.remove(i);
        self.screen = s.screen;
        self.back_stack = s.back_stack;
        self.scroll_y = s.scroll_y;
        self.detail_manga = s.detail_manga;
        self.detail_chapters = s.detail_chapters;
        self.detail_chapters_asc = s.detail_chapters_asc;
        self.detail_unread_only = s.detail_unread_only;
        self.detail_desc_expanded = s.detail_desc_expanded;
        self.detail_error = s.detail_error;
        self.detail_return = s.detail_return;
        // A fetch that was still running when the tab was left ended with nobody to hear it:
        // what is here is what there is, and the page's own refresh asks again on request.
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
        self.search_text = s.search_text;
        self.big.scroll = s.scroll;
        self.big.scroll_to = s.scroll_to;
        self.big.scroll_key = s.scroll_key;
        self.big.focus = s.focus;
        self.big.focus_rect = s.focus_rect;
        self.big.focus_page = s.focus_page;
        self.big.browse = s.browse;
        self.big.search = s.search;
        self.big.title = s.title;
        self.big.menu_origin = None;
        self.refresh_secure_screen();
        true
    }
}
