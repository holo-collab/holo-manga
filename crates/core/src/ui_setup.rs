//! The first-start guide: Welcome, Storage, Lists, Languages, Done. The order, what each
//! page does, and where everything on a page sits (drawing and taps share one layout).

use super::ui_auto_backup::percent_decode;
use super::*;

/// How a pasted extension list is getting on.
#[derive(Clone, Debug, PartialEq)]
pub enum ListStatus {
    Empty,
    Loading,
    Loaded,
    Failed(String),
}

/// Something on a guide page that answers a tap or click.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SetupHit {
    Skip,
    Back,
    /// The main button: Set up, Next, or on the last page Start reading.
    Next,
    Restore,
    Look(Look),
    PickFolder,
    ToggleBackups,
    Every(u32),
    KeepLess,
    KeepMore,
    ListBox(MediaKind),
    SearchLang,
    Language(usize),
}

/// One language line on the Languages page.
#[derive(Clone, Debug, PartialEq)]
pub struct SetupLang {
    pub code: String,
    pub name: String,
    pub selected: bool,
    /// The one the phone or computer uses: it carries a note.
    pub hint: bool,
}

/// Hours the three chips on the Storage page set.
pub const SETUP_EVERY: [u32; 3] = [12, 24, 168];
pub const SETUP_FOLDER_NOTE: &str = "Backups go straight into it, your own manga in its local folder.";
pub const SETUP_LISTS_INFO: &str = "Holo Manga doesn't come with any lists. You can add or remove lists later in Browse, Extensions.";

/// The most common languages, in the order the page lists them.
const COMMON_LANGS: [&str; 7] = ["en", "id", "ja", "es", "pt-br", "fr", "de"];
/// Found by the search box, after the common ones.
const MORE_LANGS: [&str; 22] = [
    "ko", "zh-hans", "zh-hant", "it", "ru", "uk", "pl", "tr", "ar", "th", "vi", "ms", "fil", "hi", "nl", "sv", "pt", "es-419", "cs", "hu", "ro", "el",
];

/// An address as `add_repo` keeps it: no spaces around, no closing slash.
fn norm_repo_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// A phone's tree address (`.../tree/primary%3AManga`) as the path it stands for. Only the
/// main storage has a fixed path; an SD card's tree, a plain path or nonsense gives None.
pub fn tree_uri_to_path(uri: &str) -> Option<String> {
    let tree = uri.strip_prefix("content://")?.split("/tree/").nth(1)?;
    let decoded = percent_decode(tree.split('/').next()?);
    let rest = decoded.strip_prefix("primary:")?.trim_matches('/');
    if rest.split('/').any(|seg| seg == "..") {
        return None;
    }
    Some(if rest.is_empty() { "/storage/emulated/0".into() } else { format!("/storage/emulated/0/{rest}") })
}

/// Where everything on the current page sits, in dp-scaled pixels. Content positions are
/// for an unscrolled page; the top band (dots, Skip) and the buttons stay put.
#[derive(Clone, Debug, Default)]
pub struct SetupLayout {
    pub x: f32,
    pub w: f32,
    /// The page's content shows between these two.
    pub view_top: f32,
    pub view_bottom: f32,
    /// Where the content ends (unscrolled).
    pub content_bottom: f32,
    pub dots: Rect,
    pub skip: Option<Rect>,
    pub back: Option<Rect>,
    pub primary: Rect,
    pub secondary: Option<Rect>,
    pub caption_y: f32,
    pub logo: Rect,
    pub title: Rect,
    pub body: Rect,
    pub pick_label: Rect,
    pub looks: [Rect; 2],
    pub look_note: Rect,
    pub folder_card: Rect,
    pub folder_row: Rect,
    pub folder_note: Rect,
    pub backup_card: Rect,
    pub row_auto: Rect,
    pub toggle: Rect,
    pub row_often: Rect,
    pub chips: [Rect; 3],
    pub row_keep: Rect,
    pub keep_less: Rect,
    pub keep_more: Rect,
    pub labels: [Rect; 2],
    pub fields: [Rect; 2],
    pub notes: [Rect; 2],
    pub info: Rect,
    pub search: Rect,
    pub lang_card: Rect,
    pub lang_rows: Vec<Rect>,
}

impl SetupLayout {
    fn zero() -> Rect {
        Rect::new(0.0, 0.0, 0.0, 0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupPage {
    Welcome,
    Storage,
    Lists,
    Languages,
    Done,
}

impl SetupPage {
    pub fn index(self) -> u8 {
        match self {
            SetupPage::Welcome => 0,
            SetupPage::Storage => 1,
            SetupPage::Lists => 2,
            SetupPage::Languages => 3,
            SetupPage::Done => 4,
        }
    }

    pub fn from_index(i: u8) -> Self {
        match i {
            0 => SetupPage::Welcome,
            1 => SetupPage::Storage,
            2 => SetupPage::Lists,
            3 => SetupPage::Languages,
            _ => SetupPage::Done,
        }
    }
}

impl AppState {
    /// At start-up: a first run opens the guide at the page it was left on.
    pub fn show_setup_if_needed(&mut self) {
        if !self.settings.setup_done && !matches!(self.screen, Screen::Setup(_)) {
            self.open_setup(SetupPage::from_index(self.settings.setup_page));
        }
    }

    /// The guide is a root screen: nothing sits under it to go back to.
    fn open_setup(&mut self, page: SetupPage) {
        self.close_inline_search();
        self.lib_sheet_open = false;
        self.back_stack.clear();
        self.screen = Screen::Setup(page);
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        self.refresh_secure_screen();
        self.sync_inline_search();
    }

    fn setup_go(&mut self, page: SetupPage, db: &MangaDb) {
        if page == SetupPage::Languages {
            self.setup_seed_languages();
        }
        self.screen = Screen::Setup(page);
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        self.settings.setup_page = page.index();
        let _ = db.save_settings(&self.settings);
    }

    fn setup_page(&self) -> Option<SetupPage> {
        match self.screen {
            Screen::Setup(p) => Some(p),
            _ => None,
        }
    }

    pub fn setup_next(&mut self, db: &MangaDb) {
        match self.setup_page() {
            Some(SetupPage::Welcome) => self.setup_go(SetupPage::Storage, db),
            Some(SetupPage::Storage) => self.setup_go(SetupPage::Lists, db),
            Some(SetupPage::Lists) => self.setup_go(SetupPage::Languages, db),
            Some(SetupPage::Languages) => self.setup_go(SetupPage::Done, db),
            _ => {}
        }
    }

    /// One page back. On Welcome: the first run leaves the app, a re-run goes back to Settings.
    pub fn setup_back(&mut self, db: &MangaDb) {
        match self.setup_page() {
            Some(SetupPage::Storage) => self.setup_go(SetupPage::Welcome, db),
            Some(SetupPage::Lists) => self.setup_go(SetupPage::Storage, db),
            Some(SetupPage::Languages) => self.setup_go(SetupPage::Lists, db),
            Some(SetupPage::Done) => self.setup_go(SetupPage::Languages, db),
            _ => {}
        }
    }

    /// Skip changes nothing; Welcome and Done have no Skip.
    pub fn setup_skip(&mut self, db: &MangaDb) {
        if matches!(self.setup_page(), Some(SetupPage::Storage | SetupPage::Lists | SetupPage::Languages)) {
            self.setup_next(db);
        }
    }

    pub fn setup_finish(&mut self, db: &MangaDb) {
        self.settings.setup_done = true;
        self.settings.setup_page = 0;
        let _ = db.save_settings(&self.settings);
        self.switch_main_tab(MainTab::Browse, db);
    }

    /// "I already have a backup" on Welcome.
    pub fn setup_restore(&mut self) {
        self.cmds.push(AppCmd::PickBackupToRestore { preset_private: false });
    }

    /// Settings > About > Run setup again.
    pub fn rerun_setup(&mut self, db: &MangaDb) {
        self.setup_lists.clear();
        self.setup_added.clear();
        self.setup_lang_query.clear();
        self.open_setup(SetupPage::Welcome);
        self.settings.setup_page = 0;
        let _ = db.save_settings(&self.settings);
    }

    /// Back on the guide's own pages; true when it handled the press.
    pub(super) fn setup_handle_back(&mut self, db: &MangaDb) -> bool {
        let Some(page) = self.setup_page() else { return false };
        if page != SetupPage::Welcome {
            self.setup_back(db);
        } else if !self.settings.setup_done {
            if !self.desktop {
                self.cmds.push(AppCmd::ExitApp);
            }
        } else {
            self.screen = Screen::Settings;
            self.scroll_y = 0.0;
        }
        true
    }

    /// A finished restore while on Welcome moves the guide on to Languages.
    pub(super) fn setup_after_restore(&mut self, db: &MangaDb) {
        if self.screen == Screen::Setup(SetupPage::Welcome) {
            // The restored languages are the person's own; nothing is ticked on top of them.
            self.settings.setup_langs_seeded = true;
            self.setup_go(SetupPage::Languages, db);
        }
    }
}

const LINE_TITLE: f32 = 34.0;
const LINE_TITLE_BIG: f32 = 36.0;
const LINE_BODY: f32 = 22.0;

impl AppState {
    /// The column the pages are laid in: full width on a phone, a centred strip on a computer.
    pub fn setup_column(&self) -> (f32, f32) {
        let d = self.density;
        let w = (self.width - 40.0 * d).clamp(1.0, 440.0 * d);
        ((self.width - w) * 0.5, w)
    }

    pub fn setup_title(page: SetupPage) -> &'static str {
        match page {
            SetupPage::Welcome => "Welcome to Holo Manga",
            SetupPage::Storage => "Backups and your own files",
            SetupPage::Lists => "Add your sources",
            SetupPage::Languages => "Which languages do you read?",
            SetupPage::Done => "You're all set",
        }
    }

    pub fn setup_body(&self, page: SetupPage) -> String {
        match page {
            SetupPage::Welcome => "Read manga and watch anime from the sites you choose. A few quick steps and you're ready.".into(),
            SetupPage::Storage => "Pick a folder. Holo Manga saves backups there, and reads manga files you put in it yourself. Downloads stay inside the app.".into(),
            SetupPage::Lists => "Holo Manga gets manga and anime through extensions. Extensions come from lists that other people publish. Paste the address of a list you trust.".into(),
            SetupPage::Languages => "Sites and chapters show only these. You can change this later in Settings, Browse.".into(),
            SetupPage::Done => self.setup_summary(),
        }
    }

    /// One line on what the guide set up.
    pub fn setup_summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.settings.auto_backup_folder.is_empty() {
            parts.push(format!("Backups go to {}", backup_folder_label(&self.settings.auto_backup_folder)));
        }
        let lists = self.setup_lists.iter().filter(|(_, _, s)| matches!(s, ListStatus::Loaded | ListStatus::Loading)).count();
        match lists {
            0 => {}
            1 => parts.push("1 extension list added".into()),
            n => parts.push(format!("{n} extension lists added")),
        }
        let names: Vec<String> = self.settings.source_langs.iter().filter(|l| *l != "all").map(|l| language_name(l)).collect();
        match names.len() {
            0 => {}
            1..=3 => parts.push(format!("Reading in {}", names.join(", "))),
            n => parts.push(format!("Reading in {}, {} and {} more", names[0], names[1], n - 2)),
        }
        if parts.is_empty() {
            return "Nothing needed setting up. You can change anything later in Settings.".into();
        }
        format!("{}. You can change any of it later in Settings.", parts.join(". "))
    }

    /// The word under a list box once something has been pasted: text, then whether it is good news.
    pub fn setup_list_note(&self, kind: MediaKind) -> Option<(String, bool)> {
        match self.setup_list_status(kind) {
            ListStatus::Empty => None,
            ListStatus::Loading => Some(("Checking the list...".into(), true)),
            ListStatus::Loaded => Some(("List added. Its extensions are ready in Browse.".into(), true)),
            ListStatus::Failed(why) => Some((why, false)),
        }
    }

    pub fn setup_list_status(&self, kind: MediaKind) -> ListStatus {
        self.setup_lists.iter().find(|(k, _, _)| *k == kind).map(|(_, _, s)| s.clone()).unwrap_or(ListStatus::Empty)
    }

    /// What was pasted in a box (shown in it), empty when nothing was.
    pub fn setup_list_url(&self, kind: MediaKind) -> &str {
        self.setup_lists.iter().find(|(k, _, _)| *k == kind).map(|(_, u, _)| u.as_str()).unwrap_or("")
    }

    /// A list was pasted: it is added the same way as on the extension lists page, and the
    /// box shows how the loading goes.
    pub(super) fn setup_add_list(&mut self, kind: MediaKind, text: String, db: &MangaDb) {
        let url = text.trim().to_string();
        let norm = norm_repo_url(&url);
        // A box holds one address; changing it drops the earlier one, but only a list this
        // guide added itself: one the person already had is never touched.
        if let Some(old) = self.setup_lists.iter().position(|(k, _, _)| *k == kind) {
            let (_, old_url, _) = self.setup_lists.remove(old);
            let old_norm = norm_repo_url(&old_url);
            if old_norm != norm && let Some(i) = self.setup_added.iter().position(|a| *a == old_norm) {
                self.setup_added.remove(i);
                if let Some(r) = self.repos.iter().find(|r| norm_repo_url(&r.url) == old_norm) {
                    let _ = db.remove_repo(r.id);
                    self.repos = db.list_repos().unwrap_or_default();
                }
            }
        }
        let looks_ok = (url.starts_with("https://") || url.starts_with("http://")) && !url.contains(char::is_whitespace);
        if !looks_ok {
            let why = "That doesn't look like a web address. It should start with https://".to_string();
            self.setup_lists.push((kind, url, ListStatus::Failed(why)));
            return;
        }
        if !self.repos.iter().any(|r| norm_repo_url(&r.url) == norm) && !self.setup_added.contains(&norm) {
            self.setup_added.push(norm);
        }
        self.on_prompt_result(PROMPT_ADD_REPO, url.clone(), db);
        self.setup_lists.push((kind, url, ListStatus::Loading));
    }

    /// The list at `url` arrived (`None`) or could not be fetched (`Some(reason)`): the box
    /// holding that address takes the answer; other addresses are none of the guide's business.
    pub fn on_setup_repo_loaded(&mut self, url: &str, err: Option<String>) {
        let norm = norm_repo_url(url);
        let Some(entry) = self.setup_lists.iter_mut().find(|(_, u, s)| *s == ListStatus::Loading && norm_repo_url(u) == norm) else { return };
        entry.2 = match err {
            None => ListStatus::Loaded,
            Some(e) => {
                let e: String = e.trim().chars().take(70).collect();
                ListStatus::Failed(format!("Couldn't load that list ({e}). Tap the box to try another address."))
            }
        };
        self.needs_redraw = true;
    }

    /// The Storage page's folder pick: backups go in the folder itself, your own manga in a
    /// `local` folder inside it.
    pub fn on_setup_folder(&mut self, folder: &str, db: &MangaDb) {
        if folder.is_empty() {
            return;
        }
        self.settings.auto_backup_folder = folder.to_string();
        let base = if folder.starts_with("content://") { tree_uri_to_path(folder) } else { Some(folder.trim_end_matches('/').to_string()) };
        if let Some(base) = base {
            let local = format!("{base}/local");
            // A computer makes the folder. A phone only does when its parent is there and
            // the app may write to it; otherwise the folder is made when the first manga goes in.
            if self.desktop {
                let _ = std::fs::create_dir_all(&local);
            } else if std::path::Path::new(&base).is_dir() {
                let _ = std::fs::create_dir(&local);
            }
            self.set_local_dir(local, db);
        }
        let _ = db.save_settings(&self.settings);
        self.toast(format!("Backups go to {}", backup_folder_label(folder)));
        self.announce_auto_backup();
    }

    /// First time on the Languages page: the phone's language and English are ticked.
    fn setup_seed_languages(&mut self) {
        if self.settings.setup_langs_seeded {
            return;
        }
        self.settings.setup_langs_seeded = true;
        for code in [self.system_lang.clone(), "en".to_string()] {
            if !self.settings.source_langs.iter().any(|l| l.eq_ignore_ascii_case(&code)) {
                self.settings.source_langs.push(code);
            }
        }
        self.langs_changed = true;
        self.ext_view_cache = None;
    }

    /// The Languages page's lines: the phone's language first, then English, then the common
    /// ones; a search looks through a longer list.
    pub fn setup_language_options(&self) -> Vec<SetupLang> {
        let sys = self.system_lang.to_ascii_lowercase();
        let mut codes: Vec<&str> = vec![sys.as_str()];
        codes.extend(COMMON_LANGS);
        let q = self.setup_lang_query.trim().to_lowercase();
        if !q.is_empty() {
            codes.extend(MORE_LANGS);
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut out = Vec::new();
        for c in codes {
            if seen.contains(&c) {
                continue;
            }
            seen.push(c);
            let name = language_name(c);
            if !q.is_empty() && !(name.to_lowercase().contains(&q) || c == q) {
                continue;
            }
            out.push(SetupLang {
                selected: self.settings.source_langs.iter().any(|l| l.eq_ignore_ascii_case(c)),
                hint: c == sys,
                code: c.to_string(),
                name,
            });
        }
        out
    }

    /// Everything on the current page. The text sizes that decide how tall a paragraph is come
    /// from `setup_lines`, which the drawing keeps up to date from the real text widths.
    pub fn setup_layout(&self) -> SetupLayout {
        let roomy = self.setup_layout_with(false);
        if roomy.content_bottom <= roomy.view_bottom {
            return roomy;
        }
        // A short window: the gaps between things shrink so that as much as possible shows
        // without scrolling.
        self.setup_layout_with(true)
    }

    fn setup_layout_with(&self, tight: bool) -> SetupLayout {
        let g = |v: f32| if tight { v * 0.3 } else { v };
        let page = self.setup_page().unwrap_or(SetupPage::Welcome);
        let d = self.density;
        let (x, w) = self.setup_column();
        let z = SetupLayout::zero();
        let mut l = SetupLayout { x, w, ..Default::default() };
        let lines = |i: usize| self.setup_lines[i].max(1) as f32;
        let has_skip = matches!(page, SetupPage::Storage | SetupPage::Lists | SetupPage::Languages);
        let top = self.top_ins + 20.0 * d;
        let row_h = if has_skip { 34.0 * d } else { 4.0 * d };
        let skip_w = 64.0 * d;
        if has_skip {
            l.dots = Rect::new(x, top + 15.0 * d, w - skip_w - 12.0 * d, 4.0 * d);
            l.skip = Some(Rect::new(x + w - skip_w, top, skip_w, row_h));
        } else {
            l.dots = Rect::new(x, top, w, 4.0 * d);
        }
        l.view_top = top + row_h;

        // The buttons along the bottom.
        let bottom = self.height - self.bot_ins - 24.0 * d;
        // The main button's height follows the look (Modern 48, Classic 54); the gaps do not.
        let bh = ui_parts::button_h_dp(ui_parts::ButtonSize::Main, self.modern()) * d;
        let foot_h = if page == SetupPage::Welcome { 2.0 * bh + 35.0 * d } else { bh };
        let foot = bottom - foot_h;
        l.view_bottom = foot - 8.0 * d;
        match page {
            SetupPage::Welcome => {
                l.primary = Rect::new(x, foot, w, bh);
                l.secondary = Some(Rect::new(x, foot + bh + 10.0 * d, w, bh));
                l.caption_y = foot + 2.0 * bh + 20.0 * d;
            }
            SetupPage::Done => l.primary = Rect::new(x, foot, w, bh),
            _ => {
                l.back = Some(Rect::new(x, foot, bh, bh));
                l.primary = Rect::new(x + bh + 10.0 * d, foot, w - bh - 10.0 * d, bh);
            }
        }

        // Content, from the top.
        let big = matches!(page, SetupPage::Welcome | SetupPage::Done);
        let mut y = l.view_top;
        if big {
            y += g(44.0) * d;
            l.logo = Rect::new(x, y, 64.0 * d, 64.0 * d);
            y += 64.0 * d + g(20.0) * d;
        } else {
            y += g(36.0) * d;
        }
        let title_lh = if big { LINE_TITLE_BIG } else { LINE_TITLE } * d;
        l.title = Rect::new(x, y, w, lines(0) * title_lh);
        y += l.title.h + 10.0 * d;
        l.body = Rect::new(x, y, w, lines(1) * LINE_BODY * d);
        y = l.body.y + l.body.h;
        match page {
            SetupPage::Welcome => {
                y += g(28.0) * d;
                l.pick_label = Rect::new(x, y, w, 15.0 * d);
                y += 15.0 * d + 10.0 * d;
                let cw = (w - 12.0 * d) * 0.5;
                l.looks = [Rect::new(x, y, cw, 145.0 * d), Rect::new(x + cw + 12.0 * d, y, cw, 145.0 * d)];
                y += 145.0 * d + 10.0 * d;
                l.look_note = Rect::new(x, y, w, 16.0 * d);
                y += 16.0 * d;
            }
            SetupPage::Storage => {
                y += g(24.0) * d;
                l.folder_row = Rect::new(x, y, w, 68.0 * d);
                let note_h = 22.0 * d + lines(2) * 18.0 * d;
                l.folder_note = Rect::new(x, y + 69.0 * d, w, note_h);
                l.folder_card = Rect::new(x, y, w, 69.0 * d + note_h);
                y += l.folder_card.h + g(14.0) * d;
                let c0 = y;
                l.row_auto = Rect::new(x, y, w, 66.0 * d);
                l.toggle = Rect::new(x + w - 16.0 * d - 46.0 * d, y + 19.0 * d, 46.0 * d, 28.0 * d);
                y += 67.0 * d;
                l.row_often = Rect::new(x, y, w, 88.0 * d);
                let mut cx = x + 16.0 * d;
                for (i, hours) in SETUP_EVERY.iter().enumerate() {
                    let cw = auto_backup_label(*hours).chars().count() as f32 * 6.7 * d + 28.0 * d;
                    l.chips[i] = Rect::new(cx, y + 42.0 * d, cw, 32.0 * d);
                    cx += cw + 8.0 * d;
                }
                y += 89.0 * d;
                l.row_keep = Rect::new(x, y, w, 66.0 * d);
                let by = y + 16.0 * d;
                l.keep_more = Rect::new(x + w - 16.0 * d - 34.0 * d, by, 34.0 * d, 34.0 * d);
                l.keep_less = Rect::new(l.keep_more.x - 68.0 * d, by, 34.0 * d, 34.0 * d);
                y += 66.0 * d;
                l.backup_card = Rect::new(x, c0, w, y - c0);
            }
            SetupPage::Lists => {
                y += g(26.0) * d;
                for i in 0..2 {
                    l.labels[i] = Rect::new(x, y, w, 17.0 * d);
                    y += 17.0 * d + 8.0 * d;
                    l.fields[i] = Rect::new(x, y, w, 50.0 * d);
                    y += 50.0 * d;
                    let kind = if i == 0 { MediaKind::Manga } else { MediaKind::Anime };
                    if self.setup_list_note(kind).is_some() {
                        l.notes[i] = Rect::new(x, y + 8.0 * d, w, lines(3) * 16.0 * d);
                        y += 8.0 * d + l.notes[i].h;
                    } else {
                        l.notes[i] = Rect::new(x, y, w, 0.0);
                    }
                    y += g(22.0) * d;
                }
                l.info = Rect::new(x, y, w, 28.0 * d + lines(2) * 19.0 * d);
                y += l.info.h;
            }
            SetupPage::Languages => {
                y += g(20.0) * d;
                l.search = Rect::new(x, y, w, 40.0 * d);
                y += 40.0 * d + g(14.0) * d;
                let rows = self.setup_language_options().len().max(1);
                let c0 = y;
                for i in 0..rows {
                    l.lang_rows.push(Rect::new(x, y + i as f32 * 45.0 * d, w, 44.0 * d));
                }
                y += rows as f32 * 45.0 * d - d;
                l.lang_card = Rect::new(x, c0, w, y - c0);
            }
            SetupPage::Done => {}
        }
        let _ = z;
        l.content_bottom = y + if tight { 0.0 } else { 8.0 * d };
        l
    }

    /// Every spot on the page that answers a tap, in screen positions: the content is moved by
    /// the scroll and cut to what shows, the top band and the buttons stay where they are.
    pub fn setup_hits(&self) -> Vec<(Rect, SetupHit)> {
        let Some(page) = self.setup_page() else { return Vec::new() };
        let l = self.setup_layout();
        let mut out: Vec<(Rect, SetupHit)> = Vec::new();
        if let Some(r) = l.skip {
            out.push((r, SetupHit::Skip));
        }
        if let Some(r) = l.back {
            out.push((r, SetupHit::Back));
        }
        if let Some(r) = l.secondary {
            out.push((r, SetupHit::Restore));
        }
        out.push((l.primary, SetupHit::Next));
        let dy = -self.scroll_y;
        let mut put = |r: Rect, h: SetupHit| {
            let (y0, y1) = ((r.y + dy).max(l.view_top), (r.y + dy + r.h).min(l.view_bottom));
            if y1 > y0 {
                out.push((Rect::new(r.x, y0, r.w, y1 - y0), h));
            }
        };
        match page {
            SetupPage::Welcome => {
                put(l.looks[0], SetupHit::Look(Look::Classic));
                put(l.looks[1], SetupHit::Look(Look::Modern));
            }
            SetupPage::Storage => {
                put(l.folder_row, SetupHit::PickFolder);
                put(l.toggle, SetupHit::ToggleBackups);
                for (r, h) in l.chips.iter().zip(SETUP_EVERY) {
                    put(*r, SetupHit::Every(h));
                }
                put(l.keep_less, SetupHit::KeepLess);
                put(l.keep_more, SetupHit::KeepMore);
            }
            SetupPage::Lists => {
                put(l.fields[0], SetupHit::ListBox(MediaKind::Manga));
                put(l.fields[1], SetupHit::ListBox(MediaKind::Anime));
            }
            SetupPage::Languages => {
                put(l.search, SetupHit::SearchLang);
                if !self.setup_language_options().is_empty() {
                    for (i, r) in l.lang_rows.iter().enumerate() {
                        put(*r, SetupHit::Language(i));
                    }
                }
            }
            SetupPage::Done => {}
        }
        out
    }

    pub(super) fn setup_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some((_, hit)) = self.setup_hits().into_iter().find(|(r, _)| r.contains(x, y)) else { return };
        self.setup_do(hit, db);
    }

    fn setup_do(&mut self, hit: SetupHit, db: &MangaDb) {
        match hit {
            SetupHit::Skip => self.setup_skip(db),
            SetupHit::Back => self.setup_back(db),
            SetupHit::Next => {
                if self.setup_page() == Some(SetupPage::Done) {
                    self.setup_finish(db);
                } else {
                    self.setup_next(db);
                }
            }
            SetupHit::Restore => self.setup_restore(),
            SetupHit::Look(look) => self.set_look(look, db),
            SetupHit::PickFolder => self.cmds.push(AppCmd::PickAutoBackupFolder),
            SetupHit::ToggleBackups => {
                let hours = if self.settings.auto_backup_hours == 0 { 24 } else { 0 };
                self.setup_set_backup_hours(hours, db);
            }
            SetupHit::Every(hours) => self.setup_set_backup_hours(hours, db),
            SetupHit::KeepLess | SetupHit::KeepMore => {
                let cur = AUTO_BACKUP_KEEP.iter().position(|&k| k == self.settings.auto_backup_keep).unwrap_or(1);
                let next = if hit == SetupHit::KeepMore { (cur + 1).min(AUTO_BACKUP_KEEP.len() - 1) } else { cur.saturating_sub(1) };
                self.settings.auto_backup_keep = AUTO_BACKUP_KEEP[next];
                let _ = db.save_settings(&self.settings);
                self.announce_auto_backup();
            }
            SetupHit::ListBox(kind) => {
                let (code, title, hint) = match kind {
                    MediaKind::Manga => (PROMPT_SETUP_MANGA_LIST, "Manga list", "Paste a manga list address"),
                    MediaKind::Anime => (PROMPT_SETUP_ANIME_LIST, "Anime list", "Paste an anime list address"),
                };
                let initial = self.setup_list_url(kind).to_string();
                self.cmds.push(AppCmd::ShowTextPrompt { kind: code, title: title.into(), hint: hint.into(), initial });
            }
            SetupHit::SearchLang => self.cmds.push(AppCmd::ShowTextPrompt {
                kind: PROMPT_SETUP_LANG_SEARCH,
                title: "Find a language".into(),
                hint: "Find a language".into(),
                initial: self.setup_lang_query.clone(),
            }),
            SetupHit::Language(i) => {
                if let Some(o) = self.setup_language_options().get(i) {
                    let code = o.code.clone();
                    self.toggle_language(Some(&code), db);
                }
            }
        }
    }

    /// Switches automatic backups on (daily unless told otherwise) or off. Without a folder
    /// yet, switching them on asks for one.
    fn setup_set_backup_hours(&mut self, hours: u32, db: &MangaDb) {
        self.settings.auto_backup_hours = hours;
        let _ = db.save_settings(&self.settings);
        if hours > 0 && self.settings.auto_backup_folder.is_empty() {
            self.toast("Pick the folder the backups go in");
            self.cmds.push(AppCmd::PickAutoBackupFolder);
        }
        self.announce_auto_backup();
    }
}
