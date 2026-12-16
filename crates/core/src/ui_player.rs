//! Touches, timers and buttons on the anime player screen.

use super::*;
use crate::player::{Drag, Hud, PlayerPanel};

pub(crate) const OSD_MS: u64 = 3_500;
const DOUBLE_TAP_MS: u64 = 300;
const LONG_PRESS_MS: u64 = 380;
const BOOST_SPEED: f32 = 2.0;

/// How far above the bottom controls the subtitle's bottom edge stands, in dp.
pub const PLAYER_SUB_GAP_DP: f32 = 12.0;
/// The player's note pill: its height and the room kept around it, in dp.
pub const PLAYER_NOTE_H_DP: f32 = 40.0;
pub const PLAYER_NOTE_GAP_DP: f32 = 8.0;

/// A line of the error card's reason (dp), and the most lines it takes.
pub const PLAYER_ERROR_LINE_DP: f32 = 17.0;
pub const PLAYER_ERROR_LINES_MAX: usize = 4;

impl AppState {
    pub fn player_osd_visible(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.osd_visible)
    }

    pub fn player_locked(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.locked)
    }

    /// The viewer turned the player upright with the rotate button.
    pub fn player_upright(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.upright_lock == Some(true))
    }

    /// A phone, a tablet or a folded-out phone can turn the picture; a computer window's shape is
    /// the viewer's own.
    pub fn player_shows_rotate(&self) -> bool {
        !self.desktop
    }

    /// The rotate button is always on the bar of a phone (an upright phone needs it most). On a
    /// narrow bar it is the Subtitles button that gives way (see `player_shows_subs_button`).
    pub fn player_rotate_on_bar(&self) -> bool {
        self.player_shows_rotate()
    }

    /// The rotate button: the first of the small buttons, left of subtitles (Classic's old row:
    /// left of the Picture button).
    pub fn player_rotate_rect(&self) -> Rect {
        if !self.player_rotate_on_bar() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let d = self.density;
        if self.modern() {
            let s = if self.player_shows_subs_button() { self.player_subs_rect() } else { self.player_settings_rect() };
            return Rect::new(s.x - MEDIA_BTN_DP * d, s.y, MEDIA_BTN_DP * d, s.h);
        }
        let l = self.player_look_rect();
        Rect::new(l.x - 56.0 * d, l.y, 48.0 * d, 40.0 * d)
    }

    /// One tap: sideways becomes upright and upright sideways, and that holds until the player
    /// closes. Before any choice, the way the screen is held now decides.
    pub(crate) fn player_rotate(&mut self, now: u64) {
        let wide = self.width > self.height;
        let Some(p) = self.player.as_mut() else { return };
        let upright = match p.upright_lock {
            Some(u) => !u,
            None => wide,
        };
        p.upright_lock = Some(upright);
        p.osd_until = now + OSD_MS;
        self.cmds.push(AppCmd::PlayerOrientation { upright });
    }

    pub fn player_drawer_open(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.drawer_open)
    }

    // ---- Layout (shared with drawing) ----

    pub fn player_back_rect(&self) -> Rect {
        let d = self.density;
        if self.modern() {
            return self.player_top_back();
        }
        Rect::new(self.left_ins, self.top_ins, 64.0 * d, 64.0 * d)
    }

    /// The padlock that stops stray touches; a computer's mouse doesn't need it.
    pub fn player_shows_lock(&self) -> bool {
        !self.desktop
    }

    pub fn player_lock_rect(&self) -> Rect {
        let d = self.density;
        if self.modern() {
            let bar = self.player_top_bar();
            return self.player_top_box(bar.x + bar.w - MEDIA_PAD_DP * d - MEDIA_BTN_DP * d, MEDIA_BTN_DP * d);
        }
        Rect::new(self.width - self.right_ins - 60.0 * d, self.top_ins + 8.0 * d, 48.0 * d, 48.0 * d)
    }

    /// A computer's full-screen button, last in the top bar (Classic: where the padlock sits
    /// on a phone). Empty on a phone.
    pub fn player_fullscreen_rect(&self) -> Rect {
        if !self.desktop {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        self.player_lock_rect()
    }

    /// Modern, on a computer: the room the full-screen button takes at the end of the bar,
    /// which the other buttons stand left of.
    fn player_end_room(&self) -> f32 {
        if self.desktop && self.modern() { MEDIA_BTN_DP * self.density } else { 0.0 }
    }

    /// Folded phones get a narrower quality button showing only "1080p".
    pub fn player_narrow_bar(&self) -> bool {
        (self.width - self.left_ins - self.right_ins) / self.density.max(0.1) < 480.0
    }

    pub fn player_quality_rect(&self) -> Rect {
        let d = self.density;
        let w = if self.player_narrow_bar() { 84.0 } else { 140.0 } * d;
        if self.modern() {
            return Rect::new(0.0, 0.0, 0.0, 0.0); // Modern: quality lives in the settings list
        }
        Rect::new(self.width - self.right_ins - 70.0 * d - w, self.top_ins + 12.0 * d, w, 40.0 * d)
    }

    /// Modern: the settings button, last in the top bar. It opens the list that holds quality,
    /// speed, the episode list, the episode steps and the lock. Classic has no such button.
    pub fn player_settings_rect(&self) -> Rect {
        if !self.modern() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let (d, bar) = (self.density, self.player_top_bar());
        self.player_top_box(bar.x + bar.w - MEDIA_PAD_DP * d - MEDIA_BTN_DP * d - self.player_end_room(), MEDIA_BTN_DP * d)
    }

    /// The CC button left of the quality button (Modern: left of the settings button); in
    /// Classic only when the video has subtitle tracks.
    pub fn player_subs_rect(&self) -> Rect {
        let d = self.density;
        if self.modern() {
            if !self.player_shows_subs_button() {
                return Rect::new(0.0, 0.0, 0.0, 0.0);
            }
            let s = self.player_settings_rect();
            return Rect::new(s.x - MEDIA_BTN_DP * d, s.y, MEDIA_BTN_DP * d, s.h);
        }
        let q = self.player_quality_rect();
        Rect::new(q.x - 56.0 * d, q.y, 48.0 * d, 40.0 * d)
    }

    pub fn player_shows_subs_button(&self) -> bool {
        // Modern keeps the icon on the bar, as the board does; its list says "Off" alone. On a
        // narrow bar there is no room: the settings list has a row "Subtitles" instead.
        if self.modern() {
            !self.player_narrow_bar()
        } else {
            self.player.as_ref().and_then(|p| p.current_video()).is_some_and(|v| !v.subtitles.is_empty()) || self.player_file_has_choices()
        }
    }

    /// Kotlin's answer to `FetchSubtitle`. Answers for a track no longer chosen are dropped.
    pub fn on_subtitle_loaded(&mut self, url: &str, text: &str, err: &str) {
        let Some(p) = self.player.as_mut() else { return };
        let wanted = p.sub_track.and_then(|i| p.current_video().and_then(|v| v.subtitles.get(i)).map(|t| t.url.clone()));
        if wanted.as_deref() != Some(url) {
            return;
        }
        if !err.is_empty() || text.trim().is_empty() {
            let reason = if err.is_empty() { self.tr("empty file") } else { err };
            self.toast(&crate::i18n::interpolate(self.tr("Subtitles didn't load: {reason}"), &[("reason", reason)]));
            return;
        }
        p.sub_text = Some(text.to_string());
        p.sub_gen += 1;
    }

    /// Android entered or left picture-in-picture.
    pub fn on_pip_mode(&mut self, on: bool) {
        let Some(p) = self.player.as_mut() else { return };
        p.pip = on;
        p.osd_visible = false;
        p.drawer_open = false;
        p.hud = None;
        p.down = None;
        p.drag = Drag::None;
    }

    /// A button in the picture-in-picture window: -1 skip back, 0 play / pause, 1 skip forward.
    pub fn on_pip_action(&mut self, action: i32) {
        let skip_ms = self.settings.player_skip_s.max(1) as i64 * 1000;
        let Some(p) = self.player.as_mut() else { return };
        if action == 0 {
            let cmd = if p.playing { AppCmd::PausePlayer } else { AppCmd::ResumePlayer };
            p.playing = !p.playing;
            self.cmds.push(cmd);
            return;
        }
        let target = (p.position_ms + action.signum() as i64 * skip_ms).clamp(0, p.duration_ms.max(0));
        p.position_ms = target;
        self.cmds.push(AppCmd::SeekPlayer { ms: target });
    }

    /// CC button: next track, and after the last one, off.
    /// Shows subtitle track `track` (`None` = off).
    pub(crate) fn player_set_subs(&mut self, track: Option<usize>, now: u64) {
        let Some(p) = self.player.as_mut() else { return };
        let Some(v) = p.current_video() else { return };
        let track = track.filter(|&i| i < v.subtitles.len());
        let fetch = track.and_then(|i| v.subtitles.get(i)).map(|t| (t.url.clone(), t.lang.clone(), v.headers.clone()));
        p.sub_track = track;
        p.sub_text = None;
        p.sub_gen += 1;
        p.osd_until = now + 3_500;
        match fetch {
            Some((url, lang, headers)) => {
                let what = if lang.is_empty() { self.tr("track") } else { lang.as_str() };
                self.toast(&crate::i18n::interpolate(self.tr("Subtitles: {what}"), &[("what", what)]));
                self.cmds.push(AppCmd::FetchSubtitle { url, headers });
            }
            None => self.toast(self.tr("Subtitles off")),
        }
    }

    pub fn player_play_rect(&self) -> Rect {
        let d = self.density;
        Rect::new(self.width * 0.5 - 36.0 * d, self.height * 0.5 - 36.0 * d, 72.0 * d, 72.0 * d)
    }

    /// −skip (`dir` < 0) or +skip button beside play.
    pub fn player_skip_rect(&self, dir: i32) -> Rect {
        let d = self.density;
        // Modern: 40 between the buttons, the play button 72 across and the others 56.
        let off = if self.modern() { 104.0 } else { 150.0 } * d * dir.signum() as f32;
        Rect::new(self.width * 0.5 + off - 28.0 * d, self.height * 0.5 - 28.0 * d, 56.0 * d, 56.0 * d)
    }

    /// The seek bar's touch strip; the line runs along its middle.
    pub fn player_seekbar_rect(&self) -> Rect {
        if self.modern() {
            return self.player_seekbar_modern();
        }
        let d = self.density;
        let left_x = self.left_ins + 24.0 * d;
        let right_x = self.width - self.right_ins - 24.0 * d;
        Rect::new(left_x, self.height - self.bot_ins - 64.0 * d, (right_x - left_x).max(40.0), 40.0 * d)
    }

    /// Episode buttons sit above the seek bar's time labels (Classic; Modern has them in the
    /// settings list).
    pub fn player_next_rect(&self) -> Rect {
        let d = self.density;
        Rect::new(self.width - self.right_ins - 24.0 * d - 128.0 * d, self.height - self.bot_ins - 140.0 * d, 128.0 * d, 40.0 * d)
    }

    /// How far the subtitle picture is lifted while the controls show, so its bottom stands
    /// clear above the bottom controls. `video_bottom` is the bottom edge of the picture the
    /// subtitle is drawn over, in pixels. Follows the bars' own form: Classic cuts, Modern
    /// glides, and Reduce motion cuts there too.
    /// The top edge of the lowest controls on the player (the bottom bar, and in Classic the
    /// episode buttons above it when they show).
    pub fn player_controls_top(&self) -> f32 {
        let d = self.density;
        if self.modern() {
            let mut top = self.player_bottom_bar().y;
            if let Some(skip) = self.player_skip_intro_rect() {
                top = top.min(skip.y);
            }
            return top;
        }
        let mut top = self.player_seekbar_rect().y - 36.0 * d;
        if self.player.as_ref().is_some_and(|p| p.has_next_episode() || p.has_prev_episode()) {
            top = top.min(self.player_prev_rect().y);
        }
        top
    }

    /// The bottom edge of the top bar (where the shaded strip ends in Classic).
    fn player_top_bottom(&self) -> f32 {
        if self.modern() {
            let bar = self.player_top_bar();
            bar.y + bar.h
        } else {
            self.top_ins + 64.0 * self.density
        }
    }

    /// How far the subtitle picture is lifted while the controls show, so its bottom stands
    /// clear above the bottom controls. `video_bottom` is the bottom edge of the picture the
    /// subtitle is drawn over, in pixels. Follows the bars' own form: Classic cuts, Modern
    /// glides, and Reduce motion cuts there too.
    pub fn player_subtitle_lift(&self, video_bottom: f32) -> f32 {
        let form = self.bars_form();
        if form <= 0.0 || self.screen != Screen::Player {
            return 0.0;
        }
        let clear = self.player_controls_top() - PLAYER_SUB_GAP_DP * self.density;
        (video_bottom - clear).max(0.0) * form
    }

    /// Where the player's note sits: in the free band between the top bar and the centre
    /// buttons, or when the screen is too short (or the gesture label holds the band) the free
    /// band under the centre buttons. `text_w` is the pill's width.
    pub fn player_note_rect(&self, text_w: f32) -> Rect {
        let d = self.density;
        let (h, gap) = (PLAYER_NOTE_H_DP * d, PLAYER_NOTE_GAP_DP * d);
        let x = (self.width - text_w) * 0.5;
        let play = self.player_play_rect();
        let bands = [(self.player_top_bottom(), play.y), (play.y + play.h, self.player_controls_top())];
        // The gesture label is a pill in the upper part of the screen while a gesture is on.
        let label = self.player.as_ref().is_some_and(|p| p.hud.is_some()).then(|| (self.height * 0.22, self.height * 0.22 + 44.0 * d));
        for (lo, hi) in bands {
            let mut tops = vec![lo + gap];
            if let Some((_, label_bottom)) = label {
                tops.push(label_bottom + gap);
            }
            for top in tops {
                let clear_of_label = label.is_none_or(|(a, b)| top + h <= a || top >= b);
                if clear_of_label && top + h + gap <= hi {
                    return Rect::new(x, top, text_w, h);
                }
            }
        }
        // Nothing fits: the taller band, as high as it goes.
        let best = bands.iter().max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0))).copied().unwrap_or((0.0, 0.0));
        Rect::new(x, (best.0 + gap).min((best.1 - h).max(best.0)), text_w, h)
    }

    pub fn player_prev_rect(&self) -> Rect {
        let d = self.density;
        Rect::new(self.left_ins + 24.0 * d, self.height - self.bot_ins - 140.0 * d, 128.0 * d, 40.0 * d)
    }

    pub fn player_drawer_rect(&self) -> Rect {
        let d = self.density;
        let avail = (self.width - self.left_ins - self.right_ins).max(1.0);
        let w = (360.0 * d).min(avail * 0.85);
        if self.modern() {
            // A glass panel 16 in from the edges (clear of side safe areas), like the bars.
            let (right, top) = (self.right_ins + 16.0 * d, self.top_ins + 16.0 * d);
            let w = (360.0 * d).min((avail - 32.0 * d).max(1.0));
            return Rect::new(self.width - right - w, top, w, (self.height - self.bot_ins - 16.0 * d - top).max(1.0));
        }
        Rect::new(self.width - self.right_ins - w, 0.0, w, self.height)
    }

    pub fn player_drawer_row_rect(&self, i: usize) -> Rect {
        let d = self.density;
        let dr = self.player_drawer_rect();
        let scroll = self.player.as_ref().map(|p| p.drawer_scroll).unwrap_or(0.0);
        if self.modern() {
            let h = self.player_drawer_row_h();
            return Rect::new(dr.x, dr.y + 8.0 * d + i as f32 * h - scroll, dr.w, h);
        }
        Rect::new(dr.x, self.top_ins + 16.0 * d + i as f32 * 52.0 * d - scroll, dr.w, 52.0 * d)
    }

    /// A row of the side panel: 52 dp in Classic, 44 in Modern so the whole settings list
    /// fits a landscape phone.
    pub fn player_drawer_row_h(&self) -> f32 {
        self.density * if self.modern() { 44.0 } else { 52.0 }
    }

    /// Modern: a row that has scrolled out of the glass panel is neither drawn nor tapped.
    pub fn player_drawer_row_shown(&self, row: Rect) -> bool {
        if !self.modern() {
            return true;
        }
        let dr = self.player_drawer_rect();
        row.y >= dr.y && row.y + row.h <= dr.y + dr.h
    }

    /// Kotlin's starting screen brightness and media volume, so drags begin from them.
    pub fn on_player_levels(&mut self, volume: f32, brightness: f32) {
        if let Some(p) = self.player.as_mut() {
            p.volume = volume.clamp(0.0, 1.0);
            p.brightness = brightness.clamp(0.0, 1.0);
        }
    }

    /// Kotlin's answer to `LoadHoster`: the videos of a lazily listed server.
    pub fn on_hoster_loaded(&mut self, token: &str, json: &str, err: &str) {
        if self.player.as_ref().is_some_and(|p| p.servers.iter().any(|s| s.token == token))
            && self.capture_browser_check(err, AppCmd::LoadHoster { token: token.into() }) { return; }
        let Some(p) = self.player.as_mut() else { return };
        // Loaded by us while nothing was playing yet: keep looking from here.
        let searching = p.current.is_none() && p.error.is_none() && p.tried_hosters.iter().any(|t| t == token);
        let Some(s) = p.servers.iter_mut().find(|s| s.token == token) else { return };
        if err.is_empty() {
            s.videos = crate::player::parse_videos(json);
            s.lazy = false;
        }
        if searching {
            self.play_or_look_further();
        } else if !err.is_empty() {
            self.toast(err.to_string());
        }
    }

    /// The "can't play" message; a tap on it tries again.
    pub fn player_error_rect(&self) -> Rect {
        // Hugs its content like the shared alert: a comfortable fixed width, never wider than the
        // screen less the standard margins and side safe areas, centred.
        let d = self.density;
        let avail = (self.width - self.left_ins - self.right_ins).max(1.0);
        let bw = (avail - 32.0 * d).min(320.0 * d);
        // The reason wraps; the card has a line's room more for each line after the first.
        let h = (140.0 + PLAYER_ERROR_LINE_DP * (self.player_error_lines() - 1) as f32) * d;
        Rect::new(self.left_ins + (avail - bw) * 0.5, self.height * 0.5 - h * 0.5, bw, h)
    }

    /// How many lines the reason takes (the drawing measures it and tells the card).
    pub fn player_error_lines(&self) -> usize {
        self.player_error_fit.get().clamp(1, PLAYER_ERROR_LINES_MAX)
    }

    /// The drawing measured the reason: `n` lines at the card's width.
    pub fn note_player_error_lines(&self, n: usize) {
        self.player_error_fit.set(n);
    }

    /// The card's inner padding (the shared alert's).
    pub fn player_error_pad(&self) -> f32 {
        super::glass_parts::DIALOG_PAD_DP * self.density
    }

    /// The video could not be played: the "can't play" card is up (and nothing of the transport
    /// controls is, since there is nothing to play).
    pub fn player_failed(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.error.is_some() && !p.drawer_open)
    }

    /// The card's one button: try again (or the version list, or the add-on's settings).
    pub fn player_error_button_rect(&self) -> Rect {
        let (c, d, pad) = (self.player_error_rect(), self.density, self.player_error_pad());
        Rect::new(c.x + pad, c.y + c.h - pad - 44.0 * d, c.w - 2.0 * pad, 44.0 * d)
    }

    /// The desktop's mouse moved over the player: the controls show, then hide again when
    /// it rests. True when that changed what's on screen.
    pub fn player_pointer_moved(&mut self, now: u64) -> bool {
        let Some(p) = self.player.as_mut() else { return false };
        if p.locked || p.pip {
            return false;
        }
        let was = p.osd_visible;
        p.osd_visible = true;
        p.osd_until = now + OSD_MS;
        !was
    }

    /// True while the player needs periodic ticks (controls timer, long press, gesture label).
    pub fn player_wants_tick(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.osd_visible || p.down.is_some() || p.hud.is_some() || p.note.is_some() || p.locked || (p.torrent_hash.is_some() && (p.loading || p.buffering)))
    }

    /// The player tells the person something in a sentence on the video (a few seconds).
    pub fn on_player_note(&mut self, text: &str) {
        let now = self.clock_ms;
        if let Some(p) = self.player.as_mut() {
            p.note = Some((text.to_string(), now + 6_000));
        }
    }

    pub fn player_tick(&mut self, now: u64) {
        self.torrent_poll(now);
        let jump = self.jump_open;
        let Some(p) = self.player.as_mut() else { return };
        if p.note.as_ref().is_some_and(|(_, until)| now >= *until) {
            p.note = None;
        }
        if let Some((_, until)) = p.hud
            && now >= until
            && p.down.is_none()
        {
            p.hud = None;
        }
        if p.osd_visible && p.playing && p.error.is_none() && !p.drawer_open && !jump && p.down.is_none() && now >= p.osd_until {
            p.osd_visible = false;
        }
        if let Some((_, _, at)) = p.down
            && !p.moved
            && !p.boosted
            && !p.locked
            && !p.drawer_open
            && p.playing
            && p.drag == Drag::None
            && now >= at + LONG_PRESS_MS
        {
            p.boosted = true;
            p.hud = Some((Hud::Speed(BOOST_SPEED), now + 60_000));
            self.cmds.push(AppCmd::SetPlayerSpeed { speed: BOOST_SPEED });
        }
    }

    pub(super) fn player_touch(&mut self, kind: i32, x: f32, y: f32, now: u64, db: &MangaDb) {
        if self.player.as_ref().is_some_and(|p| p.pip) {
            return;
        }
        match kind {
            0 => self.player_down(x, y, now),
            1 => self.player_move(x, y, now),
            2 => self.player_up(x, y, now, db),
            _ => {
                if let Some(p) = self.player.as_mut() {
                    p.down = None;
                    // A seek the finger was showing is dropped: the time stays where it was.
                    if matches!(p.drag, Drag::Seek { .. } | Drag::SeekBar) && matches!(p.hud, Some((Hud::Seek { .. }, _))) {
                        p.hud = None;
                    }
                    // A brightness or volume drag the system took away goes back to where it began.
                    match p.drag {
                        Drag::Brightness { start } => {
                            p.brightness = start;
                            p.hud = None;
                            self.cmds.push(AppCmd::SetBrightness { frac: start });
                        }
                        Drag::Volume { start } => {
                            p.volume = start;
                            p.hud = None;
                            self.cmds.push(AppCmd::SetVolume { frac: start });
                        }
                        _ => {}
                    }
                    p.drag = Drag::None;
                    if p.boosted {
                        p.boosted = false;
                        p.hud = None;
                        let speed = p.speed;
                        self.cmds.push(AppCmd::SetPlayerSpeed { speed });
                    }
                }
            }
        }
    }

    /// A finger is down on the seek slider (its knob turns to glass while this is so).
    pub fn player_seek_held(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.down.is_some() && matches!(p.drag, Drag::SeekBar))
    }

    fn player_down(&mut self, x: f32, y: f32, now: u64) {
        let bar = self.player_seekbar_rect();
        let drawer = self.player_drawer_rect();
        // A finger that goes down in the strip the phone keeps for its Back gesture is the
        // phone's: no seek, no brightness, no volume, no time bar.
        let in_strip = self.in_gesture_strip(x);
        // With the "can't play" card up the time bar is not drawn, so it does not seek either.
        let failed = self.player_failed();
        let Some(p) = self.player.as_mut() else { return };
        p.down = Some((x, y, now));
        p.moved = false;
        p.drag = Drag::None;
        if in_strip && !(p.drawer_open && drawer.contains(x, y)) {
            p.drag = Drag::Done;
        } else if p.drawer_open && drawer.contains(x, y) {
            p.drag = Drag::Drawer { last_y: y };
        } else if p.osd_visible && !p.locked && !p.drawer_open && !failed && bar.contains(x, y) && p.duration_ms > 0 {
            p.drag = Drag::SeekBar;
            let t = seekbar_target(bar, x, p.duration_ms);
            p.hud = Some((Hud::Seek { target_ms: t, delta_ms: t - p.position_ms }, now + 2_000));
        }
    }

    fn player_move(&mut self, x: f32, y: f32, now: u64) {
        let (w, h, d) = (self.width, self.height, self.density);
        let bar = self.player_seekbar_rect();
        let max_scroll = self.player_drawer_max_scroll();
        let Some(p) = self.player.as_mut() else { return };
        let Some((dx0, dy0, _)) = p.down else { return };
        let (dx, dy) = (x - dx0, y - dy0);
        if dx.hypot(dy) > 10.0 * d {
            p.moved = true;
        }
        match p.drag {
            Drag::Drawer { last_y } => {
                p.drawer_scroll = (p.drawer_scroll - (y - last_y)).max(0.0);
                p.drawer_scroll = p.drawer_scroll.min(max_scroll);
                p.drag = Drag::Drawer { last_y: y };
                return;
            }
            Drag::SeekBar => {
                let t = seekbar_target(bar, x, p.duration_ms);
                p.hud = Some((Hud::Seek { target_ms: t, delta_ms: t - p.position_ms }, now + 2_000));
                return;
            }
            _ => {}
        }
        if p.locked || p.boosted || p.drawer_open {
            return;
        }
        // Swipes from the top or bottom edge belong to the phone: notifications, going home.
        let edge = 56.0 * d;
        let from_edge = dy0 < edge || dy0 > h - edge;
        let desktop = self.desktop;
        if p.drag == Drag::None && !from_edge && dx.hypot(dy) >= 16.0 * d {
            p.drag = if dx.abs() > dy.abs() * 1.2 && p.duration_ms > 0 {
                Drag::Seek { start_pos: p.position_ms }
            } else if desktop {
                // A computer has no brightness swipe; the volume is on the keys and wheel.
                Drag::Done
            } else if dx0 < w * 0.5 {
                Drag::Brightness { start: p.brightness }
            } else {
                Drag::Volume { start: p.volume }
            };
        }
        match p.drag {
            Drag::Seek { start_pos } => {
                // A full screen width is ±90 seconds.
                let delta = ((dx / w.max(1.0)) * 90_000.0).round() as i64;
                let target = (start_pos + delta).clamp(0, p.duration_ms);
                p.hud = Some((Hud::Seek { target_ms: target, delta_ms: target - start_pos }, now + 2_000));
            }
            Drag::Brightness { start } => {
                p.brightness = (start - dy / (h * 0.55).max(1.0)).clamp(0.02, 1.0);
                p.hud = Some((Hud::Brightness(p.brightness), now + 900));
                let frac = p.brightness;
                self.cmds.push(AppCmd::SetBrightness { frac });
            }
            Drag::Volume { start } => {
                p.volume = (start - dy / (h * 0.55).max(1.0)).clamp(0.0, 1.0);
                p.hud = Some((Hud::Volume(p.volume), now + 900));
                let frac = p.volume;
                self.cmds.push(AppCmd::SetVolume { frac });
            }
            _ => {}
        }
    }

    fn player_up(&mut self, x: f32, y: f32, now: u64, db: &MangaDb) {
        let Some(p) = self.player.as_mut() else { return };
        p.down = None;
        let drag = p.drag;
        p.drag = Drag::None;
        if p.boosted {
            p.boosted = false;
            p.hud = None;
            let speed = p.speed;
            self.cmds.push(AppCmd::SetPlayerSpeed { speed });
            return;
        }
        match drag {
            Drag::Seek { .. } | Drag::SeekBar => {
                if let Some((Hud::Seek { target_ms, .. }, _)) = p.hud {
                    p.position_ms = target_ms;
                    p.hud = Some((Hud::Seek { target_ms, delta_ms: 0 }, now + 700));
                    p.osd_until = now + OSD_MS;
                    self.cmds.push(AppCmd::SeekPlayer { ms: target_ms });
                }
                return;
            }
            Drag::Brightness { .. } | Drag::Volume { .. } => return,
            Drag::Drawer { .. } if p.moved => return,
            _ => {}
        }
        if p.moved {
            return;
        }
        self.player_tap(x, y, now, db);
    }

    fn player_tap(&mut self, x: f32, y: f32, now: u64, db: &MangaDb) {
        // The 30-second message's button: the version list again.
        if self.player.as_ref().is_some_and(|p| !p.drawer_open && !p.locked) && self.player_torrent_tap(x, y) {
            return;
        }
        let w = self.width;
        let back = self.player_back_rect();
        let lock = self.player_lock_rect();
        let quality = self.player_quality_rect();
        let subs = self.player_subs_rect();
        let subs_shown = self.player_shows_subs_button();
        // With the video failed there are no transport buttons: their places hold nothing.
        let none = Rect::new(0.0, 0.0, 0.0, 0.0);
        let failed = self.player_failed();
        let play = if failed { none } else { self.player_play_rect() };
        let skip_b = if failed { none } else { self.player_skip_rect(-1) };
        let skip_f = if failed { none } else { self.player_skip_rect(1) };
        let next = if failed { none } else { self.player_next_rect() };
        let prev = if failed { none } else { self.player_prev_rect() };
        let intro = if failed { None } else { self.player_skip_intro_rect() };
        let drawer = self.player_drawer_rect();
        let error_card = self.player_error_rect();
        let (modern, settings) = (self.modern(), self.player_settings_rect());
        let fullscreen = self.player_fullscreen_rect();
        let rotate = self.player_rotate_rect();
        let list_b = self.player_list_rect();
        if self.player.as_ref().is_some_and(|p| p.error.is_some() && !p.drawer_open) && error_card.contains(x, y) {
            if self.player_error_opens_settings() {
                // The player is left and the add-on's own page opens.
                self.close_player(db);
                self.open_torrentio_settings();
                return;
            }
            if self.player_error_picks_version() {
                if let Some(p) = self.player.as_mut() {
                    p.error = None;
                }
                self.open_versions_list();
                return;
            }
            if let Some(p) = self.player.as_mut() {
                p.error = None;
                p.loading = true;
                p.refetched = true; // a tap is one more try, not two
                p.tried_hosters.clear();
                p.tried_videos.clear();
                p.servers.clear();
                p.current = None;
            }
            self.request_episode_videos();
            return;
        }
        let look_b = self.player_look_rect();
        let (speed_b, eps_b, eps_shown) = (self.player_speed_rect(), self.player_episodes_rect(), self.player_shows_episodes_button());
        if self.player.as_ref().is_some_and(|p| p.drawer_open && p.panel != PlayerPanel::Quality) {
            self.player_panel_tap(x, y, now, db);
            return;
        }
        let skip_ms = self.settings.player_skip_s.max(1) as i64 * 1000;
        let rows: Vec<Rect> = {
            let n = self.player.as_ref().map(|p| p.drawer_rows().len()).unwrap_or(0);
            (0..n).map(|i| self.player_drawer_row_rect(i)).map(|r| if self.player_drawer_row_shown(r) { r } else { Rect::new(0.0, 0.0, 0.0, 0.0) }).collect()
        };
        let (desktop, show_lock) = (self.desktop, self.player_shows_lock());
        let skip_hidden = self.player_skip_hidden();
        let Some(p) = self.player.as_mut() else { return };

        if p.locked {
            if lock.contains(x, y) {
                p.locked = false;
                p.osd_visible = true;
                p.osd_until = now + OSD_MS;
            } else {
                p.lock_hint_until = now + 2_000;
            }
            return;
        }

        if p.drawer_open {
            if drawer.contains(x, y) {
                let pick = rows.iter().position(|r| r.contains(x, y)).and_then(|i| p.drawer_rows().get(i).copied());
                match pick {
                    Some((si, Some(vi))) => {
                        p.drawer_open = false;
                        if p.current != Some((si, vi)) {
                            p.resume_ms = p.position_ms;
                            p.current = Some((si, vi));
                            p.loading = true;
                            p.error = None;
                            let token = p.servers[si].videos[vi].token.clone();
                            p.torrent_hash = ui_versions::token_hash(&token).map(str::to_string);
                            p.torrent = None;
                            p.torrent_line.clear();
                            p.torrent_poll_at = 0;
                            self.cmds.push(AppCmd::ResolveVideo { token });
                        }
                    }
                    Some((si, None)) if p.servers[si].lazy => {
                        let token = p.servers[si].token.clone();
                        self.cmds.push(AppCmd::LoadHoster { token });
                    }
                    _ => {}
                }
            } else {
                p.drawer_open = false;
            }
            return;
        }

        // Second tap of a double tap on the left or right of the picture: skip.
        if let Some((tx, at, osd_before)) = p.last_tap
            && !desktop
            && now.saturating_sub(at) <= DOUBLE_TAP_MS
        {
            let side = |v: f32| if v < w * 0.4 { -1 } else if v > w * 0.6 { 1 } else { 0 };
            let s = side(x);
            if s != 0 && s == side(tx) {
                p.last_tap = Some((x, now, osd_before));
                p.osd_visible = osd_before;
                let target = (p.position_ms + s as i64 * skip_ms).clamp(0, p.duration_ms.max(0));
                p.hud = Some((Hud::Seek { target_ms: target, delta_ms: s as i64 * skip_ms }, now + 800));
                p.position_ms = target;
                self.cmds.push(AppCmd::SeekPlayer { ms: target });
                return;
            }
        }

        if p.osd_visible {
            p.osd_until = now + OSD_MS;
            if back.contains(x, y) {
                self.close_player(db);
                return;
            }
            if rotate.w > 0.0 && rotate.contains(x, y) {
                self.player_rotate(now);
                return;
            }
            if show_lock && !modern && lock.contains(x, y) {
                p.locked = true;
                p.osd_visible = false;
                p.lock_hint_until = now + 2_000;
                return;
            }
            if list_b.w > 0.0 && list_b.contains(x, y) {
                self.open_jump_list();
                return;
            }
            if eps_shown && eps_b.contains(x, y) {
                self.open_jump_list();
                return;
            }
            if subs_shown && subs.contains(x, y) {
                self.open_subtitles_list();
                return;
            }
            let panel = if modern && settings.contains(x, y) {
                Some(PlayerPanel::Menu)
            } else if quality.contains(x, y) {
                Some(PlayerPanel::Quality)
            } else if speed_b.contains(x, y) {
                Some(PlayerPanel::Speed)
            } else if !modern && look_b.contains(x, y) {
                Some(PlayerPanel::Look)
            } else {
                None
            };
            if let Some(panel) = panel {
                p.drawer_open = true;
                p.panel = panel;
                p.drawer_scroll = 0.0;
                return;
            }
            if let (Some(r), Some((_, end))) = (intro, p.intro_ms)
                && r.contains(x, y)
            {
                // Over the opening: straight to where it ends.
                p.position_ms = end.clamp(0, p.duration_ms.max(end));
                p.hud = Some((Hud::Seek { target_ms: end, delta_ms: 0 }, now + 800));
                self.cmds.push(AppCmd::SeekPlayer { ms: end });
                return;
            }
            if play.contains(x, y) {
                let cmd = if p.playing { AppCmd::PausePlayer } else { AppCmd::ResumePlayer };
                p.playing = !p.playing;
                self.cmds.push(cmd);
                return;
            }
            for (r, s) in [(skip_b, -1i64), (skip_f, 1)] {
                if r.contains(x, y) && !skip_hidden {
                    let target = (p.position_ms + s * skip_ms).clamp(0, p.duration_ms.max(0));
                    p.position_ms = target;
                    p.hud = Some((Hud::Seek { target_ms: target, delta_ms: s * skip_ms }, now + 800));
                    self.cmds.push(AppCmd::SeekPlayer { ms: target });
                    return;
                }
            }
            if !modern && p.has_next_episode() && next.contains(x, y) {
                self.player_next_episode(db);
                return;
            }
            if !modern && p.has_prev_episode() && prev.contains(x, y) {
                self.player_prev_episode(db);
                return;
            }
        }

        if desktop {
            if p.osd_visible && fullscreen.contains(x, y) {
                p.osd_until = now + OSD_MS;
                self.cmds.push(AppCmd::ToggleFullscreen);
                return;
            }
            // As in other video players: a click plays or pauses, a double click is full screen.
            let double = p.last_tap.is_some_and(|(_, at, _)| now.saturating_sub(at) <= DOUBLE_TAP_MS);
            let cmd = if p.playing { AppCmd::PausePlayer } else { AppCmd::ResumePlayer };
            p.playing = !p.playing;
            p.osd_visible = true;
            p.osd_until = now + OSD_MS;
            p.last_tap = if double { None } else { Some((x, now, true)) };
            self.cmds.push(cmd);
            if double {
                self.cmds.push(AppCmd::ToggleFullscreen);
            }
            return;
        }
        let before = p.osd_visible;
        p.last_tap = Some((x, now, before));
        p.osd_visible = !before;
        p.osd_until = now + OSD_MS;
    }

    /// Opens the following episode in the player.
    pub fn player_next_episode(&mut self, db: &MangaDb) {
        self.player_progress(db, true);
        let Some(p) = self.player.as_ref() else { return };
        let Some(i) = p.next_episode_index() else { return };
        if self.converted_extensions { log::info!("video: next episode requested"); }
        let (m, eps) = (p.manga.clone(), p.episodes.clone());
        self.open_player(m, eps, i);
    }
}

impl AppState {
    /// Opens the episode before this one in the player.
    pub fn player_prev_episode(&mut self, db: &MangaDb) {
        self.player_progress(db, true);
        let Some(p) = self.player.as_ref() else { return };
        let Some(i) = p.prev_episode_index() else { return };
        let (m, eps) = (p.manga.clone(), p.episodes.clone());
        self.open_player(m, eps, i);
    }
}

impl AppState {
    /// Writes the playing episode's position to the database every 5 s of
    /// playback (or now, when `force`), and marks it watched once it passes the
    /// "mark watched at" share of its length. Watching also adds a History row,
    /// except for private shows and in incognito mode.
    pub(crate) fn player_progress(&mut self, db: &MangaDb, force: bool) {
        let pct = self.settings.player_watched_pct.clamp(1, 100) as i64;
        let incognito = self.settings.incognito_mode;
        let tracking = self.tracking_on();
        let Some(p) = self.player.as_mut() else { return };
        if !p.started || (incognito && !p.manga.is_private) {
            return;
        }
        let (pos, dur) = (p.position_ms, p.duration_ms);
        let crossed = dur > 0 && !p.watched_marked && pos * 100 >= dur * pct;
        let moved = (pos - p.saved_pos).abs() >= 5_000;
        if !crossed && !moved && !(force && pos != p.saved_pos) {
            return;
        }
        if crossed {
            p.watched_marked = true;
        }
        let idx = p.episode_idx.min(p.episodes.len().saturating_sub(1));
        let Some(ep) = p.episodes.get_mut(idx) else { return };
        ep.position_ms = pos;
        if dur > 0 {
            ep.duration_ms = dur;
        }
        if crossed {
            ep.read = true;
        }
        let record_history = !p.manga.is_private && !incognito;
        let now = wall_ms();
        let manga_id = p.manga.id;
        let is_private = p.manga.is_private;
        let _ = db.set_episode_position(ep.id, pos, dur);
        let _ = db.update_chapter_progress(ep.id, manga_id, ep.last_page_read, 0, crossed, now, record_history);
        p.saved_pos = pos;
        let watched_id = ep.id;
        if crossed {
            self.usage_tracker.record_unit_completed(now, self.tz_offset_ms, manga_id, 1, Some(watched_id), is_private, incognito, db);
        }
        if crossed && tracking {
            if let Some(p) = self.player.as_ref() {
                let idx = p.episode_idx.min(p.episodes.len().saturating_sub(1));
                if let Some(ep) = p.episodes.get(idx) {
                    let (m, number) = (p.manga.clone(), Self::tracking_number(ep));
                    self.tracking_read(&m, number, db);
                }
            }
        }
        if crossed {
            self.mark_update_rows_read(watched_id);
        }
    }

    /// The engine reached the end: the episode counts as watched and the next one starts.
    pub fn on_playback_completed(&mut self, db: &MangaDb) {
        let Some(p) = self.player.as_mut() else { return };
        if !p.started {
            return;
        }
        if p.duration_ms > 0 {
            p.position_ms = p.duration_ms;
        }
        p.playing = false;
        self.player_progress(db, true);
        if self.player.as_ref().is_some_and(|p| p.has_next_episode()) {
            self.player_next_episode(db);
        } else if let Some(p) = self.player.as_mut() {
            p.osd_visible = true;
            p.osd_until = u64::MAX;
        }
    }

    /// After watching: the episode list, library badges and History show the new state.
    pub(crate) fn refresh_after_watching(&mut self, db: &MangaDb) {
        if let Some(m) = self.detail_manga.as_ref() {
            self.detail_chapters = db.list_chapters(m.id).unwrap_or_default();
        }
        self.reload_library_after_marks(db);
        self.reload_history(db, self.kind());
    }

    /// How far into a started, unfinished episode playback got (0..1), for the
    /// bar under it in the episode list.
    pub fn episode_progress(c: &ChapterItem) -> Option<f32> {
        if c.read || c.position_ms <= 0 || c.duration_ms <= 0 {
            return None;
        }
        Some((c.position_ms as f32 / c.duration_ms as f32).clamp(0.0, 1.0))
    }
}

pub(crate) fn wall_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn seekbar_target(bar: Rect, x: f32, duration_ms: i64) -> i64 {
    let frac = ((x - bar.x) / bar.w.max(1.0)).clamp(0.0, 1.0);
    (frac as f64 * duration_ms as f64).round() as i64
}
