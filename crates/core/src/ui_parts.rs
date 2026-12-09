//! The shared parts every screen is built from: the margins, the three kinds of button, the
//! header and chip heights, the rows with a grey line under the name, and the floating
//! bottom bar. The numbers live here once; drawing and taps both read them, so what is
//! drawn is what can be tapped. All sizes are in dp (multiply by the density).

use manga_draw::Rect;

/// The dot between the parts of a grey line ("Manga · 11 extensions"): one space each side, everywhere.
pub const SEP: &str = " \u{b7} ";

/// The side margin of titles, chips, cards and grids on a phone.
pub const MARGIN_DP: f32 = 16.0;
/// How far inside its card a row's content sits (the kit's 16, the same at the right edge).
pub const CARD_PAD_DP: f32 = 16.0;
/// The older list pages lay their rows out 14 dp in from a frame whose card edge is at
/// `MARGIN_DP`; this moves that content in so it sits `CARD_PAD_DP` inside the card.
pub const OLD_ROW_SHIFT_DP: f32 = MARGIN_DP + CARD_PAD_DP - 14.0;
/// Everything in a header (round icon buttons, the Manga/Anime switch, pills) is this high.
pub const HEADER_CONTROL_H_DP: f32 = 40.0;
/// A chip, and one track of a segmented choice.
pub const CHIP_H_DP: f32 = 36.0;
/// A button in a row or in the header of a sub-page.
pub const BUTTON_H_DP: f32 = 36.0;
/// The big button at the foot of a setup page.
pub const PRIMARY_H_DP: f32 = 54.0;

/// How far in from the page's sides a Modern card of rows sits: the shared margin. Classic's
/// rows run edge to edge.
pub fn card_inset_dp(modern: bool) -> f32 {
    if modern { MARGIN_DP } else { 0.0 }
}

/// Modern on a computer: the side panel is 232 wide and 16 in from the window's edges; a page
/// starts 16 past it (264 from the window's left edge). Its rows begin 100 down.
pub const DESK_PANEL_W_DP: f32 = 232.0;
pub const DESK_INSET_DP: f32 = 16.0;
pub const DESK_SIDE_DP: f32 = 264.0;
pub const DESK_ROWS_TOP_DP: f32 = 100.0;
/// The room above a header row on a computer (the board's 28 less the row's own 5).
pub const DESK_TOP_DP: f32 = 23.0;
/// How far in from the side panel's column edges a row's capsule sits (the More page's list uses
/// the same left inset).
pub const SIDE_ROW_INSET_DP: f32 = 16.0;

/// The widest a list or settings page's cards get on a computer.
pub const LIST_WIDTH_DP: f32 = 720.0;

/// The one width rule for every list and settings page on a computer. `avail` is the room
/// beside the sidebar. Returns `(left gutter, column width)`: the column is centred, holds
/// cards at most `LIST_WIDTH_DP` wide (Modern keeps its 16 dp margin inside the column, so
/// the column itself is 2 margins wider), and never gets narrower than the room less
/// two margins.
pub fn list_column(avail: f32, d: f32, modern: bool) -> (f32, f32) {
    let max = (LIST_WIDTH_DP + if modern { 2.0 * MARGIN_DP } else { 0.0 }) * d;
    let w = avail.min(max).max(1.0);
    (((avail - w) * 0.5).max(0.0), w)
}

/// A computer's cover grid: `(columns, cover width, gap across)` for `avail` of room with
/// `pad` margins and `gap` between covers. The gap is always the normal gutter and the covers
/// fill the row: as many columns as fit at 140 dp, and whatever room is left over makes the
/// covers wider (never the gap).
pub fn desktop_grid(avail: f32, d: f32, pad: f32, gap: f32) -> (usize, f32, f32) {
    let min_w = 140.0 * d;
    let inner = (avail - 2.0 * pad).max(1.0);
    let cols = (((inner + gap) / (min_w + gap)).floor() as usize).max(1);
    let w = (inner - gap * (cols as f32 - 1.0)) / cols as f32;
    (cols, if cols == 1 { w.max(40.0) } else { w }, gap)
}

/// Classic's computer cover grid, as it always was: covers stay 140 to 160 dp wide, as many
/// columns as fit at 140, and any room left over beyond 160 is shared evenly between the gaps.
/// (`desktop_grid` now lets the covers fill the row; only Modern wants that.)
pub fn desktop_grid_classic(avail: f32, d: f32, pad: f32, gap: f32) -> (usize, f32, f32) {
    let (min_w, max_w) = (140.0 * d, 160.0 * d);
    let inner = (avail - 2.0 * pad).max(1.0);
    let cols = (((inner + gap) / (min_w + gap)).floor() as usize).max(1);
    let ideal = (inner - gap * (cols as f32 - 1.0)) / cols as f32;
    if cols == 1 {
        return (1, ideal.max(40.0), gap);
    }
    let w = ideal.min(max_w).max(min_w.min(ideal));
    let spare = inner - w * cols as f32;
    (cols, w, spare / (cols as f32 - 1.0))
}

/// The least width a Modern computer's cover gets (dp), by the room the grid has (dp): 140 in a
/// window with no room to spare, rising to about 150 at a 1280 window (1000 of room), 185 at 1920,
/// 225 at 2560, and never more than 230.
pub fn least_cover_dp(avail_dp: f32) -> f32 {
    // (room, least width) corners; straight lines between them, flat before the first and after
    // the last. Under 900 of room (a window too narrow for the side panel) it is today's 140.
    const CORNERS: [(f32, f32); 5] = [(900.0, 140.0), (1000.0, 150.0), (1640.0, 185.0), (2280.0, 225.0), (2360.0, 230.0)];
    if avail_dp <= CORNERS[0].0 {
        return CORNERS[0].1;
    }
    for w in CORNERS.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        if avail_dp <= x1 {
            return y0 + (y1 - y0) * (avail_dp - x0) / (x1 - x0);
        }
    }
    CORNERS[CORNERS.len() - 1].1
}

/// A Modern computer's cover grid: as `desktop_grid`, but the least cover width grows with the
/// room (`least_cover_dp`), so covers get bigger as the window does while more of them fit.
pub fn desktop_grid_modern(avail: f32, d: f32, pad: f32, gap: f32) -> (usize, f32, f32) {
    let min_w = least_cover_dp(avail / d) * d;
    let inner = (avail - 2.0 * pad).max(1.0);
    let cols = (((inner + gap) / (min_w + gap)).floor() as usize).max(1);
    let w = (inner - gap * (cols as f32 - 1.0)) / cols as f32;
    (cols, if cols == 1 { w.max(40.0) } else { w }, gap)
}

/// The three kinds of button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// Filled with the accent: the one main action on a screen.
    Primary,
    /// Tinted with the accent: any other action.
    Tinted,
    /// Grey: quiet choices and filters. Destructive actions use it with red words.
    Quiet,
}

/// Where the baseline of a label goes so the words sit in the middle of a box `h` high
/// starting at `top`. Capitals and most letters rise about 0.72 of the text size above
/// the baseline, so the baseline is a little over a third of the size under the middle.
pub fn label_baseline(top: f32, h: f32, em_px: f32) -> f32 {
    top + h * 0.5 + CAP_HEIGHT * 0.5 * em_px
}

/// How tall the capitals are, as a share of the text size.
pub const CAP_HEIGHT: f32 = 0.72;

/// A button's rectangle: `w` wide, `BUTTON_H_DP` high (or the header's height), with its
/// right edge `right` and vertically centred on `cy`.
pub fn button_rect(right: f32, cy: f32, w: f32, h_dp: f32, d: f32) -> Rect {
    Rect::new(right - w, cy - h_dp * d * 0.5, w, h_dp * d)
}

/// A header button is as wide as its words plus 8 dp each side, never narrower than `min_dp`.
pub fn button_width(label_px: f32, min_dp: f32, d: f32) -> f32 {
    (label_px + 16.0 * d).max(min_dp * d)
}

/// The three heights a button comes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    /// A button inside a row or a card (Refresh, Remove, Save).
    Row,
    /// A stand-alone button: as high as a header control.
    Standard,
    /// The one main button of a page, full width.
    Main,
}

/// A button's height (dp). Modern: 36, 44, 48 (the boards'); Classic keeps 36, 40 and 54.
pub fn button_h_dp(size: ButtonSize, modern: bool) -> f32 {
    use super::glass_parts as gp;
    match (size, modern) {
        (ButtonSize::Row, true) => gp::BTN_ROW_DP,
        (ButtonSize::Standard, true) => gp::BTN_STAND_DP,
        (ButtonSize::Main, true) => gp::BTN_MAIN_DP,
        (ButtonSize::Row, false) => BUTTON_H_DP,
        (ButtonSize::Standard, false) => HEADER_CONTROL_H_DP,
        (ButtonSize::Main, false) => PRIMARY_H_DP,
    }
}

/// How many lines (1 or 2) a grey description needs in `avail_dp` of room: the description
/// may use two lines before it is cut. About half the text size is the width of an average
/// letter; the estimate errs a little wide so a long line gets its second line.
pub fn desc_lines(text: &str, em_dp: f32, avail_dp: f32) -> usize {
    let w = text.chars().count() as f32 * em_dp * 0.46;
    if w <= avail_dp { 1 } else { 2 }
}

/// A row's height (dp) with a name line and `lines` lines of description under it: at least
/// `min_dp`, growing by a description line (`line_dp`) for each line after the first.
pub fn row_height_dp(min_dp: f32, lines: usize, line_dp: f32) -> f32 {
    min_dp + (lines.max(1) - 1) as f32 * line_dp
}

/// The reverse of [row_height_dp]: how many description lines a row of `h_dp` was made for.
pub fn lines_of_height(min_dp: f32, h_dp: f32, line_dp: f32) -> usize {
    1 + ((h_dp - min_dp) / line_dp).round().max(0.0) as usize
}

/// The scroll (pixels from the start) that shows a chip spanning `left..right` (in the
/// strip's own coordinates) fully, with `margin` to spare, in a view `view_w` wide;
/// unchanged if it is already shown. Never past `max` or before 0.
pub fn reveal_scroll(scroll: f32, view_w: f32, left: f32, right: f32, margin: f32, max: f32) -> f32 {
    let s = if left - margin < scroll {
        left - margin
    } else if right + margin > scroll + view_w {
        right + margin - view_w
    } else {
        scroll
    };
    s.clamp(0.0, max.max(0.0))
}

/// The slot of tab `i` of `n` in the floating bar: equal columns with a 5 dp padding at each
/// end (see [super::glass_parts]). The slot is also the tap rectangle.
pub fn nav_slot(bar: Rect, i: usize, n: usize, d: f32) -> Rect {
    super::glass_parts::bar_column(bar, i, n, d)
}

/// Which tab a tap at `x` lands on.
pub fn nav_slot_at(bar: Rect, x: f32, n: usize, d: f32) -> usize {
    super::glass_parts::bar_column_at(bar, x, n, d)
}

/// The height of a header control: the round buttons, capsules and the segmented switch of a
/// Modern header are 44 (a segmented track 36); Classic's buttons stay 40.
pub fn header_control_dp(modern: bool) -> f32 {
    if modern { super::glass_parts::CONTROL_DP } else { HEADER_CONTROL_H_DP }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(width: f32, d: f32) -> Rect {
        super::super::glass_parts::tab_bar(width * d, 800.0 * d, 16.0 * d, d)
    }

    #[test]
    fn the_list_column_is_centred_and_never_wider_than_720_of_cards() {
        // Modern: the column is two margins wider than its cards.
        for (avail, want) in [(668.0_f32, 668.0), (900.0, 752.0), (1048.0, 752.0), (2328.0, 752.0)] {
            let (left, w) = list_column(avail, 1.0, true);
            assert_eq!(w, want, "{avail}");
            assert!((left * 2.0 + w - avail).abs() < 0.01, "centred at {avail}");
            assert!(w - 2.0 * MARGIN_DP <= 720.0 + 0.01);
            assert!(w - 2.0 * MARGIN_DP >= avail.min(752.0) - 2.0 * MARGIN_DP - 0.01);
        }
        let (left, w) = list_column(2328.0, 1.0, false);
        assert_eq!((w, left), (720.0, 804.0), "Classic rows are the column itself");
        // Density scales it.
        assert_eq!(list_column(2000.0, 2.0, true).1, 752.0 * 2.0);
    }

    #[test]
    fn covers_fill_the_row_with_the_normal_gutter() {
        // (window, room beside the 232 dp sidebar, Modern's 16 margin and 14 gap)
        for (win, want_cols) in [(900.0_f32, 4), (1280.0, 6), (1920.0, 10), (2560.0, 15)] {
            let avail = win - 232.0;
            let (cols, w, gap) = desktop_grid(avail, 1.0, 16.0, 14.0);
            assert_eq!(cols, want_cols, "columns at {win}");
            assert!((140.0..=170.0).contains(&w), "cover {w} at {win}");
            assert!((gap - 14.0).abs() < 0.001, "the gutter is the normal one");
            let used = 32.0 + w * cols as f32 + gap * (cols as f32 - 1.0);
            assert!((used - avail).abs() < 0.01, "fills the room at {win}");
        }
        // Classic: 8 dp margin and gaps, so one more fits at 1280.
        assert_eq!(desktop_grid(1280.0 - 232.0, 1.0, 8.0, 8.0).0, 7);
        // Few columns: the covers grow to fill; the gap never stretches.
        let (cols, w, gap) = desktop_grid(400.0, 1.0, 16.0, 14.0);
        assert_eq!(cols, 2);
        assert!(w > 160.0 && (gap - 14.0).abs() < 0.001, "{w} {gap}");
        // A window too narrow for even one cover still gives one.
        assert_eq!(desktop_grid(100.0, 1.0, 16.0, 14.0).0, 1);
        // Density: the dp rule holds in pixels.
        let (c1, w1, _) = desktop_grid(1048.0 * 1.5, 1.5, 24.0, 21.0);
        assert_eq!(c1, 6);
        assert!(w1 / 1.5 >= 140.0 && w1 / 1.5 <= 170.0);
    }

    #[test]
    fn header_controls_are_44_in_modern_and_40_in_classic() {
        assert_eq!([header_control_dp(true), header_control_dp(false)], [44.0, 40.0]);
    }

    #[test]
    fn nav_slots_are_equal_and_evenly_spaced() {
        for width in [330.0_f32, 360.0, 412.0] {
            for d in [1.0_f32, 2.625] {
                let b = bar(width, d);
                let slots: Vec<Rect> = (0..5).map(|i| nav_slot(b, i, 5, d)).collect();
                let step = slots[1].x - slots[0].x;
                for i in 1..5 {
                    assert!((slots[i].w - slots[0].w).abs() < 0.01);
                    assert!((slots[i].x - slots[i - 1].x - step).abs() < 0.01, "{width} {i}");
                }
                // The padding at each end is the same, and the slots fill the bar.
                assert!((slots[0].x - b.x - 5.0 * d).abs() < 0.01);
                assert!((b.x + b.w - (slots[4].x + slots[4].w) - 5.0 * d).abs() < 0.01);
            }
        }
    }

    #[test]
    fn a_tap_lands_on_the_slot_it_is_in() {
        for width in [330.0_f32, 360.0, 412.0] {
            let d = 2.0;
            let b = bar(width, d);
            for i in 0..5 {
                let s = nav_slot(b, i, 5, d);
                assert_eq!(nav_slot_at(b, s.x + 0.5, 5, d), i);
                assert_eq!(nav_slot_at(b, s.x + s.w * 0.5, 5, d), i);
                assert_eq!(nav_slot_at(b, s.x + s.w - 0.5, 5, d), i);
            }
            assert_eq!(nav_slot_at(b, b.x + 1.0, 5, d), 0);
            assert_eq!(nav_slot_at(b, b.x + b.w - 1.0, 5, d), 4);
        }
    }

    #[test]
    fn a_label_sits_in_the_middle_of_its_button() {
        for d in [1.0_f32, 2.0] {
            for h_dp in [HEADER_CONTROL_H_DP, BUTTON_H_DP, CHIP_H_DP, PRIMARY_H_DP] {
                let b = button_rect(400.0 * d, 30.0 * d, 80.0 * d, h_dp, d);
                assert!((b.y + b.h * 0.5 - 30.0 * d).abs() < 0.01);
                for em in [12.0_f32, 13.0, 16.0] {
                    let base = label_baseline(b.y, b.h, em * d);
                    let (top, bottom) = (base - CAP_HEIGHT * em * d, base);
                    assert!((((top + bottom) * 0.5) - (b.y + b.h * 0.5)).abs() < 0.01);
                }
            }
        }
        assert_eq!(button_rect(100.0, 20.0, 60.0, 36.0, 1.0), Rect::new(40.0, 2.0, 60.0, 36.0));
    }

    #[test]
    fn button_heights_follow_the_three_sizes() {
        assert_eq!([HEADER_CONTROL_H_DP, BUTTON_H_DP, CHIP_H_DP, PRIMARY_H_DP], [40.0, 36.0, 36.0, 54.0]);
        assert_eq!(button_width(30.0, 64.0, 1.0), 64.0);
        assert_eq!(button_width(100.0, 64.0, 1.0), 116.0);
    }

    #[test]
    fn a_long_description_gets_two_lines_and_the_row_grows() {
        // 13 dp text on a phone row with 190 dp for the words.
        assert_eq!(desc_lines("Show only titles with downloaded chapters", 13.0, 190.0), 2);
        assert_eq!(desc_lines("Keep reading anywhere", 13.0, 190.0), 1);
        assert_eq!(row_height_dp(58.0, 1, 17.0), 58.0);
        assert_eq!(row_height_dp(58.0, 2, 17.0), 75.0);
    }
}
