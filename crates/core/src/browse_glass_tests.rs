//! Browse on the glass pages: sources only (no Sources | Extensions strip), a header with
//! search and an Extensions button (with a dot when updates wait), a pin on every row, the
//! language first in each second line, and Extensions as an opened page reached from there.

use super::*;
use glass_parts as gp;

fn src(id: i64, name: &str, lang: &str, host: &str) -> SourceInfo {
    SourceInfo { id, name: name.into(), lang: lang.into(), base_url: format!("https://{host}"), ..Default::default() }
}

fn ext(name: &str, installed: i64, code: i64) -> RepoExtension {
    RepoExtension { name: name.into(), pkg: format!("pkg.{name}"), lang: "en".into(), code, version: format!("1.4.{code}"), installed_code: installed, ..Default::default() }
}

fn browse(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2532.0; // 844 dp: not a short screen
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.sources = vec![src(1, "MangaDex", "en", "mangadex.org"), src(2, "Comick", "all", "comick.io"), src(3, "Asura Scans", "en", "asuracomic.net")];
    st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
    st.repo_extensions = vec![ext("MangaDex", 5, 9), ext("Asura", 3, 3)];
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Sources;
    st.cmds.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn site_row(st: &AppState, name: &str) -> usize {
    st.source_rows()
        .into_iter()
        .position(|(_, _, r)| matches!(r, SourceRow::Site(ids) if st.sources.iter().find(|s| s.id == ids[0]).unwrap().name == name))
        .unwrap()
}

#[test]
fn there_is_no_sources_extensions_strip_on_any_look() {
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = browse(look);
        assert_eq!(st.sources_list_top(), st.page_top(), "{look:?}: the list starts right under the header (and, on the glass phone, the control that scrolls with it)");
        st.browse_subtab = BrowseSubTab::Extensions;
        assert_eq!(st.ext_body_top(), st.page_top(), "{look:?}");
    }
}

#[test]
fn the_glass_header_is_search_languages_and_an_extensions_button() {
    let (db, mut st) = browse(Look::Modern);
    assert!(st.glass_page());
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 3, "search, Languages, and Extensions");
    // The Languages button opens the language picker directly from Browse.
    tap(&mut st, &db, h.boxes[1]);
    assert_eq!(st.screen, Screen::Languages);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    // The Extensions button opens the page, and Back from it comes back to the sources.
    tap(&mut st, &db, h.boxes[2]);
    assert_eq!(st.browse_subtab, BrowseSubTab::Extensions);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    st.handle_back(&db);
    assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
    // The first box still searches every source.
    tap(&mut st, &db, h.boxes[0]);
    assert_eq!(st.screen, Screen::GlobalSearch);
}

#[test]
fn the_extensions_button_has_a_dot_only_while_updates_wait() {
    let (_db, mut st) = browse(Look::Modern);
    assert!(st.extensions_dot(), "MangaDex 5 -> 9");
    st.repo_extensions[0].installed_code = 9;
    assert!(!st.extensions_dot());
    // Updates for the other side do not count.
    st.repo_extensions[0].installed_code = 5;
    st.repo_extensions[0].kind = 1;
    assert!(!st.extensions_dot());
}

#[test]
fn the_extensions_page_is_opened_with_back_search_and_languages() {
    let (db, mut st) = browse(Look::Modern);
    st.open_extensions_tab();
    let (kind, trailing) = st.header_spec().unwrap();
    assert_eq!(kind, gp::HeaderKind::Opened);
    assert!(matches!(trailing, gp::Trailing::Icons(2)));
    let h = st.header_rects();
    assert!(h.lead.is_some(), "Back");
    // Languages is the second box.
    tap(&mut st, &db, h.boxes[1]);
    assert_eq!(st.screen, Screen::Languages);
    st.handle_back(&db);
    // Back button: the round button at the left.
    let back = st.header_rects().lead.unwrap();
    tap(&mut st, &db, back);
    assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
}

#[test]
fn the_browse_tab_returns_from_extensions() {
    let (db, mut st) = browse(Look::Modern);
    st.open_extensions_tab();
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
    // Another tab and back lands on the Extensions page again; the tab pressed once more
    // brings the sources.
    st.open_extensions_tab();
    st.switch_main_tab(MainTab::History, &db);
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.browse_subtab, BrowseSubTab::Extensions);
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
}

#[test]
fn classic_reaches_languages_and_extensions_from_header_buttons_and_goes_back() {
    let (db, mut st) = browse(Look::Classic);
    let h = st.header_rects();
    tap(&mut st, &db, h.boxes[1]);
    assert_eq!(st.screen, Screen::Languages);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    tap(&mut st, &db, h.boxes[2]);
    assert_eq!(st.browse_subtab, BrowseSubTab::Extensions);
    st.handle_back(&db);
    assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
}

#[test]
fn the_second_line_names_the_language_first() {
    let (_db, st) = browse(Look::Modern);
    assert_eq!(st.source_second_line(1), "English · mangadex.org");
    assert_eq!(st.source_second_line(2), "All languages · comick.io");
}

#[test]
fn every_row_has_a_pin_that_pins_and_unpins() {
    let (db, mut st) = browse(Look::Modern);
    for name in ["MangaDex", "Comick", "Asura Scans"] {
        let i = site_row(&st, name);
        assert!(st.source_buttons(i).iter().any(|(_, b)| *b == SourceButton::Pin), "{name} has a pin");
    }
    let i = site_row(&st, "Asura Scans");
    let pin = st.source_buttons(i).into_iter().find(|(_, b)| *b == SourceButton::Pin).unwrap().0;
    assert!(pin.w >= 44.0 * 3.0 - 1.0 && pin.h >= 44.0 * 3.0 - 1.0, "a finger-sized box");
    tap(&mut st, &db, pin);
    assert!(st.site_pinned(&[3]));
    assert!(db.load_settings().pinned_sources.contains(&3), "kept");
    // It moved under "Pinned": find it again and unpin.
    let i = site_row(&st, "Asura Scans");
    let pin = st.source_buttons(i).into_iter().find(|(_, b)| *b == SourceButton::Pin).unwrap().0;
    tap(&mut st, &db, pin);
    assert!(!st.site_pinned(&[3]));
}

#[test]
fn modern_rows_have_no_chips_no_gear_and_no_add_more_row() {
    let (_db, mut st) = browse(Look::Modern);
    st.sources.push(src(4, "MangaDex", "all", "mangadex.org"));
    st.sources[0].configurable = true;
    let many = site_row(&st, "MangaDex");
    assert!(st.source_chips(many).is_empty(), "no language chips");
    let kinds: Vec<SourceButton> = st.source_buttons(many).into_iter().map(|(_, b)| b).collect();
    assert_eq!(kinds, vec![SourceButton::Pin], "only the pin, even for a site with settings");
    assert!(!st.source_rows().iter().any(|(_, _, r)| matches!(r, SourceRow::AddMore)), "the Extensions button is the way in");
    // The second line names the first language and counts the others, so the address fits.
    let ids = match &st.source_rows()[many].2 { SourceRow::Site(ids) => ids.clone(), _ => unreachable!() };
    assert_eq!(st.site_second_line(&ids), "English +1 · mangadex.org");
    // Classic has the same rows: no chips, no add-more row.
    let (_db, mut c) = browse(Look::Classic);
    c.sources.push(src(4, "MangaDex", "all", "mangadex.org"));
    let many = site_row(&c, "MangaDex");
    assert!(c.source_chips(many).is_empty());
    assert!(!c.source_rows().iter().any(|(_, _, r)| matches!(r, SourceRow::AddMore)));
}

#[test]
fn modern_labels_are_pinned_then_one_per_language_with_no_counts() {
    let (db, mut st) = browse(Look::Modern);
    let labels = |st: &AppState| -> Vec<String> { st.source_rows().into_iter().filter_map(|(_, _, r)| if let SourceRow::Header(h) = r { Some(h) } else { None }).collect() };
    assert_eq!(labels(&st), ["English", "All languages"], "no Pinned label while nothing is pinned, no counts");
    let i = site_row(&st, "Asura Scans");
    let pin = st.source_buttons(i).into_iter().find(|(_, b)| *b == SourceButton::Pin).unwrap().0;
    tap(&mut st, &db, pin);
    assert_eq!(labels(&st), ["Pinned", "English", "All languages"]);
    // A source opened last is not given a label of its own.
    st.settings.recent_sources = vec![1];
    assert_eq!(labels(&st), ["Pinned", "English", "All languages"]);
}

#[test]
fn rows_are_a_finger_tall_and_the_pin_stays_inside_the_card() {
    let (_db, st) = browse(Look::Modern);
    let i = site_row(&st, "MangaDex");
    let (_, h, _) = st.source_rows()[i].clone();
    assert!(h >= 60.0 * 3.0);
    let pin = st.source_buttons(i).into_iter().find(|(_, b)| *b == SourceButton::Pin).unwrap().0;
    assert!(pin.x + pin.w <= st.width - 16.0 * 3.0, "{pin:?}");
}

// ---- the Extensions page ----

#[test]
fn the_glass_page_has_one_summary_row_with_update_all() {
    let (_db, mut st) = browse(Look::Modern);
    st.open_extensions_tab();
    let rows: Vec<ExtRow> = st.ext_top_rows().into_iter().map(|(_, _, r)| r).collect();
    assert_eq!(rows.iter().filter(|r| matches!(r, ExtRow::Updates | ExtRow::Missing)).count(), 1, "one summary row: {rows:?}");
    // Classic keeps its two strips when both apply.
    let (_db, mut c) = browse(Look::Classic);
    c.open_extensions_tab();
    assert!(c.extension_updates().len() == 1);
}

#[test]
fn update_all_is_a_button_in_the_summary_row() {
    let (db, mut st) = browse(Look::Modern);
    st.open_extensions_tab();
    st.cmds.clear();
    let (ry, rh, _) = st.ext_top_rows().into_iter().find(|(_, _, r)| *r == ExtRow::Updates).unwrap();
    let b = st.ext_banner_button(st.ext_body_top() + ry);
    assert!(b.h >= 36.0 * 3.0 - 0.1);
    assert!(b.y >= st.ext_body_top() + ry && b.y + b.h <= st.ext_body_top() + ry + rh, "inside the row");
    tap(&mut st, &db, b);
    let n = st.cmds.iter().filter(|c| matches!(c, AppCmd::InstallExtension { .. })).count();
    assert_eq!(n, 1, "the one waiting update starts");
}

#[test]
fn rows_are_unchanged_when_tapped_install_update_open() {
    let (db, mut st) = browse(Look::Modern);
    st.open_extensions_tab();
    st.ext_lang_filter = "ALL".into();
    st.cmds.clear();
    // The first row is MangaDex (an update waits): its words do not update it, its button does.
    let view = st.extensions_view();
    let counts = AppState::ext_group_counts(&view);
    let (fx, fw) = st.ext_item_frame(0, counts);
    let top = st.ext_body_top() + st.ext_list_start() + st.ext_item_y(0, counts);
    let (main, _) = st.ext_row_buttons(fx, fw, top, true);
    let (x, y) = (st.width * 0.5, top + 20.0);
    assert!(x < main.x, "the middle of the row is the words, not the button");
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::InstallExtension { .. })) && st.ext_installing.is_empty());
    st.screen = Screen::Main(MainTab::Browse);
    st.back_stack.clear();
    st.open_extensions_tab();
    st.cmds.clear();
    let (x, y) = (main.x + main.w * 0.5, main.y + main.h * 0.5);
    st.on_touch(0, x, y, 2000, &db);
    st.on_touch(2, x, y, 2030, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::InstallExtension { .. })) || !st.ext_installing.is_empty(), "the button updates");
}

#[test]
fn the_repository_row_and_the_paste_box_stay_reachable() {
    let (db, mut st) = browse(Look::Modern);
    st.open_extensions_tab();
    let n = st.filtered_repo_extensions().len();
    let y = st.ext_body_top() + st.ext_manage_row_y(n) + 10.0;
    let x = st.width * 0.5;
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert_eq!(st.screen, Screen::Extensions, "the repository page");
    // With no list at all, the page is the empty page and its button goes to the lists page.
    let (db, mut st) = browse(Look::Modern);
    st.repos.clear();
    st.repo_extensions.clear();
    st.open_extensions_tab();
    let b = st.extensions_empty_page().expect("no list: the empty page").layout.open;
    let (x, y) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert_eq!(st.screen, Screen::Extensions);
}

// ---- a source's page ----

fn open_dex(st: &mut AppState) {
    st.sources[0].supports_latest = true;
    let s = st.sources[0].clone();
    st.open_source_with_feed(s, BrowseFeed::Popular);
    st.cmds.clear();
}

#[test]
fn a_source_header_has_search_and_website_buttons() {
    let (db, mut st) = browse(Look::Modern);
    open_dex(&mut st);
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 2, "search, website");
    assert!(h.lead.is_some(), "Back");
    tap(&mut st, &db, h.boxes[1]);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenWebView { .. })), "Website opens the site");
    let filters = st.browse_bar_parts().2;
    tap(&mut st, &db, filters);
    assert_eq!(st.screen, Screen::SourceFilters, "Filter opens the filters");
    st.handle_back(&db);
    tap(&mut st, &db, h.boxes[0]);
    assert!(st.search_active, "Search opens the search field");
}

#[test]
fn feeds_and_filter_share_a_segmented_control_under_the_header() {
    let (db, mut st) = browse(Look::Modern);
    open_dex(&mut st);
    let (popular, latest, filter) = st.browse_bar_parts();
    let hb = st.header_bottom();
    assert!(popular.y >= hb && popular.h >= 36.0 * 3.0, "{popular:?}");
    assert_eq!(popular.y, latest.y);
    assert!(popular.x + popular.w <= latest.x + 0.5);
    assert!(filter.w > 0.0 && filter.x >= latest.x + latest.w, "Filter shares the track");
    assert!(st.browse_bar_h() >= popular.y + popular.h - hb, "the grid starts below the control");
    tap(&mut st, &db, latest);
    assert_eq!(st.browse_feed, BrowseFeed::Latest);
    tap(&mut st, &db, popular);
    assert_eq!(st.browse_feed, BrowseFeed::Popular);
}

// ---- the search page ----

fn searching(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = browse(look);
    st.screen = Screen::GlobalSearch;
    st.global_query = "frieren".into();
    let item = |n: i64| MangaItem { source_id: 1, url: format!("/m{n}"), title: format!("Frieren {n}"), ..Default::default() };
    st.global_results = vec![SearchGroup { source_id: 1, name: "MangaDex (EN)".into(), loading: false, items: (1..=5).map(item).collect(), error: None }];
    st.cmds.clear();
    (db, st)
}

#[test]
fn three_two_by_three_covers_fill_a_row_on_the_glass_phone() {
    let (_db, st) = searching(Look::Modern);
    let w = st.search_card_w();
    assert_eq!(st.search_cover_h(), w * 1.5, "2:3 covers");
    // Three cards sit between the 16 dp margins with 10 dp between them.
    let right = st.search_card_x(2) + w;
    assert!((right - (st.width - 16.0 * 3.0)).abs() < 1.0, "{right}");
    assert!(st.search_card_x(3) > st.width - 16.0 * 3.0, "the fourth is a swipe away");
    // The row is tall enough for the cover and two lines of title.
    let (_, h, _) = st.search_page_layout(false).into_iter().find(|(_, _, r)| matches!(r, SearchRow::Carousel(_))).unwrap();
    assert!(h >= w * 1.5 + 40.0 * 3.0);
}

#[test]
fn a_tap_on_the_second_card_opens_that_title() {
    let (db, mut st) = searching(Look::Modern);
    let (ry, _, _) = st.search_page_layout(false).into_iter().find(|(_, _, r)| matches!(r, SearchRow::Carousel(_))).unwrap();
    let (x, y) = (st.search_card_x(1) + st.search_card_w() * 0.5, st.header_bottom() + ry + 40.0);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Frieren 2");
}

#[test]
fn the_search_header_is_back_and_a_field_with_a_clear_cross() {
    let (db, mut st) = searching(Look::Modern);
    let f = st.search_field_rect().expect("the glass phone has a field");
    assert!(f.x > st.header_rects().lead.unwrap().x + st.header_rects().lead.unwrap().w);
    assert!(f.w > 150.0 && f.h == 44.0 * 3.0);
    // A tap on the words opens the editor with the words in it.
    tap(&mut st, &db, Rect::new(f.x, f.y, f.w - 56.0 * 3.0, f.h));
    assert!(st.search_active);
    assert_eq!(st.screen, Screen::GlobalSearch);
    st.close_inline_search();
    // The cross clears the field for a new search.
    let cross = st.search_clear_rect().unwrap();
    tap(&mut st, &db, cross);
    assert!(st.search_active);
}

// ---- the private library ----

fn private(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = browse(look);
    st.private_unlocked = true;
    st.screen = Screen::PrivateLibrary;
    st.cmds.clear();
    (db, st)
}

// ---- the typing box ----

#[test]
fn the_typing_box_sits_between_modern_backs_round_button_and_its_cross() {
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = browse(look);
        st.open_inline_search(String::new(), "Search...");
        let Some(AppCmd::ShowInlineSearch { left_px, right_px, .. }) = st.cmds.iter().rev().find(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. })).cloned() else { panic!("no box") };
        // Back is 44 dp at 16 dp, the cross the same at the right edge: 12 dp of air beside each, in both looks.
        assert_eq!(left_px, ((16.0 + 44.0 + 12.0) * 3.0f32).round() as i32, "{look:?}: clear of Back");
        assert_eq!(right_px, ((16.0 + 44.0 + 12.0) * 3.0f32).round() as i32, "{look:?}: clear of the cross");
    }
}

#[test]
fn holding_a_row_with_settings_opens_them_and_a_row_without_does_nothing() {
    let (db, mut st) = browse(Look::Modern);
    st.sources[0].configurable = true;
    let i = site_row(&st, "MangaDex");
    let (y, h, _) = st.source_rows()[i].clone();
    let (x, y) = (st.width * 0.5, st.sources_list_top() + y + h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    assert!(st.long_press_pending());
    st.tick_taps(1000 + 900);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenSourceSettings { source_id: 1 })), "{:?}", st.cmds.len());
    st.on_touch(2, x, y, 2000, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse), "the hold did not also open the source");
    // A row whose site has no settings is not a hold.
    st.cmds.clear();
    let i = site_row(&st, "Comick");
    let (y, h, _) = st.source_rows()[i].clone();
    let y = st.sources_list_top() + y + h * 0.5;
    st.on_touch(0, x, y, 3000, &db);
    assert!(!st.long_press_pending());
}

// ---- the Extensions page's sections ----

fn sectioned() -> (MangaDb, AppState) {
    let (db, mut st) = browse(Look::Modern);
    let mut bato = ext("Bato", 0, 4);
    bato.source_ids = vec![99];
    st.repo_extensions.push(bato);
    st.repo_extensions.push(ext("Zeta", 0, 2));
    st.library = vec![MangaItem { source_id: 99, url: "/x".into(), title: "T".into(), ..Default::default() }];
    st.open_extensions_tab();
    st.cmds.clear();
    (db, st)
}

#[test]
fn the_glass_list_is_installed_then_needed_then_available_with_no_chip_row() {
    let (_db, mut st) = sectioned();
    assert!(!st.ext_top_rows().iter().any(|(_, _, r)| *r == ExtRow::Chips), "the Languages button is the filter now");
    let view = st.extensions_view();
    let names: Vec<&str> = view.iter().map(|(e, _)| e.name.as_str()).collect();
    assert_eq!(names, ["MangaDex", "Asura", "Bato", "Zeta"]);
    let counts = AppState::ext_group_counts(&view);
    assert_eq!(counts, (2, 1));
    let labels: Vec<&str> = (0..3).filter(|g| st.ext_label_y(*g, counts, view.len()).is_some()).map(|g| EXT_GROUPS[g]).collect();
    assert_eq!(labels, ["Installed", "Needed by your library", "Available"]);
    let ys: Vec<f32> = (0..3).map(|g| st.ext_label_y(g, counts, view.len()).unwrap()).collect();
    assert!(ys[0] < st.ext_item_y(0, counts) && st.ext_item_y(1, counts) < ys[1] && ys[1] < st.ext_item_y(2, counts) && st.ext_item_y(2, counts) < ys[2] && ys[2] < st.ext_item_y(3, counts));
    assert!(st.ext_list_h(view.len(), counts) > st.ext_item_y(3, counts));
    // Classic has no chip row either.
    let (_db, mut c) = browse(Look::Classic);
    c.open_extensions_tab();
    assert!(!c.ext_top_rows().iter().any(|(_, _, r)| *r == ExtRow::Chips));
}

#[test]
fn an_extension_in_the_needed_section_installs_from_its_button_only() {
    let (db, mut st) = sectioned();
    let view = st.extensions_view();
    let counts = AppState::ext_group_counts(&view);
    let (fx, fw) = st.ext_item_frame(2, counts);
    let row_top = st.ext_body_top() + st.ext_list_start() + st.ext_item_y(2, counts);
    let (main, _) = st.ext_row_buttons(fx, fw, st.ext_list_start() + st.ext_item_y(2, counts), false);
    let y = row_top + st.ext_row_dp() * 0.5 - st.scroll_y;
    st.on_touch(0, fx + 60.0, y, 1000, &db);
    st.on_touch(2, fx + 60.0, y, 1030, &db);
    assert!(!st.ext_installing.contains("pkg.Bato"));
    assert!(st.toast_msg.contains("Tap Install"));

    let (x, y) = (main.x + main.w * 0.5, st.ext_body_top() + main.y + main.h * 0.5 - st.scroll_y);
    st.on_touch(0, x, y, 2000, &db);
    st.on_touch(2, x, y, 2030, &db);
    assert!(st.ext_installing.contains("pkg.Bato"), "{:?}", st.ext_installing);
    assert!(!st.ext_installing.contains("pkg.Zeta"));
}

#[test]
fn the_repository_row_sits_under_the_last_section() {
    let (db, mut st) = sectioned();
    let view = st.extensions_view();
    let counts = AppState::ext_group_counts(&view);
    let y = st.ext_body_top() + st.ext_manage_row_y(view.len()) + 10.0;
    assert!(st.ext_manage_row_y(view.len()) >= st.ext_list_start() + st.ext_list_h(view.len(), counts));
    st.on_touch(0, st.width * 0.5, y, 1000, &db);
    st.on_touch(2, st.width * 0.5, y, 1030, &db);
    assert_eq!(st.screen, Screen::Extensions);
}

// ---- the tab bar on the pages under Browse and More ----

fn bar_hit(st: &AppState, col: usize) -> Rect {
    let bar = st.nav_bar_rect();
    let item = glass_parts::bar_item(bar, col, MainTab::ALL.len(), st.density);
    Rect::new(item.x, item.y, item.w, item.h)
}

#[test]
fn source_search_and_private_show_the_floating_bar_and_its_taps_work() {
    let (db, mut st) = browse(Look::Modern);
    open_dex(&mut st);
    assert!(st.floating_bar());
    assert_eq!(st.bar_tab(), Some(MainTab::Browse), "Browse stays lit");
    assert!(st.page_bottom() < st.height - st.bot_ins, "the page ends above the bar");
    let hit = bar_hit(&st, 2);
    tap(&mut st, &db, hit);
    assert_eq!(st.screen, Screen::Main(MainTab::History));
    // Search
    let (db, mut st) = searching(Look::Modern);
    assert_eq!(st.bar_tab(), Some(MainTab::Browse));
    let hit = bar_hit(&st, 1);
    tap(&mut st, &db, hit);
    assert_eq!(st.screen, Screen::Main(MainTab::Updates));
    // Private lights More.
    let (db, mut st) = private(Look::Modern);
    assert_eq!(st.bar_tab(), Some(MainTab::More));
    let hit = bar_hit(&st, 0);
    tap(&mut st, &db, hit);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn every_page_the_more_list_opens_keeps_the_bar_with_more_lit_in_both_looks() {
    // One rule for the pages under More: Categories, Downloads, Add-ons, the Translation queue,
    // Settings and the private library all show the bar.
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = browse(look);
        for screen in [Screen::Categories, Screen::Downloads, Screen::Addons, Screen::Translations, Screen::Settings, Screen::PrivateLibrary] {
            st.screen = screen.clone();
            assert_eq!(st.bar_tab(), Some(MainTab::More), "{look:?} {screen:?}");
            assert!(st.subpage_bar(), "{look:?} {screen:?}: the bar is there");
            assert!(st.page_bottom() < st.height - st.bot_ins, "{look:?} {screen:?}: the page ends above the bar");
            // A tab in the bar goes to that tab.
            let hit = bar_hit(&st, 1);
            tap(&mut st, &db, hit);
            assert_eq!(st.screen, Screen::Main(MainTab::Updates), "{look:?} {screen:?}");
        }
    }
    // A page that is not under More has none.
    let (_db, mut m) = browse(Look::Modern);
    m.screen = Screen::Reader;
    assert_eq!(m.bar_tab(), None);
}

// ---- Popular | Latest stays pinned just below the header bar ----

fn dex_with_covers(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = browse(look);
    open_dex(&mut st);
    st.browse_items = (0..60).map(|i| MangaItem { id: i + 1, source_id: 1, url: format!("/m/{i}"), title: format!("T{i}"), ..Default::default() }).collect();
    st.browse_loading = false;
    st.max_scroll = 100_000.0;
    (db, st)
}

#[test]
fn the_popular_latest_control_sticks_below_the_header_when_scrolling() {
    for look in [Look::Classic, Look::Modern] {
        let (db, mut st) = dex_with_covers(look);
        let d = st.density;
        let (p0, l0, f0) = st.browse_bar_parts();
        assert!(p0.y >= st.header_bottom() && p0.y + p0.h <= st.header_bottom() + st.browse_bar_h());
        for scroll in [20.0 * d, 120.0 * d] {
            st.scroll_y = scroll;
            let (p, l, f) = st.browse_bar_parts();
            assert_eq!((p, l, f), (p0, l0, f0), "sticky bar stays fixed when scrolled by {scroll}");
        }
        tap(&mut st, &db, Rect::new(l0.x, l0.y, l0.w, l0.h));
        assert_eq!(st.browse_feed, BrowseFeed::Latest, "tapping Latest while scrolled switches feed instead of opening a cover behind it");
    }
}

#[test]
fn a_cover_below_the_sticky_control_opens_while_taps_on_the_bar_do_not_pass_through() {
    let (db, mut st) = dex_with_covers(Look::Modern);
    let d = st.density;
    st.scroll_y = 120.0 * d;
    let grid_top = st.header_bottom() + st.browse_bar_h();
    // Pick a cover whose visible center is cleanly below the sticky bar.
    let i = (0..60).find(|&i| { let c = st.grid_card_rect(i, grid_top, false); c.y + c.h * 0.5 > grid_top + 4.0 * d }).expect("a cover sits below the sticky control");
    let c = st.grid_card_rect(i, grid_top, false);
    tap(&mut st, &db, c);
    assert_eq!(st.screen, Screen::MangaDetail, "that cover opened");

    // In a scrolled browse view where a cover sits behind the sticky bar, tapping the bar switches feed instead of opening that cover.
    let (db2, mut st2) = dex_with_covers(Look::Modern);
    st2.scroll_y = 120.0 * st2.density;
    let bar_latest = st2.browse_bar_parts().1;
    tap(&mut st2, &db2, bar_latest);
    assert_eq!(st2.screen, Screen::SourceBrowse, "tapping the sticky bar never falls through to a cover");
    assert_eq!(st2.browse_feed, BrowseFeed::Latest);
}


#[test]
fn with_nothing_loaded_the_repositories_row_stands_where_every_sub_pages_first_card_does() {
    let (_db, mut st) = browse(Look::Modern);
    st.repo_extensions.clear();
    st.open_extensions_tab();
    assert!(st.glass_page());
    // The Manga | Anime tabs are the page's first row (PAGE_TOP_DP under the header row); the row's label stands under them.
    let want = (gp::PAGE_TOP_DP + gp::SEG_H_DP + 10.0 + 4.0 + 11.7 + gp::LABEL_TOP_DP - 12.0 + gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * 3.0;
    assert!((st.ext_manage_row_y(0) - want).abs() < 0.01, "{} vs {want}: the label stands under the tabs, the card right under the label", st.ext_manage_row_y(0));
}

#[test]
fn the_repository_buttons_end_on_the_cards_one_trailing_edge() {
    let (_db, mut st) = browse(Look::Modern);
    st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Example".into() }];
    let (card, remove) = (st.repo_card_rect(0), st.repo_remove_rect(0));
    assert_eq!(card.x + card.w - (remove.x + remove.w), 16.0 * st.density, "16 dp from the card's edge, like every trailing control");
    assert!(card.y + card.h - (remove.y + remove.h) >= 16.0 * st.density, "and clear of the foot's corner");
}

#[test]
fn an_installed_extension_is_listed_whatever_the_language_choice() {
    let (_db, mut st) = browse(Look::Modern);
    // One English, one multi-language ("all"), one in a language that is not ticked: all installed.
    let mut multi = ext("Comick", 2, 2);
    multi.lang = "all".into();
    let mut fr = ext("Lelscan", 4, 4);
    fr.lang = "fr".into();
    st.repo_extensions = vec![ext("MangaDex", 5, 5), multi, fr, { let mut e = ext("Other", 0, 7); e.lang = "de".into(); e }];
    st.settings.source_langs = vec!["en".into()];
    st.open_extensions_tab();
    let installed = st.repo_extensions.iter().filter(|e| e.installed_code > 0).count();
    let (inst_in_list, total) = {
        let l = st.filtered_repo_extensions();
        (l.iter().filter(|e| e.installed_code > 0).count(), l.len())
    };
    assert_eq!(inst_in_list, installed, "every installed extension is in the list");
    assert_eq!(total, 3, "the not-installed German one stays out");
    assert_eq!(AppState::ext_group_counts(&st.filtered_repo_extensions_counted()).0, installed);
}

#[test]
fn a_multi_language_extension_shows_whenever_a_language_is_ticked() {
    let (_db, mut st) = browse(Look::Modern);
    // Not installed: an English one, one that covers many languages ("all"), a German one.
    let mut multi = ext("Comick", 0, 2);
    multi.lang = "all".into();
    let mut de = ext("Other", 0, 7);
    de.lang = "de".into();
    st.repo_extensions = vec![ext("MangaDex", 0, 5), multi, de];
    st.settings.source_langs = vec!["en".into(), "id".into()];
    st.open_extensions_tab();
    let names: Vec<String> = st.filtered_repo_extensions().iter().map(|e| e.name.clone()).collect();
    assert!(names.contains(&"Comick".to_string()), "a source that covers many languages covers the ticked ones: {names:?}");
    assert!(names.contains(&"MangaDex".to_string()));
    assert!(!names.contains(&"Other".to_string()), "a language that is not ticked stays out: {names:?}");
}

/// Without frosted glass (Classic, or the switch off) the pinned feed bar has nothing behind it but
/// the page: covers scrolled under it must not show in the strips above and below its track. With
/// glass the covers pass behind the frosted track on purpose.
#[test]
fn the_pinned_feed_bar_hides_the_covers_around_its_track_unless_glass_is_on() {
    for (look, glass, backed) in [(Look::Classic, true, true), (Look::Modern, false, true), (Look::Modern, true, false)] {
        let (_db, mut st) = browse(look);
        st.settings.frosted_glass = glass;
        open_dex(&mut st);
        let band = st.browse_bar_backing();
        assert_eq!(band.is_some(), backed, "{look:?}, glass {glass}");
        if let Some(b) = band {
            let (popular, _, filter) = st.browse_bar_parts();
            let hb = st.header_bottom();
            assert!(b.y < hb, "it reaches up under the header's end, so a header ending inside a pixel leaves no seam: {b:?}");
            assert!((b.y + b.h - (hb + st.browse_bar_h())).abs() < 0.01, "and ends where the grid begins: {b:?}");
            assert!(b.y + b.h >= popular.y + popular.h + (popular.y - hb) - 0.5, "below the whole track: {b:?}");
            assert!(b.x <= popular.x && b.x + b.w >= filter.x + filter.w, "across the whole track: {b:?}");
        }
    }
}
