//! The mouse resting on a button, on the desktop: which spots can be clicked (for the hand
//! pointer and a light highlight) and, for buttons that are only an icon, what they do.

/// A tooltip naming the search key: Ctrl+F, or ⌘F on a Mac.
macro_rules! find_tip {
    ($s:literal) => {
        if cfg!(target_os = "macos") { concat!($s, " (⌘F)") } else { concat!($s, " (Ctrl+F)") }
    };
}

use super::*;

/// How long the pointer rests on a button before its tip shows.
const TIP_DELAY_MS: u64 = 500;

/// A place that does something when clicked. `tip` is empty for buttons that already say
/// what they do. `rect` is in window positions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoverSpot {
    pub rect: Rect,
    pub tip: &'static str,
}

impl AppState {
    /// The clickable spot under the pointer, if any, at window position (x, y).
    pub fn hover_spot_at(&self, x: f32, y: f32) -> Option<HoverSpot> {
        let d = self.density;
        let side = self.side_frame();
        if side > 0.0 && self.point_in_side_strip(x, y) && self.title_info_modal.is_none() {
            if self.rail_on() {
                // The upright bar has no words, so a hover names the tab it is over.
                let tab = self.rail_tab_at(x, y)?;
                let i = MainTab::ALL.iter().position(|t| *t == tab)?;
                return Some(HoverSpot { rect: self.rail_tab_rect(i), tip: self.tr(tab.label()) });
            }
            let (start, item) = self.sidebar_layout();
            let i = ((y - start) / item).floor();
            if y < start || i as usize >= MainTab::ALL.len() {
                return None;
            }
            let rect = if self.modern() {
                // Modern's rows are capsules inset in the column; the margin round one is not a button.
                let rect = self.side_row(i as usize);
                if !rect.contains(x, y) {
                    return None;
                }
                rect
            } else {
                Rect::new(8.0 * d, start + i * item, side - 16.0 * d, item)
            };
            return Some(HoverSpot { rect, tip: "" });
        }
        let lx = x - self.frame_shift();
        self.hover_spots_at_probe(Some((lx, y)))
            .into_iter()
            .find(|s| s.rect.contains(lx, y))
            .map(|s| HoverSpot { rect: Rect::new(s.rect.x + self.frame_shift(), s.rect.y, s.rect.w, s.rect.h), ..s })
    }

    /// Which corners of a lit rectangle (window positions) are the card's: a row with another
    /// light right above it is square on top, and one with another right under it square at
    /// the bottom, so a lit row in the middle of a Modern card is square and the first and
    /// last carry the card's corners. `(round top, round bottom)`.
    pub fn hover_wash_corners(&self, rect: Rect) -> (bool, bool) {
        let (d, cx) = (self.density, rect.x + rect.w * 0.5);
        // The side panel's rows are separate pills, not rows of one card: always round. So are
        // the rows of the two-column page's list.
        if self.point_in_side_strip(cx, rect.y + rect.h * 0.5) || cx < self.page_left_edge() + self.pane_left() {
            return (true, true);
        }
        let next_to = |y: f32| {
            self.hover_spot_at(cx, y).is_some_and(|n| n.rect != rect && (n.rect.x - rect.x).abs() < 1.5 && (n.rect.w - rect.w).abs() < 1.5)
        };
        (!next_to(rect.y - 2.0 * d), !next_to(rect.y + rect.h + 2.0 * d))
    }

    /// The pointer moved to (x, y). True when the spot under it changed, so the window
    /// redraws and changes the pointer's shape.
    pub fn on_pointer_hover(&mut self, x: f32, y: f32, now_ms: u64) -> bool {
        // Big-screen pages light only the highlight, never the pointer's spot.
        if self.big_owns_input() {
            return self.hover.take().is_some();
        }
        let spot = if self.desktop { self.hover_spot_at(x, y) } else { None };
        if spot.map(|s| s.rect) == self.hover.map(|(s, _)| s.rect) {
            return false;
        }
        self.hover = spot.map(|s| (s, now_ms));
        true
    }

    /// The light is on a spot that the page no longer has (a row was removed, rows moved):
    /// clears it. True when it did. The pointer's own place is looked at again by the caller.
    pub fn drop_stale_hover(&mut self) -> bool {
        let Some((s, _)) = self.hover else { return false };
        let (cx, cy) = (s.rect.x + s.rect.w * 0.5, s.rect.y + s.rect.h * 0.5);
        if self.hover_spot_at(cx, cy).is_some_and(|n| n.rect == s.rect) {
            return false;
        }
        self.hover = None;
        true
    }

    /// The tip to show and the button it belongs to, once the pointer has rested long enough.
    pub fn hover_tip(&self, now_ms: u64) -> Option<(&'static str, Rect)> {
        let (s, since) = self.hover?;
        (!s.tip.is_empty() && now_ms.saturating_sub(since) >= TIP_DELAY_MS).then_some((s.tip, s.rect))
    }

    /// The button under the pointer is waiting to show its tip, so keep drawing.
    pub fn hover_tip_pending(&self, now_ms: u64) -> bool {
        self.hover.is_some_and(|(s, since)| !s.tip.is_empty() && now_ms.saturating_sub(since) < TIP_DELAY_MS + 50)
    }

    /// Exact epoch-ms deadline when the hovered tooltip should appear, avoiding 60–120 Hz busy redraws.
    pub fn hover_tip_wake_ms(&self, now_ms: u64) -> Option<u64> {
        let (s, since) = self.hover?;
        if s.tip.is_empty() {
            return None;
        }
        let target = since.saturating_add(TIP_DELAY_MS);
        (now_ms < target).then_some(target)
    }

    /// This screen's clickable spots, in the page's own positions. Every rectangle comes from
    /// the same helper the click code uses (the header's parts, the row layouts, the sheets),
    /// so a wash sits exactly where a click acts. `probe` is the pointer, in page positions,
    /// when only the spot under it is wanted: long lists then work out one row, not all.
    #[cfg(test)]
    pub(crate) fn hover_spots(&self) -> Vec<HoverSpot> {
        self.hover_spots_at_probe(None)
    }

    pub(crate) fn hover_spots_at_probe(&self, probe: Option<(f32, f32)>) -> Vec<HoverSpot> {
        let mut out = Vec::new();
        if self.screen == Screen::Player {
            self.player_spots(&mut out);
            return out;
        }
        if matches!(self.screen, Screen::Setup(_)) && self.choice_menu.is_none() {
            return self.setup_hits().into_iter().map(|(rect, _)| HoverSpot { rect, tip: "" }).collect();
        }
        if self.screen == Screen::Reader {
            self.reader_spots(&mut out);
            return out;
        }
        if self.screen == Screen::NovelReader {
            return out;
        }
        // What is open over the page covers it: only its own parts light up.
        if self.overlay_spots(&mut out) {
            return out;
        }
        if self.search_active {
            self.inline_search_spots(&mut out);
            // The search pages keep their field in use all the time, and what they list under
            // it is clickable the whole while.
            self.search_page_spots(&mut out);
            // Source results and their feed row remain reachable while searching.
            // Big-screen kept pages also retain their body targets.
            if self.screen == Screen::SourceBrowse || (self.big_on() && !matches!(self.screen, Screen::GlobalSearch | Screen::MigrateSearch)) {
                self.body_spots(&mut out, probe);
            }
            return out;
        }
        self.nav_spots(&mut out);
        self.media_switch_spots(&mut out);
        if self.selecting_chapters() && self.screen == Screen::MangaDetail {
            let (close, all) = self.selection_header_rects();
            out.push(HoverSpot { rect: close, tip: "Stop selecting (Esc)" });
            out.push(HoverSpot { rect: all, tip: "" });
            out.extend(self.selection_bar().into_iter().map(|(rect, _)| HoverSpot { rect, tip: "" }));
            self.title_body_spots(&mut out, probe);
            return out;
        }
        if self.library_flow() && self.selecting_titles() {
            if let Some(l) = self.header_rects().lead {
                out.push(HoverSpot { rect: l, tip: "Stop selecting (Esc)" });
            }
            for (b, tip) in self.header_rects().boxes[..1].iter().zip([""]) {
                out.push(HoverSpot { rect: *b, tip });
            }
            out.extend(self.tray_item_rects().into_iter().map(|rect| HoverSpot { rect, tip: "" }));
        } else {
            if let Some(b) = self.back_rect() {
                out.push(HoverSpot { rect: b, tip: "Back (Esc)" });
            }
            self.header_spots(&mut out);
        }
        self.body_spots(&mut out, probe);
        out
    }

    fn player_spots(&self, out: &mut Vec<HoverSpot>) {
        if self.jump_open {
            self.jump_spots(out);
            return;
        }
        if self.player.as_ref().is_some_and(|p| p.drawer_open) {
            self.player_panel_spots(out);
            return;
        }
        let Some(p) = self.player.as_ref().filter(|p| p.osd_visible) else { return };
        out.push(HoverSpot { rect: self.player_back_rect(), tip: "Back (Esc)" });
        if self.desktop {
            out.push(HoverSpot { rect: self.player_fullscreen_rect(), tip: "Full screen (F)" });
        }
        if self.modern() {
            out.push(HoverSpot { rect: self.player_settings_rect(), tip: "Settings" });
        } else {
            out.push(HoverSpot { rect: self.player_quality_rect(), tip: "" });
        }
        if self.player_shows_rotate() {
            out.push(HoverSpot { rect: self.player_rotate_rect(), tip: "Rotate" });
        }
        // The episode list's button (Modern's top bar): the controller reaches the bars through these.
        if self.player_shows_list() {
            out.push(HoverSpot { rect: self.player_list_rect(), tip: "Episodes" });
        }
        if self.player_shows_subs_button() {
            out.push(HoverSpot { rect: self.player_subs_rect(), tip: "Subtitles" });
        }
        if !self.modern() {
            out.push(HoverSpot { rect: self.player_speed_rect(), tip: "Speed" });
        }
        if self.player_shows_episodes_button() {
            out.push(HoverSpot { rect: self.player_episodes_rect(), tip: "Episodes" });
        }
        if self.player_failed() {
            // Nothing to play: the card's one button is all that is left in the middle.
            out.insert(0, HoverSpot { rect: self.player_error_button_rect(), tip: "" });
            return;
        }
        out.push(HoverSpot { rect: self.player_play_rect(), tip: "Play or pause (Space)" });
        out.push(HoverSpot { rect: self.player_skip_rect(-1), tip: "Skip back (Left arrow)" });
        out.push(HoverSpot { rect: self.player_skip_rect(1), tip: "Skip forward (Right arrow)" });
        if let Some(r) = self.player_skip_intro_rect() {
            out.push(HoverSpot { rect: r, tip: "" });
        }
        if !self.modern() && p.has_next_episode() {
            out.push(HoverSpot { rect: self.player_next_rect(), tip: "" });
        }
        if !self.modern() && p.has_prev_episode() {
            out.push(HoverSpot { rect: self.player_prev_rect(), tip: "" });
        }
    }

    /// The player's side panel: each line that does something (a heading, or a Modern line
    /// scrolled out of the glass, has none).
    fn player_panel_spots(&self, out: &mut Vec<HoverSpot>) {
        let Some(p) = self.player.as_ref() else { return };
        let acts: Vec<bool> = if p.panel == crate::player::PlayerPanel::Quality {
            p.drawer_rows().iter().map(|&(si, vi)| vi.is_some() || p.servers[si].lazy).collect()
        } else {
            self.player_panel_items().iter().map(|(_, _, act)| act.is_some()).collect()
        };
        let dr = self.player_drawer_rect();
        for (i, live) in acts.into_iter().enumerate() {
            let row = self.player_drawer_row_rect(i);
            // Classic rows run past the panel when scrolled; keep the light inside it.
            let y0 = row.y.max(dr.y);
            let y1 = (row.y + row.h).min(dr.y + dr.h);
            if live && self.player_drawer_row_shown(row) && y1 - y0 > 1.0 {
                out.push(HoverSpot { rect: Rect::new(row.x, y0, row.w, y1 - y0), tip: "" });
            }
        }
    }

    fn reader_spots(&self, out: &mut Vec<HoverSpot>) {
        if self.jump_open {
            self.jump_spots(out);
        } else if self.reader_sheet_open {
            out.extend(self.reader_sheet_rows().into_iter().map(|(rect, _)| HoverSpot { rect, tip: "" }));
        } else if self.reader.as_ref().is_some_and(|r| r.hud_visible) {
            out.push(HoverSpot { rect: self.reader_back_button(), tip: "Back (Esc)" });
            out.push(HoverSpot { rect: self.reader_chapter_button(true), tip: if self.reader_bar_rtl() { "Next chapter" } else { "Previous chapter" } });
            out.push(HoverSpot { rect: self.reader_chapter_button(false), tip: if self.reader_bar_rtl() { "Previous chapter" } else { "Next chapter" } });
            out.push(HoverSpot { rect: self.reader_settings_button(), tip: "Reader settings" });
            if self.reader_has_list() {
                out.push(HoverSpot { rect: self.reader_list_button(), tip: if self.reader.as_ref().is_some_and(|r| r.manga.kind == 1) { "Episodes" } else { "Chapters" } });
            }
            if let Some(sw) = self.reader_translate_switch() {
                out.push(HoverSpot { rect: sw, tip: "Show the translated or the original pages" });
            }
        }
    }

    /// The parts of whatever is open over the page: a question, a menu, a sheet. True when
    /// one is open (the page behind then has no spots at all).
    fn overlay_spots(&self, out: &mut Vec<HoverSpot>) -> bool {
        let d = self.density;
        if let Some(f) = self.title_info_frame() {
            out.push(HoverSpot { rect: f.close, tip: "Close (Esc)" });
            out.push(HoverSpot { rect: f.refresh, tip: "Refresh" });
            return true;
        }
        if let Some((_, [cancel, clear])) = self.history_dialog_rects() {
            out.push(HoverSpot { rect: cancel, tip: "" });
            out.push(HoverSpot { rect: clear, tip: "" });
            return true;
        }
        if let Some((_, [cancel, go])) = self.tracking_alert_rects() {
            out.push(HoverSpot { rect: cancel, tip: "" });
            out.push(HoverSpot { rect: go, tip: "" });
            return true;
        }
        if let Some((_, [cancel, delete])) = self.addon_dialog_rects() {
            out.push(HoverSpot { rect: cancel, tip: "" });
            out.push(HoverSpot { rect: delete, tip: "" });
            return true;
        }
        if let Some((_, _, button)) = self.lan_qr_rects() {
            out.push(HoverSpot { rect: button, tip: "" });
            return true;
        }
        if self.reader_crop.is_some() {
            let bar = self.reader_crop_bar();
            out.push(HoverSpot { rect: bar.cancel, tip: "" });
            out.push(HoverSpot { rect: bar.reset, tip: "" });
            out.push(HoverSpot { rect: bar.save, tip: "" });
            return true;
        }
        if let Some(r) = self.ble_nearby_rects() {
            for row in r.peer_rows {
                out.push(HoverSpot { rect: row, tip: "" });
            }
            if r.secondary_btn.w > 0.0 {
                out.push(HoverSpot { rect: r.secondary_btn, tip: "" });
            }
            if let Some(prim) = r.primary_btn {
                out.push(HoverSpot { rect: prim, tip: "" });
            }
            return true;
        }
        if let Some((_, my_lib, priv_btn, cancel)) = self.restore_dest_rects() {
            out.push(HoverSpot { rect: my_lib, tip: "" });
            out.push(HoverSpot { rect: priv_btn, tip: "" });
            out.push(HoverSpot { rect: cancel, tip: "" });
            return true;
        }
        if let Some((_, btn)) = self.offline_qr_restore_rects() {
            out.push(HoverSpot { rect: btn, tip: "" });
            return true;
        }
        if let Some(r) = self.offline_qr_rects() {
            out.push(HoverSpot { rect: r.mode_btn, tip: "" });
            out.push(HoverSpot { rect: r.speed_btn, tip: "" });
            out.push(HoverSpot { rect: r.pause_btn, tip: "" });
            out.push(HoverSpot { rect: r.close_btn, tip: "" });
            return true;
        }
        // Big-screen mode lights the notice's one button (the normal interface never did).
        if self.big_on() {
            if let Some((_, ok)) = self.torrentio_notice_rects() {
                out.push(HoverSpot { rect: ok, tip: "" });
                return true;
            }
        }
        if self.jump_open && self.over_page_pick() {
            self.jump_spots(out);
            return true;
        }
        if self.screen == Screen::MangaDetail && self.selecting_chapters() {
            return false;
        }
        if self.screen == Screen::MangaDetail && self.title_menu.is_some() {
            if self.title_menu == Some(TitleMenu::Download) && (self.phone_layout() || self.desk_title()) {
                if let Some(sheet) = self.dl_sheet() {
                    let rows = self.dl_choices();
                    for (r, row) in sheet.rows.iter().zip(rows.iter()) {
                        if row.enabled {
                            out.push(HoverSpot { rect: *r, tip: "" });
                        }
                    }
                    out.push(HoverSpot { rect: sheet.cancel, tip: "" });
                }
            } else {
                // The line that names what is searched is not a button.
                out.extend(self.title_menu_rows().into_iter().filter(|(_, it)| it.act != TitleAct::Header).map(|(rect, _)| HoverSpot { rect, tip: "" }));
            }
            return true;
        }
        if self.choice_menu.is_some() {
            out.extend(self.choice_rows().into_iter().map(|(rect, _, _)| HoverSpot { rect, tip: "" }));
            return true;
        }
        if let Some(m) = self.cover_menu.as_ref() {
            out.extend(m.layout.items.iter().map(|(rect, _)| HoverSpot { rect: *rect, tip: "" }));
            return true;
        }
        if self.tracking_sheet_layout().is_some() {
            self.tracking_spots(out);
            return true;
        }
        if self.lib_sheet_open && self.modern() {
            if let Some(p) = self.lib_panel() {
                // A phone's sheet has its round X.
                if let Some(b) = p.bar {
                    out.push(HoverSpot { rect: b.close, tip: "" });
                }
                for (i, t) in LibSheetTab::ALL.iter().enumerate() {
                    if *t != self.lib_sheet_tab {
                        out.push(HoverSpot { rect: p.tabs.taps[i], tip: "" });
                    }
                }
                let skip = usize::from(p.modes.is_some());
                out.extend(p.rows.iter().skip(skip).map(|r| HoverSpot { rect: *r, tip: "" }));
                if let Some(m) = p.modes {
                    out.extend(m.taps[..m.n].iter().map(|r| HoverSpot { rect: *r, tip: "" }));
                }
            }
            return true;
        }
        if self.lib_sheet_open {
            let sheet_h = 372.0 * d + self.bot_ins;
            let top = self.height - sheet_h;
            let (tab_h, body_off) = self.lib_sheet_offsets();
            let third = self.width / 3.0;
            for (i, t) in LibSheetTab::ALL.iter().enumerate() {
                if *t == self.lib_sheet_tab {
                    continue;
                }
                let x0 = i as f32 * third;
                // Modern's tab is a chip, Classic's the whole third of the tab row.
                let rect = if self.modern() { Rect::new(x0 + 8.0 * d, top + 16.0 * d, third - 16.0 * d, 30.0 * d) } else { Rect::new(x0, top, third, tab_h) };
                out.push(HoverSpot { rect, tip: "" });
            }
            let body = top + body_off;
            let row_h = 48.0 * d;
            let n = match self.lib_sheet_tab {
                LibSheetTab::Filter => 4,
                LibSheetTab::Sort => LibrarySort::ALL.len(),
                LibSheetTab::Display => 4,
            };
            for i in 0..n {
                let y = body + i as f32 * row_h;
                if self.lib_sheet_tab == LibSheetTab::Display && i == 0 {
                    // The three display modes sit side by side, as chips.
                    let cw = (self.width - 32.0 * d) / 3.0;
                    for m in 0..3 {
                        out.push(HoverSpot { rect: Rect::new(16.0 * d + m as f32 * cw + 3.0 * d, y + 6.0 * d, cw - 6.0 * d, 36.0 * d), tip: "" });
                    }
                } else {
                    out.push(HoverSpot { rect: Rect::new(0.0, y, self.width, row_h), tip: "" });
                }
            }
            return true;
        }
        if self.migrate_confirm.is_some() {
            let (_, body_top, row_h, btn_top, btn_h) = self.migrate_confirm_layout();
            // The option lines run the width of their panel (the glass panel is inset).
            let panel = self.migrate_panel();
            let (lx, lw) = if self.pop_glass() { (panel.x, panel.w) } else { (0.0, self.width) };
            for i in 0..3 {
                out.push(HoverSpot { rect: Rect::new(lx, body_top + i as f32 * row_h, lw, row_h), tip: "" });
            }
            if self.pop_glass() {
                let (cancel, go) = self.migrate_confirm_buttons();
                out.push(HoverSpot { rect: cancel, tip: "" });
                out.push(HoverSpot { rect: go, tip: "" });
                return true;
            }
            out.push(HoverSpot { rect: Rect::new(0.0, btn_top, self.width * 0.45, btn_h), tip: "" });
            out.push(HoverSpot { rect: Rect::new(self.width * 0.45, btn_top, self.width * 0.55, btn_h), tip: "" });
            return true;
        }
        false
    }

    /// What the search pages list under the field, where it is drawn and where a tap acts: the
    /// scope chips (or Classic's language chip), a source's name row, a failed source's line and
    /// each cover. Rows that have gone up under the header light only where they show.
    fn search_page_spots(&self, out: &mut Vec<HoverSpot>) {
        let migrate = match self.screen {
            Screen::GlobalSearch => false,
            Screen::MigrateSearch => true,
            _ => return,
        };
        let d = self.density;
        let top = self.header_bottom() - self.scroll_y;
        if let Some(button) = self.migrate_add_source_button() {
            self.push_clipped(out, button, "Add source");
        }
        let groups = if migrate { &self.migrate_results } else { &self.global_results };
        for (ry, rh, row) in self.search_page_layout(migrate) {
            let y = top + ry;
            match row {
                SearchRow::Chips if !migrate && self.glass_page() => {
                    for c in self.search_scope_chips() {
                        self.push_clipped(out, c, "");
                    }
                }
                SearchRow::Chips => {
                    let w = self.search_card_x(0) + self.lang_chip_dp(LANG_RESULTS_CHIP_EM) * d - 16.0 * d;
                    self.push_clipped(out, Rect::new(16.0 * d, y + 8.0 * d, w.max(1.0), (rh - 16.0 * d).max(1.0)), "");
                }
                SearchRow::Header(_) if !migrate => self.push_clipped(out, Rect::new(0.0, y, self.width, rh), ""),
                SearchRow::Header(_) => {}
                SearchRow::Line(i) => {
                    if groups.get(i).is_some_and(|g| g.error.is_some()) {
                        self.push_clipped(out, Rect::new(0.0, y, self.width, rh), "");
                    }
                }
                SearchRow::Carousel(i) => {
                    let Some(g) = groups.get(i) else { continue };
                    let off = self.search_row_offset(g.source_id);
                    let w = self.search_card_w();
                    for k in 0..g.items.len() {
                        let x = self.search_card_x(k) - off;
                        let (x0, x1) = (x.max(0.0), (x + w).min(self.width));
                        if x1 - x0 > 1.0 {
                            self.push_clipped(out, Rect::new(x0, y, x1 - x0, rh), "");
                        }
                    }
                }
            }
        }
    }

    /// The inline search's Back and Clear.
    fn inline_search_spots(&self, out: &mut Vec<HoverSpot>) {
        let d = self.density;
        let cx = self.content_left();
        if self.modern() {
            let cy = glass_parts::header_cy(self.top_ins, d);
            out.push(HoverSpot { rect: glass_parts::round_button(cx + glass_parts::SIDE_DP * d, cy, d), tip: "Back (Esc)" });
            if self.search_field_rect().is_none() {
                out.push(HoverSpot { rect: glass_parts::capsule(cx + self.content_width() - glass_parts::SIDE_DP * d, cy, 1, d).rect, tip: "Clear" });
            } else if let Some(c) = self.search_clear_rect() {
                out.push(HoverSpot { rect: c, tip: "" });
            }
            return;
        }
        let icy = self.top_ins + 27.0 * d;
        out.push(HoverSpot { rect: Rect::new(cx, self.top_ins, 48.0 * d, 54.0 * d), tip: "Back (Esc)" });
        out.push(HoverSpot { rect: Rect::new(self.width - 48.0 * d, icy - 27.0 * d, 48.0 * d, 54.0 * d), tip: "Clear" });
    }

    /// The tabs of the bottom bar on a phone-sized window (the side panel has gone).
    fn nav_spots(&self, out: &mut Vec<HoverSpot>) {
        let d = self.density;
        // Big-screen mode has no tab bar: the highlight, not the pointer, picks a page.
        if self.big_on() || self.use_nav_rail() || self.library_tray_drawn() || !(matches!(self.screen, Screen::Main(_)) || self.subpage_bar()) {
            return;
        }
        let bar = self.nav_bar_rect();
        if self.floating_bar() {
            if self.bar_is_mini() {
                out.push(HoverSpot { rect: bar, tip: if self.icon_only_tabs() { self.mini_tab().label() } else { "" } });
                return;
            }
            let n = MainTab::ALL.len();
            for i in 0..n {
                out.push(HoverSpot { rect: if self.icon_only_tabs() { glass_parts::bar_column(bar, i, n, d) } else { glass_parts::bar_item(bar, i, n, d) }, tip: if self.icon_only_tabs() { MainTab::ALL[i].label() } else { "" } });
            }
        } else {
            let w = bar.w / MainTab::ALL.len() as f32;
            for i in 0..MainTab::ALL.len() {
                out.push(HoverSpot { rect: Rect::new(bar.x + i as f32 * w, bar.y, w, bar.h), tip: "" });
            }
        }
    }

    /// The Manga | Anime control: the half that is not chosen, where a click changes it.
    fn media_switch_spots(&self, out: &mut Vec<HoverSpot>) {
        if !self.shows_media_switch() {
            return;
        }
        let d = self.density;
        // Gone from sight, gone from the mouse (a computer's control fades as the page goes up).
        if !self.media_switch_tappable() {
            return;
        }
        let mut p = self.media_switch_rect();
        let scrolls = self.top_scrolls();
        if scrolls {
            // It scrolls with the page: clicks reach it only below the header, and only while
            // it has not faded away.
            if !self.media_switch_tappable() || (self.library_flow() && self.selecting_titles()) {
                return;
            }
            let hb = self.header_bottom();
            if p.y + p.h <= hb {
                return;
            }
            if p.y < hb {
                p = Rect::new(p.x, hb, p.w, p.y + p.h - hb);
            }
        }
        let kinds = self.available_media_kinds();
        let n = kinds.len();
        let cur = kinds.iter().position(|&k| k == self.media_kind()).unwrap_or(0);
        for idx in 0..n {
            if idx == cur {
                continue;
            }
            let rect = if self.modern() && p.h >= glass_parts::SEG_H_DP * d - 0.5 && p.y >= self.header_bottom() - 0.5 * d || self.modern() && !scrolls {
                glass_parts::segmented(p.x, p.y, p.w, n, d).thumbs[idx]
            } else if self.modern() {
                let h = glass_parts::segmented(p.x, p.y, p.w, n, d).thumbs[idx];
                Rect::new(h.x, h.y.max(p.y), h.w, (h.y + h.h).min(p.y + p.h) - h.y.max(p.y))
            } else {
                let seg_w = p.w / n as f32;
                Rect::new(p.x + seg_w * idx as f32, p.y, seg_w, p.h)
            };
            if rect.h > 1.0 {
                out.push(HoverSpot { rect, tip: "" });
            }
        }
    }

    /// The header's own controls, as they are drawn and as a click acts on them.
    fn header_spots(&self, out: &mut Vec<HoverSpot>) {
        let anime = if self.screen == Screen::MangaDetail { self.detail_unit_plural() == "episodes" } else { self.kind() == 1 };
        let check_new = if anime { "Check for new episodes (F5)" } else { "Check for new chapters (F5)" };
        if self.modern() {
            let h = self.header_rects();
            let tips = self.header_box_tips(check_new);
            for (b, tip) in h.boxes[..h.n_boxes].iter().zip(tips) {
                out.push(HoverSpot { rect: *b, tip });
            }
            if self.screen == Screen::GlobalSearch && self.glass_page() {
                if let Some(f) = self.search_field_rect() {
                    out.push(HoverSpot { rect: f, tip: "" });
                }
            }
            return;
        }
        self.classic_header_spots(out, check_new);
    }

    /// What each box of Modern's header says, in the order of [AppState::header_rects]; the
    /// same conditions as the clicks in `handle_tap`.
    fn header_box_tips(&self, check_new: &'static str) -> Vec<&'static str> {
        let desk = self.desktop;
        match &self.screen {
            Screen::Main(MainTab::Library) if self.lock_button_shown() => vec![find_tip!("Search the private library"), "Filter, sort and display", "Lock the private library"],
            Screen::Main(MainTab::Library) if desk => vec![find_tip!("Search library"), "Filter, sort and display", check_new],
            Screen::Main(MainTab::Library) => vec![find_tip!("Search library"), "Filter, sort and display"],
            Screen::Main(MainTab::Updates) if self.glass_page() && desk => vec![find_tip!("Search updates"), "Mark all as read", check_new],
            Screen::Main(MainTab::Updates) if self.glass_page() => vec![find_tip!("Search updates"), "Mark all as read"],
            Screen::Main(MainTab::Updates) if desk => vec![check_new],
            Screen::Main(MainTab::History) if self.glass_page() => vec![find_tip!("Search history"), "Clear history"],
            Screen::Main(MainTab::History) => vec![""],
            Screen::Main(MainTab::Browse) if self.browse_subtab == BrowseSubTab::Extensions => vec![find_tip!("Search extensions"), "Languages"],
            Screen::Main(MainTab::Browse) if self.browse_subtab == BrowseSubTab::Sources => vec![find_tip!("Search all sources"), "Languages", "Extensions"],
            Screen::SourceBrowse if self.glass_page() && self.active_source_has_menu() => vec![
                find_tip!("Search this source"),
                "Open the website",
                if self.active_source_has_saved_titles() && !self.active_source_configurable() {
                    "Move titles from this source"
                } else if self.active_source_configurable() && !self.active_source_has_saved_titles() {
                    "Extension settings"
                } else {
                    "More"
                },
            ],
            Screen::SourceBrowse if self.glass_page() => vec![find_tip!("Search this source"), "Open the website"],
            Screen::SourceBrowse => vec!["", find_tip!("Search this source")],
            Screen::GlobalSearch | Screen::MigrateSearch if !self.glass_page() => vec!["Language", find_tip!("Search")],
            Screen::Languages => vec![find_tip!("Find a language")],
            Screen::TranslateModels => vec![find_tip!("Find a model")],
            Screen::MigrateTargets => vec![find_tip!("Search sources")],
            Screen::MangaDetail if self.selecting_chapters() => vec![""],
            Screen::MangaDetail if self.desk_title() => vec![check_new, "More"],
            Screen::MangaDetail if self.title_flow_on() => vec!["More"],
            Screen::MangaDetail => vec![check_new],
            Screen::Extensions => vec!["Add repo"],
            Screen::Categories => vec![""],
            _ => vec![],
        }
    }

    /// Classic's header controls: icons 44 round their centre, text buttons as wide as they
    /// were drawn (what the drawing last measured), else the click zone's width.
    fn classic_header_spots(&self, out: &mut Vec<HoverSpot>, check_new: &'static str) {
        let d = self.density;
        let w = self.width;
        let icy = self.top_ins + 27.0 * d;
        let icon = |from_right: f32, tip: &'static str| HoverSpot { rect: Rect::new(w - from_right * d - 22.0 * d, icy - 22.0 * d, 44.0 * d, 44.0 * d), tip };
        // A text control: the drawn one if the drawing has said where it is.
        let text = |zone: f32, stop: f32, tip: &'static str| {
            let rect = self.classic_text_rect().unwrap_or_else(|| Rect::new(w - zone * d, icy - 18.0 * d, (zone - stop) * d, 36.0 * d));
            HoverSpot { rect, tip }
        };
        match &self.screen {
            Screen::Main(MainTab::Library) if self.lock_button_shown() => {
                out.push(icon(132.0, find_tip!("Search the private library")));
                out.push(icon(80.0, "Filter, sort and display"));
                out.push(icon(28.0, "Lock the private library"));
            }
            Screen::Main(MainTab::Library) if self.desktop => {
                out.push(icon(132.0, find_tip!("Search library")));
                out.push(icon(80.0, "Filter, sort and display"));
                out.push(icon(28.0, check_new));
            }
            Screen::Main(MainTab::Updates) if self.desktop => out.push(icon(28.0, check_new)),
            Screen::Main(MainTab::History) => out.push(text(86.0, 0.0, "")),
            Screen::Main(MainTab::Browse) if self.browse_subtab == BrowseSubTab::Extensions => {
                let button = text(84.0, 0.0, "");
                let mut s = icon(112.0, find_tip!("Search extensions"));
                s.rect.w = s.rect.w.min((button.rect.x - 1.0 * d - s.rect.x).max(1.0));
                out.push(s);
                out.push(button);
            }
            Screen::Main(MainTab::Browse) if self.browse_subtab == BrowseSubTab::Sources => {
                let button = text(110.0, 0.0, "");
                let mut g = icon(124.0, "Languages");
                g.rect.w = g.rect.w.min((button.rect.x - 1.0 * d - g.rect.x).max(1.0));
                let s = icon(164.0, find_tip!("Search all sources"));
                out.push(s);
                out.push(g);
                out.push(button);
            }
            Screen::SourceBrowse => {
                out.push(icon(32.0, find_tip!("Search this source")));
                out.push(text(128.0, 60.0, if self.active_source_has_menu() { "More" } else { "Open the website" }));
            }
            Screen::GlobalSearch | Screen::MigrateSearch => {
                out.push(icon(30.0, find_tip!("Search")));
                out.push(text(self.lang_chip_zone(), 60.0, "Language"));
            }
            Screen::Languages => out.push(icon(30.0, find_tip!("Find a language"))),
            Screen::TranslateModels => out.push(icon(32.0, find_tip!("Find a model"))),
            Screen::MigrateTargets => out.push(icon(32.0, find_tip!("Search sources"))),
            Screen::MangaDetail if !self.selecting_chapters() => out.push(icon(28.0, check_new)),
            Screen::Extensions => out.push(icon(28.0, "Add repo")),
            Screen::Categories => out.push(text(80.0, 0.0, "")),
            _ => {}
        }
    }

    /// A key for the page and window as laid out: what the drawing records under it is valid
    /// only while it stays the same.
    pub fn hover_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let (a, b) = match &self.screen {
            Screen::Main(t) => (0usize, *t as usize),
            Screen::SettingsSub(s) => (1, *s as usize),
            other => ({ let mut dh = std::collections::hash_map::DefaultHasher::new(); std::mem::discriminant(other).hash(&mut dh); 2 + (dh.finish() as usize & 0xffff) }, 0),
        };
        (a, b, self.browse_subtab as u8, self.modern(), self.width.to_bits(), self.density.to_bits()).hash(&mut h);
        h.finish()
    }

    /// Where a Classic header's text button starts being clickable: its zone's left edge, or
    /// the button's own left edge when the drawing made it wider than that.
    pub(crate) fn classic_zone_left(&self, zone_dp: f32) -> f32 {
        let zone = self.width - zone_dp * self.density;
        self.classic_text_rect().map_or(zone, |r| zone.min(r.x))
    }

    /// The drawing says where a Classic header's text control is.
    pub fn set_drawn_ctl(&self, r: Rect) {
        self.drawn_ctl.set((self.hover_key(), r));
    }

    fn classic_text_rect(&self) -> Option<Rect> {
        let (k, r) = self.drawn_ctl.get();
        (k == self.hover_key() && r.w > 0.0).then_some(r)
    }

    /// How many rows a settings page has, as the drawing builds them.
    fn settings_row_count(&self, sec: SettingsSection) -> usize {
        match sec {
            SettingsSection::Appearance if self.modern() => self.appearance_geom().n_rows,
            SettingsSection::Appearance => self.appearance_rows().len(),
            SettingsSection::Library => if self.desktop { 8 } else { 13 - self.hidden_settings_rows(sec).len() },
            SettingsSection::Reader => 8 - self.hidden_settings_rows(sec).len(),
            SettingsSection::Player => self.player_autoplay_row() + 1 - self.hidden_settings_rows(sec).len(),
            SettingsSection::Browse => 8 - self.hidden_settings_rows(sec).len(),
            SettingsSection::DataStorage => DataRow::ALL.len() - self.hidden_settings_rows(sec).len(),
            SettingsSection::Translation => self.translation_rows().len(),
            SettingsSection::Tracking => self.tracking_rows().len(),
            SettingsSection::AiService => self.ai_service_rows().len(),
            SettingsSection::DiySync => self.sync_rows().len(),
            SettingsSection::LanTransfer => self.lan_transfer_rows().len(),
            SettingsSection::Torrentio => self.torrentio_rows().len(),
            SettingsSection::Extension => self.ext_settings_rows().len(),
            SettingsSection::About => 8 - self.hidden_settings_rows(sec).len(),
        }
    }

    /// How far from the right the language chip's click zone starts, in dp.
    fn lang_chip_zone(&self) -> f32 {
        LANG_CHIP_RIGHT + self.lang_chip_dp(LANG_CHIP_EM)
    }

    /// The body of the page: its rows, cards, covers and buttons.
    fn body_spots(&self, out: &mut Vec<HoverSpot>, probe: Option<(f32, f32)>) {
        let d = self.density;
        match &self.screen {
            Screen::Main(tab) => {
                if self.use_nav_rail() && !self.framed_main() {
                    let (start, item) = self.nav_rail_layout();
                    let rail = self.nav_rail_width();
                    let names = ["Library", "Updates", "History", "Browse", "More"];
                    for (i, name) in names.into_iter().enumerate() {
                        let tip = if self.wide_sidebar() { "" } else { name };
                        let rect = if self.modern() && self.wide_sidebar() {
                            // Modern's rows are capsules inset in the column.
                            self.side_row(i)
                        } else if self.rail_glass() {
                            // The upright bar's tabs.
                            self.rail_tab_rect(i)
                        } else {
                            Rect::new(4.0 * d, start + i as f32 * item, rail - 8.0 * d, item)
                        };
                        out.push(HoverSpot { rect, tip });
                    }
                }
                match tab {
                    MainTab::Library => self.library_spots(out, probe),
                    MainTab::Updates => self.updates_spots(out, probe),
                    MainTab::History => self.history_spots(out, probe),
                    MainTab::Browse => match self.browse_subtab {
                        BrowseSubTab::Sources => self.sources_spots(out, probe),
                        BrowseSubTab::Extensions => self.extensions_spots(out, probe),
                        BrowseSubTab::Migrate => {}
                    },
                    MainTab::More => self.more_spots(out),
                }
            }
            Screen::MangaDetail => self.title_body_spots(out, probe),
            Screen::GlobalSearch | Screen::MigrateSearch => self.search_page_spots(out),
            Screen::SourceBrowse => {
                let hb = self.header_bottom();
                let bar_h = self.browse_bar_h();
                let (popular, latest, filter) = self.browse_bar_parts();
                for (r, tip) in [(popular, "Popular"), (latest, "Latest"), (filter, "Filter")] {
                    if r.w > 0.0 {
                        self.push_clipped(out, r, tip);
                    }
                }
                let grid_top = hb + bar_h;
                let comfortable = self.browse_comfortable();
                self.grid_spots(out, probe, grid_top, self.browse_items.len(), comfortable);
            }
            Screen::Settings if self.settings_wide() => self.settings_wide_spots(out),
            Screen::Settings => self.settings_hub_spots(out),
            Screen::SettingsSub(sec) => {
                self.settings_sub_spots(out, *sec);
                for r in self.more_list_spots() {
                    self.push_clipped(out, r, "");
                }
            }
            Screen::Downloads => {
                for (ry, rh, row) in self.downloads_layout() {
                    if let Some((_, py)) = probe {
                        if py < ry - 8.0 || py > ry + rh + 8.0 {
                            continue;
                        }
                    } else if ry + rh < 0.0 || ry > self.height {
                        continue;
                    }
                    if let DlRow::Job(i) = row {
                        for (rect, b) in self.download_job_buttons(i) {
                            let tip = match b {
                                DlButton::Cancel => "Cancel this download",
                                DlButton::Dismiss => "Take it off this list",
                                DlButton::Retry => "",
                            };
                            self.push_clipped(out, rect, tip);
                        }
                    }
                }
            }
            Screen::Addons => {
                for row in self.addon_rows() {
                    for (rect, _) in row.buttons {
                        self.push_clipped(out, rect, "");
                    }
                    if let Some(m) = row.more {
                        self.push_clipped(out, self.addon_dots_hit(m), "");
                    }
                }
                if let Some(row) = self.addon_source_row() {
                    for (rect, _) in row.buttons {
                        self.push_clipped(out, rect, "");
                    }
                    if let Some(m) = row.more {
                        self.push_clipped(out, self.addon_dots_hit(m), "");
                    }
                }
            }
            Screen::PrivateLibrary => {
                for (i, row) in self.private_row_kinds().into_iter().enumerate() {
                    if row != PrivateRow::State && !(row == PrivateRow::Biometric && !self.private_has_bio && !self.private_can_bio) {
                        self.push_clipped(out, self.private_row_rect(i), "");
                    }
                }
            }
            Screen::Extensions => {
                if let Some(p) = self.official_repo_rect() {
                    self.push_clipped(out, p, "");
                }
                for i in 0..self.repos.len() {
                    self.push_clipped(out, self.repo_edit_rect(i), "");
                    self.push_clipped(out, self.repo_refresh_rect(i), "");
                    self.push_clipped(out, self.repo_remove_rect(i), "");
                }
            }
            _ => {}
        }
    }

    /// The page's visible band: from under the header to above the bottom bar.
    fn hover_band(&self) -> (f32, f32) {
        let bottom = if (matches!(self.screen, Screen::Main(_)) || self.subpage_bar()) && !self.use_nav_rail() && !self.big_on() { self.nav_bar_rect().y } else { self.height - self.bot_ins };
        (self.header_bottom(), bottom)
    }

    /// Adds `rect` cut to the visible band (a row half under the header lights only where it
    /// shows); nothing when none of it shows.
    fn push_clipped(&self, out: &mut Vec<HoverSpot>, rect: Rect, tip: &'static str) {
        let (top, bottom) = self.hover_band();
        let y0 = rect.y.max(top);
        let y1 = (rect.y + rect.h).min(bottom);
        if y1 - y0 > 1.0 && rect.w > 1.0 {
            out.push(HoverSpot { rect: Rect::new(rect.x, y0, rect.w, y1 - y0), tip });
        }
    }

    /// Rows `0..n` of a list whose row `i` starts at `y0 + i * h`: all of them, or only the
    /// ones at the probe's height.
    fn rows_near(probe: Option<(f32, f32)>, y0: f32, h: f32, n: usize) -> std::ops::Range<usize> {
        match probe {
            None => 0..n,
            Some((_, py)) => {
                let i = ((py - y0) / h.max(1.0)).floor();
                if i < 0.0 || i as usize >= n { 0..0 } else { i as usize..i as usize + 1 }
            }
        }
    }

    /// A grid of covers (a source's titles, the private library): each cover and its name.
    fn grid_spots(&self, out: &mut Vec<HoverSpot>, probe: Option<(f32, f32)>, grid_top: f32, count: usize, comfortable: bool) {
        if count == 0 {
            return;
        }
        let cull_top = grid_top;
        let g = self.grid_metrics(comfortable);
        let cols = self.grid_cols().max(1);
        let first = self.grid_card_rect(0, grid_top, comfortable);
        let cell_h = g.cover_h + g.below + g.gap_y;
        let rows = count.div_ceil(cols);
        for row in Self::rows_near(probe, first.y, cell_h, rows) {
            // Past the card's own height is the gap between rows: not a cover.
            if let Some((_, py)) = probe {
                if py - (first.y + row as f32 * cell_h) > g.cover_h + g.below {
                    continue;
                }
            }
            for col in 0..cols {
                let i = row * cols + col;
                if i >= count {
                    break;
                }
                let r = self.grid_card_rect(i, grid_top, comfortable);
                if r.y + r.h + g.below < cull_top {
                    continue;
                }
                // A cover scrolled under the bar above the grid is lit only where it shows.
                let top = r.y.max(cull_top);
                let bottom = r.y + r.h + g.below;
                if bottom > top {
                    self.push_clipped(out, Rect::new(r.x, top, r.w, bottom - top), "");
                }
            }
        }
    }

    fn library_spots(&self, out: &mut Vec<HoverSpot>, probe: Option<(f32, f32)>) {
        let d = self.density;
        if self.library_flow() {
            let Some(f) = self.library_flow_layout() else { return };
            let picking = self.selecting_titles();
            if let Some(c) = f.chips {
                self.chip_spots(out, c.y - 6.0 * d);
            }
            if !picking {
                for (_, r) in f.notes.iter().flatten() {
                    self.push_clipped(out, self.library_note_action_rect(*r), "");
                }
                if let Some(c) = f.continue_card {
                    if let Some(t) = self.continue_thumb_rect() {
                        self.push_clipped(out, t, "");
                    }
                    self.push_clipped(out, c, "");
                }
            }
            if self.lib_titles().is_empty() {
                if let Some(e) = self.empty_library_layout() {
                    self.push_clipped(out, e.open, "");
                    if let Some(b) = self.library_import_button(&e) {
                        self.push_clipped(out, b, "");
                    }
                    if !self.private_view() {
                        self.push_clipped(out, e.second, "");
                    }
                }
                return;
            }
            let n = self.visible_library_count();
            if n == 0 {
                return;
            }
            if self.library_is_list() {
                let y0 = f.grid_top - self.scroll_y + 8.0 * d;
                for i in Self::rows_near(probe, y0, LIST_ROW_DP * d, n) {
                    if let Some(r) = self.library_list_row(i) {
                        self.push_clipped(out, r.row, "");
                    }
                }
            } else {
                self.grid_spots(out, probe, f.grid_top, n, false);
            }
            return;
        }
        if let Some(t) = self.continue_thumb_rect() {
            out.push(HoverSpot { rect: t, tip: "" });
        }
        out.extend(self.continue_cards().into_iter().map(|rect| HoverSpot { rect, tip: "" }));
        let hb = self.header_bottom();
        let mut content_top = hb;
        if self.library_strip() {
            self.chip_spots(out, hb);
            content_top += self.cat_strip_h();
        }
        let n = self.visible_library_count();
        if self.lib_titles().is_empty() {
            if let Some(b) = self.empty_library_layout().and_then(|e| self.library_import_button(&e)) {
                self.push_clipped(out, b, "");
            }
            let buttons = self.empty_library_buttons();
            for r in buttons.into_iter().take(if self.private_view() { 1 } else { 2 }) {
                self.push_clipped(out, r, "");
            }
            return;
        }
        if n == 0 {
            return;
        }
        content_top = self.library_grid_top().max(content_top);
        if self.settings.library_display == LibraryDisplay::List {
            let row_h = 68.0 * d;
            for i in Self::rows_near(probe, content_top - self.scroll_y, row_h, n) {
                let r = Rect::new(self.content_left(), content_top - self.scroll_y + i as f32 * row_h, self.content_width(), row_h);
                self.push_clipped(out, r, "");
            }
        } else {
            let comfortable = self.library_comfortable();
            self.grid_spots(out, probe, content_top, n, comfortable);
        }
    }

    /// The category chips, where the drawing left them (`strip_top` is the strip's top).
    fn chip_spots(&self, out: &mut Vec<HoverSpot>, strip_top: f32) {
        let d = self.density;
        let limit = match self.continue_card() {
            Some(c) if self.continue_on_strip() => c.x - ui_parts::MARGIN_DP * d,
            _ => f32::MAX,
        };
        let active = self.active_category_index();
        for (i, r) in self.cat_tab_hits.iter().enumerate() {
            if r.w <= 0.0 || r.x >= limit || Some(i) == active {
                continue;
            }
            let rect = if self.modern() {
                // The pill is 36 high in the middle of the strip's row.
                let row = if self.library_flow() { 48.0 * d } else { self.strip_top_pad() + self.strip_row_h() };
                let top = if self.library_flow() { strip_top } else { strip_top + self.strip_top_pad() };
                let h = glass_parts::SEG_H_DP * d;
                let room = if self.library_flow() { row } else { self.strip_row_h() };
                Rect::new(r.x, top + (room - h) * 0.5, r.w.min(limit - r.x), h)
            } else {
                Rect::new(r.x, r.y, r.w, r.h)
            };
            self.push_clipped(out, rect, "");
        }
    }

    /// The chip of the chosen category, which a click does not change.
    fn active_category_index(&self) -> Option<usize> {
        Some(self.chosen_chip_index())
    }

    fn updates_spots(&self, out: &mut Vec<HoverSpot>, probe: Option<(f32, f32)>) {
        let d = self.density;
        let banner = self.updates_banner_h();
        let glass = self.glass_page();
        if self.shows_update_errors_strip() && !glass {
            self.push_clipped(out, Rect::new(self.content_left(), self.page_top(), self.content_width(), banner), "");
        }
        let base_y = self.page_top() - self.scroll_y;
        for c in self.updates_cells(0.0) {
            let (ry, rh) = (c.y, c.h);
            let screen_y = base_y + ry;
            let screen_y_b = screen_y + banner;
            if let Some((_, py)) = probe {
                if py < screen_y.min(screen_y_b) - 8.0 || py > screen_y.max(screen_y_b) + rh + 8.0 {
                    continue;
                }
            } else if screen_y_b + rh < 0.0 || screen_y > self.height {
                continue;
            }
            match c.row {
                UpdatesRow::Item(i) => {
                    let rect = if glass {
                        let p = self.updates_parts_in(c.x, c.w, ry, rh, self.updates_group(i).len() > 1);
                        // The arrow saves the chapters; the cover opens the title.
                        if p.end.w > 0.0 && self.updates_end_glyph(i) == UpdGlyph::Download {
                            self.push_clipped(out, p.end, "");
                        }
                        self.push_clipped(out, p.thumb, "");
                        Rect::new(p.row.x, p.row.y, p.row.w, p.row.h)
                    } else {
                        Rect::new(c.x, screen_y_b, c.w, rh)
                    };
                    self.push_clipped(out, rect, "");
                }
                UpdatesRow::Errors if glass && self.update_errors_has_reasons() => {
                    let x = self.content_left() + glass_parts::SIDE_DP * d;
                    let w = (self.content_width() - 2.0 * glass_parts::SIDE_DP * d).max(1.0);
                    self.push_clipped(out, Rect::new(x, screen_y_b, w, rh), "");
                }
                _ => {}
            }
        }
    }

    fn history_spots(&self, out: &mut Vec<HoverSpot>, probe: Option<(f32, f32)>) {
        if let Some(p) = self.history_pickup_layout() {
            for c in &p.cards {
                self.push_clipped(out, c.button, "");
                self.push_clipped(out, c.thumb, "");
                self.push_clipped(out, c.card, "");
            }
        }
        if self.glass_page() {
            for c in self.history_cells() {
                if let Some((_, py)) = probe {
                    if py < c.y - 8.0 || py > c.y + c.h + 8.0 {
                        continue;
                    }
                } else if c.y + c.h < 0.0 || c.y > self.height {
                    continue;
                }
                let HistoryRow::Item(_) = c.row else { continue };
                let p = self.history_parts_in(c.x, c.w, c.y, c.h);
                self.push_clipped(out, p.end, "Remove from history");
                self.push_clipped(out, p.thumb, "");
                self.push_clipped(out, p.row, "");
            }
            return;
        }
        let d = self.density;
        let left = self.content_left();
        let row_w = self.history_row_w();
        let right = left + row_w - self.card_shift_px();
        for (y, h, row) in self.history_layout() {
            if let Some((_, py)) = probe {
                if py < y - 8.0 || py > y + h + 8.0 {
                    continue;
                }
            } else if y + h < 0.0 || y > self.height {
                continue;
            }
            let HistoryRow::Item(_) = row else { continue };
            let rem = Rect::new(right - 56.0 * d, y + (h - 48.0 * d) * 0.5, 48.0 * d, 48.0 * d);
            self.push_clipped(out, rem, "Remove from history");
            self.push_clipped(out, Rect::new(left, y, row_w, h), "");
        }
    }

    fn sources_spots(&self, out: &mut Vec<HoverSpot>, probe: Option<(f32, f32)>) {
        let d = self.density;
        let top = self.sources_list_top();
        let cells = self.source_cells_read();
        for cell in cells.iter() {
            let (ry, rh) = (cell.y, cell.h);
            let row_y = top + ry;
            if let Some((_, py)) = probe {
                if py < row_y - 8.0 || py > row_y + rh + 8.0 {
                    continue;
                }
            } else if row_y + rh < 0.0 || row_y > self.height {
                continue;
            }
            let frame = Rect::new(cell.fx, row_y, cell.fw, rh);
            let rect = if self.modern() { self.card_row_rect(frame) } else { frame };
            match &cell.row {
                SourceRow::Header(_) => {}
                SourceRow::Discover => {
                    self.push_clipped(out, rect, "");
                }
                SourceRow::AddMore => {
                    // The outlined button, 14 in from the sides (16 in Modern) and 8 off the row's top and bottom.
                    let m = if self.modern() { ui_parts::MARGIN_DP } else { 14.0 } * d;
                    self.push_clipped(out, Rect::new(self.content_left() + m, row_y + 8.0 * d, self.content_width() - 2.0 * m, rh - 16.0 * d), "");
                }
                SourceRow::Site(ids) => {
                    for (r, b) in self.site_buttons(ids, row_y, cell.fx, cell.fw) {
                        let tip = match b {
                            SourceButton::Pin if self.site_pinned(ids) => "Unpin",
                            SourceButton::Pin => "Pin to the top",
                            SourceButton::Settings => "Site settings",
                            SourceButton::Latest => "Newest titles",
                        };
                        self.push_clipped(out, r, tip);
                    }
                    for (r, _, _) in self.site_chip_layout(ids, row_y, cell.fx, cell.fw).0 {
                        self.push_clipped(out, Rect::new(r.x, r.y, r.w, r.h), "");
                    }
                    self.push_clipped(out, rect, "");
                }
            }
        }
    }

    fn extensions_spots(&self, out: &mut Vec<HoverSpot>, probe: Option<(f32, f32)>) {
        let d = self.density;
        let top = self.page_top();
        let (cx, cw) = (self.content_left(), self.content_width());
        let glass = self.glass_page();
        let (top_rows, view, list_start, counts, manage_y) = if let Some(snap) = self.ext_meta_if_fresh() {
            (snap.top_rows.clone(), snap.filtered.clone(), snap.list_start, snap.group_counts, snap.manage_y)
        } else {
            let tr = self.ext_top_rows();
            let v = self.extensions_view_cached();
            let ls = tr.last().map_or(0.0, |(y, h, _)| y + h);
            let c = if glass { Self::ext_group_counts(&v) } else { (0, 0) };
            let my = self.ext_manage_row_y_with(v.len(), ls, c);
            (tr, v, ls, c, my)
        };
        for (ry, rh, row) in top_rows {
            let y = top + ry - self.scroll_y;
            match row {
                ExtRow::KindTabs => {
                    let (x, w) = (cx + 16.0 * d, cw - 32.0 * d);
                    let kinds = self.available_media_kinds();
                    let n = kinds.len();
                    let cur = kinds.iter().position(|&k| k == self.media_kind()).unwrap_or(0);
                    for idx in 0..n {
                        if idx == cur {
                            continue;
                        }
                        if self.modern() {
                            self.push_clipped(out, glass_parts::segmented(x, y, w, n, d).thumbs[idx], "");
                        } else {
                            let seg_w = w / n as f32;
                            self.push_clipped(out, Rect::new(x + seg_w * idx as f32, y, seg_w, rh), "");
                        }
                    }
                }
                ExtRow::RepoCard => self.push_clipped(out, Rect::new(cx, y, cw, rh), ""),
                ExtRow::Chips => {
                    let chip_w = (cw - 32.0 * d) / EXT_CHIPS.len() as f32;
                    for i in 0..EXT_CHIPS.len() {
                        self.push_clipped(out, Rect::new(cx + 16.0 * d + i as f32 * chip_w, y, chip_w, rh), "");
                    }
                }
                ExtRow::Updates => self.push_clipped(out, self.ext_banner_button(y), ""),
                ExtRow::Missing => {
                    let r = self.ext_banner_button(y);
                    self.push_clipped(out, r, "");
                }
                ExtRow::Summary | ExtRow::Header => {}
            }
        }
        let n = view.len();
        let row_y = |i: usize| top + list_start - self.scroll_y + self.ext_item_y(i, counts);
        let pitch = self.ext_row_dp() * d;
        let wide = self.ext_columns().0 > 1;
        let y0 = row_y(0);
        // The grouped list has labels between its rows; look at the probe's rows and a few
        // either side (a wide window has several to a row: look at all).
        let range = match probe {
            Some((_, py)) if !wide => {
                let est = ((py - y0) / pitch).floor() as i64;
                let lo = (est - 4).clamp(0, n as i64) as usize;
                let hi = (est + 4).clamp(0, n as i64) as usize;
                lo..hi
            }
            _ => 0..n,
        };
        for i in range {
            // On a controller the explicit Install target replaces the enclosing
            // row. Two overlapping targets on the same row trap directional focus.
            if self.big_on() && view[i].0.installed_code == 0 {
                continue;
            }
            let (fx, fw) = self.ext_item_frame(i, counts);
            let (x, w) = if glass { (fx + 16.0 * d, fw - 32.0 * d) } else { (fx, fw) };
            self.push_clipped(out, Rect::new(x, row_y(i), w, pitch), "");
        }
        let manage = top - self.scroll_y + manage_y;
        let (mx, mw) = self.ext_manage_frame();
        self.push_clipped(out, Rect::new(mx, manage, mw, EXT_MANAGE_H * d), "");
    }

    fn more_spots(&self, out: &mut Vec<HoverSpot>) {
        if self.new_look_note_shown() {
            let note = self.new_look_note_rect();
            self.push_clipped(out, note, "");
        }
        let hb = self.header_bottom();
        for info in self.more_infos().iter() {
            let rect = if self.modern() {
                let r = self.more_card_rect(info);
                Rect::new(r.x, hb - self.scroll_y + r.y, r.w, r.h)
            } else {
                Rect::new(info.fx, hb - self.scroll_y + info.y, info.fw, info.h)
            };
            self.push_clipped(out, rect, "");
        }
    }

    /// The wide Settings page: the look cards and Theme choices that are not chosen, the Frosted
    /// glass row and every row that does something.
    fn settings_wide_spots(&self, out: &mut Vec<HoverSpot>) {
        let lay = self.settings_wide_layout();
        let dy = self.header_bottom() - self.scroll_y;
        let at = |r: &Rect| Rect::new(r.x, r.y + dy, r.w, r.h);
        for b in lay.boxes.iter() {
            if let Some(look) = &b.look {
                let current = if self.modern_look() { 1 } else { 0 };
                for (i, r) in look.iter().enumerate() {
                    if i != current {
                        self.push_clipped(out, at(r), "");
                    }
                }
            }
            if let Some((_, opts)) = &b.theme {
                let modes = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System];
                for (r, m) in opts.iter().zip(modes) {
                    if m != self.settings.theme_mode {
                        self.push_clipped(out, at(r), "");
                    }
                }
            }
            if let Some(f) = &b.frosted {
                self.push_clipped(out, at(f), "");
            }
            if let Some(f) = &b.glass_quality {
                self.push_clipped(out, at(f), "");
            }
            if let Some(f) = &b.reduce {
                self.push_clipped(out, at(f), "");
            }
            for (k, r) in b.rows.iter().enumerate() {
                if self.settings_row_acts(b.sec, k) {
                    self.push_clipped(out, at(r), "");
                }
            }
        }
    }

    fn settings_hub_spots(&self, out: &mut Vec<HoverSpot>) {
        let hb = self.header_bottom();
        let hub = self.hub_info();
        for i in 0..self.hub_sections().len() {
            let rect = if self.modern() {
                let r = self.hub_card_rect(i);
                Rect::new(r.x, hb - self.scroll_y + r.y, r.w, r.h)
            } else {
                Rect::new(self.content_left(), hb - self.scroll_y + hub.tops[i], self.content_width(), hub.tops[i + 1] - hub.tops[i])
            };
            self.push_clipped(out, rect, "");
        }
    }

    fn settings_sub_spots(&self, out: &mut Vec<HoverSpot>, sec: SettingsSection) {
        let d = self.density;
        if sec == SettingsSection::Appearance {
            let [classic, modern] = self.look_card_rects();
            let current = if self.modern_look() { 1 } else { 0 };
            for (i, r) in [classic, modern].into_iter().enumerate() {
                if i != current {
                    self.push_clipped(out, r, "");
                }
            }
            if self.look_rows_shown() {
                let modes = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System];
                for (r, m) in self.theme_option_rects().into_iter().zip(modes) {
                    if m != self.settings.theme_mode {
                        self.push_clipped(out, r, "");
                    }
                }
                self.push_clipped(out, self.frosted_row_rect(), "");
                let gq = self.glass_quality_row_rect();
                if gq.h > 0.0 {
                    self.push_clipped(out, gq, "");
                }
                self.push_clipped(out, self.reduce_row_rect(), "");
            }
        }
        for idx in 0..self.settings_row_count(sec) {
            if !self.settings_row_acts(sec, idx) {
                continue;
            }
            let mut r = self.settings_row_rect(sec, idx);
            if self.modern() {
                r = self.card_row_rect(r);
            }
            let _ = d;
            self.push_clipped(out, r, "");
        }
    }

    /// The title page's body: both layouts.
    fn title_body_spots(&self, out: &mut Vec<HoverSpot>, probe: Option<(f32, f32)>) {
        let d = self.density;
        if self.title_flow_on() {
            if self.title_body() != TitleBody::Content {
                return;
            }
            let f = self.title_flow();
            if self.selecting_chapters() {
                self.title_rows_spots(out, probe);
                return;
            }
            if let Some(m) = f.main {
                out.push(HoverSpot { rect: m, tip: "" });
            }
            out.push(HoverSpot { rect: f.library, tip: "" });
            out.push(HoverSpot { rect: f.download, tip: "" });
            if f.third.w > 0.0 {
                out.push(HoverSpot { rect: f.third, tip: "" });
            }
            if f.info.w > 0.0 {
                out.push(HoverSpot { rect: f.info, tip: "" });
            }
            self.push_clipped(out, f.filter, "");
            for (rect, _) in self.title_author_hits() {
                self.push_clipped(out, rect, "");
            }
            for (rect, _) in self.title_chip_hits() {
                self.push_clipped(out, rect, "");
            }
            if let Some(rect) = self.title_less_hit() {
                self.push_clipped(out, rect, "");
            }
            self.title_rows_spots(out, probe);
            return;
        }
        // Classic's title page.
        if self.title_body() == TitleBody::Content || self.title_body() == TitleBody::Loading {
            if let Some(fab) = self.detail_fab_rect() {
                out.push(HoverSpot { rect: fab, tip: "" });
            }
        }
        for (rect, _) in self.title_action_buttons() {
            self.push_clipped(out, rect, "");
        }
        // Author names, tags and "+N" (their places are the ones last drawn).
        for rect in self.detail_author_names.iter().map(|(r, _)| *r).chain(self.detail_genre_chips.iter().map(|(r, _)| *r)).chain(self.detail_genre_more.map(|(r, _)| r)).chain(self.detail_genre_less) {
            self.push_clipped(out, rect, "");
        }
        if let Some(b) = self.detail_filter_button() {
            self.push_clipped(out, b, "");
        } else {
            for i in 0..3 {
                let (cx, cw) = self.detail_chip(i);
                let y = self.detail_ch_header_y() + 6.0 * d;
                self.push_clipped(out, Rect::new(cx, y, cw, 36.0 * d), "");
            }
        }
        self.title_rows_spots(out, probe);
    }

    /// The chapter rows: the download and translate buttons at the end of a row, then the row.
    fn title_rows_spots(&self, out: &mut Vec<HoverSpot>, probe: Option<(f32, f32)>) {
        let d = self.density;
        let n = if self.title_flow_on() { self.title_rows().len() } else { self.visible_detail_chapters().len() };
        let Some(first) = self.detail_row_rect(0) else { return };
        // Columns: the rows of a line sit side by side, so near the probe is a whole line.
        let cols = self.title_cols().0.max(1);
        for i in Self::rows_near(probe, first.y, first.h, n.div_ceil(cols)).flat_map(|line| line * cols..(line * cols + cols).min(n)) {
            let Some(row) = self.detail_row_rect(i) else { continue };
            if self.title_flow_on() {
                if let Some(g) = self.title_row_geom(i) {
                    if !self.selecting_chapters() {
                        if let Some(t) = g.translate {
                            self.push_clipped(out, t, "");
                        }
                        if let Some(e) = g.end {
                            self.push_clipped(out, e, "");
                        }
                    }
                }
            } else {
                // Classic: the end 58 dp is the download button, the 48 before it translate.
                let dl = Rect::new(row.x + row.w - 58.0 * d, row.y, 58.0 * d, row.h);
                self.push_clipped(out, dl, "");
                if self.shows_translate_circle() {
                    self.push_clipped(out, Rect::new(row.x + row.w - 106.0 * d, row.y, 48.0 * d, row.h), "");
                }
            }
            self.push_clipped(out, row, "");
        }
    }
}
