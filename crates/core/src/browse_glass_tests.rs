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
fn the_glass_header_is_search_and_an_extensions_button() {
    let (db, mut st) = browse(Look::Modern);
    assert!(st.glass_page());
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 2, "search and Extensions");
    // The Extensions button opens the page, and Back from it comes back to the sources.
    tap(&mut st, &db, h.boxes[1]);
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
    // Another tab and back also lands on the sources.
    st.open_extensions_tab();
    st.switch_main_tab(MainTab::History, &db);
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
}

#[test]
fn classic_reaches_extensions_from_a_header_button_and_goes_back() {
    let (db, mut st) = browse(Look::Classic);
    let (x, y) = (st.width - 40.0, st.top_ins + 27.0 * 3.0);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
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
    // Classic keeps its chips and its button.
    let (_db, mut c) = browse(Look::Classic);
    c.sources.push(src(4, "MangaDex", "all", "mangadex.org"));
    let many = site_row(&c, "MangaDex");
    assert_eq!(c.source_chips(many).len(), 2);
    assert!(c.source_rows().iter().any(|(_, _, r)| matches!(r, SourceRow::AddMore)));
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
    // The first row is MangaDex (an update waits): a tap on its row updates it.
    let view = st.extensions_view();
    let counts = AppState::ext_group_counts(&view);
    let top = st.ext_body_top() + st.ext_list_start() + st.ext_item_y(0, counts);
    let (x, y) = (st.width * 0.5, top + 20.0);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::InstallExtension { .. })) || !st.ext_installing.is_empty());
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
    // With no list at all, the first row asks for one.
    let (db, mut st) = browse(Look::Modern);
    st.repos.clear();
    st.open_extensions_tab();
    let (ry, rh, _) = st.ext_top_rows().into_iter().find(|(_, _, r)| *r == ExtRow::RepoCard).unwrap();
    let (x, y) = (st.width * 0.5, st.ext_body_top() + ry + rh * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { .. })));
}

// ---- a source's page ----

fn open_dex(st: &mut AppState) {
    st.sources[0].supports_latest = true;
    let s = st.sources[0].clone();
    st.open_source_with_feed(s, BrowseFeed::Popular);
    st.cmds.clear();
}

#[test]
fn a_source_header_has_search_filter_and_website_buttons() {
    let (db, mut st) = browse(Look::Modern);
    open_dex(&mut st);
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 3, "search, filter, website");
    assert!(h.lead.is_some(), "Back");
    tap(&mut st, &db, h.boxes[2]);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenWebView { .. })), "Website opens the site");
    tap(&mut st, &db, h.boxes[1]);
    assert_eq!(st.screen, Screen::SourceFilters, "Filter opens the filters");
    st.handle_back(&db);
    tap(&mut st, &db, h.boxes[0]);
    assert!(st.search_active, "Search opens the search field");
}

#[test]
fn popular_and_latest_are_a_segmented_control_under_the_header() {
    let (db, mut st) = browse(Look::Modern);
    open_dex(&mut st);
    let (popular, latest, filter) = st.browse_bar_parts();
    let hb = st.header_bottom();
    assert!(popular.y >= hb && popular.h >= 36.0 * 3.0, "{popular:?}");
    assert_eq!(popular.y, latest.y);
    assert!(popular.x + popular.w <= latest.x + 0.5);
    assert_eq!(filter.w, 0.0, "Filter lives in the header now");
    assert!(st.browse_bar_h() >= popular.y + popular.h - hb, "the grid starts below the control");
    tap(&mut st, &db, latest);
    assert_eq!(st.browse_feed, BrowseFeed::Latest);
    tap(&mut st, &db, popular);
    assert_eq!(st.browse_feed, BrowseFeed::Popular);
}

#[test]
fn classic_keeps_its_own_bar_and_filter_button() {
    let (_db, mut st) = browse(Look::Classic);
    open_dex(&mut st);
    let (_, _, filter) = st.browse_bar_parts();
    assert!(filter.w > 0.0);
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
fn classic_keeps_its_hundred_dp_cards() {
    let (_db, st) = searching(Look::Classic);
    assert_eq!(st.search_card_w(), 100.0 * 3.0);
    assert_eq!(st.search_cover_h(), 142.0 * 3.0);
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

#[test]
fn the_private_library_has_the_manga_anime_control_on_the_glass_phone() {
    let (db, mut st) = private(Look::Modern);
    assert!(st.shows_media_switch());
    let sw = st.media_switch_rect();
    assert!(sw.y > st.top_ins + 44.0 * 3.0, "under the header row: {sw:?}");
    assert!(sw.y + sw.h <= st.page_top(), "inside the top block that scrolls");
    assert_eq!(st.media_kind(), MediaKind::Manga);
    tap(&mut st, &db, Rect::new(sw.x + sw.w * 0.75, sw.y, 1.0, sw.h));
    assert_eq!(st.media_kind(), MediaKind::Anime);
    // Classic keeps its older header with no control.
    let (_db, c) = private(Look::Classic);
    assert!(!c.shows_media_switch());
}

#[test]
fn the_four_private_actions_are_chips_under_the_control_and_the_note_follows() {
    let (db, mut st) = private(Look::Modern);
    let strip = st.private_strip_rect();
    assert!(strip.y >= st.header_bottom());
    let hb = st.page_top();
    assert_eq!(strip.y, hb, "the chips start right under the control, and scroll away with it");
    // Restore is the second chip.
    let chips = st.private_chip_rects();
    assert!(chips.iter().all(|c| c.x >= 16.0 * 3.0 - 0.1 && c.x + c.w <= st.width - 16.0 * 3.0 + 0.1 && c.h >= 36.0 * 3.0 - 0.1), "{chips:?}");
    tap(&mut st, &db, chips[1]);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToRestore { preset_private: true })));
    assert!(st.private_note_h() > 0.0, "the unlocked note has a line");
    assert!(st.private_content_top() >= strip.y + strip.h + st.private_note_h());
    let (_db, c) = private(Look::Classic);
    assert_eq!(c.private_note_h(), 0.0);
    assert_eq!(c.private_strip_rect().h, 40.0 * 3.0);
}

// ---- the typing box ----

#[test]
fn the_typing_box_sits_between_modern_backs_round_button_and_its_cross() {
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = browse(look);
        st.open_inline_search(String::new(), "Search...");
        let Some(AppCmd::ShowInlineSearch { left_px, right_px, .. }) = st.cmds.iter().rev().find(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. })).cloned() else { panic!("no box") };
        if look == Look::Modern {
            // Back is 44 dp at 16 dp, the cross the same at the right edge: 12 dp of air beside each.
            assert_eq!(left_px, ((16.0 + 44.0 + 12.0) * 3.0f32).round() as i32, "clear of Back");
            assert_eq!(right_px, ((16.0 + 44.0 + 12.0) * 3.0f32).round() as i32, "clear of the cross");
        } else {
            assert_eq!(left_px, (48.0 * 3.0f32).round() as i32, "Classic keeps its box");
        }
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
    // Classic keeps its chips.
    let (_db, mut c) = browse(Look::Classic);
    c.open_extensions_tab();
    assert!(c.ext_top_rows().iter().any(|(_, _, r)| *r == ExtRow::Chips));
}

#[test]
fn a_tap_in_the_needed_section_installs_that_row() {
    let (db, mut st) = sectioned();
    let view = st.extensions_view();
    let counts = AppState::ext_group_counts(&view);
    let y = st.ext_body_top() + st.ext_list_start() + st.ext_item_y(2, counts) + 30.0 - st.scroll_y;
    st.on_touch(0, st.width * 0.5, y, 1000, &db);
    st.on_touch(2, st.width * 0.5, y, 1030, &db);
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
fn classic_and_other_pages_have_no_bar_there() {
    let (_db, mut st) = browse(Look::Classic);
    open_dex(&mut st);
    assert_eq!(st.bar_tab(), None);
    assert!(!st.floating_bar());
    let (_db, mut m) = browse(Look::Modern);
    m.screen = Screen::Categories;
    assert_eq!(m.bar_tab(), None);
}

// ---- Private: the Library's header and chips ----

/// Private titles in two categories ("Reading" and "Later") and one with none.
fn private_with_categories() -> (MangaDb, AppState) {
    let (db, mut st) = private(Look::Modern);
    st.categories = vec![Category { id: 11, name: "Reading".into(), sort_order: 1 }, Category { id: 12, name: "Later".into(), sort_order: 2 }, Category { id: 13, name: "Unused".into(), sort_order: 3 }];
    let mk = |id: i64, title: &str, cat: i64| MangaItem { id, title: title.into(), is_private: true, in_library: true, category_id: cat, ..Default::default() };
    st.private_library = vec![mk(1, "Aa", 11), mk(2, "Bb", 11), mk(3, "Cc", 12), mk(4, "Dd", 0)];
    st.list_generation += 1;
    (db, st)
}

#[test]
fn the_glass_private_header_is_search_and_lock_in_one_capsule_with_no_filter_box() {
    let (db, mut st) = private(Look::Modern);
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 2, "search, lock");
    tap(&mut st, &db, h.boxes[0]);
    assert!(st.search_active, "the magnifier opens the search box");
    assert!(!st.lib_sheet_open, "there is no filter button");
    st.on_inline_search_changed(String::new());
    st.close_inline_search();
    tap(&mut st, &db, h.boxes[1]);
    assert!(!st.private_unlocked, "the lock locks");
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "and leaves the page");
}

#[test]
fn private_chips_are_all_then_the_categories_its_titles_use_and_pick_what_shows() {
    let (db, mut st) = private_with_categories();
    let names: Vec<String> = st.private_tabs().into_iter().map(|(_, n)| n).collect();
    assert_eq!(names, ["All", "Default", "Reading", "Later"], "Unused has no private title, so no chip");
    assert!(st.private_chips_h() > 0.0);
    assert_eq!(st.private_strip_rect().y, st.page_top() + st.private_chips_h(), "the four actions sit under the chips");
    assert_eq!(st.visible_private_library().len(), 4);
    // The drawing leaves where each chip is; a tap on the third picks Reading.
    let band = Rect::new(0.0, st.page_top(), 100.0, st.private_chips_h());
    st.private_tab_hits = (0..4).map(|i| Rect::new(i as f32 * 100.0, band.y, 100.0, band.h)).collect();
    tap(&mut st, &db, Rect::new(250.0, band.y + 10.0, 1.0, 1.0));
    assert_eq!(st.private_category, Some(11));
    assert_eq!(st.visible_private_library().len(), 2, "Aa and Bb");
    tap(&mut st, &db, Rect::new(50.0, band.y + 10.0, 1.0, 1.0));
    assert_eq!(st.private_category, None);
    assert_eq!(st.visible_private_library().len(), 4);
    // No categories in use: no row, and the actions start right under the header.
    let (_db, none) = private(Look::Modern);
    assert_eq!(none.private_chips_h(), 0.0);
    assert_eq!(none.private_strip_rect().y, none.page_top());
}

// ---- Popular | Latest goes up with the page (nothing pinned is plain paint over covers) ----

fn dex_with_covers(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = browse(look);
    open_dex(&mut st);
    st.browse_items = (0..60).map(|i| MangaItem { id: i + 1, source_id: 1, url: format!("/m/{i}"), title: format!("T{i}"), ..Default::default() }).collect();
    st.browse_loading = false;
    st.max_scroll = 100_000.0;
    (db, st)
}

#[test]
fn the_popular_latest_control_goes_up_with_the_page_and_is_back_at_the_top() {
    let (db, mut st) = dex_with_covers(Look::Modern);
    let d = st.density;
    let (p0, l0, _) = st.browse_bar_parts();
    st.scroll_y = 20.0 * d;
    let (p1, _, _) = st.browse_bar_parts();
    assert_eq!(p1.y, p0.y - 20.0 * d, "it moves with the page");
    // Wholly above the header: nothing there, so a tap on its old place is not a tap on it.
    st.scroll_y = 120.0 * d;
    let (p2, l2, _) = st.browse_bar_parts();
    assert!(p2.y + p2.h < st.header_bottom() && l2.y + l2.h < st.header_bottom());
    st.scroll_y = 120.0 * d;
    tap(&mut st, &db, Rect::new(l0.x, l0.y, l0.w, l0.h));
    assert_eq!(st.browse_feed, BrowseFeed::Popular, "the old place is a cover now, not Latest");
    st.scroll_y = 0.0;
    assert_eq!(st.browse_bar_parts().0, p0);
}

#[test]
fn a_cover_under_where_the_control_was_takes_the_tap_once_it_has_gone_up() {
    let (db, mut st) = dex_with_covers(Look::Modern);
    let d = st.density;
    st.scroll_y = 120.0 * d;
    let grid_top = st.header_bottom() + st.browse_bar_h();
    let r = st.grid_card_rect(0, grid_top, false);
    // Row 0 is up under the header band by now; pick the first cover whose middle is below it.
    let i = (0..60).find(|&i| { let c = st.grid_card_rect(i, grid_top, false); c.y + c.h * 0.5 > st.header_bottom() + 4.0 * d && c.y + c.h * 0.5 < grid_top }).expect("a cover sits in the old control band");
    let c = st.grid_card_rect(i, grid_top, false);
    let _ = r;
    tap(&mut st, &db, c);
    assert_eq!(st.screen, Screen::MangaDetail, "that cover opened");
}

#[test]
fn classic_keeps_its_pinned_bar() {
    let (_db, mut st) = dex_with_covers(Look::Classic);
    let a = st.browse_bar_parts();
    st.scroll_y = 300.0;
    assert_eq!(st.browse_bar_parts(), a);
}
