//! Big-screen mode: the home grid, the Manga and Anime tabs. Every title of the library's
//! own list (its sort and filters) is a cover tile; the highlight moves over them and the grid
//! scrolls to keep the highlighted cover fully on screen.
#![allow(dead_code)]

/// Shown when the library has nothing: the line, no words under it, the button.
pub const GRID_EMPTY: (&str, &str, &str) = ("Your library is empty", "", "Go to Browse");

/// Shown when titles exist but the library's filters hide every one.
pub const GRID_FILTERED: (&str, &str) = ("No titles match the filters", "");
/// The filtered state's button: it opens the library's Sort and filter panel.
pub const GRID_FILTERED_BUTTON: &str = "Sort and filter";

#[derive(Clone, Debug, Default)]
pub struct GridState {
    /// The highlighted title's long name sliding sideways: its id, how far it has slid (pixels)
    /// and how long it has been going (seconds).
    pub slide: Option<(u64, f32, f32)>,
    /// How far that name overflows its bar, as the drawing measured it.
    pub overflow: f32,
    /// The title whose name has already had its one slide; it rests until another is highlighted.
    pub done: Option<u64>,
    /// Where the grid stood when a title was opened: that title and the scroll, for the way back.
    pub opened: Option<(u64, f32)>,
}

use super::*;

/// How long the long title waits before it slides and after it has slid, in seconds.
const SLIDE_REST: f32 = 1.0;
/// How fast it slides, in letters per second: a long title takes the same time to read at any
/// screen size, and a longer one only takes longer by the letters it has more.
const SLIDE_LETTERS_PER_SEC: f32 = 9.0;
/// How wide an average letter of the title is, as a share of its text size.
const SLIDE_LETTER_WIDTH: f32 = 0.55;

impl AppState {
    /// The grid's own tiles, or nothing when the library's filters hide every title.
    fn bs_grid_empty_target(&self) -> Option<Target> {
        let g = super::big_parts::state_geom(self.big_content_rect(), self.height, true);
        Some(Target { id: 0, rect: g.button })
    }

    pub(crate) fn bs_grid_targets(&self) -> Vec<Target> {
        let lib = self.visible_library_shared();
        if lib.is_empty() {
            // Empty library: a button to Browse. Everything filtered out: a button to the filters.
            return self.bs_grid_empty_target().into_iter().collect();
        }
        let g = super::big_parts::grid_geom(self.window_w(), self.height);
        (0..lib.len()).map(|i| Target { id: lib[i].id as u64, rect: g.tile_rect(i, self.big.scroll) }).collect()
    }

    pub(crate) fn bs_grid_press(&mut self, b: PadButton, _now_ms: u64, db: &MangaDb) -> bool {
        let lib = self.visible_library_shared();
        if lib.is_empty() {
            // The empty state's one button takes you to Browse.
            if b == PadButton::A && self.lib_titles().is_empty() && self.big_focus_target().map(|t| t.id) == Some(0) {
                let tabs = self.big_tabs();
                let from = self.big_tab().and_then(|t| tabs.iter().position(|x| *x == t)).unwrap_or(0) as i32;
                let browse = tabs.iter().position(|x| *x == BigTab::Browse).unwrap_or(tabs.len() - 1) as i32;
                self.big_switch_tab(browse - from, db);
                return true;
            }
            // Every title is filtered out: A on the button, or Y anywhere, opens the filters.
            if matches!(b, PadButton::A | PadButton::Y) && !self.lib_titles().is_empty() {
                self.lib_sheet_open = true;
                return true;
            }
            return false;
        }
        let focus = self.big_focus_target().map(|t| t.id);
        let item = focus.and_then(|f| lib.iter().find(|m| m.id as u64 == f)).cloned();
        match b {
            PadButton::A => {
                let Some(item) = item else { return false };
                self.big.grid.opened = Some((item.id as u64, self.big.scroll_to));
                self.open_manga_detail(item, db);
                true
            }
            PadButton::X => {
                self.big_open_search(None, db);
                true
            }
            PadButton::Y => {
                if let Some(item) = item {
                    self.big_open_options(OptionsFor::Title(item));
                }
                true
            }
            PadButton::B => {
                // First back to the first cover and the top; only there does B go on to the menu.
                let first = lib[0].id as u64;
                if focus == Some(first) && self.big.scroll_to == 0.0 && self.big.scroll == 0.0 {
                    return false;
                }
                let tile = self.bs_grid_targets().into_iter().find(|t| t.id == first);
                self.big.scroll_to = 0.0;
                if self.reduced_motion() {
                    self.big.scroll = 0.0;
                }
                if let Some(t) = tile {
                    self.big.focus = Some(t.id);
                    self.big.focus_rect = t.rect;
                }
                true
            }
            _ => false,
        }
    }

    pub(crate) fn bs_grid_hints(&self) -> Vec<(PadButton, &'static str)> {
        if self.visible_library_shared().is_empty() {
            if self.lib_titles().is_empty() {
                return vec![(PadButton::A, self.tr(GRID_EMPTY.2)), (PadButton::Menu, self.tr("Menu"))];
            }
            return vec![(PadButton::A, self.tr(GRID_FILTERED_BUTTON)), (PadButton::Menu, self.tr("Menu"))];
        }
        vec![(PadButton::A, self.tr("Open")), (PadButton::B, self.tr("Back")), (PadButton::X, self.tr("Search")), (PadButton::Y, self.tr("Options")), (PadButton::Menu, self.tr("Menu"))]
    }

    pub(crate) fn bs_grid_scroll_room(&self) -> ScrollRoom {
        let area = self.big_content_rect();
        let g = super::big_parts::grid_geom(self.window_w(), self.height);
        let max = (g.content_h(self.visible_library_shared().len()) - area.h).max(0.0);
        ScrollRoom { max, area }
    }

    /// Moves the grid's own motion on; true while it is still moving. The long title waits a
    /// second, slides to its end, waits a second and jumps back, once.
    pub(crate) fn bs_grid_step(&mut self, dt: f32) -> bool {
        let Some((id, _, t)) = self.big.grid.slide else { return false };
        if self.big_page() != Some(BigPage::Grid) || self.big.focus != Some(id) || self.reduced_motion() {
            self.big.grid.slide = None;
            return false;
        }
        let speed = SLIDE_LETTERS_PER_SEC * SLIDE_LETTER_WIDTH * super::big_parts::BsText::CoverTitle.px(self.bs_scale());
        let slide_for = self.big.grid.overflow / speed;
        let t = t + dt;
        if t >= 2.0 * SLIDE_REST + slide_for {
            self.big.grid.slide = None;
            self.big.grid.done = Some(id);
            return false;
        }
        let off = ((t - SLIDE_REST).max(0.0) * speed).min(self.big.grid.overflow);
        self.big.grid.slide = Some((id, off, t));
        true
    }

    /// The drawing says how far the highlighted title's name overflows its bar (0 = it fits).
    /// A new long name starts its one slide; one that has had it, or any name under Reduce
    /// motion, stays still.
    pub fn big_grid_note_title(&mut self, id: u64, overflow: f32) {
        let g = &mut self.big.grid;
        if g.done != Some(id) && g.slide.map(|s| s.0) != Some(id) {
            g.done = None;
        }
        if overflow <= 0.5 || self.reduced_motion() {
            self.big.grid.slide = None;
            self.big.grid.done = Some(id);
            return;
        }
        let g = &mut self.big.grid;
        g.overflow = overflow;
        if g.done == Some(id) || g.slide.map(|s| s.0) == Some(id) {
            return;
        }
        g.slide = Some((id, 0.0, 0.0));
        self.big.nav.hooks_moving = true;
    }

    /// Called by the drawing before it draws the grid: puts the scroll back in range and the
    /// highlight and scroll back where they were when a title was opened and the person returns.
    pub fn big_grid_arrive(&mut self) {
        if self.big_page() != Some(BigPage::Grid) {
            return;
        }
        self.big_settle_scroll();
        if let Some((id, scroll)) = self.big.grid.opened.take() {
            let max = self.bs_grid_scroll_room().max;
            self.big.scroll = scroll.clamp(0.0, max);
            self.big.scroll_to = self.big.scroll;
            // Taking the first target makes the highlight's page this one; then it moves to the title.
            let _ = self.big_focus_target();
            if let Some(t) = self.bs_grid_targets().into_iter().find(|t| t.id == id) {
                self.big.focus = Some(t.id);
                self.big.focus_rect = t.rect;
            }
        }
        let max = self.bs_grid_scroll_room().max;
        self.big.scroll = self.big.scroll.clamp(0.0, max);
        self.big.scroll_to = self.big.scroll_to.clamp(0.0, max);
    }
}

/// One made-up title for a sample: how many chapters it has and how many are read.
#[cfg(any(test, feature = "samples"))]
struct SampleTitle {
    title: String,
    chapters: usize,
    read: usize,
}

/// The state for one of this page's samples. Titles are made up; the library holds a manga
/// half (source 5) and an anime half (source 6), and the home page shows `kind`'s side.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn grid_sample(kind: super::big_samples::BigKind, s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    use super::big_samples::BigKind::*;
    let (db, mut st) = super::modal_samples::base(s);
    let words = ["Moonlit", "Paper", "Harbor", "Lantern", "Copper", "Winter", "Orchard", "Signal", "Velvet", "Tidal", "Marble", "Ember"];
    let nouns = ["Garden", "Station", "Parade", "Library", "Orchestra", "Bakery", "Lighthouse", "Circus", "Workshop", "Express"];
    let make = |n: usize, anime: bool| -> Vec<SampleTitle> {
        (0..n)
            .map(|i| {
                let chapters = 6 + (i * 7) % 40;
                // A mix: unread and started, not started, finished, one with a lot unread.
                let read = match i % 5 {
                    0 => 0,
                    1 => chapters / 2,
                    2 => chapters,
                    3 => chapters.saturating_sub(3),
                    _ => 1,
                };
                let name = format!("{} {} {}", words[(i * 5 + 1) % words.len()], nouns[(i * 3) % nouns.len()], if anime { "Season" } else { "Vol." });
                SampleTitle { title: format!("{name} {}", i + 1), chapters, read }
            })
            .collect()
    };
    let (mut manga, anime): (Vec<SampleTitle>, Vec<SampleTitle>) = match kind {
        GridEmpty => (Vec::new(), Vec::new()),
        GridOne => (make(1, false), Vec::new()),
        _ => (make(18, false), make(9, true)),
    };
    if kind == GridLongTitle {
        manga[0].title = "A Very Long Placeholder Title That Is Far Wider Than Any Cover".into();
        manga[1].title = "夜明けの港町と灯台守の物語".repeat(5).chars().take(60).collect();
        manga[2].title = "Another Remarkably Long Made-Up Name For A Small Cover Bar".into();
    }
    for (list, source, kind_no) in [(&manga, 5, 0), (&anime, 6, 1)] {
        for (i, t) in list.iter().enumerate() {
            let m = db
                .upsert_manga(&MangaItem { source_id: source, url: format!("/s{source}/{i}"), title: t.title.clone(), in_library: true, kind: kind_no, ..Default::default() })
                .unwrap();
            let chapters: Vec<ChapterItem> = (1..=t.chapters)
                .map(|c| ChapterItem { url: format!("/c{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, read: c <= t.read, ..Default::default() })
                .collect();
            db.sync_chapters(m.id, &chapters, 100).unwrap();
            let done: Vec<i64> = db.list_chapters(m.id).unwrap().into_iter().filter(|c| c.chapter_number as usize <= t.read).map(|c| c.id).collect();
            db.set_chapters_read(&done, true).unwrap();
        }
    }
    st.load_from_db(&db);
    st.sources = vec![
        SourceInfo { id: 5, name: "Sample manga".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 6, name: "Sample anime".into(), lang: "en".into(), ..Default::default() },
    ];
    st.screen = Screen::Main(MainTab::Library);
    if kind == GridAnime {
        st.set_media_kind(MediaKind::Anime, &db);
    }
    st.settings.big_screen = true;
    st.big.on = true;
    if kind == GridLongTitle {
        // Largest name first, so the Japanese title is the first cover and has the highlight.
        st.settings.library_sort_asc = false;
    }
    // A sample is at rest: the highlighted name has had its one slide.
    if let Some(t) = st.big_focus_target() {
        st.big.grid.done = Some(t.id);
    }
    Some((db, st))
}
