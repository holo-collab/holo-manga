//! Browse > Sources: one row per site with its languages as chips, "Last used" and
//! "Pinned" on top, a pin and a cog on every row, and "Add more sources" at the end.

use super::*;

/// A line in the Sources list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceRow {
    Header(String),
    /// One site: the ids of its languages, in list order.
    Site(Vec<i64>),
    AddMore,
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

    /// The list as drawn: `(y, height, row)` from the top of the list (before scrolling).
    pub fn source_rows(&self) -> Vec<(f32, f32, SourceRow)> {
        let d = self.density;
        let sites = self.source_sites();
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
        let mut out = Vec::new();
        let mut y = 0.0;
        let mut section = |out: &mut Vec<(f32, f32, SourceRow)>, title: String, sites: Vec<Vec<i64>>| {
            if sites.is_empty() {
                return;
            }
            // Modern: a later group starts a little lower, as the label sits between cards.
            if self.modern() && y > 0.0 {
                y += 12.0 * d;
            }
            out.push((y, SEC_H * d, SourceRow::Header(title)));
            y += SEC_H * d;
            for ids in sites {
                let h = ROW_H * d + self.site_chip_layout(&ids, 0.0).1 as f32 * CHIP_LINE * d;
                out.push((y, h, SourceRow::Site(ids)));
                y += h;
            }
        };
        section(&mut out, "Last used".into(), last);
        section(&mut out, "Pinned".into(), pinned);
        let n = rest.len();
        section(&mut out, format!("{} ({n})", self.sources_heading()), rest);
        out.push((y, ADD_H * d, SourceRow::AddMore));
        out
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
        self.header_bottom() + search - self.scroll_y
    }

    fn source_row_at(&self, i: usize) -> Option<(f32, Vec<i64>)> {
        match self.source_rows().into_iter().nth(i) {
            Some((y, _, SourceRow::Site(ids))) => Some((self.sources_list_top() + y, ids)),
            _ => None,
        }
    }

    /// The buttons at the right of row `i`: Latest (computer only), the cog, the pin.
    pub fn source_buttons(&self, i: usize) -> Vec<(Rect, SourceButton)> {
        let Some((y, ids)) = self.source_row_at(i) else { return Vec::new() };
        self.site_buttons(&ids, y)
    }

    fn site_buttons(&self, ids: &[i64], y: f32) -> Vec<(Rect, SourceButton)> {
        let Some(main) = self.source_by_id(self.site_main(ids)) else { return Vec::new() };
        let d = self.density;
        let mut x = self.content_left() + self.content_width() - 10.0 * d - self.card_shift_px();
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
        if main.configurable {
            out.push((Rect::new(x - 40.0 * d, y + 12.0 * d, 40.0 * d, 40.0 * d), SourceButton::Settings));
            x -= 44.0 * d;
        }
        if !self.modern() && pin {
            out.push((Rect::new(x - 40.0 * d, y + 12.0 * d, 40.0 * d, 40.0 * d), SourceButton::Pin));
        }
        out
    }

    /// Row `i`'s languages as chips on its second line: `(rect, label, source id)`. When
    /// they don't fit, the last chip says "+5" and shows them all (a "Less" chip folds them
    /// back); those two chips have no source id.
    pub fn source_chips(&self, i: usize) -> Vec<(Rect, String, Option<i64>)> {
        let Some((y, ids)) = self.source_row_at(i) else { return Vec::new() };
        self.site_chip_layout(&ids, y).0
    }

    /// The chips of a site whose row starts at `y`, and how many lines past the first they take.
    fn site_chip_layout(&self, ids: &[i64], y: f32) -> (Vec<(Rect, String, Option<i64>)>, usize) {
        let d = self.density;
        // Modern says a one-language site's language in words on the second line instead.
        if self.modern() && ids.len() < 2 {
            return (Vec::new(), 0);
        }
        let left = self.content_left() + 70.0 * d + self.card_shift_px();
        let right = self.site_buttons(ids, y).iter().map(|(r, _)| r.x).fold(self.content_left() + self.content_width() - 10.0 * d - self.card_shift_px(), f32::min) - 6.0 * d;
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
        let hit = self.source_rows().into_iter().enumerate().find(|(_, (ry, rh, _))| y >= top + ry && y < top + ry + rh);
        let Some((i, (_, _, row))) = hit else { return };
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
        Rect::new(0.0, self.header_bottom(), self.width, h * d)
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
    pub fn private_content_top(&self) -> f32 {
        let s = self.private_strip_rect();
        s.y + s.h + self.private_note_h()
    }

    /// The Extensions page: an opened page of Browse.
    pub fn ext_page_open(&self) -> bool {
        self.screen == Screen::Main(MainTab::Browse) && self.browse_subtab == BrowseSubTab::Extensions
    }

    /// Where the Extensions page has a Back button in its header: the glass phone. Elsewhere the
    /// system Back, Esc and the Browse tab itself return to the sources.
    pub fn ext_has_back(&self) -> bool {
        self.ext_page_open() && self.glass_page()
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
            let seg = super::glass_parts::segmented(self.content_left() + super::glass_parts::SIDE_DP * d, y + 7.0 * d, (self.content_width() - 2.0 * super::glass_parts::SIDE_DP * d).max(1.0), 2, d);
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
