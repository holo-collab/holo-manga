//! CPU YUV->RGBA playback backend for `holo-player` when no `wgpu` host is present
//! (e.g. legacy Android Adreno 5xx devices using the direct native OpenGL ES 3.0 UI renderer).
//!
//! Reuses `HoloSession` (FFmpeg demux, MediaCodec/SW decode, `rav1d` AV1, audio clock, seek,
//! tracks, subtitles), converts decoded YUV420P/NV12/10-bit frames with fixed-point integer math
//! into pooled RGBA8 buffers, alpha-composites active subtitles, and publishes `Frame { rgba, texture: None }`
//! directly into `PagePass::video_frame` -> `gpu_gl::write_frame`.

use crate::engine::{Ctl, Frame, In, Note, Options, OutputStage, Shared, SubOverlayFrame, init_rtx_only};
use crate::ff::{FfAttachment, FfEvent, FfLibrary};
use crate::holo_session::{DecodedVideo, DemuxMeta, HoloSession, SubStore, fnv1a_bytes};
use crate::holo_wgpu_backend::{clock_monotonic_ns, unpremultiply_rgba};
use crate::libass_win::{LibassWin, composite_bitmap_cues};
use holo_media::ass_render::AssCompositor;
use std::sync::{Arc, Mutex};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

struct SwSubRenderer {
    libass: Option<LibassWin>,
    compositor: AssCompositor,
    bitmap_buf: Vec<u8>,
    sub_rgba: Vec<u8>,
    sub_size: (u32, u32),
    libass_track_key: Option<(bool, i32, u64)>,
    libass_chunks_fed: usize,
    last_libass_eval: Option<((bool, i32, u64), usize, (u32, u32), i64)>,
    last_sub_key: (u32, u32, u64),
    last_render: Instant,
}

impl SwSubRenderer {
    fn new(scale_pct: u32) -> Self {
        let mut libass = LibassWin::new();
        if let Some(la) = libass.as_mut() {
            la.set_scale_pct(scale_pct);
        }
        Self {
            libass,
            compositor: AssCompositor::new(),
            bitmap_buf: Vec::new(),
            sub_rgba: Vec::new(),
            sub_size: (0, 0),
            libass_track_key: None,
            libass_chunks_fed: 0,
            last_libass_eval: None,
            last_sub_key: (0, 0, 0),
            last_render: Instant::now() - Duration::from_secs(1),
        }
    }

    fn set_scale_pct(&mut self, scale_pct: u32) {
        if let Some(la) = self.libass.as_mut() {
            la.set_scale_pct(scale_pct);
        }
    }

    fn load_embedded_fonts(&mut self, attachments: Vec<FfAttachment>) {
        if let Some(la) = self.libass.as_mut() {
            la.reset_fonts();
            for att in &attachments {
                la.add_font(&att.name, &att.data);
            }
            if !attachments.is_empty() {
                la.finish_fonts();
            }
        }
        for att in attachments {
            self.compositor.add_embedded_font(&att.name, att.data);
        }
    }

    fn clear(&mut self) -> bool {
        if self.last_sub_key != (0, 0, 0) {
            self.last_sub_key = (0, 0, 0);
            self.sub_size = (0, 0);
            self.sub_rgba.clear();
            true
        } else {
            false
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update(
        &mut self,
        subs_store: &Mutex<SubStore>,
        sub_time_ms: i64,
        video_size: (u32, u32),
        has_ext_sub: bool,
        subs_on: bool,
        selected_sub_id: i32,
        scale_pct: u32,
        force: bool,
    ) -> bool {
        if !force && self.last_render.elapsed() < Duration::from_millis(24) {
            return false;
        }
        self.last_render = Instant::now();
        let store = subs_store.lock().unwrap();

        if !has_ext_sub && subs_on && selected_sub_id > 0 && store.is_bitmap_track.contains(&selected_sub_id) {
            let (rw, rh) = (video_size.0.clamp(320, 1280), video_size.1.clamp(180, 720));
            if let Some(cues) = store.bitmaps.get(&selected_sub_id)
                && composite_bitmap_cues(cues, sub_time_ms, rw, rh, &mut self.bitmap_buf)
            {
                let key = (rw, rh, fnv1a_bytes(&self.bitmap_buf));
                if key != self.last_sub_key {
                    self.sub_rgba.clear();
                    self.sub_rgba.extend_from_slice(&self.bitmap_buf);
                    self.sub_size = (rw, rh);
                    self.last_sub_key = key;
                    return true;
                }
                return false;
            }
            return self.clear();
        }

        if let Some(la) = self.libass.as_mut() {
            let active_key = if has_ext_sub {
                store.ext_raw.as_ref().map(|(g, _)| (true, 0, *g))
            } else if subs_on && selected_sub_id > 0 {
                Some((false, selected_sub_id, 0))
            } else {
                None
            };
            if active_key != self.libass_track_key {
                self.libass_track_key = active_key;
                self.libass_chunks_fed = 0;
                self.last_libass_eval = None;
                match active_key {
                    Some((true, _, _)) => {
                        if let Some((_, ref txt)) = store.ext_raw {
                            la.set_memory_script(txt);
                        } else {
                            la.clear_track();
                        }
                    }
                    Some((false, sid, _)) => {
                        let hdr = store.raw_headers.get(&sid).map(|v| v.as_slice()).unwrap_or(&[]);
                        la.set_codec_private(hdr);
                    }
                    None => la.clear_track(),
                }
            }
            if let Some((false, sid, _)) = active_key
                && let Some(chunks) = store.raw_chunks.get(&sid)
            {
                if self.libass_chunks_fed > chunks.len() {
                    la.flush_events();
                    self.libass_chunks_fed = 0;
                    self.last_libass_eval = None;
                }
                for &(pts, dur, is_ass, ref data) in &chunks[self.libass_chunks_fed..] {
                    la.process_chunk(data, pts, dur, is_ass);
                }
                self.libass_chunks_fed = chunks.len();
            }
            if let Some(key) = active_key {
                if !la.needs_forced_redraw()
                    && let Some((lk, lf, lsz, prev_ms)) = self.last_libass_eval
                    && lk == key
                    && lf == self.libass_chunks_fed
                    && lsz == video_size
                    && store.can_skip_libass_eval(key, prev_ms, sub_time_ms)
                {
                    self.last_libass_eval = Some((key, self.libass_chunks_fed, video_size, sub_time_ms));
                    return false;
                }
                self.last_libass_eval = Some((key, self.libass_chunks_fed, video_size, sub_time_ms));
                let (fw, fh) = (video_size.0.clamp(320, 1920), video_size.1.clamp(180, 1080));
                return match la.render(sub_time_ms, fw, fh, video_size.0, video_size.1) {
                    Some((sw, sh, rgba, changed)) if sw > 0 && sh > 0 => {
                        if changed || self.last_sub_key == (0, 0, 0) {
                            self.sub_rgba.clear();
                            self.sub_rgba.extend_from_slice(rgba);
                            self.sub_size = (sw, sh);
                            self.last_sub_key = (sw, sh, self.last_sub_key.2.wrapping_add(1).max(1));
                            true
                        } else {
                            false
                        }
                    }
                    _ => self.clear(),
                };
            }
            return self.clear();
        }

        let doc_opt = if has_ext_sub {
            store.ext.as_ref()
        } else if subs_on && selected_sub_id > 0 {
            store.docs.get(&selected_sub_id)
        } else {
            None
        };
        if let Some(doc) = doc_opt {
            match self.compositor.render(doc, sub_time_ms, 0, video_size.0, video_size.1, scale_pct) {
                Some((sw, sh, rgba, changed)) if sw > 0 && sh > 0 => {
                    if changed || self.last_sub_key == (0, 0, 0) {
                        self.sub_rgba.clear();
                        self.sub_rgba.extend_from_slice(rgba);
                        self.sub_size = (sw, sh);
                        self.last_sub_key = (sw, sh, fnv1a_bytes(rgba));
                        true
                    } else {
                        false
                    }
                }
                _ => self.clear(),
            }
        } else {
            self.clear()
        }
    }

    fn has_active(&self) -> bool {
        self.sub_size.0 > 0 && self.sub_size.1 > 0 && !self.sub_rgba.is_empty()
    }

    #[allow(clippy::too_many_arguments)]
    fn update_overlay(
        &mut self,
        subs_store: &Mutex<SubStore>,
        sub_time_ms: i64,
        video_size: (u32, u32),
        has_ext_sub: bool,
        subs_on: bool,
        selected_sub_id: i32,
        scale_pct: u32,
        force: bool,
    ) -> Option<Option<SubOverlayFrame>> {
        if !force && self.last_render.elapsed() < Duration::from_millis(24) {
            return None;
        }
        self.last_render = Instant::now();
        let store = subs_store.lock().unwrap();
        let clear_overlay = |last_key: &mut (u32, u32, u64)| -> Option<Option<SubOverlayFrame>> {
            if *last_key != (0, 0, 0) {
                *last_key = (0, 0, 0);
                Some(None)
            } else {
                None
            }
        };

        if !has_ext_sub && subs_on && selected_sub_id > 0 && store.is_bitmap_track.contains(&selected_sub_id) {
            if let Some(cues) = store.bitmaps.get(&selected_sub_id) {
                let mut active: Option<&crate::libass_win::BitmapSubCue> = None;
                for c in cues {
                    if c.start_ms <= sub_time_ms && sub_time_ms < c.end_ms {
                        active = Some(c);
                    }
                }
                if let Some(cue) = active
                    && !cue.rgba.is_empty()
                    && cue.w > 0
                    && cue.h > 0
                {
                    let sig = (cue.start_ms as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        ^ (cue.end_ms as u64).rotate_left(17)
                        ^ ((cue.x as u64) << 32)
                        ^ (cue.y as u64)
                        ^ ((cue.rgba.len() as u64).rotate_left(7));
                    let key = (cue.w, cue.h, sig.max(1));
                    if key != self.last_sub_key {
                        let cw = cue.canvas_w.max(cue.x.max(0) as u32 + cue.w).max(1) as f32;
                        let ch = cue.canvas_h.max(cue.y.max(0) as u32 + cue.h).max(1) as f32;
                        self.last_sub_key = key;
                        return Some(Some(SubOverlayFrame {
                            w: cue.w,
                            h: cue.h,
                            rgba: unpremultiply_rgba(&cue.rgba),
                            norm_rect: [
                                cue.x.max(0) as f32 / cw,
                                cue.y.max(0) as f32 / ch,
                                cue.w as f32 / cw,
                                cue.h as f32 / ch,
                            ],
                        }));
                    }
                    return None;
                }
            }
            return clear_overlay(&mut self.last_sub_key);
        }

        if let Some(la) = self.libass.as_mut() {
            let active_key = if has_ext_sub {
                store.ext_raw.as_ref().map(|(g, _)| (true, 0, *g))
            } else if subs_on && selected_sub_id > 0 {
                Some((false, selected_sub_id, 0))
            } else {
                None
            };
            if active_key != self.libass_track_key {
                self.libass_track_key = active_key;
                self.libass_chunks_fed = 0;
                self.last_libass_eval = None;
                match active_key {
                    Some((true, _, _)) => {
                        if let Some((_, ref txt)) = store.ext_raw {
                            la.set_memory_script(txt);
                        } else {
                            la.clear_track();
                        }
                    }
                    Some((false, sid, _)) => {
                        let hdr = store.raw_headers.get(&sid).map(|v| v.as_slice()).unwrap_or(&[]);
                        la.set_codec_private(hdr);
                    }
                    None => la.clear_track(),
                }
            }
            if let Some((false, sid, _)) = active_key
                && let Some(chunks) = store.raw_chunks.get(&sid)
            {
                if self.libass_chunks_fed > chunks.len() {
                    la.flush_events();
                    self.libass_chunks_fed = 0;
                    self.last_libass_eval = None;
                }
                for &(pts, dur, is_ass, ref data) in &chunks[self.libass_chunks_fed..] {
                    la.process_chunk(data, pts, dur, is_ass);
                }
                self.libass_chunks_fed = chunks.len();
            }
            if let Some(key) = active_key {
                if !la.needs_forced_redraw()
                    && let Some((lk, lf, lsz, prev_ms)) = self.last_libass_eval
                    && lk == key
                    && lf == self.libass_chunks_fed
                    && lsz == video_size
                    && store.can_skip_libass_eval(key, prev_ms, sub_time_ms)
                {
                    self.last_libass_eval = Some((key, self.libass_chunks_fed, video_size, sub_time_ms));
                    return None;
                }
                self.last_libass_eval = Some((key, self.libass_chunks_fed, video_size, sub_time_ms));
                let (fw, fh) = (video_size.0.clamp(320, 1920), video_size.1.clamp(180, 1080));
                return match la.render_cropped(sub_time_ms, fw, fh, video_size.0, video_size.1) {
                    Some((sx, sy, sw, sh, cw, ch, rgba, changed)) if sw > 0 && sh > 0 => {
                        if changed || self.last_sub_key == (0, 0, 0) {
                            self.last_sub_key = (sw, sh, self.last_sub_key.2.wrapping_add(1).max(1));
                            let cw_f = cw.max(1) as f32;
                            let ch_f = ch.max(1) as f32;
                            Some(Some(SubOverlayFrame {
                                w: sw,
                                h: sh,
                                rgba: unpremultiply_rgba(rgba),
                                norm_rect: [sx as f32 / cw_f, sy as f32 / ch_f, sw as f32 / cw_f, sh as f32 / ch_f],
                            }))
                        } else {
                            None
                        }
                    }
                    _ => clear_overlay(&mut self.last_sub_key),
                };
            }
            return clear_overlay(&mut self.last_sub_key);
        }

        let doc_opt = if has_ext_sub {
            store.ext.as_ref()
        } else if subs_on && selected_sub_id > 0 {
            store.docs.get(&selected_sub_id)
        } else {
            None
        };
        if let Some(doc) = doc_opt {
            match self.compositor.render(doc, sub_time_ms, 0, video_size.0, video_size.1, scale_pct) {
                Some((sw, sh, rgba, changed)) if sw > 0 && sh > 0 => {
                    if changed || self.last_sub_key == (0, 0, 0) {
                        self.last_sub_key = (sw, sh, fnv1a_bytes(rgba));
                        Some(Some(SubOverlayFrame {
                            w: sw,
                            h: sh,
                            rgba: rgba.to_vec(),
                            norm_rect: [0.0, 0.0, 1.0, 1.0],
                        }))
                    } else {
                        None
                    }
                }
                _ => clear_overlay(&mut self.last_sub_key),
            }
        } else {
            clear_overlay(&mut self.last_sub_key)
        }
    }

    fn overlay_onto(&self, dst: &mut [u8], dw: u32, dh: u32) {
        let (sw, sh) = self.sub_size;
        if sw == 0 || sh == 0 || self.sub_rgba.len() < (sw * sh * 4) as usize || dw == 0 || dh == 0 {
            return;
        }
        if sw == dw && sh == dh {
            for (d, s) in dst.chunks_exact_mut(4).zip(self.sub_rgba.chunks_exact(4)) {
                let sa = u32::from(s[3]);
                if sa == 0 {
                    continue;
                }
                let inv = 255 - sa;
                d[0] = ((u32::from(s[0]) * sa + u32::from(d[0]) * inv + 127) / 255) as u8;
                d[1] = ((u32::from(s[1]) * sa + u32::from(d[1]) * inv + 127) / 255) as u8;
                d[2] = ((u32::from(s[2]) * sa + u32::from(d[2]) * inv + 127) / 255) as u8;
            }
            return;
        }
        for y in 0..dh {
            let sy = ((u64::from(y) * u64::from(sh)) / u64::from(dh)) as usize;
            let srow = sy * sw as usize;
            let drow = y as usize * dw as usize;
            for x in 0..dw {
                let sx = ((u64::from(x) * u64::from(sw)) / u64::from(dw)) as usize;
                let si = (srow + sx) * 4;
                let sa = u32::from(self.sub_rgba[si + 3]);
                if sa == 0 {
                    continue;
                }
                let inv = 255 - sa;
                let di = (drow + x as usize) * 4;
                dst[di] = ((u32::from(self.sub_rgba[si]) * sa + u32::from(dst[di]) * inv + 127) / 255) as u8;
                dst[di + 1] = ((u32::from(self.sub_rgba[si + 1]) * sa + u32::from(dst[di + 1]) * inv + 127) / 255) as u8;
                dst[di + 2] = ((u32::from(self.sub_rgba[si + 2]) * sa + u32::from(dst[di + 2]) * inv + 127) / 255) as u8;
            }
        }
    }
}

/// Color-matrix fixed-point coefficients (`>> 10`): `(c_scale, y_off, rv, gu, gv, bu)`.
/// Matches `ff.rs` / `video_wgpu.rs`: `0 = BT.709`, `1 = BT.601`, `2 = BT.2020`.
#[inline]
fn yuv_coeffs(color_space: u8, full_range: bool) -> (i32, i32, i32, i32, i32, i32) {
    let (cy, y_off) = if full_range { (1024, 0) } else { (1192, 16) };
    match (color_space, full_range) {
        (1, true) => (cy, y_off, 1436, 352, 731, 1815),
        (1, false) => (cy, y_off, 1634, 401, 833, 2066),
        (2, true) => (cy, y_off, 1510, 169, 585, 1927),
        (2, false) => (cy, y_off, 1718, 192, 666, 2192),
        (_, true) => (cy, y_off, 1613, 192, 479, 1901),
        (_, false) => (cy, y_off, 1836, 218, 545, 2163),
    }
}

#[inline]
fn clamp_u8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

#[allow(clippy::too_many_arguments)]
fn convert_yuv_to_rgba(
    w: u32,
    h: u32,
    uv_w: u32,
    uv_h: u32,
    bpc: u8,
    color_space: u8,
    full_range: bool,
    semiplanar: bool,
    y_stride_px: i32,
    uv_stride_px: i32,
    y_plane: &[u8],
    u_plane: &[u8],
    v_plane: &[u8],
    out: &mut [u8],
) {
    let (cy, y_off, rv, gu, gv, bu) = yuv_coeffs(color_space, full_range);
    // Semiplanar 10-bit (P010LE) stores samples in the upper 10 bits of each u16 (6 zero LSBs).
    let shift = if bpc > 8 {
        i32::from(bpc - 8) + if semiplanar { 6 } else { 0 }
    } else {
        0
    };
    let is16 = bpc > 8;
    let ys = y_stride_px.max(w as i32) as usize;
    let uvs = uv_stride_px.max(uv_w as i32) as usize;
    let uv_row_stride = if semiplanar { uvs * 2 } else { uvs };
    let uw_max = uv_w.max(1) as usize - 1;
    let uh_max = uv_h.max(1) as usize - 1;
    let sx_div = (w.max(1) / uv_w.max(1)).max(1) as usize;
    let sy_div = (h.max(1) / uv_h.max(1)).max(1) as usize;

    let read_sample = |plane: &[u8], idx: usize| -> i32 {
        if is16 {
            let b = idx * 2;
            if b + 1 < plane.len() {
                (i32::from(u16::from_le_bytes([plane[b], plane[b + 1]]))) >> shift
            } else {
                0
            }
        } else {
            plane.get(idx).map_or(0, |&v| i32::from(v))
        }
    };

    for row in 0..h as usize {
        let cy_idx = (row / sy_div).min(uh_max);
        let y_row = row * ys;
        let uv_row = cy_idx * uv_row_stride;
        let dst_row = row * w as usize * 4;
        for col in 0..w as usize {
            let cx_idx = (col / sx_div).min(uw_max);
            let yv = (read_sample(y_plane, y_row + col) - y_off) * cy;
            let (u_raw, v_raw) = if semiplanar {
                let ui = uv_row + cx_idx * 2;
                (read_sample(u_plane, ui), read_sample(u_plane, ui + 1))
            } else {
                let ui = uv_row + cx_idx;
                (read_sample(u_plane, ui), read_sample(v_plane, ui))
            };
            let u = u_raw - 128;
            let v = v_raw - 128;
            let di = dst_row + col * 4;
            out[di] = clamp_u8((yv + rv * v + 512) >> 10);
            out[di + 1] = clamp_u8((yv - gu * u - gv * v + 512) >> 10);
            out[di + 2] = clamp_u8((yv + bu * u + 512) >> 10);
            out[di + 3] = 255;
        }
    }
}

pub(crate) fn run(
    mut opts: Options,
    rx: Receiver<In>,
    shared: Arc<Shared>,
    note: &dyn Fn(Note),
) -> Result<(), String> {
    let ff_lib = FfLibrary::load(opts.holo_ffmpeg_lib.as_deref())?;
    let rtx = init_rtx_only(opts.rtx.as_deref(), note);
    let mut stage = OutputStage::new(rtx, opts.frames);
    let mut session = HoloSession::spawn_demux("holo-sw-demux", &ff_lib, &opts, false)?;
    let mut sub_renderer = SwSubRenderer::new(session.parsed.sub_scale_pct);

    note(Note::Said(format!(
        "holo-player SW RGBA engine started ({})",
        ff_lib.version()
    )));

    let mut video_size = (0u32, 0u32);
    let mut backgrounded = false;
    let mut has_first_frame = false;
    let mut want_seek_preview = false;
    let mut base_rgba: Vec<u8> = Vec::new();
    let mut base_yuv: Option<Arc<crate::engine::YuvFrame>> = None;
    let mut base_size = (0u32, 0u32);
    let mut frame_seq = 0u64;
    let mut drawn_frame_seq = u64::MAX;
    let mut empty_since: Option<Instant> = None;
    let mut direct_overlay_active = false;
    let mut direct_overlay_info: (u32, u32, u32) = (0, 0, 0);
    let mut direct_sub_active = false;
    let mut ended_notified = false;
    let can_gpu_yuv = cfg!(target_os = "android") && opts.wgpu.is_none();

    let take_yuv_buf = |shared: &Shared, need: usize| -> Vec<u8> {
        let mut spare = shared.yuv_spare.lock().unwrap();
        let mut buf = spare.pop().unwrap_or_else(|| Vec::with_capacity(need));
        if buf.capacity() < need {
            buf.reserve(need - buf.capacity());
        }
        buf.clear();
        buf
    };
    let recycle_yuv = |shared: &Shared, yuv: Arc<crate::engine::YuvFrame>| {
        if let Ok(owned) = Arc::try_unwrap(yuv) {
            let mut spare = shared.yuv_spare.lock().unwrap();
            for buf in [owned.y, owned.u, owned.v] {
                if buf.capacity() > 0 && spare.len() < 12 {
                    spare.push(buf);
                }
            }
        }
    };

    let res = loop {
        let should_stop = session.drain_ctls(&rx, &mut opts, &mut stage, note, |sess, _opts, _stage, eff| {
            if eff.paused_changed == Some(true) {
                empty_since = None;
            }
            if eff.seeked {
                ended_notified = false;
                want_seek_preview = true;
                empty_since = None;
                sess.clock.set_buffering(!sess.paused);
            }
            if eff.audio_seeked {
                ended_notified = false;
                want_seek_preview = true;
                sess.clock.set_buffering(!sess.paused);
            }
            if let Some(bg) = eff.background {
                backgrounded = bg;
                if !bg {
                    sess.needs_redraw = true;
                }
            }
            if eff.sub_scale_changed {
                sub_renderer.set_scale_pct(sess.parsed.sub_scale_pct);
            }
            Ok::<(), String>(())
        })?;
        if should_stop {
            break Ok(());
        }

        while let Ok(m) = session.meta_rx.try_recv() {
            match m {
                DemuxMeta::Ready {
                    info,
                    audio,
                    subs,
                    attachments,
                    selected_audio,
                    selected_sub,
                } => {
                    session.dur_ms = info.dur_ms;
                    session.fps = info.fps;
                    shared.fps_bits.store((info.fps as f32).to_bits(), std::sync::atomic::Ordering::Relaxed);
                    if info.w > 0 && info.h > 0 {
                        video_size = (info.w, info.h);
                    }
                    note(Note::Said(format!(
                        "SW video ready: {}x{} codec={} hwaccel={}",
                        info.w, info.h, info.video_codec, info.hwaccel
                    )));
                    sub_renderer.load_embedded_fonts(attachments);
                    session.internal_audio_tracks = audio;
                    session.internal_sub_tracks = subs;
                    session.selected_audio_id = selected_audio;
                    session.selected_sub_id = if session.has_ext_sub {
                        0
                    } else if session.parsed.subs_on {
                        selected_sub
                    } else {
                        0
                    };
                    session.has_audio_stream = session.selected_audio_id > 0;
                    session.clock.set_has_audio(session.has_audio_stream);
                    session.emit_tracks(note);
                }
                DemuxMeta::AudioChanged(aid) => {
                    session.selected_audio_id = aid;
                    session.has_audio_stream = aid > 0;
                    session.clock.set_has_audio(session.has_audio_stream);
                }
            }
        }

        let (demux_eof, demux_err, mut next_pts_ms, q_empty, mut next_is_mc) = session.queue_status_ex();
        if let Some(err) = demux_err {
            break Err(err);
        }

        let buffering = if session.paused && has_first_frame && !want_seek_preview {
            empty_since = None;
            false
        } else if !has_first_frame {
            true
        } else if q_empty && !demux_eof {
            let started = *empty_since.get_or_insert_with(Instant::now);
            want_seek_preview || started.elapsed() >= Duration::from_millis(80)
        } else {
            empty_since = None;
            false
        };
        session.clock.set_buffering(buffering);

        let now_ms = session.clock.clock_ms();
        let pop_lead_ms = if next_is_mc { 12 } else { 4 };
        let should_pop = if backgrounded {
            false
        } else {
            match next_pts_ms {
                Some(pts) => !has_first_frame || want_seek_preview || (!session.paused && pts <= now_ms + pop_lead_ms),
                None => false,
            }
        };
        let popped = if should_pop {
            let mut q = session.pipe.queue.lock().unwrap();
            let mut chosen = q.frames.pop_front();
            if !session.paused && has_first_frame && !want_seek_preview {
                while let Some(next_f) = q.frames.front() {
                    if next_f.pts_ms() <= now_ms - 45 {
                        if let Some(old) = chosen.take() {
                            old.recycle(&session.pool);
                        }
                        chosen = q.frames.pop_front();
                    } else {
                        break;
                    }
                }
            }
            next_pts_ms = q.frames.front().map(DecodedVideo::pts_ms);
            next_is_mc = matches!(q.frames.front(), Some(DecodedVideo::MediaCodec { .. }));
            let rem_frames = q.frames.len();
            drop(q);
            if rem_frames <= 2 {
                session.pipe.cv.notify_all();
            }
            chosen
        } else {
            None
        };

        let mut fresh_frame = false;
        let mut frame_was_direct = false;
        if let Some(frame) = popped {
            let pts_ms = frame.pts_ms();
            let converted = match frame {
                DecodedVideo::MediaCodec { w, h, frame: hw_frame, .. } => {
                    if !has_first_frame || want_seek_preview || session.paused {
                        let _ = hw_frame.mediacodec_render(0);
                    } else {
                        let delta_media_ms = pts_ms - session.clock.clock_ms();
                        let delta_wall_ns =
                            ((delta_media_ms as f64 / f64::from(session.speed.max(0.25))) * 1_000_000.0).round() as i64;
                        if delta_wall_ns < -45_000_000 {
                            let _ = hw_frame.mediacodec_render(-1);
                        } else {
                            let offset_ns = delta_wall_ns.clamp(0, 120_000_000);
                            let render_ns = clock_monotonic_ns().saturating_add(offset_ns);
                            let _ = hw_frame.mediacodec_render(render_ns);
                        }
                    }
                    drop(hw_frame);
                    if w > 0 && h > 0 {
                        video_size = (w, h);
                    }
                    let eff_fps = if session.fps > 1.0 {
                        (session.fps * f64::from(session.speed.max(0.25))) as f32
                    } else {
                        0.0
                    };
                    let info_key = (video_size.0, video_size.1, eff_fps.to_bits());
                    if !direct_overlay_active || direct_overlay_info != info_key {
                        if !direct_overlay_active {
                            crate::engine::set_thread_qos(crate::engine::ThreadQos::DirectPacing);
                        }
                        direct_overlay_active = true;
                        direct_overlay_info = info_key;
                        note(Note::Said("SW backend zero-copy active: mediacodec-surface-zerocopy".into()));
                        note(Note::DirectOverlay { active: true, w: video_size.0, h: video_size.1, fps: eff_fps });
                    }
                    frame_was_direct = true;
                    true
                }
                DecodedVideo::Yuv {
                    w, h, uv_w, uv_h, bpc, color_space, full_range, semiplanar, y_stride_px, uv_stride_px, y, u, v, ..
                } => {
                    let ok = if w > 0 && h > 0 {
                        if can_gpu_yuv && bpc == 8 {
                            let ys = y_stride_px.max(w as i32) as usize;
                            let uvs = uv_stride_px.max(uv_w as i32) as usize;
                            let y_need = ys * h as usize;
                            let u_need = uvs * uv_h as usize * if semiplanar { 2 } else { 1 };
                            let v_need = if semiplanar { 0 } else { uvs * uv_h as usize };
                            if y.len() >= y_need && u.len() >= u_need && (semiplanar || v.len() >= v_need) {
                                if let Some(old) = base_yuv.take() {
                                    recycle_yuv(&shared, old);
                                }
                                let mut cy = take_yuv_buf(&shared, y_need);
                                cy.extend_from_slice(&y[..y_need]);
                                let mut cu = take_yuv_buf(&shared, u_need);
                                cu.extend_from_slice(&u[..u_need]);
                                let mut cv = if semiplanar { Vec::new() } else { take_yuv_buf(&shared, v_need) };
                                if !semiplanar {
                                    cv.extend_from_slice(&v[..v_need]);
                                }
                                base_yuv = Some(Arc::new(crate::engine::YuvFrame {
                                    w,
                                    h,
                                    uv_w,
                                    uv_h,
                                    y_stride: ys as u32,
                                    uv_stride: uvs as u32,
                                    color_space,
                                    full_range,
                                    semiplanar,
                                    y: cy,
                                    u: cu,
                                    v: cv,
                                }));
                                base_rgba.clear();
                                base_size = (w, h);
                                video_size = (w, h);
                                true
                            } else {
                                base_rgba.resize((w * h * 4) as usize, 255);
                                convert_yuv_to_rgba(w, h, uv_w, uv_h, bpc, color_space, full_range, semiplanar, y_stride_px, uv_stride_px, &y, &u, &v, &mut base_rgba);
                                base_yuv = None;
                                base_size = (w, h);
                                video_size = (w, h);
                                true
                            }
                        } else {
                            base_rgba.resize((w * h * 4) as usize, 255);
                            convert_yuv_to_rgba(w, h, uv_w, uv_h, bpc, color_space, full_range, semiplanar, y_stride_px, uv_stride_px, &y, &u, &v, &mut base_rgba);
                            base_yuv = None;
                            base_size = (w, h);
                            video_size = (w, h);
                            true
                        }
                    } else {
                        false
                    };
                    session.pool.put(y);
                    session.pool.put(u);
                    session.pool.put(v);
                    ok
                }
                #[cfg(not(target_arch = "arm"))]
                DecodedVideo::Av1 { frame: av1, .. } => {
                    let (w, h) = (av1.width(), av1.height());
                    let (uv_w, uv_h) = av1.uv_size();
                    if w > 0 && h > 0 && let Some((y, u, v, ys, uvs)) = av1.planes() {
                        base_rgba.resize((w * h * 4) as usize, 255);
                        let cs = if av1.is_bt2020() { 2 } else { 0 };
                        convert_yuv_to_rgba(w, h, uv_w, uv_h, av1.bpc(), cs, av1.is_full_range(), false, ys, uvs, y, u, v, &mut base_rgba);
                        base_yuv = None;
                        base_size = (w, h);
                        video_size = (w, h);
                        true
                    } else {
                        false
                    }
                }
                #[cfg(target_arch = "arm")]
                DecodedVideo::Av1 { .. } => false,
                DecodedVideo::D3D11 { frame: hw, .. }
                | DecodedVideo::Cuda { frame: hw, .. }
                | DecodedVideo::DmaBuf { frame: hw, .. }
                | DecodedVideo::IoSurface { frame: hw, .. } => match hw.copy_to_yuv(pts_ms, &session.pool) {
                    Ok(FfEvent::VideoYuv { w, h, uv_w, uv_h, bpc, color_space, full_range, semiplanar, y_stride_px, uv_stride_px, y, u, v, .. }) => {
                        base_rgba.resize((w * h * 4) as usize, 255);
                        convert_yuv_to_rgba(w, h, uv_w, uv_h, bpc, color_space, full_range, semiplanar, y_stride_px, uv_stride_px, &y, &u, &v, &mut base_rgba);
                        base_yuv = None;
                        base_size = (w, h);
                        video_size = (w, h);
                        session.pool.put(y);
                        session.pool.put(u);
                        session.pool.put(v);
                        true
                    }
                    _ => false,
                },
            };
            if converted {
                if !frame_was_direct && direct_overlay_active {
                    if direct_sub_active {
                        direct_sub_active = false;
                        note(Note::SubOverlay(None));
                    }
                    direct_overlay_active = false;
                    direct_overlay_info = (0, 0, 0);
                    crate::engine::set_thread_qos(crate::engine::ThreadQos::Pacing);
                    note(Note::DirectOverlay { active: false, w: 0, h: 0, fps: 0.0 });
                }
                if !has_first_frame || want_seek_preview {
                    has_first_frame = true;
                    want_seek_preview = false;
                    session.clock.set_buffering(false);
                    session.clock.snap_ms(pts_ms);
                }
                fresh_frame = true;
                frame_seq = frame_seq.wrapping_add(1);
            }
        }

        let sub_time_ms = session.clock.clock_ms() - session.parsed.sub_delay_ms;
        if direct_overlay_active && !backgrounded && has_first_frame && !want_seek_preview {
            if let Some(opt_sub) = sub_renderer.update_overlay(
                &session.subs_store,
                sub_time_ms,
                video_size,
                session.has_ext_sub,
                session.parsed.subs_on,
                session.selected_sub_id,
                session.parsed.sub_scale_pct,
                fresh_frame || session.needs_redraw,
            ) {
                direct_sub_active = opt_sub.is_some();
                note(Note::SubOverlay(opt_sub));
            }
            session.needs_redraw = false;
            drawn_frame_seq = frame_seq;
        }
        let sub_changed = !direct_overlay_active
            && base_size.0 > 0
            && !want_seek_preview
            && sub_renderer.update(
                &session.subs_store,
                sub_time_ms,
                base_size,
                session.has_ext_sub,
                session.parsed.subs_on,
                session.selected_sub_id,
                session.parsed.sub_scale_pct,
                fresh_frame || session.needs_redraw,
            );

        if !direct_overlay_active && !backgrounded && base_size.0 > 0 && (fresh_frame || session.needs_redraw || sub_changed || drawn_frame_seq != frame_seq) {
            if !sub_renderer.has_active() && can_gpu_yuv {
                if let Some(yuv) = base_yuv.as_ref().map(Arc::clone) {
                    stage.publish(
                        &shared,
                        Frame { w: base_size.0, h: base_size.1, rgba: Vec::new(), hdr: false, texture: None, yuv: Some(yuv) },
                        note,
                    );
                    drawn_frame_seq = frame_seq;
                    session.needs_redraw = false;
                }
            } else {
                if base_rgba.is_empty() && let Some(ref by) = base_yuv {
                    base_rgba.resize((by.w * by.h * 4) as usize, 255);
                    convert_yuv_to_rgba(
                        by.w,
                        by.h,
                        by.uv_w,
                        by.uv_h,
                        8,
                        by.color_space,
                        by.full_range,
                        by.semiplanar,
                        by.y_stride as i32,
                        by.uv_stride as i32,
                        &by.y,
                        &by.u,
                        &by.v,
                        &mut base_rgba,
                    );
                }
                if !base_rgba.is_empty() {
                    let need = base_rgba.len();
                    let mut out = shared.spare.lock().unwrap().pop().unwrap_or_else(|| Vec::with_capacity(need));
                    out.resize(need, 255);
                    out.copy_from_slice(&base_rgba);
                    sub_renderer.overlay_onto(&mut out, base_size.0, base_size.1);
                    stage.publish(
                        &shared,
                        Frame { w: base_size.0, h: base_size.1, rgba: out, hdr: false, texture: None, yuv: None },
                        note,
                    );
                    drawn_frame_seq = frame_seq;
                    session.needs_redraw = false;
                }
            }
        }

        session.notify_state(buffering, video_size, note);

        if session.is_eof_drained(demux_eof, q_empty) {
            if !ended_notified {
                ended_notified = true;
                session.paused = true;
                session.clock.set_paused(true);
                note(Note::Ended);
            }
        } else {
            ended_notified = false;
        }

        if backgrounded || (session.paused && !session.needs_redraw && !want_seek_preview && has_first_frame) {
            if let Ok(In::Ctl(c)) = rx.recv() {
                if matches!(c, Ctl::Stop) {
                    break Ok(());
                }
                session.pending_ctl = Some(c);
            }
            continue;
        }
        let wait_ms = if let Some(pts) = next_pts_ms && !session.paused && !buffering {
            let lead_ms = if next_is_mc { 12 } else { 3 };
            let media_delta = pts - session.clock.clock_ms() - lead_ms;
            let wall_ms = (media_delta as f64 / f64::from(session.speed.max(0.25))).round() as i64;
            wall_ms.clamp(1, 100) as u64
        } else if q_empty && !demux_eof && !session.paused {
            if has_first_frame && (direct_overlay_active || opts.android_surface.is_some()) {
                let eff_fps = if session.fps > 1.0 {
                    (session.fps * f64::from(session.speed.max(0.25))).max(1.0)
                } else {
                    24.0
                };
                ((1000.0 / eff_fps) * 0.4).round().clamp(8.0, 20.0) as u64
            } else {
                3
            }
        } else {
            25
        };
        if let Ok(In::Ctl(c)) = rx.recv_timeout(Duration::from_millis(wait_ms)) {
            if matches!(c, Ctl::Stop) {
                break Ok(());
            }
            session.pending_ctl = Some(c);
        }
    };

    if direct_overlay_active {
        if direct_sub_active {
            note(Note::SubOverlay(None));
        }
        note(Note::DirectOverlay { active: false, w: 0, h: 0, fps: 0.0 });
    }
    session.pipe.abort_all();
    session.finish_shutdown();
    stage.release_rtx();
    res
}
