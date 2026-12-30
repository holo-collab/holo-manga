//! The search-all-sources page (and the migrate page, which works the same):
//! one sideways row of covers per source that found something, a line for each
//! source still searching, failed or empty, as Mihon lays it out.

use super::*;

/// One source's answer to the search.
#[derive(Clone, Debug)]
pub struct SearchGroup {
    pub source_id: i64,
    /// "Source (LANG)".
    pub name: String,
    pub loading: bool,
    pub items: Vec<MangaItem>,
    /// Why the source gave no answer, when it failed.
    pub error: Option<String>,
}

/// A line of the page: the language chip row, a source heading, a source's
/// row of covers, or one line for a source with nothing to show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SearchRow {
    Chips,
    Header(usize),
    Carousel(usize),
    Line(usize),
}

const CHIPS_H: f32 = 44.0;
const HEADER_H: f32 = 40.0;
const LINE_H: f32 = 40.0;
const CAROUSEL_H: f32 = 200.0;
/// A cover card in a row: width, gap, and the cover's own height.
pub const CARD_W: f32 = 100.0;
pub const CARD_GAP: f32 = 10.0;
pub const COVER_H: f32 = 142.0;
const ROW_PAD: f32 = 16.0;

impl SearchGroup {
    pub fn waiting(source_id: i64, name: String) -> Self {
        SearchGroup { source_id, name, loading: true, items: Vec::new(), error: None }
    }
}

/// Results first, then sources still searching, then failures, then empty; by name within each.
pub(super) fn sort_groups(groups: &mut [SearchGroup]) {
    sort_groups_with_priority(groups, &[]);
}

/// Results first, then sources still searching, then failures, then empty.
/// When `priority` is non-empty, sources are ordered by their priority index first,
/// then alphabetically by name.
pub(super) fn sort_groups_with_priority(groups: &mut [SearchGroup], priority: &[i64]) {
    groups.sort_by_key(|g| {
        let bucket = if !g.items.is_empty() {
            0u8
        } else if g.loading {
            1
        } else if g.error.is_some() {
            2
        } else {
            3
        };
        let rank = if priority.is_empty() {
            usize::MAX
        } else {
            priority.iter().position(|&id| id == g.source_id).unwrap_or(usize::MAX)
        };
        (bucket, rank, g.name.to_lowercase())
    });
}

/// What a source's failed line says: the fault once, in plain words (a tap shows the site's
/// own text in full, or opens the site browser check directly when Cloudflare/anti-bot gated).
pub fn search_failure_words(error: &str) -> String {
    let e = error.trim();
    if super::ui_browser_check::SiteFailure::parse(e).is_some() {
        return "Needs browser check · Tap to verify".into();
    }
    let low = e.to_lowercase();
    if super::ui_site_error::is_unreachable(&low) {
        return "Couldn't reach this site".into();
    }
    // "Failed to read the page" reads on as "Couldn't read the page".
    if let Some(rest) = e.strip_prefix("Failed to ") {
        return format!("Couldn't {rest}");
    }
    let rest = e.strip_prefix("Failed: ").or_else(|| e.strip_prefix("Failed ")).unwrap_or(e);
    format!("Couldn't search: {rest}")
}

/// Compact alphanumeric-only form for space-insensitive matching (e.g. `"Dan da dan"` == `"Dandadan"`).
fn compact_alnum(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Relevance score in `0.0..=1.0` of a search result `title` against `query`.
/// Handles space/punctuation variations (`"Dan da dan"` vs `"Dandadan"` / `"Dan Da Dan Season 2"`).
pub fn search_title_relevance(query: &str, title: &str) -> f32 {
    let cq = compact_alnum(query);
    let ct = compact_alnum(title);
    if cq.is_empty() || ct.is_empty() {
        return 0.0;
    }
    if cq == ct {
        return 1.0;
    }
    let dice = super::ui_bulk_migrate::title_match(query, title);
    if cq.chars().count() >= 3 && ct.contains(&cq) {
        let sub = if ct.starts_with(&cq) { 0.92 } else { 0.85 };
        return dice.max(sub);
    }
    dice
}

/// Re-ranks a source's search results by title relevance to `query` so exact/close matches always
/// appear first even when a site sorts by popularity or OR-matches short words.
/// When `filter_unrelated` is true (Migration Search) and the source returned at least one strong
/// match (`>= 0.45`), clearly unrelated noise (`< 0.25`) is dropped; if no strong match exists
/// (e.g. romaji/Japanese titles for an English query), all items are kept untouched.
pub fn rank_search_items(query: &str, items: Vec<MangaItem>, filter_unrelated: bool) -> Vec<MangaItem> {
    if items.len() <= 1 || query.trim().is_empty() {
        return items;
    }
    let mut scored: Vec<(f32, usize, MangaItem)> = items
        .into_iter()
        .enumerate()
        .map(|(i, m)| (search_title_relevance(query, &m.title), i, m))
        .collect();
    let max_score = scored.iter().map(|(s, _, _)| *s).fold(0.0f32, f32::max);
    if max_score < 0.45 {
        // Keep the site's original order when no title closely resembles the query (e.g. romaji).
        return scored.into_iter().map(|(_, _, m)| m).collect();
    }
    if filter_unrelated {
        // When the source returned an exact/substring match (>= 0.85), tighten the floor to 0.65
        // so incidental bigram collisions like "Wandance" (0.57) / "Dan Doh!!" (0.50) for "Dan Da Dan"
        // don't clutter migration choices; otherwise use 0.30 for looser matches.
        let min_keep = if max_score >= 0.85 { 0.65 } else { 0.30 };
        scored.retain(|(s, _, _)| *s >= min_keep);
    }
    // Sort strong matches first by score, keeping original order for ties/non-matches.
    scored.sort_by(|a, b| {
        let tier = |s: f32| if s >= 0.45 { 0u8 } else if s >= 0.25 { 1 } else { 2 };
        tier(a.0)
            .cmp(&tier(b.0))
            .then_with(|| {
                if tier(a.0) == 2 {
                    a.1.cmp(&b.1)
                } else {
                    b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1))
                }
            })
    });
    scored.into_iter().map(|(_, _, m)| m).collect()
}

impl AppState {
    fn source_is_pinned_match(&self, source_id: i64, pinned_names: &[String]) -> bool {
        self.settings.pinned_sources.contains(&source_id)
            || self
                .sources
                .iter()
                .any(|s| s.id == source_id && pinned_names.contains(&s.name.to_lowercase()))
    }

    /// Zero-clone indices into `migrate_results` / `global_results` for visible search groups.
    pub fn shown_search_group_indices(&self, migrate: bool) -> Vec<usize> {
        if migrate {
            return (0..self.migrate_results.len()).collect();
        }
        if !self.search_pinned_only {
            return (0..self.global_results.len()).collect();
        }
        let pinned = self.pinned_source_names();
        self.global_results
            .iter()
            .enumerate()
            .filter_map(|(idx, g)| self.source_is_pinned_match(g.source_id, &pinned).then_some(idx))
            .collect()
    }

    pub fn search_group_at(&self, migrate: bool, raw_idx: usize) -> Option<&SearchGroup> {
        if migrate { self.migrate_results.get(raw_idx) } else { self.global_results.get(raw_idx) }
    }

    /// Zero-clone references to visible search groups for layout, summary, and hit-testing.
    pub fn shown_search_groups_ref(&self, migrate: bool) -> Vec<&SearchGroup> {
        if migrate {
            return self.migrate_results.iter().collect();
        }
        if !self.search_pinned_only {
            return self.global_results.iter().collect();
        }
        let pinned = self.pinned_source_names();
        self.global_results
            .iter()
            .filter(|g| self.source_is_pinned_match(g.source_id, &pinned))
            .collect()
    }

    /// Visible search groups for drawing and hit-testing: respects `Pinned` without discarding
    /// cached `All sources` results when toggling scope chips.
    pub fn shown_search_groups(&self, migrate: bool) -> Vec<SearchGroup> {
        self.shown_search_groups_ref(migrate).into_iter().cloned().collect()
    }

    /// A cover card's width in a source's row (pixels). The glass phone shows three across,
    /// 16 dp from each edge and 10 dp apart; the others keep the 100 dp card.
    pub fn search_card_w(&self) -> f32 {
        let d = self.density;
        if self.glass_page() && self.desktop {
            // A computer keeps the grid's cover width, 140 to 160 dp.
            self.desk_grid(ui_parts::MARGIN_DP * d, 16.0 * d).1
        } else if self.wide_touch() && self.glass_page() {
            // Room for more covers across, not bigger ones: the same cover rule as the grids.
            self.wide_cover_row(self.width - 2.0 * ROW_PAD * d, CARD_GAP * d).1
        } else if self.glass_page() {
            ((self.width - 2.0 * ROW_PAD * d - 2.0 * CARD_GAP * d) / 3.0).max(40.0 * d)
        } else {
            CARD_W * d
        }
    }

    /// The cover's height: 2:3 on the glass phone.
    pub fn search_cover_h(&self) -> f32 {
        if self.glass_page() { self.search_card_w() * 1.5 } else { COVER_H * self.density }
    }

    /// A source's row of covers: the cover, then room for two lines of title.
    fn search_carousel_h(&self) -> f32 {
        if self.glass_page() { self.search_cover_h() + 58.0 * self.density } else { CAROUSEL_H * self.density }
    }

    /// The glass phone's search field in the header (None elsewhere): between Back and the edge.
    pub fn search_field_rect(&self) -> Option<Rect> {
        if !(self.glass_page() && self.screen == Screen::GlobalSearch) {
            return None;
        }
        let d = self.density;
        let lead = self.header_rects().lead?;
        let x0 = lead.x + lead.w + 12.0 * d;
        let x1 = self.content_left() + self.content_width() - super::glass_parts::SIDE_DP * d;
        Some(Rect::new(x0, super::glass_parts::header_cy(self.top_ins, d) - 22.0 * d, (x1 - x0).max(1.0), 44.0 * d))
    }

    /// Modern (Frosted glass on or off), on a page whose search is the inline one: the one glass
    /// field that runs from Back to the cross (Back's chevron sits in its left end, the cross in
    /// its right, the typing box between them).
    pub fn inline_field_rect(&self) -> Option<Rect> {
        if !self.modern() || self.search_field_rect().is_some() {
            return None;
        }
        let d = self.density;
        let (cx, side) = (self.content_left(), super::glass_parts::SIDE_DP * d);
        let cy = super::glass_parts::header_cy(self.top_ins, d);
        Some(Rect::new(cx + side, cy - 22.0 * d, (self.content_width() - 2.0 * side).max(1.0), 44.0 * d))
    }

    /// How far the inline search's field has grown out of the search button, 0..1 (1 when it
    /// is simply there: Classic, Frosted glass off, the Search page's own field).
    pub fn search_morph(&self) -> f32 {
        if !self.animate_ui() || self.inline_field_rect().is_none() {
            return if self.search_active { 1.0 } else { 0.0 };
        }
        self.motion.search.x.clamp(0.0, 1.05)
    }

    /// The inline search's header is drawn whole (not still growing out of, or shrinking into,
    /// its button).
    pub fn search_whole(&self) -> bool {
        self.search_active && self.search_morph() >= 0.999
    }

    /// The glass field is between the button and its open size: the ordinary header is drawn
    /// and the field is laid over it.
    pub fn search_morphing(&self) -> bool {
        self.inline_field_rect().is_some() && !self.search_whole() && (self.search_active || self.motion.search.x > 0.002)
    }

    /// How far the page colour has covered the old header under the growing field, 0..1: the
    /// old header's words and controls fade out by this much, in step with the growth (and
    /// come back as it shrinks), so no two texts are ever on top of each other.
    pub fn search_cover(&self) -> f32 {
        let m = self.search_morph();
        if m >= 0.999 { 1.0 } else { crate::motion::sstep(0.0, 0.6, m) }
    }

    /// The cross at the field's right end.
    pub fn search_clear_rect(&self) -> Option<Rect> {
        let f = self.search_field_rect()?;
        Some(Rect::new(f.x + f.w - 44.0 * self.density, f.y, 44.0 * self.density, f.h))
    }

    /// The glass page's three chips under the field, as on screen now: All sources, Pinned,
    /// then the language. Widths are estimated from the words, as the chips fit their text.
    pub fn search_scope_chips(&self) -> [Rect; 3] {
        let d = self.density;
        // A letter is about 7.2 dp wide in the phone's font and 8.4 in the computer's wider one.
        let per = if self.desktop { 8.4 } else { 7.2 };
        let est = |label: &str| (label.chars().count() as f32 * per + 2.0 * super::glass_parts::CHIP_PAD_DP) * d;
        let y = self.header_bottom() - self.scroll_y + (CHIPS_H - super::glass_parts::SEG_H_DP) * 0.5 * d;
        let mut x = self.content_left() + ROW_PAD * d;
        let labels = [self.tr("All sources").to_string(), self.tr("Pinned").to_string(), self.lang_chip_text()];
        let right_lim = self.content_left() + self.content_width() - ROW_PAD * d;
        std::array::from_fn(|i| {
            let mut w = est(&labels[i]);
            if i == 2 && x + w > right_lim {
                w = (right_lim - x).max(64.0 * d);
            }
            let r = Rect::new(x, y, w, super::glass_parts::SEG_H_DP * d);
            x += w + super::glass_parts::CHIP_GAP_DP * d;
            r
        })
    }

    /// The page as drawn: `(y, height, row)` from just under the top bar.
    pub fn search_page_layout(&self, migrate: bool) -> Vec<(f32, f32, SearchRow)> {
        let d = self.density;
        let mut out = vec![(0.0, CHIPS_H * d, SearchRow::Chips)];
        let mut y = CHIPS_H * d;
        for (i, g) in self.shown_search_groups_ref(migrate).iter().enumerate() {
            if g.items.is_empty() {
                out.push((y, LINE_H * d, SearchRow::Line(i)));
                y += LINE_H * d;
            } else {
                out.push((y, HEADER_H * d, SearchRow::Header(i)));
                y += HEADER_H * d;
                out.push((y, self.search_carousel_h(), SearchRow::Carousel(i)));
                y += self.search_carousel_h();
            }
        }
        out
    }

    /// Left edge of card `idx` in a row that has not been swiped.
    pub fn search_card_x(&self, idx: usize) -> f32 {
        ROW_PAD * self.density + idx as f32 * (self.search_card_w() + CARD_GAP * self.density)
    }

    /// How far a source's row has been swiped to the left.
    pub fn search_row_offset(&self, source_id: i64) -> f32 {
        self.search_row_offsets.get(&source_id).copied().unwrap_or(0.0)
    }

    fn search_row_max(&self, cards: usize) -> f32 {
        let d = self.density;
        let full = self.search_card_x(cards) - CARD_GAP * d + ROW_PAD * d;
        (full - self.width).max(0.0)
    }

    /// A source answered the search for `query`. Answers to an older search are dropped.
    pub fn on_global_search_loaded(&mut self, source_id: i64, query: &str, mut items: Vec<MangaItem>, error: Option<String>) {
        items.iter_mut().for_each(MangaItem::decode_site_text);
        let error = error.filter(|e| !e.trim().is_empty());
        if let Some(raw) = error.as_deref() {
            self.note_cloudflare_error(source_id, raw);
        }
        self.bulk_on_answer(source_id, query, &items);
        let priority = self.migrate_target_ids().to_vec();
        for migrate in [false, true] {
            let expected = if migrate {
                let fb_idx = self.migrate_source_fallback.get(&source_id).copied().unwrap_or(0);
                if fb_idx == 0 {
                    self.migrate_query.as_str()
                } else {
                    self.migrate_fallbacks.get(fb_idx - 1).map(String::as_str).unwrap_or("")
                }
            } else {
                self.global_query.as_str()
            };
            if expected.is_empty() || expected != query {
                continue;
            }
            let ranked = rank_search_items(query, items.clone(), migrate);
            if migrate && ranked.is_empty() && error.is_none() {
                let next_fb = self.migrate_source_fallback.get(&source_id).copied().unwrap_or(0);
                if let Some(alt_q) = self.migrate_fallbacks.get(next_fb).cloned() {
                    self.migrate_source_fallback.insert(source_id, next_fb + 1);
                    self.cmds.push(AppCmd::FetchGlobalSearch { source_id, query: alt_q });
                    continue;
                }
            }
            let groups = if migrate { &mut self.migrate_results } else { &mut self.global_results };
            let mut hit = false;
            for g in groups.iter_mut().filter(|g| g.source_id == source_id && g.loading) {
                g.loading = false;
                g.items = ranked.clone();
                g.error = if ranked.is_empty() { error.clone() } else { None };
                hit = true;
            }
            if hit {
                let prio = if migrate { priority.as_slice() } else { &[] };
                sort_groups_with_priority(groups, prio);
            }
        }
    }

    /// The source whose row of covers is under (x, y), for a finger going down.
    pub(super) fn search_row_at(&self, y: f32) -> Option<i64> {
        let migrate = match self.screen {
            Screen::GlobalSearch => false,
            Screen::MigrateSearch => true,
            _ => return None,
        };
        let rel = y - self.header_bottom() + self.scroll_y;
        self.search_page_layout(migrate).into_iter().find_map(|(ry, rh, row)| match row {
            SearchRow::Carousel(i) if rel >= ry && rel < ry + rh => self.shown_search_groups_ref(migrate).get(i).map(|g| g.source_id),
            _ => None,
        })
    }

    /// Maximum horizontal scroll distance for a search source row.
    pub(super) fn search_row_max_for(&self, source_id: i64) -> f32 {
        let migrate = self.screen == Screen::MigrateSearch;
        let cards = self.shown_search_groups_ref(migrate).iter().find(|g| g.source_id == source_id).map_or(0, |g| g.items.len());
        self.search_row_max(cards)
    }

    /// A finger moving on the page. Returns true when it is swiping an overflowing row of
    /// covers sideways (the page itself then stays put). Uses incremental deltas after commit
    /// so reversing at either edge responds immediately with zero dead-zone.
    pub(super) fn drag_search_row(&mut self, x: f32, y: f32, step_dx: f32) -> bool {
        let Some((source_id, _start)) = self.search_row_drag else { return false };
        let (dx, dy) = (x - self.touch.start_x, y - self.touch.start_y);
        let max = self.search_row_max_for(source_id);
        let mut first_commit = false;
        if self.search_row_sideways.is_none() {
            let sideways = max > 0.5 && dx.abs() > dy.abs();
            self.search_row_sideways = Some(sideways);
            first_commit = sideways;
        }
        if self.search_row_sideways != Some(true) {
            return false;
        }
        let delta = if first_commit { dx } else { step_dx };
        let cur = self.search_row_offset(source_id);
        self.search_row_offsets.insert(source_id, (cur - delta).clamp(0.0, max));
        true
    }

    /// Advances inertial 120 Hz horizontal glide for an active Global/Migrate Search row.
    pub(super) fn step_search_row_fling(&mut self, dt: f32) {
        if !matches!(self.screen, Screen::GlobalSearch | Screen::MigrateSearch) {
            self.search_row_fling = None;
            return;
        }
        let Some((source_id, v)) = self.search_row_fling else { return };
        if self.touch.active {
            return;
        }
        let max = self.search_row_max_for(source_id);
        if v.abs() > 14.0 && max > 0.0 {
            let cur = self.search_row_offset(source_id);
            let next = (cur - ui_touch::glide_distance(v, dt)).clamp(0.0, max);
            self.search_row_offsets.insert(source_id, next);
            let next_v = ui_touch::glide_step(v, dt, self.density);
            if next <= 0.0 || next >= max || next_v.abs() <= 14.0 {
                self.search_row_fling = None;
            } else {
                self.search_row_fling = Some((source_id, next_v));
            }
        } else {
            self.search_row_fling = None;
        }
    }

    pub fn migrate_sources_chip_label(&self) -> String {
        let n = self.active_migrate_target_ids().len();
        if n == 0 {
            self.tr("All sources").to_string()
        } else {
            crate::i18n::interpolate(self.tr("Sources ({n})"), &[("n", &n.to_string())])
        }
    }

    /// The "Sources (N)" / "All sources" chip beside the Language chip on `Screen::MigrateSearch`.
    pub fn migrate_sources_chip_rect(&self, lang_chip_right: f32, row_y: f32) -> Rect {
        let d = self.density;
        let per = if self.desktop { 8.4 } else { 7.2 };
        let lbl = self.migrate_sources_chip_label();
        let w = (lbl.chars().count() as f32 * per + 2.0 * super::glass_parts::CHIP_PAD_DP + 4.0) * d;
        Rect::new(lang_chip_right + super::glass_parts::CHIP_GAP_DP * d, row_y + 8.0 * d, w, 28.0 * d)
    }

    /// Returns the result item under page position `(x, y)` on `Screen::MigrateSearch`.
    pub fn migrate_search_item_at(&self, x: f32, y: f32) -> Option<MangaItem> {
        if self.screen != Screen::MigrateSearch || y < self.header_bottom() {
            return None;
        }
        let d = self.density;
        let rel = y - self.header_bottom() + self.scroll_y;
        let (_, _, row) = self.search_page_layout(true).into_iter().find(|(ry, rh, _)| rel >= *ry && rel < ry + rh)?;
        let SearchRow::Carousel(i) = row else { return None };
        let groups = self.shown_search_groups_ref(true);
        let g = groups.get(i)?;
        let pos = x + self.search_row_offset(g.source_id) - ROW_PAD * d;
        if pos < 0.0 {
            return None;
        }
        let (cw, step) = (self.search_card_w(), self.search_card_w() + CARD_GAP * d);
        let idx = (pos / step) as usize;
        let in_card = pos - idx as f32 * step <= cw;
        g.items.get(idx).cloned().filter(|_| in_card)
    }

    pub(crate) fn migrate_search_hold_pending(&self) -> bool {
        self.touch.active
            && !self.touch.moved
            && !self.touch.long_fired
            && self.screen == Screen::MigrateSearch
            && self.migrate_search_item_at(self.touch.start_x, self.touch.start_y).is_some()
    }

    pub(crate) fn migrate_search_hold(&mut self, x: f32, y: f32) -> bool {
        let Some(m) = self.migrate_search_item_at(x, y) else { return false };
        if !self.desktop {
            self.cmds.push(AppCmd::Haptic);
        }
        self.open_manga_detail_preview(m);
        true
    }

    pub fn migrate_add_source_button(&self) -> Option<Rect> {
        if self.screen != Screen::MigrateSearch || !self.migrate_results.is_empty() {
            return None;
        }
        let d = self.density;
        let width = (self.width - 32.0 * d).min(260.0 * d);
        let top = self.header_bottom();
        let y = top + (self.page_bottom() - top) * 0.4 + 18.0 * d;
        Some(Rect::new((self.width - width) * 0.5, y, width, 46.0 * d))
    }

    /// A tap on the search page.
    pub(super) fn search_page_tap(&mut self, x: f32, y: f32, migrate: bool, db: &MangaDb) {
        if self.migrate_add_source_button().is_some_and(|b| b.contains(x, y)) {
            if !self.active_migrate_target_ids().is_empty() {
                self.open_migrate_targets(MigrateTargetsNext::Research);
            } else {
                self.push_screen(Screen::Main(MainTab::Browse));
                self.open_extensions_tab();
            }
            return;
        }
        let d = self.density;
        let rel = y - self.header_bottom() + self.scroll_y;
        let Some((_, _, row)) = self.search_page_layout(migrate).into_iter().find(|(ry, rh, _)| rel >= *ry && rel < ry + rh) else {
            return;
        };
        let group_idxs = self.shown_search_group_indices(migrate);
        match row {
            SearchRow::Chips if !migrate && self.glass_page() => {
                let chips = self.search_scope_chips();
                // Each chip's tap spans its own width and half the gap beside it.
                let half = super::glass_parts::CHIP_GAP_DP * 0.5 * d;
                match chips.iter().position(|c| x >= c.x - half && x < c.x + c.w + half) {
                    Some(0) => self.set_search_pinned_only(false),
                    Some(1) => self.set_search_pinned_only(true),
                    Some(_) => self.open_language_picker(),
                    None => {}
                }
            }
            SearchRow::Chips => {
                let half = super::glass_parts::CHIP_GAP_DP * 0.5 * d;
                if let Some((lang_chip, src_chip)) = self.migrate_search_chips {
                    if x >= lang_chip.x - half && x < lang_chip.x + lang_chip.w + half {
                        self.open_language_picker();
                    } else if migrate {
                        if let Some(sc) = src_chip {
                            if x >= sc.x - half && x <= sc.x + sc.w + half {
                                self.open_migrate_targets(MigrateTargetsNext::Research);
                            }
                        }
                    }
                } else {
                    let lang_right = self.search_card_x(0) + self.lang_chip_dp(LANG_RESULTS_CHIP_EM) * d;
                    if x < lang_right {
                        self.open_language_picker();
                    } else if migrate {
                        let src_chip = self.migrate_sources_chip_rect(lang_right, self.header_bottom() - self.scroll_y);
                        if x >= src_chip.x - half && x <= src_chip.x + src_chip.w + half {
                            self.open_migrate_targets(MigrateTargetsNext::Research);
                        }
                    }
                }
            }
            SearchRow::Header(i) if !migrate => {
                let Some(&gi) = group_idxs.get(i) else { return };
                let Some(sid) = self.search_group_at(migrate, gi).map(|g| g.source_id) else { return };
                if let Some(src) = self.resolve_source_info(sid).cloned() {
                    let q = self.global_query.clone();
                    self.open_source_search(src, q);
                }
            }
            SearchRow::Header(_) => {}
            SearchRow::Carousel(i) => {
                let Some(&gi) = group_idxs.get(i) else { return };
                let Some((sid, gname)) = self.search_group_at(migrate, gi).map(|g| (g.source_id, g.name.clone())) else { return };
                let pos = x + self.search_row_offset(sid) - ROW_PAD * d;
                if pos < 0.0 {
                    return;
                }
                let (cw, step) = (self.search_card_w(), self.search_card_w() + CARD_GAP * d);
                let idx = (pos / step) as usize;
                let in_card = pos - idx as f32 * step <= cw;
                let Some(m) = self.search_group_at(migrate, gi).and_then(|g| g.items.get(idx)).cloned().filter(|_| in_card) else { return };
                if migrate && self.bulk_take_pick(m.clone(), gname.clone()) {
                    return;
                }
                if migrate {
                    if let Some(old) = self.migrate_manga.clone() {
                        self.cmds.push(AppCmd::FetchChapters {
                            source_id: m.source_id, manga_url: m.url.clone(), manga_title: m.title.clone(), background: false,
                        });
                        self.migrate_confirm = Some(MigrateConfirmState {
                            old_manga: old,
                            new_manga: m,
                            new_source_name: gname,
                            migrate_chapters: true,
                            migrate_categories: true,
                            delete_old: false,
                            preview: None,
                            from: Rect::new(x - 28.0 * d, y - 28.0 * d, 56.0 * d, 56.0 * d),
                        });
                    }
                } else {
                    self.open_manga_detail(m, db);
                }
            }
            SearchRow::Line(i) => {
                if let Some((sid, err)) = group_idxs.get(i).and_then(|&gi| self.search_group_at(migrate, gi)).and_then(|g| g.error.clone().map(|e| (g.source_id, e))) {
                    if let Some(super::ui_browser_check::SiteFailure::BrowserChallenge { url }) = super::ui_browser_check::SiteFailure::parse(&err) {
                        let q = if migrate { self.migrate_query.clone() } else { self.global_query.clone() };
                        self.open_search_browser_check(&url, sid, q, migrate);
                    } else {
                        self.toast(search_failure_words(&err));
                    }
                }
            }
        }
    }

    /// Compact summary beside the filter chips: e.g. `"2/3 found"` or `"2/3 · 1 left"`.
    pub fn search_summary(&self, migrate: bool) -> String {
        let groups = self.shown_search_groups_ref(migrate);
        let found = groups.iter().filter(|g| !g.items.is_empty()).count();
        let waiting = groups.iter().filter(|g| g.loading).count();
        if waiting > 0 {
            format!("{found}/{} · {waiting} searching", groups.len())
        } else {
            format!("{found}/{} found", groups.len())
        }
    }
}
