//! The title page: three buttons under the cover (In library, Download, More), a pop-up list
//! for each of the last two, one "Filter & sort" button over a phone's chapter list, and a
//! Continue bar docked at the bottom of a phone that says which chapter it opens.

use super::*;

/// A phone title page for a manga in the library with eight chapters (Ch 8 newest, at the top).
fn title(desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.desktop = desktop;
    if desktop {
        st.density = 1.5;
        st.width = 1280.0 * 1.5;
        st.height = 820.0 * 1.5;
    } else {
        st.width = 1080.0;
        st.height = 2400.0;
    }
    st.settings.select_tip_seen = true;
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/m".into(),
            title: "Clover".into(),
            description: "A story.".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    let chs: Vec<ChapterItem> = (1..=8)
        .rev()
        .map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.cmds.clear();
    st.toast_msg.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

fn button(st: &AppState, which: TitleButton) -> Rect {
    st.title_action_buttons().into_iter().find(|(_, b)| *b == which).map(|(r, _)| r).unwrap()
}

fn press(st: &mut AppState, db: &MangaDb, which: TitleButton, now: u64) {
    let r = button(st, which);
    tap(st, db, r, now);
}

fn labels(st: &AppState) -> Vec<String> {
    st.title_menu_items().into_iter().map(|i| i.label).collect()
}

fn pick(st: &mut AppState, db: &MangaDb, label: &str, now: u64) {
    let r = st.title_menu_rows().into_iter().find(|(_, i)| i.label == label).map(|(r, _)| r).expect(label);
    tap(st, db, r, now);
}

#[test]
fn three_buttons_under_the_cover() {
    let (db, mut st) = title(false);
    let names: Vec<TitleButton> = st.title_action_buttons().into_iter().map(|(_, b)| b).collect();
    assert_eq!(names, [TitleButton::Library, TitleButton::Download, TitleButton::More]);
    press(&mut st, &db, TitleButton::Library, 1000);
    assert!(!st.detail_manga.as_ref().unwrap().in_library, "the heart still adds and removes");
}

#[test]
fn download_offers_five_choices_and_starts_with_the_first_unread() {
    let (db, mut st) = title(false);
    press(&mut st, &db, TitleButton::Download, 1000);
    assert_eq!(st.title_menu, Some(TitleMenu::Download));
    let names: Vec<String> = st.dl_choices().into_iter().map(|r| r.title).collect();
    assert_eq!(names, ["Next chapter", "Next 5 chapters", "All unread", "All chapters", "Pick chapters…"]);
    st.pick_dl_choice(DlChoice::NextFive, &db);
    assert_eq!(st.title_menu, None, "closes after picking");
    let urls: Vec<String> = st
        .cmds
        .iter()
        .filter_map(|c| if let AppCmd::DownloadChapter { chapter_url, .. } = c { Some(chapter_url.clone()) } else { None })
        .collect();
    assert_eq!(urls, ["/c1", "/c2", "/c3", "/c4", "/c5"]);
}

#[test]
fn more_holds_the_rarer_actions() {
    let (db, mut st) = title(false);
    press(&mut st, &db, TitleButton::More, 1000);
    assert_eq!(
        labels(&st),
        [
            "Mark all as read",
            "Open in browser",
            "Find on other sites",
            "Move to another source",
            "Move to the private library",
            "Copy title",
            "Select text to copy",
            "Remove from library"
        ]
    );
    pick(&mut st, &db, "Copy title", 2000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CopyToClipboard { text, .. } if text == "Clover")));
    press(&mut st, &db, TitleButton::More, 3000);
    pick(&mut st, &db, "Open in browser", 4000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenWebView { url, .. } if url == "https://s.example/m")));
    press(&mut st, &db, TitleButton::More, 5000);
    pick(&mut st, &db, "Move to another source", 6000);
    assert_eq!(st.screen, Screen::MigrateSearch);
}

#[test]
fn a_tap_outside_or_back_closes_the_list_and_does_nothing_else() {
    let (db, mut st) = title(false);
    press(&mut st, &db, TitleButton::More, 1000);
    let outside = Rect::new(0.0, st.height * 0.5, 6.0, 6.0);
    tap(&mut st, &db, outside, 2000);
    assert_eq!(st.title_menu, None);
    assert_eq!(st.screen, Screen::MangaDetail, "the chapter under the tap did not open");
    press(&mut st, &db, TitleButton::More, 3000);
    st.handle_back(&db);
    assert_eq!(st.title_menu, None);
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn a_phone_has_one_filter_and_sort_button_and_room_for_the_count() {
    let (db, mut st) = title(false);
    st.width = 1080.0; // 360 points
    let b = st.detail_filter_button().expect("one button on a phone");
    assert!(b.x > st.width * 0.5, "the count keeps the left half: {b:?}");
    tap(&mut st, &db, b, 1000);
    assert_eq!(st.title_menu, Some(TitleMenu::Filter));
    assert_eq!(labels(&st), ["Hide repeats", "Unread only", "Newest first", "Oldest first"]);
    let ticks: Vec<Option<bool>> = st.title_menu_items().into_iter().map(|i| i.tick).collect();
    assert_eq!(ticks[2], Some(true), "newest first is on");
    pick(&mut st, &db, "Unread only", 2000);
    assert!(st.detail_unread_only);
    let b = st.detail_filter_button().unwrap();
    tap(&mut st, &db, b, 3000);
    pick(&mut st, &db, "Oldest first", 4000);
    assert!(st.detail_chapters_asc);
}

#[test]
fn a_computer_keeps_the_three_chapter_buttons() {
    let (_db, st) = title(true);
    assert!(st.detail_filter_button().is_none());
}

#[test]
fn the_phone_start_bar_is_docked_and_names_the_chapter() {
    let (db, mut st) = title(false);
    let bar = st.detail_fab_rect().unwrap();
    assert_eq!((bar.x, bar.w), (0.0, st.width), "full width, so it never covers a row's buttons");
    assert!((bar.y + bar.h - (st.height - st.bot_ins)).abs() < 0.5);
    assert_eq!(st.detail_fab_label(), "Start reading · Ch 1");
    st.scroll_y = 600.0;
    assert_eq!(st.detail_fab_rect(), Some(bar), "stays the same while the list scrolls");
    let id = st.detail_chapters.iter().find(|c| c.name == "Ch 1").unwrap().id;
    let mid = st.detail_manga.as_ref().unwrap().id;
    db.update_chapter_progress(id, mid, 3, 20, false, 1, false).unwrap();
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    assert_eq!(st.detail_fab_label(), "Continue reading · Ch 1, page 4");
    // Drawn in two parts, so a long chapter name is shortened and the page stays.
    assert_eq!(st.detail_fab_label_parts(), ("Continue reading · Ch 1".to_string(), ", page 4".to_string()));
    tap(&mut st, &db, bar, 1000);
    assert_eq!(st.screen, Screen::Reader);
}

#[test]
fn a_group_name_that_is_really_code_is_not_shown() {
    assert_eq!(shown_scanlator("group.setName(\"temp\")"), "");
    assert_eq!(shown_scanlator("barakuda scans"), "barakuda scans");
    assert_eq!(shown_scanlator("Team (EN)"), "Team (EN)");
}
