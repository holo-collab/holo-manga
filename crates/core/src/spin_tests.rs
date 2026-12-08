//! The activity indicators turn by the frame clock's steps: never by the wall clock, a quarter
//! as fast under Reduce motion. A shown one alone is drawn once a step (eight times a second), not
//! at every refresh of the screen.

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
fn a_shown_indicator_alone_asks_for_no_frame_every_refresh() {
    let mut st = state();
    assert!(!st.needs_scroll_frame(), "nothing on screen: no frames wanted");
    assert_eq!(st.indicator_wake_ms(), None, "nothing on screen: no wake-ups");
    st.indicator_drawn = true;
    assert!(!st.needs_scroll_frame(), "an indicator turns by whole steps: no frame at every refresh");
    assert!(st.indicator_wake_ms().is_some(), "but the host wakes for its next step");
    // A page that asked to be drawn again at once still gets its frame.
    st.spinner_drawn = true;
    assert!(st.needs_scroll_frame());
}

/// Counts the redraws a shown indicator asks for over `ms` of the host's clock, woken every ms.
fn redraws_over(st: &mut AppState, ms: u64) -> u32 {
    let mut n = 0;
    for now in 1_000..1_000 + ms {
        if st.tick_indicator(now) {
            n += 1;
        }
    }
    n
}

#[test]
fn an_indicator_at_rest_is_drawn_once_a_step_eight_times_a_second() {
    let mut st = state();
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = false;
    st.indicator_drawn = true;
    let before = st.spin_phase();
    let n = redraws_over(&mut st, 1_000);
    assert!((7..=8).contains(&n), "one redraw per step, not one per refresh: {n}");
    // Each redraw moved its clock one whole step, so it turns as fast as when frames step it.
    assert!((st.spin_phase() - before - n as f32 / 8.0).abs() < 1e-4, "{}", st.spin_phase());
}

#[test]
fn under_reduce_motion_an_indicator_at_rest_is_drawn_twice_a_second() {
    let mut st = state();
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    st.indicator_drawn = true;
    let n = redraws_over(&mut st, 2_000);
    assert!((3..=4).contains(&n), "a quarter of the speed: {n}");
}

#[test]
fn while_a_list_glides_the_frames_turn_the_indicator_and_the_timer_stays_out() {
    let mut st = state();
    st.indicator_drawn = true;
    st.max_scroll = 10_000.0;
    st.fling_vel = 3_000.0;
    assert!(st.needs_scroll_frame());
    assert_eq!(st.indicator_wake_ms(), None, "frames come anyway");
    assert_eq!(redraws_over(&mut st, 500), 0, "no second clock turns it");
    let before = st.spin_phase();
    st.step_scroll_by(1.0 / 120.0);
    assert!(st.spin_phase() > before, "the frame step turns it");
}

#[test]
fn an_indicator_that_goes_away_stops_the_wake_ups() {
    let mut st = state();
    st.indicator_drawn = true;
    redraws_over(&mut st, 300);
    st.indicator_drawn = false;
    assert!(!st.tick_indicator(5_000));
    assert_eq!(st.indicator_wake_ms(), None);
    assert_eq!(st.spin_next_ms, None);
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
