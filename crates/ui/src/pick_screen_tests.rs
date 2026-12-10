//! Picking covers: the tray and the picking header dissolve into place over the tab bar and the
//! ordinary header instead of replacing them in one frame. `VK_DRIVER_FILES=... cargo test -p
//! manga-ui --features wgpu pick_screen`.

use manga_core::model::Look;
use manga_core::ui::AppState;
use manga_draw::batch::{Batch, KIND_GLYPH};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::library_screen_tests::state;

fn frame(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Batch {
    // Letters are made a few at a time: draw again, without moving time, until none are waiting.
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(1, |_| {
        batch = Batch::new();
        draw_app(gl, r, pages, &mut batch, st);
        r.wants_redraw()
    });
    batch
}

/// Everything drawn in the band that is not a word (the glass, the icons' strokes), counted over
/// the whole batch: with icons only the tab bar has no words, so its marks stand for it.
fn marks(b: &Batch, y0: f32, y1: f32) -> usize {
    b.instances().iter().filter(|i| i.params[3] != KIND_GLYPH && i.rect[1] >= y0 - 40.0 && i.rect[1] + i.rect[3] <= y1 + 2.0).count()
}

/// Words (glyph pieces) in the band, drawn after the band's own glass (so not the page under
/// it), and how many of them are drawn at less than full strength.
fn words(b: &Batch, y0: f32, y1: f32) -> (usize, usize) {
    let all = b.instances();
    let glass_at = all.iter().position(|i| i.params[3] == manga_draw::batch::KIND_GLASS && i.rect[1] >= y0 - 2.0 && i.rect[1] + i.rect[3] <= y1 + 2.0 && i.rect[3] >= (y1 - y0) * 0.9).unwrap_or(0);
    let g: Vec<_> = all[glass_at..].iter().filter(|i| i.params[3] == KIND_GLYPH && i.rect[1] >= y0 && i.rect[1] + i.rect[3] <= y1).collect();
    let dim = g.iter().filter(|i| i.color[3] < 0.95 && i.color[3] > 0.0).count();
    (g.len(), dim)
}

#[test]
fn the_tray_and_the_header_words_of_both_states_are_there_together_while_picking_starts_and_ends() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (_db, mut st) = state(12, true, Look::Modern);
    st.motion.slow = 1.0;
    let _ = frame(&gl, &mut r, &mut pages, &mut st);
    st.advance_motion_ms(1500.0);
    let normal = frame(&gl, &mut r, &mut pages, &mut st);
    let hb = st.header_bottom();
    let bar = st.full_bar_rect();
    let (h0, _) = words(&normal, 0.0, hb);
    let (b0, _) = words(&normal, bar.y, bar.y + bar.h);
    let m0 = marks(&normal, bar.y, bar.y + bar.h);
    let id = st.library[0].id;
    st.lib_selection = Some(std::collections::BTreeSet::from([id]));
    let _ = frame(&gl, &mut r, &mut pages, &mut st);
    st.advance_motion_ms(1500.0);
    let picking = frame(&gl, &mut r, &mut pages, &mut st);
    let (h1, hd1) = words(&picking, 0.0, hb);
    let (b1, bd1) = words(&picking, bar.y, bar.y + bar.h);
    let m1 = marks(&picking, bar.y, bar.y + bar.h);
    assert_eq!((hd1, bd1), (0, 0), "settled: full strength");
    // Back to the ordinary pages, then start again and look half way.
    st.lib_selection = None;
    let _ = frame(&gl, &mut r, &mut pages, &mut st);
    st.advance_motion_ms(1500.0);
    let _ = frame(&gl, &mut r, &mut pages, &mut st);
    st.lib_selection = Some(std::collections::BTreeSet::from([id]));
    st.advance_motion_ms(110.0);
    let mid = frame(&gl, &mut r, &mut pages, &mut st);
    let (hm, hdm) = words(&mid, 0.0, hb);
    let (bm, bdm) = words(&mid, bar.y, bar.y + bar.h);
    assert!(hm > h0.max(h1) && bm > b0.max(b1), "the words of both states are on screen: header {hm} (was {h0}, will be {h1}), bar {bm} (was {b0}, will be {b1})");
    // The tab bar's icons (marks) and the tray's both stand on the bar's glass in the middle: neither
    // state's drawing is dropped, and the old bar's glass is not drawn again over the tray's.
    let mm = marks(&mid, bar.y, bar.y + bar.h);
    assert!(mm > m0.max(m1), "the bar's marks and the tray's are both drawn: {mm} (was {m0}, will be {m1})");
    assert!(hdm > 0 && bdm > 0, "and they are partly faded: {hdm} {bdm}");
    // Leaving: the picking words go while the ordinary ones return.
    st.advance_motion_ms(1500.0);
    let _ = frame(&gl, &mut r, &mut pages, &mut st);
    st.lib_selection = None;
    st.advance_motion_ms(110.0);
    let out = frame(&gl, &mut r, &mut pages, &mut st);
    let (ho, _) = words(&out, 0.0, hb);
    let (bo, _) = words(&out, bar.y, bar.y + bar.h);
    assert!(ho > h0.max(h1) && bo > b0.max(b1), "leaving is a dissolve too: header {ho}, bar {bo}");
    st.advance_motion_ms(1500.0);
    let done = frame(&gl, &mut r, &mut pages, &mut st);
    // (Word counts depend on fonts other tests share, so only "back at full strength" is pinned.)
    let (hd, hdim) = words(&done, 0.0, hb);
    let (bd, bdim) = words(&done, bar.y, bar.y + bar.h);
    assert!(hd > 0 && bd > 0 && hdim == 0 && bdim == 0, "settled back: header {hd}/{hdim}, bar {bd}/{bdim}");
    assert!(hd < hm && bd < bm, "only the ordinary words are left");
}
