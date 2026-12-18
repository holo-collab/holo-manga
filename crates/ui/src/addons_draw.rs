//! The Add-ons page and the question Delete asks, in both looks. Every place comes from
//! `manga_core::ui` (see `ui_addons.rs`), so a tap lands where a thing is drawn.

use manga_core::addons::AddonButton;
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::wrap_lines;
use crate::palette::{palette, Role};

/// The page: one card per add-on this device can use. Modern's cards are rounded glass,
/// Classic's are flat; the words, bar and buttons are the same.
pub(crate) fn draw_addons(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    st.max_scroll = st.addons_max_scroll();
    let (em_t, em_d) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let bar_on = if pal.round { pal.main } else { pal.accent };
    if st.addons_empty() {
        st.max_scroll = 0.0;
        let msg = st.addons_empty_words();
        let (cx, cw) = (st.content_left(), st.content_width());
        let view_h = (st.height - st.bot_ins - hb).max(1.0);
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(cx, hb, cw, view_h), msg, "");
        return;
    }
    measure_statuses(r, st);
    draw_source_row(gl, r, batch, st);
    for row in st.addon_rows() {
        let card = row.card;
        if card.y + card.h < hb || card.y > st.height {
            continue;
        }
        crate::parts::draw_card(batch, pal, d, card);
        let a = row.addon;
        // The name; the state and the buttons are on the line below.
        r.text(gl, batch, a.name(), row.text_x, label_baseline(card.y + 13.0 * d, 22.0 * d, em_t), em_t, row.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        // A download's bar, from the bytes that have arrived.
        if let Some(share) = st.addon_share(a) {
            batch.rect(row.bar, Rgba::hex(pal.track).with_alpha(pal.track_alpha), row.bar.h * 0.5);
            batch.rect(Rect::new(row.bar.x, row.bar.y, row.bar.w * share.max(0.015), row.bar.h), Rgba::hex(bar_on), row.bar.h * 0.5);
        }
        // The bottom line: the state's words on the left, the button on the right.
        let (_, bad) = st.addon_state_line(a);
        let (lines, room) = state_lines(r, st, &row);
        let col = if bad { Rgba::hex(pal.error_text) } else { Rgba::hex(pal.sub) };
        for (i, line) in lines.iter().enumerate() {
            let top = row.status.y + i as f32 * gp::ROW_DESC_LINE_DP * d;
            r.text(gl, batch, line, row.text_x, label_baseline(top, gp::ROW_DESC_LINE_DP * d, em_d), em_d, room, col, pal.weight(Role::RowDesc));
        }
        let downloading = st.addon_share(a).is_some();
        for (rect, b) in &row.buttons {
            let (kind, danger) = match b {
                AddonButton::Download | AddonButton::TryAgain => (ButtonKind::Primary, false),
                AddonButton::Cancel | AddonButton::Settings => (ButtonKind::Tinted, false),
                AddonButton::Update => (ButtonKind::Primary, false),
                AddonButton::Delete => (ButtonKind::Quiet, true),
            };
            let loading = downloading && matches!(b, AddonButton::Cancel | AddonButton::Download | AddonButton::Update);
            crate::parts::draw_nested_button_loading(gl, r, batch, pal, st, *rect, b.label(), kind, danger, loading);
        }
        // The rest of the card's actions are behind three dots, as on an extension's row.
        if let Some(m) = row.more {
            crate::glass::draw_dots(batch, m.x + m.w * 0.5, m.y + m.h * 0.5, 20.0 * d, Rgba::hex(pal.text));
        }
    }
}

/// The "Torrentio source" row: the same card, words and buttons as the add-on rows.
fn draw_source_row(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(row) = st.addon_source_row() else { return };
    let pal = palette(st);
    let d = st.density;
    if row.card.y + row.card.h < st.header_bottom() || row.card.y > st.height {
        return;
    }
    let (em_t, em_d) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    crate::parts::draw_card(batch, pal, d, row.card);
    r.text(gl, batch, manga_core::ui::SOURCE_TITLE, row.text_x, label_baseline(row.card.y + 13.0 * d, 22.0 * d, em_t), em_t, row.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    let words = st.addon_source_words();
    let words = middle_cut(r, &words, em_d, row.status.w, pal.weight(Role::RowDesc));
    r.text(gl, batch, &words, row.text_x, label_baseline(row.status.y, row.status.h, em_d), em_d, row.status.w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    for (rect, b) in &row.buttons {
        let kind = ButtonKind::Tinted;
        crate::parts::draw_nested_button(gl, r, batch, pal, d, *rect, b.label(), kind, false);
    }
    if let Some(m) = row.more {
        crate::glass::draw_dots(batch, m.x + m.w * 0.5, m.y + m.h * 0.5, 20.0 * d, Rgba::hex(pal.text));
    }
}

/// `text` cut in its middle with an ellipsis until it fits `max_w` (a long name keeps its start and its end).
pub(crate) fn middle_cut(r: &mut Renderer, text: &str, em_px: f32, max_w: f32, weight: manga_platform::fonts::Weight) -> String {
    let chars: Vec<char> = text.chars().collect();
    if r.measure(text, em_px, max_w * 4.0, weight) <= max_w {
        return text.to_string();
    }
    for drop in 1..chars.len() {
        let keep = chars.len() - drop;
        let (head, tail) = (keep - keep / 2, keep / 2);
        let cut: String = chars[..head].iter().chain(['…'].iter()).chain(chars[chars.len() - tail..].iter()).collect();
        if r.measure(&cut, em_px, max_w * 4.0, weight) <= max_w {
            return cut;
        }
    }
    "…".to_string()
}

/// The words of a row's bottom line cut into the lines drawn, and the room they have: the row's
/// own status place (see `AddonRowAt::status`). They are one line, since the row makes room for
/// them (buttons under the words); only a long reason that is wider than the whole card takes two.
pub(crate) fn state_lines(r: &mut Renderer, st: &AppState, row: &manga_core::ui::AddonRowAt) -> (Vec<String>, f32) {
    let pal = palette(st);
    let em_d = pal.px(Role::RowDesc, st.density);
    let (words, _) = st.addon_state_line(row.addon);
    (wrap_lines(r, &words, em_d, row.status.w, 2, pal.weight(Role::RowDesc)), row.status.w)
}

/// Measures each row's status words once per change (words, size, look) and tells the page, so
/// it can decide whether the buttons fit beside them or stand under them. Nothing at rest.
fn measure_statuses(r: &mut Renderer, st: &AppState) {
    use std::hash::{Hash, Hasher};
    let pal = palette(st);
    let d = st.density;
    let em_d = pal.px(Role::RowDesc, d);
    let text_w = (st.content_width() - 64.0 * d).max(1.0);
    for a in st.addons_listed() {
        let (words, _) = st.addon_state_line(a);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&words, d.to_bits(), text_w.to_bits(), st.modern_look()).hash(&mut h);
        let key = h.finish();
        if st.addon_status_key(a) == Some(key) {
            continue;
        }
        let weight = pal.weight(Role::RowDesc);
        let width = r.measure(&words, em_d, 4000.0 * d, weight);
        let lines = wrap_lines(r, &words, em_d, text_w, 2, weight).len().max(1);
        st.note_addon_status(a, key, width, lines);
    }
}

/// The box that asks before an add-on is deleted: the title and what will stop working, then
/// Cancel and Delete (the red one), drawn as every alert is.
pub(crate) fn draw_addon_dialog(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some((title, text, go)) = st.addon_dialog_words() else { return };
    crate::pages_draw::note_alert_title(r, st, &title);
    let Some((b, buttons)) = st.addon_dialog_rects() else { return };
    // Delete is the red one; Add is an ordinary choice.
    if st.addons.asking_source.is_some() {
        crate::pages_draw::draw_alert_with(gl, r, batch, st, b, Some(buttons[0]), buttons[1], &title, &text, go, 4, false);
    } else {
        crate::pages_draw::draw_alert(gl, r, batch, st, b, buttons, &title, &text, go);
    }
}

/// The notice shown once the first time one of the add-on's sources is opened: one box, one
/// OK button, drawn as every alert is.
pub(crate) fn draw_torrentio_notice(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some((b, ok)) = st.torrentio_notice_rects() else { return };
    crate::pages_draw::draw_alert_with(
        gl, r, batch, st, b, None, ok, manga_core::ui::TORRENTIO_NOTICE_TITLE, manga_core::ui::TORRENTIO_NOTICE_TEXT, manga_core::ui::TORRENTIO_NOTICE_OK,
        manga_core::ui::AppState::torrentio_notice_lines(), false,
    );
}
