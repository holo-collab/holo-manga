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
    /// Flips the filter on the Import from tracker page.
    ImportFilter,
    /// Retries loading the remote tracker list.
    ImportRefresh,
    /// Picks a remote item on the Import from tracker page (index into `shown`).
    ImportPick(usize),
}

/// What stands at the end of a row.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum PageEnd {
    #[default]
    None,
    Chevron,
    /// A value in grey and a chevron.
    Value(String),
    /// The row's one text button.
    Button(&'static str),
    /// A tick circle (ticked or not).
    Tick(bool),
}

/// One row of a page. On the Sync log the first line is the title alone (`name`, cut with an
/// ellipsis at its end only when the row is too short) and the second line is `line2`: what,
/// result, reason, tracker, time. Only the result word and the reason of a failure are in the
/// error colour (`bad`); `error` colours a whole state line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageRow {
    pub name: String,
    /// The second line of a log row, piece by piece.
    pub line2: Vec<Seg>,
    pub sub: String,
    pub end: PageEnd,
    /// Words that are not an action now (a greyed button, an empty page's line).
    pub dim: bool,
    pub error: bool,
    pub act: PageAct,
    /// Optional cover `(cover_key, url)` drawn via `TRACKER_COVERS_SOURCE_ID` on Import rows.
    pub cover: Option<(String, String)>,
}

/// How a piece of a log row's second line is dealt with when the line is too long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rank {
    /// What and result: never cut.
    Keep,
    /// The reason: the last to give way, cut at its end.
    Reason,
    /// The time: dropped second.
    Time,
    /// The tracker's name: dropped first.
    Tracker,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub text: String,
    pub bad: bool,
    pub rank: Rank,
}

impl Seg {
    fn new(text: impl Into<String>, rank: Rank, bad: bool) -> Seg {
        Seg { text: text.into(), bad, rank }
    }
}

const SEP: &str = " \u{b7} ";

/// The pieces of a second line as they are drawn, in order, with the separators between
/// them (plain). When `room` is too small the tracker goes first, then the time; if the line
/// still does not fit the reason is cut at its end. What and the result are never cut.
/// `measure` gives a text's width.
pub fn fit_line2(segs: &[Seg], room: f32, measure: &mut dyn FnMut(&str) -> f32) -> Vec<(String, bool)> {
    let join = |kept: &[&Seg], reason: Option<&str>| -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = Vec::new();
        for (i, s) in kept.iter().enumerate() {
            if i > 0 {
                out.push((SEP.to_string(), false));
            }
            let t = if s.rank == Rank::Reason { reason.unwrap_or(&s.text).to_string() } else { s.text.clone() };
            out.push((t, s.bad));
        }
        out
    };
    let mut width = |v: &[(String, bool)]| measure(&v.iter().map(|p| p.0.as_str()).collect::<String>());
    let mut kept: Vec<&Seg> = segs.iter().collect();
    let all = join(&kept, None);
    if width(&all) <= room {
        return all;
    }
    for drop in [Rank::Tracker, Rank::Time] {
        kept.retain(|s| s.rank != drop);
        let v = join(&kept, None);
        if width(&v) <= room {
            return v;
        }
    }
    // Still too long: the reason gives up its end.
    if let Some(reason) = kept.iter().find(|s| s.rank == Rank::Reason) {
        let chars: Vec<char> = reason.text.chars().collect();
        for n in (1..chars.len()).rev() {
            let cut: String = chars[..n].iter().collect::<String>().trim_end().to_string() + "\u{2026}";
            let v = join(&kept, Some(&cut));
            if width(&v) <= room {
                return v;
            }
        }
        return join(&kept, Some("\u{2026}"));
    }
    join(&kept, None)
}

impl PageRow {
    fn line(name: impl Into<String>, sub: impl Into<String>, act: PageAct) -> PageRow {
        PageRow { name: name.into(), sub: sub.into(), act, ..Default::default() }
    }
    fn state(name: impl Into<String>, error: bool) -> PageRow {
        PageRow { error, ..PageRow::line(name, "", PageAct::None) }
    }

    /// Has a second line.
    pub fn has_sub(&self) -> bool {
        !self.sub.is_empty() || !self.line2.is_empty()
    }

    /// The row as one piece of words (title, then the whole second line).
    pub fn text(&self) -> String {
        if self.line2.is_empty() {
            return self.name.clone();
        }
        let rest: Vec<&str> = self.line2.iter().map(|s| s.text.as_str()).collect();
        format!("{} \u{b7} {}", self.name, rest.join(SEP))
    }
}

/// A page as built: state lines, an optional first card, the list's card, a quiet line, and one
/// primary button (fixed at the foot of the page or under the cards). Read as a slice, it is
/// every row in that order.
#[derive(Default)]
pub struct PageView {
    pub flat: Vec<PageRow>,
    pub n_states: usize,
    pub n_top: usize,
    pub n_card: usize,
    pub note: String,
    pub has_button: bool,
    pub foot: bool,
}

impl std::ops::Deref for PageView {
    type Target = [PageRow];
    fn deref(&self) -> &[PageRow] {
        &self.flat
    }
}

impl PageView {
    pub fn states(&self) -> &[PageRow] {
        &self.flat[..self.n_states]
    }
    pub fn top(&self) -> &[PageRow] {
        &self.flat[self.n_states..self.n_states + self.n_top]
    }
    pub fn card(&self) -> &[PageRow] {
        &self.flat[self.n_states + self.n_top..self.n_states + self.n_top + self.n_card]
    }
    pub fn button(&self) -> Option<&PageRow> {
        if self.has_button { self.flat.last() } else { None }
    }
    pub(crate) fn from_parts(states: Vec<PageRow>, top: Vec<PageRow>, card: Vec<PageRow>, note: String, button: Option<PageRow>) -> PageView {
        Self::make(states, top, card, note, button, false)
    }

    fn make(states: Vec<PageRow>, top: Vec<PageRow>, card: Vec<PageRow>, note: String, button: Option<PageRow>, foot: bool) -> PageView {
        let (n_states, n_top, n_card, has_button) = (states.len(), top.len(), card.len(), button.is_some());
        let mut flat = states;
        flat.extend(top);
        flat.extend(card);
        flat.extend(button);
        PageView { flat, n_states, n_top, n_card, note, has_button, foot }
    }
}

/// Where the parts of the open page stand (pixels, scrolled).
#[derive(Clone, Debug, PartialEq)]
pub struct PageGeo {
    pub x: f32,
    pub w: f32,
    pub states_y: f32,
    pub state_h: f32,
    pub top_y: f32,
    pub top_row_h: f32,
    pub card_y: f32,
    pub card_row_h: f32,
    pub note_y: f32,
    pub button: Option<Rect>,
    /// The button is fixed at the foot: rows must stay above this line.
    pub foot_top: Option<f32>,
    /// Everything's height from the header's bottom, with room for a fixed button.
    pub content_h: f32,
}

const STATE_H_DP: f32 = 44.0;
const GAP_DP: f32 = 16.0;
const NOTE_H_DP: f32 = 28.0;
const FOOT_GAP_DP: f32 = 12.0;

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

use super::ui_tracking::tracker_name_or_empty as name_of;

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
    pub(crate) fn library_trackers(&self) -> Vec<i32> {
        // A server is read through its extension, never searched, so it has no place here.
        trackers::known().iter().copied().filter(|t| !trackers::self_hosted(*t)).filter(|t| self.tracking.accounts.iter().any(|a| a.tracker == *t && !a.expired)).collect()
    }

    fn fresh_library(&self, tracker: i32, media: Media, db: &MangaDb) -> LinkLibrary {
        let kind = match media {
            Media::Anime => 1,
            Media::Novel => 2,
            Media::Manga => 0,
        };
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

    pub(crate) fn tracking_page_dirty(&self) {
        self.tracking.page.borrow_mut().take();
    }

    /// The open page's rows, built when something they say changed and kept.
    pub fn tracking_page_rows(&self) -> Rc<PageView> {
        if let Some(rows) = self.tracking.page.borrow().as_ref() {
            return rows.clone();
        }
        self.tracking.rows_built.set(self.tracking.rows_built.get() + 1);
        let rows = Rc::new(match self.screen {
            Screen::TrackingLog => self.build_log_view(),
            Screen::TrackingLinkLibrary => self.build_library_view(),
            Screen::TrackingImport => self.build_import_view(),
            _ => PageView::default(),
        });
        *self.tracking.page.borrow_mut() = Some(rows.clone());
        rows
    }

    /// The page as built (the same value, named for what it holds).
    pub fn tracking_page_view(&self) -> Rc<PageView> {
        self.tracking_page_rows()
    }

    fn stamp(&self, ms: i64) -> String {
        let now = self.tracking_now();
        let clock = clock_hms(ms, self.tz_offset_ms);
        let today = (ms + self.tz_offset_ms).div_euclid(86_400_000) >= (now + self.tz_offset_ms).div_euclid(86_400_000);
        // Today's lines say only the time.
        if today { clock[..5].to_string() } else { format!("{} {}", self.day_heading(ms, now), &clock[..5]) }
    }

    /// Reads the waiting list and the log again, and the page shows them.
    pub(crate) fn refresh_tracking_log(&mut self, db: &MangaDb) {
        self.tracking.log_src = LogSource { items: store::queue_items(db.conn()).unwrap_or_default(), rows: store::log_rows(db.conn(), holo_track::queue::LOG_KEEP).unwrap_or_default() };
        self.tracking_page_dirty();
    }

    fn build_log_view(&self) -> PageView {
        let src = &self.tracking.log_src;
        let now = self.tracking_now();
        let mut top = Vec::new();
        if !src.items.is_empty() {
            top.push(PageRow { end: PageEnd::Button("Retry now"), ..PageRow::line(format!("{} waiting", src.items.len()), "", PageAct::RetryNow) });
        }
        let mut card = Vec::new();
        let mut items: Vec<&QueueItem> = src.items.iter().collect();
        items.sort_by_key(|i| (i.stuck, i.next_ms));
        for it in items {
            let w = &it.wish;
            let what = holo_track::worker::describe(w);
            let tracker = name_of(w.tracker);
            let mut line2 = vec![Seg::new(what, Rank::Keep, false)];
            if it.stuck {
                line2.push(Seg::new("stuck", Rank::Keep, true));
                line2.push(Seg::new(tracker, Rank::Tracker, false));
                line2.push(Seg::new("stuck for 14 days", Rank::Time, false));
            } else {
                line2.push(Seg::new("waiting", Rank::Keep, false));
                line2.push(Seg::new(tracker, Rank::Tracker, false));
                line2.push(Seg::new(format!("next try {}", in_words(it.next_ms - now)), Rank::Time, false));
            }
            card.push(PageRow {
                name: w.title.clone(),
                line2,
                act: if it.stuck { PageAct::Drop(it.id) } else { PageAct::None },
                ..Default::default()
            });
        }
        for r in &src.rows {
            let bad = matches!(r.result, LogResult::Failed | LogResult::Stuck);
            let mut line2 = vec![Seg::new(r.what.clone(), Rank::Keep, false), Seg::new(result_word(r.result), Rank::Keep, bad)];
            // Only a failure's result word and reason are in the error colour; a skipped line's reason is plain.
            if r.result != LogResult::Sent && !r.why.is_empty() {
                line2.push(Seg::new(short_reason(&r.why), Rank::Reason, bad));
            }
            line2.push(Seg::new(name_of(r.tracker), Rank::Tracker, false));
            line2.push(Seg::new(self.stamp(r.at_ms), Rank::Time, false));
            card.push(PageRow { name: r.title.clone(), line2, ..Default::default() });
        }
        let states = if card.is_empty() { vec![PageRow { dim: true, ..PageRow::state("Nothing sent yet", false) }] } else { Vec::new() };
        PageView::make(states, top, card, String::new(), None, false)
    }

    fn build_library_view(&self) -> PageView {
        let Some(l) = self.tracking.library.as_ref() else { return PageView::default() };
        if !l.started {
            let top = vec![
                PageRow { end: PageEnd::Value(name_of(l.tracker).to_string()), ..PageRow::line("Site", "", PageAct::Site) },
                PageRow { end: PageEnd::Value(match l.media { Media::Anime => "Anime", Media::Novel => "Novels", Media::Manga => "Manga" }.to_string()), ..PageRow::line("Titles", "", PageAct::Titles) },
            ];
            let n = l.candidates.len();
            let note = if n == 0 { "No titles".to_string() } else { format!("{n} title{}", if n == 1 { "" } else { "s" }) };
            let button = PageRow { dim: n == 0, ..PageRow::line("Find matches", "", if n == 0 { PageAct::None } else { PageAct::Find }) };
            let states = if l.linked > 0 || l.link_failed > 0 { vec![self.link_state_row(l)] } else { Vec::new() };
            return PageView::make(states, top, Vec::new(), note, Some(button), false);
        }
        let mut states = Vec::new();
        if l.link_total > 0 {
            states.push(self.link_state_row(l));
        }
        states.push(match &l.stopped {
            Some(why) => PageRow::state(format!("Stopped: {why}"), true),
            None => PageRow::state(format!("Checked {} of {}", l.checked, l.total), false),
        });
        let n = l.rows.iter().filter(|r| r.ticked).count();
        let button = if n == 0 { PageRow { dim: true, ..PageRow::line("Link", "", PageAct::None) } } else { PageRow::line(format!("Link {n}"), "", PageAct::Link) };
        let card = l
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let sub = match r.pick.and_then(|k| r.results.get(k)) {
                    Some(f) => format!("{}% \u{b7} {}", (r.score * 100.0).round() as i32, f.title),
                    None => "No match found".to_string(),
                };
                PageRow { name: r.title.clone(), sub, end: PageEnd::Tick(r.ticked), act: PageAct::Review(i), ..Default::default() }
            })
            .collect();
        PageView::make(states, Vec::new(), card, String::new(), Some(button), true)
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

    /// The word of the header's button on the Link library: Cancel while the check runs, Start
    /// over once it has run, none while choosing.
    pub fn library_header_word(&self) -> &'static str {
        match self.tracking.library.as_ref() {
            Some(l) if l.started && l.searching => "Cancel",
            Some(l) if l.started => "Start over",
            _ => "",
        }
    }

    // ---- where they stand ----

    /// Where the parts of the open page stand.
    pub fn tracking_page_geo(&self) -> PageGeo {
        let v = self.tracking_page_view();
        let d = self.density;
        let side = ui_parts::MARGIN_DP * d;
        let (x, w) = if self.modern() { (side, (self.width - 2.0 * side).max(1.0)) } else { (0.0, self.width) };
        let row_h = |rows: &[PageRow]| self.settings_row_h_px(usize::from(rows.iter().any(|r| r.has_sub())));
        let (top_row_h, card_row_h) = (row_h(v.top()), row_h(v.card()));
        let hb = self.header_bottom();
        let mut y = hb - self.scroll_y + if self.modern() { gp::PAGE_TOP_DP * d } else { 0.0 };
        let mut used = if self.modern() { gp::PAGE_TOP_DP * d } else { 0.0 };
        let mut step = |h: f32, y: &mut f32, used: &mut f32| {
            *y += h;
            *used += h;
        };
        let states_y = y;
        let state_h = STATE_H_DP * d;
        step(state_h * v.n_states as f32, &mut y, &mut used);
        let top_y = y;
        step(top_row_h * v.n_top as f32, &mut y, &mut used);
        if v.n_top > 0 {
            step(GAP_DP * d, &mut y, &mut used);
        }
        let card_y = y;
        step(card_row_h * v.n_card as f32, &mut y, &mut used);
        if v.n_card > 0 {
            step(GAP_DP * d * 0.5, &mut y, &mut used);
        }
        let note_y = y;
        if !v.note.is_empty() {
            step(NOTE_H_DP * d, &mut y, &mut used);
        }
        let (bh, fg) = (ui_parts::button_h_dp(ui_parts::ButtonSize::Main, self.modern()) * d, FOOT_GAP_DP * d);
        let mut button = None;
        let mut foot_top = None;
        if v.has_button {
            if v.foot {
                let top = self.page_bottom() - fg - bh;
                button = Some(Rect::new(side, top, (self.width - 2.0 * side).max(1.0), bh));
                foot_top = Some(top - fg);
                used += bh + 2.0 * fg;
            } else {
                button = Some(Rect::new(side, y + GAP_DP * d * 0.5, (self.width - 2.0 * side).max(1.0), bh));
                used += bh + GAP_DP * d;
            }
        }
        PageGeo { x, w, states_y, state_h, top_y, top_row_h, card_y, card_row_h, note_y, button, foot_top, content_h: used + 16.0 * d }
    }

    /// Row `i` of the open page (in the order of the slice), in screen pixels.
    pub fn tracking_page_row_rect(&self, i: usize) -> Option<Rect> {
        let v = self.tracking_page_view();
        if i >= v.len() {
            return None;
        }
        let g = self.tracking_page_geo();
        if i < v.n_states {
            return Some(Rect::new(g.x, g.states_y + i as f32 * g.state_h, g.w, g.state_h));
        }
        let k = i - v.n_states;
        if k < v.n_top {
            return Some(Rect::new(g.x, g.top_y + k as f32 * g.top_row_h, g.w, g.top_row_h));
        }
        let k = k - v.n_top;
        if k < v.n_card {
            return Some(Rect::new(g.x, g.card_y + k as f32 * g.card_row_h, g.w, g.card_row_h));
        }
        g.button
    }

    /// How far the open page scrolls.
    pub fn tracking_page_max_scroll(&self) -> f32 {
        let view = (self.page_bottom() - self.header_bottom()).max(1.0);
        (self.tracking_page_geo().content_h - view).max(0.0)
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

    /// The header's button (Cancel, Start over) was tapped.
    pub(crate) fn tracking_header_tap(&mut self, db: &MangaDb) {
        if !self.library_header_word().is_empty() {
            self.library_reset(db);
        }
    }

    /// A tap on the open page's rows and button.
    pub fn tracking_page_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if y < self.header_bottom() {
            return;
        }
        let v = self.tracking_page_view();
        let g = self.tracking_page_geo();
        // The fixed button covers the rows behind it.
        let hit = if g.button.is_some_and(|b| b.contains(x, y)) {
            Some(v.len() - 1)
        } else if g.foot_top.is_some_and(|t| y > t) {
            None
        } else {
            let rows: [(usize, usize, f32, f32); 3] = [(0, v.n_states, g.states_y, g.state_h), (v.n_states, v.n_top, g.top_y, g.top_row_h), (v.n_states + v.n_top, v.n_card, g.card_y, g.card_row_h)];
            rows.iter().find_map(|&(first, n, top, h)| {
                let k = ((y - top) / h).floor();
                (y >= top && k >= 0.0 && (k as usize) < n && x >= g.x && x <= g.x + g.w).then(|| first + k as usize)
            })
        };
        let Some(i) = hit else { return };
        let Some(row) = v.get(i) else { return };
        match row.act {
            PageAct::None => {}
            PageAct::RetryNow => self.cmds.push(AppCmd::Tracking(Job::RetryNow)),
            PageAct::Drop(id) => self.tracking.question = Some(TrackingQuestion::Drop { id }),
            PageAct::Site => {
                if self.screen == Screen::TrackingImport {
                    self.import_flip_site(db);
                } else {
                    self.library_flip_site(db);
                }
            }
            PageAct::Titles => {
                if self.screen == Screen::TrackingImport {
                    self.import_flip_media(db);
                } else {
                    self.library_flip_titles(db);
                }
            }
            PageAct::Find => self.library_start(),
            PageAct::Cancel => self.library_reset(db),
            PageAct::Link => self.library_link(),
            PageAct::Review(k) => {
                if x >= g.x + g.w - self.tracking_tick_zone() {
                    self.library_toggle(k);
                } else {
                    self.library_choose(k, db);
                }
            }
            PageAct::ImportFilter => self.import_flip_filter(db),
            PageAct::ImportRefresh => self.import_fetch(db),
            PageAct::ImportPick(k) => self.import_pick_row(k, db),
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
        let show_novel = self.available_media_kinds().len() >= 3;
        let next_candidates: &[Media] = match l.media {
            Media::Manga => if show_novel { &[Media::Anime, Media::Novel] } else { &[Media::Anime] },
            Media::Anime => if show_novel { &[Media::Novel, Media::Manga] } else { &[Media::Manga] },
            Media::Novel => &[Media::Manga, Media::Anime],
        };
        let Some(&media) = next_candidates
            .iter()
            .find(|m| trackers::tracker(l.tracker).is_some_and(|t| t.media.contains(m)))
        else {
            return;
        };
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
