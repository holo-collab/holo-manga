//! The activity indicators turn by the frame clock's steps: never by the wall clock, a quarter
//! as fast under Reduce motion, and a shown one keeps the host stepping frames.

use super::*;

fn state() -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st
}

#[test]
fn the_indicator_clock_moves_by_the_steps_it_is_given_and_not_by_time_passing() {
    let mut st = state();
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = false;
    let before = st.spin_phase();
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(st.spin_phase(), before, "time passing alone moves nothing");
    for _ in 0..60 {
        st.step_scroll_by(1.0 / 60.0);
    }
    assert!((st.spin_phase() - before - 1.0).abs() < 0.001, "sixty steps of a sixtieth: one second");
}

#[test]
fn reduce_motion_turns_the_indicators_a_quarter_as_fast() {
    let mut st = state();
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    for _ in 0..60 {
        st.step_scroll_by(1.0 / 60.0);
    }
    assert!((st.spin_phase() - 0.25).abs() < 0.001, "{}", st.spin_phase());
}

#[test]
fn a_shown_indicator_asks_the_host_for_frame_steps_and_a_page_at_rest_does_not() {
    let mut st = state();
    assert!(!st.needs_scroll_frame(), "nothing on screen: no frames wanted");
    st.spinner_drawn = true;
    assert!(st.needs_scroll_frame());
}

#[test]
fn the_clock_wraps_on_a_whole_turn_of_every_indicator() {
    let mut st = state();
    st.spin_t = 599.99;
    st.step_scroll_by(0.02);
    assert!(st.spin_phase() < 0.1);
    // 600 s holds a whole number of turns at 8 and at 4 steps a second.
    assert_eq!((600.0_f32 * 8.0) % 8.0, 0.0);
    assert_eq!((600.0_f32 * 4.0) % 8.0, 0.0);
}
