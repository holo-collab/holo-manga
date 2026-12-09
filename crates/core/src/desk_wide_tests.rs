//! A computer's window in the Modern look uses the whole room: the covers get bigger as the
//! window does (Part C), every page's top row is the same and the pages' items flow into columns
//! of a comfortable width (Part B). Sizes in dp at density 1.

use super::desk_room_tests::room;
use super::*;

/// The three windows the pictures and our checks use.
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
    // Where today's covers are 148 / 146 / 146, the new ones are from 150 up.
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
    // Classic on a computer has Modern's grid: the same columns, covers and gaps.
    for w in SIZES {
        let (m, c) = (library(w, Look::Modern), library(w, Look::Classic));
        assert_eq!(c.grid_cols(), m.grid_cols(), "{w}");
        let (gm, gc) = (m.grid_metrics(false), c.grid_metrics(false));
        assert_eq!((gc.card_w, gc.cover_h, gc.pad, gc.gap_x, gc.gap_y, gc.below), (gm.card_w, gm.cover_h, gm.pad, gm.gap_x, gm.gap_y, gm.below), "{w}");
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

// ---- B: every page uses the whole window and the top of every page matches ----

const TABS: [MainTab; 4] = [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse];

fn tab_page(w: f32, tab: MainTab) -> AppState {
    let (_db, st) = room(w, Look::Modern, Screen::Main(tab));
    st
}

/// Where a header's right-hand end is, in the window: its buttons' right edge, or where its
/// title's room ends when it has no buttons.
fn header_right(st: &AppState) -> f32 {
    let h = st.header_rects();
    st.frame_shift() + h.trailing.map_or(h.title_x + h.title_room, |t| t.x + t.w)
}

#[test]
fn the_top_row_is_the_same_on_the_library_updates_history_and_browse() {
    for w in SIZES {
        let pages: Vec<AppState> = TABS.iter().map(|t| tab_page(w, *t)).collect();
        let first = &pages[0];
        for (tab, st) in TABS.iter().zip(&pages) {
            let tag = format!("{w} {tab:?}");
            assert!((st.width - (w - 264.0 - 16.0)).abs() < 0.01, "{tag}: the page is the whole room beside the panel ({})", st.width);
            assert_eq!(st.width, first.width, "{tag}");
            let (a, b) = (first.header_rects(), st.header_rects());
            assert_eq!((a.cy, a.title_x), (b.cy, b.title_x), "{tag}: the title is in the same place");
            assert_eq!(first.media_switch_rect(), st.media_switch_rect(), "{tag}: the Manga | Anime switch is in the same place");
            assert_eq!(st.header_bottom(), first.header_bottom(), "{tag}: the row is as tall");
            // The buttons end at the window's right margin: 16 gap + the page's 16 margin.
            assert!((header_right(st) - (w - 32.0)).abs() < 0.01, "{tag}: buttons end at {}", header_right(st));
        }
    }
}

#[test]
fn every_page_opened_from_them_ends_its_top_row_at_the_same_place() {
    let screens = [
        Screen::Extensions,
        Screen::Categories,
        Screen::Languages,
        Screen::Downloads,
        Screen::Addons,
        Screen::UpdateErrors,
        Screen::SourceFilters,
        Screen::TranslationLog,
        Screen::Translations,
        Screen::TranslateModels,
        Screen::TranslateLanguages,
        Screen::MigrateList,
        Screen::MigrateSource,
        Screen::SourceBrowse,
        Screen::GlobalSearch,
        Screen::PrivateLibrary,
    ];
    for w in SIZES {
        for screen in &screens {
            let (_db, st) = room(w, Look::Modern, screen.clone());
            // The top row ends where the page's own column ends (a capped list page's header does not run on past its rows).
            assert!((header_right(&st) - st.frame_shift() - st.width).abs() <= 16.01 && header_right(&st) <= w - 32.0 + 0.01, "{w} {screen:?}: the top row ends at {}, the page's column at {}", header_right(&st), st.frame_shift() + st.width);
            assert_eq!(st.frame_shift(), 264.0, "{w} {screen:?}: starts beside the panel");
        }
    }
}

/// The pages that flow, each in a state of its own that is only resized.
fn flowing_pages() -> Vec<(&'static str, AppState)> {
    let mut out = Vec::new();
    let (_db, st) = room(1280.0, Look::Modern, Screen::Main(MainTab::Updates));
    out.push(("Updates", st));
    let (_db, mut st) = room(1280.0, Look::Modern, Screen::Main(MainTab::Browse));
    st.browse_subtab = BrowseSubTab::Sources;
    out.push(("Sources", st));
    let (_db, mut st) = room(1280.0, Look::Modern, Screen::Main(MainTab::Browse));
    st.browse_subtab = BrowseSubTab::Extensions;
    out.push(("Extensions", st));
    for (name, s) in [("Categories", Screen::Categories), ("Languages", Screen::Languages), ("Downloads", Screen::Downloads)] {
        let (_db, st) = room(1280.0, Look::Modern, s);
        out.push((name, st));
    }
    out
}

/// `(columns, column width)` of a flowing page at a window `w` wide.
fn columns_at(name: &str, st: &mut AppState, w: f32) -> (usize, f32) {
    st.set_window_width(w);
    st.fit_frame();
    match name {
        "Updates" => st.updates_columns(),
        "Sources" => st.source_columns(),
        "Extensions" => st.ext_columns(),
        _ => st.deep_columns(),
    }
}

#[test]
fn the_pages_of_separate_things_flow_into_columns_of_a_comfortable_width() {
    // The room is the window less the panel (264), the right gap (16) and the margins (32).
    // Each column is at least 380 and 12 apart, so at these windows: (columns, width).
    let mut pages = flowing_pages();
    for (w, cols, width) in [(1280.0f32, 2usize, 478.0f32), (1920.0, 4, 393.0), (2560.0, 5, 440.0)] {
        for (name, st) in pages.iter_mut() {
            let (c, cw) = columns_at(name, st, w);
            assert_eq!(c, cols, "{name} at {w}");
            assert!((cw - width).abs() < 0.01, "{name} at {w}: column {cw}");
            assert!((380.0..=560.0).contains(&cw), "{name} at {w}: comfortable");
        }
    }
    // Dragging the window: never fewer columns as it grows, and from two columns on never
    // narrower than 380 nor wider than 580.
    for (name, st) in pages.iter_mut() {
        let mut prev = 0usize;
        for w in 1100..3000 {
            let (c, cw) = columns_at(name, st, w as f32);
            assert!(c >= prev, "{name} at {w}: {c} after {prev}");
            if c > 1 {
                assert!((380.0..=580.0).contains(&cw), "{name} at {w}: column {cw}");
            }
            prev = c;
        }
    }
}

#[test]
fn history_rows_flow_into_columns_with_the_pick_up_cards_in_a_column_of_their_own() {
    for (w, cols) in [(1280.0f32, 2usize), (1920.0, 3), (2560.0, 4)] {
        let st = tab_page(w, MainTab::History);
        let (c, cw) = st.history_columns();
        assert_eq!(c, cols, "{w}");
        assert!((380.0..=560.0).contains(&cw), "{w}: column {cw}");
        // From 1172 of room the pick-up cards have a column of their own at the right: 380 wide,
        // 20 from the rows, which flow in what is left.
        match st.history_split() {
            None => assert_eq!(w, 1280.0, "{w}: no pick-up column in the normal window"),
            Some((list, gap, side)) => {
                assert!(w > 1280.0, "{w}");
                assert_eq!((gap, side), (20.0, 380.0), "{w}");
                assert!((list + gap + side - (st.width - 32.0)).abs() < 0.01, "{w}: the three fill the page");
            }
        }
        // Every row is inside the page and no wider than a column.
        for cell in st.history_cells() {
            if matches!(cell.row, HistoryRow::Item(_)) {
                assert!(cell.w <= cw + 0.01 && cell.x >= 16.0 - 0.01 && cell.x + cell.w <= st.width - 16.0 + 0.01, "{w}: {cell:?}");
            }
        }
    }
}

#[test]
fn a_page_that_is_one_form_or_log_keeps_its_rows_to_a_list_at_the_left() {
    for w in SIZES {
        for screen in [Screen::UpdateErrors, Screen::TranslationLog, Screen::SourceFilters, Screen::TranslateModels, Screen::TranslateLanguages] {
            let (_db, st) = room(w, Look::Modern, screen.clone());
            assert!(st.width - 32.0 <= 760.0 + 0.01, "{w} {screen:?}: rows are {} wide", st.width - 32.0);
            assert_eq!(st.frame_shift(), 264.0, "{w} {screen:?}: at the left");
        }
    }
}

#[test]
fn classic_has_the_same_caps_and_narrow_windows_their_layouts() {
    for w in SIZES {
        for screen in [Screen::Main(MainTab::Updates), Screen::UpdateErrors] {
            let (_db, m) = room(w, Look::Modern, screen.clone());
            let (_db, c) = room(w, Look::Classic, screen.clone());
            assert_eq!((c.width, c.side_frame(), c.frame_shift(), c.updates_columns()), (m.width, m.side_frame(), m.frame_shift(), m.updates_columns()), "{w} {screen:?}");
        }
    }
    // A window just over the panel's threshold: one or two columns as before, full room.
    for (w, cols) in [(900.0f32, 1usize), (1100.0, 2)] {
        let (_db, st) = room(w, Look::Modern, Screen::Main(MainTab::Updates));
        assert_eq!(st.updates_columns().0, cols, "{w}");
        assert!((st.width - (w - 280.0)).abs() < 0.01, "{w}");
    }
}

// ---- D: the side panel is Apple's sidebar: a flat column ----

fn tap_at(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

#[test]
fn the_side_panel_is_a_flat_column_from_the_top_of_the_window_to_the_bottom() {
    for w in SIZES {
        let (_db, st) = room(w, Look::Modern, Screen::Main(MainTab::Updates));
        let p = st.sidebar_rect();
        assert_eq!((p.x, p.y, p.w, p.h), (0.0, 0.0, 264.0, st.height), "{w}: no inset, no card");
        assert_eq!(p.w, st.side_frame(), "{w}: the page starts where the column ends");
    }
    // Classic's panel is the same column.
    let (_db, st) = room(1280.0, Look::Classic, Screen::Main(MainTab::Updates));
    let p = st.sidebar_rect();
    assert_eq!((p.x, p.y, p.w, p.h), (0.0, 0.0, 264.0, st.height));
}

#[test]
fn the_rows_are_44_high_capsules_inset_16_from_the_columns_edges() {
    let (_db, st) = room(1280.0, Look::Modern, Screen::Main(MainTab::Updates));
    let (start, item) = st.sidebar_layout();
    for i in 0..5 {
        let r = st.side_row(i);
        assert_eq!((r.x, r.w, r.h), (16.0, 264.0 - 32.0, 44.0), "row {i}");
        assert_eq!(r.y, start + i as f32 * item, "row {i}");
    }
    // The pointer's light is the same capsule, and the margin beside it is not a row.
    for i in 0..5 {
        let r = st.side_row(i);
        let spot = st.hover_spot_at(r.x + r.w * 0.5, r.y + r.h * 0.5).expect("a row");
        assert_eq!(spot.rect, r, "row {i}: the light is the row's capsule");
        assert!(st.hover_spot_at(6.0, r.y + r.h * 0.5).is_none(), "row {i}: the margin is not a row");
    }
}

#[test]
fn a_tap_on_a_row_picks_that_tab_and_one_in_the_margin_does_not() {
    for (i, tab) in MainTab::ALL.iter().enumerate() {
        let (db, mut st) = room(1280.0, Look::Modern, Screen::Main(MainTab::Updates));
        let r = st.side_row(i);
        tap_at(&mut st, &db, r.x + r.w * 0.5, r.y + r.h * 0.5);
        assert_eq!(st.home_tab(), *tab, "row {i}");
        let (db, mut st) = room(1280.0, Look::Modern, Screen::Main(MainTab::Updates));
        tap_at(&mut st, &db, 5.0, r.y + r.h * 0.5);
        assert_eq!(st.screen, Screen::Main(MainTab::Updates), "row {i}: the margin does nothing");
    }
}

#[test]
fn on_a_very_wide_window_the_header_and_the_rows_share_one_width_and_left_edge() {
    for w in [1280.0f32, 2560.0, 3840.0] {
        for screen in [Screen::Categories, Screen::Downloads, Screen::Languages, Screen::Settings] {
            let (_db, st) = room(w, Look::Modern, screen.clone());
            let h = st.header_rects();
            let right = h.trailing.map_or(h.title_x + h.title_room, |t| t.x + t.w);
            assert!(right <= st.width + 0.01, "{w} {screen:?}: the header runs past the page column ({right} against {})", st.width);
            assert_eq!(st.header_span(), st.content_width(), "{w} {screen:?}: header and content share one width");
            assert_eq!(h.lead.map_or(0.0, |l| l.x.min(st.content_left() + 1.0e6)) >= st.content_left() - 0.01, true, "{w} {screen:?}: the header starts at the content's left edge");
        }
    }
}

#[test]
fn a_computers_reader_settings_has_no_drag_handle_and_hangs_below_its_button() {
    let (_db, st) = room(1280.0, Look::Modern, Screen::Reader);
    let (r, b) = (st.reader_sheet_rect(), st.reader_settings_button());
    assert!(r.y >= b.y + b.h, "below the button");
    assert_eq!(st.reader_sheet_bar().grab.w, 0.0, "no handle");
}
