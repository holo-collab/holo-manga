//! What is open over the page decides, in one place, what the page behind may feel. Every
//! sheet, panel, menu and question reports its shape here (`modal_rect`); while one is open:
//! nothing under it lights up, is pressed, held or scrolled, a touch inside its shape that
//! lands on an empty part does nothing, and a touch outside it only closes it. A new sheet
//! gets all of this by adding its shape to `modal_rect`.
//!
//! Also here: the strip along each side edge that the phone keeps for its own Back gesture.

use super::*;

use holo_glass::modal::GESTURE_STRIP_DP;

/// Interactive downward swipe-to-dismiss state shared by every bottom sheet that shows a grabber handle.
#[derive(Clone, Copy, Debug, Default)]
pub struct SheetDrag {
    /// Which bottom sheet is currently being dragged or animating back/out.
    pub kind: Option<ModalKind>,
    /// Current downward visual translation in pixels (>= 0.0).
    pub y: f32,
    /// Vertical velocity (px/s) used for spring-back or dismiss glide.
    pub vel: f32,
    /// True when the touch started on the grabber/header bar (pulls sheet even when scrolled).
    pub from_header: bool,
    /// True once the gesture has committed to dragging the sheet vertically.
    pub active: bool,
    /// True while smoothly gliding off the bottom of the screen to dismiss after release.
    pub dismissing: bool,
    /// Panel height captured when dragging started (threshold & off-screen target).
    pub panel_h: f32,
}

/// Everything the app can open over a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalKind {
    History,
    AddonQuestion,
    /// Asked once when a page is typed as the add-on source.
    AddonSource,
    Jump,
    PlayerPanel,
    ReaderSheet,
    DownloadSheet,
    TitleMenu,
    Choice,
    CoverMenu,
    LibraryPanel,
    Migrate,
    /// The Torrentio add-on's version list (the episode list's panel with other rows).
    Versions,
    /// The subtitle button's list: subtitles and spoken languages (the episode list's panel).
    Subtitles,
    /// The first-use notice of the Torrentio add-on's sources.
    Notice,
    /// The version pick over a title's page while the versions are fetched (the list part with
    /// an indicator and a line of words).
    PickLoading,
    /// The version pick over a title's page: the versions to choose from.
    PickList,
    /// The version pick over a title's page when nothing came: a sentence and a Retry row.
    PickFailed,
    /// One of the add-on's language lists over its settings page (the list part, ticks or one
    /// choice).
    LanguageList,
    /// An installed extension's more menu on the Extensions page.
    ExtMenu,
    /// The question before an extension is removed.
    ExtRemove,
    /// Signing in to a list site: waiting for the browser, or why it failed.
    TrackSignIn,
    /// The question before signing out of a list site, or before removing a link.
    TrackQuestion,
    /// A title's tracking sheet: each signed-in list site's block of status, progress, score.
    TrackSheet,
    /// One list site's page inside the tracking sheet: back at the left, three dots at the right.
    TrackDetail,
    /// Searching a list site to link a title.
    TrackSearch,
    /// Local Wi-Fi QR pairing modal.
    LanQr,
    /// On-demand third-party title info modal (multi-site ratings, details, characters, related, recommendations).
    TitleInfo,
}

impl ModalKind {
    pub const ALL: [ModalKind; 27] = [
        ModalKind::History,
        ModalKind::AddonQuestion,
        ModalKind::AddonSource,
        ModalKind::Jump,
        ModalKind::PlayerPanel,
        ModalKind::ReaderSheet,
        ModalKind::DownloadSheet,
        ModalKind::TitleMenu,
        ModalKind::Choice,
        ModalKind::CoverMenu,
        ModalKind::LibraryPanel,
        ModalKind::Migrate,
        ModalKind::Versions,
        ModalKind::Subtitles,
        ModalKind::Notice,
        ModalKind::PickLoading,
        ModalKind::PickList,
        ModalKind::PickFailed,
        ModalKind::LanguageList,
        ModalKind::ExtMenu,
        ModalKind::ExtRemove,
        ModalKind::TrackSignIn,
        ModalKind::TrackQuestion,
        ModalKind::TrackSheet,
        ModalKind::TrackDetail,
        ModalKind::TrackSearch,
        ModalKind::LanQr,
    ];
}

impl AppState {
    /// The shape of whatever is open over the page, in the page's own positions. None when
    /// nothing is. The order is the order the taps look at them.
    pub(crate) fn modal_rect(&self) -> Option<Rect> {
        self.modal_shape().map(|(_, r)| r)
    }

    /// What is open over the page and its shape. Every kind has a place in `ModalKind::ALL`,
    /// and the measuring picture test opens each one: a new sheet adds its kind and its shape
    /// here and is measured with the others.
    pub fn modal_shape(&self) -> Option<(ModalKind, Rect)> {
        if let Some((b, _)) = self.history_dialog_rects() {
            let ext = self.history_dialog.as_ref().is_some_and(|d| d.ext_pkg.is_some());
            return Some((if ext { ModalKind::ExtRemove } else { ModalKind::History }, b));
        }
        if let Some((b, _)) = self.torrentio_notice_rects() {
            return Some((ModalKind::Notice, b));
        }
        if let Some((b, _, _)) = self.lan_qr_rects() {
            return Some((ModalKind::LanQr, b));
        }
        if let Some(r) = self.offline_qr_rects() {
            return Some((ModalKind::LanQr, r.panel));
        }
        if let Some((b, _, _, _)) = self.restore_dest_rects() {
            return Some((ModalKind::History, b));
        }
        if let Some((b, _)) = self.offline_qr_restore_rects() {
            return Some((ModalKind::LanQr, b));
        }
        if let Some(r) = self.ble_nearby_rects() {
            return Some((ModalKind::LanQr, r.panel));
        }
        if let Some((b, _)) = self.tracking_alert_rects() {
            return Some((ModalKind::TrackQuestion, b));
        }
        if let Some((b, _)) = self.addon_dialog_rects() {
            let kind = if self.addons.asking_source.is_some() { ModalKind::AddonSource } else { ModalKind::AddonQuestion };
            return Some((kind, b));
        }
        // The chapter and episode list over the reader or the player.
        if self.jump_open {
            if let Some(l) = self.jump_layout() {
                return Some((if let Some(k) = self.pick_kind() { k } else if self.versions_open() { ModalKind::Versions } else if self.subtitles_open() { ModalKind::Subtitles } else { ModalKind::Jump }, l.panel));
            }
        }
        match self.screen {
            Screen::Player => {
                return self.player.as_ref().is_some_and(|p| p.drawer_open && !p.pip).then(|| (ModalKind::PlayerPanel, self.player_drawer_rect()));
            }
            Screen::Reader => return self.reader_sheet_open.then(|| (ModalKind::ReaderSheet, self.reader_sheet_rect())),
            _ => {}
        }
        if self.screen == Screen::MangaDetail && self.title_menu.is_some() && !self.selecting_chapters() {
            if self.title_menu == Some(TitleMenu::Download) {
                if let Some(s) = self.dl_sheet() {
                    return Some((ModalKind::DownloadSheet, s.sheet));
                }
            }
            return self.title_menu_rect().map(|r| (ModalKind::TitleMenu, r));
        }
        if self.choice_menu.is_some() {
            return self.choice_rect().map(|r| (ModalKind::Choice, r));
        }
        if let Some(m) = self.cover_menu.as_ref() {
            let ext = matches!(m.target, MenuFor::Extension(_) | MenuFor::SiteError { .. } | MenuFor::Addon(_) | MenuFor::Category(_));
            return Some((if ext { ModalKind::ExtMenu } else { ModalKind::CoverMenu }, m.layout.menu));
        }
        if let Some(f) = self.title_info_frame() {
            return Some((ModalKind::TitleInfo, f.panel));
        }
        if let Some((kind, l)) = self.tracking_sheet_layout() {
            return Some((kind, l.panel));
        }
        if self.lib_sheet_open {
            if let Some(p) = self.lib_panel() {
                return Some((ModalKind::LibraryPanel, p.panel));
            }
            let d = self.density;
            let h = 372.0 * d + self.bot_ins;
            let drag = self.sheet_drag_offset(ModalKind::LibraryPanel);
            return Some((ModalKind::LibraryPanel, Rect::new(0.0, self.height - h + drag, self.width, h)));
        }
        if self.migrate_confirm.is_some() {
            return Some((ModalKind::Migrate, self.migrate_panel()));
        }
        None
    }

    /// Something is open over the page: the page behind must not light up, be pressed, held,
    /// scrolled or turned (a computer's wheel included).
    pub fn modal_open(&self) -> bool {
        self.modal_rect().is_some()
    }

    /// The point is on the open sheet, panel, menu or question (in the page's positions).
    pub(crate) fn on_modal(&self, x: f32, y: f32) -> bool {
        self.modal_rect().is_some_and(|r| r.contains(x, y))
    }

    /// The host says how wide the system's gesture strip is at each side edge, in pixels.
    pub fn set_gesture_insets(&mut self, left: f32, right: f32) {
        self.gesture_inset = Some((left.max(0.0), right.max(0.0)));
    }

    /// The strip at the left and right edge that belongs to the phone's Back gesture. A
    /// computer has none; a phone that has not said uses a sensible width.
    pub(crate) fn gesture_strip(&self) -> (f32, f32) {
        if self.desktop {
            return (0.0, 0.0);
        }
        self.gesture_inset.unwrap_or((GESTURE_STRIP_DP * self.density, GESTURE_STRIP_DP * self.density))
    }

    /// A touch at window x lands in the system's gesture strip.
    pub(crate) fn in_gesture_strip(&self, x: f32) -> bool {
        let (l, r) = self.gesture_strip();
        x < l || x > self.window_w() - r
    }

    /// A touch the system took away (Back from the side, Home from the bottom): everything
    /// the finger had started ends with nothing done. No tap, no turn, no seek, no glide.
    pub(crate) fn cancel_touch(&mut self) {
        self.pressed = None;
        self.side_press = false;
        self.toast_pressed = false;
        self.touch.active = false;
        self.touch.moved = false;
        self.touch.long_fired = false;
        self.touch.vel_x = 0.0;
        self.touch.vel_y = 0.0;
        self.touch.recent_n = 0;
        self.fling_vel = 0.0;
        self.title_left_fling = 0.0;
        self.left_gesture = false;
        self.cat_drag_start = None;
        self.cat_gesture = None;
        self.nav_drag_active = false;
        self.nav_drag_scrubbed = false;
        self.nav_drag_place = None;
        self.mini_bar_press = false;
        self.seg_drag_active = false;
        self.seg_drag_kind = None;
        self.seg_drag_scrubbed = false;
        self.seg_drag_place = None;
        self.media_swipe = None;
        self.media_swipe_start = false;
        self.search_row_drag = None;
        self.search_row_sideways = None;
        self.search_row_fling = None;
        self.cat_scroll_vel = 0.0;
        if let Some(tm) = self.title_info_modal.as_mut() {
            tm.carousel_drag = 0;
            tm.scroll_vel = 0.0;
            tm.score_vel = 0.0;
            tm.char_vel = 0.0;
            tm.rel_vel = 0.0;
            tm.rec_vel = 0.0;
        }
        self.pull_dist = 0.0;
        if self.lib_pull > 0.0 {
            // The page springs back; no check starts.
            let shown = self.pull_offset();
            self.lib_pull = 0.0;
            self.lib_spring = (shown > 0.0).then_some((shown, 0.0));
        }
        self.edge_down = false;
        if std::mem::take(&mut self.scrubbing) {
            if let Some(p) = self.scrub_from.take() {
                self.scrub_to(p);
            }
        }
        self.scrub_from = None;
        if let Some(r) = self.reader.as_mut() {
            r.strip_vel = 0.0;
            r.strip_pull_top = 0.0;
        }
        if self.sheet_drag.active {
            self.sheet_drag.active = false;
            self.sheet_drag.from_header = false;
            self.sheet_drag.vel = 0.0;
        }
    }

    /// Current downward drag translation (px, >= 0) for `kind`, or 0 when another sheet is dragged.
    pub fn sheet_drag_offset(&self, kind: ModalKind) -> f32 {
        if self.sheet_drag.kind == Some(kind) { self.sheet_drag.y.max(0.0) } else { 0.0 }
    }

    /// Normalized `[0, 1]` swipe-down dismiss progress for fading the scrim behind `kind`.
    pub fn sheet_drag_progress(&self, kind: ModalKind) -> f32 {
        let off = self.sheet_drag_offset(kind);
        if off <= 0.0 {
            return 0.0;
        }
        (off / self.sheet_drag.panel_h.max(1.0)).clamp(0.0, 1.0)
    }

    /// Maps a `PanelKind` to its current downward drag translation (for keeping `PopView::key` stable).
    pub(crate) fn sheet_drag_offset_for_panel(&self, panel: PanelKind) -> f32 {
        match panel {
            PanelKind::Library => self.sheet_drag_offset(ModalKind::LibraryPanel),
            PanelKind::Download => self.sheet_drag_offset(ModalKind::DownloadSheet),
            PanelKind::Migrate => self.sheet_drag_offset(ModalKind::Migrate),
            PanelKind::ReaderSettings => self.sheet_drag_offset(ModalKind::ReaderSheet),
            PanelKind::Jump => self.sheet_drag_offset(self.jump_modal_kind()),
            PanelKind::PlayerSettings => 0.0,
        }
    }

    /// The `ModalKind` currently represented by `jump_open`.
    pub(crate) fn jump_modal_kind(&self) -> ModalKind {
        if let Some(k) = self.pick_kind() {
            k
        } else if self.versions_open() {
            ModalKind::Versions
        } else if self.subtitles_open() {
            ModalKind::Subtitles
        } else {
            ModalKind::Jump
        }
    }

    /// True while a grabber sheet is springing back to rest or gliding off-screen to dismiss.
    pub(crate) fn sheet_drag_animating(&self) -> bool {
        self.sheet_drag.kind.is_some() && !self.sheet_drag.active && (self.sheet_drag.dismissing || self.sheet_drag.y > 0.0)
    }

    /// The topmost open phone bottom sheet that displays a grabber handle: `(kind, resting_panel, header_h)`.
    /// Returns `None` when an alert/dialog/popover sits above it or when the panel is hung on a wide/desktop screen.
    pub(crate) fn active_grabber_sheet(&self) -> Option<(ModalKind, Rect, f32)> {
        if self.history_dialog_rects().is_some()
            || self.torrentio_notice_rects().is_some()
            || self.lan_qr_rects().is_some()
            || self.offline_qr_rects().is_some()
            || self.restore_dest_rects().is_some()
            || self.offline_qr_restore_rects().is_some()
            || self.ble_nearby_rects().is_some()
            || self.tracking_alert_rects().is_some()
            || self.addon_dialog_rects().is_some()
            || self.choice_menu.is_some()
            || self.cover_menu.is_some()
        {
            return None;
        }
        let d = self.density;
        let rest_of = |panel: Rect, kind: ModalKind| {
            let off = self.sheet_drag_offset(kind);
            Rect::new(panel.x, panel.y - off, panel.w, panel.h)
        };
        if self.jump_open {
            let l = self.jump_layout()?;
            if !l.hung && l.bar.is_some() {
                let kind = self.jump_modal_kind();
                return Some((kind, rest_of(l.panel, kind), l.head.h.max(glass_parts::SHEET_BAR_DP * d)));
            }
            return None;
        }
        if self.screen == Screen::Player {
            return None;
        }
        if self.screen == Screen::Reader {
            if self.reader_sheet_open && !self.desktop {
                let r = self.reader_sheet_rect();
                return Some((ModalKind::ReaderSheet, rest_of(r, ModalKind::ReaderSheet), self.reader_sheet_head()));
            }
            return None;
        }
        if self.screen == Screen::MangaDetail && self.title_menu == Some(TitleMenu::Download) && !self.selecting_chapters() {
            let s = self.dl_sheet()?;
            if s.bar.is_some() || (!self.desk_title() && !self.pop_glass()) {
                return Some((ModalKind::DownloadSheet, rest_of(s.sheet, ModalKind::DownloadSheet), glass_parts::SHEET_BAR_DP * d));
            }
            return None;
        }
        if let Some(f) = self.title_info_frame() {
            if !f.hung {
                return Some((ModalKind::TitleInfo, rest_of(f.panel, ModalKind::TitleInfo), f.head.h));
            }
            return None;
        }
        if let Some((kind, l)) = self.tracking_sheet_layout() {
            if !l.hung && l.bar.is_some() {
                return Some((kind, rest_of(l.panel, kind), l.head.h.max(glass_parts::SHEET_BAR_DP * d)));
            }
            return None;
        }
        if self.lib_sheet_open {
            if let Some(p) = self.lib_panel() {
                if p.bar.is_some() {
                    return Some((ModalKind::LibraryPanel, rest_of(p.panel, ModalKind::LibraryPanel), glass_parts::SHEET_BAR_DP * d));
                }
                return None;
            }
            let h = 372.0 * d + self.bot_ins;
            return Some((ModalKind::LibraryPanel, Rect::new(0.0, self.height - h, self.width, h), 48.0 * d));
        }
        if self.migrate_confirm.is_some() {
            let r = self.migrate_panel();
            return Some((ModalKind::Migrate, rest_of(r, ModalKind::Migrate), glass_parts::SHEET_BAR_DP * d));
        }
        None
    }

    fn sheet_scroll_y(&self, kind: ModalKind) -> f32 {
        match kind {
            ModalKind::TitleInfo => self.title_info_modal.as_ref().map_or(0.0, |m| m.scroll_y),
            ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch | ModalKind::TrackSignIn => self.tracking_scroll(),
            ModalKind::ReaderSheet => self.reader_sheet_scroll,
            ModalKind::Jump | ModalKind::Versions | ModalKind::Subtitles | ModalKind::PickLoading | ModalKind::PickList | ModalKind::PickFailed | ModalKind::LanguageList => self.jump_scroll,
            _ => 0.0,
        }
    }

    fn sheet_max_scroll(&self, kind: ModalKind) -> f32 {
        match kind {
            ModalKind::TitleInfo => self.title_info_modal.as_ref().map_or(0.0, |m| m.max_scroll),
            ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch | ModalKind::TrackSignIn => self.tracking_max_scroll(),
            ModalKind::ReaderSheet => self.reader_sheet_max_scroll(),
            ModalKind::Jump | ModalKind::Versions | ModalKind::Subtitles | ModalKind::PickLoading | ModalKind::PickList | ModalKind::PickFailed | ModalKind::LanguageList => self.jump_max_scroll(),
            _ => 0.0,
        }
    }

    /// Starts tracking a potential downward swipe-to-dismiss on touch-down.
    pub(crate) fn sheet_drag_begin(&mut self, x: f32, y: f32) {
        let Some((mk, rest_panel, head_h)) = self.active_grabber_sheet() else {
            self.sheet_drag = SheetDrag::default();
            return;
        };
        if self.sheet_drag.kind != Some(mk) {
            self.sheet_drag = SheetDrag::default();
        }
        let cur_top = rest_panel.y + self.sheet_drag.y;
        let hit_slop = 12.0 * self.density;
        let on_sheet = x >= rest_panel.x
            && x <= rest_panel.x + rest_panel.w
            && y >= cur_top - hit_slop
            && y <= cur_top + rest_panel.h;
        if on_sheet {
            self.sheet_drag.kind = Some(mk);
            self.sheet_drag.panel_h = rest_panel.h;
            self.sheet_drag.from_header = y <= cur_top + head_h;
            self.sheet_drag.vel = 0.0;
            self.sheet_drag.dismissing = false;
            self.sheet_drag.active = self.sheet_drag.y > 0.5;
        } else {
            self.sheet_drag.active = false;
            self.sheet_drag.from_header = false;
        }
    }

    /// Feeds touch-move into the active grabber sheet. Returns `true` when the downward sheet drag
    /// consumed this delta (suppressing inner list/body scroll).
    pub(crate) fn sheet_drag_move(&mut self, start_x: f32, start_y: f32, x: f32, y: f32, dy: f32) -> bool {
        let Some(mk) = self.sheet_drag.kind else {
            return false;
        };
        if self.active_grabber_sheet().is_none_or(|(cur, _, _)| cur != mk) {
            self.sheet_drag = SheetDrag::default();
            return false;
        }
        if self.seg_drag_active {
            return false;
        }
        if mk == ModalKind::TitleInfo && self.title_info_modal.as_ref().is_some_and(|tm| matches!(tm.carousel_drag, 11..=14)) {
            return false;
        }
        if !self.sheet_drag.active {
            let vertical = (y - start_y).abs() >= (x - start_x).abs() * 0.9;
            let downward = dy > 0.0 && (!self.sheet_drag.from_header || (y - start_y) > 0.0);
            let at_top = self.sheet_scroll_y(mk) <= 0.5;
            if vertical && downward && (self.sheet_drag.from_header || at_top) {
                self.sheet_drag.active = true;
                if mk == ModalKind::TitleInfo {
                    if let Some(tm) = self.title_info_modal.as_mut() {
                        tm.carousel_drag = 0;
                        tm.scroll_vel = 0.0;
                    }
                }
            } else {
                return false;
            }
        }
        let next = self.sheet_drag.y + dy;
        if next <= 0.0 {
            self.sheet_drag.y = 0.0;
            if !self.sheet_drag.from_header && self.sheet_max_scroll(mk) > 0.5 && dy < 0.0 {
                // Reversed upward from the top of a scrollable sheet: smoothly hand back to body scroll.
                self.sheet_drag.active = false;
                return false;
            }
            return true;
        }
        self.sheet_drag.y = next;
        true
    }

    /// Completes a sheet drag on touch-up: dismisses (gliding off-screen or immediately) when pulled
    /// past threshold or flicked down, else springs smoothly back to rest. Returns `true` if a drag was handled.
    pub(crate) fn sheet_drag_end(&mut self, vel_y: f32, db: &MangaDb) -> bool {
        let Some(mk) = self.sheet_drag.kind else {
            return false;
        };
        let was_active = std::mem::take(&mut self.sheet_drag.active);
        self.sheet_drag.from_header = false;
        if !was_active && self.sheet_drag.y <= 0.5 {
            self.sheet_drag = SheetDrag::default();
            return false;
        }
        if self.sheet_drag.y <= 0.5 {
            self.sheet_drag = SheetDrag::default();
            return was_active;
        }
        let d = self.density;
        let thresh = (self.sheet_drag.panel_h * 0.24).clamp(72.0 * d, 150.0 * d);
        let flick_down = vel_y >= 550.0 * d && self.sheet_drag.y >= 20.0 * d;
        let flick_up = vel_y <= -300.0 * d;
        let should_dismiss = !flick_up && (self.sheet_drag.y >= thresh || flick_down);
        if should_dismiss {
            let needs_db_close = matches!(mk, ModalKind::Versions)
                && self.pre_pick.is_none()
                && self.player.as_ref().is_some_and(|p| p.current.is_none() && !p.started);
            if needs_db_close || self.reduced_motion() {
                self.dismiss_grabber_sheet(mk, db);
            } else {
                self.sheet_drag.dismissing = true;
                self.sheet_drag.vel = vel_y.max(2400.0 * d);
            }
        } else {
            self.sheet_drag.dismissing = false;
            self.sheet_drag.vel = vel_y.min(0.0);
        }
        true
    }

    /// Advances the sheet spring-back or slide-off-screen dismiss animation by `dt` seconds.
    pub(crate) fn step_sheet_drag(&mut self, dt: f32) {
        let Some(mk) = self.sheet_drag.kind else {
            return;
        };
        if self.active_grabber_sheet().is_none_or(|(cur, _, _)| cur != mk) {
            self.sheet_drag = SheetDrag::default();
            return;
        }
        if self.sheet_drag.active {
            return;
        }
        if self.sheet_drag.dismissing {
            let d = self.density;
            let target = self.sheet_drag.panel_h + 24.0 * d;
            self.sheet_drag.vel = (self.sheet_drag.vel + 4200.0 * d * dt).max(2400.0 * d);
            self.sheet_drag.y += self.sheet_drag.vel * dt;
            if self.sheet_drag.y >= target {
                self.finish_sheet_dismiss_no_db();
            }
        } else if self.sheet_drag.y > 0.0 {
            // Critically damped spring (zeta ~ 1.0) snaps back crisply with zero bounce.
            let acc = -380.0 * self.sheet_drag.y - 39.0 * self.sheet_drag.vel;
            self.sheet_drag.vel += acc * dt;
            self.sheet_drag.y += self.sheet_drag.vel * dt;
            if self.sheet_drag.y <= 0.5 && self.sheet_drag.vel.abs() < 25.0 * self.density || self.sheet_drag.y < 0.0 {
                self.sheet_drag = SheetDrag::default();
            }
        } else {
            self.sheet_drag = SheetDrag::default();
        }
    }

    /// Immediately finishes an in-flight swipe-down dismiss without needing `&MangaDb`.
    pub(crate) fn finish_sheet_dismiss_no_db(&mut self) {
        let Some(mk) = self.sheet_drag.kind else {
            self.sheet_drag = SheetDrag::default();
            return;
        };
        match mk {
            ModalKind::TitleInfo => self.close_title_info_modal(),
            ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch | ModalKind::TrackSignIn => {
                self.tracking_panel_dismiss();
            }
            ModalKind::LibraryPanel => self.lib_sheet_open = false,
            ModalKind::ReaderSheet => self.reader_sheet_open = false,
            ModalKind::DownloadSheet => self.close_title_menu(),
            ModalKind::Migrate => self.migrate_confirm = None,
            ModalKind::Jump | ModalKind::Versions | ModalKind::Subtitles | ModalKind::PickLoading | ModalKind::PickList | ModalKind::PickFailed | ModalKind::LanguageList => {
                self.close_jump_list();
            }
            _ => {}
        }
        self.clear_swiped_pop_ghost();
        self.sheet_drag = SheetDrag::default();
    }

    fn dismiss_grabber_sheet(&mut self, mk: ModalKind, db: &MangaDb) {
        match mk {
            ModalKind::Jump | ModalKind::Versions | ModalKind::Subtitles | ModalKind::PickLoading | ModalKind::PickList | ModalKind::PickFailed | ModalKind::LanguageList => {
                self.dismiss_jump_list(db);
                self.clear_swiped_pop_ghost();
                self.sheet_drag = SheetDrag::default();
            }
            _ => {
                self.sheet_drag.kind = Some(mk);
                self.finish_sheet_dismiss_no_db();
            }
        }
    }

    /// Prevents a swiped-down `grow` panel from teleporting back to its anchor button to replay a shrink ghost.
    fn clear_swiped_pop_ghost(&mut self) {
        self.pop_ghost = None;
        self.motion.pop.x = 0.0;
        self.motion.pop.to = 0.0;
        self.motion.pop.v = 0.0;
    }
}
