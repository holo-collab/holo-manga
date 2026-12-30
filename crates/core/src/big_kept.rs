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
pub struct KeptState {
    /// The control that opened the panel now open: the highlight goes back to it when the panel
    /// closes.
    pub(crate) opener: Option<(u64, Rect)>,
    /// The tracking panel that was open at the last look, and what was lit under each panel
    /// opened over another (the page, a summary, a tracker's page): B comes back to it.
    pub(crate) track_panel: Option<ModalKind>,
    pub(crate) track_under: Vec<(Option<ModalKind>, Option<u64>, Rect)>,
}

/// How much of the band an Up or Down press with nothing further scrolls (the engine's share).
const SCROLL_SHARE: f32 = 0.6;
/// How far the frame keeps from the band's edge, at 800 high.
const MARGIN: f32 = 20.0;

/// The part of `a` that is also in `b` (a sliver when they only touch).
fn overlap(a: Rect, b: Rect) -> Rect {
    let (x0, x1) = (a.x.max(b.x), (a.x + a.w).min(b.x + b.w));
    let (y0, y1) = (a.y.max(b.y), (a.y + a.h).min(b.y + b.h));
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

fn centre(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

/// One control followed through scrolls. The band cuts a control's rect, so only an edge the
/// band does not cut says where the control is in the page; a cut edge only says the control
/// goes at least that far.
#[derive(Clone, Copy, Debug)]
struct Track {
    x: f32,
    w: f32,
    top: Option<f32>,
    bottom: Option<f32>,
}

impl Track {
    fn of(r: Rect, pos: f32, band: (f32, f32)) -> Track {
        Track {
            x: r.x,
            w: r.w,
            top: (r.y > band.0 + 0.5).then_some(r.y + pos),
            bottom: (r.y + r.h < band.1 - 0.5).then_some(r.y + r.h + pos),
        }
    }

    /// How far a candidate (a rect on the screen, the page scrolled to `pos`) is from being this
    /// control: 0 for a match.
    fn mismatch(&self, c: Rect, pos: f32, band: (f32, f32)) -> f32 {
        if (c.x - self.x).abs() > 2.0 || (c.w - self.w).abs() > 2.0 {
            return f32::MAX;
        }
        let (ctop, cbot) = (c.y + pos, c.y + c.h + pos);
        let top_cut = c.y <= band.0 + 0.5;
        let bottom_cut = c.y + c.h >= band.1 - 0.5;
        let mut m = 0.0;
        if let Some(t) = self.top {
            m += if top_cut { (t - ctop).max(0.0) } else { (t - ctop).abs() };
        }
        if let Some(b) = self.bottom {
            m += if bottom_cut { (cbot - b).max(0.0) } else { (cbot - b).abs() };
        }
        if self.top.is_none() && self.bottom.is_none() {
            return f32::MAX;
        }
        m
    }

    fn find(&mut self, fresh: &[Target], pos: f32, band: (f32, f32)) -> Option<Target> {
        let best = fresh.iter().min_by(|a, b| self.mismatch(a.rect, pos, band).total_cmp(&self.mismatch(b.rect, pos, band)))?;
        if self.mismatch(best.rect, pos, band) >= 2.0 {
            return None;
        }
        let now = Track::of(best.rect, pos, band);
        self.top = now.top.or(self.top);
        self.bottom = now.bottom.or(self.bottom);
        Some(*best)
    }
}

impl AppState {
    /// The page's visible band: from under the header to above the hints strip.
    pub(crate) fn kept_band(&self) -> (f32, f32) {
        // The first-start guide scrolls its content between its band and its buttons.
        if matches!(self.screen, Screen::Setup(_)) {
            let l = self.setup_layout();
            return (l.view_top, l.view_bottom);
        }
        (self.header_bottom(), self.height - self.bot_ins)
    }

    /// A tracking sheet, a search or a sign-in is the open panel and its rows are what scrolls.
    fn tracking_list_open(&self) -> bool {
        matches!(self.modal_shape().map(|m| m.0), Some(ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch))
    }

    /// Where the open panel's list, or else the page, is scrolled to now.
    pub(crate) fn kept_scroll_pos(&self) -> f32 {
        if self.jump_open {
            self.jump_scroll
        } else if self.player.as_ref().is_some_and(|p| p.drawer_open) {
            self.player.as_ref().map_or(0.0, |p| p.drawer_scroll)
        } else if self.tracking_list_open() {
            self.tracking_scroll()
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
        } else if self.tracking_list_open() {
            self.tracking_max_scroll()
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
                    add(self.card_row_rect(Rect::new(x, top + y, cw, rh)), &mut out);
                }
            }
            Screen::Categories => {
                let rh = 58.0 * d;
                for i in 0..self.categories.len() {
                    let (x, cw, y) = self.deep_cell(i, rh);
                    // The bin: the row's last 56 dp, as far as the drawn card goes.
                    let card = self.card_row_rect(Rect::new(x, top + y, cw, rh));
                    add(overlap(Rect::new(x + cw - 56.0 * d, top + y, 56.0 * d, rh), card), &mut out);
                }
            }
            Screen::MigrateSource => {
                let (all_h, hdr_h, rh, tick) = (MIGRATE_ALL_ROW_H * d, self.migrate_source_header_h(), 68.0 * d, 82.0 * d);
                add(self.card_row_rect(Rect::new(0.0, top, w, all_h)), &mut out);
                if hdr_h > all_h + 1.0 {
                    add(self.card_row_rect(Rect::new(0.0, top + all_h, w, hdr_h - all_h)), &mut out);
                }
                for i in 0..self.migrate_source_mangas().len() {
                    let y = top + hdr_h + i as f32 * rh;
                    let card = self.card_row_rect(Rect::new(0.0, y, w, rh));
                    add(overlap(Rect::new(0.0, y, w - tick, rh), card), &mut out);
                    add(overlap(Rect::new(w - tick, y, tick, rh), card), &mut out);
                }
                if !self.migrate_selected.is_empty() {
                    let bar = self.bulk_bar_top();
                    add(Rect::new(0.0, bar, w * 0.5, 64.0 * d), &mut bars);
                    add(Rect::new(w * 0.5, bar, w * 0.5, 64.0 * d), &mut bars);
                }
            }
            Screen::MigrateList => {
                let (sec, rh, tick) = (34.0 * d, 64.0 * d, 82.0 * d);
                for i in 0..self.migrate_sources().len() {
                    let y = top + sec + i as f32 * rh;
                    let card = self.card_row_rect(Rect::new(0.0, y, w, rh));
                    add(overlap(Rect::new(0.0, y, w - tick, rh), card), &mut out);
                    add(overlap(Rect::new(w - tick, y, tick, rh), card), &mut out);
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
            Screen::MigrateTargets => {
                let top = self.header_bottom() - self.scroll_y;
                for (ry, rh, row) in self.migrate_targets_layout() {
                    let y = top + ry;
                    match row {
                        MigrateTargetRow::SearchBar => {
                            add(self.migrate_targets_search_rect(), &mut out);
                        }
                        MigrateTargetRow::FilterBar => {
                            for (c, _, _) in self.migrate_targets_filter_chips() {
                                add(c, &mut out);
                            }
                        }
                        MigrateTargetRow::QuickBar => {
                            for c in self.migrate_targets_quick_chips() {
                                add(c, &mut out);
                            }
                        }
                        MigrateTargetRow::HiddenSelected(_) => {
                            add(self.card_row_rect(Rect::new(0.0, top + ry, w, rh)), &mut out);
                        }
                        MigrateTargetRow::Section(_) | MigrateTargetRow::Empty => {}
                        MigrateTargetRow::Selected { .. } | MigrateTargetRow::Unselected { .. } => {
                            add(self.card_row_rect(Rect::new(0.0, y, w, rh)), &mut out);
                        }
                    }
                }
                add(Rect::new(0.0, self.bulk_bar_top(), w, 64.0 * d), &mut bars);
            }
            Screen::BulkMigrate => {
                let rh = BULK_ROW_H * d;
                if let Some(b) = self.bulk.as_ref() {
                    for (i, it) in b.items.iter().enumerate() {
                        if matches!(it.state, BulkState::Migrating | BulkState::Done) {
                            continue;
                        }
                        let y = top + i as f32 * rh;
                        let card = self.card_row_rect(Rect::new(0.0, y, w, rh));
                        add(overlap(Rect::new(0.0, y, 56.0 * d, rh), card), &mut out);
                        add(overlap(Rect::new(56.0 * d, y, w - 56.0 * d, rh), card), &mut out);
                    }
                }
                let bar = self.bulk_bar_top();
                add(Rect::new(0.0, bar, w * 0.5, 64.0 * d), &mut bars);
                add(Rect::new(w * 0.5, bar, w * 0.5, 64.0 * d), &mut bars);
            }
            // The row's Install or Update control is its own target. The row still opens details,
            // so the controller can move directly to the action without turning a row selection
            // into an install. Installed rows also keep their separate three dots target.
            Screen::Main(MainTab::Browse) if self.browse_subtab == BrowseSubTab::Extensions => {
                let page_top = self.page_top();
                let list = self.filtered_repo_extensions();
                let counts = if self.glass_page() { Self::ext_group_counts(&self.filtered_repo_extensions_counted()) } else { (0, 0) };
                let start = self.ext_list_start();
                for (i, ext) in list.iter().enumerate() {
                    let (fx, fw) = self.ext_item_frame(i, counts);
                    let row_top = start + self.ext_item_y(i, counts);
                    if ext.installed_code == 0 || ext.has_update() {
                        let (main, _) = self.ext_row_buttons(fx, fw, row_top, ext.installed_code > 0);
                        add(Rect::new(main.x, main.y + page_top - self.scroll_y, main.w, main.h), &mut out);
                    }
                    if ext.installed_code > 0 {
                        let (_, more) = self.ext_row_buttons(fx, fw, row_top, true);
                        let Some(m) = more else { continue };
                        let (px, py) = (((44.0 * d - m.w) * 0.5).max(0.0), ((44.0 * d - m.h) * 0.5).max(0.0));
                        add(Rect::new(m.x - px, m.y - py + page_top - self.scroll_y, m.w + 2.0 * px, m.h + 2.0 * py), &mut out);
                    }
                }
            }
            Screen::Extensions => {
                if let Some(p) = self.official_repo_rect() {
                    add(p, &mut out);
                }
                for i in 0..self.repos.len() {
                    add(self.repo_edit_rect(i), &mut out);
                    add(self.repo_refresh_rect(i), &mut out);
                    add(self.repo_remove_rect(i), &mut out);
                }
            }
            Screen::Translations => {
                for i in 0..self.translate_runs.len() {
                    add(self.card_row_rect(self.tl_run_rect(i)), &mut out);
                }
            }
            Screen::Statistics => {
                let lay = self.statistics_layout();
                for (_, r) in lay.media_pills {
                    add(r, &mut out);
                }
                for (_, r) in lay.range_pills {
                    add(r, &mut out);
                }
                for (_, r) in lay.device_pills {
                    add(r, &mut out);
                }
                for (_, r) in lay.daily_metric_pills {
                    add(r, &mut out);
                }
                for (_, r) in lay.titles_sort_pills {
                    add(r, &mut out);
                }
                if let Some(r) = lay.titles_see_all {
                    add(r, &mut out);
                }
                for (_, r) in lay.title_rows {
                    add(r, &mut out);
                }
                if let Some(r) = lay.genres_see_all {
                    add(r, &mut out);
                }
                if let Some(r) = lay.sources_see_all {
                    add(r, &mut out);
                }
                if self.stats_ui.snapshot.devices.len() > 1 {
                    for (_, r) in lay.device_rows {
                        add(r, &mut out);
                    }
                }
            }
            Screen::StatisticsList(kind) => {
                let lay = self.statistics_list_layout(*kind);
                for (_, r) in lay.sort_pills {
                    add(r, &mut out);
                }
                for (_, r) in lay.rows {
                    add(r, &mut out);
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
                        add(self.card_row_rect(Rect::new(0.0, top + i as f32 * rh, w, rh)), &mut out);
                    }
                }
            }
            Screen::TranslateLanguages => {
                let rh = TL_MODEL_ROW_H * d;
                for i in 0..self.translate_language_rows().len() {
                    add(self.card_row_rect(Rect::new(0.0, top + i as f32 * rh, w, rh)), &mut out);
                }
            }
            Screen::Downloads => {
                if let Some((clear, retry_all)) = self.downloads_header_actions() {
                    add(clear, &mut out);
                    add(retry_all, &mut out);
                }
                for at in self.downloads_view().rows.iter() {
                    if let (DlRow::Job(_), Some(p)) = (&at.row, self.download_job_parts_at(at)) {
                        add(p.row, &mut out);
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
        let (top, bottom) = self.kept_band();
        // The guide's Skip is above its content and its buttons are under it: neither scrolls.
        if matches!(self.screen, Screen::Setup(_)) && r.y + r.h > bottom + 0.5 {
            return true;
        }
        // A list left of the page's own frame (the section list beside a wide window's pane)
        // stays put while the pane scrolls.
        r.x + r.w <= 0.5 ||
        r.y < top - 0.5 || (self.modal_shape().is_none() && self.kept_extra_spots().1.iter().any(|b| [*b, self.kept_inset(*b)].iter().any(|b| b.x == r.x && b.y == r.y && b.w == r.w && b.h == r.h)))
    }

    /// A control's box, window positions, kept off the window's side edges by the page margin:
    /// the frame is drawn inside the box, and a row or button that runs to the edge would
    /// have its frame cut off or touching it. A box already inside the margin is unchanged.
    pub(crate) fn kept_inset(&self, r: Rect) -> Rect {
        let m = ui_parts::MARGIN_DP * self.density;
        let (x0, x1) = (r.x.max(m), (r.x + r.w).min(self.window_w() - m));
        if x0 == r.x && x1 == r.x + r.w {
            r
        } else if x1 - x0 >= 1.0 {
            Rect::new(x0, r.y, x1 - x0, r.h)
        } else {
            r
        }
    }

    /// What the highlight can sit on over any page: the hover spots (window positions), or
    /// only those inside the open panel. The Back button comes last so the first thing lit is
    /// the page's first row. The same control keeps its id as the page scrolls.
    pub(crate) fn kept_spot_targets(&self) -> Vec<Target> {
        let shift = self.frame_shift();
        let modal = self.modal_shape();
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
            let window = self.kept_inset(Rect::new(r.x + shift, r.y, r.w, r.h));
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
            // A control measured twice can differ by a rounding, and layout values often sit
            // exactly on a whole or half pixel: positions go on a grid of two pixels whose
            // edges fall between the usual values.
            let q = |v: f32| ((v + 0.4142) / 2.0).floor() as i32;
            (key, q(window.x), q(window.w), q(y), q(window.h)).hash(&mut h);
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
        let own = |x: f32, y: f32| self.hover_spot_at(x, y).is_none_or(|s| s.rect == rect || self.kept_inset(s.rect) == rect);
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
        // desktop's wheel does the same). A wish shorter than that, on the page itself, is
        // set straight (the page's own range holds it).
        let min = 10.0 * self.density * 1.2 + 1.0;
        if dy.abs() < min && !self.modal_open() {
            self.scroll_y = (self.scroll_y - dy).clamp(0.0, self.max_scroll.max(0.0));
            self.fling_vel = 0.0;
            return self.kept_scroll_pos() - before;
        }
        let travel = if dy.abs() < min { min * if dy < 0.0 { -1.0 } else { 1.0 } } else { dy };
        self.on_touch(0, x, y, now_ms, db);
        self.on_touch(1, x, y + travel, now_ms, db);
        // The one move is made at one instant, so its "speed" is meaningless; the lift-off must
        // carry none. (The release only trusts a stated speed of the same sign as the last one
        // it measured, so a move toward later content, whose speed is negative, kept its own.)
        self.touch.vel_y = 0.0;
        self.touch.vel_x = 0.0;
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
    fn kept_settle(&mut self, t0: Target, now_ms: u64, db: &MangaDb) {
        let band = self.kept_band();
        let (top, bottom) = band;
        let pad = MARGIN * self.bs_scale();
        let mut t = t0;
        let mut track = Track::of(t.rect, self.kept_scroll_pos(), band);
        // How much of the control the band hides is not known, so while it is cut each go
        // is twice the one before.
        let mut grow = 1.0f32;
        for _ in 0..24 {
            let pos = self.kept_scroll_pos();
            // With both edges known the control's real place is known, cut or not.
            let known = matches!((track.top, track.bottom), (Some(_), Some(_)));
            let r = match (track.top, track.bottom) {
                (Some(a), Some(b)) => Rect::new(t.rect.x, a - pos, t.rect.w, b - a),
                _ => t.rect,
            };
            if self.modal_shape().is_none() && self.kept_is_pinned(Rect::new(t.rect.x - self.frame_shift(), t.rect.y, t.rect.w, t.rect.h)) {
                break;
            }
            let cut_top = !known && r.y <= top + 0.5;
            let cut_bottom = !known && r.y + r.h >= bottom - 0.5;
            let over_bottom = r.y + r.h + pad - bottom;
            let over_top = top + pad - r.y;
            let max = self.kept_scroll_max();
            // Which way to scroll, and how much is wanted at least.
            let (show_top, amount) = if cut_top || (over_top > 0.0 && (over_bottom <= 0.0 || r.h + 2.0 * pad > bottom - top)) {
                // Above the band, or taller than it: show its top.
                if pos <= 0.5 {
                    break;
                }
                (true, over_top.max(0.0))
            } else if cut_bottom || over_bottom > 0.0 {
                if pos >= max - 0.5 {
                    break;
                }
                (false, over_bottom.max(0.0))
            } else {
                break;
            };
            let amount = if cut_top || cut_bottom {
                let g = grow;
                grow *= 2.0;
                (amount.max(pad) * g).min(bottom - top)
            } else {
                amount
            };
            let want = if show_top { amount } else { -amount };
            // Scrolling up asks for a downward finger.
            let moved = self.kept_scroll_by(want, now_ms, db);
            if moved.abs() < 0.5 {
                break;
            }
            let fresh = self.kept_spot_targets();
            match track.find(&fresh, self.kept_scroll_pos(), band) {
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
        let Some(cur) = cur else {
            let (top, bottom) = self.kept_band();
            self.kept_scroll_by(-sign * SCROLL_SHARE * (bottom - top), now_ms, db);
            return;
        };
        // Nothing that way on the screen: scroll until a control lies that way (a very tall
        // control can take more than one go) or the page ends.
        let (top, bottom) = self.kept_band();
        let (shift, modal) = (self.frame_shift(), self.modal_shape().is_some());
        let start = self.kept_scroll_pos();
        let band = (top, bottom);
        let in_page = |r: Rect, at: f32| Rect::new(r.x, r.y + at, r.w, r.h);
        let from = in_page(cur.rect, start);
        let mut track = Track::of(cur.rect, start, band);
        let mut same: Option<Target> = None;
        for _ in 0..12 {
            let moved = self.kept_scroll_by(-sign * SCROLL_SHARE * (bottom - top), now_ms, db);
            if moved.abs() < 0.5 {
                break;
            }
            let after = self.kept_scroll_pos();
            let fresh = self.kept_spot_targets();
            // The control we were on may still show (a tall one, cut by the band): it is not
            // "the next one".
            same = track.find(&fresh, after, band);
            // Compare where things are in the page, not on the screen: a control cut by the
            // band is not what the scroll brought, and controls that never scroll are not either.
            let others: Vec<Target> = fresh
                .iter()
                .filter(|t| {
                    let r = t.rect;
                    let cut = if d == Dir::Down { r.y <= top + 0.5 } else { r.y + r.h >= bottom - 0.5 };
                    Some(t.id) != same.map(|s| s.id) && (modal || (!cut && !self.kept_is_pinned(Rect::new(r.x - shift, r.y, r.w, r.h))))
                })
                .copied()
                .collect();
            let rects: Vec<Rect> = others.iter().map(|t| in_page(t.rect, after)).collect();
            if let Some(i) = big_nav::step(from, d, &rects) {
                let t = others[i];
                self.kept_focus_on(t);
                self.kept_settle(t, now_ms, db);
                return;
            }
        }
        // Nothing came into view that way: stay on the control, showing it whole.
        let fresh = self.kept_spot_targets();
        // The control we were on may have scrolled out of the band altogether (a page whose
        // buttons are fixed under its content): the highlight goes to the nearest control
        // that shows rather than stay on one nobody can see.
        let on = same
            .or_else(|| track.find(&fresh, self.kept_scroll_pos(), band))
            .or_else(|| Self::kept_same_control(cur.rect, self.kept_scroll_pos() - start, &fresh));
        if let Some(t) = on {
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
                    let was_open = self.modal_open();
                    self.kept_tap(t.rect, now_ms, db);
                    self.kept_after_panel(was_open, t);
                    true
                }
                None => false,
            },
            // A tracker's page: Y opens its three-dots menu from wherever the highlight is.
            PadButton::Y if self.modal_shape().is_some_and(|m| m.0 == ModalKind::TrackDetail) && self.tracking_dots_rect().is_some() => {
                let dots = self.tracking_dots_rect().unwrap_or_default();
                let was_open = self.modal_open();
                self.kept_tap(Rect::new(dots.x + self.frame_shift(), dots.y, dots.w, dots.h), now_ms, db);
                self.kept_after_panel(was_open, Target { id: self.big.focus.unwrap_or(0), rect: self.big.focus_rect });
                true
            }
            PadButton::Y => match self.big_focus_target() {
                Some(t) => {
                    self.kept_hold(t.rect, now_ms, db);
                    true
                }
                None => false,
            },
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

    /// A press may have opened or closed a panel: remember what opened it, and when it has
    /// closed put the highlight back on that control (not on whatever lies nearest the list).
    /// The frame is drawn inside the control's box: on a kept page and on a panel from the
    /// normal interface (their rows can touch the window's edge). Big pages and the
    /// side menu and option lists have their own parts and keep the frame outside.
    pub fn big_frame_inside(&self) -> bool {
        match self.big_layer() {
            Some(_) => false,
            None => self.big_page() == Some(BigPage::Kept) || (self.big_on() && self.modal_open()),
        }
    }

    pub(crate) fn kept_after_panel(&mut self, was_open: bool, pressed: Target) {
        let open = self.modal_open();
        if open && !was_open {
            self.big.kept.opener = Some((pressed.id, pressed.rect));
        } else if was_open && !open {
            if let Some((id, rect)) = self.big.kept.opener.take() {
                self.big.focus = Some(id);
                self.big.focus_rect = rect;
            }
        }
    }

    pub(crate) fn bs_kept_hints(&self) -> Vec<(PadButton, &'static str)> {
        if self.modal_shape().is_some_and(|m| m.0 == ModalKind::TrackDetail) && self.choice_menu.is_none() {
            return vec![(PadButton::A, "Select"), (PadButton::B, "Back"), (PadButton::Y, "Options")];
        }
        vec![(PadButton::A, "Select"), (PadButton::B, "Back")]
    }

    pub(crate) fn bs_kept_scroll_room(&self) -> ScrollRoom {
        let (top, bottom) = self.kept_band();
        ScrollRoom { max: self.kept_scroll_max(), area: Rect::new(0.0, top, self.window_w(), bottom - top) }
    }
}
