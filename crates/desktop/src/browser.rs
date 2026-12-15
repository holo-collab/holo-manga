//! Sites with a bot check open in a real browser window. That window runs as its own small
//! program (`holo-browser`), so its window toolkit never shares a process with this one.
//! It is started when a site first needs it and takes requests one a line.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The window gives the person 300 s to pass a check; a little more for the answer.
const LIMIT: Duration = Duration::from_secs(330);

/// How long the window program stays up after the last page was answered (a check passed,
/// given up on, or closed). Pages that follow at once reuse it; after that it ends and the
/// app collects it, so nothing of the check is left running.
pub const LINGER: Duration = Duration::from_secs(3);

type Waiting = Arc<Mutex<HashMap<u64, Sender<Value>>>>;

struct Running {
    input: ChildStdin,
    child: Child,
}

/// How long the window program gets to end after its input closes before it is made to.
const CLOSE_GRACE: Duration = Duration::from_secs(2);

/// Ends the window program and collects it: its input closing tells it to quit; if it has
/// not gone within `grace` it is killed. Returns once the process is gone.
fn end(input: ChildStdin, mut child: Child, grace: Duration) {
    drop(input);
    let give_up = Instant::now() + grace;
    while child.try_wait().ok().flatten().is_none() {
        if Instant::now() > give_up {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Drop for Browser {
    /// The app quitting leaves no window program behind.
    fn drop(&mut self) {
        if let Some(Running { input, child }) = self.running.get_mut().ok().and_then(|r| r.take()) {
            end(input, child, CLOSE_GRACE);
        }
    }
}

/// The command that starts the window program: its own executable, run directly as a child
/// of this program. Never `open` (Launch Services would give a bare program to the Mac's
/// Terminal), a shell or a terminal.
fn launch_command(program: &Path, args: &[String]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    // The web view's default drawing path crashes the window on NVIDIA under Wayland the moment it
    // shows; the plain path draws the same page, a little slower, on every card.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        cmd.env("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

pub struct Browser {
    program: PathBuf,
    args: Vec<String>,
    running: Mutex<Option<Running>>,
    waiting: Waiting,
    next: AtomicU64,
    last_used: Mutex<Instant>,
}

impl Browser {
    pub fn new(program: PathBuf, args: Vec<String>) -> Browser {
        Browser { program, args, running: Mutex::new(None), waiting: Arc::default(), next: AtomicU64::new(1), last_used: Mutex::new(Instant::now()) }
    }

    fn start(&self) -> Result<Running, String> {
        let mut child = launch_command(&self.program, &self.args)
            .spawn()
            .map_err(|e| format!("the browser window couldn't start ({}): {e}", self.program.display()))?;
        let out = child.stdout.take().ok_or("no answers from the browser window")?;
        let waiting = self.waiting.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                let Ok(mut answer) = serde_json::from_str::<Value>(&line) else { continue };
                let Some(id) = answer["id"].as_u64() else { continue };
                if let Some(o) = answer.as_object_mut() {
                    o.remove("id");
                }
                if let Some(tx) = waiting.lock().unwrap().remove(&id) {
                    let _ = tx.send(answer);
                }
            }
            // It ended: nobody still waiting will get an answer.
            for (_, tx) in waiting.lock().unwrap().drain() {
                let _ = tx.send(json!({"err": "the browser window closed"}));
            }
        });
        let input = child.stdin.take().ok_or("the browser window takes no requests")?;
        Ok(Running { input, child })
    }

    /// Whether the window program is running now.
    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.running.lock().unwrap().as_mut().is_some_and(|r| r.child.try_wait().ok().flatten().is_none())
    }

    /// Closes the window program if no page is waiting and it's gone unused for `limit`;
    /// true if it was closed. The next page starts it again.
    pub fn stop_if_idle(&self, limit: Duration) -> bool {
        let mut running = self.running.lock().unwrap();
        if running.is_none() || !self.waiting.lock().unwrap().is_empty() || self.last_used.lock().unwrap().elapsed() < limit {
            return false;
        }
        let Some(Running { input, child }) = running.take() else { return false };
        end(input, child, CLOSE_GRACE);
        log::info!("the bot-check window was idle, closed it");
        true
    }

    /// Checks now and then, for as long as the app keeps the browser, whether it's idle.
    pub fn watch(self: &Arc<Self>, limit: Duration) {
        let weak = Arc::downgrade(self);
        let every = (limit / 4).clamp(Duration::from_millis(50), Duration::from_secs(15));
        let _ = std::thread::Builder::new().name("browser-idle".into()).spawn(move || {
            while let Some(b) = weak.upgrade() {
                b.stop_if_idle(limit);
                drop(b);
                std::thread::sleep(every);
            }
        });
    }

    /// Opens a page request (`{"url", "headers", "ua"}`) in the window and waits for its
    /// answer: `{"url", "cookies", "ua"}`, with "err" when the check wasn't passed.
    pub fn open(&self, request: &Value) -> Value {
        let url = request["url"].clone();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = channel();
        self.waiting.lock().unwrap().insert(id, tx);
        let mut line = request.clone();
        line["id"] = json!(id);
        let sent = {
            let mut running = self.running.lock().unwrap();
            let ended = running.as_mut().is_none_or(|r| r.child.try_wait().ok().flatten().is_some());
            if ended {
                match self.start() {
                    Ok(r) => *running = Some(r),
                    Err(e) => {
                        self.waiting.lock().unwrap().remove(&id);
                        return json!({"url": url, "err": e});
                    }
                }
            }
            let r = running.as_mut().expect("started above");
            writeln!(r.input, "{line}").and_then(|_| r.input.flush())
        };
        if let Err(e) = sent {
            self.waiting.lock().unwrap().remove(&id);
            return json!({"url": url, "err": format!("the browser window didn't take the request: {e}")});
        }
        let mut answer = rx.recv_timeout(LIMIT).unwrap_or_else(|_| json!({"err": "no answer from the browser window"}));
        *self.last_used.lock().unwrap() = Instant::now();
        if answer.get("url").is_none() {
            answer["url"] = url;
        }
        answer
    }
}

/// What `holo-browser` handed back after a site check or sign-in: the page URL, the browser's
/// `User-Agent`, and its parsed cookies ready for `holo_ext_wasm::jar::Jar`.
#[derive(Debug)]
pub struct Closed {
    pub url: String,
    pub ua: String,
    pub cookies: Vec<holo_ext_wasm::jar::Cookie>,
}

/// Parses the JSON answer from `Browser::open` into cookies + identity, or returns the error
/// message when the check wasn't passed or the window closed.
pub fn parse_answer(answer: &Value, now_ms: i64) -> Result<Closed, String> {
    if let Some(err) = answer["err"].as_str().filter(|s| !s.is_empty()) {
        return Err(err.to_string());
    }
    let url = answer["url"].as_str().unwrap_or_default().to_string();
    let ua = answer["ua"].as_str().unwrap_or_default().to_string();
    let fallback_host = holo_ext_wasm::jar::host_of(&url).unwrap_or_default();
    let mut cookies = Vec::new();
    for item in answer["cookies"].as_array().into_iter().flatten() {
        if let Some(set) = item["set"].as_str() {
            let host = item["url"].as_str().and_then(holo_ext_wasm::jar::host_of).unwrap_or_else(|| fallback_host.clone());
            if let Some(c) = parse_set_cookie(set, &host, now_ms) {
                cookies.push(c);
            }
        } else if let (Some(domain), Some(name)) = (item["domain"].as_str(), item["name"].as_str()) {
            cookies.push(holo_ext_wasm::jar::Cookie {
                domain: domain.to_string(),
                path: item["path"].as_str().unwrap_or("/").to_string(),
                name: name.to_string(),
                value: item["value"].as_str().unwrap_or("").to_string(),
                secure: item["secure"].as_bool().unwrap_or(false),
                expires_ms: item["expires_ms"].as_i64().unwrap_or(0),
            });
        }
    }
    Ok(Closed { url, ua, cookies })
}

fn parse_set_cookie(line: &str, default_host: &str, now_ms: i64) -> Option<holo_ext_wasm::jar::Cookie> {
    let mut parts = line.split(';');
    let (name, value) = parts.next()?.trim().split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut domain = default_host.to_ascii_lowercase();
    let mut path = "/".to_string();
    let mut secure = false;
    let mut expires_ms: i64 = 0;
    let mut max_age_seen = false;
    for attr in parts {
        let attr = attr.trim();
        if attr.is_empty() {
            continue;
        }
        if attr.eq_ignore_ascii_case("secure") {
            secure = true;
            continue;
        }
        let Some((k, v)) = attr.split_once('=') else { continue };
        let k = k.trim();
        let v = v.trim();
        if k.eq_ignore_ascii_case("domain") && !v.is_empty() {
            // A Domain attribute, with or without its leading dot, means the site and every
            // address under it; the jar marks that with the dot.
            domain = format!(".{}", v.trim_start_matches('.').to_ascii_lowercase());
        } else if k.eq_ignore_ascii_case("path") && !v.is_empty() {
            path = v.to_string();
        } else if k.eq_ignore_ascii_case("max-age") {
            if let Ok(secs) = v.parse::<i64>() {
                max_age_seen = true;
                expires_ms = if secs <= 0 { 1 } else { now_ms.saturating_add(secs.saturating_mul(1000)) };
            }
        } else if k.eq_ignore_ascii_case("expires") && !max_age_seen {
            if let Some(ms) = parse_http_date_ms(v) {
                expires_ms = ms;
            }
        }
    }
    if domain.is_empty() {
        return None;
    }
    Some(holo_ext_wasm::jar::Cookie { domain, path, name: name.to_string(), value: value.trim().to_string(), secure, expires_ms })
}

/// Parses an RFC 1123 / RFC 850 HTTP-date (`Wed, 21 Oct 2026 07:28:00 GMT`) into Unix ms.
fn parse_http_date_ms(s: &str) -> Option<i64> {
    let rest = s.split_once(',').map_or(s, |(_, r)| r).trim();
    let tokens: Vec<&str> = rest.split(|c: char| c.is_ascii_whitespace() || c == '-').filter(|t| !t.is_empty()).collect();
    if tokens.len() < 4 {
        return None;
    }
    let day: i64 = tokens[0].parse().ok()?;
    let mon: i64 = match tokens[1].to_ascii_lowercase().as_str() {
        "jan" => 1, "feb" => 2, "mar" => 3, "apr" => 4, "may" => 5, "jun" => 6,
        "jul" => 7, "aug" => 8, "sep" => 9, "oct" => 10, "nov" => 11, "dec" => 12,
        _ => return None,
    };
    let mut year: i64 = tokens[2].parse().ok()?;
    if year < 100 {
        year += if year >= 70 { 1900 } else { 2000 };
    }
    let mut hms = tokens[3].split(':');
    let hour: i64 = hms.next()?.parse().ok()?;
    let min: i64 = hms.next()?.parse().ok()?;
    let sec: i64 = hms.next()?.parse().ok()?;
    // Howard Hinnant's civil-from-days inverse (UTC).
    let y = year - i64::from(mon <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (mon + if mon > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(((days * 86400) + hour * 3600 + min * 60 + sec) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fake() -> Browser {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/fake_browser.py");
        Browser::new("python3".into(), vec![script.display().to_string()])
    }

    #[test]
    fn answers_find_their_own_request_even_out_of_order() {
        let b = Arc::new(fake());
        let b2 = b.clone();
        let first = std::thread::spawn(move || b2.open(&json!({"url": "https://a.example/", "headers": {}})));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let second = b.open(&json!({"url": "https://b.example/", "headers": {}}));
        let first = first.join().unwrap();
        assert_eq!(first["url"], "https://a.example/");
        assert_eq!(second["url"], "https://b.example/");
        assert_eq!(second["ua"], "Engine/1");
        assert!(first.get("id").is_none(), "the line's number stays between us");
    }

    #[test]
    fn an_idle_window_program_is_closed_and_started_again_when_needed() {
        // The stand-in answers requests two at a time.
        fn two(b: &Arc<Browser>) -> (Value, Value) {
            let b2 = b.clone();
            let first = std::thread::spawn(move || b2.open(&json!({"url": "https://a.example/", "headers": {}})));
            std::thread::sleep(Duration::from_millis(200));
            (b.open(&json!({"url": "https://b.example/", "headers": {}})), first.join().unwrap())
        }
        let b = Arc::new(fake());
        assert_eq!(two(&b).0["ua"], "Engine/1");
        assert!(b.running());
        assert!(!b.stop_if_idle(Duration::from_secs(60)), "it was used just now");
        assert!(b.stop_if_idle(Duration::ZERO));
        assert!(!b.running());
        assert_eq!(two(&b).1["ua"], "Engine/1", "started again");
    }

    /// On Linux with NVIDIA graphics under Wayland, the web view's default drawing path crashed the
    /// check window the moment it showed ("Error 71 (Protocol error) dispatching to Wayland display").
    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_window_program_draws_without_the_path_that_crashes_on_nvidia() {
        let cmd = launch_command(Path::new("/x/holo-browser"), &[]);
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(
            envs.contains(&(std::ffi::OsStr::new("WEBKIT_DISABLE_DMABUF_RENDERER"), Some(std::ffi::OsStr::new("1")))),
            "{envs:?}"
        );
    }

    #[test]
    fn the_window_program_is_started_as_itself_never_through_open_a_shell_or_a_terminal() {
        let program = Path::new("/data/runtime/x/holo-browser");
        let cmd = launch_command(program, &["--one".to_string()]);
        assert_eq!(cmd.get_program(), program.as_os_str());
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--one"]);
        for wrapper in ["open", "sh", "bash", "zsh", "cmd", "osascript", "Terminal", "xterm", "x-terminal-emulator"] {
            assert_ne!(Path::new(cmd.get_program()).file_name().unwrap(), wrapper);
        }
    }

    fn two(b: &Arc<Browser>) -> (Value, Value) {
        let b2 = b.clone();
        let first = std::thread::spawn(move || b2.open(&json!({"url": "https://a.example/", "headers": {}})));
        std::thread::sleep(Duration::from_millis(200));
        (b.open(&json!({"url": "https://b.example/", "headers": {}})), first.join().unwrap())
    }

    #[test]
    fn the_window_program_ends_by_itself_soon_after_the_check_is_done() {
        let b = Arc::new(fake());
        b.watch(LINGER);
        assert_eq!(two(&b).0["ua"], "Engine/1");
        assert!(b.running(), "up for the page");
        let wait = LINGER + Duration::from_secs(4);
        let until = Instant::now() + wait;
        while b.running.lock().unwrap().is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(b.running.lock().unwrap().is_none(), "still held {} s after the check", wait.as_secs());
    }

    fn pid_alive(pid: u32) -> bool {
        Command::new("kill").arg("-0").arg(pid.to_string()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    #[test]
    fn a_window_program_that_will_not_end_is_killed_and_collected() {
        // Ignores its input closing, as a stuck window loop would.
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "trap '' HUP; while true; do sleep 1; done"]).stdin(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        let (pid, input) = (child.id(), child.stdin.take().unwrap());
        let started = Instant::now();
        end(input, child, Duration::from_millis(300));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!pid_alive(pid), "the stuck program was left running");
    }

    #[test]
    fn the_app_quitting_leaves_no_window_program_behind() {
        let b = Arc::new(fake());
        assert_eq!(two(&b).0["ua"], "Engine/1");
        let pid = b.running.lock().unwrap().as_ref().unwrap().child.id();
        assert!(pid_alive(pid));
        drop(b);
        assert!(!pid_alive(pid), "the window program outlived the app's browser");
    }

    #[test]
    fn a_missing_program_is_an_error_for_the_extension_not_a_crash() {
        let b = Browser::new("/no/such/holo-browser".into(), Vec::new());
        let r = b.open(&json!({"url": "https://a.example/"}));
        assert_eq!(r["url"], "https://a.example/");
        assert!(r["err"].as_str().unwrap().contains("browser window"), "{r}");
    }

    #[test]
    fn browser_answers_parse_set_cookie_lines_and_errors() {
        let ans = json!({
            "url": "https://site.example/list",
            "ua": "Mozilla/5.0 Test",
            "cookies": [
                {"url": "https://site.example/", "set": "cf_clearance=abc123; Domain=.site.example; Path=/; Secure; HttpOnly; Max-Age=3600"},
                {"url": "https://site.example/", "set": "dated=ok; Expires=Thu, 01 Jan 2099 00:00:00 GMT"}
            ]
        });
        let closed = parse_answer(&ans, 1_000_000).unwrap();
        assert_eq!((closed.url.as_str(), closed.ua.as_str(), closed.cookies.len()), ("https://site.example/list", "Mozilla/5.0 Test", 2));
        assert_eq!(closed.cookies[0].domain, ".site.example");
        assert_eq!(closed.cookies[0].name, "cf_clearance");
        assert_eq!(closed.cookies[0].value, "abc123");
        assert!(closed.cookies[0].secure);
        assert_eq!(closed.cookies[0].expires_ms, 1_000_000 + 3_600_000);
        assert_eq!(closed.cookies[1].domain, "site.example");
        assert!(closed.cookies[1].expires_ms > 4_000_000_000_000);
        assert_eq!(parse_answer(&json!({"url": "https://a/", "err": "the window was closed"}), 0).unwrap_err(), "the window was closed");
    }

    #[test]
    fn a_domain_named_without_its_dot_still_covers_the_sites_other_addresses() {
        // WebKitGTK's cookies come back written with "Domain=animepahe.pw" (no dot); a Domain
        // attribute means the whole site, so the pass must also go to i.animepahe.pw (the covers).
        let ans = json!({"url": "https://animepahe.pw/api", "ua": "UA", "cookies": [
            {"url": "https://animepahe.pw/", "set": "cf_clearance=x; HttpOnly; SameSite=None; Secure; Path=/; Domain=animepahe.pw"}
        ]});
        let closed = parse_answer(&ans, 1).unwrap();
        let jar = holo_ext_wasm::jar::Jar::new(None);
        jar.replace_for_site(&closed.url, &closed.ua, closed.cookies);
        let mut h = Vec::new();
        assert!(jar.apply("https://i.animepahe.pw/uploads/snapshots/a.jpg", &mut h, 1), "the cover address gets the pass");
    }
}
