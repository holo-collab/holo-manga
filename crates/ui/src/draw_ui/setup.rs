//! First-start onboarding guide (`Screen::Setup`), split by `SetupPage` variant.

use manga_core::model::{Look, MediaKind};
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::ButtonKind;
use manga_core::ui::{AppState, DoneMark, ListStatus, Screen, SetupLayout, SetupPage, SETUP_EVERY};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;

use crate::glass::{self, LineIcon};
use crate::palette::{palette, Palette, Role, CLASSIC, MODERN_DARK, MODERN_LIGHT};
use crate::parts::draw_button;

use super::bg;
use super::widgets::{
    draw_chevron_v, draw_look_card, draw_search_icon, draw_spinner, pill, shifted, wrap_lines,
};

/// One line of text centred vertically in a line box `lh` tall starting at `top`.
#[allow(clippy::too_many_arguments)]
fn setup_line(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, text: &str, x: f32, top: f32, lh: f32, em: f32, w: f32, col: Rgba, weight: Weight) {
    r.text(gl, batch, text, x, top + lh * 0.5 + em * 0.36, em, w, col, weight);
}

/// Text split into lines once (so the height it takes is known), then drawn line by line.
#[allow(clippy::too_many_arguments)]
fn setup_paragraph(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, lines: &[String], x: f32, top: f32, lh: f32, em: f32, w: f32, col: Rgba, weight: Weight) {
    for (i, line) in lines.iter().enumerate() {
        setup_line(gl, r, batch, line, x, top + i as f32 * lh, lh, em, w, col, weight);
    }
}

/// Lines each centred in the column `x`..`x + w`.
#[allow(clippy::too_many_arguments)]
fn setup_paragraph_centered(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, lines: &[String], x: f32, top: f32, lh: f32, em: f32, w: f32, col: Rgba, weight: Weight) {
    for (i, line) in lines.iter().enumerate() {
        let lw = r.measure(line, em, w, weight).min(w);
        setup_line(gl, r, batch, line, x + (w - lw) * 0.5, top + i as f32 * lh, lh, em, w, col, weight);
    }
}

pub(super) fn setup_centered(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, text: &str, b: Rect, em: f32, col: Rgba, weight: Weight) {
    let tw = r.measure(text, em, b.w, weight);
    r.text(gl, batch, text, b.x + (b.w - tw) * 0.5, b.y + b.h * 0.5 + em * 0.36, em, b.w, col, weight);
}

/// A round-cornered box in Modern, a square one in Classic.
fn setup_box(batch: &mut Batch, pal: &Palette, d: f32, r: Rect, fill: Rgba, radius_dp: f32) {
    batch.rect(r, fill, if pal.round { radius_dp * d } else { 0.0 });
}

pub(super) fn draw_setup(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let Screen::Setup(page) = st.screen else { return };
    let pal = palette(st);
    let d = st.density;
    let (_, w) = st.setup_column();
    let centred = page == SetupPage::Welcome;
    let band = matches!(page, SetupPage::Storage | SetupPage::Lists | SetupPage::Languages);
    let (text_c, sub_c, accent) = (Rgba::hex(pal.text), Rgba::hex(pal.sub), Rgba::hex(pal.accent));
    let ok_c = Rgba::hex(if pal.round && !pal.square && st.dark() { 0x6FD39A } else { pal.green });

    let title_em = 28.0 * d;
    let title_lines = wrap_lines(r, st.tr(AppState::setup_title(page)), title_em, w, 3, pal.weight(Role::PageTitle));
    let body_text = st.setup_body(page);
    let body_lines = match body_text.split_once(" · ").filter(|_| page == SetupPage::Restored) {
        Some((came_back, needs)) => {
            let mut v = wrap_lines(r, came_back, pal.px(Role::Body, d), w, 3, pal.weight(Role::Body));
            let has_card = st.setup_restored.as_ref().is_some_and(|i| i.show_progress_card());
            if !has_card {
                v.extend(wrap_lines(r, needs, pal.px(Role::Body, d), w, 2, pal.weight(Role::Body)));
                if let Some(done) = st.setup_restored_status() {
                    v.extend(wrap_lines(r, &done, pal.px(Role::Body, d), w, 3, pal.weight(Role::Body)));
                }
            } else if let Some(info) = st.setup_restored.as_ref().filter(|i| i.install_finished() && i.missing_sites > 0) {
                let note = if info.missing_sites == 1 {
                    "1 site isn't in your lists.".to_string()
                } else {
                    format!("{} sites aren't in your lists.", info.missing_sites)
                };
                v.extend(wrap_lines(r, &note, pal.px(Role::Body, d), w, 2, pal.weight(Role::Body)));
            }
            v
        }
        None => wrap_lines(r, &body_text, pal.px(Role::Body, d), w, 6, pal.weight(Role::Body)),
    };
    let done_note = if page == SetupPage::Done { st.setup_done_note() } else { None };
    let note1 = match page {
        SetupPage::Done => done_note.as_deref().map(|t| wrap_lines(r, t, pal.px(Role::RowDesc, d), w - 32.0 * d, 3, pal.weight(Role::RowDesc))).unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut notes: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    if page == SetupPage::Lists {
        for (i, kind) in [MediaKind::Manga, MediaKind::Anime].into_iter().enumerate() {
            if let Some((text, _)) = st.setup_list_note(kind) {
                notes[i] = wrap_lines(r, &text, pal.px(Role::RowDesc, d), w - 4.0 * d, 3, pal.weight(Role::RowDesc));
            }
        }
    }
    let counts = [title_lines.len(), body_lines.len(), note1.len(), notes[0].len().max(notes[1].len())];
    st.setup_lines = counts.map(|c| c.clamp(1, 6) as u8);
    let l = st.setup_layout();
    st.max_scroll = (l.content_bottom - l.view_bottom).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let dy = -st.scroll_y;

    let title = shifted(l.title, dy);
    let title_lh = 34.0 * d;
    let body = shifted(l.body, dy);
    let (body_em, body_lh) = (pal.px(Role::Body, d), 22.0 * d);
    if page == SetupPage::Welcome {
        draw_setup_welcome_head(gl, r, batch, st, pal, &l, dy, text_c, sub_c, accent);
    }
    if centred {
        setup_paragraph_centered(gl, r, batch, &title_lines, title.x, title.y, title_lh, title_em, w, text_c, pal.weight(Role::PageTitle));
        setup_paragraph_centered(gl, r, batch, &body_lines, body.x, body.y, body_lh, body_em, w, sub_c, pal.weight(Role::Body));
    } else {
        setup_paragraph(gl, r, batch, &title_lines, title.x, title.y, title_lh, title_em, w, text_c, pal.weight(Role::PageTitle));
        setup_paragraph(gl, r, batch, &body_lines, body.x, body.y, body_lh, body_em, w, sub_c, pal.weight(Role::Body));
    }

    match page {
        SetupPage::Welcome => {}
        SetupPage::Restored => draw_setup_restored(gl, r, batch, st, pal, &l, dy, text_c, sub_c, accent, ok_c),
        SetupPage::Done => draw_setup_done(gl, r, batch, st, pal, &l, dy, &note1, text_c, sub_c),
        SetupPage::Storage => draw_setup_storage(gl, r, batch, st, pal, &l, dy, w, text_c, sub_c, accent),
        SetupPage::Lists => draw_setup_lists(gl, r, batch, st, pal, &l, dy, w, &notes, text_c, sub_c, ok_c),
        SetupPage::Languages => draw_setup_languages(gl, r, batch, st, pal, &l, dy, w, text_c, sub_c),
    }

    draw_setup_chrome(gl, r, batch, st, pal, page, &l, dy, band, sub_c, accent);
}

#[allow(clippy::too_many_arguments)]
fn draw_setup_restored(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    l: &SetupLayout,
    dy: f32,
    text_c: Rgba,
    sub_c: Rgba,
    accent: Rgba,
    ok_c: Rgba,
) {
    let Some(info) = st.setup_restored.clone().filter(|i| i.show_progress_card()) else { return };
    if l.restored_card.h <= 1.0 {
        return;
    }
    let d = st.density;
    let card = shifted(l.restored_card, dy);
    crate::parts::draw_card(batch, pal, d, card);

    let pad = 16.0 * d;
    let row_y = card.y + 14.0 * d;
    let row_h = 24.0 * d;
    let icon_cx = card.x + pad + 9.0 * d;
    let icon_cy = row_y + row_h * 0.5;
    let finished = info.install_done + info.install_failed;
    let total = info.install_total;

    let (heading, count_text, fill_col) = if info.pending_install {
        (st.tr("Loading extension lists...").to_string(), String::new(), accent)
    } else if info.is_installing() {
        (st.tr("Installing extensions...").to_string(), format!("{finished} / {total}"), accent)
    } else if info.install_failed == 0 {
        (st.tr("Extensions installed").to_string(), format!("{finished} / {total}"), ok_c)
    } else {
        (st.tr("Install finished").to_string(), format!("{finished} / {total}"), accent)
    };

    if info.is_installing() {
        let ph = st.spin_phase();
        crate::draw_ui::draw_spinner(batch, pal, &mut st.indicator_drawn, ph, icon_cx, icon_cy, crate::loading::SMALL_DP * d);
    } else if info.install_failed == 0 {
        batch.outline(Rect::new(icon_cx - 9.0 * d, icon_cy - 9.0 * d, 18.0 * d, 18.0 * d), ok_c, 9.0 * d, 1.8 * d);
        glass::draw_check(batch, icon_cx, icon_cy, 11.0 * d, 1.8 * d, ok_c);
    } else {
        batch.circle(icon_cx, icon_cy, 5.0 * d, accent);
    }

    let count_em = pal.px(Role::RowTitle, d);
    let count_w = if count_text.is_empty() {
        0.0
    } else {
        r.measure(&count_text, count_em, 96.0 * d, pal.weight(Role::RowTitle)) + 8.0 * d
    };
    let head_x = card.x + pad + 26.0 * d;
    let head_w = (card.w - pad * 2.0 - 26.0 * d - count_w).max(40.0 * d);
    setup_line(gl, r, batch, &heading, head_x, row_y, row_h, pal.px(Role::RowTitle, d), head_w, text_c, pal.weight(Role::RowTitle));
    if !count_text.is_empty() {
        let cw = r.measure(&count_text, count_em, 96.0 * d, pal.weight(Role::RowTitle));
        setup_line(gl, r, batch, &count_text, card.x + card.w - pad - cw, row_y, row_h, count_em, cw + 4.0 * d, fill_col, pal.weight(Role::RowTitle));
    }

    // Horizontal progress bar.
    let bar_x = card.x + pad;
    let bar_y = card.y + 48.0 * d;
    let bar_w = (card.w - pad * 2.0).max(20.0 * d);
    let bar_h = 6.0 * d;
    let rad = if pal.round { bar_h * 0.5 } else { 0.0 };
    batch.rect(Rect::new(bar_x, bar_y, bar_w, bar_h), sub_c.with_alpha(0.22), rad);
    if info.pending_install || (info.is_installing() && finished == 0) {
        let seg_w = (bar_w * 0.32).max(24.0 * d);
        let phase = st.spin_phase();
        let travel = (bar_w - seg_w).max(0.0);
        let offset = (phase * 2.0).fract();
        let tri = if offset <= 0.5 { offset * 2.0 } else { (1.0 - offset) * 2.0 };
        batch.rect(Rect::new(bar_x + travel * tri, bar_y, seg_w, bar_h), fill_col, rad);
    } else if total > 0 {
        let frac = (finished as f32 / total as f32).clamp(0.06, 1.0);
        batch.rect(Rect::new(bar_x, bar_y, bar_w * frac, bar_h), fill_col, rad);
    }

    // Bottom detail line: latest extension name or failure count.
    let sub = if info.pending_install {
        st.tr("Starting install as soon as lists finish loading").to_string()
    } else if info.is_installing() {
        if info.install_current.is_empty() {
            st.tr("Downloading extensions...").to_string()
        } else if finished == 0 {
            format!("Starting {}...", info.install_current)
        } else {
            format!("Installed {} · {} remaining", info.install_current, total.saturating_sub(finished))
        }
    } else if info.install_failed > 0 {
        format!("{} installed · {} failed", info.install_done, info.install_failed)
    } else {
        st.tr("Ready to continue").to_string()
    };
    setup_line(gl, r, batch, &sub, bar_x, card.y + 62.0 * d, 22.0 * d, pal.px(Role::RowDesc, d), bar_w, sub_c, pal.weight(Role::RowDesc));
}

#[allow(clippy::too_many_arguments)]
fn draw_setup_welcome_head(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    l: &SetupLayout,
    dy: f32,
    text_c: Rgba,
    sub_c: Rgba,
    accent: Rgba,
) {
    let d = st.density;
    let language = shifted(l.app_language, dy);
    crate::parts::draw_card(batch, pal, d, language);
    let cy = language.y + language.h * 0.5;
    glass::draw_line_icon(batch, LineIcon::Globe, language.x + 24.0 * d, cy, 20.0 * d, accent);
    let room = language.w - 76.0 * d;
    let value = st.language_label();
    let em = pal.px(Role::RowDesc, d);
    let vw = r.measure(value, em, room * 0.48, pal.weight(Role::RowDesc)).min(room * 0.48);
    setup_line(gl, r, batch, st.tr("App language"), language.x + 44.0 * d, language.y, language.h, pal.px(Role::RowTitle, d), room - vw - 8.0 * d, text_c, pal.weight(Role::RowTitle));
    setup_line(gl, r, batch, value, language.x + language.w - 32.0 * d - vw, language.y, language.h, em, vw + d, sub_c, pal.weight(Role::RowDesc));
    draw_chevron_v(batch, language.x + language.w - 17.0 * d, cy, 4.0 * d, 2.0 * d, 1.6 * d, false, sub_c);

    let logo = shifted(l.logo, dy);
    setup_box(batch, pal, d, logo, glass::on_fill(pal), 24.0);
    glass::draw_line_icon(batch, LineIcon::Book, logo.x + logo.w * 0.5, logo.y + logo.h * 0.5, logo.w * 0.5, accent);

    if !st.platform_lacks.contains(&manga_core::ui::Lacks::ModernLook) {
        let modern_pal = if st.dark() { &MODERN_DARK } else { &MODERN_LIGHT };
        for (c, (name, p, look)) in l.looks.iter().zip([(st.tr("Classic"), &CLASSIC, Look::Classic), (st.tr("Modern"), modern_pal, Look::Modern)]) {
            draw_look_card(gl, r, batch, pal, p, d, shifted(*c, dy), name, st.settings.look == look, true, None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_setup_done(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    l: &SetupLayout,
    dy: f32,
    note1: &[String],
    text_c: Rgba,
    sub_c: Rgba,
) {
    let d = st.density;
    crate::parts::draw_card(batch, pal, d, shifted(l.done_card, dy));
    let icons = [LineIcon::Globe, LineIcon::Puzzle, LineIcon::Data];
    for (i, (row, info)) in l.done_rows.iter().zip(st.setup_done_rows()).enumerate() {
        let row = shifted(*row, dy);
        if i > 0 {
            crate::parts::draw_divider(batch, pal, d, row.x, row.x + row.w, row.y - d);
        }
        let cy = row.y + row.h * 0.5;
        glass::draw_line_icon(batch, icons[i], row.x + 16.0 * d + 11.0 * d, cy, 22.0 * d, text_c);
        let tw = row.w - 52.0 * d - 56.0 * d;
        setup_line(gl, r, batch, info.title, row.x + 52.0 * d, row.y + 9.0 * d, 22.0 * d, pal.px(Role::RowTitle, d), tw, text_c, pal.weight(Role::RowTitle));
        setup_line(gl, r, batch, &info.desc, row.x + 52.0 * d, row.y + 31.0 * d, 20.0 * d, pal.px(Role::RowDesc, d), tw, sub_c, pal.weight(Role::RowDesc));
        let (mx, my) = (row.x + row.w - 16.0 * d - 10.0 * d, cy);
        match info.mark {
            DoneMark::Check => {
                batch.outline(Rect::new(mx - 10.0 * d, my - 10.0 * d, 20.0 * d, 20.0 * d), sub_c, 10.0 * d, 1.8 * d);
                glass::draw_check(batch, mx, my, 12.0 * d, 1.8 * d, sub_c);
            }
            DoneMark::Spinner => {
                let ph = st.spin_phase();
                draw_spinner(batch, pal, &mut st.indicator_drawn, ph, mx, my, crate::loading::SMALL_DP * d);
            }
            DoneMark::Empty => batch.outline(Rect::new(mx - 10.0 * d, my - 10.0 * d, 20.0 * d, 20.0 * d), sub_c.with_alpha(0.5), 10.0 * d, 1.8 * d),
        }
    }
    let n = shifted(l.done_note, dy);
    setup_paragraph(gl, r, batch, note1, n.x, n.y, 16.0 * d, pal.px(Role::RowDesc, d), n.w, sub_c, pal.weight(Role::RowDesc));
}

#[allow(clippy::too_many_arguments)]
fn draw_setup_storage(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    l: &SetupLayout,
    dy: f32,
    w: f32,
    text_c: Rgba,
    sub_c: Rgba,
    accent: Rgba,
) {
    let d = st.density;
    crate::parts::draw_card(batch, pal, d, shifted(l.folder_card, dy));
    let row = shifted(l.folder_row, dy);
    let icon = Rect::new(row.x + 16.0 * d, row.y + 14.0 * d, 40.0 * d, 40.0 * d);
    setup_box(batch, pal, d, icon, accent.with_alpha(0.14), 12.0);
    let (cx, cy) = (icon.x + 20.0 * d, icon.y + 20.0 * d);
    batch.outline(Rect::new(cx - 9.5 * d, cy - 5.5 * d, 19.0 * d, 14.0 * d), accent, 2.5 * d, 1.9 * d);
    batch.rect(Rect::new(cx - 9.5 * d, cy - 8.5 * d, 7.5 * d, 4.0 * d), accent, 1.5 * d);
    let folder = &st.settings.auto_backup_folder;
    let (name, place, action) = if folder.is_empty() {
        (st.tr("Choose a folder").to_string(), st.tr("Not chosen yet").to_string(), st.tr("Choose"))
    } else {
        let label = manga_core::ui::backup_folder_label(folder);
        let last = label.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(&label).to_string();
        let place = if folder.starts_with("content://") && manga_core::ui::tree_uri_to_path(folder).is_some() { format!("Internal storage, {label}") } else { label };
        (last, place, st.tr("Change"))
    };
    let aw = r.measure(action, pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button));
    let tw = w - 68.0 * d - 12.0 * d - aw - 16.0 * d;
    let (nem, nweight) = (pal.px(Role::RowTitle, d), pal.weight(Role::RowTitle));
    let nlines = wrap_lines(r, &name, nem, tw, 2, nweight);
    if nlines.len() <= 1 {
        setup_line(gl, r, batch, &name, row.x + 68.0 * d, row.y + 15.0 * d, 18.0 * d, nem, tw, text_c, nweight);
        setup_line(gl, r, batch, &place, row.x + 68.0 * d, row.y + 35.0 * d, 18.0 * d, pal.px(Role::RowDesc, d), tw, sub_c, pal.weight(Role::RowDesc));
    } else {
        for (j, line) in nlines.iter().enumerate() {
            setup_line(gl, r, batch, line, row.x + 68.0 * d, row.y + (9.0 + j as f32 * 17.0) * d, 17.0 * d, nem, tw, text_c, nweight);
        }
        setup_line(gl, r, batch, &place, row.x + 68.0 * d, row.y + 44.0 * d, 16.0 * d, pal.px(Role::RowDesc, d), tw, sub_c, pal.weight(Role::RowDesc));
    }
    setup_line(gl, r, batch, action, row.x + w - 16.0 * d - aw, row.y, 68.0 * d, pal.px(Role::Button, d), aw + 4.0 * d, accent, pal.weight(Role::Button));

    let card2 = shifted(l.backup_card, dy);
    crate::parts::draw_card(batch, pal, d, card2);
    let on = st.settings.auto_backup_hours > 0;
    let r1 = shifted(l.row_auto, dy);
    setup_line(gl, r, batch, st.tr("Automatic backups"), r1.x + 16.0 * d, r1.y, r1.h, pal.px(Role::RowTitle, d), w - 100.0 * d, text_c, pal.weight(Role::RowTitle));
    let tg = shifted(l.toggle, dy);
    let (sw_w, sw_h) = (gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
    crate::parts::draw_switch(batch, pal, d, Rect::new(tg.x + 41.0 * d - sw_w, tg.y + 14.0 * d - sw_h * 0.5, sw_w, sw_h), on);
    let r2 = shifted(l.row_often, dy);
    crate::parts::draw_divider(batch, pal, d, card2.x, card2.x + card2.w, r1.y + r1.h);
    setup_line(gl, r, batch, st.tr("How often"), r2.x + 16.0 * d, r2.y + 14.0 * d, 18.0 * d, pal.px(Role::RowTitle, d), w - 32.0 * d, text_c, pal.weight(Role::RowTitle));
    let current = if on { st.settings.auto_backup_hours } else { 24 };
    for (c, hours) in l.chips.iter().zip(SETUP_EVERY) {
        crate::parts::draw_card_chip(gl, r, batch, pal, d, shifted(*c, dy), st.tr(manga_core::ui::auto_backup_label(hours)), hours == current, on);
    }
    let r3 = shifted(l.row_keep, dy);
    crate::parts::draw_divider(batch, pal, d, card2.x, card2.x + card2.w, r2.y + r2.h);
    setup_line(gl, r, batch, st.tr("Keep"), r3.x + 16.0 * d, r3.y, r3.h, pal.px(Role::RowTitle, d), w - 140.0 * d, text_c, pal.weight(Role::RowTitle));
    for (b, plus) in [(l.keep_less, false), (l.keep_more, true)] {
        let b = shifted(b, dy);
        batch.rect(b, Rgba::hex(pal.placeholder), pill(pal, b.h));
        let (cx, cy) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
        batch.stroke(cx - 5.0 * d, cy, cx + 5.0 * d, cy, 2.0 * d, text_c);
        if plus {
            batch.stroke(cx, cy - 5.0 * d, cx, cy + 5.0 * d, 2.0 * d, text_c);
        }
    }
    let kl = shifted(l.keep_less, dy);
    setup_centered(gl, r, batch, &st.settings.auto_backup_keep.to_string(), Rect::new(kl.x + 34.0 * d + 6.0 * d, kl.y, 22.0 * d, kl.h), pal.px(Role::RowTitle, d), text_c, pal.weight(Role::RowTitle));
}

#[allow(clippy::too_many_arguments)]
fn draw_setup_lists(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    l: &SetupLayout,
    dy: f32,
    w: f32,
    notes: &[Vec<String>; 2],
    text_c: Rgba,
    sub_c: Rgba,
    ok_c: Rgba,
) {
    let d = st.density;
    if let Some(b) = l.official_list {
        let busy = st.repo_url_busy(manga_core::ui::OFFICIAL_LIST);
        crate::parts::draw_button_loading(gl, r, batch, pal, st, shifted(b, dy), st.tr(manga_core::ui::OFFICIAL_LIST_LABEL), ButtonKind::Primary, false, busy);
    }
    for (i, kind) in [MediaKind::Manga, MediaKind::Anime].into_iter().enumerate() {
        let lab = shifted(l.labels[i], dy);
        setup_line(gl, r, batch, if i == 0 { st.tr("Manga list") } else { st.tr("Anime list") }, lab.x + 2.0 * d, lab.y, lab.h, pal.px(Role::RowTitle, d), w, text_c, pal.weight(Role::RowTitle));
        let f = shifted(l.fields[i], dy);
        let status = st.setup_list_status(kind);
        let fr = if pal.round { 16.0 * d } else { 0.0 };
        batch.rect(f, Rgba::hex(pal.card), fr);
        let border = match status {
            ListStatus::Loaded => ok_c.with_alpha(0.5),
            ListStatus::Failed(_) => Rgba::hex(pal.error_text).with_alpha(0.6),
            _ => Rgba::hex(pal.div),
        };
        batch.outline(f, border, fr, d);
        let slot = if matches!(status, ListStatus::Empty) { 72.0 * d } else { 36.0 * d };
        let tw = f.w - 14.0 * d - slot - 6.0 * d - 8.0 * d;
        let url = st.setup_list_url(kind);
        if url.is_empty() {
            let long = if i == 0 { st.tr("Paste a manga list address") } else { st.tr("Paste an anime list address") };
            let hint = [long, st.tr("Paste a list address"), st.tr("Paste address")]
                .into_iter()
                .find(|s| r.measure(s, pal.px(Role::Body, d), f32::MAX, pal.weight(Role::Body)) <= tw)
                .unwrap_or(st.tr("Paste address"));
            setup_line(gl, r, batch, hint, f.x + 14.0 * d, f.y, f.h, pal.px(Role::Body, d), tw, Rgba::hex(glass::field_hint_ink(pal)), pal.weight(Role::Body));
        } else {
            setup_line(gl, r, batch, url, f.x + 14.0 * d, f.y, f.h, pal.px(Role::Body, d), tw, text_c, pal.weight(Role::Body));
        }
        let (sx, sy) = (f.x + f.w - 6.0 * d - slot, f.y + 6.0 * d);
        match status {
            ListStatus::Empty => {
                crate::parts::draw_nested_button(gl, r, batch, pal, d, Rect::new(sx, sy, slot, 38.0 * d), st.tr("Paste"), ButtonKind::Primary, false);
            }
            _ => {
                let (cx, cy) = (sx + 18.0 * d, sy + 19.0 * d);
                let tone = match status {
                    ListStatus::Loaded => ok_c,
                    ListStatus::Failed(_) => Rgba::hex(pal.error_text),
                    _ => sub_c,
                };
                batch.rect(Rect::new(cx - 18.0 * d, cy - 18.0 * d, 36.0 * d, 36.0 * d), tone.with_alpha(0.16), 18.0 * d);
                match status {
                    ListStatus::Loaded => glass::draw_check(batch, cx, cy, 18.0 * d, 2.6 * d, tone),
                    ListStatus::Failed(_) => {
                        batch.stroke(cx, cy - 6.0 * d, cx, cy + 1.5 * d, 2.4 * d, tone);
                        batch.circle(cx, cy + 6.0 * d, 1.5 * d, tone);
                    }
                    _ => {
                        let ph = st.spin_phase();
                        st.indicator_drawn = true;
                        crate::parts::draw_tinted_spinner(batch, pal, ph, cx, cy, 16.0 * d, tone);
                    }
                }
            }
        }
        let n = shifted(l.notes[i], dy);
        if n.h > 0.0 {
            let col = match status {
                ListStatus::Loaded => ok_c,
                ListStatus::Failed(_) => Rgba::hex(pal.error_text),
                _ => sub_c,
            };
            setup_paragraph(gl, r, batch, &notes[i], n.x + 2.0 * d, n.y, 16.0 * d, pal.px(Role::RowDesc, d), w - 4.0 * d, col, pal.weight(Role::RowDesc));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_setup_languages(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    l: &SetupLayout,
    dy: f32,
    w: f32,
    text_c: Rgba,
    sub_c: Rgba,
) {
    let d = st.density;
    let s = shifted(l.search, dy);
    crate::parts::draw_text_field(batch, pal, d, s, s.h * 0.5, 1.0);
    draw_search_icon(batch, s.x + 23.0 * d, s.y + s.h * 0.5, d, Rgba::hex(glass::field_hint_ink(pal)));
    let q = st.setup_lang_query.trim();
    if q.is_empty() {
        setup_line(gl, r, batch, st.tr("Find a language"), s.x + 42.0 * d, s.y, s.h, pal.px(Role::Body, d), s.w - 56.0 * d, Rgba::hex(glass::field_hint_ink(pal)), pal.weight(Role::Body));
    } else {
        setup_line(gl, r, batch, q, s.x + 42.0 * d, s.y, s.h, pal.px(Role::Body, d), s.w - 56.0 * d, text_c, pal.weight(Role::Body));
    }
    crate::parts::draw_card(batch, pal, d, shifted(l.lang_card, dy));
    let options = st.setup_language_options();
    if options.is_empty() {
        let row = shifted(l.lang_rows[0], dy);
        setup_line(gl, r, batch, st.tr("No language matches that."), row.x + 16.0 * d, row.y, row.h, pal.px(Role::Body, d), w - 32.0 * d, sub_c, pal.weight(Role::Body));
    }
    let hint = if st.desktop { st.tr("Your computer's language") } else { st.tr("Your phone's language") };
    for (i, (o, row)) in options.iter().zip(&l.lang_rows).enumerate() {
        let row = shifted(*row, dy);
        if row.y + row.h < l.view_top || row.y > l.view_bottom {
            continue;
        }
        if i > 0 {
            crate::parts::draw_divider(batch, pal, d, row.x, row.x + row.w, row.y - d);
        }
        let b = Rect::new(row.x + 16.0 * d, row.y + 11.0 * d, 22.0 * d, 22.0 * d);
        crate::parts::draw_checkbox(batch, pal, d, b, o.selected, 6.0);
        let name_full = r.measure(&o.name, pal.px(Role::RowTitle, d), w, pal.weight(Role::RowTitle));
        let hw_full = if o.hint { r.measure(hint, pal.px(Role::RowDesc, d), 200.0 * d, pal.weight(Role::RowDesc)) } else { 0.0 };
        let max_no_hint = w - 66.0 * d;
        let show_hint = o.hint && name_full <= max_no_hint - hw_full - 12.0 * d;
        let hw = if show_hint { hw_full } else { 0.0 };
        let name_w = if show_hint { w - 50.0 * d - 16.0 * d - hw - 12.0 * d } else { max_no_hint };
        setup_line(gl, r, batch, &o.name, row.x + 50.0 * d, row.y, row.h, pal.px(Role::RowTitle, d), name_w, text_c, pal.weight(Role::RowTitle));
        if show_hint {
            setup_line(gl, r, batch, hint, row.x + row.w - 16.0 * d - hw, row.y, row.h, pal.px(Role::RowDesc, d), hw + 4.0 * d, sub_c, pal.weight(Role::RowDesc));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_setup_chrome(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    page: SetupPage,
    l: &SetupLayout,
    dy: f32,
    band: bool,
    sub_c: Rgba,
    accent: Rgba,
) {
    let d = st.density;
    let page_bg = Rgba::hex(bg(st));
    batch.rect(Rect::new(0.0, 0.0, st.width, l.view_top), page_bg, 0.0);
    batch.rect(Rect::new(0.0, l.view_bottom, st.width, st.height - l.view_bottom), page_bg, 0.0);
    if let Some((step, of)) = st.setup_step_of(page) {
        let head = band || st.big_on();
        let (counter, dots) = if head { (l.counter, l.dots) } else { (shifted(l.counter, dy), shifted(l.dots, dy)) };
        let label = st.setup_step_text(step, of);
        setup_centered(gl, r, batch, &label, counter, pal.px(Role::RowDesc, d), sub_c, pal.weight(Role::RowDesc));
        let mut dx = dots.x;
        for i in 0..of {
            let on = i + 1 == step;
            let dw = if on { 18.0 * d } else { 6.0 * d };
            batch.rect(Rect::new(dx, dots.y, dw, dots.h), if on { accent } else { sub_c.with_alpha(0.45) }, 3.0 * d);
            dx += dw + 6.0 * d;
        }
    }
    if st.big_on() && st.max_scroll > 1.0 {
        let (_, col_w) = st.setup_column();
        let (cx, s, w) = ((st.width + col_w) * 0.5 + 24.0 * d, 9.0 * d, 2.5 * d);
        if st.scroll_y < st.max_scroll - 1.0 {
            draw_chevron_v(batch, cx, l.view_bottom - 14.0 * d, s, s * 0.5, w, false, accent);
        }
        if st.scroll_y > 1.0 {
            draw_chevron_v(batch, cx, l.view_top + 14.0 * d, s, s * 0.5, w, true, accent);
        }
    }
    if let Some(sk) = l.skip {
        let tw = r.measure(st.tr("Skip"), pal.px(Role::Button, d), sk.w, pal.weight(Role::Button));
        let x = if st.big_on() { sk.x + (sk.w - tw) * 0.5 } else { sk.x + sk.w - 4.0 * d - tw };
        setup_line(gl, r, batch, st.tr("Skip"), x, sk.y, sk.h, pal.px(Role::Button, d), sk.w, sub_c, pal.weight(Role::Button));
    }
    let primary_loading = page == SetupPage::Restored
        && st.setup_restored.as_ref().is_some_and(|info| info.is_installing());
    let primary_label = st.setup_primary_label(page);
    crate::parts::draw_button_loading(gl, r, batch, pal, st, l.primary, &primary_label, ButtonKind::Primary, false, primary_loading);
    if let (Some(b), Some(label)) = (l.secondary, st.setup_secondary_label(page)) {
        draw_button(gl, r, batch, pal, d, b, &label, ButtonKind::Quiet, false);
    }
    if let (Some(b), Some(label)) = (l.tertiary, st.setup_tertiary_label(page)) {
        draw_button(gl, r, batch, pal, d, b, &label, ButtonKind::Quiet, false);
    }
}
