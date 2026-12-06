//! Deep list pages whose items are independent (Languages, Categories): on a wide computer
//! window the rows flow into equal columns, row by row, each tile at least 380 dp. One
//! column is the single list it was.

use super::*;
use ui_flow as fl;

impl AppState {
    /// The gap between columns and between cards: 16 dp on the wide touch layout, 12 dp on a
    /// computer's window.
    pub(crate) fn cols_gap(&self) -> f32 {
        if self.wide_touch() { fl::TOUCH_GAP_DP * self.density } else { fl::GAP_DP * self.density }
    }

    /// `(columns, a tile's width)`: a tile is the row less Modern's margin each side.
    pub fn deep_columns(&self) -> (usize, f32) {
        let d = self.density;
        let inset = ui_parts::card_inset_dp(self.modern()) * d;
        let inner = (self.content_width() - 2.0 * inset).max(1.0);
        // The wide touch layout's Downloads: two columns (three on a wide tablet).
        if self.wide_touch() && self.screen == Screen::Downloads {
            return fl::touch_columns(inner, d);
        }
        if !self.desktop || !self.modern() || self.side_frame() <= 0.0 || !matches!(self.screen, Screen::Languages | Screen::Categories | Screen::Downloads) {
            return (1, inner);
        }
        fl::flow(inner, fl::DEEP_COL_MIN_DP * d, fl::GAP_DP * d)
    }

    /// Where row `i` is on the page, from the list's top before scrolling: its frame across the
    /// page `(left, width)` and its top. A frame has Modern's margin each side, so the sums
    /// that place a row in the page place it in its column.
    pub fn deep_cell(&self, i: usize, row_h: f32) -> (f32, f32, f32) {
        let d = self.density;
        let (cols, col_w) = self.deep_columns();
        if cols < 2 {
            return (self.content_left(), self.content_width(), i as f32 * row_h);
        }
        let inset = ui_parts::card_inset_dp(self.modern()) * d;
        let gap = self.cols_gap();
        (self.content_left() + fl::col_x(i % cols, col_w, gap), col_w + 2.0 * inset, (i / cols) as f32 * (row_h + gap))
    }

    /// How tall `n` rows are as they flow.
    pub fn deep_total_h(&self, n: usize, row_h: f32) -> f32 {
        let (cols, _) = self.deep_columns();
        if n == 0 {
            return 0.0;
        }
        let rows = n.div_ceil(cols);
        rows as f32 * row_h + if cols > 1 { (rows - 1) as f32 * self.cols_gap() } else { 0.0 }
    }

    /// The row at `x` and `rel_y` (from the list's top before scrolling), if any.
    pub fn deep_hit(&self, x: f32, rel_y: f32, n: usize, row_h: f32) -> Option<usize> {
        if rel_y < 0.0 {
            return None;
        }
        let (cols, _) = self.deep_columns();
        if cols < 2 {
            let i = (rel_y / row_h) as usize;
            return (i < n).then_some(i);
        }
        let gap = self.cols_gap();
        let row = (rel_y / (row_h + gap)) as usize;
        if rel_y - row as f32 * (row_h + gap) >= row_h {
            return None;
        }
        (0..cols).map(|c| row * cols + c).find(|&i| {
            let (fx, fw, _) = self.deep_cell(i, row_h);
            // Tiles overlap by their margins: the card is what a click lands on.
            let inset = ui_parts::card_inset_dp(self.modern()) * self.density;
            i < n && x >= fx + inset && x < fx + fw - inset
        })
    }
}
