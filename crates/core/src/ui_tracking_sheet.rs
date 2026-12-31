//! The sheets and panels tracking opens over a page. This part holds the sign-in panel and the
//! sign-out question: their rows, where they stand and what a tap on them does. They stand as
//! a sheet along the bottom on a phone and a panel in the middle on a wide window, and go
//! through the shared list part like every other list.

use super::glass_parts as gp;
use super::*;
use holo_track::store;
use crate::model::TrackLink;
use holo_track::score::{score_choice_of, score_choices, score_from_choice};
use holo_track::store::{Field, Wish};
use holo_track::{Found, Job, ListEntry, Media, ScoreFormat};

/// What a row of the panel does when it is tapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackingAct {
    /// Asks for the address the browser ended on (a computer only).
    Paste,
    /// Ends the attempt and closes the panel.
    Cancel,
    /// A row of the tracking sheet's page for one tracker.
    Edit(Edit),
    /// A summary row of the tracking sheet: opens that tracker's page.
    Open(i32),
    /// A summary row of a tracker whose sign-in ran out: signs in again.
    SignIn(i32),
    /// Types a new search (the search line).
    NewSearch,
    /// Asks the list site again.
    Retry,
    /// A result of the search, by place in the results.
    Result(usize),
}

/// What a row of the tracking sheet changes or opens, for the tracker whose block it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Status(i32),
    Progress(i32),
    Score(i32),
    Start(i32),
    Finish(i32),
    Private(i32),
    /// Opens the search that links the title.
    Link(i32),
    /// Marks the chapters here that the list already counts as read.
    MarkHere(i32),
    /// Counts the lowest episode here as the site's first.
    Offset(i32),
}

/// The search that links the open title to a list site.
pub struct TrackingSearch {
    pub manga_id: i64,
    pub tracker: i32,
    pub media: Media,
    /// Picking a result chooses it for a row of the Link library instead of linking at once.
    pub choose: bool,
    pub query: String,
    pub ticket: u64,
    /// None while the answer is awaited.
    pub results: Option<Result<Vec<Found>, String>>,
    /// A result was picked and the site is being asked about the entry.
    pub looking: bool,
    /// Why the last link did not work.
    pub failed: Option<String>,
    pub scroll: f32,
    pub(crate) panel: std::rc::Rc<TrackingPanel>,
    /// (cover key, address) of each result with a picture.
    pub(crate) covers: Vec<(String, String)>,
}

/// The open tracking sheet: its rows are built once, when it opens and when something in it
/// changes, and kept.
pub struct TrackingSheet {
    pub manga_id: i64,
    /// Where the list is ahead of the reading here: (tracker, its progress).
    pub list_ahead: Vec<(i32, i32)>,
    pub scroll: f32,
    /// The tracker whose page is open; None is the summary list (page one).
    pub page: Option<i32>,
    /// Where the summary list was scrolled to while a page is open over it.
    pub list_scroll: f32,
    /// The sheet opened on the page itself (one site applies and it is linked): its back
    /// control closes the sheet.
    pub solo: bool,
    pub(crate) panel: std::rc::Rc<TrackingPanel>,
}

/// What stands at a row's right end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrackEnd {
    #[default]
    None,
    /// The chevron of a row that opens a page.
    Chevron,
    /// One flat text button (its word); the whole row does what the button does.
    Button(&'static str),
}

/// One row of the panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackingRow {
    pub name: String,
    /// The grey line: a value or a state, never an explanation.
    pub sub: String,
    /// Small quiet words, no divider, no tap (a page's line with the entry's title).
    pub heading: bool,
    /// What stands at the row's end.
    pub end: TrackEnd,
    /// The list site the row is about (0 in the sign-in panels).
    pub tracker: i32,
    /// The cover of a search result: the key it is kept under.
    pub cover: Option<String>,
    /// A sentence: it wraps and is not tapped.
    pub sentence: bool,
    /// Drawn in the error colour.
    pub error: bool,
    /// The waiting indicator stands at its end.
    pub waiting: bool,
    pub act: Option<TrackingAct>,
}

impl TrackingRow {
    fn sentence(name: impl Into<String>) -> Self {
        TrackingRow { name: name.into(), sentence: true, ..Default::default() }
    }

    fn button(name: &str, act: TrackingAct) -> Self {
        TrackingRow { name: name.to_string(), act: Some(act), ..Default::default() }
    }
}

/// What is open: its kind, its title and its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackingPanel {
    pub kind: ModalKind,
    pub title: String,
    pub rows: Vec<TrackingRow>,
    /// A tracker's page: its header has a back control at the left and the three dots at the
    /// right, on a wide window too.
    pub back: bool,
}

/// Where the parts of the open panel are (the list part's frame, one row height).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackingLayout {
    pub panel: Rect,
    /// A phone's sheet: grabber, round X and the title's place. None on a wide window's panel.
    pub bar: Option<gp::SheetBar>,
    pub head: Rect,
    pub list: Rect,
    pub row_h: f32,
    /// The panel hangs in the middle of a wide window (a phone's sheet has a grabber).
    pub hung: bool,
    /// The three dots of a tracker's page: a 44 dp touch area at the header's right end.
    pub dots: Option<Rect>,
}

/// The most of the window a sheet takes before its rows scroll.
const SHEET_MAX: f32 = 0.78;

/// The width of the panel on a wide window: room for the Paste row on one line.
const PANEL_W_DP: f32 = 440.0;

/// The words of the address prompt a computer opens from the Paste row.
pub const PASTE_TITLE: &str = "Paste the address";
pub const PASTE_ROW: &str = "Paste the address your browser ended on";

fn tracker_name(id: i32) -> String {
    super::ui_tracking::tracker_name_or_empty(id).to_string()
}

fn tracker_title(id: i32) -> String {
    holo_track::tracker(id).map_or_else(|| "Sign in".to_string(), |t| t.name.to_string())
}

impl AppState {
    /// A title's Tracking row is offered: signed in, and not a private title.
    pub fn tracking_button_shown(&self) -> bool {
        self.tracking_on() && self.screen == Screen::MangaDetail && self.detail_manga.as_ref().is_some_and(|m| !m.is_private)
    }

    /// The trackers of the open title's block, in the order they are listed: signed in, not
    /// run out, and listing this kind of title.
    fn tracking_block_trackers(&self, m: &MangaItem) -> Vec<i32> {
        let media = super::ui_tracking::media_of(m);
        holo_track::known()
            .iter()
            .copied()
            .filter(|id| self.tracking.accounts.iter().any(|a| a.tracker == *id && !a.expired))
            .filter(|id| holo_track::tracker(*id).is_some_and(|t| t.media.contains(&media)))
            // A server's block is only for a title that comes from its extension.
            .filter(|id| !holo_track::self_hosted(*id) || self.tracking_hosted_sources(*id).contains(&m.source_id))
            .collect()
    }

    /// How many links the open title has to signed-in sites (the number on its Tracking row).
    pub(crate) fn tracking_link_count(&self, db: &MangaDb) -> usize {
        let Some(m) = self.detail_manga.as_ref() else { return 0 };
        let ids = self.tracking_block_trackers(m);
        store::list_links(db.conn(), m.id).unwrap_or_default().iter().filter(|l| ids.contains(&l.tracker_id)).count()
    }

    /// Counts the open title's links again (the number on the Tracking button).
    pub(crate) fn refresh_tracking_count(&mut self, db: &MangaDb) {
        self.tracking.more_count = if self.tracking_button_shown() { self.tracking_link_count(db) } else { 0 };
    }

    /// The words on the title's Tracking button.
    pub(crate) fn tracking_more_label(&self) -> String {
        if self.tracking.more_count > 0 { format!("Tracking \u{b7} {}", self.tracking.more_count) } else { "Tracking".to_string() }
    }

    /// The score format the person chose on a site (from the site's own answer at sign-in).
    fn tracking_score_format(&self, db: &MangaDb, tracker: i32) -> ScoreFormat {
        let name = db.get_setting(&format!("tracking_score_{tracker}")).unwrap_or_default();
        ScoreFormat::ALL
            .iter()
            .copied()
            .find(|f| format!("{f:?}") == name)
            .unwrap_or_else(|| holo_track::tracker(tracker).map_or(ScoreFormat::Point10, |t| t.default_score))
    }

    /// The trackers of the sheet's summary list, in the Settings page's order: signed in (one
    /// that needs signing in again too, so its state shows), listing this kind of title.
    fn tracking_sheet_trackers(&self, m: &MangaItem) -> Vec<i32> {
        let media = super::ui_tracking::media_of(m);
        holo_track::known()
            .iter()
            .copied()
            .filter(|id| self.tracking.accounts.iter().any(|a| a.tracker == *id))
            .filter(|id| holo_track::tracker(*id).is_some_and(|t| t.media.contains(&media)))
            .filter(|id| !holo_track::self_hosted(*id) || self.tracking_hosted_sources(*id).contains(&m.source_id))
            .collect()
    }

    /// The one short line of a linked tracker's summary row: its status, the count, the score in
    /// the site's own form, and "Waiting" while an update is waiting to be sent.
    fn tracking_summary_line(&self, db: &MangaDb, id: i32, l: &TrackLink, media: Media, waiting: bool) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(s) = holo_track::status_of(id, l.status) {
            parts.push(holo_track::status_word_on(id, s, media).to_string());
        }
        let total = if l.total_chapters > 0 { l.total_chapters.to_string() } else { "?".to_string() };
        parts.push(format!("{} / {total}", l.last_chapter_read.floor() as i32));
        let f = self.tracking_score_format(db, id);
        let choices = score_choices(f);
        if l.score > 0.0 && !choices.is_empty() {
            let word = &choices[score_choice_of(f, l.score)];
            parts.push(if word.contains('\u{2605}') { word.clone() } else { format!("\u{2605} {word}") });
        }
        if waiting {
            parts.push(self.tr("Waiting").to_string());
        }
        parts.join(" \u{b7} ")
    }

    /// Page one: a row for each tracker.
    fn build_summary_panel(&self, db: &MangaDb, m: &MangaItem) -> TrackingPanel {
        let media = super::ui_tracking::media_of(m);
        let links = store::list_links(db.conn(), m.id).unwrap_or_default();
        let queue = store::queue_items(db.conn()).unwrap_or_default();
        let mut rows: Vec<TrackingRow> = Vec::new();
        for id in self.tracking_sheet_trackers(m) {
            let Some(info) = holo_track::tracker(id) else { continue };
            let name = info.name.to_string();
            let expired = self.tracking.accounts.iter().any(|a| a.tracker == id && a.expired);
            let row = if expired {
                TrackingRow { name, sub: self.tr("Sign in again").into(), act: Some(TrackingAct::SignIn(id)), end: TrackEnd::Chevron, tracker: id, ..Default::default() }
            } else if let Some(l) = links.iter().find(|l| l.tracker_id == id) {
                let waiting = queue.iter().any(|q| q.wish.manga_id == m.id && q.wish.tracker == id);
                TrackingRow { name, sub: self.tracking_summary_line(db, id, l, media, waiting), act: Some(TrackingAct::Open(id)), end: TrackEnd::Chevron, tracker: id, ..Default::default() }
            } else {
                TrackingRow { name, act: Some(TrackingAct::Edit(Edit::Link(id))), end: TrackEnd::Button(self.tr("Link")), tracker: id, ..Default::default() }
            };
            rows.push(row);
        }
        TrackingPanel { kind: ModalKind::TrackSheet, title: self.tr("Tracking").into(), rows, back: false }
    }

    /// Page two: one tracker's rows, under a quiet line with the linked entry's title.
    fn build_detail_panel(&self, db: &MangaDb, m: &MangaItem, id: i32, l: &TrackLink, list_ahead: &[(i32, i32)]) -> TrackingPanel {
        let media = super::ui_tracking::media_of(m);
        let info = holo_track::tracker(id);
        let tz = self.tz_offset_ms;
        let mut rows: Vec<TrackingRow> = Vec::new();
        let value = |name: &str, sub: String, e: Edit| TrackingRow { name: name.into(), sub, act: Some(TrackingAct::Edit(e)), tracker: id, ..Default::default() };
        if !l.title.is_empty() {
            rows.push(TrackingRow { name: l.title.clone(), heading: true, tracker: id, ..Default::default() });
        }
        let status = holo_track::status_of(id, l.status).map_or(self.tr("Not set"), |s| holo_track::status_word_on(id, s, media));
        let mut status_row = value(self.tr("Status"), status.into(), Edit::Status(id));
        if holo_track::self_hosted(id) {
            // The server decides it from the chapters read: shown, never changed here.
            status_row.act = None;
        }
        rows.push(status_row);
        let total = if l.total_chapters > 0 { l.total_chapters.to_string() } else { "?".to_string() };
        rows.push(value(if media == Media::Anime { self.tr("Episodes") } else { self.tr("Chapters") }, format!("{} / {total}", l.last_chapter_read.floor() as i32), Edit::Progress(id)));
        let f = self.tracking_score_format(db, id);
        // A site that keeps no scores shows no Score row.
        let choices = score_choices(f);
        if !choices.is_empty() {
            let score = if l.score > 0.0 { choices[score_choice_of(f, l.score)].clone() } else { self.tr("Not set").to_string() };
            rows.push(value(self.tr("Score"), score, Edit::Score(id)));
        }
        if info.is_some_and(|i| i.dates) {
            let date = |ms: i64| if ms > 0 { holo_track::date::shown(ms, tz) } else { self.tr("Not set").to_string() };
            rows.push(value(self.tr("Started"), date(l.start_date), Edit::Start(id)));
            rows.push(value(self.tr("Finished"), date(l.finish_date), Edit::Finish(id)));
        }
        if info.is_some_and(|i| i.private) {
            rows.push(value(self.tr("Private"), if l.private { self.tr("On") } else { self.tr("Off") }.into(), Edit::Private(id)));
        }
        if let Some(&(_, n)) = list_ahead.iter().find(|(t, _)| *t == id) {
            let verb = if media == Media::Anime { "watched" } else { "read" };
            rows.push(value(&format!("Mark 1-{n} {verb} here too"), String::new(), Edit::MarkHere(id)));
        }
        if media == Media::Anime && l.episode_offset == 0 {
            let low = db.list_chapters(m.id).unwrap_or_default().into_iter().map(|c| Self::tracking_number(&c)).filter(|n| *n > 0.0).fold(f32::MAX, f32::min);
            if low.is_finite() && low < f32::MAX && low >= 2.0 {
                rows.push(value(&format!("Count episode {} as 1", low.floor() as i32), String::new(), Edit::Offset(id)));
            }
        }
        TrackingPanel { kind: ModalKind::TrackDetail, title: info.map_or_else(String::new, |i| i.name.to_string()), rows, back: true }
    }

    /// The panel of the page asked for (a tracker's page when it has a link, else the summary),
    /// and the page it really is.
    fn build_sheet_panel(&self, db: &MangaDb, m: &MangaItem, list_ahead: &[(i32, i32)], page: Option<i32>) -> (TrackingPanel, Option<i32>) {
        if let Some(id) = page.filter(|id| self.tracking_sheet_trackers(m).contains(id)) {
            if let Some(l) = store::get_link(db.conn(), m.id, id).ok().flatten() {
                return (self.build_detail_panel(db, m, id, &l, list_ahead), Some(id));
            }
        }
        (self.build_summary_panel(db, m), None)
    }

    /// Opens the tracking sheet of the open title: on the summary list, or, when exactly one
    /// tracker applies and it is linked, on that tracker's page.
    pub fn open_tracking_sheet(&mut self, db: &MangaDb) {
        if !self.tracking_button_shown() {
            return;
        }
        let Some(m) = self.detail_manga.clone() else { return };
        let ids = self.tracking_sheet_trackers(&m);
        let only = match ids.as_slice() {
            [id] if !self.tracking.accounts.iter().any(|a| a.tracker == *id && a.expired) => Some(*id),
            _ => None,
        };
        let list_ahead: Vec<(i32, i32)> = if self.settings.tracking_pull_progress {
            let local = db
                .list_chapters(m.id)
                .unwrap_or_default()
                .iter()
                .filter(|c| c.read)
                .map(|c| Self::tracking_number(c))
                .filter(|n| *n > 0.0)
                .map(|n| n.floor() as i32)
                .max()
                .unwrap_or(0);
            store::list_links(db.conn(), m.id)
                .unwrap_or_default()
                .into_iter()
                .filter(|l| ids.contains(&l.tracker_id) && !holo_track::self_hosted(l.tracker_id))
                .filter_map(|l| {
                    let p = l.last_chapter_read.floor() as i32;
                    (p > local).then_some((l.tracker_id, p))
                })
                .collect()
        } else {
            Vec::new()
        };
        let (panel, page) = self.build_sheet_panel(db, &m, &list_ahead, only);
        self.tracking.sheet = Some(TrackingSheet { manga_id: m.id, list_ahead, scroll: 0.0, page, list_scroll: 0.0, solo: page.is_some(), panel: std::rc::Rc::new(panel) });
        if self.settings.tracking_pull_progress {
            self.maybe_refresh_title_links(&m, db);
        }
    }

    /// Builds the open sheet's rows again after something in it changed.
    pub(crate) fn rebuild_tracking_sheet(&mut self, db: &MangaDb) {
        let Some(m) = self.detail_manga.clone() else { return };
        let Some((ahead, page)) = self.tracking.sheet.as_ref().filter(|s| s.manga_id == m.id).map(|s| (s.list_ahead.clone(), s.page)) else { return };
        let (panel, now) = self.build_sheet_panel(db, &m, &ahead, page);
        if let Some(s) = self.tracking.sheet.as_mut() {
            if now != page {
                // The page has nothing left to show (its link was removed): the summary, where it was.
                s.scroll = s.list_scroll;
            }
            s.page = now;
            s.panel = std::rc::Rc::new(panel);
        }
    }

    /// Opens a tracker's page over the summary list.
    pub(crate) fn tracking_open_page(&mut self, tracker: i32, db: &MangaDb) {
        if let Some(s) = self.tracking.sheet.as_mut() {
            s.list_scroll = s.scroll;
            s.scroll = 0.0;
            s.page = Some(tracker);
        }
        self.rebuild_tracking_sheet(db);
    }

    /// One level up from a tracker's page, to the summary list at the place it was left. False
    /// when the sheet is not on a page, or opened on the page itself (nothing is behind it).
    fn tracking_page_up(&mut self, db: &MangaDb) -> bool {
        let Some(s) = self.tracking.sheet.as_mut().filter(|s| s.page.is_some() && !s.solo) else { return false };
        s.page = None;
        s.scroll = s.list_scroll;
        self.rebuild_tracking_sheet(db);
        true
    }

    /// Back, on the phone and from the page's back control: a question closes first, then a
    /// sign-in, then a tracker's page goes up to the summary, then the sheet closes.
    pub(crate) fn tracking_panel_back(&mut self, db: &MangaDb) -> bool {
        if self.tracking.question.is_none() && self.tracking_search_open().is_none() && self.tracking.signing_in.is_none() && self.tracking.sign_in_failed.is_none() && self.tracking_sheet_open().is_some() && self.tracking_page_up(db) {
            return true;
        }
        self.tracking_panel_dismiss()
    }

    /// The search that is open on this page.
    fn tracking_search_open(&self) -> Option<&TrackingSearch> {
        let s = self.tracking.search.as_ref()?;
        let here = if s.choose { self.screen == Screen::TrackingLinkLibrary } else { self.screen == Screen::MangaDetail && self.detail_manga.as_ref().is_some_and(|m| m.id == s.manga_id) };
        (here && self.tracking_on()).then_some(s)
    }

    /// The sheet that is open on this page.
    fn tracking_sheet_open(&self) -> Option<&TrackingSheet> {
        let s = self.tracking.sheet.as_ref()?;
        (self.screen == Screen::MangaDetail && self.detail_manga.as_ref().is_some_and(|m| m.id == s.manga_id) && self.tracking_on()).then_some(s)
    }

    /// Where the three dots of a tracker's page are: a 44 dp touch area at the header's right end.
    pub fn tracking_dots_rect(&self) -> Option<Rect> {
        self.tracking_sheet_layout()?.1.dots
    }

    /// How far the open panel's rows may scroll.
    pub fn tracking_max_scroll(&self) -> f32 {
        let (Some(p), Some((_, l))) = (self.tracking_panel(), self.tracking_sheet_layout()) else { return 0.0 };
        // Whole rows, so at the end no row stands half under the title bar.
        (((p.rows.len() as f32 * l.row_h - l.list.h) / l.row_h).ceil() * l.row_h).max(0.0)
    }

    /// A drag ended: the rows come to rest on a whole row, never part of one under the title bar.
    pub(crate) fn tracking_settle(&mut self) {
        let Some((_, l)) = self.tracking_sheet_layout() else { return };
        let max = self.tracking_max_scroll();
        let snap = |v: f32| ((v / l.row_h).round() * l.row_h).clamp(0.0, max);
        if let Some(s) = self.tracking.search.as_mut() {
            s.scroll = snap(s.scroll);
        } else if let Some(s) = self.tracking.sheet.as_mut() {
            s.scroll = snap(s.scroll);
        }
    }

    /// The scroll of the open panel's rows.
    pub fn tracking_scroll(&self) -> f32 {
        let at = if let Some(s) = self.tracking_search_open() { s.scroll } else { self.tracking_sheet_open().map_or(0.0, |s| s.scroll) };
        at.min(self.tracking_max_scroll())
    }

    /// A drag over the open panel moves its rows. True when it did.
    pub fn tracking_scroll_by(&mut self, dy: f32) -> bool {
        let max = self.tracking_max_scroll();
        if max <= 0.0 {
            return false;
        }
        if self.tracking_search_open().is_some() {
            if let Some(s) = self.tracking.search.as_mut() {
                s.scroll = (s.scroll + dy).clamp(0.0, max);
            }
        } else if let Some(s) = self.tracking.sheet.as_mut() {
            s.scroll = (s.scroll + dy).clamp(0.0, max);
        }
        true
    }

    /// The panel that is open, if one is. A question comes first; then a sign-in going on or
    /// one that failed.
    pub fn tracking_panel(&self) -> Option<std::rc::Rc<TrackingPanel>> {
        let t = &self.tracking;
        if let Some(s) = self.tracking_search_open() {
            return Some(std::rc::Rc::clone(&s.panel));
        }
        // A sign-in asked for from the sheet stands over it.
        if let Some((id, why)) = t.sign_in_failed.as_ref() {
            let mut row = TrackingRow::sentence(format!("Could not sign in: {why}"));
            row.error = true;
            let mut rows = vec![row];
            if *id != 0 {
                rows.push(TrackingRow::button(self.tr("Try again"), TrackingAct::SignIn(*id)));
            }
            rows.push(TrackingRow::button(self.tr("Cancel"), TrackingAct::Cancel));
            return Some(std::rc::Rc::new(TrackingPanel { kind: ModalKind::TrackSignIn, title: tracker_title(*id), rows, back: false }));
        }
        let Some(id) = t.signing_in else {
            return self.tracking_sheet_open().map(|s| std::rc::Rc::clone(&s.panel));
        };
        let password = holo_track::trackers::tracker(id).is_some_and(|t| t.sign_in == holo_track::trackers::SignInKind::Password);
        let mut wait = TrackingRow::sentence(if password { self.tr("Signing in") } else { self.tr("Finish signing in in your browser") });
        wait.waiting = true;
        let mut rows = vec![wait];
        if self.desktop && !password {
            rows.push(TrackingRow::button(PASTE_ROW, TrackingAct::Paste));
        }
        rows.push(TrackingRow::button(self.tr("Cancel"), TrackingAct::Cancel));
        Some(std::rc::Rc::new(TrackingPanel { kind: ModalKind::TrackSignIn, title: tracker_title(id), rows, back: false }))
    }

    /// Where the open panel stands: a sheet along the bottom on a phone, a panel in the middle
    /// of a wide window, as the chapter list does. A tracker's page has a header with a round
    /// back control and the three dots on both.
    pub fn tracking_sheet_layout(&self) -> Option<(ModalKind, TrackingLayout)> {
        let p = self.tracking_panel()?;
        let d = self.density;
        let row_h = gp::LIST_ROW_DP * d;
        let body = p.rows.len() as f32 * row_h;
        let hung = self.desktop || self.is_unfolded_wide();
        let bar_form = !hung || p.back;
        let (panel, sheet) = if hung {
            let w = (PANEL_W_DP * d).min(self.width - 2.0 * gp::SIDE_DP * d).max(1.0);
            let chrome = gp::list_chrome_dp(bar_form) * d;
            // Big-screen mode keeps the panel between its top bar and its hints strip.
            let (band_top, band_h) = if self.big_on() {
                let r = self.big_content_rect();
                (r.y, r.h)
            } else {
                (0.0, self.height)
            };
            let room = (band_h - 2.0 * gp::SIDE_DP * d).max(chrome + 2.0 * row_h);
            let h = (chrome + body).min(room);
            (Rect::new((self.width - w) * 0.5, band_top + ((band_h - h) * 0.5).max(0.0), w, h), false)
        } else {
            let w = (self.width - 2.0 * gp::SHEET_SIDE_DP * d).min(520.0 * d).max(1.0);
            let chrome = gp::list_chrome_dp(true) * d;
            let h = (chrome + body).min((self.height * SHEET_MAX).max(chrome + 2.0 * row_h));
            let drag = self.sheet_drag_offset(p.kind);
            (Rect::new((self.width - w) * 0.5, self.sheet_bottom() - h + drag, w, h), true)
        };
        let _ = sheet;
        let f = gp::list_frame(panel, bar_form, d);
        let mut bar = f.bar;
        let mut dots = None;
        if let Some(b) = bar.as_mut() {
            if hung {
                // A panel in the middle of the window has no grabber.
                b.grab = Rect::default();
            }
            if p.back {
                let s = gp::CONTROL_DP * d;
                let r = Rect::new(panel.x + panel.w - 12.0 * d - s, b.close.y, s, s);
                b.title_w = (r.x - 8.0 * d - b.title_x).max(1.0);
                dots = Some(r);
            }
        }
        Some((p.kind, TrackingLayout { panel, bar, head: f.head, list: f.list, row_h, hung, dots }))
    }

    /// What a press can land on in the open panel: the rows that do something (cut to the list
    /// where they scroll under the header), then the three dots and the round control.
    pub(crate) fn tracking_spots(&self, out: &mut Vec<HoverSpot>) {
        let (Some(p), Some((_, l))) = (self.tracking_panel(), self.tracking_sheet_layout()) else { return };
        let (top, bottom) = (l.list.y, l.list.y + l.list.h);
        for (i, r) in p.rows.iter().enumerate() {
            if r.act.is_none() {
                continue;
            }
            let Some(row) = self.tracking_row_rect(i) else { continue };
            let (y0, y1) = (row.y.max(top), (row.y + row.h).min(bottom));
            if y1 - y0 > 1.0 {
                out.push(HoverSpot { rect: Rect::new(row.x, y0, row.w, y1 - y0), tip: "" });
            }
        }
        if let Some(dots) = l.dots {
            out.push(HoverSpot { rect: dots, tip: "" });
        }
        if let Some(b) = l.bar {
            out.push(HoverSpot { rect: b.close, tip: if p.back { "Back (Esc)" } else { "Close" } });
        }
    }

    /// Row `i` of the open panel.
    pub fn tracking_row_rect(&self, i: usize) -> Option<Rect> {
        let (_, l) = self.tracking_sheet_layout()?;
        Some(Rect::new(l.panel.x, l.list.y + i as f32 * l.row_h - self.tracking_scroll(), l.panel.w, l.row_h))
    }

    /// Ends a sign-in the person gave up on, or puts away what a failed one said.
    pub(crate) fn tracking_cancel_sign_in(&mut self) {
        if self.tracking.signing_in.take().is_some() {
            self.cmds.push(AppCmd::Tracking(Job::CancelSignIn));
        }
        self.tracking.sign_in_failed = None;
    }

    /// Back, or a touch outside: the question is dropped, a sign-in is given up. False when
    /// nothing of tracking was open.
    pub(crate) fn tracking_panel_dismiss(&mut self) -> bool {
        if self.tracking.question.take().is_some() {
            return true;
        }
        if self.tracking_panel().is_none() {
            return false;
        }
        if self.tracking_search_open().is_some() {
            self.tracking.search = None;
            return true;
        }
        if self.tracking.signing_in.is_some() || self.tracking.sign_in_failed.is_some() {
            self.tracking_cancel_sign_in();
            return true;
        }
        if self.tracking_sheet_open().is_some() {
            self.tracking.sheet = None;
            return true;
        }
        self.tracking_cancel_sign_in();
        true
    }

    /// A tap while the panel is open. True when one is (the tap is taken either way).
    pub(crate) fn tracking_panel_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let Some(p) = self.tracking_panel() else { return false };
        let Some((_, l)) = self.tracking_sheet_layout() else { return false };
        if !l.panel.contains(x, y) {
            self.tracking_panel_dismiss();
            return true;
        }
        if l.bar.is_some_and(|b| b.close.contains(x, y)) {
            // The round control: a page's back, a summary's close.
            if p.back {
                self.tracking_panel_back(db);
            } else {
                self.tracking_panel_dismiss();
            }
            return true;
        }
        if let Some(dots) = l.dots.filter(|r| r.contains(x, y)) {
            let page = self.tracking.sheet.as_ref().and_then(|s| s.page);
            if let Some(t) = page {
                self.choice_menu = Some((Choice::TrackingBlock(t), dots));
            }
            return true;
        }
        if y < l.list.y || y >= l.list.y + l.list.h {
            return true;
        }
        let i = ((y - l.list.y + self.tracking_scroll()) / l.row_h).floor() as usize;
        match p.rows.get(i).and_then(|r| r.act) {
            Some(TrackingAct::Cancel) => {
                self.tracking_cancel_sign_in();
            }
            Some(TrackingAct::Paste) => self.cmds.push(AppCmd::ShowTextPrompt {
                kind: PROMPT_TRACK_PASTE,
                title: PASTE_TITLE.into(),
                hint: "http://127.0.0.1…".into(),
                initial: String::new(),
            }),
            Some(TrackingAct::Edit(e)) => self.tracking_edit(e, i, db),
            Some(TrackingAct::Open(t)) => self.tracking_open_page(t, db),
            Some(TrackingAct::SignIn(t)) => self.tracking_sign_in(t),
            Some(TrackingAct::NewSearch) => {
                let (name, q) = self.tracking.search.as_ref().map(|s| (tracker_name(s.tracker), s.query.clone())).unwrap_or_default();
                self.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_SEARCH, title: format!("Search {name}"), hint: self.tr("Name, or id:123").into(), initial: q });
            }
            Some(TrackingAct::Retry) => {
                if let Some(q) = self.tracking.search.as_ref().map(|s| s.query.clone()) {
                    self.tracking_search_for(q);
                }
            }
            Some(TrackingAct::Result(k)) => self.tracking_pick_result(k),
            None => {}
        }
        true
    }

    /// The tracker whose block row `i` of the sheet belongs to.
    fn tracking_row_tracker(&self, i: usize) -> Option<i32> {
        self.tracking_panel()?.rows.get(i).map(|r| r.tracker).filter(|t| *t != 0)
    }

    /// A line of a block's three dots: 0 opens the entry on the site, 1 asks about removing.
    pub(crate) fn tracking_block_pick(&mut self, tracker: i32, i: usize, db: &MangaDb) {
        let Some(m) = self.detail_manga.clone() else { return };
        // A server's menu holds Remove alone.
        if i == 0 && !holo_track::self_hosted(tracker) {
            let Some(l) = store::get_link(db.conn(), m.id, tracker).ok().flatten() else { return };
            let media = super::ui_tracking::media_of(&m);
            let url = if l.tracking_url.is_empty() { holo_track::api::api(tracker).map(|a| a.entry_url(l.remote_id, media)).unwrap_or_default() } else { l.tracking_url };
            if !url.is_empty() {
                self.cmds.push(AppCmd::OpenInBrowser { url: Secret(url) });
            }
        } else {
            self.tracking.question = Some(TrackingQuestion::Remove { tracker });
        }
    }

    /// The open title and its link to `tracker`.
    fn tracking_link_of(&self, tracker: i32, db: &MangaDb) -> Option<(MangaItem, TrackLink)> {
        let m = self.detail_manga.clone()?;
        let l = store::get_link(db.conn(), m.id, tracker).ok().flatten()?;
        Some((m, l))
    }

    /// A change made by hand: waits in the queue (incognito does not stop it), and the link and
    /// the sheet show the wanted value at once.
    fn tracking_hand(&mut self, m: &MangaItem, mut l: TrackLink, field: Field, value: f64, db: &MangaDb) {
        let media = super::ui_tracking::media_of(m);
        match field {
            Field::Progress => l.last_chapter_read = value as f32,
            Field::Status => l.status = value as i32,
            Field::Score => l.score = value as f32,
            Field::Start => l.start_date = value as i64,
            Field::Finish => l.finish_date = value as i64,
            Field::Private => l.private = value != 0.0,
            _ => {}
        }
        if let Err(e) = store::save_link(db.conn(), m.id, &l) {
            // The sheet is built from what is saved, so it keeps showing the old value.
            log::warn!("a tracking change typed in the sheet could not be saved: {e}");
            self.toast(self.tr("Change not saved. Try again."));
            self.rebuild_tracking_sheet(db);
            return;
        }
        let w = Wish {
            manga_id: m.id,
            tracker: l.tracker_id,
            media,
            field,
            value,
            by_hand: true,
            title: m.title.clone(),
            not_before_ms: 0,
            first_read_ms: 0,
            tz_offset_ms: self.tz_offset_ms,
        };
        if !self.tracking_wish(w, db) {
            self.toast(self.tr("Change saved here but not queued to send. Try again."));
        }
        self.rebuild_tracking_sheet(db);
    }

    /// A row of the sheet was tapped.
    fn tracking_edit(&mut self, e: Edit, row: usize, db: &MangaDb) {
        let anchor = self.tracking_row_rect(row).unwrap_or_default();
        let Some(m) = self.detail_manga.clone() else { return };
        if let Some(t) = self.tracking_row_tracker(row) {
            self.tracking.picker_link = store::get_link(db.conn(), m.id, t).ok().flatten();
            self.tracking.picker_format = Some(self.tracking_score_format(db, t));
            self.tracking.picker_first_read = db.history_of_manga(m.id).unwrap_or_default().into_iter().map(|(_, ts)| ts).filter(|ts| *ts > 0).min();
        }
        let anime = m.kind == 1;
        match e {
            // A server is not searched: the title is read from the server it belongs to.
            Edit::Link(t) if holo_track::self_hosted(t) => self.cmds.push(AppCmd::Tracking(Job::MatchExtension { manga_id: m.id, tracker: t })),
            Edit::Link(t) => self.open_tracking_search(t, db),
            Edit::Status(t) => self.choice_menu = Some((Choice::TrackingStatus(t), anchor)),
            Edit::Progress(t) => {
                let Some((_, l)) = self.tracking_link_of(t, db) else { return };
                self.tracking.editing = Some(e);
                self.cmds.push(AppCmd::ShowTextPrompt {
                    kind: PROMPT_TRACK_PROGRESS,
                    title: if anime { "Episodes watched" } else { "Chapters read" }.into(),
                    hint: "0".into(),
                    initial: (l.last_chapter_read.floor() as i32).to_string(),
                });
            }
            Edit::Score(t) => {
                let f = self.tracking_score_format(db, t);
                match f {
                    ScoreFormat::Point100 | ScoreFormat::Point10Decimal | ScoreFormat::Decimal10 => {
                        self.tracking.editing = Some(e);
                        let (title, hint) = match f {
                            ScoreFormat::Point100 => ("Score from 0 to 100", "0"),
                            ScoreFormat::Decimal10 => ("Score from 1.0 to 10.0", "0.0"),
                            _ => ("Score from 0.0 to 10.0", "0.0"),
                        };
                        self.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_SCORE, title: title.into(), hint: hint.into(), initial: String::new() });
                    }
                    _ => self.choice_menu = Some((Choice::TrackingScore(t), anchor)),
                }
            }
            Edit::Start(t) => self.choice_menu = Some((Choice::TrackingDate { tracker: t, finish: false }, anchor)),
            Edit::Finish(t) => self.choice_menu = Some((Choice::TrackingDate { tracker: t, finish: true }, anchor)),
            Edit::Private(t) => {
                let Some((m, l)) = self.tracking_link_of(t, db) else { return };
                let now = l.private;
                self.tracking_hand(&m, l, Field::Private, if now { 0.0 } else { 1.0 }, db);
            }
            Edit::MarkHere(t) => self.tracking_mark_here(t, db),
            Edit::Offset(t) => {
                let Some((m, mut l)) = self.tracking_link_of(t, db) else { return };
                let low = db.list_chapters(m.id).unwrap_or_default().into_iter().map(|c| Self::tracking_number(&c)).filter(|n| *n > 0.0).fold(f32::MAX, f32::min);
                if low < f32::MAX {
                    l.episode_offset = low.floor() as i32 - 1;
                    if let Err(e) = store::save_link(db.conn(), m.id, &l) {
                        log::warn!("a tracking offset could not be saved: {e}");
                        self.toast(self.tr("Change not saved. Try again."));
                    }
                    self.rebuild_tracking_sheet(db);
                }
            }
        }
    }

    /// Marks the chapters here up to what the list counts as read; sends nothing.
    fn tracking_mark_here(&mut self, tracker: i32, db: &MangaDb) {
        let Some((m, l)) = self.tracking_link_of(tracker, db) else { return };
        let Some(&(_, n)) = self.tracking.sheet.as_ref().and_then(|s| s.list_ahead.iter().find(|(t, _)| *t == tracker)) else { return };
        let upto = (n + l.episode_offset) as f32;
        let ids: Vec<i64> = db.list_chapters(m.id).unwrap_or_default().into_iter().filter(|c| !c.read && Self::tracking_number(c) > 0.0 && Self::tracking_number(c) <= upto + 0.001).map(|c| c.id).collect();
        let _ = db.set_chapters_read(&ids, true);
        if let Some(s) = self.tracking.sheet.as_mut() {
            s.list_ahead.retain(|(t, _)| *t != tracker);
        }
        self.detail_chapters = db.list_chapters(m.id).unwrap_or_else(|_| self.detail_chapters.clone());
        self.reload_library(db);
        self.rebuild_tracking_sheet(db);
        self.maybe_auto_sync(db);
    }

    /// Takes the link away from the title here (the entry stays on the site).
    pub(crate) fn tracking_remove_link(&mut self, tracker: i32, db: &MangaDb) {
        if let Some(m) = self.detail_manga.as_ref() {
            let _ = store::remove_link(db.conn(), m.id, tracker);
        }
        self.rebuild_tracking_sheet(db);
        self.refresh_tracking_count(db);
    }

    /// The words of the pickers a sheet row opens, and what is picked now.
    pub(crate) fn tracking_choice_options(&self, c: Choice) -> (Vec<String>, usize) {
        let Some(m) = self.detail_manga.as_ref() else { return (Vec::new(), 0) };
        let media = super::ui_tracking::media_of(m);
        let db_link = |t: i32| self.tracking.picker_link.as_ref().filter(|l| l.tracker_id == t);
        match c {
            Choice::TrackingStatus(t) => {
                let all = holo_track::statuses(t);
                let words = all.iter().map(|s| holo_track::status_word_on(t, *s, media).to_string()).collect();
                let cur = db_link(t).and_then(|l| holo_track::status_of(t, l.status)).and_then(|s| all.iter().position(|x| *x == s)).unwrap_or(usize::MAX);
                (words, cur)
            }
            Choice::TrackingScore(t) => {
                let f = self.tracking.picker_format.unwrap_or(ScoreFormat::Point10);
                let cur = db_link(t).filter(|l| l.score > 0.0).map_or(0, |l| score_choice_of(f, l.score));
                (score_choices(f), cur)
            }
            Choice::TrackingDate { .. } => {
                let anime = media == Media::Anime;
                let mut v = vec!["Today".to_string()];
                if let Some(first) = self.tracking.picker_first_read.filter(|ms| *ms > 0) {
                    v.push(format!("First {} \u{b7} {}", if anime { "watched" } else { "read" }, holo_track::date::shown(first, self.tz_offset_ms)));
                }
                v.push("Type a date...".into());
                v.push("Clear".into());
                (v, usize::MAX)
            }
            _ => (Vec::new(), 0),
        }
    }

    /// A line of one of the sheet's pickers.
    pub(crate) fn tracking_choice_pick(&mut self, c: Choice, i: usize, db: &MangaDb) {
        let (words, _) = self.tracking_choice_options(c);
        let Some(word) = words.get(i).cloned() else { return };
        match c {
            Choice::TrackingStatus(t) => {
                let Some((m, l)) = self.tracking_link_of(t, db) else { return };
                if let Some(code) = holo_track::statuses(t).get(i).and_then(|s| holo_track::status_code(t, *s)) {
                    self.tracking_hand(&m, l, Field::Status, code as f64, db);
                }
            }
            Choice::TrackingScore(t) => {
                let Some((m, l)) = self.tracking_link_of(t, db) else { return };
                let f = self.tracking_score_format(db, t);
                self.tracking_hand(&m, l, Field::Score, score_from_choice(f, i) as f64, db);
            }
            Choice::TrackingDate { tracker, finish } => {
                let Some((m, l)) = self.tracking_link_of(tracker, db) else { return };
                let field = if finish { Field::Finish } else { Field::Start };
                let tz = self.tz_offset_ms;
                let local_day = |ms: i64| {
                    let (y, mo, d) = holo_track::date::ymd(ms, tz);
                    holo_track::date::from_ymd(y, mo, d, tz)
                };
                if word == "Today" {
                    self.tracking_hand(&m, l, field, local_day(self.tracking_now()) as f64, db);
                } else if word.starts_with("First ") {
                    if let Some(first) = self.tracking.picker_first_read {
                        self.tracking_hand(&m, l, field, local_day(first) as f64, db);
                    }
                } else if word == "Clear" {
                    self.tracking_hand(&m, l, field, 0.0, db);
                } else {
                    self.tracking.editing = Some(if finish { Edit::Finish(tracker) } else { Edit::Start(tracker) });
                    self.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_DATE, title: if finish { "Finished" } else { "Started" }.into(), hint: "2025-03-12".into(), initial: String::new() });
                }
            }
            _ => {}
        }
    }

    /// What the person typed for a count, a score or a date.
    pub(crate) fn on_tracking_typed(&mut self, kind: i32, text: &str, db: &MangaDb) {
        let t = text.trim();
        let Some(e) = self.tracking.editing.take() else { return };
        if t.is_empty() {
            return;
        }
        match (kind, e) {
            (PROMPT_TRACK_PROGRESS, Edit::Progress(tr)) => {
                let Some(n) = t.parse::<i32>().ok().filter(|n| *n >= 0) else {
                    self.tracking.editing = Some(e);
                    self.toast(self.tr("Type a whole number"));
                    return;
                };
                if let Some((m, l)) = self.tracking_link_of(tr, db) {
                    self.tracking_hand(&m, l, Field::Progress, n as f64, db);
                }
            }
            (PROMPT_TRACK_SCORE, Edit::Score(tr)) => {
                let f = self.tracking_score_format(db, tr);
                let parsed = if f == ScoreFormat::Point100 {
                    t.parse::<i32>().ok().filter(|n| (0..=100).contains(n)).map(f64::from)
                } else if f == ScoreFormat::Decimal10 {
                    // MangaUpdates keeps the decimal itself; 0 clears the score.
                    t.replace(',', ".").parse::<f64>().ok().filter(|x| *x == 0.0 || (1.0..=10.0).contains(x)).map(|x| (x * 10.0).round() / 10.0)
                } else {
                    t.replace(',', ".").parse::<f64>().ok().filter(|x| (0.0..=10.0).contains(x)).map(|x| (x * 10.0).round())
                };
                let Some(v) = parsed else {
                    self.tracking.editing = Some(e);
                    self.toast(match f {
                        ScoreFormat::Point100 => "Type a score from 0 to 100",
                        ScoreFormat::Decimal10 => "Type a score from 1.0 to 10.0",
                        _ => "Type a score from 0.0 to 10.0",
                    });
                    return;
                };
                if let Some((m, l)) = self.tracking_link_of(tr, db) {
                    self.tracking_hand(&m, l, Field::Score, v, db);
                }
            }
            (PROMPT_TRACK_DATE, Edit::Start(tr) | Edit::Finish(tr)) => {
                let Some(ms) = holo_track::date::parse_typed(t, self.tz_offset_ms) else {
                    self.tracking.editing = Some(e);
                    self.toast(self.tr("Date: year-month-day"));
                    return;
                };
                if let Some((m, l)) = self.tracking_link_of(tr, db) {
                    self.tracking_hand(&m, l, if matches!(e, Edit::Finish(_)) { Field::Finish } else { Field::Start }, ms as f64, db);
                }
            }
            _ => {}
        }
    }

    /// Opens the search for `tracker`, filled with the title's name.
    pub(crate) fn open_tracking_search(&mut self, tracker: i32, _db: &MangaDb) {
        let Some(m) = self.detail_manga.clone() else { return };
        let media = super::ui_tracking::media_of(&m);
        self.open_tracking_search_for(tracker, media, m.id, m.title, false);
    }

    /// Opens the search for a title of this kind, filled with its name. `choose` is for the Link
    /// library, where a result is picked for a row and nothing is linked yet.
    pub(crate) fn open_tracking_search_for(&mut self, tracker: i32, media: Media, manga_id: i64, title: String, choose: bool) {
        if !self.tracking_on() {
            return;
        }
        self.tracking.search = Some(TrackingSearch {
            manga_id,
            tracker,
            media,
            choose,
            query: title.clone(),
            ticket: 0,
            results: None,
            looking: false,
            failed: None,
            scroll: 0.0,
            panel: std::rc::Rc::new(TrackingPanel { kind: ModalKind::TrackSearch, title: String::new(), rows: Vec::new(), back: false }),
            covers: Vec::new(),
        });
        self.tracking_search_for(title);
    }

    /// Asks the site for `query` (a new ticket, so an older answer is let go).
    fn tracking_search_for(&mut self, query: String) {
        self.tracking.ticket += 1;
        let ticket = self.tracking.ticket;
        let Some(s) = self.tracking.search.as_mut() else { return };
        s.query = query.clone();
        s.ticket = ticket;
        s.results = None;
        s.looking = false;
        s.failed = None;
        s.scroll = 0.0;
        let (tracker, media) = (s.tracker, s.media);
        self.cmds.push(AppCmd::Tracking(Job::Search { tracker, media, query, ticket }));
        self.rebuild_tracking_search();
    }

    /// What the person typed in the search line.
    pub(crate) fn on_tracking_search_typed(&mut self, text: &str, _db: &MangaDb) {
        let q = text.trim();
        if !q.is_empty() && self.tracking.search.is_some() {
            self.tracking_search_for(q.to_string());
        }
    }

    /// The site's answer to a search.
    pub(crate) fn on_tracking_found(&mut self, ticket: u64, tracker: i32, results: Result<Vec<Found>, String>) {
        let Some(s) = self.tracking.search.as_mut() else { return };
        if s.ticket != ticket || s.tracker != tracker {
            return;
        }
        s.results = Some(results);
        self.rebuild_tracking_search();
    }

    /// A result was tapped: the site is asked about the entry on the person's list.
    fn tracking_pick_result(&mut self, k: usize) {
        let Some(s) = self.tracking.search.as_mut() else { return };
        let Some(Ok(list)) = s.results.as_ref() else { return };
        let Some(found) = list.get(k).cloned() else { return };
        if s.choose {
            let id = s.manga_id;
            self.library_take_pick(id, found);
            return;
        }
        s.looking = true;
        s.failed = None;
        let job = Job::Look { manga_id: s.manga_id, tracker: s.tracker, media: s.media, found };
        self.cmds.push(AppCmd::Tracking(job));
        self.rebuild_tracking_search();
    }

    /// The entry could not be read: the search says why and stays open.
    pub(crate) fn on_tracking_look_failed(&mut self, manga_id: i64, tracker: i32, why: String) {
        if holo_track::self_hosted(tracker) {
            // No search to stay open: a person who asked from the sheet is told; a library check is quiet.
            if self.tracking.sheet.as_ref().is_some_and(|s| s.manga_id == manga_id) {
                self.toast(crate::i18n::interpolate(self.tr("Could not link: {why}"), &[("why", &why)]));
            }
            return;
        }
        let Some(s) = self.tracking.search.as_ref() else { return };
        if s.manga_id != manga_id || s.tracker != tracker {
            return;
        }
        let failed = crate::i18n::interpolate(self.tr("Could not link: {why}"), &[("why", &why)]);
        if let Some(s) = self.tracking.search.as_mut() {
            s.looking = false;
            s.failed = Some(failed);
        }
        self.rebuild_tracking_search();
    }

    /// The site's reply about the picked entry: the link is made from it.
    pub(crate) fn on_tracking_looked(&mut self, manga_id: i64, tracker: i32, found: Found, entry: Option<ListEntry>, db: &MangaDb) {
        let Ok(Some(m)) = db.get_manga_by_id(manga_id) else { return };
        let media = super::ui_tracking::media_of(&m);
        let chapters = db.list_chapters(m.id).unwrap_or_default();
        let local = chapters.iter().filter(|c| c.read).map(|c| Self::tracking_number(c)).filter(|n| *n > 0.0).map(|n| n.floor() as i32).max().unwrap_or(0);
        let first_read = db.history_of_manga(m.id).unwrap_or_default().into_iter().map(|(_, t)| t).filter(|t| *t > 0).min().unwrap_or(0);
        let code = |s: holo_track::Status| holo_track::status_code(tracker, s).unwrap_or(0);
        // A server's link keeps the title's whole address (the worker reads by it) and the number in it.
        let hosted = holo_track::self_hosted(tracker);
        let mut l = TrackLink {
            tracker_id: tracker,
            remote_id: if hosted { found.url.trim_end_matches('/').rsplit('/').next().and_then(|n| n.parse().ok()).unwrap_or(0) } else { found.remote_id },
            title: found.title.clone(),
            total_chapters: found.total,
            tracking_url: if hosted { self.tracking_hosted_address(tracker, m.source_id, &found.url) } else { found.url.clone() },
            ..Default::default()
        };
        let mut wish: Option<(Field, f64)> = None;
        let mut ahead: Option<i32> = None;
        // The link was asked for from the sheet (a search over it, or a server's Link row).
        let from_sheet = hosted || self.tracking.search.as_ref().is_some_and(|s| s.manga_id == m.id && s.tracker == tracker);
        // More read here than the site has chapters: the site's total is as far as it can go.
        let cap = |total: i32| if total > 0 { local.min(total) } else { local };
        match entry {
            None => {
                let target = cap(found.total);
                l.status = code(sheet_status(None, target, found.total));
                l.last_chapter_read = target as f32;
                if target > 0 {
                    l.start_date = if first_read != 0 { first_read } else { self.tracking_now() };
                }
                // A server has no list to add to: only progress goes, and only when there is some.
                wish = if hosted { (target > 0).then_some((Field::Progress, target as f64)) } else { Some((Field::Add, target as f64)) };
            }
            Some(e) => {
                l.library_id = e.entry_id;
                l.last_chapter_read = e.progress as f32;
                if e.total > 0 {
                    l.total_chapters = e.total;
                }
                l.status = e.status.map_or(0, code);
                l.score = e.score;
                l.start_date = e.start_ms;
                l.finish_date = e.finish_ms;
                l.private = e.private;
                let target = cap(l.total_chapters);
                if e.progress < target {
                    // The sheet shows what waits, the way a typed change does.
                    l.last_chapter_read = target as f32;
                    l.status = code(sheet_status(e.status, target, l.total_chapters));
                    if !hosted && e.start_ms == 0 && matches!(e.status, None | Some(holo_track::Status::Planned)) {
                        l.start_date = if first_read != 0 { first_read } else { self.tracking_now() };
                    }
                    wish = Some((Field::Progress, target as f64));
                } else if e.progress > local && (!hosted || self.tracking.sheet.as_ref().is_some_and(|s| s.manga_id == m.id)) {
                    // A server is read back only when the person asked from the sheet.
                    ahead = Some(e.progress);
                }
            }
        }
        if let Err(e) = store::save_link(db.conn(), m.id, &l) {
            // What the site answered is not kept, so nothing is sent on top of it.
            log::warn!("a tracking link could not be saved: {e}");
            if self.tracking.sheet.as_ref().is_some_and(|s| s.manga_id == m.id) {
                self.toast(self.tr("Change not saved. Try again."));
            }
            self.rebuild_tracking_sheet(db);
            return;
        }
        // Save alternate titles & cross-tracker IDs for synonym migration and auto cross-linking.
        let _ = store::save_link_meta(db.conn(), m.id, tracker, &found.alt_titles, &found.cross_ids);
        if !found.alt_titles.is_empty() || !found.title.is_empty() {
            let entry = self.tracking.alt_titles_by_manga.entry(m.id).or_default();
            for s in std::iter::once(&found.title).chain(found.alt_titles.iter()) {
                let s = s.trim();
                if !s.is_empty() && !entry.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                    entry.push(s.to_string());
                }
            }
        }
        self.maybe_auto_cross_link(m.id, media, db);
        if let Some((field, value)) = wish {
            let w = Wish { manga_id: m.id, tracker, media, field, value, by_hand: false, title: m.title.clone(), not_before_ms: 0, first_read_ms: first_read, tz_offset_ms: self.tz_offset_ms };
            self.tracking_wish(w, db);
        }
        if self.tracking.search.as_ref().is_some_and(|s| s.manga_id == m.id && s.tracker == tracker) {
            self.tracking.search = None;
        }
        if let Some(s) = self.tracking.sheet.as_mut().filter(|s| s.manga_id == m.id) {
            s.list_ahead.retain(|(t, _)| *t != tracker);
            if let Some(p) = ahead {
                s.list_ahead.push((tracker, p));
            }
        }
        self.tracking.more_count = self.tracking_link_count(db);
        // Linked from the summary: the new link's page opens.
        if from_sheet && self.tracking.sheet.as_ref().is_some_and(|s| s.manga_id == m.id && s.page.is_none()) {
            self.tracking_open_page(tracker, db);
        } else {
            self.rebuild_tracking_sheet(db);
        }
    }

    /// The covers the open search wants, as (key, address): asked for through the cover path
    /// (drawn once they are in). Nothing while no tracker is signed in.
    pub fn tracking_cover_wants(&self) -> Vec<(String, String)> {
        if !self.tracking_on() {
            return Vec::new();
        }
        self.tracking_search_open().map(|s| s.covers.clone()).unwrap_or_default()
    }

    /// How many covers the open search wants (nothing is built to ask).
    pub fn tracking_cover_count(&self) -> usize {
        if self.tracking_on() { self.tracking_search_open().map_or(0, |s| s.covers.len()) } else { 0 }
    }

    /// Cover `i` of the open search: (key, address).
    pub fn tracking_cover_at(&self, i: usize) -> Option<(&str, &str)> {
        self.tracking_search_open()?.covers.get(i).map(|(k, u)| (k.as_str(), u.as_str()))
    }

    /// Builds the open search's rows again after its state changed.
    fn rebuild_tracking_search(&mut self) {
        let Some(s) = self.tracking.search.as_ref() else { return };
        let anime = s.media == Media::Anime;
        let name = tracker_name(s.tracker);
        let mut rows = vec![TrackingRow { name: s.query.clone(), act: Some(TrackingAct::NewSearch), tracker: s.tracker, ..Default::default() }];
        let mut covers = Vec::new();
        if let Some(f) = s.failed.as_ref() {
            let mut r = TrackingRow::sentence(f.clone());
            r.error = true;
            rows.push(r);
        }
        if s.looking {
            let mut r = TrackingRow::sentence("Linking\u{2026}");
            r.waiting = true;
            rows.push(r);
        } else {
            match s.results.as_ref() {
                None => {
                    let mut r = TrackingRow::sentence("Searching\u{2026}");
                    r.waiting = true;
                    rows.push(r);
                }
                Some(Err(why)) => {
                    let mut r = TrackingRow::sentence(format!("Could not search: {why}"));
                    r.error = true;
                    rows.push(r);
                    rows.push(TrackingRow::button(self.tr("Try again"), TrackingAct::Retry));
                }
                Some(Ok(list)) if list.is_empty() => rows.push(TrackingRow::sentence("Nothing found")),
                Some(Ok(list)) => {
                    for (k, f) in list.iter().enumerate() {
                        let mut parts: Vec<String> = Vec::new();
                        if !f.kind_word.is_empty() {
                            parts.push(f.kind_word.clone());
                        }
                        if let Some(y) = f.year {
                            parts.push(y.to_string());
                        }
                        if f.total > 0 {
                            parts.push(format!("{} {}", f.total, if anime { "episodes" } else { "chapters" }));
                        }
                        if f.on_list {
                            parts.push("On your list".into());
                        }
                        let key = format!("trk:{}:{}", s.tracker, f.remote_id);
                        if !f.cover_url.is_empty() {
                            covers.push((key.clone(), f.cover_url.clone()));
                        }
                        rows.push(TrackingRow { name: f.title.clone(), sub: parts.join(" \u{b7} "), cover: Some(key), act: Some(TrackingAct::Result(k)), tracker: s.tracker, ..Default::default() });
                    }
                }
            }
        }
        let panel = std::rc::Rc::new(TrackingPanel { kind: ModalKind::TrackSearch, title: format!("Find on {name}"), rows, back: false });
        if let Some(s) = self.tracking.search.as_mut() {
            s.panel = panel;
            s.covers = covers;
        }
    }

    /// The address a person pasted; it goes to the worker as a secret and is kept nowhere else.
    pub(crate) fn on_tracking_pasted(&mut self, text: String) {
        let t = text.trim().to_string();
        if !t.is_empty() {
            self.on_tracking_return(t);
        }
    }
}

/// The status the sheet shows for an entry brought up to `progress` (the worker works the same out
/// from the site's own entry): first progress on a planned or new entry is Reading, the total
/// reached is Completed, and On hold, Dropped, Rereading and Completed stay as they are.
fn sheet_status(cur: Option<holo_track::Status>, progress: i32, total: i32) -> holo_track::Status {
    use holo_track::Status::*;
    match cur {
        None | Some(Planned) => {
            if progress <= 0 {
                Planned
            } else if total > 0 && progress >= total {
                Completed
            } else {
                Reading
            }
        }
        Some(Rereading) if total > 0 && progress >= total => Completed,
        Some(s) => s,
    }
}
