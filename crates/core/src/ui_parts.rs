//! The shared parts every screen is built from: the margins, the three kinds of button, the
//! header and chip heights, the rows with a grey line under the name, and the floating
//! bottom bar. The numbers live here once; drawing and taps both read them, so what is
//! drawn is what can be tapped. All sizes are in dp (multiply by the density).

use manga_draw::Rect;

/// The side margin of titles, chips, cards and grids on a phone.
pub const MARGIN_DP: f32 = 16.0;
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
/// `pad` margins and at least `gap` between covers. Covers stay 140 to 160 dp wide: as many
/// columns as fit at 140, and any room left over beyond 160 is shared evenly between the
/// gaps.
pub fn desktop_grid(avail: f32, d: f32, pad: f32, gap: f32) -> (usize, f32, f32) {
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

/// How far in from each end of the floating bar the slots start.
pub const NAV_SIDE_PAD_DP: f32 = 6.0;

/// The slot of tab `i` of `n` in the floating bar: five equal slots, a 6 dp padding at each
/// end. The slot is also the tap rectangle.
pub fn nav_slot(bar: Rect, i: usize, n: usize, d: f32) -> Rect {
    let pad = NAV_SIDE_PAD_DP * d;
    let w = (bar.w - 2.0 * pad) / n as f32;
    Rect::new(bar.x + pad + i as f32 * w, bar.y, w, bar.h)
}

/// Which tab a tap at `x` lands on.
pub fn nav_slot_at(bar: Rect, x: f32, n: usize, d: f32) -> usize {
    let pad = NAV_SIDE_PAD_DP * d;
    let w = (bar.w - 2.0 * pad) / n as f32;
    (((x - bar.x - pad) / w).floor().max(0.0) as usize).min(n - 1)
}

/// The highlight behind the chosen tab: a pill hugging its content (icon over label, 7 dp
/// above and below, 10 dp each side), centred in the slot and inside the bar.
pub fn nav_highlight(slot: Rect, bar: Rect, content_w: f32, d: f32) -> Rect {
    let w = (content_w + 20.0 * d).min(slot.w);
    let h = (NAV_ICON_DP + NAV_GAP_DP + NAV_LABEL_LINE_DP + 14.0) * d;
    let h = h.min(bar.h);
    Rect::new(slot.x + (slot.w - w) * 0.5, bar.y + (bar.h - h) * 0.5, w, h)
}

pub const NAV_ICON_DP: f32 = 22.0;
pub const NAV_GAP_DP: f32 = 3.0;
pub const NAV_LABEL_LINE_DP: f32 = 13.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(width: f32, d: f32) -> Rect {
        Rect::new(14.0 * d, 700.0, width * d - 28.0 * d, 64.0 * d)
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
    fn covers_stay_between_140_and_160_and_the_leftover_is_shared() {
        // (window, room beside the 232 dp sidebar, Modern's 16 margin and 14 gap)
        for (win, want_cols) in [(900.0_f32, 4), (1280.0, 6), (1920.0, 10), (2560.0, 15)] {
            let avail = win - 232.0;
            let (cols, w, gap) = desktop_grid(avail, 1.0, 16.0, 14.0);
            assert_eq!(cols, want_cols, "columns at {win}");
            assert!((140.0..=160.0 + 0.01).contains(&w), "cover {w} at {win}");
            assert!(gap >= 14.0 - 0.01);
            let used = 32.0 + w * cols as f32 + gap * (cols as f32 - 1.0);
            assert!((used - avail).abs() < 0.01, "fills the room at {win}");
        }
        // Classic: 8 dp margin and gaps, so one more fits at 1280.
        assert_eq!(desktop_grid(1280.0 - 232.0, 1.0, 8.0, 8.0).0, 7);
        // Few columns would otherwise swell past 160: the cover stops there.
        let (cols, w, gap) = desktop_grid(400.0, 1.0, 16.0, 14.0);
        assert_eq!(cols, 2);
        assert!(w <= 160.0 + 0.01 && gap > 14.0, "{w} {gap}");
        // A window too narrow for even one cover still gives one.
        assert_eq!(desktop_grid(100.0, 1.0, 16.0, 14.0).0, 1);
        // Density: the dp rule holds in pixels.
        let (c1, w1, _) = desktop_grid(1048.0 * 1.5, 1.5, 24.0, 21.0);
        assert_eq!(c1, 6);
        assert!(w1 / 1.5 >= 140.0 && w1 / 1.5 <= 160.01);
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
                assert!((slots[0].x - b.x - 6.0 * d).abs() < 0.01);
                assert!((b.x + b.w - (slots[4].x + slots[4].w) - 6.0 * d).abs() < 0.01);
            }
        }
    }

    #[test]
    fn the_highlight_is_inside_the_bar_and_centred_on_its_slot() {
        for width in [330.0_f32, 360.0, 412.0] {
            for d in [1.0_f32, 2.625] {
                let b = bar(width, d);
                for (i, content) in [44.0_f32, 52.0, 40.0, 46.0, 36.0].into_iter().enumerate() {
                    let s = nav_slot(b, i, 5, d);
                    let h = nav_highlight(s, b, content * d, d);
                    assert!(h.x >= b.x && h.x + h.w <= b.x + b.w && h.y >= b.y && h.y + h.h <= b.y + b.h);
                    assert!(h.x >= s.x - 0.01 && h.x + h.w <= s.x + s.w + 0.01);
                    assert!((h.x + h.w * 0.5 - (s.x + s.w * 0.5)).abs() < 0.01);
                    assert!((h.y + h.h * 0.5 - (b.y + b.h * 0.5)).abs() < 0.01);
                    // It hugs its content, 10 dp each side (less on a narrow phone, where it fills the slot).
                    assert!((h.w - ((content + 20.0) * d).min(s.w)).abs() < 0.01);
                    // It is a small pill, not the bar's whole height.
                    assert!(h.h < b.h * 0.9);
                }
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
