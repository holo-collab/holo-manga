//! Library refresh sync, chapter loading, media switching, global/migrate search launch, and detail helpers.

use super::*;

/// One running library update.
#[derive(Clone, Debug, Default)]
pub struct LibrarySync {
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    pub new_chapters: usize,
    /// Titles of manga that got new chapters, in the order they came in.
    pub updated_titles: Vec<(String, usize)>,
    /// `(source_id, manga_url)` still waiting for an answer.
    pub pending: HashSet<(i64, String)>,
    /// Title of the manga that answered last, for the notification.
    pub last_title: String,
    /// Started on the Anime side.
    pub anime: bool,
    /// Titles that failed, and why.
    pub errors: Vec<UpdateError>,
    /// Titles that were checked without a problem.
    pub ok: usize,
    /// Titles not tried for lack of any network (never listed as that title's error).
    pub no_conn: usize,
    /// Errors of other titles kept when only one cause is checked again.
    pub kept_errors: Vec<UpdateError>,
    /// Titles the connection was lost for; listed as errors only when the run got part-way.
    pub lost: Vec<UpdateError>,
    /// A check of some earlier titles again (not the whole library).
    pub retry: bool,
    /// New chapters were saved during this check and haven't been read into `self.updates` yet.
    pub updates_dirty: bool,
    /// Wall-clock time (ms since 1970) when this update cycle started (used to resume only unchecked titles).
    pub started_ms: i64,
    /// Monotonic UI `clock_ms` of the last answered title (or start) for stall detection.
    pub last_progress_ms: u64,
}

/// A line in the Updates list: a day heading or an update (index into `updates`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatesRow {
    Header(String),
    Item(usize),
    /// The glass page's note line: when the library was last checked.
    Note,
    /// The glass page's line that says some titles failed to update.
    Errors,
    /// Opt-in Anime Airing Schedule entry card at the top of Anime Updates.
    AiringBanner,
}

/// Whether a manga reads as a long vertical strip, by its tags and its site's
/// name. The same rules and site lists as TachiyomiSY's auto webtoon mode
/// (`exh/util/MangaType.kt`): a "Manga" tag wins, then webtoon tags or sites,

impl AppState {
    pub fn open_detail_select_text(&mut self) {
        let Some(m) = self.detail_manga.as_ref() else { return };
        let mut body = String::new();
        body.push_str(&m.title);
        let author = shown_author(&m.author);
        if !author.is_empty() {
            body.push_str("\n\nAuthor: ");
            body.push_str(author);
        }
        if !m.artist.trim().is_empty() && m.artist.trim() != author {
            body.push_str("\nArtist: ");
            body.push_str(m.artist.trim());
        }
        body.push_str("\nSource: ");
        body.push_str(&self.source_display_name(m.source_id));
        if !m.genre.trim().is_empty() {
            body.push_str("\nGenres: ");
            body.push_str(m.genre.trim());
        }
        if !m.description.trim().is_empty() {
            body.push_str("\n\n");
            body.push_str(m.description.trim());
        }
        self.cmds.push(AppCmd::ShowSelectableText {
            title: self.tr("Select & Copy Text").into(),
            body,
        });
    }

    pub fn detail_is_two_pane(&self) -> bool {
        self.is_unfolded_wide()
    }

    pub fn detail_left_pane_w(&self) -> f32 {
        (self.width * 0.42).clamp(320.0 * self.density, 440.0 * self.density)
    }

    pub fn deduped_detail_chapters(&self) -> Vec<ChapterItem> {
        if !self.settings.dedup_chapters {
            return self.detail_chapters.clone();
        }
        deduplicate_chapters(&self.detail_chapters)
    }

    pub fn visible_detail_chapters(&self) -> Vec<ChapterItem> {
        let base = self.deduped_detail_chapters();
        let mut list: Vec<ChapterItem> = base
            .into_iter()
            .filter(|c| !self.detail_unread_only || !c.read)
            .collect();
        if self.detail_chapters_asc {
            list.reverse();
        }
        list
    }

    /// Round-robin interleaves library updates across different sources so `updatePool`
    /// updates up to 6 distinct websites in parallel while respecting per-source rate limits.
    /// Height of the "Updating library" strip on the Updates screen.
    pub fn updates_banner_h(&self) -> f32 {
        if self.glass_page() || self.updates.is_empty() {
            // The pill says how far the check is, and a failure is a line in the page.
            0.0
        } else {
            // Classic's strip is always there while the list has rows: it says how far a check
            // is, what failed, or when the last one ran, in the same place.
            52.0 * self.density
        }
    }

    /// Starts checking every library manga for new chapters (none if one is
    /// already running). Returns how many manga were queued.
    pub fn queue_library_sync(&mut self) -> usize {
        if self.lib_sync.is_some() {
            return 0;
        }
        let anime = self.kind() == 1;
        self.queue_sync_of(self.visible_library(), anime)
    }

    /// Starts checking `items` for new chapters, minus what the skip settings leave out.
    pub(crate) fn queue_sync_of(&mut self, items: Vec<MangaItem>, anime: bool) -> usize {
        let installed: HashSet<i64> = self.sources.iter().map(|s| s.id).collect();
        let mut by_source: HashMap<i64, Vec<(String, String)>> = HashMap::new();
        let s = &self.settings;
        let mut skipped = 0usize;
        for m in items {
            if !installed.contains(&m.source_id) {
                continue;
            }
            let skip = (s.update_skip_completed && m.status == 2)
                || (s.update_skip_not_started && !m.has_started)
                || (s.update_skip_unread && m.unread_count > 0);
            if skip {
                skipped += 1;
                continue;
            }
            by_source.entry(m.source_id).or_default().push((m.url, m.title));
        }
        self.lib_sync_skipped = skipped;
        // Clear only this side's previous errors so an Anime check never wipes Manga errors (and vice versa).
        self.update_errors.retain(|e| e.anime != anime);
        if self.kind() == i32::from(anime) {
            self.ue_open = None;
        }
        self.start_sync(by_source, anime)
    }

    /// Queues these titles (by source, their addresses and titles) for a check using a windowed
    /// round-robin (at most 5 sources active at once). This saturates parallel workers without
    /// thrashing bounded VM caches (e.g. iOS `max_running = 6`) when libraries span >6 sources.
    pub(crate) fn start_sync(&mut self, by_source: HashMap<i64, Vec<(String, String)>>, anime: bool) -> usize {
        const SOURCE_WINDOW: usize = 5;
        let mut waiting: std::collections::VecDeque<(i64, std::collections::VecDeque<(String, String)>)> = {
            let mut v: Vec<_> = by_source
                .into_iter()
                .filter(|(_, items)| !items.is_empty())
                .map(|(sid, items)| (sid, std::collections::VecDeque::from(items)))
                .collect();
            // Deterministic order: larger source batches first so the tail doesn't bottleneck on 1 huge source.
            v.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
            v.into()
        };
        let mut active: Vec<(i64, std::collections::VecDeque<(String, String)>)> = Vec::with_capacity(SOURCE_WINDOW);
        while active.len() < SOURCE_WINDOW {
            let Some(next) = waiting.pop_front() else { break };
            active.push(next);
        }
        let mut count = 0usize;
        let mut pending = HashSet::new();
        while !active.is_empty() {
            let mut i = 0;
            while i < active.len() {
                let (sid, q) = &mut active[i];
                if let Some((url, title)) = q.pop_front() {
                    if pending.insert((*sid, url.clone())) {
                        self.cmds.push(AppCmd::FetchChapters { source_id: *sid, manga_url: url, manga_title: title, background: true });
                        count += 1;
                    }
                }
                if active[i].1.is_empty() {
                    if let Some(repl) = waiting.pop_front() {
                        active[i] = repl;
                        i += 1;
                    } else {
                        active.remove(i);
                    }
                } else {
                    i += 1;
                }
            }
        }
        if count > 0 {
            // Titles an earlier, stopped check never heard from are not waited for any more.
            self.stopped_pending.clear();
            if anime {
                self.update_stopped_anime = None;
            } else {
                self.update_stopped = None;
            }
            self.lib_reload_ms = 0;
            let started_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            self.lib_sync = Some(LibrarySync {
                total: count,
                pending,
                anime,
                started_ms,
                last_progress_ms: self.clock_ms,
                ..Default::default()
            });
            self.cmds.push(AppCmd::LibraryUpdateProgress { done: 0, total: count, title: String::new(), anime });
        }
        count
    }

    /// What to tell the user after pressing update; `n` is what `queue_library_sync` returned.
    pub fn library_sync_message(&self, n: usize) -> String {
        let k = self.lib_sync_skipped;
        let (what, new) = match self.kind() {
            1 => ("anime", "episodes"),
            2 => ("novels", "chapters"),
            _ => ("manga", "chapters"),
        };
        if n > 0 && k > 0 {
            format!("Checking {n} {what} for new {new} ({k} skipped by your settings)")
        } else if n > 0 {
            format!("Checking {n} {what} for new {new}")
        } else if self.lib_sync.is_some() {
            format!("Already checking for new {new}")
        } else if k > 0 {
            format!("Nothing to check: all {k} {what} are skipped by your settings")
        } else {
            "Install matching extensions to check updates".into()
        }
    }

    /// The check is over (all answered, or stopped): keep what it found, refresh the lists and
    /// tell the host so its notification ends.
    pub(crate) fn finish_library_sync(&mut self, done: LibrarySync, db: &MangaDb) {
        self.finish_library_sync_as(done, db, false);
    }

    /// The check is over; `stopped` when the person ended it, which the card and the notification say.
    pub(crate) fn finish_library_sync_as(&mut self, done: LibrarySync, db: &MangaDb, stopped: bool) {
        if done.anime {
            self.update_stopped_anime = stopped.then_some((done.done, done.total));
        } else {
            self.update_stopped = stopped.then_some((done.done, done.total));
        }
        let no_connection = done.ok == 0 && done.failed == 0 && done.no_conn > 0;
        // Part-way connection loss: those titles were NOT checked, and the run says so and can continue them.
        let partial = done.no_conn > 0 && done.ok + done.failed > 0;
        // Preserve the other side's (Manga vs Anime) errors so sequential auto-updates or
        // switching sides never overwrite Manga failures with Anime results (or vice versa).
        let other_side: Vec<UpdateError> = self.update_errors.iter().filter(|e| e.anime != done.anime).cloned().collect();
        self.update_errors = other_side
            .into_iter()
            .chain(done.kept_errors.iter().filter(|e| e.anime == done.anime).cloned())
            .chain(done.errors.iter().cloned())
            .chain(done.lost.iter().filter(|_| partial).cloned())
            .collect();
        if !done.retry {
            if done.anime {
                self.update_run_total_anime = done.total;
            } else {
                self.update_run_total = done.total;
            }
        }
        let unreached = self.unreached_count_for(done.anime);
        let run_total = if done.anime { self.update_run_total_anime } else { self.update_run_total };
        self.auto_update_retry |= done.no_conn > 0;
        if !self.check_writes_elsewhere {
            self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
            self.updates_generation += 1;
        }
        // The side that was checked remembers when, for the note on Updates.
        // Only a check that got to the end counts: a stopped one leaves the earlier time.
        if done.pending.is_empty() && !no_connection && unreached == 0 {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            if done.anime {
                self.settings.last_checked_anime = now;
            } else {
                self.settings.last_checked_manga = now;
            }
            if self.auto_update.is_none() && self.settings.auto_update_hours > 0 {
                self.settings.last_auto_update = self.settings.last_auto_update.max(now / 1000);
            }
            if self.settings.manual_sync_resume_ms > 0 && self.settings.manual_sync_resume_anime == done.anime {
                self.settings.manual_sync_resume_ms = 0;
            }
            let _ = db.save_settings(&self.settings);
        }
        self.refresh_checked_ms(db);
        if self.check_writes_elsewhere {
            // The lists and Updates are read on the host's thread, after the last answer was saved.
            self.ask_library_read(true);
        } else {
            self.reload_library(db);
            if self.private_unlocked {
                self.reload_private_library(db);
            }
        }
        if done.new_chapters > 0 || db.sync_pending_count() > 0 {
            self.maybe_auto_sync(db);
        }
        self.cmds.push(AppCmd::LibraryUpdateDone {
            new_chapters: done.new_chapters,
            updated_manga: done.updated_titles.len(),
            failed: done.failed,
            titles: done.updated_titles,
            anime: done.anime,
            no_connection,
            unreached,
            total: if unreached > 0 { run_total.max(unreached) } else { done.total },
            stopped,
            checked: done.done,
        });
    }

    /// One manga of the running library update answered.
    pub(super) fn note_library_sync(
        &mut self,
        source_id: i64,
        manga_url: &str,
        manga_id: i64,
        title: String,
        result: Result<usize, String>,
        db: &MangaDb,
    ) {
        let label = self.source_label(source_id);
        let Some(sync) = self.lib_sync.as_mut() else { return };
        if !sync.pending.remove(&(source_id, manga_url.to_string())) {
            return;
        }
        sync.done += 1;
        sync.last_progress_ms = self.clock_ms;
        match result {
            Ok(n) => {
                sync.ok += 1;
                sync.new_chapters += n;
                if n > 0 {
                    sync.updates_dirty = true;
                }
                if n > 0 && !title.is_empty() {
                    sync.updated_titles.push((title.clone(), n));
                }
            }
            Err(reason) => {
                let reason = if reason.trim().is_empty() { "Unknown error".to_string() } else { reason.trim().to_string() };
                if ErrorCause::classify(&reason) == ErrorCause::NoConnection {
                    // Not this title's fault: said once for the whole run.
                    sync.no_conn += 1;
                    let anime = sync.anime;
                    sync.lost.push(UpdateError { manga_id, source_id, title: title.clone(), source: label, reason, anime });
                } else {
                    sync.failed += 1;
                    let anime = sync.anime;
                    sync.errors.push(UpdateError { manga_id, source_id, title: title.clone(), source: label, reason, anime });
                }
            }
        }
        sync.last_title = title;
        if sync.pending.is_empty() {
            let done = self.lib_sync.take().unwrap_or_default();
            self.finish_library_sync(done, db);
            self.continue_auto_update(db);
        } else {
            self.cmds.push(AppCmd::LibraryUpdateProgress {
                done: sync.done,
                total: sync.total,
                title: sync.last_title.clone(),
                anime: sync.anime,
            });
        }
    }

    pub fn start_global_search(&mut self, query: String) {
        if self.screen != Screen::GlobalSearch {
            // A search begun from elsewhere asks every source again.
            self.search_pinned_only = false;
        }
        self.global_query = query.clone();
        self.global_results.clear();
        self.search_row_offsets.clear();
        if self.screen == Screen::GlobalSearch {
            self.scroll_y = 0.0;
        }
        self.cmds.retain(|c| !matches!(c, AppCmd::FetchGlobalSearch { .. }));
        self.cmds.push(AppCmd::CancelGlobalSearch);
        self.search_missing_global_sources(&query);
        if self.screen != Screen::GlobalSearch {
            self.push_screen(Screen::GlobalSearch);
        } else {
            self.sync_inline_search();
        }
    }

    fn search_missing_global_sources(&mut self, query: &str) {
        let existing: HashSet<i64> = self.global_results.iter().map(|g| g.source_id).collect();
        let mut added = false;
        for src in self.global_search_sources() {
            if existing.contains(&src.id) {
                continue;
            }
            self.global_results.push(SearchGroup::waiting(src.id, format!("{} ({})", src.name, src.lang.to_ascii_uppercase())));
            self.cmds.push(AppCmd::FetchGlobalSearch { source_id: src.id, query: query.to_string() });
            added = true;
        }
        if added {
            ui_search_page::sort_groups(&mut self.global_results);
        }
    }

    /// Names (lowercase) of pinned sources so a pinned site shows all of its active languages.
    pub fn pinned_source_names(&self) -> Vec<String> {
        self.settings
            .pinned_sources
            .iter()
            .filter_map(|id| self.sources.iter().find(|s| s.id == *id))
            .map(|s| s.name.to_lowercase())
            .collect()
    }

    /// The sources the Search page asks: every searchable one, or with the Pinned chip on only
    /// the pinned sites (a pinned site brings its other languages that are shown).
    pub fn global_search_sources(&self) -> Vec<SourceInfo> {
        let mut out = self.all_searchable_sources();
        if self.search_pinned_only {
            let pinned = self.pinned_source_names();
            out.retain(|s| pinned.contains(&s.name.to_lowercase()));
        }
        out
    }

    /// The Pinned (or All sources) chip: keeps any results already fetched/queued for the same
    /// words, and only asks sources that have not been queried yet (never re-searching on toggle).
    pub fn set_search_pinned_only(&mut self, pinned_only: bool) {
        let changed = self.search_pinned_only != pinned_only;
        self.search_pinned_only = pinned_only;
        if !changed {
            return;
        }
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        let q = self.global_query.clone();
        if q.trim().is_empty() {
            return;
        }
        self.search_missing_global_sources(&q);
    }

    pub fn start_migrate_for_manga(&mut self, manga: MangaItem) {
        self.close_inline_search();
        let queries = self.migration_queries_for(&manga);
        let q = queries.first().cloned().unwrap_or_else(|| manga.title.clone());
        self.migrate_fallbacks = queries.into_iter().skip(1).collect();
        self.migrate_source_fallback.clear();
        self.migrate_query = q.clone();
        let needs_meta = self.settings.third_party_metadata
            && !manga.is_private
            && self.migrate_fallbacks.is_empty();
        let meta_job = needs_meta.then(|| {
            let media = match manga.kind {
                1 => holo_track::Media::Anime,
                2 => holo_track::Media::Novel,
                _ => holo_track::Media::Manga,
            };
            AppCmd::Tracking(holo_track::Job::FetchMigrateMeta {
                manga_id: manga.id,
                media,
                title: manga.title.clone(),
                alt_titles: holo_track::extras::extract_alt_titles_from_description(&manga.description),
            })
        });
        self.migrate_manga = Some(manga);
        self.migrate_confirm = None;
        self.push_screen(Screen::MigrateSearch);
        self.run_migrate_search(q);
        if let Some(cmd) = meta_job {
            self.cmds.push(cmd);
        }
    }

    pub fn run_migrate_search(&mut self, query: String) {
        if self.migrate_query != query {
            // User typed a manual query: clear automatic fallbacks for the old title.
            self.migrate_fallbacks.clear();
        }
        self.migrate_source_fallback.clear();
        self.migrate_query = query.clone();
        self.migrate_results.clear();
        self.search_row_offsets.clear();
        self.scroll_y = 0.0;
        let old_sid = self.migrate_manga.as_ref().map(|m| m.source_id).unwrap_or(-1);
        let configured = self.active_migrate_target_ids();
        let targets: Vec<SourceInfo> = if !configured.is_empty() {
            let avail: HashMap<i64, SourceInfo> = self
                .migrate_available_sources()
                .into_iter()
                .filter(|s| s.id != old_sid)
                .map(|s| (s.id, s))
                .collect();
            configured.into_iter().filter_map(|sid| avail.get(&sid).cloned()).collect()
        } else {
            self.all_searchable_sources()
                .into_iter()
                .filter(|s| s.id != old_sid && !is_torrentio_source(s.id))
                .collect()
        };
        if targets.is_empty() {
            return;
        }
        self.cmds.retain(|c| !matches!(c, AppCmd::FetchGlobalSearch { .. }));
        self.cmds.push(AppCmd::CancelGlobalSearch);
        for src in &targets {
            self.migrate_results.push(SearchGroup::waiting(src.id, format!("{} ({})", src.name, src.lang.to_ascii_uppercase())));
            self.cmds.push(AppCmd::FetchGlobalSearch { source_id: src.id, query: query.clone() });
        }
    }

    pub fn on_chapters_loaded(
        &mut self,
        source_id: i64,
        manga_url: &str,
        mut chapters: Vec<ChapterItem>,
        error: Option<String>,
        now_ms: i64,
        db: &MangaDb,
    ) {
        if let Some(raw) = error.as_deref() {
            self.note_cloudflare_error(source_id, raw);
            self.save_settings_if_changed(db);
        }
        if self.screen == Screen::MangaDetail && self.detail_manga.as_ref().is_some_and(|m| m.source_id == source_id && m.url == manga_url) {
            if let Some(raw) = error.as_deref() {
                let title = self.detail_manga.as_ref().map(|m| m.title.clone()).unwrap_or_default();
                if self.capture_browser_check(raw, AppCmd::FetchChapters { source_id, manga_url: manga_url.into(), manga_title: title, background: false }) { return; }
            }
        }
        chapters.iter_mut().for_each(ChapterItem::decode_site_text);
        if self.bulk_on_chapters(source_id, manga_url, &chapters, &error, now_ms, db) {
            return;
        }
        // Fetching a candidate only prepares a preview. Even a late response
        // cannot commit a migration after the reader dismissed the sheet.
        if let Some(mc) = self.migrate_confirm.as_mut().filter(|mc| {
            mc.preview.is_none() && mc.new_manga.source_id == source_id && mc.new_manga.url == manga_url
        }) {
            if let Some(err) = error {
                self.migrate_confirm = None;
                self.toast(self.tr("Could not check the new source. {error}").replace("{error}", &plain_module_error(&err)));
                return;
            }
            if chapters.is_empty() {
                self.migrate_confirm = None;
                self.toast(self.tr("The new source returned no chapters or episodes. Your library is unchanged."));
                return;
            }
            let Ok(old) = db.list_chapters(mc.old_manga.id) else {
                self.migrate_confirm = None;
                self.toast(self.tr("Could not check your saved progress. Your library is unchanged."));
                return;
            };
            let mut preview = MigrationPreview { chapters, matched: 0, uncertain: 0, missing: 0 };
            for (_, result) in crate::db::progress_plan(&old, &preview.chapters) {
                use crate::db::ProgressMatch::*;
                match result {
                    Matched(_) => preview.matched += 1,
                    Uncertain => preview.uncertain += 1,
                    Missing => preview.missing += 1,
                }
            }
            mc.preview = Some(preview);
            return;
        }

        let is_detail = self.detail_manga.as_ref().is_some_and(|m| m.source_id == source_id && m.url == manga_url);
        if self.check_writes_elsewhere && !is_detail && self.awaits_check_answer(source_id, manga_url) {
            // Saved on the host's own thread; the drawing thread does not wait for the database.
            self.cmds.push(AppCmd::SaveCheckAnswer(CheckAnswer { source_id, manga_url: manga_url.to_string(), chapters, error, now_ms }));
            return;
        }
        if let Some(err) = error {
            if is_detail {
                self.detail_loading = false;
                self.detail_error = Some(plain_module_error(&err));
            }
            if let Some(p) = self.player.as_mut().filter(|p| p.waiting_episodes_refresh && p.manga.source_id == source_id && p.manga.url == manga_url) {
                p.waiting_episodes_refresh = false;
                p.loading = false;
                p.error = p.refresh_fallback_error.take().or_else(|| Some(plain_module_error(&err)));
                p.osd_visible = true;
            }
            let (id, title) =
                db.get_manga_by_source_url(source_id, manga_url).ok().flatten().map(|m| (m.id, m.title)).unwrap_or_default();
            if id > 0 && self.lib_sync.is_some() && ErrorCause::classify(&err) != ErrorCause::NoConnection {
                let _ = db.touch_last_updated_if_checked(id, now_ms);
            }
            self.note_library_sync(source_id, manga_url, id, title, Err(err), db);
            return;
        }
        if is_detail {
            self.detail_loading = false;
        }
        if let Ok(Some(saved)) = db.get_manga_by_source_url(source_id, manga_url) {
            let saved_id = saved.id;
            let added = if chapters.is_empty() {
                let _ = db.touch_last_updated(saved_id, now_ms);
                Ok(0)
            } else {
                db.refresh_chapters(saved_id, &chapters, now_ms).map_err(|e| {
                    log::warn!("a title's chapters could not be saved: {e}");
                    format!("Could not save the chapters: {e}")
                })
            };
            if let Err(reason) = &added {
                if is_detail {
                    self.detail_error = Some(reason.clone());
                }
            }
            let had_new = added.as_ref().is_ok_and(|&n| n > 0);
            self.note_library_sync(source_id, manga_url, saved_id, saved.title.clone(), added, db);
            let detail_open = self.detail_manga.as_ref().is_some_and(|d| d.id == saved_id || (d.source_id == source_id && d.url == manga_url));
            let player_open = self.player.as_ref().is_some_and(|p| p.manga.id == saved_id || (p.manga.source_id == source_id && p.manga.url == manga_url));
            let fresh_chapters = if detail_open || player_open { Some(db.list_chapters(saved_id).unwrap_or_default()) } else { None };
            if detail_open {
                self.detail_chapters = fresh_chapters.clone().unwrap_or_default();
                self.detail_manga = db.get_manga_by_id(saved_id).unwrap_or(Some(saved));
                self.refresh_secure_screen();
                self.maybe_show_select_tip(db);
            }
            if player_open {
                let mut retry_video = false;
                let mut old_url = String::new();
                if let (Some(fresh), Some(p)) = (fresh_chapters, self.player.as_mut()) {
                    let old_ep = p.episode().clone();
                    let matched = fresh
                        .iter()
                        .position(|c| c.id == old_ep.id)
                        .or_else(|| fresh.iter().position(|c| c.url == old_ep.url))
                        .or_else(|| (old_ep.chapter_number >= 0.0).then(|| fresh.iter().position(|c| c.chapter_number == old_ep.chapter_number && c.scanlator == old_ep.scanlator)).flatten())
                        .or_else(|| (old_ep.chapter_number >= 0.0).then(|| fresh.iter().position(|c| c.chapter_number == old_ep.chapter_number)).flatten())
                        .or_else(|| fresh.iter().position(|c| c.name == old_ep.name));
                    if let Some(ni) = matched {
                        p.episodes = fresh;
                        p.episode_idx = ni;
                    }
                    if p.waiting_episodes_refresh {
                        p.waiting_episodes_refresh = false;
                        let fallback = p.refresh_fallback_error.take();
                        if matched.is_some_and(|ni| p.episodes[ni].url != old_ep.url) {
                            old_url = old_ep.url;
                            p.servers.clear();
                            p.current = None;
                            p.refetched = false;
                            p.tried_hosters.clear();
                            p.tried_videos.clear();
                            p.error = None;
                            p.loading = true;
                            retry_video = true;
                        } else {
                            p.loading = false;
                            p.error = fallback.or_else(|| Some("HTTP error 404".into()));
                            p.osd_visible = true;
                        }
                    }
                }
                if retry_video {
                    self.video_links.remove(&(source_id, old_url));
                    self.request_episode_videos();
                }
            }
            // A library update answers hundreds of times; rebuild immediately on the first
            // discovery (`lib_reload_ms == 0`) and at most every 1.5 s after that.
            let want_updates = had_new
                || self.lib_sync.as_ref().is_some_and(|sync| sync.updates_dirty);
            let throttled = self.lib_sync.is_some()
                && self.lib_reload_ms != 0
                && self.clock_ms.saturating_sub(self.lib_reload_ms) < 1500;
            if !throttled {
                if let Some(sync) = self.lib_sync.as_mut() {
                    sync.updates_dirty = false;
                }
                self.lib_reload_ms = self.clock_ms.max(1);
                if self.check_writes_elsewhere {
                    self.ask_library_read(want_updates);
                } else {
                    self.reload_library(db);
                    if want_updates {
                        self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
                        self.updates_generation += 1;
                        self.needs_redraw = true;
                    }
                    if self.private_unlocked {
                        self.reload_private_library(db);
                    }
                    self.private_count = db.count_private_library(self.kind());
                }
            }
        } else if is_detail {
            // Preview opened without pre-upserting (e.g. hold-click on MigrateSearch):
            // persist now as non-library and show fresh chapters immediately.
            if let Some(m) = self.detail_manga.clone() {
                if let Ok(saved) = db.upsert_manga(&m) {
                    let _ = db.refresh_chapters(saved.id, &chapters, now_ms);
                    self.detail_chapters = db.list_chapters(saved.id).unwrap_or(chapters);
                    self.detail_manga = db.get_manga_by_id(saved.id).unwrap_or(Some(saved));
                } else {
                    self.detail_chapters = chapters;
                }
                self.refresh_secure_screen();
                self.maybe_show_select_tip(db);
            }
            // If this title was also tracked in `lib_sync`, never leave its pending key wedged.
            self.note_library_sync(source_id, manga_url, 0, String::new(), Ok(0), db);
        } else {
            // Title removed from DB or lookup failed mid-sync: always release its pending slot so
            // the library check cannot hang forever waiting for an answer that can never save.
            self.note_library_sync(source_id, manga_url, 0, String::new(), Ok(0), db);
        }
    }

    pub fn toggle_detail_library(&mut self, db: &MangaDb) {
        let Some(m) = self.detail_manga.as_mut() else { return };
        let next = !m.in_library;
        let cat = if next { self.active_category.unwrap_or(0) } else { 0 };
        let id = m.id;
        if db.set_in_library(m.id, next, cat).is_ok() {
            m.in_library = next;
            m.category_id = cat;
            if !next {
                m.is_private = false;
                m.airing_notify = false;
            }
            self.reload_library(db);
            if self.private_unlocked {
                self.reload_private_library(db);
            }
            self.private_count = db.count_private_library(self.kind());
            self.refresh_secure_screen();
            self.sync_airing_alerts(db);
            self.toast(if next { self.tr("Added to Library") } else { self.tr("Removed from Library") });
            self.maybe_auto_sync(db);
            if next {
                self.tracking_after_library_add(id, db);
            }
        }
    }

    /// 0 while the Manga side is showing, 1 for Anime.
    pub fn kind(&self) -> i32 {
        self.settings.media_kind.as_i32()
    }

    pub fn media_kind(&self) -> MediaKind {
        self.settings.media_kind
    }

    /// True when any Light Novel title, private novel, source, extension, local novel file,
    /// or active selection exists — hides the 3rd `Novels` segment otherwise so existing
    /// Manga/Anime layouts stay completely untouched.
    pub fn has_novel_presence(&self) -> bool {
        let novel = MediaKind::Novel.as_i32();
        self.settings.media_kind == MediaKind::Novel
            || self.local_novel_count > 0
            || self.library_kind_counts[2] > 0
            || self.private_kind_counts[2] > 0
            || self.library.iter().any(|m| m.kind == novel)
            || self.private_library.iter().any(|m| m.kind == novel)
            || self.sources.iter().any(|s| s.kind == novel)
            || self.repo_extensions.iter().any(|e| e.kind == novel)
    }

    /// Available media kinds for the segmented switcher and swipe gesture:
    /// always exposes `Manga | Anime | Novels` so Light Novels are directly discoverable.
    pub fn available_media_kinds(&self) -> &'static [MediaKind] {
        &[MediaKind::Manga, MediaKind::Anime, MediaKind::Novel]
    }

    /// Flips the whole app between its Manga, Anime, and Novels sides and saves the choice.
    pub fn set_media_kind(&mut self, kind: MediaKind, db: &MangaDb) {
        self.settings.media_kind = kind;
        let _ = db.save_settings(&self.settings);
        self.reload_library(db);
        if self.private_unlocked {
            self.reload_private_library(db);
        }
        self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
        self.updates_generation += 1;
        self.refresh_checked_ms(db);
        self.reload_history(db, self.kind());
        self.private_count = db.count_private_library(self.kind());
        self.scroll_y = 0.0;
        self.ext_view_cache = None;
        self.ext_meta_cache = None;
        // A search typed on one side's extensions means nothing on the other's, unless the side is
        // switched on the Extensions page itself (its tabs): there the typed text stays.
        if !self.ext_query.is_empty() && !self.ext_page_open() {
            self.ext_query.clear();
            self.close_inline_search();
        }
    }

    /// The MANGA | ANIME pill that takes the title's place on the main headers.
    /// Room for a main tab's name ("Library", "History"...) at the left of its header.
    pub fn main_title_slot(&self) -> f32 {
        let d = self.density;
        if self.media_switch_below() || self.desk_switch_wraps() {
            // The switch has its own row: the title has what the controls leave.
            let right = self.header_rects().trailing.map_or(self.content_left() + self.content_width(), |t| t.x);
            return (right - self.content_left()).max(1.0);
        }
        if self.modern() || self.desktop {
            // Modern: the big title only when the switch, set against the buttons, leaves it
            // room. Classic on a computer sets it there too, the board's way.
            let _ = d;
            return (self.media_switch_rect().x - self.content_left()).max(1.0);
        }
        // Too narrow for name, switch and icons (a small phone at a large interface
        // size): the name goes, since the bottom tabs already show which page this is.
        if self.content_width() < 358.0 * d {
            0.0
        } else {
            100.0 * d
        }
    }

    /// Modern header title size in dp: 26, else 22, else 20, the largest that fits beside
    /// the switch. `w26` is the title's width when drawn at 26 dp.
    pub fn header_title_dp(&self, w26: f32) -> f32 {
        let d = self.density;
        // From the title's line (16 in) to the switch, less the 12 dp gap.
        let room = (self.main_title_slot() - 28.0 * d).max(0.0);
        if w26 <= room {
            glass_parts::MAIN_TITLE_DP
        } else if w26 * 22.0 / 26.0 <= room {
            22.0
        } else {
            20.0
        }
    }

    /// Width of the buttons at the right of a main header (Classic; Modern's come from
    /// [AppState::header_rects]).
    fn header_right_w(&self) -> f32 {
        let d = self.density;
        match self.screen {
            Screen::Main(MainTab::Library) if !self.desktop => 106.0 * d,
            Screen::Main(MainTab::Library) => 158.0 * d,
            Screen::Main(MainTab::Updates) => 56.0 * d,
            Screen::Main(MainTab::History) => 86.0 * d,
            Screen::Main(MainTab::Browse) if self.browse_subtab != BrowseSubTab::Migrate => 140.0 * d,
            _ => 12.0 * d,
        }
    }

    /// The Manga | Anime switch, just right of the screen's name (Modern: a 36 dp segmented
    /// control just left of the header's controls, 12 dp from them).
    pub fn media_switch_rect(&self) -> Rect {
        let d = self.density;
        if let Some(sw) = self.library_flow_layout().and_then(|f| f.switch) {
            return sw;
        }
        if self.media_switch_below() {
            // The segmented control under the title row: 12 under the controls (8 on a short
            // screen), margins 16. It scrolls away with the page.
            let h = glass_parts::SEG_H_DP * d;
            return Rect::new(self.content_left() + glass_parts::SIDE_DP * d, self.header_bottom() + self.switch_gap() - self.pin_scroll(), (self.content_width() - 2.0 * glass_parts::SIDE_DP * d).max(1.0), h);
        }
        if self.desk_modern_page() {
            // A computer: the switch right after the title (the board's), 220 wide (300 for 3 tabs); on a row of
            // its own under the header when there is no room.
            let h = glass_parts::SEG_H_DP * d;
            let w = if self.available_media_kinds().len() >= 3 { 300.0 * d } else { DESK_SWITCH_W_DP * d };
            // On the main tabs it goes up with the title.
            let dy = self.big_title_dy();
            if self.desk_switch_wraps() {
                return Rect::new(self.content_left() + glass_parts::SIDE_DP * d, self.top_ins + 54.0 * d + DESK_WRAP_GAP_DP * d + dy, w, h);
            }
            let hr = self.header_rects();
            let title_w = match self.header_title_width.1 {
                m if m > 0.0 => m,
                _ => match self.screen { Screen::Main(t) => self.tr(t.label()).chars().count() as f32 * 15.0 * d, _ => 0.0 },
            };
            // On the main tabs the title has one slot for every tab, so the switch never moves.
            let title_w = if matches!(self.screen, Screen::Main(_)) { title_w.max(DESK_TITLE_SLOT_DP * d).max(self.main_title_widest.1) } else { title_w };
            return Rect::new(hr.title_x + title_w + glass_parts::HEADER_GAP_DP * d + 1.0, glass_parts::header_cy(self.top_ins, d) - h * 0.5 + dy, w, h);
        }
        if self.modern() {
            let sw = if self.available_media_kinds().len() >= 3 { 165.0 } else { MODERN_SWITCH_W_DP };
            let (w, h) = (sw * d, glass_parts::SEG_H_DP * d);
            let right = self.header_rects().trailing.map_or(self.content_left() + self.content_width() - glass_parts::SIDE_DP * d, |t| t.x) - glass_parts::HEADER_GAP_DP * d;
            let x = (right - w).max(self.content_left() + 12.0 * d);
            return Rect::new(x, glass_parts::header_cy(self.top_ins, d) - h * 0.5, w, h);
        }
        if self.desktop {
            // The board's Classic computer header: the switch at the right, 6 dp before the buttons.
            let w = (if self.available_media_kinds().len() >= 3 { 196.0 } else { 132.0 }) * d;
            let x = (self.content_left() + self.content_width() - self.header_right_w() - 6.0 * d - w).max(self.content_left() + 12.0 * d);
            return Rect::new(x, self.top_ins + 12.0 * d, w, 30.0 * d);
        }
        let x = self.main_title_slot().max(12.0 * d);
        let w = (if self.available_media_kinds().len() >= 3 { 162.0 } else { 108.0 }) * d;
        Rect::new(self.content_left() + x, self.top_ins + 12.0 * d, w, 30.0 * d)
    }

    /// True on the screens whose header shows the Manga / Anime pill.
    pub fn shows_media_switch(&self) -> bool {
        // The Extensions page is an opened page: Back and its name, no Manga | Anime control.
        if self.ext_page_open() {
            return false;
        }
        matches!(
            self.screen,
            Screen::Main(MainTab::Library) | Screen::Main(MainTab::Updates) | Screen::Main(MainTab::History) | Screen::Main(MainTab::Browse)
        )
    }

    /// "episodes" on an anime's page, "chapters" on a manga's.
    pub fn detail_unit_plural(&self) -> &'static str {
        if self.detail_manga.as_ref().is_some_and(|m| m.kind == 1) { "episodes" } else { "chapters" }
    }

    /// The chapter the Start / Continue button opens: the one left part way (the latest in the
    /// series when there are several), else the oldest unread one.
    pub fn detail_fab_target(&self) -> Option<(Vec<ChapterItem>, usize)> {
        let chs = self.deduped_detail_chapters();
        if chs.is_empty() {
            return None;
        }
        // The list is newest first, so the first hit is the latest in the series.
        let part_way = chs.iter().position(|c| !c.read && (c.last_page_read > 0 || c.position_ms > 0));
        let target = part_way.or_else(|| chs.iter().rposition(|c| !c.read)).unwrap_or(0);
        Some((chs, target))
    }

    /// The words on that button: what it does and which chapter, with the page when the
    /// chapter was left part way: "Continue reading · Ch 1, page 4".
    pub fn detail_fab_label(&self) -> String {
        let (start, end) = self.detail_fab_label_parts();
        start + &end
    }

    /// The button's words split where a long chapter name may be shortened: the end
    /// (", page 4", or nothing) is always shown whole.
    pub fn detail_fab_label_parts(&self) -> (String, String) {
        let started = self.detail_chapters.iter().any(|c| c.last_page_read > 0 || c.read || c.position_ms > 0);
        let kind = self.detail_manga.as_ref().map_or(0, |m| m.kind);
        let anime = kind == 1;
        let novel = kind == 2;
        let verb = match (started, anime) {
            (true, false) => self.tr("Continue reading"),
            (true, true) => self.tr("Continue watching"),
            (false, false) => self.tr("Start reading"),
            (false, true) => self.tr("Start watching"),
        };
        let Some((chs, i)) = self.detail_fab_target() else { return (verb.to_string(), String::new()) };
        let ch = &chs[i];
        // An episode called only "3" reads better as "Episode 3".
        let name = if anime && ch.name.trim().parse::<f32>().is_ok() { format!("Episode {}", ch.name.trim()) } else { ch.name.clone() };
        let end = if !anime && !ch.read && ch.last_page_read > 0 {
            if novel {
                format!(", {}%", novel_progress_pct(ch.last_page_read))
            } else {
                format!(", page {}", ch.last_page_read + 1)
            }
        } else {
            String::new()
        };
        (format!("{verb} · {name}"), end)
    }

    /// Where the Start / Continue button sits, if the title has chapters. A wide window
    /// puts it under the cover in the left panel; a phone docks it full width along the
    /// bottom, so it never sits on top of a row's buttons (the list stops above it).
    pub fn detail_fab_rect(&self) -> Option<Rect> {
        // The glass page has its main button in the page, not docked.
        if self.detail_chapters.is_empty() || self.selecting_chapters() || self.title_flow_on() {
            return None;
        }
        let d = self.density;
        if self.detail_is_two_pane() {
            let bottom = self.height - self.bot_ins - 16.0 * d;
            let w = self.detail_left_pane_w() - 32.0 * d;
            return Some(Rect::new(16.0 * d, bottom - 48.0 * d, w, 48.0 * d));
        }
        let h = 56.0 * d;
        Some(Rect::new(0.0, self.height - self.bot_ins - h, self.width, h))
    }

    /// The lower edge of a short message: above any bottom bar (selection tray, reader/player
    /// HUD or crop bar, floating nav bar, or the title Start button), near the bottom otherwise.
    pub fn toast_bottom(&self) -> f32 {
        let d = self.density;
        let mut low = if self.floating_bar() { self.nav_bar_rect().y - 12.0 * d } else { self.height - self.bot_ins - 60.0 * d };
        if self.tray_on() {
            low = low.min(self.full_bar_rect().y - 12.0 * d);
        }
        if self.screen == Screen::Reader {
            if self.reader_crop.is_some() {
                low = low.min(self.reader_crop_bar().bar.y - 12.0 * d);
            } else if self.reader.as_ref().is_some_and(|r| r.hud_visible) {
                low = low.min(self.reader_bottom_bar().y - 12.0 * d);
            }
        } else if self.screen == Screen::Player && self.player.as_ref().is_some_and(|p| p.osd_visible) {
            low = low.min(self.player_bottom_bar().y - 12.0 * d);
        }
        match (self.screen == Screen::MangaDetail).then(|| self.detail_fab_rect()).flatten() {
            Some(fab) => low.min(fab.y - 12.0 * d),
            None => low,
        }
    }

    /// How long a message stays up: longer ones and errors get time to be read.
    pub fn toast_secs(msg: &str) -> u64 {
        let lower = msg.to_lowercase();
        let error = ["fail", "couldn't", "can't", "cannot", "error", "http ", "not found", "too long"]
            .iter()
            .any(|w| lower.contains(w));
        let by_length = 3 + msg.chars().count().saturating_sub(40) as u64 / 20;
        by_length.max(if error { 6 } else { 3 }).min(10)
    }

    /// Left edge of the settings gear on a Browse → Sources row (40dp wide),
    /// just left of the Latest button or the arrow.
    /// MANGA, ANIME, NOVELS (or combined) for a repo, from the extensions it lists;
    /// empty while its list has not loaded.
    pub fn repo_kind_label(&self, repo: &ExtensionRepo) -> &'static str {
        let (mut manga, mut anime, mut novel) = (false, false, false);
        for e in self.repo_extensions.iter().filter(|e| e.belongs_to_repo(&repo.url)) {
            match e.kind {
                1 => anime = true,
                2 => novel = true,
                _ => manga = true,
            }
        }
        match (manga, anime, novel) {
            (true, true, true) => "Manga + anime + novels",
            (true, true, false) => "Manga + anime",
            (true, false, true) => "Manga + novels",
            (false, true, true) => "Anime + novels",
            (true, false, false) => "Manga",
            (false, true, false) => "Anime",
            (false, false, true) => "Novels",
            (false, false, false) => "",
        }
    }

    /// Whether an added list gives extensions for the side showing. A list that hasn't
    /// loaded yet counts, so the box doesn't flash up while lists come in.
    pub fn side_has_repo(&self) -> bool {
        let want = self.media_kind();
        self.repos.iter().filter(|r| !self.repo_is_incompatible(r)).any(|r| {
            let lbl = self.repo_kind_label(r);
            if lbl.is_empty() {
                return true;
            }
            match want {
                MediaKind::Manga => lbl.contains("Manga"),
                MediaKind::Anime => lbl.to_ascii_lowercase().contains("anime"),
                MediaKind::Novel => lbl.to_ascii_lowercase().contains("novel"),
            }
        })
    }

    /// Goes up each time the library list is read again (for the host's timing log).
    pub fn list_generation(&self) -> u64 {
        self.list_generation
    }

    /// Reloads the library; with DEDUP on, badges count each chapter once.
    pub(crate) fn reload_library(&mut self, db: &MangaDb) {
        // The same read the host's thread makes during a check (`read_library`).
        let kind = self.kind();
        self.library = library_list(db, kind, self.settings.dedup_chapters, false);
        self.list_generation += 1;
        let counts = [db.count_library(0), db.count_library(1), db.count_library(2)];
        self.library_kind_counts = counts;
        self.private_kind_counts = [
            db.count_private_library(0),
            db.count_private_library(1),
            db.count_private_library(2),
        ];
        self.other_side_count = counts
            .iter()
            .enumerate()
            .filter(|(i, _)| *i as i32 != kind)
            .map(|(_, &c)| c)
            .sum();
        self.reload_continue_items(db);
        self.refresh_alt_titles_cache(db);
    }

    /// Returns the first non-current media kind that has titles in the open library.
    pub fn other_library_kind(&self) -> Option<(MediaKind, usize)> {
        let cur = self.kind() as usize;
        for (i, &c) in self.library_kind_counts.iter().enumerate() {
            if i != cur && c > 0 {
                return Some((MediaKind::from_i32(i as i32), c));
            }
        }
        if self.other_side_count > 0 {
            let fallback = if cur == 1 { MediaKind::Manga } else { MediaKind::Anime };
            return Some((fallback, self.other_side_count));
        }
        None
    }

    /// "2 manga · 1 anime · 3 novels", for the More page across every non-empty side.
    pub fn library_summary(&self) -> String {
        let cur = self.kind() as usize;
        let mut counts = self.library_kind_counts;
        if counts == [0; 3] && (self.library.len() > 0 || self.other_side_count > 0) {
            if cur < 3 {
                counts[cur] = self.library.len();
            }
            let other_idx = if cur == 1 { 0 } else { 1 };
            counts[other_idx] = self.other_side_count;
        }
        let mut parts = Vec::with_capacity(3);
        if counts[0] > 0 {
            parts.push(format!("{} manga", counts[0]));
        }
        if counts[1] > 0 {
            parts.push(format!("{} anime", counts[1]));
        }
        if counts[2] > 0 {
            parts.push(format!("{} {}", counts[2], if counts[2] == 1 { "novel" } else { "novels" }));
        }
        if parts.is_empty() {
            "Nothing in your library yet".into()
        } else {
            parts.join(" · ")
        }
    }

    /// On an empty side, the button that switches to a side with titles.
    pub fn other_side_label(&self) -> Option<String> {
        let (kind, count) = self.other_library_kind()?;
        Some(format!("Switch to {} · {}", kind.label(), titles_label(count)))
    }

    /// The two buttons under an empty Library: Browse sources, then the other side (or
    /// Restore backup when both sides are empty).
    pub fn empty_library_buttons(&self) -> [Rect; 2] {
        if let Some(e) = self.empty_library_layout() {
            return [e.open, e.second];
        }
        let d = self.density;
        let top = self.library_grid_top();
        let view_h = (self.bottom_bar_top() - top).max(1.0);
        let (cx, cw) = (self.content_left(), self.content_width());
        let y = top + view_h * 0.40 + 64.0 * d;
        if cw / d < 480.0 {
            // A narrow phone: one above the other, so the longer label fits.
            let w = cw - 32.0 * d;
            return [Rect::new(cx + 16.0 * d, y, w, 44.0 * d), Rect::new(cx + 16.0 * d, y + 56.0 * d, w, 44.0 * d)];
        }
        let w = (cw - 48.0 * d) * 0.5;
        [Rect::new(cx + 16.0 * d, y, w, 44.0 * d), Rect::new(cx + 32.0 * d + w, y, w, 44.0 * d)]
    }

    pub(super) fn reload_private_library(&mut self, db: &MangaDb) {
        self.private_library = library_list(db, self.kind(), self.settings.dedup_chapters, true);
        self.list_generation += 1;
    }

    pub fn set_dedup_chapters(&mut self, on: bool, db: &MangaDb) {
        self.settings.dedup_chapters = on;
        let _ = db.save_settings(&self.settings);
        self.reload_library(db);
        if self.private_unlocked {
            self.reload_private_library(db);
        }
    }
}
