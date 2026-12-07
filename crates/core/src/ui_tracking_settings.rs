//! Settings > Tracking: a row per list site; once something is
//! signed in the switches and the waiting count appear below. This page and its row in
//! Settings are the only trace of tracking while nothing is signed in.

use super::*;
use holo_track::{trackers, Job};

/// What a row of the page does when it is tapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackRowAct {
    Tracker(i32),
    AfterReading,
    AfterMarkRead,
    Waiting,
}

/// A question asked over the page. Sign out waits for an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrackingQuestion {
    /// Sign out of this tracker; `dropped` updates for it are still waiting.
    SignOut { tracker: i32, dropped: usize },
    /// Remove the title's link to this tracker (the entry on the site stays).
    Remove { tracker: i32 },
}

pub(crate) type TrackRows = Vec<(TrackRowAct, String, String, SetRowKind)>;

fn name_of(id: i32) -> &'static str {
    trackers::tracker(id).map_or("", |t| t.name)
}

impl AppState {
    /// The page's rows with what each does. Built again only when something they say changes.
    pub(crate) fn tracking_plan(&self) -> std::rc::Rc<TrackRows> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let t = &self.tracking;
        for a in &t.accounts {
            (a.tracker, &a.name, a.expired).hash(&mut h);
        }
        (&t.usable, t.waiting, self.settings.tracking_after_reading, self.settings.tracking_after_mark_read).hash(&mut h);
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
            match t.accounts.iter().find(|a| a.tracker == id) {
                Some(a) if a.expired => rows.push((TrackRowAct::Tracker(id), name.to_string(), "Sign in again".to_string(), SetRowKind::Action("Sign in"))),
                Some(a) => {
                    let who = if a.name.is_empty() { format!("{name} · signed in") } else { format!("{name} · signed in as {}", a.name) };
                    rows.push((TrackRowAct::Tracker(id), who, String::new(), SetRowKind::Action("")));
                }
                None if t.usable.contains(&id) => rows.push((TrackRowAct::Tracker(id), name.to_string(), String::new(), SetRowKind::Action("Sign in"))),
                None => {}
            }
        }
        if self.tracking_on() {
            rows.push((
                TrackRowAct::AfterReading,
                "Update after reading".to_string(),
                String::new(),
                SetRowKind::Toggle(self.settings.tracking_after_reading),
            ));
            rows.push((
                TrackRowAct::AfterMarkRead,
                "After Mark read".to_string(),
                String::new(),
                SetRowKind::Value(if self.settings.tracking_after_mark_read { "Always" } else { "Never" }.to_string()),
            ));
            if t.waiting > 0 {
                rows.push((TrackRowAct::Waiting, format!("Waiting updates: {}", t.waiting), String::new(), SetRowKind::Action("Retry")));
            }
        }
        rows
    }

    /// The page's rows as every settings page gives them: the name, the grey line, the end.
    pub fn tracking_rows(&self) -> Vec<(String, String, SetRowKind)> {
        self.tracking_plan().iter().map(|(_, t, s, k)| (t.clone(), s.clone(), k.clone())).collect()
    }

    /// A tap on row `idx` of the page.
    pub(crate) fn on_tracking_row(&mut self, idx: usize, db: &MangaDb) {
        let Some(act) = self.tracking_plan().get(idx).map(|r| r.0) else { return };
        match act {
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
            TrackRowAct::AfterMarkRead => {
                self.settings.tracking_after_mark_read = !self.settings.tracking_after_mark_read;
                let _ = db.save_settings(&self.settings);
            }
            TrackRowAct::Waiting => self.cmds.push(AppCmd::Tracking(Job::RetryNow)),
        }
    }

    /// Starts a sign-in: the panel shows until the worker answers or the person cancels.
    pub(crate) fn tracking_sign_in(&mut self, tracker: i32) {
        self.tracking.signing_in = Some(tracker);
        self.cmds.push(AppCmd::Tracking(Job::SignIn { tracker }));
    }

    /// The sign-out question's words and answers, while it is open.
    pub fn tracking_question(&self) -> Option<(String, [&'static str; 2])> {
        match self.tracking.question.as_ref()? {
            TrackingQuestion::SignOut { tracker, dropped } => {
                let mut s = format!("Sign out of {}?", name_of(*tracker));
                if *dropped > 0 {
                    s.push_str(&format!(" {dropped} waiting update{} will be dropped.", if *dropped == 1 { "" } else { "s" }));
                }
                Some((s, ["Sign out", "Cancel"]))
            }
            TrackingQuestion::Remove { tracker } => Some((format!("Remove the {} link? The entry stays on {}.", name_of(*tracker), name_of(*tracker)), ["Remove", "Cancel"])),
        }
    }

    /// An answer to the question: 0 signs out, anything else leaves it be.
    pub(crate) fn tracking_answer(&mut self, answer: usize, db: &MangaDb) {
        match self.tracking.question.take() {
            Some(TrackingQuestion::SignOut { tracker, .. }) if answer == 0 => self.cmds.push(AppCmd::Tracking(Job::SignOut { tracker })),
            Some(TrackingQuestion::Remove { tracker }) if answer == 0 => self.tracking_remove_link(tracker, db),
            _ => {}
        }
    }
}
