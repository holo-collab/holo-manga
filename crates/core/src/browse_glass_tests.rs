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
    st.height = 2160.0;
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
        assert_eq!(st.sources_list_top(), st.header_bottom(), "{look:?}: the list starts right under the header");
        st.browse_subtab = BrowseSubTab::Extensions;
        assert_eq!(st.ext_body_top(), st.header_bottom(), "{look:?}");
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
fn a_single_language_row_shows_words_and_a_many_language_row_shows_chips() {
    let (_db, mut st) = browse(Look::Modern);
    st.sources.push(src(4, "MangaDex", "all", "mangadex.org"));
    let one = site_row(&st, "Asura Scans");
    assert!(st.source_chips(one).is_empty(), "plain words instead of one chip");
    let many = site_row(&st, "MangaDex");
    assert_eq!(st.source_chips(many).len(), 2);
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
    let top = st.ext_body_top() + st.ext_list_start();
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
    assert!(sw.y + sw.h <= st.header_bottom(), "inside the header");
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
    let hb = st.header_bottom();
    assert_eq!(strip.y, hb, "the chips start right under the header");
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
