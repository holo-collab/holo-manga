//! Browse > Sources: one row per site with its languages as chips, "Last used" and
//! "Pinned" on top, a pin and a cog on every row, and "Add more sources" at the end.

use super::*;
use glass_parts as gp;

/// Keyboard traversal of the source feed row on a desktop.
#[derive(Clone, Copy, Debug)]
pub enum FeedRowKey {
    Next,
    Previous,
    Activate,
}

/// A line in the Sources list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceRow {
    Header(String),
    /// Opt-in Browse discovery entry ("Discover · Trending, Seasonal & Top Rated").
    Discover,
    /// One site: the ids of its languages, in list order.
    Site(Vec<i64>),
    AddMore,
}

/// One line of the Sources list with its frame across the page (see `source_cells`).
#[derive(Clone, Debug, PartialEq)]
pub struct SrcCell {
    pub y: f32,
    pub h: f32,
    pub row: SourceRow,
    pub fx: f32,
    pub fw: f32,
}

/// A button at the right of a site's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceButton {
    Latest,
    Pin,
    Settings,
}

const SEC_H: f32 = 30.0;
const ROW_H: f32 = 64.0;
/// Modern's Latest pill on a computer: 68 by 36.
const LATEST_W_DP: f32 = 68.0;
/// The pin's drawing is 20 dp in its 44 dp box; the pill stands this far from it.
const PIN_MARK_DP: f32 = 20.0;
const LATEST_GAP_DP: f32 = 4.0;

/// Where the parts of one Modern source row are: the card it sits in, the tile, the words'
/// left edge and room, and the buttons at the end.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct SiteParts {
    pub card: Rect,
    pub tile: Rect,
    pub text_x: f32,
    pub text_w: f32,
    pub latest: Option<Rect>,
    pub pin: Option<Rect>,
}
const ADD_H: f32 = 56.0;
/// Each extra line of language chips when a site shows them all.
const CHIP_LINE: f32 = 26.0;

/// How far the feed bar's backing reaches up under the header, in pixels.
const BAR_BACKING_OVERLAP_PX: f32 = 2.0;

impl AppState {
    /// The shown sources grouped by site (same name), in list order.
    fn source_sites(&self) -> Vec<Vec<i64>> {
        let mut by_key: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut sites: Vec<Vec<i64>> = Vec::new();
        for s in self.filtered_sources() {
            let key = s.name.to_lowercase();
            if let Some(&idx) = by_key.get(&key) {
                sites[idx].push(s.id);
            } else {
                by_key.insert(key, sites.len());
                sites.push(vec![s.id]);
            }
        }
        sites
    }

    pub fn source_by_id(&self, id: i64) -> Option<&SourceInfo> {
        self.sources.iter().find(|s| s.id == id)
    }

    /// The language a site's row opens: the one used most recently, else the first.
    pub fn site_main(&self, ids: &[i64]) -> i64 {
        self.settings.recent_sources.iter().find(|id| ids.contains(id)).or(ids.first()).copied().unwrap_or(0)
    }

    pub fn site_pinned(&self, ids: &[i64]) -> bool {
        ids.iter().any(|id| self.settings.pinned_sources.contains(id))
    }

    /// The sites in the groups they are listed under, in order: Modern has "Pinned" (only when
    /// something is) and one group per language; Classic has "Last used", "Pinned" and the
    /// rest. The flag is true when the list ends with "Add more sources" (Classic only).
    fn source_groups(&self) -> (Vec<(String, Vec<Vec<i64>>)>, bool) {
        let (addon_sites, sites): (Vec<_>, Vec<_>) = self.source_sites().into_iter().partition(|ids| ids.iter().all(|id| crate::addons::is_torrentio_source(*id)));
        let mut out: Vec<(String, Vec<Vec<i64>>)> = Vec::new();
        // The add-on's sources have one heading of their own, after Pinned / Last used.
        let addon_group = ("Torrentio".to_string(), addon_sites);
        if self.modern() {
            let (pinned, rest): (Vec<_>, Vec<_>) = sites.into_iter().partition(|ids| self.site_pinned(ids));
            out.push((self.tr("Pinned").into(), pinned));
            let mut by_lang: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            let mut groups: Vec<(String, Vec<Vec<i64>>)> = Vec::new();
            for ids in rest {
                let lang = self.site_lang_label(&ids);
                if let Some(&idx) = by_lang.get(&lang) {
                    groups[idx].1.push(ids);
                } else {
                    by_lang.insert(lang.clone(), groups.len());
                    groups.push((lang, vec![ids]));
                }
            }
            out.push(addon_group);
            out.extend(groups);
            out.retain(|(_, v)| !v.is_empty());
            return (out, false);
        }
        // This side's most recently opened site.
        let last_used = self.settings.recent_sources.iter().find_map(|id| sites.iter().position(|ids| ids.contains(id)));
        let (mut last, mut pinned, mut rest) = (Vec::new(), Vec::new(), Vec::new());
        for (n, ids) in sites.into_iter().enumerate() {
            if Some(n) == last_used {
                last.push(ids);
            } else if self.site_pinned(&ids) {
                pinned.push(ids);
            } else {
                rest.push(ids);
            }
        }
        let n = rest.len();
        out.push((self.tr("Last used").into(), last));
        out.push((self.tr("Pinned").into(), pinned));
        out.push(addon_group);
        out.push((crate::i18n::interpolate(self.tr("{language} sources ({count})"), &[("language", &self.sources_heading()), ("count", &n.to_string())]), rest));
        out.retain(|(_, v)| !v.is_empty());
        (out, true)
    }

    /// The list as drawn: `(y, height, row)` from the top of the list (before scrolling).
    pub fn source_rows(&self) -> Vec<(f32, f32, SourceRow)> {
        self.source_cells().into_iter().map(|c| (c.y, c.h, c.row)).collect()
    }

    /// How many columns of tiles the sources flow into and how wide each tile is: as many as
    /// fit on a wide computer window, each at least 300 dp, 12 dp apart. One column is the list.
    pub fn source_columns(&self) -> (usize, f32) {
        let d = self.density;
        let inset = ui_parts::card_inset_dp(self.modern()) * d;
        let inner = (self.content_width() - 2.0 * inset).max(1.0);
        if !self.desktop || !self.modern() || self.side_frame() <= 0.0 {
            return (1, inner);
        }
        ui_flow::flow(inner, ui_flow::col_min_dp(self.modern(), ui_flow::BROWSE_COL_MIN_DP) * d, ui_flow::GAP_DP * d)
    }

    /// The list as drawn with each line's frame across the page: the page's own width on a
    /// single column, a tile's column (with Modern's card margin each side, so the same sums
    /// that place a row in the page place it in its column) on a wide window.
    pub fn source_cells(&self) -> Vec<SrcCell> {
        let d = self.density;
        let (cols, col_w) = self.source_columns();
        let (page_x, page_w) = (self.content_left(), self.content_width());
        let inset = ui_parts::card_inset_dp(self.modern()) * d;
        let gap = ui_flow::GAP_DP * d;
        let (groups, add_more) = self.source_groups();
        let mut out = Vec::new();
        let modern = self.modern();
        // Modern: the same label block as History's (10 dp under the control, the label box, the
        // gap to its card, and the label top between groups) and rows as tall as their tile.
        let mut y = if modern { 10.0 * d } else { 0.0 };
        let (sec_h, row_h) = if modern { ((gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d, gp::TILE_ROW_DP * d) } else { (SEC_H * d, ROW_H * d) };
        if self.discover_banner_shown() && self.source_query.trim().is_empty() {
            let dh = if modern { gp::TILE_ROW_DP * d } else { ROW_H * d };
            out.push(SrcCell { y, h: dh, row: SourceRow::Discover, fx: page_x, fw: page_w });
            y += dh + if modern { gp::LABEL_TOP_DP * d } else { 8.0 * d };
        }
        for (n, (title, sites)) in groups.into_iter().enumerate() {
            if modern && n > 0 {
                y += gp::LABEL_TOP_DP * d;
            }
            out.push(SrcCell { y, h: sec_h, row: SourceRow::Header(title), fx: page_x, fw: page_w });
            y += sec_h;
            for line in sites.chunks(cols) {
                let (fw, mut tallest) = (col_w + 2.0 * inset, 0.0_f32);
                for (c, ids) in line.iter().enumerate() {
                    let fx = if cols > 1 { page_x + ui_flow::col_x(c, col_w, gap) } else { page_x };
                    let fw = if cols > 1 { fw } else { page_w };
                    let h = row_h + self.site_chip_layout(ids, 0.0, fx, fw).1 as f32 * CHIP_LINE * d;
                    out.push(SrcCell { y, h, row: SourceRow::Site(ids.clone()), fx, fw });
                    tallest = tallest.max(h);
                    if cols == 1 {
                        y += h;
                    }
                }
                if cols > 1 {
                    y += tallest + gap;
                }
            }
            if cols > 1 {
                y -= gap;
            }
        }
        if add_more {
            out.push(SrcCell { y, h: ADD_H * d, row: SourceRow::AddMore, fx: page_x, fw: page_w });
        }
        out
    }

    fn source_cells_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            self.kind(),
            &self.settings.source_langs,
            &self.settings.pinned_sources,
            &self.settings.recent_sources,
            self.settings.show_nsfw_sources,
            self.settings.third_party_discovery,
            &self.source_query,
            self.source_langs_open,
        )
            .hash(&mut h);
        (
            self.width.to_bits(),
            self.density.to_bits(),
            self.modern(),
            self.desktop,
            self.side_frame().to_bits(),
            self.sources.len(),
        )
            .hash(&mut h);
        for s in &self.sources {
            (s.id, s.is_local, s.kind, &s.lang, &s.name).hash(&mut h);
        }
        h.finish()
    }

    /// Cached Browse -> Sources cells so glide frames never resort/regroup all sources.
    pub fn source_cells_cached(&mut self) -> std::sync::Arc<Vec<SrcCell>> {
        let key = self.source_cells_key();
        if let Some((k, cells)) = &self.source_cells_cache {
            if *k == key {
                return cells.clone();
            }
        }
        let cells = std::sync::Arc::new(self.source_cells());
        self.rebuild_cf_repo_index();
        self.source_cells_cache = Some((key, cells.clone()));
        cells
    }

    /// Shared `&self` reader that hits `source_cells_cache` whenever valid, eliminating per-frame
    /// and per-touch rebuilds in `source_hold_target` and `sources_spots`.
    pub(crate) fn source_cells_read(&self) -> std::borrow::Cow<'_, [SrcCell]> {
        if let Some((k, cells)) = &self.source_cells_cache {
            if *k == self.source_cells_key() {
                return std::borrow::Cow::Borrowed(cells.as_slice());
            }
        }
        std::borrow::Cow::Owned(self.source_cells())
    }

    /// The language of a site's row, in words, for its group label.
    fn site_lang_label(&self, ids: &[i64]) -> String {
        match self.source_by_id(self.site_main(ids)) {
            Some(s) => self.lang_words(&s.lang),
            None => String::new(),
        }
    }

    fn lang_words(&self, code: &str) -> String {
        if code.eq_ignore_ascii_case("all") { self.tr("All languages").to_string() } else { language_name(code) }
    }

    /// A Modern row's second line: the first language the site has and how many more, then its address.
    pub fn site_second_line(&self, ids: &[i64]) -> String {
        let mut langs: Vec<String> = Vec::new();
        for id in ids {
            if let Some(s) = self.source_by_id(*id).filter(|s| !s.is_local) {
                let w = self.lang_words(&s.lang);
                if !langs.contains(&w) {
                    langs.push(w);
                }
            }
        }
        let first = self.source_second_line(self.site_main(ids));
        if langs.len() < 2 {
            return first;
        }
        let host = first.split_once(" · ").map(|(_, h)| h.to_string()).unwrap_or_default();
        let shown = format!("{} +{}", langs[0], langs.len() - 1);
        if host.is_empty() { shown } else { format!("{shown} · {host}") }
    }

    /// The heading over the other sites: the language shown, by name.
    fn sources_heading(&self) -> String {
        let langs: Vec<&String> = self.settings.source_langs.iter().filter(|l| *l != "all").collect();
        match langs.as_slice() {
            [] => self.tr("All sources").into(),
            [one] => language_name(one),
            _ => crate::i18n::interpolate(self.tr("{language} sources"), &[("language", &self.lang_label())]),
        }
    }

    /// Where the list starts on screen, below the tabs and the global search line.
    pub fn sources_list_top(&self) -> f32 {
        let d = self.density;
        let search = if self.source_query.trim().is_empty() { 0.0 } else { 48.0 * d };
        self.page_top() + search - self.scroll_y
    }

    fn source_row_at(&self, i: usize) -> Option<(f32, Vec<i64>, f32, f32)> {
        match self.source_cells().into_iter().nth(i) {
            Some(SrcCell { y, row: SourceRow::Site(ids), fx, fw, .. }) => Some((self.sources_list_top() + y, ids, fx, fw)),
            _ => None,
        }
    }

    /// The buttons at the right of row `i`: Latest (computer only), the cog, the pin.
    pub fn source_buttons(&self, i: usize) -> Vec<(Rect, SourceButton)> {
        let Some((y, ids, fx, fw)) = self.source_row_at(i) else { return Vec::new() };
        self.site_buttons(&ids, y, fx, fw)
    }

    /// The buttons of a site whose row starts at `y` in the frame `fx`, `fw` wide.
    pub fn site_buttons(&self, ids: &[i64], y: f32, fx: f32, fw: f32) -> Vec<(Rect, SourceButton)> {
        let Some(main) = self.source_by_id(self.site_main(ids)) else { return Vec::new() };
        let d = self.density;
        if self.modern() {
            let p = self.site_parts(ids, y, self.source_row_h(ids, fx, fw), fx, fw);
            let mut out = Vec::new();
            if let Some(b) = p.latest {
                out.push((b, SourceButton::Latest));
            }
            if let Some(b) = p.pin {
                out.push((b, SourceButton::Pin));
            }
            return out;
        }
        let mut x = fx + fw - 10.0 * d - self.card_shift_px();
        let mut out = Vec::new();
        if self.desktop && main.supports_latest {
            out.push((Rect::new(x - 68.0 * d, y + 13.0 * d, 68.0 * d, 36.0 * d), SourceButton::Latest));
            x -= 76.0 * d;
        }
        // Modern: the pin is the last thing on the row (as on the board) and the cog sits before it.
        let pin = !main.is_local;
        if self.modern() && pin {
            out.push((Rect::new(x - 44.0 * d, y + 10.0 * d, 44.0 * d, 44.0 * d), SourceButton::Pin));
            x -= 44.0 * d;
        }
        if main.configurable && !self.modern() {
            out.push((Rect::new(x - 40.0 * d, y + 12.0 * d, 40.0 * d, 40.0 * d), SourceButton::Settings));
            x -= 44.0 * d;
        }
        if !self.modern() && pin {
            out.push((Rect::new(x - 40.0 * d, y + 12.0 * d, 40.0 * d, 40.0 * d), SourceButton::Pin));
        }
        out
    }

    /// A Modern row's height (its tile and the room round it).
    fn source_row_h(&self, _ids: &[i64], _fx: f32, _fw: f32) -> f32 {
        gp::TILE_ROW_DP * self.density
    }

    /// The parts of the Modern row of a site that starts at `y`, `h` high, in the frame `fx`,
    /// `fw` wide. The tile is 16 dp from the card's left edge and the last button 16 dp from
    /// its right edge (the pin's drawing, 20 dp in a 44 box, counts as the edge).
    fn site_parts(&self, ids: &[i64], y: f32, h: f32, fx: f32, fw: f32) -> SiteParts {
        let d = self.density;
        let inset = ui_parts::card_inset_dp(true) * d;
        let card = Rect::new(fx + inset, y, fw - 2.0 * inset, h);
        let main = self.source_by_id(self.site_main(ids));
        let has_pin = main.is_some_and(|m| !m.is_local);
        let g = gp::row_grid(card, gp::RowLead::Slot, if has_pin { gp::RowEnd::Glyph } else { gp::RowEnd::None }, d);
        let tile = g.lead.unwrap_or_default();
        let pin = g.end;
        let cy = card.y + card.h * 0.5;
        let mut right = pin.map_or(card.x + card.w - gp::ROW_PAD_X_DP * d, |b| b.x + b.w * 0.5 - PIN_MARK_DP * d * 0.5 - LATEST_GAP_DP * d);
        let mut latest = None;
        if self.desktop && main.is_some_and(|m| m.supports_latest) {
            let (w, bh) = (LATEST_W_DP * d, gp::SEG_H_DP * d);
            latest = Some(Rect::new(right - w, cy - bh * 0.5, w, bh));
            right -= w + gp::ROW_GAP_DP * d;
        }
        let text_w = (right - g.text_x).max(0.0);
        SiteParts { card, tile, text_x: g.text_x, text_w, latest, pin }
    }

    /// The parts of source row `i` (Modern only).
    pub fn source_row_parts(&self, i: usize) -> Option<SiteParts> {
        if !self.modern() {
            return None;
        }
        let (y, ids, fx, fw) = self.source_row_at(i)?;
        Some(self.site_parts(&ids, y, self.source_row_h(&ids, fx, fw), fx, fw))
    }

    /// The parts of a Modern site row at `(y, fx, fw)` without rebuilding `source_cells()`.
    pub fn site_row_parts(&self, ids: &[i64], y: f32, fx: f32, fw: f32) -> SiteParts {
        self.site_parts(ids, y, self.source_row_h(ids, fx, fw), fx, fw)
    }

    /// Row `i`'s languages as chips on its second line: `(rect, label, source id)`. When
    /// they don't fit, the last chip says "+5" and shows them all (a "Less" chip folds them
    /// back); those two chips have no source id.
    pub fn source_chips(&self, i: usize) -> Vec<(Rect, String, Option<i64>)> {
        let Some((y, ids, fx, fw)) = self.source_row_at(i) else { return Vec::new() };
        self.site_chip_layout(&ids, y, fx, fw).0
    }

    /// The chips of a site whose row starts at `y` in the frame `fx`, `fw` wide.
    pub fn site_chips(&self, ids: &[i64], y: f32, fx: f32, fw: f32) -> Vec<(Rect, String, Option<i64>)> {
        self.site_chip_layout(ids, y, fx, fw).0
    }

    /// The chips of a site whose row starts at `y`, and how many lines past the first they take.
    pub(crate) fn site_chip_layout(&self, ids: &[i64], y: f32, fx: f32, fw: f32) -> (Vec<(Rect, String, Option<i64>)>, usize) {
        let d = self.density;
        // Modern says a one-language site's language in words on the second line instead.
        if self.modern() {
            return (Vec::new(), 0);
        }
        let left = fx + 70.0 * d + self.card_shift_px();
        let right = self.site_buttons(ids, y, fx, fw).iter().map(|(r, _)| r.x).fold(fx + fw - 10.0 * d - self.card_shift_px(), f32::min) - 6.0 * d;
        let langs: Vec<(String, i64)> = ids
            .iter()
            .filter_map(|id| self.source_by_id(*id))
            .filter(|s| !s.is_local)
            .map(|s| (s.lang.to_ascii_uppercase(), s.id))
            .collect();
        let width = |label: &str| (14.0 + 7.5 * label.chars().count() as f32) * d;
        let gap = 6.0 * d;
        let open = self.source_langs_open.is_some() && self.source_langs_open == ids.first().copied();
        let mut out = Vec::new();
        let (mut x, mut line) = (left, 0usize);
        let chip_y = |line: usize| y + 37.0 * d + line as f32 * CHIP_LINE * d;
        if open {
            let all = langs.iter().map(|(l, id)| (l.clone(), Some(*id))).chain(std::iter::once(("Less".to_string(), None)));
            for (label, id) in all {
                let w = width(&label);
                if x + w > right && x > left {
                    line += 1;
                    x = left;
                }
                out.push((Rect::new(x, chip_y(line), w, 20.0 * d), label, id));
                x += w + gap;
            }
            return (out, line);
        }
        for (n, (label, id)) in langs.iter().enumerate() {
            let w = width(label);
            let left_after = langs.len() - n - 1;
            // Leave room for a "+N" chip unless this is the last one.
            let more_w = if left_after > 0 { gap + width(&format!("+{left_after}")) } else { 0.0 };
            if x + w + more_w > right && n > 0 {
                let rest = langs.len() - n;
                out.push((Rect::new(x, chip_y(0), width(&format!("+{rest}")), 20.0 * d), format!("+{rest}"), None));
                break;
            }
            out.push((Rect::new(x, chip_y(0), w, 20.0 * d), label.clone(), Some(*id)));
            x += w + gap;
        }
        (out, 0)
    }

    /// A tap on the Sources list at screen `(x, y)`.
    pub(crate) fn sources_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let top = self.sources_list_top();
        // Side by side, tiles' frames overlap by their margins: the card is what a click lands on.
        let inset = if self.source_columns().0 > 1 { ui_parts::card_inset_dp(self.modern()) * self.density } else { 0.0 };
        let cells = self.source_cells_cached();
        let hit = cells.iter().find(|c| y >= top + c.y && y < top + c.y + c.h && (!matches!(c.row, SourceRow::Site(_)) || (x >= c.fx + inset && x < c.fx + c.fw - inset))).cloned();
        let Some(SrcCell { y: cy, row, fx, fw, .. }) = hit else { return };
        let ry = top + cy;
        match row {
            SourceRow::Header(_) => {}
            SourceRow::Discover => self.open_discover_with_db(Some(db)),
            SourceRow::AddMore => self.open_extensions_tab(),
            SourceRow::Site(ids) => {
                if let Some((_, b)) = self.site_buttons(&ids, ry, fx, fw).into_iter().find(|(r, _)| r.contains(x, y)) {
                    let main = self.site_main(&ids);
                    match b {
                        SourceButton::Latest => self.open_source_id(main, BrowseFeed::Latest, db),
                        SourceButton::Settings => self.cmds.push(AppCmd::OpenSourceSettings { source_id: main }),
                        SourceButton::Pin => self.toggle_source_pin(&ids, db),
                    }
                    return;
                }
                // The chip line is taller than the chips so a finger finds them.
                let d = self.density;
                let chip = self.site_chips(&ids, ry, fx, fw).into_iter().find(|(r, _, _)| x >= r.x - 3.0 * d && x < r.x + r.w + 3.0 * d && y >= r.y - 6.0 * d && y < r.y + r.h + 6.0 * d);
                match chip {
                    Some((_, _, None)) => {
                        let first = ids.first().copied();
                        self.source_langs_open = if self.source_langs_open == first { None } else { first };
                    }
                    Some((_, _, Some(id))) => self.open_source_id(id, BrowseFeed::Popular, db),
                    None => self.open_source_id(self.site_main(&ids), BrowseFeed::Popular, db),
                }
            }
        }
    }

    /// Opens source `id` on `feed` and remembers it as the last used.
    fn open_source_id(&mut self, id: i64, feed: BrowseFeed, db: &MangaDb) {
        let Some(src) = self.source_by_id(id).cloned() else { return };
        if self.settings.recent_sources.first() != Some(&id) {
            self.settings.recent_sources.retain(|r| *r != id);
            self.settings.recent_sources.insert(0, id);
            self.settings.recent_sources.truncate(8);
            let _ = db.save_settings(&self.settings);
        }
        self.open_source_with_feed(src, feed);
    }

    fn toggle_source_pin(&mut self, ids: &[i64], db: &MangaDb) {
        let name = self.source_by_id(ids[0]).map(|s| s.name.clone()).unwrap_or_default();
        if self.site_pinned(ids) {
            self.settings.pinned_sources.retain(|id| !ids.contains(id));
            self.toast(crate::i18n::interpolate(self.tr("Unpinned {name}"), &[("name", &name)]));
        } else {
            self.settings.pinned_sources.push(self.site_main(ids));
            self.toast(crate::i18n::interpolate(self.tr("Pinned {name} to the top"), &[("name", &name)]));
        }
        let _ = db.save_settings(&self.settings);
    }

    /// Leaves the Extensions page for the sources.
    pub(crate) fn close_extensions_page(&mut self) {
        self.browse_subtab = BrowseSubTab::Sources;
        if matches!(self.back_stack.last(), Some((Screen::MigrateSearch, _))) {
            self.back_stack.pop();
            self.screen = Screen::MigrateSearch;
            self.run_migrate_search(self.migrate_query.clone());
            self.refresh_secure_screen();
        }
        self.sync_inline_search();
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
    }

    /// Switches Browse to the Extensions page, loading the lists if needed.
    pub(crate) fn open_extensions_tab(&mut self) {
        self.browse_subtab = BrowseSubTab::Extensions;
        self.sync_inline_search();
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        // An extension removed or updated outside the app is noticed now.
        self.cmds.push(AppCmd::CheckExtensions);
        self.refresh_repo_lists(Self::repo_now(), false);
    }

    /// A Modern one-language row's second line: the language in words, then the site's address.
    pub fn source_second_line(&self, id: i64) -> String {
        let Some(src) = self.source_by_id(id) else { return String::new() };
        let lang = if src.lang.eq_ignore_ascii_case("all") { "All languages".to_string() } else { language_name(&src.lang) };
        let meta = if !src.base_url.is_empty() {
            src.base_url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string()
        } else if src.is_local {
            return "On this device".into();
        } else {
            src.pkg_name.clone()
        };
        if meta.is_empty() { lang } else { format!("{lang} · {meta}") }
    }

    /// True while an installed extension on this side has a newer version waiting: the dot on
    /// the Extensions button.
    pub fn extensions_dot(&self) -> bool {
        let kind = self.kind();
        self.repo_extensions.iter().any(|e| e.kind == kind && e.has_update())
    }

    /// A finger resting on a Modern source row whose site has settings.
    pub(crate) fn source_hold_pending(&self) -> bool {
        self.touch.active && !self.touch.moved && !self.touch.long_fired && self.glass_page() && self.source_hold_target(self.touch.start_x, self.touch.start_y).is_some()
    }

    /// The source id of the settings-bearing row at (x, y) on the sources page.
    fn source_hold_target(&self, x: f32, y: f32) -> Option<i64> {
        if self.screen != Screen::Main(MainTab::Browse) || self.browse_subtab != BrowseSubTab::Sources || x < 0.0 || y < self.pinned_bottom() {
            return None;
        }
        let top = self.sources_list_top();
        self.source_cells_read().iter().find_map(|c| match &c.row {
            SourceRow::Site(ids) if y >= top + c.y && y < top + c.y + c.h => {
                let main = self.site_main(ids);
                self.source_by_id(main).filter(|s| s.configurable).map(|s| s.id)
            }
            _ => None,
        })
    }

    /// A hold on a row opens that site's settings.
    pub(crate) fn source_hold(&mut self, x: f32, y: f32) {
        if let Some(source_id) = self.source_hold_target(x, y) {
            self.cmds.push(AppCmd::OpenSourceSettings { source_id });
            if !self.desktop {
                self.cmds.push(AppCmd::Haptic);
            }
        }
    }

    /// The Extensions page: an opened page of Browse.
    pub fn ext_page_open(&self) -> bool {
        self.screen == Screen::Main(MainTab::Browse) && self.browse_subtab == BrowseSubTab::Extensions
    }

    /// The Extensions page is an opened page in every look and window: it has a Back button in
    /// its header (Esc and the Browse tab itself also return to the sources).
    pub fn ext_has_back(&self) -> bool {
        self.ext_page_open()
    }

    /// Site results use the Library's layout: titles under the covers unless it's "Compact".
    pub fn browse_comfortable(&self) -> bool {
        self.settings.library_display != LibraryDisplay::CompactGrid
    }

    /// The Library's grid shows the titles under the covers (Comfort); Compact puts them on
    /// the covers. (The List display has no grid.)
    pub fn library_comfortable(&self) -> bool {
        self.settings.library_display == LibraryDisplay::ComfortableGrid
    }

    /// The feed controls stay pinned just below the header bar.
    pub fn browse_bar_h(&self) -> f32 {
        (2.0 * super::glass_parts::PAGE_TOP_DP + super::glass_parts::SEG_H_DP) * self.density
    }

    /// The page colour behind the pinned feed bar, from the header to the grid, when there is no frosted
    /// glass: covers scrolled under the bar would otherwise show in the strips around its track. It
    /// starts a little above the header's end: where that end falls inside a pixel (a screen scale of
    /// one and a quarter does), the header and this band would each cover part of that pixel and let the
    /// cover behind it show as a thin line.
    pub fn browse_bar_backing(&self) -> Option<Rect> {
        let frosted = self.settings.frosted_glass && self.shown_look() == Look::Modern;
        (!frosted).then(|| {
            let hb = self.header_bottom();
            Rect::new(self.content_left(), hb - BAR_BACKING_OVERLAP_PX, self.content_width(), self.browse_bar_h() + BAR_BACKING_OVERLAP_PX)
        })
    }

    /// One full-width segmented track for feeds and the Filter action.
    pub fn browse_bar_parts(&self) -> (Rect, Rect, Rect) {
        let d = self.density;
        let latest = self.active_source.as_ref().is_some_and(|s| s.supports_latest);
        let count = if latest { 3 } else { 2 };
        let width = (self.content_width() - 2.0 * super::glass_parts::SIDE_DP * d).max(1.0);
        let x = self.content_left() + super::glass_parts::SIDE_DP * d;
        let y = self.header_bottom() + super::glass_parts::PAGE_TOP_DP * d;
        let seg = super::glass_parts::segmented(x, y, width, count, d);
        (seg.taps[0], if latest { seg.taps[1] } else { Rect::default() }, seg.taps[count - 1])
    }

    /// Centre the complete Filter label and its optional accent mark in the segment.
    pub fn browse_filter_label(&self, text_width: f32, em: f32, marked: bool) -> (Rect, Option<Rect>) {
        let segment = self.browse_bar_parts().2;
        let diameter = 5.0 * self.density;
        let gap = 5.0 * self.density;
        let extra = if marked { gap + diameter } else { 0.0 };
        let x = segment.x + (segment.w - text_width - extra) * 0.5;
        let cy = segment.y + segment.h * 0.5;
        let label = Rect::new(x, cy - em * 0.5, text_width, em);
        let dot = marked.then(|| Rect::new(x + text_width + gap, cy - diameter * 0.5, diameter, diameter));
        (label, dot)
    }

    /// An open search has no selected feed tab, even before it is submitted.
    pub fn browse_feed_selected(&self, feed: BrowseFeed) -> bool {
        !self.search_active && self.browse_feed != BrowseFeed::Search && self.browse_feed == feed
    }

    /// The row's keyboard highlight, separate from its selected feed.
    pub fn source_feed_focus_rect(&self) -> Option<Rect> {
        if self.screen != Screen::SourceBrowse || self.big_on() {
            return None;
        }
        let (popular, latest, filters) = self.browse_bar_parts();
        [popular, latest, filters].get(self.browse_row_focus?).copied().filter(|r| r.w > 0.0)
    }

    /// Native search takes focus back after a click in its field.
    pub fn clear_source_feed_focus(&mut self) {
        self.browse_row_focus = None;
    }

    /// Tab visits the visible feed choices, then returns to the search field.
    pub fn source_feed_key(&mut self, key: FeedRowKey, db: &MangaDb) -> bool {
        if !self.desktop || self.big_on() || self.screen != Screen::SourceBrowse || self.modal_open() || self.torrentio_notice || self.choice_menu.is_some() {
            return false;
        }
        let supported = self.active_source.as_ref().is_some_and(|s| s.supports_latest);
        let order: &[usize] = if supported { &[0, 1, 2] } else { &[0, 2] };
        if matches!(key, FeedRowKey::Activate) {
            if self.browse_row_focus.is_none() {
                return false;
            }
            let Some(rect) = self.source_feed_focus_rect() else { return false };
            let focus = self.browse_row_focus;
            self.handle_tap(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, 0, db);
            if self.screen == Screen::SourceBrowse {
                self.browse_row_focus = focus;
            }
            return true;
        }
        let current = order.iter().position(|i| Some(*i) == self.browse_row_focus);
        self.browse_row_focus = match (key, current) {
            (FeedRowKey::Next, Some(i)) => order.get(i + 1).copied(),
            (FeedRowKey::Previous, Some(i)) => i.checked_sub(1).map(|i| order[i]),
            (FeedRowKey::Next, None) => order.first().copied(),
            (FeedRowKey::Previous, None) => order.last().copied(),
            _ => None,
        };
        true
    }

    /// Desktop controllers traverse the same feed segments as the keyboard.
    pub(super) fn source_feed_pad(&mut self, button: PadButton, db: &MangaDb) -> bool {
        if self.big.host_owns {
            return false;
        }
        let key = match button {
            PadButton::Pad(Dir::Left | Dir::Up) => FeedRowKey::Previous,
            PadButton::Pad(Dir::Right | Dir::Down) => FeedRowKey::Next,
            PadButton::A => FeedRowKey::Activate,
            _ => return false,
        };
        self.source_feed_key(key, db)
    }

    /// A Browse tab's name; Extensions carries how many updates wait on this side.
    pub fn browse_tab_label(&self, tab: BrowseSubTab) -> String {
        let n = if tab == BrowseSubTab::Extensions {
            let kind = self.kind();
            self.repo_extensions.iter().filter(|e| e.kind == kind && e.has_update()).count()
        } else {
            0
        };
        if n > 0 { format!("{} {n}", self.tr(tab.label())) } else { self.tr(tab.label()).to_string() }
    }
}
