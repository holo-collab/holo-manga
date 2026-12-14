//! The glass Search page: the typing box sits inside the field's pill, and the chips under it
//! choose which sources are searched (all of them, or only the pinned ones).

use super::*;

fn page() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2532.0;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    let src = |id: i64, name: &str| SourceInfo { id, name: name.into(), lang: "en".into(), ..Default::default() };
    st.sources = vec![src(1, "MangaDex"), src(2, "Comick"), src(3, "Asura Scans")];
    st.screen = Screen::Main(MainTab::Browse);
    st.start_global_search("frieren".into());
    st.cmds.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn fetched(st: &AppState) -> Vec<i64> {
    let mut ids: Vec<i64> = st
        .cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::FetchGlobalSearch { source_id, .. } => Some(*source_id),
            _ => None,
        })
        .collect();
    ids.sort();
    ids
}

#[test]
fn the_typing_box_sits_inside_the_fields_pill_between_the_magnifier_and_the_cross() {
    let (_db, mut st) = page();
    st.open_inline_search("frieren".into(), "Search all sources...");
    let Some(AppCmd::ShowInlineSearch { left_px, right_px, top_px, height_px, .. }) =
        st.cmds.iter().rev().find(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. })).cloned()
    else {
        panic!("no box")
    };
    let (f, cross) = (st.search_field_rect().unwrap(), st.search_clear_rect().unwrap());
    let (l, r) = (left_px as f32, st.width - right_px as f32);
    assert!(l >= f.x + 44.0 * 3.0, "clear of the magnifier: {l} vs {}", f.x);
    assert!(r <= cross.x + 0.5, "clear of the cross: {r} vs {}", cross.x);
    assert!(r > l + 100.0, "room to type");
    assert!(top_px as f32 >= f.y - 1.0 && (top_px + height_px) as f32 <= f.y + f.h + 1.0, "inside the pill's height");
}

#[test]
fn the_chips_are_all_sources_pinned_and_the_language_in_one_row_of_16_dp_margins() {
    let (_db, st) = page();
    let chips = st.search_scope_chips();
    assert_eq!(chips[0].x, 16.0 * 3.0);
    assert!(chips[1].x >= chips[0].x + chips[0].w + 8.0 * 3.0 - 0.1);
    assert!(chips[2].x >= chips[1].x + chips[1].w + 8.0 * 3.0 - 0.1);
    assert!(chips.iter().all(|c| c.h == 36.0 * 3.0 && c.x + c.w <= st.width - 16.0 * 3.0));
    let row = st.search_page_layout(false)[0];
    assert!(row.1 >= 44.0 * 3.0, "the row gives each chip a 44 dp tap");
}

#[test]
fn pinned_filters_cached_results_without_redoing_search_and_keeps_missing_incremental() {
    let (db, mut st) = page();
    st.settings.pinned_sources = vec![2];
    assert!(!st.search_pinned_only, "all sources at first");
    let chips = st.search_scope_chips();
    let hb = st.header_bottom();

    // Searching in All sources -> tapping Pinned reuses cached results with ZERO new fetches!
    tap(&mut st, &db, Rect::new(chips[1].x, hb, chips[1].w, 44.0 * 3.0));
    assert!(st.search_pinned_only);
    assert!(fetched(&st).is_empty(), "must not redo search when moving All sources -> Pinned");
    assert_eq!(st.shown_search_groups(false).len(), 1);
    assert_eq!(st.shown_search_groups(false)[0].source_id, 2);
    assert_eq!(st.global_results.len(), 3, "All sources results stay cached");
    assert_eq!(st.global_query, "frieren", "the words stay");

    // Moving back Pinned -> All sources also sends ZERO new fetches!
    st.cmds.clear();
    let chips = st.search_scope_chips();
    tap(&mut st, &db, Rect::new(chips[0].x, hb, chips[0].w, 44.0 * 3.0));
    assert!(!st.search_pinned_only);
    assert!(fetched(&st).is_empty(), "must not redo search when moving Pinned -> All sources");
    assert_eq!(st.shown_search_groups(false).len(), 3);

    // Searching while already Pinned fetches ONLY pinned [2], then switching to All fetches only [1, 3]!
    st.set_search_pinned_only(true);
    st.cmds.clear();
    st.start_global_search("frieren".into());
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CancelGlobalSearch)));
    assert_eq!(fetched(&st), vec![2], "only Comick, which is pinned");
    st.cmds.clear();
    st.set_search_pinned_only(false);
    let mut added = fetched(&st);
    added.sort();
    assert_eq!(added, vec![1, 3], "keeps cached pinned [2] and fetches only missing unpinned sources");
}

#[test]
fn a_pinned_site_brings_its_other_languages() {
    let (_db, mut st) = page();
    st.sources.push(SourceInfo { id: 4, name: "MangaDex".into(), lang: "fr".into(), ..Default::default() });
    st.settings.pinned_sources = vec![1];
    st.settings.source_langs = vec!["en".into(), "fr".into()];
    st.set_search_pinned_only(true);
    st.cmds.clear();
    st.start_global_search("frieren".into());
    assert_eq!(fetched(&st), vec![1, 4]);
}

#[test]
fn nothing_pinned_means_no_sources_are_asked() {
    let (_db, mut st) = page();
    st.settings.pinned_sources.clear();
    st.set_search_pinned_only(true);
    st.cmds.clear();
    st.start_global_search("frieren".into());
    assert!(fetched(&st).is_empty());
    assert!(st.global_results.is_empty());
}

#[test]
fn the_scope_chips_ask_nothing_until_there_are_words() {
    let (db, mut st) = page();
    st.global_query.clear();
    st.global_results.clear();
    let hb = st.header_bottom();
    let chips = st.search_scope_chips();
    tap(&mut st, &db, Rect::new(chips[1].x, hb, chips[1].w, 44.0 * 3.0));
    assert!(st.search_pinned_only, "the choice is kept");
    assert!(fetched(&st).is_empty(), "no search is sent with no words: {:?}", st.cmds);
    assert!(st.global_results.is_empty());
    st.set_search_pinned_only(false);
    assert!(fetched(&st).is_empty());
    // Only spaces is no words either.
    st.global_query = "   ".into();
    st.set_search_pinned_only(true);
    assert!(fetched(&st).is_empty());
}

#[test]
fn tapping_the_scope_already_chosen_does_not_ask_every_source_again() {
    let (db, mut st) = page();
    let hb = st.header_bottom();
    let chips = st.search_scope_chips();
    assert!(!st.search_pinned_only);
    tap(&mut st, &db, Rect::new(chips[0].x, hb, chips[0].w, 44.0 * 3.0));
    assert!(fetched(&st).is_empty(), "All sources was already chosen");
}
