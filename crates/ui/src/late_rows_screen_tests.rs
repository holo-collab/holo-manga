//! The pages that get a late row, drawn by the real screen code before and after it comes, in
//! both looks on the phone and a computer window. `LATE_SHOTS=/path/prefix` saves each as
//! `prefix-<surface>-<size>-<look>-<before|after>.rgba`. The measuring test is in the core
//! (`late_rows_tests`): what is drawn here is for the eye.

use manga_core::addons::Addon;
use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, ExtensionRepo, Look, MangaItem, RepoExtension, SourceInfo, UpdateEntry};
use manga_core::ui::{AppState, BrowseSubTab, LibrarySync, MainTab, Screen, UpdateError};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::jump_screen_tests::rest;

const SIZES: [(&str, f32, f32, f32, bool); 2] = [("phone360", 720.0, 1560.0, 2.0, false), ("desktop", 1280.0, 733.0, 1.0, true)];
const LOOKS: [(&str, Look); 2] = [("modern", Look::Modern), ("classic", Look::Classic)];
const NOW: i64 = 1_700_000_000_000;

fn page(look: Look, size: (&str, f32, f32, f32, bool), screen: Screen) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(size.3);
    st.desktop = size.4;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.height = size.2;
    st.clock_ms = NOW as u64;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    let mut entries = Vec::new();
    for (i, title) in ["Frieren", "Dandadan", "Kaiju No. 8", "Clover", "Berserk", "Monster", "Vagabond", "Pluto"].into_iter().enumerate() {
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
    if size.4 {
        st.set_window_width(size.1);
    } else {
        st.width = size.1;
    }
    st.fit_frame();
    (db, st)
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

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("LATE_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

#[test]
fn late_rows_before_and_after() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (look_tag, look) in LOOKS {
            let tag = format!("{}-{look_tag}", size.0);
            // Extensions: two updates are found.
            let (_db, mut st) = page(look, size, Screen::Main(MainTab::Browse));
            st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
            st.browse_subtab = BrowseSubTab::Extensions;
            st.repo_extensions = vec![ext("Asura", 5, 5), ext("Bato", 3, 3), ext("Comick", 0, 4), ext("Dex", 0, 9), ext("Edge", 0, 2), ext("Flame", 0, 3)];
            st.ext_lang_filter = "ALL".into();
            st.fit_frame();
            save(&format!("ext-{tag}-before"), &rest(&gl, &mut r, &mut pages, &mut st, false).0);
            st.repo_extensions[0].code = 7;
            st.repo_extensions[1].code = 4;
            st.fit_frame();
            save(&format!("ext-{tag}-after"), &rest(&gl, &mut r, &mut pages, &mut st, false).0);
            // Updates: a check starts, then ends with a failure.
            let (_db, mut st) = page(look, size, Screen::Main(MainTab::Updates));
            save(&format!("updates-{tag}-before"), &rest(&gl, &mut r, &mut pages, &mut st, false).0);
            st.lib_sync = Some(LibrarySync { total: 40, done: 12, last_title: "Frieren".into(), ..Default::default() });
            st.fit_frame();
            save(&format!("updates-{tag}-running"), &rest(&gl, &mut r, &mut pages, &mut st, false).0);
            st.lib_sync = None;
            st.update_errors = vec![UpdateError { manga_id: 1, source_id: 5, title: "Frieren".into(), source: "S (EN)".into(), reason: "timed out".into(), anime: false }];
            st.fit_frame();
            save(&format!("updates-{tag}-after"), &rest(&gl, &mut r, &mut pages, &mut st, false).0);
            // Library: a check starts.
            let (_db, mut st) = page(look, size, Screen::Main(MainTab::Library));
            save(&format!("library-{tag}-before"), &rest(&gl, &mut r, &mut pages, &mut st, false).0);
            st.lib_sync = Some(LibrarySync { total: 40, done: 12, last_title: "Frieren".into(), ..Default::default() });
            st.fit_frame();
            save(&format!("library-{tag}-after"), &rest(&gl, &mut r, &mut pages, &mut st, false).0);
            // Add-ons: an update is offered.
            let (_db, mut st) = page(look, size, Screen::Main(MainTab::More));
            st.torrentio_ready = true;
            st.open_addons();
            st.fit_frame();
            save(&format!("addons-{tag}-before"), &rest(&gl, &mut r, &mut pages, &mut st, false).0);
            st.on_torrentio_update_checked("{\"update\":\"1.12.0\"}");
            st.fit_frame();
            let _ = Addon::Torrentio;
            save(&format!("addons-{tag}-after"), &rest(&gl, &mut r, &mut pages, &mut st, false).0);
        }
    }
}
