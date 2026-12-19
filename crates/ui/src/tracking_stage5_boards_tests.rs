//! Stage five's screens drawn by the real screen code: Settings > Tracking with all twelve sites,
//! the sheet's summary with Hikka, MangaBaka and Comick, their pages, status and score lists and the
//! score box, in Modern dark, Modern light and Classic at 360 dp, 390 dp and a computer window.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu tracking_stage5`. With `STAGE5_RAW=/dir`
//! each picture is saved there as raw RGBA with a line of its crop beside it. Without it the scenes
//! are only drawn and checked: nothing asks for frames at rest.

use manga_core::db::MangaDb;
use manga_core::model::{Look, SourceInfo, ThemeMode, TrackLink};
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection, TrackerAccount};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::tracking_sheet_screen_tests::{link, open_sheet, shot, tap_named, title_state, SIZES};

const HIKKA: i32 = 10;
const BAKA: i32 = 11;
const COMICK: i32 = 12;

#[derive(Clone, Copy, Debug)]
enum Scene {
    SettingsTwelve,
    SettingsComickFailed,
    SettingsSignedOutAll,
    List,
    ListLink,
    Page(i32),
    StatusBaka,
    ScoreBakaSteps,
    ScoreBakaBox,
    ScoreComick,
    ScoreHikka,
}

const SCENES: [(Scene, &str); 11] = [
    (Scene::SettingsTwelve, "settings-twelve"),
    (Scene::SettingsComickFailed, "settings-comick-failed"),
    (Scene::SettingsSignedOutAll, "settings-signed-out"),
    (Scene::List, "list-new"),
    (Scene::ListLink, "list-new-unlinked"),
    (Scene::Page(HIKKA), "page-hikka"),
    (Scene::Page(BAKA), "page-mangabaka"),
    (Scene::StatusBaka, "status-mangabaka"),
    (Scene::ScoreBakaSteps, "score-mangabaka-steps"),
    (Scene::ScoreBakaBox, "score-mangabaka-box"),
    (Scene::ScoreComick, "score-comick"),
];

fn account(st: &mut AppState, t: i32, expired: bool) {
    st.tracking.usable.push(t);
    st.tracking.accounts.push(TrackerAccount { tracker: t, name: "Holo Tester".into(), expired });
}

fn linked(t: i32, title: &str, score: f32) -> TrackLink {
    // Reading is 0 on Hikka and 1 on the others shown here.
    let status = if t == HIKKA { 0 } else { 1 };
    TrackLink { status, score, remote_id: 7, ..link(t, title) }
}

fn all_usable() -> Vec<i32> {
    vec![2, 1, 3, 7, 4, 5, HIKKA, BAKA, COMICK]
}

fn settings_state(look: Look, dark: bool, size: (&str, f32, f32, f32, bool), scene: Scene) -> (MangaDb, AppState) {
    let (db, mut st) = crate::settings_screen_tests::base(dark, look);
    st.density = size.3;
    st.width = size.1;
    st.height = size.2;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if size.4 {
        st.desktop = true;
        st.top_ins = 0.0;
        st.set_window_width(size.1);
    } else {
        st.top_ins = 24.0 * size.3;
    }
    st.screen = Screen::Main(MainTab::More);
    st.tracking.usable = all_usable();
    let pkg = |n: &str| format!("eu.kanade.tachiyomi.extension.all.{n}");
    st.sources = vec![
        SourceInfo { id: 41, name: "Komga".into(), lang: "all".into(), pkg_name: pkg("komga"), ..Default::default() },
        SourceInfo { id: 42, name: "Kavita".into(), lang: "all".into(), pkg_name: pkg("kavita"), ..Default::default() },
        SourceInfo { id: 43, name: "Suwayomi".into(), lang: "all".into(), pkg_name: pkg("tachidesk"), ..Default::default() },
    ];
    let acc = |t: i32, expired: bool| TrackerAccount { tracker: t, name: if matches!(t, 6 | 8 | 9) { String::new() } else { "Holo Tester".into() }, expired };
    match scene {
        Scene::SettingsTwelve | Scene::SettingsComickFailed => {
            // AniList, MangaUpdates, Hikka signed in; Shikimori and Comick need signing in again; Komga on.
            for (t, e) in [(2, false), (7, false), (4, true), (HIKKA, false), (COMICK, scene_is_twelve(scene)), (6, false)] {
                st.tracking.accounts.push(acc(t, e));
            }
            st.tracking.waiting = 2;
            if matches!(scene, Scene::SettingsComickFailed) {
                st.tracking.accounts.retain(|a| a.tracker != COMICK);
            }
        }
        _ => {}
    }
    st.push_screen(Screen::SettingsSub(SettingsSection::Tracking));
    if matches!(scene, Scene::SettingsComickFailed) {
        st.tracking.sign_in_failed = Some((COMICK, "Allow every permission and try again.".into()));
    }
    st.cmds.clear();
    (db, st)
}

fn scene_is_twelve(s: Scene) -> bool {
    matches!(s, Scene::SettingsTwelve)
}

fn sheet_state(look: Look, dark: bool, size: (&str, f32, f32, f32, bool), scene: Scene) -> (MangaDb, AppState) {
    let (db, mut st) = title_state(look, dark, size, false, false);
    let m = st.detail_manga.clone().unwrap();
    let name = m.title.clone();
    match scene {
        Scene::List | Scene::ListLink => {
            account(&mut st, 2, false);
            account(&mut st, 1, false);
            account(&mut st, 4, true);
            account(&mut st, HIKKA, false);
            account(&mut st, BAKA, false);
            account(&mut st, COMICK, false);
            let mut links = vec![linked(2, &name, 80.0), linked(HIKKA, &name, 8.0), linked(BAKA, &name, 80.0)];
            if matches!(scene, Scene::List) {
                links.push(linked(COMICK, &name, 7.0));
            }
            let _ = db.set_tracks(m.id, &links);
            open_sheet(&mut st, &db);
            if matches!(scene, Scene::List) {
                st.sample_tracking_waiting(&db, BAKA);
            }
        }
        _ => {
            let t = match scene {
                Scene::Page(t) => t,
                Scene::StatusBaka | Scene::ScoreBakaSteps | Scene::ScoreBakaBox => BAKA,
                Scene::ScoreComick => COMICK,
                _ => HIKKA,
            };
            account(&mut st, t, false);
            if matches!(scene, Scene::ScoreBakaSteps) {
                let _ = db.set_setting("tracking_score_11", "Step20");
            }
            let score = match t {
                BAKA if matches!(scene, Scene::ScoreBakaSteps) => 60.0,
                BAKA => 85.0,
                _ => 8.0,
            };
            let _ = db.set_tracks(m.id, &[linked(t, &name, score)]);
            open_sheet(&mut st, &db);
            if st.tracking_panel().is_some_and(|p| !p.back) {
                tap_named(&mut st, &db, match t { HIKKA => "Hikka", BAKA => "MangaBaka", _ => "Comick" });
            }
            match scene {
                Scene::StatusBaka => tap_named(&mut st, &db, "Status"),
                Scene::ScoreBakaSteps | Scene::ScoreBakaBox | Scene::ScoreComick | Scene::ScoreHikka => {
                    tap_named(&mut st, &db, "Score");
                    st.sync_prompt();
                }
                _ => {}
            }
        }
    }
    st.cmds.clear();
    (db, st)
}

#[test]
fn the_stage_five_screens_draw_in_both_looks_themes_and_sizes() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let raw = std::env::var("STAGE5_RAW").ok();
    for size in SIZES {
        for (look, dark, l) in [(Look::Modern, true, "modern-dark"), (Look::Modern, false, "modern-light"), (Look::Classic, true, "classic")] {
            for (scene, name) in SCENES.iter().copied().chain([(Scene::ScoreHikka, "score-hikka")]) {
                // A computer asks its typed score in its own dialog, not drawn here.
                if size.4 && matches!(scene, Scene::ScoreBakaBox) {
                    continue;
                }
                let tag = format!("{name} {} {l}", size.0);
                let settings = matches!(scene, Scene::SettingsTwelve | Scene::SettingsComickFailed | Scene::SettingsSignedOutAll);
                let (_db, mut st) = if settings { settings_state(look, dark, size, scene) } else { sheet_state(look, dark, size, scene) };
                if matches!(scene, Scene::SettingsTwelve) {
                    assert_eq!(st.tracking_rows().iter().filter(|r| !r.0.starts_with("Update") && !r.0.starts_with("After") && !r.0.starts_with("Pull") && !r.0.starts_with("Include") && !r.0.starts_with("Link") && !r.0.starts_with("Import") && !r.0.starts_with("Sync")).count(), 12, "{tag}");
                }
                let (px, sz, _) = shot(&gl, &mut r, &mut pages, &mut st);
                assert!(!st.needs_scroll_frame(), "{tag}: it rests");
                let d = st.density;
                let crop = if settings {
                    (0.0, 0.0, sz.0 as f32, sz.1 as f32)
                } else {
                    let panel = st.tracking_sheet_layout().map(|l| l.1.panel);
                    match panel {
                        Some(p) => {
                            let m = 12.0 * d;
                            let (x0, y0) = (p.x + st.side_frame(), p.y);
                            let (cx, cy) = ((x0 - m).max(0.0), (y0 - m).max(0.0));
                            (cx, cy, (p.w + 2.0 * m).min(sz.0 as f32 - cx), (p.h + 2.0 * m).min(sz.1 as f32 - cy))
                        }
                        None => (0.0, 0.0, sz.0 as f32, sz.1 as f32),
                    }
                };
                if let Some(dir) = &raw {
                    let base = format!("{dir}/{name}-{l}-{}", size.0);
                    std::fs::write(format!("{base}.rgba"), &px).unwrap();
                    std::fs::write(format!("{base}.txt"), format!("{} {} {} {} {} {}", sz.0, sz.1, crop.0 as u32, crop.1 as u32, crop.2 as u32, crop.3 as u32)).unwrap();
                }
            }
        }
    }
}
