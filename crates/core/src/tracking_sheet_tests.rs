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
    st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()).collect()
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
    for k in [ModalKind::TrackSignIn, ModalKind::TrackQuestion, ModalKind::TrackSheet] {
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

// ---- The title's tracking sheet (Task 11) ----

mod sheet {
    use super::*;
    use crate::model::TrackLink;
    use holo_track::store;
    use holo_track::trackers::MYANIMELIST;

    pub(super) fn page(kind: i32, private: bool, desktop: bool) -> (MangaDb, AppState, MangaItem) {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(3.0);
        st.desktop = desktop;
        st.width = if desktop { 1920.0 } else { 1080.0 };
        st.height = if desktop { 1200.0 } else { 2400.0 };
        st.settings.select_tip_seen = true;
        let m = db
            .upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Frieren".into(), kind, in_library: true, is_private: private, ..Default::default() })
            .unwrap();
        let chs: Vec<ChapterItem> = (1..=8).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
        st.open_manga_detail(m.clone(), &db);
        st.detail_loading = false;
        st.cmds.clear();
        (db, st, m)
    }

    pub(super) fn sign_in(st: &mut AppState, tracker: i32) {
        st.tracking.accounts.push(TrackerAccount { tracker, name: "Holo Tester".into(), expired: false });
    }

    pub(super) fn link(tracker: i32) -> TrackLink {
        TrackLink {
            tracker_id: tracker,
            remote_id: 1001,
            title: "Sousou no Frieren".into(),
            last_chapter_read: 42.0,
            total_chapters: 120,
            status: 1,
            score: 85.0,
            tracking_url: "https://anilist.co/manga/1001".into(),
            ..Default::default()
        }
    }

    fn more(st: &mut AppState) -> Vec<String> {
        st.open_title_menu(TitleMenu::More);
        st.title_menu_items().into_iter().map(|i| i.label).collect()
    }

    pub(super) fn open(st: &mut AppState, db: &MangaDb) {
        st.press_title_button(TitleButton::More, db);
        assert!(st.title_menu.is_some());
        let r = st.title_menu_rows().into_iter().find(|(_, i)| i.act == TitleAct::Tracking).map(|(r, _)| r).unwrap();
        st.on_touch(0, r.x + r.w * 0.5, r.y + r.h * 0.5, 100, db);
        st.on_touch(2, r.x + r.w * 0.5, r.y + r.h * 0.5, 130, db);
    }

    pub(super) fn rows(st: &AppState) -> Vec<(String, String)> {
        st.tracking_panel().unwrap().rows.iter().map(|r| (r.name.clone(), r.sub.clone())).collect()
    }

    #[test]
    fn no_tracking_row_while_signed_out_or_for_a_private_title() {
        let (_db, mut st, _) = page(0, false, false);
        assert!(!st.tracking_button_shown());
        assert!(!more(&mut st).iter().any(|l| l.contains("Tracking")));
        let (_db, mut st, _) = page(0, true, false);
        sign_in(&mut st, ANILIST);
        assert!(!st.tracking_button_shown());
        assert!(!more(&mut st).iter().any(|l| l.contains("Tracking")));
    }

    #[test]
    fn signed_in_the_more_list_offers_tracking_with_the_link_count() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        sign_in(&mut st, MYANIMELIST);
        assert!(st.tracking_button_shown());
        st.press_title_button(TitleButton::More, &db);
        let labels: Vec<String> = st.title_menu_items().into_iter().map(|i| i.label).collect();
        assert!(labels.contains(&"Tracking".to_string()), "{labels:?}");
        st.title_menu = None;
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        store::save_link(db.conn(), m.id, &link(MYANIMELIST)).unwrap();
        st.press_title_button(TitleButton::More, &db);
        let labels: Vec<String> = st.title_menu_items().into_iter().map(|i| i.label).collect();
        assert!(labels.contains(&"Tracking \u{b7} 2".to_string()), "{labels:?}");
    }

    #[test]
    fn a_third_button_does_not_fit_a_narrow_phones_row_so_tracking_is_in_the_more_list() {
        // The row is 360 dp less the two sides; Library and Download already need most of it.
        let need = |l: &str| AppState::title_button_need(l, 1.0);
        let row = 360.0 - 2.0 * 16.0;
        let gaps = 2.0 * 12.0;
        assert!(need("Add to library") + need("Download") + need("Tracking \u{b7} 2") + gaps > row);
        let (_db, mut st, _) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        let f = st.title_flow();
        assert!(f.library.w > 0.0 && f.download.w > 0.0);
    }

    #[test]
    fn the_sheet_shows_a_linked_block() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        st.tracking.accounts.push(TrackerAccount { tracker: 9, name: "x".into(), expired: false });
        st.tracking.accounts.pop();
        db.set_setting("tracking_score_2", "Point10Decimal").unwrap();
        open(&mut st, &db);
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet);
        let r = rows(&st);
        assert_eq!(r[0].0, "AniList \u{b7} Sousou no Frieren");
        for want in [("Status", "Reading"), ("Chapters", "42 / 120"), ("Score", "8.5"), ("Started", "Not set"), ("Finished", "Not set"), ("Private", "Off")] {
            assert!(r.contains(&(want.0.to_string(), want.1.to_string())), "{want:?} in {r:?}");
        }
        assert!(!r.iter().any(|(n, _)| n.contains("Open on") || n.contains("Remove")), "those live behind the three dots: {r:?}");
        assert!(st.tracking_panel().unwrap().rows[0].dots);
    }

    #[test]
    fn the_sheet_shows_not_linked_for_an_unlinked_tracker() {
        let (db, mut st, _) = page(0, false, false);
        sign_in(&mut st, MYANIMELIST);
        open(&mut st, &db);
        let r = rows(&st);
        assert_eq!(r[0].0, "MyAnimeList");
        assert_eq!(r[1], ("Link".to_string(), "Not linked".to_string()));
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn anime_words_in_the_sheet() {
        let (db, mut st, m) = page(1, false, false);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        let r = rows(&st);
        assert!(r.contains(&("Episodes".to_string(), "42 / 120".to_string())), "{r:?}");
        assert!(r.contains(&("Status".to_string(), "Watching".to_string())), "{r:?}");
    }

    #[test]
    fn mal_rows_have_no_private_switch_and_no_total_says_a_question_mark() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, MYANIMELIST);
        store::save_link(db.conn(), m.id, &TrackLink { total_chapters: 0, score: 7.0, ..link(MYANIMELIST) }).unwrap();
        open(&mut st, &db);
        let r = rows(&st);
        assert!(!r.iter().any(|(n, _)| n == "Private"), "{r:?}");
        assert!(r.contains(&("Chapters".to_string(), "42 / ?".to_string())));
        assert!(r.contains(&("Score".to_string(), "7".to_string())));
    }

    #[test]
    fn no_row_explains_itself() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        sign_in(&mut st, MYANIMELIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        for r in st.tracking_panel().unwrap().rows.iter() {
            assert!(!r.sentence, "{r:?}");
            assert!(r.sub.chars().count() <= 24 && !r.sub.contains(". "), "a value or a state only: {r:?}");
        }
    }

    #[test]
    fn open_on_the_site_is_behind_the_three_dots() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        let dots = st.tracking_dots_rect(0).unwrap();
        assert!(dots.w >= 44.0 * st.density && dots.h >= 44.0 * st.density);
        assert!(st.tracking_panel_tap(dots.x + dots.w * 0.5, dots.y + dots.h * 0.5, &db));
        let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert_eq!(labels, vec!["Open on the site", "Remove"]);
        st.cmds.clear();
        let rows = st.choice_rows();
        let r = rows[0].0;
        st.on_touch(0, r.x + 5.0, r.y + r.h * 0.5, 200, &db);
        st.on_touch(2, r.x + 5.0, r.y + r.h * 0.5, 230, &db);
        let url = st.take_cmds().into_iter().find_map(|c| if let AppCmd::OpenInBrowser { url } = c { Some(url) } else { None }).expect("the browser is asked");
        assert_eq!(url.0, "https://anilist.co/manga/1001");
    }

    #[test]
    fn the_sheet_asks_nothing_of_the_worker() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        assert!(cmds(&mut st).is_empty());
    }

    #[test]
    fn the_sheet_closes_with_back_and_with_a_touch_outside() {
        let (db, mut st, _) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        open(&mut st, &db);
        assert!(st.modal_shape().is_some());
        st.handle_back(&db);
        assert!(st.modal_shape().is_none());
        assert_eq!(st.screen, Screen::MangaDetail);
        open(&mut st, &db);
        assert!(st.tracking_panel_tap(5.0, 5.0, &db));
        assert!(st.modal_shape().is_none());
    }
}

// ---- Editing in the sheet (Task 12) ----

mod edit {
    use super::sheet::{link, open, page, rows, sign_in};
    use super::*;
    use crate::model::TrackLink;
    use holo_track::date::from_ymd;
    use holo_track::store::{self, Field, Wish};

    fn tap_text(st: &mut AppState, db: &MangaDb, name: &str) {
        let i = st.tracking_panel().unwrap().rows.iter().position(|r| r.name == name).unwrap_or_else(|| panic!("row {name}"));
        // A long sheet scrolls: bring the row to the top of the list first.
        let top = st.tracking_sheet_layout().unwrap().1;
        st.tracking.sheet.as_mut().unwrap().scroll = 0.0;
        st.tracking_scroll_by((i as f32 * top.row_h).min(st.tracking_max_scroll()));
        let r = st.tracking_row_rect(i).unwrap();
        assert!(r.y >= top.list.y - 0.5 && r.y + r.h <= top.list.y + top.list.h + 0.5, "row {name} is in the list");
        assert!(st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, db));
    }

    fn pick(st: &mut AppState, db: &MangaDb, label: &str) {
        let (labels, _) = st.choice_options(st.choice_menu.expect("a list is open").0);
        let i = labels.iter().position(|l| l == label).unwrap_or_else(|| panic!("{label} in {labels:?}"));
        let r = st.choice_rows()[i].0;
        st.on_touch(0, r.x + 5.0, r.y + r.h * 0.5, 300, db);
        st.on_touch(2, r.x + 5.0, r.y + r.h * 0.5, 330, db);
    }

    fn wishes(db: &MangaDb) -> Vec<Wish> {
        store::queue_items(db.conn()).unwrap().into_iter().map(|i| i.wish).collect()
    }

    fn linked(kind: i32) -> (MangaDb, AppState, MangaItem) {
        linked_on(kind, true)
    }

    /// `desktop` keeps the typed questions as commands (a phone turns them into its own box).
    fn linked_on(kind: i32, desktop: bool) -> (MangaDb, AppState, MangaItem) {
        let (db, mut st, m) = page(kind, false, desktop);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        (db, st, m)
    }

    fn value(st: &AppState, name: &str) -> String {
        rows(st).into_iter().find(|(n, _)| n == name).map(|(_, v)| v).unwrap_or_default()
    }

    #[test]
    fn changing_status_waits_in_the_queue_by_hand() {
        let (db, mut st, _) = linked(0);
        tap_text(&mut st, &db, "Status");
        pick(&mut st, &db, "Completed");
        let w = wishes(&db);
        assert_eq!(w.len(), 1);
        assert_eq!((w[0].field, w[0].by_hand, w[0].value), (Field::Status, true, holo_track::status_code(ANILIST, holo_track::Status::Completed).unwrap() as f64));
        assert_eq!(value(&st, "Status"), "Completed", "the sheet shows the wanted value at once");
        assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::Poke))));
    }

    #[test]
    fn a_typed_lower_chapter_count_is_sent() {
        let (db, mut st, _) = linked(0);
        tap_text(&mut st, &db, "Chapters");
        let c = st.take_cmds();
        assert!(c.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_PROGRESS, title, .. } if title == "Chapters read")), "{c:?}");
        st.on_prompt_result(PROMPT_TRACK_PROGRESS, "30".into(), &db);
        let w = wishes(&db);
        assert_eq!((w[0].field, w[0].value, w[0].by_hand), (Field::Progress, 30.0, true));
        assert_eq!(value(&st, "Chapters"), "30 / 120");
    }

    #[test]
    fn a_bad_number_is_refused_with_a_message() {
        let (db, mut st, _) = linked(0);
        tap_text(&mut st, &db, "Chapters");
        st.on_prompt_result(PROMPT_TRACK_PROGRESS, "abc".into(), &db);
        assert!(wishes(&db).is_empty());
        assert_eq!(st.active_toast().as_deref(), Some("Type a whole number"));
        st.on_prompt_result(PROMPT_TRACK_PROGRESS, "-3".into(), &db);
        assert!(wishes(&db).is_empty());
    }

    #[test]
    fn hundred_point_scores_are_typed_and_five_stars_are_picked() {
        let (db, mut st, _) = linked(0);
        db.set_setting("tracking_score_2", "Point100").unwrap();
        tap_text(&mut st, &db, "Score");
        let c = st.take_cmds();
        assert!(c.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_SCORE, title, .. } if title == "Score from 0 to 100")), "{c:?}");
        st.on_prompt_result(PROMPT_TRACK_SCORE, "93".into(), &db);
        assert_eq!(wishes(&db)[0].value, 93.0);
        assert_eq!(value(&st, "Score"), "93");
        tap_text(&mut st, &db, "Score");
        st.on_prompt_result(PROMPT_TRACK_SCORE, "140".into(), &db);
        assert_eq!(st.active_toast().as_deref(), Some("Type a score from 0 to 100"));
        db.set_setting("tracking_score_2", "Point10Decimal").unwrap();
        tap_text(&mut st, &db, "Score");
        let c = st.take_cmds();
        assert!(c.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_SCORE, title, .. } if title == "Score from 0.0 to 10.0")), "{c:?}");
        st.on_prompt_result(PROMPT_TRACK_SCORE, "8.5".into(), &db);
        assert_eq!(value(&st, "Score"), "8.5");
        db.set_setting("tracking_score_2", "Point5").unwrap();
        tap_text(&mut st, &db, "Score");
        assert_eq!(st.choice_options(st.choice_menu.unwrap().0).0.len(), 6);
    }

    #[test]
    fn the_number_prompt_brings_the_number_keyboard() {
        assert_eq!(InputClass::Number as i32, 4);
        let (db, mut st, _) = linked_on(0, false);
        tap_text(&mut st, &db, "Chapters");
        st.sync_prompt();
        assert_eq!(st.phone_prompt.as_ref().unwrap().class(), InputClass::Number);
    }

    #[test]
    fn date_choices_offer_today_first_read_typed_and_clear() {
        let (db, mut st, m) = linked(0);
        let ch = db.list_chapters(m.id).unwrap()[0].id;
        db.restore_history(ch, m.id, from_ymd(2025, 3, 12, 0) + 3_600_000).unwrap();
        tap_text(&mut st, &db, "Started");
        let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert_eq!(labels, vec!["Today", "First read here (12 Mar 2025)", "Type a date...", "Clear"]);
        pick(&mut st, &db, "Clear");
        let w = wishes(&db);
        assert_eq!((w[0].field, w[0].value), (Field::Start, 0.0));
        assert_eq!(value(&st, "Started"), "Not set");
        tap_text(&mut st, &db, "Finished");
        let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert_eq!(labels.len(), 4);
    }

    #[test]
    fn a_title_never_read_here_has_no_first_read_choice() {
        let (db, mut st, _) = linked(0);
        tap_text(&mut st, &db, "Started");
        let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert_eq!(labels, vec!["Today", "Type a date...", "Clear"]);
    }

    #[test]
    fn today_is_the_local_date() {
        let (db, mut st, _) = linked(0);
        st.tz_offset_ms = 7 * 3_600_000;
        st.clock_ms = (from_ymd(2025, 3, 11, 0) + 17 * 3_600_000 + 30 * 60_000) as u64;
        tap_text(&mut st, &db, "Started");
        pick(&mut st, &db, "Today");
        assert_eq!(wishes(&db)[0].value, from_ymd(2025, 3, 12, 7 * 3_600_000) as f64);
        assert_eq!(value(&st, "Started"), "12 Mar 2025");
    }

    #[test]
    fn a_typed_date_is_taken_and_a_bad_one_refused() {
        let (db, mut st, _) = linked(0);
        tap_text(&mut st, &db, "Finished");
        pick(&mut st, &db, "Type a date...");
        let c = st.take_cmds();
        assert!(c.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_DATE, hint, .. } if hint == "2025-03-12")), "{c:?}");
        st.on_prompt_result(PROMPT_TRACK_DATE, "2025-04-02".into(), &db);
        let w = wishes(&db);
        assert_eq!((w[0].field, w[0].value), (Field::Finish, from_ymd(2025, 4, 2, 0) as f64));
        tap_text(&mut st, &db, "Finished");
        pick(&mut st, &db, "Type a date...");
        st.on_prompt_result(PROMPT_TRACK_DATE, "next week".into(), &db);
        assert_eq!(st.active_toast().as_deref(), Some("Type the date as year-month-day, like 2025-03-12"));
        assert_eq!(wishes(&db).len(), 1);
    }

    #[test]
    fn incognito_does_not_stop_a_change_by_hand() {
        let (db, mut st, _) = linked(0);
        st.settings.incognito_mode = true;
        tap_text(&mut st, &db, "Private");
        assert_eq!(wishes(&db).len(), 1);
    }

    #[test]
    fn private_flips_on_a_tap() {
        let (db, mut st, _) = linked(0);
        tap_text(&mut st, &db, "Private");
        let w = wishes(&db);
        assert_eq!((w[0].field, w[0].value, w[0].by_hand), (Field::Private, 1.0, true));
        assert_eq!(value(&st, "Private"), "On");
        tap_text(&mut st, &db, "Private");
        assert_eq!(value(&st, "Private"), "Off");
    }

    #[test]
    fn removing_asks_once_and_keeps_the_entry_on_the_site() {
        let (db, mut st, m) = linked(0);
        let dots = st.tracking_dots_rect(0).unwrap();
        st.tracking_panel_tap(dots.x + dots.w * 0.5, dots.y + dots.h * 0.5, &db);
        pick(&mut st, &db, "Remove");
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackQuestion);
        let n = names(&st);
        assert_eq!(n, vec!["Remove the AniList link? The entry stays on AniList.", "Remove", "Cancel"]);
        // Cancel keeps the link.
        let r = st.tracking_row_rect(2).unwrap();
        st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, &db);
        assert!(store::get_link(db.conn(), m.id, ANILIST).unwrap().is_some());
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet);
        // Remove drops it, sends nothing.
        st.tracking_panel_tap(dots.x + dots.w * 0.5, dots.y + dots.h * 0.5, &db);
        pick(&mut st, &db, "Remove");
        let r = st.tracking_row_rect(1).unwrap();
        st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, &db);
        assert!(store::get_link(db.conn(), m.id, ANILIST).unwrap().is_none());
        assert!(wishes(&db).is_empty());
        assert_eq!(rows(&st)[1], ("Link".to_string(), "Not linked".to_string()));
    }

    #[test]
    fn mark_here_too_marks_local_chapters_and_sends_nothing() {
        let (db, mut st, m) = linked(0);
        let chs: Vec<ChapterItem> = (1..=50).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 200).unwrap();
        st.tracking.sheet.as_mut().unwrap().list_ahead = vec![(ANILIST, 42)];
        st.rebuild_tracking_sheet(&db);
        assert!(rows(&st).iter().any(|(n, _)| n == "Mark 1-42 read here too"), "{:?}", rows(&st));
        tap_text(&mut st, &db, "Mark 1-42 read here too");
        let read: Vec<f32> = db.list_chapters(m.id).unwrap().into_iter().filter(|c| c.read).map(|c| c.chapter_number).collect();
        assert_eq!(read.len(), 42);
        assert!(read.iter().all(|n| *n <= 42.0));
        assert!(wishes(&db).is_empty());
        assert!(!rows(&st).iter().any(|(n, _)| n.starts_with("Mark 1-")), "the row is gone once done");
    }

    #[test]
    fn the_offset_question_counts_thirteen_as_one() {
        let (db, mut st, m) = page(1, false, false);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        let chs: Vec<ChapterItem> = (13..=24).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Episode {n}"), chapter_number: n as f32, ..Default::default() }).collect();
        db.conn().execute("DELETE FROM chapters WHERE manga_id = ?1", [m.id]).unwrap();
        db.sync_chapters(m.id, &chs, 300).unwrap();
        open(&mut st, &db);
        assert!(rows(&st).iter().any(|(n, _)| n == "Count episode 13 as 1"), "{:?}", rows(&st));
        tap_text(&mut st, &db, "Count episode 13 as 1");
        assert_eq!(store::get_link(db.conn(), m.id, ANILIST).unwrap().unwrap().episode_offset, 12);
        assert!(wishes(&db).is_empty());
        assert!(!rows(&st).iter().any(|(n, _)| n.starts_with("Count episode")));
    }

    #[test]
    fn no_offset_row_on_a_manga_or_when_episodes_start_at_one() {
        let (db, st, _) = linked(0);
        assert!(!rows(&st).iter().any(|(n, _)| n.starts_with("Count episode")));
        let _ = (&db, TrackLink::default());
    }

    #[test]
    fn the_date_list_is_wide_enough_for_a_date_in_a_line() {
        let (db, mut st, m) = linked(0);
        let ch = db.list_chapters(m.id).unwrap()[0].id;
        db.restore_history(ch, m.id, from_ymd(2025, 3, 12, 0) + 3_600_000).unwrap();
        tap_text(&mut st, &db, "Started");
        let w = st.choice_rect().unwrap().w;
        assert!(w >= 300.0 * st.density - 1.0, "{w}");
    }
}
