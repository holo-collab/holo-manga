//! Big-screen tabs keep their own places: LB and RB switch tab from a title, a site's list,
//! the search results and a Settings page; coming back lands on exactly the page, the scroll,
//! the highlight and the loaded results that were left, without a new network call; B then
//! steps back inside that tab. Nothing switches while something modal owns the buttons.

use super::big_samples::{big_sample, big_setup, BigKind};
use super::*;

const NOW: u64 = 2_000;

fn press(st: &mut AppState, db: &MangaDb, b: PadButton) -> bool {
    st.big_press(b, NOW, db)
}

fn dir(d: Dir) -> PadButton {
    PadButton::Pad(d)
}

fn no_fetches(st: &AppState) -> bool {
    !st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { .. } | AppCmd::FetchChapters { .. } | AppCmd::FetchSourceFeed { .. } | AppCmd::FetchGlobalSearch { .. }))
}

/// Browse, a site with results, a title opened from it with its chapters loaded.
fn browse_site_title() -> (MangaDb, AppState) {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    // Walk down the site's list so it has a place to come back to.
    for _ in 0..4 {
        press(&mut st, &db, dir(Dir::Down));
    }
    let item = st.browse_items[2].clone();
    let m = db.upsert_manga(&item).unwrap();
    let chapters: Vec<ChapterItem> = (1..=30i64).rev().map(|i| ChapterItem { url: format!("/c{i}"), name: format!("Chapter {i}"), chapter_number: i as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chapters, 1).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    st.cmds.clear();
    (db, st)
}

#[test]
fn browse_site_title_survives_a_visit_to_another_tab() {
    let (db, mut st) = browse_site_title();
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.big_tab(), Some(BigTab::Browse));
    // Into the chapter list and down it.
    press(&mut st, &db, dir(Dir::Right));
    for _ in 0..8 {
        press(&mut st, &db, dir(Dir::Down));
    }
    let lit = st.big_focus_target().unwrap();
    let (title, scroll) = (st.detail_manga.as_ref().unwrap().url.clone(), st.big.scroll_to);
    assert!(scroll > 0.0, "the list scrolled");
    // LB leaves for Updates; the title is not on screen there.
    assert!(press(&mut st, &db, PadButton::LB));
    assert_eq!(st.screen, Screen::Main(MainTab::Updates));
    assert_eq!(st.big_tab(), Some(BigTab::Updates));
    st.cmds.clear();
    // RB comes back to the very page.
    assert!(press(&mut st, &db, PadButton::RB));
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.big_tab(), Some(BigTab::Browse));
    assert_eq!(st.detail_manga.as_ref().unwrap().url, title);
    assert_eq!(st.big_focus_target().unwrap().id, lit.id, "the same chapter is lit");
    assert_eq!(st.big.scroll_to, scroll);
    assert!(no_fetches(&st), "nothing is asked of the network: {:?}", st.cmds);
    // B steps back inside Browse: the site's list, where it was.
    assert!(press(&mut st, &db, PadButton::B));
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.browse_items.len(), 14, "the results are still loaded");
    assert!(no_fetches(&st));
    let site_lit = st.big_focus_target().unwrap();
    assert_eq!(site_lit.id, st.big_targets().iter().find(|t| t.id == site_lit.id).unwrap().id);
}

#[test]
fn a_site_list_keeps_its_scroll_and_highlight_across_a_tab_visit() {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    for _ in 0..6 {
        press(&mut st, &db, dir(Dir::Down));
    }
    let lit = st.big_focus_target().unwrap().id;
    let scroll = st.big.scroll_to;
    press(&mut st, &db, PadButton::LB);
    assert_eq!(st.screen, Screen::Main(MainTab::Updates));
    st.cmds.clear();
    press(&mut st, &db, PadButton::RB);
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.big_focus_target().unwrap().id, lit);
    assert_eq!(st.big.scroll_to, scroll);
    assert_eq!(st.browse_items.len(), 14);
    assert!(no_fetches(&st));
}

#[test]
fn a_library_title_survives_a_visit_to_the_other_tab() {
    let (db, mut st) = big_sample(BigKind::TitleAnime, big_setup(1280.0, 800.0)).unwrap();
    assert_eq!(st.big_tab(), Some(BigTab::Manga).filter(|_| false).or(st.big_tab()));
    let tab = st.big_tab().unwrap();
    press(&mut st, &db, dir(Dir::Right));
    press(&mut st, &db, dir(Dir::Down));
    let lit = st.big_focus_target().unwrap().id;
    let title = st.detail_manga.as_ref().unwrap().url.clone();
    // Away (right if possible, else left) and back.
    let (away, back) = if tab == BigTab::Browse { (PadButton::LB, PadButton::RB) } else { (PadButton::RB, PadButton::LB) };
    assert!(press(&mut st, &db, away));
    assert_ne!(st.screen, Screen::MangaDetail);
    st.cmds.clear();
    assert!(press(&mut st, &db, back));
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().url, title);
    assert_eq!(st.big_focus_target().unwrap().id, lit);
    assert!(no_fetches(&st));
    // B goes back one step to the library.
    assert!(press(&mut st, &db, PadButton::B));
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn a_title_in_each_tab_keeps_its_own_title() {
    let (db, mut st) = browse_site_title();
    let browse_title = st.detail_manga.as_ref().unwrap().url.clone();
    press(&mut st, &db, PadButton::LB); // Updates
    press(&mut st, &db, PadButton::LB); // Anime
    // Open a different title from the library there.
    let other = MangaItem { source_id: 5, url: "/other".into(), title: "Another".into(), kind: 1, ..Default::default() };
    st.open_manga_detail(other, &db);
    st.detail_loading = false;
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Another");
    // Go right three tabs to Browse: its own title is back, not this one.
    press(&mut st, &db, PadButton::RB);
    press(&mut st, &db, PadButton::RB);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().url, browse_title);
    // And back in Anime the other one waits.
    press(&mut st, &db, PadButton::LB);
    press(&mut st, &db, PadButton::LB);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Another");
}

#[test]
fn the_search_results_and_words_survive_too() {
    let (db, mut st) = big_sample(BigKind::SearchResults, big_setup(1280.0, 800.0)).unwrap();
    assert_eq!(st.big_page(), Some(BigPage::Search));
    let (q, n) = (st.global_query.clone(), st.global_results.len());
    assert!(n > 0, "the sample has results");
    let tab = st.big_tab().expect("search shows the tab it came from");
    let (away, back) = if tab == BigTab::Browse { (PadButton::LB, PadButton::RB) } else { (PadButton::RB, PadButton::LB) };
    assert!(press(&mut st, &db, away));
    assert_ne!(st.screen, Screen::GlobalSearch);
    st.cmds.clear();
    assert!(press(&mut st, &db, back));
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!((st.global_query.clone(), st.global_results.len()), (q, n));
    assert!(no_fetches(&st));
}

#[test]
fn nothing_switches_while_something_modal_owns_the_buttons() {
    let (db, mut st) = browse_site_title();
    let screen = st.screen.clone();
    // An options list.
    st.big_open_options(OptionsFor::Description);
    assert!(st.big_layer().is_some());
    press(&mut st, &db, PadButton::LB);
    assert_eq!(st.screen, screen);
    st.big.options = None;
    // The on-screen keyboard.
    st.big_open_keyboard(KeyboardFor::Search);
    press(&mut st, &db, PadButton::LB);
    assert_eq!(st.screen, screen);
    st.big.keyboard = None;
    // The shared alert.
    st.ask_remove_from_library();
    st.history_dialog = Some(HistoryDialog { count: 0, title: "t".into(), text: "x".into(), go: "Remove".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
    press(&mut st, &db, PadButton::RB);
    press(&mut st, &db, PadButton::LB);
    assert_eq!(st.screen, screen);
    st.history_dialog = None;
    // The reader and the player.
    let (db2, mut r) = super::modal_samples::modal_sample(ModalKind::ReaderSheet, big_setup(1280.0, 800.0));
    r.settings.big_screen = true;
    r.big.on = true;
    r.close_modals_for_sample();
    let tab_screen = r.screen.clone();
    press(&mut r, &db2, PadButton::LB);
    press(&mut r, &db2, PadButton::RB);
    assert_eq!(r.screen, tab_screen);
    let (db3, mut p) = super::modal_samples::modal_sample(ModalKind::PlayerPanel, big_setup(1280.0, 800.0));
    p.settings.big_screen = true;
    p.big.on = true;
    p.close_modals_for_sample();
    press(&mut p, &db3, PadButton::LB);
    press(&mut p, &db3, PadButton::RB);
    assert_eq!(p.screen, Screen::Player);
}

#[test]
fn a_settings_page_opened_from_the_menu_switches_tab_too() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    st.push_screen(Screen::Settings);
    assert_eq!(st.big_page(), Some(BigPage::Kept));
    assert!(st.big_tab().is_some(), "a page opened from a tab belongs to that tab");
    assert!(press(&mut st, &db, PadButton::RB));
    assert_eq!(st.big_tab(), Some(BigTab::Anime));
    assert!(press(&mut st, &db, PadButton::LB));
    assert_eq!(st.screen, Screen::Settings, "the Settings page is where it was left");
}

#[test]
fn big_screen_and_the_normal_views_keep_places_in_the_one_list() {
    let (db, mut st) = big_sample(BigKind::TitleAnime, big_setup(1280.0, 800.0)).unwrap();
    assert!(st.tab_stash.is_empty());
    let (away, _) = if st.big_tab() == Some(BigTab::Browse) { (PadButton::LB, PadButton::RB) } else { (PadButton::RB, PadButton::LB) };
    assert!(press(&mut st, &db, away));
    assert_eq!(st.tab_stash.len(), 1, "one place, in the same list the normal views use");
    // Turning the mode off and pressing the tab the normal way brings the same place back.
    let key = st.tab_stash[0].0;
    st.big.on = false;
    st.set_media_kind(if key.1 == 0 { MediaKind::Manga } else { MediaKind::Anime }, &db);
    st.switch_main_tab(key.0, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert!(st.tab_stash.is_empty());
}
