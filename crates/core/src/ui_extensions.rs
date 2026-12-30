//! The Extensions tab under Browse: the layout of its top part, the "Update all"
//! strip, the chip words, each row's second line and the repo row at the end.

use super::*;

/// Sentinel `RepoIndexLoaded` error returned by a host when a repo format belongs to another platform.
pub const REPO_INCOMPATIBLE_MARKER: &str = "holo:incompatible-repo";

/// The three filter chips, left to right. "NEED" still exists as a filter, reached
/// from the "your library needs" banner.
/// The glass page's groups, in order.
pub const EXT_GROUPS: [&str; 3] = ["Installed", "Needed by your library", "Available"];
const EXT_LABEL_H: f32 = 30.0;
const EXT_GROUP_GAP: f32 = 12.0;

pub const EXT_CHIPS: [&str; 3] = ["LANG", "ALL", "INST"];
/// Height of the "Updates ready" strip and the "needed" banner.
pub const EXT_BANNER_H: f32 = 56.0;
/// Height of the glass page's one summary row.
pub const EXT_SUMMARY_H: f32 = super::glass_parts::SUMMARY_H_DP;
/// Height of the "Extension repositories" row after the list.
pub const EXT_MANAGE_H: f32 = super::glass_parts::ROW_MIN_TWO_DP;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ExtRow {
    /// The Manga | Anime tabs: the page's first row, there while searching too.
    KindTabs,
    /// With no repo yet: a card that asks for one.
    RepoCard,
    Chips,
    /// "Updates ready (N)" with an "Update all" button.
    Updates,
    /// "N sites your library needs are not installed" with "Install all".
    Missing,
    /// The same row's place when there is nothing to update or install: "Up to date" and how many
    /// are installed. The place is always there once the list has rows, so what the check finds
    /// fills it and no row moves.
    Summary,
    /// "Extensions (x of y)", or the search line with Clear.
    Header,
}

/// Cached layout + banner/summary snapshot for the Extensions body so glide frames do O(visible).
#[derive(Clone, Debug)]
pub struct ExtMetaSnap {
    pub filtered: std::sync::Arc<Vec<(RepoExtension, usize)>>,
    pub updates: Vec<RepoExtension>,
    pub missing: Vec<(RepoExtension, usize)>,
    pub top_rows: Vec<(f32, f32, ExtRow)>,
    pub group_counts: (usize, usize),
    pub empty_reason: Option<String>,
    pub manage_y: f32,
    pub list_start: f32,
    pub kind_count: usize,
    pub installed_count: usize,
}

impl AppState {
    pub fn repo_now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64
    }

    /// Show cached rows while the host refreshes lists. A session always checks each list once.
    pub fn refresh_repo_lists(&mut self, now: i64, force: bool) {
        if !force && self.settings.incognito_mode {
            return;
        }
        let interval = if self.settings.auto_update_hours == 0 { 24 } else { self.settings.auto_update_hours } as i64 * 3600;
        let mut due: Vec<String> = Vec::new();
        for repo in &self.repos {
            if self.repo_is_incompatible(repo) {
                continue;
            }
            let previous = self.repo_refresh.get(&repo.url).copied();
            if previous.is_some_and(|(_, busy)| busy) {
                continue;
            }
            if !force && previous.is_some_and(|(attempt, _)| now.saturating_sub(attempt) < 3600) {
                continue;
            }
            let fresh = self.repo_fetched_at.get(&repo.url).is_some_and(|at| now.saturating_sub(*at) < interval);
            if !force && fresh {
                continue;
            }
            due.push(repo.url.clone());
        }
        for url in due {
            self.request_repo_list_at(url, now);
        }
    }

    pub fn request_repo_list(&mut self, url: String) {
        self.request_repo_list_at(url, Self::repo_now());
    }

    fn request_repo_list_at(&mut self, url: String, now: i64) {
        if self.repo_refresh.get(&url).is_some_and(|(_, busy)| *busy) {
            return;
        }
        self.repo_refresh.insert(url.clone(), (now, true));
        self.cmds.push(AppCmd::FetchRepoIndex { repo_url: url });
    }

    pub(crate) fn clear_repo_busy(&mut self, norm: &str) {
        for (k, (_, busy)) in &mut self.repo_refresh {
            if ui_setup::norm_repo_url(k) == norm {
                *busy = false;
            }
        }
    }

    pub fn on_repo_list_loaded(&mut self, url: &str, mut rows: Vec<RepoExtension>, db: &MangaDb, now: i64) {
        let key = ui_setup::norm_repo_url(url);
        self.clear_repo_busy(&key);
        self.repo_incompatible.remove(&key);
        self.repo_failed.remove(&key);
        for e in &mut rows {
            e.repo_url = key.clone();
        }
        let _ = db.save_repo_list(url, &rows, now);
        self.repo_fetched_at.insert(url.to_string(), now);
        self.repo_extensions.retain(|e| !e.belongs_to_repo(url));
        self.merge_repo_extensions(rows);
        let started = self.try_install_lan_pending_sources();
        self.try_install_deeplink_pending(Some(&key));
        let guided = self.maybe_report_pending_sources_done();
        if started > 0 {
            if guided {
                self.toast_msg = format!("Installing {started} · {}", self.toast_msg);
            } else {
                self.toast(format!("Installing {started} needed extensions..."));
            }
        }
        self.needs_redraw = true;
    }

    pub fn any_repo_loading(&self) -> bool {
        self.repo_refresh.values().any(|(_, busy)| *busy)
    }

    /// True while `url` has an active repo fetch/refresh in flight.
    pub fn repo_url_busy(&self, url: &str) -> bool {
        let key = ui_setup::norm_repo_url(url);
        self.repo_refresh
            .iter()
            .any(|(k, (_, busy))| *busy && ui_setup::norm_repo_url(k) == key)
    }

    pub fn has_compatible_repo(&self) -> bool {
        self.repos.iter().any(|r| !self.repo_is_incompatible(r))
    }

    /// Installed extensions of this side with a newer version or converted build in the repo.
    pub fn extension_updates(&self) -> Vec<RepoExtension> {
        self.repo_extensions
            .iter()
            .filter(|e| e.kind == self.kind() && e.has_update())
            .cloned()
            .collect()
    }

    /// Starts every waiting update once; ones already installing are left alone.
    pub fn update_all_extensions(&mut self) {
        let ups = self.extension_updates();
        if ups.is_empty() {
            self.toast(self.tr("Every extension is up to date"));
            return;
        }
        let mut n = 0;
        for ext in ups {
            if self.begin_install(&ext) {
                let apk_url = Self::extension_apk_url(&ext);
                self.cmds.push(AppCmd::InstallExtension { apk_url, pkg_name: ext.pkg });
                n += 1;
            }
        }
        if n > 0 {
            let msg = if n == 1 {
                self.tr("Updating 1 extension...").into()
            } else {
                crate::i18n::interpolate(self.tr("Updating {n} extensions..."), &[("n", &n.to_string())])
            };
            self.toast(msg);
        }
    }

    pub fn ext_chip_label(&self, chip: &str) -> String {
        match chip {
            "LANG" => self.tr("My languages").into(),
            "ALL" => self.tr("All").into(),
            "INST" => {
                let n = self.repo_extensions.iter().filter(|e| e.kind == self.kind() && e.installed_code > 0).count();
                crate::i18n::interpolate(self.tr("Installed ({n})"), &[("n", &n.to_string())])
            }
            other => other.into(),
        }
    }

    /// The name of the installed version, when it can be told: lists name a version "prefix.code"
    /// (1.4.206 is code 206), so the installed code gives the installed name the same way.
    pub fn installed_version_name(ext: &RepoExtension) -> Option<String> {
        if ext.installed_code > 0 && !ext.installed_version.is_empty() {
            return Some(ext.installed_version.clone());
        }
        let (prefix, last) = ext.version.rsplit_once('.')?;
        (last.parse::<i64>().ok()? == ext.code && ext.installed_code > 0).then(|| format!("{prefix}.{}", ext.installed_code))
    }

    /// A row's second line: what it is needed for, its language in words, its version.
    pub fn ext_row_subtitle(ext: &RepoExtension, need: usize) -> String {
        Self::ext_row_subtitle_steps(ext, need).swap_remove(0)
    }

    /// The same line and the shorter forms it takes, longest first. The language is the least
    /// useful part: it is shortened first (a word or its code), and goes only when even that does not fit, before anything is cut in the middle of a word; an update's old
    /// version goes after it.
    fn ext_row_subtitle_steps(ext: &RepoExtension, need: usize) -> Vec<String> {
        // What it is needed for replaces the language and version.
        if need > 0 {
            let s = if need == 1 { "" } else { "s" };
            return vec![format!("Needed for {need} title{s}"), format!("Needed for {need}")];
        }
        // The version comes first, so a cut never falls on it; an update waiting shows both.
        let lang = language_name(&ext.lang);
        // A short form of the language (a word or its code) keeps it on a row with little room.
        let short = if ext.lang == "all" { "Multiple".to_string() } else { ext.lang.to_uppercase() };
        if ext.version.trim().is_empty() {
            return vec![lang.to_string(), short];
        }
        match Self::installed_version_name(ext) {
            Some(old) if ext.has_update() && ext.code > ext.installed_code => {
                vec![
                    format!("v{old} \u{2192} v{} \u{b7} {lang}", ext.version),
                    format!("v{old} \u{2192} v{} \u{b7} {short}", ext.version),
                    format!("v{old} \u{2192} v{}", ext.version),
                    format!("v{}", ext.version),
                ]
            }
            _ => vec![format!("v{} \u{b7} {lang}", ext.version), format!("v{} \u{b7} {short}", ext.version), format!("v{}", ext.version)],
        }
    }

    /// The second line as far as it fits in `room`: the whole line, else the version without its
    /// language, else the newest version alone. Never cut in the middle of a word unless even the
    /// shortest form does not fit (then it is that one, cut at its end by the drawing).
    /// `measure` gives a text's width.
    pub fn ext_row_subtitle_fit(ext: &RepoExtension, need: usize, room: f32, measure: &mut dyn FnMut(&str) -> f32) -> String {
        let mut steps = Self::ext_row_subtitle_steps(ext, need);
        let last = steps.len() - 1;
        let at = steps.iter().position(|s| measure(s) <= room).unwrap_or(last);
        steps.swap_remove(at)
    }

    /// Same as [`Self::ext_row_subtitle_fit`], adding a short `JS` / `APK` format tag on hybrid
    /// platforms (Android) so APK and JS entries are visually distinguishable.
    pub fn ext_row_subtitle_fit_for(&self, ext: &RepoExtension, need: usize, room: f32, measure: &mut dyn FnMut(&str) -> f32) -> String {
        if !self.hybrid_extensions || ext.apk.trim().is_empty() {
            return Self::ext_row_subtitle_fit(ext, need, room, measure);
        }
        let tag = if Self::is_js_ext(ext) { "JS" } else { "APK" };
        let base = Self::ext_row_subtitle_steps(ext, need);
        let mut steps: Vec<String> = base.iter().map(|s| format!("{s} \u{b7} {tag}")).collect();
        steps.extend(base);
        let last = steps.len() - 1;
        let at = steps.iter().position(|s| measure(s) <= room).unwrap_or(last);
        steps.swap_remove(at)
    }

    /// The room (px) a grouped row's words have, from the words' left edge to the more button (or the
    /// text button of a row without one).
    pub fn ext_row_words_w(&self, cw: f32, installed: bool) -> f32 {
        let d = self.density;
        cw - 164.0 * d - 2.0 * ui_parts::OLD_ROW_SHIFT_DP * d - self.ext_more_cut(installed)
    }

    /// The parts above the list as (top, height, part), measured from the top of
    /// the unscrolled body. Drawing and taps both use it.
    pub fn ext_top_rows(&self) -> Vec<(f32, f32, ExtRow)> {
        let has_updates = !self.extension_updates().is_empty();
        let has_missing = !has_updates
            && (!self.missing_extensions().is_empty()
                || (!self.any_repo_loading() && !self.unmatched_library_sources().is_empty()));
        self.ext_top_rows_with(has_updates, has_missing)
    }

    pub(crate) fn ext_top_rows_with(&self, has_updates: bool, has_missing: bool) -> Vec<(f32, f32, ExtRow)> {
        let d = self.density;
        let mut out = Vec::new();
        // The glass page starts like every sub-page: 11 dp under the header row, so its first
        // card is 16 under the header's buttons.
        let top = if self.glass_page() { glass_parts::PAGE_TOP_DP } else { 10.0 };
        let mut y = 0.0;
        // The side is chosen right here: the same control as the app's own Manga | Anime switch.
        y += top * d;
        out.push((y, glass_parts::SEG_H_DP * d, ExtRow::KindTabs));
        y += (glass_parts::SEG_H_DP + 10.0) * d;
        let tabs_end = y;
        if !self.side_has_repo() {
            out.push((y, glass_parts::TEXT_FIELD_H_DP * d, ExtRow::RepoCard));
            y += (glass_parts::TEXT_FIELD_H_DP + 6.0) * d;
        }
        // The glass page has no chip row: the Languages button in the header is the filter.
        if !self.glass_page() {
            y += 8.0 * d;
            out.push((y, EXT_CHIP_ROW_H * d, ExtRow::Chips));
            y += EXT_CHIP_ROW_H * d;
        }
        // One summary row in every look (updates first, else what the library needs, else the
        // count installed): its place is there from the first row on, so a check that finds
        // something later fills it and moves nothing under the finger.
        let h = if self.glass_page() { EXT_SUMMARY_H } else { EXT_BANNER_H };
        let slot = if has_updates {
            Some(ExtRow::Updates)
        } else if has_missing {
            Some(ExtRow::Missing)
        } else if !self.repos.is_empty() && self.repo_extensions.iter().any(|e| e.kind == self.kind()) {
            // With no list added there is nothing to be up to date with: no summary.
            Some(ExtRow::Summary)
        } else {
            None
        };
        if let Some(row) = slot {
            // Nothing above it (no paste card, no chip row): it is the page's first card.
            y += if y == tabs_end { 0.0 } else { 8.0 } * d;
            out.push((y, h * d, row));
            y += h * d;
        }
        // The glass page's section labels stand in for the "Extensions (x of y)" line.
        // Under a card the first label stands the shared label gap below it (the 12 dp the label
        // adds itself, and these); with no card above, a little under the strip.
        let header_h = if self.glass_page() && self.ext_query.is_empty() {
            if y > tabs_end { glass_parts::LABEL_TOP_DP - 12.0 } else { 4.0 }
        } else {
            32.0
        };
        out.push((y, header_h * d, ExtRow::Header));
        out
    }

    /// Top of the page's body on screen: right under the header (there is no strip above it).
    pub fn ext_body_top(&self) -> f32 {
        self.page_top()
    }

    /// Where the first extension row starts.
    pub fn ext_list_start(&self) -> f32 {
        self.ext_top_rows().last().map_or(0.0, |(y, h, _)| y + h)
    }

    /// Top of the "Extension repositories" row after `n` extension rows.
    pub fn ext_manage_row_y(&self, n: usize) -> f32 {
        // Only the glass page's groups need the counts (they take a pass over the list).
        let counts = if self.glass_page() { Self::ext_group_counts(&self.extensions_view_cached()) } else { (0, 0) };
        self.ext_manage_row_y_with(n, self.ext_list_start(), counts)
    }

    pub(crate) fn ext_manage_row_y_with(&self, n: usize, list_start: f32, counts: (usize, usize)) -> f32 {
        // An empty list shows a sentence saying why: leave it room above this row.
        let reason = if n == 0 && !self.repo_extensions.is_empty() { 56.0 } else { 0.0 };
        // With nothing above it (no card, no list: just the header's 4 dp) this row is the page's first
        // card and stands PAGE_TOP_DP under the header row like every sub-page's, not 12 under the 4.
        let first = self.glass_page() && n == 0 && list_start <= 4.0 * self.density + 0.01;
        let gap = if first { glass_parts::PAGE_TOP_DP - 4.0 } else { 11.7 };
        // Its own label ("Lists") stands over it, so it reads as the way to the lists, not as another extension.
        let label = if self.glass_page() { glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP + if first { 0.0 } else { glass_parts::LABEL_TOP_DP - 12.0 } } else { 0.0 };
        list_start + self.ext_list_h(n, counts) + (gap + reason + label) * self.density
    }

    /// Why the extension list is empty, so it never just looks broken. None when it has rows
    /// or no list has been added yet.
    pub fn ext_empty_reason(&self) -> Option<String> {
        if self.repo_extensions.is_empty() || !self.extensions_view_cached().is_empty() {
            return None;
        }
        let q = self.ext_query.trim().to_ascii_lowercase();
        if !q.is_empty() {
            let hidden = (!self.settings.show_nsfw_sources)
                .then(|| self.repo_extensions.iter().find(|e| e.kind == self.kind() && e.nsfw != 0 && e.name.to_ascii_lowercase().contains(&q)))
                .flatten();
            return Some(match hidden {
                Some(e) => format!("{} is hidden (18+)", e.name),
                None => "Nothing matches".to_string(),
            });
        }
        Some(
            match self.ext_lang_filter.as_str() {
                "INST" => "None installed",
                "NEED" => "No missing extensions",
                _ => "None in this language",
            }
            .to_string(),
        )
    }

    /// Which group a row falls in on the glass page: installed, needed by the library, the rest.
    pub fn ext_group_of(e: &RepoExtension, need: usize) -> usize {
        if e.installed_code > 0 {
            0
        } else if need > 0 {
            1
        } else {
            2
        }
    }

    /// How many rows are installed and how many are needed (the rest are available); the
    /// list is already in that order.
    pub fn ext_group_counts(list: &[(RepoExtension, usize)]) -> (usize, usize) {
        let inst = list.iter().filter(|(e, n)| Self::ext_group_of(e, *n) == 0).count();
        let need = list.iter().filter(|(e, n)| Self::ext_group_of(e, *n) == 1).count();
        (inst, need)
    }

    /// How many columns of extension tiles there are and how wide each is: as many as fit on a
    /// wide computer window, each at least 300 dp, 12 dp apart. One column is the list.
    pub fn ext_columns(&self) -> (usize, f32) {
        let d = self.density;
        let inset = ui_parts::card_inset_dp(self.modern()) * d;
        let inner = (self.content_width() - 2.0 * inset).max(1.0);
        if !self.desktop || !self.modern() || self.side_frame() <= 0.0 {
            return (1, inner);
        }
        ui_flow::flow(inner, ui_flow::col_min_dp(self.modern(), ui_flow::BROWSE_COL_MIN_DP) * d, ui_flow::GAP_DP * d)
    }

    /// The glass page's label block, the gap above a label and a row's height (dp): History's
    /// label and a row as tall as its 44 tile and the room round it. Classic's stay as they were.
    pub fn ext_label_dp(&self) -> f32 {
        if self.glass_page() { glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP } else { EXT_LABEL_H }
    }

    pub fn ext_gap_dp(&self) -> f32 {
        if self.glass_page() { glass_parts::LABEL_TOP_DP } else { EXT_GROUP_GAP }
    }

    pub fn ext_row_dp(&self) -> f32 {
        if self.glass_page() { glass_parts::TILE_ROW_DP } else { EXT_ROW_H }
    }

    /// The space between a tile and the one under it: 12 dp between Modern's cards, none
    /// between Classic's flat rows.
    fn ext_vgap(&self) -> f32 {
        if self.ext_columns().0 > 1 && self.glass_page() { ui_flow::GAP_DP * self.density } else { 0.0 }
    }

    /// The height of a group of `size` rows in this many columns, with its label above.
    fn ext_group_h(&self, size: usize, with_label: bool) -> f32 {
        let d = self.density;
        let rows = size.div_ceil(self.ext_columns().0);
        (if with_label { self.ext_label_dp() * d } else { 0.0 }) + rows as f32 * self.ext_row_dp() * d + rows.saturating_sub(1) as f32 * self.ext_vgap()
    }

    /// Top of group `g`'s label, from the list's start (None when the group is empty).
    pub fn ext_label_y(&self, g: usize, counts: (usize, usize), n: usize) -> Option<f32> {
        let d = self.density;
        let sizes = [counts.0, counts.1, n.saturating_sub(counts.0 + counts.1)];
        if sizes[g] == 0 {
            return None;
        }
        let mut y = 0.0;
        for size in sizes.iter().take(g) {
            if *size > 0 {
                y += if y > 0.0 { self.ext_gap_dp() * d } else { 0.0 };
                y += self.ext_group_h(*size, true);
            }
        }
        if y > 0.0 {
            y += self.ext_gap_dp() * d;
        }
        // The first label stands a little under the strip above it.
        Some(y + if self.glass_page() { 12.0 * d } else { 0.0 })
    }

    /// Top of row `i` from the list's start: under its group's label on the glass page, down
    /// the plain list on Classic's; in a wide window the rows of a grid row share a top.
    pub fn ext_item_y(&self, i: usize, counts: (usize, usize)) -> f32 {
        let d = self.density;
        let cols = self.ext_columns().0;
        if !self.glass_page() {
            return (i / cols) as f32 * self.ext_row_dp() * d;
        }
        let (g, first) = if i < counts.0 { (0, 0) } else if i < counts.0 + counts.1 { (1, counts.0) } else { (2, counts.0 + counts.1) };
        self.ext_label_y(g, counts, usize::MAX / 2).unwrap_or(0.0) + self.ext_label_dp() * d + ((i - first) / cols) as f32 * (self.ext_row_dp() * d + self.ext_vgap())
    }

    /// Where row `i`'s frame is across the page: `(left, width)`. The frame is the page's own
    /// width on one column; in a column it has Modern's 16 dp margin each side, so the sums that
    /// place a row in the page place it in its column.
    pub fn ext_item_frame(&self, i: usize, counts: (usize, usize)) -> (f32, f32) {
        let d = self.density;
        let (cols, col_w) = self.ext_columns();
        if cols < 2 {
            return (self.content_left(), self.content_width());
        }
        let first = if !self.glass_page() || i < counts.0 { 0 } else if i < counts.0 + counts.1 { counts.0 } else { counts.0 + counts.1 };
        let inset = ui_parts::card_inset_dp(self.modern()) * d;
        (self.content_left() + ui_flow::col_x((i - first) % cols, col_w, ui_flow::GAP_DP * d), col_w + 2.0 * inset)
    }

    /// The "Extension repositories" row: the page's width, or one tile's in a wide window.
    pub fn ext_manage_frame(&self) -> (f32, f32) {
        // A row of its own, the page's width, whatever the columns of the extensions above it.
        (self.content_left(), self.content_width())
    }

    /// Height of the whole grouped list.
    pub fn ext_list_h(&self, n: usize, counts: (usize, usize)) -> f32 {
        if n == 0 { 0.0 } else { self.ext_item_y(n - 1, counts) + self.ext_row_dp() * self.density }
    }

    /// The row under the point `x`, `rel` down the list (either look; a column in a wide window).
    pub fn ext_item_at_xy(&self, x: f32, rel: f32, n: usize, counts: (usize, usize)) -> Option<usize> {
        // Side by side, tiles' frames overlap by their margins: the card is what a click lands on.
        let inset = if self.ext_columns().0 > 1 { ui_parts::card_inset_dp(self.modern()) * self.density } else { 0.0 };
        (0..n).find(|&i| {
            let y = self.ext_item_y(i, counts);
            let (fx, fw) = self.ext_item_frame(i, counts);
            rel >= y && rel < y + self.ext_row_dp() * self.density && x >= fx + inset && x < fx + fw - inset
        })
    }

    /// The row's one text button (Install, Update or Open), at the row's right as it always was,
    /// and for an installed row the small round more button left of it. Measured from the top
    /// of the row at `row_top`. Drawing and taps both use this.
    pub fn ext_row_buttons(&self, cx: f32, cw: f32, row_top: f32, installed: bool) -> (Rect, Option<Rect>) {
        self.ext_row_buttons_for_w(cx, cw, row_top, installed, 0.0)
    }

    /// The extension row's action and optional more buttons, widening the main button to `min_w_dp` when needed.
    pub fn ext_row_buttons_for_w(&self, cx: f32, cw: f32, row_top: f32, installed: bool, min_w_dp: f32) -> (Rect, Option<Rect>) {
        let d = self.density;
        let row_h = self.ext_row_dp() * d;
        // The glass groups (both looks) and Modern's rows sit inside their card by the same shift.
        let sh = if self.modern() || self.glass_page() { ui_parts::OLD_ROW_SHIFT_DP * d } else { 0.0 };
        let base_w: f32 = if self.glass_page() { 68.0 } else { 80.0 };
        let w = base_w.max(min_w_dp) * d;
        let x = cx + cw - 14.0 * d - sh - w;
        let h = 36.0 * d;
        let main = Rect::new(x, row_top + (row_h - h) * 0.5, w, h);
        // The more button is only its three dots (a plain glyph); its touch area is larger.
        let more = installed.then(|| Rect::new(x - EXT_ROW_MORE_GAP_DP * d - EXT_MORE_W_DP * d, main.y, EXT_MORE_W_DP * d, h));
        (main, more)
    }

    /// Row button rects matching the measured width of the button label shown for `ext`.
    pub fn ext_row_buttons_for_ext(&self, cx: f32, cw: f32, row_top: f32, ext: &RepoExtension) -> (Rect, Option<Rect>) {
        let installed = ext.installed_code > 0;
        let removing = self.ext_removing.contains(&ext.pkg);
        let installing = self.ext_installing.contains(&ext.pkg);
        let min_w_dp = if removing {
            self.ext_btn_min_w_dp[4]
        } else if installing {
            self.ext_btn_min_w_dp[3]
        } else if installed && !ext.has_update() {
            self.ext_btn_min_w_dp[0]
        } else if installed {
            self.ext_btn_min_w_dp[2]
        } else {
            self.ext_btn_min_w_dp[1]
        };
        self.ext_row_buttons_for_w(cx, cw, row_top, installed, min_w_dp)
    }

    /// Where the right edge of the menu that grows from an installed row's three dots (`dots`,
    /// in page positions) is: the right edge of the row's text button, the row's right inset.
    pub fn ext_menu_right(&self, dots: Rect) -> f32 {
        let d = self.density;
        let base_w: f32 = if self.glass_page() { 68.0 } else { 80.0 };
        let measured = self.ext_btn_min_w_dp[0].max(self.ext_btn_min_w_dp[2]);
        let w = base_w.max(measured) * d;
        dots.x + dots.w + EXT_ROW_MORE_GAP_DP * d + w
    }

    /// The card an extension row sits in, as the drawing puts it.
    pub fn ext_row_card(&self, cx: f32, cw: f32, row_top: f32) -> Rect {
        let d = self.density;
        if self.glass_page() {
            let inset = ui_parts::card_inset_dp(self.modern()) * d;
            Rect::new(cx + inset, row_top, cw - 2.0 * inset, self.ext_row_dp() * d)
        } else {
            Rect::new(cx, row_top, cw, self.ext_row_dp() * d)
        }
    }

    /// How much narrower an installed row's words are than another row's: the dots' ink and the gap before it
    /// (the dots stand in the middle of their box, so the box's empty edge is not reserved).
    pub fn ext_more_cut(&self, installed: bool) -> f32 {
        if !installed {
            return 0.0;
        }
        (EXT_ROW_MORE_GAP_DP + (EXT_MORE_W_DP + EXT_MORE_INK_DP) * 0.5) * self.density
    }

    /// The button at the right of the updates strip and the needed banner.
    pub fn ext_banner_button(&self, y: f32) -> Rect {
        let d = self.density;
        if self.glass_page() {
            // Centred in the 76 dp summary row; narrower pill on tight phones so the two text lines have room.
            let (w, h) = if self.content_width() < 400.0 * d { (88.0, 36.0) } else { (104.0, 36.0) };
            let right_pad = if self.content_width() < 400.0 * d { 28.0 } else { 32.0 };
            return Rect::new(self.width - (right_pad + w) * d, y + (EXT_SUMMARY_H - h) * 0.5 * d, w * d, h * d);
        }
        Rect::new(self.width - 122.0 * d, y + 12.0 * d, 100.0 * d, 32.0 * d)
    }

    /// A list's `repo.json` arrived (fetched beside its index): keep its details for backups.
    pub fn on_repo_meta(&mut self, repo_url: &str, json: &str, db: &MangaDb) {
        if let Some(meta) = crate::model::parse_repo_meta(json) {
            let _ = db.set_repo_meta(repo_url, &meta);
        }
    }

    /// Saves which sides each loaded list serves, so a backup can put manga lists where Mihon
    /// keeps them and anime lists where Aniyomi does. Lists not loaded yet are left alone.
    pub fn remember_repo_sides(&self, db: &MangaDb) {
        for repo in &self.repos {
            let label = self.repo_kind_label(repo);
            if !label.is_empty() {
                let _ = db.set_repo_sides(&repo.url, label != "Anime", label != "Manga");
            }
        }
    }

    pub(crate) fn open_extension_repos(&mut self) {
        self.push_screen(Screen::Extensions);
        for repo in self.repos.clone() {
            self.request_repo_list(repo.url);
        }
    }
}

/// The gap between an installed row's more button and its text button (the add-on rows keep their own, `EXT_MORE_GAP_DP`).
pub const EXT_MORE_GAP_DP: f32 = 8.0;
/// The same on the extension rows: with the empty edge of the dots' box (2.65 dp each side) the dots stand 7.7 dp
/// from the button, near the 8 dp the words keep from the dots.
pub const EXT_ROW_MORE_GAP_DP: f32 = 5.0;
/// The width of the three dots themselves (the touch area round them is 44 dp).
pub const EXT_MORE_W_DP: f32 = 20.0;

/// The ink of the three dots (their circles' outer edges): 14 dp between the outer centres and 3 for the circles.
pub const EXT_MORE_INK_DP: f32 = 14.7;

/// Height of one extension row.
pub const EXT_ROW_H: f32 = 64.0;

/// Where a list's `repo.json` is: beside its index.
pub fn repo_meta_url(repo_url: &str) -> String {
    format!("{}/repo.json", crate::model::repo_base(repo_url))
}

impl AppState {
    /// What the field that takes a repository's address says: with big-screen mode on the
    /// button to press, otherwise tap (phone) or click (computer). `long` names the kind of
    /// list the Extensions page takes; the repositories page just says "a list".
    pub fn paste_field_words(&self, long: bool) -> String {
        let what = if long {
            #[cfg(feature = "appstore")]
            {
                "an extension list"
            }
            #[cfg(not(feature = "appstore"))]
            {
                "a Mihon or Aniyomi extension list"
            }
        } else {
            "a list"
        };
        if self.big_on() {
            format!("Press A to type the address of {what}")
        } else {
            format!("{} here and paste the address of {what}", if self.desktop { "Click" } else { "Tap" })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_version_omits_v_prefix_in_ext_row_subtitle() {
        let ext = RepoExtension {
            name: "Northwind Reader".into(),
            pkg: "p.0.0".into(),
            apk: String::new(),
            lang: "en".into(),
            code: 1,
            version: String::new(),
            nsfw: 0,
            cloudflare: false,
            repo_base_url: String::new(),
            repo_url: String::new(),
            installed_code: 1,
            installed_version: String::new(),
            unpacked_sha256: None,
            installed_sha256: None,
            source_ids: Vec::new(),
            kind: 0,
            stand_in: false,
        };
        assert_eq!(AppState::ext_row_subtitle(&ext, 0), "English");
    }
}
