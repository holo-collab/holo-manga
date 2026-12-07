//! The version pick over a title's page, drawn by the real screen code in its three states
//! (loading, the versions, a failed fetch) in both looks, both themes, with Frosted glass on and
//! off, on the upright phone (a sheet), the phone on its side, the opened phone and a computer
//! window (a hung panel). `PICK_SHOTS=/path/prefix` saves each as `prefix-<name>.rgba`.

use manga_core::model::{Look, ThemeMode};
use manga_core::ui::modal_samples::{modal_sample, SampleSetup};
use manga_core::ui::{AppState, ModalKind};
use manga_draw::batch::{Instance, KIND_GLYPH};
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::jump_screen_tests::{differ, rest};

const SIZES: [(&str, f32, f32, f32, bool); 4] = [("phone", 780.0, 1688.0, 2.0, false), ("landscape", 1688.0, 780.0, 2.0, false), ("unfolded", 1080.0, 1296.0, 1.5625, false), ("desktop", 1280.0, 733.0, 1.0, true)];
const LOOKS: [(&str, Look, bool, bool); 5] =
    [("modern-dark", Look::Modern, false, true), ("modern-light", Look::Modern, true, true), ("plain-dark", Look::Modern, false, false), ("plain-light", Look::Modern, true, false), ("classic", Look::Classic, false, true)];
const STATES: [(&str, ModalKind); 3] = [("loading", ModalKind::PickLoading), ("list", ModalKind::PickList), ("failed", ModalKind::PickFailed)];

fn sample(kind: ModalKind, look: Look, light: bool, glass: bool, size: (&str, f32, f32, f32, bool)) -> AppState {
    let (_db, mut st) = modal_sample(kind, SampleSetup { look, frosted: glass, width: size.1, height: size.2, density: size.3, desktop: size.4 });
    st.settings.theme_mode = if light { ThemeMode::Light } else { ThemeMode::Dark };
    st
}

fn glyphs_in(shapes: &[Instance], area: Rect) -> usize {
    shapes.iter().filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0 && i.rect[0] >= area.x - 0.5 && i.rect[1] >= area.y - 0.5 && i.rect[0] + i.rect[2] <= area.x + area.w + 0.5 && i.rect[1] + i.rect[3] <= area.y + area.h + 0.5).count()
}

#[test]
fn the_pick_over_the_title_page_in_each_state_look_theme_and_size() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look, light, glass) in LOOKS {
            for (state, kind) in STATES {
                let name = format!("pick-{state}-{}-{tag}", size.0);
                let mut behind = sample(kind, look, light, glass, size);
                behind.close_jump_list();
                let (before, _) = rest(&gl, &mut r, &mut pages, &mut behind, false);
                let mut st = sample(kind, look, light, glass, size);
                assert_eq!(st.modal_shape().map(|(k, _)| k), Some(kind), "{name}");
                let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, false);
                assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
                if let Ok(prefix) = std::env::var("PICK_SHOTS") {
                    std::fs::write(format!("{prefix}-{name}.rgba"), &px).unwrap();
                }
                let l = st.jump_layout().expect("open");
                assert_eq!(l.hung, size.4 || size.1 / size.3 >= 580.0, "{name}: a sheet on the upright phone, a hung panel on wide screens");
                assert!(differ(&before, &px, st.width as u32, l.panel) > 0.15, "{name}: the panel is drawn over the page");
                let g = glyphs_in(&shapes, l.panel);
                let least = match kind {
                    ModalKind::PickLoading => 18,
                    ModalKind::PickFailed => 25,
                    _ => 60,
                };
                assert!(g >= least, "{name}: only {g} glyphs in the panel");
                if kind == ModalKind::PickLoading {
                    // The indicator turns a step at a time: the page asks to be drawn again for
                    // each step, not for a frame at every refresh.
                    assert!(st.indicator_drawn && st.indicator_wake_ms().is_some(), "{name}: the indicator asks for its next step");
                    assert!(!st.needs_scroll_frame(), "{name}: the indicator alone asks for no frame every refresh");
                } else {
                    // At rest nothing moves and nothing is asked for.
                    let (again, _) = rest(&gl, &mut r, &mut pages, &mut st, false);
                    assert!(px == again, "{name}: a second frame at rest is the same picture");
                    let (mut base, _) = (sample(kind, look, light, glass, size), ());
                    base.close_jump_list();
                    rest(&gl, &mut r, &mut pages, &mut base, false);
                    assert_eq!(st.needs_scroll_frame(), base.needs_scroll_frame(), "{name}: the panel asks for no frames of its own");
                }
                if look == Look::Classic {
                    let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
                    assert!(bad.is_empty(), "{name}: {} parts Classic must not draw: {:?}", bad.len(), &bad[..bad.len().min(6)]);
                    assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "{name}: Classic asks for a backdrop pass");
                }
            }
        }
    }
}
