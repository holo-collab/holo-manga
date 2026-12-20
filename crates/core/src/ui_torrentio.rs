//! The Torrentio add-on inside the app: its small settings page (reached only from its row on
//! the Add-ons page, and only while it is downloaded), the notice shown once the first time
//! one of its sources is opened, and what removing it does. Everything here is dead while the
//! add-on is not on the device: the page has no rows, the notice cannot open, nothing is sent.

use super::glass_parts as gp;
use super::*;

/// What the store limit list offers, GB.
pub const STORE_GB: [u32; 5] = [2, 5, 10, 20, 50];
/// What the upload limit list offers, KB a second; 0 is "No limit".
pub const UP_KBPS: [u32; 5] = [100, 500, 1000, 5000, 0];
/// The words of the first-use notice. Plain, and nothing beyond what they say.
#[cfg(not(feature = "appstore"))]
pub const TORRENTIO_NOTICE_TITLE: &str = "Playing from torrents";
#[cfg(feature = "appstore")]
pub const TORRENTIO_NOTICE_TITLE: &str = "";
#[cfg(not(feature = "appstore"))]
pub const TORRENTIO_NOTICE_TEXT: &str = "Videos come from other people's devices, and while you watch, yours shares the parts it has with them. Others can see your internet address while you watch. What you may download depends on where you live.";
#[cfg(feature = "appstore")]
pub const TORRENTIO_NOTICE_TEXT: &str = "";
pub const TORRENTIO_NOTICE_OK: &str = "OK";
/// The longest a notice runs, lines.
const NOTICE_MAX_LINES: usize = 9;
/// How wide a letter of the notice's words is taken to be, dp (the body words, with room for
/// a line that breaks early).
const NOTICE_LETTER_DP: f32 = 9.0;

/// The rows of the page, in order (the phone's "Use mobile data" sits third).
const ROW_STORE: usize = 0;
const ROW_UPLOAD: usize = 1;

/// The host a pasted link names, and nothing of its path or options.
pub(crate) fn link_host(link: &str) -> String {
    let rest = link.trim().split_once("://").map_or(link.trim(), |(_, r)| r);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = auth.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("");
    if host.is_empty() { "Torrentio".to_string() } else { host.to_string() }
}

/// A link from Torrentio's own configure page (the add-on keeps only these).
fn is_torrentio_link(s: &str) -> bool {
    #[cfg(feature = "appstore")]
    {
        let _ = s;
        false
    }
    #[cfg(not(feature = "appstore"))]
    {
        ["stremio://torrentio.strem.fun/", "https://torrentio.strem.fun/"].iter().any(|p| s.starts_with(p))
    }
}

impl AppState {
    /// How much kept videos may take, GB: the choice, or this device's own default.
    pub fn torrentio_store_gb(&self) -> u32 {
        match self.settings.torrentio_store_gb {
            0 => if self.desktop { 20 } else { 5 },
            n => n,
        }
    }

    /// The settings as the add-on takes them (`POST /settings`). The host sends them when the
    /// add-on starts and whenever this is asked for again; a phone alone has "mobile data".
    pub fn torrentio_settings_cmd(&self) -> AppCmd {
        AppCmd::TorrentioSettings {
            store_limit_bytes: self.torrentio_store_gb() as u64 * 1_000_000_000,
            up_limit_bps: self.settings.torrentio_up_kbps as u64 * 1000,
            mobile_data: !self.desktop && self.settings.torrentio_mobile_data,
            torrentio_base: self.settings.torrentio_link.clone(),
        }
    }

    /// Tells the host the settings as they are now (only while the add-on is here).
    pub(crate) fn send_torrentio_settings(&mut self) {
        if self.torrentio_ready {
            let c = self.torrentio_settings_cmd();
            self.cmds.push(c);
        }
    }

    /// The Settings button on the add-on's row. False (and nothing opens) while it is missing.
    pub fn open_torrentio_settings(&mut self) -> bool {
        if cfg!(feature = "appstore") || !self.torrentio_ready {
            return false;
        }
        self.push_screen(Screen::SettingsSub(SettingsSection::Torrentio));
        true
    }

    /// The page's rows: the name, the grey line, the end. Empty while the add-on is missing.
    pub(crate) fn torrentio_rows(&self) -> Vec<(&'static str, String, SetRowKind)> {
        if cfg!(feature = "appstore") || !self.torrentio_ready {
            return Vec::new();
        }
        let s = &self.settings;
        let mut rows = vec![
            ("Video storage", String::new(), SetRowKind::Value(format!("{} GB", self.torrentio_store_gb()))),
            (
                "Upload speed",
                String::new(),
                SetRowKind::Value(if s.torrentio_up_kbps == 0 { "No limit".to_string() } else { format!("{} KB/s", s.torrentio_up_kbps) }),
            ),
        ];
        if !self.desktop {
            rows.push(("Use mobile data", String::new(), SetRowKind::Toggle(s.torrentio_mobile_data)));
        }
        let (note, end) = if s.torrentio_link.is_empty() {
            (String::new(), "Not set")
        } else {
            // The link can carry a key of the person's: only where it comes from is shown.
            (format!("From {}", link_host(&s.torrentio_link)), "Set")
        };
        rows.push(("Torrentio link", note, SetRowKind::Value(end.into())));
        rows.extend(self.tio_language_rows());
        rows
    }

    /// The list behind a row of the page.
    pub(crate) fn torrentio_choice_at(&self, idx: usize) -> Option<Choice> {
        if !self.torrentio_ready {
            return None;
        }
        match idx {
            ROW_STORE => Some(Choice::TorrentioStore),
            ROW_UPLOAD => Some(Choice::TorrentioUpload),
            _ => None,
        }
    }

    pub(crate) fn torrentio_choice_options(&self, c: Choice) -> (Vec<String>, usize) {
        match c {
            Choice::TorrentioStore => (STORE_GB.iter().map(|n| format!("{n} GB")).collect(), STORE_GB.iter().position(|n| *n == self.torrentio_store_gb()).unwrap_or(0)),
            _ => (
                UP_KBPS.iter().map(|n| if *n == 0 { "No limit".to_string() } else { format!("{n} KB/s") }).collect(),
                UP_KBPS.iter().position(|n| *n == self.settings.torrentio_up_kbps).unwrap_or(1),
            ),
        }
    }

    /// A pick from one of the two lists: kept, and sent to the add-on at once.
    pub(crate) fn apply_torrentio_choice(&mut self, c: Choice, i: usize, db: &MangaDb) {
        match c {
            Choice::TorrentioStore => self.settings.torrentio_store_gb = STORE_GB[i.min(4)],
            _ => self.settings.torrentio_up_kbps = UP_KBPS[i.min(4)],
        }
        let _ = db.save_settings(&self.settings);
        self.send_torrentio_settings();
    }

    /// A tap on a row that has no list: the switch, or the link.
    pub(crate) fn on_torrentio_row(&mut self, idx: usize, db: &MangaDb) {
        let Some((title, _, _)) = self.torrentio_rows().into_iter().nth(idx) else { return };
        if self.on_language_row(title) {
            return;
        }
        match title {
            "Use mobile data" => {
                self.settings.torrentio_mobile_data = !self.settings.torrentio_mobile_data;
                let _ = db.save_settings(&self.settings);
                self.send_torrentio_settings();
            }
            "Torrentio link" => self.cmds.push(AppCmd::ShowTextPrompt {
                kind: PROMPT_TORRENTIO_LINK,
                title: self.tr("Torrentio link").into(),
                hint: "stremio://torrentio.strem.fun/...".into(),
                initial: self.settings.torrentio_link.clone(),
            }),
            _ => {}
        }
    }

    /// The pasted link: only Torrentio's own is kept; an empty answer puts the defaults back.
    pub(crate) fn on_torrentio_link(&mut self, text: &str, db: &MangaDb) {
        let t = text.trim();
        if !t.is_empty() && !is_torrentio_link(t) {
            self.toast(self.tr("That is not a link from Torrentio's configure page"));
            return;
        }
        self.settings.torrentio_link = t.to_string();
        let _ = db.save_settings(&self.settings);
        self.send_torrentio_settings();
    }

    /// The add-on is gone: its page, notice and settings go with it. (What the user saved
    /// from it stays in the Library.) Where the page was open, Back-to-Add-ons.
    pub(crate) fn torrentio_gone(&mut self) {
        self.torrentio_notice = false;
        if matches!(self.screen, Screen::SettingsSub(SettingsSection::Torrentio)) {
            self.choice_menu = None;
            self.close_jump_list();
            match self.back_stack.pop() {
                Some((s, y)) => {
                    self.screen = s;
                    self.scroll_y = y;
                }
                None => self.screen = Screen::Addons,
            }
        }
    }

    /// Deleted on purpose: its settings go too (the add-on's own folder went with the videos).
    pub(crate) fn torrentio_settings_forgotten(&mut self) {
        let s = &mut self.settings;
        s.torrentio_store_gb = 0;
        s.torrentio_up_kbps = 500;
        s.torrentio_mobile_data = false;
        s.torrentio_link.clear();
        s.torrentio_show_langs.clear();
        s.torrentio_sound_lang.clear();
        s.torrentio_sub_lang.clear();
        // The database is told with the next save the host makes after this turn.
        self.settings_unsaved = true;
    }

    // ---- the first-use notice ----

    /// A source of the add-on was opened: the notice, the first time only.
    pub(crate) fn maybe_show_torrentio_notice(&mut self, source_id: i64) {
        if self.torrentio_ready && is_torrentio_source(source_id) && !self.settings.torrentio_notice_seen {
            self.torrentio_notice = true;
        }
    }

    /// The notice's box and its one button, drawn as every alert is.
    pub fn torrentio_notice_rects(&self) -> Option<(Rect, Rect)> {
        if !self.torrentio_notice {
            return None;
        }
        let d = self.density;
        let (x0, w) = self.question_window();
        let lines = self.dialog_lines_at(TORRENTIO_NOTICE_TEXT, self.question_room_dp(), NOTICE_MAX_LINES, NOTICE_LETTER_DP);
        let (top, room) = self.question_area();
        let (b, ok) = gp::dialog_one_in(w, room, lines, d, self.box_btn_pad_dp());
        Some((Rect::new(b.x + x0, b.y + top, b.w, b.h), Rect::new(ok.x + x0, ok.y + top, ok.w, ok.h)))
    }

    /// The lines the notice's words may use (the drawing wraps to the same number).
    pub fn torrentio_notice_lines() -> usize {
        NOTICE_MAX_LINES
    }

    /// OK, or Back: it is read, and never shown again.
    pub(crate) fn close_torrentio_notice(&mut self, db: &MangaDb) {
        if std::mem::take(&mut self.torrentio_notice) && !self.settings.torrentio_notice_seen {
            self.settings.torrentio_notice_seen = true;
            let _ = db.save_settings(&self.settings);
        }
    }

    /// A tap while the notice is up: only its button closes it; the empty part of the box
    /// does nothing; outside the box closes it too.
    pub(crate) fn torrentio_notice_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some((b, ok)) = self.torrentio_notice_rects() else { return };
        if b.contains(x, y) && !ok.contains(x, y) {
            return;
        }
        self.close_torrentio_notice(db);
    }
}
