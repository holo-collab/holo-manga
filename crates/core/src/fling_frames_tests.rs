//! A glide on History or Updates moves in smoothly shrinking steps right down to rest: no jump,
//! no early cut, whatever the screen's refresh rate.

use super::*;

fn fling_steps(tab: MainTab, v0: f32, density: f32, hz: f32) -> Vec<f32> {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(density);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.screen = Screen::Main(tab);
    st.max_scroll = 1.0e7;
    st.scroll_y = 50_000.0;
    st.fling_vel = v0 * density;
    let dt = 1.0 / hz;
    let mut steps = Vec::new();
    let mut guard = 0;
    while st.needs_scroll_frame() && guard < 20_000 {
        let before = st.scroll_y;
        st.step_scroll_by(dt);
        steps.push(before - st.scroll_y);
        guard += 1;
    }
    steps
}

#[test]
fn every_frame_of_a_glide_is_a_shorter_step_than_the_one_before_down_to_rest() {
    for tab in [MainTab::History, MainTab::Updates] {
        for hz in [60.0, 90.0, 120.0] {
            for v0 in [600.0, 2500.0, 9000.0] {
                let mut steps = fling_steps(tab, v0, 2.6, hz);
                // The frame that finds the glide over moves nothing; one such frame is fine.
                if steps.last() == Some(&0.0) {
                    steps.pop();
                }
                assert!(steps.len() > 10, "{tab:?} {hz} Hz {v0}: glided {} frames", steps.len());
                for w in steps.windows(2) {
                    // Steps go the way the finger went and only ever shrink (a rounding hair aside).
                    assert!(w[0] > 0.0 && w[1] > 0.0, "{tab:?} {hz} Hz {v0}: a step went the wrong way or stopped early: {w:?}");
                    assert!(w[1] <= w[0] + 1e-3, "{tab:?} {hz} Hz {v0}: steps grew {w:?}");
                }
                // The last frame is a small step: the glide dies out, it is not cut.
                let last = *steps.last().unwrap();
                let first = steps[0];
                assert!(last < 0.6 && last < first * 0.05, "{tab:?} {hz} Hz {v0}: last step {last} after a first of {first}");
            }
        }
    }
}

#[test]
fn a_glide_covers_the_same_distance_at_every_refresh_rate() {
    for v0 in [900.0, 4000.0] {
        let far = |hz: f32| fling_steps(MainTab::History, v0, 2.6, hz).iter().sum::<f32>();
        let (a, b, c) = (far(60.0), far(90.0), far(120.0));
        assert!((a - c).abs() < 0.03 * a, "60 Hz {a} against 120 Hz {c}");
        assert!((a - b).abs() < 0.03 * a, "60 Hz {a} against 90 Hz {b}");
    }
}

fn history_state(v: f32) -> AppState {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.6);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.screen = Screen::Main(MainTab::History);
    st.max_scroll = 1.0e7;
    st.scroll_y = 50_000.0;
    st.fling_vel = v * 2.6;
    st
}

#[test]
fn frames_that_finish_unevenly_still_move_the_list_evenly() {
    // The screen refreshes every 8.333 ms; the program runs its steps 13 ms, then 5 ms apart.
    // The steps follow the display's frame times, so the glide is as smooth as when run evenly.
    let p = 8_333_333i64;
    let mut st = history_state(3000.0);
    st.frame_clock.set_period(1.0 / 120.0);
    let mut steps = Vec::new();
    let mut wall = std::time::Instant::now();
    for i in 0..30i64 {
        let target = std::time::Duration::from_millis(if i % 2 == 0 { 13 } else { 5 });
        while wall.elapsed() < target {}
        wall = std::time::Instant::now();
        let before = st.scroll_y;
        st.step_frame(10_000_000_000 + i * p);
        steps.push(before - st.scroll_y);
    }
    // The first frame is one refresh by definition; the rest follow the decay with no alternation.
    for w in steps.windows(2) {
        assert!(w[1] < w[0] && w[1] > w[0] * 0.95, "steps {:?}", &steps[..8]);
    }
}

#[test]
fn a_spring_follows_frame_times_not_wall_times() {
    let p = 8_333_333i64;
    let run = |jitter: bool| {
        let mut st = history_state(0.0);
        st.screen = Screen::Main(MainTab::Updates);
        st.scroll_y = -120.0;
        st.lib_spring = Some((120.0, 0.0));
        let mut out = Vec::new();
        for i in 0..20i64 {
            if jitter {
                let t = std::time::Instant::now();
                let d = std::time::Duration::from_millis(if i % 2 == 0 { 13 } else { 5 });
                while t.elapsed() < d {}
            }
            st.step_frame(20_000_000_000 + i * p);
            out.push(st.scroll_y);
        }
        out
    };
    let (a, b) = (run(false), run(true));
    for (x, y) in a.iter().zip(&b) {
        assert!((x - y).abs() < 1e-3, "{x} against {y}");
    }
}

#[test]
fn a_skipped_refresh_moves_exactly_two_steps() {
    let p = 8_333_333i64;
    let mut st = history_state(3000.0);
    st.step_frame(1_000_000_000);
    st.step_frame(1_000_000_000 + p);
    let a = st.scroll_y;
    st.step_frame(1_000_000_000 + 2 * p);
    let one = a - st.scroll_y;
    let b = st.scroll_y;
    st.step_frame(1_000_000_000 + 4 * p);
    let two = b - st.scroll_y;
    assert!(two > one * 1.9 && two < one * 2.05, "one {one} two {two}");
}
