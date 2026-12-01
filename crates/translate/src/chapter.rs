//! Translating a downloaded chapter folder.
//!
//! Originals are never changed. Translated pages go to `<chapter>/.tl/` under
//! their original names, each written as `<name>.part` and renamed once
//! complete. The note `<chapter>/.tl.json` is written last; it alone marks the
//! chapter as translated, so a run that stops part way is simply redone.

use crate::font::Font;
use crate::lines::Script;
use crate::page::{self, Models, PageText};
use crate::provider::Ask;
use crate::{img, prompt, render};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Options {
    /// The language to translate into, as people name it ("English").
    pub language: String,
    pub script: Script,
    /// Pages sent in one request.
    pub pages_per_request: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Note {
    pub language: String,
    pub provider: String,
    pub model: String,
    /// The day the chapter was translated, `YYYY-MM-DD`.
    pub date: String,
    /// Boxes of text found.
    pub boxes: usize,
    /// Boxes lettered with a translation.
    pub translated: usize,
}

const NOTE: &str = ".tl.json";

pub fn translated_dir(dir: &Path) -> PathBuf {
    dir.join(".tl")
}

/// True when a finished run left its note and its pages. An empty or
/// unreadable note counts as no note.
pub fn is_translated(dir: &Path) -> bool {
    let Ok(bytes) = std::fs::read(dir.join(NOTE)) else { return false };
    serde_json::from_slice::<Note>(&bytes).is_ok() && translated_dir(dir).is_dir()
}

/// `ch2` before `ch10`, as the reader orders pages.
fn natural_key(s: &str) -> Vec<(bool, u64, String)> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            let mut n = 0u64;
            while let Some(d) = chars.peek().and_then(|d| d.to_digit(10)) {
                n = n.saturating_mul(10).saturating_add(d as u64);
                chars.next();
            }
            out.push((true, n, String::new()));
        } else {
            let mut t = String::new();
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    break;
                }
                t.push(d);
                chars.next();
            }
            out.push((false, 0, t));
        }
    }
    out
}

/// The chapter's pages, in reading order.
pub fn pages(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("cannot open {}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    let n = n.to_ascii_lowercase();
                    [".jpg", ".jpeg", ".png", ".webp"].iter().any(|e| n.ends_with(e))
                })
        })
        .collect();
    out.sort_by_key(|p| natural_key(&p.file_name().unwrap().to_string_lossy()));
    Ok(out)
}

/// Today's date, `YYYY-MM-DD` (UTC).
fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0) as i64;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Write `bytes` to `<out>/<name>.part`, then rename it to `<name>`.
fn write_page(out: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let part = out.join(format!("{name}.part"));
    std::fs::write(&part, bytes).with_context(|| format!("cannot write {}", part.display()))?;
    std::fs::rename(&part, out.join(name)).with_context(|| format!("cannot finish {name}"))?;
    Ok(())
}

/// The page encoded the way the original was, whatever its name says.
fn encode(page: &image::RgbImage, original: &[u8]) -> Result<Vec<u8>> {
    let format = image::guess_format(original).unwrap_or(image::ImageFormat::Png);
    let mut out = std::io::Cursor::new(Vec::new());
    match format {
        image::ImageFormat::Jpeg => {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(page)?;
        }
        image::ImageFormat::WebP => page.write_to(&mut out, image::ImageFormat::WebP)?,
        _ => page.write_to(&mut out, image::ImageFormat::Png)?,
    }
    Ok(out.into_inner())
}

fn remove_parts(out: &Path) {
    if let Ok(rd) = std::fs::read_dir(out) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().ends_with(".part") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Translate every page of the chapter in `dir`. `progress(done, total)` is
/// called after each page is read. Setting `cancel` stops the run before the
/// next page; a stopped or failed run leaves no note and no `.part` files.
pub fn translate(
    dir: &Path,
    models: &mut Models,
    ask: &mut dyn Ask,
    provider_label: (&str, &str),
    opts: &Options,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<Note> {
    let out = translated_dir(dir);
    let _ = std::fs::remove_file(dir.join(NOTE));
    if out.exists() {
        std::fs::remove_dir_all(&out).with_context(|| format!("cannot clear {}", out.display()))?;
    }
    std::fs::create_dir_all(&out).with_context(|| format!("cannot create {}", out.display()))?;
    let result = run(dir, &out, models, ask, opts, progress, cancel);
    match result {
        Ok((boxes, translated)) => {
            let note = Note {
                language: opts.language.clone(),
                provider: provider_label.0.to_string(),
                model: provider_label.1.to_string(),
                date: today(),
                boxes,
                translated,
            };
            write_page(dir, NOTE, &serde_json::to_vec_pretty(&note)?)?;
            Ok(note)
        }
        Err(e) => {
            remove_parts(&out);
            Err(e)
        }
    }
}

/// Read, ask and letter the pages a few at a time, so only one request's worth
/// of pages is held in memory. Returns (boxes found, boxes lettered).
fn run(
    dir: &Path,
    out: &Path,
    models: &mut Models,
    ask: &mut dyn Ask,
    opts: &Options,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<(usize, usize)> {
    let files = pages(dir)?;
    let total = files.len();
    let font = Font::load()?;
    let system = prompt::system(&opts.language);
    let mut notes: Option<String> = None;
    let (mut boxes, mut translated) = (0, 0);
    // Replies asked for, and numbered lines found in them.
    let (mut asked, mut answered) = (0, 0);
    let group = opts.pages_per_request.max(1);
    for (g, chunk) in files.chunks(group).enumerate() {
        let mut read: Vec<(usize, PathBuf, Vec<u8>, image::RgbImage, PageText)> = Vec::new();
        for (k, path) in chunk.iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                bail!("translation was cancelled");
            }
            let n = g * group + k + 1;
            let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
            let im = img::load(path)?;
            let text = page::read_page(models, &im, opts.script)?;
            boxes += text.boxes.len();
            read.push((n, path.clone(), bytes, im, text));
            progress(n, total);
        }
        if cancel.load(Ordering::SeqCst) {
            bail!("translation was cancelled");
        }
        let with_text: Vec<(usize, &PageText)> = read.iter().filter(|r| !r.4.boxes.is_empty()).map(|r| (r.0, &r.4)).collect();
        let replies = if with_text.is_empty() {
            BTreeMap::new()
        } else {
            let mut user = prompt::user_text(&with_text);
            if let Some(n) = &notes {
                user = format!("Notes from earlier pages: {n}\n\n{user}");
            }
            let reply = ask.ask(&system, &user).map_err(|e| anyhow::anyhow!("{e}"))?;
            if let Some(n) = prompt::notes(&reply) {
                notes = Some(n);
            }
            let lines = prompt::parse(&reply);
            asked += 1;
            answered += lines.len();
            lines
        };
        for (n, path, bytes, im, text) in &read {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let lines: BTreeMap<usize, String> = replies.iter().filter(|((p, _), _)| p == n).map(|((_, b), t)| (*b, t.clone())).collect();
            let lines: BTreeMap<usize, String> = lines.into_iter().filter(|(b, t)| text.boxes.iter().any(|x| x.n == *b) && !render::is_sfx(t)).collect();
            if lines.is_empty() {
                // Nothing to letter: the page goes across as it was.
                write_page(out, &name, bytes)?;
                continue;
            }
            translated += lines.len();
            let done = render::render(im, text, &lines, &font);
            write_page(out, &name, &encode(&done, bytes)?)?;
        }
    }
    if asked > 0 && answered == 0 {
        // Marking this done would leave a chapter that looks translated and is not.
        bail!("the service's replies had no translated lines; check the model in the translation settings");
    }
    Ok((boxes, translated))
}
