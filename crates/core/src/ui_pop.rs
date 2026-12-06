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
}

impl AppState {
    /// Lists from a control are glass in Modern with Frosted glass on; Classic and Frosted glass
    /// off keep their plain lists (and their dim).
    pub fn pop_glass(&self) -> bool {
        self.modern() && self.settings.frosted_glass
    }

    /// A glass list is open (a Settings row's list).
    fn pop_open(&self) -> bool {
        self.pop_glass() && (self.choice_menu.is_some() || self.cover_menu.is_some())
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
                PopLine { rect: r, label, on: i == cur, note, act: None, danger: false, rule_before: false }
            })
            .collect();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            (c as u32, row.y.to_bits(), self.width.to_bits(), self.height.to_bits()).hash(&mut hs);
            hs.finish()
        };
        Some(PopView { key, source, rect, lines, cover: None, tight_rules: true, dim: false })
    }

    /// The open glass menu, whoever opened it.
    fn pop_live(&self) -> Option<PopView> {
        if self.choice_menu.is_some() {
            self.choice_glass()
        } else {
            self.cover_glass()
        }
    }

    /// The held cover's menu as the shared glass menu: it grows out of the cover's edge nearest
    /// to it, while the cover itself lifts from its grid place to the preview place.
    pub(crate) fn cover_glass(&self) -> Option<PopView> {
        let menu = self.cover_menu.as_ref()?;
        let l = &menu.layout;
        let d = self.density;
        let (cover, source) = match &menu.target {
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
            MenuFor::Picked => (None, menu.from),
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
            (1u8, menu.from.x.to_bits(), menu.from.y.to_bits(), menu.categories, self.width.to_bits(), self.height.to_bits()).hash(&mut hs);
            hs.finish()
        };
        Some(PopView { key, source, rect: l.menu, lines, cover, tight_rules: false, dim: true })
    }

    /// The lifted cover as it is now: from its grid place to the preview place with the menu's
    /// spring (a little past it on the way, as the menu is). Reduce motion has it in place.
    pub fn pop_cover_now(&self, v: &PopView) -> Option<Rect> {
        let c = v.cover.as_ref()?;
        if self.motion.reduced {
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
        let (a, t) = (v.source, v.rect);
        menu_shape(self.motion.pop.x, self.motion.reduced, [a.x, a.y, a.w, a.h], a.h * 0.5, [t.x, t.y, t.w, t.h], gp::MENU_GROWN_R_DP * d)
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
