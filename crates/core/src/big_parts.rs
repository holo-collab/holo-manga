//! Big-screen mode: every size and colour in one place. Lengths are in pixels for a window
//! `w` by `h`; they grow with the height (`s = h / 800`, at least 0.5) and the numbers come
//! from the chosen mockup at 1280 by 800.

use manga_draw::Rect;

pub const ACCENT: u32 = 0x33B5E5;
pub const BG: u32 = 0x000000;
pub const LINE: u32 = 0x333333;
pub const TILE_LINE: u32 = 0x444444;
pub const TEXT: u32 = 0xFFFFFF;
pub const TEXT_SOFT: u32 = 0xDDDDDD;
pub const GREY: u32 = 0x9A9A9A;
pub const TAB_OFF: u32 = 0x8D8D8D;
pub const SHOULDER_LINE: u32 = 0x777777;
pub const HINT_RING: u32 = 0xBBBBBB;
pub const KIND_LINE: u32 = 0x888888;
pub const BAR_BACK: u32 = 0x222222;
pub const BUTTON_LINE: u32 = 0x666666;
/// How much of the page the side menu's dim keeps showing through: plain black at 60%.
pub const DIM_ALPHA: f32 = 0.6;

/// The size every length is multiplied by.
pub fn scale(h: f32) -> f32 {
    (h / 800.0).max(0.5)
}

/// A one-pixel line at scale `s`, never thinner than a pixel.
pub fn hairline(s: f32) -> f32 {
    (1.0 * s).round().max(1.0)
}

/// Every kind of text on a big-screen page, so each one has one size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BsText {
    Tab,
    Shoulder,
    Status,
    Hint,
    HintKey,
    CoverTitle,
    Badge,
    Section,
    RowTitle,
    RowSub,
    Mark,
    RowEnd,
    Name,
    Fact,
    Desc,
    Primary,
    PrimarySub,
    ListHead,
    ListCount,
    EpTitle,
    EpSub,
    EpEnd,
    MenuHead,
    MenuRow,
    Key,
    Field,
    Message,
    StateLine,
}

pub const ALL_TEXT: [BsText; 28] = [
    BsText::Tab,
    BsText::Shoulder,
    BsText::Status,
    BsText::Hint,
    BsText::HintKey,
    BsText::CoverTitle,
    BsText::Badge,
    BsText::Section,
    BsText::RowTitle,
    BsText::RowSub,
    BsText::Mark,
    BsText::RowEnd,
    BsText::Name,
    BsText::Fact,
    BsText::Desc,
    BsText::Primary,
    BsText::PrimarySub,
    BsText::ListHead,
    BsText::ListCount,
    BsText::EpTitle,
    BsText::EpSub,
    BsText::EpEnd,
    BsText::MenuHead,
    BsText::MenuRow,
    BsText::Key,
    BsText::Field,
    BsText::Message,
    BsText::StateLine,
];

impl BsText {
    /// The size in pixels at scale `s`.
    pub fn px(self, s: f32) -> f32 {
        let at_800 = match self {
            BsText::Tab => 26.0,
            BsText::Shoulder => 18.0,
            BsText::Status => 22.0,
            BsText::Hint => 22.0,
            BsText::HintKey => 20.0,
            BsText::CoverTitle => 22.0,
            BsText::Badge => 18.0,
            BsText::Section => 20.0,
            BsText::RowTitle => 24.0,
            BsText::RowSub => 20.0,
            BsText::Mark => 18.0,
            BsText::RowEnd => 22.0,
            BsText::Name => 36.0,
            BsText::Fact => 20.0,
            BsText::Desc => 22.0,
            BsText::Primary => 28.0,
            BsText::PrimarySub => 20.0,
            BsText::ListHead => 26.0,
            BsText::ListCount => 20.0,
            BsText::EpTitle => 24.0,
            BsText::EpSub => 20.0,
            BsText::EpEnd => 20.0,
            BsText::MenuHead => 28.0,
            BsText::MenuRow => 24.0,
            BsText::Key => 26.0,
            BsText::Field => 26.0,
            BsText::Message => 22.0,
            BsText::StateLine => 24.0,
        };
        at_800 * s
    }

    pub fn bold(self) -> bool {
        matches!(
            self,
            BsText::Shoulder
                | BsText::HintKey
                | BsText::Badge
                | BsText::Section
                | BsText::RowTitle
                | BsText::Mark
                | BsText::RowEnd
                | BsText::Name
                | BsText::Primary
                | BsText::ListHead
                | BsText::EpTitle
                | BsText::MenuHead
                | BsText::MenuRow
                | BsText::Key
                | BsText::StateLine
        )
    }

    /// Text that is read, not just glanced at: it must be at least 22 pixels at 800 high.
    pub fn body(self) -> bool {
        matches!(
            self,
            BsText::Hint
                | BsText::CoverTitle
                | BsText::Desc
                | BsText::RowTitle
                | BsText::EpTitle
                | BsText::MenuRow
                | BsText::Key
                | BsText::Field
                | BsText::Message
                | BsText::StateLine
                | BsText::Status
                | BsText::RowEnd
                | BsText::Tab
                | BsText::Primary
                | BsText::Name
                | BsText::ListHead
                | BsText::MenuHead
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopBarGeom {
    pub bar: Rect,
    /// The left shoulder mark; wide enough for its two letters, which are centred in it.
    pub lb: Rect,
    /// Where the first tab starts.
    pub tabs_x: f32,
    pub tab_gap: f32,
    pub underline_h: f32,
    /// The status icons end here.
    pub status_right: f32,
}

pub fn top_bar_geom(w: f32, h: f32) -> TopBarGeom {
    let s = scale(h);
    let bar = Rect::new(0.0, 0.0, w, 88.0 * s);
    let mark_h = 34.0 * s;
    let lb = Rect::new(48.0 * s, (bar.h - mark_h) / 2.0, (24.0 + 28.0) * s, mark_h);
    TopBarGeom { bar, lb, tabs_x: lb.x + lb.w + 16.0 * s, tab_gap: 40.0 * s, underline_h: 4.0 * s, status_right: w - 48.0 * s }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HintsGeom {
    pub strip: Rect,
    pub left: f32,
    pub ring: f32,
    pub inner_gap: f32,
    pub group_gap: f32,
}

pub fn hints_geom(w: f32, h: f32) -> HintsGeom {
    let s = scale(h);
    HintsGeom { strip: Rect::new(0.0, h - 64.0 * s, w, 64.0 * s), left: 48.0 * s, ring: 36.0 * s, inner_gap: 12.0 * s, group_gap: 44.0 * s }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridGeom {
    pub cols: usize,
    pub tile_w: f32,
    pub tile_h: f32,
    pub cover_h: f32,
    pub bar_h: f32,
    pub bar_h_two: f32,
    pub left: f32,
    pub top: f32,
    pub gap_x: f32,
    pub gap_y: f32,
    pub frame: f32,
    pub progress_h: f32,
}

impl GridGeom {
    /// Where tile `i` sits when the page is scrolled `scroll` pixels.
    pub fn tile_rect(&self, i: usize, scroll: f32) -> Rect {
        let (col, row) = (i % self.cols, i / self.cols);
        Rect::new(
            self.left + col as f32 * (self.tile_w + self.gap_x),
            self.top + row as f32 * (self.tile_h + self.gap_y) - scroll,
            self.tile_w,
            self.tile_h,
        )
    }

    /// The height of `n` tiles with the padding above and below them (0 for none).
    pub fn content_h(&self, n: usize) -> f32 {
        if n == 0 {
            return 0.0;
        }
        let rows = n.div_ceil(self.cols) as f32;
        2.0 * self.gap_x + rows * self.tile_h + (rows - 1.0) * self.gap_y
    }
}

pub fn grid_geom(w: f32, h: f32) -> GridGeom {
    let s = scale(h);
    let tile_w = 1084.0 / 6.0 * s;
    let gap_x = 20.0 * s;
    let side = 48.0 * s;
    // The small extra keeps six across at exactly 1280 wide from rounding down.
    let cols = (((w - 2.0 * side + gap_x) / (tile_w + gap_x) + 1e-3).floor() as usize).max(1);
    let used = cols as f32 * tile_w + (cols as f32 - 1.0) * gap_x;
    GridGeom {
        cols,
        tile_w,
        tile_h: 258.0 * s,
        cover_h: 216.0 * s,
        bar_h: 40.0 * s,
        bar_h_two: 62.0 * s,
        left: side.max((w - used) / 2.0),
        top: 88.0 * s + 20.0 * s,
        gap_x,
        gap_y: 22.0 * s,
        frame: 6.0 * s,
        progress_h: 6.0 * s,
    }
}

/// The black gap between a lit filled blue control and the blue frame round it (the mock's
/// Continue button): scaled with the screen's height.
pub fn filled_gap(h: f32) -> f32 {
    5.0 * scale(h)
}

/// Where the parts of an empty, loading or failed block sit in `area` (one line, the words
/// under it and, when asked, one button), for a window `h` high.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateGeom {
    /// The top of the line of words.
    pub top: f32,
    pub line_h: f32,
    pub sub_h: f32,
    pub gap: f32,
    pub button: Rect,
}

pub fn state_geom(area: Rect, h: f32, with_button: bool) -> StateGeom {
    let s = scale(h);
    let (lp, sp) = (BsText::StateLine.px(s), BsText::RowSub.px(s));
    let (lh, sh, gap, bh, bw) = (lp * 1.4, sp * 1.4, 8.0 * s, 64.0 * s, 320.0 * s);
    let total = lh + gap + sh + if with_button { 32.0 * s + bh } else { 0.0 };
    let top = area.y + (area.h - total) / 2.0;
    let cx = area.x + area.w / 2.0;
    StateGeom { top, line_h: lh, sub_h: sh, gap, button: Rect::new(cx - bw / 2.0, top + lh + gap + sh + 32.0 * s, bw, bh) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListGeom {
    pub left: f32,
    pub width: f32,
    pub top: f32,
    pub section_h: f32,
    pub row_h: f32,
    pub row_gap: f32,
    pub thumb: (f32, f32),
    pub inner_gap: f32,
    pub end_w: f32,
    /// Padding inside a row, left and right.
    pub pad_left: f32,
    pub pad_right: f32,
}

pub fn list_geom(w: f32, h: f32) -> ListGeom {
    let s = scale(h);
    ListGeom {
        left: 48.0 * s,
        width: w - 96.0 * s,
        top: 88.0 * s + 14.0 * s,
        section_h: 36.0 * s,
        row_h: 80.0 * s,
        row_gap: 12.0 * s,
        thumb: (48.0 * s, 64.0 * s),
        inner_gap: 20.0 * s,
        end_w: 90.0 * s,
        pad_left: 12.0 * s,
        pad_right: 20.0 * s,
    }
}

/// Geometry of the compact extension list on big-screen Browse: two columns of horizontal rows
/// when the window is wide enough, falling back to one column when narrower.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrowseListGeom {
    pub left: f32,
    pub total_w: f32,
    pub top: f32,
    pub section_h: f32,
    pub cols: usize,
    pub gap_x: f32,
    pub gap_y: f32,
    pub section_gap: f32,
    pub group_gap: f32,
    pub row_w: f32,
    pub row_h: f32,
    pub pad_x: f32,
    pub inner_gap: f32,
}

pub fn browse_list_geom(w: f32, h: f32) -> BrowseListGeom {
    let s = scale(h);
    let left = 48.0 * s;
    let total_w = w - 96.0 * s;
    let cols = if total_w >= 540.0 * s { 2 } else { 1 };
    let gap_x = 16.0 * s;
    let row_w = (total_w - (cols as f32 - 1.0) * gap_x) / cols as f32;
    BrowseListGeom {
        left,
        total_w,
        top: 88.0 * s + 14.0 * s,
        section_h: 36.0 * s,
        cols,
        gap_x,
        gap_y: 12.0 * s,
        section_gap: 14.0 * s,
        group_gap: 26.0 * s,
        row_w,
        row_h: 74.0 * s,
        pad_x: 18.0 * s,
        inner_gap: 12.0 * s,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleGeom {
    pub left_col: Rect,
    pub cover: Rect,
    pub name_x: f32,
    pub name_top: f32,
    pub facts_top: f32,
    pub desc_top: f32,
    pub primary: Rect,
    /// The top of the resume note under the big button (only when the page shows one).
    pub primary_sub_y: f32,
    pub library: Rect,
    pub list: Rect,
    pub list_head_h: f32,
    pub ep_h: f32,
    pub ep_gap: f32,
    pub ep_icon: f32,
    /// Inside an episode row: padding left and right, the gap between its parts, the progress line.
    pub ep_pad_left: f32,
    pub ep_pad_right: f32,
    pub ep_inner_gap: f32,
    pub ep_bar_h: f32,
    /// How wide the name may run beside the cover, and how high one line of each text is.
    pub name_w: f32,
    pub name_lh: f32,
    pub fact_lh: f32,
    pub desc_lh: f32,
    /// The lines of description the room allows now.
    pub desc_lines: usize,
    /// The height of the resume note under the big button; 0 when there is none.
    pub sub_h: f32,
}

/// The most lines of the description the page shows; the rest is behind Y.
pub const TITLE_DESC_LINES: usize = 3;
/// The most lines the name takes beside the cover.
pub const TITLE_NAME_LINES: usize = 2;

/// The title page. `name_lines` is 1 or 2; `desc_lines` is what the description would like
/// (at most `TITLE_DESC_LINES`, fewer when the column has no room: the page never overlaps).
/// Every gap in the left column is the corner gap, 16. The column runs from under the top bar
/// to the hints strip, and the highlight's frame (6, outside the button) is kept clear of both
/// its neighbours and the strip. `with_primary` is false for a title with no chapters yet.
pub fn title_geom(w: f32, h: f32, name_lines: usize, desc_lines: usize, with_primary: bool) -> TitleGeom {
    title_geom_with_note(w, h, name_lines, desc_lines, with_primary, false)
}

/// `with_note` adds the resume note's line under the big button, at the column's standard gaps;
/// without it nothing is reserved there.
pub fn title_geom_with_note(w: f32, h: f32, name_lines: usize, desc_lines: usize, with_primary: bool, with_note: bool) -> TitleGeom {
    let s = scale(h);
    let g = 16.0 * s;
    // A lit filled button's frame reaches this far outside it (the black ring and the frame).
    let frame = filled_gap(h) + 6.0 * s;
    let top = 88.0 * s + 28.0 * s;
    let left = 48.0 * s;
    let col_w = 440.0 * s;
    let cover = Rect::new(left, top, 180.0 * s, 252.0 * s);
    let name_lines = name_lines.clamp(1, TITLE_NAME_LINES) as f32;
    let (name_lh, fact_lh, desc_lh) = (BsText::Name.px(s) * 1.15, BsText::Fact.px(s) * 1.5, BsText::Desc.px(s) * 1.4);
    let name_h = name_lines * name_lh;
    let facts_top = top + name_h + 12.0 * s;
    let facts_h = 4.0 * fact_lh;
    // The cover and the name with its facts sit side by side; the taller one sets the height.
    let block_h = cover.h.max(name_h + 12.0 * s + facts_h);
    let strip_top = h - 64.0 * s;
    let (primary_h, library_h) = (76.0 * s, 56.0 * s);
    let sub_h = if with_primary && with_note { BsText::PrimarySub.px(s) * 1.4 } else { 0.0 };
    let desc_top = top + block_h + g;
    // Fewer lines of description until the last button and its frame clear the strip by a gap.
    let end_for = |lines: usize| {
        let mut y = desc_top + if lines > 0 { lines as f32 * desc_lh + g + frame } else { 0.0 };
        if with_primary {
            y += primary_h + (g + frame);
            if sub_h > 0.0 {
                y += sub_h + (g + frame);
            }
        }
        y + library_h
    };
    let mut lines = desc_lines.min(TITLE_DESC_LINES);
    while lines > 0 && end_for(lines) + frame + g > strip_top {
        lines -= 1;
    }
    let desc_h = lines as f32 * desc_lh;
    let mut y = desc_top + if lines > 0 { desc_h + g + frame } else { 0.0 };
    let primary = Rect::new(left, y, col_w, primary_h);
    let mut primary_sub_y = y;
    if with_primary {
        primary_sub_y = y + primary_h + g + frame;
        y = primary_sub_y;
        if sub_h > 0.0 {
            y += sub_h + g + frame;
        }
    }
    let library = Rect::new(left, y, col_w, library_h);
    let list_x = left + col_w + 40.0 * s;
    TitleGeom {
        left_col: Rect::new(left, top, col_w, (strip_top - top).max(0.0)),
        cover,
        name_x: left + cover.w + 24.0 * s,
        name_top: top,
        facts_top,
        desc_top,
        primary,
        primary_sub_y,
        library,
        list: Rect::new(list_x, top, (w - 48.0 * s - list_x).max(0.0), (strip_top - top).max(0.0)),
        list_head_h: 48.0 * s,
        ep_h: 72.0 * s,
        ep_gap: 8.0 * s,
        ep_icon: 36.0 * s,
        ep_pad_left: 16.0 * s,
        ep_pad_right: 20.0 * s,
        ep_inner_gap: 18.0 * s,
        ep_bar_h: 6.0 * s,
        name_w: col_w - cover.w - 24.0 * s,
        name_lh,
        fact_lh,
        desc_lh,
        desc_lines: lines,
        sub_h,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuGeom {
    pub panel: Rect,
    pub head_y: f32,
    pub head_line_y: f32,
    pub first_row: f32,
    pub row_h: f32,
    pub row_gap: f32,
    pub pad_x: f32,
    /// The accent line down the panel's right edge.
    pub border: f32,
}

pub fn menu_geom(w: f32, h: f32) -> MenuGeom {
    let _ = w;
    let s = scale(h);
    let head_y = 26.0 * s;
    // The head's line box is a little taller than its letters (as in the mock): 1.165 times.
    let head_line_y = head_y + BsText::MenuHead.px(s) * 1.165 + 12.0 * s;
    MenuGeom {
        panel: Rect::new(0.0, 0.0, 460.0 * s, h - 64.0 * s),
        head_y,
        head_line_y,
        first_row: head_line_y + 16.0 * s,
        row_h: 72.0 * s,
        row_gap: 6.0 * s,
        pad_x: 36.0 * s,
        border: 2.0 * s,
    }
}

/// Geometry of the Big-Screen LAN QR pairing overlay (centred between top bar and hints strip).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LanQrGeom {
    pub panel: Rect,
    pub pad: f32,
    pub qr_box: Rect,
    pub info_x: f32,
    pub info_w: f32,
    pub head_y: f32,
    pub head_line_y: f32,
    pub body_y: f32,
    pub code_y: f32,
    pub status_y: f32,
    pub button: Rect,
    pub border: f32,
}

pub fn lan_qr_geom(w: f32, h: f32) -> LanQrGeom {
    let s = scale(h);
    let pad = 32.0 * s;
    let max_w = (w - 96.0 * s).max(240.0 * s);
    let max_h = (h - 88.0 * s - 64.0 * s - 32.0 * s).max(240.0 * s);
    let panel_w = (960.0 * s).min(max_w);
    let panel_h = (540.0 * s).min(max_h);
    let panel = Rect::new(
        (w - panel_w) / 2.0,
        88.0 * s + (h - 88.0 * s - 64.0 * s - panel_h) / 2.0,
        panel_w,
        panel_h,
    );
    let inner_h = (panel.h - 2.0 * pad).max(120.0 * s);
    let qr_side = ((panel.w * 0.36).min(inner_h)).max(140.0 * s).min(340.0 * s);
    let qr_box = Rect::new(
        panel.x + pad,
        panel.y + (panel.h - qr_side) / 2.0,
        qr_side,
        qr_side,
    );
    let info_x = qr_box.x + qr_box.w + 32.0 * s;
    let info_w = (panel.x + panel.w - pad - info_x).max(160.0 * s);
    let head_y = panel.y + pad;
    let head_line_y = head_y + BsText::MenuHead.px(s) * 1.15 + 12.0 * s;
    let body_y = head_line_y + 18.0 * s;
    let btn_h = 60.0 * s;
    let button = Rect::new(info_x, panel.y + panel.h - pad - btn_h, info_w, btn_h);
    let status_y = button.y - 46.0 * s;
    let code_y = status_y - 42.0 * s;
    LanQrGeom {
        panel,
        pad,
        qr_box,
        info_x,
        info_w,
        head_y,
        head_line_y,
        body_y,
        code_y,
        status_y,
        button,
        border: 2.0 * s,
    }
}

/// An options list: the same panel as the side menu but opening from the right edge. One that
/// shows a description is wider; its words fill the panel and its one row sits at the foot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OptionsGeom {
    pub panel: Rect,
    /// Where rows start across, and how wide they are.
    pub row_x: f32,
    pub row_w: f32,
    /// The row of a description's list (the rows of a plain list run down from `menu_geom`'s first).
    pub foot_row: Rect,
    /// The room for a description's words.
    pub words: Rect,
}

pub fn options_geom(w: f32, h: f32, wide: bool) -> OptionsGeom {
    let s = scale(h);
    let m = menu_geom(w, h);
    let pw = if wide { (820.0 * s).min(w * 0.8) } else { m.panel.w };
    let panel = Rect::new(w - pw, 0.0, pw, m.panel.h);
    let row_x = panel.x + m.border + m.pad_x;
    let row_w = pw - m.border - 2.0 * m.pad_x;
    let foot_row = Rect::new(row_x, panel.y + panel.h - 32.0 * s - m.row_h, row_w, m.row_h);
    // Words keep the page's 48 from the window's edge.
    let words_w = (panel.x + panel.w - 48.0 * s - row_x).min(row_w);
    let words = Rect::new(row_x, m.first_row, words_w, foot_row.y - 20.0 * s - m.first_row);
    OptionsGeom { panel, row_x, row_w, foot_row, words }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyboardGeom {
    pub field: Rect,
    pub panel: Rect,
    pub key_w: f32,
    pub key_h: f32,
    pub gap: f32,
    pub rows: usize,
}

pub fn keyboard_geom(w: f32, h: f32) -> KeyboardGeom {
    let s = scale(h);
    let (key_h, gap, pad, rows) = (64.0 * s, 8.0 * s, 16.0 * s, 5usize);
    let field = Rect::new(48.0 * s, 88.0 * s + 20.0 * s, w - 96.0 * s, 64.0 * s);
    let panel_h = 2.0 * pad + rows as f32 * key_h + (rows as f32 - 1.0) * gap;
    let panel = Rect::new(field.x, h - 64.0 * s - panel_h, field.w, panel_h);
    let key_w = ((field.w - 2.0 * pad - 9.0 * gap) / 10.0).max(0.0);
    KeyboardGeom { field, panel, key_w, key_h, gap, rows }
}

/// The version list over a title's page: a centred box that keeps one size while its content
/// goes from the wait to the versions (or the failure), so nothing jumps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VersionsGeom {
    pub panel: Rect,
    pub pad_x: f32,
    /// Top of the head's words, and the line under them.
    pub head_y: f32,
    pub head_line_y: f32,
    /// Where the rows scroll (between the head's line and the box's foot padding).
    pub list: Rect,
    pub row_h: f32,
    pub row_gap: f32,
    /// A sentence ahead of the rows (the failure's words): its height for up to three lines.
    pub note_h: f32,
    pub border: f32,
}

pub fn versions_geom(w: f32, h: f32) -> VersionsGeom {
    let s = scale(h);
    let (row_h, row_gap, pad_x) = (72.0 * s, 10.0 * s, 24.0 * s);
    let head_y = 28.0 * s;
    let head_line_y = head_y + BsText::MenuHead.px(s) + 14.0 * s;
    let list_rel = head_line_y + 20.0 * s;
    // Six rows show at once.
    let list_h = 6.0 * row_h + 5.0 * row_gap;
    let panel_h = list_rel + list_h + 24.0 * s;
    let panel_w = (720.0 * s).min((w - 96.0 * s).max(0.0));
    let (top, content_h) = (88.0 * s, h - 152.0 * s);
    let panel = Rect::new((w - panel_w) / 2.0, top + (content_h - panel_h) / 2.0, panel_w, panel_h);
    VersionsGeom {
        panel,
        pad_x,
        head_y,
        head_line_y,
        list: Rect::new(panel.x + pad_x, panel.y + list_rel, panel.w - 2.0 * pad_x, list_h),
        row_h,
        row_gap,
        note_h: 3.0 * BsText::StateLine.px(s) * 1.4 + 12.0 * s,
        border: 2.0 * s,
    }
}

/// What one list row shows.
#[derive(Clone, Debug, PartialEq)]
pub struct RowContent {
    pub cover_key: Option<String>,
    pub title: String,
    pub sub: String,
    pub new: bool,
    pub kind: Option<&'static str>,
    /// The words at the right: "Watch", "Watched", "13 min left".
    pub end: String,
    pub progress: Option<f32>,
    pub icon: RowIcon,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowIcon {
    None,
    Done,
    Half(f32),
    Downloaded,
    /// Not started: an empty grey ring.
    Todo,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn the_deck_screen_matches_the_mockup() {
        let (w, h) = (1280.0, 800.0);
        let g = grid_geom(w, h);
        assert_eq!(g.cols, 6);
        assert!((g.tile_w - 1084.0 / 6.0).abs() < 0.01);
        assert_eq!((g.cover_h, g.tile_h, g.bar_h, g.bar_h_two), (216.0, 258.0, 40.0, 62.0));
        assert_eq!((g.left, g.top, g.gap_x, g.gap_y, g.frame, g.progress_h), (48.0, 108.0, 20.0, 22.0, 6.0, 6.0));
        let t = g.tile_rect(7, 30.0);
        assert!(near(t.x, 48.0 + 1.0 * (1084.0 / 6.0 + 20.0)) && near(t.y, 108.0 + 280.0 - 30.0));
        assert!(near(g.content_h(12), 20.0 + 2.0 * 258.0 + 22.0 + 20.0));
        assert_eq!(g.content_h(0), 0.0);
        let tb = top_bar_geom(w, h);
        assert_eq!((tb.bar.x, tb.bar.y, tb.bar.w, tb.bar.h), (0.0, 0.0, 1280.0, 88.0));
        assert_eq!((tb.tab_gap, tb.underline_h, tb.status_right), (40.0, 4.0, 1232.0));
        assert_eq!((tb.lb.x, tb.lb.h, tb.lb.y), (48.0, 34.0, 27.0));
        assert!(tb.tabs_x > tb.lb.x + tb.lb.w);
        let hs = hints_geom(w, h);
        assert_eq!((hs.strip.y, hs.strip.h, hs.left, hs.ring, hs.inner_gap, hs.group_gap), (736.0, 64.0, 48.0, 36.0, 12.0, 44.0));
        let l = list_geom(w, h);
        assert_eq!((l.left, l.width, l.top, l.section_h, l.row_h, l.row_gap), (48.0, 1184.0, 102.0, 36.0, 80.0, 12.0));
        assert_eq!((l.thumb, l.inner_gap, l.end_w, l.pad_left, l.pad_right), ((48.0, 64.0), 20.0, 90.0, 12.0, 20.0));
        let t = title_geom(w, h, 1, 3, true);
        assert_eq!((t.left_col.x, t.left_col.y, t.left_col.w), (48.0, 116.0, 440.0));
        assert_eq!((t.cover.w, t.cover.h), (180.0, 252.0));
        assert_eq!((t.primary.h, t.library.h, t.list_head_h, t.ep_h, t.ep_gap, t.ep_icon), (76.0, 56.0, 48.0, 72.0, 8.0, 36.0));
        assert!(t.primary.y > t.desc_top && t.library.y > t.primary.y + t.primary.h && t.facts_top > t.name_top);
        assert!(t.list.x >= t.left_col.x + t.left_col.w + 40.0);
        let m = menu_geom(w, h);
        assert_eq!((m.panel.w, m.panel.h, m.row_h, m.row_gap, m.pad_x), (460.0, 736.0, 72.0, 6.0, 36.0));
        assert!(m.first_row > m.head_line_y && m.head_line_y > m.head_y);
        assert!(m.first_row + 7.0 * (m.row_h + m.row_gap) + m.row_h + 6.0 <= m.panel.h);
        let k = keyboard_geom(w, h);
        assert_eq!((k.field.h, k.key_h, k.gap, k.rows), (64.0, 64.0, 8.0, 5));
        assert!(k.panel.y + k.panel.h <= hs.strip.y + 0.01 && k.field.y >= tb.bar.h);
    }

    #[test]
    fn everything_grows_with_the_height() {
        let base = (1280.0, 800.0);
        for (w, h, f) in [(1920.0, 1200.0, 1.5f32), (1920.0, 1080.0, 1.35)] {
            let (a, b) = (grid_geom(base.0, base.1), grid_geom(w, h));
            for (x, y) in [(a.tile_w, b.tile_w), (a.tile_h, b.tile_h), (a.cover_h, b.cover_h), (a.bar_h, b.bar_h), (a.gap_x, b.gap_x), (a.gap_y, b.gap_y), (a.top, b.top)] {
                assert!(near(x * f, y), "{x} * {f} != {y}");
            }
            let (a, b) = (top_bar_geom(base.0, base.1), top_bar_geom(w, h));
            assert!(near(a.bar.h * f, b.bar.h) && near(a.tab_gap * f, b.tab_gap) && near(a.underline_h * f, b.underline_h));
            let (a, b) = (hints_geom(base.0, base.1), hints_geom(w, h));
            assert!(near(a.strip.h * f, b.strip.h) && near(a.ring * f, b.ring) && near(a.group_gap * f, b.group_gap));
            let (a, b) = (list_geom(base.0, base.1), list_geom(w, h));
            assert!(near(a.row_h * f, b.row_h) && near(a.thumb.1 * f, b.thumb.1) && near(a.top * f, b.top));
            let (a, b) = (title_geom(base.0, base.1, 1, 3, true), title_geom(w, h, 1, 3, true));
            assert!(near(a.left_col.w * f, b.left_col.w) && near(a.cover.h * f, b.cover.h) && near(a.primary.h * f, b.primary.h));
            assert!(near(a.library.y * f, b.library.y) && near(a.ep_h * f, b.ep_h));
            let (a, b) = (menu_geom(base.0, base.1), menu_geom(w, h));
            assert!(near(a.panel.w * f, b.panel.w) && near(a.row_h * f, b.row_h) && near(a.first_row * f, b.first_row));
            let (a, b) = (keyboard_geom(base.0, base.1), keyboard_geom(w, h));
            assert!(near(a.field.h * f, b.field.h) && near(a.key_h * f, b.key_h));
            for t in ALL_TEXT {
                assert!(near(t.px(f), t.px(1.0) * f));
            }
        }
        assert_eq!(hairline(1.0), 1.0);
        assert_eq!(hairline(1.35), 1.0);
        assert_eq!(hairline(2.0), 2.0);
        assert_eq!(hairline(0.5), 1.0);
    }

    #[test]
    fn wider_screens_get_more_columns_not_wider_covers() {
        let g = grid_geom(2560.0, 1080.0);
        assert!((g.tile_w - 1084.0 / 6.0 * 1.35).abs() < 0.01);
        assert!(g.cols > 6);
        let last = g.tile_rect(g.cols - 1, 0.0);
        assert!(last.x + last.w <= 2560.0 - g.left + 0.01);
        assert!(g.left >= 48.0 * 1.35 - 0.01);
    }

    #[test]
    fn odd_windows_still_lay_out() {
        for (w, h) in [(640.0f32, 400.0f32), (800.0, 1280.0)] {
            let g = grid_geom(w, h);
            assert!(g.cols >= 1);
            for i in 0..g.cols {
                let r = g.tile_rect(i, 0.0);
                assert!(r.x >= 0.0 && r.x + r.w <= w, "{w}x{h}: tile {i} at {} wide {}", r.x, r.w);
            }
            let (l, m, k) = (list_geom(w, h), menu_geom(w, h), keyboard_geom(w, h));
            assert!(l.width > 0.0 && m.panel.w > 0.0 && k.key_w > 0.0);
            let t = title_geom(w, h, 2, 3, true);
            assert!(t.list.w >= 0.0 && t.left_col.h >= 0.0);
        }
    }

    #[test]
    fn every_text_role_meets_the_minimum() {
        for t in ALL_TEXT {
            assert!(t.px(1.0) >= 18.0, "{t:?}");
            if t.body() {
                assert!(t.px(1.0) >= 22.0, "{t:?}");
            }
        }
        assert_eq!(BsText::Name.px(1.0), 36.0);
        assert!(BsText::Shoulder.bold() && !BsText::Status.bold() && BsText::Status.body() && !BsText::Badge.body());
    }

    #[test]
    fn the_colours_are_the_mockups() {
        assert_eq!((ACCENT, BG, LINE, TEXT, GREY), (0x33B5E5, 0x000000, 0x333333, 0xFFFFFF, 0x9A9A9A));
        assert_eq!(DIM_ALPHA, 0.6);
    }
}
