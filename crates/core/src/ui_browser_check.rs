//! A browser check the person passes in the visible web view.
use super::*;

/// The tagged kind survives the extension's existing string-based command protocol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SiteFailure {
    BrowserChallenge { url: String },
}
fn site_key(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "https" | "http") || url.contains(char::is_whitespace) || url.contains(char::is_control) { return None; }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') { return None; }
    Some(format!("{scheme}://{}", authority.to_ascii_lowercase()))
}

impl SiteFailure {
    /// The tagged text may come bare (the app's own detection) or inside a module's exception text
    /// (a module that needs its site's page opened throws one carrying the tag).
    pub fn parse(raw: &str) -> Option<Self> {
        const TAG: &str = "HOLO_BROWSER_CHALLENGE ";
        let after = &raw[raw.find(TAG)? + TAG.len()..];
        let mut de = serde_json::Deserializer::from_str(after).into_iter::<String>();
        let url = de.next()?.ok()?;
        site_key(&url)?;
        Some(Self::BrowserChallenge { url })
    }
}

#[derive(Clone, Debug)]
pub struct BrowserCheck {
    url: String,
    screen: Screen,
    requests: Vec<AppCmd>,
    opened: bool,
}

impl AppState {
    pub fn browser_check_layout(&self) -> Option<EmptyLayout> {
        let check = self.browser_check.as_ref()?;
        if check.screen != self.screen || matches!(self.screen, Screen::GlobalSearch | Screen::MigrateSearch) {
            return None;
        }
        let d = self.density;
        // Always a way out: the reader and the player hide their own bars under the card.
        Some(EmptyLayout::build(self.content_left(), self.content_width(), self.header_bottom() + 64.0 * d, d, 2, glass_parts::BTN_MAIN_DP, glass_parts::BTN_MAIN_DP))
    }

    /// For an API endpoint challenge (e.g. `https://site/api?m=search...`), open the site root so
    /// the web view shows a real page with the browser check rather than raw JSON once passed.
    pub(crate) fn challenge_view_url(url: &str) -> String {
        if let Some((scheme, rest)) = url.split_once("://") {
            if let Some((auth, path)) = rest.split_once('/') {
                let low = path.to_ascii_lowercase();
                if low == "api" || low.starts_with("api/") || low.starts_with("api?") || low.starts_with("wp-admin/") || low.starts_with("wp-json/") {
                    return format!("{scheme}://{auth}/");
                }
            }
        }
        url.to_string()
    }

    /// Opens the site's visible web view directly from a Global Search or Migration Search row
    /// that hit a browser challenge, and retries that source automatically once the view closes.
    pub(crate) fn open_search_browser_check(&mut self, challenge_url: &str, source_id: i64, query: String, migrate: bool) {
        let view_url = Self::challenge_view_url(challenge_url);
        let retry = if migrate {
            AppCmd::FetchMigrateMatch { source_id, query }
        } else {
            AppCmd::FetchGlobalSearch { source_id, query }
        };
        self.browser_check = Some(BrowserCheck {
            url: view_url.clone(),
            screen: self.screen.clone(),
            requests: vec![retry],
            opened: true,
        });
        self.cmds.push(AppCmd::OpenWebView { url: view_url, title: self.tr("Site browser check").into() });
        self.needs_redraw = true;
    }

    pub(super) fn capture_browser_check(&mut self, raw: &str, retry: AppCmd) -> bool {
        if !self.supports_js_extensions() { return false; }
        let Some(SiteFailure::BrowserChallenge { url }) = SiteFailure::parse(raw) else { return false; };
        let sid = match &retry {
            AppCmd::FetchSourceFeed { source_id, .. }
            | AppCmd::FetchMangaDetails { source_id, .. }
            | AppCmd::FetchChapters { source_id, .. }
            | AppCmd::FetchPageList { source_id, .. }
            | AppCmd::FetchPageImage { source_id, .. }
            | AppCmd::FetchVideos { source_id, .. } => Some(*source_id),
            _ => None,
        };
        if let Some(source_id) = sid {
            self.note_cloudflare_for_source(source_id, Some(&url));
        } else {
            self.note_cloudflare_host(&url);
        }
        let on_page = matches!((&self.screen, &retry),
            (Screen::SourceBrowse, AppCmd::FetchSourceFeed { .. }) |
            (Screen::MangaDetail, AppCmd::FetchMangaDetails { .. } | AppCmd::FetchChapters { .. }) |
            (Screen::Reader, AppCmd::FetchPageList { .. } | AppCmd::FetchPageImage { .. }) |
            (Screen::Player, AppCmd::FetchVideos { .. } | AppCmd::LoadHoster { .. } | AppCmd::ResolveVideo { .. }));
        if !on_page { return false; }
        if let Some(check) = self.browser_check.as_mut().filter(|c| c.screen == self.screen && site_key(&c.url) == site_key(&url)) {
            // Details and chapters can fail together. Keep each failed command once.
            if !check.requests.iter().any(|r| format!("{r:?}") == format!("{retry:?}")) { check.requests.push(retry); }
        } else {
            self.browser_check = Some(BrowserCheck { url, screen: self.screen.clone(), requests: vec![retry], opened: false });
        }
        match self.screen {
            Screen::SourceBrowse => { self.browse_loading = false; self.browse_error = Some("Site needs a browser check".into()); }
            Screen::MangaDetail => { self.detail_loading = false; self.detail_error = Some("Site needs a browser check".into()); }
            Screen::Reader => if let Some(r) = self.reader.as_mut() { r.loading_pages = false; r.page_list_since = None; r.error = Some("Site needs a browser check".into()); },
            Screen::Player => if let Some(p) = self.player.as_mut() { p.loading = false; p.buffering = false; p.error = Some("Site needs a browser check".into()); },
            _ => {}
        }
        log::info!("site: browser check needs a visible web view");
        self.needs_redraw = true;
        true
    }

    pub fn open_browser_check(&mut self) {
        // Pressing again opens the site again: a window that went away without an answer
        // must not leave the button dead.
        let Some(check) = self.browser_check.as_mut().filter(|c| c.screen == self.screen) else { return };
        check.opened = true;
        self.cmds.push(AppCmd::OpenWebView { url: check.url.clone(), title: self.tr("Site browser check").into() });
    }

    pub fn browser_check_open_failed(&mut self) {
        if let Some(check) = self.browser_check.as_mut() { check.opened = false; }
    }

    /// Called only after this site's cookies and web view identity have been imported.
    pub fn on_browser_check_done(&mut self, url: &str) -> bool {
        let Some(check) = self.browser_check.as_ref() else { return false; };
        if check.screen != self.screen { self.browser_check = None; return true; }
        if !check.opened || check.url != url { return false; }
        let check = self.browser_check.take().unwrap();
        match self.screen {
            Screen::SourceBrowse => { self.browse_error = None; self.browse_loading = true; }
            Screen::MangaDetail => {
                self.detail_error = None;
                self.detail_loading = check.requests.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. }));
            }
            Screen::Reader => if let Some(r) = self.reader.as_mut() {
                r.error = None;
                let has_list = check.requests.iter().any(|c| matches!(c, AppCmd::FetchPageList { .. }));
                r.loading_pages = has_list;
                r.page_list_since = has_list.then_some(self.clock_ms);
                for req in &check.requests {
                    if let AppCmd::FetchPageImage { page_index, .. } = req
                        && let Ok(idx) = usize::try_from(*page_index)
                    {
                        r.page_pending.insert(idx, self.clock_ms);
                    }
                }
            },
            Screen::Player => if let Some(p) = self.player.as_mut() { p.error = None; p.loading = true; },
            Screen::GlobalSearch | Screen::MigrateSearch => {
                let migrate = self.screen == Screen::MigrateSearch;
                let priority = self.migrate_target_ids().to_vec();
                let groups = if migrate { &mut self.migrate_results } else { &mut self.global_results };
                let mut changed = false;
                for req in &check.requests {
                    let sid = match req {
                        AppCmd::FetchGlobalSearch { source_id, .. } | AppCmd::FetchMigrateMatch { source_id, .. } => Some(*source_id),
                        _ => None,
                    };
                    if let Some(sid) = sid {
                        for g in groups.iter_mut().filter(|g| g.source_id == sid) {
                            g.loading = true;
                            g.error = None;
                            changed = true;
                        }
                    }
                }
                if changed {
                    let prio = if migrate { priority.as_slice() } else { &[] };
                    super::ui_search_page::sort_groups_with_priority(groups, prio);
                }
            }
            _ => {}
        }
        log::info!("site: web view done; retrying each failed command once");
        self.cmds.extend(check.requests);
        self.retry_library_covers_after_webview(Some(&check.url));
        self.needs_redraw = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn error() -> String { "HOLO_BROWSER_CHALLENGE \"https://site.example/list\"".into() }
    #[test]
    fn ordinary_errors_never_offer_a_browser_check() {
        for raw in ["HTTP error 403", "Cloudflare: forbidden", "HTTP 503 maintenance", "HOLO_BROWSER_CHALLENGE invalid", "HOLO_BROWSER_CHALLENGE \"javascript:alert(1)\"", "HOLO_BROWSER_CHALLENGE \"https:///missing-host\""] {
            assert!(SiteFailure::parse(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn parallel_failures_for_the_same_site_are_retried_together_once() {
        let mut st = AppState::new(1.0);
        st.converted_extensions = true;
        st.screen = Screen::MangaDetail;
        let details = AppCmd::FetchMangaDetails { source_id: 9, manga_url: "/show".into(), manga_title: String::new() };
        let chapters = AppCmd::FetchChapters { source_id: 9, manga_url: "/show".into(), manga_title: String::new(), background: false };
        st.capture_browser_check(&error(), details.clone());
        st.capture_browser_check("HOLO_BROWSER_CHALLENGE \"https://site.example/chapters\"", chapters.clone());
        st.capture_browser_check(&error(), details);
        st.open_browser_check();
        st.take_cmds();
        assert!(st.on_browser_check_done("https://site.example/list"));
        assert_eq!(st.take_cmds().len(), 2);
        st.on_browser_check_done("https://site.example/list");
        assert!(st.cmds.is_empty());
    }

    #[test]
    fn tagged_failure_has_one_visible_action_and_retries_only_after_done_once() {
        let mut st = AppState::new(1.0);
        st.width = 390.0;
        st.height = 844.0;
        st.screen = Screen::SourceBrowse;
        let cmd = AppCmd::FetchSourceFeed { source_id: 9, feed: BrowseFeed::Popular, query: String::new(), page: 2, filters: String::new() };
        assert!(!st.capture_browser_check(&error(), cmd.clone()));
        st.converted_extensions = true;
        assert!(st.capture_browser_check(&error(), cmd));
        assert!(st.browser_check_layout().is_some());
        assert!(st.cmds.is_empty(), "no automatic browser or request");
        st.on_webview_closed();
        assert!(st.cmds.is_empty(), "unrelated Done cannot retry it");
        st.open_browser_check();
        assert!(matches!(st.take_cmds().as_slice(), [AppCmd::OpenWebView { url, .. }] if url == "https://site.example/list"));
        st.on_browser_check_done("https://other.example/");
        assert!(st.cmds.is_empty());
        st.on_browser_check_done("https://site.example/list");
        assert!(matches!(st.take_cmds().as_slice(), [AppCmd::FetchSourceFeed { page: 2, .. }]));
        st.on_browser_check_done("https://site.example/list");
        assert!(st.cmds.is_empty());
    }
    #[test]
    fn tagged_failures_reach_each_iphone_page_without_automatic_player_fallbacks() {
        let db = MangaDb::open_in_memory().unwrap();
        let (db2, mut player, m) = super::super::player_tests::anime_state();
        player.converted_extensions = true;
        super::super::player_tests::open_episode(&mut player, &db2, &m, 1);
        player.cmds.clear();
        player.on_videos_loaded("[]", &error());
        assert!(player.browser_check_layout().is_some());
        assert!(player.cmds.is_empty());
        for screen in [Screen::SourceBrowse, Screen::MangaDetail, Screen::Reader] {
            let mut st = AppState::new(1.0);
            st.converted_extensions = true;
            st.width = 390.0;
            st.height = 844.0;
            st.screen = screen;
            st.active_source = Some(SourceInfo { id: 9, ..Default::default() });
            let manga = MangaItem { id: 1, source_id: 9, url: "/title".into(), ..Default::default() };
            st.detail_manga = Some(manga.clone());
            if st.screen == Screen::Reader {
                st.open_reader(manga, vec![ChapterItem { url: "/chapter".into(), ..Default::default() }], 0);
                st.on_page_list_loaded(9, "/chapter", vec![], Some(error()), 0, &db);
            } else if st.screen == Screen::MangaDetail {
                st.on_manga_details_loaded(MangaItem::default(), Some(error()), &db);
            } else {
                st.on_source_feed_loaded(9, 1, vec![], false, Some(error()), &db);
            }
            assert!(st.browser_check_layout().is_some(), "{:?}", st.screen);
            st.open_browser_check();
            st.take_cmds();
            st.handle_back(&db);
            st.on_browser_check_done("https://site.example/list");
            assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::FetchPageList { .. } | AppCmd::FetchMangaDetails { .. } | AppCmd::FetchSourceFeed { .. })), "leaving the page cancels retry");
        }
    }
}

#[cfg(test)]
mod module_raised_tests {
    use super::*;

    #[test]
    fn a_module_can_raise_the_check_inside_its_own_exception_text() {
        for raw in [
            "HOLO_BROWSER_CHALLENGE \"https://site.example/x\"",
            "java.lang.IllegalStateException: HOLO_BROWSER_CHALLENGE \"https://site.example/x\"",
            "java.io.IOException: java.lang.IllegalStateException: HOLO_BROWSER_CHALLENGE \"https://site.example/x\" and more",
        ] {
            assert_eq!(SiteFailure::parse(raw), Some(SiteFailure::BrowserChallenge { url: "https://site.example/x".into() }), "{raw}");
        }
        for raw in ["HOLO_BROWSER_CHALLENGE \"javascript:alert(1)\"", "HOLO_BROWSER_CHALLENGE nonsense", "plain failure"] {
            assert!(SiteFailure::parse(raw).is_none(), "{raw}");
        }
    }
}

#[cfg(test)]
mod reader_and_player_tests {
    use super::*;
    use crate::model::{ChapterItem, MangaItem};

    #[test]
    fn a_video_request_that_hits_a_check_shows_the_card_on_the_player_page() {
        let mut st = AppState::new(1.0);
        st.converted_extensions = true;
        let m = MangaItem { title: "T".into(), source_id: 5, url: "/m".into(), ..Default::default() };
        st.open_player(m, vec![ChapterItem { name: "E1".into(), url: "/e".into(), ..Default::default() }], 0);
        st.screen = Screen::Player;
        st.on_videos_loaded("[]", "java.lang.IllegalStateException: HOLO_BROWSER_CHALLENGE \"https://site.example/watch\"");
        assert!(st.browser_check_layout().is_some(), "the card is laid out on the player page");
        assert_eq!(st.player.as_ref().unwrap().error.as_deref(), Some("Site needs a browser check"));
    }

    #[test]
    fn the_card_on_the_player_has_a_go_back_button_that_leaves() {
        let db = crate::db::MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        st.width = 1280.0;
        st.height = 800.0;
        st.desktop = true;
        st.converted_extensions = true;
        let m = MangaItem { title: "T".into(), source_id: 5, url: "/m".into(), ..Default::default() };
        st.open_player(m, vec![ChapterItem { name: "E1".into(), url: "/e".into(), ..Default::default() }], 0);
        st.screen = Screen::Player;
        st.on_videos_loaded("[]", "HOLO_BROWSER_CHALLENGE \"https://site.example/watch\"");
        let e = st.browser_check_layout().expect("card");
        assert!(e.second.h > 0.0, "the card has a second button to leave by");
        st.on_touch(0, e.second.x + e.second.w * 0.5, e.second.y + e.second.h * 0.5, 1000, &db);
        st.on_touch(2, e.second.x + e.second.w * 0.5, e.second.y + e.second.h * 0.5, 1030, &db);
        assert!(st.browser_check.is_none(), "Go back drops the check");
        assert_ne!(st.screen, Screen::Player, "Go back leaves the player");
    }

    #[test]
    fn open_site_can_be_pressed_again_after_the_window_went_away_without_an_answer() {
        let mut st = AppState::new(1.0);
        st.converted_extensions = true;
        st.screen = Screen::SourceBrowse;
        let cmd = AppCmd::FetchSourceFeed { source_id: 9, feed: BrowseFeed::Popular, query: String::new(), page: 1, filters: String::new() };
        assert!(st.capture_browser_check("HOLO_BROWSER_CHALLENGE \"https://site.example/list\"", cmd));
        st.open_browser_check();
        assert_eq!(st.take_cmds().len(), 1);
        st.open_browser_check();
        assert_eq!(st.take_cmds().len(), 1, "a second press opens the site again rather than doing nothing");
    }

    #[test]
    fn a_page_list_request_that_hits_a_check_shows_the_card_on_the_reader_page() {
        let mut st = AppState::new(1.0);
        st.converted_extensions = true;
        let m = MangaItem { title: "T".into(), source_id: 5, url: "/m".into(), ..Default::default() };
        st.open_reader(m, vec![ChapterItem { name: "C1".into(), url: "/c".into(), ..Default::default() }], 0);
        st.screen = Screen::Reader;
        let db = crate::db::MangaDb::open_in_memory().unwrap();
        st.on_page_list_loaded(5, "/c", vec![], Some(holo_card_text()), 0, &db);
        assert!(st.browser_check_layout().is_some(), "the card is laid out on the reader page");
    }

    #[test]
    fn a_page_image_check_does_not_stick_chapter_loading_on_done() {
        let mut st = AppState::new(1.0);
        st.converted_extensions = true;
        let db = crate::db::MangaDb::open_in_memory().unwrap();
        let m = MangaItem { title: "T".into(), source_id: 5, url: "/m".into(), ..Default::default() };
        st.open_reader(m, vec![ChapterItem { name: "C1".into(), url: "/c".into(), ..Default::default() }], 0);
        assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::CancelReaderPages)));
        st.on_page_list_loaded(5, "/c", vec![crate::model::PageInfo { index: 0, url: "/p0".into(), image_url: String::new() }], None, 0, &db);
        let key = st.reader.as_ref().unwrap().page_key(0);
        st.take_cmds();
        st.clock_ms = 5_000;
        st.on_page_failed(&key, 0, holo_card_text());
        assert!(st.browser_check_layout().is_some());
        st.open_browser_check();
        st.take_cmds();
        assert!(st.on_browser_check_done("https://site.example/read"));
        let r = st.reader.as_ref().unwrap();
        assert!(!r.loading_pages, "page retry must not mark page list as loading");
        assert!(matches!(st.take_cmds().as_slice(), [AppCmd::FetchPageImage { page_index: 0, .. }]));
    }

    #[test]
    fn reader_lifecycle_cancels_stale_page_fetches() {
        let mut st = AppState::new(1.0);
        let db = crate::db::MangaDb::open_in_memory().unwrap();
        let m = MangaItem { title: "T".into(), source_id: 5, url: "/m".into(), ..Default::default() };
        let chs = vec![
            ChapterItem { name: "C2".into(), url: "/c2".into(), ..Default::default() },
            ChapterItem { name: "C1".into(), url: "/c1".into(), ..Default::default() },
        ];
        st.open_reader(m, chs, 1);
        assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::CancelReaderPages)));
        st.reader_switch_chapter(-1, 0, &db);
        assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::CancelReaderPages)));
        st.handle_back(&db);
        assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::CancelReaderPages)));
    }

    fn holo_card_text() -> String {
        "HOLO_BROWSER_CHALLENGE \"https://site.example/read\"".into()
    }
}
