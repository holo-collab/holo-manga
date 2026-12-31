//! Screen navigation, back stack, inline search, source browse, and title detail opening.

use super::*;

impl AppState {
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
        let right_pad = if self.desktop { 0.0 } else { self.page_right_edge() };
        let (top_px, height_px, left_px, right_px) = match (self.search_field_rect(), self.search_clear_rect()) {
            // The Search page's pill: the box sits between its magnifier and its cross.
            (Some(f), Some(c)) => ((f.y).round() as i32, f.h.round() as i32, (f.x + 46.0 * d + shift).round() as i32, (self.width - c.x + right_pad).round() as i32),
            _ => (
                (self.top_ins + 4.0 * d).round() as i32,
                (46.0 * d).round() as i32,
                // Modern: between Back's round button and the cross (each 44 dp, 16 from the edge).
                (self.content_left() + shift + if self.modern() { 72.0 } else { 48.0 } * d).round() as i32,
                (if self.modern() { 72.0 } else { 48.0 } * d + self.col_inset() + right_pad).round() as i32,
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
    pub(super) fn screen_search(&self) -> Option<(String, &'static str)> {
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
            Screen::MigrateTargets => Some((self.migrate_targets_query().to_string(), self.tr("Search sources..."))),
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
    pub(super) fn dismiss_inline_search(&mut self, db: &MangaDb) {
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
            Screen::MigrateTargets => {
                if let Some(t) = self.migrate_targets.as_mut() {
                    t.query = text;
                }
                self.scroll_y = 0.0;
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
        ui_repos::sort_sources(&mut out);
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

    pub(super) fn enter_main_tab(&mut self, tab: MainTab, db: &MangaDb, entry: ui_tabs::TabEntry, kind: Option<MediaKind>) {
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
        // Re-tapping the owning tab while on an active bulk migration asks instead of wiping the stack.
        if same_tab
            && entry != ui_tabs::TabEntry::Fresh
            && self.screen == Screen::BulkMigrate
            && self.bulk.as_ref().is_some_and(|b| b.migrating() || b.needs_leave_confirm())
        {
            self.bulk_back();
            return;
        }
        if let Some((t, y)) = leaving {
            let key = self.tab_scroll_key(t);
            self.tab_scroll.retain(|(k, _)| *k != key);
            self.tab_scroll.push((key, y));
        }
        // What the tab being left has open is set aside; what the tab being entered had comes back.
        let mut restored = false;
        if same_tab || entry == ui_tabs::TabEntry::Fresh {
            if matches!(self.screen, Screen::GlobalSearch | Screen::MigrateSearch)
                || self.back_stack.iter().any(|(s, _)| matches!(s, Screen::GlobalSearch | Screen::MigrateSearch))
            {
                self.cmds.push(AppCmd::CancelGlobalSearch);
            }
            if self.screen == Screen::BulkMigrate
                || self.back_stack.iter().any(|(s, _)| *s == Screen::BulkMigrate)
            {
                self.bulk = None;
                self.cmds.push(AppCmd::CancelMigrateSearch);
            }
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
        if !same_tab && matches!(tab, MainTab::Library | MainTab::Updates | MainTab::History) {
            self.sync_last_change_ms = self.clock_ms;
            self.maybe_auto_sync_if_stale(self.clock_ms, 3_000, db);
        }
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
            self.retry_library_covers_after_webview(None);
        } else {
            self.on_webview_closed();
        }
    }

    /// The web view was closed. People open it to get past a site check (Cloudflare,
    /// a login), so whatever failed to load on the screen underneath is asked for again.
    pub fn on_webview_closed(&mut self) {
        if self.browser_check.is_some() { return; }
        self.retry_library_covers_after_webview(None);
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
        if page <= 1 {
            self.browse_stale = 0;
        }
        if let Some(raw) = error.as_deref() {
            self.note_cloudflare_error(source_id, raw);
            self.save_settings_if_changed(db);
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
        let saved_map = db.saved_manga_map_for_source(source_id).unwrap_or_default();
        for mut m in items {
            if let Some(&(id, is_private, in_library, unread_count)) = saved_map.get(&m.url) {
                m.id = id;
                m.is_private = is_private;
                m.in_library = in_library && (!is_private || self.private_unlocked);
                m.unread_count = unread_count;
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
        self.title_info_modal = None;
        self.detail_meta = None;
        self.detail_meta_key = None;
        self.detail_meta_loading = false;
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
        // Existing titles (`id > 0`) open strictly read-only so tapping a library title never
        // blocks on a SQLite WAL write lock held by background library updates.
        let saved = if manga.id > 0 {
            db.get_manga_by_id(manga.id).ok().flatten().unwrap_or(manga)
        } else {
            db.upsert_manga(&manga).unwrap_or(manga)
        };
        let chapters = db.list_chapters(saved.id).unwrap_or_default();
        let is_priv = saved.is_private;
        let source_id = saved.source_id;
        let manga_url = saved.url.clone();
        let manga_title = saved.title.clone();
        self.detail_manga = Some(saved);
        self.detail_chapters = chapters;
        self.chapter_selection = None;
        self.close_title_menu();
        self.title_info_modal = None;
        self.detail_meta = None;
        self.detail_meta_key = None;
        self.detail_meta_loading = false;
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
                let msg = match self.kind() {
                    1 => self.tr("Private anime"),
                    2 => self.tr("Private novels"),
                    _ => self.tr("Private manga"),
                };
                self.toast(msg);
            }
        } else if needs_fetch {
            self.cmds.push(AppCmd::FetchMangaDetails { source_id, manga_url: manga_url.clone(), manga_title: manga_title.clone() });
            self.cmds.push(AppCmd::FetchChapters { source_id, manga_url, manga_title, background: false });
        }
        self.refresh_tracking_count(db);
        if let Some(m) = self.detail_manga.clone() {
            if self.settings.tracking_pull_progress {
                self.maybe_refresh_title_links(&m, db);
            }
        }
        self.maybe_show_select_tip(db);
    }

    pub fn on_manga_details_loaded(&mut self, mut manga: MangaItem, error: Option<String>, db: &MangaDb) {
        manga.decode_site_text();
        if let Some(err) = error {
            self.note_cloudflare_error(manga.source_id, &err);
            self.save_settings_if_changed(db);
            // Drop stale errors belonging to a previously opened title.
            if !manga.url.is_empty()
                && !self.detail_manga.as_ref().is_some_and(|d| d.source_id == manga.source_id && d.url == manga.url)
            {
                return;
            }
            if let Some(m) = self.detail_manga.as_ref() {
                let retry = AppCmd::FetchMangaDetails { source_id: m.source_id, manga_url: m.url.clone(), manga_title: m.title.clone() };
                if self.capture_browser_check(&err, retry) { return; }
            }
            self.detail_error = Some(plain_module_error(&err));
            return;
        }
        // Migration preview (`id == 0`) updates in-memory details without inserting a throwaway DB row.
        if self.detail_manga.as_ref().is_some_and(|d| d.source_id == manga.source_id && d.url == manga.url && d.id == 0) {
            self.detail_manga = Some(manga);
            self.refresh_secure_screen();
            return;
        }
        if let Ok(saved) = db.upsert_manga(&manga) {
            if self.detail_manga.as_ref().is_some_and(|d| d.source_id == saved.source_id && d.url == saved.url) {
                self.detail_manga = Some(saved);
                self.refresh_secure_screen();
            }
        }
    }

    pub fn handle_back(&mut self, db: &MangaDb) {
        self.browser_check = None;
        if self.dismiss_active_overlay(db) {
            return;
        }
        self.leave_current_screen(db);
        self.pop_screen_state(db);
    }

    fn dismiss_active_overlay(&mut self, db: &MangaDb) -> bool {
        // Back closes a question box first (the keyboard itself goes with the first Back).
        if self.phone_prompt.is_some() {
            self.prompt_cancel();
            return true;
        }
        if self.reader_crop.is_some() {
            self.close_reader_crop();
            return true;
        }
        if self.ble_nearby.is_some() {
            self.close_ble_nearby(db);
            return true;
        }
        if self.restore_dest.take().is_some() {
            self.needs_redraw = true;
            return true;
        }
        if self.offline_qr_restore.is_some() {
            self.close_offline_qr_restore(db);
            return true;
        }
        if self.offline_qr.is_some() {
            self.close_offline_qr();
            return true;
        }
        if self.lan_qr.is_some() {
            self.close_lan_qr_receive(db);
            return true;
        }
        self.page_back_hint = true;
        if self.history_dialog.take().is_some()
            || self.addons.asking_delete.take().is_some()
            || self.addons.asking_source.take().is_some()
            || self.choice_menu.take().is_some()
        {
            return true;
        }
        if self.torrentio_notice {
            self.close_torrentio_notice(db);
            return true;
        }
        if self.title_menu.is_some() {
            self.close_title_menu_animated();
            return true;
        }
        if self.title_info_modal.is_some() {
            self.close_title_info_modal();
            return true;
        }
        if self.ext_settings_back() || self.tracking_panel_back(db) {
            return true;
        }
        if self.cover_menu.is_some() {
            self.close_cover_menu();
            return true;
        }
        if self.lib_selection.is_some() {
            self.clear_title_selection();
            return true;
        }
        if self.jump_open {
            self.dismiss_jump_list(db);
            return true;
        }
        if self.reader_sheet_open {
            self.reader_sheet_open = false;
            return true;
        }
        if self.screen == Screen::NovelReader {
            if let Some(nr) = self.novel_reader.as_mut() {
                if nr.sheet_open {
                    nr.sheet_open = false;
                    self.needs_redraw = true;
                    return true;
                }
                if nr.chapters_open {
                    nr.chapters_open = false;
                    self.needs_redraw = true;
                    return true;
                }
                if nr.selection.is_some() {
                    nr.selection = None;
                    self.needs_redraw = true;
                    return true;
                }
            }
        }
        if self.screen == Screen::Player {
            // Back puts a list that is open away first; the video goes on the next one.
            if let Some(p) = self.player.as_mut().filter(|p| p.drawer_open) {
                p.drawer_open = false;
            } else {
                self.close_player(db);
            }
            return true;
        }
        if self.search_active {
            self.dismiss_inline_search(db);
            return true;
        }
        if self.lib_sheet_open {
            self.lib_sheet_open = false;
            return true;
        }
        if self.ext_page_open() {
            self.close_extensions_page();
            return true;
        }
        if self.migrate_confirm.take().is_some() || self.bulk_back() || self.setup_handle_back(db) {
            return true;
        }
        if self.chapter_selection.is_some() {
            self.clear_chapter_selection();
            return true;
        }
        false
    }

    pub(super) fn leave_current_screen(&mut self, db: &MangaDb) {
        if matches!(self.screen, Screen::GlobalSearch | Screen::MigrateSearch) {
            self.cmds.push(AppCmd::CancelGlobalSearch);
        }
        if self.screen == Screen::TrackingLinkLibrary {
            self.tracking_library_left();
        }
        if self.screen == Screen::TrackingImport {
            self.tracking_import_left();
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
        if self.screen == Screen::NovelReader {
            self.cmds.push(AppCmd::CancelReaderPages);
            self.cmds.push(AppCmd::SetKeepScreenOn(false));
            let now = ui_player::wall_ms();
            self.save_novel_progress(now, db);
            self.close_reader_usage(now, db);
            self.novel_reader = None;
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
    }

    pub(super) fn pop_screen_state(&mut self, db: &MangaDb) {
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
            if self.screen == Screen::BulkMigrate && self.bulk.is_some() {
                self.fill_bulk_searches();
            }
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
}
