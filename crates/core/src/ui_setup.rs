//! The first-start guide: Welcome, Storage, Lists, Languages, Done. This is only the
//! order and what each move saves; the pages are drawn elsewhere.

use super::*;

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
            self.setup_go(SetupPage::Languages, db);
        }
    }
}
