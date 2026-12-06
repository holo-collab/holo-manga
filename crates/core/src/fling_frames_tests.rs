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
