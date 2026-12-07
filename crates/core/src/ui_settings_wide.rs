//! Settings on a wide computer window: every section is one card on the one Settings page,
//! in as many columns as fit, each with its name as a small muted label above it. The rows
//! of a section are the rows of its own page (`settings_rows`), so a click on one does what
//! it does there.

use super::glass_parts as gp;
use super::*;
use ui_flow as fl;

/// The sections of the wide Settings page, in reading order.
pub const WIDE_SECTIONS: [SettingsSection; 8] = [
    SettingsSection::Appearance,
    SettingsSection::Library,
    SettingsSection::Reader,
    SettingsSection::Player,
    SettingsSection::Browse,
    SettingsSection::Translation,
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
    /// Appearance, Modern: the Reduce motion row, right under Frosted glass.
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
                SetRowKind::Action(a) if !a.is_empty() => (gp::RowEnd::Button(self.end_est_px(a, 15.0, 84.0) + 32.0 * d), 0.0),
                SetRowKind::Info => (gp::RowEnd::None, 0.0),
                SetRowKind::Action(_) => (gp::RowEnd::Glyph, 0.0),
                SetRowKind::Value(v) => (gp::RowEnd::Glyph, self.end_est_px(v, 17.0, 132.0)),
            };
            let g = gp::row_grid(card, gp::RowLead::None, end, d);
            return if value_w > 0.0 { (g.text_w - value_w - 14.0 * d).max(8.0) } else { g.text_w };
        }
        match kind {
            SetRowKind::Action(a) if !a.is_empty() => (fw - self.end_est_px(a, 13.0, 84.0) - 32.0 * d - 18.0 * d - 10.0 * d).max(40.0 * d),
            SetRowKind::Value(v) => (fw - 80.0 * d).min(fw - self.end_est_px(v, 13.0, 132.0) - 44.0 * d).max(40.0 * d),
            SetRowKind::Info => (fw - 36.0 * d).max(40.0 * d),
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
            return 1;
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
        let dp = if self.modern() { gp::row_min_dp(lines) } else { ui_parts::row_height_dp(CLASSIC_ROW_DP, lines, ui_more::DESC_LINE_DP) };
        dp * self.density
    }

    /// A settings row's height (pixels) with `name_lines` lines of name and `lines` of note.
    /// Each name line past the first adds its own height (Classic's name is a little taller).
    pub fn settings_row_h2_px(&self, name_lines: usize, lines: usize) -> f32 {
        let extra = name_lines.max(1) - 1;
        let dp = if self.modern() {
            let base = gp::row_min_dp(lines);
            if extra == 0 { base } else { base.max(2.0 * gp::ROW_PAD_Y_DP + name_lines as f32 * gp::ROW_NAME_LINE_DP + 1.0 + lines as f32 * gp::ROW_DESC_LINE_DP) }
        } else {
            ui_parts::row_height_dp(CLASSIC_ROW_DP, lines, ui_more::DESC_LINE_DP) + extra as f32 * CLASSIC_NAME_LINE_DP
        };
        dp * self.density
    }

    /// Each row's `(top from the first row's top, height, note lines)`, for rows in the frame
    /// `fx`, `fw` wide. Drawing, taps, hover and the scroll length all read this.
    pub fn settings_row_layout(&self, rows: &[(String, String, SetRowKind)], fx: f32, fw: f32) -> Vec<(f32, f32, usize)> {
        let mut y = 0.0;
        rows.iter()
            .map(|(title, note, kind)| {
                let lines = self.settings_note_lines(note, self.settings_note_room_px(kind, fx, fw));
                let name_lines = self.settings_name_lines(title, self.settings_name_room_px(kind, fx, fw));
                let h = self.settings_row_h2_px(name_lines, lines);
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
    /// say what the app is, and not the Qualcomm row where the chip cannot be used.
    pub fn settings_row_acts(&self, sec: SettingsSection, idx: usize) -> bool {
        match sec {
            SettingsSection::About => idx >= 3,
            SettingsSection::Reader if !self.desktop && idx == QUALCOMM_ROW => !self.qualcomm_row().1.is_empty(),
            _ => true,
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

    /// The rows of a settings page, in order: the name, the grey line under it, and the end.
    /// Drawing, hover and clicks all read this one list.
    pub fn settings_rows(&self, sec: SettingsSection) -> Vec<(String, String, SetRowKind)> {
        let translation = match sec {
            SettingsSection::AiService => self.ai_service_rows(),
            _ => self.translation_rows(),
        };
        let rows: Vec<(&str, String, SetRowKind)> = match sec {
            SettingsSection::Translation | SettingsSection::AiService => translation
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
            SettingsSection::Appearance => {
                let mut rows = vec![
                    ("Library display mode", self.settings.library_display.label().into(), SetRowKind::Value(self.settings.library_display.label().into())),
                    ("Grid columns", format!("{} columns on a phone; more when unfolded", self.settings.library_columns), SetRowKind::Value(format!("{}x", self.settings.library_columns))),
                    if self.settings.media_kind == MediaKind::Anime {
                        ("Show unwatched count badges", "Unwatched episodes on each cover".into(), SetRowKind::Toggle(self.settings.show_unread_badges))
                    } else {
                        ("Show unread count badges", "Unread chapters on each cover".into(), SetRowKind::Toggle(self.settings.show_unread_badges))
                    },
                    (
                        "Interface size",
                        if self.settings.ui_scale > 0.0 {
                            "Text, buttons and covers all grow or shrink together".into()
                        } else if self.desktop {
                            "Normal size; pick a size to make everything bigger or smaller".into()
                        } else {
                            "Follows your phone's text size".into()
                        },
                        SetRowKind::Value(ui_scale_label(self.settings.ui_scale).into()),
                    ),
                ];
                if self.desktop {
                    rows.remove(1);
                    rows.push((BIG_ROW_NAME, BIG_ROW_NOTE.into(), SetRowKind::Toggle(self.settings.big_screen)));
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
                ("Default sort", "How the library is ordered".into(), SetRowKind::Value(self.settings.library_sort.label().into())),
                ("Sort direction", "Which way it is sorted".into(), SetRowKind::Value(if self.settings.library_sort_asc { "Ascending" } else { "Descending" }.into())),
                ("Show category tabs", "Tab bar at top of Library".into(), SetRowKind::Toggle(self.settings.show_category_tabs)),
                ("Update: skip completed manga", "Skip titles marked Completed".into(), SetRowKind::Toggle(self.settings.update_skip_completed)),
                ("Update: skip manga not started", "Skip titles not yet started".into(), SetRowKind::Toggle(self.settings.update_skip_not_started)),
                ("Update: skip manga with unread", "Skip titles you're behind on".into(), SetRowKind::Toggle(self.settings.update_skip_unread)),
                (
                    "Check for updates automatically",
                    if self.settings.auto_update_hours == 0 {
                        "Checks manga and anime on its own".into()
                    } else if self.desktop {
                        "While the app is open".into()
                    } else {
                        "Runs even with the app closed".into()
                    },
                    SetRowKind::Value(auto_update_label(self.settings.auto_update_hours).into()),
                ),
                ("Automatic updates: Wi-Fi only", "Never uses mobile data".into(), SetRowKind::Toggle(self.settings.auto_update_wifi_only)),
                ("Automatic updates: charging only", "Waits for the charger".into(), SetRowKind::Toggle(self.settings.auto_update_charging)),
                (
                    "Secure address lookup",
                    match self.settings.secure_dns_mode {
                        0 => "Never asks a secure lookup service".into(),
                        2 => "Always asks a secure lookup service".into(),
                        _ => "Asks one only when the normal lookup fails".into(),
                    },
                    SetRowKind::Value(secure_dns_mode_label(self.settings.secure_dns_mode).into()),
                ),
                ("Secure lookup service", "Who answers the secure lookup".into(), SetRowKind::Value(secure_dns_provider_label(self.settings.secure_dns_provider).into())),
                ];
                if self.desktop {
                    rows.truncate(8);
                }
                rows
            }
            SettingsSection::Reader => vec![
                ("Default reading mode", self.settings.default_reader_mode.label().into(), SetRowKind::Value(self.settings.default_reader_mode.label().into())),
                if self.desktop {
                    ("Two pages side by side", "Side by side in a wide window".into(), SetRowKind::Toggle(self.settings.auto_dual_page))
                } else {
                    ("Two pages when unfolded", "Side by side on a wide screen".into(), SetRowKind::Toggle(self.settings.auto_dual_page))
                },
                ("Keep screen on", "Prevent sleep while reading".into(), SetRowKind::Toggle(self.settings.keep_screen_on)),
                ("Sharpen pages", "Clearer pages, a little slower".into(), SetRowKind::Toggle(self.settings.npu_upscale)),
                (
                    "Sharpening model",
                    if let Some(note) = self.feature_note(Feature::RtxPages).filter(|_| self.sharpen_with_rtx()) {
                        note
                    } else if self.sharpen_with_rtx() {
                        "Fastest, on the graphics card".into()
                    } else if self.settings.npu_model_realesrgan {
                        "Sharper ink and text".into()
                    } else {
                        "Light and fast".into()
                    },
                    SetRowKind::Value(self.page_upscaler_name().into()),
                ),
                if self.desktop {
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
                    "Long strips open as webtoons".into(),
                    SetRowKind::Toggle(self.settings.auto_webtoon),
                ),
                (
                    "Sharpen downloaded chapters",
                    "Saved at 2x, uses more space".into(),
                    SetRowKind::Toggle(self.settings.download_sharpen),
                ),
            ],
            SettingsSection::Player => {
                let mut rows = vec![
                (
                    "Preferred quality",
                    "Used when a server has it".into(),
                    SetRowKind::Value(if self.settings.player_quality.is_empty() { "Best".into() } else { self.settings.player_quality.clone() }),
                ),
                if self.desktop {
                    ("Arrow-key skip", "How far the arrow keys jump".into(), SetRowKind::Value(format!("{} s", self.settings.player_skip_s)))
                } else {
                    ("Double-tap skip", "How far a double tap jumps".into(), SetRowKind::Value(format!("{} s", self.settings.player_skip_s)))
                },
                ("Mark watched at", "Watched once you pass this".into(), SetRowKind::Value(format!("{} %", self.settings.player_watched_pct))),
                ("Subtitles by default", "On when a video has them".into(), SetRowKind::Toggle(self.settings.player_subs_on)),
                (
                    "Video upscaler",
                    if let Some(note) = self.feature_note(Feature::RtxUpscaler).filter(|_| self.desktop && self.settings.player_upscaler == "rtx") {
                        note
                    } else if self.desktop && self.rtx_video {
                        "Sharpens and enlarges low-resolution video. NVIDIA RTX uses the card's AI upscaler".into()
                    } else if self.desktop {
                        "Sharpens and enlarges low-resolution video on the graphics card".into()
                    } else {
                        "Sharper video, uses battery".into()
                    },
                    SetRowKind::Value(crate::model::player_upscaler_name(&self.settings.player_upscaler).into()),
                ),
                (
                    "Smooth motion",
                    if self.rtx_frames && self.settings.player_upscaler == "rtx" && self.feature_blocked(Feature::RtxUpscaler).is_none() {
                        "NVIDIA RTX makes the frames between: 24 a second become 48 at 2x, 120 at 5x".into()
                    } else {
                        "Makes motion smoother".into()
                    },
                    SetRowKind::Value(match self.settings.player_smooth {
                        0 => "Off".into(),
                        n => format!("{n}x"),
                    }),
                ),
                ];
                if self.player_method_row().is_some() {
                    let (names, at) = self.choice_options(Choice::PlayerSmoothMethod);
                    rows.push((
                        "Smooth motion method",
                        match self.feature_note(Feature::RtxFrames).filter(|_| self.settings.player_smooth_method == crate::model::SmoothMethod::Rtx) {
                            Some(note) => note,
                            None => "Automatic uses NVIDIA RTX frames when RTX upscaling or RTX HDR is on".into(),
                        },
                        SetRowKind::Value(names.get(at).cloned().unwrap_or_default()),
                    ));
                }
                if self.player_gives_way_row().is_some() {
                    let (names, at) = self.choice_options(Choice::PlayerGivesWay);
                    rows.push((
                        "When the card can't keep up",
                        "What gives way when the graphics card runs out of time".into(),
                        SetRowKind::Value(names.get(at).cloned().unwrap_or_default()),
                    ));
                }
                if self.desktop && self.rtx_hdr {
                    rows.push(("NVIDIA RTX HDR", self.rtx_hdr_note(), SetRowKind::Toggle(self.settings.player_rtx_hdr)));
                }
                rows
            }
            SettingsSection::Browse => vec![
                ("Extension repositories", format!("{} repos", self.repos.len()), SetRowKind::Action("")),
                ("Show 18+ / NSFW sources", "Include 18+ sources".into(), SetRowKind::Toggle(self.settings.show_nsfw_sources)),
                ("Languages", "Which languages to show".into(), SetRowKind::Value(self.lang_label())),
                ("Reload extensions", format!("{} sources loaded", self.sources.len()), SetRowKind::Action("Reload")),
            ],
            // One row per DataRow, in its order: the taps read the same liself.
            SettingsSection::DataStorage => DataRow::ALL
                .iter()
                .map(|row| match row {
                    DataRow::CreateBackup => ("Create backup", "Save your library to a file".into(), SetRowKind::Action("Save")),
                    DataRow::PrivateBackup => ("Create private backup", "Save the private library on its own".into(), SetRowKind::Action("Save")),
                    DataRow::RestoreBackup => ("Restore backup", "Bring titles back from a backup".into(), SetRowKind::Action("Restore")),
                    DataRow::AutoBackup => ("Automatic backups", "Saves a backup on its own".into(), SetRowKind::Value(auto_backup_label(self.settings.auto_backup_hours).into())),
                    DataRow::BackupFolder => ("Backup folder", backup_folder_label(&self.settings.auto_backup_folder), SetRowKind::Action("Choose")),
                    DataRow::BackupKeep => ("Backups to keep", "Older automatic ones are deleted".into(), SetRowKind::Value(self.settings.auto_backup_keep.to_string())),
                    DataRow::LocalFolder => (
                        "Local manga folder",
                        if self.settings.local_dir.is_empty() { "Folder with your own manga".to_string() } else { self.settings.local_dir.clone() },
                        SetRowKind::Action("Choose"),
                    ),
                    DataRow::MoveLibrary => {
                        let (t, s) = self.data_storage_row_text(row.index());
                        (t, s.to_string(), SetRowKind::Action(""))
                    }
                    DataRow::ClearCovers => ("Clear cover cache", "Free the space covers use".into(), SetRowKind::Action("Clear")),
                    DataRow::ClearHistory => ("Clear all history", "All your reading history".into(), SetRowKind::Action("Clear")),
                    DataRow::ClearDownloads => ("Clear downloaded chapters", format!("{} manga downloaded", self.downloaded_manga_ids.len()), SetRowKind::Action("Clear")),
                    DataRow::ClearPrivate => (
                        "Clear private library",
                        format!("{} in private. Your library stays", titles_label(self.private_count)),
                        SetRowKind::Action("Clear"),
                    ),
                })
                .collect(),
            SettingsSection::Torrentio => self.torrentio_rows(),
            SettingsSection::About => vec![
                ("Holo Manga", "Version 0.6.1".into(), SetRowKind::Action("")),
                ("Renderer", self.renderer_words(), SetRowKind::Action("")),
                ("Library stats", format!("{} · {}", titles_label(self.library.len()), if self.sources.len() == 1 { "1 source".to_string() } else { format!("{} sources", self.sources.len()) }), SetRowKind::Action("")),
                ("Open-source licenses", "Software this app uses".into(), SetRowKind::Action("View")),
                ("Run setup again", "The first-start guide again".into(), SetRowKind::Action("Start")),
            ],
        };

        rows.into_iter().map(|(t, s, k)| (t.to_string(), s, k)).collect()
    }

    /// True when Settings is one page of every section: a computer's window wide enough for the
    /// side panel. (The window under 900 dp keeps the list of sections that open.)
    /// What About says is drawing the page: OpenGL ES on a phone, the computer's own graphics system.
    pub fn renderer_words(&self) -> String {
        if !self.desktop {
            "OpenGL ES 3.0".into()
        } else if self.graphics_name.is_empty() {
            "Not known".into()
        } else {
            self.graphics_name.clone()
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
            SettingsSection::Library => if self.desktop { 8 } else { 10 },
            SettingsSection::Reader => 8,
            SettingsSection::Player => 6 + usize::from(self.player_method_row().is_some()) + usize::from(self.player_gives_way_row().is_some()) + usize::from(self.desktop && self.rtx_hdr),
            SettingsSection::Browse => 4,
            SettingsSection::DataStorage => DataRow::ALL.len(),
            SettingsSection::Translation => TR_COUNT,
            SettingsSection::AiService => self.ai_service_rows().len(),
            SettingsSection::Torrentio => self.torrentio_rows().len(),
            SettingsSection::About => 5,
        }
    }

    /// The Frosted glass and Reduce motion rows of the wide Appearance card (Modern), as rows
    /// the same wrap layout reads: the name, the note and a switch.
    pub fn appearance_toggle_rows(&self) -> Vec<(String, String, SetRowKind)> {
        let mut rows = Vec::with_capacity(2);
        if !self.look_rows_shown() {
            return rows;
        }
        if self.frosted_row_shown() {
            rows.push(("Frosted glass".to_string(), self.glass_text().to_string(), SetRowKind::Toggle(self.settings.frosted_glass)));
        }
        rows.push(("Reduce motion".to_string(), self.reduce_motion_text().to_string(), SetRowKind::Toggle(self.reduced_motion())));
        rows
    }

    /// The wide page's layout, worked out again only when something it depends on changes.
    pub fn settings_wide_layout(&self) -> std::rc::Rc<SettingsWide> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.width.to_bits(), self.density.to_bits(), self.modern(), self.desktop, self.big_on(), self.content_left().to_bits()).hash(&mut h);
        for sec in WIDE_SECTIONS {
            self.settings_row_total(sec).hash(&mut h);
        }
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
            if sec != SettingsSection::Appearance || self.big_on() {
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
            let (mut look, mut theme, mut frosted, mut reduce) = (None, None, None, None);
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
                    reduce = at.next().map(|t| Rect::new(card.x, fy + t.0, col_w, t.1));
                } else {
                    let w = ((col_w - 48.0 * d) * 0.5).min(200.0 * d);
                    let (ly, lh) = (card.y + 12.0 * d, 176.0 * d - 24.0 * d);
                    look = Some([Rect::new(card.x + 16.0 * d, ly, w, lh), Rect::new(card.x + 32.0 * d + w, ly, w, lh)]);
                }
            }
            boxes.push(SecBox { sec: *sec, col: c, label, card, rows, look, theme, frosted, reduce });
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
