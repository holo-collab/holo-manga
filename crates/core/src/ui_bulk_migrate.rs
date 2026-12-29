//! Migrating many manga at once, as in Mihon. The person ticks manga on a
//! source's migrate list; each is searched on the other sources one at a time,
//! the closest title is picked (or they pick one by hand), and then Copy keeps
//! the old entry while Migrate replaces it. Chapters read and categories move.

use super::*;

/// A title counts as the same manga from this score up.
const MATCH_AT: f32 = 0.8;
/// Exact or edition-tag-stripped exact matches resolve immediately when no higher-priority
/// source is still pending.
const EXACT_EARLY_SCORE: f32 = 0.98;
/// Maximum titles searched in parallel during bulk migration.
pub const BULK_SEARCH_CONCURRENCY: usize = 4;
/// Maximum titles fetching chapters & migrating in parallel during bulk migration.
pub const BULK_MIGRATE_CONCURRENCY: usize = 4;
/// Hard ceiling per bulk search wave (or metadata lookup) so a slow/dropped source never leaves
/// an item stuck on "Searching..." forever.
pub const BULK_SEARCH_TIMEOUT_MS: u64 = 25_000;
/// Grace window after a strong match arrives when searching all sources without priority.
pub const BULK_MATCH_GRACE_MS: u64 = 4_000;
/// Grace window after a match arrives when waiting for higher-priority sources.
pub const BULK_PRIORITY_GRACE_MS: u64 = 8_000;
/// Cap on raw returned items cached per active slot for zero-network re-scoring on metadata arrival.
const BULK_RAW_CAP: usize = 48;

#[derive(Clone, Debug)]
pub enum BulkState {
    Waiting,
    Searching,
    Found { new: MangaItem, source: String },
    NotFound,
    /// No installed source in the manga's language (the code).
    NoSources(String),
    /// Queued to migrate once a parallel worker slot opens.
    Queued,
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

#[derive(Clone, Debug)]
pub enum MigrateTargetsNext {
    /// Configuring default migration targets; bottom button saves and returns.
    Configure,
    /// Pending bulk migration; bottom button saves and starts `Screen::BulkMigrate`.
    Bulk(Vec<MangaItem>),
    /// Opened from `Screen::MigrateSearch`; bottom button saves, returns, and re-runs search.
    Research,
}

#[derive(Clone, Debug)]
pub struct MigrateTargetsState {
    /// Ordered list of selected target source IDs (index 0 = highest priority).
    pub selected: Vec<i64>,
    pub next: MigrateTargetsNext,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MigrateTargetRow {
    QuickBar,
    Section(String),
    Selected { rank: usize, source_id: i64 },
    Unselected { source_id: i64 },
}

pub const MIGRATE_TARGET_ROW_H: f32 = 64.0;
pub const MIGRATE_TARGET_QUICK_H: f32 = 48.0;
pub const MIGRATE_TARGET_SEC_H: f32 = 34.0;

#[derive(Clone, Debug, Default)]
pub struct BulkSearchSlot {
    pub waiting: HashSet<i64>,
    pub candidates: Vec<(usize, f32, MangaItem)>,
    /// Raw items returned by target sources so arriving metadata synonyms can match immediately
    /// without re-querying every source.
    pub raw_results: Vec<(usize, MangaItem)>,
    /// Primary title + fallback synonyms from trackers, cached metadata, and descriptions.
    pub queries: Vec<String>,
    /// Index into `queries` currently in flight.
    pub query_idx: usize,
    /// When the current search wave or metadata request started (ms).
    pub started_ms: u64,
    /// When the first candidate >= MATCH_AT arrived in the current wave (ms).
    pub first_match_ms: Option<u64>,
    /// True once an on-demand metadata lookup has been requested for this item.
    pub meta_requested: bool,
    /// True while waiting for `Event::MigrateMeta` to return.
    pub meta_pending: bool,
}

#[derive(Clone, Debug, Default)]
pub struct BulkMigrate {
    pub items: Vec<BulkItem>,
    /// In-flight parallel searches keyed by item index (up to `BULK_SEARCH_CONCURRENCY`).
    pub active_searches: HashMap<usize, BulkSearchSlot>,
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
        self.items.iter().any(|i| matches!(i.state, BulkState::Queued | BulkState::Migrating))
    }
    pub fn active_migrates(&self) -> usize {
        self.items.iter().filter(|i| i.state == BulkState::Migrating).count()
    }
    /// True when leaving `Screen::BulkMigrate` would discard unfinished searches,
    /// matched titles, manual selections, or failed items needing review.
    pub fn needs_leave_confirm(&self) -> bool {
        self.items.iter().any(|i| {
            matches!(
                i.state,
                BulkState::Waiting
                    | BulkState::Searching
                    | BulkState::Found { .. }
                    | BulkState::NotFound
                    | BulkState::Failed(_)
            )
        })
    }
}

fn fold_diacritic(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => 'i',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// Lowercase letters and digits only, words split by single spaces, folding common diacritics,
/// collapsing apostrophes (`Reader's` -> `readers`), and normalizing `&` -> `and`.
pub(super) fn normalise(t: &str) -> String {
    let mut mapped = String::with_capacity(t.len() + 8);
    for c in t.chars() {
        if c == '\'' || c == '\u{2019}' || c == '\u{2018}' || c == '`' {
            continue;
        }
        if c == '&' {
            mapped.push_str(" and ");
            continue;
        }
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                mapped.push(fold_diacritic(lc));
            }
        } else {
            mapped.push(' ');
        }
    }
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_edition_tag(tag: &str) -> bool {
    let norm = normalise(tag);
    matches!(
        norm.as_str(),
        "official"
            | "official translation"
            | "official colored"
            | "official full color"
            | "colored"
            | "full color"
            | "color"
            | "fan colored"
            | "digital"
            | "digital colored"
            | "digital colored comics"
            | "uncensored"
            | "raw"
            | "scan"
            | "scans"
            | "ln"
            | "wn"
            | "light novel"
            | "web novel"
            | "novel"
            | "manga"
            | "manhwa"
            | "manhua"
            | "anime"
            | "comic"
            | "comics"
            | "webtoon"
            | "tapas"
            | "tappytoon"
            | "lezhin"
            | "manta"
            | "vertical"
            | "scroll"
            | "en"
            | "eng"
            | "english"
            | "jp"
            | "jpn"
            | "kr"
            | "cn"
            | "complete"
            | "completed"
            | "remastered"
            | "hd"
            | "hq"
            | "fixed"
            | "simulpub"
            | "promo"
            | "official digital"
    )
}

/// Strips common format/edition tags like `(Official)`, `(LN)`, `(Web Novel)`, `[Colored]`,
/// or trailing ` - Web Novel` / ` - Light Novel` so edition variants match cleanly.
pub(super) fn strip_edition_tags(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    loop {
        let mut changed = false;
        let t = s.trim();
        for (open, close) in [('(', ')'), ('[', ']'), ('\u{3010}', '\u{3011}')] {
            if let Some(rest) = t.strip_suffix(close) {
                if let Some(idx) = rest.rfind(open) {
                    let inner = &rest[idx + open.len_utf8()..];
                    let prefix = rest[..idx].trim();
                    if !prefix.is_empty() && is_edition_tag(inner) {
                        s = prefix.to_string();
                        changed = true;
                        break;
                    }
                }
            }
            if let Some(rest) = t.strip_prefix(open) {
                if let Some(idx) = rest.find(close) {
                    let inner = &rest[..idx];
                    let suffix = rest[idx + close.len_utf8()..].trim();
                    if !suffix.is_empty() && is_edition_tag(inner) {
                        s = suffix.to_string();
                        changed = true;
                        break;
                    }
                }
            }
        }
        if !changed {
            let trimmed = s.trim();
            for sep in [" - ", " \u{2013} ", " \u{2014} ", ": "] {
                if let Some((left, right)) = trimmed.rsplit_once(sep) {
                    let left = left.trim();
                    if !left.is_empty() && is_edition_tag(right) {
                        s = left.to_string();
                        changed = true;
                        break;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    s
}

fn strip_leading_article(norm: &str) -> &str {
    for prefix in ["the ", "a ", "an "] {
        if let Some(rest) = norm.strip_prefix(prefix) {
            if rest.chars().count() >= 4 {
                return rest;
            }
        }
    }
    norm
}

fn is_sequel_or_spinoff_word(w: &str) -> bool {
    matches!(
        w,
        "2" | "3"
            | "4"
            | "5"
            | "ii"
            | "iii"
            | "iv"
            | "2nd"
            | "3rd"
            | "season"
            | "part"
            | "sequel"
            | "gaiden"
            | "spinoff"
            | "spin"
            | "side"
            | "extra"
            | "ex"
            | "anthology"
            | "after"
            | "ova"
            | "movie"
            | "special"
            | "prologue"
            | "epilogue"
            | "zero"
            | "return"
            | "returns"
            | "reborn"
            | "reloaded"
            | "doujin"
            | "doujinshi"
            | "oneshot"
            | "4koma"
    )
}

fn bigram_dice(a: &str, b: &str) -> f32 {
    let pairs = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.chars().filter(|c| *c != ' ').collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (pa, mut pb) = (pairs(a), pairs(b));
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

/// How alike two titles are, 0 to 1: 1 when they differ only in case, spaces, punctuation,
/// apostrophes, `&`/`and`, or diacritics; 0.98 when they match after stripping edition tags
/// like `(Official)` or `(Web Novel)`; 0.95 when only a leading article differs; 0.86 for safe
/// high-ratio word containment without sequel/spin-off words; otherwise bigram Dice.
pub fn title_match(a: &str, b: &str) -> f32 {
    let (na, nb) = (normalise(a), normalise(b));
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    let (sa, sb) = (normalise(&strip_edition_tags(a)), normalise(&strip_edition_tags(b)));
    if !sa.is_empty() && sa == sb {
        return 0.98;
    }
    let (aa, ab) = (strip_leading_article(&sa), strip_leading_article(&sb));
    if !aa.is_empty() && aa == ab {
        return 0.95;
    }
    let mut best = bigram_dice(&na, &nb).max(bigram_dice(&sa, &sb));
    // High-ratio word containment (e.g. "Please Leave Me Alone" vs "Please Leave Me Alone Novel")
    // without falsely matching sequels or spin-offs ("Solo Leveling" vs "Solo Leveling: Ragnarok").
    let wa: Vec<&str> = aa.split_whitespace().collect();
    let wb: Vec<&str> = ab.split_whitespace().collect();
    let (short, long) = if wa.len() <= wb.len() { (&wa, &wb) } else { (&wb, &wa) };
    if short.len() >= 2 && short.len() * 4 >= long.len() * 3 {
        let all_contained = short.iter().all(|w| long.contains(w));
        if all_contained {
            let extra_has_sequel = long.iter().filter(|w| !short.contains(w)).any(|w| is_sequel_or_spinoff_word(w));
            if !extra_has_sequel {
                best = best.max(0.86);
            }
        }
    }
    best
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

    /// Configured target source IDs in priority order for the active side (Manga/Anime).
    /// Empty means "use all searchable sources" (default).
    pub fn migrate_target_ids(&self) -> &[i64] {
        if self.kind() == 1 {
            &self.settings.migrate_anime_sources
        } else {
            &self.settings.migrate_sources
        }
    }

    pub fn migrate_target_ids_mut(&mut self) -> &mut Vec<i64> {
        if self.kind() == 1 {
            &mut self.settings.migrate_anime_sources
        } else {
            &mut self.settings.migrate_sources
        }
    }

    /// All installed non-local, non-addon sources of the active kind that can serve as migration targets.
    pub fn migrate_available_sources(&self) -> Vec<SourceInfo> {
        self.all_searchable_sources_any_lang()
            .into_iter()
            .filter(|s| !s.is_local && !is_torrentio_source(s.id))
            .collect()
    }

    /// Configured target source IDs that are currently installed for the active side, in priority order.
    pub fn active_migrate_target_ids(&self) -> Vec<i64> {
        let avail: HashSet<i64> = self.migrate_available_sources().into_iter().map(|s| s.id).collect();
        let mut seen = HashSet::new();
        self.migrate_target_ids()
            .iter()
            .copied()
            .filter(|id| avail.contains(id) && seen.insert(*id))
            .collect()
    }

    /// Opens the migration target & priority picker screen.
    pub fn open_migrate_targets(&mut self, next: MigrateTargetsNext) {
        let selected = self.active_migrate_target_ids();
        self.migrate_targets = Some(MigrateTargetsState { selected, next });
        self.push_screen(Screen::MigrateTargets);
    }

    /// Opens target & priority picker before bulk-migrating the manga ticked on `Screen::MigrateSource`.
    pub fn prepare_bulk_migrate(&mut self) {
        let olds: Vec<MangaItem> =
            self.migrate_source_mangas().into_iter().filter(|m| self.migrate_selected.contains(&m.id)).collect();
        if olds.is_empty() {
            self.toast(self.tr("Tick what to migrate first"));
            return;
        }
        self.open_migrate_targets(MigrateTargetsNext::Bulk(olds));
    }

    /// Opens target & priority picker before bulk-migrating every manga of the sources ticked on `Screen::MigrateList`.
    pub fn prepare_bulk_migrate_sources(&mut self) {
        let mut olds: Vec<MangaItem> =
            self.library.iter().filter(|m| self.migrate_sources_selected.contains(&m.source_id)).cloned().collect();
        if olds.is_empty() {
            self.toast(self.tr("Tick what to migrate first"));
            return;
        }
        olds.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        self.open_migrate_targets(MigrateTargetsNext::Bulk(olds));
    }

    /// Quick chips at the top of `Screen::MigrateTargets`: [Pinned, Select all, All sources].
    pub fn migrate_targets_quick_chips(&self) -> [Rect; 3] {
        let d = self.density;
        let per = if self.desktop { 8.4 } else { 7.2 };
        let labels = [self.tr("Pinned"), self.tr("Select all"), self.tr("Use all")];
        let y = self.header_bottom() - self.scroll_y + (MIGRATE_TARGET_QUICK_H - super::glass_parts::SEG_H_DP) * 0.5 * d;
        let mut x = self.content_left() + 16.0 * d;
        std::array::from_fn(|i| {
            let w = (labels[i].chars().count() as f32 * per + 2.0 * super::glass_parts::CHIP_PAD_DP) * d;
            let r = Rect::new(x, y, w, super::glass_parts::SEG_H_DP * d);
            x += w + super::glass_parts::CHIP_GAP_DP * d;
            r
        })
    }

    /// Layout rows for `Screen::MigrateTargets`: `(y_from_header, height, row)`.
    pub fn migrate_targets_layout(&self) -> Vec<(f32, f32, MigrateTargetRow)> {
        let d = self.density;
        let mut out = vec![(0.0, MIGRATE_TARGET_QUICK_H * d, MigrateTargetRow::QuickBar)];
        let mut y = MIGRATE_TARGET_QUICK_H * d;
        let avail = self.migrate_available_sources();
        let avail_set: HashSet<i64> = avail.iter().map(|s| s.id).collect();
        let selected: Vec<i64> = self
            .migrate_targets
            .as_ref()
            .map(|t| t.selected.iter().copied().filter(|id| avail_set.contains(id)).collect())
            .unwrap_or_default();
        let sel_set: HashSet<i64> = selected.iter().copied().collect();
        if !selected.is_empty() {
            let lbl = crate::i18n::interpolate(
                self.tr("Priority order ({n}) · searched first"),
                &[("n", &selected.len().to_string())],
            );
            out.push((y, MIGRATE_TARGET_SEC_H * d, MigrateTargetRow::Section(lbl)));
            y += MIGRATE_TARGET_SEC_H * d;
            for (rank, sid) in selected.iter().copied().enumerate() {
                out.push((y, MIGRATE_TARGET_ROW_H * d, MigrateTargetRow::Selected { rank, source_id: sid }));
                y += MIGRATE_TARGET_ROW_H * d;
            }
        }
        let unselected: Vec<i64> = avail.iter().map(|s| s.id).filter(|id| !sel_set.contains(id)).collect();
        if !unselected.is_empty() {
            let lbl = if selected.is_empty() {
                crate::i18n::interpolate(
                    self.tr("Installed sources ({n}) · tap to select & prioritize"),
                    &[("n", &unselected.len().to_string())],
                )
            } else {
                crate::i18n::interpolate(
                    self.tr("Other sources ({n}) · tap to include"),
                    &[("n", &unselected.len().to_string())],
                )
            };
            out.push((y, MIGRATE_TARGET_SEC_H * d, MigrateTargetRow::Section(lbl)));
            y += MIGRATE_TARGET_SEC_H * d;
            for sid in unselected {
                out.push((y, MIGRATE_TARGET_ROW_H * d, MigrateTargetRow::Unselected { source_id: sid }));
                y += MIGRATE_TARGET_ROW_H * d;
            }
        }
        out
    }

    pub fn migrate_targets_toggle(&mut self, source_id: i64) {
        let Some(t) = self.migrate_targets.as_mut() else { return };
        if let Some(pos) = t.selected.iter().position(|&id| id == source_id) {
            t.selected.remove(pos);
        } else {
            t.selected.push(source_id);
        }
    }

    pub fn migrate_targets_move(&mut self, rank: usize, up: bool) {
        let Some(t) = self.migrate_targets.as_mut() else { return };
        if up {
            if rank > 0 && rank < t.selected.len() {
                t.selected.swap(rank, rank - 1);
            }
        } else if rank + 1 < t.selected.len() {
            t.selected.swap(rank, rank + 1);
        }
    }

    pub fn confirm_migrate_targets(&mut self, db: &MangaDb) {
        let Some(state) = self.migrate_targets.take() else { return };
        let avail: HashSet<i64> = self.migrate_available_sources().into_iter().map(|s| s.id).collect();
        let mut seen = HashSet::new();
        let clean: Vec<i64> = state.selected.into_iter().filter(|id| avail.contains(id) && seen.insert(*id)).collect();
        *self.migrate_target_ids_mut() = clean;
        let _ = db.save_settings(&self.settings);
        if let Some((prev, prev_scroll)) = self.back_stack.pop() {
            self.screen = prev;
            self.scroll_y = prev_scroll;
            self.max_scroll = self.max_scroll.max(prev_scroll);
            self.bar_mini = false;
            self.bar_scroll = self.scroll_y;
            self.fling_vel = 0.0;
            self.refresh_secure_screen();
            self.sync_inline_search();
        }
        match state.next {
            MigrateTargetsNext::Configure => {
                let n = self.migrate_target_ids().len();
                if n == 0 {
                    self.toast(self.tr("Migration will search all sources"));
                } else {
                    self.toast(crate::i18n::interpolate(
                        self.tr("Saved {n} prioritized migration sources"),
                        &[("n", &n.to_string())],
                    ));
                }
            }
            MigrateTargetsNext::Bulk(olds) => {
                self.migrate_selected.clear();
                self.migrate_sources_selected.clear();
                self.start_bulk(olds);
            }
            MigrateTargetsNext::Research => {
                let q = self.migrate_query.clone();
                self.run_migrate_search(q);
            }
        }
    }

    pub(super) fn handle_migrate_targets_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let d = self.density;
        if y >= self.bulk_bar_top() {
            self.confirm_migrate_targets(db);
            return;
        }
        let rel = y - self.header_bottom() + self.scroll_y;
        if rel < 0.0 {
            return;
        }
        let Some((_, _, row)) = self.migrate_targets_layout().into_iter().find(|(ry, rh, _)| rel >= *ry && rel < ry + rh) else {
            return;
        };
        let (cx, cw) = (self.content_left(), self.content_width());
        match row {
            MigrateTargetRow::QuickBar => {
                let chips = self.migrate_targets_quick_chips();
                let half = super::glass_parts::CHIP_GAP_DP * 0.5 * d;
                match chips.iter().position(|c| x >= c.x - half && x < c.x + c.w + half) {
                    Some(0) => {
                        let pinned_names = self.pinned_source_names();
                        let pinned: Vec<i64> = self
                            .migrate_available_sources()
                            .into_iter()
                            .filter(|s| {
                                self.settings.pinned_sources.contains(&s.id)
                                    || pinned_names.contains(&s.name.to_lowercase())
                            })
                            .map(|s| s.id)
                            .collect();
                        if pinned.is_empty() {
                            self.toast(self.tr("No pinned sources yet"));
                        } else if let Some(t) = self.migrate_targets.as_mut() {
                            t.selected = pinned;
                        }
                    }
                    Some(1) => {
                        let all: Vec<i64> = self.migrate_available_sources().into_iter().map(|s| s.id).collect();
                        if let Some(t) = self.migrate_targets.as_mut() {
                            t.selected = all;
                        }
                    }
                    Some(2) => {
                        if let Some(t) = self.migrate_targets.as_mut() {
                            t.selected.clear();
                        }
                    }
                    _ => {}
                }
            }
            MigrateTargetRow::Section(_) => {}
            MigrateTargetRow::Selected { rank, source_id } => {
                let right = cx + cw;
                if x >= right - 134.0 * d && x < right - 96.0 * d {
                    self.migrate_targets_move(rank, true);
                } else if x >= right - 96.0 * d && x < right - 58.0 * d {
                    self.migrate_targets_move(rank, false);
                } else {
                    self.migrate_targets_toggle(source_id);
                }
            }
            MigrateTargetRow::Unselected { source_id } => {
                self.migrate_targets_toggle(source_id);
            }
        }
    }

    /// Where to look for a manga from `old_source`: if the user selected specific
    /// migration target sources, search ONLY those in their priority order; otherwise
    /// fall back to installed sources in the same language (plus generic sources).
    fn bulk_targets_for(&self, old_source: i64) -> (Vec<(i64, String)>, String) {
        let lang = self.source_lang(old_source).unwrap_or_else(|| "all".into());
        let configured = self.active_migrate_target_ids();
        if !configured.is_empty() {
            let avail: HashMap<i64, SourceInfo> = self
                .migrate_available_sources()
                .into_iter()
                .filter(|s| s.id != old_source)
                .map(|s| (s.id, s))
                .collect();
            let targets = configured
                .into_iter()
                .filter_map(|sid| {
                    avail.get(&sid).map(|s| (s.id, format!("{} ({})", s.name, s.lang.to_ascii_uppercase())))
                })
                .collect();
            return (targets, lang);
        }
        let targets = self
            .all_searchable_sources_any_lang()
            .into_iter()
            .filter(|s| s.id != old_source && !s.is_local && !is_torrentio_source(s.id))
            .filter(|s| {
                let sl = s.lang.to_ascii_lowercase();
                if ui_languages::is_generic_lang(&lang) {
                    self.lang_ok(&sl)
                } else {
                    sl == lang || ui_languages::is_generic_lang(&sl)
                }
            })
            .map(|s| (s.id, format!("{} ({})", s.name, s.lang.to_ascii_uppercase())))
            .collect();
        (targets, lang)
    }

    fn start_bulk(&mut self, olds: Vec<MangaItem>) {
        if olds.is_empty() {
            self.toast(self.tr("Tick what to migrate first"));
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
        self.fill_bulk_searches();
    }

    fn bulk_now_ms(&self) -> u64 {
        if self.clock_ms > 0 { self.clock_ms } else { crate::time::now_ms_u64() }
    }

    /// Launch searches for waiting manga up to `BULK_SEARCH_CONCURRENCY` in flight at once.
    fn fill_bulk_searches(&mut self) {
        let len = match self.bulk.as_ref() {
            Some(b) => b.items.len(),
            None => return,
        };
        let now = self.bulk_now_ms();
        for i in 0..len {
            let (in_flight, waiting_now, old) = {
                let Some(b) = self.bulk.as_ref() else { return };
                (b.active_searches.len(), b.items[i].state == BulkState::Waiting, b.items[i].old.clone())
            };
            if in_flight >= BULK_SEARCH_CONCURRENCY {
                break;
            }
            if !waiting_now {
                continue;
            }
            let queries = self.migration_queries_for(&old);
            let query = queries.first().cloned().unwrap_or_else(|| old.title.clone());
            let Some(b) = self.bulk.as_mut() else { return };
            b.items[i].state = BulkState::Searching;
            let mut slot = BulkSearchSlot { queries, query_idx: 0, started_ms: now, ..Default::default() };
            for (sid, _) in &b.items[i].targets {
                slot.waiting.insert(*sid);
                self.cmds.push(AppCmd::FetchMigrateMatch { source_id: *sid, query: query.clone() });
            }
            b.active_searches.insert(i, slot);
        }
    }

    /// Evaluates a finished (or timed-out) active search slot: picks the best candidate if any,
    /// otherwise retries the next synonym, otherwise triggers an opt-in metadata lookup, otherwise
    /// marks the item `NotFound`. Returns `true` if the slot finished and should be removed.
    fn finalize_bulk_slot(
        item: &mut BulkItem,
        slot: &mut BulkSearchSlot,
        now: u64,
        allow_meta: bool,
        out_cmds: &mut Vec<AppCmd>,
    ) -> bool {
        let best = slot
            .candidates
            .iter()
            .max_by(|x, y| x.1.total_cmp(&y.1).then_with(|| y.0.cmp(&x.0)))
            .map(|(r, _, m)| (*r, m.clone()));
        match best {
            Some((r, new)) => {
                let source = item.targets.get(r).map(|t| t.1.clone()).unwrap_or_default();
                item.state = BulkState::Found { new, source };
                item.include = true;
                true
            }
            None if slot.query_idx + 1 < slot.queries.len() => {
                slot.query_idx += 1;
                let next_q = slot.queries[slot.query_idx].clone();
                slot.waiting.clear();
                slot.started_ms = now;
                slot.first_match_ms = None;
                for (sid, _) in &item.targets {
                    slot.waiting.insert(*sid);
                    out_cmds.push(AppCmd::FetchMigrateMatch { source_id: *sid, query: next_q.clone() });
                }
                false
            }
            None if allow_meta && !slot.meta_requested && !item.old.is_private => {
                slot.meta_requested = true;
                slot.meta_pending = true;
                slot.waiting.clear();
                slot.started_ms = now;
                slot.first_match_ms = None;
                let alt_titles = holo_track::extras::extract_alt_titles_from_description(&item.old.description);
                let media = match item.old.kind {
                    1 => holo_track::Media::Anime,
                    2 => holo_track::Media::Novel,
                    _ => holo_track::Media::Manga,
                };
                out_cmds.push(AppCmd::Tracking(holo_track::Job::FetchMigrateMeta {
                    manga_id: item.old.id,
                    media,
                    title: item.old.title.clone(),
                    alt_titles,
                }));
                false
            }
            None => {
                item.state = BulkState::NotFound;
                item.include = false;
                true
            }
        }
    }

    /// Earliest deadline (ms) at which an active bulk search slot should wake for its match grace
    /// window or hard timeout. Returns `None` when idle so hosts stay at 0% CPU.
    pub(crate) fn bulk_search_wake_ms(&self) -> Option<u64> {
        let b = self.bulk.as_ref()?;
        if b.active_searches.is_empty() {
            return None;
        }
        let has_priority = !self.migrate_target_ids().is_empty();
        let grace = if has_priority { BULK_PRIORITY_GRACE_MS } else { BULK_MATCH_GRACE_MS };
        b.active_searches
            .values()
            .map(|slot| {
                let hard = slot.started_ms.saturating_add(BULK_SEARCH_TIMEOUT_MS);
                match slot.first_match_ms {
                    Some(fm) if !slot.meta_pending => fm.saturating_add(grace).min(hard),
                    _ => hard,
                }
            })
            .min()
    }

    /// Checks active bulk search deadlines (match grace window + 25 s hard timeout) so a slow or
    /// dropped extension never leaves an item stuck on "Searching..." forever.
    pub(crate) fn bulk_search_watch(&mut self, now_ms: u64) -> bool {
        let has_priority = !self.migrate_target_ids().is_empty();
        let grace = if has_priority { BULK_PRIORITY_GRACE_MS } else { BULK_MATCH_GRACE_MS };
        let allow_meta = self.settings.third_party_metadata;
        let mut finished = Vec::new();
        let mut out_cmds = Vec::new();
        let mut changed = false;
        {
            let Some(b) = self.bulk.as_mut() else { return false };
            if b.active_searches.is_empty() {
                return false;
            }
            let keys: Vec<usize> = b.active_searches.keys().copied().collect();
            for i in keys {
                if b.items.get(i).is_none_or(|it| it.state != BulkState::Searching) {
                    finished.push(i);
                    continue;
                }
                let Some(slot) = b.active_searches.get_mut(&i) else { continue };
                let hard = slot.started_ms.saturating_add(BULK_SEARCH_TIMEOUT_MS);
                let deadline = match slot.first_match_ms {
                    Some(fm) if !slot.meta_pending => fm.saturating_add(grace).min(hard),
                    _ => hard,
                };
                if now_ms < deadline {
                    continue;
                }
                changed = true;
                slot.waiting.clear();
                if slot.meta_pending {
                    slot.meta_pending = false;
                }
                if Self::finalize_bulk_slot(&mut b.items[i], slot, now_ms, allow_meta, &mut out_cmds) {
                    finished.push(i);
                }
            }
            for i in &finished {
                b.active_searches.remove(i);
            }
        }
        self.cmds.extend(out_cmds);
        if !finished.is_empty() {
            self.fill_bulk_searches();
        }
        changed
    }

    /// A source answered a search; match against any active bulk search waiting on
    /// `(source_id, query)`, pick the best title once ready (trying fallback synonyms or opt-in
    /// metadata if none matched), and fill any freed slot.
    pub(super) fn bulk_on_answer(&mut self, source_id: i64, query: &str, items: &[MangaItem]) {
        let has_priority = !self.migrate_target_ids().is_empty();
        let allow_meta = self.settings.third_party_metadata;
        let now = self.bulk_now_ms();
        let manual_query = self.migrate_query.clone();
        let mut finished = Vec::new();
        let mut retry_cmds: Vec<AppCmd> = Vec::new();
        {
            let Some(b) = self.bulk.as_mut() else { return };
            let manual_pick = b.pick;
            let keys: Vec<usize> = b.active_searches.keys().copied().collect();
            for i in keys {
                if b.items.get(i).is_none_or(|it| it.state != BulkState::Searching) {
                    continue;
                }
                let Some(slot) = b.active_searches.get_mut(&i) else { continue };
                if slot.meta_pending {
                    continue;
                }
                let active_q = slot.queries.get(slot.query_idx).map(String::as_str).unwrap_or(b.items[i].old.title.as_str());
                let is_manual_assist = manual_pick == Some(i)
                    && (query == manual_query || slot.queries.iter().any(|q| q == query));
                if active_q == query {
                    if !slot.waiting.remove(&source_id) && !is_manual_assist {
                        continue;
                    }
                } else if is_manual_assist {
                    slot.waiting.remove(&source_id);
                } else {
                    continue;
                }
                let rank = b.items[i].targets.iter().position(|(sid, _)| *sid == source_id).unwrap_or(usize::MAX);
                for m in items {
                    if rank != usize::MAX
                        && slot.raw_results.len() < BULK_RAW_CAP
                        && !slot.raw_results.iter().any(|(_, prev)| prev.source_id == m.source_id && prev.url == m.url)
                    {
                        slot.raw_results.push((rank, m.clone()));
                    }
                    let score = slot
                        .queries
                        .iter()
                        .map(|q| title_match(q, &m.title))
                        .fold(title_match(query, &m.title), f32::max);
                    if score >= MATCH_AT && rank != usize::MAX {
                        slot.candidates.push((rank, score, m.clone()));
                        if slot.first_match_ms.is_none() {
                            slot.first_match_ms = Some(now);
                        }
                    }
                }
                // Wait for the rest unless an exact (or edition-exact) match arrived. When the
                // user set a custom source priority order, still wait for any higher-priority
                // source that has not answered yet so #1 beats #2 even if #2 responds faster.
                let best_exact_rank = slot.candidates.iter().filter(|c| c.1 >= EXACT_EARLY_SCORE).map(|c| c.0).min();
                let done = if slot.waiting.is_empty() {
                    true
                } else {
                    match best_exact_rank {
                        None => false,
                        Some(r) if has_priority => !slot.waiting.iter().any(|sid| {
                            b.items[i].targets.iter().position(|(id, _)| id == sid).unwrap_or(usize::MAX) < r
                        }),
                        Some(_) => true,
                    }
                };
                if done && Self::finalize_bulk_slot(&mut b.items[i], slot, now, allow_meta, &mut retry_cmds) {
                    finished.push(i);
                }
            }
            for i in &finished {
                b.active_searches.remove(i);
            }
        }
        self.cmds.extend(retry_cmds);
        if !finished.is_empty() {
            self.fill_bulk_searches();
        }
    }

    /// Handles arriving lightweight metadata (`Event::MigrateMeta`) for both Bulk Migration
    /// (instant zero-network re-score of raw candidates + targeted synonym retry) and single-title
    /// `Screen::MigrateSearch` (appends newly discovered synonyms to fallbacks and retries empty
    /// source groups).
    pub(crate) fn on_migrate_meta_loaded(
        &mut self,
        manga_id: i64,
        result: Result<Option<holo_track::TitleMetadata>, String>,
        db: &MangaDb,
    ) {
        let mut discovered: Vec<String> = Vec::new();
        if let Ok(Some(meta)) = result {
            if manga_id > 0 && db.get_third_party_meta(manga_id).is_none() {
                let _ = db.put_third_party_meta(manga_id, &meta);
            }
            let mut latin = Vec::new();
            let mut other = Vec::new();
            let mut seen_norm = Vec::new();
            for s in std::iter::once(meta.title.as_str())
                .chain(meta.alt_titles.iter().map(String::as_str))
                .chain(std::iter::once(meta.native_title.as_str()))
            {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let norm = normalise(trimmed);
                if norm.is_empty() || seen_norm.iter().any(|x| x == &norm) {
                    continue;
                }
                seen_norm.push(norm);
                if trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
                    latin.push(trimmed.to_string());
                } else {
                    other.push(trimmed.to_string());
                }
            }
            discovered.extend(latin.into_iter().chain(other));
            if manga_id > 0 && !discovered.is_empty() {
                let entry = self.tracking.alt_titles_by_manga.entry(manga_id).or_default();
                for s in &discovered {
                    if !entry.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                        entry.push(s.clone());
                    }
                }
            }
        }

        // 1. Advance any active BulkMigrate slot waiting on this title's metadata.
        let now = self.bulk_now_ms();
        let mut finished = Vec::new();
        let mut out_cmds = Vec::new();
        if let Some(b) = self.bulk.as_mut() {
            let keys: Vec<usize> = b.active_searches.keys().copied().collect();
            for i in keys {
                if b.items.get(i).is_none_or(|it| it.state != BulkState::Searching || it.old.id != manga_id) {
                    continue;
                }
                let Some(slot) = b.active_searches.get_mut(&i) else { continue };
                if !slot.meta_pending {
                    continue;
                }
                slot.meta_pending = false;
                let mut added_queries: Vec<String> = Vec::new();
                for cand in &discovered {
                    if added_queries.len() >= 3 {
                        break;
                    }
                    let norm = normalise(cand);
                    if !norm.is_empty() && !slot.queries.iter().any(|q| normalise(q) == norm) {
                        slot.queries.push(cand.clone());
                        added_queries.push(cand.clone());
                    }
                }
                // Instant zero-network re-score: if a target source already returned this work
                // under one of its official metadata titles, promote it immediately.
                if !added_queries.is_empty() {
                    for (rank, m) in &slot.raw_results {
                        let score = added_queries
                            .iter()
                            .map(|q| title_match(q, &m.title))
                            .fold(0.0f32, f32::max);
                        if score >= MATCH_AT {
                            slot.candidates.push((*rank, score, m.clone()));
                        }
                    }
                }
                if Self::finalize_bulk_slot(&mut b.items[i], slot, now, false, &mut out_cmds) {
                    finished.push(i);
                }
            }
            for i in &finished {
                b.active_searches.remove(i);
            }
        }
        self.cmds.extend(out_cmds);
        if !finished.is_empty() {
            self.fill_bulk_searches();
        }

        // 2. Also enrich single-title manual `Screen::MigrateSearch` when open for this title.
        if !discovered.is_empty()
            && self.screen == Screen::MigrateSearch
            && self.migrate_manga.as_ref().is_some_and(|m| m.id == manga_id)
        {
            let mut first_new_fb: Option<(usize, String)> = None;
            let q_norm = normalise(&self.migrate_query);
            for cand in &discovered {
                if self.migrate_fallbacks.len() >= 4 {
                    break;
                }
                let norm = normalise(cand);
                if norm.is_empty() || norm == q_norm || self.migrate_fallbacks.iter().any(|f| normalise(f) == norm) {
                    continue;
                }
                let idx = self.migrate_fallbacks.len();
                self.migrate_fallbacks.push(cand.clone());
                if first_new_fb.is_none() {
                    first_new_fb = Some((idx, cand.clone()));
                }
            }
            if let Some((fb_idx, alt_q)) = first_new_fb {
                let mut retry_sids = Vec::new();
                for g in &mut self.migrate_results {
                    if !g.loading && g.items.is_empty() && g.error.is_none() {
                        g.loading = true;
                        retry_sids.push(g.source_id);
                    }
                }
                for sid in retry_sids {
                    self.migrate_source_fallback.insert(sid, fb_idx + 1);
                    self.cmds.push(AppCmd::FetchGlobalSearch { source_id: sid, query: alt_q.clone() });
                }
            }
        }
    }

    /// Match item `i` by hand on the normal migrate search page.
    pub fn bulk_pick(&mut self, i: usize) {
        let Some(old) = self.bulk.as_ref().and_then(|b| b.items.get(i)).map(|it| it.old.clone()) else { return };
        if let Some(b) = self.bulk.as_mut() {
            b.pick = Some(i);
        }
        self.start_migrate_for_manga(old);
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
        let freed = b.active_searches.remove(&i).is_some();
        self.cmds.push(AppCmd::CancelGlobalSearch);
        self.page_back_hint = true;
        if let Some((prev, prev_scroll)) = self.back_stack.pop() {
            self.screen = prev;
            self.scroll_y = prev_scroll;
            self.max_scroll = self.max_scroll.max(prev_scroll);
            self.bar_mini = false;
            self.bar_scroll = self.scroll_y;
            self.fling_vel = 0.0;
            self.refresh_secure_screen();
            self.sync_inline_search();
        }
        if freed {
            self.fill_bulk_searches();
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

    fn fill_bulk_migrates(&mut self) {
        let Some(b) = self.bulk.as_mut() else { return };
        let mut active = b.active_migrates();
        for it in b.items.iter_mut() {
            if active >= BULK_MIGRATE_CONCURRENCY {
                break;
            }
            if it.state != BulkState::Queued {
                continue;
            }
            let Some(new) = it.target.clone() else { continue };
            self.cmds.push(AppCmd::FetchChapters {
                source_id: new.source_id,
                manga_url: new.url.clone(),
                manga_title: new.title.clone(),
                background: false,
            });
            it.state = BulkState::Migrating;
            active += 1;
        }
    }

    /// Move every ticked, matched manga in bounded parallel batches: fetch its
    /// chapters on the new source, then carry over what was read. `delete_old` false is Copy.
    pub fn run_bulk_migrate(&mut self, delete_old: bool, _now_ms: i64, _db: &MangaDb) {
        let Some(b) = self.bulk.as_mut() else { return };
        b.delete_old = delete_old;
        let mut n = 0;
        for it in b.items.iter_mut() {
            if let (true, BulkState::Found { new, .. }) = (it.include, &it.state) {
                it.target = Some(new.clone());
                it.state = BulkState::Queued;
                n += 1;
            }
        }
        if n == 0 {
            self.toast(self.tr("Nothing ticked and matched to move"));
        } else {
            self.fill_bulk_migrates();
            let tpl = if delete_old { self.tr("Migrating {n} titles...") } else { self.tr("Copying {n} titles...") };
            self.toast(crate::i18n::interpolate(tpl, &[("n", &n.to_string())]));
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
        let mut moved: Option<i64> = None;
        let delete_old;
        {
            let Some(b) = self.bulk.as_mut() else { return false };
            delete_old = b.delete_old;
            let Some(it) = b.items.iter_mut().find(|it| {
                it.state == BulkState::Migrating && it.target.as_ref().is_some_and(|t| t.source_id == source_id && t.url == manga_url)
            }) else {
                return false;
            };
            let new = it.target.clone().unwrap_or_default();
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
        }
        self.fill_bulk_migrates();
        let all_done = self.bulk.as_ref().is_some_and(|b| !b.migrating());
        if all_done {
            let (done, failed) = self.bulk.as_ref().map_or((0, 0), |b| {
                (
                    b.items.iter().filter(|i| i.state == BulkState::Done).count(),
                    b.items.iter().filter(|i| matches!(i.state, BulkState::Failed(_))).count(),
                )
            });
            let verb = if delete_old { "Migrated" } else { "Copied" };
            let count = titles_label(done);
            let msg = if failed > 0 { format!("{verb} {count}, {failed} failed") } else { format!("{verb} {count}") };
            self.reload_library(db);
            self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
            self.updates_generation += 1;
            self.toast(msg);
        }
        if let Some(id) = moved {
            self.tracking_after_migration(id, db);
        }
        true
    }

    /// Back on the bulk page: blocked while moving, asks for confirmation while
    /// a session has unfinished searches or unmoved selections so accidental
    /// swipe-back/Back presses never discard migration progress.
    pub(super) fn bulk_back(&mut self) -> bool {
        match self.screen {
            Screen::BulkMigrate => {
                if self.bulk.as_ref().is_some_and(|b| b.migrating()) {
                    self.page_back_hint = false;
                    self.toast(self.tr("Wait until migration finishes"));
                    return true;
                }
                if let Some(b) = self.bulk.as_ref().filter(|b| b.needs_leave_confirm()) {
                    let searching = b.searching();
                    let found = b.found();
                    let text = if searching {
                        self.tr("Searching is still in progress. Leaving will discard your current matches.").to_string()
                    } else if found == 1 {
                        self.tr("1 matched title hasn't been migrated yet. Leaving will discard your selections.").to_string()
                    } else if found > 1 {
                        crate::i18n::interpolate(
                            self.tr("{n} matched titles haven't been migrated yet. Leaving will discard your selections."),
                            &[("n", &found.to_string())],
                        )
                    } else {
                        self.tr("Leaving will discard your current migration session.").to_string()
                    };
                    self.page_back_hint = false;
                    self.ask_wipe(
                        self.tr("Leave migration?").into(),
                        text,
                        self.tr("Leave"),
                        ui_history::Confirm::LeaveBulkMigrate,
                    );
                    return true;
                }
                self.bulk = None;
                false
            }
            Screen::MigrateTargets => {
                self.migrate_targets = None;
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

    /// Returns the matched replacement manga under `(x, y)` on `Screen::BulkMigrate`, if any.
    pub fn bulk_matched_item_at(&self, x: f32, y: f32) -> Option<MangaItem> {
        if self.screen != Screen::BulkMigrate || y < self.header_bottom() || y >= self.bulk_bar_top() {
            return None;
        }
        let d = self.density;
        if x < 56.0 * d {
            return None;
        }
        let rel = y - self.header_bottom() + self.scroll_y;
        if rel < 0.0 {
            return None;
        }
        let i = (rel / (BULK_ROW_H * d)) as usize;
        match self.bulk.as_ref()?.items.get(i)?.state {
            BulkState::Found { ref new, .. } => Some(new.clone()),
            _ => None,
        }
    }

    pub(crate) fn bulk_migrate_hold_pending(&self) -> bool {
        self.touch.active
            && !self.touch.moved
            && !self.touch.long_fired
            && self.screen == Screen::BulkMigrate
            && self.bulk_matched_item_at(self.touch.start_x, self.touch.start_y).is_some()
    }

    pub(crate) fn bulk_migrate_hold(&mut self, x: f32, y: f32) -> bool {
        let Some(m) = self.bulk_matched_item_at(x, y) else { return false };
        if !self.desktop {
            self.cmds.push(AppCmd::Haptic);
        }
        self.open_manga_detail_preview(m);
        true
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
        if matches!(state, BulkState::Queued | BulkState::Migrating | BulkState::Done) {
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
    crate::time::now_ms()
}
