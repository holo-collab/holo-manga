//! Plays a video off screen with the app's engine and reports, for checking without the app:
//! `engine_dump <file> [--rtx-libs=<dir>] [--rtx-frames=N] [--rtx-hdr=<peak nits>] [--rtx-vsr=0] [--mpv-lib=<libmpv>] [--size=WxH] [--seconds=S] [--dump=<frame.ppm>] [--mpv=<mpv option>]...`
//! `--dump` saves the last frame shown (a picture file shows one); an HDR frame is saved as
//! a line "W H\n" and then its packed HDR10 words, like `truehdr_png`'s.
/// Windows sets OpenGL up with a window: a hidden one made straight from the system, as
/// this check has no window of its own.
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
    // SAFETY: a plain system window class, no parent, all pointers valid for the call.
    let inst = unsafe { GetModuleHandleW(std::ptr::null()) };
    // SAFETY: as above.
    let hwnd = unsafe { CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 16, 16, 0, 0, inst, std::ptr::null_mut()) };
    let mut handle = Win32WindowHandle::new(std::num::NonZeroIsize::new(hwnd).expect("a hidden window"));
    handle.hinstance = std::num::NonZeroIsize::new(inst);
    holo_rtx_player::engine::GlHost { window: RawWindowHandle::Win32(handle) }
}

#[cfg(not(windows))]
fn gl_host() -> holo_rtx_player::engine::GlHost {
    holo_rtx_player::engine::GlHost {}
}

#[cfg(any(target_os = "linux", windows))]
fn main() {
    use holo_rtx_player::engine::{Engine, Note, Options};
    use std::time::{Duration, Instant};
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| args.iter().find_map(|a| a.strip_prefix(&format!("--{k}=")).map(String::from));
    let file = args.iter().find(|a| !a.starts_with("--")).expect("a file").clone();
    let (w, h) = get("size").and_then(|s| s.split_once('x').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))).unwrap_or((1920, 1080));
    let seconds: u64 = get("seconds").and_then(|s| s.parse().ok()).unwrap_or(8);
    // mpv options as the app passes them, e.g. --mpv=--interpolation=yes
    let mpv = holo_rtx_player::engine::mpv_options(&args.iter().filter_map(|a| a.strip_prefix("--mpv=").map(String::from)).collect::<Vec<_>>());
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
            vsr: get("rtx-vsr").as_deref() != Some("0"),
            hdr: get("rtx-hdr").and_then(|s| s.parse().ok()),
            frames: get("rtx-frames").and_then(|s| s.parse().ok()).unwrap_or(0),
            mpv_lib: get("mpv-lib").map(Into::into),
            holo_ffmpeg_lib: get("ffmpeg-lib").map(Into::into),
            size: (w, h),
            app_scales: false,
            give_way: holo_rtx_player::engine::GiveWay::default(),
            host: gl_host(),
            wgpu: None,
        },
        move |n| {
            let _ = tx.send(n);
        },
    );
    let start = Instant::now();
    let (mut frames, mut last) = (0u64, None);
    let mut newest: Option<(u32, u32, Vec<u8>, bool)> = None;
    while start.elapsed() < Duration::from_secs(seconds) {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(Note::Frame) => {
                if let Some(f) = engine.take_frame() {
                    frames += 1;
                    last = Some((f.w, f.h));
                    newest = Some((f.w, f.h, f.rgba.clone(), f.hdr));
                    engine.give_back(f.rgba);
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
    if let (Some(p), Some((w, h, rgba, true))) = (get("dump"), newest.as_ref()) {
        let mut out = format!("{w} {h}\n").into_bytes();
        out.extend_from_slice(rgba);
        std::fs::write(p, out).unwrap();
    } else if let (Some(p), Some((w, h, rgba, false))) = (get("dump"), newest) {
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in rgba.chunks(4) {
            out.extend_from_slice(&px[..3]);
        }
        std::fs::write(p, out).unwrap();
    }
    let secs = start.elapsed().as_secs_f64();
    eprintln!("frames {frames} in {secs:.1} s ({:.1} a second), size {last:?}", frames as f64 / secs);
    // NVIDIA's libraries can hang while shutting down on Windows: leave straight away.
    std::process::exit(0)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn main() {
    eprintln!("this check runs on Linux and Windows");
}
