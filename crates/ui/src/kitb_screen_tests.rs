//! The parts of Apple's kit that job B brought in line: grouped lists (corners, lines, the
//! marks at a row's end), text sizes, menus, alerts, sheets and empty pages. Each test draws
//! the real screen on a 390 dp phone at 2x (780 by 1688) and reads pixels.
//! `KITB_SHOTS=/path/prefix` saves each picture as raw RGBA (`prefix-<name>.rgba`).

use manga_core::model::Look;
use manga_core::ui::{AppState, SettingsSection};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::palette::palette;
use crate::settings_screen_tests::settings_state;

pub(crate) const W: u32 = 780;
pub(crate) const H: u32 = 1688;
const D: f32 = 2.0;

pub(crate) fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

pub(crate) fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture((W, H));
        if !r.wants_redraw() {
            break;
        }
    }
    px
}

/// A picture of a screen whose overlay opens with a motion: the motion is run on to its end
/// (time is moved by hand, as the motion tests do), then drawn.
pub(crate) fn settled(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    shot(gl, r, pages, st);
    for _ in 0..12 {
        st.advance_motion_ms(100.0);
    }
    shot(gl, r, pages, st)
}

pub(crate) fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("KITB_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

pub(crate) fn px_at(px: &[u8], x: f32, y: f32) -> [u8; 3] {
    let (x, y) = ((x as usize).min(W as usize - 1), (y as usize).min(H as usize - 1));
    let i = (y * W as usize + x) * 4;
    [px[i], px[i + 1], px[i + 2]]
}

pub(crate) fn near(a: [u8; 3], hex: u32, tol: i32) -> bool {
    let want = [(hex >> 16) as i32, (hex >> 8 & 0xFF) as i32, (hex & 0xFF) as i32];
    (0..3).all(|i| (a[i] as i32 - want[i]).abs() <= tol)
}

#[test]
fn a_card_has_apples_big_corners_and_its_lines_start_at_the_words_and_stop_short_of_the_edge() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = settings_state(dark, Look::Modern, None);
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("hub-{}", if dark { "dark" } else { "light" }), &px);
        let pal = palette(&st);
        let (d, hb) = (st.density, st.header_bottom());
        let hub = st.hub_info();
        let first = st.hub_card_rect(0);
        let top = hb + hub.tops[0] - st.scroll_y;
        // The corner: 26 dp round. A point 7 dp in from both sides of the corner is outside a
        // 26 dp curve (about 27 dp from its centre) but inside the old 20 dp one.
        let c = px_at(&px, first.x + 7.0 * d, top + 7.0 * d);
        assert!(!near(c, pal.card, 3), "dark={dark}: the card's corner is not round enough: {c:?}");
        let inside = px_at(&px, first.x + 14.0 * d, top + 14.0 * d);
        assert!(near(inside, pal.card, 3), "dark={dark}: {inside:?}");
        // The line above the second row: card colour at the edge, line colour from the words
        // to 16 dp short of the right edge, card colour again after that.
        let y = hb + hub.tops[1] - st.scroll_y;
        let g = st.hub_row_grid(1);
        let line_y = y + 0.5 * d;
        let at = |x: f32| px_at(&px, x, line_y);
        assert!(near(at(first.x + 8.0 * d), pal.card, 3), "dark={dark}: no line under the icon, {:?}", at(first.x + 8.0 * d));
        assert!(near(at(g.text_x - 6.0 * d), pal.card, 3), "dark={dark}: the line starts at the words, {:?}", at(g.text_x - 6.0 * d));
        assert!(near(at(g.text_x + 20.0 * d), pal.row_div, 4), "dark={dark}: {:?}", at(g.text_x + 20.0 * d));
        let right = first.x + first.w;
        assert!(near(at(right - 22.0 * d), pal.row_div, 4), "dark={dark}: {:?}", at(right - 22.0 * d));
        assert!(near(at(right - 10.0 * d), pal.card, 3), "dark={dark}: the line stops 16 dp short, {:?}", at(right - 10.0 * d));
    }
}

#[test]
fn a_pick_list_row_ends_in_a_grey_value_and_pop_up_arrows_and_a_page_row_in_a_chevron() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (_db, mut st) = settings_state(true, Look::Modern, Some(SettingsSection::Player));
    let px = shot(&gl, &mut r, &mut pages, &mut st);
    save("player-dark", &px);
    let pal = palette(&st);
    let d = st.density;
    let sec = SettingsSection::Player;
    let rows = st.settings_rows(sec);
    // Row 0 (preferred quality) opens a pick list.
    assert!(st.setting_choice_at(sec, 0).is_some());
    let rect = st.settings_row_rect(sec, 0);
    let card = st.card_row_rect(rect);
    let end = crate::draw_ui::settings_row_grid(&mut r, pal, d, card, &rows[0].2).end.unwrap();
    let cx = end.x + end.w - 12.0 * d - 4.5 * d;
    let cy = end.y + end.h * 0.5;
    let ink = |x: f32, y: f32| !near(px_at(&px, x, y), pal.card, 12);
    assert!(ink(cx, cy - 6.2 * d) && ink(cx, cy + 6.2 * d), "an arrow up and one down");
    assert!(!ink(cx, cy), "and a gap between them");
    // The value is grey, not the accent: its ink is as neutral as the grey text colour.
    let value_w = crate::draw_ui::settings_value_w(&mut r, pal, d, &rows[0].2);
    let vx = crate::draw_ui::row_value_right(end, d, true) - value_w * 0.5;
    let mut best = [0u8; 3];
    for dx in -20..20 {
        for dy in -10..10 {
            let p = px_at(&px, vx + dx as f32, cy + dy as f32);
            if (p[0] as i32 + p[1] as i32 + p[2] as i32) > (best[0] as i32 + best[1] as i32 + best[2] as i32) {
                best = p;
            }
        }
    }
    assert!(near(best, pal.sub, 40), "the value's ink is the grey text colour {:06x}, not blue: {best:?}", pal.sub);
}

#[test]
fn an_alert_has_a_left_aligned_title_and_message_and_two_capsules_side_by_side() {
    use crate::pages_screen_tests::history_state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = history_state(dark, Look::Modern);
        // One plain frame first, so the question opens over a page the screen has already seen.
        shot(&gl, &mut r, &mut pages, &mut st);
        st.history_dialog = Some(manga_core::ui::HistoryDialog { count: 6, title: "Clear manga history?".into(), text: "This removes 6 entries. Your library and downloads stay as they are.".into() });
        let px = settled(&gl, &mut r, &mut pages, &mut st);
        save(&format!("alert-{}", if dark { "dark" } else { "light" }), &px);
        let pal = palette(&st);
        let d = st.density;
        let (b, [cancel, clear]) = st.history_dialog_rects().unwrap();
        assert_eq!(cancel.h, 48.0 * d, "buttons are 48 high");
        assert!((clear.x - (cancel.x + cancel.w) - 8.0 * d).abs() < 0.5, "8 apart, side by side");
        // The title's ink starts at the 22 dp padding on the left, not in the middle.
        let ink_row = |y0: f32, y1: f32| -> Option<f32> {
            let mut first: Option<f32> = None;
            let mut y = y0;
            while y < y1 {
                let mut x = b.x + 4.0 * d;
                while x < b.x + b.w - 4.0 * d {
                    let p = px_at(&px, x, y);
                    if near(p, pal.text, 70) {
                        first = Some(first.map_or(x, |f: f32| f.min(x)));
                        break;
                    }
                    x += 1.0;
                }
                y += 1.0;
            }
            first
        };
        let title_left = ink_row(b.y + 22.0 * d, b.y + 44.0 * d).expect("the title is drawn");
        assert!(title_left < b.x + 30.0 * d, "dark={dark}: the title starts at the left padding, at {} of a box from {}", title_left, b.x);
    }
}
