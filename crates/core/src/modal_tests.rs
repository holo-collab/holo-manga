//! An open sheet, panel, menu or question keeps every touch inside its own shape (empty parts
//! included): nothing under it lights up, is pressed or opens. A touch the system takes away
//! (Back from the side edge, Home from the bottom) ends with nothing done. A drag that starts in
//! the system's own gesture strip at a side edge is not the app's.

use super::*;

const W: f32 = 1080.0;
const H: f32 = 2532.0;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn library(look: Look, frosted: bool, n: usize) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..n {
        let m = db
            .upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() })
            .unwrap();
        let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.frosted_glass = frosted;
    st.settings.setup_done = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    (db, st)
}

fn looks() -> Vec<(Look, bool)> {
    vec![(Look::Modern, true), (Look::Modern, false), (Look::Classic, true), (Look::Classic, false)]
}

/// Points over `r`, kept 3 px from its edge, in a grid about every 40 px.
fn grid(r: Rect) -> Vec<(f32, f32)> {
    let mut v = Vec::new();
    let mut y = r.y + 3.0;
    while y < r.y + r.h - 3.0 {
        let mut x = r.x + 3.0;
        while x < r.x + r.w - 3.0 {
            v.push((x, y));
            x += 40.0;
        }
        y += 40.0;
    }
    v
}

/// What a tap that did nothing leaves as it was.
fn picture(st: &AppState) -> String {
    format!(
        "{:?} {:?} {} {} {} {} {} {:?} {:?} {} {} {} {} {}",
        st.screen,
        st.settings.library_display,
        st.settings.library_columns,
        st.settings.show_unread_badges,
        st.settings.show_category_tabs,
        st.scroll_y,
        st.cmds.len(),
        st.library_filter,
        st.settings.library_sort,
        st.settings.library_sort_asc,
        st.lib_sheet_open,
        st.cover_menu.is_some(),
        st.title_menu.is_some(),
        st.choice_menu.is_some(),
    )
}

// ---- the Library's sheet (the user's two reports) ----

#[test]
fn a_finger_on_the_filter_sheets_empty_part_lights_nothing_under_it() {
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 30);
        st.lib_sheet_open = true;
        let p = st.lib_panel().expect("the sheet").panel;
        let mut tried = 0;
        for (x, y) in grid(p) {
            if st.hover_spot_at(x, y).is_some() {
                continue;
            }
            tried += 1;
            st.on_touch(0, x, y, 1000, &db);
            assert_eq!(st.pressed, None, "{look:?}/{frosted}: a cover behind the sheet lit up at ({x}, {y})");
            st.on_touch(3, x, y, 1010, &db);
        }
        assert!(tried > 20, "the sweep covered the sheet ({tried} points)");
    }
}

#[test]
fn a_tap_on_the_filter_sheets_empty_part_does_nothing_at_all() {
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 30);
        st.lib_sheet_open = true;
        let p = st.lib_panel().unwrap();
        let before = picture(&st);
        for (x, y) in grid(p.panel) {
            let on_part = st.hover_spot_at(x, y).is_some() || p.bar.is_some_and(|b| b.close.contains(x, y)) || p.tabs.hit(x, y).is_some() || p.modes.is_some_and(|m| m.hit(x, y).is_some());
            if on_part {
                continue;
            }
            tap(&mut st, &db, x, y);
            assert_eq!(picture(&st), before, "{look:?}/{frosted}: a tap at ({x}, {y}) changed something");
            assert_eq!(st.pressed, None);
        }
    }
}

#[test]
fn a_tap_outside_the_sheet_closes_it_and_does_not_press_what_is_under_the_finger() {
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 30);
        st.scroll_y = 0.0;
        st.lib_sheet_open = true;
        let r = st.grid_card_rect(1, st.library_grid_top(), false);
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        st.on_touch(0, x, y, 1000, &db);
        assert_eq!(st.pressed, None, "{look:?}/{frosted}: the cover under the finger is not pressed");
        st.on_touch(2, x, y, 1030, &db);
        assert!(!st.lib_sheet_open, "the sheet closes");
        assert_eq!(st.screen, Screen::Main(MainTab::Library), "and the cover is not opened");
        assert!(st.cmds.is_empty());
    }
}

#[test]
fn a_drag_over_an_open_sheet_is_no_tap_where_it_stops() {
    // The computer's wheel is a short drag: down, a move, up where it ended.
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 30);
        st.lib_sheet_open = true;
        let p = st.lib_panel().unwrap();
        let tab = st.lib_sheet_tab;
        let row = p.rows[1];
        let (x0, y0) = (row.x + row.w * 0.5, row.y + row.h * 0.5);
        let before = picture(&st);
        st.on_touch(0, x0, y0 - 150.0, 1000, &db);
        st.on_touch(1, x0, y0 - 40.0, 1020, &db);
        st.on_touch(1, x0, y0, 1040, &db);
        st.on_touch_up_with_vel(x0, y0, 0.0, 0.0, 1060, &db);
        assert_eq!(picture(&st), before, "{look:?}/{frosted}: the lift is not a tap on the row it came to");
        assert_eq!(st.lib_sheet_tab, tab);
    }
}

// ---- every other sheet, menu and question ----

fn assert_swallowed(st: &mut AppState, db: &MangaDb, rect: Rect, name: &str, skip: &dyn Fn(&AppState, f32, f32) -> bool) {
    let mut tried = 0;
    for (x, y) in grid(rect) {
        if st.hover_spot_at(x, y).is_some() || skip(st, x, y) {
            continue;
        }
        tried += 1;
        let (scr, n) = (st.screen.clone(), st.cmds.len());
        st.on_touch(0, x, y, 1000, db);
        assert_eq!(st.pressed, None, "{name}: lit at ({x}, {y})");
        st.on_touch(2, x, y, 1030, db);
        assert!(st.modal_open(), "{name}: a tap on an empty part at ({x}, {y}) closed it");
        assert_eq!(st.screen, scr, "{name}");
        assert_eq!(st.cmds.len(), n, "{name}: a tap at ({x}, {y}) started something");
    }
    assert!(tried > 0, "{name}: nothing to try");
}

#[test]
fn the_history_question_keeps_taps_inside_its_box_and_closes_for_taps_outside() {
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 3);
        st.history_dialog = Some(ui_history::HistoryDialog { count: 3, title: "Clear history".into(), text: "Remove all of it?".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
        let (b, _) = st.history_dialog_rects().unwrap();
        assert_swallowed(&mut st, &db, b, &format!("history {look:?}/{frosted}"), &|_, _, _| false);
        tap(&mut st, &db, 5.0, 5.0);
        assert!(st.history_dialog.is_none(), "outside closes it");
    }
}

#[test]
fn the_add_on_question_keeps_taps_inside_its_box() {
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 3);
        st.addons.asking_delete = Some(Addon::NvidiaRtx);
        let (b, _) = st.addon_dialog_rects().unwrap();
        assert_swallowed(&mut st, &db, b, &format!("add-on {look:?}/{frosted}"), &|_, _, _| false);
        tap(&mut st, &db, 5.0, 5.0);
        assert!(st.addons.asking_delete.is_none(), "outside closes it");
    }
}

#[test]
fn a_settings_list_keeps_taps_inside_its_box() {
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 3);
        st.screen = Screen::Settings;
        st.choice_menu = Some((Choice::LibraryDisplay, Rect::new(40.0, 900.0, 1000.0, 180.0)));
        let b = st.choice_rect().unwrap();
        assert_swallowed(&mut st, &db, b, &format!("choice {look:?}/{frosted}"), &|_, _, _| false);
        tap(&mut st, &db, 5.0, 5.0);
        assert!(st.choice_menu.is_none(), "outside closes it");
    }
}

#[test]
fn a_held_covers_menu_keeps_taps_inside_its_box() {
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 12);
        st.scroll_y = 0.0;
        let r = st.grid_card_rect(1, st.library_grid_top(), false);
        let m = st.visible_library()[1].clone();
        st.open_cover_menu(m, r);
        let b = st.cover_menu.as_ref().unwrap().layout.menu;
        assert_swallowed(&mut st, &db, b, &format!("cover menu {look:?}/{frosted}"), &|_, _, _| false);
    }
}

fn title_page(look: Look, frosted: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = 2400.0;
    st.settings.select_tip_seen = true;
    st.settings.look = look;
    st.settings.frosted_glass = frosted;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=6).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.open_manga_detail(m, &db);
    (db, st)
}

#[test]
fn the_title_pages_menus_and_download_sheet_keep_taps_inside_their_shape() {
    for (look, frosted) in looks() {
        let (db, mut st) = title_page(look, frosted);
        st.open_title_menu(TitleMenu::More);
        let b = st.title_menu_rect().unwrap();
        let header = |s: &AppState, x: f32, y: f32| s.title_menu_rows().iter().any(|(r, it)| r.contains(x, y) && it.act == TitleAct::Header);
        assert_swallowed(&mut st, &db, b, &format!("title menu {look:?}/{frosted}"), &header);
        st.close_title_menu();
        st.open_title_menu(TitleMenu::Download);
        let sheet = st.dl_sheet().unwrap();
        let rows = st.dl_rows();
        let off = |_: &AppState, x: f32, y: f32| sheet.rows.iter().zip(rows.iter()).any(|(r, row)| !row.enabled && r.contains(x, y));
        assert_swallowed(&mut st, &db, sheet.sheet, &format!("download sheet {look:?}/{frosted}"), &off);
    }
}

#[test]
fn the_migrate_question_keeps_taps_inside_its_panel() {
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 3);
        st.migrate_confirm = Some(MigrateConfirmState { from: Rect::new(600.0, 1500.0, 300.0, 440.0), ..Default::default() });
        let b = st.migrate_panel();
        let (_, body_top, row_h, _, _) = st.migrate_confirm_layout();
        // Its three option lines are parts of it; the rest must do nothing.
        let on_line = |_: &AppState, _x: f32, y: f32| y >= body_top && y < body_top + 3.0 * row_h;
        assert_swallowed(&mut st, &db, b, &format!("migrate {look:?}/{frosted}"), &on_line);
    }
}

fn reader_open() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = 2400.0;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "M".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c".into(), name: "1".into(), ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    let list = (0..20).map(|i| PageInfo { index: i as i32, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c", list, None, 1, &db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Rtl;
    r.current_page = 4;
    r.hud_visible = true;
    for i in 0..20 {
        r.page_sizes.insert(i, (836, 1200));
    }
    st.cmds.clear();
    (db, st)
}

fn page(st: &AppState) -> usize {
    st.reader.as_ref().unwrap().current_page
}

#[test]
fn the_readers_settings_sheet_keeps_taps_inside_its_shape_and_the_page_never_turns() {
    for (look, frosted) in looks() {
        let (db, mut st) = reader_open();
        st.settings.look = look;
        st.settings.frosted_glass = frosted;
        st.open_reader_settings();
        let b = st.reader_sheet_rect();
        let close = |s: &AppState, x: f32, y: f32| s.modern() && s.reader_sheet_bar().close.contains(x, y);
        assert_swallowed(&mut st, &db, b, &format!("reader sheet {look:?}/{frosted}"), &close);
        assert_eq!(page(&st), 4, "no page turned");
    }
}

#[test]
fn the_players_panel_keeps_taps_inside_its_shape() {
    for (look, frosted) in looks() {
        let (db, mut st) = super::player_tests::playing_state();
        st.settings.look = look;
        st.settings.frosted_glass = frosted;
        let p = st.player.as_mut().unwrap();
        p.drawer_open = true;
        p.panel = crate::player::PlayerPanel::Speed;
        let b = st.player_drawer_rect();
        assert_swallowed(&mut st, &db, b, &format!("player panel {look:?}/{frosted}"), &|_, _, _| false);
        assert_eq!(st.player.as_ref().unwrap().position_ms, 60_000);
    }
}

// ---- a touch the system takes away ----

#[test]
fn a_cancelled_touch_on_a_cover_leaves_no_wash_and_taps_nothing() {
    for (look, frosted) in looks() {
        let (db, mut st) = library(look, frosted, 30);
        st.scroll_y = 0.0;
        let r = st.grid_card_rect(1, st.library_grid_top(), false);
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        st.on_touch(0, x, y, 1000, &db);
        assert!(st.pressed.is_some(), "{look:?}/{frosted}: the cover lit up");
        st.on_touch(3, x, y, 1020, &db);
        assert_eq!(st.pressed, None, "no wash left behind");
        assert_eq!(st.screen, Screen::Main(MainTab::Library), "no tap");
        assert!(!st.touch.active);
        // And the hold does not mature after the system took the finger.
        st.tick_taps(LONG_PRESS_MS + 100);
        assert!(st.cover_menu.is_none(), "no menu from a hold that was cancelled");
    }
}

#[test]
fn a_cancelled_drag_does_not_glide_on() {
    let (db, mut st) = library(Look::Modern, true, 60);
    st.scroll_y = 0.0;
    let (x, y0) = (500.0, 1800.0);
    st.on_touch(0, x, y0, 1000, &db);
    let mut y = y0;
    for i in 1..8 {
        y -= 120.0;
        st.on_touch(1, x, y, 1000 + i * 10, &db);
    }
    let at = st.scroll_y;
    st.on_touch(3, x, y, 1080, &db);
    assert_eq!(st.fling_vel, 0.0, "no fling after a cancel");
    assert_eq!(st.scroll_y, at);
    assert_eq!(st.pressed, None);
}

#[test]
fn a_cancelled_pull_springs_back_without_checking_the_library() {
    let (db, mut st) = library(Look::Modern, true, 30);
    st.scroll_y = 0.0;
    st.on_touch(0, 500.0, 600.0, 1000, &db);
    for i in 1..30 {
        st.on_touch(1, 500.0, 600.0 + 40.0 * i as f32, 1000 + i as u64 * 16, &db);
    }
    assert!(st.lib_pull > 0.0, "the page is pulled");
    st.on_touch(3, 500.0, 1700.0, 1600, &db);
    assert_eq!(st.lib_pull, 0.0);
    assert!(st.lib_sync.is_none(), "a cancelled pull checks nothing");
}

#[test]
fn a_cancelled_sideways_swipe_does_not_switch_manga_and_anime() {
    let (db, mut st) = library(Look::Modern, true, 30);
    let was = st.media_kind();
    st.on_touch(0, 900.0, 1500.0, 1000, &db);
    for i in 1..10 {
        st.on_touch(1, 900.0 - 80.0 * i as f32, 1500.0, 1000 + i as u64 * 10, &db);
    }
    st.on_touch(3, 180.0, 1500.0, 1100, &db);
    assert_eq!(st.media_kind(), was);
}

#[test]
fn a_cancelled_page_drag_does_not_turn_the_page() {
    let (db, mut st) = reader_open();
    let w = st.width;
    st.on_touch(0, w * 0.5, 1200.0, 1000, &db);
    for i in 1..10 {
        st.on_touch(1, w * 0.5 + 90.0 * i as f32, 1200.0, 1000 + i as u64 * 10, &db);
    }
    assert!(st.reader.as_ref().unwrap().page_drag_x.abs() > 100.0, "the page follows the finger");
    st.on_touch(3, w * 0.5 + 800.0, 1200.0, 1100, &db);
    assert_eq!(page(&st), 4, "no page turn");
    assert!(!st.touch.active, "so the page eases back");
}

#[test]
fn a_cancelled_scrub_on_the_page_bar_puts_the_page_back() {
    let (db, mut st) = reader_open();
    let bar = st.reader_bar();
    st.on_touch(0, bar.x + bar.w * 0.9, bar.y + bar.h * 0.5, 1000, &db);
    st.on_touch(1, bar.x + bar.w * 0.1, bar.y + bar.h * 0.5, 1020, &db);
    assert!(st.scrubbing);
    assert_ne!(page(&st), 4, "the bar moved the page while held");
    st.on_touch(3, bar.x + bar.w * 0.1, bar.y + bar.h * 0.5, 1040, &db);
    assert!(!st.scrubbing);
    assert_eq!(page(&st), 4, "the system took the finger: the page is where it was");
}

#[test]
fn a_cancelled_seek_on_the_player_puts_the_time_back() {
    for (look, frosted) in looks() {
        let (db, mut st) = super::player_tests::playing_state();
        st.settings.look = look;
        st.settings.frosted_glass = frosted;
        st.player.as_mut().unwrap().osd_visible = true;
        let bar = st.player_seekbar_rect();
        let y = bar.y + bar.h * 0.5;
        st.on_touch(0, bar.x + bar.w * 0.2, y, 1000, &db);
        st.on_touch(1, bar.x + bar.w * 0.7, y, 1040, &db);
        assert!(matches!(st.player.as_ref().unwrap().hud, Some((crate::player::Hud::Seek { .. }, _))), "{look:?}/{frosted}: the bar shows a time");
        st.on_touch(3, bar.x + bar.w * 0.7, y, 1080, &db);
        let p = st.player.as_ref().unwrap();
        assert!(p.hud.is_none(), "the time the finger was showing is gone");
        assert_eq!(p.position_ms, 60_000);
        assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })), "nothing was sent to seek");
        // A later lift (the system may send one) seeks nothing.
        st.on_touch(2, bar.x + bar.w * 0.7, y, 1100, &db);
        assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })));
    }
}

#[test]
fn a_cancelled_touch_on_the_computers_side_panel_picks_no_tab() {
    let (db, mut st) = library(Look::Modern, true, 3);
    st.desktop = true;
    st.density = 1.0;
    st.width = 1280.0;
    st.height = 800.0;
    st.set_window_width(1280.0);
    st.fit_frame();
    let (start, item) = st.sidebar_layout();
    st.on_touch(0, 100.0, start + 3.0 * item + 22.0, 1000, &db);
    st.on_touch(3, 100.0, start + 3.0 * item + 22.0, 1020, &db);
    st.on_touch(2, 100.0, start + 3.0 * item + 22.0, 1040, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "the cancelled press picked no tab, and a stray lift later does not either");
}

// ---- the system's gesture strip at the side edges ----

#[test]
fn a_drag_that_starts_in_the_gesture_strip_never_seeks_the_video() {
    for known in [None, Some((90.0, 90.0))] {
        for (look, frosted) in looks() {
            let (db, mut st) = super::player_tests::playing_state();
            st.settings.look = look;
            st.settings.frosted_glass = frosted;
            if let Some((l, r)) = known {
                st.set_gesture_insets(l, r);
            }
            st.player.as_mut().unwrap().osd_visible = true;
            // Inside the strip: 12 px in (4 dp), at mid-height; moving a long way inwards.
            for from_right in [false, true] {
                let x0 = if from_right { st.width - 12.0 } else { 12.0 };
                let dir = if from_right { -1.0 } else { 1.0 };
                st.on_touch(0, x0, 1200.0, 1000, &db);
                for i in 1..12 {
                    st.on_touch(1, x0 + dir * 60.0 * i as f32, 1200.0, 1000 + i as u64 * 10, &db);
                }
                assert!(st.player.as_ref().unwrap().hud.is_none(), "{look:?}/{frosted}/{known:?}: no seek time shows");
                st.on_touch(2, x0 + dir * 660.0, 1200.0, 1200, &db);
                assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })), "{look:?}/{frosted}/{known:?}: no seek is sent");
                assert_eq!(st.player.as_ref().unwrap().position_ms, 60_000);
            }
        }
    }
}

#[test]
fn a_drag_on_the_seek_bar_that_starts_inside_the_strip_is_not_the_bars() {
    // The first part of the bar can lie inside a wide strip: that part is the system's.
    for (look, frosted) in looks() {
        let (db, mut st) = super::player_tests::playing_state();
        st.settings.look = look;
        st.settings.frosted_glass = frosted;
        st.player.as_mut().unwrap().osd_visible = true;
        let bar = st.player_seekbar_rect();
        st.set_gesture_insets(bar.x + 60.0, 0.0);
        let y = bar.y + bar.h * 0.5;
        st.on_touch(0, bar.x + 5.0, y, 1000, &db);
        st.on_touch(1, bar.x + bar.w * 0.6, y, 1040, &db);
        assert!(st.player.as_ref().unwrap().hud.is_none(), "{look:?}/{frosted}");
        st.on_touch(2, bar.x + bar.w * 0.6, y, 1080, &db);
        assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })));
        // Past the strip the bar is the bar's again.
        st.on_touch(0, bar.x + 100.0, y, 2000, &db);
        st.on_touch(1, bar.x + bar.w * 0.6, y, 2040, &db);
        st.on_touch(2, bar.x + bar.w * 0.6, y, 2080, &db);
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })), "{look:?}/{frosted}: the bar still seeks");
    }
}

#[test]
fn a_drag_from_the_gesture_strip_still_seeks_where_the_system_has_none() {
    // A computer's window has no system strip.
    let (db, mut st) = super::player_tests::playing_state();
    st.desktop = true;
    st.player.as_mut().unwrap().osd_visible = true;
    st.on_touch(0, 12.0, 1200.0, 1000, &db);
    for i in 1..12 {
        st.on_touch(1, 12.0 + 60.0 * i as f32, 1200.0, 1000 + i as u64 * 10, &db);
    }
    st.on_touch(2, 672.0, 1200.0, 1200, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })), "a mouse drag seeks");
}

#[test]
fn a_swipe_from_the_side_edge_does_not_turn_a_reader_page() {
    let (db, mut st) = reader_open();
    st.on_touch(0, 10.0, 1200.0, 1000, &db);
    for i in 1..12 {
        st.on_touch(1, 10.0 + 80.0 * i as f32, 1200.0, 1000 + i as u64 * 10, &db);
    }
    st.on_touch_up_with_vel(890.0, 1200.0, 3000.0, 0.0, 1200, &db);
    assert_eq!(page(&st), 4, "the left edge belongs to Back");
    assert_eq!(st.reader.as_ref().unwrap().page_drag_x, 0.0);
    st.on_touch(0, W - 10.0, 1200.0, 2000, &db);
    for i in 1..12 {
        st.on_touch(1, W - 10.0 - 80.0 * i as f32, 1200.0, 2000 + i as u64 * 10, &db);
    }
    st.on_touch_up_with_vel(W - 890.0, 1200.0, -3000.0, 0.0, 2200, &db);
    assert_eq!(page(&st), 4, "and so does the right edge");
}

#[test]
fn a_swipe_from_the_side_edge_does_not_switch_manga_and_anime() {
    let (db, mut st) = library(Look::Modern, true, 30);
    let was = st.media_kind();
    st.on_touch(0, W - 10.0, 1500.0, 1000, &db);
    for i in 1..10 {
        st.on_touch(1, W - 10.0 - 80.0 * i as f32, 1500.0, 1000 + i as u64 * 10, &db);
    }
    st.on_touch_up_with_vel(W - 730.0, 1500.0, -2500.0, 0.0, 1100, &db);
    assert_eq!(st.media_kind(), was, "that swipe is Android's Back");
}

// ---- the computer's panel under the filter button ----

fn desk_library(look: Look, frosted: bool) -> (MangaDb, AppState) {
    let (db, mut st) = library(look, frosted, 40);
    st.desktop = true;
    st.density = 1.0;
    st.width = 1280.0;
    st.height = 800.0;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.set_window_width(1280.0);
    st.fit_frame();
    st.scroll_y = 0.0;
    st.lib_sheet_open = true;
    (db, st)
}

#[test]
fn the_computers_filter_panel_swallows_clicks_hover_and_the_wheel_in_its_shape() {
    for (look, frosted) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, true)] {
        let (db, mut st) = desk_library(look, frosted);
        assert!(st.desk_title(), "a computer's window");
        let shift = st.frame_shift();
        let p = st.lib_panel().expect("the panel").panel;
        assert!(p.w <= 360.0 + 0.5, "the 360 dp panel hung under the button");
        let before = picture(&st);
        let mut tried = 0;
        for (px, y) in grid(p) {
            // The window's own position of a point of the page.
            let x = px + shift;
            // The hover light: only the panel's own parts light up; nothing of the page behind.
            if let Some(s) = st.hover_spot_at(x, y) {
                assert!(p.contains(s.rect.x - shift + 1.0, s.rect.y + 1.0), "{look:?}/{frosted}: a part outside the panel lit at ({x}, {y})");
                continue;
            }
            let lp = st.lib_panel().unwrap();
            if lp.tabs.hit(px, y).is_some() || lp.modes.is_some_and(|m| m.hit(px, y).is_some()) {
                continue;
            }
            tried += 1;
            st.on_pointer_hover(x, y, 1000);
            assert!(st.hover.is_none(), "no hover light on an empty part");
            tap(&mut st, &db, x, y);
            assert_eq!(picture(&st), before, "{look:?}/{frosted}: a click at ({x}, {y}) reached the page or the panel");
            // The wheel is a short drag that starts under the pointer.
            st.on_touch(0, x, y, 2000, &db);
            st.on_touch(1, x, y + 70.0, 2010, &db);
            st.on_touch_up_with_vel(x, y + 70.0, 0.0, 0.0, 2200, &db);
            assert_eq!(picture(&st), before, "{look:?}/{frosted}: the wheel at ({x}, {y}) reached the page or a row");
        }
        assert!(tried > 3, "{look:?}/{frosted}: swept {tried} points");
        assert!(st.modal_open());
    }
}

#[test]
fn a_computer_click_outside_the_panel_closes_it_and_opens_nothing_under_the_pointer() {
    let (db, mut st) = desk_library(Look::Modern, true);
    let r = st.grid_card_rect(1, st.library_grid_top(), false);
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    assert!(!st.lib_panel().unwrap().panel.contains(x, y));
    let wx = x + st.frame_shift();
    tap(&mut st, &db, wx, y);
    assert!(!st.lib_sheet_open);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn a_click_on_the_sidebars_empty_part_closes_the_panel_and_picks_no_tab() {
    let (db, mut st) = desk_library(Look::Modern, true);
    assert!(st.lib_sheet_open);
    let (start, item) = st.sidebar_layout();
    // Below the last tab, still inside the sidebar.
    let y = start + item * (MainTab::ALL.len() as f32 + 1.0);
    let y = y.min(st.height - 4.0);
    tap(&mut st, &db, 20.0, y);
    assert!(!st.lib_sheet_open, "outside the panel: it closes");
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

// ---- Esc and Back, the wheel and the keys ----

#[test]
fn back_puts_the_players_list_away_before_it_leaves_the_video() {
    let (db, mut st) = super::player_tests::playing_state();
    st.player.as_mut().unwrap().drawer_open = true;
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Player, "still playing");
    assert!(!st.player.as_ref().unwrap().drawer_open);
    st.handle_back(&db);
    assert_ne!(st.screen, Screen::Player, "the second Back leaves");
}

#[test]
fn the_wheel_does_not_turn_a_page_under_the_readers_settings_list() {
    let (db, mut st) = reader_open();
    st.open_reader_settings();
    assert!(st.reader_wheel(-300.0, 1000, &db), "the list keeps the wheel");
    assert_eq!(page(&st), 4);
}

// ---- round 2: levels, hover spots ----

#[test]
fn a_brightness_or_volume_drag_the_system_cancels_goes_back_to_where_it_started() {
    for left in [true, false] {
        let (db, mut st) = super::player_tests::playing_state();
        let x = if left { 300.0 } else { st.width - 300.0 };
        st.on_touch(0, x, 1200.0, 1000, &db);
        for i in 1..12 {
            st.on_touch(1, x, 1200.0 - 60.0 * i as f32, 1000 + i as u64 * 10, &db);
        }
        let p = st.player.as_ref().unwrap();
        let (b0, v0) = (0.4, 0.5);
        assert!(if left { p.brightness > b0 + 0.05 } else { p.volume > v0 + 0.05 }, "the drag moved it (left {left})");
        st.cmds.clear();
        st.on_touch(3, x, 500.0, 1200, &db);
        let p = st.player.as_ref().unwrap();
        assert!((p.brightness - b0).abs() < 1e-4 && (p.volume - v0).abs() < 1e-4, "back at the start: {} {}", p.brightness, p.volume);
        assert!(p.hud.is_none());
        let sent = st.cmds.iter().any(|c| matches!(c, AppCmd::SetBrightness { .. } | AppCmd::SetVolume { .. }));
        assert!(sent, "the phone is told the old level");
    }
}

#[test]
fn the_migrate_hover_spots_stay_inside_the_panel() {
    for (look, frosted) in looks() {
        let (_db, mut st) = library(look, frosted, 3);
        st.migrate_confirm = Some(MigrateConfirmState { from: Rect::new(600.0, 1500.0, 300.0, 440.0), ..Default::default() });
        let panel = st.migrate_panel();
        for s in st.hover_spots() {
            assert!(s.rect.x >= panel.x - 0.5 && s.rect.x + s.rect.w <= panel.x + panel.w + 0.5, "{look:?}/{frosted}: {:?} is wider than {:?}", s.rect, panel);
        }
    }
}

#[test]
fn the_library_sheets_close_button_lights_under_the_pointer() {
    for (look, frosted) in looks() {
        let (_db, mut st) = library(look, frosted, 3);
        st.lib_sheet_open = true;
        let b = st.lib_panel().unwrap().bar.expect("a phone sheet has its round X");
        assert!(st.hover_spots().iter().any(|s| s.rect == b.close), "{look:?}/{frosted}");
    }
}

#[test]
fn the_title_pages_more_menu_is_fully_open_at_once_in_classic() {
    // Classic has no animation: an opened menu stands at its finished size with its words.
    for look in [Look::Classic, Look::Modern] {
        let (_db, mut st) = title_page(look, true);
        st.open_title_menu(TitleMenu::More);
        for _ in 0..40 {
            st.advance_motion_ms(100.0);
        }
        st.settle_instantly();
        let v = st.title_menu_view().expect("the menu is open");
        let sh = st.title_menu_shape(&v);
        assert!((sh.w - v.rect.w).abs() < 0.5 && (sh.h - v.rect.h).abs() < 0.5, "{look:?}: the menu is its full size, not {}x{}", sh.w, sh.h);
        assert!(sh.words > 0.99 && sh.materialise > 0.99, "{look:?}: words {} glass {}", sh.words, sh.materialise);
    }
}
