//! Settings > Tracking: always listed, a row per site while signed out, the
//! switches and the waiting count once signed in, and what its taps ask of the worker.

use super::*;
use holo_track::store::{self, Field, Wish};
use holo_track::trackers::{ANILIST, MYANIMELIST};
use holo_track::{Job, Media};

fn page() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.tracking.usable = vec![ANILIST, MYANIMELIST];
    (db, st)
}

fn signed_in(st: &mut AppState, expired: bool) {
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired });
}

fn tracking_cmds(st: &mut AppState) -> Vec<AppCmd> {
    st.take_cmds().into_iter().filter(|c| matches!(c, AppCmd::Tracking(_))).collect()
}

fn names(st: &AppState) -> Vec<String> {
    st.tracking_rows().into_iter().map(|r| r.0).collect()
}

#[test]
fn the_tracking_row_is_in_settings_always() {
    assert_eq!(SettingsSection::HUB.len(), 8);
    assert_eq!(SettingsSection::HUB[7], SettingsSection::Tracking);
    assert_eq!(SettingsSection::Tracking.title(), "Tracking");
    assert!(!SettingsSection::Tracking.own_page());
}

#[test]
fn signed_out_the_page_is_the_intro_and_the_trackers() {
    let (_db, st) = page();
    let rows = st.tracking_rows();
    assert_eq!(
        rows,
        vec![
            ("AniList".into(), String::new(), SetRowKind::Action("Sign in")),
            ("MyAnimeList".into(), String::new(), SetRowKind::Action("Sign in")),
        ]
    );
    assert!(!st.tracking_on());
}

#[test]
fn without_a_client_a_tracker_is_not_offered() {
    let (_db, mut st) = page();
    st.tracking.usable = vec![];
    assert_eq!(names(&st), Vec::<String>::new());
    st.tracking.usable = vec![MYANIMELIST];
    assert_eq!(names(&st), vec!["MyAnimeList".to_string()]);
}

#[test]
fn signed_in_the_switches_appear() {
    let (_db, mut st) = page();
    signed_in(&mut st, false);
    let rows = st.tracking_rows();
    let n: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(n, vec!["AniList", "MyAnimeList", "Update after reading", "After Mark read", "Link library", "Sync log"]);
    // A sub-line is state or a value, never an explanation.
    assert_eq!(rows[0].1, "");
    assert_eq!(rows[0].2, SetRowKind::Value("Holo Tester".into()), "one short name, the account as its value: the row never wraps");
    assert_eq!((rows[2].1.as_str(), rows[2].2.clone()), ("", SetRowKind::Toggle(true)));
    assert_eq!((rows[3].1.as_str(), rows[3].2.clone()), ("", SetRowKind::Value("Always".into())));
    st.tracking.waiting = 3;
    let rows = st.tracking_rows();
    assert_eq!(rows.last().unwrap().0, "Sync log");
    assert_eq!(rows.last().unwrap().2, SetRowKind::Value("3 waiting".into()));
}

#[test]
fn an_expired_sign_in_says_sign_in_again() {
    let (_db, mut st) = page();
    signed_in(&mut st, true);
    let rows = st.tracking_rows();
    assert_eq!((rows[0].0.as_str(), rows[0].1.as_str(), rows[0].2.clone()), ("AniList", "Sign in again", SetRowKind::Action("Sign in")));
}

#[test]
fn no_row_explains_itself() {
    let (_db, mut st) = page();
    signed_in(&mut st, false);
    st.tracking.waiting = 2;
    // Only state or a value may stand under a label.
    for (t, s, _) in st.tracking_rows() {
        assert!(s.is_empty() || s == "Sign in again", "{t}: {s}");
    }
}

#[test]
fn every_row_has_at_most_one_text_button() {
    let (_db, mut st) = page();
    signed_in(&mut st, false);
    st.tracking.waiting = 2;
    // A row's end is one kind: a button, a switch or a value, never two buttons.
    for (_, _, k) in st.tracking_rows() {
        assert!(matches!(k, SetRowKind::Action(_) | SetRowKind::Toggle(_) | SetRowKind::Value(_) | SetRowKind::Info));
    }
}

#[test]
fn tapping_sign_in_asks_the_worker() {
    let (db, mut st) = page();
    st.on_tracking_row(0, &db);
    let cmds = tracking_cmds(&mut st);
    assert!(matches!(cmds.as_slice(), [AppCmd::Tracking(Job::SignIn { tracker: 2 })]), "{cmds:?}");
    assert_eq!(st.tracking.signing_in, Some(ANILIST));
    // A row past the end does nothing.
    let mut st2 = page().1;
    st2.on_tracking_row(9, &db);
    assert!(tracking_cmds(&mut st2).is_empty());
}

#[test]
fn an_expired_row_signs_in_again_on_a_tap() {
    let (db, mut st) = page();
    signed_in(&mut st, true);
    st.on_tracking_row(0, &db);
    assert!(matches!(tracking_cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignIn { tracker: 2 })]));
}

#[test]
fn sign_out_asks_first_and_says_how_many_go() {
    let (db, mut st) = page();
    signed_in(&mut st, false);
    for n in 1..=3 {
        let m = db.upsert_manga(&MangaItem { source_id: 9, url: format!("/m{n}"), title: format!("T{n}"), ..Default::default() }).unwrap();
        let w = Wish { manga_id: m.id, tracker: ANILIST, media: Media::Manga, field: Field::Progress, value: 4.0, by_hand: false, title: format!("T{n}"), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 };
        store::put_wish(db.conn(), &w, 1_000).unwrap();
    }
    st.on_tracking_row(0, &db);
    assert!(tracking_cmds(&mut st).is_empty(), "nothing is sent before the answer");
    let a = st.tracking_alert().expect("the question is an alert");
    assert_eq!((a.title.as_str(), a.text.as_str(), a.go), ("Sign out of AniList?", "3 waiting updates will be dropped.", "Sign out"));
    let (_, [cancel, go]) = st.tracking_alert_rects().unwrap();
    st.tracking_alert_tap(go.x + go.w * 0.5, go.y + go.h * 0.5, &db);
    assert!(matches!(tracking_cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignOut { tracker: 2 })]));
    assert!(st.tracking_alert().is_none());
    // Cancel does nothing.
    st.on_tracking_row(0, &db);
    st.tracking_alert_tap(cancel.x + cancel.w * 0.5, cancel.y + cancel.h * 0.5, &db);
    assert!(tracking_cmds(&mut st).is_empty());
    assert!(st.tracking_alert().is_none());
}

#[test]
fn sign_out_with_nothing_waiting_is_a_plain_question() {
    let (db, mut st) = page();
    signed_in(&mut st, false);
    st.on_tracking_row(0, &db);
    let a = st.tracking_alert().unwrap();
    assert_eq!((a.title.as_str(), a.text.as_str()), ("Sign out of AniList?", ""), "no line when nothing waits");
}

#[test]
fn after_mark_read_flips_between_always_and_never() {
    let (db, mut st) = page();
    signed_in(&mut st, false);
    let at = names(&st).iter().position(|n| n == "After Mark read").unwrap();
    st.on_tracking_row(at, &db);
    assert!(!st.settings.tracking_after_mark_read);
    assert_eq!(st.tracking_rows()[at].2, SetRowKind::Value("Never".into()));
    st.on_tracking_row(at, &db);
    assert!(st.settings.tracking_after_mark_read);
    // The reading switch too.
    st.on_tracking_row(at - 1, &db);
    assert!(!st.settings.tracking_after_reading);
}

#[test]
fn the_sync_log_row_carries_the_waiting_count_and_there_is_no_retry_button_here() {
    let (db, mut st) = page();
    signed_in(&mut st, false);
    st.tracking.waiting = 4;
    let at = names(&st).len() - 1;
    assert_eq!(st.tracking_rows()[at].0, "Sync log");
    assert_eq!(st.tracking_rows()[at].2, SetRowKind::Value("4 waiting".into()));
    st.on_tracking_row(at, &db);
    assert!(tracking_cmds(&mut st).is_empty(), "the page only opens: Retry now is on the log");
    assert_eq!(st.screen, Screen::TrackingLog);
}

#[test]
fn the_rows_are_built_again_only_when_they_change() {
    let (_db, mut st) = page();
    for _ in 0..5 {
        let _ = st.tracking_rows();
    }
    assert_eq!(st.tracking.rows_built.get(), 1);
    signed_in(&mut st, false);
    let _ = st.tracking_rows();
    let _ = st.tracking_rows();
    assert_eq!(st.tracking.rows_built.get(), 2);
}

#[test]
fn the_page_opens_from_settings_and_its_rows_are_the_settings_rows() {
    let (db, mut st) = page();
    st.screen = Screen::Settings;
    let i = SettingsSection::HUB.iter().position(|s| *s == SettingsSection::Tracking).unwrap();
    st.settings_row_tap(SettingsSection::Tracking, 0, &db);
    assert_eq!(st.settings_rows(SettingsSection::Tracking), st.tracking_rows());
    assert_eq!(i, 7);
    assert!(matches!(tracking_cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignIn { .. })]));
}
