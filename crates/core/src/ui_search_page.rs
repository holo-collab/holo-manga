//! The search-all-sources page (and the migrate page, which works the same):
//! one sideways row of covers per source that found something, a line for each
//! source still searching, failed or empty, as Mihon lays it out.

use super::*;

/// One source's answer to the search.
#[derive(Clone, Debug)]
pub struct SearchGroup {
    pub source_id: i64,
    /// "Source (LANG)".
    pub name: String,
    pub loading: bool,
    pub items: Vec<MangaItem>,
    /// Why the source gave no answer, when it failed.
    pub error: Option<String>,
}

/// A line of the page: the language chip row, a source heading, a source's
/// row of covers, or one line for a source with nothing to show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SearchRow {
    Chips,
    Header(usize),
    Carousel(usize),
    Line(usize),
}

const CHIPS_H: f32 = 44.0;
const HEADER_H: f32 = 40.0;
const LINE_H: f32 = 40.0;
const CAROUSEL_H: f32 = 200.0;
/// A cover card in a row: width, gap, and the cover's own height.
pub const CARD_W: f32 = 100.0;
pub const CARD_GAP: f32 = 10.0;
pub const COVER_H: f32 = 142.0;
const ROW_PAD: f32 = 16.0;

impl SearchGroup {
    pub fn waiting(source_id: i64, name: String) -> Self {
        SearchGroup { source_id, name, loading: true, items: Vec::new(), error: None }
    }
}

/// Results first, then sources still searching, then failures, then empty; by name within each.
fn sort_groups(groups: &mut [SearchGroup]) {
    groups.sort_by_key(|g| {
        let bucket = if !g.items.is_empty() {
            0u8
        } else if g.loading {
            1
        } else if g.error.is_some() {
            2
        } else {
            3
        };
        (bucket, g.name.to_lowercase())
    });
}

impl AppState {
    fn search_groups(&self, migrate: bool) -> &[SearchGroup] {
        if migrate { &self.migrate_results } else { &self.global_results }
    }

    /// The page as drawn: `(y, height, row)` from just under the top bar.
    pub fn search_page_layout(&self, migrate: bool) -> Vec<(f32, f32, SearchRow)> {
        let d = self.density;
        let mut out = vec![(0.0, CHIPS_H * d, SearchRow::Chips)];
        let mut y = CHIPS_H * d;
        for (i, g) in self.search_groups(migrate).iter().enumerate() {
            if g.items.is_empty() {
                out.push((y, LINE_H * d, SearchRow::Line(i)));
                y += LINE_H * d;
            } else {
                out.push((y, HEADER_H * d, SearchRow::Header(i)));
                y += HEADER_H * d;
                out.push((y, CAROUSEL_H * d, SearchRow::Carousel(i)));
                y += CAROUSEL_H * d;
            }
        }
        out
    }

    /// Left edge of card `idx` in a row that has not been swiped.
    pub fn search_card_x(&self, idx: usize) -> f32 {
        (ROW_PAD + idx as f32 * (CARD_W + CARD_GAP)) * self.density
    }

    /// How far a source's row has been swiped to the left.
    pub fn search_row_offset(&self, source_id: i64) -> f32 {
        self.search_row_offsets.get(&source_id).copied().unwrap_or(0.0)
    }

    fn search_row_max(&self, cards: usize) -> f32 {
        let d = self.density;
        let full = self.search_card_x(cards) - CARD_GAP * d + ROW_PAD * d;
        (full - self.width).max(0.0)
    }

    /// A source answered the search for `query`. Answers to an older search are dropped.
    pub fn on_global_search_loaded(&mut self, source_id: i64, query: &str, items: Vec<MangaItem>, error: Option<String>) {
        let error = error.filter(|e| !e.trim().is_empty());
        for migrate in [false, true] {
            let current = if migrate { &self.migrate_query } else { &self.global_query };
            if current != query {
                continue;
            }
            let groups = if migrate { &mut self.migrate_results } else { &mut self.global_results };
            let mut hit = false;
            for g in groups.iter_mut().filter(|g| g.source_id == source_id && g.loading) {
                g.loading = false;
                g.items = items.clone();
                g.error = if items.is_empty() { error.clone() } else { None };
                hit = true;
            }
            if hit {
                sort_groups(groups);
            }
        }
    }

    /// The source whose row of covers is under (x, y), for a finger going down.
    pub(super) fn search_row_at(&self, y: f32) -> Option<i64> {
        let migrate = match self.screen {
            Screen::GlobalSearch => false,
            Screen::MigrateSearch => true,
            _ => return None,
        };
        let rel = y - self.header_bottom() + self.scroll_y;
        self.search_page_layout(migrate).into_iter().find_map(|(ry, rh, row)| match row {
            SearchRow::Carousel(i) if rel >= ry && rel < ry + rh => self.search_groups(migrate).get(i).map(|g| g.source_id),
            _ => None,
        })
    }

    /// A finger moving on the page. Returns true when it is swiping a row of
    /// covers sideways (the page itself then stays put).
    pub(super) fn drag_search_row(&mut self, x: f32, y: f32) -> bool {
        let Some((source_id, start)) = self.search_row_drag else { return false };
        let (dx, dy) = (x - self.touch.start_x, y - self.touch.start_y);
        if self.search_row_sideways.is_none() {
            self.search_row_sideways = Some(dx.abs() > dy.abs());
        }
        if self.search_row_sideways != Some(true) {
            return false;
        }
        let migrate = self.screen == Screen::MigrateSearch;
        let cards = self.search_groups(migrate).iter().find(|g| g.source_id == source_id).map_or(0, |g| g.items.len());
        let max = self.search_row_max(cards);
        self.search_row_offsets.insert(source_id, (start - dx).clamp(0.0, max));
        true
    }

    /// A tap on the search page.
    pub(super) fn search_page_tap(&mut self, x: f32, y: f32, migrate: bool, db: &MangaDb) {
        let d = self.density;
        let rel = y - self.header_bottom() + self.scroll_y;
        let Some((_, _, row)) = self.search_page_layout(migrate).into_iter().find(|(ry, rh, _)| rel >= *ry && rel < ry + rh) else {
            return;
        };
        let groups = self.search_groups(migrate).to_vec();
        match row {
            SearchRow::Chips => {
                if x < self.search_card_x(0) + 96.0 * d {
                    self.source_lang_filter = match self.source_lang_filter.as_str() {
                        "EN" => "ALL",
                        "ALL" => "JA",
                        "JA" => "ID",
                        _ => "EN",
                    }
                    .into();
                    if migrate {
                        let q = self.migrate_query.clone();
                        self.run_migrate_search(q);
                    } else {
                        let q = self.global_query.clone();
                        self.start_global_search(q);
                    }
                }
            }
            SearchRow::Header(i) if !migrate => {
                let Some(g) = groups.get(i) else { return };
                if let Some(src) = self.resolve_source_info(g.source_id).cloned() {
                    let q = self.global_query.clone();
                    self.open_source_search(src, q);
                }
            }
            SearchRow::Header(_) => {}
            SearchRow::Carousel(i) => {
                let Some(g) = groups.get(i) else { return };
                let pos = x + self.search_row_offset(g.source_id) - ROW_PAD * d;
                if pos < 0.0 {
                    return;
                }
                let idx = (pos / ((CARD_W + CARD_GAP) * d)) as usize;
                let in_card = pos - idx as f32 * (CARD_W + CARD_GAP) * d <= CARD_W * d;
                let Some(m) = g.items.get(idx).cloned().filter(|_| in_card) else { return };
                if migrate {
                    if let Some(old) = self.migrate_manga.clone() {
                        self.migrate_confirm = Some(MigrateConfirmState {
                            old_manga: old,
                            new_manga: m,
                            new_source_name: g.name.clone(),
                            migrate_chapters: true,
                            migrate_categories: true,
                            delete_old: true,
                            migrating: false,
                        });
                    }
                } else {
                    self.open_manga_detail(m, db);
                }
            }
            SearchRow::Line(i) => {
                if let Some(e) = groups.get(i).and_then(|g| g.error.clone()) {
                    self.toast(e);
                }
            }
        }
    }

    /// "4 of 26 sources found something · 3 still searching".
    pub fn search_summary(&self, migrate: bool) -> String {
        let groups = self.search_groups(migrate);
        let found = groups.iter().filter(|g| !g.items.is_empty()).count();
        let waiting = groups.iter().filter(|g| g.loading).count();
        if waiting > 0 {
            format!("{found} of {} sources found something · {waiting} searching", groups.len())
        } else {
            format!("{found} of {} sources found something", groups.len())
        }
    }
}
