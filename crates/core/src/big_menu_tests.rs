//! Big-screen side menu and options lists: what they list, where the highlight stays, what
//! each row does, and how B comes back from a page the menu opened.

use super::big_menu::OptAct;
use super::big_samples::{big_sample, big_setup, BigKind};
use super::*;

const NOW: u64 = 5_000;
const SIZES: [(f32, f32); 2] = [(1280.0, 800.0), (1920.0, 1080.0)];

fn sample(kind: BigKind) -> (MangaDb, AppState) {
    big_sample(kind, big_setup(1280.0, 800.0)).unwrap_or_else(|| panic!("{kind:?} has no sample"))
}

fn press(st: &mut AppState, db: &MangaDb, b: PadButton) {
    st.big_press(b, NOW, db);
}

/// Moves the highlight down `n` rows and presses A.
fn choose(st: &mut AppState, db: &MangaDb, downs: usize) {
    st.big_focus_target();
    for _ in 0..downs {
        press(st, db, PadButton::Pad(Dir::Down));
    }
    press(st, db, PadButton::A);
}

fn labels(st: &AppState) -> Vec<String> {
    st.big.options.as_ref().map(|o| o.rows.iter().map(|r| r.0.clone()).collect()).unwrap_or_default()
}

#[test]
fn the_leave_row_names_the_key_the_computer_set_and_nothing_else_changes() {
    let (_db, mut st) = big_sample(BigKind::Menu, big_setup(1920.0, 1080.0)).unwrap();
    let rows = |st: &AppState| st.big_panel_layout().unwrap().rows.into_iter().map(|r| r.1).collect::<Vec<_>>();
    let plain = rows(&st);
    assert_eq!(plain[7], "Leave big-screen mode", "no key set, no key shown");
    st.big_leave_key = "Cmd+Esc";
    let keyed = rows(&st);
    assert_eq!(keyed[7], "Leave big-screen (Cmd+Esc)");
    for i in [0, 1, 2, 3, 4, 5, 6, 8] {
        assert_eq!(keyed[i], plain[i], "only the Leave row takes the key");
    }
}

#[test]
fn the_menu_lists_its_entries_in_order_and_keeps_the_highlight_inside() {
    for (w, h) in SIZES {
        let (db, mut st) = big_sample(BigKind::Menu, big_setup(w, h)).unwrap();
        assert_eq!(st.big_layer(), Some(BigLayer::Menu));
        let want = ["Search", "History", "Downloads", "Settings", "Add-ons", "Statistics", "Import (QR / Code)", "Leave big-screen mode", "Close Holo Manga"];
        let layout = st.big_panel_layout().expect("an open menu has a layout");
        assert_eq!(layout.rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), want, "{w}x{h}");
        assert_eq!(layout.head, "Menu");
        let panel = big_parts::menu_geom(w, h).panel;
        let ts = st.big_targets();
        assert_eq!(ts.len(), 9);
        for (t, (rect, _)) in ts.iter().zip(&layout.rows) {
            assert_eq!(t.rect, *rect, "{w}x{h}: a target lies on its row");
            assert!(t.rect.x >= panel.x && t.rect.x + t.rect.w <= panel.x + panel.w && t.rect.y + t.rect.h <= panel.y + panel.h, "{w}x{h}: {:?} outside the panel {panel:?}", t.rect);
        }
        let ys: Vec<f32> = layout.rows.iter().map(|r| r.0.y).collect();
        assert!(ys.windows(2).all(|p| p[1] > p[0]), "rows run down the panel in order");
        // It opens on the entry the state names; going down walks every entry to the end.
        assert_eq!(st.big_focus_target().unwrap().rect, layout.rows[0].0);
        for i in 1..9 {
            press(&mut st, &db, PadButton::Pad(Dir::Down));
            assert_eq!(st.big_focus_rect(), Some(layout.rows[i].0), "{w}x{h}: down {i}");
        }
        let before = st.big_focus_rect();
        press(&mut st, &db, PadButton::Pad(Dir::Down));
        assert_eq!(st.big_focus_rect(), before, "the last entry is a real edge");
        // Sideways keys, X, Y, tabs and jumps do nothing and the highlight stays in the panel.
        for b in [PadButton::Pad(Dir::Left), PadButton::Pad(Dir::Right), PadButton::X, PadButton::Y, PadButton::LB, PadButton::RB, PadButton::LT, PadButton::RT] {
            press(&mut st, &db, b);
            assert_eq!(st.big_layer(), Some(BigLayer::Menu), "{b:?} leaves the menu open");
            assert_eq!(st.big_focus_rect(), before);
        }
    }
}

#[test]
fn the_menu_opens_on_the_entry_it_names() {
    for (kind, entry, row) in [(BigKind::MenuAnime, MenuEntry::History, 1), (BigKind::MenuUpdates, MenuEntry::Downloads, 2), (BigKind::MenuBrowse, MenuEntry::Settings, 3), (BigKind::MenuNoAddon, MenuEntry::Addons, 4)] {
        let (_db, mut st) = sample(kind);
        assert_eq!(st.big.menu, Some(entry));
        let layout = st.big_panel_layout().unwrap();
        assert_eq!(st.big_focus_target().unwrap().rect, layout.rows[row].0, "{kind:?}");
    }
}

#[test]
fn the_menu_button_opens_it_and_b_or_menu_closes_it() {
    let (db, mut st) = sample(BigKind::Menu);
    st.big.menu = None;
    assert_eq!(st.big_layer(), None);
    press(&mut st, &db, PadButton::Menu);
    assert_eq!(st.big_layer(), Some(BigLayer::Menu));
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_layer(), None);
    press(&mut st, &db, PadButton::Menu);
    press(&mut st, &db, PadButton::Menu);
    assert_eq!(st.big_layer(), None, "Menu again closes it");
    press(&mut st, &db, PadButton::Menu);
    assert_eq!(st.big_hints(), vec![(PadButton::A, "Select"), (PadButton::B, "Close menu")]);
}

#[test]
fn a_menu_page_returns_to_the_open_menu_on_b() {
    // Settings: A on it opens Screen::Settings (a kept page); B goes home with the menu open on Settings.
    for (downs, entry) in [(1, MenuEntry::History), (2, MenuEntry::Downloads), (3, MenuEntry::Settings), (4, MenuEntry::Addons)] {
        let (db, mut st) = sample(BigKind::Menu);
        let home = st.screen.clone();
        let depth = st.back_stack.len();
        choose(&mut st, &db, downs);
        assert_eq!(st.big_layer(), None, "{entry:?}: the menu closes");
        assert_eq!(st.big_page(), Some(BigPage::Kept), "{entry:?}");
        assert_ne!(st.screen, home, "{entry:?}: a page opened");
        let expect = match entry {
            MenuEntry::History => Screen::Main(MainTab::History),
            MenuEntry::Downloads => Screen::Downloads,
            MenuEntry::Addons => Screen::Addons,
            _ => st.screen.clone(),
        };
        assert_eq!(st.screen, expect);
        assert_eq!(st.big.menu_origin.map(|o| o.1), Some(entry));
        assert!(st.big_back(&db));
        assert_eq!(st.screen, home, "{entry:?}: back at the home");
        assert_eq!(st.back_stack.len(), depth);
        assert_eq!(st.big.menu, Some(entry), "{entry:?}: the menu is open on the entry");
        assert_eq!(st.big_layer(), Some(BigLayer::Menu));
        assert_eq!(st.big.menu_origin, None);
        assert_eq!(st.big_focus_target().map(|t| t.rect), st.big_panel_layout().map(|l| l.rows[downs].0), "{entry:?}: the highlight is on the entry");
    }
}

#[test]
fn history_opened_from_the_menu_shows_the_current_kind() {
    let (db, mut st) = sample(BigKind::MenuAnime);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::Main(MainTab::History));
    assert_eq!(st.kind(), 1);
}

#[test]
fn a_page_opened_from_elsewhere_goes_back_to_where_it_was_opened() {
    let (db, mut st) = sample(BigKind::Options);
    press(&mut st, &db, PadButton::A); // Open
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.big.menu_origin, None);
    assert!(st.big_back(&db));
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(st.big.menu, None, "no menu is opened by going back from a title");
}

#[test]
fn search_from_the_menu_closes_it_and_opens_search() {
    let (db, mut st) = sample(BigKind::Menu);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_layer(), Some(BigLayer::Keyboard), "the menu is closed; the keyboard is open for typing");
    assert_eq!(st.screen, Screen::GlobalSearch);
}

#[test]
fn leave_turns_the_mode_off_and_close_quits() {
    let (db, mut st) = sample(BigKind::Menu);
    st.settings.big_screen = true;
    st.take_cmds();
    choose(&mut st, &db, 7);
    assert!(!st.big_on(), "Leave turns the mode off");
    assert!(!st.settings.big_screen);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::BigScreen { on: false })));
    let (db, mut st) = sample(BigKind::Menu);
    st.take_cmds();
    choose(&mut st, &db, 8);
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::ExitApp)), "Close asks the host to close the app");
    assert!(st.big_on(), "Close leaves the mode as it is");
    assert!(!cmds.iter().any(|c| matches!(c, AppCmd::BigScreen { .. })));
}

#[test]
fn nothing_in_the_menu_or_options_mentions_torrents() {
    for kind in [BigKind::Menu, BigKind::MenuNoAddon, BigKind::Options, BigKind::OptionsAnime, BigKind::OptionsAddon, BigKind::OptionsChapter, BigKind::OptionsSite, BigKind::OptionsDescription] {
        for ready in [true, false] {
            let (_db, mut st) = sample(kind);
            st.torrentio_ready = ready;
            let mut words: Vec<String> = labels(&st);
            if let Some(l) = st.big_panel_layout() {
                words.extend(l.rows.iter().map(|r| r.1.clone()));
                words.push(l.head.clone());
            }
            for w in words {
                let w = w.to_lowercase();
                assert!(!w.contains("torrent") && !w.contains("magnet") && !w.contains("tio"), "{kind:?}: {w}");
            }
        }
    }
    // The Add-ons entry is there with and without the add-on.
    for kind in [BigKind::Menu, BigKind::MenuNoAddon] {
        let (_db, st) = sample(kind);
        assert!(st.big_panel_layout().unwrap().rows.iter().any(|r| r.1 == "Add-ons"));
    }
}

#[test]
fn title_options_offer_sort_and_filter_on_the_grid_only() {
    let (_db, st) = sample(BigKind::Options);
    assert_eq!(st.big_page(), Some(BigPage::Grid));
    assert_eq!(labels(&st), ["Open", "Mark all read", "Download unread", "Remove from library", "Sort and filter"]);
    assert_eq!(st.big.options.as_ref().unwrap().rows.last().unwrap().1, OptAct::SortFilter);
    assert_eq!(st.big.options.as_ref().unwrap().title, "Title 0");
    let (_db, st) = sample(BigKind::OptionsAnime);
    assert_eq!(labels(&st), ["Open", "Mark all watched", "Download unwatched", "Remove from library", "Sort and filter"]);
    let (_db, st) = sample(BigKind::OptionsAddon);
    assert_eq!(st.big.options.as_ref().unwrap().title, "Placeholder film 0");
    // The same title's options from anywhere else end with the library row, not the panel.
    let (db, mut st) = sample(BigKind::Options);
    let item = st.visible_library()[0].clone();
    st.big.options = None;
    st.screen = Screen::Downloads;
    st.big_open_options(OptionsFor::Title(item));
    assert_eq!(labels(&st), ["Open", "Mark all read", "Download unread", "Remove from library"]);
    let _ = db;
}

#[test]
fn y_on_the_title_page_gives_the_covers_options_without_open_and_with_the_description() {
    let (db, mut st) = big_sample(BigKind::Title, big_setup(1280.0, 800.0)).unwrap();
    assert_eq!(st.big_page(), Some(BigPage::Title));
    // The highlight starts on the Continue button, not on a chapter.
    press(&mut st, &db, PadButton::Y);
    assert_eq!(st.big_layer(), Some(BigLayer::Options));
    assert_eq!(labels(&st), ["Mark all read", "Download unread", "Remove from library", "Description"]);
    // The description row opens the whole text.
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_layer(), Some(BigLayer::Options));
    assert!(st.big.options.as_ref().unwrap().text.is_some());
}

#[test]
fn y_on_a_sites_cover_gives_the_covers_options_and_a_row_for_the_site() {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    assert_eq!(st.big_page(), Some(BigPage::Site));
    press(&mut st, &db, PadButton::Y);
    assert_eq!(st.big_layer(), Some(BigLayer::Options));
    let l = labels(&st);
    assert_eq!(&l[..2], ["Open", "Add to library"], "a site cover has no row in the library yet: {l:?}");
    assert_eq!(l.last().map(String::as_str), Some("This site"));
    // The last row leads to the site's own list.
    for _ in 0..l.len() - 1 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    press(&mut st, &db, PadButton::A);
    assert!(labels(&st).contains(&"Popular".to_string()));
}

#[test]
fn title_options_act_on_the_title() {
    // Mark all read.
    let (db, mut st) = sample(BigKind::Options);
    let id = st.visible_library()[0].id;
    assert!(db.list_chapters(id).unwrap().iter().any(|c| !c.read));
    choose(&mut st, &db, 1);
    assert!(db.list_chapters(id).unwrap().iter().all(|c| c.read), "every chapter is read");
    assert_eq!(st.big_layer(), None, "A closes the list");
    // Download unread asks the host for the unread chapters.
    let (db, mut st) = sample(BigKind::Options);
    st.take_cmds();
    choose(&mut st, &db, 2);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::DownloadChapter { .. })), "chapters were queued");
    // Remove from library.
    let (db, mut st) = sample(BigKind::Options);
    let id = st.visible_library()[0].id;
    choose(&mut st, &db, 3);
    assert!(!db.get_manga_by_id(id).unwrap().unwrap().in_library);
    assert!(st.visible_library().iter().all(|m| m.id != id));
    // Open.
    let (db, mut st) = sample(BigKind::Options);
    choose(&mut st, &db, 0);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().map(|m| m.title.clone()), Some("Title 0".into()));
}

#[test]
fn sort_and_filter_opens_the_library_panel_as_a_kept_panel() {
    for (w, h) in SIZES {
        let (db, mut st) = big_sample(BigKind::Options, big_setup(w, h)).unwrap();
        choose(&mut st, &db, 4);
        assert_eq!(st.big_layer(), None, "the list is gone");
        assert!(st.lib_sheet_open);
        let (kind, shape) = st.modal_shape().expect("the library panel is open");
        assert_eq!(kind, ModalKind::LibraryPanel);
        let ts = st.big_targets();
        assert!(!ts.is_empty(), "{w}x{h}: the panel has controls");
        for t in &ts {
            let (cx, cy) = (t.rect.x + t.rect.w / 2.0, t.rect.y + t.rect.h / 2.0);
            assert!(shape.contains(cx, cy), "{w}x{h}: target {:?} lies outside the panel {shape:?}", t.rect);
        }
        assert!(st.big_focus_target().is_some());
        // B closes the panel once, saying it was used; the page is still the library.
        assert!(st.big_back(&db));
        assert!(!st.lib_sheet_open);
        assert_eq!(st.screen, Screen::Main(MainTab::Library));
    }
}

#[test]
fn chapter_options_mark_one_chapter() {
    let (db, mut st) = sample(BigKind::OptionsChapter);
    let list = st.visible_detail_chapters();
    let first = list[0].clone();
    assert!(!first.read);
    assert_eq!(st.big.options.as_ref().unwrap().title, first.name);
    assert_eq!(labels(&st), ["Mark read", "Mark earlier read", "Download"]);
    choose(&mut st, &db, 0);
    let after = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    assert!(after.iter().find(|c| c.url == first.url).unwrap().read, "that chapter is read");
    assert_eq!(after.iter().filter(|c| c.read).count(), 2, "and only that one more");
    assert_eq!(st.big_layer(), None);
    assert!(st.chapter_selection.is_none(), "no picking is left behind");
    // A chapter that is read offers to unmark it; one with a download offers to delete it.
    let (db, mut st) = sample(BigKind::OptionsChapter);
    let id = st.detail_manga.as_ref().unwrap().id;
    let read = db.list_chapters(id).unwrap().into_iter().find(|c| c.read).unwrap();
    let at = st.visible_detail_chapters().iter().position(|c| c.id == read.id).unwrap();
    st.big.options = None;
    st.big_open_options(OptionsFor::Chapter(at));
    assert_eq!(labels(&st)[0], "Mark unread");
    let done = st.visible_detail_chapters().iter().position(|c| !c.downloaded_path.is_empty()).unwrap();
    st.big.options = None;
    st.big_open_options(OptionsFor::Chapter(done));
    assert!(labels(&st).contains(&"Delete download".to_string()));
    let _ = db;
}

#[test]
fn site_options_switch_to_latest() {
    let (db, mut st) = sample(BigKind::OptionsSite);
    assert_eq!(labels(&st), ["Popular", "Latest", "Search this site", "Filters", "Site settings"]);
    assert_eq!(st.big.options.as_ref().unwrap().title, "Site One");
    st.take_cmds();
    choose(&mut st, &db, 1);
    assert_eq!(st.browse_feed, BrowseFeed::Latest);
    assert_eq!(st.big_layer(), None);
    // Site settings asks the host for the site's settings; Filters opens the filter page.
    let (db, mut st) = sample(BigKind::OptionsSite);
    st.take_cmds();
    choose(&mut st, &db, 4);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::OpenSourceSettings { source_id: 5 })));
    let (db, mut st) = sample(BigKind::OptionsSite);
    choose(&mut st, &db, 3);
    assert_eq!(st.screen, Screen::SourceFilters);
    // A site without latest and without settings does not list them.
    let (_db, mut st) = sample(BigKind::OptionsSite);
    st.big.options = None;
    st.active_source = st.sources.get(1).cloned();
    st.big_open_options(OptionsFor::Site);
    assert_eq!(labels(&st), ["Popular", "Search this site", "Filters"]);
}

#[test]
fn a_description_shows_in_full_with_one_close_row() {
    let (db, mut st) = sample(BigKind::OptionsDescription);
    let o = st.big.options.clone().unwrap();
    let desc = crate::model::plain_description(&st.detail_manga.as_ref().unwrap().description);
    assert_eq!(o.text.as_deref(), Some(desc.as_str()));
    assert_eq!(labels(&st), ["Close"]);
    assert_eq!(st.big_targets().len(), 1);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_layer(), None);
    assert_eq!(st.screen, Screen::MangaDetail, "closing the description stays on the page");
}

#[test]
fn b_closes_an_options_list_and_the_hints_say_so() {
    let (db, mut st) = sample(BigKind::Options);
    assert_eq!(st.big_hints(), vec![(PadButton::A, "Select"), (PadButton::B, "Close")]);
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_layer(), None);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn an_options_list_sits_at_the_right_edge_and_its_rows_are_inside_it() {
    for (w, h) in SIZES {
        let (_db, mut st) = big_sample(BigKind::Options, big_setup(w, h)).unwrap();
        let l = st.big_panel_layout().unwrap();
        assert!(l.right, "from the right edge");
        assert!((l.panel.x + l.panel.w - w).abs() < 0.01);
        assert_eq!(l.head, "Title 0");
        for t in st.big_targets() {
            assert!(t.rect.x >= l.panel.x && t.rect.x + t.rect.w <= w, "{w}x{h}");
        }
    }
}

#[test]
fn with_the_mode_off_nothing_here_runs() {
    let (db, mut st) = sample(BigKind::Options);
    st.big.options = None;
    st.big.on = false;
    let item = st.visible_library()[0].clone();
    st.big_open_options(OptionsFor::Title(item));
    assert!(st.big.options.is_none());
    assert!(!st.big_press(PadButton::Menu, NOW, &db));
    assert!(st.big.menu.is_none());
}

// ---- A direction press never reaches the page under an open options list ----

fn pad_down() -> PadButton {
    PadButton::Pad(Dir::Down)
}

/// What the page under a layer must keep: its scroll and where it is going, and its own
/// highlight (remembered under the layer).
fn page_state(st: &AppState) -> (f32, f32, Option<u64>) {
    (st.big.scroll, st.big.scroll_to, st.big.nav.under.map(|u| u.1).unwrap_or(st.big.focus))
}

/// A home grid with room to scroll, its highlight on the first cover.
fn scrolling_grid() -> (MangaDb, AppState) {
    let (db, mut st) = sample(BigKind::GridManga);
    st.big_focus_target();
    assert!(st.big_scroll_room().max > 0.0, "the sample's grid has room to scroll");
    (db, st)
}

#[test]
fn a_held_down_does_not_move_the_grid_under_an_options_list() {
    let (db, mut st) = scrolling_grid();
    let mut t = 0u64;
    st.big_input(PadEvent::Down(pad_down()), t, &db);
    // Y while Down is still held, then the repeats keep coming.
    t += 100;
    st.big_input(PadEvent::Down(PadButton::Y), t, &db);
    st.big_input(PadEvent::Up(PadButton::Y), t + 20, &db);
    assert_eq!(st.big_layer(), Some(BigLayer::Options));
    st.big_focus_target();
    let before = page_state(&st);
    for _ in 0..40 {
        t += 100;
        st.big_input_tick(t, &db);
        st.big_step(0.1);
        st.big_focus_target();
    }
    assert_eq!(st.big_layer(), Some(BigLayer::Options));
    assert_eq!((st.big.scroll, st.big.scroll_to), (before.0, before.1), "the grid behind did not scroll");
    assert_eq!(page_state(&st), before, "the lit cover under the list did not change");
}

#[test]
fn a_down_queued_with_y_does_not_move_the_grid_under_the_list() {
    for y_first in [true, false] {
        let (db, mut st) = scrolling_grid();
        let before = page_state(&st);
        if y_first {
            st.big_press(PadButton::Y, NOW, &db);
            st.big_press(pad_down(), NOW, &db);
        } else {
            // Down arrives in the very frame Y opened the list, before anything was drawn.
            st.big_press(PadButton::Y, NOW, &db);
            for _ in 0..12 {
                st.big_press(pad_down(), NOW, &db);
            }
        }
        for _ in 0..30 {
            st.big_press(pad_down(), NOW, &db);
            st.big_step(0.1);
        }
        assert_eq!(st.big_layer(), Some(BigLayer::Options));
        assert_eq!((st.big.scroll, st.big.scroll_to), (before.0, before.1), "the grid behind did not scroll");
        assert_eq!(page_state(&st).2, before.2, "the lit cover under the list did not change");
        assert!(st.big_focus_target().is_some(), "the list keeps a highlight");
    }
}

#[test]
fn the_page_jump_and_the_wheel_leave_the_grid_alone_under_a_layer() {
    let (db, mut st) = scrolling_grid();
    st.big_press(PadButton::Y, NOW, &db);
    st.big_focus_target();
    let before = (st.big.scroll, st.big.scroll_to);
    st.big_press(PadButton::RT, NOW, &db);
    st.big_wheel(-300.0);
    st.big_touch(0, 10.0, 100.0, NOW, &db);
    st.big_touch(1, 10.0, 10.0, NOW, &db);
    assert_eq!((st.big.scroll, st.big.scroll_to), before);
}

#[test]
fn site_cover_options_expose_filters_and_view_opens_source_filters() {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    press(&mut st, &db, PadButton::Y);
    assert_eq!(st.big_layer(), Some(BigLayer::Options));
    let l = labels(&st);
    assert!(l.contains(&"Filters".to_string()), "cover options include Filters: {l:?}");
    let filt_idx = l.iter().position(|s| s == "Filters").unwrap();
    for _ in 0..filt_idx {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::SourceFilters);

    // Back to Site, View button is a direct shortcut to SourceFilters too.
    assert!(st.big_back(&db));
    assert_eq!(st.big_page(), Some(BigPage::Site));
    press(&mut st, &db, PadButton::View);
    assert_eq!(st.screen, Screen::SourceFilters);
}

#[test]
fn sync_from_phone_in_menu_opens_lan_qr_layer_and_b_cancels() {
    let (db, mut st) = sample(BigKind::Menu);
    st.take_cmds();
    choose(&mut st, &db, 6);
    assert_eq!(st.big_layer(), Some(BigLayer::LanQr));
    assert!(st.lan_qr.is_some());
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Sync(holo_sync_client::Job::LanReceiveStart))));
    assert_eq!(st.big_targets().len(), 1);
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_layer(), None);
    assert!(st.lan_qr.is_none());
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Sync(holo_sync_client::Job::LanReceiveStop))));
}
