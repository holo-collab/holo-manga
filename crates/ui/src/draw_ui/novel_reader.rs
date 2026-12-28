//! Native GPU Light Novel Reader renderer: opaque themed canvas, multi-style text (lazy Serif,
//! Italic, Bold-Italic, Monospace via `novel_fonts`), blockquotes, dividers, inline illustrations
//! (`PagePass`), bordered LitRPG tables, selection highlight + Copy/Paragraph/Lookup pill, subtle
//! progress footer, HUD bars, `Aa` Typography & Theme sheet, and in-reader chapter picker.
//!
//! Three-pass z-order with zero extra render targets:
//!   1. `r.draw(...)`: opaque theme background + text, quotes, dividers, tables, placeholders.
//!   2. `page_pass.draw(...)`: visible inline illustrations strictly on top of background and
//!      strictly underneath HUD / selection / sheets.
//!   3. `r.draw_layer(..., false)`: loading/error overlay, selection pill, HUD bars, sheets, toast.

use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::{
    AppState, LaidBlockKind, LaidLine, LaidSpan, NovelSheetControl, NovelTextMetrics, NovelTheme,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::novel_fonts::{self, NovelFace};
use manga_platform::page_pass::PagePass;
use manga_platform::render::Renderer;

use crate::glass::{self, LineIcon};
use crate::palette::palette;

use super::widgets::{draw_centered_text, draw_spinner, rect_center, wrap_lines};
use super::{draw_browser_check, draw_toast};

struct GpuNovelMetrics<'a>(&'a mut Renderer);

impl NovelTextMetrics for GpuNovelMetrics<'_> {
    fn measure(
        &mut self,
        text: &str,
        em_px: f32,
        bold: bool,
        italic: bool,
        code: bool,
        serif: bool,
    ) -> f32 {
        novel_fonts::measure_text(self.0, text, em_px, NovelFace::pick(serif, bold, italic, code))
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_line_spans(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    line: &LaidLine,
    x_off: f32,
    y_off: f32,
    d: f32,
    serif: bool,
    ink: Rgba,
    surface: Rgba,
    sel_color: Rgba,
    sel_range: Option<(usize, usize)>,
) {
    let base_y = line.baseline - y_off;
    for span in &line.spans {
        draw_span(
            gl, r, batch, span, line.y - y_off, line.h, line.em_px, base_y, x_off, d, serif, ink,
            surface, sel_color, sel_range,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_span(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    span: &LaidSpan,
    line_y: f32,
    line_h: f32,
    em_px: f32,
    base_y: f32,
    x_off: f32,
    d: f32,
    serif: bool,
    ink: Rgba,
    surface: Rgba,
    sel_color: Rgba,
    sel_range: Option<(usize, usize)>,
) {
    let sx = span.x + x_off;
    if let Some((sel_s, sel_e)) = sel_range {
        let ov_s = sel_s.max(span.char_start);
        let ov_e = sel_e.min(span.char_end);
        if ov_e > ov_s && span.char_end > span.char_start {
            let total_ch = (span.char_end - span.char_start) as f32;
            let f0 = (ov_s - span.char_start) as f32 / total_ch;
            let f1 = (ov_e - span.char_start) as f32 / total_ch;
            let hx = sx + span.w * f0;
            let hw = (span.w * (f1 - f0)).max(2.0 * d);
            batch.rect(Rect::new(hx, line_y, hw, line_h), sel_color, 2.0 * d);
        }
    }
    if span.code {
        batch.rect(
            Rect::new(sx - 2.0 * d, line_y + 1.0 * d, span.w + 4.0 * d, (line_h - 2.0 * d).max(em_px)),
            surface,
            4.0 * d,
        );
    }
    let face = NovelFace::pick(serif, span.bold, span.italic, span.code);
    novel_fonts::draw_text(gl, r, batch, &span.text, sx, base_y, em_px, ink, face);
    let lw = (1.0 * d).max(1.0);
    if span.underline {
        batch.rect(Rect::new(sx, base_y + 2.0 * d, span.w, lw), ink.with_alpha(0.85), 0.0);
    }
    if span.strike {
        batch.rect(Rect::new(sx, base_y - em_px * 0.30, span.w, lw), ink.with_alpha(0.75), 0.0);
    }
}

pub(super) fn draw_novel_reader_screen(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
    screen: (i32, i32),
    screen_u: (u32, u32),
) {
    // Recompute reflow layout only when NovelLayoutKey changes (zero-alloc on scroll frames).
    st.ensure_novel_layout(&mut GpuNovelMetrics(r));

    let theme = st.novel_theme();
    let pal = theme.palette();
    let ui_pal = palette(st);
    let serif = st.novel_font_serif();
    let paged = st.novel_paged();
    let d = st.density;
    let (w, h) = (st.width, st.height);

    let bg = Rgba::hex(pal.bg);
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let accent = Rgba::hex(pal.accent);
    let surface = Rgba::hex(pal.surface);
    let border = Rgba::hex(pal.border);
    let quote_bar = Rgba::hex(pal.quote_bar);
    let sel_color = Rgba::hex(pal.sel).with_alpha(0.32);

    // ---- Pass 1: Opaque background + laid text, quotes, dividers, tables, placeholders ----
    batch.rect(Rect::new(0.0, 0.0, w, h), bg, 0.0);

    let mut images_to_draw: Vec<(String, Rect)> = Vec::new();
    let (mut hud_visible, mut sheet_open, mut chapters_open, mut loading) = (false, false, false, false);
    let mut error_msg: Option<String> = None;
    let mut ch_title = String::new();
    let mut prog_label = String::new();
    let mut prog_frac = 0.0f32;
    let mut cur_ch_idx = 0usize;
    let mut has_prev_ch = false;
    let mut has_next_ch = false;
    let mut sel_expanded = false;
    let mut showing_tl = false;
    let mut chapters_scroll = 0.0f32;
    let mut chapter_names: Vec<(String, bool)> = Vec::new();

    if let Some(nr) = st.novel_reader.as_ref() {
        hud_visible = nr.hud_visible;
        sheet_open = nr.sheet_open;
        chapters_open = nr.chapters_open;
        loading = nr.loading;
        error_msg = nr.error.clone();
        cur_ch_idx = nr.chapter_idx;
        has_prev_ch = nr.has_prev_chapter();
        has_next_ch = nr.has_next_chapter();
        chapters_scroll = nr.chapters_scroll;
        ch_title = nr
            .chapter()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| nr.manga.title.clone());
        prog_label = nr.progress_label(paged);
        prog_frac = (nr.permille(paged) as f32 / 1000.0).clamp(0.0, 1.0);
        sel_expanded = nr.selection.as_ref().is_some_and(|s| s.expanded_para);
        showing_tl = nr.showing_translated;

        if chapters_open {
            chapter_names = nr.chapters.iter().map(|c| (c.name.clone(), c.read)).collect();
        }

        if nr.doc.is_some() {
            let active_page = paged.then(|| nr.layout.pages.get(nr.current_page).copied()).flatten();
            let y_off = active_page
                .map(|p| p.y_top - nr.layout.top_pad)
                .unwrap_or(nr.scroll_y);
            let x_off = if paged { nr.page_drag_x } else { 0.0 };
            let clip_top = active_page.map(|p| p.y_top - 0.5).unwrap_or(nr.scroll_y - 48.0 * d);
            let clip_bot = active_page.map(|p| p.y_bottom + 0.5).unwrap_or(nr.scroll_y + h + 48.0 * d);
            let sel_blk = nr.selection.as_ref().map(|s| (s.block_idx, s.start_char, s.end_char));

            for blk in &nr.layout.blocks {
                if blk.y + blk.h < clip_top || blk.y > clip_bot {
                    continue;
                }
                let sel_range = sel_blk
                    .filter(|&(bi, _, _)| bi == blk.block_idx)
                    .map(|(_, s, e)| (s, e));

                match &blk.kind {
                    LaidBlockKind::Text {
                        is_quote,
                        lines,
                        ..
                    } => {
                        let mut q_min_y = f32::MAX;
                        let mut q_max_y = f32::MIN;
                        for line in lines {
                            if line.y + line.h < clip_top || line.y > clip_bot {
                                continue;
                            }
                            if *is_quote {
                                q_min_y = q_min_y.min(line.y - y_off + 2.0 * d);
                                q_max_y = q_max_y.max(line.y + line.h - y_off - 2.0 * d);
                            }
                            let line_ink = if *is_quote { ink.with_alpha(0.86) } else { ink };
                            draw_line_spans(
                                gl, r, batch, line, x_off, y_off, d, serif, line_ink, surface,
                                sel_color, sel_range,
                            );
                        }
                        if *is_quote && q_max_y > q_min_y {
                            batch.rect(
                                Rect::new(blk.x + x_off, q_min_y, (3.0 * d).max(2.0), q_max_y - q_min_y),
                                quote_bar,
                                1.5 * d,
                            );
                        }
                    }
                    LaidBlockKind::Divider => {
                        let cy = blk.y - y_off + blk.h * 0.5;
                        let cx = blk.x + x_off + blk.w * 0.5;
                        let line_w = (96.0 * d).min(blk.w * 0.5);
                        let lw = (1.0 * d).max(1.0);
                        batch.rect(Rect::new(cx - line_w * 0.5, cy, line_w, lw), border, 0.0);
                        for ox in [-14.0 * d, 0.0, 14.0 * d] {
                            batch.rect(Rect::new(cx + ox - 2.0 * d, cy - 2.0 * d, 4.0 * d, 4.0 * d), sub.with_alpha(0.6), 2.0 * d);
                        }
                    }
                    LaidBlockKind::Image {
                        alt,
                        page_key,
                        draw_w,
                        draw_h,
                        ..
                    } => {
                        let rect = Rect::new(blk.x + x_off, blk.y - y_off, *draw_w, *draw_h);
                        if page_pass.size(page_key).is_some() {
                            images_to_draw.push((page_key.clone(), rect));
                        } else {
                            let failed = nr.image_errors.contains(page_key);
                            batch.rect(rect, surface, 8.0 * d);
                            batch.outline(rect, border, 8.0 * d, (1.0 * d).max(1.0));
                            let msg = if failed {
                                st.tr("Image unavailable")
                            } else if !alt.is_empty() {
                                alt.as_str()
                            } else {
                                st.tr("Loading illustration...")
                            };
                            let (_, cy) = rect_center(rect);
                            draw_centered_text(
                                gl, r, batch, msg, rect.x + 12.0 * d,
                                (rect.w - 24.0 * d).max(40.0 * d), cy + 4.0 * d,
                                12.5 * d, (rect.w - 24.0 * d).max(40.0 * d), sub, Weight::Regular,
                            );
                        }
                    }
                    LaidBlockKind::Table { rows, .. } => {
                        let lw = (1.0 * d).max(1.0);
                        let mut first_vis = f32::MAX;
                        let mut last_vis = f32::MIN;
                        for row in rows {
                            if row.y + row.h < clip_top || row.y > clip_bot {
                                continue;
                            }
                            let ry = row.y - y_off;
                            first_vis = first_vis.min(ry);
                            last_vis = last_vis.max(ry + row.h);
                            if row.is_header {
                                batch.rect(Rect::new(blk.x + x_off, ry, blk.w, row.h), surface, 0.0);
                            }
                            batch.rect(Rect::new(blk.x + x_off, ry + row.h - lw, blk.w, lw), border, 0.0);
                            for (ci, cell) in row.cells.iter().enumerate() {
                                if ci > 0 {
                                    batch.rect(Rect::new(cell.x + x_off, ry, lw, row.h), border, 0.0);
                                }
                                for line in &cell.lines {
                                    draw_line_spans(
                                        gl, r, batch, line, x_off, y_off, d, serif, ink, surface,
                                        sel_color, None,
                                    );
                                }
                            }
                        }
                        if last_vis > first_vis {
                            batch.outline(
                                Rect::new(blk.x + x_off, first_vis, blk.w, last_vis - first_vis),
                                border,
                                4.0 * d,
                                lw,
                            );
                        }
                    }
                }
            }
        }
    }

    // Scroll-mode end-of-chapter Next button + live pull-to-continue progress feedback
    if let Some(footer_rect) = st.novel_footer_next_rect() {
        let strip_top = if !hud_visible && !loading && error_msg.is_none() {
            h - (st.bot_ins + 30.0 * d)
        } else {
            h
        };
        if footer_rect.y < strip_top && footer_rect.y + footer_rect.h > 0.0 {
            let pull_frac = st
                .novel_reader
                .as_ref()
                .map(|nr| (nr.pull_next / st.novel_pull_next_threshold().max(1.0)).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            let rad = footer_rect.h * 0.5;
            if pull_frac > 0.02 {
                batch.rect(footer_rect, accent.with_alpha(0.28), rad);
                let fill_w = (footer_rect.w * pull_frac).max(footer_rect.h).min(footer_rect.w);
                batch.rect(Rect::new(footer_rect.x, footer_rect.y, fill_w, footer_rect.h), accent, rad);
            } else {
                batch.rect(footer_rect, accent, rad);
            }
            let lbl = if pull_frac >= 0.75 {
                st.tr("Release for next chapter")
            } else if pull_frac > 0.02 {
                st.tr("Keep scrolling for next chapter")
            } else {
                st.tr("Next chapter")
            };
            let (_, cy) = rect_center(footer_rect);
            draw_centered_text(
                gl, r, batch, lbl, footer_rect.x, footer_rect.w, cy + 5.0 * d, 14.0 * d,
                footer_rect.w - 20.0 * d, Rgba::hex(0xFFFFFF), Weight::Bold,
            );
            // Subtle hint below the pill when idle at the bottom of a chapter.
            let hint_y = footer_rect.y + footer_rect.h + 18.0 * d;
            if pull_frac <= 0.02 && hint_y + 4.0 * d < strip_top {
                draw_centered_text(
                    gl, r, batch, st.tr("Scroll down to continue"), footer_rect.x - 24.0 * d,
                    footer_rect.w + 48.0 * d, hint_y, 11.5 * d, w - 32.0 * d,
                    sub.with_alpha(0.65), Weight::Regular,
                );
            }
        }
    }

    // Fast single-pass path: when no inline illustrations are visible (99% of Light Novel chapters),
    // keep text + footer/HUD overlays in ONE GPU render pass (50% less mobile tile bandwidth).
    // Only split into 3 passes when inline illustrations must interleave between background & HUD.
    let split_for_images = !images_to_draw.is_empty();
    if split_for_images {
        r.draw(gl, batch, screen);

        // ---- Pass 2: Inline illustrations (strictly above background, strictly below HUD/sheets) ----
        for (key, rect) in &images_to_draw {
            page_pass.draw(gl, screen_u, key, *rect, 1.0);
        }

        // ---- Pass 3: Overlays (footer strip, spinner, error, selection pill, HUD, Aa sheet, chapter picker, toast) ----
        batch.clear();
    }

    // Subtle always-visible top status-bar mask & bottom footer strip backed by opaque bg so
    // scrolled text and inline illustrations never collide with the status bar clock/notch
    // (whether the HUD is hidden or visible) or the bottom chapter caption.
    if !loading && error_msg.is_none() && st.top_ins > 0.0 {
        batch.rect(Rect::new(0.0, 0.0, w, st.top_ins), bg, 0.0);
    }
    if !hud_visible && !loading && error_msg.is_none() {
        let strip_h = st.bot_ins + 30.0 * d;
        let strip_top = h - strip_h;
        batch.rect(Rect::new(0.0, strip_top, w, strip_h), bg, 0.0);
        let foot_y = h - st.bot_ins - 11.0 * d;
        let pad_x = 18.0 * d;
        let em = 11.0 * d;
        let right_w = r.measure(&prog_label, em, w * 0.35, Weight::Medium);
        let left_max = (w - 2.0 * pad_x - right_w - 12.0 * d).max(40.0 * d);
        r.text(gl, batch, &ch_title, pad_x, foot_y, em, left_max, sub.with_alpha(0.75), Weight::Regular);
        r.text(gl, batch, &prog_label, w - pad_x - right_w, foot_y, em, right_w + 2.0, sub.with_alpha(0.85), Weight::Medium);
    }

    if loading {
        let mut anim = st.spinner_drawn;
        draw_spinner(batch, ui_pal, &mut anim, st.spin_phase(), w * 0.5, h * 0.5 - 12.0 * d, 32.0 * d);
        st.spinner_drawn = anim;
        draw_centered_text(
            gl, r, batch, st.tr("Loading chapter..."), 0.0, w, h * 0.5 + 24.0 * d, 13.5 * d,
            w - 48.0 * d, sub, Weight::Regular,
        );
    } else if let Some(err) = error_msg.as_deref() {
        let retry = st.novel_error_retry_rect();
        let em = 14.0 * d;
        let line_h = 20.0 * d;
        let max_w = (w - 56.0 * d).max(120.0 * d);
        let lines = wrap_lines(r, err, em, max_w, 4, Weight::Regular);
        let bottom_y = retry.y - 18.0 * d;
        let first_y = bottom_y - (lines.len().saturating_sub(1)) as f32 * line_h;
        for (i, line) in lines.iter().enumerate() {
            draw_centered_text(
                gl, r, batch, line, 28.0 * d, max_w, first_y + i as f32 * line_h, em,
                max_w, ink.with_alpha(0.88), Weight::Regular,
            );
        }
        batch.rect(retry, accent, 21.0 * d);
        draw_centered_text(
            gl, r, batch, st.tr("Retry"), retry.x, retry.w,
            label_baseline(retry.y, retry.h, 14.0 * d), 14.0 * d, retry.w,
            Rgba::hex(0xFFFFFF), Weight::Bold,
        );
        if let Some(open_btn) = st.novel_error_open_browser_rect() {
            batch.rect(open_btn, surface, 21.0 * d);
            batch.outline(open_btn, border, 21.0 * d, (1.0 * d).max(1.0));
            draw_centered_text(
                gl, r, batch, st.tr("Open in browser"), open_btn.x, open_btn.w,
                label_baseline(open_btn.y, open_btn.h, 14.0 * d), 14.0 * d,
                open_btn.w - 20.0 * d, ink, Weight::Medium,
            );
        }
    }

    if let Some(sp) = st.novel_selection_pill() {
        let pill_bg = if pal.is_dark { Rgba::hex(0x252A34) } else { Rgba::hex(0x1F242D) };
        let pill_fg = Rgba::hex(0xF2F5F8);
        let rad = sp.pill.h * 0.5;
        batch.rect(sp.pill, pill_bg, rad);
        batch.outline(sp.pill, Rgba::hex(0xFFFFFF).with_alpha(0.14), rad, (1.0 * d).max(1.0));
        let sep_col = Rgba::hex(0xFFFFFF).with_alpha(0.16);
        let lw = (1.0 * d).max(1.0);
        batch.rect(Rect::new(sp.expand.x, sp.pill.y + 9.0 * d, lw, sp.pill.h - 18.0 * d), sep_col, 0.0);
        batch.rect(Rect::new(sp.lookup.x, sp.pill.y + 9.0 * d, lw, sp.pill.h - 18.0 * d), sep_col, 0.0);
        let em = 12.5 * d;
        let by = label_baseline(sp.pill.y, sp.pill.h, em);
        draw_centered_text(gl, r, batch, st.tr("Copy"), sp.copy.x, sp.copy.w, by, em, sp.copy.w - 6.0 * d, pill_fg, Weight::Medium);
        let exp_lbl = if sel_expanded { st.tr("Selected") } else { st.tr("Paragraph") };
        draw_centered_text(gl, r, batch, exp_lbl, sp.expand.x, sp.expand.w, by, em, sp.expand.w - 6.0 * d, pill_fg, Weight::Medium);
        draw_centered_text(gl, r, batch, st.tr("Lookup"), sp.lookup.x, sp.lookup.w, by, em, sp.lookup.w - 6.0 * d, accent, Weight::Medium);
    }

    if hud_visible {
        let bar_bg = if pal.is_dark {
            Rgba::hex(0x1C2027).with_alpha(0.95)
        } else {
            Rgba::hex(0xFFFFFF).with_alpha(0.95)
        };
        let bar_border = if pal.is_dark {
            Rgba::hex(0xFFFFFF).with_alpha(0.12)
        } else {
            Rgba::hex(0x000000).with_alpha(0.10)
        };
        let lw = (1.0 * d).max(1.0);

        // Top HUD bar
        let top = st.novel_hud_top();
        batch.rect(top.bar, bar_bg, 22.0 * d);
        batch.outline(top.bar, bar_border, 22.0 * d, lw);
        let (bx, by) = rect_center(top.back);
        glass::draw_back_chevron(batch, bx, by, d, ink);
        r.text(
            gl, batch, &ch_title, top.title_x,
            label_baseline(top.bar.y, top.bar.h, 15.0 * d),
            15.0 * d, top.title_w, ink, Weight::Medium,
        );
        if let Some(tl) = top.tl_btn {
            let (lbl, bg_c, fg_c) = if showing_tl {
                (st.tr("Translated"), accent.with_alpha(0.22), accent)
            } else {
                (st.tr("Original"), surface, sub)
            };
            batch.rect(tl, bg_c, tl.h * 0.5);
            draw_centered_text(gl, r, batch, lbl, tl.x, tl.w, label_baseline(tl.y, tl.h, 11.5 * d), 11.5 * d, tl.w - 6.0 * d, fg_c, Weight::Medium);
        }
        // Chapter list 3-line icon
        let (lx, ly) = rect_center(top.chapters);
        for oy in [-5.0 * d, 0.0, 5.0 * d] {
            batch.rect(Rect::new(lx - 8.5 * d, ly + oy - d * 0.8, 17.0 * d, (1.8 * d).max(1.5)), ink, d);
        }

        // Bottom HUD bar
        let bot = st.novel_hud_bot();
        batch.rect(bot.bar, bar_bg, 24.0 * d);
        batch.outline(bot.bar, bar_border, 24.0 * d, lw);
        let (px, py) = rect_center(bot.prev_ch);
        glass::draw_line_icon(batch, LineIcon::SkipPrev, px, py, 20.0 * d, if has_prev_ch { ink } else { sub.with_alpha(0.35) });
        let (nx, ny) = rect_center(bot.next_ch);
        glass::draw_line_icon(batch, LineIcon::SkipNext, nx, ny, 20.0 * d, if has_next_ch { ink } else { sub.with_alpha(0.35) });

        // Progress scrubber track + label
        let track_cy = bot.track.y + bot.track.h * 0.5 + 4.0 * d;
        let track_h = 4.0 * d;
        batch.rect(Rect::new(bot.track.x, track_cy - track_h * 0.5, bot.track.w, track_h), border, 2.0 * d);
        let fill_w = (bot.track.w * prog_frac).clamp(0.0, bot.track.w);
        if fill_w > 0.5 {
            batch.rect(Rect::new(bot.track.x, track_cy - track_h * 0.5, fill_w, track_h), accent, 2.0 * d);
        }
        batch.rect(Rect::new(bot.track.x + fill_w - 6.0 * d, track_cy - 6.0 * d, 12.0 * d, 12.0 * d), accent, 6.0 * d);
        draw_centered_text(
            gl, r, batch, &prog_label, bot.track.x, bot.track.w, bot.bar.y + 20.0 * d,
            11.0 * d, bot.track.w, sub, Weight::Medium,
        );

        // `Aa` button
        let (ax, ay) = rect_center(bot.aa_btn);
        let aa_bg = if sheet_open { accent.with_alpha(0.22) } else { surface };
        batch.rect(Rect::new(ax - 17.0 * d, ay - 15.0 * d, 34.0 * d, 30.0 * d), aa_bg, 10.0 * d);
        draw_centered_text(gl, r, batch, "Aa", bot.aa_btn.x, bot.aa_btn.w, ay + 5.0 * d, 14.5 * d, bot.aa_btn.w, if sheet_open { accent } else { ink }, Weight::Bold);
    }

    if sheet_open {
        draw_novel_typography_sheet(gl, r, batch, st, theme, &pal, ui_pal);
    } else if chapters_open {
        draw_novel_chapters_sheet(gl, r, batch, st, &pal, &chapter_names, cur_ch_idx, chapters_scroll);
    }

    draw_browser_check(gl, r, batch, st);
    draw_toast(gl, r, batch, st);
    if split_for_images {
        r.draw_layer(gl, batch, screen, false);
    } else {
        r.draw(gl, batch, screen);
    }
}

fn draw_novel_typography_sheet(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    active_theme: NovelTheme,
    pal: &manga_core::ui::NovelPalette,
    ui_pal: &crate::palette::Palette,
) {
    let d = st.density;
    let (w, h) = (st.width, st.height);
    let p = st.novel_sheet_rect();
    batch.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x000000).with_alpha(0.45), 0.0);

    let sheet_bg = if pal.is_dark { Rgba::hex(0x1B1F27) } else { Rgba::hex(0xFAF8F5) };
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let accent = Rgba::hex(pal.accent);
    let surface = Rgba::hex(pal.surface);
    let border = Rgba::hex(pal.border);
    let lw = (1.0 * d).max(1.0);

    batch.rect(p, sheet_bg, 22.0 * d);
    batch.outline(p, border, 22.0 * d, lw);
    let pad = 18.0 * d;
    r.text(gl, batch, st.tr("Typography & theme"), p.x + pad, p.y + 27.0 * d, 13.5 * d, p.w - 2.0 * pad, sub, Weight::Bold);

    let paged = st.novel_paged();
    let serif = st.novel_font_serif();
    let controls = st.novel_sheet_controls();

    for (rect, ctrl) in &controls {
        match *ctrl {
            NovelSheetControl::ModeScroll | NovelSheetControl::ModePaged => {
                let on = if matches!(ctrl, NovelSheetControl::ModePaged) { paged } else { !paged };
                batch.rect(*rect, if on { accent } else { surface }, 10.0 * d);
                let lbl = if matches!(ctrl, NovelSheetControl::ModePaged) { st.tr("Paged") } else { st.tr("Scroll") };
                draw_centered_text(
                    gl, r, batch, lbl, rect.x, rect.w, label_baseline(rect.y, rect.h, 13.5 * d),
                    13.5 * d, rect.w - 8.0 * d, if on { Rgba::hex(0xFFFFFF) } else { ink }, Weight::Medium,
                );
            }
            NovelSheetControl::Theme(t) => {
                let tp = t.palette();
                let on = t == active_theme;
                batch.rect(*rect, Rgba::hex(tp.bg), 10.0 * d);
                batch.outline(*rect, if on { accent } else { border }, 10.0 * d, if on { 2.2 * d } else { lw });
                draw_centered_text(
                    gl, r, batch, t.label(), rect.x, rect.w, label_baseline(rect.y, rect.h, 12.0 * d),
                    12.0 * d, rect.w - 4.0 * d, Rgba::hex(tp.text), if on { Weight::Bold } else { Weight::Medium },
                );
            }
            NovelSheetControl::FontSerif | NovelSheetControl::FontSans => {
                let on = if matches!(ctrl, NovelSheetControl::FontSerif) { serif } else { !serif };
                batch.rect(*rect, if on { accent } else { surface }, 10.0 * d);
                let lbl = if matches!(ctrl, NovelSheetControl::FontSerif) { st.tr("Serif") } else { st.tr("Sans") };
                draw_centered_text(
                    gl, r, batch, lbl, rect.x, rect.w, label_baseline(rect.y, rect.h, 13.5 * d),
                    13.5 * d, rect.w - 8.0 * d, if on { Rgba::hex(0xFFFFFF) } else { ink }, Weight::Medium,
                );
            }
            NovelSheetControl::FontSizeMinus
            | NovelSheetControl::FontSizePlus
            | NovelSheetControl::LineHeightMinus
            | NovelSheetControl::LineHeightPlus
            | NovelSheetControl::MarginMinus
            | NovelSheetControl::MarginPlus
            | NovelSheetControl::ParaSpacingMinus
            | NovelSheetControl::ParaSpacingPlus => {
                let is_plus = matches!(
                    ctrl,
                    NovelSheetControl::FontSizePlus
                        | NovelSheetControl::LineHeightPlus
                        | NovelSheetControl::MarginPlus
                        | NovelSheetControl::ParaSpacingPlus
                );
                batch.rect(*rect, surface, 9.0 * d);
                batch.outline(*rect, border, 9.0 * d, lw);
                draw_centered_text(
                    gl, r, batch, if is_plus { "+" } else { "−" }, rect.x, rect.w,
                    label_baseline(rect.y, rect.h, 16.0 * d), 16.0 * d, rect.w, ink, Weight::Bold,
                );
            }
            NovelSheetControl::KeepAwake => {
                let cy = rect.y + rect.h * 0.5;
                r.text(gl, batch, st.tr("Keep the screen on"), rect.x, cy + 5.0 * d, 14.0 * d, rect.w - 64.0 * d, ink, Weight::Regular);
                let sw = Rect::new(
                    rect.x + rect.w - manga_core::ui::glass_parts::SWITCH_W_DP * d,
                    cy - manga_core::ui::glass_parts::SWITCH_H_DP * d * 0.5,
                    manga_core::ui::glass_parts::SWITCH_W_DP * d,
                    manga_core::ui::glass_parts::SWITCH_H_DP * d,
                );
                crate::parts::draw_switch(batch, ui_pal, d, sw, st.settings.keep_screen_on);
            }
        }
    }

    // Labels & current numeric values for the 4 stepper rows
    let rows = [
        (NovelSheetControl::FontSizeMinus, NovelSheetControl::FontSizePlus, st.tr("Size"), format!("{:.0} pt", st.settings.novel_font_size_sp)),
        (NovelSheetControl::LineHeightMinus, NovelSheetControl::LineHeightPlus, st.tr("Line height"), format!("{:.1}×", st.settings.novel_line_height)),
        (NovelSheetControl::MarginMinus, NovelSheetControl::MarginPlus, st.tr("Margins"), format!("{:.0} dp", st.settings.novel_margin_dp)),
        (NovelSheetControl::ParaSpacingMinus, NovelSheetControl::ParaSpacingPlus, st.tr("Spacing"), format!("{:.1} em", st.settings.novel_para_spacing_em)),
    ];
    for (m_ctrl, p_ctrl, lbl, val) in rows {
        let mr = controls.iter().find(|(_, c)| *c == m_ctrl).map(|(r, _)| *r);
        let pr = controls.iter().find(|(_, c)| *c == p_ctrl).map(|(r, _)| *r);
        if let (Some(mr), Some(pr)) = (mr, pr) {
            let cy = mr.y + mr.h * 0.5 + 5.0 * d;
            r.text(gl, batch, lbl, p.x + pad, cy, 14.0 * d, (mr.x - (p.x + pad) - 8.0 * d).max(40.0 * d), ink, Weight::Regular);
            let vx = mr.x + mr.w;
            let vw = (pr.x - vx).max(20.0 * d);
            draw_centered_text(gl, r, batch, &val, vx, vw, cy, 13.5 * d, vw, sub, Weight::Medium);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_novel_chapters_sheet(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &manga_core::ui::NovelPalette,
    chapters: &[(String, bool)],
    cur_idx: usize,
    scroll_y: f32,
) {
    let d = st.density;
    let (w, h) = (st.width, st.height);
    let p = st.novel_chapters_sheet_rect();
    batch.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x000000).with_alpha(0.45), 0.0);

    let sheet_bg = if pal.is_dark { Rgba::hex(0x1B1F27) } else { Rgba::hex(0xFAF8F5) };
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let accent = Rgba::hex(pal.accent);
    let border = Rgba::hex(pal.border);
    let lw = (1.0 * d).max(1.0);
    batch.rect(p, sheet_bg, 22.0 * d);
    batch.outline(p, border, 22.0 * d, lw);

    let header_h = 44.0 * d;
    let pad = 18.0 * d;
    r.text(gl, batch, st.tr("Chapters"), p.x + pad, p.y + 28.0 * d, 14.0 * d, p.w - 2.0 * pad, sub, Weight::Bold);
    batch.rect(Rect::new(p.x + pad, p.y + header_h - lw, p.w - 2.0 * pad, lw), border, 0.0);

    let list_top = p.y + header_h;
    let list_bot = p.y + p.h - 8.0 * d;
    let row_h = st.novel_chapters_row_h();
    for (i, (name, is_read)) in chapters.iter().enumerate() {
        let ry = list_top + i as f32 * row_h - scroll_y;
        if ry + row_h < list_top || ry > list_bot {
            continue;
        }
        let from = batch.len();
        let active = i == cur_idx;
        if active {
            batch.rect(Rect::new(p.x + 8.0 * d, ry + 3.0 * d, p.w - 16.0 * d, row_h - 6.0 * d), accent.with_alpha(0.16), 10.0 * d);
        }
        let col = if active {
            accent
        } else if *is_read {
            sub
        } else {
            ink
        };
        r.text(
            gl, batch, name, p.x + pad, ry + row_h * 0.5 + 5.0 * d, 14.0 * d,
            p.w - 2.0 * pad, col, if active { Weight::Bold } else { Weight::Regular },
        );
        batch.clip_y(from, list_top, list_bot);
    }
}
