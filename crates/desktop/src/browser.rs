//! Sites with a bot check open in a real browser window. That window runs as its own small
//! program (`holo-browser`), so its window toolkit never shares a process with this one.
//! It is started when a site first needs it and takes requests one a line.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The window gives the person 300 s to pass a check; a little more for the answer.
const LIMIT: Duration = Duration::from_secs(330);

type Waiting = Arc<Mutex<HashMap<u64, Sender<Value>>>>;

struct Running {
    input: ChildStdin,
    child: Child,
}

pub struct Browser {
    program: PathBuf,
    args: Vec<String>,
    running: Mutex<Option<Running>>,
    waiting: Waiting,
    next: AtomicU64,
}

impl Browser {
    pub fn new(program: PathBuf, args: Vec<String>) -> Browser {
        Browser { program, args, running: Mutex::new(None), waiting: Arc::default(), next: AtomicU64::new(1) }
    }

    fn start(&self) -> Result<Running, String> {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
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
    use std::path::Path;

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
    fn a_missing_program_is_an_error_for_the_extension_not_a_crash() {
        let b = Browser::new("/no/such/holo-browser".into(), Vec::new());
        let r = b.open(&json!({"url": "https://a.example/"}));
        assert_eq!(r["url"], "https://a.example/");
        assert!(r["err"].as_str().unwrap().contains("browser window"), "{r}");
    }
}
