//! The panels that used to rise from the bottom or appear in one frame (the Library's filter
//! sheet, the Download list, the Migrate question, the reader's and the player's settings) grow
//! out of the button that opened them and shrink back into it, as the glass menus do. Classic
//! and Modern with Frosted glass off keep what they had. Time moves by exact steps.

use super::*;
use glass_parts as gp;

fn library(phone: bool, look: Look, frosted: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(if phone { 3.0 } else { 1.25 });
    st.desktop = !phone;
    st.width = if phone { 1080.0 } else { 1700.0 };
    st.height = if phone { 2400.0 } else { 1100.0 };
    st.top_ins = if phone { 72.0 } else { 0.0 };
    st.bot_ins = if phone { 48.0 } else { 0.0 };
    st.settings.look = look;
    st.settings.frosted_glass = frosted;
    st.settings.setup_done = true;
    st.motion.slow = 1.0;
    if !phone {
        st.set_window_width(1700.0);
    }
    st.screen = Screen::Main(MainTab::Library);
    st.bar_seen = true;
    (db, st)
}

fn run_to_rest(st: &mut AppState) {
    let mut n = 0;
    while st.needs_scroll_frame() {
        st.advance_motion_ms(16.0);
        n += 1;
        assert!(n < 600, "never settles");
    }
}

fn box_of(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}

fn shape_box(s: &crate::motion::MenuShape) -> [f32; 4] {
    [s.x, s.y, s.w, s.h]
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + st.frame_shift() + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn filter_button(st: &AppState) -> Rect {
    st.header_rects().boxes[1]
}

// ---- E9: the Library's Filter / Sort / Display sheet ----

#[test]
fn the_library_sheet_grows_out_of_the_filter_button_and_shrinks_back() {
    for phone in [true, false] {
        let (db, mut st) = library(phone, Look::Modern, true);
        let button = filter_button(&st);
        tap(&mut st, &db, button);
        assert!(st.lib_sheet_open);
        st.advance_motion_ms(0.0);
        let v = st.pop_view().expect("the sheet is a glass panel in Modern with Frosted glass on");
        assert_eq!(v.panel, Some(PanelKind::Library));
        assert_eq!(v.source, button, "it grows out of the filter button");
        assert_eq!(shape_box(&st.pop_shape(&v)), box_of(button), "first frame: the button");
        assert!(!v.dim, "a list that hangs from a button does not dim the page");
        run_to_rest(&mut st);
        assert_eq!(shape_box(&st.pop_shape(&v)), box_of(v.rect), "last frame: the panel");
        // It is inside the page's side margins and clear of the tab bar.
        let side = gp::SIDE_DP * st.density;
        assert!(v.rect.x >= side - 0.5 && v.rect.x + v.rect.w <= st.width - side + 0.5, "inside the margins: {:?}", v.rect);
        assert!(v.rect.y >= st.top_ins && v.rect.y + v.rect.h <= st.bottom_bar_top(), "clear of the tab bar: {:?}", v.rect);
        // Back shrinks it into the button again.
        st.handle_back(&db);
        assert!(!st.lib_sheet_open);
        let g = st.pop_view().expect("still drawn while it shrinks");
        assert_eq!(g.rect, v.rect);
        st.advance_motion_ms(60.0);
        let mid = st.pop_shape(&g);
        assert!(mid.w < v.rect.w && mid.h < v.rect.h, "shrinking");
        run_to_rest(&mut st);
        assert!(st.pop_view().is_none(), "gone when it has come home");
    }
}

#[test]
fn the_library_sheet_taps_still_work_on_the_glass_panel() {
    let (db, mut st) = library(true, Look::Modern, true);
    let button = filter_button(&st);
    tap(&mut st, &db, button);
    run_to_rest(&mut st);
    let p = st.lib_panel().expect("the panel's places");
    // Filter tab: the first line is Unread.
    tap(&mut st, &db, p.tabs.taps[0]);
    assert_eq!(st.lib_sheet_tab, LibSheetTab::Filter);
    let p = st.lib_panel().unwrap();
    tap(&mut st, &db, p.rows[0]);
    assert!(st.library_filter.unread_only, "a tap on the first line turns Unread on");
    // Sort tab: a tap on another sort picks it.
    tap(&mut st, &db, p.tabs.taps[1]);
    assert_eq!(st.lib_sheet_tab, LibSheetTab::Sort);
    let p = st.lib_panel().unwrap();
    tap(&mut st, &db, p.rows[2]);
    assert_eq!(st.settings.library_sort, LibrarySort::ALL[2]);
    // Display tab: the three modes, the columns line and two switches.
    tap(&mut st, &db, p.tabs.taps[2]);
    let p = st.lib_panel().unwrap();
    let seg = p.modes.expect("the Display tab has the three modes");
    tap(&mut st, &db, seg.taps[2]);
    assert_eq!(st.settings.library_display, LibraryDisplay::List);
    let before = st.settings.show_unread_badges;
    tap(&mut st, &db, p.rows[2]);
    assert_ne!(st.settings.show_unread_badges, before, "the badge switch");
    let before = st.settings.show_category_tabs;
    tap(&mut st, &db, p.rows[3]);
    assert_ne!(st.settings.show_category_tabs, before, "the category tabs switch");
    // A tap outside the panel closes it.
    assert!(st.lib_sheet_open);
    let y = st.height * 0.5;
    tap(&mut st, &db, Rect::new(10.0, y, 4.0, 4.0));
    assert!(!st.lib_sheet_open);
}

#[test]
fn reduce_motion_fades_the_library_sheet_with_no_travel() {
    let (db, mut st) = library(true, Look::Modern, true);
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    let button = filter_button(&st);
    tap(&mut st, &db, button);
    st.advance_motion_ms(40.0);
    let v = st.pop_view().unwrap();
    let s = st.pop_shape(&v);
    assert_eq!(shape_box(&s), box_of(v.rect), "no travel: it is where it ends from the first frame");
    assert!(s.materialise < 1.0, "it fades in");
}

#[test]
fn classic_and_frosted_glass_off_keep_the_old_sheet() {
    for (look, frosted) in [(Look::Classic, true), (Look::Modern, false)] {
        let (db, mut st) = library(true, look, frosted);
        let button = filter_button(&st);
        tap(&mut st, &db, button);
        assert!(st.lib_sheet_open);
        st.advance_motion_ms(0.0);
        assert!(st.pop_view().is_none(), "{look:?} frosted {frosted}: no glass panel");
        assert!(st.lib_panel().is_none());
        assert!(st.overlay_open(), "the old rising sheet is still the one that moves");
    }
}
