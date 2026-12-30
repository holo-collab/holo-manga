//! Touch/fling state machine, scroll/frame stepping, pinch-zoom, and segmented-control scrubbing.

use super::*;

#[derive(Clone, Debug, Default)]
pub struct TouchTracker {
    pub active: bool,
    pub start_x: f32,
    pub start_y: f32,
    pub last_x: f32,
    pub last_y: f32,
    pub moved: bool,
    pub last_ms: u64,
    pub vel_x: f32,
    pub vel_y: f32,
    pub prev_fling_vel: f32,
    pub prev_h_fling_vel: f32,
    /// The finger's last 16 points (x, y, ms): a glide needs the finger to have really travelled
    /// along that axis over its last `LIFT_WINDOW_MS` (see `LIFT_TRAVEL_DP`).
    pub recent: [(f32, f32, u64); 16],
    pub recent_n: usize,
    pub last_tap_ms: u64,
    pub last_tap_x: f32,
    pub last_tap_y: f32,
    /// When the finger went down, and whether it has been held long enough to pick a row.
    pub down_ms: u64,
    pub long_fired: bool,
}

/// One frame of a list gliding after a flick: the speed falls by a share each moment, as on
/// Android, plus a little steady friction, so it comes to a clean stop instead of crawling a
/// pixel at a time for a second or two at the end.
pub fn glide_step(v: f32, dt: f32, density: f32) -> f32 {
    let decay = if v.abs() > 1600.0 * density { 1.45 } else { 1.85 };
    let slowed = v * (-decay * dt).exp();
    let friction = 280.0 * density * dt;
    if slowed.abs() <= friction { 0.0 } else { slowed - friction * slowed.signum() }
}

/// Crisp reading glide for Webtoon / Long-strip chapters: settles in ~0.65–0.80 s on normal
/// reading swipes (matching Android OverScroller / Mihon instead of drifting for 1.5 s), while
/// still coming to a smooth sub-pixel stop across 60/90/120 Hz and letting the GPU & LTPO sleep.
pub fn reader_glide_step(v: f32, dt: f32, density: f32) -> f32 {
    let decay = if v.abs() > 2200.0 * density { 2.6 } else { 3.4 };
    let slowed = v * (-decay * dt).exp();
    let friction = 420.0 * density * dt;
    if slowed.abs() <= friction { 0.0 } else { slowed - friction * slowed.signum() }
}

/// The iPhone glides as far as every other platform: a flick must carry the list the same
/// distance on both phones.
pub(crate) fn glide_distance(v: f32, dt: f32) -> f32 {
    v * dt
}


/// The speed a list glides at after a finger lifts. `vel` is the finger's speed at the lift and
/// `prev` the glide it put its finger down on. Below Android's usual minimum fling speed (50 dp/s)
/// the lift adds nothing, and leaves the list still if a glide had been running. Only a real flick
/// (over `CARRY_MIN_DP`) adds 70% of the old glide, and only when the old glide was fast too and
/// both point the same way. A gentle drag after catching a glide never relaunches it.
pub(crate) fn fling_after(vel: f32, prev: f32, density: f32) -> f32 {
    // UIKit's lift velocity has no Android-style boost or accumulated flick carry.
    #[cfg(target_os = "ios")]
    {
        let _ = prev;
        if vel.abs() < MIN_FLING_DP * density { 0.0 } else { vel.clamp(-28000.0, 28000.0) }
    }
    #[cfg(not(target_os = "ios"))]
    {
        let mut v = vel * 1.15;
        if v.abs() < MIN_FLING_DP * density {
            return 0.0;
        }
        let real_flick = CARRY_MIN_DP * density;
        if v.abs() > real_flick && prev.abs() > real_flick && v * prev > 0.0 {
            v += prev * 0.70;
        }
        v.clamp(-28000.0, 28000.0)
    }
}

/// A lift must be at least this fast (dp/s) to carry the old glide's momentum.
pub const CARRY_MIN_DP: f32 = 100.0;
/// Android's usual minimum fling speed (dp/s).
pub const MIN_FLING_DP: f32 = 50.0;
/// The finger must have travelled this far (dp) over its last `LIFT_WINDOW_MS` for the lift to glide.
pub const LIFT_TRAVEL_DP: f32 = 6.0;
/// The window the lift looks back over: at least 60 ms of recent points, 100 ms at most.
pub const LIFT_WINDOW_MS: u64 = 100;

impl TouchTracker {
    pub(crate) fn push_recent(&mut self, x: f32, y: f32, ms: u64) {
        let n = self.recent_n.min(16);
        if n == 16 {
            self.recent.copy_within(1.., 0);
            self.recent[15] = (x, y, ms);
        } else {
            self.recent[n] = (x, y, ms);
            self.recent_n = n + 1;
        }
    }

    /// How far the finger went vertically from its oldest point within the last `window_ms`, to its latest.
    pub(crate) fn travel_in_window(&self, window_ms: u64) -> f32 {
        let n = self.recent_n.min(16);
        if n == 0 {
            return 0.0;
        }
        let (_, ly, lms) = self.recent[n - 1];
        let first = self.recent[..n].iter().find(|(_, _, ms)| lms.saturating_sub(*ms) <= window_ms).copied().unwrap_or(self.recent[n - 1]);
        (ly - first.1).abs()
    }

    /// How far the finger went horizontally from its oldest point within the last `window_ms`, to its latest.
    pub(crate) fn travel_x_in_window(&self, window_ms: u64) -> f32 {
        let n = self.recent_n.min(16);
        if n == 0 {
            return 0.0;
        }
        let (lx, _, lms) = self.recent[n - 1];
        let first = self.recent[..n].iter().find(|(_, _, ms)| lms.saturating_sub(*ms) <= window_ms).copied().unwrap_or(self.recent[n - 1]);
        (lx - first.0).abs()
    }
}

impl AppState {
    /// Where the activity indicators are (seconds on their own clock).
    pub fn spin_phase(&self) -> f32 {
        self.spin_t
    }

    /// When the host should next wake for an indicator, toast expiry, or a reader request deadline.
    /// Reader retries and toast dismissal also wake while the screen has no activity indicator,
    /// avoiding 120 Hz busy redraws while a static toast sits on screen.
    pub fn indicator_wake_ms(&self) -> Option<u64> {
        let pages = self.reader.as_ref().and_then(|r| {
            let next_times = r.next_chapter.as_ref().into_iter().flat_map(|n| {
                n.page_pending
                    .values()
                    .map(|at| at.saturating_add(PAGE_REQUEST_TIMEOUT_MS))
                    .chain(n.page_retry_at.values().copied())
                    .chain(n.page_reload_after.values().copied())
                    .chain(n.page_list_since.filter(|_| n.loading).map(|at| at.saturating_add(PAGE_REQUEST_TIMEOUT_MS)))
            });
            r.page_pending.values().map(|at| at.saturating_add(PAGE_REQUEST_TIMEOUT_MS))
                .chain(r.page_retry_at.values().copied())
                .chain(r.page_reload_after.values().copied())
                .chain(r.page_list_since.filter(|_| r.loading_pages).map(|at| at.saturating_add(PAGE_REQUEST_TIMEOUT_MS)))
                .chain(next_times)
                .min()
        });
        let spin = (self.indicator_drawn && !self.needs_scroll_frame())
            .then_some(self.spin_next_ms.unwrap_or(0));
        let bulk = self.bulk_search_wake_ms();
        let base = if self.clock_ms > 0 { self.clock_ms } else { crate::time::now_ms_u64() };
        let toast = self.toast_until.and_then(|until| {
            if self.needs_scroll_frame() {
                return None;
            }
            let now = Instant::now();
            let rem_ms = until.saturating_duration_since(now).as_millis() as u64;
            Some(base.saturating_add(rem_ms.max(1)))
        });
        let repo_arm = self.repo_remove_armed.map(|(_, until)| until.saturating_add(1));
        let hover_tip = self.hover_tip_wake_ms(base);
        let ble = self.ble_nearby.is_some().then(|| base.saturating_add(150));
        spin.into_iter()
            .chain(pages)
            .chain(bulk)
            .chain(toast)
            .chain(repo_arm)
            .chain(hover_tip)
            .chain(ble)
            .min()
    }

    /// Turns a shown indicator by one whole step when its time has come and nothing else moves;
    /// true when it moved (draw the page again). Also expires timed toasts cleanly on their
    /// deadline so hosts can stay at 0 FPS while a toast rests on screen.
    pub fn tick_indicator(&mut self, now_ms: u64) -> bool {
        if self.screen == Screen::Main(MainTab::Browse) && self.browse_subtab == BrowseSubTab::Extensions {
            self.refresh_repo_lists(Self::repo_now(), false);
        }
        if self.check_writes_elsewhere {
            self.clock_ms = now_ms;
            self.flush_dirty_updates();
        }
        let mut changed = self.reader_page_watch(now_ms);
        changed |= self.bulk_search_watch(now_ms);
        if let Some((_, until)) = self.repo_remove_armed {
            if now_ms > until {
                self.repo_remove_armed = None;
                changed = true;
            }
        }
        if self.hover_tip(now_ms).is_some() && self.hover_tip_pending(now_ms) {
            changed = true;
        }
        if let Some(until) = self.toast_until {
            if Instant::now() >= until {
                self.toast_until = None;
                changed = true;
            }
        }
        if changed {
            return true;
        }
        if !self.indicator_drawn || self.needs_scroll_frame() {
            // Nothing shown, or a glide steps it with every frame.
            self.spin_next_ms = None;
            return false;
        }
        let speed = if self.reduced_motion() { 0.25 } else { 1.0 };
        let every_ms = (INDICATOR_STEP_S / speed * 1000.0).round() as u64;
        match self.spin_next_ms {
            Some(at) if now_ms >= at => {
                self.spin_t = (self.spin_t + INDICATOR_STEP_S) % 600.0;
                self.spin_next_ms = Some(now_ms + every_ms);
                true
            }
            Some(_) => false,
            None => {
                self.spin_next_ms = Some(now_ms + every_ms);
                false
            }
        }
    }

    pub fn needs_scroll_frame(&self) -> bool {
        // A page that asked to be drawn again at once (a measured layout, a timed note) and the
        // version pick easing to its height. A shown indicator alone does not count: it turns by
        // whole steps (`tick_indicator`), and a frame every refresh only for it kept a phone
        // drawing the whole page 120 times a second for as long as a library check ran.
        if self.spinner_drawn
            || self.pick_h.is_some()
            || self.big_moving()
            || self.offline_qr.as_ref().is_some_and(|q| !q.paused)
            || self.offline_qr_restore.as_ref().is_some_and(|s| matches!(s.phase, OfflineQrRestorePhase::Restoring { .. }))
        {
            return true;
        }
        if let Some(r) = self.reader.as_ref() {
            if r.mode == ReaderMode::Webtoon && (r.strip_vel.abs() > 12.0 || r.should_promote_webtoon_next()) {
                return true;
            }
            if !self.touch.active && r.page_drag_x.abs() > 0.8 {
                return true;
            }
        }
        if self.screen == Screen::NovelReader {
            if let Some(nr) = self.novel_reader.as_ref() {
                if !self.novel_paged() && (nr.scroll_vel.abs() > 12.0 || (!self.touch.active && nr.pull_next > 0.5)) {
                    return true;
                }
                if !self.touch.active && nr.page_drag_x.abs() > 0.8 {
                    return true;
                }
            }
        }
        self.jump_vel.abs() > 12.0
            || self.lib_spring.is_some()
            || self.fling_vel.abs() > 12.0
            || self.title_left_fling.abs() > 12.0
            || (matches!(self.screen, Screen::GlobalSearch | Screen::MigrateSearch)
                && self.search_row_fling.is_some_and(|(_, v)| v.abs() > 12.0))
            || (self.cat_strip_slides() && self.cat_scroll_vel.abs() > 12.0)
            || self.title_info_modal.as_ref().is_some_and(|m| {
                m.scroll_vel.abs() > 12.0
                    || m.score_vel.abs() > 12.0
                    || m.char_vel.abs() > 12.0
                    || m.rel_vel.abs() > 12.0
                    || m.rec_vel.abs() > 12.0
            })
            || self.sheet_drag_animating()
            || self.motion.moving()
            || self.motion_goals_pending()
            || self.glass_press_goal() != self.motion.press[0].to
    }

    /// Where the press light should be heading: lit while the pointer is held on a small piece of
    /// glass (Modern only).
    pub(super) fn glass_press_goal(&self) -> f32 {
        if self.animate_ui() && self.touch.active && !self.touch.moved && self.press_over.is_some() { 1.0 } else { 0.0 }
    }

    /// Aims the press springs: the glass lights at once and grows 2.7% (a button) or 1% (a bar);
    /// reduced motion and the reader or player keep the light but not the growth.
    pub(super) fn aim_press(&mut self) {
        if !self.animate_ui() {
            self.motion.press[0].x = 0.0;
            self.motion.press[0].to = 0.0;
            self.motion.press[0].v = 0.0;
            self.motion.scale[0].x = 1.0;
            self.motion.scale[0].to = 1.0;
            self.motion.scale[0].v = 0.0;
            return;
        }
        let on = self.glass_press_goal();
        let grow = match self.press_over {
            Some(true) => 0.01,
            _ => 0.027,
        } * self.pointer_calm();
        let still = self.motion.reduced || matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player) || self.on_glass_tab_bar(self.touch.start_x, self.touch.start_y);
        self.motion.press[0].go(on);
        self.motion.scale[0].go(if on > 0.5 && !still { 1.0 + grow } else { 1.0 });
    }

    pub fn step_scroll(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.001, 0.033);
        self.last_frame = now;
        self.step_scroll_by(dt);
    }

    /// One step for a frame the display stamped `frame_ns` (Android's vsync time): the time step is
    /// the difference between consecutive frame times, not the wall clock at this moment.
    pub fn step_frame(&mut self, frame_ns: i64) {
        let dt = self.frame_clock.dt_from_frame_time(frame_ns);
        self.last_frame = Instant::now();
        self.step_scroll_by(dt);
    }

    /// One step where only the wall clock (`now_ns`) is known: whole refresh periods, phase-locked.
    pub fn step_scroll_locked(&mut self, now_ns: i64) {
        let dt = self.frame_clock.dt_from_wall(now_ns);
        self.last_frame = Instant::now();
        self.step_scroll_by(dt);
    }

    /// One step of every glide and spring for `dt` seconds (the host passes the time since the
    /// last frame; tests pass a fixed one).
    pub fn step_scroll_by(&mut self, dt: f32) {
        self.big_step(dt);
        self.step_offline_qr(dt);
        // The indicators turn by the display's own steps; Reduce motion slows them to a quarter.
        self.spin_t = (self.spin_t + dt * if self.reduced_motion() { 0.25 } else { 1.0 }) % 600.0;
        self.aim_press();
        self.aim_motion();
        self.step_jump(dt);
        self.motion.step(dt);
        self.drop_settled_ghost();
        self.drop_settled_pop();
        self.step_pull_spring(dt);
        self.step_sheet_drag(dt);
        if self.screen == Screen::NovelReader {
            let paged = self.novel_paged();
            if let Some(nr) = self.novel_reader.as_mut() {
                if !self.touch.active && nr.page_drag_x.abs() > 0.8 {
                    nr.page_drag_x *= (-18.0 * dt).exp();
                    if nr.page_drag_x.abs() <= 0.8 {
                        nr.page_drag_x = 0.0;
                    }
                }
                if !paged && nr.scroll_vel.abs() > 14.0 && !self.touch.active {
                    nr.scroll_y = (nr.scroll_y - glide_distance(nr.scroll_vel, dt)).clamp(0.0, nr.max_scroll.max(0.0));
                    nr.scroll_vel = reader_glide_step(nr.scroll_vel, dt, self.density);
                    nr.progress_dirty = true;
                    if nr.scroll_y <= 0.0 || nr.scroll_y >= nr.max_scroll {
                        nr.scroll_vel = 0.0;
                    }
                } else if !self.touch.active {
                    nr.scroll_vel = 0.0;
                }
                if !paged && !self.touch.active && nr.pull_next > 0.5 {
                    nr.pull_next *= (-18.0 * dt).exp();
                    if nr.pull_next <= 0.5 {
                        nr.pull_next = 0.0;
                    }
                }
            }
            if !paged {
                self.maybe_prefetch_next_novel_chapter();
            }
            return;
        }
        if let Some(r) = self.reader.as_mut() {
            if !self.touch.active && r.page_drag_x.abs() > 0.8 {
                r.page_drag_x *= (-18.0 * dt).exp();
                if r.page_drag_x.abs() <= 0.8 {
                    r.page_drag_x = 0.0;
                }
            }
            if r.mode == ReaderMode::Webtoon && r.strip_vel.abs() > 14.0 && !self.touch.active {
                r.strip_scroll = (r.strip_scroll - glide_distance(r.strip_vel, dt)).clamp(0.0, r.strip_max_scroll.max(0.0));
                r.strip_vel = reader_glide_step(r.strip_vel, dt, self.density);
                if r.strip_scroll <= 0.0 || r.strip_scroll >= r.strip_max_scroll {
                    r.strip_vel = 0.0;
                }
            } else if !self.touch.active {
                r.strip_vel = 0.0;
            }
            if !self.touch.active {
                r.strip_pull_top = 0.0;
            }
            let _ = self.maybe_promote_webtoon_next_chapter();
            return;
        }
        if let Some(tm) = self.title_info_modal.as_mut() {
            if tm.scroll_vel.abs() > 14.0 && !self.touch.active {
                tm.scroll_y = (tm.scroll_y - glide_distance(tm.scroll_vel, dt)).clamp(0.0, tm.max_scroll.max(0.0));
                tm.scroll_vel = glide_step(tm.scroll_vel, dt, self.density);
                if tm.scroll_y <= 0.0 || tm.scroll_y >= tm.max_scroll {
                    tm.scroll_vel = 0.0;
                }
            } else if !self.touch.active {
                tm.scroll_vel = 0.0;
            }
        }
        self.step_title_info_carousels(dt);
        self.step_search_row_fling(dt);
        self.step_cat_strip_fling(dt);
        if self.title_left_fling.abs() > 14.0 && !self.touch.active {
            self.scroll_title_left(glide_distance(self.title_left_fling, dt));
            self.title_left_fling = glide_step(self.title_left_fling, dt, self.density);
            let (now, max) = (self.title_left_scroll(), self.title_left_max());
            if now <= 0.0 || now >= max {
                self.title_left_fling = 0.0;
            }
        } else if !self.touch.active {
            self.title_left_fling = 0.0;
        }
        if self.fling_vel.abs() > 14.0 && !self.touch.active {
            self.scroll_y = (self.scroll_y - glide_distance(self.fling_vel, dt)).clamp(0.0, self.max_scroll.max(0.0));
            self.track_bar_scroll();
            self.discover_maybe_load_more();
            self.fling_vel = glide_step(self.fling_vel, dt, self.density);
            if self.scroll_y <= 0.0 || self.scroll_y >= self.max_scroll {
                self.fling_vel = 0.0;
            }
        } else if !self.touch.active {
            self.fling_vel = 0.0;
        }
    }

    fn reader_pan_bounds(&self) -> (f32, f32, f32) {
        let Some(r) = self.reader.as_ref() else {
            return (0.0, 0.0, 0.0);
        };
        if r.zoom <= 1.01 {
            return (0.0, 0.0, 0.0);
        }
        let w = self.width;
        let h = self.height;
        if r.mode == ReaderMode::Webtoon {
            return (-w * (r.zoom - 1.0) * 0.5, w * (r.zoom - 1.0) * 0.5, 0.0);
        }
        if self.is_dual_page_active() {
            let half_w = w * 0.5;
            let i0 = r.current_page;
            let i1 = i0 + 1;
            let is_rtl = r.mode.reads_rtl();
            let next_is_wide = r
                .page_sizes
                .get(&i1)
                .is_some_and(|&(pw, ph)| pw as f32 > ph.max(1) as f32 * 1.15);
            let slot_size = |idx: usize| -> Option<(f32, f32)> {
                if idx >= r.pages.len() || (idx == i1 && next_is_wide) {
                    return None;
                }
                let (pw, ph) = r
                    .page_sizes
                    .get(&idx)
                    .copied()
                    .unwrap_or((half_w.max(1.0) as u32, h.max(1.0) as u32));
                let scale = (half_w / pw.max(1) as f32).min(h / ph.max(1) as f32) * r.zoom;
                Some((pw as f32 * scale, ph as f32 * scale))
            };
            let (left_idx, right_idx) = if is_rtl { (i1, i0) } else { (i0, i1) };
            let left_sz = slot_size(left_idx);
            let right_sz = slot_size(right_idx);
            let max_px = match (left_sz, right_sz) {
                (Some((dw_l, _)), _) => (dw_l - half_w).max(0.0),
                (None, Some(_)) => half_w * 0.5,
                (None, None) => w * (r.zoom - 1.0) * 0.5,
            };
            let min_px = match (left_sz, right_sz) {
                (_, Some((dw_r, _))) => -(dw_r - half_w).max(0.0),
                (Some(_), None) => -half_w * 0.5,
                (None, None) => -w * (r.zoom - 1.0) * 0.5,
            };
            let max_dh = left_sz
                .map(|(_, dh)| dh)
                .unwrap_or(0.0)
                .max(right_sz.map(|(_, dh)| dh).unwrap_or(0.0));
            let max_py = ((max_dh - h) * 0.5).max(0.0);
            (min_px.min(max_px), max_px.max(min_px), max_py)
        } else {
            let (pw, ph) = r
                .page_sizes
                .get(&r.current_page)
                .copied()
                .unwrap_or((w.max(1.0) as u32, h.max(1.0) as u32));
            let scale = (w / pw.max(1) as f32).min(h / ph.max(1) as f32) * r.zoom;
            let dw = pw as f32 * scale;
            let dh = ph as f32 * scale;
            let max_px = ((dw - w) * 0.5).max(0.0);
            let max_py = ((dh - h) * 0.5).max(0.0);
            (-max_px, max_px, max_py)
        }
    }

    pub(super) fn clamp_reader_pan(&mut self) {
        let (min_px, max_px, max_py) = self.reader_pan_bounds();
        if let Some(r) = self.reader.as_mut() {
            if r.zoom <= 1.01 {
                r.pan_x = 0.0;
                r.pan_y = 0.0;
            } else {
                r.pan_x = r.pan_x.clamp(min_px, max_px);
                r.pan_y = r.pan_y.clamp(-max_py, max_py);
            }
        }
    }

    pub fn on_pinch(&mut self, phase: i32, scale: f32, fx: f32, fy: f32) {
        let cx = self.width * 0.5;
        let cy = self.height * 0.5;
        let Some(r) = self.reader.as_mut() else { return };
        if phase == 0 {
            self.pinching = true;
            self.pinch_base_zoom = r.zoom;
        } else if phase == 1 && self.pinching {
            let factor = if scale.is_finite() { scale.clamp(0.5, 2.0) } else { 1.0 };
            let old = r.zoom.max(0.01);
            let new = (old * factor).clamp(1.0, 4.0);
            let ratio = new / old;
            r.pan_x = (fx - cx) * (1.0 - ratio) + r.pan_x * ratio;
            r.pan_y = (fy - cy) * (1.0 - ratio) + r.pan_y * ratio;
            r.zoom = new;
            self.clamp_reader_pan();
        } else if phase == 2 {
            self.pinching = false;
            if r.zoom <= 1.03 {
                r.zoom = 1.0;
                r.pan_x = 0.0;
                r.pan_y = 0.0;
            } else {
                self.clamp_reader_pan();
            }
        }
    }

    pub fn on_touch_up_with_vel(&mut self, x: f32, y: f32, vx: f32, vy: f32, now_ms: u64, db: &MangaDb) {
        // The platform's reading remembers the last 100 ms or more, so just after a turn it can
        // still point the old way. The finger's own latest speed wins when they disagree.
        if vx.is_finite() && !(vx.signum() != self.touch.vel_x.signum() && self.touch.vel_x.abs() > 60.0) {
            self.touch.vel_x = vx;
        }
        if vy.is_finite() && !(vy.signum() != self.touch.vel_y.signum() && self.touch.vel_y.abs() > 60.0) {
            self.touch.vel_y = vy;
        }
        self.on_touch(2, x, y, now_ms, db);
    }

    pub fn on_touch(&mut self, kind: i32, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
        if self.big_owns_input() && self.big_touch(kind, x, y, now_ms, db) {
            return;
        }
        // The app's question box keeps every touch to itself.
        if self.phone_prompt.is_some() {
            self.prompt_touch(kind, x, y, db);
            return;
        }
        if self.reader_crop.is_some() {
            self.reader_crop_touch(kind, x, y);
            return;
        }
        // A touch the system took away (Back from the side, Home from the bottom) ends with
        // nothing done, wherever it was.
        if kind == 3 {
            self.cancel_touch();
            if self.screen == Screen::Player {
                self.player_touch(3, x, y, now_ms, db);
            }
            return;
        }
        // Once a touch ends the visible page may have moved: covers that had no room get another go.
        // Never clear `unplaced_covers` on 120 Hz TouchMove events (would spam disk decodes while dragging).
        if kind == 2 {
            self.cover_room_changed();
        }
        // A page beside the desktop's sidebar: presses on the sidebar pick a tab, and the
        // page gets its own positions, as it was drawn shifted right.
        self.fit_frame();
        let side = self.side_frame();
        if side > 0.0 {
            if kind == 0 {
                self.side_press = self.point_in_side_strip(x, y);
                self.nav_drag_active = self.side_press && self.can_scrub_glass_rail(x, y);
                self.nav_drag_scrubbed = false;
                self.nav_drag_place = None;
                if self.nav_drag_active {
                    self.last_frame = Instant::now();
                    self.touch.start_x = x;
                    self.touch.start_y = y;
                    self.touch.moved = false;
                }
            }
            if self.side_press && self.pick_open() {
                // The pick over the page owns every press: one on the sidebar only closes it.
                if kind == 2 {
                    self.side_press = false;
                    self.nav_drag_active = false;
                    self.nav_drag_scrubbed = false;
                    self.nav_drag_place = None;
                    self.dismiss_jump_list(db);
                }
                return;
            }
            if self.side_press {
                if kind == 1 && self.nav_drag_active {
                    let slop = 10.0 * self.density;
                    if self.nav_drag_scrubbed || (y - self.touch.start_y).abs() > slop * 0.6 {
                        self.nav_drag_scrubbed = true;
                        self.touch.moved = true;
                        let (first_cy, step) = if self.rail_on() {
                            let r0 = self.rail_tab_rect(0);
                            (r0.y + r0.h * 0.5, r0.h)
                        } else {
                            let r0 = self.side_row(0);
                            let (_, item) = self.sidebar_layout();
                            (r0.y + r0.h * 0.5, item)
                        };
                        self.nav_drag_place = Some(Self::scrub_place_along(y, first_cy, step, (MainTab::ALL.len() - 1) as f32, 0.12));
                        self.last_frame = Instant::now();
                    }
                } else if kind == 2 {
                    self.side_press = false;
                    let was_scrub = std::mem::take(&mut self.nav_drag_scrubbed);
                    self.nav_drag_active = false;
                    self.nav_drag_place = None;
                    if was_scrub {
                        let (top_y, step) = if self.rail_on() {
                            let r0 = self.rail_tab_rect(0);
                            (r0.y, r0.h)
                        } else {
                            self.sidebar_layout()
                        };
                        let idx = (((y - top_y) / step.max(1.0)).floor().max(0.0) as usize).min(MainTab::ALL.len() - 1);
                        let tab = MainTab::ALL[idx];
                        if self.tab_owner() != Some(tab) {
                            self.switch_main_tab(tab, db);
                            self.fit_frame();
                        }
                        return;
                    }
                    let (start, item) = self.sidebar_layout();
                    // The opened phone's rail has its own tab places.
                    let rail_tab = self.rail_on().then(|| self.rail_tab_at(x, y)).flatten();
                    // Modern's rows are capsules inset in the column: the margin round them is not a tab.
                    let row = if y >= start { ((y - start) / item) as usize } else { usize::MAX };
                    let on_panel = !self.modern() || (row < MainTab::ALL.len() && self.side_row(row).contains(x, y));
                    let tab = if self.rail_on() { rail_tab } else if on_panel && y >= start { MainTab::ALL.get(row).copied() } else { None };
                    if let Some(tab) = tab {
                        self.switch_main_tab(tab, db);
                        self.fit_frame();
                    } else if self.lib_sheet_open {
                        // A touch outside the panel only closes it, the sidebar's blank part too.
                        self.lib_sheet_open = false;
                    }
                }
                return;
            }
        }
        let x = x - self.frame_shift();
        if kind == 0 && self.sheet_drag.dismissing {
            self.finish_sheet_dismiss_no_db();
        }
        if self.toast_touch(kind, x, y, db) {
            return;
        }
        match kind {
            0 => self.pressed = self.press_target(x, y),
            2 => self.pressed = None,
            _ => {}
        }
        // The chapter list keeps every touch to itself while it is open.
        if self.jump_open && self.jump_touch(kind, x, y, now_ms, db) {
            return;
        }
        if self.screen == Screen::Player {
            // The browser-check card covers the video and its controls: its buttons get the taps.
            if self.browser_check_layout().is_some() {
                if kind == 2 {
                    self.handle_tap(x, y, now_ms, db);
                }
                return;
            }
            self.player_touch(kind, x, y, now_ms, db);
            return;
        }
        let slop = 10.0 * self.density;
        match kind {
            0 => {
                self.last_frame = Instant::now();
                self.touch.active = true;
                self.pull_dist = 0.0;
                self.lib_pull = 0.0;
                self.stop_pull_spring();
                self.lib_pull_armed = self.scroll_y <= 0.0;
                if let Some(r) = self.reader.as_mut() {
                    r.strip_anchor = None;
                    r.strip_pull_top = 0.0;
                }
                self.touch.start_x = x;
                self.touch.start_y = y;
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.recent_n = 0;
                self.touch.push_recent(x, y, now_ms);
                self.touch.prev_h_fling_vel = 0.0;
                self.touch.moved = false;
                self.touch.last_ms = now_ms;
                self.touch.down_ms = now_ms;
                self.touch.long_fired = false;
                self.edge_down = self.in_gesture_strip(x + self.frame_shift());
                self.cat_drag_start = self.cat_strip_hit(x, y).then_some(self.cat_scroll);
                self.cat_gesture = None;
                self.nav_drag_active = self.can_scrub_glass_nav(x, y);
                self.nav_drag_scrubbed = false;
                self.nav_drag_place = None;
                self.seg_drag_kind = if self.nav_drag_active { None } else { self.hit_scrub_seg(x, y) };
                self.seg_drag_active = self.seg_drag_kind.is_some();
                self.seg_drag_scrubbed = false;
                self.seg_drag_place = None;
                self.mini_bar_press = !self.nav_drag_active
                    && !self.seg_drag_active
                    && self.bar_is_mini()
                    && !self.modal_open()
                    && !self.jump_open
                    && self.mini_bar_hit_rect().contains(x, y);
                if self.nav_drag_active || self.seg_drag_active || self.mini_bar_press {
                    self.cat_drag_start = None;
                    self.media_swipe_start = false;
                    self.search_row_drag = None;
                    self.lib_pull_armed = false;
                } else {
                    self.media_swipe_start = self.media_swipe_allowed(x, y);
                    self.search_row_drag = self.search_row_at(y).map(|id| (id, self.search_row_offset(id)));
                }
                if let Some((sid, _)) = self.search_row_drag {
                    if let Some((fid, v)) = self.search_row_fling.take() {
                        if fid == sid {
                            self.touch.prev_h_fling_vel = v;
                        }
                    }
                } else {
                    self.search_row_fling = None;
                }
                if self.cat_drag_start.is_some() {
                    self.touch.prev_h_fling_vel = self.cat_scroll_vel;
                }
                self.cat_scroll_vel = 0.0;
                if self.title_info_modal.is_some() {
                    let in_body = self.title_info_frame().is_some_and(|f| f.body.contains(x, y));
                    let hit = self.title_info_carousel_at(x, y);
                    if let Some(tm) = self.title_info_modal.as_mut() {
                        tm.carousel_drag = hit;
                        self.touch.prev_fling_vel = if in_body { tm.scroll_vel } else { 0.0 };
                        self.touch.prev_h_fling_vel = match hit {
                            1 => tm.char_vel,
                            2 => tm.rel_vel,
                            3 => tm.rec_vel,
                            4 => tm.score_vel,
                            _ => 0.0,
                        };
                        tm.scroll_vel = 0.0;
                        tm.score_vel = 0.0;
                        tm.char_vel = 0.0;
                        tm.rel_vel = 0.0;
                        tm.rec_vel = 0.0;
                    }
                }
                if !self.seg_drag_active && !self.nav_drag_active {
                    self.sheet_drag_begin(x, y);
                }
                self.media_swipe = None;
                self.search_row_sideways = None;
                self.touch.vel_x = 0.0;
                self.touch.vel_y = 0.0;
                // Preserve running momentum for rapid consecutive flicks in the same direction (like Android RecyclerView/Mihon!)
                if self.title_info_modal.is_none() {
                    self.touch.prev_fling_vel = if self.screen == Screen::Reader {
                        self.reader.as_ref().map(|r| r.strip_vel).unwrap_or(0.0)
                    } else if self.screen == Screen::NovelReader {
                        self.novel_reader.as_ref().map(|n| n.scroll_vel).unwrap_or(0.0)
                    } else {
                        self.fling_vel
                    };
                }
                self.fling_vel = 0.0;
                // A finger on the wide title page's left pane scrolls that pane, and stops its glide.
                self.left_gesture = self.in_title_left_pane(x);
                if self.left_gesture {
                    self.touch.prev_fling_vel = self.title_left_fling;
                }
                self.title_left_fling = 0.0;
                if let Some(r) = self.reader.as_mut() {
                    r.strip_vel = 0.0;
                    r.page_drag_x = 0.0;
                }
                if self.screen == Screen::NovelReader {
                    let bot_track = self.novel_hud_bot().track;
                    let start_scrub = self.novel_reader.as_ref().is_some_and(|n| {
                        n.hud_visible && !n.sheet_open && !n.chapters_open && bot_track.contains(x, y)
                    });
                    if let Some(nr) = self.novel_reader.as_mut() {
                        nr.scroll_vel = 0.0;
                        nr.page_drag_x = 0.0;
                        if start_scrub {
                            nr.scrubbing = true;
                        }
                    }
                    if start_scrub {
                        let frac = ((x - bot_track.x) / bot_track.w.max(1.0)).clamp(0.0, 1.0);
                        self.novel_scrub_to(frac, now_ms as i64, db);
                    }
                }
                // A finger on the page bar starts scrubbing through the chapter.
                if let Some(p) = self.reader_bar_page_at(x, y).filter(|_| !self.reader_sheet_open) {
                    self.scrubbing = true;
                    self.scrub_from = self.reader.as_ref().map(|r| r.current_page);
                    self.scrub_to(p);
                }
            }
            1 if self.scrubbing => {
                if let Some(p) = self.reader_bar_page_at_x(x) {
                    self.scrub_to(p);
                }
            }
            1 if self.seg_drag_active => {
                if !self.touch.active || self.pinching {
                    return;
                }
                if (x - self.touch.start_x).hypot(y - self.touch.start_y) > slop {
                    self.touch.moved = true;
                    self.pressed = None;
                }
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.last_ms = now_ms;
                self.last_frame = Instant::now();
                if self.touch.moved || (x - self.touch.start_x).abs() > slop * 0.5 {
                    self.seg_drag_scrubbed = true;
                    if let Some(kind) = self.seg_drag_kind {
                        self.seg_drag_place = self.scrub_seg_place(kind, x);
                    }
                }
            }
            1 if self.mini_bar_press => {
                if !self.touch.active || self.pinching {
                    return;
                }
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.last_ms = now_ms;
                self.last_frame = Instant::now();
            }
            1 if self.title_menu == Some(TitleMenu::Search) && self.touch.active && (x - self.touch.start_x).hypot(y - self.touch.start_y) > slop => {
                // Scrolling puts the little list away (the finger's lift after it is no tap).
                self.close_title_menu();
                self.touch.moved = true;
            }
            // Whatever is open over the page keeps the drag: nothing under it scrolls, and the
            // lift after it is no tap (a computer's wheel is such a drag).
            1 if self.modal_open() => {
                if !self.touch.active {
                    return;
                }
                let dx = x - self.touch.last_x;
                let dy = y - self.touch.last_y;
                if (x - self.touch.start_x).hypot(y - self.touch.start_y) > slop {
                    self.touch.moved = true;
                    self.pressed = None;
                }
                let dt = ((now_ms.saturating_sub(self.touch.last_ms)) as f32 / 1000.0).max(0.004);
                self.touch.vel_x = self.touch.vel_x * 0.45 + (dx / dt) * 0.55;
                self.touch.vel_y = self.touch.vel_y * 0.45 + (dy / dt) * 0.55;
                self.touch.push_recent(x, y, now_ms);
                // Interactive swipe-down-to-dismiss on any phone bottom sheet with a grabber handle.
                let sheet_consumed = self.touch.moved && self.sheet_drag_move(self.touch.start_x, self.touch.start_y, x, y, dy);
                if !sheet_consumed && self.touch.moved {
                    // A list too long for its place follows the finger inside its box.
                    if self.choice_menu.is_some() {
                        self.choice_scroll_by(-dy);
                    } else if self.title_info_modal.is_some() {
                        // On-demand Title Info modal: horizontal drag on carousels, vertical drag scrolls body with 120Hz fling.
                        self.title_info_drag(x, y, dx, dy);
                    } else if self.tracking_panel().is_some() {
                        // A long tracking sheet follows the finger.
                        self.tracking_scroll_by(-dy);
                    } else if self.reader_sheet_open && self.screen == Screen::Reader {
                        // A short screen's reader settings sheet follows the finger.
                        self.reader_sheet_scroll = (self.reader_sheet_scroll - dy).clamp(0.0, self.reader_sheet_max_scroll());
                    }
                }
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.last_ms = now_ms;
                self.last_frame = Instant::now();
            }
            1 => {
                if !self.touch.active || self.pinching {
                    return;
                }
                let dx = x - self.touch.last_x;
                let dy = y - self.touch.last_y;
                if (x - self.touch.start_x).hypot(y - self.touch.start_y) > slop {
                    self.touch.moved = true;
                    self.pressed = None;
                }
                let dt = ((now_ms.saturating_sub(self.touch.last_ms)) as f32 / 1000.0).max(0.004);
                let inst_vx = dx / dt;
                let inst_vy = dy / dt;
                self.touch.vel_x = self.touch.vel_x * 0.45 + inst_vx * 0.55;
                self.touch.vel_y = self.touch.vel_y * 0.45 + inst_vy * 0.55;
                self.touch.push_recent(x, y, now_ms);
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.last_ms = now_ms;
                self.last_frame = Instant::now();

                // While the settings list is open the page stays put under the finger.
                if self.nav_drag_active {
                    if self.touch.moved || (x - self.touch.start_x).abs() > slop * 0.6 {
                        self.nav_drag_scrubbed = true;
                        let bar = self.nav_bar_rect();
                        let it0 = self.tab_item_rect(bar, 0);
                        self.nav_drag_place = Some(Self::scrub_place_along(x, it0.x + it0.w * 0.5, it0.w, (MainTab::ALL.len() - 1) as f32, 0.12));
                    }
                } else if self.screen == Screen::NovelReader {
                    let paged = self.novel_paged();
                    let ch_max = self.novel_chapters_max_scroll();
                    let scrubbing_track = self.novel_hud_bot().track;
                    let is_scrub = self.novel_reader.as_ref().is_some_and(|n| n.scrubbing);
                    let mut advance_next = false;
                    let mut want_prefetch = false;
                    if is_scrub {
                        let frac = ((x - scrubbing_track.x) / scrubbing_track.w.max(1.0)).clamp(0.0, 1.0);
                        self.novel_scrub_to(frac, now_ms as i64, db);
                    } else if let Some(nr) = self.novel_reader.as_mut() {
                        if nr.chapters_open {
                            nr.chapters_scroll = (nr.chapters_scroll - dy).clamp(0.0, ch_max);
                            self.needs_redraw = true;
                        } else if nr.sheet_open {
                            // Ignore background drags while typography sheet is open.
                        } else if !paged {
                            if self.touch.moved {
                                nr.selection = None;
                            }
                            let max_s = nr.max_scroll.max(0.0);
                            if nr.pull_next > 0.0 && dy > 0.0 {
                                // Pulling back downward absorbs overscroll first before scrolling up.
                                let eat = (dy * 0.65).min(nr.pull_next);
                                nr.pull_next -= eat;
                                let rem = dy - eat / 0.65;
                                if rem > 0.0 {
                                    nr.scroll_y = (nr.scroll_y - rem).clamp(0.0, max_s);
                                }
                            } else {
                                let next_y = nr.scroll_y - dy;
                                if next_y > max_s && dy < 0.0 && nr.has_next_chapter() && !nr.loading && self.touch.moved {
                                    nr.scroll_y = max_s;
                                    let extra = next_y - max_s;
                                    nr.pull_next = (nr.pull_next + extra * 0.65).clamp(0.0, 120.0 * self.density);
                                    if nr.pull_next >= 72.0 * self.density {
                                        advance_next = true;
                                    }
                                } else {
                                    nr.pull_next = 0.0;
                                    nr.scroll_y = next_y.clamp(0.0, max_s);
                                }
                            }
                            nr.progress_dirty = true;
                            want_prefetch = true;
                        } else if self.touch.moved && !self.edge_down {
                            let mut raw = (x - self.touch.start_x).clamp(-self.width, self.width);
                            let at_start = nr.current_page == 0 && !nr.has_prev_chapter();
                            let at_end = (nr.layout.pages.is_empty() || nr.current_page + 1 >= nr.layout.pages.len()) && !nr.has_next_chapter();
                            if (raw > 0.0 && at_start) || (raw < 0.0 && at_end) {
                                raw *= 0.28;
                            }
                            nr.page_drag_x = raw;
                        }
                    }
                    if advance_next {
                        self.touch.active = false;
                        self.touch.moved = false;
                        if self.novel_switch_chapter(-1, false, now_ms as i64, db) {
                            self.cmds.push(AppCmd::Haptic);
                        }
                        return;
                    }
                    if want_prefetch {
                        self.maybe_prefetch_next_novel_chapter();
                    }
                } else if self.screen == Screen::Reader && !self.reader_sheet_open {
                    if self.touch.moved && !self.edge_down {
                        // Someone swiping pages or scrolling the strip already knows how to move:
                        // put the tap-zone guide away without eating the gesture.
                        self.dismiss_reader_hint(db);
                    }
                    let dual = self.is_dual_page_active();
                    let mut zoomed_pan = false;
                    if let Some(r) = self.reader.as_mut() {
                        if r.zoom > 1.01 {
                            zoomed_pan = true;
                            r.pan_x += dx;
                            if r.mode == ReaderMode::Webtoon {
                                r.strip_scroll = (r.strip_scroll - dy).clamp(0.0, r.strip_max_scroll.max(0.0));
                            } else {
                                r.pan_y += dy;
                            }
                        } else if r.mode == ReaderMode::Webtoon {
                            if r.strip_scroll <= 0.5 && dy > 0.0 && r.chapter_idx + 1 < r.chapters.len() && self.touch.moved {
                                r.strip_scroll = 0.0;
                                r.strip_pull_top = (r.strip_pull_top + dy * 0.5).clamp(0.0, 140.0 * self.density);
                            } else if r.strip_pull_top > 0.0 && dy < 0.0 {
                                let eat = (-dy).min(r.strip_pull_top);
                                r.strip_pull_top -= eat;
                                let rem = dy + eat;
                                if rem < 0.0 {
                                    r.strip_scroll = (r.strip_scroll - rem).clamp(0.0, r.strip_max_scroll.max(0.0));
                                }
                            } else {
                                r.strip_scroll = (r.strip_scroll - dy).clamp(0.0, r.strip_max_scroll.max(0.0));
                            }
                        } else if self.touch.moved && !self.edge_down {
                            // 1:1 live horizontal page drag under the finger, with gentle rubber-band resistance at edges!
                            let mut raw = (x - self.touch.start_x).clamp(-self.width, self.width);
                            let is_rtl = r.mode.reads_rtl();
                            let step = if dual { 2usize } else { 1usize };
                            let at_end = r.pages.is_empty() || r.current_page + step >= r.pages.len();
                            let at_start = r.current_page == 0;
                            let no_next_ch = r.chapter_idx == 0;
                            let no_prev_ch = r.chapter_idx + 1 >= r.chapters.len();
                            let blocked_right = if is_rtl { at_end && no_next_ch } else { at_start && no_prev_ch };
                            let blocked_left = if is_rtl { at_start && no_prev_ch } else { at_end && no_next_ch };
                            if (raw > 0.0 && blocked_right) || (raw < 0.0 && blocked_left) {
                                raw *= 0.28;
                            }
                            r.page_drag_x = raw;
                        }
                    }
                    if zoomed_pan {
                        self.clamp_reader_pan();
                    }
                    if self.maybe_promote_webtoon_next_chapter() {
                        self.flush_reader_progress(now_ms as i64, db);
                    }
                } else if self.touch.moved && self.media_swipe_move(x, y) {
                    // A sideways swipe on the Library: the page stays put under the finger.
                } else if self.touch.moved && self.drag_cat_strip(x, y, dx) {
                    // The chips follow the finger; the page stays put.
                } else if self.touch.moved && self.drag_search_row(x, y, dx) {
                    // A row of covers follows the finger; the page stays put.
                } else if self.touch.moved {
                    if self.touch_on_settings_list(self.touch.start_x) {
                        // The list of sections scrolls by itself; the section's page stays.
                        self.settings_list_drag(dy);
                    } else if !(self.use_nav_rail() && self.touch.start_x < self.nav_rail_width()) {
                        // Pull to refresh: dragging down at the top of a manga page.
                        let can_pull = self.screen == Screen::MangaDetail && !self.detail_loading && !self.left_gesture;
                        if self.left_gesture {
                            self.scroll_title_left(dy);
                        } else if can_pull && (self.pull_dist > 0.0 || (self.scroll_y <= 0.0 && dy > 0.0)) {
                            self.pull_dist = (self.pull_dist + dy * 0.5).max(0.0);
                        } else if self.library_pull_move(dy) {
                            // Pulling the Library or Updates down at its top: the page follows.
                        } else {
                            self.scroll_y = (self.scroll_y - dy).clamp(0.0, self.max_scroll.max(0.0));
                            self.track_bar_scroll();
                            self.discover_maybe_load_more();
                        }
                    }
                }
            }
            2 => {
                if !self.touch.active {
                    return;
                }
                self.touch.active = false;
                let strip_slid = self.cat_gesture == Some(true);
                let modal_drag_mode = self.title_info_modal.as_mut().map(|tm| std::mem::take(&mut tm.carousel_drag)).unwrap_or(0);
                self.cat_drag_start = None;
                self.cat_gesture = None;
                let nav_was_active = std::mem::take(&mut self.nav_drag_active);
                let nav_scrubbed = std::mem::take(&mut self.nav_drag_scrubbed);
                self.nav_drag_place = None;
                let seg_was_active = std::mem::take(&mut self.seg_drag_active);
                let seg_kind = self.seg_drag_kind.take();
                let seg_scrubbed = std::mem::take(&mut self.seg_drag_scrubbed);
                self.seg_drag_place = None;
                let mini_was_pressed = std::mem::take(&mut self.mini_bar_press);
                // A finger that rested before lifting has no speed left: an old reading must
                // not start a glide.
                if now_ms.saturating_sub(self.touch.last_ms) > 100 {
                    self.touch.vel_x = 0.0;
                    self.touch.vel_y = 0.0;
                }
                // A finger that has hardly travelled over its last moments (it slowed to a stop,
                // or jumped a pixel or two as it lifted) has no speed, whatever the readings say.
                if self.touch.travel_in_window(LIFT_WINDOW_MS) < LIFT_TRAVEL_DP * self.density {
                    self.touch.vel_y = 0.0;
                }
                if self.touch.travel_x_in_window(LIFT_WINDOW_MS) < LIFT_TRAVEL_DP * self.density {
                    self.touch.vel_x = 0.0;
                }
                // If the finger/mouse stayed down past LONG_PRESS_MS before releasing, fire the
                // hold-click action now even if no intermediate frame tick fired yet.
                if !self.touch.moved && !self.touch.long_fired && !self.modal_open() {
                    self.touch.active = true;
                    self.check_long_press(now_ms);
                    self.touch.active = false;
                }
                if std::mem::take(&mut self.touch.long_fired) {
                    // The hold already picked the row; letting go does nothing more.
                    self.last_frame = Instant::now();
                    return;
                }
                self.last_frame = Instant::now();
                if self.scrubbing {
                    // Let go on a page: remember it, drop stale in-flight fetches on big jumps, and load around it.
                    self.scrubbing = false;
                    let jumped_far = self
                        .scrub_from
                        .take()
                        .zip(self.reader.as_ref().map(|r| r.current_page))
                        .is_some_and(|(from, cur)| from.abs_diff(cur) > 4);
                    if jumped_far {
                        self.cancel_pending_reader_pages();
                    }
                    self.save_reader_progress(now_ms as i64, db);
                    self.queue_reader_preloads();
                    return;
                }
                if self.pinching {
                    return;
                }
                if mini_was_pressed && self.bar_is_mini() {
                    let pad = 28.0 * self.density;
                    let mr = self.mini_bar_rect();
                    let near = Rect::new(mr.x - pad, mr.y - pad, mr.w + 2.0 * pad, mr.h + 2.0 * pad);
                    if near.contains(x, y) {
                        self.bar_mini = false;
                        self.bar_scroll = self.scroll_y;
                        self.fling_vel = 0.0;
                    }
                    return;
                }
                if seg_was_active && seg_scrubbed {
                    if let Some(kind) = seg_kind {
                        self.finish_seg_scrub(kind, x, db);
                    }
                    return;
                }
                if self.touch.moved && self.modal_open() {
                    if self.sheet_drag_end(self.touch.vel_y, db) {
                        return;
                    }
                    if self.choice_menu.is_none() && self.title_info_modal.is_some() {
                        let d = self.density;
                        if matches!(modal_drag_mode, 11..=14) {
                            let v = fling_after(self.touch.vel_x, self.touch.prev_h_fling_vel, d);
                            if let Some(tm) = self.title_info_modal.as_mut() {
                                match modal_drag_mode {
                                    11 => tm.char_vel = v,
                                    12 => tm.rel_vel = v,
                                    13 => tm.rec_vel = v,
                                    14 => tm.score_vel = v,
                                    _ => {}
                                }
                            }
                        } else {
                            let v = fling_after(self.touch.vel_y, self.touch.prev_fling_vel, d);
                            if let Some(tm) = self.title_info_modal.as_mut() {
                                tm.scroll_vel = v;
                            }
                        }
                    } else if self.choice_menu.is_none() && self.tracking_panel().is_some() {
                        self.tracking_settle();
                    }
                    return;
                }
                if self.sheet_drag.active || self.sheet_drag.y > 0.5 {
                    let _ = self.sheet_drag_end(0.0, db);
                    return;
                }
                if self.media_swipe_finish(x, y, db) {
                    return;
                }
                if self.pull_dist > 0.0 {
                    let go = self.pull_dist >= self.pull_threshold();
                    self.pull_dist = 0.0;
                    if go {
                        self.refresh_detail_manga();
                    }
                    return;
                }
                if self.lib_pull > 0.0 {
                    // Let go of a pull: the check starts if it was deliberate; the page springs back.
                    self.library_pull_release(now_ms);
                    return;
                }
                if nav_was_active && nav_scrubbed {
                    let bar = self.nav_bar_rect();
                    let idx = glass_parts::bar_column_at(bar, x, MainTab::ALL.len(), self.density);
                    let target_tab = MainTab::ALL[idx];
                    if self.tab_owner() != Some(target_tab) {
                        self.switch_main_tab(target_tab, db);
                    }
                    return;
                }
                if self.screen == Screen::NovelReader {
                    let was_scrub = self.novel_reader.as_mut().is_some_and(|n| {
                        let s = n.scrubbing;
                        n.scrubbing = false;
                        s
                    });
                    if was_scrub {
                        return;
                    }
                }
                if self.touch.moved && !self.lib_sheet_open && self.migrate_confirm.is_none() {
                    if self.screen == Screen::NovelReader {
                        let modal_open = self.novel_reader.as_ref().is_some_and(|n| n.sheet_open || n.chapters_open);
                        if modal_open {
                            return;
                        }
                        if self.novel_paged() {
                            let flip = self.novel_reader.as_ref().and_then(|nr| {
                                let drag = nr.page_drag_x;
                                let vx = self.touch.vel_x;
                                let dist_thresh = self.width * 0.14;
                                let vel_thresh = 360.0 * self.density;
                                if drag < -dist_thresh || (vx < -vel_thresh && drag < -12.0 * self.density) {
                                    Some((1isize, drag))
                                } else if drag > dist_thresh || (vx > vel_thresh && drag > 12.0 * self.density) {
                                    Some((-1isize, drag))
                                } else {
                                    None
                                }
                            });
                            if let Some((delta, prev_drag)) = flip {
                                let step_w = self.width + 16.0 * self.density;
                                if self.novel_step_page(delta, now_ms as i64, db) {
                                    if let Some(nr) = self.novel_reader.as_mut() {
                                        nr.page_drag_x = if prev_drag > 0.0 {
                                            prev_drag - step_w
                                        } else {
                                            prev_drag + step_w
                                        };
                                    }
                                }
                            }
                        } else {
                            let thresh = self.novel_pull_next_threshold();
                            let want_next = self.novel_reader.as_ref().is_some_and(|nr| {
                                nr.has_next_chapter()
                                    && !nr.loading
                                    && (nr.pull_next >= thresh * 0.75
                                        || (nr.scroll_y >= nr.max_scroll - 1.0 && self.touch.vel_y < -420.0 * self.density))
                            });
                            if want_next {
                                if self.novel_switch_chapter(-1, false, now_ms as i64, db) {
                                    self.cmds.push(AppCmd::Haptic);
                                }
                            } else {
                                if let Some(nr) = self.novel_reader.as_mut() {
                                    nr.scroll_vel = if nr.pull_next > 0.5 {
                                        0.0
                                    } else {
                                        fling_after(self.touch.vel_y, self.touch.prev_fling_vel, self.density)
                                    };
                                }
                                self.maybe_prefetch_next_novel_chapter();
                                self.save_novel_progress(now_ms as i64, db);
                            }
                        }
                        return;
                    }
                    if self.screen == Screen::Reader {
                        let flip = self.reader.as_ref().and_then(|r| {
                            if r.mode == ReaderMode::Webtoon || r.zoom > 1.01 {
                                return None;
                            }
                            let drag = r.page_drag_x;
                            let vx = self.touch.vel_x;
                            let dist_thresh = self.width * 0.14;
                            let vel_thresh = 360.0 * self.density;
                            let swiped_right = drag > dist_thresh || (vx > vel_thresh && drag > 12.0 * self.density);
                            let swiped_left = drag < -dist_thresh || (vx < -vel_thresh && drag < -12.0 * self.density);
                            let is_rtl = r.mode.reads_rtl();
                            if swiped_right {
                                Some((if is_rtl { 1isize } else { -1isize }, drag))
                            } else if swiped_left {
                                Some((if is_rtl { -1isize } else { 1isize }, drag))
                            } else {
                                None
                            }
                        });
                        let pull_thresh = self.pull_threshold();
                        if let Some((delta, prev_drag)) = flip {
                            let step_w = self.width + 16.0 * self.density;
                            if self.reader_step_page(delta, now_ms as i64, db) {
                                if let Some(r) = self.reader.as_mut() {
                                    // Smoothly glide the newly arrived page from its dragged edge to center!
                                    r.page_drag_x = if prev_drag > 0.0 {
                                        prev_drag - step_w
                                    } else {
                                        prev_drag + step_w
                                    };
                                }
                            }
                        } else if let Some(r) = self.reader.as_mut() {
                            if r.mode == ReaderMode::Webtoon && r.zoom <= 1.01 {
                                let pull_top = std::mem::take(&mut r.strip_pull_top);
                                if pull_top >= pull_thresh {
                                    r.strip_vel = 0.0;
                                    self.reader_switch_chapter_at(1, true, now_ms as i64, db);
                                    return;
                                }
                                r.strip_vel = fling_after(self.touch.vel_y, self.touch.prev_fling_vel, self.density);
                                let _ = self.maybe_promote_webtoon_next_chapter();
                                self.flush_reader_progress(now_ms as i64, db);
                            } else {
                                r.strip_pull_top = 0.0;
                            }
                        }
                    } else if self.search_row_sideways == Some(true) {
                        self.fling_vel = 0.0;
                        if let Some((source_id, _)) = self.search_row_drag.take() {
                            let v = fling_after(self.touch.vel_x, self.touch.prev_h_fling_vel, self.density);
                            if v.abs() > 14.0 {
                                self.search_row_fling = Some((source_id, v));
                            }
                        }
                    } else if strip_slid {
                        self.fling_vel = 0.0;
                        self.cat_scroll_vel = fling_after(self.touch.vel_x, self.touch.prev_h_fling_vel, self.density);
                    } else if self.touch_on_settings_list(self.touch.start_x) {
                        self.fling_vel = 0.0;
                    } else if std::mem::take(&mut self.left_gesture) {
                        self.fling_vel = 0.0;
                        self.title_left_fling = fling_after(self.touch.vel_y, self.touch.prev_fling_vel, self.density);
                    } else {
                        self.fling_vel = fling_after(self.touch.vel_y, self.touch.prev_fling_vel, self.density);
                    }
                    return;
                }
                // A finger put down on a gliding list or horizontal carousel only stops it, as on
                // iOS/Android — except taps on the floating navbar chrome, which always respond immediately.
                if self.screen != Screen::Reader
                    && !(self.screen == Screen::NovelReader && self.novel_paged())
                    && !self.on_glass_tab_bar(x, y)
                    && (self.touch.prev_fling_vel.abs() > STOP_NOT_TAP * self.density
                        || self.touch.prev_h_fling_vel.abs() > STOP_NOT_TAP * self.density)
                {
                    return;
                }
                self.handle_tap(x, y, now_ms, db);
            }
            4 => {
                self.last_frame = Instant::now();
                self.touch.active = true;
                self.touch.start_x = x;
                self.touch.start_y = y;
                self.touch.last_x = x;
                self.touch.last_y = y;
                self.touch.moved = true;
                self.touch.last_ms = now_ms;
                self.touch.vel_x = 0.0;
                self.touch.vel_y = 0.0;
            }
            _ => {
                self.touch.active = false;
            }
        }
    }

    fn scrub_place_along(pos: f32, first_center: f32, step: f32, max_c: f32, edge: f32) -> f32 {
        let col = (pos - first_center) / step.max(1.0);
        if col < 0.0 {
            (col * 0.35).max(-edge)
        } else if col > max_c {
            max_c + ((col - max_c) * 0.35).min(edge)
        } else {
            col
        }
    }

    /// Live drag state `(place, held)` for a specific segmented pill control.
    pub fn seg_drag_state(&self, kind: SegDragKind) -> (Option<f32>, bool) {
        if self.seg_drag_active && self.seg_drag_kind == Some(kind) {
            (self.seg_drag_place, true)
        } else {
            (None, false)
        }
    }

    /// Screen-space rect of the Extensions screen's `Manga | Anime` pill, when shown.
    pub fn ext_kind_tabs_rect(&self) -> Option<Rect> {
        if self.screen != Screen::Main(MainTab::Browse)
            || self.browse_subtab != BrowseSubTab::Extensions
            || self.extensions_empty_page().is_some()
        {
            return None;
        }
        let d = self.density;
        let (cx, cw) = (self.content_left(), self.content_width());
        let y0 = self.page_top() - self.scroll_y;
        let top = if self.glass_page() { glass_parts::PAGE_TOP_DP } else { 10.0 };
        let ry = top * d;
        let rh = glass_parts::SEG_H_DP * d;
        Some(Rect::new(cx + 16.0 * d, y0 + ry, cw - 32.0 * d, rh))
    }

    /// Screen-space rect of the `Dark | Light | System` Theme segmented track, when shown.
    pub fn theme_track_rect(&self) -> Option<Rect> {
        if !self.look_rows_shown() {
            return None;
        }
        if self.screen == Screen::SettingsSub(SettingsSection::Appearance) {
            let opts = self.theme_option_rects();
            if opts[0].w > 0.0 {
                return Some(Rect::new(opts[0].x, opts[0].y, (opts[2].x + opts[2].w) - opts[0].x, opts[0].h));
            }
        } else if self.settings_wide() {
            let top = self.header_bottom() - self.scroll_y;
            let lay = self.settings_wide_layout();
            return lay.boxes.iter().find_map(|b| {
                b.theme.as_ref().map(|(_, opts)| {
                    Rect::new(opts[0].x, opts[0].y + top, (opts[2].x + opts[2].w) - opts[0].x, opts[0].h)
                })
            });
        }
        None
    }

    /// Screen-space rect of the Statistics `All | Manga | Anime | Novels` segmented track, when shown.
    pub fn stats_media_track_rect(&self) -> Option<Rect> {
        if self.screen != Screen::Statistics {
            return None;
        }
        let lay = self.statistics_layout();
        let first = lay.media_pills[0].1;
        let last = lay.media_pills[3].1;
        let w = (last.x + last.w) - first.x;
        (w > 0.0 && first.h > 0.0).then(|| Rect::new(first.x, first.y, w, first.h))
    }

    pub(crate) fn hit_scrub_seg(&self, x: f32, y: f32) -> Option<SegDragKind> {
        if !self.nav_glide_ui() || !self.modern() || self.jump_open {
            return None;
        }
        // Library glass sheet pills live inside the sheet modal.
        if self.lib_sheet_open && self.choice_menu.is_none() && self.cover_menu.is_none() {
            if let Some(p) = self.lib_panel() {
                if p.tabs.track.contains(x, y) {
                    return Some(SegDragKind::LibPanelTab);
                }
                if p.modes.is_some_and(|m| m.track.contains(x, y)) {
                    return Some(SegDragKind::LibPanelDisplay);
                }
            }
            return None;
        }
        if self.modal_open() {
            return None;
        }
        if self.can_scrub_media_switch(x, y) {
            return Some(SegDragKind::MediaSwitch);
        }
        let hb = self.header_bottom();
        if self.screen == Screen::SourceBrowse && self.local_empty_page().is_none() {
            let (pop, lat, _) = self.browse_bar_parts();
            if lat.w > 0.0 && (pop.contains(x, y) || lat.contains(x, y)) {
                return Some(SegDragKind::SourceFeed);
            }
        }
        if self.screen == Screen::Discover {
            let (seg, media_btn) = self.discover_controls_rect();
            if media_btn.contains(x, y) {
                return Some(SegDragKind::DiscoverMedia);
            }
            if seg.contains(x, y) {
                return Some(SegDragKind::DiscoverKind);
            }
        }
        if y >= hb {
            if self.ext_kind_tabs_rect().is_some_and(|r| r.contains(x, y)) {
                return Some(SegDragKind::ExtKindTabs);
            }
            if self.theme_track_rect().is_some_and(|r| r.contains(x, y)) {
                return Some(SegDragKind::ThemeMode);
            }
            if self.stats_media_track_rect().is_some_and(|r| r.contains(x, y)) {
                return Some(SegDragKind::StatsMedia);
            }
        }
        None
    }

    fn seg_scrub_metrics(&self, kind: SegDragKind) -> Option<(f32, f32, usize)> {
        match kind {
            SegDragKind::MediaSwitch => {
                let p = self.media_switch_rect();
                let n = self.available_media_kinds().len();
                let step = p.w / n as f32;
                Some((p.x + step * 0.5, step, n))
            }
            SegDragKind::ExtKindTabs => {
                let p = self.ext_kind_tabs_rect()?;
                let n = self.available_media_kinds().len();
                let step = p.w / n as f32;
                Some((p.x + step * 0.5, step, n))
            }
            SegDragKind::SourceFeed => {
                let (pop, lat, _) = self.browse_bar_parts();
                if lat.w <= 0.0 {
                    return None;
                }
                Some((pop.x + pop.w * 0.5, pop.w, 2))
            }
            SegDragKind::DiscoverMedia => {
                let (_, media_btn) = self.discover_controls_rect();
                let step = media_btn.w / 3.0;
                Some((media_btn.x + step * 0.5, step, 3))
            }
            SegDragKind::DiscoverKind => {
                let (seg, _) = self.discover_controls_rect();
                let n = self.discover_tabs().len();
                if n < 2 {
                    return None;
                }
                let step = seg.w / n as f32;
                Some((seg.x + step * 0.5, step, n))
            }
            SegDragKind::ThemeMode => {
                let p = self.theme_track_rect()?;
                let step = p.w / 3.0;
                Some((p.x + step * 0.5, step, 3))
            }
            SegDragKind::StatsMedia => {
                let p = self.stats_media_track_rect()?;
                let step = p.w / 4.0;
                Some((p.x + step * 0.5, step, 4))
            }
            SegDragKind::LibPanelTab => {
                let p = self.lib_panel()?.tabs.track;
                let n = LibSheetTab::ALL.len();
                let step = p.w / n as f32;
                Some((p.x + step * 0.5, step, n))
            }
            SegDragKind::LibPanelDisplay => {
                let p = self.lib_panel()?.modes?.track;
                let n = LibraryDisplay::ALL.len();
                let step = p.w / n as f32;
                Some((p.x + step * 0.5, step, n))
            }
        }
    }

    fn scrub_seg_place(&self, kind: SegDragKind, x: f32) -> Option<f32> {
        let (first_center, step, count) = self.seg_scrub_metrics(kind)?;
        Some(Self::scrub_place_along(x, first_center, step, (count - 1) as f32, 0.08))
    }

    fn finish_seg_scrub(&mut self, kind: SegDragKind, x: f32, db: &MangaDb) {
        let Some((first_center, step, count)) = self.seg_scrub_metrics(kind) else { return };
        let start_x = first_center - step * 0.5;
        let idx = (((x - start_x) / step.max(1.0)).floor().max(0.0) as usize).min(count - 1);
        match kind {
            SegDragKind::MediaSwitch | SegDragKind::ExtKindTabs => {
                let kinds = self.available_media_kinds();
                let m = kinds[idx.min(kinds.len() - 1)];
                if m != self.media_kind() {
                    self.set_media_kind(m, db);
                }
            }
            SegDragKind::SourceFeed => {
                let feed = if idx == 0 { BrowseFeed::Popular } else { BrowseFeed::Latest };
                if !self.browse_feed_selected(feed) {
                    self.set_browse_feed(feed, String::new());
                }
            }
            SegDragKind::DiscoverMedia => {
                let next = match idx {
                    1 => holo_track::Media::Anime,
                    2 => holo_track::Media::Novel,
                    _ => holo_track::Media::Manga,
                };
                self.discover_switch_media_with_db(next, Some(db));
            }
            SegDragKind::DiscoverKind => {
                let tabs = self.discover_tabs();
                if let Some(&(kind, _)) = tabs.get(idx) {
                    self.discover_switch_kind_with_db(kind, Some(db));
                }
            }
            SegDragKind::ThemeMode => {
                let modes = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System];
                self.set_theme_mode(modes[idx], db);
            }
            SegDragKind::StatsMedia => {
                let modes = [
                    crate::stats::StatsMedia::All,
                    crate::stats::StatsMedia::Manga,
                    crate::stats::StatsMedia::Anime,
                    crate::stats::StatsMedia::Novel,
                ];
                let m = modes[idx];
                if self.stats_ui.filter.media != m {
                    self.stats_ui.filter.media = m;
                    self.stats_ui.selected_bar = None;
                    self.stats_ui.selected_heatmap = None;
                    self.reload_statistics(db);
                }
            }
            SegDragKind::LibPanelTab => {
                self.lib_sheet_tab = LibSheetTab::ALL[idx];
            }
            SegDragKind::LibPanelDisplay => {
                self.lib_sheet_row(0, idx, db);
                self.scroll_y = 0.0;
            }
        }
    }

    fn can_scrub_media_switch(&self, x: f32, y: f32) -> bool {
        self.nav_glide_ui()
            && self.modern()
            && self.shows_media_switch()
            && self.media_switch_tappable()
            && !self.modal_open()
            && !self.jump_open
            && !(self.library_flow() && self.selecting_titles())
            && self.media_switch_rect().contains(x, y)
    }

    fn can_scrub_glass_rail(&self, x: f32, y: f32) -> bool {
        if !self.nav_glide_ui() || self.modal_open() || self.jump_open {
            return false;
        }
        if self.rail_glass() {
            return self.rail_panel_rect().contains(x, y);
        }
        if self.desktop_sidebar_shown() {
            let first = self.side_row(0);
            let last = self.side_row(MainTab::ALL.len() - 1);
            let band = Rect::new(first.x, first.y, first.w, (last.y + last.h - first.y).max(0.0));
            return band.contains(x, y);
        }
        false
    }

    fn can_scrub_glass_nav(&self, x: f32, y: f32) -> bool {
        self.nav_glide_ui() && self.on_glass_tab_bar(x, y) && !self.modal_open() && !self.bar_is_mini() && !self.jump_open
    }
}
