//! Tracking inside the app: which titles send updates to a list site, when, and what the
//! worker's answers do here. Everything in this file is dead while no tracker is signed in:
//! no command is made, nothing is written to the waiting list, nothing is shown.

use super::*;
use crate::model::TrackLink;
use holo_track::queue::progress_for;
use holo_track::store::{self, Field, LogResult, LogRow, Wish};
use holo_track::{Event, Job, Media, Token};
use std::path::{Path, PathBuf};

/// One signed-in list site.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackerAccount {
    pub tracker: i32,
    /// The name the site knows the person by.
    pub name: String,
    /// The sign-in ran out and the person has to sign in again.
    pub expired: bool,
}

/// What the app knows about tracking. Empty (and costing nothing) until a tracker is signed in.
#[derive(Default)]
pub struct TrackingState {
    pub data_dir: Option<PathBuf>,
    pub accounts: Vec<TrackerAccount>,
    /// The trackers this build can sign in to.
    pub usable: Vec<i32>,
    /// Updates waiting to be sent, as the worker last said.
    pub waiting: usize,
    /// The tracker a sign-in is going on for.
    pub signing_in: Option<i32>,
    /// What the sign-in panel says when it failed, until the person cancels.
    pub sign_in_failed: Option<(i32, String)>,
    /// A question over the page (sign out).
    pub question: Option<crate::ui::TrackingQuestion>,
    /// The title's tracking sheet, while it is open.
    pub sheet: Option<crate::ui::TrackingSheet>,
    /// The number on the title's Tracking row, counted when its More list opens.
    pub more_count: usize,
    /// The search that links the open title, while it is open.
    pub search: Option<crate::ui::TrackingSearch>,
    /// Counts the searches, so an answer to an old one is told from the new one's.
    pub ticket: u64,
    /// The row whose typed answer the open question waits for.
    pub editing: Option<crate::ui::Edit>,
    /// What the open picker needs to word itself: the link, the score format, the first read.
    pub picker_link: Option<crate::model::TrackLink>,
    pub picker_format: Option<holo_track::ScoreFormat>,
    pub picker_first_read: Option<i64>,
    /// How many times the Tracking page's rows were built, and the rows as last built.
    pub rows_built: std::cell::Cell<u32>,
    /// The Sync log's source and the Link library's state, while their pages are open, and the
    /// rows of the open page as last built.
    pub log_src: crate::ui::LogSource,
    pub library: Option<crate::ui::LinkLibrary>,
    /// Import-from-tracker page state, while `Screen::TrackingImport` is open.
    pub import: Option<crate::ui::TrackerImportState>,
    /// Pending imported remote entry waiting for the user to add its title from extensions.
    pub pending_import: Option<holo_track::RemoteListItem>,
    /// `(manga_id, tracker_id)` pairs already attempted for auto cross-linking this session.
    pub cross_link_attempted: HashSet<(i64, i32)>,
    /// Last remote progress refresh timestamp (ms) per `manga_id` to debounce refreshes.
    pub refreshed_at: HashMap<i64, i64>,
    /// Cached alternate titles per `manga_id` from linked trackers & cached third-party metadata.
    pub alt_titles_by_manga: HashMap<i64, Vec<String>>,
    pub(crate) page: std::cell::RefCell<Option<std::rc::Rc<crate::ui::PageView>>>,
    pub(crate) rows_cache: std::cell::RefCell<Option<(u64, std::rc::Rc<crate::ui::ui_tracking_settings::TrackRows>)>>,
}

pub(crate) fn media_of(m: &MangaItem) -> Media {
    match m.kind {
        1 => Media::Anime,
        2 => Media::Novel,
        _ => Media::Manga,
    }
}

pub(crate) fn tracker_name(id: i32) -> &'static str {
    holo_track::tracker(id).map_or("the list site", |t| t.name)
}

pub(crate) fn tracker_name_or_empty(id: i32) -> &'static str {
    holo_track::tracker(id).map_or("", |t| t.name)
}

/// What the first box of a password sign-in is called: "Email" (Kitsu) or "Username".
fn sign_in_name_word(tracker: i32) -> &'static str {
    if tracker == holo_track::trackers::KITSU { "Email" } else { "Username" }
}

impl AppState {
    /// Opens the name-then-password box of a password site, with `error` as its red line.
    pub(crate) fn ask_tracker_sign_in(&mut self, tracker: i32, error: String) {
        self.cmds.push(AppCmd::PromptTrackerSignIn { tracker, name: tracker_name(tracker).to_string(), user_hint: sign_in_name_word(tracker).to_string(), error });
    }

    /// The box was answered: the name and password go to the worker as secrets and the
    /// "Signing in" panel opens. An empty field asks again, with no request.
    pub fn on_tracker_sign_in_answer(&mut self, tracker: i32, user: String, password: String) {
        if user.is_empty() || password.is_empty() {
            self.ask_tracker_sign_in(tracker, String::new());
            return;
        }
        self.tracking.signing_in = Some(tracker);
        self.tracking.sign_in_failed = None;
        self.cmds.push(AppCmd::Tracking(Job::SignInPassword { tracker, user: Token::new(user), password: Token::new(password) }));
    }

    /// The installed sources of the extension a self-hosted tracker works through.
    pub(crate) fn tracking_hosted_sources(&self, tracker: i32) -> Vec<i64> {
        let Some(pkg) = holo_track::tracker(tracker).and_then(|t| t.extension_pkg) else { return Vec::new() };
        self.sources.iter().filter(|s| s.pkg_name == pkg && s.kind == 0).map(|s| s.id).collect()
    }

    /// The source of the extension behind a self-hosted tracker, None while it is not installed.
    pub fn tracking_extension_source(&self, tracker: i32) -> Option<i64> {
        self.tracking_hosted_sources(tracker).first().copied()
    }

    /// The self-hosted trackers whose switch is on.
    fn tracking_switches_on(&self) -> Vec<i32> {
        holo_track::known().iter().copied().filter(|t| holo_track::self_hosted(*t) && self.tracking.accounts.iter().any(|a| a.tracker == *t)).collect()
    }

    /// A title's address made whole with the address of the source it comes from: a short one
    /// ("/api/v1/series/1") is joined to the source's own, and Suwayomi's is its server and
    /// "/manga/" and the title's number.
    pub(crate) fn tracking_hosted_address(&self, tracker: i32, source_id: i64, url: &str) -> String {
        let base = self.sources.iter().find(|s| s.id == source_id).map_or("", |s| s.base_url.trim_end_matches('/'));
        if url.starts_with("http://") || url.starts_with("https://") || base.is_empty() {
            return url.to_string();
        }
        let last = url.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        if tracker == holo_track::trackers::SUWAYOMI && !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
            return format!("{base}/manga/{last}");
        }
        format!("{base}{}{url}", if url.starts_with('/') { "" } else { "/" })
    }

    /// Turns a self-hosted switch on (the account file with no token, then one match for each library
    /// title of the extension that has no link yet) or off (the worker removes the file and drops
    /// what waits; links stay as data).
    pub(crate) fn tracking_set_switch(&mut self, tracker: i32, on: bool, db: &MangaDb) {
        if !holo_track::self_hosted(tracker) {
            return;
        }
        if !on {
            self.cmds.push(AppCmd::Tracking(Job::SignOut { tracker }));
            return;
        }
        if self.tracking_extension_source(tracker).is_none() {
            return;
        }
        if let Some(dir) = self.tracking.data_dir.clone() {
            let a = holo_track::accounts::Account { tracker, token: Token::new(String::new()), renew: None, expires_ms: 0, expired: false, user: String::new(), client: None };
            if holo_track::accounts::save_account(&dir, &a).is_err() {
                self.toast(crate::i18n::interpolate(self.tr("Could not turn on {name}"), &[("name", tracker_name(tracker))]));
                return;
            }
        }
        self.tracking.accounts.retain(|a| a.tracker != tracker);
        self.tracking.accounts.push(TrackerAccount { tracker, name: String::new(), expired: false });
        let hosted = self.tracking_hosted_sources(tracker);
        let mut titles: Vec<i64> = db
            .list_library(None, "", 0)
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.in_library && !m.is_private && hosted.contains(&m.source_id))
            .filter(|m| store::get_link(db.conn(), m.id, tracker).ok().flatten().is_none())
            .map(|m| m.id)
            .collect();
        titles.sort_unstable();
        for manga_id in titles {
            self.cmds.push(AppCmd::Tracking(Job::MatchExtension { manga_id, tracker }));
        }
    }

    /// A title joined the library: for each self-hosted switch that is on and whose extension the
    /// title comes from, and where it has no link yet, one match. Also completes any pending
    /// tracker-list import by auto-linking and syncing remote progress.
    pub(crate) fn tracking_after_library_add(&mut self, manga_id: i64, db: &MangaDb) {
        self.apply_pending_import(manga_id, db);
        let on = self.tracking_switches_on();
        if on.is_empty() {
            return;
        }
        let Ok(Some(m)) = db.get_manga_by_id(manga_id) else { return };
        if m.is_private || m.kind == 1 {
            return;
        }
        for tracker in on {
            if self.tracking_hosted_sources(tracker).contains(&m.source_id) && store::get_link(db.conn(), m.id, tracker).ok().flatten().is_none() {
                self.cmds.push(AppCmd::Tracking(Job::MatchExtension { manga_id, tracker }));
            }
        }
    }

    /// Loads cached alternate titles for all tracked manga from SQLite for synonym-assisted migration.
    pub(crate) fn refresh_alt_titles_cache(&mut self, db: &MangaDb) {
        if let Ok(map) = store::alt_titles_all(db.conn()) {
            for (mid, alts) in map {
                let entry = self.tracking.alt_titles_by_manga.entry(mid).or_default();
                for a in alts {
                    if !entry.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                        entry.push(a);
                    }
                }
            }
        }
        for (mid, alts) in db.list_all_third_party_meta_titles() {
            let entry = self.tracking.alt_titles_by_manga.entry(mid).or_default();
            for a in alts {
                if !entry.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                    entry.push(a);
                }
            }
        }
    }

    /// Ordered search queries for migrating `manga`: primary title first, followed by an
    /// edition-stripped base title (if different), then deduplicated alternate titles/synonyms
    /// from linked trackers, cached third-party metadata, and embedded description aliases
    /// (preferring Latin/English titles first).
    pub fn migration_queries_for(&self, manga: &MangaItem) -> Vec<String> {
        let mut out = vec![manga.title.clone()];
        let mut seen_norm = vec![ui_bulk_migrate::normalise(&manga.title)];

        let push_unique = |cand: &str, target: &mut Vec<String>, seen: &mut Vec<String>| {
            let trimmed = cand.trim();
            if trimmed.is_empty() {
                return;
            }
            let norm = ui_bulk_migrate::normalise(trimmed);
            if norm.is_empty() || seen.iter().any(|s| s == &norm) {
                return;
            }
            seen.push(norm);
            target.push(trimmed.to_string());
        };

        // If the primary title carries a format/edition suffix like `(Official)` or `(LN)`,
        // immediately queue the clean base title so sites without the tag match cleanly.
        let stripped = ui_bulk_migrate::strip_edition_tags(&manga.title);
        if stripped.chars().count() >= 3 {
            push_unique(&stripped, &mut out, &mut seen_norm);
        }

        let mut latin = Vec::new();
        let mut other = Vec::new();
        let mut collect = |cand: &str| {
            let trimmed = cand.trim();
            if trimmed.is_empty() {
                return;
            }
            let norm = ui_bulk_migrate::normalise(trimmed);
            if norm.is_empty() || seen_norm.iter().any(|s| s == &norm) {
                return;
            }
            seen_norm.push(norm);
            if trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
                latin.push(trimmed.to_string());
            } else {
                other.push(trimmed.to_string());
            }
        };

        if let Some(alts) = self.tracking.alt_titles_by_manga.get(&manga.id) {
            for a in alts {
                collect(a);
            }
        }
        for a in holo_track::extras::extract_alt_titles_from_description(&manga.description) {
            collect(&a);
        }

        let cap = 5usize.saturating_sub(out.len());
        out.extend(latin.into_iter().chain(other).take(cap));
        out
    }

    /// Uses stored cross-tracker IDs (e.g. `mal_id`, `anilist_id`, `kitsu_id`) to automatically
    /// link any other signed-in cloud trackers for `manga_id` without manual searching.
    pub(crate) fn maybe_auto_cross_link(&mut self, manga_id: i64, media: Media, db: &MangaDb) {
        let Ok(cids) = store::cross_ids_for_manga(db.conn(), manga_id) else { return };
        if cids.is_empty() {
            return;
        }
        let existing: Vec<i32> = store::list_links(db.conn(), manga_id).unwrap_or_default().into_iter().map(|l| l.tracker_id).collect();
        let mut targets = Vec::new();
        for acct in &self.tracking.accounts {
            if acct.expired || holo_track::self_hosted(acct.tracker) || existing.contains(&acct.tracker) {
                continue;
            }
            if !holo_track::tracker(acct.tracker).is_some_and(|t| t.media.contains(&media)) {
                continue;
            }
            if let Some((remote_id, via_mal)) = cids.target_for(acct.tracker) {
                if self.tracking.cross_link_attempted.insert((manga_id, acct.tracker)) {
                    targets.push((acct.tracker, remote_id, via_mal));
                }
            }
        }
        if !targets.is_empty() {
            self.cmds.push(AppCmd::Tracking(Job::CrossLink { manga_id, media, targets }));
        }
    }

    /// Requests fresh remote progress for all cloud trackers linked to `manga` (debounced to 60 s).
    pub(crate) fn maybe_refresh_title_links(&mut self, manga: &MangaItem, db: &MangaDb) {
        if !self.tracking_on() || manga.is_private {
            return;
        }
        let links = self.tracking_links_for(manga, db);
        if !links.iter().any(|l| !holo_track::self_hosted(l.tracker_id)) {
            return;
        }
        let now = self.tracking_now();
        if self.tracking.refreshed_at.get(&manga.id).is_some_and(|&t| now.saturating_sub(t) < 60_000) {
            return;
        }
        self.tracking.refreshed_at.insert(manga.id, now);
        self.cmds.push(AppCmd::Tracking(Job::RefreshLinks { manga_id: manga.id, media: media_of(manga) }));
    }

    /// Handles a fresh remote entry pulled from a linked tracker (two-way progress sync).
    pub(crate) fn on_tracking_link_refreshed(&mut self, manga_id: i64, tracker: i32, progress: i32, db: &MangaDb) {
        let Ok(Some(m)) = db.get_manga_by_id(manga_id) else { return };
        let Some(link) = store::get_link(db.conn(), manga_id, tracker).ok().flatten() else { return };
        let chapters = db.list_chapters(manga_id).unwrap_or_default();
        let local = chapters
            .iter()
            .filter(|c| c.read)
            .map(|c| Self::tracking_number(c))
            .filter(|n| *n > 0.0)
            .map(|n| n.floor() as i32)
            .max()
            .unwrap_or(0);
        let upto = (progress + link.episode_offset) as f32;
        if progress <= local {
            return;
        }
        if self.settings.tracking_pull_progress {
            let ids: Vec<i64> = chapters
                .iter()
                .filter(|c| !c.read && Self::tracking_number(c) > 0.0 && Self::tracking_number(c) <= upto + 0.001)
                .map(|c| c.id)
                .collect();
            if !ids.is_empty() {
                let _ = db.set_chapters_read(&ids, true);
                if self.detail_manga.as_ref().is_some_and(|d| d.id == manga_id) {
                    self.detail_chapters = db.list_chapters(manga_id).unwrap_or_else(|_| self.detail_chapters.clone());
                }
                self.reload_library(db);
                self.maybe_auto_sync(db);
                let tmpl = if m.kind == 1 {
                    self.tr("Synced up to Ep. {n} from {tracker}")
                } else {
                    self.tr("Synced up to Ch. {n} from {tracker}")
                };
                self.toast(crate::i18n::interpolate(tmpl, &[("n", &progress.to_string()), ("tracker", tracker_name(tracker))]));
            }
            return;
        }
        if let Some(s) = self.tracking.sheet.as_mut().filter(|s| s.manga_id == manga_id) {
            s.list_ahead.retain(|(t, _)| *t != tracker);
            s.list_ahead.push((tracker, progress));
        }
        self.rebuild_tracking_sheet(db);
    }

    /// Completes a 1-tap tracker-list import when the user adds the searched title to their library.
    fn apply_pending_import(&mut self, manga_id: i64, db: &MangaDb) {
        let Some(item) = self.tracking.pending_import.clone() else { return };
        let Ok(Some(m)) = db.get_manga_by_id(manga_id) else { return };
        if m.is_private || (m.kind == 1) != (item.media == 1) {
            return;
        }
        // Match against primary title or any alternate title of the imported remote item.
        let mut best = title_match(&item.title, &m.title);
        for alt in &item.alt_titles {
            best = best.max(title_match(alt, &m.title));
        }
        if best < 0.45 {
            return;
        }
        self.tracking.pending_import = None;
        let media = item.media_enum();
        let status_code = item
            .status_enum()
            .and_then(|s| holo_track::status_code(item.tracker_id, s))
            .unwrap_or(0);
        let l = TrackLink {
            tracker_id: item.tracker_id,
            remote_id: item.remote_id,
            title: item.title.clone(),
            last_chapter_read: item.progress as f32,
            total_chapters: item.total,
            score: item.score,
            status: status_code,
            tracking_url: item.url.clone(),
            synced_at: self.tracking_now(),
            ..Default::default()
        };
        if store::save_link(db.conn(), manga_id, &l).is_ok() {
            let _ = store::save_link_meta(db.conn(), manga_id, item.tracker_id, &item.alt_titles, &item.cross_ids);
            self.refresh_alt_titles_cache(db);
            self.maybe_auto_cross_link(manga_id, media, db);
            if item.progress > 0 {
                let ids: Vec<i64> = db
                    .list_chapters(manga_id)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| !c.read && Self::tracking_number(c) > 0.0 && Self::tracking_number(c) <= item.progress as f32 + 0.001)
                    .map(|c| c.id)
                    .collect();
                if !ids.is_empty() {
                    let _ = db.set_chapters_read(&ids, true);
                    if self.detail_manga.as_ref().is_some_and(|d| d.id == manga_id) {
                        self.detail_chapters = db.list_chapters(manga_id).unwrap_or_else(|_| self.detail_chapters.clone());
                    }
                    self.reload_library(db);
                    self.maybe_auto_sync(db);
                }
                let tmpl = if item.media == 1 {
                    self.tr("Linked & synced up to Ep. {n}")
                } else {
                    self.tr("Linked & synced up to Ch. {n}")
                };
                self.toast(crate::i18n::interpolate(tmpl, &[("n", &item.progress.to_string())]));
            } else {
                self.toast(crate::i18n::interpolate(self.tr("Linked on {tracker}"), &[("tracker", tracker_name(item.tracker_id))]));
            }
            self.refresh_tracking_count(db);
        }
    }

    /// A title moved to another source: its self-hosted links stay only where the new title is from
    /// the same extension, with the new title's address; the rest are removed. Runs whether or not
    /// anything is switched on (it only tidies the links the move copied) and sends nothing.
    pub(crate) fn tracking_after_migration(&mut self, new_manga_id: i64, db: &MangaDb) {
        let Ok(Some(m)) = db.get_manga_by_id(new_manga_id) else { return };
        let keep: Vec<(i32, String)> = holo_track::known()
            .iter()
            .copied()
            .filter(|t| holo_track::self_hosted(*t) && self.tracking_hosted_sources(*t).contains(&m.source_id))
            .map(|t| (t, self.tracking_hosted_address(t, m.source_id, &m.url)))
            .collect();
        let _ = store::fix_self_hosted_links(db.conn(), new_manga_id, &keep);
    }

    /// True only when a tracker is signed in.
    pub fn tracking_on(&self) -> bool {
        !self.tracking.accounts.is_empty()
    }

    /// Reads which trackers are signed in from the account files (no thread, no network) and
    /// how many updates wait. Starts the worker only when there is something to do for one.
    pub fn on_tracking_start(&mut self, data_dir: &Path, usable: Vec<i32>, db: &MangaDb) {
        self.tracking.data_dir = Some(data_dir.to_path_buf());
        self.tracking.usable = usable;
        self.tracking.accounts = holo_track::accounts::load_accounts(data_dir)
            .into_iter()
            .map(|a| TrackerAccount {
                tracker: a.tracker,
                name: db.get_setting(&format!("tracking_name_{}", a.tracker)).unwrap_or_default(),
                expired: a.expired,
            })
            .collect();
        self.tracking.waiting = store::waiting(db.conn()).unwrap_or(0);
        self.refresh_alt_titles_cache(db);
        if self.tracking_on() && self.tracking.waiting > 0 {
            self.cmds.push(AppCmd::Tracking(Job::Poke));
            self.cmds.push(AppCmd::ScheduleTrackingJob { on: true });
        }
    }

    /// What the worker says. Only comes while a worker runs, which is only while signed in or
    /// signing in.
    pub fn on_tracking_event(&mut self, ev: Event, db: &MangaDb) {
        // The pages read the news that is about them (a copy only for those).
        let sheet_news = matches!(ev, Event::SignedIn { .. } | Event::SignedOut { .. } | Event::NeedsSignIn { .. } | Event::Waiting { .. });
        let for_pages = matches!(ev, Event::Matched { .. } | Event::MatchDone | Event::MatchFailed { .. } | Event::Changed { .. } | Event::Waiting { .. }).then(|| ev.clone());
        match ev {
            Event::SignedIn { tracker, name, score } => {
                let _ = db.set_setting(&format!("tracking_name_{tracker}"), &name);
                let _ = db.set_setting(&format!("tracking_score_{tracker}"), &format!("{score:?}"));
                self.tracking.accounts.retain(|a| a.tracker != tracker);
                self.tracking.accounts.push(TrackerAccount { tracker, name: name.clone(), expired: false });
                self.tracking.signing_in = None;
                self.tracking.sign_in_failed = None;
                self.toast(crate::i18n::interpolate(self.tr("Signed in to {tracker} as {name}"), &[("tracker", tracker_name(tracker)), ("name", &name)]));
            }
            Event::SignInFailed { tracker, why } => {
                // The panel says why, in its own words, until the person closes it.
                self.tracking.signing_in = None;
                self.tracking.sign_in_failed = Some((tracker, why));
            }
            Event::SignInRefused { tracker } => {
                // The panel closes and the box comes back with one red line.
                self.tracking.signing_in = None;
                self.tracking.sign_in_failed = None;
                let msg = if sign_in_name_word(tracker) == "Email" {
                    self.tr("Wrong email or password")
                } else {
                    self.tr("Wrong username or password")
                };
                self.ask_tracker_sign_in(tracker, msg.into());
            }
            Event::NeedsSignIn { tracker } => {
                if let Some(a) = self.tracking.accounts.iter_mut().find(|a| a.tracker == tracker) {
                    a.expired = true;
                }
            }
            Event::SignedOut { tracker, dropped } => {
                self.tracking.accounts.retain(|a| a.tracker != tracker);
                let mut msg = if holo_track::self_hosted(tracker) { format!("Turned off {}", tracker_name(tracker)) } else { format!("Signed out of {}", tracker_name(tracker)) };
                if dropped > 0 {
                    msg.push_str(&format!(". {dropped} waiting update{} dropped", if dropped == 1 { "" } else { "s" }));
                }
                self.toast(msg);
            }
            Event::Waiting { count } => {
                if count != self.tracking.waiting {
                    self.tracking.waiting = count;
                    self.cmds.push(AppCmd::ScheduleTrackingJob { on: count > 0 });
                }
            }
            Event::OpenAddress { address, .. } => {
                self.cmds.push(AppCmd::OpenInBrowser { url: Secret(address.expose().to_string()) });
            }
            Event::Found { ticket, tracker, results } => self.on_tracking_found(ticket, tracker, results),
            Event::Looked { manga_id, tracker, found, entry } => {
                self.on_tracking_looked(manga_id, tracker, found, entry, db);
                self.on_tracking_library_linked(manga_id, true);
            }
            Event::LookFailed { manga_id, tracker, why } => {
                self.on_tracking_look_failed(manga_id, tracker, why);
                self.on_tracking_library_linked(manga_id, false);
            }
            Event::LinkRefreshed { manga_id, tracker, progress, .. } => {
                self.on_tracking_link_refreshed(manga_id, tracker, progress, db);
            }
            Event::UserList { ticket, tracker, media, results } => {
                self.on_tracking_user_list(ticket, tracker, media, results, db);
            }
            Event::TitleMeta { ticket, manga_id, result } => {
                self.on_title_meta_loaded(ticket, manga_id, result, db);
            }
            Event::MigrateMeta { manga_id, result } => {
                self.on_migrate_meta_loaded(manga_id, result, db);
            }
            Event::AiringSchedule { ticket, result } => {
                self.on_airing_schedule_loaded(ticket, result, db);
            }
            Event::Discover { ticket, kind, media, page, result } => {
                self.on_discover_loaded(ticket, kind, media, page, result, db);
            }
            Event::Changed { .. } => self.rebuild_tracking_sheet(db),
            _ => {}
        }
        self.refresh_tracking_count(db);
        if sheet_news {
            self.rebuild_tracking_sheet(db);
        }
        if let Some(e) = for_pages {
            self.tracking_page_event(&e, db);
        }
        if !self.tracking_on() && matches!(self.screen, Screen::TrackingLog | Screen::TrackingLinkLibrary | Screen::TrackingImport) {
            self.handle_back(db);
        }
    }

    /// A sign-in address came back (the phone's link, a pasted address). Taken only while a
    /// sign-in is going on; otherwise dropped without a word, and its text goes nowhere.
    pub fn on_tracking_return(&mut self, address: String) {
        if self.tracking.signing_in.is_some() {
            self.cmds.push(AppCmd::Tracking(Job::Returned { address: Token::new(address) }));
        }
    }

    /// The links of a title that updates may go to: signed in, not expired, and a site that
    /// keeps this kind of title. Empty for a private title and while nothing is signed in.
    pub(crate) fn tracking_links_for(&self, m: &MangaItem, db: &MangaDb) -> Vec<TrackLink> {
        if !self.tracking_on() || m.is_private {
            return Vec::new();
        }
        let media = media_of(m);
        store::list_links(db.conn(), m.id)
            .unwrap_or_default()
            .into_iter()
            .filter(|l| {
                self.tracking.accounts.iter().any(|a| a.tracker == l.tracker_id && !a.expired)
                    && holo_track::tracker(l.tracker_id).is_some_and(|t| t.media.contains(&media))
            })
            .collect()
    }

    /// True when at least one update could go out for this title.
    #[cfg(test)]
    pub(crate) fn tracking_sends_for(&self, m: &MangaItem, db: &MangaDb) -> bool {
        !self.tracking_links_for(m, db).is_empty()
    }

    pub(crate) fn tracking_now(&self) -> i64 {
        if self.clock_ms > 0 { self.clock_ms as i64 } else { crate::time::now_ms() }
    }

    /// A chapter or episode was finished (unread to read, once).
    pub(crate) fn tracking_read(&mut self, m: &MangaItem, number: f32, db: &MangaDb) {
        if self.settings.tracking_after_reading {
            self.tracking_progress(m, &[number], 0, db);
        }
    }

    /// Mark read on some titles: each is `(title id, the numbers just marked)`. The highest
    /// goes. `hold_ms` keeps it back that long, so Undo can still take it away.
    pub(crate) fn tracking_marked(&mut self, marks: &[(i64, Vec<f32>)], hold_ms: i64, db: &MangaDb) {
        if !self.tracking_on() || !self.settings.tracking_after_mark_read {
            return;
        }
        for (id, numbers) in marks {
            if let Ok(Some(m)) = db.get_manga_by_id(*id) {
                self.tracking_progress(&m, numbers, hold_ms, db);
            }
        }
    }

    /// Undo of a held Mark read: what it was holding is taken back (an earlier read that was
    /// waiting stays and goes out).
    pub(crate) fn tracking_undo_marked(&mut self, manga_ids: &[i64], db: &MangaDb) {
        if !self.tracking_on() {
            return;
        }
        if store::drop_held(db.conn(), manga_ids).unwrap_or(0) > 0 {
            self.cmds.push(AppCmd::Tracking(Job::Poke));
        }
    }

    /// Queues progress for every eligible link of a title: the highest of these numbers on each
    /// site, when it is further than the link already is. Never in incognito.
    fn tracking_progress(&mut self, m: &MangaItem, numbers: &[f32], hold_ms: i64, db: &MangaDb) {
        if self.settings.incognito_mode {
            return;
        }
        let links = self.tracking_links_for(m, db);
        if links.is_empty() {
            return;
        }
        let now = self.tracking_now();
        let first_read = db.history_of_manga(m.id).unwrap_or_default().into_iter().map(|(_, t)| t).filter(|t| *t > 0).min().unwrap_or(0);
        for l in links {
            let best = numbers.iter().filter_map(|n| progress_for(*n, l.episode_offset)).max();
            let Some(p) = best else {
                if numbers.iter().all(|n| *n < 0.0) {
                    let row = LogRow {
                        at_ms: now,
                        tracker: l.tracker_id,
                        title: m.title.clone(),
                        what: "chapter has no number".into(),
                        result: LogResult::Skipped,
                        why: String::new(),
                    };
                    let _ = store::log(db.conn(), &row);
                }
                continue;
            };
            if (p as f32) <= l.last_chapter_read {
                continue;
            }
            let w = Wish {
                manga_id: m.id,
                tracker: l.tracker_id,
                media: media_of(m),
                field: Field::Progress,
                value: p as f64,
                by_hand: false,
                title: m.title.clone(),
                not_before_ms: if hold_ms > 0 { now + hold_ms } else { 0 },
                first_read_ms: first_read,
                tz_offset_ms: self.tz_offset_ms,
            };
            self.tracking_wish(w, db);
        }
    }

    /// Puts a wish on the waiting list and wakes the worker.
    /// False when it could not be saved: the change is then not sent, and the caller decides
    /// whether the person is told.
    pub(crate) fn tracking_wish(&mut self, w: Wish, db: &MangaDb) -> bool {
        let now = self.tracking_now();
        match store::put_wish(db.conn(), &w, now) {
            Ok(()) => {
                self.cmds.push(AppCmd::Tracking(Job::Poke));
                true
            }
            Err(e) => {
                log::warn!("a tracker change could not be saved: {e}");
                false
            }
        }
    }

    /// The number tracking uses for a chapter or episode: the source's own, or, when the source
    /// gave none, the one the chapter list reads out of the name ("Vol.12 Ch.106" is 106).
    /// -1 when there is none.
    pub(crate) fn tracking_number(ch: &ChapterItem) -> f32 {
        if ch.chapter_number >= 0.0 && ch.chapter_number.is_finite() {
            return ch.chapter_number;
        }
        crate::model::chapter_dedup_key(ch).map_or(-1.0, |k| k as f32 / 100.0)
    }

    /// The numbers of the chapters of a title with these ids (all of its chapters for None).
    pub(crate) fn tracking_numbers_of(db: &MangaDb, manga_id: i64, ids: Option<&[i64]>) -> Vec<f32> {
        db.list_chapters(manga_id)
            .unwrap_or_default()
            .into_iter()
            .filter(|c| ids.is_none_or(|ids| ids.contains(&c.id)))
            .map(|c| Self::tracking_number(&c))
            .collect()
    }

    /// Mark all read on Updates: what each title's marked chapters add up to, held back for as
    /// long as the message with Undo shows.
    pub(crate) fn tracking_marked_updates(&mut self, chapter_ids: &[i64], hold_ms: i64, db: &MangaDb) {
        if !self.tracking_on() {
            return;
        }
        let mut marks: Vec<(i64, Vec<f32>)> = Vec::new();
        for u in self.updates.iter().filter(|u| chapter_ids.contains(&u.chapter_id)) {
            if !marks.iter().any(|(id, _)| *id == u.manga_id) {
                let ids: Vec<i64> = self.updates.iter().filter(|x| x.manga_id == u.manga_id && chapter_ids.contains(&x.chapter_id)).map(|x| x.chapter_id).collect();
                marks.push((u.manga_id, Self::tracking_numbers_of(db, u.manga_id, Some(&ids))));
            }
        }
        self.tracking_marked(&marks, hold_ms, db);
    }

    /// The titles an Undo covers, found from the chapters it puts back.
    pub(crate) fn tracking_titles_of_updates(&self, chapter_ids: &[i64]) -> Vec<i64> {
        let mut out: Vec<i64> = Vec::new();
        for u in self.updates.iter().filter(|u| chapter_ids.contains(&u.chapter_id)) {
            if !out.contains(&u.manga_id) {
                out.push(u.manga_id);
            }
        }
        out
    }

    /// Mark read on the chapters picked on the open title page: sent at once.
    pub(crate) fn tracking_marked_here(&mut self, numbers: Vec<f32>, db: &MangaDb) {
        if !self.tracking_on() {
            return;
        }
        if let Some(id) = self.detail_manga.as_ref().map(|m| m.id) {
            self.tracking_marked(&[(id, numbers)], 0, db);
        }
    }
}
