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
use crate::palette::{Role, READER, READER_INK, READER_INK_SOFT, READER_MAIN, READER_SLIDER, READER_TRACK_ALPHA};

/// How the bars are filled: over the blurred page (`frost`, the reader: its caller captured the
/// strips), or the glass colour over the picture (the player: the video is not ours to blur), or
/// the same colour solid when glass is off.
fn bar_fill(st: &AppState, frost: bool) -> Fill {
    match (st.settings.frosted_glass, frost) {
        (false, _) => Fill::Solid,
        (true, true) => Fill::Frost,
        (true, false) => Fill::Over,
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
fn lit(batch: &mut Batch, boxr: Rect, d: f32) {
    let inner = Rect::new(boxr.x + 4.0 * d, boxr.y + 4.0 * d, boxr.w - 8.0 * d, boxr.h - 8.0 * d);
    batch.rect(inner, glass::on_fill(&READER), inner.h * 0.5);
}

/// The track of a slider and what is filled, and the handle. `fill_from_right` is for a slider
/// that runs right to left. The track is white at 34%, the fill the slider blue, the handle
/// white 20 dp across.
fn slider(batch: &mut Batch, d: f32, touch: Rect, frac: f32, fill_from_right: bool, grown: bool) {
    let cy = touch.y + touch.h * 0.5;
    let track = Rect::new(touch.x, cy - 2.0 * d, touch.w, 4.0 * d);
    batch.rect(track, Rgba::hex(0xFFFFFF).with_alpha(READER_TRACK_ALPHA), 2.0 * d);
    let len = (touch.w * frac.clamp(0.0, 1.0)).max(0.0);
    let (fx, knob) = if fill_from_right { (touch.x + touch.w - len, touch.x + touch.w - len) } else { (touch.x, touch.x + len) };
    if len > 0.0 {
        batch.rect(Rect::new(fx, track.y, len, track.h), Rgba::hex(READER_SLIDER), 2.0 * d);
    }
    batch.circle(knob, cy, if grown { 12.0 } else { 10.0 } * d, Rgba::hex(0xFFFFFF));
}

/// Two lines of words in a bar: the name (15 medium) over a grey line (13).
#[allow(clippy::too_many_arguments)]
fn two_lines(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, d: f32, bar: Rect, x: f32, room: f32, name: &str, sub: &str) {
    let pal = &READER;
    let (em1, em2) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let top = bar.y + (bar.h - 38.0 * d) * 0.5;
    r.text(gl, batch, name, x, label_baseline(top, 20.0 * d, em1), em1, room, Rgba::hex(READER_INK), pal.weight(Role::RowTitle));
    r.text(gl, batch, sub, x, label_baseline(top + 20.0 * d, 18.0 * d, em2), em2, room, Rgba::hex(READER_INK_SOFT), pal.weight(Role::RowDesc));
}

/// A 13 dp number or time in a bar, centred on the bar's middle line, left aligned at `x`.
fn bar_words(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, d: f32, bar: Rect, x: f32, room: f32, text: &str) {
    let pal = &READER;
    let em = 13.0 * d;
    r.text(gl, batch, text, x, label_baseline(bar.y, bar.h, em), em, room, Rgba::hex(READER_INK_SOFT), pal.weight(Role::Chip));
}

/// The reader's two bars while they are shown.
pub(crate) fn draw_reader_hud(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(reader) = st.reader.as_ref() else { return };
    let (d, pal, fill) = (st.density, &READER, bar_fill(st, true));
    let (ink, soft) = (Rgba::hex(READER_INK), Rgba::hex(READER_INK_SOFT));
    let rtl = st.reader_bar_rtl();

    // Top: Back, the name over the chapter, Translate (when there is a translation), Settings.
    let tb = st.reader_top_bar();
    glass::draw_bar(batch, pal, d, tb, fill, 0);
    let translate = st.reader_translate_switch();
    let top = st.reader_top_buttons(translate.is_some());
    let (bx, by) = mid(top.back);
    glass::draw_back_chevron(batch, bx, by, d, soft);
    let chapter = reader.chapter().map(|c| c.name.as_str()).unwrap_or("");
    two_lines(gl, r, batch, d, tb, top.title_x, top.title_w, &reader.manga.title, chapter);
    if let Some(t) = translate {
        let on = st.settings.show_translated;
        if on {
            lit(batch, t, d);
        }
        icon(batch, LineIcon::Translate, t, d, if on { Rgba::hex(pal.accent) } else { soft });
    }
    if st.reader_sheet_open {
        lit(batch, top.settings, d);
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
    let total = reader.pages.len().max(1);
    let frac = if total > 1 { reader.current_page as f32 / (total - 1) as f32 } else { 1.0 };
    slider(batch, d, s, frac, rtl, st.scrubbing);
    bar_words(gl, r, batch, d, bb, st.reader_count_x(), right.x - st.reader_count_x(), &st.reader_texts.1);

    if st.scrubbing {
        // The page number over the handle while the finger is on the slider.
        let lbl = reader.current_page + 1;
        let mut buf = [0u8; 8];
        let text = small_num(&mut buf, lbl as i64);
        let em = pal.px(Role::Button, d);
        let lw = r.measure(text, em, st.width, pal.weight(Role::Button));
        let (bw, bh) = ((lw + 24.0 * d).max(44.0 * d), 36.0 * d);
        let knob_x = if rtl { s.x + s.w * (1.0 - frac) } else { s.x + s.w * frac };
        let bubble = Rect::new((knob_x - bw * 0.5).clamp(4.0 * d, st.width - bw - 4.0 * d), bb.y - 12.0 * d - bh, bw, bh);
        glass::draw_capsule(batch, pal, d, bubble, fill, 0);
        r.text(gl, batch, text, bubble.x + (bw - lw) * 0.5, label_baseline(bubble.y, bh, em), em, bw, ink, pal.weight(Role::Button));
    }
}

/// The small page count that stays in the corner while the bars are hidden: a dark glass pill.
pub(crate) fn draw_reader_corner_count(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let (d, pal) = (st.density, &READER);
    let text = &st.reader_texts.1;
    let em = 13.0 * d;
    let lw = r.measure(text, em, st.width, pal.weight(Role::Chip));
    let (bw, bh) = (lw + 20.0 * d, 28.0 * d);
    let bar = st.reader_bottom_bar();
    let pill = Rect::new(st.width - bw - 16.0 * d, bar.y + bar.h - bh, bw, bh);
    batch.rect(pill, Rgba::hex(pal.glass).with_alpha(pal.glass_alpha), bh * 0.5);
    r.text(gl, batch, text, pill.x + 10.0 * d, label_baseline(pill.y, bh, em), em, bw, Rgba::hex(READER_INK_SOFT), pal.weight(Role::Chip));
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
fn speed_text(s: f32) -> Cow<'static, str> {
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

/// A label on a chip that sits in a 44 dp box (36 high): the speed and the quality.
#[allow(clippy::too_many_arguments)]
fn chip_in_box(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, d: f32, boxr: Rect, label: &str, lit_up: bool) {
    let pal = &READER;
    let chip = Rect::new(boxr.x + 4.0 * d, boxr.y + 4.0 * d, boxr.w - 8.0 * d, 36.0 * d);
    batch.rect(chip, if lit_up { glass::on_fill(pal) } else { glass::ctl_fill(pal) }, 18.0 * d);
    let em = pal.px(Role::Chip, d);
    let room = (chip.w - 12.0 * d).max(8.0);
    let w = r.measure(label, em, room, pal.weight(Role::Chip));
    let col = if lit_up { Rgba::hex(pal.accent) } else { Rgba::hex(READER_INK_SOFT) };
    r.text(gl, batch, label, chip.x + ((chip.w - w) * 0.5).max(6.0 * d), label_baseline(chip.y, chip.h, em), em, room, col, pal.weight(Role::Chip));
}

/// The player's controls while they are shown: top bar, the three round buttons, bottom bar.
/// `shown_ms` is the time on the slider (the finger's, while it is dragging).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_player_controls(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, title: &str, episode: &str, quality: &str, busy: bool, failed: bool, playing: bool, shown_ms: i64) {
    let Some(p) = st.player.as_ref() else { return };
    let (d, pal, fill) = (st.density, &READER, bar_fill(st, false));
    let (ink, soft) = (Rgba::hex(READER_INK), Rgba::hex(READER_INK_SOFT));

    // Top: Back, the title over the episode, then the controls that were always there:
    // episodes, speed, subtitles, quality, and the lock on a phone.
    let tb = st.player_top_bar();
    glass::draw_bar(batch, pal, d, tb, fill, 0);
    let back = st.player_back_rect();
    let (bx, by) = mid(back);
    glass::draw_back_chevron(batch, bx, by, d, soft);
    let (tx, room) = st.player_title_room();
    two_lines(gl, r, batch, d, tb, tx, room, title, episode);
    if st.player_shows_episodes_button() {
        icon(batch, LineIcon::Rows, st.player_episodes_rect(), d, soft);
    }
    let fast = (p.speed - 1.0).abs() > 0.01;
    chip_in_box(gl, r, batch, d, st.player_speed_rect(), &speed_text(p.speed), fast);
    if st.player_shows_subs_button() {
        let c = st.player_subs_rect();
        let on = p.sub_track.is_some();
        if on {
            lit(batch, c, d);
        }
        icon(batch, LineIcon::List, c, d, if on { Rgba::hex(pal.accent) } else { soft });
    }
    chip_in_box(gl, r, batch, d, st.player_quality_rect(), quality, false);
    if st.player_shows_lock() {
        icon(batch, LineIcon::Lock, st.player_lock_rect(), d, soft);
    }

    // Middle: back some seconds, play or pause, forward. The seconds are written in the
    // two small buttons, under the glyph.
    // The "can't play" card takes the middle, so the buttons step aside for it.
    for dir in [-1, 1].into_iter().filter(|_| !failed) {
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
    let bb = st.player_bottom_bar();
    glass::draw_bar(batch, pal, d, bb, fill, 0);
    let (ex, tx2) = st.player_time_xs();
    let tw = st.player_time_w();
    // A little room over the estimate, so the words are never cut.
    bar_words(gl, r, batch, d, bb, ex, tw + 12.0 * d, &p.clock_text.0);
    bar_words(gl, r, batch, d, bb, tx2, tw + 12.0 * d, &p.clock_text.1);
    let frac = if p.duration_ms > 0 { (shown_ms as f32 / p.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
    slider(batch, d, st.player_seekbar_rect(), frac, false, p.down.is_some() && p.moved);
    if let Some(b) = st.player_skip_intro_rect() {
        batch.rect(b, Rgba::hex(READER_MAIN), b.h * 0.5);
        let em = pal.px(Role::Button, d);
        let w = r.measure("Skip intro", em, b.w, pal.weight(Role::Button));
        r.text(gl, batch, "Skip intro", b.x + (b.w - w) * 0.5, label_baseline(b.y, b.h, em), em, b.w, Rgba::hex(0xFFFFFF), pal.weight(Role::Button));
    }
    // The episode before and after, above the bottom bar, only when there is one.
    if p.has_prev_episode() {
        glass::draw_text_capsule(gl, r, batch, pal, d, st.player_prev_rect(), "Previous", fill, 0, ink);
    }
    if p.has_next_episode() {
        glass::draw_text_capsule(gl, r, batch, pal, d, st.player_next_rect(), "Next episode", fill, 0, ink);
    }
}

/// The unlock button that shows for a moment when a touch lands on a locked player.
pub(crate) fn draw_unlock_hint(batch: &mut Batch, st: &AppState) {
    let d = st.density;
    let l = st.player_lock_rect();
    batch.rect(l, Rgba::hex(READER_MAIN), l.h * 0.5);
    let (cx, cy) = mid(l);
    glass::draw_line_icon(batch, LineIcon::Lock, cx, cy, 20.0 * d, Rgba::hex(0xFFFFFF));
}
