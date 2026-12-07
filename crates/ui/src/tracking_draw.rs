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
    let dots_reserve = (44.0 + 8.0) * d - gp::SIDE_DP * d;
    let line = |i: usize| {
        let c = &p.rows[i];
        let resv = if c.waiting { reserve } else if c.dots { dots_reserve } else { 0.0 };
        ListLine { name: &c.name, sub: &c.sub, current: false, read: false, downloaded: false, heading: c.sentence || c.heading, wrap: c.sentence, lang: "", error: c.error, big: c.sentence, reserve: resv, cover: c.cover.as_deref(), keep: "", sub_keep: "", accent: false, dim: false, tick: None }
    };
    let spec = ListSpec {
        title: &p.title,
        count: "",
        frame: gp::ListFrame { panel: l.panel, bar: l.bar, head: l.head, list: l.list },
        row_h: l.row_h,
        scroll: st.tracking_scroll(),
        rows: p.rows.len(),
        line: &line,
        bar_fill: if pal.round { control_glass(st) } else { Fill::Solid },
        bar_under: bg(st),
    };
    crate::grow::flat_lenses(|| draw_list(gl, r, batch, st, pal, ink, soft, &spec));
    // The waiting indicator stands at the end of its sentence's row.
    let ph = st.spin_phase();
    for (i, row) in p.rows.iter().enumerate() {
        if row.waiting {
            let rr = Rect::new(l.list.x, l.list.y + i as f32 * l.row_h, l.list.w, l.row_h);
            let dia = crate::loading::REGULAR_DP * d;
            crate::draw_ui::draw_spinner(batch, pal, &mut st.indicator_drawn, ph, rr.x + rr.w - gp::SIDE_DP * d - dia * 0.5, rr.y + rr.h * 0.5, dia);
        }
    }
    // The covers of the search's results come through the cover path, once each.
    let mut asks: Vec<(String, String)> = Vec::new();
    for i in 0..st.tracking_cover_count() {
        if let Some((k, u)) = st.tracking_cover_at(i) {
            if r.icon_uv(k).is_none() {
                asks.push((k.to_string(), u.to_string()));
            }
        }
    }
    for (k, u) in asks {
        st.request_cover_if_needed(manga_core::model::TRACKER_COVERS_SOURCE_ID, &k, &u);
    }
    // The three dots at the end of a block's heading: no outline, a 44 dp touch area.
    let from = batch.len();
    for (i, row) in p.rows.iter().enumerate() {
        if !row.dots {
            continue;
        }
        let Some(b) = st.tracking_dots_rect(i) else { continue };
        let (cx, cy) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
        for k in [-1.0f32, 0.0, 1.0] {
            batch.circle(cx + k * 7.0 * d, cy, 2.2 * d, soft);
        }
    }
    batch.clip_y(from, l.list.y, l.list.y + l.list.h);
}

/// The sign-out and remove-link questions: the shared alert (title, at most one short line,
/// Cancel and the red action side by side), over the page and over the sheet.
pub(crate) fn draw_tracking_alert(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let (Some(a), Some((b, [cancel, go]))) = (st.tracking_alert(), st.tracking_alert_rects()) else { return };
    crate::pages_draw::draw_alert_with(gl, r, batch, st, b, Some(cancel), go, &a.title, &a.text, a.go, 2, true);
}

/// The Sync log and the Link library: one list of rows under the page's header, through the
/// shared list part. The rows come built from core and are kept; a page at rest draws nothing
/// new, and the list part draws only the rows in view.
pub(crate) fn draw_tracking_page(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let rows = st.tracking_page_rows();
    let hb = st.header_bottom();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    st.max_scroll = st.tracking_page_max_scroll();
    let area = Rect::new(0.0, hb, st.width, view_h);
    let line = |i: usize| {
        let c = &rows[i];
        ListLine { name: &c.name, sub: &c.sub, current: false, read: false, downloaded: false, heading: false, wrap: false, lang: "", error: c.error, big: false, reserve: 0.0, cover: None, keep: &c.keep, sub_keep: &c.sub_keep, accent: c.accent, dim: c.dim, tick: c.tick }
    };
    let spec = ListSpec {
        title: "",
        count: "",
        frame: gp::ListFrame { panel: area, bar: None, head: Rect::new(0.0, hb, st.width, 0.0), list: area },
        row_h: gp::LIST_ROW_DP * d,
        scroll: st.scroll_y.clamp(0.0, st.max_scroll),
        rows: rows.len(),
        line: &line,
        bar_fill: Fill::Solid,
        bar_under: bg(st),
    };
    let (ink, soft) = (Rgba::hex(pal.text), Rgba::hex(pal.sub));
    crate::grow::flat_lenses(|| draw_list(gl, r, batch, st, pal, ink, soft, &spec));
}
