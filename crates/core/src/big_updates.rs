//! Big-screen mode: the Updates tab. New chapters and episodes of both sides in one list, by
//! day, newest first, one row for each title on each day. The normal Updates page shows one
//! side at a time and is not touched; this list is its own, filled from the saved library.
#![allow(dead_code)]

use super::big_parts::{list_geom, state_geom};
use super::*;

/// One row of the list: a title's new chapters (or episodes) on one day.
#[derive(Clone, Debug, PartialEq)]
pub struct BigUpdateRow {
    pub manga_id: i64,
    /// 0 manga, 1 anime.
    pub kind: i32,
    pub title: String,
    /// "Chapter 48 · 2 hours ago", "Chapters 33 and 34 · yesterday", "5 new chapters · ...".
    pub sub: String,
    /// At least one of its chapters is unread.
    pub new: bool,
    /// The earliest unread chapter, which A opens; 0 when all are read (A opens the title).
    pub open_chapter: i64,
    pub cover_key: String,
    pub thumbnail_url: String,
    pub source_id: i64,
}

#[derive(Clone, Debug, Default)]
pub struct UpdatesState {
    pub rows: Vec<BigUpdateRow>,
    /// The day headings in order, each with how many rows sit under it.
    pub groups: Vec<(String, usize)>,
    /// What the normal list looked like when this one was built, so a finished check or a
    /// read mark is noticed at the next button.
    stamp: u64,
    /// A row was opened: the read marks may have changed by the time the person is back.
    dirty: bool,
}

/// The row heading and row places of the list, before scrolling.
pub struct UpdatesLayout {
    /// Each day heading: its index in `groups` and where it sits now.
    pub labels: Vec<(usize, Rect)>,
    /// Each row: its index in `rows`, its target id and where it sits now.
    pub rows: Vec<(usize, u64, Rect)>,
    /// Where the last row's room ends.
    pub end: f32,
}

/// The id of a row's target: named by the title and the day's heading (not the heading's
/// place), so it stays the same when a new day heading or other rows come in above it.
fn row_id(row: &BigUpdateRow, day: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (row.manga_id, day).hash(&mut h);
    // Kept clear of the empty page's button (1 << 40).
    (1 << 41) | (h.finish() & ((1 << 41) - 1))
}

/// Id of the one button an empty page shows.
pub const BUTTON_ID: u64 = 1 << 40;

/// "Chapter 33" and "Chapter 34" read as "Chapters 33 and 34"; names that do not follow that
/// shape are joined as they are.
fn two_words(older: &str, newer: &str) -> String {
    for (one, many) in [("Chapter ", "Chapters "), ("Episode ", "Episodes ")] {
        if let (Some(a), Some(b)) = (older.strip_prefix(one), newer.strip_prefix(one)) {
            return format!("{many}{a} and {b}");
        }
    }
    format!("{older} and {newer}")
}

fn row_of(group: &[(i32, UpdateEntry)], now: i64) -> BigUpdateRow {
    let (kind, newest) = &group[0];
    let ago = ago_words(now - newest.date_fetch_ms);
    let sub = match group.len() {
        1 => format!("{} · {ago}", newest.chapter_name),
        2 => format!("{} · {ago}", two_words(&group[1].1.chapter_name, &newest.chapter_name)),
        n => format!("{n} new {} · {ago}", if *kind == 1 { "episodes" } else { "chapters" }),
    };
    let open_chapter = group.iter().rev().find(|(_, u)| !u.read).map_or(0, |(_, u)| u.chapter_id);
    let key = MangaItem { source_id: newest.source_id, url: newest.manga_url.clone(), ..Default::default() }.cover_key();
    BigUpdateRow {
        manga_id: newest.manga_id,
        kind: *kind,
        title: newest.manga_title.clone(),
        sub,
        new: open_chapter != 0,
        open_chapter,
        cover_key: key,
        thumbnail_url: newest.thumbnail_url.clone(),
        source_id: newest.source_id,
    }
}

impl AppState {
    /// A cheap fingerprint of the normal Updates list (this side's), to notice it changing.
    fn bs_updates_stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.updates.len().hash(&mut h);
        for u in &self.updates {
            (u.chapter_id, u.read).hash(&mut h);
        }
        self.lib_sync.is_some().hash(&mut h);
        h.finish()
    }

    /// Builds the list from the saved library: both sides' 120 newest, newest first, grouped
    /// by day, one row for each title on each day.
    fn bs_updates_build(&mut self, db: &MangaDb) {
        let now = self.clock_ms as i64;
        let mut all: Vec<(i32, UpdateEntry)> = Vec::new();
        for kind in [0, 1] {
            all.extend(db.list_updates(120, kind).unwrap_or_default().into_iter().map(|u| (kind, u)));
        }
        all.sort_by(|a, b| b.1.date_fetch_ms.cmp(&a.1.date_fetch_ms));
        let mut last_day = None;
        let mut days: Vec<(String, Vec<Vec<(i32, UpdateEntry)>>)> = Vec::new();
        for (kind, u) in all {
            let day = (u.date_fetch_ms + self.tz_offset_ms).div_euclid(86_400_000);
            if last_day != Some(day) {
                last_day = Some(day);
                days.push((self.day_heading(u.date_fetch_ms, now), Vec::new()));
            }
            let groups = &mut days.last_mut().unwrap().1;
            match groups.iter_mut().find(|g| g[0].1.manga_id == u.manga_id) {
                Some(g) => g.push((kind, u)),
                None => groups.push(vec![(kind, u)]),
            }
        }
        let mut st = UpdatesState { stamp: self.bs_updates_stamp(), ..Default::default() };
        for (label, groups) in &days {
            st.groups.push((label.clone(), groups.len()));
            st.rows.extend(groups.iter().map(|g| row_of(g, now)));
        }
        self.big.updates = st;
    }

    /// Reloads the list when the Updates tab is landed on.
    pub(crate) fn bs_updates_reload(&mut self, db: &MangaDb) {
        self.bs_updates_build(db);
    }

    /// Where the headings and rows sit now (scrolled), and where the list ends before scrolling.
    pub fn bs_updates_layout(&self) -> UpdatesLayout {
        let l = list_geom(self.window_w(), self.height);
        let mut y = l.top;
        let (mut labels, mut rows) = (Vec::new(), Vec::new());
        let mut at = 0;
        for (day, (heading, n)) in self.big.updates.groups.iter().enumerate() {
            labels.push((day, Rect::new(l.left, y - self.big.scroll, l.width, l.section_h)));
            y += l.section_h;
            for _ in 0..*n {
                rows.push((at, row_id(&self.big.updates.rows[at], heading), Rect::new(l.left, y - self.big.scroll, l.width, l.row_h)));
                at += 1;
                y += l.row_h + l.row_gap;
            }
        }
        UpdatesLayout { labels, rows, end: y }
    }

    /// The room an empty, loading or failed block is centred in: the content between the
    /// page's side margins.
    pub fn bs_state_area(&self) -> Rect {
        let (c, m) = (self.big_content_rect(), list_geom(self.window_w(), self.height).left);
        Rect::new(c.x + m, c.y, c.w - 2.0 * m, c.h)
    }

    /// The button an empty page shows, where it is drawn.
    pub fn bs_state_button(&self) -> Rect {
        state_geom(self.bs_state_area(), self.height, true).button
    }

    pub(crate) fn bs_updates_targets(&self) -> Vec<Target> {
        if self.big.updates.rows.is_empty() {
            return vec![Target { id: BUTTON_ID, rect: self.bs_state_button() }];
        }
        let area = self.big_content_rect();
        let lay = self.bs_updates_layout();
        lay.rows
            .iter()
            .filter(|(_, _, r)| r.y + r.h > area.y && r.y < area.y + area.h)
            .map(|(_, id, r)| Target { id: *id, rect: *r })
            .collect()
    }

    /// The row the highlight is on.
    fn bs_updates_focused(&mut self) -> Option<usize> {
        let t = self.big_focus_target()?;
        self.bs_updates_layout().rows.iter().find(|(_, id, _)| *id == t.id).map(|(i, _, _)| *i)
    }

    /// X: asks every title of this side for new chapters.
    fn bs_updates_check(&mut self) {
        let n = self.queue_library_sync();
        let mut msg = self.library_sync_message(n);
        // The list shows both sides, but a check runs for one: say where the other is checked.
        if n > 0 {
            let other = if self.kind() == 1 { "Manga" } else { "Anime" };
            msg.push_str(&format!(". {other} is checked from the {other} tab"));
        }
        self.toast(msg);
    }

    /// Opens a row: its earliest unread chapter, or the title when everything is read.
    fn bs_updates_open(&mut self, i: usize, db: &MangaDb) {
        let opener = self.big_focus_target().map(|t| (t.id, t.rect));
        self.bs_updates_open_row(i, db);
        // An add-on episode opens the big version list over this page.
        self.bs_pick_opened(opener);
    }

    fn bs_updates_open_row(&mut self, i: usize, db: &MangaDb) {
        let Some(row) = self.big.updates.rows.get(i).cloned() else { return };
        let Ok(Some(m)) = db.get_manga_by_id(row.manga_id) else { return };
        self.big.updates.dirty = true;
        if row.open_chapter != 0 {
            let chapters = db.list_chapters(m.id).unwrap_or_default();
            if let Some(ci) = chapters.iter().position(|c| c.id == row.open_chapter) {
                self.open_reader(m, chapters, ci);
                return;
            }
        }
        self.open_manga_detail(m, db);
    }

    pub(crate) fn bs_updates_press(&mut self, b: PadButton, _now_ms: u64, db: &MangaDb) -> bool {
        // A finished check or a read mark since the list was built: show it before acting.
        if self.big.updates.dirty || self.big.updates.stamp != self.bs_updates_stamp() {
            self.bs_updates_build(db);
        }
        let empty = self.big.updates.rows.is_empty();
        match b {
            PadButton::X => {
                self.bs_updates_check();
                true
            }
            PadButton::A if empty => {
                self.bs_updates_check();
                true
            }
            PadButton::A => {
                if let Some(i) = self.bs_updates_focused() {
                    self.bs_updates_open(i, db);
                }
                true
            }
            PadButton::Y if !empty => {
                if let Some(i) = self.bs_updates_focused() {
                    if let Ok(Some(m)) = db.get_manga_by_id(self.big.updates.rows[i].manga_id) {
                        self.big_open_options(OptionsFor::Title(m));
                    }
                }
                true
            }
            _ => false,
        }
    }

    pub(crate) fn bs_updates_hints(&self) -> Vec<(PadButton, &'static str)> {
        if self.big.updates.rows.is_empty() {
            return vec![(PadButton::A, self.tr("Check")), (PadButton::B, self.tr("Back")), (PadButton::X, self.tr("Check for updates")), (PadButton::Menu, self.tr("Menu"))];
        }
        vec![
            (PadButton::A, self.tr("Open")),
            (PadButton::B, self.tr("Back")),
            (PadButton::X, self.tr("Check for updates")),
            (PadButton::Y, self.tr("Options")),
            (PadButton::Menu, self.tr("Menu")),
        ]
    }

    pub(crate) fn bs_updates_scroll_room(&self) -> ScrollRoom {
        let area = self.big_content_rect();
        // `end` is where the rows end at scroll 0 (the layout above is scrolled, so add it back).
        let end = self.bs_updates_layout().end;
        ScrollRoom { max: (end - (area.y + area.h)).max(0.0), area }
    }
}

/// Made-up titles with chapters at set times, for the samples and the tests: each entry is
/// (kind, title, chapters as (name, hours ago, read), newest first).
#[cfg(any(test, feature = "samples"))]
pub(crate) type SeedTitle<'a> = (i32, &'a str, &'a [(&'a str, i64, bool)]);

/// Saves the titles in the library with their chapters fetched at the given times.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn seed_updates(db: &MangaDb, now_ms: i64, titles: &[SeedTitle]) {
    const HOUR: i64 = 3_600_000;
    for (n, (kind, title, chapters)) in titles.iter().enumerate() {
        let m = db
            .upsert_manga(&MangaItem { source_id: 5 + *kind as i64, url: format!("/{title}"), title: title.to_string(), in_library: true, kind: *kind, ..Default::default() })
            .unwrap();
        // Chapters fetched at the same time go in together, newest first, so they keep their order.
        let mut times: Vec<i64> = chapters.iter().map(|c| c.1).collect();
        times.dedup();
        for t in times {
            let batch: Vec<ChapterItem> = chapters
                .iter()
                .filter(|c| c.1 == t)
                .map(|(name, _, _)| ChapterItem {
                    url: format!("/{title}/{name}"),
                    name: name.to_string(),
                    chapter_number: name.rsplit(' ').next().and_then(|d| d.parse::<f32>().ok()).unwrap_or(0.0),
                    ..Default::default()
                })
                .collect();
            db.sync_chapters(m.id, &batch, now_ms - t * HOUR).unwrap();
        }
        let saved = db.list_chapters(m.id).unwrap();
        for (name, _, read) in chapters.iter() {
            if let Some(c) = saved.iter().find(|c| c.name == *name) {
                if *read {
                    db.set_chapter_read(c.id, true).unwrap();
                }
            }
        }
        let _ = n;
    }
}

/// The ordinary Updates list: today, yesterday and a few days back, both sides, with a title
/// that has two new chapters, one very long Japanese title and one very long Latin one.
#[cfg(any(test, feature = "samples"))]
pub(crate) const SAMPLE_TITLES: &[SeedTitle<'static>] = &[
    (0, "Title one", &[("Chapter 48", 2, false)]),
    (1, "A longer placeholder title", &[("Episode 8", 3, false)]),
    (0, "Title three", &[("Chapter 120", 5, false)]),
    (1, "Placeholder eight", &[("Episode 12 (final)", 7, true)]),
    (0, "Title six", &[("Chapter 9", 30, true)]),
    (0, "Another long placeholder name", &[("Chapter 34", 31, false), ("Chapter 33", 31, false)]),
    (1, "Title nine", &[("Episode 3", 32, true)]),
    (0, "とても長い日本語のタイトルがここに入りますとても長い日本語のタイトルがここに入りますとても長い日本語のタイトルがここに入ります", &[("Chapter 5", 76, false)]),
    (1, "An extremely long placeholder title that keeps going well past the end of its row to check the cut", &[("Episode 21", 77, false)]),
    (0, "Title twelve", &[("Chapter 3", 78, true), ("Chapter 2", 79, true), ("Chapter 1", 80, true)]),
];

/// The state for one of this page's samples.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn updates_sample(kind: super::big_samples::BigKind, s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    use super::big_samples::BigKind;
    if !matches!(kind, BigKind::Updates | BigKind::UpdatesEmpty) {
        return None;
    }
    let (db, mut st) = super::modal_samples::base(s);
    if kind == BigKind::Updates {
        seed_updates(&db, st.clock_ms as i64, SAMPLE_TITLES);
    }
    st.screen = Screen::Main(MainTab::Updates);
    st.bs_updates_reload(&db);
    Some((db, st))
}
