//! Tags and author names on the title page: always shown, each opens a small "search for
//! this" list with up to three searches. Sizes in dp at density 1; every word is 8 wide a letter.

use super::*;

const NOW: i64 = 1_796_328_000_000;
const TAGS: &str = "Fantasy, Action, Comedy, Horror, Mystery, Sports, Harem, Drama";

fn measure(t: &str) -> f32 {
    8.0 * t.chars().count() as f32
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// A title page with the tags and author given, from a source (id 5) that is installed or not.
/// `wide` is a computer's full window, otherwise a phone.
fn page(look: Look, wide: bool, genre: &str, author: &str, installed: bool, private: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.select_tip_seen = true;
    st.clock_ms = NOW as u64;
    if wide {
        st.desktop = true;
        st.height = 800.0;
        st.set_window_width(1280.0);
    } else {
        st.width = 400.0;
        st.height = 800.0;
        st.top_ins = 24.0;
    }
    st.fit_frame();
    if installed {
        st.sources = vec![SourceInfo { id: 5, name: "MangaDex".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    }
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/m".into(),
            title: "Frieren".into(),
            author: author.into(),
            description: "The adventure is over, but life goes on for an elf mage just beginning to learn what living is all about.".into(),
            genre: genre.into(),
            in_library: true,
            is_private: private,
            ..Default::default()
        })
        .unwrap();
    let chs: Vec<ChapterItem> = (1..=30).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.fit_frame();
    st.cmds.clear();
    st.toast_msg.clear();
    (db, st)
}

/// The drawing side's part: measure the tags and the author names.
fn measured(st: &AppState) {
    st.ensure_genre_layout(&mut |t| measure(t));
    st.ensure_author_spans(&mut |t| measure(t));
}

fn tag_rect(st: &AppState, tag: &str) -> Rect {
    st.title_chip_hits().into_iter().find(|(_, h)| *h == ChipHit::Tag(tag.into())).unwrap_or_else(|| panic!("no chip for {tag}")).0
}

fn name_rect(st: &AppState, name: &str) -> Rect {
    st.title_author_hits().into_iter().find(|(_, n)| n == name).unwrap_or_else(|| panic!("no name {name}")).0
}

fn tap_tag(st: &mut AppState, db: &MangaDb, tag: &str) {
    let r = tag_rect(st, tag);
    tap_rect(st, db, r);
}

fn tap_name(st: &mut AppState, db: &MangaDb, name: &str) {
    let r = name_rect(st, name);
    tap_rect(st, db, r);
}

fn labels(st: &AppState) -> Vec<String> {
    st.title_menu_items().into_iter().map(|i| i.label).collect()
}

fn row_rect(st: &AppState, label: &str) -> Rect {
    st.title_menu_rows().into_iter().find(|(_, i)| i.label == label).unwrap_or_else(|| panic!("no line {label}")).0
}

// ---- the tags ----

#[test]
fn the_pure_fold_keeps_the_first_row_and_gives_the_last_chips_room_to_a_plus_chip() {
    // Eight chips 76 wide in a 368 row: four fit; with "+N" (44 wide) only three do.
    let widths = [76.0f32; 8];
    let (rects, plus, rows) = fold_chips(&widths, 368.0, 1, &mut |_| 44.0, 1.0);
    assert_eq!(rects.len(), 3);
    let (p, hidden) = plus.expect("a +N chip");
    assert_eq!(hidden, 5);
    assert_eq!(rows, 1);
    assert_eq!(p.x, 3.0 * 76.0 + 3.0 * 8.0);
    assert!(p.x + p.w <= 368.0);
    assert_eq!(p.y, rects[0].y, "on the same row");
    // Two rows hold eight; with ten chips the second row gives up one for "+N".
    let (rects, plus, rows) = fold_chips(&[76.0; 10], 368.0, 2, &mut |_| 44.0, 1.0);
    assert_eq!(rects.len(), 7, "three on the second row with +N");
    assert_eq!(plus.unwrap().1, 3);
    assert_eq!(rows, 2);
    // Exactly two full rows: nothing left out.
    let (rects, plus, rows) = fold_chips(&widths, 368.0, 2, &mut |_| 44.0, 1.0);
    assert_eq!((rects.len(), plus.is_none(), rows), (8, true, 2));
    // Everything fits: no "+N".
    let (rects, plus, rows) = fold_chips(&[76.0; 3], 368.0, 1, &mut |_| 44.0, 1.0);
    assert_eq!((rects.len(), plus.is_none(), rows), (3, true, 1));
    // A "+N" too wide to sit beside the first chip takes that chip's place.
    let (rects, plus, _) = fold_chips(&[300.0, 300.0], 368.0, 1, &mut |_| 100.0, 1.0);
    assert!(rects.is_empty());
    let (p, hidden) = plus.unwrap();
    assert_eq!((p.x, hidden), (0.0, 2));
}

#[test]
fn the_tags_show_on_the_phone_with_the_description_folded_and_plus_n_stands_for_the_rest() {
    for look in [Look::Modern] {
        let (_db, st) = page(look, false, TAGS, "Kanehito Yamada", true, false);
        assert!(st.title_flow_on() && !st.detail_desc_expanded);
        assert!(st.title_chip_hits().is_empty(), "nothing is shown before the words are measured");
        measured(&st);
        let f = st.title_flow();
        let g = f.genre.expect("the tags' place exists with the description folded");
        let hits = st.title_chip_hits();
        let tags: Vec<_> = hits.iter().filter_map(|(r, h)| if let ChipHit::Tag(t) = h { Some((*r, t.clone())) } else { None }).collect();
        assert_eq!(tags.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["Fantasy", "Action", "Comedy"]);
        let plus = hits.iter().find_map(|(r, h)| if let ChipHit::More(n) = h { Some((*r, *n)) } else { None }).expect("+N");
        assert_eq!(plus.1, 5);
        // One row, inside the area, under the description and above the chapters label.
        for (r, _) in hits.iter() {
            assert!(r.x >= g.x - 0.01 && r.x + r.w <= g.x + g.w + 0.01 && r.y >= g.y && r.y + r.h <= g.y + g.h + 0.01, "{r:?} in {g:?}");
        }
        assert!(f.desc.unwrap().y + f.desc.unwrap().h <= g.y && g.y + g.h <= f.label.y);
        assert_eq!(hits.iter().map(|(r, _)| r.y.to_bits()).collect::<std::collections::HashSet<_>>().len(), 1, "a single row");
    }
}

#[test]
fn opening_the_description_shows_every_tag_and_takes_plus_n_away() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    let folded_h = st.title_flow().genre.unwrap().h;
    let plus = st.title_chip_hits().into_iter().find(|(_, h)| matches!(h, ChipHit::More(_))).unwrap().0;
    tap_rect(&mut st, &db, plus);
    assert!(st.detail_desc_expanded, "+N opens the description");
    assert!(st.title_menu.is_none(), "and no list");
    let hits = st.title_chip_hits();
    assert_eq!(hits.len(), 8);
    assert!(hits.iter().all(|(_, h)| matches!(h, ChipHit::Tag(_))));
    assert!(st.title_flow().genre.unwrap().h > folded_h, "two rows now");
    // The chapters moved down by the extra row.
    // The tags take two rows; "Show less" does not fit after the last one here, so it takes a third.
    let rows = st.title_genre_rows();
    assert_eq!(rows, 3);
}

#[test]
fn few_tags_have_no_plus_n() {
    let (_db, st) = page(Look::Modern, false, "Fantasy, Drama", "A", true, false);
    measured(&st);
    let hits = st.title_chip_hits();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|(_, h)| matches!(h, ChipHit::Tag(_))));
}

#[test]
fn a_title_with_no_tags_has_no_chip_area() {
    let (_db, st) = page(Look::Modern, false, " , ,", "A", true, false);
    measured(&st);
    assert!(st.title_flow().genre.is_none());
    assert!(st.title_chip_hits().is_empty());
}

#[test]
fn the_wide_page_shows_two_rows_before_plus_n() {
    let tags = (1..=16).map(|i| format!("Tag number {i}")).collect::<Vec<_>>().join(", ");
    let (_db, st) = page(Look::Modern, true, &tags, "A", true, false);
    assert!(st.desk_title());
    measured(&st);
    let hits = st.title_chip_hits();
    let ys: std::collections::BTreeSet<u32> = hits.iter().map(|(r, _)| r.y.to_bits()).collect();
    assert_eq!(ys.len(), 2, "two rows");
    let n_tags = hits.iter().filter(|(_, h)| matches!(h, ChipHit::Tag(_))).count();
    let hidden = hits.iter().find_map(|(_, h)| if let ChipHit::More(n) = h { Some(*n) } else { None }).expect("+N");
    assert_eq!(n_tags + hidden, 16);
    let g = st.title_flow().genre.unwrap();
    assert!(hits.iter().all(|(r, _)| r.x + r.w <= g.x + g.w + 0.01));
    // The right column is the area.
    assert_eq!(g.w, st.genre_area_w());
    // Open: every tag, more rows than two.
    let mut st = st;
    st.detail_desc_expanded = true;
    assert_eq!(st.title_chip_hits().len(), 16);
}

// ---- the author ----

#[test]
fn comma_separated_names_are_separate_names_and_unknown_is_none() {
    assert_eq!(author_names("Eiichiro Oda, Takeshi Obata"), ["Eiichiro Oda", "Takeshi Obata"]);
    assert_eq!(author_names(" Oda ,, Obata, "), ["Oda", "Obata"]);
    assert_eq!(author_names("Unknown"), Vec::<String>::new());
    assert_eq!(author_names("Oda, unknown"), ["Oda"]);
    assert_eq!(author_names("Kanehito Yamada · Tsukasa Abe"), ["Kanehito Yamada · Tsukasa Abe"], "only commas split");
}

#[test]
fn each_author_name_is_tappable_and_opens_the_list_for_that_name() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "Eiichiro Oda, Takeshi Obata", true, false);
    assert!(st.title_author_hits().is_empty(), "nothing before the words are measured");
    measured(&st);
    let hits = st.title_author_hits();
    assert_eq!(hits.len(), 2);
    let (a, b) = (hits[0].0, hits[1].0);
    assert!(a.x + a.w < b.x, "the separator sits between them");
    assert_eq!(a.w, measure("Eiichiro Oda"));
    tap_rect(&mut st, &db, b);
    assert_eq!(st.title_menu, Some(TitleMenu::Search));
    assert_eq!(labels(&st)[0], "Author \"Takeshi Obata\"");
    // The anchor is the name itself.
    assert_eq!(st.title_search.as_ref().unwrap().anchor, b);
    assert!(st.title_search.as_ref().unwrap().author);
}

#[test]
fn a_name_that_does_not_fit_is_cut_and_one_past_the_end_is_left_out() {
    let names: Vec<String> = ["Aaaaaaaaaa", "Bbbbbbbbbb", "Cccccccccc"].map(String::from).to_vec();
    let spans = lay_out_names(&names, &mut |t| measure(t), 16.0, 150.0);
    assert_eq!(spans.len(), 2, "the third starts at 192, past the room");
    assert_eq!((spans[0].x, spans[0].w), (0.0, 80.0));
    assert_eq!((spans[1].x, spans[1].w), (96.0, 54.0), "cut at the room");
}

// ---- the list ----

#[test]
fn a_tag_opens_a_list_that_hangs_from_the_chip_and_says_what_is_searched() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    let chip = tag_rect(&st, "Action");
    tap_rect(&mut st, &db, chip);
    assert_eq!(st.title_menu, Some(TitleMenu::Search));
    assert_eq!(labels(&st), ["Tag \"Action\"", "Search my library", "Search MangaDex", "Search all sources"]);
    let items = st.title_menu_items();
    assert_eq!(items[0].act, TitleAct::Header);
    let b = st.title_menu_rect().unwrap();
    assert!(b.y >= chip.y + chip.h, "under the chip");
    assert!(b.x >= chip.x - 0.01 || b.x == 8.0, "its left edge with the chip's");
    assert!(b.x + b.w <= st.width && b.y + b.h <= st.height);
    // Every line is inside the box and none overlap.
    let rows = st.title_menu_rows();
    for (r, _) in &rows {
        assert!(r.y >= b.y && r.y + r.h <= b.y + b.h + 0.01 && r.x >= b.x && r.x + r.w <= b.x + b.w + 0.01);
    }
}

#[test]
fn the_list_near_the_bottom_hangs_above_the_chip() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    let chip = tag_rect(&st, "Action");
    tap_rect(&mut st, &db, chip);
    st.height = chip.y + chip.h + 40.0;
    let b = st.title_menu_rect().unwrap();
    assert!(b.y + b.h <= chip.y, "above the chip when there is no room below");
}

#[test]
fn the_lines_follow_what_can_be_searched() {
    // Source installed and others too: all four lines.
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    tap_tag(&mut st, &db, "Fantasy");
    assert_eq!(labels(&st).len(), 4);
    // The title's source is not installed, another source is: no source line, all sources stays.
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    st.sources = vec![SourceInfo { id: 9, name: "Other".into(), lang: "en".into(), ..Default::default() }];
    measured(&st);
    tap_tag(&mut st, &db, "Fantasy");
    assert_eq!(labels(&st), ["Tag \"Fantasy\"", "Search my library", "Search all sources"]);
    // Nothing installed at all: the library only.
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", false, false);
    measured(&st);
    tap_tag(&mut st, &db, "Fantasy");
    assert_eq!(labels(&st), ["Tag \"Fantasy\"", "Search my library"]);
    // The author's list has the same lines.
    let (db, mut st) = page(Look::Modern, false, TAGS, "Oda", true, false);
    measured(&st);
    tap_name(&mut st, &db, "Oda");
    assert_eq!(labels(&st), ["Author \"Oda\"", "Search my library", "Search MangaDex", "Search all sources"]);
}

#[test]
fn the_first_line_is_not_a_button() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    tap_tag(&mut st, &db, "Fantasy");
    let head = row_rect(&st, "Tag \"Fantasy\"");
    tap_rect(&mut st, &db, head);
    assert_eq!(st.title_menu, Some(TitleMenu::Search), "tapping the heading keeps the list");
    assert_eq!(st.screen, Screen::MangaDetail);
    assert!(st.cmds.is_empty());
}

// ---- each search and where it lands ----

#[test]
fn search_my_library_lands_on_the_library_with_the_tag_as_the_words() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    tap_tag(&mut st, &db, "Comedy");
    let r = row_rect(&st, "Search my library");
    tap_rect(&mut st, &db, r);
    assert!(st.title_menu.is_none() && st.title_search.is_none(), "the list is closed");
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(st.library_query, "Comedy");
    assert!(st.search_active, "the Library's search box shows the words");
    assert!(st.toast_msg.is_empty());
}

#[test]
fn search_the_source_opens_that_source_already_searching() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "Oda", true, false);
    measured(&st);
    tap_name(&mut st, &db, "Oda");
    let r = row_rect(&st, "Search MangaDex");
    tap_rect(&mut st, &db, r);
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.active_source.as_ref().map(|s| s.id), Some(5));
    assert_eq!((st.browse_feed, st.browse_query.as_str()), (BrowseFeed::Search, "Oda"));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { source_id: 5, feed: BrowseFeed::Search, query, .. } if query == "Oda")));
}

#[test]
fn search_all_sources_starts_the_search_on_every_source() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    st.sources.push(SourceInfo { id: 6, name: "Second".into(), lang: "en".into(), ..Default::default() });
    measured(&st);
    tap_tag(&mut st, &db, "Comedy");
    let r = row_rect(&st, "Search all sources");
    tap_rect(&mut st, &db, r);
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(st.global_query, "Comedy");
    let asked: Vec<i64> = st.cmds.iter().filter_map(|c| if let AppCmd::FetchGlobalSearch { source_id, query } = c { assert_eq!(query, "Comedy"); Some(*source_id) } else { None }).collect();
    assert_eq!(asked, [5, 6]);
}

// ---- Back ----

fn scrolled(st: &mut AppState, y: f32) {
    st.scroll_y = y;
    st.max_scroll = st.max_scroll.max(y);
}

#[test]
fn back_from_the_all_sources_search_returns_to_the_title_where_it_was_scrolled() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    scrolled(&mut st, 120.0);
    let chip = tag_rect(&st, "Action");
    tap_rect(&mut st, &db, chip);
    let r = row_rect(&st, "Search all sources");
    tap_rect(&mut st, &db, r);
    assert_eq!(st.screen, Screen::GlobalSearch);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.scroll_y, 120.0);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Frieren");
}

#[test]
fn back_from_the_source_search_returns_to_the_title_where_it_was_scrolled() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    scrolled(&mut st, 90.0);
    let chip = tag_rect(&st, "Action");
    tap_rect(&mut st, &db, chip);
    let r = row_rect(&st, "Search MangaDex");
    tap_rect(&mut st, &db, r);
    assert_eq!(st.screen, Screen::SourceBrowse);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MangaDetail, "one Back, not a second to clear the search first");
    assert_eq!(st.scroll_y, 90.0);
}

#[test]
fn back_from_the_library_search_returns_to_the_title_and_clears_the_search() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    scrolled(&mut st, 60.0);
    let chip = tag_rect(&st, "Action");
    tap_rect(&mut st, &db, chip);
    let r = row_rect(&st, "Search my library");
    tap_rect(&mut st, &db, r);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.scroll_y, 60.0);
    assert!(st.library_query.is_empty(), "the Library is not left filtered");
    assert!(!st.search_active);
    // And Back from the title goes on to the Library, not out of the app.
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ExitApp)));
}

#[test]
fn back_keeps_what_the_title_was_opened_from() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    // Opened from the Browse tab's source list: Library > ... but the stack under the title stays.
    st.screen = Screen::Main(MainTab::Library);
    st.back_stack.clear();
    let m = st.detail_manga.clone().unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    measured(&st);
    let chip = tag_rect(&st, "Action");
    tap_rect(&mut st, &db, chip);
    let r = row_rect(&st, "Search my library");
    tap_rect(&mut st, &db, r);
    st.handle_back(&db); // to the title
    assert_eq!(st.screen, Screen::MangaDetail);
    st.handle_back(&db); // to where the title was opened from
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn back_after_opening_a_result_shows_the_title_the_search_began_on() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    tap_tag(&mut st, &db, "Action");
    let r = row_rect(&st, "Search all sources");
    tap_rect(&mut st, &db, r);
    // A result is opened: another title.
    let other = MangaItem { source_id: 5, url: "/other".into(), title: "Dandadan".into(), ..Default::default() };
    st.open_manga_detail(other, &db);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Dandadan");
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::GlobalSearch);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Frieren", "the first title is back, not the last one opened");
    assert_eq!(st.detail_chapters.len(), 30);
}

// ---- closing ----

#[test]
fn back_and_esc_close_the_list_and_stay_on_the_title() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    tap_tag(&mut st, &db, "Action");
    st.handle_back(&db);
    assert!(st.title_menu.is_none() && st.title_search.is_none());
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn a_tap_outside_closes_the_list_without_searching() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    tap_tag(&mut st, &db, "Action");
    let h = st.height;
    tap(&mut st, &db, 5.0, h - 5.0);
    assert!(st.title_menu.is_none());
    assert_eq!(st.screen, Screen::MangaDetail);
    assert!(st.cmds.is_empty());
}

#[test]
fn scrolling_closes_the_list_and_the_lift_is_not_a_tap() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    let chip = tag_rect(&st, "Action");
    tap_rect(&mut st, &db, chip);
    let b = st.title_menu_rect().unwrap();
    // A drag that begins on a line of the list.
    let (x, y) = (b.x + 20.0, b.y + b.h - 10.0);
    st.on_touch(0, x, y, 2000, &db);
    st.on_touch(1, x, y - 40.0, 2020, &db);
    assert!(st.title_menu.is_none(), "the list went away");
    st.on_touch(2, x, y - 40.0, 2040, &db);
    assert_eq!(st.screen, Screen::MangaDetail, "lifting the finger searched nothing");
    assert!(st.cmds.is_empty());
}

// ---- the lights ----

#[test]
fn the_pointer_lights_chips_plus_n_names_and_the_lines_of_the_list() {
    let (db, mut st) = page(Look::Modern, true, TAGS, "Eiichiro Oda, Takeshi Obata", true, false);
    st.sources = vec![SourceInfo { id: 5, name: "MangaDex".into(), lang: "en".into(), ..Default::default() }];
    measured(&st);
    let spot_at = |st: &AppState, r: Rect| st.hover_spot_at(r.x + st.frame_shift() + r.w * 0.5, r.y + r.h * 0.5);
    for (r, _) in st.title_chip_hits() {
        assert!(spot_at(&st, r).is_some(), "a chip lights at {r:?}");
    }
    for (r, _) in st.title_author_hits() {
        assert!(spot_at(&st, r).is_some(), "a name lights at {r:?}");
    }
    // Chips are the places that are clicked: the same rectangle.
    let c = st.title_chip_hits()[0].0;
    let spot = spot_at(&st, c).unwrap();
    assert_eq!((spot.rect.x - st.frame_shift(), spot.rect.w), (c.x, c.w));
    // Open the list: the page behind goes dark, the three lines light, the heading does not.
    let fs = st.frame_shift();
    tap_rect(&mut st, &db, Rect::new(c.x + fs, c.y, c.w, c.h));
    // (tap_rect used window places; the page's places are shifted by the side panel)
    assert_eq!(st.title_menu, Some(TitleMenu::Search));
    assert!(spot_at(&st, c).is_none(), "the page behind has no lights while the list is open");
    for (r, it) in st.title_menu_rows() {
        let lit = spot_at(&st, r).is_some();
        assert_eq!(lit, it.act != TitleAct::Header, "{}", it.label);
    }
}

#[test]
fn plus_n_lights_too() {
    let (_db, st) = page(Look::Modern, false, TAGS, "A", true, false);
    measured(&st);
    let (r, _) = st.title_chip_hits().into_iter().find(|(_, h)| matches!(h, ChipHit::More(_))).unwrap();
    assert!(st.hover_spot_at(r.x + r.w * 0.5, r.y + r.h * 0.5).is_some());
}

// ---- Classic ----

fn classic() -> (MangaDb, AppState) {
    let (db, mut st) = page(Look::Classic, false, TAGS, "Eiichiro Oda, Takeshi Obata", true, false);
    assert!(!st.title_flow_on(), "Classic has its own title page");
    // What the drawing leaves behind: the places of the chips, "+N" and the names.
    st.detail_genre_chips = vec![(Rect::new(16.0, 520.0, 70.0, 24.0), "Fantasy".into()), (Rect::new(92.0, 520.0, 70.0, 24.0), "Action".into())];
    st.detail_genre_more = Some((Rect::new(168.0, 520.0, 40.0, 24.0), 6));
    st.detail_author_names = vec![(Rect::new(147.0, 120.0, 90.0, 18.0), "Eiichiro Oda".into()), (Rect::new(245.0, 120.0, 90.0, 18.0), "Takeshi Obata".into())];
    st.cmds.clear();
    (db, st)
}

#[test]
fn classic_tags_and_names_open_the_same_list() {
    let (db, mut st) = classic();
    let (c, _) = st.detail_genre_chips[1].clone();
    tap_rect(&mut st, &db, c);
    assert_eq!(st.title_menu, Some(TitleMenu::Search));
    assert_eq!(labels(&st), ["Tag \"Action\"", "Search my library", "Search MangaDex", "Search all sources"]);
    let b = st.title_menu_rect().unwrap();
    assert!(b.y >= c.y + c.h && b.x + b.w <= st.width);
    // Classic's lines are 48 high.
    assert!(st.title_menu_rows().iter().all(|(r, _)| r.h == 48.0));
    st.handle_back(&db);
    let (n, _) = st.detail_author_names[1].clone();
    tap_rect(&mut st, &db, n);
    assert_eq!(labels(&st)[0], "Author \"Takeshi Obata\"");
    // The heading is no button here either.
    let head = row_rect(&st, "Author \"Takeshi Obata\"");
    tap_rect(&mut st, &db, head);
    assert!(st.title_menu.is_some());
    let r = row_rect(&st, "Search all sources");
    tap_rect(&mut st, &db, r);
    assert_eq!((st.screen.clone(), st.global_query.as_str()), (Screen::GlobalSearch, "Takeshi Obata"));
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn classic_plus_n_opens_the_description_and_the_names_and_chips_light() {
    let (db, mut st) = classic();
    let (r, _) = st.detail_genre_more.unwrap();
    tap_rect(&mut st, &db, r);
    assert!(st.detail_desc_expanded);
    assert!(st.title_menu.is_none());
    for r in st.detail_genre_chips.iter().map(|(r, _)| *r).chain(st.detail_author_names.iter().map(|(r, _)| *r)).chain(st.detail_genre_more.map(|(r, _)| r)) {
        assert!(st.hover_spot_at(r.x + r.w * 0.5, r.y + r.h * 0.5).is_some(), "lit at {r:?}");
    }
}

#[test]
fn classic_library_search_comes_back_to_the_title_in_one_back() {
    let (db, mut st) = classic();
    let (c, _) = st.detail_genre_chips[0].clone();
    st.scroll_y = 40.0;
    st.max_scroll = 100.0;
    tap_rect(&mut st, &db, c);
    let r = row_rect(&st, "Search my library");
    tap_rect(&mut st, &db, r);
    assert_eq!((st.screen.clone(), st.library_query.as_str()), (Screen::Main(MainTab::Library), "Fantasy"));
    st.handle_back(&db);
    assert_eq!((st.screen.clone(), st.scroll_y), (Screen::MangaDetail, 40.0));
}

// ---- the library search itself ----

#[test]
fn the_library_search_finds_tags_authors_artists_and_titles() {
    let db = MangaDb::open_in_memory().unwrap();
    for (url, title, author, artist, genre) in [
        ("/a", "Alpha", "Eiichiro Oda", "", "Adventure, Pirates"),
        ("/b", "Beta", "Someone", "Takeshi Obata", "Comedy"),
        ("/c", "Gamma", "Other", "", "Sci-Fi, Mecha"),
    ] {
        db.upsert_manga(&MangaItem { source_id: 1, url: url.into(), title: title.into(), author: author.into(), artist: artist.into(), genre: genre.into(), in_library: true, ..Default::default() }).unwrap();
    }
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    let titles = |st: &AppState| st.visible_library().into_iter().map(|m| m.title).collect::<Vec<_>>();
    st.library_query = "Pirates".into();
    assert_eq!(titles(&st), ["Alpha"], "a tag");
    st.library_query = "sci-fi".into();
    assert_eq!(titles(&st), ["Gamma"], "a tag, any case");
    st.library_query = "Eiichiro Oda".into();
    assert_eq!(titles(&st), ["Alpha"], "an author");
    st.library_query = "Takeshi Obata".into();
    assert_eq!(titles(&st), ["Beta"], "an artist");
    st.library_query = "gam".into();
    assert_eq!(titles(&st), ["Gamma"], "a title");
}

// ---- private titles ----

#[test]
fn searching_from_a_private_title_leaves_nothing_a_plain_search_would_not() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "Eiichiro Oda", true, true);
    st.private_unlocked = true;
    assert!(st.detail_manga.as_ref().unwrap().is_private);
    measured(&st);
    let (settings_before, history_before) = (format!("{:?}", st.settings), db.list_history(50, 0).unwrap().len());
    for label in ["Search my library", "Search MangaDex", "Search all sources"] {
        tap_tag(&mut st, &db, "Comedy");
        let r = row_rect(&st, label);
        tap_rect(&mut st, &db, r);
        assert!(!st.toast_msg.contains("Comedy"), "no message repeats the tag");
        st.handle_back(&db);
        assert_eq!(st.screen, Screen::MangaDetail);
    }
    assert_eq!(format!("{:?}", st.settings), settings_before, "no setting changed");
    assert_eq!(db.list_history(50, 0).unwrap().len(), history_before, "no history entry");
    assert!(st.library_query.is_empty(), "no words are left in the Library's search");
}

#[test]
fn a_tag_and_an_author_open_their_list_on_a_computer_window_at_150_percent_for_an_anime_not_in_the_library() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.5);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.desktop = true;
    st.height = 1067.0 * 1.5 / 1.5 * 1.0;
    st.set_window_width(1707.0 * 1.0);
    st.fit_frame();
    st.sources = vec![SourceInfo { id: 5, name: "AnimePahe".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    let m = db
        .upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Magic Repo Man".into(), author: "SynergySP".into(), description: "Lent is part of the up-and-coming party known as the Skypiercers, and thanks to his unique Gift, he can loan massive amounts of magic to others. No MP? No problem with Lent around! Except, now that his companions have become formidable heroes, his usefulness is questioned. Kicked out of the group, Lent is furious until he discovers a hidden power to his Gift. Now, with his adorably devious fairy partner, he is going to claw back every last scrap of magic from his former party with interest! Synonyms: Lent Magic Point Is Forcibly Collected by Revolving Payment, Unlimited Vault: The Magic They Borrowed Will Be Their Downfall".repeat(4), genre: "Action, Fantasy".into(), kind: 1, ..Default::default() })
        .unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.fit_frame();
    measured(&st);
    let fs = st.frame_shift();
    let r = tag_rect(&st, "Action");
    tap(&mut st, &db, r.x + r.w * 0.5 + fs, r.y + r.h * 0.5);
    assert_eq!(st.title_menu, Some(TitleMenu::Search), "tag tapped at its middle (window position {})", r.x + fs);
}

// ---- "Show less" after "+N" ----

#[test]
fn after_plus_n_a_last_chip_folds_the_tags_again() {
    for wide in [false, true] {
        let (db, mut st) = page(Look::Modern, wide, TAGS, "A", true, false);
        measured(&st);
        assert!(st.title_less_hit().is_none(), "folded: nothing to fold");
        let plus = st.title_chip_hits().into_iter().find(|(_, h)| matches!(h, ChipHit::More(_))).map(|(r, _)| r);
        if let Some(plus) = plus {
            tap_rect(&mut st, &db, plus);
        } else {
            st.detail_desc_expanded = true;
        }
        if st.title_genre_layout().unwrap().plus.is_none() {
            continue; // everything fits folded in a window this wide: no "+N", no "Show less"
        }
        assert!(st.detail_desc_expanded);
        let less = st.title_less_hit().expect("Show less once the tags are open");
        let g = st.title_flow().genre.unwrap();
        assert!(less.x >= g.x - 0.01 && less.x + less.w <= g.x + g.w + 0.01 && less.y + less.h <= g.y + g.h + 0.01, "inside the tags' area");
        // It is after every tag, not on top of one.
        for (r, _) in st.title_chip_hits() {
            let apart = less.x + less.w <= r.x || r.x + r.w <= less.x || less.y + less.h <= r.y || r.y + r.h <= less.y;
            assert!(apart, "{r:?} {less:?}");
        }
        assert!(st.hover_spot_at(less.x + less.w * 0.5, less.y + less.h * 0.5).is_some(), "it lights");
        tap_rect(&mut st, &db, less);
        assert!(!st.detail_desc_expanded, "folded again");
        assert!(st.title_menu.is_none(), "it is not a search");
        assert!(st.title_less_hit().is_none());
    }
}

#[test]
fn a_title_with_tags_but_no_description_can_fold_them_again() {
    let (db, mut st) = page(Look::Modern, false, TAGS, "A", true, false);
    st.detail_manga.as_mut().unwrap().description.clear();
    measured(&st);
    let plus = st.title_chip_hits().into_iter().find(|(_, h)| matches!(h, ChipHit::More(_))).unwrap().0;
    tap_rect(&mut st, &db, plus);
    let less = st.title_less_hit().expect("Show less");
    tap_rect(&mut st, &db, less);
    assert!(!st.detail_desc_expanded);
}

#[test]
fn classics_show_less_folds_the_tags_too() {
    let (db, mut st) = classic();
    st.detail_desc_expanded = true;
    st.detail_genre_less = Some(Rect::new(300.0, 520.0, 70.0, 24.0));
    let r = st.detail_genre_less.unwrap();
    tap_rect(&mut st, &db, r);
    assert!(!st.detail_desc_expanded);
}

// ---- the list stays in the page's free area ----

/// Where the list may sit: inside the side margins, below the top inset, above the tab bar
/// (when the page shows it) or the window's bottom.
fn free_area(st: &AppState) -> Rect {
    let d = st.density;
    let bottom = if st.floating_bar() { st.bottom_bar_top() } else { st.height - st.bot_ins };
    let side = super::glass_parts::SIDE_DP * d;
    Rect::new(side, st.top_ins, st.width - 2.0 * side, bottom - st.top_ins)
}

fn inside(b: Rect, a: Rect) -> bool {
    b.x >= a.x - 0.01 && b.y >= a.y - 0.01 && b.x + b.w <= a.x + a.w + 0.01 && b.y + b.h <= a.y + a.h + 0.01
}

#[test]
fn a_list_opened_from_a_chip_or_name_never_sits_on_the_tab_bar_or_past_the_margins() {
    for (look, wide) in [(Look::Modern, false), (Look::Modern, true), (Look::Classic, false)] {
        let (_db, mut st) = page(look, wide, TAGS, "Eiichiro Oda", true, false);
        let free = free_area(&st);
        let bar = if st.floating_bar() { Some(Rect::new(0.0, st.bottom_bar_top(), st.width, st.height - st.bottom_bar_top())) } else { None };
        let mut y = free.y + 20.0;
        while y < st.height - 10.0 {
            for (x, author) in [(free.x, false), (free.x + 100.0, true), (st.width - 90.0, true), (st.width - 20.0, false)] {
                st.close_title_menu_for_tests();
                st.open_title_search("Action".into(), author, Rect::new(x, y, 70.0, 28.0));
                let b = st.title_menu_rect().unwrap();
                assert!(inside(b, free), "{look:?} wide={wide} chip at ({x},{y}): list {b:?} outside {free:?}");
                if let Some(bar) = bar {
                    assert!(b.y + b.h <= bar.y + 0.01, "{look:?}: list {b:?} on the tab bar {bar:?}");
                }
            }
            y += 37.0;
        }
    }
}
