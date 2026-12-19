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
    MODAL_CHAR_IMG_H_DP, MODAL_CHAR_TEXT_H_DP,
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
    glass::draw_line_icon(batch, icon, tile.x + tile.w * 0.5, tile.y + tile.h * 0.5, 22.0 * d, Rgba::hex(pal.accent));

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

    let entries = match st.airing_schedule.as_ref() {
        Some(Ok(v)) => v.clone(),
        _ => return,
    };
    let wide = st.airing_columns().0 > 1;
    let top = hb - st.scroll_y;
    let from = batch.len();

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
    let in_lib_lbl = st.tr("In library");
    let row_dp = st.airing_row_h_dp();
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
                    batch.rect(row_rect, Rgba::hex(bg(st)), 0.0);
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
                if in_library.is_some() {
                    let bw_px = r.measure(in_lib_lbl, bem, 120.0 * d, bw) + 14.0 * d;
                    let bh = 22.0 * d;
                    let badge = Rect::new(right_limit - bw_px, y + (cell.h - bh) * 0.5, bw_px, bh);
                    draw_modal_pill_clipped(batch, pal, d, badge, Rgba::hex(pal.accent).with_alpha(0.18), None, clip);
                    r.text(gl, batch, in_lib_lbl, badge.x + 7.0 * d, label_baseline(badge.y, badge.h, bem), bem, bw_px, Rgba::hex(pal.accent), bw);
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
    let (seg_rect, media_rect) = st.discover_controls_rect();
    let grid_top = st.discover_grid_top();
    let bottom = st.page_bottom();
    let draw_bot = if pal.round && !st.desktop && !st.rail_on() { st.height } else { bottom };
    let clip = (grid_top, draw_bot);
    let view_h = (bottom - grid_top).max(1.0);
    let left = st.content_left();
    let cw = st.content_width();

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
            if rect.y + cell_h < clip.0 || rect.y > clip.1 {
                continue;
            }
            visible.push((i, rect));
        }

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
        for &(i, rect) in &visible {
            let it = &items[i];
            if let Some(score) = it.score.filter(|s| *s > 0) {
                let badge_txt = format!("\u{2605} {:.1}", score as f32 / 10.0);
                let bw_px = r.measure(&badge_txt, bem, 64.0 * d, bw) + 10.0 * d;
                let bh = 18.0 * d;
                let bx = rect.x + rect.w - bw_px - 6.0 * d;
                let by = rect.y + 6.0 * d;
                let badge_rect = Rect::new(bx, by, bw_px, bh);
                // Clip score badge cleanly to the same vertical bounds as its cover so a badge can never float orphaned.
                let cov_vis = rect.y.max(clip.0) < (rect.y + rect.h).min(clip.1);
                if cov_vis && by + bh > clip.0 && by < clip.1 {
                    draw_modal_pill_clipped(batch, pal, d, badge_rect, Rgba::hex(0x000000).with_alpha(0.72), None, clip);
                    r.text(gl, batch, &badge_txt, bx + 5.0 * d, label_baseline(by, bh, bem), bem, bw_px, Rgba::hex(0xFFFFFF), bw);
                }
            }
            let lines = wrap_lines(r, &it.title, tem, rect.w, 2, tw);
            let ty = rect.y + rect.h + 6.0 * d;
            for (li, ln) in lines.iter().enumerate() {
                r.text(gl, batch, ln, rect.x, ty + (li as f32 + 0.85) * line_h, tem, rect.w, ink, tw);
            }
        }
        if st.discover.loading {
            let spin_y = grid_top + content_h - st.scroll_y + 26.0 * d;
            if spin_y <= clip.1 + 24.0 * d {
                let ph = st.spin_phase();
                draw_spinner(batch, pal, &mut st.indicator_drawn, ph, left + cw * 0.5, spin_y, 22.0 * d);
            }
        }
        batch.clip_y(from, clip.0, clip.1);
        for (k, u) in asks {
            st.request_cover_if_needed(TRACKER_COVERS_SOURCE_ID, &k, &u);
        }
    }

    // Top controls painted cleanly over the scrolled grid: `[Manga | Anime]` + `[Trending | This Season | Top Rated]`.
    batch.rect(Rect::new(left, st.header_bottom(), cw, grid_top - st.header_bottom()), Rgba::hex(bg(st)), 0.0);
    let media_active = usize::from(st.discover_is_anime());
    let media_opts = [
        Rect::new(media_rect.x, media_rect.y, media_rect.w * 0.5, media_rect.h),
        Rect::new(media_rect.x + media_rect.w * 0.5, media_rect.y, media_rect.w * 0.5, media_rect.h),
    ];
    crate::parts::draw_segmented(gl, r, batch, pal, d, &media_opts, &[st.tr("Manga"), st.tr("Anime")], media_active);

    let tabs = st.discover_tabs();
    let active = tabs.iter().position(|(k, _)| *k == st.discover.kind).unwrap_or(0);
    let labels: Vec<&str> = tabs.iter().map(|(_, lbl)| *lbl).collect();
    let n = tabs.len().max(1);
    let seg_w = seg_rect.w / n as f32;
    let opts: Vec<Rect> = (0..n).map(|i| Rect::new(seg_rect.x + i as f32 * seg_w, seg_rect.y, seg_w, seg_rect.h)).collect();
    crate::parts::draw_segmented(gl, r, batch, pal, d, &opts, &labels, active);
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
    let Some(tm) = st.title_info_modal.clone() else { return };
    let pal = palette(st);
    let d = st.density;
    let (wx0, ww) = st.question_window();

    // 1. Scrim & modal frame (bottom sheet on phone, centered dialog on wide/desktop).
    glass::draw_scrim(batch, pal, Rect::new(wx0, 0.0, ww, st.height));
    let fill = if pal.round { control_glass(st) } else { Fill::Solid };
    let under = bg(st);
    if pal.round {
        if f.hung {
            crate::parts::draw_dialog_frame(batch, pal, d, f.panel, fill, under);
        } else {
            crate::parts::draw_sheet_frame(batch, pal, d, f.panel, fill, under);
        }
    } else {
        batch.rect(f.panel, Rgba::hex(pal.menu), 0.0);
        batch.outline(f.panel, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }

    // 2. Modal header bar: title + Refresh button + Close (X) button + crisp bottom divider.
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let accent = Rgba::hex(pal.accent);
    let modal_title = st.tr("More info");
    crate::grow::flat_lenses(|| {
        if let Some(bar) = f.bar {
            crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, pal, &bar, modal_title, fill, under);
            if pal.round && !pal.square {
                let dark = glass::is_dark(pal);
                let disc = if dark { Rgba::hex(0xFFFFFF).with_alpha(0.09) } else { Rgba::hex(0x000000).with_alpha(0.06) };
                let rim = if dark { Rgba::hex(0xFFFFFF).with_alpha(0.14) } else { Rgba::hex(0x000000).with_alpha(0.05) };
                batch.rect(f.refresh, disc, f.refresh.h * 0.5);
                batch.outline(f.refresh, rim, f.refresh.h * 0.5, d);
            }
        } else {
            let hem = pal.px(Role::Heading, d);
            let hw = pal.weight(Role::Heading);
            let tx = f.head.x + 24.0 * d;
            let tw = (f.refresh.x - 12.0 * d - tx).max(40.0);
            r.text(gl, batch, modal_title, tx, label_baseline(f.head.y, f.head.h, hem), hem, tw, ink, hw);
            // Close (X) glyph
            let cx = f.close.x + f.close.w * 0.5;
            let cy = f.close.y + f.close.h * 0.5;
            let arm = 6.5 * d;
            batch.stroke(cx - arm, cy - arm, cx + arm, cy + arm, 1.8 * d, sub);
            batch.stroke(cx + arm, cy - arm, cx - arm, cy + arm, 1.8 * d, sub);
        }
        // Subtle full-width divider separating the header bar from the scrollable body.
        batch.rect(Rect::new(f.head.x + d, f.head.y + f.head.h - d, (f.head.w - 2.0 * d).max(1.0), d), Rgba::hex(pal.div), 0.0);
        // Refresh button (spinning while fetching)
        let rcx = f.refresh.x + f.refresh.w * 0.5;
        let rcy = f.refresh.y + f.refresh.h * 0.5;
        let refresh_col = if f.bar.is_some() && pal.round { glass::glass_ink(pal, false) } else { sub };
        if st.detail_meta_loading {
            let ph = st.spin_phase();
            draw_spinner(batch, pal, &mut st.indicator_drawn, ph, rcx, rcy, 18.0 * d);
        } else {
            glass::draw_line_icon(batch, LineIcon::Retry, rcx, rcy, 18.0 * d, refresh_col);
        }
    });

    // Clear hit rects for this frame; repopulate below.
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

    let meta_opt = st.detail_meta.clone();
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
            m.char_rect = None;
            m.rel_rect = None;
            m.rec_rect = None;
            m.desc_rect = None;
            m.retry_rect = retry_rect;
        }
        return;
    }

    let meta = meta_opt.unwrap();
    let mut asks: Vec<(i64, String, String)> = Vec::new();
    let clip = (body.y, body.y + body.h);
    let vis_margin = 32.0 * d;
    let in_view = |top: f32, bot: f32| bot >= clip.0 - vis_margin && top <= clip.1 + vis_margin;
    let panel_bg = if pal.round { pal.glass } else { pal.menu };
    let sec_head_step = 30.0 * d; // 20 dp heading + 10 dp clean gap before section content
    let sec_gap = 24.0 * d;
    let mut y = body.y - tm.scroll_y;
    let content_start_y = y;

    // ---- Section 1: Hero banner + cover + title summary ----
    let hero_top_pad = if f.hung { 20.0 * d } else { 18.0 * d };
    let cov_w = 84.0 * d;
    let cov_h = 126.0 * d;
    let banner_h = hero_top_pad + cov_h + 20.0 * d;
    if !meta.banner_url.is_empty() && in_view(y, y + banner_h) {
        let bkey = format!("meta_banw:{}", meta.anilist_id);
        if let Some(uv) = r.icon_uv(&bkey) {
            let brect = Rect::new(body.x + d, y, (body.w - 2.0 * d).max(1.0), banner_h);
            // Wide 3:1 banner drawn with aspect-preserving object-fit: cover so faces/art never stretch.
            draw_clipped_image_cover(batch, brect, uv, 3.0, 0.0, 0.34, clip);
            // Single analytical GPU smoothstep fade into panel background (replaces 24 strips).
            batch.rect(Rect::new(brect.x, y, brect.w, banner_h), Rgba::hex(panel_bg).with_alpha(0.24), 0.0);
            batch.fade_y(Rect::new(brect.x, y + banner_h * 0.14, brect.w, banner_h * 0.86), Rgba::hex(panel_bg), false);
        } else {
            asks.push((TRACKER_COVERS_SOURCE_ID, bkey, meta.banner_url.clone()));
        }
    }

    y += hero_top_pad;
    let cov = Rect::new(x0, y, cov_w, cov_h);
    let hx = cov.x + cov.w + 16.0 * d;
    let hw = (x0 + inner_w - hx).max(60.0);
    let display_title = if !meta.title.is_empty() { meta.title.as_str() } else { tm.title.as_str() };
    let (hem, hweight) = (pal.px(Role::Heading, d), pal.weight(Role::Heading));
    let title_lines = wrap_lines(r, display_title, hem, hw, 2, hweight);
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
    if !meta.season.is_empty() {
        summary_parts.push(meta.season.clone());
    } else if let Some(yr) = meta.start_year {
        summary_parts.push(yr.to_string());
    }
    let has_airing = anime && meta.next_airing_ep.is_some() && meta.next_airing_at.is_some();

    let mut hy = cov.y + 4.0 * d;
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
    for ln in &title_lines {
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
            r.text(gl, batch, &summary_parts.join(" \u{b7} "), hx, hy + 13.0 * d, mem, hw, sub, pal.weight(Role::Meta));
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
    y = (cov.y + cov.h).max(hy) + sec_gap;

    // ---- Section 2: Multi-Site Ratings ----
    if in_view(y, y + sec_head_step) {
        draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Ratings"), !meta.scores_complete, clip);
    }
    y += sec_head_step;

    if meta.scores.is_empty() {
        let card = Rect::new(x0, y, inner_w, 54.0 * d);
        if in_view(card.y, card.y + card.h) {
            draw_modal_card_clipped(batch, pal, d, card, clip);
            let msg = if meta.scores_complete { st.tr("No ratings yet") } else { st.tr("Loading ratings\u{2026}") };
            let dem = pal.px(Role::RowDesc, d);
            r.text(gl, batch, msg, card.x + 16.0 * d, label_baseline(card.y, card.h, dem), dem, card.w - 32.0 * d, sub, pal.weight(Role::RowDesc));
        }
        y += card.h + sec_gap;
    } else {
        let cols: usize = if inner_w / d >= 540.0 {
            4
        } else if inner_w / d >= 390.0 {
            3
        } else {
            2
        };
        let gap = if f.hung { 12.0 * d } else { 10.0 * d };
        let tile_w = (inner_w - gap * (cols as f32 - 1.0)) / cols as f32;
        let tile_h = 78.0 * d;
        let rows = meta.scores.len().div_ceil(cols);
        let grid_h = rows as f32 * (tile_h + gap) - gap;
        if in_view(y, y + grid_h) {
            let (sem, score_em, mem) = (pal.px(Role::Meta, d), pal.px(Role::Heading, d), pal.px(Role::Badge, d));
            let (sw, scw, mw) = (pal.weight(Role::Meta), pal.weight(Role::Heading), pal.weight(Role::Badge));
            for (i, sc) in meta.scores.iter().enumerate() {
                let (col, row) = (i % cols, i / cols);
                let tile = Rect::new(x0 + col as f32 * (tile_w + gap), y + row as f32 * (tile_h + gap), tile_w, tile_h);
                if !in_view(tile.y, tile.y + tile.h) {
                    continue;
                }
                draw_modal_card_clipped(batch, pal, d, tile, clip);
                let tx = tile.x + 14.0 * d;
                let tw = (tile.w - 28.0 * d).max(20.0);
                let meta_sub = match (sc.rank, sc.votes) {
                    (Some(rk), Some(v)) => format!("#{rk} \u{b7} {}", AppState::fmt_compact_count(v)),
                    (Some(rk), None) => format!("#{rk}"),
                    (None, Some(v)) => AppState::fmt_compact_count(v),
                    (None, None) => String::new(),
                };
                let score_txt = format!("\u{2605} {}", sc.display_score());
                if meta_sub.is_empty() {
                    // Vertically center 2-line score tiles so they never look bottom-empty next to 3-line tiles.
                    r.text(gl, batch, &sc.site, tx, tile.y + 27.0 * d, sem, tw, sub, sw);
                    r.text(gl, batch, &score_txt, tx, tile.y + 54.0 * d, score_em, tw, accent, scw);
                } else {
                    r.text(gl, batch, &sc.site, tx, tile.y + 21.0 * d, sem, tw, sub, sw);
                    r.text(gl, batch, &score_txt, tx, tile.y + 46.0 * d, score_em, tw, accent, scw);
                    r.text(gl, batch, &meta_sub, tx, tile.y + 65.0 * d, mem, tw, sub, mw);
                }
            }
        }
        y += grid_h + sec_gap;
    }

    // ---- Section 3: Details (facts grid + genres + synopsis) ----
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
    if !facts.is_empty() || !meta.genres.is_empty() || !desc_text.trim().is_empty() {
        if in_view(y, y + sec_head_step) {
            draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Details"), false, clip);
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

        // Genre chips
        if !meta.genres.is_empty() {
            let (cem, cw_w) = (pal.px(Role::Chip, d), pal.weight(Role::Chip));
            let chip_h = 30.0 * d;
            let chip_gap = 8.0 * d;
            let mut cx = x0;
            let mut cy = y;
            for g in &meta.genres {
                let gw = (r.measure(g, cem, inner_w, cw_w) + 24.0 * d).min(inner_w);
                if cx > x0 && cx + gw > x0 + inner_w + 0.5 {
                    cx = x0;
                    cy += chip_h + chip_gap;
                }
                let chip = Rect::new(cx, cy, gw, chip_h);
                if in_view(chip.y, chip.y + chip.h) {
                    draw_modal_pill_clipped(batch, pal, d, chip, Rgba::hex(pal.card), Some(Rgba::hex(pal.div)), clip);
                    r.text(gl, batch, g, chip.x + 12.0 * d, label_baseline(chip.y, chip.h, cem), cem, gw - 20.0 * d, ink, cw_w);
                }
                cx += gw + chip_gap;
            }
            y = cy + chip_h + 14.0 * d;
        }

        // Synopsis / description (tap to expand/collapse)
        let clean_desc = desc_text.trim().replace('\n', " ");
        if !clean_desc.is_empty() {
            let (bem, bweight) = (pal.px(Role::Body, d), pal.weight(Role::Body));
            let all_lines = wrap_lines(r, &clean_desc, bem, inner_w - 32.0 * d, 30, bweight);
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

    // ---- Section 4: Characters carousel ----
    if !meta.characters.is_empty() {
        if in_view(y, y + sec_head_step) {
            draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Characters"), false, clip);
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
                f.hung,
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

    // ---- Section 5: Related carousel ----
    if !meta.relations.is_empty() {
        if in_view(y, y + sec_head_step) {
            draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Related"), false, clip);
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
                f.hung,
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

    // ---- Section 6: Recommendations carousel ----
    if !meta.recommendations.is_empty() {
        if in_view(y, y + sec_head_step) {
            draw_modal_section_heading(gl, r, batch, st, pal, x0, y, inner_w, st.tr("Recommendations"), false, clip);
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
                f.hung,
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

    // Subtle bottom fade when more content lies below, softening the clipped edge cleanly into the modal frame.
    if max_scroll > 1.0 && tm.scroll_y < max_scroll - 1.0 {
        let fade_h = (16.0 * d).min(body.h * 0.25);
        batch.fade_y(Rect::new(body.x + d, clip.1 - fade_h, (body.w - 2.0 * d).max(1.0), fade_h), Rgba::hex(panel_bg), false);
    }

    if let Some(m) = st.title_info_modal.as_mut() {
        m.max_scroll = max_scroll;
        if m.scroll_y > max_scroll {
            m.scroll_y = max_scroll;
        }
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
const MODAL_CARD_R_DP: f32 = 14.0;

/// Draws a card strictly inside vertical bounds `clip = (top, bottom)` so rounded corners never bleed past modal borders.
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
    if pal.round {
        let r = (MODAL_CARD_R_DP * d).min(vis.w * 0.5).min(vis.h * 0.5);
        let rt = if clip_top { 0.0 } else { r };
        let rb = if clip_bot { 0.0 } else { r };
        batch.rect_tb(vis, fill, rt, rb);
        if !clip_top && !clip_bot {
            batch.outline(vis, div, r, d);
        } else {
            let side_h = (vis.h - rt - rb).max(0.0);
            if side_h > 0.0 {
                batch.rect(Rect::new(vis.x, vis.y + rt, d, side_h), div, 0.0);
                batch.rect(Rect::new(vis.x + vis.w - d, vis.y + rt, d, side_h), div, 0.0);
            }
        }
    } else {
        batch.rect(vis, fill, 0.0);
        batch.rect(Rect::new(vis.x, vis.y, d, vis.h), div, 0.0);
        batch.rect(Rect::new(vis.x + vis.w - d, vis.y, d, vis.h), div, 0.0);
        if !clip_top {
            batch.rect(Rect::new(vis.x, vis.y, vis.w, d), div, 0.0);
        }
        if !clip_bot {
            batch.rect(Rect::new(vis.x, vis.y + vis.h - d, vis.w, d), div, 0.0);
        }
    }
}

/// Draws a pill/chip strictly inside vertical bounds `clip = (top, bottom)`.
fn draw_modal_pill_clipped(
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    rect: Rect,
    fill: Rgba,
    border: Option<Rgba>,
    clip: (f32, f32),
) {
    let vis_top = rect.y.max(clip.0);
    let vis_bot = (rect.y + rect.h).min(clip.1);
    if vis_bot <= vis_top {
        return;
    }
    let clip_top = rect.y < clip.0 - 0.1;
    let clip_bot = rect.y + rect.h > clip.1 + 0.1;
    let vis = Rect::new(rect.x, vis_top, rect.w, vis_bot - vis_top);
    let r = if pal.round { (rect.h * 0.5).min(vis.w * 0.5).min(vis.h * 0.5) } else { 0.0 };
    let rt = if clip_top { 0.0 } else { r };
    let rb = if clip_bot { 0.0 } else { r };
    batch.rect_tb(vis, fill, rt, rb);
    if let Some(bc) = border {
        if !clip_top && !clip_bot {
            batch.outline(vis, bc, r, d);
        }
    }
}

/// Draws an atlas image vertically clipped to `clip = (top, bottom)` with proportional UV cropping.
fn draw_clipped_image(batch: &mut Batch, rect: Rect, uv: [f32; 4], rad: f32, opacity: f32, clip: (f32, f32)) {
    if rect.h <= 0.0 {
        return;
    }
    let vis_top = rect.y.max(clip.0);
    let vis_bot = (rect.y + rect.h).min(clip.1);
    if vis_bot <= vis_top {
        return;
    }
    let clipped = rect.y < clip.0 - 0.1 || rect.y + rect.h > clip.1 + 0.1;
    let (v0, v1) = (uv[1], uv[3]);
    let nv0 = v0 + (v1 - v0) * (vis_top - rect.y) / rect.h;
    let nv1 = v0 + (v1 - v0) * (vis_bot - rect.y) / rect.h;
    let vis = Rect::new(rect.x, vis_top, rect.w, vis_bot - vis_top);
    let r = if clipped { 0.0 } else { rad.min(vis.w * 0.5).min(vis.h * 0.5) };
    batch.image(vis, [uv[0], nv0, uv[2], nv1], r, opacity);
}

/// Like `draw_clipped_image`, but applies exact CSS `object-fit: cover` UV cropping from a packed
/// atlas tile whose natural aspect ratio is `src_aspect` (`width / height`) to `rect`'s aspect ratio.
fn draw_clipped_image_cover(
    batch: &mut Batch,
    rect: Rect,
    uv: [f32; 4],
    src_aspect: f32,
    rad: f32,
    opacity: f32,
    clip: (f32, f32),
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
    draw_clipped_image(batch, rect, [u0, v0, u1, v1], rad, opacity, clip);
}

/// Draws a cover/portrait thumbnail strictly clipped to vertical bounds `clip = (top, bottom)`,
/// preserving natural `1 : 1.48` cover proportions via center-crop when `rect` has a different aspect.
fn draw_clipped_cover_thumb(
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    rect: Rect,
    rad: f32,
    key: &str,
    clip: (f32, f32),
) -> bool {
    let vis_top = rect.y.max(clip.0);
    let vis_bot = (rect.y + rect.h).min(clip.1);
    let rad = if pal.square || !pal.round { 0.0 } else { rad };
    if let Some(uv) = r.icon_uv(key) {
        if vis_bot > vis_top {
            draw_clipped_image_cover(batch, rect, uv, 1.0 / 1.48, rad, 1.0, clip);
        }
        return true;
    }
    if vis_bot > vis_top {
        let clip_top = rect.y < clip.0 - 0.1;
        let clip_bot = rect.y + rect.h > clip.1 + 0.1;
        let vis = Rect::new(rect.x, vis_top, rect.w, vis_bot - vis_top);
        let rr = rad.min(vis.w * 0.5).min(vis.h * 0.5);
        let rt = if clip_top { 0.0 } else { rr };
        let rb = if clip_bot { 0.0 } else { rr };
        batch.rect_tb(vis, Rgba::hex(pal.placeholder), rt, rb);
        if !clip_top && !clip_bot {
            crate::parts::draw_book_mark(batch, pal, rect);
        }
    }
    false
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
    spinning: bool,
    clip: (f32, f32),
) {
    let d = st.density;
    let em = pal.px(Role::SectionLabel, d);
    let w = pal.weight(Role::SectionLabel);
    r.text(gl, batch, label, x0 + 2.0 * d, label_baseline(y, gp::LABEL_H_DP * d, em), em, inner_w - 28.0 * d, Rgba::hex(pal.sub), w);
    if spinning && y >= clip.0 && y + gp::LABEL_H_DP * d <= clip.1 {
        let lw = r.measure(label, em, inner_w - 28.0 * d, w);
        let ph = st.spin_phase();
        draw_spinner(batch, pal, &mut st.indicator_drawn, ph, x0 + lw + 18.0 * d, y + gp::LABEL_H_DP * 0.5 * d, 14.0 * d);
    }
}

struct ModalCarouselCard {
    key: String,
    url: String,
    title: String,
    note: String,
    badge: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn draw_modal_carousel(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    rect: Rect,
    clip: (f32, f32),
    strict_bounds: bool,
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

    for (i, card) in cards.iter().enumerate() {
        let cx = rect.x + i as f32 * step - scroll;
        if strict_bounds {
            // Centered desktop dialog: never draw a card protruding past the modal's horizontal padding.
            if cx < rect.x - 2.0 * d || cx + card_w > rect.x + rect.w + 2.0 * d {
                continue;
            }
        } else if cx + card_w < rect.x - 16.0 * d || cx > rect.x + rect.w + 16.0 * d {
            continue;
        }
        let cov = Rect::new(cx, rect.y, card_w, cover_h);
        if !draw_clipped_cover_thumb(r, batch, pal, cov, cov_r, &card.key, clip) && !card.url.is_empty() {
            asks.push((TRACKER_COVERS_SOURCE_ID, card.key.clone(), card.url.clone()));
        }
        if let Some(badge) = card.badge.as_deref() {
            let max_bw = (card_w - 12.0 * d).max(20.0);
            let pill_w = (r.measure(badge, bem, max_bw, bw) + 12.0 * d).min(max_bw);
            let pill_h = 18.0 * d;
            let pill = Rect::new(cov.x + 6.0 * d, cov.y + cov.h - pill_h - 6.0 * d, pill_w, pill_h);
            draw_modal_pill_clipped(batch, pal, d, pill, Rgba::hex(0x000000).with_alpha(0.70), None, clip);
            r.text(gl, batch, badge, pill.x + 6.0 * d, label_baseline(pill.y, pill.h, bem), bem, pill_w - 10.0 * d, Rgba::hex(0xFFFFFF), bw);
        }
        let ty = rect.y + cover_h + 8.0 * d;
        r.text(gl, batch, &card.title, cx, ty + 13.0 * d, tem, card_w, ink, tw);
        if !card.note.is_empty() {
            r.text(gl, batch, &card.note, cx, ty + 31.0 * d, mem, card_w, sub, mw);
        }
    }
}
