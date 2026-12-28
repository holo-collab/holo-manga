//! The translation worker: one background thread that translates chapters
//! one at a time, checks the service, and reports what the pack can read.
//!
//! The thread and its queue live here, apart from the phone app, so the
//! queueing, cancelling and key handling can be tested on a computer. The app
//! only turns its commands into `Job`s and `Event`s into its own messages.

use crate::lines::Script;
use crate::provider::{Kind, Provider};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The service as the settings describe it. The key is never here: it is
/// read from its own file when a job needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Service {
    /// "openai", "anthropic" or "gemini".
    pub kind: String,
    pub address: String,
    pub model: String,
    /// "low", "medium" or "high"; empty leaves it to the service.
    pub effort: String,
}

#[derive(Clone, Debug)]
pub struct TranslateJob {
    pub chapter_id: i64,
    pub dir: PathBuf,
    pub script: Script,
    pub language: String,
    pub pages: usize,
    /// Send pictures of the text boxes with the words.
    pub pictures: bool,
    pub service: Service,
}

#[derive(Clone, Debug)]
pub enum Job {
    Translate(TranslateJob),
    /// Send one short request to prove the service works.
    Check(Service),
    /// Look the service's address up now, before any model opens.
    Remember(Service),
    /// Ask the service which models it offers.
    Models(Service),
    /// Report what the pack reads and whether a key is saved; closes open models.
    Pack,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Progress { chapter_id: i64, done: usize, total: usize },
    /// A line for the chapter's translation log, for a person to read.
    Log { chapter_id: i64, line: String },
    Translated { chapter_id: i64, error: Option<String>, translated: usize },
    Checked { ok: bool, message: String },
    /// The service's models, or why they could not be listed.
    Models { models: Result<Vec<String>, String> },
    Pack { installed: Vec<Script>, key_set: bool },
}

/// What actually reads, asks and letters. `Real` on the phone; tests use a stand-in.
pub trait Backend: Send {
    /// Translate one chapter; returns the boxes lettered.
    fn translate(&mut self, job: &TranslateJob, p: Provider, report: &mut dyn crate::chapter::Report, cancel: &AtomicBool) -> Result<usize, String>;
    fn check(&mut self, p: &Provider) -> Result<(), String>;
    /// The models the service offers.
    fn models(&mut self, p: &Provider) -> Result<Vec<String>, String>;
    fn remember(&mut self, p: &Provider) -> Result<(), String>;
    /// Nothing to do for a while: close the models to give their memory back.
    fn idle(&mut self);
}

pub fn key_path(data_dir: &Path) -> PathBuf {
    data_dir.join("secrets").join("translate_key")
}

/// Saves the service key where only this app can read it. An empty key removes it.
pub fn save_key(data_dir: &Path, key: &str) -> std::io::Result<()> {
    let path = key_path(data_dir);
    let key = key.trim();
    if key.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let dir = path.parent().expect("key path has a folder");
    std::fs::create_dir_all(dir)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        opts.mode(0o600);
    }
    use std::io::Write;
    let mut f = opts.open(&path)?;
    f.write_all(key.as_bytes())?;
    #[cfg(unix)]
    {
        // A file left from before keeps its old mode through `open`.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn load_key(data_dir: &Path) -> Option<String> {
    let k = std::fs::read_to_string(key_path(data_dir)).ok()?;
    let k = k.trim();
    (!k.is_empty()).then(|| k.to_string())
}

/// One line for the log about a job. The key never appears in it.
pub fn describe(job: &TranslateJob, p: &Provider) -> String {
    format!("chapter {} ({:?}, {} pages a request) into {} via {p:?}", job.chapter_id, job.script, job.pages, job.language)
}

/// The settings' service with the saved key, or why it can't be used.
fn provider(data_dir: &Path, s: &Service) -> Result<Provider, String> {
    let kind = match s.kind.as_str() {
        "openai" => Kind::OpenAi,
        "anthropic" => Kind::Anthropic,
        "gemini" => Kind::Gemini,
        _ => return Err("Set up a translation service in Settings".into()),
    };
    let key = load_key(data_dir).ok_or("Set the service key in Settings")?;
    let effort = Some(s.effort.trim().to_string()).filter(|e| !e.is_empty());
    // From here on no log line may carry the service's address or key.
    holo_logsafe::secret_address(&s.address);
    holo_logsafe::secret(&key);
    Ok(Provider { kind, address: s.address.trim().to_string(), key, model: s.model.trim().to_string(), effort })
}

pub fn service_label(kind: Kind) -> &'static str {
    match kind {
        Kind::OpenAi => "openai",
        Kind::Anthropic => "anthropic",
        Kind::Gemini => "gemini",
    }
}

/// Sends a run's progress and log lines on as events.
struct ToEvents<'a, F: Fn(Event)> {
    chapter_id: i64,
    events: &'a F,
}

impl<F: Fn(Event)> crate::chapter::Report for ToEvents<'_, F> {
    fn progress(&mut self, done: usize, total: usize) {
        (self.events)(Event::Progress { chapter_id: self.chapter_id, done, total });
    }
    fn log(&mut self, line: String) {
        (self.events)(Event::Log { chapter_id: self.chapter_id, line });
    }
}

/// The chapter running now and the flag that stops it.
type Running = Arc<Mutex<Option<(i64, Arc<AtomicBool>)>>>;

pub struct Worker {
    tx: Sender<Job>,
    cancelled: Arc<Mutex<HashSet<i64>>>,
    current: Running,
}

impl Worker {
    /// Starts the thread. Models are dropped after `idle` with nothing to do.
    pub fn spawn<B: Backend + 'static>(data_dir: PathBuf, mut backend: B, idle: Duration, events: impl Fn(Event) + Send + 'static) -> Worker {
        let (tx, rx) = mpsc::channel::<Job>();
        let cancelled = Arc::new(Mutex::new(HashSet::new()));
        let current: Running = Arc::new(Mutex::new(None));
        let (c2, cur2) = (Arc::clone(&cancelled), Arc::clone(&current));
        std::thread::Builder::new()
            .name("holo-manga-translate".into())
            .spawn(move || {
                // Keep translation inference/I/O on efficiency cores and prevent inheriting
                // urgent-display priority (`nice = -8`) from the Android render thread.
                #[cfg(any(target_os = "ios", target_os = "macos"))]
                {
                    unsafe extern "C" {
                        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
                    }
                    unsafe { let _ = pthread_set_qos_class_self_np(0x09, 0); } // QOS_CLASS_BACKGROUND
                }
                #[cfg(target_os = "android")]
                {
                    unsafe extern "C" {
                        fn setpriority(which: i32, who: u32, prio: i32) -> i32;
                    }
                    unsafe { let _ = setpriority(0 /* PRIO_PROCESS */, 0, 10); }
                }
                #[cfg(windows)]
                {
                    unsafe extern "system" {
                        fn GetCurrentThread() -> isize;
                        fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
                    }
                    unsafe { let _ = SetThreadPriority(GetCurrentThread(), -1); }
                }
                loop {
                    let job = match rx.recv_timeout(idle) {
                        Ok(j) => j,
                        Err(RecvTimeoutError::Timeout) => {
                            backend.idle();
                            match rx.recv() {
                                Ok(j) => j,
                                Err(_) => return,
                            }
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    };
                    match job {
                        Job::Translate(j) => {
                            let id = j.chapter_id;
                            let stop = Arc::new(AtomicBool::new(false));
                            *cur2.lock().unwrap() = Some((id, Arc::clone(&stop)));
                            let say = |line: String| events(Event::Log { chapter_id: id, line });
                            let result = if c2.lock().unwrap().contains(&id) {
                                Err("translation was cancelled".to_string())
                            } else {
                                match provider(&data_dir, &j.service) {
                                    Err(e) => {
                                        say(format!("Could not start: {e}"));
                                        Err(e)
                                    }
                                    Ok(p) => {
                                        log::info!("translating {}", describe(&j, &p));
                                        say(format!("Started with {} · model {}", service_label(p.kind), p.model));
                                        let mut report = ToEvents { chapter_id: id, events: &events };
                                        backend.translate(&j, p, &mut report, &stop)
                                    }
                                }
                            };
                            *cur2.lock().unwrap() = None;
                            c2.lock().unwrap().remove(&id);
                            if let Err(e) = &result {
                                log::info!("chapter {id} stopped: {e}");
                            }
                            events(match result {
                                Ok(n) => Event::Translated { chapter_id: id, error: None, translated: n },
                                Err(e) => Event::Translated { chapter_id: id, error: Some(e), translated: 0 },
                            });
                        }
                        Job::Check(s) => {
                            let r = provider(&data_dir, &s).and_then(|p| backend.check(&p));
                            events(match r {
                                Ok(()) => Event::Checked { ok: true, message: String::new() },
                                Err(e) => Event::Checked { ok: false, message: e },
                            });
                        }
                        Job::Models(s) => {
                            let models = provider(&data_dir, &s).and_then(|p| backend.models(&p));
                            events(Event::Models { models });
                        }
                        Job::Remember(s) => {
                            if let Err(e) = provider(&data_dir, &s).and_then(|p| backend.remember(&p)) {
                                log::info!("could not look the service up yet: {e}");
                            }
                        }
                        Job::Pack => {
                            backend.idle();
                            let installed = crate::pack::installed(&data_dir.join("translate"));
                            events(Event::Pack { installed, key_set: load_key(&data_dir).is_some() });
                        }
                    }
                }
            })
            .expect("spawn holo-manga-translate");
        Worker { tx, cancelled, current }
    }

    pub fn send(&self, job: Job) {
        let _ = self.tx.send(job);
    }

    /// Stops a chapter, whether it is running now or still queued.
    pub fn cancel(&self, chapter_id: i64) {
        self.cancelled.lock().unwrap().insert(chapter_id);
        if let Some((id, stop)) = self.current.lock().unwrap().as_ref()
            && *id == chapter_id
        {
            stop.store(true, Ordering::SeqCst);
        }
    }
}

/// The phone's backend: the downloaded pack and the user's service.
pub struct Real {
    pack_dir: PathBuf,
    models: Option<(Script, crate::page::Models)>,
}

impl Real {
    pub fn new(pack_dir: PathBuf) -> Self {
        Real { pack_dir, models: None }
    }
}

impl Backend for Real {
    fn translate(&mut self, job: &TranslateJob, p: Provider, report: &mut dyn crate::chapter::Report, cancel: &AtomicBool) -> Result<usize, String> {
        let label = (service_label(p.kind), p.model.clone());
        // Look the service up before any model opens.
        let mut http = crate::provider::Http::new(p).map_err(|e| e.to_string())?;
        // Light Novel chapters translate paragraph-by-paragraph with zero OCR / ONNX models.
        if job.dir.join("novel.json").is_file() {
            return crate::novel::translate_dir(&job.dir, &job.language, (label.0, &label.1), &mut http, report, cancel)
                .map_err(|e| format!("{e:#}"));
        }
        if self.models.as_ref().map(|m| m.0) != Some(job.script) {
            self.models = None;
            let (m, chips) = crate::pack::open_models_on_best(&self.pack_dir, job.script).map_err(|e| format!("the translation pack would not open: {e:#}"))?;
            report.log(format!("Models ready: {chips}"));
            self.models = Some((job.script, m));
        }
        let models = &mut self.models.as_mut().expect("opened above").1;
        let opts = crate::chapter::Options {
            language: job.language.clone(),
            script: job.script,
            pages_per_request: job.pages.max(1),
            pictures: job.pictures,
        };
        crate::chapter::translate(&job.dir, models, &mut http, (label.0, &label.1), &opts, report, cancel)
            .map(|note| note.translated)
            .map_err(|e| format!("{e:#}"))
    }

    fn check(&mut self, p: &Provider) -> Result<(), String> {
        crate::provider::check(p).map_err(|e| e.to_string())
    }

    fn remember(&mut self, p: &Provider) -> Result<(), String> {
        crate::provider::remember(p).map_err(|e| e.to_string())
    }

    fn models(&mut self, p: &Provider) -> Result<Vec<String>, String> {
        let mut found = crate::provider::Http::new(p.clone()).and_then(|mut h| h.models()).map_err(|e| e.to_string())?;
        found.sort_by_key(|m| m.to_lowercase());
        found.dedup();
        Ok(found)
    }

    fn idle(&mut self) {
        self.models = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("holo_worker_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn job(id: i64) -> TranslateJob {
        TranslateJob {
            chapter_id: id,
            dir: PathBuf::from("/nowhere"),
            script: Script::Japanese,
            language: "English".into(),
            pages: 4,
            pictures: false,
            service: Service { kind: "anthropic".into(), address: String::new(), model: "m".into(), effort: String::new() },
        }
    }

    /// Runs whatever it is told; a job can be held until the test lets it go.
    #[derive(Clone, Default)]
    struct Fake {
        ran: Arc<Mutex<Vec<i64>>>,
        idles: Arc<Mutex<usize>>,
        /// Jobs wait while this is true, until cancelled.
        hold: Arc<AtomicBool>,
        started: Arc<AtomicBool>,
    }
    impl Backend for Fake {
        fn translate(&mut self, j: &TranslateJob, p: Provider, report: &mut dyn crate::chapter::Report, cancel: &AtomicBool) -> Result<usize, String> {
            assert_eq!(p.key, "sk-abc");
            self.ran.lock().unwrap().push(j.chapter_id);
            self.started.store(true, Ordering::SeqCst);
            while self.hold.load(Ordering::SeqCst) {
                if cancel.load(Ordering::SeqCst) {
                    return Err("translation was cancelled".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            report.log("read 1 page".into());
            report.progress(1, 1);
            Ok(7)
        }
        fn check(&mut self, _p: &Provider) -> Result<(), String> {
            Err("the service refused the key: bad".into())
        }
        fn models(&mut self, p: &Provider) -> Result<Vec<String>, String> {
            assert!(p.model.is_empty(), "listing works before a model is chosen");
            Ok(vec!["model-a".into(), "model-b".into()])
        }
        fn remember(&mut self, _p: &Provider) -> Result<(), String> {
            Ok(())
        }
        fn idle(&mut self) {
            *self.idles.lock().unwrap() += 1;
        }
    }

    fn start(name: &str, fake: Fake, idle: Duration, key: bool) -> (Worker, Receiver<Event>, PathBuf) {
        let d = tmp(name);
        if key {
            save_key(&d, "sk-abc").unwrap();
        }
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let w = Worker::spawn(d.clone(), fake, idle, move |e| {
            let _ = tx.lock().unwrap().send(e);
        });
        (w, rx, d)
    }

    /// The next event other than a log line.
    fn next(rx: &Receiver<Event>) -> Event {
        loop {
            match rx.recv_timeout(Duration::from_secs(5)).expect("no event within 5 s") {
                Event::Log { .. } => continue,
                e => return e,
            }
        }
    }

    #[test]
    fn a_run_s_log_lines_come_through() {
        let (w, rx, _d) = start("log", Fake::default(), Duration::from_secs(60), true);
        w.send(Job::Translate(job(4)));
        let mut lines = Vec::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(5)).expect("event") {
                Event::Log { chapter_id: 4, line } => lines.push(line),
                Event::Translated { .. } => break,
                _ => {}
            }
        }
        assert_eq!(lines, vec!["Started with anthropic · model m".to_string(), "read 1 page".to_string()]);
    }

    #[test]
    fn a_missing_key_is_logged() {
        let (w, rx, _d) = start("nokeylog", Fake::default(), Duration::from_secs(60), false);
        w.send(Job::Translate(job(5)));
        let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(first, Event::Log { chapter_id: 5, ref line } if line.starts_with("Could not start: ")), "{first:?}");
    }

    #[test]
    fn key_file_round_trip() {
        let d = tmp("key");
        save_key(&d, "sk-abc").unwrap();
        assert_eq!(load_key(&d).as_deref(), Some("sk-abc"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(key_path(&d)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        save_key(&d, "").unwrap();
        assert_eq!(load_key(&d), None);
    }

    #[test]
    fn key_is_not_in_logs() {
        let p = Provider { kind: Kind::Anthropic, address: String::new(), key: "sk-abc".into(), model: "m".into(), effort: None };
        let line = describe(&job(3), &p);
        assert!(line.contains("chapter 3"), "{line}");
        assert!(!line.contains("sk-abc"), "{line}");
    }

    #[test]
    fn translates_and_reports() {
        let (w, rx, _d) = start("run", Fake::default(), Duration::from_secs(60), true);
        w.send(Job::Translate(job(1)));
        assert_eq!(next(&rx), Event::Progress { chapter_id: 1, done: 1, total: 1 });
        assert_eq!(next(&rx), Event::Translated { chapter_id: 1, error: None, translated: 7 });
    }

    #[test]
    fn missing_key_stops_the_job() {
        let fake = Fake::default();
        let (w, rx, _d) = start("nokey", fake.clone(), Duration::from_secs(60), false);
        w.send(Job::Translate(job(1)));
        assert_eq!(next(&rx), Event::Translated { chapter_id: 1, error: Some("Set the service key in Settings".into()), translated: 0 });
        assert!(fake.ran.lock().unwrap().is_empty());
    }

    #[test]
    fn cancel_stops_running_and_queued_chapters() {
        let fake = Fake::default();
        fake.hold.store(true, Ordering::SeqCst);
        let (w, rx, _d) = start("cancel", fake.clone(), Duration::from_secs(60), true);
        w.send(Job::Translate(job(1)));
        w.send(Job::Translate(job(2)));
        while !fake.started.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        w.cancel(2);
        w.cancel(1);
        assert!(matches!(next(&rx), Event::Translated { chapter_id: 1, error: Some(_), .. }));
        assert!(matches!(next(&rx), Event::Translated { chapter_id: 2, error: Some(_), .. }));
        assert_eq!(*fake.ran.lock().unwrap(), vec![1], "the queued chapter never ran");
    }

    #[test]
    fn the_service_lists_its_models() {
        let (w, rx, _d) = start("models", Fake::default(), Duration::from_secs(60), true);
        let mut s = job(1).service;
        s.model.clear();
        w.send(Job::Models(s));
        assert_eq!(next(&rx), Event::Models { models: Ok(vec!["model-a".into(), "model-b".into()]) });
    }

    #[test]
    fn check_reports_the_reason() {
        let (w, rx, _d) = start("check", Fake::default(), Duration::from_secs(60), true);
        w.send(Job::Check(job(1).service));
        assert_eq!(next(&rx), Event::Checked { ok: false, message: "the service refused the key: bad".into() });
    }

    #[test]
    fn pack_reports_key_and_languages() {
        let (w, rx, _d) = start("pack", Fake::default(), Duration::from_secs(60), true);
        w.send(Job::Pack);
        assert_eq!(next(&rx), Event::Pack { installed: vec![], key_set: true });
    }

    #[test]
    fn models_close_when_idle() {
        let fake = Fake::default();
        let (w, rx, _d) = start("idle", fake.clone(), Duration::from_millis(30), true);
        w.send(Job::Translate(job(1)));
        let _ = next(&rx);
        let _ = next(&rx);
        std::thread::sleep(Duration::from_millis(200));
        assert!(*fake.idles.lock().unwrap() >= 1);
    }

    #[test]
    fn unknown_service_kind_is_an_error() {
        let (w, rx, _d) = start("kind", Fake::default(), Duration::from_secs(60), true);
        let mut j = job(1);
        j.service.kind = String::new();
        w.send(Job::Translate(j));
        assert_eq!(next(&rx), Event::Translated { chapter_id: 1, error: Some("Set up a translation service in Settings".into()), translated: 0 });
    }
}

#[cfg(test)]
mod logsafe_tests {
    use super::*;

    #[test]
    fn the_log_line_for_a_job_and_its_failure_carry_no_host_or_key() {
        let s = Service { kind: "openai".into(), address: "https://svc-host.logtest.example/v1".into(), model: "m".into(), effort: String::new() };
        let dir = std::env::temp_dir().join(format!("holo-logsafe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        save_key(&dir, "sk-logtest-777999").unwrap();
        let p = provider(&dir, &s).unwrap();
        let job = TranslateJob { chapter_id: 1, dir: dir.clone(), script: Script::Japanese, language: "English".into(), pages: 4, pictures: false, service: s.clone() };
        let line = format!("{} / POST {}/chat/completions failed (key {})", describe(&job, &p), p.address, p.key);
        let out = holo_logsafe::scrub(&line);
        assert!(!out.contains("svc-host.logtest.example") && !out.contains("sk-logtest-777999"), "{out}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
