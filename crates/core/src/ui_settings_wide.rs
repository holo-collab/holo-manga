//! Settings on a wide computer window: every section is one card on the one Settings page,
//! in as many columns as fit, each with its name as a small muted label above it. The rows
//! of a section are the rows of its own page (`settings_rows`), so a click on one does what
//! it does there.

use super::glass_parts as gp;
use super::*;
use ui_flow as fl;

/// The sections of the wide Settings page, in reading order.
pub const WIDE_SECTIONS: [SettingsSection; 9] = [
    SettingsSection::Appearance,
    SettingsSection::Library,
    SettingsSection::Reader,
    SettingsSection::Player,
    SettingsSection::Browse,
    SettingsSection::Translation,
    SettingsSection::Tracking,
    SettingsSection::DataStorage,
    SettingsSection::About,
];

/// One section's card on the wide page. Rectangles are in page positions: x across the page,
/// y from the page top before scrolling.
#[derive(Clone, Debug, PartialEq)]
pub struct SecBox {
    pub sec: SettingsSection,
    pub col: usize,
    /// The small muted name above the card.
    pub label: Rect,
    /// Modern: the rounded card. Classic: the block of rows.
    pub card: Rect,
    /// Each row, full width of the card, in the order of `settings_rows`.
    pub rows: Vec<Rect>,
    /// Appearance: the Classic and Modern look cards.
    pub look: Option<[Rect; 2]>,
    /// Appearance, Modern: the Theme name and its Dark, Light and System choices.
    pub theme: Option<(Rect, [Rect; 3])>,
    /// Appearance, Modern: the Frosted glass row.
    pub frosted: Option<Rect>,
    /// Appearance, Modern: the Glass quality pick-list row, right under Frosted glass when on.
    pub glass_quality: Option<Rect>,
    /// Appearance, Modern: the Reduce motion row, right under Frosted glass / Glass quality.
    pub reduce: Option<Rect>,
}

/// The wide Settings page: its columns and every section's card.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsWide {
    pub cols: usize,
    pub col_w: f32,
    pub boxes: Vec<SecBox>,
    pub total_h: f32,
}

/// What the end of a settings row shows.
/// The secure address lookup choices, as Settings shows them.
pub fn secure_dns_mode_label(mode: u8) -> &'static str {
    match mode {
        0 => "Off",
        2 => "Always",
        _ => "On failure",
    }
}

pub fn secure_dns_provider_label(provider: u8) -> &'static str {
    match provider {
        1 => "Google",
        2 => "Quad9",
        _ => "Cloudflare",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetRowKind {
    /// A value, and a chevron.
    Value(String),
    Toggle(bool),
    /// A small button (an empty word is a plain chevron).
    Action(&'static str),
    /// Words only: nothing to tap, so no chevron and no hover.
    Info,
    /// A heading over the rows that follow (a group's name): no card, no row.
    Heading,
}

/// The most grey lines a Settings note may use before it is cut with an ellipsis.
pub const NOTE_MAX_LINES: usize = 3;
/// The most lines a row's name may use before an ellipsis.
pub const NAME_MAX_LINES: usize = 2;

/// A Modern settings row is 60 dp high, Classic's 68.
const MODERN_ROW_DP: f32 = 60.0;
const CLASSIC_ROW_DP: f32 = 68.0;
/// A second line of a Classic row's name.
pub const CLASSIC_NAME_LINE_DP: f32 = 20.0;

/// Where Reader's "Qualcomm AI chip" row is on a phone.
pub const QUALCOMM_ROW: usize = 5;

impl AppState {
    /// How wide `text` is at `em_dp`, capped at `cap_dp`: what the drawing side measured, or
    /// (before any drawing) a guess a little wide on purpose, so a note never runs under an end
    /// part. Core has no fonts; the drawing side measures every end word before it lays rows
    /// out, so layout, drawing and the tests all read the same numbers.
    fn end_est_px(&self, text: &str, em_dp: f32, cap_dp: f32) -> f32 {
        match self.end_w_measured(text, em_dp) {
            Some(px) => px.min(cap_dp * self.density),
            None => (text.chars().count() as f32 * em_dp * 0.7).min(cap_dp) * self.density,
        }
    }

    /// The word at a row's right end that takes room beside the note (a value, or a button's
    /// word), with its text size and its widest room, both in dp.
    pub fn settings_end_word<'a>(&self, kind: &'a SetRowKind) -> Option<(&'a str, f32, f32)> {
        match kind {
            SetRowKind::Value(v) => Some((v.as_str(), if self.modern() { 17.0 } else { 13.0 }, 132.0)),
            SetRowKind::Action(a) if !a.is_empty() => Some((*a, if self.modern() { 15.0 } else { 13.0 }, 84.0)),
            _ => None,
        }
    }

    /// How wide the grey note (and the name) of a row may run in the frame `fx`, `fw` wide
    /// (pixels): it stops before the switch, value or button on the right.
    pub fn settings_note_room_px(&self, kind: &SetRowKind, fx: f32, fw: f32) -> f32 {
        let d = self.density;
        if self.modern() {
            let card = self.card_row_rect(Rect::new(fx, 0.0, fw, MODERN_ROW_DP * d));
            let (end, value_w) = match kind {
                SetRowKind::Toggle(_) => (gp::RowEnd::Switch, 0.0),
                SetRowKind::Action(a) if !a.is_empty() => (gp::RowEnd::Button((self.end_est_px(a, 15.0, 84.0) + 32.0 * d).max(gp::ROW_BUTTON_MIN_DP * d)), 0.0),
                SetRowKind::Info | SetRowKind::Heading => (gp::RowEnd::None, 0.0),
                SetRowKind::Action(_) => (gp::RowEnd::Glyph, 0.0),
                SetRowKind::Value(v) => (gp::RowEnd::Glyph, self.end_est_px(v, 17.0, 132.0)),
            };
            let g = gp::row_grid(card, gp::RowLead::None, end, d);
            return if value_w > 0.0 { (g.text_w - value_w - 14.0 * d).max(8.0) } else { g.text_w };
        }
        match kind {
            SetRowKind::Action(a) if !a.is_empty() => (fw - self.end_est_px(a, 13.0, 84.0) - 32.0 * d - 18.0 * d - 10.0 * d).max(40.0 * d),
            SetRowKind::Value(v) => (fw - 80.0 * d).min(fw - self.end_est_px(v, 13.0, 132.0) - 44.0 * d).max(40.0 * d),
            SetRowKind::Info | SetRowKind::Heading => (fw - 36.0 * d).max(40.0 * d),
            SetRowKind::Toggle(_) => (fw - 90.0 * d).max(40.0 * d),
            _ => (fw - 80.0 * d).max(40.0 * d),
        }
    }

    /// How wide a row's name may run (pixels): Modern gives it the note's room; Classic draws it
    /// a little wider (it stops before a long value or the switch).
    pub fn settings_name_room_px(&self, kind: &SetRowKind, fx: f32, fw: f32) -> f32 {
        if self.modern() {
            return self.settings_note_room_px(kind, fx, fw);
        }
        let d = self.density;
        let value_w = match kind {
            SetRowKind::Value(v) => self.end_est_px(v, 13.0, 132.0),
            _ => 0.0,
        };
        (fw - 110.0 * d).min(fw - value_w - 50.0 * d).max(40.0 * d)
    }

    /// How many lines (1 or 2) a row's name needs in `room_px`.
    pub fn settings_name_lines(&self, name: &str, room_px: f32) -> usize {
        if let Some(n) = self.name_measured(name, room_px) {
            return n.clamp(1, NAME_MAX_LINES);
        }
        // Until the drawing side has measured it (it does, before any layout it draws from), a
        // name is taken to fit: a guess from the letters would wrap short names beside a value.
        let _ = room_px;
        1
    }

    /// How many lines (1 to [NOTE_MAX_LINES]) a note needs in `room_px`: the drawing side's
    /// measurement if it has made one, else a guess.
    pub fn settings_note_lines(&self, note: &str, room_px: f32) -> usize {
        if note.is_empty() {
            return 0;
        }
        if let Some(n) = self.note_measured(note, room_px) {
            return n.clamp(1, NOTE_MAX_LINES);
        }
        let em_dp = self.desc_em_px() / self.density;
        let w = note.chars().count() as f32 * em_dp * 0.46;
        ((w / (room_px / self.density).max(1.0)).ceil() as usize).clamp(1, NOTE_MAX_LINES)
    }

    /// A settings row's height (pixels) with `lines` lines of note: 60 dp with one in Modern,
    /// 68 in Classic, each further line adding its own height.
    pub fn settings_row_h_px(&self, lines: usize) -> f32 {
        let dp = if self.modern() {
            gp::row_min_dp(lines)
        } else {
            ui_parts::row_height_dp(CLASSIC_ROW_DP, lines, ui_more::DESC_LINE_DP)
        };
        dp * self.density
    }

    /// A settings row's height (pixels) with `name_lines` lines of name and `lines` of note.
    /// Each name line past the first adds its own height (Classic's name is a little taller).
    pub fn settings_row_h2_px(&self, name_lines: usize, lines: usize) -> f32 {
        let extra = name_lines.max(1) - 1;
        let dp = if self.modern() {
            let base = gp::row_min_dp(lines);
            let note = if lines == 0 { 0.0 } else { 1.0 + lines as f32 * gp::ROW_DESC_LINE_DP };
            if extra == 0 { base } else { base.max(2.0 * gp::ROW_PAD_Y_DP + name_lines as f32 * gp::ROW_NAME_LINE_DP + note) }
        } else {
            ui_parts::row_height_dp(CLASSIC_ROW_DP, lines, ui_more::DESC_LINE_DP) + extra as f32 * CLASSIC_NAME_LINE_DP
        };
        dp * self.density
    }

    /// A row's height (pixels): by its lines, but a row with a button and no more than a line of each
    /// stays 56 high, its 36 dp button (10 dp clear over and under) being its tallest part.
    pub fn settings_row_h_for(&self, kind: &SetRowKind, name_lines: usize, lines: usize) -> f32 {
        if self.modern() && name_lines <= 1 && lines <= 1 && matches!(kind, SetRowKind::Action(a) if !a.is_empty()) {
            // The button is 36 dp with 13 dp clear over and under, so the first one in a card stands clear of its rounded corner.
            return (gp::SEG_H_DP + 2.0 * gp::BUTTON_ROW_CLEAR_DP) * self.density;
        }
        self.settings_row_h2_px(name_lines, lines)
    }

    /// The room a heading takes over its group: its label and the gap to the card, and above it
    /// the gap to the group before (none for the first).
    pub fn settings_heading_h_px(&self, after_rows: bool) -> f32 {
        let d = self.density;
        if self.modern() {
            (if after_rows { gp::LABEL_TOP_DP } else { 0.0 } + gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d
        } else {
            (if after_rows { 24.0 } else { 8.0 } + 32.0) * d
        }
    }

    /// Each row's `(top from the first row's top, height, note lines)`, for rows in the frame
    /// `fx`, `fw` wide. Drawing, taps, hover and the scroll length all read this.
    pub fn settings_row_layout(&self, rows: &[(String, String, SetRowKind)], fx: f32, fw: f32) -> Vec<(f32, f32, usize)> {
        let mut y = 0.0;
        rows.iter()
            .map(|(title, note, kind)| {
                if *kind == SetRowKind::Heading {
                    // A heading takes the room of its label (and the gap above it, unless it is first).
                    let h = self.settings_heading_h_px(y > 0.0);
                    let out = (y, h, 0);
                    y += h;
                    return out;
                }
                let lines = self.settings_note_lines(note, self.settings_note_room_px(kind, fx, fw));
                let name_lines = self.settings_name_lines(title, self.settings_name_room_px(kind, fx, fw));
                let h = self.settings_row_h_for(kind, name_lines, lines);
                let out = (y, h, lines);
                y += h;
                out
            })
            .collect()
    }

    /// The layout of a section's own page (the phone and the narrow window).
    pub fn settings_sub_layout(&self, sec: SettingsSection) -> Vec<(f32, f32, usize)> {
        self.settings_row_layout(&self.settings_rows(sec), 0.0, self.width)
    }

    /// The row of a section's own page at `rel_y` pixels below its first row's top.
    pub fn settings_row_at(&self, sec: SettingsSection, rel_y: f32) -> Option<usize> {
        if rel_y < 0.0 {
            return None;
        }
        self.settings_sub_layout(sec).iter().position(|&(top, h, _)| rel_y >= top && rel_y < top + h)
    }

    /// True when the row does something when it is tapped: not About's first rows, which only
    /// say what the app is, not headings or info banners, and not the Qualcomm row where the chip cannot be used.
    pub fn settings_row_acts(&self, sec: SettingsSection, idx: usize) -> bool {
        let idx = self.listed_row_to_real(sec, idx);
        match sec {
            SettingsSection::About => match idx {
                0..=2 => false,
                5 => !matches!(self.app_update, crate::app_update::AppUpdateState::Checking { .. } | crate::app_update::AppUpdateState::Installing(_)),
                _ => true,
            },
            SettingsSection::DiySync => !matches!(
                idx,
                crate::ui::ui_sync::SYNC_HEAD_SETUP_ROW
                    | crate::ui::ui_sync::SYNC_STATUS_ROW
                    | crate::ui::ui_sync::SYNC_HEAD_SYNC_ROW
                    | crate::ui::ui_sync::SYNC_HEAD_CACHE_ROW
                    | crate::ui::ui_sync::SYNC_HEAD_LAN_ROW
                    | crate::ui::ui_sync::SYNC_HEAD_HOST_ROW
            ),
            SettingsSection::Extension => self.ext_settings_row_acts(idx),
            SettingsSection::Reader if !self.desktop && !self.platform_lacks.contains(&crate::ui::Lacks::QualcommChip) && idx == QUALCOMM_ROW => !self.qualcomm_row().1.is_empty(),
            _ => true,
        }
    }

    /// True when a settings row should render visually dimmed (while still receiving taps so it can
    /// explain why it is disabled).
    pub fn listed_row_disabled(&self, sec: SettingsSection, idx: usize) -> bool {
        let real = self.listed_row_to_real(sec, idx);
        match sec {
            SettingsSection::DiySync => self.sync_row_disabled(real),
            _ => false,
        }
    }

    /// Reader's "Qualcomm AI chip" row: the words and the button. The button (which leads to
    /// the Add-ons page) is there only when that page lists the add-on on this device; where
    /// the chip cannot be used the row says so and has no button.
    pub fn qualcomm_row(&self) -> (String, &'static str) {
        if self.npu_installing {
            (self.npu_status_text.clone(), "Downloading")
        } else if self.npu_ready {
            (self.npu_status_text.clone(), "Ready")
        } else if self.addon_usable(Addon::QualcommAi) {
            (self.npu_status_text.clone(), "Add-ons")
        } else {
            ("Not available on this phone's chip".to_string(), "")
        }
    }

    /// The rows (by their place in the full page) the platform leaves out: what it cannot do.
    pub fn hidden_settings_rows(&self, sec: SettingsSection) -> Vec<usize> {
        use crate::ui::Lacks;
        match sec {
            SettingsSection::DataStorage if self.platform_lacks.contains(&Lacks::BackgroundBackup) => {
                vec![DataRow::AutoBackup.index(), DataRow::BackupFolder.index(), DataRow::BackupKeep.index()]
            }
            SettingsSection::Library => {
                let mut gone = Vec::new();
                // Check for updates automatically, Wi-Fi only, charging only.
                if self.platform_lacks.contains(&Lacks::AutoUpdate) {
                    gone.extend([7, 8, 9]);
                }
                // Secure address lookup and its service.
                if self.platform_lacks.contains(&Lacks::SecureDns) {
                    gone.extend([10, 11]);
                }
                // Live updates (Android 16+ promoted ongoing notifications).
                if !self.live_updates_supported {
                    gone.push(12);
                }
                gone
            }
            SettingsSection::Reader => {
                let mut gone = Vec::new();
                // The two-pages row (1) is only for a screen that unfolds.
                if self.platform_lacks.contains(&Lacks::Unfolding) {
                    gone.push(1);
                }
                // Sharpen pages, its model, the chip row and the sharpened downloads.
                if self.platform_lacks.contains(&Lacks::PageSharpening) {
                    gone.extend([3, 4, QUALCOMM_ROW, 7]);
                } else if !self.settings.npu_upscale {
                    // Model and processor choices only matter while sharpening is enabled.
                    gone.extend([4, 5]);
                }
                gone
            }
            SettingsSection::Player => {
                let mut gone = Vec::new();
                if self.platform_lacks.contains(&Lacks::VideoUpscaling) {
                    gone.push(4);
                }
                if self.platform_lacks.contains(&Lacks::SmoothMotion) {
                    gone.push(5);
                }
                gone
            }
            SettingsSection::Browse => {
                if !self.settings.third_party_airing { vec![7] } else { Vec::new() }
            }
            SettingsSection::About if cfg!(feature = "appstore") => vec![5, 6],
            _ => Vec::new(),
        }
    }

    /// For host tests: taps the settings row listed at `idx` of `sec`, and where that opens a list
    /// of values picks each of them in turn. Gives every command the taps asked the host for.
    pub fn settings_row_commands(&mut self, sec: SettingsSection, idx: usize, db: &MangaDb) -> Vec<crate::ui::AppCmd> {
        self.settings_row_tap(sec, idx, db);
        let mut out = self.take_cmds();
        if let Some((choice, _)) = self.choice_menu.take() {
            for i in 0..self.choice_options(choice).0.len() {
                self.apply_choice(choice, i, db);
                out.extend(self.take_cmds());
            }
        }
        out
    }

    /// The place in the full page of the row listed at `idx` (the same when nothing is left out).
    pub fn listed_row_to_real(&self, sec: SettingsSection, idx: usize) -> usize {
        let hidden = self.hidden_settings_rows(sec);
        if hidden.is_empty() {
            return idx;
        }
        (0..).filter(|i| !hidden.contains(i)).nth(idx).unwrap_or(usize::MAX)
    }

    /// Where the row at `real` (its place in the full page) is listed: the row count minus the
    /// left-out rows before it (the same when nothing is left out).
    pub fn real_row_to_listed(&self, sec: SettingsSection, real: usize) -> usize {
        real - self.hidden_settings_rows(sec).iter().filter(|h| **h < real).count()
    }

    /// The rows of a settings page, in order: the name, the grey line under it, and the end.
    /// Drawing, hover and clicks all read this one list.
    pub fn settings_rows(&self, sec: SettingsSection) -> Vec<(String, String, SetRowKind)> {
        if sec == SettingsSection::DiySync {
            return self.sync_rows();
        }
        let translation = match sec {
            SettingsSection::AiService => self.ai_service_rows(),
            SettingsSection::LanTransfer => self.lan_transfer_rows(),
            _ => self.translation_rows(),
        };
        let rows: Vec<(&str, String, SetRowKind)> = match sec {
            SettingsSection::Translation | SettingsSection::AiService | SettingsSection::LanTransfer => translation
                .iter()
                .map(|(t, s, end)| {
                    let k = match end {
                        RowEnd::Toggle(on) => SetRowKind::Toggle(*on),
                        RowEnd::Value(v) => SetRowKind::Value(v.clone()),
                        RowEnd::Action(a) => SetRowKind::Action(a),
                    };
                    (t.as_str(), s.clone(), k)
                })
                .collect(),
            SettingsSection::DiySync => unreachable!(),
            SettingsSection::Appearance => {
                let mut rows = vec![
                    ("Library display mode", String::new(), SetRowKind::Value(self.tr(self.settings.library_display.label()).into())),
                    ("Grid columns", String::new(), SetRowKind::Value(format!("{}x", self.settings.library_columns))),
                    if self.settings.media_kind == MediaKind::Anime {
                        ("Show unwatched count badges", String::new(), SetRowKind::Toggle(self.settings.show_unread_badges))
                    } else {
                        ("Show unread count badges", String::new(), SetRowKind::Toggle(self.settings.show_unread_badges))
                    },
                    (
                        "Interface size",
                        String::new(),
                        SetRowKind::Value(self.tr(ui_scale_label(self.settings.ui_scale)).into()),
                    ),
                    ("App language", String::new(), SetRowKind::Value(self.language_label().into())),
                ];
                if self.desktop {
                    rows.remove(1);
                    rows.push((BIG_ROW_NAME, BIG_ROW_NOTE.into(), SetRowKind::Toggle(self.big.on)));
                }
                // Big-screen mode has its own sizes: the size choice is not offered in it.
                if self.big_on() {
                    rows.retain(|r| r.0 != "Interface size");
                }
                rows
            }
            SettingsSection::Library => {
                let mut rows = vec![
                ("Categories", format!("{} custom categories", self.categories.len()), SetRowKind::Action("")),
                ("Default sort", String::new(), SetRowKind::Value(self.tr(self.settings.library_sort.label()).into())),
                ("Sort direction", String::new(), SetRowKind::Value(if self.settings.library_sort_asc { self.tr("Ascending") } else { self.tr("Descending") }.into())),
                ("Show category tabs", String::new(), SetRowKind::Toggle(self.settings.show_category_tabs)),
                ("Update: skip completed titles", String::new(), SetRowKind::Toggle(self.settings.update_skip_completed)),
                ("Update: skip titles not started", String::new(), SetRowKind::Toggle(self.settings.update_skip_not_started)),
                ("Update: skip titles with unread", String::new(), SetRowKind::Toggle(self.settings.update_skip_unread)),
                (
                    "Check for updates automatically",
                    String::new(),
                    SetRowKind::Value(self.tr(auto_update_label(self.settings.auto_update_hours)).into()),
                ),
                ("Automatic updates: Wi-Fi only", String::new(), SetRowKind::Toggle(self.settings.auto_update_wifi_only)),
                ("Automatic updates: charging only", String::new(), SetRowKind::Toggle(self.settings.auto_update_charging)),
                (
                    "Secure address lookup",
                    String::new(),
                    SetRowKind::Value(self.tr(secure_dns_mode_label(self.settings.secure_dns_mode)).into()),
                ),
                ("Secure lookup service", String::new(), SetRowKind::Value(secure_dns_provider_label(self.settings.secure_dns_provider).into())),
                (
                    "Live updates",
                    self.tr("Show update progress in the status bar and Live Alerts").into(),
                    SetRowKind::Value(self.tr(if self.live_updates_enabled { "On" } else { "Off" }).into()),
                ),
                ];
                if self.desktop {
                    rows.truncate(8);
                }
                rows
            }
            SettingsSection::Reader => vec![
                ("Default reading mode", String::new(), SetRowKind::Value(self.tr(self.settings.default_reader_mode.label()).into())),
                if self.desktop {
                    ("Two pages side by side", String::new(), SetRowKind::Toggle(self.settings.auto_dual_page))
                } else {
                    ("Two pages when unfolded", String::new(), SetRowKind::Toggle(self.settings.auto_dual_page))
                },
                ("Keep screen on", String::new(), SetRowKind::Toggle(self.settings.keep_screen_on)),
                ("Sharpen pages", String::new(), SetRowKind::Toggle(self.settings.npu_upscale)),
                (
                    "Sharpening model",
                    self.feature_note(Feature::RtxPages).filter(|_| self.sharpen_with_rtx()).unwrap_or_default(),
                    SetRowKind::Value(self.page_upscaler_name().into()),
                ),
                if self.desktop || self.platform_lacks.contains(&crate::ui::Lacks::QualcommChip) {
                    {
                        let (short, long) = self.sharpen_where();
                        ("Where sharpening runs", long, SetRowKind::Value(short))
                    }
                } else {
                {
                    let (note, end) = self.qualcomm_row();
                    ("Qualcomm AI chip (optional)", note, if end.is_empty() { SetRowKind::Info } else { SetRowKind::Action(end) })
                }
                },
                (
                    "Detect webtoons automatically",
                    String::new(),
                    SetRowKind::Toggle(self.settings.auto_webtoon),
                ),
                (
                    "Sharpen downloaded chapters",
                    String::new(),
                    SetRowKind::Toggle(self.settings.download_sharpen),
                ),
            ],
            SettingsSection::Player => {
                let mut rows = vec![
                (
                    "Preferred quality",
                    String::new(),
                    SetRowKind::Value(if self.settings.player_quality.is_empty() { self.tr("Best").into() } else { self.settings.player_quality.clone() }),
                ),
                if self.desktop {
                    ("Arrow-key skip", String::new(), SetRowKind::Value(format!("{} s", self.settings.player_skip_s)))
                } else {
                    ("Double-tap skip", String::new(), SetRowKind::Value(format!("{} s", self.settings.player_skip_s)))
                },
                ("Mark watched at", String::new(), SetRowKind::Value(format!("{} %", self.settings.player_watched_pct))),
                ("Subtitles by default", String::new(), SetRowKind::Toggle(self.settings.player_subs_on)),
                (
                    "Video upscaler",
                    self.feature_note(Feature::RtxUpscaler).filter(|_| self.desktop && self.settings.player_upscaler == "rtx").unwrap_or_default(),
                    SetRowKind::Value(crate::model::player_upscaler_name(&self.settings.player_upscaler).into()),
                ),
                (
                    "Smooth motion",
                    String::new(),
                    SetRowKind::Value(match self.settings.player_smooth {
                        0 => self.tr("Off").into(),
                        n => format!("{n}x"),
                    }),
                ),
                ];
                if self.player_method_row().is_some() {
                    let (names, at) = self.choice_options(Choice::PlayerSmoothMethod);
                    rows.push((
                        "Smooth motion method",
                        self.feature_note(Feature::RtxFrames).filter(|_| self.settings.player_smooth_method == crate::model::SmoothMethod::Rtx).unwrap_or_default(),
                        SetRowKind::Value(names.get(at).cloned().unwrap_or_default()),
                    ));
                }
                if self.player_gives_way_row().is_some() {
                    let (names, at) = self.choice_options(Choice::PlayerGivesWay);
                    rows.push((
                        "When the card can't keep up",
                        String::new(),
                        SetRowKind::Value(names.get(at).cloned().unwrap_or_default()),
                    ));
                }
                if self.desktop && self.rtx_hdr {
                    rows.push(("NVIDIA RTX HDR", self.rtx_hdr_note(), SetRowKind::Toggle(self.settings.player_rtx_hdr)));
                }
                if self.player_one_hand_row().is_some() {
                    rows.push((
                        "One-hand controls",
                        String::new(),
                        SetRowKind::Value(self.tr(self.settings.player_one_hand.label()).into()),
                    ));
                }
                rows.push((
                    "Autoplay next episode",
                    String::new(),
                    SetRowKind::Toggle(self.settings.player_autoplay_next),
                ));
                rows
            }
            SettingsSection::Browse => vec![
                ("Extension repositories", format!("{} repos", self.repos.len()), SetRowKind::Action("")),
                ("Show 18+ / NSFW sources", String::new(), SetRowKind::Toggle(self.settings.show_nsfw_sources)),
                ("Languages", String::new(), SetRowKind::Value(self.lang_label())),
                ("Reload extensions", format!("{} sources loaded", self.sources.len()), SetRowKind::Action("Reload")),
                ("Title metadata & related", String::new(), SetRowKind::Toggle(self.settings.third_party_metadata)),
                ("Anime airing schedule", String::new(), SetRowKind::Toggle(self.settings.third_party_airing)),
                ("Discovery charts", String::new(), SetRowKind::Toggle(self.settings.third_party_discovery)),
                (
                    "Airing alerts",
                    self.tr("Show a live countdown before library anime air").into(),
                    SetRowKind::Value(self.tr(airing_alert_label(self.settings.airing_alert_mins)).into()),
                ),
            ],
            // One row per DataRow, in its order: the taps read the same liself.
            SettingsSection::DataStorage => DataRow::ALL
                .iter()
                .map(|row| match row {
                    DataRow::CreateBackup => ("Create backup", String::new(), SetRowKind::Action("Save")),
                    DataRow::PrivateBackup => ("Create private backup", String::new(), SetRowKind::Action("Save")),
                    DataRow::RestoreBackup => ("Restore backup", String::new(), SetRowKind::Action("Restore")),
                    DataRow::AutoBackup => ("Automatic backups", String::new(), SetRowKind::Value(self.tr(auto_backup_label(self.settings.auto_backup_hours)).into())),
                    DataRow::BackupFolder => ("Backup folder", backup_folder_label(&self.settings.auto_backup_folder), SetRowKind::Action("Choose")),
                    DataRow::BackupKeep => ("Backups to keep", String::new(), SetRowKind::Value(self.settings.auto_backup_keep.to_string())),
                    DataRow::LocalFolder => (
                        "Local manga folder",
                        if !self.local_dir_label.is_empty() {
                            self.local_dir_label.clone()
                        } else if self.settings.local_dir.starts_with("content://") {
                            ui_auto_backup::backup_folder_label(&self.settings.local_dir)
                        } else {
                            self.settings.local_dir.clone()
                        },
                        SetRowKind::Action("Choose"),
                    ),
                    DataRow::ClearCovers => (
                        "Clear cover cache",
                        if self.cache_pool_used_bytes > 0 {
                            format!(
                                "{} used (pages & browse covers)",
                                crate::disk_cache::format_bytes(self.cache_pool_used_bytes)
                            )
                        } else {
                            String::new()
                        },
                        SetRowKind::Action("Clear"),
                    ),
                    DataRow::CacheLimit => (
                        "Cache size limit",
                        if self.cache_pool_used_bytes > 0 {
                            format!("{} currently cached", crate::disk_cache::format_bytes(self.cache_pool_used_bytes))
                        } else {
                            self.tr("Pages and browse covers (library covers stay pinned)").into()
                        },
                        SetRowKind::Value(self.tr(cache_pool_label(self.settings.cache_pool_mb)).into()),
                    ),
                    DataRow::CacheTtl => (
                        "Cache expiry (unused)",
                        self.tr("Resets automatically each time an entry is used").into(),
                        SetRowKind::Value(self.tr(cache_ttl_label(self.settings.cache_ttl_days)).into()),
                    ),
                    DataRow::ClearHistory => ("Clear all history", String::new(), SetRowKind::Action("Clear")),
                    DataRow::ClearDownloads => ("Clear downloaded chapters", format!("{} downloaded", titles_label(self.downloaded_manga_ids.len())), SetRowKind::Action("Clear")),
                    DataRow::ClearPrivate => (
                        "Clear private library",
                        titles_label(self.private_count),
                        SetRowKind::Action("Clear"),
                    ),
                    DataRow::DiySync => ("Sync & cache", self.diy_sync_summary(), SetRowKind::Action("")),
                    DataRow::LanTransfer => ("Nearby & Wi-Fi transfer", self.lan_transfer_summary(), SetRowKind::Action("")),
                })
                .collect(),
            SettingsSection::Torrentio => self.torrentio_rows(),
            SettingsSection::Extension => return self.ext_settings_rows(),
            SettingsSection::Tracking => return self.tracking_rows(),
            SettingsSection::About => vec![
                ("Holo Manga", app_version_display(), SetRowKind::Info),
                ("Renderer", self.renderer_words(), SetRowKind::Info),
                ("Library stats", format!("{} · {}", titles_label(self.library.len() + self.other_side_count), if self.sources.len() == 1 { "1 source".to_string() } else { format!("{} sources", self.sources.len()) }), SetRowKind::Info),
                ("Open-source licenses", String::new(), SetRowKind::Action("View")),
                ("Run setup again", String::new(), SetRowKind::Action("Start")),
                #[cfg(not(feature = "appstore"))]
                self.app_update_about_row(),
                #[cfg(feature = "appstore")]
                ("", String::new(), SetRowKind::Info),
                #[cfg(not(feature = "appstore"))]
                ("Include pre-releases", "Preview and test builds".into(), SetRowKind::Toggle(self.settings.app_update_prerelease)),
                #[cfg(feature = "appstore")]
                ("", String::new(), SetRowKind::Info),
                ("Privacy policy", String::new(), SetRowKind::Action("View")),
            ],
        };

        let hidden = self.hidden_settings_rows(sec);
        rows.into_iter().enumerate().filter(|(i, _)| !hidden.contains(i)).map(|(_, (t, s, k))| {
            let end = match k {
                SetRowKind::Action(a) => SetRowKind::Action(self.tr(a)),
                other => other,
            };
            (self.tr(t).to_string(), s, end)
        }).collect()
    }

    /// True while the action triggered by visible row `visible_idx` of `sec` is actively loading,
    /// so its button / trailing indicator renders an inline spinning animation.
    pub fn settings_row_loading(&self, sec: SettingsSection, visible_idx: usize) -> bool {
        use crate::app_update::AppUpdateState;
        use crate::ui::ui_ble::BleModalMode;
        use crate::ui::ui_sync::{
            LAN_BLE_RECV_ROW, LAN_BLE_SEND_ROW, LAN_EXPORT_CODE_ROW, LAN_EXPORT_QR_ROW,
            SYNC_CHECK_ROW, SYNC_NOW_ROW, SYNC_RESTORE_ROW,
        };
        let hidden = self.hidden_settings_rows(sec);
        let raw_idx = (0..32usize).filter(|i| !hidden.contains(i)).nth(visible_idx);
        let Some(raw) = raw_idx else { return false };
        match sec {
            SettingsSection::About => {
                raw == 5
                    && matches!(
                        self.app_update,
                        AppUpdateState::Checking { .. }
                            | AppUpdateState::Downloading { .. }
                            | AppUpdateState::Installing(_)
                    )
            }
            SettingsSection::Browse => raw == 3 && self.any_repo_loading(),
            SettingsSection::DataStorage => match DataRow::ALL.get(raw) {
                Some(DataRow::DiySync) => self.sync_busy || self.sync_checking,
                Some(DataRow::LanTransfer) => self.lan_sending || self.ble_nearby.is_some(),
                _ => false,
            },
            SettingsSection::DiySync => match raw {
                SYNC_CHECK_ROW => self.sync_checking,
                SYNC_NOW_ROW | SYNC_RESTORE_ROW => self.sync_busy,
                crate::ui::ui_sync::SYNC_HOST_ENABLE_ROW => self.desktop_server.starting,
                _ => false,
            },
            SettingsSection::LanTransfer => match raw {
                LAN_BLE_SEND_ROW => self.ble_nearby.as_ref().is_some_and(|b| b.mode == BleModalMode::Send),
                LAN_BLE_RECV_ROW => self.ble_nearby.as_ref().is_some_and(|b| b.mode == BleModalMode::Receive),
                LAN_EXPORT_QR_ROW | LAN_EXPORT_CODE_ROW => self.lan_sending,
                _ => false,
            },
            SettingsSection::Translation => raw == 0 && self.translate_pack_busy,
            SettingsSection::AiService => raw == 5 && self.translate_checking,
            _ => false,
        }
    }

    /// True when Settings is one page of every section: a computer's window wide enough for the
    /// side panel. (The window under 900 dp keeps the list of sections that open.)
    /// What About says is drawing the page: OpenGL ES on a phone, the computer's own graphics system.
    pub fn renderer_words(&self) -> String {
        // A platform that draws with something else says what (iPhone: Metal); Android's is OpenGL ES.
        if !self.graphics_name.is_empty() {
            self.graphics_name.clone()
        } else if !self.desktop {
            "OpenGL ES 3.0".into()
        } else {
            "Not known".into()
        }
    }

    pub fn settings_wide(&self) -> bool {
        self.screen == Screen::Settings && self.settings_one_page() && !self.more_two_layout()
    }

    /// A computer's window with the side panel in the Modern look, whatever page is showing
    /// (Classic keeps Settings as a list of sections).
    pub(crate) fn settings_one_page(&self) -> bool {
        self.desktop && self.modern() && self.window_width > 0.0 && self.window_width / self.density.max(0.01) >= 900.0
    }

    /// How many columns the sections flow into: as many as fit, each at least 400 dp.
    pub fn settings_columns(&self) -> (usize, f32) {
        let d = self.density;
        let inset = ui_parts::card_inset_dp(self.modern()) * d;
        let inner = (self.content_width() - 2.0 * inset).max(1.0);
        fl::flow(inner, fl::SETTINGS_COL_MIN_DP * d, fl::GAP_DP * d)
    }

    /// How many rows a section has on its card, without building them.
    fn settings_row_total(&self, sec: SettingsSection) -> usize {
        match sec {
            SettingsSection::Appearance => self.appearance_rows().len(),
            SettingsSection::Library => if self.desktop { 8 } else { 13 - self.hidden_settings_rows(sec).len() },
            SettingsSection::Reader => 8 - self.hidden_settings_rows(sec).len(),
            SettingsSection::Player => self.player_autoplay_row() + 1 - self.hidden_settings_rows(sec).len(),
            SettingsSection::Browse => 8 - self.hidden_settings_rows(sec).len(),
            SettingsSection::DataStorage => DataRow::ALL.len() - self.hidden_settings_rows(sec).len(),
            SettingsSection::Translation => TR_COUNT,
            SettingsSection::AiService => self.ai_service_rows().len(),
            SettingsSection::DiySync => self.sync_rows().len(),
            SettingsSection::LanTransfer => self.lan_transfer_rows().len(),
            SettingsSection::Torrentio => self.torrentio_rows().len(),
            SettingsSection::Extension => self.ext_settings_rows().len(),
            SettingsSection::Tracking => self.tracking_rows().len(),
            SettingsSection::About => 8 - self.hidden_settings_rows(sec).len(),
        }
    }

    /// The Frosted glass, optional Glass quality, and Reduce motion rows of the wide Appearance
    /// card (Modern), laid out with the same wrap layout as every other row.
    pub fn appearance_toggle_rows(&self) -> Vec<(String, String, SetRowKind)> {
        let mut rows = Vec::with_capacity(3);
        if !self.look_rows_shown() {
            return rows;
        }
        if self.frosted_row_shown() {
            rows.push((self.tr("Frosted glass").to_string(), String::new(), SetRowKind::Toggle(self.settings.frosted_glass)));
        }
        if self.glass_quality_row_shown() {
            rows.push((self.tr("Glass quality").to_string(), String::new(), SetRowKind::Value(self.glass_quality_value_label())));
        }
        rows.push((self.tr("Reduce motion").to_string(), String::new(), SetRowKind::Toggle(self.reduced_motion())));
        rows
    }

    /// The wide page's layout, worked out again only when something it depends on changes.
    pub fn settings_wide_layout(&self) -> std::rc::Rc<SettingsWide> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            self.width.to_bits(),
            self.density.to_bits(),
            self.modern(),
            self.desktop,
            self.big_on(),
            self.content_left().to_bits(),
            self.settings.frosted_glass,
            self.settings.glass_quality,
            self.auto_glass_tier,
        ).hash(&mut h);
        for sec in WIDE_SECTIONS {
            self.settings_row_total(sec).hash(&mut h);
        }
        self.ui_language().hash(&mut h);
        // A new measurement of a note can change a row's height.
        self.measure_gen.get().hash(&mut h);
        let key = h.finish();
        if let Some((k, v)) = &*self.settings_wide_cache.borrow() {
            if *k == key {
                return v.clone();
            }
        }
        let v = std::rc::Rc::new(self.build_settings_wide());
        *self.settings_wide_cache.borrow_mut() = Some((key, v.clone()));
        v
    }

    fn build_settings_wide(&self) -> SettingsWide {
        let d = self.density;
        let modern = self.modern();
        let (cols, col_w) = self.settings_columns();
        let inset = ui_parts::card_inset_dp(modern) * d;
        let gap = fl::GAP_DP * d;
        let row_h = if modern { MODERN_ROW_DP } else { CLASSIC_ROW_DP } * d;
        // Above the card: Modern's label is 18 high and 8 over the card; Classic's 36.
        let label_h = if modern { gp::LABEL_H_DP * d } else { 36.0 * d };
        let above = if modern { (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d } else { label_h };
        let between = if modern { gp::LABEL_TOP_DP * d } else { 12.0 * d };
        let top = if modern { gp::PAGE_TOP_DP * d } else { 0.0 };
        // Modern's Frosted glass and Reduce motion rows: as tall as their notes need, laid out
        // with the same wrap layout as every other row.
        let frame_w = col_w + if modern { 2.0 * gp::SIDE_DP * d } else { 0.0 };
        let toggles = self.settings_row_layout(&self.appearance_toggle_rows(), 0.0, frame_w);
        let toggles_h = toggles.last().map_or(0.0, |&(t, h, _)| t + h);
        // The head of Appearance: the look cards and, in Modern, Theme and Frosted glass.
        let head_h = |sec: SettingsSection| -> f32 {
            if sec != SettingsSection::Appearance || self.big_on() || self.platform_lacks.contains(&Lacks::ModernLook) {
                0.0
            } else if modern && !self.look_rows_shown() {
                (16.0 + gp::LOOK_CARD_H_DP + 16.0) * d
            } else if modern {
                (16.0 + gp::LOOK_CARD_H_DP + 16.0 + gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP + gp::SEG_H_DP + 12.0) * d + toggles_h
            } else {
                176.0 * d
            }
        };
        // Each section's rows, as tall as their notes need in this column's width.
        let layouts: Vec<Vec<(f32, f32, usize)>> = WIDE_SECTIONS.iter().map(|s| self.settings_row_layout(&self.settings_rows(*s), 0.0, frame_w)).collect();
        let _ = row_h;
        let card_hs: Vec<f32> = WIDE_SECTIONS.iter().zip(&layouts).map(|(s, l)| head_h(*s) + l.last().map_or(0.0, |&(t, h, _)| t + h)).collect();
        let heights: Vec<f32> = card_hs.iter().map(|h| above + h).collect();
        let col_of = fl::newspaper(&heights, cols, between);
        let mut ys = vec![top; cols];
        let mut boxes = Vec::with_capacity(WIDE_SECTIONS.len());
        for (i, sec) in WIDE_SECTIONS.iter().enumerate() {
            let c = col_of[i];
            let (frame_x, card_x) = (self.content_left() + fl::col_x(c, col_w, gap), self.content_left() + fl::col_x(c, col_w, gap) + inset);
            let _ = frame_x;
            let y = ys[c];
            let label = Rect::new(card_x, y, col_w, label_h);
            let card = Rect::new(card_x, y + above, col_w, card_hs[i]);
            let head = head_h(*sec);
            let rows: Vec<Rect> = layouts[i].iter().map(|&(t, h, _)| Rect::new(card.x, card.y + head + t, col_w, h)).collect();
            let (mut look, mut theme, mut frosted, mut glass_quality, mut reduce) = (None, None, None, None, None);
            if *sec == SettingsSection::Appearance && !self.big_on() {
                if modern {
                    let w = (col_w - 32.0 * d - 12.0 * d) * 0.5;
                    let ly = card.y + 16.0 * d;
                    look = Some([Rect::new(card.x + 16.0 * d, ly, w, gp::LOOK_CARD_H_DP * d), Rect::new(card.x + 28.0 * d + w, ly, w, gp::LOOK_CARD_H_DP * d)]);
                    let ty = ly + (gp::LOOK_CARD_H_DP + 16.0) * d;
                    let name = Rect::new(card.x + 16.0 * d, ty, col_w - 32.0 * d, gp::LABEL_H_DP * d);
                    let track_y = ty + (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d;
                    if self.look_rows_shown() {
                        theme = Some((name, gp::segmented(card.x + 16.0 * d, track_y, col_w - 32.0 * d, 3, d).taps));
                    }
                    let fy = track_y + (gp::SEG_H_DP + 12.0) * d;
                    let mut at = toggles.iter();
                    if self.frosted_row_shown() {
                        frosted = at.next().map(|t| Rect::new(card.x, fy + t.0, col_w, t.1));
                    }
                    if self.glass_quality_row_shown() {
                        glass_quality = at.next().map(|t| Rect::new(card.x, fy + t.0, col_w, t.1));
                    }
                    reduce = at.next().map(|t| Rect::new(card.x, fy + t.0, col_w, t.1));
                } else {
                    let w = ((col_w - 48.0 * d) * 0.5).min(200.0 * d);
                    let (ly, lh) = (card.y + 12.0 * d, 176.0 * d - 24.0 * d);
                    look = Some([Rect::new(card.x + 16.0 * d, ly, w, lh), Rect::new(card.x + 32.0 * d + w, ly, w, lh)]);
                }
            }
            boxes.push(SecBox { sec: *sec, col: c, label, card, rows, look, theme, frosted, glass_quality, reduce });
            ys[c] = card.y + card.h + between;
        }
        let bottom = ys.iter().fold(0.0_f32, |m, y| m.max(*y - between));
        SettingsWide { cols, col_w, boxes, total_h: bottom }
    }

    /// Where row `idx` of section `sec` is on screen on the wide page (None off it).
    pub(crate) fn settings_wide_row_rect(&self, sec: SettingsSection, idx: usize) -> Option<Rect> {
        if !self.settings_wide() {
            return None;
        }
        let lay = self.settings_wide_layout();
        let r = lay.boxes.iter().find(|b| b.sec == sec)?.rows.get(idx)?;
        Some(Rect::new(r.x, self.header_bottom() - self.scroll_y + r.y, r.w, r.h))
    }

    /// A tap on the wide page at screen (x, y): the look cards, the Theme choices, the Frosted
    /// glass row, or a row of a section.
    pub(crate) fn settings_wide_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let lay = self.settings_wide_layout();
        let ry = y - self.header_bottom() + self.scroll_y;
        let Some(b) = lay.boxes.iter().find(|b| b.card.contains(x, ry)) else { return };
        if let Some([classic, modern]) = b.look {
            if classic.contains(x, ry) {
                self.set_look(Look::Classic, db);
                return;
            }
            if modern.contains(x, ry) {
                self.set_look(Look::Modern, db);
                return;
            }
        }
        if let Some((_, opts)) = &b.theme {
            let modes = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System];
            for (r, m) in opts.iter().zip(modes) {
                if r.contains(x, ry) {
                    self.set_theme_mode(m, db);
                    return;
                }
            }
        }
        if b.frosted.is_some_and(|f| f.contains(x, ry)) {
            self.toggle_frosted_glass(db);
            return;
        }
        if let Some(gq) = b.glass_quality {
            if gq.contains(x, ry) {
                let scr = Rect::new(gq.x, self.header_bottom() - self.scroll_y + gq.y, gq.w, gq.h);
                self.open_choice(Choice::GlassQuality, scr);
                return;
            }
        }
        if b.reduce.is_some_and(|f| f.contains(x, ry)) {
            self.toggle_reduce_motion(db);
            return;
        }
        if let Some(k) = b.rows.iter().position(|r| r.contains(x, ry)) {
            self.settings_row_tap(b.sec, k, db);
        }
    }

    /// Scrolls the wide page to the section a link asked for (once), then forgets it.
    pub fn settings_apply_focus(&mut self) {
        let Some(sec) = self.settings_focus.take() else { return };
        let lay = self.settings_wide_layout();
        if let Some(b) = lay.boxes.iter().find(|b| b.sec == sec) {
            self.scroll_y = (b.label.y - gp::PAGE_TOP_DP * self.density).max(0.0);
        }
    }
}

/// Human-readable app version string shown in `Settings > About` and Classic `More > About`.
/// Non-App-Store builds append `HOLO_BUILD_STAMP` (timestamp + short commit when auto-generated)
/// so preview downloads can be verified at a glance against browser/phone caches.
pub fn app_version_display() -> String {
    if cfg!(feature = "appstore") {
        let v = option_env!("HOLO_VERSION")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").split('-').next().unwrap_or(env!("CARGO_PKG_VERSION")));
        return format!("Version {v}");
    }
    match option_env!("HOLO_BUILD_STAMP").map(str::trim).filter(|s| !s.is_empty()) {
        Some(stamp) => format!("Version {} ({stamp})", env!("CARGO_PKG_VERSION")),
        None => concat!("Version ", env!("CARGO_PKG_VERSION")).into(),
    }
}
