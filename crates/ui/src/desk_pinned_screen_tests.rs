//! A computer's window keeps each tab page's header block (title, Manga | Anime control, buttons) at
//! the top while the list scrolls under it, drawn by the real screen code at 1280 x 800 dp.
//! `DESK_PIN_SHOTS=/path/prefix` saves each state as raw RGBA (`prefix-<name>.rgba`).

use manga_core::model::{Look, SourceInfo};
use manga_core::ui::MainTab;

use crate::desk2_screen_tests::{gpu, paint_all, shot, window};

/// The share of pixels in the rectangle that differ visibly between two pictures of the window.
fn changed(a: &[u8], b: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> f32 {
    let mut n = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * w + x) * 4;
            if (0..3).any(|c| (a[i + c] as i32 - b[i + c] as i32).abs() > 24) {
                n += 1;
            }
        }
    }
    n as f32 / ((x1 - x0) * (y1 - y0)).max(1) as f32
}

#[test]
fn the_header_block_does_not_move_when_the_list_scrolls_in_a_computers_window() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for look in [Look::Classic, Look::Modern] {
        for (tab, name) in [(MainTab::Library, "library"), (MainTab::Updates, "updates"), (MainTab::History, "history"), (MainTab::Browse, "browse")] {
            let (_db, mut st) = window(tab, true, 1280.0, 800.0, 60);
            st.settings.look = look;
            st.sources.extend((15..60).map(|i| SourceInfo { id: i, name: format!("Source {i}"), lang: "en".into(), base_url: format!("https://s{i}.example"), ..Default::default() }));
            st.fit_frame();
            paint_all(&gl, &mut r, &st);
            let rest = shot(&gl, &mut r, &mut pages, &mut st);
            st.scroll_y = 700.0;
            let scrolled = shot(&gl, &mut r, &mut pages, &mut st);
            let tag = format!("{tab:?} {look:?}");
            assert!(st.scroll_y > 300.0, "{tag}: the list really scrolled ({})", st.scroll_y);
            if let Ok(prefix) = std::env::var("DESK_PIN_SHOTS") {
                let l = format!("{look:?}").to_lowercase();
                std::fs::write(format!("{prefix}-{name}-{l}-rest.rgba"), &rest).unwrap();
                std::fs::write(format!("{prefix}-{name}-{l}-scrolled.rgba"), &scrolled).unwrap();
            }
            let w = st.window_w() as usize;
            let (x0, x1) = (st.frame_shift() as usize + 4, w - 4);
            let hb = st.header_bottom() as usize;
            let top = changed(&rest, &scrolled, w, x0, x1, 4, hb.saturating_sub(4));
            assert!(top < 0.01, "{tag}: the header row changed by {top} when the list scrolled");
        }
    }
}
