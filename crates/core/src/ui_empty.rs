//! The empty pages: a tile with a line icon, one 17 line, a grey line or two under it, and
//! at most one grey 44 button. Library, Updates, History and Browse all use this one part;
//! its rectangles come from `EmptyLayout::build`, which the drawing and the taps share.

use super::glass_parts as gp;
use super::ui_parts::{button_h_dp, ButtonSize};
use super::*;

/// The icon in an empty page's tile (the drawing side maps these to its line icons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyIcon {
    Book,
    Retry,
    Clock,
    Compass,
    Filter,
}

/// What an empty page says, and where its parts are.
#[derive(Clone, Debug, PartialEq)]
pub struct EmptyPage {
    pub icon: EmptyIcon,
    pub title: String,
    pub text: String,
    /// The one grey button's words; None when the page has no button.
    pub button: Option<String>,
    /// A second grey button under it (Browse: Read my own files).
    pub second_button: Option<String>,
    pub layout: EmptyLayout,
}

/// How many lines a grey line of `text` takes in `avail` px of room (none for no words): counted from its length
/// (about 7.8 dp a letter), so the drawing and the button under it agree without measuring.
pub fn empty_text_lines(text: &str, avail: f32, d: f32) -> usize {
    if text.trim().is_empty() {
        return 0;
    }
    ((text.chars().count() as f32 * 7.8 / (avail / d.max(0.01))).ceil() as usize).clamp(1, 4)
}

impl EmptyLayout {
    /// The parts of an empty page in a column `left`/`width` wide, the tile `top` from the
    /// top: a 64 tile, the 17 line 16 under it, the grey line 6 under that and, 24 under
    /// the words, a button of `first_h_dp` and, 12 under it, one of `second_h_dp`. A button
    /// of height 0 is not there.
    pub fn build(left: f32, width: f32, top: f32, d: f32, lines: usize, first_h_dp: f32, second_h_dp: f32) -> EmptyLayout {
        let icon_s = 64.0 * d;
        let icon = Rect::new(left + (width - icon_s) * 0.5, top, icon_s, icon_s);
        let title = Rect::new(left + 2.0 * gp::SIDE_DP * d, icon.y + icon.h + 16.0 * d, width - 4.0 * gp::SIDE_DP * d, 21.0 * d);
        let text = Rect::new(title.x, title.y + title.h + if lines > 0 { 6.0 * d } else { 0.0 }, title.w, lines as f32 * 21.0 * d);
        let open = Rect::new(title.x, text.y + text.h + 24.0 * d, title.w, first_h_dp * d);
        let second = Rect::new(title.x, open.y + open.h + if first_h_dp > 0.0 { 12.0 * d } else { 0.0 }, title.w, second_h_dp * d);
        EmptyLayout { icon, title, text, lines, open, second }
    }
}

impl EmptyLayout {
    /// The touch layout of Modern's empty page, as the kit draws it: the symbol in a 56 dp
    /// CIRCLE with its words under it, set between the page's `top` and the buttons, and
    /// the buttons as wide capsules (16 in from the sides, the first 48 high at least) piled at
    /// the bottom, 12 apart, the first one lowest (it is the main action): `bottom` is where
    /// the lowest ends. A button of height 0 is not there.
    #[allow(clippy::too_many_arguments)]
    pub fn build_bottom(left: f32, width: f32, top: f32, bottom: f32, d: f32, lines: usize, first_h_dp: f32, second_h_dp: f32) -> EmptyLayout {
        let first_h = if first_h_dp > 0.0 { first_h_dp.max(gp::BTN_MAIN_DP) } else { 0.0 };
        let second_h = if second_h_dp > 0.0 { second_h_dp.max(gp::BTN_MAIN_DP) } else { 0.0 };
        let (bx, bw) = (left + gp::SIDE_DP * d, width - 2.0 * gp::SIDE_DP * d);
        let open = Rect::new(bx, bottom - first_h * d, bw, first_h * d);
        let second = Rect::new(bx, open.y - if first_h > 0.0 && second_h > 0.0 { 12.0 * d } else { 0.0 } - second_h * d, bw, second_h * d);
        let stack_top = if second_h > 0.0 { second.y } else if first_h > 0.0 { open.y } else { bottom };
        let icon_s = 56.0 * d;
        let block = icon_s + (14.0 + 21.0 + if lines > 0 { 6.0 } else { 0.0 } + lines as f32 * 21.0) * d;
        let free = (stack_top - 16.0 * d) - top - block;
        let y0 = top + (free * 0.42).max(0.0);
        let icon = Rect::new(left + (width - icon_s) * 0.5, y0, icon_s, icon_s);
        let title = Rect::new(left + 2.0 * gp::SIDE_DP * d, icon.y + icon.h + 14.0 * d, width - 4.0 * gp::SIDE_DP * d, 21.0 * d);
        let text = Rect::new(title.x, title.y + title.h + if lines > 0 { 6.0 * d } else { 0.0 }, title.w, lines as f32 * 21.0 * d);
        EmptyLayout { icon, title, text, lines, open, second }
    }
}

impl EmptyLayout {
    /// The one arrangement of an empty page on every screen and in every look: the symbol, the
    /// words and the buttons as one block, centred a little above the middle of the room between
    /// `top` and `bottom`, the main action first and the second under it, both as wide capsules
    /// (16 in from the column's sides). A button of height 0 is not there.
    #[allow(clippy::too_many_arguments)]
    pub fn build_centered(left: f32, width: f32, top: f32, bottom: f32, d: f32, lines: usize, first_h_dp: f32, second_h_dp: f32) -> EmptyLayout {
        let first_h = if first_h_dp > 0.0 { first_h_dp.max(gp::BTN_MAIN_DP) } else { 0.0 };
        let second_h = if second_h_dp > 0.0 { second_h_dp.max(gp::BTN_MAIN_DP) } else { 0.0 };
        let icon_s = 56.0 * d;
        let gap = 14.0;
        let words = (gap + 21.0 + if lines > 0 { 6.0 } else { 0.0 } + lines as f32 * 21.0) * d;
        let buttons = (if first_h > 0.0 { 24.0 + first_h } else { 0.0 } + if second_h > 0.0 { 12.0 + second_h } else { 0.0 }) * d;
        let block = icon_s + words + buttons;
        let y0 = top + ((bottom - top - block) * 0.42).max(0.0);
        let icon = Rect::new(left + (width - icon_s) * 0.5, y0, icon_s, icon_s);
        let title = Rect::new(left + 2.0 * gp::SIDE_DP * d, icon.y + icon.h + gap * d, width - 4.0 * gp::SIDE_DP * d, 21.0 * d);
        let text = Rect::new(title.x, title.y + title.h + if lines > 0 { 6.0 * d } else { 0.0 }, title.w, lines as f32 * 21.0 * d);
        let (bx, bw) = (left + gp::SIDE_DP * d, width - 2.0 * gp::SIDE_DP * d);
        let open = Rect::new(bx, text.y + text.h + 24.0 * d, bw, first_h * d);
        let second = Rect::new(bx, open.y + open.h + if first_h > 0.0 && second_h > 0.0 { 12.0 * d } else { 0.0 }, bw, second_h * d);
        EmptyLayout { icon, title, text, lines, open, second }
    }
}

impl AppState {
    /// An empty page's parts, laid out one way on a phone, a computer and in both looks (see
    /// `EmptyLayout::build_centered`): `top` is 96 under the page's top, as the callers give it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn empty_build(&self, left: f32, width: f32, top: f32, lines: usize, first_h_dp: f32, second_h_dp: f32) -> EmptyLayout {
        let d = self.density;
        let bottom = if self.floating_bar() { self.bottom_bar_top() - 16.0 * d } else { self.height - self.bot_ins };
        EmptyLayout::build_centered(left, width, top - 96.0 * d, bottom, d, lines, first_h_dp, second_h_dp)
    }

    /// The Library when the search or the filters hide every title: the same empty page as an empty library, with one button
    /// ("Show all") that clears them.
    pub fn library_filtered_empty_page(&self) -> Option<EmptyPage> {
        let total = self.lib_titles().len();
        if total == 0 || self.visible_library_count() != 0 {
            return None;
        }
        let d = self.density;
        let area = if self.private_view() { self.tr("Private Library") } else { self.tr("Library") };
        let (title, text) = (format!("No matching manga in {area}"), format!("{total} manga hidden by active search or filters"));
        let (left, width) = self.empty_column();
        let lines = empty_text_lines(&text, width - 4.0 * gp::SIDE_DP * d, d);
        let top = self.library_flow_layout().map_or_else(|| self.library_grid_top(), |f| f.grid_top);
        let btn_h = button_h_dp(ButtonSize::Main, self.modern());
        let layout = self.empty_build(left, width, top + 96.0 * d, lines, btn_h, 0.0);
        Some(EmptyPage { icon: EmptyIcon::Filter, title, text, button: Some(self.tr("Show all").into()), second_button: None, layout })
    }

    /// A third shortcut when it fits above the navigation controls.
    pub fn extra_empty_button(&self, layout: &EmptyLayout) -> Option<Rect> {
        let d = self.density;
        let after = layout.second;
        let button = Rect::new(after.x, after.y + after.h + 12.0 * d, after.w, 44.0 * d);
        let bottom = if self.floating_bar() { self.bottom_bar_top() } else { self.page_bottom() };
        (button.y + button.h + 8.0 * d <= bottom).then_some(button)
    }

    pub fn library_import_button(&self, layout: &EmptyLayout) -> Option<Rect> {
        if self.private_view() || self.kind() != 0 { return None; }
        self.extra_empty_button(layout)
    }

    /// A page with one grey button under its words.
    fn one_button_page(&self, icon: EmptyIcon, title: &str, text: &str, button: Option<&str>) -> EmptyPage {
        self.empty_page(icon, title, text, button, None)
    }

    /// The column an empty page is set in: the page on a phone, a 440 strip on a wide window.
    pub(crate) fn empty_column(&self) -> (f32, f32) {
        let d = self.density;
        let (left, width) = (self.content_left(), self.content_width());
        let w = width.min(440.0 * d);
        (left + (width - w) * 0.5, w)
    }

    fn empty_page(&self, icon: EmptyIcon, title: &str, text: &str, button: Option<&str>, second: Option<&str>) -> EmptyPage {
        let d = self.density;
        let (left, width) = self.empty_column();
        let lines = empty_text_lines(text, width - 4.0 * gp::SIDE_DP * d, d);
        let btn_h = if button.is_some() { button_h_dp(ButtonSize::Standard, self.modern()) } else { 0.0 };
        let second_h = if second.is_some() { btn_h } else { 0.0 };
        let layout = self.empty_build(left, width, self.page_top() + 96.0 * d, lines, btn_h, second_h);
        EmptyPage { icon, title: title.into(), text: text.into(), button: button.map(str::to_string), second_button: second.map(str::to_string), layout }
    }

    /// Updates with nothing in it (and no check running): "No new chapters".
    pub fn updates_empty_page(&self) -> Option<EmptyPage> {
        if !self.updates.is_empty() || self.lib_sync.is_some() {
            return None;
        }
        let anime = self.kind() == 1;
        if self.library.is_empty() {
            let title = if anime { self.tr("Add anime to see updates") } else { self.tr("Add manga to see updates") };
            return Some(self.one_button_page(EmptyIcon::Compass, title, "", Some(self.tr("Open Browse"))));
        }
        if self.update_errors_has_reasons() {
            return Some(self.one_button_page(EmptyIcon::Retry, self.tr("Some updates failed"), "", Some(self.tr("Review failures"))));
        }
        let title = if self.update_stopped.is_some() {
            self.tr("Update stopped")
        } else if self.updates_checked_ms <= 0 {
            if anime { self.tr("Check for new episodes") } else { self.tr("Check for new chapters") }
        } else if anime {
            self.tr("No new episodes")
        } else {
            self.tr("No new chapters")
        };
        Some(self.one_button_page(EmptyIcon::Retry, title, "", Some(self.tr("Check now"))))
    }

    /// History with nothing in it: "Nothing read yet". A search that finds no row is "Nothing matches".
    pub fn history_empty_page(&self) -> Option<EmptyPage> {
        let anime = self.kind() == 1;
        if self.history.is_empty() {
            let title = if anime { self.tr("Nothing watched yet") } else { self.tr("Nothing read yet") };
            return Some(self.one_button_page(EmptyIcon::Clock, title, "", Some(self.tr("Open Library"))));
        }
        let none_match = !self.history_query.trim().is_empty() && !self.history_layout().iter().any(|(_, _, r)| matches!(r, HistoryRow::Item(_)));
        none_match.then(|| self.one_button_page(EmptyIcon::Clock, self.tr("Nothing matches"), "", None))
    }

    /// Browse with no sources to show: "No sources yet", with the Extensions button.
    pub fn browse_empty_page(&self) -> Option<EmptyPage> {
        if self.screen != Screen::Main(MainTab::Browse) || self.browse_subtab != BrowseSubTab::Sources {
            return None;
        }
        let visible = self.filtered_sources();
        if !self.source_query.trim().is_empty() {
            if !visible.is_empty() { return None; }
            return Some(self.one_button_page(EmptyIcon::Compass, self.tr("Nothing matches"), "", None));
        }
        if visible.len() == 1 && visible[0].is_local {
            let import = if cfg!(target_os = "ios") { self.tr("Import files") } else { self.tr("Choose folder") };
            return Some(self.empty_page(EmptyIcon::Book, self.tr("Import your comics"), self.tr("Copy CBZ or ZIP comics into your local manga folder, then rescan."), Some(import), Some(self.tr("Add source"))));
        }
        if !visible.is_empty() { return None; }
        Some(self.empty_page(EmptyIcon::Compass, self.tr("No sources yet"), "", Some(self.tr("Extensions")), Some(self.tr("Read my own files"))))
    }

    /// Local source with no comics: offer import and a refresh after files were copied manually.
    pub fn local_empty_page(&self) -> Option<EmptyPage> {
        if self.screen != Screen::SourceBrowse
            || self.active_source.as_ref().map(|s| s.id) != Some(LOCAL_SOURCE_ID)
            || self.browse_loading || self.browse_error.is_some() || !self.browse_items.is_empty()
        {
            return None;
        }
        let import = if cfg!(target_os = "ios") { self.tr("Import files") } else { self.tr("Choose folder") };
        Some(self.empty_page(EmptyIcon::Book, self.tr("No comics here yet"), self.tr("Import CBZ or ZIP files, or copy them into your local manga folder and rescan."), Some(import), Some(self.tr("Rescan"))))
    }

    /// A non-local source feed (e.g. search or filtered browse) that returned no titles cleanly.
    pub fn source_empty_page(&self) -> Option<EmptyPage> {
        if self.screen != Screen::SourceBrowse
            || self.active_source.as_ref().is_none_or(|s| s.id == LOCAL_SOURCE_ID)
            || self.browse_loading
            || self.browse_error.is_some()
            || !self.browse_items.is_empty()
        {
            return None;
        }
        let d = self.density;
        let query = self.browse_query.trim();
        let filters_on = self.filters_changed() || self.browse_filters_applied;
        let (icon, title, text, button, second): (EmptyIcon, &str, String, Option<&str>, Option<&str>) = if !query.is_empty() {
            (
                EmptyIcon::Compass,
                self.tr("No results"),
                format!("Nothing matched \"{query}\"."),
                Some(self.tr("Clear search")),
                filters_on.then_some(self.tr("Reset filters")),
            )
        } else if filters_on {
            (
                EmptyIcon::Filter,
                self.tr("No results"),
                self.tr("No titles matched these filters.").into(),
                Some(self.tr("Reset filters")),
                None,
            )
        } else {
            (EmptyIcon::Retry, self.tr("No results"), String::new(), Some(self.tr("Try again")), None)
        };
        let (left, width) = self.empty_column();
        let lines = empty_text_lines(&text, width - 4.0 * gp::SIDE_DP * d, d);
        let btn_h = button_h_dp(ButtonSize::Standard, self.modern());
        let second_h = if second.is_some() { btn_h } else { 0.0 };
        let grid_top = self.header_bottom() + self.browse_bar_h();
        let layout = self.empty_build(left, width, grid_top + 96.0 * d, lines, btn_h, second_h);
        Some(EmptyPage {
            icon,
            title: title.into(),
            text,
            button: button.map(str::to_string),
            second_button: second.map(str::to_string),
            layout,
        })
    }

    /// The Extensions page with no compatible list added: "No extension lists yet" and one button, Add a list.
    /// With a list added but nothing installed the page keeps its rows.
    /// With a compatible list added and nothing loaded from it: "No extensions found", Refresh, and a way to the lists.
    pub fn extensions_empty_page(&self) -> Option<EmptyPage> {
        if self.screen != Screen::Main(MainTab::Browse) || self.browse_subtab != BrowseSubTab::Extensions || !self.repo_extensions.is_empty() {
            return None;
        }
        if !self.has_compatible_repo() {
            let text = if !self.unmatched_library_sources().is_empty() {
                if self.converted_extensions {
                    self.tr("Extensions needed — add a JS repo to install them")
                } else {
                    self.tr("Extensions needed — add an APK repo to install them")
                }
            } else {
                ""
            };
            return Some(self.one_button_page(EmptyIcon::Compass, self.tr("No extension lists yet"), text, Some(self.tr("Add a list"))));
        }
        Some(self.empty_page(EmptyIcon::Compass, self.tr("No extensions found"), "", Some(self.tr("Refresh")), Some(self.tr("Extension repositories"))))
    }

    /// A tap on the Extensions page's empty state: true when it was on the button (which opens the repositories page).
    pub(crate) fn extensions_empty_tap(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = self.extensions_empty_page() else { return false };
        if p.layout.second.contains(x, y) {
            self.open_extension_repos();
        } else if p.layout.open.contains(x, y) {
            if !self.has_compatible_repo() {
                self.open_extension_repos();
            } else {
                // Refresh: ask each compatible list again.
                for repo in self.repos.clone() {
                    if !self.repo_is_incompatible(&repo) {
                        self.request_repo_list(repo.url);
                    }
                }
            }
        }
        true
    }

    /// A tap on an empty page's button: true when the page had it and the tap was on it.
    pub(crate) fn empty_page_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let tab = match self.screen {
            Screen::Main(t) => t,
            _ => return false,
        };
        match tab {
            MainTab::Updates => {
                let Some(p) = self.updates_empty_page() else { return false };
                if p.button.is_none() || !p.layout.open.contains(x, y) {
                    return false;
                }
                if self.library.is_empty() {
                    self.open_main_tab_fresh(MainTab::Browse, db);
                } else if self.update_errors_has_reasons() {
                    self.push_screen(Screen::UpdateErrors);
                } else if self.queue_library_sync() == 0 && self.lib_sync.is_none() {
                    self.toast(self.tr("Nothing to check yet"));
                }
                true
            }
            MainTab::History => {
                let Some(p) = self.history_empty_page() else { return false };
                if p.button.is_none() || !p.layout.open.contains(x, y) {
                    return false;
                }
                self.open_main_tab_fresh(MainTab::Library, db);
                true
            }
            MainTab::Browse => {
                let Some(p) = self.browse_empty_page() else { return false };
                let visible = self.filtered_sources();
                let local_only = visible.len() == 1 && visible[0].is_local;
                if p.layout.open.contains(x, y) && local_only {
                    self.cmds.push(AppCmd::PickLocalFolder);
                    return true;
                }
                if p.layout.second.contains(x, y) {
                    if local_only {
                        self.open_extensions_tab();
                        return true;
                    }
                    self.cmds.push(AppCmd::PickLocalFolder);
                    return true;
                }
                if p.button.is_none() || !p.layout.open.contains(x, y) {
                    return false;
                }
                self.open_extensions_tab();
                true
            }
            MainTab::Library | MainTab::More => false,
        }
    }

    pub(crate) fn local_empty_tap(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = self.local_empty_page() else { return false };
        if p.layout.open.contains(x, y) {
            self.cmds.push(AppCmd::PickLocalFolder);
            return true;
        }
        if p.layout.second.contains(x, y) {
            self.set_browse_feed(BrowseFeed::Popular, String::new());
            return true;
        }
        false
    }

    pub(crate) fn source_empty_tap(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = self.source_empty_page() else { return false };
        if p.layout.open.contains(x, y) {
            if !self.browse_query.trim().is_empty() {
                self.browse_query.clear();
                self.close_inline_search();
                self.set_browse_feed(BrowseFeed::Popular, String::new());
            } else if self.filters_changed() || self.browse_filters_applied {
                self.browse_filters = self.browse_filters_default.clone();
                self.browse_filters_applied = false;
                self.set_browse_feed(BrowseFeed::Popular, String::new());
            } else {
                let (feed, query) = (self.browse_feed, self.browse_query.clone());
                self.set_browse_feed(feed, query);
            }
            return true;
        }
        if p.second_button.is_some() && p.layout.second.contains(x, y) {
            self.browse_filters = self.browse_filters_default.clone();
            self.browse_filters_applied = false;
            let q = self.browse_query.clone();
            self.set_browse_feed(BrowseFeed::Search, q);
            return true;
        }
        false
    }
}
