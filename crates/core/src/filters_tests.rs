//! Filters on a source's results, as in Mihon: the source lists its filters,
//! the person changes them, and "Filter" searches with them.

use super::*;

const FILTERS: &str = r#"[
  {"type":"header","name":"Pick some"},
  {"type":"select","name":"Status","values":["Any","Ongoing","Completed"],"state":0},
  {"type":"sort","name":"Order by","values":["Popular","Latest"],"index":0,"ascending":false},
  {"type":"text","name":"Author","state":""},
  {"type":"checkbox","name":"Only free","state":false},
  {"type":"group","name":"Genres","filters":[
    {"type":"tristate","name":"Action","state":0},
    {"type":"tristate","name":"Romance","state":0}
  ]}
]"#;

fn browsing() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.sources = vec![SourceInfo { id: 5, name: "Five".into(), lang: "en".into(), ..Default::default() }];
    let src = st.sources[0].clone();
    st.open_source(src);
    st.on_source_feed_loaded(5, 1, vec![], false, None, &db);
    st.cmds.clear();
    (db, st)
}

fn with_sheet() -> (MangaDb, AppState) {
    let (db, mut st) = browsing();
    st.open_source_filters();
    st.on_source_filters_loaded(5, FILTERS);
    st.cmds.clear();
    (db, st)
}

/// Tap the middle of the first row that matches.
fn tap_row(st: &mut AppState, db: &MangaDb, want: impl Fn(&FilterRow) -> bool) {
    let (y, h, _) = st.filter_rows().into_iter().find(|r| want(&r.2)).expect("row on the sheet");
    let sy = st.header_bottom() + y + h * 0.5 - st.scroll_y;
    st.handle_tap(st.width * 0.5, sy, 0, db);
}

fn last_feed(st: &AppState) -> Option<(BrowseFeed, String, String, i32)> {
    st.cmds.iter().rev().find_map(|c| match c {
        AppCmd::FetchSourceFeed { feed, query, filters, page, .. } => Some((*feed, query.clone(), filters.clone(), *page)),
        _ => None,
    })
}

#[test]
fn the_filter_tab_opens_the_sheet_and_asks_the_source() {
    let (_db, mut st) = browsing();
    st.open_source_filters();
    assert_eq!(st.screen, Screen::SourceFilters);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFilters { source_id: 5 })));
}

#[test]
fn a_genre_cycles_include_exclude_ignore() {
    let (db, mut st) = with_sheet();
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Group(5)));
    let action = |r: &FilterRow| matches!(r, FilterRow::Child(5, 0));
    tap_row(&mut st, &db, action);
    assert!(matches!(&st.browse_filters[5], SourceFilter::Group { filters, .. } if matches!(filters[0], SourceFilter::Tristate { state: 1, .. })));
    tap_row(&mut st, &db, action);
    tap_row(&mut st, &db, action);
    assert!(matches!(&st.browse_filters[5], SourceFilter::Group { filters, .. } if matches!(filters[0], SourceFilter::Tristate { state: 0, .. })));
}

#[test]
fn a_choice_list_opens_and_picks_one() {
    let (db, mut st) = with_sheet();
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Item(1)));
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Choice(1, 2)));
    assert!(matches!(st.browse_filters[1], SourceFilter::Select { state: 2, .. }));
    assert!(!st.filter_rows().iter().any(|r| matches!(r.2, FilterRow::Choice(1, _))), "list closes after a pick");
}

#[test]
fn sort_picks_an_order_and_a_second_tap_flips_it() {
    let (db, mut st) = with_sheet();
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Choice(2, 1)));
    assert!(matches!(st.browse_filters[2], SourceFilter::Sort { index: Some(1), ascending: false, .. }));
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Choice(2, 1)));
    assert!(matches!(st.browse_filters[2], SourceFilter::Sort { index: Some(1), ascending: true, .. }));
}

#[test]
fn filter_searches_with_them_and_more_pages_keep_them() {
    let (db, mut st) = with_sheet();
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Item(4)));
    st.apply_source_filters();
    assert_eq!(st.screen, Screen::SourceBrowse);
    let (feed, _, filters, page) = last_feed(&st).unwrap();
    assert_eq!((feed, page), (BrowseFeed::Search, 1));
    assert!(filters.contains(r#""name":"Only free","state":true"#), "{filters}");
    st.on_source_feed_loaded(5, 1, vec![MangaItem { source_id: 5, url: "/a".into(), ..Default::default() }], true, None, &db);
    st.cmds.clear();
    st.load_more_browse();
    assert_eq!(last_feed(&st).unwrap().2, filters, "page 2 asks with the same filters");
}

#[test]
fn reset_brings_back_what_the_source_started_with() {
    let (db, mut st) = with_sheet();
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Item(4)));
    st.reset_source_filters();
    assert!(matches!(st.browse_filters[4], SourceFilter::Checkbox { state: false, .. }));
}

#[test]
fn popular_drops_the_filters() {
    let (db, mut st) = with_sheet();
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Item(4)));
    st.apply_source_filters();
    st.set_browse_feed(BrowseFeed::Popular, String::new());
    assert_eq!(last_feed(&st).unwrap().2, "");
}

#[test]
fn text_asks_for_a_value() {
    let (db, mut st) = with_sheet();
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Item(3)));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_FILTER_TEXT, .. })));
    st.on_prompt_result(PROMPT_FILTER_TEXT, "Oda".into(), &db);
    assert!(matches!(&st.browse_filters[3], SourceFilter::Text { state, .. } if state == "Oda"));
}

#[test]
fn filters_from_another_source_are_not_used() {
    let (_db, mut st) = browsing();
    st.open_source_filters();
    st.on_source_filters_loaded(6, FILTERS);
    assert!(st.browse_filters.is_empty());
}

#[test]
fn reset_asks_the_source_again_for_late_genre_lists() {
    let (_db, mut st) = with_sheet();
    st.reset_source_filters();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFilters { source_id: 5 })));
}
