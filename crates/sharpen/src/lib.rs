//! Page sharpening on the desktop: the phone's two 4x models (XLSR, quick, and Real-ESRGAN
//! General, slower and finer) in ONNX form, run a square at a time on the graphics card
//! through holo-infer. Without a real card pages aren't sharpened.

mod apple_sr;
use std::collections::VecDeque;

/// True when Apple VideoToolbox 4x AI image super-resolution is supported on this device.
pub fn apple_ai_image_supported() -> bool {
    apple_sr::supported()
}

/// Squares of this many pixels go through the model, overlapping by `OVERLAP` so the joins
/// don't show.
const TILE: usize = 512;
/// The big model looks 34 pixels around each point (34 layers of 3x3); the squares overlap
/// by more than that, so the joins come out as if the page were whole.
const OVERLAP: usize = 36;
const SCALE: usize = 4;

static XLSR: &[u8] = include_bytes!("../assets/xlsr.onnx");
static REAL_ESRGAN: &[u8] = include_bytes!("../assets/real_esrgan_general_x4v3.onnx");

/// Which upscaler sharpens pages.
#[derive(Clone, Debug, PartialEq)]
pub enum Model {
    Xlsr,
    RealEsrgan,
    /// NVIDIA's RTX Video Super Resolution, from the libraries in this folder (Linux, Windows).
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Rtx(std::path::PathBuf),
    /// Apple VideoToolbox 4x AI image super-resolution (macOS 26+ / iOS 26+); falls back to Real-ESRGAN.
    AppleAi,
}

/// Holds the model in use, opened on first use.
pub struct Sharpener {
    /// (Real-ESRGAN?, the model)
    model: Option<(bool, holo_infer::Model)>,
    /// Tests run on the software driver.
    allow_software: bool,
    /// Where the last model opened: a card's name, or "" when there's no card to use.
    pub device: Option<String>,
    /// NVIDIA's upscaler, once opened; or why it couldn't be.
    #[cfg(any(target_os = "linux", windows))]
    rtx: Option<Result<holo_rtx_player::page::PageUpscaler, String>>,
    /// Apple VideoToolbox AI upscaler, once opened; or why it couldn't be.
    #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
    apple_sr: Option<Result<apple_sr::AppleSr, String>>,
}

impl Sharpener {
    pub fn new() -> Sharpener {
        #[cfg(test)]
        tests::no_real_card();
        Sharpener {
            model: None,
            allow_software: cfg!(test),
            device: None,
            #[cfg(any(target_os = "linux", windows))]
            rtx: None,
            #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
            apple_sr: None,
        }
    }

    fn open(&mut self, realesrgan: bool) -> anyhow::Result<&mut holo_infer::Model> {
        if self.model.as_ref().map(|m| m.0) != Some(realesrgan) {
            self.model = None;
            let bytes = if realesrgan { REAL_ESRGAN } else { XLSR };
            let gpu = holo_infer::Gpu::shared().map_err(|e| {
                self.device = Some(String::new());
                anyhow::anyhow!("sharpening needs a graphics card: {e}")
            })?;
            if gpu.software && !self.allow_software {
                self.device = Some(String::new());
                anyhow::bail!("sharpening needs a graphics card, and {} is a software stand-in", gpu.name);
            }
            let m = holo_infer::Model::load(gpu, bytes).map_err(|e| anyhow::anyhow!("the sharpener can't run on {}: {e}", gpu.name))?;
            self.device = Some(gpu.name.clone());
            self.model = Some((realesrgan, m));
        }
        Ok(&mut self.model.as_mut().expect("opened above").1)
    }

    /// Enlarges a page four times, as the phone does: pages over 1536 pixels are made that
    /// size first, and pages 2600 pixels or more are left alone.
    /// NVIDIA RTX enlarges to a 4096-pixel long side instead, and falls back to Real-ESRGAN
    /// when it can't run.
    pub fn upscale(&mut self, w: u32, h: u32, rgba: &[u8], model: &Model) -> Option<(u32, u32, Vec<u8>)> {
        if w == 0 || h == 0 || w.max(h) >= 2600 || rgba.len() < (w * h * 4) as usize {
            return None;
        }
        let realesrgan = match model {
            Model::Xlsr => false,
            Model::RealEsrgan => true,
            Model::Rtx(libs) => {
                if let Some(page) = self.upscale_rtx(w, h, rgba, libs) {
                    return Some(page);
                }
                true
            }
            Model::AppleAi => {
                if let Some(page) = self.upscale_apple(w, h, rgba) {
                    return Some(page);
                }
                true
            }
        };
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
            let mut run = |t: &[u8], tw: usize, th: usize| Ok(model.run_rgba(t, tw, th).map_err(anyhow::Error::msg)?.0);
            match upscale_tiled(&mut run, w as usize, h as usize, src, TILE, OVERLAP) {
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

    #[cfg(any(target_os = "linux", windows))]
    fn upscale_rtx(&mut self, w: u32, h: u32, rgba: &[u8], libs: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
        use holo_rtx_player::page::{PageUpscaler, page_size};
        let up = self.rtx.get_or_insert_with(|| PageUpscaler::open(libs)).as_mut().ok()?;
        let (ow, oh) = page_size(w, h);
        let t = std::time::Instant::now();
        match up.upscale(w, h, rgba, ow, oh) {
            Ok(big) => {
                log::debug!("NVIDIA RTX enlarged a {w}x{h} page in {} ms", t.elapsed().as_millis());
                self.device = Some("NVIDIA RTX".into());
                Some((ow, oh, big))
            }
            Err(e) => {
                log::warn!("NVIDIA RTX couldn't enlarge a {w}x{h} page: {e}");
                up.release();
                None
            }
        }
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn upscale_rtx(&mut self, _: u32, _: u32, _: &[u8], _: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
        None
    }

    #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
    fn upscale_apple(&mut self, w: u32, h: u32, rgba: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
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
        let sess = match self.apple_sr.get_or_insert_with(|| apple_sr::AppleSr::open(TILE)) {
            Ok(s) => s,
            Err(e) => {
                log::warn!("Apple AI super-resolution unavailable: {e}");
                return None;
            }
        };
        let t = std::time::Instant::now();
        let mut run = |tile: &[u8], tw: usize, th: usize| sess.run_tile(tile, tw, th).map_err(anyhow::Error::msg);
        match upscale_tiled(&mut run, w as usize, h as usize, src, TILE, OVERLAP) {
            Ok(big) => {
                log::debug!("Apple AI sharpened a {w}x{h} page in {} ms", t.elapsed().as_millis());
                self.device = Some("Apple AI Super Resolution".into());
                Some((w * SCALE as u32, h * SCALE as u32, big))
            }
            Err(e) => {
                log::warn!("Apple AI couldn't enlarge a {w}x{h} page: {e:#}");
                self.apple_sr = None;
                None
            }
        }
    }

    #[cfg(not(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim")))))]
    fn upscale_apple(&mut self, _: u32, _: u32, _: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        None
    }

    /// Closes the model to give its memory back.
    pub fn idle(&mut self) {
        self.model = None;
        #[cfg(any(target_os = "linux", windows))]
        if let Some(Ok(up)) = &mut self.rtx {
            up.release();
        }
        #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
        {
            self.apple_sr = None;
        }
    }
}

pub enum Job {
    Page { key: String, index: i32, w: u32, h: u32, rgba: Vec<u8>, model: Model },
    Chapter { chapter_id: i64, dir: String, model: Model },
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
    shared: std::sync::Arc<Shared>,
}

struct Shared {
    queue: std::sync::Mutex<VecDeque<Job>>,
    wake: std::sync::Condvar,
    stop: std::sync::atomic::AtomicBool,
    /// Set once the thread has let go of its models and the card.
    ended: std::sync::Mutex<bool>,
    ended_wake: std::sync::Condvar,
}

impl Worker {
    /// `done` hears each finished job.
    pub fn start(done: impl Fn(Done) + Send + 'static) -> Worker {
        use std::sync::atomic::Ordering;
        let shared = std::sync::Arc::new(Shared {
            queue: std::sync::Mutex::new(VecDeque::new()),
            wake: std::sync::Condvar::new(),
            stop: std::sync::atomic::AtomicBool::new(false),
            ended: std::sync::Mutex::new(false),
            ended_wake: std::sync::Condvar::new(),
        });
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("holo-sharpen".into())
            .spawn(move || {
                let mut s = Sharpener::new();
                let mut told: Option<String> = None;
                let stopped = || sh.stop.load(Ordering::SeqCst);
                loop {
                    let job = {
                        let mut g = sh.queue.lock().unwrap();
                        loop {
                            if stopped() {
                                break None;
                            }
                            if let Some(j) = g.pop_front() {
                                break Some(j);
                            }
                            let (ng, timeout) = sh.wake.wait_timeout(g, IDLE).unwrap();
                            g = ng;
                            if timeout.timed_out() && g.is_empty() {
                                s.idle();
                            }
                        }
                    };
                    let Some(job) = job else { break };
                    let report = |s: &Sharpener, told: &mut Option<String>| {
                        if s.device.is_some() && s.device != *told {
                            *told = s.device.clone();
                            done(Done::Device(told.clone().unwrap_or_default()));
                        }
                    };
                    match job {
                        Job::Page { key, index, w, h, rgba, model } => {
                            if let Some((w, h, rgba)) = s.upscale(w, h, &rgba, &model) {
                                done(Done::Page { key, index, w, h, rgba });
                            }
                        }
                        Job::Chapter { chapter_id, dir, model } => {
                            // A stop ends the chapter at the next page; it's finished another time.
                            let r = manga_core::sharpen::sharpen_folder(std::path::Path::new(&dir), &mut |w, h, rgba: &[u8]| {
                                if stopped() { None } else { s.upscale(w, h, rgba, &model) }
                            });
                            if !stopped() {
                                done(Done::Chapter { chapter_id, result: r });
                            }
                        }
                    }
                    report(&s, &mut told);
                }
                drop(s);
                *sh.ended.lock().unwrap() = true;
                sh.ended_wake.notify_all();
            })
            .expect("start the sharpening thread");
        Worker { shared }
    }

    pub fn add(&self, job: Job, priority: bool) {
        push(&mut self.shared.queue.lock().unwrap(), job, priority);
        self.shared.wake.notify_one();
    }

    /// Stops sharpening once the page in hand is done and waits, at most `wait`, for the
    /// thread to let go of the card. True when it has. Called before the app closes:
    /// pulling the card away mid-page crashed the app on NVIDIA.
    pub fn stop(&self, wait: std::time::Duration) -> bool {
        {
            // Under the queue's lock, so the thread can't miss the wake-up.
            let _g = self.shared.queue.lock().unwrap();
            self.shared.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            self.shared.wake.notify_all();
        }
        let g = self.shared.ended.lock().unwrap();
        let (g, _) = self.shared.ended_wake.wait_timeout_while(g, wait, |ended| !*ended).unwrap();
        *g
    }
}

pub enum Done {
    Page { key: String, index: i32, w: u32, h: u32, rgba: Vec<u8> },
    Chapter { chapter_id: i64, result: Result<usize, String> },
    /// Where sharpening runs: a graphics card's name, or "" when there's none to use.
    Device(String),
}

/// Where each square starts along a side `n` pixels long.
fn starts(n: usize, tile: usize, overlap: usize) -> Vec<usize> {
    if n <= tile {
        return vec![0];
    }
    let stride = tile - 2 * overlap;
    let mut out = Vec::new();
    let mut x = 0;
    while x + tile < n {
        out.push(x);
        x += stride;
    }
    out.push(n - tile);
    out
}

/// Enlarges `rgba` (`w` by `h`) four times, `tile` pixels at a time through `run` (a
/// square's RGBA and size in, four times bigger RGBA out).
pub fn upscale_tiled(
    run: &mut dyn FnMut(&[u8], usize, usize) -> anyhow::Result<Vec<u8>>,
    w: usize,
    h: usize,
    rgba: &[u8],
    tile: usize,
    overlap: usize,
) -> anyhow::Result<Vec<u8>> {
    let (ow, oh) = (w * SCALE, h * SCALE);
    let mut out = vec![255u8; ow * oh * 4];
    let (tw, th) = (tile.min(w), tile.min(h));
    let mut square = vec![0u8; tw * th * 4];
    for &ty in &starts(h, tile, overlap) {
        for &tx in &starts(w, tile, overlap) {
            for y in 0..th {
                let si = ((ty + y) * w + tx) * 4;
                square[y * tw * 4..(y + 1) * tw * 4].copy_from_slice(&rgba[si..si + tw * 4]);
            }
            let big = run(&square, tw, th)?;
            let (bw, bh) = (tw * SCALE, th * SCALE);
            anyhow::ensure!(big.len() == bw * bh * 4, "the model gave a wrong size");
            // Keep each square's middle; the first square in a row or column keeps its edge.
            let x0 = if tx > 0 { tx + overlap } else { 0 };
            let y0 = if ty > 0 { ty + overlap } else { 0 };
            for oy in y0 * SCALE..(ty + th) * SCALE {
                let by = oy - ty * SCALE;
                let (from, to) = ((x0 - tx) * SCALE, tw * SCALE);
                let src = &big[(by * bw + from) * 4..(by * bw + to) * 4];
                let di = (oy * ow + x0 * SCALE) * 4;
                out[di..di + src.len()].copy_from_slice(src);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Tests use the software Vulkan driver, never a real card that may be busy.
    pub(crate) fn no_real_card() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let lvp = "/usr/share/vulkan/icd.d/lvp_icd.json";
            if cfg!(target_os = "linux") && std::path::Path::new(lvp).exists() {
                unsafe { std::env::set_var("VK_ICD_FILENAMES", lvp) };
            }
        });
    }

    /// Closing the app stops the sharpener and waits for it to let go of the card, so
    /// the card is never pulled away in the middle of a page.
    #[test]
    fn the_sharpener_stops_and_lets_go_when_asked() {
        let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let g = got.clone();
        let w = Worker::start(move |d| {
            if let Done::Page { index, .. } = d {
                g.lock().unwrap().push(index);
            }
        });
        let page = |index| Job::Page { key: "k".into(), index, w: 8, h: 8, rgba: vec![128; 8 * 8 * 4], model: Model::Xlsr };
        w.add(page(1), false);
        let t = std::time::Instant::now();
        assert!(w.stop(std::time::Duration::from_secs(60)), "the sharpener finished");
        assert!(t.elapsed() < std::time::Duration::from_secs(60));
        let before = got.lock().unwrap().len();
        w.add(page(2), false);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(got.lock().unwrap().len(), before, "nothing is sharpened after the stop");
        assert!(w.stop(std::time::Duration::from_millis(10)), "stopping twice is fine");
    }

    /// On the card the squares overlap by more than the big model looks around each
    /// point, so a page cut into squares comes out as if done whole.
    #[test]
    fn squares_on_the_card_join_without_seams() {
        no_real_card();
        let Ok(gpu) = holo_infer::Gpu::new() else { return };
        let mut m = holo_infer::Model::load(&gpu, REAL_ESRGAN).unwrap();
        let mut run = |t: &[u8], tw: usize, th: usize| Ok(m.run_rgba(t, tw, th).map_err(anyhow::Error::msg)?.0);
        let (w, h) = (300usize, 90usize);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 253) as u8, (i * 3 % 255) as u8, 255]).collect();
        let whole = upscale_tiled(&mut run, w, h, &rgba, 1024, OVERLAP).unwrap();
        let cut = upscale_tiled(&mut run, w, h, &rgba, 128, OVERLAP).unwrap();
        let off = whole.iter().zip(&cut).filter(|(a, b)| a.abs_diff(**b) > 1).count();
        assert_eq!(off, 0, "{off} numbers differ at the joins");
    }

    /// The sharpener runs on the card and gives a page four times the size.
    #[test]
    fn a_page_is_sharpened_on_the_card() {
        let (w, h) = (240u32, 160u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 253) as u8, (i * 3 % 255) as u8, 255]).collect();
        for model in [Model::Xlsr, Model::RealEsrgan] {
            let mut s = Sharpener::new();
            let Some((bw, bh, big)) = s.upscale(w, h, &rgba, &model) else {
                eprintln!("no graphics driver here: skipped");
                return;
            };
            assert!(s.device.as_deref().is_some_and(|d| !d.is_empty()), "ran on a card");
            assert_eq!((bw, bh, big.len()), (w * 4, h * 4, (w * 4 * h * 4 * 4) as usize));
        }
    }

    /// When NVIDIA's upscaler can't run (no NVIDIA card, files missing), pages are still
    /// sharpened, by Real-ESRGAN.
    #[test]
    fn pages_fall_back_to_real_esrgan_when_rtx_cant_run() {
        let (w, h) = (240u32, 160u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 253) as u8, (i * 3 % 255) as u8, 255]).collect();
        let mut s = Sharpener::new();
        let Some(want) = s.upscale(w, h, &rgba, &Model::RealEsrgan) else {
            eprintln!("no graphics driver here: skipped");
            return;
        };
        let got = s.upscale(w, h, &rgba, &Model::Rtx("/no/such/folder".into())).expect("sharpened anyway");
        assert_eq!(got, want);
    }

    /// Away from macOS 26+ / iOS 26+ (or when Apple AI isn't supported), AppleAi falls back
    /// cleanly to Real-ESRGAN.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn pages_fall_back_to_real_esrgan_when_apple_ai_cant_run() {
        let (w, h) = (240u32, 160u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 253) as u8, (i * 3 % 255) as u8, 255]).collect();
        let mut s = Sharpener::new();
        let Some(want) = s.upscale(w, h, &rgba, &Model::RealEsrgan) else {
            eprintln!("no graphics driver here: skipped");
            return;
        };
        let got = s.upscale(w, h, &rgba, &Model::AppleAi).expect("sharpened anyway");
        assert_eq!(got, want);
    }

    /// On macOS 26+ / iOS 26+ hardware with Apple AI SR support, Model::AppleAi enlarges 4x.
    #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
    #[test]
    fn apple_ai_enlarges_a_page_when_supported() {
        if !apple_ai_image_supported() {
            return;
        }
        let (w, h) = (240u32, 160u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 253) as u8, (i * 3 % 255) as u8, 255]).collect();
        let mut s = Sharpener::new();
        let (bw, bh, big) = s.upscale(w, h, &rgba, &Model::AppleAi).expect("Apple AI upscaled");
        assert_eq!((bw, bh, big.len()), (w * 4, h * 4, (w * 4 * h * 4 * 4) as usize));
        assert_eq!(s.device.as_deref(), Some("Apple AI Super Resolution"));
        let distinct: std::collections::HashSet<u8> = big.iter().step_by(4).copied().collect();
        assert!(distinct.len() > 10, "expected non-uniform upscaled image");
    }

    /// Repeats each pixel four times across and down, as a perfect join would leave it.
    fn nearest(t: &[u8], w: usize, h: usize) -> anyhow::Result<Vec<u8>> {
        let mut y = vec![0u8; w * 4 * h * 4 * 4];
        for oy in 0..h * 4 {
            for ox in 0..w * 4 {
                let (o, i) = ((oy * w * 4 + ox) * 4, ((oy / 4) * w + ox / 4) * 4);
                y[o..o + 4].copy_from_slice(&t[i..i + 4]);
            }
        }
        Ok(y)
    }

    #[test]
    fn a_page_is_enlarged_square_by_square_without_seams() {
        let (w, h) = (300, 170);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 253) as u8, (i * 3 % 255) as u8, 255]).collect();
        let out = upscale_tiled(&mut |t: &[u8], tw, th| nearest(t, tw, th), w, h, &rgba, 128, 8).unwrap();
        assert_eq!(out.len(), w * 4 * h * 4 * 4);
        for (y, x) in [(0, 0), (130, 511), (679, 1199), (300, 640), (512, 4)] {
            let o = (y * w * 4 + x) * 4;
            let i = ((y / 4) * w + x / 4) * 4;
            assert_eq!(&out[o..o + 4], &rgba[i..i + 4], "at {x},{y}");
        }
    }

    #[test]
    fn small_pages_go_through_in_one_square() {
        assert_eq!(starts(100, 128, 8), vec![0]);
        assert_eq!(starts(300, 128, 8), vec![0, 112, 172]);
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;

    fn page(key: &str) -> Job {
        Job::Page { key: key.into(), index: 0, w: 1, h: 1, rgba: vec![0; 4], model: Model::Xlsr }
    }

    fn keys(q: &VecDeque<Job>) -> Vec<String> {
        q.iter().map(|j| match j { Job::Page { key, .. } => key.clone(), Job::Chapter { chapter_id, .. } => format!("c{chapter_id}") }).collect()
    }

    #[test]
    fn pages_near_the_reader_go_first_once_each_and_old_ones_are_dropped_past_24() {
        let mut q = VecDeque::new();
        push(&mut q, Job::Chapter { chapter_id: 1, dir: "/d".into(), model: Model::Xlsr }, false);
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
        for (realesrgan, model) in [(false, Model::Xlsr), (true, Model::RealEsrgan)] {
            let mut s = Sharpener::new();
            let t = std::time::Instant::now();
            let (w, h, big) = s.upscale(600, 860, img.as_raw(), &model).expect("enlarged");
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
        let mut s = Sharpener::new();
        for (w, h) in [(1440u32, 2048u32), (600, 860), (200, 150), (1080, 1536), (836, 1200)] {
            let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 253) as u8, (i * 3 % 255) as u8, 255]).collect();
            let got = s.upscale(w, h, &rgba, &Model::Xlsr);
            assert!(got.is_some(), "{w}x{h}");
        }
    }
}
