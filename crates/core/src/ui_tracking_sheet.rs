//! The sheets and panels tracking opens over a page. This part holds the sign-in panel and the
//! sign-out question: their rows, where they stand and what a tap on them does. They stand as
//! a sheet along the bottom on a phone and a panel in the middle on a wide window, and go
//! through the shared list part like every other list.

use super::glass_parts as gp;
use super::*;
use holo_track::store;
use holo_track::score::{score_choice_of, score_choices};
use holo_track::{Job, Media, ScoreFormat};

/// What a row of the panel does when it is tapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackingAct {
    /// Asks for the address the browser ended on (a computer only).
    Paste,
    /// Ends the attempt and closes the panel.
    Cancel,
    /// One of a question's answers, by place.
    Answer(usize),
    /// A row of the tracking sheet.
    Edit(Edit),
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
}

/// The open tracking sheet: its rows are built once, when it opens and when something in it
/// changes, and kept.
pub struct TrackingSheet {
    pub manga_id: i64,
    /// Where the list is ahead of the reading here: (tracker, its progress).
    pub list_ahead: Vec<(i32, i32)>,
    pub scroll: f32,
    pub(crate) panel: std::rc::Rc<TrackingPanel>,
}

/// One row of the panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackingRow {
    pub name: String,
    /// The grey line: a value or a state, never an explanation.
    pub sub: String,
    /// A block's heading (small words, no divider, no tap).
    pub heading: bool,
    /// The heading carries the block's three dots at its end.
    pub dots: bool,
    /// The list site whose block the row is in (0 in the sign-in panels).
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
}

/// The most of the window a sheet takes before its rows scroll.
const SHEET_MAX: f32 = 0.78;
/// A block's three dots: the touch area's side.
const DOTS_DP: f32 = 44.0;

/// The width of the panel on a wide window: room for the Paste row on one line.
const PANEL_W_DP: f32 = 440.0;

/// The words of the address prompt a computer opens from the Paste row.
pub const PASTE_TITLE: &str = "Paste the address";
pub const PASTE_ROW: &str = "Paste the address your browser ended on";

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
        let media = if m.kind == 1 { Media::Anime } else { Media::Manga };
        holo_track::known()
            .iter()
            .copied()
            .filter(|id| self.tracking.accounts.iter().any(|a| a.tracker == *id && !a.expired))
            .filter(|id| holo_track::tracker(*id).is_some_and(|t| t.media.contains(&media)))
            .collect()
    }

    /// How many links the open title has to signed-in sites (the number on its Tracking row).
    pub(crate) fn tracking_link_count(&self, db: &MangaDb) -> usize {
        let Some(m) = self.detail_manga.as_ref() else { return 0 };
        let ids = self.tracking_block_trackers(m);
        store::list_links(db.conn(), m.id).unwrap_or_default().iter().filter(|l| ids.contains(&l.tracker_id)).count()
    }

    /// The words on the title's Tracking row.
    pub(crate) fn tracking_more_label(&self) -> String {
        if self.tracking.more_count > 0 { format!("Tracking \u{b7} {}", self.tracking.more_count) } else { "Tracking".to_string() }
    }

    /// The score format the person chose on a site (from the site's own answer at sign-in).
    fn tracking_score_format(&self, db: &MangaDb, tracker: i32) -> ScoreFormat {
        let name = db.get_setting(&format!("tracking_score_{tracker}")).unwrap_or_default();
        [ScoreFormat::Point100, ScoreFormat::Point10Decimal, ScoreFormat::Point10, ScoreFormat::Point5, ScoreFormat::Point3, ScoreFormat::Mal10]
            .into_iter()
            .find(|f| format!("{f:?}") == name)
            .unwrap_or_else(|| holo_track::tracker(tracker).map_or(ScoreFormat::Point10, |t| t.default_score))
    }

    /// The panel's rows for the open title, from its links.
    fn build_sheet_panel(&self, db: &MangaDb, m: &MangaItem) -> TrackingPanel {
        let media = if m.kind == 1 { Media::Anime } else { Media::Manga };
        let links = store::list_links(db.conn(), m.id).unwrap_or_default();
        let tz = self.tz_offset_ms;
        let mut rows: Vec<TrackingRow> = Vec::new();
        for id in self.tracking_block_trackers(m) {
            let Some(info) = holo_track::tracker(id) else { continue };
            let Some(l) = links.iter().find(|l| l.tracker_id == id) else {
                rows.push(TrackingRow { name: info.name.to_string(), heading: true, tracker: id, ..Default::default() });
                rows.push(TrackingRow { name: "Link".into(), sub: "Not linked".into(), act: Some(TrackingAct::Edit(Edit::Link(id))), tracker: id, ..Default::default() });
                continue;
            };
            let value = |name: &str, sub: String, e: Edit| TrackingRow { name: name.into(), sub, act: Some(TrackingAct::Edit(e)), tracker: id, ..Default::default() };
            rows.push(TrackingRow { name: format!("{} \u{b7} {}", info.name, l.title), heading: true, dots: true, tracker: id, ..Default::default() });
            let status = holo_track::status_of(id, l.status).map_or("Not set", |s| holo_track::status_word(s, media));
            rows.push(value("Status", status.into(), Edit::Status(id)));
            let total = if l.total_chapters > 0 { l.total_chapters.to_string() } else { "?".to_string() };
            rows.push(value(if media == Media::Anime { "Episodes" } else { "Chapters" }, format!("{} / {total}", l.last_chapter_read.floor() as i32), Edit::Progress(id)));
            let f = self.tracking_score_format(db, id);
            let score = if l.score > 0.0 { score_choices(f)[score_choice_of(f, l.score)].clone() } else { "Not set".to_string() };
            rows.push(value("Score", score, Edit::Score(id)));
            if info.dates {
                let date = |ms: i64| if ms > 0 { holo_track::date::shown(ms, tz) } else { "Not set".to_string() };
                rows.push(value("Started", date(l.start_date), Edit::Start(id)));
                rows.push(value("Finished", date(l.finish_date), Edit::Finish(id)));
            }
            if info.private {
                rows.push(value("Private", if l.private { "On" } else { "Off" }.into(), Edit::Private(id)));
            }
        }
        TrackingPanel { kind: ModalKind::TrackSheet, title: "Tracking".into(), rows }
    }

    /// Opens the tracking sheet of the open title.
    pub fn open_tracking_sheet(&mut self, db: &MangaDb) {
        if !self.tracking_button_shown() {
            return;
        }
        let Some(m) = self.detail_manga.clone() else { return };
        let panel = std::rc::Rc::new(self.build_sheet_panel(db, &m));
        self.tracking.sheet = Some(TrackingSheet { manga_id: m.id, list_ahead: Vec::new(), scroll: 0.0, panel });
    }

    /// Builds the open sheet's rows again after something in it changed.
    pub(crate) fn rebuild_tracking_sheet(&mut self, db: &MangaDb) {
        let Some(m) = self.detail_manga.clone() else { return };
        let Some(id) = self.tracking.sheet.as_ref().map(|s| s.manga_id).filter(|id| *id == m.id) else { return };
        let panel = std::rc::Rc::new(self.build_sheet_panel(db, &m));
        if let Some(s) = self.tracking.sheet.as_mut() {
            s.panel = panel;
            let _ = id;
        }
    }

    /// The sheet that is open on this page.
    fn tracking_sheet_open(&self) -> Option<&TrackingSheet> {
        let s = self.tracking.sheet.as_ref()?;
        (self.screen == Screen::MangaDetail && self.detail_manga.as_ref().is_some_and(|m| m.id == s.manga_id) && self.tracking_on()).then_some(s)
    }

    /// Where the three dots of row `i` are: a 44 dp touch area at the row's end.
    pub fn tracking_dots_rect(&self, i: usize) -> Option<Rect> {
        let p = self.tracking_panel()?;
        if !p.rows.get(i)?.dots {
            return None;
        }
        let row = self.tracking_row_rect(i)?;
        let d = self.density;
        let s = DOTS_DP * d;
        Some(Rect::new(row.x + row.w - 8.0 * d - s, row.y + (row.h - s) * 0.5, s, s))
    }

    /// How far the open panel's rows may scroll.
    pub fn tracking_max_scroll(&self) -> f32 {
        let (Some(p), Some((_, l))) = (self.tracking_panel(), self.tracking_sheet_layout()) else { return 0.0 };
        (p.rows.len() as f32 * l.row_h - l.list.h).max(0.0)
    }

    /// The scroll of the open panel's rows.
    pub fn tracking_scroll(&self) -> f32 {
        self.tracking_sheet_open().map_or(0.0, |s| s.scroll).min(self.tracking_max_scroll())
    }

    /// A drag over the open panel moves its rows. True when it did.
    pub(crate) fn tracking_scroll_by(&mut self, dy: f32) -> bool {
        let max = self.tracking_max_scroll();
        if max <= 0.0 {
            return false;
        }
        if let Some(s) = self.tracking.sheet.as_mut() {
            s.scroll = (s.scroll + dy).clamp(0.0, max);
        }
        true
    }

    /// The panel that is open, if one is. A question comes first; then a sign-in going on or
    /// one that failed.
    pub fn tracking_panel(&self) -> Option<std::rc::Rc<TrackingPanel>> {
        let t = &self.tracking;
        if let Some((sentence, answers)) = self.tracking_question() {
            let id = match t.question.as_ref()? {
                TrackingQuestion::SignOut { tracker, .. } => *tracker,
            };
            let mut rows = vec![TrackingRow::sentence(sentence)];
            rows.extend(answers.iter().enumerate().map(|(i, a)| TrackingRow::button(a, TrackingAct::Answer(i))));
            return Some(std::rc::Rc::new(TrackingPanel { kind: ModalKind::TrackQuestion, title: tracker_title(id), rows }));
        }
        if let Some(s) = self.tracking_sheet_open() {
            return Some(std::rc::Rc::clone(&s.panel));
        }
        if let Some((id, why)) = t.sign_in_failed.as_ref() {
            let mut row = TrackingRow::sentence(format!("Could not sign in: {why}"));
            row.error = true;
            return Some(std::rc::Rc::new(TrackingPanel { kind: ModalKind::TrackSignIn, title: tracker_title(*id), rows: vec![row, TrackingRow::button("Cancel", TrackingAct::Cancel)] }));
        }
        let id = t.signing_in?;
        let mut wait = TrackingRow::sentence("Finish signing in in your browser");
        wait.waiting = true;
        let mut rows = vec![wait];
        if self.desktop {
            rows.push(TrackingRow::button(PASTE_ROW, TrackingAct::Paste));
        }
        rows.push(TrackingRow::button("Cancel", TrackingAct::Cancel));
        Some(std::rc::Rc::new(TrackingPanel { kind: ModalKind::TrackSignIn, title: tracker_title(id), rows }))
    }

    /// Where the open panel stands: a sheet along the bottom on a phone, a panel in the middle
    /// of a wide window, as the chapter list does.
    pub fn tracking_sheet_layout(&self) -> Option<(ModalKind, TrackingLayout)> {
        let p = self.tracking_panel()?;
        let d = self.density;
        let row_h = gp::LIST_ROW_DP * d;
        let body = p.rows.len() as f32 * row_h;
        let hung = self.desktop || self.is_unfolded_wide();
        let (panel, sheet) = if hung {
            let w = (PANEL_W_DP * d).min(self.width - 2.0 * gp::SIDE_DP * d).max(1.0);
            let chrome = gp::list_chrome_dp(false) * d;
            let room = (self.height - 2.0 * gp::SIDE_DP * d).max(chrome + 2.0 * row_h);
            let h = (chrome + body).min(room);
            (Rect::new((self.width - w) * 0.5, ((self.height - h) * 0.5).max(0.0), w, h), false)
        } else {
            let w = (self.width - 2.0 * gp::SHEET_SIDE_DP * d).min(520.0 * d).max(1.0);
            let chrome = gp::list_chrome_dp(true) * d;
            let h = (chrome + body).min((self.height * SHEET_MAX).max(chrome + 2.0 * row_h));
            (Rect::new((self.width - w) * 0.5, self.sheet_bottom() - h, w, h), true)
        };
        let f = gp::list_frame(panel, sheet, d);
        Some((p.kind, TrackingLayout { panel, bar: f.bar, head: f.head, list: f.list, row_h }))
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
        if self.tracking_panel().is_none() {
            return false;
        }
        if self.tracking.question.take().is_some() {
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
        if !l.panel.contains(x, y) || l.bar.is_some_and(|b| b.close.contains(x, y)) {
            self.tracking_panel_dismiss();
            return true;
        }
        if y < l.list.y || y >= l.list.y + l.list.h {
            return true;
        }
        let i = ((y - l.list.y + self.tracking_scroll()) / l.row_h).floor() as usize;
        if let Some(dots) = self.tracking_dots_rect(i) {
            if dots.contains(x, y) {
                if let Some(t) = self.tracking_row_tracker(i) {
                    self.choice_menu = Some((Choice::TrackingBlock(t), dots));
                }
                return true;
            }
        }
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
            Some(TrackingAct::Answer(a)) => self.tracking_answer(a),
            Some(TrackingAct::Edit(e)) => self.tracking_edit(e, i, db),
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
        if i == 0 {
            let Some(l) = store::get_link(db.conn(), m.id, tracker).ok().flatten() else { return };
            let media = if m.kind == 1 { Media::Anime } else { Media::Manga };
            let url = if l.tracking_url.is_empty() { holo_track::api::api(tracker).map(|a| a.entry_url(l.remote_id, media)).unwrap_or_default() } else { l.tracking_url };
            if !url.is_empty() {
                self.cmds.push(AppCmd::OpenInBrowser { url: Secret(url) });
            }
        }
    }

    /// A row of the sheet was tapped.
    fn tracking_edit(&mut self, _e: Edit, _row: usize, _db: &MangaDb) {}

    /// The address a person pasted; it goes to the worker as a secret and is kept nowhere else.
    pub(crate) fn on_tracking_pasted(&mut self, text: String) {
        let t = text.trim().to_string();
        if !t.is_empty() {
            self.on_tracking_return(t);
        }
    }
}
