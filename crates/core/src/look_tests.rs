//! The look and the first-start guide settings: who gets Modern, and who stays on Classic.

use super::*;

#[test]
fn a_fresh_install_starts_modern_with_the_guide() {
    let db = MangaDb::open_in_memory().unwrap();
    assert!(db.is_fresh());
    let s = db.load_settings();
    assert_eq!(s.look, Look::Modern);
    assert_eq!(s.theme_mode, ThemeMode::System);
    assert!(s.frosted_glass, "glass is on for new installs");
    assert!(!s.setup_done);
}

#[test]
fn an_existing_library_skips_the_guide_and_stays_classic() {
    let db = MangaDb::open_in_memory().unwrap();
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    db.add_repo("https://example.org/index.min.json", "Example").unwrap();
    assert!(!db.is_fresh());
    let s = db.load_settings();
    assert_eq!(s.look, Look::Classic);
    assert!(s.setup_done);
    assert!(!s.new_look_note_seen);
    assert_eq!(db.list_repos().unwrap().len(), 1);
    assert_eq!(db.list_library(None, "", 0).unwrap().len(), 1);
}

#[test]
fn look_settings_survive_a_restart() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    s.look = Look::Modern;
    s.theme_mode = ThemeMode::Light;
    s.frosted_glass = true;
    s.setup_done = true;
    s.setup_page = 3;
    s.new_look_note_seen = true;
    db.save_settings(&s).unwrap();
    let b = db.load_settings();
    assert_eq!(b.look, Look::Modern);
    assert_eq!(b.theme_mode, ThemeMode::Light);
    assert!(b.frosted_glass);
    assert!(b.setup_done);
    assert_eq!(b.setup_page, 3);
    assert!(b.new_look_note_seen);
}

#[test]
fn follow_system_uses_the_systems_choice() {
    let mut st = AppState::new(3.0);
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::System;
    st.system_dark = false;
    assert!(!st.dark());
    st.system_dark = true;
    assert!(st.dark());
    st.settings.theme_mode = ThemeMode::Light;
    assert!(!st.dark());
    st.settings.theme_mode = ThemeMode::Dark;
    st.system_dark = false;
    assert!(st.dark());
    st.settings.look = Look::Classic;
    st.settings.theme_mode = ThemeMode::Light;
    assert!(st.dark());
}

fn strip_state(overflow: bool) -> (AppState, f32) {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.show_category_tabs = true;
    st.categories = vec![Category { id: 11, name: "Reading".into(), sort_order: 1 }, Category { id: 12, name: "Later".into(), sort_order: 2 }];
    let y = st.header_bottom() + 10.0;
    let none = Rect::new(0.0, 0.0, 0.0, 0.0);
    st.cat_strip_overflow = overflow;
    st.cat_tab_hits = if overflow {
        vec![Rect::new(110.0, y - 20.0, 300.0, 60.0), Rect::new(410.0, y - 20.0, 300.0, 60.0), Rect::new(710.0, y - 20.0, 250.0, 60.0), none]
    } else {
        vec![Rect::new(0.0, y - 20.0, 200.0, 60.0), Rect::new(200.0, y - 20.0, 300.0, 60.0), Rect::new(500.0, y - 20.0, 200.0, 60.0), Rect::new(700.0, y - 20.0, 200.0, 60.0)]
    };
    (st, y)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 0, db);
    st.on_touch(2, x, y, 30, db);
}

fn appearance(look: Look) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.look = look;
    st.screen = Screen::SettingsSub(SettingsSection::Appearance);
    st
}

#[test]
fn picking_modern_shows_its_theme_and_glass_rows() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = appearance(Look::Classic);
    let classic_head = st.appearance_head_h();
    let [classic_card, modern_card] = st.look_card_rects();
    tap(&mut st, &db, modern_card.x + modern_card.w * 0.5, modern_card.y + modern_card.h * 0.5);
    assert_eq!(st.settings.look, Look::Modern);
    assert!(st.appearance_head_h() > classic_head, "Theme and Frosted glass rows appear");
    // The Theme row's three choices.
    let [dark, light, system] = st.theme_option_rects();
    tap(&mut st, &db, light.x + light.w * 0.5, light.y + light.h * 0.5);
    assert_eq!(st.settings.theme_mode, ThemeMode::Light);
    tap(&mut st, &db, dark.x + dark.w * 0.5, dark.y + dark.h * 0.5);
    assert_eq!(st.settings.theme_mode, ThemeMode::Dark);
    tap(&mut st, &db, system.x + system.w * 0.5, system.y + system.h * 0.5);
    assert_eq!(st.settings.theme_mode, ThemeMode::System);
    // The Frosted glass row flips on a tap (it starts on).
    assert!(st.settings.frosted_glass);
    let g = st.frosted_row_rect();
    tap(&mut st, &db, g.x + g.w * 0.5, g.y + g.h * 0.5);
    assert!(!st.settings.frosted_glass);
    // And back to Classic.
    tap(&mut st, &db, classic_card.x + classic_card.w * 0.5, classic_card.y + classic_card.h * 0.5);
    assert_eq!(st.settings.look, Look::Classic);
}

#[test]
fn classic_hides_the_rows_that_change_nothing_in_classic() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = appearance(Look::Classic);
    let modern = appearance(Look::Modern);
    // Theme, Frosted glass and Reduce motion only change Modern: Classic does not show them, and
    // what is below them starts right under the look cards.
    assert!(st.appearance_head_h() < modern.appearance_head_h());
    assert_eq!(st.theme_row_rect().h, 0.0);
    assert_eq!(st.frosted_row_rect().h, 0.0);
    assert_eq!(st.reduce_row_rect().h, 0.0);
    assert_eq!(st.appearance_geom().library_label_y, (glass_parts::PAGE_TOP_DP + glass_parts::LABEL_H_DP + glass_parts::LABEL_BOTTOM_DP + glass_parts::LOOK_CARD_H_DP + glass_parts::LABEL_TOP_DP) * st.density);
    // The look cards still switch the look.
    let [_, m] = st.look_card_rects();
    tap(&mut st, &db, m.x + m.w * 0.5, m.y + m.h * 0.5);
    assert_eq!(st.settings.look, Look::Modern);
    assert_eq!(st.appearance_head_h(), modern.appearance_head_h());
}

#[test]
fn appearance_choices_are_saved() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = appearance(Look::Classic);
    st.set_look(Look::Modern, &db);
    st.set_theme_mode(ThemeMode::Light, &db);
    st.toggle_frosted_glass(&db);
    let s = db.load_settings();
    assert_eq!(s.look, Look::Modern);
    assert_eq!(s.theme_mode, ThemeMode::Light);
    assert!(!s.frosted_glass, "it started on, the tap turned it off, and that choice is kept");
}

fn phone(look: Look) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.settings.look = look;
    st
}

#[test]
fn a_tap_on_the_floating_bar_picks_the_tab_under_it() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = phone(Look::Modern);
    let bar = st.nav_bar_rect();
    let d = st.density;
    assert!((bar.x - 21.0 * d).abs() < 0.5 && (bar.w - (st.width - 42.0 * d)).abs() < 0.5);
    assert!((bar.h - 62.0 * d).abs() < 0.5);
    // 6 dp above the phone's gesture area, which is taller than the 21 dp Apple's bar floats at.
    assert!((bar.y + bar.h - (st.height - 22.0 * d)).abs() < 0.5);
    let tab_w = bar.w / MainTab::ALL.len() as f32;
    for (i, tab) in MainTab::ALL.iter().enumerate() {
        st.screen = Screen::Main(MainTab::Library);
        tap(&mut st, &db, bar.x + tab_w * (i as f32 + 0.5), bar.y + bar.h * 0.5);
        assert_eq!(st.screen, Screen::Main(*tab), "tab {i}");
    }
}

#[test]
fn a_tap_beside_the_floating_bar_reaches_the_page() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    let bar = st.nav_bar_rect();
    // In the margin left of the pill, at the pill's height: no tab change.
    tap(&mut st, &db, 4.0, bar.y + bar.h * 0.5);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    // Under the pill, in the gap to the screen bottom.
    tap(&mut st, &db, bar.x + bar.w * 0.9, bar.y + bar.h + 6.0);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    // Classic's bar also floats on phones with the exact same margins and geometry as Modern.
    let c = phone(Look::Classic);
    let cb = c.nav_bar_rect();
    assert_eq!(cb, bar);
}

#[test]
fn the_last_row_scrolls_clear_of_the_floating_bar() {
    let d = 3.0;
    let m = phone(Look::Modern);
    let bar = m.nav_bar_rect();
    // The content runs to the bottom of the screen, but its scroll range ends at the pill.
    assert_eq!(m.content_bottom(), m.height);
    assert!(m.bottom_bar_top() <= bar.y);
    assert!(m.height - m.bottom_bar_top() >= (62.0 + 21.0) * d);
    // Classic's bar also floats: content flows behind it while the scroll range ends at its top.
    let c = phone(Look::Classic);
    assert_eq!(c.bottom_bar_top(), c.nav_bar_rect().y);
    assert_eq!(c.content_bottom(), c.height);
    let mut wide = phone(Look::Modern);
    // The old 600 dp case again: the unfolded phone keeps its rail (`UNFOLDED_RAIL`), so there
    // is no floating bar to clear.
    wide.set_window_width(1800.0);
    wide.fit_frame();
    wide.screen = Screen::Main(MainTab::Library);
    assert_eq!(wide.bottom_bar_top(), wide.height - wide.bot_ins);
}

#[test]
fn the_desktop_sidebar_is_a_flat_column_in_modern() {
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1400.0;
    st.window_width = 1400.0;
    st.height = 900.0;
    st.screen = Screen::Main(MainTab::Library);
    st.settings.look = Look::Modern;
    assert!(st.wide_sidebar());
    let p = st.sidebar_rect();
    assert_eq!((p.x, p.y, p.w), (0.0, 0.0, 264.0));
    assert_eq!(p.h, st.height);
    // Its rows sit inside the column.
    let (start, item_h) = st.sidebar_layout();
    assert!(start > p.y && start + item_h * 5.0 < p.y + p.h);
    st.settings.look = Look::Classic;
    let c = st.sidebar_rect();
    assert_eq!((c.x, c.y, c.w, c.h), (0.0, 0.0, 264.0, 900.0), "Classic has the same panel in a computer window");
}

#[test]
fn the_header_title_shrinks_to_fit_a_narrow_phone() {
    let mut wide = phone(Look::Modern);
    wide.width = 1260.0; // 420 dp
    wide.screen = Screen::Main(MainTab::Library);
    assert_eq!(wide.header_title_dp(88.0 * 3.0), 26.0);
    let mut narrow = phone(Look::Modern);
    narrow.width = 990.0; // 330 dp
    narrow.screen = Screen::Main(MainTab::Library);
    assert!(narrow.main_title_slot() > 0.0, "the title is never hidden");
    // The switch has its own row, so the title only shares its row with the icons: a long
    // word still steps down on a narrow phone.
    let size = narrow.header_title_dp(220.0 * 3.0);
    assert!(size < 26.0 && size >= 20.0);
    // A word that is far too long still gets the smallest size, not nothing.
    assert_eq!(narrow.header_title_dp(900.0), 20.0);
}

#[test]
fn taps_in_the_sidebar_margin_do_nothing_in_modern() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1400.0;
    st.window_width = 1400.0;
    st.height = 900.0;
    st.screen = Screen::Main(MainTab::Library);
    st.settings.look = Look::Modern;
    let (start, item_h) = st.sidebar_layout();
    let row = start + item_h * 4.5; // the last tab
    // In the 16 dp margin left of the panel, and in the gap between panel and page.
    tap(&mut st, &db, 4.0, row);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    tap(&mut st, &db, 256.0, row);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    // Inside the panel the same row is a tab (More is the two-column page: the tab is lit).
    tap(&mut st, &db, 100.0, row);
    assert_eq!(st.home_tab(), MainTab::ALL[4]);
    // Classic has the same inset rows: a tap in the margin does nothing, one on a row picks it.
    let mut c = AppState::new(1.0);
    c.desktop = true;
    c.width = 1400.0;
    c.window_width = 1400.0;
    c.height = 900.0;
    c.screen = Screen::Main(MainTab::Library);
    c.settings.look = Look::Classic;
    c.fit_frame();
    let (cs, ch) = c.sidebar_layout();
    tap(&mut c, &db, 4.0, cs + ch * 4.5);
    assert_eq!(c.screen, Screen::Main(MainTab::Library));
    tap(&mut c, &db, 100.0, cs + ch * 4.5);
    assert_eq!(c.home_tab(), MainTab::ALL[4]);
}

#[test]
fn messages_sit_above_the_floating_bar() {
    let mut m = phone(Look::Modern);
    m.screen = Screen::Main(MainTab::More);
    let bar = m.nav_bar_rect();
    assert!(m.toast_bottom() <= bar.y, "a short message clears the pill");
    m.toast_with("Removed", ToastAction::UndoHistory);
    let (box_rect, _) = m.toast_action_rects().unwrap();
    assert!(box_rect.y + box_rect.h <= bar.y, "a message with a button clears the pill");
    // Classic's flat bar is lower: its message clears it too.
    let mut c = phone(Look::Classic);
    c.screen = Screen::Main(MainTab::More);
    assert!(c.toast_bottom() <= c.nav_bar_rect().y);
}

#[test]
fn the_sidebar_hover_follows_the_inset_rows_in_modern() {
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1400.0;
    st.window_width = 1400.0;
    st.height = 900.0;
    st.screen = Screen::Main(MainTab::Library);
    st.settings.look = Look::Modern;
    st.fit_frame();
    let (start, item_h) = st.sidebar_layout();
    let y = start + item_h * 1.5;
    assert!(st.hover_spot_at(4.0, y).is_none(), "the margin is not a button");
    let spot = st.hover_spot_at(100.0, y).expect("a row");
    let p = st.sidebar_rect();
    assert!(spot.rect.x >= p.x && spot.rect.x + spot.rect.w <= p.x + p.w, "the wash stays inside the panel");
    st.settings.look = Look::Classic;
    assert!(st.hover_spot_at(4.0, y).is_none(), "Classic has the same inset rows");
}

fn lib_sheet_top(st: &AppState) -> f32 {
    st.height - (372.0 * st.density + st.bot_ins)
}

#[test]
fn lib_sheet_taps_hit_the_drawn_rows_in_both_looks() {
    let db = MangaDb::open_in_memory().unwrap();
    let d = 3.0;
    // Both looks have one sheet whether Frosted glass is on or off: its rows and tabs take the taps.
    for (look, frosted) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, false)] {
        let mut m = phone(look);
        m.settings.frosted_glass = frosted;
        m.lib_sheet_open = true;
        m.lib_sheet_tab = LibSheetTab::Filter;
        let p = m.lib_panel().expect("the sheet");
        let (r0, r2, r3) = (p.rows[0], p.rows[2], p.rows[3]);
        tap(&mut m, &db, r0.x + 40.0, r0.y + r0.h - 2.0 * d);
        assert!(m.library_filter.unread_only, "{look:?} frosted {frosted}: first row");
        assert!(!m.library_filter.started_only, "{look:?} frosted {frosted}: not the second row");
        tap(&mut m, &db, r2.x + 40.0, r2.y + 2.0 * d);
        assert!(m.library_filter.completed_only, "{look:?} frosted {frosted}: third row");
        tap(&mut m, &db, r3.x + 40.0, r3.y + 2.0 * d);
        assert!(!m.library_filter.unread_only, "{look:?} frosted {frosted}: reset");
        let sort = p.tabs.taps[1];
        tap(&mut m, &db, sort.x + sort.w * 0.5, sort.y + sort.h - 1.0);
        assert_eq!(m.lib_sheet_tab, LibSheetTab::Sort, "{look:?} frosted {frosted}: the tab's bottom edge");
    }
}

#[test]
fn a_system_switch_to_light_redraws_in_light() {
    let mut st = AppState::new(3.0);
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::System;
    assert!(st.dark());
    st.needs_redraw = false;
    st.on_system_look(false, "id_ID.UTF-8");
    assert!(!st.dark());
    assert_eq!(st.system_lang, "id");
    assert!(st.needs_redraw);
}

#[test]
fn the_bars_are_told_when_the_drawn_look_turns_light() {
    let bars = |st: &AppState| st.cmds.iter().filter(|c| matches!(c, AppCmd::SystemBars { .. })).count();
    let mut st = AppState::new(3.0);
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::System;
    st.note_bars();
    assert!(matches!(st.cmds.last(), Some(AppCmd::SystemBars { dark: true })), "told once at the start");
    st.note_bars();
    assert_eq!(bars(&st), 1, "not again while nothing changed");
    st.on_system_look(false, "en");
    st.note_bars();
    assert_eq!(bars(&st), 2);
    assert!(matches!(st.cmds.last(), Some(AppCmd::SystemBars { dark: false })));
    st.note_bars();
    st.on_system_look(false, "en");
    st.note_bars();
    assert_eq!(bars(&st), 2, "still light, nothing more to say");
    st.settings.look = Look::Classic;
    st.note_bars();
    assert_eq!(bars(&st), 3);
    assert!(matches!(st.cmds.last(), Some(AppCmd::SystemBars { dark: true })));
}

#[test]
fn a_new_window_is_told_the_bar_colour_again() {
    let bars = |st: &AppState| st.cmds.iter().filter(|c| matches!(c, AppCmd::SystemBars { dark: true })).count();
    let mut st = AppState::new(3.0);
    st.note_bars();
    assert_eq!(bars(&st), 1);
    st.note_bars();
    assert_eq!(bars(&st), 1);
    st.forget_bars();
    st.note_bars();
    assert_eq!(bars(&st), 2, "a new window gets the same colour again");
}

#[test]
fn novel_reader_theme_drives_system_bar_polarity() {
    let last_dark = |st: &AppState| {
        st.cmds.iter().rev().find_map(|c| match c {
            AppCmd::SystemBars { dark } => Some(*dark),
            _ => None,
        })
    };
    let mut st = AppState::new(3.0);
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::Dark;
    st.note_bars();
    assert_eq!(last_dark(&st), Some(true));

    st.screen = Screen::NovelReader;
    st.settings.novel_theme = NovelTheme::Light.key().into();
    st.note_bars();
    assert_eq!(last_dark(&st), Some(false), "Light novel theme needs dark status bar icons");

    st.settings.novel_theme = NovelTheme::Sepia.key().into();
    st.note_bars();
    assert_eq!(last_dark(&st), Some(false), "Sepia novel theme needs dark status bar icons");

    st.settings.novel_theme = NovelTheme::Dark.key().into();
    st.note_bars();
    assert_eq!(last_dark(&st), Some(true));

    st.settings.novel_theme = NovelTheme::Amoled.key().into();
    st.note_bars();
    assert_eq!(last_dark(&st), Some(true));

    st.settings.novel_theme = NovelTheme::Light.key().into();
    st.note_bars();
    assert_eq!(last_dark(&st), Some(false));

    st.screen = Screen::Main(MainTab::Library);
    st.note_bars();
    assert_eq!(last_dark(&st), Some(true), "leaving NovelReader restores app theme polarity");
}

#[test]
fn taps_above_the_grid_never_open_a_cover() {
    // With glass, covers are drawn up under the header and chips; a tap there is the header's.
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    st.scroll_y = 400.0;
    let grid_top = st.library_grid_top();
    let idx = (0..60)
        .find(|&i| {
            let r = st.grid_card_rect(i, grid_top, false);
            r.y < grid_top - 8.0 && r.y + r.h > grid_top + 8.0
        })
        .expect("a card straddles the top of the grid");
    let r = st.grid_card_rect(idx, grid_top, false);
    assert_eq!(st.hit_manga_grid(r.x + 5.0, grid_top - 4.0, grid_top, 60, false), None);
    assert_eq!(st.hit_manga_grid(r.x + 5.0, grid_top + 4.0, grid_top, 60, false), Some(idx));
}

#[test]
fn existing_users_see_the_new_look_note_once() {
    let db = MangaDb::open_in_memory().unwrap();
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    let mut st = phone(Look::Classic);
    st.settings = db.load_settings();
    st.screen = Screen::Main(MainTab::More);
    assert!(st.new_look_note_shown(), "an old library sees the note on More");
    let first_row = st.more_layout()[0].0;
    // Closing it marks it seen, keeps it seen, and the rows move back up.
    let close = st.new_look_note_close_rect();
    tap(&mut st, &db, close.x + close.w * 0.5, close.y + close.h * 0.5);
    assert!(!st.new_look_note_shown());
    assert!(db.load_settings().new_look_note_seen, "saved, so it stays gone after a restart");
    assert!(st.more_layout()[0].0 < first_row);
    assert_eq!(st.screen, Screen::Main(MainTab::More), "closing does not leave the page");
    // After a restart it stays gone.
    let mut again = phone(Look::Classic);
    again.settings = db.load_settings();
    assert!(!again.new_look_note_shown());

    // A tap on the note itself marks it seen too, and takes the user to Appearance.
    let db2 = MangaDb::open_in_memory().unwrap();
    db2.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    let mut st = phone(Look::Classic);
    st.settings = db2.load_settings();
    st.screen = Screen::Main(MainTab::More);
    let r = st.new_look_note_rect();
    tap(&mut st, &db2, r.x + 40.0, r.y + r.h * 0.5);
    assert!(!st.new_look_note_shown());
    assert!(db2.load_settings().new_look_note_seen);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance));
}

#[test]
fn new_users_never_see_the_note() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = phone(Look::Modern);
    st.settings = db.load_settings();
    st.screen = Screen::Main(MainTab::More);
    assert_eq!(st.settings.look, Look::Modern);
    assert!(!st.new_look_note_shown());
    // Someone who later switches to Modern on their own has found it already.
    let mut old = phone(Look::Classic);
    old.settings.look = Look::Modern;
    assert!(!old.new_look_note_shown());
    // The note is a More page thing only.
    let mut lib = phone(Look::Classic);
    lib.screen = Screen::Main(MainTab::Library);
    assert!(!lib.new_look_note_shown());
}

#[test]
fn the_theme_choice_is_one_connected_track_of_chip_height() {
    let st = appearance(Look::Modern);
    let [a, b, c] = st.theme_option_rects();
    let d = st.density;
    assert_eq!(a.h, 36.0 * d);
    assert!((a.x + a.w - b.x).abs() < 0.01 && (b.x + b.w - c.x).abs() < 0.01, "the options touch");
    assert!((a.x - 16.0 * d).abs() < 0.01 && (c.x + c.w - (st.width - 16.0 * d)).abs() < 0.01, "a 16 dp margin each side");
}

#[test]
fn long_descriptions_on_more_and_settings_rows_take_two_lines_and_taps_follow() {
    let db = MangaDb::open_in_memory().unwrap();
    for look in [Look::Classic, Look::Modern] {
        // A 360 dp phone at density 3.
        let mut st = AppState::new(3.0);
        st.width = 1080.0;
        st.height = 2400.0;
        st.settings.look = look;
        st.screen = Screen::Main(MainTab::More);
        let d = st.density;
        // Classic's rows are 58 dp; Modern's are the glass grid's 60 (a name and a grey line).
        let (min, hub_min) = (56.0, 56.0);
        let rows = st.more_layout();
        let find = |row| rows.iter().find(|(_, _, r)| *r == row).copied().unwrap();
        let (_, h_dl, _) = find(MoreRow::DownloadedOnly);
        let (_, h_inc, _) = find(MoreRow::Incognito);
        let (_, h_about, _) = find(MoreRow::About);
        // Modern cuts every description to one line (no row is marked two), so its rows never
        // grow; Classic's 12 dp fits this one on one line too (the estimate at this width).
        assert_eq!(h_dl, min * d, "{look:?}: 'Show only titles with downloaded chapters'");
        assert_eq!(h_inc, min * d, "{look:?}: a short line keeps the usual height");
        assert_eq!(h_about, 56.0 * d, "no second line on About");
        // Rows follow each other with no gap or overlap inside a group, and a tap in the
        // taller row's lower half still opens that row.
        let (y_dl, _, _) = find(MoreRow::DownloadedOnly);
        assert!((y_dl + h_dl - find(MoreRow::Incognito).0).abs() < 0.01);
        st.settings.downloaded_only = false;
        let y = st.header_bottom() + y_dl + h_dl - 4.0 * d;
        tap(&mut st, &db, 200.0, y);
        assert!(st.settings.downloaded_only, "{look:?}: the lower part of the two-line row toggles it");
        assert!(!st.settings.incognito_mode);

        // Settings hub: a name and no grey line, so every row is the one-line height.
        st.screen = Screen::Settings;
        let i = SettingsSection::HUB.iter().position(|s| *s == SettingsSection::DataStorage).unwrap();
        assert_eq!(st.hub_row_lines(i), 0);
        assert!(st.hub_row_h(i) <= hub_min * d);
        let short = SettingsSection::HUB.iter().position(|s| *s == SettingsSection::Reader).unwrap();
        assert_eq!(st.hub_row_h(short), hub_min * d);
        // Rows add up; each tap lands in its own row, top and bottom edge.
        let mut y = 11.0 * d;
        for k in 0..SettingsSection::HUB.len() {
            assert!((st.hub_row_top(k) - y).abs() < 0.01);
            assert_eq!(st.hub_row_at(y + 1.0), Some(k));
            assert_eq!(st.hub_row_at(y + st.hub_row_h(k) - 1.0), Some(k));
            y += st.hub_row_h(k);
        }
        assert_eq!(st.hub_row_at(y + 1.0), None);
        assert!((st.hub_total_h() - y).abs() < 0.01);
    }
}

#[test]
fn a_repo_card_gives_its_status_a_line_and_its_buttons_a_row() {
    let st = phone(Look::Modern);
    let d = st.density;
    let c = st.repo_card_rect(0);
    let (rf, rm) = (st.repo_refresh_rect(0), st.repo_remove_rect(0));
    assert_eq!([rf.h, rm.h], [36.0 * d, 36.0 * d]);
    // Inside the card, side by side, below the status line (which is drawn at 66 dp).
    for b in [rf, rm] {
        assert!(b.x >= c.x && b.x + b.w <= c.x + c.w && b.y + b.h <= c.y + c.h);
        assert!(b.y >= c.y + 72.0 * d, "buttons start under the status line");
    }
    assert!(rf.x + rf.w <= rm.x);
    // The next card starts below this one.
    assert!(st.repo_card_rect(1).y >= c.y + c.h);
}

fn modern_strip() -> (AppState, f32) {
    let (mut st, y) = strip_state(false);
    st.settings.look = Look::Modern;
    st.screen = Screen::Main(MainTab::Library);
    let y = st.cat_strip_rect().y + 10.0; // the phone's chips scroll with the page, under the switch
    // Four chips 300 px wide with 24 px gaps and a 48 px margin: 1368 px in a 1080 px view.
    st.cat_total_w = 48.0 * 2.0 + 4.0 * 300.0 + 3.0 * 24.0;
    st.cat_tab_hits = (0..4).map(|i| Rect::new(48.0 + i as f32 * 324.0, y - 40.0, 300.0, 120.0)).collect();
    (st, y)
}

fn drag(st: &mut AppState, db: &MangaDb, from: (f32, f32), to: (f32, f32)) {
    st.on_touch(0, from.0, from.1, 0, db);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        st.on_touch(1, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, 10 * i, db);
    }
    st.on_touch(2, to.0, to.1, 80, db);
}

#[test]
fn modern_chips_slide_sideways_with_no_arrows_and_clamp_to_their_content() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, y) = modern_strip();
    assert_eq!(st.cat_max_scroll(), 288.0);
    // Dragging left moves the chips, and the page does not scroll.
    st.scroll_y = 0.0;
    drag(&mut st, &db, (800.0, y), (600.0, y));
    assert!((st.cat_scroll - 200.0).abs() < 0.5, "{}", st.cat_scroll);
    assert_eq!(st.scroll_y, 0.0);
    // Past the end it stops; past the start too.
    drag(&mut st, &db, (800.0, y), (100.0, y));
    assert_eq!(st.cat_scroll, 288.0);
    drag(&mut st, &db, (100.0, y), (1000.0, y));
    assert_eq!(st.cat_scroll, 0.0);
    // On the desktop a sideways drag slides it too; a vertical wheel turn
    // belongs to the page now (see the top_scroll tests).
    st.desktop = true;
    st.cat_scroll = 0.0;
    let y = st.cat_strip_rect().y + 10.0; // no switch row on a computer
    drag(&mut st, &db, (800.0, y), (650.0, y));
    assert!((st.cat_scroll - 150.0).abs() < 0.5);
}

#[test]
fn a_short_tap_still_picks_a_chip_and_a_long_drag_does_not() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, y) = modern_strip();
    assert_eq!(st.active_category, None);
    // The chip at 372..672 is "Default" (index 1 -> category 0 "Default" means Some(0)).
    tap(&mut st, &db, 500.0, y);
    assert_eq!(st.active_category, Some(0));
    // A drag that starts on a chip slides the strip and picks nothing.
    st.active_category = None;
    drag(&mut st, &db, (500.0, y), (300.0, y));
    assert_eq!(st.active_category, None);
    assert!(st.cat_scroll > 100.0);
}

#[test]
fn the_chosen_chip_is_scrolled_fully_into_view() {
    use ui_parts::reveal_scroll;
    // A chip already in view leaves the strip alone.
    assert_eq!(reveal_scroll(0.0, 1080.0, 48.0, 348.0, 48.0, 312.0), 0.0);
    // One cut off at the right edge brings the strip along, with the margin to spare.
    assert_eq!(reveal_scroll(0.0, 1080.0, 1020.0, 1320.0, 48.0, 312.0), 288.0);
    // One cut off at the left goes back, never past the start; never past the end.
    assert_eq!(reveal_scroll(300.0, 1080.0, 48.0, 348.0, 48.0, 312.0), 0.0);
    assert_eq!(reveal_scroll(0.0, 1080.0, 1100.0, 1500.0, 48.0, 312.0), 312.0);
    // Whatever the scroll, the result shows the chip when it fits.
    for scroll in [0.0_f32, 100.0, 250.0, 312.0] {
        for (l, r) in [(48.0_f32, 348.0), (372.0, 672.0), (696.0, 996.0), (1020.0, 1320.0)] {
            let s = reveal_scroll(scroll, 1080.0, l, r, 48.0, 312.0);
            assert!(l >= s && r <= s + 1080.0, "{scroll} {l}: {s}");
        }
    }
}

#[test]
fn a_strip_slide_never_flings_the_page() {
    let db = MangaDb::open_in_memory().unwrap();
    for desktop in [false, true] {
        let (mut st, y) = modern_strip();
        st.desktop = desktop;
        st.max_scroll = 5000.0;
        // A little way down: on a phone the chips scroll with the page.
        st.scroll_y = if desktop { 1000.0 } else { 100.0 };
        let (start_scroll, y) = (st.scroll_y, st.cat_strip_rect().y + 10.0);
        // A fast sideways slide with speed in both axes.
        let to = (500.0, y);
        st.on_touch(0, 800.0, y, 0, &db);
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            st.on_touch(1, 800.0 + (to.0 - 800.0) * t, y + (to.1 - y) * t, 10 * i, &db);
        }
        st.on_touch_up_with_vel(to.0, to.1, -2000.0, -3000.0, 70, &db);
        assert!(st.cat_scroll > 0.0, "desktop {desktop}: the strip slid");
        assert_eq!(st.fling_vel, 0.0, "desktop {desktop}: the page does not glide");
        assert_eq!(st.scroll_y, start_scroll, "desktop {desktop}: the page stayed put");
    }
}

#[test]
fn a_page_scroll_that_turns_sideways_never_slides_the_strip() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, _) = modern_strip();
    st.max_scroll = 5000.0;
    st.scroll_y = 100.0;
    let y = st.cat_strip_rect().y + 10.0;
    // The finger starts on the strip going down (the page's), then turns sideways.
    st.on_touch(0, 800.0, y, 0, &db);
    for i in 1..=3 {
        st.on_touch(1, 800.0, y + 40.0 * i as f32, 10 * i, &db);
    }
    let before = st.scroll_y;
    assert!(before < 100.0, "the page scrolled");
    for i in 1..=6 {
        st.on_touch(1, 800.0 - 60.0 * i as f32, y + 120.0, 40 + 10 * i, &db);
    }
    assert_eq!(st.cat_scroll, 0.0, "the strip did not move");
    st.on_touch(2, 440.0, y + 120.0, 120, &db);
    assert_eq!(st.cat_scroll, 0.0);
    // And the page scroll was not turned into a strip slide at the start either.
    assert_eq!(st.cat_gesture, None);
}

#[test]
fn buttons_inside_cards_move_in_with_the_card_edge_in_both_looks() {
    let mut rects = Vec::new();
    for look in [Look::Modern, Look::Classic] {
        let mut st = phone(look);
        let d = st.density;
        st.history = vec![HistoryEntry { manga_url: "/a".into(), ..Default::default() }];
        st.screen = Screen::Main(MainTab::History);
        assert_eq!(st.card_shift_px(), 18.0 * d, "{look:?}: rows laid out 14 dp in end up 16 dp inside a card that is 16 dp from the page");
        let r = st.history_remove_rect(0).unwrap();
        // The cross is a 44 box centred 26 dp in from the card's edge, and the card is 16 dp in from the page.
        assert_eq!(r.w, 44.0 * d);
        assert!((r.x + r.w * 0.5 - (st.width - 16.0 * d - 26.0 * d)).abs() < 0.01, "{look:?}: the cross moves in with the card's right edge");
        rects.push(r);
    }
    assert_eq!(rects[0], rects[1], "the same cross in both looks");
}

#[test]
fn the_look_cards_keep_their_shape_in_both_looks() {
    // A phone's cards (about 143 to 170 dp wide, 172 high) keep their proportions in both looks.
    for look in [Look::Modern, Look::Classic] {
        for dp in [330.0_f32, 360.0, 412.0] {
            let mut st = AppState::new(2.0);
            st.width = dp * 2.0;
            st.height = 1600.0;
            st.settings.look = look;
            st.screen = Screen::SettingsSub(SettingsSection::Appearance);
            let [classic, modern] = st.look_card_rects();
            let half = (dp - 32.0 - 12.0) / 2.0 * 2.0;
            assert!((classic.w - half).abs() < 0.01, "{look:?} {dp}: width {}", classic.w / 2.0);
            assert_eq!(classic.w, modern.w);
            assert_eq!(classic.x, 32.0, "the first card is on the 16 dp margin");
            assert!((modern.x - (classic.x + classic.w + 24.0)).abs() < 0.01, "12 dp between");
            assert!(classic.w / classic.h < 1.45, "{dp}: never a flat strip ({} by {})", classic.w, classic.h);
        }
    }
}

/// Classic is dark only: the Theme choice changes nothing in it (the page, the bars and the
/// typing box stay the same for every choice), which is why its row is not shown; the choice
/// itself is kept for Modern.
#[test]
fn the_theme_choice_changes_nothing_in_classic_and_its_row_is_hidden() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = appearance(Look::Classic);
    st.system_dark = false;
    let seen: Vec<_> = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System]
        .into_iter()
        .map(|m| {
            st.settings.theme_mode = m;
            (st.dark(), st.search_ink(), st.theme_row_rect().h)
        })
        .collect();
    assert!(seen.windows(2).all(|w| w[0] == w[1]), "{seen:?}");
    assert!(seen[0].0 && seen[0].2 == 0.0);
    st.set_theme_mode(ThemeMode::Light, &db);
    st.set_look(Look::Modern, &db);
    assert!(!st.dark() && st.theme_row_rect().h > 0.0, "the kept Light choice applies again in Modern");
}

#[test]
fn modern_and_classic_phone_tabs_keep_labels_and_share_floating_geometry() {
    for look in [Look::Modern, Look::Classic] {
        for d in [1.0, 2.0, 3.0] {
            for bottom in [0.0, 16.0, 34.0, 40.0] {
                for dark in [false, true] {
                    let mut st = phone(look);
                    st.density = d;
                    st.width = 320.0 * d;
                    st.height = 800.0 * d;
                    st.bot_ins = bottom * d;
                    st.system_dark = dark;
                    st.screen = Screen::Main(MainTab::Library);
                    let bar = st.full_bar_rect();
                    assert_eq!(bar.h, 62.0 * d);
                    assert_eq!(bar.x, 21.0 * d);
                    assert!(bar.y + bar.h <= st.height - st.bot_ins);
                    assert_eq!(st.bottom_bar_top(), bar.y);
                    assert_eq!(st.content_bottom() - st.bottom_bar_top(), st.height - bar.y);
                    assert_eq!(st.toast_bottom(), bar.y - 12.0 * d);
                    st.lib_sync = Some(LibrarySync { total: 2, done: 1, ..Default::default() });
                    let (pill, _) = st.library_pill_rects().unwrap();
                    assert_eq!(pill.y + pill.h, bar.y - 12.0 * d);
                    st.lib_sync = None;
                    let db = MangaDb::open_in_memory().unwrap();
                    for tab in MainTab::ALL {
                        assert_eq!(st.drawn_tab_label(tab), Some(tab.label()));
                        let item = st.tab_item_rect(bar, tab as usize);
                        assert_eq!(item.y + item.h * 0.5, bar.y + bar.h * 0.5);
                        let (x, y) = (item.x + item.w * 0.5, item.y + item.h * 0.5);
                        assert!(bar.contains(x, y));
                        assert_eq!(glass_parts::bar_column_at(bar, x, MainTab::ALL.len(), d), tab as usize);
                        tap(&mut st, &db, x, y);
                        assert_eq!(st.screen, Screen::Main(tab));
                    }
                }
            }
        }
    }
}

#[test]
fn icon_only_tabs_leave_other_navigation_and_trays_unchanged() {
    let mut st = phone(Look::Classic);
    for tab in MainTab::ALL { assert_eq!(st.drawn_tab_label(tab), Some(tab.label())); }
    assert_eq!(st.full_bar_rect().h, 62.0 * st.density);
    for w in [390.0, 880.0, 1280.0] {
        st.settings.look = Look::Modern;
        st.desktop = true;
        st.set_window_width(w * st.density);
        st.fit_frame();
        assert!(!st.icon_only_tabs());
        assert_eq!(st.full_bar_rect().h, 62.0 * st.density);
        for h in [52.0, 57.0, 62.0] {
            let bar = Rect::new(0.0, 0.0, 350.0 * st.density, h * st.density);
            assert_eq!(st.tab_item_rect(bar, 0), glass_parts::bar_item(bar, 0, MainTab::ALL.len(), st.density));
        }
        for tab in MainTab::ALL { assert_eq!(st.drawn_tab_label(tab), Some(tab.label())); }
    }
    st.desktop = false;
    st.set_window_width(1000.0 * st.density);
    st.fit_frame();
    assert!(st.use_nav_rail());
    assert!(!st.icon_only_tabs());
    assert_eq!(st.full_bar_rect().h, 62.0 * st.density);
    st = phone(Look::Modern);
    st.big.on = true;
    assert!(!st.icon_only_tabs());
    assert!(st.script_targets().iter().all(|t| !MainTab::ALL.iter().any(|tab| tab.label() == t.text)));
    st.big.on = false;
    st.lib_selection = Some([1].into_iter().collect());
    assert!(!st.icon_only_tabs());
    assert_eq!(st.full_bar_rect().h, 62.0 * st.density);
}
