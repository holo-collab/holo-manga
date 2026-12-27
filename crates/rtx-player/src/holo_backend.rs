//! Windows/Desktop OpenGL playback engine backed by `holo-player` (`holo-media`, `holo-video-gl`,
//! `holo-av1`), slim LGPL `holo-ffmpeg.dll`, and native Windows WASAPI audio.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

#[cfg(target_arch = "arm")]
pub use crate::holo_session::{Av1Decoder, Av1Frame};
pub use crate::holo_session::DecodedVideo;

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use crate::engine::{Ctl, GlContext, In, Note, Options, OutputStage, Shared, VideoDisplay, init_rtx_and_gl, letterbox};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use crate::ff::{BufferPool, FfD3D11Blitter, FfEvent, FfHwFrame, FfLibrary};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use crate::holo_session::{DemuxMeta, HoloSession, fnv1a_bytes};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use crate::wgl_dx::{WglDxInterop, WglDxProcs};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use glow::HasContext;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use holo_media::ass_render::AssCompositor;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use holo_video_gl::anime4k::{Anime4k, Source};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use holo_video_gl::smooth::Smooth;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use holo_video_gl::video_pass::VideoPass;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use std::sync::Arc;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use std::sync::atomic::Ordering;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use std::sync::mpsc::Receiver;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use std::time::{Duration, Instant};

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
impl DecodedVideo {
    pub fn upload_yuv_to(&self, pass: &mut VideoPass, gl: &glow::Context) -> bool {
        match self {
            DecodedVideo::Yuv {
                w,
                h,
                uv_w,
                uv_h,
                bpc,
                bt2020,
                full_range,
                semiplanar,
                y_stride_px,
                uv_stride_px,
                y,
                u,
                v,
                ..
            } => {
                if *semiplanar {
                    pass.upload_nv12_p010(
                        gl,
                        (*w, *h),
                        (*uv_w, *uv_h),
                        *bpc,
                        *y_stride_px,
                        *uv_stride_px,
                        y,
                        u,
                        *bt2020,
                        *full_range,
                    );
                } else {
                    pass.upload_yuv_planes(
                        gl,
                        (*w, *h),
                        (*uv_w, *uv_h),
                        *bpc,
                        *y_stride_px,
                        *uv_stride_px,
                        y,
                        u,
                        v,
                        *bt2020,
                        *full_range,
                        None,
                        (0, 0.0),
                    );
                }
                true
            }
            DecodedVideo::Av1 { frame, .. } => {
                let Some((y, u, v, ys, uvs)) = frame.planes() else {
                    return false;
                };
                pass.upload_yuv_planes(
                    gl,
                    (frame.width(), frame.height()),
                    frame.uv_size(),
                    frame.bpc(),
                    ys,
                    uvs,
                    y,
                    u,
                    v,
                    frame.is_bt2020(),
                    frame.is_full_range(),
                    frame.cdef_meta(),
                    frame.grain(),
                );
                true
            }
            DecodedVideo::D3D11 { .. } | DecodedVideo::Cuda { .. } | DecodedVideo::DmaBuf { .. } | DecodedVideo::IoSurface { .. } | DecodedVideo::MediaCodec { .. } => false,
        }
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn upload_gl_hw_fallback_yuv(
    video_pass: &mut VideoPass,
    gl: &glow::Context,
    hw_frame: FfHwFrame,
    pts_ms: i64,
    pool: &BufferPool,
) -> bool {
    match hw_frame.copy_to_yuv(pts_ms, pool) {
        Ok(FfEvent::VideoYuv {
            w,
            h,
            uv_w,
            uv_h,
            bpc,
            bt2020,
            full_range,
            semiplanar,
            y_stride_px,
            uv_stride_px,
            y,
            u,
            v,
            ..
        }) => {
            if semiplanar {
                video_pass.upload_nv12_p010(gl, (w, h), (uv_w, uv_h), bpc, y_stride_px, uv_stride_px, &y, &u, bt2020, full_range);
            } else {
                video_pass.upload_yuv_planes(gl, (w, h), (uv_w, uv_h), bpc, y_stride_px, uv_stride_px, &y, &u, &v, bt2020, full_range, None, (0, 0.0));
            }
            pool.put(y);
            pool.put(u);
            pool.put(v);
            true
        }
        Ok(_) => false,
        Err(e) => {
            log::warn!("{e}");
            false
        }
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
struct ScratchTex {
    tex: glow::Texture,
    fbo: glow::Framebuffer,
    w: u32,
    h: u32,
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
impl ScratchTex {
    unsafe fn ensure<'a>(slot: &'a mut Option<Self>, gl: &glow::Context, w: u32, h: u32) -> Result<&'a Self, String> {
        let needs = slot.as_ref().is_none_or(|s| s.w != w || s.h != h);
        if needs {
            if let Some(old) = slot.take() {
                unsafe { old.delete(gl) };
            }
            unsafe {
                let tex = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w as i32,
                    h as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.bind_texture(glow::TEXTURE_2D, None);
                let fbo = gl.create_framebuffer()?;
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                *slot = Some(Self { tex, fbo, w, h });
            }
        }
        Ok(slot.as_ref().unwrap())
    }

    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.tex);
        }
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub(crate) fn run(
    mut opts: Options,
    rx: Receiver<In>,
    shared: Arc<Shared>,
    note: &dyn Fn(Note),
) -> Result<(), String> {
    let (display, _ctx, gl, rtx): (Box<VideoDisplay>, GlContext, glow::Context, _) =
        init_rtx_and_gl(&opts.host, opts.rtx.as_deref(), note)?;
    let ff_lib = FfLibrary::load(opts.holo_ffmpeg_lib.as_deref())?;
    note(Note::Said(format!("holo-player engine started ({})", ff_lib.version())));

    let mut stage = OutputStage::new(rtx, opts.frames);
    let mut video_pass = VideoPass::new(&gl);
    let mut compositor = AssCompositor::new();
    let mut anime4k: Option<Anime4k> = None;
    let mut anime4k_failed = false;
    let mut smooth: Option<Smooth> = None;
    let mut smooth_failed = false;
    let mut rgb_scratch: Option<ScratchTex> = None;
    let mut smooth_scratch: Option<ScratchTex> = None;

    let mut wgl_interop: Option<WglDxInterop> = WglDxProcs::probe(&display).and_then(|p| WglDxInterop::new(&gl, p).ok());
    let mut d3d11_blitter: Option<FfD3D11Blitter> = None;
    let mut zero_copy_rgba_ready = false;

    let mut session = HoloSession::spawn_demux("holo-demux", &ff_lib, &opts, wgl_interop.is_some())?;

    let mut video_size = (0u32, 0u32);
    let mut buffering = true;
    let mut has_first_frame = false;
    let mut have_uploaded_frame = false;
    let mut frame_seq = 0u64;
    let mut drawn_frame_seq = u64::MAX;
    let mut last_sub_key: (u32, u32, u64) = (0, 0, 0);
    let start_wall = Instant::now();

    let mut ended_notified = false;
    let res = loop {
        // 1. Drain control commands from app in strict FIFO order.
        let should_stop = session.drain_ctls(&rx, &mut opts, &mut stage, note, |sess, opts, stage, eff| {
            if eff.seeked {
                ended_notified = false;
                if let Some(sm) = smooth.as_mut() {
                    sm.reset();
                }
                buffering = true;
                sess.clock.set_buffering(true);
            }
            if eff.refit {
                stage.fit(&gl, opts, video_size, note)?;
            }
            Ok::<(), String>(())
        })?;
        if should_stop {
            break Ok(());
        }

        // 2. Receive stream metadata / track updates from demuxer.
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
                    log::info!(
                        "holo-player stream ready: {}x{} codec={} av1_sw={} hwaccel={} zero_copy_probe={}",
                        info.w,
                        info.h,
                        info.video_codec,
                        info.video_is_av1,
                        info.hwaccel,
                        info.hwaccel && session.zero_copy_flag.load(Ordering::Acquire)
                    );
                    if info.w > 0 && info.h > 0 {
                        video_size = (info.w, info.h);
                        stage.fit(&gl, &mut opts, video_size, note)?;
                    }
                    for att in attachments {
                        compositor.add_embedded_font(&att.name, att.data);
                    }
                    session.internal_audio_tracks = audio;
                    session.internal_sub_tracks = subs;
                    session.selected_audio_id = selected_audio;
                    session.selected_sub_id = if session.parsed.subs_on { selected_sub } else { 0 };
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

        // 3. Check demuxer errors or queue status.
        let (demux_eof, demux_err, mut next_pts_ms, q_empty) = session.queue_status();
        if let Some(err) = demux_err {
            break Err(err);
        }

        if !has_first_frame {
            buffering = true;
        } else if q_empty && !demux_eof {
            buffering = true;
        } else if !q_empty || demux_eof {
            buffering = false;
        }
        session.clock.set_buffering(buffering);

        // 4. Consume next video frame whose PTS has arrived.
        let now_ms = session.clock.clock_ms();
        let should_pop = match next_pts_ms {
            Some(pts) => !has_first_frame || pts <= now_ms + 4,
            None => false,
        };

        let popped = if should_pop {
            let mut q = session.pipe.queue.lock().unwrap();
            let f = q.frames.pop_front();
            next_pts_ms = q.frames.front().map(DecodedVideo::pts_ms);
            drop(q);
            session.pipe.cv.notify_all();
            f
        } else {
            None
        };

        let mut fresh_frame = false;
        if let Some(frame) = popped {
            let (fw, fh) = frame.dims();
            let frame_pts_ms = frame.pts_ms();
            if fw > 0 && fh > 0 {
                if video_size != (fw, fh) {
                    video_size = (fw, fh);
                    stage.fit(&gl, &mut opts, video_size, note)?;
                }
                let uploaded = match frame {
                    DecodedVideo::Cuda { frame: hw_frame, .. }
                    | DecodedVideo::DmaBuf { frame: hw_frame, .. }
                    | DecodedVideo::IoSurface { frame: hw_frame, .. }
                    | DecodedVideo::MediaCodec { frame: hw_frame, .. } => {
                        session.zero_copy_flag.store(false, Ordering::Release);
                        zero_copy_rgba_ready = false;
                        upload_gl_hw_fallback_yuv(&mut video_pass, &gl, hw_frame, frame_pts_ms, &session.pool)
                    }
                    DecodedVideo::D3D11 {
                        w,
                        h,
                        bt2020,
                        full_range,
                        frame: hw_frame,
                        ..
                    } => {
                        let mut interop_ok = false;
                        if let Some(interop) = wgl_interop.as_mut() {
                            if d3d11_blitter.is_none() {
                                d3d11_blitter = FfD3D11Blitter::new(&ff_lib).ok();
                            }
                            if let Some(blitter) = d3d11_blitter.as_mut() {
                                interop.prepare_for_size(w, h);
                                match blitter.blit(&hw_frame, bt2020, full_range) {
                                    Ok((dev, tex, bw, bh)) => {
                                        let rgb = unsafe { ScratchTex::ensure(&mut rgb_scratch, &gl, bw, bh)? };
                                        let draw_res = interop.with_locked_texture(&gl, dev, tex, bw, bh, |gl_tex| {
                                            unsafe {
                                                gl.disable(glow::CULL_FACE);
                                                gl.disable(glow::DEPTH_TEST);
                                                gl.disable(glow::SCISSOR_TEST);
                                                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(rgb.fbo));
                                            }
                                            video_pass.draw_rgba_tex(&gl, gl_tex, (0.0, bh as f32, bw as f32, -(bh as f32)), (bw, bh));
                                            unsafe {
                                                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                                            }
                                        });
                                        if let Err(e) = draw_res {
                                            log::warn!("WGL_NV_DX_interop2 draw failed ({e}), falling back to d3d11va-copy");
                                        } else {
                                            zero_copy_rgba_ready = true;
                                            interop_ok = true;
                                        }
                                    }
                                    Err(e) => {
                                        log::warn!("D3D11 VideoProcessorBlt failed ({e}), falling back to d3d11va-copy");
                                    }
                                }
                            }
                        }
                        if interop_ok {
                            true
                        } else {
                            // Runtime fallback to d3d11va-copy + pooled PBO upload (order: WGL first, D3D11 second).
                            session.zero_copy_flag.store(false, Ordering::Release);
                            if let Some(wgl) = wgl_interop.take() {
                                wgl.delete(&gl);
                            }
                            drop(d3d11_blitter.take());
                            zero_copy_rgba_ready = false;
                            upload_gl_hw_fallback_yuv(&mut video_pass, &gl, hw_frame, frame_pts_ms, &session.pool)
                        }
                    }
                    other => {
                        zero_copy_rgba_ready = false;
                        let ok = other.upload_yuv_to(&mut video_pass, &gl);
                        other.recycle(&session.pool);
                        ok
                    }
                };
                if uploaded {
                    if !has_first_frame {
                        has_first_frame = true;
                        buffering = false;
                        session.clock.set_buffering(false);
                        session.clock.snap_ms(frame_pts_ms);
                    }
                    have_uploaded_frame = true;
                    fresh_frame = true;
                    frame_seq = frame_seq.wrapping_add(1);
                }
            } else {
                frame.recycle(&session.pool);
            }
        }

        // 5. Render video + upscaler + smooth motion + subtitles into Target -> OutputStage -> Note::Frame.
        let use_smooth = session.parsed.smooth && !smooth_failed && stage.frames.is_none();
        let wall_ms = start_wall.elapsed().as_secs_f64() * 1000.0;
        let smooth_tick = !session.paused && use_smooth && smooth.as_ref().is_some_and(|s| s.moving(wall_ms));

        if stage.target_info().is_none() && video_size.0 > 0 && video_size.1 > 0 {
            stage.fit(&gl, &mut opts, video_size, note)?;
        }

        // Check whether subtitle raster changed at current timestamp.
        let sub_time_ms = session.clock.clock_ms();
        let sub_changed = {
            let store = session.subs_store.lock().unwrap();
            let doc_opt = if session.has_ext_sub {
                store.ext.as_ref()
            } else if session.parsed.subs_on && session.selected_sub_id > 0 {
                store.docs.get(&session.selected_sub_id)
            } else {
                None
            };
            let clear_sub = |vp: &mut VideoPass, key: &mut (u32, u32, u64)| {
                vp.clear_subtitle();
                let c = *key != (0, 0, 0);
                *key = (0, 0, 0);
                c
            };
            if let (Some(doc), true) = (doc_opt, have_uploaded_frame) {
                match compositor.render(doc, sub_time_ms, 0, video_size.0, video_size.1, 100) {
                    Some((sw, sh, rgba, changed)) if sw > 0 && sh > 0 => {
                        let key = (sw, sh, fnv1a_bytes(rgba));
                        if changed || key != last_sub_key {
                            video_pass.upload_subtitle(&gl, sw, sh, rgba);
                            last_sub_key = key;
                            true
                        } else {
                            false
                        }
                    }
                    _ => clear_sub(&mut video_pass, &mut last_sub_key),
                }
            } else {
                clear_sub(&mut video_pass, &mut last_sub_key)
            }
        };

        if have_uploaded_frame && (fresh_frame || session.needs_redraw || sub_changed || smooth_tick || drawn_frame_seq != frame_seq) {
            if let Some((t_fbo, tw, th)) = stage.target_info() {
                let begin = Instant::now();
                stage.check_chain(note);
                let (vw, vh) = video_size;
                let (lx, ly, lw, lh) = letterbox(vw, vh, tw as f32, th as f32);
                let flipped_rect = (lx, th as f32 - ly, lw, -lh);

                let use_anime4k = session.parsed.anime4k && !anime4k_failed && !opts.app_scales && stage.rtx.is_none();
                if use_anime4k && anime4k.is_none() {
                    match Anime4k::new(&gl) {
                        Ok(a) => anime4k = Some(a),
                        Err(e) => {
                            note(Note::Said(format!("Anime4K shaders unavailable ({e}), playing without Anime4K")));
                            anime4k_failed = true;
                        }
                    }
                }
                if use_smooth && smooth.is_none() {
                    match Smooth::new(&gl) {
                        Ok(mut s) => {
                            s.given_fps = (session.fps > 0.0).then_some(session.fps);
                            s.rate = 2;
                            smooth = Some(s);
                        }
                        Err(e) => {
                            note(Note::Said(format!("Smooth motion unavailable ({e}), playing without frame blending")));
                            smooth_failed = true;
                        }
                    }
                }

                unsafe {
                    gl.disable(glow::CULL_FACE);
                    gl.disable(glow::DEPTH_TEST);
                    gl.disable(glow::SCISSOR_TEST);
                }

                if use_anime4k || use_smooth {
                    let rgb = unsafe { ScratchTex::ensure(&mut rgb_scratch, &gl, vw, vh)? };
                    if !zero_copy_rgba_ready && (fresh_frame || !use_smooth) {
                        unsafe {
                            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(rgb.fbo));
                            gl.viewport(0, 0, vw as i32, vh as i32);
                            gl.clear_color(0.0, 0.0, 0.0, 1.0);
                            gl.clear(glow::COLOR_BUFFER_BIT);
                        }
                        video_pass.draw_yuv(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
                    }

                    if use_smooth && let Some(sm) = smooth.as_mut() {
                        sm.given_fps = (session.fps > 0.0).then_some(session.fps);
                        if fresh_frame {
                            if let Err(e) = sm.push(&gl, Source::Texture(rgb.tex), vw, vh, wall_ms) {
                                log::warn!("smooth push: {e}");
                            }
                        }
                        sm.advance(&gl, wall_ms);
                        if use_anime4k && let Some(a4k) = anime4k.as_mut() {
                            let sm_out = unsafe { ScratchTex::ensure(&mut smooth_scratch, &gl, vw, vh)? };
                            unsafe {
                                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(sm_out.fbo));
                                gl.viewport(0, 0, vw as i32, vh as i32);
                                gl.clear_color(0.0, 0.0, 0.0, 1.0);
                                gl.clear(glow::COLOR_BUFFER_BIT);
                            }
                            if sm.has_output() {
                                sm.draw(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh), wall_ms);
                            }
                            let _ = a4k.process(&gl, Source::Texture(sm_out.tex), vw, vh);
                            unsafe {
                                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                                gl.viewport(0, 0, tw as i32, th as i32);
                                gl.clear_color(0.0, 0.0, 0.0, 1.0);
                                gl.clear(glow::COLOR_BUFFER_BIT);
                            }
                            if a4k.has_output() {
                                a4k.draw(&gl, flipped_rect, (tw, th));
                            } else if zero_copy_rgba_ready {
                                video_pass.draw_rgba_tex(&gl, rgb.tex, flipped_rect, (tw, th));
                            } else {
                                video_pass.draw_yuv(&gl, flipped_rect, (tw, th));
                            }
                        } else {
                            unsafe {
                                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                                gl.viewport(0, 0, tw as i32, th as i32);
                                gl.clear_color(0.0, 0.0, 0.0, 1.0);
                                gl.clear(glow::COLOR_BUFFER_BIT);
                            }
                            if sm.has_output() {
                                sm.draw(&gl, flipped_rect, (tw, th), wall_ms);
                            } else if zero_copy_rgba_ready {
                                video_pass.draw_rgba_tex(&gl, rgb.tex, flipped_rect, (tw, th));
                            } else {
                                video_pass.draw_yuv(&gl, flipped_rect, (tw, th));
                            }
                        }
                    } else if use_anime4k && let Some(a4k) = anime4k.as_mut() {
                        if fresh_frame || !a4k.has_output() {
                            if let Err(e) = a4k.process(&gl, Source::Texture(rgb.tex), vw, vh) {
                                log::warn!("anime4k process: {e}");
                            }
                        }
                        unsafe {
                            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                            gl.viewport(0, 0, tw as i32, th as i32);
                            gl.clear_color(0.0, 0.0, 0.0, 1.0);
                            gl.clear(glow::COLOR_BUFFER_BIT);
                        }
                        if a4k.has_output() {
                            a4k.draw(&gl, flipped_rect, (tw, th));
                        } else if zero_copy_rgba_ready {
                            video_pass.draw_rgba_tex(&gl, rgb.tex, flipped_rect, (tw, th));
                        } else {
                            video_pass.draw_yuv(&gl, flipped_rect, (tw, th));
                        }
                    }
                } else {
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                        gl.viewport(0, 0, tw as i32, th as i32);
                        gl.clear_color(0.0, 0.0, 0.0, 1.0);
                        gl.clear(glow::COLOR_BUFFER_BIT);
                    }
                    if zero_copy_rgba_ready && let Some(rgb) = rgb_scratch.as_ref() {
                        video_pass.draw_rgba_tex(&gl, rgb.tex, flipped_rect, (tw, th));
                    } else {
                        video_pass.draw_yuv(&gl, flipped_rect, (tw, th));
                    }
                }

                // Draw active subtitle RGBA overlay into Target.
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                }
                video_pass.draw_subtitle(&gl, flipped_rect, (tw, th));
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                }

                stage.process_target(
                    &gl,
                    &shared,
                    begin,
                    fresh_frame,
                    &mut opts,
                    video_size,
                    session.fps,
                    f64::from(session.speed),
                    session.paused,
                    note,
                )?;
                stage.pace_and_record(session.pace, begin, note);
                drawn_frame_seq = frame_seq;
                session.needs_redraw = false;
            }
        }

        // 6. Emit State notifications cleanly (immediate on change, throttled 4x/sec for pos_ms).
        session.notify_state(buffering, video_size, note);

        // 7. End playback cleanly while keeping the thread parked at 0% CPU for instant replay.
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

        if session.paused && !session.needs_redraw && !smooth_tick && ended_notified {
            if let Ok(In::Ctl(c)) = rx.recv() {
                if matches!(c, Ctl::Stop) {
                    break Ok(());
                }
                session.pending_ctl = Some(c);
            }
            continue;
        }

        // 8. Sleep briefly until next frame PTS, control message, or smooth-motion tick.
        let wait_ms = if smooth_tick {
            session.pace.map_or(8, |p| p.as_millis().clamp(2, 16) as u64)
        } else if let Some(pts) = next_pts_ms && !session.paused && !buffering {
            let delta = pts - session.clock.clock_ms();
            delta.clamp(2, 16) as u64
        } else {
            16
        };
        if let Ok(In::Ctl(c)) = rx.recv_timeout(Duration::from_millis(wait_ms)) {
            if matches!(c, Ctl::Stop) {
                break Ok(());
            }
            session.pending_ctl = Some(c);
        }
    };

    session.finish_shutdown();

    // Shutdown order matters: unregister WGL handles before releasing the D3D11 device/blitter.
    if let Some(w) = wgl_interop.take() {
        w.delete(&gl);
    }
    drop(d3d11_blitter.take());

    unsafe {
        if let Some(s) = rgb_scratch.take() {
            s.delete(&gl);
        }
        if let Some(s) = smooth_scratch.take() {
            s.delete(&gl);
        }
    }
    if let Some(a) = anime4k.take() {
        a.delete(&gl);
    }
    if let Some(s) = smooth.take() {
        s.delete(&gl);
    }
    video_pass.delete(&gl);
    stage.release(&gl);

    res
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use holo_media::ass::SubtitleDoc;
    use holo_video_gl::video_pass::VideoPass;

    /// Runs `holo-video-gl` (`VideoPass`, `AssCompositor`, `Anime4k`, `Smooth`) on a real
    /// off-screen OpenGL context (if available on host) and verifies top-row-first orientation
    /// and ASS subtitle compositing with zero upside-down flip.
    #[test]
    fn desktop_gl_yuv_anime4k_smooth_and_ass_composite_upright() {
        use glutin::config::{ConfigSurfaceTypes, ConfigTemplateBuilder};
        use glutin::context::ContextAttributesBuilder;
        use glutin::prelude::*;

        let Ok(devs) = glutin::api::egl::device::Device::query_devices() else {
            return;
        };
        let Some(dev) = devs
            .filter(|d| !d.extensions().contains("EGL_MESA_device_software"))
            .next()
            .or_else(|| glutin::api::egl::device::Device::query_devices().ok().and_then(|mut it| it.next()))
        else {
            return;
        };
        let Ok(display) = (unsafe { glutin::api::egl::display::Display::with_device(&dev, None) }) else {
            return;
        };
        let template = ConfigTemplateBuilder::new().with_surface_type(ConfigSurfaceTypes::empty()).build();
        let Ok(mut configs) = (unsafe { display.find_configs(template) }) else {
            return;
        };
        let Some(config) = configs.next() else {
            return;
        };
        let Ok(ctx) = (unsafe { display.create_context(&config, &ContextAttributesBuilder::new().build(None)) }) else {
            return;
        };
        let Ok(_cur) = ctx.make_current_surfaceless() else {
            return;
        };
        let gl = unsafe { glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s)) };
        let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
        let version = unsafe { gl.get_parameter_string(glow::VERSION) };
        println!("GL test running on: {renderer} ({version})");

        // 256x128 YUV420P frame: top half solid red (BT.709 Y=63,U=102,V=240), bottom half blue (Y=32,U=240,V=118)
        let (vw, vh) = (256u32, 128u32);
        let (uvw, uvh) = (vw / 2, vh / 2);
        let mut y = vec![0u8; (vw * vh) as usize];
        let mut u = vec![0u8; (uvw * uvh) as usize];
        let mut v = vec![0u8; (uvw * uvh) as usize];
        for row in 0..vh as usize {
            let top = row < (vh as usize / 2);
            let yv = if top { 63u8 } else { 32u8 };
            y[row * vw as usize..(row + 1) * vw as usize].fill(yv);
        }
        for row in 0..uvh as usize {
            let top = row < (uvh as usize / 2);
            let (uv_v, vv) = if top { (102u8, 240u8) } else { (240u8, 118u8) };
            u[row * uvw as usize..(row + 1) * uvw as usize].fill(uv_v);
            v[row * uvw as usize..(row + 1) * uvw as usize].fill(vv);
        }

        let mut pass = VideoPass::new(&gl);
        pass.upload_yuv_planes(&gl, (vw, vh), (uvw, uvh), 8, vw as i32, uvw as i32, &y, &u, &v, false, false, None, (0, 0.0));

        // Ensure Anime4k and Smooth shaders both compile & run cleanly on desktop GL too!
        let mut a4k = Anime4k::new(&gl).expect("Anime4k compiles on desktop GL");
        let smooth = Smooth::new(&gl).expect("Smooth compiles on desktop GL");

        // Render top-red / bottom-blue frame into intermediate texture, run Anime4k, draw upright into target FBO
        let mut rgb_slot = None;
        let mut out_slot = None;
        let rgb = unsafe { ScratchTex::ensure(&mut rgb_slot, &gl, vw, vh) }.unwrap();
        let out = unsafe { ScratchTex::ensure(&mut out_slot, &gl, vw, vh) }.unwrap();
        unsafe {
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(rgb.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        pass.draw_yuv(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
        a4k.process(&gl, Source::Texture(rgb.tex), vw, vh).expect("Anime4k process");
        assert!(a4k.has_output(), "Anime4k should produce output texture");

        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        a4k.draw(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));

        let mut comp = AssCompositor::new();
        let doc = SubtitleDoc::parse_ass(
            "[Script Info]\nPlayResX: 256\nPlayResY: 128\n\n[V4+ Styles]\n\
             Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
             Style: Default,Sans,40,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,1,0,0,0,100,100,0,0,1,1,0,2,8,8,8,1\n\n\
             [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
             Dialogue: 0,0:00:00.00,0:00:05.00,Default,,0,0,0,,HELLO\n",
        );
        let (sw, sh, rgba, _) = comp.render(&doc, 1000, 0, vw, vh, 100).expect("ASS compositor renders HELLO");
        assert!(sw > 0 && sh > 0, "expected non-empty subtitle bitmap");
        pass.upload_subtitle(&gl, sw, sh, rgba);
        pass.draw_subtitle(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));

        let mut px = vec![0u8; (vw * vh * 4) as usize];
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out.fbo));
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            gl.read_pixels(0, 0, vw as i32, vh as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
        }

        // Row 4 (top band): red (through VideoPass -> Anime4k -> out FBO!)
        let top_idx = (4 * vw as usize + (vw as usize / 2)) * 4;
        assert!(px[top_idx] > 180 && px[top_idx + 2] < 60, "expected top red pixel, got {:?}", &px[top_idx..top_idx + 4]);
        // Row vh - 4, col 4 (bottom-left edge away from centered text): blue
        let bot_idx = ((vh as usize - 4) * vw as usize + 4) * 4;
        assert!(px[bot_idx + 2] > 180 && px[bot_idx] < 60, "expected bottom blue pixel, got {:?}", &px[bot_idx..bot_idx + 4]);
        // Lower-center subtitle band must contain bright white ASS glyphs over blue background
        let mut white_sub_px = 0usize;
        for row in (vh as usize / 2)..(vh as usize) {
            for col in (vw as usize / 4)..(3 * vw as usize / 4) {
                let idx = (row * vw as usize + col) * 4;
                if px[idx] > 180 && px[idx + 1] > 180 && px[idx + 2] > 180 {
                    white_sub_px += 1;
                }
            }
        }
        assert!(white_sub_px >= 20, "expected white ASS subtitle pixels in bottom center, got {white_sub_px}");
        println!("GL test verified: top={:?} bot={:?} white_sub_px={white_sub_px}", &px[top_idx..top_idx + 4], &px[bot_idx..bot_idx + 4]);

        unsafe {
            if let Some(s) = rgb_slot {
                s.delete(&gl);
            }
            if let Some(s) = out_slot {
                s.delete(&gl);
            }
        }
        a4k.delete(&gl);
        smooth.delete(&gl);
        pass.delete(&gl);
    }

    #[test]
    fn desktop_gl_nv12_and_p010_render_accurate_colors_upright() {
        use glutin::config::{ConfigSurfaceTypes, ConfigTemplateBuilder};
        use glutin::context::ContextAttributesBuilder;
        use glutin::prelude::*;

        let Ok(devs) = glutin::api::egl::device::Device::query_devices() else {
            return;
        };
        let Some(dev) = devs
            .filter(|d| !d.extensions().contains("EGL_MESA_device_software"))
            .next()
            .or_else(|| glutin::api::egl::device::Device::query_devices().ok().and_then(|mut it| it.next()))
        else {
            return;
        };
        let Ok(display) = (unsafe { glutin::api::egl::display::Display::with_device(&dev, None) }) else {
            return;
        };
        let template = ConfigTemplateBuilder::new().with_surface_type(ConfigSurfaceTypes::empty()).build();
        let Ok(mut configs) = (unsafe { display.find_configs(template) }) else {
            return;
        };
        let Some(config) = configs.next() else {
            return;
        };
        let Ok(ctx) = (unsafe { display.create_context(&config, &ContextAttributesBuilder::new().build(None)) }) else {
            return;
        };
        let Ok(_cur) = ctx.make_current_surfaceless() else {
            return;
        };
        let gl = unsafe { glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s)) };

        let (vw, vh) = (128u32, 64u32);
        let (uvw, uvh) = (vw / 2, vh / 2);
        let mut out_slot = None;
        let out = unsafe { ScratchTex::ensure(&mut out_slot, &gl, vw, vh) }.unwrap();
        let mut pass = VideoPass::new(&gl);

        unsafe {
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::SCISSOR_TEST);
        }

        // 1. 8-bit NV12: upload 2 frames so frame #2 exercises the PBO async DMA path
        let mut nv12_y = vec![0u8; (vw * vh) as usize];
        let mut nv12_uv = vec![0u8; (uvw * uvh * 2) as usize];
        for row in 0..vh as usize {
            nv12_y[row * vw as usize..(row + 1) * vw as usize].fill(if row < vh as usize / 2 { 63 } else { 32 });
        }
        for row in 0..uvh as usize {
            let (uv, vv) = if row < uvh as usize / 2 { (102u8, 240u8) } else { (240u8, 118u8) };
            for col in 0..uvw as usize {
                let i = (row * uvw as usize + col) * 2;
                nv12_uv[i] = uv;
                nv12_uv[i + 1] = vv;
            }
        }
        pass.upload_nv12_p010(&gl, (vw, vh), (uvw, uvh), 8, vw as i32, uvw as i32, &nv12_y, &nv12_uv, false, false);
        pass.upload_nv12_p010(&gl, (vw, vh), (uvw, uvh), 8, vw as i32, uvw as i32, &nv12_y, &nv12_uv, false, false);
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        pass.draw_yuv(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
        let mut px = vec![0u8; (vw * vh * 4) as usize];
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out.fbo));
            gl.read_pixels(0, 0, vw as i32, vh as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
        }
        let top_idx = (4 * vw as usize + vw as usize / 2) * 4;
        let bot_idx = ((vh as usize - 4) * vw as usize + vw as usize / 2) * 4;
        assert!(px[top_idx] > 180 && px[top_idx + 2] < 60, "NV12 PBO expected top red, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx + 2] > 180 && px[bot_idx] < 60, "NV12 PBO expected bottom blue, got {:?}", &px[bot_idx..bot_idx + 4]);

        // 2. 10-bit P010LE: upload 2 frames so frame #2 exercises the 16-bit PBO async DMA path
        let mut p010_y = vec![0u8; (vw * vh * 2) as usize];
        let mut p010_uv = vec![0u8; (uvw * uvh * 4) as usize];
        for row in 0..vh as usize {
            let y10 = if row < vh as usize / 2 { 63u16 * 4 } else { 32u16 * 4 };
            let bytes = (y10 << 6).to_le_bytes();
            for col in 0..vw as usize {
                let i = (row * vw as usize + col) * 2;
                p010_y[i..i + 2].copy_from_slice(&bytes);
            }
        }
        for row in 0..uvh as usize {
            let (u10, v10) = if row < uvh as usize / 2 { (102u16 * 4, 240u16 * 4) } else { (240u16 * 4, 118u16 * 4) };
            let ub = (u10 << 6).to_le_bytes();
            let vb = (v10 << 6).to_le_bytes();
            for col in 0..uvw as usize {
                let i = (row * uvw as usize + col) * 4;
                p010_uv[i..i + 2].copy_from_slice(&ub);
                p010_uv[i + 2..i + 4].copy_from_slice(&vb);
            }
        }
        pass.upload_nv12_p010(&gl, (vw, vh), (uvw, uvh), 10, vw as i32, uvw as i32, &p010_y, &p010_uv, false, false);
        pass.upload_nv12_p010(&gl, (vw, vh), (uvw, uvh), 10, vw as i32, uvw as i32, &p010_y, &p010_uv, false, false);
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        pass.draw_yuv(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out.fbo));
            gl.read_pixels(0, 0, vw as i32, vh as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
        }
        assert!(px[top_idx] > 180 && px[top_idx + 2] < 60, "P010 PBO expected top red, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx + 2] > 180 && px[bot_idx] < 60, "P010 PBO expected bottom blue, got {:?}", &px[bot_idx..bot_idx + 4]);

        // 3. draw_rgba_tex (used by WGL_NV_DX_interop2): verify alpha=0 input outputs opaque alpha=255 and upright colors
        let mut rgba_in = vec![0u8; (vw * vh * 4) as usize];
        for row in 0..vh as usize {
            let (r, b) = if row < vh as usize / 2 { (250u8, 5u8) } else { (5u8, 250u8) };
            for col in 0..vw as usize {
                let i = (row * vw as usize + col) * 4;
                rgba_in[i] = r;
                rgba_in[i + 1] = 0;
                rgba_in[i + 2] = b;
                rgba_in[i + 3] = 0;
            }
        }
        let rgba_tex = unsafe { gl.create_texture().unwrap() };
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(rgba_tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                vw as i32,
                vh as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&rgba_in)),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        pass.draw_rgba_tex(&gl, rgba_tex, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out.fbo));
            gl.read_pixels(0, 0, vw as i32, vh as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
            gl.delete_texture(rgba_tex);
        }
        assert_eq!(px[top_idx + 3], 255, "draw_rgba_tex must force alpha=255");
        assert!(px[top_idx] > 240 && px[top_idx + 2] < 15, "draw_rgba_tex expected top red, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx + 2] > 240 && px[bot_idx] < 15, "draw_rgba_tex expected bottom blue, got {:?}", &px[bot_idx..bot_idx + 4]);
        println!("NV12/P010 PBO + draw_rgba_tex GL test verified: top={:?} bot={:?}", &px[top_idx..top_idx + 4], &px[bot_idx..bot_idx + 4]);

        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if let Some(s) = out_slot {
                s.delete(&gl);
            }
        }
        pass.delete(&gl);
    }
}
