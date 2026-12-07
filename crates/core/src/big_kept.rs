//! Big-screen mode: the highlight on the pages the mode keeps from the normal interface
//! (Settings, Add-ons, Downloads and so on) and on every panel, sheet and question that can
//! open over them. The things the highlight can sit on are the app's hover spots, which are
//! exactly what a click would press, so a kept page needs nothing of its own.
//!
//! The page scrolls the way the desktop's mouse wheel does it, as a pretend finger drag, so
//! its own limits, panels and lists keep working. The engine's own easing is not used here:
//! these pages move at once.
#![allow(dead_code)]

use super::big_nav;
use super::*;
use std::hash::{Hash, Hasher};

#[derive(Clone, Debug, Default)]
pub struct KeptState {}

/// How much of the band an Up or Down press with nothing further scrolls (the engine's share).
const SCROLL_SHARE: f32 = 0.6;
/// How far the frame keeps from the band's edge, at 800 high.
const MARGIN: f32 = 20.0;

fn centre(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

impl AppState {
    /// The page's visible band: from under the header to above the hints strip.
    pub(crate) fn kept_band(&self) -> (f32, f32) {
        (self.header_bottom(), self.height - self.bot_ins)
    }

    /// Where the open panel's list, or else the page, is scrolled to now.
    fn kept_scroll_pos(&self) -> f32 {
        if self.jump_open {
            self.jump_scroll
        } else if self.player.as_ref().is_some_and(|p| p.drawer_open) {
            self.player.as_ref().map_or(0.0, |p| p.drawer_scroll)
        } else if self.modal_open() {
            0.0
        } else {
            self.scroll_y
        }
    }

    /// How far the open panel's list, or else the page, can scroll.
    fn kept_scroll_max(&self) -> f32 {
        if self.jump_open {
            self.jump_max_scroll()
        } else if self.player.as_ref().is_some_and(|p| p.drawer_open) {
            self.player_drawer_max_scroll()
        } else if self.modal_open() {
            0.0
        } else {
            self.max_scroll.max(0.0)
        }
    }


    /// `rect` cut to the page's band, or None when none of it shows.
    fn kept_clip(&self, rect: Rect) -> Option<Rect> {
        let (top, bottom) = self.kept_band();
        let (y0, y1) = (rect.y.max(top), (rect.y + rect.h).min(bottom));
        (y1 - y0 > 1.0 && rect.w > 1.0).then(|| Rect::new(rect.x, y0, rect.w, y1 - y0))
    }

    /// The controls the hover spots leave out: pages whose clicks the hover list does not
    /// know. Each rect is where the page's own tap code acts (page positions, cut to the band).
    fn kept_extra_spots(&self) -> (Vec<Rect>, Vec<Rect>) {
        let d = self.density;
        let w = self.width;
        let top = self.header_bottom() - self.scroll_y;
        let mut out: Vec<Rect> = Vec::new();
        // Bars along the bottom do not scroll with the page.
        let mut bars: Vec<Rect> = Vec::new();
        let mut add = |r: Rect, out: &mut Vec<Rect>| {
            if let Some(c) = self.kept_clip(r) {
                out.push(c);
            }
        };
        match &self.screen {
            Screen::Languages => {
                let rh = LANG_ROW_H * d;
                for i in 0..self.language_rows().len() {
                    let (x, cw, y) = self.deep_cell(i, rh);
                    add(Rect::new(x, top + y, cw, rh), &mut out);
                }
            }
            Screen::Categories => {
                let rh = 58.0 * d;
                for i in 0..self.categories.len() {
                    let (x, cw, y) = self.deep_cell(i, rh);
                    add(Rect::new(x + cw - 56.0 * d, top + y, 56.0 * d, rh), &mut out);
                }
            }
            Screen::MigrateSource => {
                let (all_h, rh, tick) = (MIGRATE_ALL_ROW_H * d, 68.0 * d, 82.0 * d);
                add(Rect::new(0.0, top, w, all_h), &mut out);
                for i in 0..self.migrate_source_mangas().len() {
                    let y = top + all_h + i as f32 * rh;
                    add(Rect::new(0.0, y, w - tick, rh), &mut out);
                    add(Rect::new(w - tick, y, tick, rh), &mut out);
                }
                if !self.migrate_selected.is_empty() {
                    add(Rect::new(0.0, self.bulk_bar_top(), w, 64.0 * d), &mut bars);
                }
            }
            Screen::MigrateList => {
                let (sec, rh, tick) = (34.0 * d, 64.0 * d, 82.0 * d);
                for i in 0..self.migrate_sources().len() {
                    let y = top + sec + i as f32 * rh;
                    add(Rect::new(0.0, y, w - tick, rh), &mut out);
                    add(Rect::new(w - tick, y, tick, rh), &mut out);
                }
                if !self.migrate_sources_selected.is_empty() {
                    add(Rect::new(0.0, self.migrate_sources_bar_top(), w, 64.0 * d), &mut bars);
                }
            }
            Screen::UpdateErrors => {
                let g = self.ue_geom();
                let groups = self.update_error_groups();
                for card in self.update_error_cards() {
                    add(Rect::new(g.x, top + card.y, g.w, card.head_h), &mut out);
                    for part in &card.parts {
                        match part.kind {
                            UeKind::Hint | UeKind::Raw => {}
                            UeKind::Actions => {
                                let (retry, copy) = self.ue_buttons(part);
                                for b in std::iter::once(retry).chain(copy) {
                                    add(Rect::new(b.x, top + b.y, b.w, b.h), &mut out);
                                }
                            }
                            _ => add(Rect::new(g.x, top + part.y, g.w, part.h), &mut out),
                        }
                    }
                    let _ = &groups;
                }
            }
            Screen::SourceFilters => {
                for (ry, rh, _) in self.filter_rows() {
                    add(Rect::new(0.0, top + ry, w, rh), &mut out);
                }
                let bar = self.filters_bar_top();
                add(Rect::new(0.0, bar, w * 0.5, 64.0 * d), &mut bars);
                add(Rect::new(w * 0.5, bar, w * 0.5, 64.0 * d), &mut bars);
            }
            Screen::BulkMigrate => {
                let rh = BULK_ROW_H * d;
                if let Some(b) = self.bulk.as_ref() {
                    for (i, it) in b.items.iter().enumerate() {
                        if matches!(it.state, BulkState::Migrating | BulkState::Done) {
                            continue;
                        }
                        let y = top + i as f32 * rh;
                        add(Rect::new(0.0, y, 56.0 * d, rh), &mut out);
                        add(Rect::new(56.0 * d, y, w - 56.0 * d, rh), &mut out);
                    }
                }
                let bar = self.bulk_bar_top();
                add(Rect::new(0.0, bar, w * 0.5, 64.0 * d), &mut bars);
                add(Rect::new(w * 0.5, bar, w * 0.5, 64.0 * d), &mut bars);
            }
            Screen::Extensions => {
                if let Some(p) = self.repo_paste_rect() {
                    add(p, &mut out);
                }
                for i in 0..self.repos.len() {
                    add(self.repo_refresh_rect(i), &mut out);
                    add(self.repo_remove_rect(i), &mut out);
                }
            }
            Screen::Translations => {
                for i in 0..self.translate_runs.len() {
                    add(self.tl_run_rect(i), &mut out);
                }
            }
            Screen::TranslationLog => {
                for (r, _, _) in self.translate_log_buttons() {
                    add(r, &mut out);
                }
            }
            Screen::TranslateModels => {
                let rh = TL_MODEL_ROW_H * d;
                for (i, row) in self.translate_model_rows().iter().enumerate() {
                    if matches!(row, ModelRow::Typed | ModelRow::Model { .. }) {
                        add(Rect::new(0.0, top + i as f32 * rh, w, rh), &mut out);
                    }
                }
            }
            Screen::TranslateLanguages => {
                let rh = TL_MODEL_ROW_H * d;
                for i in 0..self.translate_language_rows().len() {
                    add(Rect::new(0.0, top + i as f32 * rh, w, rh), &mut out);
                }
            }
            Screen::Downloads => {
                if let Some((clear, retry_all)) = self.downloads_header_actions() {
                    add(clear, &mut out);
                    add(retry_all, &mut out);
                }
                for at in self.downloads_view().rows.iter() {
                    if let DlRow::Job(_) = at.row {
                        let (x, cw) = at.cell.unwrap_or((self.content_left(), if self.modern() { self.content_width() } else { self.history_row_w().min(self.content_width()) }));
                        add(Rect::new(x, top + at.y, cw, at.h), &mut out);
                    }
                }
            }
            _ => {}
        }
        (out, bars)
    }

    /// A control that does not scroll with the page: one that starts above the band (the
    /// header and the History side column) and the bars along the bottom.
    pub(crate) fn kept_is_pinned(&self, r: Rect) -> bool {
        let (top, _) = self.kept_band();
        r.y < top - 0.5 || (self.modal_shape().is_none() && self.kept_extra_spots().1.iter().any(|b| b.x == r.x && b.y == r.y && b.w == r.w && b.h == r.h))
    }

    /// What the highlight can sit on over any page: the hover spots (window positions), or
    /// only those inside the open panel. The Back button comes last so the first thing lit is
    /// the page's first row. The same control keeps its id as the page scrolls.
    pub(crate) fn kept_spot_targets(&self) -> Vec<Target> {
        let shift = self.frame_shift();
        let modal = self.modal_shape();
        let (top, _) = self.kept_band();
        let inner = self.kept_scroll_pos();
        let key = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (page_key(&self.screen), modal.map(|m| format!("{:?}", m.0))).hash(&mut h);
            h.finish()
        };
        let mut body: Vec<Target> = Vec::new();
        let mut back: Vec<Target> = Vec::new();
        let mut seen: Vec<[i32; 4]> = Vec::new();
        let extra = if modal.is_none() {
            let (rows, bars) = self.kept_extra_spots();
            rows.into_iter().chain(bars).collect()
        } else {
            Vec::new()
        };
        let spots = self.hover_spots_at_probe(None).into_iter().chain(extra.into_iter().map(|rect| HoverSpot { rect, tip: "" }));
        for s in spots {
            let r = s.rect;
            if r.w < 1.0 || r.h < 1.0 {
                continue;
            }
            if let Some((_, m)) = modal {
                let (cx, cy) = centre(r);
                if !m.contains(cx, cy) {
                    continue;
                }
            }
            let window = Rect::new(r.x + shift, r.y, r.w, r.h);
            let whole = [window.x.round() as i32, window.y.round() as i32, window.w.round() as i32, window.h.round() as i32];
            if seen.contains(&whole) {
                continue;
            }
            seen.push(whole);
            // A control that scrolls with the page keeps its place in the page; one in the
            // header does not move.
            let pinned = modal.is_none() && self.kept_is_pinned(Rect::new(r.x, r.y, r.w, r.h));
            let y = if pinned { window.y } else { window.y + inner };
            let mut h = std::collections::hash_map::DefaultHasher::new();
            // The height only to the nearest eight pixels from below: a control measured twice
            // gives the same id even when its size differs by a rounding.
            (key, whole[0], whole[2], y.round() as i32, (window.h / 8.0).floor() as i32).hash(&mut h);
            let t = Target { id: h.finish(), rect: window };
            if s.tip.starts_with("Back") {
                back.push(t);
            } else {
                body.push(t);
            }
        }
        body.extend(back);
        body
    }

    /// Where a tap must land to press this target's own control: the middle, unless a smaller
    /// control sits there (a row's button), then the nearest place inside it that is its own.
    pub(crate) fn kept_tap_point(&self, rect: Rect) -> (f32, f32) {
        let (cx, cy) = centre(rect);
        // A point is the control's own when a click there reaches no other hover spot.
        let own = |x: f32, y: f32| self.hover_spot_at(x, y).is_none_or(|s| s.rect == rect);
        if own(cx, cy) {
            return (cx, cy);
        }
        let mut best: Option<(f32, f32, f32)> = None;
        let steps = 12;
        for i in 0..=steps {
            for j in 0..=steps {
                let x = rect.x + 1.0 + (rect.w - 2.0).max(0.0) * i as f32 / steps as f32;
                let y = rect.y + 1.0 + (rect.h - 2.0).max(0.0) * j as f32 / steps as f32;
                let d = (x - cx).powi(2) + (y - cy).powi(2);
                if best.is_none_or(|b| d < b.2) && own(x, y) {
                    best = Some((x, y, d));
                }
            }
        }
        best.map_or((cx, cy), |b| (b.0, b.1))
    }

    /// A quick tap at the middle of a target, as a click on it.
    pub(crate) fn kept_tap(&mut self, rect: Rect, now_ms: u64, db: &MangaDb) {
        let (x, y) = self.kept_tap_point(rect);
        self.on_touch(0, x, y, now_ms, db);
        self.on_touch_up_with_vel(x, y, 0.0, 0.0, now_ms, db);
    }

    /// A hold on a target, as a long press on it; where nothing is held to, a right click.
    pub(crate) fn kept_hold(&mut self, rect: Rect, now_ms: u64, db: &MangaDb) {
        let (x, y) = self.kept_tap_point(rect);
        self.on_touch(0, x, y, now_ms, db);
        if self.long_press_pending() {
            let later = now_ms + LONG_PRESS_MS + 1;
            self.check_long_press(later);
            self.on_touch_up_with_vel(x, y, 0.0, 0.0, later, db);
        } else {
            self.on_touch(3, x, y, now_ms, db);
            self.on_secondary_click(x, y, db);
        }
    }

    /// Scrolls the way the desktop's wheel does: a pretend finger goes down in the middle of
    /// the page (of the open panel, when there is one), moves by `dy` (at least a little past the slop) and lets
    /// go with no speed. `dy` is the finger's travel: negative shows later content. Returns
    /// how far the scroll position really moved (positive: further down).
    pub(crate) fn kept_scroll_by(&mut self, dy: f32, now_ms: u64, db: &MangaDb) -> f32 {
        let before = self.kept_scroll_pos();
        let (top, bottom) = self.kept_band();
        let (x, y) = match self.modal_shape() {
            Some((_, m)) => centre(Rect::new(m.x + self.frame_shift(), m.y, m.w, m.h)),
            None => (self.window_w() / 2.0, (top + bottom) / 2.0),
        };
        // The page only follows a finger once it has gone past the touch slop, and a finger
        // that never does is a tap: so the one move is always longer than the slop (the
        // desktop's wheel does the same), and a short wish scrolls a little more.
        let min = 10.0 * self.density * 1.2 + 1.0;
        let travel = if dy.abs() < min { min * if dy < 0.0 { -1.0 } else { 1.0 } } else { dy };
        self.on_touch(0, x, y, now_ms, db);
        self.on_touch(1, x, y + travel, now_ms, db);
        self.on_touch_up_with_vel(x, y + travel, 0.0, 0.0, now_ms, db);
        self.kept_scroll_pos() - before
    }

    pub(crate) fn kept_scroll(&mut self, dy: f32, now_ms: u64, db: &MangaDb) {
        self.kept_scroll_by(dy, now_ms, db);
    }

    /// The target in `fresh` that is the same control as `old` once the page moved by `moved`
    /// (positive: scrolled down). A control cut by the band has only one edge that stays put,
    /// so either edge may match. Else the nearest.
    fn kept_same_control(old: Rect, moved: f32, fresh: &[Target]) -> Option<Target> {
        let (top, bottom) = (old.y - moved, old.y + old.h - moved);
        let cost = |t: &Target| {
            if (t.rect.x - old.x).abs() > 2.0 || (t.rect.w - old.w).abs() > 2.0 {
                return f32::MAX;
            }
            (t.rect.y - top).abs().min((t.rect.y + t.rect.h - bottom).abs())
        };
        let best = fresh.iter().min_by(|a, b| cost(a).total_cmp(&cost(b)))?;
        if cost(best) < 2.0 {
            return Some(*best);
        }
        let (cx, cy) = centre(Rect::new(old.x, old.y - moved, old.w, old.h));
        fresh.iter().min_by(|a, b| {
            let d = |t: &Target| {
                let (x, y) = centre(t.rect);
                (x - cx).powi(2) + (y - cy).powi(2)
            };
            d(a).total_cmp(&d(b))
        }).copied()
    }

    fn kept_focus_on(&mut self, t: Target) {
        self.big.focus = Some(t.id);
        self.big.focus_rect = t.rect;
    }

    /// Scrolls until the highlighted control shows whole with a margin round it (a control the
    /// band cut is still found by its edge), as far as the page can scroll.
    fn kept_settle(&mut self, mut t: Target, now_ms: u64, db: &MangaDb) {
        let (top, bottom) = self.kept_band();
        let pad = MARGIN * self.bs_scale();
        for _ in 0..24 {
            let r = t.rect;
            if self.modal_shape().is_none() && self.kept_is_pinned(Rect::new(r.x - self.frame_shift(), r.y, r.w, r.h)) {
                break;
            }
            let over_bottom = r.y + r.h + pad - bottom;
            let over_top = top + pad - r.y;
            let max = self.kept_scroll_max();
            let pos = self.kept_scroll_pos();
            let want = if over_top > 0.0 && (over_bottom <= 0.0 || r.h + 2.0 * pad > bottom - top) {
                // Above the band, or taller than it: show its top.
                if pos <= 0.5 { break }
                over_top
            } else if over_bottom > 0.0 {
                if pos >= max - 0.5 { break }
                -over_bottom
            } else {
                break;
            };
            // Scrolling up asks for a downward finger.
            let moved = self.kept_scroll_by(want, now_ms, db);
            if moved.abs() < 0.5 {
                break;
            }
            let fresh = self.kept_spot_targets();
            match Self::kept_same_control(r, moved, &fresh) {
                Some(n) => t = n,
                None => break,
            }
            self.kept_focus_on(t);
        }
        self.kept_focus_on(t);
    }

    /// A direction: the nearest control that way; with none, the page scrolls and the
    /// highlight goes to the first control the scroll brings that way. At the end of the
    /// page it stays where it is.
    fn kept_move(&mut self, d: Dir, now_ms: u64, db: &MangaDb) {
        let cur = self.big_focus_target();
        let targets = self.kept_spot_targets();
        if let Some(cur) = cur {
            let rects: Vec<Rect> = targets.iter().map(|t| t.rect).collect();
            if let Some(i) = big_nav::step(cur.rect, d, &rects) {
                let t = targets[i];
                self.kept_focus_on(t);
                self.kept_settle(t, now_ms, db);
                return;
            }
        }
        let sign = match d {
            Dir::Down => 1.0,
            Dir::Up => -1.0,
            _ => return,
        };
        let (top, bottom) = self.kept_band();
        let moved = self.kept_scroll_by(-sign * SCROLL_SHARE * (bottom - top), now_ms, db);
        if moved.abs() < 0.5 {
            return;
        }
        let fresh = self.kept_spot_targets();
        let Some(cur) = cur else { return };
        let from = Rect::new(cur.rect.x, cur.rect.y - moved, cur.rect.w, cur.rect.h);
        let rects: Vec<Rect> = fresh.iter().map(|t| t.rect).collect();
        let pick = big_nav::step(from, d, &rects).map(|i| fresh[i]).or_else(|| Self::kept_same_control(cur.rect, moved, &fresh));
        if let Some(t) = pick {
            self.kept_focus_on(t);
            self.kept_settle(t, now_ms, db);
        }
    }

    /// LT and RT: a screenful up or down; the highlight goes to the control nearest where it
    /// was on the screen.
    fn kept_page_jump(&mut self, down: bool, now_ms: u64, db: &MangaDb) {
        let cur = self.big_focus_target();
        let (top, bottom) = self.kept_band();
        let moved = self.kept_scroll_by(if down { -(bottom - top) } else { bottom - top }, now_ms, db);
        if moved.abs() < 0.5 {
            return;
        }
        let Some(cur) = cur else { return };
        let (px, py) = centre(cur.rect);
        let fresh = self.kept_spot_targets();
        let near = fresh.iter().min_by(|a, b| {
            let d = |t: &Target| {
                let (x, y) = centre(t.rect);
                (x - px).powi(2) + (y - py).powi(2)
            };
            d(a).total_cmp(&d(b))
        });
        if let Some(t) = near.copied() {
            self.kept_focus_on(t);
            self.kept_settle(t, now_ms, db);
        }
    }

    pub(crate) fn bs_kept_targets(&self) -> Vec<Target> {
        self.kept_spot_targets()
    }

    /// Buttons for a kept page: A presses what the frame is on, Y holds on it, directions
    /// move it (and scroll at the edge), LT and RT turn a screenful. B and the rest are the
    /// common routing's.
    pub(crate) fn bs_kept_press(&mut self, b: PadButton, now_ms: u64, db: &MangaDb) -> bool {
        match b {
            PadButton::A => match self.big_focus_target() {
                Some(t) => {
                    self.kept_tap(t.rect, now_ms, db);
                    true
                }
                None => false,
            },
            PadButton::Y => match self.big_focus_target() {
                Some(t) => {
                    self.kept_hold(t.rect, now_ms, db);
                    true
                }
                None => false,
            },
            // Back with a panel open closes the panel: the common routing only counts a change
            // of page, so it would call that unused and let the host go back a page as well.
            PadButton::B if self.modal_open() => {
                self.handle_back(db);
                true
            }
            PadButton::Pad(d) => {
                self.kept_move(d, now_ms, db);
                true
            }
            PadButton::LT => {
                self.kept_page_jump(false, now_ms, db);
                true
            }
            PadButton::RT => {
                self.kept_page_jump(true, now_ms, db);
                true
            }
            _ => false,
        }
    }

    pub(crate) fn bs_kept_hints(&self) -> Vec<(PadButton, &'static str)> {
        vec![(PadButton::A, "Select"), (PadButton::B, "Back")]
    }

    pub(crate) fn bs_kept_scroll_room(&self) -> ScrollRoom {
        let (top, bottom) = self.kept_band();
        ScrollRoom { max: self.kept_scroll_max(), area: Rect::new(0.0, top, self.window_w(), bottom - top) }
    }
}
