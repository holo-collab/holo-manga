//! Modern's motion on the real state: the More menu growing out of its button and shrinking back,
//! the tab mark and the shrinking bar, reduce motion, and that a tap always acts at once.
//! Time is moved by exact steps (`advance_motion_ms`), so none of this depends on the machine.

use super::*;
use crate::motion::menu_shape;
use glass_parts as gp;

const W: f32 = 1080.0;
const H: f32 = 2400.0;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

fn base(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.clock_ms = 1_796_328_000_000;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.motion.slow = 1.0;
    (db, st)
}

/// A phone on a title page.
fn title(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = base(look);
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Frieren".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=6).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.cmds.clear();
    (db, st)
}

/// A phone Library with enough titles to scroll.
fn library(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = base(look);
    for i in 0..40 {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    st.bar_seen = true;
    st.max_scroll = 8000.0;
    (db, st)
}

fn run_to_rest(st: &mut AppState) {
    let mut n = 0;
    while st.needs_scroll_frame() {
        st.advance_motion_ms(16.0);
        n += 1;
        assert!(n < 600, "never settles: spring {:?} fling {} moving {} pending {} mini {:?} to {} goal {} tab {:?} scroll {}", st.lib_spring, st.fling_vel, st.motion.moving(), st.motion_goals_pending(), st.motion.mini.x, st.motion.mini.to, st.bar_is_mini(), st.motion.tab_x, st.scroll_y);
    }
}

// ---- the menu ----

#[test]
fn the_more_menu_is_its_button_when_it_opens_and_the_menu_when_it_has_grown() {
    let (_db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    assert!(st.needs_scroll_frame(), "a frame is due to start the growth");
    st.advance_motion_ms(0.0);
    let v = st.title_menu_view().unwrap();
    let button = st.header_rects().trailing.unwrap();
    assert_eq!(v.anchor, button, "it hangs from the header's More capsule");
    let s = st.title_menu_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [button.x, button.y, button.w, button.h], "it starts as the button");
    assert_eq!(s.radius, button.h * 0.5, "a capsule at the start");
    run_to_rest(&mut st);
    let s = st.title_menu_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [v.rect.x, v.rect.y, v.rect.w, v.rect.h]);
    assert_eq!((s.thickness, s.words), (1.5, 1.0));
    assert_eq!(s.radius, gp::MENU_GROWN_R_DP * st.density, "the approved end corner");
    assert!(!st.needs_scroll_frame(), "settled: no more frames");
}

#[test]
fn the_finished_menu_covers_its_button_with_their_top_right_corners_together() {
    for wide in [false, true] {
        let (_db, mut st) = title(Look::Modern);
        if wide {
            st.desktop = true;
            st.width = 1280.0 * st.density;
            st.height = 800.0 * st.density;
            st.set_window_width(st.width);
        }
        let cap = st.header_rects().trailing.unwrap();
        st.open_title_menu(TitleMenu::More);
        let v = st.title_menu_view().unwrap();
        assert_eq!(v.anchor, cap, "the whole capsule is what grows");
        assert!((v.rect.x + v.rect.w - (cap.x + cap.w)).abs() < 0.01, "right edges together (wide {wide})");
        assert!((v.rect.y - cap.y).abs() < 0.01, "top edges together (wide {wide})");
        assert!(v.rect.w >= cap.w && v.rect.h >= cap.h, "it covers the capsule");
    }
}

#[test]
fn no_button_glass_is_drawn_once_the_menu_glass_is_and_the_button_returns_after() {
    let (_db, mut st) = title(Look::Modern);
    assert!(!st.more_capsule_is_menu());
    st.open_title_menu(TitleMenu::More);
    st.advance_motion_ms(0.0);
    assert!(!st.more_capsule_is_menu(), "at the very start the button is all there is");
    run_to_rest(&mut st);
    assert!(st.more_capsule_is_menu(), "open: the menu is the button's glass");
    st.close_title_menu_animated();
    assert!(st.more_capsule_is_menu(), "closing: still the menu's glass");
    run_to_rest(&mut st);
    assert!(!st.more_capsule_is_menu(), "closed: the button is back");
}

#[test]
fn the_filter_menu_does_not_take_the_button_glass_and_classic_never_does() {
    let (_db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::Filter);
    run_to_rest(&mut st);
    assert!(!st.more_capsule_is_menu());
    let (_db, mut st) = title(Look::Classic);
    st.open_title_menu(TitleMenu::More);
    run_to_rest(&mut st);
    assert!(!st.more_capsule_is_menu());
}

#[test]
fn the_search_list_of_a_tag_grows_out_of_the_chip_and_is_there_when_settled() {
    let (_db, mut st) = title(Look::Modern);
    let chip = Rect::new(48.0, 900.0, 220.0, 108.0);
    st.open_title_search("Comedy".into(), false, chip);
    assert!(st.needs_scroll_frame(), "a frame is due to start the growth");
    st.advance_motion_ms(0.0);
    let v = st.title_menu_view().unwrap();
    assert_eq!(v.anchor, chip, "it hangs from the chip");
    run_to_rest(&mut st);
    let s = st.title_menu_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [v.rect.x, v.rect.y, v.rect.w, v.rect.h], "fully grown, not left collapsed");
    assert_eq!(s.words, 1.0);
}

#[test]
fn in_the_middle_the_menu_is_one_shape_between_the_two() {
    let (_db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    st.advance_motion_ms(0.0);
    let v = st.title_menu_view().unwrap();
    for p in [0.25, 0.55] {
        st.motion.menu.x = p;
        let s = st.title_menu_shape(&v);
        let want = menu_shape(p, false, [v.anchor.x, v.anchor.y, v.anchor.w, v.anchor.h], v.anchor.h * 0.5, [v.rect.x, v.rect.y, v.rect.w, v.rect.h], gp::MENU_GROWN_R_DP * st.density);
        assert_eq!(s, want);
        assert!(s.w > v.anchor.w && s.w < v.rect.w, "size, place and corner move together at {p}");
        assert!(s.radius > v.anchor.h * 0.5 * 0.99 - 1.0 && s.radius < gp::MENU_GROWN_R_DP * st.density + 0.01);
    }
}

#[test]
fn a_tap_on_a_menu_line_in_the_middle_of_the_growth_acts_at_once() {
    let (db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    st.advance_motion_ms(40.0);
    assert!(st.motion.menu.x > 0.0 && st.motion.menu.x < 0.9, "still growing: {}", st.motion.menu.x);
    let r = st.title_menu_rows().into_iter().find(|(_, i)| i.label == "Copy title").map(|(r, _)| r).unwrap();
    tap_rect(&mut st, &db, r);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CopyToClipboard { text, .. } if text == "Frieren")), "the line acted");
    assert_eq!(st.title_menu, None);
}

#[test]
fn a_tap_that_closes_the_menu_lets_it_shrink_back_and_then_nothing_is_left() {
    let (db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    run_to_rest(&mut st);
    let outside = Rect::new(10.0, 1200.0, 60.0, 60.0);
    tap_rect(&mut st, &db, outside);
    assert_eq!(st.title_menu, None);
    assert!(st.menu_ghost.is_some(), "its picture stays while it shrinks");
    assert!(st.needs_scroll_frame());
    st.advance_motion_ms(60.0);
    let v = st.title_menu_view().unwrap();
    let s = st.title_menu_shape(&v);
    assert!(s.w < v.rect.w && s.w > v.anchor.w, "on its way back into the button: {s:?}");
    run_to_rest(&mut st);
    assert!(st.menu_ghost.is_none() && st.title_menu_view().is_none());
    assert!(!st.motion.moving());
}

#[test]
fn a_tap_during_the_closing_acts_on_the_page_not_on_the_fading_menu() {
    let (db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    run_to_rest(&mut st);
    let r = st.title_menu_rows().into_iter().find(|(_, i)| i.label == "Mark all as read").map(|(r, _)| r).unwrap();
    tap_rect(&mut st, &db, r);
    st.advance_motion_ms(30.0);
    assert!(st.menu_ghost.is_some());
    // The Back button is under where the menu was not: a tap there goes back at once.
    let back = st.back_rect().unwrap();
    tap_rect(&mut st, &db, back);
    assert_ne!(st.screen, Screen::MangaDetail, "Back acted in the middle of the closing");
}

#[test]
fn leaving_the_page_drops_the_menu_without_a_shrink() {
    let (_db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    st.advance_motion_ms(100.0);
    st.close_title_menu();
    assert!(st.menu_ghost.is_none());
    assert_eq!(st.motion.menu.x, 0.0);
}

#[test]
fn back_closes_the_menu_the_same_animated_way() {
    let (db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    run_to_rest(&mut st);
    st.handle_back(&db);
    assert!(st.menu_ghost.is_some());
    assert_eq!(st.screen, Screen::MangaDetail, "Back closed the menu first");
}

#[test]
fn reduced_motion_shows_the_menu_in_place_and_only_fades_it() {
    let (_db, mut st) = title(Look::Modern);
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    st.open_title_menu(TitleMenu::More);
    st.advance_motion_ms(30.0);
    let v = st.title_menu_view().unwrap();
    let s = st.title_menu_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [v.rect.x, v.rect.y, v.rect.w, v.rect.h], "no morph");
    assert!(s.materialise < 1.0, "a fade");
}

// ---- the tab bar ----

#[test]
fn the_tab_mark_slides_to_the_tapped_tab_as_one_piece() {
    let (db, mut st) = library(Look::Modern);
    assert!(!st.needs_scroll_frame());
    let d = st.density;
    let bar = st.nav_bar_rect();
    let hist = gp::bar_item(bar, 2, 5, d);
    tap_rect(&mut st, &db, hist);
    assert_eq!(st.screen, Screen::Main(MainTab::History));
    assert!(st.needs_scroll_frame(), "a frame is due to start the slide");
    st.advance_motion_ms(40.0);
    let p = st.tab_mark_place();
    assert!(p > 0.1 && p < 2.0, "partway between Library and History: {p}");
    assert!(st.tab_mark_stretch_dp(70.0) > 0.0 && st.tab_mark_stretch_dp(70.0) < 6.2, "a small stretch while it travels");
    run_to_rest(&mut st);
    assert_eq!(st.tab_mark_place(), 2.0);
    assert_eq!(st.tab_mark_stretch_dp(70.0), 0.0);
}

#[test]
fn a_tab_tapped_in_the_middle_of_a_slide_acts_at_once() {
    let (db, mut st) = library(Look::Modern);
    let d = st.density;
    let bar = st.nav_bar_rect();
    tap_rect(&mut st, &db, gp::bar_item(bar, 2, 5, d));
    st.advance_motion_ms(30.0);
    tap_rect(&mut st, &db, gp::bar_item(bar, 3, 5, d));
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    st.advance_motion_ms(16.0);
    assert_eq!(st.motion.tab_x.to, 3.0, "it turned toward the new tab");
}

#[test]
fn the_mark_does_not_slide_in_from_nowhere_when_the_bar_comes_back() {
    let (_db, mut st) = library(Look::Modern);
    st.bar_seen = false;
    st.screen = Screen::Main(MainTab::Browse);
    st.advance_motion_ms(0.0);
    assert_eq!(st.motion.tab_x.x, 3.0, "already on its tab");
    assert!(!st.motion.tab_x.is_moving());
}

#[test]
fn reduced_motion_puts_the_mark_on_its_tab_without_a_slide_or_stretch() {
    let (db, mut st) = library(Look::Modern);
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    let d = st.density;
    let bar = st.nav_bar_rect();
    tap_rect(&mut st, &db, gp::bar_item(bar, 2, 5, d));
    st.advance_motion_ms(20.0);
    assert_eq!(st.tab_mark_place(), 2.0);
    assert_eq!(st.tab_mark_stretch_dp(70.0), 0.0);
}

fn scroll_down(st: &mut AppState, db: &MangaDb) {
    let (x, y0) = (W * 0.5, st.height * 0.7);
    st.on_touch(0, x, y0, 0, db);
    let mut y = y0;
    let mut t = 10;
    while y > y0 - 400.0 {
        y -= 20.0;
        st.on_touch(1, x, y, t, db);
        t += 10;
    }
    st.on_touch_up_with_vel(x, y, 0.0, 0.0, t, db);
    st.fling_vel = 0.0; // the page rests where the finger left it
}

#[test]
fn the_bar_shrinks_with_a_spring_and_comes_back_the_same_way() {
    let (db, mut st) = library(Look::Modern);
    let full = st.full_bar_rect();
    assert_eq!(st.nav_bar_drawn_rect(), full);
    scroll_down(&mut st, &db);
    assert!(st.bar_is_mini(), "the target is the small bar");
    assert_eq!(st.nav_bar_rect(), st.mini_bar_rect(), "taps and layout use where it is heading");
    st.advance_motion_ms(50.0);
    let mid = st.nav_bar_drawn_rect();
    assert!(mid.w < full.w && mid.w > st.mini_bar_rect().w, "partway: {mid:?}");
    run_to_rest(&mut st);
    assert_eq!(st.nav_bar_drawn_rect(), st.mini_bar_rect());
    // A tap on the small bar brings the whole one back, eased.
    let mini = st.nav_bar_rect();
    tap_rect(&mut st, &db, mini);
    assert!(!st.bar_is_mini());
    st.advance_motion_ms(50.0);
    let mid = st.nav_bar_drawn_rect();
    assert!(mid.w > st.mini_bar_rect().w && mid.w < full.w, "growing back: {mid:?}");
    run_to_rest(&mut st);
    assert_eq!(st.nav_bar_drawn_rect(), full);
}

#[test]
fn a_tab_tapped_while_the_bar_is_growing_back_lands_on_the_full_bar_columns() {
    let (db, mut st) = library(Look::Modern);
    let d = st.density;
    scroll_down(&mut st, &db);
    run_to_rest(&mut st);
    let mini = st.nav_bar_rect();
    tap_rect(&mut st, &db, mini);
    st.advance_motion_ms(30.0);
    assert!(st.nav_bar_drawn_rect().w < st.full_bar_rect().w, "still growing");
    let hist = gp::bar_item(st.full_bar_rect(), 2, 5, d);
    tap_rect(&mut st, &db, hist);
    assert_eq!(st.screen, Screen::Main(MainTab::History), "acted on where the bar is heading");
}

#[test]
fn reduced_motion_swaps_the_bar_without_an_in_between() {
    let (db, mut st) = library(Look::Modern);
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    scroll_down(&mut st, &db);
    st.advance_motion_ms(10.0);
    assert_eq!(st.nav_bar_drawn_rect(), st.mini_bar_rect());
    assert_eq!(st.bar_morph(), 1.0);
}

// ---- reduce motion ----

#[test]
fn reduce_motion_follows_the_device_until_the_switch_is_used() {
    let (db, mut st) = base(Look::Modern);
    assert!(!st.reduced_motion());
    st.set_system_reduced(true);
    assert!(st.reduced_motion(), "the device asks for it");
    st.toggle_reduce_motion(&db);
    assert!(!st.reduced_motion(), "the switch turned it off, over the device");
    assert!(db.load_settings().reduce_chosen && !db.load_settings().reduce_motion, "and it is kept");
    st.toggle_reduce_motion(&db);
    assert!(st.reduced_motion() && db.load_settings().reduce_motion);
    st.set_system_reduced(false);
    assert!(st.reduced_motion(), "a choice stands whatever the device says");
}

#[test]
fn reduced_springs_never_bounce_and_the_flag_reaches_them() {
    let (_db, mut st) = title(Look::Modern);
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    st.open_title_menu(TitleMenu::More);
    st.advance_motion_ms(0.0);
    assert!(st.motion.reduced);
    let mut peak = 0.0f32;
    for _ in 0..100 {
        st.advance_motion_ms(16.0);
        peak = peak.max(st.motion.menu.x);
    }
    assert!(peak <= 1.0 + 1e-4, "{peak}");
}

// ---- Classic, a mouse, idle ----

#[test]
fn classic_has_no_motion_anywhere() {
    let (db, mut st) = title(Look::Classic);
    st.open_title_menu(TitleMenu::More);
    assert!(!st.needs_scroll_frame());
    st.advance_motion_ms(100.0);
    assert!(!st.motion.moving());
    assert_eq!(st.motion.menu.x, 0.0);
    st.handle_back(&db);
    assert!(st.menu_ghost.is_none());
    let (db, mut st) = library(Look::Classic);
    let y = st.height - 60.0;
    tap(&mut st, &db, 300.0, y);
    assert!(!st.needs_scroll_frame());
}

#[test]
fn a_mouse_press_grows_glass_half_as_much_as_a_finger() {
    let (db, mut st) = base(Look::Modern);
    st.on_touch(0, 300.0, 200.0, 1000, &db);
    st.press_over = Some(false);
    st.desktop = false;
    st.advance_motion_ms(400.0);
    let finger = st.motion.scale[0].x - 1.0;
    let (db, mut st) = base(Look::Modern);
    st.desktop = true;
    st.on_touch(0, 300.0, 200.0, 1000, &db);
    st.press_over = Some(false);
    st.advance_motion_ms(400.0);
    let mouse = st.motion.scale[0].x - 1.0;
    assert!(finger > 0.02 && (mouse - finger * 0.5).abs() < 0.004, "finger {finger}, mouse {mouse}");
}

#[test]
fn idle_costs_nothing_once_everything_has_settled() {
    let (db, mut st) = library(Look::Modern);
    let d = st.density;
    let bar = st.nav_bar_rect();
    tap_rect(&mut st, &db, gp::bar_item(bar, 1, 5, d));
    run_to_rest(&mut st);
    assert!(!st.needs_scroll_frame() && !st.motion.moving());
}

// ---- opening and leaving a page ----

/// A phone Library, drawn once (so the app knows what page it is on).
fn library_seen(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = library(look);
    assert!(st.page_change_seen().is_none());
    (db, st)
}

#[test]
fn opening_a_title_starts_a_slide_forward_and_going_back_one_the_other_way() {
    let (db, mut st) = library_seen(Look::Modern);
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    let go = st.page_change_seen().expect("a slide starts");
    assert!(!go.back);
    assert_eq!(st.page_slide_now(1000.0).map(|s| s.new_dx), Some(1000.0), "the new page is still off to the right");
    run_to_rest(&mut st);
    assert!(st.page_slide_now(1000.0).is_none(), "settled: nothing is moving");
    st.handle_back(&db);
    let back = st.page_change_seen().expect("Back slides too");
    assert!(back.back);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    run_to_rest(&mut st);
    assert!(st.page_slide_now(1000.0).is_none());
}

#[test]
fn a_tap_while_a_page_is_sliding_acts_at_once_on_the_new_page() {
    let (db, mut st) = library_seen(Look::Modern);
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    st.page_change_seen();
    st.advance_motion_ms(60.0);
    assert!(st.page_slide_now(1000.0).is_some(), "still sliding");
    let back = st.back_rect().unwrap();
    tap_rect(&mut st, &db, back);
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "Back worked in the middle of the slide");
}

#[test]
fn the_reader_the_player_a_tab_switch_and_classic_do_not_slide() {
    let (db, mut st) = library_seen(Look::Modern);
    st.screen = Screen::Main(MainTab::History);
    assert!(st.page_change_seen().is_none(), "switching tabs has the bar's own mark");
    st.screen = Screen::Reader;
    assert!(st.page_change_seen().is_none());
    st.screen = Screen::Main(MainTab::Library);
    assert!(st.page_change_seen().is_none(), "coming back from the reader does not slide");
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    assert!(st.page_change_seen().is_some());
    let (db, mut st) = library_seen(Look::Classic);
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    assert!(st.page_change_seen().is_none(), "Classic has no motion");
}

#[test]
fn the_slide_comes_to_rest_and_idle_costs_nothing() {
    let (db, mut st) = library_seen(Look::Modern);
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    st.page_change_seen();
    assert!(st.needs_scroll_frame());
    run_to_rest(&mut st);
    assert!(!st.needs_scroll_frame());
}

#[test]
fn back_button_forms_in_place_while_a_page_opens_and_the_wide_pages_slide_too() {
    let (db, mut st) = library_seen(Look::Modern);
    assert_eq!(st.back_form(), 1.0);
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    st.page_change_seen();
    assert_eq!(st.back_form(), 0.0, "nothing of it yet");
    run_to_rest(&mut st);
    assert_eq!(st.back_form(), 1.0);
    // A wide window's Settings (one page) slides in from More like any other page.
    let (_db, mut st) = library_seen(Look::Modern);
    st.desktop = true;
    st.width = 1280.0 * st.density;
    st.set_window_width(st.width);
    st.screen = Screen::Main(MainTab::More);
    st.page_change_seen();
    st.screen = Screen::Settings;
    assert!(st.page_change_seen().is_some());
}

#[test]
fn the_mouse_light_on_a_menu_line_waits_for_the_glass_to_grow_under_it() {
    let (_db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    st.advance_motion_ms(0.0);
    let row = st.title_menu_rows()[1].0;
    assert_eq!(st.menu_light_gate(row), 0.0, "nothing grown yet");
    run_to_rest(&mut st);
    assert_eq!(st.menu_light_gate(row), 1.0);
    assert_eq!(st.menu_light_gate(Rect::new(1.0, 2.0, 3.0, 4.0)), 1.0, "other things are not gated");
}

// ---- sheets, dialogs and the message pill ----

#[test]
fn a_sheet_rises_with_the_menus_spring_and_goes_back_down_when_closed() {
    let (_db, mut st) = library(Look::Modern);
    assert_eq!(st.overlay_form(), 0.0);
    st.lib_sheet_open = true;
    assert!(st.needs_scroll_frame(), "a frame is due to start it");
    st.advance_motion_ms(16.0);
    let a = st.overlay_form();
    assert!(a > 0.0 && a < 1.0, "on its way: {a}");
    run_to_rest(&mut st);
    assert_eq!(st.overlay_form(), 1.0);
    st.lib_sheet_open = false;
    assert_eq!(st.overlay_form(), 1.0, "closing starts from the whole sheet");
    st.advance_motion_ms(16.0);
    assert!(st.overlay_form() < 1.0);
    run_to_rest(&mut st);
    assert_eq!(st.overlay_form(), 0.0);
    assert!(!st.needs_scroll_frame(), "idle again");
}

#[test]
fn every_kind_of_sheet_and_dialog_counts_as_open() {
    let (_db, mut st) = library(Look::Modern);
    assert!(!st.overlay_open());
    st.migrate_confirm = Some(Default::default());
    assert!(st.overlay_open());
    st.migrate_confirm = None;
    st.history_dialog = Some(ui_history::HistoryDialog { count: 1, title: "t".into(), text: "x".into() });
    assert!(st.overlay_open());
    st.history_dialog = None;
    st.addons.asking_delete = Some(crate::addons::Addon::NvidiaRtx);
    assert!(st.overlay_open());
    st.addons.asking_delete = None;
    assert!(!st.overlay_open());
}

#[test]
fn a_sheet_never_overshoots_in_reduced_motion_and_classic_has_none() {
    let (_db, mut st) = library(Look::Modern);
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    st.lib_sheet_open = true;
    let mut peak = 0.0f32;
    for _ in 0..120 {
        st.advance_motion_ms(16.0);
        peak = peak.max(st.overlay_form());
    }
    assert!(peak <= 1.0001, "no bounce: {peak}");
    let (_db, mut st) = library(Look::Classic);
    st.lib_sheet_open = true;
    st.advance_motion_ms(0.0);
    assert!(!st.needs_scroll_frame());
}

#[test]
fn the_message_pill_forms_and_leaves_without_a_bounce() {
    let (_db, mut st) = library(Look::Modern);
    assert_eq!(st.toast_form(), 0.0);
    st.toast("Copied");
    st.advance_motion_ms(0.0);
    let mut last = 0.0;
    let mut peak = 0.0f32;
    for _ in 0..90 {
        st.advance_motion_ms(16.0);
        let f = st.toast_form();
        assert!(f + 1e-4 >= last, "it only grows while it comes in");
        last = f;
        peak = peak.max(f);
    }
    assert!(peak <= 1.0 + 1e-4 && (st.toast_form() - 1.0).abs() < 1e-3, "whole, no bounce ({peak})");
    st.toast_until = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
    st.advance_motion_ms(16.0);
    assert!(st.toast_form() < 1.0, "leaving");
    for _ in 0..90 {
        st.advance_motion_ms(16.0);
    }
    assert_eq!(st.toast_form(), 0.0);
    assert!(!st.needs_scroll_frame());
}
