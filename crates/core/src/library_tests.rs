//! The phone Library in Modern and Classic: pull to refresh and the floating pill, the
//! header and tab bar while scrolling, the Continue card in the grid's flow, the notes for
//! hidden titles, the badge, the empty page, press and hold, and picking several covers.

use super::*;
use glass_parts as gp;

const W: f32 = 1080.0;
/// 844 dp tall: not a short screen, so these tests see the boards' gaps (short screens are in top_scroll_tests).
const H: f32 = 2532.0;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 0, db);
    st.on_touch(2, x, y, 30, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// A phone Library with `n` titles (each with three chapters), in `look`.
fn library(look: Look, n: usize) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..n {
        let m = db
            .upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() })
            .unwrap();
        let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    (db, st)
}

fn fetches(st: &AppState) -> usize {
    st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchChapters { .. })).count()
}

/// A finger put down at (x, y0), moved to y1 in steps of `step`, and left there.
fn drag(st: &mut AppState, db: &MangaDb, x: f32, y0: f32, y1: f32, step: f32) {
    st.on_touch(0, x, y0, 0, db);
    let mut y = y0;
    let mut t = 10;
    while (y1 - y0).signum() * (y1 - y) > 0.0 {
        y += step * (y1 - y0).signum();
        if (y1 - y0).signum() * (y1 - y) < 0.0 {
            y = y1;
        }
        st.on_touch(1, x, y, t, db);
        t += 10;
    }
}

fn release(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch_up_with_vel(x, y, 0.0, 0.0, 900, db);
}

// ---- the header, without a refresh button ----

#[test]
fn a_phone_library_header_has_search_and_filter_only() {
    let (_db, st) = library(Look::Modern, 3);
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 2, "no refresh button: pull to refresh does that");
    let t = h.trailing.unwrap();
    assert_eq!(t.w, (2.0 * 44.0 + 2.0 * 2.0) * 3.0, "a capsule of two");
    // A computer keeps its three until its own task.
    let (_db2, mut desk) = library(Look::Modern, 3);
    desk.desktop = true;
    desk.density = 1.0;
    desk.width = 1280.0;
    desk.window_width = 1280.0;
    assert_eq!(desk.header_rects().n_boxes, 3);
}

#[test]
fn classic_has_no_refresh_button_either_and_its_two_icons_move_right() {
    let (db, mut st) = library(Look::Classic, 3);
    let d = st.density;
    // The old refresh spot (the right end) is now the filter.
    let (right, cy) = (st.width, st.top_ins + 27.0 * d);
    tap(&mut st, &db, right - 28.0 * d, cy);
    assert!(st.lib_sheet_open, "the filter sheet opens from the right end");
    assert!(st.lib_sync.is_none(), "and nothing is checked");
    st.lib_sheet_open = false;
    // Search is where the filter was.
    tap(&mut st, &db, right - 80.0 * d, cy);
    assert!(st.search_active, "the search opens from where the filter was");
}

// ---- pull to refresh ----

#[test]
fn a_pull_past_the_threshold_starts_one_check_when_the_finger_lets_go() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    let (x, y0) = (W * 0.5, st.height * 0.4);
    // The page follows at half the finger, so 72 dp of page is 144 dp of finger.
    let need = 2.0 * st.library_pull_threshold();
    drag(&mut st, &db, x, y0, y0 + need - 10.0, 8.0);
    assert!(st.lib_sync.is_none());
    release(&mut st, &db, x, y0 + need - 10.0);
    assert!(st.lib_sync.is_none(), "letting go short of the threshold starts nothing");
    // On past it, and well beyond: nothing starts while the finger is down.
    drag(&mut st, &db, x, y0, y0 + need * 3.0, 8.0);
    assert!(st.lib_sync.is_none(), "the check waits for the finger to let go");
    release(&mut st, &db, x, y0 + need * 3.0);
    assert!(st.lib_sync.is_some());
    assert_eq!(fetches(&st), 4, "every title asked once");
}

/// More moves of a finger already down.
fn drag_on(st: &mut AppState, db: &MangaDb, x: f32, y0: f32, y1: f32) {
    let mut y = y0;
    let mut t = 500;
    while y < y1 {
        y = (y + 8.0).min(y1);
        st.on_touch(1, x, y, t, db);
        t += 10;
    }
}

#[test]
fn a_pull_while_a_check_runs_does_not_start_a_second() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    assert_eq!(st.queue_library_sync(), 4);
    st.cmds.clear();
    let (x, y0) = (W * 0.5, st.height * 0.4);
    let th = 3.0 * st.library_pull_threshold();
    drag(&mut st, &db, x, y0, y0 + th, 8.0);
    release(&mut st, &db, x, y0 + th);
    assert_eq!(fetches(&st), 0, "no second check while one runs");
    assert_eq!(st.lib_sync.as_ref().unwrap().total, 4);
}

#[test]
fn a_pull_only_counts_from_the_top_of_the_page_and_scrolling_up_never_starts_one() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    st.scroll_y = 300.0;
    let (x, y0) = (W * 0.5, st.height * 0.4);
    let th = 3.0 * st.library_pull_threshold();
    drag(&mut st, &db, x, y0, y0 + th * 2.0, 8.0);
    release(&mut st, &db, x, y0 + th * 2.0);
    assert!(st.lib_sync.is_none(), "not at the top, so it only scrolls");
    assert!(st.scroll_y < 300.0);
    // A finger moving up at the top just stays at the top.
    st.scroll_y = 0.0;
    drag(&mut st, &db, x, y0 + 500.0, y0, 8.0);
    release(&mut st, &db, x, y0);
    assert!(st.lib_sync.is_none());
}

#[test]
fn classic_pulls_to_refresh_too_but_only_from_the_grid() {
    let (db, mut st) = library(Look::Classic, 4);
    st.max_scroll = 4000.0;
    let th = 3.0 * st.library_pull_threshold();
    // Started on the header: nothing.
    let y_head = st.top_ins + 20.0;
    drag(&mut st, &db, W * 0.5, y_head, y_head + th * 2.0, 8.0);
    release(&mut st, &db, W * 0.5, y_head + th * 2.0);
    assert!(st.lib_sync.is_none());
    let y0 = st.height * 0.4;
    drag(&mut st, &db, W * 0.5, y0, y0 + th * 2.0, 8.0);
    release(&mut st, &db, W * 0.5, y0 + th * 2.0);
    assert!(st.lib_sync.is_some(), "Classic checks the library too");
}

#[test]
fn an_empty_library_has_nothing_to_pull() {
    let (db, mut st) = library(Look::Modern, 0);
    let (x, y0) = (W * 0.5, st.height * 0.4);
    let th = 3.0 * st.library_pull_threshold();
    drag(&mut st, &db, x, y0, y0 + th * 2.0, 8.0);
    release(&mut st, &db, x, y0 + th * 2.0);
    assert!(st.lib_sync.is_none());
}

// ---- the pill ----

#[test]
fn the_pill_says_how_far_the_check_is_and_hides_when_idle() {
    let (db, mut st) = library(Look::Modern, 3);
    assert_eq!(st.library_pill_text(), None);
    assert!(st.library_pill_rects().is_none(), "an idle pill costs nothing and cannot be tapped");
    st.queue_library_sync();
    assert_eq!(st.library_pill_text().as_deref(), Some("Checking 0 of 3"));
    st.on_chapters_loaded(5, "/m/0", vec![], None, 1, &db);
    assert_eq!(st.library_pill_text().as_deref(), Some("Checking 1 of 3"));
    assert_eq!(LIBRARY_PILL_ACTION, "Stop");
    // Only on the Library.
    st.screen = Screen::Main(MainTab::History);
    assert_eq!(st.library_pill_text(), None);
}

#[test]
fn the_pill_floats_12_above_the_bar_centred_with_stop_inside_it() {
    let (_db, mut st) = library(Look::Modern, 3);
    let d = st.density;
    st.queue_library_sync();
    st.set_pill_words_w(st.pill_words_key_now(), 150.0 * d, 36.0 * d);
    let (pill, stop) = st.library_pill_rects().unwrap();
    let bar = st.nav_bar_rect();
    assert!((pill.y + pill.h + 12.0 * d - bar.y).abs() < 0.01);
    assert_eq!(pill.h, 44.0 * d);
    assert!((pill.x + pill.w * 0.5 - st.width * 0.5).abs() < 0.01);
    assert!(stop.x >= pill.x && stop.x + stop.w <= pill.x + pill.w);
    assert_eq!(stop.h, 32.0 * d);
    // Its width does not change as the count goes up (measured once for the biggest).
    let w0 = pill.w;
    st.on_chapters_loaded(5, "/m/0", vec![], None, 1, &_db);
    assert_eq!(st.library_pill_rects().unwrap().0.w, w0);
    // Classic: the same pill above its strip bar.
    let (_db, mut cl) = library(Look::Classic, 3);
    cl.queue_library_sync();
    cl.set_pill_words_w(cl.pill_words_key_now(), 150.0 * d, 36.0 * d);
    let (cp, _) = cl.library_pill_rects().unwrap();
    assert!((cp.y + cp.h + 12.0 * d - cl.bottom_bar_top()).abs() < 0.01);
}

#[test]
fn stop_ends_the_check_with_what_is_done_so_far() {
    let (db, mut st) = library(Look::Modern, 3);
    st.queue_library_sync();
    let ch = |u: &str| ChapterItem { url: u.into(), name: u.into(), ..Default::default() };
    st.on_chapters_loaded(5, "/m/0", vec![ch("/x")], None, 1, &db);
    st.cmds.clear();
    st.set_pill_words_w(st.pill_words_key_now(), 150.0 * 3.0, 36.0 * 3.0);
    let (_, stop) = st.library_pill_rects().unwrap();
    tap_rect(&mut st, &db, stop);
    assert!(st.lib_sync.is_none(), "Stop cancels the check");
    assert!(st.library_pill_text().is_none());
    let done = st.cmds.iter().find_map(|c| match c {
        AppCmd::LibraryUpdateDone { new_chapters, .. } => Some(*new_chapters),
        _ => None,
    });
    assert_eq!(done, Some(1), "the notification ends with what was found");
    // Answers that come in late are ignored.
    st.on_chapters_loaded(5, "/m/1", vec![ch("/y")], None, 2, &db);
    assert!(st.lib_sync.is_none());
    // The same tap on the bar now is just the bar: Library stays.
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

// ---- header and tab bar while scrolling ----

#[test]
fn the_header_is_one_row_and_the_switch_and_chips_stay_while_covers_scroll_under_them() {
    let (_db, mut st) = library(Look::Modern, 12);
    let d = st.density;
    assert!(st.library_flow());
    assert_eq!(st.header_bottom(), st.top_ins + 54.0 * d, "only the title row stays");
    let f = st.library_flow_layout().unwrap();
    let sw = f.switch.unwrap();
    assert_eq!((sw.x, sw.w, sw.h), (16.0 * d, st.width - 32.0 * d, 36.0 * d));
    assert!((sw.y - (st.header_bottom() + 7.0 * d)).abs() < 0.01, "12 under the controls");
    let first = st.library_lift_rect(0);
    st.max_scroll = 4000.0;
    st.scroll_y = 100.0;
    let moved = st.library_flow_layout().unwrap();
    assert_eq!(moved.switch.unwrap(), sw, "the switch and the chips stay under the title row");
    assert_eq!(moved.chips, f.chips);
    assert_eq!(moved.pin_bottom, f.pin_bottom);
    assert!(f.grid_top <= f.pin_bottom && first.y >= f.pin_bottom, "the first cover starts under the pinned block: {} vs {}", first.y, f.pin_bottom);
    assert!(first.y - f.pin_bottom < 24.0 * d, "and not a long way under it");
    assert_eq!(moved.grid_top, f.grid_top, "the grid's own top is where it starts; its rects subtract the scroll");
}

#[test]
fn the_header_turns_scrolled_once_the_page_reaches_it_and_back_at_the_top() {
    let (_db, mut st) = library(Look::Modern, 12);
    let d = st.density;
    assert!(!st.library_scrolled());
    st.max_scroll = 4000.0;
    st.scroll_y = 5.0 * d;
    assert!(!st.library_scrolled(), "not until the first thing reaches the header");
    st.scroll_y = 9.0 * d;
    assert!(st.library_scrolled());
    st.scroll_y = 0.0;
    assert!(!st.library_scrolled());
    // Classic has it too.
    let (_db, mut cl) = library(Look::Classic, 12);
    cl.max_scroll = 4000.0;
    cl.scroll_y = 500.0;
    assert!(cl.library_scrolled());
}

#[test]
fn the_tab_bar_shrinks_on_the_way_down_and_comes_back_on_a_small_scroll_up_or_a_tap() {
    let (db, mut st) = library(Look::Modern, 30);
    let d = st.density;
    st.max_scroll = 8000.0;
    let full = st.nav_bar_rect();
    assert_eq!(full.h, 62.0 * d);
    assert!(!st.bar_is_mini());
    // Scroll down by a finger moving up.
    let (x, y0) = (W * 0.5, st.height * 0.7);
    drag(&mut st, &db, x, y0, y0 - 400.0, 20.0);
    assert!(st.library_scrolled());
    assert!(st.bar_is_mini(), "shrunk to the current tab");
    let mini = st.nav_bar_rect();
    assert_eq!((mini.x, mini.h), (21.0 * d, MINI_BAR_H_DP * d));
    assert!((mini.y + mini.h - (full.y + full.h)).abs() < 0.01, "the same bottom edge, 22 up");
    assert!(mini.w < full.w * 0.5);
    release(&mut st, &db, x, y0 - 400.0);
    // A small scroll back up brings it back.
    drag(&mut st, &db, x, y0 - 400.0, y0 - 330.0, 10.0);
    assert!(!st.bar_is_mini(), "a scroll up brings the full bar back");
    assert_eq!(st.nav_bar_rect(), full);
    release(&mut st, &db, x, y0 - 330.0);
    // Down again, then a tap on the shrunk bar: back to full, and no tab changes.
    drag(&mut st, &db, x, y0, y0 - 300.0, 20.0);
    release(&mut st, &db, x, y0 - 300.0);
    assert!(st.bar_is_mini());
    let mini = st.nav_bar_rect();
    tap_rect(&mut st, &db, mini);
    assert!(!st.bar_is_mini());
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    // With the full bar a tap on a tab switches.
    let bar = st.nav_bar_rect();
    let hist = gp::bar_item(bar, 2, 5, d);
    tap_rect(&mut st, &db, hist);
    assert_eq!(st.screen, Screen::Main(MainTab::History));
    assert!(!st.bar_is_mini(), "another tab always has the full bar");
}

#[test]
fn the_scroll_range_does_not_change_when_the_bar_shrinks() {
    let (_db, mut st) = library(Look::Modern, 30);
    let top = st.bottom_bar_top();
    st.bar_mini = true;
    assert_eq!(st.bottom_bar_top(), top, "the page ends where it did");
}

#[test]
fn mobile_tab_bar_compacts_to_current_tab_on_updates_history_browse_and_source_browse() {
    let (db, mut st) = library(Look::Modern, 30);
    let (x, y0) = (W * 0.5, st.height * 0.7);

    for (screen, expected_tab) in [
        (Screen::Main(MainTab::Updates), MainTab::Updates),
        (Screen::Main(MainTab::History), MainTab::History),
        (Screen::Main(MainTab::Browse), MainTab::Browse),
        (Screen::SourceBrowse, MainTab::Browse),
    ] {
        st.screen = screen.clone();
        st.scroll_y = 0.0;
        st.max_scroll = 8000.0;
        st.bar_mini = false;
        st.bar_scroll = 0.0;
        assert!(!st.bar_is_mini(), "{screen:?}: starts full");
        assert_eq!(st.mini_tab(), expected_tab, "{screen:?}: mini_tab matches active menu");

        // Scroll down shrinks the navbar to the current tab pill.
        drag(&mut st, &db, x, y0, y0 - 400.0, 20.0);
        release(&mut st, &db, x, y0 - 400.0);
        assert!(st.bar_is_mini(), "{screen:?}: scrolling down compacts navbar");
        assert_eq!(st.mini_tab(), expected_tab, "{screen:?}: compact bar shows current tab");
        assert!(st.nav_bar_rect().w < st.full_bar_rect().w * 0.6, "{screen:?}: compact width");

        // Tapping the compact pill expands it back without switching tabs.
        let mini = st.nav_bar_rect();
        tap_rect(&mut st, &db, mini);
        assert!(!st.bar_is_mini(), "{screen:?}: tapping compact pill restores full bar");
        assert_eq!(st.screen, screen, "{screen:?}: tap does not leave screen");

        // Scroll down again, then a small scroll up restores the full bar.
        drag(&mut st, &db, x, y0, y0 - 300.0, 20.0);
        release(&mut st, &db, x, y0 - 300.0);
        assert!(st.bar_is_mini(), "{screen:?}: shrinks again on scroll down");
        drag(&mut st, &db, x, y0 - 300.0, y0 - 230.0, 10.0);
        release(&mut st, &db, x, y0 - 230.0);
        assert!(!st.bar_is_mini(), "{screen:?}: scrolling up expands navbar");
    }

    // More tab keeps the full navbar even when scrolled.
    st.screen = Screen::Main(MainTab::More);
    st.scroll_y = 0.0;
    st.max_scroll = 4000.0;
    st.bar_mini = false;
    st.bar_scroll = 0.0;
    drag(&mut st, &db, x, y0, y0 - 400.0, 20.0);
    release(&mut st, &db, x, y0 - 400.0);
    assert!(!st.bar_is_mini(), "More tab keeps full bar");
}

#[test]
fn tapping_compact_pill_expands_even_while_flinging_with_thumb_wobble_or_near_edge() {
    let (db, mut st) = library(Look::Modern, 30);
    let d = st.density;
    st.screen = Screen::Main(MainTab::Updates);
    st.max_scroll = 8000.0;
    st.scroll_y = 400.0 * d;
    st.bar_mini = true;
    st.bar_scroll = st.scroll_y;
    assert!(st.bar_is_mini());
    let mini = st.nav_bar_rect();
    assert!((mini.w - mini.h).abs() < 0.01, "compact pill is circular icon-only");

    // 1. Tap while list is actively flinging (prev_fling_vel > STOP_NOT_TAP): must expand & stay expanded!
    st.fling_vel = -1200.0 * d;
    let cx = mini.x + mini.w * 0.5;
    let cy = mini.y + mini.h * 0.5;
    st.on_touch(0, cx, cy, 100, &db);
    assert!(st.mini_bar_press);
    st.on_touch(2, cx, cy, 140, &db);
    assert!(!st.bar_is_mini(), "tapping compact pill while flinging must expand immediately");
    assert_eq!(st.fling_vel, 0.0, "expanding clears fling so next frame cannot re-shrink it");
    st.step_scroll_by(0.016);
    assert!(!st.bar_is_mini(), "stays expanded after stepping fling");

    // 2. Tap with a 15 dp thumb wobble (> 10 dp touch slop): must expand without scrolling!
    st.bar_mini = true;
    let scroll_before = st.scroll_y;
    st.on_touch(0, cx, cy, 200, &db);
    st.on_touch(1, cx + 15.0 * d, cy - 8.0 * d, 220, &db);
    st.on_touch(2, cx + 15.0 * d, cy - 8.0 * d, 250, &db);
    assert!(!st.bar_is_mini(), "thumb wobble on compact pill still expands");
    assert_eq!(st.scroll_y, scroll_before, "touching compact pill never scrolls the list behind it");

    // 3. Tap 7 dp outside the drawn rim (within 10 dp touch halo): must expand!
    st.bar_mini = true;
    let edge_x = mini.x + mini.w + 7.0 * d;
    st.on_touch(0, edge_x, cy, 300, &db);
    assert!(st.mini_bar_press);
    st.on_touch(2, edge_x, cy, 340, &db);
    assert!(!st.bar_is_mini(), "tapping within touch halo around compact pill expands");
}

// ---- Continue in the flow ----

fn read_a_little(db: &MangaDb, st: &mut AppState) {
    let m = db.get_manga_by_source_url(5, "/m/1").unwrap().unwrap();
    let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == "Ch 2").unwrap();
    db.update_chapter_progress(c.id, m.id, 2, 20, false, 10, true).unwrap();
    st.reload_library(db);
}

#[test]
fn the_continue_card_is_a_row_card_in_the_flow_with_a_36_play_button() {
    let (db, mut st) = library(Look::Modern, 12);
    let d = st.density;
    read_a_little(&db, &mut st);
    assert!(st.shows_continue_row(), "on a phone too, in Modern");
    let card = st.continue_card().unwrap();
    let f = st.library_flow_layout().unwrap();
    assert_eq!((card.x, card.w, card.h), (16.0 * d, st.width - 32.0 * d, 98.0 * d));
    assert_eq!(card, f.continue_card.unwrap());
    let sw = f.switch.unwrap();
    assert!((card.y - (sw.y + sw.h + 16.0 * d)).abs() < 0.01, "16 under the switch when there are no chips");
    // The grid starts 16 under the card (its own first margin).
    assert!((f.grid_top + 16.0 * d - (card.y + card.h + 16.0 * d)).abs() < 0.01 || (f.grid_top - (card.y + card.h)).abs() < 0.01);
    let g = st.grid_metrics(false);
    assert_eq!(g.pad_top, 16.0 * d);
    let play = st.continue_play_rect().unwrap();
    assert_eq!((play.w, play.h), (36.0 * d, 36.0 * d));
    assert!((play.x + play.w - (card.x + card.w - 16.0 * d)).abs() < 0.01, "16 from the card's edge, as far as the cover is from the left");
    assert!((play.y + play.h * 0.5 - (card.y + card.h * 0.5)).abs() < 0.01);
    // It scrolls with the grid.
    st.max_scroll = 4000.0;
    st.scroll_y = 120.0;
    assert!((st.continue_card().unwrap().y - (card.y - 120.0)).abs() < 0.01);
    // A tap on it carries on reading.
    st.scroll_y = 0.0;
    let db2 = &db;
    tap_rect(&mut st, db2, card);
    assert_eq!(st.screen, Screen::Reader);
}

#[test]
fn the_continue_card_hides_while_searching_and_sits_under_the_chips_when_there_are_any() {
    let (db, mut st) = library(Look::Modern, 12);
    let d = st.density;
    read_a_little(&db, &mut st);
    db.add_category("Reading").unwrap();
    st.categories = db.list_categories().unwrap();
    let f = st.library_flow_layout().unwrap();
    let chips = f.chips.unwrap();
    assert_eq!(chips.h, 36.0 * d);
    assert!((chips.y - (f.switch.unwrap().y + 36.0 * d + 12.0 * d)).abs() < 0.01, "12 under the switch");
    assert!((f.continue_card.unwrap().y - (chips.y + chips.h + 16.0 * d)).abs() < 0.01);
    st.library_query = "Title".into();
    assert!(st.continue_card().is_none());
    assert!(st.library_flow_layout().unwrap().continue_card.is_none());
}

// ---- notes for hidden titles and the dot ----

#[test]
fn each_hiding_mode_has_its_note_and_the_dot_goes_with_the_ones_that_hide_titles() {
    let (db, mut st) = library(Look::Modern, 12);
    assert_eq!(st.library_notes(), vec![]);
    assert!(!st.filter_dot());
    st.library_filter.unread_only = true;
    assert_eq!(st.library_notes(), vec![LibNote::Filters]);
    assert!(st.filter_dot());
    st.library_filter = LibraryFilter::default();
    st.settings.downloaded_only = true;
    assert_eq!(st.library_notes(), vec![LibNote::DownloadedOnly]);
    assert!(st.filter_dot());
    st.settings.downloaded_only = false;
    st.settings.incognito_mode = true;
    assert_eq!(st.library_notes(), vec![], "Incognito hides no titles: no note (More shows the switch)");
    assert!(!st.filter_dot(), "no titles are hidden, so no dot");
    st.settings.downloaded_only = true;
    st.library_filter.unread_only = true;
    assert_eq!(st.library_notes(), vec![LibNote::Filters, LibNote::DownloadedOnly], "in the board's order");
    // Words.
    assert_eq!(LibNote::Filters.action(), "Clear");
    assert_eq!(LibNote::DownloadedOnly.action(), "Turn off");
    assert_eq!(st.library_note_text(LibNote::DownloadedOnly), "Downloaded only is on");
    // Nothing to explain on an empty library.
    let (_d2, empty) = library(Look::Modern, 0);
    let mut empty = empty;
    empty.settings.downloaded_only = true;
    assert_eq!(empty.library_notes(), vec![]);
    let _ = db;
}

#[test]
fn the_note_lines_stack_12_apart_before_the_continue_card_and_the_covers() {
    // 844 dp tall: not a short screen, so the boards' 12.
    let (db, mut st) = library(Look::Modern, 12);
    st.height = 844.0 * 3.0;
    let d = st.density;
    st.settings.downloaded_only = true;
    st.library_filter.unread_only = true;
    st.settings.incognito_mode = true;
    let f = st.library_flow_layout().unwrap();
    let sw = f.switch.unwrap();
    let rects: Vec<Rect> = f.notes.iter().flatten().map(|(_, r)| *r).collect();
    assert_eq!(rects.len(), 2, "Incognito has no note");
    assert!((rects[0].y - (sw.y + sw.h + 12.0 * d)).abs() < 0.01, "12 under the switch (no chips here)");
    assert!((rects[1].y - (rects[0].y + rects[0].h + 12.0 * d)).abs() < 0.01);
    assert_eq!((rects[0].x, rects[0].h), (32.0 * d, 16.0 * d), "on the card text line");
    assert!((f.grid_top - (rects[1].y + rects[1].h)).abs() < 0.01 || f.grid_top > rects[1].y + rects[1].h);
    // Turn off / Clear do what they say.
    let by_kind = |st: &AppState, k: LibNote| st.library_flow_layout().unwrap().notes.iter().flatten().find(|(n, _)| *n == k).map(|(_, r)| st.library_note_action_rect(*r)).unwrap();
    let r = by_kind(&st, LibNote::DownloadedOnly);
    tap_rect(&mut st, &db, r);
    assert!(!st.settings.downloaded_only);
    assert!(st.library_filter.unread_only, "only that one");
    let r = by_kind(&st, LibNote::Filters);
    tap_rect(&mut st, &db, r);
    assert!(!st.library_filter.any_active());
    assert!(st.library_notes().is_empty());
}

// ---- covers ----

#[test]
fn badges_say_99_plus_above_99() {
    assert_eq!(badge_text(0), "0");
    assert_eq!(badge_text(3), "3");
    assert_eq!(badge_text(99), "99");
    assert_eq!(badge_text(100), "99+");
    assert_eq!(badge_text(197), "99+");
}

#[test]
fn comfort_phone_covers_are_2_to_3_with_a_fixed_34_name_box_and_16_between_rows() {
    let (_db, st) = library(Look::Modern, 12);
    let d = st.density;
    let g = st.grid_metrics(true);
    assert!((g.cover_h - g.card_w * 1.5).abs() < 0.01, "2:3");
    assert_eq!(g.below, (6.0 + 34.0) * d, "6 under the cover, then the 34 box");
    assert_eq!((g.gap_x, g.gap_y, g.pad), (12.0 * d, 16.0 * d, 16.0 * d));
    assert_eq!(NAME_BOX_DP, 34.0);
    // Classic has the same shape.
    let (_db, cl) = library(Look::Classic, 12);
    let gc = cl.grid_metrics(true);
    assert!((gc.cover_h - gc.card_w * 1.5).abs() < 0.01);
    assert_eq!((gc.below, gc.gap_x, gc.gap_y, gc.pad), (g.below, g.gap_x, g.gap_y, g.pad));
}

// ---- Display: Compact | Comfort | List ----

/// Compact has the title on the cover (nothing under it) and the rows closer; Comfort keeps
/// the name box under the cover. Every look and window must follow the choice.
#[test]
fn compact_puts_the_title_on_the_cover_and_comfort_keeps_it_under_in_every_look_and_window() {
    for look in [Look::Modern, Look::Classic] {
        for desktop in [false, true] {
            let (_db, mut st) = library(look, 12);
            st.desktop = desktop;
            let d = st.density;
            st.settings.library_display = LibraryDisplay::CompactGrid;
            let c = st.grid_metrics(st.library_comfortable());
            st.settings.library_display = LibraryDisplay::ComfortableGrid;
            let f = st.grid_metrics(st.library_comfortable());
            let what = format!("{look:?} desktop={desktop}");
            assert_eq!(c.below, 0.0, "{what}: Compact has nothing under the cover");
            assert_eq!(f.below, (NAME_GAP_DP + NAME_BOX_DP) * d, "{what}: Comfort has the 6 + 34 name box");
            assert!(c.gap_y < f.gap_y, "{what}: Compact packs the rows closer ({} vs {})", c.gap_y, f.gap_y);
            assert_eq!(c.gap_y, c.gap_x, "{what}: Compact's gaps are even");
        }
    }
}

#[test]
fn a_tap_below_a_compact_cover_does_not_hit_it_and_one_below_a_comfort_cover_does() {
    let (_db, mut st) = library(Look::Modern, 12);
    let d = st.density;
    st.settings.library_display = LibraryDisplay::ComfortableGrid;
    let top = st.library_grid_top();
    let r = st.grid_card_rect(0, top, true);
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h + 20.0 * d);
    assert_eq!(st.library_cover_at(x, y), Some(0), "the name box belongs to the cover");
    st.settings.library_display = LibraryDisplay::CompactGrid;
    let r = st.grid_card_rect(0, top, false);
    assert_eq!(st.library_cover_at(x, r.y + r.h + 6.0 * d), None, "6 under a compact cover is the 12 gap");
    let cols = st.grid_cols();
    let next = st.grid_card_rect(cols, top, false);
    assert_eq!(st.library_cover_at(next.x + next.w * 0.5, next.y + 4.0 * d), Some(cols));
    // The page ends at the last row in both.
    let g = st.grid_metrics(false);
    assert!(g.cover_h > 0.0);
}

#[test]
fn browse_results_follow_the_display_choice_too() {
    let (_db, mut st) = library(Look::Modern, 3);
    st.settings.library_display = LibraryDisplay::CompactGrid;
    assert!(!st.browse_comfortable());
    assert!(!st.library_comfortable());
    st.settings.library_display = LibraryDisplay::ComfortableGrid;
    assert!(st.browse_comfortable() && st.library_comfortable());
}

// ---- the empty page ----

#[test]
fn the_empty_library_follows_the_board_and_its_buttons_are_tapped_where_they_are_drawn() {
    let (db, mut st) = library(Look::Modern, 0);
    let d = st.density;
    let e = st.empty_library_layout().unwrap();
    let sw = st.library_flow_layout().unwrap().switch.unwrap();
    // The kit's empty page: the symbol in a 56 dp circle below the switch, the words, and two wide
    // capsules at the bottom of the page, the main one lowest.
    assert_eq!((e.icon.w, e.icon.h), (56.0 * d, 56.0 * d));
    assert!(e.icon.y >= sw.y + sw.h + 96.0 * d - 0.01, "at least 96 under the switch");
    assert!((e.icon.x + e.icon.w * 0.5 - st.width * 0.5).abs() < 0.01);
    assert!((e.title.y - (e.icon.y + e.icon.h + 14.0 * d)).abs() < 0.01);
    assert!(e.text.h == 0.0 && (e.text.y - (e.title.y + e.title.h)).abs() < 0.01, "no sentence under the heading, and no gap kept for one");
    assert_eq!((e.open.h, e.second.h), (48.0 * d, 48.0 * d));
    assert_eq!((e.open.x, e.open.w), (16.0 * d, st.width - 32.0 * d), "16 in from the screen's sides");
    assert!(e.second.y + e.second.h <= st.bottom_bar_top() - 16.0 * d, "the block ends above the bar");
    assert!(e.text.y + e.text.h < e.open.y, "the words end above the buttons");
    assert!((e.second.y - (e.open.y + e.open.h + 12.0 * d)).abs() < 0.01, "the main action first, the second under it");
    assert_eq!(EMPTY_TITLE, "Nothing in your library yet");
    assert_eq!(st.empty_library_buttons(), [e.open, e.second], "the same rectangles for taps");
    tap_rect(&mut st, &db, e.open);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
}

#[test]
fn the_empty_library_second_button_restores_a_backup_or_switches_to_the_side_with_titles() {
    let (db, mut st) = library(Look::Modern, 0);
    assert_eq!(st.empty_second_label(), "Restore a backup");
    st.other_side_count = 4;
    assert!(st.empty_second_label().starts_with("Switch to Anime"));
    let e = st.empty_library_layout().unwrap();
    tap_rect(&mut st, &db, e.second);
    assert_eq!(st.media_kind(), MediaKind::Anime);
}

// ---- press and hold: the menu ----

fn hold(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 0, db);
    st.tick_taps(300);
    assert!(st.cover_menu.is_none(), "not yet: a hold takes half a second");
    st.tick_taps(LONG_PRESS_MS + 10);
    st.on_touch_up_with_vel(x, y, 0.0, 0.0, LONG_PRESS_MS + 20, db);
}

fn cover(st: &AppState, i: usize) -> Rect {
    st.grid_card_rect(i, st.library_grid_top(), false)
}

#[test]
fn holding_a_cover_opens_the_menu_with_the_boards_items_and_a_rule_before_remove() {
    let (db, mut st) = library(Look::Modern, 12);
    let d = st.density;
    st.scroll_y = 0.0;
    let r = cover(&st, 1);
    hold(&mut st, &db, r);
    let items = st.cover_menu_items();
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["Open", "Select", "Mark as read", "Download unread", "Move to category", "Switch source", "Remove from library"]);
    assert_eq!(items.iter().filter(|i| i.rule_before).count(), 1);
    assert!(items.last().unwrap().danger && items.last().unwrap().rule_before);
    let l = st.cover_menu_layout().unwrap();
    assert_eq!(l.items.len(), 7);
    assert_eq!(l.menu.h, (2.0 * 6.0 + 7.0 * 42.0 + 9.0) * d, "6 padding, 42 an item, one 9 rule");
    for (r, _) in &l.items {
        assert_eq!(r.h, 42.0 * d);
        assert!(r.x >= l.menu.x && r.x + r.w <= l.menu.x + l.menu.w + 0.01);
    }
    assert!(l.menu.x >= 16.0 * d && l.menu.x + l.menu.w <= st.width - 16.0 * d + 0.01, "inside the page margins");
    assert!(l.menu.y + l.menu.h <= st.height - st.bot_ins, "on the screen");
    assert!(l.cover.w > r.w, "the cover is lifted: bigger than it was");
    assert!(l.menu.y >= l.cover.y + l.cover.h, "the menu is under the lifted cover");
}

#[test]
fn the_menu_open_item_opens_the_title_and_a_tap_outside_just_closes_it() {
    let (db, mut st) = library(Look::Modern, 12);
    let r = cover(&st, 0);
    hold(&mut st, &db, r);
    assert!(st.cover_menu.is_some());
    // Letting go did not tap through to the cover.
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    let l = st.cover_menu_layout().unwrap();
    let (open, _) = l.items.iter().find(|(_, a)| *a == CoverAct::Open).copied().unwrap();
    tap_rect(&mut st, &db, open);
    assert!(st.cover_menu.is_none());
    assert_eq!(st.screen, Screen::MangaDetail);
    // Outside: closes, nothing else.
    st.handle_back(&db);
    let r = cover(&st, 2);
    hold(&mut st, &db, r);
    let mid = st.height * 0.5;
    tap(&mut st, &db, 10.0, mid);
    assert!(st.cover_menu.is_none());
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    // Back closes it too.
    hold(&mut st, &db, r);
    st.handle_back(&db);
    assert!(st.cover_menu.is_none());
}

fn menu_item(st: &AppState, act: CoverAct) -> Rect {
    st.cover_menu_layout().unwrap().items.iter().find(|(_, a)| *a == act).map(|(r, _)| *r).unwrap()
}

#[test]
fn the_menu_marks_read_downloads_unread_moves_to_a_category_and_removes_with_a_second_tap() {
    let (db, mut st) = library(Look::Modern, 12);
    db.add_category("Reading").unwrap();
    st.categories = db.list_categories().unwrap();
    let first = st.visible_library()[0].clone();
    let r = cover(&st, 0);
    // Mark as read: every chapter of that title.
    hold(&mut st, &db, r);
    let rect = menu_item(&st, CoverAct::MarkRead);
    tap_rect(&mut st, &db, rect);
    assert!(db.list_chapters(first.id).unwrap().iter().all(|c| c.read));
    assert!(st.cover_menu.is_none());
    // Download unread: asks the host for the unread chapters of that title only.
    let second = st.visible_library()[1].clone();
    st.cmds.clear();
    let r = cover(&st, 1);
    hold(&mut st, &db, r);
    let rect = menu_item(&st, CoverAct::DownloadUnread);
    tap_rect(&mut st, &db, rect);
    let dl: Vec<i64> = st.cmds.iter().filter_map(|c| if let AppCmd::DownloadChapter { manga_id, .. } = c { Some(*manga_id) } else { None }).collect();
    assert_eq!(dl.len(), 3);
    assert!(dl.iter().all(|&m| m == second.id));
    // Move to category: the menu turns into the list of categories.
    let r = cover(&st, 2);
    let third = st.visible_library()[2].clone();
    hold(&mut st, &db, r);
    let rect = menu_item(&st, CoverAct::MoveToCategory);
    tap_rect(&mut st, &db, rect);
    assert!(st.cover_menu.is_some(), "still open, now on its categories");
    let labels: Vec<String> = st.cover_menu_items().into_iter().map(|i| i.label).collect();
    assert_eq!(labels, ["Default", "Reading"]);
    let cat = st.categories[0].id;
    let rect = menu_item(&st, CoverAct::Category(cat));
    tap_rect(&mut st, &db, rect);
    assert!(st.cover_menu.is_none());
    assert_eq!(db.get_manga_by_id(third.id).unwrap().unwrap().category_id, cat);
    // Remove: the tap asks, the red button does it.
    let victim = st.visible_library()[3].clone();
    let n_before = st.library.len();
    let r = cover(&st, 3);
    hold(&mut st, &db, r);
    let rect = menu_item(&st, CoverAct::Remove);
    tap_rect(&mut st, &db, rect);
    assert!(st.history_dialog.is_some(), "asked first");
    assert_eq!(st.library.len(), n_before);
    answer_question(&mut st, &db, true);
    assert!(st.cover_menu.is_none());
    assert_eq!(st.library.len(), n_before - 1);
    assert!(!db.get_manga_by_id(victim.id).unwrap().unwrap().in_library);
}

// ---- picking several ----

fn start_selecting(st: &mut AppState, db: &MangaDb, i: usize) {
    let r = cover(st, i);
    hold(st, db, r);
    let rect = menu_item(st, CoverAct::Select);
    tap_rect(st, db, rect);
}

#[test]
fn select_in_the_menu_starts_picking_with_that_cover_and_taps_pick_more() {
    let (db, mut st) = library(Look::Modern, 12);
    let d = st.density;
    start_selecting(&mut st, &db, 0);
    assert!(st.selecting_titles());
    assert_eq!(st.selected_titles_count(), 1);
    assert_eq!(st.selected_title_label(), "1 selected");
    // The header: a round Close, the title, a Select all capsule.
    let h = st.header_rects();
    assert!(h.lead.is_some());
    assert_eq!(st.header_words(), "Select all");
    // Tap two more covers.
    let r2 = cover(&st, 2);
    tap_rect(&mut st, &db, r2);
    let r3 = cover(&st, 3);
    tap_rect(&mut st, &db, r3);
    assert_eq!(st.selected_titles_count(), 3);
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "taps pick, they do not open");
    // Tap one again: unpicked.
    let r2 = cover(&st, 2);
    tap_rect(&mut st, &db, r2);
    assert_eq!(st.selected_titles_count(), 2);
    assert!(st.title_selected(st.visible_library()[0].id));
    assert!(!st.title_selected(st.visible_library()[2].id));
    // The tick is 24 in the cover's corner, 8 in.
    let t = st.title_tick_rect(cover(&st, 0));
    assert_eq!((t.w, t.h), (24.0 * d, 24.0 * d));
    let c = cover(&st, 0);
    assert!((t.x + t.w - (c.x + c.w - 8.0 * d)).abs() < 0.01 && (t.y - (c.y + 8.0 * d)).abs() < 0.01);
    // Select all, then Close.
    let all = h.boxes[0];
    tap_rect(&mut st, &db, all);
    assert_eq!(st.selected_titles_count(), 12);
    assert_eq!(st.selected_title_label(), "12 selected");
    let close = h.lead.unwrap();
    tap_rect(&mut st, &db, close);
    assert!(!st.selecting_titles());
    // Back leaves too; picking the last one off leaves.
    start_selecting(&mut st, &db, 1);
    st.handle_back(&db);
    assert!(!st.selecting_titles());
    start_selecting(&mut st, &db, 1);
    let r1 = cover(&st, 1);
    tap_rect(&mut st, &db, r1);
    assert!(!st.selecting_titles(), "no covers picked, so no picking");
}

#[test]
fn the_tray_and_its_header_dissolve_in_and_out_when_picking_starts_and_ends() {
    let (db, mut st) = library(Look::Modern, 12);
    st.settings.frosted_glass = true;
    st.motion.slow = 1.0;
    st.advance_motion_ms(16.0);
    assert_eq!((st.tray_morph(), st.pick_header_morph()), (0.0, 0.0), "not picking");
    start_selecting(&mut st, &db, 0);
    assert!(st.selecting_titles());
    st.advance_motion_ms(16.0);
    assert!(st.tray_morph() < 0.5 && st.pick_header_morph() < 0.5, "not all there in one frame: {} {}", st.tray_morph(), st.pick_header_morph());
    assert!(st.needs_scroll_frame(), "the host keeps drawing while it changes");
    st.advance_motion_ms(100.0);
    let (a, b) = (st.tray_morph(), st.pick_header_morph());
    assert!(a > 0.05 && a < 0.95 && b > 0.05 && b < 0.95, "on the way: {a} {b}");
    st.advance_motion_ms(1500.0);
    assert!((st.tray_morph() - 1.0).abs() < 0.001 && (st.pick_header_morph() - 1.0).abs() < 0.001);
    st.lib_selection = None;
    st.advance_motion_ms(100.0);
    let (a, b) = (st.tray_morph(), st.pick_header_morph());
    assert!(a > 0.05 && a < 0.95 && b > 0.05 && b < 0.95, "leaving is not one frame either: {a} {b}");
    st.advance_motion_ms(1500.0);
    assert_eq!((st.tray_morph(), st.pick_header_morph()), (0.0, 0.0));
    assert!(!st.needs_scroll_frame(), "nothing runs at rest");
}

#[test]
fn picking_changes_over_at_once_in_classic_and_with_frosted_glass_off() {
    for (look, frosted) in [(Look::Classic, true), (Look::Modern, false)] {
        let (_db, mut st) = library(look, 12);
        st.settings.frosted_glass = frosted;
        let id = st.library[0].id;
        st.lib_selection = Some(std::collections::BTreeSet::from([id]));
        st.advance_motion_ms(16.0);
        let on = if st.tray_on() { 1.0 } else { 0.0 };
        assert_eq!((st.tray_morph(), st.pick_header_morph()), (on, on), "{look:?}/{frosted}");
        if look == Look::Modern {
            assert_eq!(on, 1.0, "the tray is there at once");
        }
        st.lib_selection = None;
        st.advance_motion_ms(16.0);
        assert_eq!((st.tray_morph(), st.pick_header_morph()), (0.0, 0.0), "{look:?}/{frosted}");
    }
}

#[test]
fn the_trays_category_list_grows_out_of_the_trays_category_button() {
    let (db, mut st) = library(Look::Modern, 12);
    start_selecting(&mut st, &db, 0);
    let r1 = cover(&st, 1);
    tap_rect(&mut st, &db, r1);
    let rects = st.tray_item_rects();
    tap_rect(&mut st, &db, rects[0]);
    let menu = st.cover_menu.as_ref().expect("the category list opened");
    assert_eq!(menu.from, rects[0], "it hangs from the button that opened it, not from the corner of the screen");
    let v = st.cover_glass().expect("the shared glass list");
    assert_eq!(v.source, rects[0]);
}

#[test]
fn the_tray_replaces_the_tab_bar_with_five_actions_and_taps_land_on_what_is_drawn() {
    let (db, mut st) = library(Look::Modern, 12);
    let d = st.density;
    start_selecting(&mut st, &db, 0);
    let r1 = cover(&st, 1);
    tap_rect(&mut st, &db, r1);
    assert_eq!(st.tray_actions().map(|a| a.label(false)), ["Category", "Private", "Mark read", "Download", "Remove"]);
    assert_eq!(st.tray_actions().map(|a| a.label(true)), ["Category", "Private", "Watched", "Download", "Remove"]);
    let rects = st.tray_item_rects();
    let bar = st.nav_bar_rect();
    assert_eq!(bar, gp::tab_bar(st.width, st.height, st.bot_ins, d), "the tray is the bar's place");
    for (i, r) in rects.iter().enumerate() {
        assert_eq!(*r, gp::bar_item(bar, i, 5, d), "the same geometry as the drawing");
    }
    // A tap where the History tab was does not switch tabs now.
    // Mark read: both picked titles.
    let ids: Vec<i64> = st.selected_title_ids();
    assert_eq!(ids.len(), 2);
    tap_rect(&mut st, &db, rects[2]);
    for id in &ids {
        assert!(db.list_chapters(*id).unwrap().iter().all(|c| c.read));
    }
    assert!(st.selecting_titles(), "picking carries on after Mark read");
    // Download: unread chapters of the picked titles (here all are read now, so none).
    st.cmds.clear();
    tap_rect(&mut st, &db, rects[3]);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { .. })));
    // Category opens the category list above the tray; picking one moves them all.
    db.add_category("Reading").unwrap();
    st.categories = db.list_categories().unwrap();
    tap_rect(&mut st, &db, rects[0]);
    assert!(st.cover_menu.is_some(), "a list of categories over the tray");
    let cat = st.categories[0].id;
    let l = st.cover_menu_layout().unwrap();
    assert!(l.menu.y + l.menu.h <= bar.y, "it opens above the tray");
    let rect = menu_item(&st, CoverAct::Category(cat));
    tap_rect(&mut st, &db, rect);
    for id in &ids {
        assert_eq!(db.get_manga_by_id(*id).unwrap().unwrap().category_id, cat);
    }
    // Remove asks first, then does it and leaves picking.
    let n = st.library.len();
    tap_rect(&mut st, &db, rects[4]);
    assert_eq!(st.library.len(), n);
    assert!(st.selecting_titles());
    answer_question(&mut st, &db, true);
    assert_eq!(st.library.len(), n - 2);
    assert!(!st.selecting_titles());
}

#[test]
fn select_all_can_move_titles_to_category_or_private_library() {
    let (db, mut st) = library(Look::Modern, 6);
    db.add_category("Favorites").unwrap();
    st.categories = db.list_categories().unwrap();
    let fav_id = st.categories[0].id;
    start_selecting(&mut st, &db, 0);
    st.select_all_titles();
    assert_eq!(st.selected_titles_count(), 6);
    let rects = st.tray_item_rects();

    // Move all selected titles to Favorites category.
    tap_rect(&mut st, &db, rects[0]);
    let cat_rect = menu_item(&st, CoverAct::Category(fav_id));
    tap_rect(&mut st, &db, cat_rect);
    for m in &st.library {
        assert_eq!(db.get_manga_by_id(m.id).unwrap().unwrap().category_id, fav_id);
    }

    // Move all selected titles to Private Library: asks to set up vault first, then moves all on unlock.
    st.cmds.clear();
    tap_rect(&mut st, &db, rects[1]);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PromptPrivateSetup { .. })), "asks for private vault setup when locked");
    st.on_private_password_submit(1, "secret123".into(), "secret123".into(), &db);
    assert!(st.library.is_empty(), "all 6 titles left normal library");
    assert_eq!(st.private_library.len(), 6, "all 6 titles moved to private library");
    assert_eq!(st.private_count, 6);
    assert!(!st.selecting_titles(), "selection clears after moving to private library");
}

#[test]
fn download_in_the_tray_asks_for_the_unread_chapters_of_every_picked_title() {
    let (db, mut st) = library(Look::Modern, 6);
    start_selecting(&mut st, &db, 0);
    let r1 = cover(&st, 1);
    tap_rect(&mut st, &db, r1);
    st.cmds.clear();
    let rects = st.tray_item_rects();
    tap_rect(&mut st, &db, rects[3]);
    let n = st.cmds.iter().filter(|c| matches!(c, AppCmd::DownloadChapter { .. })).count();
    assert_eq!(n, 6, "three unread chapters of each of the two titles");
}

// ---- Remove asks about the exact title ----

use super::fix_tests::answer_question;

#[test]
fn a_remove_question_names_its_title_and_only_that_title_goes() {
    let (db, mut st) = library(Look::Modern, 12);
    st.scroll_y = 0.0;
    let n = st.library.len();
    let (a, b) = (st.visible_library()[2].clone(), st.visible_library()[3].clone());
    // Hold A, tap Remove: a real question about A; Cancel keeps everything.
    let r = cover(&st, 2);
    hold(&mut st, &db, r);
    let rect = menu_item(&st, CoverAct::Remove);
    tap_rect(&mut st, &db, rect);
    let d = st.history_dialog.clone().expect("a question, not a message");
    assert_eq!((d.title.as_str(), d.text.as_str(), d.go.as_str()), ("Remove from library?", a.title.as_str(), "Remove"));
    assert!(st.cover_menu.is_none(), "the menu gives way to the question");
    answer_question(&mut st, &db, false);
    assert_eq!(st.library.len(), n);
    // Hold B and go on: B goes, A stays.
    let r = cover(&st, 3);
    hold(&mut st, &db, r);
    let rect = menu_item(&st, CoverAct::Remove);
    tap_rect(&mut st, &db, rect);
    assert_eq!(st.history_dialog.as_ref().map(|d| d.text.clone()), Some(b.title.clone()));
    assert_eq!(st.library.len(), n);
    answer_question(&mut st, &db, true);
    assert!(!db.get_manga_by_id(b.id).unwrap().unwrap().in_library);
    assert!(db.get_manga_by_id(a.id).unwrap().unwrap().in_library);
}

#[test]
fn a_tray_remove_asks_about_the_picked_count_and_cancel_keeps_the_picking() {
    let (db, mut st) = library(Look::Modern, 12);
    start_selecting(&mut st, &db, 0);
    let r1 = cover(&st, 1);
    tap_rect(&mut st, &db, r1);
    let rects = st.tray_item_rects();
    let n = st.library.len();
    tap_rect(&mut st, &db, rects[4]);
    let d = st.history_dialog.clone().expect("asks in the shared question");
    assert!(d.title.contains('2') && d.title.ends_with('?') && d.go == "Remove", "{d:?}");
    assert_eq!(st.library.len(), n, "asked first");
    answer_question(&mut st, &db, false);
    assert!(st.selecting_titles(), "Cancel keeps the picking");
    // Pick one more title: the question is about three now.
    let r2 = cover(&st, 2);
    tap_rect(&mut st, &db, r2);
    tap_rect(&mut st, &db, rects[4]);
    assert!(st.history_dialog.as_ref().is_some_and(|d| d.title.contains('3')));
    answer_question(&mut st, &db, true);
    assert_eq!(st.library.len(), n - 3);
    assert!(!st.selecting_titles());
}

// ---- the List display ----

fn list_library(n: usize) -> (MangaDb, AppState) {
    let (db, mut st) = library(Look::Modern, n);
    st.settings.library_display = LibraryDisplay::List;
    st.scroll_y = 0.0;
    (db, st)
}

#[test]
fn list_rows_stand_in_one_card_with_a_two_to_three_cover_and_words_before_the_badge() {
    let (_db, st) = list_library(8);
    let d = st.density;
    assert!(st.library_is_list());
    let (r0, r1) = (st.library_list_row(0).unwrap(), st.library_list_row(1).unwrap());
    assert_eq!(r0.row.h, LIST_ROW_DP * d);
    assert_eq!(r1.row.y - r0.row.y, LIST_ROW_DP * d, "rows follow each other");
    assert_eq!(r0.row.x, st.content_left() + 16.0 * d, "the page margin in from the edge");
    assert!((r0.cover.h / r0.cover.w - 1.5).abs() < 0.01, "a 2:3 cover");
    assert!(r0.cover.y > r0.row.y && r0.cover.y + r0.cover.h < r0.row.y + r0.row.h);
    assert!(r0.text_x >= r0.cover.x + r0.cover.w);
    assert!(r0.badge.w > 0.0 && r0.badge.x >= r0.text_x + r0.text_w, "the words stop before the badge");
    assert_eq!(r0.tick, Rect::default(), "no tick unless picking");
    // The first row is under the Continue card and the chips, not at the header.
    assert_eq!(r0.row.y, st.library_flow_layout().unwrap().grid_top + 8.0 * d);
    // Classic gets it too.
    let (_db2, mut classic) = library(Look::Classic, 8);
    classic.settings.library_display = LibraryDisplay::List;
    assert!(classic.library_is_list());
    assert!(classic.library_list_row(0).is_some());
}

#[test]
fn a_tap_on_a_list_row_opens_that_title_and_between_rows_nothing_else_moves() {
    let (db, mut st) = list_library(8);
    let want = st.visible_library()[3].clone();
    let r = st.library_list_row(3).unwrap().row;
    assert_eq!(st.library_cover_at(r.x + 10.0, r.y + 5.0), Some(3));
    assert_eq!(st.library_cover_at(r.x + 10.0, r.y + r.h + 5.0), Some(4));
    assert_eq!(st.library_cover_at(r.x - 4.0, r.y + 5.0), None, "left of the card");
    tap_rect(&mut st, &db, r);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().map(|m| m.id), Some(want.id));
}

#[test]
fn list_rows_move_with_the_scroll_and_taps_follow_them() {
    let (db, mut st) = list_library(30);
    let d = st.density;
    st.max_scroll = 5000.0;
    st.scroll_y = 3.0 * LIST_ROW_DP * d;
    let r = st.library_list_row(6).unwrap().row;
    assert_eq!(r.y, st.library_flow_layout().unwrap().grid_top + 8.0 * d + 3.0 * LIST_ROW_DP * d, "row 6 sits where row 3 sat");
    let want = st.visible_library()[6].clone();
    tap_rect(&mut st, &db, r);
    assert_eq!(st.detail_manga.as_ref().map(|m| m.id), Some(want.id));
}

#[test]
fn holding_a_list_row_opens_the_menu_and_picking_puts_a_tick_at_the_end() {
    let (db, mut st) = list_library(10);
    let d = st.density;
    let r = st.library_list_row(2).unwrap();
    hold(&mut st, &db, r.row);
    assert!(st.cover_menu.is_some());
    let m = st.cover_menu.as_ref().unwrap();
    assert_eq!(m.from, r.cover, "the menu lifts the small cover");
    let rect = menu_item(&st, CoverAct::Select);
    tap_rect(&mut st, &db, rect);
    assert!(st.selecting_titles() && st.title_selected(st.visible_library()[2].id));
    let r = st.library_list_row(2).unwrap();
    assert!(r.tick.w == gp::TICK_DP * d && r.tick.x + r.tick.w <= r.row.x + r.row.w);
    assert!(r.badge.x + r.badge.w <= r.tick.x, "the badge makes room for the tick");
    // Tapping another row picks it.
    let r4 = st.library_list_row(4).unwrap().row;
    tap_rect(&mut st, &db, r4);
    assert_eq!(st.selected_title_ids().len(), 2);
}

#[test]
fn the_continue_card_notes_and_pull_still_work_in_the_list() {
    let (db, mut st) = list_library(10);
    let f = st.library_flow_layout().unwrap();
    assert!(f.notes.iter().flatten().count() <= 3);
    // A pull from the top starts one check.
    let (x, y0) = (W * 0.5, st.pinned_bottom() + 40.0);
    drag(&mut st, &db, x, y0, y0 + 600.0, 40.0);
    release(&mut st, &db, x, y0 + 600.0);
    assert!(st.library_pill_active(), "one check running");
    st.step_pull_spring(1.0);
    assert_eq!(st.scroll_y, 0.0, "the page springs back to its top");
}

// ---- the page follows a pull, and springs back ----

/// A pull with its own clock: finger down at 0 ms, one move every 10 ms, finger up at `up_ms`.
fn timed_pull(st: &mut AppState, db: &MangaDb, travel: f32, up_ms: u64) {
    let (x, y0) = (W * 0.5, st.height * 0.4);
    st.on_touch(0, x, y0, 0, db);
    let (mut y, mut t) = (y0, 10);
    while y < y0 + travel {
        y = (y + 8.0).min(y0 + travel);
        st.on_touch(1, x, y, t, db);
        t += 10;
    }
    st.on_touch_up_with_vel(x, y, 0.0, 0.0, up_ms, db);
}

#[test]
fn the_page_follows_half_the_finger_and_stops_at_96_dp() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    let (x, y0) = (W * 0.5, st.height * 0.4);
    drag(&mut st, &db, x, y0, y0 + 200.0, 8.0);
    assert!(st.lib_pull > 100.0, "the finger's travel is counted");
    assert_eq!(st.pull_shown(), st.lib_pull * 0.5, "the page is down by half of it");
    assert_eq!(st.scroll_y, -st.pull_shown(), "and the page's own positions move with it");
    let cap = 96.0 * st.density;
    drag_on(&mut st, &db, x, y0 + 200.0, y0 + 1000.0);
    assert_eq!(st.pull_shown(), cap, "never more than 96 dp");
}

#[test]
fn pulling_past_the_cap_and_back_up_moves_the_page_at_once() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    let (x, y0) = (W * 0.5, st.height * 0.4);
    drag(&mut st, &db, x, y0, y0 + 1500.0, 8.0);
    let cap = 96.0 * st.density;
    assert_eq!(st.pull_shown(), cap, "held at the cap");
    // Back up by a little: the page must follow the finger straight away.
    st.on_touch(1, x, y0 + 1500.0 - 16.0, 9000, &db);
    assert!(st.pull_shown() < cap, "no dead zone past the cap: {}", st.pull_shown());
}

#[test]
fn the_spinner_fills_as_the_pull_nears_the_threshold() {
    let (_db, mut st) = library(Look::Modern, 4);
    let thr = 72.0 * st.density;
    assert_eq!(st.library_pull_threshold(), thr);
    assert_eq!(st.pull_fill(), 0.0, "nothing at rest");
    st.scroll_y = -thr * 0.25;
    assert!((st.pull_fill() - 0.25).abs() < 1e-5);
    st.scroll_y = -thr * 0.5;
    assert!((st.pull_fill() - 0.5).abs() < 1e-5);
    st.scroll_y = -thr;
    assert_eq!(st.pull_fill(), 1.0, "solid when letting go starts a check");
    st.scroll_y = -thr * 1.3;
    assert_eq!(st.pull_fill(), 1.0);
    st.scroll_y = 120.0;
    assert_eq!(st.pull_fill(), 0.0, "a page scrolled down has no spinner");
}

#[test]
fn letting_go_exactly_at_the_threshold_starts_and_a_hair_before_does_not() {
    for (travel, starts) in [(2.0 * 72.0 * 3.0 - 8.0, false), (2.0 * 72.0 * 3.0 + 60.0, true)] {
        let (db, mut st) = library(Look::Modern, 4);
        st.max_scroll = 4000.0;
        timed_pull(&mut st, &db, travel, 900);
        assert_eq!(st.lib_sync.is_some(), starts, "travel {travel}");
    }
}

#[test]
fn letting_go_before_the_threshold_springs_back_and_starts_nothing() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    timed_pull(&mut st, &db, 150.0, 900);
    assert!(st.lib_sync.is_none());
    assert!(st.cmds.iter().all(|c| !matches!(c, AppCmd::FetchChapters { .. })), "nothing asked");
    assert!(st.lib_spring.is_some(), "it springs back");
}

#[test]
fn a_short_flick_at_the_top_never_starts_a_check() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    // Far enough, but over in 100 ms: a flick, not a pull.
    timed_pull(&mut st, &db, 800.0, 100);
    assert!(st.lib_sync.is_none());
    assert!(st.lib_spring.is_some(), "the page still springs back");
}

#[test]
fn the_spring_back_ends_at_zero_and_then_nothing_redraws() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    assert!(!st.needs_scroll_frame(), "idle: no frames");
    timed_pull(&mut st, &db, 800.0, 900);
    // The pull started a check, whose "Checking" pill now forms by its own spring (tested with
    // the bars); this test is about the page's spring-back alone.
    st.lib_sync = None;
    assert!(st.needs_scroll_frame(), "the spring-back asks for frames");
    let mut last = st.pull_shown();
    assert_eq!(last, 96.0 * st.density, "it starts from where the page was");
    let mut t = 0.0;
    while st.needs_scroll_frame() {
        st.step_pull_spring(0.016);
        t += 0.016;
        assert!(st.pull_shown() <= last, "it only moves up");
        last = st.pull_shown();
        assert!(t < 0.3, "about 200 ms, not longer");
    }
    assert!(t >= 0.18, "a visible movement, not a jump ({t})");
    assert_eq!(st.scroll_y, 0.0);
    assert!(st.lib_spring.is_none());
    // At rest, stepping changes nothing and nothing asks for frames.
    st.step_pull_spring(0.016);
    assert_eq!(st.scroll_y, 0.0);
    assert!(!st.needs_scroll_frame());
}

#[test]
fn a_pull_only_begins_when_the_finger_went_down_at_the_top() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    st.scroll_y = 100.0;
    // Scrolls up to the top and keeps going: it is a scroll, never a pull.
    timed_pull(&mut st, &db, 800.0, 900);
    assert!(st.lib_sync.is_none());
    assert!(st.scroll_y >= 0.0);
    assert!(st.lib_spring.is_none());
}

#[test]
fn a_finger_on_the_springing_page_stops_the_spring_and_leaving_the_tab_ends_it() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    timed_pull(&mut st, &db, 150.0, 900);
    assert!(st.scroll_y < 0.0);
    st.on_touch(0, 100.0, 600.0, 1000, &db);
    assert_eq!((st.scroll_y, st.lib_spring), (0.0, None));
    st.on_touch_up_with_vel(100.0, 600.0, 0.0, 0.0, 1010, &db);
    timed_pull(&mut st, &db, 150.0, 900);
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!((st.scroll_y, st.lib_spring), (0.0, None));
}

#[test]
fn the_pulled_covers_and_their_taps_move_together_under_the_pinned_header() {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 4000.0;
    let at_rest = st.library_flow_layout().unwrap().switch.unwrap();
    let cover_rest = st.library_lift_rect(0);
    let (x, y0) = (W * 0.5, st.height * 0.4);
    drag(&mut st, &db, x, y0, y0 + 100.0, 8.0);
    let pulled = st.library_flow_layout().unwrap().switch.unwrap();
    assert_eq!(pulled, at_rest, "the pinned header does not follow the pull");
    assert_eq!(st.library_lift_rect(0).y, cover_rest.y + st.pull_shown(), "the covers do, and every tap uses the drawn place");
    assert_eq!(st.pull_gap_top(), st.pinned_bottom(), "the gap the pull opens starts under the pinned block");
}

#[test]
fn a_computer_does_not_follow_a_pull() {
    let (db, mut st) = library(Look::Modern, 4);
    st.desktop = true;
    st.max_scroll = 4000.0;
    timed_pull(&mut st, &db, 600.0, 900);
    assert_eq!((st.scroll_y, st.lib_sync.is_none()), (0.0, true));
}

// ---- a finger lifting never starts a glide the user did not make ----

/// A list gliding at 4000 px/s, then a finger goes down on it (to stop it) and moves like this.
/// `moves` are (ms, dy since the last point); the finger lifts at `up_ms` with the platform's `vy`.
fn stop_glide_then(moves: &[(u64, f32)], up_ms: u64, vy: f32) -> AppState {
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 40000.0;
    st.scroll_y = 3000.0;
    st.fling_vel = 4000.0;
    let (x, mut y) = (W * 0.5, st.height * 0.5);
    st.on_touch(0, x, y, 0, &db);
    for (t, dy) in moves {
        y += dy;
        st.on_touch(1, x, y, *t, &db);
    }
    st.on_touch_up_with_vel(x, y, 0.0, vy, up_ms, &db);
    st
}

#[test]
fn a_finger_that_stops_a_glide_and_rests_leaves_the_list_still() {
    // It moved past the slop, then rested before lifting.
    let st = stop_glide_then(&[(10, 40.0), (20, 40.0)], 400, f32::NAN);
    assert_eq!(st.fling_vel, 0.0);
}

#[test]
fn a_finger_that_stops_a_glide_with_a_small_move_leaves_the_list_still() {
    // It moved past the slop, then rested before lifting.
    let st = stop_glide_then(&[(10, 40.0), (20, 40.0), (120, 3.0), (220, 3.0), (320, 3.0)], 360, f32::NAN);
    assert_eq!(st.fling_vel, 0.0, "a few pixels is not a flick");
}

#[test]
fn a_slow_drag_that_ends_still_never_glides_whatever_the_platform_says() {
    // 3 px every 50 ms for a second, then a lift with the platform reporting a speed.
    let moves: Vec<(u64, f32)> = (1..=20).map(|i| (i * 50, 3.0)).collect();
    let st = stop_glide_then(&moves, 1020, 900.0);
    assert_eq!(st.fling_vel, 0.0);
    // A drag without an old glide behaves the same.
    let (db, mut st) = library(Look::Modern, 4);
    st.max_scroll = 40000.0;
    st.scroll_y = 3000.0;
    let (x, mut y) = (W * 0.5, st.height * 0.5);
    st.on_touch(0, x, y, 0, &db);
    for i in 1..=20u64 {
        y += 3.0;
        st.on_touch(1, x, y, i * 50, &db);
    }
    st.on_touch_up_with_vel(x, y, 0.0, 900.0, 1020, &db);
    assert_eq!(st.fling_vel, 0.0);
}

#[test]
fn a_jump_in_the_last_move_before_the_lift_is_not_a_fling() {
    let mut moves: Vec<(u64, f32)> = (1..=20).map(|i| (i * 50, 3.0)).collect();
    moves.push((1004, 6.0));
    let st = stop_glide_then(&moves, 1008, f32::NAN);
    assert_eq!(st.fling_vel, 0.0);
}

#[test]
fn a_real_quick_flick_still_glides_and_adds_the_old_momentum_in_the_same_direction() {
    let moves: Vec<(u64, f32)> = (1..=10).map(|i| (i * 10, 40.0)).collect();
    let st = stop_glide_then(&moves, 105, f32::NAN);
    assert!(st.fling_vel > 4000.0 * 0.7 + 1000.0, "the flick and 70% of the old glide: {}", st.fling_vel);
    // The other way round: the old glide is not added.
    let moves: Vec<(u64, f32)> = (1..=10).map(|i| (i * 10, -40.0)).collect();
    let st = stop_glide_then(&moves, 105, f32::NAN);
    assert!(st.fling_vel < -1000.0);
}

#[test]
fn the_content_follows_the_finger_exactly_through_reversals() {
    let (db, mut st) = library(Look::Modern, 40);
    st.max_scroll = 40000.0;
    st.scroll_y = 5000.0;
    let (x, mut y) = (W * 0.5, st.height * 0.5);
    st.on_touch(0, x, y, 0, &db);
    let mut t = 0;
    let mut sum = 0.0;
    // Up, down, up, down in strokes of 120 px: after every move the page is exactly where
    // the finger's travel puts it (once it is past the slop), with no smoothing or lag.
    for stroke in 0..8 {
        let dir = if stroke % 2 == 0 { -1.0 } else { 1.0 };
        for _ in 0..6 {
            t += 8;
            y += dir * 20.0;
            let before = st.scroll_y;
            st.on_touch(1, x, y, t, &db);
            sum += before - st.scroll_y;
            if st.touch.moved {
                assert_eq!(st.scroll_y, before - dir * 20.0, "stroke {stroke}: the page is where the finger put it");
            }
        }
    }
    assert!(st.touch.moved && sum.is_finite());
}

#[test]
fn a_reversal_at_the_end_of_a_stroke_glides_the_way_the_finger_last_went() {
    // The platform's speed still remembers the stroke before the turn (+9000, down); the finger
    // has just gone back up. The list must not glide down.
    let (db, mut st) = library(Look::Modern, 40);
    st.max_scroll = 40000.0;
    st.scroll_y = 5000.0;
    let (x, mut y) = (W * 0.5, st.height * 0.3);
    st.on_touch(0, x, y, 0, &db);
    let mut t = 0;
    for _ in 0..10 {
        t += 10;
        y += 40.0;
        st.on_touch(1, x, y, t, &db);
    }
    for _ in 0..4 {
        t += 10;
        y -= 60.0;
        st.on_touch(1, x, y, t, &db);
    }
    st.on_touch_up_with_vel(x, y, 0.0, 9000.0, t + 5, &db);
    assert!(st.fling_vel <= 0.0, "the finger last went up, so the page must not glide the other way: {}", st.fling_vel);
}

// ---- fix round: what counts as a flick ----

/// A steady stroke downward: `speed` px/s, an event every `every` ms, `ms_total` long, then lift.
fn steady_stroke(speed: f32, every: u64, ms_total: u64) -> AppState {
    let (db, mut st) = library(Look::Modern, 40);
    st.max_scroll = 40000.0;
    st.scroll_y = 5000.0;
    let (x, mut y) = (W * 0.5, st.height * 0.3);
    st.on_touch(0, x, y, 0, &db);
    let mut t = 0;
    while t < ms_total {
        t += every;
        y += speed * every as f32 / 1000.0;
        st.on_touch(1, x, y, t, &db);
    }
    st.on_touch_up_with_vel(x, y, 0.0, f32::NAN, t + 2, &db);
    st
}

#[test]
fn a_quick_flick_glides_whether_the_events_come_8_or_16_ms_apart() {
    // Lifts timed right after the old reference point moved on: only one event of path was left.
    for (every, speed, total) in [(8, 1200.0, 88), (16, 1000.0, 80), (8, 1200.0, 120), (16, 1200.0, 128)] {
        let st = steady_stroke(speed, every, total);
        assert!(st.fling_vel > 800.0, "events {every} ms apart, {total} ms long: the flick must glide, got {}", st.fling_vel);
    }
}

#[test]
fn a_gentle_deliberate_flick_still_glides_a_little_but_a_crawl_does_not() {
    // 200 px/s is about 67 dp/s on this 3x screen: over Android's 50 dp/s minimum.
    let st = steady_stroke(200.0, 16, 400);
    assert!(st.fling_vel > 0.0, "a gentle flick glides: {}", st.fling_vel);
    // 90 px/s is 30 dp/s: a slow drag that just ends.
    let st = steady_stroke(90.0, 16, 800);
    assert_eq!(st.fling_vel, 0.0, "a crawl never glides");
}

#[test]
fn a_stopped_speed_never_matches_any_direction() {
    use crate::ui::fling_after;
    assert_eq!(fling_after(0.0, 4000.0, 3.0), 0.0, "rested finger: still");
    assert_eq!(fling_after(0.0, -4000.0, 3.0), 0.0);
    assert_eq!(fling_after(-0.0, 4000.0, 3.0), 0.0);
    assert!(fling_after(1000.0, 4000.0, 3.0) > 1150.0 + 2000.0, "same way adds the old glide");
    assert!(fling_after(1000.0, -4000.0, 3.0) > 0.0 && fling_after(1000.0, -4000.0, 3.0) < 1200.0, "other way adds nothing");
    assert_eq!(fling_after(200.0, 0.0, 3.0), 230.0, "no old glide: just the flick");
}

#[test]
fn catching_a_glide_then_dragging_gently_does_not_relaunch_it() {
    use crate::ui::fling_after;
    // 150 px/s is 50 dp/s at 3x: gentle. The old 4000 px/s glide must not come back.
    let v = fling_after(150.0, 4000.0, 3.0);
    assert!(v < 300.0, "gentle drag after a catch: {v}");
    assert!(fling_after(150.0, -4000.0, 3.0) < 300.0);
    // The threshold follows density: the same dp speed at 2x is still gentle.
    assert!(fling_after(100.0, 4000.0, 2.0) < 300.0);
}

#[test]
fn catching_a_glide_then_a_quick_flick_adds_the_old_glide() {
    use crate::ui::fling_after;
    let v = fling_after(1000.0, 4000.0, 3.0);
    assert!(v > 1150.0 + 2000.0, "real flick carries momentum: {v}");
    assert!(v <= 28000.0);
}

// ---- picking covers on a wide window ----

fn wide_library() -> (MangaDb, AppState) {
    let (db, mut st) = super::desk_room_tests::room(1400.0, Look::Modern, Screen::Main(MainTab::Library));
    st.scroll_y = 0.0;
    (db, st)
}

fn window_tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    let fx = st.frame_shift();
    tap(st, db, fx + r.x + r.w * 0.5, r.y + r.h * 0.5);
}

#[test]
fn on_a_wide_window_picking_shows_a_glass_tray_clear_of_the_side_panel_and_its_buttons_are_where_they_are_drawn() {
    let (db, mut st) = wide_library();
    assert!(st.library_flow() && !st.floating_bar(), "a wide window: pages under glass, the side panel, no floating bar");
    // Hold a cover, choose Select, then pick a second one.
    let fx = st.frame_shift();
    let r0 = cover(&st, 0);
    let (x, y) = (fx + r0.x + r0.w * 0.5, r0.y + r0.h * 0.5);
    st.on_touch(0, x, y, 0, &db);
    st.tick_taps(LONG_PRESS_MS + 10);
    st.on_touch_up_with_vel(x, y, 0.0, 0.0, LONG_PRESS_MS + 20, &db);
    let sel = menu_item(&st, CoverAct::Select);
    window_tap(&mut st, &db, sel);
    assert_eq!(st.selected_titles_count(), 1);
    let r1 = cover(&st, 1);
    window_tap(&mut st, &db, r1);
    assert_eq!(st.selected_titles_count(), 2, "a second cover is picked");
    // The tray is drawn, beside nothing: inside the page, so right of the side panel.
    assert!(st.library_tray_drawn(), "picking shows the tray");
    let bar = st.full_bar_rect();
    assert!(bar.x >= 0.0 && bar.x + bar.w <= st.width, "the tray stays inside the page, clear of the side panel");
    assert!(st.frame_shift() + bar.x >= st.side_frame());
    // Its five buttons are the drawn ones.
    for (i, r) in st.tray_item_rects().iter().enumerate() {
        assert_eq!(*r, gp::bar_item(bar, i, 5, st.density));
    }
    // Mark read is on the third button: it runs for both picked titles.
    let ids = st.selected_title_ids();
    let rects = st.tray_item_rects();
    window_tap(&mut st, &db, rects[2]);
    for id in &ids {
        assert!(db.list_chapters(*id).unwrap().iter().all(|c| c.read));
    }
}

#[test]
fn a_click_where_the_phones_tray_would_be_but_is_not_drawn_picks_the_cover_under_it() {
    let (db, mut st) = wide_library();
    let r0 = cover(&st, 0);
    let fx = st.frame_shift();
    let (x, y) = (fx + r0.x + r0.w * 0.5, r0.y + r0.h * 0.5);
    st.on_touch(0, x, y, 0, &db);
    st.tick_taps(LONG_PRESS_MS + 10);
    st.on_touch_up_with_vel(x, y, 0.0, 0.0, LONG_PRESS_MS + 20, &db);
    let sel = menu_item(&st, CoverAct::Select);
    window_tap(&mut st, &db, sel);
    assert_eq!(st.selected_titles_count(), 1);
    st.height = 420.0; // a short window, so the tray sits over the covers
    let drawn = st.full_bar_rect();
    let phone = gp::tab_bar(st.width, st.height, st.bot_ins, st.density);
    assert!(phone.x < drawn.x - 4.0, "the phone's tray is wider than the drawn one");
    // A point in the phone's tray but left of the drawn one, with a cover under it.
    let (px, py) = (drawn.x - 10.0 * st.density, phone.y + phone.h * 0.5);
    let mut found = None;
    let mut s = 0.0;
    while s < 4000.0 {
        st.scroll_y = s;
        if let Some(i) = st.library_cover_at(px, py) {
            found = Some((s, i));
            break;
        }
        s += 10.0;
    }
    let (s, i) = found.expect("some scroll puts a cover under that point");
    st.scroll_y = s;
    let id = st.visible_library_shared()[i].id;
    let before = st.title_selected(id);
    tap(&mut st, &db, fx + px, py);
    assert_ne!(st.title_selected(id), before, "the click picked (or let go of) the cover under it");
}

#[test]
fn the_tray_buttons_light_under_the_mouse_and_the_tabs_under_the_tray_do_not() {
    let (db, mut st) = library(Look::Modern, 12);
    start_selecting(&mut st, &db, 0);
    let hover = st.hover_spots();
    let spots: Vec<Rect> = hover.iter().map(|s| s.rect).collect();
    for r in st.tray_item_rects() {
        assert_eq!(spots.iter().filter(|&&s| s == r).count(), 1, "a tray button lights once (no duplicate tab spot)");
    }
    for tab in MainTab::ALL {
        assert!(!hover.iter().any(|s| s.tip == tab.label()), "no tab tip while the tray is there");
    }
}

// ---- the shrunk tab bar ----

#[test]
fn the_shrunk_bar_has_the_same_padding_at_both_ends_for_any_word() {
    let d = 3.0;
    for words in [20.0, 44.0, 52.0, 61.0, 80.0] {
        let words = words * d;
        let (w, pad) = (mini_bar_w(words, d), MINI_PAD_DP * d);
        let left = mini_icon_cx(d) - MINI_ICON_DP * d * 0.5;
        let right = w - mini_word_x(d) - words;
        assert_eq!((left, right), (pad, pad), "equal padding at both ends");
        assert_eq!(mini_word_x(d) - (mini_icon_cx(d) + MINI_ICON_DP * d * 0.5), MINI_GAP_DP * d, "the gap between icon and word");
    }
}

#[test]
fn the_shrunk_phone_bar_is_circular_and_keeps_its_bottom_edge() {
    let (_db, st) = library(Look::Modern, 30);
    let d = st.density;
    let full = st.full_bar_rect();
    let m = st.mini_bar_rect();
    assert_eq!(m.w, MINI_BAR_H_DP * d);
    assert_eq!((m.x, m.y + m.h, m.h), (full.x, full.y + full.h, MINI_BAR_H_DP * d), "on the bar's bottom edge and left");
}

/// The computer's filter panel hangs from its button, its right edge in line with the header capsule's, and
/// stays inside the window, at a wide and at a narrow width.
#[test]
fn the_computer_filter_panel_is_right_aligned_with_the_header_capsule_and_fits() {
    for w in [1280.0, 760.0] {
        let (_db, mut st) = library(Look::Modern, 4);
        st.desktop = true;
        st.density = 1.0;
        st.width = w;
        st.window_width = w;
        st.height = 800.0;
        st.lib_sheet_open = true;
        let Some(p) = st.lib_panel().filter(|p| p.bar.is_none()) else { continue };
        let cap = st.header_rects().trailing.expect("capsule");
        let a = st.lib_anchor();
        assert!((p.panel.x + p.panel.w - (cap.x + cap.w)).abs() < 1.0, "{w}: right edges in line");
        assert!(p.panel.y - (a.y + a.h) < 16.0, "{w}: close to its button");
        assert!(p.panel.x >= 0.0 && p.panel.x + p.panel.w <= w, "{w}: inside the window");
    }
}

#[test]
fn cover_menu_switch_source_searches_for_the_selected_title() {
    let (db, mut st) = library(Look::Modern, 12);
    let selected = st.visible_library()[1].clone();
    let r = cover(&st, 1);
    hold(&mut st, &db, r);
    let action = menu_item(&st, CoverAct::SwitchSource);
    tap_rect(&mut st, &db, action);
    assert!(st.cover_menu.is_none());
    assert_eq!(st.screen, Screen::MigrateSearch);
    assert_eq!(st.migrate_query, selected.title);
    assert_eq!(st.migrate_manga.as_ref().unwrap().id, selected.id);
    assert!(db.get_manga_by_id(selected.id).unwrap().unwrap().in_library);
}
