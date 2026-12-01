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
    Options { language: "English".into(), script: Script::Korean, pages_per_request: 2 }
}

fn no_parts(dir: &Path) -> bool {
    let tl = chapter::translated_dir(dir);
    !tl.is_dir() || std::fs::read_dir(tl).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part"))
}

fn run(dir: &Path, m: &mut Models, ask: &mut dyn Ask, cancel: &AtomicBool) -> anyhow::Result<Note> {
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
    let e = run(&dir, &mut m, &mut Chatter, &AtomicBool::new(false)).unwrap_err();
    assert!(e.to_string().contains("no translated lines"), "{e}");
    assert!(!chapter::is_translated(&dir));
    assert!(no_parts(&dir));
}
