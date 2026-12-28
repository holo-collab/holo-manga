//! Drawing for the glass pages of the tabs: Updates, History and their dialog and pill. Every
//! place comes from `manga_core::ui` (see `ui_updates.rs`, `ui_history.rs`), so a tap lands
//! where a thing is drawn. Rows are on the shared row grid: a 44 by 66 cover at 16 in, the
//! words at 88, and the end glyph in a 44 box centred 26 from the card's edge.

use std::fmt::Write;

use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::{AppState, HistoryRow, UpdRowParts, UpdatesRow};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::{bg, control_glass};
use crate::glass::{self, LineIcon};
use crate::palette::{palette, Palette, Role};
use crate::parts::draw_cover_thumb;

// ---- shared pieces of a glass row ----

// Card, divider, and cover-thumb drawing live in `crate::parts`.

/// A row's name and grey line, centred as a block in the 90 high row. A greyed name is a
/// row that was read. When `shorten_time` is set and `desc` ends with a time after `" · "`
/// (`"Chapter 106 · page 3 · 11:48"`), the chapter name shrinks first with an ellipsis so the
/// time stays whole.
const HISTORY_NAME_SHARE: f32 = 0.6;

#[allow(clippy::too_many_arguments)]
fn draw_two_lines(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, parts: &UpdRowParts, title: &str, desc: &str, greyed: bool, shorten_time: bool) {
    draw_two_lines_in(gl, r, batch, pal, d, parts, title, desc, greyed, shorten_time, gp::THUMB_ROW_DP);
}

#[allow(clippy::too_many_arguments)]
fn draw_two_lines_in(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, parts: &UpdRowParts, title: &str, desc: &str, greyed: bool, shorten_time: bool, block_h_dp: f32) {
    let (t, ds) = crate::parts::row_base(pal, block_h_dp, 1);
    let ink = Rgba::hex(if greyed { pal.sub } else { pal.text });
    r.text(gl, batch, title, parts.text_x, parts.row.y + t * d, pal.px(Role::RowTitle, d), parts.text_w, ink, pal.weight(Role::RowTitle));
    let (em, weight, col, base) = (pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc), Rgba::hex(pal.sub), parts.row.y + ds * d);
    let Some(at) = shorten_time.then(|| time_tail_start(desc)).flatten() else {
        r.text(gl, batch, desc, parts.text_x, base, em, parts.text_w, col, weight);
        return;
    };
    let (head, tail) = desc.split_at(at);
    let full = r.measure(desc, em, parts.text_w * 4.0, weight);
    if full <= parts.text_w {
        r.text(gl, batch, desc, parts.text_x, base, em, parts.text_w, col, weight);
        return;
    }
    let mut tail = tail;
    let tail_w = r.measure(tail, em, parts.text_w * 4.0, weight);
    if tail_w > parts.text_w * (1.0 - HISTORY_NAME_SHARE) {
        if let Some(t) = tail.rfind(" · ").filter(|t| *t > 0) {
            tail = &tail[t..];
        }
    }
    let shortened = r.shorten_keeping_end(head, tail, em, parts.text_w, weight);
    r.text(gl, batch, &shortened, parts.text_x, base, em, parts.text_w + 2.0 * d, col, weight);
}

/// Where the end of a History grey line that must stay whole begins: the " · 11:48" of an anime
/// line, the " · page 3 · 11:48" of a manga one (a chapter's own words may hold " · " too, so only a
/// "page N" part just before the time goes with it). None when there is no " · " at all.
fn time_tail_start(desc: &str) -> Option<usize> {
    let time_at = desc.rfind(" · ")?;
    let head = &desc[..time_at];
    match head.rfind(" · ") {
        Some(p) if head[p + " · ".len()..].starts_with("page ") => Some(p),
        _ => Some(time_at),
    }
}

/// The middle of an end glyph's 44 box.
fn end_centre(b: Rect) -> (f32, f32) {
    (b.x + b.w * 0.5, b.y + b.h * 0.5)
}

// ---- Updates ----

/// The Updates page: the note line, then a label and a card for each day.
pub(crate) fn draw_updates(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    // Where the page starts at its top (under the control that scrolls with it), and how high
    // a row may go: up under the scrolled header, which washes and blurs it.
    let hb = st.page_top();
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let view_h = (st.bottom_bar_top() - hb).max(1.0);
    let view = st.updates_view();
    let (groups, layout) = (&view.groups, &view.layout);
    let content_h = view.content_h;
    // A wide window flows the cards into columns: each is its own card, with no rules.
    let wide = st.updates_columns().0 > 1;
    st.max_scroll = (content_h + 16.0 * d - view_h).max(0.0);
    let (top, bottom) = (hb - st.scroll_y, st.content_bottom());
    let (left, cw) = (st.content_left(), st.content_width());
    let (card_x, card_w) = (left + gp::SIDE_DP * d, (cw - 2.0 * gp::SIDE_DP * d).max(1.0));
    let draw_clock: &dyn Fn(&mut Batch, Rect, Rgba) = &|b, rect, col| glass::draw_line_icon(b, LineIcon::Clock, rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, rect.w, col);
    // The day cards behind their rows.
    let mut open: Option<(f32, f32)> = None;
    for c in view.cells.iter().filter(|_| wide) {
        if matches!(c.row, UpdatesRow::Item(_)) && top + c.y + c.h >= cull && top + c.y <= bottom {
            crate::parts::draw_card(batch, pal, d, Rect::new(c.x, top + c.y, c.w, c.h));
        }
    }
    for (ry, rh, row) in layout.iter().filter(|_| !wide) {
        if matches!(row, UpdatesRow::Item(_)) {
            open = Some((open.map_or(*ry, |(a, _)| a), ry + rh));
        } else if let Some((a, b)) = open.take() {
            if top + b >= cull && top + a <= bottom {
                crate::parts::draw_card_clipped(batch, pal, d, Rect::new(card_x, top + a, card_w, b - a), (cull, bottom));
            }
        }
    }
    if let Some((a, b)) = open {
        if top + b >= cull && top + a <= bottom {
            crate::parts::draw_card_clipped(batch, pal, d, Rect::new(card_x, top + a, card_w, b - a), (cull, bottom));
        }
    }
    // The words are built once per minute and lent to this frame; the buffers are lent too.
    st.updates_note();
    let note = std::mem::take(&mut st.updates_note_cache.2);
    let (mut key, mut line) = (std::mem::take(&mut st.key_buf), std::mem::take(&mut st.note_buf));
    let (see_why, aem) = (st.tr("See why"), pal.px(Role::Meta, d));
    let see_why_w = st.cached_text_w(see_why, aem, || r.measure(see_why, aem, 200.0 * d, pal.weight(Role::Meta)));
    let mut next_group = groups.iter().flat_map(|(_, g)| g.iter());
    let mut first_in_day = true;
    for cell in view.cells.iter() {
        let (ry, rh, row) = (&cell.y, &cell.h, &cell.row);
        let y = top + ry;
        let on_screen = y + rh >= cull && y <= bottom;
        match row {
            UpdatesRow::Note => {
                if on_screen {
                    // Whole or shorter: on a narrow phone the last words give way to "pull to
                    // check", then to the time alone, so the line never ends in an ellipsis. It
                    // is measured the way draw_note draws it: the footer's size, the room after
                    // the clock.
                    let em = pal.px(Role::Footer, d);
                    let room = gp::note_line(left, y, cw, true, d).text_w;
                    let nw = st.cached_text_w(&note, em, || r.measure(&note, em, 4000.0 * d, pal.weight(Role::Footer)));
                    if nw <= room {
                        glass::draw_note(gl, r, batch, pal, d, left, y, cw, &note, Some(draw_clock));
                    } else {
                        line.clear();
                        let suffix = format!(" · {}", st.tr("pull down to check now"));
                        let head = note.strip_suffix(&suffix).unwrap_or(&note);
                        let _ = write!(line, "{head} · {}", st.tr("pull to check"));
                        if r.measure(&line, em, 4000.0 * d, pal.weight(Role::Footer)) > room {
                            line.clear();
                            line.push_str(head);
                        }
                        glass::draw_note(gl, r, batch, pal, d, left, y, cw, &line, Some(draw_clock));
                    }
                }
            }
            UpdatesRow::Errors => {
                if on_screen {
                    line.clear();
                    line.push_str(&st.update_errors_line());
                    let rect = Rect::new(left + 2.0 * gp::SIDE_DP * d, y, cw - 4.0 * gp::SIDE_DP * d, *rh);
                    // A stopped check with nothing failed has nothing to see.
                    let (act, act_w) = if st.update_errors_has_reasons() { (see_why, see_why_w) } else { ("", 0.0) };
                    draw_errors_note(gl, r, batch, pal, d, rect, &line, act, act_w);
                }
            }
            UpdatesRow::AiringBanner => {
                if on_screen {
                    crate::third_party_draw::draw_updates_airing_banner(gl, r, batch, st, pal, Rect::new(cell.x, y, cell.w, *rh));
                }
            }
            UpdatesRow::Header(label) => {
                first_in_day = true;
                if on_screen {
                    crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, y, cw - 2.0 * gp::LABEL_X_DP * d, label.as_str());
                }
            }
            UpdatesRow::Item(i) => {
                let g = next_group.next();
                let was_first = first_in_day;
                first_in_day = false;
                let Some(g) = g.filter(|_| on_screen) else { continue };
                let grouped = g.len() > 1;
                let parts = st.updates_parts_in(cell.x, cell.w, *ry, *rh, grouped);
                if !was_first && !wide {
                    crate::parts::draw_card_divider_from(batch, pal, d, Rect::new(card_x, y, card_w, 0.0), y, parts.text_x);
                }
                let u = &st.updates[*i];
                key.clear();
                let _ = write!(key, "cov:{}:{}", u.source_id, u.manga_url);
                st.updates_summary_into(g, &mut line);
                let greyed = g.iter().all(|&j| st.updates[j].read);
                let all_saved = g.iter().all(|&j| st.updates[j].downloaded);
                let u = &st.updates[*i];
                let missing = !draw_cover_thumb(r, batch, pal, parts.thumb, gp::INNER_R_DP * d, &key);
                draw_two_lines_in(gl, r, batch, pal, d, &parts, &u.manga_title, &line, greyed, false, st.updates_text_block_dp(grouped));
                let ask = missing.then(|| (u.source_id, u.thumbnail_url.clone()));
                let (_, cy) = end_centre(parts.end);
                if parts.end.w > 0.0 && st.updates_end_glyph(*i) != manga_core::ui::UpdGlyph::None {
                    glass::draw_end_icon_cached(gl, r, batch, if all_saved { LineIcon::Select } else { LineIcon::Down }, parts.end.x + parts.end.w - gp::END_BOX_OVER_DP * d, cy, 20.0 * d, Rgba::hex(pal.sub));
                }
                if let Some((sid, url)) = ask {
                    st.request_cover_if_needed(sid, &key, &url);
                }
            }
        }
    }
    st.updates_note_cache.2 = note;
    st.key_buf = key;
    st.note_buf = line;
    if let Some(p) = st.updates_empty_page() {
        crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
    }
}

/// "3 failed to update" with "See why" at the end, as a note line.
#[allow(clippy::too_many_arguments)]
fn draw_errors_note(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, words: &str, action: &str, action_w: f32) {
    let (em, aem) = (pal.px(Role::Meta, d), pal.px(Role::Meta, d));
    let room = (rect.w - action_w - 12.0 * d).max(8.0);
    r.text(gl, batch, words, rect.x, label_baseline(rect.y, rect.h, em), em, room, Rgba::hex(pal.error_text), pal.weight(Role::Meta));
    r.text(gl, batch, action, rect.x + rect.w - action_w, label_baseline(rect.y, rect.h, aem), aem, action_w + 4.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Meta));
}

// ---- History ----

/// The History page: a label and a card for each day.
pub(crate) fn draw_history(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    // Where the page starts at its top (under the control that scrolls with it), and how high
    // a row may go: up under the scrolled header, which washes and blurs it.
    let hb = st.page_top();
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let view_h = (st.bottom_bar_top() - hb).max(1.0);
    let left = st.content_left();
    if let Some(p) = st.history_empty_page() {
        st.max_scroll = 0.0;
        crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
        return;
    }
    let view = st.history_view();
    let layout = &view.rows;
    let base = hb - st.scroll_y;
    let side_h = st.history_pickup_layout().map_or(0.0, |p| p.bottom - base);
    if let Some(&(ly, lh, _)) = layout.last() {
        st.max_scroll = ((ly + lh).max(side_h) + 16.0 * d - view_h).max(0.0);
    }
    let bottom = st.content_bottom();
    let rw = st.history_row_w();
    let (card_x, card_w) = (left + gp::SIDE_DP * d, (rw - 2.0 * gp::SIDE_DP * d).max(1.0));
    // Columns: each entry is its own card, with no rules.
    let wide = view.columns > 1;
    let mut open: Option<(f32, f32)> = None;
    for (n, (ry, h, row)) in layout.iter().enumerate().filter(|_| wide) {
        let y = base + ry;
        if matches!(row, HistoryRow::Item(_)) && y + h >= cull && y <= bottom {
            let (fx, fw) = view.frames[n];
            crate::parts::draw_card(batch, pal, d, Rect::new(fx, y, fw, *h));
        }
    }
    for (ry, h, row) in layout.iter().filter(|_| !wide) {
        let y = &(base + ry);
        if matches!(row, HistoryRow::Item(_)) {
            open = Some((open.map_or(*y, |(a, _)| a), y + h));
        } else if let Some((a, b)) = open.take() {
            if b >= cull && a <= bottom {
                crate::parts::draw_card_clipped(batch, pal, d, Rect::new(card_x, a, card_w, b - a), (cull, bottom));
            }
        }
    }
    if let Some((a, b)) = open {
        if b >= cull && a <= bottom {
            crate::parts::draw_card_clipped(batch, pal, d, Rect::new(card_x, a, card_w, b - a), (cull, bottom));
        }
    }
    let (mut key, mut line) = (std::mem::take(&mut st.key_buf), std::mem::take(&mut st.note_buf));
    let mut first_in_day = true;
    // Binary search first visible row in O(log N) on 8,122-row histories.
    let start_idx = layout.partition_point(|&(ry, h, _)| base + ry + h < cull).saturating_sub(1);
    for (n, (ry, h, row)) in layout.iter().enumerate().skip(start_idx) {
        let y = &(base + ry);
        if *y > bottom {
            break;
        }
        let on_screen = y + h >= cull && *y <= bottom;
        match row {
            HistoryRow::Header(label) => {
                first_in_day = true;
                if on_screen {
                    crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, *y, rw - 2.0 * gp::LABEL_X_DP * d, label);
                }
            }
            HistoryRow::Item(i) => {
                let was_first = if n == start_idx && start_idx > 0 { !matches!(layout[start_idx - 1].2, HistoryRow::Item(_)) } else { first_in_day };
                first_in_day = false;
                if !on_screen {
                    continue;
                }
                let (fx, fw) = view.frames[n];
                let parts = if wide { st.history_parts_in(fx, fw, *y, *h) } else { st.history_parts_at(*y, *h) };
                if !was_first && !wide {
                    crate::parts::draw_card_divider_from(batch, pal, d, Rect::new(card_x, *y, card_w, 0.0), *y, parts.text_x);
                }
                let e = &st.history[*i];
                key.clear();
                let _ = write!(key, "cov:{}:{}", e.source_id, e.manga_url);
                st.history_line_into(*i, &mut line);
                let missing = !draw_cover_thumb(r, batch, pal, parts.thumb, gp::INNER_R_DP * d, &key);
                draw_two_lines(gl, r, batch, pal, d, &parts, &e.manga_title, &line, false, true);
                let ask = missing.then(|| (e.source_id, e.thumbnail_url.clone()));
                let (cx, cy) = end_centre(parts.end);
                crate::draw_ui::draw_clear_mark(batch, pal, d, cx, cy);
                if let Some((sid, url)) = ask {
                    st.request_cover_if_needed(sid, &key, &url);
                }
            }
        }
    }
    st.key_buf = key;
    st.note_buf = line;
    draw_pickups(gl, r, batch, st, pal, d, cull, bottom);
}

/// "Pick up where you left off", the wide History page's side column, in either look: a label,
/// then a card for each title with its cover, the words and a Continue button.
pub(crate) fn draw_pickups(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, d: f32, cull: f32, bottom: f32) {
    let Some(layout) = st.history_pickup_layout() else { return };
    if layout.label.y + layout.label.h >= cull && layout.label.y <= bottom {
        crate::parts::draw_section_label_box(gl, r, batch, pal, d, layout.label.x - gp::SIDE_DP * d, layout.label.y, layout.label.w, st.tr("Pick up where you left off"));
    }
    let mut key = std::mem::take(&mut st.key_buf);
    for c in &layout.cards {
        if c.card.y + c.card.h < cull || c.card.y > bottom {
            continue;
        }
        let Some(item) = st.history_pickups.get(c.idx) else { continue };
        crate::parts::draw_card(batch, pal, d, c.card);
        key.clear();
        let _ = write!(key, "cov:{}:{}", item.manga.source_id, item.manga.url);
        let missing = !draw_cover_thumb(r, batch, pal, c.thumb, gp::INNER_R_DP * d, &key);
        let (tem, dem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
        r.text(gl, batch, &item.title, c.text_x, label_baseline(c.card.y + 12.0 * d, 22.0 * d, tem), tem, c.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        r.text(gl, batch, &item.label, c.text_x, label_baseline(c.card.y + 34.0 * d, 18.0 * d, dem), dem, c.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        crate::parts::draw_button(gl, r, batch, pal, d, c.button, st.tr("Continue"), manga_core::ui::ui_parts::ButtonKind::Primary, false);
        if missing {
            let (sid, url) = (item.manga.source_id, item.manga.thumbnail_url.clone());
            st.request_cover_if_needed(sid, &key, &url);
        }
    }
    st.key_buf = key;
}

// ---- the box that asks before something is cleared or deleted ----

/// An alert as Apple draws it (the kit's 300 by 184): a dim over the page, the glass box with big
/// corners, the title bold and LEFT aligned, the message under it in grey, and two capsule
/// buttons side by side, the one that backs out first and the one that goes ahead second. The
/// History and the add-on questions both draw through this. `go` is the word of the second
/// button; it is drawn with red words (the destructive call; the kit's red-filled prominent
/// button belongs to the shared button, see the report).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_alert(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, b: Rect, [cancel, go]: [Rect; 2], title: &str, text: &str, go_label: &str) {
    draw_alert_with(gl, r, batch, st, b, Some(cancel), go, title, text, go_label, 4, true);
}

/// The same alert with its button choices: `cancel` None is a notice with one capsule (`go`),
/// `lines` the most lines its message may take, `danger` the red action.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_alert_with(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, b: Rect, cancel: Option<Rect>, go: Rect, title: &str, text: &str, go_label: &str, lines: usize, danger: bool) {
    let pal = palette(st);
    let d = st.density;
    // The dim covers the whole window (the page sits beside the side panel, left of 0 here).
    let (x0, ww) = st.question_window();
    glass::draw_scrim(batch, pal, Rect::new(x0, 0.0, ww, st.height));
    if pal.round {
        crate::parts::draw_dialog_frame(batch, pal, d, b, control_glass(st), bg(st));
    } else {
        batch.rect(b, Rgba::hex(pal.menu), 0.0);
        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }
    let ink = if pal.round { Rgba::hex(pal.sub) } else { glass::glass_ink(pal, false) };
    let pad = gp::DIALOG_PAD_DP * d;
    let room = b.w - 2.0 * pad;
    let (tem, bem) = (pal.px(Role::Heading, d), pal.px(Role::Body, d));
    let title_lines = crate::draw_ui::wrap_lines(r, title, tem, room, 2, pal.weight(Role::Heading));
    st.note_dialog_title_lines(title, room / d, title_lines.len().max(1));
    for (i, tline) in title_lines.iter().enumerate() {
        let h = if title_lines.len() > 1 { gp::ALERT_LINE_DP } else { 22.0 };
        let ty = b.y + (gp::DIALOG_TOP_DP + i as f32 * gp::ALERT_LINE_DP) * d;
        r.text(gl, batch, tline, b.x + pad, label_baseline(ty, h * d, tem), tem, room, Rgba::hex(pal.text), pal.weight(Role::Heading));
    }
    let extra_title_dp = title_lines.len().saturating_sub(1) as f32 * gp::ALERT_LINE_DP;
    let wrapped = crate::draw_ui::wrap_lines(r, text, bem, room, lines, pal.weight(Role::Body));
    st.note_dialog_lines(text, room / d, wrapped.len());
    for (i, line) in wrapped.iter().enumerate() {
        let top = b.y + (gp::DIALOG_TOP_DP + 22.0 + extra_title_dp + 6.0) * d + i as f32 * gp::ALERT_LINE_DP * d;
        r.text(gl, batch, line, b.x + pad, label_baseline(top, gp::ALERT_LINE_DP * d, bem), bem, room, ink, pal.weight(Role::Body));
    }
    use manga_core::ui::ui_parts::ButtonKind;
    if pal.round {
        // The kit's alert: Cancel is the flat grey Secondary, the action the filled capsule (red
        // here, both actions remove something). Drawn flat: a lens inside the alert would show
        // the page behind it.
        if let Some(cancel) = cancel {
            crate::parts::draw_secondary_button(gl, r, batch, pal, d, cancel, st.tr("Cancel"));
        }
        crate::grow::flat_lenses(|| crate::parts::draw_button(gl, r, batch, pal, d, go, go_label, ButtonKind::Primary, danger));
    } else {
        if let Some(cancel) = cancel {
            crate::parts::draw_button(gl, r, batch, pal, d, cancel, st.tr("Cancel"), ButtonKind::Quiet, false);
        }
        crate::parts::draw_button(gl, r, batch, pal, d, go, go_label, ButtonKind::Quiet, danger);
    }
}

/// Measures `title` lines before sizing an alert or text dialog so frame 1 matches frame 2.
pub(crate) fn note_alert_title(r: &mut Renderer, st: &AppState, title: &str) {
    let d = st.density;
    let room_dp = st.question_room_dp().max(1.0);
    let pal = palette(st);
    let room = room_dp * d;
    if !title.trim().is_empty() {
        let t_lines = crate::draw_ui::wrap_lines(r, title, pal.px(Role::Heading, d), room, 2, pal.weight(Role::Heading));
        st.note_dialog_title_lines(title, room_dp, t_lines.len().max(1));
    }
}

/// The box that asks before History clears or another confirmation runs.
pub(crate) fn draw_history_dialog(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(dlg) = st.history_dialog.as_ref() else { return };
    note_alert_title(r, st, &dlg.title);
    let Some((b, buttons)) = st.history_dialog_rects() else { return };
    let danger = !matches!(
        dlg.confirm,
        Some(
            manga_core::ui::Confirm::InstallAppUpdate
                | manga_core::ui::Confirm::OpenAppRelease
                | manga_core::ui::Confirm::RestartApp
                | manga_core::ui::Confirm::AddDeepLinkRepo { .. }
                | manga_core::ui::Confirm::InstallDeepLinkExtension { .. }
        )
    );
    draw_alert_with(gl, r, batch, st, b, Some(buttons[0]), buttons[1], &dlg.title, &dlg.text, &dlg.go, 4, danger);
}

/// Normal-mode modal dialog displaying the Wi-Fi LAN QR pairing code, manual PIN fallback, and live status.
pub(crate) fn draw_lan_qr_modal(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    use manga_core::ui::LanQrPhase;
    use manga_core::ui::ui_parts::ButtonKind;
    let Some((b, qr_box, btn)) = st.lan_qr_rects() else { return };
    let Some(q) = st.lan_qr.as_ref() else { return };
    let pal = palette(st);
    let d = st.density;
    let (x0, ww) = st.question_window();
    glass::draw_scrim(batch, pal, Rect::new(x0, 0.0, ww, st.height));
    if pal.round {
        crate::parts::draw_dialog_frame(batch, pal, d, b, control_glass(st), bg(st));
    } else {
        batch.rect(b, Rgba::hex(pal.menu), 0.0);
        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }

    let pad = gp::DIALOG_PAD_DP * d;
    let room = (b.w - 2.0 * pad).max(40.0);
    let tem = pal.px(Role::Heading, d);
    let title = match &q.phase {
        LanQrPhase::Setup { .. } => st.tr("Pair phone with this PC"),
        _ => st.tr("Import (show QR and code)"),
    };
    let tw = r.measure(title, tem, room, pal.weight(Role::Heading)).min(room);
    r.text(
        gl,
        batch,
        title,
        b.x + (b.w - tw) * 0.5,
        label_baseline(b.y + gp::DIALOG_TOP_DP * d, 24.0 * d, tem),
        tem,
        room,
        Rgba::hex(pal.text),
        pal.weight(Role::Heading),
    );

    if q.qr_size > 0 && q.qr_modules.len() >= q.qr_size * q.qr_size {
        crate::big_parts_draw::draw_qr_matrix(batch, qr_box, q.qr_size, &q.qr_modules);
    } else {
        batch.rect(qr_box, Rgba::hex(0x222222), 0.0);
        batch.outline(qr_box, Rgba::hex(pal.accent).with_alpha(0.5), 0.0, d);
    }

    let info_top = qr_box.y + qr_box.h + 10.0 * d;
    let sub_ink = if pal.round { Rgba::hex(pal.sub) } else { glass::glass_ink(pal, false) };
    let status_txt: String = match &q.phase {
        LanQrPhase::Starting => st.tr("Starting local pairing server...").into(),
        LanQrPhase::Waiting => st.tr("Use Export with QR or Export with Code on the same Wi-Fi").into(),
        LanQrPhase::Done { titles, history, .. } => format!("Imported {titles} titles · {history} history"),
        LanQrPhase::Error(e) => e.clone(),
        LanQrPhase::Setup { .. } => st.tr("Open Sync & cache → Scan setup QR on your phone").into(),
    };
    let bem = pal.px(Role::Body, d);
    let lines = crate::draw_ui::wrap_lines(r, &status_txt, bem, room, 2, pal.weight(Role::Body));
    for (i, line) in lines.iter().enumerate() {
        let lw = r.measure(line, bem, room, pal.weight(Role::Body)).min(room);
        let ly = info_top + i as f32 * 18.0 * d;
        if ly + 16.0 * d <= btn.y - 24.0 * d {
            r.text(
                gl,
                batch,
                line,
                b.x + (b.w - lw) * 0.5,
                label_baseline(ly, 18.0 * d, bem),
                bem,
                room,
                sub_ink,
                pal.weight(Role::Body),
            );
        }
    }

    if !q.manual_code.is_empty() {
        let mut cem = pal.px(Role::RowTitle, d);
        let raw_w = r.measure(&q.manual_code, cem, f32::MAX, pal.weight(Role::RowTitle));
        if raw_w > room && raw_w > 1.0 {
            cem = (cem * (room / raw_w)).max(11.0 * d);
        }
        let cw = r.measure(&q.manual_code, cem, room, pal.weight(Role::RowTitle)).min(room);
        let cy = (btn.y - 30.0 * d).max(info_top + 20.0 * d);
        r.text(
            gl,
            batch,
            &q.manual_code,
            b.x + (b.w - cw) * 0.5,
            label_baseline(cy, 22.0 * d, cem),
            cem,
            room,
            Rgba::hex(pal.accent),
            pal.weight(Role::RowTitle),
        );
    }

    let btn_label = match &q.phase {
        LanQrPhase::Done { .. } => st.tr("Open Library"),
        LanQrPhase::Setup { .. } => st.tr("Done"),
        _ => st.tr("Cancel"),
    };
    if pal.round {
        crate::parts::draw_secondary_button(gl, r, batch, pal, d, btn, btn_label);
    } else {
        crate::parts::draw_button(gl, r, batch, pal, d, btn, btn_label, ButtonKind::Quiet, false);
    }
}

/// Modal displaying the looping animated QR fountain backup stream with Compact/Full, FPS, and Pause controls.
pub(crate) fn draw_offline_qr_modal(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    use manga_core::ui::ui_parts::ButtonKind;
    let Some(geo) = st.offline_qr_rects() else { return };
    let Some(q) = st.offline_qr.as_ref() else { return };
    let b = geo.panel;
    let pal = palette(st);
    let d = st.density;
    let (x0, ww) = st.question_window();
    glass::draw_scrim(batch, pal, Rect::new(x0, 0.0, ww, st.height));
    if pal.round {
        crate::parts::draw_dialog_frame(batch, pal, d, b, control_glass(st), bg(st));
    } else {
        batch.rect(b, Rgba::hex(pal.menu), 0.0);
        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }

    let pad = gp::DIALOG_PAD_DP * d;
    let room = (b.w - 2.0 * pad).max(40.0);
    let tem = pal.px(Role::Heading, d);
    let title = st.tr("Offline QR backup");
    let tw = r.measure(title, tem, room, pal.weight(Role::Heading)).min(room);
    r.text(
        gl,
        batch,
        title,
        b.x + (b.w - tw) * 0.5,
        label_baseline(b.y + gp::DIALOG_TOP_DP * d, 24.0 * d, tem),
        tem,
        room,
        Rgba::hex(pal.text),
        pal.weight(Role::Heading),
    );

    if q.qr_size > 0 && q.qr_modules.len() >= q.qr_size * q.qr_size {
        crate::big_parts_draw::draw_qr_matrix(batch, geo.qr_box, q.qr_size, &q.qr_modules);
    } else {
        batch.rect(geo.qr_box, Rgba::hex(0x222222), 0.0);
        batch.outline(geo.qr_box, Rgba::hex(pal.accent).with_alpha(0.5), 0.0, d);
    }

    let info_top = geo.qr_box.y + geo.qr_box.h + 10.0 * d;
    let sub_ink = if pal.round { Rgba::hex(pal.sub) } else { glass::glass_ink(pal, false) };
    let total_bytes = q.encoder.total_bytes();
    let size_txt = if total_bytes >= 1024 {
        format!("{:.1} KB", total_bytes as f32 / 1024.0)
    } else {
        format!("{total_bytes} B")
    };
    let mode_txt = if q.compact { st.tr("Titles") } else { st.tr("Full") };
    let blocks = q.encoder.num_blocks().max(1);
    let line1 = if q.paused {
        format!("{mode_txt} · {size_txt} · {blocks} blocks · Paused")
    } else {
        format!("{mode_txt} · {size_txt} · {blocks} blocks · {} fps", q.fps)
    };
    let line2 = if q.compact {
        format!("Frame #{} · Titles, trackers & repos", q.seq + 1)
    } else {
        format!("Frame #{} · Full backup (with chapters)", q.seq + 1)
    };
    let bem = pal.px(Role::Body, d);
    for (i, (line, ink)) in [(line1.as_str(), Rgba::hex(pal.accent)), (line2.as_str(), sub_ink)].into_iter().enumerate() {
        let lw = r.measure(line, bem, room, pal.weight(Role::Body)).min(room);
        let ly = info_top + i as f32 * 18.0 * d;
        if ly + 16.0 * d <= geo.mode_btn.y - 4.0 * d {
            r.text(
                gl,
                batch,
                line,
                b.x + (b.w - lw) * 0.5,
                label_baseline(ly, 18.0 * d, bem),
                bem,
                room,
                ink,
                pal.weight(Role::Body),
            );
        }
    }

    let speed_lbl = format!("{} fps", q.fps);
    let pause_lbl = if q.paused { st.tr("Resume") } else { st.tr("Pause") };
    for (rect, label) in [
        (geo.mode_btn, mode_txt),
        (geo.speed_btn, speed_lbl.as_str()),
        (geo.pause_btn, pause_lbl),
        (geo.close_btn, st.tr("Close")),
    ] {
        if pal.round {
            crate::parts::draw_secondary_button(gl, r, batch, pal, d, rect, label);
        } else {
            crate::parts::draw_button(gl, r, batch, pal, d, rect, label, ButtonKind::Quiet, false);
        }
    }
}

/// Progress & completion modal shown right after an offline QR scan finishes while the backup restores.
pub(crate) fn draw_offline_qr_restore_modal(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    use manga_core::ui::OfflineQrRestorePhase;
    use manga_core::ui::ui_parts::ButtonKind;
    let Some((b, btn)) = st.offline_qr_restore_rects() else { return };
    let Some(s) = st.offline_qr_restore.as_ref() else { return };
    let pal = palette(st);
    let d = st.density;
    let (x0, ww) = st.question_window();
    glass::draw_scrim(batch, pal, Rect::new(x0, 0.0, ww, st.height));
    if pal.round {
        crate::parts::draw_dialog_frame(batch, pal, d, b, control_glass(st), bg(st));
    } else {
        batch.rect(b, Rgba::hex(pal.menu), 0.0);
        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }

    let pad = gp::DIALOG_PAD_DP * d;
    let room = (b.w - 2.0 * pad).max(40.0);
    let tem = pal.px(Role::Heading, d);
    let title = match &s.phase {
        OfflineQrRestorePhase::Restoring { .. } => st.tr("Restoring offline backup..."),
        OfflineQrRestorePhase::Done { .. } => st.tr("Offline backup restored"),
        OfflineQrRestorePhase::Error(_) => st.tr("Restore failed"),
    };
    let tw = r.measure(title, tem, room, pal.weight(Role::Heading)).min(room);
    r.text(
        gl,
        batch,
        title,
        b.x + (b.w - tw) * 0.5,
        label_baseline(b.y + gp::DIALOG_TOP_DP * d, 24.0 * d, tem),
        tem,
        room,
        Rgba::hex(pal.text),
        pal.weight(Role::Heading),
    );

    // Progress bar track + animated or completed fill
    let bar_h = 8.0 * d;
    let bar_y = b.y + gp::DIALOG_TOP_DP * d + 38.0 * d;
    let bar_rect = Rect::new(b.x + pad, bar_y, room, bar_h);
    let bar_rad = if pal.round { bar_h * 0.5 } else { 0.0 };
    batch.rect(bar_rect, Rgba::hex(pal.sub).with_alpha(0.24), bar_rad);
    match &s.phase {
        OfflineQrRestorePhase::Restoring { .. } => {
            // Smooth oscillating indeterminate indicator driven by `st.spin_t`.
            let seg_w = (room * 0.36).max(32.0 * d);
            let t = (st.spin_t * 1.35).sin() * 0.5 + 0.5;
            let fill_x = bar_rect.x + t * (room - seg_w);
            batch.rect(Rect::new(fill_x, bar_y, seg_w, bar_h), Rgba::hex(pal.accent), bar_rad);
        }
        OfflineQrRestorePhase::Done { .. } => {
            batch.rect(bar_rect, Rgba::hex(pal.accent), bar_rad);
        }
        OfflineQrRestorePhase::Error(_) => {
            batch.rect(bar_rect, Rgba::hex(0xE05252), bar_rad);
        }
    }

    let info_top = bar_y + bar_h + 16.0 * d;
    let sub_ink = if pal.round { Rgba::hex(pal.sub) } else { glass::glass_ink(pal, false) };
    let (line1, line2): (String, String) = match &s.phase {
        OfflineQrRestorePhase::Restoring { total_bytes } => {
            let sz = if *total_bytes >= 1024 {
                format!("{:.1} KB", *total_bytes as f32 / 1024.0)
            } else {
                format!("{total_bytes} B")
            };
            (
                format!("Importing {sz} backup into your library..."),
                st.tr("Please wait, do not close the app").into(),
            )
        }
        OfflineQrRestorePhase::Done { manga, anime, repos, categories, .. } => {
            let titles = match (*manga, *anime) {
                (m, 0) => format!("{m} manga"),
                (0, a) => format!("{a} anime"),
                (m, a) => format!("{m} manga · {a} anime"),
            };
            let extras = format!("{categories} categories · {repos} repos");
            (titles, extras)
        }
        OfflineQrRestorePhase::Error(err) => (err.clone(), String::new()),
    };
    let bem = pal.px(Role::Body, d);
    for (i, (line, ink)) in [(line1.as_str(), Rgba::hex(pal.text)), (line2.as_str(), sub_ink)].into_iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let lw = r.measure(line, bem, room, pal.weight(Role::Body)).min(room);
        let ly = info_top + i as f32 * 20.0 * d;
        if ly + 16.0 * d <= btn.y - 6.0 * d {
            r.text(
                gl,
                batch,
                line,
                b.x + (b.w - lw) * 0.5,
                label_baseline(ly, 18.0 * d, bem),
                bem,
                room,
                ink,
                pal.weight(Role::Body),
            );
        }
    }

    let btn_label = match &s.phase {
        OfflineQrRestorePhase::Restoring { .. } => st.tr("Restoring..."),
        OfflineQrRestorePhase::Done { .. } => st.tr("Open Library"),
        OfflineQrRestorePhase::Error(_) => st.tr("Close"),
    };
    if pal.round {
        crate::parts::draw_secondary_button(gl, r, batch, pal, d, btn, btn_label);
    } else {
        crate::parts::draw_button(gl, r, batch, pal, d, btn, btn_label, ButtonKind::Quiet, false);
    }
}

/// Destination chooser shown after picking a `.tachibk` backup ("My library" vs "Private library").
pub(crate) fn draw_restore_dest_dialog(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    use manga_core::ui::ui_parts::ButtonKind;
    let Some((b, my_lib, priv_btn, cancel)) = st.restore_dest_rects() else { return };
    let Some(dlg) = st.restore_dest.as_ref() else { return };
    let pal = palette(st);
    let d = st.density;
    let (x0, ww) = st.question_window();
    glass::draw_scrim(batch, pal, Rect::new(x0, 0.0, ww, st.height));
    if pal.round {
        crate::parts::draw_dialog_frame(batch, pal, d, b, control_glass(st), bg(st));
    } else {
        batch.rect(b, Rgba::hex(pal.menu), 0.0);
        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }

    let pad = gp::DIALOG_PAD_DP * d;
    let room = (b.w - 2.0 * pad).max(40.0);
    let tem = pal.px(Role::Heading, d);
    let title = st.tr("Restore backup");
    let tw = r.measure(title, tem, room, pal.weight(Role::Heading)).min(room);
    r.text(
        gl,
        batch,
        title,
        b.x + (b.w - tw) * 0.5,
        label_baseline(b.y + gp::DIALOG_TOP_DP * d, 24.0 * d, tem),
        tem,
        room,
        Rgba::hex(pal.text),
        pal.weight(Role::Heading),
    );

    let summary = match (dlg.manga_count, dlg.anime_count) {
        (0, 0) => st.tr("Where should the titles in this backup go?").to_string(),
        (m, 0) => format!("{m} manga · {}", st.tr("Where should these titles go?")),
        (0, a) => format!("{a} anime · {}", st.tr("Where should these titles go?")),
        (m, a) => format!("{m} manga, {a} anime · {}", st.tr("Where should these titles go?")),
    };
    let bem = pal.px(Role::Body, d);
    let sub_ink = if pal.round { Rgba::hex(pal.sub) } else { glass::glass_ink(pal, false) };
    let lines = crate::draw_ui::wrap_lines(r, &summary, bem, room, 2, pal.weight(Role::Body));
    let body_top = b.y + gp::DIALOG_TOP_DP * d + 32.0 * d;
    for (i, line) in lines.iter().enumerate() {
        let lw = r.measure(line, bem, room, pal.weight(Role::Body)).min(room);
        let ly = body_top + i as f32 * 19.0 * d;
        r.text(
            gl,
            batch,
            line,
            b.x + (b.w - lw) * 0.5,
            label_baseline(ly, 18.0 * d, bem),
            bem,
            room,
            sub_ink,
            pal.weight(Role::Body),
        );
    }

    crate::parts::draw_button(gl, r, batch, pal, d, my_lib, st.tr("My library"), ButtonKind::Primary, false);
    if pal.round {
        crate::parts::draw_secondary_button(gl, r, batch, pal, d, priv_btn, st.tr("Private library"));
        crate::parts::draw_secondary_button(gl, r, batch, pal, d, cancel, st.tr("Cancel"));
    } else {
        crate::parts::draw_button(gl, r, batch, pal, d, priv_btn, st.tr("Private library"), ButtonKind::Quiet, false);
        crate::parts::draw_button(gl, r, batch, pal, d, cancel, st.tr("Cancel"), ButtonKind::Quiet, false);
    }
}

/// Modal dialog for unified AirDrop-style Nearby Transfer (BLE discovery + Wi-Fi fast-path / BLE fallback).
pub(crate) fn draw_ble_nearby_modal(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use manga_core::ui::{BleModalMode, BleNearbyPhase, BleTransport};
    use manga_core::ui::ui_parts::ButtonKind;
    let Some(geo) = st.ble_nearby_rects() else { return };
    let (mode, phase, device_name, peers) = {
        let Some(b) = st.ble_nearby.as_ref() else { return };
        (b.mode, b.phase.clone(), b.device_name.clone(), b.peers.clone())
    };
    let pal = palette(st);
    let d = st.density;
    let b = geo.panel;
    let (x0, ww) = st.question_window();
    glass::draw_scrim(batch, pal, Rect::new(x0, 0.0, ww, st.height));
    if pal.round {
        crate::parts::draw_dialog_frame(batch, pal, d, b, control_glass(st), bg(st));
    } else {
        batch.rect(b, Rgba::hex(pal.menu), 0.0);
        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }

    let pad = gp::DIALOG_PAD_DP * d;
    let room = (b.w - 2.0 * pad).max(40.0);
    let tem = pal.px(Role::Heading, d);
    let bem = pal.px(Role::Body, d);
    let cem = pal.px(Role::Meta, d);
    let sub_ink = if pal.round { Rgba::hex(pal.sub) } else { glass::glass_ink(pal, false) };

    let title = match &phase {
        BleNearbyPhase::Scanning => st.tr("Nearby transfer"),
        BleNearbyPhase::Advertising => st.tr("Waiting for device"),
        BleNearbyPhase::Connecting { .. } => st.tr("Connecting..."),
        BleNearbyPhase::Verify { .. } => st.tr("Verify security code"),
        BleNearbyPhase::Transferring { transport, .. } => match (mode, transport) {
            (BleModalMode::Send, BleTransport::Wifi) => st.tr("Sending over Wi-Fi"),
            (BleModalMode::Send, BleTransport::Bluetooth) => st.tr("Sending over Bluetooth"),
            (BleModalMode::Receive, BleTransport::Wifi) => st.tr("Receiving over Wi-Fi"),
            (BleModalMode::Receive, BleTransport::Bluetooth) => st.tr("Receiving over Bluetooth"),
        },
        BleNearbyPhase::DoneSend { .. } => st.tr("Transfer sent"),
        BleNearbyPhase::DoneReceive { .. } => st.tr("Library received"),
        BleNearbyPhase::Error(_) => st.tr("Nearby transfer failed"),
    };
    let tw = r.measure(title, tem, room, pal.weight(Role::Heading)).min(room);
    r.text(
        gl,
        batch,
        title,
        b.x + (b.w - tw) * 0.5,
        label_baseline(b.y + gp::DIALOG_TOP_DP * d, 24.0 * d, tem),
        tem,
        room,
        Rgba::hex(pal.text),
        pal.weight(Role::Heading),
    );

    let content_top = b.y + gp::DIALOG_TOP_DP * d + 34.0 * d;
    let bar_h = 8.0 * d;
    let bar_rad = if pal.round { bar_h * 0.5 } else { 0.0 };

    let draw_centered_line = |r: &mut Renderer, batch: &mut Batch, text: &str, y: f32, em: f32, ink: Rgba, weight| {
        if text.is_empty() {
            return;
        }
        let lw = r.measure(text, em, room, weight).min(room);
        r.text(
            gl,
            batch,
            text,
            b.x + (b.w - lw) * 0.5,
            label_baseline(y, em * 1.25, em),
            em,
            room,
            ink,
            weight,
        );
    };

    match &phase {
        BleNearbyPhase::Scanning => {
            st.indicator_drawn = true;
            draw_centered_line(
                r,
                batch,
                st.tr("Open Receive on the other device"),
                content_top,
                cem,
                sub_ink,
                pal.weight(Role::Meta),
            );
            if peers.is_empty() {
                let bar_y = content_top + 34.0 * d;
                let bar_rect = Rect::new(b.x + pad, bar_y, room, bar_h);
                batch.rect(bar_rect, Rgba::hex(pal.sub).with_alpha(0.24), bar_rad);
                let seg_w = (room * 0.34).max(32.0 * d);
                let t = (st.spin_t * 1.35).sin() * 0.5 + 0.5;
                batch.rect(
                    Rect::new(bar_rect.x + t * (room - seg_w), bar_y, seg_w, bar_h),
                    Rgba::hex(pal.accent),
                    bar_rad,
                );
                draw_centered_line(
                    r,
                    batch,
                    st.tr("Searching for nearby devices..."),
                    bar_y + 20.0 * d,
                    bem,
                    Rgba::hex(pal.text),
                    pal.weight(Role::Body),
                );
            } else {
                let row_rad = if pal.round { 12.0 * d } else { 0.0 };
                for (peer, rect) in peers.iter().zip(geo.peer_rows.iter()) {
                    batch.rect(*rect, Rgba::hex(pal.sub).with_alpha(0.14), row_rad);
                    batch.outline(*rect, Rgba::hex(pal.accent).with_alpha(0.35), row_rad, d);
                    let sig = if peer.id.starts_with("lan:") {
                        "Wi-Fi"
                    } else if peer.rssi >= -60 {
                        "BT · Near"
                    } else if peer.rssi >= -78 {
                        "BT · Good"
                    } else {
                        "BT · Far"
                    };
                    let sig_w = r.measure(sig, cem, 70.0 * d, pal.weight(Role::Meta));
                    let name_room = (rect.w - sig_w - 30.0 * d).max(40.0 * d);
                    r.text(
                        gl,
                        batch,
                        &peer.name,
                        rect.x + 12.0 * d,
                        label_baseline(rect.y, rect.h, bem),
                        bem,
                        name_room,
                        Rgba::hex(pal.text),
                        pal.weight(Role::Heading),
                    );
                    r.text(
                        gl,
                        batch,
                        sig,
                        rect.x + rect.w - sig_w - 12.0 * d,
                        label_baseline(rect.y, rect.h, cem),
                        cem,
                        sig_w + 2.0 * d,
                        Rgba::hex(pal.accent),
                        pal.weight(Role::Meta),
                    );
                }
            }
        }
        BleNearbyPhase::Advertising => {
            st.indicator_drawn = true;
            let bar_y = content_top + 6.0 * d;
            let bar_rect = Rect::new(b.x + pad, bar_y, room, bar_h);
            batch.rect(bar_rect, Rgba::hex(pal.sub).with_alpha(0.24), bar_rad);
            let seg_w = (room * 0.34).max(32.0 * d);
            let t = (st.spin_t * 1.35).sin() * 0.5 + 0.5;
            batch.rect(
                Rect::new(bar_rect.x + t * (room - seg_w), bar_y, seg_w, bar_h),
                Rgba::hex(pal.accent),
                bar_rad,
            );
            let vis = format!("Visible as {device_name}");
            draw_centered_line(r, batch, &vis, bar_y + 22.0 * d, bem, Rgba::hex(pal.text), pal.weight(Role::Heading));
            draw_centered_line(
                r,
                batch,
                st.tr("Open Send on the other device"),
                bar_y + 46.0 * d,
                cem,
                sub_ink,
                pal.weight(Role::Meta),
            );
        }
        BleNearbyPhase::Connecting { peer_name } => {
            st.indicator_drawn = true;
            let bar_y = content_top + 6.0 * d;
            let bar_rect = Rect::new(b.x + pad, bar_y, room, bar_h);
            batch.rect(bar_rect, Rgba::hex(pal.sub).with_alpha(0.24), bar_rad);
            let seg_w = (room * 0.34).max(32.0 * d);
            let t = (st.spin_t * 1.65).sin() * 0.5 + 0.5;
            batch.rect(
                Rect::new(bar_rect.x + t * (room - seg_w), bar_y, seg_w, bar_h),
                Rgba::hex(pal.accent),
                bar_rad,
            );
            let msg = format!("Connecting to {peer_name}...");
            draw_centered_line(r, batch, &msg, bar_y + 24.0 * d, bem, Rgba::hex(pal.text), pal.weight(Role::Body));
            draw_centered_line(
                r,
                batch,
                st.tr("Establishing end-to-end encrypted session"),
                bar_y + 48.0 * d,
                cem,
                sub_ink,
                pal.weight(Role::Meta),
            );
        }
        BleNearbyPhase::Verify { sas, peer_name, title_count } => {
            let code_box = Rect::new(b.x + pad, content_top + 4.0 * d, room, 68.0 * d);
            let code_rad = if pal.round { 14.0 * d } else { 0.0 };
            batch.rect(code_box, Rgba::hex(pal.accent).with_alpha(0.14), code_rad);
            batch.outline(code_box, Rgba::hex(pal.accent).with_alpha(0.65), code_rad, 1.5 * d);
            let code_em = 30.0 * d;
            let cw = r.measure(sas, code_em, room - 16.0 * d, pal.weight(Role::Heading)).min(room - 16.0 * d);
            r.text(
                gl,
                batch,
                sas,
                code_box.x + (code_box.w - cw) * 0.5,
                label_baseline(code_box.y, code_box.h, code_em),
                code_em,
                room - 16.0 * d,
                Rgba::hex(pal.text),
                pal.weight(Role::Heading),
            );
            let line1 = format!("Check this code matches {peer_name}");
            draw_centered_line(r, batch, &line1, code_box.y + code_box.h + 14.0 * d, bem, Rgba::hex(pal.text), pal.weight(Role::Body));
            let line2 = match mode {
                BleModalMode::Receive => format!("{title_count} titles · tap Accept to receive"),
                BleModalMode::Send => format!("Tap Accept on {peer_name} ({title_count} titles)"),
            };
            draw_centered_line(r, batch, &line2, code_box.y + code_box.h + 38.0 * d, cem, sub_ink, pal.weight(Role::Meta));
        }
        BleNearbyPhase::Transferring { peer_name, done_bytes, total_bytes, kbps, transport } => {
            st.indicator_drawn = true;
            let bar_y = content_top + 6.0 * d;
            let bar_rect = Rect::new(b.x + pad, bar_y, room, bar_h);
            batch.rect(bar_rect, Rgba::hex(pal.sub).with_alpha(0.24), bar_rad);
            let frac = if *total_bytes > 0 {
                (*done_bytes as f32 / *total_bytes as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if *total_bytes > 0 && *done_bytes > 0 {
                batch.rect(Rect::new(bar_rect.x, bar_y, (room * frac).max(bar_h), bar_h), Rgba::hex(pal.accent), bar_rad);
            } else {
                let seg_w = (room * 0.34).max(32.0 * d);
                let t = (st.spin_t * 1.35).sin() * 0.5 + 0.5;
                batch.rect(Rect::new(bar_rect.x + t * (room - seg_w), bar_y, seg_w, bar_h), Rgba::hex(pal.accent), bar_rad);
            }
            let pct = (frac * 100.0).round() as u32;
            let speed_txt = if *kbps >= 1024 {
                format!("{:.1} MB/s", *kbps as f32 / 1024.0)
            } else if *kbps > 0 {
                format!("{kbps} KB/s")
            } else {
                String::new()
            };
            let status = if *total_bytes > 0 && *done_bytes > 0 {
                if !speed_txt.is_empty() {
                    format!(
                        "{:.1} / {:.1} KB ({pct}%) · {speed_txt}",
                        *done_bytes as f32 / 1024.0,
                        *total_bytes as f32 / 1024.0
                    )
                } else {
                    format!(
                        "{:.1} / {:.1} KB ({pct}%) · {peer_name}",
                        *done_bytes as f32 / 1024.0,
                        *total_bytes as f32 / 1024.0
                    )
                }
            } else if *transport == BleTransport::Wifi {
                format!("Connecting over Wi-Fi to {peer_name}...")
            } else {
                format!("Starting encrypted transfer with {peer_name}...")
            };
            draw_centered_line(r, batch, &status, bar_y + 24.0 * d, bem, Rgba::hex(pal.text), pal.weight(Role::Body));
            let via_hint = if *transport == BleTransport::Wifi {
                st.tr("Encrypted over local Wi-Fi")
            } else {
                st.tr("Encrypted over Bluetooth · keep devices nearby")
            };
            draw_centered_line(
                r,
                batch,
                via_hint,
                bar_y + 48.0 * d,
                cem,
                sub_ink,
                pal.weight(Role::Meta),
            );
        }
        BleNearbyPhase::DoneSend { titles, peer_name, transport } => {
            let bar_y = content_top + 6.0 * d;
            batch.rect(Rect::new(b.x + pad, bar_y, room, bar_h), Rgba::hex(pal.accent), bar_rad);
            let via = if *transport == BleTransport::Wifi { "Wi-Fi" } else { "Bluetooth" };
            let line1 = format!("Sent {titles} titles to {peer_name}");
            let line2 = format!("Verified and complete over {via}");
            draw_centered_line(r, batch, &line1, bar_y + 24.0 * d, bem, Rgba::hex(pal.text), pal.weight(Role::Heading));
            draw_centered_line(
                r,
                batch,
                &line2,
                bar_y + 48.0 * d,
                cem,
                sub_ink,
                pal.weight(Role::Meta),
            );
        }
        BleNearbyPhase::DoneReceive { titles, history, installing, transport } => {
            let bar_y = content_top + 6.0 * d;
            batch.rect(Rect::new(b.x + pad, bar_y, room, bar_h), Rgba::hex(pal.accent), bar_rad);
            let via = if *transport == BleTransport::Wifi { "Wi-Fi" } else { "Bluetooth" };
            let line1 = format!("Received {titles} titles · {history} history");
            let line2 = if *installing > 0 {
                format!("Installing {installing} extensions...")
            } else {
                format!("Merged into your library ({via})")
            };
            draw_centered_line(r, batch, &line1, bar_y + 24.0 * d, bem, Rgba::hex(pal.text), pal.weight(Role::Heading));
            draw_centered_line(r, batch, &line2, bar_y + 48.0 * d, cem, sub_ink, pal.weight(Role::Meta));
        }
        BleNearbyPhase::Error(err) => {
            let bar_y = content_top + 6.0 * d;
            batch.rect(Rect::new(b.x + pad, bar_y, room, bar_h), Rgba::hex(0xE05252), bar_rad);
            let lines = crate::draw_ui::wrap_lines(r, err, bem, room, 2, pal.weight(Role::Body));
            for (i, line) in lines.iter().enumerate() {
                draw_centered_line(
                    r,
                    batch,
                    line,
                    bar_y + 20.0 * d + i as f32 * 20.0 * d,
                    bem,
                    Rgba::hex(pal.text),
                    pal.weight(Role::Body),
                );
            }
        }
    }

    if geo.secondary_btn.w > 0.0 {
        let sec_label = match &phase {
            BleNearbyPhase::Verify { .. } if mode == BleModalMode::Receive => st.tr("Decline"),
            BleNearbyPhase::Error(_) => st.tr("Close"),
            _ => st.tr("Cancel"),
        };
        if pal.round {
            crate::parts::draw_secondary_button(gl, r, batch, pal, d, geo.secondary_btn, sec_label);
        } else {
            crate::parts::draw_button(gl, r, batch, pal, d, geo.secondary_btn, sec_label, ButtonKind::Quiet, false);
        }
    }
    if let Some(prim) = geo.primary_btn {
        let prim_label = match &phase {
            BleNearbyPhase::Verify { .. } => st.tr("Accept"),
            BleNearbyPhase::DoneReceive { .. } => st.tr("Open Library"),
            _ => st.tr("Done"),
        };
        crate::parts::draw_button(gl, r, batch, pal, d, prim, prim_label, ButtonKind::Primary, false);
    }
}

// ---- the message pill ----

/// Every message in Modern with Frosted glass on, and the Message board's Undo: one glass pill,
/// centred, 12 above the bar, with the button's word in a 32 high button when there is one. A
/// message too long for one line wraps (up to three lines) in a taller pill. `reader` draws it
/// in the reader's dark palette over the pages. True when this drew it (else the caller draws
/// the card).
pub(crate) fn draw_message_pill(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) -> bool {
    if !st.toast_is_pill() {
        return false;
    }
    let Some(msg) = st.active_toast() else { return false };
    let act = st.toast_action();
    let on_media = matches!(st.screen, manga_core::ui::Screen::Reader | manga_core::ui::Screen::Player);
    let pal = if on_media { crate::media_draw::media_pal(st) } else { palette(st) };
    let (fill, under) = if on_media {
        (if st.settings.frosted_glass && st.modern_look() { crate::glass::Fill::Frost } else { crate::glass::Fill::Solid }, 0)
    } else {
        (control_glass(st), bg(st))
    };
    let d = st.density;
    let em = pal.px(Role::Chip, d);
    // The words are measured once for this message; the pill's size comes from them.
    let key = st.message_words_key_now();
    if st.message_text.get().0 != key {
        let label = act.map_or("", |a| st.tr(a.label()));
        let t = r.measure(msg, em, 600.0 * d, pal.weight(Role::Chip));
        let a = if label.is_empty() { 0.0 } else { r.measure(label, em, 200.0 * d, pal.weight(Role::Button)) };
        st.set_message_words_w(key, t, a);
    }
    let room = st.toast_pill_room();
    let lines = crate::draw_ui::wrap_lines(r, msg, em, room, 3, pal.weight(Role::Chip));
    if st.message_lines.get() != (key, lines.len().clamp(1, 3) as u8) {
        st.set_message_lines(key, lines.len());
    }
    let Some((pill, action)) = st.toast_pill_rects() else { return false };
    glass::draw_message_pill_lines(gl, r, batch, pal, d, pill, action, &lines, act.map_or("", |a| st.tr(a.label())), 0.0, pal.round, fill, under);
    true
}

#[cfg(test)]
mod time_tail_tests {
    use super::time_tail_start;

    #[test]
    fn the_time_and_the_page_stay_together_at_the_end() {
        let s = "Chapter 290: The Night Ferry Home · page 12 · 10:25";
        assert_eq!(&s[time_tail_start(s).unwrap()..], " · page 12 · 10:25");
        let anime = "Episode 7: Lanterns · 11:48";
        assert_eq!(&anime[time_tail_start(anime).unwrap()..], " · 11:48");
        let dotted = "Chapter 5 · Bonus · 09:03";
        assert_eq!(&dotted[time_tail_start(dotted).unwrap()..], " · 09:03", "a chapter's own dot is not a page");
        assert_eq!(time_tail_start("Chapter 1"), None);
    }
}
