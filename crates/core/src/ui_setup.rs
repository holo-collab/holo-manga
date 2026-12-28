//! The first-start guide: Welcome, Storage, Lists, Languages, Done. The order, what each
//! page does, and where everything on a page sits (drawing and taps share one layout).

use super::ui_auto_backup::percent_decode;
use super::*;

#[cfg(not(feature = "appstore"))]
pub const OFFICIAL_LIST: &str = "https://raw.githubusercontent.com/holo-collab/holo-ext-convert-js/repo/index.json";
#[cfg(feature = "appstore")]
pub const OFFICIAL_LIST: &str = "";
#[cfg(not(feature = "appstore"))]
pub const OFFICIAL_ADULT_LIST: &str = "https://raw.githubusercontent.com/holo-collab/holo-ext-convert-js/repo/index-adult.json";
#[cfg(feature = "appstore")]
pub const OFFICIAL_ADULT_LIST: &str = "";
pub const OFFICIAL_LIST_LABEL: &str = "Add official list";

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
    /// The main button: Get started, Next, or on the last page Open Browse (Add a list).
    Next,
    /// "I have a backup" on Welcome.
    Restore,
    /// The last page's second button: finish in the Library.
    GoLibrary,
    /// The restore result's second button: on to the languages.
    Continue,
    /// The restore result's main button: install the sites the backup needs.
    InstallRestored,
    /// Welcome's look cards.
    Look(Look),
    AppLanguage,
    /// "Read my own files": pick a folder of manga on this device.
    OwnFiles,
    PickFolder,
    ToggleBackups,
    Every(u32),
    KeepLess,
    KeepMore,
    ListBox(MediaKind),
    OfficialList,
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

/// How many pages the step line counts: Welcome, Storage, Lists, Languages and Done.
pub const SETUP_STEPS: u8 = 5;

/// The mark at the end of a row on the last page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoneMark {
    /// Set up: a ring with a check.
    Check,
    /// Something is still loading: a spinner.
    Spinner,
    /// Nothing set up here: an empty ring.
    Empty,
}

/// One row of the last page: what was set up, said honestly.
#[derive(Clone, Debug, PartialEq)]
pub struct SetupDoneRow {
    pub title: &'static str,
    pub desc: String,
    pub mark: DoneMark,
}

/// What a restored backup brought back (the restore's own counts), and how many sites the
/// restored titles need that are not installed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SetupRestored {
    pub manga: usize,
    pub anime: usize,
    pub categories: usize,
    pub sites: usize,
    /// The source ids those sites are, so the install can look for them in the lists.
    pub needed: Vec<i64>,
    /// What the install button did, said on the page.
    pub status: Option<String>,
    /// Live extension install progress triggered by "Install all" on the Restored page.
    pub install_total: usize,
    pub install_done: usize,
    pub install_failed: usize,
    pub install_pkgs: Vec<String>,
    pub install_current: String,
    pub pending_install: bool,
    pub missing_sites: usize,
    pub already_sites: usize,
}

impl SetupRestored {
    pub fn is_installing(&self) -> bool {
        self.pending_install || (self.install_total > 0 && self.install_done + self.install_failed < self.install_total)
    }

    pub fn install_finished(&self) -> bool {
        !self.pending_install && self.install_total > 0 && self.install_done + self.install_failed >= self.install_total
    }

    pub fn show_progress_card(&self) -> bool {
        self.pending_install || self.install_total > 0
    }
}

/// How many extension lists are added, still loading, or failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListCounts {
    pub added: usize,
    pub loading: usize,
    pub failed: usize,
}

/// Free space as the phone's own settings say it: "48 GB", or "900 MB" under a gigabyte.
pub fn free_text(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{} GB", (bytes as f64 / 1e9).round() as u64)
    } else {
        format!("{} MB", (bytes as f64 / 1e6).round() as u64)
    }
}

/// Bytes free on the disk `path` is on; None where that cannot be asked.
pub fn disk_free_bytes(path: &str) -> Option<u64> {
    #[cfg(unix)]
    {
        let c = std::ffi::CString::new(path).ok()?;
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a valid C string and `st` a zeroed statvfs the call fills in.
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return None;
        }
        Some(st.f_bavail as u64 * st.f_frsize as u64)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// Hours the three chips on the Storage page set.
pub const SETUP_EVERY: [u32; 3] = [12, 24, 168];

/// The most common languages, in the order the page lists them.
const COMMON_LANGS: [&str; 7] = ["en", "id", "ja", "es", "pt-br", "fr", "de"];
/// Found by the search box, after the common ones.
const MORE_LANGS: [&str; 22] = [
    "ko", "zh-hans", "zh-hant", "it", "ru", "uk", "pl", "tr", "ar", "th", "vi", "ms", "fil", "hi", "nl", "sv", "pt", "es-419", "cs", "hu", "ro", "el",
];

/// An address as `add_repo` keeps it: no spaces around, no closing slash.
pub(super) fn norm_repo_url(url: &str) -> String {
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
    /// "Step N of 5", centred over the dots.
    pub counter: Rect,
    pub dots: Rect,
    pub skip: Option<Rect>,
    /// The main button (48; Classic 54).
    pub primary: Rect,
    /// The second button (44; Classic 40): I have a backup, Back, Go to Library, Continue.
    pub secondary: Option<Rect>,
    /// A third button under the second (Read my own files, when no list was added).
    pub tertiary: Option<Rect>,
    /// Welcome's two look cards.
    pub looks: [Rect; 2],
    pub app_language: Rect,
    pub title: Rect,
    pub body: Rect,
    /// Live extension install progress card on `SetupPage::Restored` (zero-height when idle).
    pub restored_card: Rect,
    /// The last page's card of three rows, each row, and the note under it.
    pub done_card: Rect,
    pub done_rows: [Rect; 3],
    pub done_note: Rect,
    pub folder_card: Rect,
    pub folder_row: Rect,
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
    pub official_list: Option<Rect>,
    pub notes: [Rect; 2],
    pub search: Rect,
    pub lang_card: Rect,
    pub lang_rows: Vec<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupPage {
    Welcome,
    Storage,
    Lists,
    Languages,
    Done,
    /// After a backup is restored from Welcome: what came back. Not one of the steps.
    Restored,
}

impl SetupPage {
    /// The page's number as it is saved: leaving the app on the restore result resumes on
    /// Languages, the page after it.
    pub fn index(self) -> u8 {
        match self {
            SetupPage::Welcome => 0,
            SetupPage::Storage => 1,
            SetupPage::Lists => 2,
            SetupPage::Languages | SetupPage::Restored => 3,
            SetupPage::Done => 4,
        }
    }

    /// The step the line "Step N of 5" names (None on the restore result).
    pub fn step(self) -> Option<u8> {
        match self {
            SetupPage::Restored => None,
            p => Some(p.index() + 1),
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
            let page = SetupPage::from_index(self.settings.setup_page);
            // A page this platform has no steps for (left on it by another platform's guide) opens the next.
            let page = if page == SetupPage::Storage && !self.setup_steps().contains(&page) { SetupPage::Lists } else { page };
            self.open_setup(page);
            self.setup_resume_lists();
        }
    }

    /// The guide was left and the app opened again: the lists saved meanwhile are in the
    /// database, but their extensions are not kept between runs. They are asked once more, and
    /// the last page counts them as the answers come (the guide's own boxes are not touched).
    fn setup_resume_lists(&mut self) {
        self.setup_resumed.clear();
        for repo in self.repos.clone() {
            self.setup_resumed.push((repo.url.clone(), ListStatus::Loading));
            self.request_repo_list(repo.url);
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
        if page == SetupPage::Done {
            // Asked once, as the last page opens, never while it is drawn.
            self.setup_free_bytes = self.setup_storage_path().and_then(|p| disk_free_bytes(&p));
        }
        self.screen = Screen::Setup(page);
        self.refresh_secure_screen();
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

    /// The steps this platform has: the backups-and-own-files page is left out where there are no
    /// timed backups to set up.
    pub fn setup_steps(&self) -> Vec<SetupPage> {
        let mut v = vec![SetupPage::Welcome];
        if !self.platform_lacks.contains(&crate::ui::Lacks::BackgroundBackup) && !self.platform_lacks.contains(&crate::ui::Lacks::SetupStorage) {
            v.push(SetupPage::Storage);
        }
        v.extend([SetupPage::Lists, SetupPage::Languages, SetupPage::Done]);
        v
    }

    /// "Step N of M" for a page: its place among the steps there are here.
    pub fn setup_step_of(&self, page: SetupPage) -> Option<(u8, u8)> {
        let steps = self.setup_steps();
        page.step()?;
        let at = steps.iter().position(|p| *p == page)?;
        Some((at as u8 + 1, steps.len() as u8))
    }

    pub fn setup_next(&mut self, db: &MangaDb) {
        match self.setup_page() {
            Some(SetupPage::Welcome) if !self.setup_steps().contains(&SetupPage::Storage) => self.setup_go(SetupPage::Lists, db),
            Some(SetupPage::Welcome) => self.setup_go(SetupPage::Storage, db),
            Some(SetupPage::Storage) => self.setup_go(SetupPage::Lists, db),
            Some(SetupPage::Lists) => self.setup_go(SetupPage::Languages, db),
            Some(SetupPage::Languages) => self.setup_go(SetupPage::Done, db),
            Some(SetupPage::Restored) => self.setup_go(SetupPage::Languages, db),
            _ => {}
        }
    }

    /// One page back. On Welcome: the first run leaves the app, a re-run goes back to Settings.
    pub fn setup_back(&mut self, db: &MangaDb) {
        match self.setup_page() {
            Some(SetupPage::Storage) => self.setup_go(SetupPage::Welcome, db),
            Some(SetupPage::Lists) if !self.setup_steps().contains(&SetupPage::Storage) => self.setup_go(SetupPage::Welcome, db),
            Some(SetupPage::Lists) => self.setup_go(SetupPage::Storage, db),
            Some(SetupPage::Languages) => self.setup_go(SetupPage::Lists, db),
            Some(SetupPage::Done) => self.setup_go(SetupPage::Languages, db),
            Some(SetupPage::Restored) => self.setup_go(SetupPage::Welcome, db),
            _ => {}
        }
    }

    /// Skip changes nothing; Welcome and Done have no Skip.
    pub fn setup_skip(&mut self, db: &MangaDb) {
        if matches!(self.setup_page(), Some(SetupPage::Storage | SetupPage::Lists | SetupPage::Languages)) {
            self.setup_next(db);
        }
    }

    /// The guide is over: it never shows again, and the app opens on `tab`.
    pub fn setup_finish_in(&mut self, tab: MainTab, db: &MangaDb) {
        self.settings.setup_done = true;
        self.settings.setup_page = 0;
        self.setup_restored = None;
        let _ = db.save_settings(&self.settings);
        self.open_main_tab_fresh(tab, db);
    }

    pub fn setup_finish(&mut self, db: &MangaDb) {
        self.setup_finish_in(MainTab::Browse, db);
    }

    /// The last page's main button: Browse, or with no list added the page where one is added.
    fn setup_open_browse(&mut self, db: &MangaDb) {
        let none = self.setup_no_source();
        self.setup_finish(db);
        if none {
            self.open_extensions_tab();
        }
    }

    /// "I already have a backup" on Welcome.
    pub fn setup_restore(&mut self) {
        self.cmds.push(AppCmd::PickBackupToRestore { preset_private: false });
    }

    /// Settings > About > Run setup again.
    pub fn rerun_setup(&mut self, db: &MangaDb) {
        self.setup_lists.clear();
        self.setup_resumed.clear();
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
            self.refresh_secure_screen();
        }
        true
    }

    /// A finished restore while on Welcome shows what came back, then moves on to Languages.
    pub(super) fn setup_after_restore(&mut self, stats: &crate::model::BackupStats, db: &MangaDb) {
        if self.screen == Screen::Setup(SetupPage::Welcome) {
            // The restored languages are the person's own; nothing is ticked on top of them.
            self.settings.setup_langs_seeded = true;
            let needed = self.restored_sites_missing(db);
            self.setup_restored = Some(SetupRestored {
                manga: stats.manga_count,
                anime: stats.anime_count,
                categories: stats.category_count,
                sites: needed.len(),
                needed,
                ..Default::default()
            });
            self.setup_go(SetupPage::Restored, db);
        }
    }

    /// The different sites the library's titles (both sides) come from that are not installed.
    fn restored_sites_missing(&self, db: &MangaDb) -> Vec<i64> {
        let installed: std::collections::HashSet<i64> = self.sources.iter().map(|s| s.id).collect();
        let mut needed = std::collections::BTreeSet::new();
        for kind in [0, 1, 2] {
            for m in db.list_library(None, "", kind).unwrap_or_default() {
                if !installed.contains(&m.source_id) {
                    needed.insert(m.source_id);
                }
            }
        }
        needed.into_iter().collect()
    }

    /// "Install both" / "Install all" on the restore result: asks for the compatible extensions
    /// the restored titles need, tracking live install progress per package.
    fn setup_install_restored(&mut self) {
        let Some(r) = self.setup_restored.clone() else { return };
        if r.install_total > 0 && r.install_done + r.install_failed < r.install_total {
            return;
        }
        if self.repo_extensions.is_empty() {
            if let Some(st) = self.setup_restored.as_mut() {
                st.pending_install = true;
                st.status = Some("The lists are still loading. Try again in a moment.".to_string());
            }
            self.needs_redraw = true;
            return;
        }
        // Every compatible uninstalled extension (manga or anime) providing one of the needed sites,
        // deduplicated by package name (preferring JS on hybrid platforms).
        let mut by_pkg: std::collections::HashMap<String, RepoExtension> = std::collections::HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for ext in self
            .repo_extensions
            .iter()
            .filter(|e| self.is_compatible_ext(e) && e.installed_code == 0 && e.source_ids.iter().any(|id| r.needed.contains(id)))
        {
            match by_pkg.get(&ext.pkg) {
                None => {
                    order.push(ext.pkg.clone());
                    by_pkg.insert(ext.pkg.clone(), ext.clone());
                }
                Some(old) => {
                    if self.hybrid_extensions && Self::is_js_ext(ext) && !Self::is_js_ext(old) {
                        by_pkg.insert(ext.pkg.clone(), ext.clone());
                    }
                }
            }
        }
        let exts: Vec<RepoExtension> = order.into_iter().filter_map(|p| by_pkg.remove(&p)).collect();
        let mut covered: Vec<i64> = Vec::new();
        let mut queued_pkgs: Vec<String> = Vec::new();
        let mut first_name = String::new();
        let mut started = 0usize;
        for ext in exts {
            for id in ext.source_ids.iter().filter(|id| r.needed.contains(id)) {
                if !covered.contains(id) {
                    covered.push(*id);
                }
            }
            started += 1;
            if first_name.is_empty() {
                first_name = ext.name.clone();
            }
            if self.begin_install(&ext) {
                queued_pkgs.push(ext.pkg.clone());
                let apk_url = Self::extension_apk_url(&ext);
                self.cmds.push(AppCmd::InstallExtension { apk_url, pkg_name: ext.pkg });
            } else if self.ext_installing.contains(&ext.pkg) {
                queued_pkgs.push(ext.pkg.clone());
            }
        }
        // A needed site whose extension is installed already is not "missing from the lists":
        // only a site that no added compatible list provides is.
        let provided = |id: &i64| self.repo_extensions.iter().any(|e| self.is_compatible_ext(e) && e.source_ids.contains(id));
        let already = r
            .needed
            .iter()
            .filter(|id| !covered.contains(id) && self.repo_extensions.iter().any(|e| self.is_compatible_ext(e) && e.installed_code != 0 && e.source_ids.contains(id)))
            .count();
        let missing = r.needed.iter().filter(|id| !provided(id)).count();
        let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("{n} {one}") } else { format!("{n} {many}") };
        let mut line = String::new();
        if started > 0 {
            line = format!("Installing {} for {}.", plural(started, "extension", "extensions"), plural(covered.len(), "site", "sites"));
        }
        if already > 0 {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&if already == 1 {
                "1 site already has its extension installed.".to_string()
            } else {
                format!("{already} sites already have their extension installed.")
            });
        }
        if missing > 0 {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&if missing == 1 {
                "1 site isn't in your lists.".to_string()
            } else {
                format!("{missing} sites aren't in your lists.")
            });
        }
        if line.is_empty() {
            line = "Those sites are already installed.".into();
        }
        if let Some(st) = self.setup_restored.as_mut() {
            st.pending_install = false;
            st.install_total = queued_pkgs.len();
            st.install_done = 0;
            st.install_failed = 0;
            st.install_pkgs = queued_pkgs;
            st.install_current = first_name;
            st.missing_sites = missing;
            st.already_sites = already;
            st.status = Some(line);
        }
        self.needs_redraw = true;
    }

    /// Updates onboarding "Install all" live progress whenever an extension finishes installing.
    pub(crate) fn on_setup_restored_extension_done(&mut self, pkg: &str, name: &str, ok: bool) {
        let Some(r) = self.setup_restored.as_mut() else { return };
        let Some(pos) = r.install_pkgs.iter().position(|p| p == pkg) else { return };
        r.install_pkgs.remove(pos);
        if ok {
            r.install_done += 1;
        } else {
            r.install_failed += 1;
        }
        r.install_current = name.to_string();
        let finished = r.install_done + r.install_failed;
        let total = r.install_total;
        let mut line = if finished < total {
            format!("Installed {} of {} extensions…", r.install_done, total)
        } else if r.install_failed == 0 {
            if r.install_done == 1 {
                "Installed 1 extension.".to_string()
            } else {
                format!("Installed all {} extensions.", r.install_done)
            }
        } else {
            format!("Installed {} of {} extensions ({} failed).", r.install_done, total, r.install_failed)
        };
        if finished >= total && r.missing_sites > 0 {
            line.push(' ');
            line.push_str(&if r.missing_sites == 1 {
                "1 site isn't in your lists.".to_string()
            } else {
                format!("{} sites aren't in your lists.", r.missing_sites)
            });
        }
        r.status = Some(line);
        self.needs_redraw = true;
    }

    /// What the install button did, for the restore result page.
    pub fn setup_restored_status(&self) -> Option<String> {
        self.setup_restored.as_ref().and_then(|r| r.status.clone())
    }

    /// The disk the Done page asks about: the chosen folder's, else the phone's main storage
    /// or the computer's home folder.
    fn setup_storage_path(&self) -> Option<String> {
        let folder = self.settings.auto_backup_folder.as_str();
        if !folder.is_empty() {
            let path = if folder.starts_with("content://") { tree_uri_to_path(folder) } else { Some(folder.to_string()) };
            if let Some(p) = path.filter(|p| std::path::Path::new(p).exists()) {
                return Some(p);
            }
        }
        if self.desktop {
            return std::env::var("HOME").ok().or_else(|| Some("/".into()));
        }
        Some("/storage/emulated/0".to_string()).filter(|p| std::path::Path::new(p).exists()).or_else(|| Some("/data".into()))
    }
}

const LINE_TITLE: f32 = 34.0;
const LINE_BODY: f32 = 22.0;
/// The edge the pages keep on both sides (dp), as on the boards.
const SETUP_SIDE_DP: f32 = 24.0;
/// One row of the last page's card, and the gap between the two buttons.
const DONE_ROW_DP: f32 = 60.0;
const FOOT_GAP_DP: f32 = 12.0;
/// Skip's box in big-screen mode, in dp: wide and tall enough that the lit frame leaves the
/// same gap round the word as a button has.
const SKIP_BIG_W_DP: f32 = 96.0;
const SKIP_BIG_H_DP: f32 = 42.0;
/// A look card on Welcome.
pub const LOOK_CARD_DP: f32 = 112.0;

impl AppState {
    /// The column the pages are laid in: 24 in from each edge on a phone (clearing side safe areas),
    /// a centred strip on a computer.
    pub fn setup_column(&self) -> (f32, f32) {
        let d = self.density;
        let avail = (self.width - self.left_ins - self.right_ins).max(1.0);
        let w = (avail - 2.0 * SETUP_SIDE_DP * d).clamp(1.0, 440.0 * d);
        (self.left_ins + (avail - w) * 0.5, w)
    }

    pub fn setup_title(page: SetupPage) -> &'static str {
        match page {
            SetupPage::Welcome => "Welcome to Holo Manga",
            SetupPage::Storage => "Backups and your own files",
            SetupPage::Lists => "Add your sources",
            SetupPage::Languages => "Which languages do you read?",
            SetupPage::Done => "Here's what you set up",
            SetupPage::Restored => "Backup restored",
        }
    }

    pub fn setup_body(&self, page: SetupPage) -> String {
        match page {
            SetupPage::Welcome | SetupPage::Storage | SetupPage::Lists | SetupPage::Languages | SetupPage::Done => String::new(),
            SetupPage::Restored => self.setup_restored_line(),
        }
    }

    pub fn setup_step_text(&self, step: u8, total: u8) -> String {
        self.tr("Step {step} of {total}").replace("{step}", &step.to_string()).replace("{total}", &total.to_string())
    }

    /// "Step 2 of 5" over the dots; none on the restore result.
    pub fn setup_step_label(&self) -> Option<String> {
        let page = self.setup_page()?;
        self.setup_step_of(page).map(|(n, of)| self.setup_step_text(n, of))
    }

    /// The words on the main button.
    pub fn setup_primary_label(&self, page: SetupPage) -> String {
        match page {
            SetupPage::Welcome => self.tr("Get started").into(),
            SetupPage::Storage | SetupPage::Lists | SetupPage::Languages => self.tr("Next").into(),
            SetupPage::Done => if self.setup_no_source() { self.tr("Add a list") } else { self.tr("Open Browse") }.into(),
            SetupPage::Restored => {
                if let Some(r) = self.setup_restored.as_ref() {
                    if r.pending_install {
                        return self.tr("Loading lists...").into();
                    }
                    if r.is_installing() {
                        return format!("Installing {}/{}...", r.install_done + r.install_failed, r.install_total);
                    }
                    if r.install_finished() {
                        return self.tr("Continue").into();
                    }
                }
                match self.setup_restored.as_ref().map_or(0, |r| r.sites) {
                    0 => self.tr("Continue").into(),
                    1 => self.tr("Install it").into(),
                    2 => self.tr("Install both").into(),
                    _ => self.tr("Install all").into(),
                }
            }
        }
    }

    /// The words on the second button; None when the page has only the main one.
    pub fn setup_secondary_label(&self, page: SetupPage) -> Option<String> {
        match page {
            SetupPage::Welcome => Some(self.tr("I have a backup").into()),
            SetupPage::Storage | SetupPage::Lists | SetupPage::Languages => Some(self.tr("Back").into()),
            SetupPage::Done => Some(self.tr("Go to Library").into()),
            SetupPage::Restored => self
                .setup_restored
                .as_ref()
                .is_some_and(|r| r.sites > 0 && !r.install_finished())
                .then(|| self.tr("Continue").into()),
        }
    }

    /// The third button: only the last page with no list added.
    pub fn setup_tertiary_label(&self, page: SetupPage) -> Option<String> {
        (page == SetupPage::Done && self.setup_no_source()).then(|| self.tr("Read my own files").to_string())
    }

    /// What the restore result says: the counts it had, then how many sites need installing.
    pub fn setup_restored_line(&self) -> String {
        let r = self.setup_restored.clone().unwrap_or_default();
        let mut parts: Vec<String> = Vec::new();
        if r.manga > 0 {
            parts.push(format!("{} manga", r.manga));
        }
        if r.anime > 0 {
            parts.push(format!("{} anime", r.anime));
        }
        if r.categories > 0 {
            parts.push(format!("{} categor{}", r.categories, if r.categories == 1 { "y" } else { "ies" }));
        }
        if parts.is_empty() {
            return self.tr("Nothing came back from that backup.").into();
        }
        let mut line = format!("{} restored", parts.join(", "));
        if r.sites > 0 {
            line.push_str(&format!(" · {} site{} installing", r.sites, if r.sites == 1 { " needs" } else { "s need" }));
        }
        line
    }

    /// The extension lists: added (loaded, or already there before the guide), still loading, failed.
    pub fn setup_list_counts(&self) -> ListCounts {
        let mut c = ListCounts::default();
        let own: Vec<String> = self.setup_lists.iter().map(|(_, u, _)| norm_repo_url(u)).collect();
        let resumed = self.setup_resumed.iter().filter(|(u, _)| !own.contains(&norm_repo_url(u))).map(|(_, s)| s);
        for status in self.setup_lists.iter().map(|(_, _, s)| s).chain(resumed) {
            match status {
                ListStatus::Loaded => c.added += 1,
                ListStatus::Loading => c.loading += 1,
                ListStatus::Failed(_) => c.failed += 1,
                ListStatus::Empty => {}
            }
        }
        let mine: Vec<String> = own.iter().cloned().chain(self.setup_resumed.iter().map(|(u, _)| norm_repo_url(u))).collect();
        // A list from before the guide counts once it has really loaded: its extensions are here.
        c.added += self.repos.iter().filter(|r| !mine.contains(&norm_repo_url(&r.url)) && self.repo_extension_count(r) > 0).count();
        c
    }

    /// No list is added and none is on its way.
    pub fn setup_no_source(&self) -> bool {
        let c = self.setup_list_counts();
        c.added == 0 && c.loading == 0
    }

    /// The last page is on screen and a list is still loading: the spinner turns, so the
    /// host keeps drawing. Otherwise nothing here animates.
    pub fn setup_spinning(&self) -> bool {
        self.screen == Screen::Setup(SetupPage::Done) && self.setup_list_counts().loading > 0
    }

    /// The last page's three rows: what was chosen, said as it is.
    pub fn setup_done_rows(&self) -> [SetupDoneRow; 3] {
        let names: Vec<String> = self.settings.source_langs.iter().filter(|l| *l != "all").map(|l| language_name(l)).collect();
        let langs = match names.len() {
            0 => self.tr("None chosen").to_string(),
            1..=3 => names.join(", "),
            n => format!("{}, {} and {} more", names[0], names[1], n - 2),
        };
        let c = self.setup_list_counts();
        let mut parts: Vec<String> = Vec::new();
        if c.added > 0 {
            parts.push(self.tr("{n} added").replace("{n}", &c.added.to_string()));
        }
        if c.loading > 0 {
            parts.push(self.tr("{n} still loading").replace("{n}", &c.loading.to_string()));
        }
        if parts.is_empty() {
            parts.push(self.tr("None yet").into());
        }
        if c.failed > 0 {
            parts.push(self.tr("{n} couldn't load").replace("{n}", &c.failed.to_string()));
        }
        let folder = &self.settings.auto_backup_folder;
        let place = if !folder.is_empty() {
            backup_folder_label(folder)
        } else if self.desktop {
            self.tr("On this computer").to_string()
        } else {
            self.tr("On this phone").to_string()
        };
        let storage = match self.setup_free_bytes {
            Some(b) => format!("{place} · {}", self.tr("{size} free").replace("{size}", &free_text(b))),
            None => place,
        };
        [
            SetupDoneRow { title: self.tr("Languages"), desc: langs, mark: if names.is_empty() { DoneMark::Empty } else { DoneMark::Check } },
            SetupDoneRow {
                title: self.tr("Extension lists"),
                desc: parts.join(" · "),
                mark: if c.loading > 0 { DoneMark::Spinner } else if c.added > 0 { DoneMark::Check } else { DoneMark::Empty },
            },
            SetupDoneRow { title: self.tr("Storage"), desc: storage, mark: DoneMark::Check },
        ]
    }

    /// The line under the rows: shown only while a list is loading, or when there is no list.
    pub fn setup_done_note(&self) -> Option<String> {
        let c = self.setup_list_counts();
        match c.loading {
            0 if c.added == 0 => Some(self.tr("No sources yet").into()),
            0 => None,
            1 => Some(self.tr("A list is still loading").into()),
            _ => Some(self.tr("Lists are still loading").into()),
        }
    }

    /// The word under a list box once something has been pasted: text, then whether it is good news.
    pub fn setup_list_note(&self, kind: MediaKind) -> Option<(String, bool)> {
        match self.setup_list_status(kind) {
            ListStatus::Empty => None,
            ListStatus::Loading => Some((self.tr("Checking the list...").into(), true)),
            ListStatus::Loaded => {
                let n = self.repo_extension_count_for_url(self.setup_list_url(kind));
                let msg = if n > 0 {
                    format!("List added · {n} extension{}", if n == 1 { "" } else { "s" })
                } else {
                    self.tr("List added").into()
                };
                Some((msg, true))
            }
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
        self.clear_repo_busy(&norm);
        let big = self.big_on();
        match &err {
            None => {
                self.repo_failed.remove(&norm);
            }
            Some(e) => {
                // The host's words start with the address, which the card already shows.
                let why = e.trim().strip_prefix(url).map_or(e.trim(), |r| r.trim_start_matches(':').trim());
                self.repo_failed.insert(norm.clone(), why.chars().take(60).collect());
                self.needs_redraw = true;
            }
        }
        let failed = err.is_some();
        let answer = match err {
            None => ListStatus::Loaded,
            Some(e) => {
                let e: String = e.trim().chars().take(70).collect();
                ListStatus::Failed(format!("Couldn't load that list ({e})"))
            }
        };
        if let Some(entry) = self.setup_resumed.iter_mut().find(|(u, s)| *s == ListStatus::Loading && norm_repo_url(u) == norm) {
            entry.1 = answer.clone();
            self.needs_redraw = true;
        }
        if let Some(entry) = self.setup_lists.iter_mut().find(|(_, u, s)| *s == ListStatus::Loading && norm_repo_url(u) == norm) {
            entry.2 = answer;
            self.needs_redraw = true;
        }
        if failed {
            self.clear_failed_deeplink_pending(&norm);
            self.maybe_report_pending_sources_done();
        }
        if self.setup_restored.as_ref().is_some_and(|r| r.pending_install)
            && !self.repo_refresh.values().any(|(_, busy)| *busy)
        {
            if !self.repo_extensions.is_empty() {
                self.setup_install_restored();
            } else if let Some(r) = self.setup_restored.as_mut() {
                r.pending_install = false;
                r.status = Some("Couldn't load the extension lists. Check your connection and try again.".into());
                self.needs_redraw = true;
            }
        }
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
        self.toast(crate::i18n::interpolate(self.tr("Backups go to {folder}"), &[("folder", &backup_folder_label(folder))]));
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
        let page = self.setup_page().unwrap_or(SetupPage::Welcome);
        let d = self.density;
        let (x, w) = self.setup_column();
        let mut l = SetupLayout { x, w, ..Default::default() };
        let lines = |i: usize| self.setup_lines[i].max(1) as f32;
        // A page with no sentence under its title keeps no room (and no gap) for one.
        let has_body = !self.setup_body(page).is_empty();
        let modern = self.modern();
        let band = matches!(page, SetupPage::Storage | SetupPage::Lists | SetupPage::Languages);

        // The buttons along the bottom: the main one (48; Classic 54), the second under it (44; Classic 40).
        let bh = ui_parts::button_h_dp(ui_parts::ButtonSize::Main, modern) * d;
        let bh2 = ui_parts::button_h_dp(ui_parts::ButtonSize::Standard, modern) * d;
        let has_second = self.setup_secondary_label(page).is_some();
        let bottom = self.height - (self.bot_ins + 16.0 * d).max(40.0 * d);
        let has_third = self.setup_tertiary_label(page).is_some();
        let foot = bottom - if has_second { bh + FOOT_GAP_DP * d + bh2 } else { bh } - if has_third { FOOT_GAP_DP * d + bh2 } else { 0.0 };
        l.primary = Rect::new(x, foot, w, bh);
        l.secondary = has_second.then(|| Rect::new(x, foot + bh + FOOT_GAP_DP * d, w, bh2));
        l.tertiary = has_third.then(|| Rect::new(x, foot + bh + bh2 + 2.0 * FOOT_GAP_DP * d, w, bh2));
        l.view_bottom = foot - if page == SetupPage::Languages { 16.0 } else { 8.0 } * d;
        let short_desk = self.desktop && (self.height - self.top_ins - self.bot_ins) / d < 620.0;
        if self.big_on() || short_desk {
            // The window is short, so the buttons share a row: the second one at the left, the
            // main one beside it; a third (Read my own files) goes under them. That leaves the
            // page the room of one button's height instead of two.
            let gap = FOOT_GAP_DP * d;
            let sw = if has_second { (w - gap) * 0.4 } else { 0.0 };
            let third_h = if has_third { gap + bh2 } else { 0.0 };
            let foot = bottom - bh - third_h;
            l.primary = if has_second { Rect::new(x + sw + gap, foot, w - sw - gap, bh) } else { Rect::new(x, foot, w, bh) };
            l.secondary = has_second.then(|| Rect::new(x, foot, sw, bh));
            l.tertiary = has_third.then(|| Rect::new(x, foot + bh + gap, w, bh2));
            l.view_bottom = foot - 8.0 * d;
        }

        // The dots and the step line: over the page's content on the three middle pages (with
        // Skip at the right), under the words on Welcome and the last page.
        let (dots_w, centre) = (66.0 * d, x + w * 0.5);
        let top = self.top_ins;
        l.view_top = top;
        // Big-screen mode keeps the step line and the dots in the band on Welcome and the last
        // page too: under the words they would scroll away or sit behind the buttons.
        let head = band || (self.big_on() && page.step().is_some());
        if head {
            let ty = top + 12.0 * d;
            l.counter = Rect::new(x, ty + 9.0 * d, w, 16.0 * d);
            if self.big_on() {
                // Only as wide as the words need, so Skip's box never overlaps it.
                l.counter = Rect::new(centre - 80.0 * d, ty + 9.0 * d, 160.0 * d, 16.0 * d);
            }
            if band {
                // Skip is lit with a frame inside its box, so in big-screen mode the box is wider
                // and taller than the word, which sits in the middle with room all round.
                l.skip = Some(if self.big_on() {
                    Rect::new(x + w - SKIP_BIG_W_DP * d, ty - 2.0 * d, SKIP_BIG_W_DP * d, SKIP_BIG_H_DP * d)
                } else {
                    Rect::new(x + w - 64.0 * d, ty, 64.0 * d, 34.0 * d)
                });
            }
            l.dots = Rect::new(centre - dots_w * 0.5, ty + 36.0 * d, dots_w, 6.0 * d);
            l.view_top = l.dots.y + l.dots.h + 16.0 * d;
        }

        // Smooth vertical spacing from available height and safe areas (never a sudden cliff).
        let avail_h = (l.view_bottom - l.view_top).max(1.0);
        let title_h = lines(0) * LINE_TITLE * d;
        let body_h = if has_body { lines(1) * LINE_BODY * d } else { 0.0 };
        let body_gap = |gap: f32| if has_body { gap } else { 0.0 };

        let mut y = l.view_top;
        let mut foot_pad = 8.0 * d;
        match page {
            SetupPage::Welcome => {
                let look_h = if head { 92.0 } else { LOOK_CARD_DP };
                let fixed_h = 62.0 * d + title_h + body_h + look_h * d + if head { 0.0 } else { 28.0 * d };
                let gaps_dp = if head {
                    24.0 + body_gap(12.0) + 20.0
                } else {
                    body_gap(12.0) + 20.0 + 22.0
                };
                let (s, top_gap, card_h) = if head {
                    let roomy = fixed_h + gaps_dp * d + foot_pad;
                    let s = if roomy <= avail_h { 1.0 } else { ((avail_h - fixed_h - foot_pad) / (gaps_dp * d)).clamp(0.3, 1.0) };
                    (s, 24.0 * s * d, look_h)
                } else {
                    let natural_h = fixed_h + gaps_dp * d;
                    let min_top = (avail_h * 0.04).clamp(6.0 * d, 16.0 * d);
                    let spare = (avail_h - natural_h - foot_pad).max(0.0);
                    let s = if natural_h + foot_pad + 8.0 * d <= avail_h {
                        1.0
                    } else {
                        ((avail_h - fixed_h - min_top - 4.0 * d) / (gaps_dp * d)).clamp(0.3, 1.0)
                    };
                    let top_gap = if s >= 1.0 { (spare * 0.42).clamp(8.0 * d, 140.0 * d).min(spare) } else { min_top };
                    if s < 1.0 {
                        foot_pad = 4.0 * d;
                    }
                    (s, top_gap, LOOK_CARD_DP)
                };
                y += top_gap;
                l.title = Rect::new(x, y, w, title_h);
                y += title_h + body_gap(12.0) * s * d;
                l.body = Rect::new(x, y, w, body_h);
                y += body_h + 20.0 * s * d;
                l.app_language = Rect::new(x, y, w, 48.0 * d);
                y += 62.0 * d;
                let cw = (w - 12.0 * d) * 0.5;
                l.looks = [Rect::new(x, y, cw, card_h * d), Rect::new(x + cw + 12.0 * d, y, cw, card_h * d)];
                y += card_h * d;
                if !head {
                    y += 22.0 * s * d;
                    l.counter = Rect::new(x, y, w, 16.0 * d);
                    l.dots = Rect::new(centre - dots_w * 0.5, y + 22.0 * d, dots_w, 6.0 * d);
                    y = l.dots.y + l.dots.h;
                }
            }
            SetupPage::Done => {
                let note_h = if self.setup_done_note().is_some() { 12.0 * d + lines(2) * 16.0 * d } else { 0.0 };
                let card_h = 3.0 * DONE_ROW_DP * d + 2.0 * d;
                let fixed_h = title_h + body_h + card_h + note_h + if head { 0.0 } else { 28.0 * d };
                let gaps_dp = if head { 16.0 + body_gap(8.0) + 24.0 } else { body_gap(8.0) + 24.0 + 24.0 };
                let (top_gap, s) = if head {
                    let roomy = fixed_h + gaps_dp * d + foot_pad;
                    let s = if roomy <= avail_h { 1.0 } else { ((avail_h - fixed_h - foot_pad) / (gaps_dp * d)).clamp(0.3, 1.0) };
                    (16.0 * s * d, s)
                } else {
                    let natural_h = fixed_h + gaps_dp * d;
                    let spare = (avail_h - natural_h - foot_pad).max(0.0);
                    if natural_h + foot_pad + 16.0 * d <= avail_h {
                        ((spare * 0.25).clamp(16.0 * d, 56.0 * d).min(spare), 1.0)
                    } else {
                        let min_top = 12.0 * d;
                        foot_pad = 4.0 * d;
                        (min_top, ((avail_h - fixed_h - min_top - foot_pad) / (gaps_dp * d)).clamp(0.3, 1.0))
                    }
                };
                y += top_gap;
                l.title = Rect::new(x, y, w, title_h);
                y += title_h + body_gap(8.0) * s * d;
                l.body = Rect::new(x, y, w, body_h);
                y += body_h + 24.0 * s * d;
                l.done_card = Rect::new(x, y, w, card_h);
                for (i, row) in l.done_rows.iter_mut().enumerate() {
                    *row = Rect::new(x, y + i as f32 * (DONE_ROW_DP + 1.0) * d, w, DONE_ROW_DP * d);
                }
                y += l.done_card.h;
                if self.setup_done_note().is_some() {
                    y += 12.0 * d;
                    l.done_note = Rect::new(x + 16.0 * d, y, w - 32.0 * d, lines(2) * 16.0 * d);
                    y += l.done_note.h;
                }
                if !head {
                    y += 24.0 * s * d;
                    l.counter = Rect::new(x, y, w, 16.0 * d);
                    l.dots = Rect::new(centre - dots_w * 0.5, y + 22.0 * d, dots_w, 6.0 * d);
                    y = l.dots.y + l.dots.h;
                }
            }
            SetupPage::Restored => {
                let show_card = self.setup_restored.as_ref().is_some_and(|r| r.show_progress_card());
                let card_h = if show_card { 96.0 * d } else { 0.0 };
                let card_gap = if show_card { 20.0 * d } else { 0.0 };
                let fixed_h = title_h + body_h + card_gap + card_h;
                let natural_h = fixed_h + 8.0 * d;
                let spare = (avail_h - natural_h).max(0.0);
                let top_gap = if natural_h + 24.0 * d <= avail_h {
                    (spare * 0.28).clamp(20.0 * d, 64.0 * d)
                } else {
                    16.0 * d
                };
                y += top_gap;
                l.title = Rect::new(x, y, w, title_h);
                y += title_h + 8.0 * d;
                l.body = Rect::new(x, y, w, body_h);
                y += body_h;
                if show_card {
                    y += card_gap;
                    l.restored_card = Rect::new(x, y, w, card_h);
                    y += card_h;
                }
            }
            _ => {
                let top_gap = if avail_h >= 460.0 * d { 24.0 * d } else { (12.0 + 12.0 * ((avail_h / d - 340.0) / 120.0).clamp(0.0, 1.0)) * d };
                y += top_gap;
                l.title = Rect::new(x, y, w, title_h);
                y += title_h + body_gap(10.0) * d;
                l.body = Rect::new(x, y, w, body_h);
                y += body_h;
            }
        }
        let sub_gap = |v: f32| if avail_h >= 460.0 * d { v * d } else { (v * (0.55 + 0.45 * ((avail_h / d - 320.0) / 140.0).clamp(0.0, 1.0))) * d };
        match page {
            SetupPage::Welcome | SetupPage::Done | SetupPage::Restored => {}
            SetupPage::Storage => {
                y += sub_gap(24.0);
                l.folder_row = Rect::new(x, y, w, 68.0 * d);
                l.folder_card = Rect::new(x, y, w, 68.0 * d);
                y += l.folder_card.h + sub_gap(14.0);
                let c0 = y;
                l.row_auto = Rect::new(x, y, w, 66.0 * d);
                l.toggle = Rect::new(x + w - 16.0 * d - 46.0 * d, y + 19.0 * d, 46.0 * d, 28.0 * d);
                y += 67.0 * d;
                let mut cx = x + 16.0 * d;
                let mut cy = y + 42.0 * d;
                let max_cx = x + w - 16.0 * d;
                for (i, hours) in SETUP_EVERY.iter().enumerate() {
                    let cw = self.tr(auto_backup_label(*hours)).chars().count() as f32 * 6.7 * d + 28.0 * d;
                    if i > 0 && cx + cw > max_cx {
                        cx = x + 16.0 * d;
                        cy += 40.0 * d;
                    }
                    l.chips[i] = Rect::new(cx, cy, cw, 32.0 * d);
                    cx += cw + 8.0 * d;
                }
                let often_h = (cy - y) + 32.0 * d + 14.0 * d;
                l.row_often = Rect::new(x, y, w, often_h);
                y += often_h + d;
                l.row_keep = Rect::new(x, y, w, 66.0 * d);
                let by = y + 16.0 * d;
                l.keep_more = Rect::new(x + w - 16.0 * d - 34.0 * d, by, 34.0 * d, 34.0 * d);
                l.keep_less = Rect::new(l.keep_more.x - 68.0 * d, by, 34.0 * d, 34.0 * d);
                y += 66.0 * d;
                l.backup_card = Rect::new(x, c0, w, y - c0);
            }
            SetupPage::Lists => {
                y += sub_gap(26.0);
                if !cfg!(feature = "appstore") && self.converted_extensions && self.repos.is_empty() {
                    let bh = glass_parts::BTN_MAIN_DP * d;
                    l.official_list = Some(Rect::new(x, y, w, bh));
                    y += bh + sub_gap(20.0);
                }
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
                    y += sub_gap(22.0);
                }
                y -= sub_gap(22.0);
            }
            SetupPage::Languages => {
                y += sub_gap(20.0);
                l.search = Rect::new(x, y, w, 40.0 * d);
                y += 40.0 * d + sub_gap(14.0);
                let rows = self.setup_language_options().len().max(1);
                let c0 = y;
                for i in 0..rows {
                    l.lang_rows.push(Rect::new(x, y + i as f32 * 45.0 * d, w, 44.0 * d));
                }
                y += rows as f32 * 45.0 * d - d;
                l.lang_card = Rect::new(x, c0, w, y - c0);
            }
        }
        l.content_bottom = y + foot_pad;
        // On roomy windows (desktop, or mobile Welcome/Done/Restored), pull the buttons up to a
        // comfortable gap under the content and vertically center the whole stack instead of
        // stranding the buttons at the bottom across a tall empty void.
        let center_stack = self.desktop || !head;
        if center_stack && !self.big_on() && !short_desk && l.content_bottom <= l.view_bottom {
            let btn_gap = if self.desktop { 32.0 * d } else { 40.0 * d };
            let actual_gap = l.primary.y - y;
            if actual_gap > btn_gap {
                let btn_shift = (y + btn_gap) - l.primary.y;
                l.primary.y += btn_shift;
                if let Some(r) = &mut l.secondary {
                    r.y += btn_shift;
                }
                if let Some(r) = &mut l.tertiary {
                    r.y += btn_shift;
                }
                l.view_bottom = l.primary.y - if page == SetupPage::Languages { 16.0 } else { 8.0 } * d;
                let comp_top = if head {
                    top + 12.0 * d
                } else {
                    l.title.y
                };
                let last_btn = l.tertiary.or(l.secondary).unwrap_or(l.primary);
                let comp_h = last_btn.y + last_btn.h - comp_top;
                let safe_top = self.top_ins + 16.0 * d;
                let safe_bottom = self.height - (self.bot_ins + 16.0 * d).max(24.0 * d);
                let target_top = safe_top + (safe_bottom - safe_top - comp_h).max(0.0) * 0.48;
                let delta = target_top - comp_top;
                if delta.abs() > 0.5 {
                    let shift = |r: &mut Rect| {
                        if r.h > 0.0 || r.w > 0.0 {
                            r.y += delta;
                        }
                    };
                    l.view_top += delta;
                    l.view_bottom += delta;
                    l.content_bottom += delta;
                    shift(&mut l.counter);
                    shift(&mut l.dots);
                    if let Some(r) = &mut l.skip {
                        r.y += delta;
                    }
                    l.primary.y += delta;
                    if let Some(r) = &mut l.secondary {
                        r.y += delta;
                    }
                    if let Some(r) = &mut l.tertiary {
                        r.y += delta;
                    }
                    for r in &mut l.looks {
                        shift(r);
                    }
                    shift(&mut l.app_language);
                    shift(&mut l.title);
                    shift(&mut l.body);
                    shift(&mut l.restored_card);
                    shift(&mut l.done_card);
                    for r in &mut l.done_rows {
                        shift(r);
                    }
                    shift(&mut l.done_note);
                    shift(&mut l.folder_card);
                    shift(&mut l.folder_row);
                    shift(&mut l.backup_card);
                    shift(&mut l.row_auto);
                    shift(&mut l.toggle);
                    shift(&mut l.row_often);
                    for r in &mut l.chips {
                        shift(r);
                    }
                    shift(&mut l.row_keep);
                    shift(&mut l.keep_less);
                    shift(&mut l.keep_more);
                    for r in &mut l.labels {
                        shift(r);
                    }
                    for r in &mut l.fields {
                        shift(r);
                    }
                    if let Some(r) = &mut l.official_list {
                        r.y += delta;
                    }
                    for r in &mut l.notes {
                        shift(r);
                    }
                    shift(&mut l.search);
                    shift(&mut l.lang_card);
                    for r in &mut l.lang_rows {
                        shift(r);
                    }
                }
            }
        }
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
        let installs = page == SetupPage::Restored && self.setup_restored.as_ref().is_some_and(|r| r.sites > 0 && !r.install_finished());
        out.push((l.primary, if installs { SetupHit::InstallRestored } else { SetupHit::Next }));
        if let Some(r) = l.secondary {
            let hit = match page {
                SetupPage::Welcome => SetupHit::Restore,
                SetupPage::Done => SetupHit::GoLibrary,
                SetupPage::Restored => SetupHit::Continue,
                _ => SetupHit::Back,
            };
            out.push((r, hit));
        }
        if let Some(r) = l.tertiary {
            out.push((r, SetupHit::OwnFiles));
        }
        let dy = -self.scroll_y;
        let mut put = |r: Rect, h: SetupHit| {
            let (y0, y1) = ((r.y + dy).max(l.view_top), (r.y + dy + r.h).min(l.view_bottom));
            if y1 > y0 {
                out.push((Rect::new(r.x, y0, r.w, y1 - y0), h));
            }
        };
        match page {
            SetupPage::Welcome => {
                put(l.app_language, SetupHit::AppLanguage);
                if !self.platform_lacks.contains(&Lacks::ModernLook) {
                    put(l.looks[0], SetupHit::Look(Look::Classic));
                    put(l.looks[1], SetupHit::Look(Look::Modern));
                }
            }
            SetupPage::Done | SetupPage::Restored => {}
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
                if let Some(r) = l.official_list {
                    put(r, SetupHit::OfficialList);
                }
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
                    self.setup_open_browse(db);
                } else {
                    self.setup_next(db);
                }
            }
            SetupHit::Restore => self.setup_restore(),
            SetupHit::AppLanguage => {
                let row = self.setup_layout().app_language;
                self.choice_menu = Some((Choice::Language, Rect::new(row.x, row.y - self.scroll_y, row.w, row.h)));
            }
            SetupHit::Look(look) => self.set_look(look, db),
            SetupHit::OwnFiles => self.cmds.push(AppCmd::PickLocalFolder),
            SetupHit::GoLibrary => self.setup_finish_in(MainTab::Library, db),
            SetupHit::Continue => self.setup_next(db),
            SetupHit::InstallRestored => self.setup_install_restored(),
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
            SetupHit::OfficialList => {
                if !cfg!(feature = "appstore") && self.converted_extensions && self.repos.is_empty() && !OFFICIAL_LIST.is_empty() {
                    self.setup_add_list(MediaKind::Manga, OFFICIAL_LIST.into(), db);
                }
            }
            SetupHit::ListBox(kind) => {
                let (code, title, hint) = match kind {
                    MediaKind::Manga => (PROMPT_SETUP_MANGA_LIST, self.tr("Manga list"), self.tr("Paste a manga list address")),
                    MediaKind::Anime => (PROMPT_SETUP_ANIME_LIST, self.tr("Anime list"), self.tr("Paste an anime list address")),
                    MediaKind::Novel => (PROMPT_SETUP_NOVEL_LIST, self.tr("Novel list"), self.tr("Paste a novel list address")),
                };
                let initial = self.setup_list_url(kind).to_string();
                self.cmds.push(AppCmd::ShowTextPrompt { kind: code, title: title.into(), hint: hint.into(), initial });
            }
            SetupHit::SearchLang => self.cmds.push(AppCmd::ShowTextPrompt {
                kind: PROMPT_SETUP_LANG_SEARCH,
                title: self.tr("Find a language").into(),
                hint: self.tr("Find a language").into(),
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
            self.toast(self.tr("No backup folder chosen"));
            self.cmds.push(AppCmd::PickAutoBackupFolder);
        }
        self.announce_auto_backup();
    }
}
