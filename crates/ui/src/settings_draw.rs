//! Drawing for the glass More app row, Appearance and Downloads. Every place comes from
//! `manga_core::ui` (see `ui_more.rs`, `ui_choices.rs`, `ui_downloads.rs`), so a tap lands
//! where a thing is drawn. Rows are on the shared row grid.

use manga_core::model::{Look, ThemeMode};
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::{AppState, DlRow, DlState};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::bg;
use crate::glass::{self, LineIcon};
use crate::palette::{palette, Palette, Role};

/// The boards' cover colours, used for the look previews.
const TILES: [u32; 6] = [0x2F5F6F, 0x7A5A4A, 0x4A5A8A, 0x6A3A3A, 0x3F6A4A, 0x6B5A2E];

// Card and row divider helpers live in `crate::parts` (`draw_card`, `draw_card_divider`, `draw_card_divider_from`).

// ---- Appearance ----

/// The picture in a look card: a frame with six covers' worth of tiles, 3 by 2, square or rounded as
/// that look draws them, filling the frame evenly (the same space above, below and at the sides).
/// The corners are drawn whatever look the page itself is in: a tile shows its own look.
fn draw_look_picture(batch: &mut Batch, fill: Rgba, inner: Rect, round: bool, d: f32) {
    let rect = |batch: &mut Batch, r: Rect, c: Rgba, radius: f32| if round { batch.rect_raw(r, c, radius) } else { batch.rect(r, c, 0.0) };
    rect(batch, inner, fill, gp::INNER_R_DP * d);
    let (pad, gap) = (8.0 * d, 5.0 * d);
    let th = (inner.h - 2.0 * pad - gap) * 0.5;
    let tw = (inner.w - 2.0 * pad - 2.0 * gap) / 3.0;
    for (k, col) in TILES.iter().enumerate() {
        let (cx, cy) = ((k % 3) as f32, (k / 3) as f32);
        rect(batch, Rect::new(inner.x + pad + cx * (tw + gap), inner.y + pad + cy * (th + gap), tw, th), Rgba::hex(*col), 6.0 * d);
    }
}

/// The glass Appearance page: the look cards, Theme, Frosted glass, then the Library and
/// Size cards. Returns nothing; the scroll range is set here.
pub(crate) fn draw_appearance_glass(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use crate::palette::{MODERN_DARK, MODERN_LIGHT};
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let g = st.appearance_geom();
    st.max_scroll = (g.total_h + 16.0 * d - (st.page_bottom() - hb)).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let top = hb - st.scroll_y;
    let (left, width) = (0.0, st.width);
    let label_w = width - 2.0 * gp::LABEL_X_DP * d;
    let hide_look = st.big_on() || st.platform_lacks.contains(&manga_core::ui::Lacks::ModernLook);
    // Big-screen or Lite mode fixes the look: no Look label and no cards then.
    if !hide_look {
        let ly = top + g.look_label_y;
        if ly + gp::LABEL_H_DP * d >= cull && ly <= st.height {
            crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, ly, label_w, st.tr("Look"));
        }
    }
    // The two look cards: a preview of the page in that look, the name and what it is.
    let modern_pal = if st.dark() { &MODERN_DARK } else { &MODERN_LIGHT };
    let cards = st.look_card_rects();
    let shown_cards = if hide_look { 0 } else { cards.len() };
    let looks = [(st.tr("Classic"), Look::Classic), (st.tr("Modern"), Look::Modern)];
    let _ = modern_pal;
    for (c, (name, look)) in cards.iter().take(shown_cards).zip(looks) {
        if c.y + c.h < cull || c.y > st.height {
            continue;
        }
        let on = st.settings.look == look;
        crate::parts::draw_card_clipped(batch, pal, d, *c, (cull, st.height));
        let round = look == Look::Modern;
        let inner = Rect::new(c.x + 16.0 * d, c.y + 16.0 * d, c.w - 32.0 * d, 96.0 * d);
        // Each tile shows its own look: on Classic's flat page the Modern tile still draws its rounded corners.
        // Classic is dark only: its tile previews the dark page whatever the theme is.
        let fill = if round { Rgba::hex(bg(st)) } else { Rgba::hex(crate::palette::CLASSIC.bg) };
        draw_look_picture(batch, fill, inner, round, d);
        let footer_y = inner.y + inner.h;
        let footer_h = (c.y + c.h - footer_y).max(1.0);
        let em = pal.px(Role::RowTitle, d);
        r.text(gl, batch, name, c.x + 16.0 * d, label_baseline(footer_y, footer_h, em), em, c.w - 52.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        if on {
            batch.outline(*c, Rgba::hex(pal.main), pal.r_card * d, 2.0 * d);
            // Centred vertically with the label in the footer, clear of the card's corner curve.
            crate::parts::draw_tick(batch, pal, d, c.x + c.w - 26.0 * d, footer_y + footer_h * 0.5, true);
        } else {
            batch.outline(*c, Rgba::hex(pal.row_div), pal.r_card * d, 1.0 * d);
        }
    }
    if st.look_rows_shown() {
        let ty = top + g.theme_label_y;
        if ty + gp::LABEL_H_DP * d >= cull && ty <= st.height {
            crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, ty, label_w, st.tr("Theme"));
        }
        let modes = [(st.tr("Dark"), ThemeMode::Dark), (st.tr("Light"), ThemeMode::Light), (st.tr("System"), ThemeMode::System)];
        let opts = st.theme_option_rects();
        let active = modes.iter().position(|(_, m)| st.settings.theme_mode == *m).unwrap_or(0);
        if opts[0].y + opts[0].h >= cull && opts[0].y <= st.height {
            if pal.round {
                let track = Rect::new(opts[0].x, opts[0].y, (opts[2].x + opts[2].w) - opts[0].x, opts[0].h);
                let seg = gp::segmented(track.x, track.y, track.w, 3, d);
                let (drag_place, drag_held) = st.seg_drag_state(manga_core::ui::SegDragKind::ThemeMode);
                glass::draw_segmented_interactive(
                    gl,
                    r,
                    batch,
                    pal,
                    d,
                    &seg,
                    &[modes[0].0, modes[1].0, modes[2].0],
                    Some(drag_place.unwrap_or(active as f32)),
                    1.0,
                    drag_held,
                    Some((crate::draw_ui::bar_glass(st), bg(st))),
                );
            } else {
                crate::parts::draw_segmented(gl, r, batch, pal, d, &opts, &[modes[0].0, modes[1].0, modes[2].0], active);
            }
        }
    }
    // Frosted glass, optional Glass quality, and Reduce motion: rows of one grouped card.
    enum ToggleOrPick<'a> {
        Switch(Rect, &'a str, bool),
        Pick(Rect, &'a str, String),
    }
    impl ToggleOrPick<'_> {
        fn rect(&self) -> Rect {
            match self {
                Self::Switch(r, _, _) | Self::Pick(r, _, _) => *r,
            }
        }
    }
    let mut rows: Vec<ToggleOrPick<'_>> = Vec::with_capacity(3);
    if st.frosted_row_shown() {
        rows.push(ToggleOrPick::Switch(st.frosted_row_rect(), st.tr("Frosted glass"), st.settings.frosted_glass));
    }
    if st.glass_quality_row_shown() {
        rows.push(ToggleOrPick::Pick(st.glass_quality_row_rect(), st.tr("Glass quality"), st.glass_quality_value_label()));
    }
    if st.look_rows_shown() {
        rows.push(ToggleOrPick::Switch(st.reduce_row_rect(), st.tr("Reduce motion"), st.reduced_motion()));
    }
    // Grouped rows share one card with rules between them.
    if let (Some(a), Some(b)) = (rows.first(), rows.last()) {
        let (ra, rb) = (a.rect(), b.rect());
        crate::parts::draw_card_clipped(batch, pal, d, Rect::new(ra.x, ra.y, ra.w, rb.y + rb.h - ra.y), (cull, st.height));
    }
    for (n, row) in rows.into_iter().enumerate() {
        let f = row.rect();
        if f.y + f.h < cull || f.y > st.height {
            continue;
        }
        if n > 0 {
            crate::parts::draw_card_divider(batch, pal, d, f, f.y);
        }
        match row {
            ToggleOrPick::Switch(_, name, on) => {
                let fg = gp::row_grid(f, gp::RowLead::None, gp::RowEnd::Switch, d);
                let (tb, _) = crate::parts::row_base(pal, f.h / d, 0);
                r.text(gl, batch, name, fg.text_x, f.y + tb * d, pal.px(Role::RowTitle, d), fg.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                if let Some(e) = fg.end {
                    crate::parts::draw_switch(batch, pal, d, e, on);
                }
            }
            ToggleOrPick::Pick(_, name, value) => {
                let fg = gp::row_grid(f, gp::RowLead::None, gp::RowEnd::Glyph, d);
                crate::parts::draw_row_text(gl, r, batch, pal, d, fg.text_x, f.y, fg.text_w, name, &value, 1, 0);
                if let Some(e) = fg.end {
                    crate::draw_ui::draw_row_updown(batch, pal, d, e);
                }
            }
        }
    }
    let lib_ly = top + g.library_label_y;
    if lib_ly + gp::LABEL_H_DP * d >= cull && lib_ly <= st.height {
        crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, lib_ly, label_w, st.tr("Library"));
    }
    use manga_core::ui::{AppearanceRow, SettingsSection::Appearance};
    let list = st.appearance_rows();
    let row_at = |i: usize| st.card_row_rect(st.settings_row_rect(Appearance, i));
    // The Library card holds the rows before Size and Big-screen mode, which have cards of their own.
    let in_library = list.iter().take_while(|r| !matches!(r, AppearanceRow::Language | AppearanceRow::Size | AppearanceRow::BigScreen)).count();
    let (first, last) = (st.settings_row_rect(Appearance, 0), st.settings_row_rect(Appearance, in_library - 1));
    crate::parts::draw_card_clipped(batch, pal, d, st.card_row_rect(Rect::new(0.0, first.y, width, last.y + last.h - first.y)), (cull, st.height));
    for (i, kind) in list.iter().enumerate().skip(in_library) {
        let (label, y) = if *kind == AppearanceRow::Language { (st.tr("Language"), g.language_label_y) } else if *kind == AppearanceRow::Size { (st.tr("Size"), g.size_label_y) } else { (st.tr("Big screen"), g.big_label_y) };
        let ly = top + y;
        if ly + gp::LABEL_H_DP * d >= cull && ly <= st.height {
            crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, ly, label_w, label);
        }
        crate::parts::draw_card_clipped(batch, pal, d, row_at(i), (cull, st.height));
    }
    for (i, kind) in list.iter().enumerate() {
        let row = row_at(i);
        if row.y + row.h < cull || row.y > st.height {
            continue;
        }
        let (title, value) = st.appearance_row_words(i);
        let switch = matches!(kind, AppearanceRow::Badges | AppearanceRow::BigScreen);
        let rg = gp::row_grid(row, gp::RowLead::None, if switch { gp::RowEnd::Switch } else { gp::RowEnd::Glyph }, d);
        if i > 0 && i < in_library {
            crate::parts::draw_card_divider(batch, pal, d, row, row.y);
        }
        if value.is_empty() {
            let (tb, _) = crate::parts::row_base(pal, row.h / d, 0);
            r.text(gl, batch, title, rg.text_x, row.y + tb * d, pal.px(Role::RowTitle, d), rg.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        } else {
            crate::parts::draw_row_text(gl, r, batch, pal, d, rg.text_x, row.y, rg.text_w, title, &value, 1, 0);
        }
        if let Some(e) = rg.end {
            match kind {
                AppearanceRow::Badges => crate::parts::draw_switch(batch, pal, d, e, st.settings.show_unread_badges),
                AppearanceRow::BigScreen => crate::parts::draw_switch(batch, pal, d, e, st.big.on),
                _ if st.setting_choice_at(Appearance, i).is_some() => crate::draw_ui::draw_row_updown(batch, pal, d, e),
                _ => crate::parts::draw_row_chevron(batch, pal, d, e),
            }
        }
    }
}

// ---- Downloads ----

/// The glass Downloads page: the note line, then Now, Didn't finish and Waiting, each a label
/// over a card of rows with a cover, the name, how far, and what the end glyph does.
pub(crate) fn draw_downloads_glass(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let (left, cw) = (st.content_left(), st.content_width());
    // The page's lines, held for the whole frame: one lookup, no rebuild unless the queue changed.
    let view = st.downloads_view();
    if view.counts == (0, 0, 0) {
        st.max_scroll = 0.0;
        let (msg, sub) = st.downloads_empty_words();
        let view_h = (st.page_bottom() - hb).max(1.0);
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(left, hb, cw, view_h), msg, sub);
        return;
    }
    st.max_scroll = st.downloads_max_scroll_of(&view);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let top = hb - st.scroll_y;
    let (card_x, card_w) = (left + gp::SIDE_DP * d, (cw - 2.0 * gp::SIDE_DP * d).max(1.0));
    // The cards behind each run of rows.
    let mut open: Option<(f32, f32)> = None;
    for at in view.rows.iter() {
        if let (DlRow::Job(_), Some((x, w))) = (&at.row, at.cell) {
            // Side by side, each job is a card of its own.
            if top + at.y + at.h >= cull && top + at.y <= st.height {
                crate::parts::draw_card_clipped(batch, pal, d, Rect::new(x, top + at.y, w, at.h), (cull, st.height));
            }
        } else if matches!(at.row, DlRow::Job(_)) {
            open = Some((open.map_or(at.y, |(a, _)| a), at.y + at.h));
        } else if let Some((a, b)) = open.take() {
            if top + b >= cull && top + a <= st.height {
                crate::parts::draw_card_clipped(batch, pal, d, Rect::new(card_x, top + a, card_w, b - a), (cull, st.height));
            }
        }
    }
    if let Some((a, b)) = open {
        if top + b >= cull && top + a <= st.height {
            crate::parts::draw_card_clipped(batch, pal, d, Rect::new(card_x, top + a, card_w, b - a), (cull, st.height));
        }
    }
    let mut desc = std::mem::take(&mut st.note_buf);
    let mut prev_job = false;
    for at in view.rows.iter() {
        let y = top + at.y;
        let on_screen = y + at.h >= cull && y <= st.height;
        let is_job = matches!(at.row, DlRow::Job(_));
        let after_job = std::mem::replace(&mut prev_job, is_job);
        if !on_screen {
            continue;
        }
        match &at.row {
            DlRow::Note => glass::draw_note(gl, r, batch, pal, d, left, y, cw, &view.note, None),
            DlRow::Header(label) => {
                if *label == "Didn't finish" {
                    // Measure and place Clear unfinished / Retry all first so the heading never overlaps them on narrow phones.
                    let em = pal.px(Role::Meta, d);
                    let (clear, retry) = (st.tr("Clear unfinished"), st.tr("Retry all"));
                    let cwid = st.cached_text_w(clear, em, || r.measure(clear, em, 400.0 * d, pal.weight(Role::Meta)));
                    let rwid = st.cached_text_w(retry, em, || r.measure(retry, em, 400.0 * d, pal.weight(Role::Meta)));
                    st.set_dl_action_widths(cwid, rwid);
                    let actions = st.downloads_header_actions();
                    let max_lbl_w = actions.map_or(cw - 2.0 * gp::LABEL_X_DP * d, |(c, _)| {
                        (c.x - left - gp::LABEL_X_DP * d - 8.0 * d).max(40.0 * d)
                    });
                    crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, y, max_lbl_w, st.tr(label));
                    if let Some((c, rt)) = actions {
                        let base = label_baseline(y, gp::LABEL_H_DP * d, pal.px(Role::SectionLabel, d));
                        let (rx, cx) = (rt.x + rt.w - 8.0 * d - rwid, c.x + c.w - 8.0 * d - cwid);
                        r.text(gl, batch, clear, cx, base, em, cwid + 4.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Meta));
                        r.text(gl, batch, retry, rx, base, em, rwid + 4.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Meta));
                    }
                } else {
                    crate::parts::draw_section_label_box(gl, r, batch, pal, d, left, y, cw - 2.0 * gp::LABEL_X_DP * d, st.tr(label));
                }
            }
            DlRow::Job(i) => {
                let i = *i;
                let Some(p) = st.download_job_parts_at(at) else { continue };
                if after_job && at.cell.is_none() {
                    crate::parts::draw_card_divider_from(batch, pal, d, p.row, p.row.y, p.text_x);
                }
                let thumb_key = view.cover_keys.get(&i).map_or("", String::as_str);
                if !crate::parts::draw_cover_thumb(r, batch, pal, p.thumb, 8.0 * d, thumb_key) {
                    // Only a cover not shown yet reads the job's address (the host call clones it).
                    let (sid, url) = (st.download_jobs[i].manga.source_id, st.download_jobs[i].manga.thumbnail_url.clone());
                    st.request_cover_if_needed(sid, thumb_key, &url);
                }
                let two = st.download_job_two_line(i);
                let progress = st.download_job_progress(i);
                st.download_job_desc_into(i, &mut desc);
                // A row that did not finish sets "Chapter N · reason" on up to two lines: measured
                // once for its room (kept in the state), then only read.
                let (lines, split) = if two {
                    crate::parts::measure_desc(r, st, pal, &desc, p.text_w);
                    st.desc_measured(&desc, p.text_w).unwrap_or((1, 0))
                } else {
                    (1, 0)
                };
                let j = &st.download_jobs[i];
                let bar_shift = if progress.is_some() { 5.0 } else { 0.0 };
                let (tb, db) = crate::parts::row_base(pal, p.row.h / d, lines);
                let (te, de) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
                r.text(gl, batch, &j.manga.title, p.text_x, p.row.y + (tb - bar_shift) * d, te, p.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                let col = Rgba::hex(pal.sub);
                if lines >= 2 && split > 0 && split < desc.len() {
                    r.text(gl, batch, desc[..split].trim_end(), p.text_x, p.row.y + db * d, de, p.text_w, col, pal.weight(Role::RowDesc));
                    r.text(gl, batch, &desc[split..], p.text_x, p.row.y + (db + gp::ROW_DESC_LINE_DP) * d, de, p.text_w, col, pal.weight(Role::RowDesc));
                } else {
                    r.text(gl, batch, &desc, p.text_x, p.row.y + (db - bar_shift) * d, de, p.text_w, col, pal.weight(Role::RowDesc));
                }
                if let Some(share) = progress {
                    let bar = Rect::new(p.text_x, p.row.y + gp::progress_bar_top_dp(p.row.h / d) * d, p.text_w, 4.0 * d);
                    batch.rect(bar, Rgba::hex(pal.track).with_alpha(pal.track_alpha), 2.0 * d);
                    batch.rect(Rect::new(bar.x, bar.y, bar.w * share.max(0.02), bar.h), Rgba::hex(pal.main), 2.0 * d);
                }
                let (ex, ey) = (p.end.x + p.end.w * 0.5, p.end.y + p.end.h * 0.5);
                if matches!(j.state, DlState::Failed(_)) {
                    glass::draw_end_icon(batch, LineIcon::Retry, p.end.x + p.end.w - gp::END_BOX_OVER_DP * d, ey, 20.0 * d, Rgba::hex(pal.red));
                } else {
                    crate::draw_ui::draw_clear_mark(batch, pal, d, ex, ey);
                }
            }
        }
    }
    st.note_buf = desc;
}

// ---- Settings on a wide window ----

/// The look cards of Appearance on the wide page, in the card's own look: Modern's have a
/// preview, a name and a line about it; Classic's a miniature of the whole page.
fn draw_wide_look_cards(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, d: f32, cards: [Rect; 2]) {
    use crate::palette::{CLASSIC, MODERN_DARK, MODERN_LIGHT};
    if pal.round {
        let looks = [(st.tr("Classic"), Look::Classic), (st.tr("Modern"), Look::Modern)];
        for (c, (name, look)) in cards.iter().zip(looks) {
            let on = st.settings.look == look;
            let round = look == Look::Modern;
            batch.rect(*c, Rgba::hex(bg(st)), pal.r_card * d);
            let inner = Rect::new(c.x + 12.0 * d, c.y + 12.0 * d, c.w - 24.0 * d, 100.0 * d);
            let fill = if round { Rgba::hex(pal.card) } else { Rgba::hex(CLASSIC.bg) };
            draw_look_picture(batch, fill, inner, round, d);
            let y0 = c.y + 122.0 * d;
            let tb = gp::ROW_NAME_LINE_DP * 0.5 + 0.36 * 17.0;
            r.text(gl, batch, name, c.x + 12.0 * d, y0 + tb * d, pal.px(Role::RowTitle, d), c.w - 24.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            if on {
                batch.outline(*c, Rgba::hex(pal.main), pal.r_card * d, 2.0 * d);
                // The mark stands 12 in from the card's right and foot (clear of its corner curve), below the picture.
                glass::draw_tick(batch, pal, d, c.x + c.w - 24.0 * d, c.y + c.h - 24.0 * d, true);
            } else {
                batch.outline(*c, Rgba::hex(pal.row_div), pal.r_card * d, 1.0 * d);
            }
        }
        return;
    }
    let modern_pal = if st.dark() { &MODERN_DARK } else { &MODERN_LIGHT };
    let looks = [(st.tr("Classic"), &CLASSIC, Look::Classic), (st.tr("Modern"), modern_pal, Look::Modern)];
    for (c, (name, p, look)) in cards.iter().zip(looks) {
        crate::draw_ui::draw_look_card(gl, r, batch, pal, p, d, *c, name, st.settings.look == look, false, Some(pal.bg));
    }
}

/// The wide Settings page: each section is a card in a column, its name a small muted label
/// above it. Only the sections on screen are drawn.
pub(crate) fn draw_settings_wide(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    // Measure every section's notes before the layout, which makes a row as tall as its note
    // needs: the cards are laid out from the real line counts in this very frame.
    {
        let (_, col_w) = st.settings_columns();
        let frame_w = col_w + if pal.round { 2.0 * gp::SIDE_DP * d } else { 0.0 };
        for sec in manga_core::ui::WIDE_SECTIONS {
            let rows = st.settings_rows(sec);
            crate::parts::measure_notes(r, st, pal, &rows, 0.0, frame_w);
        }
        if pal.round {
            crate::parts::measure_notes(r, st, pal, &st.appearance_toggle_rows(), 0.0, frame_w);
        }
    }
    let lay = st.settings_wide_layout();
    st.max_scroll = (lay.total_h + 16.0 * d - (st.page_bottom() - hb)).max(0.0);
    st.settings_apply_focus();
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let top = hb - st.scroll_y;
    let bottom = st.page_bottom();
    for b in lay.boxes.iter() {
        let (y0, y1) = (top + b.label.y, top + b.card.y + b.card.h);
        if y1 < hb || y0 > bottom {
            continue;
        }
        let title = st.tr(b.sec.title());
        crate::parts::draw_section_label_box(gl, r, batch, pal, d, b.label.x - gp::SIDE_DP * d, top + b.label.y, b.label.w, title);
        crate::parts::draw_card(batch, pal, d, Rect::new(b.card.x, top + b.card.y, b.card.w, b.card.h));
        let at = |rc: &Rect| Rect::new(rc.x, rc.y + top, rc.w, rc.h);
        if let Some([c, m]) = b.look {
            draw_wide_look_cards(gl, r, batch, st, pal, d, [at(&c), at(&m)]);
        }
        if let Some((name, opts)) = &b.theme {
            let nm = at(name);
            r.text(gl, batch, st.tr("Theme"), nm.x, label_baseline(nm.y, nm.h, pal.px(Role::SectionLabel, d)), pal.px(Role::SectionLabel, d), nm.w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
            let modes = [(st.tr("Dark"), ThemeMode::Dark), (st.tr("Light"), ThemeMode::Light), (st.tr("System"), ThemeMode::System)];
            let o = [at(&opts[0]), at(&opts[1]), at(&opts[2])];
            let active = modes.iter().position(|(_, m)| st.settings.theme_mode == *m).unwrap_or(0);
            if pal.round {
                let track = Rect::new(o[0].x, o[0].y, (o[2].x + o[2].w) - o[0].x, o[0].h);
                let seg = gp::segmented(track.x, track.y, track.w, 3, d);
                let (drag_place, drag_held) = st.seg_drag_state(manga_core::ui::SegDragKind::ThemeMode);
                glass::draw_segmented_interactive(
                    gl,
                    r,
                    batch,
                    pal,
                    d,
                    &seg,
                    &[modes[0].0, modes[1].0, modes[2].0],
                    Some(drag_place.unwrap_or(active as f32)),
                    1.0,
                    drag_held,
                    None,
                );
            } else {
                crate::parts::draw_segmented(gl, r, batch, pal, d, &o, &[modes[0].0, modes[1].0, modes[2].0], active);
            }
        }
        // Frosted glass, optional Glass quality, and Reduce motion draw as every other row does.
        let toggles = st.appearance_toggle_rows();
        let mut boxes: Vec<(&Option<Rect>, bool)> = Vec::with_capacity(3);
        if st.frosted_row_shown() {
            boxes.push((&b.frosted, false));
        }
        if st.glass_quality_row_shown() {
            boxes.push((&b.glass_quality, true));
        }
        boxes.push((&b.reduce, false));
        for (k, ((rect, pick), (title, sub, kind))) in boxes.into_iter().zip(toggles.iter()).enumerate() {
            let Some(f) = rect else { continue };
            let f = at(f);
            if f.y + f.h < hb || f.y > bottom {
                continue;
            }
            let frame_inset = gp::SIDE_DP * d;
            crate::draw_ui::draw_settings_row(gl, r, batch, st, pal, d, (f.x - frame_inset, f.w + 2.0 * frame_inset), f.y, f.h, k, title, sub, kind, false, pick, false);
            if k + 1 == toggles.len() {
                crate::parts::draw_card_divider(batch, pal, d, f, f.y + f.h);
            }
        }
        let rows = st.settings_rows(b.sec);
        let kinds: Vec<manga_core::ui::SetRowKind> = rows.iter().map(|r| r.2.clone()).collect();
        crate::draw_ui::share_action_width(r, pal, d, &kinds);
        let frame_inset = gp::SIDE_DP * d;
        for (k, ((title, sub, kind), rc)) in rows.iter().zip(b.rows.iter()).enumerate() {
            let rr = at(rc);
            if rr.y + rr.h < hb || rr.y > bottom {
                continue;
            }
            let blocked = st.listed_row_blocked(b.sec, k).is_some() || st.listed_row_disabled(b.sec, k);
            let pick = st.listed_choice_at(b.sec, k).is_some();
            let loading = st.settings_row_loading(b.sec, k);
            crate::draw_ui::draw_settings_row(gl, r, batch, st, pal, d, (rr.x - frame_inset, rr.w + 2.0 * frame_inset), rr.y, rr.h, k, title, sub, kind, blocked, pick, loading);
        }
    }
}

/// The icon of a section of the Settings page's list.
fn section_line_icon(sec: manga_core::ui::SettingsSection) -> LineIcon {
    use manga_core::ui::SettingsSection as S;
    match sec {
        S::Appearance => LineIcon::Palette,
        S::Library => LineIcon::Book,
        S::Reader => LineIcon::Reader,
        S::Player => LineIcon::Player,
        S::Browse => LineIcon::Compass,
        S::DataStorage | S::DiySync | S::LanTransfer => LineIcon::Data,
        S::Translation | S::AiService => LineIcon::Translate,
        S::Tracking => LineIcon::Retry,
        S::Torrentio | S::Extension => LineIcon::Player,
        S::About => LineIcon::Info,
    }
}

/// The wide touch layout's list of sections, left of the open section's page (at negative page
/// positions, which the page shift moves beside the rail): the Back button and "Settings" over
/// the rows, the open section marked the way the rail marks its chosen item. The rows scroll
/// under the header on a short screen.
pub(crate) fn draw_settings_list(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let max = st.settings_list_max_scroll();
    st.settings_list_scroll = st.settings_list_scroll.clamp(0.0, max);
    let under = bg(st);
    let rows = st.settings_list_rows();
    let (hb, bottom) = (st.header_bottom(), st.page_bottom());
    let open = match st.screen {
        manga_core::ui::Screen::SettingsSub(s) => Some(s),
        _ => None,
    };
    // The strip is the page's colour (the window behind it is not). It runs one pixel into
    // the page: the two meet inside a pixel on most screens, and edge to edge they would leave
    // a hairline of the screen's clear colour down the seam.
    let x0 = -manga_core::ui::SETTINGS_PANE_W_DP * d;
    let strip_w = -x0 + 1.0;
    batch.rect(Rect::new(x0, 0.0, strip_w, st.height), Rgba::hex(under), 0.0);
    let (em, ink) = (pal.px(Role::RowTitle, d), Rgba::hex(pal.text));
    for (sec, rc) in st.hub_sections().iter().zip(rows.iter()) {
        if rc.y + rc.h < hb || rc.y > bottom {
            continue;
        }
        let chosen = open == Some(*sec);
        if chosen {
            crate::parts::draw_row_highlight(batch, pal, d, *rc, glass::on_fill(pal), gp::CARD_R_DP, None);
        }
        let col = if chosen { Rgba::hex(pal.accent) } else { ink };
        glass::draw_line_icon_cached(gl, r, batch, section_line_icon(*sec), rc.x + 16.0 * d + 12.0 * d, rc.y + rc.h * 0.5, 24.0 * d, col);
        let tx = rc.x + 16.0 * d + 24.0 * d + 12.0 * d;
        r.text(gl, batch, st.tr(sec.title()), tx, label_baseline(rc.y, rc.h, em), em, (rc.x + rc.w - 8.0 * d - tx).max(8.0), col, pal.weight(Role::RowTitle));
    }
    // The header covers rows scrolled under it.
    let h = st.settings_list_header();
    batch.mark_controls();
    batch.rect(Rect::new(x0, 0.0, strip_w, hb), Rgba::hex(under), 0.0);
    let back = h.lead.unwrap_or_default();
    let fill = crate::draw_ui::control_glass(st);
    glass::draw_capsule(batch, pal, d, back, fill, under);
    glass::draw_back_chevron(batch, back.x + back.w * 0.5, back.y + back.h * 0.5, d, glass::glass_ink(pal, false));
    let em = crate::draw_ui::sub_title_px(r, st, pal, st.tr("Settings"), h.title_room);
    glass::draw_header_title(gl, r, batch, pal, d, &h, st.tr("Settings"), Role::SubTitle, em, Rgba::hex(pal.text));
}

/// The icon of a More row in the list of the two-column page.
fn more_row_line_icon(row: manga_core::ui::MoreRow) -> LineIcon {
    use manga_core::ui::MoreRow as M;
    match row {
        M::DownloadedOnly => LineIcon::PhoneDown,
        M::Incognito => LineIcon::EyeOff,
        M::PrivateLibrary => LineIcon::Lock,
        M::Categories => LineIcon::Tag,
        M::SwitchSources => LineIcon::Globe,
        M::Downloads => LineIcon::Down,
        M::Addons => LineIcon::Puzzle,
        M::Translations => LineIcon::Translate,
        M::Statistics => LineIcon::Data,
        M::Settings => LineIcon::Gear,
        M::About => LineIcon::Info,
    }
}

/// `a` moved `t` of the way to `b`, both 0xRRGGBB.
fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let m = |sh: u32| (((a >> sh) & 0xFF) as f32 * (1.0 - t) + ((b >> sh) & 0xFF) as f32 * t).round() as u32;
    (m(16) << 16) | (m(8) << 8) | m(0)
}

/// The tone of the computer's side panel: the page's own colour mixed a little toward the text
/// colour (Apple's sidebar: a few shades lighter than a dark page, soft grey beside a pale one).
#[cfg(all(test, feature = "wgpu"))]
pub(crate) fn side_tone(pal: &crate::palette::Palette, page: u32) -> u32 {
    let k = if glass::is_dark(pal) { SIDE_TONE_DARK } else { SIDE_TONE_LIGHT };
    mix_rgb(page, pal.text, k)
}

/// The chosen row's neutral capsule on the panel's tone (and the same capsule on a list).
pub(crate) fn side_capsule(pal: &crate::palette::Palette, base: u32) -> u32 {
    // As visible as the side panel's own chosen row (#171717 on the dark page).
    let k = if glass::is_dark(pal) { 0.09 } else { 0.07 };
    mix_rgb(base, pal.text, k)
}

/// The hairline where the panel meets the next column.
pub(crate) fn side_hairline(pal: &crate::palette::Palette, base: u32) -> u32 {
    mix_rgb(base, pal.text, 0.14)
}

#[cfg(all(test, feature = "wgpu"))]
const SIDE_TONE_DARK: f32 = 0.045;
#[cfg(all(test, feature = "wgpu"))]
const SIDE_TONE_LIGHT: f32 = 0.08;

/// The two-column More page's list, left of the section's column (at negative page positions,
/// which the page shift moves beside the side panel). As Apple's sidebar: its own flat surface
/// from the top to the bottom of the window, a shade off the page's (lighter on a dark page,
/// greyer on a light one), a hairline where it meets the section. Rows are an accent outline
/// icon, the name in the text colour and the note under it or at the end, a switch or a grey
/// chevron at the right; the chosen section is a neutral capsule the row's height. No cards, no
/// glass, no shadow, space between the groups, and a grey "Settings" heading over the sections.
pub(crate) fn draw_more_list(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use manga_core::ui::{MoreItem, MORE_PANE_W_DP};
    let pal = palette(st);
    let d = st.density;
    let max = st.settings_list_max_scroll();
    st.settings_list_scroll = st.settings_list_scroll.clamp(0.0, max);
    // The middle column: the page's own colour, a hairline on each side (the side panel's own
    // marks its left), its name at the top.
    let tone = bg(st);
    let capsule = side_capsule(pal, tone);
    let rows = st.more_list_rows();
    let chosen = st.more_chosen();
    let (hb, bottom) = (st.header_bottom(), st.page_bottom());
    // The surface runs one pixel into the section's column (the two meet inside a pixel on
    // most screens); the hairline is the last whole pixel of the strip, so it is drawn on
    // pixels, never between them.
    let x0 = -MORE_PANE_W_DP * d;
    let line_w = d.round().max(1.0);
    batch.rect(Rect::new(x0, 0.0, -x0 + 1.0, st.height), Rgba::hex(tone), 0.0);
    batch.rect(Rect::new(-line_w, 0.0, line_w, st.height), Rgba::hex(side_hairline(pal, tone)), 0.0);
    let (ink, accent) = (Rgba::hex(pal.text), Rgba::hex(pal.accent));
    for row in rows.iter() {
        let rc = row.rect;
        if rc.y + rc.h < hb || rc.y > bottom {
            continue;
        }
        match row.item {
            MoreItem::Switch(m) | MoreItem::Page(m) => {
                if chosen == row.item {
                    batch.rect(rc, Rgba::hex(capsule), rc.h * 0.5);
                }
                let on = match m {
                    manga_core::ui::MoreRow::DownloadedOnly => Some(st.settings.downloaded_only),
                    manga_core::ui::MoreRow::Incognito => Some(st.settings.incognito_mode),
                    _ => None,
                };
                let end = if on.is_some() { gp::RowEnd::Switch } else { gp::RowEnd::Glyph };
                let g = AppState::more_list_grid(rc, end, d);
                crate::parts::draw_grid_ends(batch, pal, d, &g, Some(more_row_line_icon(m)), 22.0, Some(accent), on);
                let (title, note) = st.more_row_text(m);
                crate::parts::draw_row_text(gl, r, batch, pal, d, g.text_x, rc.y, g.text_w, title, &note, 1, 0);
            }
            MoreItem::Section(sec) => {
                if chosen == row.item {
                    batch.rect(rc, Rgba::hex(capsule), rc.h * 0.5);
                }
                let g = AppState::more_list_grid(rc, gp::RowEnd::None, d);
                if let Some(l) = g.lead {
                    glass::draw_lead_icon(batch, section_line_icon(sec), l.x + l.w * 0.5, l.y + l.h * 0.5, 24.0 * d, accent);
                }
                let em = pal.px(Role::RowTitle, d);
                r.text(gl, batch, st.tr(sec.title()), g.text_x, label_baseline(rc.y, rc.h, em), em, g.text_w, ink, pal.weight(Role::RowTitle));
            }
        }
    }
    if let Some(h) = st.more_list_heading() {
        if h.y + h.h > hb && h.y < bottom {
            // Grey, semibold, about the row text's size (Apple's group heading).
            let em = pal.px(Role::RowTitle, d);
            r.text(gl, batch, st.tr("Settings"), h.x, label_baseline(h.y, h.h, em), em, h.w, Rgba::hex(pal.sub), manga_platform::fonts::Weight::Bold);
        }
    }
    // The header covers rows scrolled under it.
    let h = st.settings_list_header();
    batch.mark_controls();
    batch.rect(Rect::new(x0, 0.0, -x0 - line_w, hb), Rgba::hex(tone), 0.0);
    let title = st.more_list_title();
    // More is a main tab: it has the main tabs' large title, as Library and Updates do.
    glass::draw_header_title(gl, r, batch, pal, d, &h, title, Role::PageTitle, gp::MAIN_TITLE_DP * d, Rgba::hex(pal.text));
}

#[cfg(test)]
mod capsule_tests {
    use super::*;

    /// The chosen row of the two-column More page can be told from its page: the capsule is at least as far from the
    /// page's colour as the side panel's own chosen row is from its panel.
    #[test]
    fn the_chosen_row_capsule_shows_on_the_dark_page() {
        let pal = &crate::palette::MODERN_DARK;
        let (page, cap) = (0x000000u32, side_capsule(pal, 0x000000));
        let lum = |c: u32| ((c >> 16) & 0xFF) as i32;
        assert!(lum(cap) - lum(page) >= 0x15, "capsule {cap:06X} on {page:06X}");
    }
}
