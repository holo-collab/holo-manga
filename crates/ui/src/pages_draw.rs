//! Drawing for the glass pages of the tabs: Updates, History and their dialog and pill. Every
//! place comes from `manga_core::ui` (see `ui_updates.rs`, `ui_history.rs`), so a tap lands
//! where a thing is drawn. Rows are on the shared row grid: a 44 by 66 cover at 16 in, the
//! words at 88, and the end glyph in a 44 box centred 26 from the card's edge.

use std::fmt::Write;

use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::{AppState, HistoryRow, ToastAction, UpdButton, UpdRowParts, UpdatesRow};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::{bg, control_glass};
use crate::glass::{self, LineIcon};
use crate::palette::{palette, Palette, Role};
use crate::parts::draw_book_mark;

// ---- shared pieces of a glass row ----

/// The cover (or tile) of a row: placeholder, the book mark, then the picture once it is in.
/// Returns true when the picture is drawn (else the caller asks for it).
fn draw_thumb(r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, key: &str) -> bool {
    let rad = gp::INNER_R_DP * d;
    batch.rect(rect, Rgba::hex(pal.placeholder), rad);
    if let Some(uv) = r.icon_uv(key) {
        batch.image(rect, uv, rad, 1.0);
        return true;
    }
    draw_book_mark(batch, pal, rect);
    false
}

/// A day card: rounded 20, the page's card colour.
fn draw_card(batch: &mut Batch, pal: &Palette, d: f32, card: Rect) {
    batch.rect(card, Rgba::hex(pal.card), pal.r_card * d);
}

/// The rule above the second and later rows of a card: 1 dp, from the row's words to 16 dp
/// short of the card's right edge (Apple's grouped list).
fn draw_rule(batch: &mut Batch, pal: &Palette, d: f32, card_x: f32, card_w: f32, text_x: f32, y: f32) {
    let right = card_x + card_w - gp::ROW_PAD_X_DP * d;
    batch.rect(Rect::new(text_x, y, (right - text_x).max(0.0), d), Rgba::hex(pal.row_div), 0.0);
}

/// A row's name and grey line, centred as a block in the 90 high row. A greyed name is a
/// row that was read.
#[allow(clippy::too_many_arguments)]
fn draw_two_lines(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, parts: &UpdRowParts, title: &str, desc: &str, greyed: bool) {
    let (t, ds) = crate::parts::row_base(pal, gp::THUMB_ROW_DP, 1);
    let ink = Rgba::hex(if greyed { pal.sub } else { pal.text });
    r.text(gl, batch, title, parts.text_x, parts.row.y + t * d, pal.px(Role::RowTitle, d), parts.text_w, ink, pal.weight(Role::RowTitle));
    r.text(gl, batch, desc, parts.text_x, parts.row.y + ds * d, pal.px(Role::RowDesc, d), parts.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
}

/// As `draw_two_lines`, for a grey line that ends in a time after " · " (History's "Chapter 106 ·
/// page 3 · 11:48"): when the line does not fit, the chapter's words give way and end in "…"; the
/// time is always drawn whole, and the page part too unless it would leave the name under 60% of the line.
/// The share of a History grey line the chapter's name keeps before the page part gives way.
const HISTORY_NAME_SHARE: f32 = 0.6;

#[allow(clippy::too_many_arguments)]
fn draw_two_lines_time(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, parts: &UpdRowParts, title: &str, desc: &str) {
    let (t, ds) = crate::parts::row_base(pal, gp::THUMB_ROW_DP, 1);
    r.text(gl, batch, title, parts.text_x, parts.row.y + t * d, pal.px(Role::RowTitle, d), parts.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    let (em, weight, col, base) = (pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc), Rgba::hex(pal.sub), parts.row.y + ds * d);
    let Some(at) = time_tail_start(desc) else {
        r.text(gl, batch, desc, parts.text_x, base, em, parts.text_w, col, weight);
        return;
    };
    let (head, tail) = desc.split_at(at);
    let (full, tail_w) = (r.measure(desc, em, parts.text_w * 4.0, weight), r.measure(tail, em, parts.text_w * 4.0, weight));
    if full <= parts.text_w {
        r.text(gl, batch, desc, parts.text_x, base, em, parts.text_w, col, weight);
        return;
    }
    // The chapter's name has its fair share first: at least HISTORY_NAME_SHARE of the line. When the
    // page and time would take more than the rest, the page part goes and only the time stays.
    let mut tail = tail;
    let mut tail_w = tail_w;
    if tail_w > parts.text_w * (1.0 - HISTORY_NAME_SHARE) {
        if let Some(t) = tail.rfind(" · ").filter(|t| *t > 0) {
            tail = &tail[t..];
            tail_w = r.measure(tail, em, parts.text_w * 4.0, weight);
        }
    }
    // The name is cut by this rule in both looks: the most letters that fit with the dots, no space before them.
    let room = (parts.text_w - tail_w).max(0.0);
    let cut: String;
    let head = if r.measure(head, em, room * 4.0, weight) <= room {
        head
    } else {
        let ends: Vec<usize> = head.char_indices().map(|(i, _)| i).collect();
        let (mut lo, mut hi) = (0, ends.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if r.measure(&format!("{}…", &head[..ends[mid - 1]]), em, room * 4.0, weight) <= room { lo = mid } else { hi = mid - 1 }
        }
        cut = format!("{}…", head[..ends.get(lo.wrapping_sub(1)).copied().unwrap_or(0)].trim_end());
        &cut
    };
    let drawn = r.text(gl, batch, head, parts.text_x, base, em, room + 2.0 * d, col, weight);
    r.text(gl, batch, tail, parts.text_x + drawn, base, em, tail_w + 2.0 * d, col, weight);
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
            draw_card(batch, pal, d, Rect::new(c.x, top + c.y, c.w, c.h));
        }
    }
    for (ry, rh, row) in layout.iter().filter(|_| !wide) {
        if matches!(row, UpdatesRow::Item(_)) {
            open = Some((open.map_or(*ry, |(a, _)| a), ry + rh));
        } else if let Some((a, b)) = open.take() {
            if top + b >= cull && top + a <= bottom {
                draw_card(batch, pal, d, Rect::new(card_x, top + a, card_w, b - a));
            }
        }
    }
    if let Some((a, b)) = open {
        if top + b >= cull && top + a <= bottom {
            draw_card(batch, pal, d, Rect::new(card_x, top + a, card_w, b - a));
        }
    }
    // The words are built once per minute and lent to this frame; the buffers are lent too.
    st.updates_note();
    let note = std::mem::take(&mut st.updates_note_cache.2);
    let (mut key, mut line) = (std::mem::take(&mut st.key_buf), std::mem::take(&mut st.note_buf));
    let (see_why, aem) = ("See why", pal.px(Role::Meta, d));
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
                        let head = note.strip_suffix(" · pull down to check now").unwrap_or(&note);
                        let _ = write!(line, "{head} · pull to check");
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
            UpdatesRow::Header(label) => {
                first_in_day = true;
                if on_screen {
                    glass::draw_label(gl, r, batch, pal, d, left, y, cw - 2.0 * gp::LABEL_X_DP * d, label.as_str());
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
                    draw_rule(batch, pal, d, card_x, card_w, parts.text_x, y);
                }
                let u = &st.updates[*i];
                key.clear();
                let _ = write!(key, "cov:{}:{}", u.source_id, u.manga_url);
                st.updates_summary_into(g, &mut line);
                let greyed = g.iter().all(|&j| st.updates[j].read);
                let all_saved = g.iter().all(|&j| st.updates[j].downloaded);
                let u = &st.updates[*i];
                let missing = !draw_thumb(r, batch, pal, d, parts.thumb, &key);
                draw_two_lines(gl, r, batch, pal, d, &parts, &u.manga_title, &line, greyed);
                let ask = missing.then(|| (u.source_id, u.thumbnail_url.clone()));
                let (cx, cy) = end_centre(parts.end);
                if st.updates_end_glyph(*i) != manga_core::ui::UpdGlyph::None {
                    glass::draw_end_icon(batch, if all_saved { LineIcon::Select } else { LineIcon::Down }, parts.end.x + parts.end.w - gp::END_BOX_OVER_DP * d, cy, 20.0 * d, Rgba::hex(pal.sub));
                }
                // A card of several chapters has its two buttons under the words.
                if grouped {
                    for (b, kind) in st.updates_buttons_pair_in(cell.x, *ry, *rh).into_iter().flatten() {
                        if kind == UpdButton::Download && st.updates_end_glyph(*i) == manga_core::ui::UpdGlyph::None {
                            continue;
                        }
                        let label: &str = match kind {
                            UpdButton::Read if st.kind() == 1 => "Watch",
                            UpdButton::Read => "Read",
                            UpdButton::Download => {
                                // The words are made in the reused line, not in a new String.
                                line.clear();
                                let _ = write!(line, "Download all {}", g.len());
                                &line
                            }
                        };
                        crate::parts::draw_nested_button(gl, r, batch, pal, d, b, label, manga_core::ui::ui_parts::ButtonKind::Quiet, false);
                    }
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
    r.text(gl, batch, words, rect.x, label_baseline(rect.y, rect.h, em), em, room, Rgba::hex(pal.red), pal.weight(Role::Meta));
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
            draw_card(batch, pal, d, Rect::new(fx, y, fw, *h));
        }
    }
    for (ry, h, row) in layout.iter().filter(|_| !wide) {
        let y = &(base + ry);
        if matches!(row, HistoryRow::Item(_)) {
            open = Some((open.map_or(*y, |(a, _)| a), y + h));
        } else if let Some((a, b)) = open.take() {
            if b >= cull && a <= bottom {
                draw_card(batch, pal, d, Rect::new(card_x, a, card_w, b - a));
            }
        }
    }
    if let Some((a, b)) = open {
        if b >= cull && a <= bottom {
            draw_card(batch, pal, d, Rect::new(card_x, a, card_w, b - a));
        }
    }
    let (mut key, mut line) = (std::mem::take(&mut st.key_buf), std::mem::take(&mut st.note_buf));
    let mut first_in_day = true;
    for (n, (ry, h, row)) in layout.iter().enumerate() {
        let y = &(base + ry);
        let on_screen = y + h >= cull && *y <= bottom;
        match row {
            HistoryRow::Header(label) => {
                first_in_day = true;
                if on_screen {
                    glass::draw_label(gl, r, batch, pal, d, left, *y, rw - 2.0 * gp::LABEL_X_DP * d, label);
                }
            }
            HistoryRow::Item(i) => {
                let was_first = first_in_day;
                first_in_day = false;
                if !on_screen {
                    continue;
                }
                let (fx, fw) = view.frames[n];
                let parts = if wide { st.history_parts_in(fx, fw, *y, *h) } else { st.history_parts_at(*y, *h) };
                if !was_first && !wide {
                    draw_rule(batch, pal, d, card_x, card_w, parts.text_x, *y);
                }
                let e = &st.history[*i];
                key.clear();
                let _ = write!(key, "cov:{}:{}", e.source_id, e.manga_url);
                st.history_line_into(*i, &mut line);
                let missing = !draw_thumb(r, batch, pal, d, parts.thumb, &key);
                draw_two_lines_time(gl, r, batch, pal, d, &parts, &e.manga_title, &line);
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
        if pal.round {
            glass::draw_label(gl, r, batch, pal, d, layout.label.x - gp::SIDE_DP * d, layout.label.y, layout.label.w, "Pick up where you left off");
        } else {
            crate::parts::draw_section_label(gl, r, batch, pal, d, "Pick up where you left off", layout.label.x + 16.0 * d, layout.label.y + 25.0 * d, layout.label.w - 32.0 * d);
        }
    }
    let mut key = std::mem::take(&mut st.key_buf);
    for c in &layout.cards {
        if c.card.y + c.card.h < cull || c.card.y > bottom {
            continue;
        }
        let Some(item) = st.history_pickups.get(c.idx) else { continue };
        if pal.round {
            draw_card(batch, pal, d, c.card);
        } else {
            batch.rect(c.card, Rgba::hex(pal.card), 0.0);
        }
        key.clear();
        let _ = write!(key, "cov:{}:{}", item.manga.source_id, item.manga.url);
        let missing = !draw_thumb(r, batch, pal, d, c.thumb, &key);
        let (tem, dem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
        r.text(gl, batch, &item.title, c.text_x, label_baseline(c.card.y + 12.0 * d, 22.0 * d, tem), tem, c.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        r.text(gl, batch, &item.label, c.text_x, label_baseline(c.card.y + 34.0 * d, 18.0 * d, dem), dem, c.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        crate::parts::draw_button(gl, r, batch, pal, d, c.button, "Continue", manga_core::ui::ui_parts::ButtonKind::Primary, false);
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
        glass::draw_dialog_frame(batch, pal, d, b, control_glass(st), bg(st));
    } else {
        batch.rect(b, Rgba::hex(pal.menu), 0.0);
        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }
    let ink = if pal.round { Rgba::hex(pal.sub) } else { glass::glass_ink(pal, false) };
    let pad = gp::DIALOG_PAD_DP * d;
    let room = b.w - 2.0 * pad;
    let (tem, bem) = (pal.px(Role::Heading, d), pal.px(Role::Body, d));
    r.text(gl, batch, title, b.x + pad, label_baseline(b.y + gp::DIALOG_TOP_DP * d, 22.0 * d, tem), tem, room, Rgba::hex(pal.text), pal.weight(Role::Heading));
    let wrapped = crate::draw_ui::wrap_lines(r, text, bem, room, lines, pal.weight(Role::Body));
    st.note_dialog_lines(text, room / d, wrapped.len());
    for (i, line) in wrapped.iter().enumerate() {
        let top = b.y + (gp::DIALOG_TOP_DP + 22.0 + 6.0) * d + i as f32 * gp::ALERT_LINE_DP * d;
        r.text(gl, batch, line, b.x + pad, label_baseline(top, gp::ALERT_LINE_DP * d, bem), bem, room, ink, pal.weight(Role::Body));
    }
    use manga_core::ui::ui_parts::ButtonKind;
    if pal.round {
        // The kit's alert: Cancel is the flat grey Secondary, the action the filled capsule (red
        // here, both actions remove something). Drawn flat: a lens inside the alert would show
        // the page behind it.
        if let Some(cancel) = cancel {
            glass::draw_secondary_button(gl, r, batch, pal, d, cancel, "Cancel");
        }
        crate::grow::flat_lenses(|| glass::draw_button(gl, r, batch, pal, d, go, go_label, ButtonKind::Primary, danger));
    } else {
        if let Some(cancel) = cancel {
            glass::draw_button(gl, r, batch, pal, d, cancel, "Cancel", ButtonKind::Quiet, false);
        }
        glass::draw_button(gl, r, batch, pal, d, go, go_label, ButtonKind::Quiet, danger);
    }
}

/// The box that asks before History clears.
pub(crate) fn draw_history_dialog(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some((b, buttons)) = st.history_dialog_rects() else { return };
    let Some(dlg) = st.history_dialog.as_ref() else { return };
    draw_alert(gl, r, batch, st, b, buttons, &dlg.title, &dlg.text, &dlg.go);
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
        let label = act.map_or("", |a| a.label());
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
    let radius = if pal.round { (pill.h * 0.5).min(24.0 * d) } else { 0.0 };
    glass::glass_surface(batch, pal, d, pill, radius, fill, under, false);
    let ink = glass::glass_ink(pal, false);
    let lh = 18.0 * d;
    let first = pill.y + (pill.h - lines.len() as f32 * lh) * 0.5;
    for (i, line) in lines.iter().enumerate() {
        r.text(gl, batch, line, pill.x + 16.0 * d, label_baseline(first + i as f32 * lh, lh, em), em, room, ink, pal.weight(Role::Chip));
    }
    if let (Some(a), Some(act)) = (action, act) {
        let w = r.measure(act.label(), em, a.w, pal.weight(Role::Chip));
        r.text(gl, batch, act.label(), a.x + (a.w - w) * 0.5, label_baseline(a.y, a.h, em), em, a.w, Rgba::hex(pal.accent), pal.weight(Role::Button));
    }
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
