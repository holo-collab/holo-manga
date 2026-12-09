//! Translating a downloaded chapter folder.
//!
//! Originals are never changed. Translated pages go to `<chapter>/.tl/` under
//! their original names, each written as `<name>.part` and renamed once
//! complete. The note `<chapter>/.tl.json` is written last; it alone marks the
//! chapter as translated, so a run that stops part way is simply redone.

use crate::font::Font;
use crate::lines::Script;
use crate::page::{self, Models, PageText};
use crate::provider::{Ask, AskError};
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
    /// Send a picture of each text box with the words, so the service can
    /// read the text itself.
    pub pictures: bool,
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

/// What a run tells the app: pages read so far, and log lines a person can
/// read to see what happened (what was sent, what came back, what failed).
/// A plain `FnMut(done, total)` closure takes the progress and drops the log.
pub trait Report {
    fn progress(&mut self, done: usize, total: usize);
    fn log(&mut self, line: String);
}

impl<F: FnMut(usize, usize)> Report for F {
    fn progress(&mut self, done: usize, total: usize) {
        self(done, total)
    }
    fn log(&mut self, _line: String) {}
}

/// The first `n` characters of a reply, on one line, for the log.
fn excerpt(s: &str, n: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= n {
        one
    } else {
        format!("{}…", one.chars().take(n).collect::<String>())
    }
}

/// Whether a reply with no numbered lines reads like the model saying no.
/// How much of the chapter so far goes with each request. Past this the
/// oldest exchanges are left off, which costs the service's cache one miss.
const HISTORY_CHARS: usize = 40_000;

/// Drop the oldest exchanges until the rest fit in `budget` characters.
fn keep_within(earlier: &mut Vec<crate::provider::Turn>, budget: usize) {
    let size = |e: &[crate::provider::Turn]| e.iter().map(|t| t.user.chars().count() + t.assistant.chars().count()).sum::<usize>();
    while earlier.len() > 1 && size(earlier) > budget {
        earlier.remove(0);
    }
}

fn sounds_like_refusal(reply: &str) -> bool {
    let r = reply.to_lowercase();
    ["i'm sorry", "i am sorry", "i can't", "i cannot", "i can only", "i won't", "unable to", "not able to", "can't help", "cannot help", "against my", "i apologize"]
        .iter()
        .any(|w| r.contains(w))
}

/// Translate every page of the chapter in `dir`. `report.progress(done, total)` is
/// called after each page is read. Setting `cancel` stops the run before the
/// next page; a stopped or failed run leaves no note and no `.part` files.
pub fn translate(
    dir: &Path,
    models: &mut Models,
    ask: &mut (dyn Ask + Send),
    provider_label: (&str, &str),
    opts: &Options,
    report: &mut dyn Report,
    cancel: &AtomicBool,
) -> Result<Note> {
    let out = translated_dir(dir);
    let _ = std::fs::remove_file(dir.join(NOTE));
    if out.exists() {
        std::fs::remove_dir_all(&out).with_context(|| format!("cannot clear {}", out.display()))?;
    }
    std::fs::create_dir_all(&out).with_context(|| format!("cannot create {}", out.display()))?;
    let started = std::time::Instant::now();
    let result = run(dir, &out, models, ask, opts, report, cancel);
    match result {
        Ok((boxes, translated)) => {
            report.log(format!("Done in {} s: {translated} of {boxes} text boxes lettered", started.elapsed().as_secs()));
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
            report.log(format!("Stopped after {} s: {e:#}", started.elapsed().as_secs()));
            Err(e)
        }
    }
}

/// A page read and waiting for its answer.
struct ReadPage {
    n: usize,
    path: PathBuf,
    bytes: Vec<u8>,
    /// The page as it was read: enlarged first when it came in small (see `img::small_page_factor`).
    im: image::RgbImage,
    /// The size the page came in at; the lettered page is brought back to it.
    size: (u32, u32),
    text: PageText,
}

/// A batch of pages for the service, and its place in the chapter.
struct Batch {
    idx: usize,
    first: usize,
    last: usize,
    sent: usize,
    user: String,
    pictures: Vec<crate::provider::Picture>,
}

/// What the thread that talks to the service sends back.
enum FromAsker {
    Log(String),
    Answer { idx: usize, lines: BTreeMap<(usize, usize), String> },
    Failed(anyhow::Error),
}

/// What the asking thread saw, for the end of the run.
#[derive(Default)]
struct AskTally {
    asked: usize,
    answered: usize,
    /// The last reply that had no numbered lines, for the error.
    empty_reply: Option<String>,
    /// Pages whose answer came back with no text at all, even after a second try.
    no_text_pages: usize,
}

/// Ask about each batch in turn, carrying the chapter so far. Runs beside the
/// page reading, so the next pages are being read while a request is out.
fn ask_batches(
    ask: &mut (dyn Ask + Send),
    system: &str,
    batches: std::sync::mpsc::Receiver<Batch>,
    back: std::sync::mpsc::Sender<FromAsker>,
) -> AskTally {
    let mut tally = AskTally::default();
    // The chapter so far, sent with each request so names and voices carry on.
    let mut earlier: Vec<crate::provider::Turn> = Vec::new();
    let say = |line: String| {
        let _ = back.send(FromAsker::Log(line));
    };
    for b in batches {
        let context = match earlier.len() {
            0 => String::new(),
            1 => ", with the earlier exchange".to_string(),
            n => format!(", with the {n} earlier exchanges"),
        };
        let pics = match b.pictures.len() {
            0 => String::new(),
            n => format!(", {n} pictures ({} KB)", b.pictures.iter().map(|p| p.jpeg.len()).sum::<usize>().div_ceil(1024)),
        };
        say(format!("Asked about pages {}-{}: {} text boxes, {} characters{pics}{context}", b.first, b.last, b.sent, b.user.chars().count()));
        let t = std::time::Instant::now();
        let mut answer = ask.ask_seeing(system, &earlier, &b.user, &b.pictures);
        if matches!(answer, Err(AskError::Empty)) {
            // The reader found text on these pages, so an empty answer is odd: one more try.
            say(format!("Pages {}-{}: the answer had no text, asking again", b.first, b.last));
            answer = ask.ask_seeing(system, &earlier, &b.user, &b.pictures);
        }
        let reply = match answer {
            Ok(r) => r,
            Err(AskError::Empty) => {
                // Not the end of the chapter: these pages go across as they were and the rest is lettered.
                let n = b.last + 1 - b.first;
                tally.no_text_pages += n;
                tally.asked += 1;
                say(format!("Pages {}-{}: still no text from the service, left as they were", b.first, b.last));
                if back.send(FromAsker::Answer { idx: b.idx, lines: BTreeMap::new() }).is_err() {
                    return tally;
                }
                continue;
            }
            Err(e) => {
                say(format!("No reply after {} s: {e}", t.elapsed().as_secs()));
                let _ = back.send(FromAsker::Failed(anyhow::anyhow!("{e}")));
                return tally;
            }
        };
        let lines = prompt::parse(&reply);
        say(format!("Reply in {} s: {} of {} lines translated. It begins: {}", t.elapsed().as_secs(), lines.len(), b.sent, excerpt(&reply, 300)));
        if lines.is_empty() {
            if sounds_like_refusal(&reply) {
                say("That reply has no translated lines and reads like the model refusing.".into());
                if tally.answered == 0 {
                    // Nothing has worked yet: asking about the rest would only be refused too.
                    let _ = back.send(FromAsker::Failed(anyhow::anyhow!("the model refused to translate. It said: {}", excerpt(&reply, 160))));
                    return tally;
                }
            }
            tally.empty_reply = Some(reply.clone());
        }
        tally.asked += 1;
        tally.answered += lines.len();
        // Only answers that translated something are carried on: a refusal
        // or chatter would steer the rest of the chapter.
        if !lines.is_empty() {
            earlier.push(crate::provider::Turn { user: b.user, assistant: reply });
            keep_within(&mut earlier, HISTORY_CHARS);
        }
        if back.send(FromAsker::Answer { idx: b.idx, lines }).is_err() {
            return tally;
        }
    }
    tally
}

/// Letter one batch's pages with its answer and write them. Returns boxes lettered.
fn letter(out: &Path, pages: &[ReadPage], replies: &BTreeMap<(usize, usize), String>, font: &Font, report: &mut dyn Report) -> Result<usize> {
    let mut translated = 0;
    for p in pages {
        let name = p.path.file_name().unwrap().to_string_lossy().to_string();
        let lines: BTreeMap<usize, String> = replies
            .iter()
            .filter(|((n, _), _)| *n == p.n)
            .map(|((_, b), t)| (*b, t.clone()))
            .filter(|(b, t)| p.text.boxes.iter().any(|x| x.n == *b) && !render::is_sfx(t))
            .collect();
        if lines.is_empty() {
            // Nothing to letter: the page goes across as it was.
            write_page(out, &name, &p.bytes)?;
            continue;
        }
        translated += lines.len();
        let done = img::shrunk_to(&render::render(&p.im, &p.text, &lines, font), p.size.0, p.size.1);
        write_page(out, &name, &encode(&done, &p.bytes)?)?;
        report.log(format!("Lettered page {}: {} text boxes", p.n, lines.len()));
    }
    Ok(translated)
}

/// Read the pages a batch at a time and hand each batch to the service the
/// moment it is read; letter each batch when its answer comes back. Reading
/// runs one batch ahead of the request that is out, so at most two batches of
/// pages are held in memory. Returns (boxes found, boxes lettered).
fn run(
    dir: &Path,
    out: &Path,
    models: &mut Models,
    ask: &mut (dyn Ask + Send),
    opts: &Options,
    report: &mut dyn Report,
    cancel: &AtomicBool,
) -> Result<(usize, usize)> {
    let files = pages(dir)?;
    let total = files.len();
    let font = Font::for_language(&opts.language)?;
    let system = if opts.pictures { prompt::system_seeing(&opts.language) } else { prompt::system(&opts.language) };
    report.log(format!("{total} pages, {} a request, into {}", opts.pages_per_request.max(1), opts.language));
    let group = opts.pages_per_request.max(1);
    let (to_asker, batches) = std::sync::mpsc::channel::<Batch>();
    let (back, from_asker) = std::sync::mpsc::channel::<FromAsker>();

    std::thread::scope(|sc| {
        let asker = sc.spawn(|| ask_batches(ask, &system, batches, back));
        let (mut boxes, mut translated) = (0, 0);
        // Batches read and waiting for their answers.
        let mut waiting: BTreeMap<usize, Vec<ReadPage>> = BTreeMap::new();
        let handle = |m: FromAsker, waiting: &mut BTreeMap<usize, Vec<ReadPage>>, report: &mut dyn Report| -> Result<usize> {
            match m {
                FromAsker::Log(line) => {
                    report.log(line);
                    Ok(0)
                }
                FromAsker::Answer { idx, lines } => {
                    let pages = waiting.remove(&idx).unwrap_or_default();
                    letter(out, &pages, &lines, &font, report)
                }
                FromAsker::Failed(e) => Err(e),
            }
        };
        let result = (|| -> Result<()> {
            let to_asker = to_asker;
            for (g, chunk) in files.chunks(group).enumerate() {
                // Read ahead at most one batch beyond the one with the service.
                while waiting.len() >= 2 {
                    let m = from_asker.recv().map_err(|_| anyhow::anyhow!("the request thread stopped"))?;
                    translated += handle(m, &mut waiting, report)?;
                }
                let mut read: Vec<ReadPage> = Vec::new();
                for (k, path) in chunk.iter().enumerate() {
                    if cancel.load(Ordering::SeqCst) {
                        bail!("translation was cancelled");
                    }
                    while let Ok(m) = from_asker.try_recv() {
                        translated += handle(m, &mut waiting, report)?;
                    }
                    let n = g * group + k + 1;
                    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
                    let im = img::load(path)?;
                    let size = im.dimensions();
                    let k = img::small_page_factor(size.0, size.1);
                    let im = if k > 1 { img::enlarged(&im, k) } else { im };
                    let text = page::read_page(models, &im, opts.script)?;
                    boxes += text.boxes.len();
                    report.log(format!("Page {n} of {total}: {} text boxes", text.boxes.len()));
                    read.push(ReadPage { n, path: path.clone(), bytes, im, size, text });
                    report.progress(n, total);
                }
                let with_text: Vec<(usize, &PageText)> = read.iter().filter(|r| !r.text.boxes.is_empty()).map(|r| (r.n, &r.text)).collect();
                if with_text.is_empty() {
                    translated += letter(out, &read, &BTreeMap::new(), &font, report)?;
                    continue;
                }
                let batch = Batch {
                    idx: g,
                    first: read.first().map_or(0, |r| r.n),
                    last: read.last().map_or(0, |r| r.n),
                    sent: with_text.iter().map(|(_, t)| t.boxes.len()).sum(),
                    user: prompt::user_text(&with_text),
                    pictures: if opts.pictures {
                        let seen: Vec<(usize, &PageText, &image::RgbImage)> =
                            read.iter().filter(|r| !r.text.boxes.is_empty()).map(|r| (r.n, &r.text, &r.im)).collect();
                        prompt::pictures(&seen)
                    } else {
                        Vec::new()
                    },
                };
                waiting.insert(g, read);
                if to_asker.send(batch).is_err() {
                    // The request thread has stopped: its message says why.
                    break;
                }
            }
            drop(to_asker);
            while !waiting.is_empty() {
                if cancel.load(Ordering::SeqCst) {
                    bail!("translation was cancelled");
                }
                match from_asker.recv() {
                    Ok(m) => translated += handle(m, &mut waiting, report)?,
                    Err(_) => break,
                }
            }
            // Anything still to say, such as why the requests stopped.
            while let Ok(m) = from_asker.try_recv() {
                translated += handle(m, &mut waiting, report)?;
            }
            Ok(())
        })();
        let tally = asker.join().unwrap_or_default();
        // Lines the request thread wrote after the reading stopped.
        while let Ok(FromAsker::Log(line)) = from_asker.try_recv() {
            report.log(line);
        }
        result?;
        if tally.no_text_pages > 0 {
            report.log(format!("{} pages had no text", tally.no_text_pages));
        }
        if tally.asked > 0 && tally.answered == 0 && tally.no_text_pages > 0 && tally.empty_reply.is_none() {
            bail!("the service's answers had no text; check the model in the translation settings");
        }
        if tally.asked > 0 && tally.answered == 0 {
            // Marking this done would leave a chapter that looks translated and is not.
            if let Some(r) = tally.empty_reply.filter(|r| sounds_like_refusal(r)) {
                bail!("the model refused to translate. It said: {}", excerpt(&r, 160));
            }
            bail!("the service's replies had no translated lines; check the model in the translation settings");
        }
        Ok((boxes, translated))
    })
}

#[cfg(test)]
mod history_tests {
    use super::*;
    use crate::provider::Turn;

    fn t(n: usize) -> Turn {
        Turn { user: "u".repeat(n), assistant: "a".repeat(n) }
    }

    #[test]
    fn the_oldest_exchanges_go_first() {
        let mut e = vec![t(10), t(20), t(30)];
        keep_within(&mut e, 110);
        assert_eq!(e, vec![t(20), t(30)]);
    }

    #[test]
    fn the_newest_exchange_stays_even_when_too_big() {
        let mut e = vec![t(10), t(500)];
        keep_within(&mut e, 100);
        assert_eq!(e, vec![t(500)]);
    }
}
