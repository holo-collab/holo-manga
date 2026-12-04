//! The glass parts on the screens: where the header's controls are and what a tap on them
//! does, the floating bar, glass being on for Modern, and Classic staying as it was.

use super::*;
use glass_parts as gp;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 0, db);
    st.on_touch(2, x, y, 30, db);
}

fn phone(look: Look) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2160.0;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st
}

fn centre(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

#[test]
fn a_modern_main_header_has_the_title_then_the_controls_in_a_capsule() {
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    let d = st.density;
    let h = st.header_rects();
    assert!(h.lead.is_none(), "a tab page has no Back");
    assert_eq!(h.n_boxes, 3, "search, filter, refresh (the refresh goes in a later task)");
    assert_eq!(h.title_x, 16.0 * d);
    assert_eq!(h.cy, st.top_ins + 27.0 * d, "centred in the 54 dp row under the status bar");
    let t = h.trailing.unwrap();
    assert_eq!((t.h, t.x + t.w), (44.0 * d, st.width - 16.0 * d));
    // On a phone the switch is a full-width segmented control on its own row, 12 under the
    // controls; the page starts 6 under it (the chips' own 6 make 12).
    assert!(st.media_switch_below());
    let sw = st.media_switch_rect();
    assert_eq!((sw.h, sw.x, sw.w), (36.0 * d, 16.0 * d, st.width - 32.0 * d));
    assert!((sw.y - (t.y + t.h + 12.0 * d)).abs() < 0.01);
    assert!((st.header_bottom() - (sw.y + sw.h + 6.0 * d)).abs() < 0.01);
    assert!(st.main_title_slot() > 150.0 * d, "the title has the room the capsule leaves");
    // Tabs without the switch keep the 54 dp header row.
    st.screen = Screen::Main(MainTab::More);
    assert_eq!(st.header_bottom(), st.top_ins + 54.0 * d);
    // On a computer the switch stays in the title row, 12 left of the capsule.
    let mut desk = phone(Look::Modern);
    desk.desktop = true;
    desk.density = 1.0;
    desk.width = 1000.0;
    desk.window_width = 1000.0;
    desk.screen = Screen::Main(MainTab::Library);
    assert!(!desk.media_switch_below());
    let (dsw, dt) = (desk.media_switch_rect(), desk.header_rects().trailing.unwrap());
    assert_eq!(dsw.h, 36.0);
    assert!((dt.x - (dsw.x + dsw.w) - 12.0).abs() < 0.01);
    assert_eq!(desk.header_bottom(), desk.top_ins + 54.0);
}

#[test]
fn a_tap_on_each_header_box_does_that_boxs_job() {
    let db = MangaDb::open_in_memory().unwrap();
    // Library: box 0 is search, box 1 the filter sheet.
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    let h = st.header_rects();
    let (x, y) = centre(h.boxes[0]);
    tap(&mut st, &db, x, y);
    assert!(st.search_active, "search opens");
    st.search_active = false;
    let (x, y) = centre(h.boxes[1]);
    tap(&mut st, &db, x, y);
    assert!(st.lib_sheet_open, "the filter sheet opens");
    st.lib_sheet_open = false;
    // Between two boxes of a capsule there is no gap, so every x inside the capsule is a box;
    // outside it (between the switch and the capsule) nothing happens.
    let t = h.trailing.unwrap();
    let (gx, gy) = (t.x - 6.0 * st.density, st.header_rects().cy);
    tap(&mut st, &db, gx, gy);
    assert!(!st.search_active && !st.lib_sheet_open);
}

#[test]
fn back_is_the_round_button_on_an_opened_page() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::More);
    st.push_screen(Screen::Settings);
    let d = st.density;
    let h = st.header_rects();
    let back = h.lead.expect("an opened page has Back");
    assert_eq!((back.w, back.h), (44.0 * d, 44.0 * d));
    assert_eq!(h.title_x, 72.0 * d, "the title follows Back, left aligned");
    assert_eq!(st.back_zone_right(), back.x + back.w + 6.0 * d);
    let (x, y) = centre(back);
    tap(&mut st, &db, x, y);
    assert_eq!(st.screen, Screen::Main(MainTab::More), "Back goes back");
}

#[test]
fn history_clear_is_a_text_capsule_and_browse_has_a_round_search_and_a_text_capsule() {
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::History);
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 1);
    assert_eq!(h.trailing.unwrap().h, 44.0 * st.density);
    assert_eq!(st.header_words(), "Clear");
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Sources;
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 2);
    assert_eq!(h.boxes[0].w, 44.0 * st.density, "a round search button");
    assert!(h.boxes[1].w > 44.0 * st.density, "then the words");
    assert_eq!(st.header_words(), "Languages");
    // The measured width of the words wins over the first guess.
    let guess = h.boxes[1].w;
    st.set_header_words_w(90.0 * st.density);
    assert_eq!(st.header_rects().boxes[1].w, 90.0 * st.density + 32.0 * st.density);
    assert_ne!(guess, st.header_rects().boxes[1].w);
}

#[test]
fn selecting_chapters_uses_the_same_skeleton_with_a_close_and_a_select_all_capsule() {
    let mut st = phone(Look::Modern);
    st.screen = Screen::MangaDetail;
    st.detail_chapters = vec![ChapterItem { id: 1, name: "Ch 1".into(), ..Default::default() }];
    st.select_all_chapters();
    assert!(st.selecting_chapters());
    let (close, all) = st.selection_header_rects();
    let h = st.header_rects();
    assert_eq!(close, h.lead.unwrap());
    assert_eq!(all, h.boxes[0]);
    assert_eq!(st.header_words(), "Select all");
    assert_eq!((close.w, all.h), (44.0 * st.density, 44.0 * st.density));
}

#[test]
fn the_floating_bar_follows_the_glass_geometry_and_a_tap_lands_in_its_column() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    let d = st.density;
    let bar = st.nav_bar_rect();
    assert_eq!(bar, gp::tab_bar(st.width, st.height, st.bot_ins, d));
    for (i, tab) in MainTab::ALL.iter().enumerate() {
        st.screen = Screen::Main(MainTab::Library);
        let item = gp::bar_item(bar, i, 5, d);
        let (x, y) = centre(item);
        tap(&mut st, &db, x, y);
        assert_eq!(st.screen, Screen::Main(*tab), "tab {i}");
        // The whole 52-high item answers, to its very edges.
        st.screen = Screen::Main(MainTab::Library);
        tap(&mut st, &db, item.x + 1.0, item.y + 1.0);
        assert_eq!(st.screen, Screen::Main(*tab), "tab {i} corner");
    }
}

#[test]
fn classic_keeps_its_header_bar_and_tap_areas() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = phone(Look::Classic);
    st.screen = Screen::Main(MainTab::Library);
    let d = st.density;
    // The old numbers, unchanged: the header row, the full-width bar, the switch.
    assert_eq!(st.header_bottom(), st.top_ins + 54.0 * d);
    let bar = st.nav_bar_rect();
    assert_eq!((bar.x, bar.w, bar.y), (0.0, st.width, st.height - st.bot_ins - 56.0 * d));
    let sw = st.media_switch_rect();
    assert_eq!((sw.x, sw.y, sw.w, sw.h), (100.0 * d, st.top_ins + 12.0 * d, 108.0 * d, 30.0 * d));
    assert_eq!(ui_parts::HEADER_CONTROL_H_DP, 40.0);
    assert_eq!(st.back_zone_right(), 54.0 * d);
    // The search icon is where it was (a 52 dp column ending 106 from the right).
    let (w, top) = (st.width, st.top_ins);
    tap(&mut st, &db, w - 132.0 * d, top + 27.0 * d);
    assert!(st.search_active);
    st.search_active = false;
    tap(&mut st, &db, w - 80.0 * d, top + 27.0 * d);
    assert!(st.lib_sheet_open);
    // Classic selecting still has its old two rectangles.
    let mut sel = phone(Look::Classic);
    sel.screen = Screen::MangaDetail;
    let (close, all) = sel.selection_header_rects();
    assert_eq!((close.w, close.h), (54.0 * d, 54.0 * d));
    assert_eq!((all.w, all.h), (108.0 * d, 42.0 * d));
}

#[test]
fn measured_descriptions_do_not_pile_up_as_a_window_is_resized() {
    let mut st = phone(Look::Modern);
    for step in 0..200 {
        st.width = 1000.0 + step as f32;
        for row in 0..60 {
            st.set_desc_measured(&format!("row {row}"), st.width - 100.0, 1, 0);
        }
        assert!(st.desc_measured.borrow().len() <= 60, "only the current width's entries are kept (step {step})");
    }
    // The current entries are still found.
    assert_eq!(st.desc_measured("row 7", st.width - 100.0), Some((1, 0)));
    // And a hard cap holds even at one width.
    for i in 0..(ui_more::DESC_CACHE_MAX + 50) {
        st.set_desc_measured(&format!("text {i}"), 300.0, 1, 0);
    }
    assert!(st.desc_measured.borrow().len() <= ui_more::DESC_CACHE_MAX);
}

#[test]
fn glass_is_on_for_a_new_install_and_for_a_user_who_never_touched_it() {
    // A fresh install: on.
    let db = MangaDb::open_in_memory().unwrap();
    assert!(db.load_settings().frosted_glass);
    // An old install that saved the switch as off without ever choosing: on, once.
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    s.frosted_glass = false;
    db.save_settings(&s).unwrap();
    assert!(db.load_settings().frosted_glass, "never touched: turned on");
    // A user who turns it off keeps it off, across restarts and later saves.
    let mut st = AppState::new(3.0);
    st.settings = db.load_settings();
    st.toggle_frosted_glass(&db);
    assert!(!st.settings.frosted_glass);
    let mut back = db.load_settings();
    assert!(!back.frosted_glass, "a choice is kept");
    back.reader_hint_seen = true;
    db.save_settings(&back).unwrap();
    assert!(!db.load_settings().frosted_glass);
    // And on again if they turn it on.
    st.toggle_frosted_glass(&db);
    assert!(db.load_settings().frosted_glass);
}
