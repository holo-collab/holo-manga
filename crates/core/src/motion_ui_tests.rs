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
    // The menu stands open at once (it used to stay at button size: invisible).
    assert_eq!(st.motion.menu.x, 1.0);
    st.handle_back(&db);
    assert!(st.menu_ghost.is_none());
    let (db, mut st) = library(Look::Classic);
    st.bar_seen = true;
    let bar = st.nav_bar_rect();
    let d = st.density;
    tap_rect(&mut st, &db, gp::bar_item(bar, 2, 5, d));
    st.advance_motion_ms(16.0);
    assert!(st.tab_mark_travelling(), "Classic navbar glides between tabs");
    assert!(st.needs_scroll_frame(), "Classic keeps ticking until tab_x settles");
    run_to_rest(&mut st);
    assert_eq!(st.tab_mark_place(), 2.0);
    assert!(!st.tab_mark_travelling());
}

#[test]
fn scrubbing_navbar_and_media_switch_works_in_frosted_off_and_classic() {
    for (look, frosted, label) in [
        (Look::Modern, false, "Modern Frosted OFF"),
        (Look::Classic, true, "Classic Frosted ON"),
        (Look::Classic, false, "Classic Frosted OFF"),
    ] {
        let (db, mut st) = library(look);
        st.settings.frosted_glass = frosted;
        let bar = st.nav_bar_rect();
        let d = st.density;
        let tab0 = gp::bar_item(bar, 0, MainTab::ALL.len(), d);
        let tab2 = gp::bar_item(bar, 2, MainTab::ALL.len(), d);
        let y = bar.y + bar.h * 0.5;
        let x0 = tab0.x + tab0.w * 0.5;
        let x2 = tab2.x + tab2.w * 0.5;

        st.on_touch(0, x0, y, 0, &db);
        assert!(st.nav_drag_active, "{label}: touching nav bar starts scrub");
        let mut t = 16u64;
        for step in 1..=8 {
            let f = step as f32 / 8.0;
            st.on_touch(1, x0 + (x2 - x0) * f, y, t, &db);
            st.advance_motion_ms(16.0);
            t += 16;
        }
        assert!(st.nav_drag_scrubbed, "{label}: nav drag scrubbed");
        assert!(st.tab_mark_place() > 1.0 && st.tab_mark_place() < 2.2, "{label}: mark follows finger: {}", st.tab_mark_place());
        st.on_touch(2, x2, y, t, &db);
        assert_eq!(st.screen, Screen::Main(MainTab::ALL[2]), "{label}: release selects tab 2");
        run_to_rest(&mut st);
        assert_eq!(st.tab_mark_place(), 2.0);

        // Segmented Manga | Anime | Novels switch also scrubs and glides.
        let p = st.media_switch_rect();
        let sy = p.y + p.h * 0.5;
        let sx0 = p.x + p.w * 0.16;
        let sx1 = p.x + p.w * 0.50;
        st.on_touch(0, sx0, sy, 0, &db);
        assert!(st.seg_drag_active, "{label}: touching media switch starts scrub");
        let mut t2 = 16u64;
        for step in 1..=6 {
            let f = step as f32 / 6.0;
            st.on_touch(1, sx0 + (sx1 - sx0) * f, sy, t2, &db);
            st.advance_motion_ms(16.0);
            t2 += 16;
        }
        assert!(st.seg_drag_scrubbed, "{label}: media switch scrubbed");
        assert!(st.seg_drag_place.unwrap_or(0.0) > 0.6, "{label}: switch follows finger");
        st.on_touch(2, sx1, sy, t2, &db);
        assert_eq!(st.media_kind(), crate::model::MediaKind::Anime, "{label}: release switches to Anime");
    }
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
fn page_changes_start_motion_only_when_reduce_motion_is_off() {
    let routes = [
        (Screen::Main(MainTab::Library), Screen::Main(MainTab::History), false),
        (Screen::Main(MainTab::More), Screen::Settings, false),
        (Screen::Settings, Screen::SettingsSub(SettingsSection::Appearance), false),
        (Screen::Main(MainTab::Browse), Screen::SourceBrowse, false),
        (Screen::SourceBrowse, Screen::MangaDetail, false),
        (Screen::SettingsSub(SettingsSection::Appearance), Screen::Settings, true),
        (Screen::Settings, Screen::Main(MainTab::More), true),
        (Screen::MangaDetail, Screen::SourceBrowse, true),
        (Screen::SourceBrowse, Screen::Main(MainTab::Browse), true),
    ];
    for reduced in [true, false] {
        for (from, to, back) in routes.iter().cloned() {
            let (db, mut st) = library(Look::Modern);
            st.settings.reduce_chosen = true;
            st.settings.reduce_motion = reduced;
            // Keep unrelated bar motion out of the page transition's idle check.
            st.bar_seen = false;
            st.screen = from.clone();
            st.page_change_seen();
            run_to_rest(&mut st);
            let tab = match to { Screen::Main(tab) if matches!(from, Screen::Main(_)) => Some(tab), _ => None };
            if let Some(tab) = tab {
                st.switch_main_tab(tab, &db);
            } else {
                st.screen = to.clone();
            }
            st.page_back_hint = back;
            st.aim_motion();
            let go = st.page_change_seen();
            if reduced {
                assert!(go.is_none(), "{from:?} to {to:?}");
                assert!(!st.motion.page.is_moving());
                assert!(!st.motion.tab_enter.is_moving());
                assert!(st.page_slide_now(W).is_none());
                assert_eq!(st.page_change_progress(), 1.0);
                assert_eq!(st.back_form(), 1.0);
                assert!(!st.needs_scroll_frame(), "{from:?} to {to:?} is idle immediately");
            } else {
                if tab.is_none() {
                    assert_eq!(go.expect("navigation starts").back, back);
                    assert!(st.motion.page.is_moving());
                } else {
                    assert!(st.motion.tab_enter.is_moving());
                }
                assert!(st.page_slide_now(W).is_some());
                assert!(st.needs_scroll_frame());
            }
        }
    }
}

#[test]
fn enabling_reduce_motion_stops_an_active_page_transition() {
    for system in [false, true] {
        let (db, mut st) = library_seen(Look::Modern);
        st.screen = Screen::Settings;
        // Settle the tab mark before testing cancellation of the page alone.
        run_to_rest(&mut st);
        st.page_change_seen().expect("page transition starts");
        st.advance_motion_ms(60.0);
        if system {
            st.set_system_reduced(true);
        } else {
            st.toggle_reduce_motion(&db);
        }
        assert!(st.page_slide_now(W).is_none());
        assert_eq!(st.back_form(), 1.0);
        assert_eq!(st.page_change_progress(), 1.0);
        assert!(!st.motion.page.is_moving());
        assert!(!st.needs_scroll_frame());
        st.screen = Screen::SettingsSub(SettingsSection::Appearance);
        assert!(st.page_change_seen().is_none());
        assert!(!st.needs_scroll_frame());
        if system {
            st.set_system_reduced(false);
        } else {
            st.toggle_reduce_motion(&db);
        }
        assert!(st.page_slide_now(W).is_none(), "old motion does not resume");
        st.screen = Screen::Settings;
        assert!(st.page_change_seen().is_some(), "new navigation animates again");
    }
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
fn the_reader_the_player_and_classic_do_not_slide() {
    let (db, mut st) = library_seen(Look::Modern);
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
fn phone_tabs_share_an_enter_curve_and_slide_from_the_starting_tabs_side() {
    let (db, mut st) = library_seen(Look::Modern);
    let mut reference = None;
    let idx = |t: MainTab| MainTab::ALL.iter().position(|x| *x == t).unwrap();
    for from in MainTab::ALL {
        for to in MainTab::ALL.into_iter().filter(|t| *t != from) {
            let from_right = idx(from) > idx(to);
            st.switch_main_tab(from, &db);
            st.page_change_seen();
            run_to_rest(&mut st);
            st.scroll_y = 300.0;
            st.switch_main_tab(to, &db);
            st.page_change_seen();
            let first = st.page_slide_now(W).expect("tab enter starts on the first frame");
            assert!(first.new_a > 0.0, "content is visible immediately");
            let want_start = if from_right { W } else { -W };
            assert!((first.new_dx - want_start).abs() < 0.01, "{from:?} -> {to:?}: start dx {} != {want_start}", first.new_dx);
            assert_eq!(first.old_dx, 0.0);
            assert_eq!(st.back_form(), 1.0);
            let mut curve = Vec::new();
            let mut saw_mid = false;
            while let Some(frame) = st.page_slide_now(W) {
                if curve.len() >= 2 && frame.new_dx.abs() > 1.0 && frame.new_dx.abs() < W - 1.0 {
                    saw_mid = true;
                    if from_right {
                        assert!(frame.new_dx > 0.0 && frame.new_dx < W && frame.old_dx < 0.0 && frame.old_dx > -W, "{from:?} -> {to:?}: {frame:?}");
                    } else {
                        assert!(frame.new_dx < 0.0 && frame.new_dx > -W && frame.old_dx > 0.0 && frame.old_dx < W, "{from:?} -> {to:?}: {frame:?}");
                    }
                }
                curve.push((frame.new_dx.abs(), frame.old_dx.abs(), frame.new_a, frame.old_a));
                st.advance_motion_ms(16.0);
                assert!(curve.len() < 600);
            }
            assert!(saw_mid, "{from:?} -> {to:?}: never saw intermediate slide");
            assert_eq!(reference.get_or_insert_with(|| curve.clone()), &curve);
            run_to_rest(&mut st);
            assert!(!st.needs_scroll_frame());
            st.switch_main_tab(from, &db);
            st.page_change_seen();
            assert_eq!(st.scroll_y, 300.0, "{from:?} keeps its place before motion advances");
            assert!(!st.library.is_empty(), "loaded content stays available");
            run_to_rest(&mut st);
        }
    }
}

#[test]
fn every_phone_tab_is_instant_in_classic_or_with_reduce_motion() {
    for (look, reduced) in [(Look::Classic, false), (Look::Modern, true)] {
        let (db, mut st) = library_seen(look);
        st.settings.reduce_chosen = true;
        st.settings.reduce_motion = reduced;
        for to in MainTab::ALL.into_iter().cycle().skip(1).take(MainTab::ALL.len()) {
            st.switch_main_tab(to, &db);
            st.page_change_seen();
            assert!(st.page_slide_now(W).is_none(), "{look:?} {to:?}");
            run_to_rest(&mut st);
            assert!(!st.needs_scroll_frame());
        }
    }
}

#[test]
fn phone_tab_enter_uses_elapsed_time_at_both_refresh_rates() {
    for to in MainTab::ALL {
        let sample = |hz: u32| {
            let (db, mut st) = library_seen(Look::Modern);
            let from = if to == MainTab::Library { MainTab::More } else { MainTab::Library };
            st.switch_main_tab(from, &db);
            st.page_change_seen();
            run_to_rest(&mut st);
            st.switch_main_tab(to, &db);
            st.page_change_seen();
            let mut samples = Vec::new();
            for frame in 1..=hz {
                st.advance_motion_ms(1000.0 / hz as f32);
                if frame % (hz / 20) == 0 {
                    samples.push(st.page_slide_now(W).map(|s| (s.new_dx, s.new_a)));
                }
            }
            assert!(!st.needs_scroll_frame());
            samples
        };
        let (a, b) = (sample(60), sample(120));
        for (a, b) in a.into_iter().zip(b) {
            match (a, b) {
                (Some((dx_a, a_a)), Some((dx_b, a_b))) => {
                    assert!((dx_a - dx_b).abs() < 0.01, "dx mismatch: {dx_a} vs {dx_b}");
                    assert!((a_a - a_b).abs() < 0.00001, "alpha mismatch: {a_a} vs {a_b}");
                }
                (None, None) => {},
                other => panic!("{to:?} has a different duration: {other:?}"),
            }
        }
    }
}

#[test]
fn a_kept_phone_tab_enters_with_its_loaded_page_and_no_navigation_slide() {
    let (db, mut st) = library_seen(Look::Modern);
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    st.page_change_seen();
    st.detail_loading = false;
    st.scroll_y = 310.0;
    let chapters: Vec<_> = st.detail_chapters.iter().map(|c| (c.id, c.url.clone())).collect();
    st.switch_main_tab(MainTab::More, &db);
    st.page_change_seen();
    st.cmds.clear();
    st.switch_main_tab(MainTab::Library, &db);
    assert!(st.page_change_seen().is_none(), "the tab entrance replaces the navigation slide");
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.scroll_y, 310.0);
    assert_eq!(st.detail_chapters.iter().map(|c| (c.id, c.url.clone())).collect::<Vec<_>>(), chapters);
    assert!(!st.detail_loading);
    assert!(st.page_slide_now(W).unwrap().new_a > 0.0);
    assert!(!st.motion.page.is_moving());
    assert!(st.cmds.is_empty(), "entering asks for nothing");
    run_to_rest(&mut st);
    assert_eq!(st.scroll_y, 310.0);
    assert!(st.cmds.is_empty(), "animation asks for nothing");
}

#[test]
fn phone_tab_motion_restarts_on_another_tab_and_stops_for_reduce_motion() {
    let (db, mut st) = library_seen(Look::Modern);
    st.switch_main_tab(MainTab::Browse, &db);
    let first = st.page_slide_now(W).unwrap();
    assert_eq!(first.new_dx, -W);
    st.advance_motion_ms(80.0);
    let mid = st.page_slide_now(W).unwrap();
    assert!(mid.new_a > first.new_a && mid.new_dx > -W && mid.new_dx < 0.0);
    st.switch_main_tab(MainTab::More, &db);
    let second = st.page_slide_now(W).unwrap();
    assert_eq!((second.new_dx, second.new_a), (-W, first.new_a));
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.page_slide_now(W).unwrap().new_dx, W);
    st.set_system_reduced(true);
    assert!(st.page_slide_now(W).is_none());
    st.advance_motion_ms(0.0);
    assert!(!st.motion.tab_enter.is_moving());
    run_to_rest(&mut st);
    assert!(!st.needs_scroll_frame());
}

#[test]
fn tab_entry_does_not_change_unfolded_wide_or_big_navigation() {
    for mode in 0..2 {
        let (db, mut st) = library_seen(Look::Modern);
        match mode {
            0 => st.set_window_width(700.0 * st.density),
            _ => st.big.on = true,
        }
        for to in MainTab::ALL.into_iter().skip(1) {
            st.switch_main_tab(to, &db);
            st.page_change_seen();
            assert!(st.page_slide_now(W).is_none());
        }
    }
    // Desktop Modern animates both tab entry and the glass sidebar's sliding active capsule.
    let (db, mut st) = library_seen(Look::Modern);
    st.desktop = true;
    st.width = 1280.0 * st.density;
    st.height = 800.0 * st.density;
    st.set_window_width(st.width);
    st.fit_frame();
    st.bar_seen = true;
    st.advance_motion_ms(1000.0);
    st.switch_main_tab(MainTab::Browse, &db);
    st.page_change_seen();
    assert!(st.page_slide_now(st.width).is_some(), "desktop Modern slides on tab switch");
    st.advance_motion_ms(40.0);
    let place = st.tab_mark_place();
    assert!(place > 0.0 && place < 3.0, "desktop glass sidebar capsule springs smoothly toward Browse: {place}");
    assert!(st.tab_mark_lifting(), "desktop glass sidebar lifts lens while travelling");
    run_to_rest(&mut st);
    assert!((st.tab_mark_place() - 3.0).abs() < 0.01);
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
fn back_button_forms_in_place_while_a_page_opens_on_mobile_and_desktop() {
    for desktop in [false, true] {
        let (db, mut st) = library_seen(Look::Modern);
        if desktop {
            st.desktop = true;
            st.width = 1280.0 * st.density;
            st.set_window_width(st.width);
            st.fit_frame();
            st.page_change_seen();
        }
        assert_eq!(st.back_form(), 1.0);
        let m = st.library[0].clone();
        st.open_manga_detail(m, &db);
        st.page_change_seen();
        assert_eq!(st.back_form(), 0.0, "desktop={desktop}: nothing of it yet");
        run_to_rest(&mut st);
        assert_eq!(st.back_form(), 1.0);
    }
}

#[test]
fn the_mouse_light_on_a_menu_line_is_never_outside_the_glass_opening_or_closing() {
    for wide in [false, true] {
        let (_db, mut st) = title(Look::Modern);
        if wide {
            st.desktop = true;
            st.width = 1280.0 * st.density;
            st.height = 800.0 * st.density;
            st.set_window_width(st.width);
        }
        st.open_title_menu(TitleMenu::More);
        st.advance_motion_ms(0.0);
        let rows: Vec<Rect> = st.title_menu_rows().iter().map(|(r, _)| *r).collect();
        let mut lit_at_rest = false;
        for phase in 0..2 {
            for step in 0..60 {
                let Some(v) = st.title_menu_view() else { break };
                let sh = st.title_menu_shape(&v);
                for r in &rows {
                    let (moved, a) = st.menu_light(*r);
                    if a > 0.0 {
                        assert!(moved.x >= sh.x - 0.01 && moved.y >= sh.y - 0.01 && moved.x + moved.w <= sh.x + sh.w + 0.01 && moved.y + moved.h <= sh.y + sh.h + 0.01,
                            "wide {wide} phase {phase} step {step}: light {moved:?} outside glass {sh:?}");
                        lit_at_rest = true;
                    }
                }
                st.advance_motion_ms(10.0);
            }
            if phase == 0 {
                run_to_rest(&mut st);
                st.close_title_menu_animated();
            }
        }
        assert!(lit_at_rest, "the light does show once the line is inside");
        let (_db, mut st2) = title(Look::Modern);
        if wide {
            st2.desktop = true;
            st2.width = 1280.0 * st2.density;
            st2.height = 800.0 * st2.density;
            st2.set_window_width(st2.width);
        }
        st2.open_title_menu(TitleMenu::More);
        st2.advance_motion_ms(0.0);
        let first = st2.title_menu_rows()[0].0;
        // At 30 and 60 ms of the opening none of it shows yet (both mobile and desktop Modern).
        for ms in [30.0, 30.0] {
            st2.advance_motion_ms(ms);
            assert_eq!(st2.menu_light(first).1, 0.0);
        }
    }
}

#[test]
fn other_things_are_not_changed_by_the_menu_light() {
    let (_db, mut st) = title(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    st.advance_motion_ms(0.0);
    let r = Rect::new(1.0, 2.0, 3.0, 4.0);
    assert_eq!(st.menu_light(r), (r, 1.0));
}

#[test]
fn on_a_wide_window_the_light_under_the_mouse_is_the_menu_line_moved_by_the_side_panel() {
    let (_db, mut st) = title(Look::Modern);
    st.desktop = true;
    st.width = 1280.0 * st.density;
    st.height = 800.0 * st.density;
    st.set_window_width(st.width);
    st.open_title_menu(TitleMenu::More);
    st.advance_motion_ms(0.0);
    let row = st.title_menu_rows()[0].0;
    let shift = st.frame_shift();
    assert!(shift > 0.0, "the side panel is there");
    st.on_pointer_hover(row.x + shift + row.w * 0.5, row.y + row.h * 0.5, 0);
    let lit = st.hover.expect("the line is a spot").0.rect;
    let (page_rect, gate) = st.menu_light(Rect::new(lit.x - shift, lit.y, lit.w, lit.h));
    assert_eq!(gate, 0.0, "desktop menu starts animating from its anchor before lines appear");
    run_to_rest(&mut st);
    let (page_rect_settled, gate_settled) = st.menu_light(Rect::new(lit.x - shift, lit.y, lit.w, lit.h));
    assert_eq!(gate_settled, 1.0, "settled desktop menu has full light");
    assert_eq!(page_rect_settled, row);
    let _ = page_rect;
}

#[test]
fn no_light_on_a_page_that_is_still_sliding_but_the_controls_that_stay_are_lit_throughout() {
    for desktop in [false, true] {
        let (db, mut st) = library_seen(Look::Modern);
        if desktop {
            st.desktop = true;
            st.width = 1280.0 * st.density;
            st.set_window_width(st.width);
        } else {
            st.unfolded_rail = true;
            st.set_window_width(900.0 * st.density);
        }
        st.fit_frame();
        st.page_change_seen();
        let m = st.library[0].clone();
        st.open_manga_detail(m, &db);
        st.page_change_seen();
        st.detail_loading = false;
        st.advance_motion_ms(40.0);
        assert!(st.page_slide_now(st.width).is_some(), "desktop={desktop}: still sliding");
        let shift = st.frame_shift();
        let row = st.detail_row_rect(0).expect("a chapter row");
        let on_row = Rect::new(row.x + shift, row.y, row.w, row.h);
        assert!(!st.hover_light_allowed(on_row), "desktop={desktop}: a row of the moving page is not lit");
        let back = st.back_rect().unwrap();
        assert!(st.hover_light_allowed(Rect::new(back.x + shift, back.y, back.w, back.h)), "desktop={desktop}: Back stays still and is lit");
        assert!(st.hover_light_allowed(Rect::new(10.0, 300.0, 100.0, 40.0)) || st.side_frame() == 0.0, "the side panel is lit");
        run_to_rest(&mut st);
        assert!(st.hover_light_allowed(on_row), "desktop={desktop}: once it has settled the row can be lit");
    }
}

#[test]
fn no_light_on_the_lines_of_a_sheet_that_is_still_rising() {
    // A Modern dialog still forms (Classic's rising sheet is the other case).
    let (_db, mut st) = library(Look::Modern);
    st.history_dialog = Some(ui_history::HistoryDialog { count: 3, title: "Clear history".into(), text: "Remove all of it?".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
    st.advance_motion_ms(30.0);
    assert!(st.overlay_form() < 0.999);
    let line = Rect::new(100.0, st.height - 300.0, 600.0, 100.0);
    assert!(!st.hover_light_allowed(line));
    run_to_rest(&mut st);
    assert!(st.hover_light_allowed(line));
}

// ---- inline search: a glass field that grows out of the search button ----

/// The Library's search button (the header capsule's first control).
fn search_button(st: &AppState) -> Rect {
    st.header_rects().boxes[0]
}

fn open_search_by_tap(st: &mut AppState, db: &MangaDb) {
    let b = search_button(st);
    tap_rect(st, db, b);
    assert!(st.search_active, "the tap opened the search");
}

#[test]
fn the_search_field_is_one_glass_capsule_from_back_to_the_cross_with_the_typing_box_inside_it() {
    let (_db, mut st) = base(Look::Modern);
    st.settings.frosted_glass = true;
    let f = st.inline_field_rect().expect("a glass field in Modern with Frosted glass on");
    let d = 3.0;
    assert_eq!((f.x, f.x + f.w), (st.content_left() + 16.0 * d, st.content_left() + st.content_width() - 16.0 * d));
    assert_eq!(f.h, 44.0 * d);
    st.open_inline_search(String::new(), "Search...");
    let Some(AppCmd::ShowInlineSearch { left_px, right_px, .. }) = st.cmds.iter().rev().find(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. })).cloned() else { panic!("no box") };
    assert!(left_px as f32 >= f.x + 22.0 * d && (st.width - right_px as f32) <= f.x + f.w - 22.0 * d, "the box sits inside the field's rounded ends");
    st.settings.frosted_glass = false;
    assert_eq!(st.inline_field_rect(), Some(f), "Frosted glass off: the same field in the same place");
    let (_db2, classic) = base(Look::Classic);
    assert_eq!(classic.inline_field_rect(), Some(f), "Classic has the same field in the same place");
}

#[test]
fn a_tap_on_the_search_button_grows_the_field_out_of_it_and_back_shrinks_it_into_it() {
    let (db, mut st) = base(Look::Modern);
    st.settings.frosted_glass = true;
    let btn = search_button(&st);
    assert_eq!(st.search_morph(), 0.0);
    open_search_by_tap(&mut st, &db);
    assert_eq!(st.search_from, Some(btn), "it grows from the button's own place");
    st.advance_motion_ms(16.0);
    assert!(st.search_morph() < 0.5, "it starts at the button, not as a finished header: {}", st.search_morph());
    st.advance_motion_ms(120.0);
    let mid = st.search_morph();
    assert!(mid > 0.05 && mid < 0.95, "on its way: {mid}");
    assert!(st.needs_scroll_frame(), "the host keeps drawing while it grows");
    st.advance_motion_ms(1500.0);
    assert!((st.search_morph() - 1.0).abs() < 0.001);
    // Back: the field shrinks into the button.
    let cl = st.content_left();
    tap(&mut st, &db, cl + 30.0, 100.0);
    assert!(!st.search_active, "Back closed it");
    st.advance_motion_ms(120.0);
    let mid = st.search_morph();
    assert!(mid > 0.05 && mid < 0.95, "shrinking, not gone at once: {mid}");
    st.advance_motion_ms(1500.0);
    assert_eq!(st.search_morph(), 0.0);
    assert!(!st.needs_scroll_frame(), "nothing runs at rest");
}

fn box_shown(st: &AppState) -> bool {
    st.cmds.iter().any(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. }))
}

#[test]
fn the_typing_box_and_keyboard_come_when_the_field_has_mostly_grown_not_before() {
    let (db, mut st) = base(Look::Modern);
    st.settings.frosted_glass = true;
    st.cmds.clear();
    open_search_by_tap(&mut st, &db);
    assert!(!box_shown(&st), "the native box would sit over the growing field at its final place");
    st.advance_motion_ms(16.0);
    assert!(!box_shown(&st));
    for _ in 0..25 {
        st.advance_motion_ms(16.0);
    }
    assert!(box_shown(&st), "it comes once the field is most of the way");
    let n = st.cmds.iter().filter(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. })).count();
    st.advance_motion_ms(1000.0);
    assert_eq!(st.cmds.iter().filter(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. })).count(), n, "once only");
    // Opened with the same tap and closed again before it came: nothing is shown late.
    let (db, mut st) = base(Look::Modern);
    st.settings.frosted_glass = true;
    st.cmds.clear();
    open_search_by_tap(&mut st, &db);
    let cl = st.content_left();
    tap(&mut st, &db, cl + 30.0, 100.0);
    for _ in 0..60 {
        st.advance_motion_ms(16.0);
    }
    assert!(!box_shown(&st), "closed before it came: it never shows");
    // A programmatic open (no finger on a button) shows it at once, as before.
    let (_db, mut st) = base(Look::Modern);
    st.cmds.clear();
    st.open_inline_search(String::new(), "Search...");
    assert!(box_shown(&st));
}

#[test]
fn leaving_the_page_with_the_search_open_or_arriving_with_one_applied_has_no_growth() {
    let (db, mut st) = base(Look::Modern);
    st.settings.frosted_glass = true;
    open_search_by_tap(&mut st, &db);
    st.advance_motion_ms(1500.0);
    st.switch_main_tab(MainTab::Updates, &db);
    st.advance_motion_ms(16.0);
    assert!(!st.search_active);
    assert_eq!(st.search_morph(), 0.0, "no shrinking field over another page's header");
    st.library_query = "x".into();
    st.switch_main_tab(MainTab::Library, &db);
    st.advance_motion_ms(16.0);
    assert!(st.search_active, "arrives with its search applied");
    assert_eq!(st.search_morph(), 1.0, "already whole");
}

#[test]
fn classic_and_frosted_glass_off_have_no_search_motion() {
    for (look, frosted) in [(Look::Classic, true), (Look::Modern, false)] {
        let (db, mut st) = base(look);
        st.settings.frosted_glass = frosted;
        st.open_inline_search(String::new(), "Search...");
        st.advance_motion_ms(16.0);
        assert_eq!(st.search_morph(), 1.0, "{look:?}: the header is simply there");
        let _ = &db;
    }
}

// ---- an unfolded phone (580 dp and over, not a computer) ----

/// A phone (not a computer) `w_dp` wide at 3x on a main page.
fn unfolded(look: Look, w_dp: f32) -> (MangaDb, AppState) {
    let (db, mut st) = base(look);
    // These are the tests of layout A, the phone's own layout with the floating bar; B (the
    // glass rail) is in `unfolded_rail_tests`.
    st.unfolded_rail = false;
    st.set_window_width(w_dp * 3.0);
    st.fit_frame();
    (db, st)
}

#[test]
fn an_unfolded_phone_in_modern_gets_the_glass_pages_and_the_floating_bar_like_a_narrow_computer_window() {
    for w in [580.0, 700.0, 840.0, 899.0] {
        let (_db, st) = unfolded(Look::Modern, w);
        assert!(st.is_unfolded_wide(), "{w} dp is the unfolded width");
        assert!(!st.use_nav_rail(), "{w}: no flat side rail in Modern");
        assert!(st.glass_page() && st.floating_bar(), "{w}: the glass pages and the floating bar");
        assert_eq!(st.nav_rail_width(), 0.0);
    }
}

#[test]
fn classic_and_a_big_tablet_keep_their_rail_and_a_narrow_phone_its_bar() {
    let (_db, st) = unfolded(Look::Classic, 700.0);
    let (_db, m) = unfolded(Look::Modern, 700.0);
    assert_eq!((st.use_nav_rail(), st.glass_page()), (m.use_nav_rail(), m.glass_page()), "Classic has the same rail or bar as Modern");
    let (_db, st) = unfolded(Look::Modern, 1000.0);
    assert!(st.use_nav_rail(), "a tablet of 900 dp and over keeps the rail");
    let (_db, st) = unfolded(Look::Modern, 400.0);
    assert!(!st.use_nav_rail() && st.floating_bar(), "an ordinary phone");
}

#[test]
fn crossing_the_limit_between_the_bar_and_the_rail_keeps_the_page_and_its_search() {
    let (db, mut st) = unfolded(Look::Modern, 700.0);
    st.switch_main_tab(MainTab::History, &db);
    st.history_query = "frieren".into();
    for w in [950.0, 700.0, 950.0, 600.0] {
        st.set_window_width(w * 3.0);
        st.advance_motion_ms(16.0);
        assert_eq!(st.screen, Screen::Main(MainTab::History), "{w}: still on History");
        assert_eq!(st.history_query, "frieren", "{w}: its search is kept");
    }
}

#[test]
fn scrubbing_the_glass_nav_bar_lifts_follows_the_finger_without_scrolling_and_selects_on_release() {
    let (db, mut st) = library(Look::Modern);
    st.max_scroll = 800.0;
    let bar = st.nav_bar_rect();
    let d = st.density;
    let tab0 = gp::bar_item(bar, 0, MainTab::ALL.len(), d);
    let tab2 = gp::bar_item(bar, 2, MainTab::ALL.len(), d);
    let y = bar.y + bar.h * 0.5;
    let x0 = tab0.x + tab0.w * 0.5;
    let x2 = tab2.x + tab2.w * 0.5;

    st.on_touch(0, x0, y, 0, &db);
    assert!(st.nav_drag_active, "touching the glass nav bar starts nav drag");
    assert!(st.tab_mark_travelling(), "finger down on bar immediately lifts the lens");

    let mut t = 16u64;
    for step in 1..=10 {
        let f = step as f32 / 10.0;
        let x = x0 + (x2 - x0) * f;
        st.on_touch(1, x, y - 12.0 * d, t, &db);
        st.advance_motion_ms(16.0);
        t += 16;
    }
    assert!(st.nav_drag_scrubbed);
    assert_eq!(st.scroll_y, 0.0, "dragging vertically slightly on the bar must not scroll the page");
    assert!(st.tab_mark_place() > 1.2 && st.tab_mark_place() < 2.2, "mark follows finger partway to tab 2: {}", st.tab_mark_place());

    st.on_touch(2, x2, y, t, &db);
    assert!(!st.nav_drag_active);
    assert_eq!(st.screen, Screen::Main(MainTab::ALL[2]), "release activates the column under the finger");
    run_to_rest(&mut st);
    assert_eq!(st.tab_mark_place(), 2.0);
}

#[test]
fn scrubbing_the_glass_rail_lifts_follows_the_finger_vertically_and_selects_on_release() {
    let (db, mut st) = library(Look::Modern);
    st.unfolded_rail = true;
    st.set_window_width(900.0 * st.density);
    st.fit_frame();
    assert!(st.rail_glass(), "wide touch layout shows the glass rail");
    let d = st.density;
    let r0 = st.rail_tab_rect(0);
    let r3 = st.rail_tab_rect(3);
    let x = r0.x + r0.w * 0.5;
    let y0 = r0.y + r0.h * 0.5;
    let y3 = r3.y + r3.h * 0.5;

    st.on_touch(0, x, y0, 0, &db);
    assert!(st.nav_drag_active, "touching the glass rail lifts the lens");
    assert!(st.tab_mark_travelling());

    let mut t = 16u64;
    for step in 1..=10 {
        let f = step as f32 / 10.0;
        let y = y0 + (y3 - y0) * f;
        st.on_touch(1, x + 4.0 * d, y, t, &db);
        st.advance_motion_ms(16.0);
        t += 16;
    }
    assert!(st.nav_drag_scrubbed);
    assert!(st.tab_mark_place() > 1.8 && st.tab_mark_place() < 3.2, "mark follows finger down rail: {}", st.tab_mark_place());

    st.on_touch(2, x, y3, t, &db);
    assert!(!st.nav_drag_active);
    assert_eq!(st.screen, Screen::Main(MainTab::ALL[3]), "release switches to tab 3 on rail");
    run_to_rest(&mut st);
    assert_eq!(st.tab_mark_place(), 3.0);
}

#[test]
fn scrubbing_the_top_media_switch_lifts_tracks_finger_without_page_swipe_and_selects_on_release() {
    let (db, mut st) = library(Look::Modern);
    assert_eq!(st.media_kind(), crate::model::MediaKind::Manga);
    let p = st.media_switch_rect();
    let y = p.y + p.h * 0.5;
    let x0 = p.x + p.w * 0.25;
    let x1 = p.x + p.w * 0.75;

    st.on_touch(0, x0, y, 0, &db);
    assert!(st.seg_drag_active, "touching top Manga/Anime switch starts seg drag");
    assert_eq!(st.pressed, None, "frosted glass media switch lifts its own lens without flat press wash");

    let mut t = 16u64;
    for step in 1..=8 {
        let f = step as f32 / 8.0;
        let x = x0 + (x1 - x0) * f;
        st.on_touch(1, x, y, t, &db);
        st.advance_motion_ms(16.0);
        t += 16;
    }
    assert!(st.seg_drag_scrubbed);
    assert!(st.media_swipe.is_none(), "dragging the switch must not trigger page media swipe");
    let place = st.seg_drag_place.expect("seg_drag_place follows horizontal drag");
    assert!(place > 0.7, "dragged over Anime side: {place}");

    st.on_touch(2, x1, y, t, &db);
    assert!(!st.seg_drag_active);
    assert_eq!(st.media_kind(), crate::model::MediaKind::Novel, "releasing on right side selects Novel");
}

#[test]
fn scrubbing_source_browse_popular_latest_lifts_switches_feed_and_ignores_filter() {
    let (db, mut st) = library(Look::Modern);
    let src = crate::model::SourceInfo {
        id: 42,
        name: "TestSite".into(),
        lang: "en".into(),
        supports_latest: true,
        ..Default::default()
    };
    st.sources = vec![src.clone()];
    st.active_source = Some(src);
    st.screen = Screen::SourceBrowse;
    st.set_browse_feed(BrowseFeed::Popular, String::new());
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.browse_feed, BrowseFeed::Popular);

    let (pop, lat, filter) = st.browse_bar_parts();
    assert!(lat.w > 0.0);

    // Touching Filter must NOT start segmented scrubbing.
    st.on_touch(0, filter.x + filter.w * 0.5, filter.y + filter.h * 0.5, 0, &db);
    assert!(!st.seg_drag_active, "Filter is an action button, not a scrubbable feed tab");
    st.on_touch(3, 0.0, 0.0, 16, &db);

    // Dragging Popular -> Latest lifts, tracks 1:1, does not scroll, and switches on release.
    st.max_scroll = 600.0;
    let y = pop.y + pop.h * 0.5;
    let x0 = pop.x + pop.w * 0.5;
    let x1 = lat.x + lat.w * 0.5;
    st.on_touch(0, x0, y, 100, &db);
    assert!(st.seg_drag_active);
    assert_eq!(st.seg_drag_kind, Some(SegDragKind::SourceFeed));
    assert_eq!(st.pressed, None);

    let mut t = 116u64;
    for step in 1..=8 {
        let x = x0 + (x1 - x0) * (step as f32 / 8.0);
        st.on_touch(1, x, y + 4.0, t, &db);
        t += 16;
    }
    assert!(st.seg_drag_scrubbed);
    assert_eq!(st.scroll_y, 0.0, "scrubbing Popular/Latest must not scroll the grid");
    let place = st.seg_drag_place.expect("seg_drag_place tracks horizontal drag");
    assert!(place > 0.8 && place <= 1.08, "dragged to Latest: {place}");

    st.on_touch(2, x1, y, t, &db);
    assert!(!st.seg_drag_active);
    assert_eq!(st.browse_feed, BrowseFeed::Latest, "releasing on Latest switches feed");
}

#[test]
fn scrubbing_theme_stats_and_library_sheet_pills_selects_on_release() {
    let (db, mut st) = library(Look::Modern);

    // 1. Settings -> Appearance -> Theme (Dark | Light | System)
    st.screen = Screen::SettingsSub(SettingsSection::Appearance);
    st.settings.theme_mode = ThemeMode::Dark;
    let tr = st.theme_track_rect().expect("theme track visible");
    let y = tr.y + tr.h * 0.5;
    let x0 = tr.x + tr.w * (1.0 / 6.0);
    let x2 = tr.x + tr.w * (5.0 / 6.0);
    st.on_touch(0, x0, y, 0, &db);
    assert_eq!(st.seg_drag_kind, Some(SegDragKind::ThemeMode));
    assert_eq!(st.pressed, None);
    for step in 1..=6 {
        st.on_touch(1, x0 + (x2 - x0) * (step as f32 / 6.0), y, step as u64 * 16, &db);
    }
    assert!(st.seg_drag_place.unwrap_or(0.0) > 1.7);
    st.on_touch(2, x2, y, 120, &db);
    assert_eq!(st.settings.theme_mode, ThemeMode::System);

    // 2. Statistics -> All | Manga | Anime | Novels
    st.screen = Screen::Statistics;
    st.scroll_y = 0.0;
    let sr = st.stats_media_track_rect().expect("stats media track visible");
    let sy = sr.y + sr.h * 0.5;
    let sx0 = sr.x + sr.w * (1.0 / 8.0);
    let sx3 = sr.x + sr.w * (7.0 / 8.0);
    st.on_touch(0, sx0, sy, 200, &db);
    assert_eq!(st.seg_drag_kind, Some(SegDragKind::StatsMedia));
    for step in 1..=6 {
        st.on_touch(1, sx0 + (sx3 - sx0) * (step as f32 / 6.0), sy, 200 + step as u64 * 16, &db);
    }
    st.on_touch(2, sx3, sy, 320, &db);
    assert_eq!(st.stats_ui.filter.media, crate::stats::StatsMedia::Novel);

    // 3. Library modal sheet -> Filter | Sort | Display and Compact | Comfort | List
    st.screen = Screen::Main(MainTab::Library);
    st.lib_sheet_open = true;
    st.lib_sheet_tab = LibSheetTab::Filter;
    let panel = st.lib_panel().expect("library panel open");
    let tabs = panel.tabs.track;
    let ty = tabs.y + tabs.h * 0.5;
    let tx0 = tabs.x + tabs.w * (1.0 / 6.0);
    let tx2 = tabs.x + tabs.w * (5.0 / 6.0);
    st.on_touch(0, tx0, ty, 400, &db);
    assert_eq!(st.seg_drag_kind, Some(SegDragKind::LibPanelTab));
    assert_eq!(st.pressed, None);
    for step in 1..=6 {
        st.on_touch(1, tx0 + (tx2 - tx0) * (step as f32 / 6.0), ty, 400 + step as u64 * 16, &db);
    }
    st.on_touch(2, tx2, ty, 520, &db);
    assert!(st.lib_sheet_open, "scrubbing tabs keeps the sheet open");
    assert_eq!(st.lib_sheet_tab, LibSheetTab::Display);

    let panel = st.lib_panel().expect("display tab panel open");
    let modes = panel.modes.expect("display modes pill visible").track;
    let my = modes.y + modes.h * 0.5;
    let mx0 = modes.x + modes.w * (1.0 / 6.0);
    let mx2 = modes.x + modes.w * (5.0 / 6.0);
    st.on_touch(0, mx0, my, 600, &db);
    assert_eq!(st.seg_drag_kind, Some(SegDragKind::LibPanelDisplay));
    for step in 1..=6 {
        st.on_touch(1, mx0 + (mx2 - mx0) * (step as f32 / 6.0), my, 600 + step as u64 * 16, &db);
    }
    st.on_touch(2, mx2, my, 720, &db);
    assert_eq!(st.settings.library_display, crate::model::LibraryDisplay::List);
}
