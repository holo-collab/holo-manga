//! Modern's header: which controls the current page has, and where they are. The drawing
//! side builds the same rectangles from the same function, so a tap lands where a button is
//! drawn. Classic keeps its old header and its own tap areas (see `handle_tap`).

use super::glass_parts::{self as gp, HeaderKind, HeaderRects, Trailing};
use super::*;

impl AppState {
    /// The kind of header and its right-hand controls for the screen, in Modern. `None` for
    /// screens that have no header of this kind (the reader, the player, the setup pages).
    /// The controls' order is the order of the boxes in [AppState::header_rects]:
    /// Browse: search, Extensions (Languages on the Extensions page) · Library: search, filter (a computer also has refresh; under the Private chip, a lock instead) · Updates: nothing on a phone, refresh on a computer · History: Clear ·
    /// a source: Website, search ·
    /// Languages and Model: search · a search page: language, search · a title: refresh
    /// (or, while picking, Select all) · repositories: Add repo · categories: Add.
    pub fn header_spec(&self) -> Option<(HeaderKind, Trailing)> {
        let spec = self.header_spec_page()?;
        // A page in the two-column More page's right column is a column's page: its name and
        // its own buttons over it, no Back (the list is beside it).
        if self.more_two_col() && Self::more_page_row(&self.screen).is_some() && spec.0 == HeaderKind::Opened {
            return Some((HeaderKind::Tab, spec.1));
        }
        Some(spec)
    }

    fn header_spec_page(&self) -> Option<(HeaderKind, Trailing)> {
        let text = || self.header_words_w();
        Some(match &self.screen {
            // Picking covers: the same skeleton as every opened page, Close and Select all.
            Screen::Main(MainTab::Library) if self.library_flow() && self.selecting_titles() => (HeaderKind::Opened, Trailing::Text(text())),
            // The Private chip: search, filter and a lock button (on a computer the lock is where
            // the refresh button is: the private titles are not checked from here).
            Screen::Main(MainTab::Library) if self.lock_button_shown() => (HeaderKind::Tab, Trailing::Icons(3)),
            // The refresh button is gone on a phone: pulling the page down does that.
            Screen::Main(MainTab::Library) if !self.desktop => (HeaderKind::Tab, Trailing::Icons(2)),
            Screen::Main(MainTab::Library) => (HeaderKind::Tab, Trailing::Icons(3)),
            // A phone has no refresh button: pulling the page down checks. A computer keeps it.
            // The glass phone: search and mark all read, in one capsule.
            Screen::Main(MainTab::Updates) if self.glass_page() => (HeaderKind::Tab, Trailing::Icons(if self.desktop { 3 } else { 2 })),
            Screen::Main(MainTab::Updates) if !self.desktop => (HeaderKind::Tab, Trailing::None),
            Screen::Main(MainTab::Updates) => (HeaderKind::Tab, Trailing::Icons(1)),
            // The glass page has search and a trash button (it asks before it clears), in one capsule.
            Screen::Main(MainTab::History) if self.glass_page() => (HeaderKind::Tab, Trailing::Icons(2)),
            Screen::Main(MainTab::History) => (HeaderKind::Tab, Trailing::Text(text())),
            // The sources page: search, Languages, and the Extensions button. The Extensions page is an
            // opened page on the glass phone: Back, search and Languages.
            Screen::Main(MainTab::Browse) if self.ext_has_back() => (HeaderKind::Opened, Trailing::Icons(2)),
            Screen::Main(MainTab::Browse) if self.browse_subtab != BrowseSubTab::Migrate => (HeaderKind::Tab, Trailing::Icons(if self.ext_page_open() { 2 } else { 3 })),
            Screen::Main(_) => (HeaderKind::Tab, Trailing::None),
            // A source: search, the site's own page, and overflow menu when saved titles or settings exist.
            Screen::SourceBrowse if self.glass_page() => (HeaderKind::Opened, Trailing::Icons(if self.active_source_has_menu() { 3 } else { 2 })),
            // The glass phone's search page: Back and a field (drawn and tapped as one piece).
            Screen::GlobalSearch if self.glass_page() => (HeaderKind::Opened, Trailing::None),
            Screen::SourceBrowse | Screen::GlobalSearch | Screen::MigrateSearch => (HeaderKind::Opened, Trailing::TextIcon(text())),
            Screen::Languages | Screen::TranslateModels => (HeaderKind::Opened, Trailing::Icons(1)),
            Screen::MangaDetail if self.selecting_chapters() => (HeaderKind::Opened, Trailing::Text(text())),
            // A computer's Modern title page: Refresh, optional Airing Bell, and More (a phone pulls the page down).
            Screen::MangaDetail if self.desk_title() => (HeaderKind::Opened, Trailing::Icons(if self.detail_airing_bell_shown() { 3 } else { 2 })),
            Screen::MangaDetail => (HeaderKind::Opened, Trailing::Icons(if self.detail_airing_bell_shown() { 2 } else { 1 })),
            Screen::Extensions => (HeaderKind::Opened, Trailing::Icons(1)),
            Screen::Categories | Screen::MigrateList | Screen::MigrateSource => (HeaderKind::Opened, Trailing::Text(text())),
            Screen::Statistics if self.glass_page() => (HeaderKind::Opened, Trailing::Icons(1)),
            Screen::Statistics => (HeaderKind::Opened, Trailing::Text(text())),
            Screen::TrackingLinkLibrary if !self.library_header_word().is_empty() => (HeaderKind::Opened, Trailing::Text(text())),
            Screen::AiringSchedule => (HeaderKind::Opened, Trailing::Text(text())),
            Screen::Reader | Screen::NovelReader | Screen::Player | Screen::Setup(_) => return None,
            // The two-pane Settings: the section's name over its page. Back is above the list.
            Screen::SettingsSub(_) if self.settings_two_pane() => (HeaderKind::Tab, Trailing::None),
            // The two-column More page: the section's name over its column; the form of the AI
            // service is an opened page with its Back.
            Screen::SettingsSub(sec) if self.more_two_col() && Self::in_more_list(*sec) => (HeaderKind::Tab, Trailing::None),
            _ => (HeaderKind::Opened, Trailing::None),
        })
    }

    /// The words of the header's text capsule, if it has one.
    pub fn header_words(&self) -> &'static str {
        match &self.screen {
            Screen::Main(MainTab::Library) if self.library_flow() && self.selecting_titles() => "Select all",
            Screen::Main(MainTab::History) if !self.glass_page() => "Clear",
            Screen::SourceBrowse if !self.glass_page() => if self.active_source_has_menu() { "More" } else { "Website" },
            Screen::MangaDetail => "Select all",
            Screen::Categories => "Add",
            Screen::MigrateList | Screen::MigrateSource => "Targets",
            Screen::Statistics if !self.glass_page() => "Reset",
            Screen::TrackingLinkLibrary => self.library_header_word(),
            Screen::AiringSchedule => "Refresh",
            _ => "",
        }
    }

    /// How wide (pixels) the text capsule's words are: what the drawing side last measured
    /// for these words, else a guess (it only matters for the first frame).
    fn header_words_w(&self) -> f32 {
        let d = self.density;
        let (key, w) = self.header_text.get();
        let words = self.header_words();
        let want = if words.is_empty() { self.lang_chip_key() } else { header_words_key(words, d) };
        if key == want && w > 0.0 {
            return w;
        }
        let chars = if words.is_empty() { self.lang_chip_text().chars().count() } else { words.chars().count() };
        chars as f32 * 0.55 * 15.0 * d
    }

    fn lang_chip_key(&self) -> u64 {
        header_words_key(&self.lang_chip_text(), self.density)
    }

    /// The key the drawing side stores the measured width of the capsule's words under.
    pub fn header_words_key_now(&self) -> u64 {
        let words = self.header_words();
        if words.is_empty() { self.lang_chip_key() } else { header_words_key(words, self.density) }
    }

    /// The drawing side tells how wide the capsule's words really are.
    pub fn set_header_words_w(&self, w: f32) {
        self.header_text.set((self.header_words_key_now(), w));
    }

    /// Modern: where the header's parts are on this screen.
    pub fn header_rects(&self) -> HeaderRects {
        let (kind, trailing) = self.header_spec().unwrap_or((HeaderKind::Tab, Trailing::None));
        let cy = gp::header_cy(self.top_ins, self.density);
        gp::header(kind, self.content_left(), self.header_span(), cy, self.density, trailing)
    }

    /// True when a tap at (`x`, `y`) is on the header's control number `i` (Modern), or, in
    /// Classic, when the old test `classic` holds.
    pub(crate) fn header_box_hit(&self, i: usize, x: f32, y: f32, classic: bool) -> bool {
        if !self.modern() {
            return classic;
        }
        let h = self.header_rects();
        i < h.n_boxes && h.boxes[i].contains(x, y)
    }

    /// Where the Back button of an opened page is (in the page's own positions), `None` on a
    /// main tab and on the pages that have their own controls (the reader, the player, the
    /// first-start guide). A click on it goes back. Modern's is the header's round button;
    /// Classic's is its 54 dp zone at the left of the header.
    pub fn back_rect(&self) -> Option<Rect> {
        if matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player | Screen::Setup(_)) {
            return None;
        }
        if matches!(self.screen, Screen::Main(_)) && !self.ext_has_back() {
            return None;
        }
        if self.settings_two_pane() {
            return Some(self.settings_list_back());
        }
        if self.modern() {
            return self.header_rects().lead;
        }
        let d = self.density;
        Some(Rect::new(self.content_left(), self.top_ins, 54.0 * d, 54.0 * d))
    }

    /// How far right a tap still counts as Back on an opened page: Modern's Back is a 44 dp
    /// round button; a few dp past it still count. Classic's is the old 54 dp zone.
    pub(crate) fn back_zone_right(&self) -> f32 {
        let d = self.density;
        if !self.modern() {
            return self.content_left() + 54.0 * d;
        }
        if self.settings_two_pane() {
            let b = self.settings_list_back();
            return b.x + b.w + 6.0 * d;
        }
        self.header_rects().lead.map_or(self.content_left() + 54.0 * d, |l| l.x + l.w + 6.0 * d)
    }
}

/// The key a measured width of header words is stored under.
pub fn header_words_key(words: &str, d: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (words, d.to_bits()).hash(&mut h);
    h.finish()
}
