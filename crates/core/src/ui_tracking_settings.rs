//! Settings > Tracking: a row per list site; once something is
//! signed in the switches and the waiting count appear below. This page and its row in
//! Settings are the only trace of tracking while nothing is signed in.

use super::*;
use holo_track::{store, trackers, Job};

/// What a row of the page does when it is tapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackRowAct {
    Tracker(i32),
    AfterReading,
    PullProgress,
    AfterMarkRead,
    BackupSignIns,
    LinkLibrary,
    ImportFromTracker,
    SyncLog,
}

/// A question asked over the page. Sign out waits for an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrackingQuestion {
    /// Sign out of this tracker; `dropped` updates for it are still waiting.
    SignOut { tracker: i32, dropped: usize },
    /// Turn off this self-hosted switch; `dropped` updates for it are still waiting.
    TurnOff { tracker: i32, dropped: usize },
    /// Remove the title's link to this tracker (the entry on the site stays).
    Remove { tracker: i32 },
    /// Drop an update that is stuck.
    Drop { id: i64 },
}

/// What the tracking alert says: the question, at most one short line, the action's word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackAlert {
    pub title: String,
    pub text: String,
    pub go: &'static str,
}

pub(crate) type TrackRows = Vec<(TrackRowAct, String, String, SetRowKind)>;

use super::ui_tracking::tracker_name_or_empty as name_of;

impl AppState {
    /// The page's rows with what each does. Built again only when something they say changes.
    pub(crate) fn tracking_plan(&self) -> std::rc::Rc<TrackRows> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let t = &self.tracking;
        for a in &t.accounts {
            (a.tracker, &a.name, a.expired).hash(&mut h);
        }
        for id in trackers::known().iter().filter(|id| trackers::self_hosted(**id)) {
            self.tracking_extension_source(*id).hash(&mut h);
        }
        (&t.usable, t.waiting, self.settings.tracking_after_reading, self.settings.tracking_pull_progress, self.settings.tracking_after_mark_read, self.settings.tracking_backup_sign_ins).hash(&mut h);
        self.ui_language().hash(&mut h);
        let key = h.finish();
        if let Some((k, rows)) = t.rows_cache.borrow().as_ref() {
            if *k == key {
                return rows.clone();
            }
        }
        t.rows_built.set(t.rows_built.get() + 1);
        let rows = std::rc::Rc::new(self.build_tracking_plan());
        *t.rows_cache.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    fn build_tracking_plan(&self) -> TrackRows {
        let t = &self.tracking;
        let mut rows: TrackRows = Vec::new();
        for &id in trackers::known() {
            let name = name_of(id);
            if trackers::self_hosted(id) {
                // A switch, shown only while its extension is installed.
                if self.tracking_extension_source(id).is_some() {
                    rows.push((TrackRowAct::Tracker(id), name.to_string(), String::new(), SetRowKind::Toggle(t.accounts.iter().any(|a| a.tracker == id))));
                }
                continue;
            }
            match t.accounts.iter().find(|a| a.tracker == id) {
                Some(a) if a.expired => rows.push((TrackRowAct::Tracker(id), name.to_string(), self.tr("Sign in again").to_string(), SetRowKind::Action(self.tr("Sign in")))),
                Some(a) => {
                    // One short name and the account as its value: the row never wraps.
                    let who = if a.name.is_empty() { self.tr("Signed in").to_string() } else { a.name.clone() };
                    rows.push((TrackRowAct::Tracker(id), name.to_string(), String::new(), SetRowKind::Value(who)));
                }
                None if t.usable.contains(&id) => rows.push((TrackRowAct::Tracker(id), name.to_string(), String::new(), SetRowKind::Action(self.tr("Sign in")))),
                None => {}
            }
        }
        if self.tracking_on() {
            rows.push((
                TrackRowAct::AfterReading,
                self.tr("Update after reading").to_string(),
                String::new(),
                SetRowKind::Toggle(self.settings.tracking_after_reading),
            ));
            rows.push((
                TrackRowAct::AfterMarkRead,
                self.tr("After Mark read").to_string(),
                String::new(),
                SetRowKind::Value(if self.settings.tracking_after_mark_read { self.tr("Always") } else { self.tr("Never") }.to_string()),
            ));
            rows.push((
                TrackRowAct::PullProgress,
                self.tr("Pull read progress").to_string(),
                String::new(),
                SetRowKind::Toggle(self.settings.tracking_pull_progress),
            ));
            rows.push((
                TrackRowAct::BackupSignIns,
                self.tr("Include sign-ins in backups").to_string(),
                String::new(),
                SetRowKind::Toggle(self.settings.tracking_backup_sign_ins),
            ));
            if !self.library_trackers().is_empty() {
                rows.push((TrackRowAct::LinkLibrary, self.tr("Link library").to_string(), String::new(), SetRowKind::Action("")));
            }
            if !self.import_trackers().is_empty() {
                rows.push((TrackRowAct::ImportFromTracker, self.tr("Import from tracker").to_string(), String::new(), SetRowKind::Action("")));
            }
            rows.push((
                TrackRowAct::SyncLog,
                self.tr("Sync log").to_string(),
                String::new(),
                if t.waiting > 0 { SetRowKind::Value(self.tr("{n} waiting").replace("{n}", &t.waiting.to_string())) } else { SetRowKind::Action("") },
            ));
        }
        rows
    }

    /// The page's rows as every settings page gives them: the name, the grey line, the end.
    pub fn tracking_rows(&self) -> Vec<(String, String, SetRowKind)> {
        self.tracking_plan().iter().map(|(_, t, s, k)| (t.clone(), s.clone(), k.clone())).collect()
    }

    /// The list behind row `idx` of Settings → Tracking, if it has one.
    pub(crate) fn tracking_choice_at(&self, idx: usize) -> Option<Choice> {
        matches!(self.tracking_plan().get(idx).map(|r| r.0), Some(TrackRowAct::AfterMarkRead)).then_some(Choice::TrackAfterMarkRead)
    }

    /// A tap on row `idx` of the page.
    pub(crate) fn on_tracking_row(&mut self, idx: usize, db: &MangaDb) {
        let Some(act) = self.tracking_plan().get(idx).map(|r| r.0) else { return };
        match act {
            TrackRowAct::Tracker(id) if trackers::self_hosted(id) => {
                if self.tracking.accounts.iter().any(|a| a.tracker == id) {
                    let dropped = store::queue_items(db.conn()).map(|q| q.iter().filter(|i| i.wish.tracker == id).count()).unwrap_or(0);
                    self.tracking.question = Some(TrackingQuestion::TurnOff { tracker: id, dropped });
                } else {
                    self.tracking_set_switch(id, true, db);
                }
            }
            TrackRowAct::Tracker(id) => match self.tracking.accounts.iter().find(|a| a.tracker == id) {
                Some(a) if !a.expired => {
                    let dropped = holo_track::store::queue_items(db.conn()).map(|q| q.iter().filter(|i| i.wish.tracker == id).count()).unwrap_or(0);
                    self.tracking.question = Some(TrackingQuestion::SignOut { tracker: id, dropped });
                }
                _ => self.tracking_sign_in(id),
            },
            TrackRowAct::AfterReading => {
                self.settings.tracking_after_reading = !self.settings.tracking_after_reading;
                let _ = db.save_settings(&self.settings);
            }
            TrackRowAct::PullProgress => {
                self.settings.tracking_pull_progress = !self.settings.tracking_pull_progress;
                let _ = db.save_settings(&self.settings);
            }
            TrackRowAct::AfterMarkRead => {
                self.settings.tracking_after_mark_read = !self.settings.tracking_after_mark_read;
                let _ = db.save_settings(&self.settings);
            }
            TrackRowAct::BackupSignIns => {
                self.settings.tracking_backup_sign_ins = !self.settings.tracking_backup_sign_ins;
                let _ = db.save_settings(&self.settings);
            }
            TrackRowAct::LinkLibrary => self.open_tracking_link_library(db),
            TrackRowAct::ImportFromTracker => self.open_tracking_import(db),
            TrackRowAct::SyncLog => self.open_tracking_log(db),
        }
    }

    /// Starts a sign-in: the panel shows until the worker answers or the person cancels.
    pub(crate) fn tracking_sign_in(&mut self, tracker: i32) {
        // A site that signs in with a typed name and password asks in the app's own box.
        if trackers::tracker(tracker).is_some_and(|t| t.sign_in == trackers::SignInKind::Password) {
            self.ask_tracker_sign_in(tracker, String::new());
            return;
        }
        self.tracking.signing_in = Some(tracker);
        self.tracking.sign_in_failed = None;
        self.cmds.push(AppCmd::Tracking(Job::SignIn { tracker }));
    }

    /// The question as an alert: title, at most one short line, and the red action's word.
    pub fn tracking_alert(&self) -> Option<TrackAlert> {
        Some(match self.tracking.question.as_ref()? {
            TrackingQuestion::SignOut { tracker, dropped } => TrackAlert {
                title: format!("Sign out of {}?", name_of(*tracker)),
                text: match *dropped {
                    0 => String::new(),
                    1 => self.tr("1 waiting update dropped").into(),
                    n => self.tr("{n} waiting updates dropped").replace("{n}", &n.to_string()),
                },
                go: self.tr("Sign out"),
            },
            TrackingQuestion::TurnOff { tracker, dropped } => TrackAlert {
                title: format!("Turn off {}?", name_of(*tracker)),
                text: match *dropped {
                    0 => String::new(),
                    1 => self.tr("1 waiting update dropped").into(),
                    n => self.tr("{n} waiting updates dropped").replace("{n}", &n.to_string()),
                },
                go: self.tr("Turn off"),
            },
            TrackingQuestion::Drop { .. } => TrackAlert { title: self.tr("Drop this update?").into(), text: String::new(), go: self.tr("Drop") },
            TrackingQuestion::Remove { tracker } => TrackAlert {
                title: format!("Remove the {} link?", name_of(*tracker)),
                // A server has no entry of ours to leave behind: only the link goes.
                text: if trackers::self_hosted(*tracker) { String::new() } else { format!("The entry stays on {}.", name_of(*tracker)) },
                go: self.tr("Remove"),
            },
        })
    }

    /// Where the alert's box and its two buttons stand, Cancel then the action.
    pub fn tracking_alert_rects(&self) -> Option<(Rect, [Rect; 2])> {
        let a = self.tracking_alert()?;
        Some(self.alert_rects_titled(&a.title, &a.text, 2))
    }

    /// A tap while the alert is up: the action does it, Cancel or a touch outside closes it.
    pub(crate) fn tracking_alert_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some((b, [cancel, go])) = self.tracking_alert_rects() else { return };
        if b.contains(x, y) && !cancel.contains(x, y) && !go.contains(x, y) {
            return;
        }
        self.tracking_answer(if go.contains(x, y) { 0 } else { 1 }, db);
    }

    /// An answer to the question: 0 signs out, anything else leaves it be.
    pub(crate) fn tracking_answer(&mut self, answer: usize, db: &MangaDb) {
        match self.tracking.question.take() {
            Some(TrackingQuestion::SignOut { tracker, .. }) if answer == 0 => self.cmds.push(AppCmd::Tracking(Job::SignOut { tracker })),
            Some(TrackingQuestion::TurnOff { tracker, .. }) if answer == 0 => self.tracking_set_switch(tracker, false, db),
            Some(TrackingQuestion::Remove { tracker }) if answer == 0 => self.tracking_remove_link(tracker, db),
            Some(TrackingQuestion::Drop { id }) if answer == 0 => {
                let _ = store::drop_item(db.conn(), id);
                self.cmds.push(AppCmd::Tracking(Job::DropItem { id }));
                self.refresh_tracking_log(db);
            }
            _ => {}
        }
    }
}
