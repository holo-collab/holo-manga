//! Page sharpening on the desktop: the phone's two 4x models (XLSR, quick, and Real-ESRGAN
//! General, slower and finer) in ONNX form, run on the processor a square at a time.

use holo_translate::model::{Model, Tensor};
use std::collections::VecDeque;
#[cfg(test)]
use holo_translate::model::Data;

/// Squares of this many pixels go through the model, overlapping by `OVERLAP` so the joins
/// don't show.
pub const TILE: usize = 256;
const OVERLAP: usize = 8;
const SCALE: usize = 4;

static XLSR: &[u8] = include_bytes!("../assets/xlsr.onnx");
static REAL_ESRGAN: &[u8] = include_bytes!("../assets/real_esrgan_general_x4v3.onnx");

/// Holds the model in use, opened on first use from a copy in `dir`.
pub struct Sharpener {
    dir: std::path::PathBuf,
    model: Option<(bool, Box<dyn Model>)>,
}

impl Sharpener {
    pub fn new(dir: std::path::PathBuf) -> Sharpener {
        Sharpener { dir, model: None }
    }

    fn open(&mut self, realesrgan: bool) -> anyhow::Result<&mut Box<dyn Model>> {
        if self.model.as_ref().map(|m| m.0) != Some(realesrgan) {
            self.model = None;
            let (name, bytes) = if realesrgan { ("real_esrgan_general_x4v3.onnx", REAL_ESRGAN) } else { ("xlsr.onnx", XLSR) };
            let path = self.dir.join(name);
            if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(bytes.len() as u64) {
                std::fs::create_dir_all(&self.dir)?;
                std::fs::write(&path, bytes)?;
            }
            self.model = Some((realesrgan, holo_translate::model::onnx::open_plain(&path)?));
        }
        Ok(&mut self.model.as_mut().expect("opened above").1)
    }

    /// Enlarges a page four times, as the phone does: pages over 1536 pixels are made that
    /// size first, and pages 2600 pixels or more are left alone.
    pub fn upscale(&mut self, w: u32, h: u32, rgba: &[u8], realesrgan: bool) -> Option<(u32, u32, Vec<u8>)> {
        if w == 0 || h == 0 || w.max(h) >= 2600 || rgba.len() < (w * h * 4) as usize {
            return None;
        }
        let small;
        let (w, h, src) = if w.max(h) > 1536 {
            let s = 1536.0 / w.max(h) as f32;
            let (nw, nh) = (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1));
            let img = image::RgbaImage::from_raw(w, h, rgba[..(w * h * 4) as usize].to_vec())?;
            small = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
            (nw, nh, small.as_raw().as_slice())
        } else {
            (w, h, rgba)
        };
        let t = std::time::Instant::now();
        // A failed page gets a second try with the model opened afresh.
        for attempt in 0..2 {
            let model = match self.open(realesrgan) {
                Ok(m) => m,
                Err(e) => {
                    log::warn!("the sharpener wouldn't open: {e:#}");
                    return None;
                }
            };
            match upscale_tiled(model.as_mut(), w as usize, h as usize, src, TILE) {
                Ok(big) => {
                    log::debug!("sharpened a {w}x{h} page in {} ms", t.elapsed().as_millis());
                    return Some((w * SCALE as u32, h * SCALE as u32, big));
                }
                Err(e) => {
                    log::warn!("sharpening a {w}x{h} page failed (try {}): {e:#}", attempt + 1);
                    self.model = None;
                }
            }
        }
        None
    }

    /// Closes the model to give its memory back.
    pub fn idle(&mut self) {
        self.model = None;
    }
}

pub enum Job {
    Page { key: String, index: i32, w: u32, h: u32, rgba: Vec<u8>, realesrgan: bool },
    Chapter { chapter_id: i64, dir: String, realesrgan: bool },
}

/// Adds a job: a page already waiting isn't added twice, `priority` puts it first, and
/// past 24 waiting pages the newest is dropped (the reader asks again when it needs it).
fn push(q: &mut VecDeque<Job>, job: Job, priority: bool) {
    if let Job::Page { key, .. } = &job {
        if q.iter().any(|j| matches!(j, Job::Page { key: k, .. } if k == key)) {
            return;
        }
        while q.iter().filter(|j| matches!(j, Job::Page { .. })).count() >= 24 {
            let Some(i) = q.iter().rposition(|j| matches!(j, Job::Page { .. })) else { break };
            q.remove(i);
        }
    }
    if priority { q.push_front(job) } else { q.push_back(job) }
}

/// Models are closed after this long with nothing to sharpen.
const IDLE: std::time::Duration = std::time::Duration::from_secs(60);

/// Sharpens on its own thread, one job at a time.
pub struct Worker {
    queue: std::sync::Arc<(std::sync::Mutex<VecDeque<Job>>, std::sync::Condvar)>,
}

impl Worker {
    /// `dir` keeps the model files; `done` hears each finished job.
    pub fn start(dir: std::path::PathBuf, done: impl Fn(Done) + Send + 'static) -> Worker {
        let queue = std::sync::Arc::new((std::sync::Mutex::new(VecDeque::new()), std::sync::Condvar::new()));
        let q = queue.clone();
        std::thread::Builder::new()
            .name("holo-sharpen".into())
            .spawn(move || {
                let mut s = Sharpener::new(dir);
                loop {
                    let job = {
                        let (lock, cvar) = &*q;
                        let mut g = lock.lock().unwrap();
                        while g.is_empty() {
                            let (ng, timeout) = cvar.wait_timeout(g, IDLE).unwrap();
                            g = ng;
                            if timeout.timed_out() && g.is_empty() {
                                s.idle();
                            }
                        }
                        g.pop_front().expect("not empty")
                    };
                    match job {
                        Job::Page { key, index, w, h, rgba, realesrgan } => {
                            if let Some((w, h, rgba)) = s.upscale(w, h, &rgba, realesrgan) {
                                done(Done::Page { key, index, w, h, rgba });
                            }
                        }
                        Job::Chapter { chapter_id, dir, realesrgan } => {
                            let r = manga_core::sharpen::sharpen_folder(std::path::Path::new(&dir), &mut |w, h, rgba: &[u8]| s.upscale(w, h, rgba, realesrgan));
                            done(Done::Chapter { chapter_id, result: r });
                        }
                    }
                }
            })
            .expect("start the sharpening thread");
        Worker { queue }
    }

    pub fn add(&self, job: Job, priority: bool) {
        let (lock, cvar) = &*self.queue;
        push(&mut lock.lock().unwrap(), job, priority);
        cvar.notify_one();
    }
}

pub enum Done {
    Page { key: String, index: i32, w: u32, h: u32, rgba: Vec<u8> },
    Chapter { chapter_id: i64, result: Result<usize, String> },
}

/// Where each square starts along a side `n` pixels long.
fn starts(n: usize, tile: usize) -> Vec<usize> {
    if n <= tile {
        return vec![0];
    }
    let stride = tile - 2 * OVERLAP;
    let mut out = Vec::new();
    let mut x = 0;
    while x + tile < n {
        out.push(x);
        x += stride;
    }
    out.push(n - tile);
    out
}

/// Enlarges `rgba` (`w` by `h`) four times through `model`, `tile` pixels at a time.
pub fn upscale_tiled(model: &mut dyn Model, w: usize, h: usize, rgba: &[u8], tile: usize) -> anyhow::Result<Vec<u8>> {
    let (ow, oh) = (w * SCALE, h * SCALE);
    let mut out = vec![255u8; ow * oh * 4];
    let (tw, th) = (tile.min(w), tile.min(h));
    let mut input = vec![0f32; 3 * tw * th];
    for &ty in &starts(h, tile) {
        for &tx in &starts(w, tile) {
            for y in 0..th {
                for x in 0..tw {
                    let si = ((ty + y) * w + tx + x) * 4;
                    for c in 0..3 {
                        input[(c * th + y) * tw + x] = rgba[si + c] as f32 / 255.0;
                    }
                }
            }
            let res = model.run(&[("x", Tensor::f32s(vec![1, 3, th, tw], input.clone()))])?;
            let y_out = res.first().ok_or_else(|| anyhow::anyhow!("the model gave nothing"))?.f32s()?;
            let (bw, bh) = (tw * SCALE, th * SCALE);
            anyhow::ensure!(y_out.len() == 3 * bw * bh, "the model gave a wrong size");
            // Keep each square's middle; the first square in a row or column keeps its edge.
            let x0 = if tx > 0 { tx + OVERLAP } else { 0 };
            let y0 = if ty > 0 { ty + OVERLAP } else { 0 };
            for oy in y0 * SCALE..(ty + th) * SCALE {
                let by = oy - ty * SCALE;
                for ox in x0 * SCALE..(tx + tw) * SCALE {
                    let bx = ox - tx * SCALE;
                    let di = (oy * ow + ox) * 4;
                    for c in 0..3 {
                        out[di + c] = (y_out[(c * bh + by) * bw + bx] * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use holo_translate::model::Output;

    /// Repeats each pixel four times across and down, as a perfect join would leave it.
    struct Nearest;

    impl Model for Nearest {
        fn run(&mut self, inputs: &[(&str, Tensor)]) -> anyhow::Result<Vec<Output>> {
            let t = &inputs[0].1;
            let (h, w) = (t.shape[2], t.shape[3]);
            let Data::F32(x) = &t.data else { anyhow::bail!("decimals expected") };
            let mut y = vec![0f32; 3 * h * w * 16];
            for c in 0..3 {
                for oy in 0..h * 4 {
                    for ox in 0..w * 4 {
                        y[(c * h * 4 + oy) * w * 4 + ox] = x[(c * h + oy / 4) * w + ox / 4];
                    }
                }
            }
            Ok(vec![Output { shape: vec![1, 3, h * 4, w * 4], data: Data::F32(y) }])
        }
    }

    #[test]
    fn a_page_is_enlarged_square_by_square_without_seams() {
        let (w, h) = (300, 170);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 253) as u8, (i * 3 % 255) as u8, 255]).collect();
        let out = upscale_tiled(&mut Nearest, w, h, &rgba, 128).unwrap();
        assert_eq!(out.len(), w * 4 * h * 4 * 4);
        for (y, x) in [(0, 0), (130, 511), (679, 1199), (300, 640), (512, 4)] {
            let o = (y * w * 4 + x) * 4;
            let i = ((y / 4) * w + x / 4) * 4;
            assert_eq!(&out[o..o + 4], &rgba[i..i + 4], "at {x},{y}");
        }
    }

    #[test]
    fn small_pages_go_through_in_one_square() {
        assert_eq!(starts(100, 128), vec![0]);
        assert_eq!(starts(300, 128), vec![0, 112, 172]);
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;

    fn page(key: &str) -> Job {
        Job::Page { key: key.into(), index: 0, w: 1, h: 1, rgba: vec![0; 4], realesrgan: false }
    }

    fn keys(q: &VecDeque<Job>) -> Vec<String> {
        q.iter().map(|j| match j { Job::Page { key, .. } => key.clone(), Job::Chapter { chapter_id, .. } => format!("c{chapter_id}") }).collect()
    }

    #[test]
    fn pages_near_the_reader_go_first_once_each_and_old_ones_are_dropped_past_24() {
        let mut q = VecDeque::new();
        push(&mut q, Job::Chapter { chapter_id: 1, dir: "/d".into(), realesrgan: false }, false);
        push(&mut q, page("a"), false);
        push(&mut q, page("b"), true);
        push(&mut q, page("a"), true);
        assert_eq!(keys(&q), ["b", "c1", "a"], "a was already waiting");
        for i in 0..30 {
            push(&mut q, page(&format!("p{i}")), false);
        }
        assert_eq!(q.iter().filter(|j| matches!(j, Job::Page { .. })).count(), 24);
        assert!(keys(&q).contains(&"c1".to_string()), "a chapter is never dropped");
    }
}

#[cfg(test)]
mod real_tests {
    use super::*;

    /// Both built-in models enlarge a real page into something close to the page itself.
    #[test]
    fn the_built_in_models_enlarge_a_page() {
        let page = holo_translate::assets().join("data/ja/001ebedc/p01.jpg");
        let Ok(img) = image::open(&page) else {
            eprintln!("no test page at {}: skipped", page.display());
            return;
        };
        let img = image::imageops::resize(&img.to_rgba8(), 600, 860, image::imageops::FilterType::Triangle);
        for realesrgan in [false, true] {
            let mut s = Sharpener::new(std::env::temp_dir().join(format!("holo-sharpen-{}", std::process::id())));
            let t = std::time::Instant::now();
            let (w, h, big) = s.upscale(600, 860, img.as_raw(), realesrgan).expect("enlarged");
            eprintln!("realesrgan={realesrgan}: {:.1} s", t.elapsed().as_secs_f32());
            assert_eq!((w, h), (2400, 3440));
            let small = image::imageops::resize(&image::RgbaImage::from_raw(w, h, big).unwrap(), 600, 860, image::imageops::FilterType::Triangle);
            let diff: f64 = small.as_raw().iter().zip(img.as_raw()).map(|(a, b)| (*a as f64 - *b as f64).abs()).sum::<f64>() / small.as_raw().len() as f64;
            assert!(diff < 12.0, "realesrgan={realesrgan}: differs by {diff:.1} on average");
        }
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    /// Reading hands the sharpener pages of every size one after another.
    #[test]
    fn pages_of_different_sizes_one_after_another() {
        let mut s = Sharpener::new(std::env::temp_dir().join(format!("holo-sharpen-sizes-{}", std::process::id())));
        for (w, h) in [(1440u32, 2048u32), (600, 860), (200, 150), (1080, 1536), (836, 1200)] {
            let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 253) as u8, (i * 3 % 255) as u8, 255]).collect();
            let got = s.upscale(w, h, &rgba, false);
            assert!(got.is_some(), "{w}x{h}");
        }
    }
}
