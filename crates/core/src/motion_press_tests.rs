//! A press on a small piece of glass: the springs are aimed by the pointer, the hosts are told
//! to keep drawing while anything moves and to stop when it has settled, and Classic never moves.
//! (Motion only advances in `step_scroll`; input is handled in `on_touch` and never waits on it.)

use super::*;

fn state(modern: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.look = if modern { Look::Modern } else { Look::Classic };
    (db, st)
}

fn run_to_rest(st: &mut AppState) -> usize {
    let mut frames = 0;
    while st.needs_scroll_frame() {
        std::thread::sleep(std::time::Duration::from_millis(2));
        st.step_scroll();
        frames += 1;
        assert!(frames < 2000, "never settles");
    }
    frames
}

#[test]
fn a_press_on_glass_lights_it_and_a_release_settles_back_to_rest() {
    let (db, mut st) = state(true);
    assert!(!st.needs_scroll_frame(), "idle: nothing asks for frames");
    st.on_touch(0, 300.0, 200.0, 1000, &db);
    st.press_over = Some(false); // what the drawing reports when the pointer is on a button
    assert!(st.needs_scroll_frame(), "a press asks for frames");
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(3));
        st.step_scroll();
    }
    assert!(st.motion.press[0].x > 0.9, "lit: {}", st.motion.press[0].x);
    assert!(st.motion.scale[0].x > 1.02 && st.motion.scale[0].x < 1.03, "a button grows 2.7%: {}", st.motion.scale[0].x);
    st.on_touch(2, 300.0, 200.0, 1100, &db);
    run_to_rest(&mut st);
    assert_eq!(st.motion.press[0].x, 0.0);
    assert_eq!(st.motion.scale[0].x, 1.0);
    assert!(!st.needs_scroll_frame(), "settled: the host stops drawing");
}

#[test]
fn a_bar_grows_one_percent() {
    let (db, mut st) = state(true);
    // (300, 2200) is on the tab bar. With Frosted glass on the tab bar no longer grows (its mark
    // lifts as a lens instead, see the tests below), so this keeps the 1% growth for a bar
    // with the glass off.
    st.settings.frosted_glass = false;
    st.on_touch(0, 300.0, 2200.0, 1000, &db);
    st.press_over = Some(true);
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(3));
        st.step_scroll();
    }
    assert!((st.motion.scale[0].x - 1.01).abs() < 0.003, "{}", st.motion.scale[0].x);
}

#[test]
fn reduced_motion_lights_the_glass_but_does_not_grow_it() {
    let (db, mut st) = state(true);
    st.set_system_reduced(true); // the device asks for less motion
    st.on_touch(0, 300.0, 200.0, 1000, &db);
    st.press_over = Some(false);
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(3));
        st.step_scroll();
    }
    assert!(st.motion.press[0].x > 0.9);
    assert_eq!(st.motion.scale[0].x, 1.0);
}

#[test]
fn a_drag_turns_the_press_off() {
    let (db, mut st) = state(true);
    st.on_touch(0, 300.0, 200.0, 1000, &db);
    st.press_over = Some(false);
    st.step_scroll();
    st.on_touch(1, 300.0, 500.0, 1040, &db);
    assert_eq!(st.glass_press_goal(), 0.0);
}

#[test]
fn classic_never_moves() {
    let (db, mut st) = state(false);
    st.on_touch(0, 300.0, 200.0, 1000, &db);
    st.press_over = Some(false);
    assert_eq!(st.glass_press_goal(), 0.0);
    st.step_scroll();
    assert!(!st.motion.moving());
}

/// The middle of the first tab's item in the phone's floating bar.
fn tab_item_middle(st: &AppState) -> (f32, f32) {
    let bar = st.nav_bar_rect();
    let it = glass_parts::bar_item(bar, 1, MainTab::ALL.len(), st.density);
    (it.x + it.w * 0.5, it.y + it.h * 0.5)
}

#[test]
fn a_press_on_the_tab_bar_lights_the_glass_but_the_bar_does_not_grow() {
    let (db, mut st) = state(true);
    st.settings.frosted_glass = true;
    assert!(st.floating_bar(), "the phone's bar");
    let (x, y) = tab_item_middle(&st);
    st.on_touch(0, x, y, 1000, &db);
    st.press_over = Some(true);
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(3));
        st.step_scroll();
    }
    assert!(st.motion.press[0].x > 0.9, "the glass still lights: {}", st.motion.press[0].x);
    assert_eq!(st.motion.scale[0].x, 1.0, "the bar stays its size, the mark lifts instead");
}

#[test]
fn a_press_on_the_tab_bar_lays_no_flat_patch_over_the_tab_with_glass_on_and_does_with_it_off() {
    let (db, mut st) = state(true);
    st.settings.frosted_glass = true;
    let (x, y) = tab_item_middle(&st);
    st.on_touch(0, x, y, 1000, &db);
    assert_eq!(st.pressed, None, "glass has its own light");
    st.on_touch(2, x, y, 1010, &db);
    st.settings.frosted_glass = false;
    st.on_touch(0, x, y, 2000, &db);
    assert!(st.pressed.is_some(), "frosted glass off keeps what it always did");
}
