//! Main 5 Mihon tabs (Library, Updates, History, Browse, More), category strip,
//! Continue reading row, manga grid & list, and site rows.

use std::fmt::Write;
use manga_core::i18n::interpolate;
use manga_core::model::{LibraryDisplay, Look, MangaItem};
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind, SEP};
use manga_core::ui::{
    AppState, BrowseSubTab, HistoryRow, MainTab, MoreRow, Screen, SourceButton, SourceRow,
    UpdatesRow,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::glass::{self, LineIcon};
use crate::palette::{palette, Palette, Role};
use crate::parts::draw_section_label;

use super::bg;
use super::browse::draw_extensions_body;
use super::chrome::draw_media_switch;
use super::widgets::{
    bar_fill, draw_centered_text, draw_clear_mark, draw_close_icon, draw_cog,
    draw_cover_or_request, draw_cover_thumb_or_request, draw_letter_tile, draw_pill_badge,
    draw_pin, draw_progress_bar, draw_spinner, pill, rect_center, says,
    shifted, thumb_r, CARD_INSET, INSET_SHIFT, PAGE_INSET,
};

/// Modern's source row on the shared row grid. The card, divider, and (when `tile_bg_drawn`)
/// rounded letter-tile background are already batched by the caller so all text/icons stay in
/// one contiguous `UiFast` draw call.
#[allow(clippy::too_many_arguments)]
fn draw_modern_site_row(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    d: f32,
    (cx, cw): (f32, f32),
    ids: &[i64],
    src: &manga_core::model::SourceInfo,
    y: f32,
    tile_bg_drawn: bool,
) {
    let p = st.site_row_parts(ids, y, cx, cw);
    let dy = y - p.card.y;
    let off = |b: Rect| shifted(b, dy);
    let av = off(p.tile);
    let pill_col = if src.is_local { pal.green } else { pal.accent };
    if tile_bg_drawn {
        let letter: String = src.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
        draw_centered_text(gl, r, batch, &letter, av.x, av.w, av.y + av.h * 0.5 + 7.0 * d, pal.px(Role::Heading, d), av.w, Rgba::hex(pill_col), pal.weight(Role::Heading));
    } else {
        draw_letter_tile(gl, r, batch, pal, d, av, gp::INNER_R_DP * d, pill_col, &src.name);
    }
    let cy = y + p.card.h * 0.5;
    let is_cf = st.source_is_cloudflare(src);
    let cf_lbl = st.tr("Cloudflare");
    let cf_pill_w = if is_cf {
        (r.measure(cf_lbl, pal.px(Role::Badge, d), 96.0 * d, pal.weight(Role::Badge)) + 10.0 * d).max(56.0 * d)
    } else {
        0.0
    };
    let name_max = if is_cf { (p.text_w - cf_pill_w - 6.0 * d).max(40.0 * d) } else { p.text_w };
    r.text(gl, batch, &src.name, p.text_x, cy - 3.0 * d, pal.px(Role::RowTitle, d), name_max, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    if is_cf {
        let nw = r.measure(&src.name, pal.px(Role::RowTitle, d), name_max, pal.weight(Role::RowTitle));
        let ox = p.text_x + nw + 6.0 * d;
        batch.rect(Rect::new(ox, cy - 17.0 * d, cf_pill_w, 18.0 * d), Rgba::hex(pal.warn_text).with_alpha(0.16), 9.0 * d);
        r.text(gl, batch, cf_lbl, ox + 5.0 * d, cy - 3.5 * d, pal.px(Role::Badge, d), cf_pill_w - 8.0 * d, Rgba::hex(pal.warn_text), pal.weight(Role::Badge));
    }
    let meta = st.site_second_line(ids);
    r.text(gl, batch, &meta, p.text_x, cy + 19.0 * d, pal.px(Role::Meta, d), p.text_w, Rgba::hex(pal.sub), pal.weight(Role::Meta));
    if let Some(b) = p.latest.map(off) {
        crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("Latest"), ButtonKind::Tinted, false);
    }
    if let Some(b) = p.pin.map(off) {
        let pinned = st.site_pinned(ids);
        let (icon, col) = if pinned { (LineIcon::PinFilled, glass::glass_ink(pal, false)) } else { (LineIcon::Pin, Rgba::hex(pal.sub)) };
        glass::draw_end_icon_cached(gl, r, batch, icon, b.x + b.w - gp::END_BOX_OVER_DP * d, b.y + b.h * 0.5, 20.0 * d, col);
    }
}

/// The Library's one Continue reading item: Modern's small card at the right of the chip row,
/// or Classic's flat strip under the tabs.
fn draw_continue_row(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let Some(card) = st.continue_card() else { return };
    if st.continue_items.is_empty() {
        return;
    }
    let hovered = st.hover.is_some_and(|(h, _)| h.rect == Rect::new(card.x + st.frame_shift(), card.y, card.w, card.h));
    crate::library_draw::draw_continue_card(gl, r, batch, st, pal, card);
    if hovered {
        batch.outline(card, Rgba::hex(pal.accent).with_alpha(0.6), pal.r_card * d, 1.0 * d);
    }
}

/// The library's pinned category row, in the header's second strip.
pub(crate) fn draw_category_strip(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let flow = st.library_flow();
    let hb = st.flow_strip_top().unwrap_or_else(|| st.header_bottom());
    let cx = st.content_left();
    let full_w = st.content_width();
    let cw = full_w - st.continue_reserve();
    let cat_h = st.cat_strip_h();
    let underline = st.shown_look() == Look::Classic;
    let classic = underline && !pal.round;
    if classic {
        batch.rect(Rect::new(cx, hb, full_w, cat_h), Rgba::hex(bar_fill(st, pal)), 0.0);
        batch.rect(Rect::new(cx, hb + cat_h - d, full_w, d), Rgba::hex(pal.div), 0.0);
    } else if !flow {
        batch.rect(Rect::new(cx, hb, full_w, cat_h), Rgba::hex(bg(st)), 0.0);
    }
    if !st.has_category_tabs() {
        st.cat_total_w = 0.0;
        st.cat_scroll = 0.0;
        draw_continue_row(gl, r, batch, st);
        return;
    }
    let n_tabs = st.chip_count();
    let private_at = (0..n_tabs).find(|&i| st.chip_kind(i) == Some(manga_core::ui::LibChip::Private));
    let strip = st.category_strip();
    let chip_glass = st.settings.frosted_glass;
    let chip_y = if flow || classic {
        hb + (cat_h - gp::SEG_H_DP * d) * 0.5
    } else {
        hb + st.strip_top_pad() + (st.strip_row_h() - gp::SEG_H_DP * d) * 0.5
    };
    let arrow_w = 36.0 * d;
    let (pad, gap, margin, em) = if classic {
        (28.0 * d, 0.0, 0.0, pal.px(Role::TabLabel, d))
    } else if underline {
        (28.0 * d, 0.0, 16.0 * d, pal.px(Role::TabLabel, d))
    } else {
        (28.0 * d, 8.0 * d, 16.0 * d, pal.px(Role::Chip, d))
    };
    let mut label = String::new();
    let (lock_w, lock_gap) = if classic { (14.0 * d, 5.0 * d) } else { (16.0 * d, 6.0 * d) };
    let lead = |i: usize| if Some(i) == private_at { lock_w + lock_gap } else { 0.0 };
    let upper = |dst: &mut String, src: &str| {
        dst.clear();
        if underline {
            dst.extend(src.chars().flat_map(char::to_uppercase));
        } else {
            dst.push_str(src);
        }
    };
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for i in 0..n_tabs {
            st.chip_name(i).hash(&mut h);
        }
        (cw.to_bits(), d.to_bits(), underline, classic).hash(&mut h);
        h.finish()
    };
    if st.cat_label_widths.0 != key || st.cat_label_widths.1.len() != n_tabs {
        let mut widths = Vec::with_capacity(n_tabs);
        for i in 0..n_tabs {
            upper(&mut label, st.chip_name(i).unwrap_or(""));
            widths.push(r.measure(&label, em, cw, pal.weight(if underline { Role::TabLabel } else { Role::Chip })) + lead(i));
        }
        st.cat_label_widths = (key, widths);
    }
    let widths = std::mem::take(&mut st.cat_label_widths.1);
    let total: f32 = widths.iter().map(|w| w + pad).sum::<f32>() + gap * (n_tabs - 1) as f32 + margin * 2.0;
    let overflow = total > cw + 0.5 && !pal.round;
    if pal.round {
        st.cat_total_w = total;
        st.cat_scroll = st.cat_scroll.clamp(0.0, (total - cw).max(0.0));
    } else {
        st.cat_total_w = 0.0;
        st.cat_scroll = 0.0;
    }
    let mut first = if pal.round { 0 } else { st.cat_first.min(n_tabs - 1) };
    if overflow {
        let avail = cw - 2.0 * arrow_w;
        let mut used = 0.0;
        let mut max_first = n_tabs - 1;
        for ti in (0..n_tabs).rev() {
            used += widths[ti] + pad + if ti < n_tabs - 1 { gap } else { 0.0 };
            if used > avail + 0.5 && ti < n_tabs - 1 {
                break;
            }
            max_first = ti;
        }
        first = first.min(max_first);
    } else {
        first = 0;
    }
    st.cat_first = first;
    let mut hits = std::mem::take(&mut st.cat_tab_hits);
    hits.clear();
    hits.resize(n_tabs, Rect::new(0.0, 0.0, 0.0, 0.0));
    st.cat_strip_overflow = overflow;
    if underline && pal.round {
        batch.rect(Rect::new(cx + 16.0 * d, chip_y + gp::SEG_H_DP * d - d, (cw - 32.0 * d).max(1.0), d), Rgba::hex(pal.div), 0.0);
    }
    {
        let limit = if pal.round { strip.right } else if overflow { strip.right - arrow_w } else { strip.right - margin };
        let mut x = if pal.round { cx + margin - st.cat_scroll } else if overflow { cx + arrow_w } else { cx + margin };
        let mut spans = std::mem::take(&mut st.cat_chip_spans);
        spans.clear();
        for ti in first..n_tabs {
            upper(&mut label, st.chip_name(ti).unwrap_or(""));
            let lw = if pal.round { widths[ti] } else { widths[ti].min((limit - x).max(8.0)) };
            let w = lw + pad;
            if pal.round {
                spans.push((x + st.cat_scroll - cx, w));
                if x + w < cx || x > limit {
                    x += w + gap;
                    continue;
                }
            } else if ti > first && x + w > limit + 0.5 {
                break;
            }
            let act = st.chip_chosen(ti);
            let lock = (Some(ti) == private_at).then_some(st.private_unlocked);
            if classic {
                if act {
                    batch.rect(Rect::new(x, hb + cat_h - 2.0 * d, w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
                }
                let col = if act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
                let mut tx = x + 14.0 * d;
                if let Some(open) = lock {
                    glass::draw_line_icon_cached(gl, r, batch, if open { LineIcon::LockOpen } else { LineIcon::Lock }, tx + lock_w * 0.5, hb + cat_h * 0.5 - 1.0 * d, lock_w, col);
                    tx += lock_w + lock_gap;
                }
                r.text(gl, batch, &label, tx, hb + 24.0 * d, em, (limit - tx).max(8.0), col, pal.weight(Role::TabLabel));
            } else if underline {
                let tab = Rect::new(x, chip_y, w, gp::SEG_H_DP * d);
                if act {
                    batch.rect(Rect::new(tab.x, tab.y + tab.h - 2.0 * d, tab.w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
                }
                let col = if act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
                let mut tx = x + 14.0 * d;
                if let Some(open) = lock {
                    glass::draw_line_icon_cached(gl, r, batch, if open { LineIcon::LockOpen } else { LineIcon::Lock }, tx + lock_w * 0.5, tab.y + tab.h * 0.5 - 1.0 * d, lock_w, col);
                    tx += lock_w + lock_gap;
                }
                r.text(gl, batch, &label, tx, label_baseline(tab.y, tab.h, em), em, (x + w - tx).max(8.0), col, pal.weight(Role::TabLabel));
            } else {
                let chip = Rect::new(x, chip_y, w, gp::SEG_H_DP * d);
                match lock {
                    Some(open) => crate::parts::draw_row_chip_lock(gl, r, batch, pal, d, chip, &label, act, chip_glass, open),
                    None => crate::parts::draw_row_chip(gl, r, batch, pal, d, chip, &label, act, chip_glass),
                }
            }
            hits[ti] = Rect::new(x, hb, w, cat_h);
            x += w + gap;
        }
        st.cat_chip_spans = spans;
        if pal.round {
            let chosen = st.chosen_chip_index();
            let marker = if st.private_chip { Some(i64::MIN) } else { st.active_category };
            if st.cat_revealed != Some(marker) {
                st.cat_revealed = Some(marker);
                if let Some((l, w)) = st.cat_chip_spans.get(chosen).copied() {
                    st.cat_scroll = manga_core::ui::ui_parts::reveal_scroll(st.cat_scroll, cw, l, l + w, 16.0 * d, (total - cw).max(0.0));
                }
            }
        }
    }
    if pal.round && st.cat_scroll < (total - cw).max(0.0) - 0.5 {
        crate::parts::draw_chip_fade(batch, d, cx + cw, chip_y, gp::SEG_H_DP * d, bg(st));
    }
    if overflow {
        let mid = hb + cat_h / 2.0;
        let at_start = first == 0;
        let at_end = hits.last().is_some_and(|h| h.w > 0.0);
        let right_x = strip.right - arrow_w / 2.0;
        for (ax, dir, dim) in [(cx + arrow_w / 2.0, -1.0f32, at_start), (right_x, 1.0, at_end)] {
            let col = Rgba::hex(if dim { pal.div } else { pal.accent });
            if pal.round {
                batch.circle(ax, mid, 14.0 * d, Rgba::hex(pal.raised));
            }
            let (w, h) = if pal.round { (4.0 * d, 6.0 * d) } else { (5.0 * d, 8.0 * d) };
            batch.stroke(ax - dir * w / 2.0, mid - h, ax + dir * w / 2.0, mid, 2.0 * d, col);
            batch.stroke(ax + dir * w / 2.0, mid, ax - dir * w / 2.0, mid + h, 2.0 * d, col);
        }
    }
    st.cat_label_widths.1 = widths;
    st.cat_tab_hits = hits;
    if st.continue_on_strip() {
        if let Some(card) = st.continue_card() {
            let gap = manga_core::ui::ui_parts::MARGIN_DP * d;
            batch.rect(Rect::new(card.x - gap, hb, full_w - (card.x - gap - cx), cat_h), Rgba::hex(bg(st)), 0.0);
        }
        draw_continue_row(gl, r, batch, st);
    }
}

// --- Main 5 Mihon Tabs ---

pub(super) fn draw_main_content(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    tab: MainTab,
) {
    let pal = palette(st);
    let hb = st.page_top();
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let view_h = (st.bottom_bar_top() - hb).max(1.0);
    let cx = st.content_left();
    let cw = st.content_width();

    if tab == MainTab::Library && st.library_flow() {
        crate::library_draw::draw_flow(gl, r, batch, st);
        return;
    }
    if st.top_scrolls() && !st.top_pinned() && st.media_switch_rect().y + st.media_switch_rect().h > 0.0 {
        draw_media_switch(gl, r, batch, st);
    }
    if st.glass_page() {
        match tab {
            MainTab::Updates => return crate::pages_draw::draw_updates(gl, r, batch, st),
            MainTab::History => return crate::pages_draw::draw_history(gl, r, batch, st),
            _ => {}
        }
    }
    match tab {
        MainTab::Library => draw_library_tab(gl, r, batch, st, pal, cx, cw, hb, view_h),
        MainTab::Updates => draw_updates_tab(gl, r, batch, st, pal, cx, cw, hb, view_h),
        MainTab::History => draw_history_tab(gl, r, batch, st, pal, cx, hb, view_h),
        MainTab::Browse => draw_browse_tab(gl, r, batch, st, pal, cx, cw, hb, cull),
        MainTab::More => draw_more_tab(gl, r, batch, st, pal, cx, cw, hb, view_h),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_library_tab(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    _cx: f32,
    _cw: f32,
    hb: f32,
    view_h: f32,
) {
    let d = st.density;
    let mut content_top = hb;
    let mut content_h = view_h;
    let show_cats = st.library_strip();
    if show_cats {
        content_top += st.cat_strip_h();
        content_h = (view_h - st.cat_strip_h()).max(1.0);
    }
    let items = st.visible_library_shared();
    let total = st.lib_titles().len();
    let show_banner = st.has_library_banner() && total > 0;
    if show_banner {
        content_top += 32.0 * d;
        content_h = (content_h - 32.0 * d).max(1.0);
    }
    if st.shows_continue_row() {
        let grid_top = st.library_grid_top();
        content_h = (content_h - (grid_top - content_top)).max(1.0);
        content_top = grid_top;
    }

    if total == 0 {
        st.max_scroll = 0.0;
        crate::library_draw::draw_empty(gl, r, batch, st, pal);
    } else if items.is_empty() {
        st.max_scroll = 0.0;
        if let Some(p) = st.library_filtered_empty_page() {
            crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
        }
    } else if st.settings.library_display == LibraryDisplay::List {
        draw_manga_list(gl, r, batch, st, &items, content_top, content_h);
    } else {
        let comfortable = st.settings.library_display == LibraryDisplay::ComfortableGrid;
        draw_manga_grid(gl, r, batch, st, &items, content_top, content_h, false, comfortable);
    }
}

/// Pinned Classic-Library overlays drawn outside the retained scroll cache so they never shift
/// with `u_offset`.
pub(super) fn draw_library_pinned_overlays(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
) {
    if st.library_flow() {
        return;
    }
    let pal = palette(st);
    let d = st.density;
    let hb = st.page_top();
    let cx = st.content_left();
    let cw = st.content_width();
    let show_cats = st.library_strip();
    let banner_y = hb + if show_cats { st.cat_strip_h() } else { 0.0 };
    let total = st.lib_titles().len();
    let show_banner = st.has_library_banner() && total > 0;
    if st.shows_continue_row() && !pal.round {
        draw_continue_row(gl, r, batch, st);
    }
    if show_banner {
        let shown = st.visible_library_shared().len();
        draw_library_filter_banner(gl, r, batch, st, cx, cw, banner_y, shown, total);
    }
    if show_cats {
        draw_category_strip(gl, r, batch, st);
    }
    let _ = d;
}

#[allow(clippy::too_many_arguments)]
fn draw_updates_tab(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    cx: f32,
    cw: f32,
    hb: f32,
    view_h: f32,
) {
    let d = st.density;
    let banner_h = st.updates_banner_h();
    let list_top = hb + banner_h;
    let cells = st.updates_cells(0.0);
    let content_h = cells.iter().map(|c| c.y + c.h).fold(0.0, f32::max);
    st.max_scroll = (content_h + 16.0 * d - (view_h - banner_h)).max(0.0);
    if st.shows_update_errors_strip() {
        batch.rect(Rect::new(cx, hb, cw, banner_h), Rgba::hex(pal.red).with_alpha(0.16), 0.0);
        let lbl = if st.update_errors_has_reasons() {
            interpolate(st.tr("{line} · see why"), &[("line", &st.update_errors_line())])
        } else {
            st.update_errors_line()
        };
        r.text(gl, batch, &lbl, cx + 16.0 * d, hb + 27.0 * d, pal.px(Role::SectionLabel, d), cw - 48.0 * d, Rgba::hex(pal.text), pal.weight(Role::SectionLabel));
    } else if banner_h > 0.0 && st.lib_sync.is_none() {
        batch.rect(Rect::new(cx, hb, cw, banner_h), Rgba::hex(bar_fill(st, pal)), 0.0);
        let (em, w) = (pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
        let note = st.updates_note();
        r.text(gl, batch, note, cx + 16.0 * d, hb + 27.0 * d, em, cw - 32.0 * d, Rgba::hex(pal.sub), w);
    }
    if let Some(p) = st.updates_empty_page() {
        crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
        return;
    }
    let modern = pal.round;
    if modern {
        let shift = list_top - st.scroll_y;
        let rows = cells.iter().map(|c| (shift + c.y, c.h, matches!(c.row, UpdatesRow::Item(_))));
        crate::parts::draw_card_runs_at(batch, pal, d, cx, cw, (list_top, st.content_bottom()), rows, CARD_INSET);
    }
    let bot = st.content_bottom();
    let mut prev_item = false;
    let mut vis_items: Vec<(f32, f32, f32, f32, bool, usize)> = Vec::with_capacity(20);
    for cell in &cells {
        let (ry, rh) = (cell.y, cell.h);
        let (cx, cw) = (cell.x, cell.w);
        let y = list_top + ry - st.scroll_y;
        let after_item = prev_item;
        prev_item = matches!(cell.row, UpdatesRow::Item(_));
        if y + rh < list_top || y > bot {
            continue;
        }
        match &cell.row {
            UpdatesRow::Note | UpdatesRow::Errors => {}
            UpdatesRow::AiringBanner => {
                crate::third_party_draw::draw_updates_airing_banner(gl, r, batch, st, pal, Rect::new(cx, y, cw, rh));
            }
            UpdatesRow::Header(label) => {
                draw_section_label(gl, r, batch, pal, d, label, cx + 16.0 * d, y + 25.0 * d, cw - 32.0 * d);
                if !modern {
                    batch.rect(Rect::new(cx + 16.0 * d, y + rh - 2.0 * d, cw - 32.0 * d, d), Rgba::hex(pal.accent).with_alpha(0.35), 0.0);
                }
            }
            UpdatesRow::Item(i) => vis_items.push((cx, cw, y, rh, after_item, *i)),
        }
    }
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    // Layer 1: chrome + covers
    let mut key = std::mem::take(&mut st.key_buf);
    for &(cx, cw, y, rh, after_item, i) in &vis_items {
        crate::parts::draw_list_row_chrome(batch, pal, d, cx, cw, y, rh, after_item, 56.0, CARD_INSET);
        let u = &st.updates[i];
        let (sid, url) = (u.source_id, u.thumbnail_url.clone());
        key.clear();
        let _ = write!(key, "cov:{}:{}", u.source_id, u.manga_url);
        let thumb = Rect::new(cx + 14.0 * d + sh, y + 8.0 * d, 36.0 * d, 52.0 * d);
        draw_cover_thumb_or_request(r, batch, st, pal, thumb, thumb_r(pal, d, thumb.w), sid, &key, &url);
        let unread = st.updates_group(i).iter().any(|&j| !st.updates[j].read);
        if unread {
            batch.rect(Rect::new(cx + cw - 24.0 * d - sh, y + 29.0 * d, 8.0 * d, 8.0 * d), Rgba::hex(pal.accent), pill(pal, 8.0 * d));
        }
    }
    st.key_buf = key;
    // Layer 2: text
    for &(cx, cw, y, _rh, _after_item, i) in &vis_items {
        let unread = st.updates_group(i).iter().any(|&j| !st.updates[j].read);
        let tc = if unread { Rgba::hex(pal.text) } else { Rgba::hex(pal.sub) };
        let summary = st.updates_summary(i);
        let title = &st.updates[i].manga_title;
        r.text(gl, batch, title, cx + 62.0 * d + sh, y + 28.0 * d, pal.px(Role::RowTitle, d), cw - 96.0 * d - 2.0 * sh, tc, pal.weight(Role::RowTitle));
        r.text(gl, batch, &summary, cx + 62.0 * d + sh, y + 50.0 * d, pal.px(Role::RowDesc, d), cw - 96.0 * d - 2.0 * sh, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }
    if let Some(sync) = st.lib_sync.clone() {
        batch.rect(Rect::new(cx, hb, cw, banner_h), Rgba::hex(bar_fill(st, pal)), 0.0);
        let lbl = st.tr("Updating library {done} / {total}").replace("{done}", &sync.done.to_string()).replace("{total}", &sync.total.to_string());
        r.text(gl, batch, &lbl, cx + 16.0 * d, hb + 22.0 * d, pal.px(Role::Button, d), cw * 0.5, Rgba::hex(pal.text), pal.weight(Role::Button));
        if !sync.last_title.is_empty() {
            let tw = cw * 0.45;
            let w = r.measure(&sync.last_title, pal.px(Role::RowDesc, d), tw, pal.weight(Role::RowDesc)).min(tw);
            r.text(gl, batch, &sync.last_title, cx + cw - 16.0 * d - w, hb + 22.0 * d, pal.px(Role::RowDesc, d), tw, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        }
        let frac = sync.done as f32 / sync.total.max(1) as f32;
        draw_progress_bar(batch, pal, cx + 16.0 * d, hb + 34.0 * d, cw - 32.0 * d, 4.0 * d, frac);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_history_tab(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    cx: f32,
    hb: f32,
    view_h: f32,
) {
    let d = st.density;
    if let Some(p) = st.history_empty_page() {
        st.max_scroll = 0.0;
        crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
        return;
    }
    let layout = st.history_layout();
    let side_end = st.history_pickup_layout().map_or(0.0, |p| p.bottom + st.scroll_y - hb);
    if let Some(&(ly, lh, _)) = layout.last() {
        st.max_scroll = ((ly + lh + st.scroll_y - hb).max(side_end) - view_h).max(0.0);
    }
    let rw = st.history_row_w();
    let modern = pal.round;
    let bot = st.content_bottom();
    if modern {
        let rows = layout.iter().map(|(y, h, row)| (*y, *h, matches!(row, HistoryRow::Item(_))));
        crate::parts::draw_card_runs_at(batch, pal, d, cx, rw, (hb, bot), rows, CARD_INSET);
    }
    let mut prev_item = false;
    let mut vis_items: Vec<(f32, f32, bool, usize)> = Vec::with_capacity(20);
    // Binary search first visible row in O(log N) instead of scanning all 8,122 rows every frame.
    let start_idx = layout.partition_point(|&(y, h, _)| y + h < hb).saturating_sub(1);
    for (idx, (y, row_h, row)) in layout.iter().enumerate().skip(start_idx) {
        let after_item = if idx == start_idx && start_idx > 0 { matches!(layout[start_idx - 1].2, HistoryRow::Item(_)) } else { prev_item };
        prev_item = matches!(row, HistoryRow::Item(_));
        if *y > bot {
            break;
        }
        if y + row_h < hb {
            continue;
        }
        match row {
            HistoryRow::Header(label) => {
                draw_section_label(gl, r, batch, pal, d, label, cx + 16.0 * d, y + 25.0 * d, rw - 32.0 * d);
            }
            HistoryRow::Item(i) => vis_items.push((*y, *row_h, after_item, *i)),
        }
    }
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    // Layer 1: row chrome, covers, close icons
    let mut key = std::mem::take(&mut st.key_buf);
    for &(y, row_h, after_item, i) in &vis_items {
        crate::parts::draw_list_row_chrome(batch, pal, d, cx, rw, y, row_h, after_item, 57.0, CARD_INSET);
        let (sid, murl, turl) = {
            let h = &st.history[i];
            (h.source_id, h.manga_url.as_str(), h.thumbnail_url.clone())
        };
        key.clear();
        let _ = write!(key, "cov:{sid}:{murl}");
        let thumb = Rect::new(cx + 14.0 * d + sh, y + 9.0 * d, 37.0 * d, 54.0 * d);
        draw_cover_thumb_or_request(r, batch, st, pal, thumb, thumb_r(pal, d, thumb.w), sid, &key, &turl);
        if let Some(xr) = st.history_remove_rect(i) {
            let (xx, xy) = rect_center(xr);
            if pal.round {
                draw_clear_mark(batch, pal, d, xx, xy);
            } else {
                draw_close_icon(batch, xx, xy, d, Rgba::hex(pal.sub));
            }
        }
    }
    st.key_buf = key;
    // Layer 2: titles, subtitles, timestamps
    let (rem_em, rem_w) = (pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
    let mut sub_buf = String::with_capacity(64);
    for &(y, _row_h, _after_item, i) in &vis_items {
        let time = st.history_time(i);
        let tw_time = st.cached_text_w(&time, rem_em, || r.measure(&time, rem_em, 60.0 * d, rem_w));
        let text_w = (rw - 63.0 * d - 64.0 * d - tw_time - 12.0 * d - 2.0 * sh).max(60.0);
        let h = &st.history[i];
        r.text(gl, batch, &h.manga_title, cx + 63.0 * d + sh, y + 29.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        sub_buf.clear();
        sub_buf.push_str(&h.chapter_name);
        if st.kind() == 2 {
            if h.last_page_read > 0 {
                let _ = write!(sub_buf, "{SEP}{}%", manga_core::ui::novel_progress_pct(h.last_page_read));
            }
        } else if st.kind() != 1 {
            let _ = write!(sub_buf, "{SEP}{}", interpolate(st.tr("Page {n}"), &[("n", &(h.last_page_read + 1).to_string())]));
        }
        r.text(gl, batch, &sub_buf, cx + 63.0 * d + sh, y + 51.0 * d, rem_em, text_w, Rgba::hex(pal.accent), rem_w);
        if let Some(xr) = st.history_remove_rect(i) {
            r.text(gl, batch, &time, xr.x - tw_time - 4.0 * d, y + 40.0 * d, rem_em, 60.0 * d, Rgba::hex(pal.sub), rem_w);
        }
    }
    let bottom = st.content_bottom();
    crate::pages_draw::draw_pickups(gl, r, batch, st, pal, d, hb, bottom);
}

#[allow(clippy::too_many_arguments)]
fn draw_browse_tab(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    cx: f32,
    cw: f32,
    hb: f32,
    cull: f32,
) {
    let d = st.density;
    let content_top = hb;
    let sub_view_h = (st.bottom_bar_top() - content_top).max(1.0);

    match st.browse_subtab {
        BrowseSubTab::Sources => {
            let mut y_off = 0.0f32;
            if !st.source_query.trim().is_empty() {
                let gy = content_top - st.scroll_y;
                let gh = 48.0 * d;
                if pal.round {
                    batch.rect(Rect::new(cx + 14.0 * d, gy + 4.0 * d, cw - 28.0 * d, gh - 8.0 * d), Rgba::hex(pal.accent).with_alpha(0.16), (gh - 8.0 * d) * 0.5);
                } else {
                    batch.rect(Rect::new(cx, gy, cw, gh - d), Rgba::hex(pal.accent).with_alpha(0.16), 0.0);
                }
                let glbl = st.tr("Global search for \"{query}\"  >").replace("{query}", st.source_query.trim());
                r.text(gl, batch, &glbl, cx + 16.0 * d, gy + 30.0 * d, pal.px(Role::SectionLabel, d), cw - 32.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
                y_off += gh;
            }
            let rows = st.source_cells_cached();
            let mut site_count = 0usize;
            let mut single_site_id = None;
            for c in rows.iter() {
                if let SourceRow::Site(ids) = &c.row {
                    site_count += 1;
                    if site_count == 1 && ids.len() == 1 {
                        single_site_id = Some(ids[0]);
                    } else {
                        single_site_id = None;
                    }
                }
            }
            let only_local = site_count == 1 && single_site_id.is_some_and(|id| st.source_by_id(id).is_some_and(|s| s.is_local));
            if site_count == 0 && !st.discover_banner_shown() {
                st.max_scroll = 0.0;
                if let Some(p) = st.browse_empty_page() {
                    crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
                }
                return;
            }
            let wide = st.source_columns().0 > 1;
            let list_h = rows.iter().map(|c| c.y + c.h).fold(0.0, f32::max);
            st.max_scroll = (y_off + list_h + st.scroll_bottom_gap() - sub_view_h).max(0.0);
            let top = st.sources_list_top();
            let modern = pal.round;
            let bot = st.content_bottom();
            if modern && !wide {
                let it = rows.iter().map(|c| (top + c.y, c.h, matches!(c.row, SourceRow::Site(_))));
                crate::parts::draw_card_runs_at(batch, pal, d, cx, cw, (cull, bot), it, CARD_INSET);
                // Batch all visible rows' rounded letter-tile backgrounds into one UiShape run
                // before the text/divider/pin UiFast run (eliminates ~18 pipeline switches/frame).
                for cell in rows.iter() {
                    let y = top + cell.y;
                    if y + cell.h < cull || y > bot {
                        continue;
                    }
                    if let SourceRow::Site(ids) = &cell.row {
                        let main_id = st.site_main(ids);
                        let Some(src) = st.source_by_id(main_id) else { continue };
                        let p = st.site_row_parts(ids, y, cell.fx, cell.fw);
                        let av = shifted(p.tile, y - p.card.y);
                        let pill_col = if src.is_local { pal.green } else { pal.accent };
                        batch.rect(av, Rgba::hex(pill_col).with_alpha(0.18), gp::INNER_R_DP * d);
                    }
                }
            }
            let mut prev_site = false;
            for cell in rows.iter() {
                let (ry, rh) = (cell.y, cell.h);
                let (cx, cw) = (cell.fx, cell.fw);
                let y = top + ry;
                let after_site = prev_site;
                prev_site = matches!(cell.row, SourceRow::Site(_));
                if y + rh < cull || y > bot {
                    continue;
                }
                match &cell.row {
                    SourceRow::Header(title) => {
                        crate::parts::draw_section_label_box(gl, r, batch, pal, d, cx, y, cw - 2.0 * gp::LABEL_X_DP * d, title);
                    }
                    SourceRow::Discover => {
                        let m = if modern { PAGE_INSET } else { 0.0 } * d;
                        let r_banner = Rect::new(cx + m, y + if modern { 4.0 * d } else { 0.0 }, cw - 2.0 * m, rh - if modern { 8.0 * d } else { 0.0 });
                        crate::third_party_draw::draw_browse_discover_banner(gl, r, batch, st, pal, r_banner);
                    }
                    SourceRow::AddMore => {
                        let m = if modern { PAGE_INSET } else { 14.0 } * d;
                        let b = Rect::new(cx + m, y + 8.0 * d, cw - 2.0 * m, rh - 16.0 * d);
                        let lbl = if st.kind() == 1 { st.tr("Add more anime sites") } else { st.tr("Add more sources") };
                        crate::parts::draw_button(gl, r, batch, pal, d, b, lbl, ButtonKind::Tinted, false);
                    }
                    SourceRow::Site(ids) => {
                        let main_id = st.site_main(ids);
                        let Some(src) = st.source_by_id(main_id).cloned() else { continue };
                        if modern && wide {
                            crate::parts::draw_card(batch, pal, d, Rect::new(cx + CARD_INSET * d, y, cw - 2.0 * CARD_INSET * d, rh));
                        } else {
                            crate::parts::draw_list_row_chrome(batch, pal, d, cx, cw, y, rh, after_site, gp::ROW_PAD_X_DP + gp::SLOT_DP + gp::SLOT_GAP_DP, CARD_INSET);
                        }
                        if modern {
                            draw_modern_site_row(gl, r, batch, st, pal, d, (cx, cw), ids, &src, y, !wide);
                            continue;
                        }
                        // Classic source row (square tile, language chips, address, flat buttons).
                        let pill_col = if src.is_local { pal.green } else { pal.accent };
                        let tile = 38.0 * d;
                        let av = Rect::new(cx + 14.0 * d, y + (rh - tile) * 0.5, tile, tile);
                        draw_letter_tile(gl, r, batch, pal, d, av, 0.0, pill_col, &src.name);

                        let buttons = st.site_buttons(ids, y, cx, cw);
                        let right = buttons.iter().map(|(b, _)| b.x).fold(cx + cw - 10.0 * d, f32::min);
                        let text_w = right - (cx + 70.0 * d) - 6.0 * d;
                        let is_cf = st.source_is_cloudflare(&src);
                        let cf_lbl = st.tr("Cloudflare");
                        let cf_pill_w = if is_cf {
                            (r.measure(cf_lbl, pal.px(Role::Badge, d), 96.0 * d, pal.weight(Role::Badge)) + 10.0 * d).max(56.0 * d)
                        } else {
                            0.0
                        };
                        let name_max = if is_cf { (text_w - cf_pill_w - 6.0 * d).max(40.0 * d) } else { text_w };
                        r.text(gl, batch, &src.name, cx + 70.0 * d, y + 28.0 * d, pal.px(Role::RowTitle, d), name_max, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                        if is_cf {
                            let nw = r.measure(&src.name, pal.px(Role::RowTitle, d), name_max, pal.weight(Role::RowTitle));
                            let ox = cx + 70.0 * d + nw + 6.0 * d;
                            batch.rect(Rect::new(ox, y + 14.0 * d, cf_pill_w, 18.0 * d), Rgba::hex(pal.warn_text).with_alpha(0.16), pill(pal, 18.0 * d));
                            r.text(gl, batch, cf_lbl, ox + 5.0 * d, y + 27.5 * d, pal.px(Role::Badge, d), cf_pill_w - 8.0 * d, Rgba::hex(pal.warn_text), pal.weight(Role::Badge));
                        }
                        let mut mx = cx + 70.0 * d;
                        let chips = st.site_chips(ids, y, cx, cw);
                        let folded = chips.iter().any(|(_, _, id)| id.is_none());
                        for (c, lang, id) in chips {
                            let on = ids.len() > 1 && id == Some(main_id);
                            draw_pill_badge(
                                gl, r, batch, c, 0.0,
                                Some(Rgba::hex(pal.accent).with_alpha(if on { 0.32 } else { 0.14 })),
                                None, &lang, c.y + 14.5 * d, pal.px(Role::Badge, d), c.w,
                                Rgba::hex(pal.accent), pal.weight(Role::Badge),
                            );
                            mx = c.x + c.w + 8.0 * d;
                        }
                        let meta = if !src.base_url.is_empty() {
                            src.base_url.trim_start_matches("https://").trim_start_matches("http://").to_string()
                        } else if src.is_local {
                            says(st, st.tr("Read comic files from a folder"))
                        } else {
                            src.pkg_name.clone()
                        };
                        if !folded && right - mx > 40.0 * d {
                            r.text(gl, batch, &meta, mx, y + 52.0 * d, pal.px(Role::Meta, d), right - mx - 6.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
                        }
                        for (b, kind) in buttons {
                            let (bx, by) = rect_center(b);
                            match kind {
                                SourceButton::Latest => {
                                    crate::parts::draw_nested_button(gl, r, batch, pal, d, b, st.tr("Latest"), ButtonKind::Tinted, false);
                                }
                                SourceButton::Settings => draw_cog(batch, bx, by, d, Rgba::hex(pal.sub)),
                                SourceButton::Pin => {
                                    let col = if st.site_pinned(ids) { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub).with_alpha(0.6) };
                                    draw_pin(batch, bx, by, d, col);
                                }
                            }
                        }
                    }
                }
            }
            if only_local {
                if let Some(p) = st.browse_empty_page() {
                    crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
                }
            }
        }
        BrowseSubTab::Extensions => {
            if let Some(p) = st.extensions_empty_page() {
                st.max_scroll = 0.0;
                crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
            } else {
                draw_extensions_body(gl, r, batch, st, content_top, sub_view_h);
            }
        }
        BrowseSubTab::Migrate => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_more_tab(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    cx: f32,
    cw: f32,
    hb: f32,
    view_h: f32,
) {
    let d = st.density;
    if !st.more_measured() {
        for info in st.more_infos().iter() {
            crate::parts::measure_desc(r, st, pal, &info.desc, st.more_desc_width_in(info.row, info.fx, info.fw));
        }
    }
    let more = st.more_infos();
    let total_h = more.iter().map(|i| i.y + i.h).fold(0.0, f32::max) + if pal.round { st.scroll_bottom_gap() } else { 60.0 * d };
    st.max_scroll = (total_h - view_h).max(0.0);

    let page_top = hb - st.scroll_y;
    let modern = pal.round;
    let top = st.more_top();
    if st.new_look_note_shown() {
        let note = st.new_look_note_rect();
        batch.rect(note, Rgba::hex(pal.info_bg), if modern { pal.r_card * d } else { 0.0 });
        if !modern || pal.square {
            batch.rect(Rect::new(note.x, note.y, 3.0 * d, note.h), Rgba::hex(pal.accent), 0.0);
        }
        let tw = note.w - 80.0 * d;
        r.text(gl, batch, st.tr("New: a modern look."), note.x + 16.0 * d, note.y + 25.0 * d, pal.px(Role::RowTitle, d), tw, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        r.text(gl, batch, st.tr("Try it in Settings, Appearance."), note.x + 16.0 * d, note.y + 45.0 * d, pal.px(Role::RowDesc, d), tw, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        let close = st.new_look_note_close_rect();
        let (x, y) = rect_center(close);
        draw_close_icon(batch, x, y, d, Rgba::hex(pal.sub));
    }

    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let bot = st.content_bottom();
    let wide = st.more_columns().0 > 1;
    if modern && !wide {
        let mut end = top;
        let rows = more.iter().flat_map(|i| {
            let (ry, rh) = (i.y, i.h);
            let gap = ry > end + 0.5;
            end = ry + rh;
            [gap.then_some((0.0, 0.0, false)), Some((page_top + ry, rh, true))]
        });
        crate::parts::draw_card_runs_at(batch, pal, d, cx, cw, (cull, bot), rows.flatten(), PAGE_INSET);
    } else if modern {
        let mut run: Option<(f32, f32, f32, f32)> = None;
        let flush = |batch: &mut Batch, run: Option<(f32, f32, f32, f32)>| {
            if let Some((fx, fw, a, b)) = run {
                if page_top + b >= cull && page_top + a <= bot {
                    crate::parts::draw_card(batch, pal, d, Rect::new(fx + PAGE_INSET * d, page_top + a, fw - 2.0 * PAGE_INSET * d, b - a));
                }
            }
        };
        for i in more.iter() {
            run = match run {
                Some((fx, fw, a, b)) if fx == i.fx && (i.y - b).abs() < 0.5 => Some((fx, fw, a, i.y + i.h)),
                other => {
                    flush(batch, other);
                    Some((i.fx, i.fw, i.y, i.y + i.h))
                }
            };
        }
        flush(batch, run);
    }
    let (mut prev_end, mut prev_fx) = (top, 0.0_f32);
    for info in more.iter() {
        let (ry, rh, row) = (info.y, info.h, info.row);
        let new_group = if wide { (ry - prev_end).abs() > 0.5 || info.fx != prev_fx } else { ry > prev_end + 0.5 };
        let (cx, cw) = (info.fx, info.fw);
        let group_gap_y = prev_end;
        prev_end = ry + rh;
        prev_fx = info.fx;
        let y = page_top + ry;
        if y + rh < cull || y > bot {
            continue;
        }
        if new_group && !modern && !wide {
            batch.rect(Rect::new(cx, page_top + group_gap_y + 5.0 * d, cw, d), Rgba::hex(pal.div), 0.0);
        }
        if modern && !new_group && ry > top + 0.5 {
            let card = Rect::new(cx + PAGE_INSET * d, y, cw - 2.0 * PAGE_INSET * d, rh);
            crate::parts::draw_card_divider_from(batch, pal, d, card, y, st.more_row_grid(info).text_x);
        }
        let toggle = match row {
            MoreRow::DownloadedOnly => Some(st.settings.downloaded_only),
            MoreRow::Incognito => Some(st.settings.incognito_mode),
            _ => None,
        };
        let line = match row {
            MoreRow::DownloadedOnly => LineIcon::PhoneDown,
            MoreRow::Incognito => LineIcon::EyeOff,
            MoreRow::PrivateLibrary => LineIcon::Lock,
            MoreRow::Categories => LineIcon::Tag,
            MoreRow::SwitchSources => LineIcon::Globe,
            MoreRow::Downloads => LineIcon::Down,
            MoreRow::Addons => LineIcon::Puzzle,
            MoreRow::Translations => LineIcon::Translate,
            MoreRow::Statistics => LineIcon::Data,
            MoreRow::Settings => LineIcon::Gear,
            MoreRow::About => LineIcon::Info,
        };
        let g = st.more_row_grid(info);
        let g = gp::RowGrid { lead: g.lead.map(|l| shifted(l, page_top)), end: g.end.map(|e| shifted(e, page_top)), ..g };
        crate::parts::draw_grid_ends(batch, pal, d, &g, Some(line), 22.0, None, toggle);
        crate::parts::draw_row_text(gl, r, batch, pal, d, g.text_x, y, g.text_w, info.title, &info.desc, info.lines, info.split);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_library_filter_banner(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    x0: f32,
    w: f32,
    y: f32,
    shown: usize,
    total: usize,
) {
    let pal = palette(st);
    let d = st.density;
    let bh = 32.0 * d;
    if pal.round {
        batch.rect(Rect::new(x0 + 10.0 * d, y + 2.0 * d, w - 20.0 * d, bh - 4.0 * d), Rgba::hex(pal.info_bg), (bh - 4.0 * d) * 0.5);
    } else {
        batch.rect(Rect::new(x0, y, w, bh), Rgba::hex(pal.info_bg), 0.0);
        batch.rect(Rect::new(x0, y + bh - d, w, d), Rgba::hex(pal.accent).with_alpha(0.55), 0.0);
    }
    let mode = if st.settings.downloaded_only { st.tr("Downloaded only") } else { st.tr("Filters active") };
    let msg = interpolate(st.tr("{mode} · Showing {shown} of {total}"), &[("mode", mode), ("shown", &shown.to_string()), ("total", &total.to_string())]);
    r.text(gl, batch, &msg, x0 + 12.0 * d, y + 21.0 * d, pal.px(Role::Chip, d), w - 104.0 * d, Rgba::hex(pal.text), pal.weight(Role::Chip));
    let bw = 78.0 * d;
    let bx = x0 + w - bw - 10.0 * d;
    let (btn_fill, btn_ink) = if pal.round && !pal.square {
        (Rgba::hex(pal.main), Rgba::hex(pal.on_main))
    } else {
        (Rgba::hex(pal.accent).with_alpha(0.22), Rgba::hex(pal.accent))
    };
    draw_pill_badge(
        gl, r, batch, Rect::new(bx, y + 5.0 * d, bw, 22.0 * d), pill(pal, 22.0 * d),
        Some(btn_fill), None, st.tr("Show all"), y + 20.0 * d,
        pal.px(Role::Chip, d), bw, btn_ink, pal.weight(Role::Chip),
    );
}

// --- Library Grid & List Renderers ---

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_manga_grid(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    items: &[MangaItem],
    grid_top: f32,
    view_h: f32,
    show_in_lib_badge: bool,
    comfortable: bool,
) {
    let pal = palette(st);
    let d = st.density;
    let cols = st.grid_cols();
    let g = st.grid_metrics(comfortable);
    let cell_h = g.cover_h + g.below;
    let rows = items.len().div_ceil(cols);
    let browse = st.screen == Screen::SourceBrowse;
    let footer = browse && (st.browse_has_next || st.browse_loading || st.browse_error.is_some());
    let content_h = if rows == 0 { 0.0 } else { g.pad_top + rows as f32 * (cell_h + g.gap_y) - g.gap_y };
    let extra_bot = if footer { 70.0 * d } else { st.scroll_bottom_gap() };
    st.max_scroll = (content_h + extra_bot - view_h).max(0.0);

    let clip_bot = if matches!(st.screen, Screen::Main(_)) { st.content_bottom() } else { st.height };
    let flow = st.library_flow();
    let cull_top = if flow || st.rows_under_header() || st.screen == Screen::SourceBrowse { 0.0 } else { grid_top };
    let phone_modern = pal.round;
    let picking = flow && st.selecting_titles();

    let cov_r = pal.r_cover * d;
    let step_y = (cell_h + g.gap_y).max(1.0);
    let first_row = ((cull_top - (grid_top + g.pad_top - st.scroll_y)) / step_y).floor().max(0.0) as usize;
    let last_row = (((clip_bot - (grid_top + g.pad_top - st.scroll_y)) / step_y).ceil().max(0.0) as usize + 1).min(rows);
    let first_i = (first_row * cols).min(items.len());
    let last_i = (last_row * cols).min(items.len());
    let mut visible: Vec<(usize, Rect)> = Vec::with_capacity(last_i.saturating_sub(first_i));
    for i in first_i..last_i {
        let rect = st.grid_card_rect(i, grid_top, comfortable);
        if rect.y + cell_h < cull_top || rect.y > clip_bot {
            continue;
        }
        visible.push((i, rect));
    }

    // Layer 1: All visible covers together so rounded covers batch into a single GPU draw call.
    for &(i, rect) in &visible {
        let item = &items[i];
        let key = item.cover_key();
        draw_cover_or_request(r, batch, st, pal, rect, cov_r, true, item.source_id, &key, &item.thumbnail_url);
    }

    // Layer 2: All rounded shapes (in-library dim, compact cover feet, unread badge pills, selection ticks)
    // together so they batch into a single shape draw call.
    let badge_em = pal.px(Role::Badge, d);
    let badge_weight = pal.weight(Role::Badge);
    for &(i, rect) in &visible {
        let item = &items[i];
        if show_in_lib_badge && item.in_library {
            batch.rect(rect, Rgba::hex(0x000000).with_alpha(0.45), cov_r);
        }
        if phone_modern && !comfortable {
            crate::library_draw::draw_cover_overlay_foot(batch, st, pal, rect);
        }
        if phone_modern && st.settings.show_unread_badges && item.unread_count > 0 && !show_in_lib_badge {
            crate::library_draw::draw_cover_badge_bg(r, batch, st, pal, rect, item.unread_count);
        } else if st.settings.show_unread_badges && item.unread_count > 0 && !show_in_lib_badge {
            let mut buf = [0u8; 4];
            let badge = manga_core::ui::badge_str(item.unread_count, &mut buf);
            let tw = st.cached_text_w(badge, badge_em, || r.measure(badge, badge_em, 48.0 * d, badge_weight));
            let bw = (tw + 12.0 * d).max(22.0 * d);
            let inset = if pal.round { 7.0 * d } else { 0.0 };
            batch.rect(Rect::new(rect.x + inset, rect.y + inset, bw, 20.0 * d), Rgba::hex(pal.main), if pal.round { 10.0 * d } else { 0.0 });
        } else if show_in_lib_badge && item.in_library {
            let inset = if pal.round { 7.0 * d } else { 0.0 };
            batch.rect(Rect::new(rect.x + inset, rect.y + inset, 72.0 * d, 20.0 * d), Rgba::hex(pal.main), if pal.round { 10.0 * d } else { 0.0 });
        }
        if picking {
            crate::library_draw::draw_cover_tick(batch, st, pal, rect, st.title_selected(item.id));
        }
    }

    // Layer 3: All flat fade strips, titles, and badge labels together in one fast draw call.
    let title_role = if st.desktop { Role::CoverTitleWide } else { Role::CoverTitle };
    let title_em = pal.px(title_role, d);
    let title_weight = pal.weight(title_role);
    for &(i, rect) in &visible {
        let item = &items[i];
        if phone_modern && !comfortable {
            crate::library_draw::draw_cover_overlay_fade_and_text(gl, r, batch, st, pal, rect, &item.title);
        } else if phone_modern {
            crate::library_draw::draw_cover_name(gl, r, batch, st, pal, rect, &item.title);
        } else if comfortable {
            let (first, line) = if st.desktop { (21.0, 17.0) } else { (14.0, 14.5) };
            let tx = rect.x + if st.desktop { 0.0 } else { 2.0 * d };
            let tw_max = rect.w - if st.desktop { 0.0 } else { 4.0 * d };
            let base_y = rect.y + rect.h + first * d;
            let lines = st.cover_name_lines(&item.title, tw_max, || crate::parts::wrap_two(r, &item.title, title_em, tw_max, title_weight));
            if lines.n >= 2 && (lines.split as usize) < item.title.len() {
                let (a, b) = item.title.split_at(lines.split as usize);
                r.text(gl, batch, a.trim_end(), tx, base_y, title_em, tw_max, Rgba::hex(pal.text), title_weight);
                r.text(gl, batch, b, tx, base_y + line * d, title_em, tw_max, Rgba::hex(pal.text), title_weight);
            } else {
                r.text(gl, batch, &item.title, tx, base_y, title_em, tw_max, Rgba::hex(pal.text), title_weight);
            }
        } else {
            let scrim_h = 48.0 * d;
            batch.rect(Rect::new(rect.x, rect.y + rect.h - scrim_h, rect.w, scrim_h), Rgba::hex(0x000000).with_alpha(0.78), 0.0);
            let tx = rect.x + 6.0 * d;
            let tw_max = rect.w - 12.0 * d;
            let base_y = rect.y + rect.h - 28.0 * d;
            let lines = st.cover_name_lines(&item.title, tw_max, || crate::parts::wrap_two(r, &item.title, title_em, tw_max, title_weight));
            if lines.n >= 2 && (lines.split as usize) < item.title.len() {
                let (a, b) = item.title.split_at(lines.split as usize);
                r.text(gl, batch, a.trim_end(), tx, base_y, title_em, tw_max, Rgba::hex(pal.text), title_weight);
                r.text(gl, batch, b, tx, base_y + 15.0 * d, title_em, tw_max, Rgba::hex(pal.text), title_weight);
            } else {
                r.text(gl, batch, &item.title, tx, base_y, title_em, tw_max, Rgba::hex(pal.text), title_weight);
            }
        }

        if phone_modern && st.settings.show_unread_badges && item.unread_count > 0 && !show_in_lib_badge {
            crate::library_draw::draw_cover_badge_text(gl, r, batch, st, pal, rect, item.unread_count);
        } else if st.settings.show_unread_badges && item.unread_count > 0 && !show_in_lib_badge {
            let mut buf = [0u8; 4];
            let badge = manga_core::ui::badge_str(item.unread_count, &mut buf);
            let tw = st.cached_text_w(badge, badge_em, || r.measure(badge, badge_em, 48.0 * d, badge_weight));
            let bw = (tw + 12.0 * d).max(22.0 * d);
            let inset = if pal.round { 7.0 * d } else { 0.0 };
            r.text(gl, batch, badge, rect.x + inset + 6.0 * d, rect.y + inset + 14.0 * d, badge_em, bw, Rgba::hex(pal.on_main), badge_weight);
        } else if show_in_lib_badge && item.in_library {
            let inset = if pal.round { 7.0 * d } else { 0.0 };
            r.text(gl, batch, st.tr("In library"), rect.x + inset + 5.0 * d, rect.y + inset + 14.0 * d, badge_em, 64.0 * d, Rgba::hex(pal.on_main), badge_weight);
        }
    }

    if browse && !items.is_empty() {
        let fy = st.browse_footer_y(grid_top) - st.scroll_y;
        let cx = st.content_left() + st.content_width() * 0.5;
        let footer_visible = fy <= st.height + 40.0 * d && fy + 70.0 * d >= 0.0;
        if st.browse_loading && footer_visible {
            let ph = st.spin_phase();
            draw_spinner(batch, pal, &mut st.indicator_drawn, ph, cx, fy + 28.0 * d, crate::loading::REGULAR_DP * d);
        } else if st.browse_error.is_some() && footer_visible {
            let retry = if st.big_on() {
                st.tr("Press A to retry")
            } else if st.desktop {
                st.tr("Click to retry")
            } else {
                st.tr("Tap to retry")
            };
            let lbl = format!("{}{SEP}{retry}", st.tr("Couldn't load more"));
            draw_centered_text(gl, r, batch, &lbl, st.content_left(), st.content_width(), fy + 33.0 * d, pal.px(Role::Button, d), st.width, Rgba::hex(pal.accent), pal.weight(Role::Button));
        }
    }
}

fn draw_manga_list(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    items: &[MangaItem],
    top: f32,
    view_h: f32,
) {
    let pal = palette(st);
    let d = st.density;
    let cx = st.content_left();
    let cw = st.content_width();
    let row_h = 68.0 * d;
    st.max_scroll = (items.len() as f32 * row_h + if pal.round { st.scroll_bottom_gap() } else { 0.0 } - view_h).max(0.0);
    let modern = pal.round;
    let cull = if st.rows_under_header() { 0.0 } else { top };
    let bot = st.content_bottom();
    let list_y0 = top - st.scroll_y;
    if modern && !items.is_empty() {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, cx, cw, list_y0, items.len(), row_h, CARD_INSET, (cull, bot));
    }
    let first = ((cull - list_y0) / row_h.max(1.0)).floor().max(0.0) as usize;
    let last = (((bot - list_y0) / row_h.max(1.0)).ceil().max(0.0) as usize + 1).min(items.len());
    for i in first.min(last)..last {
        let item = &items[i];
        let y = list_y0 + i as f32 * row_h;
        if y + row_h < cull || y > bot {
            continue;
        }
        crate::parts::draw_list_row_chrome(batch, pal, d, cx, cw, y, row_h, i > 0, 56.0, CARD_INSET);
        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
        let thumb = Rect::new(cx + 14.0 * d + sh, y + 8.0 * d, 36.0 * d, 52.0 * d);
        let key = item.cover_key();
        draw_cover_thumb_or_request(r, batch, st, pal, thumb, thumb_r(pal, d, thumb.w), item.source_id, &key, &item.thumbnail_url);
        let mut bbuf = [0u8; 4];
        let badge_rect = if st.settings.show_unread_badges && item.unread_count > 0 {
            let badge = manga_core::ui::badge_str(item.unread_count, &mut bbuf);
            let bw = (r.measure(badge, pal.px(Role::Badge, d), 48.0 * d, pal.weight(Role::Badge)) + 14.0 * d).max(26.0 * d);
            let br = Rect::new(cx + cw - bw - 14.0 * d - sh, y + 22.0 * d, bw, 22.0 * d);
            draw_pill_badge(
                gl, r, batch, br, pill(pal, 22.0 * d), Some(Rgba::hex(pal.main)), None,
                badge, y + 37.0 * d, pal.px(Role::Badge, d), bw, Rgba::hex(pal.on_main), pal.weight(Role::Badge),
            );
            Some(br)
        } else {
            None
        };
        let text_x = cx + 62.0 * d + sh;
        let text_w = match badge_rect {
            Some(br) => (br.x - 10.0 * d - text_x).max(40.0 * d),
            None => (cx + cw - 14.0 * d - sh - text_x).max(40.0 * d),
        };
        r.text(gl, batch, &item.title, text_x, y + 29.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let sub = format!("{}{SEP}{} ch", st.source_display_name(item.source_id), item.total_chapters);
        r.text(gl, batch, &sub, text_x, y + 50.0 * d, pal.px(Role::RowDesc, d), text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }
}
