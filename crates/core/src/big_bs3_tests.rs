//! Big-screen mode: the extension list scrolls the same way down as up, and a controller at rest does nothing.

use super::big_kept_samples::{extensions_tab_sample, kept_setup};
use super::big_input::InputTimer;
use super::*;

const NOW: u64 = 5_000;

fn many() -> Vec<RepoExtension> {
    (0..60)
        .map(|i| RepoExtension { name: format!("Site {i:02}"), pkg: format!("p.site{i}"), lang: "en".into(), version: "1.0.1".into(), code: 1, installed_code: if i < 3 { 1 } else { 0 }, repo_base_url: "https://x.example".into(), ..Default::default() })
        .collect()
}

fn ext_page() -> (MangaDb, AppState) {
    let (db, mut st) = extensions_tab_sample(kept_setup(1920.0, 1080.0));
    st.ext_lang_filter = "ALL".into();
    st.repo_extensions = many();
    st.scroll_y = 0.0;
    st.fit_frame();
    st.estimate_page_room();
    let n = st.filtered_repo_extensions().len();
    let (_, bottom) = st.kept_band();
    st.max_scroll = (st.page_top() + st.ext_manage_row_y(n) + 80.0 * st.density - bottom).max(0.0);
    (db, st)
}

fn hold(d: Dir) -> Vec<(u64, f32, f32)> {
    let (db, mut st) = extensions_tab_sample(kept_setup(1920.0, 1080.0));
    st.ext_lang_filter = "ALL".into();
    st.repo_extensions = many();
    st.scroll_y = 0.0;
    st.fit_frame();
    st.estimate_page_room();
    let n = st.filtered_repo_extensions().len();
    let (_, bottom) = st.kept_band();
    st.max_scroll = (st.page_top() + st.ext_manage_row_y(n) + 80.0 * st.density - bottom).max(0.0);
    st.big_focus_target();
    if d == Dir::Up {
        st.scroll_y = st.max_scroll / 2.0;
        st.big.focus = None;
        st.big_focus_target();
    }
    let mut out = vec![];
    let mut t = 5_000u64;
    st.big_input(PadEvent::Down(PadButton::Pad(d)), t, &db);
    for _ in 0..125 {
        t += 16;
        st.big_input_tick(t, &db);
        st.step_frame(16_000_000);
        out.push((t - 5000, st.kept_scroll_pos(), st.big.focus_rect.y));
    }
    out
}

/// Where the page sits after `presses` presses of `d`, each followed by a second of frames,
/// compared with where it sat the moment the press was handled.
fn drift_after_press(d: Dir) -> (f32, f32) {
    let (db, mut st) = ext_page();
    if d == Dir::Up {
        st.scroll_y = st.max_scroll / 2.0;
        st.big.focus = None;
    }
    st.big_focus_target();
    let mut worst = (0.0f32, 0.0f32);
    for k in 0..12u64 {
        st.big_press(PadButton::Pad(d), NOW + k * 100, &db);
        let at = st.kept_scroll_pos();
        for _ in 0..60 {
            st.step_frame(16_000_000);
        }
        worst.0 = worst.0.max((st.kept_scroll_pos() - at).abs());
        worst.1 = worst.1.max(st.fling_vel.abs());
    }
    worst
}

#[test]
fn a_press_scrolls_the_list_exactly_and_nothing_carries_on_after_it_down_or_up() {
    for d in [Dir::Down, Dir::Up] {
        let (drift, vel) = drift_after_press(d);
        assert!(drift < 1.0, "{d:?}: the list kept moving {drift} px by itself after a press (fling speed {vel})");
    }
}

#[test]
fn holding_down_moves_the_highlight_as_far_per_second_as_holding_up() {
    let rows = |d: Dir| {
        let w = hold(d);
        let (t, s, _) = *w.last().unwrap();
        let _ = t;
        (w.first().unwrap().1 - s).abs()
    };
    let (down, up) = (rows(Dir::Down), rows(Dir::Up));
    // Two seconds of hold at ten a second is about twenty rows of a few hundred pixels at most.
    assert!(down <= up * 1.5 + 400.0, "down travelled {down} px in two seconds, up {up}");
}

#[test]
fn a_controller_at_rest_does_nothing_and_down_and_up_repeat_at_the_same_pace() {
    // Resting stick readings a worn pad can give (the owner's pad could not be read: it was off).
    let mut t = InputTimer::default();
    let mut acts = vec![];
    for (i, (x, y)) in [(0.0, 0.0), (0.02, -0.04), (-0.05, -0.12), (0.08, -0.3), (0.0, 0.3), (0.0, -0.34)].into_iter().enumerate() {
        acts.extend(t.on_event(PadEvent::Stick { pad: 0, right: false, x, y }, i as u64 * 16));
        // The right stick only pans the player, and has its own wider dead zone.
        acts.extend(t.on_event(PadEvent::Stick { pad: 0, right: true, x: x * 0.4, y: y * 0.4 }, i as u64 * 16));
    }
    acts.extend(t.due(10_000));
    assert!(acts.is_empty(), "a resting pad acted: {acts:?}");
    let count = |y: f32| {
        let mut t = InputTimer::default();
        let mut n = t.on_event(PadEvent::Stick { pad: 0, right: false, x: 0.0, y }, 0).len();
        let mut at = 0;
        while at < 2_000 {
            at += 16;
            n += t.due(at).len();
        }
        n
    };
    assert_eq!(count(0.9), count(-0.9), "up and down repeat at the same pace");
}
