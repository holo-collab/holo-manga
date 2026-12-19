//! What is open over the page decides, in one place, what the page behind may feel. Every
//! sheet, panel, menu and question reports its shape here (`modal_rect`); while one is open:
//! nothing under it lights up, is pressed, held or scrolled, a touch inside its shape that
//! lands on an empty part does nothing, and a touch outside it only closes it. A new sheet
//! gets all of this by adding its shape to `modal_rect`.
//!
//! Also here: the strip along each side edge that the phone keeps for its own Back gesture.

use super::*;

use holo_glass::modal::GESTURE_STRIP_DP;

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
            return Some((ModalKind::LibraryPanel, Rect::new(0.0, self.height - h, self.width, h)));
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
    }
}
