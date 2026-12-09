//! A site that fails to load says so in a few words, with Try again and the three dots.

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
        ("Failed to connect to api.mangadex.org/139.255.196.196:443", "Site is not answering"),
        ("timeout", "Site is not answering"),
        ("Unable to resolve host \"api.mangadex.org\"", "Site is not answering"),
        ("nosuchhost.invalid: Name or service not known", "Site is not answering"),
        ("nosuchhost.invalid: nodename nor servname provided, or not known", "Site is not answering"),
        ("nosuchhost.invalid: No such host is known", "Site is not answering"),
        ("nosuchhost.invalid: NXDOMAIN", "Site is not answering"),
        ("Temporary failure in name resolution", "Site is not answering"),
        ("Connection refused: connect", "Site is not answering"),
        ("Connection refused (Connection refused)", "Site is not answering"),
        ("No route to host", "Site is not answering"),
        ("UnknownHostException", "Site is not answering"),
        ("HTTP 403", "Site is blocking the app"),
        ("Cloudflare protection (403)", "Site is blocking the app"),
        ("You have been rate limited. Wait a few seconds and refresh", "Too many requests"),
        ("Unexpected JSON token at offset 0", "Site did not load"),
    ];
    for (raw, headline) in cases {
        let (_db, st) = failed(raw);
        assert_eq!(st.browse_error_words().unwrap().0, headline, "{raw}");
    }
}

#[test]
fn try_again_asks_the_site_again() {
    let (db, mut st) = failed("timeout");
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
fn the_page_is_the_empty_page_parts_centred_with_a_44_button_and_dots() {
    for desktop in [false, true] {
        let (_db, st) = modern_failed("timeout", desktop);
        let e = st.browse_error_layout().expect("the failure page has the empty-page layout");
        let (cl, cw) = (st.content_left(), st.content_width());
        let centre = |r: Rect| r.x + r.w * 0.5;
        assert!((centre(e.icon) - (cl + cw * 0.5)).abs() < 1.0, "icon centred, desktop {desktop}");
        assert!((centre(e.title) - (cl + cw * 0.5)).abs() < 1.0, "words centred, desktop {desktop}");
        let bs = st.browse_error_buttons();
        let again = bs.iter().find(|(_, b)| *b == ErrButton::TryAgain).unwrap().0;
        let more = bs.iter().find(|(_, b)| *b == ErrButton::More).unwrap().0;
        assert_eq!(again.h, 44.0 * 3.0);
        assert_eq!(more.h, 44.0 * 3.0);
        assert!(again.x + again.w + 12.0 * 3.0 - 0.1 <= more.x, "the dots sit beside Try again");
        assert!(more.x + more.w <= e.open.x + e.open.w + 0.5, "inside the column");
        let mid = (again.x + more.x + more.w) * 0.5;
        assert!((mid - centre(e.title)).abs() < 2.0, "the row is centred");
    }
}

#[test]
fn classic_has_the_same_page() {
    let (_db, mut st) = failed("timeout");
    st.settings.look = Look::Classic;
    assert!(st.browse_error_layout().is_some());
    assert_eq!(st.browse_error_buttons().len(), 2);
}
