//! Translating a whole chapter folder: what lands on disk, and what is left
//! behind when a run stops part way.
#![cfg(feature = "onnx")]

use holo_translate::chapter::{self, Note, Options};
use holo_translate::lines::Script;
use holo_translate::page::Models;
use holo_translate::provider::{Ask, AskError};
use holo_translate::reader::Reader;
use holo_translate::model;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Answers every box it is sent with "T<page>.<box>".
#[derive(Default)]
struct FakeAsk {
    asked: usize,
}

impl Ask for FakeAsk {
    fn ask(&mut self, _system: &str, user: &str) -> Result<String, AskError> {
        self.asked += 1;
        let mut out = String::new();
        for l in user.lines() {
            if let Some((key, _)) = l.split_once("  ")
                && let Some((p, b)) = key.split_once('-')
                    && p.parse::<usize>().is_ok() && b.parse::<usize>().is_ok() {
                        out += &format!("{p}-{b} T{p}.{b}\n");
                    }
        }
        out += "notes: none\n";
        Ok(out)
    }
}

/// Answers with chatter and never a numbered line.
struct Chatter;

impl Ask for Chatter {
    fn ask(&mut self, _: &str, _: &str) -> Result<String, AskError> {
        Ok("I'm sorry, I can only help with that if you tell me more.".into())
    }
}

/// Answers like FakeAsk and keeps what each request carried from before.
#[derive(Default)]
struct Remembering {
    inner: FakeAsk,
    seen: Vec<Vec<(String, String)>>,
    users: Vec<String>,
}

impl Ask for Remembering {
    fn ask(&mut self, system: &str, user: &str) -> Result<String, AskError> {
        self.ask_after(system, &[], user)
    }
    fn ask_after(&mut self, system: &str, earlier: &[holo_translate::provider::Turn], user: &str) -> Result<String, AskError> {
        self.seen.push(earlier.iter().map(|t| (t.user.clone(), t.assistant.clone())).collect());
        self.users.push(user.to_string());
        self.inner.ask(system, user)
    }
}

/// Refuses every time, counting how often it was asked.
#[derive(Default)]
struct CountingRefuser {
    asked: usize,
}

impl Ask for CountingRefuser {
    fn ask(&mut self, _: &str, _: &str) -> Result<String, AskError> {
        self.asked += 1;
        Ok("I'm sorry, but I can't help with translating this content.".into())
    }
}

/// Answers with chatter that is not a refusal, and never a numbered line.
struct Rambling;

impl Ask for Rambling {
    fn ask(&mut self, _: &str, _: &str) -> Result<String, AskError> {
        Ok("What lovely pages! The art is wonderful.".into())
    }
}

struct NoKey;

impl Ask for NoKey {
    fn ask(&mut self, _: &str, _: &str) -> Result<String, AskError> {
        Err(AskError::Auth("invalid key".into()))
    }
}

fn models() -> Option<Models> {
    let m = holo_translate::assets().join("models");
    if !m.join("ko.onnx").is_file() || !holo_translate::assets().join("data/ko/8034447a").is_dir() {
        eprintln!("assets missing — skipping");
        return None;
    }
    Some(Models {
        sorter: model::open(&m.join("v4s_float_0514.onnx")).unwrap(),
        tracer: model::open(&m.join("ctm384.onnx")).unwrap(),
        reader: Reader::open(model::open(&m.join("ko.onnx")).unwrap(), &m.join("ko.dict.txt")).unwrap(),
    })
}

/// A fresh copy of the golden Korean chapter (pages only).
fn chapter_copy(name: &str, pages: usize) -> PathBuf {
    let dst = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chapter-{name}"));
    let _ = std::fs::remove_dir_all(&dst);
    std::fs::create_dir_all(&dst).unwrap();
    let src = holo_translate::assets().join("data/ko/8034447a");
    for i in 0..pages {
        let f = format!("p{i:02}.jpg");
        std::fs::copy(src.join(&f), dst.join(&f)).unwrap();
    }
    dst
}

fn opts() -> Options {
    Options { language: "English".into(), script: Script::Korean, pages_per_request: 2, pictures: false }
}

fn no_parts(dir: &Path) -> bool {
    let tl = chapter::translated_dir(dir);
    !tl.is_dir() || std::fs::read_dir(tl).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part"))
}

fn run(dir: &Path, m: &mut Models, ask: &mut (dyn Ask + Send), cancel: &AtomicBool) -> anyhow::Result<Note> {
    chapter::translate(dir, m, ask, ("OpenAI-compatible", "fake"), &opts(), &mut |_, _| {}, cancel)
}

#[test]
fn chapter_is_translated() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("whole", 5);
    let before: Vec<Vec<u8>> = (0..5).map(|i| std::fs::read(dir.join(format!("p{i:02}.jpg"))).unwrap()).collect();
    let mut ask = FakeAsk { asked: 0 };
    let note = run(&dir, &mut m, &mut ask, &AtomicBool::new(false)).unwrap();
    assert!(chapter::is_translated(&dir));
    assert_eq!(ask.asked, 3, "five pages, two per request");
    assert!(note.boxes > 0 && note.translated > 0 && note.translated <= note.boxes, "{note:?}");
    assert_eq!((note.language.as_str(), note.provider.as_str(), note.model.as_str()), ("English", "OpenAI-compatible", "fake"));
    let tl = chapter::translated_dir(&dir);
    for (i, b) in before.iter().enumerate() {
        let name = format!("p{i:02}.jpg");
        assert_eq!(&std::fs::read(dir.join(&name)).unwrap(), b, "original {name} changed");
        let out = image::load_from_memory(&std::fs::read(tl.join(&name)).unwrap()).unwrap();
        let orig = image::load_from_memory(b).unwrap();
        assert_eq!((out.width(), out.height()), (orig.width(), orig.height()));
    }
    assert!(no_parts(&dir));
    // At least one page really changed.
    let changed = (0..5).any(|i| std::fs::read(tl.join(format!("p{i:02}.jpg"))).unwrap() != before[i]);
    assert!(changed);
}

#[test]
fn blank_page_is_copied() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("blank", 1);
    let blank = image::RgbImage::from_pixel(800, 1200, image::Rgb([255, 255, 255]));
    blank.save(dir.join("p01.png")).unwrap();
    let bytes = std::fs::read(dir.join("p01.png")).unwrap();
    run(&dir, &mut m, &mut FakeAsk { asked: 0 }, &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(chapter::translated_dir(&dir).join("p01.png")).unwrap(), bytes);
}

#[test]
fn cancel_leaves_no_note() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("cancel", 3);
    let cancel = AtomicBool::new(false);
    let mut ask = FakeAsk { asked: 0 };
    let r = chapter::translate(&dir, &mut m, &mut ask, ("x", "y"), &opts(), &mut |done, _| {
        if done >= 1 {
            cancel.store(true, Ordering::SeqCst);
        }
    }, &cancel);
    assert!(r.is_err());
    assert!(!dir.join(".tl.json").exists());
    assert!(!chapter::is_translated(&dir));
    assert!(no_parts(&dir));
    run(&dir, &mut m, &mut ask, &AtomicBool::new(false)).unwrap();
    assert!(chapter::is_translated(&dir));
}

#[test]
fn stale_parts_are_cleared() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("stale", 1);
    let tl = chapter::translated_dir(&dir);
    std::fs::create_dir_all(&tl).unwrap();
    std::fs::write(tl.join("p00.jpg.part"), b"half a page").unwrap();
    std::fs::write(dir.join(".tl.json"), b"").unwrap();
    assert!(!chapter::is_translated(&dir));
    run(&dir, &mut m, &mut FakeAsk { asked: 0 }, &AtomicBool::new(false)).unwrap();
    assert!(no_parts(&dir));
    assert!(chapter::is_translated(&dir));
    let note: Note = serde_json::from_slice(&std::fs::read(dir.join(".tl.json")).unwrap()).unwrap();
    assert_eq!(note.language, "English");
}

#[test]
fn failed_request_leaves_no_note() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("nokey", 1);
    let e = run(&dir, &mut m, &mut NoKey, &AtomicBool::new(false)).unwrap_err();
    assert!(e.to_string().contains("key"), "{e}");
    assert!(!dir.join(".tl.json").exists());
    assert!(no_parts(&dir));
}

#[test]
fn replies_with_no_lines_are_an_error() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("chatter", 2);
    let e = run(&dir, &mut m, &mut Rambling, &AtomicBool::new(false)).unwrap_err();
    assert!(e.to_string().contains("no translated lines"), "{e}");
    assert!(!chapter::is_translated(&dir));
    assert!(no_parts(&dir));
}

/// Keeps the log lines a run writes.
#[derive(Default)]
struct Recorder {
    lines: Vec<String>,
}

impl chapter::Report for Recorder {
    fn progress(&mut self, _done: usize, _total: usize) {}
    fn log(&mut self, line: String) {
        self.lines.push(line);
    }
}

fn run_logged(dir: &Path, m: &mut Models, ask: &mut (dyn Ask + Send)) -> (anyhow::Result<Note>, String) {
    let mut rec = Recorder::default();
    let r = chapter::translate(dir, m, ask, ("x", "y"), &opts(), &mut rec, &AtomicBool::new(false));
    (r, rec.lines.join("\n"))
}

#[test]
fn the_log_tells_what_happened() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("log", 2);
    let (r, log) = run_logged(&dir, &mut m, &mut FakeAsk { asked: 0 });
    r.unwrap();
    assert!(log.contains("Page 1 of 2:"), "{log}");
    assert!(log.contains("Asked about pages 1-2"), "{log}");
    assert!(log.contains("Reply in"), "{log}");
    assert!(log.contains("Lettered"), "{log}");
}

#[test]
fn a_refusal_in_plain_words_is_named_and_quoted() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("refuse", 2);
    let (r, log) = run_logged(&dir, &mut m, &mut Chatter);
    let e = format!("{:#}", r.unwrap_err());
    assert!(e.contains("refused"), "{e}");
    assert!(log.contains("I'm sorry, I can only help"), "the reply is quoted: {log}");
}

#[test]
fn a_service_error_is_in_the_log() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("nokey", 1);
    let (r, log) = run_logged(&dir, &mut m, &mut NoKey);
    assert!(r.is_err());
    assert!(log.contains("the service refused the key: invalid key"), "{log}");
}

#[test]
fn a_refusal_before_anything_is_translated_stops_at_once() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("refuse-early", 4); // two requests' worth at 2 pages a request
    let mut ask = CountingRefuser::default();
    let (r, log) = run_logged(&dir, &mut m, &mut ask);
    assert!(format!("{:#}", r.unwrap_err()).contains("refused"));
    assert_eq!(ask.asked, 1, "no second request after a refusal: {log}");
    // Page 3 may be read while the first request is out; it is never asked about.
    assert!(!log.contains("Asked about pages 3-4"), "{log}");
}

#[test]
fn each_request_carries_the_chapter_so_far() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("conversation", 5); // three requests at 2 pages each (2, 2, 1)
    let mut ask = Remembering::default();
    let (r, _log) = run_logged(&dir, &mut m, &mut ask);
    r.unwrap();
    assert_eq!(ask.seen.len(), 3);
    assert!(ask.seen[0].is_empty(), "the first request starts the conversation");
    assert_eq!(ask.seen[1].len(), 1);
    assert_eq!(ask.seen[1][0].0, ask.users[0], "the earlier pages, word for word");
    assert!(ask.seen[1][0].1.contains("T1."), "and the model's own answer to them: {}", ask.seen[1][0].1);
    assert_eq!(ask.seen[2].len(), 2);
    assert_eq!(ask.seen[2][0], ask.seen[1][0], "earlier turns never change, so the service can reuse them");
}

/// Keeps the log where the stand-in service can see it.
struct SharedLog(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl chapter::Report for SharedLog {
    fn progress(&mut self, _done: usize, _total: usize) {}
    fn log(&mut self, line: String) {
        self.0.lock().unwrap().push(line);
    }
}

/// Holds its first answer until page 3 has been read, as a slow service would.
struct Slow {
    inner: FakeAsk,
    log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    saw_page_3: bool,
}

impl Ask for Slow {
    fn ask(&mut self, system: &str, user: &str) -> Result<String, AskError> {
        if self.inner.asked == 0 {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while std::time::Instant::now() < until {
                if self.log.lock().unwrap().iter().any(|l| l.starts_with("Page 3 of")) {
                    self.saw_page_3 = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        self.inner.ask(system, user)
    }
}

#[test]
fn pages_are_read_while_a_request_is_out() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("pipeline", 5);
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut ask = Slow { inner: FakeAsk::default(), log: log.clone(), saw_page_3: false };
    let note = chapter::translate(&dir, &mut m, &mut ask, ("x", "y"), &opts(), &mut SharedLog(log.clone()), &AtomicBool::new(false)).unwrap();
    assert!(ask.saw_page_3, "page 3 was read while pages 1-2 were with the service");
    assert!(note.translated > 0);
    let lines = log.lock().unwrap().clone();
    let pos = |p: &str| lines.iter().position(|l| l.starts_with(p)).unwrap_or_else(|| panic!("{p}: {lines:#?}"));
    assert!(pos("Page 3 of") < pos("Reply in"), "{lines:#?}");
    assert!(pos("Lettered page 5") > pos("Lettered page 1"));
    assert_eq!(std::fs::read_dir(chapter::translated_dir(&dir)).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".jpg")).count(), 5, "every page is written");
}

/// Answers like FakeAsk and keeps the instructions and pictures of each request.
#[derive(Default)]
struct Seeing {
    inner: FakeAsk,
    systems: Vec<String>,
    users: Vec<String>,
    labels: Vec<Vec<String>>,
}

impl Ask for Seeing {
    fn ask(&mut self, system: &str, user: &str) -> Result<String, AskError> {
        self.ask_seeing(system, &[], user, &[])
    }
    fn ask_seeing(
        &mut self,
        system: &str,
        _earlier: &[holo_translate::provider::Turn],
        user: &str,
        pictures: &[holo_translate::provider::Picture],
    ) -> Result<String, AskError> {
        self.systems.push(system.to_string());
        self.users.push(user.to_string());
        self.labels.push(pictures.iter().map(|p| p.label.clone()).collect());
        self.inner.ask(system, user)
    }
}

fn numbered(user: &str) -> Vec<String> {
    user.lines().filter_map(|l| l.split_once("  ").map(|(k, _)| k.to_string())).filter(|k| k.contains('-')).collect()
}

#[test]
fn pictures_of_every_box_go_with_each_request_when_asked() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("pictures", 4);
    let mut ask = Seeing::default();
    let o = Options { pictures: true, ..opts() };
    chapter::translate(&dir, &mut m, &mut ask, ("OpenAI-compatible", "fake"), &o, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
    assert!(!ask.users.is_empty());
    for (user, labels) in ask.users.iter().zip(&ask.labels) {
        assert_eq!(&numbered(user), labels, "one picture per box, in the same order");
    }
    assert!(ask.systems.iter().all(|s| s.contains("Pictures:")));
}

#[test]
fn no_pictures_unless_asked() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("no-pictures", 2);
    let mut ask = Seeing::default();
    chapter::translate(&dir, &mut m, &mut ask, ("OpenAI-compatible", "fake"), &opts(), &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
    assert!(ask.labels.iter().all(|l| l.is_empty()));
    assert!(ask.systems.iter().all(|s| !s.contains("Pictures:")));
}

/// A small page (a web strip's width) is read at a larger size and lettered back at the size it came in.
#[test]
fn a_small_page_is_read_enlarged_and_comes_back_at_its_own_size() {
    let a = holo_translate::assets();
    let src = a.join("data/ja/001ebedc");
    if !a.join("pack/sorter.onnx").is_file() || !src.join("p01.jpg").is_file() {
        eprintln!("assets missing — skipping");
        return;
    }
    let mut m = holo_translate::pack::open_models(&a.join("pack"), Script::Japanese).unwrap();
    let ja = Options { language: "English".into(), script: Script::Japanese, pages_per_request: 4, pictures: false };
    let tmp = |name: &str| {
        let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("small-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    };
    let go = |d: &Path, m: &mut Models| chapter::translate(d, m, &mut FakeAsk::default(), ("x", "fake"), &ja, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();

    // Big pages are untouched by the rule: the same boxes as before it existed (3 pages: 20).
    let big = tmp("big");
    for p in ["p00.jpg", "p01.jpg", "p02.jpg"] {
        std::fs::copy(src.join(p), big.join(p)).unwrap();
    }
    assert_eq!(go(&big, &mut m).boxes, 20, "no big page lost a box");

    // The same page as a web strip's 800 pixels.
    let small = tmp("small");
    let page = holo_translate::img::load(&src.join("p01.jpg")).unwrap();
    let h = (page.height() as f32 * 800.0 / page.width() as f32) as u32;
    image::imageops::resize(&page, 800, h, image::imageops::FilterType::Lanczos3).save(small.join("p01.png")).unwrap();
    let t = std::time::Instant::now();
    let note = go(&small, &mut m);
    eprintln!("small page: {} boxes in {:.1} s", note.boxes, t.elapsed().as_secs_f32());
    assert!(note.boxes >= 7, "the 800-pixel copy of a page with 10 boxes finds most of them: {}", note.boxes);
    let out = image::open(chapter::translated_dir(&small).join("p01.png")).unwrap();
    assert_eq!((out.width(), out.height()), (800, h), "lettered back at the original size");
}

/// Answers like FakeAsk, except the listed requests (counting from 1) come back with no text at all.
struct EmptyFor {
    inner: FakeAsk,
    empty: Vec<usize>,
    calls: usize,
}

impl Ask for EmptyFor {
    fn ask(&mut self, system: &str, user: &str) -> Result<String, AskError> {
        self.calls += 1;
        if self.empty.contains(&self.calls) {
            return Err(AskError::Empty);
        }
        self.inner.ask(system, user)
    }
}

#[test]
fn an_empty_answer_for_some_pages_does_not_stop_the_chapter() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("empty-some", 5);
    // Pages 1-2 fine; pages 3-4 come back empty twice (the retry too); page 5 fine.
    let mut ask = EmptyFor { inner: FakeAsk::default(), empty: vec![2, 3], calls: 0 };
    let (r, log) = run_logged(&dir, &mut m, &mut ask);
    let note = r.unwrap_or_else(|e| panic!("{e:#}\n{log}"));
    assert!(note.translated > 0, "{log}");
    assert!(log.contains("2 pages had no text"), "{log}");
    assert!(log.contains("Lettered page 1"), "{log}");
    assert_eq!(std::fs::read_dir(chapter::translated_dir(&dir)).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".jpg")).count(), 5, "every page is written");
}

#[test]
fn one_empty_answer_is_tried_again_first() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("empty-once", 2);
    let mut ask = EmptyFor { inner: FakeAsk::default(), empty: vec![1], calls: 0 };
    let (r, log) = run_logged(&dir, &mut m, &mut ask);
    r.unwrap_or_else(|e| panic!("{e:#}\n{log}"));
    assert_eq!(ask.calls, 2, "{log}");
    assert!(!log.contains("pages had no text") && !log.contains("left as they were"), "{log}");
}

#[test]
fn only_empty_answers_end_in_an_error_naming_it() {
    let Some(mut m) = models() else { return };
    let dir = chapter_copy("empty-all", 2);
    let mut ask = EmptyFor { inner: FakeAsk::default(), empty: vec![1, 2, 3, 4], calls: 0 };
    let (r, _log) = run_logged(&dir, &mut m, &mut ask);
    assert!(format!("{:#}", r.unwrap_err()).contains("no text"));
}
