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
    assert_eq!(p.rows[1].name, "Try again");
    assert_eq!(p.rows[2].name, "Cancel");
    assert_eq!(st.tracking.signing_in, None);
    st.cmds.clear();
    tap_row(&mut st, &db, 2);
    assert!(st.modal_shape().is_none());
    assert!(cmds(&mut st).is_empty(), "nothing is going on, so nothing to cancel");
}

#[test]
fn a_failure_offers_try_again_which_starts_the_sign_in_again() {
    let (db, mut st) = settings(PHONE);
    st.on_tracking_row(0, &db);
    st.on_tracking_event(Event::SignInFailed { tracker: ANILIST, why: "The sign-in took too long. Try again.".into() }, &db);
    st.cmds.clear();
    tap_row(&mut st, &db, 1);
    assert!(matches!(cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignIn { tracker })] if *tracker == ANILIST));
    assert_eq!(st.tracking.signing_in, Some(ANILIST));
    assert!(st.tracking.sign_in_failed.is_none());
}

#[cfg(feature = "samples")]
fn sample(s: Dev) -> super::modal_samples::SampleSetup {
    super::modal_samples::SampleSetup { look: s.look, frosted: true, width: s.width, height: s.height, density: s.density, desktop: s.desktop }
}

#[cfg(feature = "samples")]
#[test]
fn every_tracking_kind_has_a_sample() {
    for k in [ModalKind::TrackSignIn, ModalKind::TrackQuestion, ModalKind::TrackSheet, ModalKind::TrackDetail] {
        for s in [PHONE, DESK] {
            let (_, st) = modal_sample(k, sample(s));
            assert_eq!(st.modal_shape().map(|(m, _)| m), Some(k), "{k:?}");
        }
        assert!(ModalKind::ALL.contains(&k));
    }
}

#[test]
fn the_question_is_the_shared_alert_with_a_cancel_and_the_action_side_by_side() {
    for dev in [PHONE, DESK] {
        let (db, mut st) = settings(dev);
        st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
        st.on_tracking_row(0, &db);
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackQuestion);
        assert!(st.tracking_panel().is_none(), "no list sheet with plain rows");
        let a = st.tracking_alert().unwrap();
        assert_eq!((a.title.as_str(), a.go), ("Sign out of AniList?", "Sign out"));
        let (b, [cancel, go]) = st.tracking_alert_rects().unwrap();
        assert!(cancel.x + cancel.w <= go.x && (cancel.y - go.y).abs() < 0.5, "side by side");
        assert!(b.x >= 0.0 && b.x + b.w <= dev.width && b.y >= 0.0 && b.y + b.h <= dev.height);
        assert_eq!(st.modal_shape().unwrap().1, b);
        st.cmds.clear();
        st.tracking_alert_tap(go.x + go.w * 0.5, go.y + go.h * 0.5, &db);
        assert!(matches!(cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignOut { tracker: 2 })]));
        assert!(st.modal_shape().is_none());
    }
}

#[test]
fn a_touch_outside_the_alert_and_back_close_it_without_doing_it() {
    let (db, mut st) = settings(PHONE);
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
    st.on_tracking_row(0, &db);
    st.cmds.clear();
    st.tracking_alert_tap(2.0, 2.0, &db);
    assert!(st.modal_shape().is_none() && cmds(&mut st).is_empty());
    st.on_tracking_row(0, &db);
    assert!(st.tracking_panel_dismiss());
    assert!(st.modal_shape().is_none() && cmds(&mut st).is_empty());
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
        st.height = 2400.0;
        if desktop {
            st.set_window_width(st.width);
        }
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
        let r = st.title_tracking_button().expect("the Tracking button");
        let x = r.x + r.w * 0.5 + st.side_frame();
        st.on_touch(0, x, r.y + r.h * 0.5, 100, db);
        st.on_touch(2, x, r.y + r.h * 0.5, 130, db);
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
    fn signed_in_the_title_page_has_a_tracking_button_with_the_link_count_and_the_more_list_has_none() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        sign_in(&mut st, MYANIMELIST);
        assert!(st.tracking_button_shown());
        assert_eq!(st.title_tracking_words().0, "Tracking");
        st.press_title_button(TitleButton::More, &db);
        let labels: Vec<String> = st.title_menu_items().into_iter().map(|i| i.label).collect();
        assert!(!labels.iter().any(|l| l.starts_with("Tracking")), "one way in, not two: {labels:?}");
        st.title_menu = None;
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        store::save_link(db.conn(), m.id, &link(MYANIMELIST)).unwrap();
        st.refresh_tracking_count(&db);
        assert_eq!(st.title_tracking_words(), ("Tracking \u{b7} 2".to_string(), "2".to_string()));
    }

    #[test]
    fn the_three_buttons_stand_in_one_row_at_every_width_with_the_word_only_where_it_fits() {
        // Each need is the words plus the icon and a few dp at each side; the row is the page less its sides.
        for (width, kind, in_library) in [(360.0, 0, true), (360.0, 0, false), (360.0, 1, false), (390.0, 0, true), (390.0, 0, false), (412.0, 0, false), (600.0, 0, false)] {
            let (db, mut st, m) = page(kind, false, false);
            st.density = 1.0;
            st.width = width;
            st.height = 800.0;
            st.top_ins = 24.0;
            sign_in(&mut st, ANILIST);
            store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
            if let Some(m) = st.detail_manga.as_mut() {
                m.in_library = in_library;
            }
            st.refresh_tracking_count(&db);
            let f = st.title_flow();
            let tag = format!("{width} kind {kind} in_library {in_library}");
            assert!(f.library.w > 0.0 && f.download.w > 0.0 && f.third.w > 0.0, "{tag}");
            assert!(f.library.y == f.download.y && f.download.y == f.third.y, "{tag}: one row");
            assert!(f.library.x + f.library.w + 11.9 <= f.download.x && f.download.x + f.download.w + 11.9 <= f.third.x, "{tag}: the standard gaps");
            assert!((f.third.x + f.third.w - (width - 16.0)).abs() < 0.5, "{tag}: the row ends at the page's side");
            let word = |l: &str| AppState::title_word_dp(l);
            let (full, _) = st.title_tracking_words();
            assert!(f.library.w >= word(st.title_library_label()) + 26.0 + 8.0 - 0.5, "{tag}: In library is not cut");
            assert!(f.download.w >= word("Download") + 26.0 + 8.0 - 0.5, "{tag}: Download is not cut");
            if !f.third_short {
                assert!(f.third.w >= word(&full) + 26.0 + 16.0 - 0.5, "{tag}: Tracking is not cut");
            }
            if width <= 390.0 {
                assert!(f.third_short, "{tag}: a narrow row shows the count alone");
            }
            if width >= 600.0 {
                assert!(!f.third_short, "{tag}: room enough for the word");
            }
        }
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
        // One site applies and it is linked: the sheet opens on its page.
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackDetail);
        let p = st.tracking_panel().unwrap();
        assert_eq!(p.title, "AniList");
        let r = rows(&st);
        assert_eq!(r[0], ("Sousou no Frieren".to_string(), String::new()), "the linked entry's title, one quiet line under the title");
        assert!(p.rows[0].heading && p.rows[0].act.is_none());
        for want in [("Status", "Reading"), ("Chapters", "42 / 120"), ("Score", "8.5"), ("Started", "Not set"), ("Finished", "Not set"), ("Private", "Off")] {
            assert!(r.contains(&(want.0.to_string(), want.1.to_string())), "{want:?} in {r:?}");
        }
        assert!(!r.iter().any(|(n, _)| n.contains("Open on") || n.contains("Remove")), "those live behind the three dots: {r:?}");
        assert!(p.back && st.tracking_dots_rect().is_some(), "a back control at the left, the three dots at the right");
    }

    #[test]
    fn a_format_with_no_choices_has_no_score_row() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        db.set_setting("tracking_score_2", "NoScore").unwrap();
        open(&mut st, &db);
        let r = rows(&st);
        assert!(r.iter().any(|(n, _)| n == "Status"), "{r:?}");
        assert!(!r.iter().any(|(n, _)| n == "Score"), "{r:?}");
    }

    #[test]
    fn saved_formats_are_read_by_name() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        let mut l = link(ANILIST);
        l.score = 6.0;
        store::save_link(db.conn(), m.id, &l).unwrap();
        db.set_setting("tracking_score_2", "KitsuRegular").unwrap();
        open(&mut st, &db);
        let r = rows(&st);
        assert!(r.contains(&("Score".to_string(), "\u{2605} 1.5".to_string())), "{r:?}");
    }

    #[test]
    fn the_sheet_shows_not_linked_for_an_unlinked_tracker() {
        let (db, mut st, _) = page(0, false, false);
        sign_in(&mut st, MYANIMELIST);
        open(&mut st, &db);
        // One site applies and it is not linked: page one, with its Link row.
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet);
        let r = rows(&st);
        assert_eq!(r, vec![("MyAnimeList".to_string(), String::new())]);
        let row = &st.tracking_panel().unwrap().rows[0];
        assert_eq!((row.end, row.act), (TrackEnd::Button("Link"), Some(TrackingAct::Edit(Edit::Link(MYANIMELIST)))));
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
            assert!(r.sub.chars().count() <= 40 && !r.sub.contains(". "), "a value or a state only: {r:?}");
        }
    }

    #[test]
    fn open_on_the_site_is_behind_the_three_dots() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        let dots = st.tracking_dots_rect().unwrap();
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
    use holo_track::trackers::{BANGUMI, KITSU, MANGAUPDATES, MYANIMELIST, SHIKIMORI};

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
        bring(st, i);
        let r = st.choice_rows()[i].0;
        st.on_touch(0, r.x + 5.0, r.y + r.h * 0.5, 300, db);
        st.on_touch(2, r.x + 5.0, r.y + r.h * 0.5, 330, db);
    }

    /// Scrolls the open list until line `i` stands inside its box.
    fn bring(st: &mut AppState, i: usize) {
        for _ in 0..30 {
            let (b, r) = (st.choice_rect().unwrap(), st.choice_rows()[i].0);
            if r.y >= b.y - 0.5 && r.y + r.h <= b.y + b.h + 0.5 {
                return;
            }
            let dy = if r.y < b.y { r.y - b.y } else { r.y + r.h - b.y - b.h };
            if !st.choice_scroll_by(dy) {
                break;
            }
        }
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
        assert_eq!(labels, vec!["Today", "First read \u{b7} 12 Mar 2025", "Type a date...", "Clear"]);
        pick(&mut st, &db, "Clear");
        let w = wishes(&db);
        assert_eq!((w[0].field, w[0].value), (Field::Start, 0.0));
        assert_eq!(value(&st, "Started"), "Not set");
        tap_text(&mut st, &db, "Finished");
        let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert_eq!(labels.len(), 4);
    }

    #[test]
    fn an_anime_says_first_watched_and_the_date_comes_last() {
        let (db, mut st, m) = linked(1);
        let ch = db.list_chapters(m.id).unwrap()[0].id;
        db.restore_history(ch, m.id, from_ymd(2025, 3, 12, 0) + 3_600_000).unwrap();
        tap_text(&mut st, &db, "Started");
        let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert_eq!(labels[1], "First watched \u{b7} 12 Mar 2025");
        assert!(labels.iter().all(|l| !l.contains('(')), "no brackets around the date: {labels:?}");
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
        let dots = st.tracking_dots_rect().unwrap();
        st.tracking_panel_tap(dots.x + dots.w * 0.5, dots.y + dots.h * 0.5, &db);
        pick(&mut st, &db, "Remove");
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackQuestion);
        let a = st.tracking_alert().unwrap();
        assert_eq!((a.title.as_str(), a.text.as_str(), a.go), ("Remove the AniList link?", "The entry stays on AniList.", "Remove"));
        // Cancel keeps the link.
        let (_, [cancel, go]) = st.tracking_alert_rects().unwrap();
        st.tracking_alert_tap(cancel.x + cancel.w * 0.5, cancel.y + cancel.h * 0.5, &db);
        assert!(store::get_link(db.conn(), m.id, ANILIST).unwrap().is_some());
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackDetail);
        // Remove drops it, sends nothing.
        st.tracking_panel_tap(dots.x + dots.w * 0.5, dots.y + dots.h * 0.5, &db);
        pick(&mut st, &db, "Remove");
        st.tracking_alert_tap(go.x + go.w * 0.5, go.y + go.h * 0.5, &db);
        assert!(store::get_link(db.conn(), m.id, ANILIST).unwrap().is_none());
        assert!(wishes(&db).is_empty());
        // The page has nothing left to show: the summary, with the Link row.
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet);
        assert_eq!(rows(&st), vec![("AniList".to_string(), String::new())]);
        assert_eq!(st.tracking_panel().unwrap().rows[0].end, TrackEnd::Button("Link"));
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

    /// A phone 360 dp wide and `h` dp high, in one look, with the sheet open on a linked title
    /// whose site scores 0 to 10.
    fn small_phone(look: Look, h: f32) -> (MangaDb, AppState) {
        let (db, mut st, _) = linked(0);
        db.set_setting("tracking_score_2", "Point10").unwrap();
        st.settings.look = look;
        st.width = 1080.0;
        st.height = h * 3.0;
        st.top_ins = 72.0;
        st.bot_ins = 48.0;
        st.tracking.sheet = None;
        // A window this short puts the page's buttons under its tabs: the sheet is opened directly.
        st.open_tracking_sheet(&db);
        (db, st)
    }

    /// Where the open list may stand: under the sheet's title bar and above the screen's end.
    fn inside_the_sheet(st: &AppState, what: &str) {
        let (b, l) = (st.choice_rect().unwrap(), st.tracking_sheet_layout().unwrap().1);
        assert!(b.y >= l.list.y - 0.5, "{what}: the list starts at {} above the sheet's rows at {}", b.y, l.list.y);
        assert!(b.y + b.h <= st.height - st.bot_ins + 0.5, "{what}: the list runs past the screen's end");
        assert!(b.x >= 0.0 && b.x + b.w <= st.width, "{what}: the list is inside the width");
        for (r, _, _) in st.choice_rows() {
            assert!(r.y >= l.list.y - 0.5 - b.h * 4.0, "{what}: sanity");
        }
    }

    #[test]
    fn a_long_list_from_the_sheet_stays_below_its_title_bar_and_scrolls() {
        for look in [Look::Modern, Look::Classic] {
            for h in [640.0, 780.0] {
                let (db, mut st) = small_phone(look, h);
                tap_text(&mut st, &db, "Score");
                let what = format!("{look:?} {h}");
                inside_the_sheet(&st, &what);
                assert!(st.choice_scroll_max() > 0.0 || h > 700.0, "{what}: eleven lines do not fit and scroll");
                let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
                assert_eq!(labels.len(), 11);
                // Every line can be brought inside the box and picked by touch.
                for i in 0..labels.len() {
                    bring(&mut st, i);
                    let (b, r) = (st.choice_rect().unwrap(), st.choice_rows()[i].0);
                    assert!(r.y >= b.y - 0.5 && r.y + r.h <= b.y + b.h + 0.5, "{what}: line {i} reachable");
                    inside_the_sheet(&st, &what);
                }
            }
        }
    }

    #[test]
    fn a_drag_that_ends_settles_the_sheet_on_whole_rows() {
        for look in [Look::Modern, Look::Classic] {
            let (db, mut st) = small_phone(look, 400.0);
            let l = st.tracking_sheet_layout().unwrap().1;
            assert!(st.tracking_max_scroll() > 0.0);
            // A short drag up, as a thumb does, and let go.
            let x = l.panel.x + l.panel.w * 0.5;
            let y = l.list.y + l.list.h * 0.5;
            st.on_touch(0, x, y, 300, &db);
            st.on_touch(1, x, y - 20.0, 316, &db);
            st.on_touch(1, x, y - 50.0, 332, &db);
            st.on_touch(2, x, y - 50.0, 700, &db);
            let at = st.tracking_scroll() / l.row_h;
            assert!((at - at.round()).abs() < 0.01, "{look:?}: the sheet rests {at} rows down, a row part under the title bar");
            // The end of the scroll is whole rows too.
            st.tracking_scroll_by(10_000.0);
            let end = st.tracking_scroll() / l.row_h;
            assert!((end - end.round()).abs() < 0.01, "{look:?}: the end is {end} rows down");
            assert!(st.tracking_row_rect(0).unwrap().y + l.row_h <= l.list.y + 0.5, "{look:?}: nothing shows half under the bar at the end");
        }
    }

    #[test]
    fn a_touch_on_a_scrolled_off_line_does_not_pick_it() {
        let (db, mut st) = small_phone(Look::Classic, 640.0);
        tap_text(&mut st, &db, "Score");
        assert!(st.choice_scroll_max() > 0.0);
        let first = st.choice_rows()[0].0;
        st.choice_scroll_by(st.choice_scroll_max());
        let b = st.choice_rect().unwrap();
        let (hidden, _) = (st.choice_rows()[0].0, first);
        assert!(hidden.y + hidden.h <= b.y + 0.5, "the first line is scrolled off the top");
        st.on_touch(0, hidden.x + 5.0, hidden.y + hidden.h * 0.5, 300, &db);
        st.on_touch(2, hidden.x + 5.0, hidden.y + hidden.h * 0.5, 330, &db);
        assert!(wishes(&db).is_empty(), "nothing picked from outside the box");
    }

    #[test]
    fn a_drag_inside_the_list_moves_the_list_and_not_the_sheet_behind_it() {
        let (db, mut st) = small_phone(Look::Modern, 640.0);
        tap_text(&mut st, &db, "Score");
        let (before, sheet_before) = (st.choice_rows()[0].0.y, st.tracking_scroll());
        let b = st.choice_rect().unwrap();
        let x = b.x + b.w * 0.5;
        st.on_touch(0, x, b.y + 100.0, 300, &db);
        st.on_touch(1, x, b.y + 160.0, 316, &db);
        st.on_touch(1, x, b.y + 260.0, 332, &db);
        st.on_touch(2, x, b.y + 260.0, 348, &db);
        assert!(st.choice_rows()[0].0.y > before, "a drag down brings the lines above into view");
        assert_eq!(st.tracking_scroll(), sheet_before);
        assert!(st.choice_menu.is_some(), "a drag is no tap: the list stays open");
        assert!(wishes(&db).is_empty());
    }

    #[test]
    fn the_status_and_date_lists_stay_inside_the_sheet_too() {
        let (db, mut st, m) = linked(0);
        let ch = db.list_chapters(m.id).unwrap()[0].id;
        db.restore_history(ch, m.id, from_ymd(2025, 3, 12, 0) + 3_600_000).unwrap();
        for look in [Look::Modern, Look::Classic] {
            for row in ["Status", "Started", "Finished"] {
                st.settings.look = look;
                st.width = 1080.0;
                st.height = 640.0 * 3.0;
                st.top_ins = 72.0;
                st.bot_ins = 48.0;
                st.tracking.sheet = None;
                st.choice_menu = None;
                st.open_tracking_sheet(&db);
                tap_text(&mut st, &db, row);
                inside_the_sheet(&st, &format!("{look:?} {row}"));
                let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
                for i in 0..labels.len() {
                    bring(&mut st, i);
                    let (b, r) = (st.choice_rect().unwrap(), st.choice_rows()[i].0);
                    assert!(r.y >= b.y - 0.5 && r.y + r.h <= b.y + b.h + 0.5, "{look:?} {row}: line {i} reachable");
                }
            }
        }
    }

    // Stage three: the four sites in the sheet.

    fn linked_to(kind: i32, tracker: i32, l: TrackLink) -> (MangaDb, AppState, MangaItem) {
        let (db, mut st, m) = page(kind, false, true);
        st.tracking.usable = vec![tracker];
        sign_in(&mut st, tracker);
        store::save_link(db.conn(), m.id, &TrackLink { tracker_id: tracker, ..l }).unwrap();
        open(&mut st, &db);
        (db, st, m)
    }

    fn row_names(st: &AppState) -> Vec<String> {
        rows(st).into_iter().map(|r| r.0).collect()
    }

    #[test]
    fn a_mangaupdates_link_with_status_zero_shows_its_reading_list() {
        let (db, mut st, m) = linked_to(0, MANGAUPDATES, TrackLink { status: 0, ..link(MANGAUPDATES) });
        assert_eq!(value(&st, "Status"), "Reading");
        store::save_link(db.conn(), m.id, &TrackLink { status: 1, ..link(MANGAUPDATES) }).unwrap();
        st.rebuild_tracking_sheet(&db);
        assert_eq!(value(&st, "Status"), "Wish list");
        store::save_link(db.conn(), m.id, &TrackLink { status: 3, ..link(MANGAUPDATES) }).unwrap();
        st.rebuild_tracking_sheet(&db);
        assert_eq!(value(&st, "Status"), "Unfinished");
        let n = row_names(&st);
        assert!(!n.iter().any(|n| n == "Started" || n == "Finished" || n == "Private"), "{n:?}");
    }

    #[test]
    fn shikimori_blocks_have_no_dates_or_private() {
        let (_db, st, _) = linked_to(0, SHIKIMORI, link(SHIKIMORI));
        let n = row_names(&st);
        for want in ["Status", "Chapters", "Score"] {
            assert!(n.contains(&want.to_string()), "{want} in {n:?}");
        }
        assert!(!n.iter().any(|n| n == "Started" || n == "Finished" || n == "Private"), "{n:?}");
    }

    #[test]
    fn bangumi_blocks_have_private_but_no_dates() {
        let (_db, st, _) = linked_to(0, BANGUMI, link(BANGUMI));
        let n = row_names(&st);
        assert!(n.contains(&"Private".to_string()), "{n:?}");
        assert!(!n.iter().any(|n| n == "Started" || n == "Finished"), "{n:?}");
    }

    #[test]
    fn kitsu_blocks_keep_every_field() {
        let (_db, st, _) = linked_to(0, KITSU, link(KITSU));
        let n = row_names(&st);
        for want in ["Status", "Chapters", "Score", "Started", "Finished", "Private"] {
            assert!(n.contains(&want.to_string()), "{want} in {n:?}");
        }
    }

    #[test]
    fn the_mangaupdates_score_is_typed() {
        let (db, mut st, _) = linked_to(0, MANGAUPDATES, TrackLink { score: 0.0, ..link(MANGAUPDATES) });
        tap_text(&mut st, &db, "Score");
        let c = st.take_cmds();
        assert!(c.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_SCORE, title, .. } if title == "Score from 1.0 to 10.0")), "{c:?}");
        st.on_prompt_result(PROMPT_TRACK_SCORE, "7.5".into(), &db);
        assert_eq!((wishes(&db)[0].field, wishes(&db)[0].value), (Field::Score, 7.5));
        assert_eq!(value(&st, "Score"), "7.5");
        tap_text(&mut st, &db, "Score");
        st.on_prompt_result(PROMPT_TRACK_SCORE, "0".into(), &db);
        assert_eq!(wishes(&db).last().unwrap().value, 0.0, "0 clears the score");
        let before = wishes(&db).len();
        tap_text(&mut st, &db, "Score");
        st.on_prompt_result(PROMPT_TRACK_SCORE, "0.5".into(), &db);
        assert_eq!(st.active_toast().as_deref(), Some("Type a score from 1.0 to 10.0"));
        assert_eq!(wishes(&db).len(), before);
        st.on_prompt_result(PROMPT_TRACK_SCORE, "10.5".into(), &db);
        assert_eq!(wishes(&db).len(), before);
        st.on_prompt_result(PROMPT_TRACK_SCORE, "10".into(), &db);
        assert_eq!(wishes(&db).last().unwrap().value, 10.0);
    }

    #[test]
    fn kitsu_scores_are_picked_in_the_accounts_system() {
        let (db, mut st, _) = linked_to(0, KITSU, link(KITSU));
        db.set_setting("tracking_score_3", "KitsuSimple").unwrap();
        tap_text(&mut st, &db, "Score");
        let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert_eq!(labels, vec!["No score", "Awful", "Meh", "Good", "Great"]);
        pick(&mut st, &db, "Good");
        assert_eq!(wishes(&db)[0].value, 14.0, "Kitsu keeps its own 2 to 20 steps");
        db.set_setting("tracking_score_3", "KitsuRegular").unwrap();
        st.choice_menu = None;
        tap_text(&mut st, &db, "Score");
        assert_eq!(st.choice_options(st.choice_menu.unwrap().0).0.len(), 11);
    }

    #[test]
    fn kitsu_and_shikimori_list_anime_but_mangaupdates_does_not() {
        let (db, mut st, _) = page(1, false, true);
        for t in [ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI] {
            sign_in(&mut st, t);
        }
        open(&mut st, &db);
        let heads: Vec<String> = st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()).collect();
        assert_eq!(heads, vec!["AniList", "MyAnimeList", "Kitsu", "Shikimori", "Bangumi"]);
    }

    // ---- self-hosted blocks ----

    fn komga_page() -> (MangaDb, AppState, MangaItem) {
        let (db, mut st, m) = page(0, false, false);
        st.sources = vec![SourceInfo { id: 5, name: "Komga".into(), lang: "all".into(), pkg_name: "eu.kanade.tachiyomi.extension.all.komga".into(), base_url: "http://k.test".into(), ..Default::default() }];
        (db, st, m)
    }

    #[test]
    fn a_title_from_another_source_gets_no_self_hosted_block() {
        use holo_track::trackers::KOMGA;
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        sign_in(&mut st, KOMGA);
        store::save_link(db.conn(), m.id, &TrackLink { tracker_id: KOMGA, title: "Berserk".into(), ..Default::default() }).unwrap();
        open(&mut st, &db);
        let heads: Vec<String> = st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()).collect();
        assert_eq!(heads, vec!["AniList"], "source 5 is an ordinary source: no Komga row");
    }

    #[test]
    fn the_self_hosted_block_shows_status_and_chapters_only() {
        use holo_track::trackers::KOMGA;
        let (db, mut st, m) = komga_page();
        sign_in(&mut st, KOMGA);
        store::save_link(db.conn(), m.id, &TrackLink { tracker_id: KOMGA, remote_id: 0, title: "Berserk".into(), last_chapter_read: 0.0, total_chapters: 5, status: 1, tracking_url: "http://k.test/api/v1/series/1".into(), ..Default::default() }).unwrap();
        open(&mut st, &db);
        assert_eq!(rows(&st), vec![("Berserk".to_string(), String::new()), ("Status".to_string(), "Unread".to_string()), ("Chapters".to_string(), "0 / 5".to_string())]);
        // Status is read only: a tap changes nothing and opens nothing.
        let i = st.tracking_panel().unwrap().rows.iter().position(|r| r.name == "Status").unwrap();
        let r = st.tracking_row_rect(i).unwrap();
        st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, &db);
        assert!(st.choice_menu.is_none());
        assert!(st.take_cmds().iter().all(|c| !matches!(c, AppCmd::Tracking(_) | AppCmd::ShowTextPrompt { .. })));
        // Chapters can be typed.
        let i = st.tracking_panel().unwrap().rows.iter().position(|r| r.name == "Chapters").unwrap();
        let r = st.tracking_row_rect(i).unwrap();
        st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, &db);
        assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_PROGRESS, .. })));
    }

    #[test]
    fn the_link_row_runs_a_match_and_the_menu_holds_remove_only() {
        use holo_track::trackers::KOMGA;
        let (db, mut st, m) = komga_page();
        sign_in(&mut st, KOMGA);
        open(&mut st, &db);
        assert_eq!(rows(&st), vec![("Komga".to_string(), String::new())]);
        assert_eq!(st.tracking_panel().unwrap().rows[0].end, TrackEnd::Button("Link"));
        st.cmds.clear();
        let i = 0;
        let r = st.tracking_row_rect(i).unwrap();
        st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, &db);
        let cmds = st.take_cmds();
        assert!(cmds.iter().any(|c| matches!(c, AppCmd::Tracking(Job::MatchExtension { manga_id, tracker: KOMGA }) if *manga_id == m.id)), "{cmds:?}");
        assert!(st.tracking.search.is_none(), "no search box for a server");
        // Linked: the three dots hold Remove alone, in red.
        store::save_link(db.conn(), m.id, &TrackLink { tracker_id: KOMGA, title: "Berserk".into(), status: 2, tracking_url: "http://k.test/api/v1/series/1".into(), ..Default::default() }).unwrap();
        st.rebuild_tracking_sheet(&db);
        let c = Choice::TrackingBlock(KOMGA);
        assert_eq!(st.choice_options(c).0, vec!["Remove".to_string()]);
        assert!(st.choice_danger(c, 0));
        st.apply_choice(c, 0, &db);
        assert_eq!(st.tracking_alert().unwrap().title, "Remove the Komga link?");
    }
}

// ---- Two pages: the summary list and one site's page ----

mod pages {
    use super::sheet::{link, open, page, rows, sign_in};
    use super::*;
    use crate::model::TrackLink;
    use holo_track::store::{self, Field, Wish};
    use holo_track::trackers::{BANGUMI, KITSU, KOMGA, MANGAUPDATES, MYANIMELIST, SHIKIMORI};
    use holo_track::Found;

    fn names(st: &AppState) -> Vec<String> {
        st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()).collect()
    }

    fn subs(st: &AppState) -> Vec<String> {
        st.tracking_panel().unwrap().rows.iter().map(|r| r.sub.clone()).collect()
    }

    fn tap(st: &mut AppState, db: &MangaDb, i: usize) {
        let r = st.tracking_row_rect(i).unwrap();
        assert!(st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, db));
    }

    fn tap_named(st: &mut AppState, db: &MangaDb, name: &str) {
        let i = st.tracking_panel().unwrap().rows.iter().position(|r| r.name == name).unwrap_or_else(|| panic!("row {name} in {:?}", names(st)));
        tap(st, db, i);
    }

    fn wishes(db: &MangaDb) -> Vec<Wish> {
        store::queue_items(db.conn()).unwrap().into_iter().map(|i| i.wish).collect()
    }

    fn back_control(st: &AppState) -> Rect {
        st.tracking_sheet_layout().unwrap().1.bar.expect("a header with a round control").close
    }

    fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
        assert!(st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, db));
    }

    /// Two sites signed in (AniList linked, MyAnimeList not) on a manga: the summary list.
    fn two() -> (MangaDb, AppState, MangaItem) {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, MYANIMELIST);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &TrackLink { score: 85.0, ..link(ANILIST) }).unwrap();
        db.set_setting("tracking_score_2", "Point10Decimal").unwrap();
        open(&mut st, &db);
        (db, st, m)
    }

    #[test]
    fn the_summary_has_one_row_for_each_signed_in_site_in_the_settings_order() {
        let (db, mut st, _) = page(0, false, false);
        for t in [BANGUMI, MYANIMELIST, KITSU, ANILIST, SHIKIMORI, MANGAUPDATES] {
            sign_in(&mut st, t);
        }
        open(&mut st, &db);
        let p = st.tracking_panel().unwrap();
        assert_eq!((p.kind, p.title.as_str(), p.back), (ModalKind::TrackSheet, "Tracking", false));
        assert_eq!(names(&st), vec!["AniList", "MyAnimeList", "Kitsu", "MangaUpdates", "Shikimori", "Bangumi"]);
        assert!(p.rows.iter().all(|r| !r.heading && !r.sentence && r.sub.is_empty()), "unlinked rows say only the name");
    }

    #[test]
    fn a_linked_row_says_its_state_in_one_line_with_a_chevron() {
        let (db, st, _) = two();
        let p = st.tracking_panel().unwrap();
        assert_eq!(names(&st), vec!["AniList", "MyAnimeList"]);
        assert_eq!(p.rows[0].sub, "Reading \u{b7} 42 / 120 \u{b7} \u{2605} 8.5");
        assert_eq!((p.rows[0].end, p.rows[0].act), (TrackEnd::Chevron, Some(TrackingAct::Open(ANILIST))));
        let _ = db;
    }

    #[test]
    fn the_line_leaves_out_what_is_not_set_and_uses_the_sites_own_score_form() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, MYANIMELIST);
        sign_in(&mut st, KITSU);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &TrackLink { total_chapters: 0, score: 0.0, last_chapter_read: 8.0, ..link(MYANIMELIST) }).unwrap();
        store::save_link(db.conn(), m.id, &TrackLink { score: 6.0, ..link(KITSU) }).unwrap();
        store::save_link(db.conn(), m.id, &TrackLink { status: 0, score: 0.0, ..link(ANILIST) }).unwrap();
        db.set_setting("tracking_score_3", "KitsuRegular").unwrap();
        open(&mut st, &db);
        assert_eq!(names(&st), vec!["AniList", "MyAnimeList", "Kitsu"]);
        let s = subs(&st);
        assert_eq!(s[0], "42 / 120", "no status set, no score: the count alone");
        assert_eq!(s[1], "Reading \u{b7} 8 / ?", "no total, no score");
        assert_eq!(s[2], "Reading \u{b7} 42 / 120 \u{b7} \u{2605} 1.5", "a score already carrying its star keeps one, in front");
    }

    #[test]
    fn an_unlinked_row_has_one_flat_link_button_that_opens_the_search() {
        let (db, mut st, _) = two();
        let row = st.tracking_panel().unwrap().rows[1].clone();
        assert_eq!((row.name.as_str(), row.sub.as_str(), row.end, row.act), ("MyAnimeList", "", TrackEnd::Button("Link"), Some(TrackingAct::Edit(Edit::Link(MYANIMELIST)))));
        tap(&mut st, &db, 1);
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSearch);
        assert_eq!(st.tracking.search.as_ref().map(|s| s.tracker), Some(MYANIMELIST));
    }

    #[test]
    fn a_waiting_update_shows_as_the_short_state_word() {
        let (db, mut st, _) = two();
        assert!(!subs(&st)[0].contains("Waiting"));
        tap_named(&mut st, &db, "AniList");
        tap_named(&mut st, &db, "Private");
        assert_eq!(wishes(&db).len(), 1);
        assert!(st.tracking_panel_back(&db));
        assert_eq!(subs(&st)[0], "Reading \u{b7} 42 / 120 \u{b7} \u{2605} 8.5 \u{b7} Waiting");
        assert!(!subs(&st)[1].contains("Waiting"), "only the site with something waiting");
    }

    #[test]
    fn a_site_that_needs_signing_in_again_says_so_and_a_tap_signs_in() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, MYANIMELIST);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        st.tracking.accounts.iter_mut().find(|a| a.tracker == ANILIST).unwrap().expired = true;
        open(&mut st, &db);
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet);
        assert_eq!(subs(&st)[0], "Sign in again");
        assert_eq!(st.tracking_panel().unwrap().rows[0].act, Some(TrackingAct::SignIn(ANILIST)));
        st.cmds.clear();
        tap(&mut st, &db, 0);
        assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::SignIn { tracker: ANILIST }))));
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSignIn, "the sign-in panel stands over the sheet");
        // Done: the sheet is there again, and the word is gone.
        st.on_tracking_event(Event::SignedIn { tracker: ANILIST, name: "Holo Tester".into(), score: holo_track::ScoreFormat::Point100 }, &db);
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet);
        assert!(subs(&st)[0].starts_with("Reading"), "{:?}", subs(&st));
    }

    #[test]
    fn one_site_linked_opens_on_its_page_and_back_closes_the_sheet() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackDetail);
        st.handle_back(&db);
        assert!(st.modal_shape().is_none(), "no summary behind it: back closes the sheet");
        open(&mut st, &db);
        let c = back_control(&st);
        tap_rect(&mut st, &db, c);
        assert!(st.modal_shape().is_none(), "the back control closes it too");
        assert_eq!(st.screen, Screen::MangaDetail);
    }

    #[test]
    fn one_site_linked_but_signed_out_of_shows_the_summary_first() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        sign_in(&mut st, MYANIMELIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet, "two apply");
        // An anime: MangaUpdates does not list it, so one applies.
        let (db, mut st, m) = page(1, false, false);
        sign_in(&mut st, ANILIST);
        sign_in(&mut st, MANGAUPDATES);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackDetail, "one applies and it is linked");
    }

    #[test]
    fn a_tap_on_a_linked_row_opens_its_page_and_back_returns_to_the_summary() {
        let (db, mut st, _) = two();
        tap_named(&mut st, &db, "AniList");
        let p = st.tracking_panel().unwrap();
        assert_eq!((p.kind, p.title.as_str(), p.back), (ModalKind::TrackDetail, "AniList", true));
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackDetail);
        assert_eq!(p.rows[0].name, "Sousou no Frieren");
        let n = names(&st);
        for want in ["Status", "Chapters", "Score", "Started", "Finished", "Private"] {
            assert!(n.contains(&want.to_string()), "{want} in {n:?}");
        }
        assert!(!n.contains(&"MyAnimeList".to_string()), "only this site's rows");
        // The phone's Back goes up one level.
        st.handle_back(&db);
        assert_eq!(st.tracking_panel().unwrap().title, "Tracking");
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet);
        // The page's back control does the same.
        tap_named(&mut st, &db, "AniList");
        let c = back_control(&st);
        tap_rect(&mut st, &db, c);
        assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet);
        // On the summary Back closes the sheet.
        st.handle_back(&db);
        assert!(st.modal_shape().is_none());
        assert_eq!(st.screen, Screen::MangaDetail);
    }

    #[test]
    fn a_touch_outside_a_page_closes_the_whole_sheet() {
        let (db, mut st, _) = two();
        tap_named(&mut st, &db, "AniList");
        assert!(st.tracking_panel_tap(5.0, 5.0, &db));
        assert!(st.modal_shape().is_none());
    }

    #[test]
    fn back_to_the_summary_keeps_its_place() {
        let (db, mut st, m) = page(0, false, false);
        st.density = 3.0;
        st.height = 1300.0;
        for t in [ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI] {
            sign_in(&mut st, t);
        }
        store::save_link(db.conn(), m.id, &link(SHIKIMORI)).unwrap();
        open(&mut st, &db);
        assert!(st.tracking_max_scroll() > 0.0, "six rows do not fit this height");
        st.tracking_scroll_by(10_000.0);
        let at = st.tracking_scroll();
        let i = names(&st).iter().position(|n| n == "Shikimori").unwrap();
        tap(&mut st, &db, i);
        assert_eq!(st.tracking_panel().unwrap().title, "Shikimori");
        assert_eq!(st.tracking_scroll(), 0.0, "a page starts at its top");
        st.handle_back(&db);
        assert_eq!(st.tracking_scroll(), at, "same place, same scroll");
    }

    #[test]
    fn the_three_dots_on_a_page_hold_what_the_block_menu_held() {
        let (db, mut st, _) = two();
        assert!(st.tracking_dots_rect().is_none(), "the summary has no three dots");
        tap_named(&mut st, &db, "AniList");
        let dots = st.tracking_dots_rect().unwrap();
        let bar = st.tracking_sheet_layout().unwrap().1.bar.unwrap();
        assert!(dots.x > bar.title_x + bar.title_w - 0.5 && dots.x + dots.w <= st.tracking_sheet_layout().unwrap().1.panel.x + st.tracking_sheet_layout().unwrap().1.panel.w);
        tap_rect(&mut st, &db, dots);
        assert_eq!(st.choice_options(st.choice_menu.unwrap().0).0, vec!["Open on the site", "Remove"]);
    }

    #[test]
    fn a_page_has_the_fields_its_site_keeps() {
        for (t, want, not) in [
            (ANILIST, vec!["Status", "Chapters", "Score", "Started", "Finished", "Private"], vec![]),
            (MYANIMELIST, vec!["Status", "Chapters", "Score", "Started", "Finished"], vec!["Private"]),
            (MANGAUPDATES, vec!["Status", "Chapters", "Score"], vec!["Started", "Finished", "Private"]),
            (SHIKIMORI, vec!["Status", "Chapters", "Score"], vec!["Started", "Finished", "Private"]),
            (KITSU, vec!["Status", "Chapters", "Score", "Started", "Finished", "Private"], vec![]),
            (BANGUMI, vec!["Status", "Chapters", "Score", "Private"], vec!["Started", "Finished"]),
        ] {
            let (db, mut st, m) = page(0, false, false);
            sign_in(&mut st, t);
            sign_in(&mut st, if t == ANILIST { MYANIMELIST } else { ANILIST });
            store::save_link(db.conn(), m.id, &link(t)).unwrap();
            open(&mut st, &db);
            tap_named(&mut st, &db, holo_track::tracker(t).unwrap().name);
            let n = names(&st);
            for w in &want {
                assert!(n.contains(&w.to_string()), "{t}: {w} in {n:?}");
            }
            for w in &not {
                assert!(!n.contains(&w.to_string()), "{t}: no {w} in {n:?}");
            }
        }
    }

    #[test]
    fn an_anime_page_says_episodes_and_the_summary_leaves_out_manga_only_sites() {
        let (db, mut st, m) = page(1, false, false);
        for t in [ANILIST, MYANIMELIST, MANGAUPDATES] {
            sign_in(&mut st, t);
        }
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        assert_eq!(names(&st), vec!["AniList", "MyAnimeList"]);
        assert!(subs(&st)[0].starts_with("Watching"), "{:?}", subs(&st));
        tap_named(&mut st, &db, "AniList");
        assert!(names(&st).contains(&"Episodes".to_string()));
    }

    #[test]
    fn a_self_hosted_site_has_its_row_only_for_a_title_from_its_extension() {
        let (db, mut st, m) = page(0, false, false);
        sign_in(&mut st, ANILIST);
        sign_in(&mut st, KOMGA);
        open(&mut st, &db);
        assert_eq!(names(&st), vec!["AniList"], "source 5 is not Komga's");
        st.tracking.sheet = None;
        st.sources = vec![SourceInfo { id: 5, name: "Komga".into(), lang: "all".into(), pkg_name: "eu.kanade.tachiyomi.extension.all.komga".into(), base_url: "http://k.test".into(), ..Default::default() }];
        store::save_link(db.conn(), m.id, &TrackLink { tracker_id: KOMGA, title: "Berserk".into(), last_chapter_read: 4.0, total_chapters: 6, status: 2, ..Default::default() }).unwrap();
        st.open_tracking_sheet(&db);
        assert_eq!(names(&st), vec!["AniList", "Komga"]);
        assert_eq!(subs(&st)[1], "Reading \u{b7} 4 / 6");
        tap_named(&mut st, &db, "Komga");
        assert_eq!(names(&st), vec!["Berserk", "Status", "Chapters"]);
    }

    #[test]
    fn every_edit_from_a_page_in_a_longer_sheet_queues_the_same_wish() {
        let (db, mut st, _) = two();
        tap_named(&mut st, &db, "AniList");
        tap_named(&mut st, &db, "Chapters");
        st.on_prompt_result(PROMPT_TRACK_PROGRESS, "30".into(), &db);
        tap_named(&mut st, &db, "Private");
        let w = wishes(&db);
        assert_eq!((w[0].field, w[0].value, w[0].by_hand, w[0].tracker), (Field::Progress, 30.0, true, ANILIST));
        assert_eq!((w[1].field, w[1].value, w[1].by_hand), (Field::Private, 1.0, true));
        let r = rows(&st);
        assert!(r.contains(&("Chapters".to_string(), "30 / 120".to_string())), "the wanted value at once: {r:?}");
        assert_eq!(st.tracking_panel().unwrap().title, "AniList", "an edit keeps the page open");
    }

    #[test]
    fn linking_from_the_summary_lands_on_the_new_page() {
        let (db, mut st, m) = two();
        tap(&mut st, &db, 1);
        let found = Found { remote_id: 77, title: "Frieren".into(), total: 10, ..Default::default() };
        st.on_tracking_looked(m.id, MYANIMELIST, found, None, &db);
        assert!(st.tracking.search.is_none());
        let p = st.tracking_panel().unwrap();
        assert_eq!((p.kind, p.title.as_str()), (ModalKind::TrackDetail, "MyAnimeList"));
        st.handle_back(&db);
        assert_eq!(st.tracking_panel().unwrap().title, "Tracking");
    }

    #[test]
    fn a_page_has_a_header_with_controls_on_a_wide_window_too() {
        let (db, mut st, m) = page(0, false, true);
        sign_in(&mut st, ANILIST);
        sign_in(&mut st, MYANIMELIST);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        open(&mut st, &db);
        let (_, l) = st.tracking_sheet_layout().unwrap();
        assert!(l.bar.is_none() && l.hung && l.dots.is_none(), "the summary is a plain panel");
        tap_named(&mut st, &db, "AniList");
        let (_, l) = st.tracking_sheet_layout().unwrap();
        assert!(l.hung && l.bar.is_some() && l.dots.is_some(), "a page has a back control and the three dots");
        assert!(l.panel.x >= 0.0 && l.panel.x + l.panel.w <= st.width && l.panel.y >= 0.0 && l.panel.y + l.panel.h <= st.height);
        let c = back_control(&st);
        tap_rect(&mut st, &db, c);
        assert_eq!(st.tracking_panel().unwrap().title, "Tracking");
    }

    #[test]
    fn nothing_about_the_pages_shows_while_signed_out() {
        let (db, mut st, m) = page(0, false, false);
        store::save_link(db.conn(), m.id, &link(ANILIST)).unwrap();
        st.open_tracking_sheet(&db);
        assert!(st.tracking.sheet.is_none() && st.modal_shape().is_none());
    }
}

// ---- Stage five: Hikka, MangaBaka and Comick ----

mod stage_five {
    use super::sheet::{link, open, page, rows, sign_in};
    use super::*;
    use crate::model::TrackLink;
    use holo_track::store;
    use holo_track::trackers::{COMICK, HIKKA, MANGABAKA};
    use holo_track::ScoreFormat;

    fn tap_named(st: &mut AppState, db: &MangaDb, name: &str) {
        let i = st.tracking_panel().unwrap().rows.iter().position(|r| r.name == name).unwrap_or_else(|| panic!("row {name}"));
        let r = st.tracking_row_rect(i).unwrap();
        assert!(st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, db));
    }

    /// One site signed in and linked on a manga: its page is open.
    fn on_page(t: i32, kind: i32) -> (MangaDb, AppState, MangaItem) {
        let (db, mut st, m) = page(kind, false, true);
        sign_in(&mut st, t);
        store::save_link(db.conn(), m.id, &TrackLink { remote_id: 7, ..link(t) }).unwrap();
        open(&mut st, &db);
        (db, st, m)
    }

    fn names(st: &AppState) -> Vec<String> {
        st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()).collect()
    }

    #[test]
    fn mangabaka_offers_considering() {
        let (db, mut st, _) = on_page(MANGABAKA, 0);
        tap_named(&mut st, &db, "Status");
        let (words, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert_eq!(words.len(), 7, "{words:?}");
        assert_eq!(words.last().map(String::as_str), Some("Considering"));
        let (db, mut st, _) = on_page(HIKKA, 0);
        tap_named(&mut st, &db, "Status");
        let (words, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert!(!words.iter().any(|w| w == "Considering"), "{words:?}");
        let _ = db;
    }

    #[test]
    fn hikka_blocks_have_dates_but_no_private() {
        let (_db, st, _) = on_page(HIKKA, 0);
        let n = names(&st);
        for want in ["Status", "Chapters", "Score", "Started", "Finished"] {
            assert!(n.iter().any(|x| x == want), "{want} in {n:?}");
        }
        assert!(!n.iter().any(|x| x == "Private"), "{n:?}");
    }

    #[test]
    fn mangabaka_blocks_have_dates_and_private() {
        let (_db, st, _) = on_page(MANGABAKA, 0);
        let n = names(&st);
        for want in ["Status", "Chapters", "Score", "Started", "Finished", "Private"] {
            assert!(n.iter().any(|x| x == want), "{want} in {n:?}");
        }
    }

    #[test]
    fn comick_blocks_have_neither_dates_nor_private() {
        let (_db, st, _) = on_page(COMICK, 0);
        let n = names(&st);
        for want in ["Status", "Chapters", "Score"] {
            assert!(n.iter().any(|x| x == want), "{want} in {n:?}");
        }
        for not in ["Started", "Finished", "Private"] {
            assert!(!n.iter().any(|x| x == not), "{not} in {n:?}");
        }
    }

    #[test]
    fn stepped_scores_are_picked() {
        let (db, mut st, _) = on_page(MANGABAKA, 0);
        db.set_setting("tracking_score_11", "Step25").unwrap();
        tap_named(&mut st, &db, "Score");
        let (words, _) = st.choice_options(st.choice_menu.expect("a list, not a box").0);
        assert_eq!(words, ["0", "25", "50", "75", "100"]);
        st.choice_menu = None;
        db.set_setting("tracking_score_11", "Step20").unwrap();
        tap_named(&mut st, &db, "Score");
        let (words, _) = st.choice_options(st.choice_menu.unwrap().0);
        assert_eq!(words, ["0", "20", "40", "60", "80", "100"]);
    }

    #[test]
    fn mangabaka_with_one_point_steps_types_the_score() {
        let (db, mut st, _) = on_page(MANGABAKA, 0);
        tap_named(&mut st, &db, "Score");
        let c = st.take_cmds();
        assert!(c.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_SCORE, title, .. } if title == "Score from 0 to 100")), "{c:?}");
        assert!(st.choice_menu.is_none());
    }

    #[test]
    fn comick_and_hikka_score_from_a_list_of_whole_numbers() {
        for t in [COMICK, HIKKA] {
            let (db, mut st, _) = on_page(t, 0);
            tap_named(&mut st, &db, "Score");
            let (words, _) = st.choice_options(st.choice_menu.unwrap().0);
            assert_eq!(words.len(), 11, "{t}");
        }
    }

    #[test]
    fn a_star_leads_every_score_form_in_the_summary_and_on_the_page() {
        // Every form a tracker has, on every site, signed in and linked with a score set.
        let mut checked = 0;
        for t in holo_track::known().iter().copied().filter(|t| !holo_track::self_hosted(*t)) {
            for &f in ScoreFormat::ALL {
                let (db, mut st, m) = page(0, false, false);
                sign_in(&mut st, t);
                // A second site, not linked, keeps the sheet on its summary.
                sign_in(&mut st, if t == holo_track::trackers::ANILIST { COMICK } else { holo_track::trackers::ANILIST });
                store::save_link(db.conn(), m.id, &TrackLink { score: 60.0, ..link(t) }).unwrap();
                db.set_setting(&format!("tracking_score_{t}"), &format!("{f:?}")).unwrap();
                open(&mut st, &db);
                let name = holo_track::tracker(t).unwrap().name;
                let sub = st.tracking_panel().unwrap().rows.iter().find(|r| r.name == name).unwrap().sub.clone();
                let score = sub.split(" \u{b7} ").nth(2).unwrap_or("");
                if f == ScoreFormat::NoScore {
                    assert_eq!(score, "", "{t}/{f:?}: {sub}");
                    continue;
                }
                assert!(score.starts_with("\u{2605} "), "{t}/{f:?}: {sub:?}");
                assert!(!sub.ends_with('\u{2605}'), "{t}/{f:?}: {sub:?}");
                tap_named(&mut st, &db, name);
                let page_score = rows(&st).into_iter().find(|(n, _)| n == "Score").map(|(_, v)| v).unwrap();
                assert!(!page_score.ends_with('\u{2605}'), "{t}/{f:?}: {page_score:?}");
                checked += 1;
            }
        }
        assert!(checked > 100, "{checked}");
    }

    #[test]
    fn the_summary_lists_the_three_in_order_after_the_servers() {
        let (db, mut st, m) = page(0, false, false);
        for t in [COMICK, HIKKA, MANGABAKA, holo_track::trackers::ANILIST] {
            sign_in(&mut st, t);
        }
        store::save_link(db.conn(), m.id, &link(HIKKA)).unwrap();
        open(&mut st, &db);
        assert_eq!(names(&st), vec!["AniList", "Hikka", "MangaBaka", "Comick"]);
        let p = st.tracking_panel().unwrap();
        assert_eq!(p.rows[1].end, TrackEnd::Chevron);
        assert_eq!(p.rows[2].end, TrackEnd::Button("Link"));
    }

    #[test]
    fn stage_five_sites_leave_no_trace_while_signed_out() {
        let (db, mut st, m) = page(0, false, false);
        for t in [HIKKA, MANGABAKA, COMICK] {
            store::save_link(db.conn(), m.id, &link(t)).unwrap();
        }
        assert!(!st.tracking_button_shown());
        st.open_tracking_sheet(&db);
        assert!(st.tracking.sheet.is_none() && st.modal_shape().is_none());
    }
}
