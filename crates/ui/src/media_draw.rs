//! Modern's reader and video player bars: dark glass capsules over the page or the picture
//! (the Reader and Player boards). Every place comes from `manga_core::ui` (the same
//! rectangles the taps use); the colours are the reader palette, which stays dark in every look
//! and theme. Classic draws its own square strips in `draw_ui.rs`.

use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;
use std::borrow::Cow;

use crate::glass::{self, Fill, LineIcon};
use crate::palette::{Palette, Role, READER, READER_INK, READER_INK_SOFT, READER_MAIN, READER_SLIDER, READER_TRACK_ALPHA};

/// How the bars are filled: over the blurred page (`frost`, the reader: its caller captured the
/// strips), or the glass colour over the picture (the player: the video is not ours to blur), or
/// the same colour solid when glass is off.
fn bar_fill(st: &AppState, frost: bool) -> Fill {
    if st.classic_flat() {
        return Fill::Solid;
    }
    match (st.settings.frosted_glass, frost) {
        (false, _) => Fill::Solid,
        (true, true) => Fill::Frost,
        (true, false) => Fill::Over,
    }
}

/// The palette of the bars and their panels: the reader's dark one in Modern, Classic's own flat
/// one (opaque dark, its blue, square) in Classic. The places are the same.
pub(crate) fn media_pal(st: &AppState) -> &'static Palette {
    if st.classic_flat() { &crate::palette::CLASSIC_DESK } else { &READER }
}

/// The two inks of a bar: the name and glyphs, the grey line and numbers.
pub(crate) fn media_inks(st: &AppState) -> (Rgba, Rgba) {
    if st.classic_flat() {
        let p = &crate::palette::CLASSIC_DESK;
        (Rgba::hex(p.text), Rgba::hex(p.glass_ink))
    } else {
        (Rgba::hex(READER_INK), Rgba::hex(READER_INK_SOFT))
    }
}

fn mid(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

/// A bar's icon in its 44 dp box: 20 dp drawn.
fn icon(batch: &mut Batch, ic: LineIcon, boxr: Rect, d: f32, col: Rgba) {
    let (cx, cy) = mid(boxr);
    glass::draw_line_icon(batch, ic, cx, cy, 20.0 * d, col);
}

/// A round tint behind a lit button (the translation showing, the settings list open).
fn lit(batch: &mut Batch, pal: &Palette, boxr: Rect, d: f32) {
    let inner = Rect::new(boxr.x + 4.0 * d, boxr.y + 4.0 * d, boxr.w - 8.0 * d, boxr.h - 8.0 * d);
    batch.rect(inner, glass::on_fill(pal), inner.h * 0.5);
}

/// The track of a slider and what is filled, and the handle. `fill_from_right` is for a slider
/// that runs right to left. The track is white at 34%, the fill the accent blue, the handle (the
/// kit's) a white capsule 37 by 24, wider than tall. Its middle stays inside the slider's own
/// width, so at the ends it does not run into the words beside the slider.
pub(crate) fn slider(batch: &mut Batch, d: f32, touch: Rect, frac: f32, fill_from_right: bool, grown: bool) {
    let cy = touch.y + touch.h * 0.5;
    let track = Rect::new(touch.x, cy - 2.0 * d, touch.w, 4.0 * d);
    batch.rect(track, Rgba::hex(0xFFFFFF).with_alpha(READER_TRACK_ALPHA), 2.0 * d);
    let edge = (KNOB_W_DP * 0.5 * d).min(touch.w * 0.5);
    let len = (touch.w * frac.clamp(0.0, 1.0)).max(0.0).clamp(edge, (touch.w - edge).max(edge));
    let len = if frac <= 0.0 { 0.0 } else { len };
    let (fx, knob) = if fill_from_right { (touch.x + touch.w - len, touch.x + touch.w - len) } else { (touch.x, touch.x + len) };
    let knob = knob.clamp(touch.x + edge, (touch.x + touch.w - edge).max(touch.x + edge));
    if len > 0.0 {
        batch.rect(Rect::new(fx, track.y, len, track.h), Rgba::hex(READER_SLIDER), 2.0 * d);
    }
    let lens = manga_core::motion::lens_on();
    // Frosted glass on: the knob is the white one at rest and turns to the same clear glass lens as
    // the switch's knob while it is held (it grows, the white goes, the glass comes), then settles
    // back. It sits on the bar's own glass, so it takes the whole blur. Without the glass it is
    // the same white capsule, growing a little while held.
    let lift = if lens { manga_core::motion::lift_with((touch.x, touch.y, touch.w, touch.h), None, grown) } else if grown { 1.0 } else { 0.0 };
    let (kw, kh) = if lens { (KNOB_LENS_W_DP, KNOB_LENS_H_DP) } else { (KNOB_W_DP + 4.0, KNOB_H_DP + 3.0) };
    let (w, h) = ((KNOB_W_DP + (kw - KNOB_W_DP) * lift) * d, (KNOB_H_DP + (kh - KNOB_H_DP) * lift) * d);
    let r = Rect::new(knob - w * 0.5, cy - h * 0.5, w, h);
    let white = 1.0 - if lens { manga_core::motion::sstep(0.1, 0.6, lift) } else { 0.0 };
    if white > 0.002 {
        batch.glow(Rect::new(r.x, r.y + 2.0 * d, r.w, r.h), Rgba::hex(0x000000).with_alpha(0.25 * white), r.h * 0.5, 4.0 * d);
        batch.rect(r, Rgba::hex(0xFFFFFF).with_alpha(white), r.h * 0.5);
    }
    if lens {
        let glass_a = manga_core::motion::sstep(0.0, 0.5, lift);
        glass::draw_lens_rect_blur(batch, &READER, d, r, Rgba::hex(0xFFFFFF).with_alpha(0.10), lift, 0.8, glass_a, 1.0);
    }
}

/// A slider in the look: Modern's white capsule (or lens) handle, or Classic's flat square one in
/// its blue on a dark track, with nothing under it and nothing that grows.
pub(crate) fn slider_for(batch: &mut Batch, st: &AppState, touch: Rect, frac: f32, fill_from_right: bool, grown: bool) {
    if !st.classic_flat() {
        return slider(batch, st.density, touch, frac, fill_from_right, grown);
    }
    let (d, pal) = (st.density, &crate::palette::CLASSIC_DESK);
    let cy = touch.y + touch.h * 0.5;
    let track = Rect::new(touch.x, cy - 3.0 * d, touch.w, 6.0 * d);
    batch.rect(track, Rgba::hex(0x303030), 0.0);
    let kw = 12.0 * d;
    let len = (touch.w * frac.clamp(0.0, 1.0)).clamp(0.0, touch.w);
    let (fx, knob) = if fill_from_right { (touch.x + touch.w - len, touch.x + touch.w - len) } else { (touch.x, touch.x + len) };
    if len > 0.0 {
        batch.rect(Rect::new(fx, track.y, len, track.h), Rgba::hex(pal.accent), 0.0);
    }
    let knob = knob.clamp(touch.x + kw * 0.5, (touch.x + touch.w - kw * 0.5).max(touch.x + kw * 0.5));
    batch.rect(Rect::new(knob - kw * 0.5, cy - 12.0 * d, kw, 24.0 * d), Rgba::hex(pal.accent), 0.0);
}

/// The handle at rest: Apple's slider knob, a white capsule 37 by 24.
const KNOB_W_DP: f32 = 37.0;
const KNOB_H_DP: f32 = 24.0;
/// The held knob's lens, in dp: a little bigger, still wider than tall.
const KNOB_LENS_W_DP: f32 = 46.0;
const KNOB_LENS_H_DP: f32 = 32.0;

/// Two lines of words in a bar: the name (15 medium) over a grey line (13).
#[allow(clippy::too_many_arguments)]
fn two_lines(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, inks: (Rgba, Rgba), d: f32, lines: manga_core::ui::BarNameLines, name: &str, sub: &str) {
    let (em1, em2) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    r.text(gl, batch, name, lines.name.x, label_baseline(lines.name.y, lines.name.h, em1), em1, lines.name.w, inks.0, pal.weight(Role::RowTitle));
    r.text(gl, batch, sub, lines.sub.x, label_baseline(lines.sub.y, lines.sub.h, em2), em2, lines.sub.w, inks.1, pal.weight(Role::RowDesc));
}

/// A 13 dp number or time in a bar, centred on the bar's middle line, left aligned at `x`.
fn bar_words(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, soft: Rgba, d: f32, bar: Rect, x: f32, room: f32, text: &str) {
    let em = 13.0 * d;
    r.text(gl, batch, text, x, label_baseline(bar.y, bar.h, em), em, room, soft, pal.weight(Role::Chip));
}

/// The reader's two bars while they are shown.
pub(crate) fn draw_reader_hud(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(reader) = st.reader.as_ref() else { return };
    let (d, pal, fill) = (st.density, media_pal(st), bar_fill(st, true));
    let inks = media_inks(st);
    let (ink, soft) = inks;
    let rtl = st.reader_bar_rtl();

    // Top: Back, the name over the chapter, Translate (when there is a translation), Settings.
    let tb = st.reader_top_bar();
    // Modern: Back is a round glass button of its own, the title and icons share one capsule.
    let tb = if st.modern() {
        glass::draw_capsule(batch, pal, d, st.reader_top_back(), fill, 0);
        let cap = st.reader_top_capsule();
        glass::draw_bar(batch, pal, d, cap, fill, 0);
        cap
    } else {
        glass::draw_bar(batch, pal, d, tb, fill, 0);
        tb
    };
    let translate = st.reader_translate_switch();
    let top = st.reader_top_buttons(translate.is_some());
    let (bx, by) = mid(top.back);
    glass::draw_back_chevron(batch, bx, by, d, soft);
    let chapter = reader.chapter().map(|c| c.name.as_str()).unwrap_or("");
    two_lines(gl, r, batch, pal, inks, d, st.media_name_lines(tb, top.title_x, top.title_w), &reader.manga.title, chapter);
    if let Some(t) = translate {
        let on = st.settings.show_translated;
        if on {
            lit(batch, pal, t, d);
        }
        icon(batch, LineIcon::Translate, t, d, if on { Rgba::hex(pal.accent) } else { soft });
    }
    if let Some(l) = top.list {
        if st.jump_open {
            lit(batch, pal, l, d);
        }
        icon(batch, LineIcon::Chapters, l, d, if st.jump_open { Rgba::hex(pal.accent) } else { soft });
    }
    if st.reader_sheet_open {
        lit(batch, pal, top.settings, d);
    }
    icon(batch, LineIcon::Sliders, top.settings, d, if st.reader_sheet_open { Rgba::hex(pal.accent) } else { soft });

    // Bottom: previous chapter, the slider, "3 / 22", next chapter. The glyphs stay put for
    // right-to-left; what they do swaps (see `reader_hud_at`). A button with no chapter behind
    // it is dim.
    let bb = st.reader_bottom_bar();
    glass::draw_bar(batch, pal, d, bb, fill, 0);
    let (left, right) = (st.reader_chapter_button(true), st.reader_chapter_button(false));
    let has = |delta: isize| reader.chapter_idx as isize + delta >= 0 && ((reader.chapter_idx as isize + delta) as usize) < reader.chapters.len();
    let (left_ok, right_ok) = if rtl { (has(-1), has(1)) } else { (has(1), has(-1)) };
    icon(batch, LineIcon::SkipPrev, left, d, if left_ok { soft } else { soft.with_alpha(0.4) });
    icon(batch, LineIcon::SkipNext, right, d, if right_ok { soft } else { soft.with_alpha(0.4) });

    let s = st.reader_bar();
    if reader.pages.is_empty() {
        // Chapter is still loading (or failed with 0 pages): draw a clean neutral track without
        // a bogus 100% blue fill or active handle on the wrong side.
        let cy = s.y + s.h * 0.5;
        if st.classic_flat() {
            batch.rect(Rect::new(s.x, cy - 3.0 * d, s.w, 6.0 * d), Rgba::hex(0x303030), 0.0);
        } else {
            batch.rect(Rect::new(s.x, cy - 2.0 * d, s.w, 4.0 * d), Rgba::hex(0xFFFFFF).with_alpha(READER_TRACK_ALPHA * 0.7), 2.0 * d);
        }
    } else {
        let total = reader.pages.len();
        let frac = if total > 1 { reader.current_page as f32 / (total - 1) as f32 } else { 0.0 };
        slider_for(batch, st, s, frac, rtl, st.scrubbing);
        bar_words(gl, r, batch, pal, soft, d, bb, st.reader_count_x(), right.x - st.reader_count_x(), &st.reader_texts.1);

        if st.scrubbing {
            // The page number over the handle while the finger is on the slider.
            let lbl = reader.current_page + 1;
            let mut buf = [0u8; 8];
            let text = small_num(&mut buf, lbl as i64);
            let em = pal.px(Role::Button, d);
            let lw = r.measure(text, em, st.width, pal.weight(Role::Button));
            let (bw, bh) = ((lw + 24.0 * d).max(44.0 * d), 36.0 * d);
            let knob_x = if rtl { s.x + s.w * (1.0 - frac) } else { s.x + s.w * frac };
            let min_x = st.left_ins + 4.0 * d;
            let max_x = (st.width - st.right_ins - bw - 4.0 * d).max(min_x);
            let bubble = Rect::new((knob_x - bw * 0.5).clamp(min_x, max_x), bb.y - 12.0 * d - bh, bw, bh);
            glass::draw_capsule(batch, pal, d, bubble, fill, 0);
            r.text(gl, batch, text, bubble.x + (bw - lw) * 0.5, label_baseline(bubble.y, bh, em), em, bw, ink, pal.weight(Role::Button));
        }
    }
}

/// The small page count that stays in the corner while the bars are hidden: a dark glass pill.
pub(crate) fn draw_reader_corner_count(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    // The settings list sits over the corner: the count would only show as a sliver under it.
    if st.reader_sheet_open {
        return;
    }
    let (d, pal) = (st.density, media_pal(st));
    let text = &st.reader_texts.1;
    if text.is_empty() {
        return;
    }
    let soft = media_inks(st).1;
    let em = 13.0 * d;
    let lw = r.measure(text, em, st.width, pal.weight(Role::Chip));
    let (bw, bh) = (lw + 20.0 * d, 28.0 * d);
    let bar = st.reader_bottom_bar();
    let pill = Rect::new(st.width - st.right_ins - bw - 16.0 * d, bar.y + bar.h - bh, bw, bh);
    batch.rect(pill, Rgba::hex(pal.glass).with_alpha(pal.glass_alpha), bh * 0.5);
    r.text(gl, batch, text, pill.x + 10.0 * d, label_baseline(pill.y, bh, em), em, bw, soft, pal.weight(Role::Chip));
}

/// A whole number as text without making a `String`.
fn small_num(buf: &mut [u8; 8], n: i64) -> &str {
    let mut n = n.max(0);
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 || i == 0 {
            break;
        }
    }
    std::str::from_utf8(&buf[i..]).unwrap_or("")
}

/// "1x", "1.5x" without making a `String` for the speeds the list offers.
pub(crate) fn speed_text(s: f32) -> Cow<'static, str> {
    match (s * 100.0).round() as i32 {
        50 => "0.5x".into(),
        75 => "0.75x".into(),
        100 => "1x".into(),
        125 => "1.25x".into(),
        150 => "1.5x".into(),
        200 => "2x".into(),
        _ => manga_core::ui::speed_label(s).into(),
    }
}

/// The player's controls while they are shown: top bar, the three round buttons, bottom bar.
/// `shown_ms` is the time on the slider (the finger's, while it is dragging).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_player_controls(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, title: &str, episode: &str, busy: bool, failed: bool, playing: bool, shown_ms: i64) {
    if let Some(oh) = st.player_one_hand_rects() {
        draw_player_one_hand_controls(gl, r, batch, st, oh, title, episode, busy, failed, playing, shown_ms);
        return;
    }
    let Some(p) = st.player.as_ref() else { return };
    let (d, pal, fill) = (st.density, media_pal(st), bar_fill(st, false));
    let inks = media_inks(st);
    let (ink, soft) = inks;

    // Top, as on the board: Back, the title over the episode, subtitles and settings. Quality,
    // speed, the episode list, the episode steps and the lock are rows of the settings list.
    let tb = st.player_top_bar();
    let tb = if st.modern() {
        glass::draw_capsule(batch, pal, d, st.player_top_back(), fill, 0);
        let cap = st.player_top_capsule();
        glass::draw_bar(batch, pal, d, cap, fill, 0);
        cap
    } else {
        glass::draw_bar(batch, pal, d, tb, fill, 0);
        tb
    };
    let back = st.player_back_rect();
    let (bx, by) = mid(back);
    glass::draw_back_chevron(batch, bx, by, d, soft);
    let (tx, room) = st.player_title_room();
    two_lines(gl, r, batch, pal, inks, d, st.media_name_lines(tb, tx, room), title, episode);
    if st.player_rotate_on_bar() {
        icon(batch, LineIcon::Rotate, st.player_rotate_rect(), d, soft);
    }
    if st.player_shows_list() {
        let l = st.player_list_rect();
        let episodes_open = st.jump_open && !st.versions_open() && !st.subtitles_open();
        if episodes_open {
            lit(batch, pal, l, d);
        }
        icon(batch, LineIcon::Chapters, l, d, if episodes_open { Rgba::hex(pal.accent) } else { soft });
    }
    if st.player_shows_subs_button() {
        let c = st.player_subs_rect();
        let on = p.sub_track.is_some() || p.file_sub.is_some();
        if on {
            lit(batch, pal, c, d);
        }
        icon(batch, LineIcon::List, c, d, if on { Rgba::hex(pal.accent) } else { soft });
    }
    let sets = st.player_settings_rect();
    let open = p.drawer_open && p.panel == manga_core::player::PlayerPanel::Menu;
    if open {
        lit(batch, pal, sets, d);
    }
    icon(batch, LineIcon::Sliders, sets, d, if open { Rgba::hex(pal.accent) } else { soft });

    if st.desktop {
        let fs = st.player_fullscreen_rect();
        icon(batch, if st.window_full { LineIcon::Shrink } else { LineIcon::Expand }, fs, d, soft);
    }

    // Middle: back some seconds, play or pause, forward. The seconds are written in the
    // two small buttons, under the glyph.
    // The "can't play" card takes the middle, so the buttons step aside for it.
    for dir in [-1, 1].into_iter().filter(|_| !failed && !st.player_skip_hidden()) {
        let b = st.player_skip_rect(dir);
        glass::draw_capsule(batch, pal, d, b, fill, 0);
        let (cx, cy) = mid(b);
        glass::draw_line_icon(batch, if dir < 0 { LineIcon::SkipPrev } else { LineIcon::SkipNext }, cx, cy - 6.0 * d, 22.0 * d, ink);
        let mut buf = [0u8; 8];
        let secs = small_num(&mut buf, st.settings.player_skip_s.max(1) as i64);
        let em = 11.0 * d;
        let w = r.measure(secs, em, b.w, Weight::Medium);
        r.text(gl, batch, secs, cx - w * 0.5, cy + 17.0 * d, em, b.w, soft, Weight::Medium);
    }
    if !busy && !failed {
        let b = st.player_play_rect();
        glass::draw_capsule(batch, pal, d, b, fill, 0);
        let (cx, cy) = mid(b);
        if playing {
            glass::draw_line_icon(batch, LineIcon::Pause, cx, cy, 30.0 * d, ink);
        } else {
            glass::draw_line_icon(batch, LineIcon::Play, cx + 1.5 * d, cy, 30.0 * d, ink);
        }
    }

    // Bottom: the time so far, the slider, the total, and "Skip intro" while an intro is known.
    // With the "can't play" card up there is nothing to time or seek: the bar is left out.
    if failed {
        return;
    }
    let bb = st.player_bottom_bar();
    glass::draw_bar(batch, pal, d, bb, fill, 0);
    let (ex, tx2) = st.player_time_xs();
    let tw = st.player_time_w();
    // A little room over the estimate, so the words are never cut.
    bar_words(gl, r, batch, pal, soft, d, bb, ex, tw + 12.0 * d, &p.clock_text.0);
    bar_words(gl, r, batch, pal, soft, d, bb, tx2, tw + 12.0 * d, &p.clock_text.1);
    let frac = if p.duration_ms > 0 { (shown_ms as f32 / p.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
    slider_for(batch, st, st.player_seekbar_rect(), frac, false, p.down.is_some() && p.moved || st.player_seek_held());
    if let Some(b) = st.player_skip_intro_rect() {
        batch.rect(b, Rgba::hex(if st.classic_flat() { pal.main } else { READER_MAIN }), b.h * 0.5);
        let em = pal.px(Role::Button, d);
        let w = r.measure(st.tr("Skip intro"), em, b.w, pal.weight(Role::Button));
        r.text(gl, batch, st.tr("Skip intro"), b.x + (b.w - w) * 0.5, label_baseline(b.y, b.h, em), em, b.w, Rgba::hex(if st.classic_flat() { pal.on_main } else { 0xFFFFFF }), pal.weight(Role::Button));
    }
}

/// Draws a crisp sun icon (`☀`) for the one-hand HUD-only brightness slider.
fn draw_sun_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    batch.circle(cx, cy, 3.1 * d, col);
    let r0 = 5.0 * d;
    let r1 = 7.2 * d;
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::FRAC_PI_4;
        let (c, s) = (a.cos(), a.sin());
        batch.stroke(cx + c * r0, cy + s * r0, cx + c * r1, cy + s * r1, 1.45 * d, col);
    }
}

/// Draws crisp opposed horizontal arrows (`⇄`) for the 1-tap Right/Left side-flip button.
fn draw_swap_arrows(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let w = 1.75 * d;
    let half = 6.2 * d;
    let dy = 3.1 * d;
    let head = 2.8 * d;
    // Top arrow pointing right.
    let yt = cy - dy;
    batch.stroke(cx - half, yt, cx + half, yt, w, col);
    batch.stroke(cx + half - head, yt - head, cx + half, yt, w, col);
    batch.stroke(cx + half - head, yt + head, cx + half, yt, w, col);
    // Bottom arrow pointing left.
    let yb = cy + dy;
    batch.stroke(cx + half, yb, cx - half, yb, w, col);
    batch.stroke(cx - half + head, yb - head, cx - half, yb, w, col);
    batch.stroke(cx - half + head, yb + head, cx - half, yb, w, col);
}

/// Draws a circular arc around `(cx, cy)` starting from 12 o'clock clockwise over `frac` (`0..=1`).
fn draw_arc_ring(batch: &mut Batch, cx: f32, cy: f32, radius: f32, stroke: f32, frac: f32, col: Rgba) {
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.002 {
        return;
    }
    let segs = ((frac * 32.0).ceil() as usize).max(2);
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::TAU * frac;
    for i in 0..segs {
        let a0 = start + sweep * (i as f32 / segs as f32);
        let a1 = start + sweep * ((i + 1) as f32 / segs as f32);
        batch.stroke(
            cx + radius * a0.cos(),
            cy + radius * a0.sin(),
            cx + radius * a1.cos(),
            cy + radius * a1.sin(),
            stroke,
            col,
        );
    }
}

/// Draws a crisp speaker icon (`🔊` / `🔇`) for the one-hand vertical Volume bar.
fn draw_speaker_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, level: f32, col: Rgba) {
    // Speaker body + flared cone.
    batch.rect(Rect::new(cx - 6.6 * d, cy - 2.4 * d, 3.0 * d, 4.8 * d), col, 0.6 * d);
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        let x = cx - 3.6 * d + t * 3.8 * d;
        let half = (2.4 + t * 3.1) * d;
        batch.stroke(x, cy - half, x, cy + half, 1.3 * d, col);
    }
    if level <= 0.005 {
        // Muted cross.
        let x0 = cx + 2.5 * d;
        let x1 = cx + 6.7 * d;
        let y0 = cy - 2.2 * d;
        let y1 = cy + 2.2 * d;
        batch.stroke(x0, y0, x1, y1, 1.45 * d, col);
        batch.stroke(x0, y1, x1, y0, 1.45 * d, col);
        return;
    }
    // Sound wave arcs (1 wave for low volume, 2 waves for medium/high).
    let draw_wave = |batch: &mut Batch, radius: f32, half_deg: f32| {
        let segs = 4usize;
        let rad = half_deg.to_radians();
        for i in 0..segs {
            let a0 = -rad + 2.0 * rad * (i as f32 / segs as f32);
            let a1 = -rad + 2.0 * rad * ((i + 1) as f32 / segs as f32);
            batch.stroke(
                cx + 0.6 * d + radius * a0.cos(),
                cy + radius * a0.sin(),
                cx + 0.6 * d + radius * a1.cos(),
                cy + radius * a1.sin(),
                1.35 * d,
                col,
            );
        }
    };
    draw_wave(batch, 3.4 * d, 42.0);
    if level > 0.45 {
        draw_wave(batch, 5.9 * d, 48.0);
    }
}

/// Slim vertical track + dot (Modern Glass) or crisp flat bar-thumb (Classic Flat).
/// Bottom = `0.0`, Top = `1.0`. Draws precision ruler ticks in Focus Mode.
#[allow(clippy::too_many_arguments)]
fn draw_vertical_slider(
    batch: &mut Batch,
    d: f32,
    flat: bool,
    track_box: Rect,
    frac: f32,
    fill_col: Rgba,
    focused: bool,
    ticks_on_right: bool,
) {
    let frac = frac.clamp(0.0, 1.0);
    let cx = track_box.x + track_box.w * 0.5;
    let y0 = track_box.y;
    let h = track_box.h.max(1.0);
    let y1 = y0 + h;
    let tw = if focused {
        if flat { 6.5 } else { 6.0 }
    } else if flat {
        5.0
    } else {
        4.0
    } * d;
    let tr = if flat { 0.0 } else { tw * 0.5 };
    // Unfilled vertical track.
    batch.rect(Rect::new(cx - tw * 0.5, y0, tw, h), Rgba::hex(0xFFFFFF).with_alpha(if flat { 0.22 } else { 0.24 }), tr);
    // Active filled segment growing upward from bottom.
    let fill_h = (h * frac).clamp(0.0, h);
    if fill_h > 0.5 {
        batch.rect(Rect::new(cx - tw * 0.5, y1 - fill_h, tw, fill_h), fill_col, tr);
    }
    // Subtle precision ruler ticks in Hold-to-Expand Focus Mode.
    if focused {
        for k in 1..=7 {
            let t = k as f32 / 8.0;
            let ty = y1 - h * t;
            let major = k % 2 == 0;
            let tick_w = (if major { 8.0 } else { 4.8 }) * d;
            let alpha = if major { 0.42 } else { 0.22 };
            let tick_off = if flat { 16.0 } else { 13.5 } * d;
            let tx0 = if ticks_on_right { cx + tick_off } else { cx - tick_off - tick_w };
            batch.stroke(tx0, ty, tx0 + tick_w, ty, 1.2 * d, Rgba::hex(0xFFFFFF).with_alpha(alpha));
        }
    }
    // Dot knob (Modern Glass) or crisp flat bar-thumb (Classic Flat).
    let knob_r = (if focused { 9.2 } else { 5.8 }) * d;
    let ky = (y1 - fill_h).clamp(y0 + knob_r, (y1 - knob_r).max(y0 + knob_r));
    if flat {
        let kw = (if focused { 24.0 } else { 18.0 }) * d;
        let kh = (if focused { 8.0 } else { 6.0 }) * d;
        if focused {
            batch.rect(
                Rect::new(cx - kw * 0.5 - 2.0 * d, ky - kh * 0.5 - 2.0 * d, kw + 4.0 * d, kh + 4.0 * d),
                fill_col.with_alpha(0.32),
                0.0,
            );
        }
        batch.rect(Rect::new(cx - kw * 0.5, ky - kh * 0.5, kw, kh), fill_col, 0.0);
        if focused {
            batch.rect(Rect::new(cx - kw * 0.28, ky - 1.1 * d, kw * 0.56, 2.2 * d), Rgba::hex(0xFFFFFF).with_alpha(0.88), 0.0);
        }
    } else {
        if focused {
            batch.circle(cx, ky, knob_r + 5.0 * d, fill_col.with_alpha(0.28));
        }
        batch.circle(cx, ky + 1.2 * d, knob_r + 1.0 * d, Rgba::hex(0x000000).with_alpha(0.34));
        batch.circle(cx, ky, knob_r + 0.8 * d, fill_col.with_alpha(if focused { 0.92 } else { 0.65 }));
        batch.circle(cx, ky, (knob_r - 0.9 * d).max(2.0 * d), Rgba::hex(0xFFFFFF));
    }
}

/// Formats a signed seek delta (e.g. `"+0:12"` or `"−1:05"`) for Timeline Focus readout.
fn fmt_signed_delta(delta_ms: i64) -> String {
    let secs = (delta_ms.abs() + 500) / 1000;
    let sign = if delta_ms >= 0 { "+" } else { "−" };
    let h = secs / 3600;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    if h > 0 {
        format!("{sign}{h}:{m:02}:{s:02}")
    } else {
        format!("{sign}{m}:{s:02}")
    }
}

/// Draws a centered compact text label inside a box.
#[allow(clippy::too_many_arguments)]
fn draw_box_label(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    text: &str,
    box_r: Rect,
    em: f32,
    col: Rgba,
    weight: Weight,
) {
    let w = r.measure(text, em, box_r.w, weight);
    let x = box_r.x + ((box_r.w - w) * 0.5).max(2.0);
    r.text(gl, batch, text, x, label_baseline(box_r.y, box_r.h, em), em, box_r.w, col, weight);
}

/// Hold-to-Expand Precision Focus Mode: hides every other OSD control and stretches ONLY the held
/// vertical bar (Volume, Brightness, or Timeline) to ~80% height with a floating side readout.
#[allow(clippy::too_many_arguments)]
fn draw_player_one_hand_focus(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    oh: manga_core::ui::OneHandRects,
    focus: manga_core::ui::OneHandFocus,
    shown_ms: i64,
) {
    use manga_core::player::Hud;
    use manga_core::ui::OneHandFocus;

    let Some(p) = st.player.as_ref() else { return };
    let (d, pal, fill) = (st.density, media_pal(st), bar_fill(st, false));
    let (ink, soft) = media_inks(st);
    let flat = st.classic_flat();
    let is_right = oh.side == manga_core::model::PlayerOneHand::Right;

    let card = oh.focus_card(focus, d);
    let track = oh.focus_track(focus, d);
    let callout = oh.focus_callout(focus, d, st.width);
    let card_r = if flat { 0.0 } else { 22.0 * d };

    let (frac, accent_col) = match focus {
        OneHandFocus::Volume => (p.volume.clamp(0.0, 1.0), Rgba::hex(if flat { pal.accent } else { 0x0A84FF })),
        OneHandFocus::Brightness => (p.brightness.clamp(0.0, 1.0), Rgba::hex(0xFFD60A)),
        OneHandFocus::Timeline => {
            let f = if p.duration_ms > 0 { (shown_ms as f32 / p.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
            (f, Rgba::hex(if flat { pal.accent } else { 0x38BDF8 }))
        }
    };

    // Expanded vertical rail backdrop + glowing accent rim.
    glass::glass_surface(batch, pal, d, card, card_r, fill, 0, true);
    batch.outline(card, accent_col.with_alpha(if flat { 0.78 } else { 0.55 }), card_r, if flat { 1.5 * d } else { 1.25 * d });

    // Top live readout inside the expanded card.
    let top_band = Rect::new(card.x + 4.0 * d, card.y + 4.0 * d, card.w - 8.0 * d, 26.0 * d);
    match focus {
        OneHandFocus::Volume => {
            let txt = format!("{}%", (p.volume * 100.0).round() as i32);
            draw_box_label(gl, r, batch, &txt, top_band, 12.0 * d, ink, Weight::Bold);
        }
        OneHandFocus::Brightness => {
            let txt = format!("{}%", (p.brightness * 100.0).round() as i32);
            draw_box_label(gl, r, batch, &txt, top_band, 12.0 * d, ink, Weight::Bold);
        }
        OneHandFocus::Timeline => {
            draw_box_label(gl, r, batch, &p.clock_text.0, top_band, 11.5 * d, ink, Weight::Bold);
        }
    }

    // Tall precision vertical bar + dot + ruler ticks facing the callout side.
    draw_vertical_slider(batch, d, flat, track, frac, accent_col, true, !is_right);

    // Bottom icon or total duration inside the expanded card.
    let bot_band = Rect::new(card.x + 4.0 * d, card.y + card.h - 30.0 * d, card.w - 8.0 * d, 26.0 * d);
    let (bcx, bcy) = mid(bot_band);
    match focus {
        OneHandFocus::Volume => draw_speaker_icon(batch, bcx, bcy, d, p.volume, accent_col),
        OneHandFocus::Brightness => draw_sun_icon(batch, bcx, bcy, d, accent_col),
        OneHandFocus::Timeline => draw_box_label(gl, r, batch, &p.clock_text.1, bot_band, 11.0 * d, soft, Weight::Medium),
    }

    // Floating side readout callout positioned cleanly toward screen center (never covered by thumb).
    let call_r = if flat { 0.0 } else { 18.0 * d };
    glass::glass_surface(batch, pal, d, callout, call_r, fill, 0, true);
    batch.outline(callout, Rgba::hex(0xFFFFFF).with_alpha(if flat { 0.20 } else { 0.14 }), call_r, d);

    let pad_x = 14.0 * d;
    let inner_w = (callout.w - 2.0 * pad_x).max(40.0 * d);
    let line1 = Rect::new(callout.x + pad_x, callout.y + 12.0 * d, inner_w, 26.0 * d);
    let line2 = Rect::new(callout.x + pad_x, callout.y + 40.0 * d, inner_w, 18.0 * d);
    let line3 = Rect::new(callout.x + pad_x, callout.y + 59.0 * d, inner_w, 16.0 * d);

    match focus {
        OneHandFocus::Timeline => {
            let em_big = 20.0 * d;
            let cur_w = r.measure(&p.clock_text.0, em_big, inner_w, Weight::Bold);
            r.text(gl, batch, &p.clock_text.0, line1.x, label_baseline(line1.y, line1.h, em_big), em_big, inner_w, ink, Weight::Bold);
            let tot = format!(" / {}", p.clock_text.1);
            let rem_w = (inner_w - cur_w).max(0.0);
            if rem_w > 24.0 * d {
                r.text(gl, batch, &tot, line1.x + cur_w, label_baseline(line1.y + 2.0 * d, line1.h, 12.0 * d), 12.0 * d, rem_w, soft, Weight::Medium);
            }
            let delta_ms = match p.hud {
                Some((Hud::Seek { delta_ms, .. }, _)) => delta_ms,
                _ => 0,
            };
            let sub_txt = if delta_ms.abs() >= 500 {
                format!("{} · {}", fmt_signed_delta(delta_ms), st.tr("Precision Scrub"))
            } else {
                st.tr("Precision Scrub").to_string()
            };
            r.text(gl, batch, &sub_txt, line2.x, label_baseline(line2.y, line2.h, 11.5 * d), 11.5 * d, inner_w, accent_col, Weight::Bold);
        }
        OneHandFocus::Brightness => {
            let pct = format!("{}%", (p.brightness * 100.0).round() as i32);
            r.text(gl, batch, &pct, line1.x, label_baseline(line1.y, line1.h, 21.0 * d), 21.0 * d, inner_w, ink, Weight::Bold);
            r.text(gl, batch, st.tr("Brightness"), line2.x, label_baseline(line2.y, line2.h, 12.0 * d), 12.0 * d, inner_w, accent_col, Weight::Bold);
        }
        OneHandFocus::Volume => {
            let pct = format!("{}%", (p.volume * 100.0).round() as i32);
            r.text(gl, batch, &pct, line1.x, label_baseline(line1.y, line1.h, 21.0 * d), 21.0 * d, inner_w, ink, Weight::Bold);
            r.text(gl, batch, st.tr("Volume"), line2.x, label_baseline(line2.y, line2.h, 12.0 * d), 12.0 * d, inner_w, accent_col, Weight::Bold);
        }
    }
    r.text(
        gl,
        batch,
        st.tr("Slide up/down · Release to return"),
        line3.x,
        label_baseline(line3.y, line3.h, 10.0 * d),
        10.0 * d,
        inner_w,
        soft.with_alpha(0.82),
        Weight::Regular,
    );
}

/// Vertical Bar + Dot bed-safe one-hand landscape controls: isolated top Back + Episode pill,
/// upper-mid vertical trio (Volume · Brightness · Timeline), Playback capsule, and Utility pill,
/// leaving bottom subtitles unobstructed. Holding any vertical bar enters Hold-to-Expand Focus Mode.
#[allow(clippy::too_many_arguments)]
fn draw_player_one_hand_controls(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    oh: manga_core::ui::OneHandRects,
    title: &str,
    episode: &str,
    busy: bool,
    failed: bool,
    playing: bool,
    shown_ms: i64,
) {
    if !failed
        && let Some(focus) = st.player_one_hand_focus()
    {
        draw_player_one_hand_focus(gl, r, batch, st, oh, focus, shown_ms);
        return;
    }

    let Some(p) = st.player.as_ref() else { return };
    let (d, pal, fill) = (st.density, media_pal(st), bar_fill(st, false));
    let (ink, soft) = media_inks(st);
    let flat = st.classic_flat();
    let accent = Rgba::hex(if flat { pal.accent } else { READER_MAIN });
    let card_r = if flat { 0.0 } else { 18.0 * d };

    // Top isolated cluster: standalone Back disc separated from compact Episode pill.
    glass::draw_capsule(batch, pal, d, oh.back, fill, 0);
    let (bx, by) = mid(oh.back);
    glass::draw_back_chevron(batch, bx, by, d, ink);

    glass::draw_capsule(batch, pal, d, oh.ep_pill, fill, 0);
    let ep_label: Cow<'_, str> = match (!episode.is_empty(), !title.is_empty()) {
        (true, true) => format!("{episode} · {title}").into(),
        (false, true) => title.into(),
        (true, false) => episode.into(),
        (false, false) => "".into(),
    };
    if !ep_label.is_empty() {
        let em = 12.5 * d;
        let pad = 12.0 * d;
        r.text(
            gl,
            batch,
            &ep_label,
            oh.ep_pill.x + pad,
            label_baseline(oh.ep_pill.y, oh.ep_pill.h, em),
            em,
            (oh.ep_pill.w - 2.0 * pad).max(24.0 * d),
            ink,
            Weight::Medium,
        );
    }

    if !failed {
        // Row 1: Upper-mid Vertical Bar + Dot Trio (Volume · Brightness · Timeline).
        let vol_col = Rgba::hex(if flat { pal.accent } else { 0x0A84FF });
        let bri_col = Rgba::hex(0xFFD60A);
        let seek_col = Rgba::hex(if flat { pal.accent } else { 0x38BDF8 });

        // 1a. Volume vertical bar + dot.
        glass::glass_surface(batch, pal, d, oh.vol_card, card_r, fill, 0, true);
        let vol_top = Rect::new(oh.vol_card.x + 2.0 * d, oh.vol_card.y + 3.0 * d, oh.vol_card.w - 4.0 * d, 20.0 * d);
        let vol_pct = format!("{}%", (p.volume * 100.0).round() as i32);
        draw_box_label(gl, r, batch, &vol_pct, vol_top, 10.5 * d, soft, Weight::Medium);
        draw_vertical_slider(batch, d, flat, oh.vol_track, p.volume, vol_col, false, true);
        draw_speaker_icon(batch, oh.vol_card.x + oh.vol_card.w * 0.5, oh.vol_card.y + oh.vol_card.h - 13.0 * d, d, p.volume, ink);

        // 1b. Brightness vertical bar + dot.
        glass::glass_surface(batch, pal, d, oh.bri_card, card_r, fill, 0, true);
        let bri_top = Rect::new(oh.bri_card.x + 2.0 * d, oh.bri_card.y + 3.0 * d, oh.bri_card.w - 4.0 * d, 20.0 * d);
        let bri_pct = format!("{}%", (p.brightness * 100.0).round() as i32);
        draw_box_label(gl, r, batch, &bri_pct, bri_top, 10.5 * d, soft, Weight::Medium);
        draw_vertical_slider(batch, d, flat, oh.bri_track, p.brightness, bri_col, false, true);
        draw_sun_icon(batch, oh.bri_card.x + oh.bri_card.w * 0.5, oh.bri_card.y + oh.bri_card.h - 13.0 * d, d, bri_col);

        // 1c. Timeline vertical bar + dot.
        glass::glass_surface(batch, pal, d, oh.seek_card, card_r, fill, 0, true);
        let seek_top = Rect::new(oh.seek_card.x + 2.0 * d, oh.seek_card.y + 3.0 * d, oh.seek_card.w - 4.0 * d, 20.0 * d);
        let seek_bot = Rect::new(oh.seek_card.x + 2.0 * d, oh.seek_card.y + oh.seek_card.h - 23.0 * d, oh.seek_card.w - 4.0 * d, 20.0 * d);
        draw_box_label(gl, r, batch, &p.clock_text.0, seek_top, 10.5 * d, ink, Weight::Bold);
        let frac = if p.duration_ms > 0 { (shown_ms as f32 / p.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
        draw_vertical_slider(batch, d, flat, oh.seek_track, frac, seek_col, false, true);
        draw_box_label(gl, r, batch, &p.clock_text.1, seek_bot, 10.0 * d, soft, Weight::Medium);

        // Row 2: Frosted playback capsule (`↺10` · accent `▶︎/⏸` disc · `↻10`) directly underneath.
        glass::draw_capsule(batch, pal, d, oh.play_capsule, fill, 0);
        for (btn, dir) in [(oh.skip_back, -1), (oh.skip_fwd, 1)] {
            batch.rect(btn, Rgba::hex(0xFFFFFF).with_alpha(0.11), if flat { 0.0 } else { btn.h * 0.5 });
            let (cx, cy) = mid(btn);
            glass::draw_line_icon(batch, if dir < 0 { LineIcon::SkipPrev } else { LineIcon::SkipNext }, cx, cy - 4.5 * d, 15.0 * d, ink);
            let mut buf = [0u8; 8];
            let secs = small_num(&mut buf, st.settings.player_skip_s.max(1) as i64);
            let em = 9.5 * d;
            let lw = r.measure(secs, em, btn.w, Weight::Medium);
            r.text(gl, batch, secs, cx - lw * 0.5, cy + 12.5 * d, em, btn.w, soft, Weight::Medium);
        }
        {
            let disc_col = if busy { accent.with_alpha(0.45) } else { accent };
            batch.rect(oh.play, disc_col, if flat { 0.0 } else { oh.play.h * 0.5 });
            let (cx, cy) = mid(oh.play);
            let play_ink = Rgba::hex(if flat { pal.on_main } else { 0xFFFFFF }).with_alpha(if busy { 0.65 } else { 1.0 });
            if playing {
                glass::draw_line_icon(batch, LineIcon::Pause, cx, cy, 22.0 * d, play_ink);
            } else {
                glass::draw_line_icon(batch, LineIcon::Play, cx + 1.5 * d, cy, 22.0 * d, play_ink);
            }
        }

        // Optional Skip Intro pill docked cleanly beside the bottom utility row.
        if let Some(b) = oh.skip_intro {
            batch.rect(b, accent, if flat { 0.0 } else { b.h * 0.5 });
            let em = pal.px(Role::Button, d);
            let w = r.measure(st.tr("Skip intro"), em, b.w, pal.weight(Role::Button));
            r.text(
                gl,
                batch,
                st.tr("Skip intro"),
                b.x + (b.w - w) * 0.5,
                label_baseline(b.y, b.h, em),
                em,
                b.w,
                Rgba::hex(if flat { pal.on_main } else { 0xFFFFFF }),
                pal.weight(Role::Button),
            );
        }
    }

    // Row 3: Utility pill (`Settings · Lock · Flip · [CC]`) flush underneath playback.
    glass::draw_capsule(batch, pal, d, oh.util_pill, fill, 0);
    if let Some(cc) = oh.cc {
        let on = p.sub_track.is_some() || p.file_sub.is_some();
        if on {
            lit(batch, pal, cc, d);
        }
        let col = if on { accent } else { ink };
        let (cx, cy) = mid(cc);
        let box_r = Rect::new(cx - 10.5 * d, cy - 7.5 * d, 21.0 * d, 15.0 * d);
        batch.outline(box_r, col.with_alpha(if on { 0.95 } else { 0.85 }), if flat { 0.0 } else { 3.5 * d }, 1.4 * d);
        let em = 9.0 * d;
        let lw = r.measure("CC", em, box_r.w, Weight::Bold);
        r.text(gl, batch, "CC", cx - lw * 0.5, label_baseline(box_r.y, box_r.h, em), em, box_r.w, col, Weight::Bold);
    }
    // 1-tap Right/Left side-flip button with subtle accent disc.
    {
        let (fx, fy) = mid(oh.flip);
        let disc = Rect::new(fx - 13.5 * d, fy - 13.5 * d, 27.0 * d, 27.0 * d);
        batch.rect(disc, accent.with_alpha(0.22), if flat { 0.0 } else { 13.5 * d });
        draw_swap_arrows(batch, fx, fy, d, accent);
    }
    // Bed Lock button.
    {
        let (lx, ly) = mid(oh.lock);
        glass::draw_line_icon(batch, LineIcon::Lock, lx, ly, 17.0 * d, ink);
    }
    // Settings button.
    {
        let open = p.drawer_open && p.panel == manga_core::player::PlayerPanel::Menu;
        if open {
            lit(batch, pal, oh.settings, d);
        }
        let (sx, sy) = mid(oh.settings);
        glass::draw_line_icon(batch, LineIcon::Sliders, sx, sy, 17.0 * d, if open { accent } else { ink });
    }
}

/// The unlock button that shows for a moment when a touch lands on a locked player.
pub(crate) fn draw_unlock_hint(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let d = st.density;
    let flat = st.classic_flat();
    if let Some(oh) = st.player_one_hand_rects() {
        let pal = media_pal(st);
        let fill = bar_fill(st, false);
        let (ink, soft) = media_inks(st);
        let pill = oh.unlock_pill;
        let holding = st.player_unlock_holding();
        let progress = st.player_unlock_hold_progress();
        if holding {
            // Smoothly animate the hold ring ONLY while a finger is actively pressed.
            st.indicator_drawn = true;
        }
        glass::draw_capsule(batch, pal, d, pill, fill, 0);
        if holding {
            let rim = Rgba::hex(if flat { pal.accent } else { READER_SLIDER }).with_alpha(0.55);
            batch.outline(pill, rim, if flat { 0.0 } else { pill.h * 0.5 }, 1.2 * d);
        }
        let cx = pill.x + 25.0 * d;
        let cy = pill.y + pill.h * 0.5;
        let ring_r = 15.0 * d;
        batch.circle(cx, cy, ring_r, Rgba::hex(0xFFFFFF).with_alpha(0.09));
        draw_arc_ring(batch, cx, cy, ring_r, 2.2 * d, 1.0, Rgba::hex(0xFFFFFF).with_alpha(0.22));
        if progress > 0.0 {
            let arc_col = Rgba::hex(if flat { pal.accent } else { READER_SLIDER });
            draw_arc_ring(batch, cx, cy, ring_r, 2.8 * d, progress, arc_col);
        }
        glass::draw_line_icon(batch, LineIcon::Lock, cx, cy, 15.5 * d, ink);

        let tx = pill.x + 48.0 * d;
        let room = (pill.w - 58.0 * d).max(40.0 * d);
        let em1 = 12.5 * d;
        let em2 = 10.5 * d;
        let top_line = Rect::new(tx, pill.y + 7.0 * d, room, 18.0 * d);
        let sub_line = Rect::new(tx, pill.y + 25.0 * d, room, 16.0 * d);
        r.text(gl, batch, st.tr("Screen Locked"), top_line.x, label_baseline(top_line.y, top_line.h, em1), em1, room, ink, Weight::Bold);
        r.text(gl, batch, st.tr("Hold 0.5s to unlock"), sub_line.x, label_baseline(sub_line.y, sub_line.h, em2), em2, room, soft, Weight::Regular);
        return;
    }
    let l = st.player_lock_rect();
    batch.rect(l, Rgba::hex(if flat { media_pal(st).main } else { READER_MAIN }), l.h * 0.5);
    let (cx, cy) = mid(l);
    glass::draw_line_icon(batch, LineIcon::Lock, cx, cy, 20.0 * d, Rgba::hex(if flat { media_pal(st).on_main } else { 0xFFFFFF }));
}

/// The player's side panel in Modern: a glass panel 16 in from the edges. A line with no action
/// is a section label; the rest are 44 dp rows with their end glyph (a tick for the current
/// pick, a value and a chevron for a list that opens, an icon for an action).
pub(crate) fn draw_player_drawer(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, quality: &str, grown: bool) {
    use manga_core::player::PlayerPanel;
    use manga_core::ui::PanelAct;
    let Some(p) = st.player.as_ref() else { return };
    let (d, pal) = (st.density, media_pal(st));
    let (ink, soft) = media_inks(st);
    let accent = Rgba::hex(pal.accent);
    let dr = st.player_drawer_rect();
    if !grown {
        glass::glass_surface(batch, pal, d, dr, 24.0 * d, Fill::Solid, 0, true);
    }
    let (inset, em, label_em) = (20.0 * d, pal.px(Role::Button, d), pal.px(Role::SectionLabel, d));
    let end_x = dr.x + dr.w - inset;

    // Set while a line is greyed for want of an add-on.
    let dim = std::cell::Cell::new(false);
    let mut line = |row: Rect, label: &str, on: bool, end: Option<Cow<'static, str>>, glyph: Option<LineIcon>, tick: bool, chev: bool, header: bool| {
        if header {
            // A long caption (the note under a greyed choice) takes two lines.
            let room = dr.w - 2.0 * inset;
            let lines = if label.len() > 28 { crate::draw_ui::wrap_lines(r, label, label_em, room, 2, pal.weight(Role::SectionLabel)) } else { Vec::new() };
            if lines.len() < 2 {
                r.text(gl, batch, label, dr.x + inset, label_baseline(row.y, row.h, label_em), label_em, room, soft, pal.weight(Role::SectionLabel));
            } else {
                let lh = 16.0 * d;
                let top = row.y + (row.h - 2.0 * lh) * 0.5;
                for (k, l) in lines.iter().enumerate() {
                    r.text(gl, batch, l, dr.x + inset, label_baseline(top + k as f32 * lh, lh, label_em), label_em, room, soft, pal.weight(Role::SectionLabel));
                }
            }
            return;
        }
        if on {
            batch.rect(Rect::new(dr.x + 6.0 * d, row.y + 2.0 * d, dr.w - 12.0 * d, row.h - 4.0 * d), glass::on_fill(pal), 20.0 * d);
        }
        let mut right = end_x;
        if tick {
            crate::parts::draw_tick(batch, pal, d, right - 12.0 * d, row.y + row.h * 0.5, on);
            right -= 32.0 * d;
        }
        if chev {
            crate::parts::draw_chevron_right(batch, right - 4.0 * d, row.y + row.h * 0.5, d, soft);
            right -= 20.0 * d;
        }
        if let Some(g) = glyph {
            glass::draw_line_icon(batch, g, right - 10.0 * d, row.y + row.h * 0.5, 20.0 * d, soft);
            right -= 32.0 * d;
        }
        let mut text_room = right - dr.x - inset;
        if let Some(v) = end {
            let vw = r.measure(&v, em, text_room * 0.5, pal.weight(Role::Chip));
            r.text(gl, batch, &v, right - vw, label_baseline(row.y, row.h, em), em, vw + 2.0, soft, pal.weight(Role::Chip));
            text_room -= vw + 12.0 * d;
        }
        r.text(gl, batch, label, dr.x + inset, label_baseline(row.y, row.h, em), em, text_room.max(20.0 * d), if on { accent } else if dim.get() { soft } else { ink }, pal.weight(Role::Button));
    };

    let items = st.player_panel_items();
    if !items.is_empty() {
        for (i, (label, on, act)) in items.into_iter().enumerate() {
            let row = st.player_drawer_row_rect(i);
            if !st.player_drawer_row_shown(row) {
                continue;
            }
            let Some(act) = act else {
                line(row, &label, false, None, None, false, false, true);
                continue;
            };
            dim.set(st.panel_act_blocked(act));
            match act {
                PanelAct::NeedsAddon(_) => line(row, &label, false, None, None, false, false, true),
                PanelAct::Open(panel) => {
                    let v: Cow<'static, str> = match panel {
                        PlayerPanel::Quality => quality.to_string().into(),
                        PlayerPanel::Speed => speed_text(p.speed),
                        PlayerPanel::Look => "".into(),
                        PlayerPanel::Upscaler | PlayerPanel::Smooth | PlayerPanel::SmoothMethod | PlayerPanel::OneHand => st.player_panel_value(act).unwrap_or_default().into(),
                        _ => "".into(),
                    };
                    line(row, &label, false, Some(v), None, false, true, false);
                }
                PanelAct::OpenSubtitles | PanelAct::OpenAudio => line(row, &label, false, Some("".into()), None, false, true, false),
                PanelAct::OpenEpisodes => {
                    let v: Cow<'static, str> = manga_core::i18n::interpolate(st.tr("{n} of {total}"), &[("n", &(p.episode_idx + 1).to_string()), ("total", &p.episodes.len().to_string())]).into();
                    line(row, &label, false, Some(v), None, false, true, false);
                }
                PanelAct::RtxHdr | PanelAct::AutoplayNext => line(row, &label, false, st.player_panel_value(act).map(Cow::Owned), None, false, false, false),
                PanelAct::Lock => line(row, &label, false, None, Some(LineIcon::Lock), false, false, false),
                PanelAct::PrevEpisode => line(row, &label, false, None, Some(LineIcon::SkipPrev), false, false, false),
                PanelAct::NextEpisode => line(row, &label, false, None, Some(LineIcon::SkipNext), false, false, false),
                _ => line(row, &label, on, None, None, true, false, false),
            }
        }
        return;
    }
    // Quality: a server's name is the label, its videos are the rows.
    for (i, (si, vi)) in p.drawer_rows().into_iter().enumerate() {
        let row = st.player_drawer_row_rect(i);
        if !st.player_drawer_row_shown(row) {
            continue;
        }
        let server = &p.servers[si];
        match vi {
            None => {
                let name = if server.name.is_empty() { st.tr("Videos") } else { server.name.as_str() };
                if server.lazy {
                    let lbl = if st.big_on() {
                        manga_core::i18n::interpolate(st.tr("{name}   (press A to load)"), &[("name", name)])
                    } else {
                        manga_core::i18n::interpolate(st.tr("{name}   (tap to load)"), &[("name", name)])
                    };
                    line(row, &lbl, false, None, None, false, false, true);
                } else {
                    line(row, name, false, None, None, false, false, true);
                }
            }
            Some(v) => {
                let on = p.current == Some((si, v));
                line(row, &server.videos[v].title, on, None, None, true, false, false);
            }
        }
    }
}

/// Under the spinner of an add-on version that loads: the line of speed and sharers, or, when
/// nothing has arrived for 30 seconds, the message with its button. Places are the core's
/// (`player_torrent_line_rect`, `player_torrent_card`, `player_torrent_button`).
pub(crate) fn draw_torrent_status(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    use manga_core::ui::glass_parts as gp;
    let (pal, d) = (media_pal(st), st.density);
    let (ink, soft) = media_inks(st);
    if st.player_torrent_message() {
        let card = st.player_torrent_card();
        let radius = if pal.round { gp::CARD_R_DP * d } else { 0.0 };
        batch.rect(card, Rgba::hex(pal.glass).with_alpha(if st.classic_flat() { 1.0 } else { 0.92 }), radius);
        if st.classic_flat() {
            batch.outline(card, Rgba::hex(pal.div), 0.0, d);
        }
        let (em, w) = (pal.px(Role::RowTitle, d), pal.weight(Role::RowTitle));
        let pad = gp::CORNER_G_DP * d;
        let words = Rect::new(card.x + pad, card.y + pad, card.w - 2.0 * pad, gp::ROW_NAME_LINE_DP * d);
        r.text(gl, batch, st.tr("Nothing has arrived in 30 seconds."), words.x, label_baseline(words.y, words.h, em), em, words.w, ink, w);
        crate::parts::draw_button(gl, r, batch, pal, d, st.player_torrent_button(), st.tr("Pick another version"), manga_core::ui::ui_parts::ButtonKind::Primary, false);
    } else if let Some(line) = st.player_torrent_line() {
        let b = st.player_torrent_line_rect();
        let (em, w) = (pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
        let lw = r.measure(&line, em, b.w, w);
        r.text(gl, batch, &line, b.x + (b.w - lw) * 0.5, label_baseline(b.y, b.h, em), em, b.w, soft, w);
    }
}
