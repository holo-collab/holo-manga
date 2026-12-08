//! The failure page tells what happened in a few words, with one Try again button and the
//! rest behind three dots; an empty answer keeps its reason for the technical details.

use super::*;

fn blank_page(modern: bool) -> AppState {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    if modern {
        st.settings.look = Look::Modern;
        st.settings.setup_done = true;
        st.top_ins = 72.0;
        st.bot_ins = 48.0;
    }
    st.repo_extensions = vec![RepoExtension { name: "MangaDex".into(), pkg: "p.dex".into(), version: "1.6.6".into(), code: 6, installed_code: 6, ..Default::default() }];
    st.open_source(SourceInfo { id: 9, name: "MangaDex".into(), pkg_name: "p.dex".into(), lang: "de".into(), base_url: "https://mangadex.org".into(), supports_latest: true, ..Default::default() });
    st.on_source_feed_loaded(9, 1, Vec::new(), false, None, &db);
    st
}

#[test]
fn an_empty_answer_keeps_which_list_language_and_version_for_the_details() {
    let st = blank_page(true);
    let raw = st.browse_error.clone().unwrap();
    for part in ["MangaDex", "de", "1.6.6", "Popular"] {
        assert!(raw.contains(part), "{part} missing from the details: {raw}");
    }
}

#[test]
fn the_reason_is_one_short_line_with_no_sentence() {
    for raw in ["timeout", "HTTP 403", "HTTP 429", "Unexpected JSON token", "This extension isn't installed any more", "java.lang.NoClassDefFoundError: x/Y"] {
        let mut st = blank_page(true);
        st.browse_error = Some(raw.into());
        let (head, why) = st.browse_error_words().unwrap();
        assert!(why.chars().count() <= 32 && !why.contains('.') && !why.contains(','), "{raw}: {why}");
        assert!(!head.contains('.'), "{head}");
    }
    let mut st = blank_page(true);
    st.browse_error = Some("java.lang.NoClassDefFoundError: x/Y".into());
    assert_eq!(st.browse_error_words().unwrap().1, "Extension could not be loaded");
    st.browse_error = Some("timeout".into());
    assert_eq!(st.browse_error_words().unwrap().1, "No connection");
    st.browse_error = Some("HTTP 403".into());
    assert_eq!(st.browse_error_words().unwrap().1, "Site refused the request");
}

#[test]
fn one_button_and_three_dots_on_one_row_in_both_looks() {
    for modern in [true, false] {
        let st = blank_page(modern);
        let bs = st.browse_error_buttons();
        assert_eq!(bs.len(), 2, "Try again and the dots, modern {modern}");
        assert_eq!(bs[0].1, ErrButton::TryAgain);
        assert_eq!(bs[0].0.y, bs[1].0.y, "one row, modern {modern}");
        assert!(bs[0].0.x + bs[0].0.w < bs[1].0.x, "side by side");
    }
}

#[test]
fn the_dots_hold_open_in_browser_and_technical_details() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = blank_page(true);
    let dots = st.browse_error_buttons()[1].0;
    st.on_touch(0, dots.x + 5.0, dots.y + 5.0, 1000, &db);
    st.on_touch(2, dots.x + 5.0, dots.y + 5.0, 1040, &db);
    let menu = st.cover_menu.clone().expect("the dots open a menu");
    let labels: Vec<&str> = menu.entries.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["Open in browser", "Technical details"]);
    // Technical details shows the raw reason.
    let line = menu.layout.items[1].0;
    st.on_touch(0, line.x + 5.0, line.y + 5.0, 2000, &db);
    st.on_touch(2, line.x + 5.0, line.y + 5.0, 2040, &db);
    assert!(st.browse_error_details_open && st.cover_menu.is_none());
    // Open in browser opens the site.
    let dots = st.browse_error_buttons()[1].0;
    st.on_touch(0, dots.x + 5.0, dots.y + 5.0, 3000, &db);
    st.on_touch(2, dots.x + 5.0, dots.y + 5.0, 3040, &db);
    let line = st.cover_menu.clone().unwrap().layout.items[0].0;
    st.cmds.clear();
    st.on_touch(0, line.x + 5.0, line.y + 5.0, 4000, &db);
    st.on_touch(2, line.x + 5.0, line.y + 5.0, 4040, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenWebView { url, .. } if url == "https://mangadex.org")));
}
