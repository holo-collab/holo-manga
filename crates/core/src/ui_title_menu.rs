//! The title page's buttons under the cover (In library, Download, More), the small pop-up
//! lists that Download, More and a phone's "Filter & sort" open, and what each line does.

use super::*;

/// The action buttons under a title's cover (Classic look), left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleButton {
    Library,
    Download,
    Info,
    More,
}

/// Which pop-up list is open on the title page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleMenu {
    Download,
    More,
    Filter,
    /// "Search for this", from a tag or an author's name (ui_title_search.rs).
    Search,
    /// Which script this title's pages are read as when translated.
    TranslateFrom,
}

/// What a line in one of those lists does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleAct {
    /// Download this many unread chapters, oldest first (`usize::MAX`: all of them).
    Download(usize),
    OpenWebsite,
    AddToCategory,
    MarkAllRead,
    FindElsewhere,
    RemoveFromLibrary,
    Migrate,
    TogglePrivate,
    CopyTitle,
    SelectText,
    /// Opens the list that says which script this title's pages are read as.
    TranslateFrom,
    /// A line of that list: the script (None: follow the source).
    PickTranslateFrom(Option<holo_translate::lines::Script>),
    /// The tracking sheet (only while a list site is signed in).
    Tracking,
    HideRepeats,
    UnreadOnly,
    NewestFirst,
    OldestFirst,
    /// The first line of the search list: names what is searched, and does nothing.
    Header,
    SearchLibrary,
    SearchSource,
    SearchAll,
}

/// One line of a pop-up list. `tick` is Some for lines that are on or off.
#[derive(Clone, Debug, PartialEq)]
pub struct TitleMenuItem {
    pub label: String,
    pub tick: Option<bool>,
    pub act: TitleAct,
    /// Red words (Remove from library).
    pub danger: bool,
    /// A rule is drawn above this line.
    pub rule_before: bool,
}

const MENU_ROW: f32 = 48.0;

/// A group name worth showing under a chapter. A site that has no group name says
/// "Unknown": nothing worth showing (the line is left out).
pub fn shown_scanlator(s: &str) -> &str {
    let t = s.trim();
    if t.eq_ignore_ascii_case("unknown") { "" } else { t }
}

/// An author worth showing under a title. A site that has no author says "Unknown": nothing
/// worth showing (the line is left out, as for a group name).
pub fn shown_author(s: &str) -> &str {
    let t = s.trim();
    if t.eq_ignore_ascii_case("unknown") { "" } else { t }
}

impl AppState {
    /// The top of the title's info block on screen (it scrolls with the list on a phone).
    fn title_info_top(&self) -> f32 {
        let hb = self.header_bottom();
        if self.detail_is_two_pane() { hb } else { hb - self.scroll_y }
    }

    /// The three buttons under the cover and where they are.
    pub fn title_action_buttons(&self) -> Vec<(Rect, TitleButton)> {
        let d = self.density;
        let left_w = if self.detail_is_two_pane() { self.detail_left_pane_w() } else { self.width };
        let y = self.title_info_top() + 180.0 * d;
        let keeps = self.title_keeps_files();
        let show_info = self.info_button_shown();
        let buttons: Vec<TitleButton> = [TitleButton::Library, TitleButton::Download, TitleButton::Info, TitleButton::More]
            .into_iter()
            .filter(|b| (keeps || *b != TitleButton::Download) && (show_info || *b != TitleButton::Info))
            .collect();
        let w = left_w / buttons.len() as f32;
        buttons.into_iter().enumerate().map(|(i, b)| (Rect::new(i as f32 * w, y, w, 58.0 * d), b)).collect()
    }

    /// The chapter list's header on screen.
    pub fn detail_ch_header_y(&self) -> f32 {
        if self.detail_is_two_pane() {
            self.header_bottom()
        } else {
            self.title_info_top() + self.detail_ch_hdr_y.max(DETAIL_CH_HDR_MIN * self.density)
        }
    }

    /// A phone's one "Filter & sort" button over the chapter list. A wide window keeps the
    /// three separate buttons (see [AppState::detail_chip]).
    pub fn detail_filter_button(&self) -> Option<Rect> {
        if self.detail_is_two_pane() {
            return None;
        }
        let d = self.density;
        let w = 124.0 * d;
        Some(Rect::new(self.width - 14.0 * d - w, self.detail_ch_header_y() + 6.0 * d, w, 36.0 * d))
    }

    /// Something in the Filter & sort list is not the usual, so its button lights up.
    pub fn detail_filter_active(&self) -> bool {
        self.settings.dedup_chapters || self.detail_unread_only || self.detail_chapters_asc
    }

    pub fn open_title_menu(&mut self, menu: TitleMenu) {
        if menu == TitleMenu::Download && !self.title_keeps_files() {
            return;
        }
        self.title_menu = Some(menu);
        self.menu_ghost = None;
        // The sheet's lines are worked out once, as they are when it opens.
        self.dl_snapshot = (menu == TitleMenu::Download && (self.phone_layout() || self.desk_title())).then(|| std::sync::Arc::new(self.dl_choices()));
    }

    /// The lines of the open list.
    pub fn title_menu_items(&self) -> Vec<TitleMenuItem> {
        let Some(menu) = self.title_menu else { return Vec::new() };
        if menu == TitleMenu::Search {
            return self.title_search_items();
        }
        let Some(m) = self.detail_manga.as_ref() else { return Vec::new() };
        let anime = m.kind == 1;
        let item = |label: &str, tick: Option<bool>, act: TitleAct| TitleMenuItem { label: label.to_string(), tick, act, danger: false, rule_before: false };
        match menu {
            TitleMenu::Download => {
                let (one, many, all) = if anime {
                    (self.tr("Next episode"), self.tr("Next {n} episodes"), self.tr("All unwatched episodes"))
                } else {
                    (self.tr("Next chapter"), self.tr("Next {n} chapters"), self.tr("All unread chapters"))
                };
                vec![
                    item(one, None, TitleAct::Download(1)),
                    item(&many.replace("{n}", "5"), None, TitleAct::Download(5)),
                    item(&many.replace("{n}", "10"), None, TitleAct::Download(10)),
                    item(all, None, TitleAct::Download(usize::MAX)),
                ]
            }
            TitleMenu::More => {
                let private = if m.in_library && m.is_private { self.tr("Move back to the library") } else { self.tr("Move to the private library") };
                let mut v = Vec::new();
                // The category list is the glass phone's (the Library's own menu).
                if m.in_library && self.glass_page() {
                    v.push(item(self.tr("Add to category"), None, TitleAct::AddToCategory));
                }
                v.push(item(if anime { self.tr("Mark all as watched") } else { self.tr("Mark all as read") }, None, TitleAct::MarkAllRead));
                v.push(item(self.tr("Open in browser"), None, TitleAct::OpenWebsite));
                v.push(item(self.tr("Find on other sites"), None, TitleAct::FindElsewhere));
                v.push(item(self.tr("Move to another source"), None, TitleAct::Migrate));
                v.push(item(private, None, TitleAct::TogglePrivate));
                v.push(item(self.tr("Copy title"), None, TitleAct::CopyTitle));
                v.push(item(self.tr("Select text to copy"), None, TitleAct::SelectText));
                if !anime {
                    v.push(item(self.tr("Translate from"), None, TitleAct::TranslateFrom));
                }
                if m.in_library {
                    v.push(TitleMenuItem { danger: true, rule_before: true, ..item(self.tr("Remove from library"), None, TitleAct::RemoveFromLibrary) });
                }
                v
            }
            TitleMenu::Search => Vec::new(),
            TitleMenu::TranslateFrom => {
                let cur = self.settings.translate_from.get(&m.id).map(String::as_str);
                let mut v = vec![item(self.tr("Automatic"), Some(cur.is_none()), TitleAct::PickTranslateFrom(None))];
                for (code, script, name) in super::ui_translate::FROM_CHOICES {
                    v.push(item(name, Some(cur == Some(code)), TitleAct::PickTranslateFrom(Some(script))));
                }
                v
            }
            TitleMenu::Filter => vec![
                item(self.tr("Hide repeats"), Some(self.settings.dedup_chapters), TitleAct::HideRepeats),
                item(if anime { self.tr("Unwatched only") } else { self.tr("Unread only") }, Some(self.detail_unread_only), TitleAct::UnreadOnly),
                item(self.tr("Newest first"), Some(!self.detail_chapters_asc), TitleAct::NewestFirst),
                item(self.tr("Oldest first"), Some(self.detail_chapters_asc), TitleAct::OldestFirst),
            ],
        }
    }

    /// The button the open list hangs from.
    fn title_menu_anchor(&self) -> Option<Rect> {
        let want = match self.title_menu? {
            TitleMenu::Download => TitleButton::Download,
            TitleMenu::More | TitleMenu::TranslateFrom => TitleButton::More,
            TitleMenu::Filter => return self.detail_filter_button(),
            TitleMenu::Search => return self.title_search.as_ref().map(|s| s.anchor),
        };
        self.title_action_buttons().into_iter().find(|(_, b)| *b == want).map(|(r, _)| r)
    }

    /// The open list's box: under its button, or above it when there's no room below.
    pub fn title_menu_rect(&self) -> Option<Rect> {
        if self.title_flow_on() {
            let items = self.title_menu_items();
            let rules = items.iter().filter(|i| i.rule_before).count();
            return self.title_glass_menu_rect(items.len(), rules);
        }
        let anchor = self.title_menu_anchor()?;
        let d = self.density;
        let n = self.title_menu_items().len() as f32;
        if self.title_menu == Some(TitleMenu::Search) {
            return self.title_search_box((260.0 * d).min(self.width - 16.0 * d), n * MENU_ROW * d + 12.0 * d);
        }
        let w = (260.0 * d).min(self.width - 16.0 * d);
        let h = n * MENU_ROW * d + 12.0 * d;
        let x = (anchor.x + anchor.w * 0.5 - w * 0.5).clamp(8.0 * d, self.width - w - 8.0 * d);
        let mut y = anchor.y + anchor.h + 4.0 * d;
        if y + h > self.height - self.bot_ins - 8.0 * d {
            y = (anchor.y - h - 4.0 * d).max(self.top_ins + 8.0 * d);
        }
        Some(Rect::new(x, y, w, h))
    }

    /// Each line of the open list and where it is.
    pub fn title_menu_rows(&self) -> Vec<(Rect, TitleMenuItem)> {
        let Some(b) = self.title_menu_rect() else { return Vec::new() };
        let d = self.density;
        if self.title_flow_on() {
            let mut before = 0;
            return self
                .title_menu_items()
                .into_iter()
                .enumerate()
                .map(|(i, it)| {
                    before += usize::from(it.rule_before);
                    (glass_parts::menu_item(b, i, before, d), it)
                })
                .collect();
        }
        self.title_menu_items()
            .into_iter()
            .enumerate()
            .map(|(i, it)| (Rect::new(b.x, b.y + 6.0 * d + i as f32 * MENU_ROW * d, b.w, MENU_ROW * d), it))
            .collect()
    }

    /// A tap while a list is open: a line does its thing; anywhere else just closes it.
    pub(crate) fn title_menu_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if self.title_menu == Some(TitleMenu::Download) && (self.phone_layout() || self.desk_title()) {
            self.dl_sheet_tap(x, y, db);
            return;
        }
        let hit = self.title_menu_rows().into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, it)| it.act);
        if hit == Some(TitleAct::Header) {
            // The line that names what is searched is not a button.
            return;
        }
        // An empty part of the list does nothing; outside it closes it.
        if hit.is_none() && self.on_modal(x, y) {
            return;
        }
        let searching = self.title_search.as_ref().map(|s| s.words.clone());
        self.close_title_menu_animated();
        if let (Some(act), Some(words)) = (hit.filter(|a| matches!(a, TitleAct::SearchLibrary | TitleAct::SearchSource | TitleAct::SearchAll)), searching) {
            self.run_title_search(act, words, db);
        } else if let Some(act) = hit {
            self.run_title_act(act, db);
        }
    }

    /// Opens the More list; its Tracking row counts the title's links when it opens.
    pub(crate) fn open_more_menu(&mut self, db: &MangaDb) {
        self.refresh_tracking_count(db);
        self.open_title_menu(TitleMenu::More);
    }

    /// One of the three buttons under the cover was pressed.
    pub(crate) fn press_title_button(&mut self, b: TitleButton, db: &MangaDb) {
        match b {
            TitleButton::Library => self.toggle_detail_library(db),
            TitleButton::Download => self.open_title_menu(TitleMenu::Download),
            TitleButton::Info => self.open_title_info_modal(db),
            TitleButton::More => self.open_more_menu(db),
        }
    }

    fn run_title_act(&mut self, act: TitleAct, db: &MangaDb) {
        match act {
            TitleAct::Download(n) => self.queue_batch_download_unread(n),
            TitleAct::OpenWebsite => self.open_detail_website(),
            TitleAct::AddToCategory => self.add_detail_to_category(),
            TitleAct::MarkAllRead => self.mark_all_chapters_read(db),
            TitleAct::FindElsewhere => self.find_on_other_sites(),
            TitleAct::RemoveFromLibrary => self.remove_detail_from_library(db),
            TitleAct::Migrate => {
                if let Some(m) = self.detail_manga.clone() {
                    self.start_migrate_for_manga(m);
                }
            }
            TitleAct::TogglePrivate => {
                if let Some(id) = self.detail_manga.as_ref().map(|m| m.id) {
                    if self.private_unlocked {
                        self.apply_toggle_detail_private(db);
                    } else {
                        self.request_private_unlock(PendingPrivateAction::ToggleMangaPrivate(id));
                    }
                }
            }
            TitleAct::CopyTitle => {
                if let Some(t) = self.detail_manga.as_ref().map(|m| m.title.clone()) {
                    self.copy_text("title", &t);
                }
            }
            TitleAct::SelectText => self.open_detail_select_text(),
            TitleAct::TranslateFrom => self.open_title_menu(TitleMenu::TranslateFrom),
            TitleAct::PickTranslateFrom(s) => {
                if let Some(id) = self.detail_manga.as_ref().map(|m| m.id) {
                    self.set_translate_from(id, s, db);
                }
            }
            TitleAct::HideRepeats => self.toggle_detail_dedup(db),
            TitleAct::UnreadOnly => {
                self.detail_unread_only = !self.detail_unread_only;
                self.scroll_y = 0.0;
            }
            TitleAct::NewestFirst => self.detail_chapters_asc = false,
            TitleAct::OldestFirst => self.detail_chapters_asc = true,
            TitleAct::Tracking => self.open_tracking_sheet(db),
            TitleAct::Header | TitleAct::SearchLibrary | TitleAct::SearchSource | TitleAct::SearchAll => {}
        }
    }

    /// Opens the title's page on its site, inside the app.
    pub(crate) fn open_detail_website(&mut self) {
        let Some(m) = self.detail_manga.as_ref() else { return };
        let Some(src) = self.resolve_source_info(m.source_id) else {
            let msg = self.site_error(m.source_id, String::new());
            self.toast(msg);
            return;
        };
        let fallback = if m.url.starts_with("http") {
            m.url.clone()
        } else {
            let base = src.base_url.trim_end_matches('/');
            let path = m.url.trim_start_matches('/');
            if base.ends_with("mangadex.org") {
                if let Some(rest) = path.strip_prefix("manga/") {
                    format!("{base}/title/{rest}")
                } else {
                    format!("{base}/{path}")
                }
            } else {
                format!("{base}/{path}")
            }
        };
        self.cmds.push(AppCmd::OpenTitleWebsite { source_id: m.source_id, url: m.url.clone(), title: m.title.clone(), fallback });
    }

    /// Hide repeats on or off, saying how many it hides.
    pub(crate) fn toggle_detail_dedup(&mut self, db: &MangaDb) {
        self.set_dedup_chapters(!self.settings.dedup_chapters, db);
        self.scroll_y = 0.0;
        if self.settings.dedup_chapters {
            let raw = self.detail_chapters.len();
            let hidden = raw.saturating_sub(self.deduped_detail_chapters().len());
            if hidden > 0 {
                let tpl = if hidden == 1 { self.tr("Hiding 1 repeated chapter") } else { self.tr("Hiding {hidden} repeated chapters") };
                self.toast(crate::i18n::interpolate(tpl, &[("hidden", &hidden.to_string())]));
            } else {
                self.toast(self.tr("No repeated chapters"));
            }
        } else {
            self.toast(crate::i18n::interpolate(self.tr("Showing all {n} chapters"), &[("n", &self.detail_chapters.len().to_string())]));
        }
    }
}

#[cfg(test)]
mod open_website_tests {
    use super::*;
    use crate::model::{MangaItem, SourceInfo};

    #[test]
    fn mangadex_fallback_rewrites_legacy_manga_path_to_title_url() {
        let mut st = AppState::new(2.0);
        st.sources.push(SourceInfo {
            id: 2499283573021220255,
            name: "MangaDex".into(),
            lang: "en".into(),
            pkg_name: "eu.kanade.tachiyomi.extension.en.mangadex".into(),
            supports_latest: true,
            is_nsfw: false,
            is_local: false,
            base_url: "https://mangadex.org".into(),
            kind: 0,
            configurable: false,
        });
        st.detail_manga = Some(MangaItem {
            source_id: 2499283573021220255,
            url: "/manga/6775cc71-0468-4209-9d5f-6114275852f8".into(),
            title: "Test Manga".into(),
            ..Default::default()
        });
        st.open_detail_website();
        let cmds = st.take_cmds();
        assert_eq!(cmds.len(), 1);
        match &cmds[0] {
            AppCmd::OpenTitleWebsite { fallback, .. } => {
                assert_eq!(fallback, "https://mangadex.org/title/6775cc71-0468-4209-9d5f-6114275852f8");
            }
            other => panic!("expected OpenTitleWebsite, got {other:?}"),
        }
    }

    #[test]
    fn settings_row_loading_tracks_async_actions_across_sections() {
        use crate::app_update::AppUpdateState;
        use crate::ui::ui_sync::{SYNC_CHECK_ROW, SYNC_NOW_ROW, SYNC_RESTORE_ROW};

        let mut st = AppState::new(2.0);
        assert!(!st.settings_row_loading(SettingsSection::About, 5));
        st.app_update = AppUpdateState::Checking { quiet: false };
        assert!(st.settings_row_loading(SettingsSection::About, 5));
        assert_eq!(st.settings_rows(SettingsSection::About)[5].2, SetRowKind::Action("Check"));

        st.sync_checking = true;
        assert!(st.settings_row_loading(SettingsSection::DiySync, SYNC_CHECK_ROW));
        assert!(!st.settings_row_loading(SettingsSection::DiySync, SYNC_NOW_ROW));
        st.sync_busy = true;
        assert!(st.settings_row_loading(SettingsSection::DiySync, SYNC_NOW_ROW));
        assert!(st.settings_row_loading(SettingsSection::DiySync, SYNC_RESTORE_ROW));

        st.repo_refresh.insert("https://example.com/index.min.json".into(), (1, true));
        assert!(st.repo_url_busy("https://example.com/index.min.json"));
        assert!(st.settings_row_loading(SettingsSection::Browse, 3));
    }
}
