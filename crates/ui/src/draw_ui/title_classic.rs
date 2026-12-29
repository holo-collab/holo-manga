//! Classic MangaDetail screen (hero, actions, synopsis/genres, chapter list, FAB, pull-to-refresh)
//! plus title popup menu and chapter selection header/bar.

use manga_core::i18n::interpolate;
use manga_core::model::{ChapterItem, MangaItem};
use manga_core::ui::ui_parts::SEP;
use manga_core::ui::{AppState, TitleButton, TitleMenu};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::palette::{palette, Palette, Role};

use super::player::fmt_ms;
use super::widgets::{
    bar_fill, counted_tr, draw_centered_text, draw_cover_or_request, draw_heart_icon,
    draw_menu_icon, draw_person_icon, draw_pill_badge, draw_spinner, draw_translate_circle,
    draw_wait_mark, draw_wrapped_text, pill, MenuIcon, CARD_INSET, INSET_SHIFT,
};
use super::{bg, control_glass};

/// The title page's pop-up list (Download, More, or Filter & sort), hanging from its button.
fn draw_title_menu(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let Some(b) = st.title_menu_rect() else { return };
    let d = st.density;
    crate::parts::draw_menu_frame(batch, pal, d, b, control_glass(st), bg(st));
    for (row, item) in st.title_menu_rows() {
        let text_x = row.x + 16.0 * d;
        let room = row.w - 32.0 * d - if item.tick.is_some() { 28.0 * d } else { 0.0 };
        let ink = if item.act == manga_core::ui::TitleAct::Header { Rgba::hex(pal.sub) } else { Rgba::hex(pal.text) };
        r.text(gl, batch, &item.label, text_x, row.y + row.h * 0.5 + 5.0 * d, pal.px(Role::RowTitle, d), room, ink, pal.weight(Role::RowTitle));
        if let Some(on) = item.tick {
            crate::parts::draw_tick(batch, pal, d, row.x + row.w - 26.0 * d, row.y + row.h * 0.5, on);
        }
    }
}

/// The title page's header while chapters are being picked: a cross to stop, how many
/// are picked, and "Select all".
pub(super) fn draw_selection_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let hb = st.header_bottom();
    batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(bar_fill(st, palette(st))), 0.0);
    let title = st.selected_words();
    crate::library_draw::draw_selection_bar_header(gl, r, batch, st, &title, false);
}

/// The bar along the bottom while chapters are picked: one button per action.
fn draw_selection_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let bar = st.selection_bar();
    let Some(&(first, _)) = bar.first() else { return };
    let d = st.density;
    batch.rect(Rect::new(0.0, first.y, st.width, first.h + st.bot_ins), Rgba::hex(bar_fill(st, pal)), 0.0);
    if !pal.round {
        batch.rect(Rect::new(0.0, first.y, st.width, d), Rgba::hex(pal.accent).with_alpha(0.6), 0.0);
    }
    let size = pal.px(Role::Chip, d);
    for (rect, action) in bar {
        let lbl = action.label(st.desktop);
        let room = rect.w - 10.0 * d;
        let lines: Vec<&str> = if r.measure(lbl, size, rect.w * 2.0, pal.weight(Role::Chip)) > room {
            match lbl.split_once(' ') {
                Some((a, b)) => vec![a, b],
                None => vec![lbl],
            }
        } else {
            vec![lbl]
        };
        let line_h = 16.0 * d;
        let top = rect.y + rect.h * 0.5 - line_h * lines.len() as f32 * 0.5 + 12.0 * d;
        let alpha = if st.selection_enabled(action) { 1.0 } else { 0.4 };
        for (i, line) in lines.iter().enumerate() {
            draw_centered_text(gl, r, batch, line, rect.x, rect.w, top + i as f32 * line_h, size, room, Rgba::hex(pal.accent).with_alpha(alpha), pal.weight(Role::Chip));
        }
    }
}

pub(super) fn draw_manga_detail(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.page_bottom() - hb).max(1.0);
    let Some(m) = st.detail_manga.clone() else { return };
    let view = st.title_rows_view();
    let visible_chs = &*view.rows;
    let two_pane = st.detail_is_two_pane();
    let left_w = if two_pane { st.detail_left_pane_w() } else { st.width };
    let info_y0 = if two_pane { hb } else { hb - st.scroll_y };

    if two_pane || info_y0 + 180.0 * d >= hb {
        draw_detail_hero(gl, r, batch, st, pal, &m, left_w, info_y0);
    }
    if two_pane || info_y0 + 245.0 * d >= hb {
        draw_detail_actions(gl, r, batch, st, pal, &m, left_w, info_y0);
    }
    let cur_local = draw_detail_synopsis_and_genres(gl, r, batch, st, pal, &m, two_pane, left_w, hb, info_y0);

    let ch_h = 60.0 * d;
    let (ch_x, ch_w, ch_hdr_screen_y, ch_list_top_y, ch_clip_top) = if two_pane {
        batch.rect(Rect::new(left_w, hb, d, view_h + st.bot_ins), Rgba::hex(pal.div), 0.0);
        let list_view_h = (view_h - 48.0 * d).max(1.0);
        let lines = visible_chs.len().div_ceil(st.title_cols().0.max(1));
        st.max_scroll = (lines as f32 * ch_h + 96.0 * d - list_view_h).max(0.0);
        (left_w + d, st.width - left_w - d, hb, hb + 48.0 * d - st.scroll_y, hb + 48.0 * d)
    } else {
        let hdr_local = cur_local.max(manga_core::ui::DETAIL_CH_HDR_MIN * d);
        st.detail_ch_hdr_y = hdr_local;
        let total_h = hdr_local + 48.0 * d + visible_chs.len() as f32 * ch_h + 96.0 * d;
        st.max_scroll = (total_h - view_h).max(0.0);
        (0.0, st.width, info_y0 + hdr_local, info_y0 + hdr_local + 48.0 * d, hb)
    };

    draw_detail_chapters(gl, r, batch, st, pal, visible_chs, two_pane, ch_x, ch_w, ch_h, ch_list_top_y, ch_clip_top);
    draw_detail_chapters_header(gl, r, batch, st, pal, visible_chs, view.dedup_count, ch_x, ch_w, ch_hdr_screen_y);
    draw_detail_fab(gl, r, batch, st, pal, two_pane, left_w, &view.fab_parts);

    match st.title_body() {
        manga_core::ui::TitleBody::Loading => {
            let t = Rgba::hex(pal.track).with_alpha(pal.track_alpha);
            for k in 0..4 {
                let y = ch_list_top_y + k as f32 * ch_h;
                batch.rect(Rect::new(ch_x + 16.0 * d, y + 14.0 * d, ch_w * 0.5, 14.0 * d), t, 0.0);
                batch.rect(Rect::new(ch_x + 16.0 * d, y + 36.0 * d, ch_w * 0.3, 10.0 * d), t, 0.0);
            }
        }
        manga_core::ui::TitleBody::Failed => {
            batch.rect(Rect::new(0.0, hb, st.width, (st.height - hb).max(0.0)), Rgba::hex(bg(st)), 0.0);
            crate::title_draw::draw_failed(gl, r, batch, st, pal);
        }
        manga_core::ui::TitleBody::Content => {}
    }

    if st.title_menu.is_some() && st.dl_sheet().is_none() {
        draw_title_menu(gl, r, batch, st);
    }
    draw_selection_bar(gl, r, batch, st);
    draw_detail_pull_refresh(batch, st, pal);
}

#[allow(clippy::too_many_arguments)]
fn draw_detail_hero(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    m: &MangaItem,
    left_w: f32,
    info_y0: f32,
) {
    let d = st.density;
    if !pal.round {
        batch.rect(Rect::new(0.0, info_y0, left_w, 174.0 * d), Rgba::hex(pal.surface_lo), 0.0);
    }
    let cov = Rect::new(16.0 * d, info_y0 + 14.0 * d, 102.0 * d, 150.0 * d);
    let key = m.cover_key();
    draw_cover_or_request(r, batch, st, pal, cov, pal.r_cover * d, false, m.source_id, &key, &m.thumbnail_url);

    let tx = 132.0 * d;
    let tw = (left_w - tx - 16.0 * d).max(60.0);
    let title_lines = draw_wrapped_text(gl, r, batch, &m.title, tx, info_y0 + 34.0 * d, pal.px(Role::Heading, d), 21.0 * d, tw, 3, Rgba::hex(pal.text), pal.weight(Role::Heading));
    let mut meta_y = info_y0 + 38.0 * d + title_lines as f32 * 21.0 * d;
    st.detail_author_names.clear();
    let names = manga_core::ui::author_names(&m.author);
    if !names.is_empty() {
        draw_person_icon(batch, tx + 5.0 * d, meta_y - 4.0 * d, d, Rgba::hex(pal.sub));
        let (em, weight) = (pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
        let (nx, room) = (tx + 15.0 * d, (tw - 15.0 * d).max(30.0));
        let sep = r.measure(", ", em, room, weight);
        let spans = manga_core::ui::lay_out_names(&names, &mut |t| r.measure(t, em, room, weight), sep, room);
        for (i, sp) in spans.iter().enumerate() {
            r.text(gl, batch, &sp.name, nx + sp.x, meta_y, em, sp.w, Rgba::hex(pal.accent), weight);
            if i + 1 < spans.len() {
                r.text(gl, batch, ",", nx + sp.x + sp.w, meta_y, em, 12.0, Rgba::hex(pal.sub), weight);
            }
            st.detail_author_names.push((Rect::new(nx + sp.x, meta_y - 15.0 * d, sp.w, 22.0 * d), sp.name.clone()));
        }
        meta_y += 20.0 * d;
    }
    let src_name = st.source_display_name(m.source_id);
    let status = m.status_line(&src_name, SEP);
    r.text(gl, batch, &status, tx, meta_y, pal.px(Role::Chip, d), tw, Rgba::hex(pal.accent), pal.weight(Role::Chip));
}

#[allow(clippy::too_many_arguments)]
fn draw_detail_actions(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    m: &MangaItem,
    left_w: f32,
    info_y0: f32,
) {
    let d = st.density;
    let act_y = info_y0 + 180.0 * d;
    let act_h = 58.0 * d;
    for (b, kind) in st.title_action_buttons() {
        let cx = b.x + b.w * 0.5;
        let iy = b.y + 20.0 * d;
        let open = match kind {
            TitleButton::Download => st.title_menu == Some(TitleMenu::Download),
            TitleButton::Info => st.title_info_modal.is_some(),
            TitleButton::More => st.title_menu == Some(TitleMenu::More),
            TitleButton::Library => false,
        };
        let col = match kind {
            TitleButton::Library if !m.in_library => Rgba::hex(pal.sub),
            _ => Rgba::hex(pal.accent),
        };
        if open {
            batch.rect(Rect::new(b.x + 6.0 * d, b.y, b.w - 12.0 * d, b.h), Rgba::hex(pal.accent).with_alpha(0.14), if pal.round { 16.0 * d } else { 0.0 });
        }
        let lbl = match kind {
            TitleButton::Library => {
                draw_heart_icon(batch, cx, iy, d, col, m.in_library);
                if m.in_library { st.tr("In library") } else { st.tr("Add to library") }
            }
            TitleButton::Download => {
                draw_menu_icon(batch, pal, cx, iy, d, MenuIcon::Download, col);
                st.tr("Download")
            }
            TitleButton::Info => {
                crate::glass::draw_line_icon(batch, crate::glass::LineIcon::Info, cx, iy, 20.0 * d, col);
                st.tr("Info")
            }
            TitleButton::More => {
                for k in [-1.0f32, 0.0, 1.0] {
                    batch.circle(cx + k * 7.0 * d, iy, 2.4 * d, col);
                }
                st.tr("More")
            }
        };
        draw_centered_text(gl, r, batch, lbl, b.x, b.w, b.y + 46.0 * d, pal.px(Role::Button, d), b.w - 4.0 * d, col, pal.weight(Role::Button));
    }
    batch.rect(Rect::new(16.0 * d, act_y + act_h, left_w - 32.0 * d, d), Rgba::hex(pal.row_div), 0.0);
}

#[allow(clippy::too_many_arguments)]
fn draw_detail_synopsis_and_genres(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    m: &MangaItem,
    two_pane: bool,
    left_w: f32,
    hb: f32,
    info_y0: f32,
) -> f32 {
    let d = st.density;
    let syn_key = (m.id, m.description.len(), m.genre.len(), st.detail_desc_expanded, two_pane, left_w.to_bits(), d.to_bits());
    thread_local! {
        static SYN_HEIGHT: std::cell::Cell<Option<((i64, usize, usize, bool, bool, u32, u32), f32, f32)>> = const { std::cell::Cell::new(None) };
    }
    if !two_pane
        && let Some((k, cached_desc_b, cached_cur)) = SYN_HEIGHT.with(|c| c.get())
        && k == syn_key
        && info_y0 + cached_cur < hb
    {
        st.detail_desc_bottom_y = cached_desc_b;
        st.detail_genre_chips.clear();
        st.detail_genre_more = None;
        st.detail_genre_less = None;
        return cached_cur;
    }
    let mut cur_local = 248.0 * d;
    if !m.description.trim().is_empty() {
        let max_lines = if two_pane { 12 } else if st.detail_desc_expanded { 14 } else { 3 };
        let desc_lines = draw_wrapped_text(
            gl, r, batch, m.description.trim(),
            16.0 * d, info_y0 + cur_local + 14.0 * d,
            pal.px(Role::RowDesc, d), 17.0 * d, left_w - 32.0 * d, max_lines,
            Rgba::hex(pal.sub), pal.weight(Role::RowDesc),
        );
        cur_local += desc_lines as f32 * 17.0 * d + 10.0 * d;
        if !two_pane {
            let exp_lbl = if st.detail_desc_expanded { st.tr("▲ Show less") } else { st.tr("▼ Show more") };
            r.text(gl, batch, exp_lbl, 16.0 * d, info_y0 + cur_local + 13.0 * d, pal.px(Role::SectionLabel, d), 120.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
        }
        let cp_lbl = st.tr("Copy text");
        let cp_w = r.measure(cp_lbl, pal.px(Role::Chip, d), 118.0 * d, pal.weight(Role::Chip)) + 14.0 * d;
        let cp_x = left_w - cp_w - 16.0 * d;
        batch.rect(Rect::new(cp_x, info_y0 + cur_local - 1.0 * d, cp_w, 22.0 * d), Rgba::hex(pal.accent).with_alpha(0.16), pill(pal, 22.0 * d));
        r.text(gl, batch, cp_lbl, cp_x + 7.0 * d, info_y0 + cur_local + 14.0 * d, pal.px(Role::Chip, d), cp_w - 8.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Chip));
        cur_local += 28.0 * d;
    }
    st.detail_desc_bottom_y = cur_local;

    st.detail_genre_chips.clear();
    st.detail_genre_more = None;
    st.detail_genre_less = None;
    let tags = manga_core::ui::tag_words(&m.genre);
    if !tags.is_empty() {
        let (em, weight) = (pal.px(Role::Chip, d), pal.weight(Role::Chip));
        let area_w = (left_w - 32.0 * d).max(1.0);
        let widths: Vec<f32> = tags.iter().map(|t| r.measure(t, em, 140.0 * d, weight) + 16.0 * d).collect();
        let max_rows = if st.detail_desc_expanded { usize::MAX } else if two_pane && st.desktop { 2 } else { 1 };
        let plus_w = |n: usize, r: &mut Renderer| r.measure(&format!("+{n}"), em, 140.0 * d, weight) + 16.0 * d;
        let (mut rects, plus, mut rows) = manga_core::ui::fold_chips(&widths, area_w, max_rows, &mut |n| plus_w(n, r), d);
        let was_folded = st.detail_desc_expanded && manga_core::ui::fold_chips(&widths, area_w, if two_pane && st.desktop { 2 } else { 1 }, &mut |n| plus_w(n, r), d).1.is_some();
        let mut less_rel = None;
        if was_folded {
            let mut w2 = widths.clone();
            w2.push(r.measure(manga_core::ui::SHOW_LESS, em, 140.0 * d, weight) + 16.0 * d);
            let (all2, _, rows2) = manga_core::ui::fold_chips(&w2, area_w, usize::MAX, &mut |n| plus_w(n, r), d);
            less_rel = all2.last().copied();
            rows = rows2;
            rects.truncate(widths.len());
        }
        let gy0 = cur_local + 4.0 * d;
        let row_step = manga_core::ui::GENRE_ROW_DP * d;
        let place = |rel: Rect| Rect::new(16.0 * d + rel.x, info_y0 + gy0 + (rel.y / row_step).round() * 30.0 * d, rel.w, 24.0 * d);
        let chip = |rect: Rect, label: &str, r: &mut Renderer, batch: &mut Batch| {
            batch.rect(rect, Rgba::hex(pal.card), pill(pal, rect.h));
            batch.outline(rect, Rgba::hex(pal.accent).with_alpha(0.32), pill(pal, rect.h), 1.0 * d);
            r.text(gl, batch, label, rect.x + 8.0 * d, rect.y + 16.0 * d, em, rect.w - 10.0 * d, Rgba::hex(pal.text), weight);
        };
        for (rel, tag) in rects.iter().zip(&tags) {
            let rect = place(*rel);
            chip(rect, tag, r, batch);
            st.detail_genre_chips.push((rect, tag.clone()));
        }
        if let Some((rel, n)) = plus {
            let rect = place(rel);
            chip(rect, &format!("+{n}"), r, batch);
            st.detail_genre_more = Some((rect, n));
        }
        if let Some(rel) = less_rel {
            let rect = place(rel);
            chip(rect, manga_core::ui::SHOW_LESS, r, batch);
            st.detail_genre_less = Some(rect);
        }
        cur_local = gy0 + (rows.saturating_sub(1)) as f32 * 30.0 * d + 34.0 * d;
    }
    SYN_HEIGHT.with(|c| c.set(Some((syn_key, st.detail_desc_bottom_y, cur_local))));
    cur_local
}

#[allow(clippy::too_many_arguments)]
fn draw_detail_chapters(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    visible_chs: &[ChapterItem],
    two_pane: bool,
    ch_x: f32,
    ch_w: f32,
    ch_h: f32,
    ch_list_top_y: f32,
    ch_clip_top: f32,
) {
    let d = st.density;
    if let Some(err) = st.detail_error.as_ref() {
        if st.detail_chapters.is_empty() {
            r.text(gl, batch, err, ch_x + 16.0 * d, ch_list_top_y + 24.0 * d, pal.px(Role::RowDesc, d), ch_w - 32.0 * d, Rgba::hex(pal.error_text), pal.weight(Role::RowDesc));
        }
    }

    let modern = pal.round;
    if modern && !visible_chs.is_empty() {
        crate::parts::draw_list_card_clipped_at(batch, pal, d, ch_x, ch_w, ch_list_top_y, visible_chs.len(), ch_h, CARD_INSET, (ch_clip_top, st.height));
    }
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    let wide_cols = two_pane && st.title_cols().0 > 1;
    let anime_row = st.detail_manga.as_ref().is_some_and(|m| m.kind == 1);
    let selecting = st.selecting_chapters();
    let tl_circle = st.shows_translate_circle() && !selecting;

    let ch_h_safe = ch_h.max(1.0);
    let cols_n = if wide_cols { st.title_cols().0.max(1) } else { 1 };
    let first_r = ((ch_clip_top - ch_list_top_y) / ch_h_safe).floor().max(0.0) as usize;
    let last_r = ((st.height - ch_list_top_y) / ch_h_safe).ceil().max(0.0) as usize + 1;
    let start_i = (first_r * cols_n).min(visible_chs.len());
    let end_i = (last_r * cols_n).min(visible_chs.len());
    let mut vis: Vec<(usize, f32, f32, f32)> = Vec::with_capacity(end_i.saturating_sub(start_i));
    for row in start_i..end_i {
        let (rx, rw, rel) = if wide_cols { st.classic_chapter_cell(row) } else { (ch_x, ch_w, row as f32 * ch_h) };
        let cy = ch_list_top_y + rel;
        if cy + ch_h < ch_clip_top || cy > st.height {
            continue;
        }
        vis.push((row, rx, rw, cy));
    }

    // Layer 1: all row backgrounds, dividers, unread dots, progress tracks, and end-glyph icons together
    for &(row, ch_x, ch_w, cy) in &vis {
        let ch = &visible_chs[row];
        let picked = st.chapter_is_selected(ch.id);
        if modern {
            if picked {
                crate::parts::draw_row_highlight(batch, pal, d, Rect::new(ch_x + 10.0 * d + sh, cy + 2.0 * d, ch_w - 20.0 * d - 2.0 * sh, ch_h - 5.0 * d), Rgba::hex(pal.accent).with_alpha(0.16), 14.0, None);
            }
            if row > 0 {
                crate::parts::draw_divider(batch, pal, d, ch_x + 22.0 * d + sh, ch_x + ch_w - 22.0 * d - sh, cy - d);
            }
        } else {
            batch.rect(Rect::new(ch_x, cy, ch_w, ch_h - d), Rgba::hex(bg(st)), 0.0);
            if picked {
                crate::parts::draw_row_highlight(batch, pal, d, Rect::new(ch_x, cy, ch_w, ch_h - d), Rgba::hex(pal.accent).with_alpha(0.16), 0.0, None);
            }
            crate::parts::draw_card_divider(batch, pal, d, Rect::new(ch_x, cy, ch_w, ch_h), cy + ch_h - d);
        }
        if !ch.read {
            batch.rect(Rect::new(ch_x + 16.0 * d + sh, cy + 20.0 * d, 6.0 * d, 6.0 * d), Rgba::hex(pal.accent), pill(pal, 6.0 * d));
        }
        if let Some(frac) = AppState::episode_progress(ch) {
            let bw = ch_w - 32.0 * d - 2.0 * sh;
            batch.rect(Rect::new(ch_x + 16.0 * d + sh, cy + ch_h - 3.0 * d, bw, 2.5 * d), Rgba::hex(pal.track).with_alpha(pal.track_alpha), 0.0);
            batch.rect(Rect::new(ch_x + 16.0 * d + sh, cy + ch_h - 3.0 * d, bw * frac.max(0.02), 2.5 * d), Rgba::hex(pal.accent), 0.0);
        } else if let Some(&(done, total)) = st.downloading_chapters.get(&ch.id)
            && total > 0
        {
            let frac = (done as f32 / total as f32).clamp(0.05, 1.0);
            batch.rect(Rect::new(ch_x + 16.0 * d, cy + ch_h - 3.0 * d, (ch_w - 32.0 * d) * frac, 2.5 * d), Rgba::hex(pal.accent), 0.0);
        }
        let btn_cx = ch_x + ch_w - 30.0 * d;
        let btn_cy = cy + ch_h * 0.5;
        if selecting {
            if picked {
                crate::parts::draw_check_circle(batch, btn_cx, btn_cy, d, Rgba::hex(pal.accent));
            } else {
                let b = Rect::new(btn_cx - 10.5 * d, btn_cy - 10.5 * d, 21.0 * d, 21.0 * d);
                batch.outline(b, Rgba::hex(pal.sub), 10.5 * d, 1.6 * d);
            }
        } else {
            crate::title_draw::draw_end_glyph(gl, r, batch, pal, d, st.chapter_end(ch), btn_cx, btn_cy);
        }
    }

    // Layer 2: all chapter titles, subtitles, and translate circles together in one UiFast run
    let title_em = pal.px(Role::RowTitle, d);
    let title_w = pal.weight(Role::RowTitle);
    let sub_em = pal.px(Role::RowDesc, d);
    let sub_w = pal.weight(Role::RowDesc);
    let mut sub = String::with_capacity(96);
    for &(row, ch_x, ch_w, cy) in &vis {
        let ch = &visible_chs[row];
        let tc = if ch.read { Rgba::hex(pal.sub) } else { Rgba::hex(pal.text) };
        let nx = if ch.read { ch_x + 16.0 * d + sh } else { ch_x + 28.0 * d + sh };
        let text_max_w = ((ch_x + ch_w) - nx - if tl_circle { 112.0 } else { 64.0 } * d).max(60.0);
        r.text(gl, batch, &ch.name, nx, cy + 27.0 * d, title_em, text_max_w, tc, title_w);

        sub.clear();
        if st.sharpening_chapters.contains(&ch.id) {
            sub.push_str(st.tr("Downloaded · Sharpening..."));
        } else if !ch.downloaded_path.is_empty() {
            sub.push_str(st.tr("Downloaded"));
        } else if anime_row && let Some(&(done, total)) = st.downloading_chapters.get(&ch.id) {
            sub.push_str(&st.episode_download_text_tr(done, total).1);
        } else {
            st.chapter_status(ch).write_words_if_download_tr(st, &mut sub);
        }
        let tl_text = if tl_circle { st.chapter_translate_text(ch) } else { None };
        let push_sep = |dst: &mut String, piece: &str| {
            if !dst.is_empty() {
                dst.push_str(SEP);
            }
            dst.push_str(piece);
        };
        if let Some(t) = tl_text.as_deref() {
            push_sep(&mut sub, t);
        }
        let group = manga_core::ui::shown_scanlator(&ch.scanlator);
        if !group.is_empty() {
            push_sep(&mut sub, group);
        }
        if ch.last_page_read > 0 && !ch.read {
            let novel_row = st.detail_manga.as_ref().is_some_and(|m| m.kind == 2);
            if novel_row {
                push_sep(&mut sub, &format!("{}%", manga_core::ui::novel_progress_pct(ch.last_page_read)));
            } else {
                push_sep(&mut sub, &interpolate(st.tr("Page {n}"), &[("n", &(ch.last_page_read + 1).to_string())]));
            }
        }
        if AppState::episode_progress(ch).is_some() {
            push_sep(&mut sub, &interpolate(st.tr("Stopped at {pos} of {total}"), &[("pos", &fmt_ms(ch.position_ms)), ("total", &fmt_ms(ch.duration_ms))]));
        }
        if !sub.is_empty() {
            let sub_col = if !ch.downloaded_path.is_empty() { Rgba::hex(pal.green) } else { Rgba::hex(pal.sub) };
            r.text(gl, batch, &sub, nx, cy + 47.0 * d, sub_em, text_max_w, sub_col, sub_w);
        }
        if tl_circle {
            let btn_cx = ch_x + ch_w - 30.0 * d;
            let btn_cy = cy + ch_h * 0.5;
            draw_translate_circle(gl, r, batch, st, ch, btn_cx - 48.0 * d, btn_cy, d, tl_text.as_deref());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_detail_chapters_header(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    visible_chs: &[ChapterItem],
    dedup_raw_count: usize,
    ch_x: f32,
    ch_w: f32,
    ch_hdr_screen_y: f32,
) {
    let d = st.density;
    batch.rect(Rect::new(ch_x, ch_hdr_screen_y, ch_w, 48.0 * d), Rgba::hex(bg(st)), 0.0);
    if !pal.round {
        batch.rect(Rect::new(ch_x, ch_hdr_screen_y + 47.0 * d, ch_w, d), Rgba::hex(pal.div), 0.0);
    }
    let dedup_count = if st.settings.dedup_chapters { dedup_raw_count } else { st.detail_chapters.len() };
    let anime_detail = st.detail_unit_plural() == "episodes";
    let sec_title = if st.detail_loading && st.detail_chapters.is_empty() {
        if anime_detail { st.tr("Loading episodes...").into() } else { st.tr("Loading chapters...").into() }
    } else if st.detail_unread_only {
        let n_str = visible_chs.len().to_string();
        if anime_detail { interpolate(st.tr("{n} unwatched"), &[("n", &n_str)]) } else { interpolate(st.tr("{n} unread"), &[("n", &n_str)]) }
    } else {
        counted_tr(st, dedup_count as i64, anime_detail)
    };
    let right_limit = st.detail_filter_button().map(|fb| fb.x).unwrap_or_else(|| st.detail_chip(0).0);
    let title_room = (right_limit - ch_x - 24.0 * d).max(60.0);
    r.text(gl, batch, &sec_title, ch_x + 16.0 * d, ch_hdr_screen_y + 30.0 * d, pal.px(Role::RowTitle, d), title_room, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    if st.detail_loading && st.detail_chapters.is_empty() {
        let tw = r.measure(&sec_title, pal.px(Role::RowTitle, d), title_room, pal.weight(Role::RowTitle)).min(title_room);
        let ph = st.spin_phase();
        draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, ch_x + 16.0 * d + tw + 8.0 * d, ch_hdr_screen_y + 24.0 * d);
    }

    if let Some(fb) = st.detail_filter_button() {
        let fb = Rect::new(fb.x, ch_hdr_screen_y + 6.0 * d, fb.w, fb.h);
        let lit = st.detail_filter_active() || st.title_menu == Some(TitleMenu::Filter);
        let col = if lit { pal.accent } else { pal.sub };
        draw_pill_badge(
            gl, r, batch, fb, pill(pal, fb.h), Some(Rgba::hex(col).with_alpha(if lit { 0.22 } else { 0.10 })), None,
            st.tr("Filter & sort"), ch_hdr_screen_y + 28.5 * d, pal.px(Role::Button, d), fb.w - 4.0 * d, Rgba::hex(col), pal.weight(Role::Button),
        );
    } else {
        let on = [st.settings.dedup_chapters, st.detail_unread_only, true];
        for (i, lit) in on.into_iter().enumerate() {
            let (cx, cw) = st.detail_chip(i);
            let col = if lit { pal.accent } else { pal.sub };
            let alpha = if i == 2 { 0.16 } else if lit { 0.22 } else { 0.10 };
            let chip = Rect::new(cx, ch_hdr_screen_y + 6.0 * d, cw, 36.0 * d);
            draw_pill_badge(
                gl, r, batch, chip, pill(pal, chip.h), Some(Rgba::hex(col).with_alpha(alpha)), None,
                st.detail_chip_label(i), ch_hdr_screen_y + 28.5 * d, pal.px(Role::Button, d), cw - 4.0 * d, Rgba::hex(col), pal.weight(Role::Button),
            );
        }
    }
}

fn draw_detail_fab(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, two_pane: bool, left_w: f32, fab_parts: &(String, String)) {
    let d = st.density;
    let Some(fab) = st.detail_fab_rect() else { return };
    if two_pane {
        batch.rect(Rect::new(0.0, fab.y - 12.0 * d, left_w, st.height - fab.y + 12.0 * d), Rgba::hex(bg(st)), 0.0);
    } else {
        batch.rect(Rect::new(0.0, fab.y, st.width, st.height - fab.y), Rgba::hex(bg(st)), 0.0);
    }
    let b = if two_pane { fab } else { Rect::new(12.0 * d, fab.y + 4.0 * d, fab.w - 24.0 * d, fab.h - 8.0 * d) };
    let (start, end) = fab_parts;
    let room = b.w - 24.0 * d;
    let flbl = r.shorten_keeping_end(start, end, pal.px(Role::Button, d), room, pal.weight(Role::Button));
    draw_pill_badge(
        gl, r, batch, b, (pal.r_button * d).min(b.h * 0.5), Some(Rgba::hex(pal.accent)), None,
        &flbl, b.y + b.h * 0.5 + 5.0 * d, pal.px(Role::Button, d), room, Rgba::hex(pal.on_main), pal.weight(Role::Button),
    );
}

fn draw_detail_pull_refresh(batch: &mut Batch, st: &mut AppState, pal: &Palette) {
    let d = st.density;
    let pull = st.pull_dist;
    if pull > 0.0 || st.detail_loading {
        let hb = st.header_bottom();
        let thr = st.pull_threshold();
        let cx = st.width * 0.5;
        let cy = if pull > 0.0 { hb + pull.min(thr * 1.5) - 4.0 * d } else { hb + 36.0 * d };
        let dia = crate::loading::LARGE_DP * d;
        if pull > 0.0 {
            crate::loading::draw_pull_ring(batch, pal, pull / thr, cx, cy, dia);
        } else {
            let ph = st.spin_phase();
            draw_spinner(batch, pal, &mut st.indicator_drawn, ph, cx, cy, dia);
        }
    }
}
