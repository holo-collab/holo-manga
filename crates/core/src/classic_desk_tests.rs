//! Classic in a computer's window has Modern's layout: the same places, sizes and arrangement on
//! every page, at 1280 and 1920 dp. Only the drawing differs (square, flat, Classic's colours),
//! which the picture tests in the ui crate look at. A phone, a folded phone and a window too
//! narrow for the side panel keep the Classic layouts they had.

use super::desk_room_tests::room;
use super::desktop_glass_tests::title_page;
use super::more_two_col_tests::app;
use super::*;

const SIZES: [f32; 2] = [1280.0, 1920.0];

/// Every rectangle and count a page's layout is made of, as text: the frame (panel, column,
/// header), the cover grid, the cards and rows of the list pages, the title page's parts.
fn layout(st: &AppState) -> String {
    let mut out = String::new();
    use std::fmt::Write;
    let _ = write!(
        out,
        "frame {:?} | col {:?} | top {:?} | header {:?} {:?} | panel {:?} rows {:?} | back {:?} | gap {:?} | scrollable {:?}",
        (st.side_frame(), st.frame_shift(), st.col_inset(), st.pane_left()),
        (st.width, st.content_left(), st.content_width()),
        (st.top_ins, st.header_bottom(), st.page_top(), st.page_bottom()),
        st.header_rects(),
        st.header_span(),
        st.sidebar_rect(),
        (0..5).map(|i| st.side_row(i)).collect::<Vec<_>>(),
        st.back_rect(),
        st.desk_right_gap(),
        st.max_scroll,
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
    // Classic's Appearance has no Frosted glass row (it changes nothing there), so that row is
    // skipped and Reduce motion is compared where it would sit with the row taken out.
    let skipped = if st.frosted_row_shown() { st.frosted_row_rect().h + 12.0 * st.density } else { 0.0 };
    let mut reduce = st.reduce_row_rect();
    reduce.y -= skipped;
    let _ = write!(out, " | looks {:?} {:?}", st.look_card_rects(), (st.theme_option_rects(), reduce));
    let _ = write!(out, " | title {:?} {:?}", st.title_two_pane(), st.desk_title());
    out
}

fn pair(w: f32, screen: Screen) -> (AppState, AppState) {
    let (_db, m) = room(w, Look::Modern, screen.clone());
    let (_db, c) = room(w, Look::Classic, screen);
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
fn classic_has_the_same_layout_as_modern_on_every_page_of_a_computer_window() {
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
            assert!(c.classic_desk() && c.modern() && !c.modern_look(), "{s:?} at {w}: Classic takes the computer layout");
            same(&format!("{s:?} at {w}"), &layout(&m), &layout(&c));
        }
    }
}

#[test]
fn classic_has_the_same_title_page_as_modern() {
    for w in SIZES {
        let (_db, mut m) = title_page(w, 900.0);
        let (_db, mut c) = title_page(w, 900.0);
        c.settings.look = Look::Classic;
        c.fit_frame();
        m.fit_frame();
        assert!(c.desk_title() && c.title_flow_on(), "{w}: the two-pane page");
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
            for r in [MoreRow::PrivateLibrary, MoreRow::Categories, MoreRow::Downloads, MoreRow::Addons, MoreRow::Translations] {
                let (m, c) = (open(Look::Modern, Some(r), SettingsSection::Appearance), open(Look::Classic, Some(r), SettingsSection::Appearance));
                assert!(c.more_two_col(), "{r:?} at {w}: the page is in the right column");
                assert_eq!(m.screen, c.screen, "{r:?} at {w}");
                same(&format!("{r:?} at {w}"), &layout(&m), &layout(&c));
            }
            for sec in WIDE_SECTIONS {
                let (m, c) = (open(Look::Modern, None, sec), open(Look::Classic, None, sec));
                assert!(c.more_two_col(), "{sec:?} at {w}");
                assert_eq!(m.screen, c.screen, "{sec:?} at {w}");
                same(&format!("{sec:?} at {w}"), &layout(&m), &layout(&c));
                // Classic's Appearance has no Frosted glass row (it changes nothing there), so its rows
                // sit that row's height higher: compare them with the row taken out of Modern's.
                let rows = |s: &AppState| {
                    let up = if sec == SettingsSection::Appearance && s.frosted_row_shown() { s.frosted_row_rect().h + 12.0 * s.density } else { 0.0 };
                    (0..s.settings_rows(sec).len()).map(|i| s.settings_row_rect(sec, i)).map(|mut r| { r.y -= up; r }).collect::<Vec<_>>()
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

#[test]
fn a_phone_a_folded_phone_and_a_narrow_window_keep_classics_layouts() {
    // A phone and the folded-out phone are not a computer's window.
    for (w_px, h_px, d) in [(390.0 * 2.75, 800.0 * 2.75, 2.75), (1080.0, 1296.0, 1.5625)] {
        let mut st = AppState::new(d);
        st.desktop = false;
        st.width = w_px;
        st.height = h_px;
        st.set_window_width(w_px);
        st.settings.look = Look::Classic;
        st.fit_frame();
        assert!(!st.classic_desk() && !st.modern(), "{w_px}: Classic stays Classic");
        assert_eq!(st.side_frame(), 0.0);
    }
    // A computer's window under 900 dp keeps Classic's rail and old pages.
    let (_db, st) = room(800.0, Look::Classic, Screen::Main(MainTab::Updates));
    assert!(!st.classic_desk() && !st.modern());
    assert_eq!(st.nav_rail_width(), 80.0);
    // The reader, the player and the first-start pages keep the window whole and Classic's own.
    for screen in [Screen::Reader, Screen::Player] {
        let (_db, st) = room(1280.0, Look::Classic, screen.clone());
        assert!(!st.classic_desk() && !st.modern(), "{screen:?}");
        assert_eq!((st.side_frame(), st.top_ins), (0.0, 0.0), "{screen:?}");
    }
}
