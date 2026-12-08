//! A row that arrives after a page is showing must not move what is under the finger: the place
//! of every visible row is the same in the frame before and the frame after it comes, in both
//! looks, at 360 dp and in a computer's window. One test per surface that has a late row.

use super::*;

const NOW: i64 = 1_700_000_000_000;

/// (look, computer, window width in dp)
const SIZES: [(Look, bool, f32); 4] = [(Look::Modern, false, 360.0), (Look::Classic, false, 360.0), (Look::Modern, true, 1280.0), (Look::Classic, true, 1280.0)];

fn page(look: Look, desktop: bool, w: f32, screen: Screen) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = desktop;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.height = 800.0;
    st.clock_ms = NOW as u64;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    let mut entries = Vec::new();
    for (i, title) in ["Frieren", "Dandadan", "Kaiju", "Clover", "Berserk", "Monster"].into_iter().enumerate() {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{title}"), title: title.into(), in_library: true, ..Default::default() }).unwrap();
        let chs = vec![ChapterItem { url: format!("/{title}/1"), name: "Chapter 1".into(), chapter_number: 1.0, ..Default::default() }];
        db.sync_chapters(m.id, &chs, 100).unwrap();
        for c in db.list_chapters(m.id).unwrap() {
            entries.push(UpdateEntry {
                manga_id: m.id,
                source_id: 5,
                manga_url: m.url.clone(),
                manga_title: m.title.clone(),
                chapter_id: c.id,
                chapter_url: c.url.clone(),
                chapter_name: c.name.clone(),
                date_fetch_ms: NOW - 60_000 - i as i64,
                ..Default::default()
            });
        }
    }
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.updates = entries;
    st.updates_checked_ms = NOW - 3 * 60_000;
    st.screen = screen;
    if desktop {
        st.set_window_width(w);
    } else {
        st.width = w;
    }
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

fn same(before: &[f32], after: &[f32], what: &str) {
    assert!(!before.is_empty(), "{what}: nothing measured");
    assert_eq!(before.len(), after.len(), "{what}: the rows shown changed: {before:?} -> {after:?}");
    for (i, (b, a)) in before.iter().zip(after).enumerate() {
        assert!((b - a).abs() < 0.01, "{what}: row {i} moved from {b} to {a} (all: {before:?} -> {after:?})");
    }
}

fn ext(name: &str, installed: i64, code: i64) -> RepoExtension {
    RepoExtension {
        name: name.into(),
        pkg: format!("eu.kanade.tachiyomi.extension.en.{}", name.to_lowercase()),
        apk: format!("{}.apk", name.to_lowercase()),
        lang: "en".into(),
        code,
        version: format!("1.4.{code}"),
        repo_base_url: "https://repo.example".into(),
        installed_code: installed,
        ..Default::default()
    }
}

/// Where each extension row starts, with the first row of the list and the repositories row.
fn ext_ys(st: &AppState) -> Vec<f32> {
    let n = st.filtered_repo_extensions().len();
    vec![st.ext_list_start(), st.ext_manage_row_y(n)]
}

#[test]
fn the_extensions_page_does_not_move_when_updates_are_found() {
    for (look, desktop, w) in SIZES {
        let (db, mut st) = page(look, desktop, w, Screen::Main(MainTab::Browse));
        st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
        st.browse_subtab = BrowseSubTab::Extensions;
        st.repo_extensions = vec![ext("Asura", 5, 5), ext("Bato", 3, 3), ext("Comick", 0, 4), ext("Dex", 0, 9)];
        st.ext_lang_filter = "ALL".into();
        st.fit_frame();
        let _ = &db;
        let before = ext_ys(&st);
        // The check of the installed files answers: two have newer versions.
        st.repo_extensions[0].code = 7;
        st.repo_extensions[1].code = 4;
        st.fit_frame();
        assert!(!st.extension_updates().is_empty());
        same(&before, &ext_ys(&st), &format!("extensions {look:?} {w}"));
    }
}

#[test]
fn the_extensions_page_does_not_move_when_the_installed_versions_arrive() {
    for (look, desktop, w) in SIZES {
        let (_db, mut st) = page(look, desktop, w, Screen::Main(MainTab::Browse));
        st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
        st.browse_subtab = BrowseSubTab::Extensions;
        st.merge_repo_extensions(vec![ext("Asura", 0, 7), ext("Bato", 0, 4), ext("Dex", 0, 9)]);
        st.fit_frame();
        let before = vec![st.ext_list_start()];
        let mut v = HashMap::new();
        v.insert(st.repo_extensions[0].pkg.clone(), 5);
        v.insert(st.repo_extensions[1].pkg.clone(), 3);
        st.on_installed_versions(v);
        st.fit_frame();
        // The rows are sorted into Installed and the rest once the versions are known: the
        // summary row's place above them is what must hold still.
        same(&before, &[st.ext_list_start()], &format!("installed versions {look:?} {w}"));
    }
}

fn addon_ys(st: &AppState) -> Vec<f32> {
    let mut v: Vec<f32> = st.addon_rows().iter().flat_map(|r| [r.card.y, r.card.h]).collect();
    v.push(st.addons_max_scroll());
    if let Some(r) = st.addon_source_row() {
        v.push(r.card.y);
    }
    v
}

#[test]
fn the_addons_page_does_not_move_when_an_update_is_offered() {
    for (look, desktop, w) in SIZES {
        let (_db, mut st) = page(look, desktop, w, Screen::Main(MainTab::More));
        st.torrentio_ready = true;
        st.open_addons();
        st.fit_frame();
        assert!(st.addon_rows().iter().any(|r| r.addon == Addon::Torrentio));
        // The row's words were measured short (Ready) before the answer; the answer's words are long.
        st.note_addon_status(Addon::Torrentio, 1, 38.0, 1);
        let before = addon_ys(&st);
        st.on_torrentio_update_checked("{\"update\":\"1.12.0\"}");
        st.note_addon_status(Addon::Torrentio, 2, 215.0, 1);
        st.fit_frame();
        assert!(st.addons.tio_update.offer.is_some());
        same(&before, &addon_ys(&st), &format!("add-ons {look:?} {w}"));
    }
}

/// The top of every update row on screen.
fn updates_ys(st: &AppState) -> Vec<f32> {
    let top = st.page_top() + st.updates_banner_h();
    st.updates_cells(0.0).iter().filter(|c| matches!(c.row, UpdatesRow::Item(_))).map(|c| top + c.y - st.scroll_y).collect()
}

fn a_check(n: usize) -> LibrarySync {
    LibrarySync { total: n, done: 0, ..Default::default() }
}

fn an_error() -> UpdateError {
    UpdateError { manga_id: 1, source_id: 5, title: "Frieren".into(), source: "S (EN)".into(), reason: "timed out".into(), anime: false }
}

#[test]
fn the_updates_page_does_not_move_when_a_check_starts_or_ends_with_failures() {
    for (look, desktop, w) in SIZES {
        let (_db, mut st) = page(look, desktop, w, Screen::Main(MainTab::Updates));
        let idle = updates_ys(&st);
        st.lib_sync = Some(a_check(40));
        st.fit_frame();
        let running = updates_ys(&st);
        same(&idle, &running, &format!("updates, a check starts {look:?} {w}"));
        st.lib_sync = None;
        st.update_errors = vec![an_error()];
        st.fit_frame();
        same(&running, &updates_ys(&st), &format!("updates, the check ends with failures {look:?} {w}"));
    }
}

fn library_ys(st: &AppState) -> Vec<f32> {
    vec![st.library_grid_top(), st.grid_card_rect(0, st.library_grid_top(), st.library_comfortable()).y]
}

#[test]
fn the_library_does_not_move_when_a_check_starts() {
    for (look, desktop, w) in SIZES {
        let (_db, mut st) = page(look, desktop, w, Screen::Main(MainTab::Library));
        let before = library_ys(&st);
        st.lib_sync = Some(a_check(40));
        st.fit_frame();
        same(&before, &library_ys(&st), &format!("library {look:?} {w}"));
    }
}
