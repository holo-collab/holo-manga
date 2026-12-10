//! Step 4 (120 Hz motion): every animation and transition must follow real elapsed time rather
//! than frame counts, so stepping at 60 Hz and 120 Hz reaches the same state at the same elapsed
//! time, while scroll glide distance remains unchanged.

use super::big_grid::GridState;
use super::big_samples::{big_sample, big_setup, BigKind};
use super::*;
use crate::motion::{self, Spring};
use glass_parts as gp;

const W: f32 = 1170.0;
const H: f32 = 2532.0;

fn base(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.top_ins = 141.0;
    st.bot_ins = 102.0;
    st.clock_ms = 1_796_328_000_000;
    st.settings.look = look;
    st.settings.frosted_glass = true;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = false;
    st.sources = vec![SourceInfo {
        id: 5,
        name: "S".into(),
        lang: "en".into(),
        base_url: "https://s.example".into(),
        ..Default::default()
    }];
    st.motion.slow = 1.0;
    (db, st)
}

fn library(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = base(look);
    for i in 0..40 {
        let m = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: format!("/m/{i}"),
                title: format!("Title {i}"),
                in_library: true,
                unread_count: 3,
                ..Default::default()
            })
            .unwrap();
        let chs: Vec<ChapterItem> = (1..=6)
            .rev()
            .map(|c| ChapterItem {
                url: format!("/m/{i}/{c}"),
                name: format!("Chapter {c}"),
                chapter_number: c as f32,
                ..Default::default()
            })
            .collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.frosted_glass = true;
    st.settings.setup_done = true;
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = false;
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    st.bar_seen = true;
    st.max_scroll = 8000.0;
    (db, st)
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn step_hz(st: &mut AppState, hz: usize, k_60: usize) {
    let dt = 1.0 / hz as f32;
    let steps = if hz == 120 { 2 * k_60 } else { k_60 };
    for _ in 0..steps {
        st.step_scroll_by(dt);
    }
}

fn near(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn page_slide_matches_at_60_and_120_hz() {
    // With Reduce motion on no page transition starts at all, so only the moving case is compared.
    {
        let (db, mut st) = library(Look::Modern);
        st.settings.reduce_chosen = true;
        st.settings.reduce_motion = true;
        assert!(st.page_change_seen().is_none());
        let m = st.library[0].clone();
        st.open_manga_detail(m, &db);
        assert!(st.page_change_seen().is_none(), "Reduce motion: no page transition starts");
    }
    for reduced in [false] {
        let setup = |hz: usize| {
            let (db, mut st) = library(Look::Modern);
            st.settings.reduce_motion = reduced;
            assert!(st.page_change_seen().is_none());
            let m = st.library[0].clone();
            st.open_manga_detail(m, &db);
            st.page_change_seen().expect("forward slide starts");
            (db, st, hz)
        };
        let (db60, mut s60, _) = setup(60);
        let (db120, mut s120, _) = setup(120);

        for _ in 0..8 {
            step_hz(&mut s60, 60, 3);
            step_hz(&mut s120, 120, 3);
            assert!(near(s60.page_change_progress(), s120.page_change_progress(), 5e-4), "reduced={reduced} progress: {} vs {}", s60.page_change_progress(), s120.page_change_progress());
            assert!(near(s60.back_form(), s120.back_form(), 5e-4), "reduced={reduced} back_form");
            match (s60.page_slide_now(W), s120.page_slide_now(W)) {
                (Some(a), Some(b)) => {
                    assert!(near(a.old_dx, b.old_dx, 0.5) && near(a.new_dx, b.new_dx, 0.5) && near(a.old_a, b.old_a, 5e-4) && near(a.new_a, b.new_a, 5e-4), "reduced={reduced}: {a:?} vs {b:?}");
                }
                (None, None) => {}
                (a, b) => panic!("reduced={reduced} slide mismatch: {a:?} vs {b:?}"),
            }
        }
        step_hz(&mut s60, 60, 60);
        step_hz(&mut s120, 120, 60);
        assert!(s60.page_slide_now(W).is_none() && s120.page_slide_now(W).is_none());

        s60.handle_back(&db60);
        s120.handle_back(&db120);
        s60.page_change_seen().expect("back slide starts");
        s120.page_change_seen().expect("back slide starts");
        for _ in 0..8 {
            step_hz(&mut s60, 60, 3);
            step_hz(&mut s120, 120, 3);
            assert!(near(s60.page_change_progress(), s120.page_change_progress(), 5e-4));
            assert!(near(s60.back_form(), s120.back_form(), 5e-4));
        }
    }
}

#[test]
fn tab_mark_and_mini_bar_match_at_60_and_120_hz() {
    let setup_tab = || {
        let (db, mut st) = library(Look::Modern);
        let d = st.density;
        let bar = st.nav_bar_rect();
        tap_rect(&mut st, &db, gp::bar_item(bar, 2, 5, d));
        st
    };
    let (mut s60, mut s120) = (setup_tab(), setup_tab());
    for _ in 0..8 {
        step_hz(&mut s60, 60, 3);
        step_hz(&mut s120, 120, 3);
        assert!(near(s60.tab_mark_place(), s120.tab_mark_place(), 5e-4), "tab_mark: {} vs {}", s60.tab_mark_place(), s120.tab_mark_place());
        assert!(near(s60.tab_mark_stretch_dp(70.0), s120.tab_mark_stretch_dp(70.0), 0.02), "stretch: {} vs {}", s60.tab_mark_stretch_dp(70.0), s120.tab_mark_stretch_dp(70.0));
    }

    let setup_mini = || {
        let (_db, mut st) = library(Look::Modern);
        st.scroll_y = 600.0;
        st.bar_mini = true;
        st
    };
    let (mut m60, mut m120) = (setup_mini(), setup_mini());
    for _ in 0..8 {
        step_hz(&mut m60, 60, 3);
        step_hz(&mut m120, 120, 3);
        assert!(near(m60.bar_morph(), m120.bar_morph(), 5e-4), "bar_morph: {} vs {}", m60.bar_morph(), m120.bar_morph());
        let (r60, r120) = (m60.nav_bar_drawn_rect(), m120.nav_bar_drawn_rect());
        assert!(near(r60.x, r120.x, 0.5) && near(r60.y, r120.y, 0.5) && near(r60.w, r120.w, 0.5) && near(r60.h, r120.h, 0.5));
    }
}

#[test]
fn title_menu_and_pop_panel_and_swap_match_at_60_and_120_hz() {
    let setup_menu = || {
        let (db, mut st) = library(Look::Modern);
        let m = st.library[0].clone();
        st.open_manga_detail(m, &db);
        st.detail_loading = false;
        st.open_title_menu(TitleMenu::More);
        st.step_scroll_by(1.0 / 120.0);
        (db, st)
    };
    let (_d60, mut s60) = setup_menu();
    let (_d120, mut s120) = setup_menu();
    let v60 = s60.title_menu_view().unwrap();
    let v120 = s120.title_menu_view().unwrap();
    for _ in 0..6 {
        step_hz(&mut s60, 60, 3);
        step_hz(&mut s120, 120, 3);
        let sh60 = s60.title_menu_shape(&v60);
        let sh120 = s120.title_menu_shape(&v120);
        assert!(near(sh60.w, sh120.w, 0.5) && near(sh60.h, sh120.h, 0.5) && near(sh60.words, sh120.words, 1e-3), "{sh60:?} vs {sh120:?}");
        assert!(near(s60.more_button_ink(), s120.more_button_ink(), 1e-3));
    }
    step_hz(&mut s60, 60, 40);
    step_hz(&mut s120, 120, 40);
    s60.close_title_menu_animated();
    s120.close_title_menu_animated();
    for _ in 0..6 {
        step_hz(&mut s60, 60, 3);
        step_hz(&mut s120, 120, 3);
        assert!(near(s60.motion.menu.x, s120.motion.menu.x, 5e-4));
        assert_eq!(s60.menu_ghost.is_some(), s120.menu_ghost.is_some());
    }

    let setup_pop = || {
        let (_db, mut st) = library(Look::Modern);
        st.lib_sheet_open = true;
        st
    };
    let (mut p60, mut p120) = (setup_pop(), setup_pop());
    for _ in 0..5 {
        step_hz(&mut p60, 60, 3);
        step_hz(&mut p120, 120, 3);
        let sh60 = p60.pop_shape(&p60.pop_view().unwrap());
        let sh120 = p120.pop_shape(&p120.pop_view().unwrap());
        assert!(near(sh60.w, sh120.w, 0.5) && near(sh60.h, sh120.h, 0.5));
    }
    step_hz(&mut p60, 60, 40);
    step_hz(&mut p120, 120, 40);
    p60.lib_sheet_tab = LibSheetTab::Sort;
    p120.lib_sheet_tab = LibSheetTab::Sort;
    for _ in 0..5 {
        step_hz(&mut p60, 60, 2);
        step_hz(&mut p120, 120, 2);
        assert!(near(p60.motion.swap.x, p120.motion.swap.x, 5e-4), "swap: {} vs {}", p60.motion.swap.x, p120.motion.swap.x);
    }
}

#[test]
fn overlay_toast_library_pill_and_bars_match_at_60_and_120_hz() {
    let setup = || {
        let (db, mut st) = library(Look::Modern);
        st.history_dialog = Some(HistoryDialog {
            count: 3,
            title: "Clear history?".into(),
            text: String::new(),
            go: "Clear".into(),
            ext_pkg: None,
            library_id: None,
            category_id: None,
            confirm: None,
        });
        st.toast("Saved");
        st.lib_sync = Some(LibrarySync { total: 10, ..Default::default() });
        (db, st)
    };
    let (_d60, mut s60) = setup();
    let (_d120, mut s120) = setup();
    for _ in 0..6 {
        step_hz(&mut s60, 60, 3);
        step_hz(&mut s120, 120, 3);
        assert!(near(s60.overlay_form(), s120.overlay_form(), 5e-4));
        assert!(near(s60.toast_form(), s120.toast_form(), 5e-4));
        assert!(near(s60.library_pill_form(), s120.library_pill_form(), 5e-4));
    }
    step_hz(&mut s60, 60, 40);
    step_hz(&mut s120, 120, 40);
    s60.history_dialog = None;
    s120.history_dialog = None;
    s60.lib_sync = None;
    s120.lib_sync = None;
    for _ in 0..6 {
        step_hz(&mut s60, 60, 3);
        step_hz(&mut s120, 120, 3);
        assert!(near(s60.overlay_form(), s120.overlay_form(), 5e-4));
        assert!(near(s60.library_pill_form(), s120.library_pill_form(), 5e-4));
    }

    let setup_bars = || {
        let (_db, mut st) = library(Look::Modern);
        let m = st.library[0].clone();
        st.open_reader(m, vec![ChapterItem { url: "/c1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }], 0);
        st.reader.as_mut().unwrap().hud_visible = true;
        st
    };
    let (mut r60, mut r120) = (setup_bars(), setup_bars());
    for _ in 0..6 {
        step_hz(&mut r60, 60, 3);
        step_hz(&mut r120, 120, 3);
        assert!(near(r60.bars_form(), r120.bars_form(), 5e-4));
        assert!(near(r60.corner_count_form(), r120.corner_count_form(), 5e-4));
    }
    r60.reader.as_mut().unwrap().hud_visible = false;
    r120.reader.as_mut().unwrap().hud_visible = false;
    for _ in 0..6 {
        step_hz(&mut r60, 60, 3);
        step_hz(&mut r120, 120, 3);
        assert!(near(r60.bars_form(), r120.bars_form(), 5e-4));
    }
}

#[test]
fn inline_search_pick_tray_press_and_hover_match_at_60_and_120_hz() {
    let setup_search = || {
        let (db, mut st) = library(Look::Modern);
        let btn = st.header_rects().boxes[0];
        tap_rect(&mut st, &db, btn);
        st
    };
    let (mut s60, mut s120) = (setup_search(), setup_search());
    for _ in 0..6 {
        step_hz(&mut s60, 60, 3);
        step_hz(&mut s120, 120, 3);
        assert!(near(s60.search_morph(), s120.search_morph(), 5e-4));
        let shown60 = s60.cmds.iter().any(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. }));
        let shown120 = s120.cmds.iter().any(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. }));
        assert_eq!(shown60, shown120, "ShowInlineSearch should fire at the same checkpoint");
    }

    let setup_tray = || {
        let (_db, mut st) = library(Look::Modern);
        let id = st.library[0].id;
        st.lib_selection = Some(std::collections::BTreeSet::from([id]));
        st
    };
    let (mut t60, mut t120) = (setup_tray(), setup_tray());
    for _ in 0..6 {
        step_hz(&mut t60, 60, 3);
        step_hz(&mut t120, 120, 3);
        assert!(near(t60.tray_morph(), t120.tray_morph(), 5e-4));
        assert!(near(t60.pick_header_morph(), t120.pick_header_morph(), 5e-4));
    }

    let setup_press = || {
        let (db, mut st) = base(Look::Modern);
        st.on_touch(0, 300.0, 200.0, 1000, &db);
        st.press_over = Some(false);
        st.motion.hover_in.go(1.0);
        st.motion.hover_out.x = 0.8;
        st.motion.hover_out.go(0.0);
        (db, st)
    };
    let (d60, mut p60) = setup_press();
    let (d120, mut p120) = setup_press();
    for _ in 0..6 {
        step_hz(&mut p60, 60, 2);
        step_hz(&mut p120, 120, 2);
        assert!(near(p60.motion.press[0].x, p120.motion.press[0].x, 5e-4));
        assert!(near(p60.motion.scale[0].x, p120.motion.scale[0].x, 5e-4));
        assert!(near(p60.motion.hover_in.x, p120.motion.hover_in.x, 5e-4));
        assert!(near(p60.motion.hover_out.x, p120.motion.hover_out.x, 5e-4));
    }
    p60.on_touch(2, 300.0, 200.0, 1300, &d60);
    p120.on_touch(2, 300.0, 200.0, 1300, &d120);
    for _ in 0..6 {
        step_hz(&mut p60, 60, 2);
        step_hz(&mut p120, 120, 2);
        assert!(near(p60.motion.press[0].x, p120.motion.press[0].x, 5e-4));
        assert!(near(p60.motion.scale[0].x, p120.motion.scale[0].x, 5e-4));
    }
}

#[test]
fn knobs_and_lifts_match_at_60_and_120_hz() {
    // Use distinct page keys so thread-local KNOBS/LIFTS entries for 60 Hz and 120 Hz do not collide.
    let (page60, page120) = (91_060u64, 91_120u64);
    let sw = (100.0f32, 200.0f32);
    let box_r = (80.0f32, 180.0f32, 140.0f32, 60.0f32);
    let mark_r = (200.0f32, 180.0f32, 160.0f32, 60.0f32);

    motion::set_lens(true);
    motion::set_touch(None);

    motion::set_frame(false, page60, 0.0);
    assert_eq!(motion::knob_state(sw.0, sw.1, 0.0).0, 0.0);
    assert_eq!(motion::knob_state(sw.0, sw.1, 1.0).0, 0.0);
    let _ = motion::lift_free(box_r, Some(sw), false);
    let _ = motion::lift_mark_follow(mark_r, Some(sw), false);

    motion::set_frame(false, page120, 0.0);
    assert_eq!(motion::knob_state(sw.0, sw.1, 0.0).0, 0.0);
    assert_eq!(motion::knob_state(sw.0, sw.1, 1.0).0, 0.0);
    let _ = motion::lift_free(box_r, Some(sw), false);
    let _ = motion::lift_mark_follow(mark_r, Some(sw), false);

    // Step in lockstep via separate Spring/knob states? `step_knobs` advances all active knobs/lifts together,
    // so verify 60 Hz against an explicit reference run on another unique page key.
    for _ in 0..8 {
        motion::step_knobs(1.0 / 60.0, false);
    }
    motion::set_frame(false, page60, 0.0);
    let (k60_1, _) = motion::knob_state(sw.0, sw.1, 1.0);
    let l60_1 = motion::lift_free(box_r, Some(sw), false);
    let m60_1 = motion::lift_mark_follow(mark_r, Some(sw), false);

    let page120_only = 91_121u64;
    motion::set_frame(false, page120_only, 0.0);
    assert_eq!(motion::knob_state(sw.0, sw.1, 0.0).0, 0.0);
    assert_eq!(motion::knob_state(sw.0, sw.1, 1.0).0, 0.0);
    let _ = motion::lift_free(box_r, Some(sw), false);
    let _ = motion::lift_mark_follow(mark_r, Some(sw), false);
    for _ in 0..16 {
        motion::step_knobs(1.0 / 120.0, false);
    }
    motion::set_frame(false, page120_only, 0.0);
    let (k120_1, _) = motion::knob_state(sw.0, sw.1, 1.0);
    let l120_1 = motion::lift_free(box_r, Some(sw), false);
    let m120_1 = motion::lift_mark_follow(mark_r, Some(sw), false);

    assert!(near(k60_1, k120_1, 5e-4), "knob: {k60_1} vs {k120_1}");
    assert!(near(l60_1, l120_1, 5e-4), "lift_free: {l60_1} vs {l120_1}");
    assert!(near(m60_1, m120_1, 5e-4), "lift_mark_follow: {m60_1} vs {m120_1}");
    let _ = Spring::new(0.0, motion::preset::TAB_X);
}

#[test]
fn pull_spring_page_drag_pick_height_and_spin_match_at_60_and_120_hz() {
    let setup = || {
        let (_db, mut st) = library(Look::Modern);
        st.screen = Screen::Main(MainTab::Updates);
        st.scroll_y = -120.0;
        st.lib_spring = Some((120.0, 0.0));
        st.pick_h = Some(600.0);
        st.pick_to = 220.0;
        st
    };
    let (mut s60, mut s120) = (setup(), setup());
    for _ in 0..4 {
        step_hz(&mut s60, 60, 3);
        step_hz(&mut s120, 120, 3);
        assert!(near(s60.scroll_y, s120.scroll_y, 0.05), "pull spring: {} vs {}", s60.scroll_y, s120.scroll_y);
        assert!(near(s60.pick_h.unwrap_or(s60.pick_to), s120.pick_h.unwrap_or(s120.pick_to), 0.5));
        assert!(near(s60.spin_phase(), s120.spin_phase(), 1e-4));
    }

    let setup_reader = || {
        let (_db, mut st) = library(Look::Modern);
        let m = st.library[0].clone();
        st.open_reader(m, vec![ChapterItem { url: "/c1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }], 0);
        st.reader.as_mut().unwrap().page_drag_x = 300.0;
        st
    };
    let (mut r60, mut r120) = (setup_reader(), setup_reader());
    for _ in 0..5 {
        step_hz(&mut r60, 60, 3);
        step_hz(&mut r120, 120, 3);
        let x60 = r60.reader.as_ref().unwrap().page_drag_x;
        let x120 = r120.reader.as_ref().unwrap().page_drag_x;
        assert!(near(x60, x120, 0.1), "page_drag_x: {x60} vs {x120}");
    }

    // Reduced spin_phase
    let (mut rs60, mut rs120) = (library(Look::Modern).1, library(Look::Modern).1);
    rs60.settings.reduce_motion = true;
    rs120.settings.reduce_motion = true;
    step_hz(&mut rs60, 60, 30);
    step_hz(&mut rs120, 120, 30);
    assert!(near(rs60.spin_phase(), rs120.spin_phase(), 1e-4));

    // Big-screen scroll ease and long-title marquee slide
    let setup_big = || {
        let (db, mut st) = big_sample(BigKind::GridLongTitle, big_setup(1280.0, 800.0)).unwrap();
        let _ = db;
        st.motion.slow = 1.0;
        st.settings.reduce_chosen = true;
        st.settings.reduce_motion = false;
        st.big.grid = GridState::default();
        let id = st.big_focus_target().unwrap().id;
        st.big_grid_note_title(id, 420.0);
        st.big.scroll = 0.0;
        st.big.scroll_to = 300.0;
        st
    };
    let (mut b60, mut b120) = (setup_big(), setup_big());
    for _ in 0..10 {
        step_hz(&mut b60, 60, 15);
        step_hz(&mut b120, 120, 15);
        assert!(near(b60.big.scroll, b120.big.scroll, 0.5), "big.scroll: {} vs {}", b60.big.scroll, b120.big.scroll);
        assert_eq!(b60.big.grid.slide.is_some(), b120.big.grid.slide.is_some());
        if let (Some(a), Some(b)) = (b60.big.grid.slide, b120.big.grid.slide) {
            assert!(near(a.1, b.1, 0.5), "marquee off: {} vs {}", a.1, b.1);
            assert!(near(a.2, b.2, 1e-3), "marquee t: {} vs {}", a.2, b.2);
        }
    }
}

#[test]
fn frame_clock_note_idle_keeps_back_to_back_animations_timed_at_60_and_120_hz() {
    let run = |hz: i64| {
        let period_ns = 1_000_000_000 / hz;
        let (db, mut st) = library(Look::Modern);
        st.frame_clock.set_period(1.0 / hz as f32);
        let d = st.density;
        let bar = st.nav_bar_rect();

        // First animation
        tap_rect(&mut st, &db, gp::bar_item(bar, 1, 5, d));
        let mut ns = 1_000_000_000i64;
        while st.needs_scroll_frame() {
            st.step_frame(ns);
            ns += period_ns;
        }
        st.frame_clock.note_idle();

        // Short 50 ms idle gap (< REST_NS = 100 ms) before the second animation starts.
        ns += 50_000_000;
        tap_rect(&mut st, &db, gp::bar_item(bar, 3, 5, d));
        let frames_quarter = (hz / 4) as usize;
        for _ in 0..frames_quarter {
            st.step_frame(ns);
            ns += period_ns;
        }
        st.tab_mark_place()
    };

    let (p60, p120) = (run(60), run(120));
    assert!(near(p60, p120, 5e-4), "back-to-back animation after short pause: {p60} vs {p120}");
}

#[test]
fn scroll_glide_distance_is_unchanged_between_60_and_120_hz() {
    let glide_total = |hz: f32| {
        let mut v: f32 = 4000.0 * 3.0;
        let dt = 1.0 / hz;
        let mut dist = 0.0f32;
        let mut steps = 0;
        while v.abs() > 14.0 && steps < 10_000 {
            dist += glide_distance(v, dt);
            v = glide_step(v, dt, 3.0);
            steps += 1;
        }
        dist
    };
    let (d60, d120) = (glide_total(60.0), glide_total(120.0));
    assert!((d60 - d120).abs() < 0.03 * d60, "60 Hz {d60} vs 120 Hz {d120}");
    assert!(d60 > 5000.0, "glide distance kept: {d60}");
}
