//! Videos play in a player already on the computer: mpv if there is one, else VLC. With
//! mpv the app keeps a control line open (`--input-ipc-server`) to learn how far the
//! person has watched and to pause or seek from the app's own buttons.

use crate::host::{Hold, Msg, Sender};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mpv,
    Vlc,
}

/// The player to use: HOLO_PLAYER if set, else mpv, else VLC, from the usual places.
pub fn find() -> Option<(Kind, PathBuf)> {
    if let Some(p) = std::env::var_os("HOLO_PLAYER") {
        let p = PathBuf::from(p);
        let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        return Some((if name.starts_with("vlc") { Kind::Vlc } else { Kind::Mpv }, p));
    }
    let exe = |n: &str| if cfg!(windows) { format!("{n}.exe") } else { n.to_string() };
    let on_path = |n: &str| {
        std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(exe(n))).find(|p| p.is_file()))
    };
    let mut places: Vec<(Kind, PathBuf)> = Vec::new();
    if cfg!(windows) {
        for base in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(std::env::var_os) {
            let base = PathBuf::from(base);
            places.push((Kind::Mpv, base.join("mpv").join("mpv.exe")));
            places.push((Kind::Mpv, base.join("Programs").join("mpv").join("mpv.exe")));
            places.push((Kind::Vlc, base.join("VideoLAN").join("VLC").join("vlc.exe")));
        }
    }
    on_path("mpv")
        .map(|p| (Kind::Mpv, p))
        .or_else(|| places.iter().find(|(k, p)| *k == Kind::Mpv && p.is_file()).cloned())
        .or_else(|| on_path("vlc").map(|p| (Kind::Vlc, p)))
        .or_else(|| places.into_iter().find(|(k, p)| *k == Kind::Vlc && p.is_file()))
}

/// The player's command line for an address, a window title and where to start.
/// The shaders mpv runs for the player's upscaler setting, built into the program.
const SHADERS: [(&str, &str); 4] = [
    ("Anime4K_Restore_CNN_S.glsl", include_str!("../assets/mpv/Anime4K_Restore_CNN_S.glsl")),
    ("Anime4K_Upscale_CNN_x2_S.glsl", include_str!("../assets/mpv/Anime4K_Upscale_CNN_x2_S.glsl")),
    ("FSR.glsl", include_str!("../assets/mpv/FSR.glsl")),
    ("NVScaler.glsl", include_str!("../assets/mpv/NVScaler.glsl")),
];

/// Puts the shaders in `dir` for mpv to read, rewriting any that changed.
pub fn write_shaders(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, text) in SHADERS {
        let p = dir.join(name);
        if std::fs::read_to_string(&p).ok().as_deref() != Some(text) {
            std::fs::write(&p, text)?;
        }
    }
    Ok(())
}

/// mpv options for the player's look: the upscaler (the phone's choices; Snapdragon GSR
/// has no mpv version, so FSR stands in) and smooth motion (frames blended to the screen).
pub fn look_args(upscaler: &str, smooth: u32, shaders: &Path) -> Vec<String> {
    let files: &[&str] = match upscaler {
        "anime4k" => &["Anime4K_Restore_CNN_S.glsl", "Anime4K_Upscale_CNN_x2_S.glsl"],
        "fsr" | "gsr" => &["FSR.glsl"],
        "nis" => &["NVScaler.glsl"],
        _ => &[],
    };
    let mut a: Vec<String> = files.iter().map(|f| format!("--glsl-shaders-append={}", shaders.join(f).display())).collect();
    if smooth > 0 {
        a.extend(["--video-sync=display-resample", "--interpolation=yes", "--tscale=oversample"].map(String::from));
    }
    a
}

/// mpv options for the player settings mpv can follow: the arrow keys skip as far as the
/// phone's double tap (written to `dir`/input.conf, mpv's other keys unchanged), and
/// subtitles start off when the setting says so.
pub fn control_args(skip_s: i32, subs_on: bool, dir: &Path) -> std::io::Result<Vec<String>> {
    std::fs::create_dir_all(dir)?;
    let conf = dir.join("input.conf");
    let n = skip_s.max(1);
    std::fs::write(&conf, format!("RIGHT seek {n}\nLEFT seek -{n}\n"))?;
    let mut a = vec![format!("--input-conf={}", conf.display())];
    if !subs_on {
        a.push("--sid=no".into());
    }
    Ok(a)
}

/// Whether `nvidia-smi --query-gpu=name` lists an RTX card.
pub fn has_rtx(names: &str) -> bool {
    names.lines().any(|l| l.split_whitespace().any(|w| w == "RTX"))
}

/// What mpv's `--version` line says it can do with an RTX card: (super resolution, HDR).
/// Super resolution came in 0.39; RTX HDR gave the right colours from builds after 0.41.
pub fn mpv_rtx(version: &str) -> (bool, bool) {
    let word = version.split_whitespace().nth(1).unwrap_or("");
    let Some(v) = word.strip_prefix('v') else { return (true, true) }; // a dated build from the source
    let (num, after) = v.split_once('-').unwrap_or((v, ""));
    let n: Vec<u32> = num.split('.').filter_map(|x| x.parse().ok()).collect();
    let (major, minor) = (n.first().copied().unwrap_or(0), n.get(1).copied().unwrap_or(0));
    let built_after = after.split('-').next().and_then(|c| c.parse::<u32>().ok()).is_some_and(|c| c > 0);
    let at_least = |a: u32, b: u32| (major, minor) >= (a, b);
    (at_least(0, 39), at_least(0, 42) || (major, minor) == (0, 41) && built_after)
}

/// Asks the computer once what RTX can do here: (video, HDR, card). The card comes from
/// the NVIDIA driver's `nvidia-smi`; the app's own player does RTX video with it. HDR is
/// only through mpv outside the app on Windows, and needs an mpv new enough. HOLO_RTX=1
/// says yes to all, to look at the settings.
pub fn rtx_check() -> (bool, bool, bool) {
    if std::env::var("HOLO_RTX").as_deref() == Ok("1") {
        return (true, true, true);
    }
    if !cfg!(any(target_os = "linux", windows)) {
        return (false, false, false);
    }
    let run = |program: &Path, args: &[&str]| -> String {
        let mut cmd = Command::new(program);
        cmd.args(args).stdin(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        cmd.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    };
    let card = has_rtx(&run(Path::new("nvidia-smi"), &["--query-gpu=name", "--format=csv,noheader"]));
    if !card {
        return (false, false, false);
    }
    if cfg!(target_os = "linux") {
        return (true, false, true);
    }
    let Some((Kind::Mpv, mpv)) = find() else { return (true, false, true) };
    let (_, hdr) = mpv_rtx(&run(&mpv, &["--version"]));
    (true, hdr, true)
}

/// The command line for the app's own player: the usual mpv options. With NVIDIA's
/// libraries (`rtx`) it enlarges each frame and makes `smooth` frames for each one itself,
/// so mpv's frame blending is left out; without, mpv blends and runs the shaders itself.
/// `mpv`: the engine file that came with the app (Windows).
pub fn own_player_args(look: &[String], rtx: Option<&Path>, smooth: u32, mpv: Option<&Path>) -> Vec<String> {
    let mut a = vec!["--holo-player".to_string()];
    match rtx {
        Some(libs) => {
            let blending = look_args("off", smooth.max(2), Path::new(""));
            a.extend(look.iter().filter(|x| !blending.contains(x)).cloned());
            a.push(format!("--rtx-libs={}", libs.display()));
            if smooth >= 2 {
                a.push(format!("--rtx-frames={smooth}"));
            }
        }
        None => a.extend(look.iter().cloned()),
    }
    if let Some(m) = mpv {
        a.push(format!("--holo-mpv={}", m.display()));
    }
    a
}

/// mpv options that hand the video to the NVIDIA driver's RTX upscaler and RTX HDR.
/// The video goes through Windows' video processor at twice its size; the driver does the
/// rest. HDR also needs mpv to tell Windows the picture is HDR.
pub fn rtx_args(upscale: bool, hdr: bool) -> Vec<String> {
    if !upscale && !hdr {
        return Vec::new();
    }
    let mut filter = vec![];
    if upscale {
        filter.push("scaling-mode=nvidia:scale=2");
    }
    if hdr {
        filter.push("nvidia-true-hdr");
    }
    let mut a = vec!["--gpu-api=d3d11".to_string(), "--hwdec=d3d11va".into(), format!("--vf-append=d3d11vpp={}", filter.join(":"))];
    if hdr {
        a.extend(["--vo=gpu-next", "--target-colorspace-hint=yes"].map(String::from));
    }
    a
}

pub fn args(kind: Kind, url: &str, title: &str, start_ms: i64, control: &str, look: &[String]) -> Vec<String> {
    let mut a = Vec::new();
    match kind {
        Kind::Mpv => {
            a.push(format!("--force-media-title={title}"));
            a.push("--force-window=immediate".into());
            a.push("--keep-open=no".into());
            if start_ms > 0 {
                a.push(format!("--start={}", start_ms as f64 / 1000.0));
            }
            if !control.is_empty() {
                a.push(format!("--input-ipc-server={control}"));
            }
            a.extend(look.iter().cloned());
        }
        Kind::Vlc => {
            a.push(format!("--meta-title={title}"));
            a.push("--play-and-exit".into());
            if start_ms > 0 {
                a.push(format!("--start-time={}", start_ms / 1000));
            }
        }
    }
    a.push(url.to_string());
    a
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Position(i64),
    Duration(i64),
    Paused(bool),
}

/// One line from mpv's control line, if it says something the app tracks.
pub fn event(line: &str) -> Option<Event> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["event"] != "property-change" {
        return None;
    }
    let secs = |d: &Value| d.as_f64().map(|s| (s * 1000.0) as i64);
    match v["name"].as_str()? {
        "time-pos" => secs(&v["data"]).map(Event::Position),
        "duration" => secs(&v["data"]).map(Event::Duration),
        "pause" => v["data"].as_bool().map(Event::Paused),
        _ => None,
    }
}

/// A video playing in the outside player.
pub struct Playing {
    child: Arc<Mutex<Child>>,
    /// Where commands go (mpv only).
    control: Arc<Mutex<Option<Box<dyn Write + Send>>>>,
}

fn control_path() -> String {
    if cfg!(windows) {
        format!(r"\\.\pipe\holo-mpv-{}", std::process::id())
    } else {
        std::env::temp_dir().join(format!("holo-mpv-{}", std::process::id())).display().to_string()
    }
}

/// Opens the control line mpv makes, trying for a few seconds while it starts.
fn connect(path: &str) -> Option<(Box<dyn BufRead + Send>, Box<dyn Write + Send>)> {
    let give_up = Instant::now() + Duration::from_secs(5);
    loop {
        #[cfg(unix)]
        if let Ok(s) = std::os::unix::net::UnixStream::connect(path) {
            let w = s.try_clone().ok()?;
            return Some((Box::new(BufReader::new(s)), Box::new(w)));
        }
        #[cfg(windows)]
        if let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).open(path) {
            let w = f.try_clone().ok()?;
            return Some((Box::new(BufReader::new(f)), Box::new(w)));
        }
        if Instant::now() > give_up {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The last line with words in a file.
fn last_line(p: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(p).ok()?;
    text.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(String::from)
}

impl Playing {
    /// Starts the player; it reports progress and its end as messages. `hold` keeps the
    /// extension helper (and its relay) running until the player closes.
    /// `errors`: a file for the player's error messages; if it fails, the last one is shown.
    #[allow(clippy::too_many_arguments)]
    pub fn start(kind: Kind, program: &PathBuf, url: &str, title: &str, start_ms: i64, look: &[String], errors: Option<PathBuf>, hold: Option<Hold>, send: Sender) -> Result<Playing, String> {
        let control = if kind == Kind::Mpv { control_path() } else { String::new() };
        let mut cmd = Command::new(program);
        let stderr = errors.as_ref().and_then(|p| std::fs::File::create(p).ok()).map_or(Stdio::null(), Stdio::from);
        cmd.args(args(kind, url, title, start_ms, &control, look)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(stderr);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console beside mpv's own window
        }
        let child = Arc::new(Mutex::new(cmd.spawn().map_err(|e| format!("{} wouldn't start: {e}", program.display()))?));
        let writer: Arc<Mutex<Option<Box<dyn Write + Send>>>> = Arc::default();
        if kind == Kind::Mpv {
            let (writer, send) = (writer.clone(), send.clone());
            std::thread::spawn(move || {
                let Some((reader, mut w)) = connect(&control) else { return };
                for (id, name) in [(1, "time-pos"), (2, "duration"), (3, "pause")] {
                    let _ = writeln!(w, "{}", json!({"command": ["observe_property", id, name]}));
                }
                *writer.lock().unwrap() = Some(w);
                let (mut pos, mut dur, mut paused) = (0i64, 0i64, false);
                let mut last_sent = Instant::now() - Duration::from_secs(10);
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    match event(&line) {
                        Some(Event::Position(p)) => pos = p,
                        Some(Event::Duration(d)) => dur = d,
                        Some(Event::Paused(p)) => paused = p,
                        None => continue,
                    }
                    // Twice a second is plenty for the app's clock and saved progress.
                    if last_sent.elapsed() >= Duration::from_millis(500) {
                        last_sent = Instant::now();
                        send(Msg::Playback { playing: !paused, pos_ms: pos, dur_ms: dur });
                    }
                }
                send(Msg::Playback { playing: false, pos_ms: pos, dur_ms: dur });
            });
        }
        let waiting = child.clone();
        std::thread::spawn(move || {
            let status = loop {
                if let Ok(Some(s)) = waiting.lock().unwrap().try_wait() {
                    break s;
                }
                std::thread::sleep(Duration::from_millis(250));
            };
            drop(hold);
            if !status.success()
                && let Some(why) = errors.and_then(|p| last_line(&p))
            {
                send(Msg::Toast(format!("The player stopped: {why}")));
            }
            send(Msg::PlayerClosed);
        });
        Ok(Playing { child, control: writer })
    }

    fn command(&self, cmd: Value) {
        if let Some(w) = self.control.lock().unwrap().as_mut() {
            let _ = writeln!(w, "{}", json!({ "command": cmd }));
        }
    }

    pub fn pause(&self, paused: bool) {
        self.command(json!(["set_property", "pause", paused]));
    }

    pub fn seek(&self, ms: i64) {
        self.command(json!(["seek", ms as f64 / 1000.0, "absolute"]));
    }

    pub fn speed(&self, speed: f32) {
        self.command(json!(["set_property", "speed", speed]));
    }

    pub fn subtitle(&self, url: &str) {
        self.command(json!(["sub-add", url]));
    }

    pub fn stop(&self) {
        self.command(json!(["quit"]));
        let _ = self.child.lock().unwrap().kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mpv_starts_where_the_person_stopped_with_a_control_line() {
        let a = args(Kind::Mpv, "http://127.0.0.1:5000/v", "Show · Episode 3", 83_500, "/tmp/holo-mpv", &[]);
        assert_eq!(a.last().map(String::as_str), Some("http://127.0.0.1:5000/v"));
        assert!(a.contains(&"--start=83.5".to_string()), "{a:?}");
        assert!(a.contains(&"--force-media-title=Show · Episode 3".to_string()));
        assert!(a.contains(&"--input-ipc-server=/tmp/holo-mpv".to_string()));
    }

    #[test]
    fn vlc_gets_the_same_start_and_title_its_own_way() {
        let a = args(Kind::Vlc, "file:///v.mp4", "T", 0, "", &[]);
        assert_eq!(a.last().map(String::as_str), Some("file:///v.mp4"));
        assert!(a.contains(&"--meta-title=T".to_string()), "{a:?}");
        assert!(!a.iter().any(|x| x.starts_with("--start-time")), "no start from the beginning");
        let a = args(Kind::Vlc, "u", "T", 61_000, "", &[]);
        assert!(a.contains(&"--start-time=61".to_string()), "{a:?}");
    }

    #[test]
    fn a_player_named_in_holo_player_is_used() {
        // Only this test sets it.
        unsafe { std::env::set_var("HOLO_PLAYER", "/opt/VLC/vlc.exe") };
        assert_eq!(find(), Some((Kind::Vlc, PathBuf::from("/opt/VLC/vlc.exe"))));
        unsafe { std::env::set_var("HOLO_PLAYER", "/usr/local/bin/mpv") };
        assert_eq!(find(), Some((Kind::Mpv, PathBuf::from("/usr/local/bin/mpv"))));
        unsafe { std::env::remove_var("HOLO_PLAYER") };
    }

    #[test]
    fn progress_lines_from_mpv_are_read() {
        assert_eq!(event(r#"{"event":"property-change","id":1,"name":"time-pos","data":83.25}"#), Some(Event::Position(83_250)));
        assert_eq!(event(r#"{"event":"property-change","id":2,"name":"duration","data":1440.0}"#), Some(Event::Duration(1_440_000)));
        assert_eq!(event(r#"{"event":"property-change","id":3,"name":"pause","data":true}"#), Some(Event::Paused(true)));
        assert_eq!(event(r#"{"request_id":0,"error":"success"}"#), None);
        assert_eq!(event("not json"), None);
    }
}

#[cfg(test)]
mod look_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_upscaler_setting_becomes_mpv_shaders_and_smooth_motion_blends_frames() {
        let dir = Path::new("/d");
        assert!(look_args("off", 0, dir).is_empty());
        assert_eq!(
            look_args("anime4k", 0, dir),
            ["--glsl-shaders-append=/d/Anime4K_Restore_CNN_S.glsl", "--glsl-shaders-append=/d/Anime4K_Upscale_CNN_x2_S.glsl"]
        );
        assert_eq!(look_args("fsr", 0, dir), ["--glsl-shaders-append=/d/FSR.glsl"]);
        assert_eq!(look_args("gsr", 0, dir), ["--glsl-shaders-append=/d/FSR.glsl"], "no mpv GSR: the nearest, FSR");
        assert_eq!(look_args("nis", 0, dir), ["--glsl-shaders-append=/d/NVScaler.glsl"]);
        assert_eq!(look_args("off", 3, dir), ["--video-sync=display-resample", "--interpolation=yes", "--tscale=oversample"]);
    }

    #[test]
    fn the_skip_setting_moves_mpvs_arrow_keys_and_subtitles_can_start_off() {
        let dir = std::env::temp_dir().join(format!("holo-input-{}", std::process::id()));
        let a = control_args(15, false, &dir).unwrap();
        assert_eq!(a, [format!("--input-conf={}", dir.join("input.conf").display()), "--sid=no".to_string()]);
        let conf = std::fs::read_to_string(dir.join("input.conf")).unwrap();
        assert!(conf.contains("RIGHT seek 15") && conf.contains("LEFT seek -15"), "{conf}");
        assert_eq!(control_args(10, true, &dir).unwrap().len(), 1, "subtitles on is mpv's own choice");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_shaders_are_written_out_once_for_mpv_to_read() {
        let dir = std::env::temp_dir().join(format!("holo-shaders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_shaders(&dir).unwrap();
        for f in ["Anime4K_Restore_CNN_S.glsl", "Anime4K_Upscale_CNN_x2_S.glsl", "FSR.glsl", "NVScaler.glsl"] {
            assert!(std::fs::read_to_string(dir.join(f)).unwrap().contains("//!HOOK"), "{f}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_rtx_card_is_told_apart_from_other_nvidia_cards() {
        assert!(has_rtx("NVIDIA GeForce RTX 4090 Laptop GPU\n"));
        assert!(has_rtx("NVIDIA GeForce GTX 1650\nNVIDIA RTX A2000\n"));
        assert!(!has_rtx("NVIDIA GeForce GTX 1080 Ti\n"));
        assert!(!has_rtx(""));
    }

    #[test]
    fn the_apps_own_player_gets_mpvs_options_and_makes_rtx_frames_itself() {
        let look = look_args("rtx", 3, Path::new("/d"));
        let a = own_player_args(&look, Some(Path::new("/data/rtx-video/nvvfx/libs")), 3, None);
        assert_eq!(a, ["--holo-player", "--rtx-libs=/data/rtx-video/nvvfx/libs", "--rtx-frames=3"], "mpv's own blending is left out");
        assert!(!own_player_args(&look_args("rtx", 0, Path::new("/d")), Some(Path::new("/l")), 0, None).iter().any(|x| x.starts_with("--rtx-frames")));
        let mut keys = vec!["--input-conf=/x/input.conf".to_string()];
        keys.extend(look_args("rtx", 2, Path::new("/d")));
        assert_eq!(own_player_args(&keys, Some(Path::new("/l")), 2, None)[1], "--input-conf=/x/input.conf", "other options stay");
        let plain = look_args("fsr", 2, Path::new("/d"));
        let a = own_player_args(&plain, None, 2, Some(Path::new(r"C:\Holo\libmpv-2.dll")));
        assert_eq!(a[0], "--holo-player");
        assert!(plain.iter().all(|x| a.contains(x)), "without RTX, mpv blends the frames and runs the shaders itself");
        assert!(a.contains(&r"--holo-mpv=C:\Holo\libmpv-2.dll".to_string()), "the engine that came with the app");
        assert!(!a.iter().any(|x| x.starts_with("--rtx-")));
    }

    #[test]
    fn mpv_versions_decide_what_rtx_can_do() {
        // (super resolution, hdr)
        assert_eq!(mpv_rtx("mpv v0.38.0 Copyright"), (false, false));
        assert_eq!(mpv_rtx("mpv v0.39.0 Copyright"), (true, false));
        assert_eq!(mpv_rtx("mpv v0.41.0 Copyright"), (true, false));
        assert_eq!(mpv_rtx("mpv v0.41.0-512-g0a1b2c3d Copyright"), (true, true), "built after 0.41: has the HDR fix");
        assert_eq!(mpv_rtx("mpv v0.42.0 Copyright"), (true, true));
        assert_eq!(mpv_rtx("mpv v1.0.0"), (true, true));
        assert_eq!(mpv_rtx("mpv 2026-11-30-abcdef"), (true, true), "a dated build: recent enough");
    }

    #[test]
    fn rtx_settings_become_the_d3d11_filter() {
        assert!(rtx_args(false, false).is_empty());
        assert_eq!(
            rtx_args(true, false),
            ["--gpu-api=d3d11", "--hwdec=d3d11va", "--vf-append=d3d11vpp=scaling-mode=nvidia:scale=2"]
        );
        assert_eq!(
            rtx_args(true, true),
            [
                "--gpu-api=d3d11",
                "--hwdec=d3d11va",
                "--vf-append=d3d11vpp=scaling-mode=nvidia:scale=2:nvidia-true-hdr",
                "--vo=gpu-next",
                "--target-colorspace-hint=yes"
            ]
        );
        assert_eq!(rtx_args(false, true)[2], "--vf-append=d3d11vpp=nvidia-true-hdr");
    }
}

