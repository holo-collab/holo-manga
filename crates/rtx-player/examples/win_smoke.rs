//! Smoke test for `holo-ffmpeg.dll` + `holo-av1` (`rav1d`) + `holo-media` (`AssCompositor`)
//! + `wasapi::AudioOutput` on Windows.
//!
//! Usage: `win_smoke <holo-ffmpeg.dll> <clip1> [clip2 ...]`

use holo_av1::Av1Decoder;
use holo_media::ass::SubtitleDoc;
use holo_media::ass_render::AssCompositor;
use holo_rtx_player::ff::{
    BufferPool, FfD3D11Blitter, FfEvent, FfLibrary, FfStream, HOLO_FF_TRACK_AUDIO, HOLO_FF_TRACK_SUB,
};
use holo_rtx_player::wasapi::AudioOutput;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn check_clip(lib: &FfLibrary, pool: &BufferPool, path: &str) -> Result<(), String> {
    let ff = FfStream::open(lib, path, "", "", "", 0, false)?;
    let info = ff.info()?;
    let audio_tracks = ff.tracks(HOLO_FF_TRACK_AUDIO, info.num_audio);
    let sub_tracks = ff.tracks(HOLO_FF_TRACK_SUB, info.num_sub);
    let attachments = ff.attachments(info.num_attachments);
    println!(
        "clip={path}: {}x{} fps={:.2} dur_ms={} codec={} hw={} av1={} audio={} sub={} fonts={}",
        info.w, info.h, info.fps, info.dur_ms, info.video_codec,
        if info.hwaccel { "d3d11va" } else { "sw" },
        info.video_is_av1, audio_tracks.len(), sub_tracks.len(), attachments.len()
    );
    if info.w == 0 || info.h == 0 {
        return Err(format!("{path}: missing video dimensions"));
    }

    let mut comp = AssCompositor::new();
    for a in &attachments {
        comp.add_embedded_font(&a.name, a.data.clone());
    }
    let mut sub_docs: HashMap<i32, SubtitleDoc> = HashMap::new();
    for s in &sub_tracks {
        let doc = if s.is_ass && !s.extradata.is_empty() {
            SubtitleDoc::parse_ass(&String::from_utf8_lossy(&s.extradata))
        } else {
            SubtitleDoc::default()
        };
        sub_docs.insert(s.id, doc);
    }

    let mut av1 = if info.video_is_av1 {
        Some(Av1Decoder::open(info.w, info.h, true, 4, 2)?)
    } else {
        None
    };

    let mut yuv_frames = 0usize;
    let mut bpc_seen = 0u8;
    let mut audio_samples = 0usize;
    let mut sub_pkts = 0usize;

    loop {
        match ff.read_event_pooled(pool)? {
            FfEvent::VideoYuv { w, h, bpc, semiplanar, y, u, v, .. } => {
                if w == 0 || h == 0 || y.is_empty() || u.is_empty() || (!semiplanar && v.is_empty()) {
                    return Err(format!("{path}: empty YUV planes"));
                }
                bpc_seen = bpc_seen.max(bpc);
                yuv_frames += 1;
                pool.put(y);
                pool.put(u);
                pool.put(v);
            }
            FfEvent::VideoD3D11 { .. } | FfEvent::VideoCuda { .. } | FfEvent::VideoDmaBuf { .. } | FfEvent::VideoIoSurface { .. } => {
                yuv_frames += 1;
            }
            FfEvent::VideoAv1 { pts_ms, data, .. } => {
                if let Some(dec) = av1.as_mut() {
                    let mut out = Vec::new();
                    dec.decode_packet(&data, pts_ms * 1000, &mut out);
                    for f in out {
                        if f.planes().is_none() {
                            return Err(format!("{path}: AV1 frame has no planes"));
                        }
                        bpc_seen = bpc_seen.max(f.bpc());
                        yuv_frames += 1;
                    }
                }
            }
            FfEvent::AudioPcm { samples, .. } => {
                audio_samples += samples.len();
            }
            FfEvent::SubPkt { track_id, pts_ms, dur_ms, is_ass, data } => {
                sub_pkts += 1;
                if let Some(doc) = sub_docs.get_mut(&track_id) {
                    let text = String::from_utf8_lossy(&data);
                    let end_ms = pts_ms + dur_ms.max(400);
                    if is_ass {
                        doc.push_mkv_ass_packet(pts_ms, end_ms, text.trim_start());
                    } else {
                        doc.push_plain_cue(pts_ms, end_ms, &text);
                    }
                }
            }
            FfEvent::SubBitmap { .. } => {
                sub_pkts += 1;
            }
            FfEvent::Eof => {
                if let Some(dec) = av1.as_mut() {
                    let mut out = Vec::new();
                    dec.drain_eof(&mut out);
                    yuv_frames += out.len();
                }
                break;
            }
        }
    }

    if yuv_frames == 0 {
        return Err(format!("{path}: decoded 0 video frames"));
    }
    if !audio_tracks.is_empty() && audio_samples == 0 {
        return Err(format!("{path}: decoded 0 audio samples"));
    }
    if !sub_tracks.is_empty() {
        if sub_pkts == 0 {
            return Err(format!("{path}: saw 0 subtitle packets"));
        }
        let doc = sub_docs.values().find(|d| !d.cues.is_empty()).ok_or_else(|| format!("{path}: parsed 0 subtitle cues"))?;
        let mid_ms = (doc.cues[0].start_ms + doc.cues[0].end_ms) / 2;
        let (sw, sh, rgba, _) = comp.render(doc, mid_ms, 0, info.w, info.h, 100).ok_or_else(|| format!("{path}: compositor rendered None"))?;
        let lit = rgba.chunks_exact(4).filter(|px| px[3] > 20).count();
        if lit == 0 {
            return Err(format!("{path}: compositor rasterized 0 opaque subtitle pixels ({sw}x{sh})"));
        }
        println!("  subtitle OK: {sw}x{sh} lit_px={lit}");
    }

    // Verify seek works cleanly and emits post-seek frame
    ff.seek(500)?;
    if let Some(dec) = av1.as_mut() {
        dec.flush();
    }
    let mut post_seek_frames = 0usize;
    for _ in 0..400 {
        match ff.read_event_pooled(pool)? {
            FfEvent::VideoYuv { y, u, v, .. } => {
                pool.put(y);
                pool.put(u);
                pool.put(v);
                post_seek_frames += 1;
                break;
            }
            FfEvent::VideoD3D11 { .. } | FfEvent::VideoCuda { .. } | FfEvent::VideoDmaBuf { .. } | FfEvent::VideoIoSurface { .. } => {
                post_seek_frames += 1;
                break;
            }
            FfEvent::VideoAv1 { pts_ms, data, .. } => {
                if let Some(dec) = av1.as_mut() {
                    let mut out = Vec::new();
                    dec.decode_packet(&data, pts_ms * 1000, &mut out);
                    if !out.is_empty() {
                        post_seek_frames += out.len();
                        break;
                    }
                }
            }
            FfEvent::Eof => {
                if let Some(dec) = av1.as_mut() {
                    let mut out = Vec::new();
                    dec.drain_eof(&mut out);
                    post_seek_frames += out.len();
                }
                break;
            }
            _ => {}
        }
    }
    if post_seek_frames == 0 {
        return Err(format!("{path}: no video frame after seek(500)"));
    }
    println!("  OK: frames={yuv_frames} bpc={bpc_seen} audio_samples={audio_samples} sub_pkts={sub_pkts} post_seek={post_seek_frames}");
    Ok(())
}

fn check_hls_self(lib: &FfLibrary, pool: &BufferPool, dir: &Path) -> Result<(), String> {
    let files: HashMap<String, Vec<u8>> = std::fs::read_dir(dir)
        .map_err(|e| format!("read hls dir {}: {e}", dir.display()))?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            std::fs::read(e.path()).ok().map(|b| (name, b))
        })
        .collect();
    if !files.contains_key("index.m3u8") {
        return Err(format!("missing index.m3u8 in {}", dir.display()));
    }

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("bind local hls server: {e}"))?;
    let addr = listener.local_addr().map_err(|e| format!("local_addr: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| format!("set_nonblocking: {e}"))?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = stop.clone();
    let files = Arc::new(files);
    let files_srv = files.clone();

    let srv = std::thread::spawn(move || {
        while !stop_srv.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let files_c = files_srv.clone();
                    std::thread::spawn(move || {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        loop {
                            let mut buf = Vec::new();
                            let mut tmp = [0u8; 4096];
                            let head_end = loop {
                                match stream.read(&mut tmp) {
                                    Ok(0) | Err(_) => break buf.len(),
                                    Ok(n) => {
                                        buf.extend_from_slice(&tmp[..n]);
                                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                            break p + 4;
                                        }
                                        if buf.len() > 32768 {
                                            break buf.len();
                                        }
                                    }
                                }
                            };
                            if buf.is_empty() {
                                return;
                            }
                            let head = String::from_utf8_lossy(&buf[..head_end]);
                            let mut lines = head.lines();
                            let req_line = lines.next().unwrap_or("");
                            let path = req_line.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/');
                            let path = path.split('?').next().unwrap_or("");
                            let mut referer_ok = false;
                            let mut ua_ok = false;
                            let mut want_close = false;
                            for l in lines {
                                if let Some((k, v)) = l.split_once(':') {
                                    if k.eq_ignore_ascii_case("referer") && v.trim().starts_with("https://kwik.cx") {
                                        referer_ok = true;
                                    }
                                    if k.eq_ignore_ascii_case("user-agent") && !v.trim().is_empty() && !v.trim().starts_with("Lavf") {
                                        ua_ok = true;
                                    }
                                    if k.eq_ignore_ascii_case("connection") && v.trim().eq_ignore_ascii_case("close") {
                                        want_close = true;
                                    }
                                }
                            }
                            eprintln!("[hls-srv] {req_line} (ref_ok={referer_ok} ua_ok={ua_ok} close={want_close})");
                            if !referer_ok || !ua_ok {
                                eprintln!("[hls-srv] 403 for {path} (ref_ok={referer_ok} ua_ok={ua_ok})");
                                let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\nConnection: close\r\n\r\nforbidden";
                                let _ = stream.write_all(resp.as_bytes());
                                return;
                            }
                            let lookup = if path == "stream_no_ext" { "index.m3u8" } else { path };
                            if let Some(body) = files_c.get(lookup) {
                                let ctype = if path == "stream_no_ext" {
                                    "text/plain"
                                } else if lookup.ends_with(".m3u8") {
                                    "application/vnd.apple.mpegurl"
                                } else {
                                    "application/octet-stream"
                                };
                                let conn = if want_close { "close" } else { "keep-alive" };
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: {conn}\r\n\r\n",
                                    body.len()
                                );
                                if stream.write_all(hdr.as_bytes()).is_err() || stream.write_all(body).is_err() {
                                    eprintln!("[hls-srv] write err for {path}");
                                    return;
                                }
                                let _ = stream.flush();
                            } else {
                                eprintln!("[hls-srv] 404 for {path}");
                                let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found";
                                let _ = stream.write_all(resp.as_bytes());
                                return;
                            }
                            if want_close {
                                return;
                            }
                        }
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    for ep in ["index.m3u8", "stream_no_ext"] {
        let url = format!("http://{addr}/{ep}");
        eprintln!("[hls-self] testing {url}");
        check_url(lib, pool, &url, "", "https://kwik.cx/", "", None, 120, None)?;
        let _ = std::io::stdout().flush();
    }

    stop.store(true, Ordering::Release);
    let _ = srv.join();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn check_url(
    lib: &FfLibrary,
    pool: &BufferPool,
    url: &str,
    ua: &str,
    referer: &str,
    headers_crlf: &str,
    ext_audio_url: Option<&str>,
    max_frames: usize,
    seek_ms: Option<i64>,
) -> Result<(), String> {
    let t0 = Instant::now();
    let ext_open_thread = ext_audio_url.filter(|s| !s.is_empty()).map(|au| {
        let lib_c = lib.clone();
        let au_c = au.to_string();
        let hdr_c = headers_crlf.to_string();
        let ua_c = ua.to_string();
        let ref_c = referer.to_string();
        std::thread::spawn(move || FfStream::open(&lib_c, &au_c, &hdr_c, &ua_c, &ref_c, 0, true))
    });

    let ff = FfStream::open(lib, url, headers_crlf, ua, referer, 0, false)?;
    let info = ff.info()?;
    let ext_audio = match ext_open_thread {
        Some(h) => Some(h.join().map_err(|_| "ext audio open thread panicked".to_string())??),
        None => None,
    };
    let open_ms = t0.elapsed().as_millis();
    println!(
        "url={url}: {}x{} fps={:.2} dur_ms={} codec={} hw={} av1={} audio={} sub={} open_ms={open_ms}",
        info.w,
        info.h,
        info.fps,
        info.dur_ms,
        info.video_codec,
        if info.hwaccel { "d3d11va" } else { "sw" },
        info.video_is_av1,
        info.num_audio,
        info.num_sub
    );
    if info.w == 0 || info.h == 0 {
        return Err(format!("{url}: missing video dimensions"));
    }

    let ext_samples = Arc::new(AtomicUsize::new(0));
    let ext_stop = Arc::new(AtomicBool::new(false));
    let (ext_abort, ext_thread) = if let Some(ea) = ext_audio {
        let abort = ea.abort_handle();
        let samples_c = ext_samples.clone();
        let stop_c = ext_stop.clone();
        let h = std::thread::spawn(move || -> Result<(), String> {
            while !stop_c.load(Ordering::Acquire) {
                match ea.read_event() {
                    Ok(FfEvent::AudioPcm { samples, .. }) => {
                        samples_c.fetch_add(samples.len(), Ordering::Relaxed);
                    }
                    Ok(FfEvent::Eof) => break,
                    Ok(_) => {}
                    Err(e) => {
                        if stop_c.load(Ordering::Acquire) {
                            break;
                        }
                        return Err(format!("ext audio read error: {e}"));
                    }
                }
            }
            Ok(())
        });
        (Some(abort), Some(h))
    } else {
        (None, None)
    };

    let mut yuv_frames = 0usize;
    let mut audio_samples = 0usize;
    let mut first_frame_ms = None;
    let read_t0 = Instant::now();
    for _ in 0..(max_frames.max(10) * 8) {
        match ff.read_event_pooled(pool)? {
            FfEvent::VideoYuv { w, h, y, u, v, .. } => {
                if w == 0 || h == 0 {
                    return Err(format!("{url}: zero frame size"));
                }
                if first_frame_ms.is_none() {
                    first_frame_ms = Some(t0.elapsed().as_millis());
                }
                yuv_frames += 1;
                pool.put(y);
                pool.put(u);
                pool.put(v);
            }
            FfEvent::VideoD3D11 { w, h, .. }
            | FfEvent::VideoCuda { w, h, .. }
            | FfEvent::VideoDmaBuf { w, h, .. }
            | FfEvent::VideoIoSurface { w, h, .. } => {
                if w == 0 || h == 0 {
                    return Err(format!("{url}: zero hw frame size"));
                }
                if first_frame_ms.is_none() {
                    first_frame_ms = Some(t0.elapsed().as_millis());
                }
                yuv_frames += 1;
            }
            FfEvent::VideoAv1 { .. } => {
                if first_frame_ms.is_none() {
                    first_frame_ms = Some(t0.elapsed().as_millis());
                }
                yuv_frames += 1;
            }
            FfEvent::AudioPcm { samples, .. } => {
                audio_samples += samples.len();
            }
            FfEvent::SubPkt { .. } | FfEvent::SubBitmap { .. } => {}
            FfEvent::Eof => break,
        }
        let cur_ext = ext_samples.load(Ordering::Relaxed);
        if yuv_frames >= max_frames && ((info.num_audio == 0 && ext_thread.is_none()) || (audio_samples + cur_ext) > 0) {
            break;
        }
    }
    let read_ms = read_t0.elapsed().as_millis();

    let mut post_seek = 0usize;
    if let Some(target) = seek_ms {
        ff.seek(target)?;
        for _ in 0..400 {
            match ff.read_event_pooled(pool)? {
                FfEvent::VideoYuv { y, u, v, .. } => {
                    pool.put(y);
                    pool.put(u);
                    pool.put(v);
                    post_seek += 1;
                    break;
                }
                FfEvent::VideoD3D11 { .. }
                | FfEvent::VideoCuda { .. }
                | FfEvent::VideoDmaBuf { .. }
                | FfEvent::VideoIoSurface { .. }
                | FfEvent::VideoAv1 { .. } => {
                    post_seek += 1;
                    break;
                }
                FfEvent::Eof => break,
                _ => {}
            }
        }
        if post_seek == 0 {
            ext_stop.store(true, Ordering::Release);
            if let Some(ab) = ext_abort {
                ab.abort();
            }
            return Err(format!("{url}: 0 frames after seek({target})"));
        }
    }

    ext_stop.store(true, Ordering::Release);
    if let Some(ab) = ext_abort {
        ab.abort();
    }
    if let Some(h) = ext_thread {
        h.join().map_err(|_| "ext audio thread panicked".to_string())??;
    }
    let total_audio = audio_samples + ext_samples.load(Ordering::Relaxed);
    if yuv_frames == 0 {
        return Err(format!("{url}: decoded 0 video frames"));
    }
    if (info.num_audio > 0 || ext_audio_url.is_some_and(|s| !s.is_empty())) && total_audio == 0 {
        return Err(format!("{url}: decoded 0 audio samples"));
    }
    println!(
        "  URL OK: open_ms={open_ms} first_frame_ms={} read_ms={read_ms} hw={} frames={yuv_frames} audio_samples={total_audio} post_seek={post_seek}",
        first_frame_ms.unwrap_or(0),
        if info.hwaccel { "d3d11va" } else { "sw" },
    );
    Ok(())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        return Err("usage: win_smoke <holo-ffmpeg.dll> <clip | --hls-self <dir> | --url <url> [--ua ..] [--referer ..] [--header ..] [--audio ..]>...".into());
    }
    let dll = PathBuf::from(&args[0]);
    let lib = FfLibrary::load(Some(&dll))?;
    println!("Loaded: {}", lib.version());

    let blitter = FfD3D11Blitter::new(&lib);
    println!("D3D11 Blitter handle ready: {}", blitter.is_ok());
    if let Ok(b) = &blitter {
        println!("D3D11 Blitter initial shared_handle: {:?}", b.shared_handle());
    }
    drop(blitter);

    let pool = BufferPool::default();
    let audio_out = AudioOutput::start(0, false);
    let clock = audio_out.clock();
    clock.set_buffering(false);
    std::thread::sleep(Duration::from_millis(25));
    let elapsed_ms = clock.clock_ms();
    if elapsed_ms < 10 {
        return Err(format!("clock did not advance: {elapsed_ms}"));
    }
    println!("Clock OK: advanced {elapsed_ms} ms in 25 ms");

    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--hls-self" => {
                let dir = args.get(i + 1).ok_or("--hls-self needs a dir")?;
                check_hls_self(&lib, &pool, Path::new(dir))?;
                i += 2;
            }
            "--url" => {
                let url = args.get(i + 1).ok_or("--url needs a url")?;
                i += 2;
                let mut ua = String::new();
                let mut referer = String::new();
                let mut hdrs = String::new();
                let mut audio: Option<String> = None;
                let mut max_frames = 12usize;
                let mut seek_ms: Option<i64> = None;
                while i < args.len() {
                    match args[i].as_str() {
                        "--ua" => {
                            ua = args.get(i + 1).cloned().unwrap_or_default();
                            i += 2;
                        }
                        "--referer" => {
                            referer = args.get(i + 1).cloned().unwrap_or_default();
                            i += 2;
                        }
                        "--header" => {
                            if let Some(h) = args.get(i + 1) {
                                hdrs.push_str(h);
                                hdrs.push_str("\r\n");
                            }
                            i += 2;
                        }
                        "--audio" => {
                            audio = args.get(i + 1).cloned();
                            i += 2;
                        }
                        "--max-frames" => {
                            max_frames = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(12);
                            i += 2;
                        }
                        "--seek" => {
                            seek_ms = args.get(i + 1).and_then(|s| s.parse().ok());
                            i += 2;
                        }
                        _ => break,
                    }
                }
                check_url(&lib, &pool, url, &ua, &referer, &hdrs, audio.as_deref(), max_frames, seek_ms)?;
            }
            clip => {
                check_clip(&lib, &pool, clip)?;
                i += 1;
            }
        }
    }
    println!("ALL CLIPS PASSED");
    Ok(())
}
