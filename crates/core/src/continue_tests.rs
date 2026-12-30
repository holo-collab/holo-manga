//! The "Continue reading" row at the top of a wide Library: the last few series read, each
//! saying where it carries on, one click to carry on.

use super::*;

/// A computer-sized Library with three series (A, B, C), each with chapters 1-4.
fn library(desktop: bool) -> (MangaDb, AppState, Vec<MangaItem>) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(if desktop { 1.5 } else { 3.0 });
    st.desktop = desktop;
    if desktop {
        st.width = 1280.0 * 1.5;
        st.height = 820.0 * 1.5;
    } else {
        st.width = 1080.0;
        st.height = 2400.0;
    }
    let mut out = Vec::new();
    for t in ["A", "B", "C"] {
        let m = db
            .upsert_manga(&MangaItem { source_id: 5, url: format!("/{t}"), title: t.into(), in_library: true, ..Default::default() })
            .unwrap();
        let chs: Vec<ChapterItem> = (1..=4)
            .rev()
            .map(|n| ChapterItem { url: format!("/{t}/{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() })
            .collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        out.push(m);
    }
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    (db, st, out)
}

fn read(db: &MangaDb, m: &MangaItem, ch: &str, page: i32, done: bool, at: i64) {
    let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == ch).unwrap();
    db.update_chapter_progress(c.id, m.id, page, 20, done, at, true).unwrap();
}

fn titles(st: &AppState) -> Vec<(String, String)> {
    st.continue_items.iter().map(|c| (c.title.clone(), c.label.clone())).collect()
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

#[test]
fn the_last_series_read_come_first_with_where_they_carry_on() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    read(&db, &ms[1], "Ch 1", 19, true, 20);
    read(&db, &ms[2], "Ch 3", 0, false, 5);
    st.reload_library(&db);
    assert!(st.shows_continue_row());
    assert_eq!(titles(&st), [("B".into(), "Next: Ch 2".into())], "one card: the newest");
    assert_eq!(st.continue_items[0].line, "B · Next: Ch 2");
}

#[test]
fn a_series_read_to_the_end_is_left_out() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 4", 19, true, 10);
    read(&db, &ms[1], "Ch 1", 3, false, 5);
    st.reload_library(&db);
    assert_eq!(titles(&st), [("B".into(), "Ch 1 · page 4".into())]);
}

#[test]
fn a_click_carries_on_where_it_says() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[1], "Ch 1", 19, true, 20);
    st.reload_library(&db);
    let card = st.continue_cards()[0];
    tap(&mut st, &db, card, 1000);
    assert_eq!(st.screen, Screen::Reader);
    let r = st.reader.as_ref().unwrap();
    assert_eq!(r.manga.title, "B");
    assert_eq!(r.chapter().unwrap().name, "Ch 2");
}

#[test]
fn the_covers_below_move_down_and_still_open() {
    let (db, mut st, ms) = library(true);
    let before = st.library_grid_top();
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    st.reload_library(&db);
    let after = st.library_grid_top();
    assert!(after > before + 60.0, "room for the row: {before} -> {after}");
    let comfortable = st.settings.library_display == LibraryDisplay::ComfortableGrid;
    let first = st.grid_card_rect(0, after, comfortable);
    tap(&mut st, &db, first, 1000);
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn not_on_a_narrow_phone_or_while_searching() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    st.reload_library(&db);
    st.library_query = "zz".into();
    assert!(!st.shows_continue_row());
}

fn with_one_to_continue(look: Look, categories: bool) -> (MangaDb, AppState) {
    let (db, mut st, ms) = library(true);
    st.settings.look = look;
    if categories {
        st.settings.show_category_tabs = true;
        st.categories.push(crate::model::Category { id: 7, name: "Faves".into(), ..Default::default() });
    }
    read(&db, &ms[1], "Ch 1", 19, true, 20);
    st.reload_library(&db);
    assert!(st.shows_continue_row());
    (db, st)
}

#[test]
fn modern_has_one_small_card_at_the_right_of_the_chip_row() {
    for categories in [true, false] {
        let (_, st) = with_one_to_continue(Look::Modern, categories);
        let d = st.density;
        let cards = st.continue_cards();
        assert_eq!(cards.len(), 1, "one card, not three");
        let c = cards[0];
        let right = st.content_left() + st.content_width();
        assert!((right - (c.x + c.w) - 16.0 * d).abs() < 0.01, "16 dp from the page's edge");
        assert_eq!(c.h, 98.0 * d, "the phone's card: a 44 by 66 cover with 16 round it");
        assert!(c.w >= 260.0 * d && c.w <= 340.0 * d);
        // It starts 11 dp under the header; the row is 11 + 98 + 4 high (the covers add 16).
        let (row_top, row_h) = (st.header_bottom(), st.cat_strip_h());
        assert_eq!(row_h, 113.0 * d);
        assert!((c.y - row_top - 11.0 * d).abs() < 0.01);
        assert!(st.library_strip(), "the row exists even with no chips");
        // The covers start right under that row: the card takes no row of its own.
        assert_eq!(st.library_grid_top(), row_top + row_h);
        // The chips keep the room to its left.
        let strip = st.category_strip();
        assert!(strip.right <= c.x - 16.0 * d + 0.01, "chips end before the card: {} vs {}", strip.right, c.x);
    }
}

#[test]
fn a_click_on_the_card_carries_on_and_a_click_on_a_chip_does_not() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = with_one_to_continue(look, true);
        let chip = Rect::new(st.content_left() + 20.0, st.header_bottom() + 4.0, 20.0, 20.0);
        tap(&mut st, &db, chip, 500);
        assert_eq!(st.screen, Screen::Main(MainTab::Library), "{look:?}: a chip is not the card");
        let card = st.continue_cards()[0];
        tap(&mut st, &db, card, 1000);
        assert_eq!(st.screen, Screen::Reader, "{look:?}");
        assert_eq!(st.reader.as_ref().unwrap().chapter().unwrap().name, "Ch 2");
    }
    // With no chips at all the card still answers, and the empty row to its left does not.
    let (db, mut st) = with_one_to_continue(Look::Modern, false);
    let empty = Rect::new(st.content_left() + 20.0, st.header_bottom() + 20.0, 20.0, 20.0);
    tap(&mut st, &db, empty, 500);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    let card = st.continue_cards()[0];
    tap(&mut st, &db, card, 1000);
    assert_eq!(st.screen, Screen::Reader);
}

#[test]
fn the_switch_sits_at_the_right_of_both_computer_headers_and_the_phone_is_unchanged() {
    for look in [Look::Modern, Look::Classic] {
        let (_, mut st) = with_one_to_continue(look, false);
        let d = st.density;
        let sw = st.media_switch_rect();
        let right = st.content_left() + st.content_width();
        // Left of the three round buttons, right of the title.
        assert!(sw.x + sw.w <= right - 140.0 * d, "{look:?}: clear of the buttons");
        assert!(sw.x > st.content_left() + 200.0 * d, "{look:?}: away from the title at the left");
        assert_eq!(st.main_title_slot(), sw.x - st.content_left());
        if look == Look::Modern {
            assert_eq!(sw.h, 36.0 * d, "the segmented track is 36 high");
        }
        // A phone takes Modern's layout in both looks (the switch is under the title).
        st.desktop = false;
        st.width = 1080.0;
        st.density = 3.0;
    }
}

#[test]
fn tapping_the_continue_card_cover_opens_detail_while_body_resumes_reading() {
    for desktop in [false, true] {
        for look in [Look::Modern, Look::Classic] {
            let (db, mut st, ms) = library(desktop);
            st.settings.look = look;
            read(&db, &ms[1], "Ch 1", 19, true, 20);
            st.reload_library(&db);
            let thumb = st.continue_thumb_rect().expect("cover thumb");
            let card = st.continue_card().expect("continue card");

            // Tapping the cover image opens MangaDetail (matching History).
            tap(&mut st, &db, thumb, 1000);
            assert_eq!(st.screen, Screen::MangaDetail, "desktop={desktop} look={look:?}");
            assert_eq!(st.detail_manga.as_ref().map(|m| m.title.as_str()), Some("B"));

            // Going back and tapping the rest of the card resumes the chapter directly.
            st.handle_back(&db);
            assert_eq!(st.screen, Screen::Main(MainTab::Library));
            tap(&mut st, &db, card, 2000);
            assert_eq!(st.screen, Screen::Reader, "desktop={desktop} look={look:?}");
            assert_eq!(st.reader.as_ref().unwrap().chapter().unwrap().name, "Ch 2");
        }
    }
}
