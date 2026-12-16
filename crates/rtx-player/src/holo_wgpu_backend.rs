//! Native Vulkan / `wgpu` zero-copy playback backend for `holo-player`.
//!
//! Renders decoded YUV (`YUV420P`, `NV12`, `YUV420P10LE`, `P010LE`, `rav1d` AV1) or
//! Windows D3D11VA->Vulkan shared-handle textures directly into triple-buffered `wgpu::Texture`s
//! on the app's own `wgpu::Device`, compositing Anime4K, Smooth Motion, and ASS subtitles in WGSL
//! with zero OpenGL/WGL context and zero CPU frame readback.

use crate::anime4k_wgpu::Anime4kWgpu;
use crate::engine::{
    Ctl, Frame, In, Note, Options, OutputStage, Shared, TrackKind, init_rtx_only, screen_pace, wait_until,
};
use crate::ff::{BufferPool, FfCudaBridge, FfD3D11Blitter, FfEvent, FfLibrary, FfTrack};
use crate::holo_backend::{
    DecodedVideo, DemuxCmd, DemuxMeta, DemuxPipe, SubStore, ToldState, apply_look_opts, build_track_list, demux_main,
    drain_to_pool, fnv1a_bytes, parse_opts,
};
use crate::hw_interop::{self, ImportedYuv, VkCudaStagingBuffer};
use crate::libass_win::{LibassWin, composite_bitmap_cues};
use crate::smooth_wgpu::SmoothWgpu;
use crate::video_wgpu::{OutputRing, VideoWgpu};
use crate::vk_d3d11::VkD3D11Importer;
use crate::wasapi::AudioOutput;
use holo_media::ass_render::AssCompositor;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

fn compute_display_size(w: u32, h: u32, sar_num: u32, sar_den: u32, rot_deg: u16) -> (u32, u32) {
    let mut dw = w.max(1);
    let mut dh = h.max(1);
    if sar_num > 0 && sar_den > 0 && sar_num != sar_den {
        let ratio = f64::from(sar_num) / f64::from(sar_den);
        if ratio > 1.01 {
            dw = ((f64::from(dw) * ratio).round() as u32).max(2);
        } else if ratio < 0.99 {
            dh = ((f64::from(dh) / ratio).round() as u32).max(2);
        }
    }
    if rot_deg == 90 || rot_deg == 270 {
        std::mem::swap(&mut dw, &mut dh);
    }
    // Keep even dimensions for clean GPU sampling & RTX compatibility.
    (dw.max(2) & !1, dh.max(2) & !1)
}

struct ScratchTarget {
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
}

impl ScratchTarget {
    fn ensure<'a>(slot: &'a mut Option<Self>, device: &wgpu::Device, label: &str, w: u32, h: u32) -> &'a Self {
        let w = w.max(1);
        let h = h.max(1);
        if slot.as_ref().is_none_or(|s| s.w != w || s.h != h) {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            *slot = Some(Self { _tex: tex, view, w, h });
        }
        slot.as_ref().unwrap()
    }
}

pub(crate) fn run(
    mut opts: Options,
    tx: Sender<In>,
    rx: Receiver<In>,
    shared: Arc<Shared>,
    note: &dyn Fn(Note),
) -> Result<(), String> {
    let wgpu_host = opts.wgpu.clone().ok_or_else(|| "missing WgpuHost for wgpu backend".to_string())?;
    let device = wgpu_host.device;
    let queue = wgpu_host.queue;
    let ff_lib = FfLibrary::load(opts.holo_ffmpeg_lib.as_deref())?;

    let mut parsed = parse_opts(&opts.set, &opts.lists, opts.frames);
    let rtx = init_rtx_only(opts.rtx.as_deref(), note);
    let mut stage = OutputStage::new(rtx, opts.frames);
    let mut pace = screen_pace(&opts.set);

    let mut video = VideoWgpu::new(device.clone(), queue.clone());
    let mut ring = OutputRing::new();
    let mut libass = LibassWin::new();
    let libass_active = libass.is_some();
    if let Some(la) = libass.as_mut() {
        la.set_scale_pct(parsed.sub_scale_pct);
    }
    let mut compositor = AssCompositor::new();
    let mut bitmap_sub_buf: Vec<u8> = Vec::new();
    let mut libass_track_key: Option<(bool, i32, u64)> = None;
    let mut libass_chunks_fed: usize = 0;
    let mut anime4k: Option<Anime4kWgpu> = None;
    let mut anime4k_failed = false;
    let mut smooth: Option<SmoothWgpu> = None;
    let smooth_failed = false;
    let mut work_tex: Option<ScratchTarget> = None;
    let mut smooth_tex: Option<ScratchTarget> = None;
    let mut rtx_readback_buf: Vec<u8> = Vec::new();

    let no_zc = std::env::var_os("HOLO_NO_ZC").is_some();
    let d3d_vk_supported = !no_zc && VkD3D11Importer::is_supported(&device);
    let unix_zc_supported = !no_zc && hw_interop::is_supported(&device);
    let any_zc_supported = d3d_vk_supported || unix_zc_supported;
    let mut vk_importer = d3d_vk_supported.then(VkD3D11Importer::new);
    let mut d3d11_blitter: Option<FfD3D11Blitter> = None;
    let mut cuda_bridge: Option<FfCudaBridge> = None;
    let mut cuda_vk_buf: Option<VkCudaStagingBuffer> = None;
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut, unused_variables))]
    let mut cuda_vk_gen: u64 = 0;
    let mut hw_in_flight: VecDeque<ImportedYuv> = VecDeque::with_capacity(3);
    let zero_copy_flag = Arc::new(AtomicBool::new(any_zc_supported));
    let mut zero_copy_active = false;
    let mut have_yuv_uploaded = false;
    let pool = BufferPool::default();

    note(Note::Said(format!(
        "holo-player wgpu engine started ({}, backend={:?}, zerocopy={any_zc_supported}, libass={libass_active})",
        ff_lib.version(),
        wgpu_host.backend
    )));

    let subs_store = SubStore::new();
    let pipe = DemuxPipe::new();
    let audio_out = AudioOutput::start(opts.start_ms, true);
    let clock = audio_out.clock();

    let (cmd_tx, cmd_rx) = channel::<DemuxCmd>();
    let (meta_tx, meta_rx) = channel::<DemuxMeta>();

    let d_lib = ff_lib.clone();
    let d_url = opts.url.clone();
    let d_hdr = parsed.headers_crlf.clone();
    let d_ua = parsed.user_agent.clone();
    let d_ref = parsed.referer.clone();
    let d_audio_files = parsed.audio_files.clone();
    let d_start = opts.start_ms;
    let d_pipe = pipe.clone();
    let d_clock = clock.clone();
    let d_subs = subs_store.clone();
    let d_zero_copy = zero_copy_flag.clone();
    let d_pool = pool.clone();

    let demux_thread = std::thread::Builder::new()
        .name("holo-wgpu-demux".into())
        .spawn(move || {
            demux_main(
                d_lib,
                d_url,
                d_hdr,
                d_ua,
                d_ref,
                d_audio_files,
                d_start,
                d_pipe,
                d_clock,
                d_subs,
                d_zero_copy,
                d_pool,
                cmd_rx,
                meta_tx,
            );
        })
        .map_err(|e| format!("demux thread: {e}"))?;

    let mut raw_video_size = (0u32, 0u32);
    let mut video_size = (0u32, 0u32);
    let mut sar_num = 1u32;
    let mut sar_den = 1u32;
    let mut rotation_deg = 0u16;
    let mut dur_ms = 0i64;
    let mut fps = 0.0f64;
    let mut speed = 1.0f32;
    let mut paused = false;
    let mut backgrounded = false;
    let mut has_first_frame = false;
    let mut want_seek_preview = false;
    let mut have_uploaded_frame = false;
    let mut frame_seq = 0u64;
    let mut drawn_frame_seq = u64::MAX;
    let mut needs_redraw = false;

    let mut internal_audio_tracks: Vec<FfTrack> = Vec::new();
    let mut internal_sub_tracks: Vec<FfTrack> = Vec::new();
    let mut selected_audio_id: i32 = 0;
    let mut selected_sub_id: i32 = if parsed.subs_on { 1 } else { 0 };
    let mut has_audio_stream = true;
    let mut last_sub_key: (u32, u32, u64) = (0, 0, 0);
    let mut has_ext_sub = false;
    let mut told_hwaccel_mode: Option<&'static str> = None;
    let mut told_hdr_tonemap = false;

    let mut told = ToldState::default();
    let mut told_at = Instant::now();
    let mut empty_since: Option<Instant> = None;
    let mut smooth_clock_ms: f64 = 0.0;
    let mut last_loop_wall = Instant::now();
    let mut last_sub_render = Instant::now() - Duration::from_secs(1);
    let mut pending_ctl: Option<Ctl> = None;
    let _ = tx;

    let res = loop {
        // 1. Drain control commands in strict FIFO order.
        let mut should_stop = false;
        let mut handle_ctl = |c: Ctl| -> bool {
            match c {
                Ctl::Stop => return true,
                Ctl::Pause(p) => {
                    paused = p;
                    clock.set_paused(p);
                    if p {
                        empty_since = None;
                    }
                }
                Ctl::Seek(ms) => {
                    let target = ms.max(0);
                    let sgen = clock.clear(target);
                    {
                        let mut q = pipe.queue.lock().unwrap();
                        pipe.video_gen.store(sgen, Ordering::Release);
                        drain_to_pool(&mut q, &pool);
                        q.eof = false;
                    }
                    pipe.cv.notify_all();
                    if let Some(sm) = smooth.as_mut() {
                        sm.reset();
                    }
                    if let Some(fg) = stage.frames.as_mut() {
                        fg.have_prev = false;
                    }
                    want_seek_preview = true;
                    empty_since = None;
                    hw_in_flight.clear();
                    clock.set_buffering(!paused);
                    let _ = cmd_tx.send(DemuxCmd::Seek(target, sgen));
                }
                Ctl::Speed(s) => {
                    speed = s.clamp(0.25, 4.0);
                    clock.set_speed(speed);
                }
                Ctl::Volume(v) => clock.set_volume(v),
                Ctl::Subtitle(wish) => {
                    match wish {
                        Some(path) => match std::fs::read_to_string(&path) {
                            Ok(txt) => {
                                subs_store.lock().unwrap().set_ext(Some(txt));
                                has_ext_sub = true;
                                parsed.subs_on = true;
                            }
                            Err(e) => note(Note::Said(format!("couldn't read subtitle {}: {e}", path.display()))),
                        },
                        None => {
                            subs_store.lock().unwrap().set_ext(None);
                            has_ext_sub = false;
                            parsed.subs_on = false;
                            selected_sub_id = 0;
                        }
                    }
                    needs_redraw = true;
                }
                Ctl::Track(TrackKind::Sub, id) => {
                    let sid = id.unwrap_or(0) as i32;
                    selected_sub_id = sid;
                    parsed.subs_on = sid > 0;
                    if sid > 0 {
                        subs_store.lock().unwrap().set_ext(None);
                        has_ext_sub = false;
                    }
                    note(Note::Tracks(build_track_list(
                        &internal_audio_tracks,
                        &parsed.audio_files,
                        &internal_sub_tracks,
                        selected_audio_id,
                        selected_sub_id,
                    )));
                    needs_redraw = true;
                }
                Ctl::Track(TrackKind::Audio, id) => {
                    let pos = clock.clock_ms();
                    let aid = id.map(|x| x as i32);
                    selected_audio_id = aid.unwrap_or(0);
                    has_audio_stream = aid.is_some();
                    clock.set_has_audio(has_audio_stream);
                    let sgen = clock.clear(pos);
                    // Embedded audio switch seeks the container; drain video queue cleanly to avoid frame jumpback.
                    if aid.is_some_and(|x| x <= internal_audio_tracks.len() as i32) {
                        let mut q = pipe.queue.lock().unwrap();
                        pipe.video_gen.store(sgen, Ordering::Release);
                        drain_to_pool(&mut q, &pool);
                        q.eof = false;
                        drop(q);
                        pipe.cv.notify_all();
                        want_seek_preview = true;
                        clock.set_buffering(!paused);
                    }
                    let _ = cmd_tx.send(DemuxCmd::SelectAudio(aid, pos, sgen));
                    note(Note::Tracks(build_track_list(
                        &internal_audio_tracks,
                        &parsed.audio_files,
                        &internal_sub_tracks,
                        selected_audio_id,
                        selected_sub_id,
                    )));
                }
                Ctl::Size(w, h) => {
                    let nw = (w.max(2), h.max(2));
                    if opts.size != nw {
                        stage.reset_adaptive(opts.frames);
                    }
                    opts.size = nw;
                    stage.fit_rtx_stages(&mut opts, video_size, note);
                    needs_redraw = true;
                }
                Ctl::Background(bg) => {
                    backgrounded = bg;
                    if bg {
                        let _ = device.poll(wgpu::PollType::Wait {
                            submission_index: None,
                            timeout: None,
                        });
                    } else {
                        needs_redraw = true;
                    }
                }
                Ctl::GiveWay(w) => {
                    if opts.give_way != w {
                        opts.give_way = w;
                        stage.told_lowered = None;
                        stage.reset_adaptive(opts.frames);
                        stage.fit_rtx_stages(&mut opts, video_size, note);
                        needs_redraw = true;
                    }
                }
                Ctl::Look(look) => {
                    apply_look_opts(&look, &mut parsed.anime4k, &mut parsed.smooth);
                    let has_rtx = stage.rtx.is_some();
                    opts.vsr = look.vsr && has_rtx;
                    opts.frames = if has_rtx { look.frames } else { 0 };
                    opts.hdr = look.hdr.filter(|_| has_rtx);
                    opts.app_scales = look.app_scales;
                    if opts.frames > 0 {
                        parsed.smooth = false;
                    }
                    stage.reset_look_adaptive(opts.frames);
                    for (k, v) in &look.set {
                        if k == "sub-scale"
                            && let Ok(f) = v.parse::<f64>()
                        {
                            parsed.sub_scale_pct = (f * 100.0).round().clamp(25.0, 400.0) as u32;
                            if let Some(la) = libass.as_mut() {
                                la.set_scale_pct(parsed.sub_scale_pct);
                            }
                        } else if k == "sub-delay"
                            && let Ok(s) = v.parse::<f64>()
                        {
                            parsed.sub_delay_ms = (s * 1000.0).round() as i64;
                        } else if k == "display-fps-override"
                            && let Ok(f) = v.parse::<f64>()
                            && f > 1.0 && f <= 480.0
                        {
                            parsed.display_fps = Some(f);
                        }
                        match opts.set.iter_mut().find(|(n, _)| n == k) {
                            Some(slot) => slot.1 = v.clone(),
                            None => opts.set.push((k.clone(), v.clone())),
                        }
                    }
                    pace = screen_pace(&opts.set);
                    stage.fit_rtx_stages(&mut opts, video_size, note);
                    needs_redraw = true;
                }
            }
            false
        };
        if let Some(c) = pending_ctl.take() {
            should_stop = handle_ctl(c);
        }
        while !should_stop {
            let Ok(msg) = rx.try_recv() else { break };
            if let In::Ctl(c) = msg {
                should_stop = handle_ctl(c);
            }
        }
        drop(handle_ctl);
        if should_stop {
            break Ok(());
        }

        // 2. Drain demux metadata / tracks.
        while let Ok(m) = meta_rx.try_recv() {
            match m {
                DemuxMeta::Ready {
                    info,
                    audio,
                    subs,
                    attachments,
                    selected_audio,
                    selected_sub,
                } => {
                    dur_ms = info.dur_ms;
                    fps = info.fps;
                    sar_num = info.sar_num.max(1);
                    sar_den = info.sar_den.max(1);
                    rotation_deg = info.rotation_deg % 360;
                    video.set_rotation_deg(rotation_deg);
                    let hw_mode = if info.video_is_av1 {
                        "rav1d-av1"
                    } else if info.hwaccel && cfg!(windows) && zero_copy_flag.load(Ordering::Acquire) {
                        "d3d11va-vk-zerocopy"
                    } else if info.hwaccel && cfg!(windows) {
                        "d3d11va-copy"
                    } else if info.hwaccel && cfg!(any(target_os = "macos", target_os = "ios")) && zero_copy_flag.load(Ordering::Acquire) {
                        "videotoolbox-metal-zerocopy"
                    } else if info.hwaccel && cfg!(any(target_os = "macos", target_os = "ios")) {
                        "videotoolbox-yuv"
                    } else if info.hwaccel && cfg!(target_os = "linux") && zero_copy_flag.load(Ordering::Acquire) {
                        "vaapi/nvdec-auto"
                    } else if info.hwaccel && cfg!(target_os = "android") {
                        "mediacodec-vk"
                    } else if info.hwaccel {
                        "hw-yuv"
                    } else {
                        "sw-yuv"
                    };
                    note(Note::Said(format!(
                        "wgpu video ready: {}x{} (sar={}:{}, rot={}) codec={} path={hw_mode} backend={:?}",
                        info.w, info.h, sar_num, sar_den, rotation_deg, info.video_codec, wgpu_host.backend
                    )));
                    told_hwaccel_mode = Some(hw_mode);
                    if info.w > 0 && info.h > 0 {
                        raw_video_size = (info.w, info.h);
                        video_size = compute_display_size(info.w, info.h, sar_num, sar_den, rotation_deg);
                        stage.fit_rtx_stages(&mut opts, video_size, note);
                    }
                    if let Some(la) = libass.as_mut() {
                        la.reset_fonts();
                        for att in &attachments {
                            la.add_font(&att.name, &att.data);
                        }
                        if !attachments.is_empty() {
                            la.finish_fonts();
                        }
                    }
                    for att in attachments {
                        compositor.add_embedded_font(&att.name, att.data);
                    }
                    internal_audio_tracks = audio;
                    internal_sub_tracks = subs;
                    selected_audio_id = selected_audio;
                    selected_sub_id = if has_ext_sub {
                        0
                    } else if parsed.subs_on {
                        selected_sub
                    } else {
                        0
                    };
                    has_audio_stream = selected_audio_id > 0;
                    clock.set_has_audio(has_audio_stream);
                    note(Note::Tracks(build_track_list(
                        &internal_audio_tracks,
                        &parsed.audio_files,
                        &internal_sub_tracks,
                        selected_audio_id,
                        selected_sub_id,
                    )));
                }
                DemuxMeta::AudioChanged(aid) => {
                    selected_audio_id = aid;
                    has_audio_stream = aid > 0;
                    clock.set_has_audio(has_audio_stream);
                }
            }
        }

        // 3. Check demuxer errors or queue status.
        let (demux_eof, demux_err, next_pts_ms, q_empty) = {
            let q = pipe.queue.lock().unwrap();
            (
                q.eof,
                q.error.clone(),
                q.frames.front().map(DecodedVideo::pts_ms),
                q.frames.is_empty(),
            )
        };
        if let Some(err) = demux_err {
            break Err(err);
        }

        let buffering = if paused && has_first_frame && !want_seek_preview {
            empty_since = None;
            false
        } else if !has_first_frame {
            true
        } else if q_empty && !demux_eof {
            // 80ms grace hysteresis prevents audio stutter / spinner flicker on momentary 1-frame dips.
            let started = *empty_since.get_or_insert_with(Instant::now);
            want_seek_preview || started.elapsed() >= Duration::from_millis(80)
        } else {
            empty_since = None;
            false
        };
        clock.set_buffering(buffering);

        // 4. Consume next video frame whose PTS has arrived (with seek-while-paused preview & late-frame catch-up).
        // Never submit GPU work while mobile app is in the background (iOS Metal kills background submissions).
        let now_ms = clock.clock_ms();
        let should_pop = if backgrounded {
            false
        } else {
            match next_pts_ms {
                Some(pts) => !has_first_frame || want_seek_preview || (!paused && pts <= now_ms + 4),
                None => false,
            }
        };
        let popped = if should_pop {
            let mut q = pipe.queue.lock().unwrap();
            let mut chosen = q.frames.pop_front();
            // Late-frame dropping: when playing and >45ms behind clock, skip intermediate stale frames.
            if !paused && has_first_frame && !want_seek_preview {
                while let Some(next_f) = q.frames.front() {
                    if next_f.pts_ms() <= now_ms - 45 {
                        if let Some(old) = chosen.take() {
                            old.recycle(&pool);
                        }
                        chosen = q.frames.pop_front();
                    } else {
                        break;
                    }
                }
            }
            drop(q);
            pipe.cv.notify_all();
            chosen
        } else {
            None
        };

        let mut fresh_frame = false;
        if let Some(frame) = popped {
            let (fw, fh) = frame.dims();
            let frame_pts_ms = frame.pts_ms();
            if fw > 0 && fh > 0 {
                if raw_video_size != (fw, fh) {
                    raw_video_size = (fw, fh);
                    video_size = compute_display_size(fw, fh, sar_num, sar_den, rotation_deg);
                    stage.fit_rtx_stages(&mut opts, video_size, note);
                }
                let (dw, dh) = video_size;
                let rot_quad = ((rotation_deg % 360) / 90) as u32;
                let uploaded = match frame {
                    DecodedVideo::Cuda {
                        w,
                        h,
                        bpc,
                        color_space,
                        color_trc,
                        full_range,
                        frame: hw_frame,
                        ..
                    } => {
                        #[cfg(not(target_os = "linux"))]
                        let _ = (w, h, bpc, color_space, color_trc, full_range);
                        #[cfg(target_os = "linux")]
                        let cuda_ok = {
                            if cuda_bridge.is_none() {
                                cuda_bridge = FfCudaBridge::new(&ff_lib).ok();
                            }
                            let copy_res = if let Some(br) = cuda_bridge.as_mut() {
                                match VkCudaStagingBuffer::ensure(&mut cuda_vk_buf, &mut cuda_vk_gen, &device, w, h, bpc) {
                                    Ok(buf) => br
                                        .copy_to_vk(
                                            &hw_frame,
                                            buf.fd_raw(),
                                            buf.mem_size,
                                            buf.generation,
                                            buf.y_pitch,
                                            buf.uv_offset,
                                            buf.uv_pitch,
                                        )
                                        .map(|()| (buf.y_pitch, buf.uv_offset, buf.uv_pitch)),
                                    Err(e) => Err(e),
                                }
                            } else {
                                Err("CUDA->Vulkan bridge unavailable".into())
                            };
                            match copy_res {
                                Ok((y_pitch, uv_offset, uv_pitch)) => {
                                    if color_trc > 0 && !told_hdr_tonemap {
                                        told_hdr_tonemap = true;
                                        let trc_name = if color_trc == 1 { "HDR10-PQ" } else { "HDR-HLG" };
                                        note(Note::Said(format!(
                                            "wgpu zero-copy HDR tone-mapping active ({trc_name}, {bpc}-bit, semiplanar=true)"
                                        )));
                                    }
                                    if told_hwaccel_mode != Some("nvdec-vk-zerocopy") {
                                        told_hwaccel_mode = Some("nvdec-vk-zerocopy");
                                        note(Note::Said("wgpu zero-copy active: nvdec-vk-zerocopy".into()));
                                    }
                                    let dst = ScratchTarget::ensure(&mut work_tex, &device, "wgpu-work", dw, dh);
                                    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                        label: Some("wgpu-cuda-vk-blit"),
                                    });
                                    video.copy_nv12_p010_from_buffer(
                                        &mut enc,
                                        cuda_vk_buf.as_ref().unwrap().buffer(),
                                        w,
                                        h,
                                        bpc,
                                        color_space,
                                        color_trc,
                                        full_range,
                                        y_pitch,
                                        uv_offset,
                                        uv_pitch,
                                    );
                                    video.draw_yuv(&mut enc, &dst.view);
                                    queue.submit([enc.finish()]);
                                    zero_copy_active = true;
                                    have_yuv_uploaded = false;
                                    true
                                }
                                Err(e) => {
                                    log::warn!("CUDA->Vulkan zero-copy failed ({e}), falling back to hw-yuv copy");
                                    note(Note::Said(format!("zero-copy unavailable ({e}), switched to hw-yuv copy")));
                                    false
                                }
                            }
                        };
                        #[cfg(not(target_os = "linux"))]
                        let cuda_ok = false;

                        if cuda_ok {
                            true
                        } else {
                            zero_copy_flag.store(false, Ordering::Release);
                            drop(cuda_bridge.take());
                            drop(cuda_vk_buf.take());
                            zero_copy_active = false;
                            match hw_frame.copy_to_yuv(frame_pts_ms, &pool) {
                                Ok(FfEvent::VideoYuv {
                                    w,
                                    h,
                                    uv_w,
                                    uv_h,
                                    bpc,
                                    color_space,
                                    color_trc,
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
                                        video.upload_nv12_p010(w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, y_stride_px, uv_stride_px, &y, &u);
                                    } else {
                                        video.upload_yuv_planar(w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, y_stride_px, uv_stride_px, &y, &u, &v);
                                    }
                                    pool.put(y);
                                    pool.put(u);
                                    pool.put(v);
                                    have_yuv_uploaded = true;
                                    true
                                }
                                Ok(_) => false,
                                Err(err) => {
                                    log::warn!("{err}");
                                    false
                                }
                            }
                        }
                    }
                    DecodedVideo::DmaBuf {
                        color_space,
                        color_trc,
                        full_range,
                        frame: hw_frame,
                        ..
                    }
                    | DecodedVideo::IoSurface {
                        color_space,
                        color_trc,
                        full_range,
                        frame: hw_frame,
                        ..
                    } => {
                        let import_res = if cfg!(any(target_os = "macos", target_os = "ios")) {
                            hw_interop::import_iosurface(&device, hw_frame)
                        } else {
                            hw_interop::import_dmabuf(&device, hw_frame)
                        };
                        match import_res {
                            Ok(imported) => {
                                if color_trc > 0 && !told_hdr_tonemap {
                                    told_hdr_tonemap = true;
                                    let trc_name = if color_trc == 1 { "HDR10-PQ" } else { "HDR-HLG" };
                                    note(Note::Said(format!(
                                        "wgpu zero-copy HDR tone-mapping active ({trc_name}, {}-bit, semiplanar=true)",
                                        imported.bpc
                                    )));
                                }
                                let zc_label = if cfg!(any(target_os = "macos", target_os = "ios")) {
                                    "videotoolbox-metal-zerocopy"
                                } else {
                                    "vaapi-vk-zerocopy"
                                };
                                if told_hwaccel_mode != Some(zc_label) {
                                    told_hwaccel_mode = Some(zc_label);
                                    note(Note::Said(format!("wgpu zero-copy active: {zc_label}")));
                                }
                                let dst = ScratchTarget::ensure(&mut work_tex, &device, "wgpu-work", dw, dh);
                                let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                    label: Some("wgpu-ext-yuv-blit"),
                                });
                                video.draw_external_semiplanar(
                                    &mut enc,
                                    &imported.y_view,
                                    &imported.uv_view,
                                    &dst.view,
                                    imported.w,
                                    imported.h,
                                    imported.surf_w,
                                    imported.surf_h,
                                    imported.uv_w,
                                    imported.uv_h,
                                    imported.bpc,
                                    color_space,
                                    color_trc,
                                    full_range,
                                );
                                queue.submit([enc.finish()]);
                                hw_in_flight.push_back(imported);
                                let max_in_flight = if cfg!(target_os = "ios") && u64::from(dw) * u64::from(dh) > 2_500_000 { 1 } else { 2 };
                                while hw_in_flight.len() > max_in_flight {
                                    hw_in_flight.pop_front();
                                }
                                zero_copy_active = true;
                                have_yuv_uploaded = false;
                                true
                            }
                            Err((hw_frame, e)) => {
                                log::warn!("zero-copy surface import failed ({e}), falling back to hw-yuv copy");
                                zero_copy_flag.store(false, Ordering::Release);
                                hw_in_flight.clear();
                                zero_copy_active = false;
                                note(Note::Said(format!("zero-copy unavailable ({e}), switched to hw-yuv copy")));
                                match hw_frame.copy_to_yuv(frame_pts_ms, &pool) {
                                    Ok(FfEvent::VideoYuv {
                                        w,
                                        h,
                                        uv_w,
                                        uv_h,
                                        bpc,
                                        color_space,
                                        color_trc,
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
                                            video.upload_nv12_p010(w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, y_stride_px, uv_stride_px, &y, &u);
                                        } else {
                                            video.upload_yuv_planar(w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, y_stride_px, uv_stride_px, &y, &u, &v);
                                        }
                                        pool.put(y);
                                        pool.put(u);
                                        pool.put(v);
                                        have_yuv_uploaded = true;
                                        true
                                    }
                                    Ok(_) => false,
                                    Err(err) => {
                                        log::warn!("{err}");
                                        false
                                    }
                                }
                            }
                        }
                    }
                    DecodedVideo::D3D11 {
                        w,
                        h,
                        color_space,
                        color_trc,
                        full_range,
                        frame: hw_frame,
                        ..
                    } => {
                        let mut zc_ok = false;
                        if let Some(imp) = vk_importer.as_mut() {
                            if d3d11_blitter.is_none() {
                                d3d11_blitter = FfD3D11Blitter::new(&ff_lib).ok();
                            }
                            if let Some(blitter) = d3d11_blitter.as_mut() {
                                match blitter.blit_ex(&hw_frame, color_space, color_trc, full_range) {
                                    Ok((_dev, _tex, bw, bh)) => {
                                        if let Some((handle, hgen)) = blitter.shared_handle() {
                                            let hdr_10bit = color_trc > 0;
                                            match imp.import(&device, handle, hgen, bw.max(w), bh.max(h), hdr_10bit) {
                                                Ok(imported_tex) => {
                                                    if color_trc > 0 && !told_hdr_tonemap {
                                                        told_hdr_tonemap = true;
                                                        let trc_name = if color_trc == 1 { "HDR10-PQ" } else { "HDR-HLG" };
                                                        note(Note::Said(format!(
                                                            "wgpu zero-copy HDR tone-mapping active ({trc_name}, 10-bit R10G10B10A2)"
                                                        )));
                                                    }
                                                    let dst = ScratchTarget::ensure(&mut work_tex, &device, "wgpu-work", dw, dh);
                                                    let iv = imported_tex.create_view(&wgpu::TextureViewDescriptor::default());
                                                    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                                        label: Some("vk-d3d11-blit"),
                                                    });
                                                    if color_trc == 1 {
                                                        video.draw_rgba_tex_hdr_pq(&mut enc, &iv, &dst.view, rot_quad);
                                                    } else {
                                                        video.draw_rgba_tex_rotated(&mut enc, &iv, &dst.view, rot_quad);
                                                    }
                                                    queue.submit([enc.finish()]);
                                                    zero_copy_active = true;
                                                    have_yuv_uploaded = false;
                                                    zc_ok = true;
                                                }
                                                Err(e) => {
                                                    log::warn!("Vulkan D3D11 handle import failed ({e}), falling back to d3d11va-copy");
                                                }
                                            }
                                        } else {
                                            log::warn!("D3D11 blitter produced no shared handle, falling back to d3d11va-copy");
                                        }
                                    }
                                    Err(e) => {
                                        log::warn!("D3D11 VideoProcessorBlt failed ({e}), falling back to d3d11va-copy");
                                    }
                                }
                            }
                        }
                        if zc_ok {
                            true
                        } else {
                            zero_copy_flag.store(false, Ordering::Release);
                            hw_in_flight.clear();
                            drop(cuda_bridge.take());
                            drop(cuda_vk_buf.take());
                            if let Some(mut imp) = vk_importer.take() {
                                imp.clear();
                            }
                            drop(d3d11_blitter.take());
                            zero_copy_active = false;
                            if told_hwaccel_mode == Some("d3d11va-vk-zerocopy") {
                                told_hwaccel_mode = Some("d3d11va-copy");
                                note(Note::Said("switched from d3d11va-vk-zerocopy to d3d11va-copy".into()));
                            }
                            match hw_frame.copy_to_yuv(frame_pts_ms, &pool) {
                                Ok(FfEvent::VideoYuv {
                                    w,
                                    h,
                                    uv_w,
                                    uv_h,
                                    bpc,
                                    color_space,
                                    color_trc,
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
                                        video.upload_nv12_p010(w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, y_stride_px, uv_stride_px, &y, &u);
                                    } else {
                                        video.upload_yuv_planar(w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, y_stride_px, uv_stride_px, &y, &u, &v);
                                    }
                                    pool.put(y);
                                    pool.put(u);
                                    pool.put(v);
                                    have_yuv_uploaded = true;
                                    true
                                }
                                Ok(_) => false,
                                Err(e) => {
                                    log::warn!("{e}");
                                    false
                                }
                            }
                        }
                    }
                    DecodedVideo::Yuv {
                        w,
                        h,
                        uv_w,
                        uv_h,
                        bpc,
                        color_space,
                        color_trc,
                        full_range,
                        semiplanar,
                        y_stride_px,
                        uv_stride_px,
                        y,
                        u,
                        v,
                        ..
                    } => {
                        zero_copy_active = false;
                        if told_hwaccel_mode == Some("videotoolbox-metal-zerocopy") {
                            told_hwaccel_mode = Some("sw-yuv");
                            note(Note::Said("wgpu video path active: sw-yuv (decoder output software frames)".into()));
                        }
                        if color_trc > 0 && !told_hdr_tonemap {
                            told_hdr_tonemap = true;
                            let trc_name = if color_trc == 1 { "HDR10-PQ" } else { "HDR-HLG" };
                            note(Note::Said(format!(
                                "wgpu HDR tone-mapping active ({trc_name}, {bpc}-bit, semiplanar={semiplanar})"
                            )));
                        }
                        if semiplanar {
                            video.upload_nv12_p010(w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, y_stride_px, uv_stride_px, &y, &u);
                        } else {
                            video.upload_yuv_planar(w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, y_stride_px, uv_stride_px, &y, &u, &v);
                        }
                        pool.put(y);
                        pool.put(u);
                        pool.put(v);
                        have_yuv_uploaded = true;
                        true
                    }
                    DecodedVideo::Av1 { color_trc, frame: av1, .. } => {
                        zero_copy_active = false;
                        if color_trc > 0 && !told_hdr_tonemap {
                            told_hdr_tonemap = true;
                            let trc_name = if color_trc == 1 { "HDR10-PQ" } else { "HDR-HLG" };
                            note(Note::Said(format!(
                                "wgpu HDR tone-mapping active ({trc_name}, {}-bit, rav1d-av1)",
                                av1.bpc()
                            )));
                        }
                        video.upload_av1(&av1, color_trc);
                        have_yuv_uploaded = true;
                        true
                    }
                };
                if uploaded {
                    if !has_first_frame || want_seek_preview {
                        has_first_frame = true;
                        want_seek_preview = false;
                        clock.set_buffering(false);
                        clock.snap_ms(frame_pts_ms);
                    }
                    have_uploaded_frame = true;
                    fresh_frame = true;
                    frame_seq = frame_seq.wrapping_add(1);
                }
            } else {
                frame.recycle(&pool);
            }
        }

        // 5. Subtitle raster check (native Windows libass DirectWrite + PGS/VobSub bitmaps) & render.
        let now_loop = Instant::now();
        let dt_ms = now_loop.duration_since(last_loop_wall).as_secs_f64() * 1000.0;
        last_loop_wall = now_loop;
        if !paused && !buffering {
            smooth_clock_ms += dt_ms.min(100.0);
        }
        let wall_ms = smooth_clock_ms;

        let use_smooth = parsed.smooth && !smooth_failed && stage.frames.is_none();
        let smooth_tick = !paused && use_smooth && smooth.as_ref().is_some_and(|s| s.moving(wall_ms));

        let sub_time_ms = clock.clock_ms() - parsed.sub_delay_ms;
        let eval_subs = have_uploaded_frame
            && !want_seek_preview
            && (fresh_frame || needs_redraw || smooth_tick || last_sub_render.elapsed() >= Duration::from_millis(16));
        let sub_changed = if !eval_subs {
            false
        } else {
            last_sub_render = Instant::now();
            let store = subs_store.lock().unwrap();
            if !have_uploaded_frame {
                false
            } else if !has_ext_sub && parsed.subs_on && selected_sub_id > 0 && store.is_bitmap_track.contains(&selected_sub_id) {
                // Blu-ray PGS / DVD VobSub / DVB bitmap subtitles.
                let (rw, rh) = (video_size.0.clamp(320, 1920), video_size.1.clamp(180, 1080));
                if let Some(cues) = store.bitmaps.get(&selected_sub_id)
                    && composite_bitmap_cues(cues, sub_time_ms, rw, rh, &mut bitmap_sub_buf)
                {
                    let key = (rw, rh, fnv1a_bytes(&bitmap_sub_buf));
                    if key != last_sub_key {
                        video.upload_subtitle(rw, rh, &bitmap_sub_buf);
                        last_sub_key = key;
                        true
                    } else {
                        false
                    }
                } else if last_sub_key != (0, 0, 0) {
                    video.clear_subtitle();
                    last_sub_key = (0, 0, 0);
                    true
                } else {
                    false
                }
            } else if let Some(la) = libass.as_mut() {
                // Real native libass 0.17.3 with Windows DirectWrite font fallback!
                let active_key: Option<(bool, i32, u64)> = if has_ext_sub {
                    store.ext_raw.as_ref().map(|(g, _)| (true, 0, *g))
                } else if parsed.subs_on && selected_sub_id > 0 {
                    Some((false, selected_sub_id, 0))
                } else {
                    None
                };

                if active_key != libass_track_key {
                    libass_track_key = active_key;
                    libass_chunks_fed = 0;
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
                    if libass_chunks_fed > chunks.len() {
                        la.flush_events();
                        libass_chunks_fed = 0;
                    }
                    for &(pts, dur, is_ass, ref data) in &chunks[libass_chunks_fed..] {
                        la.process_chunk(data, pts, dur, is_ass);
                    }
                    libass_chunks_fed = chunks.len();
                }

                if active_key.is_some() {
                    // Render subtitles crisp at full display/output resolution (up to 4K, not blurry 960x720!).
                    let (fw, fh) = (video_size.0.max(opts.size.0.min(1920)), video_size.1.max(opts.size.1.min(1080)));
                    let (fw, fh) = if video_size.0 > 0 && video_size.1 > 0 {
                        let scale = (f64::from(fw) / f64::from(video_size.0))
                            .min(f64::from(fh) / f64::from(video_size.1))
                            .clamp(1.0, 2.0);
                        (
                            ((f64::from(video_size.0) * scale).round() as u32).clamp(320, 3840),
                            ((f64::from(video_size.1) * scale).round() as u32).clamp(180, 2160),
                        )
                    } else {
                        (1280, 720)
                    };
                    match la.render(sub_time_ms, fw, fh, video_size.0, video_size.1) {
                        Some((sw, sh, rgba, changed)) => {
                            if sw == 0 || sh == 0 {
                                if last_sub_key != (0, 0, 0) {
                                    video.clear_subtitle();
                                    last_sub_key = (0, 0, 0);
                                    true
                                } else {
                                    false
                                }
                            } else if changed || last_sub_key == (0, 0, 0) {
                                video.upload_subtitle(sw, sh, rgba);
                                last_sub_key = (sw, sh, last_sub_key.2.wrapping_add(1).max(1));
                                true
                            } else {
                                false
                            }
                        }
                        None => {
                            if last_sub_key != (0, 0, 0) {
                                video.clear_subtitle();
                                last_sub_key = (0, 0, 0);
                                true
                            } else {
                                false
                            }
                        }
                    }
                } else if last_sub_key != (0, 0, 0) {
                    video.clear_subtitle();
                    last_sub_key = (0, 0, 0);
                    true
                } else {
                    false
                }
            } else {
                // Fallback AssCompositor path (when built without libass static libs).
                let doc_opt = if has_ext_sub {
                    store.ext.as_ref()
                } else if parsed.subs_on && selected_sub_id > 0 {
                    store.docs.get(&selected_sub_id)
                } else {
                    None
                };
                if let Some(doc) = doc_opt {
                    match compositor.render(doc, sub_time_ms, 0, video_size.0, video_size.1, parsed.sub_scale_pct) {
                        Some((sw, sh, rgba, changed)) => {
                            if sw == 0 || sh == 0 {
                                if last_sub_key != (0, 0, 0) {
                                    video.clear_subtitle();
                                    last_sub_key = (0, 0, 0);
                                    true
                                } else {
                                    false
                                }
                            } else if changed || last_sub_key == (0, 0, 0) {
                                video.upload_subtitle(sw, sh, rgba);
                                last_sub_key = (sw, sh, fnv1a_bytes(rgba));
                                true
                            } else {
                                false
                            }
                        }
                        None => {
                            if last_sub_key != (0, 0, 0) {
                                video.clear_subtitle();
                                last_sub_key = (0, 0, 0);
                                true
                            } else {
                                false
                            }
                        }
                    }
                } else if last_sub_key != (0, 0, 0) {
                    video.clear_subtitle();
                    last_sub_key = (0, 0, 0);
                    true
                } else {
                    false
                }
            }
        };

        let mut did_pace_sleep = false;
        if !backgrounded && have_uploaded_frame && (fresh_frame || needs_redraw || sub_changed || smooth_tick || drawn_frame_seq != frame_seq) {
            let begin = Instant::now();
            stage.check_chain(note);
            let (vw, vh) = video_size;
            // Allow Anime4K even when RTX libs are loaded (e.g. RTX FrameGen/HDR or live switch from VSR -> Anime4K).
            let use_anime4k = parsed.anime4k && !anime4k_failed && !opts.app_scales && !opts.vsr;

            if use_anime4k && anime4k.is_none() {
                match Anime4kWgpu::new(device.clone(), queue.clone()) {
                    Ok(a) => anime4k = Some(a),
                    Err(e) => {
                        note(Note::Said(format!("Anime4K wgpu shaders unavailable ({e}), playing without Anime4K")));
                        anime4k_failed = true;
                    }
                }
            }
            if use_smooth && smooth.is_none() {
                let mut sm = SmoothWgpu::new(device.clone(), queue.clone());
                let eff_fps = (fps * f64::from(speed)).max(1.0);
                let rate = parsed
                    .display_fps
                    .map_or(2u32, |disp| (disp / eff_fps).round().clamp(2.0, 5.0) as u32);
                sm.set_fps(eff_fps);
                sm.set_rate(rate);
                smooth = Some(sm);
            }

            // Ensure base RGBA working texture exists when Smooth, Anime4K, or D3D11 zero-copy needs it.
            if (use_anime4k || use_smooth) && !zero_copy_active && have_yuv_uploaded && (fresh_frame || !use_smooth || work_tex.as_ref().is_none_or(|t| (t.w, t.h) != (vw, vh))) {
                let wk = ScratchTarget::ensure(&mut work_tex, &device, "wgpu-work", vw, vh);
                let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("wgpu-base-yuv") });
                video.draw_yuv(&mut enc, &wk.view);
                queue.submit([enc.finish()]);
            }

            if use_smooth && let Some(sm) = smooth.as_mut() {
                let eff_fps = (fps * f64::from(speed)).max(1.0);
                let rate = parsed
                    .display_fps
                    .map_or(2u32, |disp| (disp / eff_fps).round().clamp(2.0, 5.0) as u32);
                sm.set_fps(eff_fps);
                sm.set_rate(rate);
                if fresh_frame && let Some(wk) = work_tex.as_ref() {
                    if let Err(e) = sm.push(&wk.view, vw, vh, wall_ms) {
                        log::warn!("smooth_wgpu push: {e}");
                    }
                }
                if !paused {
                    sm.advance(wall_ms);
                }
            }

            let target_out_size = if stage.has_active_rtx() {
                (vw, vh)
            } else if use_anime4k {
                let want_x2 = !opts.app_scales && (opts.size.0 as f32) > (vw as f32) * 1.2 && (opts.size.1 as f32) > (vh as f32) * 1.2;
                if want_x2 { (vw * 2, vh * 2) } else { (vw, vh) }
            } else if cfg!(any(target_os = "ios", target_os = "android")) && opts.size.0 > 0 && opts.size.1 > 0 {
                // On mobile, cap oversized 4K+ output textures to the display's long edge (preserving
                // aspect ratio) so YUV->RGB downscales in one pass without wasting 4K RGBA8 VRAM.
                let max_edge = opts.size.0.max(opts.size.1).max(1920);
                let long_v = vw.max(vh);
                if long_v > max_edge {
                    let scale = f64::from(max_edge) / f64::from(long_v);
                    let ow = ((f64::from(vw) * scale).round() as u32).max(2) & !1;
                    let oh = ((f64::from(vh) * scale).round() as u32).max(2) & !1;
                    (ow, oh)
                } else {
                    (vw, vh)
                }
            } else {
                (vw, vh)
            };
            let (out_w, out_h) = target_out_size;

            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("wgpu-present") });
            let (out_tex_ref, out_view_ref) = ring.next_target(&device, out_w, out_h);

            let mut drew_stage = false;
            if use_smooth && let Some(sm) = smooth.as_ref() && sm.has_output() {
                if use_anime4k && let Some(a4k) = anime4k.as_mut() {
                    let sm_t = ScratchTarget::ensure(&mut smooth_tex, &device, "wgpu-sm-tmp", vw, vh);
                    sm.draw(&mut enc, &sm_t.view, wall_ms);
                    if a4k.run(&mut enc, &sm_t.view, (vw, vh), opts.size).is_ok() {
                        video.draw_rgba_tex(&mut enc, a4k.output_view(), out_view_ref);
                        drew_stage = true;
                    }
                } else {
                    sm.draw(&mut enc, out_view_ref, wall_ms);
                    drew_stage = true;
                }
            } else if use_anime4k && let Some(a4k) = anime4k.as_mut() && let Some(wk) = work_tex.as_ref() {
                if a4k.run(&mut enc, &wk.view, (vw, vh), opts.size).is_ok() {
                    video.draw_rgba_tex(&mut enc, a4k.output_view(), out_view_ref);
                    drew_stage = true;
                }
            }

            if !drew_stage {
                if zero_copy_active && let Some(wk) = work_tex.as_ref() {
                    video.draw_rgba_tex(&mut enc, &wk.view, out_view_ref);
                } else if have_yuv_uploaded {
                    video.draw_yuv(&mut enc, out_view_ref);
                }
            }

            video.draw_subtitle(&mut enc, out_view_ref);
            let out_tex = out_tex_ref.clone();
            queue.submit([enc.finish()]);

            if stage.has_active_rtx() {
                video.readback_rgba(&out_tex, out_w, out_h, &mut rtx_readback_buf)?;
                let _ = stage.process_rgba(
                    &rtx_readback_buf,
                    out_w,
                    out_h,
                    &shared,
                    begin,
                    fresh_frame,
                    &mut opts,
                    video_size,
                    fps,
                    f64::from(speed),
                    paused,
                    note,
                )?;
            } else {
                stage.publish(
                    &shared,
                    Frame {
                        w: out_w,
                        h: out_h,
                        rgba: Vec::new(),
                        hdr: false,
                        texture: Some(out_tex),
                    },
                    note,
                );
            }

            if let Some(p) = pace {
                let now = Instant::now();
                let next = match stage.last_swap {
                    Some(last) if now < last + p * 2 => last + p,
                    _ => now,
                };
                let t = Instant::now();
                wait_until(next);
                stage.stats.borrow_mut().swap += t.elapsed();
                stage.last_swap = Some(next);
                did_pace_sleep = true;
            }
            {
                let mut st = stage.stats.borrow_mut();
                let took = begin.elapsed();
                st.total += took;
                st.worst = st.worst.max(took);
            }
            stage.report_stats(note);
            drawn_frame_seq = frame_seq;
            needs_redraw = false;
        }

        // 6. State updates (4 Hz throttled for pos_ms).
        let now_state = ToldState {
            playing: !paused,
            buffering,
            pos_ms: if dur_ms > 0 { clock.clock_ms().clamp(0, dur_ms) } else { clock.clock_ms().max(0) },
            dur_ms,
            w: video_size.0,
            h: video_size.1,
        };
        let moved_only = ToldState { pos_ms: told.pos_ms, ..now_state } == told;
        if now_state != told && (!moved_only || told_at.elapsed() >= Duration::from_millis(250)) {
            told = now_state;
            told_at = Instant::now();
            note(Note::State {
                playing: now_state.playing,
                buffering: now_state.buffering,
                pos_ms: now_state.pos_ms,
                dur_ms: now_state.dur_ms,
                w: now_state.w,
                h: now_state.h,
            });
        }

        // 7. End playback cleanly.
        if demux_eof && q_empty && (!has_audio_stream || clock.queued_ms() <= 15) {
            note(Note::Ended);
            break Ok(());
        }

        // 8. Sleep until next frame/smooth tick/ctl (avoid double-sleep when pace already slept!).
        if did_pace_sleep && smooth_tick {
            if let Ok(In::Ctl(c)) = rx.try_recv() {
                if matches!(c, Ctl::Stop) {
                    break Ok(());
                }
                pending_ctl = Some(c);
            }
        } else {
            let wait_ms = if backgrounded {
                100
            } else if smooth_tick {
                pace.map_or(8, |p| p.as_millis().clamp(2, 16) as u64)
            } else if let Some(pts) = next_pts_ms && !paused && !buffering {
                let delta = pts - clock.clock_ms();
                delta.clamp(2, 16) as u64
            } else {
                16
            };
            if let Ok(In::Ctl(c)) = rx.recv_timeout(Duration::from_millis(wait_ms)) {
                if matches!(c, Ctl::Stop) {
                    break Ok(());
                }
                pending_ctl = Some(c);
            }
        }
    };

    pipe.abort_all();
    // Release GPU/CUDA/VAAPI/D3D11 interop objects BEFORE joining `demux_thread`,
    // which destroys FFmpeg's HW device contexts (notably NVIDIA CUDA `CUcontext`).
    hw_in_flight.clear();
    drop(cuda_bridge.take());
    drop(cuda_vk_buf.take());
    if let Some(mut imp) = vk_importer.take() {
        imp.clear();
    }
    drop(d3d11_blitter.take());
    drop(demux_thread.join());
    drain_to_pool(&mut pipe.queue.lock().unwrap(), &pool);
    drop(audio_out);
    if let Some(r) = stage.rtx.as_ref() {
        for p in stage.frames.take().into_iter().flat_map(|f| [f.prev, f.cur, f.mid]) {
            r.cuda.free(p);
        }
        if let Some(u) = stage.up.take() {
            r.cuda.free(u.input);
            r.cuda.free(u.output);
        }
        if let Some(h) = stage.hdr.take() {
            r.cuda.free(h.input);
            r.cuda.free(h.output);
        }
    }

    res
}

#[cfg(test)]
mod vulkan_tests {
    use super::*;
    use crate::video_wgpu::{OutputRing, VideoWgpu};

    fn vulkan_device() -> Option<(String, wgpu::Device, wgpu::Queue)> {
        static INIT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = INIT_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::VULKAN;
        desc.flags.remove(wgpu::InstanceFlags::DEBUG);
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let info = adapter.get_info();
        if info.backend != wgpu::Backend::Vulkan {
            return None;
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("vulkan-test"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            experimental_features: Default::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: Default::default(),
        }))
        .ok()?;
        Some((format!("{} ({:?})", info.name, info.backend), device, queue))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wgpu_vulkan_yuv420p_and_yuv420p10_render_accurate_colors_upright() {
        let Some((name, device, queue)) = vulkan_device() else {
            eprintln!("Vulkan adapter unavailable, skipping test");
            return;
        };
        println!("Vulkan test running on: {name}");

        let (vw, vh) = (128u32, 64u32);
        let (uvw, uvh) = (vw / 2, vh / 2);
        let mut video = VideoWgpu::new(device.clone(), queue.clone());
        let mut ring = OutputRing::new();

        // 1. 8-bit YUV420P: top half BT.709 red (Y=63,U=102,V=240), bottom half blue (Y=32,U=240,V=118)
        let mut y = vec![0u8; (vw * vh) as usize];
        let mut u = vec![0u8; (uvw * uvh) as usize];
        let mut v = vec![0u8; (uvw * uvh) as usize];
        for row in 0..vh as usize {
            y[row * vw as usize..(row + 1) * vw as usize].fill(if row < vh as usize / 2 { 63 } else { 32 });
        }
        for row in 0..uvh as usize {
            let (uv_v, vv) = if row < uvh as usize / 2 { (102u8, 240u8) } else { (240u8, 118u8) };
            u[row * uvw as usize..(row + 1) * uvw as usize].fill(uv_v);
            v[row * uvw as usize..(row + 1) * uvw as usize].fill(vv);
        }
        video.upload_yuv_planar(vw, vh, uvw, uvh, 8, 0, 0, false, vw as i32, uvw as i32, &y, &u, &v);
        let mut enc = device.create_command_encoder(&Default::default());
        let (tex, view) = ring.next_target(&device, vw, vh);
        video.draw_yuv(&mut enc, view);
        let out_tex = tex.clone();
        queue.submit([enc.finish()]);
        let mut px = Vec::new();
        video.readback_rgba(&out_tex, vw, vh, &mut px).unwrap();

        let top_idx = (4 * vw as usize + vw as usize / 2) * 4;
        let bot_idx = ((vh as usize - 4) * vw as usize + vw as usize / 2) * 4;
        assert_eq!(px[top_idx + 3], 255);
        assert!(px[top_idx] > 180 && px[top_idx + 2] < 60, "YUV420P expected top red, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx + 2] > 180 && px[bot_idx] < 60, "YUV420P expected bottom blue, got {:?}", &px[bot_idx..bot_idx + 4]);

        // 2. 10-bit YUV420P10LE (values in 0..1023)
        let mut y10 = vec![0u8; (vw * vh * 2) as usize];
        let mut u10 = vec![0u8; (uvw * uvh * 2) as usize];
        let mut v10 = vec![0u8; (uvw * uvh * 2) as usize];
        for row in 0..vh as usize {
            let val = (if row < vh as usize / 2 { 63u16 * 4 } else { 32u16 * 4 }).to_le_bytes();
            for col in 0..vw as usize {
                let i = (row * vw as usize + col) * 2;
                y10[i..i + 2].copy_from_slice(&val);
            }
        }
        for row in 0..uvh as usize {
            let (uv_v, vv) = if row < uvh as usize / 2 { (102u16 * 4, 240u16 * 4) } else { (240u16 * 4, 118u16 * 4) };
            for col in 0..uvw as usize {
                let i = (row * uvw as usize + col) * 2;
                u10[i..i + 2].copy_from_slice(&uv_v.to_le_bytes());
                v10[i..i + 2].copy_from_slice(&vv.to_le_bytes());
            }
        }
        video.upload_yuv_planar(vw, vh, uvw, uvh, 10, 0, 0, false, vw as i32, uvw as i32, &y10, &u10, &v10);
        let mut enc = device.create_command_encoder(&Default::default());
        let (tex, view) = ring.next_target(&device, vw, vh);
        video.draw_yuv(&mut enc, view);
        let out_tex = tex.clone();
        queue.submit([enc.finish()]);
        video.readback_rgba(&out_tex, vw, vh, &mut px).unwrap();

        assert_eq!(px[top_idx + 3], 255);
        assert!(px[top_idx] > 180 && px[top_idx + 2] < 60, "YUV420P10 expected top red, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx + 2] > 180 && px[bot_idx] < 60, "YUV420P10 expected bottom blue, got {:?}", &px[bot_idx..bot_idx + 4]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wgpu_vulkan_nv12_and_p010_render_accurate_colors_upright() {
        let Some((_name, device, queue)) = vulkan_device() else {
            return;
        };
        let (vw, vh) = (128u32, 64u32);
        let (uvw, uvh) = (vw / 2, vh / 2);
        let mut video = VideoWgpu::new(device.clone(), queue.clone());
        let mut ring = OutputRing::new();
        let mut px = Vec::new();

        // 1. NV12: top green (BT.709 Y=173, U=42, V=26), bottom magenta (Y=78, U=214, V=230)
        let mut nv12_y = vec![0u8; (vw * vh) as usize];
        let mut nv12_uv = vec![0u8; (uvw * uvh * 2) as usize];
        for row in 0..vh as usize {
            nv12_y[row * vw as usize..(row + 1) * vw as usize].fill(if row < vh as usize / 2 { 173 } else { 78 });
        }
        for row in 0..uvh as usize {
            let (u, v) = if row < uvh as usize / 2 { (42u8, 26u8) } else { (214u8, 230u8) };
            for col in 0..uvw as usize {
                let i = (row * uvw as usize + col) * 2;
                nv12_uv[i] = u;
                nv12_uv[i + 1] = v;
            }
        }
        video.upload_nv12_p010(vw, vh, uvw, uvh, 8, 0, 0, false, vw as i32, uvw as i32, &nv12_y, &nv12_uv);
        let mut enc = device.create_command_encoder(&Default::default());
        let (tex, view) = ring.next_target(&device, vw, vh);
        video.draw_yuv(&mut enc, view);
        let out_tex = tex.clone();
        queue.submit([enc.finish()]);
        video.readback_rgba(&out_tex, vw, vh, &mut px).unwrap();

        let top_idx = (4 * vw as usize + vw as usize / 2) * 4;
        let bot_idx = ((vh as usize - 4) * vw as usize + vw as usize / 2) * 4;
        assert!(px[top_idx + 1] > 180 && px[top_idx] < 60 && px[top_idx + 2] < 60, "NV12 expected top green, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx] > 180 && px[bot_idx + 2] > 180 && px[bot_idx + 1] < 60, "NV12 expected bottom magenta, got {:?}", &px[bot_idx..bot_idx + 4]);

        // 2. P010LE (10-bit << 6)
        let mut p010_y = vec![0u8; (vw * vh * 2) as usize];
        let mut p010_uv = vec![0u8; (uvw * uvh * 4) as usize];
        for row in 0..vh as usize {
            let y10 = if row < vh as usize / 2 { 173u16 * 4 } else { 78u16 * 4 };
            let bytes = (y10 << 6).to_le_bytes();
            for col in 0..vw as usize {
                let i = (row * vw as usize + col) * 2;
                p010_y[i..i + 2].copy_from_slice(&bytes);
            }
        }
        for row in 0..uvh as usize {
            let (u10, v10) = if row < uvh as usize / 2 { (42u16 * 4, 26u16 * 4) } else { (214u16 * 4, 230u16 * 4) };
            let ub = (u10 << 6).to_le_bytes();
            let vb = (v10 << 6).to_le_bytes();
            for col in 0..uvw as usize {
                let i = (row * uvw as usize + col) * 4;
                p010_uv[i..i + 2].copy_from_slice(&ub);
                p010_uv[i + 2..i + 4].copy_from_slice(&vb);
            }
        }
        video.upload_nv12_p010(vw, vh, uvw, uvh, 10, 0, 0, false, vw as i32, uvw as i32, &p010_y, &p010_uv);
        let mut enc = device.create_command_encoder(&Default::default());
        let (tex, view) = ring.next_target(&device, vw, vh);
        video.draw_yuv(&mut enc, view);
        let out_tex = tex.clone();
        queue.submit([enc.finish()]);
        video.readback_rgba(&out_tex, vw, vh, &mut px).unwrap();

        assert!(px[top_idx + 1] > 180 && px[top_idx] < 60 && px[top_idx + 2] < 60, "P010 expected top green, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx] > 180 && px[bot_idx + 2] > 180 && px[bot_idx + 1] < 60, "P010 expected bottom magenta, got {:?}", &px[bot_idx..bot_idx + 4]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wgpu_vulkan_rgba_opaque_and_ass_subtitle_composite() {
        let Some((_name, device, queue)) = vulkan_device() else {
            return;
        };
        let (vw, vh) = (256u32, 128u32);
        let mut video = VideoWgpu::new(device.clone(), queue.clone());
        let mut ring = OutputRing::new();

        // Source RGBA texture with alpha = 0 (simulating D3D11 VideoProcessorBlt quirk)
        let mut rgba_in = vec![0u8; (vw * vh * 4) as usize];
        for row in 0..vh as usize {
            let (r, b) = if row < vh as usize / 2 { (250u8, 5u8) } else { (5u8, 250u8) };
            for col in 0..vw as usize {
                let i = (row * vw as usize + col) * 4;
                rgba_in[i] = r;
                rgba_in[i + 2] = b;
            }
        }
        let src_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test-src-rgba"),
            size: wgpu::Extent3d { width: vw, height: vh, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            src_tex.as_image_copy(),
            &rgba_in,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(vw * 4), rows_per_image: Some(vh) },
            wgpu::Extent3d { width: vw, height: vh, depth_or_array_layers: 1 },
        );
        let src_view = src_tex.create_view(&Default::default());

        let mut comp = AssCompositor::new();
        let doc = holo_media::ass::SubtitleDoc::parse_ass(
            "[Script Info]\nPlayResX: 256\nPlayResY: 128\n\n[V4+ Styles]\n\
             Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
             Style: Default,Sans,40,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,1,0,0,0,100,100,0,0,1,1,0,2,8,8,8,1\n\n\
             [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
             Dialogue: 0,0:00:00.00,0:00:05.00,Default,,0,0,0,,HELLO\n",
        );
        let (sw, sh, srgba, _) = comp.render(&doc, 1000, 0, vw, vh, 100).expect("ASS subtitle renders");
        video.upload_subtitle(sw, sh, srgba);

        let mut enc = device.create_command_encoder(&Default::default());
        let (tex, view) = ring.next_target(&device, vw, vh);
        video.draw_rgba_tex(&mut enc, &src_view, view);
        video.draw_subtitle(&mut enc, view);
        let out_tex = tex.clone();
        queue.submit([enc.finish()]);

        let mut px = Vec::new();
        video.readback_rgba(&out_tex, vw, vh, &mut px).unwrap();

        let top_idx = (4 * vw as usize + vw as usize / 2) * 4;
        let bot_idx = ((vh as usize - 4) * vw as usize + 4) * 4;
        assert_eq!(px[top_idx + 3], 255, "draw_rgba_tex must force alpha=255");
        assert!(px[top_idx] > 240 && px[top_idx + 2] < 15);
        assert!(px[bot_idx + 2] > 240 && px[bot_idx] < 15);
        let white_sub_px = (vh as usize / 2..vh as usize)
            .flat_map(|r| (vw as usize / 4..3 * vw as usize / 4).map(move |c| (r * vw as usize + c) * 4))
            .filter(|&i| px[i] > 180 && px[i + 1] > 180 && px[i + 2] > 180)
            .count();
        assert!(white_sub_px >= 20, "expected white ASS subtitle pixels, got {white_sub_px}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wgpu_vulkan_anime4k_compiles_and_runs_all_passes() {
        let Some((_name, device, queue)) = vulkan_device() else {
            return;
        };
        let (vw, vh) = (128u32, 128u32);
        let mut a4k = Anime4kWgpu::new(device.clone(), queue.clone()).expect("Anime4kWgpu compiles on Vulkan");
        let mut video = VideoWgpu::new(device.clone(), queue.clone());
        let mut ring = OutputRing::new();

        // Draw diagonal bright line on dark background
        let mut src_px = vec![16u8; (vw * vh * 4) as usize];
        for y in 0..vh as usize {
            for x in 0..vw as usize {
                let i = (y * vw as usize + x) * 4;
                if (x as i32 - y as i32).abs() <= 2 {
                    src_px[i] = 240;
                    src_px[i + 1] = 220;
                    src_px[i + 2] = 200;
                }
                src_px[i + 3] = 255;
            }
        }
        let src_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("a4k-test-in"),
            size: wgpu::Extent3d { width: vw, height: vh, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            src_tex.as_image_copy(),
            &src_px,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(vw * 4), rows_per_image: Some(vh) },
            wgpu::Extent3d { width: vw, height: vh, depth_or_array_layers: 1 },
        );
        let src_view = src_tex.create_view(&Default::default());

        let mut enc = device.create_command_encoder(&Default::default());
        let (ow, oh) = a4k.run(&mut enc, &src_view, (vw, vh), (vw * 2, vh * 2)).expect("Anime4kWgpu 2x run");
        assert_eq!((ow, oh), (vw * 2, vh * 2));
        let (out_t, out_v) = ring.next_target(&device, ow, oh);
        video.draw_rgba_tex(&mut enc, a4k.output_view(), out_v);
        let out_tex = out_t.clone();
        queue.submit([enc.finish()]);

        let mut px = Vec::new();
        video.readback_rgba(&out_tex, ow, oh, &mut px).unwrap();
        let diag = (128 * ow as usize + 128) * 4;
        let corner = (10 * ow as usize + 200) * 4;
        assert!(px[diag] > 180, "expected bright upscaled diagonal line, got {:?}", &px[diag..diag + 4]);
        assert!(px[corner] < 40, "expected dark background away from line, got {:?}", &px[corner..corner + 4]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wgpu_vulkan_smooth_compiles_and_interpolates() {
        let Some((_name, device, queue)) = vulkan_device() else {
            return;
        };
        let (vw, vh) = (128u32, 128u32);
        let mut sm = SmoothWgpu::new(device.clone(), queue.clone());
        sm.set_fps(24.0);
        sm.set_rate(2);

        let make_box = |bx: usize| -> wgpu::Texture {
            let mut px = vec![10u8; (vw * vh * 4) as usize];
            for y in 40..88 {
                for x in bx..(bx + 24) {
                    let i = (y * vw as usize + x) * 4;
                    px[i] = 240;
                    px[i + 1] = 240;
                    px[i + 2] = 240;
                }
            }
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("sm-test-in"),
                size: wgpu::Extent3d { width: vw, height: vh, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                tex.as_image_copy(),
                &px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(vw * 4), rows_per_image: Some(vh) },
                wgpu::Extent3d { width: vw, height: vh, depth_or_array_layers: 1 },
            );
            tex
        };

        let f0 = make_box(24);
        let f1 = make_box(40);
        let f2 = make_box(56);
        let v0 = f0.create_view(&Default::default());
        let v1 = f1.create_view(&Default::default());
        let v2 = f2.create_view(&Default::default());

        sm.push(&v0, vw, vh, 0.0).unwrap();
        sm.push(&v1, vw, vh, 42.0).unwrap();
        sm.settle(42.0);
        sm.push(&v2, vw, vh, 84.0).unwrap();
        sm.settle(84.0);
        assert!(sm.has_output(), "SmoothWgpu must produce turn after 3 frames");

        let mut video = VideoWgpu::new(device.clone(), queue.clone());
        let mut ring = OutputRing::new();
        let mut enc = device.create_command_encoder(&Default::default());
        let (out_t, out_v) = ring.next_target(&device, vw, vh);
        sm.draw(&mut enc, out_v, 105.0);
        let out_tex = out_t.clone();
        queue.submit([enc.finish()]);

        let mut px = Vec::new();
        video.readback_rgba(&out_tex, vw, vh, &mut px).unwrap();
        let px_slice = px.as_slice();
        let center_brightness: u32 = (44..84)
            .flat_map(|y| (24..88).map(move |x| px_slice[(y * vw as usize + x) * 4] as u32))
            .max()
            .unwrap_or(0);
        assert!(center_brightness > 150, "expected bright interpolated box pixel, got max={center_brightness}");
    }
}
