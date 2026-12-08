//! The add-on's languages, drawn by the real screen code: the version list with language marks
//! and its "Show N hidden versions" row (over a title's page and inside the player), the
//! settings page with its three language rows, and one pick list over it; both looks, phone and
//! computer width. `TIO_LANG_SHOTS=/path/prefix` saves each as `prefix-<name>.rgba`.

use manga_core::model::Look;
use manga_core::ui::modal_samples::{language_settings, modal_sample, SampleSetup};
use manga_core::ui::{AppState, ModalKind};
use manga_draw::batch::{Instance, KIND_GLYPH};
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::jump_screen_tests::{differ, rest};

const SIZES: [(&str, f32, f32, f32, bool); 2] = [("phone", 780.0, 1688.0, 2.0, false), ("desktop", 1280.0, 733.0, 1.0, true)];
const LOOKS: [(&str, Look); 2] = [("modern", Look::Modern), ("classic", Look::Classic)];

fn setup(look: Look, size: (&str, f32, f32, f32, bool)) -> SampleSetup {
    SampleSetup { look, frosted: true, width: size.1, height: size.2, density: size.3, desktop: size.4 }
}

fn glyphs_in(shapes: &[Instance], area: Rect) -> usize {
    shapes.iter().filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0 && i.rect[0] >= area.x - 0.5 && i.rect[1] >= area.y - 0.5 && i.rect[0] + i.rect[2] <= area.x + area.w + 0.5 && i.rect[1] + i.rect[3] <= area.y + area.h + 0.5).count()
}

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("TIO_LANG_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

#[test]
fn version_lists_with_language_marks_and_the_hidden_row_draw_in_both_looks_and_widths() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look) in LOOKS {
            for (kname, kind) in [("pick", ModalKind::PickList), ("player", ModalKind::Versions)] {
                let name = format!("versions-{kname}-{}-{tag}", size.0);
                let mut behind = modal_sample(kind, setup(look, size)).1;
                behind.close_jump_list();
                let (before, _) = rest(&gl, &mut r, &mut pages, &mut behind, false);
                let mut st = modal_sample(kind, setup(look, size)).1;
                assert_eq!(st.modal_shape().map(|(k, _)| k), Some(kind), "{name}");
                let list = st.jump_rows().unwrap().clone();
                assert!(list.count.ends_with("hidden"), "{name}: the count says how many are hidden: {}", list.count);
                assert!(list.rows.last().is_some_and(|r| r.name.starts_with("Show ") && r.name.ends_with(" hidden versions")), "{name}");
                assert!(list.rows.iter().any(|r| r.lang == "Japanese + English") && list.rows.iter().any(|r| r.lang == "Dual audio"), "{name}");
                let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, false);
                save(&name, &px);
                let l = st.jump_layout().unwrap();
                assert!(differ(&before, &px, st.width as u32, l.panel) > 0.15, "{name}");
                assert!(glyphs_in(&shapes, l.panel) >= 60, "{name}");
                // The last row is reachable and drawn at the end of the list.
                st.sample_scroll(1.0);
                let (_, end) = rest(&gl, &mut r, &mut pages, &mut st, false);
                let last = st.jump_row_rect(list.rows.len() - 1).unwrap();
                assert!(last.y + last.h <= l.list.y + l.list.h + 0.5 && last.y >= l.list.y - 0.5, "{name}: the last row is wholly in view at the end");
                assert!(glyphs_in(&end, last) >= 15, "{name}: the show row's words are drawn");
                if look == Look::Classic {
                    let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
                    assert!(bad.is_empty(), "{name}: {:?}", &bad[..bad.len().min(6)]);
                }
            }
        }
    }
}

/// The page scrolled to its end (the page measures itself while it is drawn).
fn to_end(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) {
    rest(gl, r, pages, st, false);
    st.scroll_y = st.max_scroll.max(0.0);
}

fn settings_state(look: Look, size: (&str, f32, f32, f32, bool), open: bool) -> AppState {
    let (_db, mut st) = language_settings(setup(look, size));
    if open {
        st.on_language_row(manga_core::ui::ROW_SHOW);
    }
    st
}

#[test]
fn the_three_language_rows_and_a_pick_list_draw_in_both_looks_and_widths() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look) in LOOKS {
            let name = format!("settings-{}-{tag}", size.0);
            let mut st = settings_state(look, size, false);
            let rows = st.settings_rows(manga_core::ui::SettingsSection::Torrentio);
            let at = rows.iter().position(|r| r.0 == "Show versions in").expect("the rows are there");
            assert_eq!(rows.len() - at, 3);
            // Scroll the page to its end so the three rows are in view.
            to_end(&gl, &mut r, &mut pages, &mut st);
            let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, false);
            save(&name, &px);
            assert!(px.iter().any(|&b| b != 0), "{name}");
            for k in 0..3 {
                let row = st.settings_row_rect(manga_core::ui::SettingsSection::Torrentio, at + k);
                assert!(row.y >= 0.0 && row.y + row.h <= st.height, "{name}: row {k} is on screen: {row:?}");
                assert!(glyphs_in(&shapes, row) >= 8, "{name}: row {k} has its words");
            }
            if look == Look::Classic {
                let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
                assert!(bad.is_empty(), "{name}: {:?}", &bad[..bad.len().min(6)]);
            }
            let lname = format!("languagelist-{}-{tag}", size.0);
            let mut behind = settings_state(look, size, false);
            to_end(&gl, &mut r, &mut pages, &mut behind);
            let (before, _) = rest(&gl, &mut r, &mut pages, &mut behind, false);
            let mut st = settings_state(look, size, false);
            to_end(&gl, &mut r, &mut pages, &mut st);
            st.on_language_row(manga_core::ui::ROW_SHOW);
            assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::LanguageList), "{lname}");
            let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, false);
            save(&lname, &px);
            let l = st.jump_layout().unwrap();
            assert!(differ(&before, &px, st.width as u32, l.panel) > 0.15, "{lname}");
            assert!(glyphs_in(&shapes, l.panel) >= 30, "{lname}");
            let (again, _) = rest(&gl, &mut r, &mut pages, &mut st, false);
            assert!(px == again, "{lname}: a second frame at rest is the same picture");
            if look == Look::Classic {
                let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
                assert!(bad.is_empty(), "{lname}: {:?}", &bad[..bad.len().min(6)]);
            }
        }
    }
}
