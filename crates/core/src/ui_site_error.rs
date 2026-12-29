//! A site that fails to load: the headline, the reason in one short line, one Try again
//! button and a three-dots menu (Open in browser, Technical details) that keeps the raw error.

use super::*;

/// A part of the failure page that can be touched: Try again, and the three dots that open
/// the menu (Open in browser, Technical details).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrButton {
    TryAgain,
    SwitchSource,
    AllSources,
    More,
}

/// The raw words kept for a first page that came back empty with no error. The details
/// then say which list asked, in which language and which version, so an empty answer
/// is never a mystery.
pub const EMPTY_ANSWER: &str = "Empty list";

/// The widest the Try again button is, in dp; the three dots sit 12 dp to its right.
const TRY_AGAIN_W_DP: f32 = 180.0;
const MORE_W_DP: f32 = 44.0;

/// The words (lower case) a failed request carries when the site could not be reached at all:
/// the name does not resolve (each system words it its own way), the connection is refused,
/// reset or times out, or there is no route. One list for every page that says "can't reach".
pub(super) fn is_unreachable(low: &str) -> bool {
    const WORDS: &[&str] = &[
        "failed to connect",
        "connect",
        "timeout",
        "timed out",
        "resolve",
        "unknownhost",
        "unknown host",
        "no address associated",
        "name or service not known",
        "nodename nor servname",
        "no such host",
        "nxdomain",
        "name resolution",
        "refused",
        "connection reset",
        "connection abort",
        "network is unreachable",
        "unreachable",
        "no route to host",
        "network",
        "dns",
    ];
    WORDS.iter().any(|w| low.contains(w))
}

impl AppState {
    pub fn active_source_has_saved_titles(&self) -> bool {
        self.active_source.as_ref().is_some_and(|src| src.id != LOCAL_SOURCE_ID && self.library.iter().any(|m| m.source_id == src.id))
    }

    pub fn active_source_configurable(&self) -> bool {
        self.active_source.as_ref().is_some_and(|src| src.configurable)
    }

    /// True when the source toolbar needs an overflow ("More" / "...") button
    /// (either to migrate saved titles or open the source's extension settings).
    pub fn active_source_has_menu(&self) -> bool {
        self.active_source_has_saved_titles() || self.active_source_configurable()
    }

    /// The failure in a few plain words: a headline and the reason in one short line.
    pub fn browse_error_words(&self) -> Option<(String, String)> {
        let raw = self.browse_error.as_deref()?;
        let e = raw.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
        // The page's header already names the site, so the headline never does: a long site name
        // could not fit on one line without being cut.
        let (head, why): (String, &str) = if raw.contains("isn't installed") {
            ("Cannot open".into(), "Extension is not installed")
        } else if raw.starts_with(EMPTY_ANSWER) {
            (self.empty_list_head(), "No titles")
        } else if has(&["classnotfound", "noclassdeffound", "nosuchmethod", "nosuchfield", "linkageerror", "incompatibleclasschange", "abstractmethoderror", "could not be loaded", "did not load"]) {
            ("Extension error".into(), "Extension could not be loaded")
        } else if has(&["rate limit", "too many requests", "http 429"]) {
            ("Too many requests".into(), "Site asked to slow down")
        } else if has(&["http 403", "http 503", "cloudflare", "captcha", "(403)", "(503)"]) {
            ("Site is blocking the app".into(), "Site refused the request")
        } else if is_unreachable(&e) {
            ("Site is not answering".into(), "No connection")
        } else {
            ("Site did not load".into(), "Unexpected answer")
        };
        Some((head, why.to_string()))
    }

    /// The headline of a list that really is empty: the site and the language it was asked in
    /// (a site with a long name shows the language alone so the line is never cut).
    fn empty_list_head(&self) -> String {
        let Some(src) = self.active_source.as_ref() else { return "No titles".into() };
        let lang = language_name(&src.lang);
        if src.name.chars().count() + lang.chars().count() > 26 { lang } else { format!("{} · {lang}", src.name) }
    }

    /// The failure page in the empty page's parts: a tile, the headline and the reason
    /// (centred), then the one Try again button. Both looks use it.
    pub fn browse_error_layout(&self) -> Option<EmptyLayout> {
        if self.screen != Screen::SourceBrowse {
            return None;
        }
        let d = self.density;
        let (left, width) = self.empty_column();
        let top = self.header_bottom() + self.browse_bar_h() + 40.0 * d;
        Some(EmptyLayout::build(left, width, top, d, 1, glass_parts::BTN_STAND_DP, 0.0))
    }

    /// The failure page's buttons (only while the page has nothing else to show): Try again
    /// and, to its right on the same row, the three dots.
    pub fn browse_error_buttons(&self) -> Vec<(Rect, ErrButton)> {
        if self.screen != Screen::SourceBrowse || self.browse_error.is_none() || !self.browse_items.is_empty() || self.browse_loading {
            return Vec::new();
        }
        let Some(e) = self.browse_error_layout() else { return Vec::new() };
        let d = self.density;
        let gap = 12.0 * d;
        let more_w = MORE_W_DP * d;
        let try_w = (TRY_AGAIN_W_DP * d).min(e.open.w - more_w - gap);
        let x = e.open.x + (e.open.w - (try_w + gap + more_w)) * 0.5;
        let mut buttons = vec![
            (Rect::new(x, e.open.y, try_w, e.open.h), ErrButton::TryAgain),
            (Rect::new(x + try_w + gap, e.open.y, more_w, e.open.h), ErrButton::More),
        ];
        let mut row_y = e.open.y + e.open.h + gap;
        let width = try_w + gap + more_w;
        if self.active_source_has_saved_titles() {
            buttons.push((Rect::new(x, row_y, width, e.open.h), ErrButton::SwitchSource));
            row_y += e.open.h + gap;
        }
        if self.browse_error.as_deref().is_some_and(|e| e.starts_with(EMPTY_ANSWER)) {
            buttons.push((Rect::new(x, row_y, width, e.open.h), ErrButton::AllSources));
        }
        buttons
    }

    /// Where the technical details are written: under the buttons, as wide as the page's column.
    pub fn browse_error_details_rect(&self) -> Option<Rect> {
        let e = self.browse_error_layout()?;
        let d = self.density;
        let bottom = self.browse_error_buttons().last().map_or(e.open.y + e.open.h, |(r, _)| r.y + r.h);
        Some(Rect::new(e.title.x, bottom + 20.0 * d, e.title.w, 17.0 * d * 8.0))
    }

    /// The more button's menu: Open in browser (when the site has an address) and the technical details.
    pub(crate) fn open_site_error_menu(&mut self, from: Rect) {
        let has_site = self.active_source.as_ref().is_some_and(|s| !s.base_url.is_empty());
        let has_titles = self.active_source_has_saved_titles();
        let mut menu = CoverMenu { target: MenuFor::SiteError { has_site, has_titles, details_open: self.browse_error_details_open }, from, categories: false, on_page: true, entries: Vec::new(), layout: CoverMenuLayout::default() };
        self.fill_menu(&mut menu);
        self.cover_menu = Some(menu);
    }

    /// A line of the more button's menu.
    pub(crate) fn site_error_act(&mut self, act: CoverAct) {
        match act {
            CoverAct::Settings => {
                if let Some(src) = self.active_source.as_ref() {
                    self.cmds.push(AppCmd::OpenSourceSettings { source_id: src.id });
                }
            }
            CoverAct::OpenBrowser => {
                if let Some(src) = self.active_source.as_ref() {
                    self.cmds.push(AppCmd::OpenWebView { url: src.base_url.clone(), title: src.name.clone() });
                }
            }
            CoverAct::TechDetails => self.browse_error_details_open = !self.browse_error_details_open,
            CoverAct::SwitchSource => {
                if let Some(src) = &self.active_source {
                    self.review_source_titles(src.id, src.name.clone(), HashSet::new());
                }
            }
            _ => {}
        }
    }

    /// Review saved titles even if their extension no longer responds. No requests
    /// or changes to the library until the user chooses what to move.
    pub(super) fn review_source_titles(&mut self, id: i64, name: String, selected: HashSet<i64>) {
        self.migrate_source_id = id;
        self.migrate_source_name = name;
        self.migrate_selected = selected;
        self.push_screen(Screen::MigrateSource);
    }

    /// A tap on the failure page; true when it hit one of its buttons.
    pub(crate) fn browse_error_tap(&mut self, x: f32, y: f32) -> bool {
        let Some((r, b)) = self.browse_error_buttons().into_iter().find(|(r, _)| r.contains(x, y)) else { return false };
        match b {
            ErrButton::TryAgain => {
                self.browse_error_details_open = false;
                let (feed, query) = (self.browse_feed, self.browse_query.clone());
                self.set_browse_feed(feed, query);
            }
            ErrButton::SwitchSource => {
                if let Some(src) = &self.active_source {
                    self.review_source_titles(src.id, src.name.clone(), HashSet::new());
                }
            }
            ErrButton::AllSources => {
                self.close_inline_search();
                self.browse_subtab = BrowseSubTab::Sources;
                self.back_stack.clear();
                self.screen = Screen::Main(MainTab::Browse);
                self.scroll_y = 0.0;
            }
            ErrButton::More => self.open_site_error_menu(r),
        }
        true
    }
}

/// A module's failure text reaches the person only in plain words: a text that looks technical
/// (a Java or Kotlin exception, a host-call note, a code marker) becomes one short line, and the
/// raw text goes to the log. Texts the app wrote itself pass through unchanged.
pub fn plain_module_error(raw: &str) -> String {
    let low = raw.to_ascii_lowercase();
    let technical = ["java.", "javax.", "kotlin.", "exception", "needs host call", "host call", "\tat ", "stacktrace", "holo_", "wasm", "trap:", "null pointer", "nullpointer", "illegalstate", "illegalargument", "classcast", "indexoutof", "okhttp3.", "org.jsoup", "unreachable executed"]
        .iter()
        .any(|w| low.contains(w))
        || raw.chars().count() > 240;
    if !technical {
        return raw.to_string();
    }
    log::info!("module error shown in plain words; raw text: {raw}");
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(&["http 429", "too many requests", "rate limit"]) {
        "The site asked the app to slow down. Wait a few seconds, then try again.".into()
    } else if has(&["http 403", "http 503", "cloudflare", "captcha", "browser check", "(403)", "(503)"]) {
        "The site is blocking the app right now. Open it in the browser once to get past its check, then try again.".into()
    } else if has(&["failed to connect", "timeout", "timed out", "unable to resolve", "unknownhost", "no address associated", "connection refused", "connection reset", "network is unreachable", "dns"]) {
        "The site didn't answer. Check your connection, or try again in a minute.".into()
    } else if has(&["web view", "webview"]) {
        "The site keeps asking for a browser check that the app can't pass on its own. Try again later, or use another source.".into()
    } else {
        "This source couldn't do that. Try again later.".into()
    }
}

#[cfg(test)]
mod plain_error_tests {
    use super::plain_module_error;

    #[test]
    fn a_java_exception_never_reaches_the_person() {
        for raw in [
            "NEEDS host call webview: java.lang.IllegalStateException: web view is not available: the app does not provide one for modules yet",
            "java.io.IOException: unexpected end of stream",
            "kotlin.KotlinNullPointerException",
            "wasm trap: unreachable executed",
        ] {
            let shown = plain_module_error(raw);
            for bad in ["java", "kotlin", "Exception", "host call", "wasm", "trap"] {
                assert!(!shown.contains(bad), "{raw:?} became {shown:?}");
            }
            assert!(shown.chars().count() < 140);
        }
    }

    #[test]
    fn a_web_view_refusal_after_the_check_reads_plainly() {
        let shown = plain_module_error("java.lang.IllegalStateException: web view is not available: the app does not provide one for modules yet");
        assert!(shown.contains("browser check") && !shown.contains("does not provide") && !shown.contains("java"));
    }

    #[test]
    fn known_kinds_get_their_own_words_and_the_apps_own_texts_pass_through() {
        assert!(plain_module_error("java.net.SocketTimeoutException: timeout").contains("didn't answer"));
        assert!(plain_module_error("java.io.IOException: HTTP 403").contains("blocking"));
        assert_eq!(plain_module_error("Weeb Central isn't installed. Install it in Browse > Extensions to read this"), "Weeb Central isn't installed. Install it in Browse > Extensions to read this");
        assert_eq!(plain_module_error("No titles"), "No titles");
    }
}
