//! The Extensions page's rows drawn by the real screen code: installed, installed with an update
//! waiting, not installed and a long name, then the more menu and the question before Remove, in
//! both looks on the phone and a computer window. `EXT_SHOTS=/path/prefix` saves each as
//! `prefix-<name>.rgba`. Each row keeps the height of a not-installed row, the text button where
//! an available row's is, and the words never run into the more button.

use manga_core::model::Look;
use manga_core::ui::modal_samples::{modal_sample, sample_extensions, SampleSetup};
use manga_core::ui::{AppState, ModalKind};
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::jump_screen_tests::rest;

const SIZES: [(&str, f32, f32, f32, bool); 3] = [("phone360", 720.0, 1560.0, 2.0, false), ("phone390", 780.0, 1688.0, 2.0, false), ("desktop", 1280.0, 733.0, 1.0, true)];
const LOOKS: [(&str, Look); 2] = [("modern", Look::Modern), ("classic", Look::Classic)];

#[test]
fn installed_update_menu_and_question_states_keep_the_rows_gaps_in_both_looks() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look) in LOOKS {
            let s = SampleSetup { look, frosted: true, width: size.1, height: size.2, density: size.3, desktop: size.4 };
            // The page itself: the sample's page with nothing open.
            let (_db, mut st) = modal_sample(ModalKind::ExtMenu, s);
            st.close_modals_for_sample();
            check_rows(&mut r, &st, &format!("{}-{tag}", size.0));
            let (px, _) = rest(&gl, &mut r, &mut pages, &mut st, false);
            save(&format!("rows-{}-{tag}", size.0), &px);
            for (state, kind) in [("menu", ModalKind::ExtMenu), ("question", ModalKind::ExtRemove)] {
                let (_db, mut st) = modal_sample(kind, s);
                assert_eq!(st.modal_shape().map(|(k, _)| k), Some(kind), "{state} {tag} {}", size.0);
                let (px, _) = rest(&gl, &mut r, &mut pages, &mut st, false);
                assert!(px.iter().any(|&b| b != 0));
                save(&format!("{state}-{}-{tag}", size.0), &px);
            }
        }
    }
}

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("EXT_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

/// Measures every sample row: same height whatever its state, the more button 8 dp from the text
/// button, inside the row with room above and below, and the page's right margin kept.
fn check_rows(r: &mut Renderer, st: &AppState, name: &str) {
    let d = st.density;
    let list = st.filtered_repo_extensions();
    assert_eq!(list.len(), sample_extensions().len(), "{name}");
    let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
    for (i, e) in list.iter().enumerate() {
        let (fx, fw) = st.ext_item_frame(i, counts);
        let top = st.ext_list_start() + st.ext_item_y(i, counts);
        let row = Rect::new(fx, top, fw, st.ext_row_dp() * d);
        let (main, more) = st.ext_row_buttons(fx, fw, top, e.installed_code > 0);
        let avail = st.ext_row_buttons(fx, fw, top, false).0;
        // The text button sits inside its card with the same inset as the row's left side.
        let card = st.ext_row_card(fx, fw, top);
        let shift = fx + fw - 14.0 * d - (main.x + main.w);
        let (left, right) = (fx + 14.0 * d + shift - card.x, card.x + card.w - (main.x + main.w));
        assert!(main.x + main.w <= card.x + card.w - 8.0 * d, "{name} {}: the text button is inside its card", e.name);
        assert!((left - right).abs() < 0.5, "{name} {}: right inset {right} equals left inset {left}", e.name);
        assert_eq!(main, avail, "{name} {}: the text button is where an available row's is", e.name);
        assert!(main.x + main.w <= row.x + row.w - 8.0 * d, "{name} {}: right margin", e.name);
        assert!(main.y >= row.y + 8.0 * d && main.y + main.h <= row.y + row.h - 8.0 * d, "{name} {}: room above and below", e.name);
        match more {
            Some(m) => {
                assert!(e.installed_code > 0);
                assert!((main.x - (m.x + m.w) - manga_core::ui::EXT_ROW_MORE_GAP_DP * d).abs() < 0.5, "{name} {}: the shared gap between the two buttons", e.name);
                assert!(m.y == main.y && m.h == main.h, "{name} {}: level with the text button", e.name);
                // The words end before the more button, with the gap.
                let words_right = fx + fw - (if st.glass_page() { 164.0 } else { 168.0 }) * d - 0.0;
                assert!(words_right - st.ext_more_cut(true) <= m.x, "{name} {}: words stop before the more button", e.name);
            }
            None => assert!(e.installed_code == 0),
        }
        // The words fit: an update row's name and its version line are never cut on a phone.
        if st.glass_page() && e.name == "Update Site" {
            let pal = crate::palette::palette(st);
            let sh = shift;
            let tw = fw - 164.0 * d - 2.0 * sh - st.ext_more_cut(true);
            let nw = r.measure(&e.name, pal.px(crate::palette::Role::RowTitle, d), 1000.0, pal.weight(crate::palette::Role::RowTitle));
            assert!(nw <= tw, "{name}: the name {nw} fits in {tw}");
            let sub = AppState::ext_row_subtitle(e, 0);
            let version = sub.split(" · ").next().unwrap().to_string();
            let vw = r.measure(&version, pal.px(crate::palette::Role::Meta, d), 1000.0, pal.weight(crate::palette::Role::Meta));
            assert!(vw <= tw, "{name}: the versions '{version}' {vw} fit in {tw}");
        }
    }
}

/// The second line of an installed or available row as the page shows it.
fn shown_second_line(r: &mut Renderer, st: &AppState, e: &manga_core::model::RepoExtension, room: f32) -> String {
    let pal = crate::palette::palette(st);
    let d = st.density;
    let (px, w) = (pal.px(crate::palette::Role::Meta, d), pal.weight(crate::palette::Role::Meta));
    AppState::ext_row_subtitle_fit(e, 0, room, &mut |t| r.measure(t, px, 10_000.0, w))
}

/// On a 360 and a 390 dp phone, in Modern light and dark and in Classic, every row's second line
/// is shown whole: it gives up its language before it is cut in the middle of a word, the version
/// always stays, and the room is the one the drawing uses (text to the more button, or to the text
/// button for a row without one).
#[test]
fn second_lines_are_never_cut_on_a_phone_in_any_look() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in &SIZES[..2] {
        for (tag, look, dark) in [("modern-light", Look::Modern, false), ("modern-dark", Look::Modern, true), ("classic", Look::Classic, true)] {
            let s = SampleSetup { look, frosted: true, width: size.1, height: size.2, density: size.3, desktop: size.4 };
            let (_db, mut st) = modal_sample(ModalKind::ExtMenu, s);
            st.close_modals_for_sample();
            st.settings.theme_mode = if dark { manga_core::model::ThemeMode::Dark } else { manga_core::model::ThemeMode::Light };
            let d = st.density;
            let pal = crate::palette::palette(&st);
            let counts = AppState::ext_group_counts(&st.filtered_repo_extensions_counted());
            for (i, e) in st.filtered_repo_extensions().iter().enumerate() {
                let (_fx, fw) = st.ext_item_frame(i, counts);
                let room = st.ext_row_words_w(fw, e.installed_code > 0);
                let line = shown_second_line(&mut r, &st, e, room);
                let w = r.measure(&line, pal.px(crate::palette::Role::Meta, d), 10_000.0, pal.weight(crate::palette::Role::Meta));
                let name = format!("{} {tag} {}", size.0, e.name);
                assert!(w <= room, "{name}: '{line}' is {w} wide in {room}");
                assert!(line.starts_with('v'), "{name}: the version stays in '{line}'");
                assert!(!line.contains('\u{2026}'), "{name}: '{line}' is not cut");
            }
            if std::env::var("EXT_SHOTS").is_ok() {
                let (px, _) = rest(&gl, &mut r, &mut pages, &mut st, false);
                save(&format!("lines-{}-{tag}", size.0), &px);
            }
        }
    }
}
