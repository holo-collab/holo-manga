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
        if side > 0.0 && x < side {
            let (start, item) = self.sidebar_layout();
            let i = ((y - start) / item).floor();
            if y < start || i as usize >= MainTab::ALL.len() {
                return None;
            }
            let rect = if self.modern() {
                // Modern's rows sit inside the inset panel; its margin is not a button.
                if !self.sidebar_rect().contains(x, y) {
                    return None;
                }
                let p = self.sidebar_rect();
                Rect::new(p.x + 12.0 * d, start + i * item, p.w - 24.0 * d, 44.0 * d)
            } else {
                Rect::new(8.0 * d, start + i * item, side - 16.0 * d, item)
            };
            return Some(HoverSpot { rect, tip: "" });
        }
        let lx = x - self.frame_shift();
        self.hover_spots()
            .into_iter()
            .find(|s| s.rect.contains(lx, y))
            .map(|s| HoverSpot { rect: Rect::new(s.rect.x + self.frame_shift(), s.rect.y, s.rect.w, s.rect.h), ..s })
    }

    /// The pointer moved to (x, y). True when the spot under it changed, so the window
    /// redraws and changes the pointer's shape.
    pub fn on_pointer_hover(&mut self, x: f32, y: f32, now_ms: u64) -> bool {
        let spot = if self.desktop { self.hover_spot_at(x, y) } else { None };
        if spot.map(|s| s.rect) == self.hover.map(|(s, _)| s.rect) {
            return false;
        }
        self.hover = spot.map(|s| (s, now_ms));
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

    /// This screen's clickable spots, in the page's own positions.
    pub(crate) fn hover_spots(&self) -> Vec<HoverSpot> {
        let d = self.density;
        let w = self.width;
        let icy = self.top_ins + 27.0 * d;
        // An icon centred `from_right` from the window's right edge, in the header.
        let icon = |from_right: f32, tip: &'static str| HoverSpot {
            rect: Rect::new(w - from_right * d - 22.0 * d, icy - 22.0 * d, 44.0 * d, 44.0 * d),
            tip,
        };
        let header = |left: f32, right: f32, tip: &'static str| HoverSpot {
            rect: Rect::new(w - left * d, self.top_ins + 6.0 * d, (left - right) * d, 42.0 * d),
            tip,
        };
        let anime = if self.screen == Screen::MangaDetail { self.detail_unit_plural() == "episodes" } else { self.kind() == 1 };
        let check_new = if anime { "Check for new episodes (F5)" } else { "Check for new chapters (F5)" };
        let mut out = Vec::new();
        if self.screen == Screen::Player {
            if let Some(p) = self.player.as_ref().filter(|p| p.osd_visible && !p.drawer_open) {
                out.push(HoverSpot { rect: self.player_back_rect(), tip: "Back (Esc)" });
                if self.modern() {
                    out.push(HoverSpot { rect: self.player_settings_rect(), tip: "Settings" });
                } else {
                    out.push(HoverSpot { rect: self.player_quality_rect(), tip: "" });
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
            return out;
        }
        if matches!(self.screen, Screen::Setup(_)) {
            return self.setup_hits().into_iter().map(|(rect, _)| HoverSpot { rect, tip: "" }).collect();
        }
        if self.screen == Screen::Reader {
            if self.reader_sheet_open {
                out.extend(self.reader_sheet_rows().into_iter().map(|(rect, _)| HoverSpot { rect, tip: "" }));
            } else if self.reader.as_ref().is_some_and(|r| r.hud_visible) {
                out.push(HoverSpot { rect: self.reader_back_button(), tip: "Back (Esc)" });
                out.push(HoverSpot { rect: self.reader_chapter_button(true), tip: if self.reader_bar_rtl() { "Next chapter" } else { "Previous chapter" } });
                out.push(HoverSpot { rect: self.reader_chapter_button(false), tip: if self.reader_bar_rtl() { "Previous chapter" } else { "Next chapter" } });
                out.push(HoverSpot { rect: self.reader_settings_button(), tip: "Reader settings" });
                if let Some(sw) = self.reader_translate_switch() {
                    out.push(HoverSpot { rect: sw, tip: "Show the translated or the original pages" });
                }
            }
            return out;
        }
        if self.search_active {
            return out;
        }
        if self.choice_menu.is_some() {
            out.extend(self.choice_rows().into_iter().map(|(rect, _, _)| HoverSpot { rect, tip: "" }));
            return out;
        }
        if self.shows_media_switch() {
            out.push(HoverSpot { rect: self.media_switch_rect(), tip: "" });
        }
        match &self.screen {
            Screen::Main(tab) => {
                if self.use_nav_rail() && !self.framed_main() {
                    let (start, item) = self.nav_rail_layout();
                    let rail = self.nav_rail_width();
                    let names = ["Library", "Updates", "History", "Browse", "More"];
                    for (i, name) in names.into_iter().enumerate() {
                        let tip = if self.wide_sidebar() { "" } else { name };
                        let rect = if self.modern() && self.wide_sidebar() {
                            // Modern's rows sit inside the inset panel.
                            let p = self.sidebar_rect();
                            Rect::new(p.x + 12.0 * d, start + i as f32 * item, p.w - 24.0 * d, 44.0 * d)
                        } else {
                            Rect::new(4.0 * d, start + i as f32 * item, rail - 8.0 * d, item)
                        };
                        out.push(HoverSpot { rect, tip });
                    }
                }
                match tab {
                    MainTab::Library => {
                        out.extend(self.continue_cards().into_iter().map(|rect| HoverSpot { rect, tip: "" }));
                        if self.modern() {
                            // Modern's capsule: its three boxes are where they are drawn.
                            let h = self.header_rects();
                            for (b, tip) in h.boxes[..h.n_boxes].iter().zip([find_tip!("Search library"), "Filter, sort and display", check_new]) {
                                out.push(HoverSpot { rect: *b, tip });
                            }
                        } else {
                            out.push(icon(132.0, find_tip!("Search library")));
                            out.push(icon(80.0, "Filter, sort and display"));
                            out.push(icon(28.0, check_new));
                        }
                    }
                    MainTab::Updates => {
                        out.push(icon(28.0, check_new));
                        for (ry, rh, _) in self.updates_layout(0.0) {
                            out.extend(self.updates_buttons_at(ry, rh).into_iter().map(|(rect, _)| HoverSpot { rect, tip: "" }));
                        }
                    }
                    MainTab::History => {
                        out.push(header(86.0, 0.0, ""));
                        for i in 0..self.history.len() {
                            if let Some(rect) = self.history_remove_rect(i) {
                                out.push(HoverSpot { rect, tip: "Remove from history" });
                            }
                        }
                    }
                    MainTab::Browse => match self.browse_subtab {
                        BrowseSubTab::Sources => {
                            out.push(icon(112.0, find_tip!("Search all sources")));
                            out.push(header(86.0, 14.0, ""));
                            for (i, (_, _, row)) in self.source_rows().into_iter().enumerate() {
                                let SourceRow::Site(ids) = row else { continue };
                                for (rect, b) in self.source_buttons(i) {
                                    let tip = match b {
                                        SourceButton::Pin if self.site_pinned(&ids) => "Unpin",
                                        SourceButton::Pin => "Pin to the top",
                                        SourceButton::Settings => "Site settings",
                                        SourceButton::Latest => "Newest titles",
                                    };
                                    out.push(HoverSpot { rect, tip });
                                }
                                out.extend(self.source_chips(i).into_iter().map(|(rect, _, _)| HoverSpot { rect, tip: "" }));
                            }
                        }
                        BrowseSubTab::Extensions => {
                            out.push(icon(112.0, find_tip!("Search extensions")));
                            out.push(header(86.0, 14.0, ""));
                        }
                        BrowseSubTab::Migrate => {}
                    },
                    MainTab::More => {}
                }
            }
            Screen::MangaDetail if self.selecting_chapters() => {
                let (close, all) = self.selection_header_rects();
                out.push(HoverSpot { rect: close, tip: "Stop selecting (Esc)" });
                out.push(HoverSpot { rect: all, tip: "" });
                out.extend(self.selection_bar().into_iter().map(|(rect, _)| HoverSpot { rect, tip: "" }));
            }
            _ => {
                out.push(HoverSpot { rect: Rect::new(0.0, self.top_ins, 54.0 * d, 54.0 * d), tip: "Back (Esc)" });
                match &self.screen {
                    Screen::MangaDetail => {
                        if self.title_menu.is_some() {
                            out.clear();
                            out.extend(self.title_menu_rows().into_iter().map(|(rect, _)| HoverSpot { rect, tip: "" }));
                            return out;
                        }
                        out.push(icon(28.0, check_new));
                        out.extend(self.title_action_buttons().into_iter().map(|(rect, _)| HoverSpot { rect, tip: "" }));
                        if let Some(fab) = self.detail_fab_rect() {
                            out.push(HoverSpot { rect: fab, tip: "" });
                        }
                    }
                    Screen::SourceBrowse => {
                        out.push(icon(30.0, find_tip!("Search this source")));
                        out.push(icon(94.0, "Open the website"));
                    }
                    Screen::Languages => out.push(icon(30.0, find_tip!("Find a language"))),
                    Screen::Downloads => {
                        for (_, _, row) in self.downloads_layout() {
                            if let DlRow::Job(i) = row {
                                for (rect, b) in self.download_job_buttons(i) {
                                    let tip = match b {
                                        DlButton::Cancel => "Cancel this download",
                                        DlButton::Dismiss => "Take it off this list",
                                        DlButton::Retry => "",
                                    };
                                    out.push(HoverSpot { rect, tip });
                                }
                            }
                        }
                    }
                    Screen::PrivateLibrary => {
                        out.push(icon(154.0, find_tip!("Search the private library")));
                        out.push(icon(106.0, "Filter, sort and display"));
                        out.push(header(84.0, 0.0, "Lock the private library"));
                    }
                    _ => {}
                }
            }
        }
        out
    }
}
