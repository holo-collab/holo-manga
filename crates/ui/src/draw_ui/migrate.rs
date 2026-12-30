//! Migration screens: source list, per-source title picker, bulk migration progress,
//! target sources priority picker, and migration confirm panel.

use manga_core::i18n::interpolate;
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind, SEP};
use manga_core::ui::{AppState, BulkState, MigrateTargetRow, MigrateTargetsNext, BULK_ROW_H};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::palette::{palette, Role};

use super::widgets::{
    counted_tr, draw_bottom_action_bar, draw_bottom_action_bar_ex, draw_chevron_v, draw_cover_thumb_or_request,
    draw_pill_badge, draw_search_icon, draw_wait_mark, pill, thumb_r, wrap_lines, CARD_INSET,
    INSET_SHIFT,
};
use super::{bg, control_glass};

/// The Migrate question as the glass panel that grows out of the result that was tapped.
pub(super) fn draw_migrate_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, manga_core::ui::PanelKind::Migrate) else { return };
    let from = batch.len();
    if st.migrate_confirm.is_some() {
        crate::grow::flat_lenses(|| draw_migrate_confirm_sheet(gl, r, batch, st));
    }
    crate::grow::finish(batch, st, &view, from, crate::grow::page_frame(st));
}

fn draw_migrate_confirm_sheet(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let Some(mc) = st.migrate_confirm.as_ref() else { return };
    let d = st.density;
    let panel = st.migrate_panel();
    let words = st.migrate_words();
    let (px, pw) = (panel.x, panel.w);
    let top = panel.y;

    let (_hy, body_top, row_h, _btn_y, _btn_h) = st.migrate_confirm_layout();
    let bar = gp::sheet_bar(panel, d);
    crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, pal, &bar, words.title, control_glass(st), bg(st));
    let (_, go) = st.migrate_confirm_buttons();
    let (label, kind) = if mc.preview.is_none() {
        (st.tr("Checking…"), ButtonKind::Quiet)
    } else if mc.delete_old {
        (st.tr("Move"), ButtonKind::Primary)
    } else {
        (st.tr("Copy"), ButtonKind::Primary)
    };
    crate::parts::draw_button(gl, r, batch, pal, d, go, label, kind, false);
    let sy = top + (gp::SHEET_BAR_DP + 2.0) * d;
    let em = pal.px(Role::RowDesc, d);
    for (i, line) in st.migration_comparison().iter().enumerate() {
        let color = if i == 2 { pal.text } else { pal.sub };
        let y = label_baseline(sy + i as f32 * 20.0 * d, 20.0 * d, em);
        r.text(gl, batch, line, px + 20.0 * d, y, em, pw - 40.0 * d, Rgba::hex(color), pal.weight(Role::RowDesc));
    }

    let opts = [
        (words.progress, mc.migrate_chapters),
        (words.categories, mc.migrate_categories),
        (words.remove, mc.delete_old),
    ];
    for (i, (lbl, on)) in opts.iter().enumerate() {
        let y = body_top + i as f32 * row_h;
        let row = Rect::new(px, y, pw, row_h);
        if i > 0 {
            crate::parts::draw_card_divider(batch, pal, d, row, y);
        }
        let sw = Rect::new(px + pw - 16.0 * d - gp::SWITCH_W_DP * d, y + (row_h - gp::SWITCH_H_DP * d) * 0.5, gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
        let (em, weight, tw) = (pal.px(Role::RowTitle, d), pal.weight(Role::RowTitle), sw.x - px - 32.0 * d);
        let lines = wrap_lines(r, lbl, em, tw, 2, weight);
        if lines.len() <= 1 {
            r.text(gl, batch, lbl, px + 20.0 * d, label_baseline(row.y, row.h, em), em, tw, Rgba::hex(pal.text), weight);
        } else {
            let pitch = 18.0 * d;
            let top = row.y + (row.h - lines.len() as f32 * pitch) * 0.5;
            for (j, line) in lines.iter().enumerate() {
                r.text(gl, batch, line, px + 20.0 * d, label_baseline(top + j as f32 * pitch, pitch, em), em, tw, Rgba::hex(pal.text), weight);
            }
        }
        crate::parts::draw_switch(batch, pal, d, sw, *on);
    }
}

/// More > "Switch sources": each source the library uses, with tick boxes
/// to move all of a source's titles at once.
pub(super) fn draw_migrate_list(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let top = st.header_bottom();
    let (cx, cw) = (st.content_left(), st.content_width());
    let list = st.migrate_sources();
    let picked: Vec<_> = list.iter().filter(|m| st.migrate_sources_selected.contains(&m.source_id)).collect();
    let bar_top = if !picked.is_empty() { st.migrate_sources_bar_top() } else { st.height - st.bot_ins };
    let view_h = (bar_top - top).max(1.0);
    let sec_h = 34.0 * d;
    let row_h = 64.0 * d;
    st.max_scroll = (sec_h + list.len() as f32 * row_h - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    if list.is_empty() {
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(cx, top, cw, view_h), st.tr("Nothing in your library to move"), st.tr("Add titles or restore a backup first"));
        return;
    }
    let cull = if st.rows_under_header() { 0.0 } else { top };
    let sec_y = top - st.scroll_y;
    let list_from = batch.len();
    if sec_y + sec_h >= cull && sec_y <= bar_top {
        r.text(
            gl, batch,
            &interpolate(st.tr("Sources ({n}) · open to choose titles"), &[("n", &list.len().to_string())]),
            cx + 16.0 * d, sec_y + 23.0 * d,
            pal.px(Role::SectionLabel, d), cw - 32.0 * d,
            Rgba::hex(if pal.round && !pal.square { pal.sub } else { pal.accent }), pal.weight(Role::SectionLabel),
        );
    }
    let modern = pal.round;
    if modern {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, cx, cw, top + sec_h - st.scroll_y, list.len(), row_h, CARD_INSET, (cull, bar_top));
    }
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    for (i, ms) in list.iter().enumerate() {
        let y = top + sec_h + i as f32 * row_h - st.scroll_y;
        if y + row_h < cull || y > bar_top {
            continue;
        }
        crate::parts::draw_list_row_chrome(batch, pal, d, cx, cw, y, row_h, i > 0, 26.0, CARD_INSET);
        let cnt = ms.manga_count.to_string();
        let cnt_w = (r.measure(&cnt, pal.px(Role::Chip, d), 64.0 * d, pal.weight(Role::Chip)) + 18.0 * d).max(34.0 * d);
        let cnt_x = cx + cw - cnt_w - 72.0 * d - sh;
        let text_x = cx + 32.0 * d + sh;
        let text_w = (cnt_x - 10.0 * d - text_x).max(20.0 * d);

        let sc = if ms.is_installed { pal.green } else { pal.orange };
        batch.rect(Rect::new(cx + 14.0 * d + sh, y + 26.0 * d, 8.0 * d, 8.0 * d), Rgba::hex(sc), pill(pal, 8.0 * d));
        r.text(gl, batch, &ms.name, text_x, y + 29.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let sub = if ms.is_installed { st.tr("Installed") } else { st.tr("Not installed") };
        r.text(gl, batch, sub, text_x, y + 49.0 * d, pal.px(Role::RowDesc, d), text_w, Rgba::hex(if ms.is_installed { pal.sub } else { pal.warn_text }), pal.weight(Role::RowDesc));

        let badge = Rect::new(cnt_x, y + 18.0 * d, cnt_w, 26.0 * d);
        draw_pill_badge(gl, r, batch, badge, pill(pal, badge.h), Some(Rgba::hex(pal.accent).with_alpha(0.18)), None, &cnt, y + 36.0 * d, pal.px(Role::Chip, d), cnt_w, Rgba::hex(pal.accent), pal.weight(Role::Chip));
        let ticked = st.migrate_sources_selected.contains(&ms.source_id);
        crate::parts::draw_tri_tick(batch, pal, cx + cw - 47.0 * d - sh, y + 31.0 * d, d, ticked as i32);
    }
    batch.clip_y(list_from, cull, bar_top);
    if !picked.is_empty() {
        let manga: usize = picked.iter().map(|m| m.manga_count).sum();
        let n = picked.len();
        let titles = st.titles_label_tr(manga);
        let lbl = if n == 1 {
            interpolate(st.tr("Review 1 source · {titles}"), &[("titles", &titles)])
        } else {
            interpolate(st.tr("Review {n} sources · {titles}"), &[("n", &n.to_string()), ("titles", &titles)])
        };
        draw_bottom_action_bar(gl, r, batch, st, pal, cx, cw, bar_top, st.height, true, (&lbl, ButtonKind::Primary), None);
    } else if st.bot_ins > 0.0 {
        batch.rect(Rect::new(cx, bar_top, cw, st.height - bar_top), Rgba::hex(bg(st)), 0.0);
    }
}

pub(super) fn draw_migrate_source(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let items = st.migrate_source_mangas();
    let dup_ids = st.migrate_source_duplicate_ids();
    let picked = st.migrate_selected.len();
    let bar_top = if picked > 0 { st.bulk_bar_top() } else { st.height - st.bot_ins };
    let view_h = (bar_top - hb).max(1.0);
    let row_h = 68.0 * d;
    let all_h = manga_core::ui::MIGRATE_ALL_ROW_H * d;
    let hdr_h = if dup_ids.is_empty() { all_h } else { (manga_core::ui::MIGRATE_ALL_ROW_H + 40.0) * d };
    st.max_scroll = (hdr_h + items.len() as f32 * row_h - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);

    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let list_from = batch.len();
    let y = hb - st.scroll_y;
    if y + all_h >= cull && y <= bar_top {
        let all = !items.is_empty() && items.iter().all(|m| st.migrate_selected.contains(&m.id));
        crate::parts::draw_tri_tick(batch, pal, st.width - 57.0 * d, y + all_h * 0.5, d, all as i32);
        let lbl = if picked > 0 {
            st.tr("{picked} of {total} ticked").replace("{picked}", &picked.to_string()).replace("{total}", &items.len().to_string())
        } else {
            st.tr("Select all ({total})").replace("{total}", &items.len().to_string())
        };
        r.text(gl, batch, &lbl, 16.0 * d, y + all_h * 0.5 + 5.0 * d, pal.px(Role::SectionLabel, d), st.width - 120.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
        r.text(gl, batch, st.tr("Tick titles to migrate or remove"), 16.0 * d, y + all_h - 6.0 * d, pal.px(Role::RowDesc, d), st.width - 120.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }
    if !dup_ids.is_empty() {
        let chip_y = y + all_h + 4.0 * d;
        if chip_y + 32.0 * d >= cull && chip_y <= bar_top {
            let dups_selected = st.migrate_selected == dup_ids;
            let chip_lbl = if dups_selected {
                format!("Duplicates selected ({})", dup_ids.len())
            } else {
                format!("Select duplicates ({})", dup_ids.len())
            };
            let chip_w = (r.measure(&chip_lbl, pal.px(Role::Button, d), st.width - 32.0 * d, pal.weight(Role::Button)) + 28.0 * d)
                .clamp(128.0 * d, st.width - 32.0 * d);
            let chip_rect = Rect::new(16.0 * d, chip_y, chip_w, 30.0 * d);
            crate::parts::draw_nested_button(
                gl,
                r,
                batch,
                pal,
                d,
                chip_rect,
                &chip_lbl,
                if dups_selected { ButtonKind::Primary } else { ButtonKind::Tinted },
                false,
            );
        }
    }
    let modern = pal.round;
    if modern {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, 0.0, st.width, hb + hdr_h - st.scroll_y, items.len(), row_h, CARD_INSET, (cull, bar_top));
    }
    for (i, item) in items.iter().enumerate() {
        let y = hb + hdr_h + i as f32 * row_h - st.scroll_y;
        if y + row_h < cull || y > bar_top {
            continue;
        }
        crate::parts::draw_list_row_chrome(batch, pal, d, 0.0, st.width, y, row_h, i > 0, 56.0, CARD_INSET);
        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
        let thumb = Rect::new(14.0 * d + sh, y + 8.0 * d, 36.0 * d, 52.0 * d);
        let key = item.cover_key();
        draw_cover_thumb_or_request(r, batch, st, pal, thumb, thumb_r(pal, d, thumb.w), item.source_id, &key, &item.thumbnail_url);
        r.text(gl, batch, &item.title, 62.0 * d + sh, y + 29.0 * d, pal.px(Role::RowTitle, d), st.width - 140.0 * d - 2.0 * sh, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let is_dup = dup_ids.contains(&item.id);
        let mut sub = if item.kind == 1 {
            let eps = counted_tr(st, item.total_chapters as i64, true);
            let left = interpolate(st.tr("{n} unwatched"), &[("n", &item.unread_count.to_string())]);
            format!("{eps}{SEP}{left}")
        } else {
            let chs = counted_tr(st, item.total_chapters as i64, false);
            let left = interpolate(st.tr("{n} unread"), &[("n", &item.unread_count.to_string())]);
            format!("{chs}{SEP}{left}")
        };
        if is_dup {
            sub.push_str(SEP);
            sub.push_str(st.tr("Duplicate"));
        }
        r.text(
            gl,
            batch,
            &sub,
            62.0 * d + sh,
            y + 50.0 * d,
            pal.px(Role::RowDesc, d),
            st.width - 140.0 * d - 2.0 * sh,
            Rgba::hex(if is_dup { pal.accent } else { pal.sub }),
            pal.weight(Role::RowDesc),
        );
        let ticked = st.migrate_selected.contains(&item.id);
        crate::parts::draw_tri_tick(batch, pal, st.width - 57.0 * d - sh, y + row_h * 0.5, d, ticked as i32);
    }
    batch.clip_y(list_from, cull, bar_top);
    if picked > 0 {
        let rm_lbl = format!("{} ({picked})", st.tr("Remove"));
        let mig_lbl = format!("{} ({picked})", st.tr("Migrate"));
        draw_bottom_action_bar_ex(
            gl,
            r,
            batch,
            st,
            pal,
            0.0,
            st.width,
            bar_top,
            st.height,
            true,
            (&mig_lbl, ButtonKind::Primary),
            Some((&rm_lbl, ButtonKind::Quiet, true)),
        );
    } else if st.bot_ins > 0.0 {
        batch.rect(Rect::new(0.0, bar_top, st.width, st.height - bar_top), Rgba::hex(bg(st)), 0.0);
    }
}

pub(super) fn draw_bulk_migrate(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let bar_top = st.bulk_bar_top();
    let view_h = (bar_top - hb).max(1.0);
    let Some(bulk) = st.bulk.take() else { return };
    let row_h = BULK_ROW_H * d;
    st.max_scroll = (bulk.items.len() as f32 * row_h - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let modern = pal.round;
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    let half = (st.width - 72.0 * d - 2.0 * sh) * 0.5;
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let list_from = batch.len();
    if modern {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, 0.0, st.width, hb - st.scroll_y, bulk.items.len(), row_h, CARD_INSET, (cull, bar_top));
    }
    for (i, it) in bulk.items.iter().enumerate() {
        let y = hb + i as f32 * row_h - st.scroll_y;
        if y + row_h < cull || y > bar_top {
            continue;
        }
        crate::parts::draw_list_row_chrome(batch, pal, d, 0.0, st.width, y, row_h, i > 0, 46.0, CARD_INSET);
        let cy = y + row_h * 0.5;
        let can_tick = matches!(it.state, BulkState::Found { .. } | BulkState::Searching | BulkState::Waiting);
        if can_tick {
            crate::parts::draw_tri_tick(batch, pal, 18.0 * d + sh, cy, d, it.include as i32);
        }
        let lx = 50.0 * d + sh;
        r.text(gl, batch, &it.old.title, lx, cy - 4.0 * d, pal.px(Role::RowTitle, d), half - 8.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let from = st.source_display_name(it.old.source_id);
        r.text(gl, batch, &from, lx, cy + 16.0 * d, pal.px(Role::Meta, d), half - 8.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        crate::parts::draw_chevron_right(batch, lx + half + 4.0 * d, cy, d, Rgba::hex(pal.sub));
        let rx = lx + half + 20.0 * d;
        let rw = st.width - rx - 12.0 * d - sh;
        let (top, bottom, col) = match &it.state {
            BulkState::Waiting => (st.tr("Waiting").to_string(), String::new(), pal.sub),
            BulkState::Searching => (st.tr("Searching...").to_string(), String::new(), pal.sub),
            BulkState::Found { new, source } => (new.title.clone(), source.clone(), pal.text),
            BulkState::NotFound => (st.tr("No match").to_string(), String::new(), pal.error_text),
            BulkState::NoSources(lang) => (
                interpolate(st.tr("No {lang} source installed"), &[("lang", &manga_core::ui::language_name(lang))]),
                String::new(),
                pal.error_text,
            ),
            BulkState::Queued => (st.tr("Queued").to_string(), String::new(), pal.sub),
            BulkState::Migrating => (st.tr("Moving...").to_string(), String::new(), pal.accent),
            BulkState::Done => (st.tr("Moved").to_string(), it.target.as_ref().map(|t| t.title.clone()).unwrap_or_default(), pal.green),
            BulkState::Failed(e) => (st.tr("Failed").to_string(), e.clone(), pal.error_text),
        };
        let mut tx = rx;
        if matches!(it.state, BulkState::Searching | BulkState::Migrating) {
            let ph = st.spin_phase();
            tx += draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, rx, cy - 9.0 * d);
        }
        r.text(gl, batch, &top, tx, cy - 4.0 * d, pal.px(Role::RowTitle, d), (rw - (tx - rx)).max(20.0 * d), Rgba::hex(col), pal.weight(Role::RowTitle));
        if !bottom.is_empty() {
            r.text(gl, batch, &bottom, rx, cy + 16.0 * d, pal.px(Role::Meta, d), rw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        }
    }
    st.bulk = Some(bulk);
    batch.clip_y(list_from, cull, bar_top);

    draw_bottom_action_bar(
        gl, r, batch, st, pal, 0.0, st.width, bar_top, st.height, true,
        (st.tr("Migrate"), ButtonKind::Primary),
        Some((st.tr("Copy"), ButtonKind::Tinted)),
    );
}

pub(super) fn draw_migrate_targets(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let bar_top = st.bulk_bar_top();
    let view_h = (bar_top - hb).max(1.0);
    let (cx, cw) = (st.content_left(), st.content_width());
    let layout = st.migrate_targets_layout();
    let total_h = layout.last().map(|(ry, rh, _)| ry + rh).unwrap_or(0.0);
    st.max_scroll = (total_h + 12.0 * d - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let top = hb - st.scroll_y;
    let modern = pal.round;
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    let sel_count = st.migrate_targets.as_ref().map(|t| t.selected.len()).unwrap_or(0);
    let vis_sel_ranks: Vec<usize> = layout
        .iter()
        .filter_map(|(_, _, r)| if let MigrateTargetRow::Selected { rank, .. } = r { Some(*rank) } else { None })
        .collect();

    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let list_from = batch.len();
    if modern {
        let mut i = 0usize;
        while i < layout.len() {
            let is_sel = matches!(layout[i].2, MigrateTargetRow::Selected { .. });
            let is_unsel = matches!(layout[i].2, MigrateTargetRow::Unselected { .. });
            if is_sel || is_unsel {
                let start_y = top + layout[i].0;
                let row_h = layout[i].1;
                let mut count = 1usize;
                while i + count < layout.len()
                    && ((is_sel && matches!(layout[i + count].2, MigrateTargetRow::Selected { .. }))
                        || (is_unsel && matches!(layout[i + count].2, MigrateTargetRow::Unselected { .. })))
                {
                    count += 1;
                }
                crate::parts::draw_list_card_clipped_at(batch, pal, d, cx, cw, start_y, count, row_h, CARD_INSET, (cull, bar_top));
                i += count;
            } else {
                i += 1;
            }
        }
    }

    let mut prev_group_row = false;
    for (ry, rh, row) in &layout {
        let y = top + *ry;
        let visible = y + *rh >= cull && y <= bar_top;
        match row {
            MigrateTargetRow::SearchBar => {
                prev_group_row = false;
                if !visible {
                    continue;
                }
                let s = st.migrate_targets_search_rect();
                crate::parts::draw_text_field(batch, pal, d, s, if pal.round { s.h * 0.5 } else { 4.0 * d }, 1.0);
                draw_search_icon(batch, s.x + 20.0 * d, s.y + s.h * 0.5, d, Rgba::hex(crate::glass::field_hint_ink(pal)));
                let q = st.migrate_targets_query().trim();
                let em = pal.px(Role::Body, d);
                let text_y = label_baseline(s.y, s.h, em);
                let right_pad = if q.is_empty() { 16.0 * d } else { s.h + 4.0 * d };
                let tw = (s.w - 38.0 * d - right_pad).max(24.0 * d);
                if q.is_empty() {
                    r.text(gl, batch, st.tr("Search sources..."), s.x + 38.0 * d, text_y, em, tw, Rgba::hex(crate::glass::field_hint_ink(pal)), pal.weight(Role::Body));
                } else {
                    r.text(gl, batch, q, s.x + 38.0 * d, text_y, em, tw, Rgba::hex(pal.text), pal.weight(Role::Body));
                    if let Some(clr) = st.migrate_targets_search_clear_rect() {
                        crate::glass::draw_cross(
                            batch,
                            clr.x + clr.w * 0.5,
                            clr.y + clr.h * 0.5,
                            d,
                            Rgba::hex(pal.sub),
                        );
                    }
                }
            }
            MigrateTargetRow::FilterBar => {
                prev_group_row = false;
                if !visible {
                    continue;
                }
                for (chip, lbl, chosen) in st.migrate_targets_filter_chips() {
                    crate::parts::draw_row_chip(gl, r, batch, pal, d, chip, &lbl, chosen, st.settings.frosted_glass);
                }
            }
            MigrateTargetRow::QuickBar => {
                prev_group_row = false;
                if !visible {
                    continue;
                }
                let chips = st.migrate_targets_quick_chips();
                let exclude_cf = st.migrate_targets.as_ref().is_some_and(|t| t.exclude_cloudflare);
                let clear_lbl = if sel_count > 0 { st.tr("Clear") } else { st.tr("Auto") };
                let labels = [st.tr("Pinned"), st.tr("Select all"), clear_lbl, st.tr("No CF")];
                let chosen = [false, false, sel_count == 0 && !exclude_cf, exclude_cf];
                for (idx, chip) in chips.into_iter().enumerate() {
                    crate::parts::draw_row_chip(gl, r, batch, pal, d, chip, labels[idx], chosen[idx], st.settings.frosted_glass);
                }
            }
            MigrateTargetRow::HiddenSelected(hidden_n) => {
                prev_group_row = false;
                if !visible {
                    continue;
                }
                let pad_x = cx + 16.0 * d;
                let bw = cw - 32.0 * d;
                let pill_rect = Rect::new(pad_x, y + 4.0 * d, bw, *rh - 8.0 * d);
                let bg = Rgba::hex(pal.warn_text).with_alpha(if pal.round { 0.14 } else { 0.18 });
                batch.rect(pill_rect, bg, pill(pal, pill_rect.h * 0.45));
                let btn_lbl = st.tr("Drop hidden");
                let btn_w = (r.measure(btn_lbl, pal.px(Role::Chip, d), bw * 0.45, pal.weight(Role::Chip)) + 20.0 * d)
                    .clamp(84.0 * d, bw * 0.45);
                let btn_h = 26.0 * d;
                let btn_rect = Rect::new(
                    pill_rect.x + pill_rect.w - btn_w - 6.0 * d,
                    pill_rect.y + (pill_rect.h - btn_h) * 0.5,
                    btn_w,
                    btn_h,
                );
                crate::parts::draw_nested_button(gl, r, batch, pal, d, btn_rect, btn_lbl, ButtonKind::Quiet, true);
                let msg = format!("{hidden_n} hidden by filter");
                let em = pal.px(Role::RowDesc, d);
                let tw = (btn_rect.x - (pill_rect.x + 12.0 * d) - 8.0 * d).max(20.0 * d);
                r.text(
                    gl,
                    batch,
                    &msg,
                    pill_rect.x + 12.0 * d,
                    label_baseline(pill_rect.y, pill_rect.h, em),
                    em,
                    tw,
                    Rgba::hex(pal.warn_text),
                    pal.weight(Role::RowDesc),
                );
            }
            MigrateTargetRow::Empty => {
                prev_group_row = false;
                if !visible {
                    continue;
                }
                let msg = st.tr("No sources match these filters");
                let em = pal.px(Role::RowDesc, d);
                let mw = r.measure(msg, em, cw - 32.0 * d, pal.weight(Role::RowDesc));
                r.text(gl, batch, msg, cx + (cw - mw) * 0.5, label_baseline(y, *rh, em), em, cw - 32.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
            }
            MigrateTargetRow::Section(label) => {
                prev_group_row = false;
                if !visible {
                    continue;
                }
                r.text(
                    gl, batch, label, cx + 16.0 * d, y + 23.0 * d,
                    pal.px(Role::SectionLabel, d), cw - 32.0 * d,
                    Rgba::hex(if pal.round && !pal.square { pal.sub } else { pal.accent }), pal.weight(Role::SectionLabel),
                );
            }
            MigrateTargetRow::Selected { rank, source_id } => {
                let draw_div = prev_group_row;
                prev_group_row = true;
                if !visible {
                    continue;
                }
                crate::parts::draw_list_row_chrome(batch, pal, d, cx, cw, y, *rh, draw_div, 52.0, CARD_INSET);
                let cy = y + *rh * 0.5;
                let num = (*rank + 1).to_string();
                let badge_w = (26.0 + (num.len().saturating_sub(2) as f32) * 7.0) * d;
                let badge = Rect::new(cx + 14.0 * d + sh, cy - 13.0 * d, badge_w, 26.0 * d);
                draw_pill_badge(gl, r, batch, badge, pill(pal, badge.h), Some(Rgba::hex(pal.accent).with_alpha(0.18)), None, &num, cy + 5.0 * d, pal.px(Role::Chip, d), badge.w, Rgba::hex(pal.accent), pal.weight(Role::Chip));

                let src = st.source_by_id(*source_id);
                let name = src.map(|s| s.name.clone()).unwrap_or_else(|| format!("Source {source_id}"));
                let is_nsfw = src.is_some_and(|s| st.source_is_nsfw(s));
                let is_cf = src.is_some_and(|s| st.source_is_cloudflare(s));
                let raw_sub = st.source_second_line(*source_id);
                let mut tags: Vec<&str> = Vec::with_capacity(3);
                if is_nsfw {
                    tags.push("18+");
                }
                if is_cf {
                    tags.push(st.tr("Cloudflare"));
                }
                if !raw_sub.is_empty() {
                    tags.push(&raw_sub);
                }
                let sub = tags.join(" · ");
                let tx = badge.x + badge.w + 12.0 * d;
                let right = cx + cw;
                let text_w = (right - 142.0 * d - sh - tx).max(40.0 * d);
                r.text(gl, batch, &name, tx, y + 28.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &sub, tx, y + 48.0 * d, pal.px(Role::RowDesc, d), text_w, Rgba::hex(if is_nsfw || is_cf { pal.warn_text } else { pal.sub }), pal.weight(Role::RowDesc));

                let vis_pos = vis_sel_ranks.iter().position(|&rk| rk == *rank);
                let can_up = vis_pos.is_some_and(|p| p > 0);
                let can_dn = vis_pos.is_some_and(|p| p + 1 < vis_sel_ranks.len());
                let up_col = if can_up { Rgba::hex(pal.text) } else { Rgba::hex(pal.sub).with_alpha(0.32) };
                let dn_col = if can_dn { Rgba::hex(pal.text) } else { Rgba::hex(pal.sub).with_alpha(0.32) };
                let up_cx = right - 115.0 * d - sh * 0.4;
                let dn_cx = right - 77.0 * d - sh * 0.4;
                let btn_bg = Rgba::hex(pal.div).with_alpha(if pal.round { 0.45 } else { 0.3 });
                batch.rect(Rect::new(up_cx - 15.0 * d, cy - 15.0 * d, 30.0 * d, 30.0 * d), btn_bg, pill(pal, 30.0 * d));
                batch.rect(Rect::new(dn_cx - 15.0 * d, cy - 15.0 * d, 30.0 * d, 30.0 * d), btn_bg, pill(pal, 30.0 * d));
                draw_chevron_v(batch, up_cx, cy, 4.8 * d, 2.6 * d, 1.8 * d, true, up_col);
                draw_chevron_v(batch, dn_cx, cy, 4.8 * d, 2.6 * d, 1.8 * d, false, dn_col);

                crate::parts::draw_tri_tick(batch, pal, right - 36.0 * d - sh, cy, d, 1);
            }
            MigrateTargetRow::Unselected { source_id } => {
                let draw_div = prev_group_row;
                prev_group_row = true;
                if !visible {
                    continue;
                }
                crate::parts::draw_list_row_chrome(batch, pal, d, cx, cw, y, *rh, draw_div, 16.0, CARD_INSET);
                let cy = y + *rh * 0.5;
                let src = st.source_by_id(*source_id);
                let name = src.map(|s| s.name.clone()).unwrap_or_else(|| format!("Source {source_id}"));
                let is_nsfw = src.is_some_and(|s| st.source_is_nsfw(s));
                let is_cf = src.is_some_and(|s| st.source_is_cloudflare(s));
                let raw_sub = st.source_second_line(*source_id);
                let mut tags: Vec<&str> = Vec::with_capacity(3);
                if is_nsfw {
                    tags.push("18+");
                }
                if is_cf {
                    tags.push(st.tr("Cloudflare"));
                }
                if !raw_sub.is_empty() {
                    tags.push(&raw_sub);
                }
                let sub = tags.join(" · ");
                let tx = cx + 16.0 * d + sh;
                let right = cx + cw;
                let text_w = (right - 68.0 * d - sh - tx).max(40.0 * d);
                r.text(gl, batch, &name, tx, y + 28.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &sub, tx, y + 48.0 * d, pal.px(Role::RowDesc, d), text_w, Rgba::hex(if is_nsfw || is_cf { pal.warn_text } else { pal.sub }), pal.weight(Role::RowDesc));
                crate::parts::draw_tri_tick(batch, pal, right - 36.0 * d - sh, cy, d, 0);
            }
        }
    }

    let exclude_cf = st.migrate_targets.as_ref().is_some_and(|t| t.exclude_cloudflare);
    let effective_sel_count = if sel_count > 0 && exclude_cf {
        let avail_by_id: std::collections::HashMap<i64, manga_core::model::SourceInfo> = st
            .migrate_available_sources()
            .into_iter()
            .map(|s| (s.id, s))
            .collect();
        st.migrate_targets
            .as_ref()
            .map(|t| {
                t.selected
                    .iter()
                    .filter(|id| avail_by_id.get(id).is_some_and(|s| !st.source_is_cloudflare(s)))
                    .count()
            })
            .unwrap_or(0)
    } else {
        sel_count
    };
    let non_cf_count = if effective_sel_count == 0 && exclude_cf {
        st.migrate_available_sources()
            .iter()
            .filter(|s| st.migrate_source_matches_filter(s))
            .count()
    } else {
        0
    };
    let btn_lbl = match st.migrate_targets.as_ref().map(|t| &t.next) {
        Some(MigrateTargetsNext::Bulk(olds)) => {
            let titles = st.titles_label_tr(olds.len());
            if effective_sel_count == 0 && exclude_cf {
                interpolate(st.tr("Migrate {titles} · {n} non-CF"), &[("titles", &titles), ("n", &non_cf_count.to_string())])
            } else if effective_sel_count == 0 {
                interpolate(st.tr("Migrate {titles} · auto sources"), &[("titles", &titles)])
            } else if effective_sel_count == 1 {
                interpolate(st.tr("Migrate {titles} · 1 source"), &[("titles", &titles)])
            } else {
                interpolate(st.tr("Migrate {titles} · {n} sources"), &[("titles", &titles), ("n", &effective_sel_count.to_string())])
            }
        }
        Some(MigrateTargetsNext::Research) => {
            if effective_sel_count == 0 && exclude_cf {
                let tpl = if non_cf_count == 1 { st.tr("Search 1 non-CF source") } else { st.tr("Search {n} non-CF sources") };
                interpolate(tpl, &[("n", &non_cf_count.to_string())])
            } else if effective_sel_count == 0 {
                st.tr("Search all sources").to_string()
            } else if effective_sel_count == 1 {
                st.tr("Search 1 source").to_string()
            } else {
                interpolate(st.tr("Search {n} sources"), &[("n", &effective_sel_count.to_string())])
            }
        }
        _ => {
            if effective_sel_count == 0 && exclude_cf {
                let tpl = if non_cf_count == 1 { st.tr("Use 1 non-CF source") } else { st.tr("Use {n} non-CF sources") };
                interpolate(tpl, &[("n", &non_cf_count.to_string())])
            } else if effective_sel_count == 0 {
                st.tr("Auto-match source language").to_string()
            } else if effective_sel_count == 1 {
                st.tr("Save 1 target source").to_string()
            } else {
                interpolate(st.tr("Save {n} target sources"), &[("n", &effective_sel_count.to_string())])
            }
        }
    };
    batch.clip_y(list_from, cull, bar_top);
    draw_bottom_action_bar(gl, r, batch, st, pal, cx, cw, bar_top, st.height, true, (&btn_lbl, ButtonKind::Primary), None);
}
