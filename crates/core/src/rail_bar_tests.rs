//! The opened Fold's rail as Apple's upright tab bar: one capsule 48 dp wide, 50 dp for each
//! tab, icons only, the chosen tab in a capsule of its own, and the page beside it with the
//! room the old wider rail took.

use super::*;

/// The Fold open: 1080 x 1296 px at 1.5625 (691 x 829 dp), Modern, on `screen`.
fn fold(screen: Screen) -> (MangaDb, AppState) {
    shape(1080.0, 1296.0, 1.5625, screen)
}

/// A 1000 dp wide, 750 dp tall tablet at 2x.
fn tablet(screen: Screen) -> (MangaDb, AppState) {
    shape(2000.0, 1500.0, 2.0, screen)
}

fn shape(w: f32, h: f32, d: f32, screen: Screen) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..24 {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    let mut st = AppState::new(d);
    st.width = w;
    st.height = h;
    st.set_window_width(w);
    st.top_ins = 24.0 * d;
    st.bot_ins = 16.0 * d;
    st.clock_ms = 1_796_328_000_000;
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.frosted_glass = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.screen = screen;
    st.cmds.clear();
    st.set_window_width(w);
    st.fit_frame();
    (db, st)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

#[test]
fn the_rail_is_a_48_wide_capsule_with_50_for_each_tab_and_5_of_padding_at_the_fold() {
    let (_db, st) = fold(Screen::Main(MainTab::Library));
    let d = st.density;
    assert!(st.rail_on() && st.rail_glass());
    let p = st.rail_panel_rect();
    assert!(close(p.w, 48.0 * d), "the bar is 48 dp wide: {} dp", p.w / d);
    assert!(close(p.h, 260.0 * d), "five tabs of 50 and 5 of padding at both ends make 260 dp: {} dp", p.h / d);
    let safe_mid = (st.top_ins + st.height - st.bot_ins) * 0.5;
    assert!((p.y + p.h * 0.5 - safe_mid).abs() < 1.0, "in the middle of the screen's height");
    for i in 0..5 {
        let t = st.rail_tab_rect(i);
        assert!(close(t.w, 48.0 * d) && close(t.h, 50.0 * d), "tab {i} is 48 x 50 dp: {} x {}", t.w / d, t.h / d);
        assert!(close(t.x, p.x), "tab {i} is as wide as the bar");
        assert!(close(t.y, p.y + (5.0 + 50.0 * i as f32) * d), "tab {i} starts {} dp down the bar", (t.y - p.y) / d);
    }
    let last = st.rail_tab_rect(4);
    assert!(close(last.y + last.h + 5.0 * d, p.y + p.h), "5 dp of padding under the last tab");
}

#[test]
fn the_rail_is_the_same_bar_on_a_1000_dp_tablet() {
    let (_db, st) = tablet(Screen::Main(MainTab::Library));
    let d = st.density;
    assert!(st.rail_on());
    let p = st.rail_panel_rect();
    assert!(close(p.w, 48.0 * d) && close(p.h, 260.0 * d), "{} x {} dp", p.w / d, p.h / d);
    for i in 0..5 {
        let t = st.rail_tab_rect(i);
        assert!(close(t.w, 48.0 * d) && close(t.h, 50.0 * d) && close(t.y, p.y + (5.0 + 50.0 * i as f32) * d), "tab {i}: {t:?}");
    }
}

#[test]
fn the_strip_is_the_bar_and_its_two_gaps_and_the_page_gains_what_the_rail_lost() {
    for (st, name) in [(fold(Screen::Main(MainTab::Library)).1, "fold"), (tablet(Screen::Main(MainTab::Updates)).1, "tablet")] {
        let d = st.density;
        let p = st.rail_panel_rect();
        assert!(close(RAIL_GLASS_W_DP, 68.0), "the strip is 68 dp: {RAIL_GLASS_W_DP}");
        assert!(close(st.side_frame(), 68.0 * d), "{name}: the strip: {} dp", st.side_frame() / d);
        assert!(p.x > 0.0 && close(p.x + p.w + p.x, st.side_frame()), "{name}: the bar sits evenly in its strip: {p:?}");
        let was = st.window_w() - 92.0 * d;
        assert!(close(st.width - was, 24.0 * d), "{name}: the page's room grew by the 24 dp the rail lost: {} dp now, {} dp before", st.width / d, was / d);
        assert!(close(st.width + st.side_frame(), st.window_w()), "{name}: the page is the window less the strip");
    }
}

#[test]
fn a_tap_on_each_tab_opens_it_and_a_hover_names_it() {
    let (db, mut st) = fold(Screen::Main(MainTab::Library));
    let d = st.density;
    for (i, tab) in MainTab::ALL.iter().enumerate().rev() {
        let t = st.rail_tab_rect(i);
        // The middle, then the first and last dp of the tab (the padding belongs to its tab).
        for (x, y) in [(t.x + t.w * 0.5, t.y + t.h * 0.5), (t.x + 3.0 * d, t.y + d), (t.x + t.w - 3.0 * d, t.y + t.h - d)] {
            st.switch_main_tab(if *tab == MainTab::More { MainTab::Library } else { MainTab::More }, &db);
            tap(&mut st, &db, x, y);
            assert_eq!(st.screen, Screen::Main(*tab), "tab {i} at ({x}, {y})");
        }
        let spot = st.hover_spot_at(t.x + t.w * 0.5, t.y + t.h * 0.5).expect("a hover spot");
        assert_eq!(spot.tip, tab.label(), "a tab with no word is named when it is hovered");
        assert!(close(spot.rect.w, t.w) && close(spot.rect.h, t.h), "{tab:?}: lit as the tab is drawn: {:?} for {t:?}", spot.rect);
    }
    // The padding above the first tab opens the first; the strip beside the bar opens nothing.
    st.switch_main_tab(MainTab::More, &db);
    let p = st.rail_panel_rect();
    tap(&mut st, &db, p.x + p.w * 0.5, p.y + 1.0 * d);
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "the top padding is the first tab's");
    st.switch_main_tab(MainTab::More, &db);
    tap(&mut st, &db, 3.0, p.y + 120.0 * d);
    assert_eq!(st.screen, Screen::Main(MainTab::More), "the strip beside the bar is not a tab");
}

#[test]
fn nothing_of_the_wide_layouts_overlaps_the_rail() {
    let screens = [
        Screen::Main(MainTab::Library),
        Screen::Main(MainTab::Updates),
        Screen::Main(MainTab::History),
        Screen::Main(MainTab::Browse),
        Screen::Main(MainTab::More),
        Screen::Settings,
        Screen::Downloads,
    ];
    for (shape_name, make) in [("fold", fold as fn(Screen) -> (MangaDb, AppState)), ("tablet", tablet)] {
        for screen in screens.clone() {
            let (_db, st) = make(screen.clone());
            let p = st.rail_panel_rect();
            assert!(st.rail_on(), "{shape_name} {screen:?}: the rail is there");
            assert!(st.frame_shift() >= p.x + p.w, "{shape_name} {screen:?}: the page is drawn from {} right of the bar's edge {}", st.frame_shift(), p.x + p.w);
            assert!(close(st.frame_shift() + st.width, st.window_w()), "{shape_name} {screen:?}: the page runs to the window's edge");
            if matches!(screen, Screen::Main(_)) {
                assert!(st.wide_touch(), "{shape_name} {screen:?}: the wide touch layouts are on ({} dp of room)", st.content_width() / st.density);
            }
            if screen == Screen::Main(MainTab::Library) {
                let first = st.library_lift_rect(0);
                assert!(first.x >= 0.0, "{shape_name}: the first cover starts inside the page: {first:?}");
                assert!(first.x + st.frame_shift() >= p.x + p.w, "{shape_name}: and clear of the bar once drawn");
            }
        }
    }
}

#[test]
fn the_mark_travels_down_the_bar_with_the_tab_and_waits_for_nothing_when_motion_is_reduced() {
    let (db, mut st) = fold(Screen::Main(MainTab::Library));
    st.bar_seen = true;
    st.advance_motion_ms(0.0);
    assert_eq!(st.tab_mark_place(), 0.0);
    let t = st.rail_tab_rect(3);
    tap(&mut st, &db, t.x + t.w * 0.5, t.y + t.h * 0.5);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    st.advance_motion_ms(40.0);
    let place = st.tab_mark_place();
    assert!(place > 0.1 && place < 3.0, "partway down the bar after a moment: {place}");
    assert!(st.tab_mark_travelling(), "and still travelling");
    for _ in 0..600 {
        st.advance_motion_ms(16.0);
    }
    assert_eq!(st.tab_mark_place(), 3.0, "it comes to rest on the fourth tab");
    // Reduce motion: no travel, no stretch.
    let (db, mut st) = fold(Screen::Main(MainTab::Library));
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    st.bar_seen = true;
    st.advance_motion_ms(0.0);
    let t = st.rail_tab_rect(2);
    tap(&mut st, &db, t.x + t.w * 0.5, t.y + t.h * 0.5);
    st.advance_motion_ms(20.0);
    assert_eq!(st.tab_mark_place(), 2.0);
    assert!(!st.tab_mark_travelling());
}

#[test]
fn the_chosen_tabs_capsule_is_45_wide_and_58_tall_round_the_tab_and_inside_the_bar() {
    let (_db, st) = fold(Screen::Main(MainTab::Library));
    let d = st.density;
    let p = st.rail_panel_rect();
    for place in [0.0, 1.0, 2.5, 4.0] {
        let m = st.rail_mark_rect(place);
        assert!(close(m.w, 45.0 * d) && close(m.h, 58.0 * d), "{place}: {} x {} dp", m.w / d, m.h / d);
        assert!(close(m.x + m.w * 0.5, p.x + p.w * 0.5), "{place}: centred across the bar");
        assert!(m.y >= p.y && m.y + m.h <= p.y + p.h, "{place}: inside the bar {m:?} {p:?}");
    }
    let (m0, t0) = (st.rail_mark_rect(0.0), st.rail_tab_rect(0));
    assert!(close(m0.y + m0.h * 0.5, t0.y + t0.h * 0.5), "round the first tab's middle");
    let (m4, t4) = (st.rail_mark_rect(4.0), st.rail_tab_rect(4));
    assert!(close(m4.y + m4.h * 0.5, t4.y + t4.h * 0.5), "round the last tab's middle");
}

#[test]
fn on_a_short_screen_the_bar_takes_the_height_there_is_and_its_tabs_still_fit_inside() {
    let (_db, mut st) = fold(Screen::Main(MainTab::Library));
    let d = st.density;
    st.set_window_width(830.0 * d);
    for h in [330.0, 300.0, 250.0] {
        st.height = h * d;
        let p = st.rail_panel_rect();
        assert!(p.h <= 260.0 * d + 0.01 && p.y >= st.top_ins && p.y + p.h <= st.height - st.bot_ins, "{h} dp: {p:?}");
        for i in 0..5 {
            let t = st.rail_tab_rect(i);
            assert!(t.y >= p.y && t.y + t.h <= p.y + p.h + 0.01, "{h} dp: tab {i} inside the bar");
        }
        let m = st.rail_mark_rect(4.0);
        assert!(m.y + m.h <= p.y + p.h + 0.01 && m.y >= p.y - 0.01, "{h} dp: the mark inside the bar");
    }
}

#[test]
fn iphone_duo_cover_puts_vertical_rail_on_trailing_or_leading_edge_clear_of_status_bar() {
    let d = 3.0;
    // Trailing vertical bar (iPhone Duo cover screen default: 466 x 678 pt @ 3x, right_ins = 84 pt)
    let (db, mut st) = shape(466.0 * d, 678.0 * d, d, Screen::Main(MainTab::Library));
    st.top_ins = 0.0;
    st.bot_ins = 21.0 * d;
    st.left_ins = 0.0;
    st.right_ins = 84.0 * d;
    st.vertical_bar_edge = VERTICAL_BAR_TRAILING;
    st.set_window_width(466.0 * d);
    st.fit_frame();

    assert!(st.rail_on() && st.rail_on_right() && st.rail_on_vertical_bar() && !st.floating_bar());
    assert!(close(st.frame_shift(), 0.0), "content starts at x=0 when rail is trailing");
    assert!(close(st.side_frame(), 84.0 * d), "trailing strip matches right_ins (84 dp)");
    assert!(close(st.width, (466.0 - 84.0) * d), "content width excludes trailing vertical bar");
    let p = st.rail_panel_rect();
    assert!(p.x >= st.width, "rail sits to the right of page content: {p:?} vs w={}", st.width);
    assert!(p.x + p.w <= st.window_w(), "rail stays inside window");
    assert!(p.y >= DUO_STATUS_CLEAR_DP * d - 0.01, "rail clears Apple vertical status bar: y={} dp", p.y / d);
    assert!(p.y + p.h <= st.height - st.bot_ins, "rail clears bottom safe area");

    // Every tab on the trailing rail responds to taps and hover.
    for (i, tab) in MainTab::ALL.iter().enumerate().rev() {
        let t = st.rail_tab_rect(i);
        st.switch_main_tab(if *tab == MainTab::More { MainTab::Library } else { MainTab::More }, &db);
        tap(&mut st, &db, t.x + t.w * 0.5, t.y + t.h * 0.5);
        assert_eq!(st.screen, Screen::Main(*tab), "trailing rail tab {i}");
        let spot = st.hover_spot_at(t.x + t.w * 0.5, t.y + t.h * 0.5).expect("hover spot on trailing rail");
        assert_eq!(spot.tip, tab.label());
    }

    // Leading vertical bar mirror (RTL / left-handed)
    st.left_ins = 84.0 * d;
    st.right_ins = 0.0;
    st.vertical_bar_edge = VERTICAL_BAR_LEADING;
    st.set_window_width(466.0 * d);
    st.fit_frame();
    assert!(st.rail_on() && !st.rail_on_right() && st.rail_on_vertical_bar());
    assert!(close(st.frame_shift(), 84.0 * d));
    assert!(close(st.width, (466.0 - 84.0) * d));
    let lp = st.rail_panel_rect();
    assert!(lp.x >= 0.0 && lp.x + lp.w <= st.frame_shift() && lp.y >= DUO_STATUS_CLEAR_DP * d - 0.01);
    let t2 = st.rail_tab_rect(2);
    tap(&mut st, &db, t2.x + t2.w * 0.5, t2.y + t2.h * 0.5);
    assert_eq!(st.screen, Screen::Main(MainTab::History));

    // Unfold to inner display (669 x 951 pt portrait -> 951 x 669 pt landscape): rail moves to left, wide touch activates.
    st.top_ins = 50.0 * d;
    st.bot_ins = 34.0 * d;
    st.left_ins = 0.0;
    st.right_ins = 0.0;
    st.vertical_bar_edge = VERTICAL_BAR_NONE;
    st.height = 951.0 * d;
    st.set_window_width(669.0 * d);
    st.fit_frame();
    assert!(st.rail_on() && !st.rail_on_right() && st.wide_touch() && st.is_unfolded_wide());
    assert!(close(st.side_frame(), RAIL_GLASS_W_DP * d));
    assert!(close(st.frame_shift(), RAIL_GLASS_W_DP * d));
    assert!(close(st.width, (669.0 - RAIL_GLASS_W_DP) * d));
}
