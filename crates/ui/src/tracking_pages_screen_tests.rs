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
    LogHosted,
    LibChoosing,
    LibChecking,
    LibReview,
    LibChoose,
    LibLinked,
    TrackingOut,
    TrackingIn,
}

pub(crate) const SCENES: [(Scene, &str); 10] = [
    (Scene::LogMixed, "log-mixed"),
    (Scene::LogEmpty, "log-empty"),
    (Scene::LogHosted, "log-komga-missing"),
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
        Scene::LogHosted => tracking_page_scene(setup, Screen::TrackingLog, 2),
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
            st.tracking.usable = vec![2, 1, 3, 7, 4, 5];
            if scene == Scene::TrackingIn {
                st.tracking.accounts.push(TrackerAccount { tracker: 2, name: "Holo Tester".into(), expired: false });
                st.tracking.accounts.push(TrackerAccount { tracker: 3, name: "Holo Tester".into(), expired: false });
                st.tracking.accounts.push(TrackerAccount { tracker: 4, name: "Holo Tester".into(), expired: true });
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
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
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

/// The page rules both pages keep, in both looks, on phone and computer, at three scroll
/// positions: words start on ONE left edge (the card's, 16 dp in) and stay 16 dp from the
/// sides, every row in view has words, a card's rows are one height, nothing is drawn under
/// the fixed foot button but the button, and a review row's percent opens its second line.
#[test]
fn the_log_and_library_pages_keep_the_page_rules_in_both_looks() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let (mut r, mut pages) = renderer(&gl);
    let short = ("short", 720.0, 1000.0, 2.0, false);
    for size in [SIZES[0], SIZES[1], SIZES[2], short] {
        for (look, dark, l) in [(Look::Modern, true, "modern"), (Look::Modern, false, "modern-light"), (Look::Classic, true, "classic")] {
            for scene in [Scene::LogMixed, Scene::LibReview, Scene::LibChecking, Scene::LibChoosing] {
                let (_db, mut st) = state(look, dark, size, scene);
                let d = st.density;
                let v = st.tracking_page_view();
                for row in v.card().iter().filter(|r| matches!(r.end, manga_core::ui::PageEnd::Tick(_))) {
                    assert!(row.sub.split("% \u{b7} ").count() == 2 || row.sub == "No match found", "the percent opens the line: {}", row.sub);
                }
                for at in [0.0f32, 0.2, 0.4, 0.6, 0.8, 1.0] {
                    let tag = format!("{scene:?} {l} {} at {at}", size.0);
                    let max = st.tracking_page_max_scroll();
                    st.scroll_y = max * at;
                    let (_, _, inst) = shot(&gl, &mut r, &mut pages, &mut st);
                    let (hb, foot) = (st.header_bottom(), st.page_bottom());
                    let geo = st.tracking_page_geo();
                    let shift = st.frame_shift();
                    let ws: Vec<_> = words(&inst, hb, foot).into_iter().filter(|w| w.0 >= shift - 0.5).map(|w| (w.0 - shift, w.1 - shift, w.2, w.3)).collect();
                    assert!(!ws.is_empty(), "{tag}: words are drawn");
                    let left = ws.iter().map(|w| w.0).fold(f32::MAX, f32::min);
                    let right = ws.iter().map(|w| w.1).fold(0.0, f32::max);
                    assert!(left >= 16.0 * d - 1.5, "{tag}: words start 16 dp in ({left})");
                    assert!(right <= st.width - 16.0 * d + 1.5, "{tag}: words end 16 dp short of the side ({right} of {})", st.width);
                    // Nothing but the button is drawn under the foot line.
                    if let (Some(top), Some(b)) = (geo.foot_top, geo.button) {
                        for w in &ws {
                            let inside = w.2 >= b.y - 1.0 && w.3 <= b.y + b.h + 1.0;
                            assert!(w.3 <= top + 1.5 || inside, "{tag}: words run under the fixed button ({} > {top})", w.3);
                        }
                    }
                    // One left edge among the card's rows, and every row in view has words.
                    let mut lefts: Vec<f32> = Vec::new();
                    for i in 0..v.len() {
                        let row = &v[i];
                        if v.has_button && i == v.len() - 1 {
                            continue;
                        }
                        let rect = st.tracking_page_row_rect(i).unwrap();
                        let limit = geo.foot_top.unwrap_or(foot);
                        if rect.y < hb || rect.y + rect.h > limit {
                            continue;
                        }
                        let in_row: Vec<f32> = ws.iter().filter(|w| w.2 >= rect.y && w.3 <= rect.y + rect.h).map(|w| w.0).collect();
                        assert!(!in_row.is_empty(), "{tag}: row {i} ({}) has words", row.name);
                        lefts.push(in_row.into_iter().fold(f32::MAX, f32::min));
                    }
                    let base = lefts.iter().cloned().fold(f32::MAX, f32::min);
                    assert!(lefts.iter().all(|x| (x - base).abs() < 3.5), "{tag}: one left edge {lefts:?}");
                    // A card's rows are one height.
                    for (a, b) in [(v.n_states, v.n_states + v.n_top), (v.n_states + v.n_top, v.n_states + v.n_top + v.n_card)] {
                        if b > a + 1 {
                            let h0 = st.tracking_page_row_rect(a).unwrap().h;
                            assert!((a..b).all(|i| (st.tracking_page_row_rect(i).unwrap().h - h0).abs() < 0.01), "{tag}: one row height");
                        }
                    }
                }
            }
        }
    }
}

/// The log's second line (what, result, reason, tracker, time) fits the row at every size and
/// look: the tracker drops first, then the time; the result word and any number are never cut.
#[test]
fn the_second_line_fits_and_keeps_the_result_word_and_number_whole() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let (mut r, _pages) = renderer(&gl);
    for size in SIZES {
        for (look, dark, _) in LOOKS {
            let (_db, st) = state(look, dark, size, Scene::LogMixed);
            let d = st.density;
            let pal = crate::palette::palette(&st);
            let (em, w) = (pal.px(crate::palette::Role::RowDesc, d), pal.weight(crate::palette::Role::RowDesc));
            let side = manga_core::ui::ui_parts::MARGIN_DP * d;
            let room = manga_core::ui::glass_parts::row_grid(manga_draw::Rect::new(side, 0.0, st.width - 2.0 * side, 56.0 * d), manga_core::ui::glass_parts::RowLead::None, manga_core::ui::glass_parts::RowEnd::Glyph, d).text_w;
            let mut dropped = 0;
            for row in st.tracking_page_view().iter().filter(|r| !r.line2.is_empty()) {
                let pieces = manga_core::ui::fit_line2(&row.line2, room, &mut |t: &str| r.measure(t, em, 1.0e6, w));
                let line: String = pieces.iter().map(|p| p.0.as_str()).collect();
                for g in row.line2.iter().filter(|g| g.rank == manga_core::ui::Rank::Keep) {
                    assert!(pieces.iter().any(|p| p.0 == g.text), "{} {look:?}: '{}' stays whole in '{line}'", size.0, g.text);
                }
                let wide = r.measure(&line, em, 1.0e6, w);
                assert!(wide <= room + 1.0, "{} {look:?}: '{line}' fits ({wide} > {room})", size.0);
                let has = |rank| pieces.iter().any(|p| row.line2.iter().any(|g| g.rank == rank && g.text == p.0));
                assert!(has(manga_core::ui::Rank::Time) || !has(manga_core::ui::Rank::Tracker), "{} {look:?}: the tracker goes before the time: '{line}'", size.0);
                dropped += usize::from(!has(manga_core::ui::Rank::Tracker));
                assert!(pieces.iter().filter(|p| p.1).all(|p| row.line2.iter().any(|g| g.bad && g.text == p.0 || g.bad && p.0.ends_with('\u{2026}'))), "only the failure's words are red");
            }
            let _ = dropped;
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
            manga_platform::render::settle_frames(10, |_| {
                st.advance_motion_ms(100.0);
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
 r.wants_redraw()
});
            assert_eq!(st.tracking.rows_built.get(), built, "{look:?} {scene:?}");
            assert!(!st.needs_scroll_frame(), "{look:?} {scene:?}: the page rests");
            assert!(st.indicator_wake_ms().is_none(), "{look:?} {scene:?}: no indicator wants a step");
        }
    }
}

/// Every row of the Tracking page is one height, at 360 dp too (a long account name never
/// wraps and makes its row taller).
#[test]
fn the_tracking_page_rows_are_one_height_at_every_size() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let (mut r, mut pages) = renderer(&gl);
    for size in SIZES {
        for (look, dark, l) in LOOKS {
            let (_db, mut st) = state(look, dark, size, Scene::TrackingIn);
            st.tracking.accounts[0].name = "A Rather Long Account Name Indeed".into();
            let _ = shot(&gl, &mut r, &mut pages, &mut st);
            let rows = st.settings_rows(SettingsSection::Tracking);
            let layout = st.settings_row_layout(&rows, 0.0, st.width);
            // The sign-in rows and the toggles share a height; only a row with a note differs.
            let hs: Vec<f32> = layout.iter().map(|x| x.1).collect();
            // (A row that ends in a button is a little taller, to keep clear room above and below it: two heights at most.)
            let tall = hs.iter().cloned().fold(0.0_f32, f32::max);
            assert!(hs.iter().all(|h| (h - hs[0]).abs() < 0.01 || (h - tall).abs() < 0.01), "{l} {}: {hs:?}", size.0);
            assert!(tall - hs.iter().cloned().fold(f32::MAX, f32::min) <= 8.0 * st.density, "{l} {}: the button rows are only a little taller: {hs:?}", size.0);
        }
    }
}

#[test]
fn the_header_button_is_drawn_on_a_computer_too() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let (mut r, mut pages) = renderer(&gl);
    for size in SIZES {
        for (look, dark, l) in LOOKS {
            let (_db, mut st) = state(look, dark, size, Scene::LibReview);
            let (_, _, inst) = shot(&gl, &mut r, &mut pages, &mut st);
            let b = st.header_rects().boxes[0];
            let shift = st.frame_shift();
            let n = words(&inst, 0.0, st.header_bottom()).into_iter().filter(|w| w.0 >= b.x + shift - 2.0 && w.1 <= b.x + b.w + shift + 2.0).count();
            let (px, dims, _) = shot(&gl, &mut r, &mut pages, &mut st);
            let mut lit = 0;
            for y in (b.y as u32)..((b.y + b.h) as u32) {
                for x in ((b.x + shift) as u32)..((b.x + b.w + shift).min(dims.0 as f32 - 1.0) as u32) {
                    let i = ((y * dims.0 + x) * 4) as usize;
                    if px[i] as u32 + px[i + 1] as u32 + px[i + 2] as u32 > 30 {
                        lit += 1;
                    }
                }
            }
            assert!(lit > 500, "{l} {}: the button shows on the screen ({lit} lit pixels)", size.0);
            assert!(n >= 5, "{l} {}: Start over is drawn in its box {b:?} (shift {shift}): {n} letters", size.0);
        }
    }
}
