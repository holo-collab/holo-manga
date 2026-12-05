//! Tags and author names on the title page. They are always shown, and each opens a small
//! "search for this" list: search the library, the title's own source, or every source.
//!
//! The drawing side measures the words once; everything else here (which chips fit, where
//! "+N" goes, what the list says, where Back leads) is arithmetic the taps, the hover lights
//! and the drawing all ask.

use super::glass_parts as gp;
use super::ui_title::GENRE_ROW_DP;
use super::*;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The last chip once every tag is open: it folds them again.
pub const SHOW_LESS: &str = "Show less";

/// How many tags a title shows at most.
const MAX_TAGS: usize = 16;

/// The names in an author line: "Eiichiro Oda, Takeshi Obata" is two names. A site that has
/// no author says "Unknown": that is no name.
pub fn author_names(s: &str) -> Vec<String> {
    s.split(',').map(str::trim).filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case("unknown")).map(str::to_string).collect()
}

/// The tags of a title, in order.
pub fn tag_words(genre: &str) -> Vec<String> {
    genre.split(',').map(str::trim).filter(|t| !t.is_empty()).take(MAX_TAGS).map(str::to_string).collect()
}

/// Every tag and the first rows of them, as laid out for one width. Places are from the top
/// left of the chips' area.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GenreLayout {
    /// Rows when every tag is shown.
    pub rows: usize,
    pub chips: Vec<GenreChip>,
    /// Rows when the description is folded.
    pub fold_rows: usize,
    pub fold_chips: Vec<GenreChip>,
    /// The "+N" chip (its tag is "+N") and how many tags it stands for.
    pub plus: Option<(GenreChip, usize)>,
    /// "Show less", after the last tag once they are all open (only when "+N" was needed).
    pub less: Option<GenreChip>,
    /// Rows when every tag and "Show less" are shown.
    pub open_rows: usize,
}

impl GenreLayout {
    /// The chips to show, the "+N" chip, and the rows they take.
    pub fn shown(&self, expanded: bool) -> (&[GenreChip], Option<&(GenreChip, usize)>, usize) {
        if expanded { (&self.chips, None, self.open_rows.max(self.rows).max(1)) } else { (&self.fold_chips, self.plus.as_ref(), self.fold_rows.max(1)) }
    }
}

/// What a tap on the chips' area lands on.
#[derive(Clone, Debug, PartialEq)]
pub enum ChipHit {
    Tag(String),
    /// "+N": opens the description and with it every tag.
    More(usize),
    /// "Show less": folds the tags (and the description) again.
    Less,
}

/// One author name in the author line: `x` and `w` are from the line's left edge.
#[derive(Clone, Debug, PartialEq)]
pub struct AuthorSpan {
    pub x: f32,
    pub w: f32,
    pub name: String,
}

/// The open "search for this" list: the words, whether they are an author's name, and the
/// chip or name it hangs from (a screen place).
#[derive(Clone, Debug, PartialEq)]
pub struct TitleSearch {
    pub words: String,
    pub author: bool,
    pub anchor: Rect,
}

/// Chips (full widths, padding included) wrapped into rows of `area_w`: each chip's place and
/// row.
fn wrap_chips(widths: &[f32], area_w: f32, d: f32) -> Vec<(Rect, usize)> {
    let (mut x, mut row) = (0.0f32, 0usize);
    let h = gp::SEG_H_DP * d;
    widths
        .iter()
        .map(|&w| {
            let w = w.min(area_w);
            if x + w > area_w + 0.5 && x > 0.0 {
                x = 0.0;
                row += 1;
            }
            let r = Rect::new(x, row as f32 * GENRE_ROW_DP * d, w, h);
            x += w + gp::CHIP_GAP_DP * d;
            (r, row)
        })
        .collect()
}

/// The chips that fit in `max_rows` rows, and when some are left out a "+N" chip at the end
/// of the last row (it takes the room of as many chips as it needs). `plus_w(n)` is the full
/// width of the chip that says "+n".
pub fn fold_chips(widths: &[f32], area_w: f32, max_rows: usize, plus_w: &mut dyn FnMut(usize) -> f32, d: f32) -> (Vec<Rect>, Option<(Rect, usize)>, usize) {
    let all = wrap_chips(widths, area_w, d);
    let max_rows = max_rows.max(1);
    let mut keep = all.iter().take_while(|(_, row)| *row < max_rows).count();
    if keep == all.len() {
        let rows = all.last().map_or(1, |(_, r)| r + 1);
        return (all.into_iter().map(|(r, _)| r).collect(), None, rows);
    }
    let h = gp::SEG_H_DP * d;
    loop {
        let hidden = all.len() - keep;
        let pw = plus_w(hidden).min(area_w);
        let (x, row) = match keep.checked_sub(1).map(|i| &all[i]) {
            Some((r, row)) => (r.x + r.w + gp::CHIP_GAP_DP * d, *row),
            None => (0.0, 0),
        };
        if keep == 0 || x + pw <= area_w + 0.5 {
            let plus = Rect::new(x, row as f32 * GENRE_ROW_DP * d, pw, h);
            return (all[..keep].iter().map(|(r, _)| *r).collect(), Some((plus, hidden)), row + 1);
        }
        keep -= 1;
    }
}

/// Where each name of an author line sits when they are drawn one after another with a
/// ", " (`sep_w` wide) between: a name that starts past `room` is left out, the last one
/// that fits is cut at `room`.
pub fn lay_out_names(names: &[String], measure: &mut dyn FnMut(&str) -> f32, sep_w: f32, room: f32) -> Vec<AuthorSpan> {
    let mut x = 0.0f32;
    let mut out = Vec::with_capacity(names.len());
    for n in names {
        if x >= room - 1.0 {
            break;
        }
        let w = measure(n).min(room - x);
        out.push(AuthorSpan { x, w, name: n.clone() });
        x += w + sep_w;
    }
    out
}

impl AppState {
    fn title_genre_key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.detail_manga.as_ref().map(|m| m.genre.as_str()), self.width.to_bits(), self.density.to_bits(), self.desk_title()).hash(&mut h);
        h.finish()
    }

    /// How many rows of tags the folded page shows before "+N": one, or two on a computer's
    /// wide page.
    pub fn title_fold_rows(&self) -> usize {
        if self.desk_title() { 2 } else { 1 }
    }

    /// Whether the genre layout has been made for this width.
    pub fn genre_chips_ready(&self) -> bool {
        self.title_genre.borrow().0 == self.title_genre_key()
    }

    /// Lays the tags out (once per title and width). `measure` gives a word's width at the
    /// chip's size; the drawing side passes its font, a test any number.
    pub fn ensure_genre_layout(&self, measure: &mut dyn FnMut(&str) -> f32) {
        if self.genre_chips_ready() {
            return;
        }
        let d = self.density;
        let area_w = self.genre_area_w();
        let tags = self.detail_manga.as_ref().map(|m| tag_words(&m.genre)).unwrap_or_default();
        let widths: Vec<f32> = tags.iter().map(|t| gp::chip_rect(0.0, 0.0, measure(t), d).w.min(area_w)).collect();
        let chip = |r: Rect, tag: &str| GenreChip { rel: r, tag: tag.to_string() };
        let all = wrap_chips(&widths, area_w, d);
        let rows = all.last().map_or(1, |(_, r)| r + 1);
        let chips: Vec<GenreChip> = all.iter().zip(&tags).map(|((r, _), t)| chip(*r, t)).collect();
        let mut plus_label = |n: usize| -> f32 { gp::chip_rect(0.0, 0.0, measure(&format!("+{n}")), d).w };
        let (fold, plus, fold_rows) = fold_chips(&widths, area_w, self.title_fold_rows(), &mut plus_label, d);
        let fold_chips: Vec<GenreChip> = fold.iter().zip(&tags).map(|(r, t)| chip(*r, t)).collect();
        let plus = plus.map(|(r, n)| (chip(r, &format!("+{n}")), n));
        // "Show less" follows the last tag when some were folded away behind "+N".
        let (less, open_rows) = if plus.is_some() {
            let mut w2 = widths.clone();
            w2.push(gp::chip_rect(0.0, 0.0, measure(SHOW_LESS), d).w.min(area_w));
            let all2 = wrap_chips(&w2, area_w, d);
            let (r, row) = *all2.last().expect("the chip");
            (Some(chip(r, SHOW_LESS)), row + 1)
        } else {
            (None, rows)
        };
        *self.title_genre.borrow_mut() = (self.title_genre_key(), Arc::new(GenreLayout { rows, chips, fold_rows, fold_chips, plus, less, open_rows }));
    }

    /// The tag layout, if it has been made for this width.
    pub fn title_genre_layout(&self) -> Option<Arc<GenreLayout>> {
        let g = self.title_genre.borrow();
        (g.0 == self.title_genre_key()).then(|| g.1.clone())
    }

    /// Rows of tags on the page now: all of them with the description open, the first rows
    /// while it is folded. One until they have been measured.
    pub(crate) fn title_genre_rows(&self) -> usize {
        self.title_genre_layout().map_or(1, |l| l.shown(self.detail_desc_expanded).2)
    }

    pub fn title_has_genre(&self) -> bool {
        self.detail_manga.as_ref().is_some_and(|m| m.genre.split(',').any(|t| !t.trim().is_empty()))
    }

    /// Each tag chip shown and the "+N" chip, in screen places. Empty until the words have
    /// been measured, and when this is not a title page with its tags in view.
    pub fn title_chip_hits(&self) -> Vec<(Rect, ChipHit)> {
        if !self.title_flow_on() || self.title_body() != TitleBody::Content || self.selecting_chapters() {
            return Vec::new();
        }
        let (Some(g), Some(layout)) = (self.title_flow().genre, self.title_genre_layout()) else { return Vec::new() };
        let (chips, plus, _) = layout.shown(self.detail_desc_expanded);
        let at = |c: &GenreChip| Rect::new(g.x + c.rel.x, g.y + c.rel.y, c.rel.w, c.rel.h);
        let mut out: Vec<(Rect, ChipHit)> = chips.iter().map(|c| (at(c), ChipHit::Tag(c.tag.clone()))).collect();
        if let Some((c, n)) = plus {
            out.push((at(c), ChipHit::More(*n)));
        }
        out
    }

    /// Where "Show less" is on the page now (the tags open and some were folded before).
    pub fn title_less_hit(&self) -> Option<Rect> {
        if !self.detail_desc_expanded || !self.title_flow_on() || self.title_body() != TitleBody::Content || self.selecting_chapters() {
            return None;
        }
        let (g, layout) = (self.title_flow().genre?, self.title_genre_layout()?);
        let c = layout.less.as_ref()?;
        Some(Rect::new(g.x + c.rel.x, g.y + c.rel.y, c.rel.w, c.rel.h))
    }

    fn title_author_key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.detail_manga.as_ref().map(|m| m.author.as_str()), self.width.to_bits(), self.density.to_bits(), self.desk_title()).hash(&mut h);
        h.finish()
    }

    pub fn author_spans_ready(&self) -> bool {
        self.title_authors.borrow().0 == self.title_author_key()
    }

    /// Works out where each author name sits in the author line (once per title and width).
    /// `measure` gives a text's width at the line's size.
    pub fn ensure_author_spans(&self, measure: &mut dyn FnMut(&str) -> f32) {
        if self.author_spans_ready() {
            return;
        }
        let names = self.detail_manga.as_ref().map(|m| author_names(&m.author)).unwrap_or_default();
        let sep = measure(", ");
        let spans = lay_out_names(&names, measure, sep, self.title_author_line().w);
        *self.title_authors.borrow_mut() = (self.title_author_key(), Arc::new(spans));
    }

    pub fn title_author_spans(&self) -> Option<Arc<Vec<AuthorSpan>>> {
        let a = self.title_authors.borrow();
        (a.0 == self.title_author_key()).then(|| a.1.clone())
    }

    /// The author line of the Modern page, a little taller than its words so a finger finds it.
    pub fn title_author_line(&self) -> Rect {
        let d = self.density;
        let line = self.title_meta_rects(self.title_name_lines()).0;
        Rect::new(line.x, line.y - 4.0 * d, line.w, line.h + 8.0 * d)
    }

    /// Each author name on the Modern page, in screen places.
    pub fn title_author_hits(&self) -> Vec<(Rect, String)> {
        if !self.title_flow_on() || self.title_body() != TitleBody::Content || (self.selecting_chapters() && !self.desk_title()) {
            return Vec::new();
        }
        let Some(spans) = self.title_author_spans() else { return Vec::new() };
        let line = self.title_author_line();
        spans.iter().map(|s| (Rect::new(line.x + s.x, line.y, s.w, line.h), s.name.clone())).collect()
    }

    // ---- the list ----

    /// Opens the "search for this" list for `words`, hanging from `anchor`.
    pub fn open_title_search(&mut self, words: String, author: bool, anchor: Rect) {
        self.title_search = Some(TitleSearch { words, author, anchor });
        self.open_title_menu(TitleMenu::Search);
    }

    /// The title's own source, when it is installed and can be searched.
    pub fn title_search_source(&self) -> Option<SourceInfo> {
        let m = self.detail_manga.as_ref()?;
        self.resolve_source_info(m.source_id).filter(|s| self.source_shown_for_age(s)).cloned()
    }

    /// The lines of the open "search for this" list.
    pub(crate) fn title_search_items(&self) -> Vec<TitleMenuItem> {
        let Some(s) = self.title_search.as_ref() else { return Vec::new() };
        let line = |label: String, act| TitleMenuItem { label, tick: None, act, danger: false, rule_before: false };
        let mut v = vec![line(format!("{} \"{}\"", if s.author { "Author" } else { "Tag" }, s.words), TitleAct::Header)];
        v.push(TitleMenuItem { rule_before: true, ..line("Search my library".into(), TitleAct::SearchLibrary) });
        if let Some(src) = self.title_search_source() {
            v.push(line(format!("Search {}", src.name), TitleAct::SearchSource));
        }
        if !self.all_searchable_sources().is_empty() {
            v.push(line("Search all sources".into(), TitleAct::SearchAll));
        }
        v
    }

    /// The list's box: under the chip or name it hangs from (or above when there is no room),
    /// its left edge with the chip's. It stays inside the side margins, below the top controls
    /// and above the tab bar (the window's bottom where the page has none); when neither side
    /// of the chip has room it sits as close as it can within those limits.
    pub(crate) fn title_search_box(&self, w: f32, h: f32) -> Option<Rect> {
        let a = self.title_search.as_ref()?.anchor;
        let d = self.density;
        let side = gp::SIDE_DP * d;
        let x = a.x.clamp(side, (self.width - w - side).max(side));
        let top = self.top_ins + 8.0 * d;
        let bottom = if self.floating_bar() { self.bottom_bar_top() } else { self.height - self.bot_ins } - 8.0 * d;
        let below = a.y + a.h + 6.0 * d;
        let above = a.y - h - 6.0 * d;
        let y = if below + h <= bottom {
            below
        } else if above >= top && above + h <= bottom {
            above
        } else {
            // Neither fits: as near the chip as the limits allow.
            below.min(bottom - h).max(top)
        };
        Some(Rect::new(x, y, w, h))
    }

    /// Runs one of the three searches for the open list's words.
    pub(crate) fn run_title_search(&mut self, act: TitleAct, words: String, db: &MangaDb) {
        match act {
            TitleAct::SearchLibrary => self.search_library_from_title(words, db),
            TitleAct::SearchSource => {
                if let Some(src) = self.title_search_source() {
                    self.open_source_search(src, words);
                }
            }
            TitleAct::SearchAll => self.start_global_search(words),
            _ => {}
        }
    }

    /// The Library tab with these words in its search. Back goes to this title page, then on
    /// to whatever the page was opened from (the tab bar's own Library button, by contrast,
    /// starts the tab fresh with nothing behind it).
    fn search_library_from_title(&mut self, words: String, db: &MangaDb) {
        let stack = std::mem::take(&mut self.back_stack);
        let returns = std::mem::take(&mut self.detail_return);
        let from = (Screen::MangaDetail, self.scroll_y);
        self.library_query = words;
        self.switch_main_tab(MainTab::Library, db);
        self.back_stack = stack;
        self.back_stack.push(from);
        self.detail_return = returns;
    }

    // ---- back to the title ----

    /// A title is about to be opened over `self.screen`: when the title page now showing is
    /// waiting in the back stack (a search was started from it), remember which title that
    /// is, so Back shows it again instead of the one opened last.
    pub(crate) fn remember_title_before_opening(&mut self) {
        let len = self.back_stack.len();
        self.detail_return.retain(|(i, _)| *i < len);
        if self.screen == Screen::MangaDetail {
            return;
        }
        let Some(i) = self.back_stack.iter().rposition(|(s, _)| *s == Screen::MangaDetail) else { return };
        if self.detail_return.iter().any(|(j, _)| *j == i) {
            return;
        }
        if let Some(m) = self.detail_manga.clone() {
            self.detail_return.push((i, m));
        }
    }

    /// Back has just returned to the title page that sat at back-stack place `at`: if another
    /// title was opened since, the one that was there comes back.
    pub(crate) fn restore_title_after_back(&mut self, at: usize, db: &MangaDb) {
        let Some(k) = self.detail_return.iter().position(|(i, _)| *i == at) else { return };
        let (_, m) = self.detail_return.remove(k);
        // A private title never comes back while the private library is locked.
        let private = m.is_private || db.get_manga_by_id(m.id).ok().flatten().is_some_and(|f| f.is_private);
        if private && !self.private_unlocked {
            return;
        }
        self.detail_chapters = db.list_chapters(m.id).unwrap_or_default();
        self.detail_manga = db.get_manga_by_id(m.id).ok().flatten().or(Some(m));
        self.chapter_selection = None;
        self.detail_desc_expanded = false;
        self.detail_unread_only = false;
        self.detail_loading = false;
        self.detail_error = None;
    }
}
