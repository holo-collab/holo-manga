//! On a phone, the thing under the finger lights up the moment it is touched, so a slow
//! answer doesn't look like a missed tap. A computer has its hover light instead.

use super::*;

impl AppState {
    /// The point is on the phone's floating tab bar and its glass is on (Modern with Frosted
    /// glass): the bar lifts the chosen mark as a lens instead of growing or laying a patch.
    pub(crate) fn on_glass_tab_bar(&self, x: f32, y: f32) -> bool {
        self.settings.frosted_glass && self.floating_bar() && !self.library_tray_drawn() && self.nav_bar_rect().contains(x, y)
    }

    /// What lights up for a touch at (x, y): a button, or a row or cover of the list.
    /// The point (x, y) is in the page's own positions; the answer is in the window's, where it
    /// is drawn (beside a side rail the page is drawn shifted right).
    pub(crate) fn press_target(&self, x: f32, y: f32) -> Option<Rect> {
        let shift = self.frame_shift();
        self.press_target_in_page(x, y).map(|r| Rect::new(r.x + shift, r.y, r.w, r.h))
    }

    fn press_target_in_page(&self, x: f32, y: f32) -> Option<Rect> {
        if self.desktop || matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player) {
            return None;
        }
        // Frosted segmented pills lift their own glass droplet: never paint a flat pressed patch over them.
        if self.hit_scrub_seg(x, y).is_some() {
            return None;
        }
        // What is open over the page covers it: only its own parts light up, never a cover or
        // a row of the page behind (not even where the sheet is empty).
        if self.modal_open() {
            return self.hover_spots_at_probe(Some((x, y))).into_iter().find(|s| s.rect.contains(x, y)).map(|s| s.rect);
        }
        // The tab bar (and compact pill) lift their own glass: no flat patch on top.
        if self.on_glass_tab_bar(x, y) || (self.bar_is_mini() && self.mini_bar_hit_rect().contains(x, y)) {
            return None;
        }
        if let Some(s) = self.hover_spots_at_probe(Some((x, y))).into_iter().find(|s| s.rect.contains(x, y)) {
            return Some(s.rect);
        }
        let row_of = |layout: Vec<(f32, f32, bool)>| {
            layout
                .into_iter()
                .find(|&(ry, h, item)| item && y >= ry && y < ry + h)
                .map(|(ry, h, _)| Rect::new(self.content_left(), ry, self.history_row_w(), h))
        };
        match &self.screen {
            Screen::MangaDetail => self.detail_row_at(x, y).and_then(|r| self.detail_row_rect(r)),
            Screen::Main(MainTab::History) => {
                row_of(self.history_layout().into_iter().map(|(ry, h, r)| (ry, h, matches!(r, HistoryRow::Item(_)))).collect())
            }
            // The glass page's rows are inside their cards.
            Screen::Downloads if self.modern() => self.downloads_layout().into_iter().find_map(|(ry, h, r)| match r {
                DlRow::Job(i) if y >= ry && y < ry + h => self.download_job_parts(i).map(|p| p.row),
                _ => None,
            }),
            Screen::Downloads => row_of(self.downloads_layout().into_iter().map(|(ry, h, r)| (ry, h, matches!(r, DlRow::Job(_)))).collect()),
            Screen::Main(MainTab::Library) if self.library_is_list() => {
                let i = self.library_cover_at(x, y).filter(|_| self.cover_menu.is_none())?;
                self.library_list_row(i).map(|r| r.row)
            }
            Screen::Main(MainTab::Library) if self.settings.library_display != LibraryDisplay::List => {
                let comfortable = self.library_comfortable();
                let top = self.library_grid_top();
                let n = self.visible_library_count();
                let hit = if self.library_flow() { self.library_cover_at(x, y).filter(|_| self.cover_menu.is_none()) } else { self.hit_manga_grid(x, y, top, n, comfortable) };
                hit.map(|i| {
                    let r = self.grid_card_rect(i, top, comfortable);
                    Rect::new(r.x, r.y, r.w, r.h + self.grid_metrics(comfortable).below)
                })
            }
            _ => None,
        }
    }
}
