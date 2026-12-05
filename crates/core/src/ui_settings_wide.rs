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
#[derive(Clone, Debug, PartialEq)]
pub enum SetRowKind {
    /// A value, and a chevron.
    Value(String),
    Toggle(bool),
    /// A small button (an empty word is a plain chevron).
    Action(&'static str),
}

/// A Modern settings row is 60 dp high, Classic's 68.
const MODERN_ROW_DP: f32 = 60.0;
const CLASSIC_ROW_DP: f32 = 68.0;

impl AppState {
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
                    ("Show unread count badges", "The number of unread chapters on each cover".into(), SetRowKind::Toggle(self.settings.show_unread_badges)),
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
                (
                    "Qualcomm AI chip (optional)",
                    self.npu_status_text.clone(),
                    SetRowKind::Action(if self.npu_installing {
                        "Downloading"
                    } else if self.npu_ready {
                        "Ready"
                    } else {
                        "Add-ons"
                    }),
                )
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
                    DataRow::ClearDownloads => ("Clear downloaded chapters", format!("{} manga with offline downloads", self.downloaded_manga_ids.len()), SetRowKind::Action("Clear")),
                    DataRow::ClearPrivate => (
                        "Clear private library",
                        format!("{} in private. Your library stays", titles_label(self.private_count)),
                        SetRowKind::Action("Clear"),
                    ),
                })
                .collect(),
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
        self.screen == Screen::Settings && self.settings_one_page()
    }

    /// A computer's window with the side panel, whatever page is showing.
    pub(crate) fn settings_one_page(&self) -> bool {
        self.desktop && self.window_width > 0.0 && self.window_width / self.density.max(0.01) >= 900.0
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
            SettingsSection::Appearance => if self.desktop { 3 } else { 4 },
            SettingsSection::Library => if self.desktop { 8 } else { 10 },
            SettingsSection::Reader => 8,
            SettingsSection::Player => 6 + usize::from(self.player_method_row().is_some()) + usize::from(self.desktop && self.rtx_hdr),
            SettingsSection::Browse => 4,
            SettingsSection::DataStorage => DataRow::ALL.len(),
            SettingsSection::Translation => TR_COUNT,
            SettingsSection::AiService => self.ai_service_rows().len(),
            SettingsSection::About => 5,
        }
    }

    /// The wide page's layout, worked out again only when something it depends on changes.
    pub fn settings_wide_layout(&self) -> std::rc::Rc<SettingsWide> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.width.to_bits(), self.density.to_bits(), self.modern(), self.desktop, self.content_left().to_bits()).hash(&mut h);
        for sec in WIDE_SECTIONS {
            self.settings_row_total(sec).hash(&mut h);
        }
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
        // The head of Appearance: the look cards and, in Modern, Theme and Frosted glass.
        let head_h = |sec: SettingsSection| -> f32 {
            if sec != SettingsSection::Appearance {
                0.0
            } else if modern {
                (16.0 + gp::LOOK_CARD_H_DP + 16.0 + gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP + gp::SEG_H_DP + 12.0 + MODERN_ROW_DP) * d
            } else {
                176.0 * d
            }
        };
        let card_hs: Vec<f32> = WIDE_SECTIONS.iter().map(|s| head_h(*s) + self.settings_row_total(*s) as f32 * row_h).collect();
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
            let rows: Vec<Rect> = (0..self.settings_row_total(*sec)).map(|k| Rect::new(card.x, card.y + head + k as f32 * row_h, col_w, row_h)).collect();
            let (mut look, mut theme, mut frosted) = (None, None, None);
            if *sec == SettingsSection::Appearance {
                if modern {
                    let w = (col_w - 32.0 * d - 12.0 * d) * 0.5;
                    let ly = card.y + 16.0 * d;
                    look = Some([Rect::new(card.x + 16.0 * d, ly, w, gp::LOOK_CARD_H_DP * d), Rect::new(card.x + 28.0 * d + w, ly, w, gp::LOOK_CARD_H_DP * d)]);
                    let ty = ly + (gp::LOOK_CARD_H_DP + 16.0) * d;
                    let name = Rect::new(card.x + 16.0 * d, ty, col_w - 32.0 * d, gp::LABEL_H_DP * d);
                    let track_y = ty + (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d;
                    theme = Some((name, gp::segmented(card.x + 16.0 * d, track_y, col_w - 32.0 * d, 3, d).taps));
                    frosted = Some(Rect::new(card.x, track_y + (gp::SEG_H_DP + 12.0) * d, col_w, MODERN_ROW_DP * d));
                } else {
                    let w = ((col_w - 48.0 * d) * 0.5).min(200.0 * d);
                    let (ly, lh) = (card.y + 12.0 * d, 176.0 * d - 24.0 * d);
                    look = Some([Rect::new(card.x + 16.0 * d, ly, w, lh), Rect::new(card.x + 32.0 * d + w, ly, w, lh)]);
                }
            }
            boxes.push(SecBox { sec: *sec, col: c, label, card, rows, look, theme, frosted });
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
