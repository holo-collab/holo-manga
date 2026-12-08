//! Big-screen mode: a site that fails or returns nothing shows the normal page's words and is
//! driven by the controller: the highlight starts on Try again, A asks again, Y lists Open in
//! browser and Technical details, B goes back.

use super::big_samples::{big_sample, big_setup, BigKind};
use super::big_updates::BUTTON_ID;
use super::*;

const NOW: u64 = 5_000;

fn failed(w: f32, h: f32) -> (MangaDb, AppState) {
    let (db, mut st) = big_sample(BigKind::SiteFailed, big_setup(w, h)).unwrap();
    if let Some(s) = st.active_source.as_mut() {
        s.base_url = "https://site.example".into();
    }
    st.big_focus_target();
    (db, st)
}

#[test]
fn the_highlight_starts_on_try_again_and_the_words_are_the_normal_pages() {
    let (_db, mut st) = failed(1280.0, 720.0);
    assert_eq!(st.big_targets().len(), 1);
    assert_eq!(st.big.focus, Some(BUTTON_ID));
    let (head, why, button) = st.bs_site_state_words().unwrap();
    let (nh, nw) = st.browse_error_words().unwrap();
    assert_eq!((head.as_str(), why.as_str(), button), (nh.as_str(), nw.as_str(), "Try again"));
    assert_eq!(why, "No connection");
    // An empty answer: "Site · Language" over "No titles".
    st.browse_error = Some(EMPTY_ANSWER.into());
    let (head, why, button) = st.bs_site_state_words().unwrap();
    assert!(head.contains('\u{b7}') && head.contains("English"), "{head}");
    assert_eq!((why.as_str(), button), ("No titles", "Try again"));
}

#[test]
fn a_asks_again() {
    let (db, mut st) = failed(1280.0, 720.0);
    st.take_cmds();
    assert!(st.big_press(PadButton::A, NOW, &db));
    assert!(st.browse_loading && st.browse_error.is_none());
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { .. })));
}

#[test]
fn y_opens_the_options_with_the_two_extras_and_technical_details_shows_the_raw_words() {
    let (db, mut st) = failed(1280.0, 720.0);
    assert!(st.big_press(PadButton::Y, NOW, &db));
    let o = st.big.options.clone().expect("Y opened the options");
    let labels: Vec<&str> = o.rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(labels, ["Open in browser", "Technical details"]);
    // Open in browser asks the host to open the site.
    st.big_focus_target();
    st.take_cmds();
    assert!(st.big_press(PadButton::A, NOW, &db));
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::OpenWebView { url, .. } if url == "https://site.example")));
    // Technical details: a text panel with the raw error, closed by B.
    st.big_press(PadButton::Y, NOW, &db);
    st.big_focus_target();
    st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
    st.big_press(PadButton::A, NOW, &db);
    let o = st.big.options.clone().expect("the details panel is open");
    assert_eq!(o.text.as_deref(), Some("Failed to connect to the site (timed out)"));
    assert!(st.big_press(PadButton::B, NOW, &db));
    assert!(st.big.options.is_none());
    assert_eq!(st.big_hints().iter().find(|h| h.0 == PadButton::A).map(|h| h.1), Some("Try again"));
}

#[test]
fn a_site_with_no_address_lists_only_the_details() {
    let (db, mut st) = failed(1280.0, 720.0);
    st.active_source.as_mut().unwrap().base_url.clear();
    st.big_press(PadButton::Y, NOW, &db);
    let o = st.big.options.clone().unwrap();
    assert_eq!(o.rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Technical details"]);
}

#[test]
fn b_goes_back_and_the_hints_say_what_the_buttons_do() {
    let (db, mut st) = failed(1920.0, 1080.0);
    let hints = st.big_hints();
    assert_eq!(hints.iter().find(|h| h.0 == PadButton::A).map(|h| h.1), Some("Try again"));
    assert_eq!(hints.iter().find(|h| h.0 == PadButton::Y).map(|h| h.1), Some("Options"));
    assert!(hints.iter().any(|h| h.0 == PadButton::B));
    let screen = st.screen.clone();
    assert!(st.big_press(PadButton::B, NOW, &db));
    assert_ne!(st.screen, screen, "B left the failed page");
}
