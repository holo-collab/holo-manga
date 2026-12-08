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
}
