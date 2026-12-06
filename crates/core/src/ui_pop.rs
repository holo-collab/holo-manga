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
}

/// The menu as drawn: what it grew from, its finished place, its lines.
#[derive(Clone, Debug, PartialEq)]
pub struct PopView {
    /// Which list this is (told apart so a reopened list is made again).
    pub key: u64,
    pub source: Rect,
    pub rect: Rect,
    pub lines: Vec<PopLine>,
}

impl AppState {
    /// Lists from a control are glass in Modern with Frosted glass on; Classic and Frosted glass
    /// off keep their plain lists (and their dim).
    pub fn pop_glass(&self) -> bool {
        self.modern() && self.settings.frosted_glass
    }

    /// A glass list is open (a Settings row's list).
    fn pop_open(&self) -> bool {
        self.pop_glass() && self.choice_menu.is_some()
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
        let side = gp::SIDE_DP * d;
        let hi = (self.width - w - side).max(side);
        let x = x_pref.clamp(x_lo.min(hi), hi);
        let top = self.top_ins + 8.0 * d;
        let bottom = if self.floating_bar() { self.bottom_bar_top() } else { self.height - self.bot_ins } - 8.0 * d;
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
        let w = (240.0 * d).min(self.width - 2.0 * side);
        let notes: Vec<Option<String>> = (0..labels.len()).map(|i| self.choice_blocked(c, i).map(|a| a.needs_line())).collect();
        let heights: Vec<f32> = notes.iter().map(|n| (gp::MENU_ITEM_H_DP + if n.is_some() { 30.0 } else { 0.0 }) * d).collect();
        let h = heights.iter().sum::<f32>() + 2.0 * gp::MENU_PAD_Y_DP * d;
        let x_lo = (self.content_left() + 8.0 * d).max(side);
        let rect = self.place_menu(source, source.x + source.w - w, x_lo, w, h);
        let mut top = rect.y + gp::MENU_PAD_Y_DP * d;
        let lines = labels
            .into_iter()
            .zip(notes)
            .enumerate()
            .map(|(i, (label, note))| {
                let r = Rect::new(rect.x, top, rect.w, heights[i]);
                top += heights[i];
                PopLine { rect: r, label, on: i == cur, note }
            })
            .collect();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            (c as u32, row.y.to_bits(), self.width.to_bits(), self.height.to_bits()).hash(&mut hs);
            hs.finish()
        };
        Some(PopView { key, source, rect, lines })
    }

    /// The glass list to draw: the open one, or the one that is closing.
    pub fn pop_view(&self) -> Option<PopView> {
        if self.pop_open() {
            return self.choice_glass();
        }
        if !self.pop_glass() {
            return None;
        }
        self.pop_ghost.clone()
    }

    /// The list's shape right now (the title menu's growth: see `motion::menu_shape`).
    pub fn pop_shape(&self, v: &PopView) -> MenuShape {
        let d = self.density;
        let (a, t) = (v.source, v.rect);
        menu_shape(self.motion.pop.x, self.motion.reduced, [a.x, a.y, a.w, a.h], a.h * 0.5, [t.x, t.y, t.w, t.h], gp::MENU_GROWN_R_DP * d)
    }

    /// Keeps a picture of the open list, so it can shrink back when it closes.
    pub(crate) fn keep_pop_ghost(&mut self) {
        if !self.pop_open() {
            return;
        }
        if let Some(v) = self.choice_glass() {
            if self.pop_ghost.as_ref().is_none_or(|g| g.key != v.key || g.rect != v.rect) {
                self.pop_ghost = Some(v);
            } else if let Some(g) = self.pop_ghost.as_mut() {
                // The tick follows the value that is set.
                g.lines = v.lines;
            }
        }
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
        if self.motion.reduced {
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
