//! The chapter list in the reader and the episode list in the player: one button in the top
//! bar opens a panel with every chapter (or episode) of the open title, as its page shows them,
//! the open one marked and in view. A tap on a row opens that one in place, by the same path the
//! next-chapter button and the player's episode list already use.
//!
//! On a phone the panel is a sheet along the bottom (grabber, round X, "Chapters" and the
//! count); on the unfolded phone and on a computer it hangs under the button. Only the rows in
//! view are drawn, so a thousand chapters cost no more than ten.

use super::*;
use std::sync::Arc;
use super::glass_parts as gp;

/// A sheet is at most this much of the screen's height.
pub const JUMP_SHEET_MAX: f32 = 0.62;
/// The longest the list may have the keyboard's arrow step (one row).
const JUMP_WHEEL_DP: f32 = 56.0;

/// One line of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct JumpRow {
    /// Where this chapter is in the list the reader (or player) holds.
    pub idx: usize,
    pub name: String,
    /// The grey line under the name: the date and the group, then the state, as the title page
    /// writes them.
    pub sub: String,
    pub read: bool,
    pub current: bool,
    pub downloaded: bool,
    /// A section heading ("Subtitles", "Spoken language"): not a choice, no tick, no divider.
    pub heading: bool,
    /// A version's spoken language ("Japanese + English"): the list part puts it after the first
    /// line when that fits and at the start of the second line when it does not. Empty elsewhere.
    pub lang: String,
}

/// What the panel lists: built when it opens, kept while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct JumpList {
    pub rows: Vec<JumpRow>,
    /// "Chapters" or "Episodes".
    pub title: &'static str,
    /// "142 chapters".
    pub count: String,
    /// The open chapter's place in `rows`.
    pub current: Option<usize>,
    /// The Torrentio add-on's versions, not chapters or episodes.
    pub versions: bool,
    /// The player's subtitles and spoken languages.
    pub subs: bool,
    /// Something is being fetched: the words beside the standard indicator, in place of rows.
    pub waiting: Option<&'static str>,
    /// The first row is a sentence (not a choice): it wraps and is not tappable.
    pub note: bool,
}

/// Where the parts of the open panel are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JumpLayout {
    pub panel: Rect,
    /// A phone's sheet: grabber, X, title place. None when the panel hangs under its button.
    pub bar: Option<gp::SheetBar>,
    /// Where the title and the count go on the hung panel's header (the sheet uses `bar`).
    pub head: Rect,
    /// The part of the panel the rows scroll in.
    pub list: Rect,
    pub row_h: f32,
    pub hung: bool,
    /// The button the panel grows out of.
    pub anchor: Rect,
}

/// A finger on the panel.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct JumpTouch {
    x0: f32,
    y0: f32,
    last_y: f32,
    moved: bool,
    last_ms: u64,
    vel: f32,
    /// The finger came down on a gliding list: it only stops it.
    stopped_glide: bool,
}

impl AppState {
    /// The title the reader or player has open: its record, the list it walks, and the open one.
    fn jump_source(&self) -> Option<(&MangaItem, &[ChapterItem], usize, bool)> {
        match self.screen {
            Screen::Reader => self.reader.as_ref().map(|r| (&r.manga, r.chapters.as_slice(), r.chapter_idx, r.manga.kind == 1)),
            Screen::Player => self.player.as_ref().map(|p| (&p.manga, p.episodes.as_slice(), p.episode_idx, true)),
            _ => None,
        }
    }

    /// The grey line of a row: "3 days ago · group", then "Page 12", "Read" or the like.
    fn jump_sub(&self, c: &ChapterItem, anime: bool) -> String {
        let age = chapter_age(c.date_upload, self.clock_ms as i64, self.tz_offset_ms);
        let group = shown_scanlator(&c.scanlator);
        let mut s = age;
        if !group.is_empty() {
            if !s.is_empty() {
                s.push_str(" · ");
            }
            s.push_str(group);
        }
        let mut words = String::new();
        match self.chapter_status(c) {
            RowStatus::Read if anime => RowStatus::Watched.write_words_tr(self, &mut words),
            other => other.write_words_tr(self, &mut words),
        }
        if !words.is_empty() {
            if !s.is_empty() {
                s.push_str(" · ");
            }
            s.push_str(&words);
        }
        if AppState::episode_progress(c).is_some() {
            if !s.is_empty() {
                s.push_str(" · ");
            }
            s.push_str(&crate::i18n::interpolate(self.tr("Stopped at {pos} of {total}"), &[("pos", &fmt_clock(c.position_ms)), ("total", &fmt_clock(c.duration_ms))]));
        }
        s
    }

    /// The list the open title would show: every chapter the reader (or player) holds, in the
    /// title page's order. The page's own sort and its "unread only" choice apply when the page
    /// is this title's (the open one always stays in the list).
    pub fn jump_build(&self) -> Option<JumpList> {
        let (m, chs, cur, anime) = self.jump_source()?;
        let same = self.detail_manga.as_ref().is_some_and(|dm| dm.id == m.id);
        let (asc, unread_only) = if same { (self.detail_chapters_asc, self.detail_unread_only) } else { (false, false) };
        let mut rows: Vec<JumpRow> = chs
            .iter()
            .enumerate()
            .filter(|(i, c)| *i == cur || !unread_only || !c.read)
            .map(|(i, c)| JumpRow {
                idx: i,
                name: c.name.clone(),
                sub: self.jump_sub(c, anime),
                read: c.read,
                current: i == cur,
                downloaded: !c.downloaded_path.is_empty(),
                heading: false,
                lang: String::new(),
            })
            .collect();
        if asc {
            rows.reverse();
        }
        let n = rows.len();
        let unit = if anime { "episode" } else { "chapter" };
        let count = format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
        let current = rows.iter().position(|r| r.current);
        Some(JumpList { rows, title: if anime { "Episodes" } else { "Chapters" }, count, current, versions: false, subs: false, waiting: None, note: false })
    }

    /// The list now open, if one is.
    pub fn jump_rows(&self) -> Option<&JumpList> {
        self.jump_list.as_deref().filter(|_| self.jump_open)
    }

    /// The button the panel opens from.
    pub fn jump_anchor(&self) -> Rect {
        if self.over_page_pick() {
            return self.pick_anchor();
        }
        // The version list grows out of the settings button, where "Quality" lives.
        if self.versions_open() {
            return self.player_settings_rect();
        }
        if self.subtitles_open() {
            return if self.player_shows_subs_button() { self.player_subs_rect() } else { self.player_settings_rect() };
        }
        match self.screen {
            Screen::Player => self.player_list_rect(),
            _ => self.reader_list_button(),
        }
    }

    /// Opens the panel with the open chapter in view.
    pub fn open_jump_list(&mut self) {
        let Some(list) = self.jump_build() else { return };
        self.open_jump_with(list);
    }

    /// Opens the panel with the rows it is given (chapters, episodes or versions).
    pub(crate) fn open_jump_with(&mut self, list: JumpList) {
        self.jump_list = Some(Arc::new(list));
        self.jump_open = true;
        self.jump_vel = 0.0;
        self.jump_touch = None;
        self.jump_scroll = 0.0;
        self.jump_scroll = self.jump_scroll_for_current();
        // The bars stay while the list is open.
        let now = self.clock_ms;
        if let Some(p) = self.player.as_mut().filter(|_| self.screen == Screen::Player) {
            p.osd_visible = true;
            p.osd_until = now + 3_500;
        }
        if let Some(r) = self.reader.as_mut().filter(|_| self.screen == Screen::Reader) {
            r.hud_visible = true;
            r.hud_until = None;
        }
    }

    pub fn close_jump_list(&mut self) {
        // The pick over a page lives only as long as its panel.
        self.pre_pick = None;
        self.lang_pick = None;
        self.versions_show_all = false;
        self.pick_h = None;
        if !self.jump_open {
            return;
        }
        self.jump_open = false;
        self.jump_vel = 0.0;
        self.jump_touch = None;
    }

    /// The bar's shape the hung panel hangs under (the top capsule, as the Library's panel
    /// hangs under its button).
    fn jump_capsule(&self) -> Rect {
        match self.screen {
            _ if self.over_page_pick() => self.pick_capsule(),
            Screen::Player => self.player_top_capsule(),
            _ => self.reader_top_capsule(),
        }
    }

    /// The panel's places, or None when it is not open. The frame (heading, list, foot) is the
    /// shared list frame (`gp::list_frame`); this only decides where the panel stands.
    pub fn jump_layout(&self) -> Option<JumpLayout> {
        let list = self.jump_rows()?;
        let d = self.density;
        let row_h = gp::LIST_ROW_DP * d;
        // A wait is one row high: the indicator and its words stand in it.
        let body = list.rows.len().max(list.waiting.is_some() as usize) as f32 * row_h;
        // The pick's wait and its failure open at the height a long list takes (the rows then
        // arrive in place); a list that turns out shorter eases down to its own (`pick_h`).
        let body = if self.pick_waits() { 1.0e6 * d } else { body };
        let anchor = self.jump_anchor();
        let hung = self.desktop || self.is_unfolded_wide();
        let avail = (self.width - self.left_ins - self.right_ins).max(1.0);
        let (panel, sheet) = if hung {
            let side = gp::SIDE_DP * d;
            let w = (gp::LIST_W_DP * d).min((avail - 2.0 * side).max(1.0));
            let chrome = gp::list_chrome_dp(false) * d;
            let top = self.jump_capsule().y + self.jump_capsule().h + gp::HANG_GAP_DP * d;
            // Down to the window's foot with the same margin the other menus keep (it may
            // cover the bottom bar); a panel cut short by the screen keeps two rows.
            let stop = self.height - self.bot_ins - gp::HANG_EDGE_DP * d;
            let h = (chrome + body).min((stop - top).max(chrome + 2.0 * row_h));
            let full = (chrome + 1.0e6 * d).min((stop - top).max(chrome + 2.0 * row_h));
            let h = self.pick_h.map_or(h, |e| e.max(h).min(full));
            let min_x = self.left_ins + side;
            let max_x = (self.width - self.right_ins - w - side).max(min_x);
            let x = (anchor.x + anchor.w - w).clamp(min_x, max_x);
            (Rect::new(x, top, w, h), false)
        } else {
            let natural = gp::list_chrome_dp(true) * d + body;
            let max = self.height * JUMP_SHEET_MAX;
            let w = (avail - 2.0 * gp::SHEET_SIDE_DP * d).min(520.0 * d).max(1.0);
            let h = natural.min(max);
            let full = (gp::list_chrome_dp(true) * d + 1.0e6 * d).min(max);
            let h = self.pick_h.map_or(h, |e| e.max(h).min(full));
            let drag = self.sheet_drag_offset(self.jump_modal_kind());
            (Rect::new(self.left_ins + (avail - w) * 0.5, self.sheet_bottom() - h + drag, w, h), true)
        };
        let f = gp::list_frame(panel, sheet, d);
        Some(JumpLayout { panel, bar: f.bar, head: f.head, list: f.list, row_h, hung, anchor })
    }

    /// The room above the rows when they stand centred in the body (the pick's sentence and its
    /// Retry row in a panel as tall as a long list); nothing for every other list.
    pub fn jump_pad(&self) -> f32 {
        let (Some(l), Some(list)) = (self.jump_layout(), self.jump_rows()) else { return 0.0 };
        if !list.note {
            return 0.0;
        }
        ((l.list.h - list.rows.len() as f32 * l.row_h) * 0.5).max(0.0)
    }

    /// How far the rows may scroll.
    pub fn jump_max_scroll(&self) -> f32 {
        let (Some(l), Some(list)) = (self.jump_layout(), self.jump_rows()) else { return 0.0 };
        (list.rows.len() as f32 * l.row_h - l.list.h).max(0.0)
    }

    /// The scroll the list opens at: a whole number of rows, so the first row shown starts
    /// exactly at the list's top (no half-cut line at rest), with the open row as near the
    /// middle as that allows; the plain top or bottom of the list when the open row is near an end.
    fn jump_scroll_for_current(&self) -> f32 {
        let (Some(l), Some(list)) = (self.jump_layout(), self.jump_rows()) else { return 0.0 };
        let Some(i) = list.current else { return 0.0 };
        let target = i as f32 * l.row_h + l.row_h * 0.5 - l.list.h * 0.5;
        let last = (self.jump_max_scroll() / l.row_h).floor() * l.row_h;
        let snapped = ((target / l.row_h).round() * l.row_h).clamp(0.0, last);
        // The open row at the very end: the plain bottom of the list, so it is shown whole.
        if (i as f32 + 1.0) * l.row_h > snapped + l.list.h + 0.5 {
            return self.jump_max_scroll();
        }
        snapped
    }

    /// Row `i`'s rectangle at the scroll now (it may lie partly or wholly outside the list).
    pub fn jump_row_rect(&self, i: usize) -> Option<Rect> {
        let l = self.jump_layout()?;
        Some(Rect::new(l.panel.x, l.list.y + self.jump_pad() + i as f32 * l.row_h - self.jump_scroll, l.panel.w, l.row_h))
    }

    /// The rows that show (wholly or partly), by place in the list. Nothing else is drawn.
    pub fn jump_visible(&self) -> std::ops::Range<usize> {
        let (Some(l), Some(list)) = (self.jump_layout(), self.jump_rows()) else { return 0..0 };
        let first = (self.jump_scroll / l.row_h).floor().max(0.0) as usize;
        let last = (((self.jump_scroll + l.list.h) / l.row_h).ceil().max(0.0) as usize).min(list.rows.len());
        first.min(last)..last
    }

    fn jump_scroll_by(&mut self, dy: f32) {
        self.jump_scroll = (self.jump_scroll + dy).clamp(0.0, self.jump_max_scroll());
    }

    /// The mouse wheel while the panel is open: scrolls it. False when it is not open.
    pub fn jump_wheel(&mut self, dy: f32) -> bool {
        if !self.jump_open {
            return false;
        }
        self.jump_vel = 0.0;
        self.jump_scroll_by(-dy);
        true
    }

    /// A key while the panel is open: the arrows, Page and Home/End scroll it; Esc is back.
    pub fn jump_key(&mut self, key: ReaderKey) -> bool {
        if !self.jump_open {
            return false;
        }
        let page = self.jump_layout().map_or(0.0, |l| l.list.h * 0.85);
        let step = JUMP_WHEEL_DP * self.density;
        let max = self.jump_max_scroll();
        self.jump_vel = 0.0;
        match key {
            ReaderKey::Down | ReaderKey::Right => self.jump_scroll_by(step),
            ReaderKey::Up | ReaderKey::Left => self.jump_scroll_by(-step),
            ReaderKey::PageDown | ReaderKey::Space => self.jump_scroll_by(page),
            ReaderKey::PageUp => self.jump_scroll_by(-page),
            ReaderKey::Home => self.jump_scroll = 0.0,
            ReaderKey::End => self.jump_scroll = max,
        }
        true
    }

    /// One frame of the glide after a flick.
    pub(crate) fn step_jump(&mut self, dt: f32) {
        self.step_pick_height(dt);
        if !self.jump_open {
            self.jump_vel = 0.0;
            return;
        }
        if self.jump_vel.abs() > 14.0 && self.jump_touch.is_none() {
            self.jump_scroll_by(-self.jump_vel * dt);
            self.jump_vel = glide_step(self.jump_vel, dt, self.density);
            if self.jump_scroll <= 0.0 || self.jump_scroll >= self.jump_max_scroll() {
                self.jump_vel = 0.0;
            }
        } else if self.jump_touch.is_none() {
            self.jump_vel = 0.0;
        }
    }

    /// Every touch while the panel is open belongs to it: a drag scrolls the rows, a tap on a row
    /// opens it, a tap outside (or on the X) closes. Always true while it is open.
    pub(crate) fn jump_touch(&mut self, kind: i32, x: f32, y: f32, now_ms: u64, db: &MangaDb) -> bool {
        if !self.jump_open {
            return false;
        }
        let slop = 10.0 * self.density;
        match kind {
            0 => {
                let gliding = self.jump_vel.abs() > STOP_NOT_TAP * self.density;
                self.jump_vel = 0.0;
                self.sheet_drag_begin(x, y);
                self.jump_touch = Some(JumpTouch { x0: x, y0: y, last_y: y, last_ms: now_ms, stopped_glide: gliding, ..Default::default() });
            }
            1 => {
                let Some(mut t) = self.jump_touch else { return true };
                if (x - t.x0).hypot(y - t.y0) > slop {
                    t.moved = true;
                }
                if t.moved {
                    let dy = y - t.last_y;
                    let dt = (now_ms.saturating_sub(t.last_ms) as f32 / 1000.0).max(0.004);
                    t.vel = t.vel * 0.45 + (dy / dt) * 0.55;
                    if !self.sheet_drag_move(t.x0, t.y0, x, y, dy) {
                        self.jump_scroll_by(-dy);
                    }
                    self.last_frame = Instant::now();
                }
                t.last_y = y;
                t.last_ms = now_ms;
                self.jump_touch = Some(t);
            }
            2 => {
                let Some(t) = self.jump_touch.take() else { return true };
                if t.moved {
                    let rested = now_ms.saturating_sub(t.last_ms) > 100;
                    let vel = if rested { 0.0 } else { t.vel };
                    if self.sheet_drag_end(vel, db) {
                        self.last_frame = Instant::now();
                        return true;
                    }
                    self.jump_vel = if rested { 0.0 } else { fling_after(t.vel, 0.0, self.density) };
                } else {
                    if self.sheet_drag_end(0.0, db) {
                        self.last_frame = Instant::now();
                        return true;
                    }
                    if !t.stopped_glide {
                        self.jump_tap(x, y, now_ms, db);
                    }
                }
            }
            _ => {
                self.jump_touch = None;
                self.sheet_drag.active = false;
                self.sheet_drag.from_header = false;
            }
        }
        true
    }

    fn jump_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
        let Some(l) = self.jump_layout() else { return };
        if !l.panel.contains(x, y) || l.bar.is_some_and(|b| b.close.contains(x, y)) {
            self.dismiss_jump_list(db);
            return;
        }
        if !l.list.contains(x, y) {
            return;
        }
        let pos = ((y - l.list.y - self.jump_pad() + self.jump_scroll) / l.row_h).floor();
        if pos >= 0.0 {
            self.jump_pick(pos as usize, now_ms, db);
        }
    }

    /// A row was picked: the open one is saved as leaving it would save it, the panel closes,
    /// and that chapter (or episode) opens in place. Picking the open one only closes.
    pub fn jump_pick(&mut self, pos: usize, now_ms: u64, db: &MangaDb) {
        let Some(row) = self.jump_rows().and_then(|l| l.rows.get(pos)).cloned() else { return };
        if row.heading {
            return;
        }
        if self.lang_pick.is_some() {
            self.lang_pick_row(row.idx, db);
            return;
        }
        if row.idx == crate::ui::ui_tio_lang::SHOW_HIDDEN_IDX {
            self.show_hidden_versions();
            return;
        }
        if self.pre_pick.is_some() {
            self.pre_pick_row(row.idx, pos);
            return;
        }
        let (versions, subs) = (self.versions_open(), self.subtitles_open());
        self.close_jump_list();
        if versions {
            self.pick_version(row.idx);
            return;
        }
        if subs {
            self.pick_subtitle_row(row.idx);
            return;
        }
        if row.current {
            return;
        }
        match self.screen {
            Screen::Reader => {
                let Some(cur) = self.reader.as_ref().map(|r| r.chapter_idx) else { return };
                self.save_reader_progress(now_ms as i64, db);
                self.reader_switch_chapter_at(row.idx as isize - cur as isize, false, now_ms as i64, db);
            }
            Screen::Player => {
                if self.player.as_ref().is_some_and(|p| p.episode_idx != row.idx) {
                    self.player_progress(db, true);
                    let Some(p) = self.player.as_ref() else { return };
                    let (m, eps) = (p.manga.clone(), p.episodes.clone());
                    self.open_player(m, eps, row.idx);
                }
            }
            _ => {}
        }
    }

    /// The rows in view, for the mouse light.
    pub(crate) fn jump_spots(&self, out: &mut Vec<HoverSpot>) {
        let Some(l) = self.jump_layout() else { return };
        for i in self.jump_visible() {
            if let Some(r) = self.jump_row_rect(i) {
                let y0 = r.y.max(l.list.y);
                let y1 = (r.y + r.h).min(l.list.y + l.list.h);
                if y1 - y0 > 1.0 {
                    out.push(HoverSpot { rect: Rect::new(r.x, y0, r.w, y1 - y0), tip: "" });
                }
            }
        }
    }
}
