//! The More tab's rows, in one list shared by drawing and taps.

use super::*;
use std::borrow::Cow;
use super::glass_parts::{RowEnd, RowLead};
use ui_parts::{desc_lines, row_height_dp};

/// The name of the translation queue page: its row on More and its own title.
pub const TRANSLATIONS_TITLE: &str = "Translation queue";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoreRow {
    DownloadedOnly,
    Incognito,
    PrivateLibrary,
    Categories,
    SwitchSources,
    Downloads,
    Addons,
    Translations,
    Settings,
    About,
}

impl MoreRow {
    pub const ALL: [MoreRow; 10] = [
        MoreRow::DownloadedOnly,
        MoreRow::Incognito,
        MoreRow::PrivateLibrary,
        MoreRow::Categories,
        MoreRow::SwitchSources,
        MoreRow::Downloads,
        MoreRow::Addons,
        MoreRow::Translations,
        MoreRow::Settings,
        MoreRow::About,
    ];
}

const HEADER_H: f32 = 92.0;
const ROW_H: f32 = super::glass_parts::ROW_MIN_ONE_DP;
/// What each further line of a description adds to a row.
pub const DESC_LINE_DP: f32 = 17.0;

const GAP: f32 = ui_flow::GAP_DP;
/// The new-look note: its card, and the space it takes above the first row.
const NOTE_H: f32 = 60.0;
const NOTE_SPACE: f32 = 72.0;

/// One More row as laid out: where it is, its words, and how its description was set.
#[derive(Clone, Debug)]
pub struct MoreRowInfo {
    pub y: f32,
    pub h: f32,
    pub row: MoreRow,
    pub title: &'static str,
    pub desc: String,
    /// 1 or 2 lines, and where the second line starts in `desc` (byte offset, 0 if one).
    pub lines: usize,
    pub split: usize,
    /// The row's frame across the page: the page's own width in one column, its card's column
    /// (with Modern's margin each side) in a wide window.
    pub fx: f32,
    pub fw: f32,
}

/// The Settings hub's rows as laid out: tops (one more than the rows, the last being the
/// total) and each description's lines.
#[derive(Clone, Debug, Default)]
pub struct HubInfo {
    pub tops: [f32; 9],
    pub lines: [(usize, usize); 8],
}

/// The rows' layout, worked out once and reused until something it depends on changes.
#[derive(Default)]
pub struct RowCache {
    key: u64,
    more: Option<std::rc::Rc<Vec<MoreRowInfo>>>,
    more_complete: bool,
    hub_key: u64,
    hub: Option<std::rc::Rc<HubInfo>>,
    hub_complete: bool,
}

/// Added to the text size in the key of a Settings note, so a note's count (up to three
/// lines) is never mixed up with a two-line description's.
const NOTE_SALT: f32 = 0.37;
/// The same for the width of a value or button word.
const END_SALT: f32 = 0.71;
/// The same for a row name's line count.
const NAME_SALT: f32 = 0.53;

/// The most measured descriptions kept at one window size (a page of settings is about 60).
pub const DESC_CACHE_MAX: usize = 1024;

/// The key a measured description is remembered under: its words, the room and the text
/// size, and the look. The drawing side measures with the real font and stores the answer
/// under this key; layout and drawing then read the same answer.
pub fn desc_key(text: &str, em_px: f32, w_px: f32, modern: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (text, em_px.to_bits(), w_px.round().to_bits(), modern).hash(&mut h);
    h.finish()
}

impl AppState {
    /// Rows whose words must be read in full may use a second line in Modern; every other
    /// row is one line, cut with an ellipsis. None of today's More rows is marked.
    pub fn more_row_two(&self, _row: MoreRow) -> bool {
        false
    }

    /// What a More row has at its right end in Modern: a switch, or a chevron in the 44 box.
    pub fn more_row_end(&self, row: MoreRow) -> RowEnd {
        match row {
            MoreRow::DownloadedOnly | MoreRow::Incognito => RowEnd::Switch,
            _ => RowEnd::Glyph,
        }
    }

    /// A Modern card's row: the page margin in from each side of `row`.
    pub fn card_row_rect(&self, row: Rect) -> Rect {
        let m = ui_parts::MARGIN_DP * self.density;
        Rect::new(row.x + m, row.y, (row.w - 2.0 * m).max(1.0), row.h)
    }

    /// Where a More row is on the page (its top from the top of the page, before scrolling).
    pub fn more_card_rect(&self, info: &MoreRowInfo) -> Rect {
        self.card_row_rect(Rect::new(info.fx, info.y, info.fw, info.h))
    }

    /// The parts of a More row in Modern: the icon, the words' room and the end part. Drawing
    /// and measuring both read this.
    pub fn more_row_grid(&self, info: &MoreRowInfo) -> super::glass_parts::RowGrid {
        super::glass_parts::row_grid(self.more_card_rect(info), RowLead::Icon, self.more_row_end(info.row), self.density)
    }

    /// The Settings hub's row `i` in Modern, in page positions.
    pub fn hub_card_rect(&self, i: usize) -> Rect {
        let hub = self.hub_info();
        self.card_row_rect(Rect::new(0.0, hub.tops[i], self.width, hub.tops[i + 1] - hub.tops[i]))
    }

    pub fn hub_row_grid(&self, i: usize) -> super::glass_parts::RowGrid {
        super::glass_parts::row_grid(self.hub_card_rect(i), RowLead::Icon, RowEnd::Glyph, self.density)
    }

    /// The grey line's size in pixels.
    pub fn desc_em_px(&self) -> f32 {
        (if self.modern() { 13.0 } else { 12.0 }) * self.density
    }

    /// A description's measured lines `(count, where the second starts)`, if the drawing
    /// side has measured it at this room.
    pub fn desc_measured(&self, text: &str, w_px: f32) -> Option<(usize, usize)> {
        self.desc_measured.borrow().get(&desc_key(text, self.desc_em_px(), w_px, self.modern())).copied()
    }

    /// Remembers a measurement (called by the drawing side once per new text and room).
    pub fn set_desc_measured(&self, text: &str, w_px: f32, lines: usize, split: usize) {
        self.store_measured(desc_key(text, self.desc_em_px(), w_px, self.modern()), lines, split);
    }

    /// A Settings note's measured line count (1 to [NOTE_MAX_LINES]), if the drawing side has
    /// measured it at this room. Kept apart from the descriptions that may use two lines only.
    pub fn note_measured(&self, text: &str, w_px: f32) -> Option<usize> {
        self.desc_measured.borrow().get(&desc_key(text, self.desc_em_px() + NOTE_SALT, w_px, self.modern())).map(|m| m.0)
    }

    /// A Settings row name's measured line count (1 or 2) at this room.
    pub fn name_measured(&self, text: &str, w_px: f32) -> Option<usize> {
        self.desc_measured.borrow().get(&desc_key(text, self.desc_em_px() + NAME_SALT, w_px, self.modern())).map(|m| m.0)
    }

    pub fn set_name_measured(&self, text: &str, w_px: f32, lines: usize) {
        self.store_measured(desc_key(text, self.desc_em_px() + NAME_SALT, w_px, self.modern()), lines, 0);
    }

    pub fn set_note_measured(&self, text: &str, w_px: f32, lines: usize) {
        self.store_measured(desc_key(text, self.desc_em_px() + NOTE_SALT, w_px, self.modern()), lines, 0);
    }

    /// The measured width (pixels) of a Settings row's value or button word at `em_dp`, if the
    /// drawing side has measured it. Stored in the same map, a tenth of a pixel to the unit.
    pub fn end_w_measured(&self, text: &str, em_dp: f32) -> Option<f32> {
        self.desc_measured.borrow().get(&desc_key(text, em_dp + END_SALT, 0.0, self.modern())).map(|m| m.0 as f32 / 10.0)
    }

    pub fn set_end_w_measured(&self, text: &str, em_dp: f32, w_px: f32) {
        self.store_measured(desc_key(text, em_dp + END_SALT, 0.0, self.modern()), (w_px * 10.0).ceil() as usize, 0);
    }

    fn store_measured(&self, key: u64, lines: usize, split: usize) {
        // Entries are keyed by the room they were measured in. When the window, the density
        // or the look changes, none of the old ones can be asked for again: drop them (a
        // drag-resize on a computer would otherwise add a whole page of them per step).
        let epoch = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (self.width.to_bits(), self.density.to_bits(), self.modern()).hash(&mut h);
            h.finish()
        };
        let mut map = self.desc_measured.borrow_mut();
        if self.desc_epoch.replace(epoch) != epoch || map.len() >= DESC_CACHE_MAX {
            map.clear();
        }
        map.insert(key, (lines, split));
        drop(map);
        self.measure_gen.set(self.measure_gen.get() + 1);
    }

    /// The lines of a description: the measured answer, or (before any drawing) the estimate.
    fn desc_result(&self, text: &str, w_px: f32) -> ((usize, usize), bool) {
        match self.desc_measured(text, w_px) {
            Some(m) => (m, true),
            None => ((desc_lines(text, self.desc_em_px() / self.density, w_px / self.density), 0), false),
        }
    }

    /// Where the grey text of a More row has room to run (pixels): the row's width less
    /// the icon, the switch or arrow and the card's margin.
    pub fn more_desc_width_px(&self, row: MoreRow) -> f32 {
        self.more_desc_width_in(row, self.content_left(), self.content_width())
    }

    /// The same for a row in the frame `fx`, `fw` wide.
    pub fn more_desc_width_in(&self, row: MoreRow, fx: f32, fw: f32) -> f32 {
        if self.modern() {
            // The row grid's room: after the icon, before the switch or the end box.
            let card = self.card_row_rect(Rect::new(fx, 0.0, fw, 60.0 * self.density));
            return super::glass_parts::row_grid(card, RowLead::Icon, self.more_row_end(row), self.density).text_w.max(8.0);
        }
        let toggle = matches!(row, MoreRow::DownloadedOnly | MoreRow::Incognito);
        (fw - 2.0 * self.card_shift_px() - if toggle { 130.0 } else { 92.0 } * self.density).max(8.0)
    }

    /// The columns the More groups sit in on a wide window and how wide each is: as many as
    /// fit, each at least 360 dp, 12 dp apart. One column is the single list.
    pub fn more_columns(&self) -> (usize, f32) {
        let d = self.density;
        let inset = ui_parts::card_inset_dp(self.modern()) * d;
        let inner = (self.content_width() - 2.0 * inset).max(1.0);
        if !self.desktop || !self.modern() || self.side_frame() <= 0.0 {
            return (1, inner);
        }
        ui_flow::flow(inner, ui_flow::MORE_COL_MIN_DP * d, ui_flow::GAP_DP * d)
    }

    /// How far a Modern card's content sits in beyond the old 6 dp inset (the card is on the
    /// shared 16 dp margin); zero in Classic.
    pub fn card_shift_px(&self) -> f32 {
        if self.modern() { ui_parts::OLD_ROW_SHIFT_DP * self.density } else { 0.0 }
    }

    /// Where the Settings hub's grey text has room to run (pixels).
    pub fn hub_desc_width_px(&self) -> f32 {
        if self.modern() {
            let card = self.card_row_rect(Rect::new(0.0, 0.0, self.width, 60.0 * self.density));
            return super::glass_parts::row_grid(card, RowLead::Icon, RowEnd::Glyph, self.density).text_w.max(8.0);
        }
        (self.width - 82.0 * self.density - 2.0 * self.card_shift_px()).max(8.0)
    }

    fn more_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.ui_language().hash(&mut h);
        let (now, waiting, failed) = self.downloads_counts();
        (self.width.to_bits(), self.density.to_bits(), self.modern(), self.desktop, self.new_look_note_shown(), self.measure_gen.get(), self.more_columns().0).hash(&mut h);
        (self.private_vault_exists, self.private_unlocked, self.private_has_bio, self.private_library.len()).hash(&mut h);
        (self.categories.len(), self.translating.len(), now, waiting, failed, self.platform_lacks.len()).hash(&mut h);
        self.addons_summary().hash(&mut h);
        // Keep the More summary cache current when library or installed-source lists change,
        // without building/sorting the migration summary on every frame.
        (self.list_generation, self.library.len(), self.other_side_count).hash(&mut h);
        self.sources.len().hash(&mut h);
        for source in &self.sources {
            (source.id, source.kind).hash(&mut h);
        }
        h.finish()
    }

    /// The rows as laid out, worked out again only when something they depend on changes.
    pub fn more_infos(&self) -> std::rc::Rc<Vec<MoreRowInfo>> {
        use MoreRow::*;
        let key = self.more_key();
        {
            let c = self.row_cache.borrow();
            if c.key == key {
                if let Some(m) = &c.more {
                    return m.clone();
                }
            }
        }
        let d = self.density;
        // The board's three cards. Classic keeps the old thin groups: Private library alone.
        let modern = self.modern();
        let lacks_translation = self.platform_lacks.contains(&Lacks::Translation);
        let all_groups: [&[MoreRow]; 4] = [&[DownloadedOnly, Incognito], &[PrivateLibrary], &[Categories, SwitchSources, Downloads, Addons, Translations], &[Settings, About]];
        let modern_groups: [&[MoreRow]; 3] = [&[DownloadedOnly, Incognito], &[PrivateLibrary, Categories, SwitchSources, Downloads, Addons, Translations], &[Settings, About]];
        let (cols, col_w) = self.more_columns();
        let wide = cols > 1;
        // Wide, Classic has the same three groups as Modern, side by side; on a phone it keeps
        // its thin groups.
        let groups: &[&[MoreRow]] = if modern || wide { &modern_groups } else { &all_groups };
        let mut out = Vec::with_capacity(9);
        let mut complete = true;
        let inset = ui_parts::card_inset_dp(self.modern()) * d;
        let gap = ui_flow::GAP_DP * d;
        let top = self.more_top();
        let mut y = top;
        // Wide: the groups are cards side by side, `cols` to a grid row, each row of cards as
        // tall as its tallest.
        let (mut row_top, mut row_bottom) = (top, top);
        for (gi, g) in groups.iter().enumerate() {
            let (fx, fw) = if wide {
                let c = gi % cols;
                if c == 0 && gi > 0 {
                    row_top = row_bottom + gap;
                }
                y = row_top;
                (self.content_left() + ui_flow::col_x(c, col_w, gap), col_w + 2.0 * inset)
            } else {
                if gi > 0 {
                    y += GAP * d;
                }
                (self.content_left(), self.content_width())
            };
            for row in g.iter().filter(|r| !(lacks_translation && **r == Translations)) {
                let (title, desc) = self.more_row_text(*row);
                // Modern: one line cut with an ellipsis, unless the row is marked two (then
                // measured). A one-line row needs no measuring at all.
                let ((lines, split), done) = if desc.is_empty() || (self.modern() && !self.more_row_two(*row)) {
                    ((usize::from(!desc.is_empty()), 0), true)
                } else {
                    self.desc_result(&desc, self.more_desc_width_in(*row, fx, fw))
                };
                complete &= done;
                let h = if self.modern() { super::glass_parts::row_min_dp(lines) } else { row_height_dp(ROW_H, lines, DESC_LINE_DP) } * d;
                out.push(MoreRowInfo { y, h, row: *row, title, desc: desc.into_owned(), lines, split, fx, fw });
                y += h;
            }
            row_bottom = row_bottom.max(y);
        }
        let rc = std::rc::Rc::new(out);
        let mut c = self.row_cache.borrow_mut();
        c.key = key;
        c.more = Some(rc.clone());
        c.more_complete = complete;
        rc
    }

    /// True once every More description has been measured (until then the layout uses the
    /// estimate).
    pub fn more_measured(&self) -> bool {
        let _ = self.more_infos();
        self.row_cache.borrow().more_complete
    }

    /// The rows as drawn: `(y from the top of the page before scrolling, height, row)`.
    /// A 12-point gap with a line marks each new group.
    pub fn more_layout(&self) -> Vec<(f32, f32, MoreRow)> {
        self.more_infos().iter().map(|i| (i.y, i.h, i.row)).collect()
    }

    fn hub_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.width.to_bits(), self.density.to_bits(), self.modern(), self.desktop, self.measure_gen.get(), self.hub_sections().len()).hash(&mut h);
        h.finish()
    }

    /// The Settings hub's layout, worked out again only when the width, the look or a
    /// measurement changes.
    pub fn hub_info(&self) -> std::rc::Rc<HubInfo> {
        let key = self.hub_key();
        {
            let c = self.row_cache.borrow();
            if c.hub_key == key {
                if let Some(m) = &c.hub {
                    return m.clone();
                }
            }
        }
        let mut info = HubInfo::default();
        let complete = true;
        let mut y = if self.modern() { super::glass_parts::PAGE_TOP_DP * self.density } else { 0.0 };
        let hub_len = self.hub_sections().len();
        for i in 0..hub_len {
            info.tops[i] = y;
            info.lines[i] = (0, 0);
            y += if self.modern() { super::glass_parts::row_min_dp(0) } else { ROW_H } * self.density;
        }
        info.tops[hub_len] = y;
        let rc = std::rc::Rc::new(info);
        let mut c = self.row_cache.borrow_mut();
        c.hub_key = key;
        c.hub = Some(rc.clone());
        c.hub_complete = complete;
        rc
    }

    pub fn hub_measured(&self) -> bool {
        let _ = self.hub_info();
        self.row_cache.borrow().hub_complete
    }

    /// A row's name and the grey line under it: the state of the thing it opens, in plain
    /// words. Settings and About have no second line on the glass look.
    pub fn more_row_text(&self, row: MoreRow) -> (&'static str, Cow<'static, str>) {
        use MoreRow::*;
        let modern = self.modern();
        match row {
            DownloadedOnly => (self.tr("Downloaded only"), "".into()),
            Incognito => (self.tr("Incognito mode"), "".into()),
            PrivateLibrary => (
                self.tr("Private library"),
                if !self.private_vault_exists {
                    self.tr("Not set up")
                } else if self.private_unlocked {
                    self.tr("Unlocked")
                } else {
                    self.tr("Locked")
                }
                .into(),
            ),
            Categories => (
                self.tr("Categories"),
                match self.categories.len() {
                    0 => self.tr("No categories yet").into(),
                    1 => self.tr("1 category").into(),
                    n => self.tr("{n} categories").replace("{n}", &n.to_string()).into(),
                },
            ),
            SwitchSources => {
                let sources = self.migrate_sources();
                let titles: usize = sources.iter().map(|s| s.manga_count).sum();
                let missing = sources.iter().filter(|s| !s.is_installed).count();
                let base = match (sources.len(), titles) {
                    (0, _) => self.tr("No saved titles").to_owned(),
                    (1, 1) => self.tr("1 title from 1 source").to_owned(),
                    (n, 1) => self.tr("1 title from {n} sources").replace("{n}", &n.to_string()),
                    (1, n) => self.tr("{n} titles from 1 source").replace("{n}", &n.to_string()),
                    (s, n) => self.tr("{n} titles from {s} sources").replace("{n}", &n.to_string()).replace("{s}", &s.to_string()),
                };
                let desc = match missing {
                    0 => base,
                    1 => self.tr("1 missing source").to_owned(),
                    n => self.tr("{n} missing sources").replace("{n}", &n.to_string()),
                };
                (self.tr("Switch sources"), desc.into())
            }
            Downloads => (self.tr("Downloads"), self.downloads_summary().into()),
            Addons => (self.tr("Add-ons"), self.addons_summary().into()),
            Translations => {
                let running = self.translating.len();
                (self.tr(TRANSLATIONS_TITLE), if running > 0 { self.tr("{n} running").replace("{n}", &running.to_string()).into() } else { self.tr("Nothing waiting").into() })
            }
            Settings => (self.tr("Settings"), "".into()),
            About => (
                self.tr("About"),
                match &self.app_update {
                    crate::app_update::AppUpdateState::Available(info) => format!("Version {} available", info.version).into(),
                    crate::app_update::AppUpdateState::ReadyToRestart(_) => self.tr("Restart to finish update").into(),
                    _ if modern => "".into(),
                    _ => concat!("Version ", env!("CARGO_PKG_VERSION")).into(),
                },
            ),
        }
    }

    /// Lines (1 or 2) the grey line of Settings hub row `i` takes.
    pub fn hub_row_lines(&self, i: usize) -> usize {
        self.hub_info().lines.get(i).map_or(1, |l| l.0)
    }

    /// Height of Settings hub row `i` on screen.
    pub fn hub_row_h(&self, i: usize) -> f32 {
        let t = self.hub_info().tops;
        t[i + 1] - t[i]
    }

    /// Top of Settings hub row `i`, from the top of the list.
    pub fn hub_row_top(&self, i: usize) -> f32 {
        self.hub_info().tops[i.min(self.hub_sections().len())]
    }

    /// Total height of the Settings hub list.
    pub fn hub_total_h(&self) -> f32 {
        self.hub_info().tops[self.hub_sections().len()]
    }

    /// Which hub row a point `rel_y` down the list (before scrolling) is in.
    pub fn hub_row_at(&self, rel_y: f32) -> Option<usize> {
        let t = self.hub_info().tops;
        (0..self.hub_sections().len()).find(|&i| rel_y >= t[i] && rel_y < t[i + 1])
    }

    /// Where the first row starts, before scrolling: under the header, and under the
    /// new-look note while it shows.
    pub fn more_top(&self) -> f32 {
        let wide = self.more_columns().0 > 1;
        if self.modern() {
            // The app row (a tile row: its icon tile 16 dp from the top, the foot and the side), then 12 to the first card; a wide window has no app row (the
            // side panel carries the app's name).
            let note = if self.new_look_note_shown() { NOTE_SPACE } else { 0.0 };
            return (super::glass_parts::PAGE_TOP_DP + note + if wide { 0.0 } else { super::glass_parts::TILE_ROW_DP + GAP }) * self.density;
        }
        let note = if self.new_look_note_shown() { NOTE_SPACE } else { 0.0 };
        (if wide { 12.0 } else { HEADER_H } + note) * self.density
    }

    /// Modern: the app row at the top of More (the icon tile, the name, the library count),
    /// on screen. Classic has its centred name instead.
    pub fn more_app_rect(&self) -> Option<Rect> {
        if !self.modern() || self.more_columns().0 > 1 {
            return None;
        }
        let d = self.density;
        let m = ui_parts::MARGIN_DP * d;
        let note = if self.new_look_note_shown() { NOTE_SPACE } else { 0.0 };
        Some(Rect::new(self.content_left() + m, self.header_bottom() + (super::glass_parts::PAGE_TOP_DP + note) * d - self.scroll_y, (self.content_width() - 2.0 * m).max(1.0), super::glass_parts::TILE_ROW_DP * d))
    }

    /// Old libraries stay on Classic; they get one note on More about the new look. It goes
    /// once it has been closed or tapped, or once they are on Modern.
    pub fn new_look_note_shown(&self) -> bool {
        self.settings.look == Look::Classic
            && !self.settings.new_look_note_seen
            && !self.platform_lacks.contains(&super::Lacks::ModernLook)
            && self.screen == Screen::Main(MainTab::More)
            && self.more_columns().0 == 1
    }

    /// The note's card on screen.
    pub fn new_look_note_rect(&self) -> Rect {
        let d = self.density;
        // First on the page, at the cards' margin; the app row and the cards start under it.
        let m = ui_parts::MARGIN_DP * d;
        Rect::new(self.content_left() + m, self.header_bottom() + super::glass_parts::PAGE_TOP_DP * d - self.scroll_y, self.content_width() - 2.0 * m, NOTE_H * d)
    }

    /// The close mark on the note's right end (a roomy touch target).
    pub fn new_look_note_close_rect(&self) -> Rect {
        let r = self.new_look_note_rect();
        let s = 56.0 * self.density;
        Rect::new(r.x + r.w - s, r.y + (r.h - s) * 0.5, s, s)
    }

    fn mark_new_look_note_seen(&mut self, db: &MangaDb) {
        self.settings.new_look_note_seen = true;
        let _ = db.save_settings(&self.settings);
    }

    /// Where row `row` is on screen: `(top, height)`.
    pub fn more_row_y(&self, row: MoreRow) -> (f32, f32) {
        let (y, h) = self.more_infos().iter().find(|i| i.row == row).map_or((0.0, 0.0), |i| (i.y, i.h));
        (self.header_bottom() + y - self.scroll_y, h)
    }

    pub(crate) fn more_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if self.new_look_note_shown() {
            let note = self.new_look_note_rect();
            if note.contains(x, y) {
                let close = self.new_look_note_close_rect();
                self.mark_new_look_note_seen(db);
                if !close.contains(x, y) {
                    self.push_screen(Screen::SettingsSub(SettingsSection::Appearance));
                }
                return;
            }
        }
        let rel_y = y - self.header_bottom() + self.scroll_y;
        // Side by side, groups' frames overlap by their margins: the card is what a click lands on.
        let inset = if self.more_columns().0 > 1 { ui_parts::card_inset_dp(self.modern()) * self.density } else { 0.0 };
        let Some(row) = self.more_infos().iter().find(|i| rel_y >= i.y && rel_y < i.y + i.h && x >= i.fx + inset && x < i.fx + i.fw - inset).map(|i| i.row) else { return };
        self.more_row_act(row, db);
    }

    /// More > "Switch sources": the sources your library uses.
    pub fn open_migrate_list(&mut self) {
        self.migrate_sources_selected.clear();
        self.push_screen(Screen::MigrateList);
    }

    /// The bar that moves every ticked source's titles at once.
    pub fn migrate_sources_bar_top(&self) -> f32 {
        self.height - self.bot_ins - 64.0 * self.density
    }

    /// A tap on the source list: the tick box on the right picks a whole source (the bar
    /// at the bottom then moves all its titles); with nothing ticked, a row opens its titles.
    pub(crate) fn migrate_list_tap(&mut self, x: f32, y: f32) {
        let d = self.density;
        if !self.migrate_sources_selected.is_empty() && y >= self.migrate_sources_bar_top() {
            self.start_bulk_migrate_sources();
            return;
        }
        let list = self.migrate_sources();
        let (sec_h, row_h) = (34.0 * d, 64.0 * d);
        let rel_y = y - self.header_bottom() + self.scroll_y;
        if rel_y < sec_h {
            return;
        }
        let Some(ms) = list.get(((rel_y - sec_h) / row_h) as usize) else { return };
        if x > self.content_left() + self.content_width() - 82.0 * d || !self.migrate_sources_selected.is_empty() {
            self.toggle_migrate_source_select(ms.source_id);
        } else {
            self.review_source_titles(ms.source_id, ms.name.clone(), Default::default());
        }
    }
}
