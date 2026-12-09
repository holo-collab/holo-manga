//! The title page in two panes on the opened Fold and on tablets (the wide touch layout): the
//! left pane holds the cover, name, buttons, description and tags; the right the count and the
//! chapter rows. Each scrolls on its own. A folded phone and a computer keep their pages.

use super::*;

const D: f32 = 2.5;

fn page(room_dp: f32, chapters: usize, title: &str, desc: &str, genre: &str) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/t".into(), title: title.into(), author: "An Author".into(), description: desc.into(), genre: genre.into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=chapters).rev().map(|n| ChapterItem { url: format!("/t/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    let mut st = AppState::new(D);
    st.height = 829.0 * D;
    st.top_ins = 24.0 * D;
    st.bot_ins = 16.0 * D;
    st.sources = vec![SourceInfo { id: 5, name: "Source".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.width = (room_dp + RAIL_GLASS_W_DP) * D;
    st.set_window_width((room_dp + RAIL_GLASS_W_DP) * D);
    st.screen = Screen::Main(MainTab::Library);
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.frosted_glass = true;
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.set_window_width((room_dp + RAIL_GLASS_W_DP) * D);
    st.fit_frame();
    (db, st)
}

fn fold(chapters: usize) -> (MangaDb, AppState) {
    page(599.0, chapters, "A Title", "A story about a quiet town. It has a few more lines than two so that it folds, and a lot more to say besides, so that the folded text is cut at two lines and the rest hides.", "Action, Drama, Fantasy, Romance, Slice of Life")
}

#[test]
fn on_the_fold_the_left_pane_is_about_264_dp_and_the_right_holds_the_chapters() {
    let (_db, st) = fold(30);
    assert!(st.title_two_pane() && st.wide_touch());
    let f = st.title_flow();
    let dp = |v: f32| v / D;
    // Left: cover, name, buttons, description and tags are all left of the right pane.
    let right = f.card.x;
    for (what, r) in [("cover", f.cover), ("name", f.name), ("library", f.library), ("download", f.download)] {
        assert!(r.x + r.w <= right - 15.0 * D, "{what} {r:?} lies left of the chapters at {right}");
    }
    assert!(f.main.is_some_and(|m| m.x + m.w <= right - 15.0 * D));
    assert!(f.desc.is_some_and(|m| m.x + m.w <= right - 15.0 * D));
    assert!(f.genre.is_some_and(|m| m.x + m.w <= right - 15.0 * D));
    assert!((dp(f.name.w) - 264.0).abs() < 4.0, "left pane {} dp", dp(f.name.w));
    assert_eq!(dp(f.cover.x), 16.0, "16 dp margin");
    assert!((dp(right - (f.name.x + f.name.w)) - 16.0).abs() < 0.5, "16 dp gap: {}", dp(right - (f.name.x + f.name.w)));
    assert!((dp(st.width - (f.card.x + f.card.w)) - 16.0).abs() < 0.5, "16 dp right margin");
    // Right: the count and its filter button sit above the first row, on the same top as the cover.
    assert!(f.label.y < f.card.y && f.filter.x > right && f.filter.y < f.card.y);
    assert!((f.label.y - f.cover.y).abs() < 1.0, "the count lines up with the cover's top");
    assert_eq!(f.cols, 1, "one column of chapters on the Fold");
    // Every control is at least 44 dp to touch.
    assert!(f.library.h >= 44.0 * D - 0.5 && f.download.h >= 44.0 * D - 0.5 && f.filter.h >= 44.0 * D - 0.5);
    assert!(f.row_h >= 52.0 * D, "rows keep the phone's height: {}", dp(f.row_h));
}

#[test]
fn a_tablet_grows_the_left_pane_to_340_dp_and_the_chapters_to_two_columns() {
    let (_db, st) = page(1600.0, 30, "A Title", "Short.", "Action");
    let f = st.title_flow();
    assert!((f.name.w / D - 340.0).abs() < 1.0, "left pane {} dp", f.name.w / D);
    assert_eq!(f.cols, 2, "two columns of chapters");
    let lines = 30usize.div_ceil(2);
    let (a, b) = (st.title_row_rect(0).unwrap(), st.title_row_rect(lines).unwrap());
    assert!(b.x > a.x + a.w && (a.y - b.y).abs() < 0.5, "the second column starts after the first one's last row, level with its top");
    assert!(a.w / D >= 520.0 - 0.5, "a column is as wide as the computer's: {}", a.w / D);
}

#[test]
fn a_folded_phone_and_a_computer_keep_their_pages() {
    let (_db, mut st) = fold(30);
    let two = st.title_flow();
    // The phone: 390 dp, no rail.
    st.set_window_width(390.0 * D);
    st.fit_frame();
    assert!(!st.title_two_pane());
    let f = st.title_flow();
    assert_eq!(f.cols, 1);
    assert!(f.cover.w == 112.0 * D && f.card.x == 16.0 * D && (f.card.w - (st.width - 32.0 * D)).abs() < 0.5, "the phone's one column");
    assert_ne!(f.card.x, two.card.x);
    // A computer.
    let (_db, mut st) = fold(30);
    st.desktop = true;
    st.set_window_width(1280.0 * D);
    st.fit_frame();
    assert!(!st.title_two_pane());
}

#[test]
fn the_right_pane_scrolls_on_its_own_and_the_left_does_not_unless_it_is_too_tall() {
    let (db, mut st) = fold(200);
    st.max_scroll = st.title_max_scroll();
    let (before, left_before) = (st.title_flow(), st.title_left_scroll());
    assert!(st.title_max_scroll() > 0.0, "200 chapters scroll");
    // A finger on the right pane.
    let (x, y0) = (st.width - 60.0 * D + st.frame_shift(), 600.0 * D);
    st.on_touch(0, x, y0, 1000, &db);
    for i in 1..=6 {
        st.on_touch(1, x, y0 - i as f32 * 30.0 * D, 1000 + i * 16, &db);
    }
    st.on_touch(2, x, y0 - 180.0 * D, 1120, &db);
    let after = st.title_flow();
    assert!(st.scroll_y > 100.0 * D, "right pane moved: {}", st.scroll_y);
    assert_eq!(after.cover, before.cover, "the left pane stays put");
    assert_eq!(st.title_left_scroll(), left_before);
    assert!(after.card.y < before.card.y);
}

#[test]
fn a_tall_left_pane_scrolls_alone_under_the_finger_on_it_and_stops_at_its_end() {
    // A long name, a long description opened and many tags make the left pane taller than the screen.
    let long = "A very long title that goes on and on about nothing in particular and keeps going well past three lines";
    let desc = "word ".repeat(400);
    let tags = (1..=40).map(|i| format!("Tag number {i}")).collect::<Vec<_>>().join(", ");
    let (db, mut st) = page(599.0, 30, long, &desc, &tags);
    st.detail_desc_expanded = true;
    let max = st.title_left_max();
    assert!(max > 0.0, "the left pane is taller than the screen: {max}");
    let before = st.title_flow();
    let (x, y0) = (60.0 * D + st.frame_shift(), 600.0 * D);
    st.on_touch(0, x, y0, 1000, &db);
    for i in 1..=6 {
        st.on_touch(1, x, y0 - i as f32 * 30.0 * D, 1000 + i * 16, &db);
    }
    st.on_touch(2, x, y0 - 180.0 * D, 1120, &db);
    let after = st.title_flow();
    assert!(st.title_left_scroll() > 100.0 * D, "left pane moved: {}", st.title_left_scroll());
    assert!(after.cover.y < before.cover.y, "the cover went up");
    assert_eq!(after.card, before.card, "the chapters did not move");
    assert_eq!(st.scroll_y, 0.0);
    // It stops at its end.
    st.scroll_title_left(-100000.0);
    assert!((st.title_left_scroll() - max).abs() < 0.5);
    // The foot of the left pane ends at the screen's foot.
    let g = st.title_flow().genre.unwrap();
    assert!(g.y + g.h <= st.page_bottom() + 0.5, "the last tag row ends above the foot: {} vs {}", g.y + g.h, st.page_bottom());
}

#[test]
fn a_short_left_pane_cannot_be_scrolled() {
    let (_db, st) = page(599.0, 5, "Short", "", "");
    assert_eq!(st.title_left_max(), 0.0);
}

#[test]
fn the_buttons_open_where_they_should_in_the_two_panes() {
    let (db, mut st) = fold(30);
    let f = st.title_flow();
    let tap = |st: &mut AppState, r: Rect| {
        let (x, y) = (r.x + r.w * 0.5 + st.frame_shift(), r.y + r.h * 0.5);
        st.on_touch(0, x, y, 1000, &db);
        st.on_touch(2, x, y, 1030, &db);
    };
    tap(&mut st, f.download);
    assert_eq!(st.title_menu, Some(TitleMenu::Download), "Download opens its panel");
    st.close_title_menu();
    tap(&mut st, f.filter);
    assert_eq!(st.title_menu, Some(TitleMenu::Filter), "the filter button opens its list");
    st.close_title_menu();
    // A chapter row is tappable where it is drawn, in the right pane.
    let row = st.title_row_rect(2).unwrap();
    assert_eq!(st.title_row_at(row.x + 20.0, row.y + row.h * 0.5), Some(2));
    assert_eq!(st.title_row_at(f.cover.x + 10.0, row.y + row.h * 0.5), None, "the left pane has no rows");
}

#[test]
fn the_extremes_lay_out_inside_the_screen_without_overlap() {
    let cases = [
        ("a long name", "A name that is very very long indeed and goes on across many many words to test wrapping at the width of the left pane", "Short.", "Action", 12),
        ("no description", "Plain", "", "Action, Drama", 12),
        ("no tags", "Plain", "A story.", "", 12),
        ("one chapter", "Plain", "A story.", "Action", 1),
        ("a thousand chapters", "Plain", "A story.", "Action", 1000),
    ];
    for (what, title, desc, tags, n) in cases {
        let (_db, st) = page(599.0, n, title, desc, tags);
        let f = st.title_flow();
        let right = f.card.x;
        assert!((f.library.y - f.download.y).abs() < 0.5 || f.download.y >= f.library.y + f.library.h - 0.5, "{what}: the buttons side by side or stacked");
        let lefts = [Some(f.cover), Some(f.name), f.main, Some(f.library), f.desc, f.genre];
        let mut prev_bottom = f.cover.y;
        for r in lefts.into_iter().flatten() {
            assert!(r.x >= 16.0 * D - 0.5 && r.x + r.w <= right - 15.0 * D, "{what}: {r:?} inside the left pane");
            assert!(r.y >= prev_bottom - 0.5, "{what}: {r:?} starts below the part before (bottom {prev_bottom})");
            prev_bottom = if r == f.name { r.y + st.title_name_lines() as f32 * TITLE_NAME_LINE_DP * D + 2.0 * 21.0 * D } else { r.y + r.h };
        }
        assert!(f.card.x + f.card.w <= st.width + 0.5, "{what}: the chapters stay on screen");
        assert!(f.card.h >= f.row_h, "{what}");
        if n == 1000 {
            assert!(st.title_max_scroll() > 100.0 * D, "{what}: the right pane scrolls");
        }
        if n == 1 {
            assert_eq!(st.title_max_scroll(), 0.0, "{what}: nothing to scroll");
        }
    }
}

#[test]
fn picking_chapters_keeps_the_left_pane_and_the_tray_sits_beside_the_rail() {
    let (db, mut st) = fold(30);
    let before = st.title_flow();
    let row = st.title_row_rect(0).unwrap();
    st.select_chapter_at(row.x + 10.0, row.y + 10.0);
    let f = st.title_flow();
    assert!(st.selecting_chapters());
    assert_eq!(f.cover, before.cover, "the cover stays while chapters are picked");
    assert_eq!(f.card.y, before.card.y, "the rows do not jump");
    let tray = st.full_bar_rect();
    assert!(tray.x >= 0.0 && tray.x + tray.w <= st.width + 0.5, "the tray is inside the page's room: {tray:?}");
    let _ = db;
}

#[test]
fn the_left_pane_shows_as_much_of_the_description_as_fits_instead_of_two_lines() {
    // A long description on the opened Fold: there is empty room under the buttons, so the
    // folded description takes it, down to the pane's foot, and the tags still follow it.
    let long = "A story about a quiet town and the people in it. ".repeat(40);
    let (_db, st) = page(599.0, 30, "A Title", &long, "Comedy, Drama");
    let f = st.title_flow();
    let desc = f.desc.expect("a description");
    let lines = (desc.h / (TITLE_DESC_LINE_DP * D)).round() as usize;
    assert!(lines > TITLE_DESC_FOLDED_LINES, "only {lines} lines shown with room to spare");
    assert_eq!(lines, st.title_desc_folded_lines(), "what is laid out is what is drawn");
    let genre = f.genre.expect("tags");
    assert!(genre.y >= desc.y + desc.h, "the tags follow the description");
    assert!(genre.y + genre.h <= st.page_bottom(), "nothing runs under the foot: {} > {}", genre.y + genre.h, st.page_bottom());
    assert_eq!(st.title_left_max(), 0.0, "filling the room does not make the pane scroll");
    assert!(f.desc_folds, "it is still longer than what fits, so a tap opens it");

    // A short description is shown whole and does not fold.
    let (_db, short) = page(599.0, 30, "A Title", "Three lines of story, give or take, for a short title that says little about itself beyond this.", "Comedy");
    let f = short.title_flow();
    let total = short.title_desc_total_lines();
    assert_eq!((f.desc.unwrap().h / (TITLE_DESC_LINE_DP * D)).round() as usize, total);
    assert!(!f.desc_folds || total > short.title_desc_folded_lines());

    // A folded phone keeps its two lines.
    let (_db, mut phone) = page(599.0, 30, "A Title", &long, "Comedy");
    phone.width = 390.0 * D;
    phone.set_window_width(390.0 * D);
    phone.fit_frame();
    assert!(!phone.title_two_pane());
    assert_eq!(phone.title_desc_folded_lines(), TITLE_DESC_FOLDED_LINES);
}

#[test]
fn unfolding_on_a_title_page_keeps_the_chapter_list_inside_its_range() {
    // Folded, the cover and buttons sit above the list, so its end is further down than in
    // two panes. Unfolding at the end must not leave the list scrolled past its last row.
    let (_db, mut st) = fold(60);
    st.width = 390.0 * D;
    st.set_window_width(390.0 * D);
    assert!(!st.title_two_pane());
    st.scroll_y = st.title_max_scroll();
    let folded_end = st.scroll_y;
    st.width = (599.0 + RAIL_GLASS_W_DP) * D;
    st.set_window_width((599.0 + RAIL_GLASS_W_DP) * D);
    assert!(st.title_two_pane());
    assert!(st.title_max_scroll() < folded_end, "the two-pane list ends sooner");
    assert!(st.scroll_y <= st.title_max_scroll(), "scrolled {} past the end {}", st.scroll_y, st.title_max_scroll());
}

#[test]
fn the_folded_descriptions_wrapped_lines_are_kept_per_line_count() {
    // The wrapped text is kept under a key; when the number of folded lines changes (a shorter
    // screen, buttons that stack differently) the old lines must not be drawn into the new room.
    let long = "A story about a quiet town and the people in it. ".repeat(40);
    let (_db, mut st) = page(599.0, 30, "A Title", &long, "Comedy, Drama");
    let (lines, key) = (st.title_desc_folded_lines(), st.title_text_key(1, 600.0, 35.0));
    st.height = 700.0 * D;
    assert_ne!(st.title_desc_folded_lines(), lines, "a shorter screen folds to fewer lines");
    assert_ne!(st.title_text_key(1, 600.0, 35.0), key, "so its wrapped lines are kept apart");
    // The whole text's key does not depend on the fold.
    st.height = 829.0 * D;
    let whole = st.title_text_key(2, 600.0, 35.0);
    st.height = 700.0 * D;
    assert_eq!(st.title_text_key(2, 600.0, 35.0), whole);
}
