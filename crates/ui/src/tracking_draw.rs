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
use manga_core::ui::ui_parts::ButtonKind;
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
        ListLine { name: &c.name, sub: &c.sub, current: false, read: false, downloaded: false, heading: c.sentence || c.heading, wrap: c.sentence, lang: "", error: c.error, big: c.sentence, reserve: resv, cover: c.cover.as_deref() }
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


/// The Sync log and the Link library, on the app's page-with-cards style: rows on a rounded
/// card (Modern) or flat rows (Classic) with the same grid, dividers and row height as the
/// Settings pages, a primary button where the page has one, a tick circle at a review row's end.
/// Every place comes from core (`tracking_page_geo`); the rows are built once and kept.
pub(crate) fn draw_tracking_page(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use crate::draw_ui::{draw_row_chevron, row_value_right, settings_row_grid, settings_value_w};
    use crate::palette::Role;
    use manga_core::ui::{PageEnd, SetRowKind};
    let pal = palette(st);
    let d = st.density;
    let v = st.tracking_page_view();
    let g = st.tracking_page_geo();
    let hb = st.header_bottom();
    st.max_scroll = st.tracking_page_max_scroll();
    let (ink, soft, err) = (Rgba::hex(pal.text), Rgba::hex(pal.sub), Rgba::hex(pal.error_text));
    let (tem, dem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let (tw, dw) = (pal.weight(Role::RowTitle), pal.weight(Role::RowDesc));
    let from = batch.len();
    // The state lines: words on the page, from the card's words.
    for (i, row) in v.states().iter().enumerate() {
        let y = g.states_y + i as f32 * g.state_h;
        let c = if row.error { err } else if row.dim { soft } else { ink };
        r.text(gl, batch, &row.name, g.x + if pal.round { gp::ROW_PAD_X_DP } else { 18.0 } * d, y + g.state_h * 0.5 + 0.36 * tem, tem, g.w - 2.0 * gp::ROW_PAD_X_DP * d, c, tw);
    }
    let mut draw_card = |gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, rows: &[manga_core::ui::PageRow], y0: f32, h: f32| {
        if rows.is_empty() {
            return;
        }
        if pal.round {
            batch.rect(Rect::new(g.x, y0, g.w, h * rows.len() as f32), Rgba::hex(pal.card), pal.r_card * d);
        }
        // Only the rows in view are drawn.
        let first = (((hb - y0) / h).floor().max(0.0) as usize).min(rows.len());
        let last = ((((g.foot_top.unwrap_or(st.height) + h) - y0) / h).ceil().max(0.0) as usize).min(rows.len());
        for i in first..last {
            let row = &rows[i];
            let y = y0 + i as f32 * h;
            let kind = match &row.end {
                PageEnd::None => SetRowKind::Info,
                PageEnd::Chevron | PageEnd::Tick(_) => SetRowKind::Action(""),
                PageEnd::Value(s) => SetRowKind::Value(s.clone()),
                PageEnd::Button(w) => SetRowKind::Action(w),
            };
            let has_sub = !row.sub.is_empty();
            let (text_x, text_w, name_base, sub_base);
            if pal.round {
                if i > 0 {
                    crate::settings_draw::rule(batch, pal, d, Rect::new(g.x, y, g.w, h), y);
                }
                let grid = settings_row_grid(r, pal, d, Rect::new(g.x, y, g.w, h), &kind);
                let (tb, db) = gp::row_baselines_dp(h / d, usize::from(has_sub));
                (text_x, text_w, name_base, sub_base) = (grid.text_x, grid.text_w, y + tb * d, y + db * d);
                if let Some(e) = grid.end {
                    match &row.end {
                        PageEnd::Tick(on) => crate::glass::draw_tick(batch, pal, d, e.x + e.w * 0.5, e.y + e.h * 0.5, *on),
                        PageEnd::Chevron => draw_row_chevron(batch, pal, d, e),
                        PageEnd::Value(val) => {
                            draw_row_chevron(batch, pal, d, e);
                            let vw = settings_value_w(r, pal, d, &kind);
                            r.text(gl, batch, val, row_value_right(e, d, false) - vw, y + h * 0.5 + 0.36 * pal.px(Role::RowValue, d), pal.px(Role::RowValue, d), 132.0 * d, soft, pal.weight(Role::RowValue));
                        }
                        PageEnd::Button(w) => crate::parts::draw_button(gl, r, batch, pal, d, e, w, ButtonKind::Tinted, false),
                        PageEnd::None => {}
                    }
                }
            } else {
                batch.rect(Rect::new(g.x, y, g.w, h - d), Rgba::hex(bg(st)), 0.0);
                batch.rect(Rect::new(g.x + 16.0 * d, y + h - d, g.w - 32.0 * d, d), Rgba::hex(pal.row_div), 0.0);
                let mut right = g.x + g.w - 18.0 * d;
                match &row.end {
                    PageEnd::Tick(on) => {
                        crate::glass::draw_tick(batch, pal, d, g.x + g.w - tick_zone(d) * 0.5, y + h * 0.5, *on);
                        right = g.x + g.w - tick_zone(d);
                    }
                    _ => {}
                }
                let word = match &row.end {
                    PageEnd::Value(s) => Some(s.as_str()),
                    PageEnd::Button(w) => Some(*w),
                    _ => None,
                };
                if let Some(w) = word {
                    let wd = r.measure(w, pal.px(Role::RowValue, d), 132.0 * d, pal.weight(Role::RowValue));
                    r.text(gl, batch, w, g.x + g.w - wd - 18.0 * d, y + h * 0.5 + 4.0 * d, pal.px(Role::RowValue, d), 132.0 * d, Rgba::hex(pal.accent), pal.weight(Role::RowValue));
                    right = g.x + g.w - wd - 30.0 * d;
                }
                let mid = y + (h - manga_core::ui::CLASSIC_NAME_LINE_DP * d) * 0.5 + manga_core::ui::CLASSIC_NAME_LINE_DP * d * 0.5 + 0.36 * tem;
                (text_x, text_w, name_base, sub_base) = (g.x + 18.0 * d, (right - g.x - 18.0 * d).max(8.0), if has_sub { y + 28.0 * d } else { mid }, y + 49.0 * d);
            }
            // The first line: the name gives way; the result word and numbers stay whole.
            let name_ink = if row.dim { soft } else { ink };
            let tail = format!("{}{}", row.keep, row.keep_bad);
            let shown = if tail.is_empty() { row.name.clone() } else { r.shorten_keeping_end(&row.name, &tail, tem, text_w, tw) };
            if !row.keep_bad.is_empty() && shown.ends_with(&row.keep_bad) {
                let head = &shown[..shown.len() - row.keep_bad.len()];
                let hw = r.text(gl, batch, head, text_x, name_base, tem, text_w, name_ink, tw);
                r.text(gl, batch, &row.keep_bad, text_x + hw, name_base, tem, text_w, err, tw);
            } else {
                r.text(gl, batch, &shown, text_x, name_base, tem, text_w, name_ink, tw);
            }
            if has_sub {
                if row.sub_bad.is_empty() {
                    r.text(gl, batch, &row.sub, text_x, sub_base, dem, text_w, soft, dw);
                } else {
                    let head = format!("{} \u{b7} ", row.sub);
                    let hw = r.text(gl, batch, &head, text_x, sub_base, dem, text_w, soft, dw);
                    r.text(gl, batch, &row.sub_bad, text_x + hw, sub_base, dem, (text_w - hw).max(8.0), err, dw);
                }
            }
        }
    };
    draw_card(gl, r, batch, v.top(), g.top_y, g.top_row_h);
    draw_card(gl, r, batch, v.card(), g.card_y, g.card_row_h);
    // The quiet line under the card.
    if !v.note.is_empty() {
        r.text(gl, batch, &v.note, g.x + gp::ROW_PAD_X_DP * d, g.note_y + NOTE_H * d * 0.5 + 0.36 * dem, dem, g.w - 2.0 * gp::ROW_PAD_X_DP * d, soft, dw);
    }
    let bottom = g.foot_top.unwrap_or(st.page_bottom());
    batch.clip_y(from, hb, bottom);
    // The one primary button: under the cards, or fixed at the foot (greyed when it does nothing).
    if let (Some(b), Some(row)) = (g.button, v.button()) {
        let hidden_by_scroll = g.foot_top.is_none() && (b.y + b.h < hb || b.y > st.page_bottom());
        if !hidden_by_scroll {
            let kind = if row.dim { ButtonKind::Quiet } else { ButtonKind::Primary };
            crate::parts::draw_button(gl, r, batch, pal, d, b, &row.name, kind, false);
        }
    }
}

const NOTE_H: f32 = 28.0;

fn tick_zone(d: f32) -> f32 {
    64.0 * d
}
