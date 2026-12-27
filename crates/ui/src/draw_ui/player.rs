//! Video player overlay (classic OSD, HUD pills, error card, settings panel) and video framing.

use manga_core::player::Hud;
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;

use crate::glass::{self, Fill, LineIcon};
use crate::palette::CLASSIC;

use super::widgets::{
    capitalised, draw_centered_text, draw_menu_icon, draw_spinner, rect_center, wrap_lines, MenuIcon,
};

/// On the desktop, videos play in mpv or VLC: the app's window says so and follows along.
/// Where the desktop's video picture goes: as large as fits, kept in shape, centred.
pub fn fit_picture(w: u32, h: u32, area_w: f32, area_h: f32) -> Rect {
    if w == 0 || h == 0 {
        return Rect::new(0.0, 0.0, area_w, area_h);
    }
    let s = (area_w / w as f32).min(area_h / h as f32);
    let (dw, dh) = ((w as f32 * s).round(), (h as f32 * s).round());
    Rect::new(((area_w - dw) / 2.0).floor(), ((area_h - dh) / 2.0).floor(), dw, dh)
}

pub(crate) fn fmt_ms(ms: i64) -> String {
    let t = ms.max(0) / 1000;
    let (h, m, sec) = (t / 3600, (t / 60) % 60, t % 60);
    if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m:02}:{sec:02}") }
}

/// A filled play triangle pointing right, drawn as thin lines.
fn draw_play_icon(batch: &mut Batch, cx: f32, cy: f32, size: f32, col: Rgba) {
    let n = (size * 1.2) as i32;
    for i in 0..=n {
        let t = i as f32 / n.max(1) as f32;
        let x = cx - size * 0.4 + t * size * 0.85;
        let half = size * 0.5 * (1.0 - t);
        batch.line(x, cy - half, x, cy + half, 1.6, col);
    }
}

/// Player controls drawn over the video.
pub(super) fn draw_player_overlay(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let d = st.density;
    let (w, h) = (st.width, st.height);
    let now = st.clock_ms;
    let Some(p) = st.player.as_ref() else { return };
    let busy = p.error.is_none() && (p.loading || p.buffering);
    let osd = p.osd_visible && !p.locked;
    let locked = p.locked;
    let lock_hint = p.locked && now < p.lock_hint_until;
    let hud = p.hud.map(|(h, _)| h);
    let has_note = p.note.as_ref().is_some_and(|(_, until)| now < *until);
    let modern = st.modern();
    let form = st.bars_form();
    let draw_controls = (modern && (osd || (form > 0.003 && !locked))) || (!modern && osd);
    // Fast-path early exit on passive video frames (HUD hidden, no errors/spinners/panels/clips/toasts):
    // avoids 5+ heap String clones per frame at 24–60 FPS.
    if !draw_controls
        && !lock_hint
        && hud.is_none()
        && !has_note
        && !busy
        && p.error.is_none()
        && !p.drawer_open
        && p.clip_start_ms.is_none()
        && !p.clip_saving
        && !st.jump_open
        && st.active_toast().is_none()
    {
        return;
    }
    let title = if draw_controls { p.manga.title.clone() } else { String::new() };
    let ep = if draw_controls { p.episode().name.clone() } else { String::new() };
    let error = p.error.clone();
    let playing = p.playing;
    let (pos, dur) = (p.position_ms, p.duration_ms);
    let note = p.note.as_ref().filter(|(_, until)| now < *until).map(|(t, _)| t.clone());
    let mut quality = if !modern && osd {
        p.current_video().map(|v| v.title.clone()).unwrap_or_else(|| "Server".into())
    } else {
        String::new()
    };
    if !modern && osd && st.player_narrow_bar() {
        quality = quality.split_whitespace().next().unwrap_or("Server").to_string();
    }
    let has_next = p.has_next_episode();
    let has_prev = p.has_prev_episode();
    let skip_s = st.settings.player_skip_s;
    let drag_target = match p.hud {
        Some((Hud::Seek { target_ms, .. }, _)) if p.down.is_some() => Some(target_ms),
        _ => None,
    };

    if modern && (osd || (form > 0.003 && !locked)) {
        let shown = drag_target.unwrap_or(pos);
        st.refresh_player_clock(shown);
        let from = batch.len();
        crate::media_draw::draw_player_controls(gl, r, batch, st, &title, &ep, busy, error.is_some(), playing, shown);
        let to = batch.len();
        crate::overlay_motion::fade_range(batch, from, to, form);
    } else if osd {
        draw_player_classic_osd(
            gl, r, batch, st, &title, &ep, &quality, busy, error.is_some(), playing,
            drag_target.unwrap_or(pos), dur, has_prev, has_next, skip_s,
        );
    }

    if locked && lock_hint && modern {
        crate::media_draw::draw_unlock_hint(gl, r, batch, st);
    } else if locked && lock_hint {
        let l = st.player_lock_rect();
        batch.rect(Rect::new(l.x - l.w * 0.1, l.y - l.h * 0.1, l.w * 1.2, l.h * 1.2), Rgba::hex(0x33B5E5).with_alpha(0.85), 0.0);
        let (lx, ly) = rect_center(l);
        draw_menu_icon(batch, &CLASSIC, lx, ly, d, MenuIcon::Lock, Rgba::hex(0x000000));
    }

    draw_player_hud_pills(gl, r, batch, st, hud, note.as_deref(), modern);
    draw_player_clip_pill(gl, r, batch, st, modern);

    if busy {
        let ph = st.spin_phase();
        if !st.player_torrent_replaces() {
            draw_spinner(batch, crate::palette::reader_content_palette(st), &mut st.indicator_drawn, ph, w * 0.5, h * 0.5, crate::loading::LARGE_DP * d);
        }
        crate::media_draw::draw_torrent_status(gl, r, batch, st);
    }
    if let Some(err) = error {
        draw_player_error_card(gl, r, batch, st, &err, modern);
    }

    draw_player_panel(gl, r, batch, st);
    crate::jump_draw::draw_jump_panel(gl, r, batch, st);
    super::draw_toast(gl, r, batch, st);
}

/// Floating top-center pill while recording a video clip (red dot + timer + Save + X) or saving it.
fn draw_player_clip_pill(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    modern: bool,
) {
    let Some(p) = st.player.as_ref() else { return };
    if p.locked || p.pip {
        return;
    }
    let d = st.density;
    if let Some(start_ms) = p.clip_start_ms
        && let Some(cp) = st.player_clip_pill_rects()
    {
        let elapsed_s = (p.position_ms - start_ms).abs() / 1000;
        let label = format!("REC {}:{:02}", elapsed_s / 60, elapsed_s % 60);
        let rad = if modern { cp.pill.h * 0.5 } else { 0.0 };
        batch.rect(cp.pill, Rgba::hex(0x101216).with_alpha(0.88), rad);
        batch.outline(cp.pill, Rgba::hex(0xFF4B4B).with_alpha(0.65), rad, d);

        // Red recording indicator dot
        let dot_s = 8.0 * d;
        batch.rect(
            Rect::new(cp.pill.x + 12.0 * d, cp.pill.y + (cp.pill.h - dot_s) * 0.5, dot_s, dot_s),
            Rgba::hex(0xFF3B30),
            dot_s * 0.5,
        );
        let em = 13.0 * d;
        r.text(
            gl,
            batch,
            &label,
            cp.pill.x + 26.0 * d,
            label_baseline(cp.pill.y, cp.pill.h, em),
            em,
            (cp.save.x - cp.pill.x - 30.0 * d).max(20.0),
            Rgba::hex(0xFFFFFF),
            Weight::Bold,
        );

        let btn_rad = if modern { cp.save.h * 0.5 } else { 0.0 };
        batch.rect(cp.save, Rgba::hex(0x33B5E5), btn_rad);
        let sw = r.measure(st.tr("Save"), 12.0 * d, cp.save.w, Weight::Bold);
        r.text(
            gl,
            batch,
            st.tr("Save"),
            cp.save.x + (cp.save.w - sw) * 0.5,
            label_baseline(cp.save.y, cp.save.h, 12.0 * d),
            12.0 * d,
            cp.save.w,
            Rgba::hex(0x000000),
            Weight::Bold,
        );

        batch.rect(cp.cancel, Rgba::hex(0xFFFFFF).with_alpha(0.14), btn_rad);
        let cw = r.measure("×", 15.0 * d, cp.cancel.w, Weight::Bold);
        r.text(
            gl,
            batch,
            "×",
            cp.cancel.x + (cp.cancel.w - cw) * 0.5,
            label_baseline(cp.cancel.y, cp.cancel.h, 15.0 * d),
            15.0 * d,
            cp.cancel.w,
            Rgba::hex(0xFFFFFF),
            Weight::Bold,
        );
    } else if p.clip_saving {
        let top_y = st.top_ins + 66.0 * d;
        let lbl = st.tr("Saving clip...");
        let em = 13.0 * d;
        let lw = r.measure(lbl, em, st.width - 40.0 * d, Weight::Bold);
        let pw = (lw + 28.0 * d).min(st.width - 24.0 * d);
        let ph = 34.0 * d;
        let rect = Rect::new((st.width - pw) * 0.5, top_y, pw, ph);
        let rad = if modern { ph * 0.5 } else { 0.0 };
        batch.rect(rect, Rgba::hex(0x101216).with_alpha(0.88), rad);
        batch.outline(rect, Rgba::hex(0x33B5E5).with_alpha(0.65), rad, d);
        r.text(
            gl,
            batch,
            lbl,
            rect.x + (pw - lw) * 0.5,
            label_baseline(rect.y, ph, em),
            em,
            pw,
            Rgba::hex(0xFFFFFF),
            Weight::Bold,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_player_classic_osd(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    title: &str,
    ep: &str,
    quality: &str,
    busy: bool,
    failed: bool,
    playing: bool,
    shown: i64,
    dur: i64,
    has_prev: bool,
    has_next: bool,
    skip_s: i32,
) {
    let d = st.density;
    let (w, h) = (st.width, st.height);
    let top = st.top_ins;
    batch.rect(Rect::new(0.0, 0.0, w, top + 64.0 * d), Rgba::hex(0x000000).with_alpha(0.55), 0.0);
    glass::draw_back_chevron(batch, 28.0 * d, top + 32.0 * d, d, Rgba::hex(0xF5F5F5));
    let subs_shown = st.player_shows_subs_button();
    let right_edge = if st.player_shows_rotate() { st.player_rotate_rect().x } else { st.player_look_rect().x };
    let tw = (right_edge - 72.0 * d).max(60.0 * d);
    r.text(gl, batch, title, 60.0 * d, top + 28.0 * d, 15.0 * d, tw, Rgba::hex(0xF5F5F5), Weight::Bold);
    r.text(gl, batch, ep, 60.0 * d, top + 50.0 * d, 12.5 * d, tw, Rgba::hex(0x33B5E5), Weight::Regular);
    let q = st.player_quality_rect();
    batch.rect(q, Rgba::hex(0x33B5E5).with_alpha(0.18), 0.0);
    let qw = r.measure(quality, 12.5 * d, q.w - 12.0 * d, Weight::Bold);
    r.text(gl, batch, quality, q.x + ((q.w - qw) * 0.5).max(6.0 * d), q.y + 25.0 * d, 12.5 * d, q.w - 12.0 * d, Rgba::hex(0x33B5E5), Weight::Bold);
    if st.player_shows_lock() {
        let l = st.player_lock_rect();
        let (lx, ly) = rect_center(l);
        draw_menu_icon(batch, &CLASSIC, lx, ly, d, MenuIcon::Lock, Rgba::hex(0xF5F5F5));
    }
    if st.desktop {
        let f = st.player_fullscreen_rect();
        let ic = if st.window_full { LineIcon::Shrink } else { LineIcon::Expand };
        let (fx, fy) = rect_center(f);
        glass::draw_line_icon(batch, ic, fx, fy, 22.0 * d, Rgba::hex(0xF5F5F5));
    }
    // Speed ("1x", lit when not normal) and the episode list.
    let sp = st.player_speed_rect();
    let fast = st.player.as_ref().is_some_and(|p| (p.speed - 1.0).abs() > 0.01);
    batch.rect(sp, Rgba::hex(0x33B5E5).with_alpha(if fast { 0.32 } else { 0.18 }), 0.0);
    let sl = st.player_speed_label();
    draw_centered_text(gl, r, batch, &sl, sp.x, sp.w, sp.y + 25.0 * d, 12.5 * d, sp.w, Rgba::hex(0x33B5E5), Weight::Bold);
    // Picture: the upscaler and smooth motion, lit while either is on.
    let lk = st.player_look_rect();
    let lit = st.settings.player_upscaler != "off" || st.settings.player_smooth > 0;
    batch.rect(lk, Rgba::hex(0x33B5E5).with_alpha(if lit { 0.32 } else { 0.18 }), 0.0);
    let lw = r.measure(st.tr("Picture"), 12.5 * d, lk.w - 8.0 * d, Weight::Bold);
    r.text(gl, batch, st.tr("Picture"), lk.x + ((lk.w - lw) * 0.5).max(4.0 * d), lk.y + 25.0 * d, 12.5 * d, lk.w - 8.0 * d, Rgba::hex(0x33B5E5), Weight::Bold);
    if st.player_shows_rotate() {
        let rr = st.player_rotate_rect();
        batch.rect(rr, Rgba::hex(0x33B5E5).with_alpha(0.18), 0.0);
        let (rx, ry) = rect_center(rr);
        glass::draw_line_icon(batch, LineIcon::Rotate, rx, ry, 22.0 * d, Rgba::hex(0x33B5E5));
    }
    if st.player_shows_episodes_button() {
        let e = st.player_episodes_rect();
        let (ex, ey) = rect_center(e);
        for k in 0..3 {
            let ly = ey - 6.0 * d + k as f32 * 6.0 * d;
            batch.rect(Rect::new(ex - 9.0 * d, ly - d, 2.5 * d, 2.5 * d), Rgba::hex(0xF5F5F5), 1.2 * d);
            batch.rect(Rect::new(ex - 4.5 * d, ly - d, 13.0 * d, 2.2 * d), Rgba::hex(0xF5F5F5), 1.0 * d);
        }
    }
    if subs_shown {
        let c = st.player_subs_rect();
        let on = st.player.as_ref().is_some_and(|p| p.sub_track.is_some() || p.file_sub.is_some());
        let col = if on { Rgba::hex(0x33B5E5) } else { Rgba::hex(0x9A9A9A) };
        batch.outline(Rect::new(c.x + 6.0 * d, c.y + 8.0 * d, c.w - 12.0 * d, c.h - 16.0 * d), col, 0.0, 1.5 * d);
        draw_centered_text(gl, r, batch, "CC", c.x, c.w, c.y + 25.0 * d, 12.0 * d, c.w, col, Weight::Bold);
        if !on {
            let (x0, y0, x1, y1) = (c.x + 7.0 * d, c.y + c.h - 7.0 * d, c.x + c.w - 7.0 * d, c.y + 7.0 * d);
            batch.stroke(x0, y0, x1, y1, 5.0 * d, Rgba::hex(0x111111));
            batch.stroke(x0, y0, x1, y1, 2.5 * d, Rgba::hex(0xF5F5F5));
        }
    }

    // Centre: −skip, play / pause, +skip (none of it once the video failed).
    if !busy && !failed {
        let pr = st.player_play_rect();
        batch.rect(pr, Rgba::hex(0x000000).with_alpha(0.5), 0.0);
        let (cx, cy) = rect_center(pr);
        if playing {
            batch.rect(Rect::new(cx - 11.0 * d, cy - 14.0 * d, 7.0 * d, 28.0 * d), Rgba::hex(0xF5F5F5), 1.5 * d);
            batch.rect(Rect::new(cx + 4.0 * d, cy - 14.0 * d, 7.0 * d, 28.0 * d), Rgba::hex(0xF5F5F5), 1.5 * d);
        } else {
            draw_play_icon(batch, cx + 3.0 * d, cy, 30.0 * d, Rgba::hex(0xF5F5F5));
        }
    }
    for dir in [-1, 1].into_iter().filter(|_| !failed) {
        let sr = st.player_skip_rect(dir);
        batch.rect(sr, Rgba::hex(0x000000).with_alpha(0.45), 0.0);
        let lbl = format!("{}{}", if dir < 0 { "−" } else { "+" }, skip_s);
        draw_centered_text(gl, r, batch, &lbl, sr.x, sr.w, sr.y + sr.h * 0.5 + 5.0 * d, 14.0 * d, sr.w, Rgba::hex(0xF5F5F5), Weight::Bold);
    }

    // Bottom: seek bar with times, next episode.
    let bar = st.player_seekbar_rect();
    batch.rect(Rect::new(0.0, bar.y - 36.0 * d, w, h - bar.y + 36.0 * d), Rgba::hex(0x000000).with_alpha(0.5), 0.0);
    let frac = if dur > 0 { (shown as f32 / dur as f32).clamp(0.0, 1.0) } else { 0.0 };
    let ly = bar.y + bar.h * 0.5;
    batch.rect(Rect::new(bar.x, ly - 2.0 * d, bar.w, 4.0 * d), Rgba::hex(0xFFFFFF).with_alpha(0.25), 0.0);
    batch.rect(Rect::new(bar.x, ly - 2.0 * d, bar.w * frac, 4.0 * d), Rgba::hex(0x33B5E5), 0.0);
    batch.circle(bar.x + bar.w * frac, ly, 8.0 * d, Rgba::hex(0x33B5E5));
    r.text(gl, batch, &fmt_ms(shown), bar.x, bar.y - 6.0 * d, 12.5 * d, 120.0 * d, Rgba::hex(0xF5F5F5), Weight::Bold);
    let dl = fmt_ms(dur);
    let dw = r.measure(&dl, 12.5 * d, 120.0 * d, Weight::Regular);
    r.text(gl, batch, &dl, bar.x + bar.w - dw, bar.y - 6.0 * d, 12.5 * d, 120.0 * d, Rgba::hex(0x9A9A9A), Weight::Regular);
    if has_prev && !failed {
        let pr = st.player_prev_rect();
        batch.rect(pr, Rgba::hex(0x000000).with_alpha(0.55), 0.0);
        batch.outline(pr, Rgba::hex(0x33B5E5), 0.0, 1.5 * d);
        draw_centered_text(gl, r, batch, st.tr("‹  Previous"), pr.x, pr.w, pr.y + 26.0 * d, 13.0 * d, pr.w, Rgba::hex(0x33B5E5), Weight::Bold);
    }
    if has_next && !failed {
        let nr = st.player_next_rect();
        batch.rect(nr, Rgba::hex(0x33B5E5), 0.0);
        draw_centered_text(gl, r, batch, st.tr("Next episode  ›"), nr.x, nr.w, nr.y + 26.0 * d, 13.0 * d, nr.w, Rgba::hex(0x000000), Weight::Bold);
    }
}

fn draw_player_hud_pills(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    hud: Option<Hud>,
    note: Option<&str>,
    modern: bool,
) {
    let d = st.density;
    let (w, h) = (st.width, st.height);
    let rpal = crate::media_draw::media_pal(st);
    let pill_fill = if modern { Rgba::hex(rpal.glass).with_alpha(rpal.glass_alpha) } else { Rgba::hex(0x000000).with_alpha(0.65) };
    let pill_ink = Rgba::hex(if modern { crate::palette::READER_INK } else { 0xF5F5F5 });

    let in_oh_focus = st.player_one_hand_focus().is_some();
    if let Some(hd) = hud
        && !(in_oh_focus && matches!(hd, Hud::Seek { .. } | Hud::Brightness(_) | Hud::Volume(_)))
    {
        let text = match hd {
            Hud::Seek { target_ms, delta_ms } => {
                let bed_cancel = st.player_one_hand_side().is_some()
                    && st.player.as_ref().is_some_and(|p| p.down.is_some() && matches!(p.drag, manga_core::player::Drag::Seek { .. }))
                    && delta_ms.abs() < 1_000;
                if bed_cancel {
                    format!("{}  ({})", fmt_ms(target_ms), st.tr("Cancel"))
                } else {
                    let sign = if delta_ms >= 0 { "+" } else { "−" };
                    format!("{}  ({}{}s)", fmt_ms(target_ms), sign, delta_ms.abs() / 1000)
                }
            }
            Hud::Brightness(v) => st.tr("Brightness  {percent}%").replace("{percent}", &((v * 100.0).round() as i32).to_string()),
            Hud::Volume(v) => st.tr("Volume  {percent}%").replace("{percent}", &((v * 100.0).round() as i32).to_string()),
            Hud::Speed(v) => {
                let speed = manga_core::ui::speed_label(v);
                st.tr("{speed} speed").replace("{speed}", st.tr(&speed))
            }
            Hud::Upscaler(name) => st.tr("Upscaler: {name}").replace("{name}", name),
            Hud::Smooth(0) => st.tr("Smooth motion: Off").to_string(),
            Hud::Smooth(n) => st.tr("Smooth motion: {n}x").replace("{n}", &n.to_string()),
        };
        let tw = r.measure(&text, 16.0 * d, w, Weight::Bold) + 32.0 * d;
        let hr = Rect::new((w - tw) * 0.5, h * 0.22, tw, 44.0 * d);
        batch.rect(hr, pill_fill, if modern { 22.0 * d } else { 0.0 });
        r.text(gl, batch, &text, hr.x + 16.0 * d, hr.y + 29.0 * d, 16.0 * d, tw, pill_ink, Weight::Bold);
    }

    if let Some(text) = note {
        let room = w * 0.9;
        let tw = (r.measure(text, 15.0 * d, room, Weight::Bold) + 32.0 * d).min(room);
        let nr = st.player_note_rect(tw);
        batch.rect(nr, pill_fill, if modern { 20.0 * d } else { 0.0 });
        r.text(gl, batch, text, nr.x + 16.0 * d, nr.y + 26.0 * d, 15.0 * d, tw - 24.0 * d, pill_ink, Weight::Bold);
    }
}

fn draw_player_error_card(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, err: &str, modern: bool) {
    let d = st.density;
    let pad = st.player_error_pad();
    let reason = capitalised(err);
    let inner_w = ((st.width - 32.0 * d).min(320.0 * d) - 2.0 * pad).max(1.0);
    let reason_lines = wrap_lines(r, &reason, 12.5 * d, inner_w, manga_core::ui::PLAYER_ERROR_LINES_MAX, Weight::Regular);
    st.note_player_error_lines(reason_lines.len().max(1));
    let c = st.player_error_rect();
    let (bx, by, bw) = (c.x, c.y, c.w);
    let rpal = crate::media_draw::media_pal(st);
    let card = if modern { Rgba::hex(rpal.glass).with_alpha(0.92) } else { Rgba::hex(crate::palette::CLASSIC_DESK.card) };
    batch.rect(c, card, if modern { 24.0 * d } else { 0.0 });
    if !modern {
        batch.outline(c, Rgba::hex(crate::palette::CLASSIC_DESK.div), 0.0, d);
    }
    let head_ink = Rgba::hex(if modern { crate::palette::READER_INK } else { 0xF5F5F5 });
    let err_ink = Rgba::hex(if modern { rpal.error_text } else { 0xFF4444 });
    r.text(gl, batch, st.tr("Can't play this video"), bx + pad, by + pad + 12.0 * d, 15.0 * d, bw - 2.0 * pad, head_ink, Weight::Bold);
    for (i, line) in reason_lines.iter().enumerate() {
        r.text(gl, batch, line, bx + pad, by + pad + (38.0 + manga_core::ui::PLAYER_ERROR_LINE_DP * i as f32) * d, 12.5 * d, bw - 2.0 * pad, err_ink, Weight::Regular);
    }
    let b = st.player_error_button_rect();
    let label = st.player_error_words().1;
    if modern {
        batch.rect(b, glass::ctl_fill(rpal), 22.0 * d);
    } else {
        batch.rect(b, Rgba::hex(0x242424), 0.0);
        batch.outline(b, Rgba::hex(crate::palette::CLASSIC_DESK.row_div), 0.0, d);
    }
    draw_centered_text(gl, r, batch, &label, b.x, b.w, b.y + b.h * 0.5 + 5.0 * d, 14.0 * d, b.w - 16.0 * d, Rgba::hex(crate::media_draw::media_pal(st).accent), Weight::Bold);
}

/// The player's settings as the glass panel that grows out of the button that opened it (Modern
/// with Frosted glass on); the lists inside cross-fade.
fn draw_player_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, manga_core::ui::PanelKind::PlayerSettings) else { return };
    let from = batch.len();
    if let Some(p) = st.player.as_ref().filter(|p| p.drawer_open) {
        let mut q = p.current_video().map(|v| v.title.clone()).unwrap_or_else(|| "Server".into());
        if st.player_narrow_bar() {
            q = q.split_whitespace().next().unwrap_or("Server").to_string();
        }
        crate::grow::flat_lenses(|| crate::media_draw::draw_player_drawer(gl, r, batch, st, &q, true));
    }
    crate::grow::finish(batch, st, &view, from, crate::grow::Frame { pal: crate::media_draw::media_pal(st), fill: Fill::Solid, under: 0 });
}
