//! Classic is Modern's layout and information, drawn square and flat: its Updates page tells a read
//! row from an unread one, has the day headings and has the line that says some titles failed.
#![cfg(feature = "wgpu")]

#[allow(dead_code)]
#[path = "../examples/shot.rs"]
mod shot;

use manga_core::model::Look;
use manga_core::ui::UpdatesRow;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

#[test]
fn both_looks_draw_read_rows_dimmer_day_headings_and_the_failed_line() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        let (st, inst) = shot::updates_frame(&gl, &mut r, &mut pages, look, true);
        let top = st.page_top() - st.scroll_y;
        // The letters of a line of the page: the glyphs whose top lies in [y0, y1).
        let glyphs = |y0: f32, y1: f32| -> Vec<[f32; 4]> {
            inst.iter().filter(|i| i.params[3] == 2.0 && i.rect[1] >= y0 && i.rect[1] < y1).map(|i| i.color).collect()
        };
        let cells = st.updates_cells(0.0);
        assert!(cells.iter().any(|c| matches!(c.row, UpdatesRow::Header(_))), "{look:?}: day headings are laid out");
        assert!(cells.iter().any(|c| c.row == UpdatesRow::Errors), "{look:?}: the failed line is laid out");
        for c in &cells {
            let (y0, y1) = (top + c.y, top + c.y + c.h);
            match &c.row {
                UpdatesRow::Header(l) => assert!(!glyphs(y0, y1).is_empty(), "{look:?}: the heading {l} is drawn"),
                UpdatesRow::Errors => assert!(!glyphs(y0, y1).is_empty(), "{look:?}: the failed line is drawn"),
                UpdatesRow::Item(i) => {
                    let (title, sub) = (glyphs(y0, y0 + c.h * 0.5), glyphs(y0 + c.h * 0.5, y1));
                    let (Some(t), Some(s)) = (title.first(), sub.first()) else { continue };
                    let u = &st.updates[*i];
                    if st.updates_group(*i).len() > 1 {
                        continue;
                    }
                    if u.read && !u.downloaded {
                        assert!(st.updates_summary(*i).ends_with("Read"), "{look:?}: a read row says Read");
                        assert_eq!(t, s, "{look:?}: a read row's title is as dim as its grey line");
                    } else if !u.read && !u.downloaded {
                        assert!(st.updates_summary(*i).ends_with("New"), "{look:?}: an unread row says New");
                        assert_ne!(t, s, "{look:?}: an unread row's title is brighter than its grey line");
                    }
                }
                _ => {}
            }
        }
        assert!(st.updates.iter().any(|u| u.read) && st.updates.iter().any(|u| !u.read), "the sample has both");
    }
}
