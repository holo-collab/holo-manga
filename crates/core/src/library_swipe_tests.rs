//! A sideways swipe on the Library (and Updates and History) switches Manga | Anime, as a tap on
//! the control does. Only a clearly sideways drag counts, decided once per touch; a touch that
//! starts on the chips, the header, the tab bar, or with a sheet, menu or picking open does
//! nothing; vertical drags scroll and taps and holds are as they were.

use super::*;

const W: f32 = 1080.0;

fn phone(screen: Screen, kind: MediaKind) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..24 {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = 844.0 * 3.0;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.settings.media_kind = kind;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = screen;
    st.max_scroll = 100_000.0;
    st.cmds.clear();
    (db, st)
}

fn library(kind: MediaKind) -> (MangaDb, AppState) {
    phone(Screen::Main(MainTab::Library), kind)
}

/// The middle of the cover grid, where a thumb would swipe.
fn mid(st: &AppState) -> (f32, f32) {
    (st.width * 0.5, st.header_bottom() + (st.bottom_bar_top() - st.header_bottom()) * 0.55)
}

/// A finger from (x, y) by (dx, dy) in eight steps over `ms`, then up.
fn drag(st: &mut AppState, db: &MangaDb, x: f32, y: f32, dx: f32, dy: f32, ms: u64) {
    st.on_touch(0, x, y, 1000, db);
    for i in 1..=8u64 {
        let f = i as f32 / 8.0;
        st.on_touch(1, x + dx * f, y + dy * f, 1000 + ms * i / 8, db);
    }
    st.on_touch(2, x + dx, y + dy, 1000 + ms, db);
}

/// dp at the test phone's 3 pixels per dp.
fn dp(v: f32) -> f32 {
    v * 3.0
}

#[test]
fn a_swipe_left_goes_to_anime_and_a_swipe_right_back_to_manga() {
    let (db, mut st) = library(MediaKind::Manga);
    let (x, y) = mid(&st);
    let dx = dp(140.0);
    drag(&mut st, &db, x + dx * 0.5, y, -dx, 0.0, 200);
    assert_eq!(st.media_kind(), MediaKind::Anime, "left goes to the right-hand choice");
    assert_eq!(st.settings.media_kind, MediaKind::Anime);
    assert_eq!(db.load_settings().media_kind, MediaKind::Anime, "saved, as a tap saves it");
    drag(&mut st, &db, x - dx * 0.5, y, dx, 0.0, 200);
    assert_eq!(st.media_kind(), MediaKind::Manga, "right goes to the left-hand choice");
}

#[test]
fn a_slightly_slanted_swipe_still_counts_and_a_quick_short_flick_too() {
    let (db, mut st) = library(MediaKind::Manga);
    let (x, y) = mid(&st);
    drag(&mut st, &db, x + dp(100.0), y, -dp(150.0), dp(30.0), 250);
    assert_eq!(st.media_kind(), MediaKind::Anime);
    // A quick flick of 40 dp.
    drag(&mut st, &db, x - dp(40.0), y, dp(40.0), 0.0, 60);
    assert_eq!(st.media_kind(), MediaKind::Manga);
}

#[test]
fn at_the_end_nothing_happens() {
    let (db, mut st) = library(MediaKind::Manga);
    let (x, y) = mid(&st);
    drag(&mut st, &db, x - dp(70.0), y, dp(140.0), 0.0, 200);
    assert_eq!(st.media_kind(), MediaKind::Manga, "Manga is the left end: a swipe right does nothing");
    let (db, mut st) = library(MediaKind::Anime);
    let (x, y) = mid(&st);
    drag(&mut st, &db, x + dp(70.0), y, -dp(140.0), 0.0, 200);
    assert_eq!(st.media_kind(), MediaKind::Anime, "Anime is the right end: a swipe left does nothing");
}

#[test]
fn a_short_slow_or_wavering_drag_does_not_switch() {
    let (db, mut st) = library(MediaKind::Manga);
    let (x, y) = mid(&st);
    drag(&mut st, &db, x, y, -dp(30.0), 0.0, 600);
    assert_eq!(st.media_kind(), MediaKind::Manga, "30 dp slowly is too little");
    // Sideways at first, then far down: not a swipe in the end.
    st.on_touch(0, x, y, 2000, &db);
    st.on_touch(1, x - dp(40.0), y, 2030, &db);
    st.on_touch(1, x - dp(120.0), y + dp(100.0), 2400, &db);
    st.on_touch(2, x - dp(120.0), y + dp(100.0), 2800, &db);
    assert_eq!(st.media_kind(), MediaKind::Manga);
}

#[test]
fn a_vertical_drag_scrolls_and_does_not_switch() {
    let (db, mut st) = library(MediaKind::Manga);
    let (x, y) = mid(&st);
    // Up (the page scrolls), a little crooked.
    drag(&mut st, &db, x, y + dp(200.0), -dp(40.0), -dp(200.0), 300);
    assert_eq!(st.media_kind(), MediaKind::Manga);
    assert!(st.scroll_y > 0.0, "the page scrolled: {}", st.scroll_y);
    // Down (back toward the top), also crooked.
    let before = st.scroll_y;
    drag(&mut st, &db, x, y, dp(45.0), dp(120.0), 300);
    assert_eq!(st.media_kind(), MediaKind::Manga);
    assert!(st.scroll_y < before, "and back");
}

#[test]
fn a_sideways_swipe_never_scrolls_or_pulls_the_page() {
    let (db, mut st) = library(MediaKind::Manga);
    st.scroll_y = 0.0;
    let (x, y) = mid(&st);
    // A little downward drift at the top of the page, which would start a pull if it counted.
    drag(&mut st, &db, x + dp(80.0), y, -dp(160.0), dp(20.0), 220);
    assert_eq!(st.media_kind(), MediaKind::Anime);
    assert_eq!(st.scroll_y, 0.0);
    assert_eq!(st.lib_pull, 0.0, "no pull");
    assert!(st.lib_spring.is_none(), "nothing springs back");
    assert!(st.cmds.is_empty(), "no update started: {:?}", st.cmds);
    assert_eq!(st.fling_vel, 0.0, "no glide");
}

#[test]
fn the_page_does_not_scroll_while_a_swipe_is_under_way() {
    let (db, mut st) = library(MediaKind::Manga);
    st.scroll_y = dp(300.0);
    let (x, y) = mid(&st);
    st.on_touch(0, x, y, 1000, &db);
    for i in 1..=6 {
        st.on_touch(1, x - dp(20.0) * i as f32, y + dp(3.0) * i as f32, 1000 + 20 * i, &db);
    }
    assert_eq!(st.scroll_y, dp(300.0), "the page stays under a sideways finger");
    st.on_touch(2, x - dp(120.0), y + dp(18.0), 1200, &db);
}

#[test]
fn a_swipe_starting_on_the_chips_the_header_or_the_tab_bar_does_nothing() {
    let (db, mut st) = library(MediaKind::Manga);
    st.categories = vec![Category { id: 1, name: "Reading".into(), ..Default::default() }];
    st.settings.show_category_tabs = true;
    st.cat_total_w = 3000.0;
    let strip = st.cat_strip_rect();
    assert!(st.cat_strip_slides() && strip.h > 0.0);
    let dx = dp(160.0);
    drag(&mut st, &db, strip.x + strip.w * 0.7, strip.y + strip.h * 0.5, -dx, 0.0, 200);
    assert_eq!(st.media_kind(), MediaKind::Manga, "on the chips");
    assert!(st.cat_scroll > 0.0, "the chips slid instead");
    // Chips that all fit take the touch from the page, not the swipe.
    let (db, mut st) = library(MediaKind::Manga);
    st.categories = vec![Category { id: 1, name: "Reading".into(), ..Default::default() }];
    st.settings.show_category_tabs = true;
    st.cat_total_w = 10.0;
    let strip = st.cat_strip_rect();
    drag(&mut st, &db, strip.x + strip.w * 0.7, strip.y + strip.h * 0.5, -dx, 0.0, 200);
    assert_eq!(st.media_kind(), MediaKind::Manga, "on chips that all fit");
    // The header.
    let (db, mut st) = library(MediaKind::Manga);
    let hb = st.header_bottom();
    drag(&mut st, &db, W * 0.7, hb * 0.5, -dx, 0.0, 200);
    assert_eq!(st.media_kind(), MediaKind::Manga, "on the header");
    // The tab bar.
    let bar = st.nav_bar_rect();
    drag(&mut st, &db, W * 0.7, bar.y + bar.h * 0.5, -dx, 0.0, 200);
    assert_eq!(st.media_kind(), MediaKind::Manga, "on the tab bar");
}

#[test]
fn nothing_happens_with_a_sheet_a_menu_or_picking_open() {
    let dx = 160.0 * 3.0;
    let cases: Vec<(&str, Box<dyn Fn(&mut AppState)>)> = vec![
        ("sheet", Box::new(|st| st.lib_sheet_open = true)),
        ("picking", Box::new(|st| st.lib_selection = Some([st.library[0].id].into_iter().collect()))),
        ("search", Box::new(|st| st.search_active = true)),
    ];
    for (name, open) in cases {
        let (db, mut st) = library(MediaKind::Manga);
        open(&mut st);
        let (x, y) = mid(&st);
        drag(&mut st, &db, x + dx * 0.5, y, -dx, 0.0, 200);
        assert_eq!(st.media_kind(), MediaKind::Manga, "{name}");
    }
}

#[test]
fn a_hold_that_picked_a_cover_then_slid_does_not_switch() {
    let (db, mut st) = library(MediaKind::Manga);
    let (x, y) = mid(&st);
    st.on_touch(0, x + dp(80.0), y, 1000, &db);
    // The hold fires its pick (as the frame clock does after the press time).
    st.touch.long_fired = true;
    st.lib_selection = Some([st.library[0].id].into_iter().collect());
    st.on_touch(1, x, y, 1700, &db);
    st.on_touch(1, x - dp(80.0), y, 1740, &db);
    st.on_touch(2, x - dp(80.0), y, 1780, &db);
    assert_eq!(st.media_kind(), MediaKind::Manga);
}

#[test]
fn a_tap_on_a_cover_still_opens_the_title() {
    let (db, mut st) = library(MediaKind::Manga);
    let (x, y) = mid(&st);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1040, &db);
    assert_eq!(st.media_kind(), MediaKind::Manga);
    assert!(st.screen == Screen::MangaDetail || st.screen == Screen::Main(MainTab::Library));
    // A tap on the control's other half still switches, as before.
    let (db, mut st) = library(MediaKind::Manga);
    st.scroll_y = 0.0;
    let p = st.media_switch_rect();
    let (tx, ty) = (p.x + p.w * 0.75, p.y + p.h * 0.5);
    st.on_touch(0, tx, ty, 1000, &db);
    st.on_touch(2, tx, ty, 1040, &db);
    assert_eq!(st.media_kind(), MediaKind::Anime);
}

#[test]
fn the_swipe_works_with_reduced_motion_and_the_same_change_as_a_tap() {
    let (db, mut a) = library(MediaKind::Manga);
    a.settings.reduce_motion = true;
    let (_db2, mut b) = library(MediaKind::Manga);
    b.settings.reduce_motion = true;
    let (x, y) = mid(&a);
    drag(&mut a, &db, x + 240.0, y, -480.0, 0.0, 200);
    b.set_media_kind(MediaKind::Anime, &db);
    assert_eq!(a.media_kind(), b.media_kind());
    assert_eq!(a.scroll_y, b.scroll_y, "back to the top, as the tap does");
    assert_eq!(a.library.len(), b.library.len(), "the same side's titles");
}

#[test]
fn updates_and_history_swipe_the_same_way() {
    for tab in [MainTab::Updates, MainTab::History] {
        let (db, mut st) = phone(Screen::Main(tab), MediaKind::Manga);
        let (x, y) = mid(&st);
        drag(&mut st, &db, x + 240.0, y, -480.0, 0.0, 200);
        assert_eq!(st.media_kind(), MediaKind::Anime, "{tab:?}");
        drag(&mut st, &db, x - 240.0, y, 480.0, 0.0, 200);
        assert_eq!(st.media_kind(), MediaKind::Manga, "{tab:?}");
        st.scroll_y = 0.0;
        drag(&mut st, &db, x, y + 300.0, 0.0, -300.0, 300);
        assert_eq!(st.media_kind(), MediaKind::Manga, "{tab:?}: vertical does not switch");
    }
}

#[test]
fn other_pages_do_not_swipe() {
    for screen in [Screen::Main(MainTab::Browse), Screen::Main(MainTab::More)] {
        let (db, mut st) = phone(screen.clone(), MediaKind::Manga);
        let (x, y) = mid(&st);
        drag(&mut st, &db, x + 240.0, y, -480.0, 0.0, 200);
        assert_eq!(st.media_kind(), MediaKind::Manga, "{screen:?}");
    }
}

#[test]
fn a_computers_sideways_wheel_never_switches() {
    let (db, mut st) = library(MediaKind::Manga);
    st.desktop = true;
    let (x, y) = mid(&st);
    drag(&mut st, &db, x + 240.0, y, -480.0, 0.0, 80);
    assert_eq!(st.media_kind(), MediaKind::Manga);
}
