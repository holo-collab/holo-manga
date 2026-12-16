//! Big-screen mode: the title page and the version list that opens over it.
//!
//! Left: the cover, name, a few facts, the description (four lines), the big Continue or
//! Start button and "Add to library". Right: the chapters or episodes with their marks; only
//! this column scrolls. For a title of the optional add-on, A on an episode first opens the
//! version list (the same list the normal interface shows over its title page, built from the
//! same rows) and nothing about a torrent starts until a version is picked.
#![allow(dead_code)]

use super::big_parts::{title_geom, title_geom_with_note, versions_geom, BsText, RowContent, RowIcon, TitleGeom, TITLE_DESC_LINES, TITLE_NAME_LINES};
use super::*;

/// The primary button, the library button and a failed page's Retry button.
pub const PRIMARY_ID: u64 = 1 << 40;
pub const LIBRARY_ID: u64 = PRIMARY_ID + 1;
pub const RETRY_ID: u64 = PRIMARY_ID + 2;
/// A version list row's id is this plus its place in the normal list's rows.
pub const VERSION_BASE: u64 = 1 << 41;

/// What the page remembers while the version list is open over it.
#[derive(Clone, Debug, Default)]
pub struct TitleState {
    saved: Option<Saved>,
    /// The button the person went right from: Left comes back to it.
    came_from: Option<u64>,
    /// Set while a move runs inside the list: only the rows are in reach.
    rows_only: bool,
    /// The person has pressed something on this visit: the highlight is theirs now.
    moved: bool,
}

/// The page as it was when the list opened: the list's scroll (the list over it has its own)
/// and the episode that was pressed, so closing puts the highlight back on it.
#[derive(Clone, Debug)]
struct Saved {
    scroll: f32,
    scroll_to: f32,
    opener: Option<(u64, Rect)>,
}

/// What the left column shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TitleLeft {
    pub cover_key: String,
    pub source_id: i64,
    pub thumbnail_url: String,
    pub name: String,
    /// Lines the name and the description are given (the drawing wraps into them).
    pub name_lines: usize,
    pub facts: Vec<String>,
    pub desc: String,
    pub desc_lines: usize,
    /// The big button's words; none when the title has no chapters yet.
    pub primary: Option<String>,
    /// Where the person is partway through: "13 min left in Episode 7", or the page. None
    /// when there is no resume point (no line under the button, no gap).
    pub primary_note: Option<String>,
    pub library: &'static str,
}

/// The list head: "Episodes" and "6 of 12 watched".
#[derive(Clone, Debug, PartialEq)]
pub struct TitleHead {
    pub name: &'static str,
    pub count: String,
}

/// Where the rows are now (scrolled): only those that touch the list's room.
pub struct TitleLayout {
    /// The room the rows scroll in: the list's rect below its head.
    pub area: Rect,
    /// Each row: its place in `title_rows()`, its target id and its rect.
    pub rows: Vec<(usize, u64, Rect)>,
}

/// What the version list shows, from the normal interface's own list.
#[derive(Clone, Debug, PartialEq)]
pub struct VersionsView {
    pub panel: Rect,
    /// The room the rows scroll in.
    pub list: Rect,
    pub note_h: f32,
    /// The versions are still being asked for: the words to show in place of rows.
    pub waiting: Option<&'static str>,
    pub head: String,
    pub count: String,
    pub rows: Vec<VersionRowView>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VersionRowView {
    /// The row's words, as the normal list has them (quality, size, sharers and what follows).
    pub label: String,
    /// A sentence (the failure's words), not a choice.
    pub note: bool,
    pub id: u64,
    pub rect: Rect,
}

/// How many lines `text` takes in `width` at `px`, at most `max`: a guess from the average
/// width of a letter (a full width one for Japanese), so the layout can be fixed without a
/// font. The drawing wraps for real into the lines given and cuts the last with "…".
fn guess_lines(text: &str, px: f32, bold: bool, width: f32, max: usize) -> usize {
    // A window with no room for a letter: every line it may have.
    if width <= 1.0 {
        return if text.split_whitespace().next().is_some() { max } else { 0 };
    }
    let em = |c: char| match c {
        ' ' => 0.3,
        c if (c as u32) >= 0x2E80 => 1.0,
        _ if bold => 0.62,
        _ => 0.56,
    };
    let (mut lines, mut used) = (1usize, 0.0f32);
    let mut any = false;
    for word in text.split_whitespace() {
        any = true;
        let w: f32 = word.chars().map(em).sum::<f32>() * px;
        let sp = em(' ') * px;
        if used > 0.0 && used + sp + w > width {
            lines += 1;
            used = 0.0;
        }
        if used > 0.0 {
            used += sp;
        }
        if w > width {
            // A word longer than the line breaks inside itself.
            let extra = (w / width).ceil() as usize - 1;
            lines += extra;
            used = w - extra as f32 * width;
        } else {
            used += w;
        }
        if lines >= max {
            return max;
        }
    }
    if any { lines.min(max) } else { 0 }
}

fn minutes_words(ms: i64) -> String {
    let m = ((ms as f64) / 60_000.0).round().max(1.0) as i64;
    if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") }
}

/// "13 min left" for an episode left part way.
fn left_words(c: &ChapterItem) -> String {
    let m = (((c.duration_ms - c.position_ms) as f64) / 60_000.0).ceil().max(1.0) as i64;
    if m >= 60 { format!("{} h {} min left", m / 60, m % 60) } else { format!("{m} min left") }
}

/// "Page 12 of 40" for a chapter left part way.
fn page_words(c: &ChapterItem) -> String {
    if c.total_pages > 0 { format!("Page {} of {}", c.last_page_read + 1, c.total_pages) } else { format!("Page {}", c.last_page_read + 1) }
}

fn half_read(c: &ChapterItem, anime: bool) -> bool {
    !c.read && if anime { c.position_ms > 0 && c.duration_ms > 0 } else { c.last_page_read > 0 }
}

impl AppState {
    fn bs_title_anime(&self) -> bool {
        self.detail_manga.as_ref().is_some_and(|m| m.kind == 1)
    }

    /// The lines the name and the description would like (the geometry may give the
    /// description fewer when the column has no room).
    fn bs_title_lines(&self) -> (usize, usize) {
        let Some(m) = self.detail_manga.as_ref() else { return (1, 0) };
        let s = self.bs_scale();
        let g = title_geom(self.window_w(), self.height, 1, 0, true);
        let name = guess_lines(&m.title, BsText::Name.px(s), true, g.name_w, TITLE_NAME_LINES).max(1);
        let desc = self.bs_title_synopsis();
        let dpx = BsText::Desc.px(s);
        let lines: usize = desc.lines().map(|l| guess_lines(l, dpx, false, g.left_col.w, TITLE_DESC_LINES)).sum();
        (name, lines.min(TITLE_DESC_LINES))
    }

    /// The description the page shows: the plain synopsis, a source line to a line.
    pub fn bs_title_synopsis(&self) -> String {
        let Some(m) = self.detail_manga.as_ref() else { return String::new() };
        let plain = crate::model::plain_description(&m.description);
        crate::model::synopsis_of(&plain).to_string()
    }

    /// The page's sizes, for the name and description it has.
    pub fn bs_title_geom(&self) -> TitleGeom {
        let (n, d) = self.bs_title_lines();
        title_geom_with_note(self.window_w(), self.height, n, d, self.detail_fab_target().is_some(), self.bs_title_note().is_some())
    }

    /// The resume note: what is left of the chapter or episode the big button continues, only
    /// when it was left part way.
    pub fn bs_title_note(&self) -> Option<String> {
        let anime = self.bs_title_anime();
        let (chs, i) = self.detail_fab_target()?;
        let c = &chs[i];
        half_read(c, anime).then(|| format!("{} in {}", if anime { left_words(c) } else { page_words(c) }, c.name))
    }

    /// The room the rows scroll in.
    fn bs_title_area(&self, g: &TitleGeom) -> Rect {
        Rect::new(g.list.x, g.list.y + g.list_head_h, g.list.w, (g.list.h - g.list_head_h).max(0.0))
    }

    pub fn bs_title_left(&self) -> Option<TitleLeft> {
        let m = self.detail_manga.as_ref()?;
        let anime = m.kind == 1;
        let rows = self.title_rows();
        let (name_lines, _) = self.bs_title_lines();
        let desc_lines = self.bs_title_geom().desc_lines;
        let mut facts = vec![if anime { "Anime" } else { "Manga" }.to_string()];
        if !rows.is_empty() {
            let unit = if anime { "episode" } else { "chapter" };
            facts.push(format!("{} {unit}{}", rows.len(), if rows.len() == 1 { "" } else { "s" }));
        }
        if m.status_label() != "Unknown" {
            facts.push(m.status_label().to_string());
        }
        let site = self.source_display_name(m.source_id);
        if !site.is_empty() {
            facts.push(site);
        }
        // The button keeps the chapter's name whole: the page number goes in the line under it.
        let (start, _) = self.detail_fab_label_parts();
        let primary = self.detail_fab_target().map(|_| {
            let verb = if start.starts_with("Continue") { "Continue" } else { "Start" };
            match start.split_once(" · ") {
                Some((_, name)) => format!("{verb} · {name}"),
                None => verb.to_string(),
            }
        });
        Some(TitleLeft {
            cover_key: m.cover_key(),
            source_id: m.source_id,
            thumbnail_url: m.thumbnail_url.clone(),
            name: m.title.clone(),
            name_lines,
            facts,
            desc: self.bs_title_synopsis(),
            desc_lines,
            primary,
            primary_note: self.bs_title_note(),
            library: if m.in_library { "In library" } else { "Add to library" },
        })
    }

    /// The words that fill the list's room when the title has no chapters: the normal page's
    /// own, or None when there are rows or the page is waiting or failed.
    pub fn bs_title_empty_words(&self) -> Option<&'static str> {
        let empty = self.detail_manga.is_some() && self.title_body() == TitleBody::Content && self.title_rows().is_empty();
        empty.then(|| Self::empty_list_words(self.bs_title_anime()))
    }

    /// "Episodes" and how many are watched.
    pub fn bs_title_head(&self) -> TitleHead {
        let anime = self.bs_title_anime();
        let rows = self.title_rows();
        let done = rows.iter().filter(|c| c.read).count();
        TitleHead { name: if anime { "Episodes" } else { "Chapters" }, count: format!("{done} of {} {}", rows.len(), if anime { "watched" } else { "read" }) }
    }

    /// What row `i` of the list says.
    pub fn bs_title_row_content(&self, i: usize) -> Option<RowContent> {
        let rows = self.title_rows();
        let c = rows.get(i)?;
        let anime = self.bs_title_anime();
        let sub = self.title_row_subs().get(i).cloned().unwrap_or_default();
        let downloading = {
            let mut w = String::new();
            self.chapter_status(c).write_words_if_download_tr(self, &mut w);
            if matches!(self.chapter_status(c), RowStatus::Sharpening) {
                RowStatus::Sharpening.write_words_tr(self, &mut w);
            }
            w
        };
        let (mut icon, mut progress, mut end) = (RowIcon::Todo, None, String::new());
        if c.read {
            icon = RowIcon::Done;
            end = if anime { "Watched" } else { "Read" }.to_string();
        } else if half_read(c, anime) {
            progress = if anime { Self::episode_progress(c) } else { (c.total_pages > 0).then(|| ((c.last_page_read + 1) as f32 / c.total_pages as f32).clamp(0.0, 1.0)) };
            icon = RowIcon::Half(progress.unwrap_or(0.5));
            end = if anime { left_words(c) } else { page_words(c) };
        } else if !c.downloaded_path.is_empty() {
            icon = RowIcon::Downloaded;
            end = "Downloaded".to_string();
        } else if anime && c.duration_ms > 0 {
            end = minutes_words(c.duration_ms);
        }
        if !downloading.is_empty() {
            end = downloading;
        }
        Some(RowContent { cover_key: None, title: c.name.clone(), sub, new: false, kind: None, end, progress, icon })
    }

    /// Where the rows are now: those that touch the list's room.
    pub fn bs_title_layout(&self) -> TitleLayout {
        let g = self.bs_title_geom();
        let area = self.bs_title_area(&g);
        let n = self.title_rows().len();
        let pitch = g.ep_h + g.ep_gap;
        let mut rows = Vec::new();
        let mut i = (((self.big.scroll - g.ep_h) / pitch).floor().max(0.0)) as usize;
        let list = self.title_rows();
        while i < n {
            let y = area.y + i as f32 * pitch - self.big.scroll;
            if y >= area.y + area.h {
                break;
            }
            if y + g.ep_h > area.y {
                rows.push((i, list[i].id as u64, Rect::new(g.list.x, y, g.list.w, g.ep_h)));
            }
            i += 1;
        }
        TitleLayout { area, rows }
    }

    /// Before the highlight is picked: it was put on "In library" because the page opened with
    /// no chapters yet (nothing else to stand on). When the main action appears and the person
    /// has not moved, it goes there. A new visit starts over.
    pub(crate) fn bs_title_refocus(&mut self, targets: &[Target], key: u64) {
        if self.big.focus_page != key {
            self.big.title.moved = false;
        } else if !self.big.title.moved && self.big.focus == Some(LIBRARY_ID) && targets.first().is_some_and(|t| t.id == PRIMARY_ID) {
            self.big.focus = None;
        }
    }

    pub(crate) fn bs_title_targets(&self) -> Vec<Target> {
        match self.title_body() {
            TitleBody::Loading => Vec::new(),
            TitleBody::Failed => vec![Target { id: RETRY_ID, rect: self.bs_state_button() }],
            TitleBody::Content => {
                if self.detail_manga.is_none() {
                    return Vec::new();
                }
                if self.big.title.rows_only {
                    return self.bs_title_layout().rows.into_iter().map(|(_, id, rect)| Target { id, rect }).collect();
                }
                let g = self.bs_title_geom();
                let mut out = Vec::new();
                if self.detail_fab_target().is_some() {
                    out.push(Target { id: PRIMARY_ID, rect: g.primary });
                }
                out.push(Target { id: LIBRARY_ID, rect: g.library });
                out.extend(self.bs_title_layout().rows.into_iter().map(|(_, id, rect)| Target { id, rect }));
                out
            }
        }
    }

    /// The highlighted row's place in the list, when a row is highlighted.
    fn bs_title_focused_row(&self) -> Option<usize> {
        let id = self.big.focus?;
        if id >= PRIMARY_ID {
            return None;
        }
        self.title_rows().iter().position(|c| c.id as u64 == id)
    }

    /// Opens chapter `chapter_id` of the list the reader is given (the page's own list, in its
    /// own order). An add-on episode opens the version list instead.
    fn bs_title_open(&mut self, chapter_id: i64) {
        let Some(m) = self.detail_manga.clone() else { return };
        let chapters = self.deduped_detail_chapters();
        let Some(idx) = chapters.iter().position(|c| c.id == chapter_id) else { return };
        self.bs_title_start(m, chapters, idx);
    }

    fn bs_title_start(&mut self, m: MangaItem, chapters: Vec<ChapterItem>, idx: usize) {
        let opener = self.big_focus_target().map(|t| (t.id, t.rect));
        self.open_reader(m, chapters, idx);
        self.bs_pick_opened(opener);
    }

    /// A version list may have opened over the page: it has its own scroll, and the page's
    /// scroll and highlight come back when it closes.
    pub(crate) fn bs_pick_opened(&mut self, opener: Option<(u64, Rect)>) {
        if self.pick_open() {
            self.big.title.saved = Some(Saved { scroll: self.big.scroll, scroll_to: self.big.scroll_to, opener });
            self.big.scroll = 0.0;
            self.big.scroll_to = 0.0;
        }
    }

    /// The version list is gone (closed or picked): the page's scroll and highlight come back.
    fn bs_title_after_pick(&mut self) {
        if self.pick_open() {
            return;
        }
        let Some(saved) = self.big.title.saved.take() else { return };
        self.big.scroll = saved.scroll;
        self.big.scroll_to = saved.scroll_to;
        if self.big_layer().is_none() {
            if let Some((id, rect)) = saved.opener {
                self.big.focus = Some(id);
                self.big.focus_rect = rect;
                self.big.focus_page = self.big_focus_key();
            }
        }
    }

    /// X: marks the highlighted chapter read, or unread when it is read, by the same action
    /// the page's own selection bar runs.
    fn bs_title_mark(&mut self, i: usize, db: &MangaDb) {
        let Some(c) = self.title_rows().get(i).cloned() else { return };
        self.chapter_selection = Some(ChapterSelection { ids: std::iter::once(c.id).collect(), anchor: Some(c.id), keep: false });
        self.run_selection_action(if c.read { SelAction::MarkUnread } else { SelAction::MarkRead }, db);
        self.clear_chapter_selection();
    }

    fn bs_title_focus(&mut self, id: u64, rect: Rect) {
        self.big.focus = Some(id);
        self.big.focus_rect = rect;
        self.big.focus_page = self.big_focus_key();
    }

    /// A direction on the title page: the two columns keep their own moves. Up from Continue
    /// does nothing, Down goes to the library button, Right to the row level with the button
    /// (or the first visible row), and Left from the list goes back to the button it came
    /// from. Up and Down in the list stay on the rows. None when the page has no columns now.
    pub(crate) fn bs_title_move(&mut self, d: Dir) -> Option<bool> {
        self.big.title.moved = true;
        if self.big.title.rows_only || self.big_layer().is_some() || self.title_body() != TitleBody::Content {
            return None;
        }
        let cur = self.big_focus_target()?;
        let g = self.bs_title_geom();
        let has_primary = self.detail_fab_target().is_some();
        if cur.id >= PRIMARY_ID {
            return Some(match d {
                Dir::Up if cur.id == LIBRARY_ID && has_primary => {
                    self.bs_title_focus(PRIMARY_ID, g.primary);
                    true
                }
                Dir::Down if cur.id == PRIMARY_ID => {
                    self.bs_title_focus(LIBRARY_ID, g.library);
                    true
                }
                Dir::Right => {
                    let lay = self.bs_title_layout();
                    let whole = |r: &Rect| r.y >= lay.area.y && r.y + r.h <= lay.area.y + lay.area.h;
                    let level = lay.rows.iter().find(|(_, _, r)| whole(r) && r.y < cur.rect.y + cur.rect.h && r.y + r.h > cur.rect.y);
                    let Some(&(_, id, rect)) = level.or_else(|| lay.rows.iter().find(|(_, _, r)| whole(r))).or(lay.rows.first()) else { return Some(false) };
                    self.big.title.came_from = Some(cur.id);
                    self.bs_title_focus(id, rect);
                    let room = self.bs_title_scroll_room();
                    self.big_reveal(rect, room);
                    true
                }
                _ => false,
            });
        }
        Some(match d {
            Dir::Left => {
                let back = match self.big.title.came_from {
                    Some(LIBRARY_ID) => (LIBRARY_ID, g.library),
                    _ if has_primary => (PRIMARY_ID, g.primary),
                    _ => (LIBRARY_ID, g.library),
                };
                self.bs_title_focus(back.0, back.1);
                true
            }
            Dir::Right => false,
            Dir::Up | Dir::Down => {
                self.big.title.rows_only = true;
                let moved = self.big_move(d);
                self.big.title.rows_only = false;
                moved
            }
        })
    }

    pub(crate) fn bs_title_press(&mut self, b: PadButton, _now_ms: u64, db: &MangaDb) -> bool {
        self.big.title.moved = true;
        self.bs_title_after_pick();
        match self.title_body() {
            TitleBody::Loading => return false,
            TitleBody::Failed => {
                if b == PadButton::A {
                    self.refresh_detail_manga();
                    return true;
                }
                return false;
            }
            TitleBody::Content => {}
        }
        let Some(t) = self.big_focus_target() else { return false };
        let row = self.bs_title_focused_row();
        match b {
            PadButton::A => {
                match (t.id, row) {
                    (PRIMARY_ID, _) => {
                        if let (Some(m), Some((chs, i))) = (self.detail_manga.clone(), self.detail_fab_target()) {
                            self.bs_title_start(m, chs, i);
                        }
                    }
                    (LIBRARY_ID, _) => {
                        if self.detail_manga.as_ref().is_some_and(|m| m.in_library) {
                            self.ask_remove_from_library();
                        } else {
                            self.toggle_detail_library(db);
                        }
                    }
                    (_, Some(i)) => {
                        let id = self.title_rows()[i].id;
                        self.bs_title_open(id);
                    }
                    _ => return false,
                }
                true
            }
            PadButton::X => match row {
                Some(i) => {
                    self.bs_title_mark(i, db);
                    true
                }
                // With no chapters: the same check the normal page's refresh does.
                None if self.bs_title_empty_words().is_some() => {
                    self.refresh_detail_manga();
                    true
                }
                None => false,
            },
            PadButton::Y => {
                match row {
                    Some(i) => self.big_open_options(OptionsFor::Chapter(i)),
                    None => match self.detail_manga.clone() {
                        Some(m) => self.big_open_options(OptionsFor::Title(m)),
                        None => self.big_open_options(OptionsFor::Description),
                    },
                }
                true
            }
            _ => false,
        }
    }

    pub(crate) fn bs_title_hints(&self) -> Vec<(PadButton, &'static str)> {
        let anime = self.bs_title_anime();
        match self.title_body() {
            TitleBody::Loading => return vec![(PadButton::B, self.tr("Back")), (PadButton::Menu, self.tr("Menu"))],
            TitleBody::Failed => return vec![(PadButton::A, self.tr("Retry")), (PadButton::B, self.tr("Back")), (PadButton::Menu, self.tr("Menu"))],
            TitleBody::Content => {}
        }
        let on_row = self.big.focus.is_some_and(|id| id < PRIMARY_ID);
        let a = match self.big.focus {
            Some(LIBRARY_ID) => if self.detail_manga.as_ref().is_some_and(|m| m.in_library) { self.tr("Remove") } else { self.tr("Add to library") },
            Some(id) if id < PRIMARY_ID => self.tr("Open"),
            _ => if anime { self.tr("Play") } else { self.tr("Read") },
        };
        let mut v = vec![(PadButton::A, a), (PadButton::B, self.tr("Back"))];
        if on_row {
            v.push((PadButton::X, if anime { self.tr("Mark watched") } else { self.tr("Mark read") }));
        }
        if self.bs_title_empty_words().is_some() {
            v.push((PadButton::X, self.tr("Check again")));
        }
        v.push((PadButton::Y, self.tr("Options")));
        v.push((PadButton::Menu, self.tr("Menu")));
        v
    }

    pub(crate) fn bs_title_scroll_room(&self) -> ScrollRoom {
        if self.big_layer() == Some(BigLayer::Versions) {
            return self.bs_versions_room();
        }
        let g = self.bs_title_geom();
        let area = self.bs_title_area(&g);
        let total = self.title_rows().len() as f32 * (g.ep_h + g.ep_gap);
        ScrollRoom { max: (total - area.h).max(0.0), area }
    }

    // ---- the version list ----

    /// The normal interface's list for the pick now open, laid out in the big box.
    pub fn bs_versions_view(&self) -> Option<VersionsView> {
        let l = self.jump_rows().filter(|_| self.pick_open())?;
        let g = versions_geom(self.window_w(), self.height);
        let mut y = g.list.y - self.big.scroll;
        let mut rows = Vec::new();
        for (pos, r) in l.rows.iter().enumerate() {
            let h = if r.heading { g.note_h } else { g.row_h };
            rows.push(VersionRowView { label: r.name.clone(), note: r.heading, id: VERSION_BASE + pos as u64, rect: Rect::new(g.list.x, y, g.list.w, h) });
            y += h + g.row_gap;
        }
        Some(VersionsView { panel: g.panel, list: g.list, note_h: g.note_h, waiting: l.waiting, head: l.title.to_string(), count: l.count.clone(), rows })
    }

    pub(crate) fn bs_versions_room(&self) -> ScrollRoom {
        let g = versions_geom(self.window_w(), self.height);
        let end = self.bs_versions_view().and_then(|v| v.rows.last().map(|r| r.rect.y + r.rect.h + self.big.scroll - g.list.y)).unwrap_or(0.0);
        ScrollRoom { max: (end - g.list.h).max(0.0), area: g.list }
    }

    pub(crate) fn bs_versions_targets(&self) -> Vec<Target> {
        let Some(v) = self.bs_versions_view() else { return Vec::new() };
        v.rows.iter().filter(|r| !r.note && r.rect.y + r.rect.h > v.list.y && r.rect.y < v.list.y + v.list.h).map(|r| Target { id: r.id, rect: r.rect }).collect()
    }

    pub(crate) fn bs_versions_press(&mut self, b: PadButton, now_ms: u64, db: &MangaDb) -> bool {
        match b {
            PadButton::Pad(d) => {
                self.big_move(d);
            }
            PadButton::LT => {
                self.big_page_jump(false);
            }
            PadButton::RT => {
                self.big_page_jump(true);
            }
            PadButton::B => {
                self.dismiss_jump_list(db);
                self.bs_title_after_pick();
            }
            PadButton::A => {
                if let Some(t) = self.big_focus_target() {
                    if t.id >= VERSION_BASE {
                        self.jump_pick((t.id - VERSION_BASE) as usize, now_ms, db);
                        self.bs_title_after_pick();
                    }
                }
            }
            _ => {}
        }
        true
    }

    pub(crate) fn bs_versions_hints(&self) -> Vec<(PadButton, &'static str)> {
        match self.jump_rows() {
            Some(l) if l.waiting.is_some() => vec![(PadButton::B, "Close")],
            Some(l) if l.note => vec![(PadButton::A, "Retry"), (PadButton::B, "Close")],
            _ => vec![(PadButton::A, "Play"), (PadButton::B, "Close")],
        }
    }
}

// ---- samples ----

/// A title's page built from plain facts, for the samples and the tests.
#[cfg(any(test, feature = "samples"))]
pub(crate) struct PageSpec {
    pub title: &'static str,
    pub description: &'static str,
    pub anime: bool,
    pub source_id: i64,
    pub in_library: bool,
    pub chapters: usize,
}

/// The ten chapters of a title, newest first: how far each got is set by `shape`.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn title_page(s: super::modal_samples::SampleSetup, spec: &PageSpec) -> (MangaDb, AppState) {
    use crate::addons::is_torrentio_source;
    let (db, mut st) = super::modal_samples::base(s);
    st.sources = vec![SourceInfo { id: 5, name: "Placeholder Site".into(), lang: "en".into(), ..Default::default() }];
    let addon = is_torrentio_source(spec.source_id);
    st.torrentio_ready = addon;
    st.screen = Screen::Main(MainTab::Library);
    st.settings.big_screen = true;
    st.big.on = true;
    let m = db
        .upsert_manga(&MangaItem {
            source_id: spec.source_id,
            url: if addon { "kitsu:46474".into() } else { "/placeholder".into() },
            title: spec.title.into(),
            description: spec.description.into(),
            status: 1,
            in_library: spec.in_library,
            kind: spec.anime as i32,
            ..Default::default()
        })
        .unwrap();
    if spec.anime {
        st.settings.media_kind = MediaKind::Anime;
    }
    let unit = if spec.anime { "Episode" } else { "Chapter" };
    let chapters: Vec<ChapterItem> = (1..=spec.chapters as i64)
        .rev()
        .map(|i| ChapterItem {
            url: if addon { format!("series/kitsu:46474:{i}") } else { format!("/c{i}") },
            name: format!("{unit} {i}"),
            chapter_number: i as f32,
            date_upload: st.clock_ms as i64 - i * 86_400_000 * 3,
            ..Default::default()
        })
        .collect();
    db.sync_chapters(m.id, &chapters, 1).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = st.detail_chapters.is_empty();
    st.cmds.clear();
    (db, st)
}

/// How far each chapter of a page built by `title_page` got: those up to `read` are read, and
/// `half` is left part way (an episode 11 minutes into 24; a chapter on page 12 of 40). The
/// rest are untouched, with an episode's length known.
#[cfg(any(test, feature = "samples"))]
fn set_progress(db: &MangaDb, st: &mut AppState, read: i64, half: Option<i64>) {
    let Some(m) = st.detail_manga.clone() else { return };
    let anime = m.kind == 1;
    for c in db.list_chapters(m.id).unwrap() {
        let n = c.chapter_number as i64;
        if n <= read {
            db.set_chapter_read(c.id, true).unwrap();
        } else if Some(n) == half {
            if anime {
                db.set_episode_position(c.id, 11 * 60_000, 24 * 60_000).unwrap();
            } else {
                db.update_chapter_progress(c.id, m.id, 11, 40, false, 1, false).unwrap();
            }
        } else if anime {
            db.set_episode_position(c.id, 0, 24 * 60_000).unwrap();
        }
    }
    st.detail_chapters = db.list_chapters(m.id).unwrap();
}

#[cfg(any(test, feature = "samples"))]
const LONG_NAME: &str = "An extremely long placeholder title that keeps going well past the end of the place it is given";
#[cfg(any(test, feature = "samples"))]
const LONG_DESC: &str = "A very long placeholder description. It goes on for much more than four lines so that the page has to cut it, and it keeps going with plain made-up words that say nothing at all, only to fill the room that the left column gives to the story of the title.";

/// The add-on's episode page.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn torrentio_title(s: super::modal_samples::SampleSetup) -> (MangaDb, AppState) {
    let (db, mut st) = title_page(
        s,
        &PageSpec { title: "A placeholder streamed title", description: "A short placeholder description.", anime: true, source_id: crate::addons::TORRENTIO_ANIME, in_library: true, chapters: 12 },
    );
    st.detail_chapters_asc = true;
    (db, st)
}

/// Nine versions of one episode, made up.
#[cfg(any(test, feature = "samples"))]
fn many_versions(episode: &str) -> String {
    let videos: Vec<String> = (0..9u64)
        .map(|i| {
            let (res, gb) = [(2160, 6.2), (1080, 2.1), (1080, 1.4), (720, 0.9), (720, 0.7), (480, 0.4), (480, 0.3), (360, 0.2), (360, 0.1)][i as usize];
            format!(
                r#"{{"token":"tio|{:040x}|{i}","title":"{res}p · {gb} GB · {} sharers","detail":"Placeholder {i}.mkv","url":"","resolution":{res},"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":1,"sharers":{}}}"#,
                0xa779_fa75u64 + i,
                200 - i * 20,
                200 - i * 20
            )
        })
        .collect();
    format!(r#"[{{"name":"Torrentio","lazy":false,"token":"tio|{episode}","videos":[{}]}}]"#, videos.join(","))
}

/// The state for one of this page's samples.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn title_sample(kind: super::big_samples::BigKind, s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    use super::big_samples::BigKind::*;
    let (db, mut st) = match kind {
        // A manga with many chapters, a very long name and description, one chapter half read.
        Title => {
            let (db, mut st) = title_page(s, &PageSpec { title: LONG_NAME, description: LONG_DESC, anime: false, source_id: 5, in_library: true, chapters: 60 });
            set_progress(&db, &mut st, 30, Some(31));
            (db, st)
        }
        // Twelve episodes, six watched, the seventh half watched.
        TitleAnime => {
            let (db, mut st) = title_page(
                s,
                &PageSpec {
                    title: "A longer placeholder title",
                    description: "A short placeholder description sits here. It runs for three or four lines so you can see how the text wraps on a small screen.",
                    anime: true,
                    source_id: 5,
                    in_library: true,
                    chapters: 12,
                },
            );
            st.detail_chapters_asc = true;
            set_progress(&db, &mut st, 6, Some(7));
            (db, st)
        }
        TitleLoading => title_page(s, &PageSpec { title: "A placeholder title", description: "", anime: false, source_id: 5, in_library: false, chapters: 0 }),
        TitleFailed => {
            let (db, mut st) = title_page(s, &PageSpec { title: "A placeholder title", description: "", anime: false, source_id: 5, in_library: false, chapters: 0 });
            st.detail_loading = false;
            st.detail_error = Some("HTTP 503 from the placeholder site".into());
            (db, st)
        }
        TitleNoChapters => {
            let (db, mut st) = title_page(s, &PageSpec { title: "A placeholder title", description: "", anime: false, source_id: 5, in_library: false, chapters: 0 });
            st.detail_loading = false;
            (db, st)
        }
        VersionsLoading | VersionsList | VersionsFailed => {
            let (db, mut st) = torrentio_title(s);
            let m = st.detail_manga.clone()?;
            let chapters = st.deduped_detail_chapters();
            let idx = 0;
            let url = chapters[idx].url.clone();
            st.open_pre_pick(m, chapters, idx);
            match kind {
                VersionsList => st.on_videos_loaded(&many_versions(&url), ""),
                VersionsFailed => st.on_videos_loaded("[]", ""),
                _ => {}
            }
            (db, st)
        }
        _ => return None,
    };
    st.cmds.clear();
    Some((db, st))
}

#[cfg(test)]
mod narrow_tests {
    use super::guess_lines;

    #[test]
    fn a_zero_or_tiny_width_gives_the_most_lines_and_does_not_panic() {
        for w in [0.0, -5.0, 0.5, 1.0] {
            assert_eq!(guess_lines("Averyveryverylongsingleword", 20.0, true, w, 3), 3, "width {w}");
        }
    }
}

#[cfg(any(test, feature = "samples"))]
pub(crate) fn long_title_sample(s: super::modal_samples::SampleSetup, anime: bool, in_library: bool) -> (MangaDb, AppState) {
    const NAME: &str = "Mahou no Shimai Lulutto Lilly: The Second Part of a Very Long Placeholder Season Name";
    const DESC: &str = "Second part of **Mahou no Shimai** Lulutto Lilly. The two sisters find the old shop open again and the _spring_ festival is near.\n\nA second paragraph that keeps going with plain made-up words, so that the page has to cut the story with an ellipsis.\n\nJapanese: placeholder words\nAired: Oct 04, 2026 to ?\nSeason: Fall 2026\n\n*External Links:*\n[Placeholder](https://example.com)";
    let (db, mut st) = title_page(s, &PageSpec { title: NAME, description: DESC, anime, source_id: 5, in_library, chapters: 10 });
    st.detail_chapters_asc = true;
    st.cmds.clear();
    (db, st)
}
