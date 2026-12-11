//! Updates: new chapters of one series on one day share one card ("3 new chapters ·
//! Ch 5 to Ch 7") with a Read button for the oldest unread one and a Download-all button.
//! A series with one new chapter keeps the plain row that opens that chapter.

use super::glass_parts as gp;
use super::*;

/// True when `hay` has `needle` in it, whatever the case.
pub(crate) fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_lowercase().contains(&needle.to_lowercase())
}

/// A button on a card that holds several chapters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdButton {
    Read,
    Download,
}

/// A plain row, and a card with its button line.
const ROW_H: f32 = 68.0;
const CARD_H: f32 = 112.0;
/// The glass page's row: 12 above, the 66 cover (44 wide, 2:3), 12 below. A card of several
/// chapters adds a 44 line for its buttons (36 high, 8 under the cover).
const GLASS_ROW_H: f32 = gp::THUMB_ROW_DP;
const GLASS_GROUP_H: f32 = gp::THUMB_ROW_DP + 44.0;
const THUMB_W: f32 = 44.0;
const THUMB_H: f32 = 66.0;
/// Desktop Updates cards use tighter vertical padding and smaller thumbnails/buttons.
const DESK_ROW_H: f32 = 72.0;
const DESK_GROUP_H: f32 = 98.0;
const DESK_TEXT_BLOCK_GROUP_H: f32 = 58.0;
const DESK_BTN_H: f32 = 28.0;
const DESK_THUMB_W: f32 = 38.0;
const DESK_THUMB_H: f32 = 56.0;
const DESK_GROUP_THUMB_W: f32 = 52.0;
const DESK_GROUP_THUMB_H: f32 = 78.0;

/// What the end of a glass row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdGlyph {
    /// The download arrow: a tap saves the chapter.
    Download,
    /// A grey tick: saved already. A state, not a button.
    Done,
    /// Nothing: the title streams (the Torrentio add-on) and keeps no files.
    None,
}

/// The parts of one glass row, where the page is now. `row` is the part the grid lays out (82
/// high; a card of several chapters is taller, its buttons under that).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct UpdRowParts {
    pub row: Rect,
    pub thumb: Rect,
    pub text_x: f32,
    pub text_w: f32,
    pub end: Rect,
}

/// How long ago, in plain words: "just now", "5 minutes ago", "2 hours ago", "yesterday",
/// "3 days ago", "2 weeks ago", "2 months ago", "over a year ago". A clock that runs behind
/// never says minus.
pub fn ago_words(ms: i64) -> String {
    const MIN: i64 = 60_000;
    let plural = |n: i64, unit: &str| if n == 1 { format!("1 {unit} ago") } else { format!("{n} {unit}s ago") };
    if ms < MIN {
        return "just now".into();
    }
    let mins = ms / MIN;
    if mins < 60 {
        return plural(mins, "minute");
    }
    let hours = mins / 60;
    if hours < 24 {
        return plural(hours, "hour");
    }
    let days = hours / 24;
    match days {
        1 => "yesterday".into(),
        2..=13 => plural(days, "day"),
        14..=55 => plural(days / 7, "week"),
        _ if days < 365 => plural((days / 30).max(2), "month"),
        _ => "over a year ago".into(),
    }
}

/// The Updates list made ready to draw: the days with their series groups, and the row
/// positions from the list top (before scrolling).
pub struct UpdatesView {
    pub groups: Vec<(String, Vec<Vec<usize>>)>,
    pub layout: Vec<(f32, f32, UpdatesRow)>,
    /// The same rows with where each sits across the page (see `UpdCell`), and how far down
    /// the last of them ends.
    pub cells: Vec<UpdCell>,
    pub content_h: f32,
}

/// One line of the Updates list with its place across the page: `x` and `w` are in the page's
/// own positions. On a wide window the cards of a day flow into columns, so the cards of one
/// grid row share a `y` and differ in `x`.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdCell {
    pub y: f32,
    pub h: f32,
    pub row: UpdatesRow,
    pub x: f32,
    pub w: f32,
}

impl AppState {
    /// Height in dp of a single-chapter glass Updates card/row on this platform.
    pub fn updates_row_h_dp(&self) -> f32 {
        if self.desktop { DESK_ROW_H } else { GLASS_ROW_H }
    }

    /// Height in dp of a multi-chapter grouped glass Updates card on this platform.
    pub fn updates_group_h_dp(&self) -> f32 {
        if self.desktop { DESK_GROUP_H } else { GLASS_GROUP_H }
    }

    /// Vertical box height in dp used to position title/subtitle text in an Updates card.
    pub fn updates_text_block_dp(&self, grouped: bool) -> f32 {
        if self.desktop {
            if grouped { DESK_TEXT_BLOCK_GROUP_H } else { DESK_ROW_H }
        } else {
            GLASS_ROW_H
        }
    }

    /// The view for drawing. Built again only when what it shows changes (an update, its read
    /// or saved marks, the width, the density, the minute or the errors line), so a frame
    /// costs a hash and a clone of one pointer.
    pub fn updates_view(&mut self) -> std::sync::Arc<UpdatesView> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.clock_ms as i64).div_euclid(60_000).hash(&mut h);
        (self.tz_offset_ms, self.density.to_bits(), self.width.to_bits(), self.glass_page(), self.shows_update_errors_strip()).hash(&mut h);
        self.updates_columns().0.hash(&mut h);
        self.updates_query.hash(&mut h);
        self.updates.len().hash(&mut h);
        for u in &self.updates {
            (u.manga_id, u.chapter_id, u.date_fetch_ms, u.read, u.downloaded).hash(&mut h);
        }
        let key = h.finish();
        if let Some((k, v)) = &self.updates_view_cache {
            if *k == key {
                return v.clone();
            }
        }
        let groups = self.updates_groups();
        let cells = self.updates_cells_of(0.0, &groups);
        let layout = cells.iter().map(|c| (c.y, c.h, c.row.clone())).collect();
        let content_h = cells.iter().map(|c| c.y + c.h).fold(0.0, f32::max);
        let v = std::sync::Arc::new(UpdatesView { groups, layout, cells, content_h });
        self.updates_view_cache = Some((key, v.clone()));
        self.updates_view_builds += 1;
        v
    }

    /// The updates as drawn, in list order: each day's label with its series groups
    /// (indexes into `updates`, newest chapter first).
    pub fn updates_groups(&self) -> Vec<(String, Vec<Vec<usize>>)> {
        let now = self.clock_ms as i64;
        let mut days: Vec<(String, Vec<Vec<usize>>)> = Vec::new();
        for (i, u) in self.updates.iter().enumerate() {
            if !self.update_matches(u) {
                continue;
            }
            let label = day_label(u.date_fetch_ms, now, self.tz_offset_ms);
            if days.last().map_or(true, |(l, _)| *l != label) {
                days.push((label, Vec::new()));
            }
            let groups = &mut days.last_mut().unwrap().1;
            match groups.iter_mut().find(|g| self.updates[g[0]].manga_id == u.manga_id) {
                Some(g) => g.push(i),
                None => groups.push(vec![i]),
            }
        }
        days
    }

    /// The Updates list as drawn: `(y, height, row)` from the list top `top` (before
    /// scrolling), a day heading before each new local day, one row per series per day.
    /// The glass page starts with its note line, labels the days as the boards do and puts
    /// each day in one card (rows 82 high, 83 with the rule above all but the first).
    pub fn updates_layout(&self, top: f32) -> Vec<(f32, f32, UpdatesRow)> {
        self.updates_layout_of(top, &self.updates_groups())
    }

    /// The same, from groups already made (drawing makes them once a frame).
    pub fn updates_layout_of(&self, top: f32, groups: &[(String, Vec<Vec<usize>>)]) -> Vec<(f32, f32, UpdatesRow)> {
        self.updates_cells_of(top, groups).into_iter().map(|c| (c.y, c.h, c.row)).collect()
    }

    /// How many columns the Updates cards flow into and how wide each is. One column is today's
    /// list (day cards on the glass look, edge to edge rows on Classic); a wide computer window
    /// gives as many equal columns as fit, each at least 360 dp, 12 dp apart.
    pub fn updates_columns(&self) -> (usize, f32) {
        let d = self.density;
        let (_, inner) = self.updates_inner();
        if self.wide_touch() && self.screen == Screen::Main(MainTab::Updates) {
            return ui_flow::touch_columns(inner, d);
        }
        if !self.desktop || !self.modern() || self.side_frame() <= 0.0 {
            return (1, inner);
        }
        ui_flow::flow(inner, ui_flow::col_min_dp(self.modern(), ui_flow::UPDATES_COL_MIN_DP) * d, ui_flow::GAP_DP * d)
    }

    /// Where the cards' room starts and how wide it is: the glass page has the 16 dp margins,
    /// Classic's rows run edge to edge.
    fn updates_inner(&self) -> (f32, f32) {
        let d = self.density;
        if self.glass_page() {
            (self.content_left() + gp::SIDE_DP * d, (self.content_width() - 2.0 * gp::SIDE_DP * d).max(1.0))
        } else {
            (self.content_left(), self.content_width())
        }
    }

    /// The Updates list with each line's place across the page.
    pub fn updates_cells(&self, top: f32) -> Vec<UpdCell> {
        self.updates_cells_of(top, &self.updates_groups())
    }

    pub fn updates_cells_of(&self, top: f32, groups: &[(String, Vec<Vec<usize>>)]) -> Vec<UpdCell> {
        let (x0, inner) = self.updates_inner();
        let (cols, col_w) = self.updates_columns();
        if cols < 2 {
            let rows = if self.glass_page() { self.glass_updates_layout(top, groups) } else { self.classic_updates_layout(top, groups) };
            return rows.into_iter().map(|(y, h, row)| UpdCell { y, h, row, x: x0, w: inner }).collect();
        }
        if self.glass_page() {
            self.glass_updates_cells_wide(top, groups, cols, col_w)
        } else {
            self.classic_updates_cells_wide(top, groups, cols, col_w)
        }
    }

    fn classic_updates_layout(&self, top: f32, groups: &[(String, Vec<Vec<usize>>)]) -> Vec<(f32, f32, UpdatesRow)> {
        let d = self.density;
        let hdr_h = 36.0 * d;
        let mut out = Vec::with_capacity(self.updates.len() + 8);
        let mut y = top;
        for (label, groups) in groups.iter().cloned() {
            out.push((y, hdr_h, UpdatesRow::Header(label)));
            y += hdr_h;
            for g in groups {
                let h = if g.len() > 1 { CARD_H } else { ROW_H } * d;
                out.push((y, h, UpdatesRow::Item(g[0])));
                y += h;
            }
        }
        out
    }

    /// Wide Modern: the note line, then under each day's label its cards in a grid, one card
    /// each, 12 dp apart down and across. A card keeps its own height (82, or 126 with the
    /// buttons of several chapters) and the next grid row starts under the tallest of this one.
    fn glass_updates_cells_wide(&self, top: f32, day_groups: &[(String, Vec<Vec<usize>>)], cols: usize, col_w: f32) -> Vec<UpdCell> {
        let d = self.density;
        let (x0, inner) = self.updates_inner();
        let gap = self.cols_gap();
        let (note_top, first_gap, day_gap, label_bot) = if self.desktop {
            (2.0, 8.0, 14.0, 6.0)
        } else {
            (6.0, 16.0, gp::LABEL_TOP_DP, gp::LABEL_BOTTOM_DP)
        };
        let row_gap = if self.desktop { 8.0 * d } else { gap };
        let (row_dp, group_dp) = (self.updates_row_h_dp(), self.updates_group_h_dp());
        let mut out = Vec::with_capacity(self.updates.len() + 10);
        let mut y = top + note_top * d;
        // One line holds the note, or the failures when the last check had some: a check that
        // ends with failures changes this line and moves nothing under it.
        let line = if self.shows_update_errors_strip() { UpdatesRow::Errors } else { UpdatesRow::Note };
        out.push(UpdCell { y, h: gp::NOTE_H_DP * d, row: line, x: x0, w: inner });
        y += gp::NOTE_H_DP * d;
        let mut first = true;
        for (label, groups) in day_groups {
            y += if first { first_gap } else { day_gap } * d;
            first = false;
            out.push(UpdCell { y, h: gp::LABEL_H_DP * d, row: UpdatesRow::Header(label.clone()), x: x0, w: inner });
            y += (gp::LABEL_H_DP + label_bot) * d;
            for line in groups.chunks(cols) {
                let h_of = |g: &Vec<usize>| (if g.len() > 1 { group_dp } else { row_dp }) * d;
                // Every card in a row is as tall as the tallest one in it.
                let line_h = line.iter().map(h_of).fold(0.0, f32::max);
                for (c, g) in line.iter().enumerate() {
                    out.push(UpdCell { y, h: line_h, row: UpdatesRow::Item(g[0]), x: x0 + ui_flow::col_x(c, col_w, gap), w: col_w });
                }
                y += line_h + row_gap;
            }
            y -= row_gap;
        }
        out
    }

    /// Wide Classic: each day's label across the page, then its rows in the same grid; the
    /// rows are square and edge to edge in their column, with a 12 dp gap between columns.
    fn classic_updates_cells_wide(&self, top: f32, day_groups: &[(String, Vec<Vec<usize>>)], cols: usize, col_w: f32) -> Vec<UpdCell> {
        let d = self.density;
        let (x0, inner) = self.updates_inner();
        let gap = self.cols_gap();
        let hdr_h = 36.0 * d;
        let mut out = Vec::with_capacity(self.updates.len() + 8);
        let mut y = top;
        for (label, groups) in day_groups {
            out.push(UpdCell { y, h: hdr_h, row: UpdatesRow::Header(label.clone()), x: x0, w: inner });
            y += hdr_h;
            for line in groups.chunks(cols) {
                let h_of = |g: &Vec<usize>| (if g.len() > 1 { CARD_H } else { ROW_H }) * d;
                let line_h = line.iter().map(h_of).fold(0.0, f32::max);
                for (c, g) in line.iter().enumerate() {
                    out.push(UpdCell { y, h: line_h, row: UpdatesRow::Item(g[0]), x: x0 + ui_flow::col_x(c, col_w, gap), w: col_w });
                }
                y += line_h;
            }
        }
        out
    }

    fn glass_updates_layout(&self, top: f32, day_groups: &[(String, Vec<Vec<usize>>)]) -> Vec<(f32, f32, UpdatesRow)> {
        let d = self.density;
        let (note_top, first_gap, day_gap, label_bot) = if self.desktop {
            (2.0, 8.0, 14.0, 6.0)
        } else {
            (6.0, 16.0, gp::LABEL_TOP_DP, gp::LABEL_BOTTOM_DP)
        };
        let (row_dp, group_dp) = (self.updates_row_h_dp(), self.updates_group_h_dp());
        let mut out = Vec::with_capacity(self.updates.len() + 10);
        // The switch ends 6 above the header's bottom and the note sits 12 under it.
        let mut y = top + note_top * d;
        let line = if self.shows_update_errors_strip() { UpdatesRow::Errors } else { UpdatesRow::Note };
        out.push((y, gp::NOTE_H_DP * d, line));
        y += gp::NOTE_H_DP * d;
        let mut first = true;
        for (label, groups) in day_groups {
            y += if first { first_gap } else { day_gap } * d;
            first = false;
            out.push((y, gp::LABEL_H_DP * d, UpdatesRow::Header(label.clone())));
            y += (gp::LABEL_H_DP + label_bot) * d;
            for (n, g) in groups.iter().enumerate() {
                let base = if g.len() > 1 { group_dp } else { row_dp };
                let h = (base + if n > 0 { 1.0 } else { 0.0 }) * d;
                out.push((y, h, UpdatesRow::Item(g[0])));
                y += h;
            }
        }
        out
    }

    /// The day cards on the glass page, where the page is now: one rounded rectangle round
    /// each run of rows under a label.
    pub fn updates_cards(&self) -> Vec<Rect> {
        let d = self.density;
        let (x, w) = self.updates_inner();
        let top = self.page_top() - self.scroll_y;
        if self.updates_columns().0 > 1 {
            // Wide: one card for each item.
            return self.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Item(_))).map(|c| Rect::new(c.x, top + c.y, c.w, c.h)).collect();
        }
        let _ = d;
        let mut cards: Vec<Rect> = Vec::new();
        let mut open: Option<(f32, f32)> = None;
        for (y, h, row) in self.updates_layout(0.0) {
            if matches!(row, UpdatesRow::Item(_)) {
                open = Some((open.map_or(y, |(a, _)| a), y + h));
            } else if let Some((a, b)) = open.take() {
                cards.push(Rect::new(x, top + a, w, b - a));
            }
        }
        if let Some((a, b)) = open {
            cards.push(Rect::new(x, top + a, w, b - a));
        }
        cards
    }

    /// Where the parts of update `i`'s glass row are, `i` being the first of its card. None
    /// when this is not the glass page or the row is not in the list.
    pub fn updates_row_parts(&self, i: usize) -> Option<UpdRowParts> {
        if !self.glass_page() {
            return None;
        }
        let c = self.updates_cells(0.0).into_iter().find(|c| c.row == UpdatesRow::Item(i))?;
        Some(self.updates_parts_in(c.x, c.w, c.y, c.h, self.updates_group(i).len() > 1))
    }

    /// The parts of the glass row at list position `ry`, `rh` high (`grouped`: a card of
    /// several chapters, with its buttons' line under the 82), in the one column.
    pub fn updates_parts_at(&self, ry: f32, rh: f32, grouped: bool) -> UpdRowParts {
        let (x, w) = self.updates_inner();
        self.updates_parts_in(x, w, ry, rh, grouped)
    }

    /// The same for a card `w` wide with its left edge at `x`.
    pub fn updates_parts_in(&self, x: f32, w: f32, ry: f32, rh: f32, grouped: bool) -> UpdRowParts {
        let d = self.density;
        if self.desktop && self.glass_page() {
            let base = if grouped { DESK_GROUP_H } else { DESK_ROW_H } * d;
            let y_off = if self.updates_columns().0 > 1 { ((rh - base) * 0.5).max(0.0) } else { rh - base };
            let row = Rect::new(x, self.page_top() + ry - self.scroll_y + y_off, w, base);
            if grouped {
                let thumb = Rect::new(row.x + 12.0 * d, row.y + 10.0 * d, DESK_GROUP_THUMB_W * d, DESK_GROUP_THUMB_H * d);
                let text_x = row.x + (12.0 + DESK_GROUP_THUMB_W + 12.0) * d;
                let text_w = (row.x + row.w - 12.0 * d - text_x).max(1.0);
                return UpdRowParts { row, thumb, text_x, text_w, end: Rect::new(row.x + row.w, row.y, 0.0, 0.0) };
            }
            let thumb = Rect::new(row.x + 12.0 * d, row.y + (DESK_ROW_H - DESK_THUMB_H) * 0.5 * d, DESK_THUMB_W * d, DESK_THUMB_H * d);
            let text_x = row.x + (12.0 + DESK_THUMB_W + 12.0) * d;
            let end = Rect::new(row.x + row.w - (gp::END_BOX_DP + 4.0) * d, row.y + (DESK_ROW_H - gp::END_BOX_DP) * 0.5 * d, gp::END_BOX_DP * d, gp::END_BOX_DP * d);
            let text_w = (end.x - 8.0 * d - text_x).max(1.0);
            return UpdRowParts { row, thumb, text_x, text_w, end };
        }
        let base = if grouped { GLASS_GROUP_H } else { GLASS_ROW_H } * d;
        let row = Rect::new(x, self.page_top() + ry - self.scroll_y + if self.updates_columns().0 > 1 { 0.0 } else { rh - base }, w, base);
        // The grid lays out the top part; a card of several chapters has its buttons under it.
        let top = Rect::new(row.x, row.y, row.w, GLASS_ROW_H * d);
        let g = gp::row_grid(top, gp::RowLead::Slot, gp::RowEnd::Glyph, d);
        let lead = g.lead.unwrap_or_default();
        let thumb = Rect::new(lead.x, top.y + (top.h - THUMB_H * d) * 0.5, THUMB_W * d, THUMB_H * d);
        UpdRowParts { row, thumb, text_x: g.text_x, text_w: g.text_w, end: g.end.unwrap_or_default() }
    }

    /// What the end of update `i`'s row shows: the download arrow, or a tick once every chapter
    /// of the card is saved.
    pub fn updates_end_glyph(&self, i: usize) -> UpdGlyph {
        if self.updates.get(i).is_some_and(|u| !Self::source_keeps_files(u.source_id)) {
            return UpdGlyph::None;
        }
        if self.updates_group(i).iter().all(|&j| self.updates.get(j).is_some_and(|u| u.downloaded)) { UpdGlyph::Done } else { UpdGlyph::Download }
    }

    /// The row's name is greyed when everything in it is read.
    pub fn updates_row_read(&self, i: usize) -> bool {
        self.updates_group(i).iter().all(|&j| self.updates.get(j).is_some_and(|u| u.read))
    }

    /// Mark all read: every unread chapter in the rows shown (the search, if one is typed),
    /// saved at once, with a message that has Undo.
    pub(crate) fn mark_updates_read(&mut self, db: &MangaDb) {
        let ids: Vec<i64> = self.updates.iter().filter(|u| !u.read && self.update_matches(u)).map(|u| u.chapter_id).collect();
        if ids.is_empty() {
            self.toast("Everything here is already read");
            return;
        }
        if db.set_chapters_read(&ids, true).is_err() {
            return;
        }
        for u in self.updates.iter_mut().filter(|u| ids.contains(&u.chapter_id)) {
            u.read = true;
        }
        self.updates_generation += 1;
        let msg = if ids.len() == 1 { "Marked 1 chapter as read".to_string() } else { format!("Marked {} chapters as read", ids.len()) };
        // The site hears of it once the message (with Undo) is gone.
        let hold_ms = Self::toast_secs(&msg).max(8) as i64 * 1000;
        self.tracking_marked_updates(&ids, hold_ms, db);
        self.toast_with(msg, ToastAction::UndoMarkRead);
        self.read_undo = ids;
    }

    /// Undo on that message: only the read mark goes back; the page reached stays as it was.
    pub(crate) fn undo_mark_read(&mut self, db: &MangaDb) {
        let ids = std::mem::take(&mut self.read_undo);
        let titles = self.tracking_titles_of_updates(&ids);
        self.tracking_undo_marked(&titles, db);
        for id in &ids {
            let _ = db.set_chapter_read(*id, false);
        }
        for u in self.updates.iter_mut().filter(|u| ids.contains(&u.chapter_id)) {
            u.read = false;
        }
        self.updates_generation += 1;
    }

    /// True when the typed search (if any) is in the update's title or chapter name.
    pub(crate) fn update_matches(&self, u: &UpdateEntry) -> bool {
        let q = self.updates_query.trim();
        q.is_empty() || contains_ci(&u.manga_title, q) || contains_ci(&u.chapter_name, q)
    }

    /// The Updates page's note line. Built again only when the minute changes (or the time
    /// of the check does), so a frame costs a comparison.
    pub fn updates_note(&mut self) -> &str {
        let minute = (self.clock_ms as i64).div_euclid(60_000);
        if self.updates_note_cache.0 != minute || self.updates_note_cache.1 != self.updates_checked_ms {
            let when = if self.updates_checked_ms <= 0 { "Not checked yet".to_string() } else { format!("Checked {}", ago_words(self.clock_ms as i64 - self.updates_checked_ms)) };
            self.updates_note_cache = (minute, self.updates_checked_ms, when);
            self.updates_note_builds += 1;
        }
        &self.updates_note_cache.2
    }

    /// Takes this side's check time from the settings, else from the last time any title
    /// had its chapters fetched.
    pub(crate) fn refresh_checked_ms(&mut self, db: &MangaDb) {
        let kind = self.kind();
        let kept = if kind == 1 { self.settings.last_checked_anime } else { self.settings.last_checked_manga };
        self.updates_checked_ms = if kept > 0 { kept } else { db.last_library_check(kind) };
    }

    /// Every update in the same card as update `i`, newest first.
    pub fn updates_group(&self, i: usize) -> Vec<usize> {
        self.updates_groups().into_iter().flat_map(|(_, g)| g).find(|g| g.contains(&i)).unwrap_or_else(|| vec![i])
    }

    /// The line under the title: the chapter's name, or "3 new chapters · Ch 5 to Ch 7".
    pub fn updates_summary(&self, i: usize) -> String {
        let mut s = String::new();
        self.updates_summary_into(&self.updates_group(i), &mut s);
        s
    }

    /// The same for the card `g` (indexes into `updates`, newest first), written into `buf`.
    pub fn updates_summary_into(&self, g: &[usize], buf: &mut String) {
        use std::fmt::Write;
        buf.clear();
        if g.is_empty() {
            return;
        }
        // A card counts what is still new: a chapter read anywhere (the reader, the player, a
        // title's page) leaves the count and the range, the same source the row's grey follows.
        let unread: Vec<usize> = g.iter().copied().filter(|&j| self.updates.get(j).is_some_and(|u| !u.read)).collect();
        let single = |j: usize, buf: &mut String| {
            let u = &self.updates[j];
            if self.glass_page() {
                // The boards' second line: the chapter, then where it stands.
                let state = if u.downloaded {
                    "Downloaded"
                } else if u.read {
                    if self.kind() == 1 { "Watched" } else { "Read" }
                } else {
                    "New"
                };
                let _ = write!(buf, "{} · {state}", u.chapter_name);
            } else {
                buf.push_str(&u.chapter_name);
            }
        };
        if g.len() == 1 {
            single(g[0], buf);
            return;
        }
        if unread.len() == 1 {
            single(unread[0], buf);
            return;
        }
        let what = if self.kind() == 1 { "episodes" } else { "chapters" };
        let short = |j: usize| {
            let n = &self.updates[j].chapter_name;
            n.split(" - ").next().unwrap_or(n).trim().to_string()
        };
        if unread.is_empty() {
            let _ = write!(buf, "{} {what} · {} to {}", g.len(), short(g[g.len() - 1]), short(g[0]));
        } else {
            let _ = write!(buf, "{} new {what} · {} to {}", unread.len(), short(unread[unread.len() - 1]), short(unread[0]));
        }
    }

    /// The button line of a card that holds several chapters (none on a plain row), on screen.
    pub fn updates_buttons(&self, i: usize) -> Vec<(Rect, UpdButton)> {
        self.updates_cells(0.0)
            .into_iter()
            .find(|c| c.row == UpdatesRow::Item(i))
            .filter(|_| self.updates_group(i).len() > 1)
            .and_then(|c| self.updates_buttons_pair_in(c.x, c.y, c.h))
            .map_or_else(Vec::new, |p| p.to_vec())
            .into_iter()
            .filter(|(_, b)| *b != UpdButton::Download || self.updates.get(i).is_none_or(|u| Self::source_keeps_files(u.source_id)))
            .collect()
    }

    /// The buttons of the row at list position `ry` with height `rh` (none on a plain row).
    pub fn updates_buttons_at(&self, ry: f32, rh: f32) -> Vec<(Rect, UpdButton)> {
        self.updates_buttons_pair(ry, rh).map_or_else(Vec::new, |p| p.to_vec())
    }

    /// The same two buttons without a Vec (drawing asks for them every frame).
    pub fn updates_buttons_pair(&self, ry: f32, rh: f32) -> Option<[(Rect, UpdButton); 2]> {
        self.updates_buttons_pair_in(self.updates_inner().0, ry, rh)
    }

    /// The two buttons of the card whose left edge is at `x`.
    pub fn updates_buttons_pair_in(&self, x: f32, ry: f32, rh: f32) -> Option<[(Rect, UpdButton); 2]> {
        let d = self.density;
        if self.glass_page() {
            if self.desktop {
                if rh < DESK_GROUP_H * d - 0.5 {
                    return None;
                }
                let bx = x + (12.0 + DESK_GROUP_THUMB_W + 12.0) * d;
                let row_top = self.page_top() + ry - self.scroll_y + if self.updates_columns().0 > 1 { 0.0 } else { rh - DESK_GROUP_H * d };
                let by = row_top + 60.0 * d;
                let (_, card_w) = self.updates_columns();
                let room = (x + card_w - 12.0 * d - bx).max(0.0);
                let (mut read_w, mut dl_w) = (78.0 * d, 132.0 * d);
                if read_w + 8.0 * d + dl_w > room {
                    read_w = (room - 8.0 * d) * 0.38;
                    dl_w = room - 8.0 * d - read_w;
                }
                return Some([(Rect::new(bx, by, read_w, DESK_BTN_H * d), UpdButton::Read), (Rect::new(bx + read_w + 8.0 * d, by, dl_w, DESK_BTN_H * d), UpdButton::Download)]);
            }
            if rh < GLASS_GROUP_H * d {
                return None;
            }
            // Under the cover, on the words' line: 36 high, 8 apart.
            let x = x + (gp::ROW_PAD_X_DP + gp::SLOT_DP + gp::SLOT_GAP_DP) * d;
            let y = self.page_top() + ry - self.scroll_y + (rh - GLASS_GROUP_H * d) + GLASS_ROW_H * d;
            // In a narrow column the two buttons share what is left of the card (16 dp margin at
            // its right) instead of running past its edge.
            let (_, card_w) = self.updates_columns();
            let card_left = x - (gp::ROW_PAD_X_DP + gp::SLOT_DP + gp::SLOT_GAP_DP) * d;
            let room = (card_left + card_w - gp::ROW_PAD_X_DP * d - x).max(0.0);
            let (mut read_w, mut dl_w) = (96.0 * d, 140.0 * d);
            if read_w + 8.0 * d + dl_w > room {
                read_w = (room - 8.0 * d) * 0.4;
                dl_w = room - 8.0 * d - read_w;
            }
            return Some([(Rect::new(x, y, read_w, 36.0 * d), UpdButton::Read), (Rect::new(x + read_w + 8.0 * d, y, dl_w, 36.0 * d), UpdButton::Download)]);
        }
        if rh < CARD_H * d {
            return None;
        }
        let y = self.page_top() + self.updates_banner_h() + ry - self.scroll_y + 66.0 * d;
        let x = x + 62.0 * d + self.card_shift_px();
        Some([
            (Rect::new(x, y, 104.0 * d, 36.0 * d), UpdButton::Read),
            (Rect::new(x + 112.0 * d, y, 132.0 * d, 36.0 * d), UpdButton::Download),
        ])
    }

    /// What a card's button says.
    pub fn updates_button_label(&self, i: usize, b: UpdButton) -> String {
        match b {
            UpdButton::Read if self.kind() == 1 => "Watch".into(),
            UpdButton::Read => "Read".into(),
            UpdButton::Download => format!("Download all {}", self.updates_group(i).len()),
        }
    }

    /// A tap on the Updates list at screen `(x, y)`.
    pub(crate) fn updates_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if self.empty_page_tap(x, y, db) {
            return;
        }
        let rel_y = y - self.page_top() + self.scroll_y - self.updates_banner_h();
        let cells = self.updates_cells(0.0);
        if self.glass_page() {
            // The line that says some titles failed opens the reasons.
            if self.update_errors_has_reasons() && cells.iter().any(|c| c.row == UpdatesRow::Errors && rel_y >= c.y - 6.0 * self.density && rel_y < c.y + c.h + 6.0 * self.density) {
                self.push_screen(Screen::UpdateErrors);
                return;
            }
        }
        let hit = cells.into_iter().find_map(|c| match c.row {
            UpdatesRow::Item(i) if rel_y >= c.y && rel_y < c.y + c.h && x >= c.x && x < c.x + c.w => Some((i, c)),
            _ => None,
        });
        let Some((idx, cell)) = hit else { return };
        let Some(u) = self.updates.get(idx).cloned() else { return };
        if let Some((_, b)) = self.updates_buttons(idx).into_iter().find(|(r, _)| r.contains(x, y)) {
            match b {
                UpdButton::Read => self.read_update_group(idx, db),
                UpdButton::Download => self.download_update_group(idx, db),
            }
            return;
        }
        let parts = self.updates_row_parts(idx);
        if let Some(p) = parts {
            // The arrow saves the chapter (every chapter of a card); a tick is only a state.
            if p.end.w > 0.0 && self.updates_end_glyph(idx) == UpdGlyph::Download && p.end.contains(x, y) {
                self.download_update_group(idx, db);
                return;
            }
        }
        let Ok(Some(m)) = db.get_manga_by_id(u.manga_id) else { return };
        // A card opens the title page; on a plain row only the cover does, the rest reads.
        let on_cover = match parts {
            Some(p) => x < p.text_x - 6.0 * self.density,
            None => x < cell.x + 56.0 * self.density,
        };
        if on_cover || self.updates_group(idx).len() > 1 {
            self.open_manga_detail(m, db);
            return;
        }
        let chapters = db.list_chapters(m.id).unwrap_or_default();
        match chapters.iter().position(|c| c.id == u.chapter_id) {
            Some(ci) => self.open_reader(m, chapters, ci),
            None => self.open_manga_detail(m, db),
        }
    }

    /// Opens the oldest unread chapter of the card (the oldest one if all are read).
    fn read_update_group(&mut self, i: usize, db: &MangaDb) {
        let g = self.updates_group(i);
        let pick = g.iter().rev().find(|&&j| !self.updates[j].read).or(g.last()).copied();
        let Some(u) = pick.map(|j| self.updates[j].clone()) else { return };
        let Ok(Some(m)) = db.get_manga_by_id(u.manga_id) else { return };
        let chapters = db.list_chapters(m.id).unwrap_or_default();
        match chapters.iter().position(|c| c.id == u.chapter_id) {
            Some(ci) => self.open_reader(m, chapters, ci),
            None => self.open_manga_detail(m, db),
        }
    }

    /// Downloads every chapter of the card that isn't downloaded or downloading, oldest first.
    pub(crate) fn download_update_group(&mut self, i: usize, db: &MangaDb) {
        let Some(u) = self.updates.get(i).cloned() else { return };
        if !Self::source_keeps_files(u.source_id) {
            return;
        }
        let Ok(Some(m)) = db.get_manga_by_id(u.manga_id) else { return };
        if !self.has_installed_source(m.source_id) {
            self.toast(self.site_error(m.source_id, "Extension not installed".into()));
            return;
        }
        let ids: Vec<i64> = self.updates_group(i).iter().rev().map(|&j| self.updates[j].chapter_id).collect();
        let chapters = db.list_chapters(m.id).unwrap_or_default();
        let targets: Vec<ChapterItem> = ids
            .iter()
            .filter_map(|id| chapters.iter().find(|c| c.id == *id))
            .filter(|c| c.downloaded_path.is_empty() && !self.downloading_chapters.contains_key(&c.id))
            .cloned()
            .collect();
        let what = if m.kind == 1 { "episodes" } else { "chapters" };
        if targets.is_empty() {
            self.toast(format!("These {what} are already downloaded"));
            return;
        }
        for ch in &targets {
            self.downloading_chapters.insert(ch.id, (0, 0));
            self.track_download(&m, ch);
            let cmd = if m.kind == 1 {
                self.episode_download_cmd(m.source_id, m.id, ch)
            } else {
                AppCmd::DownloadChapter {
                    source_id: m.source_id,
                    manga_id: m.id,
                    chapter_id: ch.id,
                    chapter_url: ch.url.clone(),
                    chapter_name: ch.name.clone(),
                }
            };
            self.cmds.push(cmd);
        }
        let n = targets.len();
        self.toast(if n == 1 { format!("Downloading {}...", targets[0].name) } else { format!("Downloading {n} {what} of {}", m.title) });
    }
}
