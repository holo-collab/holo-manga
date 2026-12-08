//! The tracking sheet's two pages (the summary list and one site's page) drawn by the real screen
//! code in Modern dark, Modern light and Classic at 360 dp, 390 dp and a computer window:
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu tracking_boards`. With
//! `SHEET2_RAW=/dir` each picture is saved there as raw RGBA with a line of its crop (the
//! panel and a margin) beside it; a script puts them on boards. Without it the scenes are only
//! drawn and checked: the panel stands whole inside the window, nothing asks for frames at rest.

use manga_core::db::MangaDb;
use manga_core::model::{Look, TrackLink};
use manga_core::ui::{AppState, TrackEnd, TrackerAccount, TrackingRow};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::tracking_sheet_screen_tests::{link, open_sheet, shot, tap_named, title_state, SIZES};

const LONG: &str = "Sousou no Frieren: Beyond Journey's End \u{2014} Special Extended Edition Volume Collection";

#[derive(Clone, Copy, Debug)]
enum Scene {
    /// The summary with this many sites.
    List(usize),
    /// A site's page: (tracker, anime, a long entry title).
    Page(i32, bool, bool),
}

fn scenes() -> Vec<(String, Scene)> {
    let mut v = vec![("list-1".to_string(), Scene::List(1)), ("list-2".into(), Scene::List(2)), ("list-6".into(), Scene::List(6)), ("list-12".into(), Scene::List(12))];
    for (t, name) in [(2, "anilist"), (7, "mangaupdates"), (4, "shikimori"), (3, "kitsu"), (6, "komga")] {
        v.push((format!("page-{name}-manga"), Scene::Page(t, false, t == 2)));
    }
    for (t, name) in [(2, "anilist"), (4, "shikimori"), (3, "kitsu")] {
        v.push((format!("page-{name}-anime"), Scene::Page(t, true, false)));
    }
    v
}

fn account(st: &mut AppState, t: i32, expired: bool) {
    st.tracking.usable.push(t);
    st.tracking.accounts.push(TrackerAccount { tracker: t, name: "Holo Tester".into(), expired });
}

fn state(look: Look, dark: bool, size: (&str, f32, f32, f32, bool), scene: Scene) -> (MangaDb, AppState) {
    let anime = matches!(scene, Scene::Page(_, true, _));
    let (db, mut st) = title_state(look, dark, size, anime, false);
    let m = st.detail_manga.clone().unwrap();
    let name = m.title.clone();
    match scene {
        Scene::List(n) => {
            // (tracker, linked, status, score)
            let plan: [(i32, bool, i32, f32); 6] = [(2, true, 1, 80.0), (1, false, 0, 0.0), (3, true, 1, 14.0), (7, true, 0, 7.5), (4, false, 0, 0.0), (5, true, 3, 8.0)];
            let take = n.min(6);
            let one_unlinked = n == 1;
            let rows: Vec<(i32, bool, i32, f32)> = if one_unlinked { vec![(1, false, 0, 0.0)] } else if n == 2 { vec![plan[0], plan[1]] } else { plan.to_vec() };
            let _ = take;
            let mut links = Vec::new();
            for (t, linked, status, score) in &rows {
                // Bangumi needs signing in again in the six; the rest are signed in.
                account(&mut st, *t, n >= 6 && *t == 5);
                if *linked {
                    links.push(TrackLink { status: *status, score: *score, ..link(*t, &name) });
                }
            }
            let _ = db.set_tracks(m.id, &links);
            open_sheet(&mut st, &db);
            if n >= 6 {
                st.sample_tracking_waiting(&db, 2);
            }
            if n == 12 {
                st.sample_tracking_rows(twelve());
            }
        }
        Scene::Page(t, _, long) => {
            account(&mut st, t, false);
            if t == 6 {
                st.sources = vec![manga_core::model::SourceInfo { id: 5, name: "Komga".into(), lang: "all".into(), pkg_name: "eu.kanade.tachiyomi.extension.all.komga".into(), base_url: "http://komga.local:25600".into(), ..Default::default() }];
            }
            let status = if t == 7 { 0 } else { 1 };
            let score = if t == 7 { 7.5 } else if t == 3 { 14.0 } else { 80.0 };
            let mut l = TrackLink { status, score, ..link(t, if long { LONG } else { &name }) };
            if t == 6 {
                l = TrackLink { tracker_id: 6, remote_id: 0, title: name.clone(), last_chapter_read: 4.0, total_chapters: 8, status: 2, tracking_url: "http://komga.local:25600/api/v1/series/0A1".into(), ..Default::default() };
            }
            let _ = db.set_tracks(m.id, &[l]);
            open_sheet(&mut st, &db);
            if st.tracking_panel().is_some_and(|p| !p.back) {
                tap_named(&mut st, &db, match t { 2 => "AniList", 3 => "Kitsu", 4 => "Shikimori", 6 => "Komga", _ => "MangaUpdates" });
            }
        }
    }
    st.cmds.clear();
    (db, st)
}

/// Twelve sites, made up (this build lists nine): linked, not linked, waiting, signing in again.
fn twelve() -> Vec<TrackingRow> {
    let names = ["AniList", "MyAnimeList", "Kitsu", "MangaUpdates", "Shikimori", "Bangumi", "Hikka", "MangaBaka", "Comick", "Komga", "Kavita", "Suwayomi"];
    let subs = [
        "Reading \u{b7} 42 / 120 \u{b7} \u{2605} 8 \u{b7} Waiting",
        "",
        "Reading \u{b7} 42 / 120 \u{b7} 7.0 \u{2605}",
        "Plan to read \u{b7} 0 / ?",
        "",
        "Sign in again",
        "Completed \u{b7} 120 / 120 \u{b7} \u{2605} 10",
        "",
        "Reading \u{b7} 8 / ?",
        "On hold \u{b7} 4 / 8",
        "",
        "Reading \u{b7} 12 / 120 \u{b7} Waiting",
    ];
    names
        .iter()
        .zip(subs)
        .map(|(n, s)| {
            if s.is_empty() {
                TrackingRow { name: (*n).into(), end: TrackEnd::Button("Link"), ..Default::default() }
            } else {
                TrackingRow { name: (*n).into(), sub: s.into(), end: TrackEnd::Chevron, ..Default::default() }
            }
        })
        .collect()
}

#[test]
fn the_summary_and_the_pages_draw_in_both_looks_themes_and_sizes() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let raw = std::env::var("SHEET2_RAW").ok();
    for size in SIZES {
        for (look, dark, l) in [(Look::Modern, true, "modern-dark"), (Look::Modern, false, "modern-light"), (Look::Classic, true, "classic")] {
            for (name, scene) in scenes() {
                let tag = format!("{name} {} {l}", size.0);
                let (_db, mut st) = state(look, dark, size, scene);
                let panel = st.tracking_sheet_layout().expect("the sheet is open").1;
                match scene {
                    Scene::List(_) => assert_eq!(st.tracking_panel().map(|p| p.back), Some(false), "{tag}: the summary"),
                    Scene::Page(..) => assert_eq!(st.tracking_panel().map(|p| p.back), Some(true), "{tag}: a page"),
                }
                let (px, sz, _) = shot(&gl, &mut r, &mut pages, &mut st);
                let d = st.density;
                let (x0, y0) = (panel.panel.x + st.side_frame(), panel.panel.y);
                assert!(x0 >= 0.0 && y0 >= 0.0 && x0 + panel.panel.w <= sz.0 as f32 + 0.5 && y0 + panel.panel.h <= sz.1 as f32 + 0.5, "{tag}: the panel is inside the window");
                assert!(!st.needs_scroll_frame(), "{tag}: it rests");
                if let Some(dir) = &raw {
                    let m = 12.0 * d;
                    let (cx, cy) = ((x0 - m).max(0.0), (y0 - m).max(0.0));
                    let (cw, ch) = ((panel.panel.w + 2.0 * m).min(sz.0 as f32 - cx), (panel.panel.h + 2.0 * m).min(sz.1 as f32 - cy));
                    let base = format!("{dir}/{}-{l}-{}", name, size.0);
                    std::fs::write(format!("{base}.rgba"), &px).unwrap();
                    std::fs::write(format!("{base}.txt"), format!("{} {} {} {} {} {}", sz.0, sz.1, cx as u32, cy as u32, cw as u32, ch as u32)).unwrap();
                }
            }
        }
    }
}
