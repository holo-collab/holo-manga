//! The room a computer's pages use beside the side panel. A page starts right beside the panel
//! and takes the room up to a widest size; its items flow into as many equal columns as fit.
//! These are the plain sums behind that, so layout, clicks, hover lights and tests all ask
//! the same questions. Sizes are in whatever unit the caller uses (all of one kind).

use super::ui_parts::MARGIN_DP;

/// The widest a page of columns gets (dp), not counting Modern's side margins.
pub const PAGE_MAX_DP: f32 = 1560.0;
/// The widest a row or card gets on any other list page (dp).
pub const LIST_MAX_DP: f32 = 760.0;
/// The gap between columns, and between cards in a column (dp).
pub const GAP_DP: f32 = 12.0;
/// The narrowest column of each page (dp).
pub const UPDATES_COL_MIN_DP: f32 = 360.0;
pub const BROWSE_COL_MIN_DP: f32 = 300.0;
pub const MORE_COL_MIN_DP: f32 = 360.0;
pub const SETTINGS_COL_MIN_DP: f32 = 400.0;
/// Deep pages of independent items (downloads, languages, categories).
pub const DEEP_COL_MIN_DP: f32 = 380.0;
/// History shows its "Pick up where you left off" column from this page width (dp).
pub const HISTORY_SPLIT_MIN_DP: f32 = 1100.0;
/// History's list and side column are 1.6 to 1 (the list about 62% of the width), 20 dp apart.
pub const HISTORY_LIST_PARTS: f32 = 1.6;
pub const HISTORY_GAP_DP: f32 = 20.0;
/// The side column's least width.
pub const HISTORY_SIDE_MIN_DP: f32 = 300.0;

/// The least width of a column of cards in the Modern look on a computer: a comfortable row, so
/// a name and its button are never far apart. Classic keeps each page's own least width.
pub const COMFORT_COL_MIN_DP: f32 = 380.0;

/// A page's least column width: Modern's comfortable 380 (never narrower than the page's own),
/// Classic's own.
pub fn col_min_dp(modern: bool, own_dp: f32) -> f32 {
    if modern { own_dp.max(COMFORT_COL_MIN_DP) } else { own_dp }
}

/// How wide a page is on a computer: all the room beside the panel, up to `cap_dp` of cards
/// (Modern keeps its 16 dp margin at each side, inside the page).
pub fn page_width(avail: f32, d: f32, modern: bool, cap_dp: f32) -> f32 {
    let max = (cap_dp + if modern { 2.0 * MARGIN_DP } else { 0.0 }) * d;
    avail.min(max).max(1.0)
}

/// Equal columns across `inner` of room with `gap` between them, each at least `min_w`:
/// `(columns, column width)`. Always one column at least, however narrow the room.
pub fn flow(inner: f32, min_w: f32, gap: f32) -> (usize, f32) {
    let inner = inner.max(1.0);
    let cols = (((inner + gap) / (min_w + gap)).floor() as usize).max(1);
    (cols, (inner - gap * (cols as f32 - 1.0)) / cols as f32)
}

/// Where column `c` starts, from the left of the room.
pub fn col_x(c: usize, col_w: f32, gap: f32) -> f32 {
    c as f32 * (col_w + gap)
}

/// History's two parts across `inner` of room: `Some((list width, gap, side width))` when the
/// room is wide enough for the side column, else None (the list alone).
pub fn history_split(inner: f32, d: f32) -> Option<(f32, f32, f32)> {
    if inner < HISTORY_SPLIT_MIN_DP * d {
        return None;
    }
    let gap = HISTORY_GAP_DP * d;
    let list = ((inner - gap) * HISTORY_LIST_PARTS / (HISTORY_LIST_PARTS + 1.0)).round();
    let side = inner - list - gap;
    (side >= HISTORY_SIDE_MIN_DP * d).then_some((list, gap, side))
}

/// The Modern computer's History: from this room (dp of cards) the list has room for two columns
/// of comfortable width beside the pick-up column.
pub const HISTORY_SPLIT_MODERN_MIN_DP: f32 = 1172.0;
/// The pick-up column's width (dp): one comfortable column.
pub const HISTORY_SIDE_MODERN_DP: f32 = 380.0;

/// The Modern computer's History parts across `inner` of room: `Some((list width, gap, side
/// width))`. The pick-up column is one comfortable column at the right and the history's rows
/// flow into columns in the room that is left; None: the rows alone.
pub fn history_split_modern(inner: f32, d: f32) -> Option<(f32, f32, f32)> {
    if inner < HISTORY_SPLIT_MODERN_MIN_DP * d {
        return None;
    }
    let (gap, side) = (HISTORY_GAP_DP * d, HISTORY_SIDE_MODERN_DP * d);
    Some((inner - gap - side, gap, side))
}

/// Sections of the given heights in reading order, cut into `cols` runs that read down one
/// column and then the next, so the columns end about level: the cut that makes the tallest
/// column the shortest. Returns each section's column. `gap` is the space between sections.
pub fn newspaper(heights: &[f32], cols: usize, gap: f32) -> Vec<usize> {
    let n = heights.len();
    let cols = cols.clamp(1, n.max(1));
    let mut out = vec![0usize; n];
    if cols == 1 || n == 0 {
        return out;
    }
    let run = |a: usize, b: usize| -> f32 { heights[a..b].iter().sum::<f32>() + gap * (b - a).saturating_sub(1) as f32 };
    // best[c][i]: the least tallest column when the first `i` sections go in `c` columns.
    let mut best = vec![vec![f32::INFINITY; n + 1]; cols + 1];
    let mut cut = vec![vec![0usize; n + 1]; cols + 1];
    best[0][0] = 0.0;
    for c in 1..=cols {
        for i in 0..=n {
            for j in 0..=i {
                let b = best[c - 1][j].max(if i > j { run(j, i) } else { 0.0 });
                if b < best[c][i] - 0.001 {
                    best[c][i] = b;
                    cut[c][i] = j;
                }
            }
        }
    }
    let (mut i, mut c) = (n, cols);
    while c > 0 {
        let j = cut[c][i];
        for s in j..i {
            out[s] = c - 1;
        }
        i = j;
        c -= 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_takes_the_room_up_to_its_widest() {
        // Modern keeps its 16 dp margin inside the page, so the page is two margins wider.
        for (avail, want) in [(620.0_f32, 620.0), (1000.0, 1000.0), (1592.0, 1592.0), (1720.0, 1592.0), (2300.0, 1592.0)] {
            assert_eq!(page_width(avail, 1.0, true, PAGE_MAX_DP), want, "{avail}");
        }
        assert_eq!(page_width(2300.0, 1.0, false, PAGE_MAX_DP), 1560.0, "Classic rows are the page");
        assert_eq!(page_width(2300.0, 1.5, true, LIST_MAX_DP), (760.0 + 32.0) * 1.5);
    }

    #[test]
    fn columns_are_equal_at_least_the_least_and_never_none() {
        // Updates: at least 360 wide, 12 apart.
        for (inner, cols) in [(300.0_f32, 1), (588.0, 1), (732.0, 2), (1100.0, 2), (1116.0, 3), (1560.0, 4), (1596.0, 4), (2000.0, 5)] {
            let (c, w) = flow(inner, 360.0, 12.0);
            assert_eq!(c, cols, "{inner}");
            assert!(w >= 360.0 - 0.01 || c == 1, "{inner}: {w}");
            assert!((w * c as f32 + 12.0 * (c as f32 - 1.0) - inner.max(1.0)).abs() < 0.01, "fills {inner}");
        }
        assert_eq!(flow(1560.0, 360.0, 12.0).0, 4);
        assert_eq!(flow(1560.0, 300.0, 12.0).0, 5);
        assert_eq!(flow(1560.0, 400.0, 12.0).0, 3);
        assert_eq!(flow(10.0, 400.0, 12.0).0, 1);
        assert_eq!(col_x(2, 380.0, 12.0), 784.0);
    }

    #[test]
    fn history_splits_from_1100_with_the_list_at_about_62_percent() {
        assert_eq!(history_split(1099.0, 1.0), None);
        let (list, gap, side) = history_split(1100.0, 1.0).unwrap();
        assert_eq!((list, gap), (665.0, 20.0));
        assert!((list + gap + side - 1100.0).abs() < 0.01);
        assert!(side >= 300.0);
        let (list, _, side) = history_split(1560.0, 1.0).unwrap();
        assert!((list / 1560.0 - 0.62).abs() < 0.02, "{}", list / 1560.0);
        assert!(side > 300.0);
        // Scales with the density: 1100 dp at 1.5 is 1650 px.
        assert_eq!(history_split(1649.0, 1.5), None);
        assert!(history_split(1650.0, 1.5).is_some());
    }

    #[test]
    fn newspaper_columns_read_down_and_end_about_level() {
        // The Settings sections in order: rows each 44 high, a 24 label above each.
        let rows = [4.0, 3.0, 4.0, 5.0, 2.0, 2.0, 3.0, 2.0];
        let heights: Vec<f32> = rows.iter().map(|r| r * 44.0 + 24.0).collect();
        let cols = newspaper(&heights, 3, 12.0);
        assert_eq!(cols, vec![0, 0, 1, 1, 2, 2, 2, 2]);
        assert_eq!(newspaper(&heights, 1, 12.0), vec![0; 8]);
        // Two columns: the cut falls where it makes the taller one shortest.
        let two = newspaper(&heights, 2, 12.0);
        assert!(two.windows(2).all(|w| w[0] <= w[1]), "in reading order: {two:?}");
        assert_eq!(*two.last().unwrap(), 1);
        // More columns than sections: one each.
        assert_eq!(newspaper(&[10.0, 10.0], 5, 0.0), vec![0, 1]);
        assert_eq!(newspaper(&[], 3, 0.0), Vec::<usize>::new());
    }
}

/// The gap between columns of the wide touch layout (dp).
pub const TOUCH_GAP_DP: f32 = 16.0;
/// A row of the wide touch layout is never wider than this when a third column would fit (dp).
pub const TOUCH_ROW_MAX_DP: f32 = 480.0;

/// The wide touch layout's columns across `inner` of room: two, or three when two columns
/// would make a row wider than 480 dp. `(columns, column width)`; one rule for every list.
pub fn touch_columns(inner: f32, d: f32) -> (usize, f32) {
    let gap = TOUCH_GAP_DP * d;
    let inner = inner.max(1.0);
    let two = (inner - gap) / 2.0;
    let cols = if two > TOUCH_ROW_MAX_DP * d { 3 } else { 2 };
    (cols, (inner - gap * (cols as f32 - 1.0)) / cols as f32)
}
