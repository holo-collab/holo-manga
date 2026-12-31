//! Source browsing, filters, grouped global/migrate search, extensions list, repositories,
//! and languages selector.

use manga_core::i18n::interpolate;
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind, SEP};
use manga_core::ui::{
    AppState, BrowseFeed, ErrButton, ExtRow, FilterRow, SearchRow, SourceFilter, EXT_CHIPS,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::glass::{self, LineIcon};
use crate::palette::{palette, Palette, Role};
use crate::parts::draw_section_label;

use super::chrome::draw_media_switch_in;
use super::tabs::draw_manga_grid;
use super::widgets::{
    draw_bottom_action_bar, draw_centered_text, draw_chevron_v, draw_cover_or_request,
    draw_letter_tile, draw_wait_label, draw_wait_mark, draw_wrapped_text, pill, rect_center, says,
    thumb_r, wrap_lines, CARD_INSET, INSET_SHIFT, PAGE_INSET,
};
use super::{bar_glass, bg};

pub(super) fn draw_source_browse(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let bar_h = st.browse_bar_h();

    let grid_top = hb + bar_h;
    let view_h = (st.page_bottom() - grid_top).max(1.0);

    if let Some(p) = st.local_empty_page() {
        st.max_scroll = 0.0;
        crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
        return;
    }

    if let Some(err) = st.browse_error.clone().filter(|_| st.browse_items.is_empty()) {
        let (head, why) = st.browse_error_words().unwrap_or_default();
        if let Some(e) = st.browse_error_layout() {
            crate::library_draw::draw_empty_parts(gl, r, batch, st, pal, &e, LineIcon::Alert, &head, &why, [None, None]);
            for (b, k) in st.browse_error_buttons() {
                match k {
                    ErrButton::TryAgain => crate::parts::draw_button_loading(gl, r, batch, pal, st, b, st.tr("Try again"), ButtonKind::Quiet, false, st.browse_loading),
                    ErrButton::SwitchSource => crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("Switch source"), ButtonKind::Quiet, false),
                    ErrButton::AllSources => crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("All sources"), ButtonKind::Quiet, false),
                    ErrButton::More => {
                        crate::parts::draw_button(gl, r, batch, pal, d, b, "", ButtonKind::Quiet, false);
                        let (bx, by) = rect_center(b);
                        glass::draw_dots(batch, bx, by, 20.0 * d, Rgba::hex(pal.text));
                    }
                }
            }
            if st.browse_error_details_open {
                if let Some(b) = st.browse_error_details_rect() {
                    draw_wrapped_text(gl, r, batch, &err, b.x, b.y + 14.0 * d, pal.px(Role::RowDesc, d), 17.0 * d, b.w, 8, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                }
            }
        }
    }
    if st.browse_loading && st.browse_items.is_empty() {
        let ph = st.spin_phase();
        let msg = match st.kind() {
            1 => st.tr("Loading anime..."),
            2 => st.tr("Loading novels..."),
            _ => st.tr("Loading manga..."),
        };
        let (cx, room) = (st.content_left() + st.content_width() * 0.5, st.content_width() - 32.0 * d);
        draw_wait_label(gl, r, batch, pal, &mut st.indicator_drawn, ph, d, cx, grid_top + view_h * 0.4, msg, room);
    } else if let Some(p) = st.source_empty_page() {
        st.max_scroll = 0.0;
        crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
    } else {
        let items = std::mem::take(&mut st.browse_items);
        let comfortable = st.browse_comfortable();
        draw_manga_grid(gl, r, batch, st, &items, grid_top, view_h, true, comfortable);
        st.browse_items = items;
        st.maybe_load_more_browse(view_h);
    }
}

pub(super) fn draw_source_browse_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    if st.local_empty_page().is_some() {
        return;
    }
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let bar_h = st.browse_bar_h();
    let (popular, latest, filters) = st.browse_bar_parts();
    let supported = latest.w > 0.0;
    let active = if st.browse_feed_selected(BrowseFeed::Popular) {
        Some(0)
    } else if supported && st.browse_feed_selected(BrowseFeed::Latest) {
        Some(1)
    } else {
        None
    };
    if pal.round {
        if let Some(band) = st.browse_bar_backing() {
            batch.rect(band, Rgba::hex(bg(st)), 0.0);
        }
        let track_w = (filters.x + filters.w - popular.x).max(1.0);
        let n = if supported { 3 } else { 2 };
        let seg = gp::segmented(popular.x, popular.y, track_w, n, d);
        let labels: &[&str] = if supported { &[st.tr("Popular"), st.tr("Latest"), ""] } else { &[st.tr("Popular"), ""] };
        let (drag_place, drag_held) = st.seg_drag_state(manga_core::ui::SegDragKind::SourceFeed);
        let lift_rect = if supported {
            Rect::new(popular.x, popular.y, (latest.x + latest.w - popular.x).max(1.0), popular.h)
        } else {
            popular
        };
        glass::draw_segmented_sticky(
            gl, r, batch, pal, d, &seg, labels,
            drag_place.or(active.map(|a| a as f32)),
            1.0, drag_held, Some((bar_glass(st), bg(st))), lift_rect,
        );
    } else {
        batch.rect(Rect::new(st.content_left(), hb, st.content_width(), bar_h), Rgba::hex(bg(st)), 0.0);
        let opts = if supported { vec![popular, latest, filters] } else { vec![popular, filters] };
        let labels: &[&str] = if supported { &[st.tr("Popular"), st.tr("Latest"), ""] } else { &[st.tr("Popular"), ""] };
        crate::parts::draw_segmented_optional(gl, r, batch, pal, d, &opts, labels, active);
    }
    let em = pal.px(Role::TabLabel, d);
    let weight = pal.weight(Role::TabLabel);
    let tw = r.measure(st.tr("Filter"), em, f32::MAX, weight);
    let (label, dot) = st.browse_filter_label(tw, em, st.filters_changed());
    let ink = if pal.round { pal.text } else { pal.sub };
    r.text(gl, batch, st.tr("Filter"), label.x, label_baseline(filters.y, filters.h, em), em, tw + d, Rgba::hex(ink), weight);
    if let Some(dot) = dot {
        let (dx, dy) = rect_center(dot);
        batch.circle(dx, dy, dot.w * 0.5, Rgba::hex(pal.accent));
    }
    if let Some(rect) = st.source_feed_focus_rect() {
        crate::big_parts_draw::focus_frame_inside(batch, st, rect);
    }
}

/// One filter's line: its name, and its tick box or value.
#[allow(clippy::too_many_arguments)]
fn draw_filter_line(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, f: &SourceFilter, x: f32, y: f32, h: f32, open: bool) {
    let pal = palette(st);
    let d = st.density;
    let cy = y + h * 0.5;
    let base = cy + 5.0 * d;
    let w = st.width - x - 16.0 * d;
    match f {
        SourceFilter::Header { name } => {
            r.text(gl, batch, name, x, base, pal.px(Role::SectionLabel, d), w, Rgba::hex(if pal.round && !pal.square { pal.sub } else { pal.accent }), pal.weight(Role::SectionLabel));
        }
        SourceFilter::Separator { .. } => {
            batch.rect(Rect::new(x, cy, w, d), Rgba::hex(pal.div), 0.0);
        }
        SourceFilter::Checkbox { name, state } => {
            crate::parts::draw_tri_tick(batch, pal, x, cy, d, *state as i32);
            r.text(gl, batch, name, x + 32.0 * d, base, pal.px(Role::RowTitle, d), w - 32.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        }
        SourceFilter::Tristate { name, state } => {
            crate::parts::draw_tri_tick(batch, pal, x, cy, d, *state);
            r.text(gl, batch, name, x + 32.0 * d, base, pal.px(Role::RowTitle, d), w - 32.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        }
        SourceFilter::Text { name, state } => {
            r.text(gl, batch, name, x, base, pal.px(Role::RowTitle, d), w * 0.45, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            let (v, col) = if state.is_empty() {
                (match (st.big_on(), st.desktop) { (true, _) => st.tr("Press A to type"), (false, true) => st.tr("Click to type"), _ => st.tr("Tap to type") }, glass::field_hint_ink(pal))
            } else {
                (state.as_str(), pal.accent)
            };
            let vw = r.measure(v, pal.px(Role::RowValue, d), w * 0.5, pal.weight(Role::RowValue));
            r.text(gl, batch, v, x + w - vw, base, pal.px(Role::RowValue, d), w * 0.5, Rgba::hex(col), pal.weight(Role::RowValue));
        }
        SourceFilter::Select { name, values, state } => {
            r.text(gl, batch, name, x, base, pal.px(Role::RowTitle, d), w * 0.45, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            let v = values.get(*state).map(String::as_str).unwrap_or("");
            let vw = r.measure(v, pal.px(Role::RowValue, d), w * 0.5 - 22.0 * d, pal.weight(Role::RowValue));
            r.text(gl, batch, v, x + w - 22.0 * d - vw, base, pal.px(Role::RowValue, d), w * 0.5 - 22.0 * d, Rgba::hex(pal.accent), pal.weight(Role::RowValue));
            draw_chevron_v(batch, x + w - 8.0 * d, cy, 5.5 * d, 2.75 * d, 2.0 * d, open, Rgba::hex(pal.sub));
        }
        SourceFilter::Sort { name, .. } => {
            r.text(gl, batch, name, x, base, pal.px(Role::SectionLabel, d), w, Rgba::hex(if pal.round && !pal.square { pal.sub } else { pal.accent }), pal.weight(Role::SectionLabel));
        }
        SourceFilter::Group { name, filters } => {
            r.text(gl, batch, name, x, base, pal.px(Role::RowTitle, d), w * 0.6, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            let on = filters
                .iter()
                .filter(|c| matches!(c, SourceFilter::Checkbox { state: true, .. } | SourceFilter::Tristate { state: 1 | 2, .. }))
                .count();
            if on > 0 {
                let t = format!("{on} on");
                let tw = r.measure(&t, pal.px(Role::Button, d), 80.0 * d, pal.weight(Role::Button));
                r.text(gl, batch, &t, x + w - 26.0 * d - tw, base, pal.px(Role::Button, d), 80.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Button));
            }
            draw_chevron_v(batch, x + w - 8.0 * d, cy, 5.5 * d, 2.75 * d, 2.0 * d, open, Rgba::hex(pal.sub));
        }
    }
}

pub(super) fn draw_source_filters(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let bar_top = st.filters_bar_top();
    let view_h = (bar_top - hb).max(1.0);
    let filters = st.browse_filters.clone();
    let rows = st.filter_rows();
    let bottom = rows.last().map_or(0.0, |(ry, rh, _)| ry + rh);
    st.max_scroll = (bottom + 16.0 * d - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let top = hb - st.scroll_y;
    let list_from = batch.len();
    for (ry, rh, row) in rows {
        let y = top + ry;
        if y + rh < cull || y > bar_top {
            continue;
        }
        match row {
            FilterRow::Item(i) | FilterRow::Group(i) => {
                if let Some(f) = filters.get(i) {
                    draw_filter_line(gl, r, batch, st, f, 16.0 * d, y, rh, st.filters_open.contains(&i));
                }
            }
            FilterRow::Child(i, j) => {
                if let Some(SourceFilter::Group { filters: kids, .. }) = filters.get(i) {
                    if let Some(f) = kids.get(j) {
                        draw_filter_line(gl, r, batch, st, f, 36.0 * d, y, rh, false);
                    }
                }
            }
            FilterRow::Choice(i, k) => {
                let cy = y + rh * 0.5;
                let x = 36.0 * d;
                match filters.get(i) {
                    Some(SourceFilter::Select { values, state, .. }) => {
                        let on = *state == k;
                        if on {
                            batch.rect(Rect::new(x, cy - 8.0 * d, 16.0 * d, 16.0 * d), Rgba::hex(pal.accent), 8.0 * d);
                            batch.rect(Rect::new(x + 4.5 * d, cy - 3.5 * d, 7.0 * d, 7.0 * d), Rgba::hex(pal.on_main), 3.5 * d);
                        } else {
                            let r = if pal.round && !pal.square { 8.0 * d } else { 0.0 };
                            batch.outline(Rect::new(x, cy - 8.0 * d, 16.0 * d, 16.0 * d), Rgba::hex(pal.sub), r, 1.8 * d);
                        }
                        let v = values.get(k).map(String::as_str).unwrap_or("");
                        let col = if on { pal.accent } else { pal.text };
                        r.text(gl, batch, v, x + 28.0 * d, cy + 5.0 * d, pal.px(Role::RowTitle, d), st.width - x - 44.0 * d, Rgba::hex(col), pal.weight(Role::RowTitle));
                    }
                    Some(SourceFilter::Sort { values, index, ascending, .. }) => {
                        let on = *index == Some(k);
                        if on {
                            let s = if *ascending { -1.0 } else { 1.0 };
                            let ax = x + 8.0 * d;
                            batch.stroke(ax, cy - 7.0 * d * s, ax, cy + 7.0 * d * s, 2.2 * d, Rgba::hex(pal.accent));
                            batch.stroke(ax - 5.0 * d, cy + 2.0 * d * s, ax, cy + 7.0 * d * s, 2.2 * d, Rgba::hex(pal.accent));
                            batch.stroke(ax + 5.0 * d, cy + 2.0 * d * s, ax, cy + 7.0 * d * s, 2.2 * d, Rgba::hex(pal.accent));
                        }
                        let v = values.get(k).map(String::as_str).unwrap_or("");
                        let col = if on { pal.accent } else { pal.text };
                        r.text(gl, batch, v, x + 28.0 * d, cy + 5.0 * d, pal.px(Role::RowTitle, d), st.width - x - 44.0 * d, Rgba::hex(col), pal.weight(Role::RowTitle));
                    }
                    _ => {}
                }
            }
        }
    }
    if filters.is_empty() {
        if st.filters_loading {
            let ph = st.spin_phase();
            let loading = st.tr("Loading filters...");
            draw_wait_label(gl, r, batch, pal, &mut st.indicator_drawn, ph, d, st.width * 0.5, hb + view_h * 0.4, loading, st.width - 32.0 * d);
        } else {
            draw_centered_text(gl, r, batch, st.tr("This source has no filters"), 0.0, st.width, hb + view_h * 0.4, pal.px(Role::Body, d), st.width, Rgba::hex(pal.sub), pal.weight(Role::Body));
        }
    }
    batch.clip_y(list_from, cull, bar_top);
    draw_bottom_action_bar(
        gl, r, batch, st, pal, 0.0, st.width, bar_top, st.height, true,
        (st.tr("Filter"), ButtonKind::Primary),
        Some((st.tr("Reset"), ButtonKind::Tinted)),
    );
}

pub(super) fn draw_grouped_search(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, is_migrate: bool) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.page_bottom() - hb).max(1.0);
    let group_idxs = st.shown_search_group_indices(is_migrate);
    let query = if is_migrate { st.migrate_query.clone() } else { st.global_query.clone() };
    let layout = st.search_page_layout(is_migrate);
    let bottom = layout.last().map_or(0.0, |(ry, rh, _)| ry + rh);
    st.max_scroll = (bottom + st.scroll_bottom_gap() - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let top = hb - st.scroll_y;
    for (ry, rh, row) in layout {
        let y = top + ry;
        if y + rh < hb || y > st.height {
            continue;
        }
        match row {
            SearchRow::Chips if !is_migrate && st.glass_page() => {
                let labels = [st.tr("All sources").to_string(), st.tr("Pinned").to_string(), st.lang_chip_text()];
                let chosen = [!st.search_pinned_only, st.search_pinned_only, false];
                for (i, chip) in st.search_scope_chips().into_iter().enumerate() {
                    crate::parts::draw_row_chip(gl, r, batch, pal, d, chip, &labels[i], chosen[i], st.settings.frosted_glass);
                }
            }
            SearchRow::Chips => {
                let lbl = st.lang_chip_text();
                let em = pal.px(Role::Chip, d);
                let max_row_right = st.width - 16.0 * d;
                let lw = r.measure(&lbl, em, st.width * 0.5, pal.weight(Role::Chip));
                let chip_w = (lw + 2.0 * gp::CHIP_PAD_DP * d + 2.0 * d).min((max_row_right - 16.0 * d).max(60.0 * d));
                let chip = Rect::new(16.0 * d, y + 8.0 * d, chip_w, 28.0 * d);
                crate::parts::draw_row_chip(gl, r, batch, pal, d, chip, &lbl, true, false);
                let mut sx = chip.x + chip.w + 12.0 * d;
                let mut drawn_src = None;
                if is_migrate {
                    let src_lbl = st.migrate_sources_chip_label();
                    let src_x = chip.x + chip.w + gp::CHIP_GAP_DP * d;
                    let max_src_w = (max_row_right - src_x).max(60.0 * d);
                    let src_w = (r.measure(&src_lbl, em, max_src_w, pal.weight(Role::Chip)) + 2.0 * gp::CHIP_PAD_DP * d + 2.0 * d).min(max_src_w);
                    let src_chip = Rect::new(src_x, y + 8.0 * d, src_w, 28.0 * d);
                    let custom = !st.active_migrate_target_ids().is_empty();
                    crate::parts::draw_row_chip(gl, r, batch, pal, d, src_chip, &src_lbl, custom, st.settings.frosted_glass);
                    sx = src_chip.x + src_chip.w + 12.0 * d;
                    drawn_src = Some(src_chip);
                }
                st.migrate_search_chips = Some((chip, drawn_src));
                if !group_idxs.is_empty() {
                    let sum = st.search_summary(is_migrate);
                    let avail_w = (st.width - 16.0 * d - sx).max(0.0);
                    if avail_w > 48.0 * d {
                        r.text(gl, batch, &sum, sx, y + 26.5 * d, pal.px(Role::RowDesc, d), avail_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                    }
                }
            }
            SearchRow::Header(i) => {
                let Some(name) = group_idxs.get(i).and_then(|&gi| st.search_group_at(is_migrate, gi)).map(|g| g.name.clone()) else { continue };
                r.text(gl, batch, &name, 16.0 * d, y + 26.0 * d, pal.px(Role::RowTitle, d), st.width - 80.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                if !is_migrate {
                    crate::parts::draw_chevron_right(batch, st.width - 24.0 * d, y + 20.0 * d, d, Rgba::hex(pal.sub));
                }
            }
            SearchRow::Carousel(i) => {
                let Some(&gi) = group_idxs.get(i) else { continue };
                let Some((sid, count)) = st.search_group_at(is_migrate, gi).map(|g| (g.source_id, g.items.len())) else { continue };
                let off = st.search_row_offset(sid);
                let w = st.search_card_w();
                let cover_h = st.search_cover_h();
                for k in 0..count {
                    let x = st.search_card_x(k) - off;
                    if x + w < 0.0 || x > st.width {
                        continue;
                    }
                    let Some((item_sid, key, thumb, title, in_library)) = st.search_group_at(is_migrate, gi)
                        .and_then(|g| g.items.get(k))
                        .map(|it| (it.source_id, it.cover_key(), it.thumbnail_url.clone(), it.title.clone(), it.in_library))
                    else {
                        continue;
                    };
                    let cov = Rect::new(x, y + 4.0 * d, w, cover_h);
                    draw_cover_or_request(r, batch, st, pal, cov, thumb_r(pal, d, cov.w), false, item_sid, &key, &thumb);
                    if in_library {
                        let bem = pal.px(Role::Badge, d);
                        let bw = pal.weight(Role::Badge);
                        let tw = r.measure(st.tr("In library"), bem, 140.0 * d, bw);
                        let tag = Rect::new(x + 4.0 * d, y + 8.0 * d, tw + 12.0 * d, 18.0 * d);
                        batch.rect(tag, Rgba::hex(pal.main), pill(pal, tag.h));
                        r.text(gl, batch, st.tr("In library"), tag.x + 6.0 * d, tag.y + 13.0 * d, bem, tw + 2.0 * d, Rgba::hex(if pal.round { pal.on_main } else { pal.bar }), bw);
                    }
                    let title_em = pal.px(Role::CoverTitle, d);
                    let title_w = pal.weight(Role::CoverTitle);
                    let wrap_key = {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        0x5352_4348u64.hash(&mut h);
                        item_sid.hash(&mut h);
                        title.hash(&mut h);
                        w.to_bits().hash(&mut h);
                        title_em.to_bits().hash(&mut h);
                        h.finish()
                    };
                    let lines = match st.wrap_get(wrap_key) {
                        Some(cached) => cached,
                        None => st.wrap_put(wrap_key, wrap_lines(r, &title, title_em, w, 2, title_w)),
                    };
                    let ty = y + 4.0 * d + cov.h + 16.0 * d;
                    for (li, ln) in lines.iter().enumerate() {
                        r.text(gl, batch, ln, x, ty + li as f32 * 15.0 * d, title_em, w, Rgba::hex(pal.text), title_w);
                    }
                }
            }
            SearchRow::Line(i) => {
                let Some((gname, loading, gerr)) = group_idxs.get(i).and_then(|&gi| st.search_group_at(is_migrate, gi)).map(|g| (g.name.clone(), g.loading, g.error.clone())) else { continue };
                let (status, col) = if loading {
                    (st.tr("Searching...").to_string(), Rgba::hex(pal.sub))
                } else if let Some(e) = &gerr {
                    let is_challenge = manga_core::ui::SiteFailure::parse(e).is_some();
                    let col = if is_challenge { Rgba::hex(pal.accent) } else { Rgba::hex(pal.error_text) };
                    (manga_core::ui::search_failure_words(e), col)
                } else {
                    (st.tr("No results").to_string(), Rgba::hex(pal.sub))
                };
                let name_w = (st.width * 0.45).min(220.0 * d);
                r.text(gl, batch, &gname, 16.0 * d, y + 25.0 * d, pal.px(Role::SectionLabel, d), name_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
                let mut sx = 28.0 * d + name_w;
                if loading {
                    let ph = st.spin_phase();
                    sx += draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, sx, y + 20.0 * d);
                }
                r.text(gl, batch, &status, sx, y + 25.0 * d, pal.px(Role::RowDesc, d), (st.width - sx - 16.0 * d).max(20.0 * d), col, pal.weight(Role::RowDesc));
            }
        }
    }

    if group_idxs.is_empty() {
        let msg = if let Some(button) = st.migrate_add_source_button() {
            if !st.active_migrate_target_ids().is_empty() {
                crate::parts::draw_button(gl, r, batch, pal, d, button, st.tr("Choose sources"), ButtonKind::Primary, false);
                st.tr("No other selected migration sources")
            } else {
                crate::parts::draw_button(gl, r, batch, pal, d, button, st.tr("Add source"), ButtonKind::Primary, false);
                st.tr("No other sources in this language")
            }
        } else if query.trim().is_empty() {
            st.tr("Search every source")
        } else if !is_migrate && st.search_pinned_only {
            st.tr("No pinned sources yet")
        } else {
            st.tr("No installed sources to search")
        };
        draw_centered_text(gl, r, batch, msg, 0.0, st.width, hb + view_h * 0.4, pal.px(Role::Body, d), st.width, Rgba::hex(pal.sub), pal.weight(Role::Body));
    }
}

/// Repositories page: one card with a row per list and grey Edit, Refresh and Remove buttons.
pub(super) fn draw_repos_glass(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, top: f32, view_h: f32) {
    let pal = palette(st);
    let d = st.density;
    let (cx, cw) = (st.content_left(), st.content_width());
    st.max_scroll = (st.repos_content_h() - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull_top = if st.rows_under_header() { 0.0 } else { top };
    let clip_bot = (top + view_h).min(st.height - st.bot_ins);
    let list = st.repo_list_rect();
    let label_y = st.repo_label_y();
    let list_from = batch.len();
    if st.repos.is_empty() {
        crate::parts::draw_card_clipped(batch, pal, d, list, (cull_top, clip_bot));
        let suggest = st.official_repo_rect().is_some();
        let role = if suggest { Role::Button } else { Role::RowDesc };
        r.text(
            gl, batch,
            if suggest { st.tr(manga_core::ui::OFFICIAL_LIST_LABEL) } else { st.tr("No lists yet") },
            list.x + 16.0 * d, list.y + list.h * 0.5 + 5.5 * d,
            pal.px(role, d), list.w - 32.0 * d,
            Rgba::hex(if suggest { pal.accent } else { pal.sub }), pal.weight(role),
        );
    } else {
        if label_y + gp::LABEL_H_DP * d >= cull_top && label_y <= clip_bot {
            crate::parts::draw_section_label_box(gl, r, batch, pal, d, cx, label_y, cw - 2.0 * gp::LABEL_X_DP * d, st.tr("Your lists"));
        }
        crate::parts::draw_card_clipped(batch, pal, d, list, (cull_top, clip_bot));
    }
    for i in 0..st.repos.len() {
        let c = st.repo_card_rect(i);
        if c.y + c.h < cull_top || c.y > clip_bot {
            continue;
        }
        let repo = st.repos[i].clone();
        if i > 0 {
            crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, 16.0, c.y, CARD_INSET);
        }
        let tw = c.w - 32.0 * d;
        let incompatible = st.repo_is_incompatible(&repo);
        let name_em = pal.px(Role::RowTitle, d);
        r.text(gl, batch, &manga_core::ui::repo_label(&repo.url), c.x + 16.0 * d, c.y + manga_core::ui::REPO_TEXT_DROP_DP * d + (gp::TEXT_CARD_PAD_DP * d + gp::TALL_LETTER_EM * name_em), name_em, tw, Rgba::hex(if incompatible { pal.sub } else { pal.text }), pal.weight(Role::RowTitle));
        r.text(gl, batch, &repo.url, c.x + 16.0 * d, c.y + manga_core::ui::REPO_TEXT_DROP_DP * d + (gp::TEXT_CARD_BASELINE_DP + gp::TEXT_CARD_LINE_DP) * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        let count = st.repo_extension_count(&repo);
        let kind = st.repo_kind_label(&repo);
        let failure = st.repo_load_failure(&repo);
        let info = if incompatible {
            st.tr("Not available on this device").to_string()
        } else if let Some(f) = failure.clone() {
            f
        } else if count == 0 {
            st.tr("Loading extensions...").to_string()
        } else {
            let ext = interpolate(st.tr("{n} extensions"), &[("n", &count.to_string())]);
            format!("{kind}{SEP}{ext}")
        };
        let mut ix = c.x + 16.0 * d;
        if count == 0 && failure.is_none() && !incompatible {
            let ph = st.spin_phase();
            ix += draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, ix, c.y + manga_core::ui::REPO_TEXT_DROP_DP * d + (gp::TEXT_CARD_BASELINE_DP + 2.0 * gp::TEXT_CARD_LINE_DP - 5.0) * d);
        }
        r.text(gl, batch, &info, ix, c.y + manga_core::ui::REPO_TEXT_DROP_DP * d + (gp::TEXT_CARD_BASELINE_DP + 2.0 * gp::TEXT_CARD_LINE_DP) * d, pal.px(Role::Meta, d), (tw - (ix - c.x - 16.0 * d)).max(20.0 * d), Rgba::hex(pal.sub), pal.weight(Role::Meta));
        let (ed, rf, rm) = (st.repo_edit_rect(i), st.repo_refresh_rect(i), st.repo_remove_rect(i));
        let pending = st.repo_remove_pending(repo.id);
        let again = says(st, st.tr("Tap again"));
        crate::parts::draw_nested_button(gl, r, batch, pal, d, ed, st.tr("Edit"), ButtonKind::Quiet, false);
        if !incompatible {
            let busy = st.repo_url_busy(&repo.url);
            crate::parts::draw_nested_button_loading(gl, r, batch, pal, st, rf, st.tr("Refresh"), ButtonKind::Quiet, false, busy);
        }
        crate::parts::draw_nested_button(gl, r, batch, pal, d, rm, if pending { again.as_str() } else { st.tr("Remove") }, ButtonKind::Quiet, true);
        if pending {
            batch.outline(rm, Rgba::hex(pal.error_text), pill(pal, rm.h), 1.5 * d);
        }
    }
    batch.clip_y(list_from, cull_top, clip_bot);
    if st.bot_ins > 0.0 && clip_bot < st.height {
        batch.rect(Rect::new(cx, clip_bot, cw, st.height - clip_bot), Rgba::hex(bg(st)), 0.0);
    }
}

fn missing_banner_text<'a>(
    st: &'a AppState,
    missing: &[(manga_core::model::RepoExtension, usize)],
) -> (String, String, &'a str) {
    if !missing.is_empty() {
        let total: usize = missing.iter().map(|(_, c)| *c).sum();
        let n = missing.len();
        let title = if n == 1 {
            st.tr("1 site to install").to_string()
        } else {
            interpolate(st.tr("{n} sites to install"), &[("n", &n.to_string())])
        };
        let sub = interpolate(st.tr("{titles} can't open yet"), &[("titles", &st.titles_label_tr(total))]);
        return (title, sub, st.tr("Install all"));
    }
    let unmatched = st.unmatched_library_sources();
    let n = unmatched.len();
    let total: usize = unmatched.iter().map(|(_, _, c)| *c).sum();
    let title = if n == 1 {
        st.tr("1 site not in your lists").to_string()
    } else {
        interpolate(st.tr("{n} sites not in your lists"), &[("n", &n.to_string())])
    };
    let names: Vec<&str> = unmatched
        .iter()
        .map(|(_, name, _)| name.trim())
        .filter(|s| !s.is_empty())
        .take(3)
        .collect();
    let sub = if !names.is_empty() {
        names.join(", ")
    } else {
        interpolate(st.tr("{titles} can't open yet"), &[("titles", &st.titles_label_tr(total))])
    };
    (title, sub, st.tr("Add repo"))
}

struct ExtBtnWidths {
    install: f32,
    open: f32,
    update: f32,
    installing: f32,
    removing: f32,
}

impl ExtBtnWidths {
    fn measure(r: &mut Renderer, st: &AppState, pal: &Palette, d: f32) -> Self {
        let px = pal.px(Role::Button, d);
        let w = pal.weight(Role::Button);
        let cap = 180.0 * d;
        Self {
            install: r.measure(st.tr("Install"), px, cap, w),
            open: r.measure(st.tr("Open"), px, cap, w),
            update: r.measure(st.tr("Update"), px, cap, w),
            installing: r.measure(st.tr("Installing"), px, cap, w),
            removing: r.measure(st.tr("Removing"), px, cap, w),
        }
    }
}

pub(super) fn draw_extensions_body(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    top: f32,
    view_h: f32,
) {
    let pal = palette(st);
    let d = st.density;
    let cx = st.content_left();
    let cw = st.content_width();
    let y0 = top - st.scroll_y;
    let cull = if st.rows_under_header() { 0.0 } else { top };
    let bot = st.content_bottom();

    let snap = st.ext_meta_cached();
    let meta_key = st.ext_meta_cache.as_ref().map_or(0, |(k, _)| *k);
    if st.ext_sub_cache.0 != meta_key {
        st.ext_sub_cache.0 = meta_key;
        st.ext_sub_cache.1.clear();
    }
    let missing = &snap.missing;
    let updates = &snap.updates;
    let mut hdr_y = y0;
    for &(ry, rh, row) in &snap.top_rows {
        let y = y0 + ry;
        if row == ExtRow::Header {
            hdr_y = y;
            continue;
        }
        if y + rh < cull || y > bot {
            continue;
        }
        match row {
            ExtRow::KindTabs => draw_media_switch_in(gl, r, batch, st, Rect::new(cx + 16.0 * d, y, cw - 32.0 * d, rh), 1.0),
            ExtRow::RepoCard => {
                crate::parts::draw_paste_field(gl, r, batch, pal, d, Rect::new(cx + 16.0 * d, y, cw - 32.0 * d, rh), &[st.paste_field_words(true).as_str(), st.paste_field_words(false).as_str(), st.tr("Paste a list address"), st.tr("Paste address")]);
            }
            ExtRow::Chips => {
                let chip_w = (cw - 32.0 * d) / EXT_CHIPS.len() as f32;
                for (ci, chip) in EXT_CHIPS.iter().enumerate() {
                    let chip_x = cx + 16.0 * d + ci as f32 * chip_w;
                    let active = st.ext_lang_filter == *chip;
                    let c = Rect::new(chip_x + 2.0 * d, y + 2.0 * d, chip_w - 4.0 * d, 32.0 * d);
                    let flat = Rect::new(chip_x + 2.0 * d, y, chip_w - 4.0 * d, 36.0 * d);
                    let col = crate::parts::draw_choice_pill(batch, pal, d, c, flat, active, true, 2.0);
                    let lbl = st.ext_chip_label(chip);
                    let lbl_w = r.measure(&lbl, pal.px(Role::Chip, d), chip_w - 6.0 * d, pal.weight(Role::Chip));
                    r.text(gl, batch, &lbl, chip_x + (chip_w - lbl_w).max(2.0 * d) * 0.5, y + 22.5 * d, pal.px(Role::Chip, d), chip_w - 6.0 * d, col, pal.weight(Role::Chip));
                }
            }
            ExtRow::Updates | ExtRow::Missing | ExtRow::Summary if st.glass_page() => {
                let n_up = updates.len();
                let n_need = missing.len();
                let (title, sub, label) = if row == ExtRow::Summary {
                    let n = snap.installed_count;
                    if n == 0 {
                        (st.tr("None installed").to_string(), String::new(), "")
                    } else {
                        (st.tr("Up to date").to_string(), interpolate(st.tr("{n} installed"), &[("n", &n.to_string())]), "")
                    }
                } else if n_up > 0 {
                    let t = if n_up == 1 {
                        st.tr("1 update ready").to_string()
                    } else {
                        interpolate(st.tr("{n} updates ready"), &[("n", &n_up.to_string())])
                    };
                    let s2 = if n_need > 0 {
                        if n_need == 1 {
                            st.tr("1 site your library needs isn't installed").to_string()
                        } else {
                            interpolate(st.tr("{n} sites your library needs aren't installed"), &[("n", &n_need.to_string())])
                        }
                    } else {
                        updates.iter().take(3).map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ")
                    };
                    (t, s2, st.tr("Update all"))
                } else {
                    missing_banner_text(st, missing)
                };
                let card = Rect::new(cx + PAGE_INSET * d, y, cw - 2.0 * PAGE_INSET * d, rh);
                crate::parts::draw_card(batch, pal, d, card);
                let g = gp::row_grid(card, gp::RowLead::Slot, gp::RowEnd::None, d);
                let lead = g.lead.unwrap_or_default();
                let tile = Rect::new(lead.x, y + (rh - 44.0 * d) * 0.5, 44.0 * d, 44.0 * d);
                batch.rect(tile, Rgba::hex(pal.accent).with_alpha(0.18), gp::INNER_R_DP * d);
                let (ix, iy) = rect_center(tile);
                glass::draw_line_icon_cached(gl, r, batch, LineIcon::Puzzle, ix, iy, 22.0 * d, Rgba::hex(pal.accent));
                let b = st.ext_banner_button(y);
                let tx = g.text_x;
                let tw = if label.is_empty() { g.text_w } else { b.x - tx - 8.0 * d };
                let tem = pal.px(Role::RowTitle, d);
                let t_weight = pal.weight(Role::RowTitle);
                let t_lines = wrap_lines(r, &title, tem, tw, 2, t_weight);
                if t_lines.len() <= 1 {
                    let (title_b, sub_b) = gp::row_baselines_for_em_dp(gp::SUMMARY_H_DP, 1, pal.px(Role::RowTitle, 1.0), pal.px(Role::Meta, 1.0));
                    let title_y = if sub.is_empty() { label_baseline(y, rh, tem) } else { y + title_b * d };
                    r.text(gl, batch, &title, tx, title_y, tem, tw, Rgba::hex(pal.text), t_weight);
                    if !sub.is_empty() {
                        r.text(gl, batch, &sub, tx, y + sub_b * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
                    }
                } else {
                    for (j, line) in t_lines.iter().enumerate() {
                        let base = if sub.is_empty() { y + (32.0 + j as f32 * 18.0) * d } else { y + (25.0 + j as f32 * 18.0) * d };
                        r.text(gl, batch, line, tx, base, tem, tw, Rgba::hex(pal.text), t_weight);
                    }
                    if !sub.is_empty() {
                        r.text(gl, batch, &sub, tx, y + 61.0 * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
                    }
                }
                if !label.is_empty() {
                    let lbl_owned = label.to_string();
                    let busy = !st.ext_installing.is_empty() && !matches!(row, ExtRow::Summary) && lbl_owned != st.tr("Add repo");
                    crate::parts::draw_nested_button_loading(gl, r, batch, pal, st, b, &lbl_owned, ButtonKind::Tinted, false, busy);
                }
            }
            ExtRow::Summary => {
                let bx = cx + 14.0 * d;
                let bw = cw - 28.0 * d;
                crate::parts::draw_card(batch, pal, d, Rect::new(bx, y, bw, rh));
                let n = snap.installed_count;
                let (title, sub) = if n == 0 {
                    (st.tr("None installed").to_string(), String::new())
                } else {
                    (st.tr("Up to date").to_string(), interpolate(st.tr("{n} installed"), &[("n", &n.to_string())]))
                };
                let title_y = if sub.is_empty() { label_baseline(y, rh, pal.px(Role::RowTitle, d)) } else { y + 23.0 * d };
                r.text(gl, batch, &title, bx + 14.0 * d, title_y, pal.px(Role::RowTitle, d), bw - 28.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                if !sub.is_empty() {
                    r.text(gl, batch, &sub, bx + 14.0 * d, y + 43.0 * d, pal.px(Role::RowDesc, d), bw - 28.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                }
            }
            ExtRow::Updates => {
                let bx = cx + 14.0 * d;
                let bw = cw - 28.0 * d;
                batch.rect(Rect::new(bx, y, bw, rh), Rgba::hex(pal.accent).with_alpha(0.12), pal.r_card.min(rh / d * 0.5) * d);
                if !pal.round {
                    batch.rect(Rect::new(bx, y, 4.0 * d, rh), Rgba::hex(pal.accent), 0.0);
                }
                let n = updates.len();
                let names: Vec<&str> = updates.iter().take(3).map(|e| e.name.as_str()).collect();
                let more = if n > 3 { interpolate(st.tr(" and {n} more"), &[("n", &(n - 3).to_string())]) } else { String::new() };
                r.text(gl, batch, &interpolate(st.tr("Updates ready ({n})"), &[("n", &n.to_string())]), bx + 14.0 * d, y + 23.0 * d, pal.px(Role::RowTitle, d), bw - 132.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &format!("{}{more}", names.join(", ")), bx + 14.0 * d, y + 43.0 * d, pal.px(Role::RowDesc, d), bw - 132.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                let b = st.ext_banner_button(y);
                let busy = !st.ext_installing.is_empty();
                crate::parts::draw_nested_button_loading(gl, r, batch, pal, st, b, st.tr("Update all"), ButtonKind::Primary, false, busy);
            }
            ExtRow::Missing => {
                let bx = cx + 14.0 * d;
                let bw = cw - 28.0 * d;
                let (miss_fill, miss_ink) = if pal.round && !pal.square {
                    (Rgba::hex(pal.warn_bg), pal.warn_text)
                } else {
                    (Rgba::hex(pal.orange).with_alpha(0.14), pal.orange)
                };
                batch.rect(Rect::new(bx, y, bw, rh), miss_fill, pal.r_card.min(rh / d * 0.5) * d);
                if !pal.round {
                    batch.rect(Rect::new(bx, y, 4.0 * d, rh), Rgba::hex(pal.orange), 0.0);
                }
                let (title, sub, btn_label) = missing_banner_text(st, missing);
                r.text(gl, batch, &title, bx + 14.0 * d, y + 23.0 * d, pal.px(Role::RowTitle, d), bw - 132.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &sub, bx + 14.0 * d, y + 43.0 * d, pal.px(Role::RowDesc, d), bw - 132.0 * d, Rgba::hex(miss_ink), pal.weight(Role::RowDesc));
                let b = st.ext_banner_button(y);
                let btn_owned = btn_label.to_string();
                let busy = !st.ext_installing.is_empty() && btn_owned != st.tr("Add repo");
                crate::parts::draw_nested_button_loading(gl, r, batch, pal, st, b, &btn_owned, ButtonKind::Primary, false, busy);
            }
            ExtRow::Header => hdr_y = y,
        }
    }
    let mut y = hdr_y;

    let filtered = &snap.filtered;
    let glass = st.glass_page();
    let quiet_header = glass && st.ext_query.is_empty();
    let hdr_h = snap.top_rows.last().map_or(if quiet_header { 4.0 * d } else { 32.0 * d }, |r| r.1);
    if y + hdr_h >= cull && y <= bot {
        if !quiet_header {
            let hdr = if st.ext_query.is_empty() {
                interpolate(st.tr("Extensions ({shown} of {total})"), &[("shown", &filtered.len().to_string()), ("total", &snap.kind_count.to_string())])
            } else {
                interpolate(st.tr("Search \"{query}\" in all ({n})"), &[("query", &st.ext_query), ("n", &filtered.len().to_string())])
            };
            draw_section_label(gl, r, batch, pal, d, &hdr, cx + 16.0 * d, y + 21.0 * d, cw - 104.0 * d);
        }
        if !st.ext_query.is_empty() {
            r.text(gl, batch, st.tr("Clear"), st.width - 66.0 * d, y + 21.0 * d, pal.px(Role::Chip, d), 56.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Chip));
        }
    }
    y += hdr_h;

    let row_h = st.ext_row_dp() * d;
    let manage_y = y0 + snap.manage_y;
    let total_h = (manage_y - y0) + manga_core::ui::EXT_MANAGE_H * d + st.scroll_bottom_gap();
    st.max_scroll = (total_h - view_h).max(0.0);
    if let Some(why) = &snap.empty_reason {
        draw_wrapped_text(gl, r, batch, why, cx + 16.0 * d, y + 24.0 * d, pal.px(Role::RowDesc, d), 18.0 * d, cw - 32.0 * d, 3, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }

    let btn_w = ExtBtnWidths::measure(r, st, pal, d);
    st.ext_btn_min_w_dp = [
        ((btn_w.open / d) + 12.0).ceil(),
        ((btn_w.install / d) + 12.0).ceil(),
        ((btn_w.update / d) + 12.0).ceil(),
        ((btn_w.installing / d) + 12.0).ceil(),
        ((btn_w.removing / d) + 12.0).ceil(),
    ];
    if glass {
        draw_ext_groups(gl, r, batch, st, filtered, snap.group_counts, y, (cull, bot), &btn_w);
    }
    let cols = st.ext_columns().0;
    let first = if glass { filtered.len() } else { ((((cull - y) / row_h).floor().max(0.0) as usize) * cols).min(filtered.len()) };
    let modern = pal.round;
    if modern && !glass && !filtered.is_empty() {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, cx, cw, y, filtered.len(), row_h, CARD_INSET, (cull, bot));
    }
    let list_y = y;
    for (k, (ext, need_cnt)) in filtered[first..].iter().enumerate() {
        let row_no = first + k;
        let y = list_y + st.ext_item_y(row_no, (0, 0));
        if y > bot + row_h {
            break;
        }
        let (cx, cw) = st.ext_item_frame(row_no, (0, 0));
        draw_ext_row_body(gl, r, batch, st, pal, d, (cx, cw, y, row_h), row_no, row_no, ext, *need_cnt, false, false, &btn_w);
    }

    if manage_y < bot && manage_y + manga_core::ui::EXT_MANAGE_H * d > cull {
        let mh = manga_core::ui::EXT_MANAGE_H * d;
        let mm = if pal.round { PAGE_INSET } else { 14.0 } * d;
        let (cx, cw) = st.ext_manage_frame();
        if pal.round {
            let lab_top = manage_y - (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d;
            crate::parts::draw_section_label_box(gl, r, batch, pal, d, cx, lab_top, cw - 2.0 * gp::LABEL_X_DP * d, st.tr("Lists"));
        }
        let card = Rect::new(cx + mm, manage_y, cw - 2.0 * mm, mh);
        crate::parts::draw_card(batch, pal, d, card);
        let g = gp::row_grid(card, gp::RowLead::None, gp::RowEnd::Glyph, d);
        r.text(gl, batch, st.tr("Extension repositories"), g.text_x, manage_y + crate::parts::row_base(pal, mh / d, 1).0 * d, pal.px(Role::RowTitle, d), g.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let n = st.repos.len();
        let sub = if n == 1 { st.tr("1 list").to_string() } else { interpolate(st.tr("{n} lists"), &[("n", &n.to_string())]) };
        r.text(gl, batch, &sub, g.text_x, manage_y + crate::parts::row_base(pal, mh / d, 1).1 * d, pal.px(Role::RowDesc, d), g.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        if let Some(e) = g.end {
            crate::parts::draw_row_chevron(batch, pal, d, e);
        }
    }
}

/// One extension list row (shared by both grouped glass Extensions and flat/non-glass lists).
#[allow(clippy::too_many_arguments)]
fn draw_ext_row_body(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    d: f32,
    (cx, cw, y, row_h): (f32, f32, f32, f32),
    idx_in_card: usize,
    global_idx: usize,
    ext: &manga_core::model::RepoExtension,
    need_cnt: usize,
    grouped_glass: bool,
    tile_bg_drawn: bool,
    btn_w: &ExtBtnWidths,
) {
    let modern = grouped_glass || pal.round;
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    if grouped_glass && st.ext_columns().0 > 1 {
        crate::parts::draw_card(batch, pal, d, Rect::new(cx + CARD_INSET * d, y, cw - 2.0 * CARD_INSET * d, row_h));
    } else if modern {
        if idx_in_card > 0 {
            crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, gp::ROW_PAD_X_DP + gp::SLOT_DP + gp::SLOT_GAP_DP, y, CARD_INSET);
        }
    } else {
        let card_bg = if need_cnt > 0 { Rgba::hex(pal.warn_bg) } else { Rgba::hex(pal.card) };
        batch.rect(Rect::new(cx, y, cw, row_h - d), card_bg, 0.0);
        if need_cnt > 0 {
            batch.rect(Rect::new(cx, y, 4.0 * d, row_h - d), Rgba::hex(pal.orange), 0.0);
        }
    }
    let lcol = if !grouped_glass && need_cnt > 0 && !modern { pal.orange } else { pal.accent };
    if modern {
        let tile = Rect::new(cx + 14.0 * d + sh, y + (row_h - 44.0 * d) * 0.5, 44.0 * d, 44.0 * d);
        if tile_bg_drawn {
            let letter: String = ext.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
            draw_centered_text(gl, r, batch, &letter, tile.x, tile.w, tile.y + tile.h * 0.5 + 7.0 * d, pal.px(Role::Heading, d), tile.w, Rgba::hex(lcol), pal.weight(Role::Heading));
        } else {
            draw_letter_tile(gl, r, batch, pal, d, tile, gp::INNER_R_DP * d, lcol, &ext.name);
        }
    } else {
        let lang = ext.lang.to_ascii_uppercase();
        batch.rect(Rect::new(cx + 14.0 * d + sh, y + 18.0 * d, 42.0 * d, 26.0 * d), Rgba::hex(lcol).with_alpha(0.16), pill(pal, 26.0 * d));
        r.text(gl, batch, &lang, cx + 19.0 * d + sh, y + 36.0 * d, pal.px(Role::Badge, d), 34.0 * d, Rgba::hex(lcol), pal.weight(Role::Badge));
    }

    let installed = ext.installed_code > 0;
    let removing = st.ext_removing.contains(&ext.pkg);
    let installing = !removing && st.ext_installing.contains(&ext.pkg);
    let ext_busy = removing || installing;
    let (lbl, lbl_w) = if removing {
        (st.tr("Removing"), btn_w.removing)
    } else if installing {
        (st.tr("Installing"), btn_w.installing)
    } else if installed && !ext.has_update() {
        (st.tr("Open"), btn_w.open)
    } else if installed {
        (st.tr("Update"), btn_w.update)
    } else {
        (st.tr("Install"), btn_w.install)
    };
    let min_w_dp = ((lbl_w / d) + 12.0).ceil();
    let base_w_dp = if st.glass_page() { 68.0 } else { 80.0 };
    let extra_w_dp = (min_w_dp - base_w_dp).max(0.0);
    let more_cut = st.ext_more_cut(installed);
    let tx = cx + (if modern { 74.0 } else { 66.0 }) * d + sh;
    let sub_room = if grouped_glass {
        cw - 164.0 * d - 2.0 * sh - more_cut - extra_w_dp * d
    } else {
        cw - if modern { 180.0 } else { 168.0 } * d - 2.0 * sh - more_cut - extra_w_dp * d
    };
    let is_cf = st.ext_is_cloudflare(ext);
    let cf_lbl = st.tr("Cloudflare");
    let cf_pill_w = if is_cf {
        (r.measure(cf_lbl, pal.px(Role::Badge, d), 96.0 * d, pal.weight(Role::Badge)) + 10.0 * d).max(56.0 * d)
    } else {
        0.0
    };
    let nsfw_cut = if ext.nsfw != 0 { 36.0 * d } else { 0.0 };
    let cf_cut = if is_cf { cf_pill_w + 6.0 * d } else { 0.0 };
    let name_max = (sub_room - nsfw_cut - cf_cut).max(40.0 * d);
    r.text(gl, batch, &ext.name, tx, y + row_h * 0.5 - 5.0 * d, pal.px(Role::RowTitle, d), name_max, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    if ext.nsfw != 0 || is_cf {
        let nw = r.measure(&ext.name, pal.px(Role::RowTitle, d), name_max, pal.weight(Role::RowTitle));
        let mut ox = if grouped_glass { tx } else { cx + 66.0 * d + sh } + nw + 8.0 * d;
        let badge_r = if grouped_glass { 9.0 * d } else { pill(pal, 18.0 * d) };
        if ext.nsfw != 0 {
            batch.rect(Rect::new(ox, y + row_h * 0.5 - 19.0 * d, 28.0 * d, 18.0 * d), Rgba::hex(pal.sub).with_alpha(0.16), badge_r);
            r.text(gl, batch, "18+", ox + 5.0 * d, y + row_h * 0.5 - 5.5 * d, pal.px(Role::Badge, d), 24.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Badge));
            ox += 28.0 * d + 6.0 * d;
        }
        if is_cf {
            batch.rect(Rect::new(ox, y + row_h * 0.5 - 19.0 * d, cf_pill_w, 18.0 * d), Rgba::hex(pal.warn_text).with_alpha(0.16), badge_r);
            r.text(gl, batch, cf_lbl, ox + 5.0 * d, y + row_h * 0.5 - 5.5 * d, pal.px(Role::Badge, d), cf_pill_w - 8.0 * d, Rgba::hex(pal.warn_text), pal.weight(Role::Badge));
        }
    }
    let sub_role = if !grouped_glass && need_cnt > 0 { Role::Chip } else { Role::Meta };
    let (sub_px, sub_w) = (pal.px(Role::Meta, d), pal.weight(sub_role));
    let sub_key = (global_idx, sub_room.max(0.0).round() as u32);
    let sub_col = if !grouped_glass && need_cnt > 0 && !modern { Rgba::hex(pal.orange) } else { Rgba::hex(pal.sub) };
    if let Some(cached) = st.ext_sub_cache.1.get(&sub_key) {
        r.text(gl, batch, cached, tx, y + row_h * 0.5 + 16.0 * d, sub_px, sub_room, sub_col, sub_w);
    } else {
        let sub = st.ext_row_subtitle_fit_for(ext, need_cnt, sub_room, &mut |t| r.measure(t, sub_px, 10_000.0, sub_w));
        r.text(gl, batch, &sub, tx, y + row_h * 0.5 + 16.0 * d, sub_px, sub_room, sub_col, sub_w);
        st.ext_sub_cache.1.insert(sub_key, sub);
    }

    let (main_b, more_b) = st.ext_row_buttons_for_w(cx, cw, y, installed, min_w_dp);
    crate::parts::draw_nested_button_loading(gl, r, batch, pal, st, main_b, lbl, ButtonKind::Quiet, false, ext_busy);
    if let Some(mb) = more_b {
        draw_ext_more(batch, pal, d, mb);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_ext_groups(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, list: &[(manga_core::model::RepoExtension, usize)], counts: (usize, usize), y0: f32, (cull, bot): (f32, f32), btn_w: &ExtBtnWidths) {
    let pal = palette(st);
    let d = st.density;
    let (cx, cw) = (st.content_left(), st.content_width());
    let cols = st.ext_columns().0.max(1);
    let wide = cols > 1;
    let row_h = st.ext_row_dp() * d;
    let vgap = if wide { manga_core::ui::ui_flow::GAP_DP * d } else { 0.0 };
    let pitch = (row_h + vgap).max(1.0);
    let bounds = [(0, counts.0), (counts.0, counts.0 + counts.1), (counts.0 + counts.1, list.len())];
    for (g, (a, b)) in bounds.iter().enumerate() {
        let Some(ly) = st.ext_label_y(g, counts, list.len()) else { continue };
        let (label_y, card_y) = (y0 + ly, y0 + ly + st.ext_label_dp() * d);
        let group_len = b.saturating_sub(*a);
        let card_h = if group_len > 0 { st.ext_item_y(b - 1, counts) + row_h - st.ext_item_y(*a, counts) } else { 0.0 };
        if card_y + card_h < cull || label_y > bot + row_h {
            continue;
        }
        crate::parts::draw_section_label_box(gl, r, batch, pal, d, cx, label_y, cw - 2.0 * gp::LABEL_X_DP * d, manga_core::ui::EXT_GROUPS[g]);
        if !wide {
            crate::parts::draw_card_clipped(batch, pal, d, Rect::new(cx + CARD_INSET * d, card_y, cw - 2.0 * CARD_INSET * d, card_h - d), (cull, bot));
        }
        let first_row = ((cull - card_y) / pitch).floor().max(0.0) as usize;
        let last_row = ((bot - card_y) / pitch).ceil().max(0.0) as usize + 1;
        let k_start = (first_row * cols).min(group_len);
        let k_end = (last_row * cols).min(group_len);
        let tile_bg_drawn = !wide;
        if tile_bg_drawn {
            let sh = INSET_SHIFT * d;
            let fill = Rgba::hex(pal.accent).with_alpha(0.18);
            let rad = gp::INNER_R_DP * d;
            for k in k_start..k_end {
                let global_idx = a + k;
                let (fx, _fw) = st.ext_item_frame(global_idx, counts);
                let y = y0 + st.ext_item_y(global_idx, counts);
                if y + row_h < cull || y > bot {
                    continue;
                }
                batch.rect(Rect::new(fx + 14.0 * d + sh, y + (row_h - 44.0 * d) * 0.5, 44.0 * d, 44.0 * d), fill, rad);
            }
        }
        for k in k_start..k_end {
            let global_idx = a + k;
            let (ext, need) = &list[global_idx];
            let (fx, fw) = st.ext_item_frame(global_idx, counts);
            let y = y0 + st.ext_item_y(global_idx, counts);
            if y + row_h < cull || y > bot {
                continue;
            }
            draw_ext_row_body(gl, r, batch, st, pal, d, (fx, fw, y, row_h), k, global_idx, ext, *need, true, tile_bg_drawn, btn_w);
        }
    }
}

fn draw_ext_more(batch: &mut Batch, pal: &Palette, d: f32, b: Rect) {
    let (x, y) = rect_center(b);
    glass::draw_dots(batch, x, y, 20.0 * d, Rgba::hex(pal.text));
}

pub(super) fn draw_languages(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let top = st.subpage_list_top();
    let view_h = (st.page_bottom() - hb).max(1.0);
    let row_h = manga_core::ui::LANG_ROW_H * d;
    let rows = st.language_rows();
    st.max_scroll = (st.deep_total_h(rows.len(), row_h) + (top - hb) + st.scroll_bottom_gap() - view_h).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let wide = st.deep_columns().0 > 1;
    let modern = pal.round;
    if modern && !wide {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, 0.0, st.width, top - st.scroll_y, rows.len(), row_h, PAGE_INSET, (cull, st.height));
    }
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    for (i, row) in rows.iter().enumerate() {
        let (fx, fw, ry) = st.deep_cell(i, row_h);
        let y = top + ry - st.scroll_y;
        if y + row_h < cull || y > st.height {
            continue;
        }
        if modern && wide {
            crate::parts::draw_card(batch, pal, d, Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h));
        }
        let cy = y + row_h * 0.5;
        crate::parts::draw_tick(batch, pal, d, fx + 26.0 * d + sh, cy, row.selected);
        let weight = pal.weight(if row.code.is_none() { Role::RowTitle } else { Role::Body });
        r.text(gl, batch, &row.name, fx + 48.0 * d + sh, cy + 5.5 * d, pal.px(Role::RowTitle, d), fw - 150.0 * d - 2.0 * sh, Rgba::hex(pal.text), weight);
        let meta = match &row.code {
            Some(c) => format!("{}{SEP}{}", c.to_ascii_uppercase(), row.count),
            None => String::new(),
        };
        let mw = r.measure(&meta, pal.px(Role::Meta, d), 120.0 * d, pal.weight(Role::Meta));
        r.text(gl, batch, &meta, fx + fw - 14.0 * d - sh - mw, cy + 5.0 * d, pal.px(Role::Meta, d), 120.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        if modern {
            if i > 0 && !wide {
                crate::parts::draw_row_divider_at(batch, pal, d, fx, fw, 48.0 + INSET_SHIFT - PAGE_INSET, y, PAGE_INSET);
            }
        } else {
            crate::parts::draw_divider(batch, pal, d, fx + 16.0 * d, fx + fw - 16.0 * d, y + row_h - d);
        }
    }
}
