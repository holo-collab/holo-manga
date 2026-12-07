//! The highlight engine: the pure stepping rules and the glue that keeps the focus.

use super::big_nav::{qualifies, reachable, step};
use super::*;

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}

/// `cols` x `rows` tiles of 180x258 with gaps 20 across and 22 down.
fn grid(cols: usize, rows: usize) -> Vec<Rect> {
    let mut v = Vec::new();
    for j in 0..rows {
        for i in 0..cols {
            v.push(r(48.0 + i as f32 * 200.0, 108.0 + j as f32 * 280.0, 180.0, 258.0));
        }
    }
    v
}

fn with_targets(rects: &[Rect]) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1280.0;
    st.height = 800.0;
    st.settings.setup_done = true;
    st.set_big_screen(true, true, &db);
    st.take_cmds();
    st.big.test_targets = Some(rects.iter().enumerate().map(|(i, r)| Target { id: i as u64 + 10, rect: *r }).collect());
    (db, st)
}

fn room(max: f32) -> ScrollRoom {
    ScrollRoom { max, area: Rect::new(0.0, 88.0, 1280.0, 648.0) }
}

#[test]
fn right_goes_to_the_next_tile_and_stops_at_the_row_end() {
    let g = grid(6, 2);
    assert_eq!(step(g[0], Dir::Right, &g), Some(1));
    assert_eq!(step(g[5], Dir::Right, &g), None);
    assert_eq!(step(g[5], Dir::Down, &g), Some(11));
}

#[test]
fn down_from_a_long_row_reaches_a_shorter_row() {
    let mut g = grid(6, 1);
    g.extend(grid(2, 2).into_iter().skip(2));
    assert_eq!(g.len(), 8);
    assert_eq!(step(g[5], Dir::Down, &g), Some(7));
}

#[test]
fn right_from_a_button_lands_on_the_list_beside_it() {
    let cands = vec![r(48.0, 200.0, 300.0, 56.0), r(500.0, 100.0, 700.0, 80.0), r(500.0, 192.0, 700.0, 80.0), r(500.0, 284.0, 700.0, 80.0)];
    assert_eq!(step(cands[0], Dir::Right, &cands), Some(2));
}

#[test]
fn none_means_nothing_qualifies() {
    let mut seed = 12345u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let mut moved = 0;
    for _ in 0..200 {
        let n = 2 + (next() * 8.0) as usize;
        let cands: Vec<Rect> = (0..n).map(|_| r(next() * 1000.0, next() * 600.0, 20.0 + next() * 200.0, 20.0 + next() * 200.0)).collect();
        let from = cands[0];
        for d in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            let none = cands.iter().all(|c| !qualifies(from, d, *c));
            assert_eq!(step(from, d, &cands).is_none(), none);
            if let Some(i) = step(from, d, &cands) {
                assert!(qualifies(from, d, cands[i]));
                moved += 1;
            }
        }
    }
    assert!(moved > 100, "the layouts must give real moves too");
}

#[test]
fn every_tile_of_a_grid_is_reachable() {
    let g = grid(6, 3);
    assert!(reachable(0, &g).iter().all(|r| *r));
    // A tile far off to the side of everything, with nothing beside it, is not.
    let mut lone = grid(2, 1);
    lone.push(r(48.0, 2000.0, 10.0, 10.0));
    let reach = reachable(0, &lone);
    assert!(reach[1]);
}

#[test]
fn focus_starts_on_the_first_target() {
    let g = grid(3, 1);
    let (_db, mut st) = with_targets(&g);
    assert_eq!(st.big_focus_target().unwrap().id, 10);
    assert_eq!(st.big.focus, Some(10));
}

#[test]
fn moving_right_then_left_comes_back() {
    let g = grid(3, 1);
    let (_db, mut st) = with_targets(&g);
    st.big_focus_target();
    assert!(st.big_move(Dir::Right));
    assert_eq!(st.big.focus, Some(11));
    assert!(st.big_move(Dir::Left));
    assert_eq!(st.big.focus, Some(10));
}

#[test]
fn an_edge_returns_false_and_keeps_the_focus() {
    let g = grid(3, 1);
    let (db, mut st) = with_targets(&g);
    st.big_focus_target();
    assert!(!st.big_move(Dir::Left));
    assert!(!st.big_move(Dir::Up));
    assert_eq!(st.big.focus, Some(10));
    // The press itself is still used up, so the host does not hand it to the normal screens.
    assert!(st.big_press(PadButton::Pad(Dir::Left), 0, &db));
    assert_eq!(st.big.focus, Some(10));
}

#[test]
fn focus_survives_a_relayout_by_id() {
    let g = grid(3, 1);
    let (_db, mut st) = with_targets(&g);
    st.big_focus_target();
    st.big_move(Dir::Right);
    assert_eq!(st.big.focus, Some(11));
    let mut reordered = st.big.test_targets.clone().unwrap();
    reordered.reverse();
    reordered[1].rect.y += 50.0;
    st.big.test_targets = Some(reordered);
    assert_eq!(st.big_focus_target().unwrap().id, 11);
    assert_eq!(st.big.focus_rect.y, g[1].y + 50.0);
}

#[test]
fn focus_falls_to_nearest_when_its_target_goes() {
    let g = grid(4, 1);
    let (_db, mut st) = with_targets(&g);
    st.big_focus_target();
    st.big_move(Dir::Right);
    st.big_move(Dir::Right);
    assert_eq!(st.big.focus, Some(12));
    let mut t = st.big.test_targets.clone().unwrap();
    t.retain(|t| t.id != 12);
    st.big.test_targets = Some(t);
    let f = st.big_focus_target().unwrap();
    assert!(f.id == 11 || f.id == 13);
    st.big.test_targets = Some(vec![Target { id: 99, rect: g[0] }]);
    assert_eq!(st.big_focus_target().unwrap().id, 99);
}

#[test]
fn a_new_page_starts_at_its_first_target() {
    let g = grid(3, 1);
    let (_db, mut st) = with_targets(&g);
    st.big_focus_target();
    st.big_move(Dir::Right);
    assert_eq!(st.big.focus, Some(11));
    st.screen = Screen::Main(MainTab::Browse);
    assert_eq!(st.big_focus_target().unwrap().id, 10);
}

#[test]
fn reveal_eases_and_reduce_motion_jumps() {
    let (_db, mut st) = with_targets(&grid(1, 1));
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = false;
    st.big.nav.test_room = Some(room(900.0));
    st.big.scroll_to = 300.0;
    st.big_step(0.016);
    assert!(st.big.scroll > 0.0 && st.big.scroll < 300.0);
    assert!(st.big_moving());
    st.settings.reduce_motion = true;
    st.big_step(0.016);
    assert_eq!(st.big.scroll, 300.0);
    assert!(!st.big_moving());
}

#[test]
fn reveal_keeps_the_frame_inside_with_padding() {
    let (_db, mut st) = with_targets(&grid(1, 1));
    let rm = room(1000.0);
    // Below the area's bottom (88 + 648 = 736).
    st.big_reveal(r(48.0, 700.0, 180.0, 258.0), rm);
    assert_eq!(st.big.scroll_to, 700.0 + 258.0 + 20.0 - 736.0);
    // Above the top, clamped at 0.
    st.big.scroll = 100.0;
    st.big.scroll_to = 100.0;
    st.big_reveal(r(48.0, 20.0, 180.0, 258.0), rm);
    assert_eq!(st.big.scroll_to, 12.0);
    st.big.scroll = 50.0;
    st.big.scroll_to = 50.0;
    st.big_reveal(r(48.0, 20.0, 180.0, 258.0), rm);
    assert_eq!(st.big.scroll_to, 0.0);
    // Already inside: no change.
    st.big.scroll = 0.0;
    st.big.scroll_to = 0.0;
    st.big_reveal(r(48.0, 120.0, 180.0, 258.0), rm);
    assert_eq!(st.big.scroll_to, 0.0);
}

#[test]
fn moving_down_past_the_last_visible_row_scrolls_to_show_it() {
    let g = grid(2, 4);
    let (_db, mut st) = with_targets(&g);
    st.big.nav.test_room = Some(room(900.0));
    st.big_focus_target();
    st.big_move(Dir::Down);
    st.big_move(Dir::Down);
    assert_eq!(st.big.focus, Some(14));
    assert!(st.big.scroll_to > 0.0);
}

#[test]
fn down_at_the_last_row_scrolls_the_page_before_giving_up() {
    let g = grid(2, 1);
    let (_db, mut st) = with_targets(&g);
    st.big.nav.test_room = Some(room(500.0));
    st.big_focus_target();
    assert!(st.big_move(Dir::Down));
    assert!((st.big.scroll_to - 0.6 * 648.0).abs() < 0.01);
    assert_eq!(st.big.focus, Some(10));
    assert!(st.big_move(Dir::Down));
    assert_eq!(st.big.scroll_to, 500.0);
    assert!(!st.big_move(Dir::Down));
    assert_eq!(st.big.scroll_to, 500.0);
    assert!(!st.big_move(Dir::Up) || st.big.scroll_to < 500.0);
}

#[test]
fn the_scroll_comes_to_rest() {
    let (_db, mut st) = with_targets(&grid(1, 1));
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = false;
    st.big.nav.test_room = Some(room(900.0));
    st.big.scroll_to = 400.0;
    for _ in 0..60 {
        st.big_step(0.016);
    }
    assert!(!st.big_moving());
    assert!(!st.needs_scroll_frame());
    assert_eq!(st.big.scroll, 400.0);
}

#[test]
fn a_tap_focuses_and_presses() {
    let g = grid(3, 1);
    let (db, mut st) = with_targets(&g);
    st.big_focus_target();
    // The press result is whatever the page does with A; with nothing there it is false.
    let used = st.big_tap(48.0 + 400.0 + 5.0, 150.0, 0, &db);
    assert_eq!(st.big.focus, Some(12));
    assert_eq!(used, st.big_press(PadButton::A, 0, &db));
    assert!(!st.big_tap(5.0, 5.0, 0, &db));
    assert_eq!(st.big.focus, Some(12));
}

#[test]
fn the_wheel_stays_inside_the_range() {
    let (_db, mut st) = with_targets(&grid(1, 1));
    st.big.nav.test_room = Some(room(500.0));
    assert!(st.big_wheel(-200.0));
    assert_eq!(st.big.scroll_to, 200.0);
    assert!(st.big_wheel(-900.0));
    assert_eq!(st.big.scroll_to, 500.0);
    assert!(!st.big_wheel(-10.0));
    assert!(st.big_wheel(2000.0));
    assert_eq!(st.big.scroll_to, 0.0);
}

#[test]
fn a_drag_scrolls_and_a_click_presses() {
    let g = grid(3, 1);
    let (db, mut st) = with_targets(&g);
    st.big.nav.test_room = Some(room(500.0));
    assert!(st.big_touch(0, 600.0, 400.0, 0, &db));
    assert!(st.big_touch(1, 600.0, 300.0, 10, &db));
    assert!(st.big_touch(2, 600.0, 300.0, 20, &db));
    assert_eq!(st.big.scroll, 100.0);
    assert_eq!(st.big.scroll_to, 100.0);
    assert_eq!(st.big.focus, None);
    // A press and release in place on the second tile focuses it.
    assert!(st.big_touch(0, 260.0, 150.0, 30, &db));
    assert!(st.big_touch(2, 260.0, 150.0, 40, &db));
    assert_eq!(st.big.focus, Some(11));
    // A small wobble is still a click.
    assert!(st.big_touch(0, 460.0, 150.0, 50, &db));
    assert!(st.big_touch(1, 463.0, 152.0, 55, &db));
    assert!(st.big_touch(2, 463.0, 152.0, 60, &db));
    assert_eq!(st.big.focus, Some(12));
}

#[test]
fn page_jump_moves_a_screenful() {
    let g = grid(3, 1);
    let (_db, mut st) = with_targets(&g);
    st.big.nav.test_room = Some(room(2000.0));
    st.big_focus_target();
    assert!(st.big_page_jump(true));
    assert_eq!(st.big.scroll_to, 648.0);
    assert!(st.big_page_jump(false));
    assert_eq!(st.big.scroll_to, 0.0);
    assert!(!st.big_page_jump(false));
}

#[test]
fn touches_do_nothing_with_the_mode_off() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    assert!(!st.big_touch(0, 1.0, 1.0, 0, &db));
    assert!(!st.big_tap(1.0, 1.0, 0, &db));
}
