//! Rendering for optional third-party API screens & components:
//! - #3 Weekly Anime Airing Schedule (`Screen::AiringSchedule`) & Updates banner
//! - #4 On-demand Title Info modal (`ModalKind::TitleInfo`: multi-site ratings, details, characters, related, recommendations)
//! - #5 Browse Discovery charts (`Screen::Discover`) & Browse entry banner

use manga_core::model::TRACKER_COVERS_SOURCE_ID;
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_core::ui::{
    AiringRow, AppState, DETAIL_CAROUSEL_CARD_W_DP, DETAIL_CAROUSEL_COVER_H_DP,
    DETAIL_CAROUSEL_GAP_DP, DETAIL_CAROUSEL_TEXT_H_DP, MODAL_CHAR_CARD_W_DP, MODAL_CHAR_GAP_DP,
    MODAL_CHAR_IMG_H_DP, MODAL_CHAR_TEXT_H_DP, MODAL_SCORE_GAP_DP, MODAL_SCORE_PAD_X_DP,
    MODAL_SCORE_SLOT_W_DP,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::{bg, control_glass, draw_spinner, wrap_lines};
use crate::glass::{self, Fill, LineIcon};
use crate::palette::{palette, Palette, Role};

// =========================================================================
// Banners on Updates (Anime) and Browse (Sources)
// =========================================================================

/// Opt-in entry banner on Anime Updates: opens `Screen::AiringSchedule`.
pub(crate) fn draw_updates_airing_banner(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    rect: Rect,
) {
    draw_feature_banner(
        gl,
        r,
        batch,
        pal,
        st.density,
        rect,
        LineIcon::Clock,
        st.tr("Airing schedule"),
        st.tr("This week's anime episodes"),
    );
}

/// Opt-in entry banner on Browse -> Sources: opens `Screen::Discover`.
pub(crate) fn draw_browse_discover_banner(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    rect: Rect,
) {
    draw_feature_banner(
        gl,
        r,
        batch,
        pal,
        st.density,
        rect,
        LineIcon::Compass,
        st.tr("Discover"),
        st.tr("Trending, seasonal & top rated"),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_feature_banner(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    rect: Rect,
    icon: LineIcon,
    title: &str,
    sub: &str,
) {
    if pal.round {
        crate::parts::draw_card(batch, pal, d, rect);
    } else {
        batch.rect(rect, Rgba::hex(pal.card), 0.0);
        batch.rect(Rect::new(rect.x, rect.y + rect.h - d, rect.w, d), Rgba::hex(pal.div), 0.0);
    }
    // Match the 44x44 tile inset and vertical rhythm of Browse -> Sources rows.
    let tile_s = (if pal.round { 44.0 } else { 40.0 }) * d;
    let tile_x = rect.x + 16.0 * d;
    let tile = Rect::new(tile_x, rect.y + (rect.h - tile_s) * 0.5, tile_s, tile_s);
    batch.rect(tile, Rgba::hex(pal.accent).with_alpha(0.16), if pal.round { gp::INNER_R_DP * d } else { 0.0 });
    glass::draw_line_icon_cached(gl, r, batch, icon, tile.x + tile.w * 0.5, tile.y + tile.h * 0.5, 22.0 * d, Rgba::hex(pal.accent));

    let end = Rect::new(
        rect.x + rect.w - gp::END_BOX_DP * d - 4.0 * d,
        rect.y + (rect.h - gp::END_BOX_DP * d) * 0.5,
        gp::END_BOX_DP * d,
        gp::END_BOX_DP * d,
    );
    crate::parts::draw_row_chevron(batch, pal, d, end);

    let text_x = tile.x + tile.w + 14.0 * d;
    let text_w = (end.x - 8.0 * d - text_x).max(40.0);
    let (tem, dem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let (t_off, d_off) = crate::parts::row_base(pal, (rect.h / d).max(56.0), 1);
    r.text(gl, batch, title, text_x, rect.y + t_off * d, tem, text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    r.text(gl, batch, sub, text_x, rect.y + d_off * d, dem, text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
}

// =========================================================================
// #3: Weekly Anime Airing Schedule (`Screen::AiringSchedule`)
// =========================================================================

pub(crate) fn draw_airing_schedule(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let bottom = st.page_bottom();
    let draw_bot = if pal.round && !st.desktop && !st.rail_on() { st.height } else { bottom };
    let clip = (hb, draw_bot);
    let view_h = (bottom - hb).max(1.0);
    let left = st.content_left();
    let cw = st.content_width();

    let (cells, content_h) = st.airing_cells();
    if st.airing_loading && cells.is_empty() {
        st.max_scroll = 0.0;
        let ph = st.spin_phase();
        draw_spinner(batch, pal, &mut st.indicator_drawn, ph, left + cw * 0.5, hb + view_h * 0.38, 28.0 * d);
        return;
    }
    if let Some(Err(err)) = st.airing_schedule.as_ref() {
        st.max_scroll = 0.0;
        let area = Rect::new(left, hb, cw, view_h);
        crate::parts::draw_empty_message(gl, r, batch, pal, d, area, st.tr("Couldn't load airing schedule"), err);
        return;
    }
    if cells.is_empty() {
        st.max_scroll = 0.0;
        let area = Rect::new(left, hb, cw, view_h);
        crate::parts::draw_empty_message(gl, r, batch, pal, d, area, st.tr("No upcoming episodes this week"), "");
        return;
    }

    st.max_scroll = (content_h + st.scroll_bottom_gap() - view_h).max(0.0);

    let wide = st.airing_columns().0 > 1;
    let top = hb - st.scroll_y;
    let from = batch.len();
    let page_bg = bg(st);
    let in_lib_lbl = st.tr("In library").to_string();
    let row_dp = st.airing_row_h_dp();
    let entries = match st.airing_schedule.as_ref() {
        Some(Ok(v)) => v.as_slice(),
        _ => return,
    };

    // Card backs matching Updates: grouped per-day card on 1-col Modern, individual rounded cards on wide Modern.
    if pal.round {
        if wide {
            for cell in &cells {
                if matches!(cell.row, AiringRow::Item { .. }) {
                    let y = top + cell.y;
                    if y + cell.h >= clip.0 && y <= clip.1 {
                        crate::parts::draw_card_clipped(batch, pal, d, Rect::new(cell.x, y, cell.w, cell.h), clip);
                    }
                }
            }
        } else {
            let mut open: Option<(f32, f32, f32, f32)> = None;
            for cell in &cells {
                if matches!(cell.row, AiringRow::Item { .. }) {
                    let y = top + cell.y;
                    open = Some(match open {
                        Some((cx, cw_c, a, _)) => (cx, cw_c, a, y + cell.h),
                        None => (cell.x, cell.w, y, y + cell.h),
                    });
                } else if let Some((cx, cw_c, a, b)) = open.take() {
                    if b >= clip.0 && a <= clip.1 {
                        crate::parts::draw_card_clipped(batch, pal, d, Rect::new(cx, a, cw_c, b - a), clip);
                    }
                }
            }
            if let Some((cx, cw_c, a, b)) = open {
                if b >= clip.0 && a <= clip.1 {
                    crate::parts::draw_card_clipped(batch, pal, d, Rect::new(cx, a, cw_c, b - a), clip);
                }
            }
        }
    }

    let mut prev_item = false;
    let mut asks: Vec<(String, String)> = Vec::new();
    let (tem, dem, bem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d), pal.px(Role::Badge, d));
    let (tw, dw, bw) = (pal.weight(Role::RowTitle), pal.weight(Role::RowDesc), pal.weight(Role::Badge));
    let (thumb_w, thumb_h, thumb_inset, text_gap) = if !pal.round {
        (40.0 * d, 56.0 * d, 16.0 * d, 14.0 * d)
    } else if st.desktop {
        (38.0 * d, 56.0 * d, 12.0 * d, 12.0 * d)
    } else {
        // Exact Updates mobile thumbnail rhythm: 44x66 at 16 dp inset in a 90 dp row.
        (44.0 * d, 66.0 * d, 16.0 * d, 14.0 * d)
    };
    let (t_off, d_off) = crate::parts::row_base(pal, row_dp, 1);

    for cell in &cells {
        let y = top + cell.y;
        let visible = y + cell.h >= clip.0 && y <= clip.1;
        match &cell.row {
            AiringRow::Header(label) => {
                prev_item = false;
                if visible {
                    if pal.round {
                        crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, y, cw - 2.0 * gp::LABEL_X_DP * d, label);
                    } else {
                        batch.rect(Rect::new(cell.x, y, cell.w, cell.h), Rgba::hex(pal.surface_lo), 0.0);
                        r.text(gl, batch, label, cell.x + 16.0 * d, label_baseline(y, cell.h, pal.px(Role::SectionLabel, d)), pal.px(Role::SectionLabel, d), cell.w - 32.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
                    }
                }
            }
            AiringRow::Item { idx, in_library } => {
                let is_after = prev_item;
                prev_item = true;
                if !visible {
                    continue;
                }
                let Some(e) = entries.get(*idx) else { continue };
                let row_rect = Rect::new(cell.x, y, cell.w, cell.h);
                let thumb = Rect::new(cell.x + thumb_inset, y + (cell.h - thumb_h) * 0.5, thumb_w, thumb_h);
                let text_x = thumb.x + thumb.w + text_gap;

                if !pal.round {
                    batch.rect(row_rect, Rgba::hex(page_bg), 0.0);
                    batch.rect(Rect::new(row_rect.x, row_rect.y + row_rect.h - d, row_rect.w, d), Rgba::hex(pal.div), 0.0);
                } else if is_after && !wide {
                    crate::parts::draw_card_divider_from(batch, pal, d, row_rect, y, text_x);
                }

                let key = format!("air:{}", e.anilist_id);
                if !draw_clipped_cover_thumb(r, batch, pal, thumb, gp::INNER_R_DP * d, &key, clip) && !e.cover_url.is_empty() {
                    asks.push((key, e.cover_url.clone()));
                }
                let end = Rect::new(
                    cell.x + cell.w - gp::END_BOX_DP * d - 4.0 * d,
                    y + (cell.h - gp::END_BOX_DP * d) * 0.5,
                    gp::END_BOX_DP * d,
                    gp::END_BOX_DP * d,
                );
                crate::parts::draw_row_chevron(batch, pal, d, end);

                let mut right_limit = end.x - 8.0 * d;
                if let Some(mid) = *in_library {
                    let bell = st.airing_bell_rect(cell, y);
                    let (bcx, bcy) = (bell.x + bell.w * 0.5, bell.y + bell.h * 0.5);
                    if st.manga_airing_notify(mid) {
                        crate::draw_ui::draw_tab_icon_filled_cached(gl, r, batch, manga_core::ui::MainTab::Updates, bcx, bcy, d, 18.0, Rgba::hex(pal.accent));
                    } else {
                        crate::draw_ui::draw_tab_icon(batch, manga_core::ui::MainTab::Updates, bcx, bcy - if pal.round { 11.0 } else { 8.0 } * d, d, Rgba::hex(pal.sub), pal.round);
                    }
                    right_limit = bell.x - 6.0 * d;
                    let bw_px = r.measure(&in_lib_lbl, bem, 120.0 * d, bw) + 14.0 * d;
                    let bh = 22.0 * d;
                    let badge = Rect::new(right_limit - bw_px, y + (cell.h - bh) * 0.5, bw_px, bh);
                    draw_modal_pill_clipped(batch, pal, d, badge, Rgba::hex(pal.accent).with_alpha(0.18), None, clip);
                    r.text(gl, batch, &in_lib_lbl, badge.x + 7.0 * d, label_baseline(badge.y, badge.h, bem), bem, bw_px, Rgba::hex(pal.accent), bw);
                    right_limit = badge.x - 8.0 * d;
                }
                let text_w = (right_limit - text_x).max(40.0);
                let cd = st.airing_countdown(e.airing_at);
                let sub = if let Some(s) = e.score.filter(|v| *v > 0) {
                    format!("Ep {} \u{b7} {} \u{b7} \u{2605} {:.1}", e.episode, cd, s as f32 / 10.0)
                } else {
                    format!("Ep {} \u{b7} {}", e.episode, cd)
                };
                r.text(gl, batch, &e.title, text_x, y + t_off * d, tem, text_w, Rgba::hex(pal.text), tw);
                r.text(gl, batch, &sub, text_x, y + d_off * d, dem, text_w, Rgba::hex(pal.sub), dw);
            }
        }
    }

    batch.clip_y(from, clip.0, clip.1);
    for (k, u) in asks {
        st.request_cover_if_needed(TRACKER_COVERS_SOURCE_ID, &k, &u);
    }
}

// =========================================================================
// #5: Browse Discovery Charts (`Screen::Discover`)
// =========================================================================

pub(crate) fn draw_discover(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
) {
    let pal = palette(st);
    let d = st.density;
    let grid_top = st.discover_grid_top();
    let bottom = st.page_bottom();
    let draw_bot = if pal.round && !st.desktop && !st.rail_on() { st.height } else { bottom };
    let clip = (grid_top, draw_bot);
    let view_h = (bottom - grid_top).max(1.0);
    let left = st.content_left();
    let cw = st.content_width();

    let item_count = st.discover.items.len();
    let cols = st.grid_cols();
    let g = st.grid_metrics(true);
    let cell_h = g.cover_h + g.below;
    let rows = item_count.div_ceil(cols);
    let footer = st.discover.loading || st.discover.has_more;
    let content_h = if rows == 0 {
        0.0
    } else {
        g.pad_top + rows as f32 * (cell_h + g.gap_y) - g.gap_y
    };
    let extra_bot = if footer { 64.0 * d } else { st.scroll_bottom_gap() };
    st.max_scroll = (content_h + extra_bot - view_h).max(0.0);

    let from = batch.len();
    if st.discover.loading && item_count == 0 {
        let ph = st.spin_phase();
        draw_spinner(batch, pal, &mut st.indicator_drawn, ph, left + cw * 0.5, grid_top + view_h * 0.35, 28.0 * d);
    } else if let Some(err) = st.discover.error.clone().filter(|_| item_count == 0) {
        let area = Rect::new(left, grid_top, cw, view_h);
        crate::parts::draw_empty_message(gl, r, batch, pal, d, area, st.tr("Couldn't load discovery charts"), &err);
    } else if item_count == 0 {
        let area = Rect::new(left, grid_top, cw, view_h);
        crate::parts::draw_empty_message(gl, r, batch, pal, d, area, st.tr("Nothing here yet"), "");
    } else {
        // Move the Vec out temporarily (zero clone per frame) so we can read `items` while updating `st`'s wrap cache.
        let items = std::mem::take(&mut st.discover.items);
        let cov_r = pal.r_cover * d;
        let mut visible: Vec<(usize, Rect)> = Vec::with_capacity(24);
        for i in 0..items.len() {
            let rect = st.grid_card_rect(i, grid_top, true);
            if rect.y + cell_h < clip.0 || rect.y > clip.1 {
                continue;
            }
            visible.push((i, rect));
        }

        // Layer 1: All visible covers/placeholders together so rounded covers batch into one GPU draw call.
        let mut asks: Vec<(String, String)> = Vec::new();
        for &(i, rect) in &visible {
            let it = &items[i];
            let key = format!("disc:{}", it.anilist_id);
            if !draw_clipped_cover_thumb(r, batch, pal, rect, cov_r, &key, clip) && !it.cover_url.is_empty() {
                asks.push((key, it.cover_url.clone()));
            }
        }
        let title_role = if st.desktop { Role::CoverTitleWide } else { Role::CoverTitle };
        let (tem, bem) = (pal.px(title_role, d), pal.px(Role::Badge, d));
        let (tw, bw) = (pal.weight(title_role), pal.weight(Role::Badge));
        let ink = Rgba::hex(pal.text);
        let line_h = 17.0 * d;
        // Layer 2: All visible score badge pills together (1 contiguous UiShape draw call instead of 24+ switches).
        let mut badges: Vec<(Rect, String)> = Vec::with_capacity(visible.len());
        for &(i, rect) in &visible {
            let it = &items[i];
            if let Some(score) = it.score.filter(|s| *s > 0) {
                let cov_vis = rect.y.max(clip.0) < (rect.y + rect.h).min(clip.1);
                let bh = 18.0 * d;
                let by = rect.y + 6.0 * d;
                if cov_vis && by + bh > clip.0 && by < clip.1 {
                    let badge_txt = format!("\u{2605} {:.1}", score as f32 / 10.0);
                    let bw_px = r.measure(&badge_txt, bem, 64.0 * d, bw) + 10.0 * d;
                    let bx = rect.x + rect.w - bw_px - 6.0 * d;
                    let badge_rect = Rect::new(bx, by, bw_px, bh);
                    draw_modal_pill_clipped(batch, pal, d, badge_rect, Rgba::hex(0x000000).with_alpha(0.72), None, clip);
                    badges.push((badge_rect, badge_txt));
                }
            }
        }
        // Layer 3: All badge labels + cover titles together in a single UI_FAST_WGSL glyph draw call.
        for (badge_rect, badge_txt) in &badges {
            r.text(
                gl,
                batch,
                badge_txt,
                badge_rect.x + 5.0 * d,
                label_baseline(badge_rect.y, badge_rect.h, bem),
                bem,
                badge_rect.w,
                Rgba::hex(0xFFFFFF),
                bw,
            );
        }
        for &(i, rect) in &visible {
            let it = &items[i];
            let ty = rect.y + rect.h + 6.0 * d;
            if ty > clip.1 + 4.0 * d || ty + line_h * 2.0 < clip.0 - 4.0 * d {
                continue;
            }
            let wrap_key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                0x4449_5343u64.hash(&mut h);
                it.anilist_id.hash(&mut h);
                it.title.hash(&mut h);
                rect.w.to_bits().hash(&mut h);
                tem.to_bits().hash(&mut h);
                h.finish()
            };
            let lines = match st.wrap_get(wrap_key) {
                Some(cached) => cached,
                None => st.wrap_put(wrap_key, wrap_lines(r, &it.title, tem, rect.w, 2, tw)),
            };
            for (li, ln) in lines.iter().enumerate() {
                r.text(gl, batch, ln, rect.x, ty + (li as f32 + 0.85) * line_h, tem, rect.w, ink, tw);
            }
        }
        st.discover.items = items;
        if st.discover.loading {
            let spin_y = grid_top + content_h - st.scroll_y + 26.0 * d;
            if spin_y <= clip.1 + 24.0 * d {
                let ph = st.spin_phase();
                draw_spinner(batch, pal, &mut st.indicator_drawn, ph, left + cw * 0.5, spin_y, 22.0 * d);
            }
        }
        batch.clip_y(from, clip.0, clip.1);
        collapse_hidden(batch, from);
        for (k, u) in asks {
            st.request_cover_if_needed(TRACKER_COVERS_SOURCE_ID, &k, &u);
        }
    }
}

/// Sticky top control strip for `Screen::Discover`: `[Manga | Anime]` + `[Trending | This Season | Top Rated]`.
/// Drawn AFTER `draw_sub_header` (inside the controls layer, matching `draw_source_browse_bar`) using
/// scroll-independent `draw_segmented_sticky` so scrolling never thrashes spring/lift keys or flickers.
pub(crate) fn draw_discover_bar(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
) {
    let pal = palette(st);
    let d = st.density;
    let left = st.content_left();
    let cw = st.content_width();
    let hb = st.header_bottom();
    let grid_top = st.discover_grid_top();
    let (seg_rect, media_rect) = st.discover_controls_rect();

    // Solid page backing over the sticky bar band (covers any header edge-fade under the controls).
    batch.rect(Rect::new(left, hb, cw, (grid_top - hb).max(0.0)), Rgba::hex(bg(st)), 0.0);

    let media_active = st.discover_media_index();
    let tabs = st.discover_tabs();
    let active = tabs.iter().position(|(k, _)| *k == st.discover.kind).unwrap_or(0);
    let labels: Vec<&str> = tabs.iter().map(|(_, lbl)| *lbl).collect();
    let n = tabs.len().max(1);

    if pal.round {
        let bar_fill = Some((crate::draw_ui::bar_glass(st), bg(st)));
        let media_seg = gp::segmented(media_rect.x, media_rect.y, media_rect.w, 3, d);
        let (media_drag, media_held) = st.seg_drag_state(manga_core::ui::SegDragKind::DiscoverMedia);
        glass::draw_segmented_sticky(
            gl,
            r,
            batch,
            pal,
            d,
            &media_seg,
            &[st.tr("Manga"), st.tr("Anime"), st.tr("Novels")],
            media_drag.or(Some(media_active as f32)),
            1.0,
            media_held,
            bar_fill,
            media_seg.track,
        );

        let kind_seg = gp::segmented(seg_rect.x, seg_rect.y, seg_rect.w, n, d);
        let (kind_drag, kind_held) = st.seg_drag_state(manga_core::ui::SegDragKind::DiscoverKind);
        glass::draw_segmented_sticky(
            gl,
            r,
            batch,
            pal,
            d,
            &kind_seg,
            &labels,
            kind_drag.or(Some(active as f32)),
            1.0,
            kind_held,
            bar_fill,
            kind_seg.track,
        );
    } else {
        let mw = media_rect.w / 3.0;
        let media_opts = [
            Rect::new(media_rect.x, media_rect.y, mw, media_rect.h),
            Rect::new(media_rect.x + mw, media_rect.y, mw, media_rect.h),
            Rect::new(media_rect.x + mw * 2.0, media_rect.y, mw, media_rect.h),
        ];
        crate::parts::draw_segmented(gl, r, batch, pal, d, &media_opts, &[st.tr("Manga"), st.tr("Anime"), st.tr("Novels")], media_active);

        let seg_w = seg_rect.w / n as f32;
        let opts: Vec<Rect> = (0..n).map(|i| Rect::new(seg_rect.x + i as f32 * seg_w, seg_rect.y, seg_w, seg_rect.h)).collect();
        crate::parts::draw_segmented(gl, r, batch, pal, d, &opts, &labels, active);
    }
}

// =========================================================================
// #4: On-Demand Title Info Modal (`ModalKind::TitleInfo`)
// =========================================================================

pub(crate) fn draw_title_info_modal(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
) {
    let Some(f) = st.title_info_frame() else { return };
    if f.panel.y >= st.height {
        return;
    }
    let Some(tm) = st.title_info_modal.clone() else { return };
    let pal = palette(st);
    let d = st.density;
    let dark = glass::is_dark(pal);
    let (wx0, ww) = st.question_window();
    let drag_fade = 1.0 - st.sheet_drag_progress(manga_core::ui::ModalKind::TitleInfo) * 0.90;
    let panel_bg = if pal.round { pal.glass } else { pal.menu };
    let meta_opt = st.detail_meta.clone();

    // Tonal surface tokens for Modern Editorial Sheet (pre-blended opaque fills: zero outline double-draw,
    // zero alpha overdraw, zero blur passes).
    let tonal_card = if dark {
        blend_rgb(panel_bg, 0xFFFFFF, 0.058)
    } else {
        blend_rgb(panel_bg, 0x000000, 0.045)
    };
    let tonal_chip = if dark {
        blend_rgb(panel_bg, 0xFFFFFF, 0.095)
    } else {
        blend_rgb(panel_bg, 0x000000, 0.058)
    };
    let hairline = if dark {
        Rgba::hex(0xFFFFFF).with_alpha(0.08)
    } else {
        Rgba::hex(0x000000).with_alpha(0.08)
    };
    let body_ink = if pal.round {
        blend_rgb(panel_bg, pal.text, 0.84)
    } else {
        Rgba::hex(pal.sub)
    };

    // 1. Scrim & modal frame (fast split-cap bottom sheet on phone, centered dialog on wide/desktop).
    let fill = if pal.round { control_glass(st) } else { Fill::Solid };
    let under = bg(st);
    if pal.round {
        if f.hung {
            glass::draw_scrim(batch, pal, Rect::new(wx0, 0.0, ww, st.height));
            crate::parts::draw_dialog_frame(batch, pal, d, f.panel, fill, under);
        } else {
            // Only scrim the visible strip above the opaque phone sheet (avoids 1.8M hidden scrim pixels).
            let scrim_h = (f.panel.y + gp::SHEET_R_DP * d + 2.0 * d).min(st.height);
            let scrim_from = batch.len();
            glass::draw_scrim(batch, pal, Rect::new(wx0, 0.0, ww, scrim_h));
            if drag_fade < 0.999 {
                let to = batch.len();
                batch.map_range(scrim_from, to, |mut i| {
                    for c in &mut i.color {
                        *c *= drag_fade;
                    }
                    i
                });
            }
            draw_fast_sheet_frame(batch, pal, d, f.panel);
        }
    } else {
        let scrim_from = batch.len();
        glass::draw_scrim(batch, pal, Rect::new(wx0, 0.0, ww, st.height));
        if drag_fade < 0.999 {
            let to = batch.len();
            batch.map_range(scrim_from, to, |mut i| {
                for c in &mut i.color {
                    *c *= drag_fade;
                }
                i
            });
        }
        batch.rect(f.panel, Rgba::hex(pal.menu), 0.0);
        batch.outline(f.panel, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }

    let mut asks: Vec<(i64, String, String)> = Vec::new();
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let accent = Rgba::hex(pal.accent);
    let modal_title = st.tr("More info");
    let sticky_t = if !pal.round || meta_opt.is_none() {
        1.0
    } else {
        ((tm.scroll_y - 42.0 * d) / (54.0 * d)).clamp(0.0, 1.0)
    };
    let ban_vis = (1.0 - tm.scroll_y / (130.0 * d)).clamp(0.0, 1.0);
    let mut banner_drawn = false;

    // 1b. Full-bleed atmospheric top hero banner in Modern: flows smoothly behind the grabber & floating
    // controls into the sheet's rounded top corners and dissolves via 1 analytical fade_y quad.
    if pal.round {
        if let Some(meta) = meta_opt.as_ref() {
            if !meta.banner_url.is_empty() && ban_vis > 0.01 {
                let bkey = format!("meta_banw:{}", meta.anilist_id);
                if let Some(uv) = r.icon_uv(&bkey) {
                    let banner_h = (f.head.h + 156.0 * d).min((f.panel.h - 2.0 * d).max(1.0));
                    let brect = Rect::new(
                        f.panel.x + d,
                        f.panel.y + d,
                        (f.panel.w - 2.0 * d).max(1.0),
                        banner_h,
                    );
                    let outer_r = (if f.hung { pal.r_card } else { gp::SHEET_R_DP }) * d;
                    let r_in = (outer_r - d).max(0.0).min(brect.w * 0.5).min(brect.h * 0.5);
                    let base_op = if dark { 0.34 } else { 0.22 };
                    draw_clipped_image_cover(
                        batch,
                        brect,
                        uv,
                        3.0,
                        r_in,
                        base_op * ban_vis,
                        (brect.y, brect.y + brect.h),
                    );
                    // Single analytical smoothstep dissolve into opaque panel_bg over the lower 66%.
                    batch.fade_y(
                        Rect::new(brect.x, brect.y + banner_h * 0.34, brect.w, banner_h * 0.66),
                        Rgba::hex(panel_bg),
                        false,
                    );
                    banner_drawn = true;
                } else {
                    asks.push((TRACKER_COVERS_SOURCE_ID, bkey, meta.banner_url.clone()));
                }
            }
        }
    }

    // 2. Modal header bar: floating translucent X & Refresh discs over the full-bleed hero in Modern
    // (transitioning smoothly to a centered/left sticky title + whisper hairline on scroll); flat chrome in Classic.
    crate::grow::flat_lenses(|| {
        if pal.round {
            let over_banner = banner_drawn && sticky_t < 0.99;
            let b_blend = if over_banner { 1.0 - sticky_t } else { 0.0 };
            let disc = if dark {
                Rgba([
                    0.08 * b_blend + 1.0 * (1.0 - b_blend),
                    0.08 * b_blend + 1.0 * (1.0 - b_blend),
                    0.09 * b_blend + 1.0 * (1.0 - b_blend),
                    0.62 * b_blend + 0.09 * (1.0 - b_blend),
                ])
            } else {
                Rgba([
                    1.0 * b_blend,
                    1.0 * b_blend,
                    1.0 * b_blend,
                    0.84 * b_blend + 0.055 * (1.0 - b_blend),
                ])
            };
            let rim = if dark {
                Rgba::hex(0xFFFFFF).with_alpha(0.14 * b_blend + 0.11 * (1.0 - b_blend))
            } else {
                Rgba::hex(0x000000).with_alpha(0.08 * b_blend + 0.05 * (1.0 - b_blend))
            };
            // Sleek 36 dp visual discs centered inside the accessible 44 dp / 40 dp tap hit rects.
            let vis_circle = |hit: Rect| -> Rect {
                let dia = (36.0 * d).min(hit.w).min(hit.h);
                Rect::new(hit.x + (hit.w - dia) * 0.5, hit.y + (hit.h - dia) * 0.5, dia, dia)
            };
            let close_vis = vis_circle(f.close);
            let ref_vis = vis_circle(f.refresh);
            if !pal.square {
                batch.rect(close_vis, disc, close_vis.h * 0.5);
                batch.outline(close_vis, rim, close_vis.h * 0.5, d);
                batch.rect(ref_vis, disc, ref_vis.h * 0.5);
                batch.outline(ref_vis, rim, ref_vis.h * 0.5, d);
            }
            let ctl_col = glass::glass_ink(pal, false);
            draw_cached_cross(
                gl,
                r,
                batch,
                f.close.x + f.close.w * 0.5,
                f.close.y + f.close.h * 0.5,
                d,
                ctl_col,
            );
            let rcx = f.refresh.x + f.refresh.w * 0.5;
            let rcy = f.refresh.y + f.refresh.h * 0.5;
            if st.detail_meta_loading {
                let ph = st.spin_phase();
                draw_spinner(batch, pal, &mut st.indicator_drawn, ph, rcx, rcy, 17.0 * d);
            } else {
                glass::draw_line_icon_cached(gl, r, batch, LineIcon::Retry, rcx, rcy, 17.0 * d, ctl_col);
            }

            // Sticky scrolled header title (or "More info" while loading/empty) + whisper bottom hairline.
            if sticky_t > 0.01 {
                let header_txt = match meta_opt.as_ref() {
                    Some(m) if !m.title.is_empty() => m.title.as_str(),
                    Some(_) => tm.title.as_str(),
                    None => modal_title,
                };
                let t_col = Rgba([ink.0[0], ink.0[1], ink.0[2], ink.0[3] * sticky_t]);
                if f.bar.is_some() {
                    let em = pal.px(Role::RowTitle, d);
                    let w = pal.weight(Role::Heading);
                    let left_lim = close_vis.x + close_vis.w + 10.0 * d;
                    let right_lim = ref_vis.x - 10.0 * d;
                    let room = (right_lim - left_lim).max(40.0);
                    let tw = r.measure(header_txt, em, room, w).min(room);
                    let tx = (f.head.x + (f.head.w - tw) * 0.5).clamp(left_lim, (right_lim - tw).max(left_lim));
                    r.text(gl, batch, header_txt, tx, label_baseline(close_vis.y, close_vis.h, em), em, room, t_col, w);
                } else {
                    let em = pal.px(Role::Heading, d);
                    let w = pal.weight(Role::Heading);
                    let tx = f.head.x + 24.0 * d;
                    let room = (ref_vis.x - 12.0 * d - tx).max(40.0);
                    r.text(gl, batch, header_txt, tx, label_baseline(f.head.y, f.head.h, em), em, room, t_col, w);
                }
                if meta_opt.is_some() {
                    let line_c = Rgba([hairline.0[0], hairline.0[1], hairline.0[2], hairline.0[3] * sticky_t]);
                    batch.rect(
                        Rect::new(f.head.x + d, f.head.y + f.head.h - d, (f.head.w - 2.0 * d).max(1.0), d),
                        line_c,
                        0.0,
                    );
                }
            }
            // Keep grabber pill crisp above the full-bleed hero banner on phone sheets.
            if !f.hung {
                batch.rect(gp::sheet_grab(f.panel, d), Rgba::hex(pal.off).with_alpha(pal.off_alpha), 2.5 * d);
            }
        } else {
            if let Some(bar) = f.bar {
                draw_cached_cross(gl, r, batch, bar.close.x + bar.close.w * 0.5, bar.close.y + bar.close.h * 0.5, d, sub);
                let em = pal.px(Role::Heading, d);
                let w = pal.weight(Role::Heading);
                r.text(gl, batch, modal_title, bar.title_x, label_baseline(bar.close.y, bar.close.h, em), em, bar.title_w, ink, w);
            } else {
                let hem = pal.px(Role::Heading, d);
                let hw = pal.weight(Role::Heading);
                let tx = f.head.x + 24.0 * d;
                let tw = (f.refresh.x - 12.0 * d - tx).max(40.0);
                r.text(gl, batch, modal_title, tx, label_baseline(f.head.y, f.head.h, hem), hem, tw, ink, hw);
                draw_cached_cross(gl, r, batch, f.close.x + f.close.w * 0.5, f.close.y + f.close.h * 0.5, d, sub);
            }
            batch.rect(Rect::new(f.head.x + d, f.head.y + f.head.h - d, (f.head.w - 2.0 * d).max(1.0), d), Rgba::hex(pal.div), 0.0);
            let rcx = f.refresh.x + f.refresh.w * 0.5;
            let rcy = f.refresh.y + f.refresh.h * 0.5;
            if st.detail_meta_loading {
                let ph = st.spin_phase();
                draw_spinner(batch, pal, &mut st.indicator_drawn, ph, rcx, rcy, 18.0 * d);
            } else {
                glass::draw_line_icon_cached(gl, r, batch, LineIcon::Retry, rcx, rcy, 18.0 * d, sub);
            }
        }
    });

    // Clear hit rects for this frame; repopulate below.
    let mut score_rect: Option<Rect> = None;
    let mut score_hits: Vec<(Rect, usize)> = Vec::new();
    let mut char_rect: Option<Rect> = None;
    let mut rel_rect: Option<Rect> = None;
    let mut rec_rect: Option<Rect> = None;
    let mut desc_rect: Option<Rect> = None;
    let mut retry_rect: Option<Rect> = None;

    let body = f.body;
    let side_pad_dp = if f.hung { 24.0 } else { gp::SIDE_DP };
    let pad = side_pad_dp * d;
    let x0 = body.x + pad;
    let inner_w = (body.w - 2.0 * pad).max(80.0);
    let body_from = batch.len();

    if meta_opt.is_none() && st.detail_meta_loading {
        let ph = st.spin_phase();
        let cy = body.y + body.h * 0.36;
        draw_spinner(batch, pal, &mut st.indicator_drawn, ph, body.x + body.w * 0.5, cy, 28.0 * d);
        let msg = st.tr("Loading details\u{2026}");
        let em = pal.px(Role::RowDesc, d);
        let mw = r.measure(msg, em, inner_w, pal.weight(Role::RowDesc));
        r.text(gl, batch, msg, body.x + (body.w - mw) * 0.5, cy + 36.0 * d, em, inner_w, sub, pal.weight(Role::RowDesc));
        batch.clip_y(body_from, body.y, body.y + body.h);
        if let Some(m) = st.title_info_modal.as_mut() {
            m.max_scroll = 0.0;
            m.score_rect = None;
            m.score_hits.clear();
            m.char_rect = None;
            m.rel_rect = None;
            m.rec_rect = None;
            m.desc_rect = None;
            m.retry_rect = None;
        }
        return;
    }

    if meta_opt.is_none() {
        let heading = if tm.not_found {
            st.tr("No details found")
        } else {
            st.tr("Couldn't load details")
        };
        let detail = tm.error.as_deref().unwrap_or("");
        let msg_area = Rect::new(body.x, body.y, body.w, (body.h * 0.60).max(140.0 * d));
        crate::parts::draw_empty_message(gl, r, batch, pal, d, msg_area, heading, detail);
        let bw = 136.0 * d;
        let bh = 40.0 * d;
        let btn = Rect::new(body.x + (body.w - bw) * 0.5, msg_area.y + msg_area.h * 0.68, bw, bh);
        crate::parts::draw_button(gl, r, batch, pal, d, btn, st.tr("Retry"), ButtonKind::Tinted, false);
        retry_rect = Some(btn);
        batch.clip_y(body_from, body.y, body.y + body.h);
        if let Some(m) = st.title_info_modal.as_mut() {
            m.max_scroll = 0.0;
            m.score_rect = None;
            m.score_hits.clear();
            m.char_rect = None;
            m.rel_rect = None;
            m.rec_rect = None;
            m.desc_rect = None;
            m.retry_rect = retry_rect;
        }
        return;
    }

    let meta = meta_opt.unwrap();
    let clip = (body.y, body.y + body.h);
    let vis_margin = 32.0 * d;
    let in_view = |top: f32, bot: f32| bot >= clip.0 - vis_margin && top <= clip.1 + vis_margin;
    let sec_head_step = 28.0 * d;
    let sec_gap = if pal.round { 20.0 * d } else { 24.0 * d };
    let mut y = body.y - tm.scroll_y;
    let content_start_y = y;

    // ---- Section 1: Hero cover + title summary (+ integrated tonal genres in Modern) ----
    let hero_top_pad = if pal.round {
        if f.hung { 8.0 * d } else { 4.0 * d }
    } else if f.hung {
        20.0 * d
    } else {
        18.0 * d
    };
    let cov_w = if pal.round { 80.0 * d } else { 84.0 * d };
    let cov_h = if pal.round { 118.0 * d } else { 126.0 * d };
    // Classic draws the banner inside the body; Modern already drew it full-bleed under the floating header.
    if !pal.round && !meta.banner_url.is_empty() {
        let banner_h = hero_top_pad + cov_h + 20.0 * d;
        if in_view(y, y + banner_h) {
            let bkey = format!("meta_banw:{}", meta.anilist_id);
            if let Some(uv) = r.icon_uv(&bkey) {
                let brect = Rect::new(body.x + d, y, (body.w - 2.0 * d).max(1.0), banner_h);
                draw_clipped_image_cover(batch, brect, uv, 3.0, 0.0, 0.26, clip);
                batch.fade_y(Rect::new(brect.x, y + banner_h * 0.38, brect.w, banner_h * 0.62), Rgba::hex(panel_bg), false);
            } else {
                asks.push((TRACKER_COVERS_SOURCE_ID, bkey, meta.banner_url.clone()));
            }
        }
    }

    y += hero_top_pad;
    let cov = Rect::new(x0, y, cov_w, cov_h);
    let hx = cov.x + cov.w + 15.0 * d;
    let hw = (x0 + inner_w - hx).max(60.0);
    let display_title = if !meta.title.is_empty() { meta.title.as_str() } else { tm.title.as_str() };
    let (hem, hweight) = (pal.px(Role::Heading, d), pal.weight(Role::Heading));
    let title_wrap_key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        0x4D4F_4454u64.hash(&mut h);
        meta.anilist_id.hash(&mut h);
        display_title.hash(&mut h);
        hw.to_bits().hash(&mut h);
        hem.to_bits().hash(&mut h);
        h.finish()
    };
    let title_lines = match st.wrap_get(title_wrap_key) {
        Some(cached) => cached,
        None => st.wrap_put(title_wrap_key, wrap_lines(r, display_title, hem, hw, 2, hweight)),
    };
    let has_native = !meta.native_title.is_empty() && !meta.native_title.eq_ignore_ascii_case(display_title);
    let anime = tm.media == 1;
    let mut summary_parts: Vec<String> = Vec::new();
    if !meta.format.is_empty() {
        summary_parts.push(meta.format.clone());
    }
    if !meta.status.is_empty() {
        summary_parts.push(translate_status(st, &meta.status).to_string());
    }
    if meta.total > 0 {
        summary_parts.push(format!("{} {}", meta.total, if anime { "ep" } else { "ch" }));
    }
    if !anime && meta.volumes > 0 {
        summary_parts.push(format!("{} vol", meta.volumes));
    }
    if !meta.season.is_empty() {
        summary_parts.push(meta.season.clone());
    } else if let Some(yr) = meta.start_year {
        summary_parts.push(yr.to_string());
    }
    let has_airing = anime && meta.next_airing_ep.is_some() && meta.next_airing_at.is_some();

    // Vertically balance the metadata block alongside the cover in Modern.
    let meta_block_h = title_lines.len() as f32 * 24.0 * d
        + if has_native { 22.0 * d } else { 0.0 }
        + if !summary_parts.is_empty() { 24.0 * d } else { 0.0 }
        + if has_airing { 32.0 * d } else { 0.0 };
    let mut hy = if pal.round && meta_block_h < cov.h {
        cov.y + (cov.h - meta_block_h) * 0.5
    } else {
        cov.y + 4.0 * d
    };
    let hero_visible = in_view(cov.y, cov.y + cov.h + 40.0 * d);
    if hero_visible {
        let drawn_local = !tm.cover_key.is_empty() && draw_clipped_cover_thumb(r, batch, pal, cov, pal.r_cover * d, &tm.cover_key, clip);
        if !drawn_local {
            if !meta.cover_url.is_empty() {
                let fkey = format!("meta_cov:{}", meta.anilist_id);
                if !draw_clipped_cover_thumb(r, batch, pal, cov, pal.r_cover * d, &fkey, clip) {
                    asks.push((TRACKER_COVERS_SOURCE_ID, fkey, meta.cover_url.clone()));
                }
            } else if !tm.local_cover_url.is_empty() {
                asks.push((tm.source_id, tm.cover_key.clone(), tm.local_cover_url.clone()));
            }
        }
    }
    for ln in title_lines.iter() {
        if hero_visible {
            r.text(gl, batch, ln, hx, hy + 18.0 * d, hem, hw, ink, hweight);
        }
        hy += 24.0 * d;
    }
    if has_native {
        hy += 3.0 * d;
        if hero_visible {
            let mem = pal.px(Role::Meta, d);
            r.text(gl, batch, &meta.native_title, hx, hy + 13.0 * d, mem, hw, sub, pal.weight(Role::Meta));
        }
        hy += 19.0 * d;
    }
    if !summary_parts.is_empty() {
        hy += 5.0 * d;
        if hero_visible {
            let mem = pal.px(Role::Meta, d);
            let sum_col = if pal.round { blend_rgb(panel_bg, pal.text, 0.74) } else { sub };
            r.text(gl, batch, &summary_parts.join(" \u{b7} "), hx, hy + 13.0 * d, mem, hw, sum_col, pal.weight(Role::Meta));
        }
        hy += 19.0 * d;
    }
    if has_airing {
        let (ep, at) = (meta.next_airing_ep.unwrap(), meta.next_airing_at.unwrap());
        hy += 8.0 * d;
        let bh = 24.0 * d;
        if hero_visible {
            let cd = st.airing_countdown(at);
            let badge_txt = format!("Ep {ep} \u{b7} {cd}");
            let bem = pal.px(Role::Badge, d);
            let bw_w = pal.weight(Role::Badge);
            let bw_px = (r.measure(&badge_txt, bem, hw, bw_w) + 18.0 * d).min(hw);
            let pill = Rect::new(hx, hy, bw_px, bh);
            draw_modal_pill_clipped(batch, pal, d, pill, accent.with_alpha(0.16), None, clip);
            r.text(gl, batch, &badge_txt, pill.x + 9.0 * d, label_baseline(pill.y, pill.h, bem), bem, bw_px - 14.0 * d, accent, bw_w);
        }
        hy += bh;
    }
    y = (cov.y + cov.h).max(hy);

    // Modern integrates Genre pills right into the Hero masthead as borderless soft tonal chips
    // (1 single batch.rect per pill, zero outline passes, zero orphaned pill strip below Details).
    if pal.round && !meta.genres.is_empty() {
        y += 12.0 * d;
        let (cem, cw_w) = (pal.px(Role::Badge, d), pal.weight(Role::Chip));
        let chip_h = 26.0 * d;
        let chip_gap = 7.0 * d;
        let mut cx = x0;
        let mut cy = y;
        let mut vis_chips: Vec<(Rect, &str)> = Vec::with_capacity(meta.genres.len());
        for g in &meta.genres {
            let gw = (r.measure(g, cem, inner_w, cw_w) + 22.0 * d).min(inner_w);
            if cx > x0 && cx + gw > x0 + inner_w + 0.5 {
                cx = x0;
                cy += chip_h + chip_gap;
            }
            let chip = Rect::new(cx, cy, gw, chip_h);
            if in_view(chip.y, chip.y + chip.h) {
                draw_modal_pill_clipped(batch, pal, d, chip, tonal_chip, None, clip);
                vis_chips.push((chip, g.as_str()));
            }
            cx += gw + chip_gap;
        }
        for (chip, g) in vis_chips {
            r.text(gl, batch, g, chip.x + 11.0 * d, label_baseline(chip.y, chip.h, cem), cem, chip.w - 18.0 * d, ink, cw_w);
        }
        y = cy + chip_h;
    }
    y += sec_gap;

    // ---- Section 2: Multi-Site Ratings ----
    let score_count_lbl = if !meta.scores.is_empty() {
        Some(meta.scores.len().to_string())
    } else {
        None
    };
    if in_view(y, y + sec_head_step) {
        draw_modal_section_heading(
            gl,
            r,
            batch,
            st,
            pal,
            x0,
            y,
            inner_w,
            st.tr("Ratings"),
            score_count_lbl.as_deref(),
            !meta.scores_complete,
            clip,
        );
    }
    y += sec_head_step;

    let mut max_score_scroll = 0.0_f32;
    if meta.scores.is_empty() {
        let card = Rect::new(x0, y, inner_w, 54.0 * d);
        if in_view(card.y, card.y + card.h) {
            if pal.round {
                draw_modal_tonal_card_clipped(batch, pal, d, card, tonal_card, clip);
            } else {
                draw_modal_card_clipped(batch, pal, d, card, clip);
            }
            let msg = if meta.scores_complete { st.tr("No ratings yet") } else { st.tr("Loading ratings\u{2026}") };
            let dem = pal.px(Role::RowDesc, d);
            r.text(gl, batch, msg, card.x + 16.0 * d, label_baseline(card.y, card.h, dem), dem, card.w - 32.0 * d, sub, pal.weight(Role::RowDesc));
        }
        y += card.h + sec_gap;
    } else if pal.round {
        // Modern Editorial Sheet: single borderless elevated tonal card with a perfectly baseline-aligned
        // horizontal circular-ring strip (evenly distributed when all fit; smooth 120 Hz free-scroll when overflowing).
        let card_h = 112.0 * d;
        let card = Rect::new(x0, y, inner_w, card_h);
        score_rect = Some(card);
        let pad_x = MODAL_SCORE_PAD_X_DP * d;
        let slot_w = MODAL_SCORE_SLOT_W_DP * d;
        let gap = MODAL_SCORE_GAP_DP * d;
        let n = meta.scores.len();
        let avail_inner = (card.w - 2.0 * pad_x).max(40.0);
        let total_w = n as f32 * slot_w + n.saturating_sub(1) as f32 * gap;
        max_score_scroll = (total_w - avail_inner).max(0.0);
        let cur_score_scroll = tm.score_scroll.clamp(0.0, max_score_scroll);
        if in_view(card.y, card.y + card.h) {
            // Layer 1: Single borderless tonal card (1 rect when unclipped, split-cap when clipped).
            draw_modal_tonal_card_clipped(batch, pal, d, card, tonal_card, clip);

            // Layer 2: All circular progress rings & labels in 1 contiguous R8 glyph-atlas batch,
            // strictly X-clipped inside the card padding so peeking rings clip cleanly at the edge.
            let clip_x = (card.x + 10.0 * d, card.x + card.w - 10.0 * d);
            let (sem, score_em, mem) = (pal.px(Role::Badge, d), 12.5 * d, pal.px(Role::Badge, d));
            let (sw, scw, mw) = (pal.weight(Role::Meta), pal.weight(Role::Heading), pal.weight(Role::Badge));
            let ring_track = if dark {
                Rgba::hex(0xFFFFFF).with_alpha(0.11)
            } else {
                Rgba::hex(0x000000).with_alpha(0.085)
            };
            let dash_col = Rgba([sub.0[0], sub.0[1], sub.0[2], sub.0[3] * 0.48]);
            let ring_dia = 46.0 * d;
            let ring_stroke = 4.0 * d;
            let (eff_slot_w, step, start_x) = if max_score_scroll <= 0.5 {
                let sw_even = avail_inner / n.max(1) as f32;
                (sw_even, sw_even, card.x + pad_x)
            } else {
                (slot_w, slot_w + gap, card.x + pad_x - cur_score_scroll)
            };
            let site_base = card.y + 22.0 * d;
            let rcy = card.y + 56.0 * d;
            let sub_base = card.y + 98.0 * d;
            let rings_from = batch.len();
            for (i, sc) in meta.scores.iter().enumerate() {
                let sx = start_x + i as f32 * step;
                if sx + eff_slot_w <= clip_x.0 || sx >= clip_x.1 {
                    continue;
                }
                let hit_l = sx.max(clip_x.0);
                let hit_r = (sx + eff_slot_w).min(clip_x.1);
                let hit_t = card.y.max(clip.0);
                let hit_b = (card.y + card.h).min(clip.1);
                if hit_r > hit_l && hit_b > hit_t {
                    score_hits.push((Rect::new(hit_l, hit_t, hit_r - hit_l, hit_b - hit_t), i));
                }
                let cx = sx + eff_slot_w * 0.5;
                let tw = (eff_slot_w - 6.0 * d).max(20.0);
                let frac = (sc.score_x100 as f32 / 1000.0).clamp(0.0, 1.0);
                let score_txt = sc.display_score();
                let site_w = r.measure(&sc.site, sem, tw, sw).min(tw);
                r.text(gl, batch, &sc.site, cx - site_w * 0.5, site_base, sem, tw, sub, sw);
                draw_cached_rating_ring(gl, r, batch, cx, rcy, ring_dia, ring_stroke, frac, ring_track, accent);
                let inner_tw = (ring_dia - ring_stroke * 2.0 - 4.0 * d).max(16.0);
                let num_w = r.measure(&score_txt, score_em, inner_tw, scw).min(inner_tw);
                r.text(
                    gl,
                    batch,
                    &score_txt,
                    cx - num_w * 0.5,
                    label_baseline(rcy - ring_dia * 0.5, ring_dia, score_em),
                    score_em,
                    inner_tw,
                    ink,
                    scw,
                );
                let meta_sub = match (sc.rank, sc.votes) {
                    (Some(rk), Some(v)) => format!("#{rk} \u{b7} {}", AppState::fmt_compact_count(v)),
                    (Some(rk), None) => format!("#{rk}"),
                    (None, Some(v)) => AppState::fmt_compact_count(v),
                    (None, None) => String::new(),
                };
                if meta_sub.is_empty() {
                    let dw = r.measure("\u{2014}", mem, tw, mw).min(tw);
                    r.text(gl, batch, "\u{2014}", cx - dw * 0.5, sub_base, mem, tw, dash_col, mw);
                } else {
                    let sub_w = r.measure(&meta_sub, mem, tw, mw).min(tw);
                    r.text(gl, batch, &meta_sub, cx - sub_w * 0.5, sub_base, mem, tw, sub, mw);
                }
            }
            clip_batch_x(batch, rings_from, clip_x.0, clip_x.1);
        }
        y += card.h + sec_gap;
    } else {
        // Classic: crisp flat tile grid with consistent ring centerline across all tiles.
        let cols: usize = if inner_w / d >= 540.0 {
            4
        } else if inner_w / d >= 390.0 {
            3
        } else {
            2
        };
        let gap = if f.hung { 12.0 * d } else { 10.0 * d };
        let tile_w = (inner_w - gap * (cols as f32 - 1.0)) / cols as f32;
        let tile_h = 116.0 * d;
        let rows = meta.scores.len().div_ceil(cols);
        let grid_h = rows as f32 * (tile_h + gap) - gap;
        if in_view(y, y + grid_h) {
            let (sem, score_em, mem) = (pal.px(Role::Meta, d), 13.5 * d, pal.px(Role::Badge, d));
            let (sw, scw, mw) = (pal.weight(Role::Meta), pal.weight(Role::Heading), pal.weight(Role::Badge));
            let ring_track = Rgba::hex(0xFFFFFF).with_alpha(0.12);
            let ring_dia = 50.0 * d;
            let ring_stroke = 4.2 * d;
            let mut vis_tiles: Vec<(usize, Rect)> = Vec::with_capacity(meta.scores.len());
            for i in 0..meta.scores.len() {
                let (col, row) = (i % cols, i / cols);
                let tile = Rect::new(x0 + col as f32 * (tile_w + gap), y + row as f32 * (tile_h + gap), tile_w, tile_h);
                if !in_view(tile.y, tile.y + tile.h) {
                    continue;
                }
                draw_modal_card_clipped(batch, pal, d, tile, clip);
                let hit_t = tile.y.max(clip.0);
                let hit_b = (tile.y + tile.h).min(clip.1);
                if hit_b > hit_t {
                    score_hits.push((Rect::new(tile.x, hit_t, tile.w, hit_b - hit_t), i));
                }
                vis_tiles.push((i, tile));
            }
            for (i, tile) in vis_tiles {
                let sc = &meta.scores[i];
                let tw = (tile.w - 16.0 * d).max(20.0);
                let cx = tile.x + tile.w * 0.5;
                let meta_sub = match (sc.rank, sc.votes) {
                    (Some(rk), Some(v)) => format!("#{rk} \u{b7} {}", AppState::fmt_compact_count(v)),
                    (Some(rk), None) => format!("#{rk}"),
                    (None, Some(v)) => AppState::fmt_compact_count(v),
                    (None, None) => String::new(),
                };
                let frac = (sc.score_x100 as f32 / 1000.0).clamp(0.0, 1.0);
                let score_txt = sc.display_score();
                let site_base = tile.y + 21.0 * d;
                let rcy = tile.y + 58.0 * d;
                let site_w = r.measure(&sc.site, sem, tw, sw).min(tw);
                r.text(gl, batch, &sc.site, cx - site_w * 0.5, site_base, sem, tw, sub, sw);
                draw_cached_rating_ring(gl, r, batch, cx, rcy, ring_dia, ring_stroke, frac, ring_track, accent);
                let inner_tw = (ring_dia - ring_stroke * 2.0 - 4.0 * d).max(16.0);
                let num_w = r.measure(&score_txt, score_em, inner_tw, scw).min(inner_tw);
                r.text(
                    gl,
                    batch,
                    &score_txt,
                    cx - num_w * 0.5,
                    label_baseline(rcy - ring_dia * 0.5, ring_dia, score_em),
                    score_em,
                    inner_tw,
                    ink,
                    scw,
                );
                if !meta_sub.is_empty() {
                    let sub_w = r.measure(&meta_sub, mem, tw, mw).min(tw);
                    r.text(gl, batch, &meta_sub, cx - sub_w * 0.5, tile.y + 102.0 * d, mem, tw, sub, mw);
                }
            }
        }
        y += grid_h + sec_gap;
    }

    // ---- Section 3 & 4: Synopsis & Details ----
    let mut facts: Vec<(&str, String)> = Vec::new();
    if !meta.format.is_empty() {
        facts.push((st.tr("Format"), meta.format.clone()));
    }
    if !meta.status.is_empty() {
        facts.push((st.tr("Status"), translate_status(st, &meta.status).to_string()));
    }
    if meta.total > 0 {
        let lbl = if anime { st.tr("Episodes") } else { st.tr("Chapters") };
        facts.push((lbl, meta.total.to_string()));
    }
    if !anime && meta.volumes > 0 {
        facts.push((st.tr("Volumes"), meta.volumes.to_string()));
    }
    if anime && meta.duration_mins > 0 {
        facts.push((st.tr("Duration"), format!("{} min", meta.duration_mins)));
    }
    if anime && !meta.season.is_empty() && meta.season.chars().any(|c| c.is_alphabetic()) {
        facts.push((st.tr("Season"), meta.season.clone()));
    } else if let Some(yr) = meta.start_year {
        facts.push((st.tr("Released"), yr.to_string()));
    }
    if !meta.studios.is_empty() {
        let lbl = if anime { st.tr("Studio") } else { st.tr("Creators") };
        facts.push((lbl, meta.studios.join(", ")));
    }
    if let Some(pop) = meta.popularity {
        facts.push((st.tr("Popularity"), AppState::fmt_compact_count(pop)));
    }
    if let Some(fav) = meta.favourites {
        facts.push((st.tr("Favourites"), AppState::fmt_compact_count(fav)));
    }

    let desc_text = if !meta.description.is_empty() {
        meta.description.clone()
    } else {
        st.detail_manga
            .as_ref()
            .map(|m| manga_core::model::plain_description(&m.description))
            .unwrap_or_default()
    };
    let clean_desc = desc_text.trim().replace('\n', " ");

    if pal.round {
        // Modern Editorial Sheet order: Synopsis right below Ratings (visible on initial screen),
        // followed by a grouped hairline Details card.
        if !clean_desc.is_empty() {
            if in_view(y, y + sec_head_step) {
                draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Synopsis"), None, false, clip);
            }
            y += sec_head_step;
            let (bem, bweight) = (pal.px(Role::Body, d), pal.weight(Role::Body));
            let wrap_w = inner_w - 32.0 * d;
            let wrap_key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                0x4D4F_4441_4C44u64.hash(&mut h);
                clean_desc.hash(&mut h);
                wrap_w.to_bits().hash(&mut h);
                bem.to_bits().hash(&mut h);
                h.finish()
            };
            let all_lines = match st.wrap_get(wrap_key) {
                Some(lines) => lines,
                None => st.wrap_put(wrap_key, wrap_lines(r, &clean_desc, bem, wrap_w, 30, bweight)),
            };
            let collapsed_cap = if f.hung { 5 } else { 4 };
            let max_show = if tm.desc_expanded { all_lines.len() } else { all_lines.len().min(collapsed_cap) };
            let folds = all_lines.len() > collapsed_cap;
            let lh = 21.0 * d;
            let pad_y = 15.0 * d;
            let extra_hint = if folds { 26.0 * d } else { 0.0 };
            let card_h = pad_y * 2.0 + max_show as f32 * lh + extra_hint;
            let card = Rect::new(x0, y, inner_w, card_h);
            if in_view(card.y, card.y + card.h) {
                draw_modal_tonal_card_clipped(batch, pal, d, card, tonal_card, clip);
                for (li, ln) in all_lines.iter().take(max_show).enumerate() {
                    let ly = card.y + pad_y + (li as f32 + 0.80) * lh;
                    if in_view(ly - lh, ly + 8.0 * d) {
                        r.text(gl, batch, ln, card.x + 16.0 * d, ly, bem, card.w - 32.0 * d, body_ink, bweight);
                    }
                }
                if folds {
                    let lbl = if tm.desc_expanded { st.tr("Show less") } else { st.tr("Show more") };
                    let mem = pal.px(Role::Meta, d);
                    r.text(gl, batch, lbl, card.x + 16.0 * d, card.y + card.h - 14.0 * d, mem, card.w - 32.0 * d, accent, pal.weight(Role::SectionLabel));
                }
            }
            if folds {
                desc_rect = Some(card);
            }
            y += card_h + sec_gap;
        }

        if !facts.is_empty() {
            if in_view(y, y + sec_head_step) {
                draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Details"), None, false, clip);
            }
            y += sec_head_step;
            let fcols: usize = if inner_w / d >= 500.0 { 3 } else { 2 };
            let frows = facts.len().div_ceil(fcols);
            let pad_x = 16.0 * d;
            let pad_y = 6.0 * d;
            let col_gap = 16.0 * d;
            let row_h = 54.0 * d;
            let card_h = pad_y * 2.0 + frows as f32 * row_h;
            let card = Rect::new(x0, y, inner_w, card_h);
            if in_view(card.y, card.y + card.h) {
                draw_modal_tonal_card_clipped(batch, pal, d, card, tonal_card, clip);
                // Crisp 1 dp inset horizontal hairlines between paired rows (flat UI_FAST_WGSL quads).
                for rw in 1..frows {
                    let div_y = (card.y + pad_y + rw as f32 * row_h).round();
                    if div_y >= clip.0 && div_y + d <= clip.1 {
                        batch.rect(Rect::new(card.x + pad_x, div_y, (card.w - 2.0 * pad_x).max(1.0), d), hairline, 0.0);
                    }
                }
                let col_w = (inner_w - pad_x * 2.0 - col_gap * (fcols as f32 - 1.0)) / fcols as f32;
                let (lem, vem) = (pal.px(Role::Badge, d), pal.px(Role::RowTitle, d));
                let (lw, vw) = (pal.weight(Role::Meta), pal.weight(Role::RowTitle));
                for (i, (lbl, val)) in facts.iter().enumerate() {
                    let (c, rw) = (i % fcols, i / fcols);
                    let fx = card.x + pad_x + c as f32 * (col_w + col_gap);
                    let fy = card.y + pad_y + rw as f32 * row_h + 7.0 * d;
                    if !in_view(fy, fy + 44.0 * d) {
                        continue;
                    }
                    r.text(gl, batch, lbl, fx, fy + 13.0 * d, lem, col_w, sub, lw);
                    r.text(gl, batch, val, fx, fy + 34.0 * d, vem, col_w, ink, vw);
                }
            }
            y += card_h + sec_gap;
        }
    } else if !facts.is_empty() || !meta.genres.is_empty() || !clean_desc.is_empty() {
        // Classic: preserve flat Details + Genres + Synopsis stack.
        if in_view(y, y + sec_head_step) {
            draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Details"), None, false, clip);
        }
        y += sec_head_step;

        if !facts.is_empty() {
            let fcols: usize = if inner_w / d >= 500.0 { 3 } else { 2 };
            let frows = facts.len().div_ceil(fcols);
            let pad_x = 16.0 * d;
            let pad_y = 14.0 * d;
            let col_gap = 16.0 * d;
            let row_pitch = 52.0 * d;
            let card_h = pad_y * 2.0 + (frows as f32 - 1.0) * row_pitch + 40.0 * d;
            let card = Rect::new(x0, y, inner_w, card_h);
            if in_view(card.y, card.y + card.h) {
                draw_modal_card_clipped(batch, pal, d, card, clip);
                let col_w = (inner_w - pad_x * 2.0 - col_gap * (fcols as f32 - 1.0)) / fcols as f32;
                let (lem, vem) = (pal.px(Role::Meta, d), pal.px(Role::RowTitle, d));
                let (lw, vw) = (pal.weight(Role::Meta), pal.weight(Role::RowTitle));
                for (i, (lbl, val)) in facts.iter().enumerate() {
                    let (c, rw) = (i % fcols, i / fcols);
                    let fx = card.x + pad_x + c as f32 * (col_w + col_gap);
                    let fy = card.y + pad_y + rw as f32 * row_pitch;
                    if !in_view(fy, fy + 44.0 * d) {
                        continue;
                    }
                    r.text(gl, batch, lbl, fx, fy + 13.0 * d, lem, col_w, sub, lw);
                    r.text(gl, batch, val, fx, fy + 35.0 * d, vem, col_w, ink, vw);
                }
            }
            y += card_h + 14.0 * d;
        }

        if !meta.genres.is_empty() {
            let (cem, cw_w) = (pal.px(Role::Chip, d), pal.weight(Role::Chip));
            let chip_h = 30.0 * d;
            let chip_gap = 8.0 * d;
            let mut cx = x0;
            let mut cy = y;
            let mut vis_chips: Vec<(Rect, &str)> = Vec::with_capacity(meta.genres.len());
            for g in &meta.genres {
                let gw = (r.measure(g, cem, inner_w, cw_w) + 24.0 * d).min(inner_w);
                if cx > x0 && cx + gw > x0 + inner_w + 0.5 {
                    cx = x0;
                    cy += chip_h + chip_gap;
                }
                let chip = Rect::new(cx, cy, gw, chip_h);
                if in_view(chip.y, chip.y + chip.h) {
                    draw_modal_pill_clipped(batch, pal, d, chip, Rgba::hex(pal.card), Some(Rgba::hex(pal.div)), clip);
                    vis_chips.push((chip, g.as_str()));
                }
                cx += gw + chip_gap;
            }
            for (chip, g) in vis_chips {
                r.text(gl, batch, g, chip.x + 12.0 * d, label_baseline(chip.y, chip.h, cem), cem, chip.w - 20.0 * d, ink, cw_w);
            }
            y = cy + chip_h + 14.0 * d;
        }

        if !clean_desc.is_empty() {
            let (bem, bweight) = (pal.px(Role::Body, d), pal.weight(Role::Body));
            let wrap_w = inner_w - 32.0 * d;
            let wrap_key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                0x4D4F_4441_4C44u64.hash(&mut h);
                clean_desc.hash(&mut h);
                wrap_w.to_bits().hash(&mut h);
                bem.to_bits().hash(&mut h);
                h.finish()
            };
            let all_lines = match st.wrap_get(wrap_key) {
                Some(lines) => lines,
                None => st.wrap_put(wrap_key, wrap_lines(r, &clean_desc, bem, wrap_w, 30, bweight)),
            };
            let max_show = if tm.desc_expanded { all_lines.len() } else { all_lines.len().min(5) };
            let folds = all_lines.len() > 5;
            let lh = 21.0 * d;
            let pad_y = 16.0 * d;
            let extra_hint = if folds { 28.0 * d } else { 0.0 };
            let card_h = pad_y * 2.0 + max_show as f32 * lh + extra_hint;
            let card = Rect::new(x0, y, inner_w, card_h);
            if in_view(card.y, card.y + card.h) {
                draw_modal_card_clipped(batch, pal, d, card, clip);
                for (li, ln) in all_lines.iter().take(max_show).enumerate() {
                    let ly = card.y + pad_y + (li as f32 + 0.80) * lh;
                    if in_view(ly - lh, ly + 8.0 * d) {
                        r.text(gl, batch, ln, card.x + 16.0 * d, ly, bem, card.w - 32.0 * d, sub, bweight);
                    }
                }
                if folds {
                    let lbl = if tm.desc_expanded { st.tr("Show less") } else { st.tr("Show more") };
                    let mem = pal.px(Role::Meta, d);
                    r.text(gl, batch, lbl, card.x + 16.0 * d, card.y + card.h - 15.0 * d, mem, card.w - 32.0 * d, accent, pal.weight(Role::SectionLabel));
                }
            }
            if folds {
                desc_rect = Some(card);
            }
            y += card_h + sec_gap;
        } else {
            y += 10.0 * d;
        }
    }

    // ---- Section 5: Characters carousel ----
    if !meta.characters.is_empty() {
        let count_s = meta.characters.len().to_string();
        if in_view(y, y + sec_head_step) {
            draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Characters"), Some(&count_s), false, clip);
        }
        y += sec_head_step;
        let strip_h = (MODAL_CHAR_IMG_H_DP + MODAL_CHAR_TEXT_H_DP) * d;
        let strip = Rect::new(x0, y, inner_w, strip_h);
        char_rect = Some(strip);
        if in_view(strip.y, strip.y + strip.h) {
            let cards: Vec<ModalCarouselCard> = meta
                .characters
                .iter()
                .map(|c| {
                    let role_lbl = match c.role.as_str() {
                        "Main" => st.tr("Main"),
                        "Supporting" => st.tr("Supporting"),
                        other => other,
                    };
                    let (badge, note) = if !c.voice_actor.is_empty() {
                        (if role_lbl.is_empty() { None } else { Some(role_lbl.to_string()) }, c.voice_actor.clone())
                    } else {
                        (None, role_lbl.to_string())
                    };
                    ModalCarouselCard {
                        key: format!("char:{}", c.anilist_id),
                        url: c.image_url.clone(),
                        title: c.name.clone(),
                        note,
                        badge,
                    }
                })
                .collect();
            draw_modal_carousel(
                gl,
                r,
                batch,
                pal,
                d,
                strip,
                clip,
                MODAL_CHAR_CARD_W_DP,
                MODAL_CHAR_IMG_H_DP,
                MODAL_CHAR_GAP_DP,
                &cards,
                tm.char_scroll,
                &mut asks,
            );
        }
        y += strip_h + sec_gap;
    }

    // ---- Section 6: Related carousel ----
    if !meta.relations.is_empty() {
        let count_s = meta.relations.len().to_string();
        if in_view(y, y + sec_head_step) {
            draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Related"), Some(&count_s), false, clip);
        }
        y += sec_head_step;
        let strip_h = (DETAIL_CAROUSEL_COVER_H_DP + DETAIL_CAROUSEL_TEXT_H_DP) * d;
        let strip = Rect::new(x0, y, inner_w, strip_h);
        rel_rect = Some(strip);
        if in_view(strip.y, strip.y + strip.h) {
            let cards: Vec<ModalCarouselCard> = meta
                .relations
                .iter()
                .map(|rel| ModalCarouselCard {
                    key: format!("rel:{}", rel.anilist_id),
                    url: rel.cover_url.clone(),
                    title: rel.title.clone(),
                    note: rel.relation.clone(),
                    badge: None,
                })
                .collect();
            draw_modal_carousel(
                gl,
                r,
                batch,
                pal,
                d,
                strip,
                clip,
                DETAIL_CAROUSEL_CARD_W_DP,
                DETAIL_CAROUSEL_COVER_H_DP,
                DETAIL_CAROUSEL_GAP_DP,
                &cards,
                tm.rel_scroll,
                &mut asks,
            );
        }
        y += strip_h + sec_gap;
    }

    // ---- Section 7: Recommendations carousel ----
    if !meta.recommendations.is_empty() {
        let count_s = meta.recommendations.len().to_string();
        if in_view(y, y + sec_head_step) {
            draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Recommendations"), Some(&count_s), false, clip);
        }
        y += sec_head_step;
        let strip_h = (DETAIL_CAROUSEL_COVER_H_DP + DETAIL_CAROUSEL_TEXT_H_DP) * d;
        let strip = Rect::new(x0, y, inner_w, strip_h);
        rec_rect = Some(strip);
        if in_view(strip.y, strip.y + strip.h) {
            let cards: Vec<ModalCarouselCard> = meta
                .recommendations
                .iter()
                .map(|rec| {
                    let sub_txt = rec
                        .score
                        .filter(|s| *s > 0)
                        .map(|s| format!("\u{2605} {:.1}", s as f32 / 10.0))
                        .unwrap_or_default();
                    ModalCarouselCard {
                        key: format!("rec:{}", rec.anilist_id),
                        url: rec.cover_url.clone(),
                        title: rec.title.clone(),
                        note: sub_txt,
                        badge: None,
                    }
                })
                .collect();
            draw_modal_carousel(
                gl,
                r,
                batch,
                pal,
                d,
                strip,
                clip,
                DETAIL_CAROUSEL_CARD_W_DP,
                DETAIL_CAROUSEL_COVER_H_DP,
                DETAIL_CAROUSEL_GAP_DP,
                &cards,
                tm.rec_scroll,
                &mut asks,
            );
        }
        y += strip_h + sec_gap;
    }

    // Generous bottom breathing padding so the final carousel captions never touch the screen bottom.
    let total_h = (y - content_start_y) + 20.0 * d;
    let max_scroll = (total_h - body.h).max(0.0);

    batch.clip_y(body_from, clip.0, clip.1);
    collapse_hidden(batch, body_from);

    // Subtle bottom fade when more content lies below, inset to `[x0, x0 + inner_w]` so it stays
    // strictly inside the modal's bottom rounded corner curves on both Light and Dark themes.
    if max_scroll > 1.0 && tm.scroll_y < max_scroll - 1.0 {
        let fade_h = (16.0 * d).min(body.h * 0.25);
        batch.fade_y(Rect::new(x0, clip.1 - fade_h, inner_w, fade_h), Rgba::hex(panel_bg), false);
    }

    if let Some(m) = st.title_info_modal.as_mut() {
        m.max_scroll = max_scroll;
        if m.scroll_y > max_scroll {
            m.scroll_y = max_scroll;
        }
        if m.score_scroll > max_score_scroll {
            m.score_scroll = max_score_scroll;
        }
        m.score_rect = score_rect;
        m.score_hits = score_hits;
        m.char_rect = char_rect;
        m.rel_rect = rel_rect;
        m.rec_rect = rec_rect;
        m.desc_rect = desc_rect;
        m.retry_rect = retry_rect;
    }
    for (sid, k, u) in asks {
        st.request_cover_if_needed(sid, &k, &u);
    }
}

fn translate_status<'a>(st: &'a AppState, s: &'a str) -> &'a str {
    match s {
        "Releasing" => st.tr("Releasing"),
        "Finished" => st.tr("Finished"),
        "Upcoming" | "Not yet released" => st.tr("Not yet released"),
        "Hiatus" => st.tr("Hiatus"),
        "Cancelled" => st.tr("Cancelled"),
        other => other,
    }
}

/// Inner card radius inside the Title Info modal (concentric with the 28 dp sheet/dialog rim,
/// preventing bulbous 26 dp outer-card curves from colliding with tile labels).
const MODAL_CARD_R_DP: f32 = 16.0;

/// Pre-blends `over` at `alpha` onto opaque `base`, returning an opaque sRGB colour.
fn blend_rgb(base: u32, over: u32, alpha: f32) -> Rgba {
    let a = alpha.clamp(0.0, 1.0);
    let mix = |sh: u32| {
        let b = ((base >> sh) & 0xFF) as f32 / 255.0;
        let o = ((over >> sh) & 0xFF) as f32 / 255.0;
        b * (1.0 - a) + o * a
    };
    Rgba([mix(16), mix(8), mix(0), 1.0])
}

/// Fast split-cap opaque bottom sheet frame for mobile Modern: only the 56 dp top & bottom rounded
/// corner caps run `UI_SHAPE_WGSL`; the huge interior runs as a flat `radius = 0` `UI_FAST_WGSL`
/// quad instead of 5M+ pixels of `UI_GLASS_FLAT_WGSL` + `batch.glow` + full-area `batch.outline`.
fn draw_fast_sheet_frame(batch: &mut Batch, pal: &Palette, d: f32, panel: Rect) {
    let dark = glass::is_dark(pal);
    let fill = Rgba::hex(pal.glass);
    let rim = if dark {
        blend_rgb(pal.glass, 0xFFFFFF, 0.16)
    } else {
        blend_rgb(pal.glass, 0x000000, 0.06)
    };
    let r = (gp::SHEET_R_DP * d).min(panel.w * 0.5).min(panel.h * 0.5);
    let cap_h = (r * 2.0).ceil();
    if panel.h <= cap_h * 2.0 + 2.0 || r <= 0.5 {
        batch.rect(panel, rim, r);
        if panel.w > 2.0 * d && panel.h > 2.0 * d {
            batch.rect(
                Rect::new(panel.x + d, panel.y + d, panel.w - 2.0 * d, panel.h - 2.0 * d),
                fill,
                (r - d).max(0.0),
            );
        }
    } else {
        let mid_y0 = (panel.y + cap_h).round();
        let mid_y1 = (panel.y + panel.h - cap_h).round();
        let top_h = mid_y0 - panel.y;
        batch.rect_tb(Rect::new(panel.x, panel.y, panel.w, top_h), rim, r, 0.0);
        batch.rect_tb(
            Rect::new(panel.x + d, panel.y + d, (panel.w - 2.0 * d).max(1.0), (top_h - d).max(1.0)),
            fill,
            (r - d).max(0.0),
            0.0,
        );
        let mid_h = mid_y1 - mid_y0;
        if mid_h > 0.0 {
            batch.rect(Rect::new(panel.x + d, mid_y0, (panel.w - 2.0 * d).max(1.0), mid_h), fill, 0.0);
            batch.rect(Rect::new(panel.x, mid_y0, d, mid_h), rim, 0.0);
            batch.rect(Rect::new(panel.x + panel.w - d, mid_y0, d, mid_h), rim, 0.0);
        }
        let bot_h = panel.y + panel.h - mid_y1;
        batch.rect_tb(Rect::new(panel.x, mid_y1, panel.w, bot_h), rim, 0.0, r);
        batch.rect_tb(
            Rect::new(panel.x + d, mid_y1, (panel.w - 2.0 * d).max(1.0), (bot_h - d).max(1.0)),
            fill,
            0.0,
            (r - d).max(0.0),
        );
    }
    batch.rect(gp::sheet_grab(panel, d), Rgba::hex(pal.off).with_alpha(pal.off_alpha), 2.5 * d);
}

/// Cached circular progress bar (track + clockwise round-capped arc from 12 o'clock) in the R8
/// glyph atlas: 2 GPU quads total with analytical sub-pixel antialiasing and zero segment seams.
#[allow(clippy::too_many_arguments)]
fn draw_cached_rating_ring(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    cx: f32,
    cy: f32,
    diameter: f32,
    stroke: f32,
    frac: f32,
    track_col: Rgba,
    arc_col: Rgba,
) {
    let d_px = diameter.round().max(16.0) as u32;
    let box_px = d_px + 4;
    let half = box_px as f32 * 0.5;
    let half_s = (stroke * 0.5).max(1.0);
    let r_mid = (d_px as f32 * 0.5 - half_s).max(2.0);
    let x = (cx - half).round();
    let y = (cy - half).round();
    let stroke_q = (stroke * 10.0).round() as u64;

    // 1. Full 360-degree track ring.
    let track_key = 0x5241_5445_5452_0000u64 ^ (stroke_q << 16);
    if !r.mask(gl, batch, track_key, box_px, box_px, x, y, track_col, || {
        let mut out = vec![0u8; (box_px * box_px) as usize];
        for py in 0..box_px {
            let dy = py as f32 + 0.5 - half;
            for px in 0..box_px {
                let dx = px as f32 + 0.5 - half;
                let dist = (dx.hypot(dy) - r_mid).abs();
                let cov = (0.5 + half_s - dist).clamp(0.0, 1.0);
                out[(py * box_px + px) as usize] = (cov * 255.0 + 0.5) as u8;
            }
        }
        out
    }) {
        batch.outline(Rect::new(cx - diameter * 0.5, cy - diameter * 0.5, diameter, diameter), track_col, diameter * 0.5, stroke);
    }

    // 2. Clockwise progress arc starting at 12 o'clock with rounded end-caps.
    let pct = (frac.clamp(0.0, 1.0) * 100.0).round() as u32;
    if pct == 0 {
        return;
    }
    let arc_frac = (pct as f32 / 100.0).clamp(0.0, 1.0);
    let arc_key = 0x5241_5445_4152_0000u64 ^ (stroke_q << 16) ^ (pct as u64);
    if !r.mask(gl, batch, arc_key, box_px, box_px, x, y, arc_col, || {
        let mut out = vec![0u8; (box_px * box_px) as usize];
        let full = pct >= 100;
        let sweep = arc_frac * std::f32::consts::TAU;
        let end_a = sweep - std::f32::consts::FRAC_PI_2;
        let (sx, sy) = (0.0f32, -r_mid);
        let (ex, ey) = (r_mid * end_a.cos(), r_mid * end_a.sin());
        for py in 0..box_px {
            let dy = py as f32 + 0.5 - half;
            for px in 0..box_px {
                let dx = px as f32 + 0.5 - half;
                let dist = if full {
                    (dx.hypot(dy) - r_mid).abs()
                } else {
                    let mut theta = dy.atan2(dx) + std::f32::consts::FRAC_PI_2;
                    if theta < 0.0 {
                        theta += std::f32::consts::TAU;
                    }
                    if theta <= sweep {
                        (dx.hypot(dy) - r_mid).abs()
                    } else {
                        (dx - sx).hypot(dy - sy).min((dx - ex).hypot(dy - ey))
                    }
                };
                let cov = (0.5 + half_s - dist).clamp(0.0, 1.0);
                out[(py * box_px + px) as usize] = (cov * 255.0 + 0.5) as u8;
            }
        }
        out
    }) {
        // Fallback if glyph atlas couldn't fit the mask.
        let steps = ((pct as f32 * 0.36).ceil() as usize).max(4);
        let sweep = arc_frac * std::f32::consts::TAU;
        for s in 0..steps {
            let a0 = -std::f32::consts::FRAC_PI_2 + sweep * (s as f32 / steps as f32);
            let a1 = -std::f32::consts::FRAC_PI_2 + sweep * ((s + 1) as f32 / steps as f32);
            batch.stroke(cx + r_mid * a0.cos(), cy + r_mid * a0.sin(), cx + r_mid * a1.cos(), cy + r_mid * a1.sin(), stroke, arc_col);
        }
    }
}

/// Cached 1-quad close (X) icon in the R8 glyph atlas (replaces ~40 overlapping SDF stroke circles).
fn draw_cached_cross(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let s_px = (20.0 * d).round().max(8.0) as u32;
    let box_px = s_px + 4;
    let key = 0x4D4F_4441_4C58_0001u64;
    let x = (cx - box_px as f32 * 0.5).round();
    let y = (cy - box_px as f32 * 0.5).round();
    if !r.mask(gl, batch, key, box_px, box_px, x, y, col, || {
        let half = box_px as f32 * 0.5;
        let k = s_px as f32 / 24.0;
        let arm = 6.0 * k;
        let rad = (1.9 * k) * 0.5;
        let mut out = vec![0u8; (box_px * box_px) as usize];
        let seg_dist = |px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32| -> f32 {
            let (vx, vy) = (bx - ax, by - ay);
            let t = (((px - ax) * vx + (py - ay) * vy) / (vx * vx + vy * vy).max(1e-6)).clamp(0.0, 1.0);
            ((px - (ax + vx * t)).powi(2) + (py - (ay + vy * t)).powi(2)).sqrt()
        };
        for py in 0..box_px {
            let fy = py as f32 + 0.5;
            for px in 0..box_px {
                let fx = px as f32 + 0.5;
                let d1 = seg_dist(fx, fy, half - arm, half - arm, half + arm, half + arm);
                let d2 = seg_dist(fx, fy, half + arm, half - arm, half - arm, half + arm);
                let cov = (0.5 + rad - d1.min(d2)).clamp(0.0, 1.0);
                out[(py * box_px + px) as usize] = (cov * 255.0 + 0.5) as u8;
            }
        }
        out
    }) {
        let arm = 6.0 * (20.0 * d / 24.0);
        let w = 1.9 * (20.0 * d / 24.0);
        batch.stroke(cx - arm, cy - arm, cx + arm, cy + arm, w, col);
        batch.stroke(cx + arm, cy - arm, cx - arm, cy + arm, w, col);
    }
}

/// Collapses zero-alpha clipped instances to 0x0 quads so the GPU drops them in vertex shading.
fn collapse_hidden(batch: &mut Batch, from: usize) {
    let to = batch.len();
    batch.map_range(from, to, |mut i| {
        if i.color[3] <= 0.0001 {
            i.rect = [0.0; 4];
        }
        i
    });
}

/// Clips flat shapes and glyphs drawn since `from` strictly to horizontal bounds `[x0, x1]`.
fn clip_batch_x(batch: &mut Batch, from: usize, x0: f32, x1: f32) {
    let to = batch.len();
    batch.map_range(from, to, |mut i| {
        let (left, w) = (i.rect[0], i.rect[2]);
        if w <= 0.0 {
            return i;
        }
        let a = left.max(x0);
        let b = (left + w).min(x1);
        if b - a <= 0.0 {
            i.color = [0.0; 4];
            i.rect = [0.0; 4];
            return i;
        }
        if (b - a - w).abs() < 0.001 {
            return i;
        }
        if i.params[3] == manga_draw::batch::KIND_GLYPH {
            let (u0, u1) = (i.uv[0], i.uv[2]);
            i.uv[0] = u0 + (u1 - u0) * (a - left) / w;
            i.uv[2] = u0 + (u1 - u0) * (b - left) / w;
            i.rect[0] = a;
            i.rect[2] = b - a;
        } else if i.params[3] == manga_draw::batch::KIND_SHAPE && i.params[0] <= 0.5 {
            i.rect[0] = a;
            i.rect[2] = b - a;
        } else if b - a < w * 0.5 {
            i.color = [0.0; 4];
            i.rect = [0.0; 4];
        }
        i
    });
}

/// Draws a borderless elevated tonal card strictly inside vertical bounds `clip = (top, bottom)`:
/// single-pass opaque fill with split-cap `UI_FAST_WGSL` middle (half the SDF work of bordered cards).
fn draw_modal_tonal_card_clipped(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, fill: Rgba, clip: (f32, f32)) {
    let vis_top = rect.y.max(clip.0);
    let vis_bot = (rect.y + rect.h).min(clip.1);
    if vis_bot <= vis_top {
        return;
    }
    let clip_top = rect.y < clip.0 - 0.1;
    let clip_bot = rect.y + rect.h > clip.1 + 0.1;
    let vis = Rect::new(rect.x, vis_top, rect.w, vis_bot - vis_top);
    if !pal.round || pal.square || (clip_top && clip_bot) {
        batch.rect(vis, fill, 0.0);
        return;
    }
    let r = (MODAL_CARD_R_DP * d).min(rect.w * 0.5).min(rect.h * 0.5);
    let cap_h = (r * 2.0).ceil();
    if !clip_top && !clip_bot && rect.h <= cap_h * 2.0 + 48.0 * d {
        batch.rect(vis, fill, r);
        return;
    }
    if vis.h <= cap_h + 2.0 {
        let rt = if clip_top { 0.0 } else { r.min(vis.h * 0.5) };
        let rb = if clip_bot { 0.0 } else { r.min(vis.h * 0.5) };
        batch.rect_tb(vis, fill, rt, rb);
        return;
    }
    let mid_y0 = if !clip_top {
        let cap_end = (rect.y + cap_h).round().min(vis_bot);
        let ch = cap_end - rect.y;
        batch.rect_tb(Rect::new(rect.x, rect.y, rect.w, ch), fill, r.min(ch * 0.5), 0.0);
        cap_end
    } else {
        vis_top
    };
    let mid_y1 = if !clip_bot {
        (rect.y + rect.h - cap_h).round().max(mid_y0)
    } else {
        vis_bot
    };
    if mid_y1 > mid_y0 + 0.1 {
        batch.rect(Rect::new(rect.x, mid_y0, rect.w, mid_y1 - mid_y0), fill, 0.0);
    }
    if !clip_bot && vis_bot > mid_y1 + 0.1 {
        let ch = vis_bot - mid_y1;
        batch.rect_tb(Rect::new(rect.x, mid_y1, rect.w, ch), fill, 0.0, r.min(ch * 0.5));
    }
}

/// Draws a card strictly inside vertical bounds `clip = (top, bottom)` with intact borders on every
/// unclipped edge (never dropping top/bottom borders when the opposite end scrolls offscreen), and
/// splits tall cards into narrow SDF corner caps + a flat `UI_FAST_WGSL` middle.
fn draw_modal_card_clipped(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, clip: (f32, f32)) {
    let vis_top = rect.y.max(clip.0);
    let vis_bot = (rect.y + rect.h).min(clip.1);
    if vis_bot <= vis_top {
        return;
    }
    let clip_top = rect.y < clip.0 - 0.1;
    let clip_bot = rect.y + rect.h > clip.1 + 0.1;
    let vis = Rect::new(rect.x, vis_top, rect.w, vis_bot - vis_top);
    let fill = Rgba::hex(if pal.round { pal.card } else { pal.surface_lo });
    let div = Rgba::hex(pal.div);
    if !pal.round {
        batch.rect(vis, fill, 0.0);
        batch.rect(Rect::new(vis.x, vis.y, d, vis.h), div, 0.0);
        batch.rect(Rect::new(vis.x + vis.w - d, vis.y, d, vis.h), div, 0.0);
        if !clip_top {
            batch.rect(Rect::new(vis.x, vis.y, vis.w, d), div, 0.0);
        }
        if !clip_bot {
            batch.rect(Rect::new(vis.x, vis.y + vis.h - d, vis.w, d), div, 0.0);
        }
        return;
    }

    let r = (MODAL_CARD_R_DP * d).min(rect.w * 0.5).min(rect.h * 0.5);
    let cap_h = (r * 2.0).ceil();
    let in_w = (rect.w - 2.0 * d).max(0.0);
    // In Modern, modal cards sit on the opaque `pal.glass` sheet; matching the cap interior to
    // `pal.glass` lets tall card middles skip the huge interior fill completely (drawing only 1 dp
    // left/right hairline borders) and unclipped compact tiles use a single outline pass.
    let sheet_fill = Rgba::hex(pal.glass);

    // Both top and bottom clipped: zero interior overdraw, only 1 dp left/right borders on UI_FAST_WGSL.
    if clip_top && clip_bot {
        batch.rect(Rect::new(vis.x, vis.y, d, vis.h), div, 0.0);
        batch.rect(Rect::new(vis.x + vis.w - d, vis.y, d, vis.h), div, 0.0);
        return;
    }

    // Compact fully-visible card (e.g. 78 dp rating tiles): single outline pass (50% less SDF work).
    if !clip_top && !clip_bot && rect.h <= 110.0 * d {
        batch.outline(vis, div, r, d);
        return;
    }

    // Compact partially-clipped card (e.g. half-visible rating tile): keep the unclipped rounded border intact.
    if vis.h <= cap_h + 2.0 {
        let rt = if clip_top { 0.0 } else { r.min(vis.h * 0.5) };
        let rb = if clip_bot { 0.0 } else { r.min(vis.h * 0.5) };
        batch.rect_tb(vis, div, rt, rb);
        let top_in = if clip_top { 0.0 } else { d };
        let bot_in = if clip_bot { 0.0 } else { d };
        let in_h = vis.h - top_in - bot_in;
        if in_w > 0.0 && in_h > 0.5 {
            batch.rect_tb(
                Rect::new(vis.x + d, vis.y + top_in, in_w, in_h),
                sheet_fill,
                (rt - d).max(0.0),
                (rb - d).max(0.0),
            );
        }
        return;
    }

    // Tall card (Details, Synopsis) or tall partially-clipped card:
    // Top cap (if !clip_top) + border-only UI_FAST_WGSL middle + bottom cap (if !clip_bot).
    let mid_y0 = if !clip_top {
        let cap_end = (rect.y + cap_h).round().min(vis_bot);
        let ch = cap_end - rect.y;
        let rt = r.min(ch * 0.5);
        batch.rect_tb(Rect::new(rect.x, rect.y, rect.w, ch), div, rt, 0.0);
        if in_w > 0.0 && ch > d {
            batch.rect_tb(Rect::new(rect.x + d, rect.y + d, in_w, ch - d), sheet_fill, (rt - d).max(0.0), 0.0);
        }
        cap_end
    } else {
        vis_top
    };

    let mid_y1 = if !clip_bot {
        (rect.y + rect.h - cap_h).round().max(mid_y0)
    } else {
        vis_bot
    };

    if mid_y1 > mid_y0 + 0.1 {
        let mh = mid_y1 - mid_y0;
        batch.rect(Rect::new(rect.x, mid_y0, d, mh), div, 0.0);
        batch.rect(Rect::new(rect.x + rect.w - d, mid_y0, d, mh), div, 0.0);
    }

    if !clip_bot && vis_bot > mid_y1 + 0.1 {
        let ch = vis_bot - mid_y1;
        let rb = r.min(ch * 0.5);
        batch.rect_tb(Rect::new(rect.x, mid_y1, rect.w, ch), div, 0.0, rb);
        if in_w > 0.0 && ch > d {
            batch.rect_tb(Rect::new(rect.x + d, mid_y1, in_w, ch - d), sheet_fill, 0.0, (rb - d).max(0.0));
        }
    }
}

/// Draws a pill/chip strictly inside vertical bounds `clip = (top, bottom)` with intact borders.
fn draw_modal_pill_clipped(
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    rect: Rect,
    fill: Rgba,
    border: Option<Rgba>,
    clip: (f32, f32),
) {
    draw_modal_pill_clipped_2d(batch, pal, d, rect, fill, border, None, clip);
}

/// Draws a pill/chip strictly inside optional horizontal bounds `clip_x` and vertical bounds `clip_y`.
#[allow(clippy::too_many_arguments)]
fn draw_modal_pill_clipped_2d(
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    rect: Rect,
    fill: Rgba,
    border: Option<Rgba>,
    clip_x: Option<(f32, f32)>,
    clip_y: (f32, f32),
) {
    let (vis_left, vis_right, clip_x_any) = match clip_x {
        Some((x0, x1)) => {
            let l = rect.x.max(x0);
            let r = (rect.x + rect.w).min(x1);
            (l, r, rect.x < x0 - 0.1 || rect.x + rect.w > x1 + 0.1)
        }
        None => (rect.x, rect.x + rect.w, false),
    };
    let vis_top = rect.y.max(clip_y.0);
    let vis_bot = (rect.y + rect.h).min(clip_y.1);
    if vis_right <= vis_left || vis_bot <= vis_top {
        return;
    }
    let clip_top = rect.y < clip_y.0 - 0.1;
    let clip_bot = rect.y + rect.h > clip_y.1 + 0.1;
    let vis = Rect::new(vis_left, vis_top, vis_right - vis_left, vis_bot - vis_top);
    if clip_x_any || !pal.round {
        if let Some(bc) = border {
            batch.rect(vis, bc, 0.0);
            let top_in = if clip_top { 0.0 } else { d };
            let bot_in = if clip_bot { 0.0 } else { d };
            let left_in = if clip_x.is_some_and(|(x0, _)| rect.x < x0 - 0.1) { 0.0 } else { d };
            let right_in = if clip_x.is_some_and(|(_, x1)| rect.x + rect.w > x1 + 0.1) { 0.0 } else { d };
            let (iw, ih) = (vis.w - left_in - right_in, vis.h - top_in - bot_in);
            if iw > 0.5 && ih > 0.5 {
                batch.rect(Rect::new(vis.x + left_in, vis.y + top_in, iw, ih), fill, 0.0);
            }
        } else {
            batch.rect(vis, fill, 0.0);
        }
        return;
    }
    let r = (rect.h * 0.5).min(vis.w * 0.5).min(vis.h * 0.5);
    let rt = if clip_top { 0.0 } else { r };
    let rb = if clip_bot { 0.0 } else { r };
    if let Some(bc) = border {
        if !clip_top && !clip_bot {
            // Single outline pass when resting on the modal sheet (50% less SDF work on genre chips).
            batch.outline(vis, bc, r, d);
        } else {
            batch.rect_tb(vis, bc, rt, rb);
            let top_in = if clip_top { 0.0 } else { d };
            let bot_in = if clip_bot { 0.0 } else { d };
            let (iw, ih) = (vis.w - 2.0 * d, vis.h - top_in - bot_in);
            if iw > 0.5 && ih > 0.5 {
                batch.rect_tb(Rect::new(vis.x + d, vis.y + top_in, iw, ih), Rgba::hex(pal.glass), (rt - d).max(0.0), (rb - d).max(0.0));
            }
        }
    } else if !clip_top && !clip_bot {
        batch.rect(vis, fill, r);
    } else {
        batch.rect_tb(vis, fill, rt, rb);
    }
}

/// Draws an atlas image clipped to optional horizontal bounds `clip_x` and vertical bounds `clip_y`
/// with proportional UV cropping on both axes.
#[allow(clippy::too_many_arguments)]
fn draw_clipped_image_2d(
    batch: &mut Batch,
    rect: Rect,
    uv: [f32; 4],
    rad: f32,
    opacity: f32,
    clip_x: Option<(f32, f32)>,
    clip_y: (f32, f32),
) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let (vis_left, vis_right, clipped_x) = match clip_x {
        Some((x0, x1)) => {
            let l = rect.x.max(x0);
            let r = (rect.x + rect.w).min(x1);
            (l, r, rect.x < x0 - 0.1 || rect.x + rect.w > x1 + 0.1)
        }
        None => (rect.x, rect.x + rect.w, false),
    };
    let vis_top = rect.y.max(clip_y.0);
    let vis_bot = (rect.y + rect.h).min(clip_y.1);
    if vis_right <= vis_left || vis_bot <= vis_top {
        return;
    }
    let clipped_y = rect.y < clip_y.0 - 0.1 || rect.y + rect.h > clip_y.1 + 0.1;
    let (u0, v0, u1, v1) = (uv[0], uv[1], uv[2], uv[3]);
    let nu0 = u0 + (u1 - u0) * (vis_left - rect.x) / rect.w;
    let nu1 = u0 + (u1 - u0) * (vis_right - rect.x) / rect.w;
    let nv0 = v0 + (v1 - v0) * (vis_top - rect.y) / rect.h;
    let nv1 = v0 + (v1 - v0) * (vis_bot - rect.y) / rect.h;
    let vis = Rect::new(vis_left, vis_top, vis_right - vis_left, vis_bot - vis_top);
    let r = if clipped_x || clipped_y { 0.0 } else { rad.min(vis.w * 0.5).min(vis.h * 0.5) };
    batch.image(vis, [nu0, nv0, nu1, nv1], r, opacity);
}

/// Like `draw_clipped_image_2d`, applying exact CSS `object-fit: cover` UV cropping from a packed
/// atlas tile whose natural aspect ratio is `src_aspect` (`width / height`) to `rect`'s aspect ratio.
#[allow(clippy::too_many_arguments)]
fn draw_clipped_image_cover_2d(
    batch: &mut Batch,
    rect: Rect,
    uv: [f32; 4],
    src_aspect: f32,
    rad: f32,
    opacity: f32,
    clip_x: Option<(f32, f32)>,
    clip_y: (f32, f32),
) {
    if rect.w <= 0.0 || rect.h <= 0.0 || src_aspect <= 0.0 {
        return;
    }
    let dst_aspect = rect.w / rect.h;
    let (mut u0, mut v0, mut u1, mut v1) = (uv[0], uv[1], uv[2], uv[3]);
    if src_aspect > dst_aspect {
        let keep = (dst_aspect / src_aspect).clamp(0.05, 1.0);
        let du = (u1 - u0) * (1.0 - keep) * 0.5;
        u0 += du;
        u1 -= du;
    } else if dst_aspect > src_aspect {
        let keep = (src_aspect / dst_aspect).clamp(0.05, 1.0);
        let dv = (v1 - v0) * (1.0 - keep) * 0.5;
        v0 += dv;
        v1 -= dv;
    }
    draw_clipped_image_2d(batch, rect, [u0, v0, u1, v1], rad, opacity, clip_x, clip_y);
}

fn draw_clipped_image_cover(
    batch: &mut Batch,
    rect: Rect,
    uv: [f32; 4],
    src_aspect: f32,
    rad: f32,
    opacity: f32,
    clip: (f32, f32),
) {
    draw_clipped_image_cover_2d(batch, rect, uv, src_aspect, rad, opacity, None, clip);
}

/// Draws a cover/portrait thumbnail strictly clipped to optional horizontal bounds `clip_x` and
/// vertical bounds `clip_y`, preserving natural `1 : 1.48` cover proportions via center-crop.
#[allow(clippy::too_many_arguments)]
fn draw_clipped_cover_thumb_2d(
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    rect: Rect,
    rad: f32,
    key: &str,
    clip_x: Option<(f32, f32)>,
    clip_y: (f32, f32),
) -> bool {
    let (vis_left, vis_right, clipped_x) = match clip_x {
        Some((x0, x1)) => {
            let l = rect.x.max(x0);
            let r = (rect.x + rect.w).min(x1);
            (l, r, rect.x < x0 - 0.1 || rect.x + rect.w > x1 + 0.1)
        }
        None => (rect.x, rect.x + rect.w, false),
    };
    let vis_top = rect.y.max(clip_y.0);
    let vis_bot = (rect.y + rect.h).min(clip_y.1);
    let rad = if pal.square || !pal.round { 0.0 } else { rad };
    if let Some(uv) = r.icon_uv(key) {
        if vis_right > vis_left && vis_bot > vis_top {
            draw_clipped_image_cover_2d(batch, rect, uv, 1.0 / 1.48, rad, 1.0, clip_x, clip_y);
        }
        return true;
    }
    if vis_right > vis_left && vis_bot > vis_top {
        let clip_top = rect.y < clip_y.0 - 0.1;
        let clip_bot = rect.y + rect.h > clip_y.1 + 0.1;
        let vis = Rect::new(vis_left, vis_top, vis_right - vis_left, vis_bot - vis_top);
        if clipped_x {
            batch.rect(vis, Rgba::hex(pal.placeholder), 0.0);
        } else {
            let rr = rad.min(vis.w * 0.5).min(vis.h * 0.5);
            if !clip_top && !clip_bot {
                batch.rect(vis, Rgba::hex(pal.placeholder), rr);
                crate::parts::draw_book_mark(batch, pal, rect);
            } else {
                let rt = if clip_top { 0.0 } else { rr };
                let rb = if clip_bot { 0.0 } else { rr };
                batch.rect_tb(vis, Rgba::hex(pal.placeholder), rt, rb);
            }
        }
    }
    false
}

fn draw_clipped_cover_thumb(
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    rect: Rect,
    rad: f32,
    key: &str,
    clip: (f32, f32),
) -> bool {
    draw_clipped_cover_thumb_2d(r, batch, pal, rect, rad, key, None, clip)
}

#[allow(clippy::too_many_arguments)]
fn draw_modal_section_heading(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    x0: f32,
    y: f32,
    inner_w: f32,
    label: &str,
    count: Option<&str>,
    spinning: bool,
    clip: (f32, f32),
) {
    let d = st.density;
    let em = pal.px(Role::SectionLabel, d);
    let w = if pal.round { pal.weight(Role::Heading) } else { pal.weight(Role::SectionLabel) };
    let head_col = if pal.round { Rgba::hex(pal.text) } else { Rgba::hex(pal.sub) };
    let base_y = label_baseline(y, gp::LABEL_H_DP * d, em);
    let count_room = if count.is_some() { 48.0 * d } else { 28.0 * d };
    r.text(gl, batch, label, x0 + 2.0 * d, base_y, em, (inner_w - count_room).max(40.0), head_col, w);
    if spinning && y >= clip.0 && y + gp::LABEL_H_DP * d <= clip.1 {
        let lw = r.measure(label, em, inner_w - count_room, w);
        let ph = st.spin_phase();
        draw_spinner(batch, pal, &mut st.indicator_drawn, ph, x0 + lw + 18.0 * d, y + gp::LABEL_H_DP * 0.5 * d, 14.0 * d);
    }
    if let Some(cnt) = count.filter(|c| !c.is_empty() && pal.round) {
        let cem = pal.px(Role::Meta, d);
        let cw = pal.weight(Role::Meta);
        let c_w = r.measure(cnt, cem, 44.0 * d, cw).min(44.0 * d);
        r.text(gl, batch, cnt, x0 + inner_w - c_w - 2.0 * d, base_y, cem, 44.0 * d, Rgba::hex(pal.sub), cw);
    }
}

struct ModalCarouselCard {
    key: String,
    url: String,
    title: String,
    note: String,
    badge: Option<String>,
}

/// Draws a horizontally scrollable carousel strictly clipped to BOTH the horizontal box
/// `(rect.x, rect.x + rect.w)` and vertical bounds `clip`, batched into 3 GPU layers
/// (covers -> badge pills -> text glyphs) for locked 120 Hz scrolling on phone and desktop.
#[allow(clippy::too_many_arguments)]
fn draw_modal_carousel(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    rect: Rect,
    clip: (f32, f32),
    card_w_dp: f32,
    cover_h_dp: f32,
    gap_dp: f32,
    cards: &[ModalCarouselCard],
    scroll: f32,
    asks: &mut Vec<(i64, String, String)>,
) {
    let card_w = card_w_dp * d;
    let cover_h = cover_h_dp * d;
    let step = (card_w_dp + gap_dp) * d;
    let cov_r = pal.r_cover * d;
    let (tem, mem, bem) = (pal.px(Role::CoverTitle, d), pal.px(Role::Meta, d), pal.px(Role::Badge, d));
    let (tw, mw, bw) = (pal.weight(Role::CoverTitle), pal.weight(Role::Meta), pal.weight(Role::Badge));
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let clip_x = (rect.x, rect.x + rect.w);

    let mut visible: Vec<(usize, f32)> = Vec::with_capacity(8);
    for i in 0..cards.len() {
        let cx = rect.x + i as f32 * step - scroll;
        if cx + card_w <= clip_x.0 || cx >= clip_x.1 {
            continue;
        }
        visible.push((i, cx));
    }

    // Layer 1: All visible covers/placeholders strictly 2D-clipped inside the carousel box.
    for &(i, cx) in &visible {
        let card = &cards[i];
        let cov = Rect::new(cx, rect.y, card_w, cover_h);
        if !draw_clipped_cover_thumb_2d(r, batch, pal, cov, cov_r, &card.key, Some(clip_x), clip) && !card.url.is_empty() {
            asks.push((TRACKER_COVERS_SOURCE_ID, card.key.clone(), card.url.clone()));
        }
    }

    // Layer 2: Role overlays strictly 2D-clipped inside the carousel box.
    // Modern uses a sleek bottom gradient scrim matching library compact covers; Classic keeps flat pills.
    let mut badges: Vec<(f32, f32, f32, &str)> = Vec::with_capacity(visible.len());
    for &(i, cx) in &visible {
        let card = &cards[i];
        if let Some(badge) = card.badge.as_deref() {
            if pal.round && !pal.square {
                let vis_left = cx.max(clip_x.0);
                let vis_right = (cx + card_w).min(clip_x.1);
                let scrim_h = 36.0 * d;
                let full_bot = rect.y + cover_h;
                let full_top = full_bot - scrim_h;
                let scrim_top = full_top.max(clip.0);
                let scrim_bot = full_bot.min(clip.1);
                if vis_right > vis_left && scrim_bot > scrim_top {
                    let clipped_x = cx < clip_x.0 - 0.1 || cx + card_w > clip_x.1 + 0.1;
                    let clip_bot = full_bot > clip.1 + 0.1;
                    let scrim_alpha = 0.72;
                    let scrim_col = Rgba::hex(0x000000).with_alpha(scrim_alpha);
                    // Use the exact same two-part scrim (top gradient fade + solid 0.72 bottom band)
                    // on BOTH unclipped and partially clipped cards so the shadow behind "Supporting" /
                    // "Main" stays 100% uniform while scrolling across the left or right edge.
                    let foot = (cov_r * 1.5).min(scrim_h).max(1.0);
                    let foot_y = (full_bot - foot).round();
                    let fade_top = full_top.max(clip.0);
                    let fade_bot = foot_y.min(clip.1);
                    if fade_bot > fade_top + 0.5 {
                        batch.fade_y(
                            Rect::new(vis_left, fade_top, vis_right - vis_left, fade_bot - fade_top),
                            scrim_col,
                            false,
                        );
                    }
                    let solid_top = foot_y.max(clip.0);
                    let solid_bot = full_bot.min(clip.1);
                    if solid_bot > solid_top + 0.5 {
                        let solid_h = solid_bot - solid_top;
                        let rb = if !clipped_x && !clip_bot { cov_r.min(solid_h) } else { 0.0 };
                        batch.rect_tb(
                            Rect::new(vis_left, solid_top, vis_right - vis_left, solid_h),
                            scrim_col,
                            0.0,
                            rb,
                        );
                    }
                    let text_y = full_bot - 7.0 * d;
                    if text_y - bem <= clip.1 && text_y >= clip.0 {
                        badges.push((cx + 7.0 * d, text_y, (card_w - 14.0 * d).max(16.0), badge));
                    }
                }
            } else {
                let max_bw = (card_w - 12.0 * d).max(20.0);
                let pill_w = (r.measure(badge, bem, max_bw, bw) + 12.0 * d).min(max_bw);
                let pill_h = 18.0 * d;
                let pill = Rect::new(cx + 6.0 * d, rect.y + cover_h - pill_h - 6.0 * d, pill_w, pill_h);
                if pill.x + pill.w > clip_x.0 && pill.x < clip_x.1 && pill.y + pill.h > clip.0 && pill.y < clip.1 {
                    draw_modal_pill_clipped_2d(batch, pal, d, pill, Rgba::hex(0x000000).with_alpha(0.70), None, Some(clip_x), clip);
                    badges.push((pill.x + 6.0 * d, label_baseline(pill.y, pill.h, bem), pill.w - 10.0 * d, badge));
                }
            }
        }
    }

    // Layer 3: All role labels + card titles + subtitles in 1 UI_FAST_WGSL glyph batch, X-clipped to box.
    let txt_from = batch.len();
    for (bx, by, max_w, badge) in badges {
        r.text(gl, batch, badge, bx, by, bem, max_w, Rgba::hex(0xFFFFFF), bw);
    }
    let ty = rect.y + cover_h + 8.0 * d;
    if ty <= clip.1 + 4.0 * d && ty + 40.0 * d >= clip.0 - 4.0 * d {
        for &(i, cx) in &visible {
            let card = &cards[i];
            r.text(gl, batch, &card.title, cx, ty + 13.0 * d, tem, card_w, ink, tw);
            if !card.note.is_empty() {
                r.text(gl, batch, &card.note, cx, ty + 31.0 * d, mem, card_w, sub, mw);
            }
        }
    }
    clip_batch_x(batch, txt_from, clip_x.0, clip_x.1);
}
