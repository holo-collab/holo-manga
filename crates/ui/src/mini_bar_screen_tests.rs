//! The tab bar shrunk to the current tab: the pill's width for each of the five words, with the
//! same padding at both ends, and its picture. `MINI_SHOTS=/path/prefix` saves each look as raw
//! RGBA (`prefix-<name>.rgba`, 780 by 700); `VK_DRIVER_FILES=... cargo test -p manga-ui
//! --features wgpu mini_bar`.

use manga_core::model::Look;
use manga_core::ui::{mini_bar_w, mini_icon_cx, mini_word_x, mini_words_estimate, MainTab, MINI_BAR_H_DP, MINI_ICON_DP, MINI_PAD_DP};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::gpu::Gl;
use manga_platform::render::{Renderer, RendererConfig};

use crate::library_screen_tests::state;
use crate::palette::{palette, Role};

const D: f32 = 2.0;
const W: u32 = 780;
const H: u32 = 700;

/// The pill as it was drawn before: 17 bold word, 14 padding left, 18 right, from the measure at
/// that size (kept here for the before pictures).
fn old_pill(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &manga_core::ui::AppState, t: MainTab, x: f32, y: f32) {
    let pal = palette(st);
    let em = pal.px(Role::SectionLabel, D);
    let w = r.measure(t.label(), em, 200.0 * D, pal.weight(Role::SectionLabel));
    let bar = Rect::new(x, y, (14.0 + 22.0 + 8.0 + 18.0) * D + w, MINI_BAR_H_DP * D);
    crate::glass::draw_bar(batch, pal, D, bar, crate::draw_ui::bar_glass(st), crate::draw_ui::bg(st));
    let col = crate::glass::glass_ink(pal, true);
    crate::draw_ui::draw_tab_icon_filled(batch, t, bar.x + 25.0 * D, bar.y + bar.h * 0.5, D, crate::draw_ui::BAR_ICON_FILLED_DP, col);
    r.text(gl, batch, t.label(), bar.x + 44.0 * D, manga_core::ui::ui_parts::label_baseline(bar.y, bar.h, em), em, bar.w, col, pal.weight(Role::SectionLabel));
}

/// The pill of each tab on a striped page, as `mini_bar_rect` would size it from the measure.
fn frame(gl: &Gl, r: &mut Renderer, look: Look, dark: bool, old: bool) -> (Vec<u8>, Vec<(MainTab, Rect, f32)>) {
    let (_db, st) = state(3, dark, look);
    let pal = palette(&st);
    let mut pills = Vec::new();
    // Words first: the pills' glass is cut out of the frame after they are measured.
    let words: Vec<f32> = MainTab::ALL.iter().map(|t| r.measure(t.label(), pal.px(crate::library_draw::MINI_ROLE, D), 200.0 * D, pal.weight(crate::library_draw::MINI_ROLE))).collect();
    let mut px = Vec::new();
    for _ in 0..4 {
        let mut batch = Batch::new();
        r.begin_frame();
        batch.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(crate::draw_ui::bg(&st)), 0.0);
        for i in 0..24 {
            let c = [0x6FA8B8, 0xC9A48C, 0x9AA8D8, 0xC98A7A, 0x94C4A0, 0xD2B872][i % 6];
            batch.rect(Rect::new(i as f32 * 34.0, 0.0, 22.0, H as f32), Rgba::hex(c), 0.0);
        }
        batch.mark_controls();
        pills.clear();
        for (i, t) in MainTab::ALL.iter().enumerate() {
            let (w, h) = if st.icon_only_tabs() {
                let h = manga_core::ui::glass_parts::ICON_BAR_H_DP * D;
                (h, h)
            } else {
                (mini_bar_w(words[i], D), MINI_BAR_H_DP * D)
            };
            let rect = Rect::new(40.0, 20.0 + i as f32 * 130.0, w, h);
            if old {
                old_pill(gl, r, &mut batch, &st, *t, rect.x, rect.y);
            } else {
                crate::library_draw::draw_mini_pill(gl, r, &mut batch, &st, *t, rect);
            }
            pills.push((*t, rect, words[i]));
        }
        r.draw(gl, &batch, (W as i32, H as i32));
        px = gl.capture((W, H));
        if !r.wants_redraw() {
            break;
        }
    }
    (px, pills)
}

fn st_for(look: Look, dark: bool) -> manga_core::ui::AppState {
    state(3, dark, look).1
}

fn words_of(r: &mut Renderer, st: &manga_core::ui::AppState, t: MainTab) -> f32 {
    let pal = palette(st);
    r.measure(t.label(), pal.px(Role::Chip, D), 200.0 * D, pal.weight(Role::Chip))
}

#[test]
fn each_of_the_five_words_fits_its_pill_with_the_same_padding_at_both_ends() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    for (look, dark) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, true)] {
        let (st_db, st) = state(3, dark, look);
        let _ = st_db;
        let pal = palette(&st);
        for t in MainTab::ALL {
            let em = pal.px(Role::Chip, D);
            let w = r.measure(t.label(), em, 200.0 * D, pal.weight(Role::Chip));
            let pill = mini_bar_w(w, D);
            let (left, right) = (mini_icon_cx(D) - MINI_ICON_DP * D * 0.5, pill - mini_word_x(D) - w);
            assert_eq!((left, right), (MINI_PAD_DP * D, MINI_PAD_DP * D), "{look:?} {t:?}: padding {left} and {right}");
            assert!(mini_words_estimate(t.label(), D) >= w, "{look:?} {t:?}: the estimate before measuring ({}) is under the word ({w})", mini_words_estimate(t.label(), D));
        }
        let (px, pills) = frame(&gl, &mut r, look, dark, false);
        let name = format!("{}-{}", if look == Look::Classic { "classic" } else { "modern" }, if dark { "dark" } else { "light" });
        if let Ok(prefix) = std::env::var("MINI_SHOTS") {
            std::fs::write(format!("{prefix}-{name}.rgba"), &px).unwrap();
            std::fs::write(format!("{prefix}-before-{name}.rgba"), &frame(&gl, &mut r, look, dark, true).0).unwrap();
        }
        assert!(px.iter().any(|&b| b != 0));
        // The word's last ink is the padding away from the pill's right edge (to a pixel or two),
        // and the icon's first ink the same from its left: look for ink with the page's text colour.
        let ink = if dark { [0x8A, 0xB4, 0xFF] } else { [0, 0, 0] };
        let _ = ink;
        for (t, rect, _) in pills {
            if look == Look::Modern {
                assert_eq!(rect.h, manga_core::ui::glass_parts::ICON_BAR_H_DP * D);
                assert_eq!(rect.w, rect.h);
                continue;
            }
            assert!(rect.h == MINI_BAR_H_DP * D, "{t:?}");
            // Classic's pill is flat, so its inside is only the pill: the accent ink (icon and
            // word) starts and ends the same distance from its two ends, to 2 dp (the 'y' of Library hangs past its measured end).
            let (mut lo, mut hi, mut top, mut bot) = (u32::MAX, 0u32, u32::MAX, 0u32);
            for y in rect.y as u32..(rect.y + rect.h) as u32 {
                for x in rect.x as u32..(rect.x + rect.w) as u32 {
                    let i = ((y * W + x) * 4) as usize;
                    if px[i + 2] as i32 - px[i] as i32 > 110 {
                        (lo, hi, top, bot) = (lo.min(x), hi.max(x), top.min(y), bot.max(y));
                    }
                }
            }
            let (left, right) = (lo as f32 - rect.x, rect.x + rect.w - 1.0 - hi as f32);
            let (above, below) = (top as f32 - rect.y, rect.y + rect.h - 1.0 - bot as f32);
            let wx = rect.x + mini_word_x(D);
            let mut wlo = u32::MAX;
            for y in rect.y as u32..(rect.y + rect.h) as u32 {
                for x in wx as u32..(rect.x + rect.w) as u32 {
                    let i = ((y * W + x) * 4) as usize;
                    if px[i + 2] as i32 - px[i] as i32 > 110 {
                        wlo = wlo.min(x);
                    }
                }
            }
            eprintln!("{t:?}: word starts {} px after its slot, ink to {} where the measure says {} (slot {})", wlo as f32 - wx, hi as f32 - rect.x, mini_word_x(D) + words_of(&mut r, &st_for(look, dark), t), mini_word_x(D));
            eprintln!("{t:?}: padding left {left} right {right} (px at 2x); above {above} below {below}");
            assert!((left - right).abs() <= 2.0 * D, "{t:?}: the ink is {left}px from the left end and {right}px from the right");
            assert!((above - below).abs() <= D, "{t:?}: icon and word are centred: {above}px above, {below}px below");
        }
    }
}
