//! The sign-in panel and the sign-out question: a sheet along the bottom of a phone, a panel
//! in the middle of a wide window, both drawn through the shared list part. Every place comes
//! from `manga_core::ui` (`tracking_sheet_layout`), the same the taps use. Nothing is drawn
//! while none is open, and nothing moves: the panel appears in place in both looks (the waiting
//! indicator is the standard one and turns on the frame clock).

use crate::draw_ui::{bg, control_glass};
use crate::glass::{self, Fill};
use crate::list_part::{draw_list, ListLine, ListSpec};
use crate::palette::palette;
use manga_core::ui::glass_parts as gp;
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

pub(crate) fn draw_tracking_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let (Some(p), Some((_, l))) = (st.tracking_panel(), st.tracking_sheet_layout()) else { return };
    let pal = palette(st);
    let d = st.density;
    glass::draw_scrim(batch, pal, Rect::new(0.0, 0.0, st.width, st.height));
    let hung = l.bar.is_none();
    if pal.round {
        if hung {
            glass::draw_dialog_frame(batch, pal, d, l.panel, control_glass(st), bg(st));
        } else {
            glass::draw_sheet_frame(batch, pal, d, l.panel, control_glass(st), bg(st));
        }
    } else {
        batch.rect(l.panel, Rgba::hex(pal.menu), 0.0);
        batch.outline(l.panel, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }
    let ink = Rgba::hex(pal.text);
    let soft = if pal.round { Rgba::hex(pal.sub) } else { glass::glass_ink(pal, false) };
    let reserve = (crate::loading::REGULAR_DP + 8.0) * d;
    let line = |i: usize| {
        let c = &p.rows[i];
        ListLine { name: &c.name, sub: "", current: false, read: false, downloaded: false, heading: c.sentence, wrap: c.sentence, lang: "", error: c.error, big: true, reserve: if c.waiting { reserve } else { 0.0 } }
    };
    let spec = ListSpec {
        title: &p.title,
        count: "",
        frame: gp::ListFrame { panel: l.panel, bar: l.bar, head: l.head, list: l.list },
        row_h: l.row_h,
        scroll: 0.0,
        rows: p.rows.len(),
        line: &line,
        bar_fill: if pal.round { control_glass(st) } else { Fill::Solid },
        bar_under: bg(st),
    };
    crate::grow::flat_lenses(|| draw_list(gl, r, batch, st, pal, ink, soft, &spec));
    // The waiting indicator stands at the end of its sentence's row.
    let mut waiting = false;
    for (i, row) in p.rows.iter().enumerate() {
        if row.waiting {
            let rr = Rect::new(l.list.x, l.list.y + i as f32 * l.row_h, l.list.w, l.row_h);
            let dia = crate::loading::REGULAR_DP * d;
            crate::draw_ui::draw_spinner(batch, pal, &mut waiting, st.spin_phase(), rr.x + rr.w - gp::SIDE_DP * d - dia * 0.5, rr.y + rr.h * 0.5, dia);
        }
    }
    st.spinner_drawn |= waiting;
}
