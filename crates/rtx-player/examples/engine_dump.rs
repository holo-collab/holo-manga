//! Plays a video off screen with the app's engine and reports, for checking without the app:
//! `engine_dump <file> [--rtx-libs=<dir>] [--rtx-frames=N] [--size=WxH] [--seconds=S] [--dump=<frame.ppm>] [--mpv=<mpv option>]...`
//! `--dump` saves the last frame shown (a picture file shows one).
#[cfg(target_os = "linux")]
fn main() {
    use holo_rtx_player::engine::{Engine, GlHost, Note, Options};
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
            frames: get("rtx-frames").and_then(|s| s.parse().ok()).unwrap_or(0),
            mpv_lib: None,
            size: (w, h),
            app_scales: false,
            host: GlHost {},
        },
        move |n| {
            let _ = tx.send(n);
        },
    );
    let start = Instant::now();
    let (mut frames, mut last) = (0u64, None);
    let mut newest: Option<(u32, u32, Vec<u8>)> = None;
    while start.elapsed() < Duration::from_secs(seconds) {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(Note::Frame) => {
                if let Some(f) = engine.take_frame() {
                    frames += 1;
                    last = Some((f.w, f.h));
                    newest = Some((f.w, f.h, f.rgba.clone()));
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
    if let (Some(p), Some((w, h, rgba))) = (get("dump"), newest) {
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in rgba.chunks(4) {
            out.extend_from_slice(&px[..3]);
        }
        std::fs::write(p, out).unwrap();
    }
    let secs = start.elapsed().as_secs_f64();
    eprintln!("frames {frames} in {secs:.1} s ({:.1} a second), size {last:?}", frames as f64 / secs);
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("this check runs on Linux");
}
