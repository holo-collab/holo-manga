//! Check the pack on a phone: run the sorter, then the tracer on the graphics
//! chip and on the processor, and compare the two masks.
//!
//!     phone_check <pack dir> <page image>
//!
//! Push it with the pack and LiteRT's two libraries to a scratch folder, point
//! `MANGATL_TFLITE_LIB` and `MANGATL_TFLITE_GPU_LIB` at them, and run it there.

use anyhow::{Context, Result};
use holo_translate::model::tflite::{self, Backend};
use holo_translate::{sorter, tracer};
use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (pack, page) = (PathBuf::from(args.get(1).context("pack dir")?), PathBuf::from(args.get(2).context("page image")?));
    let img = image::open(&page)?.to_rgb8();

    let mut s = tflite::open_at(&pack.join("sorter.tflite"), Backend::Cpu)?;
    let t0 = Instant::now();
    let found = sorter::find(s.as_mut(), &img)?;
    println!("sorter: {} boxes in {:.2}s", found.len(), t0.elapsed().as_secs_f32());
    for f in &found {
        println!("  {:?} {:?} {:.2}", f.kind, f.box_, f.conf);
    }
    let boxes: Vec<[usize; 4]> = found.iter().map(|f| f.box_).collect();

    let run = |backend: Backend| -> Result<holo_translate::mask::Mask> {
        let t = Instant::now();
        let mut m = tflite::open_at(&pack.join("tracer.tflite"), backend)?;
        let opened = t.elapsed().as_secs_f32();
        let t = Instant::now();
        let mask = tracer::ink(m.as_mut(), &img, &boxes)?;
        println!("tracer {backend:?}: opened in {opened:.2}s, {} boxes in {:.2}s", boxes.len(), t.elapsed().as_secs_f32());
        Ok(mask)
    };
    let cpu = run(Backend::Cpu)?;
    let gpu = match run(Backend::Gpu) {
        Ok(m) => m,
        Err(e) => {
            println!("tracer Gpu: not available: {e:#}");
            return Ok(());
        }
    };
    // Agreement over the pixels inside the boxes, where the masks matter.
    let (mut same, mut all, mut ink_cpu, mut ink_gpu) = (0usize, 0usize, 0usize, 0usize);
    for b in &boxes {
        for y in b[1]..b[3] {
            for x in b[0]..b[2] {
                let (a, g) = (cpu.get(x, y), gpu.get(x, y));
                all += 1;
                same += (a == g) as usize;
                ink_cpu += a as usize;
                ink_gpu += g as usize;
            }
        }
    }
    println!(
        "masks agree on {:.2}% of {} box pixels (ink: processor {}, graphics chip {})",
        100.0 * same as f64 / all.max(1) as f64,
        all,
        ink_cpu,
        ink_gpu
    );
    Ok(())
}
