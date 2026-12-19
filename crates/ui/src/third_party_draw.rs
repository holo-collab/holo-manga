//! Rendering for optional third-party API screens & components:
//! - #3 Weekly Anime Airing Schedule (`Screen::AiringSchedule`) & Updates banner
//! - #4 Title Detail hero banner backdrop, metadata line, and Related / Recommendations carousels
//! - #5 Browse Discovery charts (`Screen::Discover`) & Browse entry banner

use manga_core::model::TRACKER_COVERS_SOURCE_ID;
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_core::ui::{
    AiringRow, AppState, AIRING_HDR_H_DP, AIRING_ROW_H_DP, DETAIL_CAROUSEL_CARD_W_DP,
    DETAIL_CAROUSEL_COVER_H_DP, DETAIL_CAROUSEL_GAP_DP,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::{bg, draw_spinner, wrap_lines};
use crate::glass::{self, LineIcon};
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
    let tile_s = 36.0 * d;
    let tile = Rect::new(rect.x + 14.0 * d, rect.y + (rect.h - tile_s) * 0.5, tile_s, tile_s);
    batch.rect(tile, Rgba::hex(pal.accent).with_alpha(0.16), if pal.round { gp::INNER_R_DP * d } else { 0.0 });
    glass::draw_line_icon(batch, icon, tile.x + tile.w * 0.5, tile.y + tile.h * 0.5, 20.0 * d, Rgba::hex(pal.accent));

    let end = Rect::new(rect.x + rect.w - gp::END_BOX_DP * d - 4.0 * d, rect.y + (rect.h - gp::END_BOX_DP * d) * 0.5, gp::END_BOX_DP * d, gp::END_BOX_DP * d);
    crate::parts::draw_row_chevron(batch, pal, d, end);

    let text_x = tile.x + tile.w + 12.0 * d;
    let text_w = (end.x - 8.0 * d - text_x).max(40.0);
    let (tem, dem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let cy = rect.y + rect.h * 0.5;
    r.text(gl, batch, title, text_x, cy - 3.0 * d, tem, text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    r.text(gl, batch, sub, text_x, cy + 16.0 * d, dem, text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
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
    let view_h = (bottom - hb).max(1.0);
    let left = st.content_left();
    let cw = st.content_width();
    let x0 = left + gp::SIDE_DP * d;
    let w = (cw - 2.0 * gp::SIDE_DP * d).max(1.0);

    let rows = st.airing_rows();
    if st.airing_loading && rows.is_empty() {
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
    if rows.is_empty() {
        st.max_scroll = 0.0;
        let area = Rect::new(left, hb, cw, view_h);
        crate::parts::draw_empty_message(gl, r, batch, pal, d, area, st.tr("No upcoming episodes this week"), "");
        return;
    }

    let total_h: f32 = 8.0 * d + rows.iter().map(|row| st.airing_row_height(row)).sum::<f32>() + st.scroll_bottom_gap();
    st.max_scroll = (total_h - view_h).max(0.0);

    let entries = match st.airing_schedule.as_ref() {
        Some(Ok(v)) => v.clone(),
        _ => return,
    };
    let from = batch.len();

    // Draw card backs behind contiguous item runs in Modern.
    if pal.round {
        let mut cy = hb + 8.0 * d - st.scroll_y;
        let mut run_start: Option<f32> = None;
        for row in &rows {
            let rh = st.airing_row_height(row);
            if matches!(row, AiringRow::Item { .. }) {
                if run_start.is_none() {
                    run_start = Some(cy);
                }
            } else if let Some(s) = run_start.take() {
                if cy >= hb && s <= bottom {
                    crate::parts::draw_card_clipped(batch, pal, d, Rect::new(x0, s, w, cy - s), (hb, bottom));
                }
            }
            cy += rh;
        }
        if let Some(s) = run_start {
            if cy >= hb && s <= bottom {
                crate::parts::draw_card_clipped(batch, pal, d, Rect::new(x0, s, w, cy - s), (hb, bottom));
            }
        }
    }

    let mut cy = hb + 8.0 * d - st.scroll_y;
    let mut prev_item = false;
    let mut asks: Vec<(String, String)> = Vec::new();
    let (tem, dem, bem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d), pal.px(Role::Badge, d));
    let (tw, dw, bw) = (pal.weight(Role::RowTitle), pal.weight(Role::RowDesc), pal.weight(Role::Badge));
    let in_lib_lbl = st.tr("In library");

    for row in &rows {
        let rh = st.airing_row_height(row);
        let visible = cy + rh >= hb && cy <= bottom;
        match row {
            AiringRow::Header(label) => {
                prev_item = false;
                if visible {
                    crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, cy + (AIRING_HDR_H_DP - gp::LABEL_H_DP) * 0.5 * d, cw - 2.0 * gp::LABEL_X_DP * d, label);
                }
            }
            AiringRow::Item { idx, in_library } => {
                let is_after = prev_item;
                prev_item = true;
                if visible {
                    if let Some(e) = entries.get(*idx) {
                        let row_rect = Rect::new(x0, cy, w, AIRING_ROW_H_DP * d);
                        if !pal.round {
                            batch.rect(row_rect, Rgba::hex(bg(st)), 0.0);
                            batch.rect(Rect::new(row_rect.x, row_rect.y + row_rect.h - d, row_rect.w, d), Rgba::hex(pal.div), 0.0);
                        } else if is_after {
                            crate::parts::draw_card_divider_from(batch, pal, d, row_rect, cy, x0 + 66.0 * d);
                        }
                        let thumb = Rect::new(x0 + 12.0 * d, cy + (rh - 54.0 * d) * 0.5, 38.0 * d, 54.0 * d);
                        let key = format!("air:{}", e.anilist_id);
                        if !crate::parts::draw_cover_thumb(r, batch, pal, thumb, gp::INNER_R_DP * d, &key) && !e.cover_url.is_empty() {
                            asks.push((key, e.cover_url.clone()));
                        }
                        let end = Rect::new(x0 + w - gp::END_BOX_DP * d - 4.0 * d, cy + (rh - gp::END_BOX_DP * d) * 0.5, gp::END_BOX_DP * d, gp::END_BOX_DP * d);
                        crate::parts::draw_row_chevron(batch, pal, d, end);

                        let mut right_limit = end.x - 6.0 * d;
                        if in_library.is_some() {
                            let bw_px = r.measure(in_lib_lbl, bem, 120.0 * d, bw) + 14.0 * d;
                            let bh = 22.0 * d;
                            let badge = Rect::new(right_limit - bw_px, cy + (rh - bh) * 0.5, bw_px, bh);
                            batch.rect(badge, Rgba::hex(pal.accent).with_alpha(0.18), if pal.round { bh * 0.5 } else { 0.0 });
                            r.text(gl, batch, in_lib_lbl, badge.x + 7.0 * d, label_baseline(badge.y, badge.h, bem), bem, bw_px, Rgba::hex(pal.accent), bw);
                            right_limit = badge.x - 8.0 * d;
                        }
                        let text_x = thumb.x + thumb.w + 12.0 * d;
                        let text_w = (right_limit - text_x).max(40.0);
                        let cd = st.airing_countdown(e.airing_at);
                        let sub = if let Some(s) = e.score.filter(|v| *v > 0) {
                            format!("Ep {} \u{b7} {} \u{b7} \u{2605} {:.1}", e.episode, cd, s as f32 / 10.0)
                        } else {
                            format!("Ep {} \u{b7} {}", e.episode, cd)
                        };
                        r.text(gl, batch, &e.title, text_x, cy + rh * 0.5 - 4.0 * d, tem, text_w, Rgba::hex(pal.text), tw);
                        r.text(gl, batch, &sub, text_x, cy + rh * 0.5 + 17.0 * d, dem, text_w, Rgba::hex(pal.sub), dw);
                    }
                }
            }
        }
        cy += rh;
    }

    batch.clip_y(from, hb, bottom);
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
    let (seg_rect, media_rect) = st.discover_controls_rect();
    let grid_top = st.discover_grid_top();
    let bottom = st.page_bottom();
    let view_h = (bottom - grid_top).max(1.0);
    let left = st.content_left();
    let cw = st.content_width();

    // Grid items (clipped below controls so cards scroll cleanly under the segmented header).
    let items = st.discover.items.clone();
    let cols = st.grid_cols();
    let g = st.grid_metrics(true);
    let cell_h = g.cover_h + g.below;
    let rows = items.len().div_ceil(cols);
    let footer = st.discover.loading || st.discover.has_more;
    let content_h = if rows == 0 {
        0.0
    } else {
        g.pad_top + rows as f32 * (cell_h + g.gap_y) - g.gap_y
    };
    let extra_bot = if footer { 64.0 * d } else { st.scroll_bottom_gap() };
    st.max_scroll = (content_h + extra_bot - view_h).max(0.0);

    let from = batch.len();
    if st.discover.loading && items.is_empty() {
        let ph = st.spin_phase();
        draw_spinner(batch, pal, &mut st.indicator_drawn, ph, left + cw * 0.5, grid_top + view_h * 0.35, 28.0 * d);
    } else if let Some(err) = st.discover.error.clone().filter(|_| items.is_empty()) {
        let area = Rect::new(left, grid_top, cw, view_h);
        crate::parts::draw_empty_message(gl, r, batch, pal, d, area, st.tr("Couldn't load discovery charts"), &err);
    } else if items.is_empty() {
        let area = Rect::new(left, grid_top, cw, view_h);
        crate::parts::draw_empty_message(gl, r, batch, pal, d, area, st.tr("Nothing here yet"), "");
    } else {
        let cov_r = pal.r_cover * d;
        let mut visible: Vec<(usize, Rect)> = Vec::with_capacity(24);
        for i in 0..items.len() {
            let rect = st.grid_card_rect(i, grid_top, true);
            if rect.y + cell_h < grid_top || rect.y > bottom {
                continue;
            }
            visible.push((i, rect));
        }

        let mut asks: Vec<(String, String)> = Vec::new();
        // Layer 1: Covers batched together.
        for &(i, rect) in &visible {
            let it = &items[i];
            let key = format!("disc:{}", it.anilist_id);
            if !crate::parts::draw_cover_thumb(r, batch, pal, rect, cov_r, &key) && !it.cover_url.is_empty() {
                asks.push((key, it.cover_url.clone()));
            }
        }
        // Layer 2: Score badge + title below each cover.
        let title_role = if st.desktop { Role::CoverTitleWide } else { Role::CoverTitle };
        let (tem, bem) = (pal.px(title_role, d), pal.px(Role::Badge, d));
        let (tw, bw) = (pal.weight(title_role), pal.weight(Role::Badge));
        let ink = Rgba::hex(pal.text);
        let line_h = 16.0 * d;
        for &(i, rect) in &visible {
            let it = &items[i];
            if let Some(score) = it.score.filter(|s| *s > 0) {
                let badge_txt = format!("\u{2605} {:.1}", score as f32 / 10.0);
                let bw_px = r.measure(&badge_txt, bem, 64.0 * d, bw) + 10.0 * d;
                let bh = 18.0 * d;
                let bx = rect.x + rect.w - bw_px - 6.0 * d;
                let by = rect.y + 6.0 * d;
                batch.rect(Rect::new(bx, by, bw_px, bh), Rgba::hex(0x000000).with_alpha(0.72), if pal.round { 5.0 * d } else { 0.0 });
                r.text(gl, batch, &badge_txt, bx + 5.0 * d, label_baseline(by, bh, bem), bem, bw_px, Rgba::hex(0xFFFFFF), bw);
            }
            let lines = wrap_lines(r, &it.title, tem, rect.w, 2, tw);
            let ty = rect.y + rect.h + 6.0 * d;
            for (li, ln) in lines.iter().enumerate() {
                r.text(gl, batch, ln, rect.x, ty + (li as f32 + 0.85) * line_h, tem, rect.w, ink, tw);
            }
        }
        if st.discover.loading {
            let spin_y = grid_top + content_h - st.scroll_y + 26.0 * d;
            if spin_y <= bottom + 24.0 * d {
                let ph = st.spin_phase();
                draw_spinner(batch, pal, &mut st.indicator_drawn, ph, left + cw * 0.5, spin_y, 22.0 * d);
            }
        }
        batch.clip_y(from, grid_top, bottom);
        for (k, u) in asks {
            st.request_cover_if_needed(TRACKER_COVERS_SOURCE_ID, &k, &u);
        }
    }

    // Top controls painted over the scrolled grid: chart segments + Manga/Anime switcher.
    batch.rect(Rect::new(left, st.header_bottom(), cw, grid_top - st.header_bottom()), Rgba::hex(bg(st)), 0.0);
    let tabs = st.discover_tabs();
    let active = tabs.iter().position(|(k, _)| *k == st.discover.kind).unwrap_or(0);
    let labels: Vec<&str> = tabs.iter().map(|(_, lbl)| *lbl).collect();
    let n = tabs.len().max(1);
    let seg_w = seg_rect.w / n as f32;
    let opts: Vec<Rect> = (0..n).map(|i| Rect::new(seg_rect.x + i as f32 * seg_w, seg_rect.y, seg_w, seg_rect.h)).collect();
    crate::parts::draw_segmented(gl, r, batch, pal, d, &opts, &labels, active);

    let media_lbl = if st.discover_is_anime() { st.tr("Anime") } else { st.tr("Manga") };
    crate::parts::draw_button(gl, r, batch, pal, d, media_rect, media_lbl, ButtonKind::Tinted, false);
}

// =========================================================================
// #4: Title Detail Enrichment (Banner backdrop + Related & Recommendations carousels)
// =========================================================================

/// Draws a subtle translucent hero banner backdrop behind the top of Title Detail when enabled.
pub(crate) fn draw_title_banner_backdrop(
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    _pal: &Palette,
    banner_h: f32,
) {
    let Some((key, url)) = st.title_banner_info() else { return };
    if let Some(uv) = r.icon_uv(&key) {
        let rect = Rect::new(0.0, 0.0, st.width, banner_h);
        batch.image(rect, uv, 0.0, 0.22);
        // Smooth 24-step gradient wash into page background so there is zero visible banding in Dark or Light.
        let base = Rgba::hex(bg(st));
        let steps = 24;
        let step_h = banner_h / steps as f32;
        for i in 0..steps {
            let y0 = (i as f32 * step_h).floor();
            let y1 = if i + 1 == steps { banner_h.ceil() } else { ((i + 1) as f32 * step_h).floor() };
            let h = (y1 - y0).max(1.0);
            let t = (i as f32 + 0.5) / steps as f32;
            let a = (0.30 + 0.70 * t * t).min(1.0);
            batch.rect(Rect::new(0.0, y0, st.width, h), base.with_alpha(a), 0.0);
        }
    } else {
        st.request_cover_if_needed(TRACKER_COVERS_SOURCE_ID, &key, &url);
    }
}

pub(crate) fn draw_title_related(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    rect: Rect,
) {
    let Some(items) = st.detail_meta.as_ref().map(|m| m.relations.clone()) else { return };
    if items.is_empty() {
        return;
    }
    let cards: Vec<(String, String, String, String)> = items
        .into_iter()
        .map(|rel| (format!("rel:{}", rel.anilist_id), rel.cover_url, rel.title, rel.relation))
        .collect();
    let heading = st.tr("Related").to_string();
    let scroll = st.detail_rel_scroll;
    draw_carousel(gl, r, batch, st, pal, rect, &heading, &cards, scroll);
}

pub(crate) fn draw_title_recs(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    rect: Rect,
) {
    let Some(items) = st.detail_meta.as_ref().map(|m| m.recommendations.clone()) else { return };
    if items.is_empty() {
        return;
    }
    let cards: Vec<(String, String, String, String)> = items
        .into_iter()
        .map(|rec| {
            let sub = rec.score.filter(|s| *s > 0).map(|s| format!("\u{2605} {:.1}", s as f32 / 10.0)).unwrap_or_default();
            (format!("rec:{}", rec.anilist_id), rec.cover_url, rec.title, sub)
        })
        .collect();
    let heading = st.tr("Recommendations").to_string();
    let scroll = st.detail_rec_scroll;
    draw_carousel(gl, r, batch, st, pal, rect, &heading, &cards, scroll);
}

#[allow(clippy::too_many_arguments)]
fn draw_carousel(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    rect: Rect,
    heading: &str,
    cards: &[(String, String, String, String)],
    scroll: f32,
) {
    let d = st.density;
    if rect.y + rect.h < 0.0 || rect.y > st.height {
        return;
    }
    let cl = rect.x - gp::SIDE_DP * d;
    crate::parts::draw_section_label_box(gl, r, batch, pal, d, cl, rect.y, rect.w, heading);

    let cards_y = rect.y + (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d;
    let card_w = DETAIL_CAROUSEL_CARD_W_DP * d;
    let cover_h = DETAIL_CAROUSEL_COVER_H_DP * d;
    let step = (DETAIL_CAROUSEL_CARD_W_DP + DETAIL_CAROUSEL_GAP_DP) * d;
    let cov_r = pal.r_cover * d;
    let (tem, mem) = (pal.px(Role::CoverTitle, d), pal.px(Role::Meta, d));
    let (tw, mw) = (pal.weight(Role::CoverTitle), pal.weight(Role::Meta));
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);

    let mut asks: Vec<(String, String)> = Vec::new();
    for (i, (key, url, title, note)) in cards.iter().enumerate() {
        let cx = rect.x + i as f32 * step - scroll;
        if cx + card_w < rect.x || cx > rect.x + rect.w {
            continue;
        }
        // Only draw cards that fit horizontally within the carousel strip bounds (simple cull without needing clip_x).
        let cov = Rect::new(cx, cards_y, card_w, cover_h);
        if !crate::parts::draw_cover_thumb(r, batch, pal, cov, cov_r, key) && !url.is_empty() {
            asks.push((key.clone(), url.clone()));
        }
        let ty = cards_y + cover_h + 6.0 * d;
        r.text(gl, batch, title, cx, ty + 11.0 * d, tem, card_w, ink, tw);
        if !note.is_empty() {
            r.text(gl, batch, note, cx, ty + 27.0 * d, mem, card_w, sub, mw);
        }
    }
    for (k, u) in asks {
        st.request_cover_if_needed(TRACKER_COVERS_SOURCE_ID, &k, &u);
    }
}
