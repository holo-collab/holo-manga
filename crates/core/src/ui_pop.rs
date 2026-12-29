//! The glass menu that grows out of a control: the lists that open from a Settings row's value
//! and the menu of a held Library cover are the same piece as the title page's menu (the
//! shared glass table, the same growth, the same Reduce motion). Only Modern with Frosted glass
//! on has it; Classic, and Modern with Frosted glass off, keep their plain lists.

use super::*;
use super::glass_parts as gp;
use crate::motion::{self, menu_shape, MenuShape};

/// One line of the menu.
#[derive(Clone, Debug, PartialEq)]
pub struct PopLine {
    pub rect: Rect,
    pub label: String,
    /// The value that is set now (a tick at the end of the line).
    pub on: bool,
    /// A greyed line: what it needs, written under it.
    pub note: Option<String>,
    /// What the line does (picks its icon), for the held cover's menu.
    pub act: Option<CoverAct>,
    pub danger: bool,
    /// A rule sits above it, with a gap for it.
    pub rule_before: bool,
}

/// The cover a held-cover menu lifts: where it was, where it ends, its name.
#[derive(Clone, Debug)]
pub struct PopCover {
    pub item: MangaItem,
    pub from: Rect,
    pub to: Rect,
    pub name: Rect,
}

/// Which panel (not a list of lines) grows out of its button: the Library's filter sheet, the
/// Download list, the Migrate question, the reader's and the player's settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelKind {
    Library,
    Download,
    Migrate,
    ReaderSettings,
    PlayerSettings,
    /// The chapter (or episode) list of the reader (or player).
    Jump,
}

/// The Library sheet as a glass panel: where its parts are for the tab that is showing.
#[derive(Clone, Debug)]
pub struct LibPanel {
    pub panel: Rect,
    /// A phone's sheet: the grabber, the round X and the title's place. None on a computer,
    /// where the panel hangs under the filter button.
    pub bar: Option<gp::SheetBar>,
    /// Filter | Sort | Display.
    pub tabs: gp::Segmented,
    /// The lines of the tab that is showing (on Display: the three modes come first, as `modes`).
    pub rows: Vec<Rect>,
    /// Display's Compact | Comfort | List control (it sits where the first line would).
    pub modes: Option<gp::Segmented>,
}

/// The menu as drawn: what it grew from, its finished place, its lines.
#[derive(Clone, Debug)]
pub struct PopView {
    /// Which list this is (told apart so a reopened list is made again).
    pub key: u64,
    pub source: Rect,
    pub rect: Rect,
    pub lines: Vec<PopLine>,
    /// Set for a held cover's menu.
    pub cover: Option<PopCover>,
    /// A thin rule between every two lines (a Settings list); the cover menu has its own.
    pub tight_rules: bool,
    /// The page is dimmed behind it (the held cover's menu).
    pub dim: bool,
    /// Set for a panel: which one. Its content is drawn by the page that owns it.
    pub panel: Option<PanelKind>,
    /// Which list inside the panel shows (a tab, a player list): when it changes the old
    /// content fades out as the new fades in.
    pub sub: u64,
}

/// The words of the Library sheet that change with the half of the Library: an anime is
/// watched and has episodes, never read.
#[derive(Clone, Copy, Debug)]
pub struct LibWords {
    pub unread: &'static str,
    /// In the order of `LibrarySort::ALL`.
    pub sort: [&'static str; 6],
    pub badge: &'static str,
}

/// Room for the original, candidate, progress summary and transfer warning.
pub const MIGRATE_SUB_DP: f32 = 88.0;
pub const MIGRATE_ROW_DP: f32 = 52.0;

/// The words of the Migrate question.
#[derive(Clone, Copy, Debug)]
pub struct MigrateWords {
    pub title: &'static str,
    pub progress: &'static str,
    pub categories: &'static str,
    pub remove: &'static str,
}

impl AppState {
    /// The Migrate question's words: an anime is watched, never read; the glass look's lines
    /// are short enough for the room before the switch.
    pub fn migrate_words(&self) -> MigrateWords {
        let kind = self.migrate_confirm.as_ref().map_or(0, |m| m.old_manga.kind);
        let anime = kind == 1;
        let glass = self.pop_glass();
        MigrateWords {
            title: match kind {
                1 => self.tr("Migrate anime?"),
                2 => self.tr("Migrate novel?"),
                _ => self.tr("Migrate manga?"),
            },
            progress: match (anime, glass) {
                (true, true) => self.tr("Keep my watching progress"),
                (true, false) => self.tr("Transfer watched episode progress"),
                (false, true) => self.tr("Keep my reading progress"),
                (false, false) => self.tr("Transfer read chapter progress"),
            },
            categories: self.tr("Keep categories"),
            remove: if glass { self.tr("Remove the old entry") } else { self.tr("Remove old entry from Library") },
        }
    }

    /// The Library sheet's words for the half (manga or anime) that shows.
    pub fn lib_words(&self) -> LibWords {
        if self.settings.media_kind == MediaKind::Anime {
            LibWords {
                unread: "Unwatched",
                sort: ["Alphabetically", "Last watched", "Unwatched count", "Total episodes", "Latest episode", "Date added"],
                badge: "Show unwatched count badge",
            }
        } else {
            LibWords {
                unread: "Unread",
                sort: ["Alphabetically", "Last read", "Unread count", "Total chapters", "Latest chapter", "Date added"],
                badge: "Show unread count badge",
            }
        }
    }

    /// The panel that is open, when it is a glass one.
    pub(crate) fn panel_kind(&self) -> Option<PanelKind> {
        if !self.pop_glass() {
            return None;
        }
        if self.lib_sheet_open {
            return Some(PanelKind::Library);
        }
        if self.title_menu == Some(TitleMenu::Download) && self.dl_sheet().is_some() {
            return Some(PanelKind::Download);
        }
        if self.migrate_confirm.is_some() {
            return Some(PanelKind::Migrate);
        }
        if self.jump_open && (matches!(self.screen, Screen::Reader | Screen::Player) || self.over_page_pick()) {
            return Some(PanelKind::Jump);
        }
        if self.reader_sheet_open && self.screen == Screen::Reader {
            return Some(PanelKind::ReaderSettings);
        }
        if self.screen == Screen::Player && self.player.as_ref().is_some_and(|p| p.drawer_open) {
            return Some(PanelKind::PlayerSettings);
        }
        None
    }

    /// The filter button the Library's sheet grows out of.
    pub fn lib_anchor(&self) -> Rect {
        let h = self.header_rects();
        if h.n_boxes > 1 {
            h.boxes[1]
        } else {
            let d = self.density;
            Rect::new(self.width - 60.0 * d, self.top_ins + 5.0 * d, 44.0 * d, 44.0 * d)
        }
    }

    pub(super) fn migrate_row_dp(&self) -> f32 {
        let available = (self.sheet_bottom() - self.top_ins) / self.density;
        ((available - gp::SHEET_BAR_DP - MIGRATE_SUB_DP - 12.0) / 3.0).clamp(36.0, MIGRATE_ROW_DP)
    }

    pub fn migration_comparison(&self) -> [String; 4] {
        let Some(mc) = &self.migrate_confirm else { return Default::default() };
        let source = self.source_label(mc.old_manga.source_id);
        let from = format!("From {source} · {}", mc.old_manga.title);
        let to = format!("To {} · {}", mc.new_source_name, mc.new_manga.title);
        let Some(p) = &mc.preview else {
            return [from, to, self.tr("Checking saved progress…").into(), self.tr("Your library is unchanged.").into()];
        };
        let items = if mc.old_manga.kind == 1 { "episodes" } else { "chapters" };
        let summary = format!("{} matched · {} uncertain · {} missing", p.matched, p.uncertain, p.missing);
        let note = if !mc.migrate_chapters {
            self.tr("Progress transfer is off.").into()
        } else if p.uncertain + p.missing > 0 {
            self.tr("Only matched progress will transfer.").into()
        } else {
            format!("{} {items} on the new source", p.chapters.len())
        };
        [from, to, summary, note]
    }

    /// Where the Migrate question is: along the bottom, full width, in the plain looks; an inset
    /// glass panel in the middle of the page in the glass look.
    pub fn migrate_panel(&self) -> Rect {
        let d = self.density;
        let drag = self.sheet_drag_offset(ModalKind::Migrate);
        if !self.pop_glass() {
            let h = 310.0 * d + self.bot_ins;
            return Rect::new(0.0, self.height - h + drag, self.width, h);
        }
        // The kit's sheet along the bottom: its header (X, title, Migrate), the line saying where
        // to, then the three options.
        let mut r = gp::bottom_sheet(self.width, self.sheet_bottom(), (MIGRATE_SUB_DP + 3.0 * self.migrate_row_dp() + 12.0) * d, 520.0, d);
        r.y += drag;
        r
    }

    /// The Library sheet's places in Modern, with Frosted glass on or off (only what it is made
    /// of differs). On a phone: the kit's sheet along the bottom (8 dp in from the sides, a
    /// grabber, a round X with the title beside it, then its tabs and lines). On a computer: a
    /// panel hung under the filter button, as the Download list hangs from its button. None
    /// unless it is open; Classic keeps its own sheet.
    pub fn lib_panel(&self) -> Option<LibPanel> {
        if !self.lib_sheet_open || !self.modern() {
            return None;
        }
        let d = self.density;
        let row_h = gp::MENU_ITEM_H_DP * d;
        // The sheet is as high as the tab it shows: its lines and no empty room under them. On Display the
        // first slot holds the three modes: a little taller.
        let n = match self.lib_sheet_tab {
            LibSheetTab::Filter => 4,
            LibSheetTab::Sort => LibrarySort::ALL.len(),
            LibSheetTab::Display => 4,
        };
        let first_extra = if self.lib_sheet_tab == LibSheetTab::Display { 8.0 * d } else { 0.0 };
        let body = n as f32 * row_h + first_extra;
        let (panel, bar, tabs, top) = if self.desk_title() {
            let anchor = self.lib_anchor();
            let side = gp::SIDE_DP * d;
            let w = (360.0 * d).min(self.width - 2.0 * side);
            let head = (12.0 + gp::SEG_H_DP + 8.0) * d;
            let x_lo = (self.content_left() + 8.0 * d).max(side);
            // Right edge in line with the right edge of the header's button capsule (the page's inset edge), so
            // the panel stays under its button and never reaches the chips on the left.
            let right = self.header_rects().trailing.map_or(anchor.x + anchor.w, |t| t.x + t.w);
            let panel = self.place_menu(anchor, right - w, x_lo, w, head + body + gp::MENU_PAD_Y_DP * d);
            (panel, None, gp::segmented(panel.x + 12.0 * d, panel.y + 12.0 * d, panel.w - 24.0 * d, 3, d), panel.y + head)
        } else {
            let head = (gp::SEG_H_DP + 8.0) * d;
            let mut panel = gp::bottom_sheet(self.width, self.sheet_bottom(), head + body + 12.0 * d, 520.0, d);
            panel.y += self.sheet_drag_offset(ModalKind::LibraryPanel);
            let tabs = gp::segmented(panel.x + 16.0 * d, panel.y + gp::SHEET_BAR_DP * d, panel.w - 32.0 * d, 3, d);
            (panel, Some(gp::sheet_bar(panel, d)), tabs, panel.y + gp::SHEET_BAR_DP * d + head)
        };
        let mut rows: Vec<Rect> = Vec::with_capacity(n);
        let mut y = top;
        for i in 0..n {
            // On Display the first slot holds the three modes: a little taller.
            let rh = if self.lib_sheet_tab == LibSheetTab::Display && i == 0 { row_h + 8.0 * d } else { row_h };
            rows.push(Rect::new(panel.x, y, panel.w, rh));
            y += rh;
        }
        let inset = tabs.track.x - panel.x;
        let modes = (self.lib_sheet_tab == LibSheetTab::Display).then(|| gp::segmented(panel.x + inset, rows[0].y + 4.0 * d, panel.w - 2.0 * inset, 3, d));
        Some(LibPanel { panel, bar, tabs, rows, modes })
    }

    /// Where a sheet's foot rests: 8 dp above the bottom of the screen, above the system buttons.
    pub fn sheet_bottom(&self) -> f32 {
        let rest = self.height - self.bot_ins - gp::SHEET_BOTTOM_DP * self.density;
        // A sheet covers the tab bar completely: no edge of the bar shows under its foot.
        if self.floating_bar() && self.screen_has_bar_under_sheet() {
            let bar = self.nav_bar_rect();
            return rest.max(bar.y + bar.h + 0.5 * self.density);
        }
        rest
    }

    fn screen_has_bar_under_sheet(&self) -> bool {
        matches!(self.screen, Screen::Main(_))
    }

    /// A tap while the Library's glass panel is open.
    pub(crate) fn lib_panel_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some(p) = self.lib_panel() else { return };
        if !p.panel.contains(x, y) || p.bar.is_some_and(|b| b.close.contains(x, y)) {
            self.lib_sheet_open = false;
            return;
        }
        if let Some(i) = p.tabs.hit(x, y) {
            self.lib_sheet_tab = LibSheetTab::ALL[i];
            return;
        }
        if let Some(m) = p.modes.and_then(|s| s.hit(x, y)) {
            self.lib_sheet_row(0, m, db);
            self.scroll_y = 0.0;
            return;
        }
        if let Some(i) = p.rows.iter().position(|r| r.contains(x, y)) {
            if self.lib_sheet_tab == LibSheetTab::Display && i == 0 {
                return;
            }
            self.lib_sheet_row(i, 0, db);
            self.scroll_y = 0.0;
        }
    }

    /// The open panel as a view: what it grows from, where it ends, and its lines (for the
    /// mouse light).
    fn panel_glass(&self) -> Option<PopView> {
        let kind = self.panel_kind()?;
        let (source, rect, rows, dim, sub) = match kind {
            PanelKind::Library => {
                let p = self.lib_panel()?;
                let rows = p.rows.iter().copied().filter(|r| !(self.lib_sheet_tab == LibSheetTab::Display && *r == p.rows[0])).collect::<Vec<_>>();
                (self.lib_anchor(), p.panel, rows, false, self.lib_sheet_tab as u64 + 1)
            }
            PanelKind::Download => {
                let sh = self.dl_sheet()?;
                (self.title_flow().download, sh.sheet, sh.rows.to_vec(), false, 0)
            }
            PanelKind::Migrate => {
                let from = self.migrate_confirm.as_ref()?.from;
                (from, self.migrate_panel(), Vec::new(), true, 0)
            }
            PanelKind::Jump => {
                let l = self.jump_layout()?;
                (l.anchor, l.panel, Vec::new(), false, 0)
            }
            PanelKind::ReaderSettings => {
                (self.reader_settings_button(), self.reader_sheet_rect(), self.reader_sheet_rows().into_iter().map(|(r, _)| r).collect(), false, 0)
            }
            PanelKind::PlayerSettings => {
                let p = self.player.as_ref()?;
                let source = self.player_settings_rect();
                (source, self.player_drawer_rect(), Vec::new(), false, p.panel as u64 + 1)
            }
            _ => return None,
        };
        let lines = rows.into_iter().map(|rect| PopLine { rect, label: String::new(), on: false, note: None, act: None, danger: false, rule_before: false }).collect();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            if self.over_page_pick() {
                // The pick's panel changes height as the versions arrive: still the same panel.
                (kind, self.width.to_bits(), self.height.to_bits()).hash(&mut hs);
            } else {
                let rest_y = rect.y - self.sheet_drag_offset_for_panel(kind);
                (kind, self.width.to_bits(), self.height.to_bits(), rect.x.to_bits(), rest_y.to_bits()).hash(&mut hs);
            }
            hs.finish()
        };
        Some(PopView { key, source, rect, lines, cover: None, tight_rules: false, dim, panel: Some(kind), sub })
    }

    /// Modern's lists, sheets and panels from a control have one set of shapes and places,
    /// whether Frosted glass is on (see-through glass) or off (the same panel in plain colour).
    /// Classic keeps its plain lists (and their dim).
    pub fn pop_glass(&self) -> bool {
        self.modern()
    }

    /// A glass list is open (a Settings row's list).
    fn pop_open(&self) -> bool {
        self.pop_glass() && (self.choice_menu.is_some() || self.cover_menu.is_some() || self.panel_kind().is_some())
    }

    /// Where the glass list is heading: open (1) or not (0).
    pub(crate) fn pop_goal(&self) -> f32 {
        if self.pop_open() { 1.0 } else { 0.0 }
    }

    /// The value at the end of a Settings row, which the list grows out of.
    fn choice_source(&self, row: Rect) -> Rect {
        let d = self.density;
        let (w, h) = ((120.0 * d).min(row.w), (36.0 * d).min(row.h));
        Rect::new(row.x + row.w - 16.0 * d - w, row.y + (row.h - h) * 0.5, w, h)
    }

    /// Where a menu of `w` by `h` goes for something it hangs from (`anchor`): its left edge at
    /// `x_pref` but between `x_lo` and the page's right margin; below the anchor, else above it,
    /// always inside the side margins, below the top controls and above the tab bar (the
    /// window's bottom where the page has none); when neither side has room, as close as the
    /// limits allow.
    pub(crate) fn place_menu(&self, anchor: Rect, x_pref: f32, x_lo: f32, w: f32, h: f32) -> Rect {
        let d = self.density;
        let top = self.top_ins + 8.0 * d;
        let bottom = if self.floating_bar() { self.bottom_bar_top() } else { self.height - self.bot_ins } - 8.0 * d;
        self.place_menu_in(anchor, x_pref, x_lo, w, h, top, bottom)
    }

    /// `place_menu` between a top and a bottom the caller chose (a list from a sheet stays
    /// inside the sheet).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn place_menu_in(&self, anchor: Rect, x_pref: f32, x_lo: f32, w: f32, h: f32, top: f32, bottom: f32) -> Rect {
        let d = self.density;
        let side = gp::SIDE_DP * d;
        let hi = (self.width - w - side).max(side);
        let x = x_pref.clamp(x_lo.min(hi), hi);
        let below = anchor.y + anchor.h + 6.0 * d;
        let above = anchor.y - h - 6.0 * d;
        let y = if below + h <= bottom {
            below
        } else if above >= top && above + h <= bottom {
            above
        } else {
            below.min(bottom - h).max(top)
        };
        Rect::new(x, y, w, h)
    }

    /// The open Settings list as a glass menu: its box and its lines.
    pub(crate) fn choice_glass(&self) -> Option<PopView> {
        let (c, row) = self.choice_menu?;
        let d = self.density;
        let (labels, cur) = self.choice_options(c);
        let source = self.choice_source(row);
        let side = gp::SIDE_DP * d;
        let w = (Self::choice_width_dp(c) * d).min(self.width - 2.0 * side);
        let notes: Vec<Option<String>> = (0..labels.len()).map(|i| self.choice_blocked(c, i).map(|a| a.needs_line())).collect();
        let heights: Vec<f32> = notes.iter().map(|n| (gp::MENU_ITEM_H_DP + if n.is_some() { 30.0 } else { 0.0 }) * d).collect();
        let full = heights.iter().sum::<f32>() + 2.0 * gp::MENU_PAD_Y_DP * d;
        let (lo, hi) = self.choice_limits(true);
        let h = full.min((hi - lo).max(0.0));
        let x_lo = (self.content_left() + 8.0 * d).max(side);
        let rect = self.place_menu_in(source, source.x + source.w - w, x_lo, w, h, lo, hi);
        let scroll = self.choice_scroll_at(full - h, &heights, cur, gp::MENU_PAD_Y_DP * d, h);
        let mut top = rect.y + gp::MENU_PAD_Y_DP * d - scroll;
        let lines = labels
            .into_iter()
            .zip(notes)
            .enumerate()
            .map(|(i, (label, note))| {
                let r = Rect::new(rect.x, top, rect.w, heights[i]);
                top += heights[i];
                PopLine { rect: r, label, on: i == cur, note, act: None, danger: self.choice_danger(c, i), rule_before: false }
            })
            .collect();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            (c, row.y.to_bits(), self.width.to_bits(), self.height.to_bits()).hash(&mut hs);
            hs.finish()
        };
        Some(PopView { key, source, rect, lines, cover: None, tight_rules: true, dim: false, panel: None, sub: 0 })
    }

    /// The open glass menu, whoever opened it.
    fn pop_live(&self) -> Option<PopView> {
        if self.choice_menu.is_some() {
            self.choice_glass()
        } else if self.cover_menu.is_some() {
            self.cover_glass()
        } else {
            self.panel_glass()
        }
    }

    /// The held cover's menu as the shared glass menu: it grows out of the cover's edge nearest
    /// to it, while the cover itself lifts from its grid place to the preview place.
    pub(crate) fn cover_glass(&self) -> Option<PopView> {
        let menu = self.cover_menu.as_ref()?;
        let l = &menu.layout;
        let d = self.density;
        let (cover, source) = match &menu.target {
            // From a title's own page: the list grows out of the control that offered it.
            MenuFor::Title(_) if menu.on_page => (None, menu.from),
            MenuFor::Title(m) => {
                let c = l.cover;
                let src = match l.menu_beside {
                    // A thin upright strip on the cover's right or left edge.
                    Some(right) => Rect::new(if right { c.x + c.w } else { c.x } - 2.0 * d, c.y + c.h * 0.1, 4.0 * d, c.h * 0.8),
                    None => {
                        let edge = if l.menu_above { c.y } else { c.y + c.h };
                        Rect::new(c.x + c.w * 0.1, edge - 2.0 * d, c.w * 0.8, 4.0 * d)
                    }
                };
                (Some(PopCover { item: m.clone(), from: menu.from, to: c, name: l.name }), src)
            }
            // The tray's category list grows out of the tray's own button.
            MenuFor::Picked | MenuFor::Extension(_) | MenuFor::SiteError { .. } | MenuFor::Addon(_) | MenuFor::Category(_) => (None, menu.from),
        };
        let lines = l
            .items
            .iter()
            .zip(&menu.entries)
            .map(|((rect, act), e)| PopLine { rect: *rect, label: e.label.clone(), on: e.tick, note: None, act: Some(*act), danger: e.danger, rule_before: e.rule_before })
            .collect();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            (1u8, menu.from.x.to_bits(), menu.from.y.to_bits(), self.width.to_bits(), self.height.to_bits()).hash(&mut hs);
            hs.finish()
        };
        Some(PopView { key, source, rect: l.menu, lines, cover, tight_rules: false, dim: !menu.on_page, panel: None, sub: menu.categories as u64 })
    }

    /// The lifted cover as it is now: from its grid place to the preview place with the menu's
    /// spring (a little past it on the way, as the menu is). Reduce motion has it in place.
    pub fn pop_cover_now(&self, v: &PopView) -> Option<Rect> {
        let c = v.cover.as_ref()?;
        if !self.animate_ui() || self.motion.reduced {
            return Some(c.to);
        }
        let p = self.motion.pop.x.max(0.0);
        let l = |a: f32, b: f32| a + (b - a) * p;
        Some(Rect::new(l(c.from.x, c.to.x), l(c.from.y, c.to.y), l(c.from.w, c.to.w), l(c.from.h, c.to.h)))
    }

    /// The glass menu to draw: the open one, or the one that is closing.
    pub fn pop_view(&self) -> Option<PopView> {
        if self.pop_open() {
            return self.pop_live();
        }
        if !self.pop_glass() {
            return None;
        }
        self.pop_ghost.clone()
    }

    /// The list's shape right now (the title menu's growth: see `motion::menu_shape`).
    pub fn pop_shape(&self, v: &PopView) -> MenuShape {
        let d = self.density;
        let (a, mut t) = (v.source, v.rect);
        // Its inside just changed to another list: the glass follows the new rows by the spring.
        if let (Some(prev), true) = (self.pop_swap_prev.as_ref(), self.animate_ui() && !self.motion.reduced) {
            let k = self.motion.swap.x.clamp(0.0, 1.0);
            let l = |a: f32, b: f32| a + (b - a) * k;
            t = Rect::new(l(prev.rect.x, t.x), l(prev.rect.y, t.y), l(prev.rect.w, t.w), l(prev.rect.h, t.h));
        }
        let m = if self.animate_ui() { self.motion.pop.x } else { self.pop_goal() };
        menu_shape(m, self.motion.reduced, [a.x, a.y, a.w, a.h], a.h * 0.5, [t.x, t.y, t.w, t.h], gp::MENU_GROWN_R_DP * d)
    }

    /// Keeps a picture of the open list, so it can shrink back when it closes.
    pub(crate) fn keep_pop_ghost(&mut self) {
        if !self.pop_open() {
            return;
        }
        if let Some(v) = self.pop_live() {
            if self.pop_ghost.as_ref().is_none_or(|g| g.key != v.key || g.rect != v.rect) {
                self.pop_ghost = Some(v);
            } else if let Some(g) = self.pop_ghost.as_mut() {
                // The tick follows the value that is set.
                g.lines = v.lines;
            }
        }
    }

    /// A panel's inside changed to another list (a tab, a player list): the old fades out as
    /// the new fades in.
    pub(crate) fn note_panel_list(&mut self) {
        let view = if self.pop_open() { self.pop_live() } else { None };
        let now = view.as_ref().map(|v| (v.key, v.sub));
        if !self.animate_ui() {
            self.motion.swap.x = 1.0;
            self.motion.swap.v = 0.0;
            self.motion.swap.to = 1.0;
            self.pop_swap_prev = None;
            self.pop_sub_seen = now;
            self.pop_view_seen = view;
            return;
        }
        if let (Some(a), Some(b)) = (self.pop_sub_seen, now) {
            if a.0 == b.0 && a.1 != b.1 {
                self.motion.swap.x = 0.0;
                self.motion.swap.v = 0.0;
                self.motion.swap.go(1.0);
                // A list from a control (not a panel): its glass changes height and its words
                // change over from the list that was there.
                self.pop_swap_prev = self.pop_view_seen.take().filter(|p| p.panel.is_none());
            }
        }
        if self.motion.swap.x >= 0.999 && !self.motion.swap.is_moving() {
            self.pop_swap_prev = None;
        }
        self.pop_sub_seen = now;
        self.pop_view_seen = view;
    }

    /// The list that was there before its inside changed, while the glass still moves to the
    /// new one (see `note_panel_list`).
    pub fn pop_swap_prev(&self) -> Option<&PopView> {
        self.pop_swap_prev.as_ref()
    }

    /// The shrinking list is gone once its spring has come home.
    pub(crate) fn drop_settled_pop(&mut self) {
        if self.pop_ghost.is_some() && !self.pop_open() && (!self.motion.pop.is_moving() || self.motion.pop.x < 0.02) {
            self.pop_ghost = None;
        }
    }

    /// The mouse light on a line of the glass list: cut to the glass as it is at that moment
    /// (see `menu_light`). None when `rect` is not a line of it.
    pub(crate) fn pop_light(&self, rect: Rect) -> Option<(Rect, f32)> {
        let v = self.pop_view()?;
        if !v.lines.iter().any(|l| l.rect == rect) {
            return None;
        }
        if !self.animate_ui() || self.motion.reduced {
            return Some((rect, 1.0));
        }
        let sh = self.pop_shape(&v);
        let moved = Rect::new(rect.x + (sh.x - v.rect.x), rect.y + (sh.y - v.rect.y), rect.w, rect.h);
        let (x0, y0) = (moved.x.max(sh.x), moved.y.max(sh.y));
        let (x1, y1) = ((moved.x + moved.w).min(sh.x + sh.w), (moved.y + moved.h).min(sh.y + sh.h));
        if x1 <= x0 || y1 <= y0 {
            return Some((Rect::new(moved.x, moved.y, 0.0, 0.0), 0.0));
        }
        let inside = (y1 - y0) / moved.h.max(1.0);
        Some((Rect::new(x0, y0, x1 - x0, y1 - y0), motion::sstep(0.9, 1.0, inside) * motion::sstep(0.55, 1.0, self.motion.pop.x)))
    }

}
