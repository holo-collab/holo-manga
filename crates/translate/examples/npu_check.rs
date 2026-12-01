//! Run the pack's three models on the processor, the graphics chip and the
//! neural unit, and say how long each takes and whether the page reads the same.
//!
//!     npu_check <pack dir> <page image> <ja|ko|zh>
//!
//! Push it with the pack, LiteRT's two libraries and Qualcomm's runtime to a
//! scratch folder; point `MANGATL_TFLITE_LIB`, `MANGATL_TFLITE_GPU_LIB`,
//! `MANGATL_QNN_DIR` (and optionally `MANGATL_QNN_CACHE`) at them.

use anyhow::{Context, Result};
use holo_translate::lines::Script;
use holo_translate::model::tflite::{self, Backend};
use holo_translate::model::Model;
use holo_translate::page::{self, Models};
use holo_translate::reader::Reader;
use holo_translate::{sorter, tracer};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn open(path: &Path, b: Backend) -> (Box<dyn Model>, String) {
    let t = Instant::now();
    match tflite::open_at(path, b) {
        Ok(m) => (m, format!("{b:?} {:.2}s", t.elapsed().as_secs_f32())),
        Err(e) => {
            let m = tflite::open_at(path, Backend::Cpu).expect("the processor always works");
            (m, format!("Cpu (wanted {b:?}: {e:#})"))
        }
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let pack = PathBuf::from(args.get(1).context("pack dir")?);
    let img = image::open(args.get(2).context("page image")?)?.to_rgb8();
    let lang = args.get(3).map(String::as_str).unwrap_or("ko");
    let script = Script::from_lang(lang).context("ja, ko or zh")?;
    let only: Option<Vec<String>> = std::env::var("NPU_CHECK_ONLY").ok().map(|s| s.split(',').map(str::to_string).collect());
    let mut baseline: Option<Vec<String>> = None;
    for b in [Backend::Cpu, Backend::Gpu, Backend::Npu] {
        if only.as_ref().is_some_and(|o| !o.iter().any(|x| x.eq_ignore_ascii_case(&format!("{b:?}")))) {
            continue;
        }
        println!("== {b:?}");
        let (mut s, so) = open(&pack.join("sorter.tflite"), b);
        let (mut t, to) = open(&pack.join("tracer.tflite"), b);
        let (r, ro) = open(&pack.join(format!("reader-{lang}.tflite")), b);
        println!("  opened: sorter {so} | tracer {to} | reader {ro}");
        for run in 1..=2 {
            let t0 = Instant::now();
            let found = sorter::find(s.as_mut(), &img)?;
            let ts = t0.elapsed().as_secs_f32();
            let boxes: Vec<[usize; 4]> = found.iter().map(|f| f.box_).collect();
            let t0 = Instant::now();
            let mask = tracer::ink(t.as_mut(), &img, &boxes)?;
            let tt = t0.elapsed().as_secs_f32();
            let ink: usize = boxes.iter().map(|b| (b[1]..b[3]).map(|y| (b[0]..b[2]).filter(|&x| mask.get(x, y)).count()).sum::<usize>()).sum();
            println!("  run {run}: sorter {ts:.2}s ({} boxes) | tracer {tt:.2}s ({ink} ink pixels)", found.len());
        }
        let mut models = Models { sorter: s, tracer: t, reader: Reader::open(r, &pack.join(format!("{lang}.dict.txt")))? };
        let mut texts = Vec::new();
        for run in 1..=2 {
            let t0 = Instant::now();
            let p = page::read_page(&mut models, &img, script)?;
            println!("  whole page, run {run}: {:.2}s, {} text boxes", t0.elapsed().as_secs_f32(), p.boxes.len());
            texts = p.boxes.iter().map(|x| x.text.clone()).collect();
        }
        match &baseline {
            None => {
                for (i, x) in texts.iter().enumerate() {
                    println!("  {:>2}. {x}", i + 1);
                }
                baseline = Some(texts);
            }
            Some(base) => {
                let same = base.iter().zip(&texts).filter(|(a, b)| a == b).count();
                println!("  readings equal to the processor's: {same} of {} (processor had {})", texts.len(), base.len());
                for (i, (a, x)) in base.iter().zip(&texts).enumerate().filter(|(_, (a, b))| a != b) {
                    println!("  {:>2}. processor: {a}\n      here:      {x}", i + 1);
                }
            }
        }
    }
    Ok(())
}
