//! Videos play in a player already on the computer: mpv if there is one, else VLC. With
//! mpv the app keeps a control line open (`--input-ipc-server`) to learn how far the
//! person has watched and to pause or seek from the app's own buttons.

use crate::host::{Hold, Msg, Sender};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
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
pub fn args(kind: Kind, url: &str, title: &str, start_ms: i64, control: &str) -> Vec<String> {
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

impl Playing {
    /// Starts the player; it reports progress and its end as messages. `hold` keeps the
    /// extension helper (and its relay) running until the player closes.
    pub fn start(kind: Kind, program: &PathBuf, url: &str, title: &str, start_ms: i64, hold: Option<Hold>, send: Sender) -> Result<Playing, String> {
        let control = if kind == Kind::Mpv { control_path() } else { String::new() };
        let mut cmd = Command::new(program);
        cmd.args(args(kind, url, title, start_ms, &control)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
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
            loop {
                if let Ok(Some(_)) = waiting.lock().unwrap().try_wait() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            drop(hold);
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
        let a = args(Kind::Mpv, "http://127.0.0.1:5000/v", "Show · Episode 3", 83_500, "/tmp/holo-mpv");
        assert_eq!(a.last().map(String::as_str), Some("http://127.0.0.1:5000/v"));
        assert!(a.contains(&"--start=83.5".to_string()), "{a:?}");
        assert!(a.contains(&"--force-media-title=Show · Episode 3".to_string()));
        assert!(a.contains(&"--input-ipc-server=/tmp/holo-mpv".to_string()));
    }

    #[test]
    fn vlc_gets_the_same_start_and_title_its_own_way() {
        let a = args(Kind::Vlc, "file:///v.mp4", "T", 0, "");
        assert_eq!(a.last().map(String::as_str), Some("file:///v.mp4"));
        assert!(a.contains(&"--meta-title=T".to_string()), "{a:?}");
        assert!(!a.iter().any(|x| x.starts_with("--start-time")), "no start from the beginning");
        let a = args(Kind::Vlc, "u", "T", 61_000, "");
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
