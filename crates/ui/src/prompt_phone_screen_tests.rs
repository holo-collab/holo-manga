//! The phone's own question box drawn by the real screen code on a 390 dp page at 2x (780 by
//! 1688) with a keyboard 300 dp tall under it: the private library's password (with and
//! without an error line), a name and an address, Modern dark and light with Frosted glass on
//! and off, and Classic. The phone's typing line is the keyboard's own view laid over the
//! field, so each picture gets a stand-in line drawn in the same place.
//! `PROMPT_SHOTS=/path/prefix` saves each as raw RGBA;
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu prompt_phone_screen`.

use manga_core::db::MangaDb;
use manga_core::model::Look;
use manga_core::ui::{AppCmd, AppState, PROMPT_ADD_CATEGORY, PROMPT_ADD_REPO};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::palette::palette;
use crate::settings_screen_tests::base;

const W: u32 = 780;
const H: u32 = 1688;
const D: f32 = 2.0;
const KEYBOARD_DP: f32 = 300.0;

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("PROMPT_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

/// A Library page with a box open: `ask` is the question, `typed` what is in the line (a stand-in
/// for the keyboard's own view), `error` why the last try failed.
fn picture(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, look: Look, dark: bool, frosted: bool, ask: AppCmd, typed: &str, error: &str, keyboard: bool) -> (AppState, Vec<u8>) {
    let (_db, mut st): (MangaDb, AppState) = base(dark, look);
    st.settings.frosted_glass = frosted;
    st.set_keyboard_height(if keyboard { KEYBOARD_DP * D } else { 0.0 });
    let ask = match ask {
        AppCmd::PromptPrivateUnlock { has_bio, .. } => AppCmd::PromptPrivateUnlock { has_bio, error: error.into() },
        AppCmd::PromptPrivateSetup { .. } => AppCmd::PromptPrivateSetup { error: error.into() },
        other => other,
    };
    st.cmds.push(ask);
    st.sync_prompt();
    st.on_prompt_text(typed.into());
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, &mut st);
        draw_line(gl, r, &mut batch, &st, typed);
        px = gl.capture((W, H));
        if !r.wants_redraw() {
            break;
        }
    }
    (st, px)
}

/// What the keyboard's own line shows over the field: the hint, or the letters (dots for a
/// hidden answer), in the colours the app hands it.
fn draw_line(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, letters: &str) {
    let (Some(p), Some(t)) = (st.phone_prompt.as_ref(), st.phone_prompt_rects()) else { return };
    let (ink, hint) = st.search_ink();
    let em = 16.0 * D;
    let x = t.field.x + manga_core::ui::glass_parts::TEXT_FIELD_PAD_DP * D;
    let base = t.field.y + t.field.h / 2.0 + r.ascent(em) * 0.4;
    batch.clear();
    if letters.is_empty() {
        r.text(gl, batch, &p.hint, x, base, em, t.field.w, Rgba::hex(hint), Weight::Regular);
    } else {
        let shown = if p.secret() { "•".repeat(letters.chars().count()) } else { letters.to_string() };
        r.text(gl, batch, &shown, x, base, em, t.field.w, Rgba::hex(ink), Weight::Regular);
    }
    r.draw_layer(gl, batch, (W as i32, H as i32), false);
}

fn at(px: &[u8], x: f32, y: f32) -> [u8; 3] {
    let i = ((y as usize) * W as usize + x as usize) * 4;
    [px[i], px[i + 1], px[i + 2]]
}

fn unlock() -> AppCmd {
    AppCmd::PromptPrivateUnlock { has_bio: false, error: String::new() }
}

fn category() -> AppCmd {
    AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "Add category".into(), hint: "Category name (e.g. Reading)...".into(), initial: String::new() }
}

fn repo() -> AppCmd {
    AppCmd::ShowTextPrompt { kind: PROMPT_ADD_REPO, title: "Add Extension Repo".into(), hint: "https://.../index.min.json".into(), initial: String::new() }
}

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

#[test]
fn pictures_of_the_box_in_every_look() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (look, dark, frosted, tag) in [
        (Look::Modern, true, true, "modern-dark-on"),
        (Look::Modern, true, false, "modern-dark-off"),
        (Look::Modern, false, true, "modern-light-on"),
        (Look::Modern, false, false, "modern-light-off"),
        (Look::Classic, true, true, "classic"),
    ] {
        for (name, ask, typed, error) in [
            ("unlock", unlock(), "", ""),
            ("unlock-typed", unlock(), "secret99", ""),
            ("unlock-error", unlock(), "", "Wrong password"),
            ("setup-mismatch", AppCmd::PromptPrivateSetup { error: String::new() }, "", "The two passwords didn't match. Try again."),
            ("category", category(), "", ""),
            ("category-typed", category(), "Weekend reads", ""),
            ("repo", repo(), "https://example.org/repo/index.min.json", ""),
        ] {
            let (st, px) = picture(&gl, &mut r, &mut pages, look, dark, frosted, ask, typed, error, true);
            let t = st.phone_prompt_rects().unwrap();
            assert!(t.panel.y + t.panel.h <= H as f32 - KEYBOARD_DP * D, "{tag} {name}: above the keyboard");
            save(&format!("{tag}-{name}"), &px);
        }
    }
}

#[test]
fn modern_is_rounded_and_classic_is_square_and_flat() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (st, px) = picture(&gl, &mut r, &mut pages, Look::Modern, dark, true, category(), "", "", true);
        let t = st.phone_prompt_rects().unwrap();
        let inside = at(&px, t.panel.x + t.panel.w * 0.5, t.panel.y + 6.0 * D);
        let corner = at(&px, t.panel.x + 1.0, t.panel.y + 1.0);
        assert_ne!(corner, inside, "dark {dark}: Modern's panel corner is rounded away");
        // The field is a filled capsule: its corner is the panel's colour, its middle is not.
        let panel_col = at(&px, t.field.x + t.field.w * 0.5, t.field.y - 4.0 * D);
        let field_mid = at(&px, t.field.x + t.field.w * 0.5, t.field.y + 4.0 * D);
        assert_ne!(field_mid, panel_col, "dark {dark}: the field is a filled shape");
        assert_eq!(at(&px, t.field.x + 1.0, t.field.y + 1.0), panel_col, "dark {dark}: the field's corners are round");
    }
    let (st, px) = picture(&gl, &mut r, &mut pages, Look::Classic, true, true, category(), "", "", true);
    let t = st.phone_prompt_rects().unwrap();
    let pal = palette(&st);
    let hex = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    assert_eq!(at(&px, t.panel.x + 6.0, t.panel.y + 6.0), hex(pal.glass), "Classic's panel is square, the alert's plain colour to its corners");
    assert_eq!(at(&px, t.field.x + 2.0, t.field.y + 2.0), hex(pal.bg), "a flat square field");
    assert_ne!(at(&px, t.field.x + 20.0, t.field.y + t.field.h - 1.0), hex(pal.bg), "with the accent line under it");
    // No shadow: just outside the panel is the dimmed page, the same on both sides (the page is
    // the same there; above and below it is not, rows of the list lie there).
    let mid = t.panel.y + t.panel.h * 0.5;
    let left = at(&px, t.panel.x - 6.0, mid);
    let right = at(&px, t.panel.x + t.panel.w + 6.0, mid);
    assert_eq!(left, right, "nothing soft round Classic's box");
}

#[test]
fn an_error_is_red_in_the_box_and_a_hint_is_grey() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for look in [Look::Modern, Look::Classic] {
        let (st, with) = picture(&gl, &mut r, &mut pages, look, true, true, unlock(), "", "Wrong password", true);
        let (_, without) = picture(&gl, &mut r, &mut pages, look, true, true, unlock(), "", "", true);
        let t = st.phone_prompt_rects().unwrap();
        let band = |px: &[u8]| -> usize {
            let mut n = 0;
            let y0 = t.panel.y + 50.0 * D;
            for y in (y0 as usize)..((y0 + 18.0 * D) as usize) {
                for x in (t.panel.x as usize)..((t.panel.x + t.panel.w) as usize) {
                    let [rr, g, b] = at(px, x as f32, y as f32);
                    if rr > 180 && g < 120 && b < 120 {
                        n += 1;
                    }
                }
            }
            n
        };
        assert!(band(&with) > 30, "{look:?}: a red line");
        assert_eq!(band(&without), 0, "{look:?}: the grey hint is not red");
    }
}

#[test]
fn without_a_keyboard_the_box_is_where_the_computers_is() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (st, px) = picture(&gl, &mut r, &mut pages, Look::Modern, true, true, category(), "", "", false);
    let t = st.phone_prompt_rects().unwrap();
    let (top, free) = st.question_area();
    assert_eq!(t, manga_core::ui::glass_parts::text_dialog(W as f32, free, false, D).moved(top));
    save("modern-dark-nokeyboard", &px);
    let _ = Rect::new(0.0, 0.0, 1.0, 1.0);
}

#[test]
fn classics_ok_is_the_accent_filled_square_and_cancel_a_flat_grey_one() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (st, px) = picture(&gl, &mut r, &mut pages, Look::Classic, true, true, category(), "", "", true);
    let t = st.phone_prompt_rects().unwrap();
    let pal = palette(&st);
    let hex = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    assert_eq!(at(&px, t.ok.x + 4.0, t.ok.y + 4.0), hex(pal.accent), "OK is filled to its square corner");
    assert_eq!(at(&px, t.cancel.x + 4.0, t.cancel.y + 4.0), hex(0x363639), "Cancel is the alert's flat grey to its square corner");
}

/// Classic is the light look: its question box has no glass, frost, shadow or rounded part, and
/// asks for no backdrop pass.
#[test]
fn classics_box_has_no_glass_shadow_or_rounding_and_needs_no_backdrop() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (ask, error) in [(category(), ""), (unlock(), "Wrong password")] {
        let (_db, mut st): (MangaDb, AppState) = base(true, Look::Classic);
        st.set_keyboard_height(KEYBOARD_DP * D);
        st.cmds.push(match ask {
            AppCmd::PromptPrivateUnlock { has_bio, .. } => AppCmd::PromptPrivateUnlock { has_bio, error: error.into() },
            other => other,
        });
        st.sync_prompt();
        assert!(st.phone_prompt.is_some());
        let mut batch = Batch::new();
        manga_platform::render::settle_frames(30, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
 r.wants_redraw()
});
        let shapes = batch.instances().to_vec();
        let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
        assert!(bad.is_empty(), "Classic's box draws parts it must not: {:?}", &bad[..bad.len().min(6)]);
        assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "Classic's box asks for a backdrop pass");
    }
}
