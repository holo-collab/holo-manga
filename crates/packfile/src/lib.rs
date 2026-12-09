//! Downloaded files that are checked before they are kept, shared by the desktop and iPhone apps. The translation pack (the ONNX models that find and read the text on a page,
//! downloaded from the project's Hugging Face repository when someone asks for a language.
//! Each file is checked against its size and SHA-256 sum before it is kept.

use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What a download that was stopped answers with.
pub const CANCELLED: &str = "cancelled";

/// A stop button for one download.
#[derive(Default)]
pub struct Stop(AtomicBool);

impl Stop {
    pub fn press(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn clear(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
    pub fn pressed(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// How often a download says how far it is.
pub const EVERY: Duration = Duration::from_millis(120);

/// Lets a download report bytes no more than a few times a second, and the last count always.
pub struct Throttle {
    last: Option<Instant>,
}

impl Throttle {
    pub fn new() -> Throttle {
        Throttle { last: None }
    }

    pub fn due(&mut self, done: u64, total: u64) -> bool {
        let now = Instant::now();
        let end = total > 0 && done >= total;
        if end || self.last.is_none_or(|t| now.duration_since(t) >= EVERY) {
            self.last = Some(now);
            return true;
        }
        false
    }
}

/// What a folder takes, in bytes (0 if it isn't there).
pub fn dir_bytes(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_bytes(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

pub const BASE: &str = "https://huggingface.co/sebekblessing/holo-manga-translate/resolve/desktop-v1/desktop/";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackFile {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

const fn f(name: &'static str, size: u64, sha256: &'static str) -> PackFile {
    PackFile { name, size, sha256 }
}

/// Needed whatever the language.
pub const CORE: [PackFile; 2] = [
    f("sorter.onnx", 41393650, "841da5c69b0f8c582e2654577b9bb2af462733df1c654471a932fe476700fa53"),
    f("tracer.onnx", 57312853, "ae09a716c2779c8289a72a79b30efb981a160fdecdd69acf23bc994c973fe6d2"),
];

const ZH: [PackFile; 2] = [
    f("reader-zh.onnx", 21159378, "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634"),
    f("zh.dict.txt", 74947, "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d"),
];

/// Each language's reader and its character list, by the codes the app asks with.
pub fn language(code: &str) -> Option<[PackFile; 2]> {
    match code {
        "ja" => Some([
            f("reader-ja.onnx", 21143614, "f5e318ecb0dc79ae2e82873e4356564c4f8c2b6201468ad1124a7e2f269c9f2a"),
            f("ja.dict.txt", 74947, "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d"),
        ]),
        "ko" => Some([
            f("reader-ko.onnx", 13450652, "7cc1789ea59a45c4c0419f9749718bd5f57cbcaf4cf56c9b0294da3eabd0955c"),
            f("ko.dict.txt", 47451, "a88071c68c01707489baa79ebe0405b7beb5cca229f4fc94cc3ef992328802d7"),
        ]),
        // PP-OCRv6 small reads Latin letters (English, Indonesian...) as well as Chinese.
        "zh" | "latin" => Some(ZH),
        _ => None,
    }
}

/// The files `langs` (comma separated) need, core first, each once. Unknown codes are skipped.
pub fn files_for(langs: &str) -> Vec<PackFile> {
    let mut out = CORE.to_vec();
    for code in langs.split(',').map(str::trim) {
        for f in language(code).into_iter().flatten() {
            if !out.iter().any(|o| o.name == f.name) {
                out.push(f);
            }
        }
    }
    out
}

fn sum_of_file(path: &Path) -> Option<String> {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    let mut file = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// True when `dir` already has `f` with the right size and sum.
pub fn is_intact(dir: &Path, f: &PackFile) -> bool {
    let p = dir.join(f.name);
    std::fs::metadata(&p).is_ok_and(|m| m.len() == f.size) && sum_of_file(&p).as_deref() == Some(f.sha256)
}

/// Fetches each file `langs` need that isn't already intact, through `fetch` (a reader of the
/// file's bytes), keeping it only when its size and sum match. `progress` hears the bytes that
/// have arrived over the bytes to fetch, a few times a second. Pressing `stop` ends it with
/// [CANCELLED], removing the file it was on. The answer is what to tell the person.
pub fn download(
    dir: &Path,
    langs: &str,
    fetch: &dyn Fn(&str) -> Result<Box<dyn Read>, String>,
    progress: &dyn Fn(u64, u64),
    stop: &Stop,
) -> Result<String, String> {
    download_files(dir, &files_for(langs), fetch, progress, stop)
}

pub fn download_files(
    dir: &Path,
    files: &[PackFile],
    fetch: &dyn Fn(&str) -> Result<Box<dyn Read>, String>,
    progress: &dyn Fn(u64, u64),
    stop: &Stop,
) -> Result<String, String> {
    use sha2::Digest;
    let needed: Vec<&PackFile> = files.iter().filter(|f| !is_intact(dir, f)).collect();
    if needed.is_empty() {
        return Ok("Translation pack ready".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make the pack folder: {e}"))?;
    let total: u64 = needed.iter().map(|f| f.size).sum();
    let mut done = 0u64;
    let mut throttle = Throttle::new();
    progress(0, total);
    for f in needed {
        let part = dir.join(format!("{}.part", f.name));
        let result = (|| -> Result<(), String> {
            let mut src = fetch(f.name)?;
            let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
            let mut h = sha2::Sha256::new();
            let (mut got, mut buf) = (0u64, vec![0u8; 1 << 16]);
            loop {
                if stop.pressed() {
                    return Err(CANCELLED.to_string());
                }
                let n = src.read(&mut buf).map_err(|e| format!("the download broke off: {e}"))?;
                if n == 0 {
                    break;
                }
                got += n as u64;
                if got > f.size {
                    return Err("the file is larger than it should be".into());
                }
                h.update(&buf[..n]);
                std::io::Write::write_all(&mut out, &buf[..n]).map_err(|e| e.to_string())?;
                if throttle.due(done + got, total) {
                    progress(done + got, total);
                }
            }
            let sum: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if got != f.size || sum != f.sha256 {
                return Err("the file arrived damaged".into());
            }
            drop(out);
            std::fs::rename(&part, dir.join(f.name)).map_err(|e| e.to_string())
        })();
        if let Err(e) = result {
            let _ = std::fs::remove_file(&part);
            if e == CANCELLED {
                return Err(e);
            }
            return Err(format!("Couldn't download {}: {e}", f.name));
        }
        done += f.size;
    }
    Ok("Translation pack ready".into())
}

/// Removes the pack.
pub fn delete(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("holo-tlpack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_language_needs_the_core_files_then_its_own_each_once() {
        let names = |l| files_for(l).iter().map(|f| f.name).collect::<Vec<_>>();
        assert_eq!(names("ja"), ["sorter.onnx", "tracer.onnx", "reader-ja.onnx", "ja.dict.txt"]);
        assert_eq!(names("latin,zh"), ["sorter.onnx", "tracer.onnx", "reader-zh.onnx", "zh.dict.txt"]);
        assert_eq!(names("xx"), ["sorter.onnx", "tracer.onnx"]);
    }

    /// A pack of two tiny files standing in for the real ones.
    fn tiny(dir: &Path, good: &[u8], fetched: &RefCell<Vec<String>>, serve: &[u8]) -> Result<String, String> {
        let sum = sha256_hex(good);
        let file = PackFile { name: "a.onnx", size: good.len() as u64, sha256: Box::leak(sum.into_boxed_str()) };
        download_files(dir, &[file], &|name: &str| {
            fetched.borrow_mut().push(name.to_string());
            Ok(Box::new(std::io::Cursor::new(serve.to_vec())) as Box<dyn Read>)
        }, &|_, _| {}, &Stop::default())
    }

    #[test]
    fn progress_counts_real_bytes_over_what_is_left_to_fetch_and_cancel_leaves_no_part() {
        let d = dir("progress");
        let good = b"0123456789";
        let sum = sha256_hex(good);
        let file = PackFile { name: "p.onnx", size: good.len() as u64, sha256: Box::leak(sum.into_boxed_str()) };
        let told = RefCell::new(vec![]);
        download_files(&d, &[file], &|_| Ok(Box::new(std::io::Cursor::new(good.to_vec())) as Box<dyn Read>), &|done, total| told.borrow_mut().push((done, total)), &Stop::default()).unwrap();
        assert_eq!(told.borrow().first().copied(), Some((0, 10)), "it starts at nothing of the whole");
        assert_eq!(told.borrow().last().copied(), Some((10, 10)), "and ends at the whole");
        let _ = std::fs::remove_dir_all(&d);
        let stop = Stop::default();
        stop.press();
        let e = download_files(&d, &[file], &|_| Ok(Box::new(std::io::Cursor::new(good.to_vec())) as Box<dyn Read>), &|_, _| {}, &stop).unwrap_err();
        assert_eq!(e, CANCELLED);
        assert!(!d.join("p.onnx").exists() && !d.join("p.onnx.part").exists(), "no partial file");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_is_kept_only_when_its_sum_matches_and_is_not_fetched_twice() {
        let d = dir("sum");
        let fetched = RefCell::new(vec![]);
        assert!(tiny(&d, b"model", &fetched, b"modex").is_err(), "a damaged download is refused");
        assert!(!d.join("a.onnx").exists());
        assert!(tiny(&d, b"model", &fetched, b"model").is_ok());
        assert_eq!(std::fs::read(d.join("a.onnx")).unwrap(), b"model");
        tiny(&d, b"model", &fetched, b"model").unwrap();
        assert_eq!(fetched.borrow().len(), 2, "the intact file wasn't fetched again");
        let _ = std::fs::remove_dir_all(&d);
    }
}
