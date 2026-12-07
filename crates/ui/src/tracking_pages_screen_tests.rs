//! The Sync log and the Link library drawn by the real screen code in both looks, dark and
//! light, on phones 360 and 390 dp wide and on a computer window:
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu tracking_pages_screen`. With
//! `TRK_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>-<w>x<h>.rgba`).

use manga_core::db::MangaDb;
use manga_core::model::{Look, ThemeMode};
use manga_core::ui::modal_samples::{tracking_page_scene, SampleSetup};
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection, TrackerAccount};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Scene {
    LogMixed,
    LogEmpty,
    LibChoosing,
    LibChecking,
    LibReview,
    LibChoose,
    LibLinked,
    TrackingOut,
    TrackingIn,
}

pub(crate) const SCENES: [(Scene, &str); 9] = [
    (Scene::LogMixed, "log-mixed"),
    (Scene::LogEmpty, "log-empty"),
    (Scene::LibChoosing, "lib-choosing"),
    (Scene::LibChecking, "lib-checking"),
    (Scene::LibReview, "lib-review"),
    (Scene::LibChoose, "lib-choose"),
    (Scene::LibLinked, "lib-linked"),
    (Scene::TrackingOut, "tracking-signed-out"),
    (Scene::TrackingIn, "tracking-signed-in"),
];

/// (name, width px, height px, density, computer)
pub(crate) const SIZES: [(&str, f32, f32, f32, bool); 3] = [("p360", 720.0, 1560.0, 2.0, false), ("p390", 780.0, 1688.0, 2.0, false), ("desk", 2560.0, 1640.0, 2.0, true)];

pub(crate) fn state(look: Look, dark: bool, size: (&str, f32, f32, f32, bool), scene: Scene) -> (MangaDb, AppState) {
    let setup = SampleSetup { look, frosted: true, width: size.1, height: size.2, density: size.3, desktop: size.4 };
    let (db, mut st) = match scene {
        Scene::LogMixed => tracking_page_scene(setup, Screen::TrackingLog, 0),
        Scene::LogEmpty => tracking_page_scene(setup, Screen::TrackingLog, 1),
        Scene::LibChoosing => tracking_page_scene(setup, Screen::TrackingLinkLibrary, 0),
        Scene::LibChecking => tracking_page_scene(setup, Screen::TrackingLinkLibrary, 1),
        Scene::LibReview => tracking_page_scene(setup, Screen::TrackingLinkLibrary, 2),
        Scene::LibChoose => tracking_page_scene(setup, Screen::TrackingLinkLibrary, 3),
        Scene::LibLinked => tracking_page_scene(setup, Screen::TrackingLinkLibrary, 4),
        Scene::TrackingOut | Scene::TrackingIn => {
            let (db, mut st) = tracking_page_scene(setup, Screen::TrackingLog, 1);
            st.back_stack.clear();
            st.screen = Screen::Main(MainTab::More);
            st.tracking.accounts.clear();
            if scene == Scene::TrackingIn {
                st.tracking.accounts.push(TrackerAccount { tracker: 2, name: "Holo Tester".into(), expired: false });
                st.tracking.waiting = 3;
            }
            st.push_screen(Screen::SettingsSub(SettingsSection::Tracking));
            (db, st)
        }
    };
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.cmds.clear();
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, (u32, u32), Vec<Instance>) {
    let mut batch = Batch::new();
    let size = (st.window_w().max(st.width) as u32, st.height as u32);
    for _ in 0..30 {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
    }
    (gl.capture(size), size, batch.instances().to_vec())
}

fn save(name: &str, px: &[u8], size: (u32, u32)) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("TRK_SHOTS") {
        std::fs::write(format!("{prefix}-{name}-{}x{}.rgba", size.0, size.1), px).unwrap();
    }
}

fn renderer(gl: &Gl) -> (Renderer, PagePass) {
    let mut r = Renderer::new(gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    (r, PagePass::new(gl))
}

const LOOKS: [(Look, bool, &str); 3] = [(Look::Modern, true, "modern-dark"), (Look::Modern, false, "modern-light"), (Look::Classic, true, "classic-dark")];

/// Every scene, every look, phone and computer: words are drawn, no frame is asked for at rest.
#[test]
fn every_page_scene_draws_in_both_looks_at_every_size() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let (mut r, mut pages) = renderer(&gl);
    for size in SIZES {
        for (look, dark, l) in LOOKS {
            for (scene, name) in SCENES {
                let tag = format!("{name}-{}-{l}", size.0);
                let (_db, mut st) = state(look, dark, size, scene);
                let (px, dims, inst) = shot(&gl, &mut r, &mut pages, &mut st);
                save(&tag, &px, dims);
                let glyphs = inst.iter().filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0).count();
                assert!(glyphs > 6 || scene == Scene::LogEmpty && glyphs > 1, "{tag}: words are drawn ({glyphs})");
                assert!(!st.needs_scroll_frame(), "{tag}: the page rests");
                assert!(!st.spinner_drawn && !st.indicator_drawn, "{tag}: no indicator, so nothing turns");
            }
        }
    }
}

/// The glyph boxes of the rows in view, as (x left, x right, y top, y bottom) in pixels.
fn words(inst: &[Instance], top: f32, foot: f32) -> Vec<(f32, f32, f32, f32)> {
    inst.iter()
        .filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0)
        .map(|i| (i.rect[0], i.rect[0] + i.rect[2], i.rect[1], i.rect[1] + i.rect[3]))
        .filter(|w| w.2 >= top && w.3 <= foot)
        .collect()
}

/// The list rules both pages keep: words start 16 dp in on ONE left edge and end 16 dp short of
/// the right side, every row in view has words (no band emptier than a row), at three scroll
/// positions, in both looks, on phone and computer.
#[test]
fn the_log_and_library_pages_keep_the_list_rules_in_both_looks() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let (mut r, mut pages) = renderer(&gl);
    for size in SIZES {
        for (look, dark, l) in [(Look::Modern, true, "modern"), (Look::Classic, true, "classic")] {
            for scene in [Scene::LogMixed, Scene::LibReview, Scene::LibChecking] {
                let (_db, mut st) = state(look, dark, size, scene);
                let d = st.density;
                let rows = st.tracking_page_rows().len();
                for at in [0.0f32, 0.5, 1.0] {
                    let tag = format!("{scene:?} {l} {} at {at}", size.0);
                    let (hb, row_h) = (st.header_bottom(), 56.0 * d);
                    let max = st.tracking_page_max_scroll();
                    st.scroll_y = max * at;
                    let (_, dims, inst) = shot(&gl, &mut r, &mut pages, &mut st);
                    let _ = dims;
                    let foot = st.height - st.bot_ins;
                    let shift = st.frame_shift();
                    let ws: Vec<_> = words(&inst, hb, foot).into_iter().filter(|w| w.0 >= shift - 0.5).map(|w| (w.0 - shift, w.1 - shift, w.2, w.3)).collect();
                    assert!(!ws.is_empty(), "{tag}: words are drawn");
                    let left = ws.iter().map(|w| w.0).fold(f32::MAX, f32::min);
                    let right = ws.iter().map(|w| w.1).fold(0.0, f32::max);
                    assert!(left >= 16.0 * d - 1.5, "{tag}: words start 16 dp in ({left})");
                    assert!(right <= st.width - 16.0 * d + 1.5, "{tag}: words end 16 dp short of the side ({right} of {})", st.width);
                    // One left edge: the first word of every row starts at the same place.
                    let mut lefts: Vec<f32> = Vec::new();
                    for k in 0..rows {
                        let top = hb + k as f32 * row_h - st.scroll_y;
                        if top < hb || top + row_h > foot {
                            continue;
                        }
                        let in_row: Vec<f32> = ws.iter().filter(|w| w.2 >= top && w.3 <= top + row_h).map(|w| w.0).collect();
                        assert!(!in_row.is_empty(), "{tag}: row {k} has words");
                        lefts.push(in_row.into_iter().fold(f32::MAX, f32::min));
                    }
                    let base = lefts.iter().cloned().fold(f32::MAX, f32::min);
                    assert!(lefts.iter().all(|x| (x - base).abs() < 3.5), "{tag}: one left edge {lefts:?}");
                }
            }
        }
    }
}

/// The result word and any number end the log's first line whole: only the title gives way.
#[test]
fn a_long_title_is_cut_but_the_result_word_and_number_are_not() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let (mut r, _pages) = renderer(&gl);
    for size in SIZES {
        for (look, dark, _) in LOOKS {
            let (_db, st) = state(look, dark, size, Scene::LogMixed);
            let d = st.density;
            let pal = crate::palette::palette(&st);
            let (em, w) = (pal.px(crate::palette::Role::RowTitle, d), pal.weight(crate::palette::Role::RowTitle));
            let room = manga_core::ui::glass_parts::list_row_grid(manga_draw::Rect::new(0.0, 0.0, st.width, 56.0 * d), false, false, d).text_w;
            for row in st.tracking_page_rows().iter().filter(|r| !r.keep.is_empty()) {
                let shown = r.shorten_keeping_end(&row.name, &row.keep, em, room, w);
                assert!(shown.ends_with(&row.keep), "{}: the end stays: {shown}", size.0);
                assert!(r.measure(&shown, em, 1.0e6, w) <= room + 1.0, "{}: it fits: {shown}", size.0);
            }
        }
    }
}

/// Rows are built once: frames at rest build nothing more and ask for no frame.
#[test]
fn a_page_at_rest_builds_nothing_and_asks_for_no_frame() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let (mut r, mut pages) = renderer(&gl);
    for (look, dark, _) in LOOKS {
        for scene in [Scene::LogMixed, Scene::LibChecking, Scene::LibReview] {
            let (_db, mut st) = state(look, dark, SIZES[1], scene);
            let _ = shot(&gl, &mut r, &mut pages, &mut st);
            let built = st.tracking.rows_built.get();
            let mut batch = Batch::new();
            for _ in 0..10 {
                st.advance_motion_ms(100.0);
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            }
            assert_eq!(st.tracking.rows_built.get(), built, "{look:?} {scene:?}");
            assert!(!st.needs_scroll_frame(), "{look:?} {scene:?}: the page rests");
            assert!(st.indicator_wake_ms().is_none(), "{look:?} {scene:?}: no indicator wants a step");
        }
    }
}
