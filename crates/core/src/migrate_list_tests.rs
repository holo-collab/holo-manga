//! Migrate leaves Browse (now two tabs) for More > "Switch sources".

use super::*;

fn library() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for (sid, t) in [(5, "A"), (5, "B"), (9, "C")] {
        let m = db.upsert_manga(&MangaItem { source_id: sid, url: format!("/{t}"), title: t.into(), ..Default::default() }).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = vec![
        SourceInfo { id: 5, name: "Five".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 9, name: "Nine".into(), lang: "en".into(), ..Default::default() },
    ];
    st.screen = Screen::Main(MainTab::More);
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

#[test]
fn browse_has_two_tabs() {
    assert_eq!(BrowseSubTab::ALL, [BrowseSubTab::Sources, BrowseSubTab::Extensions]);
}

#[test]
fn switch_sources_opens_from_more_and_back_returns_there() {
    let (db, mut st) = library();
    let (y, h) = st.more_row_y(MoreRow::SwitchSources);
    tap(&mut st, &db, 540.0, y + h * 0.5);
    assert_eq!(st.screen, Screen::MigrateList);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::More));
}

#[test]
fn a_source_row_opens_its_titles_and_back_returns() {
    let (db, mut st) = library();
    st.open_migrate_list();
    let first = st.header_bottom() + 34.0 * st.density + 32.0 * st.density;
    tap(&mut st, &db, 300.0, first);
    assert_eq!(st.screen, Screen::MigrateSource);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MigrateList);
}

#[test]
fn the_move_bar_sits_at_the_bottom_with_no_tab_bar() {
    let (db, mut st) = library();
    st.open_migrate_list();
    let first = st.header_bottom() + 34.0 * st.density + 32.0 * st.density;
    let tick_x = st.width - 40.0 * st.density;
    tap(&mut st, &db, tick_x, first);
    assert_eq!(st.migrate_sources_selected.len(), 1);
    assert_eq!(st.migrate_sources_bar_top(), st.height - st.bot_ins - 64.0 * st.density);
}

#[test]
fn uninstalled_source_resolves_name_from_repo_extensions() {
    let (db, mut st) = library();
    let sid = 3_688_044_905_832_724_625i64;
    st.repo_extensions.push(RepoExtension {
        name: "Aniyomi: Torrentio (Torrent / Debrid)".into(),
        pkg: "eu.kanade.tachiyomi.animeextension.all.torrentio".into(),
        lang: "all".into(),
        source_ids: vec![sid],
        kind: 1,
        ..Default::default()
    });
    assert_eq!(st.source_display_name(sid), "Torrentio (Torrent / Debrid) (ALL)");
    assert!(st.site_error(sid, "missing".into()).starts_with("Torrentio (Torrent / Debrid) isn't installed"));

    let m = db
        .upsert_manga(&MangaItem { source_id: sid, url: "/m/1".into(), title: "Movie".into(), kind: 1, in_library: true, ..Default::default() })
        .unwrap();
    st.open_manga_detail(m, &db);
    st.detail_error = Some("missing".into());
    let (_, tip) = st.title_error_words().unwrap();
    assert!(!tip.contains("The site"), "resolved repo extension name instead of generic fallback: {tip}");
}
