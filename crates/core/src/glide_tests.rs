//! A flicked list glides and then stops cleanly: no slow crawl at the end.

use super::*;

/// Runs a glide at 60 frames a second; returns (distance, seconds moving, seconds spent
/// crawling slower than 20 units a second before it stopped).
fn glide(v0: f32, density: f32) -> (f32, f32, f32) {
    let (mut v, mut dist, mut t, mut crawl) = (v0, 0.0, 0.0, 0.0);
    let dt = 1.0 / 60.0;
    while v.abs() > 0.0 && t < 20.0 {
        dist += v.abs() * dt;
        if v.abs() < 20.0 * density {
            crawl += dt;
        }
        v = glide_step(v, dt, density);
        t += dt;
    }
    (dist, t, crawl)
}

#[test]
fn a_flick_ends_without_a_long_crawl() {
    for density in [1.0, 2.0, 3.0] {
        for v0 in [400.0, 2000.0, 8000.0] {
            let (_, t, crawl) = glide(v0 * density, density);
            assert!(crawl < 0.2, "density {density}, flick {v0}: crawled {crawl:.2} s");
            assert!(t < 4.0, "density {density}, flick {v0}: glided {t:.2} s");
        }
    }
}

#[test]
fn a_flick_still_glides_far() {
    // The old glide went about speed / 1.65 before stopping; keep most of that.
    let (dist, _, _) = glide(2000.0 * 3.0, 3.0);
    assert!(dist > 0.75 * 6000.0 / 1.65, "{dist}");
}

#[test]
fn letting_go_after_holding_still_does_not_glide() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.screen = Screen::Main(MainTab::More);
    st.max_scroll = 5000.0;
    st.on_touch(0, 500.0, 1500.0, 1_000, &db);
    for i in 1..=10 {
        st.on_touch(1, 500.0, 1500.0 - i as f32 * 40.0, 1_000 + i * 16, &db);
    }
    // The finger rests for half a second, then lifts.
    st.on_touch(2, 500.0, 1100.0, 1_000 + 160 + 500, &db);
    assert_eq!(st.fling_vel, 0.0);
}
