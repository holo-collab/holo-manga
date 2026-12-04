//! "Continue reading" at the top of a wide Library: the last few series read (that still
//! have something left), each saying where it carries on. One click carries on.

use super::*;

/// One card in the Continue reading row.
#[derive(Clone, Debug)]
pub struct ContinueItem {
    pub manga: MangaItem,
    pub title: String,
    /// Where it carries on: "Ch 2 · page 5", or "Next: Ch 3" after a finished chapter.
    pub label: String,
    /// How far into that chapter, 0 to 1.
    pub progress: f32,
    pub chapter_id: i64,
}

/// Atlas keys of cover washes start with this; the host turns such an answer into a wash.
pub const COVER_WASH_PREFIX: &str = "wash:";
/// A wash made for the dark look, and for the light look (each is kept dim or pale enough to
/// read over, in its own way).
pub const COVER_WASH_DARK: &str = "wash:dark:";
pub const COVER_WASH_LIGHT: &str = "wash:light:";

const ROW_H: f32 = 100.0;
const CARD_H: f32 = 80.0;

impl AppState {
    /// Rebuilds the row from reading history: the newest few library series, skipping any
    /// read to the end. (Built whatever the window size: the window can widen later.)
    pub(crate) fn reload_continue_items(&mut self, db: &MangaDb) {
        self.continue_items.clear();
        let Ok(history) = db.list_history(40, self.kind()) else { return };
        let mut seen = HashSet::new();
        for h in history {
            if self.continue_items.len() >= 3 {
                break;
            }
            if !seen.insert(h.manga_id) {
                continue;
            }
            let Some(m) = self.library.iter().find(|m| m.id == h.manga_id).cloned() else { continue };
            let chs = db.list_chapters(m.id).unwrap_or_default();
            let Some(i) = chs.iter().position(|c| c.id == h.chapter_id) else { continue };
            let c = &chs[i];
            // The list is newest first, so the chapter after this one is at i - 1.
            let (target, label, progress) = if c.read {
                match i.checked_sub(1).map(|j| &chs[j]) {
                    Some(next) => (next.id, format!("Next: {}", next.name), 0.0),
                    None => continue,
                }
            } else if c.last_page_read > 0 {
                let p = if c.total_pages > 0 { c.last_page_read as f32 / c.total_pages as f32 } else { 0.0 };
                (c.id, format!("{} · page {}", c.name, c.last_page_read + 1), p.clamp(0.0, 1.0))
            } else {
                (c.id, c.name.clone(), 0.0)
            };
            let title = m.title.clone();
            self.continue_items.push(ContinueItem { manga: m, title, label, progress, chapter_id: target });
        }
    }

    /// The desktop's cover wash is wanted: Modern, frosted glass on, a main screen, and a
    /// title to take the colours from (the newest in Continue reading). Never for a private
    /// title: the private library keeps its covers out of the shared window.
    pub fn cover_wash_wanted(&self) -> bool {
        self.desktop
            && self.settings.look == Look::Modern
            && self.settings.frosted_glass
            && matches!(self.screen, Screen::Main(_))
            && self.continue_items.first().is_some_and(|c| !c.manga.is_private)
    }

    /// The atlas key the wash of the current Continue cover lives under, when one is wanted.
    /// Built again only when the title or the dark/light look changes.
    pub fn cover_wash_key(&mut self) -> Option<&str> {
        if !self.cover_wash_wanted() {
            return None;
        }
        let dark = self.dark();
        let m = &self.continue_items.first()?.manga;
        if self.wash_key.0 != m.id || self.wash_key.1.is_empty() || self.wash_key.1.starts_with(COVER_WASH_DARK) != dark {
            let prefix = if dark { COVER_WASH_DARK } else { COVER_WASH_LIGHT };
            self.wash_key = (m.id, format!("{prefix}{}", m.cover_key()));
        }
        Some(&self.wash_key.1)
    }

    /// Ask for the current cover's pixels so a wash can be made from them (the host answers
    /// under the wash key, from its copy on disk when it has one). Allocates nothing while
    /// the answer is on its way or after a failure that is still waiting to be retried.
    pub fn request_cover_wash(&mut self) {
        if self.cover_wash_key().is_none() {
            return;
        }
        let key = self.wash_key.1.as_str();
        if self.requested_covers.contains(key) || self.cover_failures.get(key).is_some_and(|&(_, retry_at)| self.clock_ms < retry_at) {
            return;
        }
        let key = key.to_owned();
        let Some(m) = self.continue_items.first() else { return };
        let (source_id, url) = (m.manga.source_id, m.manga.thumbnail_url.clone());
        self.request_cover_if_needed(source_id, &key, &url);
    }

    /// Wide enough for a row of cards: computers and an unfolded Fold.
    fn continue_row_fits(&self) -> bool {
        self.content_width() >= 600.0 * self.density
    }

    pub fn shows_continue_row(&self) -> bool {
        self.screen == Screen::Main(MainTab::Library)
            && self.continue_row_fits()
            && !self.continue_items.is_empty()
            && self.library_query.is_empty()
            && !self.search_active
    }

    /// The Library's top, under the category tabs and the filter banner.
    fn library_top(&self) -> f32 {
        let d = self.density;
        let mut top = self.header_bottom();
        if self.has_category_tabs() {
            top += self.cat_strip_h();
        }
        if self.has_library_banner() && !self.library.is_empty() {
            top += 32.0 * d;
        }
        top
    }

    /// Where the covers (or list) start, below the Continue reading row when it shows.
    pub fn library_grid_top(&self) -> f32 {
        self.library_top() + if self.shows_continue_row() { ROW_H * self.density } else { 0.0 }
    }

    /// The cards, left to right.
    pub fn continue_cards(&self) -> Vec<Rect> {
        if !self.shows_continue_row() {
            return Vec::new();
        }
        let d = self.density;
        let gap = 12.0 * d;
        let w = ((self.content_width() - 32.0 * d - 2.0 * gap) / 3.0).min(380.0 * d);
        let y = self.library_top() + 12.0 * d;
        (0..self.continue_items.len())
            .map(|i| Rect::new(self.content_left() + 16.0 * d + i as f32 * (w + gap), y, w, CARD_H * d))
            .collect()
    }

    /// A tap in the row's band. True when it was in the band (handled or not).
    pub(crate) fn continue_row_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        if !self.shows_continue_row() || y >= self.library_grid_top() {
            return false;
        }
        let hit = self.continue_cards().into_iter().position(|r| r.contains(x, y));
        if let Some(item) = hit.and_then(|i| self.continue_items.get(i).cloned()) {
            let chs = db.list_chapters(item.manga.id).unwrap_or_default();
            if let Some(ci) = chs.iter().position(|c| c.id == item.chapter_id) {
                self.open_reader(item.manga, chs, ci);
            }
        }
        true
    }
}
