//! Settings rows with more than two values open a short list of every value, the current one
//! ticked. (Rows with two values still flip on a tap.)

use super::glass_parts as gp;
use super::ui_settings_wide::{secure_dns_mode_label, secure_dns_provider_label};
use super::*;
use crate::i18n::LANGUAGES;
use super::glass_parts;
use crate::addons::Feature;
use crate::model::SmoothMethod;

/// The rows of Settings > Data and storage, in the order they are drawn. Drawing and taps both
/// go through this list, so a row added here moves every row after it in both at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataRow {
    CreateBackup,
    PrivateBackup,
    RestoreBackup,
    AutoBackup,
    BackupFolder,
    BackupKeep,
    LocalFolder,
    ClearCovers,
    CacheLimit,
    CacheTtl,
    ClearHistory,
    ClearDownloads,
    ClearPrivate,
    DiySync,
    LanTransfer,
}

impl DataRow {
    pub const ALL: [DataRow; 15] = [
        DataRow::CreateBackup,
        DataRow::PrivateBackup,
        DataRow::RestoreBackup,
        DataRow::AutoBackup,
        DataRow::BackupFolder,
        DataRow::BackupKeep,
        DataRow::LocalFolder,
        DataRow::ClearCovers,
        DataRow::CacheLimit,
        DataRow::CacheTtl,
        DataRow::ClearHistory,
        DataRow::ClearDownloads,
        DataRow::ClearPrivate,
        DataRow::DiySync,
        DataRow::LanTransfer,
    ];

    /// Where the row is on the page.
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }

    pub fn from_index(i: usize) -> Option<DataRow> {
        Self::ALL.get(i).copied()
    }

    /// Rows that delete something.
    pub fn is_destructive(self) -> bool {
        matches!(self, DataRow::ClearCovers | DataRow::ClearHistory | DataRow::ClearDownloads | DataRow::ClearPrivate)
    }
}

/// A settings row that opens a list.
pub const AIRING_ALERT_MINS: [u32; 5] = [0, 15, 30, 60, 120];

pub fn airing_alert_label(mins: u32) -> &'static str {
    match mins {
        0 => "Off",
        15 => "15 minutes before",
        30 => "30 minutes before",
        60 => "1 hour before",
        120 => "2 hours before",
        _ => "30 minutes before",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    Language,
    GlassQuality,
    LibraryDisplay,
    GridColumns,
    UiScale,
    LibrarySort,
    SortDirection,
    AutoUpdate,
    AiringAlertMins,
    SecureDnsMode,
    SecureDnsProvider,
    ReaderMode,
    PageUpscaler,
    PlayerQuality,
    PlayerSkip,
    WatchedPct,
    PlayerUpscaler,
    PlayerSmooth,
    PlayerSmoothMethod,
    PlayerGivesWay,
    PlayerOneHand,
    TranslatePages,
    TranslateKind,
    TranslateEffort,
    TrackAfterMarkRead,
    AutoBackup,
    AutoBackupKeep,
    CacheLimit,
    CacheTtl,
    DesktopServerCache,
    /// The Torrentio add-on's page: how much kept videos may take, and the upload limit.
    TorrentioStore,
    TorrentioUpload,
    /// A tracking block's three dots: Open on the site, Remove (for this tracker).
    TrackingBlock(i32),
    /// The status of the title on this tracker.
    TrackingStatus(i32),
    /// The score on this tracker, for the formats short enough to pick from.
    TrackingScore(i32),
    /// The start (or finish) date on this tracker.
    TrackingDate { tracker: i32, finish: bool },
    /// A pick list on an extension's settings page: the row's place on it.
    ExtList(usize),
    /// Language filter dropdown on `Screen::MigrateTargets`.
    MigrateTargetLang,
}

const QUALITIES: [&str; 5] = ["", "1080p", "720p", "480p", "360p"];
const SKIPS: [i32; 5] = [5, 10, 15, 20, 30];
const WATCHED: [i32; 5] = [80, 85, 90, 95, 100];
const SMOOTH: [u32; 5] = [0, 2, 3, 4, 5];
const COLUMNS: [u32; 3] = [2, 3, 4];
const MODES: [ReaderMode; 4] = [ReaderMode::Rtl, ReaderMode::Ltr, ReaderMode::Webtoon, ReaderMode::DualPage];
const LIST_ROW: f32 = 48.0;
/// The extra height of a greyed line, for its note.
const LIST_NOTE: f32 = 30.0;

/// Classic's open list as laid out: its box, the lines' words and heights, and the scroll.
struct ChoiceBox {
    boxr: Rect,
    labels: Vec<String>,
    cur: usize,
    heights: Vec<f32>,
    scroll: f32,
}

/// Appearance on the glass look, from the top of the page, in dp: the label, the look
/// cards, the Theme label and its track, the Frosted glass card, then the Library and Size
/// labels with their cards.
const LOOK_LABEL_Y: f32 = glass_parts::PAGE_TOP_DP;
const LOOK_CARDS_Y: f32 = LOOK_LABEL_Y + glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP;
const THEME_LABEL_Y: f32 = LOOK_CARDS_Y + glass_parts::LOOK_CARD_H_DP + glass_parts::LABEL_TOP_DP;
const THEME_Y: f32 = THEME_LABEL_Y + glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP;
const FROSTED_Y: f32 = THEME_Y + glass_parts::SEG_H_DP + 20.0;

/// Where the glass Appearance page's labels and cards are (pixels from the top of the page).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppearanceGeom {
    pub look_label_y: f32,
    pub theme_label_y: f32,
    pub library_label_y: f32,
    pub library_card_y: f32,
    pub language_label_y: f32,
    pub size_label_y: f32,
    pub size_card_y: f32,
    /// The Big-screen mode card under Size (a computer only; 0 on a phone).
    pub big_label_y: f32,
    pub big_card_y: f32,
    /// The rows of the two cards, tops and heights, in the order of the page's list rows.
    pub rows: [(f32, f32); 5],
    pub n_rows: usize,
    pub total_h: f32,
}

/// The label of the Categories page's header button.
pub const CATEGORIES_ADD_WORD: &str = "Add";

/// The name and grey line of Appearance's last row on a computer: the switch for big-screen mode.
pub const BIG_ROW_NAME: &str = "Big-screen mode";
pub const BIG_ROW_NOTE: &str = "";

/// The rows Appearance can have, whichever of them this device and mode shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceRow {
    Display,
    Columns,
    Badges,
    Size,
    BigScreen,
    Language,
}

impl AppState {
    /// Height of the two look cards at the top of Classic's Appearance. In big-screen mode the
    /// look is fixed, so the cards are not there.
    pub fn look_cards_h(&self) -> f32 {
        if self.big_on() {
            return 0.0;
        }
        176.0 * self.density
    }

    /// The rows Appearance shows on this device, in order: a computer has no grid columns and
    /// has the Big-screen mode switch last; big-screen mode itself hides the size.
    pub fn appearance_rows(&self) -> Vec<AppearanceRow> {
        use AppearanceRow::*;
        let mut rows = vec![Display, Columns, Badges, Size, Language, BigScreen];
        if self.desktop {
            rows.retain(|r| *r != Columns);
        } else {
            rows.retain(|r| *r != BigScreen);
        }
        if self.big_on() {
            rows.retain(|r| *r != Size);
        }
        rows
    }

    const THEME_ROW_H: f32 = 100.0;

    /// Frosted glass is Modern's setting: in Classic on a computer nothing is drawn differently
    /// with it on or off, so Appearance does not offer it there (the rows below move up).
    pub fn frosted_row_shown(&self) -> bool {
        self.modern_look()
    }

    /// The Theme, Frosted glass and Reduce motion rows of Appearance: they change what Modern
    /// looks like (Classic is always dark, has no glass and nothing that moves), so Classic's
    /// Appearance does not offer them and everything below them moves up.
    pub fn look_rows_shown(&self) -> bool {
        self.modern_look()
    }

    fn frosted_row_h(&self) -> f32 {
        glass_parts::row_min_dp(0)
    }

    /// The Glass quality row sits right under Frosted glass when Modern Frosted glass is on.
    pub fn glass_quality_row_shown(&self) -> bool {
        self.frosted_row_shown() && self.settings.frosted_glass
    }

    fn glass_quality_row_h(&self) -> f32 {
        glass_parts::row_min_dp(1)
    }

    /// Effective Modern glass tier (`Full`, `Lite`, or `Fast`) taking Auto GPU tier into account.
    pub fn effective_glass_quality(&self) -> GlassQuality {
        match self.settings.glass_quality {
            GlassQuality::Auto => match self.auto_glass_tier {
                GlassQuality::Fast => GlassQuality::Fast,
                GlassQuality::Lite => GlassQuality::Lite,
                GlassQuality::Full | GlassQuality::Auto => GlassQuality::Full,
            },
            q => q,
        }
    }

    /// Applies the startup GPU classification, respecting a persisted runtime step-down for the same GPU+Hz.
    pub fn apply_gpu_auto_tier(&mut self, gpu_key: &str, static_tier: GlassQuality) -> GlassQuality {
        let mut chosen = match static_tier {
            GlassQuality::Fast | GlassQuality::Lite | GlassQuality::Full => static_tier,
            GlassQuality::Auto => GlassQuality::Full,
        };
        if !gpu_key.is_empty() && self.settings.auto_glass_gpu == gpu_key && !self.settings.auto_glass_tier.is_empty() {
            let learned = GlassQuality::from_str(&self.settings.auto_glass_tier);
            if learned != GlassQuality::Auto && learned.rank() < chosen.rank() {
                chosen = learned;
            }
        }
        self.auto_glass_tier = chosen;
        self.needs_redraw = true;
        chosen
    }

    /// Records a runtime Auto tier step-down and persists it for this GPU+Hz.
    pub fn record_auto_tier_stepdown(&mut self, gpu_key: &str, new_tier: GlassQuality, db: &MangaDb) {
        let resolved = match new_tier {
            GlassQuality::Fast | GlassQuality::Lite | GlassQuality::Full => new_tier,
            GlassQuality::Auto => GlassQuality::Full,
        };
        self.auto_glass_tier = resolved;
        if !gpu_key.is_empty() {
            self.settings.auto_glass_gpu = gpu_key.to_string();
            self.settings.auto_glass_tier = resolved.as_str().to_string();
            let _ = db.save_settings(&self.settings);
        }
        self.needs_redraw = true;
    }

    /// True while the user is actively dragging or a list/page/webtoon fling is coasting (for runtime GPU guard & upload throttling).
    pub fn is_actively_scrolling(&self) -> bool {
        (self.touch.active && self.touch.moved)
            || self.fling_vel.abs() > 25.0
            || self.title_left_fling.abs() > 25.0
            || self.title_info_modal.as_ref().is_some_and(|m| m.scroll_vel.abs() > 25.0)
            || self.reader.as_ref().is_some_and(|r| r.strip_vel.abs() > 25.0)
    }

    pub fn glass_quality_label(&self, q: GlassQuality) -> &'static str {
        match q {
            GlassQuality::Auto => self.tr("Auto"),
            GlassQuality::Full => self.tr("Full"),
            GlassQuality::Lite => self.tr("Lite"),
            GlassQuality::Fast => self.tr("Fast"),
        }
    }

    /// Label shown on the Glass quality row (e.g. "Auto (Full)", "Auto (Lite)", "Auto (Fast)", or manual tier).
    pub fn glass_quality_value_label(&self) -> String {
        if self.settings.glass_quality == GlassQuality::Auto {
            format!("{} ({})", self.tr("Auto"), self.glass_quality_label(self.effective_glass_quality()))
        } else {
            self.glass_quality_label(self.settings.glass_quality).to_string()
        }
    }

    /// Where the Reduce motion row starts (dp from the top of the page): under Frosted glass
    /// (and Glass quality when Frosted glass is on), sharing the same grouped card.
    fn reduce_row_y(&self) -> f32 {
        FROSTED_Y
            + if self.frosted_row_shown() { self.frosted_row_h() } else { 0.0 }
            + if self.glass_quality_row_shown() { self.glass_quality_row_h() } else { 0.0 }
    }

    /// Where Appearance's Library label sits (dp from the top of the page).
    fn appearance_library_label_y(&self) -> f32 {
        if self.big_on() || self.platform_lacks.contains(&Lacks::ModernLook) {
            // The look is fixed in big-screen or Lite mode: no cards, the page starts with Library.
            return LOOK_LABEL_Y;
        }
        if !self.look_rows_shown() {
            // Straight under the look cards.
            return LOOK_CARDS_Y + glass_parts::LOOK_CARD_H_DP + glass_parts::LABEL_TOP_DP;
        }
        self.reduce_row_y() + self.frosted_row_h() + glass_parts::LABEL_TOP_DP
    }

    /// What the empty Categories page says, naming the header's button as it is labelled.
    pub fn categories_empty_words(&self) -> String {
        format!("{} {} above to organize your Library", self.click_word(), CATEGORIES_ADD_WORD)
    }

    /// The Reduce motion row (Modern only).
    pub fn reduce_row_rect(&self) -> Rect {
        let d = self.density;
        if !self.look_rows_shown() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        self.card_row_rect(Rect::new(0.0, self.appearance_top() + self.reduce_row_y() * d, self.width, self.frosted_row_h() * d))
    }

    /// The glass Appearance page's layout: a label and the look cards, a label and the
    /// Theme track, the Frosted glass card, then Library (Display, Columns, Unread badges) and
    /// Size and Language in cards of their own. A computer has no Columns row.
    pub fn appearance_geom(&self) -> AppearanceGeom {
        let d = self.density;
        let library_label = self.appearance_library_label_y();
        let library_card = library_label + glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP;
        // Display and Columns have a second line (the value); Unread badges has none. Size, Language and
        // Big-screen mode each have a label and a card of their own.
        let (mut rows, mut y) = ([(0.0, 0.0); 5], library_card);
        let (mut size_label, mut size_card, mut big_label, mut big_card) = (0.0, 0.0, 0.0, 0.0);
        let mut language_label = 0.0;
        let list = self.appearance_rows();
        for (i, row) in list.iter().enumerate() {
            let (h, own_card) = match row {
                AppearanceRow::Display | AppearanceRow::Columns => (glass_parts::row_min_dp(1), false),
                AppearanceRow::Badges => (glass_parts::row_min_dp(0), false),
                AppearanceRow::Language | AppearanceRow::Size | AppearanceRow::BigScreen => (glass_parts::row_min_dp(1), true),
            };
            if own_card {
                let label = y + glass_parts::LABEL_TOP_DP;
                let card = label + glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP;
                if *row == AppearanceRow::Language {
                    language_label = label;
                } else if *row == AppearanceRow::Size {
                    (size_label, size_card) = (label, card);
                } else {
                    (big_label, big_card) = (label, card);
                }
                y = card;
            }
            rows[i] = (y * d, h * d);
            y += h;
        }
        AppearanceGeom {
            look_label_y: LOOK_LABEL_Y * d,
            theme_label_y: THEME_LABEL_Y * d,
            library_label_y: library_label * d,
            library_card_y: library_card * d,
            language_label_y: language_label * d,
            size_label_y: size_label * d,
            size_card_y: size_card * d,
            big_label_y: big_label * d,
            big_card_y: big_card * d,
            rows,
            n_rows: list.len(),
            total_h: y * d,
        }
    }

    /// The name and the value line of the glass Appearance page's list row `idx` (the value
    /// line is empty for a row with none).
    pub fn appearance_row_words(&self, idx: usize) -> (&'static str, String) {
        match self.appearance_rows().get(idx) {
            Some(AppearanceRow::Language) => (self.tr("App language"), self.language_label().into()),
            Some(AppearanceRow::Display) => (self.tr("Display"), self.tr(self.settings.library_display.label()).to_string()),
            Some(AppearanceRow::Columns) => (self.tr("Columns"), self.settings.library_columns.to_string()),
            Some(AppearanceRow::Badges) => (if self.settings.media_kind == MediaKind::Anime { self.tr("Unwatched badges") } else { self.tr("Unread badges") }, String::new()),
            Some(AppearanceRow::BigScreen) => (self.tr(BIG_ROW_NAME), BIG_ROW_NOTE.to_string()),
            _ => (self.tr("Interface size"), self.tr(ui_scale_label(self.settings.ui_scale)).to_string()),
        }
    }

    /// Everything above today's Appearance rows on Classic: the look cards. (The glass page
    /// lays itself out with [AppState::appearance_geom].)
    pub fn appearance_head_h(&self) -> f32 {
        if self.modern() {
            return self.appearance_geom().library_card_y;
        }
        self.look_cards_h()
    }

    /// Top of Appearance's first row, in screen positions.
    fn appearance_top(&self) -> f32 {
        self.header_bottom() - self.scroll_y
    }

    /// The Classic and Modern cards, in that order.
    pub fn look_card_rects(&self) -> [Rect; 2] {
        if self.big_on() || self.platform_lacks.contains(&Lacks::ModernLook) {
            return [Rect::new(0.0, 0.0, 0.0, 0.0); 2];
        }
        let d = self.density;
        if self.modern() {
            let m = glass_parts::SIDE_DP * d;
            let w = (self.width - 2.0 * m - 12.0 * d) * 0.5;
            let y = self.appearance_top() + LOOK_CARDS_Y * d;
            let h = glass_parts::LOOK_CARD_H_DP * d;
            return [Rect::new(m, y, w, h), Rect::new(m + w + 12.0 * d, y, w, h)];
        }
        // Never wider than the board's 200 dp, so the small preview inside keeps its shape on
        // a wide page (a phone's cards are narrower than that already).
        let w = ((self.width - 48.0 * d) * 0.5).min(200.0 * d);
        let y = self.appearance_top() + 12.0 * d;
        let h = self.look_cards_h() - 24.0 * d;
        [Rect::new(16.0 * d, y, w, h), Rect::new(32.0 * d + w, y, w, h)]
    }

    /// The row with Dark / Light / Follow system (Modern only).
    pub fn theme_row_rect(&self) -> Rect {
        let d = self.density;
        if !self.look_rows_shown() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        if self.modern() {
            return Rect::new(0.0, self.appearance_top() + THEME_LABEL_Y * d, self.width, (glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP + glass_parts::SEG_H_DP) * d);
        }
        Rect::new(0.0, self.appearance_top() + self.look_cards_h(), self.width, Self::THEME_ROW_H * d)
    }

    /// The Dark, Light and System choices, in that order.
    pub fn theme_option_rects(&self) -> [Rect; 3] {
        let d = self.density;
        if !self.look_rows_shown() {
            return [Rect::new(0.0, 0.0, 0.0, 0.0); 3];
        }
        let row = self.theme_row_rect();
        // One connected track: the three options touch (see [glass_parts::segmented]).
        let y = if self.modern() { self.appearance_top() + THEME_Y * d } else { row.y + 48.0 * d };
        glass_parts::segmented(16.0 * d, y, self.width - 32.0 * d, 3, d).taps
    }

    /// The Frosted glass row (Modern only).
    pub fn frosted_row_rect(&self) -> Rect {
        let d = self.density;
        if !self.frosted_row_shown() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        if self.modern() {
            return self.card_row_rect(Rect::new(0.0, self.appearance_top() + FROSTED_Y * d, self.width, self.frosted_row_h() * d));
        }
        Rect::new(0.0, self.appearance_top() + self.look_cards_h() + Self::THEME_ROW_H * d, self.width, glass_parts::ROW_MIN_TWO_DP * d)
    }

    /// The Glass quality pick-list row (Modern only, shown when Frosted glass is on).
    pub fn glass_quality_row_rect(&self) -> Rect {
        let d = self.density;
        if !self.glass_quality_row_shown() || !self.modern() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        self.card_row_rect(Rect::new(
            0.0,
            self.appearance_top() + (FROSTED_Y + self.frosted_row_h()) * d,
            self.width,
            self.glass_quality_row_h() * d,
        ))
    }

    pub fn set_look(&mut self, look: Look, db: &MangaDb) {
        let look = if self.platform_lacks.contains(&Lacks::ModernLook) { Look::Classic } else { look };
        if self.settings.look != look {
            self.settings.look = look;
            let _ = db.save_settings(&self.settings);
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode, db: &MangaDb) {
        if self.settings.theme_mode != mode {
            self.settings.theme_mode = mode;
            let _ = db.save_settings(&self.settings);
        }
    }

    pub fn toggle_frosted_glass(&mut self, db: &MangaDb) {
        self.settings.frosted_glass = !self.settings.frosted_glass;
        self.settings.glass_chosen = true;
        let _ = db.save_settings(&self.settings);
    }

    /// A tap in the part of Appearance above today's rows. True when it landed there.
    pub(crate) fn appearance_head_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let [classic, modern] = self.look_card_rects();
        if classic.contains(x, y) {
            self.set_look(Look::Classic, db);
            return true;
        }
        if modern.contains(x, y) {
            self.set_look(Look::Modern, db);
            return true;
        }
        // Theme, Frosted glass and Reduce motion change Modern only: Classic does not show them.
        if self.look_rows_shown() {
            let modes = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System];
            for (r, m) in self.theme_option_rects().into_iter().zip(modes) {
                if r.contains(x, y) {
                    self.set_theme_mode(m, db);
                    return true;
                }
            }
            if self.frosted_row_rect().contains(x, y) {
                self.toggle_frosted_glass(db);
                return true;
            }
            let gq = self.glass_quality_row_rect();
            if gq.h > 0.0 && gq.contains(x, y) {
                self.open_choice(Choice::GlassQuality, gq);
                return true;
            }
            if self.reduce_row_rect().contains(x, y) {
                self.toggle_reduce_motion(db);
                return true;
            }
        }
        y - self.appearance_top() < self.appearance_head_h()
    }

    /// The list behind settings row `idx` of `sec`, if it has one.
    pub fn setting_choice_at(&self, sec: SettingsSection, idx: usize) -> Option<Choice> {
        match sec {
            // A computer has no grid-columns row, so its rows after the first move up one.
            SettingsSection::Appearance => match self.appearance_rows().get(idx) {
                Some(AppearanceRow::Language) => Some(Choice::Language),
                Some(AppearanceRow::Display) => Some(Choice::LibraryDisplay),
                Some(AppearanceRow::Columns) => Some(Choice::GridColumns),
                Some(AppearanceRow::Size) => Some(Choice::UiScale),
                _ => None,
            },
            SettingsSection::Library => match idx {
                1 => Some(Choice::LibrarySort),
                2 => Some(Choice::SortDirection),
                7 => Some(Choice::AutoUpdate),
                10 if !self.desktop => Some(Choice::SecureDnsMode),
                11 if !self.desktop => Some(Choice::SecureDnsProvider),
                _ => None,
            },
            SettingsSection::Reader => match idx {
                0 => Some(Choice::ReaderMode),
                4 => Some(Choice::PageUpscaler),
                _ => None,
            },
            SettingsSection::Player => match idx {
                0 => Some(Choice::PlayerQuality),
                1 => Some(Choice::PlayerSkip),
                2 => Some(Choice::WatchedPct),
                4 => Some(Choice::PlayerUpscaler),
                5 => Some(Choice::PlayerSmooth),
                i if Some(i) == self.player_method_row() => Some(Choice::PlayerSmoothMethod),
                i if Some(i) == self.player_gives_way_row() => Some(Choice::PlayerGivesWay),
                i if Some(i) == self.player_one_hand_row() => Some(Choice::PlayerOneHand),
                _ => None,
            },
            SettingsSection::Translation if idx == ui_translate::TR_PAGES => Some(Choice::TranslatePages),
            SettingsSection::AiService => match idx {
                ui_translate::AI_KIND => Some(Choice::TranslateKind),
                ui_translate::AI_EFFORT => Some(Choice::TranslateEffort),
                _ => None,
            },
            SettingsSection::Tracking => self.tracking_choice_at(idx),
            SettingsSection::Browse => match idx {
                7 if self.settings.third_party_airing => Some(Choice::AiringAlertMins),
                _ => None,
            },
            SettingsSection::DataStorage => match DataRow::from_index(idx) {
                Some(DataRow::AutoBackup) => Some(Choice::AutoBackup),
                Some(DataRow::BackupKeep) => Some(Choice::AutoBackupKeep),
                Some(DataRow::CacheLimit) => Some(Choice::CacheLimit),
                Some(DataRow::CacheTtl) => Some(Choice::CacheTtl),
                _ => None,
            },
            SettingsSection::DiySync => match idx {
                ui_sync::SYNC_HOST_CACHE_ROW if self.can_host_server => Some(Choice::DesktopServerCache),
                _ => None,
            },
            SettingsSection::Torrentio => self.torrentio_choice_at(idx),
            SettingsSection::Extension => self.ext_settings_choice_at(idx),
            _ => None,
        }
    }

    /// The smooth-motion methods this device can use, in order.
    pub fn smooth_methods(&self) -> Vec<SmoothMethod> {
        let mut v = vec![SmoothMethod::Automatic];
        if self.desktop && self.rtx_frames {
            v.push(SmoothMethod::Rtx);
        }
        v.push(SmoothMethod::Blend);
        v
    }

    /// The player settings row for the smooth-motion method: right after the strength, only on
    /// a computer where NVIDIA's frames are a real alternative, and only with smooth motion on.
    pub fn player_method_row(&self) -> Option<usize> {
        (self.desktop && self.rtx_frames && self.settings.player_smooth > 0).then_some(6)
    }

    /// The row for what gives way when the graphics card runs out of time.
    pub fn player_gives_way_row(&self) -> Option<usize> {
        self.player_method_row().map(|r| r + 1)
    }

    /// The player settings row of RTX HDR: after the method row when that shows.
    pub fn player_hdr_row(&self) -> usize {
        6 + usize::from(self.player_method_row().is_some()) + usize::from(self.player_gives_way_row().is_some())
    }

    /// Phone-only Player settings row for one-hand landscape controls (never shifts desktop rows).
    pub fn player_one_hand_row(&self) -> Option<usize> {
        (!self.desktop).then_some(6)
    }

    /// Player settings row for the "Autoplay next episode" toggle (always last, never shifts prior rows).
    pub fn player_autoplay_row(&self) -> usize {
        6
            + usize::from(self.player_method_row().is_some())
            + usize::from(self.player_gives_way_row().is_some())
            + usize::from(self.desktop && self.rtx_hdr)
            + usize::from(self.player_one_hand_row().is_some())
    }

    /// The page upscalers this device has, by name.
    pub(crate) fn page_upscalers(&self) -> Vec<&'static str> {
        let mut v = vec!["XLSR", "Real-ESRGAN"];
        if self.desktop && self.rtx_pages {
            v.push("NVIDIA RTX");
        }
        if self.apple_ai_pages {
            v.push("Apple AI");
        }
        v
    }

    /// The video upscalers this device has, as (setting key, name).
    pub(crate) fn player_upscalers(&self) -> Vec<(&'static str, &'static str)> {
        crate::model::PLAYER_UPSCALERS
            .iter()
            .copied()
            .filter(|(k, _)| self.upscaler_offered(k))
            .collect()
    }

    /// Every value of `c` in order, and which one is set now.
    pub fn choice_options(&self, c: Choice) -> (Vec<String>, usize) {
        let s = &self.settings;
        let pos = |found: Option<usize>| found.unwrap_or(0);
        match c {
            Choice::Language => {
                let mut names = vec![self.tr("System default").to_string()];
                names.extend(LANGUAGES.iter().map(|(_, name)| name.to_string()));
                (names, LANGUAGES.iter().position(|(code, _)| *code == s.app_language).map_or(0, |i| i + 1))
            }
            Choice::GlassQuality => (
                GlassQuality::ALL.iter().map(|&v| self.glass_quality_label(v).to_string()).collect(),
                pos(GlassQuality::ALL.iter().position(|v| *v == s.glass_quality)),
            ),
            Choice::LibraryDisplay => (
                LibraryDisplay::ALL.iter().map(|v| self.tr(v.label()).to_string()).collect(),
                pos(LibraryDisplay::ALL.iter().position(|v| *v == s.library_display)),
            ),
            Choice::GridColumns => (COLUMNS.iter().map(|n| self.tr("{n} columns").replace("{n}", &n.to_string())).collect(), pos(COLUMNS.iter().position(|n| *n == s.library_columns))),
            Choice::UiScale => (
                UI_SCALES.iter().map(|&v| self.tr(ui_scale_label(v)).to_string()).collect(),
                pos(UI_SCALES.iter().position(|&v| (v - s.ui_scale).abs() < 0.01)),
            ),
            Choice::LibrarySort => (
                // The words of the half that shows: an anime never says read or chapter.
                if self.settings.media_kind == MediaKind::Anime { self.lib_words().sort.iter().map(|w| self.tr(w).to_string()).collect() } else { LibrarySort::ALL.iter().map(|v| self.tr(v.label()).to_string()).collect() },
                pos(LibrarySort::ALL.iter().position(|v| *v == s.library_sort)),
            ),
            Choice::SortDirection => (
                vec![self.tr("Ascending").to_string(), self.tr("Descending").to_string()],
                usize::from(!s.library_sort_asc),
            ),
            Choice::AutoUpdate => (
                AUTO_UPDATE_HOURS.iter().map(|&h| self.tr(auto_update_label(h)).to_string()).collect(),
                pos(AUTO_UPDATE_HOURS.iter().position(|&h| h == s.auto_update_hours)),
            ),
            Choice::AiringAlertMins => (
                AIRING_ALERT_MINS.iter().map(|&m| self.tr(airing_alert_label(m)).to_string()).collect(),
                pos(AIRING_ALERT_MINS.iter().position(|&m| m == s.airing_alert_mins)),
            ),
            Choice::SecureDnsMode => (
                [0u8, 1, 2].iter().map(|&m| self.tr(secure_dns_mode_label(m)).to_string()).collect(),
                usize::from(s.secure_dns_mode.min(2)),
            ),
            Choice::SecureDnsProvider => (
                [0u8, 1, 2].iter().map(|&p| secure_dns_provider_label(p).to_string()).collect(),
                usize::from(s.secure_dns_provider.min(2)),
            ),
            Choice::ReaderMode => (MODES.iter().map(|m| self.tr(m.label()).to_string()).collect(), pos(MODES.iter().position(|m| *m == s.default_reader_mode))),
            Choice::PageUpscaler => {
                let all = self.page_upscalers();
                let cur = all.iter().position(|n| *n == self.page_upscaler_name());
                (all.iter().map(|n| n.to_string()).collect(), pos(cur))
            }
            Choice::PlayerQuality => (
                QUALITIES.iter().map(|q| if q.is_empty() { self.tr("Best").to_string() } else { q.to_string() }).collect(),
                pos(QUALITIES.iter().position(|q| *q == s.player_quality)),
            ),
            Choice::PlayerSkip => (SKIPS.iter().map(|n| format!("{n} s")).collect(), pos(SKIPS.iter().position(|n| *n == s.player_skip_s))),
            Choice::WatchedPct => (WATCHED.iter().map(|n| format!("{n} %")).collect(), pos(WATCHED.iter().position(|n| *n == s.player_watched_pct))),
            Choice::PlayerUpscaler => {
                let all = self.player_upscalers();
                let cur = all.iter().position(|(k, _)| *k == s.player_upscaler);
                (all.iter().map(|(_, n)| n.to_string()).collect(), pos(cur))
            }
            Choice::PlayerSmooth => (
                SMOOTH.iter().map(|n| if *n == 0 { self.tr("Off").to_string() } else { format!("{n}x") }).collect(),
                pos(SMOOTH.iter().position(|n| *n == s.player_smooth)),
            ),
            Choice::PlayerSmoothMethod => {
                let all = self.smooth_methods();
                let name = |m: &SmoothMethod| match m {
                    SmoothMethod::Automatic => self.tr("Automatic"),
                    SmoothMethod::Rtx => "NVIDIA RTX frames",
                    SmoothMethod::Blend => self.tr("Frame blending"),
                };
                (all.iter().map(|m| name(m).to_string()).collect(), pos(all.iter().position(|m| *m == s.player_smooth_method)))
            }
            Choice::TorrentioStore | Choice::TorrentioUpload => self.torrentio_choice_options(c),
            Choice::ExtList(row) => self.ext_choice_options(row),
            // Nothing in it is the value now: no tick.
            Choice::TrackingBlock(t) if holo_track::self_hosted(t) => (vec![self.tr("Remove").to_string()], usize::MAX),
            Choice::TrackingBlock(_) => (vec![self.tr("Open on the site").to_string(), self.tr("Remove").to_string()], usize::MAX),
            Choice::TrackingStatus(_) | Choice::TrackingScore(_) | Choice::TrackingDate { .. } => self.tracking_choice_options(c),
            Choice::PlayerGivesWay => (
                vec![self.tr("Keep sharpness").to_string(), self.tr("Keep smooth motion").to_string()],
                pos(Some(usize::from(s.player_gives_way == crate::model::GiveWay::SmoothMotion))),
            ),
            Choice::PlayerOneHand => (
                crate::model::PlayerOneHand::ALL.iter().map(|v| self.tr(v.label()).to_string()).collect(),
                pos(crate::model::PlayerOneHand::ALL.iter().position(|v| *v == s.player_one_hand)),
            ),
            Choice::TranslatePages => (
                ui_translate::PAGES_CHOICES.iter().map(|n| n.to_string()).collect(),
                pos(ui_translate::PAGES_CHOICES.iter().position(|&n| n == s.translate_pages)),
            ),
            Choice::TranslateKind => (
                ui_translate::SERVICE_KINDS.iter().map(|k| ui_translate::service_name(k).to_string()).collect(),
                pos(ui_translate::SERVICE_KINDS.iter().position(|&k| k == s.translate_kind)),
            ),
            Choice::TranslateEffort => (
                ui_translate::EFFORT_CHOICES.iter().map(|&(_, label)| self.tr(label).to_string()).collect(),
                pos(ui_translate::EFFORT_CHOICES.iter().position(|&(k, _)| k == s.translate_effort)),
            ),
            Choice::TrackAfterMarkRead => (
                vec![self.tr("Always").to_string(), self.tr("Never").to_string()],
                usize::from(!s.tracking_after_mark_read),
            ),
            Choice::AutoBackup => (
                AUTO_BACKUP_HOURS.iter().map(|&h| self.tr(auto_backup_label(h)).to_string()).collect(),
                pos(AUTO_BACKUP_HOURS.iter().position(|&h| h == s.auto_backup_hours)),
            ),
            Choice::AutoBackupKeep => (
                AUTO_BACKUP_KEEP.iter().map(|k| k.to_string()).collect(),
                pos(AUTO_BACKUP_KEEP.iter().position(|&k| k == s.auto_backup_keep)),
            ),
            Choice::CacheLimit => (
                CACHE_POOL_MB_CHOICES.iter().map(|&mb| self.tr(cache_pool_label(mb)).to_string()).collect(),
                pos(CACHE_POOL_MB_CHOICES.iter().position(|&mb| mb == s.cache_pool_mb)),
            ),
            Choice::CacheTtl => (
                CACHE_TTL_DAYS_CHOICES.iter().map(|&d| self.tr(cache_ttl_label(d)).to_string()).collect(),
                pos(CACHE_TTL_DAYS_CHOICES.iter().position(|&d| d == s.cache_ttl_days)),
            ),
            Choice::DesktopServerCache => {
                let ds = &self.desktop_server;
                let cur = match (ds.cache_backend.as_str(), ds.cache_cap_mb) {
                    ("none" | "", _) => 0,
                    ("s3" | "r2", _) => 4,
                    ("disk", mb) if mb >= 51_200 => 3,
                    ("disk", mb) if mb >= 20_480 => 2,
                    _ => 1,
                };
                (
                    vec![
                        self.tr("Off (Sync only)").into(),
                        self.tr("Local Disk · 5 GB").into(),
                        self.tr("Local Disk · 20 GB").into(),
                        self.tr("Local Disk · 50 GB").into(),
                        self.tr("S3 / Cloudflare R2 (Web Dashboard)").into(),
                    ],
                    cur,
                )
            }
            Choice::MigrateTargetLang => {
                let opts = self.migrate_targets_lang_options();
                let cur_lang = self.migrate_targets.as_ref().and_then(|t| t.lang_filter.as_deref());
                let cur = opts
                    .iter()
                    .position(|(code, _)| code.as_deref() == cur_lang)
                    .unwrap_or(0);
                (opts.into_iter().map(|(_, lbl)| lbl).collect(), cur)
            }
        }
    }

    /// Opens the list for settings row `idx`, hanging from that row.
    pub(crate) fn open_choice(&mut self, c: Choice, row: Rect) {
        self.choice_menu = Some((c, row));
    }

    /// The open list's lines: where each is, its words, and whether it is the one set now.
    pub fn choice_rows(&self) -> Vec<(Rect, String, bool)> {
        let Some((c, _)) = self.choice_menu else { return Vec::new() };
        if self.pop_glass() {
            return self.choice_glass().map(|v| v.lines.into_iter().map(|l| (l.rect, l.label, l.on)).collect()).unwrap_or_default();
        }
        let Some(g) = self.choice_classic(c) else { return Vec::new() };
        let mut top = g.boxr.y + 6.0 * self.density - g.scroll;
        g.labels
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                let r = Rect::new(g.boxr.x, top, g.boxr.w, g.heights[i]);
                top += g.heights[i];
                (r, l, i == g.cur)
            })
            .collect()
    }

    /// Where Classic's list stands: its box (as high as the place allows, inside a sheet it was
    /// opened from), its lines' heights and how far they are scrolled.
    fn choice_classic(&self, c: Choice) -> Option<ChoiceBox> {
        let (_, row) = self.choice_menu?;
        let d = self.density;
        let (labels, cur) = self.choice_options(c);
        let w = (Self::choice_width_dp(c) * d).min(self.content_width() - 16.0 * d);
        // A greyed line has its note under it, so it is taller.
        let heights: Vec<f32> = (0..labels.len()).map(|i| (LIST_ROW + if self.choice_blocked(c, i).is_some() { LIST_NOTE } else { 0.0 }) * d).collect();
        let full = heights.iter().sum::<f32>() + 12.0 * d;
        let (lo, hi) = self.choice_limits(false);
        let h = full.min((hi - lo).max(0.0));
        let x = (row.x + row.w - w - 16.0 * d).max(self.content_left() + 8.0 * d);
        let mut y = row.y + row.h - 8.0 * d;
        if y + h > hi {
            y = row.y + 8.0 * d - h;
        }
        let y = y.min(hi - h).max(lo);
        let scroll = self.choice_scroll_at(full - h, &heights, cur, 6.0 * d, h);
        Some(ChoiceBox { boxr: Rect::new(x, y, w, h), labels, cur, heights, scroll })
    }

    /// The highest and lowest the open list's box may stand: inside the screen's margins, and
    /// when it was opened from the tracking sheet, below that sheet's title bar and above its
    /// end. `glass` is the glass look's list (it keeps clear of the floating tab bar).
    pub(crate) fn choice_limits(&self, glass: bool) -> (f32, f32) {
        let d = self.density;
        let mut lo = self.top_ins + 8.0 * d;
        let mut hi = if glass && self.floating_bar() { self.bottom_bar_top() } else { self.height - self.bot_ins } - 8.0 * d;
        if self.tracking.sheet.is_some() || self.tracking.search.is_some() {
            if let Some((_, l)) = self.tracking_sheet_layout() {
                lo = lo.max(l.list.y + 4.0 * d);
                hi = hi.min(l.panel.y + l.panel.h - 4.0 * d);
            }
        }
        (lo, hi.max(lo))
    }

    /// Which list is open, told apart so a new one starts at its own place.
    fn choice_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if let Some((c, row)) = self.choice_menu {
            (c, row.y.to_bits(), self.width.to_bits(), self.height.to_bits()).hash(&mut h);
        }
        h.finish()
    }

    /// How far the lines are scrolled: what was dragged to for this list, else the set line
    /// brought to the middle of the box. `max` is how far they may go.
    pub(crate) fn choice_scroll_at(&self, max: f32, heights: &[f32], cur: usize, pad: f32, box_h: f32) -> f32 {
        if max <= 0.0 {
            return 0.0;
        }
        if self.choice_scroll.0 == self.choice_key() {
            return self.choice_scroll.1.clamp(0.0, max);
        }
        let Some(h) = heights.get(cur) else { return 0.0 };
        let above: f32 = heights[..cur].iter().sum::<f32>() + pad;
        (above + h * 0.5 - box_h * 0.5).clamp(0.0, max)
    }

    /// How far the open list's lines may scroll inside its box.
    pub fn choice_scroll_max(&self) -> f32 {
        let Some((c, _)) = self.choice_menu else { return 0.0 };
        let d = self.density;
        let (labels, _) = self.choice_options(c);
        let (lo, hi) = self.choice_limits(self.pop_glass());
        let full = if self.pop_glass() {
            (0..labels.len()).map(|i| (gp::MENU_ITEM_H_DP + if self.choice_blocked(c, i).is_some() { 30.0 } else { 0.0 }) * d).sum::<f32>() + 2.0 * gp::MENU_PAD_Y_DP * d
        } else {
            (0..labels.len()).map(|i| (LIST_ROW + if self.choice_blocked(c, i).is_some() { LIST_NOTE } else { 0.0 }) * d).sum::<f32>() + 12.0 * d
        };
        (full - (hi - lo)).max(0.0)
    }

    /// A drag or the wheel over the open list moves its lines. True when they moved.
    pub fn choice_scroll_by(&mut self, dy: f32) -> bool {
        let max = self.choice_scroll_max();
        let Some((c, _)) = self.choice_menu else { return false };
        if max <= 0.0 {
            return false;
        }
        let at = if self.pop_glass() {
            self.choice_glass().and_then(|v| v.lines.first().map(|l| v.rect.y + gp::MENU_PAD_Y_DP * self.density - l.rect.y))
        } else {
            self.choice_classic(c).map(|g| g.scroll)
        }
        .unwrap_or(0.0);
        let to = (at + dy).clamp(0.0, max);
        self.choice_scroll = (self.choice_key(), to);
        (to - at).abs() > 0.001
    }

    /// How wide a list is: the usual 240 dp, wider where a line carries a date.
    pub(crate) fn choice_width_dp(c: Choice) -> f32 {
        if matches!(c, Choice::TrackingDate { .. }) { 300.0 } else { 240.0 }
    }

    /// A line of the open list is red words (Remove).
    pub fn choice_danger(&self, c: Choice, i: usize) -> bool {
        matches!(c, Choice::TrackingBlock(t) if i == usize::from(!holo_track::self_hosted(t)))
    }

    /// The add-on line `i` of list `c` needs when it is not here: the line is greyed, shows
    /// its note, and a click opens Add-ons.
    pub fn choice_blocked(&self, c: Choice, i: usize) -> Option<crate::addons::Addon> {
        match c {
            Choice::PageUpscaler => (self.page_upscalers().get(i) == Some(&"NVIDIA RTX")).then(|| self.feature_blocked(Feature::RtxPages)).flatten(),
            Choice::PlayerUpscaler => {
                let &(k, _) = self.player_upscalers().get(i)?;
                Self::upscaler_feature(k).and_then(|f| self.feature_blocked(f))
            }
            Choice::PlayerSmoothMethod => (self.smooth_methods().get(i) == Some(&SmoothMethod::Rtx)).then(|| self.feature_blocked(Feature::RtxFrames)).flatten(),
            _ => None,
        }
    }

    /// The open list's box.
    pub fn choice_rect(&self) -> Option<Rect> {
        if self.pop_glass() {
            return self.choice_glass().map(|v| v.rect);
        }
        self.choice_classic(self.choice_menu?.0).map(|g| g.boxr)
    }

    /// A tap while the list is open: a line sets that value; anywhere else just closes it.
    pub(crate) fn choice_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        // A line scrolled partly out of the box is not under the finger there.
        let boxr = self.choice_rect();
        let hit = self.choice_rows().into_iter().position(|(r, _, _)| r.contains(x, y) && boxr.is_some_and(|b| b.contains(x, y)));
        // An empty part of the box does nothing; outside it closes the list.
        if hit.is_none() && self.on_modal(x, y) {
            return;
        }
        let Some((c, _)) = self.choice_menu.take() else { return };
        if let Some(i) = hit {
            self.apply_choice(c, i, db);
        }
    }

    /// The list behind the row LISTED at `idx` (rows the platform leaves out are not counted).
    pub fn listed_choice_at(&self, sec: SettingsSection, idx: usize) -> Option<Choice> {
        self.setting_choice_at(sec, self.listed_row_to_real(sec, idx))
    }

    /// A settings row was tapped: open its list if it has one. True when it did.
    /// `idx` is the row's place in the full page; the row's rect is looked up by where it is listed.
    pub(crate) fn settings_row_choice(&mut self, sec: SettingsSection, idx: usize) -> bool {
        let Some(c) = self.setting_choice_at(sec, idx) else { return false };
        let row = self.settings_row_rect(sec, self.real_row_to_listed(sec, idx));
        self.open_choice(c, row);
        true
    }

    /// Where row `idx` of a settings page is on screen: Classic's rows run full width, 68 dp
    /// high; the glass look's are 60 high inside a card (Appearance's by its own layout).
    pub fn settings_row_rect(&self, sec: SettingsSection, idx: usize) -> Rect {
        if let Some(r) = self.settings_wide_row_rect(sec, idx) {
            return r;
        }
        let d = self.density;
        // The row's top and height on its own page: notes that wrap make a row taller.
        let at = |layout: &[(f32, f32, usize)]| layout.get(idx).map(|&(t, h, _)| (t, h)).unwrap_or((idx as f32 * self.settings_row_h_px(1), self.settings_row_h_px(1)));
        if self.modern() {
            let hb = self.header_bottom() - self.scroll_y;
            let (y, h) = if sec == SettingsSection::Appearance {
                let (y, h) = self.appearance_geom().rows[idx.min(4)];
                (hb + y, h)
            } else {
                let (t, h) = at(&self.settings_sub_layout(sec));
                (hb + glass_parts::PAGE_TOP_DP * d + t, h)
            };
            return Rect::new(self.content_left(), y, self.content_width(), h);
        }
        let head = if sec == SettingsSection::Appearance { self.appearance_head_h() } else { 0.0 };
        let (t, h) = at(&self.settings_sub_layout(sec));
        Rect::new(self.content_left(), self.header_bottom() + head + t - self.scroll_y, self.content_width(), h)
    }

    pub(crate) fn apply_choice(&mut self, c: Choice, i: usize, db: &MangaDb) {
        if matches!(c, Choice::TorrentioStore | Choice::TorrentioUpload) {
            self.apply_torrentio_choice(c, i, db);
            return;
        }
        match c {
            Choice::Language => {
                self.settings.app_language = match i {
                    0 => String::new(),
                    n if n <= LANGUAGES.len() => LANGUAGES[n - 1].0.into(),
                    _ => return,
                };
                self.needs_redraw = true;
            }
            Choice::GlassQuality => {
                self.settings.glass_quality = GlassQuality::ALL[i.min(GlassQuality::ALL.len() - 1)];
                self.needs_redraw = true;
            }
            Choice::LibraryDisplay => self.settings.library_display = LibraryDisplay::ALL[i.min(2)],
            Choice::GridColumns => self.settings.library_columns = COLUMNS[i.min(2)],
            Choice::UiScale => {
                self.set_ui_scale(UI_SCALES[i.min(UI_SCALES.len() - 1)], db);
                return;
            }
            Choice::LibrarySort => {
                if let Some(&v) = LibrarySort::ALL.get(i) {
                    self.settings.library_sort = v;
                }
            }
            Choice::SortDirection => self.settings.library_sort_asc = i == 0,
            Choice::AutoUpdate => {
                self.set_auto_update_hours(AUTO_UPDATE_HOURS[i.min(AUTO_UPDATE_HOURS.len() - 1)], db);
                return;
            }
            Choice::AiringAlertMins => {
                self.settings.airing_alert_mins = AIRING_ALERT_MINS[i.min(AIRING_ALERT_MINS.len() - 1)];
                let _ = db.save_settings(&self.settings);
                self.sync_airing_alerts(db);
                return;
            }
            Choice::SecureDnsMode => {
                self.settings.secure_dns_mode = i.min(2) as u8;
                let _ = db.save_settings(&self.settings);
                self.announce_secure_dns();
                return;
            }
            Choice::SecureDnsProvider => {
                self.settings.secure_dns_provider = i.min(2) as u8;
                let _ = db.save_settings(&self.settings);
                self.announce_secure_dns();
                return;
            }
            Choice::ReaderMode => self.settings.default_reader_mode = MODES[i.min(3)],
            Choice::PageUpscaler => {
                // A pick sets the value directly. Only the greyed entry itself (NVIDIA RTX
                // without its files) opens Add-ons, and then nothing changes.
                let Some(&want) = self.page_upscalers().get(i) else { return };
                if want == "NVIDIA RTX"
                    && let Some(a) = self.feature_blocked(Feature::RtxPages)
                {
                    self.needs_addon(a, db);
                    return;
                }
                self.set_page_upscaler(want, db);
                return;
            }
            Choice::PlayerQuality => self.settings.player_quality = QUALITIES[i.min(4)].to_string(),
            Choice::PlayerSkip => self.settings.player_skip_s = SKIPS[i.min(4)],
            Choice::WatchedPct => self.settings.player_watched_pct = WATCHED[i.min(4)],
            Choice::PlayerUpscaler => {
                let Some(&(want, _)) = self.player_upscalers().get(i) else { return };
                if let Some(a) = Self::upscaler_feature(want).and_then(|f| self.feature_blocked(f)) {
                    self.needs_addon(a, db);
                    return;
                }
                self.settings.player_upscaler = want.to_string();
            }
            Choice::PlayerSmooth => self.settings.player_smooth = SMOOTH[i.min(4)],
            Choice::PlayerSmoothMethod => {
                let Some(&m) = self.smooth_methods().get(i) else { return };
                if m == SmoothMethod::Rtx
                    && let Some(a) = self.feature_blocked(Feature::RtxFrames)
                {
                    self.needs_addon(a, db);
                    return;
                }
                self.settings.player_smooth_method = m;
            }
            Choice::PlayerGivesWay => {
                self.settings.player_gives_way = if i == 1 { crate::model::GiveWay::SmoothMotion } else { crate::model::GiveWay::Sharpness };
            }
            Choice::PlayerOneHand => {
                self.settings.player_one_hand = crate::model::PlayerOneHand::ALL[i.min(crate::model::PlayerOneHand::ALL.len() - 1)];
                self.needs_redraw = true;
            }
            Choice::TranslatePages => {
                self.settings.translate_pages = ui_translate::PAGES_CHOICES[i.min(ui_translate::PAGES_CHOICES.len() - 1)];
            }
            Choice::TranslateKind => {
                let kind = ui_translate::SERVICE_KINDS[i.min(ui_translate::SERVICE_KINDS.len() - 1)];
                if self.settings.translate_kind != kind {
                    self.settings.translate_kind = kind.into();
                    self.settings.translate_checked = false;
                }
            }
            Choice::TranslateEffort => {
                self.settings.translate_effort = ui_translate::EFFORT_CHOICES[i.min(ui_translate::EFFORT_CHOICES.len() - 1)].0.into();
            }
            Choice::TrackAfterMarkRead => {
                self.settings.tracking_after_mark_read = i == 0;
            }
            Choice::AutoBackup => {
                self.set_auto_backup_hours(AUTO_BACKUP_HOURS[i.min(AUTO_BACKUP_HOURS.len() - 1)], db);
                return;
            }
            Choice::AutoBackupKeep => {
                self.set_auto_backup_keep(AUTO_BACKUP_KEEP[i.min(AUTO_BACKUP_KEEP.len() - 1)], db);
                return;
            }
            Choice::CacheLimit => {
                self.set_cache_pool_mb(CACHE_POOL_MB_CHOICES[i.min(CACHE_POOL_MB_CHOICES.len() - 1)], db);
                return;
            }
            Choice::CacheTtl => {
                self.set_cache_ttl_days(CACHE_TTL_DAYS_CHOICES[i.min(CACHE_TTL_DAYS_CHOICES.len() - 1)], db);
                return;
            }
            Choice::DesktopServerCache => {
                let (backend, cap_mb) = match i {
                    0 => ("none", 0),
                    1 => ("disk", 5120),
                    2 => ("disk", 20_480),
                    3 => ("disk", 51_200),
                    4 => {
                        if self.desktop_server.running && !self.desktop_server.dashboard_url.is_empty() {
                            self.cmds.push(AppCmd::OpenInBrowser {
                                url: Secret(self.desktop_server.dashboard_url.clone()),
                            });
                        } else {
                            self.toast(self.tr("Turn on Run Holo Server on this PC first to configure S3 / R2"));
                        }
                        return;
                    }
                    _ => return,
                };
                let hls = if backend == "none" { false } else { self.desktop_server.hls_cache_enabled };
                self.desktop_server.cache_backend = backend.into();
                self.desktop_server.cache_cap_mb = cap_mb;
                self.desktop_server.hls_cache_enabled = hls;
                self.cmds.push(AppCmd::DesktopServer(DesktopServerCmd::Configure {
                    cache_backend: backend.into(),
                    cache_cap_mb: cap_mb,
                    hls_cache_enabled: hls,
                    sync_passphrase: None,
                }));
                return;
            }
            Choice::TorrentioStore | Choice::TorrentioUpload => {}
            Choice::ExtList(row) => {
                self.apply_ext_choice(row, i);
                return;
            }
            Choice::TrackingBlock(t) => {
                self.tracking_block_pick(t, i, db);
                return;
            }
            Choice::TrackingStatus(_) | Choice::TrackingScore(_) | Choice::TrackingDate { .. } => {
                self.tracking_choice_pick(c, i, db);
                return;
            }
            Choice::MigrateTargetLang => {
                let opts = self.migrate_targets_lang_options();
                if let Some((code, _)) = opts.into_iter().nth(i) {
                    self.set_migrate_targets_lang_filter(code);
                }
                return;
            }
        }
        let _ = db.save_settings(&self.settings);
    }
}
