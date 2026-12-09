//! The Library's Private chip drawn by the real screen code on a 390 dp wide page at 2x (780 by
//! 1688): locked, chosen with its lock button, empty, and More > Private library as a settings
//! page, in both looks. `PRIVATE_SHOTS=/path/prefix` saves each as raw RGBA
//! (`prefix-<name>.rgba`); `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu private_chip`.

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem};
use manga_core::ui::{AppState, Screen};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::library_screen_tests::{paint_covers, reload, state};

const W: u32 = 780;
const H: u32 = 1688;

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
    if let Ok(prefix) = std::env::var("PRIVATE_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

/// A Library with a password made (and the library locked again) and `n_private` private titles.
fn with_private(n_private: usize, dark: bool, look: Look, frosted: bool, categories: bool) -> (MangaDb, AppState) {
    let (db, mut st) = state(12, dark, look);
    let names = ["Secret Garden", "Midnight Diary", "After Hours", "The Quiet Room", "Hidden Hearts", "Night Shift"];
    for (i, name) in names.iter().enumerate().take(n_private) {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/p/{i}"), title: (*name).into(), in_library: true, is_private: true, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (0..3).rev().map(|c| ChapterItem { url: format!("/p/{i}/{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    reload(&mut st, &db, dark);
    st.settings.look = look;
    st.settings.frosted_glass = frosted;
    st.categories = if categories {
        ["Reading", "Plan to read", "Finished", "On hold"].iter().enumerate().map(|(i, n)| manga_core::model::Category { id: 11 + i as i64, name: (*n).into(), sort_order: i as i32 }).collect()
    } else {
        Vec::new()
    };
    st.on_private_password_submit(1, "pass1234".into(), "".into(), &db);
    st.lock_private_library(&db);
    st.cmds.clear();
    (db, st)
}

fn paint_private(gl: &Gl, r: &mut Renderer, st: &AppState) {
    paint_covers(gl, r, st);
    for (i, m) in st.private_library.iter().enumerate() {
        let (b, band, block) = [(0x3A2F5F, 0x2B2348, 0x8F7FD0), (0x5F2F4A, 0x48233A, 0xD07FA8), (0x2F4A5F, 0x233A48, 0x7FA8D0)][i % 3];
        let mut px = vec![0u8; 256 * 256 * 4];
        for y in 0..256usize {
            for x in 0..256usize {
                let in_block = (24..232).contains(&x) && (24..110).contains(&y);
                let c: u32 = if in_block { block } else if y >= 166 { band } else { b };
                px[(y * 256 + x) * 4..][..4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
            }
        }
        r.icon(gl, &m.cover_key(), &px, 256, 256);
    }
}

#[test]
fn the_private_chip_and_the_settings_page_in_both_looks() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let cases = [("dark", true, Look::Modern, true), ("light", true, Look::Modern, true), ("dark-flat", true, Look::Modern, false), ("light-flat", false, Look::Modern, false), ("classic", true, Look::Classic, true)];
    for (name, dark, look, frosted) in cases {
        let dark = if name == "light" { false } else { dark };
        // Locked: the chip is last in the row.
        let (db, mut st) = with_private(5, dark, look, frosted, true);
        paint_private(&gl, &mut r, &st);
        let locked = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("locked-{name}"), &locked);
        let n = st.chip_count();
        assert_eq!(st.cat_tab_hits.len(), n, "{name}: every chip has its place");
        // Unlocked and chosen: its titles, a lock button in the header.
        st.choose_chip(n - 1);
        st.on_private_password_submit(2, "pass1234".into(), "".into(), &db);
        assert!(st.private_view());
        paint_private(&gl, &mut r, &st);
        let chosen = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("chosen-{name}"), &chosen);
        assert!(chosen != locked, "{name}: the chosen chip and its titles change the picture");
        // Same row, same chips: the heights of every chip are the same as the others'.
        let hs: Vec<f32> = st.cat_tab_hits.iter().filter(|h| h.w > 0.0).map(|h| h.h).collect();
        assert!(hs.windows(2).all(|w| (w[0] - w[1]).abs() < 0.5), "{name}: {hs:?}");
        // The settings page (a fresh state, so no page change is still on its way).
        let (db4, mut sp) = with_private(5, dark, look, frosted, true);
        sp.on_private_password_submit(2, "pass1234".into(), "".into(), &db4);
        sp.screen = Screen::PrivateLibrary;
        let page = shot(&gl, &mut r, &mut pages, &mut sp);
        save(&format!("settings-{name}"), &page);
        // After locking, back on the first chip with no private title in the picture.
        st.screen = Screen::Main(manga_core::ui::MainTab::Library);
        st.lock_private_library(&db);
        let after = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("after-lock-{name}"), &after);
        // Empty private list, chosen.
        let (db2, mut e) = with_private(0, dark, look, frosted, false);
        e.choose_chip(e.chip_count() - 1);
        e.on_private_password_submit(2, "pass1234".into(), "".into(), &db2);
        let empty = shot(&gl, &mut r, &mut pages, &mut e);
        save(&format!("empty-{name}"), &empty);
        // No categories at all: the row is All and Private.
        let (_db3, mut o) = with_private(3, dark, look, frosted, false);
        let only = shot(&gl, &mut r, &mut pages, &mut o);
        save(&format!("only-{name}"), &only);
    }
}

/// The word on the Private chip must never be cut: the chip is sized from the word's measured
/// width plus the lock, and the room worked back from that must not come out short.
#[test]
fn private_chip_room_never_falls_short_of_the_word() {
    use crate::glass::lock_chip_room;
    let mut short = 0;
    for di in (100..300).step_by(5) {
        let d = di as f32 / 100.0;
        for ai in (3000..5500).step_by(7) {
            let word = ai as f32 / 100.0;
            let chip_w = (word + (16.0 * d + 6.0 * d)) + 28.0 * d;
            if lock_chip_room(chip_w, d) < word {
                short += 1;
            }
        }
    }
    assert_eq!(short, 0, "the word on the Private chip would be cut with dots");
}

fn desk(st: &mut AppState, w_dp: f32, h_dp: f32) {
    st.desktop = true;
    st.height = h_dp * st.density;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.set_window_width(w_dp * st.density);
}

/// The colour of one pixel of a picture `w` pixels wide.
fn pixel(px: &[u8], w: usize, x: f32, y: f32) -> [u8; 4] {
    let i = (y as usize * w + x as usize) * 4;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

/// Draws until the motion has ended and takes the picture.
fn settle(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, size: (u32, u32)) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    manga_platform::render::settle_frames(14, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
 r.wants_redraw()
});
    px
}

/// The Private chip is made like its neighbours: the same fill under its padlock as the chip
/// before it has under its word, in both Frosted settings, dark and light, on a phone and on a
/// computer's window; and on a computer's window it is there in Classic too (a tab with a lock).
#[test]
fn the_private_chip_matches_its_neighbours_on_a_phone_and_a_computer_window() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for desk_window in [false, true] {
        for (name, dark, look, frosted) in [("dark", true, Look::Modern, true), ("light", false, Look::Modern, true), ("dark-flat", true, Look::Modern, false), ("light-flat", false, Look::Modern, false), ("classic", true, Look::Classic, true)] {
            let (db, mut st) = with_private(5, dark, look, frosted, true);
            if desk_window {
                desk(&mut st, 1280.0, 800.0);
            }
            paint_private(&gl, &mut r, &st);
            let size = (if desk_window { st.window_w() } else { st.width } as u32, st.height as u32);
            let tag = format!("{}-{name}", if desk_window { "desk" } else { "phone" });
            // The row slid to its end, so the last two chips are both in it.
            settle(&gl, &mut r, &mut pages, &mut st, size);
            st.cat_scroll = f32::MAX;
            let locked = settle(&gl, &mut r, &mut pages, &mut st, size);
            save(&format!("chip-locked-{tag}"), &locked);
            let n = st.chip_count();
            if look == Look::Modern {
                let (last, before) = (st.cat_tab_hits[n - 1], st.cat_tab_hits[n - 2]);
                assert!(last.w > 0.0 && before.w > 0.0, "{tag}: both chips are in the row");
                let d = st.density;
                let sx = if desk_window { st.frame_shift() } else { 0.0 };
                // Left of the content and right of it, in the middle of the chip's height: the
                // chip's own colour (no word, no padlock there).
                let (a, b) = (
                    pixel(&locked, size.0 as usize, last.x + sx + 7.0 * d, last.y + last.h * 0.5),
                    pixel(&locked, size.0 as usize, before.x + sx + 7.0 * d, before.y + before.h * 0.5),
                );
                assert_eq!(a, b, "{tag}: the Private chip's fill is its neighbour's");
                let (a, b) = (
                    pixel(&locked, size.0 as usize, last.x + sx + last.w - 7.0 * d, last.y + last.h * 0.5),
                    pixel(&locked, size.0 as usize, before.x + sx + before.w - 7.0 * d, before.y + before.h * 0.5),
                );
                assert_eq!(a, b, "{tag}: and at its other end");
            }
            // Chosen, with the lock button in the header.
            st.choose_chip(n - 1);
            st.on_private_password_submit(2, "pass1234".into(), "".into(), &db);
            assert!(st.private_view(), "{tag}");
            paint_private(&gl, &mut r, &st);
            let chosen = settle(&gl, &mut r, &mut pages, &mut st, size);
            save(&format!("chip-chosen-{tag}"), &chosen);
            assert!(chosen != locked, "{tag}");
            if look == Look::Modern {
                // The chosen chip's padlock and word show against its fill, in both Frosted settings.
                let hit = st.cat_tab_hits[n - 1];
                let (d, sx, w) = (st.density, if desk_window { st.frame_shift() } else { 0.0 }, size.0 as usize);
                let fill = pixel(&chosen, w, hit.x + sx + 7.0 * d, hit.y + hit.h * 0.5);
                let mut ink = 0;
                for y in (hit.y + 0.3 * hit.h) as usize..(hit.y + 0.7 * hit.h) as usize {
                    for x in (hit.x + sx + 12.0 * d) as usize..(hit.x + sx + hit.w - 12.0 * d) as usize {
                        let c = pixel(&chosen, w, x as f32, y as f32);
                        if (0..3).map(|k| (c[k] as i32 - fill[k] as i32).abs()).sum::<i32>() > 120 {
                            ink += 1;
                        }
                    }
                }
                assert!(ink > 40, "{tag}: the chosen Private chip has its lock and word in a colour that shows ({ink} pixels)");
            }
        }
    }
}
