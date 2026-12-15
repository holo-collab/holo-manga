//! Big-screen mode: sends each press and each question to the open layer or page.

use super::*;

impl AppState {
    /// A panel from the normal interface (the library's sort and filter, a question, a choice)
    /// is open over one of the pages that have their own big-screen drawing: it is a kept panel,
    /// so the highlight and the buttons follow the kept rules until it closes.
    pub fn big_kept_panel_over_page(&self) -> bool {
        self.big_layer().is_none() && self.modal_open() && matches!(self.big_page(), Some(BigPage::Grid | BigPage::Updates | BigPage::Browse | BigPage::Site | BigPage::Search | BigPage::Title))
    }

    /// What the highlight can sit on now: the open layer's, else the page's.
    pub fn big_targets(&self) -> Vec<Target> {
        #[cfg(any(test, feature = "samples"))]
        if let Some(t) = &self.big.test_targets {
            return t.clone();
        }
        if let Some(l) = self.big_layer() {
            return match l {
                BigLayer::Keyboard => self.bs_keyboard_targets(),
                BigLayer::LanQr => self.bs_lan_qr_targets(),
                BigLayer::Options => self.bs_options_targets(),
                BigLayer::Menu => self.bs_menu_targets(),
                BigLayer::Versions => self.bs_versions_targets(),
            };
        }
        if self.big_kept_panel_over_page() {
            return self.bs_kept_targets();
        }
        match self.big_page() {
            Some(BigPage::Grid) => self.bs_grid_targets(),
            Some(BigPage::Updates) => self.bs_updates_targets(),
            Some(BigPage::Browse) => self.bs_browse_targets(),
            Some(BigPage::Site) => self.bs_site_targets(),
            Some(BigPage::Search) => self.bs_search_targets(),
            Some(BigPage::Title) => self.bs_title_targets(),
            Some(BigPage::Kept) => self.bs_kept_targets(),
            Some(BigPage::Reader) => self.bs_reader_targets(),
            Some(BigPage::Player) => self.bs_player_targets(),
            None => Vec::new(),
        }
    }

    /// A button went down. The open layer (else the page) has first refusal; then the common
    /// buttons. True when the press was used.
    pub fn big_press(&mut self, b: PadButton, now_ms: u64, db: &MangaDb) -> bool {
        if !self.big_on() {
            return false;
        }
        self.big_settle_scroll();
        // The host's own dialog or panel is open: it takes every button.
        if self.big.host_owns {
            self.big.host_presses.push(b);
            return true;
        }
        // A layer is modal: it takes every button.
        if let Some(l) = self.big_layer() {
            match l {
                BigLayer::Keyboard => self.bs_keyboard_press(b, now_ms, db),
                BigLayer::LanQr => self.bs_lan_qr_press(b, now_ms, db),
                BigLayer::Options => self.bs_options_press(b, now_ms, db),
                BigLayer::Menu => self.bs_menu_press(b, now_ms, db),
                BigLayer::Versions => self.bs_versions_press(b, now_ms, db),
            };
            return true;
        }
        let page = self.big_page();
        let taken = if self.big_kept_panel_over_page() {
            self.bs_kept_press(b, now_ms, db)
        } else { match page {
            Some(BigPage::Grid) => self.bs_grid_press(b, now_ms, db),
            Some(BigPage::Updates) => self.bs_updates_press(b, now_ms, db),
            Some(BigPage::Browse) => self.bs_browse_press(b, now_ms, db),
            Some(BigPage::Site) => self.bs_site_press(b, now_ms, db),
            Some(BigPage::Search) => self.bs_search_press(b, now_ms, db),
            Some(BigPage::Title) => self.bs_title_press(b, now_ms, db),
            Some(BigPage::Kept) => self.bs_kept_press(b, now_ms, db),
            Some(BigPage::Reader) => self.bs_reader_press(b, now_ms, db),
            Some(BigPage::Player) => self.bs_player_press(b, now_ms, db),
            None => false,
        } };
        if taken {
            return true;
        }
        match b {
            PadButton::Pad(d) => {
                self.big_move(d);
                true
            }
            PadButton::B => self.big_back(db),
            PadButton::Menu => {
                self.big.menu = Some(MenuEntry::Search);
                true
            }
            PadButton::LB | PadButton::RB
                if matches!(page, Some(BigPage::Grid | BigPage::Updates | BigPage::Browse | BigPage::Site | BigPage::Title | BigPage::Search | BigPage::Kept))
                    && !self.tab_switch_blocked() =>
            {
                self.big_switch_tab(if b == PadButton::LB { -1 } else { 1 }, db)
            }
            PadButton::LT => self.big_page_jump(false),
            PadButton::RT => self.big_page_jump(true),
            _ => false,
        }
    }

    /// The hints strip's buttons for the open layer or page.
    pub fn big_hints(&self) -> Vec<(PadButton, &'static str)> {
        if let Some(l) = self.big_layer() {
            return match l {
                BigLayer::Keyboard => self.bs_keyboard_hints(),
                BigLayer::LanQr => self.bs_lan_qr_hints(),
                BigLayer::Options => self.bs_options_hints(),
                BigLayer::Menu => self.bs_menu_hints(),
                BigLayer::Versions => self.bs_versions_hints(),
            };
        }
        if self.big_kept_panel_over_page() {
            return self.bs_kept_hints();
        }
        let mut hints = self.big_page_hints();
        if self.big_b_does_nothing() {
            hints.retain(|h| h.0 != PadButton::B);
        }
        hints
    }

    /// On a home tab with nothing open over it B does nothing, so the strip must not offer it.
    fn big_b_does_nothing(&self) -> bool {
        let home = matches!(self.big_page(), Some(BigPage::Grid | BigPage::Updates | BigPage::Browse));
        home && !self.big_back_marks().iter().any(|m| *m)
    }

    fn big_page_hints(&self) -> Vec<(PadButton, &'static str)> {
        match self.big_page() {
            Some(BigPage::Grid) => self.bs_grid_hints(),
            Some(BigPage::Updates) => self.bs_updates_hints(),
            Some(BigPage::Browse) => self.bs_browse_hints(),
            Some(BigPage::Site) => self.bs_site_hints(),
            Some(BigPage::Search) => self.bs_search_hints(),
            Some(BigPage::Title) => self.bs_title_hints(),
            Some(BigPage::Kept) => self.bs_kept_hints(),
            Some(BigPage::Reader) => self.bs_reader_hints(),
            Some(BigPage::Player) => self.bs_player_hints(),
            None => Vec::new(),
        }
    }

    pub fn big_scroll_room(&self) -> ScrollRoom {
        if self.big_layer() == Some(BigLayer::Versions) {
            return self.bs_versions_room();
        }
        // The keyboard, the options list and the side menu sit over the page and have no scroll
        // of their own: a press that finds nothing further in them must not move the page behind.
        if matches!(self.big_layer(), Some(BigLayer::Keyboard | BigLayer::LanQr | BigLayer::Options | BigLayer::Menu)) {
            return ScrollRoom { max: 0.0, area: self.big_content_rect() };
        }
        if self.big_kept_panel_over_page() {
            return self.bs_kept_scroll_room();
        }
        match self.big_page() {
            Some(BigPage::Grid) => self.bs_grid_scroll_room(),
            Some(BigPage::Updates) => self.bs_updates_scroll_room(),
            Some(BigPage::Browse) => self.bs_browse_scroll_room(),
            Some(BigPage::Site) => self.bs_site_scroll_room(),
            Some(BigPage::Search) => self.bs_search_scroll_room(),
            Some(BigPage::Title) => self.bs_title_scroll_room(),
            Some(BigPage::Kept) => self.bs_kept_scroll_room(),
            Some(BigPage::Reader) => self.bs_reader_scroll_room(),
            Some(BigPage::Player) => self.bs_player_scroll_room(),
            None => ScrollRoom { max: 0.0, area: self.big_content_rect() },
        }
    }

    /// The highlight's frame, when something is highlighted.
    pub fn big_focus_rect(&self) -> Option<Rect> {
        self.big.focus.map(|_| self.big.focus_rect)
    }

    /// What B can close without leaving the page: a question, a list, a sheet, chosen titles.
    fn big_back_marks(&self) -> [bool; 13] {
        [
            self.modal_open(),
            self.phone_prompt.is_some(),
            self.history_dialog.is_some(),
            self.torrentio_notice,
            self.addons.asking_delete.is_some(),
            self.title_menu.is_some(),
            self.choice_menu.is_some(),
            self.cover_menu.is_some(),
            self.lib_selection.is_some(),
            self.chapter_selection.is_some(),
            self.lib_sheet_open || self.reader_sheet_open || self.jump_open || self.search_active,
            self.ext_page_open() || self.migrate_confirm.is_some() || self.player.as_ref().is_some_and(|p| p.drawer_open),
            // A tracker's page of the tracking sheet: B steps up to the summary.
            self.tracking.sheet.as_ref().is_some_and(|s| s.page.is_some()),
        ]
    }

    /// B: goes back one step. Coming back from a page the side menu opened reopens the menu;
    /// on a home tab with nothing open, does nothing. True when something changed,
    /// including when it only closed a panel, a question or a list.
    pub(crate) fn big_back(&mut self, db: &MangaDb) -> bool {
        let before = (self.screen.clone(), self.back_stack.len());
        let marks = self.big_back_marks();
        // On a home tab B never changes the tab (the normal back would step through the tabs
        // visited): it only closes what is open over the page, else it does nothing.
        if self.big_b_does_nothing() {
            return false;
        }
        self.handle_back(db);
        if marks[0] && !self.modal_open() {
            self.kept_after_panel(true, Target { id: 0, rect: Rect::new(0.0, 0.0, 0.0, 0.0) });
        }
        // Back on Updates after a reader or player: show what was read there at once.
        if self.big_page() == Some(BigPage::Updates) && before.0 != self.screen {
            self.bs_updates_reload(db);
        }
        let depth = self.back_stack.len();
        if let Some((d, entry)) = self.big.menu_origin {
            if depth <= d {
                self.big.menu_origin = None;
                self.big.menu = Some(entry);
                return true;
            }
        }
        if before != (self.screen.clone(), depth) || marks != self.big_back_marks() {
            return true;
        }
        false
    }
}
