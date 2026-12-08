//! Big-screen mode and the two-page tracking sheet, with the simulated controller only: the
//! highlight on each page, what A opens, how B steps back and where the highlight returns.

use super::big_samples::{big_sample, big_setup, BigKind};
use super::*;
use crate::model::TrackLink;
use holo_track::store;
use holo_track::trackers::{ANILIST, KITSU, MYANIMELIST};

const NOW: u64 = 5_000;
const SIZES: [(f32, f32); 3] = [(1280.0, 720.0), (1920.0, 1080.0), (1280.0, 800.0)];

fn press(st: &mut AppState, db: &MangaDb, b: PadButton) {
    assert!(st.big_press(b, NOW, db), "{b:?} was not used");
}

fn down(st: &mut AppState, db: &MangaDb, n: usize) {
    for _ in 0..n {
        press(st, db, PadButton::Pad(Dir::Down));
    }
}

fn link(tracker: i32) -> TrackLink {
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

/// The big title page of a library title with the given trackers signed in; the ones in
/// `linked` have a link to it. Opens the Y options list's Tracking row with the controller.
fn title_page(w: f32, h: f32, signed: &[i32], linked: &[i32]) -> (MangaDb, AppState) {
    let (db, mut st) = big_sample(BigKind::Title, big_setup(w, h)).unwrap();
    st.tracking.usable = signed.to_vec();
    st.tracking.accounts = signed.iter().map(|t| TrackerAccount { tracker: *t, name: "Holo Tester".into(), expired: false }).collect();
    let id = st.detail_manga.as_ref().unwrap().id;
    for t in linked {
        store::save_link(db.conn(), id, &link(*t)).unwrap();
    }
    (db, st)
}

fn open_sheet(st: &mut AppState, db: &MangaDb) {
    st.big_focus_target();
    press(st, db, PadButton::Y);
    let rows: Vec<String> = st.big.options.as_ref().unwrap().rows.iter().map(|r| r.0.clone()).collect();
    let at = rows.iter().position(|r| r.starts_with("Tracking")).unwrap_or_else(|| panic!("no Tracking row in {rows:?}"));
    st.big_focus_target();
    down(st, db, at);
    press(st, db, PadButton::A);
    assert!(st.big.options.is_none());
    assert!(st.tracking_panel().is_some(), "the sheet opened");
}

/// The window rect of row `i` of the open sheet.
fn row_rect(st: &AppState, i: usize) -> Rect {
    let r = st.tracking_row_rect(i).unwrap();
    Rect::new(r.x + st.frame_shift(), r.y, r.w, r.h)
}

fn lit(st: &mut AppState) -> Rect {
    st.big_focus_target().expect("something is lit").rect
}

fn inside(outer: Rect, r: Rect) -> bool {
    r.x >= outer.x - 1.0 && r.y >= outer.y - 1.0 && r.x + r.w <= outer.x + outer.w + 1.0 && r.y + r.h <= outer.y + outer.h + 1.0
}

#[test]
fn page_one_starts_on_the_first_tracker_row_and_a_opens_that_trackers_page() {
    for (w, h) in SIZES {
        let (db, mut st) = title_page(w, h, &[ANILIST, MYANIMELIST], &[ANILIST, MYANIMELIST]);
        open_sheet(&mut st, &db);
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::TrackSheet), "{w}x{h}");
        let first = row_rect(&st, 0);
        let l = lit(&mut st);
        assert!(inside(first, l) || inside(l, first), "{w}x{h}: the highlight {l:?} starts on the first row {first:?}");
        press(&mut st, &db, PadButton::A);
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::TrackDetail), "{w}x{h}: A opened the tracker's page");
        assert_eq!(st.tracking_panel().unwrap().title, "AniList", "{w}x{h}");
    }
}

#[test]
fn a_on_a_link_row_starts_linking() {
    for (w, h) in SIZES {
        let (db, mut st) = title_page(w, h, &[ANILIST, KITSU], &[ANILIST]);
        open_sheet(&mut st, &db);
        // The unlinked tracker's row is the second one.
        let names: Vec<String> = st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()).collect();
        let at = names.iter().position(|n| n == "Kitsu").unwrap_or_else(|| panic!("Kitsu in {names:?}"));
        st.take_cmds();
        let l = lit(&mut st);
        assert!(l.y < row_rect(&st, at).y, "{w}x{h}: starts above the Link row");
        down(&mut st, &db, at);
        let l = lit(&mut st);
        assert!(l.y + l.h > row_rect(&st, at).y, "{w}x{h}: the Link row is lit, got {l:?}");
        press(&mut st, &db, PadButton::A);
        let started = st.take_cmds().iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_SEARCH, .. })) || st.tracking.search.is_some();
        assert!(started, "{w}x{h}: A on Link started the search");
    }
}

#[test]
fn page_two_starts_on_the_first_field_edits_with_a_and_b_walks_back_to_the_title() {
    for (w, h) in SIZES {
        let (db, mut st) = title_page(w, h, &[ANILIST, MYANIMELIST], &[ANILIST, MYANIMELIST]);
        open_sheet(&mut st, &db);
        // Second tracker, so the highlight must come back to its row.
        down(&mut st, &db, 1);
        let on_page_one = lit(&mut st);
        press(&mut st, &db, PadButton::A);
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::TrackDetail));
        let rows = st.tracking_panel().unwrap().rows.clone();
        let first_field = rows.iter().position(|r| r.act.is_some() && !r.heading).expect("a field row");
        let l = lit(&mut st);
        let want = row_rect(&st, first_field);
        assert!(inside(want, l) || inside(l, want), "{w}x{h}: page 2 starts on the first field {want:?}, got {l:?}");
        // A on Status opens its list; B closes the list and stays on the page.
        press(&mut st, &db, PadButton::A);
        assert!(st.choice_menu.is_some(), "{w}x{h}: A on Status opened a list");
        press(&mut st, &db, PadButton::B);
        assert!(st.choice_menu.is_none());
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::TrackDetail));
        // B: page 2 to page 1, the highlight where it was; B again closes the sheet.
        press(&mut st, &db, PadButton::B);
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::TrackSheet), "{w}x{h}");
        let back = lit(&mut st);
        assert_eq!((back.x, back.y, back.w, back.h), (on_page_one.x, on_page_one.y, on_page_one.w, on_page_one.h), "{w}x{h}: the highlight returned to the second tracker's row");
        press(&mut st, &db, PadButton::B);
        assert!(st.modal_shape().is_none(), "{w}x{h}: the sheet closed");
        assert_eq!(st.screen, Screen::MangaDetail);
    }
}

#[test]
fn y_on_a_trackers_page_opens_its_three_dots_menu_and_b_closes_it() {
    for (w, h) in SIZES {
        let (db, mut st) = title_page(w, h, &[ANILIST], &[ANILIST]);
        open_sheet(&mut st, &db);
        // One tracker, linked: the sheet opens on its page.
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::TrackDetail), "{w}x{h}");
        assert!(st.big_hints().iter().any(|h| h.0 == PadButton::Y), "{w}x{h}: the strip offers Y");
        // Go down a few fields so the highlight is far from the dots.
        down(&mut st, &db, 3);
        press(&mut st, &db, PadButton::Y);
        let (labels, _) = st.choice_options(st.choice_menu.expect("Y opened the three-dots list").0);
        assert!(labels.iter().any(|l| l.starts_with("Open")), "{w}x{h}: {labels:?}");
        press(&mut st, &db, PadButton::B);
        assert!(st.choice_menu.is_none());
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::TrackDetail));
        // The dots can also be reached with the pad alone.
        let dots = st.tracking_dots_rect().unwrap();
        let reached = (0..40).any(|_| {
            let l = lit(&mut st);
            if l.x + l.w / 2.0 > dots.x && l.y < dots.y + dots.h && l.y + l.h > dots.y {
                return true;
            }
            st.big_press(PadButton::Pad(Dir::Up), NOW, &db);
            st.big_press(PadButton::Pad(Dir::Right), NOW, &db);
            false
        });
        assert!(reached, "{w}x{h}: the three dots can be lit");
        // B on the only page closes the sheet; the title page's highlight is where it was.
        press(&mut st, &db, PadButton::B);
        assert!(st.modal_shape().is_none());
        assert_eq!(st.screen, Screen::MangaDetail);
    }
}

#[test]
fn the_fields_open_their_pickers_the_typed_score_and_the_dates_by_pad() {
    let (db, mut st) = title_page(1280.0, 720.0, &[ANILIST], &[ANILIST]);
    db.set_setting("tracking_score_2", "Point100").unwrap();
    open_sheet(&mut st, &db);
    st.rebuild_tracking_sheet(&db);
    let names: Vec<String> = st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()).collect();
    let go_to = |st: &mut AppState, db: &MangaDb, name: &str| {
        let i = st.tracking_panel().unwrap().rows.iter().position(|r| r.name == name).unwrap_or_else(|| panic!("{name} in {names:?}"));
        for _ in 0..30 {
            let l = lit(st);
            let want = row_rect(st, i);
            if l.y < want.y + want.h - 1.0 && l.y + l.h > want.y + 1.0 {
                return;
            }
            let dir = if l.y < want.y { Dir::Down } else { Dir::Up };
            st.big_press(PadButton::Pad(dir), NOW, db);
        }
        panic!("could not light {name}");
    };
    // Status is a picker.
    go_to(&mut st, &db, "Status");
    press(&mut st, &db, PadButton::A);
    assert!(st.choice_menu.is_some(), "Status opened a list");
    press(&mut st, &db, PadButton::B);
    // Score is typed: a text question for the mode's keyboard path.
    go_to(&mut st, &db, "Score");
    st.take_cmds();
    press(&mut st, &db, PadButton::A);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_SCORE, .. })), "Score asks for a typed number");
    // Dates open a list; its typing line asks for a typed date.
    for name in ["Started", "Finished"] {
        go_to(&mut st, &db, name);
        st.take_cmds();
        press(&mut st, &db, PadButton::A);
        let (labels, _) = st.choice_options(st.choice_menu.expect("a list of ways to set the date").0);
        assert!(labels.iter().any(|l| l == "Today"), "{name}: {labels:?}");
        let at = labels.iter().position(|l| l.starts_with("Type")).expect("a typing line");
        for _ in 0..labels.len() {
            let want = st.choice_rows()[at].0;
            let l = lit(&mut st);
            if (l.y - want.y).abs() < 1.0 {
                break;
            }
            st.big_press(PadButton::Pad(if l.y < want.y { Dir::Down } else { Dir::Up }), NOW, &db);
        }
        press(&mut st, &db, PadButton::A);
        assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_DATE, .. })), "{name}: the typing line asks for a date; list was {labels:?}");
    }
}

#[test]
fn a_long_summary_scrolls_with_the_highlight() {
    let all: Vec<i32> = holo_track::trackers::known().to_vec();
    for (w, h) in SIZES {
        let (db, mut st) = title_page(w, h, &all, &all);
        open_sheet(&mut st, &db);
        // Several trackers apply, so the summary shows (no shortcut to one page).
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::TrackSheet), "{w}x{h}");
        let n = st.tracking_panel().unwrap().rows.len();
        assert!(n >= 6, "{w}x{h}: {n} rows");
        let list = st.tracking_sheet_layout().unwrap().1.list;
        let mut seen = vec![0usize];
        for k in 0..n {
            let l = lit(&mut st);
            assert!(l.y >= list.y - 1.0 && l.y + l.h <= list.y + list.h + 1.0, "{w}x{h}: row {k} lit inside the list: {l:?} in {list:?}");
            if k + 1 < n {
                press(&mut st, &db, PadButton::Pad(Dir::Down));
                let next = lit(&mut st);
                assert!(next.y > l.y - 1.0 || st.tracking_scroll() > 0.0, "{w}x{h}: down moved on at row {k}");
            }
            seen.push(k);
        }
        assert!(st.tracking_scroll() > 0.0 || n as f32 * st.tracking_sheet_layout().unwrap().1.row_h <= list.h + 1.0, "{w}x{h}: the rows scrolled");
        // And back up to the first row.
        for _ in 0..n {
            press(&mut st, &db, PadButton::Pad(Dir::Up));
        }
        assert_eq!(st.tracking_scroll(), 0.0, "{w}x{h}");
    }
}

#[test]
fn the_tracking_settings_page_with_every_site_scrolls_with_the_highlight() {
    use super::big_kept_samples::{kept_sample, kept_setup, KeptPage};
    for (w, h) in SIZES {
        let (db, mut st) = kept_sample(KeptPage::Section(SettingsSection::Tracking), kept_setup(w, h));
        let all: Vec<i32> = holo_track::trackers::known().to_vec();
        st.tracking.usable = all.clone();
        st.tracking.accounts = all.iter().take(3).map(|t| TrackerAccount { tracker: *t, name: "Holo Tester".into(), expired: false }).collect();
        st.fit_frame();
        st.estimate_page_room();
        assert!(st.tracking_rows().len() >= 12, "{w}x{h}: a row for every site");
        let (top, bottom) = st.kept_band();
        let mut ys = Vec::new();
        for _ in 0..60 {
            let l = lit(&mut st);
            assert!(l.y >= top - 1.0 && l.y + l.h <= bottom + 1.0, "{w}x{h}: the lit control {l:?} is inside the page band {top}..{bottom}");
            ys.push((l.y, st.scroll_y));
            if !st.big_press(PadButton::Pad(Dir::Down), NOW, &db) {
                break;
            }
        }
        assert!(st.max_scroll <= 0.0 || st.scroll_y > 0.0, "{w}x{h}: the page scrolled with the highlight");
    }
}
