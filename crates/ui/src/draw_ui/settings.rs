//! Settings hub, sub-pages, rows, Classic Appearance head, Private library settings,
//! Categories, Translations, Translation log, Model/Language pickers, and Update errors.

use manga_core::i18n::interpolate;
use manga_core::model::{Look, ThemeMode};
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_core::ui::{
    clock_hms, run_status_line, AppState, ModelRow, SetRowKind, SettingsSection, UeKind,
    TL_MODEL_ROW_H, TL_RUN_ROW_H, UE_EM_ITEM, UE_EM_RAW, UE_EM_SMALL, UE_EM_TITLE,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;

use crate::glass::LineIcon;
use crate::palette::{palette, Palette, Role, CLASSIC, MODERN_DARK, MODERN_LIGHT};

use super::bg;
use super::widgets::{
    draw_chevron_v, draw_look_card, draw_row_updown, draw_wrapped_text, row_value_right, shifted,
    wrap_all, CARD_INSET, INSET_SHIFT, PAGE_INSET,
};

/// More > Private library: the settings of the private library as rows.
pub(super) fn draw_private_settings(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let rows = st.private_settings_rows();
    crate::parts::measure_notes(r, st, pal, &rows, 0.0, st.width);
    let layout = st.settings_row_layout(&rows, 0.0, st.width);
    let rows_h = layout.last().map_or(0.0, |&(t, h, _)| t + h);
    let head = st.private_settings_head();
    let tail = if pal.round { 16.0 * d } else { 0.0 };
    st.max_scroll = (head + rows_h + tail - (st.page_bottom() - hb)).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    if pal.round {
        crate::parts::draw_card_clipped(batch, pal, d, Rect::new(PAGE_INSET * d, hb + head - st.scroll_y, st.width - 2.0 * PAGE_INSET * d, rows_h), (cull, st.height));
    }
    for (i, (title, sub, kind)) in rows.iter().enumerate() {
        let (top, row_h, _) = layout[i];
        let y = hb + head + top - st.scroll_y;
        if y + row_h < cull || y > st.height {
            continue;
        }
        let loading = st.private_bio_busy && title == st.tr("Biometric");
        draw_settings_row(gl, r, batch, st, pal, d, (0.0, st.width), y, row_h, i, title, sub, kind, false, false, loading);
    }
}

// --- Pick Lists (Model & Language Pickers) ---

const PICK_TEXT_DP: f32 = CARD_INSET + 16.0;

#[allow(clippy::too_many_arguments)]
fn draw_pick_row_frame(batch: &mut Batch, pal: &Palette, d: f32, width: f32, y: f32, row_h: f32, i: usize, chosen: Option<usize>, selected: bool) {
    if pal.round {
        if i > 0 && chosen != Some(i) && chosen != Some(i - 1) {
            crate::parts::draw_row_divider_at(batch, pal, d, 0.0, width, 16.0, y, CARD_INSET);
        }
        if selected {
            let hx = (CARD_INSET + 6.0) * d;
            crate::parts::draw_row_highlight(batch, pal, d, Rect::new(hx, y + 6.0 * d, width - 2.0 * hx, row_h - 12.0 * d), Rgba::hex(pal.accent).with_alpha(0.14), (pal.r_card - 6.0).max(8.0), None);
        }
    } else {
        crate::parts::draw_divider(batch, pal, d, 0.0, width, y + row_h - d);
        if selected {
            batch.rect(Rect::new(0.0, y, 4.0 * d, row_h - d), Rgba::hex(pal.accent), 0.0);
        }
    }
}

fn pick_list_init(batch: &mut Batch, pal: &Palette, st: &mut AppState, len: usize, row_h: f32) -> (f32, f32, f32, f32, f32) {
    let d = st.density;
    let hb = st.header_bottom();
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let top = st.subpage_list_top();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    st.max_scroll = (len as f32 * row_h + (top - hb) + 16.0 * d - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let tx = if pal.round { PICK_TEXT_DP * d } else { 16.0 * d };
    let w = st.width - 2.0 * tx;
    if pal.round {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, 0.0, st.width, top - st.scroll_y, len, row_h, CARD_INSET, (cull, st.height));
    }
    (d, cull, top, tx, w)
}

pub(super) fn draw_model_picker(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let rows = st.translate_model_rows();
    let row_h = TL_MODEL_ROW_H * st.density;
    let (d, hb, top, tx, w) = pick_list_init(batch, pal, st, rows.len(), row_h);
    let chosen = rows.iter().position(|r| matches!(r, ModelRow::Model { current: true, .. }));
    for (i, row) in rows.iter().enumerate() {
        let y = top + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        let selected = matches!(row, ModelRow::Model { current: true, .. });
        draw_pick_row_frame(batch, pal, d, st.width, y, row_h, i, chosen, selected);
        let mid = y + row_h * 0.5 + 5.0 * d;
        match row {
            ModelRow::Typed => {
                r.text(gl, batch, st.tr("Type a model name"), tx, mid, pal.px(Role::Button, d), w, Rgba::hex(pal.accent), pal.weight(Role::Button));
            }
            ModelRow::Note(text) => {
                draw_wrapped_text(gl, r, batch, text, tx, y + 22.0 * d, pal.px(Role::RowDesc, d), 16.0 * d, w, 2, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
            }
            ModelRow::Model { name, current } => {
                let col = if *current { pal.accent } else { pal.text };
                r.text(gl, batch, name, tx, mid, pal.px(Role::RowTitle, d), w, Rgba::hex(col), pal.weight(if *current { Role::RowTitle } else { Role::Body }));
            }
        }
    }
}

pub(super) fn draw_language_picker(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let rows = st.translate_language_rows();
    let row_h = TL_MODEL_ROW_H * st.density;
    let (d, hb, top, tx, w) = pick_list_init(batch, pal, st, rows.len(), row_h);
    let chosen = rows.iter().position(|(_, c)| *c);
    for (i, (name, current)) in rows.iter().enumerate() {
        let y = top + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        draw_pick_row_frame(batch, pal, d, st.width, y, row_h, i, chosen, *current);
        let col = if *current { pal.accent } else { pal.text };
        let mid = y + row_h * 0.5 + 5.0 * d;
        r.text(gl, batch, name, tx, mid, pal.px(Role::RowTitle, d), w, Rgba::hex(col), pal.weight(if *current { Role::RowTitle } else { Role::Body }));
    }
}

// --- Translations & Translation Log ---

fn tl_status_colour(pal: &Palette, status: &str) -> u32 {
    match status {
        "done" => pal.green,
        "running" => pal.accent,
        "waiting" | "cancelled" => pal.sub,
        _ => pal.error_text,
    }
}

pub(super) fn draw_translations(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.page_bottom() - hb).max(1.0);
    if st.translate_runs.is_empty() {
        st.max_scroll = 0.0;
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(0.0, hb, st.width, view_h), st.tr("No translations yet"), "");
        return;
    }
    let row_h = TL_RUN_ROW_H * d;
    st.max_scroll = st.tl_runs_max_scroll();
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let modern = pal.round;
    let cards = st.tl_run_cols().is_some();
    if modern && !cards {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, 0.0, st.width, hb - st.scroll_y, st.translate_runs.len(), row_h, CARD_INSET, (cull, st.height));
    }
    for (i, run) in st.translate_runs.iter().enumerate() {
        let row = st.tl_run_rect(i);
        let y = row.y;
        if y + row_h < cull || y > st.height {
            continue;
        }
        if cards {
            crate::parts::draw_card(batch, pal, d, row);
        } else if modern {
            if i > 0 {
                crate::parts::draw_row_divider_at(batch, pal, d, 0.0, st.width, 10.0, y, CARD_INSET);
            }
        } else {
            batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(bg(st)), 0.0);
        }
        let sh = if cards { 0.0 } else if modern { INSET_SHIFT * d } else { 0.0 };
        let (x0, x1) = (row.x + 16.0 * d + sh, row.x + row.w - if cards { 16.0 * d } else { 32.0 * d + sh });
        let when = clock_hms(run.created_ms, st.tz_offset_ms);
        let ww = r.measure(&when[..5], pal.px(Role::Meta, d), 60.0 * d, pal.weight(Role::Meta));
        let w = (x1 - x0).max(8.0);
        r.text(gl, batch, &run.manga_title, x0, y + 24.0 * d, pal.px(Role::RowTitle, d), (w - ww - 12.0 * d).max(8.0), Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        r.text(gl, batch, &run.chapter_name, x0, y + 43.0 * d, pal.px(Role::RowDesc, d), w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        let line = run_status_line(st, run, st.translating.get(&run.chapter_id).copied());
        r.text(gl, batch, &line, x0, y + 63.0 * d, pal.px(Role::Chip, d), w, Rgba::hex(tl_status_colour(pal, &run.status)), pal.weight(Role::Chip));
        r.text(gl, batch, &when[..5], x1 - ww, y + 24.0 * d, pal.px(Role::Meta, d), 60.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
    }
}

pub(super) fn draw_translation_log(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let clip_bot = st.page_bottom();
    let view_h = (clip_bot - hb).max(1.0);
    let Some(run) = st.translate_log_run.clone() else { return };
    for (rect, _, label) in st.translate_log_buttons() {
        crate::parts::draw_button(gl, r, batch, pal, d, rect, label, ButtonKind::Tinted, false);
    }
    let w = st.width - 32.0 * d;
    let clip_top = hb + 60.0 * d;
    let from = batch.len();
    let mut y = hb + 64.0 * d - st.scroll_y;
    let title = format!("{} · {}", run.manga_title, run.chapter_name);
    let title_lines = wrap_all(r, &title, pal.px(Role::RowTitle, d), w, pal.weight(Role::RowTitle));
    let n = title_lines.len().min(3).max(1);
    let title_h = n as f32 * 20.0 * d + 10.0 * d;
    if y + title_h >= clip_top && y <= clip_bot {
        draw_wrapped_text(gl, r, batch, &title, 16.0 * d, y + 18.0 * d, pal.px(Role::RowTitle, d), 20.0 * d, w, 3, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    }
    y += title_h;
    let line = run_status_line(st, &run, st.translating.get(&run.chapter_id).copied());
    let status_lines = wrap_all(r, &line, pal.px(Role::Chip, d), w, pal.weight(Role::Chip));
    let n = status_lines.len().min(8).max(1);
    let status_h = n as f32 * 18.0 * d + 14.0 * d;
    if y + status_h >= clip_top && y <= clip_bot {
        draw_wrapped_text(gl, r, batch, &line, 16.0 * d, y + 14.0 * d, pal.px(Role::Chip, d), 18.0 * d, w, 8, Rgba::hex(tl_status_colour(pal, &run.status)), pal.weight(Role::Chip));
    }
    y += status_h;
    if y >= clip_top && y <= clip_bot {
        crate::parts::draw_divider(batch, pal, d, 16.0 * d, 16.0 * d + w, y);
    }
    y += 10.0 * d;
    if run.log.trim().is_empty() {
        if y + 24.0 * d >= clip_top && y <= clip_bot {
            r.text(gl, batch, st.tr("Nothing has happened yet."), 16.0 * d, y + 16.0 * d, pal.px(Role::RowDesc, d), w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        }
        y += 24.0 * d;
    }
    let sw = 62.0 * d;
    for entry in run.log.lines().filter(|l| !l.trim().is_empty()) {
        let (stamp, text) = entry.split_once("  ").unwrap_or(("", entry));
        let wrapped = wrap_all(r, text, pal.px(Role::RowDesc, d), w - sw, pal.weight(Role::RowDesc));
        let n = wrapped.len().min(40).max(1);
        let entry_h = n as f32 * 17.0 * d + 6.0 * d;
        if y + entry_h >= clip_top && y <= clip_bot {
            let col = if text.starts_with("Failed") || text.contains("refus") || text.starts_with("No reply") { pal.error_text } else { pal.sub };
            r.text(gl, batch, stamp, 16.0 * d, y + 15.0 * d, pal.px(Role::Meta, d), sw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
            draw_wrapped_text(gl, r, batch, text, 16.0 * d + sw, y + 15.0 * d, pal.px(Role::RowDesc, d), 17.0 * d, w - sw, 40, Rgba::hex(col), pal.weight(Role::RowDesc));
        }
        y += entry_h;
    }
    batch.clip_y(from, clip_top, clip_bot);
    let content_h = y + st.scroll_y - hb + 24.0 * d;
    st.max_scroll = (content_h - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
}

// --- Update Errors ---

fn measure_update_errors(r: &mut Renderer, st: &AppState, pal: &Palette) {
    let d = st.density;
    let g = st.ue_geom();
    let groups = st.update_error_groups();
    let need = |r: &mut Renderer, text: &str, em: f32, w: f32, weight: Weight| {
        if !st.ue_measured(text, em, w) {
            let n = wrap_all(r, text, em, w, weight).len();
            st.set_ue_lines(text, em, w, n);
        }
    };
    for grp in &groups {
        need(r, grp.cause.title(), UE_EM_TITLE * d, g.head_text_w, pal.weight(Role::RowTitle));
        need(r, &grp.site_line(), UE_EM_SMALL * d, g.head_text_w, pal.weight(Role::RowDesc));
    }
    for card in st.update_error_cards().iter().filter(|c| c.open) {
        let grp = &groups[card.gi];
        need(r, &grp.raw, UE_EM_RAW * d, g.body_text_w, pal.weight(Role::RowDesc));
        let shown = if st.ue_all { grp.items.len() } else { grp.items.len().min(manga_core::ui::UE_TITLES_SHOWN) };
        for e in grp.items.iter().take(shown) {
            need(r, &e.title, UE_EM_ITEM * d, g.body_text_w - 24.0 * d, pal.weight(Role::RowTitle));
        }
    }
}

pub(super) fn draw_update_errors(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.page_bottom() - hb).max(1.0);
    if st.update_errors.is_empty() {
        st.max_scroll = 0.0;
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(0.0, hb, st.width, view_h), st.tr("No update errors"), st.tr("Everything was checked in the last update"));
        return;
    }
    measure_update_errors(r, st, pal);
    let g = st.ue_geom();
    let groups = st.update_error_groups();
    let cards = st.update_error_cards();
    st.max_scroll = (st.update_error_content_h() - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let accent = Rgba::hex(if pal.round { pal.main } else { pal.accent });
    let grey = crate::parts::row_mark_colour(pal);
    let (tw, bw) = (g.head_text_w, g.body_text_w);
    let from = batch.len();
    for card in &cards {
        let top = hb + card.y - st.scroll_y;
        if top + card.h < cull || top > st.height {
            continue;
        }
        let grp = &groups[card.gi];
        crate::parts::draw_card_clipped(batch, pal, d, Rect::new(g.x, top, g.w, card.h), (cull, st.height));
        let (wt, wd) = (pal.weight(Role::RowTitle), pal.weight(Role::RowDesc));
        if top + card.head_h >= cull && top <= st.height {
            let mut ly = top + g.pad;
            for line in wrap_all(r, grp.cause.title(), UE_EM_TITLE * d, tw, wt) {
                r.text(gl, batch, &line, g.x + g.pad, ly + UE_EM_TITLE * d * 0.82, UE_EM_TITLE * d, tw * 1.2, Rgba::hex(pal.text), wt);
                ly += 21.0 * d;
            }
            ly += 3.0 * d;
            for line in wrap_all(r, &grp.site_line(), UE_EM_SMALL * d, tw, wd) {
                r.text(gl, batch, &line, g.x + g.pad, ly + UE_EM_SMALL * d * 0.82, UE_EM_SMALL * d, tw * 1.2, Rgba::hex(pal.sub), wd);
                ly += 17.0 * d;
            }
            draw_chevron_v(batch, g.x + g.w - g.pad - 6.0 * d, top + card.head_h * 0.5, 5.0 * d, 2.5 * d, 1.8 * d, card.open, grey);
        }
        for part in &card.parts {
            let py = hb + part.y - st.scroll_y;
            if py + part.h < cull || py > st.height {
                continue;
            }
            let divider = |batch: &mut Batch| crate::parts::draw_divider(batch, pal, d, g.x + g.pad, g.x + g.w - g.pad, py - d * 0.5);
            match part.kind {
                UeKind::Hint => {}
                UeKind::Details => {
                    divider(batch);
                    let em = UE_EM_ITEM * d;
                    r.text(gl, batch, st.tr("Technical details"), g.x + g.pad, py + part.h * 0.5 + em * 0.35, em, bw, accent, wt);
                    draw_chevron_v(batch, g.x + g.w - g.pad - 6.0 * d, py + part.h * 0.5, 5.0 * d, 2.5 * d, 1.8 * d, st.ue_details, grey);
                }
                UeKind::Raw => {
                    let mut y = py + 2.0 * d;
                    for line in wrap_all(r, &grp.raw, UE_EM_RAW * d, bw, wd) {
                        r.text(gl, batch, &line, g.x + g.pad, y + UE_EM_RAW * d * 0.85, UE_EM_RAW * d, bw * 1.2, Rgba::hex(pal.sub), wd);
                        y += 16.0 * d;
                    }
                }
                UeKind::SwitchSource => {
                    let b = Rect::new(g.x + g.pad, py, g.w - 2.0 * g.pad, 44.0 * d);
                    crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("Switch source for failed titles"), ButtonKind::Quiet, false);
                }
                UeKind::Actions => {
                    let (retry, copy) = st.ue_buttons(part);
                    let dy = hb - st.scroll_y;
                    let at = |b: Rect| shifted(b, dy);
                    let busy = st.lib_sync.is_some();
                    crate::parts::draw_button_loading(gl, r, batch, pal, st, at(retry), st.tr("Try again"), ButtonKind::Primary, false, busy);
                    if let Some(c) = copy {
                        crate::parts::draw_button(gl, r, batch, pal, d, at(c), st.tr("Copy details"), if pal.round { ButtonKind::Quiet } else { ButtonKind::Tinted }, false);
                    }
                }
                UeKind::Title(i) => {
                    divider(batch);
                    let Some(e) = grp.items.get(i) else { continue };
                    let em = UE_EM_ITEM * d;
                    let mut y = py + 12.0 * d;
                    for line in wrap_all(r, &e.title, em, bw - 24.0 * d, wt) {
                        r.text(gl, batch, &line, g.x + g.pad, y + em * 0.82, em, bw, Rgba::hex(pal.text), wt);
                        y += 19.0 * d;
                    }
                    crate::parts::draw_chevron_right(batch, g.x + g.w - g.pad - 4.0 * d, py + part.h * 0.5, d, grey);
                }
                UeKind::ShowAll => {
                    divider(batch);
                    let label = if st.ue_all {
                        st.tr("Show fewer").to_string()
                    } else {
                        interpolate(st.tr("Show all {n}"), &[("n", &grp.items.len().to_string())])
                    };
                    let em = UE_EM_ITEM * d;
                    r.text(gl, batch, &label, g.x + g.pad, py + part.h * 0.5 + em * 0.35, em, bw, accent, wt);
                }
            }
        }
    }
    batch.clip_y(from, cull, st.height);
}

// --- Categories ---

pub(super) fn draw_categories(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let top = st.subpage_list_top();
    let view_h = (st.page_bottom() - hb).max(1.0);
    if st.categories.is_empty() {
        st.max_scroll = 0.0;
        let sub = st.categories_empty_words();
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(0.0, hb, st.width, view_h), st.tr("No custom categories yet"), &sub);
        return;
    }
    let row_h = gp::ROW_MIN_ONE_DP * d;
    st.max_scroll = (st.deep_total_h(st.categories.len(), row_h) + (top - hb) + st.scroll_bottom_gap() - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let modern = pal.round;
    let wide = st.deep_columns().0 > 1;
    if modern && !wide {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, 0.0, st.width, top - st.scroll_y, st.categories.len(), row_h, PAGE_INSET, (cull, st.height));
    }
    for (i, cat) in st.categories.iter().enumerate() {
        let (fx, fw, ry) = st.deep_cell(i, row_h);
        let y = top + ry - st.scroll_y;
        if y + row_h < cull || y > st.height {
            continue;
        }
        if modern && wide {
            crate::parts::draw_card(batch, pal, d, Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h));
        } else {
            crate::parts::draw_list_row_chrome(batch, pal, d, fx, fw, y, row_h, i > 0, gp::ROW_PAD_X_DP, PAGE_INSET);
        }
        let row = if modern { Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h) } else { Rect::new(fx, y, fw, row_h - d) };
        let g = gp::row_grid(row, gp::RowLead::None, gp::RowEnd::Glyph, d);
        let end = g.end.unwrap_or_default();
        let ey = end.y + end.h * 0.5;
        r.text(gl, batch, &cat.name, g.text_x, label_baseline(row.y, row.h, pal.px(Role::RowTitle, d)), pal.px(Role::RowTitle, d), (end.x - g.text_x).max(1.0), Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        crate::glass::draw_dots(batch, row.x + row.w - (g.text_x - row.x) - 8.8 * 20.0 / 24.0 * d, ey, 20.0 * d, Rgba::hex(pal.text));
    }
}

// --- Settings Hub & Sub-Pages ---

pub(super) fn draw_settings_hub(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let hub = st.hub_info();
    st.max_scroll = (hub.tops[st.hub_sections().len()] + 16.0 * d - (st.page_bottom() - hb)).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull = if st.rows_under_header() { 0.0 } else { hb };

    let inset = PAGE_INSET * d;
    let (a, b) = (hub.tops[0], hub.tops[st.hub_sections().len()]);
    crate::parts::draw_card_clipped(batch, pal, d, Rect::new(inset, hb - st.scroll_y + a, st.width - 2.0 * inset, b - a), (cull, st.height));
    let dy = hb - st.scroll_y;
    for (i, sec) in st.hub_sections().iter().enumerate() {
        let (row_h, y) = (hub.tops[i + 1] - hub.tops[i], hb + hub.tops[i] - st.scroll_y);
        if y + row_h < cull || y > st.height {
            continue;
        }
        if i > 0 {
            let card = Rect::new(PAGE_INSET * d, y, st.width - 2.0 * PAGE_INSET * d, row_h);
            crate::parts::draw_card_divider_from(batch, pal, d, card, y, st.hub_row_grid(i).text_x);
        }
        let line = match sec {
            SettingsSection::Appearance => LineIcon::Palette,
            SettingsSection::Library => LineIcon::Book,
            SettingsSection::Reader => LineIcon::Reader,
            SettingsSection::Player => LineIcon::Player,
            SettingsSection::Browse => LineIcon::Compass,
            SettingsSection::DataStorage | SettingsSection::DiySync | SettingsSection::LanTransfer => LineIcon::Data,
            SettingsSection::Translation | SettingsSection::AiService => LineIcon::Translate,
            SettingsSection::Tracking => LineIcon::Retry,
            SettingsSection::Torrentio | SettingsSection::Extension => LineIcon::Player,
            SettingsSection::About => LineIcon::Info,
        };
        let g = st.hub_row_grid(i);
        let g = gp::RowGrid { lead: g.lead.map(|l| shifted(l, dy)), end: g.end.map(|e| shifted(e, dy)), ..g };
        crate::parts::draw_grid_ends(batch, pal, d, &g, Some(line), 22.0, None, None);
        crate::parts::draw_row_text(gl, r, batch, pal, d, g.text_x, y, g.text_w, st.tr(sec.title()), "", 0, 0);
    }
}

pub(super) fn draw_settings_sub(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    sec: SettingsSection,
) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();

    let rows: Vec<(String, String, SetRowKind)> = st.settings_rows(sec);
    crate::parts::measure_notes(r, st, pal, &rows, 0.0, st.width);
    let layout = st.settings_row_layout(&rows, 0.0, st.width);
    let rows_h = layout.last().map_or(0.0, |&(t, h, _)| t + h);

    let modern = pal.round;
    let head = if modern {
        gp::PAGE_TOP_DP * d
    } else if sec == SettingsSection::Appearance {
        st.appearance_head_h()
    } else {
        0.0
    };
    let tail = if pal.round { 16.0 * d } else { 0.0 };
    st.max_scroll = (head + rows_h + tail - (st.page_bottom() - hb)).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    if sec == SettingsSection::Appearance && !modern {
        draw_appearance_head(gl, r, batch, st, pal);
    }
    let is_heading = |i: usize| matches!(rows[i].2, SetRowKind::Heading);
    let mut run_start = vec![false; rows.len()];
    if modern {
        let inset = PAGE_INSET * d;
        let mut i = 0;
        while i < rows.len() {
            if is_heading(i) {
                i += 1;
                continue;
            }
            let a = i;
            run_start[a] = true;
            while i < rows.len() && !is_heading(i) {
                i += 1;
            }
            let (top, bottom) = (layout[a].0, layout[i - 1].0 + layout[i - 1].1);
            crate::parts::draw_card_clipped(batch, pal, d, Rect::new(inset, hb + head + top - st.scroll_y, st.width - 2.0 * inset, bottom - top), (cull, st.height));
        }
    }
    let kinds: Vec<SetRowKind> = rows.iter().map(|r| r.2.clone()).collect();
    share_action_width(r, pal, d, &kinds);
    for (i, (title, sub, kind)) in rows.iter().enumerate() {
        let (top, row_h, _) = layout[i];
        let y = hb + head + top - st.scroll_y;
        if y + row_h < cull || y > st.height {
            continue;
        }
        if matches!(kind, SetRowKind::Heading) {
            let label_top = y + row_h - (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d;
            crate::parts::draw_section_label_box(gl, r, batch, pal, d, 0.0, label_top, st.width - 2.0 * gp::LABEL_X_DP * d, title);
            continue;
        }
        let shown_i = if run_start[i] || (!modern && (i == 0 || is_heading(i - 1))) { 0 } else { i.max(1) };
        let blocked = st.listed_row_blocked(sec, i).is_some() || st.listed_row_disabled(sec, i);
        let pick = st.listed_choice_at(sec, i).is_some();
        let loading = st.settings_row_loading(sec, i);
        draw_settings_row(gl, r, batch, st, pal, d, (0.0, st.width), y, row_h, shown_i, title, sub, kind, blocked, pick, loading);
    }
}

pub(crate) fn settings_value_w(r: &mut Renderer, pal: &Palette, d: f32, kind: &SetRowKind) -> f32 {
    match kind {
        SetRowKind::Value(v) => r.measure(v, pal.px(Role::RowValue, d), 132.0 * d, pal.weight(Role::RowValue)),
        _ => 0.0,
    }
}

thread_local! {
    /// The width every row-end text button of the page being drawn shares (0: each is as wide as its word).
    static ACTION_W: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// Sets the shared width of a page's row-end text buttons from the widest of `rows`' labels (0 for none).
pub(crate) fn share_action_width(r: &mut Renderer, pal: &Palette, d: f32, rows: &[SetRowKind]) {
    let w = rows
        .iter()
        .filter_map(|k| match k {
            SetRowKind::Action(a) if !a.is_empty() => Some(r.measure(a, pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button)) + 32.0 * d),
            _ => None,
        })
        .fold(0.0, f32::max);
    ACTION_W.with(|c| c.set(w));
}

/// A Modern row's grid: the words from 16 in, the end part (switch, chevron or a button as
/// wide as its word) in its own box.
pub(crate) fn settings_row_grid(r: &mut Renderer, pal: &Palette, d: f32, card: Rect, kind: &SetRowKind) -> gp::RowGrid {
    let end = match kind {
        SetRowKind::Toggle(_) => gp::RowEnd::Switch,
        SetRowKind::Action(a) if !a.is_empty() => gp::RowEnd::Button((r.measure(a, pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button)) + 32.0 * d).max(ACTION_W.with(|c| c.get())).max(gp::ROW_BUTTON_MIN_DP * d)),
        SetRowKind::Info | SetRowKind::Heading => gp::RowEnd::None,
        _ => gp::RowEnd::Glyph,
    };
    gp::row_grid(card, gp::RowLead::None, end, d)
}

/// One row of a settings page.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_settings_row(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    d: f32,
    (fx, fw): (f32, f32),
    y: f32,
    row_h: f32,
    i: usize,
    title: &str,
    sub: &str,
    kind: &SetRowKind,
    blocked: bool,
    pick: bool,
    loading: bool,
) {
    let tcol = if blocked { Rgba::hex(pal.sub) } else { Rgba::hex(pal.text) };
    let room = st.settings_note_room_px(kind, fx, fw);
    let lines = crate::parts::wrap_note(r, sub, pal.px(Role::RowDesc, d), room, pal.weight(Role::RowDesc), manga_core::ui::NOTE_MAX_LINES);
    let name_room = st.settings_name_room_px(kind, fx, fw);
    let names = crate::parts::wrap_note(r, title, pal.px(Role::RowTitle, d), name_room, pal.weight(Role::RowTitle), manga_core::ui::NAME_MAX_LINES);
    let step = st.settings_row_h_px(3) - st.settings_row_h_px(2);
    if i > 0 {
        let card = Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h);
        crate::parts::draw_card_divider(batch, pal, d, card, y);
    }
    let (de, dcol, dwt) = (pal.px(Role::RowDesc, d), Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    let card = st.card_row_rect(Rect::new(fx, y, fw, row_h));
    let g = settings_row_grid(r, pal, d, card, kind);
    let (nn, nl) = (names.len().max(1) as f32, lines.len() as f32);
    let block = nn * gp::ROW_NAME_LINE_DP + if nl > 0.0 { 1.0 + nl * gp::ROW_DESC_LINE_DP } else { 0.0 };
    let off = (row_h / d - block) * 0.5;
    let tb = off + gp::ROW_NAME_LINE_DP * 0.5 + 0.36 * 17.0;
    let db = off + nn * gp::ROW_NAME_LINE_DP + 1.0 + gp::ROW_DESC_LINE_DP * 0.5 + 0.36 * 13.0;
    for (k, &(a, b)) in names.iter().enumerate() {
        r.text(gl, batch, title[a..b].trim_end(), g.text_x, y + (tb + k as f32 * gp::ROW_NAME_LINE_DP) * d, pal.px(Role::RowTitle, d), name_room, tcol, pal.weight(Role::RowTitle));
    }
    for (k, &(a, b)) in lines.iter().enumerate() {
        r.text(gl, batch, sub[a..b].trim_end(), g.text_x, y + db * d + k as f32 * step, de, room, dcol, dwt);
    }
    if let Some(e) = g.end {
        let value_w = settings_value_w(r, pal, d, kind);
        match kind {
            SetRowKind::Toggle(on) => {
                if blocked {
                    crate::parts::draw_switch_dimmed(batch, pal, d, e, *on);
                } else {
                    crate::parts::draw_switch(batch, pal, d, e, *on);
                }
            }
            SetRowKind::Value(v) => {
                if loading {
                    let ph = st.spin_phase();
                    st.indicator_drawn = true;
                    crate::parts::draw_tinted_spinner(batch, pal, ph, e.x + e.w * 0.5, e.y + e.h * 0.5, 16.0 * d, Rgba::hex(pal.accent));
                } else {
                    if pick {
                        draw_row_updown(batch, pal, d, e);
                    } else {
                        crate::parts::draw_row_chevron(batch, pal, d, e);
                    }
                    r.text(gl, batch, v, row_value_right(e, d, pick) - value_w, y + row_h * 0.5 + 0.36 * pal.px(Role::RowValue, d), pal.px(Role::RowValue, d), 132.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowValue));
                }
            }
            SetRowKind::Action(a) if !a.is_empty() => crate::parts::draw_nested_button_loading(gl, r, batch, pal, st, e, a, ButtonKind::Tinted, blocked, loading),
            SetRowKind::Action(_) => {
                if loading {
                    let ph = st.spin_phase();
                    st.indicator_drawn = true;
                    crate::parts::draw_tinted_spinner(batch, pal, ph, e.x + e.w * 0.5, e.y + e.h * 0.5, 16.0 * d, Rgba::hex(pal.accent));
                } else {
                    crate::parts::draw_row_chevron(batch, pal, d, e);
                }
            }
            SetRowKind::Info | SetRowKind::Heading => {}
        }
    } else if loading {
        let ph = st.spin_phase();
        st.indicator_drawn = true;
        crate::parts::draw_tinted_spinner(batch, pal, ph, card.x + card.w - 24.0 * d, card.y + card.h * 0.5, 16.0 * d, Rgba::hex(pal.accent));
    }
}

/// The Classic Appearance head (`!pal.round`): look preview cards and, if `settings.look == Modern`,
/// the Theme and Frosted glass rows.
fn draw_appearance_head(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette) {
    let d = st.density;
    let top = st.header_bottom() - st.scroll_y;
    batch.rect(Rect::new(0.0, top, st.width, st.appearance_head_h()), Rgba::hex(bg(st)), 0.0);
    let modern_pal = if st.dark() { &MODERN_DARK } else { &MODERN_LIGHT };
    let cards = st.look_card_rects();
    let looks = [(st.tr("Classic"), &CLASSIC, Look::Classic), (st.tr("Modern"), modern_pal, Look::Modern)];
    for (c, (name, p, look)) in cards.iter().zip(looks) {
        draw_look_card(gl, r, batch, pal, p, d, *c, name, st.settings.look == look, false, None);
    }
    if st.settings.look != Look::Modern {
        return;
    }
    let row = st.theme_row_rect();
    crate::parts::draw_divider(batch, pal, d, 16.0 * d, st.width - 16.0 * d, row.y + row.h - d);
    r.text(gl, batch, st.tr("Theme"), gp::LABEL_X_DP * d, row.y + 28.0 * d, pal.px(Role::RowTitle, d), st.width - 110.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    let modes = [(st.tr("Dark"), ThemeMode::Dark), (st.tr("Light"), ThemeMode::Light), (st.tr("System"), ThemeMode::System)];
    let opts = st.theme_option_rects();
    let active = modes.iter().position(|(_, m)| st.settings.theme_mode == *m).unwrap_or(0);
    crate::parts::draw_segmented(gl, r, batch, pal, d, &opts, &[modes[0].0, modes[1].0, modes[2].0], active);

    let g = st.frosted_row_rect();
    let grid = gp::row_grid(st.card_row_rect(g), gp::RowLead::None, gp::RowEnd::Switch, d);
    let (tb, _) = crate::parts::row_base(pal, g.h / d, 0);
    r.text(gl, batch, st.tr("Frosted glass"), grid.text_x, g.y + tb * d, pal.px(Role::RowTitle, d), grid.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    if let Some(e) = grid.end {
        crate::parts::draw_switch(batch, pal, d, e, st.settings.frosted_glass);
    }
}
