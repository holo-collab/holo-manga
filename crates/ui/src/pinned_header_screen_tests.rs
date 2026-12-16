//! The phone's tab pages keep their header block (title, buttons, Manga | Anime control, chips)
//! at the top while the list scrolls under it, drawn by the real screen code on a 390 dp wide
//! page at 2x (780 by 1688). `PINNED_SHOTS=/path/prefix` saves each state as raw RGBA
//! (`prefix-<name>.rgba`); `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu pinned_header`.

use manga_core::model::{Look, SourceInfo};
use manga_core::ui::{AppState, MainTab};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::library_screen_tests::{paint_covers, reload, state};
use crate::pages_screen_tests::{history_state, updates_state};

const D: f32 = 2.0;
const W: u32 = 780;
const H: u32 = 1688;
const DAY: i64 = 86_400_000;

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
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

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("PINNED_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

/// One tab with enough rows to scroll, in the look asked for.
fn tab_state(gl: &Gl, r: &mut Renderer, tab: MainTab, dark: bool, look: Look, frosted: bool) -> AppState {
    let mut st = match tab {
        MainTab::Library => {
            let (db, mut st) = state(21, dark, look);
            paint_covers(gl, r, &st);
            for name in ["Reading", "Plan to read", "Finished", "On hold"] {
                db.add_category(name).unwrap();
            }
            reload(&mut st, &db, dark);
            st.settings.look = look;
            st
        }
        MainTab::Updates => {
            let (_db, mut u) = updates_state(dark, look);
            let first = u.updates.clone();
            for k in 1..6 {
                for e in &first {
                    let mut e = e.clone();
                    e.chapter_id += 1000 * k;
                    e.date_fetch_ms -= k * DAY;
                    u.updates.push(e);
                }
            }
            crate::pages_screen_tests::paint(gl, r, &u);
            u
        }
        MainTab::History => {
            let (_db, mut h) = history_state(dark, look);
            let first = h.history.clone();
            for k in 1..6 {
                for e in &first {
                    let mut e = e.clone();
                    e.chapter_id += 1000 * k;
                    e.last_read_ms -= k * DAY;
                    h.history.push(e);
                }
            }
            crate::pages_screen_tests::paint(gl, r, &h);
            h
        }
        MainTab::Browse => {
            let (_db, mut b) = crate::pages_screen_tests::browse_state(dark, look, false);
            for i in 10..40 {
                b.sources.push(SourceInfo { id: i, name: format!("Site {i}"), lang: "en".into(), base_url: format!("https://site{i}.example"), ..Default::default() });
            }
            b
        }
        MainTab::More => unreachable!(),
    };
    st.settings.frosted_glass = frosted;
    st
}

/// The pixel at (x, y) is the page's text colour (or close to it): words, not what is behind.
fn differs(px: &[u8], ink: [u8; 3], x: u32, y: u32) -> bool {
    let i = ((y * W + x) * 4) as usize;
    (0..3).all(|k| (px[i + k] as i32 - ink[k] as i32).abs() < 40)
}

fn ink_in(px: &[u8], bgc: [u8; 3], x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if differs(px, bgc, x, y) {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn each_tab_keeps_its_header_while_the_list_goes_up_under_it() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for tab in [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse] {
        for (dark, frosted, look) in [(true, true, Look::Modern), (false, true, Look::Modern), (true, false, Look::Modern), (false, false, Look::Modern), (true, true, Look::Classic)] {
            let name = format!("{}-{}-{}{}", format!("{tab:?}").to_lowercase(), if dark { "dark" } else { "light" }, if frosted { "glass" } else { "plain" }, if look == Look::Classic { "-classic" } else { "" });
            let mut st = tab_state(&gl, &mut r, tab, dark, look, frosted);
            let rest = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("{name}-rest"), &rest);
            let t = crate::palette::palette(&st).text;
            let bgc = [(t >> 16) as u8, (t >> 8) as u8, t as u8];
            let pb = st.pinned_bottom();
            assert!(pb > st.header_bottom(), "{name}: the block holds more than the title row");
            st.scroll_y = 300.0 * D;
            let scrolled = shot(&gl, &mut r, &mut pages, &mut st);
            assert!(st.max_scroll > 300.0 * D, "{name}: the page has rows enough to scroll");
            assert_eq!(st.scroll_y, 300.0 * D, "{name}: left where it was put");
            save(&format!("{name}-scrolled"), &scrolled);
            // The title is where it was at rest, and so is the control under it.
            let title = (16, (st.top_ins + 8.0 * D) as u32, 260, (st.top_ins + 50.0 * D) as u32);
            let (a, b) = (ink_in(&rest, bgc, title.0, title.1, title.2, title.3), ink_in(&scrolled, bgc, title.0, title.1, title.2, title.3));
            assert!(a > 200 && b > 200 && (a as i32 - b as i32).abs() < a as i32 / 4, "{name}: the title stays ({a} at rest, {b} scrolled)");
            let sw = st.media_switch_rect();
            let (sy0, sy1) = (sw.y as u32 + 2, (sw.y + sw.h) as u32 - 2);
            let ac = crate::palette::palette(&st).accent;
            let acc = [(ac >> 16) as u8, (ac >> 8) as u8, ac as u8];
            let (a, b) = (ink_in(&rest, bgc, 40, sy0, 740, sy1) + ink_in(&rest, acc, 40, sy0, 740, sy1), ink_in(&scrolled, bgc, 40, sy0, 740, sy1) + ink_in(&scrolled, acc, 40, sy0, 740, sy1));
            assert!(a > 500 && b > 500, "{name}: the control stays ({a} at rest, {b} scrolled)");
            // Under the block's bottom edge the page is the list (not washed flat).
            let rows = ink_in(&scrolled, bgc, 0, pb as u32 + 40, W, pb as u32 + 400);
            assert!(rows > 300, "{name}: the list shows under the block ({rows})");
            // At the top again nothing is left over from the scroll.
            st.scroll_y = 0.0;
            let again = shot(&gl, &mut r, &mut pages, &mut st);
            assert_eq!(rest, again, "{name}: back at rest it is the same picture");
        }
    }
}

/// The opened Fold (the side rail beside the page) keeps the same pinned block, drawn in the
/// room beside the rail.
#[test]
fn the_fold_with_its_rail_pins_the_same_block() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (w, h, d) = (1080.0, 1296.0, 1.5625);
    let (_db, mut st) = crate::rail_screen_tests::state(true, true, w, h, d);
    paint_covers(&gl, &mut r, &st);
    st.settings.show_category_tabs = true;
    let size = (w as u32, h as u32);
    let mut b = Batch::new();
    let mut draw = |st: &mut AppState| -> Vec<u8> {
        let mut px = Vec::new();
        manga_platform::render::settle_frames(30, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, st);
            px = gl.capture(size);
 r.wants_redraw()
});
        px
    };
    let rest = draw(&mut st);
    assert!(st.top_pinned(), "the rail layout pins too");
    st.max_scroll = 9000.0;
    st.scroll_y = 300.0 * d;
    let scrolled = draw(&mut st);
    save("fold-library-rest", &rest);
    save("fold-library-scrolled", &scrolled);
    let sw = st.media_switch_rect();
    assert!(sw.y > st.header_bottom() && sw.y + sw.h < st.pinned_bottom(), "the control is inside the block: {sw:?}");
}
