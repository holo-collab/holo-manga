//! The chapter list of the reader and the episode list of the player: the panel that grows out
//! of the list button (a sheet along the bottom on a phone). Only the rows in view are drawn;
//! every place comes from `manga_core::ui` (`jump_layout`, `jump_row_rect`), the same the taps use.

use crate::glass::{self, Fill};
use crate::media_draw::{media_inks, media_pal};
use crate::palette::Role;
use manga_core::ui::glass_parts::{self as gp, RowEnd, RowLead};
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::{AppState, PanelKind};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

/// The panel as part of a reader or player frame: the glass that grows from the button, and the
/// rows inside it. Nothing is drawn while it is closed.
pub(crate) fn draw_jump_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, PanelKind::Jump) else { return };
    let from = batch.len();
    if st.jump_open {
        crate::grow::flat_lenses(|| draw_jump_content(gl, r, batch, st));
    }
    // Solid: the bars are still drawn behind it and must not show through the words.
    crate::grow::finish(batch, st, &view, from, crate::grow::Frame { pal: media_pal(st), fill: Fill::Solid, under: 0 });
}

/// What is inside the panel at its finished place: the header, then the rows in view.
fn draw_jump_content(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let (Some(l), Some(list)) = (st.jump_layout(), st.jump_rows()) else { return };
    let (d, pal) = (st.density, media_pal(st));
    let (ink, soft) = media_inks(st);
    let accent = Rgba::hex(pal.accent);
    let _ = accent;

    // The header: a phone's sheet has the kit's grabber, X and title; the hung panel one line.
    let em = pal.px(Role::Heading, d);
    let cem = pal.px(Role::RowDesc, d);
    let cw = r.measure(&list.count, cem, l.panel.w * 0.5, pal.weight(Role::RowDesc));
    let count_x = l.panel.x + l.panel.w - gp::ROW_PAD_X_DP * d - cw;
    if let Some(bar) = l.bar {
        crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, pal, &bar, list.title, Fill::Solid, 0);
        r.text(gl, batch, &list.count, count_x, label_baseline(bar.close.y, bar.close.h, cem), cem, cw + 2.0, soft, pal.weight(Role::RowDesc));
    } else {
        let x = l.panel.x + gp::ROW_PAD_X_DP * d;
        r.text(gl, batch, list.title, x, label_baseline(l.head.y, l.head.h, em), em, count_x - x - 8.0 * d, Rgba::hex(pal.text), pal.weight(Role::Heading));
        r.text(gl, batch, &list.count, count_x, label_baseline(l.head.y, l.head.h, cem), cem, cw + 2.0, soft, pal.weight(Role::RowDesc));
    }

    let (tem, dem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let (tw, dw) = (pal.weight(Role::RowTitle), pal.weight(Role::RowDesc));
    let (t_off, d_off) = gp::row_baselines_dp(gp::ROW_MIN_TWO_DP, 1);
    for i in st.jump_visible() {
        let (Some(row), Some(item)) = (st.jump_row_rect(i), list.rows.get(i)) else { continue };
        let from = batch.len();
        let g = gp::row_grid(row, RowLead::Icon, if item.downloaded { RowEnd::Glyph } else { RowEnd::None }, d);
        if item.current {
            let round = if pal.round { 20.0 * d } else { 0.0 };
            batch.rect(Rect::new(row.x + 6.0 * d, row.y + 2.0 * d, row.w - 12.0 * d, row.h - 4.0 * d), glass::on_fill(pal), round);
        } else if i > 0 && st.jump_row_rect(i - 1).is_some() {
            // The kit's line starts at the words and stops short of the panel's edge.
            batch.rect(Rect::new(g.text_x, row.y, (row.x + row.w - gp::ROW_PAD_X_DP * d - g.text_x).max(0.0), d), Rgba::hex(pal.row_div), 0.0);
        }
        if let Some(lead) = g.lead.filter(|_| item.current) {
            glass::draw_tick(batch, pal, d, lead.x + lead.w * 0.5, lead.y + lead.h * 0.5, true);
        }
        if let Some(e) = g.end {
            glass::draw_downloaded_mark(batch, pal, d, e.x + e.w * 0.5, e.y + e.h * 0.5);
        }
        let name_ink = if item.current { Rgba::hex(pal.accent) } else if item.read { soft } else { ink };
        let text_w = (g.end.map_or(row.x + row.w - gp::ROW_PAD_X_DP * d, |e| e.x) - g.text_x).max(8.0);
        let name_y = if item.sub.is_empty() { label_baseline(row.y, row.h, tem) } else { row.y + t_off * d };
        r.text(gl, batch, &item.name, g.text_x, name_y, tem, text_w, name_ink, tw);
        if !item.sub.is_empty() {
            r.text(gl, batch, &item.sub, g.text_x, row.y + d_off * d, dem, text_w, soft, dw);
        }
        clip_to(batch, from, l.list, row, 6.0 * d);
    }
}

/// Hides what a row drew where it lies outside the list (the rows scroll under the header and
/// the panel's foot). A piece shows while most of it is inside; the grey line under a name shows
/// only while the name does, so no line is left at the top without its name (at the foot the name
/// may stand without its line). The highlight and the divider show while most of them are inside.
fn clip_to(batch: &mut Batch, from: usize, area: Rect, row: Rect, slack: f32) {
    let name_in = row.y + slack >= area.y - 0.5 && row.y + row.h * 0.5 <= area.y + area.h + 0.5;
    batch.map_range(from, batch.len(), |mut i| {
        let (y0, y1) = (i.rect[1], i.rect[1] + i.rect[3]);
        let inside = (y1.min(area.y + area.h) - y0.max(area.y)).max(0.0);
        let band = i.rect[3] >= row.h * 0.8;
        let lower = (y0 + y1) * 0.5 > row.y + row.h * 0.5 && !band && i.rect[3] > 1.5;
        let hidden = inside < i.rect[3] * 0.6 || (lower && !name_in);
        if i.rect[3] > 0.0 && hidden {
            i.color = [0.0; 4];
        }
        i
    });
}
