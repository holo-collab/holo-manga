//! Tests for the whole-branch review's findings: each one reproduces a fault found by reading
//! the finished mode, then pins the fix.

use super::big_samples::{big_sample, big_setup, BigKind};
use super::*;

/// Lets the eased scroll come to rest.
fn settle(st: &mut AppState) {
    st.step_scroll_by(0.016);
    for _ in 0..400 {
        if !st.big_moving() {
            return;
        }
        st.step_scroll_by(0.016);
    }
}

fn press(st: &mut AppState, db: &MangaDb, b: PadButton) {
    st.big_press(b, 0, db);
    settle(st);
}

/// The lit target exists and is on screen (inside the room the page scrolls in).
fn assert_lit_visible(st: &mut AppState, what: &str) {
    settle(st);
    let room = st.big_scroll_room();
    let t = st.big_focus_target();
    let Some(t) = t else { panic!("{what}: nothing is lit (targets {})", st.big_targets().len()) };
    let a = st.big_content_rect();
    let _ = room;
    let inside = t.rect.y + t.rect.h > a.y && t.rect.y < a.y + a.h && t.rect.x + t.rect.w > a.x && t.rect.x < a.x + a.w;
    assert!(inside, "{what}: the lit target is off screen (rect {:?}, content {:?}, scroll {})", t.rect, a, st.big.scroll);
}

fn site_items(st: &mut AppState, n: usize) {
    let sid = st.sources[0].id;
    st.browse_items = (0..n).map(|i| MangaItem { source_id: sid, url: format!("/x{i}"), title: format!("T{i}"), ..Default::default() }).collect();
}

#[test]
fn a_title_opened_from_a_scrolled_grid_starts_at_its_top() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    for _ in 0..3 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    assert!(st.big.scroll > 0.0);
    let item = st.visible_library().iter().min_by_key(|m| db.list_chapters(m.id).unwrap().len()).cloned().unwrap();
    st.open_manga_detail(item, &db);
    settle(&mut st);
    assert_eq!(st.big.scroll, 0.0, "the title page starts at its top");
    assert!(!st.bs_title_layout().rows.is_empty() || st.title_rows().is_empty(), "the chapter rows show");
    assert_lit_visible(&mut st, "title from a scrolled grid");
}

#[test]
fn back_from_a_sites_covers_to_browse_shows_a_lit_target() {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    site_items(&mut st, 60);
    for _ in 0..12 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    assert!(st.big.scroll > 500.0);
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_page(), Some(BigPage::Browse));
    assert_lit_visible(&mut st, "Browse after the site");
}

#[test]
fn a_new_feed_on_a_site_starts_at_the_top() {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    site_items(&mut st, 60);
    for _ in 0..12 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    st.set_browse_feed(BrowseFeed::Latest, String::new());
    site_items(&mut st, 60);
    settle(&mut st);
    assert_eq!(st.big.scroll, 0.0);
    assert_lit_visible(&mut st, "site after a feed switch");
}

/// Grid (scrolled) -> title -> back; Browse -> site covers -> B; feed switch; back to Updates.
#[test]
fn walking_every_page_always_leaves_a_lit_target_on_screen() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    for _ in 0..3 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    assert_lit_visible(&mut st, "scrolled grid");
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_page(), Some(BigPage::Title));
    assert_lit_visible(&mut st, "title");
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_page(), Some(BigPage::Grid));
    assert_lit_visible(&mut st, "grid again");
    // To Browse (two tabs right of Anime: Manga, Anime, Updates, Browse).
    for _ in 0..3 {
        press(&mut st, &db, PadButton::RB);
    }
    assert_eq!(st.big_page(), Some(BigPage::Browse), "tab walk");
    assert_lit_visible(&mut st, "browse");
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_page(), Some(BigPage::Site));
    site_items(&mut st, 60);
    st.browse_loading = false;
    for _ in 0..12 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    assert_lit_visible(&mut st, "site covers");
    st.set_browse_feed(BrowseFeed::Popular, String::new());
    settle(&mut st);
    assert_eq!(st.big.scroll, 0.0, "a loading list starts at the top");
    site_items(&mut st, 60);
    assert_lit_visible(&mut st, "site after feed switch (loaded)");
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_page(), Some(BigPage::Browse));
    assert_lit_visible(&mut st, "browse after the site");
    press(&mut st, &db, PadButton::LB);
    press(&mut st, &db, PadButton::RB);
    assert_eq!(st.big_page(), Some(BigPage::Browse));
    press(&mut st, &db, PadButton::LB);
    assert_eq!(st.big_page(), Some(BigPage::Updates));
    assert_lit_visible(&mut st, "updates");
}

// I1: closing a layer puts the highlight back where it was.

fn lit(st: &mut AppState) -> Target {
    st.big_focus_target().unwrap()
}

#[test]
fn closing_options_puts_the_highlight_back_on_the_cover_that_opened_it() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    for _ in 0..3 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    press(&mut st, &db, PadButton::Pad(Dir::Right));
    let before = lit(&mut st);
    press(&mut st, &db, PadButton::Y);
    assert_eq!(st.big_layer(), Some(BigLayer::Options));
    let _ = lit(&mut st);
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_layer(), None);
    let after = lit(&mut st);
    assert_eq!(after.id, before.id, "the same cover is lit");
    assert_lit_visible(&mut st, "after options");
}

#[test]
fn closing_the_side_menu_puts_the_highlight_back() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    for _ in 0..3 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    press(&mut st, &db, PadButton::Pad(Dir::Right));
    let before = lit(&mut st);
    press(&mut st, &db, PadButton::Menu);
    assert_eq!(st.big_layer(), Some(BigLayer::Menu));
    let _ = lit(&mut st);
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_layer(), None);
    assert_eq!(lit(&mut st).id, before.id);
    assert_lit_visible(&mut st, "after the menu");
}

#[test]
fn closing_a_chapters_options_keeps_the_chapter_lit() {
    let (db, mut st) = big_sample(BigKind::Title, big_setup(1280.0, 800.0)).unwrap();
    press(&mut st, &db, PadButton::Pad(Dir::Right));
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    let before = lit(&mut st);
    assert_ne!(before.id, 0);
    press(&mut st, &db, PadButton::Y);
    assert_eq!(st.big_layer(), Some(BigLayer::Options));
    let _ = lit(&mut st);
    press(&mut st, &db, PadButton::B);
    assert_eq!(lit(&mut st).id, before.id, "the chapter is still lit");
}

// I2

#[test]
fn no_big_screen_on_the_command_line_stops_a_first_pad_press_turning_it_on() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1280.0;
    st.height = 800.0;
    st.big_start_choice(Some(false), false, true, &db);
    st.big_input(PadEvent::Down(PadButton::A), 0, &db);
    assert!(!st.big_on());
    assert!(!db.load_settings().big_screen, "nothing was saved");
}

// Minor 2

#[test]
fn turning_the_mode_on_closes_the_normal_search_and_clears_its_words() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    st.set_big_screen(false, true, &db);
    st.screen = Screen::Main(MainTab::Library);
    st.open_inline_search("moon".into(), "Search library...");
    st.library_query = "moon".into();
    assert!(st.search_active);
    st.set_big_screen(true, true, &db);
    assert!(!st.search_active, "the normal search box is closed");
    assert!(st.library_query.is_empty(), "the grid is not filtered by the old words");
}

// I3

#[test]
fn with_every_title_filtered_out_the_grid_still_offers_the_filters() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    st.library_query = "no title is called this".into();
    assert!(st.visible_library_shared().is_empty() && !st.lib_titles().is_empty());
    assert_eq!(st.big_targets().len(), 1, "one button");
    assert_lit_visible(&mut st, "filtered grid");
    assert_eq!(st.big_hints()[0], (PadButton::A, "Sort and filter"));
    assert!(st.big_press(PadButton::A, 0, &db));
    assert!(st.lib_sheet_open, "A opens Sort and filter");
    st.lib_sheet_open = false;
    assert!(st.big_press(PadButton::Y, 0, &db));
    assert!(st.lib_sheet_open, "Y opens it too");
}

// I4

#[test]
fn a_slower_site_answering_does_not_move_the_search_highlight_to_another_title() {
    let (db, mut st) = big_sample(BigKind::SearchResults, big_setup(1280.0, 800.0)).unwrap();
    // The first site is still searching; the second has answered.
    let first = st.global_results[0].clone();
    st.global_results[0].items.clear();
    st.global_results[0].loading = true;
    // Move onto the second site's first cover.
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    let lit_before = st.big_focus_target().unwrap();
    let title_before = st.big_search_layout(st.big.scroll).items.iter().zip(st.big_search_layout(st.big.scroll).ids.iter()).find(|(_, id)| **id == lit_before.id).map(|(m, _)| m.url.clone());
    assert!(title_before.is_some(), "a result cover is lit");
    // The first site answers: its covers come in above.
    st.global_results[0] = first;
    st.global_results[0].loading = false;
    let _ = st.big_focus_target();
    st.big_press(PadButton::A, 0, &db);
    let opened = st.detail_manga.as_ref().map(|m| m.url.clone());
    assert_eq!(opened, title_before, "A opens the title that was lit");
}

// I5

#[test]
fn a_new_day_heading_does_not_move_the_updates_highlight_to_another_row() {
    use super::big_updates::seed_updates;
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1280.0;
    st.height = 800.0;
    st.tz_offset_ms = 0;
    st.clock_ms = 10 * 24 * 3_600_000;
    st.big.on = true;
    st.screen = Screen::Main(MainTab::Updates);
    // Nothing today: yesterday and older.
    seed_updates(&db, st.clock_ms as i64, &[
        (0, "Old one", &[("Chapter 1", 30, false)]),
        (0, "Old two", &[("Chapter 2", 31, false)]),
        (0, "Old three", &[("Chapter 3", 32, false)]),
    ]);
    st.bs_updates_reload(&db);
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    let lit = st.big_focus_target().unwrap();
    let lit_manga = st.big.updates.rows.iter().find(|r| st.bs_updates_layout().rows.iter().any(|(i, id, _)| *id == lit.id && st.big.updates.rows[*i].manga_id == r.manga_id)).unwrap().manga_id;
    // First check of the day: a new chapter arrives and a "Today" group appears on top.
    seed_updates(&db, st.clock_ms as i64, &[(0, "New one", &[("Chapter 9", 1, false)])]);
    st.bs_updates_reload(&db);
    let at = st.big_focus_target().unwrap();
    let now_manga = st.bs_updates_layout().rows.iter().find(|(_, id, _)| *id == at.id).map(|(i, _, _)| st.big.updates.rows[*i].manga_id);
    assert_eq!(now_manga, Some(lit_manga), "the same row is lit after the list is rebuilt");
}

// C2 (the pictures are in the ui crate's `a_normal_panel_over_a_big_page_is_drawn_and_lit`)

#[test]
fn the_torrentio_notice_over_a_site_has_its_button_lit_and_a_closes_it() {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    st.torrentio_notice = true;
    st.fit_frame();
    let t = st.big_targets();
    assert_eq!(t.len(), 1, "the notice's one button: {t:?}");
    assert_eq!(t[0].rect, st.torrentio_notice_rects().unwrap().1);
    let _ = st.big_focus_target();
    assert!(st.big_press(PadButton::A, 0, &db));
    assert!(!st.torrentio_notice, "A on the button closes the notice");
    assert_eq!(st.big_page(), Some(BigPage::Site));
}

#[test]
fn the_sort_and_filter_panel_over_the_grid_is_walkable_and_closes_with_b() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    st.lib_sheet_open = true;
    st.fit_frame();
    assert!(st.big_targets().len() > 2);
    let a = st.big_focus_target().unwrap();
    assert!(st.big_press(PadButton::Pad(Dir::Down), 0, &db));
    let b = st.big_focus_target().unwrap();
    assert_ne!(a.id, b.id, "the highlight moves inside the panel");
    st.big_press(PadButton::B, 0, &db);
    assert!(!st.lib_sheet_open);
    assert_eq!(st.big_page(), Some(BigPage::Grid));
}

#[test]
fn the_version_list_opened_over_updates_is_the_big_versions_list_and_gives_back_the_row() {
    let (db, mut st) = big_sample(BigKind::VersionsList, big_setup(1280.0, 800.0)).unwrap();
    st.screen = Screen::Main(MainTab::Updates);
    st.back_stack.clear();
    st.fit_frame();
    assert_eq!(st.big_page(), Some(BigPage::Updates));
    assert!(st.pick_open());
    assert_eq!(st.big_layer(), Some(BigLayer::Versions), "the big list the title page uses, not the normal panel");
    assert!(!st.big_kept_panel_over_page());
    let view = st.bs_versions_view().expect("the big list is laid out");
    assert!(st.big_targets().len() > 1 && st.big_targets().len() <= view.rows.len(), "its rows are the targets");
    let a = st.big_focus_target().unwrap();
    st.big_press(PadButton::Pad(Dir::Down), 0, &db);
    assert_ne!(st.big_focus_target().unwrap().id, a.id);
    assert_eq!(st.big_hints().last().map(|h| h.1), Some("Close"), "B closes it, as on the title page");
    st.big_press(PadButton::B, 0, &db);
    assert!(!st.pick_open(), "B closes the list");
    assert_eq!(st.big_layer(), None);
    assert_eq!(st.big_page(), Some(BigPage::Updates));
}

// Minor 3

#[test]
fn b_walks_back_through_menu_pages_and_the_menu_reopens_over_the_home() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    // Menu -> Settings.
    st.big.menu = Some(MenuEntry::Settings);
    st.menu_run(MenuEntry::Settings, &db);
    assert_eq!(st.screen, Screen::Settings);
    // Menu -> Downloads from there.
    st.menu_run(MenuEntry::Downloads, &db);
    assert_eq!(st.screen, Screen::Downloads);
    st.big_press(PadButton::B, 0, &db);
    assert_eq!(st.screen, Screen::Settings, "B goes back to the page the menu was opened over");
    assert!(st.big.menu.is_none());
    st.big_press(PadButton::B, 0, &db);
    assert_eq!(st.big_page(), Some(BigPage::Grid), "back at the home");
    assert_eq!(st.big.menu, Some(MenuEntry::Settings), "the menu reopens over the home");
}

// Minor 9

#[test]
fn x_on_updates_says_which_side_it_checks() {
    let (db, mut st) = big_sample(BigKind::Updates, big_setup(1280.0, 800.0)).unwrap();
    st.sources = vec![SourceInfo { id: 5, name: "Sample manga".into(), lang: "en".into(), ..Default::default() }];
    st.load_from_db(&db);
    st.bs_updates_reload(&db);
    st.big_press(PadButton::X, 0, &db);
    let msg = st.active_toast().unwrap_or("").to_string();
    assert!(msg.contains("manga") && msg.contains("Anime tab"), "the toast names the side and where the other one is checked: {msg}");
}

// Minor 10

#[test]
fn a_site_cover_not_in_the_library_has_no_mark_or_download_rows() {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    site_items(&mut st, 6);
    st.browse_loading = false;
    let _ = st.big_focus_target().unwrap();
    st.big_press(PadButton::Y, 0, &db);
    let rows: Vec<String> = st.big.options.as_ref().expect("options open").rows.iter().map(|r| r.0.clone()).collect();
    assert!(!rows.iter().any(|r| r.starts_with("Mark all") || r.starts_with("Download")), "{rows:?}");
    assert!(rows.iter().any(|r| r == "Add to library"), "{rows:?}");
}

// I7 and I6 (core half)

fn kept_state_for(page: super::big_kept_samples::KeptPage, browse_extensions: bool) -> (MangaDb, AppState) {
    use super::big_kept_samples::{kept_sample, kept_setup};
    let (db, mut st) = kept_sample(page, kept_setup(1280.0, 800.0));
    if browse_extensions {
        st.back_stack.clear();
        st.screen = Screen::Main(MainTab::Browse);
        st.browse_subtab = BrowseSubTab::Extensions;
        st.fit_frame();
    }
    (db, st)
}

fn kept_search_box_opens(page: super::big_kept_samples::KeptPage, by_key: bool) -> Option<AppState> {
    let ext = page == super::big_kept_samples::KeptPage::Extensions;
    let n = kept_state_for(page, ext).1.big_targets().len();
    for i in 0..n {
        let (db, mut st) = kept_state_for(page, ext);
        let t = st.big_targets()[i];
        st.big_focus_on(t);
        st.take_cmds();
        st.big.from_key = by_key;
        st.big_input(PadEvent::Down(PadButton::A), 0, &db);
        st.big_input(PadEvent::Up(PadButton::A), 10, &db);
        st.big.from_key = false;
        if st.search_active {
            return Some(st);
        }
    }
    None
}

#[test]
fn a_search_box_opened_by_the_pad_on_a_kept_page_gets_the_on_screen_keyboard() {
    use super::big_kept_samples::KeptPage;
    for page in [KeptPage::Languages, KeptPage::TranslateModels, KeptPage::Extensions] {
        let st = kept_search_box_opens(page, false).unwrap_or_else(|| panic!("{page:?}: no control opens the search box"));
        assert_eq!(st.big_layer(), Some(BigLayer::Keyboard), "{page:?}");
    }
}

#[test]
fn a_search_box_opened_by_enter_on_a_kept_page_takes_the_real_keyboard() {
    use super::big_kept_samples::KeptPage;
    let st = kept_search_box_opens(KeptPage::Languages, true).expect("the box opens");
    assert_eq!(st.big_layer(), None, "no on-screen keyboard");
}

#[test]
fn enter_on_the_big_search_box_shows_the_real_keyboards_field_not_the_on_screen_one() {
    let (db, mut st) = big_sample(BigKind::Search, big_setup(1280.0, 800.0)).unwrap();
    st.big_close_keyboard();
    st.take_cmds();
    st.big.focus = None;
    let _ = st.big_focus_target();
    st.big.from_key = true;
    st.big_press(PadButton::A, 0, &db);
    st.big.from_key = false;
    assert_eq!(st.big_layer(), None);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, focus: true, .. })), "the box takes the typing");
    // The pad's A still opens the on-screen keyboard.
    st.big_press(PadButton::A, 0, &db);
    assert_eq!(st.big_layer(), Some(BigLayer::Keyboard));
}

// Minor 6

#[test]
fn only_pages_with_a_top_bar_ask_for_the_clock_and_status() {
    use super::big_kept_samples::{kept_sample, kept_setup, KeptPage};
    for kind in [BigKind::GridManga, BigKind::Updates, BigKind::Browse, BigKind::Site, BigKind::Title] {
        let (_db, st) = big_sample(kind, big_setup(1280.0, 800.0)).unwrap();
        assert!(st.big_top_bar_shown(), "{kind:?}");
    }
    let (_db, st) = big_sample(BigKind::Search, big_setup(1280.0, 800.0)).unwrap();
    assert!(!st.big_top_bar_shown(), "Search has no top bar");
    let (_db, st) = kept_sample(KeptPage::Settings, kept_setup(1280.0, 800.0));
    assert!(!st.big_top_bar_shown(), "a kept page has none");
    let off = AppState::new(1.0);
    assert!(!off.big_top_bar_shown(), "the mode off");
}
