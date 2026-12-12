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
use std::path::PathBuf;
use std::time::Duration;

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
            FfEvent::VideoD3D11 { .. } => {
                yuv_frames += 1;
            }
            FfEvent::VideoAv1 { pts_ms, data } => {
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
            FfEvent::VideoD3D11 { .. } => {
                post_seek_frames += 1;
                break;
            }
            FfEvent::VideoAv1 { pts_ms, data } => {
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

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        return Err("usage: win_smoke <holo-ffmpeg.dll> <clip>...".into());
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

    for clip in &args[1..] {
        check_clip(&lib, &pool, clip)?;
    }
    println!("ALL CLIPS PASSED");
    Ok(())
}
