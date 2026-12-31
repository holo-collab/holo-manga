//! A library check's answers can be saved, and the library read again, on a thread of the
//! host's own with its own database connection, so the drawing thread never waits for them.
//!
//! Measured on phones during a check: saving one title's chapters took 2 to 37 ms and the
//! library read that follows every 1.5 s took 60 to 117 ms, all on the drawing thread, so a
//! list gliding during a check stopped for up to 14 refreshes at a time.
//!
//! The host turns it on with [`AppState::check_writes_elsewhere`]; it then runs
//! [`AppCmd::SaveCheckAnswer`] with [`save_check_answer`] and [`AppCmd::ReadLibrary`] with
//! [`read_library`] in order on one thread of its own, and hands the results back to
//! [`AppState::on_check_saved`] and [`AppState::on_library_read`].

use crate::db::MangaDb;
use crate::model::{ChapterItem, MangaItem, UpdateEntry};

use super::{AppCmd, AppState};

/// One title's answer during a library check, to be saved.
#[derive(Clone, Debug)]
pub struct CheckAnswer {
    pub source_id: i64,
    pub manga_url: String,
    pub chapters: Vec<ChapterItem>,
    pub error: Option<String>,
    pub now_ms: i64,
}

/// What saving an answer found.
#[derive(Clone, Debug)]
pub struct CheckSaved {
    pub source_id: i64,
    pub manga_url: String,
    /// False when the title is not in the database at all (nothing was saved).
    pub found: bool,
    pub manga_id: i64,
    pub title: String,
    /// How many chapters are new, or why the site failed.
    pub result: Result<usize, String>,
}

/// What to read for the library lists.
#[derive(Clone, Debug)]
pub struct LibraryReadAsk {
    /// The lists' generation when asked: a list changed since is not replaced by this read.
    pub generation: u64,
    /// The Updates rows' generation when asked (see `AppState::updates_generation`).
    pub updates_generation: u64,
    pub kind: i32,
    pub dedup: bool,
    pub private: bool,
    /// Also the Updates list (at the end of a check).
    pub updates: bool,
}

/// The library lists as read.
#[derive(Clone, Debug, Default)]
pub struct LibraryRead {
    pub generation: u64,
    pub updates_generation: u64,
    pub kind: i32,
    pub library: Vec<MangaItem>,
    pub other_side_count: usize,
    pub library_kind_counts: [usize; 3],
    pub private_kind_counts: [usize; 3],
    pub private: Option<Vec<MangaItem>>,
    pub private_count: usize,
    pub updates: Option<Vec<UpdateEntry>>,
    /// The Continue row for `library` (it reads history and a chapter list per series tried).
    pub continue_items: Vec<super::ContinueItem>,
}

/// Saves one answer (any thread, any connection to the same database).
pub fn save_check_answer(db: &MangaDb, a: CheckAnswer) -> CheckSaved {
    let found = db.get_manga_id_title(a.source_id, &a.manga_url).ok().flatten();
    let (manga_id, title) = found.clone().unwrap_or_default();
    let result = match a.error {
        Some(e) => {
            if let Some((id, _)) = found.as_ref()
                && super::ui_update_errors::ErrorCause::classify(&e) != super::ui_update_errors::ErrorCause::NoConnection
            {
                let _ = db.touch_last_updated_if_checked(*id, a.now_ms);
            }
            Err(e)
        }
        None => match found.as_ref() {
            // A save that failed is a failed title (listed and tried again), not "nothing new".
            Some((id, _)) if a.chapters.is_empty() => {
                let _ = db.touch_last_updated(*id, a.now_ms);
                Ok(0)
            }
            Some((id, _)) => db.refresh_chapters(*id, &a.chapters, a.now_ms).map_err(|e| {
                log::warn!("a title's chapters could not be saved during a check: {e}");
                format!("Could not save the chapters: {e}")
            }),
            None => Ok(0),
        },
    };
    // An error is reported for a title that is not found too, as on the drawing thread.
    let found = found.is_some() || result.is_err();
    CheckSaved { source_id: a.source_id, manga_url: a.manga_url, found, manga_id, title, result }
}

/// The open library of one side, with the counts as the Library shows them.
pub fn library_list(db: &MangaDb, kind: i32, dedup: bool, private: bool) -> Vec<MangaItem> {
    let mut lib = if private { db.list_private_library("", kind) } else { db.list_library(None, "", kind) }.unwrap_or_default();
    if dedup && !lib.is_empty() {
        if let Ok(counts) = db.dedup_chapter_counts() {
            for m in lib.iter_mut() {
                if let Some(&(unread, total)) = counts.get(&m.id) {
                    m.unread_count = unread;
                    m.total_chapters = total;
                }
            }
        }
    }
    lib
}

/// Reads what `ask` names (any thread, any connection to the same database).
pub fn read_library(db: &MangaDb, ask: &LibraryReadAsk) -> LibraryRead {
    let library = library_list(db, ask.kind, ask.dedup, false);
    let library_kind_counts = [db.count_library(0), db.count_library(1), db.count_library(2)];
    let private_kind_counts = [
        db.count_private_library(0),
        db.count_private_library(1),
        db.count_private_library(2),
    ];
    let other_side_count = library_kind_counts
        .iter()
        .enumerate()
        .filter(|(i, _)| *i as i32 != ask.kind)
        .map(|(_, &c)| c)
        .sum();
    LibraryRead {
        generation: ask.generation,
        updates_generation: ask.updates_generation,
        kind: ask.kind,
        continue_items: super::ui_continue::continue_items_for(&library, ask.kind, db),
        library,
        other_side_count,
        library_kind_counts,
        private_kind_counts,
        private: ask.private.then(|| library_list(db, ask.kind, ask.dedup, true)),
        private_count: private_kind_counts.get(ask.kind as usize).copied().unwrap_or(0),
        updates: ask.updates.then(|| db.list_updates(120, ask.kind).unwrap_or_default()),
    }
}

impl AppState {
    /// The running check still waits for this title's answer, or a stopped one asked for it
    /// and the answer is still on its way.
    pub(crate) fn awaits_check_answer(&mut self, source_id: i64, manga_url: &str) -> bool {
        let key = (source_id, manga_url.to_string());
        self.lib_sync.as_ref().is_some_and(|s| s.pending.contains(&key)) || self.stopped_pending.remove(&key)
    }

    /// One saved answer of the running check is back from the host's thread: count it, and
    /// read the library again at most every 1.5 s (on the host's thread too).
    pub fn on_check_saved(&mut self, s: CheckSaved, db: &MangaDb) {
        if !s.found {
            // Title was removed/migrated mid-check: still release its pending slot so `lib_sync`
            // never hangs waiting forever for an answer.
            self.note_library_sync(s.source_id, &s.manga_url, 0, String::new(), Ok(0), db);
            return;
        }
        let ok = s.result.is_ok();
        let added = s.result.as_ref().copied().unwrap_or(0);
        let was_running = self.lib_sync.is_some();
        self.note_library_sync(s.source_id, &s.manga_url, s.manga_id, s.title, s.result, db);
        if ok && self.detail_manga.as_ref().is_some_and(|d| d.id == s.manga_id) {
            self.detail_chapters = db.list_chapters(s.manga_id).unwrap_or_default();
            if let Ok(Some(m)) = db.get_manga_by_id(s.manga_id) {
                self.detail_manga = Some(m);
            }
            self.refresh_secure_screen();
        }
        // The check's last answer already asked for the final read; an answer after Stop asks
        // for one (they come in a short burst, and one read is out at a time). While running,
        // stream newly discovered chapters onto the Updates page immediately (with a short 250 ms
        // coalescing window) instead of waiting until every remaining title finishes.
        if !was_running {
            if ok {
                self.ask_library_read(added > 0);
            }
        } else {
            self.flush_dirty_updates();
        }
    }

    /// Flushes newly saved mid-check updates onto the Updates page immediately for the first
    /// discovery (`lib_reload_ms == 0`) and at most every 1.5 s after that — called both from
    /// `on_check_saved` and from `tick_indicator`, so a newly updated title never waits for slow
    /// remaining titles to finish.
    pub(crate) fn flush_dirty_updates(&mut self) -> bool {
        let ready = self.lib_sync.as_ref().is_some_and(|s| s.updates_dirty)
            && !self.lib_read_out
            && (self.lib_reload_ms == 0 || self.clock_ms.saturating_sub(self.lib_reload_ms) >= 1500);
        if !ready {
            return false;
        }
        if let Some(sync) = self.lib_sync.as_mut() {
            sync.updates_dirty = false;
        }
        self.lib_reload_ms = self.clock_ms.max(1);
        self.ask_library_read(true);
        true
    }

    /// The lists after chapters were marked read or unread from a title's page. The page already
    /// shows the change (its own chapter list is read at once); the library's unread counts are
    /// read by the host's thread when it has one, instead of the drawing thread reading every
    /// title again for one tap.
    pub(crate) fn reload_library_after_marks(&mut self, db: &MangaDb) {
        if self.check_writes_elsewhere {
            self.ask_library_read(true);
        } else {
            self.reload_library(db);
            self.reload_updates_marks(db);
        }
    }

    /// The Updates rows take what the database now says: a chapter read or watched anywhere (the
    /// reader, the player, a title page) shows as such the moment the list is seen again, with no
    /// check, look change or restart in between. Only the marks change, so the rows stay put.
    pub(crate) fn reload_updates_marks(&mut self, db: &MangaDb) {
        if self.check_writes_elsewhere {
            self.ask_library_read(true);
            return;
        }
        let fresh = db.list_updates(120, self.kind()).unwrap_or_default();
        let mut changed = fresh.len() != self.updates.len();
        for u in self.updates.iter_mut() {
            if let Some(f) = fresh.iter().find(|f| f.chapter_id == u.chapter_id) {
                if f.read != u.read || f.downloaded != u.downloaded {
                    u.read = f.read;
                    u.downloaded = f.downloaded;
                    changed = true;
                }
            }
        }
        if changed {
            // New rows (or fewer) mean the list itself moved: take it whole.
            if fresh.len() != self.updates.len() {
                self.updates = fresh;
            }
            self.updates_generation += 1;
        }
    }

    /// Asks the host's thread to read the lists (and Updates). One read is out at a time; one
    /// asked meanwhile follows it, so no read is answered for a list that changed since.
    pub(crate) fn ask_library_read(&mut self, updates: bool) {
        if self.lib_read_out {
            self.lib_read_again = Some(updates || self.lib_read_again.unwrap_or(false));
            return;
        }
        self.lib_read_out = true;
        self.cmds.push(AppCmd::ReadLibrary(LibraryReadAsk {
            generation: self.list_generation,
            updates_generation: self.updates_generation,
            kind: self.kind(),
            dedup: self.settings.dedup_chapters,
            private: self.private_unlocked,
            updates,
        }));
    }

    /// A library read asked for with [`AppCmd::ReadLibrary`] is back: the lists take it unless
    /// they changed here since it was asked (then the newer lists stay).
    pub fn on_library_read(&mut self, r: LibraryRead) {
        self.lib_read_out = false;
        if r.kind == self.kind() {
            if let Some(u) = r.updates {
                if r.updates_generation == self.updates_generation {
                    self.updates = u;
                    self.needs_redraw = true;
                } else {
                    // Rows changed here since it was asked (read, downloaded): read again.
                    self.lib_read_again = Some(true);
                }
            }
            if r.generation == self.list_generation {
                self.library = r.library;
                self.list_generation += 1;
                self.other_side_count = r.other_side_count;
                self.library_kind_counts = r.library_kind_counts;
                self.private_kind_counts = r.private_kind_counts;
                if let Some(p) = r.private.filter(|_| self.private_unlocked) {
                    self.private_library = p;
                    self.list_generation += 1;
                }
                self.private_count = r.private_count;
                self.continue_items = r.continue_items;
                self.needs_redraw = true;
            }
        }
        if let Some(updates) = self.lib_read_again.take() {
            self.ask_library_read(updates);
        } else {
            self.flush_dirty_updates();
        }
    }
}
