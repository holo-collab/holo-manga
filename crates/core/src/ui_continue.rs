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
    /// The title and where it carries on on one line, built once when the list is loaded.
    pub line: String,
}

/// Builds one Continue/Pickup card for `m` starting at `chapter_id`, advancing to the next
/// chapter when `chapter_id` is already read (or returning `None` if read to the end).
pub(crate) fn continue_item_for(m: MangaItem, chapter_id: i64, db: &MangaDb, pct_label: bool) -> Option<ContinueItem> {
    let chs = db.list_chapters(m.id).unwrap_or_default();
    let i = chs.iter().position(|c| c.id == chapter_id)?;
    let c = &chs[i];
    let anime = m.kind == 1;
    let novel = m.kind == 2;
    // The list is newest first, so newer chapters sit at indices < i; advance to the next unread one.
    let (target, label, progress) = if c.read {
        let next = chs[..i].iter().rev().find(|ch| !ch.read)?;
        (next.id, format!("Next: {}", next.name), 0.0)
    } else if novel && c.last_page_read > 0 {
        let p = (c.last_page_read as f32 / 1000.0).clamp(0.0, 1.0);
        let pct = novel_progress_pct(c.last_page_read);
        let lbl = if pct_label { format!("{} · {}% read", c.name, pct) } else { format!("{} · {}%", c.name, pct) };
        (c.id, lbl, p)
    } else if pct_label && !anime && c.last_page_read > 0 && c.total_pages > 0 {
        let p = (c.last_page_read as f32 / c.total_pages as f32).clamp(0.0, 1.0);
        (c.id, format!("{} · {}% read", c.name, (p * 100.0).round() as i32), p)
    } else if !pct_label && c.last_page_read > 0 {
        let p = if c.total_pages > 0 { (c.last_page_read as f32 / c.total_pages as f32).clamp(0.0, 1.0) } else { 0.0 };
        (c.id, format!("{} · page {}", c.name, c.last_page_read + 1), p)
    } else {
        (c.id, c.name.clone(), 0.0)
    };
    let title = m.title.clone();
    let line = format!("{title} · {label}");
    Some(ContinueItem { manga: m, title, label, progress, chapter_id: target, line })
}

/// The Continue row from reading history: the newest series of `library` that still has
/// something left, skipping any read to the end. (Built whatever the window size: the window
/// can widen later.) Reads history and chapter lists, so during a library check it runs on the
/// host's writing thread with the library read.
pub(crate) fn continue_items_for(library: &[MangaItem], kind: i32, db: &MangaDb) -> Vec<ContinueItem> {
    let mut items = Vec::new();
    let Ok(history) = db.list_history(40, kind) else { return items };
    let mut seen = HashSet::new();
    for h in history {
        if !items.is_empty() {
            break;
        }
        if !seen.insert(h.manga_id) {
            continue;
        }
        let Some(m) = library.iter().find(|m| m.id == h.manga_id).cloned() else { continue };
        if let Some(item) = continue_item_for(m, h.chapter_id, db, false) {
            items.push(item);
        }
    }
    items
}

/// Classic's flat Continue strip, under the category tabs.
const STRIP_H: f32 = 56.0;
impl AppState {
    /// Rebuilds the row from reading history (see [`continue_items_for`]).
    pub(crate) fn reload_continue_items(&mut self, db: &MangaDb) {
        self.continue_items = continue_items_for(&self.library, self.kind(), db);
    }

    /// Wide enough for a row of cards: computers and an unfolded Fold.
    fn continue_row_fits(&self) -> bool {
        self.content_width() >= 600.0 * self.density
    }

    pub fn shows_continue_row(&self) -> bool {
        self.screen == Screen::Main(MainTab::Library)
            && (self.continue_row_fits() || self.library_flow())
            && !self.continue_items.is_empty()
            && self.library_query.is_empty()
            && !self.search_active
            && !self.private_chip
    }

    /// Modern shows the card on the chip row, at the right.
    pub fn continue_on_strip(&self) -> bool {
        self.modern() && self.shows_continue_row() && !self.library_flow()
    }

    /// True when there is a row under the header for chips, the Continue card, or both.
    pub fn library_strip(&self) -> bool {
        self.has_category_tabs() || self.continue_on_strip()
    }

    /// How wide Modern's Continue card is: 38% of the page, from 260 to 340 dp.
    pub fn continue_card_w(&self) -> f32 {
        let d = self.density;
        (self.content_width() * 0.38).clamp(260.0 * d, 340.0 * d)
    }

    /// What the chips give up on their row: the card and the gaps around it.
    pub fn continue_reserve(&self) -> f32 {
        if self.continue_on_strip() { self.continue_card_w() + 2.0 * ui_parts::MARGIN_DP * self.density } else { 0.0 }
    }

    /// The Library's top, under the chip row and the filter banner.
    fn library_top(&self) -> f32 {
        let d = self.density;
        let mut top = self.header_bottom();
        if self.library_strip() {
            top += self.cat_strip_h();
        }
        if self.has_library_banner() && !self.lib_titles().is_empty() {
            top += 32.0 * d;
        }
        top
    }

    /// Where the covers (or list) start. Classic's flat strip sits above them; Modern's card
    /// is already on the chip row.
    pub fn library_grid_top(&self) -> f32 {
        if let Some(f) = self.library_flow_layout() {
            return f.grid_top;
        }
        self.library_top() + if self.shows_continue_row() && !self.modern() { STRIP_H * self.density } else { 0.0 }
    }

    /// The Continue card: one small card at the right of Modern's chip row, or Classic's flat
    /// strip across the page. None when nothing shows.
    pub fn continue_card(&self) -> Option<Rect> {
        if !self.shows_continue_row() || self.continue_items.is_empty() {
            return None;
        }
        let d = self.density;
        if self.library_flow() {
            return self.library_flow_layout().and_then(|f| f.continue_card);
        }
        if self.modern() {
            let w = self.continue_card_w();
            let x = self.content_left() + self.content_width() - ui_parts::MARGIN_DP * d - w;
            let y = self.header_bottom() + self.strip_top_pad();
            return Some(Rect::new(x, y, w, ui_library::CONTINUE_H_DP * d));
        }
        Some(Rect::new(self.content_left(), self.library_top(), self.content_width(), STRIP_H * d))
    }

    /// The same as a list, for the hover spots.
    pub fn continue_cards(&self) -> Vec<Rect> {
        self.continue_card().into_iter().collect()
    }

    /// Opens the reader where the Continue card says.
    pub(crate) fn open_continue(&mut self, db: &MangaDb) {
        let Some(item) = self.continue_items.first().cloned() else { return };
        let chs = db.list_chapters(item.manga.id).unwrap_or_default();
        match chs.iter().position(|c| c.id == item.chapter_id) {
            Some(ci) => self.open_reader(item.manga, chs, ci),
            None => self.open_manga_detail(item.manga, db),
        }
    }

    /// Handles a tap on the Continue card: tapping the cover thumbnail opens the title's
    /// detail page (matching History rows and pickup cards); tapping the rest carries on.
    pub(crate) fn tap_continue_card(&mut self, x: f32, y: f32, db: &MangaDb) {
        let on_cover = self.continue_thumb_rect().is_some_and(|t| {
            let pad = 6.0 * self.density;
            x < t.x + t.w + pad && y >= t.y - pad && y <= t.y + t.h + pad
        });
        if on_cover {
            if let Some(item) = self.continue_items.first().cloned() {
                self.open_manga_detail(item.manga, db);
            }
            return;
        }
        self.open_continue(db);
    }

    /// A tap in Classic's flat strip. True when it was in the strip's band (handled or not).
    /// Modern's card is on the chip row, where the chips' own taps look for it first.
    pub(crate) fn continue_row_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        if !self.shows_continue_row() || self.modern() || y >= self.library_grid_top() {
            return false;
        }
        if self.continue_card().is_some_and(|r| r.contains(x, y)) {
            self.tap_continue_card(x, y, db);
        }
        true
    }
}
