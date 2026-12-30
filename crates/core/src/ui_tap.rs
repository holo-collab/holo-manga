//! Tap dispatch, classic library sheet, migration confirm sheet, and extensions tap handling.

use super::*;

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


impl AppState {
    fn trigger_library_sync_toast(&mut self) {
        let n = self.queue_library_sync();
        let msg = self.library_sync_message(n);
        self.toast(msg);
    }

    fn tap_media_switch(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let p = self.media_switch_rect();
        if !p.contains(x, y) {
            return false;
        }
        let kinds = self.available_media_kinds();
        let idx = (((x - p.x) / p.w.max(1.0) * kinds.len() as f32).floor().max(0.0) as usize).min(kinds.len() - 1);
        let kind = kinds[idx];
        if kind != self.media_kind() {
            self.set_media_kind(kind, db);
        }
        true
    }

    pub(super) fn handle_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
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
        if self.handle_overlay_tap(x, y, now_ms, db) {
            return;
        }
        if self.handle_nav_tap(x, y, db) {
            return;
        }
        if y < self.header_bottom() {
            self.handle_header_tap(x, y, db);
            return;
        }
        self.handle_body_tap(x, y, now_ms, db);
    }

    fn handle_overlay_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) -> bool {
        let hb = self.header_bottom();
        if self.screen == Screen::Reader {
            self.handle_reader_tap(x, y, now_ms, db);
            return true;
        }
        if self.screen == Screen::NovelReader {
            self.handle_novel_tap(x, y, now_ms, db);
            return true;
        }
        if self.ble_nearby.is_some() {
            self.ble_nearby_tap(x, y, db);
            return true;
        }
        if self.restore_dest.is_some() {
            self.restore_dest_tap(x, y);
            return true;
        }
        if self.offline_qr_restore.is_some() {
            self.offline_qr_restore_tap(x, y, db);
            return true;
        }
        if self.offline_qr.is_some() {
            self.offline_qr_tap(x, y, db);
            return true;
        }
        if self.lan_qr.is_some() {
            self.lan_qr_tap(x, y, db);
            return true;
        }
        if self.history_dialog.is_some() {
            self.history_dialog_tap(x, y, db);
            return true;
        }
        if self.torrentio_notice {
            self.torrentio_notice_tap(x, y, db);
            return true;
        }
        if self.tracking.question.is_some() {
            self.tracking_alert_tap(x, y, db);
            return true;
        }
        if self.addons.asking_delete.is_some() || self.addons.asking_source.is_some() {
            self.addon_dialog_tap(x, y, db);
            return true;
        }
        if self.screen == Screen::MangaDetail && self.selecting_chapters() {
            self.selection_tap(x, y, db);
            return true;
        }
        if self.screen == Screen::MangaDetail && self.title_menu.is_some() {
            self.title_menu_tap(x, y, db);
            return true;
        }
        if self.choice_menu.is_some() {
            self.choice_tap(x, y, db);
            return true;
        }
        if self.cover_menu.is_some() {
            self.cover_menu_tap(x, y, db);
            return true;
        }
        if self.title_info_tap(x, y, db) {
            return true;
        }
        if self.tracking_panel_tap(x, y, db) {
            return true;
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
            return true;
        }
        if matches!(self.screen, Screen::Setup(_)) {
            self.setup_tap(x, y, db);
            return true;
        }
        // Modal bottom sheets first (Mihon Filter/Sort/Display sheet & Migration Confirm sheet)
        if self.lib_sheet_open {
            self.handle_lib_sheet_tap(x, y, db);
            return true;
        }
        if self.migrate_confirm.is_some() {
            self.handle_migrate_confirm_tap(x, y, now_ms as i64, db);
            return true;
        }
        false
    }

    fn handle_nav_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let d = self.density;
        // Unfolded Left Navigation Rail OR Folded Bottom 5-tab bar on Main screens
        if self.use_nav_rail() && x < self.nav_rail_width() {
            // Modern's sidebar is an inset panel: the margin around it is not a tab.
            if self.modern() && self.wide_sidebar() {
                let (start, item) = self.sidebar_layout();
                let row = if y >= start { ((y - start) / item) as usize } else { usize::MAX };
                if row >= MainTab::ALL.len() || !self.side_row(row).contains(x, y) {
                    return true;
                }
            }
            // So is the glass rail's: the strip round its panel is not a tab.
            if self.rail_glass() && !self.rail_panel_rect().contains(x, y) {
                return true;
            }
            let (start_y, item_h) = self.nav_rail_layout();
            if y >= start_y && y < start_y + item_h * MainTab::ALL.len() as f32 {
                let idx = ((y - start_y) / item_h).floor() as usize;
                if let Some(&tab) = MainTab::ALL.get(idx) {
                    self.switch_main_tab(tab, db);
                }
            }
            return true;
        }
        // The pill's Stop, over the bar.
        if self.library_pill_tap(x, y, db) {
            return true;
        }
        // Picking covers: the tray is where the bar was, and covers are picked, not opened.
        if self.library_flow() && self.selecting_titles() && y >= self.header_bottom() && self.title_selection_tap(x, y, db) {
            return true;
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
                return true;
            }
            if hit {
                let idx = if self.floating_bar() {
                    glass_parts::bar_column_at(bar, x, MainTab::ALL.len(), d)
                } else {
                    let tab_w = bar.w / MainTab::ALL.len() as f32;
                    (((x - bar.x) / tab_w).floor().max(0.0) as usize).min(MainTab::ALL.len() - 1)
                };
                self.switch_main_tab(MainTab::ALL[idx], db);
                return true;
            }
        }
        false
    }

    fn handle_header_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let d = self.density;
        let cx = self.content_left();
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
        if self.shows_media_switch() && !self.top_scrolls() && self.media_switch_tappable() && self.tap_media_switch(x, y, db) {
            return;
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
                    self.trigger_library_sync_toast();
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
                    self.trigger_library_sync_toast();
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
                    self.trigger_library_sync_toast();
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
                        self.open_extensions_tab();
                    } else if self.header_box_hit(1, x, y, x > self.width - 144.0 * d) {
                        self.open_language_picker();
                    } else if self.header_box_hit(0, x, y, x > self.width - 184.0 * d) {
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
                        self.open_inline_search(cur, self.tr("Search extensions..."));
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
                    if self.active_source_has_menu() {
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
            Screen::MigrateTargets => {
                if self.header_box_hit(0, x, y, x > self.width - 60.0 * d) {
                    let cur = self.migrate_targets_query().to_string();
                    self.open_inline_search(cur, self.tr("Search sources..."));
                }
            }
            Screen::Statistics => {
                if self.header_box_hit(0, x, y, x > self.classic_zone_left(86.0)) {
                    self.ask_reset_statistics();
                }
            }
            Screen::GlobalSearch if self.glass_page() => {
                if self.search_clear_rect().is_some_and(|c| c.contains(x, y)) {
                    self.open_inline_search(String::new(), self.tr("Search all sources..."));
                } else if self.search_field_rect().is_some_and(|f| f.contains(x, y)) {
                    let cur = self.global_query.clone();
                    self.open_inline_search(cur, self.tr("Search all sources..."));
                }
            }
            Screen::GlobalSearch => {
                if self.header_box_hit(1, x, y, x > self.width - 60.0 * d) {
                    let cur = self.global_query.clone();
                    self.open_inline_search(cur, self.tr("Search all sources..."));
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
                } else if self.detail_airing_bell_shown() {
                    if self.header_box_hit(1, x, y, false) {
                        if let Some(mid) = self.detail_manga.as_ref().map(|m| m.id) {
                            self.toggle_airing_notify(mid, db);
                        }
                    } else if self.header_box_hit(2, x, y, false) {
                        self.open_more_menu(db);
                    }
                } else if self.header_box_hit(1, x, y, false) {
                    self.open_more_menu(db);
                }
            }
            Screen::MangaDetail if self.title_flow_on() => {
                if self.detail_airing_bell_shown() {
                    if self.header_box_hit(0, x, y, false) {
                        if let Some(mid) = self.detail_manga.as_ref().map(|m| m.id) {
                            self.toggle_airing_notify(mid, db);
                        }
                    } else if self.header_box_hit(1, x, y, false) {
                        self.open_more_menu(db);
                    }
                } else if self.header_box_hit(0, x, y, false) {
                    self.open_more_menu(db);
                }
            }
            Screen::MangaDetail => {
                if self.header_box_hit(0, x, y, x > self.width - 60.0 * d) {
                    self.refresh_detail_manga();
                } else if self.detail_airing_bell_shown() && x > self.width - 108.0 * d && x <= self.width - 60.0 * d {
                    if let Some(mid) = self.detail_manga.as_ref().map(|m| m.id) {
                        self.toggle_airing_notify(mid, db);
                    }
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
            Screen::AiringSchedule => {
                if self.header_box_hit(0, x, y, x > self.width - 100.0 * d) {
                    self.refresh_airing_schedule(true);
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
    }

    fn handle_body_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
        let d = self.density;
        let hb = self.header_bottom();

        // The Manga | Anime control is pinned: it is tapped where it is now.
        if self.top_scrolls() && !self.library_flow() && self.media_switch_tappable() && self.tap_media_switch(x, y, db) {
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
                            self.tap_continue_card(x, y, db);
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
                        let msg = match self.kind() {
                            1 => self.tr("Showing all library anime"),
                            2 => self.tr("Showing all library novels"),
                            _ => self.tr("Showing all library manga"),
                        };
                        self.toast(msg);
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
                        if visible_sources.is_empty() && !self.discover_banner_shown() {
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
                            if sec == SettingsSection::DataStorage {
                                self.cmds.push(AppCmd::RefreshCacheStatus);
                            }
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
                // "Select all" line (plus optional "Select duplicates" chip when copies already
                // exist on another source), then one row per manga. With any ticked, the bottom
                // bar offers Remove (left) and Migrate (right).
                if !self.migrate_selected.is_empty() && y >= self.bulk_bar_top() {
                    if x < self.width * 0.5 {
                        self.ask_remove_migrate_selected();
                    } else {
                        self.prepare_bulk_migrate();
                    }
                    return;
                }
                let list = self.migrate_source_mangas();
                let row_h = 68.0 * d;
                let rel_y = y - hb + self.scroll_y;
                let all_h = MIGRATE_ALL_ROW_H * d;
                let hdr_h = self.migrate_source_header_h();
                if rel_y < 0.0 {
                    return;
                }
                if rel_y < all_h {
                    self.select_all_for_migrate();
                    return;
                }
                if rel_y < hdr_h {
                    self.select_duplicates_for_migrate();
                    return;
                }
                let idx = ((rel_y - hdr_h) / row_h) as usize;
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
            Screen::TrackingLog | Screen::TrackingLinkLibrary | Screen::TrackingImport => self.handle_tracking_page_tap(x, y, db),
            Screen::AiringSchedule => self.airing_tap(x, y, db),
            Screen::Discover => self.discover_tap(x, y, db),
            Screen::TranslateModels => self.handle_model_picker_tap(y, db),
            Screen::TranslateLanguages => self.handle_language_picker_tap(y, db),
            Screen::Setup(_) => {}
            Screen::Reader | Screen::NovelReader | Screen::Player => {}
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
        let snap = self.ext_meta_cached();
        for &(ry, rh, row) in &snap.top_rows {
            if rel_y < ry || rel_y > ry + rh {
                continue;
            }
            match row {
                ExtRow::KindTabs => {
                    let (cx, cw) = (self.content_left() + 16.0 * d, self.content_width() - 32.0 * d);
                    let kinds = self.available_media_kinds();
                    let idx = (((x - cx) / cw.max(1.0) * kinds.len() as f32).floor().max(0.0) as usize).min(kinds.len() - 1);
                    let kind = kinds[idx];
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
                    } else if self.ext_lang_filter == "INST" && !snap.missing.is_empty() {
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
                    if !snap.missing.is_empty() {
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
        let list_start = snap.list_start;
        if rel_y < list_start {
            return;
        }
        let view = &snap.filtered;
        let manage_y = snap.manage_y;
        if rel_y >= manage_y {
            let (mx, mw) = self.ext_manage_frame();
            if rel_y <= manage_y + EXT_MANAGE_H * d && x >= mx && x < mx + mw {
                self.open_extension_repos();
            }
            return;
        }
        let counts = if self.glass_page() { snap.group_counts } else { (0, 0) };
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
}
