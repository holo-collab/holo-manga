//! Big-screen mode: a second, controller-driven interface inside the computer app. This file
//! holds the shared names, the saved switch and the rules for turning it on and off.

use super::*;
use super::{big_browse, big_grid, big_input, big_keyboard, big_kept, big_media, big_menu, big_search, big_title, big_updates};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadButton {
    A,
    B,
    X,
    Y,
    LB,
    RB,
    LT,
    RT,
    Menu,
    View,
    Pad(Dir),
}

/// x, y in -1..=1; y > 0 is up. `pad` tells two controllers apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadEvent {
    Down(PadButton),
    Up(PadButton),
    Stick { pad: u32, right: bool, x: f32, y: f32 },
    ReleaseAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BigPage {
    Grid,
    Updates,
    Browse,
    Site,
    Search,
    Title,
    Kept,
    Reader,
    Player,
}

/// Checked in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BigLayer {
    Keyboard,
    LanQr,
    Options,
    Menu,
    Versions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BigTab {
    Manga,
    Anime,
    Novels,
    Updates,
    Browse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Search,
    History,
    Downloads,
    Settings,
    Addons,
    Statistics,
    SyncFromPhone,
    Leave,
    Close,
}

#[derive(Clone, Debug)]
pub enum OptionsFor {
    Title(MangaItem),
    Chapter(usize),
    Site,
    /// A failed site page: Open in browser and Technical details.
    SiteError,
    /// The raw words of the failure, as a text panel.
    SiteErrorDetails,
    Description,
    /// Filters for big-screen global search (All / Manga / Anime, Pinned, Languages).
    SearchFilter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardFor {
    #[default]
    Search,
    Dialog,
}

#[derive(Clone, PartialEq, Eq)]
pub enum KeyboardEdit {
    Insert(String),
    Backspace,
    Left,
    Right,
    Submit,
    Close,
}

/// What was typed is never written out: a password goes through here too, so a log line or a
/// failed test shows `Insert(..)` and never the letters.
impl std::fmt::Debug for KeyboardEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyboardEdit::Insert(_) => f.write_str("Insert(..)"),
            KeyboardEdit::Backspace => f.write_str("Backspace"),
            KeyboardEdit::Left => f.write_str("Left"),
            KeyboardEdit::Right => f.write_str("Right"),
            KeyboardEdit::Submit => f.write_str("Submit"),
            KeyboardEdit::Close => f.write_str("Close"),
        }
    }
}

/// One thing the highlight can sit on; the rect is in window positions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub id: u64,
    pub rect: Rect,
}

/// How far a page can scroll, and where scrolled targets must stay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollRoom {
    pub max: f32,
    pub area: Rect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BigStatus {
    pub battery: Option<u8>,
    pub wifi: Option<bool>,
}

/// What the person last used: the words on screen name the right thing to press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BigInput {
    #[default]
    Pointer,
    Pad,
    Key,
}

#[derive(Clone, Debug, Default)]
pub struct BigState {
    pub last_input: BigInput,
    pub on: bool,
    pub focus: Option<u64>,
    pub focus_rect: Rect,
    pub focus_page: u64,
    pub scroll: f32,
    pub scroll_to: f32,
    /// Names the page the scroll belongs to; a different page starts at its top.
    pub(crate) scroll_key: u64,
    pub menu: Option<MenuEntry>,
    /// Where the side menu sent the person: the back stack's depth then, and the entry.
    pub menu_origin: Option<(usize, MenuEntry)>,
    pub status: BigStatus,
    pub first_start: bool,
    pub input_seen: bool,
    pub pan: (f32, f32),
    pub input: big_input::InputTimer,
    pub grid: big_grid::GridState,
    pub updates: big_updates::UpdatesState,
    pub browse: big_browse::BrowseState,
    pub search: big_search::SearchState,
    pub keyboard: Option<big_keyboard::Keyboard>,
    pub title: big_title::TitleState,
    pub options: Option<big_menu::BigOptions>,
    pub kept: big_kept::KeptState,
    pub media: big_media::MediaState,
    /// The host has a dialog or panel of its own open and drives it: buttons are queued in
    /// `host_presses` for it instead of going to the page or layer.
    pub host_owns: bool,
    pub host_presses: Vec<PadButton>,
    /// The press being handled came from a real keyboard's twin key, not a controller: a field
    /// opened by it takes the real keyboard's typing and Enter, and no on-screen keyboard opens.
    pub from_key: bool,
    /// The highlight engine's own memory (touch in progress, hook motion).
    pub nav: super::big_focus::NavState,
    #[cfg(any(test, feature = "samples"))]
    pub test_targets: Option<Vec<Target>>,
}

/// Dots per point a kept (ordinary) page is drawn at when the screen is 800 tall.
pub const KEPT_DP_AT_800: f32 = 1.65;

/// Shown when a first controller press turns the mode on by itself.
pub const BIG_ON_NOTE: &str = "Big-screen mode is on";

const TABS_2: [BigTab; 4] = [BigTab::Manga, BigTab::Anime, BigTab::Updates, BigTab::Browse];
const TABS_3: [BigTab; 5] = [BigTab::Manga, BigTab::Anime, BigTab::Novels, BigTab::Updates, BigTab::Browse];

impl AppState {
    pub fn big_on(&self) -> bool {
        self.big.on
    }

    pub fn big_page(&self) -> Option<BigPage> {
        if !self.big.on {
            return None;
        }
        Some(match self.screen {
            Screen::Main(MainTab::Library) => BigPage::Grid,
            Screen::Main(MainTab::Updates) => BigPage::Updates,
            // The Extensions page of Browse (where an extension is installed) is the normal
            // interface's page, driven by the highlight.
            Screen::Main(MainTab::Browse) if self.ext_page_open() => BigPage::Kept,
            Screen::Main(MainTab::Browse) => BigPage::Browse,
            Screen::SourceBrowse => BigPage::Site,
            Screen::GlobalSearch => BigPage::Search,
            Screen::MangaDetail => BigPage::Title,
            Screen::Reader => BigPage::Reader,
            Screen::Player => BigPage::Player,
            _ => BigPage::Kept,
        })
    }

    /// The page draws the top bar (clock, battery, Wi-Fi): the home pages, a site's page and a
    /// title's page. Search, the kept pages, the reader and the player show none.
    pub fn big_top_bar_shown(&self) -> bool {
        matches!(self.big_page(), Some(BigPage::Grid | BigPage::Updates | BigPage::Browse | BigPage::Site | BigPage::Title))
    }

    pub fn big_layer(&self) -> Option<BigLayer> {
        if !self.big.on {
            return None;
        }
        if self.big.keyboard.is_some() {
            Some(BigLayer::Keyboard)
        } else if self.lan_qr.is_some() {
            Some(BigLayer::LanQr)
        } else if self.big.options.is_some() {
            Some(BigLayer::Options)
        } else if self.big.menu.is_some() {
            Some(BigLayer::Menu)
        } else if self.pick_open()
            && matches!(self.big_page(), Some(BigPage::Title | BigPage::Updates | BigPage::Grid | BigPage::Browse | BigPage::Site | BigPage::Search))
        {
            // The big version list, on the title page and over any other big page that starts a pick.
            Some(BigLayer::Versions)
        } else {
            None
        }
    }

    pub fn big_tabs(&self) -> &'static [BigTab] {
        if self.has_novel_presence() { &TABS_3 } else { &TABS_2 }
    }

    fn big_home_tab(&self, s: &Screen) -> Option<BigTab> {
        match s {
            Screen::Main(MainTab::Library) => Some(match self.settings.media_kind {
                MediaKind::Manga => BigTab::Manga,
                MediaKind::Anime => BigTab::Anime,
                MediaKind::Novel => BigTab::Novels,
            }),
            Screen::Main(MainTab::Updates) => Some(BigTab::Updates),
            Screen::Main(MainTab::Browse) | Screen::SourceBrowse => Some(BigTab::Browse),
            _ => None,
        }
    }

    /// The lit tab; a title's page and search show the tab they came from.
    pub fn big_tab(&self) -> Option<BigTab> {
        match self.big_page()? {
            BigPage::Grid | BigPage::Updates | BigPage::Browse | BigPage::Site => self.big_home_tab(&self.screen),
            BigPage::Title | BigPage::Search => self.back_stack.iter().rev().find_map(|(s, _)| self.big_home_tab(s)),
            // A page the menu opened (Settings, History, Downloads...) belongs to the tab it was opened from.
            BigPage::Kept => self.big_home_tab(&self.screen).or_else(|| self.back_stack.iter().rev().find_map(|(s, _)| self.big_home_tab(s))),
            _ => None,
        }
    }

    pub fn bs_scale(&self) -> f32 {
        (self.height / 800.0).max(0.5)
    }

    pub fn kept_density(&self) -> f32 {
        self.bs_scale() * KEPT_DP_AT_800
    }

    /// Between the top bar (88) and the hints strip (64), scaled.
    pub fn big_content_rect(&self) -> Rect {
        let s = self.bs_scale();
        Rect::new(0.0, 88.0 * s, self.window_w(), self.height - 88.0 * s - 64.0 * s)
    }

    /// Turns the mode on or off and saves it. `by_hand` means the person chose it, so a
    /// first controller press never decides for them again.
    pub fn set_big_screen(&mut self, on: bool, by_hand: bool, db: &MangaDb) {
        self.settings.big_screen = on;
        if by_hand {
            self.settings.big_screen_chosen = true;
        }
        let _ = db.save_settings(&self.settings);
        self.big_switch_to(on);
    }

    fn big_switch_to(&mut self, on: bool) {
        let was_on = self.big.on;
        self.big.on = on;
        self.big.focus = None;
        self.big.menu = None;
        self.big.menu_origin = None;
        self.big.options = None;
        self.big.keyboard = None;
        if was_on && !on {
            // The keyboard's room and the search box laid for the big page go with the mode.
            self.keyboard_h = 0.0;
            if self.search_active {
                self.close_inline_search();
                self.sync_inline_search();
            }
        }
        if on && !was_on {
            // The normal search box and its words belong to the normal interface.
            if self.search_active {
                self.close_inline_search();
            }
            self.library_query.clear();
        }
        if on && !was_on && !matches!(self.screen, Screen::Reader | Screen::Player | Screen::Setup(_)) {
            self.back_stack.clear();
            self.screen = Screen::Main(MainTab::Library);
        }
        self.cmds.push(AppCmd::BigScreen { on });
        self.apply_ui_scale();
    }

    /// Decides at start whether the mode is on: the command line first (never saved), then
    /// the person's own choice, then a Steam Deck's game mode or the last saved state.
    pub fn big_start_choice(&mut self, arg: Option<bool>, deck_game_mode: bool, fresh: bool, db: &MangaDb) {
        let on = match arg {
            Some(v) => v,
            None if self.settings.big_screen_chosen => self.settings.big_screen,
            None => {
                let v = deck_game_mode || self.settings.big_screen;
                if v && !self.settings.big_screen {
                    self.settings.big_screen = true;
                    let _ = db.save_settings(&self.settings);
                }
                v
            }
        };
        // `--no-big-screen` never starts it, not even by a first controller press.
        self.big.first_start = fresh && arg.is_none() && !self.settings.big_screen_chosen;
        self.big.input_seen = false;
        if on != self.big.on {
            self.big_switch_to(on);
        }
    }

    /// The first input of a run says what the person holds: a controller on a first start
    /// turns the mode on. Returns whether the mode changed.
    pub fn big_note_input(&mut self, from_pad: bool, db: &MangaDb) -> bool {
        if self.big.input_seen {
            return false;
        }
        self.big.input_seen = true;
        if self.big.first_start && from_pad && !self.big.on {
            self.set_big_screen(true, false, db);
            self.toast(BIG_ON_NOTE);
            return true;
        }
        false
    }

    /// Names the page and list the scroll belongs to (no allocation: it runs every frame).
    fn big_scroll_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::mem::discriminant(&self.screen).hash(&mut h);
        if let Screen::Main(t) = &self.screen {
            std::mem::discriminant(t).hash(&mut h);
            std::mem::discriminant(&self.settings.media_kind).hash(&mut h);
        }
        self.back_stack.len().hash(&mut h);
        if matches!(self.screen, Screen::SourceBrowse) {
            std::mem::discriminant(&self.browse_feed).hash(&mut h);
            self.active_source.as_ref().map(|s| s.id).hash(&mut h);
        }
        h.finish().max(1)
    }

    /// Every big page shares one scroll number, so a page that is entered (or whose list is
    /// replaced) starts at its top and a page whose list got shorter is put back in range.
    /// Called before anything reads the scroll.
    pub(crate) fn big_settle_scroll(&mut self) {
        if !self.big.on {
            return;
        }
        let key = self.big_scroll_key();
        if self.big.scroll_key != key {
            if self.big.scroll_key != 0 {
                self.big.scroll = 0.0;
                self.big.scroll_to = 0.0;
            }
            self.big.scroll_key = key;
        }
        if matches!(self.big_page(), Some(BigPage::Reader | BigPage::Player)) {
            return;
        }
        let max = self.big_room().max.max(0.0);
        self.big.scroll = self.big.scroll.clamp(0.0, max);
        self.big.scroll_to = self.big.scroll_to.clamp(0.0, max);
    }

    /// Walks Manga, Anime, Updates, Browse; no wrap. False at either end.
    pub fn big_switch_tab(&mut self, delta: i32, db: &MangaDb) -> bool {
        let Some(cur) = self.big_tab() else { return false };
        let tabs = self.big_tabs();
        let i = tabs.iter().position(|t| *t == cur).unwrap_or(0) as i32 + delta;
        if i < 0 || i >= tabs.len() as i32 {
            return false;
        }
        // HOLO_TAB_LOG=1 prints how long each part of a switch took on the interface thread.
        let log = std::env::var_os("HOLO_TAB_LOG").is_some();
        let t0 = std::time::Instant::now();
        let mut kind_ms = 0.0;
        let mut step = |me: &mut Self, f: &mut dyn FnMut(&mut Self)| {
            let t = std::time::Instant::now();
            f(me);
            t.elapsed().as_secs_f64() * 1000.0
        };
        match tabs[i as usize] {
            BigTab::Manga => {
                kind_ms = step(self, &mut |s| s.switch_main_tab_of_kind(MainTab::Library, MediaKind::Manga, db));
            }
            BigTab::Anime => {
                kind_ms = step(self, &mut |s| s.switch_main_tab_of_kind(MainTab::Library, MediaKind::Anime, db));
            }
            BigTab::Novels => {
                kind_ms = step(self, &mut |s| s.switch_main_tab_of_kind(MainTab::Library, MediaKind::Novel, db));
            }
            BigTab::Updates => {
                match self.tab_kept_kind(MainTab::Updates) {
                    Some(k) => self.switch_main_tab_of_kind(MainTab::Updates, k, db),
                    None => self.switch_main_tab(MainTab::Updates, db),
                }
                self.bs_updates_reload(db);
            }
            BigTab::Browse => match self.tab_kept_kind(MainTab::Browse) {
                Some(k) => self.switch_main_tab_of_kind(MainTab::Browse, k, db),
                None => self.switch_main_tab(MainTab::Browse, db),
            },
        }
        if log {
            eprintln!("tab switch to {:?}: {:.1} ms in all, {:.1} ms of it choosing media kind", tabs[i as usize], t0.elapsed().as_secs_f64() * 1000.0, kind_ms);
        }
        true
    }

    /// Opens search (on one site when given): the page, its text box and the keyboard.
    pub fn big_open_search(&mut self, site: Option<SourceInfo>, db: &MangaDb) {
        self.bs_open_search(site, db);
    }

    /// Opens the options list for a title, chapter, site or description (see `big_menu.rs`).
    pub fn big_open_options(&mut self, of: OptionsFor) {
        self.bs_open_options(of);
    }

    /// Opens the on-screen keyboard (see `big_keyboard.rs`).
    pub fn big_open_keyboard(&mut self, for_: KeyboardFor) {
        self.bs_open_keyboard(for_);
    }

    /// A big page or layer takes touches and the mouse.
    pub fn big_owns_input(&self) -> bool {
        // A panel of the normal interface over a big page takes its own touches (as on a kept
        // page); the big page behind it does not.
        (matches!(
            self.big_page(),
            Some(BigPage::Grid | BigPage::Updates | BigPage::Browse | BigPage::Site | BigPage::Search | BigPage::Title)
        ) && !self.big_kept_panel_over_page())
            || self.big_layer().is_some()
    }
}
