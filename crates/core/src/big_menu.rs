//! Big-screen mode: the side menu (opened with the Menu button) and the options lists (opened
//! with Y). Both are layers over the page; their rows are laid out once, in `big_panel_layout`,
//! which the drawing reads too.

/// What one row of an options list does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptAct {
    Open,
    MarkAllRead,
    DownloadUnread,
    ToggleLibrary,
    SortFilter,
    ChapterAct(SelAction),
    Popular,
    Latest,
    SearchSite,
    Filters,
    SiteSettings,
    /// Opens the site's own list (Popular, Latest, search, filters) from a cover's list.
    SiteOptions,
    /// Opens the title's whole description from the title page's list.
    ShowDescription,
    /// Opens the title's tracking sheet from the title page's list (the normal page's Tracking button).
    Tracking,
    /// A failed site page's list: open the site in the browser.
    OpenBrowser,
    /// A failed site page's list: the raw words of the failure.
    TechDetails,
    /// Big-screen search filter options.
    SearchKind(super::big_search::BigSearchKind),
    SearchTogglePinned,
    SearchLanguages,
    Close,
}

/// An open options list: its head, its rows and (for a description) the text above them.
/// `of` says what the rows act on.
#[derive(Clone, Debug, Default)]
pub struct BigOptions {
    pub title: String,
    pub rows: Vec<(String, OptAct)>,
    pub text: Option<String>,
    pub of: Option<OptionsFor>,
}

use super::big_parts::{menu_geom, options_geom};
use super::*;
use std::collections::BTreeSet;

/// Where the open side menu or options list and its rows sit; the drawing reads it, so the
/// picture and the highlight's targets cannot disagree.
#[derive(Clone, Debug)]
pub struct PanelLayout {
    pub panel: Rect,
    /// An options list opens from the right edge, the side menu from the left.
    pub right: bool,
    pub head: String,
    pub rows: Vec<(Rect, String)>,
    /// A description's words and the room they have.
    pub text: Option<(String, Rect)>,
}

const MENU_ROWS: [(MenuEntry, &str); 9] = [
    (MenuEntry::Search, "Search"),
    (MenuEntry::History, "History"),
    (MenuEntry::Downloads, "Downloads"),
    (MenuEntry::Settings, "Settings"),
    (MenuEntry::Addons, "Add-ons"),
    (MenuEntry::Statistics, "Statistics"),
    (MenuEntry::SyncFromPhone, "Import (QR / Code)"),
    (MenuEntry::Leave, "Leave big-screen mode"),
    (MenuEntry::Close, "Close Holo Manga"),
];

/// Row ids: the menu's and the options list's never meet, they are never open together.
const MENU_ID: u64 = 0x6D00;
const OPTIONS_ID: u64 = 0x6F00;
const LAN_QR_ID: u64 = 0x7100;

impl AppState {
    /// The open layer's panel and rows: the options list when one is open, else the side menu.
    pub fn big_panel_layout(&self) -> Option<PanelLayout> {
        let (w, h) = (self.window_w(), self.height);
        let g = menu_geom(w, h);
        if let Some(o) = self.big.options.as_ref() {
            let og = options_geom(w, h, o.text.is_some());
            if o.text.is_some() {
                // The words fill the panel; the one row sits at its foot.
                return Some(PanelLayout { panel: og.panel, right: true, head: o.title.clone(), rows: o.rows.iter().map(|r| (og.foot_row, r.0.clone())).collect(), text: o.text.clone().map(|t| (t, og.words)) });
            }
            let rows = o.rows.iter().enumerate().map(|(i, r)| (Rect::new(og.row_x, g.first_row + i as f32 * (g.row_h + g.row_gap), og.row_w, g.row_h), r.0.clone())).collect();
            return Some(PanelLayout { panel: og.panel, right: true, head: o.title.clone(), rows, text: None });
        }
        self.big.menu?;
        let n = MENU_ROWS.len() as f32;
        let avail_h = (g.panel.h - g.first_row - g.row_gap).max(1.0);
        let step = (g.row_h + g.row_gap).min(avail_h / n);
        let rh = (step - g.row_gap).max(36.0);
        let rows = MENU_ROWS
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    Rect::new(g.pad_x, g.first_row + i as f32 * step, g.panel.w - g.border - 2.0 * g.pad_x, rh),
                    self.menu_row_label(r.0, r.1),
                )
            })
            .collect();
        Some(PanelLayout { panel: g.panel, right: false, head: self.tr("Menu").into(), rows, text: None })
    }

    /// A menu row's words; the Leave row also names the key that does the same on a keyboard
    /// (a little shorter then, so both fit the row).
    fn menu_row_label(&self, e: MenuEntry, name: &str) -> String {
        if e == MenuEntry::Leave && !self.big_leave_key.is_empty() {
            self.tr("Leave big-screen ({key})").replace("{key}", &self.big_leave_key)
        } else {
            self.tr(name).to_string()
        }
    }

    pub(crate) fn bs_menu_targets(&self) -> Vec<Target> {
        let Some(l) = self.big_panel_layout().filter(|_| self.big.options.is_none()) else { return Vec::new() };
        let mut ts: Vec<Target> = l.rows.iter().enumerate().map(|(i, r)| Target { id: MENU_ID + i as u64, rect: r.0 }).collect();
        // The menu opens on the entry it names: that one comes first.
        if let Some(at) = self.big.menu.and_then(|e| MENU_ROWS.iter().position(|r| r.0 == e)) {
            ts.rotate_left(at);
        }
        ts
    }

    pub(crate) fn bs_menu_press(&mut self, b: PadButton, _now_ms: u64, db: &MangaDb) -> bool {
        match b {
            PadButton::Pad(d) => {
                self.big_move(d);
            }
            PadButton::A => {
                let Some(t) = self.big_focus_target() else { return true };
                if let Some(e) = t.id.checked_sub(MENU_ID).and_then(|i| MENU_ROWS.get(i as usize)).map(|r| r.0) {
                    self.menu_run(e, db);
                }
            }
            PadButton::B | PadButton::Menu => self.big.menu = None,
            _ => {}
        }
        true
    }

    pub(crate) fn bs_menu_hints(&self) -> Vec<(PadButton, &'static str)> {
        vec![(PadButton::A, "Select"), (PadButton::B, "Close menu")]
    }

    pub(crate) fn bs_lan_qr_targets(&self) -> Vec<Target> {
        if self.lan_qr.is_none() {
            return Vec::new();
        }
        let g = super::big_parts::lan_qr_geom(self.window_w(), self.height);
        vec![Target { id: LAN_QR_ID, rect: g.button }]
    }

    pub(crate) fn bs_lan_qr_press(&mut self, b: PadButton, _now_ms: u64, db: &MangaDb) -> bool {
        match b {
            PadButton::A | PadButton::B => {
                self.close_lan_qr_receive(db);
                true
            }
            _ => true,
        }
    }

    pub(crate) fn bs_lan_qr_hints(&self) -> Vec<(PadButton, &'static str)> {
        let a_label = match self.lan_qr.as_ref().map(|q| &q.phase) {
            Some(LanQrPhase::Done { .. }) => self.tr("Open Library"),
            _ => self.tr("Cancel"),
        };
        vec![(PadButton::A, a_label), (PadButton::B, self.tr("Back"))]
    }

    /// Remembers where B must bring the person back to the menu. A page the menu opened from a
    /// page it had already opened keeps the first place, so B walks back page by page and the
    /// menu reopens over the home, not over the middle page.
    fn note_menu_origin(&mut self, e: MenuEntry) {
        let depth = self.back_stack.len();
        match self.big.menu_origin {
            Some((d, _)) if depth > d => {}
            _ => self.big.menu_origin = Some((depth, e)),
        }
    }

    /// Does what a menu entry says. The menu closes first; a page it opens remembers the menu,
    /// so B comes back to the menu on that entry.
    pub(crate) fn menu_run(&mut self, e: MenuEntry, db: &MangaDb) {
        self.big.menu = None;
        let page = match e {
            MenuEntry::Search => {
                // B from Search comes back to the menu, as from the other pages it opens.
                self.note_menu_origin(e);
                return self.big_open_search(None, db);
            }
            MenuEntry::SyncFromPhone => {
                return self.open_lan_qr_receive();
            }
            MenuEntry::Leave => return self.set_big_screen(false, true, db),
            MenuEntry::Close => return self.cmds.push(AppCmd::ExitApp),
            MenuEntry::History => Screen::Main(MainTab::History),
            MenuEntry::Downloads => Screen::Downloads,
            MenuEntry::Settings => Screen::Settings,
            MenuEntry::Addons => Screen::Addons,
            MenuEntry::Statistics => {
                self.note_menu_origin(e);
                self.open_statistics(db);
                return;
            }
        };
        self.note_menu_origin(e);
        self.push_screen(page);
        if e == MenuEntry::History {
            let kind = self.kind();
            self.reload_history(db, kind);
        }
    }

    /// Opens the options list for what is highlighted: a title, a chapter, a site or a
    /// description. Nothing opens when there is nothing to list.
    pub(crate) fn bs_open_options(&mut self, of: OptionsFor) {
        if !self.big_on() {
            return;
        }
        let kind_anime = self.kind() == 1;
        let o = match &of {
            OptionsFor::Title(m) => {
                let anime = m.kind == 1;
                let page = self.big_page();
                let mut rows = vec![
                    (self.tr("Open").to_string(), OptAct::Open),
                    ((if anime { self.tr("Mark all watched") } else { self.tr("Mark all read") }).to_string(), OptAct::MarkAllRead),
                    ((if anime { self.tr("Download unwatched") } else { self.tr("Download unread") }).to_string(), OptAct::DownloadUnread),
                    ((if m.in_library { self.tr("Remove from library") } else { self.tr("Add to library") }).to_string(), OptAct::ToggleLibrary),
                ];
                // A title the library has no row for yet (a site's cover) has nothing to mark or download.
                if m.id == 0 {
                    rows.retain(|r| !matches!(r.1, OptAct::MarkAllRead | OptAct::DownloadUnread));
                }
                match page {
                    Some(BigPage::Grid) => rows.push((self.tr("Sort and filter").to_string(), OptAct::SortFilter)),
                    // On the title's own page "Open" would open the page it is on; the
                    // description and the site's list are one row away instead.
                    Some(BigPage::Title) => {
                        rows.remove(0);
                        // The normal page's Tracking button, one row away (it shows only while a list site is signed in).
                        if self.tracking_button_shown() {
                            rows.push((self.tracking_more_label(), OptAct::Tracking));
                        }
                        rows.push((self.tr("Description").to_string(), OptAct::ShowDescription));
                    }
                    Some(BigPage::Site) if self.active_source.is_some() => {
                        rows.push(((if self.filters_changed() { self.tr("Filters (active)") } else { self.tr("Filters") }).to_string(), OptAct::Filters));
                        rows.push((self.tr("This site").to_string(), OptAct::SiteOptions));
                    }
                    _ => {}
                }
                BigOptions { title: m.title.clone(), rows, text: None, of: Some(of.clone()) }
            }
            OptionsFor::Chapter(i) => {
                let Some(c) = self.visible_detail_chapters().get(*i).cloned() else { return };
                let anime = self.detail_manga.as_ref().map_or(kind_anime, |m| m.kind == 1);
                let row = |a: SelAction| (self.tr(a.label_for(true, anime)).to_string(), OptAct::ChapterAct(a));
                let first = if c.read { SelAction::MarkUnread } else { SelAction::MarkRead };
                let last = if c.downloaded_path.is_empty() { SelAction::Download } else { SelAction::DeleteDownloads };
                BigOptions { title: c.name.clone(), rows: vec![row(first), row(SelAction::EarlierRead), row(last)], text: None, of: Some(of.clone()) }
            }
            OptionsFor::Site => {
                let Some(src) = self.active_source.clone() else { return };
                let mut rows = vec![(self.tr("Popular").to_string(), OptAct::Popular)];
                if src.supports_latest {
                    rows.push((self.tr("Latest").to_string(), OptAct::Latest));
                }
                rows.push((self.tr("Search this site").to_string(), OptAct::SearchSite));
                rows.push((self.tr("Filters").to_string(), OptAct::Filters));
                if src.configurable {
                    rows.push((self.tr("Site settings").to_string(), OptAct::SiteSettings));
                }
                BigOptions { title: src.name, rows, text: None, of: Some(of.clone()) }
            }
            OptionsFor::SiteError => {
                let mut rows = Vec::new();
                if self.active_source.as_ref().is_some_and(|s| !s.base_url.is_empty()) {
                    rows.push((self.tr("Open in browser").to_string(), OptAct::OpenBrowser));
                }
                rows.push((self.tr("Technical details").to_string(), OptAct::TechDetails));
                BigOptions { title: self.active_source.as_ref().map_or(String::new(), |s| s.name.clone()), rows, text: None, of: Some(of.clone()) }
            }
            OptionsFor::SiteErrorDetails => {
                let Some(raw) = self.browse_error.clone() else { return };
                let title = self.browse_error_words().map_or(String::new(), |(h, _)| h);
                BigOptions { title, rows: vec![(self.tr("Close").to_string(), OptAct::Close)], text: Some(raw), of: Some(of.clone()) }
            }
            OptionsFor::Description => {
                let Some(m) = self.detail_manga.as_ref() else { return };
                let plain = crate::model::plain_description(&m.description);
                let text = if plain.is_empty() { self.tr("There is no description.").to_string() } else { plain };
                BigOptions { title: m.title.clone(), rows: vec![(self.tr("Close").to_string(), OptAct::Close)], text: Some(text), of: Some(of.clone()) }
            }
            OptionsFor::SearchFilter => {
                use super::big_search::BigSearchKind;
                let mark = |on: bool, s: &str| if on { format!("{s} · active") } else { s.to_string() };
                let k = self.big.search.kind;
                let rows = vec![
                    (mark(k == BigSearchKind::All, self.tr("All (Manga & Anime)")), OptAct::SearchKind(BigSearchKind::All)),
                    (mark(k == BigSearchKind::Manga, self.tr("Manga only")), OptAct::SearchKind(BigSearchKind::Manga)),
                    (mark(k == BigSearchKind::Anime, self.tr("Anime only")), OptAct::SearchKind(BigSearchKind::Anime)),
                    (mark(self.search_pinned_only, self.tr("Pinned sources only")), OptAct::SearchTogglePinned),
                    (self.tr("Languages").to_string(), OptAct::SearchLanguages),
                ];
                BigOptions { title: self.tr("Filter search").into(), rows, text: None, of: Some(of.clone()) }
            }
        };
        if self.big.focus_page == self.big_focus_key_for(Some(BigLayer::Options)) {
            self.big.focus = None;
            self.big.focus_page = 0;
        }
        self.big.options = Some(o);
    }

    pub(crate) fn bs_options_targets(&self) -> Vec<Target> {
        let Some(l) = self.big_panel_layout().filter(|_| self.big.options.is_some()) else { return Vec::new() };
        l.rows.iter().enumerate().map(|(i, r)| Target { id: OPTIONS_ID + i as u64, rect: r.0 }).collect()
    }

    pub(crate) fn bs_options_press(&mut self, b: PadButton, _now_ms: u64, db: &MangaDb) -> bool {
        match b {
            PadButton::Pad(d) => {
                self.big_move(d);
            }
            PadButton::A => {
                let Some(t) = self.big_focus_target() else { return true };
                let Some(i) = t.id.checked_sub(OPTIONS_ID) else { return true };
                let Some(o) = self.big.options.take() else { return true };
                if let Some((_, act)) = o.rows.get(i as usize) {
                    self.options_run(*act, o.of.clone(), db);
                }
            }
            PadButton::B => self.big.options = None,
            _ => {}
        }
        true
    }

    pub(crate) fn bs_options_hints(&self) -> Vec<(PadButton, &'static str)> {
        vec![(PadButton::A, "Select"), (PadButton::B, "Close")]
    }

    /// Does what an options row says; the list is already closed.
    fn options_run(&mut self, act: OptAct, of: Option<OptionsFor>, db: &MangaDb) {
        match (act, of) {
            (OptAct::Close, _) => {}
            (OptAct::SortFilter, _) => self.lib_sheet_open = true,
            (OptAct::SiteOptions, _) => self.big_open_options(OptionsFor::Site),
            (OptAct::ShowDescription, _) => self.big_open_options(OptionsFor::Description),
            (OptAct::Tracking, _) => self.open_tracking_sheet(db),
            (OptAct::Open, Some(OptionsFor::Title(m))) => self.open_manga_detail(m, db),
            (OptAct::MarkAllRead, Some(OptionsFor::Title(m))) => self.mark_titles_read(&[m], db),
            (OptAct::DownloadUnread, Some(OptionsFor::Title(m))) => self.download_titles_unread(&[m], db),
            (OptAct::ToggleLibrary, Some(OptionsFor::Title(m))) => {
                if m.id != 0 && self.detail_manga.as_ref().is_some_and(|d| d.id == m.id) {
                    if m.in_library {
                        self.ask_remove_from_library();
                    } else {
                        self.toggle_detail_library(db);
                    }
                } else if m.in_library {
                    self.remove_titles(&[m], db);
                } else if let Ok(saved) = db.upsert_manga(&m) {
                    let cat = self.active_category.unwrap_or(0);
                    let _ = db.set_in_library(saved.id, true, cat);
                    self.reload_library(db);
                    self.toast(self.tr("Added to Library"));
                }
            }
            (OptAct::ChapterAct(a), Some(OptionsFor::Chapter(i))) => {
                let Some(id) = self.visible_detail_chapters().get(i).map(|c| c.id) else { return };
                self.chapter_selection = Some(ChapterSelection { ids: BTreeSet::from([id]), anchor: Some(id), keep: false });
                self.run_selection_action(a, db);
                // Deleting a download asks a second time in the normal interface; choosing the row
                // from a list was the asking.
                if a == SelAction::DeleteDownloads && self.chapter_selection.is_some() {
                    self.run_selection_action(a, db);
                }
                self.clear_chapter_selection();
            }
            (OptAct::OpenBrowser, Some(OptionsFor::SiteError)) => {
                if let Some(src) = self.active_source.as_ref() {
                    self.cmds.push(AppCmd::OpenWebView { url: src.base_url.clone(), title: src.name.clone() });
                }
            }
            (OptAct::TechDetails, Some(OptionsFor::SiteError)) => self.big_open_options(OptionsFor::SiteErrorDetails),
            (OptAct::Popular, Some(OptionsFor::Site)) => self.set_browse_feed(BrowseFeed::Popular, String::new()),
            (OptAct::Latest, Some(OptionsFor::Site)) => self.set_browse_feed(BrowseFeed::Latest, String::new()),
            (OptAct::SearchSite, Some(OptionsFor::Site)) => {
                let src = self.active_source.clone();
                self.big_open_search(src, db);
            }
            (OptAct::Filters, _) => self.open_source_filters(),
            (OptAct::SiteSettings, Some(OptionsFor::Site)) => {
                if let Some(source_id) = self.active_source.as_ref().map(|s| s.id) {
                    self.cmds.push(AppCmd::OpenSourceSettings { source_id });
                }
            }
            (OptAct::SearchKind(kind), Some(OptionsFor::SearchFilter)) => {
                if self.big.search.kind != kind {
                    self.big.search.kind = kind;
                    if let Some(q) = self.big.search.asked.clone() {
                        self.start_global_search(q);
                    }
                }
            }
            (OptAct::SearchTogglePinned, Some(OptionsFor::SearchFilter)) => {
                self.set_search_pinned_only(!self.search_pinned_only);
            }
            (OptAct::SearchLanguages, Some(OptionsFor::SearchFilter)) => {
                self.open_language_picker();
            }
            _ => {}
        }
    }
}

/// The state for one of this page's samples: the side menu on each kind of home tab (and
/// without the add-on), and the options lists for a manga, an anime and an add-on title, a
/// chapter, a site and a description. Titles are made up.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn menu_sample(kind: super::big_samples::BigKind, s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    use super::big_samples::BigKind::*;
    let (db, mut st) = super::modal_samples::base(s);
    st.set_window_width(s.width);
    st.sources = vec![
        SourceInfo { id: 5, name: "Site One".into(), lang: "en".into(), supports_latest: true, configurable: true, ..Default::default() },
        SourceInfo { id: 6, name: "Site Two".into(), lang: "en".into(), ..Default::default() },
    ];
    let anime = matches!(kind, MenuAnime | OptionsAnime | OptionsAddon);
    let source = if matches!(kind, OptionsAddon) { crate::addons::TORRENTIO_ANIME } else { 5 };
    for i in 0..12 {
        let m = MangaItem {
            source_id: source,
            url: format!("/m/{i}"),
            title: if matches!(kind, OptionsAddon) { format!("Placeholder film {i}") } else { format!("Title {i}") },
            in_library: true,
            kind: anime as i32,
            unread_count: 3,
            description: "A made-up story used only to fill this sample. ".repeat(30),
            ..Default::default()
        };
        let m = db.upsert_manga(&m).ok()?;
        let chapters: Vec<ChapterItem> = (1..=4)
            .rev()
            .map(|c| ChapterItem {
                url: format!("/c{c}"),
                name: format!("{} {c}", if anime { "Episode" } else { "Chapter" }),
                chapter_number: c as f32,
                read: c == 1,
                downloaded_path: if c == 2 { "/dl/2".into() } else { String::new() },
                ..Default::default()
            })
            .collect();
        db.sync_chapters(m.id, &chapters, 100).ok()?;
        // The first one is read and the second is downloaded.
        for c in db.list_chapters(m.id).ok()? {
            match c.chapter_number as i32 {
                1 => db.set_chapters_read(&[c.id], true).ok()?,
                2 => db.set_chapter_downloaded(c.id, "/dl/2").ok()?,
                _ => {}
            }
        }
    }
    st.load_from_db(&db);
    st.torrentio_ready = !matches!(kind, MenuNoAddon);
    st.settings.media_kind = if anime { MediaKind::Anime } else { MediaKind::Manga };
    st.reload_library(&db);
    st.screen = Screen::Main(match kind {
        MenuUpdates => MainTab::Updates,
        MenuBrowse => MainTab::Browse,
        _ => MainTab::Library,
    });
    st.big.on = true;
    match kind {
        Menu => st.big.menu = Some(MenuEntry::Search),
        MenuAnime => st.big.menu = Some(MenuEntry::History),
        MenuUpdates => st.big.menu = Some(MenuEntry::Downloads),
        MenuBrowse => st.big.menu = Some(MenuEntry::Settings),
        MenuNoAddon => st.big.menu = Some(MenuEntry::Addons),
        Options | OptionsAnime | OptionsAddon => {
            let item = st.visible_library().first().cloned()?;
            st.big_open_options(OptionsFor::Title(item));
        }
        OptionsChapter | OptionsDescription => {
            let item = st.visible_library().first().cloned()?;
            st.open_manga_detail(item, &db);
            st.take_cmds();
            st.big_open_options(if kind == OptionsChapter { OptionsFor::Chapter(0) } else { OptionsFor::Description });
        }
        OptionsSite => {
            st.active_source = st.sources.first().cloned();
            st.push_screen(Screen::SourceBrowse);
            st.big_open_options(OptionsFor::Site);
        }
        _ => return None,
    }
    Some((db, st))
}
