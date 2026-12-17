//! Guard tests for the labeled floating bottom bar (`BAR_H_DP = 62 dp`) in Modern and Classic,
//! and consistent `16 dp` bottom clearance across overlays, trays, and scroll geometry.

use super::*;
use crate::model::{ChapterItem, LibraryDisplay, Look, MangaItem, ThemeMode};

struct Shape {
    name: &'static str,
    w: f32,
    h: f32,
    d: f32,
    top: f32,
    bot: f32,
    iphone: bool,
}

const SHAPES: [Shape; 4] = [
    Shape { name: "phone", w: 360.0, h: 720.0, d: 3.0, top: 28.0, bot: 16.0, iphone: false },
    Shape { name: "iphone-se", w: 375.0, h: 667.0, d: 2.0, top: 20.0, bot: 0.0, iphone: true },
    Shape { name: "iphone-15", w: 393.0, h: 852.0, d: 3.0, top: 59.0, bot: 34.0, iphone: true },
    Shape { name: "iphone-16-pro-max", w: 440.0, h: 956.0, d: 3.0, top: 62.0, bot: 34.0, iphone: true },
];

fn phone_state(s: &Shape, dark: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(s.d);
    st.set_base_density(s.d);
    st.width = s.w * s.d;
    st.height = s.h * s.d;
    st.top_ins = s.top * s.d;
    st.bot_ins = s.bot * s.d;
    st.set_window_width(s.w * s.d);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.frosted_glass = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if s.iphone {
        st.keyboard_shows_page = true;
        st.bands_to_screen_edges = true;
        st.converted_extensions = true;
    }
    st.cmds.clear();
    (db, st)
}

#[test]
fn modern_and_classic_phone_bar_float_at_labeled_height_and_share_mini_bottom_edge() {
    for look in [Look::Modern, Look::Classic] {
        for s in SHAPES {
            for dark in [false, true] {
                let (_db, mut st) = phone_state(&s, dark);
                st.settings.look = look;
                let d = st.density;
                assert!(!st.icon_only_tabs(), "{look:?} {} dark={dark}", s.name);
                let full = st.full_bar_rect();
                assert!((full.h - glass_parts::BAR_H_DP * d).abs() < 0.01, "{look:?} {} full bar h", s.name);
                assert!((full.x - glass_parts::BAR_SIDE_DP * d).abs() < 0.01, "{look:?} {} floating x", s.name);

                st.scroll_y = 400.0 * d;
                st.max_scroll = 4000.0 * d;
                st.bar_mini = true;
                assert!(st.bar_is_mini(), "{look:?} {} mini", s.name);
                let mini = st.nav_bar_rect();
                assert_eq!(mini, st.mini_bar_rect());
                assert!((mini.h - MINI_BAR_H_DP * d).abs() < 0.01);
                assert!((mini.w - mini.h).abs() < 0.01, "icon-only compact pill is circular");
                assert!((mini.x - full.x).abs() < 0.01);
                assert!((mini.y + mini.h - (full.y + full.h)).abs() < 0.01);
                assert!((st.bottom_bar_top() - full.y).abs() < 0.01);
            }
        }
    }
}

#[test]
fn toasts_progress_pill_and_trays_sit_cleanly_above_or_in_bar_place() {
    for s in SHAPES {
        for dark in [false, true] {
            let (db, mut st) = phone_state(&s, dark);
            let d = st.density;

            // Toast with action above full bar and above shrunk mini bar.
            st.toast_with("Marked 4 chapters as read", ToastAction::UndoMarkRead);
            let bar = st.nav_bar_rect();
            let (pill, act) = st.toast_pill_rects().expect("toast pill");
            assert!(act.is_some());
            assert!((pill.y + pill.h + 12.0 * d - bar.y).abs() < 0.05, "{} toast gap", s.name);
            assert!(pill.y + pill.h < bar.y);

            st.scroll_y = 400.0 * d;
            st.max_scroll = 4000.0 * d;
            st.bar_mini = true;
            let mini = st.nav_bar_rect();
            let (mpill, _) = st.toast_pill_rects().expect("toast pill over mini");
            assert!((mpill.y + mpill.h + 12.0 * d - mini.y).abs() < 0.05, "{} toast mini gap", s.name);
            st.bar_mini = false;
            st.toast_until = None;

            let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m/1".into(), title: "One".into(), in_library: true, ..Default::default() }).unwrap();
            let saved_settings = st.settings.clone();
            st.load_from_db(&db);
            st.settings = saved_settings;
            st.sources = vec![crate::model::SourceInfo { id: 5, name: "Example".into(), lang: "en".into(), ..Default::default() }];

            // Library progress pill ("Checking N of M") above bar.
            assert!(st.start_library_check());
            if let Some(sync) = st.lib_sync.as_mut() {
                sync.total = 386;
                sync.done = 120;
            }
            let (lpill, stop) = st.library_pill_rects().expect("library pill");
            assert!(stop.w > 0.0);
            assert!((lpill.y + lpill.h + 12.0 * d - st.bottom_bar_top()).abs() < 0.05, "{} library pill gap", s.name);
            st.lib_sync = None;

            // Selection tray (Library) expands back to BAR_H_DP = 62 dp and scroll_view_bottom tracks it.
            st.settings.library_display = LibraryDisplay::List;
            st.lib_selection = Some(std::collections::BTreeSet::from([m.id]));
            assert!(!st.icon_only_tabs(), "tray keeps labeled height");
            let tray = st.full_bar_rect();
            assert!((tray.h - glass_parts::BAR_H_DP * d).abs() < 0.01);
            assert!((st.scroll_view_bottom() - tray.y).abs() < 0.01);
            st.lib_selection = None;

            // Selection tray (Title chapters) expands back to BAR_H_DP = 62 dp and selection_bar_top tracks it.
            db.sync_chapters(m.id, &[ChapterItem { url: "/c1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }], 1).unwrap();
            st.open_manga_detail(m, &db);
            let cid = st.detail_chapters[0].id;
            st.chapter_selection = Some(ChapterSelection { ids: [cid].into_iter().collect(), anchor: Some(cid), ..Default::default() });
            assert!(!st.icon_only_tabs(), "title tray keeps labeled height");
            let ttray = st.full_bar_rect();
            assert!((ttray.h - glass_parts::BAR_H_DP * d).abs() < 0.01);
            assert_eq!(st.selection_bar_top(), Some(ttray.y));
            assert!((st.page_bottom() - ttray.y).abs() < 0.01);
            assert!((st.scroll_view_bottom() - ttray.y).abs() < 0.01);
            assert!(st.detail_fab_rect().is_none());
        }
    }
}

#[test]
fn shared_scroll_helper_uses_sixteen_dp_bottom_gap_everywhere() {
    let (_db, st) = phone_state(&SHAPES[2], true);
    let d = st.density;
    assert!((st.scroll_bottom_gap() - 16.0 * d).abs() < 0.01);
    let top = st.header_bottom();
    let content_end = 2000.0 * d;
    let max = st.scroll_max_from(content_end, top);
    let last_bottom_at_max = top + content_end - max;
    assert!((st.scroll_view_bottom() - last_bottom_at_max - 16.0 * d).abs() < 0.01);
}
