//! Big-screen mode: the highlight glue. Keeps the focus across relayouts, moves it, eases the
//! scroll to keep it in view, and turns taps, drags and the wheel into the same moves.

use super::big_nav;
use super::*;
use std::hash::{Hash, Hasher};

/// What the highlight engine remembers between calls.
#[derive(Clone, Debug, Default)]
pub struct NavState {
    /// A finger or mouse button is down: where it began, where it last was, and whether it is a drag.
    pub(crate) touch: Option<(f32, f32, f32, bool)>,
    /// The step hooks said something is still moving.
    pub(crate) hooks_moving: bool,
    /// The page's key, and where the highlight was on it, while a layer is open over it.
    pub(crate) under: Option<(u64, Option<u64>, Rect)>,
    #[cfg(any(test, feature = "samples"))]
    pub(crate) test_room: Option<ScrollRoom>,
}

/// How far past the edge of the room the highlight keeps from it, at 800 high.
const REVEAL_PAD: f32 = 20.0;
/// A down or up press with nothing further scrolls this share of the room's height.
const SCROLL_SHARE: f32 = 0.6;
/// A touch that moves more than this (at 800 high) is a drag, not a click.
const DRAG_SLOP: f32 = 10.0;

impl AppState {
    /// Names the page and layer the highlight is on, so a new page can start at its first target.
    pub(crate) fn big_focus_key(&self) -> u64 {
        self.big_focus_key_for(self.big_layer())
    }

    pub(crate) fn big_focus_key_for(&self, layer: Option<BigLayer>) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}|{:?}", self.screen, layer).hash(&mut h);
        h.finish()
    }

    /// The scroll room, or the test's own.
    pub(crate) fn big_room(&self) -> ScrollRoom {
        #[cfg(any(test, feature = "samples"))]
        if let Some(r) = self.big.nav.test_room {
            return r;
        }
        self.big_scroll_room()
    }

    pub(crate) fn big_focus_on(&mut self, t: Target) {
        self.big.focus = Some(t.id);
        self.big.focus_rect = t.rect;
        self.big.focus_page = self.big_focus_key();
    }

    /// The targets as they will sit once the page has finished scrolling to `scroll_to`.
    fn big_targets_at_rest(&mut self) -> Vec<Target> {
        let shown = self.big.scroll;
        self.big.scroll = self.big.scroll_to;
        let t = self.big_targets();
        self.big.scroll = shown;
        t
    }

    /// The highlighted target now: the first on a new page, else the same one by id, else the
    /// one nearest where the highlight was. None only when the page has no targets.
    pub fn big_focus_target(&mut self) -> Option<Target> {
        self.big_settle_scroll();
        let targets = self.big_targets();
        let key = self.big_focus_key();
        if targets.is_empty() {
            if self.big_layer().is_none() {
                self.big.nav.under = None;
            }
            self.big.focus = None;
            self.big.focus_page = key;
            return None;
        }
        // A layer (options, the side menu, the keyboard) opened over the page: remember where
        // the highlight was, and put it back there when the layer closes.
        if self.big.focus_page != key {
            let base = self.big_focus_key_for(None);
            if self.big_layer().is_some() {
                if self.big.focus_page == base && self.big.focus.is_some() && self.big.nav.under.is_none() {
                    self.big.nav.under = Some((base, self.big.focus, self.big.focus_rect));
                }
            } else {
                match self.big.nav.under.take() {
                    Some((k, focus, rect)) if k == key => {
                        self.big.focus = focus;
                        self.big.focus_rect = rect;
                        self.big.focus_page = key;
                    }
                    _ => {}
                }
            }
        }
        if self.big_page() == Some(BigPage::Title) && self.big_layer().is_none() {
            self.bs_title_refocus(&targets, key);
        }
        self.big_track_panel_step(key);
        let mut fell = false;
        let pick = if self.big.focus_page != key || self.big.focus.is_none() {
            targets[0]
        } else if let Some(t) = targets.iter().find(|t| Some(t.id) == self.big.focus) {
            *t
        } else {
            fell = true;
            let (fx, fy) = (self.big.focus_rect.x + self.big.focus_rect.w / 2.0, self.big.focus_rect.y + self.big.focus_rect.h / 2.0);
            let dist = |t: &Target| {
                let (dx, dy) = (t.rect.x + t.rect.w / 2.0 - fx, t.rect.y + t.rect.h / 2.0 - fy);
                dx * dx + dy * dy
            };
            *targets.iter().min_by(|a, b| dist(a).total_cmp(&dist(b))).unwrap()
        };
        self.big_focus_on(pick);
        if fell {
            // The lit target went (a list changed): the one that took its place is shown.
            let room = self.big_room();
            self.big_reveal(pick.rect, room);
        }
        Some(pick)
    }

    /// The tracking sheet's pages, a search over it, a sign-in or a question are panels one over
    /// the other: a panel that opens starts on its first control, and when it closes the
    /// highlight goes back to what was lit under it.
    fn big_track_panel_step(&mut self, key: u64) {
        let t = &self.tracking;
        let busy = t.sheet.is_some() || t.search.is_some() || t.signing_in.is_some() || t.sign_in_failed.is_some() || t.question.is_some();
        let now = if busy {
            self.modal_shape().map(|m| m.0).filter(|k| matches!(k, ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch | ModalKind::TrackSignIn | ModalKind::TrackQuestion))
        } else {
            None
        };
        let was = self.big.kept.track_panel;
        if now == was {
            return;
        }
        self.big.kept.track_panel = now;
        let under = &mut self.big.kept.track_under;
        // Back to a panel (or the page) that is lower in the stack: its place comes back.
        let at = if now.is_none() { (!under.is_empty()).then_some(0) } else { under.iter().rposition(|u| u.0 == now) };
        if let Some(i) = at {
            let (_, focus, rect) = under[i];
            under.truncate(i);
            self.big.focus = focus;
            self.big.focus_rect = rect;
            self.big.focus_page = key;
        } else if now.is_some() {
            under.push((was, self.big.focus, self.big.focus_rect));
            self.big.focus = None;
        }
    }

    /// False means a deliberate edge: nothing lies that way and the page cannot scroll further.
    pub fn big_move(&mut self, d: Dir) -> bool {
        if self.big_page() == Some(BigPage::Title) {
            if let Some(moved) = self.bs_title_move(d) {
                return moved;
            }
        }
        let room = self.big_room();
        self.big_move_in(d, room)
    }

    fn big_move_in(&mut self, d: Dir, room: ScrollRoom) -> bool {
        let Some(cur) = self.big_focus_target() else { return false };
        let targets = self.big_targets();
        let rects: Vec<Rect> = targets.iter().map(|t| t.rect).collect();
        if let Some(i) = big_nav::step(cur.rect, d, &rects) {
            let t = targets[i];
            self.big_focus_on(t);
            let a = room.area;
            if t.rect.x >= a.x && t.rect.x + t.rect.w <= a.x + a.w {
                self.big_reveal(t.rect, room);
            }
            return true;
        }
        // Nothing that way on screen: a page that can scroll that way shows more and tries again.
        let sign = match d {
            Dir::Down => 1.0,
            Dir::Up => -1.0,
            _ => return false,
        };
        let from_to = self.big.scroll_to;
        let to = (from_to + sign * SCROLL_SHARE * room.area.h).clamp(0.0, room.max.max(0.0));
        if to == from_to {
            return false;
        }
        let moved = cur.rect.y + (self.big.scroll - to);
        self.big.scroll_to = to;
        let fresh = self.big_targets_at_rest();
        let from = Rect::new(cur.rect.x, moved, cur.rect.w, cur.rect.h);
        let rects: Vec<Rect> = fresh.iter().map(|t| t.rect).collect();
        if let Some(i) = big_nav::step(from, d, &rects) {
            let t = fresh[i];
            self.big_focus_on(t);
            self.big_reveal_at_rest(t.rect, room);
        }
        true
    }

    /// Scrolls (eased) just enough to keep `r`, a rect at the page's current position, inside the
    /// room with a margin.
    pub fn big_reveal(&mut self, r: Rect, room: ScrollRoom) {
        let shift = self.big.scroll - self.big.scroll_to;
        self.big_reveal_at_rest(Rect::new(r.x, r.y + shift, r.w, r.h), room);
    }

    /// Like `big_reveal` for a rect already measured where the page will have come to rest.
    fn big_reveal_at_rest(&mut self, r: Rect, room: ScrollRoom) {
        let pad = REVEAL_PAD * self.bs_scale();
        let a = room.area;
        let over_bottom = r.y + r.h + pad - (a.y + a.h);
        let over_top = (a.y + pad) - r.y;
        let mut to = self.big.scroll_to;
        if over_bottom > 0.0 && over_top > 0.0 {
            // Taller than the room: show its top.
            to -= over_top;
        } else if over_bottom > 0.0 {
            to += over_bottom;
        } else if over_top > 0.0 {
            to -= over_top;
        }
        self.big.scroll_to = to.clamp(0.0, room.max.max(0.0));
    }

    /// LT and RT: a screenful up or down; the highlight goes to the target nearest where it
    /// was on the screen.
    pub fn big_page_jump(&mut self, down: bool) -> bool {
        let room = self.big_room();
        self.big_page_jump_in(down, room)
    }

    fn big_page_jump_in(&mut self, down: bool, room: ScrollRoom) -> bool {
        self.big_settle_scroll();
        let old = self.big.scroll_to;
        let to = (old + if down { room.area.h } else { -room.area.h }).clamp(0.0, room.max.max(0.0));
        if to == old {
            return false;
        }
        let cur = self.big_focus_target();
        self.big.scroll_to = to;
        if let Some(cur) = cur {
            let (px, py) = (cur.rect.x + cur.rect.w / 2.0, cur.rect.y + cur.rect.h / 2.0 + (self.big.scroll - old));
            let fresh = self.big_targets_at_rest();
            let dist = |t: &Target| {
                let (dx, dy) = (t.rect.x + t.rect.w / 2.0 - px, t.rect.y + t.rect.h / 2.0 - py);
                dx * dx + dy * dy
            };
            if let Some(t) = fresh.iter().min_by(|a, b| dist(a).total_cmp(&dist(b))) {
                self.big_focus_on(*t);
            }
        }
        true
    }

    /// A click or tap: the target under the point gets the highlight, then A is pressed.
    pub fn big_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) -> bool {
        if !self.big_on() {
            return false;
        }
        self.big.last_input = BigInput::Pointer;
        self.big_settle_scroll();
        let Some(t) = self.big_targets().into_iter().find(|t| t.rect.contains(x, y)) else { return false };
        self.big_focus_on(t);
        self.big_press(PadButton::A, now_ms, db)
    }

    /// The mouse wheel: scrolls the page, kept inside its range. True when it moved.
    pub fn big_wheel(&mut self, dy: f32) -> bool {
        if !self.big_on() {
            return false;
        }
        self.big_settle_scroll();
        let room = self.big_room();
        let before = self.big.scroll_to;
        self.big.scroll_to = (before - dy).clamp(0.0, room.max.max(0.0));
        self.big.scroll_to != before
    }

    /// kind: 0 down, 1 move, 2 up. A press that moves far becomes a drag that carries the page
    /// with the finger (the desktop wheel arrives as such drags); one that stays is a click.
    pub fn big_touch(&mut self, kind: i32, x: f32, y: f32, now_ms: u64, db: &MangaDb) -> bool {
        if !self.big_owns_input() {
            return false;
        }
        self.big_settle_scroll();
        match kind {
            0 => self.big.nav.touch = Some((x, y, y, false)),
            1 => {
                if let Some((sx, sy, ly, drag)) = self.big.nav.touch {
                    let slop = DRAG_SLOP * self.bs_scale();
                    let drag = drag || (x - sx).hypot(y - sy) > slop;
                    if drag {
                        let max = self.big_room().max.max(0.0);
                        let dy = y - ly;
                        self.big.scroll = (self.big.scroll - dy).clamp(0.0, max);
                        self.big.scroll_to = (self.big.scroll_to - dy).clamp(0.0, max);
                    }
                    self.big.nav.touch = Some((sx, sy, y, drag));
                }
            }
            _ => {
                if let Some((_, _, _, drag)) = self.big.nav.touch.take() {
                    if !drag {
                        self.big_tap(x, y, now_ms, db);
                    }
                }
            }
        }
        true
    }

    /// One display step: the scroll eases toward where it should be (at once under Reduce
    /// motion), then the pages' own motion moves on.
    pub(crate) fn big_step(&mut self, dt: f32) {
        if !self.big_on() {
            self.big.nav.hooks_moving = false;
            return;
        }
        self.big_settle_scroll();
        let (s, to) = (self.big.scroll, self.big.scroll_to);
        if self.reduced_motion() {
            self.big.scroll = to;
        } else {
            let next = s + (to - s) * (1.0 - (-dt / 0.06).exp());
            self.big.scroll = if (to - next).abs() < 0.5 { to } else { next };
        }
        let grid = self.bs_grid_step(dt);
        let media = self.bs_media_step(dt);
        self.big.nav.hooks_moving = grid || media;
    }

    pub(crate) fn big_moving(&self) -> bool {
        self.big_on() && (self.big.scroll != self.big.scroll_to || self.big.nav.hooks_moving)
    }
}
