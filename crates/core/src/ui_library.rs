//! The phone Library in Modern. Under a one-row header the page is one column that scrolls:
//! the Manga | Anime switch, the chips, notes for hidden titles, the Continue card and the
//! covers. Once the column reaches the header the header turns "scrolled" (a small title and
//! a frosted edge) and the tab bar shrinks to the current tab. Pull to refresh, the pill with
//! Stop, press and hold (a menu) and picking several covers (a tray) live here too.
//!
//! Every rectangle here is the one the drawing side uses, so a tap lands where a thing is
//! drawn. Classic and the computer keep their own Library; of this file they only share the
//! pull to refresh and the pill.

use super::glass_parts as gp;
use super::*;

/// The page counts as scrolled once it has moved this far (dp): the first thing (the switch,
/// 7 dp under the header's row) is then under the header.
pub const LIB_SCROLLED_DP: f32 = 8.0;
/// One note line, and the gap above each.
pub const NOTE_LINE_DP: f32 = 16.0;
const NOTE_GAP_DP: f32 = 12.0;
/// The Continue card: a 44 by 66 cover with 8 above and below.
pub const CONTINUE_H_DP: f32 = 98.0;
pub const CONTINUE_THUMB_W_DP: f32 = 44.0;
pub const CONTINUE_THUMB_H_DP: f32 = 66.0;
/// A cover's name: 6 under the cover, in a box 34 high (two lines of 17).
pub const NAME_GAP_DP: f32 = 6.0;
pub const NAME_BOX_DP: f32 = 34.0;
pub const NAME_LINE_DP: f32 = 17.0;
/// The List display: one card of rows 72 high; the cover is 36 by 54 (2:3).
pub const LIST_ROW_DP: f32 = 72.0;
pub const LIST_COVER_W_DP: f32 = 36.0;
pub const LIST_COVER_H_DP: f32 = 54.0;
/// The words of the pill's button.
pub const LIBRARY_PILL_ACTION: &str = "Stop";
/// The shrunk tab bar: the current tab's icon and word in a pill 52 high.
pub const MINI_BAR_H_DP: f32 = 52.0;
/// Inside it: the same padding at both ends, the icon's 22 dp (its drawn width), 8 between it and
/// the word.
pub const MINI_PAD_DP: f32 = 18.0;
pub const MINI_ICON_DP: f32 = 22.0;
pub const MINI_GAP_DP: f32 = 8.0;

/// The shrunk bar's width for a word `words_w` px wide at density `d`: padding, icon, gap, the
/// word, padding.
pub fn mini_bar_w(words_w: f32, d: f32) -> f32 {
    (2.0 * MINI_PAD_DP + MINI_ICON_DP + MINI_GAP_DP) * d + words_w
}

/// What the word is taken to be, until it is measured: a safe over-estimate of its 13 dp medium
/// width (0.7 of the size a letter), so the pill is never short of the word.
pub fn mini_words_estimate(label: &str, d: f32) -> f32 {
    label.chars().count() as f32 * 0.7 * 13.0 * d
}

/// Where the shrunk bar's word starts, from the bar's left edge, in px.
pub fn mini_word_x(d: f32) -> f32 {
    (MINI_PAD_DP + MINI_ICON_DP + MINI_GAP_DP) * d
}

/// The middle of the shrunk bar's icon, from the bar's left edge, in px.
pub fn mini_icon_cx(d: f32) -> f32 {
    (MINI_PAD_DP + MINI_ICON_DP * 0.5) * d
}
pub const EMPTY_TITLE: &str = "Nothing in your library yet";
/// The empty Private view's words.
pub const PRIVATE_EMPTY_TITLE: &str = "Private Library is empty";
/// How far the lifted cover of the hold menu is wide, and the menu.
const LIFT_W_DP: f32 = 150.0;
const MENU_W_DP: f32 = 250.0;
/// An extension row's menu: its icon, "Remove" or "Open" and the padding.
const EXT_MENU_W_DP: f32 = 168.0;

/// What a badge on a cover says: the count, or "99+" past 99. Written into `buf`, so
/// drawing a frame allocates nothing.
pub fn badge_str(n: i32, buf: &mut [u8; 4]) -> &str {
    if n > 99 {
        return "99+";
    }
    let n = n.max(0) as u8;
    let len = if n >= 10 {
        buf[0] = b'0' + n / 10;
        buf[1] = b'0' + n % 10;
        2
    } else {
        buf[0] = b'0' + n;
        1
    };
    std::str::from_utf8(&buf[..len]).unwrap_or("")
}

/// The same as a `String`.
pub fn badge_text(n: i32) -> String {
    badge_str(n, &mut [0; 4]).to_string()
}

/// A line under the chips that says why the covers are what they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibNote {
    /// "Showing 42 of 386 · filters on", with Clear.
    Filters,
    /// "Downloaded only is on", with Turn off.
    DownloadedOnly,
}

impl LibNote {
    /// The word at the end of the line.
    pub fn action(self) -> &'static str {
        match self {
            LibNote::Filters => "Clear",
            LibNote::DownloadedOnly => "Turn off",
        }
    }
}

/// Where the parts of the phone Library are at the current scroll. `grid_top` is the one
/// thing the scroll is not taken off (the cover rectangles subtract it themselves).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct LibFlow {
    /// The bottom of the header's row: where the column starts.
    pub origin: f32,
    pub switch: Option<Rect>,
    pub chips: Option<Rect>,
    pub notes: [Option<(LibNote, Rect)>; 2],
    pub continue_card: Option<Rect>,
    pub grid_top: f32,
    /// Where the pinned block (title row, switch, chips) ends at the top of the screen.
    pub pin_bottom: f32,
}

/// The parts of one row of the List display. Every rectangle is where the page is now.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct LibListRow {
    pub row: Rect,
    pub cover: Rect,
    pub text_x: f32,
    pub text_w: f32,
    /// The unread badge at the end (empty when there is none).
    pub badge: Rect,
    /// The tick at the end while picking.
    pub tick: Rect,
}

/// The parts of the empty page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmptyLayout {
    pub icon: Rect,
    pub title: Rect,
    pub text: Rect,
    pub lines: usize,
    pub open: Rect,
    pub second: Rect,
}

/// What a line of the hold menu (or the category list) does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverAct {
    Open,
    Select,
    MarkRead,
    DownloadUnread,
    MoveToCategory,
    SwitchSource,
    Remove,
    /// A category, by id (0 is Default).
    Category(i64),
    /// An installed extension or source: open its extension settings.
    Settings,
    /// A site's failure page: open the site in the browser.
    OpenBrowser,
    /// A site's failure page: show or hide the technical details.
    TechDetails,
    /// An Add-ons card's own action, from its three dots.
    AddonDo(crate::addons::AddonButton),
    /// The Torrentio source's card: go back to the built-in page.
    AddonUseBuiltin,
    /// A category's row: ask for a new name.
    RenameCategory,
    /// A category's row: ask before deleting it.
    DeleteCategory,
}

/// What a chip of the Library's row stands for. `Private` is not a category of the database:
/// it is the private library, shown through the same grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibChip {
    All,
    Default,
    Category(i64),
    Private,
}

/// One line of a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct CoverMenuItem {
    pub label: String,
    pub act: CoverAct,
    pub danger: bool,
    pub rule_before: bool,
    /// A ticked line (the category the title is in now).
    pub tick: bool,
}

/// The action buttons of the tray, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAct {
    Category,
    Private,
    MarkRead,
    Download,
    Remove,
}

impl TrayAct {
    pub fn label(self, anime: bool) -> &'static str {
        match self {
            TrayAct::Category => "Category",
            TrayAct::Private => "Private",
            TrayAct::MarkRead if anime => "Watched",
            TrayAct::MarkRead => "Mark read",
            TrayAct::Download => "Download",
            TrayAct::Remove => "Remove",
        }
    }
}

/// Who a menu is for.
#[derive(Clone, Debug)]
pub enum MenuFor {
    /// One title, held.
    Title(MangaItem),
    /// Every title picked (the tray's Category).
    Picked,
    /// An installed extension's more button on the Extensions page.
    Extension(RepoExtension),
    /// The three dots on a site's failure page.
    SiteError { has_site: bool, has_titles: bool, details_open: bool },
    /// The three dots on an Add-ons card.
    Addon(crate::addons::AddonMenuOwner),
    /// The three dots on a category's row, by id.
    Category(i64),
}

/// Where the menu's parts are: the lifted cover and its name, the menu, and its lines.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CoverMenuLayout {
    pub cover: Rect,
    pub name: Rect,
    pub menu: Rect,
    pub items: Vec<(Rect, CoverAct)>,
    /// The glass menu sits above the cover (there was no room below it).
    pub menu_above: bool,
    /// The glass menu sits beside the cover (no room to stack it above or below): Some(true) to
    /// its right, Some(false) to its left.
    pub menu_beside: Option<bool>,
}

/// An open hold menu. The layout is made when it opens (or turns to its categories), not
/// per frame.
#[derive(Clone, Debug)]
pub struct CoverMenu {
    pub target: MenuFor,
    /// Where the held cover was, for the lifted copy.
    pub from: Rect,
    pub categories: bool,
    /// Opened from a title's own page (its cover is already on screen): the glass list grows out
    /// of the control that offered it (`from`), nothing lifts and the page is not dimmed.
    pub on_page: bool,
    pub entries: Vec<CoverMenuItem>,
    pub layout: CoverMenuLayout,
}

/// How one cover's name wraps: the lines (1 or 2) and where the second begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NameLines {
    pub n: u8,
    pub split: u32,
}

/// The page follows a pull at this share of the finger's travel, up to the cap.
pub const PULL_RESIST: f32 = 0.5;
pub const PULL_CAP_DP: f32 = 96.0;
/// Letting go with the page this far down (dp) starts a check.
pub const PULL_THRESHOLD_DP: f32 = 72.0;
/// The spring-back after letting go.
pub const PULL_SPRING_S: f32 = 0.2;
/// A pull shorter than this (ms) is a flick and never starts a check.
pub const PULL_MIN_MS: u64 = 250;

impl AppState {
    // ---- which layout ----

    /// The phone Library in Modern: the one that flows under a one-row header.
    pub fn library_flow(&self) -> bool {
        self.modern() && self.screen == Screen::Main(MainTab::Library) && ((self.phone_layout() && (!self.use_nav_rail() || self.rail_glass())) || self.desk_under_glass())
    }

    /// The page has reached the header: it shows its small title and frosted edge.
    pub fn library_scrolled(&self) -> bool {
        self.library_flow() && self.top_scrolled()
    }

    /// The notes that apply now, in the board's order. Nothing on an empty library.
    fn notes_now(&self) -> [Option<LibNote>; 2] {
        let mut out = [None; 2];
        if self.lib_titles().is_empty() {
            return out;
        }
        let mut n = 0;
        for (on, note) in [(self.library_filter.any_active(), LibNote::Filters), (self.settings.downloaded_only, LibNote::DownloadedOnly)] {
            if on {
                out[n] = Some(note);
                n += 1;
            }
        }
        out
    }

    pub fn library_notes(&self) -> Vec<LibNote> {
        self.notes_now().into_iter().flatten().collect()
    }

    /// The filter button has a dot while something hides titles.
    pub fn filter_dot(&self) -> bool {
        self.library_filter.any_active() || self.settings.downloaded_only
    }

    pub fn library_note_text(&self, n: LibNote) -> String {
        match n {
            LibNote::Filters => self.tr("Showing {shown} of {total} · filters on").replace("{shown}", &self.visible_library_count().to_string()).replace("{total}", &self.lib_titles().len().to_string()),
            LibNote::DownloadedOnly => self.tr("Downloaded only is on").into(),
        }
    }

    /// The tap box of a note's action word: its right end, 96 wide and as high as the line
    /// plus its gap, so the notes' boxes meet.
    pub fn library_note_action_rect(&self, note: Rect) -> Rect {
        let d = self.density;
        let (w, pad) = (96.0 * d, NOTE_GAP_DP * 0.5 * d);
        Rect::new(note.x + note.w - w, note.y - pad, w, note.h + 2.0 * pad)
    }

    /// Turns off what a note says is on.
    fn run_note(&mut self, n: LibNote, db: &MangaDb) {
        match n {
            LibNote::Filters => self.library_filter = LibraryFilter::default(),
            LibNote::DownloadedOnly => self.settings.downloaded_only = false,
        }
        self.scroll_y = 0.0;
        self.track_bar_scroll();
        let _ = db.save_settings(&self.settings);
        self.toast(match n {
            LibNote::Filters => self.tr("Filters cleared"),
            LibNote::DownloadedOnly => self.tr("Showing all titles"),
        });
    }

    /// Where every part of the Library is, `None` outside the phone's Modern Library.
    pub fn library_flow_layout(&self) -> Option<LibFlow> {
        if !self.library_flow() {
            return None;
        }
        let d = self.density;
        // A computer's header may have the switch on a row of its own: the page starts under it.
        let o = if self.desktop { self.header_bottom() } else { self.top_ins + gp::HEADER_ROW_DP * d };
        let s = self.scroll_y;
        // The switch and the chips are pinned: they do not take the scroll off.
        let sp = self.pin_scroll();
        let (x, w) = (self.content_left() + gp::SIDE_DP * d, (self.content_width() - 2.0 * gp::SIDE_DP * d).max(1.0));
        let mut f = LibFlow { origin: o, ..Default::default() };
        // On a short screen each gap gives up 4 dp (see `gap_tight`).
        let tight = self.gap_tight();
        let mut y = self.switch_gap();
        let mut any = false;
        // On a computer the switch is in the header row, not in the column.
        if self.shows_media_switch() && self.media_switch_below() {
            f.switch = Some(Rect::new(x, o + y - sp, w, gp::SEG_H_DP * d));
            y += gp::SEG_H_DP * d;
            any = true;
        }
        if self.has_category_tabs() {
            if any {
                y += 12.0 * d - tight;
            }
            f.chips = Some(Rect::new(self.content_left(), o + y - sp, self.content_width(), gp::SEG_H_DP * d));
            y += gp::SEG_H_DP * d;
        }
        // The pinned block ends 6 dp under its last part (the chips' band is 6 above and below).
        f.pin_bottom = if any || f.chips.is_some() { o + y + 6.0 * d } else { o };
        let (nx, nw) = (self.content_left() + 2.0 * gp::SIDE_DP * d, (self.content_width() - 4.0 * gp::SIDE_DP * d).max(1.0));
        for (slot, note) in f.notes.iter_mut().zip(self.notes_now()) {
            if let Some(note) = note {
                y += NOTE_GAP_DP * d - tight;
                *slot = Some((note, Rect::new(nx, o + y - s, nw, NOTE_LINE_DP * d)));
                y += NOTE_LINE_DP * d;
            }
        }
        if self.shows_continue_row() {
            y += 16.0 * d - tight;
            f.continue_card = Some(Rect::new(x, o + y - s, w, CONTINUE_H_DP * d));
            y += CONTINUE_H_DP * d;
        }
        f.grid_top = o + y;
        Some(f)
    }

    /// The chip strip's top, for the drawing of the chips: they sit 6 down in a 48 band.
    pub fn flow_strip_top(&self) -> Option<f32> {
        self.library_flow_layout()?.chips.map(|c| c.y - 6.0 * self.density)
    }

    /// The Continue card's play button: 36 round, 8 in from the card's edge.
    pub fn continue_play_rect(&self) -> Option<Rect> {
        let c = self.continue_card()?;
        let d = self.density;
        let s = 36.0 * d;
        Some(Rect::new(c.x + c.w - 16.0 * d - s, c.y + (c.h - s) * 0.5, s, s))
    }

    /// The Continue card's cover thumbnail: 44x66, 16 in from the card's left edge.
    pub fn continue_thumb_rect(&self) -> Option<Rect> {
        let c = self.continue_card()?;
        let d = self.density;
        Some(Rect::new(c.x + 16.0 * d, c.y + (c.h - CONTINUE_THUMB_H_DP * d) * 0.5, CONTINUE_THUMB_W_DP * d, CONTINUE_THUMB_H_DP * d))
    }

    /// True when the phone Library shows its titles as rows.
    pub fn library_is_list(&self) -> bool {
        self.library_flow() && self.settings.library_display == LibraryDisplay::List
    }

    /// Row `i` of the List display: one card (the page margin in from each side) of rows 72
    /// high, a 2:3 cover first, the words, then the badge and, while picking, the tick.
    pub fn library_list_row(&self, i: usize) -> Option<LibListRow> {
        if !self.library_is_list() {
            return None;
        }
        let f = self.library_flow_layout()?;
        let d = self.density;
        let m = gp::ROW_PAD_X_DP * d;
        let top = f.grid_top - self.scroll_y + 8.0 * d + i as f32 * LIST_ROW_DP * d;
        let row = Rect::new(self.content_left() + m, top, (self.content_width() - 2.0 * m).max(1.0), LIST_ROW_DP * d);
        let g = gp::row_grid(row, gp::RowLead::None, gp::RowEnd::None, d);
        let cover = Rect::new(g.text_x, row.y + (row.h - LIST_COVER_H_DP * d) * 0.5, LIST_COVER_W_DP * d, LIST_COVER_H_DP * d);
        let text_x = cover.x + cover.w + gp::ROW_GAP_DP * d;
        let mut end = row.x + row.w - m;
        let mut tick = Rect::default();
        if self.selecting_titles() {
            let s = gp::TICK_DP * d;
            tick = Rect::new(end - s, row.y + (row.h - s) * 0.5, s, s);
            end -= s + gp::ROW_GAP_DP * d;
        }
        let mut badge = Rect::default();
        if self.settings.show_unread_badges {
            if let Some(item) = self.visible_library_shared().get(i) {
                if item.unread_count > 0 {
                    let chars = if item.unread_count > 99 { 3.0 } else if item.unread_count > 9 { 2.0 } else { 1.0 };
                    let w = (chars * 8.0 + 12.0_f32).max(22.0) * d;
                    badge = Rect::new(end - w, row.y + (row.h - 20.0 * d) * 0.5, w, 20.0 * d);
                    end -= w + gp::ROW_GAP_DP * d;
                }
            }
        }
        Some(LibListRow { row, cover, text_x, text_w: (end - text_x).max(0.0), badge, tick })
    }

    /// The rectangle the hold menu lifts: a cover, or in the List its small cover.
    pub fn library_lift_rect(&self, i: usize) -> Rect {
        match self.library_list_row(i) {
            Some(r) => r.cover,
            None => self.grid_card_rect(i, self.library_grid_top(), self.library_comfortable()),
        }
    }

    /// The cover (an index into the visible list) under (x, y) in the flowing Library.
    pub fn library_cover_at(&self, x: f32, y: f32) -> Option<usize> {
        let f = self.library_flow_layout()?;
        if y < self.pinned_bottom() {
            return None;
        }
        if self.library_is_list() {
            let n = self.visible_library_count();
            let d = self.density;
            let rel = y - (f.grid_top - self.scroll_y + 8.0 * d);
            if rel < 0.0 {
                return None;
            }
            let i = (rel / (LIST_ROW_DP * d)) as usize;
            let r = self.library_list_row(i)?;
            return (i < n && r.row.contains(x, y)).then_some(i);
        }
        let g = self.grid_metrics(self.library_comfortable());
        let cols = self.grid_cols();
        let n = self.visible_library_count();
        let rel_y = y - (f.grid_top - self.scroll_y + g.pad_top);
        let rel_x = x - (self.content_left() + g.pad);
        if rel_y < 0.0 || rel_x < 0.0 {
            return None;
        }
        let (cell_w, cell_h) = (g.card_w + g.gap_x, g.cover_h + g.below + g.gap_y);
        let (col, row) = ((rel_x / cell_w) as usize, (rel_y / cell_h) as usize);
        if col >= cols || rel_x - col as f32 * cell_w > g.card_w || rel_y - row as f32 * cell_h > g.cover_h + g.below {
            return None;
        }
        let i = row * cols + col;
        (i < n).then_some(i)
    }

    // ---- the empty page ----

    /// What the second button of the empty page says.
    pub fn empty_second_label(&self) -> String {
        self.other_side_label().unwrap_or_else(|| "Restore a backup".to_string())
    }

    /// The empty Library's parts (the phone's Modern page), 96 under the switch.
    pub fn empty_library_layout(&self) -> Option<EmptyLayout> {
        if !self.lib_titles().is_empty() {
            return None;
        }
        let d = self.density;
        let top = self.library_flow_layout().map_or_else(|| self.library_grid_top(), |f| f.grid_top);
        let (left, width) = self.empty_column();
        let m = self.modern();
        if self.private_view() {
            // Today's private page: its heading and one button (Restore backup).
            let h = ui_parts::button_h_dp(ui_parts::ButtonSize::Standard, m);
            return Some(self.empty_build(left, width, top + 96.0 * d, 0, h, 0.0));
        }
        Some(self.empty_build(
            left,
            width,
            top + 96.0 * d,
            0,
            ui_parts::button_h_dp(ui_parts::ButtonSize::Main, m),
            ui_parts::button_h_dp(ui_parts::ButtonSize::Standard, m),
        ))
    }

    // ---- pull to refresh and the pill ----

    /// Starts a check of the whole library, unless one runs. True when one started.
    pub fn start_library_check(&mut self) -> bool {
        if self.lib_sync.is_some() {
            return false;
        }
        let n = self.queue_library_sync();
        if n == 0 {
            let msg = self.library_sync_message(0);
            self.toast(msg);
            return false;
        }
        self.cmds.push(AppCmd::Haptic);
        true
    }

    /// A finger dragging down on the Library or Updates: counts the drag when the page is at its
    /// top, and the page follows it (see `pull_offset`). True when the drag was the pull's. The
    /// check starts when the finger lets go, not before.
    pub(crate) fn library_pull_move(&mut self, dy: f32) -> bool {
        if !self.can_pull_to_check() {
            return false;
        }
        if !self.lib_pull_armed || self.touch.start_y < self.library_pull_top() || !(self.lib_pull > 0.0 || (self.scroll_y <= 0.0 && dy > 0.0)) {
            return false;
        }
        // The finger's travel is counted only up to the cap, so coming back up moves the page at once.
        self.lib_pull = (self.lib_pull + dy).clamp(0.0, PULL_CAP_DP * self.density / PULL_RESIST);
        self.lib_spring = None;
        self.scroll_y = -self.pull_offset();
        true
    }

    /// How far the page is moved down by the pull, up to 96 dp. iPhone progressively resists
    /// the pull; the other hosts keep half the finger's travel.
    pub fn pull_offset(&self) -> f32 {
        #[cfg(target_os = "ios")]
        { crate::ios_scroll::rubber_band(self.lib_pull, self.height).min(PULL_CAP_DP * self.density) }
        #[cfg(not(target_os = "ios"))]
        {
            (self.lib_pull * PULL_RESIST).min(PULL_CAP_DP * self.density)
        }
    }

    /// How far the page must be moved down (72 dp) for letting go to start a check.
    pub fn library_pull_threshold(&self) -> f32 {
        PULL_THRESHOLD_DP * self.density
    }

    /// How full the spinner above the page is: 0 at rest, 1 once letting go would start a check.
    pub fn pull_fill(&self) -> f32 {
        (-self.scroll_y.min(0.0) / self.library_pull_threshold()).clamp(0.0, 1.0)
    }

    /// Where the page's content starts at rest, which the pull opens a gap above: the spinner
    /// sits in that gap, centred.
    pub fn pull_gap_top(&self) -> f32 {
        self.library_pull_top()
    }

    /// How far the page is down from its top right now (a pull or the spring-back), in px.
    pub fn pull_shown(&self) -> f32 {
        (-self.scroll_y).max(0.0)
    }

    /// The finger lifted after a pull: a deliberate one (past the threshold, and not a flick)
    /// starts the check; the page springs back either way.
    pub(crate) fn library_pull_release(&mut self, now_ms: u64) {
        let shown = self.pull_offset();
        let deliberate = shown >= self.library_pull_threshold() && now_ms.saturating_sub(self.touch.down_ms) >= PULL_MIN_MS;
        self.lib_pull = 0.0;
        self.lib_spring = (shown > 0.0).then_some((shown, 0.0));
        if deliberate {
            self.start_library_check();
        }
    }

    /// Moves the spring-back on by `dt` seconds: the page eases up to its top in about 200 ms.
    /// Called every frame the host draws while `needs_scroll_frame` says so; at rest it does nothing.
    pub fn step_pull_spring(&mut self, dt: f32) {
        let Some((from, t)) = self.lib_spring else { return };
        if self.touch.active || !self.can_pull_to_check() {
            self.stop_pull_spring();
            return;
        }
        let t = t + dt;
        if t >= PULL_SPRING_S {
            self.stop_pull_spring();
            return;
        }
        let left = 1.0 - t / PULL_SPRING_S;
        self.scroll_y = -from * left * left * left;
        self.lib_spring = Some((from, t));
    }

    /// The page is at rest at its top again.
    pub(crate) fn stop_pull_spring(&mut self) {
        if self.lib_spring.take().is_some() || self.scroll_y < 0.0 {
            self.scroll_y = 0.0;
        }
    }

    /// A pull down may check the library: on a phone's Library (with titles, not while picking
    /// or holding) and on its Updates page.
    fn can_pull_to_check(&self) -> bool {
        if self.desktop {
            return false;
        }
        match self.screen {
            Screen::Main(MainTab::Library) => !self.library.is_empty() && !self.private_chip && !self.selecting_titles() && self.cover_menu.is_none(),
            Screen::Main(MainTab::Updates) => true,
            _ => false,
        }
    }

    /// Where a pull may start: under the header (and, in Classic, under the strips).
    fn library_pull_top(&self) -> f32 {
        if self.top_pinned() {
            return self.pinned_bottom();
        }
        if self.screen == Screen::Main(MainTab::Updates) || self.library_flow() { self.header_bottom() } else { self.library_grid_top() }
    }

    /// The pill shows while the library is being checked, on the phone's Library and Updates.
    pub fn library_pill_active(&self) -> bool {
        !self.desktop && matches!(self.screen, Screen::Main(MainTab::Library) | Screen::Main(MainTab::Updates)) && self.lib_sync.is_some()
    }

    /// "Checking 120 of 386".
    pub fn library_pill_text(&self) -> Option<String> {
        let s = self.lib_sync.as_ref().filter(|_| self.library_pill_active())?;
        Some(format!("Checking {} of {}", s.done.min(s.total), s.total))
    }

    /// The key of the widest the pill's words get: the same count both sides.
    pub fn pill_words_key_now(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.lib_sync.as_ref().map_or(0, |s| s.total), self.density.to_bits()).hash(&mut h);
        h.finish()
    }

    /// The widest the words ("Checking 386 of 386") and the button's word are, as the
    /// drawing side measured them, with the key they were measured for.
    pub fn set_pill_words_w(&self, key: u64, text_w: f32, action_w: f32) {
        self.pill_text.set((key, text_w, action_w));
    }

    fn pill_words_w(&self) -> (f32, f32) {
        let (key, t, a) = self.pill_text.get();
        if key == self.pill_words_key_now() && t > 0.0 {
            return (t, a);
        }
        let d = self.density;
        let total = self.lib_sync.as_ref().map_or(1, |s| s.total).max(1);
        let digits = total.to_string().len() as f32;
        ((19.0 + 2.0 * digits) * 0.55 * 13.0 * d, 4.0 * 0.58 * 13.0 * d)
    }

    /// The pill and its Stop button, 12 above the bar, while a check runs.
    pub fn library_pill_rects(&self) -> Option<(Rect, Rect)> {
        if !self.library_pill_active() {
            return None;
        }
        let (t, a) = self.pill_words_w();
        // The spinner's 16 and its gap come before the words.
        let lead = 24.0 * self.density;
        let (pill, action) = gp::message_pill(self.width, self.bottom_bar_top(), t + lead, a, self.density);
        Some((pill, action.unwrap_or_default()))
    }

    /// A tap on the pill: Stop ends the check. True when the tap was on the pill.
    pub(crate) fn library_pill_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let Some((pill, stop)) = self.library_pill_rects() else { return false };
        if !pill.contains(x, y) {
            return false;
        }
        if stop.contains(x, y) {
            self.stop_library_check(db);
        }
        true
    }

    /// Ends the check now, keeping what it found; answers that come later are ignored.
    pub fn stop_library_check(&mut self, db: &MangaDb) {
        let Some(done) = self.lib_sync.take() else { return };
        self.cmds.push(AppCmd::StopLibraryFetch);
        if self.check_writes_elsewhere {
            self.stopped_pending = done.pending.clone();
        }
        // User explicitly cancelled: clear any pending background resume checkpoint.
        if self.settings.manual_sync_resume_ms != 0 || self.settings.auto_update_cycle_ms != 0 {
            self.settings.manual_sync_resume_ms = 0;
            self.settings.auto_update_cycle_ms = 0;
            let _ = db.save_settings(&self.settings);
        }
        let (n, total) = (done.done, done.total);
        self.finish_library_sync_as(done, db, true);
        if self.auto_update.take().is_some() {
            // A scheduled run ends here too: the anime side is not started, and Android hears it is over.
            let retry = std::mem::take(&mut self.auto_update_retry);
            self.cmds.push(AppCmd::AutoUpdateFinished { retry });
        }
        self.toast(crate::i18n::interpolate(self.tr("Stopped after {n} of {total}"), &[("n", &n.to_string()), ("total", &total.to_string())]));
    }

    // ---- the tab bar ----

    pub fn icon_only_tabs(&self) -> bool {
        false
    }

    pub fn drawn_tab_label(&self, tab: MainTab) -> Option<&'static str> {
        (!self.icon_only_tabs()).then(|| self.tr(tab.label()))
    }

    pub fn tab_item_rect(&self, bar: Rect, i: usize) -> Rect {
        gp::bar_item(bar, i, MainTab::ALL.len(), self.density)
    }

    /// Mobile pages whose floating tab bar compacts to the active tab pill on scroll down
    /// and expands back on scroll up or tap: Library, Updates, History, Browse (including
    /// source browse and global search under Browse).
    pub fn bar_shrinks_on_scroll(&self) -> bool {
        self.floating_bar()
            && !self.desktop
            && matches!(
                self.screen,
                Screen::Main(MainTab::Library | MainTab::Updates | MainTab::History | MainTab::Browse)
                    | Screen::SourceBrowse
                    | Screen::GlobalSearch
            )
    }

    /// True once a scroll-compacting mobile tab page has scrolled past the top gap.
    pub fn bar_scroll_past_top(&self) -> bool {
        self.bar_shrinks_on_scroll()
            && self.scroll_y > (self.switch_gap() / self.density.max(0.01) + 1.0) * self.density
    }

    /// The tab shown inside the compact scrolled bar pill.
    pub fn mini_tab(&self) -> MainTab {
        self.bar_tab().unwrap_or_else(|| self.home_tab())
    }

    /// The tab bar is shrunk to the current tab.
    pub fn bar_is_mini(&self) -> bool {
        self.bar_mini && self.bar_scroll_past_top() && self.floating_bar() && !self.selecting_titles()
    }

    /// The whole bar's place (its scroll range never changes with the shrinking).
    pub fn full_bar_rect(&self) -> Rect {
        // Beside a side rail the bar (or the picking tray) is the page's width, not the screen's.
        // Both Modern and Classic float as the same rounded pill over the page on phones.
        let mut bar = glass_parts::tab_bar(self.content_width(), self.height, self.bot_ins, self.density);
        bar.x += self.content_left();
        if self.desktop {
            // A computer's selection tray is a bar in the middle of the page, not edge to edge.
            let w = bar.w.min(560.0 * self.density);
            return Rect::new(bar.x + (bar.w - w) * 0.5, bar.y, w, bar.h);
        }
        bar
    }

    /// The shrunk bar on the full bar's bottom edge: a circular icon-only pill showing only the
    /// active tab's logo.
    pub(crate) fn mini_bar_rect(&self) -> Rect {
        let d = self.density;
        let full = self.full_bar_rect();
        let h = if self.icon_only_tabs() { gp::ICON_BAR_H_DP } else { MINI_BAR_H_DP } * d;
        Rect::new(full.x, full.y + full.h - h, h, h)
    }

    /// Forgiving thumb touch target around the compact circular pill (+10 dp halo).
    pub(crate) fn mini_bar_hit_rect(&self) -> Rect {
        let pad = 10.0 * self.density;
        let r = self.mini_bar_rect();
        Rect::new(r.x - pad, r.y - pad, r.w + 2.0 * pad, r.h + 2.0 * pad)
    }

    pub fn mini_words_key_now(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.tr(self.mini_tab().label()), self.density.to_bits()).hash(&mut h);
        h.finish()
    }

    pub fn set_mini_words_w(&self, w: f32) {
        self.mini_text.set((self.mini_words_key_now(), w));
    }

    /// Called after the page scrolled: moving down once past the header shrinks the bar, a
    /// small move up (or the top) brings it back.
    pub(crate) fn track_bar_scroll(&mut self) {
        if !self.bar_shrinks_on_scroll() {
            self.bar_mini = false;
            self.bar_scroll = self.scroll_y;
            return;
        }
        let step = 2.0 * self.density;
        let moved = self.scroll_y - self.bar_scroll;
        if moved.abs() >= step {
            self.bar_mini = moved > 0.0 && self.bar_scroll_past_top();
            self.bar_scroll = self.scroll_y;
        }
        if !self.bar_scroll_past_top() {
            self.bar_mini = false;
            self.bar_scroll = self.scroll_y;
        }
    }

    // ---- names under covers ----

    /// The width of `text` at `em_px`, measured once by `measure` and remembered.
    pub fn cached_text_w(&mut self, text: &str, em_px: f32, measure: impl FnOnce() -> f32) -> f32 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (text, em_px.to_bits()).hash(&mut h);
        let key = h.finish();
        if self.text_w.len() > 4000 {
            self.text_w.clear();
        }
        *self.text_w.entry(key).or_insert_with(measure)
    }

    /// How a cover's name wraps (at most two lines), worked out once by `wrap` per title,
    /// width and size, then kept: drawing a frame costs a lookup, not a measure.
    pub fn cover_name_lines(&mut self, title: &str, width_px: f32, wrap: impl FnOnce() -> (usize, usize)) -> NameLines {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (title, width_px.to_bits(), self.density.to_bits()).hash(&mut h);
        let key = h.finish();
        if self.name_lines.len() > 4000 {
            self.name_lines.clear();
        }
        *self.name_lines.entry(key).or_insert_with(|| {
            let (n, split) = wrap();
            NameLines { n: n as u8, split: split as u32 }
        })
    }

    // ---- picking several ----

    pub fn selecting_titles(&self) -> bool {
        self.lib_selection.as_ref().is_some_and(|s| !s.is_empty())
    }

    pub fn title_selected(&self, id: i64) -> bool {
        self.lib_selection.as_ref().is_some_and(|s| s.contains(&id))
    }

    pub fn selected_titles_count(&self) -> usize {
        self.lib_selection.as_ref().map_or(0, |s| s.len())
    }

    pub fn selected_title_ids(&self) -> Vec<i64> {
        self.lib_selection.as_ref().map(|s| s.iter().copied().collect()).unwrap_or_default()
    }

    pub fn selected_title_label(&self) -> String {
        self.tr("{n} selected").replace("{n}", &self.selected_titles_count().to_string())
    }

    pub fn clear_title_selection(&mut self) {
        self.lib_selection = None;
    }

    fn toggle_title(&mut self, id: i64) {
        let sel = self.lib_selection.get_or_insert_with(Default::default);
        if !sel.remove(&id) {
            sel.insert(id);
        }
        if sel.is_empty() {
            self.lib_selection = None;
        }
    }

    pub fn select_all_titles(&mut self) {
        let ids: BTreeSet<i64> = self.visible_library_shared().iter().map(|m| m.id).collect();
        if !ids.is_empty() {
                self.lib_selection = Some(ids);
        }
    }

    /// The tick on a cover: 24 round, 8 in from the top right corner.
    pub fn title_tick_rect(&self, cover: Rect) -> Rect {
        let (s, m) = (gp::TICK_DP * self.density, 8.0 * self.density);
        Rect::new(cover.x + cover.w - m - s, cover.y + m, s, s)
    }

    /// The tray's five actions.
    pub fn tray_actions(&self) -> [TrayAct; 5] {
        [TrayAct::Category, TrayAct::Private, TrayAct::MarkRead, TrayAct::Download, TrayAct::Remove]
    }

    /// The tray is on the screen while covers are picked.
    pub fn library_tray_drawn(&self) -> bool {
        self.library_flow() && self.selecting_titles()
    }

    /// How far the picking tray has taken over from the tab bar, 0..1 (1 and 0 at once in Classic
    /// and with Frosted glass off).
    pub fn tray_morph(&self) -> f32 {
        if self.animate_ui() && self.settings.frosted_glass { self.motion.pick.x.clamp(0.0, 1.0) } else if self.tray_on() { 1.0 } else { 0.0 }
    }

    /// How far the picking header has taken over from the ordinary one, 0..1.
    pub fn pick_header_morph(&self) -> f32 {
        self.tray_morph()
    }

    /// Covers or chapters are being picked.
    pub fn tray_on(&self) -> bool {
        self.library_tray_drawn() || self.title_tray_on()
    }

    /// The tray is the tab bar's place with five equal items.
    pub fn tray_item_rects(&self) -> [Rect; 5] {
        let bar = self.full_bar_rect();
        let d = self.density;
        [0, 1, 2, 3, 4].map(|i| gp::bar_item(bar, i, 5, d))
    }

    /// A tap while picking. True when it was the tray's or a cover's (the page takes no other).
    pub(crate) fn title_selection_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let bar = self.full_bar_rect();
        if self.library_tray_drawn() && bar.contains(x, y) {
            let i = gp::bar_column_at(bar, x, 5, self.density);
            self.run_tray(self.tray_actions()[i], db);
            return true;
        }
        if let Some(i) = self.library_cover_at(x, y) {
            if let Some(id) = self.visible_library_shared().get(i).map(|m| m.id) {
                self.toggle_title(id);
            }
            return true;
        }
        false
    }

    /// Closes the hold menu.
    pub(crate) fn close_cover_menu(&mut self) {
        self.cover_menu = None;
    }

    /// Asks before these titles leave the library: Cancel and a red Remove. The held cover's
    /// menu gives way to the question.
    fn ask_remove_titles(&mut self, titles: &[MangaItem], picked: bool) {
        let ids: Vec<i64> = titles.iter().map(|m| m.id).collect();
        let (title, text) = match titles {
            [one] if !picked => (self.tr("Remove from library?").to_string(), one.title.clone()),
            _ => (format!("Remove {}?", titles_label(titles.len())), String::new()),
        };
        self.ask_wipe(title, text, self.tr("Remove"), ui_history::Confirm::RemoveTitles { ids, picked });
    }

    fn picked_titles(&self) -> Vec<MangaItem> {
        self.library.iter().filter(|m| self.title_selected(m.id)).cloned().collect()
    }

    fn run_tray(&mut self, act: TrayAct, db: &MangaDb) {
        let picked = self.picked_titles();
        if picked.is_empty() {
            return;
        }
        match act {
            TrayAct::Category => self.open_category_list(MenuFor::Picked, self.tray_item_rects()[0], false),
            TrayAct::Private => {
                let ids: Vec<i64> = picked.iter().map(|m| m.id).collect();
                if self.private_unlocked {
                    self.move_titles_private(&ids, true, db);
                } else {
                    self.request_private_unlock(PendingPrivateAction::MoveTitlesPrivate { ids, to_private: true });
                }
            }
            TrayAct::MarkRead => {
                self.mark_titles_read(&picked, db);
            }
            TrayAct::Download => {
                self.download_titles_unread(&picked, db);
            }
            TrayAct::Remove => {
                self.ask_remove_titles(&picked, true);
            }
        }
    }

    // ---- what the actions do to titles ----

    pub(crate) fn mark_titles_read(&mut self, titles: &[MangaItem], db: &MangaDb) {
        for m in titles {
            let ids: Vec<i64> = db.list_chapters(m.id).unwrap_or_default().iter().map(|c| c.id).collect();
            let _ = db.set_chapters_read(&ids, true);
        }
        let marks: Vec<(i64, Vec<f32>)> = if self.tracking_on() { titles.iter().map(|m| (m.id, Self::tracking_numbers_of(db, m.id, None))).collect() } else { Vec::new() };
        self.tracking_marked(&marks, 0, db);
        self.reload_library(db);
        let anime = self.kind() == 1;
        let titles = self.titles_label_tr(titles.len());
        let tpl = if anime { self.tr("Marked {titles} as watched") } else { self.tr("Marked {titles} as read") };
        self.toast(crate::i18n::interpolate(tpl, &[("titles", &titles)]));
        self.maybe_auto_sync(db);
    }

    /// Asks the host for the unread chapters of one title. Returns how many.
    fn queue_unread_downloads_of(&mut self, m: &MangaItem, db: &MangaDb) -> usize {
        if m.source_id == LOCAL_SOURCE_ID || !self.has_installed_source(m.source_id) {
            return 0;
        }
        let chs = db.list_chapters(m.id).unwrap_or_default();
        let chs = if self.settings.dedup_chapters { deduplicate_chapters(&chs) } else { chs };
        let mut n = 0;
        for ch in chs.into_iter().rev() {
            if ch.id <= 0 || ch.read || !ch.downloaded_path.is_empty() || self.downloading_chapters.contains_key(&ch.id) {
                continue;
            }
            self.downloading_chapters.insert(ch.id, (0, 0));
            self.track_download(m, &ch);
            let cmd = if m.kind == 1 {
                self.episode_download_cmd(m.source_id, m.id, &ch)
            } else {
                AppCmd::DownloadChapter { source_id: m.source_id, manga_id: m.id, chapter_id: ch.id, chapter_url: ch.url, chapter_name: ch.name }
            };
            self.cmds.push(cmd);
            n += 1;
        }
        n
    }

    pub(crate) fn download_titles_unread(&mut self, titles: &[MangaItem], db: &MangaDb) {
        let n: usize = titles.iter().map(|m| self.queue_unread_downloads_of(m, db)).sum();
        let anime = self.kind() == 1;
        self.toast(match (anime, n) {
            (true, 0) => self.tr("No unread episodes to download").into(),
            (false, 0) => self.tr("No unread chapters to download").into(),
            (true, 1) => self.tr("Downloading 1 unread episode").into(),
            (false, 1) => self.tr("Downloading 1 unread chapter").into(),
            (true, n) => crate::i18n::interpolate(self.tr("Downloading {n} unread episodes"), &[("n", &n.to_string())]),
            (false, n) => crate::i18n::interpolate(self.tr("Downloading {n} unread chapters"), &[("n", &n.to_string())]),
        });
    }

    pub(crate) fn remove_titles(&mut self, titles: &[MangaItem], db: &MangaDb) {
        for m in titles {
            let _ = db.set_in_library(m.id, false, 0);
        }
        self.reload_library(db);
        self.private_count = db.count_private_library(self.kind());
        let titles = self.titles_label_tr(titles.len());
        self.toast(crate::i18n::interpolate(self.tr("Took {titles} out of your library"), &[("titles", &titles)]));
        self.maybe_auto_sync(db);
    }

    fn move_titles_to(&mut self, titles: &[MangaItem], category: i64, db: &MangaDb) {
        for m in titles {
            let _ = db.set_manga_category(m.id, category);
        }
        self.reload_library(db);
        let name = if category == 0 { self.tr("Default").to_string() } else { self.categories.iter().find(|c| c.id == category).map(|c| c.name.clone()).unwrap_or_default() };
        let titles = self.titles_label_tr(titles.len());
        self.toast(crate::i18n::interpolate(self.tr("Moved {titles} to {name}"), &[("titles", &titles), ("name", &name)]));
        self.maybe_auto_sync(db);
    }

    pub(crate) fn move_titles_private(&mut self, ids: &[i64], to_private: bool, db: &MangaDb) {
        let mut moved = 0usize;
        for &id in ids {
            if db.set_manga_private(id, true, to_private).is_ok() {
                moved += 1;
            }
        }
        if moved == 0 {
            return;
        }
        self.reload_library(db);
        if self.private_unlocked {
            self.reload_private_library(db);
        }
        self.private_count = db.count_private_library(self.kind());
        self.reload_history(db, self.kind());
        self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
        self.updates_generation += 1;
        self.clear_title_selection();
        self.refresh_secure_screen();
        self.maybe_auto_sync(db);
        let titles = self.titles_label_tr(moved);
        let tpl = if to_private {
            self.tr("Moved {titles} to Private Library")
        } else {
            self.tr("Moved {titles} to Library")
        };
        self.toast(crate::i18n::interpolate(tpl, &[("titles", &titles)]));
    }

    // ---- press and hold ----

    /// A finger is resting on a cover and may become a hold.
    pub(crate) fn library_hold_pending(&self) -> bool {
        self.touch.active
            && !self.touch.moved
            && !self.touch.long_fired
            && self.cover_menu.is_none()
            && self.library_flow()
            && !self.private_chip
            && self.library_cover_at(self.touch.start_x, self.touch.start_y).is_some()
    }

    /// The hold is long enough: a cover opens its menu, or (while picking) is picked or not.
    pub(crate) fn library_hold(&mut self) {
        let Some(i) = self.library_cover_at(self.touch.start_x, self.touch.start_y) else { return };
        let Some(m) = self.visible_library_shared().get(i).cloned() else { return };
        self.cmds.push(AppCmd::Haptic);
        if self.selecting_titles() {
            self.toggle_title(m.id);
            return;
        }
        let from = self.library_lift_rect(i);
        self.open_cover_menu(m, from);
    }

    pub(crate) fn open_cover_menu(&mut self, m: MangaItem, from: Rect) {
        let mut menu = CoverMenu { target: MenuFor::Title(m), from, categories: false, on_page: false, entries: Vec::new(), layout: CoverMenuLayout::default() };
        self.fill_menu(&mut menu);
        self.cover_menu = Some(menu);
    }

    /// The category list for one title, opened from its page.
    /// `from` is the control that offered it (the title page's More button).
    pub(crate) fn open_category_list_for(&mut self, m: MangaItem, from: Rect) {
        self.open_category_list(MenuFor::Title(m), from, self.pop_glass());
    }

    fn open_category_list(&mut self, target: MenuFor, from: Rect, on_page: bool) {
        let mut menu = CoverMenu { target, from, categories: true, on_page, entries: Vec::new(), layout: CoverMenuLayout::default() };
        self.fill_menu(&mut menu);
        self.cover_menu = Some(menu);
    }

    /// Builds a menu's lines and where they go.
    pub(crate) fn fill_menu(&self, menu: &mut CoverMenu) {
        let d = self.density;
        let anime = self.kind() == 1;
        let item = |label: &str, act: CoverAct| CoverMenuItem { label: label.to_string(), act, danger: false, rule_before: false, tick: false };
        menu.entries = if menu.categories {
            let now = match &menu.target {
                MenuFor::Title(m) => Some(m.category_id),
                MenuFor::Picked | MenuFor::Extension(_) | MenuFor::SiteError { .. } | MenuFor::Addon(_) | MenuFor::Category(_) => None,
            };
            let mut v = vec![CoverMenuItem { tick: now == Some(0), ..item("Default", CoverAct::Category(0)) }];
            for c in &self.categories {
                v.push(CoverMenuItem { tick: now == Some(c.id), ..item(&c.name, CoverAct::Category(c.id)) });
            }
            v
        } else if let MenuFor::SiteError { has_site, has_titles, details_open } = &menu.target {
            let mut v = Vec::new();
            if self.active_source_configurable() {
                v.push(item("Settings", CoverAct::Settings));
            }
            if *has_titles {
                let count = self.active_source.as_ref().map_or(0, |src| self.library.iter().filter(|m| m.source_id == src.id).count());
                v.push(item(&format!("Switch source ({count})"), CoverAct::SwitchSource));
            }
            if *has_site {
                v.push(item("Open in browser", CoverAct::OpenBrowser));
            }
            if self.browse_error.is_some() {
                v.push(item(if *details_open { "Hide technical details" } else { "Technical details" }, CoverAct::TechDetails));
            }
            v
        } else if let MenuFor::Addon(owner) = &menu.target {
            self.addon_menu_items(*owner)
        } else if let MenuFor::Category(_) = &menu.target {
            vec![item("Rename", CoverAct::RenameCategory), CoverMenuItem { danger: true, rule_before: true, ..item("Delete", CoverAct::DeleteCategory) }]
        } else if let MenuFor::Extension(ext) = &menu.target {
            // Open is the row's own button, except while that button says Update.
            let update = ext.has_update();
            let has_settings = self.extension_settings_source(ext).is_some();
            let mut v = Vec::new();
            if update {
                v.push(item("Open", CoverAct::Open));
            }
            if has_settings {
                v.push(item("Settings", CoverAct::Settings));
            }
            v.push(CoverMenuItem { danger: true, rule_before: !v.is_empty(), ..item("Remove", CoverAct::Remove) });
            v
        } else {
            vec![
                item("Open", CoverAct::Open),
                item("Select", CoverAct::Select),
                item(if anime { "Mark as watched" } else { "Mark as read" }, CoverAct::MarkRead),
                item(if anime { "Download unwatched" } else { "Download unread" }, CoverAct::DownloadUnread),
                item("Move to category", CoverAct::MoveToCategory),
                item("Switch source", CoverAct::SwitchSource),
                CoverMenuItem { danger: true, rule_before: true, ..item("Remove from library", CoverAct::Remove) },
            ]
        };
        let rules = menu.entries.iter().filter(|e| e.rule_before).count();
        let n = menu.entries.len();
        let w = (MENU_W_DP * d).min(self.width - 48.0 * d);
        let h = gp::menu(0.0, 0.0, w, n, rules, d).h;
        let (top_min, bottom_max) = (self.top_ins + 16.0 * d, self.height - self.bot_ins - 16.0 * d);
        let mut layout = CoverMenuLayout::default();
        match &menu.target {
            MenuFor::SiteError { .. } => {
                // From the source toolbar or failure page: the list hangs from the action,
                // right edge on theirs, wide enough for "Open in browser" / "Hide technical details" with icons.
                let w = (228.0 * d).min(self.width - 48.0 * d);
                let h = gp::menu(0.0, 0.0, w, n, rules, d).h;
                let x_lo = (self.content_left() + 8.0 * d).max(gp::SIDE_DP * d);
                layout.menu = self.place_menu(menu.from, menu.from.x + menu.from.w - w, x_lo, w, h);
                layout.menu = gp::menu(layout.menu.x, layout.menu.y, w, n, rules, d);
            }
            MenuFor::Addon(_) => {
                // From an Add-ons card: the same list as an extension row's, from the three dots.
                let w = (EXT_MENU_W_DP * d).min(self.width - 48.0 * d);
                let h = gp::menu(0.0, 0.0, w, n, rules, d).h;
                let x_lo = (self.content_left() + 8.0 * d).max(gp::SIDE_DP * d);
                let right = self.addon_menu_right(menu.from);
                layout.menu = self.place_menu(menu.from, right - w, x_lo, w, h);
                layout.menu = gp::menu(layout.menu.x, layout.menu.y, w, n, rules, d);
            }
            MenuFor::Extension(_) => {
                // From an extension row: the list grows from the three dots, as wide as its
                // longest line needs, its right edge in line with the row's right inset, below
                // the dots (above when there is no room below).
                let w = (EXT_MENU_W_DP * d).min(self.width - 48.0 * d);
                let h = gp::menu(0.0, 0.0, w, n, rules, d).h;
                let x_lo = (self.content_left() + 8.0 * d).max(gp::SIDE_DP * d);
                let right = self.ext_menu_right(menu.from);
                layout.menu = self.place_menu(menu.from, right - w, x_lo, w, h);
                layout.menu = gp::menu(layout.menu.x, layout.menu.y, w, n, rules, d);
            }
            MenuFor::Category(_) => {
                // From a category row's three dots: the list hangs from them, its right edge a
                // little beyond theirs (the row's inset), below them or above when there is no room.
                let w = (EXT_MENU_W_DP * d).min(self.width - 48.0 * d);
                let h = gp::menu(0.0, 0.0, w, n, rules, d).h;
                let x_lo = (self.content_left() + 8.0 * d).max(gp::SIDE_DP * d);
                let right = menu.from.x + menu.from.w + 8.0 * d;
                layout.menu = self.place_menu(menu.from, right - w, x_lo, w, h);
                layout.menu = gp::menu(layout.menu.x, layout.menu.y, w, n, rules, d);
            }
            MenuFor::Title(_) if menu.on_page => {
                // From a title's page: the list hangs from the control that offered it.
                let side = gp::SIDE_DP * d;
                let x_lo = (self.content_left() + 8.0 * d).max(side);
                layout.menu = self.place_menu(menu.from, menu.from.x + menu.from.w - w, x_lo, w, h);
                layout.menu = gp::menu(layout.menu.x, layout.menu.y, w, n, rules, d);
            }
            MenuFor::Title(_) if self.pop_glass() => {
                // The glass menu: the cover lifts to 150 wide with its name under it, the menu
                // below, or above when there is no room below; everything inside the side
                // margins, under the header and over the tab bar.
                let side = gp::SIDE_DP * d;
                let (name_gap, name_h, gap) = (8.0 * d, 22.0 * d, 12.0 * d);
                let nb = name_gap + name_h;
                let top_lim = self.header_bottom() + 8.0 * d;
                let bot_lim = if self.floating_bar() { self.bottom_bar_top() } else { self.height - self.bot_ins } - 8.0 * d;
                // The cover lifts to 150 wide; on a short screen it lifts a little less so the
                // cover, its name and the menu still fit between the header and the tab bar (never
                // smaller than it was in the grid).
                let lw = (LIFT_W_DP * d).max(menu.from.w);
                let room = (bot_lim - top_lim - nb - gap - h).max(0.0);
                let lw = if room < lw * 1.5 { (room / 1.5).max(menu.from.w).min(lw) } else { lw };
                let lh = lw * 1.5;
                let want = menu.from.y + (menu.from.h - lh) * 0.5;
                let block = lh + nb + gap + h;
                let x_lo = (self.content_left() + 8.0 * d).max(side);
                let x_hi = (self.width - side - lw).max(x_lo);
                let x = (menu.from.x + (menu.from.w - lw) * 0.5).clamp(x_lo, x_hi);
                if bot_lim - top_lim < block {
                    // Too short to stack the cover, its name and the menu: the menu goes beside
                    // the cover, on the side with room (right first).
                    let top = want.clamp(top_lim, (bot_lim - lh - nb).max(top_lim));
                    let right = x + lw + gap + w <= self.width - side;
                    let mx = if right { x + lw + gap } else { (x - gap - w).max(side) };
                    let my = top.clamp(top_lim, (bot_lim - h).max(top_lim));
                    layout.cover = Rect::new(x, top, lw, lh);
                    layout.name = Rect::new(x, top + lh + name_gap, lw, name_h);
                    layout.menu = gp::menu(mx, my, w, n, rules, d);
                    layout.menu_beside = Some(right);
                } else {
                    let below_fits = want >= top_lim && want + block <= bot_lim;
                    let above_top = want.min(bot_lim - lh - nb);
                    let above_fits = above_top - gap - h >= top_lim;
                    let (top, above) = if below_fits {
                        (want, false)
                    } else if above_fits {
                        (above_top, true)
                    } else {
                        (want.clamp(top_lim, (bot_lim - block).max(top_lim)), false)
                    };
                    layout.cover = Rect::new(x, top, lw, lh);
                    layout.name = Rect::new(x, top + lh + name_gap, lw, name_h);
                    let mx = x.clamp(x_lo, (self.width - side - w).max(x_lo));
                    let my = if above { top - gap - h } else { top + lh + nb + gap };
                    layout.menu = gp::menu(mx, my, w, n, rules, d);
                    layout.menu_above = above;
                }
            }
            MenuFor::Title(_) => {
                // The held cover lifts to 150 wide with its name under it, the menu under that.
                let lw = (LIFT_W_DP * d).max(menu.from.w);
                let lh = lw * 1.5;
                let (name_gap, name_h, gap) = (8.0 * d, 22.0 * d, 16.0 * d);
                let block = lh + name_gap + name_h + gap + h;
                let want = menu.from.y + (menu.from.h - lh) * 0.5;
                let top = want.min(bottom_max - block).max(top_min);
                let x = (menu.from.x + (menu.from.w - lw) * 0.5).clamp(24.0 * d, (self.width - 24.0 * d - lw).max(24.0 * d));
                layout.cover = Rect::new(x, top, lw, lh);
                layout.name = Rect::new(x, top + lh + name_gap, lw.max(w), name_h);
                let mx = x.clamp(16.0 * d, (self.width - 16.0 * d - w).max(16.0 * d));
                layout.menu = gp::menu(mx, top + lh + name_gap + name_h + gap, w, n, rules, d);
            }
            MenuFor::Extension(_) | MenuFor::SiteError { .. } => {}
            MenuFor::Addon(_) | MenuFor::Category(_) => {}
            MenuFor::Picked => {
                let bar = self.full_bar_rect();
                layout.menu = gp::menu((self.width - w) * 0.5, (bar.y - 12.0 * d - h).max(top_min), w, n, rules, d);
            }
        }
        let mut before = 0;
        for (i, e) in menu.entries.iter().enumerate() {
            if e.rule_before {
                before += 1;
            }
            layout.items.push((gp::menu_item(layout.menu, i, before, d), e.act));
        }
        menu.layout = layout;
    }

    pub fn cover_menu_items(&self) -> Vec<CoverMenuItem> {
        self.cover_menu.as_ref().map(|m| m.entries.clone()).unwrap_or_default()
    }

    pub fn cover_menu_layout(&self) -> Option<&CoverMenuLayout> {
        self.cover_menu.as_ref().map(|m| &m.layout)
    }

    /// A tap while a menu is open: a line does its thing, anywhere else closes it.
    pub(crate) fn cover_menu_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some(menu) = self.cover_menu.clone() else { return };
        let hit = menu.layout.items.iter().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a);
        let Some(act) = hit else {
            // An empty part of the menu does nothing; outside it closes it.
            if menu.layout.menu.contains(x, y) {
                return;
            }
            self.close_cover_menu();
            return;
        };
        let titles = match &menu.target {
            MenuFor::Title(m) => vec![m.clone()],
            MenuFor::Picked => self.picked_titles(),
            MenuFor::Extension(_) | MenuFor::SiteError { .. } | MenuFor::Addon(_) | MenuFor::Category(_) => Vec::new(),
        };
        if let MenuFor::SiteError { .. } = &menu.target {
            self.close_cover_menu();
            self.site_error_act(act);
            return;
        }
        if let MenuFor::Addon(owner) = &menu.target {
            self.close_cover_menu();
            self.addon_menu_act(*owner, act, db);
            return;
        }
        if let MenuFor::Category(id) = &menu.target {
            self.close_cover_menu();
            self.category_menu_act(*id, act);
            return;
        }
        if let MenuFor::Extension(ext) = &menu.target {
            self.close_cover_menu();
            match act {
                CoverAct::Open => self.tap_open_extension(ext.clone()),
                CoverAct::Settings => self.tap_extension_settings(ext),
                CoverAct::Remove => self.ask_remove_extension(ext),
                _ => {}
            }
            return;
        }
        match act {
            CoverAct::Open => {
                self.close_cover_menu();
                if let Some(m) = titles.into_iter().next() {
                    self.open_manga_detail(m, db);
                }
            }
            CoverAct::Select => {
                self.close_cover_menu();
                if let Some(m) = titles.first() {
                    self.lib_selection = Some(BTreeSet::from([m.id]));
                }
            }
            CoverAct::MarkRead => {
                self.close_cover_menu();
                self.mark_titles_read(&titles, db);
            }
            CoverAct::DownloadUnread => {
                self.close_cover_menu();
                self.download_titles_unread(&titles, db);
            }
            CoverAct::SwitchSource => {
                self.close_cover_menu();
                if let Some(m) = titles.into_iter().next() {
                    self.start_migrate_for_manga(m);
                }
            }
            CoverAct::MoveToCategory => {
                let mut next = CoverMenu { categories: true, ..menu };
                self.fill_menu(&mut next);
                self.cover_menu = Some(next);
            }
            CoverAct::Category(id) => {
                self.close_cover_menu();
                self.move_titles_to(&titles, id, db);
            }
            CoverAct::Settings | CoverAct::OpenBrowser | CoverAct::TechDetails | CoverAct::AddonDo(_) | CoverAct::AddonUseBuiltin | CoverAct::RenameCategory | CoverAct::DeleteCategory => self.close_cover_menu(),
            CoverAct::Remove => {
                self.close_cover_menu();
                self.ask_remove_titles(&titles, false);
            }
        }
    }

    // ---- taps on the Library's body ----

    /// A tap on the phone Library under its header. The pieces are looked at in the order the
    /// page lays them out.
    pub(crate) fn library_flow_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some(f) = self.library_flow_layout() else { return };
        let picking = self.selecting_titles();
        if !picking {
            if let Some(sw) = f.switch.filter(|r| self.media_switch_tappable() && r.contains(x, y)) {
                let kinds = self.available_media_kinds();
                let idx = (((x - sw.x) / sw.w.max(1.0) * kinds.len() as f32).floor().max(0.0) as usize).min(kinds.len() - 1);
                let kind = kinds[idx];
                if kind != self.media_kind() {
                    self.set_media_kind(kind, db);
                }
                return;
            }
        }
        if let Some(chips) = f.chips.filter(|r| y >= r.y - 6.0 * self.density && y < r.y + r.h + 6.0 * self.density) {
            self.tap_category_chip(x, y, chips.y - 6.0 * self.density);
            return;
        }
        // What has gone up under the pinned block takes no taps.
        if self.top_pinned() && y < f.pin_bottom {
            return;
        }
        if !picking {
            for (note, r) in f.notes.iter().flatten() {
                if self.library_note_action_rect(*r).contains(x, y) {
                    self.run_note(*note, db);
                    return;
                }
            }
            if f.continue_card.is_some_and(|r| r.contains(x, y)) {
                self.tap_continue_card(x, y, db);
                return;
            }
        }
        if self.lib_titles().is_empty() {
            if let Some(e) = self.empty_library_layout() {
                self.empty_library_tap(e, x, y, db);
            }
            return;
        }
        if self.visible_library_count() == 0 {
            self.filtered_empty_tap(x, y, db);
            return;
        }
        if let Some(i) = self.library_cover_at(x, y) {
            if let Some(m) = self.visible_library_shared().get(i).cloned() {
                if picking {
                    self.toggle_title(m.id);
                } else {
                    self.open_manga_detail(m, db);
                }
            }
        }
    }

    /// The empty page's two buttons.
    pub(super) fn empty_library_tap(&mut self, e: EmptyLayout, x: f32, y: f32, db: &MangaDb) {
        if self.library_import_button(&e).is_some_and(|b| b.contains(x, y)) {
            self.cmds.push(AppCmd::PickLocalFolder);
            return;
        }
        if self.private_view() {
            // The private page's one button.
            if e.open.contains(x, y) {
                self.cmds.push(AppCmd::PickBackupToRestore { preset_private: true });
            }
            return;
        }
        if e.open.contains(x, y) {
            self.browse_subtab = BrowseSubTab::Sources;
            self.open_main_tab_fresh(MainTab::Browse, db);
        } else if e.second.contains(x, y) {
            if let Some((other, _)) = self.other_library_kind() {
                self.set_media_kind(other, db);
            } else {
                self.cmds.push(AppCmd::PickBackupToRestore { preset_private: false });
            }
        }
    }

    /// The "Show all" button when filters or the search hide every title.
    pub(crate) fn filtered_empty_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some(p) = self.library_filtered_empty_page() else { return };
        if p.layout.open.contains(x, y) {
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
    }

    // ---- the chips ----

    /// How many chips come before Private: All, Default and the categories when the row of
    /// categories is on, else only All (a row kept for the Private chip alone).
    fn plain_chip_count(&self) -> usize {
        if self.settings.show_category_tabs && !self.categories.is_empty() {
            self.categories.len() + 2
        } else {
            1
        }
    }

    /// Whether the Library chip row includes the Private chip: whenever a vault password exists
    /// OR synced private titles already exist in the database waiting for a password to be set.
    pub fn show_private_chip(&self) -> bool {
        self.private_vault_exists || self.private_count > 0
    }

    /// How many chips the row has: the Private chip is the last, once a password or synced private titles exist.
    pub fn chip_count(&self) -> usize {
        self.plain_chip_count() + usize::from(self.show_private_chip())
    }

    /// What chip `i` stands for.
    pub fn chip_kind(&self, i: usize) -> Option<LibChip> {
        let plain = self.plain_chip_count();
        if i >= plain {
            return (i == plain && self.show_private_chip()).then_some(LibChip::Private);
        }
        Some(match i {
            0 => LibChip::All,
            1 => LibChip::Default,
            _ => LibChip::Category(self.categories.get(i - 2)?.id),
        })
    }

    /// The word on chip `i` (`None` past the last chip).
    pub fn chip_name(&self, i: usize) -> Option<&str> {
        Some(match self.chip_kind(i)? {
            LibChip::All => "All",
            LibChip::Default => "Default",
            LibChip::Category(id) => self.categories.iter().find(|c| c.id == id)?.name.as_str(),
            LibChip::Private => "Private",
        })
    }

    /// True when chip `i` is the chosen one.
    pub fn chip_chosen(&self, i: usize) -> bool {
        match self.chip_kind(i) {
            Some(LibChip::Private) => self.private_chip,
            Some(LibChip::All) => !self.private_chip && self.active_category.is_none(),
            Some(LibChip::Default) => !self.private_chip && self.active_category == Some(0),
            Some(LibChip::Category(id)) => !self.private_chip && self.active_category == Some(id),
            None => false,
        }
    }

    /// The chosen chip's place in the row.
    pub fn chosen_chip_index(&self) -> usize {
        (0..self.chip_count()).find(|&i| self.chip_chosen(i)).unwrap_or(0)
    }

    /// Chooses chip `i`. Private asks for the password first (the earlier chip stays chosen
    /// until it is given); any other chip drops the Private view, and the search with it.
    pub fn choose_chip(&mut self, i: usize) {
        let Some(chip) = self.chip_kind(i) else { return };
        if chip == LibChip::Private {
            if self.private_unlocked {
                self.enter_private_chip();
            } else {
                self.request_private_unlock(PendingPrivateAction::ChoosePrivateChip);
            }
            return;
        }
        if self.private_chip {
            self.leave_private_chip();
        }
        self.active_category = match chip {
            LibChip::All => None,
            LibChip::Default => Some(0),
            LibChip::Category(id) => Some(id),
            LibChip::Private => return,
        };
        self.scroll_y = 0.0;
    }

    /// Slides the row of chips so the chosen one is fully in view, from where the last frame
    /// put the chips. Done at once (not left to the next frame's drawing) so a choice made while
    /// nothing else moves, such as after the password, is drawn in its place.
    fn reveal_chosen_chip(&mut self) {
        if !self.modern() {
            return;
        }
        let d = self.density;
        let cw = self.content_width() - self.continue_reserve();
        if let Some(&(l, w)) = self.cat_chip_spans.get(self.chosen_chip_index()) {
            self.cat_scroll = ui_parts::reveal_scroll(self.cat_scroll, cw, l, l + w, 16.0 * d, (self.cat_total_w - cw).max(0.0));
        }
    }

    /// The Private chip becomes the chosen one (the private library is unlocked). What was
    /// typed in the Library's search belongs to the chip it was typed on, so it goes.
    pub(crate) fn enter_private_chip(&mut self) {
        if !self.private_unlocked || !self.private_vault_exists {
            return;
        }
        self.library_query.clear();
        self.close_inline_search();
        self.private_chip = true;
        self.scroll_y = 0.0;
        self.reveal_chosen_chip();
    }

    /// Back from the Private chip to another one: its titles and what was typed leave the page.
    fn leave_private_chip(&mut self) {
        self.private_chip = false;
        self.library_query.clear();
        self.close_inline_search();
    }

    /// A tap on one of the chips.
    fn tap_category_chip(&mut self, x: f32, y: f32, strip_top: f32) {
        let idx = if self.cat_tab_hits.is_empty() {
            let strip = self.category_strip();
            let idx = strip.first + ((x - strip.left).max(0.0) / strip.tab_w).floor() as usize;
            if idx >= strip.first + strip.shown {
                return;
            }
            idx
        } else {
            let band = Rect::new(0.0, strip_top, self.width, 48.0 * self.density);
            match self.cat_tab_hits.iter().position(|r| r.w > 0.0 && x >= r.x && x < r.x + r.w && band.contains(x, y)) {
                Some(i) => i,
                None => return,
            }
        };
        self.choose_chip(idx);
        self.track_bar_scroll();
    }

    // ---- the header while picking ----

    /// A tap on the header while picking: Close or Select all. True when it was either.
    pub(crate) fn title_selection_header_tap(&mut self, x: f32, y: f32) -> bool {
        let h = self.header_rects();
        if h.lead.is_some_and(|l| l.contains(x, y)) {
            self.clear_title_selection();
            return true;
        }
        if h.boxes[0].contains(x, y) {
            self.select_all_titles();
            return true;
        }
        false
    }
}
