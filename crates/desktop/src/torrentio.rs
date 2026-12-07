//! The Torrentio add-on on a computer: its file is downloaded from the project's release (size and
//! sum pinned below, checked again at every start), run as a small local program that the app
//! talks to over plain http on this computer, and taken away when the person deletes it.
//!
//! Nothing here plays a torrent: the add-on is a separate program. The app only starts it, asks it
//! for lists, and hands its stream address to the player.

use crate::tl_pack::PackFile;
#[allow(unused_imports)]
use manga_core::addon_source::ADDON_SOURCE;
use serde_json::Value;
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::{Duration, Instant};

// ====================================================================================
// OLD PINS, TEMPORARY. Until the add-on's public release carries `addon.json`, the built-in
// source falls back to these fixed values (see `addon_source::Plan::OldPins`). When that release
// exists, delete everything between this line and the END OLD PINS line below (BASE, FILE and
// the sum check, `release_pin`), the test overrides that use them, and the fallback in host.rs
// `get_torrentio`. `Pin` stays: it describes the installed file too.
// ====================================================================================
/// Where the release files are (a folder on this computer is read too, see [fetcher]).
pub const BASE: &str = "https://github.com/holo-collab/holo-torrentio/releases/download/v0.1.0/";

/// Test aid: another address or a local folder for the files, in place of [BASE]. The sum is still
/// checked. With `HOLO_TORRENTIO_PIN=<size>:<sha256>` the size and sum come from there too (for a
/// file built on this computer); without it the pinned release values below are used.
pub const BASE_ENV: &str = "HOLO_TORRENTIO_BASE";
pub const PIN_ENV: &str = "HOLO_TORRENTIO_PIN";

/// What stands in for the release values until they exist.
const TO_FILL: &str = "FILL-IN-AT-RELEASE";

/// A release file as the app pins it.
#[derive(Clone, Copy, Debug)]
pub struct Pin {
    /// Its name among the release files.
    pub asset: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

// ====================================================================================
// THE ONE PLACE FOR THE RELEASE VALUES. When the add-on's release is published, put each
// platform's file name, size in bytes and sha256 here (`sha256sum`), and nothing else changes.
// A release build (without debug assertions) does not compile while they are still `TO_FILL`.
// ====================================================================================
#[cfg(target_os = "linux")]
const FILE: Pin = Pin { asset: "holo-torrentio-linux-x64", size: 11459168, sha256: "7d0ed354cdf20d75262644dbd8ce04f9c0239feb26afb2b3aede526bda7bc322" };
#[cfg(windows)]
const FILE: Pin = Pin { asset: "holo-torrentio-windows-x64.exe", size: 11863552, sha256: "fab4308356653ca8755bfcb89bd834ad296a3463f63a922d0735a6c40b76b93b" };
#[cfg(target_os = "macos")]
const FILE: Pin = Pin { asset: "holo-torrentio-macos-arm64", size: 9231360, sha256: "9067ba6edb10a886c1ab4533008410f79378807b7c1f9068bc4c933fd6da6fe8" };
#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
const FILE: Pin = Pin { asset: "none", size: 0, sha256: TO_FILL };

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const _: () = assert!(
    cfg!(debug_assertions) || !same(FILE.sha256, TO_FILL),
    "torrentio.rs: the release size and sha256 of the add-on are not filled in (see FILE)."
);

/// The pin the release values stand for.
#[cfg(test)]
pub fn release_pin() -> Pin {
    FILE
}

pub fn is_placeholder(pin: &Pin) -> bool {
    same(pin.sha256, TO_FILL)
}

// ======================== END OLD PINS ========================

/// The test overrides above are read in a debug build only: a shipped build runs the pinned file
/// from the pinned address and nothing in its environment changes that.
pub const OVERRIDES_ALLOWED: bool = cfg!(debug_assertions);

/// The override's size and sum, when overrides are honoured and both are given.
pub(crate) fn pin_override(honour: bool, base: Option<&str>, pin: Option<&str>) -> Option<Pin> {
    if !honour {
        return None;
    }
    base?;
    let (size, sum) = pin?.split_once(':')?;
    Some(Pin { asset: FILE.asset, size: size.trim().parse().ok()?, sha256: Box::leak(sum.trim().to_lowercase().into_boxed_str()) })
}

/// The address the files come from: the release's, or (debug builds) the override.
pub(crate) fn base_with(honour: bool, env: Option<String>) -> String {
    let env = if honour { env } else { None };
    env.filter(|b| !b.is_empty()).unwrap_or_else(|| BASE.to_string())
}

/// What to check files against: the release values, or (debug builds) the test override's.
pub fn pinned() -> Pin {
    static OVERRIDE: std::sync::OnceLock<Option<Pin>> = std::sync::OnceLock::new();
    let over = OVERRIDE.get_or_init(|| {
        pin_override(OVERRIDES_ALLOWED, std::env::var(BASE_ENV).ok().as_deref(), std::env::var(PIN_ENV).ok().as_deref())
    });
    over.unwrap_or(FILE)
}

/// The add-on's file name once it is on the disk.
pub const EXE: &str = if cfg!(windows) { "holo-torrentio-service.exe" } else { "holo-torrentio-service" };

/// How long the add-on has to say it is ready.
const START_LIMIT: Duration = Duration::from_secs(10);
/// How long a catalogue call may take, and a play request (which waits for sharers).
const CALL_LIMIT: Duration = Duration::from_secs(20);
const RESOLVE_LIMIT: Duration = Duration::from_secs(100);
/// The player's close is short: it never keeps anyone waiting.
const CLOSE_LIMIT: Duration = Duration::from_secs(3);

/// The add-on's own folder: its file, and its data in `data`.
pub fn dir(data: &Path) -> PathBuf {
    data.join("addons").join("torrentio")
}

fn exe(data: &Path) -> PathBuf {
    dir(data).join(EXE)
}

/// True when the file is here with the right size and sum.
pub fn present(data: &Path, pin: &Pin) -> bool {
    !is_placeholder(pin) && crate::tl_pack::is_intact(&dir(data), &file_of(pin))
}

fn file_of(pin: &Pin) -> PackFile {
    PackFile { name: EXE, size: pin.size, sha256: pin.sha256 }
}

#[cfg(unix)]
fn make_runnable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
}

#[cfg(not(unix))]
fn make_runnable(_: &Path) {}

/// Creates the folder (and the ones above it that are missing) for this user alone: the settings
/// it keeps can hold a link with the person's key in it.
fn make_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path)
    }
}

/// A reader of a release file: from the release address, or from a folder when `base` is one.
pub fn fetcher(base: &str, asset: &'static str) -> impl Fn(&str) -> Result<Box<dyn Read>, String> + use<> {
    let base = base.to_string();
    move |_name: &str| {
        if !base.starts_with("http://") && !base.starts_with("https://") {
            let file = Path::new(&base).join(asset);
            let f = std::fs::File::open(&file).map_err(|e| format!("couldn't open {}: {e}", file.display()))?;
            return Ok(Box::new(f) as Box<dyn Read>);
        }
        let url = format!("{}{asset}", if base.ends_with('/') { base.clone() } else { format!("{base}/") });
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(15))).timeout_recv_response(Some(Duration::from_secs(30))).build().into();
        let resp = agent.get(&url).call().map_err(|e| format!("couldn't reach the download: {e}"))?;
        Ok(Box::new(resp.into_body().into_reader()) as Box<dyn Read>)
    }
}

/// The address the files come from today.
pub fn base() -> String {
    base_with(OVERRIDES_ALLOWED, if OVERRIDES_ALLOWED { std::env::var(BASE_ENV).ok() } else { None })
}

/// A test's address or folder for the files (debug builds only), in place of the source.
pub fn base_override() -> Option<String> {
    if OVERRIDES_ALLOWED { std::env::var(BASE_ENV).ok().filter(|b| !b.is_empty()) } else { None }
}

/// Downloads the add-on's file into its folder, keeping it only when its size and sum match.
/// `progress` hears real bytes; `stop` ends it (the half file is removed).
pub fn download(
    data: &Path,
    pin: &Pin,
    fetch: &dyn Fn(&str) -> Result<Box<dyn Read>, String>,
    progress: &dyn Fn(u64, u64),
    stop: &crate::addons::Stop,
) -> Result<(), String> {
    if is_placeholder(pin) {
        return Err("The add-on is not published yet, so it can't be downloaded.".into());
    }
    let dir = dir(data);
    make_private_dir(&dir).map_err(|e| format!("Couldn't make the add-on's folder: {e}"))?;
    crate::tl_pack::download_files(&dir, &[file_of(pin)], fetch, progress, stop)?;
    make_runnable(&dir.join(EXE));
    Ok(())
}

/// Stops the add-on if it is running, then takes its folder (with the videos it kept) off the disk.
pub fn delete(data: &Path, running: Option<std::sync::Arc<Torrentio>>) -> Result<(), String> {
    if let Some(t) = running {
        t.stop();
    }
    let dir = dir(data);
    let mut last = String::new();
    // A program that has just ended may hold its file for a moment on Windows.
    for _ in 0..20 {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("Couldn't remove the add-on's folder: {last}"))
}

/// A running add-on: the program, the pipe that keeps it alive, and where to call it.
pub struct Torrentio {
    child: Mutex<Option<Child>>,
    /// The add-on ends when this closes.
    stdin: Mutex<Option<ChildStdin>>,
    #[allow(dead_code)]
    pid: u32,
    port: u16,
    secret: String,
    agent: ureq::Agent,
}

// Stats, settings and close are for the version list and settings tasks that come next.
#[allow(dead_code)]
impl Torrentio {
    pub fn start_with(data: &Path, pin: &Pin) -> Result<Torrentio, String> {
        let program = exe(data);
        if !program.exists() {
            return Err("The add-on isn't downloaded.".into());
        }
        if is_placeholder(pin) || !crate::tl_pack::is_intact(&dir(data), &file_of(pin)) {
            let _ = std::fs::remove_file(&program);
            return Err("The add-on's file was damaged, so it was removed. Download it again from Add-ons.".into());
        }
        make_runnable(&program);
        let own = dir(data).join("data");
        let _ = make_private_dir(&dir(data));
        let _ = make_private_dir(&own);
        let mut cmd = Command::new(&program);
        cmd.arg("serve").arg("--data").arg(&own).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // no console window
        }
        let mut child = cmd.spawn().map_err(|e| format!("The add-on could not start: {e}"))?;
        let (stdin, out) = (child.stdin.take(), child.stdout.take());
        let (tx, rx) = mpsc::channel();
        if let Some(out) = out {
            std::thread::spawn(move || {
                let mut r = std::io::BufReader::new(out);
                let mut line = String::new();
                let _ = r.read_line(&mut line);
                let _ = tx.send(line);
                // Nothing else is said on this pipe; reading it keeps it from ever filling.
                let _ = std::io::copy(&mut r, &mut std::io::sink());
            });
        }
        let line = rx.recv_timeout(START_LIMIT);
        let fail = |child: &mut Child, why: String| -> Result<Torrentio, String> {
            let _ = child.kill();
            let _ = child.wait();
            Err(why)
        };
        let line = match line {
            Ok(l) if !l.trim().is_empty() => l,
            Ok(_) => return fail(&mut child, "The add-on stopped while starting.".into()),
            Err(_) => return fail(&mut child, format!("The add-on did not say it was ready within {} seconds.", START_LIMIT.as_secs())),
        };
        let v: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => return fail(&mut child, "The add-on started with an answer the app can't read.".into()),
        };
        if let Some(e) = v["error"].as_str() {
            return fail(&mut child, e.to_string());
        }
        let (Some(port), Some(secret)) = (v["port"].as_u64().and_then(|p| u16::try_from(p).ok()), v["secret"].as_str().filter(|s| !s.is_empty())) else {
            return fail(&mut child, "The add-on started without saying where to reach it.".into());
        };
        // Only this computer, never a proxy that happens to be set for the rest of the programs.
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).timeout_global(Some(CALL_LIMIT)).build().into();
        Ok(Torrentio { pid: child.id(), child: Mutex::new(Some(child)), stdin: Mutex::new(stdin), port, secret: secret.to_string(), agent })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn secret(&self) -> &str {
        &self.secret
    }

    #[cfg(test)]
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// False once the program has ended (or was stopped).
    pub fn alive(&self) -> bool {
        self.child.lock().unwrap().as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    fn base(&self) -> String {
        format!("http://127.0.0.1:{}/{}/", self.port, self.secret)
    }

    /// True when `url` is one of this add-on's own addresses (its streams).
    pub fn owns_url(&self, url: &str) -> bool {
        url.starts_with(&self.base())
    }

    /// An error's words with the secret taken out (a failed call can quote its own address).
    fn scrub(&self, text: String) -> String {
        if self.secret.is_empty() { text } else { text.replace(&self.secret, "…") }
    }

    fn answer(&self, mut resp: ureq::http::Response<ureq::Body>) -> Result<Value, String> {
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().map_err(|e| format!("The add-on's answer couldn't be read: {e}"))?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status >= 400 {
            return Err(v["error"].as_str().map(String::from).unwrap_or_else(|| format!("The add-on answered with an error ({status}).")));
        }
        Ok(v)
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, String> {
        let mut req = self.agent.get(format!("{}{path}", self.base()));
        for (k, v) in query {
            req = req.query(*k, *v);
        }
        self.answer(req.call().map_err(|e| self.scrub(format!("The add-on didn't answer: {e}")))?).map_err(|e| self.scrub(e))
    }

    fn post(&self, path: &str, body: &Value, limit: Duration) -> Result<Value, String> {
        let req = self.agent.post(format!("{}{path}", self.base())).config().timeout_global(Some(limit)).build().header("Content-Type", "application/json");
        self.answer(req.send(body.to_string()).map_err(|e| self.scrub(format!("The add-on didn't answer: {e}")))?).map_err(|e| self.scrub(e))
    }

    /// `kind` is popular, latest or search.
    pub fn feed(&self, source: i64, kind: &str, page: u32, query: &str) -> Result<Value, String> {
        let (src, page) = (source.to_string(), page.max(1).to_string());
        let mut q = vec![("source", src.as_str()), ("kind", kind), ("page", page.as_str())];
        if !query.is_empty() {
            q.push(("query", query));
        }
        self.get("feed", &q)
    }

    pub fn details(&self, source: i64, url: &str) -> Result<Value, String> {
        self.get("details", &[("source", &source.to_string()), ("url", url)])
    }

    pub fn episodes(&self, source: i64, url: &str) -> Result<Value, String> {
        self.get("episodes", &[("source", &source.to_string()), ("url", url)])
    }

    pub fn videos(&self, source: i64, episode_url: &str) -> Result<Value, String> {
        self.get("videos", &[("source", &source.to_string()), ("url", episode_url)])
    }

    /// Starts a version downloading and gives back its address (waits for sharers, up to 100 s).
    /// The address it answers with must be one of its own: anything else is not played.
    pub fn resolve(&self, token: &str) -> Result<Value, String> {
        let v = self.post("resolve", &serde_json::json!({"token": token}), RESOLVE_LIMIT)?;
        if !v["url"].as_str().is_some_and(|u| self.owns_url(u)) {
            return Err("The add-on gave an address that is not its own, so it was not opened.".into());
        }
        Ok(v)
    }

    pub fn stats(&self, hash: &str) -> Result<Value, String> {
        self.get("stats", &[("hash", hash)])
    }

    pub fn settings(&self) -> Result<Value, String> {
        self.get("settings", &[])
    }

    pub fn set_settings(&self, change: &Value) -> Result<Value, String> {
        self.post("settings", change, CALL_LIMIT)
    }

    /// The player closed: the add-on pauses what it is downloading.
    pub fn close(&self) -> Result<Value, String> {
        self.post("close", &serde_json::json!({}), CLOSE_LIMIT)
    }

    /// Asks it to end, closes its input, and waits a few seconds, then ends it for certain.
    pub fn stop(&self) {
        if self.alive() {
            let _ = self.post("stop", &serde_json::json!({}), Duration::from_secs(3));
        }
        self.shutdown();
    }

    fn shutdown(&self) {
        drop(self.stdin.lock().unwrap().take());
        let Some(mut child) = self.child.lock().unwrap().take() else { return };
        let give_up = Instant::now() + Duration::from_secs(5);
        while Instant::now() < give_up {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        log::warn!("the Torrentio add-on did not end in time; ending it");
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Torrentio {
    /// Closing its input is what ends it, even when the app itself is closed in a hurry.
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ====================================================================================
// THE SOURCE: the add-on comes from a GitHub page's latest release (see core's addon_source).
// ====================================================================================

/// What the app keeps about the installed file: its size and sum as the list gave them.
const RECORD: &str = "installed.json";

fn record_path(data: &Path) -> PathBuf {
    dir(data).join(RECORD)
}

/// The pin of the installed file as its list gave it, if one was installed from a list.
fn recorded_pin(data: &Path) -> Option<Pin> {
    static LAST: Mutex<Option<Pin>> = Mutex::new(None);
    let v: Value = serde_json::from_slice(&std::fs::read(record_path(data)).ok()?).ok()?;
    let (size, sum) = (v.get("size")?.as_u64()?, v.get("sha256")?.as_str()?);
    let mut last = LAST.lock().unwrap();
    if let Some(p) = last.filter(|p| p.size == size && p.sha256 == sum) {
        return Some(p);
    }
    let pin = Pin { asset: "installed", size, sha256: Box::leak(sum.to_string().into_boxed_str()) };
    *last = Some(pin);
    Some(pin)
}

/// What to check the installed file against: what its list said, or else `base` (the old pins, or a test's).
pub fn pinned_in(data: &Path, base: Pin) -> Pin {
    recorded_pin(data).unwrap_or(base)
}

/// The page the installed file came from, if it was installed from a list.
pub fn recorded_source(data: &Path) -> Option<String> {
    let v: Value = serde_json::from_slice(&std::fs::read(record_path(data)).ok()?).ok()?;
    v.get("source")?.as_str().map(String::from)
}

/// The version its list gave for the installed file; empty when none was kept (an install made before
/// versions were kept, or the old way).
pub fn recorded_version(data: &Path) -> String {
    let Some(v) = std::fs::read(record_path(data)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return String::new() };
    v.get("version").and_then(Value::as_str).unwrap_or("").to_string()
}

/// Whether the source's list names a later add-on than the installed one: `{"update":"<version>"}`,
/// `{}`, or `{"error":..}` (the page stays quiet about that). Reads the list, and the key and
/// signature where they apply, exactly as a download does. `base` stands in for the size and sum of an
/// install that has no record.
pub fn check_update(data: &Path, source: &str, keys: &str, get: &dyn Fn(&str, u64) -> manga_core::addon_source::Fetched, base: Pin) -> String {
    use manga_core::addon_source as a;
    use manga_core::addon_source::Fetched;
    let pin = pinned_in(data, base);
    let installed = a::Installed { version: recorded_version(data), size: pin.size, sha256: pin.sha256.to_string() };
    let known = a::key_for(keys, source);
    let list = get(&a::list_url(source), a::LIST_LIMIT);
    let got = matches!(list, Fetched::Got(_));
    let sig = if got && known.as_deref() != Some("") { get(&a::sig_url(source), 4096) } else { Fetched::Missing };
    let pubkey = if got && known.is_none() { get(&a::pub_url(source), 4096) } else { Fetched::Missing };
    a::check_json(source, keys, a::platform(), list, sig, pubkey, &installed)
}

/// The old pins apply again (an install made with them has no list record).
pub fn clear_record(data: &Path) {
    let _ = std::fs::remove_file(record_path(data));
}

/// A GET of a small file from GitHub: not found is its own answer; the body is read up to `limit` bytes.
pub fn http_get(url: &str, limit: u64) -> manga_core::addon_source::Fetched {
    use manga_core::addon_source::Fetched;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(15))).timeout_recv_response(Some(Duration::from_secs(30))).http_status_as_error(false).build().into();
    let resp = match agent.get(url).call() {
        Ok(r) => r,
        Err(e) => return Fetched::Failed(format!("Couldn't reach the page: {e}")),
    };
    match resp.status().as_u16() {
        404 => Fetched::Missing,
        200 => {
            let mut body = Vec::new();
            match resp.into_body().into_reader().take(limit + 1).read_to_end(&mut body) {
                Ok(_) if body.len() as u64 > limit => Fetched::Failed("The file on that page is too big.".into()),
                Ok(_) => Fetched::Got(body),
                Err(e) => Fetched::Failed(format!("The download broke off: {e}")),
            }
        }
        n => Fetched::Failed(format!("The page answered {n}")),
    }
}

/// The tester's override (`HOLO_TORRENTIO_BASE`, a folder or an address): a small file of the list read from there, by its name.
pub fn base_get(base: &str, name: &str, limit: u64) -> manga_core::addon_source::Fetched {
    use manga_core::addon_source::Fetched;
    if base.starts_with("http://") || base.starts_with("https://") {
        return http_get(&format!("{}{name}", if base.ends_with('/') { base.to_string() } else { format!("{base}/") }), limit);
    }
    let path = Path::new(base).join(name);
    match std::fs::File::open(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Fetched::Missing,
        Err(e) => Fetched::Failed(format!("Couldn't open {}: {e}", path.display())),
        Ok(f) => {
            let mut body = Vec::new();
            match f.take(limit + 1).read_to_end(&mut body) {
                Ok(_) if body.len() as u64 > limit => Fetched::Failed("The file is too big.".into()),
                Ok(_) => Fetched::Got(body),
                Err(e) => Fetched::Failed(e.to_string()),
            }
        }
    }
}

/// The tester's override: the add-on file, read from the same folder or address as the list.
pub fn base_file(base: &str, name: &str) -> Result<Box<dyn Read>, String> {
    if base.starts_with("http://") || base.starts_with("https://") {
        let url = format!("{}{name}", if base.ends_with('/') { base.to_string() } else { format!("{base}/") });
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(15))).timeout_recv_response(Some(Duration::from_secs(30))).build().into();
        let resp = agent.get(&url).call().map_err(|e| format!("couldn't reach the download: {e}"))?;
        return Ok(Box::new(resp.into_body().into_reader()) as Box<dyn Read>);
    }
    let path = Path::new(base).join(name);
    std::fs::File::open(&path).map(|f| Box::new(f) as Box<dyn Read>).map_err(|e| format!("couldn't open {}: {e}", path.display()))
}

/// A reader of a file of the source's latest release.
pub fn source_fetcher(source: &str, name: &str) -> impl Fn(&str) -> Result<Box<dyn Read>, String> + use<> {
    let url = manga_core::addon_source::file_url(source, name);
    move |_| {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(15))).timeout_recv_response(Some(Duration::from_secs(30))).build().into();
        let resp = agent.get(&url).call().map_err(|e| format!("couldn't reach the download: {e}"))?;
        Ok(Box::new(resp.into_body().into_reader()) as Box<dyn Read>)
    }
}

/// Downloads the add-on from `source`: reads its list (and its key and signature when they apply),
/// then the file for this computer, checked against the list. `get` fetches small files and
/// `file` a reader of the big one (by the file's name in the list); `learn` hears a page's key the first time. When
/// the built-in source has no list yet, `old` runs the old way (temporary).
#[allow(clippy::too_many_arguments)]
pub fn get_from_source(
    data: &Path,
    source: &str,
    keys: &str,
    get: &dyn Fn(&str, u64) -> manga_core::addon_source::Fetched,
    file: &dyn Fn(&str) -> Result<Box<dyn Read>, String>,
    progress: &dyn Fn(u64, u64),
    stop: &crate::addons::Stop,
    learn: &dyn Fn(&str, &str),
    old: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    use manga_core::addon_source as a;
    use manga_core::addon_source::{Fetched, Plan};
    let known = a::key_for(keys, source);
    let list = get(&a::list_url(source), a::LIST_LIMIT);
    let got = matches!(list, Fetched::Got(_));
    let sig = if got && known.as_deref() != Some("") { get(&a::sig_url(source), 4096) } else { Fetched::Missing };
    let pubkey = if got && known.is_none() { get(&a::pub_url(source), 4096) } else { Fetched::Missing };
    match a::plan(source, known.as_deref(), a::platform(), list, sig, pubkey)? {
        Plan::OldPins => old(),
        Plan::List { file: f, version, learn: key } => {
            if let Some(k) = key {
                learn(source, &k);
            }
            let dir = dir(data);
            make_private_dir(&dir).map_err(|e| format!("Couldn't make the add-on's folder: {e}"))?;
            let want = PackFile { name: EXE, size: f.size, sha256: Box::leak(f.sha256.clone().into_boxed_str()) };
            // Kept only when its size and sum are the list's.
            let fetch = |_: &str| file(&f.name);
            crate::tl_pack::download_files(&dir, &[want], &fetch, progress, stop)?;
            make_runnable(&dir.join(EXE));
            let rec = serde_json::json!({"size": f.size, "sha256": f.sha256, "version": version, "source": source});
            std::fs::write(record_path(data), rec.to_string()).map_err(|e| format!("Couldn't write the add-on's record: {e}"))?;
            Ok(())
        }
    }
}

/// Test aid: puts the fake add-on (a script) where the real file would sit, and says what to pin.
#[cfg(test)]
pub fn install_fake(data: &Path) -> Pin {
    use sha2::Digest;
    let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/fake_torrentio.py")).unwrap();
    let dir = dir(data);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(EXE), &bytes).unwrap();
    make_runnable(&dir.join(EXE));
    let sum: String = sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    Pin { asset: "fake", size: bytes.len() as u64, sha256: Box::leak(sum.into_boxed_str()) }
}

#[cfg(test)]
mod tests {
    /// The files the add-on's release carries are named like this, with the published sizes and sums
    /// (the build refuses the placeholders).
    #[test]
    fn the_release_file_is_named_as_the_release_names_it() {
        let want = if cfg!(target_os = "linux") {
            "holo-torrentio-linux-x64"
        } else if cfg!(windows) {
            "holo-torrentio-windows-x64.exe"
        } else {
            "holo-torrentio-macos-arm64"
        };
        assert_eq!(release_pin().asset, want);
        assert!(!is_placeholder(&release_pin()), "the published sum is filled in");
        assert!(release_pin().size > 1_000_000);
        assert_eq!(release_pin().sha256.len(), 64);
        assert!(release_pin().sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        // The public page's name, and no other.
        assert_eq!(BASE, "https://github.com/holo-collab/holo-torrentio/releases/download/v0.1.0/");
    }

    use super::*;
    use std::io::Read;
    use std::path::{Path, PathBuf};

    fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn data(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("holo-tio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn gone(pid: u32) -> bool {
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < give_up {
            if unsafe { libc::kill(pid as i32, 0) } != 0 {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn a_file_with_the_wrong_sum_is_refused_and_removed() {
        let d = data("sum");
        let pin = install_fake(&d);
        // Something else sits in its place: it is refused at start, and taken away.
        std::fs::write(dir(&d).join(EXE), b"#!/bin/sh\necho hello\n").unwrap();
        let err = Torrentio::start_with(&d, &pin).err().expect("must not start");
        assert!(err.contains("damaged"), "{err}");
        assert!(!dir(&d).join(EXE).exists(), "the bad file is gone");
        assert!(!present(&d, &pin));
        // A download that arrives with the wrong bytes is refused too, and leaves nothing.
        let fetch = |_: &str| Ok(Box::new(std::io::Cursor::new(vec![7u8; pin.size as usize])) as Box<dyn Read>);
        let r = download(&d, &pin, &fetch, &|_, _| {}, &crate::addons::Stop::default());
        assert!(r.is_err());
        assert!(!dir(&d).join(EXE).exists() && !dir(&d).join(format!("{EXE}.part")).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_right_file_downloads_with_real_progress_and_runs() {
        let d = data("get");
        let src = data("get-src");
        let pin = install_fake(&src);
        std::fs::rename(dir(&src).join(EXE), src.join("fake")).unwrap();
        let fetch = fetcher(src.to_str().unwrap(), pin.asset);
        let seen = std::sync::Mutex::new(Vec::new());
        download(&d, &pin, &fetch, &|done, total| seen.lock().unwrap().push((done, total)), &crate::addons::Stop::default()).unwrap();
        assert_eq!(seen.lock().unwrap().last(), Some(&(pin.size, pin.size)));
        assert!(present(&d, &pin));
        let t = Torrentio::start_with(&d, &pin).expect("it starts: the file was made runnable");
        t.stop();
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&src);
    }

    #[test]
    fn start_reads_the_port_and_secret() {
        let d = data("start");
        let pin = install_fake(&d);
        let t = Torrentio::start_with(&d, &pin).unwrap();
        assert!(t.port() > 0);
        assert_eq!(t.secret().len(), 32);
        assert!(t.owns_url(&format!("http://127.0.0.1:{}/{}/stream/a/0/x.mkv", t.port(), t.secret())));
        assert!(!t.owns_url(&format!("http://127.0.0.1:{}/other/stream", t.port())));
        assert!(!t.owns_url("https://example.com/video.mp4"));
        assert!(!t.owns_url(&format!("http://127.0.0.1:{}/{}x/stream", t.port(), t.secret())));
        // It could not start: the sentence it gave comes back.
        t.stop();
        std::fs::create_dir_all(data_of(&d)).unwrap();
        std::fs::write(data_of(&d).join("fail"), b"").unwrap();
        let err = Torrentio::start_with(&d, &pin).err().expect("refused");
        assert_eq!(err, "The add-on could not start: no room");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_request_carries_the_secret() {
        let d = data("secret");
        let pin = install_fake(&d);
        let t = Torrentio::start_with(&d, &pin).unwrap();
        let feed = t.feed(7340000001, "search", 2, "sou sou").unwrap();
        assert_eq!(feed["items"][0]["title"], "Frieren");
        assert!(feed["asked"].as_str().unwrap().contains("query=sou%20sou"), "{feed}");
        assert_eq!(t.details(7340000001, "kitsu:1").unwrap()["status"], 2);
        assert_eq!(t.episodes(7340000001, "kitsu:1").unwrap().as_array().unwrap().len(), 2);
        assert_eq!(t.videos(7340000001, "series/kitsu:1:1").unwrap()[0]["videos"][0]["resolution"], 1080);
        let r = t.resolve("tio|abc|1").unwrap();
        assert!(t.owns_url(r["url"].as_str().unwrap()));
        // An error under the secret comes back as its own sentence.
        assert_eq!(t.resolve("tio|bad|1").err().unwrap(), "Nobody is sharing this version right now. Pick another one.");
        assert_eq!(t.stats("a".repeat(40).as_str()).unwrap()["state"], "loading");
        assert!(t.settings().is_ok());
        assert!(t.close().is_ok());
        let log = std::fs::read_to_string(data_of(&d).join("requests.log")).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        assert!(lines.len() >= 8);
        for l in &lines {
            assert!(l.split(' ').nth(1).unwrap().starts_with(&format!("/{}/", t.secret())), "{l}");
        }
        t.stop();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stop_ends_the_program_and_drop_closes_its_input() {
        let d = data("stop");
        let pin = install_fake(&d);
        let t = Torrentio::start_with(&d, &pin).unwrap();
        let pid = t.pid();
        assert!(t.alive());
        t.stop();
        assert!(gone(pid), "stop ended it");
        assert!(!t.alive());
        t.stop(); // twice is fine
        // Dropping the handle closes the add-on's input, and that ends it.
        let t = Torrentio::start_with(&d, &pin).unwrap();
        let pid = t.pid();
        drop(t);
        assert!(gone(pid), "drop ended it");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn delete_stops_it_and_removes_the_folder() {
        let d = data("delete");
        let pin = install_fake(&d);
        let t = Torrentio::start_with(&d, &pin).unwrap();
        let pid = t.pid();
        assert!(dir(&d).exists());
        delete(&d, Some(std::sync::Arc::new(t))).unwrap();
        assert!(gone(pid));
        assert!(!dir(&d).exists(), "the folder is gone");
        delete(&d, None).unwrap(); // nothing there is fine too
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_placeholder_pin_downloads_nothing_unchecked() {
        let d = data("placeholder");
        let pin = Pin { asset: "x", size: 0, sha256: TO_FILL };
        assert!(is_placeholder(&pin));
        let fetch = |_: &str| -> Result<Box<dyn Read>, String> { panic!("must not fetch") };
        let err = download(&d, &pin, &fetch, &|_, _| {}, &crate::addons::Stop::default()).err().unwrap();
        assert!(err.contains("not published"), "{err}");
    }

    fn data_of(data: &Path) -> PathBuf {
        dir(data).join("data")
    }

    #[test]
    fn a_release_build_ignores_the_test_overrides() {
        // What a shipped build does: the environment says another file and address, and is not heard.
        assert!(pin_override(false, Some("/tmp/elsewhere"), Some("5:abcdef")).is_none());
        assert_eq!(base_with(false, Some("http://evil.example/".into())), BASE);
        assert_eq!(base_with(true, Some("http://test.example/".into())), "http://test.example/");
        assert!(pin_override(true, Some("/tmp/elsewhere"), Some("5:abcdef")).is_some());
        // The app itself reads them only when debug assertions are on.
        assert_eq!(OVERRIDES_ALLOWED, cfg!(debug_assertions));
    }

    #[test]
    fn nothing_the_addon_keeps_is_open_to_other_users() {
        use std::os::unix::fs::PermissionsExt;
        let d = data("private");
        let src = data("private-src");
        let pin = install_fake(&src);
        std::fs::rename(dir(&src).join(EXE), src.join("fake")).unwrap();
        let fetch = fetcher(src.to_str().unwrap(), pin.asset);
        download(&d, &pin, &fetch, &|_, _| {}, &crate::addons::Stop::default()).unwrap();
        let t = Torrentio::start_with(&d, &pin).unwrap();
        for folder in [dir(&d), data_of(&d)] {
            let mode = std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", folder.display());
        }
        t.stop();
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&src);
    }

    #[test]
    fn an_address_that_is_not_the_addons_own_is_not_played() {
        let d = data("foreign");
        let pin = install_fake(&d);
        let t = Torrentio::start_with(&d, &pin).unwrap();
        let err = t.resolve("tio|foreign|1").err().expect("a foreign address is an error");
        assert!(err.contains("not its own"), "{err}");
        assert!(t.resolve("tio|abc|1").is_ok());
        t.stop();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_error_never_carries_the_secret() {
        let d = data("scrub");
        let pin = install_fake(&d);
        let t = Torrentio::start_with(&d, &pin).unwrap();
        let secret = t.secret().to_string();
        let pid = t.pid();
        // Kill it from outside: the next call fails, and its words are free of the secret.
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        for _ in 0..100 {
            if !t.alive() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!t.alive());
        for err in [t.stats(&"a".repeat(40)).err().unwrap(), t.settings().err().unwrap(), t.close().err().unwrap(), t.resolve("tio|abc|1").err().unwrap()] {
            assert!(!err.contains(&secret), "{err}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// What the app writes to its log never holds the add-on's secret address or the pasted link.
    #[test]
    fn the_log_never_names_the_secret_or_the_link() {
        for (name, src) in [("torrentio.rs", include_str!("torrentio.rs")), ("host.rs", include_str!("host.rs")), ("main.rs", include_str!("main.rs"))] {
            let code = src.split("#[cfg(test)]").next().unwrap();
            for (n, line) in code.lines().enumerate() {
                let logs = ["log::", "println!", "eprintln!", "dbg!"].iter().any(|m| line.contains(m));
                if logs {
                    for bad in ["secret", "link", "base()", ".url"] {
                        assert!(!line.contains(bad), "{name}:{}: {line}", n + 1);
                    }
                }
            }
        }
    }

    // ---- the source ----

    mod source {
        use super::*;
        use manga_core::addon_source::{self as a, Fetched};
        use sha2::Digest;
        use std::cell::RefCell;

        fn sum(b: &[u8]) -> String {
            sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
        }

        fn list_for(body: &[u8], sha: &str) -> String {
            format!(r#"{{"version":"0.2.0","files":{{"{p}":{{"name":"the-file","size":{},"sha256":"{sha}"}}}}}}"#, body.len(), p = a::platform())
        }

        /// Runs a download against a fake page: `pages` answers by address; returns what was asked, the old way's calls and the result.
        fn run(source: &str, pages: &[(String, Vec<u8>)], keys: &str, d: &Path) -> (Vec<String>, usize, Result<(), String>, Vec<(String, String)>) {
            let asked = RefCell::new(Vec::new());
            let old_ran = RefCell::new(0usize);
            let learnt = RefCell::new(Vec::new());
            let get = |url: &str, _limit: u64| {
                asked.borrow_mut().push(url.to_string());
                pages.iter().find(|(u, _)| u == url).map_or(Fetched::Missing, |(_, b)| Fetched::Got(b.clone()))
            };
            let file = |name: &str| {
                let url = a::file_url(source, name);
                asked.borrow_mut().push(url.clone());
                pages.iter().find(|(u, _)| *u == url).map(|(_, b)| Box::new(std::io::Cursor::new(b.clone())) as Box<dyn Read>).ok_or_else(|| "The download answered 404".to_string())
            };
            let r = get_from_source(
                d,
                source,
                keys,
                &get,
                &file,
                &|_, _| {},
                &crate::addons::Stop::default(),
                &|s, k| learnt.borrow_mut().push((s.to_string(), k.to_string())),
                &|| {
                    *old_ran.borrow_mut() += 1;
                    Ok(())
                },
            );
            (asked.into_inner(), old_ran.into_inner(), r, learnt.into_inner())
        }

        #[test]
        fn the_built_in_source_is_the_shared_constant_and_the_file_is_checked() {
            let d = data("src-builtin");
            let body = b"the add-on".to_vec();
            let pages = vec![(a::list_url(ADDON_SOURCE), list_for(&body, &sum(&body)).into_bytes()), (a::file_url(ADDON_SOURCE, "the-file"), body.clone())];
            let (asked, old, r, learnt) = run(ADDON_SOURCE, &pages, "", &d);
            assert_eq!(r, Ok(()));
            assert_eq!(old, 0);
            let base = format!("https://github.com/{ADDON_SOURCE}/releases/latest/download/");
            assert!(asked.iter().all(|u| u.starts_with(&base)), "{asked:?}");
            assert!(asked.contains(&format!("{base}addon.json")) && asked.contains(&format!("{base}the-file")));
            assert_eq!(learnt, vec![(ADDON_SOURCE.to_string(), String::new())], "no key offered: remembered as keyless");
            let pin = pinned_in(&d, release_pin());
            assert_eq!((pin.size, pin.sha256.to_string()), (body.len() as u64, sum(&body)));
            assert!(present(&d, &pin));
            assert!(dir(&d).join(EXE).exists());
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn a_custom_source_builds_its_addresses_from_the_setting() {
            let d = data("src-custom");
            let body = b"other add-on".to_vec();
            let pages = vec![(a::list_url("someone/else"), list_for(&body, &sum(&body)).into_bytes()), (a::file_url("someone/else", "the-file"), body.clone())];
            let (asked, _, r, _) = run("someone/else", &pages, "", &d);
            assert_eq!(r, Ok(()));
            assert!(asked.iter().all(|u| u.starts_with("https://github.com/someone/else/releases/latest/download/")), "{asked:?}");
            assert!(!asked.iter().any(|u| u.contains(ADDON_SOURCE)));
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn a_file_that_does_not_match_the_list_is_refused_and_nothing_is_kept() {
            let d = data("src-bad");
            let body = b"the add-on".to_vec();
            for (list, served) in [(list_for(&body, &sum(b"something else")), body.clone()), (list_for(&body, &sum(&body)), b"the add-oN".to_vec()), (list_for(&body, &sum(&body)), b"short".to_vec())] {
                let pages = vec![(a::list_url("someone/else"), list.into_bytes()), (a::file_url("someone/else", "the-file"), served)];
                let (_, _, r, _) = run("someone/else", &pages, "", &d);
                assert!(r.is_err(), "refused");
                assert!(!dir(&d).join(EXE).exists());
                assert!(recorded_pin(&d).is_none(), "no record of a file that was refused");
            }
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn only_the_built_in_source_falls_back_to_the_old_pins() {
            let d = data("src-fallback");
            let (_, old, r, learnt) = run(ADDON_SOURCE, &[], "", &d);
            assert_eq!((old, r), (1, Ok(())));
            assert!(learnt.is_empty());
            let (asked, old, r, _) = run("someone/else", &[], "", &d);
            assert_eq!(old, 0, "a custom source has no fallback");
            assert!(r.unwrap_err().contains("no add-on list"));
            assert!(asked.iter().all(|u| u.contains("someone/else")));
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn the_testers_folder_gives_both_the_list_and_the_file() {
            let d = data("src-override");
            let folder = data("src-override-folder");
            std::fs::create_dir_all(&folder).unwrap();
            let body = b"from the folder".to_vec();
            std::fs::write(folder.join("addon.json"), list_for(&body, &sum(&body))).unwrap();
            std::fs::write(folder.join("the-file"), &body).unwrap();
            let base = folder.to_str().unwrap().to_string();
            let old_ran = std::cell::Cell::new(0);
            let r = get_from_source(
                &d,
                ADDON_SOURCE,
                "",
                &|url, limit| base_get(&base, url.rsplit('/').next().unwrap(), limit),
                &|name| base_file(&base, name),
                &|_, _| {},
                &crate::addons::Stop::default(),
                &|_, _| {},
                &|| {
                    old_ran.set(old_ran.get() + 1);
                    Ok(())
                },
            );
            assert_eq!((r, old_ran.get()), (Ok(()), 0));
            assert_eq!(pinned_in(&d, release_pin()).sha256, sum(&body));
            // A folder with no list: the built-in source falls back to the old way, as before.
            let empty = data("src-override-empty");
            std::fs::create_dir_all(&empty).unwrap();
            let e = empty.to_str().unwrap().to_string();
            let r = get_from_source(&d, ADDON_SOURCE, "", &|u, l| base_get(&e, u.rsplit('/').next().unwrap(), l), &|n| base_file(&e, n), &|_, _| {}, &crate::addons::Stop::default(), &|_, _| {}, &|| {
                old_ran.set(old_ran.get() + 1);
                Ok(())
            });
            assert_eq!((r, old_ran.get()), (Ok(()), 1));
            for p in [&d, &folder, &empty] {
                let _ = std::fs::remove_dir_all(p);
            }
        }

        #[test]
        fn a_recorded_install_is_checked_against_its_record_and_the_old_pin_otherwise() {
            let d = data("src-record");
            let base = release_pin();
            assert_eq!(pinned_in(&d, base).sha256, base.sha256, "nothing recorded: the old pin");
            std::fs::create_dir_all(dir(&d)).unwrap();
            std::fs::write(record_path(&d), r#"{"size":5,"sha256":"abc"}"#).unwrap();
            assert_eq!(pinned_in(&d, base).sha256, "abc");
            clear_record(&d);
            assert_eq!(pinned_in(&d, base).sha256, base.sha256);
            let _ = std::fs::remove_dir_all(&d);
        }

        // ---- an update ----

        /// A list for this computer naming `version` and `body`.
        fn list_v(version: &str, body: &[u8]) -> String {
            format!(r#"{{"version":"{version}","files":{{"{p}":{{"name":"the-file","size":{},"sha256":"{}"}}}}}}"#, body.len(), sum(body), p = a::platform())
        }

        fn page(source: &str, list: String) -> impl Fn(&str, u64) -> Fetched {
            let url = a::list_url(source);
            move |u: &str, _| if u == url { Fetched::Got(list.clone().into_bytes()) } else { Fetched::Missing }
        }

        /// Installs `body` from a list that named `version`, the way a download does.
        fn installed_from_list(d: &Path, version: &str, body: &[u8]) {
            let pages = vec![(a::list_url("someone/else"), list_v(version, body).into_bytes()), (a::file_url("someone/else", "the-file"), body.to_vec())];
            let (_, _, r, _) = run("someone/else", &pages, "", d);
            assert_eq!(r, Ok(()));
        }

        #[test]
        fn a_download_remembers_the_version_and_a_later_list_is_an_update() {
            let d = data("upd-version");
            installed_from_list(&d, "0.1.0", b"old program");
            assert_eq!(recorded_version(&d), "0.1.0");
            let got = check_update(&d, "someone/else", "", &page("someone/else", list_v("0.2.0", b"new program")), release_pin());
            assert_eq!(got, r#"{"update":"0.2.0"}"#);
            let same = check_update(&d, "someone/else", "", &page("someone/else", list_v("0.1.0", b"old program")), release_pin());
            assert_eq!(same, "{}");
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn an_add_on_installed_before_versions_were_kept_is_compared_by_size_and_sum() {
            let d = data("upd-unknown");
            installed_from_list(&d, "0.1.0", b"old program");
            // A record with no version, as an install made before versions were kept has.
            let rec = serde_json::json!({"size": 11, "sha256": sum(b"old program"), "source": "someone/else"});
            std::fs::write(record_path(&d), rec.to_string()).unwrap();
            assert_eq!(recorded_version(&d), "");
            assert_eq!(check_update(&d, "someone/else", "", &page("someone/else", list_v("0.2.0", b"new program")), release_pin()), r#"{"update":"0.2.0"}"#);
            assert_eq!(check_update(&d, "someone/else", "", &page("someone/else", list_v("0.2.0", b"old program")), release_pin()), "{}", "the very same file: no update");
            // No record at all (the old pins): the pinned size and sum stand in.
            clear_record(&d);
            assert_eq!(check_update(&d, "someone/else", "", &page("someone/else", list_v("0.2.0", b"new program")), release_pin()), r#"{"update":"0.2.0"}"#);
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn a_list_that_cannot_be_read_gives_no_offer() {
            let d = data("upd-quiet");
            installed_from_list(&d, "0.1.0", b"old program");
            let got = check_update(&d, "someone/else", "", &|_: &str, _| Fetched::Failed("Couldn't reach the page".into()), release_pin());
            assert!(got.contains("error") && !got.contains("update"), "{got}");
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn an_update_replaces_the_program_keeps_the_data_and_checks_before_swapping() {
            let d = data("upd-swap");
            installed_from_list(&d, "0.1.0", b"old program");
            // What the add-on keeps: its data folder and a settings file.
            std::fs::create_dir_all(dir(&d).join("data")).unwrap();
            std::fs::write(dir(&d).join("data").join("settings.json"), "mine").unwrap();
            // A damaged download changes nothing: the old program is still there and recorded.
            let bad = vec![(a::list_url("someone/else"), list_v("0.2.0", b"new program").into_bytes()), (a::file_url("someone/else", "the-file"), b"new prograM".to_vec())];
            let (_, _, r, _) = run("someone/else", &bad, "", &d);
            assert!(r.is_err());
            assert_eq!(std::fs::read(dir(&d).join(EXE)).unwrap(), b"old program");
            assert_eq!(recorded_version(&d), "0.1.0");
            // A good one swaps it, records the new version, and leaves the data alone.
            let good = vec![(a::list_url("someone/else"), list_v("0.2.0", b"new program").into_bytes()), (a::file_url("someone/else", "the-file"), b"new program".to_vec())];
            let (_, _, r, _) = run("someone/else", &good, "", &d);
            assert_eq!(r, Ok(()));
            assert_eq!(std::fs::read(dir(&d).join(EXE)).unwrap(), b"new program");
            assert_eq!(recorded_version(&d), "0.2.0");
            assert_eq!(std::fs::read_to_string(dir(&d).join("data").join("settings.json")).unwrap(), "mine");
            assert!(!dir(&d).join(format!("{EXE}.part")).exists());
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn the_testers_folder_gives_the_list_for_the_check_too() {
            let d = data("upd-folder");
            let folder = data("upd-folder-src");
            std::fs::create_dir_all(&folder).unwrap();
            installed_from_list(&d, "0.1.0", b"old program");
            std::fs::write(folder.join("addon.json"), list_v("0.3.0", b"newer")).unwrap();
            let base = folder.to_str().unwrap().to_string();
            let got = check_update(&d, ADDON_SOURCE, "", &|url, limit| base_get(&base, url.rsplit('/').next().unwrap(), limit), release_pin());
            assert_eq!(got, r#"{"update":"0.3.0"}"#);
            for p in [&d, &folder] {
                let _ = std::fs::remove_dir_all(p);
            }
        }
    }
}
