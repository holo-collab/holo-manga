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
fn reader_webtoon_glide_matches_60_and_120_hz_and_stops_crisply() {
    for v0 in [600.0f32, 1500.0, 4000.0] {
        let run = |hz: f32| {
            let dt = 1.0 / hz;
            let (mut v, mut dist, mut steps, mut last) = (v0 * 3.0, 0.0f32, 0usize, 0.0f32);
            while v.abs() > 14.0 && steps < 5000 {
                let d = v.abs() * dt;
                last = d;
                dist += d;
                v = reader_glide_step(v, dt, 3.0);
                steps += 1;
            }
            (dist, steps as f32 * dt, last)
        };
        let (d60, t60, last60) = run(60.0);
        let (d120, t120, last120) = run(120.0);
        assert!((d60 - d120).abs() < 0.04 * d60, "v0={v0}: 60Hz {d60} vs 120Hz {d120}");
        assert!(t60 < 1.3 && t120 < 1.3, "v0={v0}: crisp stop t60={t60:.2}s t120={t120:.2}s");
        assert!(last60 < 0.65 && last120 < 0.35, "v0={v0}: smooth finish last60={last60:.2} last120={last120:.2}");
    }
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
