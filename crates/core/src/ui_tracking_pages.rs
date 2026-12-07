//! The Sync log and the Link library: two pages under Settings > Tracking. Both are lists of
//! rows built once (when the page opens and when the worker says something changed) and kept,
//! so a page with hundreds of rows draws nothing new while it rests. Nothing here is reachable
//! while no tracker is signed in.

use super::glass_parts as gp;
use super::*;
use super::ui_bulk_migrate::title_match;
use holo_track::store::{self, LogResult, LogRow, QueueItem};
use holo_track::{trackers, Event, Found, Job, Media};
use std::rc::Rc;

/// What a tap on a row of a page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PageAct {
    #[default]
    None,
    RetryNow,
    /// Asks about dropping an update that is stuck.
    Drop(i64),
    /// Flips the site the library is checked on.
    Site,
    /// Flips between manga and anime.
    Titles,
    /// Starts the check.
    Find,
    /// Stops the check and starts over.
    Cancel,
    /// Links every ticked row.
    Link,
    /// A row of the review list, by place in the library's rows.
    Review(usize),
}

/// One row of a page. `name` then `keep` make the first line; `keep` is never cut, the name is
/// what gives way when the line is too long.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PageRow {
    pub name: String,
    pub keep: String,
    /// The list site, for the line read whole (the screen shows it on the second line).
    pub lead: String,
    pub sub: String,
    /// The end of `sub` that is never cut (a match's percent).
    pub sub_keep: String,
    pub error: bool,
    /// The row's one action, in the accent colour.
    pub accent: bool,
    /// An action that is not available now, or a line of nothing.
    pub dim: bool,
    /// A tick at the row's end: Some(ticked).
    pub tick: Option<bool>,
    pub act: PageAct,
}

impl PageRow {
    fn line(name: impl Into<String>, sub: impl Into<String>, act: PageAct) -> PageRow {
        PageRow { name: name.into(), sub: sub.into(), act, ..Default::default() }
    }
    fn button(name: impl Into<String>, sub: impl Into<String>, act: PageAct) -> PageRow {
        PageRow { accent: true, ..PageRow::line(name, sub, act) }
    }
    fn state(name: impl Into<String>, error: bool) -> PageRow {
        PageRow { error, ..PageRow::line(name, "", PageAct::None) }
    }

    /// The first line as one piece of words.
    pub fn text(&self) -> String {
        if self.lead.is_empty() { format!("{}{}", self.name, self.keep) } else { format!("{} \u{b7} {}{}", self.lead, self.name, self.keep) }
    }
}

/// What the Sync log reads: the waiting list and the log, as the database last held them.
#[derive(Default)]
pub struct LogSource {
    pub items: Vec<QueueItem>,
    pub rows: Vec<LogRow>,
}

/// One library title and the best match the site gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryMatch {
    pub manga_id: i64,
    pub title: String,
    pub results: Vec<Found>,
    pub pick: Option<usize>,
    pub ticked: bool,
    pub score: f32,
}

/// The Link library page: the choice of site and kind, the check, the review list.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkLibrary {
    pub tracker: i32,
    pub media: Media,
    /// The titles the check would look at: open, unlinked, of this kind.
    pub candidates: Vec<(i64, String)>,
    pub rows: Vec<LibraryMatch>,
    pub started: bool,
    pub searching: bool,
    /// How many titles the check began with, and how many it has answered.
    pub total: usize,
    pub checked: usize,
    pub stopped: Option<String>,
    /// Links asked for, answered, and refused.
    pub link_total: usize,
    pub linked: usize,
    pub link_failed: usize,
    pending: Vec<i64>,
}

fn name_of(id: i32) -> &'static str {
    trackers::tracker(id).map_or("", |t| t.name)
}

fn result_word(r: LogResult) -> &'static str {
    match r {
        LogResult::Sent => "sent",
        LogResult::Waiting => "waiting",
        LogResult::Skipped => "skipped",
        LogResult::Failed => "failed",
        LogResult::Stuck => "stuck",
    }
}

/// The worker's long reason, as a line this narrow can hold whole.
fn short_reason(why: &str) -> &str {
    if why == "no connection or the site had a problem" { "site not reachable" } else { why }
}

/// "in 5 min", "in 2 h": when an update tries again.
fn in_words(ms: i64) -> String {
    let m = (ms.max(0) + 59_999) / 60_000;
    match m {
        0 | 1 => "in 1 min".into(),
        2..=59 => format!("in {m} min"),
        _ => format!("in {} h", (m + 30) / 60),
    }
}

impl AppState {
    // ---- opening ----

    /// Opens the Sync log. Only while a tracker is signed in.
    pub fn open_tracking_log(&mut self, db: &MangaDb) {
        if !self.tracking_on() {
            return;
        }
        self.refresh_tracking_log(db);
        self.push_screen(Screen::TrackingLog);
    }

    /// Opens the Link library at its choosing step. Only while a tracker is signed in.
    pub fn open_tracking_link_library(&mut self, db: &MangaDb) {
        if !self.tracking_on() {
            return;
        }
        let Some(tracker) = self.library_trackers().first().copied() else { return };
        self.tracking.library = Some(self.fresh_library(tracker, Media::Manga, db));
        self.tracking_page_dirty();
        self.push_screen(Screen::TrackingLinkLibrary);
    }

    /// The signed-in sites that can be checked.
    fn library_trackers(&self) -> Vec<i32> {
        trackers::known().iter().copied().filter(|t| self.tracking.accounts.iter().any(|a| a.tracker == *t && !a.expired)).collect()
    }

    fn fresh_library(&self, tracker: i32, media: Media, db: &MangaDb) -> LinkLibrary {
        let kind = if media == Media::Anime { 1 } else { 0 };
        let candidates = db
            .list_library(None, "", kind)
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.in_library && !m.is_private && m.kind == kind)
            .filter(|m| store::get_link(db.conn(), m.id, tracker).ok().flatten().is_none())
            .map(|m| (m.id, m.title))
            .collect();
        LinkLibrary {
            tracker,
            media,
            candidates,
            rows: Vec::new(),
            started: false,
            searching: false,
            total: 0,
            checked: 0,
            stopped: None,
            link_total: 0,
            linked: 0,
            link_failed: 0,
            pending: Vec::new(),
        }
    }

    // ---- the rows ----

    fn tracking_page_dirty(&self) {
        self.tracking.page.borrow_mut().take();
    }

    /// The open page's rows, built when something they say changed and kept.
    pub fn tracking_page_rows(&self) -> Rc<Vec<PageRow>> {
        if let Some(rows) = self.tracking.page.borrow().as_ref() {
            return rows.clone();
        }
        self.tracking.rows_built.set(self.tracking.rows_built.get() + 1);
        let rows = Rc::new(match self.screen {
            Screen::TrackingLog => self.build_log_rows(),
            Screen::TrackingLinkLibrary => self.build_library_rows(),
            _ => Vec::new(),
        });
        *self.tracking.page.borrow_mut() = Some(rows.clone());
        rows
    }

    /// The log rows as the plan names them.
    pub fn tracking_log_rows(&self) -> Rc<Vec<PageRow>> {
        self.tracking_page_rows()
    }

    fn stamp(&self, ms: i64) -> String {
        let now = self.tracking_now();
        let clock = clock_hms(ms, self.tz_offset_ms);
        format!("{} {}", day_label(ms, now, self.tz_offset_ms), &clock[..5])
    }

    /// Reads the waiting list and the log again, and the page shows them.
    pub(crate) fn refresh_tracking_log(&mut self, db: &MangaDb) {
        self.tracking.log_src = LogSource { items: store::queue_items(db.conn()).unwrap_or_default(), rows: store::log_rows(db.conn(), holo_track::queue::LOG_KEEP).unwrap_or_default() };
        self.tracking_page_dirty();
    }

    fn build_log_rows(&self) -> Vec<PageRow> {
        let src = &self.tracking.log_src;
        let now = self.tracking_now();
        let mut rows = Vec::new();
        if !src.items.is_empty() {
            rows.push(PageRow::button("Retry now", format!("{} waiting", src.items.len()), PageAct::RetryNow));
        }
        let mut items: Vec<&QueueItem> = src.items.iter().collect();
        items.sort_by_key(|i| (i.stuck, i.next_ms));
        for it in items {
            let w = &it.wish;
            let what = holo_track::worker::describe(w);
            let word = if it.stuck { "stuck" } else { "waiting" };
            let lead = name_of(w.tracker);
            let sub = if it.stuck { format!("{lead} \u{b7} stuck for 14 days") } else { format!("{lead} \u{b7} next try {}", in_words(it.next_ms - now)) };
            rows.push(PageRow {
                lead: lead.to_string(),
                name: w.title.clone(),
                keep: format!(" \u{b7} {what} \u{b7} {word}"),
                sub,
                error: it.stuck,
                act: if it.stuck { PageAct::Drop(it.id) } else { PageAct::None },
                ..Default::default()
            });
        }
        for r in &src.rows {
            let mut sub = format!("{} \u{b7} {}", name_of(r.tracker), self.stamp(r.at_ms));
            if r.result != LogResult::Sent && !r.why.is_empty() {
                sub.push_str(" \u{b7} ");
                sub.push_str(short_reason(&r.why));
            }
            rows.push(PageRow {
                lead: name_of(r.tracker).to_string(),
                name: r.title.clone(),
                keep: format!(" \u{b7} {} \u{b7} {}", r.what, result_word(r.result)),
                sub,
                error: matches!(r.result, LogResult::Failed | LogResult::Stuck),
                ..Default::default()
            });
        }
        if rows.is_empty() {
            rows.push(PageRow { dim: true, ..PageRow::line("Nothing sent yet", "", PageAct::None) });
        }
        rows
    }

    fn build_library_rows(&self) -> Vec<PageRow> {
        let Some(l) = self.tracking.library.as_ref() else { return Vec::new() };
        let mut rows = Vec::new();
        if !l.started {
            rows.push(PageRow::line("Site", name_of(l.tracker), PageAct::Site));
            rows.push(PageRow::line("Titles", if l.media == Media::Anime { "Anime" } else { "Manga" }, PageAct::Titles));
            let n = l.candidates.len();
            rows.push(if n == 0 {
                PageRow { dim: true, ..PageRow::line("Find matches", "No titles", PageAct::None) }
            } else {
                PageRow::button("Find matches", format!("{n} title{}", if n == 1 { "" } else { "s" }), PageAct::Find)
            });
            if l.linked > 0 || l.link_failed > 0 {
                rows.insert(0, self.link_state_row(l));
            }
            return rows;
        }
        if l.link_total > 0 {
            rows.push(self.link_state_row(l));
        }
        rows.push(match &l.stopped {
            Some(why) => PageRow::state(format!("Stopped: {why}"), true),
            None => PageRow::state(format!("Checked {} of {}", l.checked, l.total), false),
        });
        if l.searching {
            rows.push(PageRow::button("Cancel", "", PageAct::Cancel));
        } else {
            rows.push(PageRow::button("Start over", "", PageAct::Cancel));
        }
        let n = l.rows.iter().filter(|r| r.ticked).count();
        rows.push(if n == 0 { PageRow { dim: true, ..PageRow::line("Link 0", "", PageAct::None) } } else { PageRow::button(format!("Link {n}"), "", PageAct::Link) });
        for (i, r) in l.rows.iter().enumerate() {
            let (sub, sub_keep) = match r.pick.and_then(|k| r.results.get(k)) {
                Some(f) => {
                    let pct = format!(" ({}%)", (r.score * 100.0).round() as i32);
                    (format!("Match: {}{pct}", f.title), pct)
                }
                None => ("No match found".to_string(), String::new()),
            };
            rows.push(PageRow { name: r.title.clone(), sub, sub_keep, tick: Some(r.ticked), act: PageAct::Review(i), ..Default::default() });
        }
        rows
    }

    fn link_state_row(&self, l: &LinkLibrary) -> PageRow {
        if l.link_failed > 0 && l.linking_done() {
            return PageRow::state(format!("{} could not be linked", l.link_failed), true);
        }
        if l.linking_done() {
            return PageRow::state(format!("Linked {}", l.linked), false);
        }
        PageRow::state(format!("Linking {} of {}", l.linked + l.link_failed, l.link_total), false)
    }

    // ---- where they stand ----

    fn tracking_page_row_h(&self) -> f32 {
        gp::LIST_ROW_DP * self.density
    }

    /// Row `i` of the open page, in screen pixels.
    pub fn tracking_page_row_rect(&self, i: usize) -> Option<Rect> {
        if i >= self.tracking_page_rows().len() {
            return None;
        }
        let h = self.tracking_page_row_h();
        Some(Rect::new(0.0, self.header_bottom() - self.scroll_y + i as f32 * h, self.width, h))
    }

    /// How far the open page scrolls.
    pub fn tracking_page_max_scroll(&self) -> f32 {
        let view = (self.height - self.bot_ins - self.header_bottom()).max(1.0);
        (self.tracking_page_rows().len() as f32 * self.tracking_page_row_h() + 16.0 * self.density - view).max(0.0)
    }

    /// The width, at the end of a review row, where a touch ticks it instead of opening it.
    pub fn tracking_tick_zone(&self) -> f32 {
        64.0 * self.density
    }

    /// The header's words for the open page.
    pub fn tracking_page_title(&self) -> &'static str {
        if self.screen == Screen::TrackingLog { "Sync log" } else { "Link library" }
    }

    // ---- taps ----

    pub(crate) fn handle_tracking_page_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        self.tracking_page_tap(x, y, db);
    }

    /// A tap on the open page's rows.
    pub fn tracking_page_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if y < self.header_bottom() {
            return;
        }
        let h = self.tracking_page_row_h();
        let i = ((y - self.header_bottom() + self.scroll_y) / h).floor();
        if i < 0.0 {
            return;
        }
        let i = i as usize;
        let rows = self.tracking_page_rows();
        let Some(row) = rows.get(i) else { return };
        match row.act {
            PageAct::None => {}
            PageAct::RetryNow => self.cmds.push(AppCmd::Tracking(Job::RetryNow)),
            PageAct::Drop(id) => self.tracking.question = Some(TrackingQuestion::Drop { id }),
            PageAct::Site => self.library_flip_site(db),
            PageAct::Titles => self.library_flip_titles(db),
            PageAct::Find => self.library_start(),
            PageAct::Cancel => self.library_reset(db),
            PageAct::Link => self.library_link(),
            PageAct::Review(k) => {
                if x >= self.width - self.tracking_tick_zone() {
                    self.library_toggle(k);
                } else {
                    self.library_choose(k, db);
                }
            }
        }
    }

    // ---- the Link library ----

    fn library_flip_site(&mut self, db: &MangaDb) {
        let sites = self.library_trackers();
        let Some(l) = self.tracking.library.as_ref().filter(|l| !l.started) else { return };
        let at = sites.iter().position(|t| *t == l.tracker).unwrap_or(0);
        let next = sites[(at + 1) % sites.len().max(1)];
        let media = if trackers::tracker(next).is_some_and(|t| t.media.contains(&l.media)) { l.media } else { Media::Manga };
        self.tracking.library = Some(self.fresh_library(next, media, db));
        self.tracking_page_dirty();
    }

    fn library_flip_titles(&mut self, db: &MangaDb) {
        let Some(l) = self.tracking.library.as_ref().filter(|l| !l.started) else { return };
        let media = if l.media == Media::Manga { Media::Anime } else { Media::Manga };
        if !trackers::tracker(l.tracker).is_some_and(|t| t.media.contains(&media)) {
            return;
        }
        self.tracking.library = Some(self.fresh_library(l.tracker, media, db));
        self.tracking_page_dirty();
    }

    fn library_start(&mut self) {
        let Some(l) = self.tracking.library.as_mut().filter(|l| !l.started && !l.candidates.is_empty()) else { return };
        l.started = true;
        l.searching = true;
        l.total = l.candidates.len();
        l.checked = 0;
        l.stopped = None;
        let job = Job::MatchLibrary { tracker: l.tracker, media: l.media, titles: l.candidates.clone() };
        self.cmds.push(AppCmd::Tracking(job));
        self.tracking_page_dirty();
    }

    /// Stops the check and goes back to choosing. Nothing is linked by this.
    fn library_reset(&mut self, db: &MangaDb) {
        let Some(l) = self.tracking.library.as_ref() else { return };
        let (tracker, media) = (l.tracker, l.media);
        self.cmds.push(AppCmd::Tracking(Job::MatchLibrary { tracker, media, titles: Vec::new() }));
        self.tracking.library = Some(self.fresh_library(tracker, media, db));
        self.tracking_page_dirty();
    }

    /// Leaving the page: the rest of the check is stopped (what is linked stays).
    pub(crate) fn tracking_library_left(&mut self) {
        if let Some(l) = self.tracking.library.take() {
            if l.searching {
                self.cmds.push(AppCmd::Tracking(Job::MatchLibrary { tracker: l.tracker, media: l.media, titles: Vec::new() }));
            }
        }
        self.tracking.search = None;
        self.tracking_page_dirty();
    }

    fn library_toggle(&mut self, k: usize) {
        let Some(r) = self.tracking.library.as_mut().and_then(|l| l.rows.get_mut(k)) else { return };
        if r.pick.is_none() {
            return;
        }
        r.ticked = !r.ticked;
        self.tracking_page_dirty();
    }

    /// One Look per ticked row: each link then goes the way a single title's does.
    fn library_link(&mut self) {
        let Some(l) = self.tracking.library.as_mut() else { return };
        let (tracker, media) = (l.tracker, l.media);
        let mut jobs = Vec::new();
        let mut keep = Vec::new();
        for r in std::mem::take(&mut l.rows) {
            match r.pick.and_then(|k| r.results.get(k)).cloned().filter(|_| r.ticked) {
                Some(found) => {
                    l.pending.push(r.manga_id);
                    jobs.push(Job::Look { manga_id: r.manga_id, tracker, media, found });
                }
                None => keep.push(r),
            }
        }
        l.rows = keep;
        if jobs.is_empty() {
            return;
        }
        if l.linking_done() {
            l.link_total = 0;
            l.linked = 0;
            l.link_failed = 0;
        }
        l.link_total += jobs.len();
        self.cmds.extend(jobs.into_iter().map(AppCmd::Tracking));
        self.tracking_page_dirty();
    }

    /// Opens the search for row `k`, to pick another result for it.
    fn library_choose(&mut self, k: usize, _db: &MangaDb) {
        let Some((tracker, media, id, title)) = self.tracking.library.as_ref().and_then(|l| l.rows.get(k).map(|r| (l.tracker, l.media, r.manga_id, r.title.clone()))) else { return };
        self.open_tracking_search_for(tracker, media, id, title, true);
    }

    /// A result was picked for a library row: it takes the row's place as its match, ticked.
    pub(crate) fn library_take_pick(&mut self, manga_id: i64, found: Found) {
        let Some(r) = self.tracking.library.as_mut().and_then(|l| l.rows.iter_mut().find(|r| r.manga_id == manga_id)) else { return };
        r.score = title_match(&r.title, &found.title);
        r.results.push(found);
        r.pick = Some(r.results.len() - 1);
        r.ticked = true;
        self.tracking.search = None;
        self.tracking_page_dirty();
    }

    // ---- the worker's news ----

    /// The check answered for one title.
    pub(crate) fn on_tracking_matched(&mut self, manga_id: i64, results: Vec<Found>) {
        let Some(l) = self.tracking.library.as_mut().filter(|l| l.searching) else { return };
        let Some(title) = l.candidates.iter().find(|(id, _)| *id == manga_id).map(|(_, t)| t.clone()) else { return };
        l.checked += 1;
        let best = results.iter().enumerate().map(|(i, f)| (i, title_match(&title, &f.title))).max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let (pick, score) = match best {
            Some((i, s)) => (Some(i), s),
            None => (None, 0.0),
        };
        l.rows.push(LibraryMatch { manga_id, title, results, pick, ticked: score >= 1.0, score });
        self.tracking_page_dirty();
    }

    pub(crate) fn on_tracking_match_done(&mut self) {
        if let Some(l) = self.tracking.library.as_mut() {
            l.searching = false;
        }
        self.tracking_page_dirty();
    }

    pub(crate) fn on_tracking_match_failed(&mut self, why: String) {
        if let Some(l) = self.tracking.library.as_mut().filter(|l| l.started) {
            l.searching = false;
            l.stopped = Some(why.trim_end_matches('.').to_string());
        }
        self.tracking_page_dirty();
    }

    /// A link asked for by the page was made (or could not be).
    pub(crate) fn on_tracking_library_linked(&mut self, manga_id: i64, ok: bool) {
        let Some(l) = self.tracking.library.as_mut() else { return };
        let Some(at) = l.pending.iter().position(|id| *id == manga_id) else { return };
        l.pending.remove(at);
        if ok {
            l.linked += 1;
        } else {
            l.link_failed += 1;
        }
        self.tracking_page_dirty();
    }

    /// News that changes what an open page shows.
    pub(crate) fn tracking_page_event(&mut self, ev: &Event, db: &MangaDb) {
        match ev {
            Event::Changed { .. } | Event::SignedIn { .. } if self.screen == Screen::TrackingLog => self.refresh_tracking_log(db),
            Event::Waiting { .. } if self.screen == Screen::TrackingLog => self.refresh_tracking_log(db),
            Event::Matched { manga_id, results } => self.on_tracking_matched(*manga_id, results.clone()),
            Event::MatchDone => self.on_tracking_match_done(),
            Event::MatchFailed { why } => self.on_tracking_match_failed(why.clone()),
            _ => {}
        }
    }
}

impl LinkLibrary {
    /// Every link asked for has been answered.
    pub fn linking_done(&self) -> bool {
        self.pending.is_empty()
    }
}
