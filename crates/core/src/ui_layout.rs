//! Responsive frame sizing, sidebar/rail/bottom bar geometry, category strip, and cover grid metrics.

use super::*;

/// See [AppState::grid_metrics]: margins, gaps, card size, and the room under each cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridMetrics {
    pub pad: f32,
    pub pad_top: f32,
    pub gap_x: f32,
    pub gap_y: f32,
    pub card_w: f32,
    pub cover_h: f32,
    pub below: f32,
}

impl AppState {
    /// Where the list of a sub-page (Categories, the language and model pickers) starts: 11 dp
    /// under the header row, so its card is 16 under the header's buttons like every other page's
    /// first card. The big-screen mode keeps the header's bottom.
    pub fn subpage_list_top(&self) -> f32 {
        self.header_bottom() + if self.big_on() { 0.0 } else { glass_parts::PAGE_TOP_DP * self.density }
    }

    pub fn header_bottom(&self) -> f32 {
        // The glass phone's tab pages have a one-row header: the switch under it scrolls with
        // the page (see `page_top`).
        self.top_ins + 54.0 * self.density + self.desk_switch_extra()
    }

    /// A computer's Modern header puts the Manga | Anime switch beside the title. When title,
    /// switch and buttons do not fit on the one row, the switch drops to a row of its own
    /// under it (never over the title).
    pub fn desk_switch_wraps(&self) -> bool {
        if !(self.desk_modern_page() && self.shows_media_switch()) || self.ext_has_back() || self.narrow_desk() {
            return false;
        }
        let d = self.density;
        let Screen::Main(tab) = self.screen else { return false };
        let right = self.header_rects().trailing.map_or(self.content_left() + self.content_width() - glass_parts::SIDE_DP * d, |t| t.x);
        let title_w = ((self.tr(tab.label()).chars().count() as f32 * 15.0).max(DESK_TITLE_SLOT_DP) * d).max(self.main_title_widest.1);
        let w = if self.available_media_kinds().len() >= 3 { 300.0 * d } else { DESK_SWITCH_W_DP * d };
        let need = glass_parts::SIDE_DP * d + title_w + glass_parts::HEADER_GAP_DP * d + w + glass_parts::HEADER_GAP_DP * d;
        self.content_left() + need > right
    }

    /// The extra header height while the switch has a row of its own.
    fn desk_switch_extra(&self) -> f32 {
        if self.desk_switch_wraps() { (DESK_WRAP_GAP_DP + glass_parts::SEG_H_DP) * self.density } else { 0.0 }
    }

    /// Modern on a phone: the Manga | Anime switch is a full-width segmented control on a row
    /// of its own under the title row (the boards' tab header). On a computer, and in
    /// Classic, it stays in the title row.
    pub fn media_switch_below(&self) -> bool {
        self.modern() && self.phone_layout() && (!self.use_nav_rail() || self.rail_glass()) && self.shows_media_switch()
    }

    pub fn tab_bar_height(&self) -> f32 {
        56.0 * self.density
    }

    pub fn is_unfolded_wide(&self) -> bool {
        (self.width / self.density.max(1.0)) >= 580.0
    }

    /// The wide touch layout: Modern on a phone or tablet, the glass rail beside the page, and
    /// at least 560 dp of room beside it (the opened Fold and anything wider). Cover grids,
    /// the title page, Settings and the lists arrange themselves for the room when this holds.
    pub fn wide_touch(&self) -> bool {
        self.modern() && !self.desktop && self.rail_on() && self.content_width() / self.density.max(1.0) >= 560.0
    }

    /// Mihon-style adaptive navigation rail on unfolded Fold / tablet top-level screens.
    pub fn use_nav_rail(&self) -> bool {
        // Big-screen mode has no side panel or tab rail on its kept pages.
        if self.big_on() {
            return false;
        }
        if !self.desktop && self.modern() {
            // Modern on a phone or tablet: the rail is the computer's frame (`side_frame`), on
            // every page that shows the tab bar on a folded phone.
            return self.rail_on();
        }
        matches!(self.screen, Screen::Main(_)) && self.is_unfolded_wide() && !self.narrow_desk() && !self.unfolded_glass()
    }

    /// Modern on a phone or tablet whose screen is wide enough (580 dp and over) for the side
    /// rail instead of the floating bar: 900 dp and over, a screen too low for the bar, the tall
    /// Fold with `unfolded_rail` on, or an iPhone Duo cover screen exposing a vertical bar edge.
    /// Measured on the whole screen, not the page beside the rail.
    pub fn phone_rail_layout(&self) -> bool {
        if !self.modern() || self.desktop {
            return false;
        }
        if self.vertical_bar_edge != VERTICAL_BAR_NONE {
            return true;
        }
        let w = self.window_w() / self.density.max(1.0);
        w >= 580.0 && (w >= 900.0 || self.too_low_for_bar() || self.unfolded_rail)
    }

    /// True when the upright glass rail sits inside iPhone Duo's system vertical bar strip.
    pub fn rail_on_vertical_bar(&self) -> bool {
        self.rail_on() && self.vertical_bar_edge != VERTICAL_BAR_NONE
    }

    /// True when the upright glass rail sits on the trailing (right) edge (iPhone Duo Cover LTR).
    pub fn rail_on_right(&self) -> bool {
        self.rail_on() && self.vertical_bar_edge == VERTICAL_BAR_TRAILING
    }

    /// The full-height strip occupied by the touch glass rail in window coordinates.
    pub fn rail_strip_rect(&self) -> Rect {
        let side = self.side_frame();
        if self.rail_on_right() {
            Rect::new((self.window_w() - side).max(0.0), 0.0, side, self.height)
        } else if self.vertical_bar_edge == VERTICAL_BAR_LEADING && self.rail_on() {
            Rect::new(0.0, 0.0, side, self.height)
        } else {
            Rect::new(self.left_ins, 0.0, side, self.height)
        }
    }

    /// True when window coordinate `(x, y)` lies inside the sidebar / rail strip.
    pub fn point_in_side_strip(&self, x: f32, y: f32) -> bool {
        let side = self.side_frame();
        if side <= 0.0 {
            return false;
        }
        if self.desktop {
            x < side
        } else if self.rail_on() {
            self.rail_strip_rect().contains(x, y)
        } else {
            false
        }
    }

    /// The rail is beside this page: the layout has it (`phone_rail_layout`), the host has told
    /// the window's width, and the page is not one that takes the whole screen.
    pub fn rail_on(&self) -> bool {
        !self.desktop && self.window_width > 0.0 && self.phone_rail_layout() && self.rail_screen()
    }

    /// Every page keeps the rail beside it, as a computer keeps its side panel, so the pages
    /// look alike (Categories and Translations beside the rail like Downloads). Only the
    /// reader, the player and the first-start pages take the whole screen.
    pub fn rail_screen(&self) -> bool {
        !matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player | Screen::Setup(_))
    }

    /// An unfolded phone (not a computer) in Modern, 580 to 900 dp wide, on a screen tall enough
    /// for the bar, and with `unfolded_rail` off: the phone's glass pages and floating tab bar,
    /// as a computer's window of that width has, instead of the side rail. Classic, tablets of
    /// 900 dp and over and short screens always keep the rail.
    pub fn unfolded_glass(&self) -> bool {
        self.modern() && !self.desktop && self.window_w() / self.density.max(1.0) < 900.0 && !self.too_low_for_bar() && !self.unfolded_rail
    }

    /// Lower than `RAIL_ALWAYS_BELOW_DP` a screen is too low for the floating bar.
    pub fn too_low_for_bar(&self) -> bool {
        self.height / self.density.max(1.0) < RAIL_ALWAYS_BELOW_DP
    }

    /// Modern on an unfolded phone or tablet with the side rail: the rail is an inset glass
    /// panel, and the tab pages are the phone's glass pages in the room beside it.
    pub fn rail_glass(&self) -> bool {
        self.modern() && !self.desktop && self.use_nav_rail()
    }

    pub fn nav_rail_width(&self) -> f32 {
        if !self.use_nav_rail() || self.framed_main() || self.rail_on() {
            0.0
        } else if self.wide_sidebar() {
            232.0 * self.density
        } else if self.rail_glass() {
            RAIL_GLASS_W_DP * self.density
        } else {
            80.0 * self.density
        }
    }

    /// Modern's rail on an unfolded phone or iPhone Duo cover screen: Apple's upright tab bar,
    /// one capsule 48 dp wide, centred inside its strip (left edge when unfolded/tablet or
    /// `Leading`, trailing right edge under the vertical status bar on iPhone Duo cover screen),
    /// only as tall as its five tabs (50 dp each, 5 dp of padding at both ends). When the five
    /// do not fit, it takes the height there is, 8 dp from the safe edges, and the tabs shrink.
    pub fn rail_panel_rect(&self) -> Rect {
        let d = self.density;
        let top_clear = if self.rail_on_vertical_bar() { DUO_STATUS_CLEAR_DP * d } else { 0.0 };
        let top = (self.top_ins + 8.0 * d).max(top_clear);
        let avail = (self.height - self.bot_ins - 8.0 * d - top).max(1.0);
        let h = (self.rail_item_h() * MainTab::ALL.len() as f32 + 2.0 * RAIL_BAR_PAD_DP * d).min(avail);
        let strip = self.rail_strip_rect();
        let bar_w = RAIL_BAR_W_DP * d;
        Rect::new(strip.x + (strip.w - bar_w) * 0.5, top + (avail - h) * 0.5, bar_w, h.max(1.0))
    }

    /// Tab `i`'s slot in the rail: as wide as the bar, 50 dp tall.
    pub fn rail_tab_rect(&self, i: usize) -> Rect {
        let p = self.rail_panel_rect();
        let h = self.rail_item_h();
        Rect::new(p.x, p.y + RAIL_BAR_PAD_DP * self.density + i as f32 * h, p.w, h)
    }

    /// The chosen tab's own capsule when the mark is at `place` (a tab number, between tabs
    /// while it travels): 45 dp wide, 8 dp taller than its tab, centred on it.
    pub fn rail_mark_rect(&self, place: f32) -> Rect {
        let d = self.density;
        let p = self.rail_panel_rect();
        let h = self.rail_item_h();
        let (w, mh) = (RAIL_MARK_W_DP * d, h + RAIL_MARK_EXTRA_H_DP * d);
        let cy = p.y + RAIL_BAR_PAD_DP * d + (place + 0.5) * h;
        Rect::new(p.x + (p.w - w) * 0.5, cy - mh * 0.5, w, mh)
    }

    /// The tab under a point of the rail's bar: the padding above the first and below the last
    /// belongs to them. Nothing outside the bar.
    pub fn rail_tab_at(&self, x: f32, y: f32) -> Option<MainTab> {
        let p = self.rail_panel_rect();
        if !p.contains(x, y) {
            return None;
        }
        let first = self.rail_tab_rect(0).y;
        let i = (((y - first) / self.rail_item_h()).floor().max(0.0) as usize).min(MainTab::ALL.len() - 1);
        MainTab::ALL.get(i).copied()
    }

    /// One tab of the rail: 50 dp, less when the screen is short.
    fn rail_item_h(&self) -> f32 {
        let d = self.density;
        let top_clear = if self.rail_on_vertical_bar() { DUO_STATUS_CLEAR_DP * d } else { 0.0 };
        let top = (self.top_ins + 8.0 * d).max(top_clear);
        let avail = (self.height - self.bot_ins - 8.0 * d - top).max(1.0);
        (RAIL_TAB_H_DP * d).min((avail - 2.0 * RAIL_BAR_PAD_DP * d) / MainTab::ALL.len() as f32)
    }

    /// The desktop window was resized to `w` pixels across.
    pub fn set_window_width(&mut self, w: f32) {
        self.cover_room_changed();
        let was_narrow = self.narrow_desk();
        let was_two_pane = self.title_two_pane();
        self.window_width = w;
        self.fit_frame();
        if self.title_two_pane() != was_two_pane {
            // Folded or unfolded on a title page: the chapter list's end moved (the cover and
            // buttons are above it folded, beside it unfolded), so it is held inside its range.
            self.scroll_y = self.scroll_y.min(self.title_max_scroll());
            self.fling_vel = 0.0;
        }
        if self.narrow_desk() != was_narrow {
            // The page changed layout under the reader: it keeps its place, held inside the
            // old range until the next frame measures the new one and clamps it exactly.
            self.scroll_y = self.scroll_y.min(self.max_scroll.max(0.0));
            self.fling_vel = 0.0;
        }
    }

    /// The window's whole width, sidebar included.
    pub fn window_w(&self) -> f32 {
        if self.window_width > 0.0 { self.window_width } else { self.width }
    }

    /// On the desktop, pages opened from a tab (a title's page, settings, search...) keep
    /// the sidebar beside them; this is its width, 0 when it isn't there. The reader and the
    /// video player keep the whole window, and so does a window too narrow for labels. The
    /// Updates, History, Browse and More tabs are laid out the same way (the sidebar beside
    /// a page of their own); the Library keeps the sidebar inside its own layout.
    pub fn side_frame(&self) -> f32 {
        // Big-screen mode: pages kept from the normal interface have no side panel.
        if self.big_on() {
            return 0.0;
        }
        if !self.desktop {
            // A phone or tablet with the glass rail: the rail's strip width.
            // On iPhone Duo's vertical-bar edge, match the system's vertical bar inset when wider.
            if !self.rail_on() {
                return 0.0;
            }
            let min_w = RAIL_GLASS_W_DP * self.density;
            return match self.vertical_bar_edge {
                VERTICAL_BAR_TRAILING => self.right_ins.max(min_w),
                VERTICAL_BAR_LEADING => self.left_ins.max(min_w),
                _ => min_w,
            };
        }
        if self.window_width <= 0.0 || matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player | Screen::Setup(_)) {
            return 0.0;
        }
        // Classic's Library keeps the sidebar inside its own layout; Modern's is framed like
        // every other page, beside the panel.
        if matches!(self.screen, Screen::Main(t) if t == MainTab::Library) && !self.modern() {
            return 0.0;
        }
        if self.window_width / self.density.max(0.01) < 900.0 {
            return 0.0;
        }
        // Modern: the panel (232 wide) sits 16 in from the window's edges, and the page starts
        // 16 past it, so the page's own 16 margin makes the board's 32.
        if self.modern() { ui_parts::DESK_SIDE_DP * self.density } else { 232.0 * self.density }
    }

    /// Modern's computer pages leave the same 16 dp at the right of the window as they do at
    /// the left of the page, so with the page's own margin the window edge is 32 away.
    pub fn desk_right_gap(&self) -> f32 {
        if self.desktop && self.modern() && self.side_frame() > 0.0 { ui_parts::MARGIN_DP * self.density } else { 0.0 }
    }

    /// Modern in a computer's window, on a page that keeps the window's chrome (not the reader,
    /// the player or setup).
    /// Modern in a computer's window narrower than 900 dp, where the side panel has gone: the
    /// pages are the phone's, with its header and floating tab bar, as in a phone-sized
    /// window. The reader, the player and setup keep their own layouts.
    pub fn narrow_desk(&self) -> bool {
        self.desk_modern_page() && self.window_width / self.density.max(0.01) < 900.0
    }

    /// The phone's layouts: on a phone, and in a narrow Modern window on a computer.
    pub fn phone_layout(&self) -> bool {
        !self.desktop || self.narrow_desk()
    }

    pub fn desk_modern_page(&self) -> bool {
        self.desktop && self.modern() && self.window_width > 0.0 && !matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player | Screen::Setup(_))
    }

    /// How much horizontal space is reserved on the left edge of the window before page content.
    pub fn page_left_edge(&self) -> f32 {
        if self.desktop {
            return self.side_frame();
        }
        if !self.rail_screen() {
            return 0.0;
        }
        if self.rail_on_right() {
            self.left_ins
        } else if self.vertical_bar_edge == VERTICAL_BAR_LEADING && self.rail_on() {
            self.side_frame()
        } else if self.rail_on() {
            self.left_ins + self.side_frame()
        } else {
            self.left_ins
        }
    }

    /// How much horizontal space is reserved on the right edge of the window after page content.
    pub fn page_right_edge(&self) -> f32 {
        if self.desktop {
            return self.desk_right_gap();
        }
        if !self.rail_screen() {
            return 0.0;
        }
        if self.rail_on_right() {
            self.side_frame()
        } else {
            self.right_ins
        }
    }

    /// The room a page and its column share: the window less left/right strips & safe areas.
    fn frame_room(&self) -> f32 {
        (self.window_width - self.page_left_edge() - self.page_right_edge()).max(1.0)
    }

    /// Modern on a computer's window gives the top of every page 23 dp above its 54 dp header
    /// row, so the controls sit where the boards have them (28 down, 44 high). Elsewhere 0.
    pub fn desk_top_pad(&self) -> f32 {
        if self.desk_modern_page() { ui_parts::DESK_TOP_DP * self.density } else { 0.0 }
    }

    /// A tab page beside the desktop's sidebar, drawn in the frame like a sub-page.
    pub fn framed_main(&self) -> bool {
        matches!(self.screen, Screen::Main(_)) && self.side_frame() > 0.0
    }

    /// The pages that are lists or settings: on a computer they share one centred column.
    pub(super) fn column_screen(&self) -> bool {
        matches!(
            self.screen,
            Screen::Main(MainTab::Updates | MainTab::History | MainTab::Browse | MainTab::More)
                | Screen::Settings
                | Screen::SettingsSub(_)
                | Screen::Downloads
                | Screen::Addons
                | Screen::Translations
                | Screen::Statistics
                | Screen::StatisticsList(_)
                | Screen::TranslationLog
                | Screen::TrackingLog
                | Screen::TrackingLinkLibrary
                | Screen::TrackingImport
                | Screen::AiringSchedule
                | Screen::TranslateModels
                | Screen::TranslateLanguages
                | Screen::Languages
                | Screen::SourceFilters
                | Screen::UpdateErrors
                | Screen::Extensions
                | Screen::Categories
                | Screen::MigrateList
                | Screen::MigrateSource
                | Screen::MigrateTargets
        )
    }

    /// How far the page's column starts in from the sidebar's edge: 0 in Modern (a page starts
    /// right beside the panel); Classic centres its column; `frame_shift` adds it.
    pub fn col_inset(&self) -> f32 {
        // Modern's pages start beside the panel and use the room. Classic keeps its one
        // centred column of cards at most 720 dp wide.
        let side = self.side_frame();
        if self.modern() || side <= 0.0 || !self.column_screen() {
            return 0.0;
        }
        ui_parts::list_column(self.frame_room(), self.density, false).0
    }

    /// The most the page is wide on a computer (dp of cards): the pages that lay their items
    /// out in columns use the room up to 1560; every other list page keeps its rows to 760.
    pub fn desk_page_cap_dp(&self) -> f32 {
        // Modern: a page of separate things uses the whole room (its columns are kept to a
        // comfortable width instead); Classic keeps its caps.
        if self.modern() && self.desk_columns_page() {
            return f32::MAX / 4.0;
        }
        if self.desk_columns_page() { ui_flow::PAGE_MAX_DP } else { ui_flow::LIST_MAX_DP }
    }

    /// Modern on a computer, on a page beside the side panel: its top row spans the whole room
    /// even where its rows are kept to a list at the left, so the buttons are always in the same
    /// place.
    pub fn desk_wide_top(&self) -> bool {
        // Off: a page's header, banners and rows share the page's one width (a list page's column is capped, and
        // its header ends where the column ends, not at the window's far edge).
        false
    }

    /// How wide the header's row is: the page, or the whole room when the page's rows are kept
    /// narrower (`desk_wide_top`).
    pub fn header_span(&self) -> f32 {
        if self.desk_wide_top() { self.width.max(self.frame_room()) } else { self.content_width() }
    }

    /// The pages whose items flow into columns on a wide window.
    pub fn desk_columns_page(&self) -> bool {
        matches!(
            self.screen,
            Screen::Main(MainTab::Updates | MainTab::History | MainTab::Browse | MainTab::More) | Screen::Settings | Screen::Categories | Screen::Languages | Screen::Downloads
        )
    }

    /// The page's width beside the sidebar: the room, up to `desk_page_cap_dp`.
    fn desk_page_width(&self) -> f32 {
        // The two-column More page: the section's column is what the list leaves, capped.
        if self.more_two_col() {
            return self.more_column_width(self.frame_room());
        }
        ui_flow::page_width(self.frame_room(), self.density, self.modern(), self.desk_page_cap_dp())
    }

    /// Where a page's own left edge is in the window: past the left strip and the column's gutter.
    /// Drawing shifts by it, and every position coming in is moved back by it.
    pub fn frame_shift(&self) -> f32 {
        self.page_left_edge() + self.col_inset() + self.pane_left()
    }

    /// Gives the page its width: the window less the sidebar and the column's gutters.
    pub fn fit_frame(&mut self) {
        // The wide touch layout's Settings: the open section beside the list of sections.
        self.settings_pane_sync();
        // A section's page in a window that became wide is the one Settings page, scrolled there.
        if let Screen::SettingsSub(sec) = self.screen {
            if !sec.own_page() && self.settings_one_page() && !self.more_two_layout() {
                self.screen = Screen::Settings;
                self.settings_focus = Some(sec);
            }
        }
        if self.window_width > 0.0 {
            self.width = if self.desktop && self.modern() && self.side_frame() > 0.0 && self.column_screen() { self.desk_page_width() } else { (self.frame_room() - 2.0 * self.col_inset() - self.pane_left()).max(1.0) };
            if self.desktop {
                // A value the host set is never lost: the page uses the larger of it and the
                // Modern desktop's own top pad.
                if self.top_ins != self.fit_top_ins {
                    self.host_top_ins = self.top_ins;
                }
                self.top_ins = self.host_top_ins.max(self.desk_top_pad());
                self.fit_top_ins = self.top_ins;
            }
        }
        self.fit_big_screen();
    }

    /// Big-screen mode: the size follows the window's height, and the pages kept from the
    /// normal interface leave room at the bottom for the hints strip. The host's own bottom
    /// value is remembered the way its top one is and comes back when the mode is off.
    fn fit_big_screen(&mut self) {
        if !self.big_on() && !self.fit_big_active {
            return;
        }
        if self.bot_ins != self.fit_bot_ins {
            self.host_bot_ins = self.bot_ins;
        }
        if self.big_on() {
            if self.height != self.fit_big_height {
                self.fit_big_height = self.height;
                self.apply_ui_scale();
            }
            self.bot_ins = if self.big_page() == Some(BigPage::Kept) || self.big_kept_panel_over_page() { self.host_bot_ins.max(64.0 * self.bs_scale()) } else { self.host_bot_ins };
        } else {
            self.bot_ins = self.host_bot_ins;
            self.fit_big_height = 0.0;
        }
        self.fit_bot_ins = self.bot_ins;
        self.fit_big_active = self.big_on();
    }

    /// The tab a page was opened from, which the sidebar beside it shows as current.
    pub fn home_tab(&self) -> MainTab {
        // The two-column page is the More tab, whichever way it was opened.
        if self.more_two_col() {
            return MainTab::More;
        }
        if let Screen::Main(t) = self.screen {
            return t;
        }
        self.back_stack.iter().rev().find_map(|(s, _)| if let Screen::Main(t) = s { Some(*t) } else { None }).unwrap_or(MainTab::Library)
    }

    /// Where the labelled sidebar's tabs start and how tall each is.
    pub fn sidebar_layout(&self) -> (f32, f32) {
        if self.rail_on() {
            // The upright bar: the five tabs from the bar's top padding down, 50 dp each (fewer
            // when the screen is short).
            return (self.rail_tab_rect(0).y, self.rail_item_h());
        }
        if self.modern() {
            // Inside the inset glass panel (top at 10 dp): rows 44 high with 4 between.
            return (20.0 * self.density, 48.0 * self.density);
        }
        (16.0 * self.density, 48.0 * self.density)
    }

    /// The Modern layout is in use: always. The Modern look has it, and the Classic look takes the
    /// very same places, sizes and arrangement at every size and only draws them in its own
    /// square, flat style. Every place that asks where
    /// something goes asks this; the look itself (round or square, glass or flat) is `modern_look`.
    pub fn modern(&self) -> bool {
        true
    }

    /// The Modern look is chosen (round shapes, glass), whatever the window.
    pub fn modern_look(&self) -> bool {
        self.shown_look() == Look::Modern
    }

    /// The Classic look. It takes Modern's layout at every size and on every page (phone, folded
    /// phone, narrow or wide computer window, reader, player, setup) and draws it in its own
    /// square, flat style: no rounding, no glass, no shadows. All layout questions are answered
    /// by `modern()`; material (round or square, glass or flat) by `modern_look()`.
    pub fn classic_flat(&self) -> bool {
        self.shown_look() == Look::Classic
    }

    /// The glass pages: Modern on a phone, where Updates, History, Browse, Extensions and the
    /// rest of this group are laid out as the boards' rows and cards; on a computer, beside the
    /// side panel for the pages in `desk_glass_screen`, and in every page of a window too narrow
    /// for the panel. A wide tablet keeps the older layout of these pages, and so does Classic.
    pub fn glass_page(&self) -> bool {
        if !self.modern() {
            return false;
        }
        if self.desktop {
            return self.narrow_desk() || self.desk_glass_screen();
        }
        !self.use_nav_rail() || self.rail_glass()
    }

    /// The pages that, on a Modern computer beside the side panel, use the glass page layouts
    /// of the phone, in the 720 dp column. The one layout per page is the phone's: the column's
    /// rectangle (`content_left`, `content_width`, `top_ins`) is what differs.
    pub fn desk_glass_screen(&self) -> bool {
        self.side_frame() > 0.0 && matches!(self.screen, Screen::Main(MainTab::Updates | MainTab::History | MainTab::Browse) | Screen::SourceBrowse | Screen::GlobalSearch)
    }

    /// The desktop sidebar's panel: Modern sets it 12 dp in from the window's edges with
    /// rounded corners; Classic fills the strip at the left.
    pub fn sidebar_rect(&self) -> Rect {
        if self.rail_on() {
            return self.rail_panel_rect();
        }
        let w = self.nav_rail_width().max(self.side_frame());
        if self.modern() {
            // Apple's sidebar: a flat column from the top of the window to the bottom, as wide
            // as the strip the page is moved past (no card, no inset).
            Rect::new(0.0, 0.0, ui_parts::DESK_SIDE_DP * self.density, self.height)
        } else {
            Rect::new(0.0, 0.0, w, self.height)
        }
    }

    /// Row `i` of the computer's side panel in the Modern look: a capsule 44 high with round ends,
    /// inset from the column's edges. The one rectangle the drawing, the pointer's light and a
    /// click all read.
    pub fn side_row(&self, i: usize) -> Rect {
        let d = self.density;
        let p = self.sidebar_rect();
        let (start, item) = self.sidebar_layout();
        Rect::new(p.x + ui_parts::SIDE_ROW_INSET_DP * d, start + i as f32 * item, p.w - 2.0 * ui_parts::SIDE_ROW_INSET_DP * d, 44.0 * d)
    }

    pub fn wide_sidebar(&self) -> bool {
        self.desktop && self.use_nav_rail() && self.window_w() / self.density.max(0.01) >= 900.0
    }

    /// True whenever the desktop sidebar is visible alongside the current page (both main tabs
    /// and subpages like More/Settings or Title detail).
    pub fn desktop_sidebar_shown(&self) -> bool {
        self.desktop && (self.wide_sidebar() || self.side_frame() > 0.0)
    }

    /// Returns `(start_y, item_h)` for the 5 vertically centered navigation rail tabs.
    pub fn nav_rail_layout(&self) -> (f32, f32) {
        let d = self.density;
        if self.wide_sidebar() {
            return self.sidebar_layout();
        }
        if self.rail_on() {
            return self.sidebar_layout();
        }
        let item_h = 72.0 * d;
        let total_h = item_h * MainTab::ALL.len() as f32;
        let avail_h = (self.height - self.top_ins - self.bot_ins).max(total_h);
        let start_y = self.top_ins + ((avail_h - total_h) * 0.5).max(12.0 * d);
        (start_y, item_h)
    }

    pub fn content_left(&self) -> f32 {
        self.nav_rail_width()
    }

    pub fn content_width(&self) -> f32 {
        (self.width - self.nav_rail_width()).max(1.0)
    }

    /// The bottom tab bar (and the wash behind it) is not drawn while the keyboard is up, on a
    /// platform whose keyboard lets the page show through (iPhone's: it must not show the bar
    /// through it). Everywhere else the bar is drawn as always.
    pub fn bottom_bar_hidden_by_keyboard(&self) -> bool {
        self.keyboard_shows_page && self.keyboard_h > 0.0 && self.phone_layout() && !self.use_nav_rail() && !self.wide_sidebar()
    }

    /// Modern on the phone: the tab bar floats as a rounded pill over the page.
    pub fn floating_bar(&self) -> bool {
        self.modern() && self.bar_tab().is_some() && !self.use_nav_rail()
    }

    /// The tab the bar lights on this page: a main tab's own, Browse on a source's page and the
    /// search page, More on the private library (the glass phone shows the bar there too).
    pub fn bar_tab(&self) -> Option<MainTab> {
        if self.big_on() {
            return None;
        }
        match &self.screen {
            Screen::Main(t) => Some(*t),
            Screen::SourceBrowse | Screen::GlobalSearch | Screen::Discover if self.glass_page() && self.phone_layout() => Some(MainTab::Browse),
            Screen::AiringSchedule if self.glass_page() && self.phone_layout() => Some(MainTab::Updates),
            Screen::PrivateLibrary if self.glass_page() && self.phone_layout() => Some(MainTab::More),
            // Every page the More list opens (and every page in Settings): More stays lit.
            Screen::Settings | Screen::SettingsSub(_) | Screen::Downloads | Screen::Addons | Screen::Categories | Screen::Translations | Screen::Statistics | Screen::StatisticsList(_) | Screen::TrackingLog | Screen::TrackingLinkLibrary | Screen::TrackingImport if self.glass_page() && self.phone_layout() => Some(MainTab::More),
            // The pages a main tab opens (its lists, its languages, what went wrong): the tab they came from stays lit.
            Screen::Extensions | Screen::Languages | Screen::UpdateErrors if self.glass_page() && self.phone_layout() => Some(self.home_tab()),
            // The tab the title was opened from stays lit.
            Screen::MangaDetail if self.glass_page() && self.phone_layout() => Some(self.home_tab()),
            _ => None,
        }
    }

    /// True on the pages that borrow the bar (not a main tab).
    pub fn subpage_bar(&self) -> bool {
        !matches!(self.screen, Screen::Main(_)) && self.bar_tab().is_some() && !self.use_nav_rail()
    }

    /// Where a page's rows must end: above the bar on the pages that show one.
    pub fn page_bottom(&self) -> f32 {
        if self.subpage_bar() { self.bottom_bar_top() } else { self.height - self.bot_ins }
    }

    /// Bottom gap kept between the last row/card of a scrolling page and the bottom bar.
    pub fn scroll_bottom_gap(&self) -> f32 {
        SCROLL_BOTTOM_GAP_DP * self.density
    }

    /// Bottom edge of the scrollable viewport: the bar's top when a bar is shown, else the safe-area foot.
    pub fn scroll_view_bottom(&self) -> f32 {
        if self.bar_tab().is_some() { self.bottom_bar_top() } else { self.height - self.bot_ins }
    }

    /// Maximum vertical scroll so `content_end` (measured from `top`) stops `scroll_bottom_gap()` above `scroll_view_bottom()`.
    pub fn scroll_max_from(&self, content_end: f32, top: f32) -> f32 {
        (content_end + self.scroll_bottom_gap() - (self.scroll_view_bottom() - top)).max(0.0)
    }

    /// The bar with the main tabs: the floating pill (Modern, phone), else the full-width
    /// strip along the bottom (or, with a side rail, an empty strip).
    pub fn nav_bar_rect(&self) -> Rect {
        if self.floating_bar() {
            // Shrunk to the current tab while the Library scrolls down (see `bar_is_mini`).
            return if self.bar_is_mini() { self.mini_bar_rect() } else { self.full_bar_rect() };
        }
        let top = self.bottom_bar_top();
        Rect::new(0.0, top, self.width, (self.height - top).max(0.0))
    }

    /// Where the page's scroll range ends: the bar's top.
    pub fn bottom_bar_top(&self) -> f32 {
        if self.big_on() {
            // Big-screen mode has no tab bar: a page runs to the hints strip.
            self.height - self.bot_ins
        } else if self.floating_bar() {
            self.full_bar_rect().y
        } else if self.use_nav_rail() {
            // Picking covers beside the glass rail: the tray takes the bar's place at the foot of the page.
            if self.rail_glass() && (self.library_tray_drawn() || self.title_tray_on()) { self.full_bar_rect().y } else { self.height - self.bot_ins }
        } else {
            self.height - self.bot_ins - self.tab_bar_height()
        }
    }

    /// How far down the page's rows are drawn: under the floating pill, to the screen's
    /// bottom; otherwise the bar's top.
    pub fn content_bottom(&self) -> f32 {
        if self.floating_bar() { self.height } else { self.bottom_bar_top() }
    }

    /// Height of the category chips strip.
    /// The chip under (`x`, `y`), by the places the drawing left. Chips that have slid under the
    /// Continue card are hidden by the page colour, and take no taps.
    pub fn chip_at(&self, x: f32, y: f32) -> Option<usize> {
        let limit = match self.continue_card() {
            Some(c) if self.continue_on_strip() => c.x - ui_parts::MARGIN_DP * self.density,
            _ => f32::MAX,
        };
        if x >= limit {
            return None;
        }
        self.cat_tab_hits.iter().position(|r| r.contains(x, y))
    }

    /// Modern's chip row: how far under the header it starts, and how high it is (the Continue
    /// card's 82 when it is on the row, else a chip's 36).
    pub fn strip_top_pad(&self) -> f32 {
        glass_parts::PAGE_TOP_DP * self.density - self.gap_tight()
    }

    pub fn strip_row_h(&self) -> f32 {
        if self.continue_on_strip() { ui_library::CONTINUE_H_DP * self.density } else { glass_parts::SEG_H_DP * self.density }
    }

    pub fn cat_strip_h(&self) -> f32 {
        if self.library_flow() {
            48.0 * self.density
        } else if self.modern() {
            // 11 under the header row, the row (the Continue card, or the chips alone) and 4
            // more before the covers' own 16 margin. A short window gives up 4 dp above and
            // below the row.
            self.strip_top_pad() + self.strip_row_h() + 4.0 * self.density - self.gap_tight()
        } else {
            38.0 * self.density
        }
    }

    /// True when the reader should display a 2-page spread:
    /// - Explicitly in `ReaderMode::DualPage`, OR
    /// - Automatically when `settings.auto_dual_page` is enabled and unfolded (`>= 580 dp` wide) in Paged RTL/LTR mode!
    /// Returns `false` if the current page itself is already a wide double-page spread (`w > h * 1.15`).
    pub fn is_dual_page_active(&self) -> bool {
        let Some(r) = self.reader.as_ref() else { return false };
        if r.mode == ReaderMode::Webtoon {
            return false;
        }
        let wide_enough = r.mode == ReaderMode::DualPage
            || (self.settings.auto_dual_page && self.is_unfolded_wide());
        if !wide_enough {
            return false;
        }
        if let Some(&(pw, ph)) = r.page_sizes.get(&r.current_page) {
            if pw as f32 > ph.max(1) as f32 * 1.15 {
                return false;
            }
        }
        true
    }

    /// Which page (or pair of pages) is on screen, out of how many: "Pages 3-4 of 52" in the
    /// reader's bar, "3-4 / 52" in the small corner count.
    pub fn reader_page_label(&self, long: bool) -> String {
        let Some((a, partner, n)) = self.reader_page_numbers() else { return String::new() };
        match (partner, long) {
            (Some(b), true) => format!("Pages {a}-{b} of {n}"),
            (Some(b), false) => format!("{a}-{b} / {n}"),
            (None, true) => format!("Page {a} of {n}"),
            (None, false) => format!("{a} / {n}"),
        }
    }

    /// The page number shown (from 1), its partner's number in a two-page spread, and the
    /// chapter's page count. None when there is nothing to count.
    pub(crate) fn reader_page_numbers(&self) -> Option<(usize, Option<usize>, usize)> {
        let r = self.reader.as_ref().filter(|r| !r.pages.is_empty() && !r.end_card)?;
        let (n, a) = (r.pages.len(), r.current_page + 1);
        let partner_is_wide = r.page_sizes.get(&a).is_some_and(|&(w, h)| w as f32 > h.max(1) as f32 * 1.15);
        let pair = self.is_dual_page_active() && a < n && !partner_is_wide;
        Some((a, pair.then_some(a + 1), n))
    }

    /// The wide touch layout's cover rule: a cover is never narrower than a folded phone's
    /// (the Display setting's columns across 390 dp, 16 dp margins and 12 dp gaps), less a
    /// twelfth so the opened Fold fits five. Columns fill the row and the covers grow to fill it.
    /// `(columns, cover width)` for a row of `inner` pixels with `gap` between covers.
    pub fn wide_cover_row(&self, inner: f32, gap: f32) -> (usize, f32) {
        let d = self.density;
        let n = self.settings.library_columns.clamp(2, 5) as f32;
        let min_w = ((390.0 - 32.0 - 12.0 * (n - 1.0)) / n) * 0.93 * d;
        let cols = (((inner + gap) / (min_w + gap)).floor() as usize).max(1);
        (cols, ((inner - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0))
    }

    pub fn grid_cols(&self) -> usize {
        if self.wide_touch() {
            return self.wide_cover_row(self.content_width() - 2.0 * ui_parts::MARGIN_DP * self.density, 12.0 * self.density).0;
        }
        if self.desktop {
            let (pad, _, gap, _) = self.desktop_grid_spacing();
            return self.desk_grid(pad, gap).0;
        }
        let base = self.settings.library_columns.clamp(2, 5) as usize;
        let dp_w = self.content_width() / self.density;
        if dp_w >= 600.0 {
            (base + 2).min(6)
        } else {
            base
        }
    }

    /// A computer's cover grid: Modern's covers grow with the room, Classic's keep today's rule.
    pub(crate) fn desk_grid(&self, pad: f32, gap: f32) -> (usize, f32, f32) {
        if self.modern() {
            ui_parts::desktop_grid_modern(self.content_width(), self.density, pad, gap)
        } else {
            ui_parts::desktop_grid_classic(self.content_width(), self.density, pad, gap)
        }
    }

    /// A computer's grid margin, least gap across, top margin and gap down, in pixels: the
    /// Modern board's 16 across and 20 down, Classic's 8 all round.
    fn desktop_grid_spacing(&self) -> (f32, f32, f32, f32) {
        let d = self.density;
        if self.modern() {
            (ui_parts::MARGIN_DP * d, ui_parts::MARGIN_DP * d, 16.0 * d, 20.0 * d)
        } else {
            (8.0 * d, 8.0 * d, 8.0 * d, 8.0 * d)
        }
    }

    /// The library's category tabs (All, Default, then each category): their width, which
    /// are shown, and whether arrows at the ends scroll them.
    pub fn category_strip(&self) -> CategoryStrip {
        let d = self.density;
        let (cx, cw) = (self.content_left(), self.content_width() - self.continue_reserve());
        let n = self.chip_count();
        let tab_w = (cw / n.min(5) as f32).max(64.0 * d);
        if n as f32 * tab_w <= cw + 0.5 {
            return CategoryStrip { left: cx, tab_w, first: 0, shown: n, arrows: false, arrow_w: 0.0, right: cx + cw };
        }
        let arrow_w = 36.0 * d;
        let shown = (((cw - 2.0 * arrow_w) / tab_w).floor() as usize).max(1).min(n);
        let first = self.cat_first.min(n - shown);
        CategoryStrip { left: cx + arrow_w, tab_w, first, shown, arrows: true, arrow_w, right: cx + cw }
    }

    /// The Library's row of chips: the categories when they are on and there are some, and the
    /// Private chip as soon as a private password or synced private titles exist.
    pub fn has_category_tabs(&self) -> bool {
        (self.settings.show_category_tabs && !self.categories.is_empty()) || self.show_private_chip()
    }

    pub fn has_library_banner(&self) -> bool {
        self.settings.downloaded_only || self.library_filter.any_active()
    }

    pub fn clear_library_filters(&mut self, db: &MangaDb) {
        self.settings.downloaded_only = false;
        self.library_filter = LibraryFilter::default();
        self.scroll_y = 0.0;
        let _ = db.save_settings(&self.settings);
    }

    /// The cover grid's measurements, the same in both looks: Comfort puts the title in a box
    /// under the cover; Compact draws it on the cover's foot, leaves no box and closes the rows.
    pub fn grid_metrics(&self, comfortable: bool) -> GridMetrics {
        let d = self.density;
        let cols = self.grid_cols() as f32;
        if self.desktop {
            // Covers 140 to 160 dp wide; Modern's titles sit under them (two lines, no site
            // name), Classic's on a band over the bottom unless the setting asks for room below.
            let (pad, pad_top, gap, gap_y) = self.desktop_grid_spacing();
            let (_, card_w, gap_x) = self.desk_grid(pad, gap);
            // Modern's covers are the boards' 2:3 with the name 6 under in a box 34 high.
            let below = if comfortable { (NAME_GAP_DP + NAME_BOX_DP) * d } else { 0.0 };
            // Compact has no name box to leave room for: the rows sit as close as the columns.
            let gap_y = if comfortable || !self.modern() { gap_y } else { gap_x };
            let ratio = if self.modern() { 1.5 } else { 1.48 };
            return GridMetrics { pad, pad_top, gap_x, gap_y, card_w, cover_h: card_w * ratio, below };
        }
        let (pad, pad_top, gap_x, gap_y, below) = if self.modern() {
            // The board: a 16 dp margin on every side, 12 across and 16 down, the name 6 under
            // the cover in a box 34 high.
            // Compact (the name on the cover) leaves no box under it and closes the rows to 12.
            let (below, gap_y) = if comfortable { ((NAME_GAP_DP + NAME_BOX_DP) * d, 16.0 * d) } else { (0.0, 12.0 * d) };
            (ui_parts::MARGIN_DP * d, ui_parts::MARGIN_DP * d, 12.0 * d, gap_y, below)
        } else {
            // Classic's board: 6 dp margin and gaps.
            (6.0 * d, 6.0 * d, 6.0 * d, 6.0 * d, if comfortable { 36.0 * d } else { 0.0 })
        };
        let card_w = ((self.content_width() - pad * 2.0 - gap_x * (cols - 1.0)) / cols).max(40.0);
        // Modern's covers are 2:3 (the board's); Classic keeps its 1.48.
        let ratio = if self.modern() { 1.5 } else { 1.48 };
        GridMetrics { pad, pad_top, gap_x, gap_y, card_w, cover_h: card_w * ratio, below }
    }

    pub fn grid_card_rect(&self, idx: usize, grid_top: f32, comfortable: bool) -> Rect {
        let g = self.grid_metrics(comfortable);
        let cols = self.grid_cols();
        let (col, row) = (idx % cols, idx / cols);
        let x = self.content_left() + g.pad + col as f32 * (g.card_w + g.gap_x);
        let y = grid_top + g.pad_top + row as f32 * (g.cover_h + g.below + g.gap_y) - self.scroll_y;
        Rect::new(x, y, g.card_w, g.cover_h)
    }

    pub(super) fn hit_manga_grid(&self, x: f32, y: f32, grid_top: f32, count: usize, comfortable: bool) -> Option<usize> {
        self.hit_manga_grid_from(x, y, grid_top, grid_top, count, comfortable)
    }

    /// The same, answering from `min_y` down (the covers that have come up under a bar that
    /// went up with the page are tappable from the header on).
    pub(super) fn hit_manga_grid_from(&self, x: f32, y: f32, grid_top: f32, min_y: f32, count: usize, comfortable: bool) -> Option<usize> {
        if y < min_y || count == 0 {
            return None;
        }
        let extra = self.grid_metrics(comfortable).below;
        for i in 0..count {
            let r = self.grid_card_rect(i, grid_top, comfortable);
            if x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h + extra {
                return Some(i);
            }
        }
        None
    }
}
