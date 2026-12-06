//! The subtitle button's list with the file's own subtitle and spoken-language tracks, and the
//! 30-second message for a video that dries up in the middle, drawn by the real screen code in both looks, both themes, with Frosted glass on and off, on the upright
//! phone (a sheet), the phone on its side, the opened phone and a computer window (a hung panel).
//! `FILE_TRACKS_SHOTS=/path/prefix` saves each as `prefix-<name>.rgba`.

use manga_core::db::MangaDb;
use manga_core::model::{Look, ThemeMode};
use manga_core::player::TorrentStats;
use manga_core::ui::modal_samples::{file_tracks_player, versions_player, SampleSetup};
use manga_core::ui::AppState;
use manga_draw::batch::{Instance, KIND_GLYPH};
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::jump_screen_tests::{differ, rest};

/// (name, width, height, density, desktop)
const SIZES: [(&str, f32, f32, f32, bool); 4] = [("phone", 780.0, 1688.0, 2.0, false), ("landscape", 1688.0, 780.0, 2.0, false), ("unfolded", 1080.0, 1296.0, 1.5625, false), ("desktop", 1280.0, 733.0, 1.0, true)];
/// (tag, look, light theme, frosted glass)
const LOOKS: [(&str, Look, bool, bool); 5] =
    [("modern-dark", Look::Modern, false, true), ("modern-light", Look::Modern, true, true), ("plain-dark", Look::Modern, false, false), ("plain-light", Look::Modern, true, false), ("classic", Look::Classic, false, true)];

fn save(name: &str, px: &[u8]) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("FILE_TRACKS_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

fn player(look: Look, light: bool, glass: bool, size: (&str, f32, f32, f32, bool)) -> (MangaDb, AppState) {
    let (db, mut st) = file_tracks_player(SampleSetup { look, frosted: glass, width: size.1, height: size.2, density: size.3, desktop: size.4 });
    st.settings.theme_mode = if light { ThemeMode::Light } else { ThemeMode::Dark };
    st.cmds.clear();
    (db, st)
}

fn glyphs_in(shapes: &[Instance], area: Rect) -> Vec<Instance> {
    shapes
        .iter()
        .filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0 && i.rect[0] >= area.x - 0.5 && i.rect[1] >= area.y - 0.5 && i.rect[0] + i.rect[2] <= area.x + area.w + 0.5 && i.rect[1] + i.rect[3] <= area.y + area.h + 0.5)
        .copied()
        .collect()
}

#[test]
fn the_subtitle_list_with_file_tracks_in_each_look_theme_and_size() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look, light, glass) in LOOKS {
            let (_d0, mut closed) = player(look, light, glass, size);
            let (before, _) = rest(&gl, &mut r, &mut pages, &mut closed, true);
            let (_d1, mut st) = player(look, light, glass, size);
            st.open_subtitles_list();
            let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, true);
            let name = format!("subtitles-{}-{tag}", size.0);
            save(&name, &px);
            let l = st.jump_layout().expect("open");
            assert_eq!(l.hung, size.4 || size.1 / size.3 >= 580.0, "{name}: a sheet on the upright phone, a hung panel on wide screens");
            assert!(differ(&before, &px, st.width as u32, l.panel) > 0.15, "{name}: the panel is drawn over the video");
            // Six rows of two lines and a heading with its count.
            assert_eq!(st.subtitle_rows().len(), 6);
            let g = glyphs_in(&shapes, l.panel);
            assert!(g.len() > 90, "{name}: only {} glyphs", g.len());
            // At rest nothing moves and nothing is asked for.
            assert!(!st.needs_scroll_frame() && !r.wants_redraw(), "{name}: at rest");
            let (again, _) = rest(&gl, &mut r, &mut pages, &mut st, true);
            assert!(px == again, "{name}: a second frame at rest is the same picture");
            if look == Look::Classic {
                let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
                assert!(bad.is_empty(), "{name}: {} parts Classic must not draw: {:?}", bad.len(), &bad[..bad.len().min(6)]);
                assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "{name}: Classic asks for a backdrop pass");
            }
        }
    }
}

#[test]
fn the_subtitle_button_shows_it_is_on_when_a_file_track_is_shown() {
    // The CC button lights for the file's own subtitles as for a fetched file's.
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let size = SIZES[1];
    let (_d, mut off) = player(Look::Modern, false, true, size);
    off.player.as_mut().unwrap().file_sub = None;
    let (a, _) = rest(&gl, &mut r, &mut pages, &mut off, true);
    let (_d, mut on) = player(Look::Modern, false, true, size);
    let (b, _) = rest(&gl, &mut r, &mut pages, &mut on, true);
    let button = on.player_subs_rect();
    assert!(differ(&a, &b, on.width as u32, button) > 0.001, "the button looks different when a file subtitle is shown");
}

#[test]
fn the_card_for_a_video_that_dried_up_in_the_middle_in_each_look_and_size() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look, light, glass) in LOOKS {
            let setup = SampleSetup { look, frosted: glass, width: size.1, height: size.2, density: size.3, desktop: size.4 };
            let make = || {
                let (db, mut st) = versions_player(setup);
                st.settings.theme_mode = if light { ThemeMode::Light } else { ThemeMode::Dark };
                st.pick_version(0);
                st.on_video_resolved(r#"{"token":"tio|0000000000000000000000000000000000000001|0","title":"x","url":"http://127.0.0.1:1/s/x.mkv","headers":{},"subtitles":[]}"#, "");
                st.on_playback_state(true, false, 60_000, 1_400_000, 1920, 1080, &db);
                st.on_playback_state(true, true, 60_000, 1_400_000, 1920, 1080, &db);
                st
            };
            let mut bare = make();
            let (none, _) = rest(&gl, &mut r, &mut pages, &mut bare, true);
            let mut st = make();
            st.on_torrent_stats(TorrentStats { down_bps: 0, sharers: 2, have_bytes: 90_000_000, waited_ms: 200_000, since_last_byte_ms: 31_000, ..Default::default() });
            assert!(st.player_torrent_message(), "{tag}: the card is asked for");
            let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, true);
            let name = format!("dried-{}-{tag}", size.0);
            save(&name, &px);
            let card = st.player_torrent_card();
            assert!(differ(&none, &px, st.width as u32, card) > 0.15, "{name}: the card is drawn");
            let g = glyphs_in(&shapes, card);
            assert!(g.len() >= 30, "{name}: the message and the button words ({} glyphs)", g.len());
            // Bytes arrive: the card goes.
            st.on_torrent_stats(TorrentStats { down_bps: 500_000, sharers: 2, have_bytes: 91_000_000, waited_ms: 201_000, since_last_byte_ms: 200, ..Default::default() });
            let (after, _) = rest(&gl, &mut r, &mut pages, &mut st, true);
            assert!(differ(&px, &after, st.width as u32, card) > 0.1, "{name}: the card is gone when bytes arrive");
        }
    }
}
