//! On a computer, in the Modern look, More and Settings are one page of two columns: a list on
//! the left, the chosen section on the right. Classic, a narrow window, the Fold and a phone
//! keep what they had.

use super::ui_settings_wide::WIDE_SECTIONS;
use super::*;

pub(crate) fn app(win_dp: f32, height_dp: f32, d: f32, look: Look, desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(d);
    st.desktop = desktop;
    st.width = win_dp * d;
    st.height = height_dp * d;
    st.set_window_width(win_dp * d);
    st.top_ins = if desktop { 0.0 } else { 24.0 * d };
    st.bot_ins = if desktop { 0.0 } else { 16.0 * d };
    st.clock_ms = 1_796_328_000_000;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    st.set_window_width(win_dp * d);
    st.fit_frame();
    (db, st)
}

/// A computer window in Modern with the More tab opened the way a click on it opens it.
fn more(win_dp: f32, height_dp: f32, d: f32) -> (MangaDb, AppState) {
    let (db, mut st) = app(win_dp, height_dp, d, Look::Modern, true);
    st.tracking.usable = vec![2, 1];
    st.switch_main_tab(MainTab::More, &db);
    st.fit_frame();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    // (x, y) are page positions; the host sends window positions.
    let wx = x + st.frame_shift();
    st.on_touch(0, wx, y, 1000, db);
    st.on_touch(2, wx, y, 1040, db);
    st.fit_frame();
}

fn centre(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

/// The window turns a wheel into a press, moves and a release at the pointer (window positions).
fn wheel(st: &mut AppState, db: &MangaDb, x: f32, y: f32, dy: f32) {
    st.on_touch(0, x, y, 1000, db);
    for i in 1..=5 {
        st.on_touch(1, x, y + dy * i as f32 / 5.0, 1000 + 10 * i as u64, db);
    }
    st.on_touch(2, x, y + dy, 1080, db);
}

fn row_of(st: &AppState, item: MoreItem) -> Rect {
    st.more_list_rows().iter().find(|r| r.item == item).unwrap_or_else(|| panic!("no list row for {item:?}")).rect
}

const SIZES: [(f32, f32, f32); 3] = [(1280.0, 800.0, 1.0), (2000.0, 1300.0, 1.0), (1280.0, 800.0, 1.5)];

#[test]
fn the_more_tab_is_the_two_column_page_on_a_modern_computer() {
    for (w, h, d) in SIZES {
        let (_db, st) = more(w, h, d);
        let tag = format!("{w}x{h} at {d}");
        assert!(st.more_two_layout(), "{tag}");
        assert!(st.more_two_col(), "{tag}");
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "{tag}: Appearance the first time");
        assert_eq!(st.back_stack.len(), 1, "{tag}: the tab itself is under it");
        assert_eq!(st.back_stack[0].0, Screen::Main(MainTab::More));
        assert_eq!(st.home_tab(), MainTab::More, "{tag}: the side panel keeps More lit");
        let (side, pane) = (st.side_frame(), MORE_PANE_W_DP * d);
        assert!(side > 0.0);
        assert_eq!(st.pane_left(), pane, "{tag}");
        assert_eq!(st.frame_shift(), side + pane, "{tag}: the right column starts where the list ends");
    }
}

#[test]
fn the_list_has_the_switches_the_pages_and_the_sections_in_order() {
    for (w, h, d) in SIZES {
        let (_db, st) = more(w, h, d);
        let rows = st.more_list_rows();
        let items: Vec<MoreItem> = rows.iter().map(|r| r.item).collect();
        use MoreItem::*;
        use MoreRow::*;
        let mut want = vec![Switch(DownloadedOnly), Switch(Incognito), Page(PrivateLibrary), Page(Statistics), Page(Categories), Page(SwitchSources), Page(Downloads), Page(Addons), Page(Translations)];
        want.extend(WIDE_SECTIONS.iter().map(|s| Section(*s)));
        assert_eq!(items, want, "{w}x{h}: switches, pages including Switch sources, then settings sections");
        assert_eq!(WIDE_SECTIONS.len(), 9);
        let (side, pane, hb) = (st.side_frame(), MORE_PANE_W_DP * d, st.header_bottom());
        assert!(rows[0].rect.y >= hb, "the list starts under the header");
        for (i, r) in rows.iter().enumerate() {
            let rc = r.rect;
            // In window positions the rows are inside the strip beside the side panel.
            let wx = rc.x + st.frame_shift();
            assert!(wx >= side + 8.0 * d && wx + rc.w <= side + pane - 4.0 * d, "{w}x{h} row {i}: {rc:?} is inside the list's strip");
            assert!(rc.h >= 44.0 * d - 0.01, "row {i} is tall enough to click");
            if i > 0 {
                let above = rows[i - 1].rect;
                assert!(rc.y >= above.y + above.h - 0.01, "row {i} does not overlap the one above");
                assert!(r.group >= rows[i - 1].group);
            }
        }
        assert_eq!(rows.iter().filter(|r| r.group == 0).count(), 2);
        assert_eq!(rows.iter().filter(|r| r.group == 1).count(), 7);
        assert_eq!(rows.iter().filter(|r| r.group == 2).count(), 9);
        if h >= 1300.0 {
            let last = rows.last().unwrap().rect;
            assert!(last.y + last.h <= st.height, "all sixteen fit a tall window");
            assert_eq!(st.settings_list_max_scroll(), 0.0);
        }
    }
}

#[test]
fn a_click_on_a_section_shows_it_on_the_right_and_marks_it() {
    for (w, h, d) in SIZES {
        let (db, mut st) = more(w, h, d);
        let depth = st.back_stack.len();
        for sec in WIDE_SECTIONS {
            // A short window scrolls the list: bring the row into view first.
            let r = row_of(&st, MoreItem::Section(sec));
            if r.y + r.h > st.page_bottom() {
                st.settings_list_scroll = st.settings_list_max_scroll();
            }
            let (x, y) = centre(row_of(&st, MoreItem::Section(sec)));
            tap(&mut st, &db, x, y);
            assert_eq!(st.screen, Screen::SettingsSub(sec), "{w}x{h}: a click on {sec:?}");
            assert_eq!(st.settings_pane, sec, "it is the one marked");
            assert_eq!(st.back_stack.len(), depth, "no page is pushed");
            assert_eq!(st.scroll_y, 0.0);
            assert!(st.more_two_col());
        }
    }
}

#[test]
fn the_switches_toggle_from_the_list() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    assert!(!st.settings.downloaded_only && !st.settings.incognito_mode);
    let (x, y) = centre(row_of(&st, MoreItem::Switch(MoreRow::DownloadedOnly)));
    tap(&mut st, &db, x, y);
    assert!(st.settings.downloaded_only, "Downloaded only is on");
    tap(&mut st, &db, x, y);
    assert!(!st.settings.downloaded_only, "and off again");
    let (x, y) = centre(row_of(&st, MoreItem::Switch(MoreRow::Incognito)));
    tap(&mut st, &db, x, y);
    assert!(st.settings.incognito_mode, "Incognito mode is on");
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "a switch leaves the page where it is");
    assert_eq!(st.back_stack.len(), 1);
}

const PAGES: [(MoreRow, Screen); 5] = [(MoreRow::Categories, Screen::Categories), (MoreRow::SwitchSources, Screen::MigrateList), (MoreRow::Downloads, Screen::Downloads), (MoreRow::Addons, Screen::Addons), (MoreRow::Translations, Screen::Translations)];

fn unlock(st: &mut AppState) {
    st.private_unlocked = true;
}

#[test]
fn a_page_row_opens_its_page_in_the_right_column_with_the_list_kept_and_the_row_marked() {
    for (w, h, d) in [(1280.0, 800.0, 1.0), (1280.0, 560.0, 1.0), (1920.0, 1080.0, 1.0)] {
        let mut all: Vec<(MoreRow, Screen)> = PAGES.to_vec();
        all.push((MoreRow::PrivateLibrary, Screen::PrivateLibrary));
        for (row, want) in all {
            let (db, mut st) = more(w, h, d);
            unlock(&mut st);
            let (x, y) = centre(row_of(&st, MoreItem::Section(SettingsSection::Player)));
            tap(&mut st, &db, x, y);
            st.settings_list_scroll = 30.0f32.min(st.settings_list_max_scroll());
            let scroll = st.settings_list_scroll;
            let (x, y) = centre(row_of(&st, MoreItem::Page(row)));
            tap(&mut st, &db, x, y);
            assert_eq!(st.screen, want, "{row:?} opens its own page");
            assert!(st.more_two_col(), "{row:?}: the list stays beside it");
            assert_eq!(st.back_stack.len(), 1, "{row:?}: nothing is pushed, the tab is all that is under it");
            assert_eq!(st.more_chosen(), MoreItem::Page(row), "{row:?} is the chosen row");
            assert_eq!(st.home_tab(), MainTab::More);
            assert_eq!(st.pane_left(), MORE_PANE_W_DP * d);
            assert_eq!(st.frame_shift(), st.side_frame() + st.pane_left());
            assert_eq!(st.settings_list_scroll, scroll, "{row:?}: the list is where it was");
            assert!(st.more_list_spots().len() == st.more_list_rows().len() - 1, "the chosen row is not lit by the pointer");
            // The header is a column's: its name over it, no Back.
            assert_eq!(st.back_rect(), None, "{row:?}: no Back in the column");
            assert_eq!(st.header_spec().unwrap().0, glass_parts::HeaderKind::Tab);
            // Another row replaces it in place; a section takes the column back.
            let (x, y) = centre(row_of(&st, MoreItem::Section(SettingsSection::Reader)));
            tap(&mut st, &db, x, y);
            assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader), "{row:?}: a section replaces it");
            assert_eq!(st.more_chosen(), MoreItem::Section(SettingsSection::Reader));
            assert_eq!(st.back_stack.len(), 1);
        }
    }
}

#[test]
fn a_page_row_from_another_page_row_replaces_it_and_back_leaves_like_a_section() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    for (row, want) in PAGES {
        let (x, y) = centre(row_of(&st, MoreItem::Page(row)));
        tap(&mut st, &db, x, y);
        assert_eq!(st.screen, want);
        assert_eq!(st.back_stack.len(), 1, "{row:?}");
    }
    // Back, as on a section, leaves the page for the Library.
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(!st.more_two_col());
    // The More tab again: the last section, as before.
    st.switch_main_tab(MainTab::More, &db);
    st.fit_frame();
    assert!(st.more_two_col());
}

#[test]
fn a_locked_private_library_asks_first_and_then_shows_in_the_right_column() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    let (x, y) = centre(row_of(&st, MoreItem::Page(MoreRow::PrivateLibrary)));
    tap(&mut st, &db, x, y);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "locked: it asks, the page stays");
    unlock(&mut st);
    st.execute_pending_private_action(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::PrivateLibrary);
    assert!(st.more_two_col());
    assert_eq!(st.back_stack.len(), 1);
    assert_eq!(st.more_chosen(), MoreItem::Page(MoreRow::PrivateLibrary));
    // Locking it takes the page away as before.
    st.lock_private_library(&db);
    st.fit_frame();
    assert_ne!(st.screen, Screen::PrivateLibrary);
}

#[test]
fn what_opens_from_a_page_in_the_column_is_a_whole_page_and_back_returns_to_the_column() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    let (x, y) = centre(row_of(&st, MoreItem::Page(MoreRow::Translations)));
    tap(&mut st, &db, x, y);
    st.push_screen(Screen::TranslationLog);
    st.fit_frame();
    assert_eq!(st.screen, Screen::TranslationLog);
    assert!(!st.more_two_col(), "a page opened from the column is the whole page");
    assert_eq!(st.back_stack.len(), 2);
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Translations);
    assert!(st.more_two_col(), "and Back returns to it in the column");
    // A title from the library list likewise.
    let (x, y) = centre(row_of(&st, MoreItem::Page(MoreRow::Downloads)));
    tap(&mut st, &db, x, y);
    st.push_screen(Screen::MangaDetail);
    st.fit_frame();
    assert!(!st.more_two_col());
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Downloads);
    assert!(st.more_two_col());
}

#[test]
fn a_page_opened_from_elsewhere_stays_the_whole_page() {
    // Downloads opened from the Library tab (not from the list): no list beside it.
    let (db, mut st) = app(1280.0, 800.0, 1.0, Look::Modern, true);
    st.open_downloads();
    st.fit_frame();
    assert_eq!(st.screen, Screen::Downloads);
    assert!(!st.more_two_col());
    assert_eq!(st.pane_left(), 0.0);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn the_pages_stay_whole_pages_on_a_narrow_window_and_in_classic() {
    for (w, look) in [(800.0, Look::Modern), (800.0, Look::Classic), (983.0, Look::Modern), (983.0, Look::Classic)] {
        let (db, mut st) = app(w, 800.0, 1.0, look, true);
        st.switch_main_tab(MainTab::More, &db);
        st.fit_frame();
        for (row, want) in PAGES {
            st.switch_main_tab(MainTab::More, &db);
            st.more_row_act(row, &db);
            st.fit_frame();
            assert_eq!(st.screen, want, "{w} {look:?} {row:?}");
            assert!(!st.more_two_col(), "{w} {look:?}");
            assert_eq!(st.pane_left(), 0.0);
            assert_eq!(st.back_stack.last().map(|b| b.0.clone()), Some(Screen::Main(MainTab::More)), "Back goes to the More page");
            assert!(st.back_rect().is_some(), "{w} {look:?}: Back button kept");
        }
    }
}

#[test]
fn the_private_library_row_asks_to_unlock_where_it_asked_before() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    let (x, y) = centre(row_of(&st, MoreItem::Page(MoreRow::PrivateLibrary)));
    // The narrow More page's own row, on a narrow window.
    let (_d, mut narrow) = app(800.0, 800.0, 1.0, Look::Modern, true);
    narrow.switch_main_tab(MainTab::More, &db);
    narrow.fit_frame();
    let (nx, ny) = {
        let (top, h) = narrow.more_row_y(MoreRow::PrivateLibrary);
        (narrow.content_left() + narrow.content_width() * 0.5, top + h * 0.5)
    };
    narrow.on_touch(0, nx, ny, 1000, &db);
    narrow.on_touch(2, nx, ny, 1040, &db);
    tap(&mut st, &db, x, y);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "asking to unlock leaves the page where it is");
    assert!(!st.cmds.is_empty() || narrow.cmds.is_empty(), "the request is made");
    assert_eq!(format!("{:?}", st.cmds), format!("{:?}", narrow.cmds), "same request as the narrow row's");
}

#[test]
fn the_right_column_is_capped_and_sits_beside_the_list() {
    let (_db, st) = more(2000.0, 1300.0, 1.0);
    let d = st.density;
    assert_eq!(st.width, (720.0 + 32.0) * d, "720 dp of cards and the 16 dp margins");
    assert_eq!(st.frame_shift(), st.side_frame() + MORE_PANE_W_DP * d, "it starts at the list's edge, not in the middle of the window");
    let (_db, st) = more(1280.0, 800.0, 1.0);
    let room = st.window_w() - st.side_frame() - st.desk_right_gap() - st.pane_left();
    assert!((st.width - room).abs() < 0.01, "a window with less room gives the column all of it: {} vs {room}", st.width);
    assert!(st.width < (720.0 + 32.0) * st.density);
    // The page uses all of the window's height and the room right of the column is the page's.
    assert!(st.width + st.frame_shift() <= st.window_w());
}

#[test]
fn each_column_scrolls_alone_under_the_pointer() {
    let (db, mut st) = more(1280.0, 480.0, 1.0);
    assert!(st.settings_list_max_scroll() > 0.0, "fifteen rows do not fit 480 dp");
    st.max_scroll = 100_000.0;
    let (px, hb) = (st.frame_shift(), st.header_bottom());
    // The wheel over the list scrolls the list only.
    let lx = st.frame_shift() - 150.0;
    wheel(&mut st, &db, lx, hb + 200.0, -120.0);
    assert!(st.settings_list_scroll > 0.0, "the list moved ({})", st.settings_list_scroll);
    assert_eq!(st.scroll_y, 0.0, "the section did not");
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "a wheel is not a click");
    let list_at = st.settings_list_scroll;
    // Over the section it scrolls the section only.
    wheel(&mut st, &db, px + 200.0, hb + 200.0, -120.0);
    assert!(st.scroll_y > 0.0, "the section moved");
    assert_eq!(st.settings_list_scroll, list_at, "the list did not");
    assert!(st.settings_list_scroll <= st.settings_list_max_scroll() + 0.01);
}

#[test]
fn opening_settings_or_a_section_from_elsewhere_lands_on_this_page() {
    let (db, mut st) = app(1280.0, 800.0, 1.0, Look::Modern, true);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    st.push_screen(Screen::SettingsSub(SettingsSection::Player));
    st.fit_frame();
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Player), "the section is chosen");
    assert!(st.more_two_col());
    assert_eq!(st.settings_pane, SettingsSection::Player);
    assert_eq!(st.home_tab(), MainTab::More, "More is lit");
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "Back goes to where it was opened from");
    // Settings itself: the section last looked at.
    st.push_screen(Screen::Settings);
    st.fit_frame();
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Player));
    // A message's Settings button, while another section shows, switches in place.
    st.screen = Screen::SettingsSub(SettingsSection::Reader);
    st.fit_frame();
    let depth = st.back_stack.len();
    st.push_screen(Screen::SettingsSub(SettingsSection::Translation));
    st.fit_frame();
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Translation));
    assert_eq!(st.back_stack.len(), depth, "no extra page to go back through");
    // The first-start guide's end puts Settings on the screen directly.
    st.screen = Screen::Setup(SetupPage::Welcome);
    st.settings.setup_done = true;
    st.setup_handle_back(&db);
    st.fit_frame();
    assert!(matches!(st.screen, Screen::SettingsSub(_)), "{:?}", st.screen);
    assert!(st.more_two_col());
}

#[test]
fn a_messages_settings_button_opens_translation_in_the_right_column() {
    let (db, mut st) = app(1280.0, 800.0, 1.0, Look::Modern, true);
    st.toast_with("Translating needs a setup first", ToastAction::TranslateSettings);
    st.set_message_words_w(st.message_words_key_now(), 200.0, 50.0);
    let (_pill, action) = st.toast_action_rects().expect("the message has a button");
    // The message's rectangles are page positions; the window sends its own.
    let (x, y) = centre(action);
    let x = x + st.frame_shift();
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1040, &db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Translation));
    assert!(st.more_two_col());
}

#[test]
fn back_on_the_page_itself_leaves_it_for_the_library_and_never_sticks() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(!st.more_two_col());
}

#[test]
fn the_page_has_no_back_button_and_its_list_header_says_more() {
    let (_db, st) = more(1280.0, 800.0, 1.0);
    assert_eq!(st.back_rect(), None, "a tab's page");
    let (kind, _) = st.header_spec().unwrap();
    assert_eq!(kind, glass_parts::HeaderKind::Tab);
    let h = st.settings_list_header();
    assert!(h.lead.is_none(), "no Back above the list");
    assert!(h.title_x < 0.0, "the list's name is left of the section's page");
    assert_eq!(st.more_list_title(), "More");
}

#[test]
fn the_ai_service_form_shows_beside_the_list_with_a_way_back_to_translation() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    let (x, y) = centre(row_of(&st, MoreItem::Section(SettingsSection::Translation)));
    tap(&mut st, &db, x, y);
    st.push_screen(Screen::SettingsSub(SettingsSection::AiService));
    st.fit_frame();
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::AiService));
    assert!(st.more_two_col(), "the list stays");
    assert_eq!(st.pane_left(), MORE_PANE_W_DP * st.density);
    assert_eq!(st.settings_pane, SettingsSection::Translation, "Translation stays marked");
    let back = st.back_rect().expect("a Back button on the form");
    assert!(back.x >= 0.0, "it is in the right column: {back:?}");
    let (x, y) = centre(back);
    tap(&mut st, &db, x, y);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Translation), "back to Translation");
    assert!(st.more_two_col());
    // A click on another section while the form shows leaves it for that section.
    st.push_screen(Screen::SettingsSub(SettingsSection::AiService));
    st.fit_frame();
    let depth = st.back_stack.len();
    let (x, y) = centre(row_of(&st, MoreItem::Section(SettingsSection::Reader)));
    tap(&mut st, &db, x, y);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader));
    assert_eq!(st.back_stack.len(), depth - 1, "the form's own step is gone");
}

#[test]
fn crossing_900_dp_either_way_lands_somewhere_sensible() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    let (x, y) = centre(row_of(&st, MoreItem::Section(SettingsSection::Reader)));
    tap(&mut st, &db, x, y);
    st.settings_list_scroll = 5.0;
    st.set_window_width(800.0);
    st.height = 700.0;
    st.fit_frame();
    assert!(!st.more_two_col() && !st.more_two_layout(), "800 dp is the narrow window");
    assert_eq!(st.pane_left(), 0.0);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader), "the section is kept");
    assert!(st.width > 100.0 && st.max_scroll >= 0.0);
    assert_eq!(st.settings_list_max_scroll(), 0.0);
    st.set_window_width(1280.0);
    st.height = 800.0;
    st.fit_frame();
    assert!(st.more_two_col());
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader), "wide again, the same section");
    assert!(st.settings_list_scroll <= st.settings_list_max_scroll() + 0.01, "the list's scroll is kept inside its range");
    // The narrow More page, made wide, becomes the two columns.
    st.switch_main_tab(MainTab::Browse, &db);
    st.set_window_width(800.0);
    st.fit_frame();
    st.switch_main_tab(MainTab::More, &db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::More), "narrow: the More page as today");
    st.set_window_width(1280.0);
    st.fit_frame();
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader));
    assert!(st.more_two_col());
}

#[test]
fn a_page_that_was_open_when_the_window_narrowed_goes_back_to_the_more_page() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    st.set_window_width(800.0);
    st.fit_frame();
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::More), "the narrow More page");
}

#[test]
fn classic_a_narrow_window_the_fold_and_a_phone_keep_their_pages() {
    // Classic on a computer, wide: the same two-column More page as Modern.
    let (db, mut m) = app(1280.0, 800.0, 1.0, Look::Modern, true);
    m.switch_main_tab(MainTab::More, &db);
    m.fit_frame();
    let (db, mut st) = app(1280.0, 800.0, 1.0, Look::Classic, true);
    st.switch_main_tab(MainTab::More, &db);
    st.fit_frame();
    assert!(st.more_two_layout() && st.more_two_col());
    assert_eq!((st.pane_left(), st.width, st.frame_shift()), (m.pane_left(), m.width, m.frame_shift()));
    assert_eq!(st.more_list_rows().len(), m.more_list_rows().len());
    // Classic in a narrow window keeps its list of sections.
    let (db, mut st) = app(800.0, 800.0, 1.0, Look::Classic, true);
    st.switch_main_tab(MainTab::More, &db);
    st.fit_frame();
    assert!(!st.more_two_layout() && !st.more_two_col());
    assert_eq!(st.screen, Screen::Main(MainTab::More));
    assert_eq!(st.pane_left(), 0.0);
    assert!(st.more_list_rows().is_empty());
    st.push_screen(Screen::Settings);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Settings);
    assert!(!st.settings_wide(), "the narrow window keeps its list of sections");
    // Modern on a computer of 800 dp: the page of sections and the sections.
    let (db, mut st) = app(800.0, 800.0, 1.0, Look::Modern, true);
    st.switch_main_tab(MainTab::More, &db);
    st.fit_frame();
    assert!(!st.more_two_col());
    assert_eq!(st.screen, Screen::Main(MainTab::More));
    st.push_screen(Screen::Settings);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Settings);
    assert!(!st.settings_wide());
    st.push_screen(Screen::SettingsSub(SettingsSection::Reader));
    st.fit_frame();
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader));
    assert_eq!(st.pane_left(), 0.0);
    // The Fold (1080 x 1296 px at 1.5625) and a 390 dp phone: not a computer, nothing new.
    for (w_px, h_px, d, desk) in [(1080.0, 1296.0, 1.5625, false), (390.0 * 2.75, 800.0 * 2.75, 2.75, false)] {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(d);
        st.desktop = desk;
        st.width = w_px;
        st.height = h_px;
        st.set_window_width(w_px);
        st.top_ins = 24.0 * d;
        st.bot_ins = 16.0 * d;
        st.load_from_db(&db);
        st.settings.look = Look::Modern;
        st.settings.setup_done = true;
        st.settings.new_look_note_seen = true;
        st.screen = Screen::Main(MainTab::More);
        st.fit_frame();
        assert!(!st.more_two_layout() && !st.more_two_col(), "{w_px}px");
        assert_eq!(st.screen, Screen::Main(MainTab::More));
        assert!(st.more_list_rows().is_empty());
        assert_eq!(st.settings_list_max_scroll(), 0.0);
        st.push_screen(Screen::Settings);
        st.fit_frame();
        assert!(!st.more_two_col());
        assert_eq!(st.pane_left(), if st.settings_two_pane() { SETTINGS_PANE_W_DP * d } else { 0.0 }, "the Fold keeps its own list");
    }
}

#[test]
fn the_looks_theme_and_switches_of_appearance_are_in_the_right_column_and_work() {
    for (w, h, d) in SIZES {
        let (db, mut st) = more(w, h, d);
        let page = |st: &AppState, r: Rect| r.x >= 0.0 && r.x + r.w <= st.width + 0.01;
        let [classic, modern] = st.look_card_rects();
        assert!(page(&st, classic) && page(&st, modern), "{w}x{h}: both look tiles are in the column");
        for r in st.theme_option_rects() {
            assert!(page(&st, r));
        }
        assert!(page(&st, st.frosted_row_rect()) && page(&st, st.reduce_row_rect()));
        // Frosted glass flips.
        let before = st.settings.frosted_glass;
        let (x, y) = centre(st.frosted_row_rect());
        tap(&mut st, &db, x, y);
        assert_ne!(st.settings.frosted_glass, before, "Frosted glass");
        // Reduce motion flips.
        let before = st.reduced_motion();
        let (x, y) = centre(st.reduce_row_rect());
        tap(&mut st, &db, x, y);
        assert_ne!(st.reduced_motion(), before, "Reduce motion");
        // Light then back to Dark.
        let opts = st.theme_option_rects();
        let (x, y) = centre(opts[1]);
        tap(&mut st, &db, x, y);
        assert_eq!(st.settings.theme_mode, ThemeMode::Light);
        let (x, y) = centre(st.theme_option_rects()[0]);
        tap(&mut st, &db, x, y);
        assert_eq!(st.settings.theme_mode, ThemeMode::Dark);
        assert!(st.more_two_col(), "the page stays");
    }
}

#[test]
fn choosing_classic_from_the_look_tile_keeps_the_two_columns() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    let before = (st.pane_left(), st.width, st.frame_shift(), st.more_list_rows().len());
    let (x, y) = centre(st.look_card_rects()[0]);
    tap(&mut st, &db, x, y);
    assert_eq!(st.settings.look, Look::Classic);
    st.fit_frame();
    assert!(st.more_two_col(), "Classic has the two columns too");
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "the Appearance section stays in the right column");
    assert_eq!(before, (st.pane_left(), st.width, st.frame_shift(), st.more_list_rows().len()), "nothing moves");
    // And back to Modern from there: the same two columns.
    st.set_look(Look::Modern, &db);
    st.fit_frame();
    assert!(st.more_two_col());
    assert_eq!(before, (st.pane_left(), st.width, st.frame_shift(), st.more_list_rows().len()));
}

#[test]
fn every_row_of_every_section_is_in_the_right_column_and_does_what_it_does_on_the_phone() {
    let fp = |st: &AppState| format!("{:?} | {:?}", st.settings, st.cmds);
    for sec in WIDE_SECTIONS {
        let (db, probe) = more(1280.0, 800.0, 1.0);
        let n = probe.settings_rows(sec).len();
        assert!(n > 0, "{sec:?} has rows");
        for idx in 0..n {
            // The narrow window's own page for the section.
            let (_d, mut narrow) = app(480.0, 800.0, 1.0, Look::Modern, true);
            narrow.tracking.usable = vec![2, 1];
            narrow.screen = Screen::SettingsSub(sec);
            narrow.fit_frame();
            narrow.settings_row_tap(sec, idx, &db);
            // The right column: a click on the row where it is.
            let (_d2, mut st) = more(1280.0, 800.0, 1.0);
            let (x, y) = centre(row_of(&st, MoreItem::Section(sec)));
            tap(&mut st, &db, x, y);
            assert_eq!(st.screen, Screen::SettingsSub(sec));
            let r = st.settings_row_rect(sec, idx);
            assert!(r.x >= 0.0 && r.x + r.w <= st.width + 0.01, "{sec:?} row {idx} is inside the column: {r:?}");
            assert!(r.h >= 44.0 - 0.01, "{sec:?} row {idx} is tall enough to click");
            if r.y + r.h > st.height {
                st.scroll_y = (r.y + r.h - st.height + 40.0).min(st.max_scroll.max(1000.0));
            }
            let r = st.settings_row_rect(sec, idx);
            let (x, y) = centre(r);
            tap(&mut st, &db, x, y);
            let (a, b) = (fp(&narrow), fp(&st));
            assert_eq!(a, b, "{sec:?} row {idx} ({}): the same thing happens", probe.settings_rows(sec)[idx].0);
            assert_eq!(narrow.screen == st.screen, true, "{sec:?} row {idx}: the same page opens");
        }
    }
}

#[test]
fn the_list_rows_light_under_the_mouse_and_the_chosen_one_does_not() {
    let (_db, st) = more(1280.0, 800.0, 1.0);
    let sh = st.frame_shift();
    let chosen = row_of(&st, MoreItem::Section(SettingsSection::Appearance));
    let other = row_of(&st, MoreItem::Section(SettingsSection::Library));
    let (ox, oy) = centre(other);
    let spot = st.hover_spot_at(ox + sh, oy).expect("a section row is a clickable spot");
    assert!((spot.rect.x - (other.x + sh)).abs() < 0.01 && (spot.rect.w - other.w).abs() < 0.01);
    assert!(st.hover_spot_at(chosen.x + sh + 5.0, centre(chosen).1).is_none(), "the chosen row is not lit");
    for item in [MoreItem::Switch(MoreRow::Incognito), MoreItem::Page(MoreRow::Downloads)] {
        let (x, y) = centre(row_of(&st, item));
        assert!(st.hover_spot_at(x + sh, y).is_some(), "{item:?}");
    }
    let (x, y) = centre(row_of(&st, MoreItem::Page(MoreRow::Downloads)));
    assert_eq!(st.hover_wash_corners(st.hover_spot_at(x + sh, y).unwrap().rect), (true, true), "list rows are separate pills");
    // Nothing is clickable in the list's empty strip under the last row on a tall window.
    let (_db, tall) = more(2000.0, 1300.0, 1.0);
    let last = tall.more_list_rows().last().unwrap().rect;
    assert!(tall.hover_spot_at(last.x + tall.frame_shift() + 5.0, last.y + last.h + 30.0).is_none());
}

#[test]
fn nvidia_rows_grey_out_in_the_right_column_and_a_click_opens_add_ons() {
    let (db, mut st) = more(1280.0, 800.0, 1.0);
    (st.rtx_video, st.rtx_frames, st.rtx_pages, st.rtx_hdr) = (true, true, true, true);
    st.rtx_files_needed = true;
    st.height = 4000.0;
    let (x, y) = centre(row_of(&st, MoreItem::Section(SettingsSection::Player)));
    tap(&mut st, &db, x, y);
    let hdr = st.player_hdr_row();
    assert!(st.settings_row_blocked(SettingsSection::Player, hdr).is_some(), "greyed");
    let (x, y) = centre(st.settings_row_rect(SettingsSection::Player, hdr));
    st.cmds.clear();
    tap(&mut st, &db, x, y);
    assert_eq!(st.screen, Screen::Addons, "a click opens Add-ons");
    assert!(!st.settings.player_rtx_hdr);
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Player), "and back is the same section");
}

#[test]
fn a_pick_list_opens_at_its_own_row_inside_the_window_and_a_choice_is_taken() {
    for (w, h, d) in SIZES {
        let (db, mut st) = more(w, h, d);
        let (x, y) = centre(row_of(&st, MoreItem::Section(SettingsSection::Library)));
        tap(&mut st, &db, x, y);
        // "Default sort" is the Library section's first value row.
        let idx = (0..st.settings_rows(SettingsSection::Library).len()).find(|&i| st.setting_choice_at(SettingsSection::Library, i) == Some(Choice::LibrarySort)).expect("a pick-list row");
        let row = st.settings_row_rect(SettingsSection::Library, idx);
        let (x, y) = centre(row);
        tap(&mut st, &db, x, y);
        assert!(st.choice_menu.is_some(), "{w}x{h}: the list opened");
        let rows = st.choice_rows();
        assert!(rows.len() >= 2);
        let sh = st.frame_shift();
        for (rc, _, _) in &rows {
            let (wx0, wx1) = (rc.x + sh, rc.x + sh + rc.w);
            assert!(wx0 >= st.side_frame() - 0.01 && wx1 <= st.window_w() + 0.01, "{w}x{h}: a choice is inside the window: {rc:?}");
            assert!(rc.y >= 0.0 && rc.y + rc.h <= st.height + 0.01);
        }
        // The list is at the row: it overlaps the row's own band, not the far side of the window.
        let first = rows[0].0;
        assert!(first.x + sh >= row.x + sh - row.w && first.x + first.w + sh <= row.x + sh + row.w * 2.0, "{w}x{h}: the list is beside its own row: {first:?} vs {row:?}");
        let before = st.settings.library_sort;
        let pick = rows.iter().position(|(_, _, on)| !on).unwrap_or(1);
        let (cx, cy) = centre(rows[pick].0);
        tap(&mut st, &db, cx, cy);
        assert!(st.choice_menu.is_none(), "the list closed");
        assert_ne!(st.settings.library_sort, before, "{w}x{h}: the choice was taken");
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Library));
    }
}

#[test]
fn between_900_and_984_dp_the_old_pages_stay_because_the_column_would_be_too_narrow() {
    for w in [900.0, 960.0, 983.0] {
        let (db, mut st) = app(w, 800.0, 1.0, Look::Modern, true);
        st.switch_main_tab(MainTab::More, &db);
        st.fit_frame();
        assert!(!st.more_two_col(), "{w} dp");
        assert_eq!(st.screen, Screen::Main(MainTab::More));
        st.push_screen(Screen::Settings);
        st.fit_frame();
        assert!(st.settings_wide(), "{w} dp keeps the one page of every section");
    }
    let (_db, st) = more(984.0, 800.0, 1.0);
    assert!(st.more_two_col(), "984 dp is the least");
    assert!(st.width >= 360.0, "the column is at least 360 dp: {}", st.width);
}
