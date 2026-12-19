//! The Library's Filter / Sort / Display sheet in Modern with Frosted glass on: a glass panel
//! hung under the header's filter button, growing out of it. Its tabs are the shared segmented
//! control, its yes/no lines have a tick or a switch, as the other glass lists and rows do.

use crate::glass;
use crate::grow;
use crate::palette::{palette, Role};
use manga_core::model::{LibraryDisplay, LibrarySort};
use manga_core::ui::ui_parts::label_baseline as label_baseline_of;
use manga_core::ui::{glass_parts as gp, AppState, LibSheetTab, PanelKind};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

/// Draws the panel (while it is open or shrinking back).
pub(crate) fn draw_lib_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = grow::view_of(st, PanelKind::Library) else { return };
    let from = batch.len();
    if let Some(p) = st.lib_panel() {
        crate::grow::flat_lenses(|| draw_content(gl, r, batch, st, &p));
    }
    grow::finish(batch, st, &view, from, grow::page_frame(st));
}

fn draw_content(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, p: &manga_core::ui::LibPanel) {
    let pal = palette(st);
    let d = st.density;
    let (ink, accent) = (Rgba::hex(pal.text), Rgba::hex(pal.accent));
    let em = pal.px(Role::RowTitle, d);
    let weight = pal.weight(Role::RowTitle);
    if let Some(bar) = &p.bar {
        crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, pal, bar, st.tr("Library"), crate::draw_ui::control_glass(st), crate::draw_ui::bg(st));
    }
    let active = LibSheetTab::ALL.iter().position(|t| *t == st.lib_sheet_tab).unwrap_or(0);
    let labels: Vec<&str> = LibSheetTab::ALL.iter().map(|t| st.tr(t.label())).collect();
    let (tab_place, tab_held) = st.seg_drag_state(manga_core::ui::SegDragKind::LibPanelTab);
    glass::draw_segmented_sticky(gl, r, batch, pal, d, &p.tabs, &labels, Some(tab_place.unwrap_or(active as f32)), 1.0, tab_held, None, p.tabs.track);

    let pad = gp::SHEET_CONTENT_DP * d;
    // The lines between rows start at the words and stop the content inset short of the sheet's edge.
    let rule = |batch: &mut Batch, row: Rect| crate::parts::draw_divider(batch, pal, d, row.x + pad, row.x + row.w - pad, row.y);
    let label = |r: &mut Renderer, batch: &mut Batch, row: Rect, text: &str, col: Rgba, room: f32| {
        r.text(gl, batch, text, row.x + pad, label_baseline_of(row.y, row.h, em), em, room, col, weight);
    };
    let tick = |batch: &mut Batch, row: Rect, on: bool| {
        if on {
            glass::draw_check(batch, row.x + row.w - pad - 6.5 * d, row.y + row.h * 0.5, 18.0 * d, 2.0 * d, accent);
        }
    };
    let room = p.panel.w - 2.0 * pad - 30.0 * d;
    let words = st.lib_words();
    match st.lib_sheet_tab {
        LibSheetTab::Filter => {
            let f = &st.library_filter;
            let items = [(st.tr(words.unread), Some(f.unread_only)), (st.tr("Started"), Some(f.started_only)), (st.tr("Completed"), Some(f.completed_only)), (st.tr("Reset filters"), None)];
            for (i, (text, on)) in items.iter().enumerate() {
                let row = p.rows[i];
                if i > 0 {
                    rule(batch, row);
                }
                match on {
                    Some(on) => {
                        label(r, batch, row, text, ink, room);
                        tick(batch, row, *on);
                    }
                    None => label(r, batch, row, text, accent, room),
                }
            }
        }
        LibSheetTab::Sort => {
            for (i, s) in LibrarySort::ALL.iter().enumerate() {
                let row = p.rows[i];
                if i > 0 {
                    rule(batch, row);
                }
                let on = st.settings.library_sort == *s;
                label(r, batch, row, st.tr(words.sort[i]), if on { accent } else { ink }, room);
                if on {
                    // Which way: the line's end says it.
                    arrow(batch, row.x + row.w - pad - 9.0 * d, row.y + row.h * 0.5, 9.0 * d, st.settings.library_sort_asc, 2.0 * d, accent);
                }
            }
        }
        LibSheetTab::Display => {
            if let Some(seg) = p.modes {
                let active = LibraryDisplay::ALL.iter().position(|m| *m == st.settings.library_display).unwrap_or(0);
                let (mode_place, mode_held) = st.seg_drag_state(manga_core::ui::SegDragKind::LibPanelDisplay);
                glass::draw_segmented_sticky(gl, r, batch, pal, d, &seg, &[st.tr("Compact"), st.tr("Comfort"), st.tr("List")], Some(mode_place.unwrap_or(active as f32)), 1.0, mode_held, None, seg.track);
            }
            let cols = manga_core::i18n::interpolate(st.tr("{n} per row"), &[("n", &st.settings.library_columns.to_string())]);
            rule(batch, p.rows[1]);
            label(r, batch, p.rows[1], st.tr("Grid columns"), ink, room - 90.0 * d);
            let vw = r.measure(&cols, pal.px(Role::RowValue, d), 120.0 * d, pal.weight(Role::RowValue));
            r.text(gl, batch, &cols, p.rows[1].x + p.rows[1].w - pad - vw, label_baseline_of(p.rows[1].y, p.rows[1].h, pal.px(Role::RowValue, d)), pal.px(Role::RowValue, d), vw + 2.0, accent, pal.weight(Role::RowValue));
            for (i, (text, on)) in [(2, (st.tr(words.badge), st.settings.show_unread_badges)), (3, (st.tr("Show category tabs"), st.settings.show_category_tabs))] {
                let row = p.rows[i];
                rule(batch, row);
                label(r, batch, row, text, ink, room - gp::SWITCH_W_DP * d);
                let sw = Rect::new(row.x + row.w - pad - gp::SWITCH_W_DP * d, row.y + (row.h - gp::SWITCH_H_DP * d) * 0.5, gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
                crate::parts::draw_switch(batch, pal, d, sw, on);
            }
        }
    }
}

/// A small arrow, `h` tall: up when `up`, else down.
fn arrow(batch: &mut Batch, cx: f32, cy: f32, h: f32, up: bool, w: f32, col: Rgba) {
    let s = if up { -1.0 } else { 1.0 };
    batch.stroke(cx, cy - h * s, cx, cy + h * s, w, col);
    batch.stroke(cx - h * 0.7, cy + h * 0.2 * s, cx, cy + h * s, w, col);
    batch.stroke(cx + h * 0.7, cy + h * 0.2 * s, cx, cy + h * s, w, col);
}
