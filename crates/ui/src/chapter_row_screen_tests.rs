//! A chapter row with one line of text has that line in the middle of the row; a row with a
//! second line keeps its two lines where they were.

use manga_core::model::{ChapterItem, Look};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::title_screen_tests::title_state;

const D: f32 = 2.0;

/// The rows (top, bottom) of the ink in a column strip of the picture, ignoring the rows' own lines.
fn ink_span(px: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> Option<(usize, usize)> {
    let bg = |x: usize, y: usize| -> [i32; 3] {
        let p = &px[(y * w + x) * 4..];
        [p[0] as i32, p[1] as i32, p[2] as i32]
    };
    let base = bg(x1, y0);
    let (mut top, mut bot) = (None, 0);
    for y in y0..y1 {
        let ink = (x0..x1).any(|x| {
            let c = bg(x, y);
            (0..3).map(|k| (c[k] - base[k]).abs()).sum::<i32>() > 150
        });
        if ink {
            top.get_or_insert(y);
            bot = y;
        }
    }
    top.map(|t| (t, bot))
}

#[test]
fn a_one_line_chapter_row_has_its_text_in_the_middle_and_a_two_line_row_is_unchanged() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, dark, desk) in [(Look::Modern, false, false), (Look::Modern, true, false), (Look::Modern, false, true), (Look::Classic, true, true), (Look::Classic, true, false), (Look::Classic, false, false)] {
        let (_db, mut st) = title_state(dark, look);
        if desk {
            st.desktop = true;
            st.height = 800.0 * D;
            st.top_ins = 0.0;
            st.bot_ins = 0.0;
            st.set_window_width(1280.0 * D);
        }
        let (pw, ph) = (if desk { st.window_width } else { st.width } as u32, st.height as u32);
        // Capitals only, so the ink is the capital height: "ONE" has no date, "TWO" has one.
        let one = st.detail_chapters.iter().position(|c| c.name == "Chapter 107").unwrap();
        st.detail_chapters[one] = ChapterItem { name: "ONE".into(), date_upload: 0, scanlator: String::new(), ..st.detail_chapters[one].clone() };
        let two = st.detail_chapters.iter().position(|c| c.name == "Chapter 102").unwrap();
        st.detail_chapters[two].name = "TWO".into();
        let mut batch = Batch::new();
        let mut spans = Vec::new();
        for name in ["ONE", "TWO"] {
            let i = st.title_rows().iter().position(|c| c.name == name).unwrap();
            let rect = st.title_row_rect(i).unwrap();
            // Bring the row to the middle of the page, then draw.
            st.scroll_y = (st.scroll_y + rect.y - 300.0 * D).max(0.0);
            // The renderer draws only so many new letters a frame and asks for another frame
            // for the rest (a slower machine needs more of them): draw until it is content.
            for n in 0..60 {
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
                if n >= 2 && !r.wants_redraw() {
                    break;
                }
            }
            let g = st.title_row_geom(i).unwrap();
            let sx = st.side_frame();
            let px = gl.capture((pw, ph));
            // The scan stops under the name's baseline, so a second line is not in it.
            let base = g.row.y + manga_core::ui::glass_parts::row_baselines_dp(manga_core::ui::glass_parts::ROW_MIN_TWO_DP, 1).0 * D;
            let y1 = if name == "ONE" { (g.row.y + g.row.h - 3.0 * D) as usize } else { (base + 3.0 * D) as usize };
            let y0 = (g.row.y + 3.0 * D) as usize;
            if let Ok(pre) = std::env::var("CHROW_SHOTS") { std::fs::write(format!("{pre}-{look:?}-{dark}-{desk}-{name}.rgba"), &px).unwrap(); }
            let span = ink_span(&px, pw as usize, (g.text_x + sx) as usize + 2, (g.text_x + sx + 36.0 * D) as usize, y0, y1).expect("the name is drawn");
            spans.push((span, g.row));
        }
        let ((t, b), row) = spans[0];
        let mid = (t + b) as f32 * 0.5 + 0.5;
        assert!((mid - (row.y + row.h * 0.5)).abs() <= 1.0 * D, "{look:?} dark {dark} desk {desk}: one-line name ink {t}..{b} in row {row:?}");
        // Two lines: the name's capitals stand on the baseline they always had.
        let ((_, b2), row2) = spans[1];
        let base = row2.y + manga_core::ui::glass_parts::row_baselines_dp(manga_core::ui::glass_parts::ROW_MIN_TWO_DP, 1).0 * D;
        assert!((b2 as f32 + 1.0 - base).abs() <= 1.5 * D, "{look:?} desk {desk}: two-line name ink ends {b2}, baseline {base}");
    }
}
