//! Migrating many manga at once, as in Mihon. The person ticks manga on a
//! source's migrate list; each is searched on the other sources one at a time,
//! the closest title is picked (or they pick one by hand), and then Copy keeps
//! the old entry while Migrate replaces it. Chapters read and categories move.

use super::*;

/// A title counts as the same manga from this score up.
const MATCH_AT: f32 = 0.8;

#[derive(Clone, Debug)]
pub enum BulkState {
    Waiting,
    Searching,
    Found { new: MangaItem, source: String },
    NotFound,
    /// No installed source in the manga's language (the code).
    NoSources(String),
    Migrating,
    Done,
    Failed(String),
}

impl PartialEq for BulkState {
    fn eq(&self, other: &Self) -> bool {
        use BulkState::*;
        match (self, other) {
            (Found { new: a, source: sa }, Found { new: b, source: sb }) => a.source_id == b.source_id && a.url == b.url && sa == sb,
            (Failed(a), Failed(b)) | (NoSources(a), NoSources(b)) => a == b,
            (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
        }
    }
}

#[derive(Clone, Debug)]
pub struct BulkItem {
    pub old: MangaItem,
    pub state: BulkState,
    /// Ticked to be moved.
    pub include: bool,
    /// What it was matched to, kept while it moves.
    pub target: Option<MangaItem>,
    /// Sources to search for it, best first: those in its old source's language.
    pub targets: Vec<(i64, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct BulkMigrate {
    pub items: Vec<BulkItem>,
    /// The item being searched and the sources yet to answer.
    pub current: Option<usize>,
    pub waiting: HashSet<i64>,
    /// (rank of the source, title score, result) for the current item.
    pub candidates: Vec<(usize, f32, MangaItem)>,
    /// The item being matched by hand.
    pub pick: Option<usize>,
    pub delete_old: bool,
}

impl BulkMigrate {
    pub fn found(&self) -> usize {
        self.items.iter().filter(|i| matches!(i.state, BulkState::Found { .. })).count()
    }
    pub fn searching(&self) -> bool {
        self.items.iter().any(|i| matches!(i.state, BulkState::Waiting | BulkState::Searching))
    }
    pub fn migrating(&self) -> bool {
        self.items.iter().any(|i| i.state == BulkState::Migrating)
    }
}

/// Lowercase letters and digits only, words split by single spaces.
fn normalise(t: &str) -> String {
    let mapped: String = t.chars().map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' }).collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How alike two titles are, 0 to 1: 1 when they differ only in case,
/// spaces and punctuation; otherwise the share of letter pairs in common.
pub fn title_match(a: &str, b: &str) -> f32 {
    let (a, b) = (normalise(a), normalise(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let pairs = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.chars().filter(|c| *c != ' ').collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (pa, mut pb) = (pairs(&a), pairs(&b));
    if pa.is_empty() || pb.is_empty() {
        return 0.0;
    }
    let total = (pa.len() + pb.len()) as f32;
    let mut common = 0;
    for p in &pa {
        if let Some(i) = pb.iter().position(|q| q == p) {
            pb.swap_remove(i);
            common += 1;
        }
    }
    2.0 * common as f32 / total
}

impl AppState {
    pub fn toggle_migrate_select(&mut self, manga_id: i64) {
        if !self.migrate_selected.remove(&manga_id) {
            self.migrate_selected.insert(manga_id);
        }
    }

    /// Tick every manga on the list, or untick all when all are ticked.
    pub fn select_all_for_migrate(&mut self) {
        let ids: Vec<i64> = self.migrate_source_mangas().iter().map(|m| m.id).collect();
        if ids.iter().all(|id| self.migrate_selected.contains(id)) {
            self.migrate_selected.clear();
        } else {
            self.migrate_selected.extend(ids);
        }
    }

    /// Bulk-migrate the manga ticked on one source's list.
    pub fn start_bulk_migrate(&mut self) {
        let olds: Vec<MangaItem> =
            self.migrate_source_mangas().into_iter().filter(|m| self.migrate_selected.contains(&m.id)).collect();
        self.migrate_selected.clear();
        self.start_bulk(olds);
    }

    pub fn toggle_migrate_source_select(&mut self, source_id: i64) {
        if !self.migrate_sources_selected.remove(&source_id) {
            self.migrate_sources_selected.insert(source_id);
        }
    }

    /// Bulk-migrate every manga of the sources ticked on the Migrate tab.
    pub fn start_bulk_migrate_sources(&mut self) {
        let mut olds: Vec<MangaItem> =
            self.library.iter().filter(|m| self.migrate_sources_selected.contains(&m.source_id)).cloned().collect();
        olds.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        self.migrate_sources_selected.clear();
        self.start_bulk(olds);
    }

    /// The language of a source, even one no longer installed: from the source,
    /// else from the repo's extension that holds it, else from "(XX)" in its name.
    pub fn source_lang(&self, source_id: i64) -> Option<String> {
        if let Some(s) = self.resolve_source_info(source_id) {
            return Some(s.lang.to_ascii_lowercase());
        }
        if let Some(e) = self.repo_extensions.iter().find(|e| e.source_ids.contains(&source_id)) {
            return Some(e.lang.to_ascii_lowercase());
        }
        let name = self.backup_source_names.get(&source_id)?;
        let inner = name.trim_end().strip_suffix(')')?.rsplit_once('(')?.1;
        (2..=6).contains(&inner.len()).then(|| inner.to_ascii_lowercase())
    }

    /// Where to look for a manga from `old_source`: installed sources in the
    /// same language (plus multi-language ones if those are ticked). A source
    /// that covers many languages falls back to the ticked languages.
    fn bulk_targets_for(&self, old_source: i64) -> (Vec<(i64, String)>, String) {
        let lang = self.source_lang(old_source).unwrap_or_else(|| "all".into());
        let multi_ok = self.settings.source_langs.is_empty() || self.settings.source_langs.iter().any(|l| l == "all");
        let targets = self
            .all_searchable_sources_any_lang()
            .into_iter()
            .filter(|s| s.id != old_source && !s.is_local)
            .filter(|s| {
                let sl = s.lang.to_ascii_lowercase();
                if lang == "all" {
                    self.lang_ok(&sl)
                } else {
                    sl == lang || (sl == "all" && multi_ok)
                }
            })
            .map(|s| (s.id, format!("{} ({})", s.name, s.lang.to_ascii_uppercase())))
            .collect();
        (targets, lang)
    }

    fn start_bulk(&mut self, olds: Vec<MangaItem>) {
        if olds.is_empty() {
            self.toast("Tick what to migrate first");
            return;
        }
        let items: Vec<BulkItem> = olds
            .into_iter()
            .map(|old| {
                let (targets, lang) = self.bulk_targets_for(old.source_id);
                let (state, include) =
                    if targets.is_empty() { (BulkState::NoSources(lang), false) } else { (BulkState::Waiting, true) };
                BulkItem { old, state, include, target: None, targets }
            })
            .collect();
        self.bulk = Some(BulkMigrate { items, ..Default::default() });
        self.push_screen(Screen::BulkMigrate);
        self.next_bulk_search();
    }

    /// Search the next manga still waiting, on every target source.
    fn next_bulk_search(&mut self) {
        let Some(b) = self.bulk.as_mut() else { return };
        b.current = None;
        b.waiting.clear();
        b.candidates.clear();
        let Some(i) = b.items.iter().position(|it| it.state == BulkState::Waiting) else { return };
        b.items[i].state = BulkState::Searching;
        b.current = Some(i);
        let query = b.items[i].old.title.clone();
        for (sid, _) in &b.items[i].targets {
            b.waiting.insert(*sid);
            self.cmds.push(AppCmd::FetchMigrateMatch { source_id: *sid, query: query.clone() });
        }
    }

    /// A source answered a search; if it was for the manga being matched, keep
    /// its close titles, and once every source has answered pick the best.
    pub(super) fn bulk_on_answer(&mut self, source_id: i64, query: &str, items: &[MangaItem]) {
        let Some(b) = self.bulk.as_mut() else { return };
        let Some(i) = b.current else { return };
        if b.items[i].old.title != query || !b.waiting.remove(&source_id) {
            return;
        }
        let rank = b.items[i].targets.iter().position(|(sid, _)| *sid == source_id).unwrap_or(usize::MAX);
        for m in items {
            let score = title_match(query, &m.title);
            if score >= MATCH_AT {
                b.candidates.push((rank, score, m.clone()));
            }
        }
        // Wait for the rest unless a title matched exactly.
        if !b.waiting.is_empty() && !b.candidates.iter().any(|c| c.1 >= 1.0) {
            return;
        }
        let best = b
            .candidates
            .iter()
            .max_by(|x, y| x.1.total_cmp(&y.1).then_with(|| y.0.cmp(&x.0)))
            .map(|(rank, _, m)| (*rank, m.clone()));
        let item = &mut b.items[i];
        if item.state == BulkState::Searching {
            match best {
                Some((rank, new)) => {
                    let source = item.targets.get(rank).map(|t| t.1.clone()).unwrap_or_default();
                    item.state = BulkState::Found { new, source };
                }
                None => {
                    item.state = BulkState::NotFound;
                    item.include = false;
                }
            }
        }
        self.next_bulk_search();
    }

    /// Match item `i` by hand on the normal migrate search page.
    pub fn bulk_pick(&mut self, i: usize) {
        let Some(old) = self.bulk.as_ref().and_then(|b| b.items.get(i)).map(|it| it.old.clone()) else { return };
        if let Some(b) = self.bulk.as_mut() {
            b.pick = Some(i);
        }
        self.migrate_manga = Some(old.clone());
        self.migrate_confirm = None;
        self.push_screen(Screen::MigrateSearch);
        self.run_migrate_search(old.title);
    }

    /// A cover was tapped on the search page while matching by hand. Returns
    /// false when no hand match is under way.
    pub(super) fn bulk_take_pick(&mut self, new: MangaItem, source: String) -> bool {
        let Some(b) = self.bulk.as_mut() else { return false };
        let Some(i) = b.pick.take() else { return false };
        if let Some(it) = b.items.get_mut(i) {
            it.state = BulkState::Found { new, source };
            it.include = true;
        }
        if let Some((prev, _)) = self.back_stack.pop() {
            self.screen = prev;
            self.refresh_secure_screen();
            self.sync_inline_search();
        }
        true
    }

    pub fn toggle_bulk_include(&mut self, i: usize) {
        if let Some(it) = self.bulk.as_mut().and_then(|b| b.items.get_mut(i)) {
            if matches!(it.state, BulkState::Found { .. } | BulkState::Searching | BulkState::Waiting) {
                it.include = !it.include;
            }
        }
    }

    /// Move every ticked, matched manga: fetch its chapters on the new source,
    /// then carry over what was read. `delete_old` false is Copy.
    pub fn run_bulk_migrate(&mut self, delete_old: bool, _now_ms: i64, _db: &MangaDb) {
        let Some(b) = self.bulk.as_mut() else { return };
        b.delete_old = delete_old;
        let mut n = 0;
        for it in b.items.iter_mut() {
            if let (true, BulkState::Found { new, .. }) = (it.include, &it.state) {
                let new = new.clone();
                self.cmds.push(AppCmd::FetchChapters { source_id: new.source_id, manga_url: new.url.clone(), manga_title: new.title.clone(), background: false });
                it.target = Some(new);
                it.state = BulkState::Migrating;
                n += 1;
            }
        }
        if n == 0 {
            self.toast("Nothing ticked and matched to move");
        } else {
            let verb = if delete_old { "Migrating" } else { "Copying" };
            self.toast(format!("{verb} {n} manga..."));
        }
    }

    /// Chapters arrived for a manga being moved. Returns true when they were.
    pub(super) fn bulk_on_chapters(
        &mut self,
        source_id: i64,
        manga_url: &str,
        chapters: &[ChapterItem],
        error: &Option<String>,
        now_ms: i64,
        db: &MangaDb,
    ) -> bool {
        let Some(b) = self.bulk.as_mut() else { return false };
        let delete_old = b.delete_old;
        let Some(it) = b.items.iter_mut().find(|it| {
            it.state == BulkState::Migrating && it.target.as_ref().is_some_and(|t| t.source_id == source_id && t.url == manga_url)
        }) else {
            return false;
        };
        let new = it.target.clone().unwrap_or_default();
        let mut moved: Option<i64> = None;
        it.state = match error {
            Some(e) => BulkState::Failed(e.clone()),
            None if chapters.is_empty() => BulkState::Failed("No chapters or episodes found. Original kept.".into()),
            None => match db.migrate_manga(it.old.id, &new, chapters, true, true, delete_old, now_ms) {
                Ok(saved) => {
                    moved = Some(saved.id);
                    BulkState::Done
                }
                Err(e) => BulkState::Failed(e.to_string()),
            },
        };
        if !b.migrating() {
            let done = b.items.iter().filter(|i| i.state == BulkState::Done).count();
            let failed = b.items.iter().filter(|i| matches!(i.state, BulkState::Failed(_))).count();
            let verb = if delete_old { "Migrated" } else { "Copied" };
            let msg = if failed > 0 { format!("{verb} {done} manga, {failed} failed") } else { format!("{verb} {done} manga") };
            self.reload_library(db);
            self.toast(msg);
        }
        if let Some(id) = moved {
            self.tracking_after_migration(id, db);
        }
        true
    }

    /// Back on the bulk page: not while manga are moving; otherwise it ends.
    pub(super) fn bulk_back(&mut self) -> bool {
        match self.screen {
            Screen::BulkMigrate => {
                if self.bulk.as_ref().is_some_and(|b| b.migrating()) {
                    self.toast("Wait until the manga have moved");
                    return true;
                }
                self.bulk = None;
                false
            }
            Screen::MigrateSearch => {
                if let Some(b) = self.bulk.as_mut() {
                    b.pick = None;
                }
                false
            }
            _ => false,
        }
    }

    /// Rows of the bulk page: 76 dp each, under the top bar. The left edge
    /// ticks or unticks; the rest matches by hand. The bottom bar holds
    /// Copy and Migrate.
    pub fn bulk_bar_top(&self) -> f32 {
        self.height - self.bot_ins - 64.0 * self.density
    }

    pub(super) fn handle_bulk_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let d = self.density;
        if y >= self.bulk_bar_top() {
            let delete_old = x >= self.width * 0.5;
            self.run_bulk_migrate(delete_old, now_epoch_ms(), db);
            return;
        }
        let rel = y - self.header_bottom() + self.scroll_y;
        if rel < 0.0 {
            return;
        }
        let i = (rel / (BULK_ROW_H * d)) as usize;
        let Some(state) = self.bulk.as_ref().and_then(|b| b.items.get(i)).map(|it| it.state.clone()) else { return };
        if matches!(state, BulkState::Migrating | BulkState::Done) {
            return;
        }
        if x < 56.0 * d {
            self.toggle_bulk_include(i);
        } else {
            self.bulk_pick(i);
        }
    }
}

pub const BULK_ROW_H: f32 = 76.0;

fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
