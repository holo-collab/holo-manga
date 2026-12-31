//! Touches, timers and buttons on the anime player screen.

use super::*;
use crate::player::{Drag, Hud, PlayerPanel};

pub(crate) const OSD_MS: u64 = 3_500;
const DOUBLE_TAP_MS: u64 = 300;
const LONG_PRESS_MS: u64 = 380;
const BOOST_SPEED: f32 = 2.0;

/// Outer bezel palm-rejection dead zone on the active grip edge (Option C+ bed-safe layout).
pub const ONE_HAND_PALM_DP: f32 = 28.0;
/// Hold duration (ms) on the Bed Lock pill to unlock in one-hand mode.
pub const BED_UNLOCK_HOLD_MS: u64 = 500;
/// Duration (ms) the Bed Lock unlock pill stays visible after locking or tapping.
pub(crate) const BED_LOCK_HINT_MS: u64 = 2_500;

/// Which vertical slider is currently held & expanded in one-hand bed focus mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OneHandFocus {
    Volume,
    Brightness,
    Timeline,
}

/// Complete Vertical Bar + Dot one-hand landscape geometry (mirrored identically for Left and Right hands).
#[derive(Clone, Copy, Debug)]
pub struct OneHandRects {
    pub side: crate::model::PlayerOneHand,
    /// Outer grip-edge palm-rejection strip (touches starting here are ignored).
    pub palm_strip: Rect,
    /// Top isolated circular Back button.
    pub back: Rect,
    /// Top compact Episode pill (`Ep X · Title`), separated from Back by 10 dp.
    pub ep_pill: Rect,
    /// Vertical Volume slider card (rest state).
    pub vol_card: Rect,
    /// Vertical Volume slider track inside `vol_card` (top = 100%, bottom = 0%).
    pub vol_track: Rect,
    /// Vertical Brightness slider card (rest state).
    pub bri_card: Rect,
    /// Vertical Brightness slider track inside `bri_card` (top = 100%, bottom = 0%).
    pub bri_track: Rect,
    /// Vertical Timeline slider card (rest state).
    pub seek_card: Rect,
    /// Vertical Timeline slider track inside `seek_card` (top = end, bottom = 00:00).
    pub seek_track: Rect,
    /// Playback capsule directly underneath the vertical trio (`↺10 · ▶︎/⏸ · ↻10`).
    pub play_capsule: Rect,
    pub skip_back: Rect,
    pub play: Rect,
    pub skip_fwd: Rect,
    /// Utility glass pill directly underneath playback (`Settings · Lock · Flip · [CC]`).
    pub util_pill: Rect,
    /// Optional Subtitles button inside `util_pill`.
    pub cc: Option<Rect>,
    /// 1-tap `⇄` side-flip button inside `util_pill`.
    pub flip: Rect,
    /// Bed Lock `🔒` button inside `util_pill`.
    pub lock: Rect,
    /// Settings `⚙` button inside `util_pill`.
    pub settings: Rect,
    /// Optional Skip Intro pill docked cleanly beside the bottom row toward screen center.
    pub skip_intro: Option<Rect>,
    /// Bed Lock hold-to-unlock pill anchored in the active thumb zone.
    pub unlock_pill: Rect,
    /// Vertical bounds `[focus_top, focus_bottom]` for Hold-to-Expand Focus Mode rails.
    pub focus_top: f32,
    pub focus_bottom: f32,
}

impl OneHandRects {
    /// Rest card rect for a given vertical slider.
    pub fn rest_card(&self, which: OneHandFocus) -> Rect {
        match which {
            OneHandFocus::Volume => self.vol_card,
            OneHandFocus::Brightness => self.bri_card,
            OneHandFocus::Timeline => self.seek_card,
        }
    }

    /// Expanded Focus Mode card (~78–82% screen height), horizontally centered on the grabbed
    /// card while staying strictly clear of the palm rejection strip.
    pub fn focus_card(&self, which: OneHandFocus, d: f32) -> Rect {
        let rest = self.rest_card(which);
        let w = match which {
            OneHandFocus::Timeline => 88.0 * d,
            OneHandFocus::Volume | OneHandFocus::Brightness => 80.0 * d,
        };
        let cx = rest.x + rest.w * 0.5;
        let x = if self.side == crate::model::PlayerOneHand::Right {
            let max_right = self.palm_strip.x;
            (cx - w * 0.5).min(max_right - w)
        } else {
            let min_left = self.palm_strip.x + self.palm_strip.w;
            (cx - w * 0.5).max(min_left)
        };
        Rect::new(x, self.focus_top, w, (self.focus_bottom - self.focus_top).max(160.0 * d))
    }

    /// Vertical track inside the expanded Focus Mode card (top = 100%, bottom = 0%).
    pub fn focus_track(&self, which: OneHandFocus, d: f32) -> Rect {
        let c = self.focus_card(which, d);
        let pad_v = 34.0 * d;
        Rect::new(c.x, c.y + pad_v, c.w, (c.h - 2.0 * pad_v).max(80.0 * d))
    }

    /// Floating readout callout positioned cleanly beside the expanded rail toward screen center.
    pub fn focus_callout(&self, which: OneHandFocus, d: f32, screen_w: f32) -> Rect {
        let c = self.focus_card(which, d);
        let cw = 216.0 * d;
        let ch = 84.0 * d;
        let gap = 14.0 * d;
        let x = if self.side == crate::model::PlayerOneHand::Right {
            (c.x - gap - cw).max(12.0 * d)
        } else {
            (c.x + c.w + gap).min(screen_w - cw - 12.0 * d)
        };
        let y = c.y + (c.h - ch) * 0.5;
        Rect::new(x, y, cw, ch)
    }
}

/// Zero-jump reachable relative mapping for a vertical Focus Mode rail (top = 1.0, bottom = `min_val`).
/// Touch-down at `start_y` always yields `start_val` with zero jump, while sliding up/down to the
/// top or bottom of `track` is guaranteed to reach `1.0` or `min_val`.
fn vertical_focus_frac(track: Rect, start_val: f32, start_y: f32, y: f32, min_val: f32, d: f32) -> f32 {
    let start_val = start_val.clamp(min_val, 1.0);
    let span = (1.0 - min_val).max(0.01);
    let h = track.h.max(40.0 * d);
    let dy = start_y - y; // positive when dragging UP
    if dy.abs() < 0.001 {
        return start_val;
    }
    let base_slope = span / h;
    if dy > 0.0 {
        let up_frac = (1.0 - start_val).max(0.0);
        let up_room = (start_y - track.y).max(24.0 * d);
        let reach_slope = up_frac / up_room;
        (start_val + dy * base_slope.max(reach_slope)).clamp(min_val, 1.0)
    } else {
        let down_frac = (start_val - min_val).max(0.0);
        let down_room = (track.y + track.h - start_y).max(24.0 * d);
        let reach_slope = down_frac / down_room;
        (start_val + dy * base_slope.max(reach_slope)).clamp(min_val, 1.0)
    }
}

fn pad_rect(r: Rect, pad: f32) -> Rect {
    Rect::new(r.x - pad, r.y - pad, r.w + 2.0 * pad, r.h + 2.0 * pad)
}

/// How far above the bottom controls the subtitle's bottom edge stands, in dp.
pub const PLAYER_SUB_GAP_DP: f32 = 12.0;
/// The player's note pill: its height and the room kept around it, in dp.
pub const PLAYER_NOTE_H_DP: f32 = 40.0;
pub const PLAYER_NOTE_GAP_DP: f32 = 8.0;

/// A line of the error card's reason (dp), and the most lines it takes.
pub const PLAYER_ERROR_LINE_DP: f32 = 17.0;
pub const PLAYER_ERROR_LINES_MAX: usize = 4;

#[derive(Clone, Copy, Debug)]
pub struct ClipPillRects {
    pub pill: Rect,
    pub save: Rect,
    pub cancel: Rect,
}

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

    /// Active one-hand side (`Some(Right)` or `Some(Left)`) on landscape mobile screens when enabled.
    pub fn player_one_hand_side(&self) -> Option<crate::model::PlayerOneHand> {
        if self.desktop || self.width <= self.height {
            return None;
        }
        match self.settings.player_one_hand {
            crate::model::PlayerOneHand::Off => None,
            side => Some(side),
        }
    }

    /// Complete Vertical Bar + Dot one-hand landscape geometry, or `None` when normal layout is active.
    pub fn player_one_hand_rects(&self) -> Option<OneHandRects> {
        let side = self.player_one_hand_side()?;
        let d = self.density;
        let h_dp = self.height / d.max(0.1);
        let is_right = side == crate::model::PlayerOneHand::Right;
        let safe_active = if is_right { self.right_ins } else { self.left_ins };
        let safe_other = if is_right { self.left_ins } else { self.right_ins };
        // Always clear at least 28 dp from the physical edge (palm dead zone) AND 12 dp past notch/cutout.
        let palm_edge = (safe_active + 12.0 * d).max(ONE_HAND_PALM_DP * d);
        let palm_strip = if is_right {
            Rect::new(self.width - palm_edge, 0.0, palm_edge, self.height)
        } else {
            Rect::new(0.0, 0.0, palm_edge, self.height)
        };
        let anchor_x = if is_right { self.width - palm_edge } else { palm_edge };
        let avail_w = (self.width - palm_edge - safe_other - 16.0 * d).max(200.0 * d);
        let place_x = |w: f32, inset: f32| -> f32 {
            if is_right { anchor_x - inset - w } else { anchor_x + inset }
        };

        // Top isolated cluster: standalone Back disc + 10 dp gap + compact Episode pill.
        let top_y = self.top_ins + 12.0 * d;
        let back_s = 40.0 * d;
        let back = Rect::new(place_x(back_s, 0.0), top_y, back_s, back_s);
        let ep_h = 36.0 * d;
        let ep_w = (260.0 * d).min((avail_w - back_s - 18.0 * d).max(120.0 * d));
        let ep_pill = Rect::new(place_x(ep_w, back_s + 10.0 * d), top_y + (back_s - ep_h) * 0.5, ep_w, ep_h);

        // Upper-mid thumb-zone control cluster directly below `< Episode`, keeping the bottom
        // subtitle zone completely unobstructed on both compact 360 dp and tall 440 dp phones.
        let compact = h_dp < 380.0;
        let pod_w = (224.0 * d).min(avail_w);
        let top_gap = (if compact { 8.0 } else { 10.0 }) * d;
        let row_gap = 8.0 * d;
        let bars_y = top_y + back_s + top_gap;
        let play_h = (if compact { 54.0 } else { 60.0 }) * d;
        let util_h = (if compact { 36.0 } else { 40.0 }) * d;
        let sub_clear = ((h_dp * 0.16).clamp(54.0, 74.0) * d).max(self.bot_ins + 46.0 * d);
        let avail_bars_h = self.height - sub_clear - bars_y - play_h - util_h - 2.0 * row_gap;
        let bars_h = avail_bars_h.clamp(108.0 * d, 152.0 * d);

        // Row 1: Vertical Bar + Dot Trio (Volume · Brightness · Timeline from outer grip edge inward).
        let card_gap = 8.0 * d;
        let vol_w = 64.0 * d;
        let bri_w = 64.0 * d;
        let seek_w = (pod_w - vol_w - bri_w - 2.0 * card_gap).max(72.0 * d);
        let vol_card = Rect::new(place_x(vol_w, 0.0), bars_y, vol_w, bars_h);
        let bri_card = Rect::new(place_x(bri_w, vol_w + card_gap), bars_y, bri_w, bars_h);
        let seek_card = Rect::new(place_x(seek_w, vol_w + card_gap + bri_w + card_gap), bars_y, seek_w, bars_h);
        let pad_v = 26.0 * d;
        let track_h = (bars_h - 2.0 * pad_v).max(40.0 * d);
        let vol_track = Rect::new(vol_card.x, vol_card.y + pad_v, vol_card.w, track_h);
        let bri_track = Rect::new(bri_card.x, bri_card.y + pad_v, bri_card.w, track_h);
        let seek_track = Rect::new(seek_card.x, seek_card.y + pad_v, seek_card.w, track_h);

        // Row 2: Playback capsule (`↺10 · ▶︎/⏸ · ↻10`) flush underneath the vertical trio.
        let play_y = bars_y + bars_h + row_gap;
        let play_capsule = Rect::new(place_x(pod_w, 0.0), play_y, pod_w, play_h);
        let play_s = (if compact { 44.0 } else { 48.0 }) * d;
        let skip_s = (if compact { 38.0 } else { 42.0 }) * d;
        let cap_pad = 12.0 * d;
        let inner_gap = ((pod_w - 2.0 * cap_pad - 2.0 * skip_s - play_s) * 0.5).max(8.0 * d);
        let skip_back = Rect::new(play_capsule.x + cap_pad, play_y + (play_h - skip_s) * 0.5, skip_s, skip_s);
        let play = Rect::new(skip_back.x + skip_s + inner_gap, play_y + (play_h - play_s) * 0.5, play_s, play_s);
        let skip_fwd = Rect::new(play.x + play_s + inner_gap, play_y + (play_h - skip_s) * 0.5, skip_s, skip_s);

        // Row 3: Utility pill (`Settings · Lock · Flip · [CC]`) flush underneath playback.
        let util_y = play_y + play_h + row_gap;
        let util_pill = Rect::new(place_x(pod_w, 0.0), util_y, pod_w, util_h);
        let show_cc = !self.player_narrow_bar();
        let n_slots = if show_cc { 4 } else { 3 };
        let util_pad = 8.0 * d;
        let slot_w = (pod_w - 2.0 * util_pad) / n_slots as f32;
        let slot = |outer_idx: usize| -> Rect {
            let sx = if is_right {
                util_pill.x + util_pill.w - util_pad - (outer_idx + 1) as f32 * slot_w
            } else {
                util_pill.x + util_pad + outer_idx as f32 * slot_w
            };
            Rect::new(sx, util_y, slot_w, util_h)
        };
        let settings = slot(0);
        let lock = slot(1);
        let flip = slot(2);
        let cc = show_cc.then(|| slot(3));

        // Optional Skip Intro pill docked cleanly beside the bottom row toward screen center.
        let skip_intro = self
            .player
            .as_ref()
            .and_then(|p| p.intro_ms.filter(|&(_, end)| p.position_ms < end))
            .map(|_| {
                let w = (114.0 * d).min((avail_w - pod_w - 10.0 * d).max(84.0 * d));
                Rect::new(place_x(w, pod_w + 10.0 * d), util_y, w, util_h)
            });

        // Bed Lock hold-to-unlock pill right inside the active thumb arc.
        let ul_w = pod_w.min(avail_w);
        let ul_h = 52.0 * d;
        let unlock_pill = Rect::new(place_x(ul_w, 0.0), play_y, ul_w, ul_h);

        // Hold-to-Expand Focus Mode vertical span (~80% screen height, clearing subtitles at bottom).
        let focus_top = (self.top_ins + 14.0 * d).max(14.0 * d);
        let focus_bot_clear = ((h_dp * 0.145).clamp(48.0, 68.0) * d).max(self.bot_ins + 40.0 * d);
        let focus_bottom = (self.height - focus_bot_clear).max(focus_top + 180.0 * d);

        Some(OneHandRects {
            side,
            palm_strip,
            back,
            ep_pill,
            vol_card,
            vol_track,
            bri_card,
            bri_track,
            seek_card,
            seek_track,
            play_capsule,
            skip_back,
            play,
            skip_fwd,
            util_pill,
            cc,
            flip,
            lock,
            settings,
            skip_intro,
            unlock_pill,
            focus_top,
            focus_bottom,
        })
    }

    /// Active Hold-to-Expand Focus rail (`Volume`, `Brightness`, or `Timeline`) while the user's
    /// finger is holding one of the vertical one-hand bars, or `None` in rest state.
    pub fn player_one_hand_focus(&self) -> Option<OneHandFocus> {
        if self.player_one_hand_side().is_none() {
            return None;
        }
        let p = self.player.as_ref()?;
        if p.down.is_none() {
            return None;
        }
        match p.drag {
            Drag::VolumeBar { .. } => Some(OneHandFocus::Volume),
            Drag::BrightnessBar { .. } => Some(OneHandFocus::Brightness),
            Drag::SeekBar { .. } => Some(OneHandFocus::Timeline),
            _ => None,
        }
    }

    /// Hold-to-unlock progress in `0.0..=1.0` while pressing the Bed Lock pill (`0.0` at rest).
    pub fn player_unlock_hold_progress(&self) -> f32 {
        let Some(p) = self.player.as_ref() else { return 0.0 };
        if !p.locked || p.drag != Drag::UnlockHold {
            return 0.0;
        }
        let Some(start) = p.unlock_hold_start else { return 0.0 };
        (self.clock_ms.saturating_sub(start) as f32 / BED_UNLOCK_HOLD_MS as f32).clamp(0.0, 1.0)
    }

    /// True while a finger is actively holding the one-hand Bed Lock pill.
    pub fn player_unlock_holding(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.locked && p.drag == Drag::UnlockHold && p.unlock_hold_start.is_some())
    }

    /// True while a finger is dragging the vertical Brightness rail in one-hand mode.
    pub fn player_brightness_held(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.down.is_some() && matches!(p.drag, Drag::BrightnessBar { .. }))
    }

    /// True while a finger is dragging the vertical Volume rail in one-hand mode.
    pub fn player_volume_held(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.down.is_some() && matches!(p.drag, Drag::VolumeBar { .. }))
    }

    /// Geometry of the floating top-center recording pill while a clip is actively recording.
    pub fn player_clip_pill_rects(&self) -> Option<ClipPillRects> {
        let p = self.player.as_ref()?;
        if p.clip_start_ms.is_none() || p.locked || p.pip {
            return None;
        }
        let d = self.density;
        let top_y = self.top_ins + 66.0 * d;
        let pill_w = (232.0 * d).min((self.width - 24.0 * d).max(160.0 * d));
        let pill_h = 36.0 * d;
        let px = (self.width - pill_w) * 0.5;
        let pill = Rect::new(px, top_y, pill_w, pill_h);
        let pad = 4.0 * d;
        let cancel_w = 28.0 * d;
        let save_w = 56.0 * d;
        let cancel = Rect::new(px + pill_w - pad - cancel_w, top_y + pad, cancel_w, pill_h - 2.0 * pad);
        let save = Rect::new(cancel.x - 4.0 * d - save_w, top_y + pad, save_w, pill_h - 2.0 * pad);
        Some(ClipPillRects { pill, save, cancel })
    }

    /// Toggles lossless video clip recording on/off from the Player menu.
    pub fn player_toggle_clip(&mut self, _now: u64) {
        let Some(p) = self.player.as_mut() else { return };
        if p.clip_saving {
            self.toast(self.tr("Already saving a clip..."));
            return;
        }
        if p.clip_start_ms.is_some() {
            self.player_finish_clip();
            return;
        }
        if p.current_video().is_none_or(|v| v.url.is_empty()) {
            self.toast(self.tr("Wait for the video to load first"));
            return;
        }
        p.clip_start_ms = Some(p.position_ms.max(0));
        p.drawer_open = false;
        p.osd_visible = false;
        self.toast(self.tr("Recording clip — tap Save when ready"));
        self.needs_redraw = true;
    }

    /// Cancels an active clip recording without exporting.
    pub fn player_cancel_clip(&mut self) {
        if let Some(p) = self.player.as_mut() {
            p.clip_start_ms = None;
        }
        self.toast(self.tr("Clip cancelled"));
        self.needs_redraw = true;
    }

    /// Stops clip recording and emits `AppCmd::ExportVideoClip` for `[start_ms..end_ms]`.
    pub fn player_finish_clip(&mut self) {
        let Some(p) = self.player.as_mut() else { return };
        let Some(raw_start) = p.clip_start_ms.take() else { return };
        let raw_end = p.position_ms.max(0);
        let (start_ms, end_ms) = if raw_end >= raw_start { (raw_start, raw_end) } else { (raw_end, raw_start) };
        if end_ms - start_ms < 500 {
            self.toast(self.tr("Clip is too short (record at least 1 second)"));
            self.needs_redraw = true;
            return;
        }
        let Some(v) = p.current_video().cloned() else {
            self.toast(self.tr("No video playing"));
            return;
        };
        if v.url.is_empty() {
            self.toast(self.tr("No video playing"));
            return;
        }
        let audio_url = v.audio.first().map(|a| a.url.clone()).filter(|u| !u.is_empty());
        let ep_name = p.episode().name.clone();
        let stem = Self::page_save_name(&p.manga.title, &ep_name, 1);
        let stem = stem.strip_suffix("_p001").unwrap_or(&stem);
        let suggested_name = format!("{stem}_clip_{}s_{}s", start_ms / 1000, end_ms / 1000);
        p.clip_saving = true;
        let dur_s = ((end_ms - start_ms) / 1000).max(1);
        self.toast(format!("Saving {dur_s}s clip..."));
        self.cmds.push(AppCmd::ExportVideoClip {
            url: v.url,
            audio_url,
            headers: v.headers,
            start_ms,
            end_ms,
            suggested_name,
        });
        self.needs_redraw = true;
    }

    /// Reports the result of a background video clip export.
    pub fn on_video_clip_saved(&mut self, place: Option<&str>, error: Option<&str>) {
        if let Some(p) = self.player.as_mut() {
            p.clip_saving = false;
        }
        if let Some(e) = error.filter(|s| !s.is_empty()) {
            self.toast(format!("Couldn't save clip: {e}"));
        } else if let Some(p) = place.filter(|s| !s.is_empty()) {
            self.toast(format!("Saved clip to {p}"));
        } else {
            self.toast(self.tr("Saved video clip"));
        }
        self.needs_redraw = true;
    }

    /// A phone, a tablet or a folded-out phone can turn the picture; a computer window's shape is
    /// the viewer's own.
    pub fn player_shows_rotate(&self) -> bool {
        !self.desktop
    }

    /// The rotate button is always on the bar of a phone (an upright phone needs it most). On a
    /// narrow bar it is the Subtitles button that gives way (see `player_shows_subs_button`).
    pub fn player_rotate_on_bar(&self) -> bool {
        self.player_shows_rotate() && self.player_one_hand_side().is_none()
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
        if let Some(oh) = self.player_one_hand_rects() {
            return oh.back;
        }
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
        if let Some(oh) = self.player_one_hand_rects() {
            return if self.player_locked() { oh.unlock_pill } else { oh.lock };
        }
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
        if let Some(oh) = self.player_one_hand_rects() {
            return oh.settings;
        }
        if !self.modern() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let (d, bar) = (self.density, self.player_top_bar());
        self.player_top_box(bar.x + bar.w - MEDIA_PAD_DP * d - MEDIA_BTN_DP * d - self.player_end_room(), MEDIA_BTN_DP * d)
    }

    /// The CC button left of the quality button (Modern: left of the settings button); in
    /// Classic only when the video has subtitle tracks.
    pub fn player_subs_rect(&self) -> Rect {
        if let Some(oh) = self.player_one_hand_rects() {
            return oh.cc.unwrap_or_else(|| Rect::new(0.0, 0.0, 0.0, 0.0));
        }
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

    /// Toggles playback; if the last episode is paused right at EOF, rewinds to 0 and replays.
    pub(crate) fn player_toggle_play(&mut self) {
        let Some(p) = self.player.as_mut() else { return };
        if p.playing {
            p.playing = false;
            self.cmds.push(AppCmd::PausePlayer);
        } else {
            let at_eof = p.duration_ms > 0 && p.position_ms + 500 >= p.duration_ms;
            if at_eof {
                p.position_ms = 0;
                self.cmds.push(AppCmd::SeekPlayer { ms: 0 });
            }
            p.playing = true;
            self.cmds.push(AppCmd::ResumePlayer);
        }
    }

    /// A button in the picture-in-picture window: -1 skip back, 0 play / pause, 1 skip forward.
    pub fn on_pip_action(&mut self, action: i32) {
        let skip_ms = self.settings.player_skip_s.max(1) as i64 * 1000;
        if action == 0 {
            self.player_toggle_play();
            return;
        }
        let Some(p) = self.player.as_mut() else { return };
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
        if let Some(oh) = self.player_one_hand_rects() {
            return oh.play;
        }
        let d = self.density;
        Rect::new(self.width * 0.5 - 36.0 * d, self.height * 0.5 - 36.0 * d, 72.0 * d, 72.0 * d)
    }

    /// −skip (`dir` < 0) or +skip button beside play.
    pub fn player_skip_rect(&self, dir: i32) -> Rect {
        if let Some(oh) = self.player_one_hand_rects() {
            return if dir < 0 { oh.skip_back } else { oh.skip_fwd };
        }
        let d = self.density;
        // Modern: 40 between the buttons, the play button 72 across and the others 56.
        let off = if self.modern() { 104.0 } else { 150.0 } * d * dir.signum() as f32;
        Rect::new(self.width * 0.5 + off - 28.0 * d, self.height * 0.5 - 28.0 * d, 56.0 * d, 56.0 * d)
    }

    /// The seek bar's touch strip; the line runs along its middle.
    pub fn player_seekbar_rect(&self) -> Rect {
        if let Some(oh) = self.player_one_hand_rects() {
            return oh.seek_track;
        }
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
        if self.player_one_hand_side().is_some() {
            // Upper-mid one-hand controls leave the bottom subtitle band completely clear.
            return self.height - self.bot_ins;
        }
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
        if form <= 0.0 || self.screen != Screen::Player || self.player_one_hand_side().is_some() {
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
        let left_hand = self.player_one_hand_side() == Some(crate::model::PlayerOneHand::Left);
        let w = (360.0 * d).min(avail * 0.85);
        if self.modern() {
            // A glass panel 16 in from the edges (clear of side safe areas), anchored to the active thumb side.
            let top = self.top_ins + 16.0 * d;
            let w = (360.0 * d).min((avail - 32.0 * d).max(1.0));
            let x = if left_hand { self.left_ins + 16.0 * d } else { self.width - self.right_ins - 16.0 * d - w };
            return Rect::new(x, top, w, (self.height - self.bot_ins - 16.0 * d - top).max(1.0));
        }
        let x = if left_hand { self.left_ins } else { self.width - self.right_ins - w };
        Rect::new(x, 0.0, w, self.height)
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

    /// True while the player has an active timer/countdown (OSD auto-hide while playing,
    /// long-press 2x boost, temporary gesture/note/lock-hint pill, or torrent stall poll).
    pub fn player_wants_tick(&self) -> bool {
        let Some(p) = self.player.as_ref() else { return false };
        let osd_countdown = p.osd_visible && p.playing && p.error.is_none() && !p.drawer_open && !self.jump_open && p.down.is_none();
        let lock_hint = p.locked && self.clock_ms < p.lock_hint_until;
        let unlock_hold = p.locked && p.drag == Drag::UnlockHold && p.unlock_hold_start.is_some();
        let long_press = p.down.is_some() && !p.moved && !p.boosted && !p.locked && !p.drawer_open && p.playing && p.drag == Drag::None;
        osd_countdown
            || long_press
            || p.hud.is_some()
            || p.note.is_some()
            || lock_hint
            || unlock_hold
            || (p.torrent_hash.is_some() && (p.loading || p.buffering))
    }

    /// Exact epoch millisecond when the player next needs `player_tick` to expire a timer or poll
    /// torrent stats, or `None` when idle (so hosts sleep at 0 FPS while paused or locked).
    pub fn player_tick_wake_ms(&self) -> Option<u64> {
        let p = self.player.as_ref()?;
        let mut wake: Option<u64> = None;
        let mut push = |at: u64| {
            wake = Some(wake.map_or(at, |cur| cur.min(at)));
        };
        if p.osd_visible && p.playing && p.error.is_none() && !p.drawer_open && !self.jump_open && p.down.is_none() {
            push(p.osd_until);
        }
        if let Some((_, _, at)) = p.down
            && !p.moved
            && !p.boosted
            && !p.locked
            && !p.drawer_open
            && p.playing
            && p.drag == Drag::None
        {
            push(at.saturating_add(LONG_PRESS_MS));
        }
        if let Some((_, until)) = p.hud
            && p.down.is_none()
        {
            push(until);
        }
        if let Some((_, until)) = p.note.as_ref() {
            push(*until);
        }
        if p.locked && p.drag == Drag::UnlockHold && p.unlock_hold_start.is_some() {
            push(self.clock_ms.saturating_add(16));
        } else if p.locked && self.clock_ms < p.lock_hint_until {
            push(p.lock_hint_until);
        }
        if p.torrent_hash.is_some() && (p.loading || p.buffering) {
            let next = if p.torrent_poll_at > 0 {
                p.torrent_poll_at.saturating_add(1_000)
            } else {
                self.clock_ms.saturating_add(1)
            };
            push(next);
        }
        wake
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
        if p.locked
            && p.drag == Drag::UnlockHold
            && let Some(start) = p.unlock_hold_start
        {
            p.lock_hint_until = now + BED_LOCK_HINT_MS;
            if now >= start.saturating_add(BED_UNLOCK_HOLD_MS) {
                p.locked = false;
                p.unlock_hold_start = None;
                p.drag = Drag::Done;
                p.osd_visible = true;
                p.osd_until = now + OSD_MS;
                self.needs_redraw = true;
            }
        }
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
                    if matches!(p.drag, Drag::Seek { .. } | Drag::SeekBar { .. }) && matches!(p.hud, Some((Hud::Seek { .. }, _))) {
                        p.hud = None;
                    }
                    // A brightness or volume drag the system took away goes back to where it began.
                    match p.drag {
                        Drag::Brightness { start } | Drag::BrightnessBar { start, .. } => {
                            p.brightness = start;
                            p.hud = None;
                            self.cmds.push(AppCmd::SetBrightness { frac: start });
                        }
                        Drag::Volume { start } | Drag::VolumeBar { start, .. } => {
                            p.volume = start;
                            p.hud = None;
                            self.cmds.push(AppCmd::SetVolume { frac: start });
                        }
                        _ => {}
                    }
                    p.unlock_hold_start = None;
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
        self.player.as_ref().is_some_and(|p| p.down.is_some() && matches!(p.drag, Drag::SeekBar { .. }))
    }

    fn player_down(&mut self, x: f32, y: f32, now: u64) {
        let bar = self.player_seekbar_rect();
        let drawer = self.player_drawer_rect();
        let one_hand = self.player_one_hand_rects();
        // A finger that goes down in the strip the phone keeps for its Back gesture, or
        // strictly inside the OS status bar cutout at the very top, belongs to the system:
        // never fire player taps, drags, or episode switches from a status-bar pull.
        let in_strip = self.in_gesture_strip(x);
        let in_status_bar = !self.desktop && self.top_ins > 0.0 && y < self.top_ins;
        // Bed-safe palm-rejection bezel strip on the active hand side.
        let in_palm = one_hand.is_some_and(|oh| x >= oh.palm_strip.x && x <= oh.palm_strip.x + oh.palm_strip.w);
        // With the "can't play" card up the time bar is not drawn, so it does not seek either.
        let failed = self.player_failed();
        let Some(p) = self.player.as_mut() else { return };
        p.down = Some((x, y, now));
        p.moved = false;
        p.drag = Drag::None;
        p.unlock_hold_start = None;
        if p.drawer_open && drawer.contains(x, y) {
            p.drag = Drag::Drawer { last_y: y };
        } else if in_palm || in_status_bar {
            p.drag = Drag::PalmIgnored;
        } else if in_strip {
            p.drag = Drag::Done;
        } else if p.locked {
            if let Some(oh) = one_hand
                && now < p.lock_hint_until
                && oh.unlock_pill.contains(x, y)
            {
                p.drag = Drag::UnlockHold;
                p.unlock_hold_start = Some(now);
                p.lock_hint_until = now + BED_LOCK_HINT_MS;
                self.needs_redraw = true;
            }
        } else if p.osd_visible && !p.drawer_open && !failed {
            if let Some(oh) = one_hand {
                // Vertical Bar + Dot Hold-to-Expand Focus: immediate focus expansion with ZERO jump
                // on touch-down (value starts anchored at the current level and moves smoothly).
                if oh.vol_card.contains(x, y) {
                    p.drag = Drag::VolumeBar { start: p.volume, start_y: y };
                    p.osd_until = now + OSD_MS;
                    self.needs_redraw = true;
                } else if oh.bri_card.contains(x, y) {
                    p.drag = Drag::BrightnessBar { start: p.brightness, start_y: y };
                    p.osd_until = now + OSD_MS;
                    self.needs_redraw = true;
                } else if oh.seek_card.contains(x, y) && p.duration_ms > 0 {
                    p.drag = Drag::SeekBar { start_pos: p.position_ms, start_y: y };
                    p.hud = Some((Hud::Seek { target_ms: p.position_ms, delta_ms: 0 }, now + 2_000));
                    p.osd_until = now + OSD_MS;
                    self.needs_redraw = true;
                }
            } else if bar.contains(x, y) && p.duration_ms > 0 {
                p.drag = Drag::SeekBar { start_pos: p.position_ms, start_y: y };
                let t = seekbar_target(bar, x, p.duration_ms);
                p.hud = Some((Hud::Seek { target_ms: t, delta_ms: t - p.position_ms }, now + 2_000));
                p.osd_until = now + OSD_MS;
            }
        }
    }

    fn player_move(&mut self, x: f32, y: f32, now: u64) {
        let (w, h, d) = (self.width, self.height, self.density);
        let bar = self.player_seekbar_rect();
        let one_hand = self.player_one_hand_rects();
        let max_scroll = self.player_drawer_max_scroll();
        let Some(p) = self.player.as_mut() else { return };
        let Some((dx0, dy0, _)) = p.down else { return };
        let (dx, dy) = (x - dx0, y - dy0);
        if dx.hypot(dy) > 10.0 * d {
            p.moved = true;
        }
        match p.drag {
            Drag::PalmIgnored => return,
            Drag::UnlockHold => {
                if one_hand.is_some_and(|oh| !pad_rect(oh.unlock_pill, 16.0 * d).contains(x, y)) {
                    p.unlock_hold_start = None;
                    p.drag = Drag::Done;
                }
                return;
            }
            Drag::VolumeBar { start, start_y } => {
                if let Some(oh) = one_hand {
                    let track = oh.focus_track(OneHandFocus::Volume, d);
                    let frac = vertical_focus_frac(track, start, start_y, y, 0.0, d);
                    p.volume = frac;
                    p.osd_until = now + OSD_MS;
                    self.cmds.push(AppCmd::SetVolume { frac });
                    self.needs_redraw = true;
                }
                return;
            }
            Drag::BrightnessBar { start, start_y } => {
                if let Some(oh) = one_hand {
                    let track = oh.focus_track(OneHandFocus::Brightness, d);
                    let frac = vertical_focus_frac(track, start, start_y, y, 0.02, d);
                    p.brightness = frac;
                    p.osd_until = now + OSD_MS;
                    self.cmds.push(AppCmd::SetBrightness { frac });
                    self.needs_redraw = true;
                }
                return;
            }
            Drag::Drawer { last_y } => {
                p.drawer_scroll = (p.drawer_scroll - (y - last_y)).max(0.0);
                p.drawer_scroll = p.drawer_scroll.min(max_scroll);
                p.drag = Drag::Drawer { last_y: y };
                return;
            }
            Drag::SeekBar { start_pos, start_y } => {
                let (t, delta) = if let Some(oh) = one_hand {
                    let track = oh.focus_track(OneHandFocus::Timeline, d);
                    let start_frac = if p.duration_ms > 0 {
                        (start_pos as f32 / p.duration_ms as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let frac = vertical_focus_frac(track, start_frac, start_y, y, 0.0, d);
                    let target = (frac as f64 * p.duration_ms.max(0) as f64).round() as i64;
                    (target, target - start_pos)
                } else {
                    let target = seekbar_target(bar, x, p.duration_ms);
                    (target, target - p.position_ms)
                };
                p.hud = Some((Hud::Seek { target_ms: t, delta_ms: delta }, now + 2_000));
                p.osd_until = now + OSD_MS;
                self.needs_redraw = true;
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
        let slop = if one_hand.is_some() { 24.0 } else { 16.0 } * d;
        let axis_ratio = if one_hand.is_some() { 1.5 } else { 1.2 };
        if p.drag == Drag::None && !from_edge && dx.hypot(dy) >= slop {
            p.drag = if dx.abs() > dy.abs() * axis_ratio && p.duration_ms > 0 {
                Drag::Seek { start_pos: p.position_ms }
            } else if desktop {
                // A computer has no brightness swipe; the volume is on the keys and wheel.
                Drag::Done
            } else if one_hand.is_some() {
                // One-hand bed mode: vertical swipe is always Volume-only (brightness lives inside the HUD).
                Drag::Volume { start: p.volume }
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
        let one_hand_active = self.player_one_hand_side().is_some();
        let Some(p) = self.player.as_mut() else { return };
        p.down = None;
        let drag = p.drag;
        p.drag = Drag::None;
        p.unlock_hold_start = None;
        if p.boosted {
            p.boosted = false;
            p.hud = None;
            let speed = p.speed;
            self.cmds.push(AppCmd::SetPlayerSpeed { speed });
            return;
        }
        match drag {
            Drag::PalmIgnored => return,
            Drag::UnlockHold => {
                // Released before the 0.5s Bed Lock hold finished: stay locked and keep hint up briefly.
                p.lock_hint_until = now + BED_LOCK_HINT_MS;
                return;
            }
            Drag::VolumeBar { .. } | Drag::BrightnessBar { .. } => {
                p.hud = None;
                p.osd_until = now + OSD_MS;
                self.needs_redraw = true;
                return;
            }
            Drag::Seek { start_pos } => {
                if let Some((Hud::Seek { target_ms, .. }, _)) = p.hud {
                    if one_hand_active && (target_ms - start_pos).abs() < 1_000 {
                        // Bed-safe drag-back to ±0s cancels seek cleanly.
                        p.hud = None;
                        return;
                    }
                    p.position_ms = target_ms;
                    p.hud = Some((Hud::Seek { target_ms, delta_ms: 0 }, now + 700));
                    p.osd_until = now + OSD_MS;
                    self.cmds.push(AppCmd::SeekPlayer { ms: target_ms });
                }
                return;
            }
            Drag::SeekBar { start_pos, .. } => {
                if let Some((Hud::Seek { target_ms, .. }, _)) = p.hud {
                    if one_hand_active {
                        p.hud = None;
                        p.osd_until = now + OSD_MS;
                        if target_ms != start_pos {
                            p.position_ms = target_ms;
                            self.cmds.push(AppCmd::SeekPlayer { ms: target_ms });
                        }
                        self.needs_redraw = true;
                    } else {
                        p.position_ms = target_ms;
                        p.hud = Some((Hud::Seek { target_ms, delta_ms: 0 }, now + 700));
                        p.osd_until = now + OSD_MS;
                        self.cmds.push(AppCmd::SeekPlayer { ms: target_ms });
                    }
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
        if let Some(cp) = self.player_clip_pill_rects() {
            if cp.cancel.contains(x, y) {
                self.player_cancel_clip();
                return;
            }
            if cp.save.contains(x, y) || cp.pill.contains(x, y) {
                self.player_finish_clip();
                return;
            }
        }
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
        let one_hand = self.player_one_hand_rects();
        let Some(p) = self.player.as_mut() else { return };

        if p.locked {
            if one_hand.is_some() {
                // Bed Lock in one-hand mode requires holding the unlock pill for 0.5s; a tap only wakes the hint.
                p.lock_hint_until = now + BED_LOCK_HINT_MS;
                return;
            }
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
        // Never intercept an intentional tap on a visible one-hand HUD control right after waking the HUD.
        let hit_one_hand_ctl = p.osd_visible
            && one_hand.is_some_and(|oh| {
                oh.back.contains(x, y)
                    || oh.ep_pill.contains(x, y)
                    || oh.util_pill.contains(x, y)
                    || (!failed
                        && (oh.play_capsule.contains(x, y)
                            || oh.vol_card.contains(x, y)
                            || oh.bri_card.contains(x, y)
                            || oh.seek_card.contains(x, y)
                            || oh.skip_intro.is_some_and(|r| r.contains(x, y))))
            });
        if !hit_one_hand_ctl
            && let Some((tx, at, osd_before)) = p.last_tap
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
            if let Some(oh) = one_hand {
                if oh.back.contains(x, y) {
                    self.close_player(db);
                    return;
                }
                if oh.flip.contains(x, y) {
                    self.settings.player_one_hand = oh.side.flipped();
                    let _ = db.save_settings(&self.settings);
                    self.needs_redraw = true;
                    return;
                }
                if oh.lock.contains(x, y) {
                    p.locked = true;
                    p.osd_visible = false;
                    p.unlock_hold_start = None;
                    p.lock_hint_until = now + BED_LOCK_HINT_MS;
                    return;
                }
                if oh.cc.is_some_and(|r| r.contains(x, y)) {
                    self.open_subtitles_list();
                    return;
                }
                if oh.settings.contains(x, y) {
                    p.drawer_open = true;
                    p.panel = PlayerPanel::Menu;
                    p.drawer_scroll = 0.0;
                    return;
                }
                if oh.ep_pill.contains(x, y) {
                    if p.episodes.len() > 1 {
                        self.open_jump_list();
                    }
                    return;
                }
                if !failed {
                    if let (Some(r), Some((_, end))) = (oh.skip_intro, p.intro_ms)
                        && r.contains(x, y)
                    {
                        p.position_ms = end.clamp(0, p.duration_ms.max(end));
                        p.hud = Some((Hud::Seek { target_ms: end, delta_ms: 0 }, now + 800));
                        self.cmds.push(AppCmd::SeekPlayer { ms: end });
                        return;
                    }
                    if oh.play.contains(x, y) {
                        self.player_toggle_play();
                        return;
                    }
                    for (r, s) in [(oh.skip_back, -1i64), (oh.skip_fwd, 1)] {
                        if r.contains(x, y) {
                            let target = (p.position_ms + s * skip_ms).clamp(0, p.duration_ms.max(0));
                            p.position_ms = target;
                            p.hud = Some((Hud::Seek { target_ms: target, delta_ms: s * skip_ms }, now + 800));
                            self.cmds.push(AppCmd::SeekPlayer { ms: target });
                            return;
                        }
                    }
                    if oh.play_capsule.contains(x, y) || oh.vol_card.contains(x, y) || oh.bri_card.contains(x, y) || oh.seek_card.contains(x, y) {
                        return;
                    }
                }
                if oh.util_pill.contains(x, y) {
                    return;
                }
            } else {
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
                self.player_toggle_play();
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
        }

        if desktop {
            if p.osd_visible && fullscreen.contains(x, y) {
                p.osd_until = now + OSD_MS;
                self.cmds.push(AppCmd::ToggleFullscreen);
                return;
            }
            // As in other video players: a click plays or pauses, a double click is full screen.
            let double = p.last_tap.is_some_and(|(_, at, _)| now.saturating_sub(at) <= DOUBLE_TAP_MS);
            p.osd_visible = true;
            p.osd_until = now + OSD_MS;
            p.last_tap = if double { None } else { Some((x, now, true)) };
            self.player_toggle_play();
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
            self.maybe_auto_sync(db);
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
        if self.settings.player_autoplay_next
            && self.player.as_ref().is_some_and(|p| p.has_next_episode())
        {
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
    crate::time::now_ms()
}

fn seekbar_target(bar: Rect, x: f32, duration_ms: i64) -> i64 {
    let frac = ((x - bar.x) / bar.w.max(1.0)).clamp(0.0, 1.0);
    (frac as f64 * duration_ms as f64).round() as i64
}

impl AppState {
    /// Opens the player on an anime episode and asks the extension for its servers. An add-on
    /// episode started from a page lists its versions over that page first.
    pub fn open_player(&mut self, manga: MangaItem, episodes: Vec<ChapterItem>, idx: usize) {
        if episodes.get(idx).is_some_and(|ep| self.pick_on_page(&manga, ep)) {
            self.open_pre_pick(manga, episodes, idx);
            return;
        }
        self.open_player_with(manga, episodes, idx, None);
    }

    /// The player opens at once, whatever the title is (the version list, if any, is in it).
    pub(crate) fn open_player_now(&mut self, manga: MangaItem, episodes: Vec<ChapterItem>, idx: usize) {
        self.open_player_with(manga, episodes, idx, None);
    }

    /// Opens the player; with `servers` (the versions the page's pick fetched) nothing is
    /// fetched again.
    pub(crate) fn open_player_with(&mut self, manga: MangaItem, episodes: Vec<ChapterItem>, idx: usize, servers: Option<Vec<crate::player::Server>>) {
        let Some(ep) = episodes.get(idx) else { return };
        self.close_jump_list();
        let url = ep.url.clone();
        let downloaded = ep.downloaded_path.clone();
        let source_id = manga.source_id;
        let back = if self.screen == Screen::Player {
            self.player.as_ref().map(|p| p.return_to.clone()).unwrap_or(Screen::MangaDetail)
        } else {
            self.screen.clone()
        };
        let was_pip = self.player.as_ref().is_some_and(|p| p.pip);
        // The next episode in the same session keeps what the rotate button and speed menu chose.
        let upright_lock = self.player.as_ref().and_then(|p| p.upright_lock);
        let prev_speed = self.player.as_ref().map_or(1.0, |p| p.speed);
        if self.player.is_some() {
            self.cmds.push(AppCmd::StopPlayer);
        } else {
            self.cmds.push(AppCmd::PlayerScreen { on: true });
        }
        let mut player = crate::player::PlayerState::new(manga, episodes, idx, back);
        // The drawing keeps the last subtitle it parsed under its number: a new player must not
        // count its numbers from zero again and meet one it still holds.
        self.player_sessions += 1;
        player.sub_gen = self.player_sessions << 32;
        self.player = Some(player);
        if let Some(p) = self.player.as_mut() {
            p.pip = was_pip;
            p.upright_lock = upright_lock;
            p.speed = prev_speed;
        }
        self.screen = Screen::Player;
        self.refresh_secure_screen();
        if let (Some(servers), Some(p)) = (servers, self.player.as_mut()) {
            p.servers = servers;
            p.loading = false;
            return;
        }
        let saved = self
            .video_links
            .get(&(source_id, url.clone()))
            .filter(|s| s.saved_at.elapsed() < crate::player::LINK_TTL)
            .cloned();
        if downloaded.is_empty()
            && let Some(saved) = saved
            && let Some(p) = self.player.as_mut()
        {
            p.servers = saved.servers;
            p.current = Some(saved.current);
            p.from_saved_links = true;
            self.start_video(saved.video);
        } else if downloaded.is_empty() {
            self.cmds.push(AppCmd::FetchVideos { source_id, episode_url: url });
        } else {
            self.cmds.push(AppCmd::LoadDownloadedEpisode { path: downloaded });
        }
    }

    /// An upscaler is worth running when the picture is shown at 1.2x its height or more
    /// (the rule Anime4K's own shaders use).
    pub fn anime4k_worth_it(video_h: i32, shown_h: f32) -> bool {
        video_h > 0 && shown_h >= video_h as f32 * 1.2
    }

    fn is_not_found_error(raw: &str) -> bool {
        let low = raw.to_ascii_lowercase();
        if low.contains("not found") {
            return true;
        }
        let bytes = low.as_bytes();
        let mut i = 0;
        while let Some(pos) = low[i..].find("404") {
            let start = i + pos;
            let end = start + 3;
            let prev_digit = start > 0 && bytes[start - 1].is_ascii_digit();
            let next_digit = end < bytes.len() && bytes[end].is_ascii_digit();
            if !prev_digit && !next_digit {
                return true;
            }
            i = end;
        }
        false
    }

    /// Kotlin's answer to `FetchVideos`: pick a video and resolve it.
    pub fn on_videos_loaded(&mut self, json: &str, err: &str) {
        if let Some(p) = self.player.as_ref() {
            let retry = AppCmd::FetchVideos { source_id: p.manga.source_id, episode_url: p.episode().url.clone() };
            if self.capture_browser_check(err, retry) { return; }
        }
        if self.on_pre_pick_answer(json, err) {
            return;
        }
        if !err.is_empty() {
            let refresh_cmd = self
                .player
                .as_mut()
                .filter(|p| {
                    !p.refreshed_episodes
                        && !crate::addons::is_torrentio_source(p.manga.source_id)
                        && p.episode().downloaded_path.is_empty()
                        && Self::is_not_found_error(err)
                })
                .map(|p| {
                    p.refreshed_episodes = true;
                    p.waiting_episodes_refresh = true;
                    p.refresh_fallback_error = Some(plain_module_error(err));
                    p.error = None;
                    p.loading = true;
                    AppCmd::FetchChapters {
                        source_id: p.manga.source_id,
                        manga_url: p.manga.url.clone(),
                        manga_title: p.manga.title.clone(),
                        background: false,
                    }
                });
            if let Some(cmd) = refresh_cmd {
                self.cmds.push(cmd);
                return;
            }
        }
        let Some(p) = self.player.as_mut() else { return };
        p.servers = crate::player::parse_servers(json);
        p.loading = false;
        if !err.is_empty() {
            p.error = Some(plain_module_error(err));
            p.osd_visible = true;
            return;
        }
        self.play_or_look_further();
    }

    /// Starts the best video on offer. With none: loads an on-demand server not yet
    /// tried, else asks for the list once more (sites hide their own failures behind an
    /// empty list), else says so and waits for a tap on the message.
    pub(crate) fn play_or_look_further(&mut self) {
        // The Torrentio add-on's episodes list the versions first and wait for a pick.
        if self.versions_first() && !self.version_rows().is_empty() {
            if let Some(p) = self.player.as_mut() {
                p.error = None;
                p.loading = false;
            }
            self.open_versions_list();
            return;
        }
        let quality = self.settings.player_quality.clone();
        let Some(p) = self.player.as_mut() else { return };
        if let Some((s, v)) = crate::player::next_video(&p.servers, &p.tried_videos, &quality) {
            p.error = None;
            p.loading = true;
            p.current = Some((s, v));
            let video = p.servers[s].videos[v].clone();
            if video.token.starts_with(crate::player::LOCAL_TOKEN) {
                self.start_video(video);
            } else {
                p.torrent_hash = ui_versions::token_hash(&video.token).map(str::to_string);
                p.torrent = None;
                p.torrent_line.clear();
                p.torrent_poll_at = 0;
                self.cmds.push(AppCmd::ResolveVideo { token: video.token });
            }
            return;
        }
        if let Some(token) = p
            .servers
            .iter()
            .find(|s| s.lazy && s.videos.is_empty() && !p.tried_hosters.contains(&s.token))
            .map(|s| s.token.clone())
        {
            p.tried_hosters.push(token.clone());
            p.loading = true;
            self.cmds.push(AppCmd::LoadHoster { token });
            return;
        }
        if !p.refetched {
            p.refetched = true;
            p.loading = true;
            p.tried_hosters.clear();
            p.tried_videos.clear();
            self.request_episode_videos();
            return;
        }
        p.loading = false;
        p.error = Some("The site sent no video for this episode. It may be busy.".into());
        p.osd_visible = true;
    }

    /// Asks for the open episode's videos: from disk when downloaded, else from the extension.
    pub(crate) fn request_episode_videos(&mut self) {
        let Some(p) = self.player.as_ref() else { return };
        let ep = p.episode();
        let cmd = if ep.downloaded_path.is_empty() {
            AppCmd::FetchVideos { source_id: p.manga.source_id, episode_url: ep.url.clone() }
        } else {
            AppCmd::LoadDownloadedEpisode { path: ep.downloaded_path.clone() }
        };
        self.cmds.push(cmd);
    }

    /// A saved link (or a server handle saved with it) stopped working: forget it and
    /// fetch fresh links, carrying on from where playback was.
    fn replace_saved_links(&mut self) {
        let Some(p) = self.player.as_mut() else { return };
        self.video_links.remove(&(p.manga.source_id, p.episode().url.clone()));
        p.from_saved_links = false;
        if p.position_ms > 0 {
            p.resume_ms = p.position_ms;
        }
        p.started = false;
        p.servers.clear();
        p.current = None;
        p.error = None;
        p.loading = true;
        p.refetched = false;
        p.tried_hosters.clear();
        p.tried_videos.clear();
        self.request_episode_videos();
    }

    /// Returns true if switching from `cur_server` to `cand_server` would unexpectedly jump
    /// between Sub and Dub/English audio tracks.
    fn crosses_sub_dub(cur_server: &str, cand_server: &str) -> bool {
        let tag = |s: &str| {
            let low = s.to_ascii_lowercase();
            let sub = low.contains("(sub)") || low.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "sub" || w == "jpn");
            let dub = low.contains("(dub)") || low.contains("(english)") || low.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "dub" || w == "eng" || w == "english");
            (sub, dub)
        };
        let (cs, cd) = tag(cur_server);
        let (ns, nd) = tag(cand_server);
        (cs && !cd && nd && !ns) || (cd && !cs && ns && !nd)
    }

    /// Tries the next untried video across loaded servers, or the next untried compatible lazy
    /// hoster, before surfacing a failure card to the user.
    fn try_next_server_or_hoster(&mut self) -> bool {
        let quality = self.settings.player_quality.clone();
        let addon = self.player.as_ref().is_some_and(|p| {
            p.torrent_hash.is_some() || p.current_video().is_some_and(|v| Self::is_addon_token(&v.token))
        });
        if addon {
            return false;
        }
        let Some(p) = self.player.as_mut() else { return false };
        let cur_server_name = p
            .current
            .and_then(|(si, _)| p.servers.get(si))
            .map(|s| s.name.clone())
            .unwrap_or_default();
        if let Some(cur) = p.current_video().map(|v| v.token.clone()) {
            if cur.starts_with(crate::player::LOCAL_TOKEN) {
                return false;
            }
            if !p.tried_videos.contains(&cur) {
                p.tried_videos.push(cur);
            }
        }
        if let Some((s, v)) = crate::player::next_video(&p.servers, &p.tried_videos, &quality) {
            if p.position_ms > 0 {
                p.resume_ms = p.position_ms;
            }
            p.error = None;
            p.playing = false;
            p.buffering = false;
            p.loading = true;
            p.current = Some((s, v));
            let token = p.servers[s].videos[v].token.clone();
            self.cmds.push(AppCmd::ResolveVideo { token });
            return true;
        }
        if let Some(token) = p
            .servers
            .iter()
            .find(|s| {
                s.lazy
                    && s.videos.is_empty()
                    && !p.tried_hosters.contains(&s.token)
                    && !Self::crosses_sub_dub(&cur_server_name, &s.name)
            })
            .map(|s| s.token.clone())
        {
            if p.position_ms > 0 {
                p.resume_ms = p.position_ms;
            }
            p.tried_hosters.push(token.clone());
            p.current = None;
            p.error = None;
            p.playing = false;
            p.buffering = false;
            p.loading = true;
            self.cmds.push(AppCmd::LoadHoster { token });
            return true;
        }
        false
    }

    /// Kotlin's answer to `ResolveVideo`: start playing it.
    pub fn on_video_resolved(&mut self, json: &str, err: &str) {
        if let Some(token) = self.player.as_ref().and_then(|p| p.current_video()).map(|v| v.token.clone()) {
            if self.capture_browser_check(err, AppCmd::ResolveVideo { token }) { return; }
        }
        if !err.is_empty() && self.player.as_ref().is_some_and(|p| p.from_saved_links) {
            self.replace_saved_links();
            return;
        }
        if !err.is_empty() {
            if self.try_next_server_or_hoster() {
                return;
            }
            let Some(p) = self.player.as_mut() else { return };
            p.loading = false;
            p.error = Some(plain_module_error(err));
            p.osd_visible = true;
            p.buffering = false;
            return;
        }
        let Some(p) = self.player.as_mut() else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
            p.loading = false;
            p.error = Some("The server gave an unreadable video response".into());
            p.osd_visible = true;
            return;
        };
        let video = crate::player::parse_video(&v);
        // A version that was picked and then left for another: drop the stale answer without
        // clobbering the current video's loading or playing state.
        if !video.token.is_empty() && p.current_video().is_some_and(|c| c.token != video.token) {
            return;
        }
        p.loading = false;
        // An external extension resolved to a magnet: URI (`parse_video` rewrote it to a `tio|`
        // token with empty URL): hand it to the built-in Torrentio add-on to stream.
        if Self::is_addon_token(&video.token) && video.url.is_empty() {
            if let Some((si, vi)) = p.current {
                p.servers[si].videos[vi].token = video.token.clone();
            }
            p.loading = true;
            p.torrent_hash = ui_versions::token_hash(&video.token).map(str::to_string);
            p.torrent = None;
            p.torrent_line.clear();
            p.torrent_poll_at = 0;
            self.cmds.push(AppCmd::ResolveVideo { token: video.token });
            return;
        }
        self.start_video(video);
    }

    /// Plays a video that has its address: a resolved one, or a downloaded file.
    pub(crate) fn start_video(&mut self, video: crate::player::VideoOption) {
        if video.url.is_empty() {
            if self.try_next_server_or_hoster() {
                return;
            }
            let Some(p) = self.player.as_mut() else { return };
            p.loading = false;
            p.error = Some("The server gave no video address".into());
            p.osd_visible = true;
            return;
        }
        let Some(p) = self.player.as_mut() else { return };
        p.loading = false;
        let pos = p.servers.iter().enumerate().find_map(|(si, s)| {
            s.videos.iter().position(|x| x.token == video.token).map(|vi| (si, vi))
        });
        // The add-on names the file; the list keeps the row's own words (quality, size, sharers).
        let mut video = video;
        if Self::is_addon_token(&video.token)
            && let Some((si, vi)) = pos
        {
            let row = &p.servers[si].videos[vi];
            (video.title, video.detail, video.bytes, video.sharers) = (row.title.clone(), row.detail.clone(), row.bytes, row.sharers);
            // The marks of the row (language, sound, subtitles) are the list's, not the file's.
            (video.languages, video.audio_kind, video.sub_languages) = (row.languages.clone(), row.audio_kind.clone(), row.sub_languages.clone());
        }
        if let Some((si, vi)) = pos {
            p.servers[si].videos[vi] = video.clone();
            p.current = Some((si, vi));
        }
        p.error = None;
        p.buffering = true;
        p.started = true;
        let title = format!("{} · {}", p.manga.title, p.episode().name);
        // Subtitles: the setting decides whether a track starts on; English first.
        p.sub_track = if self.settings.player_subs_on { crate::player::default_sub_track(&video.subtitles, false) } else { None };
        p.sub_text = None;
        p.sub_gen += 1;
        // What the last file held is not what this one holds: its player will say.
        p.file_tracks.clear();
        (p.file_sub, p.file_audio, p.file_sub_decided, p.file_audio_decided) = (None, None, false, false);
        if let Some(t) = p.sub_track.and_then(|i| video.subtitles.get(i)) {
            self.cmds.push(AppCmd::FetchSubtitle { url: t.url.clone(), headers: video.headers.clone() });
        }
        // An add-on's address is good for this run of the add-on only: it is never kept.
        if !video.token.starts_with(crate::player::LOCAL_TOKEN)
            && !Self::is_addon_token(&video.token)
            && let Some(current) = p.current
        {
            let key = (p.manga.source_id, p.episode().url.clone());
            // A link reused from before keeps its age, so it is not trusted for ever.
            let saved_at = self
                .video_links
                .get(&key)
                .filter(|s| s.video.url == video.url)
                .map(|s| s.saved_at)
                .unwrap_or_else(std::time::Instant::now);
            let servers = p.servers.clone();
            if self.video_links.len() >= 64
                && let Some(oldest) = self.video_links.iter().min_by_key(|(_, s)| s.saved_at).map(|(k, _)| k.clone())
            {
                self.video_links.remove(&oldest);
            }
            self.video_links.insert(key, crate::player::SavedLinks { servers, current, video: video.clone(), saved_at });
        }
        let Some(p) = self.player.as_ref() else { return };
        let speed = p.speed;
        self.cmds.push(AppCmd::PlayVideo { url: video.url, headers: video.headers, resume_ms: p.resume_ms, title, audio: video.audio });
        if (speed - 1.0).abs() > 0.01 {
            self.cmds.push(AppCmd::SetPlayerSpeed { speed });
        }
    }

    /// Player engine reporting its clock and picture size. Returns `true` when visible player UI
    /// changed (play/buffer/size state, or seekbar/clip clock while controls or clip pill are shown).
    pub fn on_playback_state(&mut self, playing: bool, buffering: bool, pos_ms: i64, dur_ms: i64, w: i32, h: i32, db: &MangaDb) -> bool {
        let Some(p) = self.player.as_mut() else { return false };
        if !p.started {
            return false;
        }
        let prev_playing = p.playing;
        let prev_buffering = p.buffering;
        let prev_pos = p.position_ms;
        let prev_dur = p.duration_ms;
        let prev_size = (p.video_w, p.video_h);
        let osd_or_clip = p.osd_visible || p.clip_start_ms.is_some();
        let mut visual_change = prev_playing != playing || prev_buffering != buffering;
        p.playing = playing;
        // Numbers from an earlier stall are not today's: the next poll brings fresh ones.
        if p.buffering && !buffering && p.torrent.is_some() {
            p.torrent = None;
            p.torrent_line.clear();
            p.torrent_poll_at = 0;
            self.needs_redraw = true;
            visual_change = true;
        }
        let Some(p) = self.player.as_mut() else { return visual_change };
        p.buffering = buffering;
        if pos_ms >= 0 {
            p.position_ms = pos_ms;
            if osd_or_clip && (pos_ms / 500 != prev_pos / 500 || (pos_ms - prev_pos).abs() >= 500) {
                visual_change = true;
            }
        }
        if dur_ms > 0 {
            p.duration_ms = dur_ms;
            if osd_or_clip && dur_ms != prev_dur {
                visual_change = true;
            }
        }
        if w > 0 && h > 0 {
            p.video_w = w;
            p.video_h = h;
            if (w, h) != prev_size {
                visual_change = true;
            }
        }
        let idx = p.episode_idx.min(p.episodes.len().saturating_sub(1));
        let manga_id = p.manga.id;
        let ch_id = p.episodes.get(idx).map_or(0, |e| e.id);
        let is_private = p.manga.is_private;
        let incognito = self.settings.incognito_mode;
        self.usage_tracker.note_player_state(
            ui_player::wall_ms(),
            self.tz_offset_ms,
            playing,
            buffering,
            manga_id,
            ch_id,
            is_private,
            incognito,
            db,
        );
        self.player_progress(db, false);
        visual_change
    }

    /// The video engine's own short phrases, in words for the person.
    pub fn plain_playback_reason(msg: &str) -> String {
        match msg.trim().to_ascii_lowercase().as_str() {
            "loading failed" => "The video would not load".to_string(),
            "unrecognized file format" => "The video is in a format the player can't read".to_string(),
            _ => msg.to_string(),
        }
    }

    pub fn on_playback_error(&mut self, msg: &str) {
        let plain = Self::plain_playback_reason(msg);
        let msg = plain.as_str();
        // A mid-playback local HW decoder or pixel-conversion error (e.g. VideoToolbox session
        // invalidation after status-bar / Control Center pull) must never silently switch to a
        // different server/video; surface the error on the same episode so the user can retry.
        let low = msg.to_ascii_lowercase();
        let local_decode_err = low.contains("video decode") || low.contains("pixel format conversion");
        let already_playing = self.player.as_ref().is_some_and(|p| p.started && p.position_ms > 5_000);
        if !(local_decode_err && already_playing) {
            if self.player.as_ref().is_some_and(|p| p.from_saved_links) {
                self.replace_saved_links();
                return;
            }
            // Another version or compatible lazy hoster of this episode may play: try it before showing a failure.
            if self.try_next_server_or_hoster() {
                return;
            }
        }
        let Some(p) = self.player.as_mut() else { return };
        p.error = Some(plain_module_error(msg));
        p.playing = false;
        p.buffering = false;
        p.loading = false;
        // The card comes with the way back showing, not behind a tap.
        p.osd_visible = true;
    }

    /// Leaves the player, saving where it stopped, and stops playback.
    /// The window is closing: the page being read and the spot in the episode are kept.
    pub fn on_closing(&mut self, db: &MangaDb) {
        let now = ui_player::wall_ms();
        self.player_progress(db, true);
        if self.screen == Screen::Reader && self.reader.as_ref().is_some_and(|r| !r.pages.is_empty()) {
            self.save_reader_progress(now, db);
        }
        if self.screen == Screen::NovelReader {
            self.save_novel_progress(now, db);
        }
        if db.sync_pending_count() > 0 {
            self.maybe_auto_sync(db);
        }
        // Persist any in-flight manual library update checkpoint so an OS background kill/jetsam
        // resumes only the remaining unchecked titles instead of losing progress (skipped on
        // platforms without scheduled background auto-updates, such as iOS).
        if !self.desktop
            && !self.platform_lacks.contains(&crate::ui::Lacks::AutoUpdate)
            && let Some(sync) = self.lib_sync.as_ref()
            && self.auto_update.is_none()
            && !sync.retry
            && !sync.pending.is_empty()
        {
            let since = if self.settings.manual_sync_resume_ms > 0 && self.settings.manual_sync_resume_anime == sync.anime {
                self.settings.manual_sync_resume_ms
            } else if sync.started_ms > 0 {
                sync.started_ms
            } else {
                now.max(1)
            };
            if self.settings.manual_sync_resume_ms != since || self.settings.manual_sync_resume_anime != sync.anime {
                self.settings.manual_sync_resume_ms = since;
                self.settings.manual_sync_resume_anime = sync.anime;
                let _ = db.save_settings(&self.settings);
            }
        }
        self.on_usage_pause(now, db);
    }

    /// The chapter list's header buttons, left to right: hide repeats, unread only, sort.
    /// Their x and width in pixels; drawing and clicking both use this.
    pub fn detail_chip(&self, i: usize) -> (f32, f32) {
        let d = self.density;
        let widths = [DETAIL_CHIP_W[0] * d, DETAIL_CHIP_W[1] * d, DETAIL_CHIP_W[2] * d];
        let gap = 6.0 * d;
        let mut x = self.width - 14.0 * d;
        for j in (i..3).rev() {
            x -= widths[j];
            if j > i {
                x -= gap;
            }
        }
        (x, widths[i])
    }

    /// The words on those buttons.
    pub fn detail_chip_label(&self, i: usize) -> &'static str {
        let episodes = self.detail_unit_plural() == "episodes";
        match i {
            0 => "Hide repeats",
            1 if episodes => "Unwatched",
            1 => "Unread",
            _ if self.detail_chapters_asc => "Oldest first",
            _ => "Newest first",
        }
    }

    pub fn close_player(&mut self, db: &MangaDb) {
        self.close_jump_list();
        self.torrent_close();
        self.usage_tracker.pause_player(ui_player::wall_ms(), self.tz_offset_ms, db, true);
        self.player_progress(db, true);
        if self.converted_extensions { log::info!("video: progress saved before leaving player"); }
        if let Some(p) = self.player.take() {
            self.screen = p.return_to;
        }
        self.refresh_secure_screen();
        self.cmds.push(AppCmd::StopPlayer);
        self.cmds.push(AppCmd::PlayerScreen { on: false });
        self.refresh_after_watching(db);
        self.maybe_auto_sync(db);
    }
}
