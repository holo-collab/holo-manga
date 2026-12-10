//! The geometry of Modern's glass parts: header, capsule, round button, text capsule,
//! segmented control, chip row, row grid, switch and tick, tab bar and tray, message pill,
//! sheet, dialog and menu. Every number is from the approved mockup (`gen2.py`), in dp
//! (multiply by the density). Drawing and taps both read these rectangles, so what is drawn
//! is what can be tapped. Classic does not use this module.

use manga_draw::Rect;

/// A header control: the round button, the capsule and a text capsule are all this high.
pub const CONTROL_DP: f32 = 44.0;
/// The kit's large activity indicator, outer diameter (the player's spinner).
pub const SPINNER_LARGE_DP: f32 = 35.0;
/// How many whole steps a second Modern's activity indicator turns (Classic's turns every other).
pub const INDICATOR_STEPS_S: f32 = 8.0;
/// Between the back button, the title and the controls of a header.
pub const HEADER_GAP_DP: f32 = 12.0;
/// The side margin of everything on a page.
pub const SIDE_DP: f32 = 16.0;
/// A capsule's padding at each end; each of its buttons is a [CONTROL_DP] box.
pub const CAPSULE_PAD_DP: f32 = 2.0;
/// A text capsule's padding at each end of its words.
pub const TEXT_CAPSULE_PAD_DP: f32 = 16.0;
/// The headers' row is this high: the controls are centred in it (5 dp above and below).
pub const HEADER_ROW_DP: f32 = 54.0;
/// A main tab's big title, on every tab (it shrinks to 22 or 20 only when the switch beside it leaves no room).
pub const MAIN_TITLE_DP: f32 = 26.0;
/// The row the Manga | Anime switch has under a tab header on a phone: 12 under the controls
/// (their row has 5 spare below), the 36 track, and 6 so the chips under it sit 12 away
/// (the chip strip has 6 of its own).
pub const MEDIA_ROW_DP: f32 = 49.0;
/// The most buttons one capsule holds.
pub const CAPSULE_MAX: usize = 3;

/// One glass capsule with `n` buttons, or (for one) a round button. `boxes` are the tap
/// boxes, left to right; only the first `n` are real.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Capsule {
    pub rect: Rect,
    pub boxes: [Rect; CAPSULE_MAX],
    pub n: usize,
}

impl Capsule {
    /// The button a point is on, if any.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.boxes[..self.n].iter().position(|b| b.contains(x, y))
    }
}

/// A capsule whose right edge is `right`, centred on `cy`. One button is a plain round
/// 44 button (no padding); two or three share one capsule with 2 dp at each end.
pub fn capsule(right: f32, cy: f32, n: usize, d: f32) -> Capsule {
    let n = n.clamp(1, CAPSULE_MAX);
    let (c, pad) = (CONTROL_DP * d, CAPSULE_PAD_DP * d);
    if n == 1 {
        let r = Rect::new(right - c, cy - c * 0.5, c, c);
        return Capsule { rect: r, boxes: [r, Rect::default(), Rect::default()], n };
    }
    let w = n as f32 * c + 2.0 * pad;
    let rect = Rect::new(right - w, cy - c * 0.5, w, c);
    let mut boxes = [Rect::default(); CAPSULE_MAX];
    for (i, b) in boxes.iter_mut().enumerate().take(n) {
        *b = Rect::new(rect.x + pad + i as f32 * c, rect.y, c, c);
    }
    Capsule { rect, boxes, n }
}

/// A capsule with words in it: 44 high, 16 dp each side of the words.
pub fn text_capsule(right: f32, cy: f32, text_w: f32, d: f32) -> Rect {
    let w = text_w + 2.0 * TEXT_CAPSULE_PAD_DP * d;
    Rect::new(right - w, cy - CONTROL_DP * d * 0.5, w, CONTROL_DP * d)
}

/// A round button (Back, Close, a single action) with its left edge at `left`.
pub fn round_button(left: f32, cy: f32, d: f32) -> Rect {
    let c = CONTROL_DP * d;
    Rect::new(left, cy - c * 0.5, c, c)
}

/// Where a header's controls are centred: the middle of its 54 dp row.
pub fn header_cy(top_ins: f32, d: f32) -> f32 {
    top_ins + HEADER_ROW_DP * d * 0.5
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderKind {
    /// A tab page: a 26 dp title at the left, then the controls.
    Tab,
    /// An opened page: a round Back (or Close) button, a 17 dp title, then the controls.
    Opened,
}

/// What sits at the right end of a header.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trailing {
    None,
    /// `n` icon buttons: one is a round button, two or three a capsule.
    Icons(usize),
    /// One text capsule with words this wide (pixels).
    Text(f32),
    /// A round icon button, then a text capsule (words this wide).
    IconText(f32),
    /// A text capsule, then a round icon button at the right end.
    TextIcon(f32),
}

/// The parts of one header. `lead` is the Back (or Close) button of an opened page;
/// `trailing` is the rectangle of the capsule, round button or text capsule; `boxes` are the
/// buttons inside (for a text capsule, the capsule itself).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct HeaderRects {
    pub lead: Option<Rect>,
    pub title_x: f32,
    pub title_room: f32,
    pub trailing: Option<Rect>,
    pub boxes: [Rect; CAPSULE_MAX],
    pub n_boxes: usize,
    pub cy: f32,
}

impl HeaderRects {
    /// The trailing button a point is on, if any.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.boxes[..self.n_boxes].iter().position(|b| b.contains(x, y))
    }
}

/// A header over `left..left + width`, its controls centred on `cy`. The page margin is 16
/// dp each side and the gap between neighbours 12; the title takes all the room left.
pub fn header(kind: HeaderKind, left: f32, width: f32, cy: f32, d: f32, trailing: Trailing) -> HeaderRects {
    let (side, gap) = (SIDE_DP * d, HEADER_GAP_DP * d);
    let right = left + width - side;
    let mut out = HeaderRects { cy, ..Default::default() };
    match trailing {
        Trailing::None => {}
        Trailing::Icons(n) => {
            let c = capsule(right, cy, n, d);
            out.trailing = Some(c.rect);
            out.boxes = c.boxes;
            out.n_boxes = c.n;
        }
        Trailing::Text(w) => {
            let r = text_capsule(right, cy, w, d);
            out.trailing = Some(r);
            out.boxes[0] = r;
            out.n_boxes = 1;
        }
        Trailing::IconText(w) => {
            let t = text_capsule(right, cy, w, d);
            let c = capsule(t.x - gap, cy, 1, d).rect;
            out.trailing = Some(Rect::new(c.x, c.y, t.x + t.w - c.x, c.h));
            out.boxes[..2].copy_from_slice(&[c, t]);
            out.n_boxes = 2;
        }
        Trailing::TextIcon(w) => {
            let c = capsule(right, cy, 1, d).rect;
            let t = text_capsule(c.x - gap, cy, w, d);
            out.trailing = Some(Rect::new(t.x, t.y, c.x + c.w - t.x, t.h));
            out.boxes[..2].copy_from_slice(&[t, c]);
            out.n_boxes = 2;
        }
    }
    out.title_x = left + side;
    if kind == HeaderKind::Opened {
        let lead = round_button(left + side, cy, d);
        out.title_x = lead.x + lead.w + gap;
        out.lead = Some(lead);
    }
    let stop = out.trailing.map_or(right, |t| t.x - gap);
    out.title_room = (stop - out.title_x).max(0.0);
    out
}

// ---- Segmented control ----

/// The height of a segmented control's track, and of a chip.
pub const SEG_H_DP: f32 = 36.0;
/// A row-end text button is at least this wide on every page, so the room the words get is the same everywhere.
pub const ROW_BUTTON_MIN_DP: f32 = 84.0;
/// The room over and under a row-end button in a row of its own.
pub const BUTTON_ROW_CLEAR_DP: f32 = 13.0;
/// The track's padding round the thumb.
pub const SEG_PAD_DP: f32 = 3.0;
/// Most parts a segmented control has.
pub const SEG_MAX: usize = 3;

/// The first block under an opened or tab header starts 16 below the header's controls: 11
/// below the header row, whose controls end 5 above its bottom.
pub const PAGE_TOP_DP: f32 = 11.0;
/// The two look cards on Appearance.
pub const LOOK_CARD_H_DP: f32 = 154.0;
/// How far above and below a picture in a list row (a cover, a source's tile): the picture
/// stays clear of the card's 26 dp curve and the rows do not feel packed.
pub const THUMB_PAD_Y_DP: f32 = 16.0;
/// Apple's concentric corners: a part in the corner of a card keeps the same gap `G` from the
/// card's vertical edge, its horizontal edge and its curve, which holds when the part's own
/// corner radius is the card's (26) less `G`. Pictures and tiles: G 16, radius 10.
pub const CORNER_G_DP: f32 = 16.0;
pub const CARD_R_DP: f32 = 26.0;
pub const INNER_R_DP: f32 = CARD_R_DP - CORNER_G_DP;
/// A list row with a cover (History, Updates, Downloads): the 66 high cover and 16 above and below.
pub const THUMB_ROW_DP: f32 = 66.0 + 2.0 * THUMB_PAD_Y_DP;
/// A row with a 44 square tile (a source): the tile and 16 above and below.
pub const TILE_ROW_DP: f32 = SLOT_DP + 2.0 * THUMB_PAD_Y_DP;
/// Between a picture and the words after it.
pub const SLOT_GAP_DP: f32 = 16.0;

/// A segmented control on a plain track. `thumbs` are where the chosen thumb sits for each
/// part (30 high, inside the padding); `taps` are the full-height columns taps land in.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Segmented {
    pub track: Rect,
    pub thumbs: [Rect; SEG_MAX],
    pub taps: [Rect; SEG_MAX],
    pub n: usize,
}

impl Segmented {
    /// The part a point is on, if any.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.taps[..self.n].iter().position(|t| t.contains(x, y))
    }
}

/// A track `w` wide with its top left at (`x`, `y`) and `n` (2 or 3) equal parts.
pub fn segmented(x: f32, y: f32, w: f32, n: usize, d: f32) -> Segmented {
    let n = n.clamp(2, SEG_MAX);
    let (h, pad) = (SEG_H_DP * d, SEG_PAD_DP * d);
    let track = Rect::new(x, y, w, h);
    let (pw, tw) = ((w - 2.0 * pad) / n as f32, w / n as f32);
    let mut s = Segmented { track, n, ..Default::default() };
    for i in 0..n {
        s.thumbs[i] = Rect::new(x + pad + i as f32 * pw, y + pad, pw, h - 2.0 * pad);
        s.taps[i] = Rect::new(x + i as f32 * tw, y, tw, h);
    }
    s
}

// ---- Chips ----

/// A chip is 36 high with 14 dp each side of its words, 8 dp apart.
pub const CHIP_PAD_DP: f32 = 14.0;
pub const CHIP_GAP_DP: f32 = 8.0;
/// The row of chips fades out over its last 40 dp.
pub const CHIP_FADE_DP: f32 = 40.0;
/// The fade is drawn in this many slices.
pub const FADE_STEPS: usize = 8;

/// A chip whose words are `text_w` wide, left edge `x`, top `y`.
pub fn chip_rect(x: f32, y: f32, text_w: f32, d: f32) -> Rect {
    Rect::new(x, y, text_w + 2.0 * CHIP_PAD_DP * d, SEG_H_DP * d)
}

/// The fade over the end of a chip row that ends at `right`: slices `(x, width, strength)`
/// where strength is how much of the page colour covers the chips there (0 to 1, growing to
/// the end).
pub fn chip_fade(right: f32, d: f32) -> [(f32, f32, f32); FADE_STEPS] {
    let (total, mut out) = (CHIP_FADE_DP * d, [(0.0, 0.0, 0.0); FADE_STEPS]);
    let sw = total / FADE_STEPS as f32;
    for (i, s) in out.iter_mut().enumerate() {
        *s = (right - total + i as f32 * sw, sw, (i as f32 + 0.5) / FADE_STEPS as f32);
    }
    out
}

// ---- Rows ----

pub const ROW_PAD_X_DP: f32 = 16.0;
pub const ROW_PAD_Y_DP: f32 = 8.0;
pub const ROW_GAP_DP: f32 = 12.0;
pub const ROW_MIN_ONE_DP: f32 = 56.0;
/// The clear space a switch leaves over and under it in a one-line row (14 dp).
pub const SWITCH_CLEAR_DP: f32 = (ROW_MIN_ONE_DP - SWITCH_H_DP) * 0.5;
/// From a name's baseline to the baseline of the grey line under it.
pub const NAME_TO_DESC_DP: f32 = ROW_NAME_LINE_DP + 1.0 + ROW_DESC_LINE_DP * 0.5 + 0.36 * 13.0 - (ROW_NAME_LINE_DP * 0.5 + 0.36 * 17.0);
/// The height of a two-line row's ink: the name's tallest letters down to the grey line's baseline.
pub const TWO_LINE_INK_DP: f32 = TALL_LETTER_EM * 17.0 + NAME_TO_DESC_DP;
/// A two-line row is as high as its ink and the same clear space over and under it as a switch
/// has in a one-line row, so a card that begins with one kind of row and ends with the other has
/// the same space at its top and at its foot, at every size (60, within a fifth of a dp of its parts; a test holds it).
pub const ROW_MIN_TWO_DP: f32 = 60.0;
/// A second line (13 dp text on an 18 dp line) after the first.
pub const ROW_DESC_LINE_DP: f32 = 18.0;
pub const LEAD_ICON_DP: f32 = 24.0;
pub const SLOT_DP: f32 = 44.0;
/// A thumbnail in a picture slot (44 wide); a tile is 44 square.
pub const THUMB_H_DP: f32 = 62.0;
pub const END_BOX_DP: f32 = 44.0;
/// How far an end glyph's box reaches into the row's padding: a mark's ink ends at the box's right
/// less this, which is the card's inset (16 dp), the line the dividers end on.
pub const END_BOX_OVER_DP: f32 = 12.0;
/// Modern's switch is Apple's: a track 64 wide and 28 high (the box a row gives it) with a white
/// capsule knob 36 by 24, 2 in from the ends.
pub const SWITCH_W_DP: f32 = 64.0;
pub const SWITCH_H_DP: f32 = 28.0;
/// The round knob of the plain switch Classic's code once drew inside a 51 by 31 box (kept for
/// `switch_knob`, which only that old drawing uses).
pub const SWITCH_KNOB_DP: f32 = 27.0;
/// The lens the knob turns to while held, 46 by 34, stands out of the track's height.
pub const GLASS_SWITCH_TRACK_H_DP: f32 = 28.0;
pub const GLASS_SWITCH_KNOB_W_DP: f32 = 36.0;
pub const GLASS_SWITCH_KNOB_H_DP: f32 = 24.0;
pub const GLASS_SWITCH_PAD_DP: f32 = 2.0;
pub const GLASS_LENS_W_DP: f32 = 46.0;
pub const GLASS_LENS_H_DP: f32 = 34.0;

/// The name's line box and the gap under it, in a row with grey lines.
pub const ROW_NAME_LINE_DP: f32 = 20.0;

/// A row's height: `desc_lines` grey lines under the name. A name alone is 52, a name with
/// one grey line 60 (their content is shorter than that), and more lines make the row as
/// tall as its content: 8 above, the name (18), 1, the grey lines (18 each), 8 below.
pub fn row_min_dp(desc_lines: usize) -> f32 {
    match desc_lines {
        0 => ROW_MIN_ONE_DP,
        1 => ROW_MIN_TWO_DP,
        n => 2.0 * ROW_PAD_Y_DP + ROW_NAME_LINE_DP + 1.0 + n as f32 * ROW_DESC_LINE_DP,
    }
}

/// Where the name's and the first grey line's baselines go in a row `h` high with
/// `desc_lines` grey lines, measured from the row's top (dp): the block of words is centred by its
/// ink (the name's tallest letters down to the last baseline), so the clear space over it is the
/// clear space under it.
pub fn row_baselines_dp(h: f32, desc_lines: usize) -> (f32, f32) {
    row_baselines_for_em_dp(h, desc_lines, 17.0, 13.0)
}

/// The same for a name `name_em` and grey lines `desc_em` dp high (Classic's are smaller).
pub fn row_baselines_for_em_dp(h: f32, desc_lines: usize, name_em: f32, desc_em: f32) -> (f32, f32) {
    let n2d = ROW_NAME_LINE_DP + 1.0 + ROW_DESC_LINE_DP * 0.5 + 0.36 * desc_em - (ROW_NAME_LINE_DP * 0.5 + 0.36 * name_em);
    if desc_lines == 0 {
        // A name alone is centred by its capitals.
        return (h * 0.5 + 0.36 * name_em, h * 0.5 + 0.36 * name_em + n2d);
    }
    let tall = TALL_LETTER_EM * name_em;
    let ink = tall + n2d + (desc_lines - 1) as f32 * ROW_DESC_LINE_DP;
    let name = (h - ink) * 0.5 + tall;
    (name, name + n2d)
}

// ---- A list card with a text block over a row of buttons (the repositories page) ----

/// The card's inner padding, the same at the top (to the first line's capitals) and the foot (to
/// the buttons): a picture row's own.
pub const TEXT_CARD_PAD_DP: f32 = THUMB_PAD_Y_DP;
/// The clear space between the last text line's ink and the top of the button row.
pub const TEXT_GAP_DP: f32 = 16.0;
/// How far the tails of g, p and y hang under a 13 dp line's baseline (0.2 em): the eye sees the
/// tails, so the gap is measured to them, not to the baseline.
pub const TEXT_HANG_DP: f32 = 2.6;
/// The gap from the last text line's baseline to the top of the button row.
pub const TEXT_TO_BUTTONS_DP: f32 = TEXT_GAP_DP + TEXT_HANG_DP;
/// The height of a look's tallest letters (l, d, k, capitals) in ems: a name's first baseline is
/// this far under the padding.
pub const TALL_LETTER_EM: f32 = 0.767;
/// The pitch of the card's text lines (name, address, status).
pub const TEXT_CARD_LINE_DP: f32 = ROW_NAME_LINE_DP;
/// The first line's baseline, from the card's top: the padding and the height of the 17 px name's tallest letters (0.767 em).
pub const TEXT_CARD_BASELINE_DP: f32 = TEXT_CARD_PAD_DP + TALL_LETTER_EM * 17.0;
/// The height of the buttons in such a card.
pub const TEXT_CARD_BUTTON_DP: f32 = BTN_ROW_DP;
/// The card's height: padding, three lines, the gap, the buttons, padding.
pub const TEXT_CARD_H_DP: f32 = TEXT_CARD_BASELINE_DP + 2.0 * TEXT_CARD_LINE_DP + TEXT_TO_BUTTONS_DP + TEXT_CARD_BUTTON_DP + TEXT_CARD_PAD_DP;

/// The Extensions summary card (updates, what is needed, the count): the same 76 dp tile row
/// as a Browse site row so its 44 dp puzzle tile keeps the shared 16 dp corner clearance inside the
/// 26 dp rounded card.
pub const SUMMARY_H_DP: f32 = TILE_ROW_DP;

/// Where the thin progress bar of a download row starts, from the row's top (dp). The name, the
/// grey line and the bar (6 under the line, 4 high) are one block centred in the row; the bar's
/// top is that block's bottom less its own 4.
pub fn progress_bar_top_dp(row_h: f32) -> f32 {
    row_h * 0.5 + 20.5
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowLead {
    None,
    /// A 22 dp icon in a 24 dp box.
    Icon,
    /// A picture in a 44 dp wide slot (thumbnail or tile).
    Slot,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowEnd {
    None,
    /// A glyph (chevron, tick, download, pin, X) in a 44 box, centred 26 dp from the edge.
    Glyph,
    /// A switch, its right edge 16 dp from the card's edge.
    Switch,
    /// A 36 dp high button this many pixels wide, its right edge 16 dp from the edge.
    Button(f32),
}

/// Where the parts of one row go: `row` is the row's rectangle (the card's width).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct RowGrid {
    pub lead: Option<Rect>,
    pub text_x: f32,
    pub text_w: f32,
    pub end: Option<Rect>,
}

pub fn row_grid(row: Rect, lead: RowLead, end: RowEnd, d: f32) -> RowGrid {
    let (pad, gap) = (ROW_PAD_X_DP * d, ROW_GAP_DP * d);
    let cy = row.y + row.h * 0.5;
    let right = row.x + row.w;
    let mut g = RowGrid { text_x: row.x + pad, ..Default::default() };
    match lead {
        RowLead::None => {}
        RowLead::Icon => {
            let s = LEAD_ICON_DP * d;
            g.lead = Some(Rect::new(row.x + pad, cy - s * 0.5, s, s));
            g.text_x += s + gap;
        }
        RowLead::Slot => {
            let s = SLOT_DP * d;
            g.lead = Some(Rect::new(row.x + pad, cy - s * 0.5, s, s));
            g.text_x += s + SLOT_GAP_DP * d;
        }
    }
    g.end = match end {
        RowEnd::None => None,
        RowEnd::Glyph => {
            // The box is pulled 12 dp into the padding: its centre is 26 dp from the edge.
            let b = END_BOX_DP * d;
            Some(Rect::new(right - pad + END_BOX_OVER_DP * d - b, cy - b * 0.5, b, b))
        }
        RowEnd::Switch => {
            let (w, h) = (SWITCH_W_DP * d, SWITCH_H_DP * d);
            Some(Rect::new(right - pad - w, cy - h * 0.5, w, h))
        }
        RowEnd::Button(w) => {
            let h = SEG_H_DP * d;
            Some(Rect::new(right - pad - w, cy - h * 0.5, w, h))
        }
    };
    // A glyph's box is 44 wide but its ink (the cross's circle is the widest, 20) stands at the
    // box's right end, so the box's own empty left part is the gap before it: the words may run
    // to the box's left edge. A switch or a button has no such empty part and keeps the gap.
    let stop = match (end, g.end) {
        (RowEnd::Glyph, Some(e)) => e.x,
        // A button is a boxed shape the words must not crowd: the row's own side padding is the least gap.
        (RowEnd::Button(_), Some(e)) => e.x - pad.max(gap),
        (_, Some(e)) => e.x - gap,
        _ => right - pad,
    };
    g.text_w = (stop - g.text_x).max(0.0);
    g
}

/// The knob of a switch `sw` (the 51 by 31 track): `(centre x, centre y, radius)`.
pub fn switch_knob(sw: Rect, on: bool, d: f32) -> (f32, f32, f32) {
    let r = SWITCH_KNOB_DP * d * 0.5;
    let left = if on { 22.0 } else { 2.0 } * d;
    (sw.x + left + r, sw.y + sw.h * 0.5, r)
}

/// A tick (selected or empty ring): 24 dp round.
pub const TICK_DP: f32 = 24.0;

// ---- Labels and notes ----

/// A section label: 17 dp semi-bold, 28 above, 10 below, its words on the card's text line
/// (16 dp margin plus 16 dp card padding = 32).
pub const LABEL_TOP_DP: f32 = 28.0;
pub const LABEL_BOTTOM_DP: f32 = 10.0;
pub const LABEL_H_DP: f32 = 22.0;
pub const LABEL_X_DP: f32 = 32.0;
/// A note line sits 12 above and is 15 dp grey text, with an optional 14 dp icon.
pub const NOTE_TOP_DP: f32 = 12.0;
pub const NOTE_ICON_DP: f32 = 14.0;

/// The whole block a label takes: 28 + 22 + 10.
pub fn label_block_dp() -> f32 {
    LABEL_TOP_DP + LABEL_H_DP + LABEL_BOTTOM_DP
}

/// Where a note line's parts go: it sits on the card text line (x = 32), 18 dp high, with
/// an optional 14 dp icon, 6 dp before the words. `top` is the top of the note's own box (the
/// 12 dp above it are the caller's).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct NoteLine {
    pub icon: Option<Rect>,
    pub text_x: f32,
    pub text_w: f32,
    pub h: f32,
}

pub const NOTE_H_DP: f32 = 20.0;

pub fn note_line(left: f32, top: f32, width: f32, with_icon: bool, d: f32) -> NoteLine {
    let x = left + LABEL_X_DP * d;
    let h = NOTE_H_DP * d;
    let icon = with_icon.then(|| Rect::new(x, top + (h - NOTE_ICON_DP * d) * 0.5, NOTE_ICON_DP * d, NOTE_ICON_DP * d));
    let text_x = x + if with_icon { (NOTE_ICON_DP + 6.0) * d } else { 0.0 };
    NoteLine { icon, text_x, text_w: (left + width - LABEL_X_DP * d - text_x).max(0.0), h }
}

// ---- Buttons ----

/// The three heights of everything pressable: inside a row, standing alone (as high as the
/// header controls), and the one main button of a page.
pub const BTN_ROW_DP: f32 = 36.0;
pub const BTN_STAND_DP: f32 = 44.0;
pub const BTN_MAIN_DP: f32 = 48.0;

// ---- Tab bar and tray ----

pub const BAR_SIDE_DP: f32 = 21.0;
pub const BAR_BOTTOM_DP: f32 = 21.0;
pub const BAR_H_DP: f32 = 62.0;
pub const ICON_BAR_H_DP: f32 = super::RAIL_BAR_W_DP;
pub const BAR_PAD_DP: f32 = 5.0;
pub const BAR_ITEM_H_DP: f32 = 52.0;
pub const BAR_ICON_DP: f32 = 22.0;
pub const BAR_GAP_DP: f32 = 2.0;
/// The height the word takes under its icon (11 dp text).
pub const BAR_WORD_H_DP: f32 = 13.0;

/// The floating bar (and the selection tray, which is the same bar). It sits 16 from the
/// sides and 22 above the bottom edge; a phone whose gesture area is taller lifts it clear.
/// Classic's bar: flat and square, edge to edge, resting on the safe area's top edge (what is under it is the
/// drawing's to fill).
pub fn flat_tab_bar(width: f32, height: f32, bot_ins: f32, d: f32) -> Rect {
    let h = BAR_H_DP * d;
    Rect::new(0.0, height - bot_ins - h, width.max(1.0), h)
}

pub fn tab_bar(width: f32, height: f32, bot_ins: f32, d: f32) -> Rect {
    let h = BAR_H_DP * d;
    let bottom = (BAR_BOTTOM_DP * d).max(bot_ins + 6.0 * d);
    Rect::new(BAR_SIDE_DP * d, height - bottom - h, (width - 2.0 * BAR_SIDE_DP * d).max(1.0), h)
}

/// The column of item `i` of `n`: the bar less its 5 dp padding, in equal parts, the full
/// bar height. This is also the tap rectangle.
pub fn bar_column(bar: Rect, i: usize, n: usize, d: f32) -> Rect {
    let pad = BAR_PAD_DP * d;
    let w = (bar.w - 2.0 * pad) / n.max(1) as f32;
    Rect::new(bar.x + pad + i as f32 * w, bar.y, w, bar.h)
}

/// Which column a tap at `x` lands in.
pub fn bar_column_at(bar: Rect, x: f32, n: usize, d: f32) -> usize {
    let pad = BAR_PAD_DP * d;
    let w = (bar.w - 2.0 * pad) / n.max(1) as f32;
    (((x - bar.x - pad) / w).floor().max(0.0) as usize).min(n.max(1) - 1)
}

/// The item inside a column: it fills the column, 52 high, centred in the bar. The chosen
/// one is tinted on this rectangle.
pub fn bar_item(bar: Rect, i: usize, n: usize, d: f32) -> Rect {
    let col = bar_column(bar, i, n, d);
    let h = BAR_ITEM_H_DP * d;
    Rect::new(col.x, bar.y + (bar.h - h) * 0.5, col.w, h)
}

/// The icon's centre y and the word's top, inside an item: icon 22, gap 2, word line 13,
/// centred as a group.
pub fn bar_item_content(item: Rect, d: f32) -> (f32, f32) {
    let group = (BAR_ICON_DP + BAR_GAP_DP + BAR_WORD_H_DP) * d;
    let top = item.y + (item.h - group) * 0.5;
    (top + BAR_ICON_DP * d * 0.5, top + (BAR_ICON_DP + BAR_GAP_DP) * d)
}

// ---- Message pill ----

pub const PILL_H_DP: f32 = 44.0;
pub const PILL_GAP_ABOVE_BAR_DP: f32 = 12.0;
pub const PILL_ACTION_H_DP: f32 = 32.0;

/// The message pill, centred over the page, 12 above the bar: `(pill, action button)`.
/// `text_w` and `action_w` are the words' widths in pixels (`action_w` 0 for none).
pub fn message_pill(width: f32, bar_top: f32, text_w: f32, action_w: f32, d: f32) -> (Rect, Option<Rect>) {
    let h = PILL_H_DP * d;
    let (left_pad, gap) = (16.0 * d, 12.0 * d);
    let (right_pad, btn_pad) = (if action_w > 0.0 { 6.0 } else { 16.0 } * d, 12.0 * d);
    let btn_w = if action_w > 0.0 { action_w + 2.0 * btn_pad } else { 0.0 };
    let w = left_pad + text_w + if action_w > 0.0 { gap + btn_w } else { 0.0 } + right_pad;
    let pill = Rect::new((width - w) * 0.5, bar_top - PILL_GAP_ABOVE_BAR_DP * d - h, w, h);
    let action = (action_w > 0.0).then(|| {
        let bh = PILL_ACTION_H_DP * d;
        Rect::new(pill.x + pill.w - right_pad - btn_w, pill.y + (h - bh) * 0.5, btn_w, bh)
    });
    (pill, action)
}

/// The message pill for any message: centred in the page (`left`, `width`), its foot at `bottom`,
/// 16 dp from each side at most. One line is the 44 dp pill; more lines make it taller, growing
/// upward. Returns `(pill, action button)`; the words get `pill.w` less the padding (see
/// `toast_pill_chrome`).
pub fn toast_pill(left: f32, width: f32, bottom: f32, text_w: f32, action_w: f32, lines: usize, d: f32) -> (Rect, Option<Rect>) {
    let lines = lines.max(1);
    let h = if lines == 1 { PILL_H_DP } else { 2.0 * 13.0 + 18.0 * lines as f32 } * d;
    let chrome = toast_pill_chrome(action_w, d);
    let w = (chrome + text_w).min((width - 32.0 * d).max(chrome + 40.0 * d));
    let pill = Rect::new(left + (width - w) * 0.5, bottom - h, w, h);
    let right_pad = if action_w > 0.0 { 6.0 } else { 16.0 } * d;
    let action = (action_w > 0.0).then(|| {
        let (bh, bw) = (PILL_ACTION_H_DP * d, action_w + 24.0 * d);
        Rect::new(pill.x + pill.w - right_pad - bw, pill.y + (h - bh) * 0.5, bw, bh)
    });
    (pill, action)
}

/// What the pill spends on padding, gap and button, so the words get the rest.
pub fn toast_pill_chrome(action_w: f32, d: f32) -> f32 {
    16.0 * d + if action_w > 0.0 { 12.0 * d + action_w + 24.0 * d + 6.0 * d } else { 16.0 * d }
}

// ---- Sheet ----

pub const SHEET_SIDE_DP: f32 = 8.0;
pub const SHEET_BOTTOM_DP: f32 = 8.0;
pub const SHEET_R_DP: f32 = 32.0;
pub const GRAB_W_DP: f32 = 36.0;
/// The one inset of a sheet's content (words, ticks, switches, rules, the round X) from the sheet's edge.
pub const SHEET_CONTENT_DP: f32 = 20.0;
/// A chosen row's highlight stands this far from the sheet's edge, so the words in it sit the usual 16 dp inside.
pub const SHEET_HILITE_INSET_DP: f32 = 4.0;
pub const GRAB_H_DP: f32 = 5.0;
/// Top padding 8, grab 5, 8 under it, then the title block (4 + 21 + 8).
pub const SHEET_HEAD_DP: f32 = 8.0 + GRAB_H_DP + 8.0 + 33.0;
/// Under the rows: 8, the 44 Cancel button, 16.
pub const SHEET_FOOT_DP: f32 = 8.0 + CONTROL_DP + 16.0;

/// A bottom sheet holding `rows_h` of rows (pixels): 8 in from the sides and the bottom.
pub fn sheet(width: f32, height: f32, rows_h: f32, d: f32) -> Rect {
    let h = (SHEET_HEAD_DP + SHEET_FOOT_DP) * d + rows_h;
    Rect::new(SHEET_SIDE_DP * d, height - SHEET_BOTTOM_DP * d - h, (width - 2.0 * SHEET_SIDE_DP * d).max(1.0), h)
}

/// The grab handle at the top of a sheet.
pub fn sheet_grab(sheet: Rect, d: f32) -> Rect {
    let (w, h) = (GRAB_W_DP * d, GRAB_H_DP * d);
    Rect::new(sheet.x + (sheet.w - w) * 0.5, sheet.y + 8.0 * d, w, h)
}

/// Where the rows start in a sheet, and the Cancel button under them.
pub fn sheet_rows_top(sheet: Rect, d: f32) -> f32 {
    sheet.y + SHEET_HEAD_DP * d
}

pub fn sheet_cancel(sheet: Rect, rows_h: f32, d: f32) -> Rect {
    let c = CONTROL_DP * d;
    Rect::new(sheet.x + 16.0 * d, sheet_rows_top(sheet, d) + rows_h + 8.0 * d, sheet.w - 32.0 * d, c)
}

/// The header of a sheet as the kit draws it: a short grabber 6 dp from the top, under it a round
/// 44 dp X at the left with the sheet's title beside it. The words under the header start
/// `SHEET_BAR_DP` from the sheet's top.
pub const SHEET_BAR_DP: f32 = 14.0 + CONTROL_DP + 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct SheetBar {
    pub grab: Rect,
    /// The round X that closes the sheet.
    pub close: Rect,
    /// The title's left edge and room, and the middle of the X's row.
    pub title_x: f32,
    pub title_w: f32,
    pub cy: f32,
}

/// Where the parts of the header of `sheet` go.
pub fn sheet_bar(sheet: Rect, d: f32) -> SheetBar {
    let (w, h) = (GRAB_W_DP * d, GRAB_H_DP * d);
    let grab = Rect::new(sheet.x + (sheet.w - w) * 0.5, sheet.y + 6.0 * d, w, h);
    let s = CONTROL_DP * d;
    let close = Rect::new(sheet.x + SHEET_CONTENT_DP * d, sheet.y + 14.0 * d, s, s);
    let title_x = close.x + close.w + 12.0 * d;
    SheetBar { grab, close, title_x, title_w: (sheet.x + sheet.w - 16.0 * d - title_x).max(1.0), cy: close.y + close.h * 0.5 }
}

/// A sheet along the bottom with `body_h` pixels of words under its header: 8 dp in from the
/// sides (at most `max_w_dp` wide, centred on a wide screen) and its foot at `bottom`.
pub fn bottom_sheet(width: f32, bottom: f32, body_h: f32, max_w_dp: f32, d: f32) -> Rect {
    let w = (width - 2.0 * SHEET_SIDE_DP * d).min(max_w_dp * d).max(1.0);
    let h = SHEET_BAR_DP * d + body_h;
    Rect::new((width - w) * 0.5, bottom - h, w, h)
}

// ---- A list inside a panel or sheet ----
//
// One shared part: the chapter list and the episode list are laid out here and drawn only by
// `crates/ui/src/list_part.rs`. Every number is a shared one: the corner gap (16 dp) is the
// distance of the heading and the words from the panel's side, top and foot; the heading is
// `LABEL_H_DP` high with `HEADER_GAP_DP` under it before the first row.

/// The heading's line: its top is the corner gap from the panel's top.
pub const LIST_HEAD_TOP_DP: f32 = CORNER_G_DP;
pub const LIST_HEAD_H_DP: f32 = LABEL_H_DP;
/// From the heading's foot to the first row.
pub const LIST_HEAD_GAP_DP: f32 = HEADER_GAP_DP;
/// From the last row's foot to the panel's foot: rows are cut here, never nearer the curve.
pub const LIST_FOOT_DP: f32 = CORNER_G_DP;
/// The selection's bar lies this far inside its row on all four sides.
pub const LIST_HL_INSET_DP: f32 = 4.0;
/// The selection's corner (Modern): the panel's 32 less the inset, kept inside the curve
/// where the last row stands near the foot.
pub const LIST_HL_R_DP: f32 = 20.0;
/// Between the marks at a row's right end.
pub const LIST_MARK_GAP_DP: f32 = 8.0;
/// A list hung under a button: its width, the gap under the bar's shape, the margin to the
/// screen's bottom (the same numbers `place_menu` gives the Library's panel).
pub const LIST_W_DP: f32 = 360.0;
pub const HANG_GAP_DP: f32 = 6.0;
pub const HANG_EDGE_DP: f32 = 8.0;
/// A list's row: two lines (name and a grey line) everywhere in the panel, one height.
pub const LIST_ROW_DP: f32 = ROW_MIN_TWO_DP;

/// The places of a list's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListFrame {
    pub panel: Rect,
    /// A sheet's header (grabber, X, title beside it); None for a hung panel.
    pub bar: Option<SheetBar>,
    /// The hung panel's heading line (its words start `SIDE_DP` in); the sheet's is the bar.
    pub head: Rect,
    /// Where rows show: they are cut at its top and its foot.
    pub list: Rect,
}

/// What a frame takes besides the rows: a hung panel's heading block and foot, or a sheet's
/// header and foot.
pub fn list_chrome_dp(sheet: bool) -> f32 {
    (if sheet { SHEET_BAR_DP } else { LIST_HEAD_TOP_DP + LIST_HEAD_H_DP + LIST_HEAD_GAP_DP }) + LIST_FOOT_DP
}

pub fn list_frame(panel: Rect, sheet: bool, d: f32) -> ListFrame {
    let foot = LIST_FOOT_DP * d;
    if sheet {
        let top = SHEET_BAR_DP * d;
        let head = Rect::new(panel.x, panel.y, panel.w, top);
        return ListFrame { panel, bar: Some(sheet_bar(panel, d)), head, list: Rect::new(panel.x, panel.y + top, panel.w, (panel.h - top - foot).max(0.0)) };
    }
    let side = SIDE_DP * d;
    let head = Rect::new(panel.x + side, panel.y + LIST_HEAD_TOP_DP * d, (panel.w - 2.0 * side).max(0.0), LIST_HEAD_H_DP * d);
    let top = head.y + head.h + LIST_HEAD_GAP_DP * d;
    ListFrame { panel, bar: None, head, list: Rect::new(panel.x, top, panel.w, (panel.y + panel.h - foot - top).max(0.0)) }
}

/// The parts of one list row (`row` is as wide as the panel).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListRowGrid {
    /// Every row's words start here: the heading's own left edge.
    pub text_x: f32,
    pub text_w: f32,
    /// The open row's tick, at the row's right end.
    pub tick: Rect,
    /// A mark (downloaded) left of the tick's place.
    pub mark: Rect,
    /// The selection's bar.
    pub hl: Rect,
    /// A divider above this row: from the words' left edge to the corner gap short of the side.
    pub divider: Rect,
}

pub fn list_row_grid(row: Rect, current: bool, marked: bool, d: f32) -> ListRowGrid {
    let (pad, s) = (SIDE_DP * d, TICK_DP * d);
    let cy = row.y + row.h * 0.5;
    let right = row.x + row.w - pad;
    let tick = Rect::new(right - s, cy - s * 0.5, s, s);
    let mark = Rect::new(tick.x - LIST_MARK_GAP_DP * d - s, cy - s * 0.5, s, s);
    let text_x = row.x + pad;
    let stop = if marked { mark.x } else if current { tick.x } else { right + LIST_MARK_GAP_DP * d };
    let i = LIST_HL_INSET_DP * d;
    ListRowGrid {
        text_x,
        text_w: (stop - LIST_MARK_GAP_DP * d - text_x).max(8.0),
        tick,
        mark,
        hl: Rect::new(row.x + i, row.y + i, (row.w - 2.0 * i).max(0.0), (row.h - 2.0 * i).max(0.0)),
        divider: Rect::new(text_x, row.y, (right - text_x).max(0.0), d.max(1.0)),
    }
}

// ---- Dialog ----

/// How far inside a rounded corner of radius `r` the point (`x`, `y`) is, measured along the
/// line from the corner's centre outwards: the distance to the curve. Points past the curve's
/// straight parts (`x` or `y` at least `r`) are as far from the edge as the nearer side.
pub fn corner_clearance(r: f32, x: f32, y: f32) -> f32 {
    if x >= r || y >= r {
        return x.min(y);
    }
    r - ((r - x).powi(2) + (r - y).powi(2)).sqrt()
}

pub const DIALOG_SIDE_DP: f32 = 32.0;
/// The kit's alert corner (it measures 28 to 32; the menu's 32 is the same family).
pub const DIALOG_R_DP: f32 = 32.0;
/// The words, the field and the buttons of an alert start on one line, 22 dp in from the box's
/// side (the kit's words stand 21 in, its buttons 12: one edge, a little in from the words'),
/// and the buttons end 22 above its foot; the buttons are 48 high, 8 apart. 22 keeps the first
/// letter's distance to the curve at 0.86 of the padding (the kit's own is 0.84).
pub const DIALOG_PAD_DP: f32 = 22.0;
/// Modern: the kit's alert sets its buttons in 13.5 from the sides and the foot, nearer the edge than
/// its words (the buttons' own curve follows the box's). Classic keeps one edge, `DIALOG_PAD_DP`
/// (see `AppState::box_btn_pad_dp`).
pub const DIALOG_BTN_PAD_DP: f32 = 13.5;
/// The title's 22 high line starts this far down, so its capitals stand the same padding from the
/// top as the buttons stand from the foot (a 17 dp title's tallest letters begin 4.1 dp into its line).
pub const DIALOG_TOP_DP: f32 = DIALOG_PAD_DP - 4.1;
pub const DIALOG_BTN_GAP_DP: f32 = 8.0;
/// A line of an alert's message (15 dp grey words).
pub const ALERT_LINE_DP: f32 = 20.0;
/// How far under a message line's box its tails end: the box is 20 high, the 15 dp words stand in
/// it by their capitals and the tails of g, p and y reach 0.2 em under the baseline, 1.6 short of
/// the box's foot.
pub const ALERT_TAIL_DP: f32 = 1.6;
/// The clear space from the lowest ink of the words (the tails of the last line) or from a field's
/// foot to the next part of an alert, as the kit sets it: its message's last line stands 26.5 pt
/// over the buttons (read off the kit's alert picture). One value after the title, after the
/// message and around a field.
pub const DIALOG_CLEAR_DP: f32 = 26.5;
/// Around a text field the kit's alert is tighter: its alert with one field is 71 pt taller than the
/// plain one (300x255 against 184), the field itself 52, so the two gaps share 26.5 + 19: 22.75 each.
pub const DIALOG_FIELD_CLEAR_DP: f32 = 22.75;
/// Under a title that has no message the field follows at the same distance as under a message, so the field
/// stands with equal room above and below it in every box that has one.
pub const DIALOG_TITLE_TO_FIELD_DP: f32 = DIALOG_FIELD_CLEAR_DP - ALERT_TAIL_DP;
/// The same taken from the box of a line of words: less what the line's box already holds under its tails.
pub const DIALOG_GAP_DP: f32 = DIALOG_CLEAR_DP - ALERT_TAIL_DP;

/// How many lines an alert's message takes in `room_dp`, from the letters (the draw side wraps
/// to the same number). 15 dp words run 7.3 to 7.6 dp a letter; 8.0 is used so a line that wraps once more than the guess never sits against the buttons.
pub fn alert_lines(text: &str, room_dp: f32) -> usize {
    alert_lines_max(text, room_dp, 4)
}

/// The same, for a message that may run longer than four lines (a notice).
pub fn alert_lines_max(text: &str, room_dp: f32, max: usize) -> usize {
    alert_lines_at(text, room_dp, max, 8.0)
}

/// The same with the width of a letter given: a long message needs the safer, wider 9.0, so a
/// line that wraps one more time than the guess never runs into the buttons.
pub fn alert_lines_at(text: &str, room_dp: f32, max: usize, letter_dp: f32) -> usize {
    // An alert that is only a title keeps no room for a message.
    if text.trim().is_empty() {
        return 0;
    }
    ((text.chars().count() as f32 * letter_dp / room_dp.max(60.0)).ceil() as usize).clamp(1, max)
}

/// A confirmation box as Apple draws an alert, in the middle of the room it is given (the callers give the free area): 32 in from
/// the sides; the padding, the 17 dp title (22 high), 6, `desc_lines` lines of message
/// (20 each), 22, then two 48 dp capsule buttons 8 apart, the padding in from the edges and above
/// the bottom. Returns `(box, [left button, right button])`.
pub fn dialog(width: f32, height: f32, desc_lines: usize, d: f32) -> (Rect, [Rect; 2]) {
    dialog_in(width, height, desc_lines, d, DIALOG_BTN_PAD_DP)
}

/// The same with the buttons' inset from the sides and the foot given (`bp` dp).
pub fn dialog_in(width: f32, height: f32, desc_lines: usize, d: f32, bp: f32) -> (Rect, [Rect; 2]) {
    dialog_in_titled(width, height, 1, desc_lines, d, bp)
}

/// The same with a 1- or 2-line title (`title_lines`), `desc_lines` body lines, and button inset `bp` dp.
pub fn dialog_in_titled(width: f32, height: f32, title_lines: usize, desc_lines: usize, d: f32, bp: f32) -> (Rect, [Rect; 2]) {
    let btn = BTN_MAIN_DP;
    let title_h = 22.0 + title_lines.clamp(1, 2).saturating_sub(1) as f32 * ALERT_LINE_DP;
    let msg = if desc_lines > 0 { 6.0 + desc_lines as f32 * ALERT_LINE_DP } else { 0.0 };
    let h = (DIALOG_TOP_DP + title_h + msg + DIALOG_GAP_DP + btn + bp) * d;
    // On a wide window the box stops at the text question's width and stays in the middle.
    let w = (width - 2.0 * DIALOG_SIDE_DP * d).min(TEXT_DIALOG_W_DP * d).max(1.0);
    let b = Rect::new((width - w) * 0.5, height * 0.5 - h * 0.5, w, h);
    let (pad, gap) = (bp * d, DIALOG_BTN_GAP_DP * d);
    let bw = (w - 2.0 * pad - gap) * 0.5;
    let by = b.y + b.h - pad - btn * d;
    (b, [Rect::new(b.x + pad, by, bw, btn * d), Rect::new(b.x + pad + bw + gap, by, bw, btn * d)])
}

/// An alert with one button (a notice): the same box, the one capsule as wide as both would be.
pub fn dialog_one(width: f32, height: f32, desc_lines: usize, d: f32) -> (Rect, Rect) {
    dialog_one_in(width, height, desc_lines, d, DIALOG_BTN_PAD_DP)
}

pub fn dialog_one_in(width: f32, height: f32, desc_lines: usize, d: f32, bp: f32) -> (Rect, Rect) {
    let (b, [l, r]) = dialog_in(width, height, desc_lines, d, bp);
    (b, Rect::new(l.x, l.y, r.x + r.w - l.x, l.h))
}

/// A text box the app asks for on a computer, as Apple draws an alert with a text field: the
/// panel, its field and its two capsule buttons (Cancel, then OK).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextDialog {
    pub panel: Rect,
    /// The rounded field the typing goes in.
    pub field: Rect,
    pub cancel: Rect,
    pub ok: Rect,
}

/// The widest a text box gets (dp).
pub const TEXT_DIALOG_W_DP: f32 = 480.0;
/// One text field everywhere (a question box, the paste-a-list rows): the kit's list-row field is 52 high,
/// a capsule, the words 16 in.
pub const TEXT_FIELD_H_DP: f32 = 52.0;
pub const TEXT_FIELD_PAD_DP: f32 = 16.0;
/// The size of the typing and of a field's placeholder (dp).
pub const TEXT_FIELD_EM_DP: f32 = 16.0;

/// The text box in a window `width` by `height`, centred a little above the middle: a 22 dp
/// padding, the title (22 high), a line of message (20 high, 6 below) when `message`, 14, the
/// 44 dp field, 18, then the two 48 dp buttons side by side, the padding in from the edges and above
/// the bottom (the alert's own places).
pub fn text_dialog(width: f32, height: f32, message: bool, d: f32) -> TextDialog {
    text_dialog_lines(width, height, message as usize, d)
}

pub fn text_dialog_in(width: f32, height: f32, message: bool, d: f32, bp: f32) -> TextDialog {
    text_dialog_lines_in(width, height, message as usize, d, bp)
}

/// The gap above the field: the field gap under a message, the title-to-field distance under the title alone.
pub fn text_dialog_gap_dp(lines: usize) -> f32 {
    if lines > 0 { DIALOG_FIELD_CLEAR_DP - ALERT_TAIL_DP } else { DIALOG_TITLE_TO_FIELD_DP }
}

/// The same with `lines` lines of message (a phone's narrow box wraps a long one to two).
pub fn text_dialog_lines(width: f32, height: f32, lines: usize, d: f32) -> TextDialog {
    text_dialog_lines_in(width, height, lines, d, DIALOG_BTN_PAD_DP)
}

pub fn text_dialog_lines_in(width: f32, height: f32, lines: usize, d: f32, bp: f32) -> TextDialog {
    text_dialog_lines_in_titled(width, height, 1, lines, d, bp)
}

pub fn text_dialog_lines_in_titled(width: f32, height: f32, title_lines: usize, lines: usize, d: f32, bp: f32) -> TextDialog {
    let btn = BTN_MAIN_DP;
    let title_h = 22.0 + title_lines.clamp(1, 2).saturating_sub(1) as f32 * ALERT_LINE_DP;
    let msg = if lines > 0 { 6.0 + lines as f32 * ALERT_LINE_DP } else { 0.0 };
    let to_field = text_dialog_gap_dp(lines);
    let h = (DIALOG_TOP_DP + title_h + msg + to_field + TEXT_FIELD_H_DP + DIALOG_FIELD_CLEAR_DP + btn + bp) * d;
    let w = (width - 2.0 * DIALOG_SIDE_DP * d).min(TEXT_DIALOG_W_DP * d).max(1.0);
    let panel = Rect::new((width - w) * 0.5, height * 0.5 - h * 0.5, w, h);
    let (pad, gap) = (bp * d, DIALOG_BTN_GAP_DP * d);
    let field = Rect::new(panel.x + pad, panel.y + (DIALOG_TOP_DP + title_h + msg + to_field) * d, w - 2.0 * pad, TEXT_FIELD_H_DP * d);
    let bw = (w - 2.0 * pad - gap) * 0.5;
    let by = panel.y + panel.h - pad - btn * d;
    TextDialog { panel, field, cancel: Rect::new(panel.x + pad, by, bw, btn * d), ok: Rect::new(panel.x + pad + bw + gap, by, bw, btn * d) }
}

impl TextDialog {
    /// The same box moved down by `dy`.
    pub fn moved(self, dy: f32) -> TextDialog {
        let m = |r: Rect| Rect::new(r.x, r.y + dy, r.w, r.h);
        TextDialog { panel: m(self.panel), field: m(self.field), cancel: m(self.cancel), ok: m(self.ok) }
    }
}

// ---- Menu ----

pub const MENU_R_DP: f32 = 32.0;
/// The grown menu's corner: the same as a still menu's, so a menu does not change shape when it
/// has finished growing (Apple's menu corner is 32).
pub const MENU_GROWN_R_DP: f32 = 32.0;
pub const MENU_PAD_Y_DP: f32 = 6.0;
pub const MENU_ITEM_H_DP: f32 = 42.0;
/// A rule between groups: 1 dp with 4 dp above and below.
pub const MENU_RULE_DP: f32 = 9.0;

/// A menu of `n` items (`rules` rules between them), `w` wide, its top left at (`x`, `y`).
pub fn menu(x: f32, y: f32, w: f32, n: usize, rules: usize, d: f32) -> Rect {
    Rect::new(x, y, w, (2.0 * MENU_PAD_Y_DP + n as f32 * MENU_ITEM_H_DP + rules as f32 * MENU_RULE_DP) * d)
}

/// Item `i` of a menu; `rules_before` is how many rules sit above it.
pub fn menu_item(menu: Rect, i: usize, rules_before: usize, d: f32) -> Rect {
    Rect::new(menu.x, menu.y + (MENU_PAD_Y_DP + i as f32 * MENU_ITEM_H_DP + rules_before as f32 * MENU_RULE_DP) * d, menu.w, MENU_ITEM_H_DP * d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DENSITIES: [f32; 3] = [1.0, 2.625, 3.0];

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn the_progress_bar_clears_the_grey_line_and_stays_in_the_row() {
        let h = THUMB_ROW_DP;
        // The name and grey line sit 5 higher than in a row without a bar (the bar takes that room).
        let (_, desc_baseline) = row_baselines_dp(h, 1);
        let desc_foot = desc_baseline - 5.0 + 0.25 * 13.0;
        let top = progress_bar_top_dp(h);
        assert!(top - desc_foot >= 4.0, "at least 4 dp between the letters' feet and the bar: {}", top - desc_foot);
        assert!(top + 4.0 <= h - 8.0, "the bar ends well inside the row");
    }

    #[test]
    fn a_capsule_is_44_high_with_44_boxes_and_a_single_button_is_a_round_44() {
        for d in DENSITIES {
            let two = capsule(300.0 * d, 50.0 * d, 2, d);
            assert!(near(two.rect.h, 44.0 * d) && near(two.rect.w, 92.0 * d), "two buttons: 2 + 44 + 44 + 2");
            assert!(near(two.rect.x + two.rect.w, 300.0 * d));
            for b in &two.boxes[..2] {
                assert!(near(b.w, 44.0 * d) && near(b.h, 44.0 * d));
            }
            assert!(near(two.boxes[0].x, two.rect.x + 2.0 * d) && near(two.boxes[1].x, two.boxes[0].x + 44.0 * d));
            let three = capsule(300.0 * d, 50.0 * d, 3, d);
            assert!(near(three.rect.w, 136.0 * d));
            let one = capsule(300.0 * d, 50.0 * d, 1, d);
            assert_eq!((one.rect.w, one.rect.h), (44.0 * d, 44.0 * d), "one action is the same 44 circle as Back");
            assert_eq!(one.boxes[0], one.rect);
            assert!(near(one.rect.y + 22.0 * d, 50.0 * d), "centred on cy");
            // A tap lands on the box it is in, and nowhere in the padding gap's outside.
            assert_eq!(two.hit(two.boxes[0].x + 1.0, 50.0 * d), Some(0));
            assert_eq!(two.hit(two.boxes[1].x + 43.0 * d, 50.0 * d), Some(1));
            assert_eq!(two.hit(two.rect.x - 1.0, 50.0 * d), None);
        }
    }

    #[test]
    fn a_text_capsule_is_44_high_with_16_each_side_of_its_words() {
        for d in DENSITIES {
            let t = text_capsule(344.0 * d, 40.0 * d, 70.0 * d, d);
            assert!(near(t.h, 44.0 * d) && near(t.w, 102.0 * d) && near(t.x + t.w, 344.0 * d));
        }
    }

    #[test]
    fn a_tab_header_has_the_title_at_16_and_the_controls_at_the_right_margin() {
        for d in DENSITIES {
            let h = header(HeaderKind::Tab, 0.0, 360.0 * d, 27.0 * d, d, Trailing::Icons(2));
            assert!(h.lead.is_none());
            assert!(near(h.title_x, 16.0 * d));
            let t = h.trailing.unwrap();
            assert!(near(t.x + t.w, 344.0 * d), "16 from the right edge");
            assert!(near(h.title_room, t.x - 12.0 * d - 16.0 * d), "12 between the title and the capsule");
            assert_eq!(h.n_boxes, 2);
            let bare = header(HeaderKind::Tab, 0.0, 360.0 * d, 27.0 * d, d, Trailing::None);
            assert!(near(bare.title_room, 328.0 * d));
        }
    }

    #[test]
    fn an_opened_header_has_a_44_back_button_then_the_title_left_aligned() {
        for d in DENSITIES {
            let h = header(HeaderKind::Opened, 0.0, 360.0 * d, 27.0 * d, d, Trailing::Icons(2));
            let back = h.lead.unwrap();
            assert!(near(back.x, 16.0 * d) && near(back.w, 44.0 * d) && near(back.h, 44.0 * d));
            assert!(near(h.title_x, 72.0 * d), "16 + 44 + 12");
            // The title takes all the room: no spacer, whatever the controls.
            let t = h.trailing.unwrap();
            assert!(near(h.title_room, t.x - 12.0 * d - 72.0 * d));
            let one = header(HeaderKind::Opened, 0.0, 360.0 * d, 27.0 * d, d, Trailing::Icons(1));
            assert!(near(one.title_room, 360.0 * d - 16.0 * d - 44.0 * d - 12.0 * d - 72.0 * d));
            let both = header(HeaderKind::Tab, 0.0, 360.0 * d, 27.0 * d, d, Trailing::IconText(70.0 * d));
            assert_eq!(both.n_boxes, 2);
            let (c, t) = (both.boxes[0], both.boxes[1]);
            assert!(near(c.w, 44.0 * d) && near(t.w, 102.0 * d) && near(t.x - (c.x + c.w), 12.0 * d) && near(t.x + t.w, 344.0 * d));
            let rev = header(HeaderKind::Opened, 0.0, 360.0 * d, 27.0 * d, d, Trailing::TextIcon(70.0 * d));
            assert!(near(rev.boxes[1].x + rev.boxes[1].w, 344.0 * d) && near(rev.boxes[1].x - (rev.boxes[0].x + rev.boxes[0].w), 12.0 * d));
            assert!(near(rev.title_room, rev.trailing.unwrap().x - 12.0 * d - rev.title_x));
            let sel = header(HeaderKind::Opened, 0.0, 360.0 * d, 27.0 * d, d, Trailing::Text(70.0 * d));
            assert_eq!(sel.n_boxes, 1);
            assert!(near(sel.trailing.unwrap().w, 102.0 * d));
            // A header beside a sidebar starts at the column's left.
            let col = header(HeaderKind::Opened, 232.0 * d, 700.0 * d, 27.0 * d, d, Trailing::None);
            assert!(near(col.lead.unwrap().x, 248.0 * d));
        }
    }

    #[test]
    fn the_segmented_control_is_a_36_track_with_a_30_thumb_inside_a_3_padding() {
        for d in DENSITIES {
            let s = segmented(16.0 * d, 100.0 * d, 328.0 * d, 3, d);
            assert!(near(s.track.h, 36.0 * d) && near(s.track.w, 328.0 * d));
            let pw = (328.0 - 6.0) / 3.0 * d;
            for i in 0..3 {
                let t = s.thumbs[i];
                assert!(near(t.h, 30.0 * d) && near(t.w, pw) && near(t.y, 103.0 * d), "thumb {i}");
                assert!(near(t.x, 16.0 * d + 3.0 * d + i as f32 * pw));
                assert!(near(s.taps[i].h, 36.0 * d));
            }
            // The taps cover the whole track, with no gap between neighbours.
            assert!(near(s.taps[0].x, s.track.x) && near(s.taps[2].x + s.taps[2].w, s.track.x + s.track.w));
            assert!(near(s.taps[0].x + s.taps[0].w, s.taps[1].x));
            let two = segmented(0.0, 0.0, 200.0 * d, 2, d);
            assert_eq!(two.n, 2);
            assert_eq!(two.hit(150.0 * d, 18.0 * d), Some(1));
            assert_eq!(two.hit(50.0 * d, 18.0 * d), Some(0));
        }
    }

    #[test]
    fn chips_are_36_high_with_14_each_side_and_fade_over_the_last_40() {
        for d in DENSITIES {
            let c = chip_rect(16.0 * d, 100.0 * d, 40.0 * d, d);
            assert!(near(c.h, 36.0 * d) && near(c.w, 68.0 * d));
            let fade = chip_fade(360.0 * d, d);
            assert!(near(fade[0].0, 320.0 * d));
            assert!(near(fade[FADE_STEPS - 1].0 + fade[FADE_STEPS - 1].1, 360.0 * d));
            // It grows from nearly clear to nearly solid and covers exactly 40 dp.
            let covered: f32 = fade.iter().map(|s| s.1).sum();
            assert!(near(covered, 40.0 * d));
            assert!(fade[0].2 < 0.1 && fade[FADE_STEPS - 1].2 > 0.9);
            assert!(fade.windows(2).all(|p| p[1].2 > p[0].2 && near(p[0].0 + p[0].1, p[1].0)));
        }
    }

    #[test]
    fn row_text_starts_on_three_lines_only() {
        for d in DENSITIES {
            let card = Rect::new(16.0 * d, 0.0, 328.0 * d, 60.0 * d);
            let plain = row_grid(card, RowLead::None, RowEnd::None, d);
            assert!(near(plain.text_x, 32.0 * d), "no picture: 32 from the screen edge");
            let icon = row_grid(card, RowLead::Icon, RowEnd::None, d);
            assert!(near(icon.text_x, 68.0 * d), "icon in a 24 box: 68");
            assert!(near(icon.lead.unwrap().w, 24.0 * d));
            let slot = row_grid(card, RowLead::Slot, RowEnd::None, d);
            assert!(near(slot.text_x, 92.0 * d), "picture slot of 44, 16 between it and the words: 92");
            assert!(near(slot.lead.unwrap().w, 44.0 * d));
        }
    }

    #[test]
    fn the_end_glyph_is_centred_26_from_the_card_edge_in_a_44_box() {
        for d in DENSITIES {
            for lead in [RowLead::None, RowLead::Icon, RowLead::Slot] {
                let card = Rect::new(16.0 * d, 200.0 * d, 328.0 * d, 60.0 * d);
                let g = row_grid(card, lead, RowEnd::Glyph, d);
                let e = g.end.unwrap();
                assert!(near(e.w, 44.0 * d) && near(e.h, 44.0 * d), "the tap box is 44");
                let card_right = card.x + card.w;
                assert!(near(e.x + e.w * 0.5, card_right - 26.0 * d), "centre 26 from the card edge");
                assert!(near(e.y + 22.0 * d, card.y + 30.0 * d));
                // The words run to the box's own left edge: its empty 12 dp (the glyph's ink stands at its right end) is the gap.
                assert!(near(g.text_x + g.text_w, e.x));
            }
        }
    }

    #[test]
    fn a_switch_is_64_by_28_with_its_edge_16_from_the_card() {
        for d in DENSITIES {
            let card = Rect::new(16.0 * d, 0.0, 328.0 * d, 60.0 * d);
            let g = row_grid(card, RowLead::Icon, RowEnd::Switch, d);
            let s = g.end.unwrap();
            assert!(near(s.w, 64.0 * d) && near(s.h, 28.0 * d));
            assert!(near(card.x + card.w - (s.x + s.w), 16.0 * d));
            assert!(near(s.y + s.h * 0.5, 30.0 * d));
            let b = row_grid(card, RowLead::None, RowEnd::Button(80.0 * d), d).end.unwrap();
            assert!(near(b.h, 36.0 * d) && near(card.x + card.w - (b.x + b.w), 16.0 * d));
        }
    }

    #[test]
    fn rows_are_56_for_a_name_and_for_a_name_with_a_grey_line() {
        assert_eq!([row_min_dp(0), row_min_dp(1), row_min_dp(2), row_min_dp(3)], [56.0, ROW_MIN_TWO_DP, 73.0, 91.0]);
        // The text block is centred: the same place for a name and one line, and a name and two.
        assert!((ROW_MIN_TWO_DP - (TWO_LINE_INK_DP + 2.0 * SWITCH_CLEAR_DP)).abs() < 0.5, "{ROW_MIN_TWO_DP}");
        // Centred by ink: the same clear space over the name's tallest letters as under the grey baseline.
        let (t1, d1) = row_baselines_dp(ROW_MIN_TWO_DP, 1);
        assert!(((t1 - TALL_LETTER_EM * 17.0) - (ROW_MIN_TWO_DP - d1)).abs() < 0.01 && (t1 - TALL_LETTER_EM * 17.0 - SWITCH_CLEAR_DP).abs() < 0.5, "{t1} {d1}");
        let (t2, d2) = row_baselines_dp(73.0, 2);
        assert!((t2 - 24.7).abs() < 0.1 && (d2 - 43.3).abs() < 0.1, "{t2} {d2}");
        let (t0, _) = row_baselines_dp(52.0, 0);
        assert!((t0 - 32.1).abs() < 0.1, "a name alone sits in the middle (26 plus half a cap): {t0}");
    }

    #[test]
    fn a_note_line_sits_on_the_label_line_with_a_14_icon_and_the_buttons_have_three_heights() {
        for d in DENSITIES {
            let n = note_line(0.0, 200.0 * d, 360.0 * d, true, d);
            let i = n.icon.unwrap();
            assert!(near(i.x, 32.0 * d) && near(i.w, 14.0 * d) && near(i.h, 14.0 * d));
            assert!(near(n.text_x, 52.0 * d), "32 + 14 + 6");
            assert!(near(n.text_x + n.text_w, 328.0 * d), "the words stop at the right label line");
            assert!(near(i.y + i.h * 0.5, 200.0 * d + 10.0 * d), "the icon is centred on the 20 high line");
            let plain = note_line(16.0 * d, 0.0, 328.0 * d, false, d);
            assert!(plain.icon.is_none() && near(plain.text_x, 48.0 * d));
        }
        assert_eq!([BTN_ROW_DP, BTN_STAND_DP, BTN_MAIN_DP], [36.0, 44.0, 48.0]);
        assert_eq!(BTN_STAND_DP, CONTROL_DP, "a stand-alone grey button is as high as a header control");
        assert_eq!(BTN_ROW_DP, SEG_H_DP, "and a row button as high as a chip");
    }

    #[test]
    fn a_label_sits_28_below_what_is_above_and_10_above_what_it_names_at_x_32() {
        assert_eq!((LABEL_TOP_DP, LABEL_BOTTOM_DP, LABEL_X_DP), (28.0, 10.0, 32.0));
        assert_eq!(label_block_dp(), 60.0);
    }

    #[test]
    fn the_tab_bar_floats_21_from_the_sides_and_21_up_and_is_62_high_as_in_apples_kit() {
        for d in DENSITIES {
            let bar = tab_bar(360.0 * d, 720.0 * d, 16.0 * d, d);
            assert!(near(bar.x, 21.0 * d) && near(bar.w, 318.0 * d) && near(bar.h, 62.0 * d));
            // 21 above the bottom edge, or 6 above the gesture area when that is taller (here 16 + 6).
            assert!(near(bar.y + bar.h, 720.0 * d - 22.0 * d));
            let low = tab_bar(360.0 * d, 720.0 * d, 8.0 * d, d);
            assert!(near(low.y + low.h, 720.0 * d - 21.0 * d), "21 above the bottom edge");
            // A tall gesture area lifts it clear of it.
            let tall = tab_bar(360.0 * d, 720.0 * d, 40.0 * d, d);
            assert!(near(tall.y + tall.h, 720.0 * d - 46.0 * d));
        }
    }

    #[test]
    fn a_bar_item_fills_its_column_52_high_and_the_chosen_tint_is_one_pill() {
        for d in DENSITIES {
            for n in [4usize, 5] {
                let bar = tab_bar(360.0 * d, 720.0 * d, 16.0 * d, d);
                let cols: Vec<Rect> = (0..n).map(|i| bar_column(bar, i, n, d)).collect();
                let items: Vec<Rect> = (0..n).map(|i| bar_item(bar, i, n, d)).collect();
                assert!(near(cols[0].x, bar.x + 5.0 * d), "5 in from the bar's edge");
                assert!(near(cols[n - 1].x + cols[n - 1].w, bar.x + bar.w - 5.0 * d));
                for (c, it) in cols.iter().zip(&items) {
                    assert!(near(it.x, c.x) && near(it.w, c.w), "the item fills its column");
                    assert!(near(it.h, 52.0 * d), "52 high");
                    assert!(near(it.y - bar.y, 5.0 * d), "5 above and below in the 62 bar");
                }
                for p in items.windows(2) {
                    assert!(near(p[0].x + p[0].w, p[1].x), "columns touch: evenly spaced");
                }
                // Every item's tint is the same size whatever its word.
                assert!(items.iter().all(|i| near(i.w, items[0].w)));
                // Icon centred over the word as a group: 22 + 2 + 13 in 52.
                let (icy, wtop) = bar_item_content(items[0], d);
                assert!(near(icy - 11.0 * d - items[0].y, (52.0 - 37.0) * 0.5 * d));
                assert!(near(wtop - (icy + 11.0 * d), 2.0 * d));
            }
        }
    }

    #[test]
    fn a_tap_in_the_bar_lands_in_the_column_it_is_in() {
        for d in DENSITIES {
            let bar = tab_bar(360.0 * d, 720.0 * d, 16.0 * d, d);
            for n in [4usize, 5] {
                for i in 0..n {
                    let c = bar_column(bar, i, n, d);
                    assert_eq!(bar_column_at(bar, c.x + 0.5, n, d), i);
                    assert_eq!(bar_column_at(bar, c.x + c.w * 0.5, n, d), i);
                    assert_eq!(bar_column_at(bar, c.x + c.w - 0.5, n, d), i);
                }
                assert_eq!(bar_column_at(bar, bar.x + 1.0, n, d), 0);
                assert_eq!(bar_column_at(bar, bar.x + bar.w - 1.0, n, d), n - 1);
            }
        }
    }

    #[test]
    fn the_message_pill_floats_12_above_the_bar_44_high_and_its_button_is_32() {
        for d in DENSITIES {
            let bar = tab_bar(360.0 * d, 720.0 * d, 16.0 * d, d);
            let (pill, action) = message_pill(360.0 * d, bar.y, 120.0 * d, 30.0 * d, d);
            assert!(near(pill.h, 44.0 * d));
            assert!(near(pill.y + pill.h, bar.y - 12.0 * d));
            assert!(near(pill.x + pill.w * 0.5, 180.0 * d), "centred");
            assert!(near(pill.w, (16.0 + 120.0 + 12.0 + 54.0 + 6.0) * d));
            let a = action.unwrap();
            assert!(near(a.h, 32.0 * d) && near(a.w, 54.0 * d));
            assert!(near(pill.x + pill.w - (a.x + a.w), 6.0 * d));
            assert!(near(a.y + a.h * 0.5, pill.y + pill.h * 0.5));
            let (plain, none) = message_pill(360.0 * d, bar.y, 120.0 * d, 0.0, d);
            assert!(none.is_none() && near(plain.w, 152.0 * d));
        }
    }

    #[test]
    fn the_sheet_is_8_in_from_the_sides_and_bottom_with_its_cancel_inside() {
        for d in DENSITIES {
            let rows_h = 5.0 * 60.0 * d;
            let s = sheet(360.0 * d, 720.0 * d, rows_h, d);
            assert!(near(s.x, 8.0 * d) && near(s.w, 344.0 * d));
            assert!(near(s.y + s.h, 720.0 * d - 8.0 * d));
            let g = sheet_grab(s, d);
            assert!(near(g.w, 36.0 * d) && near(g.h, 5.0 * d) && near(g.x + g.w * 0.5, 180.0 * d));
            let c = sheet_cancel(s, rows_h, d);
            assert!(near(c.h, 44.0 * d) && near(c.x, s.x + 16.0 * d) && near(c.w, s.w - 32.0 * d));
            assert!(near(c.y + c.h + 16.0 * d, s.y + s.h), "16 under the button");
            assert!(near(sheet_rows_top(s, d) + rows_h + 8.0 * d, c.y), "8 between the rows and the button");
        }
    }

    #[test]
    fn the_dialog_is_32_in_with_two_48_buttons_8_apart_as_apples_alert() {
        for d in DENSITIES {
            let (b, [l, r]) = dialog(360.0 * d, 720.0 * d, 2, d);
            assert!(near(b.x, 32.0 * d) && near(b.w, 296.0 * d));
            assert!(near(l.h, 48.0 * d) && near(r.h, 48.0 * d) && near(l.w, r.w));
            assert!(near(r.x - (l.x + l.w), 8.0 * d));
            assert!(near(l.x - b.x, DIALOG_BTN_PAD_DP * d) && near(b.x + b.w - (r.x + r.w), DIALOG_BTN_PAD_DP * d), "the buttons stand 13.5 in, as the kit's");
            let (cb, [cl, cr]) = dialog_in(360.0 * d, 720.0 * d, 2, d, DIALOG_PAD_DP);
            assert!(near(cl.x - cb.x, DIALOG_PAD_DP * d) && near(cb.x + cb.w - (cr.x + cr.w), DIALOG_PAD_DP * d), "Classic keeps one edge");
            assert!(near(b.y + b.h - (l.y + l.h), DIALOG_BTN_PAD_DP * d));
            assert!(near(b.h, (DIALOG_TOP_DP + 22.0 + 6.0 + 40.0 + DIALOG_GAP_DP + 48.0 + DIALOG_BTN_PAD_DP) * d));
        }
        assert_eq!(alert_lines("Short.", 252.0), 1);
        // Real 15 dp words of 34 letters do not fit 252 dp: the box must already have two lines.
        assert_eq!(alert_lines("3 waiting updates will be dropped.", 252.0), 2);
        assert_eq!(alert_lines(&"x".repeat(90), 252.0), 3);
        assert_eq!(alert_lines(&"x".repeat(900), 252.0), 4, "never more than four");
    }

    /// The padding suits the corner: the words' first letter (its ink starts about 1.5 dp in and
    /// its capitals at the padding from the top) stands well inside the curve, the buttons' arcs
    /// are clear of it, and the padding is not less than the gaps between the box's own parts.
    #[test]
    fn the_dialogs_padding_clears_its_corner_and_is_not_less_than_its_own_gaps() {
        let (r, pad) = (DIALOG_R_DP, DIALOG_PAD_DP);
        let clear = |x: f32, y: f32| corner_clearance(r, x, y);
        assert!(clear(pad + 1.5, pad) >= 0.8 * pad, "the title's first letter: {}", clear(pad + 1.5, pad));
        let arc = pad + BTN_MAIN_DP * 0.5 * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
        assert!(clear(arc, DIALOG_BTN_PAD_DP + BTN_MAIN_DP * 0.5 * (1.0 - std::f32::consts::FRAC_1_SQRT_2)) >= 0.8 * pad);
        assert!(pad >= DIALOG_BTN_GAP_DP, "the words stand no nearer the edge than the buttons stand to each other (the gap to the buttons is the kit's 26.5, larger than the padding, as there)");
        assert!(DIALOG_BTN_PAD_DP >= DIALOG_BTN_GAP_DP, "the buttons stand no nearer the edge than each other");
        assert!(pad >= 0.3 * r, "the geometric minimum");
    }

    #[test]
    fn a_menu_has_42_items_6_padding_and_9_dp_rules() {
        for d in DENSITIES {
            let m = menu(24.0 * d, 480.0 * d, 250.0 * d, 5, 1, d);
            assert!(near(m.h, (12.0 + 5.0 * 42.0 + 9.0) * d));
            let first = menu_item(m, 0, 0, d);
            assert!(near(first.y, m.y + 6.0 * d) && near(first.h, 42.0 * d) && near(first.w, 250.0 * d));
            let after_rule = menu_item(m, 4, 1, d);
            assert!(near(after_rule.y, m.y + (6.0 + 4.0 * 42.0 + 9.0) * d));
            assert!(near(after_rule.y + after_rule.h + 6.0 * d, m.y + m.h), "the last item ends 6 above the foot");
        }
    }

    #[test]
    fn the_text_box_is_an_alert_with_a_field_between_the_words_and_the_buttons() {
        for d in DENSITIES {
            for message in [false, true] {
                let t = text_dialog(1280.0 * d, 800.0 * d, message, d);
                assert!(near(t.panel.w, TEXT_DIALOG_W_DP * d), "480 wide on a wide window");
                assert!(near(t.panel.x + t.panel.w * 0.5, 640.0 * d), "centred");
                assert!(t.field.y >= t.panel.y + (DIALOG_TOP_DP + 22.0) * d, "the field is under the title");
                assert!(t.field.y + t.field.h < t.cancel.y, "and above the buttons");
                assert!(near(t.field.h, TEXT_FIELD_H_DP * d) && near(t.cancel.h, BTN_MAIN_DP * d));
                assert!(near(t.cancel.y, t.ok.y) && t.cancel.x + t.cancel.w < t.ok.x, "Cancel, then OK, in one row");
                assert!(near(t.cancel.x, t.field.x) && near(t.ok.x + t.ok.w, t.field.x + t.field.w), "the buttons and the field are as wide as one another");
                assert!(near(t.cancel.y + t.cancel.h + DIALOG_BTN_PAD_DP * d, t.panel.y + t.panel.h), "the padding above the bottom");
            }
            let (a, b) = (text_dialog(1280.0 * d, 800.0 * d, false, d), text_dialog(1280.0 * d, 800.0 * d, true, d));
            assert!(near(b.panel.h - a.panel.h, (6.0 + ALERT_LINE_DP + text_dialog_gap_dp(1) - text_dialog_gap_dp(0)) * d), "a message line adds its room");
            let narrow = text_dialog(300.0 * d, 800.0 * d, false, d);
            assert!(near(narrow.panel.w, (300.0 - 2.0 * DIALOG_SIDE_DP) * d), "32 in from the sides of a narrow window");
        }
    }
}
