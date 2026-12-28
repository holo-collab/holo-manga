//! Drawing for the title page: the glass phone page (the cover with the name beside it, the
//! buttons, the description, the chapter rows with one end glyph each, the placeholders and
//! the failed page) and the parts both looks share (the download sheet, the glass menu and
//! the tray). Every place comes from `manga_core::ui` (see `ui_title.rs`), so a tap lands
//! where a thing is drawn. Text is wrapped and measured once and kept.

use std::fmt::Write;

use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_core::ui::{cap_name_lines, AppState, ChapterEnd, DlChoice, RowStatus, SelAction, TitleAct, TitleBody, TitleMenu, TitleRowGeom, TITLE_NAME_LINE_DP, TITLE_NAME_MAX_LINES};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::{bar_glass, bg, control_glass, wrap_lines};
use crate::glass::{self, Fill, LineIcon};
use crate::palette::{palette, Palette, Role};
use crate::parts::draw_cover_thumb;

const FILTER_LIT: f32 = 1.0;

/// The track colour of a placeholder or an empty ring.
fn track(pal: &Palette) -> Rgba {
    Rgba::hex(pal.track).with_alpha(pal.track_alpha)
}

/// The whole glass title page: the body for its state, the tab bar (or the tray) with the
/// page frosted into it, then the header on top.
pub(crate) fn draw_title_glass(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, screen: (i32, i32)) {
    let pal = palette(st);
    match st.title_body() {
        TitleBody::Content => draw_content(gl, r, batch, st, pal),
        TitleBody::Loading => {
            draw_skeleton(batch, st, pal);
            st.max_scroll = 0.0;
        }
        TitleBody::Failed => {
            draw_failed(gl, r, batch, st, pal);
            st.max_scroll = 0.0;
        }
    }
    batch.mark_controls();
    // Skip the floating bottom tab bar when the opaque mobile More Info sheet covers it completely,
    // avoiding wasted offscreen backdrop capture + blur passes on hidden glass behind the sheet.
    let covered_by_info_sheet = st.title_info_frame().is_some_and(|f| !f.hung);
    if !covered_by_info_sheet {
        // The bar, or the tray in its place; the page passing under it is what it blurs.
        crate::draw_ui::draw_subpage_bar(gl, r, batch, st, screen);
    }
    if (st.desk_title() || st.rail_on()) && st.title_tray_on() {
        // A computer, or a phone with the side rail, has no tab bar: the tray floats at the foot of the page.
        draw_title_tray(gl, r, batch, st);
    }
    draw_header(gl, r, batch, st, pal);
    draw_pull(batch, st, pal);
}

// ---- the page ----

/// The cover: placeholder, the book mark, then the picture once it is in.
fn draw_cover(r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, key: &str) {
    let d = st.density;
    if draw_cover_thumb(r, batch, pal, rect, pal.r_cover * d, key) {
        return;
    }
    let ask = st.detail_manga.as_ref().map(|m| (m.source_id, m.thumbnail_url.clone()));
    if let Some((sid, url)) = ask {
        if !url.is_empty() {
            st.request_cover_if_needed(sid, key, &url);
        }
    }
}

/// A button with an icon and its words centred together.
#[allow(clippy::too_many_arguments)]
fn draw_icon_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, label: &str, ink: Rgba, icon: impl FnOnce(&mut Renderer, &mut Batch, f32, f32)) {
    let d = st.density;
    crate::parts::draw_button_body(batch, pal, d, rect, None);
    let (em, weight) = (pal.px(Role::Button, d), pal.weight(Role::Button));
    // The words get everything but the icon, its gap and a few dp at each side.
    let room = (rect.w - 2.0 * 4.0 * d - 26.0 * d).max(8.0);
    let tw = if label.is_empty() { 0.0 } else { st.cached_text_w(label, em, || r.measure(label, em, room, weight)).min(room) };
    let total = if label.is_empty() { 20.0 * d } else { 20.0 * d + 6.0 * d + tw };
    let x0 = rect.x + (rect.w - total) * 0.5;
    icon(r, batch, x0 + 10.0 * d, rect.y + rect.h * 0.5);
    if !label.is_empty() {
        r.text(gl, batch, label, x0 + 26.0 * d, label_baseline(rect.y, rect.h, em), em, room, ink, weight);
    }
}

fn draw_content(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette) {
    let d = st.density;
    // When the opaque full-width mobile More Info sheet covers the lower screen, skip building
    // Title Detail cards/episodes/buttons that sit strictly below the sheet's top curve so they
    // never consume CPU text layout or GPU vertex/pipeline slots behind the modal.
    let sheet_clip_y = st
        .title_info_frame()
        .filter(|f| !f.hung && f.panel.x <= 1.0 && f.panel.w >= st.width - 1.0)
        .map(|f| f.panel.y + gp::SHEET_R_DP * d);
    let visible_above_sheet = |y: f32| sheet_clip_y.is_none_or(|sy| y < sy);
    let view = st.title_rows_view();
    let f = st.title_flow_with(&view);
    let ts = st.title_static();
    let hb = st.header_bottom();
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);

    // On a computer the cover, name and buttons stay while chapters are picked.
    let picking_now = st.selecting_chapters() && !st.desk_title() && !st.title_two_pane();
    if picking_now {
        // Picking: the hero is gone, the name is one plain line.
        let (nem, nweight) = (pal.px(Role::BigName, d), pal.weight(Role::BigName));
        r.text(gl, batch, &ts.name, f.name.x, label_baseline(f.name.y, f.name.h, nem), nem, f.name.w, ink, nweight);
    } else {
        draw_cover(r, batch, st, pal, f.cover, &ts.cover_key);

        // The name: top-aligned beside the cover, three lines at most, kept by width.
        let (nem, nweight) = (pal.px(Role::BigName, d), pal.weight(Role::BigName));
        let key = st.title_text_key(0, f.name.w, nem);
        let lines = match st.wrap_get(key) {
            Some(l) => l,
            None => {
                let name = ts.name.clone();
                let lines = cap_name_lines(wrap_lines(r, &name, nem, f.name.w, TITLE_NAME_MAX_LINES + 1, nweight), TITLE_NAME_MAX_LINES);
                st.wrap_put(key, lines)
            }
        };
        // A name with nothing in it still takes one line (that is what the layout counts).
        let name_lines = lines.len().max(1);
        if st.title_name_lines() != name_lines {
            // The buttons (on a computer) and the author line (everywhere) sit under the name:
            // now it is measured, draw once more.
            st.set_name_lines_measured(name_lines);
            st.spinner_drawn = true;
        }
        for (i, line) in lines.iter().enumerate() {
            r.text(gl, batch, line, f.name.x, label_baseline(f.name.y + i as f32 * TITLE_NAME_LINE_DP * d, TITLE_NAME_LINE_DP * d, nem), nem, f.name.w, ink, nweight);
        }
        let (author, status) = AppState::title_meta_in(&f, lines.len(), d);
        let mem = pal.px(Role::RowDesc, d);
        draw_author_names(gl, r, batch, st, pal, author, mem);
        r.text(gl, batch, &ts.status, status.x, label_baseline(status.y, status.h, mem), mem, status.w, sub, pal.weight(Role::RowDesc));

        // The description: two lines folded, all of it open.
        if let Some(dr) = f.desc.filter(|dr| visible_above_sheet(dr.y)) {
            let (em, weight) = (pal.px(Role::Body, d), pal.weight(Role::Body));
            let (kfull, kfold) = (st.title_text_key(2, dr.w, em), st.title_text_key(1, dr.w, em));
            let full = match st.wrap_get(kfull) {
                Some(l) => l,
                None => {
                    let text = st.detail_manga.as_ref().map(|m| manga_core::model::plain_description(&m.description).replace('\n', " ")).unwrap_or_default();
                    st.wrap_put(kfull, wrap_lines(r, &text, em, dr.w, manga_core::ui::TITLE_DESC_MAX_LINES, weight))
                }
            };
            let shown = if st.detail_desc_expanded {
                full.clone()
            } else {
                match st.wrap_get(kfold) {
                    Some(l) => l,
                    None => {
                        let text = st.detail_manga.as_ref().map(|m| manga_core::model::plain_description(&m.description).replace('\n', " ")).unwrap_or_default();
                        st.wrap_put(kfold, wrap_lines(r, &text, em, dr.w, st.title_desc_folded_lines(), weight))
                    }
                }
            };
            if st.title_desc_total_lines() != full.len() {
                // The layout was made from a guess: now it is measured, draw once more.
                st.set_desc_lines_measured(full.len());
                st.spinner_drawn = true;
            }
            let lh = manga_core::ui::TITLE_DESC_LINE_DP * d;
            for (i, line) in shown.iter().enumerate() {
                r.text(gl, batch, line, dr.x, label_baseline(dr.y + i as f32 * lh, lh, em), em, dr.w, sub, weight);
            }
        }
        if let Some(g) = f.genre.filter(|g| visible_above_sheet(g.y)) {
            draw_genre(gl, r, batch, st, pal, g);
        }
    }

    // "142 chapters" and the filter.
    // (The label's words start 16 inside the card's edge; the card is 16 in from the page's.)
    let (cl, cw) = (f.card.x - gp::SIDE_DP * d, f.card.w + 2.0 * gp::SIDE_DP * d);
    let mut buf = std::mem::take(&mut st.note_buf);
    if visible_above_sheet(f.label.y) {
        buf.clear();
        let unit = st.detail_unit_plural();
        if st.detail_unread_only {
            let _ = write!(buf, "{} {}", view.rows.len(), if unit == "episodes" { "unwatched" } else { "unread" });
        } else {
            let _ = write!(buf, "{} {}", view.rows.len(), if view.rows.len() == 1 { unit.trim_end_matches('s') } else { unit });
        }
        crate::parts::draw_section_label_box(gl, r, batch, pal, d, cl, f.label.y, cw - 2.0 * gp::LABEL_X_DP * d - 44.0 * d, &buf);
        if !picking_now {
            let lit = st.detail_filter_active() || st.title_menu == Some(TitleMenu::Filter);
            let fc = if lit { Rgba::hex(pal.accent) } else { sub };
            let from = batch.len();
            glass::draw_line_icon_cached(gl, r, batch, LineIcon::Filter, f.filter.x + f.filter.w * 0.5, f.filter.y + f.filter.h * 0.5, 20.0 * d, fc);
            // The ink's right edge stands where the rows' end glyphs' does (the same rule as the chevrons).
            glass::snap_ink_right(batch, from, f.filter.x + f.filter.w - gp::END_BOX_OVER_DP * d);
        }
    }
    let _ = FILTER_LIT;

    // The card and its rows draw BEFORE the glass hero buttons so backdrop captures see all chapters
    // under both the hero controls and the floating bottom bar instead of an empty black background.
    let card_vis_bot = sheet_clip_y.unwrap_or(st.height);
    if visible_above_sheet(f.card.y) {
        if f.cols > 1 && !view.rows.is_empty() {
            // Side by side, each column is a card of its own, as tall as its rows.
            let per_col = AppState::title_col_lines(&f);
            let clip = (0.0, card_vis_bot);
            for c in 0..f.cols {
                let lines = view.rows.len().saturating_sub(c * per_col).min(per_col);
                if lines > 0 {
                    let x = f.card.x + c as f32 * (f.col_w + f.gap);
                    crate::parts::draw_card_clipped(batch, pal, d, Rect::new(x, f.card.y, f.col_w, lines as f32 * f.row_h), clip);
                }
            }
        } else {
            crate::parts::draw_card_clipped(batch, pal, d, f.card, (0.0, card_vis_bot));
        }
        if view.rows.is_empty() {
            let msg = st.title_empty_words();
            let em = pal.px(Role::Body, d);
            let w = r.measure(msg, em, f.card.w - 32.0 * d, pal.weight(Role::Body));
            r.text(gl, batch, msg, f.card.x + (f.card.w - w) * 0.5, label_baseline(f.card.y, f.card.h, em), em, f.card.w - 32.0 * d, sub, pal.weight(Role::Body));
        } else {
            let bottom = card_vis_bot;
        let picking = st.selecting_chapters();
        let (tem, dem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
        let (tw, dw) = (pal.weight(Role::RowTitle), pal.weight(Role::RowDesc));
        let (t_off, d_off) = crate::parts::row_base(pal, gp::ROW_MIN_TWO_DP, 1);
        // On a computer the rows go up under the header (it washes them), so they are drawn to the top.
        let cull_top = if st.desk_under_glass() || st.title_two_pane() { 0.0 } else { hb };
        let per_col = AppState::title_col_lines(&f);
        let first = (((cull_top - f.card.y) / f.row_h).floor().max(0.0)) as usize;
        let last = ((((bottom - f.card.y) / f.row_h).ceil().max(0.0)) as usize + 1).min(per_col);
        // Down the first column, then the next: only the visible lines of each column.
        let order = (0..f.cols).flat_map(|c| (first..last).map(move |line| c * per_col + line)).filter(|i| *i < view.rows.len());
        for i in order {
            let g = st.title_row_geom_in(&f, i);
            if g.row.y > bottom {
                continue;
            }
            let ch = &view.rows[i];
            if i % per_col != 0 {
                // The kit's line starts at the words and stops short of the card's edge; Classic's
                // runs the row's whole width.
                let (x0, x1) = if pal.round { (g.text_x, g.row.x + g.row.w - gp::ROW_PAD_X_DP * d) } else { (g.row.x, g.row.x + g.row.w) };
                crate::parts::draw_divider(batch, pal, d, x0, x1, g.row.y);
            }
            draw_row_lead_end(gl, r, batch, st, pal, &g, ch.id, st.chapter_end(ch), picking);
            // The name (grey once read) and the line under it: the date, then the state.
            let status = st.chapter_status(ch);
            buf.clear();
            buf.push_str(&view.subs[i]);
            if status != RowStatus::None {
                if !buf.is_empty() {
                    buf.push_str(" · ");
                }
                status.write_words_tr(st, &mut buf);
            }
            if let Some(frac) = AppState::episode_progress(ch) {
                let _ = frac;
                if !buf.is_empty() {
                    buf.push_str(" · ");
                }
                buf.push_str(&manga_core::i18n::interpolate(st.tr("Stopped at {pos} of {total}"), &[("pos", &crate::draw_ui::fmt_ms(ch.position_ms)), ("total", &crate::draw_ui::fmt_ms(ch.duration_ms))]));
            }
            let name_ink = if ch.read { sub } else { ink };
            // Alone, the name sits in the middle of the row (the end mark is centred on the same line).
            let name_y = if buf.is_empty() { label_baseline(g.row.y, g.row.h, tem) } else { g.row.y + t_off * d };
            r.text(gl, batch, &ch.name, g.text_x, name_y, tem, g.text_w, name_ink, tw);
            r.text(gl, batch, &buf, g.text_x, g.row.y + d_off * d, dem, g.text_w, sub, dw);
            if let Some(t) = g.translate {
                let text = st.chapter_translate_text(ch);
                crate::draw_ui::draw_translate_circle(gl, r, batch, st, ch, t.x + t.w * 0.5, t.y + t.h * 0.5, d, text.as_deref());
            }
        }
    }
    }
    st.note_buf = buf;

    if !picking_now {
        // These buttons sit over the solid hero background (never over scrolling chapters), so
        // drawing them as flat glass avoids an extra full-screen backdrop capture pass per frame.
        crate::grow::flat_lenses(|| {
            // Continue (the page's one main action), or "You're up to date".
            if let (Some(main), Some((start, end))) = (f.main.filter(|m| visible_above_sheet(m.y)), view.main.as_ref()) {
                crate::parts::draw_button_body(batch, pal, d, main, Some(pal.main));
                let (em, weight) = (pal.px(Role::PrimaryButton, d), pal.weight(Role::PrimaryButton));
                let room = (main.w - 2.0 * 20.0 * d - 26.0 * d).max(8.0);
                let key = st.title_text_key(3, room, em);
                let words = match st.wrap_get(key) {
                    Some(w) => w,
                    None => st.wrap_put(key, vec![r.shorten_keeping_end(start, end, em, room, weight)]),
                };
                let tw = st.cached_text_w(&words[0], em, || r.measure(&words[0], em, room, weight)).min(room);
                let x0 = main.x + (main.w - (26.0 * d + tw)) * 0.5;
                let on = Rgba::hex(pal.on_main);
                glass::draw_line_icon_cached(gl, r, batch, LineIcon::PlayOutline, x0 + 9.0 * d, main.y + main.h * 0.5, 18.0 * d, on);
                r.text(gl, batch, &words[0], x0 + 26.0 * d, label_baseline(main.y, main.h, em), em, room, on, weight);
            } else if let Some(n) = f.note.filter(|n| visible_above_sheet(n.y)) {
                let msg = st.tr("You're up to date");
                let em = pal.px(Role::Body, d);
                let w = st.cached_text_w(msg, em, || r.measure(msg, em, n.w, pal.weight(Role::Body)));
                r.text(gl, batch, msg, n.x + (n.w - w) * 0.5, label_baseline(n.y, n.h, em), em, n.w, sub, pal.weight(Role::Body));
            }

            // In library (tinted when on) and Download.
            // Both are plain glass buttons (the kit has no flat tinted one): "In library" names a state, not
            // the page's main action, so it is not filled either; its tick is the only difference.
            if visible_above_sheet(f.library.y) {
                let on = st.title_library_on();
                if on {
                    draw_icon_button(gl, r, batch, st, pal, f.library, st.tr("In library"), ink, |_r, b, cx, cy| glass::draw_check(b, cx, cy, 20.0 * d, 2.0 * d, ink));
                } else {
                    draw_icon_button(gl, r, batch, st, pal, f.library, st.tr("Add to library"), ink, |r, b, cx, cy| glass::draw_line_icon_cached(gl, r, b, LineIcon::Plus, cx, cy, 20.0 * d, ink));
                }
            }
            if f.download.w > 0.0 && visible_above_sheet(f.download.y) {
                let dl_busy = st.detail_chapters.iter().any(|c| st.downloading_chapters.contains_key(&c.id));
                if dl_busy {
                    let ph = st.spin_phase();
                    st.indicator_drawn = true;
                    draw_icon_button(gl, r, batch, st, pal, f.download, st.tr("Download"), ink, |_r, b, cx, cy| {
                        crate::parts::draw_tinted_spinner(b, pal, ph, cx, cy, 16.0 * d, ink);
                    });
                } else {
                    draw_icon_button(gl, r, batch, st, pal, f.download, st.tr("Download"), ink, |r, b, cx, cy| glass::draw_line_icon_cached(gl, r, b, LineIcon::Down, cx, cy, 20.0 * d, ink));
                }
            }

            // Tracking: the third button while a tracker is signed in (the count alone when narrow).
            if f.third.w > 0.0 && visible_above_sheet(f.third.y) {
                let (full, short) = st.title_tracking_words();
                let label = if f.third_short { short } else { full };
                draw_icon_button(gl, r, batch, st, pal, f.third, &label, ink, |r, b, cx, cy| glass::draw_line_icon_cached(gl, r, b, LineIcon::Chapters, cx, cy, 20.0 * d, ink));
            }
            // Info: on-demand multi-site ratings, details, characters, related & recommendations modal.
            if f.info.w > 0.0 && visible_above_sheet(f.info.y) {
                draw_icon_button(gl, r, batch, st, pal, f.info, st.tr("Info"), ink, |r, b, cx, cy| glass::draw_line_icon_cached(gl, r, b, LineIcon::Info, cx, cy, 20.0 * d, ink));
            }
        });
    }

    st.max_scroll = if st.spinner_drawn {
        st.title_max_scroll_from(&st.title_flow_with(&view))
    } else {
        st.title_max_scroll_from(&f)
    };
}

/// The lead (a tick while picking) and the one end glyph of a row.
#[allow(clippy::too_many_arguments)]
fn draw_row_lead_end(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, g: &TitleRowGeom, id: i64, end: ChapterEnd, picking: bool) {
    let d = st.density;
    if picking {
        if let Some(l) = g.lead {
            crate::parts::draw_tick(batch, pal, d, l.x + l.w * 0.5, l.y + l.h * 0.5, st.chapter_is_selected(id));
        }
        return;
    }
    let Some(b) = g.end else { return };
    let right = b.x + b.w - gp::END_BOX_OVER_DP * d;
    let cy = b.y + b.h * 0.5;
    let sub = Rgba::hex(pal.sub);
    match end {
        ChapterEnd::Download => glass::draw_end_icon_cached(gl, r, batch, LineIcon::Down, right, cy, 20.0 * d, sub),
        ChapterEnd::Waiting => glass::draw_end_icon_cached(gl, r, batch, LineIcon::Clock, right, cy, 20.0 * d, sub),
        ChapterEnd::Retry => glass::draw_end_icon_cached(gl, r, batch, LineIcon::Retry, right, cy, 20.0 * d, Rgba::hex(pal.red)),
        _ => {
            let from = batch.len();
            draw_end_glyph(gl, r, batch, pal, d, end, b.x + b.w * 0.5, cy);
            glass::snap_ink_right(batch, from, right);
        }
    }
}

/// One end glyph, 20 across, centred at (cx, cy).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_end_glyph(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, end: ChapterEnd, cx: f32, cy: f32) {
    let sub = Rgba::hex(pal.sub);
    match end {
        ChapterEnd::Download => glass::draw_line_icon_cached(gl, r, batch, LineIcon::Down, cx, cy, 20.0 * d, sub),
        ChapterEnd::None => {}
        ChapterEnd::Waiting => glass::draw_line_icon_cached(gl, r, batch, LineIcon::Clock, cx, cy, 20.0 * d, sub),
        ChapterEnd::Done => glass::draw_downloaded_mark(batch, pal, d, cx, cy),
        ChapterEnd::Retry => glass::draw_line_icon_cached(gl, r, batch, LineIcon::Retry, cx, cy, 20.0 * d, Rgba::hex(pal.red)),
        ChapterEnd::Ring(p) => {
            // A ring: the track, then the share downloaded from the top, clockwise.
            let r = 8.5 * d;
            let w = 2.0 * d;
            batch.outline_raw(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0), track(pal), r, w);
            if p > 0 {
                let n = ((p as usize * 36) / 100).max(2);
                let col = Rgba::hex(pal.main);
                let mut prev = (cx, cy - r);
                for i in 1..=n {
                    let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * (p as f32 / 100.0) * i as f32 / n as f32;
                    let next = (cx + r * a.cos(), cy + r * a.sin());
                    batch.stroke(prev.0, prev.1, next.0, next.1, w * 1.2, col);
                    prev = next;
                }
            }
        }
    }
}

/// The author line: each name in the accent colour (a name opens the "search for this" list),
/// a grey ", " between them. Where each name sits is measured once and kept.
fn draw_author_names(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, line: Rect, em: f32) {
    let weight = pal.weight(Role::RowDesc);
    if !st.author_spans_ready() {
        st.ensure_author_spans(&mut |t| r.measure(t, em, line.w, weight));
        st.spinner_drawn = true;
    }
    let Some(spans) = st.title_author_spans() else { return };
    let (accent, sub) = (Rgba::hex(pal.accent), Rgba::hex(pal.sub));
    let base = label_baseline(line.y, line.h, em);
    for (i, s) in spans.iter().enumerate() {
        r.text(gl, batch, &s.name, line.x + s.x, base, em, s.w, accent, weight);
        if i + 1 < spans.len() {
            r.text(gl, batch, ",", line.x + s.x + s.w, base, em, 12.0, sub, weight);
        }
    }
}

/// The tags under the description: the first row while it is folded, with "+N" for the rest,
/// all of them once it is open. Laid out once for this width.
fn draw_genre(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, area: Rect) {
    let d = st.density;
    let em = pal.px(Role::Chip, d);
    if !st.genre_chips_ready() {
        let weight = pal.weight(Role::Chip);
        st.ensure_genre_layout(&mut |t| r.measure(t, em, area.w, weight));
        st.spinner_drawn = true;
    }
    let Some(layout) = st.title_genre_layout() else { return };
    let (chips, plus, _) = layout.shown(st.detail_desc_expanded);
    let less = layout.less.as_ref().filter(|_| st.detail_desc_expanded);
    for c in chips.iter().chain(plus.map(|(c, _)| c)).chain(less) {
        let rect = Rect::new(area.x + c.rel.x, area.y + c.rel.y, c.rel.w, c.rel.h);
        crate::parts::draw_chip(gl, r, batch, pal, d, rect, &c.tag, false);
    }
}

// ---- placeholders and the failed page ----

fn draw_skeleton(batch: &mut Batch, st: &AppState, pal: &Palette) {
    let d = st.density;
    let sk = st.title_skeleton();
    let t = track(pal);
    let radii = [12.0, 10.0, 10.0, 6.0, 6.0, 24.0, 22.0, 22.0, 7.0, 7.0];
    for (rect, rad) in sk.iter().zip(radii) {
        batch.rect(*rect, t, rad * d);
    }
    crate::parts::draw_card(batch, pal, d, sk[10]);
    let row_h = gp::ROW_MIN_TWO_DP * d;
    for k in 1..4 {
        crate::parts::draw_divider(batch, pal, d, sk[10].x, sk[10].x + sk[10].w, sk[10].y + k as f32 * row_h);
    }
    for (k, rect) in sk[11..].iter().enumerate() {
        batch.rect(*rect, t, if k % 2 == 0 { 7.0 } else { 6.0 } * d);
    }
}

/// The failed page: an icon, the headline, the help, Try again and Open in browser.
pub(crate) fn draw_failed(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette) {
    let d = st.density;
    let (Some(e), Some((head, tip))) = (st.title_error_layout(), st.title_error_words()) else { return };
    if pal.round {
        batch.rect(e.icon, glass::ctl_fill(pal), 20.0 * d);
    } else {
        batch.rect(e.icon, Rgba::hex(pal.raised), 0.0);
    }
    glass::draw_line_icon(batch, LineIcon::Alert, e.icon.x + e.icon.w * 0.5, e.icon.y + e.icon.h * 0.5, 28.0 * d, Rgba::hex(pal.sub));
    let cx = e.title.x + e.title.w * 0.5;
    let (tem, bem) = (pal.px(Role::SubTitle, d), pal.px(Role::Body, d));
    let tw = r.measure(&head, tem, e.title.w, pal.weight(Role::SubTitle));
    r.text(gl, batch, &head, cx - tw * 0.5, label_baseline(e.title.y, e.title.h, tem), tem, e.title.w, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    for (i, line) in wrap_lines(r, &tip, bem, e.text.w, e.lines, pal.weight(Role::Body)).iter().enumerate() {
        let lw = r.measure(line, bem, e.text.w, pal.weight(Role::Body));
        r.text(gl, batch, line, cx - lw * 0.5, label_baseline(e.text.y + i as f32 * 21.0 * d, 21.0 * d, bem), bem, e.text.w, Rgba::hex(pal.sub), pal.weight(Role::Body));
    }
    crate::parts::draw_button_loading(gl, r, batch, pal, st, e.open, st.tr("Try again"), ButtonKind::Primary, false, st.detail_loading);
    crate::parts::draw_button(gl, r, batch, pal, d, e.second, st.tr("Open in browser"), ButtonKind::Quiet, false);
    if let Some(b) = st.title_switch_button(&e) {
        crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("Switch source"), ButtonKind::Quiet, false);
    }
}

// ---- the header ----

fn draw_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette) {
    let d = st.density;
    let desk = st.desk_title();
    let scrolled = st.title_scrolled() && !desk;
    let frosted = crate::draw_ui::glass_on(st);
    // A computer's right part (the description, the tags, the chapters) scrolls under the header
    // like the phone's page: its edge washes and blurs it where the right capsule is. The left
    // column (cover, name, buttons) stays put and has nothing passing under it, so the wash
    // starts at the right part.
    let desk_scrolled = desk && st.header_edge_on();
    if scrolled {
        let ramp = st.fade_ramp();
        let no_status = crate::library_draw::status_area(st) <= 0.0;
        if !(frosted && no_status && ramp >= 0.999) {
            // The rows passing under the header are blurred and washed with the page colour.
            glass::draw_header_edge(batch, pal, crate::library_draw::edge_rect(st), crate::library_draw::edge_solid(st), st.header_bottom(), 24.0 * st.density, crate::library_draw::status_area(st), frosted, bg(st), ramp);
        }
        if frosted && no_status {
            // No tall status area to be solid over: the title row is solid all the same.
            glass::draw_header_row_solid(batch, crate::library_draw::edge_rect(st), st.header_bottom(), 24.0 * st.density, bg(st), ramp);
        }
    } else if desk_scrolled {
        let from = st.title_flow().card.x - gp::SIDE_DP * d;
        let e = crate::library_draw::edge_rect(st);
        glass::draw_header_edge(batch, pal, Rect::new(from, e.y, (st.width - from).max(1.0), e.h), crate::library_draw::edge_solid(st), st.header_bottom(), 24.0 * st.density, crate::library_draw::status_area(st), frosted, bg(st), st.edge_amount());
    }
    let fill = if (scrolled || desk_scrolled) && frosted { Fill::Frost } else { control_glass(st) };
    let under = bg(st);
    let ink = glass::glass_ink(pal, false);
    if st.selecting_chapters() {
        let w = glass::text_capsule_words(r, pal, d, st.tr("Select all"));
        st.set_header_words_w(w);
        let h = st.header_rects();
        let close = h.lead.unwrap_or_default();
        glass::draw_capsule(batch, pal, d, close, fill, under);
        glass::draw_cross(batch, close.x + close.w * 0.5, close.y + close.h * 0.5, d, ink);
        glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], st.tr("Select all"), fill, under, ink);
        let words = st.selected_words();
        glass::draw_header_title(gl, r, batch, pal, d, &h, &words, Role::SubTitle, pal.px(Role::SubTitle, d), Rgba::hex(pal.text));
        return;
    }
    let h = st.header_rects();
    let back = h.lead.unwrap_or_default();
    let form = st.back_form();
    glass::draw_capsule_formed(batch, pal, d, back, fill, under, form);
    glass::draw_back_chevron(batch, back.x + back.w * 0.5, back.y + back.h * 0.5, d, ink.with_alpha(ink.0[3] * form));
    if let Some(t) = h.trailing {
        // While the menu is drawn it IS the capsule's glass: no button glass under it.
        if !st.more_capsule_is_menu() {
            glass::draw_capsule(batch, pal, d, t, fill, under);
        }
        let b = h.boxes[h.n_boxes.saturating_sub(1)];
        let more = st.more_button_ink();
        glass::draw_dots(batch, b.x + b.w * 0.5, b.y + b.h * 0.5, 20.0 * d, ink.with_alpha(more));
        if desk && h.n_boxes > 1 {
            // A computer's Refresh (a phone pulls the page down).
            let b = h.boxes[0];
            crate::draw_ui::draw_refresh_icon(batch, pal, b.x + b.w * 0.5, b.y + b.h * 0.5, d, ink.with_alpha(more), Rgba::hex(crate::draw_ui::glass_over(pal, under)));
        }
        if st.detail_airing_bell_shown() {
            let bell_idx = if desk { 1 } else { 0 };
            if bell_idx < h.n_boxes {
                let bb = h.boxes[bell_idx];
                let (cx, cy) = (bb.x + bb.w * 0.5, bb.y + bb.h * 0.5);
                if st.detail_airing_bell_on() {
                    crate::draw_ui::draw_tab_icon_filled_cached(gl, r, batch, manga_core::ui::MainTab::Updates, cx, cy, d, 20.0, Rgba::hex(pal.accent));
                } else {
                    crate::draw_ui::draw_tab_icon(batch, manga_core::ui::MainTab::Updates, cx, cy - 11.0 * d, d, ink.with_alpha(more), true);
                }
            }
        }
    }
    if st.title_header_name().is_some() {
        let name = st.title_static().name.clone();
        let em = crate::draw_ui::sub_title_px(r, st, pal, &name, h.title_room);
        glass::draw_header_title(gl, r, batch, pal, d, &h, &name, Role::SubTitle, em, Rgba::hex(pal.text));
    }
}

/// Pulling the page down: a circle that fills, then spins while the refresh runs.
fn draw_pull(batch: &mut Batch, st: &mut AppState, pal: &Palette) {
    let pull = st.pull_dist;
    if pull <= 0.0 && !(st.detail_loading && st.title_body() == TitleBody::Content) {
        return;
    }
    let d = st.density;
    let hb = st.header_bottom();
    let thr = st.pull_threshold();
    // In two panes the page is pulled down on the right one, so the circle is over it.
    let cx = if st.title_two_pane() { let f = st.title_flow(); f.card.x + f.card.w * 0.5 } else { st.width * 0.5 };
    let cy = if pull > 0.0 { hb + pull.min(thr * 1.5) - 4.0 * d } else { hb + 36.0 * d };
    let dia = crate::loading::LARGE_DP * d;
    if pull > 0.0 {
        crate::loading::draw_pull_ring(batch, pal, pull / thr, cx, cy, dia);
    } else {
        let ph = st.spin_phase();
        crate::draw_ui::draw_spinner(batch, pal, &mut st.indicator_drawn, ph, cx, cy, dia);
    }
}

// ---- the tray ----

fn tray_icon(a: SelAction) -> LineIcon {
    match a {
        SelAction::MarkRead => LineIcon::Eye,
        SelAction::MarkUnread => LineIcon::EyeOff,
        SelAction::Download => LineIcon::Down,
        SelAction::DeleteDownloads => LineIcon::Trash,
        SelAction::EarlierRead => LineIcon::Clock,
    }
}

/// The tray that takes the tab bar's place while chapters are picked. An action that cannot
/// do anything for what is picked is dim; a word too wide for its column goes on two lines.
pub(crate) fn draw_title_tray(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let d = st.density;
    let bar = if st.desk_title() || st.rail_on() { st.full_bar_rect() } else { st.nav_bar_rect() };
    glass::draw_bar(batch, pal, d, bar, bar_glass(st), bg(st));
    let em = pal.px(Role::NavLabel, d);
    let weight = pal.weight(Role::NavLabel);
    for (item, act) in st.selection_bar() {
        let on = st.selection_enabled(act);
        let danger = act == SelAction::DeleteDownloads;
        let ink = if danger { Rgba::hex(if glass::is_dark(pal) { pal.red } else { pal.error_text }) } else { glass::glass_ink(pal, false) };
        let ink = if on { ink } else { ink.with_alpha(0.38) };
        let label = st.tr(act.tray_label_for(st.desk_title(), st.detail_manga.as_ref().is_some_and(|m| m.kind == 1)));
        let room = (item.w - 4.0 * d).max(8.0);
        let lines: [&str; 2] = if r.measure(label, em, room * 4.0, weight) > room { label.split_once(' ').map_or([label, ""], |(a, b)| [a, b]) } else { [label, ""] };
        let n = if lines[1].is_empty() { 1.0 } else { 2.0 };
        let group = (gp::BAR_ICON_DP + gp::BAR_GAP_DP) * d + n * gp::BAR_WORD_H_DP * d;
        let top = item.y + (item.h - group) * 0.5;
        let cx = item.x + item.w * 0.5;
        glass::draw_line_icon(batch, tray_icon(act), cx, top + gp::BAR_ICON_DP * d * 0.5, gp::BAR_ICON_DP * d, ink);
        for (i, line) in lines.iter().filter(|l| !l.is_empty()).enumerate() {
            let lw = r.measure(line, em, room, weight);
            let wy = top + (gp::BAR_ICON_DP + gp::BAR_GAP_DP) * d + i as f32 * gp::BAR_WORD_H_DP * d;
            r.text(gl, batch, line, cx - lw * 0.5, label_baseline(wy, gp::BAR_WORD_H_DP * d, em), em, room, ink, weight);
        }
    }
}

// ---- the sheet and the menu ----

/// What is drawn over the page: the download sheet (both looks, on a phone) or the glass menu.
pub(crate) fn draw_title_overlays(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let screen = (st.window_w() as i32, st.height as i32);
    if st.dl_sheet().is_none() && st.title_flow_on() && (st.title_menu.is_some() || st.menu_ghost.is_some()) {
        draw_glass_menu(gl, r, batch, st, screen);
    }
}

/// How a sheet or menu lying over the page is filled: with Frosted glass on, the page behind
/// it is blurred into it (captured now, for this one piece, and only while it is open);
/// otherwise the plain glass colour.
pub(crate) fn frost_over_page(st: &AppState) -> glass::Fill {
    control_glass(st)
}

/// The Download list as the glass panel that grows out of the Download button.
pub(crate) fn draw_dl_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, manga_core::ui::PanelKind::Download) else { return };
    let from = batch.len();
    if let Some(sh) = st.dl_sheet() {
        crate::grow::flat_lenses(|| draw_dl_content(gl, r, batch, st, &sh));
    }
    crate::grow::finish(batch, st, &view, from, crate::grow::page_frame(st));
}

/// The words, rows and Cancel button of the Download list (the glass or the plain box is under
/// them).
fn draw_dl_content(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, sh: &manga_core::ui::DlSheet) {
    let pal = palette(st);
    let d = st.density;
    let ink = Rgba::hex(pal.text);
    let gink = glass::glass_ink(pal, false);
    let sub_ink = if pal.round { Rgba::hex(pal.sub) } else { gink };
    let em = pal.px(Role::SubTitle, d);
    if let Some(bar) = &sh.bar {
        crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, pal, bar, st.tr("Download"), control_glass(st), bg(st));
    } else {
        r.text(gl, batch, st.tr("Download"), sh.sheet.x + 20.0 * d, label_baseline(sh.sheet.y + (8.0 + gp::GRAB_H_DP + 8.0 + 4.0) * d, 21.0 * d, em), em, sh.sheet.w - 40.0 * d, ink, pal.weight(Role::SubTitle));
    }
    let rows = st.dl_rows();
    let (tem, dem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    for (i, (row, c)) in sh.rows.iter().zip(rows.iter()).enumerate() {
        let pick = c.choice == DlChoice::Pick;
        let g = gp::row_grid(*row, gp::RowLead::Icon, if pick { gp::RowEnd::Glyph } else { gp::RowEnd::None }, d);
        let alpha = if c.enabled { 1.0 } else { 0.4 };
        if i > 0 {
            if sh.bar.is_some() {
                // The kit's line: from the words to 16 short of the sheet's edge.
                crate::parts::draw_card_divider_from(batch, pal, d, *row, row.y, g.text_x);
            } else {
                batch.rect(Rect::new(row.x, row.y, row.w, d), Rgba::hex(pal.text).with_alpha(0.08), 0.0);
            }
        }
        if let Some(l) = g.lead {
            let icon = if pick { LineIcon::Select } else { LineIcon::Down };
            glass::draw_lead_icon(batch, icon, l.x + l.w * 0.5, l.y + l.h * 0.5, 22.0 * d, ink.with_alpha(alpha));
        }
        if let Some(e) = g.end {
            if sh.bar.is_some() {
                crate::parts::draw_row_chevron(batch, pal, d, e);
            } else {
                glass::draw_end_icon(batch, LineIcon::Chev, e.x + e.w - gp::END_BOX_OVER_DP * d, e.y + e.h * 0.5, 18.0 * d, sub_ink);
            }
        }
        if c.sub.is_empty() {
            let (t, _) = crate::parts::row_base(pal, gp::ROW_MIN_TWO_DP, 0);
            r.text(gl, batch, &c.title, g.text_x, row.y + t * d, tem, g.text_w, ink.with_alpha(alpha), pal.weight(Role::RowTitle));
        } else {
            let (t, ds) = crate::parts::row_base(pal, gp::ROW_MIN_TWO_DP, 1);
            r.text(gl, batch, &c.title, g.text_x, row.y + t * d, tem, g.text_w, ink.with_alpha(alpha), pal.weight(Role::RowTitle));
            r.text(gl, batch, &c.sub, g.text_x, row.y + ds * d, dem, g.text_w, sub_ink.with_alpha(alpha), pal.weight(Role::RowDesc));
        }
    }
    if sh.bar.is_none() {
        crate::parts::draw_button(gl, r, batch, pal, d, sh.cancel, st.tr("Cancel"), ButtonKind::Quiet, false);
    }
}

fn menu_icon(act: TitleAct) -> Option<LineIcon> {
    Some(match act {
        TitleAct::AddToCategory => LineIcon::Tag,
        TitleAct::MarkAllRead => LineIcon::Eye,
        TitleAct::OpenWebsite => LineIcon::Globe,
        TitleAct::FindElsewhere => LineIcon::Search,
        TitleAct::RemoveFromLibrary => LineIcon::Trash,
        TitleAct::Migrate => LineIcon::Retry,
        TitleAct::Tracking => LineIcon::Chapters,
        TitleAct::CopyTitle | TitleAct::SelectText => LineIcon::Copy,
        TitleAct::SearchLibrary | TitleAct::SearchSource | TitleAct::SearchAll => LineIcon::Search,
        _ => return None,
    })
}

/// How much of a line the growing glass `m` has come under, 0 to 1.
pub(crate) use holo_glass::overlays::grow::line_covered;

/// One line of the shared glass menu, whoever opened it.
pub(crate) struct GlassLine {
    pub rect: Rect,
    pub label: String,
    pub icon: Option<LineIcon>,
    pub lock: bool,
    pub danger: bool,
    /// A line that only says what the others are about (grey).
    pub heading: bool,
    /// Some(on): a tick at the end when on.
    pub tick: Option<bool>,
    pub rule_before: bool,
    /// A thin rule on the line's top edge (lines that touch, with no gap for one).
    pub rule_tight: bool,
    /// Greyed, with what it needs written under it.
    pub note: Option<String>,
}

/// The one glass menu: the shape that grows out of its source (place, size and corner move
/// together, thicker as it grows, words arriving late), and its lines in ink. The title page's
/// More and Filter, a Settings row's list and a held cover's menu all draw through here.
/// `from` is the finished menu's box (where the lines are); `shape` is where the glass is now.
pub(crate) fn draw_glass_lines(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, from: Rect, shape: &manga_core::motion::MenuShape, lines: &[GlassLine]) {
    let pal = palette(st);
    let d = st.density;
    // Not yet formed (or just gone): the source is all there is; a half-formed pale bubble over
    // it would only hide it.
    if shape.materialise < manga_core::motion::MENU_DRAWN_FROM {
        return;
    }
    let m = Rect::new(shape.x, shape.y, shape.w, shape.h);
    let live = manga_draw::glass::Live { materialise: shape.materialise, thickness: shape.thickness, ..Default::default() };
    crate::parts::draw_menu_frame_live(batch, pal, d, m, shape.radius, frost_over_page(st), bg(st), live);
    draw_lines_only(gl, r, batch, st, from, shape, lines, 1.0);
}

/// The lines of a glass menu on the glass that is already drawn, faded by `fade` (a list that is
/// changing into another one fades out while the other fades in).
pub(crate) fn draw_lines_only(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, from: Rect, shape: &manga_core::motion::MenuShape, lines: &[GlassLine], fade: f32) {
    let pal = palette(st);
    let d = st.density;
    if shape.materialise < manga_core::motion::MENU_DRAWN_FROM || shape.words * fade <= 0.01 {
        return;
    }
    let m = Rect::new(shape.x, shape.y, shape.w, shape.h);
    // The lines keep their places in the finished menu, carried along with its top left corner.
    let (dx, dy) = (shape.x - from.x, shape.y - from.y);
    let (em, mem) = (pal.px(Role::RowTitle, d), pal.px(Role::Meta, d));
    let lines_from = batch.len();
    for line in lines {
        let rect = Rect::new(line.rect.x + dx, line.rect.y + dy, line.rect.w, line.rect.h);
        let a = shape.words * fade * line_covered(m, rect);
        if a <= 0.004 {
            continue;
        }
        if line.rule_before {
            crate::parts::draw_menu_rule(batch, pal, d, m, rect.y - gp::MENU_RULE_DP * d, a);
        }
        if line.rule_tight {
            crate::parts::draw_menu_rule(batch, pal, d, m, rect.y - 4.0 * d, a * 0.6);
        }
        if let Some(note) = &line.note {
            let item_h = gp::MENU_ITEM_H_DP * d;
            let grey = Rgba::hex(glass::field_hint_ink(pal));
            r.text(gl, batch, &line.label, rect.x + 16.0 * d, label_baseline(rect.y, item_h, em), em, rect.w - 32.0 * d, grey.with_alpha(grey.0[3] * 0.7 * a), pal.weight(Role::RowTitle));
            let wrapped = crate::draw_ui::wrap_lines(r, note, mem, rect.w - 32.0 * d, 2, pal.weight(Role::Meta));
            for (k, l) in wrapped.iter().enumerate() {
                r.text(gl, batch, l, rect.x + 16.0 * d, rect.y + item_h - 2.0 * d + (k as f32 + 0.8) * 14.0 * d, mem, rect.w - 32.0 * d, grey.with_alpha(grey.0[3] * a), pal.weight(Role::Meta));
            }
            continue;
        }
        let ink = if line.danger { Rgba::hex(if glass::is_dark(pal) { pal.red } else { pal.error_text }) } else if line.heading { Rgba::hex(if pal.round { pal.sub } else { pal.glass_ink }) } else { Rgba::hex(pal.text) };
        let col = ink.with_alpha(ink.0[3] * a);
        let mut x = rect.x + 16.0 * d;
        if let Some(icon) = line.icon {
            glass::draw_line_icon(batch, icon, x + 10.0 * d, rect.y + rect.h * 0.5, 20.0 * d, col);
            x += 32.0 * d;
        } else if line.lock {
            glass::draw_lock(batch, x + 10.0 * d, rect.y + rect.h * 0.5, d, col);
            x += 32.0 * d;
        }
        let room = (rect.x + rect.w - 16.0 * d - x - if line.tick.is_some() { 26.0 * d } else { 0.0 }).max(8.0);
        r.text(gl, batch, &line.label, x, label_baseline(rect.y, rect.h, em), em, room, col, pal.weight(Role::RowTitle));
        if line.tick == Some(true) {
            glass::draw_check(batch, rect.x + rect.w - 16.0 * d - 9.0 * d, rect.y + rect.h * 0.5, 18.0 * d, 2.0 * d, Rgba::hex(pal.accent).with_alpha(a));
        }
    }
    // A list that scrolls inside its box shows only what is inside it.
    if st.choice_menu.is_some() && st.choice_scroll_max() > 0.0 {
        batch.clip_y(lines_from, m.y + 4.0 * d, m.y + m.h - 4.0 * d);
    }
}

/// A glass list from a control (a Settings row's value): its lines for the shared menu, a rule
/// between each.
pub(crate) fn draw_pop_menu(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let Some(view) = st.pop_view() else { return };
    if view.panel.is_some() {
        return;
    }
    let shape = st.pop_shape(&view);
    let pal = palette(st);
    // The dim comes in and goes out with the spring (the page itself is not blurred or washed).
    if view.dim {
        let from = batch.len();
        glass::draw_scrim(batch, pal, Rect::new(0.0, 0.0, st.width, st.height));
        let a = st.motion.pop.x.clamp(0.0, 1.0);
        batch.map_range(from, batch.len(), |mut i| {
            for c in &mut i.color {
                *c *= a;
            }
            i
        });
    }
    // The held cover lifts from its place in the grid to the preview place with the menu's spring.
    if let (Some(c), Some(now)) = (view.cover.as_ref(), st.pop_cover_now(&view)) {
        let p = st.motion.pop.x.clamp(0.0, 1.0);
        let from = batch.len();
        crate::library_draw::draw_lifted_cover(gl, r, batch, st, &c.item, now, c.name, p, shape.words);
        if st.motion.reduced {
            let a = p;
            batch.map_range(from, batch.len(), |mut i| {
                for ch in &mut i.color {
                    *ch *= a;
                }
                i
            });
        }
    }
    let to_lines = |v: &manga_core::ui::PopView| -> Vec<GlassLine> {
        v.lines
            .iter()
            .enumerate()
            .map(|(i, l)| GlassLine {
                rect: l.rect,
                label: l.label.clone(),
                icon: l.act.and_then(crate::library_draw::menu_icon),
                lock: false,
                danger: l.danger,
                heading: false,
                tick: if v.tight_rules || l.on { Some(l.on) } else { None },
                rule_before: l.rule_before,
                rule_tight: v.tight_rules && i > 0,
                note: l.note.clone(),
            })
            .collect()
    };
    let lines = to_lines(&view);
    // Its inside just changed to another list: the glass follows the new rows (see `pop_shape`),
    // the old words fade out as the new ones fade in.
    if let Some(prev) = st.pop_swap_prev() {
        let k = st.motion.swap.x.clamp(0.0, 1.0);
        draw_glass_lines_faded(gl, r, batch, st, view.rect, &shape, &lines, k);
        draw_lines_only(gl, r, batch, st, prev.rect, &shape, &to_lines(prev), 1.0 - k);
        return;
    }
    draw_glass_lines(gl, r, batch, st, view.rect, &shape, &lines);
}

/// `draw_glass_lines` with the lines faded in by `fade`.
fn draw_glass_lines_faded(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, from: Rect, shape: &manga_core::motion::MenuShape, lines: &[GlassLine], fade: f32) {
    if shape.materialise < manga_core::motion::MENU_DRAWN_FROM {
        return;
    }
    let pal = palette(st);
    let m = Rect::new(shape.x, shape.y, shape.w, shape.h);
    let live = manga_draw::glass::Live { materialise: shape.materialise, thickness: shape.thickness, ..Default::default() };
    crate::parts::draw_menu_frame_live(batch, pal, st.density, m, shape.radius, frost_over_page(st), bg(st), live);
    draw_lines_only(gl, r, batch, st, from, shape, lines, fade);
}

/// The glass menu of the header's More (and of the filter): icon, words, a rule before
/// the red line, a tick at the end of a line that is on.
fn draw_glass_menu(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, _screen: (i32, i32)) {
    let Some(view) = st.title_menu_view() else { return };
    let shape = st.title_menu_shape(&view);
    let lines: Vec<GlassLine> = view
        .rows
        .iter()
        .map(|(rect, item)| GlassLine {
            rect: *rect,
            label: item.label.clone(),
            icon: menu_icon(item.act),
            lock: item.act == TitleAct::TogglePrivate,
            danger: item.danger,
            heading: item.act == TitleAct::Header,
            tick: item.tick,
            rule_before: item.rule_before,
            rule_tight: false,
            note: None,
        })
        .collect();
    draw_glass_lines(gl, r, batch, st, view.rect, &shape, &lines);
}
