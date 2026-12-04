//! A site that fails to load says so in words, with Try again, Open the website, and the
//! raw error kept behind "Show the technical details".

use super::*;

fn failed(err: &str) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.sources = vec![SourceInfo { id: 1, name: "MangaDex".into(), lang: "en".into(), base_url: "https://mangadex.org".into(), ..Default::default() }];
    let src = st.sources[0].clone();
    st.open_source_with_feed(src, BrowseFeed::Popular);
    st.browse_loading = false;
    st.browse_error = Some(err.into());
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    st.on_touch(0, r.x + r.w * 0.5, r.y + r.h * 0.5, 1000, db);
    st.on_touch(2, r.x + r.w * 0.5, r.y + r.h * 0.5, 1030, db);
}

#[test]
fn errors_are_said_in_words() {
    let cases = [
        ("Failed to connect to api.mangadex.org/139.255.196.196:443", "MangaDex is not answering"),
        ("timeout", "MangaDex is not answering"),
        ("Unable to resolve host \"api.mangadex.org\"", "MangaDex is not answering"),
        ("HTTP 403", "MangaDex is blocking the app right now"),
        ("Cloudflare protection (403)", "MangaDex is blocking the app right now"),
        ("You have been rate limited. Wait a few seconds and refresh", "MangaDex asked the app to slow down"),
        ("Unexpected JSON token at offset 0", "MangaDex didn't load"),
    ];
    for (raw, headline) in cases {
        let (_db, st) = failed(raw);
        assert_eq!(st.browse_error_words().unwrap().0, headline, "{raw}");
    }
}

#[test]
fn the_raw_error_is_behind_details() {
    let (db, mut st) = failed("Failed to connect to api.mangadex.org/139.255.196.196:443");
    assert!(!st.browse_error_details_open);
    let details = st.browse_error_buttons().into_iter().find(|(_, b)| *b == ErrButton::Details).unwrap().0;
    tap(&mut st, &db, details);
    assert!(st.browse_error_details_open);
    assert!(st.browse_error.is_some(), "showing details is not a retry");
}

#[test]
fn try_again_and_website() {
    let (db, mut st) = failed("timeout");
    let web = st.browse_error_buttons().into_iter().find(|(_, b)| *b == ErrButton::Website).unwrap().0;
    tap(&mut st, &db, web);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenWebView { url, .. } if url == "https://mangadex.org")));
    st.cmds.clear();
    let again = st.browse_error_buttons().into_iter().find(|(_, b)| *b == ErrButton::TryAgain).unwrap().0;
    tap(&mut st, &db, again);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { .. })));
}

fn modern_failed(err: &str, desktop: bool) -> (MangaDb, AppState) {
    let (db, mut st) = failed(err);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.desktop = desktop;
    if desktop {
        st.width = 3840.0;
        st.height = 2400.0;
    }
    (db, st)
}

#[test]
fn modern_says_it_in_the_empty_page_parts_with_two_grey_44_pills() {
    for desktop in [false, true] {
        let (_db, st) = modern_failed("timeout", desktop);
        let e = st.browse_error_layout().expect("the glass page has the empty-page layout");
        let (cl, cw) = (st.content_left(), st.content_width());
        let centre = |r: Rect| r.x + r.w * 0.5;
        assert!((centre(e.icon) - (cl + cw * 0.5)).abs() < 1.0, "icon centred, desktop {desktop}");
        assert!((centre(e.title) - (cl + cw * 0.5)).abs() < 1.0, "words centred, desktop {desktop}");
        let bs = st.browse_error_buttons();
        let again = bs.iter().find(|(_, b)| *b == ErrButton::TryAgain).unwrap().0;
        let web = bs.iter().find(|(_, b)| *b == ErrButton::Website).unwrap().0;
        assert_eq!(again, e.open);
        assert_eq!(web, e.second);
        assert_eq!(again.h, 44.0 * 3.0);
        assert_eq!(web.h, 44.0 * 3.0);
        assert!(again.w <= 440.0 * 3.0 + 0.5, "a button's width, not the page: {}", again.w);
        assert!(web.y >= again.y + again.h + 12.0 * 3.0 - 0.1);
        let details = bs.iter().find(|(_, b)| *b == ErrButton::Details).unwrap().0;
        assert!(details.y >= web.y + web.h && details.h >= 36.0 * 3.0);
    }
}

#[test]
fn classic_keeps_its_wide_square_buttons() {
    let (_db, st) = failed("timeout");
    assert!(st.browse_error_layout().is_none());
    let again = st.browse_error_buttons().into_iter().find(|(_, b)| *b == ErrButton::TryAgain).unwrap().0;
    assert_eq!(again.x, 16.0 * 3.0);
    assert_eq!(again.w, st.width - 32.0 * 3.0);
}

#[test]
fn modern_taps_work_on_the_new_buttons() {
    let (db, mut st) = modern_failed("timeout", false);
    let web = st.browse_error_buttons().into_iter().find(|(_, b)| *b == ErrButton::Website).unwrap().0;
    tap(&mut st, &db, web);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenWebView { .. })));
    st.cmds.clear();
    let again = st.browse_error_buttons().into_iter().find(|(_, b)| *b == ErrButton::TryAgain).unwrap().0;
    tap(&mut st, &db, again);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { .. })));
}
