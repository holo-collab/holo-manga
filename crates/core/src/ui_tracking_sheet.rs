//! The sheets and panels tracking opens over a page. This part holds the sign-in panel and the
//! sign-out question: their rows, where they stand and what a tap on them does. They stand as
//! a sheet along the bottom on a phone and a panel in the middle on a wide window, and go
//! through the shared list part like every other list.

use super::glass_parts as gp;
use super::*;
use holo_track::Job;

/// What a row of the panel does when it is tapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackingAct {
    /// Asks for the address the browser ended on (a computer only).
    Paste,
    /// Ends the attempt and closes the panel.
    Cancel,
    /// One of a question's answers, by place.
    Answer(usize),
}

/// One row of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackingRow {
    pub name: String,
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
        TrackingRow { name: name.into(), sentence: true, error: false, waiting: false, act: None }
    }

    fn button(name: &str, act: TrackingAct) -> Self {
        TrackingRow { name: name.to_string(), sentence: false, error: false, waiting: false, act: Some(act) }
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

/// The width of the panel on a wide window: room for the Paste row on one line.
const PANEL_W_DP: f32 = 440.0;

/// The words of the address prompt a computer opens from the Paste row.
pub const PASTE_TITLE: &str = "Paste the address";
pub const PASTE_ROW: &str = "Paste the address your browser ended on";

fn tracker_title(id: i32) -> String {
    holo_track::tracker(id).map_or_else(|| "Sign in".to_string(), |t| t.name.to_string())
}

impl AppState {
    /// The panel that is open, if one is. A question comes first; then a sign-in going on or
    /// one that failed.
    pub fn tracking_panel(&self) -> Option<TrackingPanel> {
        let t = &self.tracking;
        if let Some((sentence, answers)) = self.tracking_question() {
            let id = match t.question.as_ref()? {
                TrackingQuestion::SignOut { tracker, .. } => *tracker,
            };
            let mut rows = vec![TrackingRow::sentence(sentence)];
            rows.extend(answers.iter().enumerate().map(|(i, a)| TrackingRow::button(a, TrackingAct::Answer(i))));
            return Some(TrackingPanel { kind: ModalKind::TrackQuestion, title: tracker_title(id), rows });
        }
        if let Some((id, why)) = t.sign_in_failed.as_ref() {
            let mut row = TrackingRow::sentence(format!("Could not sign in: {why}"));
            row.error = true;
            return Some(TrackingPanel { kind: ModalKind::TrackSignIn, title: tracker_title(*id), rows: vec![row, TrackingRow::button("Cancel", TrackingAct::Cancel)] });
        }
        let id = t.signing_in?;
        let mut wait = TrackingRow::sentence("Finish signing in in your browser");
        wait.waiting = true;
        let mut rows = vec![wait];
        if self.desktop {
            rows.push(TrackingRow::button(PASTE_ROW, TrackingAct::Paste));
        }
        rows.push(TrackingRow::button("Cancel", TrackingAct::Cancel));
        Some(TrackingPanel { kind: ModalKind::TrackSignIn, title: tracker_title(id), rows })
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
            let h = gp::list_chrome_dp(false) * d + body;
            (Rect::new((self.width - w) * 0.5, ((self.height - h) * 0.5).max(0.0), w, h), false)
        } else {
            let w = (self.width - 2.0 * gp::SHEET_SIDE_DP * d).min(520.0 * d).max(1.0);
            let h = gp::list_chrome_dp(true) * d + body;
            (Rect::new((self.width - w) * 0.5, self.sheet_bottom() - h, w, h), true)
        };
        let f = gp::list_frame(panel, sheet, d);
        Some((p.kind, TrackingLayout { panel, bar: f.bar, head: f.head, list: f.list, row_h }))
    }

    /// Row `i` of the open panel.
    pub fn tracking_row_rect(&self, i: usize) -> Option<Rect> {
        let (_, l) = self.tracking_sheet_layout()?;
        Some(Rect::new(l.panel.x, l.list.y + i as f32 * l.row_h, l.panel.w, l.row_h))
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
        if self.tracking.question.take().is_none() {
            self.tracking_cancel_sign_in();
        }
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
        let _ = db;
        if y < l.list.y {
            return true;
        }
        let i = ((y - l.list.y) / l.row_h).floor() as usize;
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
            None => {}
        }
        true
    }

    /// The address a person pasted; it goes to the worker as a secret and is kept nowhere else.
    pub(crate) fn on_tracking_pasted(&mut self, text: String) {
        let t = text.trim().to_string();
        if !t.is_empty() {
            self.on_tracking_return(t);
        }
    }
}
