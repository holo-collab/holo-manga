//! One converted extension, running: its module on a thread of its own, taking one command at a
//! time. Callers queue commands and wait for the answer; a trap ends the module and fails what
//! was asked, and the next command starts a fresh one (see `engine`).

use crate::net::{self, Net};
use crate::vm::{Imports, Limits};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The module's bytes: the installed file mapped into memory (its pages are the file's, so they
/// can be dropped and read again rather than counting as the app's own memory), or a copy.
pub enum Code {
    Mapped { map: memmap2::Mmap, cache: Option<PathBuf> },
    Owned(Vec<u8>),
}

impl Code {
    pub fn map(path: &std::path::Path) -> Result<Code, String> {
        let cache = path.extension().is_some_and(|e| e == "js").then(|| path.with_extension("qjsb"));
        Self::map_with_cache(path, cache)
    }

    pub fn map_with_cache(path: &std::path::Path, cache: Option<PathBuf>) -> Result<Code, String> {
        let f = std::fs::File::open(path).map_err(|e| format!("the extension's file is missing: {e}"))?;
        // Safety: installed modules are only ever replaced by renaming a new file over them, never
        // written in place, so the mapped file does not change under the interpreter.
        unsafe { memmap2::Mmap::map(&f) }
            .map(|map| Code::Mapped { map, cache })
            .map_err(|e| format!("the extension's file couldn't be read: {e}"))
    }

    pub fn bytes(&self) -> &[u8] {
        match self {
            Code::Mapped { map, .. } => map,
            Code::Owned(v) => v,
        }
    }

    pub fn cache_path(&self) -> Option<&std::path::Path> {
        match self {
            Code::Mapped { cache, .. } => cache.as_deref(),
            Code::Owned(_) => None,
        }
    }
}

/// The settings an extension saves, kept in a small file of their own.
#[derive(Clone, Default)]
pub struct Prefs {
    map: Arc<Mutex<BTreeMap<String, String>>>,
    file: Option<PathBuf>,
}

/// The most a module may keep as settings: a name, a value, and all of them together (bytes).
const MAX_PREF_KEY: usize = 256;
const MAX_PREF_VALUE: usize = 64 << 10;
const MAX_PREFS_TOTAL: usize = 1 << 20;

impl Prefs {
    pub fn load(file: PathBuf) -> Prefs {
        let map = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Prefs { map: Arc::new(Mutex::new(map)), file: Some(file) }
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.map.lock().unwrap().get(key).cloned()
    }

    pub fn set(&self, key: &str, value: Option<&str>) {
        if key.len() > MAX_PREF_KEY || value.is_some_and(|v| v.len() > MAX_PREF_VALUE) {
            log::warn!("an extension setting is too big to keep");
            return;
        }
        let mut map = self.map.lock().unwrap();
        if let Some(v) = value {
            let now: usize = map.iter().filter(|(k, _)| k.as_str() != key).map(|(k, v)| k.len() + v.len()).sum();
            if now + key.len() + v.len() > MAX_PREFS_TOTAL {
                log::warn!("an extension has kept as many settings as it may");
                return;
            }
        }
        let changed = match value {
            Some(v) => map.insert(key.to_string(), v.to_string()).as_deref() != Some(v),
            None => map.remove(key).is_some(),
        };
        if let (true, Some(f)) = (changed, &self.file) {
            if let Ok(text) = serde_json::to_vec(&*map) {
                let tmp = f.with_extension("tmp");
                if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, f)).is_err() {
                    log::warn!("couldn't keep an extension setting in {}", f.display());
                }
            }
        }
    }
}

/// What a module needs to run.
#[derive(Clone)]
pub struct Setup {
    /// For the log.
    pub name: String,
    pub code: Arc<Code>,
    pub limits: Limits,
    pub net: Arc<dyn Net>,
    pub prefs: Prefs,
    /// The thread's own stack size (larger than deep JS recursion frames).
    pub thread_stack: usize,
    /// The longest a single wait inside the extension (its rate limiter) may last.
    pub max_sleep: Duration,
    /// Runs the scripts a module sends through `holo.js_eval`; None: every script is an error.
    pub js: Option<Arc<dyn crate::js::JsEngine>>,
    pub js_limits: crate::js::JsLimits,
    /// Runs JavaScript-compiled modules (`build: "jsc"`).
    pub js_module: Option<Arc<dyn crate::vm::JsModuleRunner>>,
}

use sha2::{Digest, Sha256};

/// Result of auditing an `image_bytes` command to detect pass-through OkHttp interceptors.
#[derive(Clone, Debug)]
pub struct BytesAudit {
    pub passthrough: bool,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Default)]
struct InterceptAudit {
    http_calls: u32,
    img_calls: u32,
    url: String,
    headers: Vec<(String, String)>,
    status: u16,
    body_len: usize,
    body_hash: [u8; 32],
}

type Reply = Sender<Result<(Vec<u8>, Option<BytesAudit>), String>>;

struct Job {
    cmd: String,
    reply: Reply,
    /// Set once the VM thread dequeues this job, or if the caller already timed out before start.
    claimed: Arc<AtomicBool>,
}

#[derive(Default)]
struct JobQueue {
    high: VecDeque<Job>,
    low: VecDeque<Job>,
    closed: bool,
}

#[derive(Default)]
struct PriorityQueue {
    state: Mutex<JobQueue>,
    ready: Condvar,
}

impl PriorityQueue {
    fn push(&self, job: Job, low_priority: bool) -> bool {
        let mut q = self.state.lock().unwrap();
        if q.closed {
            return false;
        }
        if low_priority {
            q.low.push_back(job);
        } else {
            q.high.push_back(job);
        }
        self.ready.notify_one();
        true
    }

    fn pop(&self) -> Option<Job> {
        let mut q = self.state.lock().unwrap();
        loop {
            while let Some(job) = q.high.pop_front().or_else(|| q.low.pop_front()) {
                if !job.claimed.swap(true, Ordering::AcqRel) {
                    return Some(job);
                }
            }
            if q.closed {
                return None;
            }
            q = self.ready.wait(q).unwrap();
        }
    }

    fn close_and_drain(&self, err: &str) {
        let drained = {
            let mut q = self.state.lock().unwrap();
            q.closed = true;
            let mut v = Vec::with_capacity(q.high.len() + q.low.len());
            v.extend(q.high.drain(..));
            v.extend(q.low.drain(..));
            self.ready.notify_all();
            v
        };
        for job in drained {
            if !job.claimed.swap(true, Ordering::AcqRel) {
                let _ = job.reply.send(Err(err.to_string()));
            }
        }
    }

    fn close(&self) {
        let mut q = self.state.lock().unwrap();
        q.closed = true;
        self.ready.notify_all();
    }
}

/// How a module ended, for the requests that were waiting for it.
#[derive(Default)]
struct Status {
    ended: AtomicBool,
    /// The caller gave up on the command it asked, or let the instance go: the module is ended at its
    /// next call to the app (a module that never calls it is stopped by its work limit).
    abandoned: AtomicBool,
    why: Mutex<Option<String>>,
}

pub struct Instance {
    jobs: Arc<PriorityQueue>,
    status: Arc<Status>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub started: Instant,
}

/// Turns the module's ending into words for a person.
fn ending(error: &str, memory: u64, limits: Limits) -> String {
    if error.contains("out of gas") {
        return "the extension worked for too long".to_string();
    }
    if error.contains("out of memory") || (limits.memory > 0 && memory.saturating_mul(2) >= limits.memory) {
        return format!("the extension ran out of memory ({} MB allowed)", limits.memory >> 20);
    }
    format!("the extension stopped ({})", error.trim_start_matches("[trap] "))
}

struct Ctx<'a> {
    setup: &'a Setup,
    status: Arc<Status>,
    jobs: Arc<PriorityQueue>,
    current: Option<Reply>,
    pending: Vec<u8>,
    challenge: Option<String>,
    img: crate::img::ImgPool,
    /// The command running: its first word, when it started, and its time on the network.
    timing: Option<(String, Instant, Duration)>,
    /// When loading began, until the module first asks for a command.
    loading: Option<Instant>,
    /// Populated during `image_bytes` commands to detect no-op pass-through OkHttp interceptors.
    audit: Option<InterceptAudit>,
    /// Native HTML5 DOM + compiled CSS selector cache for the extension thread.
    html: crate::html::HtmlStore,
}

impl Ctx<'_> {
    fn answer(&mut self, r: Result<(Vec<u8>, Option<BytesAudit>), String>) {
        if let Some(reply) = self.current.take() {
            let r = self.challenge.take().map_or(r, Err);
            let _ = reply.send(r);
        }
    }
}

/// The command loop's answer: a few timing lines, then "OK" and the result, or "ERROR <what>".
fn read_answer_bytes(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut pos = 0;
    loop {
        let nl = data[pos..].iter().position(|&b| b == b'\n');
        let line_end = nl.map_or(data.len(), |i| pos + i);
        let line = String::from_utf8_lossy(&data[pos..line_end]);
        if line == "OK" {
            let after = nl.map_or(data.len(), |i| pos + i + 1);
            return Ok(data[after..].to_vec());
        }
        if let Some(e) = line.strip_prefix("ERROR ") {
            return Err(plain_error(e));
        }
        if nl.is_none() {
            return Err("the extension gave no answer".into());
        }
        pos = line_end + 1;
    }
}

#[cfg(test)]
fn read_answer(text: &str) -> Result<String, String> {
    read_answer_bytes(text.as_bytes()).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// "java.io.IOException: HTTP error 503" -> "HTTP error 503": the exception's name only when
/// there is no message.
fn plain_error(e: &str) -> String {
    let e = e.trim();
    if let Some((class, msg)) = e.split_once(": ") {
        if class.contains('.') && !class.contains(' ') && !msg.trim().is_empty() {
            return msg.trim().to_string();
        }
    }
    if !e.contains(' ') && !e.ends_with('.') && e.contains('.') {
        return e.rsplit('.').next().unwrap_or(e).to_string();
    }
    e.to_string()
}

impl Imports for Ctx<'_> {
    fn http(&mut self, req: &[u8]) -> i32 {
        if self.status.abandoned.load(Ordering::SeqCst) || self.challenge.is_some() {
            return -1;
        }
        let Some(r) = net::decode_request(req) else {
            log::warn!("{}: a request it made couldn't be read", self.setup.name);
            return -1;
        };
        let t = Instant::now();
        let sent = self.setup.net.send(&r);
        if let Some((_, _, net)) = self.timing.as_mut() {
            *net += t.elapsed();
        }
        match sent {
            Ok(resp) => {
                if let Some(failure) = crate::challenge::detect(&r.url, &resp) {
                    self.challenge = Some(failure.wire());
                    log::info!("extension: browser challenge; waiting for the person");
                    return -1;
                }
                if let Some(a) = self.audit.as_mut() {
                    a.http_calls = a.http_calls.saturating_add(1);
                    if a.http_calls == 1 && resp.status == 200 {
                        a.url = r.url.clone();
                        a.headers = r.headers.clone();
                        a.status = resp.status;
                        a.body_len = resp.body.len();
                        let digest = Sha256::digest(&resp.body);
                        a.body_hash.copy_from_slice(&digest);
                    }
                }
                log::debug!("{}: {} {} -> {}", self.setup.name, r.method, r.url, resp.status);
                self.pending = net::encode_response(&resp);
                self.pending.len().try_into().unwrap_or(-1)
            }
            Err(e) => {
                log::info!("{}: {} {}: {e}", self.setup.name, r.method, r.url);
                -1
            }
        }
    }

    fn js_eval(&mut self, req: &[u8]) -> i32 {
        if self.status.abandoned.load(Ordering::SeqCst) {
            return -1;
        }
        self.pending = crate::js::answer(self.setup.js.as_deref(), req, &self.setup.js_limits);
        self.pending.len().try_into().unwrap_or(-1)
    }

    fn img(&mut self, req: &[u8]) -> i32 {
        if self.status.abandoned.load(Ordering::SeqCst) {
            return -1;
        }
        if let Some(a) = self.audit.as_mut() {
            a.img_calls = a.img_calls.saturating_add(1);
        }
        let n = self.img.handle(req);
        if n >= 0 {
            self.pending = std::mem::take(&mut self.img.pending);
        }
        n
    }

    fn take(&mut self, dst: &mut [u8]) -> bool {
        match self.pending.get(..dst.len()) {
            Some(src) => {
                dst.copy_from_slice(src);
                true
            }
            None => false,
        }
    }

    fn pref_get(&mut self, key: &[u8]) -> i32 {
        match self.setup.prefs.get(&String::from_utf8_lossy(key)) {
            Some(v) => {
                self.pending = v.into_bytes();
                self.pending.len() as i32
            }
            None => -1,
        }
    }

    fn pref_set(&mut self, key: &[u8], value: Option<&[u8]>) {
        let v = value.map(|v| String::from_utf8_lossy(v).into_owned());
        self.setup.prefs.set(&String::from_utf8_lossy(key), v.as_deref());
    }

    fn log(&mut self, msg: &[u8]) {
        let m = String::from_utf8_lossy(msg);
        let m = m.trim_end();
        if !m.is_empty() {
            log::debug!("{}: {m}", self.setup.name);
        }
    }

    fn now_ms(&mut self) -> i64 {
        net::now_ms()
    }

    fn sleep_ms(&mut self, ms: i32) {
        if self.status.abandoned.load(Ordering::SeqCst) {
            return;
        }
        let d = Duration::from_millis(ms.max(0) as u64).min(self.setup.max_sleep);
        if !d.is_zero() {
            std::thread::sleep(d);
        }
    }

    fn next_cmd(&mut self) -> i32 {
        // Every command cleans up any temporary decoded bitmaps it kept on the host.
        self.img.clear();
        // A module that moves on without answering has failed that command.
        self.answer(Err("the extension gave no answer".into()));
        if let Some(t) = self.loading.take() {
            log::info!("{}: module ready in {} ms", self.setup.name, t.elapsed().as_millis());
        }
        if self.status.abandoned.load(Ordering::SeqCst) {
            return -1;
        }
        match self.jobs.pop() {
            Some(job) => {
                let word = job.cmd.split(' ').next().unwrap_or("").to_string();
                self.audit = (word == "image_bytes").then(InterceptAudit::default);
                self.timing = Some((word, Instant::now(), Duration::ZERO));
                self.current = Some(job.reply);
                self.pending = job.cmd.into_bytes();
                self.pending.len() as i32
            }
            // Nobody holds the instance any more: the module ends.
            None => -1,
        }
    }

    fn result(&mut self, data: &[u8]) {
        if let Some((word, t0, net)) = self.timing.take() {
            let all = t0.elapsed();
            // Picture requests are many and quick: only the lists go to the normal log.
            let level = if matches!(word.as_str(), "image" | "image_bytes" | "cover") { log::Level::Debug } else { log::Level::Info };
            log::log!(level, "{}: {word} took {} ms, {} ms of it on the network", self.setup.name, all.as_millis(), net.as_millis());
        }
        let audit = self.audit.take();
        let r = read_answer_bytes(data).map(|bytes| {
            let info = audit.map(|a| {
                let passthrough = a.http_calls == 1
                    && a.img_calls == 0
                    && a.status == 200
                    && a.body_len == bytes.len()
                    && Sha256::digest(&bytes)[..] == a.body_hash[..];
                BytesAudit { passthrough, url: a.url, headers: a.headers }
            });
            (bytes, info)
        });
        self.answer(r);
    }

    fn html_parse(&mut self, input: &[u8], base_uri: &str, flags: i32) -> i32 {
        self.html.parse(input, base_uri, flags)
    }

    fn html_int(&mut self, doc: i32, node: i32, op: i32, arg: &str) -> i32 {
        self.html.int_op(doc, node, op, arg)
    }

    fn html_ids(&mut self, doc: i32, nodes: &[i32], op: i32, arg: &str) -> Option<Vec<i32>> {
        self.html.ids_op(doc, nodes, op, arg)
    }

    fn html_str(&mut self, doc: i32, node: i32, op: i32, arg1: &str, arg2: &str) -> Option<String> {
        self.html.str_op(doc, node, op, arg1, arg2)
    }
}

impl Instance {
    /// Starts the module on its own thread. It loads in the background: a module that doesn't
    /// load fails the first command with the reason.
    pub fn start(setup: Setup) -> Result<Instance, String> {
        let jobs = Arc::new(PriorityQueue::default());
        let jobs_bg = jobs.clone();
        let status = Arc::new(Status::default());
        let st = status.clone();
        let thread = std::thread::Builder::new()
            .name(format!("ext-{}", setup.name))
            .stack_size(setup.thread_stack)
            .spawn(move || {
                crate::stream::set_thread_qos(false);
                let mut ctx = Ctx { setup: &setup, status: st.clone(), jobs: jobs_bg, current: None, pending: Vec::new(), challenge: None, img: crate::img::ImgPool::default(), timing: None, loading: Some(Instant::now()), audit: None, html: crate::html::HtmlStore::default() };
                let t0 = Instant::now();
                let bytes = setup.code.bytes();
                let run_res = if bytes.starts_with(b"\0asm") {
                    Err("this extension uses the retired WebAssembly format; reinstall it from a JavaScript extension repository".to_string())
                } else if let Some(runner) = setup.js_module.clone() {
                    match std::str::from_utf8(bytes) {
                        Ok(script) => runner.run_cached(script, &setup.name, setup.code.cache_path(), setup.limits, &mut ctx),
                        Err(e) => Err(format!("the extension is not valid UTF-8: {e}")),
                    }
                } else {
                    Err("no JavaScript extension runner is configured".to_string())
                };
                let why = match run_res {
                    Ok(crate::vm::Ended { error: None, gas_peak, .. }) => {
                        log::debug!("{}: busiest command used {gas_peak} ticks", setup.name);
                        None
                    }
                    Ok(crate::vm::Ended { error: Some(e), memory, .. }) => {
                        log::warn!("{}: module stopped after {:?}: {e} ({} MB in use)", setup.name, t0.elapsed(), memory >> 20);
                        Some(ending(&e, memory, setup.limits))
                    }
                    Err(e) => {
                        log::warn!("{}: module didn't load: {e}", setup.name);
                        Some(format!("the extension couldn't start ({e})"))
                    }
                };
                let why = why.unwrap_or_else(|| "the extension ended".into());
                *st.why.lock().unwrap() = Some(why.clone());
                st.ended.store(true, Ordering::SeqCst);
                ctx.answer(Err(why.clone()));
                // Whatever was still queued fails the same way.
                ctx.jobs.close_and_drain(&why);
            })
            .map_err(|e| format!("couldn't start the extension: {e}"))?;
        Ok(Instance { jobs, status, thread: Some(thread), started: Instant::now() })
    }

    /// False once the module has ended (a trap, or it could not load) or a command it was given
    /// was given up on.
    pub fn alive(&self) -> bool {
        !self.status.ended.load(Ordering::SeqCst) && !self.status.abandoned.load(Ordering::SeqCst)
    }

    /// The module's thread has finished.
    pub fn finished(&self) -> bool {
        self.status.ended.load(Ordering::SeqCst)
    }

    /// Sends one command and waits for its binary answer, at most [limit].
    /// High-priority commands (foreground reader pages, chapter lists, search) always run ahead
    /// of low-priority background work (library updates, cover header probes).
    pub fn ask_bytes(&self, cmd: &str, limit: Duration) -> Result<Vec<u8>, String> {
        self.ask_bytes_priority(cmd, limit, false)
    }

    pub fn ask_bytes_priority(&self, cmd: &str, limit: Duration, low_priority: bool) -> Result<Vec<u8>, String> {
        self.ask_bytes_audited(cmd, limit, low_priority).map(|(b, _)| b)
    }

    pub fn ask_bytes_audited(&self, cmd: &str, limit: Duration, low_priority: bool) -> Result<(Vec<u8>, Option<BytesAudit>), String> {
        let (reply, answer) = channel();
        let claimed = Arc::new(AtomicBool::new(false));
        if !self.jobs.push(Job { cmd: cmd.to_string(), reply, claimed: claimed.clone() }, low_priority) {
            return Err(self.why());
        }
        match answer.recv_timeout(limit) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => {
                // If this command hasn't even started executing on the VM yet (e.g. a low-priority
                // background update waited while foreground pages ran), cancel just this queued job
                // instead of killing a healthy VM!
                if !claimed.swap(true, Ordering::AcqRel) {
                    return Err(format!("the extension was busy for {} s", limit.as_secs()));
                }
                // It is actively running on the VM and hung: end it at its next host call and
                // drain any callers waiting behind it so they fail immediately instead of stalling.
                self.status.abandoned.store(true, Ordering::SeqCst);
                self.jobs.close_and_drain("the extension was restarted after a timeout");
                Err(format!("the extension didn't answer within {} s", limit.as_secs()))
            }
            Err(RecvTimeoutError::Disconnected) => Err(self.why()),
        }
    }

    /// Sends one command and waits for its text answer, at most [limit]. Commands run in order.
    pub fn ask(&self, cmd: &str, limit: Duration) -> Result<String, String> {
        self.ask_bytes(cmd, limit).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn why(&self) -> String {
        self.status.why.lock().unwrap().clone().unwrap_or_else(|| "the extension stopped".into())
    }
}

impl Drop for Instance {
    /// Ends the module: its next wait for a command returns "no more". A command still running
    /// ends at its next call to the app; the thread is not waited for.
    fn drop(&mut self) {
        self.status.abandoned.store(true, Ordering::SeqCst);
        self.jobs.close_and_drain("the extension stopped");
        drop(self.thread.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_kind_overrides_module_errors_and_blocks_its_followup_requests() {
        use std::sync::atomic::AtomicUsize;
        struct Fake(AtomicUsize);
        impl Net for Fake {
            fn send(&self, _: &net::Request) -> Result<net::Response, String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(net::Response { status: 403, headers: vec![("cf-mitigated".into(), "challenge".into())], ..Default::default() })
            }
        }
        let net = Arc::new(Fake(AtomicUsize::new(0)));
        let setup = Setup { name: "test".into(), code: Arc::new(Code::Owned(vec![])), limits: Limits::default(), net: net.clone(), prefs: Prefs::default(), thread_stack: 16 << 20, max_sleep: Duration::ZERO, js: None, js_limits: Default::default(), js_module: None };
        let jobs = Arc::new(PriorityQueue::default());
        let (reply, got) = channel();
        let mut ctx = Ctx { setup: &setup, status: Arc::new(Status::default()), jobs, current: Some(reply), pending: vec![], challenge: None, img: crate::img::ImgPool::default(), timing: None, loading: None, audit: None, html: crate::html::HtmlStore::default() };
        let req = b"GET\nhttps://site.example/list\n0\n0\n";
        assert_eq!(ctx.http(req), -1);
        assert_eq!(ctx.http(req), -1);
        assert_eq!(net.0.load(Ordering::SeqCst), 1, "no retry against a challenge");
        ctx.result(b"ERROR java.io.IOException: offline");
        let error = got.recv().unwrap().unwrap_err();
        assert_eq!(error, crate::challenge::Failure::BrowserChallenge { url: "https://site.example/list".into() }.wire());
        assert!(ctx.challenge.is_none(), "the next explicit command starts fresh");
    }

    #[test]
    fn image_bytes_audit_distinguishes_passthrough_from_descrambler() {
        struct ImgNet;
        impl Net for ImgNet {
            fn send(&self, _: &net::Request) -> Result<net::Response, String> {
                Ok(net::Response {
                    status: 200,
                    headers: vec![("Content-Type".into(), "image/jpeg".into())],
                    body: b"RAW_JPEG_BYTES_1234".to_vec(),
                    ..Default::default()
                })
            }
        }
        let setup = Setup { name: "test".into(), code: Arc::new(Code::Owned(vec![])), limits: Limits::default(), net: Arc::new(ImgNet), prefs: Prefs::default(), thread_stack: 16 << 20, max_sleep: Duration::ZERO, js: None, js_limits: Default::default(), js_module: None };
        let jobs = Arc::new(PriorityQueue::default());

        // Case 1: pass-through interceptor returns exact HTTP 200 body with 0 holo.img calls.
        let (reply1, got1) = channel();
        let mut ctx1 = Ctx { setup: &setup, status: Arc::new(Status::default()), jobs: jobs.clone(), current: Some(reply1), pending: vec![], challenge: None, img: crate::img::ImgPool::default(), timing: None, loading: None, audit: Some(InterceptAudit::default()), html: crate::html::HtmlStore::default() };
        assert!(ctx1.http(b"GET\nhttps://cdn.example/p1.jpg\n1\nReferer\nhttps://site.example/\n0\n") > 0);
        ctx1.result(b"OK\nRAW_JPEG_BYTES_1234");
        let (bytes1, audit1) = got1.recv().unwrap().unwrap();
        assert_eq!(bytes1, b"RAW_JPEG_BYTES_1234");
        assert!(audit1.unwrap().passthrough, "identical bytes with 1 HTTP 200 and 0 img ops must be passthrough");

        // Case 2: XOR/decrypting interceptor returns transformed bytes -> NOT passthrough!
        let (reply2, got2) = channel();
        let mut ctx2 = Ctx { setup: &setup, status: Arc::new(Status::default()), jobs: jobs.clone(), current: Some(reply2), pending: vec![], challenge: None, img: crate::img::ImgPool::default(), timing: None, loading: None, audit: Some(InterceptAudit::default()), html: crate::html::HtmlStore::default() };
        assert!(ctx2.http(b"GET\nhttps://cdn.example/p2.jpg\n0\n0\n") > 0);
        ctx2.result(b"OK\nDESCRAMBLED_BYTES_X");
        let (_, audit2) = got2.recv().unwrap().unwrap();
        assert!(!audit2.unwrap().passthrough, "transformed bytes must NOT be marked passthrough");

        // Case 3: tile-unscrambling interceptor calls holo.img -> NOT passthrough!
        let (reply3, got3) = channel();
        let mut ctx3 = Ctx { setup: &setup, status: Arc::new(Status::default()), jobs, current: Some(reply3), pending: vec![], challenge: None, img: crate::img::ImgPool::default(), timing: None, loading: None, audit: Some(InterceptAudit::default()), html: crate::html::HtmlStore::default() };
        assert!(ctx3.http(b"GET\nhttps://cdn.example/p3.jpg\n0\n0\n") > 0);
        let _ = ctx3.img(&[0u8]);
        ctx3.result(b"OK\nRAW_JPEG_BYTES_1234");
        let (_, audit3) = got3.recv().unwrap().unwrap();
        assert!(!audit3.unwrap().passthrough, "any holo.img call must NOT be marked passthrough");
    }

    #[test]
    fn answers_are_read_past_the_timing_lines() {
        assert_eq!(read_answer("time_total_ms\t3\ntime_http_ms\t1\nhttp_calls\t1\nOK\na\tb\n").unwrap(), "a\tb\n");
        assert_eq!(read_answer("time_total_ms\t3\nERROR java.io.IOException: HTTP error 503\n    at x\n").unwrap_err(), "HTTP error 503");
        assert_eq!(read_answer("ERROR java.lang.OutOfMemoryError\n").unwrap_err(), "OutOfMemoryError");
        assert_eq!(
            read_answer("ERROR java.net.SocketTimeoutException\n").unwrap_err(),
            "SocketTimeoutException"
        );
        assert_eq!(
            read_answer("ERROR KDT Novels gives chapter text only to its own page in a browser. Update LNReader to a version that reads pages in its WebView.\n").unwrap_err(),
            "KDT Novels gives chapter text only to its own page in a browser. Update LNReader to a version that reads pages in its WebView."
        );
        assert_eq!(
            read_answer("ERROR Cloudflare is blocking requests. Try again later.\n").unwrap_err(),
            "Cloudflare is blocking requests. Try again later."
        );
        assert!(read_answer("nothing").is_err());
    }

    #[test]
    fn a_module_cannot_fill_the_phone_with_settings() {
        let d = std::env::temp_dir().join(format!("holo-prefs-cap-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let f = d.join("p.json");
        let p = Prefs::load(f.clone());
        p.set("big", Some(&"x".repeat(MAX_PREF_VALUE + 1)));
        assert_eq!(p.get("big"), None, "one value over its size is refused");
        p.set(&"k".repeat(MAX_PREF_KEY + 1), Some("v"));
        let chunk = "y".repeat(MAX_PREF_VALUE);
        for i in 0..(MAX_PREFS_TOTAL / MAX_PREF_VALUE + 8) {
            p.set(&format!("k{i}"), Some(&chunk));
        }
        assert!(std::fs::metadata(&f).unwrap().len() as usize <= MAX_PREFS_TOTAL + 4096, "the file stays under its cap: {}", std::fs::metadata(&f).unwrap().len());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_setting_is_kept_in_its_file() {
        let d = std::env::temp_dir().join(format!("holo-prefs-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let f = d.join("p.json");
        let p = Prefs::load(f.clone());
        p.set("k", Some("v"));
        assert_eq!(Prefs::load(f.clone()).get("k").as_deref(), Some("v"));
        p.set("k", None);
        assert_eq!(Prefs::load(f).get("k"), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn priority_queue_preempts_low_priority_and_skips_cancelled_jobs() {
        let q = PriorityQueue::default();
        let make = |cmd: &str| {
            let (reply, _rx) = channel();
            let claimed = Arc::new(AtomicBool::new(false));
            (Job { cmd: cmd.into(), reply, claimed: claimed.clone() }, claimed)
        };
        let (bg1, bg1_claimed) = make("chapters_bg_1");
        let (bg2, _bg2_claimed) = make("chapters_bg_2");
        let (fg1, _fg1_claimed) = make("image_page_1");
        let (fg2, _fg2_claimed) = make("image_page_2");
        assert!(q.push(bg1, true));
        assert!(q.push(bg2, true));
        assert!(q.push(fg1, false));
        assert!(q.push(fg2, false));

        // Simulate bg1 timing out while queued: marking it claimed before pop skips it cleanly.
        assert!(!bg1_claimed.swap(true, Ordering::AcqRel));

        assert_eq!(q.pop().unwrap().cmd, "image_page_1");
        assert_eq!(q.pop().unwrap().cmd, "image_page_2");
        assert_eq!(q.pop().unwrap().cmd, "chapters_bg_2");
        q.close();
        assert!(q.pop().is_none());
    }
}
