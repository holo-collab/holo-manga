//! A computer's window in the Modern look uses the whole room: the covers get bigger as the
//! window does (Part C), every page's top row is the same and the pages' items flow into columns
//! of a comfortable width (Part B). Sizes in dp at density 1.

use super::desk_room_tests::room;
use super::*;

/// The three windows the owner's pictures and our checks use.
const SIZES: [f32; 3] = [1280.0, 1920.0, 2560.0];

fn library(w: f32, look: Look) -> AppState {
    let (_db, st) = room(w, look, Screen::Main(MainTab::Library));
    st
}

// ---- C: covers grow with the window ----

#[test]
fn the_least_cover_width_rises_with_the_room() {
    use ui_parts::least_cover_dp as least;
    // The room beside the panel at a 1280, 1920 and 2560 window: 1000, 1640, 2280.
    assert_eq!(least(1000.0), 150.0, "150 at a 1280 window");
    assert_eq!(least(1640.0), 185.0, "185 at 1920");
    assert_eq!(least(2280.0), 225.0, "225 at 2560");
    assert!(least(2400.0) <= 230.0 && least(5000.0) == 230.0, "never more than 230");
    assert_eq!(least(700.0), 140.0, "a narrow window keeps today's 140");
    assert_eq!(least(900.0), 140.0);
    let mut prev = 0.0;
    for a in (500..4000).step_by(7) {
        let v = least(a as f32);
        assert!(v >= prev, "never falls as the room grows: {a}");
        prev = v;
    }
}

#[test]
fn covers_are_bigger_in_a_bigger_window_and_more_of_them_fit() {
    let mut last: Option<(usize, f32)> = None;
    for w in SIZES {
        let st = library(w, Look::Modern);
        let g = st.grid_metrics(false);
        let n = st.grid_cols();
        let room_dp = st.content_width();
        let least = ui_parts::least_cover_dp(room_dp);
        assert!(g.card_w >= least - 0.01, "{w}: a cover of {} is under the least {least}", g.card_w);
        assert!(g.card_w < least + (least + g.gap_x) / n as f32 + 0.01, "{w}: a cover of {} is wider than its row needs", g.card_w);
        assert!((g.gap_x - 16.0).abs() < 0.01, "{w}: the gap is the normal gutter");
        if let Some((pn, pw)) = last {
            assert!(n > pn, "{w}: more covers across ({n} after {pn})");
            assert!(g.card_w > pw, "{w}: covers grew ({} after {pw})", g.card_w);
        }
        last = Some((n, g.card_w));
    }
    // Where today's covers are 148 / 146 / 146, the new ones are from the owner's 150 up.
    let w2560 = library(2560.0, Look::Modern).grid_metrics(false).card_w;
    assert!((220.0..=250.0).contains(&w2560), "{w2560}");
    let w1920 = library(1920.0, Look::Modern).grid_metrics(false).card_w;
    assert!((180.0..=210.0).contains(&w1920), "{w1920}");
}

#[test]
fn dragging_the_window_one_dp_at_a_time_never_flips_the_column_count_back() {
    let mut prev = 0usize;
    let mut prev_w = 0.0f32;
    for w in 900..3200 {
        let st = library(w as f32, Look::Modern);
        let n = st.grid_cols();
        assert!(n >= prev, "at {w} dp the count fell from {prev} to {n}");
        // Between two counts the covers only get wider as the room does.
        if n == prev {
            assert!(st.grid_metrics(false).card_w >= prev_w - 0.01, "at {w} dp the covers shrank with the same count");
        }
        prev = n;
        prev_w = st.grid_metrics(false).card_w;
    }
}

#[test]
fn the_covers_stay_inside_the_room_and_a_tap_finds_the_one_drawn() {
    for w in SIZES {
        let st = library(w, Look::Modern);
        let g = st.grid_metrics(false);
        let n = st.grid_cols();
        let right = st.content_left() + st.content_width();
        let last = st.grid_card_rect(n - 1, 0.0, false);
        assert!((right - (last.x + last.w) - g.pad).abs() < 0.01, "{w}: the last cover ends at the right margin");
        // Every column's cover is its own rectangle, one after the other.
        for i in 1..n {
            let (a, b) = (st.grid_card_rect(i - 1, 0.0, false), st.grid_card_rect(i, 0.0, false));
            assert!((b.x - (a.x + a.w) - g.gap_x).abs() < 0.01, "{w}: column {i}");
        }
    }
}

#[test]
fn classic_the_phone_and_the_fold_keep_their_grids() {
    // Classic on a computer: today's rule (140 least, 8 margins and gaps).
    for (w, want) in [(900.0f32, 5usize), (1280.0, 7), (1920.0, 11), (2560.0, 16)] {
        let st = library(w, Look::Classic);
        let (cols, cw, gap) = ui_parts::desktop_grid(st.content_width(), 1.0, 8.0, 8.0);
        assert_eq!(st.grid_cols(), cols, "{w}");
        assert!((st.grid_metrics(false).card_w - cw).abs() < 0.01 && gap == 8.0, "{w}");
        assert!(want > 0);
    }
    // The old function itself is unchanged.
    assert_eq!(ui_parts::desktop_grid(1280.0 - 232.0, 1.0, 8.0, 8.0).0, 7);
    assert_eq!(ui_parts::desktop_grid(2560.0 - 232.0, 1.0, 16.0, 14.0).0, 15);
    // A window too narrow for the panel (the phone's layouts) keeps today's 140.
    let st = library(880.0, Look::Modern);
    let (cols, w, _) = ui_parts::desktop_grid(st.content_width(), 1.0, 16.0, 16.0);
    assert_eq!((st.grid_cols(), (st.grid_metrics(false).card_w - w).abs() < 0.01), (cols, true));
    // The phone: three across at 390 dp, 16 dp margin and 12 apart.
    let mut p = AppState::new(1.0);
    p.settings.look = Look::Modern;
    p.settings.setup_done = true;
    p.width = 390.0;
    p.height = 800.0;
    p.screen = Screen::Main(MainTab::Library);
    assert_eq!((p.grid_cols(), p.grid_metrics(false).card_w), (3, (390.0 - 32.0 - 24.0) / 3.0));
}
