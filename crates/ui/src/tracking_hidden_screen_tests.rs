//! While no list site is signed in, links brought back by a restored backup draw nothing: the
//! Library, Updates, History, the title page with its More list, the Settings list and every
//! sheet and panel come out with exactly the same shapes and words with the links as without,
//! in both looks, on a phone and a computer:
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu tracking_hidden`.

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, SourceInfo};
use manga_core::ui::modal_samples::{modal_sample, SampleSetup};
use manga_core::ui::{AppState, MainTab, ModalKind, Screen};
use manga_draw::batch::Instance;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::tracking_sheet_screen_tests::{link, open_more, shot, title_state, SIZES};

/// Gives every title in the database the three links a restored backup would bring: the two
/// sites this app knows, and one it does not.
fn give_links(db: &MangaDb) {
    let ids: Vec<i64> = {
        let mut q = db.conn().prepare("SELECT id FROM manga").unwrap();
        q.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    };
    for id in ids {
        let links = [link(2, "Sousou no Frieren"), link(1, "Sousou no Frieren"), link(987_654, "Sousou no Frieren")];
        db.set_tracks(id, &links).unwrap();
    }
}

/// A library of three titles (one an anime), with a chapter each and an update and a history
/// line, so the main pages have rows.
fn library(look: Look, size: (&str, f32, f32, f32, bool), tab: MainTab, links: bool) -> (MangaDb, AppState) {
    let (db, mut st) = title_state(look, true, size, false, false);
    st.sources.push(SourceInfo { id: 6, name: "A".into(), lang: "en".into(), kind: 1, ..Default::default() });
    for (i, kind) in [0, 0, 1].into_iter().enumerate() {
        let m = db.upsert_manga(&MangaItem { source_id: if kind == 1 { 6 } else { 5 }, url: format!("/x{i}"), title: format!("Title {i}"), kind, in_library: true, unread_count: 2, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=3).rev().map(|n| ChapterItem { url: format!("/x{i}/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, date_upload: 1_719_000_000_000 + n * 86_400_000, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 1_719_100_000_000).unwrap();
        if let Some(c) = db.list_chapters(m.id).unwrap().last() {
            let _ = db.restore_history(c.id, m.id, 1_719_500_000_000);
        }
    }
    if links {
        give_links(&db);
    }
    st.load_from_db(&db);
    st.screen = Screen::Main(tab);
    st.cmds.clear();
    (db, st)
}

fn same(a: &[Instance], b: &[Instance], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: the same number of shapes and words ({} against {})", a.len(), b.len());
    if let Some(i) = (0..a.len()).find(|&i| a[i] != b[i]) {
        panic!("{what}: shape {i} differs: {:?} against {:?}", a[i], b[i]);
    }
}

#[test]
fn restored_links_draw_nothing_new_while_signed_out() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let tracking_kinds = [ModalKind::TrackSignIn, ModalKind::TrackQuestion, ModalKind::TrackSheet, ModalKind::TrackDetail, ModalKind::TrackSearch];
    for size in [SIZES[1], SIZES[2]] {
        for look in [Look::Modern, Look::Classic] {
            let what = |s: &str| format!("{s} {} {look:?}", size.0);
            // The main pages.
            for (tab, name) in [(MainTab::Library, "Library"), (MainTab::Updates, "Updates"), (MainTab::History, "History")] {
                let (_d0, mut s0) = library(look, size, tab, false);
                let (_d1, mut s1) = library(look, size, tab, true);
                let (_, _, a) = shot(&gl, &mut r, &mut pages, &mut s0);
                let (_, _, b) = shot(&gl, &mut r, &mut pages, &mut s1);
                assert!(!a.is_empty());
                same(&a, &b, &what(name));
            }
            // Settings.
            {
                let (_d0, mut s0) = library(look, size, MainTab::More, false);
                let (_d1, mut s1) = library(look, size, MainTab::More, true);
                s0.screen = Screen::Settings;
                s1.screen = Screen::Settings;
                let (_, _, a) = shot(&gl, &mut r, &mut pages, &mut s0);
                let (_, _, b) = shot(&gl, &mut r, &mut pages, &mut s1);
                same(&a, &b, &what("Settings"));
            }
            // The title page, and with its More list open.
            for anime in [false, true] {
                let build = |links: bool| {
                    let (db, mut st) = title_state(look, true, size, anime, false);
                    if links {
                        give_links(&db);
                    }
                    open_more(&mut st, &db);
                    assert!(st.title_menu.is_some());
                    (db, st)
                };
                let (_d0, mut s0) = build(false);
                let (_d1, mut s1) = build(true);
                let (_, _, a) = shot(&gl, &mut r, &mut pages, &mut s0);
                let (_, _, b) = shot(&gl, &mut r, &mut pages, &mut s1);
                assert!(!a.is_empty());
                same(&a, &b, &what(if anime { "Anime title with More" } else { "Title with More" }));
            }
            // Every sheet, panel and question that is not the tracking ones.
            let setup = SampleSetup { look, frosted: true, width: size.1, height: size.2, density: size.3, desktop: size.4 };
            for kind in ModalKind::ALL {
                if tracking_kinds.contains(&kind) {
                    continue;
                }
                let (d0, mut s0) = modal_sample(kind, setup);
                let (d1, mut s1) = modal_sample(kind, setup);
                give_links(&d1);
                let _ = &d0;
                let (_, _, a) = shot(&gl, &mut r, &mut pages, &mut s0);
                let (_, _, b) = shot(&gl, &mut r, &mut pages, &mut s1);
                same(&a, &b, &what(&format!("{kind:?}")));
            }
        }
    }
}
