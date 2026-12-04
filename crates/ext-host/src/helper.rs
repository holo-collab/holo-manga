//! Starts the Java helper that runs extensions and talks to it: one JSON object per
//! line each way.
//!
//! - The app sends requests with an "id" and an "op"; each gets one answer with the same
//!   "id" and either "ok" (the result) or "err" (a reason a person can read).
//! - The helper can ask the app things with "call" and a "cid" (open a page in the
//!   browser window, run a script); the app answers with "reply" set to that "cid".
//! - Other lines with "event" are news (a message for the person); the helper's own
//!   log goes to its stderr.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How to start the helper.
#[derive(Clone, Debug)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// How long it may take to say it's ready.
    pub ready_limit: Duration,
}

impl Launch {
    /// The usual launch: [java] runs the helper from the jars in [libs], keeping extension
    /// settings, cookies and its cache in [data].
    pub fn java(java: &Path, libs: &Path, data: &Path) -> Launch {
        let args = vec![
            // Extensions are shrunk by Android's R8 in ways the JVM's bytecode check rejects
            // (see Convert.kt in the helper); the converted code is made safe without it.
            "-XX:+UnlockDiagnosticVMOptions".into(),
            "-XX:-BytecodeVerificationRemote".into(),
            // Java's text patterns go one call deeper per character, so an extension that runs
            // one over a whole page needs a deep stack (Android's patterns don't). Only the part
            // a thread really uses is taken from memory.
            "-Xss64m".into(),
            // Kept lean: extensions hold little at once, but by default Java sets aside a
            // share of the machine's memory up front. These start it small, let it grow
            // only when needed, and hand back what it stops using.
            "-Xms16m".into(),
            "-Xmx512m".into(),
            "-XX:+UseSerialGC".into(),
            "-XX:MinHeapFreeRatio=10".into(),
            "-XX:MaxHeapFreeRatio=30".into(),
            "-XX:TieredStopAtLevel=1".into(),
            "-XX:ReservedCodeCacheSize=48m".into(),
            // An older Java skips the settings below that it doesn't know.
            "-XX:+IgnoreUnrecognizedVMOptions".into(),
            "-XX:+UseCompactObjectHeaders".into(),
            format!("-Dholo.data={}", data.display()),
            "-cp".into(),
            format!("{}/*", libs.display()),
            "holo.MainKt".into(),
        ];
        Launch { program: java.to_path_buf(), args, ready_limit: Duration::from_secs(90) }
    }
}

/// Answers a question from the helper: gets the call's kind ("page", "script") and the
/// whole message, returns the reply. Runs on its own thread, so it may take a while.
pub type CallHandler = Arc<dyn Fn(&str, &Value) -> Value + Send + Sync>;

/// What the app does with the helper's questions, news and log.
#[derive(Clone)]
pub struct Handlers {
    pub on_call: CallHandler,
    pub on_event: Arc<dyn Fn(&Value) + Send + Sync>,
    pub on_log: Arc<dyn Fn(&str) + Send + Sync>,
}

impl Default for Handlers {
    fn default() -> Self {
        Handlers {
            on_call: Arc::new(|kind, _| json!({"err": format!("{kind} isn't supported")})),
            on_event: Arc::new(|_| {}),
            on_log: Arc::new(|_| {}),
        }
    }
}

type Waiting = Arc<Mutex<HashMap<u64, Sender<Result<Value, String>>>>>;

const STOPPED: &str = "the extension helper stopped";

pub struct Helper {
    child: Mutex<Child>,
    input: Arc<Mutex<ChildStdin>>,
    next: AtomicU64,
    waiting: Waiting,
    alive: Arc<AtomicBool>,
    converter: u32,
}

fn secs(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s.fract() == 0.0 { format!("{s:.0}") } else { format!("{s:.1}") }
}

impl Helper {
    pub fn start(launch: &Launch, handlers: Handlers) -> Result<Helper, String> {
        let mut cmd = Command::new(&launch.program);
        cmd.args(&launch.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            // Java would otherwise open a console window of its own.
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("couldn't start the extension helper ({}): {e}", launch.program.display()))?;
        let input = Arc::new(Mutex::new(child.stdin.take().unwrap()));
        let output = child.stdout.take().unwrap();
        let errors = child.stderr.take().unwrap();
        let waiting: Waiting = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));

        let on_log = handlers.on_log.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(errors).lines().map_while(Result::ok) {
                on_log(&line);
            }
        });

        let (ready_tx, ready_rx) = channel();
        {
            let (waiting, input, alive) = (waiting.clone(), input.clone(), alive.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                        (handlers.on_log)(&format!("not JSON: {line}"));
                        continue;
                    };
                    if let Some(id) = msg.get("id").and_then(Value::as_u64) {
                        if let Some(tx) = waiting.lock().unwrap().remove(&id) {
                            let answer = match msg.get("err") {
                                Some(e) => Err(e.as_str().unwrap_or("failed").to_string()),
                                None => Ok(msg.get("ok").cloned().unwrap_or(Value::Null)),
                            };
                            let _ = tx.send(answer);
                        }
                    } else if let Some(kind) = msg.get("call").and_then(Value::as_str) {
                        let (kind, cid) = (kind.to_string(), msg["cid"].clone());
                        let (on_call, input) = (handlers.on_call.clone(), input.clone());
                        std::thread::spawn(move || {
                            let mut reply = on_call(&kind, &msg);
                            if !reply.is_object() {
                                reply = json!({"value": reply});
                            }
                            reply["reply"] = cid;
                            let _ = writeln!(input.lock().unwrap(), "{reply}");
                        });
                    } else if msg.get("event").and_then(Value::as_str) == Some("ready") {
                        let _ = ready_tx.send(msg.get("converter").and_then(Value::as_u64).unwrap_or(0) as u32);
                    } else {
                        (handlers.on_event)(&msg);
                    }
                }
                // The helper is gone: nobody may wait for it any more.
                alive.store(false, Ordering::SeqCst);
                for (_, tx) in waiting.lock().unwrap().drain() {
                    let _ = tx.send(Err(STOPPED.into()));
                }
            });
        }
        let mut helper = Helper { child: Mutex::new(child), input, next: AtomicU64::new(1), waiting, alive, converter: 0 };
        match ready_rx.recv_timeout(launch.ready_limit) {
            Ok(converter) => helper.converter = converter,
            Err(_) => {
                helper.stop();
                return Err(format!("the extension helper didn't start within {} s", secs(launch.ready_limit)));
            }
        }
        Ok(helper)
    }

    /// Sends one request and waits for its answer, at most [limit].
    pub fn ask(&self, op: &str, mut body: Value, limit: Duration) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        body["id"] = json!(id);
        body["op"] = json!(op);
        let (tx, rx) = channel();
        self.waiting.lock().unwrap().insert(id, tx);
        if !self.alive.load(Ordering::SeqCst) || writeln!(self.input.lock().unwrap(), "{body}").is_err() {
            self.waiting.lock().unwrap().remove(&id);
            return Err(STOPPED.into());
        }
        rx.recv_timeout(limit).unwrap_or_else(|_| {
            self.waiting.lock().unwrap().remove(&id);
            Err(format!("{op} got no answer within {} s", secs(limit)))
        })
    }

    /// The version of the helper's extension converter; converted code from another version is redone.
    pub fn converter(&self) -> u32 {
        self.converter
    }

    /// The helper's process id.
    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn pid(&self) -> u32 {
        self.child.lock().unwrap().id()
    }

    fn stop(&mut self) {
        let child = self.child.get_mut().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod launch_tests {
    use super::Launch;
    use std::path::Path;

    /// Some extensions run Java text patterns over a whole web page; Java's pattern engine
    /// goes one call deeper per character, so a small stack overflows where Android's doesn't
    /// (AniZone's popular list needs more than 8 MB).
    #[test]
    fn threads_get_a_stack_deep_enough_for_long_pages() {
        let l = Launch::java(Path::new("java"), Path::new("libs"), Path::new("data"));
        let mb: u32 = l.args.iter().find_map(|a| a.strip_prefix("-Xss")?.strip_suffix('m')?.parse().ok()).expect("a stack size");
        assert!(mb >= 32, "{mb} MB");
    }
}
