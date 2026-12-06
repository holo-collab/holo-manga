//! The Torrentio add-on's version list, the loading line and the 30-second message, drawn by the
//! real screen code in both looks, both themes, with Frosted glass on and off, on the upright
//! phone (a sheet), the phone on its side, the opened phone and a computer window (a hung panel).
//! `VERSIONS_SHOTS=/path/prefix` saves each as `prefix-<name>.rgba`.

use manga_core::db::MangaDb;
use manga_core::model::{Look, ThemeMode};
use manga_core::player::TorrentStats;
use manga_core::ui::modal_samples::{versions_player, SampleSetup};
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
    if let Ok(prefix) = std::env::var("VERSIONS_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

fn player(look: Look, light: bool, glass: bool, size: (&str, f32, f32, f32, bool)) -> (MangaDb, AppState) {
    let (db, mut st) = versions_player(SampleSetup { look, frosted: glass, width: size.1, height: size.2, density: size.3, desktop: size.4 });
    st.settings.theme_mode = if light { ThemeMode::Light } else { ThemeMode::Dark };
    st.cmds.clear();
    (db, st)
}

/// A version picked and loading, the add-on's numbers in.
fn loading(look: Look, light: bool, glass: bool, size: (&str, f32, f32, f32, bool), stats: Option<TorrentStats>) -> AppState {
    let (_db, mut st) = player(look, light, glass, size);
    st.pick_version(0);
    if let Some(s) = stats {
        st.on_torrent_stats(s);
    }
    st
}

fn quiet() -> TorrentStats {
    TorrentStats { down_bps: 0, sharers: 2, have_bytes: 0, waited_ms: 31_000, blocked: false, ..Default::default() }
}

fn glyphs_in(shapes: &[Instance], area: Rect) -> Vec<Instance> {
    shapes
        .iter()
        .filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0 && i.rect[0] >= area.x - 0.5 && i.rect[1] >= area.y - 0.5 && i.rect[0] + i.rect[2] <= area.x + area.w + 0.5 && i.rect[1] + i.rect[3] <= area.y + area.h + 0.5)
        .copied()
        .collect()
}

#[test]
fn the_version_list_in_each_look_theme_and_size() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look, light, glass) in LOOKS {
            let (_d0, mut closed) = player(look, light, glass, size);
            let (before, _) = rest(&gl, &mut r, &mut pages, &mut closed, true);
            let (_d1, mut st) = player(look, light, glass, size);
            st.open_versions_list();
            let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, true);
            let name = format!("versions-{}-{tag}", size.0);
            save(&name, &px);
            let l = st.jump_layout().expect("open");
            assert_eq!(l.hung, size.4 || size.1 / size.3 >= 580.0, "{name}: a sheet on the upright phone, a hung panel on wide screens");
            assert!(differ(&before, &px, st.width as u32, l.panel) > 0.15, "{name}: the panel is drawn over the video");
            // The words: two lines per row, a heading with its count.
            let g = glyphs_in(&shapes, l.panel);
            assert!(g.len() > 40, "{name}: only {} glyphs", g.len());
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
fn the_loading_line_and_the_thirty_second_message_in_each_look_and_size() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look, light, glass) in LOOKS {
            let d = size.3;
            let mut bare = loading(look, light, glass, size, None);
            let (none, _) = rest(&gl, &mut r, &mut pages, &mut bare, true);
            // The line.
            let mut st = loading(look, light, glass, size, Some(TorrentStats { down_bps: 2_400_000, sharers: 37, have_bytes: 1_000, waited_ms: 4_000, blocked: false, ..Default::default() }));
            assert_eq!(st.player_torrent_line().as_deref(), Some("2.4 MB/s · 37 sharers"));
            let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, true);
            let name = format!("loading-{}-{tag}", size.0);
            save(&name, &px);
            let b = st.player_torrent_line_rect();
            assert!(differ(&none, &px, st.width as u32, b) > 0.01, "{name}: the line is drawn");
            let g = glyphs_in(&shapes, b);
            assert!(g.len() >= 15, "{name}: the words are inside their place ({} glyphs)", g.len());
            let (x0, x1) = (g.iter().map(|i| i.rect[0]).fold(f32::MAX, f32::min), g.iter().map(|i| i.rect[0] + i.rect[2]).fold(f32::MIN, f32::max));
            assert!(((x0 + x1) * 0.5 - (b.x + b.w * 0.5)).abs() <= 2.0 * d, "{name}: the line is centred under the spinner");
            // The message.
            let mut st = loading(look, light, glass, size, Some(quiet()));
            assert!(st.player_torrent_message());
            let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, true);
            let name = format!("quiet-{}-{tag}", size.0);
            save(&name, &px);
            let (card, btn) = (st.player_torrent_card(), st.player_torrent_button());
            assert!(card.y + card.h <= st.height - st.bot_ins, "{name}: the card is on the screen");
            assert!(differ(&none, &px, st.width as u32, card) > 0.15, "{name}: the card is drawn");
            let g = glyphs_in(&shapes, card);
            assert!(g.len() >= 30, "{name}: the message and the button words ({} glyphs)", g.len());
            // The words keep the corner gap from the card's side.
            let left = g.iter().map(|i| i.rect[0]).fold(f32::MAX, f32::min) - card.x;
            let right = card.x + card.w - g.iter().map(|i| i.rect[0] + i.rect[2]).fold(f32::MIN, f32::max);
            assert!(left / d >= 15.0 && right / d >= 15.0, "{name}: words {:.1} and {:.1} dp from the card's sides", left / d, right / d);
            let inside_btn = glyphs_in(&shapes, btn);
            assert!(inside_btn.len() >= 15, "{name}: the button's words are inside the button");
            if look == Look::Classic {
                let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
                assert!(bad.is_empty(), "{name}: {} parts Classic must not draw: {:?}", bad.len(), &bad[..bad.len().min(6)]);
                assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "{name}: Classic asks for a backdrop pass");
            }
        }
    }
}

#[test]
fn the_message_goes_when_bytes_arrive_and_the_paused_line_reads() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let size = SIZES[0];
    let mut st = loading(Look::Modern, false, true, size, Some(quiet()));
    let (with, _) = rest(&gl, &mut r, &mut pages, &mut st, true);
    st.on_torrent_stats(TorrentStats { down_bps: 500_000, sharers: 3, have_bytes: 400_000, waited_ms: 32_000, blocked: false, ..Default::default() });
    assert!(!st.player_torrent_message());
    let (without, _) = rest(&gl, &mut r, &mut pages, &mut st, true);
    assert!(differ(&with, &without, st.width as u32, st.player_torrent_card()) > 0.05, "the card is gone");
    st.on_torrent_stats(TorrentStats { blocked: true, ..quiet() });
    assert_eq!(st.player_torrent_line().as_deref(), Some("Paused on mobile data"));
    let (paused, _) = rest(&gl, &mut r, &mut pages, &mut st, true);
    save("paused-phone-modern", &paused);
    assert!(differ(&without, &paused, st.width as u32, st.player_torrent_line_rect()) > 0.01);
}
