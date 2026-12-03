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
