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

#[test]
fn source_feed_row_stays_reachable_during_search() {
    for look in [Look::Classic, Look::Modern] {
        for (width, desktop, top, bottom) in [(320.0, false, 0.0, 0.0), (390.0, false, 47.0, 34.0), (1280.0, true, 0.0, 0.0), (1920.0, true, 0.0, 0.0)] {
            for (kind, reduced, submitted) in [(0, false, false), (1, false, true), (0, true, true), (1, true, false)] {
                let (db, mut st) = browsing();
                st.density = 1.0;
                st.width = width;
                st.height = 844.0;
                st.desktop = desktop;
                st.top_ins = top;
                st.bot_ins = bottom;
                st.settings.look = look;
                st.set_system_reduced(reduced);
                st.active_source.as_mut().unwrap().kind = kind;
                st.active_source.as_mut().unwrap().supports_latest = true;
                st.fit_frame();
                st.open_inline_search(String::new(), "Search source...");
                st.on_inline_search_changed("adventure".into());
                if submitted {
                    st.on_inline_search_submit("adventure".into());
                }
                assert!(!st.browse_feed_selected(BrowseFeed::Popular));
                assert!(!st.browse_feed_selected(BrowseFeed::Latest));
                let (popular, latest, filters) = st.browse_bar_parts();
                let field = st.inline_field_rect().unwrap_or(Rect::new(st.content_left(), top + 4.0, st.content_width(), 46.0));
                for rect in [popular, latest, filters] {
                    assert!(rect.w > 0.0 && rect.y >= field.y + field.h);
                    assert!(rect.y + rect.h <= st.header_bottom() + st.browse_bar_h());
                    assert!(st.hover_spots().iter().any(|s| s.rect == rect), "the row is focusable while typing");
                }
                let spots = st.hover_spots();
                let order: Vec<_> = [popular, latest, filters].into_iter().map(|r| spots.iter().position(|s| s.rect == r).unwrap()).collect();
                assert!(order.windows(2).all(|pair| pair[0] < pair[1]));
                assert_eq!(popular.x, st.content_left() + 16.0);
                assert!((filters.x + filters.w - (st.content_left() + st.content_width() - 16.0)).abs() < 0.001);
                assert_eq!(popular.w, latest.w);
                assert_eq!(popular.w, filters.w);
                assert!((popular.x + popular.w - latest.x).abs() < 0.001);
                assert!((latest.x + latest.w - filters.x).abs() < 0.001);
                st.handle_tap(filters.x + filters.w * 0.5, filters.y + filters.h * 0.5, 0, &db);
                assert_eq!(st.screen, Screen::SourceFilters);
                st.on_source_filters_loaded(5, FILTERS);
                tap_row(&mut st, &db, |r| matches!(r, FilterRow::Choice(2, 1)));
                st.apply_source_filters();
                assert_eq!(st.screen, Screen::SourceBrowse);
                assert_eq!(st.browse_query, "adventure");
                assert!(st.search_active);
                assert!(!st.browse_feed_selected(BrowseFeed::Popular));
                assert!(!st.browse_feed_selected(BrowseFeed::Latest));
                assert!(st.filters_changed());
                let (feed, query, filters, _) = last_feed(&st).unwrap();
                assert_eq!((feed, query.as_str()), (BrowseFeed::Search, "adventure"));
                let sent: Vec<SourceFilter> = serde_json::from_str(&filters).unwrap();
                assert!(matches!(sent[2], SourceFilter::Sort { index: Some(1), .. }));
                for (rect, feed) in [(latest, BrowseFeed::Latest), (popular, BrowseFeed::Popular)] {
                    st.cmds.clear();
                    st.handle_tap(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, 0, &db);
                    assert_eq!(st.browse_feed, feed);
                    assert!(st.browse_feed_selected(feed));
                    assert!(st.browse_query.is_empty());
                    assert!(!st.search_active);
                    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFilters { .. })));
                    assert_eq!(st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchSourceFeed { .. })).count(), 1);
                }
                st.active_source.as_mut().unwrap().supports_latest = false;
                let (popular, latest, filter) = st.browse_bar_parts();
                assert_eq!(latest.w, 0.0);
                assert_eq!(popular.w, filter.w);
                assert_eq!(popular.x + popular.w, filter.x);
                assert!(!st.hover_spots().iter().any(|s| s.tip == "Latest"));
            }
        }
    }
}

#[test]
fn source_filter_mark_compares_applied_values_with_source_defaults() {
    let (db, mut st) = with_sheet();
    st.apply_source_filters();
    assert!(!st.filters_changed());
    st.open_source_filters();
    tap_row(&mut st, &db, |r| matches!(r, FilterRow::Choice(2, 1)));
    st.apply_source_filters();
    assert!(st.filters_changed());
    st.open_source_filters();
    st.reset_source_filters();
    st.apply_source_filters();
    assert!(!st.filters_changed());
}

#[test]
fn desktop_feed_row_keyboard_focus_reaches_filters_with_the_query_kept() {
    for look in [Look::Classic, Look::Modern] {
        for supported in [false, true] {
            let (db, mut st) = browsing();
            st.desktop = true;
            st.settings.look = look;
            st.active_source.as_mut().unwrap().supports_latest = supported;
            st.open_inline_search(String::new(), "Search source...");
            st.on_inline_search_changed("adventure".into());
            assert!(st.source_feed_key(FeedRowKey::Previous, &db));
            assert_eq!(st.source_feed_focus_rect(), Some(st.browse_bar_parts().2));
            assert!(st.source_feed_key(FeedRowKey::Activate, &db));
            assert_eq!(st.screen, Screen::SourceFilters);
            st.on_source_filters_loaded(5, FILTERS);
            st.apply_source_filters();
            assert_eq!(st.browse_query, "adventure");
            let (popular, latest, filters) = st.browse_bar_parts();
            for rect in [Some(popular), supported.then_some(latest), Some(filters)].into_iter().flatten() {
                assert!(st.source_feed_key(FeedRowKey::Next, &db));
                assert_eq!(st.source_feed_focus_rect(), Some(rect));
            }
            assert!(st.source_feed_key(FeedRowKey::Next, &db));
            assert_eq!(st.source_feed_focus_rect(), None);
        }
    }
}

#[test]
fn desktop_controller_reaches_each_feed_segment_during_search() {
    for look in [Look::Classic, Look::Modern] {
        for supported in [false, true] {
            let (db, mut st) = browsing();
            st.desktop = true;
            st.settings.look = look;
            st.active_source.as_mut().unwrap().supports_latest = supported;
            st.big_note_input(false, &db);
            st.open_inline_search(String::new(), "Search source...");
            st.on_inline_search_changed("adventure".into());
            let (popular, latest, filter) = st.browse_bar_parts();
            for rect in [Some(popular), supported.then_some(latest), Some(filter)].into_iter().flatten() {
                let button = PadButton::Pad(Dir::Right);
                assert!(st.big_input(PadEvent::Down(button), 0, &db));
                st.big_input(PadEvent::Up(button), 0, &db);
                assert_eq!(st.source_feed_focus_rect(), Some(rect));
            }
            assert!(st.big_input(PadEvent::Down(PadButton::A), 0, &db));
            assert_eq!(st.screen, Screen::SourceFilters);
            st.on_source_filters_loaded(5, FILTERS);
            st.apply_source_filters();
            assert_eq!(st.browse_query, "adventure");
        }
    }
}

#[test]
fn source_filter_label_and_mark_are_centred_together() {
    let (_db, mut st) = browsing();
    for latest in [false, true] {
        st.active_source.as_mut().unwrap().supports_latest = latest;
        for width in [240.0, 320.0, 480.0] {
            st.density = 1.0;
            st.width = width;
            let segment = st.browse_bar_parts().2;
            let (label, dot) = st.browse_filter_label(30.0, 14.0, true);
            let dot = dot.unwrap();
            assert!(dot.x > label.x + label.w);
            assert!((label.x + (dot.x + dot.w - label.x) * 0.5 - (segment.x + segment.w * 0.5)).abs() < 0.01);
            assert!((dot.y + dot.h * 0.5 - (segment.y + segment.h * 0.5)).abs() < 0.01);
            assert_eq!(label.w, 30.0);
            assert!(label.x >= segment.x && dot.x + dot.w <= segment.x + segment.w);
        }
    }
}
