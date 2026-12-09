//! The phone's self-test, `--bench`: runs the heavy jobs once on this device and writes what they
//! cost into Documents/bench.txt, a line at a time (so if the system ends the app, the last line
//! says where). The pages come from Documents/bench/ (copied there by the tester); translation
//! uses placeholder sentences, so nothing is sent anywhere and only the models' work is measured.

use crate::probe;
use holo_translate::chapter::{self, Options};
use holo_translate::lines::Script;
use holo_translate::provider::{Ask, AskError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

struct Report {
    file: std::fs::File,
    t0: Instant,
}

impl Report {
    fn line(&mut self, s: &str) {
        let _ = writeln!(self.file, "{:>8.2}s  {s}", self.t0.elapsed().as_secs_f64());
        let _ = self.file.flush();
        let _ = self.file.sync_all();
    }
}

/// Answers every box with a sentence about as long as a real line would be.
struct Placeholder;

impl Ask for Placeholder {
    fn ask(&mut self, _system: &str, user: &str) -> Result<String, AskError> {
        const WORDS: &str = "well I really did not expect to see you here today so let us talk about what happened before";
        let mut out = String::new();
        for l in user.lines() {
            let Some((key, rest)) = l.split_once("  ") else { continue };
            let Some((p, b)) = key.split_once('-') else { continue };
            if p.parse::<usize>().is_err() || b.parse::<usize>().is_err() {
                continue;
            }
            let read = rest.rsplit("]  ").next().unwrap_or("").chars().filter(|c| !c.is_whitespace()).count();
            let want = (read * 2).clamp(6, WORDS.len());
            let cut = WORDS[..want].rsplit_once(' ').map(|(a, _)| a).unwrap_or(&WORDS[..want]);
            out += &format!("{p}-{b} {cut}!\n");
        }
        Ok(out)
    }
}

/// Runs `f` and reports its time and the most memory the app held meanwhile.
fn stage<T>(r: &mut Report, peak: &Arc<AtomicU64>, name: &str, f: impl FnOnce(&mut Report) -> T) -> T {
    peak.store(0, Ordering::Relaxed);
    let before = probe::footprint_mb();
    let t = Instant::now();
    r.line(&format!("{name}: start (memory {before:.0} MB, {:.0} MB left before the limit, heat {})", probe::available_mb(), probe::thermal()));
    let out = f(r);
    let top = (peak.load(Ordering::Relaxed) as f64 / 1048576.0).max(probe::footprint_mb());
    r.line(&format!("{name}: done in {:.2} s, peak memory {top:.0} MB, now {:.0} MB, heat {}", t.elapsed().as_secs_f64(), probe::footprint_mb(), probe::thermal()));
    out
}

pub fn start(docs: PathBuf, data: PathBuf, launch_s: f64) {
    let _ = std::thread::Builder::new().name("bench".into()).spawn(move || run(&docs, &data, launch_s));
}

fn run(docs: &Path, data: &Path, launch_s: f64) {
    let Ok(file) = std::fs::File::create(docs.join("bench.txt")) else { return };
    let mut r = Report { file, t0: Instant::now() };
    r.line(&format!("device: {}", probe::info()));
    r.line(&format!("heat {}, memory {:.0} MB, {:.0} MB left before the limit", probe::thermal(), probe::footprint_mb(), probe::available_mb()));
    r.line(&format!("process age when the bench started: {launch_s:.1} s"));
    r.line(&format!("MetalFX: {}", match probe::metalfx_supported() {
        None => "not in this system".to_string(),
        Some(b) => format!("spatial scaler supportsDevice = {b}"),
    }));
    // Memory at rest: the app has drawn its first screens and nothing else runs.
    std::thread::sleep(Duration::from_secs(8));
    r.line(&format!("at rest (8 s after the bench began): memory {:.0} MB, {:.0} MB left before the limit", probe::footprint_mb(), probe::available_mb()));

    let peak = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    {
        let (peak, stop) = (peak.clone(), stop.clone());
        let _ = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let f = (probe::footprint_mb() * 1048576.0) as u64;
                peak.fetch_max(f, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(40));
            }
        });
    }

    // The pack: downloaded here the way the app does it (Japanese only).
    let pack = crate::translator::pack_dir(data);
    if !pack.join("sorter.onnx").exists() {
        stage(&mut r, &peak, "translation pack download (ja)", |r| {
            let stopper = holo_packfile::Stop::default();
            let fetch = |name: &str| -> Result<Box<dyn std::io::Read>, String> {
                let resp = ureq::get(&format!("{}{name}", holo_packfile::BASE)).call().map_err(|e| e.to_string())?;
                Ok(Box::new(resp.into_body().into_reader()))
            };
            let res = holo_packfile::download(&pack, "ja", &fetch, &|_, _| {}, &stopper);
            r.line(&format!("pack download result: {:?}, {:.1} MB on disk", res.as_ref().map(|_| "ok"), holo_packfile::dir_bytes(&pack) as f64 / 1048576.0));
        });
    } else {
        r.line("translation pack already on the phone, download skipped");
    }

    // One page through the models: open them, read the page, letter it.
    let ch = docs.join("bench/ch");
    let pages = chapter::pages(&ch).unwrap_or_default();
    if pages.is_empty() {
        r.line("no test pages in Documents/bench/ch: translation skipped");
    } else {
        let mut models = stage(&mut r, &peak, "translation: open the models on the graphics chip", |r| match holo_translate::pack::open_models(&pack, Script::Japanese) {
            Ok(m) => Some(m),
            Err(e) => {
                r.line(&format!("open failed: {e}"));
                None
            }
        });
        if let Some(m) = models.as_mut() {
            let opts = Options { language: "English".into(), script: Script::Japanese, pages_per_request: 4, pictures: false };
            for round in 1..=2 {
                stage(&mut r, &peak, &format!("translation: {} page(s), run {round}", pages.len()), |r| {
                    let mut ask = Placeholder;
                    let mut last = Instant::now();
                    let note = chapter::translate(&ch, m, &mut ask, ("placeholder", "placeholder"), &opts, &mut |done, total| {
                        r.line(&format!("   page {done} of {total} read in {:.2} s", last.elapsed().as_secs_f64()));
                        last = Instant::now();
                    }, &AtomicBool::new(false));
                    match note {
                        Ok(n) => r.line(&format!("   {} text boxes found, {} lettered", n.boxes, n.translated)),
                        Err(e) => r.line(&format!("   failed: {e}")),
                    }
                });
            }
        }
    }

    // Page sharpening: one page, both models.
    let sharp = docs.join("bench/sharpen.png");
    if let Ok(img) = image::open(&sharp) {
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        let mut s = holo_sharpen::Sharpener::new();
        for (name, model) in [("XLSR", holo_sharpen::Model::Xlsr), ("Real-ESRGAN", holo_sharpen::Model::RealEsrgan)] {
            for round in 1..=2 {
                stage(&mut r, &peak, &format!("sharpen {w}x{h} page with {name}, run {round}"), |r| match s.upscale(w, h, rgba.as_raw(), &model) {
                    Some((ow, oh, _)) => r.line(&format!("   result {ow}x{oh} (card: {})", s.device.clone().unwrap_or_default())),
                    None => r.line(&format!("   no result (card: {:?})", s.device)),
                });
            }
        }
    } else {
        r.line("no Documents/bench/sharpen.png: sharpening skipped");
    }
    stop.store(true, Ordering::Relaxed);
    r.line(&format!("peak memory over the whole bench was seen above per stage; heat now {}", probe::thermal()));
    r.line("BENCH-END");
}
