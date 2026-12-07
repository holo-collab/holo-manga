//! The sign-in panel and the sign-out question: what they say, where they stand and what a
//! tap on them asks of the worker.

#[cfg(feature = "samples")]
use super::modal_samples::modal_sample;
use super::*;
use holo_track::trackers::ANILIST;
use holo_track::{Event, Job};

#[derive(Clone, Copy)]
struct Dev {
    look: Look,
    width: f32,
    height: f32,
    density: f32,
    desktop: bool,
}

const PHONE: Dev = Dev { look: Look::Modern, width: 780.0, height: 1688.0, density: 2.0, desktop: false };
const DESK: Dev = Dev { look: Look::Modern, width: 1280.0, height: 733.0, density: 1.0, desktop: true };

fn settings(s: Dev) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(s.density);
    st.width = s.width;
    st.height = s.height;
    st.desktop = s.desktop;
    st.top_ins = if s.desktop { 0.0 } else { 24.0 * s.density };
    st.settings.look = s.look;
    st.tracking.usable = vec![ANILIST];
    st.screen = Screen::SettingsSub(SettingsSection::Tracking);
    (db, st)
}

fn cmds(st: &mut AppState) -> Vec<AppCmd> {
    st.take_cmds().into_iter().filter(|c| matches!(c, AppCmd::Tracking(_) | AppCmd::ShowTextPrompt { .. })).collect()
}

fn tap_row(st: &mut AppState, db: &MangaDb, i: usize) {
    let r = st.tracking_row_rect(i).unwrap();
    assert!(st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, db));
}

fn names(st: &AppState) -> Vec<String> {
    st.tracking_panel().unwrap().rows.into_iter().map(|r| r.name).collect()
}

#[test]
fn signing_in_shows_the_panel_until_the_answer() {
    let (db, mut st) = settings(PHONE);
    assert!(st.modal_shape().is_none());
    st.on_tracking_row(0, &db);
    let (kind, _) = st.modal_shape().unwrap();
    assert_eq!(kind, ModalKind::TrackSignIn);
    let p = st.tracking_panel().unwrap();
    assert_eq!((p.title.as_str(), p.rows[0].name.as_str()), ("AniList", "Finish signing in in your browser"));
    assert!(p.rows[0].waiting);
    st.on_tracking_event(Event::SignedIn { tracker: ANILIST, name: "Holo Tester".into(), score: holo_track::ScoreFormat::Point100 }, &db);
    assert!(st.modal_shape().is_none());
}

#[test]
fn the_paste_row_is_on_computers_only() {
    let (db, mut phone) = settings(PHONE);
    phone.on_tracking_row(0, &db);
    assert_eq!(names(&phone), vec!["Finish signing in in your browser", "Cancel"]);
    let (db, mut desk) = settings(DESK);
    desk.on_tracking_row(0, &db);
    assert_eq!(names(&desk), vec!["Finish signing in in your browser", "Paste the address your browser ended on", "Cancel"]);
}

#[test]
fn a_pasted_address_goes_to_the_worker_as_a_secret() {
    let (db, mut st) = settings(DESK);
    st.on_tracking_row(0, &db);
    st.cmds.clear();
    tap_row(&mut st, &db, 1);
    let c = cmds(&mut st);
    assert!(matches!(c.as_slice(), [AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_PASTE, .. }]), "{c:?}");
    st.on_prompt_result(PROMPT_TRACK_PASTE, "http://127.0.0.1:47821/myanimelist?code=c&state=s".into(), &db);
    let c = cmds(&mut st);
    assert!(matches!(c.as_slice(), [AppCmd::Tracking(Job::Returned { .. })]), "{c:?}");
    assert!(!format!("{c:?}").contains("code=c"));
}

#[test]
fn cancel_ends_the_attempt() {
    let (db, mut st) = settings(PHONE);
    st.on_tracking_row(0, &db);
    st.cmds.clear();
    tap_row(&mut st, &db, 1);
    assert!(matches!(cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::CancelSignIn)]));
    assert_eq!(st.tracking.signing_in, None);
    assert!(st.modal_shape().is_none());
}

#[test]
fn outside_and_back_cancel_it_too() {
    let (db, mut st) = settings(PHONE);
    st.on_tracking_row(0, &db);
    st.cmds.clear();
    assert!(st.tracking_panel_tap(5.0, 5.0, &db));
    assert!(matches!(cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::CancelSignIn)]));
    st.on_tracking_row(0, &db);
    st.cmds.clear();
    st.handle_back(&db);
    assert!(matches!(cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::CancelSignIn)]));
    assert!(st.modal_shape().is_none());
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Tracking), "Back closed the panel, not the page");
}

#[test]
fn a_failure_says_why_in_the_error_colour() {
    let (db, mut st) = settings(PHONE);
    st.on_tracking_row(0, &db);
    st.on_tracking_event(Event::SignInFailed { tracker: ANILIST, why: "the site refused it".into() }, &db);
    let p = st.tracking_panel().unwrap();
    assert_eq!(p.rows[0].name, "Could not sign in: the site refused it");
    assert!(p.rows[0].error && !p.rows[0].waiting);
    assert_eq!(p.rows[1].name, "Cancel");
    assert_eq!(st.tracking.signing_in, None);
    st.cmds.clear();
    tap_row(&mut st, &db, 1);
    assert!(st.modal_shape().is_none());
    assert!(cmds(&mut st).is_empty(), "nothing is going on, so nothing to cancel");
}

#[cfg(feature = "samples")]
fn sample(s: Dev) -> super::modal_samples::SampleSetup {
    super::modal_samples::SampleSetup { look: s.look, frosted: true, width: s.width, height: s.height, density: s.density, desktop: s.desktop }
}

#[cfg(feature = "samples")]
#[test]
fn every_tracking_kind_has_a_sample() {
    for k in [ModalKind::TrackSignIn, ModalKind::TrackQuestion] {
        for s in [PHONE, DESK] {
            let (_, st) = modal_sample(k, sample(s));
            assert_eq!(st.modal_shape().map(|(m, _)| m), Some(k), "{k:?}");
        }
        assert!(ModalKind::ALL.contains(&k));
    }
}

#[test]
fn the_question_answers_by_place() {
    let (db, mut st) = settings(PHONE);
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
    st.on_tracking_row(0, &db);
    assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackQuestion);
    assert_eq!(names(&st), vec!["Sign out of AniList?", "Sign out", "Cancel"]);
    st.cmds.clear();
    tap_row(&mut st, &db, 1);
    assert!(matches!(cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignOut { tracker: 2 })]));
    assert!(st.modal_shape().is_none());
}

#[cfg(feature = "samples")]
#[test]
fn the_panel_stands_inside_the_window_and_rows_are_one_height() {
    for s in [PHONE, DESK] {
        let (_, st) = modal_sample(ModalKind::TrackSignIn, sample(s));
        let (_, l) = st.tracking_sheet_layout().unwrap();
        assert!(l.panel.x >= 0.0 && l.panel.y >= 0.0 && l.panel.x + l.panel.w <= s.width && l.panel.y + l.panel.h <= s.height, "{l:?}");
        let n = st.tracking_panel().unwrap().rows.len();
        assert!(l.list.h >= n as f32 * l.row_h - 0.5);
        assert_eq!(l.bar.is_some(), !s.desktop, "a sheet on a phone, a panel on a computer");
    }
}
