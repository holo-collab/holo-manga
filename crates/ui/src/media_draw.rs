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

/// The unlock button that shows for a moment when a touch lands on a locked player.
pub(crate) fn draw_unlock_hint(batch: &mut Batch, st: &AppState) {
    let d = st.density;
    let l = st.player_lock_rect();
    let flat = st.classic_flat();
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
                        PlayerPanel::Upscaler | PlayerPanel::Smooth | PlayerPanel::SmoothMethod => st.player_panel_value(act).unwrap_or_default().into(),
                        _ => "".into(),
                    };
                    line(row, &label, false, Some(v), None, false, true, false);
                }
                PanelAct::OpenSubtitles | PanelAct::OpenAudio => line(row, &label, false, Some("".into()), None, false, true, false),
                PanelAct::OpenEpisodes => {
                    let v: Cow<'static, str> = manga_core::i18n::interpolate(st.tr("{n} of {total}"), &[("n", &(p.episode_idx + 1).to_string()), ("total", &p.episodes.len().to_string())]).into();
                    line(row, &label, false, Some(v), None, false, true, false);
                }
                PanelAct::RtxHdr => line(row, &label, false, st.player_panel_value(act).map(Cow::Owned), None, false, false, false),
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
