//! Plays a video off screen with the app's engine and reports, for checking without the app:
//! `engine_dump <file> [--wgpu] [--ffmpeg-lib=<holo-ffmpeg.dll>] [--sub=<path>] [--sub-off]
//!   [--pause-seek=<ms>] [--speed=<f32>] [--rtx-libs=<dir>] [--rtx-frames=N] [--rtx-hdr=<peak nits>]
//!   [--rtx-vsr=0] [--mpv-lib=<libmpv>] [--size=WxH] [--seconds=S] [--dump=<frame.png|ppm>] [--mpv=<mpv option>]...`

#[cfg(windows)]
fn gl_host() -> holo_rtx_player::engine::GlHost {
    use raw_window_handle::{RawWindowHandle, Win32WindowHandle};
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowExW(
            ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32,
            parent: isize, menu: isize, inst: isize, param: *mut std::ffi::c_void,
        ) -> isize;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let inst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let hwnd = unsafe { CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 16, 16, 0, 0, inst, std::ptr::null_mut()) };
    let mut handle = Win32WindowHandle::new(std::num::NonZeroIsize::new(hwnd).expect("a hidden window"));
    handle.hinstance = std::num::NonZeroIsize::new(inst);
    holo_rtx_player::engine::GlHost { window: RawWindowHandle::Win32(handle) }
}

#[cfg(not(windows))]
fn gl_host() -> holo_rtx_player::engine::GlHost {
    holo_rtx_player::engine::GlHost {}
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn make_wgpu_host() -> holo_rtx_player::engine::WgpuHost {
    let backends = if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        wgpu::Backends::VULKAN
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .expect("no Vulkan/Metal adapter found");
    let info = adapter.get_info();
    let mut required_features = wgpu::Features::empty();
    if cfg!(windows) && adapter.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_WIN32) {
        required_features |= wgpu::Features::VULKAN_EXTERNAL_MEMORY_WIN32;
    }
    if cfg!(target_os = "linux") && adapter.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF) {
        required_features |= wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("engine-dump-wgpu"),
        required_features,
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
        experimental_features: Default::default(),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        trace: Default::default(),
    }))
    .expect("request_device failed");
    eprintln!(
        "wgpu adapter: {} ({:?}), ext_win32={}, ext_dmabuf={}",
        info.name,
        info.backend,
        required_features.contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_WIN32),
        required_features.contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF),
    );
    holo_rtx_player::engine::WgpuHost {
        device,
        queue,
        backend: info.backend,
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn readback_wgpu_tex(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: &wgpu::Texture,
    w: u32,
    h: u32,
) -> Vec<u8> {
    let unpadded = w * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded = unpadded.div_ceil(align) * align;
    let total = u64::from(padded) * u64::from(h);
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("dump-rb"),
        size: total,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("dump-enc") });
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().unwrap().unwrap();
    let view = slice.get_mapped_range().unwrap();
    let mut out = vec![0u8; (unpadded * h) as usize];
    for row in 0..h as usize {
        out[row * unpadded as usize..(row + 1) * unpadded as usize]
            .copy_from_slice(&view[row * padded as usize..row * padded as usize + unpadded as usize]);
    }
    drop(view);
    buf.unmap();
    out
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn main() {
    use holo_rtx_player::engine::{Ctl, Engine, Note, Options};
    use std::time::{Duration, Instant};
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| args.iter().find_map(|a| a.strip_prefix(&format!("--{k}=")).map(String::from));
    let has = |k: &str| args.iter().any(|a| a == &format!("--{k}"));
    let file = args.iter().find(|a| !a.starts_with("--")).expect("a file").clone();
    let (w, h) = get("size").and_then(|s| s.split_once('x').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))).unwrap_or((1920, 1080));
    let seconds: u64 = get("seconds").and_then(|s| s.parse().ok()).unwrap_or(6);
    let mpv = holo_rtx_player::engine::mpv_options(&args.iter().filter_map(|a| a.strip_prefix("--mpv=").map(String::from)).collect::<Vec<_>>());
    let wgpu_host = has("wgpu").then(make_wgpu_host);
    let (tx, rx) = std::sync::mpsc::channel();
    let engine = Engine::start(
        Options {
            url: file,
            title: String::new(),
            start_ms: 0,
            set: mpv.0,
            lists: mpv.1,
            rtx: get("rtx-libs").map(Into::into),
            quality: 4,
            vsr: get("rtx-vsr").as_deref() == Some("1"),
            hdr: get("rtx-hdr").and_then(|s| s.parse().ok()),
            frames: get("rtx-frames").and_then(|s| s.parse().ok()).unwrap_or(0),
            mpv_lib: get("mpv-lib").map(Into::into),
            holo_ffmpeg_lib: get("ffmpeg-lib").map(Into::into),
            size: (w, h),
            app_scales: false,
            give_way: holo_rtx_player::engine::GiveWay::default(),
            host: gl_host(),
            wgpu: wgpu_host.clone(),
            android_surface: None,
            direct_presenter: None,
        },
        move |n| {
            let _ = tx.send(n);
        },
    );
    if let Some(sub) = get("sub") {
        engine.send(Ctl::Subtitle(Some(sub.into())));
    }
    if let Some(spd) = get("speed").and_then(|s| s.parse::<f32>().ok()) {
        engine.send(Ctl::Speed(spd));
    }
    let pause_seek = get("pause-seek").and_then(|s| s.parse::<i64>().ok());
    let sub_off = has("sub-off");
    let mut did_pause_seek = false;
    let mut did_sub_off = false;
    let mut post_seek_frames = 0u64;

    let start = Instant::now();
    let (mut frames, mut last) = (0u64, None);
    let mut first_frame_at: Option<Instant> = None;
    let mut last_frame_at: Option<Instant> = None;
    let mut newest_rgba: Option<(u32, u32, Vec<u8>, bool)> = None;
    let mut newest_tex: Option<(u32, u32, wgpu::Texture)> = None;
    while start.elapsed() < Duration::from_secs(seconds) {
        if let Some(ms) = pause_seek
            && !did_pause_seek
            && frames >= 10
        {
            did_pause_seek = true;
            eprintln!("ACTION: Pause(true) + Seek({ms})");
            engine.send(Ctl::Pause(true));
            std::thread::sleep(Duration::from_millis(80));
            engine.send(Ctl::Seek(ms));
        }
        if sub_off && !did_sub_off && start.elapsed() >= Duration::from_secs(2) {
            did_sub_off = true;
            eprintln!("ACTION: Subtitle(None)");
            engine.send(Ctl::Subtitle(None));
        }
        #[cfg(target_os = "macos")]
        {
            #[link(name = "CoreFoundation", kind = "framework")]
            unsafe extern "C" {
                static kCFRunLoopDefaultMode: *const std::ffi::c_void;
                fn CFRunLoopRunInMode(mode: *const std::ffi::c_void, seconds: f64, return_after_source_handled: u8) -> i32;
            }
            unsafe {
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.005, 0);
            }
        }
        let next_note = if cfg!(target_os = "macos") {
            rx.try_recv().map_err(|_| std::sync::mpsc::RecvTimeoutError::Timeout)
        } else {
            rx.recv_timeout(Duration::from_millis(100))
        };
        match next_note {
            Ok(Note::Frame) => {
                if let Some(f) = engine.take_frame() {
                    let now = Instant::now();
                    if first_frame_at.is_none() {
                        first_frame_at = Some(now);
                    }
                    last_frame_at = Some(now);
                    frames += 1;
                    if did_pause_seek {
                        post_seek_frames += 1;
                    }
                    last = Some((f.w, f.h));
                    if let Some(tex) = f.texture {
                        newest_tex = Some((f.w, f.h, tex));
                    } else if !f.rgba.is_empty() {
                        newest_rgba = Some((f.w, f.h, f.rgba.clone(), f.hdr));
                        engine.give_back(f.rgba);
                    }
                }
            }
            Ok(Note::Ended) => break,
            Ok(Note::Failed(e)) => {
                eprintln!("failed: {e}");
                std::process::exit(1);
            }
            Ok(n) => eprintln!("{n:?}"),
            Err(_) => {}
        }
    }
    if let Some(p) = get("dump") {
        let dumped = if let (Some(wh), Some((tw, th, tex))) = (wgpu_host.as_ref(), newest_tex) {
            Some((tw, th, readback_wgpu_tex(&wh.device, &wh.queue, &tex, tw, th), false))
        } else {
            newest_rgba
        };
        if let Some((dw, dh, rgba, hdr)) = dumped {
            if hdr {
                let mut out = format!("{dw} {dh}\n").into_bytes();
                out.extend_from_slice(&rgba);
                std::fs::write(&p, out).unwrap();
            } else if p.ends_with(".png") {
                image::save_buffer(&p, &rgba, dw, dh, image::ColorType::Rgba8).unwrap();
            } else {
                let mut out = format!("P6\n{dw} {dh}\n255\n").into_bytes();
                for px in rgba.chunks(4) {
                    out.extend_from_slice(&px[..3]);
                }
                std::fs::write(&p, out).unwrap();
            }
            eprintln!("dumped {dw}x{dh} -> {p}");
        }
    }
    let secs = start.elapsed().as_secs_f64();
    let startup_ms = first_frame_at.map_or(0, |t| t.duration_since(start).as_millis());
    let steady_fps = match (first_frame_at, last_frame_at) {
        (Some(t0), Some(t1)) if frames > 1 && t1 > t0 => (frames - 1) as f64 / t1.duration_since(t0).as_secs_f64(),
        _ => 0.0,
    };
    eprintln!(
        "SUMMARY: frames={frames} post_seek_frames={post_seek_frames} startup_ms={startup_ms} secs={secs:.2} steady_fps={steady_fps:.1} avg_fps={:.1} size={last:?}",
        frames as f64 / secs
    );
    drop(engine);
    std::process::exit(0)
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn main() {
    eprintln!("this check runs on Linux, Windows, and macOS");
}
