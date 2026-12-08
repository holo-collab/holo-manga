//! Big-screen mode: the controller's buttons on the reader and the player. Their screens are
//! drawn as today; only the buttons are new, plus a highlight on the bars' buttons while the
//! bars are shown. Anything open over them (settings, a chapter or episode list, subtitles and
//! sound, versions, a question) is driven by the kept pages' routing, so the highlight stays
//! inside it until it closes.
#![allow(dead_code)]

use super::*;
use std::hash::{Hash, Hasher};

/// A jump by the left or right button in the player, in milliseconds.
const SEEK_MS: i64 = 10_000;
/// One zoom step of the triggers, and the limits of the zoom.
const ZOOM_STEP: f32 = 1.25;
const ZOOM_MAX: f32 = 4.0;
/// How fast the right stick moves a zoomed page at full tilt, in pixels a second at 800 high.
const PAN_SPEED: f32 = 1200.0;

#[derive(Clone, Debug, Default)]
pub struct MediaState {
    /// The highlight is on the bars' buttons (the bars are shown by the controller, or the
    /// controller has pressed on them).
    pub bars_focus: bool,
    /// Seconds the player's bars have had no input while they carry the highlight.
    pub(crate) idle: f32,
}

impl AppState {
    /// What the one-time reader guide asks for: a click or tap, or the button the person has
    /// been using in big-screen mode.
    pub fn reader_start_phrase(&self) -> String {
        match (self.big_on(), self.big.last_input) {
            (true, BigInput::Pad) => "Press A to start".to_string(),
            (true, BigInput::Key) => "Press Enter to start".to_string(),
            _ => format!("{} anywhere to start", if self.desktop { "Click" } else { "Tap" }),
        }
    }

    /// The bars are showing now.
    fn media_bars_shown(&self) -> bool {
        match self.big_page() {
            Some(BigPage::Reader) => self.reader.as_ref().is_some_and(|r| r.hud_visible),
            Some(BigPage::Player) => self.player.as_ref().is_some_and(|p| p.osd_visible),
            _ => false,
        }
    }

    /// The highlight is on the bars.
    fn media_bars_lit(&self) -> bool {
        self.big.media.bars_focus && self.media_bars_shown()
    }

    /// Hides the bars and their highlight (the page keeps showing).
    fn media_hide_bars(&mut self) {
        match self.big_page() {
            Some(BigPage::Reader) => {
                if let Some(r) = self.reader.as_mut() {
                    r.hud_visible = false;
                    r.hud_until = None;
                    r.hud_over = false;
                }
            }
            Some(BigPage::Player) => {
                if let Some(p) = self.player.as_mut() {
                    p.osd_visible = false;
                }
            }
            _ => {}
        }
        self.big.media.bars_focus = false;
        self.big.media.idle = 0.0;
        self.big.focus = None;
    }

    /// The bars' buttons as targets (window positions). The Back button comes last so the first
    /// thing lit is not the one that leaves. The player's time bar is one of them.
    fn media_bar_targets(&self) -> Vec<Target> {
        let shift = self.frame_shift();
        let page = self.big_page();
        let mut rects: Vec<Rect> = self.hover_spots_at_probe(None).into_iter().map(|s| s.rect).collect();
        let back = if page == Some(BigPage::Player) { self.player_back_rect() } else { self.reader_back_button() };
        if page == Some(BigPage::Player) && self.player.as_ref().is_some_and(|p| p.duration_ms > 0) {
            rects.push(self.player_seekbar_rect());
        }
        let mut body = Vec::new();
        let mut last = Vec::new();
        let mut seen: Vec<[i32; 4]> = Vec::new();
        for r in rects {
            if r.w < 1.0 || r.h < 1.0 {
                continue;
            }
            let w = Rect::new(r.x + shift, r.y, r.w, r.h);
            let whole = [w.x.round() as i32, w.y.round() as i32, w.w.round() as i32, w.h.round() as i32];
            if seen.contains(&whole) {
                continue;
            }
            seen.push(whole);
            let mut h = std::collections::hash_map::DefaultHasher::new();
            ("media-bar", page.map(|p| p as u8), whole).hash(&mut h);
            let t = Target { id: h.finish(), rect: w };
            if r == back { last.push(t) } else { body.push(t) }
        }
        body.extend(last);
        body
    }

    /// Puts the highlight on `t` (the page key is made first, so the choice sticks).
    fn media_focus_on(&mut self, t: Target) {
        self.big.focus = None;
        let _ = self.big_focus_target();
        self.big.focus = Some(t.id);
        self.big.focus_rect = t.rect;
    }

    /// Shows the bars with the highlight on `first` (else on their first button).
    fn media_show_bars(&mut self, now_ms: u64, play_first: bool) {
        match self.big_page() {
            Some(BigPage::Reader) => {
                if let Some(r) = self.reader.as_mut() {
                    r.hud_visible = true;
                    r.hud_until = None;
                }
            }
            Some(BigPage::Player) => {
                if let Some(p) = self.player.as_mut() {
                    p.osd_visible = true;
                    p.osd_until = now_ms + super::ui_player::OSD_MS;
                }
            }
            _ => return,
        }
        self.big.media.bars_focus = true;
        self.big.media.idle = 0.0;
        self.big.focus = None;
        let targets = self.media_bar_targets();
        let play = self.player_play_rect();
        let pick = if play_first { targets.iter().find(|t| t.rect.x == play.x + self.frame_shift() && t.rect.y == play.y).copied() } else { None };
        match pick.or(targets.first().copied()) {
            Some(t) => self.media_focus_on(t),
            None => self.big.media.bars_focus = false,
        }
    }

    /// Opens a panel over the page with `open`; the highlight then sits on the panel's first
    /// control, and goes back to where it was when the panel closes.
    fn media_open_panel(&mut self, open: impl FnOnce(&mut Self)) -> bool {
        let from = if self.media_bars_lit() { self.big_focus_target() } else { None };
        open(self);
        if !self.modal_open() {
            return false;
        }
        self.big.kept.opener = from.map(|t| (t.id, t.rect));
        self.big.focus = None;
        let _ = self.big_focus_target();
        true
    }

    /// The highlighted bar button was pressed (the panel it opens is handled by the caller).
    fn media_press_focused(&mut self, now_ms: u64, db: &MangaDb) -> bool {
        let Some(t) = self.big_focus_target() else { return false };
        let was_open = self.modal_open();
        let seekbar = self.big_page() == Some(BigPage::Player) && {
            let s = self.player_seekbar_rect();
            t.rect.x == s.x + self.frame_shift() && t.rect.y == s.y
        };
        if seekbar {
            return self.player_key(ReaderKey::Space, now_ms);
        }
        self.kept_tap(t.rect, now_ms, db);
        self.kept_after_panel(was_open, t);
        if self.modal_open() && !was_open {
            self.big.focus = None;
            let _ = self.big_focus_target();
        }
        true
    }

    /// Moves the player's position by `ms`, with today's seek message.
    fn media_seek(&mut self, ms: i64, now_ms: u64) -> bool {
        let Some(p) = self.player.as_mut() else { return false };
        if p.locked {
            return false;
        }
        let target = (p.position_ms + ms).clamp(0, p.duration_ms.max(0));
        p.position_ms = target;
        p.hud = Some((crate::player::Hud::Seek { target_ms: target, delta_ms: ms }, now_ms + 800));
        self.cmds.push(AppCmd::SeekPlayer { ms: target });
        true
    }

    /// Reader and player share the panel rule: anything open takes the kept routing.
    fn media_panel_open(&self) -> bool {
        self.modal_open()
    }

    pub(crate) fn bs_reader_targets(&self) -> Vec<Target> {
        if self.media_panel_open() {
            return self.bs_kept_targets();
        }
        if self.media_bars_lit() { self.media_bar_targets() } else { Vec::new() }
    }

    fn media_try_again_target(&self) -> Target {
        let r = self.player_error_button_rect();
        let w = Rect::new(r.x + self.frame_shift(), r.y, r.w, r.h);
        let whole = [w.x.round() as i32, w.y.round() as i32, w.w.round() as i32, w.h.round() as i32];
        let mut h = std::collections::hash_map::DefaultHasher::new();
        ("media-bar", Some(BigPage::Player as u8), whole).hash(&mut h);
        Target { id: h.finish(), rect: w }
    }

    pub(crate) fn bs_reader_press(&mut self, b: PadButton, now_ms: u64, db: &MangaDb) -> bool {
        if self.media_panel_open() {
            return self.bs_kept_press(b, now_ms, db);
        }
        let now = now_ms as i64;
        let lit = self.media_bars_lit();
        match b {
            PadButton::A => {
                // The first-run guide goes away with the first A.
                self.dismiss_reader_hint(db);
                if lit {
                    self.media_press_focused(now_ms, db)
                } else {
                    self.media_show_bars(now_ms, false);
                    true
                }
            }
            PadButton::B => {
                if self.media_bars_shown() {
                    self.media_hide_bars();
                    true
                } else {
                    false
                }
            }
            PadButton::Pad(d) if lit => {
                self.big_move(d);
                true
            }
            PadButton::Pad(Dir::Left) => self.reader_key(ReaderKey::Left, now, db),
            PadButton::Pad(Dir::Right) => self.reader_key(ReaderKey::Right, now, db),
            PadButton::Pad(d @ (Dir::Up | Dir::Down)) => {
                let strip = self.reader.as_ref().is_some_and(|r| r.mode == ReaderMode::Webtoon);
                strip && self.reader_key(if d == Dir::Up { ReaderKey::Up } else { ReaderKey::Down }, now, db)
            }
            PadButton::LT | PadButton::RT => {
                let Some(r) = self.reader.as_mut() else { return false };
                let to = if b == PadButton::RT { r.zoom * ZOOM_STEP } else { r.zoom / ZOOM_STEP }.clamp(1.0, ZOOM_MAX);
                let ratio = to / r.zoom;
                r.zoom = to;
                // About the middle of the screen: the shift from the middle scales with the zoom.
                r.pan_x *= ratio;
                r.pan_y *= ratio;
                self.clamp_reader_pan();
                true
            }
            // The previous chapter is the one before in reading order: the list runs newest first.
            PadButton::LB => {
                self.reader_switch_chapter(1, now, db);
                true
            }
            PadButton::RB => {
                self.reader_switch_chapter(-1, now, db);
                true
            }
            PadButton::Y => {
                self.media_open_panel(|s| s.open_reader_settings());
                true
            }
            _ => false,
        }
    }

    pub(crate) fn bs_reader_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
    pub(crate) fn bs_reader_scroll_room(&self) -> ScrollRoom { ScrollRoom { max: 0.0, area: self.big_content_rect() } }

    pub(crate) fn bs_player_targets(&self) -> Vec<Target> {
        if self.media_panel_open() {
            return self.bs_kept_targets();
        }
        if self.media_bars_lit() {
            return self.media_bar_targets();
        }
        // A failed video: its one button holds the highlight, bars or no bars.
        if self.player_failed() {
            return vec![self.media_try_again_target()];
        }
        Vec::new()
    }

    pub(crate) fn bs_player_press(&mut self, b: PadButton, now_ms: u64, db: &MangaDb) -> bool {
        if self.media_panel_open() {
            return self.bs_kept_press(b, now_ms, db);
        }
        let failed = self.player_failed();
        let lit = self.media_bars_lit() || failed;
        if lit {
            // Any press while the bars carry the highlight keeps them showing a while longer.
            self.big.media.idle = 0.0;
            if let Some(p) = self.player.as_mut() {
                p.osd_until = now_ms + super::ui_player::OSD_MS;
            }
        }
        match b {
            PadButton::B => {
                if lit && !failed {
                    self.media_hide_bars();
                    true
                } else {
                    false
                }
            }
            PadButton::A if lit => self.media_press_focused(now_ms, db),
            PadButton::A => self.player_key(ReaderKey::Space, now_ms),
            PadButton::Pad(d @ (Dir::Left | Dir::Right)) => {
                let on_bar = lit && self.big_focus_target().is_some_and(|t| {
                    let s = self.player_seekbar_rect();
                    t.rect.x == s.x + self.frame_shift() && t.rect.y == s.y
                });
                if lit && !on_bar {
                    self.big_move(d);
                    true
                } else {
                    self.media_seek(if d == Dir::Left { -SEEK_MS } else { SEEK_MS }, now_ms)
                }
            }
            PadButton::Pad(d) => {
                if lit {
                    self.big_move(d);
                } else {
                    self.media_show_bars(now_ms, true);
                }
                true
            }
            PadButton::LB => {
                self.player_prev_episode(db);
                true
            }
            PadButton::RB => {
                self.player_next_episode(db);
                true
            }
            PadButton::X => {
                self.media_open_panel(|s| s.open_subtitles_list());
                true
            }
            PadButton::Y => {
                self.media_open_panel(|s| {
                    if let Some(p) = s.player.as_mut() {
                        p.drawer_open = true;
                        p.panel = crate::player::PlayerPanel::Menu;
                    }
                });
                true
            }
            _ => false,
        }
    }

    pub(crate) fn bs_player_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
    pub(crate) fn bs_player_scroll_room(&self) -> ScrollRoom { ScrollRoom { max: 0.0, area: self.big_content_rect() } }

    /// Moves the reader's and player's own motion on; true while still moving: a zoomed page
    /// under the right stick, and the player's bars counting down their idle time.
    pub(crate) fn bs_media_step(&mut self, dt: f32) -> bool {
        // Bars that went away by their own timer take the highlight with them.
        if self.big.media.bars_focus && !self.media_bars_shown() {
            self.big.media.bars_focus = false;
            self.big.media.idle = 0.0;
            self.big.focus = None;
        }
        let mut moving = false;
        if self.big_page() == Some(BigPage::Reader) && !self.media_panel_open() {
            let (px, py) = self.big.pan;
            let zoomed = self.reader.as_ref().is_some_and(|r| r.zoom > 1.01);
            if (px, py) != (0.0, 0.0) && zoomed {
                let step = PAN_SPEED * self.bs_scale() * dt;
                if let Some(r) = self.reader.as_mut() {
                    // The stick moves the view: the page goes the other way.
                    r.pan_x -= px * step;
                    r.pan_y += py * step;
                }
                self.clamp_reader_pan();
                moving = true;
            }
        }
        if self.big_page() == Some(BigPage::Player) && self.big.media.bars_focus {
            // A paused video keeps its bars up: the count only runs while it plays.
            let playing = self.player.as_ref().is_some_and(|p| p.playing);
            if self.media_panel_open() || !playing {
                self.big.media.idle = 0.0;
            } else {
                self.big.media.idle += dt;
                if self.big.media.idle * 1000.0 >= super::ui_player::OSD_MS as f32 {
                    self.media_hide_bars();
                }
            }
            moving |= self.big.media.bars_focus && self.player.as_ref().is_some_and(|p| p.playing);
        }
        moving
    }
}

#[cfg(test)]
#[path = "big_media_tests.rs"]
mod tests;
