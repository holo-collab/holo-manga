//! Classic is a style on Modern's layout: at every size (a phone, the folded-out phone, a computer
//! window under 900 dp and the wide ones) and on every page, its rectangles are Modern's. Only the
//! drawing differs (square, flat, Classic's colours), which the picture tests in the ui crate look at.

use super::desk_room_tests::room;
use super::desktop_glass_tests::title_page;
use super::more_two_col_tests::app;
use super::*;

/// The window sizes every check runs at (dp wide): a phone, a small phone, the folded-out phone,
/// a computer window just under the panel's 900 dp, and two wide ones.
const SIZES: [f32; 6] = [390.0, 360.0, 691.0, 880.0, 1280.0, 1920.0];

/// A room as a window of `w` dp: a computer's from 800 dp up, a touch screen below.
pub(crate) fn fit(st: &mut AppState, w: f32) {
    if w < 800.0 {
        st.desktop = false;
        st.density = 3.0;
        st.width = w * 3.0;
        st.height = (if w < 500.0 { 844.0 } else { 829.0 }) * 3.0;
        st.top_ins = 72.0;
        st.bot_ins = 48.0;
        st.set_window_width(w * 3.0);
    }
    st.fit_frame();
}

/// Every rectangle and count a page's layout is made of, as text: the frame (panel, column,
/// header), the cover grid, the cards and rows of the list pages, the title page's parts.
fn layout(st: &AppState) -> String {
    let mut out = String::new();
    use std::fmt::Write;
    let _ = write!(
        out,
        "frame {:?} | col {:?} | top {:?} | header {:?} {:?} | panel {:?} rows {:?} | back {:?} | gap {:?}",
        (st.side_frame(), st.frame_shift(), st.col_inset(), st.pane_left()),
        (st.width, st.content_left(), st.content_width()),
        (st.top_ins, st.header_bottom(), st.page_top()), // (the foot differs: Classic's bar is flat and attached, Modern's floats)
        st.header_rects(),
        st.header_span(),
        st.sidebar_rect(),
        (0..5).map(|i| st.side_row(i)).collect::<Vec<_>>(),
        st.back_rect(),
        st.desk_right_gap(),
    );
    let _ = write!(out, " | grid {:?} {:?}", st.grid_cols(), st.grid_metrics(false));
    let _ = write!(out, " | cards {:?}", (0..14).map(|i| st.grid_card_rect(i, st.library_grid_top(), false)).collect::<Vec<_>>());
    let _ = write!(out, " | continue {:?} {:?}", st.continue_card(), st.continue_reserve());
    let _ = write!(out, " | strip {:?}", st.category_strip());
    let _ = write!(
        out,
        " | columns {:?}",
        (st.updates_columns(), st.source_columns(), st.ext_columns(), st.more_columns(), st.deep_columns(), st.history_columns(), st.title_cols())
    );
    let _ = write!(out, " | updates {:?}", st.updates_cells(0.0));
    let _ = write!(out, " | history {:?}", st.history_cells());
    let _ = write!(out, " | sources {:?}", st.source_cells());
    let _ = write!(out, " | more list {:?}", st.more_list_rows());
    // (Appearance's Theme, Frosted glass and Reduce motion rows are Modern's only: Classic hides them.)
    let _ = write!(out, " | looks {:?}", st.look_card_rects());
    let _ = write!(out, " | title {:?} {:?}", st.title_two_pane(), st.desk_title());
    out
}

fn pair(w: f32, screen: Screen) -> (AppState, AppState) {
    let (_db, mut m) = room(w.max(800.0), Look::Modern, screen.clone());
    let (_db, mut c) = room(w.max(800.0), Look::Classic, screen);
    fit(&mut m, w);
    fit(&mut c, w);
    (m, c)
}

/// Both texts, cut at the first difference, so a failure says where.
fn same(tag: &str, a: &str, b: &str) {
    if a != b {
        let at = a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        let from = at.saturating_sub(120);
        panic!("{tag}: Modern and Classic differ at byte {at}:\n  Modern : ...{}\n  Classic: ...{}", &a[from..(at + 160).min(a.len())], &b[from..(at + 160).min(b.len())]);
    }
}

#[test]
fn classic_has_the_same_layout_as_modern_on_every_page_at_every_size() {
    let screens = [
        Screen::Main(MainTab::Library),
        Screen::Main(MainTab::Updates),
        Screen::Main(MainTab::History),
        Screen::Main(MainTab::Browse),
        Screen::Main(MainTab::More),
        Screen::Settings,
        Screen::SettingsSub(SettingsSection::Appearance),
        Screen::SettingsSub(SettingsSection::Library),
        Screen::SettingsSub(SettingsSection::Reader),
        Screen::SettingsSub(SettingsSection::Player),
        Screen::SettingsSub(SettingsSection::Browse),
        Screen::SettingsSub(SettingsSection::DataStorage),
        Screen::SettingsSub(SettingsSection::Translation),
        Screen::Downloads,
        Screen::Addons,
        Screen::Categories,
        Screen::Translations,
        Screen::PrivateLibrary,
        Screen::GlobalSearch,
        Screen::SourceBrowse,
        Screen::Extensions,
        Screen::Languages,
        Screen::UpdateErrors,
    ];
    for w in SIZES {
        for s in &screens {
            let (m, c) = pair(w, s.clone());
            assert!(c.classic_flat() && c.modern() && !c.modern_look(), "{s:?} at {w}: Classic takes Modern\'s layout");
            if *s == Screen::SettingsSub(SettingsSection::Appearance) {
                // Classic's Appearance hides the rows that only change Modern: the frame, header and look cards
                // are the same, the rows below the cards start higher.
                assert_eq!((m.header_rects(), m.look_card_rects(), m.content_left(), m.content_width()), (c.header_rects(), c.look_card_rects(), c.content_left(), c.content_width()), "Appearance at {w}");
                continue;
            }
            same(&format!("{s:?} at {w}"), &layout(&m), &layout(&c));
        }
    }
}

#[test]
fn classic_has_the_same_title_page_as_modern() {
    for w in SIZES {
        let (_db, mut m) = title_page(w.max(800.0), 900.0);
        let (_db, mut c) = title_page(w.max(800.0), 900.0);
        c.settings.look = Look::Classic;
        fit(&mut c, w);
        fit(&mut m, w);
        assert!(c.title_flow_on(), "{w}: the shared title page");
        assert_eq!(c.desk_title(), m.desk_title());
        same(&format!("title at {w}"), &layout(&m), &layout(&c));
        same(&format!("title flow at {w}"), &format!("{:?}", m.title_flow()), &format!("{:?}", c.title_flow()));
        same(&format!("title skeleton at {w}"), &format!("{:?}", m.title_skeleton()), &format!("{:?}", c.title_skeleton()));
        let rows = |s: &AppState| (0..8).map(|i| s.title_row_rect(i)).collect::<Vec<_>>();
        assert_eq!(rows(&m), rows(&c), "{w}: the chapter rows are in the same places");
        assert_eq!(m.title_cols(), c.title_cols(), "{w}: the same chapter columns");
    }
}

#[test]
fn classic_has_the_same_more_page_and_right_column_pages_as_modern() {
    use ui_settings_wide::WIDE_SECTIONS;
    for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
        for look_pair in [()] {
            let _ = look_pair;
            let open = |look: Look, row: Option<MoreRow>, sec: SettingsSection| {
                let (db, mut st) = app(w, h, 1.0, look, true);
                st.switch_main_tab(MainTab::More, &db);
                st.fit_frame();
                st.private_unlocked = true;
                match row {
                    Some(r) => {
                        let rc = st.more_list_rows().into_iter().find(|x| x.item == MoreItem::Page(r)).unwrap().rect;
                        let (x, y) = (rc.x + rc.w * 0.5 + st.frame_shift(), rc.y + rc.h * 0.5);
                        st.on_touch(0, x, y, 1000, &db);
                        st.on_touch(2, x, y, 1040, &db);
                    }
                    None => {
                        let rc = st.more_list_rows().into_iter().find(|x| x.item == MoreItem::Section(sec)).unwrap().rect;
                        let (x, y) = (rc.x + rc.w * 0.5 + st.frame_shift(), rc.y + rc.h * 0.5);
                        st.on_touch(0, x, y, 1000, &db);
                        st.on_touch(2, x, y, 1040, &db);
                    }
                }
                st.fit_frame();
                st
            };
            for r in [MoreRow::PrivateLibrary, MoreRow::Categories, MoreRow::SwitchSources, MoreRow::Downloads, MoreRow::Addons, MoreRow::Translations] {
                let (m, c) = (open(Look::Modern, Some(r), SettingsSection::Appearance), open(Look::Classic, Some(r), SettingsSection::Appearance));
                assert!(c.more_two_col(), "{r:?} at {w}: the page is in the right column");
                assert_eq!(m.screen, c.screen, "{r:?} at {w}");
                same(&format!("{r:?} at {w}"), &layout(&m), &layout(&c));
            }
            for sec in WIDE_SECTIONS {
                let (m, c) = (open(Look::Modern, None, sec), open(Look::Classic, None, sec));
                assert!(c.more_two_col(), "{sec:?} at {w}");
                assert_eq!(m.screen, c.screen, "{sec:?} at {w}");
                if sec != SettingsSection::Appearance {
                    same(&format!("{sec:?} at {w}"), &layout(&m), &layout(&c));
                }
                // Classic's Appearance hides Theme, Frosted glass and Reduce motion, so its rows sit higher: the
                // rows are compared from the first one on.
                let rows = |s: &AppState| {
                    let all: Vec<Rect> = (0..s.settings_rows(sec).len()).map(|i| s.settings_row_rect(sec, i)).collect();
                    let y0 = all.first().map_or(0.0, |r| r.y);
                    all.into_iter().map(|mut r| { r.y -= y0; r }).collect::<Vec<_>>()
                };
                assert_eq!(rows(&m), rows(&c), "{sec:?} at {w}: every row of the section is in the same place");
            }
        }
    }
}

#[test]
fn a_click_lands_on_the_same_thing_in_both_looks() {
    // The side panel's rows, the header's buttons and a cover do the same in Classic.
    let (db, _) = (MangaDb::open_in_memory().unwrap(), ());
    for w in SIZES {
        for i in 0..5 {
            let mut screens = Vec::new();
            for look in [Look::Modern, Look::Classic] {
                let (_d, mut st) = room(w, look, Screen::Main(MainTab::Updates));
                let r = st.side_row(i);
                let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
                st.on_touch(0, x, y, 1000, &db);
                st.on_touch(2, x, y, 1040, &db);
                st.fit_frame();
                screens.push((st.screen.clone(), st.home_tab()));
            }
            assert_eq!(screens[0], screens[1], "{w}: side row {i}");
        }
    }
}


/// Puts a state into a window of `w` x `h` dp at density `d`.
fn resize(st: &mut AppState, w: f32, h: f32, d: f32) {
    st.density = d;
    st.height = h * d;
    st.width = w * d;
    st.set_window_width(w * d);
    st.fit_frame();
}

/// The window sizes of the reader and the player (w, h, d, desktop): a phone upright and sideways, the
/// folded-out phone, a narrow computer window and a wide one.
const MEDIA_SIZES: [(f32, f32, f32, bool); 7] = [(390.0, 844.0, 3.0, false), (844.0, 390.0, 3.0, false), (691.0, 829.0, 1.5625, false), (829.0, 691.0, 1.5625, false), (880.0, 800.0, 1.0, true), (1280.0, 800.0, 1.0, true), (1920.0, 1080.0, 1.0, true)];

#[test]
fn classic_takes_modern_layout_at_every_size_and_on_every_page() {
    // The one switch: Classic is a style. Whatever the size and the page, Modern's layout is in use.
    for (w, h, d, desk) in MEDIA_SIZES {
        for screen in [Screen::Main(MainTab::Library), Screen::Reader, Screen::Player, Screen::Setup(SetupPage::Welcome), Screen::Settings] {
            let (_db, mut st) = room(w.max(800.0), Look::Classic, screen.clone());
            st.desktop = desk;
            resize(&mut st, w, h, d);
            assert!(st.classic_flat() && st.modern() && !st.modern_look(), "{w}x{h} {screen:?}");
        }
    }
}

/// Every rectangle of the reader's bars and settings list and of the player's bars and panel.
fn media_layout(st: &AppState) -> String {
    let mut out = String::new();
    use std::fmt::Write;
    let _ = write!(
        out,
        "reader {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        (st.reader_top_bar(), st.reader_bottom_bar()),
        (st.reader_top_back(), st.reader_top_capsule()),
        st.reader_top_buttons(false),
        st.reader_top_buttons(true),
        (st.reader_chapter_button(true), st.reader_chapter_button(false)),
        (st.reader_bar(), st.reader_count_x()),
        st.reader_settings_button(),
        st.reader_sheet_rect(),
        st.reader_hud_at(st.width * 0.5, st.height * 0.5),
        st.media_bar_span(),
    );
    let _ = write!(
        out,
        " | player {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        (st.player_top_bar(), st.player_bottom_bar()),
        (st.player_top_back(), st.player_top_capsule(), st.player_back_rect()),
        (st.player_subs_rect(), st.player_settings_rect(), st.player_fullscreen_rect()),
        (st.player_play_rect(), st.player_skip_rect(-1), st.player_skip_rect(1)),
        (st.player_seekbar_rect(), st.player_time_xs(), st.player_time_w()),
        st.player_drawer_rect(),
        st.player_lock_rect(),
        st.player_skip_intro_rect(),
        st.player_title_room(),
        (st.player_quality_rect(), st.player_speed_rect(), st.player_look_rect()),
    );
    out
}

#[test]
fn classic_has_modern_reader_and_player_rectangles_at_every_size() {
    use super::media_bars_tests::{player, reader};
    for (w, h, d, _) in MEDIA_SIZES {
        for look_reader in [true, false] {
            let build = |look: Look| {
                let (_db, mut st) = if look_reader { reader(look, ReaderMode::Ltr) } else { player(look) };
                resize(&mut st, w, h, d);
                st.top_ins = 24.0 * d;
                st.bot_ins = 16.0 * d;
                st
            };
            let (m, c) = (build(Look::Modern), build(Look::Classic));
            same(&format!("{} {w}x{h}", if look_reader { "reader" } else { "player" }), &media_layout(&m), &media_layout(&c));
            // The touch map is the same too: a grid of touches lands on the same part of the bars.
            if look_reader {
                for i in 0..20 {
                    for j in 0..20 {
                        let (x, y) = (m.width * (i as f32 + 0.5) / 20.0, m.height * (j as f32 + 0.5) / 20.0);
                        assert_eq!(m.reader_hud_at(x, y), c.reader_hud_at(x, y), "reader {w}x{h} at {x},{y}");
                    }
                }
            }
        }
    }
}

#[test]
fn classic_has_modern_pop_ups_messages_and_setup_pages_at_every_size() {
    for w in SIZES {
        let make = |look: Look| {
            let (_db, mut st) = room(w.max(800.0), look, Screen::Main(MainTab::Library));
            fit(&mut st, w);
            st
        };
        // The Library's filter sheet.
        let (mut m, mut c) = (make(Look::Modern), make(Look::Classic));
        for s in [&mut m, &mut c] {
            s.lib_sheet_open = true;
            s.advance_motion_ms(1000.0);
        }
        assert_eq!(format!("{:?}", m.lib_panel().map(|p| (p.rows.iter().map(|r| (r.x, r.w, r.h)).collect::<Vec<_>>(), p.tabs.taps.iter().map(|r| (r.x, r.w, r.h)).collect::<Vec<_>>()))), format!("{:?}", c.lib_panel().map(|p| (p.rows.iter().map(|r| (r.x, r.w, r.h)).collect::<Vec<_>>(), p.tabs.taps.iter().map(|r| (r.x, r.w, r.h)).collect::<Vec<_>>()))), "filter sheet at {w}");
        assert_eq!(m.pop_view().map(|v| (v.rect.x, v.rect.w)), c.pop_view().map(|v| (v.rect.x, v.rect.w)), "pop-up at {w}");
        // A message with a button, and the migrate question.
        let (mut m, mut c) = (make(Look::Modern), make(Look::Classic));
        for s in [&mut m, &mut c] {
            s.toast_with("Removed", ToastAction::UndoHistory);
        }
        // (A message stands above the bar and a sheet's foot covers it: Classic's bar is flat and lower, so only the widths agree.)
        let across = |s: &AppState| (s.toast_action_rects().map(|(a, b)| (a.w, a.h, b.w, b.h)), s.toast_is_pill());
        assert_eq!(across(&m), across(&c), "message at {w}");
        let (mp, cp) = (m.migrate_panel(), c.migrate_panel());
        assert_eq!((mp.x, mp.w, mp.h), (cp.x, cp.w, cp.h), "migrate panel at {w}");
        // Every page of the first-start guide.
        for page in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done, SetupPage::Restored] {
            let (mut m, mut c) = (make(Look::Modern), make(Look::Classic));
            for s in [&mut m, &mut c] {
                s.settings.setup_done = false;
                s.screen = Screen::Setup(page);
            }
            let (lm, lc) = (m.setup_layout(), c.setup_layout());
            assert_eq!(format!("{lm:?}"), format!("{lc:?}"), "setup {page:?} at {w}");
        }
    }
}

#[test]
fn classic_ext_row_buttons_match_modern_at_phone_and_desktop() {
    for w in [390.0, 1280.0] {
        let (m, c) = pair(w, Screen::Extensions);
        for installed in [false, true] {
            assert_eq!(
                m.ext_row_buttons(0.0, m.content_width(), 100.0, installed),
                c.ext_row_buttons(0.0, c.content_width(), 100.0, installed),
                "ext_row_buttons at {w} installed={installed}"
            );
        }
    }
}
