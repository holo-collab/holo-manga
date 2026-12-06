//! Browse > Sources: one row per site with its languages as chips, "Last used" and
//! "Pinned" on top, a pin and a cog on every row, and "Add more sources" at the end.

use super::*;
use glass_parts as gp;

/// A line in the Sources list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceRow {
    Header(String),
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

impl AppState {
    /// The shown sources grouped by site (same name), in list order.
    fn source_sites(&self) -> Vec<Vec<i64>> {
        let mut sites: Vec<(String, Vec<i64>)> = Vec::new();
        for s in self.filtered_sources() {
            let key = s.name.to_lowercase();
            match sites.iter_mut().find(|(k, _)| *k == key) {
                Some((_, ids)) => ids.push(s.id),
                None => sites.push((key, vec![s.id])),
            }
        }
        sites.into_iter().map(|(_, ids)| ids).collect()
    }

    fn source_by_id(&self, id: i64) -> Option<&SourceInfo> {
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
        let sites = self.source_sites();
        let mut out: Vec<(String, Vec<Vec<i64>>)> = Vec::new();
        if self.modern() {
            let (pinned, rest): (Vec<_>, Vec<_>) = sites.into_iter().partition(|ids| self.site_pinned(ids));
            out.push(("Pinned".into(), pinned));
            let mut groups: Vec<(String, Vec<Vec<i64>>)> = Vec::new();
            for ids in rest {
                let lang = self.site_lang_label(&ids);
                match groups.iter_mut().find(|(l, _)| *l == lang) {
                    Some((_, v)) => v.push(ids),
                    None => groups.push((lang, vec![ids])),
                }
            }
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
        out.push(("Last used".into(), last));
        out.push(("Pinned".into(), pinned));
        out.push((format!("{} ({n})", self.sources_heading()), rest));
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
        if !self.desktop || self.side_frame() <= 0.0 {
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

    /// The language of a site's row, in words, for its group label.
    fn site_lang_label(&self, ids: &[i64]) -> String {
        match self.source_by_id(self.site_main(ids)) {
            Some(s) => Self::lang_words(&s.lang),
            None => String::new(),
        }
    }

    fn lang_words(code: &str) -> String {
        if code.eq_ignore_ascii_case("all") { "All languages".to_string() } else { language_name(code) }
    }

    /// A Modern row's second line: the first language the site has and how many more, then its address.
    pub fn site_second_line(&self, ids: &[i64]) -> String {
        let mut langs: Vec<String> = Vec::new();
        for id in ids {
            if let Some(s) = self.source_by_id(*id).filter(|s| !s.is_local) {
                let w = Self::lang_words(&s.lang);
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
            [] => "All sources".into(),
            [one] => language_name(one),
            _ => format!("{} sources", self.lang_label()),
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
    fn site_buttons(&self, ids: &[i64], y: f32, fx: f32, fw: f32) -> Vec<(Rect, SourceButton)> {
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

    /// Row `i`'s languages as chips on its second line: `(rect, label, source id)`. When
    /// they don't fit, the last chip says "+5" and shows them all (a "Less" chip folds them
    /// back); those two chips have no source id.
    pub fn source_chips(&self, i: usize) -> Vec<(Rect, String, Option<i64>)> {
        let Some((y, ids, fx, fw)) = self.source_row_at(i) else { return Vec::new() };
        self.site_chip_layout(&ids, y, fx, fw).0
    }

    /// The chips of a site whose row starts at `y`, and how many lines past the first they take.
    fn site_chip_layout(&self, ids: &[i64], y: f32, fx: f32, fw: f32) -> (Vec<(Rect, String, Option<i64>)>, usize) {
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
        let hit = self.source_cells().into_iter().enumerate().find(|(_, c)| y >= top + c.y && y < top + c.y + c.h && (!matches!(c.row, SourceRow::Site(_)) || (x >= c.fx + inset && x < c.fx + c.fw - inset)));
        let Some((i, SrcCell { row, .. })) = hit else { return };
        match row {
            SourceRow::Header(_) => {}
            SourceRow::AddMore => self.open_extensions_tab(),
            SourceRow::Site(ids) => {
                if let Some((_, b)) = self.source_buttons(i).into_iter().find(|(r, _)| r.contains(x, y)) {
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
                let chip = self.source_chips(i).into_iter().find(|(r, _, _)| x >= r.x - 3.0 * d && x < r.x + r.w + 3.0 * d && y >= r.y - 6.0 * d && y < r.y + r.h + 6.0 * d);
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
            self.toast(format!("Unpinned {name}"));
        } else {
            self.settings.pinned_sources.push(self.site_main(ids));
            self.toast(format!("Pinned {name} to the top"));
        }
        let _ = db.save_settings(&self.settings);
    }

    /// Leaves the Extensions page for the sources.
    pub(crate) fn close_extensions_page(&mut self) {
        self.browse_subtab = BrowseSubTab::Sources;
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
        if self.repo_extensions.is_empty() {
            for repo in self.repos.clone() {
                self.cmds.push(AppCmd::FetchRepoIndex { repo_url: repo.url });
            }
        }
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
        self.repo_extensions.iter().any(|e| e.kind == kind && e.installed_code > 0 && e.code > e.installed_code)
    }

    /// The private library's four actions (Back up, Restore, Fingerprint, Password), a strip
    /// right under the header: 40 dp in Classic, a row of chips (48 dp) on the glass phone.
    pub fn private_strip_rect(&self) -> Rect {
        let d = self.density;
        let h = if self.glass_page() { 48.0 } else { 40.0 };
        Rect::new(0.0, self.private_block_top() + self.private_chips_h(), self.width, h * d)
    }

    /// Where the chips, the four actions and the note start on screen: on the glass phone they
    /// scroll away with the page; Classic keeps them pinned under the header.
    pub fn private_block_top(&self) -> f32 {
        self.page_top() - if self.top_scrolls() { self.scroll_y } else { 0.0 }
    }

    /// Private's chips: All, then Default (titles with no category) and each category that
    /// has a private title. They are shown only when some title has a category.
    pub fn private_tabs(&self) -> Vec<(Option<i64>, String)> {
        (*self.private_tabs_shared()).clone()
    }

    /// The same, kept between frames: made again only when the titles or the categories change.
    pub fn private_tabs_shared(&self) -> std::sync::Arc<Vec<(Option<i64>, String)>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.list_generation, self.private_library.len(), self.private_library.as_ptr() as usize).hash(&mut h);
        for c in &self.categories {
            (c.id, &c.name).hash(&mut h);
        }
        let key = h.finish();
        if let Some((k, v)) = &*self.private_tabs_cache.borrow() {
            if *k == key {
                return v.clone();
            }
        }
        let v = std::sync::Arc::new(self.build_private_tabs());
        *self.private_tabs_cache.borrow_mut() = Some((key, v.clone()));
        v
    }

    fn build_private_tabs(&self) -> Vec<(Option<i64>, String)> {
        let mut tabs: Vec<(Option<i64>, String)> = vec![(None, "All".into())];
        if self.private_library.iter().any(|m| m.category_id == 0) {
            tabs.push((Some(0), "Default".into()));
        }
        for c in &self.categories {
            if self.private_library.iter().any(|m| m.category_id == c.id) {
                tabs.push((Some(c.id), c.name.clone()));
            }
        }
        tabs
    }

    /// The height of the chips row (the glass phone, unlocked, some title in a category).
    pub fn private_chips_h(&self) -> f32 {
        if !self.glass_page() || !self.private_unlocked {
            return 0.0;
        }
        if self.private_tabs_shared().iter().any(|(c, _)| c.is_some_and(|c| c != 0)) { 48.0 * self.density } else { 0.0 }
    }

    /// The four actions' buttons, left to right. Classic: four equal parts of the strip. The
    /// glass phone: 16 dp margins and 6 dp gaps, each as wide as its words need.
    pub fn private_chip_rects(&self) -> [Rect; 4] {
        let strip = self.private_strip_rect();
        let d = self.density;
        if !self.glass_page() {
            let q = strip.w / 4.0;
            return std::array::from_fn(|i| Rect::new(i as f32 * q, strip.y, q, strip.h));
        }
        let weights = [0.95f32, 0.95, 1.35, 1.1];
        let (gap, side) = (6.0 * d, 16.0 * d);
        let room = strip.w - 2.0 * side - 3.0 * gap;
        let unit = room / weights.iter().sum::<f32>();
        let mut x = side;
        std::array::from_fn(|i| {
            let r = Rect::new(x, strip.y + 6.0 * d, weights[i] * unit, 36.0 * d);
            x += r.w + gap;
            r
        })
    }

    /// The glass phone's note under the chips: "Unlocked until you leave the app".
    pub fn private_note_h(&self) -> f32 {
        if self.glass_page() { 26.0 * self.density } else { 0.0 }
    }

    /// Where the covers (or the empty page) start, under the strip and the note.
    /// This is where the page starts at its top: the grid takes the scroll off itself.
    pub fn private_content_top(&self) -> f32 {
        self.page_top() + self.private_chips_h() + self.private_strip_h() + self.private_note_h()
    }

    /// The four actions' strip: 40 dp in Classic, 48 on the glass phone.
    fn private_strip_h(&self) -> f32 {
        if self.glass_page() { 48.0 * self.density } else { 40.0 * self.density }
    }

    /// A finger resting on a Modern source row whose site has settings.
    pub(crate) fn source_hold_pending(&self) -> bool {
        self.touch.active && !self.touch.moved && !self.touch.long_fired && self.glass_page() && self.source_hold_target(self.touch.start_x, self.touch.start_y).is_some()
    }

    /// The source id of the settings-bearing row at (x, y) on the sources page.
    fn source_hold_target(&self, x: f32, y: f32) -> Option<i64> {
        if self.screen != Screen::Main(MainTab::Browse) || self.browse_subtab != BrowseSubTab::Sources || x < 0.0 {
            return None;
        }
        let top = self.sources_list_top();
        self.source_rows().into_iter().find_map(|(ry, rh, row)| match row {
            SourceRow::Site(ids) if y >= top + ry && y < top + ry + rh => {
                let main = self.site_main(&ids);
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

    /// The open source has its own settings screen (a gear in its page header).
    pub fn source_has_settings(&self) -> bool {
        self.active_source.as_ref().is_some_and(|s| s.configurable)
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

    /// The Popular / Latest bar over site results.
    pub fn browse_bar_h(&self) -> f32 {
        // The glass phone's segmented control: 36 dp, 7 under the header and 6 above the grid.
        if self.glass_page() { 49.0 * self.density } else { 42.0 * self.density }
    }

    /// The bar over site results: the Popular and Latest tabs, then the Filter button apart.
    pub fn browse_bar_parts(&self) -> (Rect, Rect, Rect) {
        let d = self.density;
        let (y, h) = (self.header_bottom(), self.browse_bar_h());
        if self.glass_page() {
            // One segmented control: Popular | Latest. The filter is a button in the header.
            let d = self.density;
            // It goes up with the page, as the Manga | Anime control does.
            let seg = super::glass_parts::segmented(self.content_left() + super::glass_parts::SIDE_DP * d, y + 7.0 * d - self.scroll_y.max(0.0), (self.content_width() - 2.0 * super::glass_parts::SIDE_DP * d).max(1.0).min(if self.desktop { 360.0 * d } else { f32::MAX }), 2, d);
            return (seg.taps[0], seg.taps[1], Rect::new(0.0, 0.0, 0.0, 0.0));
        }
        let fw = 104.0 * d;
        let filter = Rect::new(self.width - fw - 8.0 * d, y + 5.0 * d, fw, h - 10.0 * d);
        let tab_w = ((filter.x - 8.0 * d) / 2.0).min(200.0 * d);
        (Rect::new(0.0, y, tab_w, h), Rect::new(tab_w, y, tab_w, h), filter)
    }

    /// A Browse tab's name; Extensions carries how many updates wait on this side.
    pub fn browse_tab_label(&self, tab: BrowseSubTab) -> String {
        let n = if tab == BrowseSubTab::Extensions {
            let kind = self.kind();
            self.repo_extensions.iter().filter(|e| e.kind == kind && e.installed_code > 0 && e.code > e.installed_code).count()
        } else {
            0
        };
        if n > 0 { format!("{} {n}", tab.label()) } else { tab.label().to_string() }
    }
}
