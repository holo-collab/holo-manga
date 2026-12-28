//! 120Hz full-resolution GPU manga reader: single/dual/webtoon page renderers, chapter
//! transition card & webtoon footer, classic HUD, tap-zone hints, and reader settings sheet.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, PartialEq, Eq)]
struct ReaderPillKey {
    w_bits: u32,
    h_bits: u32,
    d_bits: u32,
    bot_ins_bits: u32,
    right_ins_bits: u32,
    modern: bool,
    glass_hex: u32,
    atlas_epoch: u64,
    label_hash: u64,
}

thread_local! {
    static READER_PILL_CACHE: RefCell<Option<ReaderPillKey>> = const { RefCell::new(None) };
    static LAST_RECONCILE_KEY: RefCell<Option<(i64, i64, usize, u64, usize, bool, usize)>> = const { RefCell::new(None) };
    static LAST_PAGE_MISSING: RefCell<bool> = const { RefCell::new(true) };
}

fn label_hash(s: &str) -> u64 {
    struct Fnv(u64);
    impl Hasher for Fnv {
        fn finish(&self) -> u64 {
            self.0
        }
        fn write(&mut self, bytes: &[u8]) {
            for &b in bytes {
                self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x1000_0000_01b3);
            }
        }
    }
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    s.hash(&mut h);
    h.finish()
}

use manga_core::i18n::interpolate;
use manga_core::model::ReaderMode;
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_core::ui::{AppState, CardButton, SheetRow, WebtoonFooter, WebtoonFooterButton, WebtoonNextState};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::page_pass::PagePass;
use manga_platform::render::Renderer;

use crate::glass::{self, Fill, LineIcon};
use crate::palette::{palette, Palette, Role, CLASSIC};
use crate::parts::draw_button;

use super::widgets::{
    draw_centered_text, draw_menu_icon, draw_page_wait, draw_wait_label, rect_center, wrap_lines,
    MenuIcon,
};
use super::{draw_browser_check, draw_hover, draw_toast};

/// Shared chapter-summary text block used by both `draw_chapter_card` and `draw_webtoon_footer`.
/// Returns the final baseline `y`.
#[allow(clippy::too_many_arguments)]
fn draw_chapter_summary_text(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    finished: &str,
    next: Option<&str>,
    gap: Option<&str>,
    start_y: f32,
    steps_dp: (f32, f32, f32),
) -> f32 {
    let d = st.density;
    let w = st.width;
    let col_w = (w - 64.0 * d).min(420.0 * d);
    let min_x = (w - col_w) * 0.5;
    let center = |r: &mut Renderer, text: &str, size: f32, weight: Weight| -> f32 {
        (w - r.measure(text, size, col_w, weight)) * 0.5
    };
    let mut y = start_y;
    let lbl = st.tr("Finished");
    let x = center(r, lbl, pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
    r.text(gl, batch, lbl, x, y, pal.px(Role::SectionLabel, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
    y += steps_dp.0 * d;
    let x = center(r, finished, pal.px(Role::Heading, d), pal.weight(Role::Heading));
    r.text(gl, batch, finished, x.max(min_x), y, pal.px(Role::Heading, d), col_w, Rgba::hex(pal.text), pal.weight(Role::Heading));
    y += steps_dp.1 * d;
    let (next_lbl, next_name) = match next {
        Some(n) => (st.tr("Next"), n.to_string()),
        None => (st.tr("That was the last chapter"), st.tr("You're all caught up").to_string()),
    };
    let x = center(r, next_lbl, pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
    r.text(gl, batch, next_lbl, x, y, pal.px(Role::SectionLabel, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
    y += steps_dp.2 * d;
    let x = center(r, &next_name, pal.px(Role::Heading, d), pal.weight(Role::Heading));
    r.text(gl, batch, &next_name, x.max(min_x), y, pal.px(Role::Heading, d), col_w, Rgba::hex(pal.accent), pal.weight(Role::Heading));
    if let Some(gap_msg) = gap {
        y += 26.0 * d;
        let x = center(r, gap_msg, pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
        r.text(gl, batch, gap_msg, x.max(min_x), y, pal.px(Role::RowDesc, d), col_w, Rgba::hex(pal.warn_text), pal.weight(Role::RowDesc));
    }
    y
}

/// The card between chapters: what was finished, what's next, a skipped-chapter warning,
/// and its buttons, on the reader's black.
fn draw_chapter_card(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = crate::palette::reader_content_palette(st);
    let Some(card) = st.chapter_card() else { return };
    let d = st.density;
    let (w, h) = (st.width, st.height);
    batch.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x000000), 0.0);
    let col_w = (w - 64.0 * d).min(420.0 * d);
    draw_chapter_summary_text(
        gl, r, batch, st, pal,
        &card.finished, card.next.as_deref(), card.gap.as_deref(),
        h * 0.5 - 120.0 * d, (28.0, 40.0, 26.0),
    );
    for (b, kind) in st.chapter_card_buttons() {
        let (lbl, k) = match kind {
            CardButton::ReadNext => (st.tr("Read next chapter"), ButtonKind::Primary),
            CardButton::AddToLibrary => (st.tr("Add this series to my library"), ButtonKind::Tinted),
        };
        draw_button(gl, r, batch, pal, d, b, lbl, k, false);
    }
    let hint = if card.next.is_some() {
        if st.desktop { st.tr("or keep turning pages") } else { st.tr("or keep swiping") }
    } else {
        ""
    };
    if let Some((last, _)) = st.chapter_card_buttons().last() {
        if !hint.is_empty() {
            draw_centered_text(gl, r, batch, hint, 0.0, w, last.y + last.h + 28.0 * d, pal.px(Role::RowDesc, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        }
    }
}

fn draw_webtoon_footer(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    footer: &WebtoonFooter,
    top_y: f32,
    phase: f32,
) {
    let pal = crate::palette::reader_content_palette(st);
    let d = st.density;
    let w = st.width;
    let footer_h = st.webtoon_footer_height(footer);
    batch.rect(Rect::new(0.0, top_y, w, footer_h), Rgba::hex(0x000000), 0.0);
    let col_w = (w - 64.0 * d).min(420.0 * d);
    let mut y = draw_chapter_summary_text(
        gl, r, batch, st, pal,
        &footer.finished, footer.next.as_deref(), footer.gap.as_deref(),
        top_y + 34.0 * d, (26.0, 38.0, 24.0),
    );
    match &footer.state {
        WebtoonNextState::Loading => {
            y += 34.0 * d;
            let loading_lbl = st.tr("Loading chapter...").to_string();
            draw_wait_label(gl, r, batch, pal, &mut st.indicator_drawn, phase, d, w * 0.5, y, &loading_lbl, col_w);
        }
        WebtoonNextState::Error(msg) => {
            y += 28.0 * d;
            let ink = if pal.round { Rgba::hex(pal.error_text) } else { Rgba::hex(0xFF4444) };
            let lines = wrap_lines(r, msg, pal.px(Role::RowDesc, d), col_w, 2, Weight::Regular);
            for (i, line) in lines.iter().enumerate() {
                draw_centered_text(gl, r, batch, line, 0.0, w, y + i as f32 * 18.0 * d, pal.px(Role::RowDesc, d), col_w, ink, Weight::Regular);
            }
        }
        _ => {}
    }
    for (b, kind) in st.webtoon_footer_buttons(footer, top_y) {
        let (lbl, k) = match kind {
            WebtoonFooterButton::RetryNext => (st.tr("Retry"), ButtonKind::Tinted),
            WebtoonFooterButton::AddToLibrary => (st.tr("Add this series to my library"), ButtonKind::Tinted),
        };
        draw_button(gl, r, batch, pal, d, b, lbl, k, false);
    }
}

/// Shared vertical webtoon chapter strip drawer used for both the active chapter and the
/// seamlessly preloaded next chapter. Returns `(end_y, visible_center_page)`.
#[allow(clippy::too_many_arguments)]
fn draw_webtoon_chapter_pages(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    wait_pal: &Palette,
    animating: &mut bool,
    screen_u: (u32, u32),
    (w, h, d): (f32, f32, f32),
    (disp_w, pan_x, scroll, pull_top): (f32, f32, f32, f32),
    start_y: f32,
    page_count: usize,
    initial_visible: usize,
    key_for: impl Fn(usize) -> String,
    page_sizes: &HashMap<usize, (u32, u32)>,
    page_progress: &HashMap<usize, u8>,
    page_errors: &HashMap<usize, String>,
    retry_for: impl Fn(usize) -> Option<Rect>,
    phase: f32,
    (retry_label, page_error_template, page_label_template): (&str, &str, &str),
) -> (f32, usize) {
    let mid_y = scroll + h * 0.5;
    let mut cur_y = start_y;
    let mut visible = initial_visible;
    for idx in 0..page_count {
        let mut key_opt: Option<String> = None;
        let (pw, ph) = if let Some(&sz) = page_sizes.get(&idx) {
            sz
        } else {
            let k = key_for(idx);
            let sz = page_pass.size(&k).unwrap_or((1080, 1600));
            key_opt = Some(k);
            sz
        };
        let disp_h = disp_w * (ph as f32 / pw.max(1) as f32);
        let top = cur_y - scroll + pull_top;
        if mid_y >= cur_y && mid_y < cur_y + disp_h {
            visible = idx;
        }
        if top + disp_h > 0.0 && top < h {
            let key = key_opt.unwrap_or_else(|| key_for(idx));
            let dst = Rect::new((w - disp_w) * 0.5 + pan_x, top, disp_w, disp_h);
            if !page_pass.draw(gl, screen_u, &key, dst, 1.0) {
                batch.rect(dst, Rgba::hex(0x141414), 0.0);
                // Only animate loading spinners when the placeholder is actually inside the viewport
                // so preloading off-screen webtoon pages never triggers 8 Hz full-screen redraws at rest.
                draw_page_wait(
                    gl, r, batch, wait_pal, animating, phase, d, w * 0.5, top + disp_h * 0.5, idx + 1,
                    page_progress.get(&idx).copied(), page_errors.get(&idx), retry_for(idx),
                    retry_label, page_error_template, page_label_template,
                );
            }
        }
        cur_y += disp_h;
    }
    (cur_y, visible)
}

#[allow(clippy::too_many_arguments)]
fn draw_webtoon_strip(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
    wait_pal: &Palette,
    screen_u: (u32, u32),
    retry_rect: Rect,
    phase: f32,
    retry_label: &str,
    page_error_template: &str,
    page_label_template: &str,
) {
    let d = st.density;
    let (w, h) = (st.width, st.height);
    let near_end = st.reader.as_ref().is_some_and(|rd| {
        rd.strip_chapter_end_y <= 0.0 || rd.strip_scroll + h + 240.0 * d >= rd.strip_chapter_end_y
    });
    let footer = near_end.then(|| st.webtoon_footer()).flatten();
    let footer_h = footer.as_ref().map_or(0.0, |f| st.webtoon_footer_height(f));
    let labels = (retry_label, page_error_template, page_label_template);

    let (chapter_end_y, pull_top, changed_page, prev_name) = {
        let animating = &mut st.indicator_drawn;
        let Some(reader) = st.reader.as_mut() else { return };
        if let Some(anchor) = reader.strip_anchor {
            let mut y = 0.0f32;
            for idx in 0..anchor.min(reader.pages.len()) {
                let (pw, ph) = page_pass
                    .size(&reader.page_key(idx))
                    .or_else(|| reader.page_sizes.get(&idx).copied())
                    .unwrap_or((1080, 1600));
                y += w * reader.zoom * (ph as f32 / pw.max(1) as f32);
            }
            reader.strip_scroll = y;
        }
        let pull_top = reader.strip_pull_top;
        let disp_w = w * reader.zoom;
        let scroll = reader.strip_scroll;
        let pan_x = reader.pan_x;
        let cur_page = reader.current_page;
        let page_count = reader.pages.len();

        let (chapter_end_y, mut visible_center_page) = draw_webtoon_chapter_pages(
            gl, r, page_pass, batch, wait_pal, animating, screen_u,
            (w, h, d), (disp_w, pan_x, scroll, pull_top), 0.0, page_count, cur_page,
            |idx| reader.page_key(idx), &reader.page_sizes, &reader.page_progress, &reader.page_errors,
            |idx| (idx == cur_page).then_some(retry_rect), phase, labels,
        );
        reader.strip_chapter_end_y = chapter_end_y;
        if reader.strip_anchor.is_none() && chapter_end_y > h && reader.strip_scroll + h >= chapter_end_y - 2.0 * d && !reader.pages.is_empty() {
            visible_center_page = reader.pages.len() - 1;
        }

        let mut next_changed = false;
        let next_ready = reader.next_chapter.as_ref().is_some_and(|n| !n.loading && n.error.is_none() && !n.pages.is_empty());
        if next_ready {
            let next_start_y = chapter_end_y + footer_h;
            reader.next_strip_start_y = Some(next_start_y);
            let sid = reader.manga.source_id;
            let mut end_y = next_start_y;
            if let Some(next) = reader.next_chapter.as_mut() {
                let (next_end_y, vis_next) = draw_webtoon_chapter_pages(
                    gl, r, page_pass, batch, wait_pal, animating, screen_u,
                    (w, h, d), (disp_w, pan_x, scroll, pull_top), next_start_y, next.pages.len(), next.visible_page,
                    |idx| next.page_key(sid, idx), &next.page_sizes, &next.page_progress, &next.page_errors,
                    |_| None, phase, labels,
                );
                end_y = next_end_y;
                if vis_next != next.visible_page {
                    next.visible_page = vis_next;
                    next_changed = true;
                }
            }
            reader.strip_max_scroll = (end_y - h).max(next_start_y).max(0.0);
        } else {
            reader.next_strip_start_y = None;
            reader.strip_max_scroll = (chapter_end_y + footer_h - h).max(0.0);
        }
        if reader.strip_anchor.is_some() {
            reader.strip_scroll = reader.strip_scroll.min(reader.strip_max_scroll);
        }
        let cur_changed = reader.strip_anchor.is_none() && visible_center_page != reader.current_page;
        if cur_changed {
            reader.current_page = visible_center_page;
        }
        let prev_name = if pull_top > 8.0 * d {
            reader.chapters.get(reader.chapter_idx + 1).map(|c| c.name.clone())
        } else {
            None
        };
        (chapter_end_y, pull_top, cur_changed || next_changed || (near_end && reader.next_chapter.is_none() && reader.chapter_idx > 0), prev_name)
    };

    if let Some(footer) = footer.as_ref() {
        let scroll = st.reader.as_ref().map_or(0.0, |rd| rd.strip_scroll);
        let footer_screen_y = chapter_end_y - scroll + pull_top;
        if footer_screen_y + footer_h >= -100.0 && footer_screen_y <= h + 100.0 {
            draw_webtoon_footer(gl, r, batch, st, footer, footer_screen_y, phase);
        }
    }

    if pull_top > 8.0 * d {
        if let Some(prev) = prev_name {
            let ready = pull_top >= st.pull_threshold();
            let tpl = if ready { st.tr("Release for previous: {name}") } else { st.tr("Pull for previous: {name}") };
            let msg = interpolate(tpl, &[("name", &prev)]);
            let em = wait_pal.px(Role::Meta, d);
            let ink = if ready { Rgba::hex(wait_pal.accent) } else { Rgba::hex(wait_pal.sub) };
            draw_centered_text(gl, r, batch, &msg, 0.0, w, (pull_top * 0.5).max(st.top_ins + 20.0 * d), em, w - 32.0 * d, ink, wait_pal.weight(Role::Meta));
        }
    }

    if changed_page {
        st.queue_reader_preloads();
    }
}

pub(super) fn draw_reader_screen(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
    screen: (i32, i32),
    screen_u: (u32, u32),
) {
    let mode = st.reader.as_ref().map(|r| r.mode);
    let has_pages = st.reader.as_ref().is_some_and(|r| !r.pages.is_empty());
    let webtoon_full_cover = has_pages
        && mode == Some(ReaderMode::Webtoon)
        && st.reader.as_ref().is_some_and(|rd| {
            rd.zoom <= 1.01
                && rd.pan_x.abs() < 0.5
                && rd.strip_pull_top <= 0.5
                && rd.strip_chapter_end_y >= st.height
                && rd.strip_scroll + st.height <= rd.strip_chapter_end_y + 0.5
        });
    if webtoon_full_cover {
        manga_platform::gpu::discard_color(gl, screen);
    } else {
        manga_platform::gpu::clear(gl, screen);
    }

    let wait_pal: &'static Palette = crate::palette::reader_content_palette(st);
    let d = st.density;
    let (w, h) = (st.width, st.height);

    let dual_active = st.is_dual_page_active();
    let reconcile_key = st.reader.as_ref().map(|rd| {
        let ch_hash = label_hash(rd.chapter().map(|c| c.url.as_str()).unwrap_or(""));
        (rd.manga.source_id, rd.manga.id, rd.chapter_idx, ch_hash, rd.current_page, dual_active, rd.pages.len())
    });
    let nav_changed = LAST_RECONCILE_KEY.with(|k| *k.borrow() != reconcile_key);
    let need_reconcile = LAST_PAGE_MISSING.with(|m| *m.borrow()) || nav_changed;
    if need_reconcile {
        page_pass.set_reader_pages(st.protected_page_keys());
        page_pass.set_reader_priority_pages(st.priority_page_keys());
        if nav_changed {
            st.warm_reader_next_pages(|key| page_pass.has_or_pending(key));
        }
        st.reconcile_reader_pictures(|key| page_pass.has_or_pending(key));
        LAST_RECONCILE_KEY.with(|k| *k.borrow_mut() = reconcile_key);
    }
    st.refresh_reader_texts();
    let retry_rect = st.reader_retry_rect();
    let bar = st.reader_bar();
    let bar_rtl = st.reader_bar_rtl();
    let scrubbing = st.scrubbing;
    let phase = st.spin_phase();
    let retry_label = st.tr("Retry");
    let page_error_template = st.tr("Couldn't load page {page_no}");
    let page_label_template = st.tr("Page {n}");
    let loading_chapter = st.tr("Loading chapter...");

    if has_pages && mode == Some(ReaderMode::Webtoon) {
        draw_webtoon_strip(
            gl, r, page_pass, batch, st, wait_pal, screen_u, retry_rect, phase,
            retry_label, page_error_template, page_label_template,
        );
    } else if has_pages {
        if dual_active {
            draw_reader_dual_pages(
                gl, r, page_pass, batch, st, wait_pal, screen_u, retry_rect, phase,
                retry_label, page_error_template, page_label_template,
            );
        } else {
            draw_reader_single_page(
                gl, r, page_pass, batch, st, wait_pal, screen_u, retry_rect, phase,
                retry_label, page_error_template, page_label_template,
            );
        }
    } else if st.reader.as_ref().is_some_and(|rd| rd.loading_pages) {
        draw_wait_label(gl, r, batch, wait_pal, &mut st.indicator_drawn, phase, d, w * 0.5, h * 0.5, loading_chapter, w - 32.0 * d);
    } else if let Some(fail) = st.reader_chapter_failure() {
        draw_reader_chapter_error(gl, r, batch, st, wait_pal, fail);
    }

    let page_batch_empty = batch.is_empty();
    LAST_PAGE_MISSING.with(|m| *m.borrow_mut() = !page_batch_empty);

    if st.chapter_card().is_some() {
        draw_chapter_card(gl, r, batch, st);
    }

    let modern = st.modern();
    let can_retain_pill = page_batch_empty
        && has_pages
        && st.chapter_card().is_none()
        && st.reader_crop.is_none()
        && !manga_platform::render::text_log_active()
        && !st.reader_sheet_open
        && !st.pop_glass()
        && !st.jump_open
        && st.hover.is_none()
        && st.toast_msg.is_empty()
        && st.browser_check.is_none()
        && !st.indicator_drawn
        && !st.big_on()
        && st.reader.as_ref().is_some_and(|rd| !rd.hud_visible && st.bars_form() <= 0.003 && !rd.hint);
    if can_retain_pill {
        let pal_glass = crate::palette::palette(st).glass;
        let key = ReaderPillKey {
            w_bits: st.width.to_bits(),
            h_bits: st.height.to_bits(),
            d_bits: st.density.to_bits(),
            bot_ins_bits: st.bot_ins.to_bits(),
            right_ins_bits: st.right_ins.to_bits(),
            modern,
            glass_hex: pal_glass,
            atlas_epoch: r.atlas_epoch(),
            label_hash: label_hash(&st.reader_texts.1),
        };
        if READER_PILL_CACHE.with(|c| *c.borrow() == Some(key)) {
            super::scroll_cache::record_retained_hit();
            r.retained_draw(gl, 1, screen, (0.0, 0.0), None, None);
            return;
        }
        if let Some(reader) = st.reader.as_ref() {
            if !reader.pages.is_empty() && !reader.hint && modern {
                crate::media_draw::draw_reader_corner_count(gl, r, batch, st);
            } else if !reader.pages.is_empty() && !reader.hint && !st.reader_texts.1.is_empty() {
                let lbl = &st.reader_texts.1;
                let lw = r.measure(lbl, 12.5 * d, w, Weight::Bold);
                let (bw, bh) = (lw + 16.0 * d, 24.0 * d);
                let bx = w - bw - 10.0 * d;
                let by = h - st.bot_ins - bh - 8.0 * d;
                batch.rect(Rect::new(bx, by, bw, bh), Rgba::hex(0x000000).with_alpha(0.55), 0.0);
                r.text(gl, batch, lbl, bx + 8.0 * d, by + 17.0 * d, 12.5 * d, bw, Rgba::hex(0xF5F5F5).with_alpha(0.85), Weight::Bold);
            }
        }
        if !r.wants_redraw() {
            r.retained_upload(gl, 1, batch);
            READER_PILL_CACHE.with(|c| *c.borrow_mut() = Some(key));
            super::scroll_cache::record_retained_build();
        }
        r.draw_layer(gl, batch, screen, false);
        return;
    }

    if st.reader_crop.is_some() {
        draw_reader_crop_overlay(gl, r, batch, st);
    } else if let Some(reader) = st.reader.as_ref() {
        let form = st.bars_form();
        if modern && (reader.hud_visible || form > 0.003) {
            let from = batch.len();
            crate::media_draw::draw_reader_hud(gl, r, batch, st);
            let to = batch.len();
            crate::overlay_motion::fade_range(batch, from, to, form);
            if !reader.pages.is_empty() && !reader.hint && form < 0.997 {
                let from = batch.len();
                crate::media_draw::draw_reader_corner_count(gl, r, batch, st);
                let to = batch.len();
                crate::overlay_motion::fade_range(batch, from, to, st.corner_count_form());
            }
        } else if reader.hud_visible {
            draw_reader_classic_hud(gl, r, batch, st, reader, bar, bar_rtl, scrubbing);
        } else if !reader.pages.is_empty() && !reader.hint && modern {
            crate::media_draw::draw_reader_corner_count(gl, r, batch, st);
        } else if !reader.pages.is_empty() && !reader.hint && !st.reader_sheet_open && !st.reader_texts.1.is_empty() {
            let lbl = &st.reader_texts.1;
            let lw = r.measure(lbl, 12.5 * d, w, Weight::Bold);
            let (bw, bh) = (lw + 16.0 * d, 24.0 * d);
            let bx = w - bw - 10.0 * d;
            let by = h - st.bot_ins - bh - 8.0 * d;
            batch.rect(Rect::new(bx, by, bw, bh), Rgba::hex(0x000000).with_alpha(0.55), 0.0);
            r.text(gl, batch, lbl, bx + 8.0 * d, by + 17.0 * d, 12.5 * d, bw, Rgba::hex(0xF5F5F5).with_alpha(0.85), Weight::Bold);
        }
        draw_reader_hint_zones(gl, r, batch, st, modern);
    }

    if st.pop_glass() {
        draw_reader_panel(gl, r, batch, st);
    } else if st.reader_sheet_open {
        draw_reader_sheet(gl, r, batch, st, false);
    }
    crate::jump_draw::draw_jump_panel(gl, r, batch, st);

    draw_hover(gl, r, batch, st);
    let pill_from = batch.len();
    draw_toast(gl, r, batch, st);
    let pill_to = batch.len();
    crate::overlay_motion::finish(batch, st, (pill_from, pill_from), (pill_from, pill_to));
    crate::big_draw::draw_over(gl, r, batch, st);
    draw_browser_check(gl, r, batch, st);
    r.draw_layer(gl, batch, screen, false);
}

#[allow(clippy::too_many_arguments)]
fn draw_reader_dual_pages(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
    wait_pal: &Palette,
    screen_u: (u32, u32),
    retry_rect: Rect,
    phase: f32,
    retry_label: &str,
    page_error_template: &str,
    page_label_template: &str,
) {
    let (w, h, d) = (st.width, st.height, st.density);
    let animating = &mut st.indicator_drawn;
    let Some(reader) = st.reader.as_mut() else { return };
    let half_w = w * 0.5;
    let is_rtl = reader.mode != ReaderMode::Ltr;
    let drag = if reader.zoom <= 1.01 { reader.page_drag_x } else { 0.0 };
    let step_w = w + 16.0 * d;

    let draw_pair = |page_pass: &mut PagePass, base_idx: usize, off_x: f32, zoom: f32, px: f32, py: f32| {
        let i0 = base_idx;
        let i1 = base_idx + 1;
        let next_is_wide = reader.page_sizes.get(&i1).is_some_and(|&(pw, ph)| pw as f32 > ph.max(1) as f32 * 1.15);
        let slots: [(f32, usize); 2] = if is_rtl { [(half_w, i0), (0.0, i1)] } else { [(0.0, i0), (half_w, i1)] };
        for (slot_x, idx) in slots {
            if idx >= reader.pages.len() || (idx == i1 && next_is_wide) {
                continue;
            }
            let key = reader.page_key(idx);
            if let Some((pw, ph)) = page_pass.size(&key) {
                let scale = (half_w / pw.max(1) as f32).min(h / ph.max(1) as f32) * zoom;
                let (dw, dh) = (pw as f32 * scale, ph as f32 * scale);
                let dx = if slot_x < 1.0 { half_w - dw + px + off_x } else { half_w + px + off_x };
                let dy = (h - dh) * 0.5 + py;
                page_pass.draw(gl, screen_u, &key, Rect::new(dx, dy, dw, dh), 1.0);
            }
        }
    };

    draw_pair(page_pass, reader.current_page, drag, reader.zoom, reader.pan_x, reader.pan_y);
    let base = reader.current_page;
    let halves: [(f32, usize); 2] = if is_rtl { [(half_w, base), (0.0, base + 1)] } else { [(0.0, base), (half_w, base + 1)] };
    let mut retry_shown = false;
    for (slot_x, idx) in halves {
        if idx >= reader.pages.len() || page_pass.size(&reader.page_key(idx)).is_some() {
            continue;
        }
        let err = reader.page_errors.get(&idx);
        let retry = (err.is_some() && !retry_shown && drag.abs() < 1.0).then_some(retry_rect);
        retry_shown |= retry.is_some();
        draw_page_wait(
            gl, r, batch, wait_pal, animating, phase, d, slot_x + half_w * 0.5 + drag, h * 0.5, idx + 1,
            reader.page_progress.get(&idx).copied(), err, retry, retry_label, page_error_template, page_label_template,
        );
    }
    if drag.abs() > 0.5 {
        let (neighbor_delta, neighbor_off): (isize, f32) = if drag > 0.0 {
            (if is_rtl { 2 } else { -2 }, drag - step_w)
        } else {
            (if is_rtl { -2 } else { 2 }, drag + step_w)
        };
        let n_idx = reader.current_page as isize + neighbor_delta;
        if n_idx >= 0 && (n_idx as usize) < reader.pages.len() {
            draw_pair(page_pass, n_idx as usize, neighbor_off, 1.0, 0.0, 0.0);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_reader_single_page(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
    wait_pal: &Palette,
    screen_u: (u32, u32),
    retry_rect: Rect,
    phase: f32,
    retry_label: &str,
    page_error_template: &str,
    page_label_template: &str,
) {
    let (w, h, d) = (st.width, st.height, st.density);
    let animating = &mut st.indicator_drawn;
    let Some(reader) = st.reader.as_mut() else { return };
    let cur = reader.current_page;
    let drag = if reader.zoom <= 1.01 { reader.page_drag_x } else { 0.0 };
    let step_w = w + 16.0 * d;
    let is_rtl = reader.mode == ReaderMode::Rtl;

    let draw_single = |page_pass: &mut PagePass, idx: usize, off_x: f32, zoom: f32, px: f32, py: f32| -> bool {
        let key = reader.page_key(idx);
        if let Some((pw, ph)) = page_pass.size(&key) {
            let scale = (w / pw.max(1) as f32).min(h / ph.max(1) as f32) * zoom;
            let (dw, dh) = (pw as f32 * scale, ph as f32 * scale);
            let dx = (w - dw) * 0.5 + px + off_x;
            let dy = (h - dh) * 0.5 + py;
            page_pass.draw(gl, screen_u, &key, Rect::new(dx, dy, dw, dh), 1.0)
        } else {
            false
        }
    };

    if !draw_single(page_pass, cur, drag, reader.zoom, reader.pan_x, reader.pan_y) {
        let retry = (drag.abs() < 1.0).then_some(retry_rect);
        draw_page_wait(
            gl, r, batch, wait_pal, animating, phase, d, w * 0.5 + drag, h * 0.5, cur + 1,
            reader.page_progress.get(&cur).copied(), reader.page_errors.get(&cur), retry, retry_label, page_error_template, page_label_template,
        );
    }

    if drag.abs() > 0.5 {
        let (neighbor_delta, neighbor_off): (isize, f32) = if drag > 0.0 {
            (if is_rtl { 1 } else { -1 }, drag - step_w)
        } else {
            (if is_rtl { -1 } else { 1 }, drag + step_w)
        };
        let n_idx = cur as isize + neighbor_delta;
        if n_idx >= 0 && (n_idx as usize) < reader.pages.len() {
            draw_single(page_pass, n_idx as usize, neighbor_off, 1.0, 0.0, 0.0);
        }
    }
}

fn draw_reader_chapter_error(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    wait_pal: &Palette,
    fail: manga_core::ui::ChapterFailure,
) {
    let (w, h, d) = (st.width, st.height, st.density);
    let ink = if wait_pal.round { Rgba::hex(wait_pal.error_text) } else { Rgba::hex(0xFF4444) };
    let wide = (w - 40.0 * d).min(360.0 * d);
    let (em, line_h) = (14.0 * d, 20.0 * d);
    let lines = wrap_lines(r, &fail.detail, em, wide, 4, Weight::Regular);
    let first = h * 0.5 + 26.0 * d - (lines.len().max(1) - 1) as f32 * line_h;
    let head = wait_pal.px(Role::Heading, d);
    let title_ink = if wait_pal.round { Rgba::hex(wait_pal.text) } else { Rgba::hex(0xE0E0E0) };
    draw_centered_text(gl, r, batch, fail.title, 0.0, w, first - 28.0 * d, head, w, title_ink, wait_pal.weight(Role::Heading));
    for (i, line) in lines.iter().enumerate() {
        draw_centered_text(gl, r, batch, line, 0.0, w, first + i as f32 * line_h, em, w, ink, Weight::Regular);
    }
    if fail.retry {
        let loading = st.reader.as_ref().is_some_and(|rd| rd.loading_pages);
        crate::parts::draw_button_loading(gl, r, batch, wait_pal, st, st.reader_retry_rect(), st.tr("Retry"), ButtonKind::Tinted, false, loading);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_reader_classic_hud(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    reader: &manga_core::ui::ReaderState,
    bar: Rect,
    bar_rtl: bool,
    scrubbing: bool,
) {
    let (w, h, d) = (st.width, st.height, st.density);
    let top_h = st.top_ins + 54.0 * d;
    batch.rect(Rect::new(0.0, 0.0, w, top_h), Rgba::hex(0x141414), 0.0);
    batch.rect(Rect::new(0.0, top_h - 2.0 * d, w, 2.0 * d), Rgba::hex(0x33B5E5), 0.0);
    let ty = st.top_ins + 34.0 * d;
    glass::draw_back_chevron(batch, 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(0x33B5E5));
    let ch_title = reader.chapter().map(|c| c.name.as_str()).unwrap_or(&reader.manga.title);
    let gear = st.reader_settings_button();
    if st.reader_sheet_open {
        batch.rect(gear, Rgba::hex(0x33B5E5).with_alpha(0.22), 0.0);
    }
    let (gx, gy) = rect_center(gear);
    draw_menu_icon(batch, &CLASSIC, gx, gy, d, MenuIcon::Settings, Rgba::hex(0x33B5E5));
    let npu_left = gear.x - 8.0 * d;

    let tl_switch = st.reader_translate_switch();
    let title_right = tl_switch.map_or(npu_left, |s| s.x);
    if let Some(sw) = tl_switch {
        let (lbl, fg, bg) = if st.settings.show_translated {
            (st.tr("Translated"), Rgba::hex(0x99CC00), Rgba::hex(0x99CC00).with_alpha(0.26))
        } else {
            (st.tr("Original"), Rgba::hex(0x9A9A9A), Rgba::hex(0x404040).with_alpha(0.45))
        };
        batch.rect(sw, bg, 0.0);
        draw_centered_text(gl, r, batch, lbl, sw.x, sw.w, ty - 1.0 * d, 13.0 * d, sw.w, fg, Weight::Bold);
    }
    let title_max_w = (title_right - 60.0 * d).max(40.0 * d);
    r.text(gl, batch, ch_title, 52.0 * d, ty, 15.0 * d, title_max_w, Rgba::hex(0xF5F5F5), Weight::Bold);

    let bot_h = 74.0 * d + st.bot_ins;
    let bot_top = h - bot_h;
    batch.rect(Rect::new(0.0, bot_top, w, bot_h), Rgba::hex(0x141414), 0.0);
    let (lcol, rcol) = if bar_rtl { (0x33B5E5, 0x9A9A9A) } else { (0x9A9A9A, 0x33B5E5) };
    let side = bar.x;
    let gy = bot_top + 26.0 * d;
    glass::draw_line_icon(batch, LineIcon::SkipPrev, side * 0.5, gy, 24.0 * d, Rgba::hex(lcol));
    glass::draw_line_icon(batch, LineIcon::SkipNext, w - side * 0.5, gy, 24.0 * d, Rgba::hex(rcol));

    let (bar_x, bar_w, bar_y) = (bar.x, bar.w, bot_top + 24.0 * d);
    batch.rect(Rect::new(bar_x, bar_y, bar_w, 6.0 * d), Rgba::hex(0x303030), 0.0);
    if !reader.pages.is_empty() {
        let total = reader.pages.len();
        let frac = if total > 1 { reader.current_page as f32 / (total - 1) as f32 } else { 0.0 };
        let fill = if frac > 0.0 { (bar_w * frac).max(8.0 * d) } else { 0.0 };
        if fill > 0.0 {
            let fill_x = if bar_rtl { bar_x + bar_w - fill } else { bar_x };
            batch.rect(Rect::new(fill_x, bar_y, fill, 6.0 * d), Rgba::hex(0x33B5E5), 0.0);
        }
        let knob_x = if bar_rtl { bar_x + bar_w * (1.0 - frac) } else { bar_x + bar_w * frac };
        let knob_r = if scrubbing { 11.0 * d } else { 8.0 * d };
        batch.circle(knob_x, bar_y + 3.0 * d, knob_r, Rgba::hex(0x33B5E5));
        if scrubbing {
            let lbl = format!("{}", reader.current_page + 1);
            let lw = r.measure(&lbl, 16.0 * d, w, Weight::Bold);
            let bw = (lw + 24.0 * d).max(44.0 * d);
            let bx = (knob_x - bw * 0.5).clamp(4.0 * d, w - bw - 4.0 * d);
            let by = bar_y - 52.0 * d;
            batch.rect(Rect::new(bx, by, bw, 36.0 * d), Rgba::hex(0x33B5E5), 0.0);
            r.text(gl, batch, &lbl, bx + (bw - lw) * 0.5, by + 25.0 * d, 16.0 * d, bw, Rgba::hex(0x000000), Weight::Bold);
        }
    }

    draw_centered_text(gl, r, batch, &st.reader_texts.0, 0.0, w, bot_top + 56.0 * d, 13.0 * d, w, Rgba::hex(0xF5F5F5), Weight::Bold);
}

fn draw_reader_hint_zones(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, modern: bool) {
    let zones = st.reader_hint_zones();
    if zones.is_empty() {
        return;
    }
    let (w, h, d) = (st.width, st.height, st.density);
    let rp = crate::media_draw::media_pal(st);
    let (hint_ink_c, hint_soft_c) = crate::media_draw::media_inks(st);
    let hint_fill = |a: f32| if modern { Rgba::hex(rp.glass).with_alpha(a) } else { Rgba::hex(0x000000).with_alpha(a) };
    let hint_radius = |bh: f32| if modern { bh * 0.5 } else { 0.0 };
    let hint_line = if modern { hint_soft_c.with_alpha(0.35) } else { Rgba::hex(0x33B5E5).with_alpha(0.6) };
    let hint_edge = if modern { hint_soft_c.with_alpha(0.4) } else { Rgba::hex(0x33B5E5) };
    let (hint_ink, hint_weight) = if modern { (hint_ink_c, rp.weight(Role::Chip)) } else { (Rgba::hex(0xF5F5F5), Weight::Bold) };
    batch.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x000000).with_alpha(0.6), 0.0);
    for (i, (z, lbl)) in zones.iter().enumerate() {
        if i > 0 {
            batch.rect(Rect::new(z.x, 0.0, 1.0 * d, h), hint_line, 0.0);
        }
        let max = z.w - 16.0 * d;
        let em = 15.0 * d;
        let lines: Vec<&str> = if r.measure(lbl, em, w, hint_weight) > max {
            lbl.split(' ').collect()
        } else {
            vec![lbl.as_str()]
        };
        let top = h * 0.5 - (lines.len() as f32 - 1.0) * 10.0 * d;
        let widest = lines.iter().map(|l| r.measure(l, em, max, hint_weight)).fold(0.0, f32::max);
        let pill_rect = Rect::new(z.x + (z.w - widest) * 0.5 - 12.0 * d, top - 22.0 * d, widest + 24.0 * d, lines.len() as f32 * 20.0 * d + 16.0 * d);
        batch.rect(pill_rect, hint_fill(0.8), hint_radius(pill_rect.h));
        for (k, line) in lines.iter().enumerate() {
            draw_centered_text(gl, r, batch, line, z.x, z.w, top + k as f32 * 20.0 * d, em, max, hint_ink, hint_weight);
        }
    }
    let more = st.reader_hint_state();
    let mw = r.measure(more, 13.0 * d, w - 32.0 * d, hint_weight);
    let pill_rect = Rect::new((w - mw) * 0.5 - 14.0 * d, h - st.bot_ins - 62.0 * d, mw + 28.0 * d, 34.0 * d);
    batch.rect(pill_rect, hint_fill(0.85), hint_radius(pill_rect.h));
    batch.outline(pill_rect, hint_edge, hint_radius(pill_rect.h), 1.0 * d);
    r.text(gl, batch, more, (w - mw) * 0.5, pill_rect.y + 22.0 * d, 13.0 * d, w - 32.0 * d, hint_ink, hint_weight);
}

fn draw_reader_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, manga_core::ui::PanelKind::ReaderSettings) else { return };
    let from = batch.len();
    if st.reader_sheet_open {
        crate::grow::flat_lenses(|| draw_reader_sheet(gl, r, batch, st, true));
    }
    crate::grow::finish(batch, st, &view, from, crate::grow::Frame { pal: crate::media_draw::media_pal(st), fill: Fill::Solid, under: 0 });
}

fn draw_reader_sheet(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, grown: bool) {
    let Some(reader) = st.reader.as_ref() else { return };
    let d = st.density;
    let p = st.reader_sheet_rect();
    if p.y >= st.height {
        return;
    }
    if !grown {
        let fade = 1.0 - st.sheet_drag_progress(manga_core::ui::ModalKind::ReaderSheet) * 0.90;
        batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(0x000000).with_alpha(0.45 * fade), 0.0);
    }
    let modern = st.modern();
    let rpal = crate::media_draw::media_pal(st);
    let (accent, ink, soft) = if modern {
        let (i, so) = crate::media_draw::media_inks(st);
        (Rgba::hex(rpal.accent), i, so)
    } else {
        (Rgba::hex(0x33B5E5), Rgba::hex(0xF5F5F5), Rgba::hex(0x9A9A9A))
    };
    if !grown {
        if modern {
            glass::glass_surface(batch, rpal, d, p, gp::SHEET_R_DP * d, Fill::Solid, 0, true);
        } else {
            batch.rect(p, Rgba::hex(0x141414), 0.0);
            batch.outline(p, Rgba::hex(0x33B5E5).with_alpha(0.5), 0.0, 1.0 * d);
        }
    }
    let pad = gp::SHEET_CONTENT_DP * d;
    if modern {
        let bar = st.reader_sheet_bar();
        crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, rpal, &bar, st.tr("Reader controls"), Fill::Solid, 0);
    } else {
        r.text(gl, batch, st.tr("Reader controls"), p.x + pad, p.y + 28.0 * d, 13.0 * d, p.w - 2.0 * pad, soft, Weight::Bold);
    }
    let (list_top, list_foot) = st.reader_sheet_list_bounds();
    for (rect, row) in st.reader_sheet_rows() {
        if rect.y + rect.h < list_top || rect.y > list_foot {
            continue;
        }
        let from = batch.len();
        if st.reader_sheet_gap_before(row) {
            batch.rect(Rect::new(p.x + pad, rect.y - 6.0 * d, p.w - 2.0 * pad, d), if modern { Rgba::hex(0xFFFFFF).with_alpha(0.1) } else { Rgba::hex(0x262626) }, 0.0);
        }
        let (title, on) = match row {
            SheetRow::GroupLayout => (st.tr("Layout").to_string(), None),
            SheetRow::GroupDisplay => (st.tr("Display").to_string(), None),
            SheetRow::Mode(m) => (st.tr(m.label()).to_string(), Some(reader.mode == m)),
            SheetRow::MakeDefault => (st.tr("Use {mode} for every new series").replace("{mode}", st.tr(reader.mode.label())), None),
            SheetRow::Sharpen => (st.tr("Sharpen pages").to_string(), Some(st.settings.npu_upscale)),
            SheetRow::KeepAwake => (st.tr("Keep the screen on").to_string(), Some(st.settings.keep_screen_on)),
            SheetRow::SavePage => (st.tr("Save page image").to_string(), None),
            SheetRow::CropPage => (st.tr("Crop & save").to_string(), None),
            SheetRow::AllSettings => (st.tr("All reader settings").to_string(), None),
        };
        let text_w = p.w - 2.0 * pad - 60.0 * d;
        if matches!(row, SheetRow::GroupLayout | SheetRow::GroupDisplay) {
            r.text(gl, batch, &title, p.x + pad, rect.y + rect.h * 0.5 + 4.0 * d, 11.0 * d, text_w, soft, Weight::Bold);
            batch.clip_y(from, list_top, list_foot);
            continue;
        }
        if matches!(row, SheetRow::MakeDefault | SheetRow::SavePage | SheetRow::CropPage | SheetRow::AllSettings) {
            let (em, weight) = (13.5 * d, palette(st).weight(Role::RowTitle));
            let lines = wrap_lines(r, &title, em, text_w, 2, weight);
            if lines.len() <= 1 {
                r.text(gl, batch, &title, p.x + pad, rect.y + rect.h * 0.5 + 5.0 * d, em, text_w, accent, weight);
            } else {
                let pitch = 17.0 * d;
                let top = rect.y + (rect.h - lines.len() as f32 * pitch) * 0.5;
                for (j, line) in lines.iter().enumerate() {
                    r.text(gl, batch, line, p.x + pad, label_baseline(top + j as f32 * pitch, pitch, em), em, text_w, accent, weight);
                }
            }
            batch.clip_y(from, list_top, list_foot);
            continue;
        }
        let is_mode = matches!(row, SheetRow::Mode(_));
        let picked = is_mode && on == Some(true);
        if picked {
            batch.rect(Rect::new(p.x + gp::SHEET_HILITE_INSET_DP * d, rect.y + 3.0 * d, p.w - 2.0 * gp::SHEET_HILITE_INSET_DP * d, rect.h - 6.0 * d), if modern { glass::on_fill(rpal) } else { accent.with_alpha(0.14) }, if modern { 20.0 * d } else { 0.0 });
        }
        let col = if picked { accent } else { ink };
        r.text(gl, batch, &title, p.x + pad, rect.y + rect.h * 0.5 + 5.5 * d, 15.0 * d, text_w, col, palette(st).weight(Role::RowTitle));
        let cx = p.x + p.w - pad - 12.0 * d;
        let cy = rect.y + rect.h * 0.5;
        if is_mode {
            crate::parts::draw_tick(batch, rpal, d, cx, cy, picked);
        } else {
            let sw = Rect::new(p.x + p.w - pad - gp::SWITCH_W_DP * d, cy - gp::SWITCH_H_DP * d * 0.5, gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
            crate::parts::draw_switch(batch, rpal, d, sw, on == Some(true));
        }
        batch.clip_y(from, list_top, list_foot);
    }
}

/// Interactive manga panel crop overlay: dark scrim outside the crop box, rule-of-thirds guides,
/// cyan corner handles, top hint pill, and bottom Cancel / Reset / Save action bar.
fn draw_reader_crop_overlay(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(crop) = st.reader_crop.as_ref() else { return };
    let (w, h, d) = (st.width, st.height, st.density);
    let pal = crate::palette::reader_content_palette(st);
    let b = crop.box_rect;
    let scrim = Rgba::hex(0x000000).with_alpha(0.62);

    // 4 scrim bands around the bright unmasked crop region
    if b.y > 0.0 {
        batch.rect(Rect::new(0.0, 0.0, w, b.y), scrim, 0.0);
    }
    let bot_y = b.y + b.h;
    if bot_y < h {
        batch.rect(Rect::new(0.0, bot_y, w, h - bot_y), scrim, 0.0);
    }
    if b.x > 0.0 {
        batch.rect(Rect::new(0.0, b.y, b.x, b.h), scrim, 0.0);
    }
    let right_x = b.x + b.w;
    if right_x < w {
        batch.rect(Rect::new(right_x, b.y, w - right_x, b.h), scrim, 0.0);
    }

    // Rule-of-thirds guides + crisp border
    let guide = Rgba::hex(0xFFFFFF).with_alpha(0.28);
    let lw = (1.0 * d).max(1.0);
    for k in [1.0 / 3.0, 2.0 / 3.0] {
        batch.rect(Rect::new(b.x + b.w * k, b.y, lw, b.h), guide, 0.0);
        batch.rect(Rect::new(b.x, b.y + b.h * k, b.w, lw), guide, 0.0);
    }
    batch.outline(b, Rgba::hex(0xFFFFFF).with_alpha(0.9), 0.0, (1.5 * d).max(1.0));

    // Thick cyan L-shaped corner handles
    let accent = Rgba::hex(pal.accent);
    let arm = (18.0 * d).min(b.w * 0.35).min(b.h * 0.35).max(8.0 * d);
    let thick = (3.5 * d).max(2.5);
    // Top-left
    batch.rect(Rect::new(b.x - thick * 0.5, b.y - thick * 0.5, arm, thick), accent, 0.0);
    batch.rect(Rect::new(b.x - thick * 0.5, b.y - thick * 0.5, thick, arm), accent, 0.0);
    // Top-right
    batch.rect(Rect::new(b.x + b.w - arm + thick * 0.5, b.y - thick * 0.5, arm, thick), accent, 0.0);
    batch.rect(Rect::new(b.x + b.w - thick * 0.5, b.y - thick * 0.5, thick, arm), accent, 0.0);
    // Bottom-left
    batch.rect(Rect::new(b.x - thick * 0.5, b.y + b.h - thick * 0.5, arm, thick), accent, 0.0);
    batch.rect(Rect::new(b.x - thick * 0.5, b.y + b.h - arm + thick * 0.5, thick, arm), accent, 0.0);
    // Bottom-right
    batch.rect(Rect::new(b.x + b.w - arm + thick * 0.5, b.y + b.h - thick * 0.5, arm, thick), accent, 0.0);
    batch.rect(Rect::new(b.x + b.w - thick * 0.5, b.y + b.h - arm + thick * 0.5, thick, arm), accent, 0.0);

    // Top subtle hint pill
    let hint = st.tr("Drag corners or draw over a panel");
    let hem = 12.5 * d;
    let hw = r.measure(hint, hem, w - 32.0 * d, Weight::Medium);
    let pill_w = (hw + 24.0 * d).min(w - 24.0 * d);
    let pill_h = 30.0 * d;
    let pill_x = (w - pill_w) * 0.5;
    let pill_y = st.top_ins + 12.0 * d;
    let pill_rad = if pal.round { pill_h * 0.5 } else { 0.0 };
    batch.rect(Rect::new(pill_x, pill_y, pill_w, pill_h), Rgba::hex(0x000000).with_alpha(0.72), pill_rad);
    r.text(
        gl,
        batch,
        hint,
        pill_x + (pill_w - hw) * 0.5,
        label_baseline(pill_y, pill_h, hem),
        hem,
        pill_w - 16.0 * d,
        Rgba::hex(0xF5F5F5),
        Weight::Medium,
    );

    // Bottom floating action bar
    let bar = st.reader_crop_bar();
    let bar_rad = if pal.round { 22.0 * d } else { 0.0 };
    batch.rect(bar.bar, Rgba::hex(0x14161A).with_alpha(0.92), bar_rad);
    batch.outline(bar.bar, Rgba::hex(0xFFFFFF).with_alpha(0.16), bar_rad, d);
    draw_button(gl, r, batch, pal, d, bar.cancel, st.tr("Cancel"), ButtonKind::Quiet, false);
    draw_button(gl, r, batch, pal, d, bar.reset, st.tr("Reset"), ButtonKind::Quiet, false);
    draw_button(gl, r, batch, pal, d, bar.save, st.tr("Save"), ButtonKind::Primary, false);
}
