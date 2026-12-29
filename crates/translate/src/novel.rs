//! Cached paragraph-by-paragraph LLM translation for Light Novel chapters (`novel.json`).
//!
//! Completely skips OCR, bubble detection, and image inpainting so novels translate cleanly on
//! every platform (desktop & mobile) as soon as an AI provider is configured. Writes
//! `<dir>/.tl/novel.json` and `<dir>/.tl.json` atomically so `chapter::is_translated(dir)`
//! returns `true` and the Novel Reader can flip instantaneously between Original and Translated.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::chapter::{Note, Report, translated_dir};
use crate::provider::{Ask, Turn};

const MAX_UNITS_PER_CHUNK: usize = 20;
const MAX_CHARS_PER_CHUNK: usize = 3600;
const MAX_HISTORY_TURNS: usize = 4;

#[derive(Clone, Debug)]
enum UnitTarget {
    Block(usize),
    TableCell { block: usize, row: usize, col: usize },
}

#[derive(Clone, Debug)]
struct Unit {
    target: UnitTarget,
    text: String,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    code: bool,
}

fn join_runs(runs: &[Value]) -> (String, bool, bool, bool, bool, bool) {
    let mut text = String::new();
    let (mut bold, mut italic, mut underline, mut strike, mut code) = (false, false, false, false, false);
    let mut first = true;
    for r in runs {
        if let Some(t) = r["text"].as_str() {
            if !t.is_empty() && first {
                bold = r["bold"].as_bool().unwrap_or(false);
                italic = r["italic"].as_bool().unwrap_or(false);
                underline = r["underline"].as_bool().unwrap_or(false);
                strike = r["strike"].as_bool().unwrap_or(false);
                code = r["code"].as_bool().unwrap_or(false);
                first = false;
            }
            text.push_str(t);
        }
    }
    (text, bold, italic, underline, strike, code)
}

fn extract_units(doc: &Value) -> Vec<Unit> {
    let mut units = Vec::new();
    let Some(blocks) = doc["blocks"].as_array() else {
        return units;
    };
    for (bi, blk) in blocks.iter().enumerate() {
        for key in ["Heading", "Paragraph", "Blockquote"] {
            if let Some(runs) = blk.get(key).and_then(|v| v["runs"].as_array()) {
                let (text, bold, italic, underline, strike, code) = join_runs(runs);
                if !text.trim().is_empty() {
                    units.push(Unit {
                        target: UnitTarget::Block(bi),
                        text,
                        bold,
                        italic,
                        underline,
                        strike,
                        code,
                    });
                }
            }
        }
        if let Some(rows) = blk.get("Table").and_then(|v| v["rows"].as_array()) {
            for (ri, row) in rows.iter().enumerate() {
                let Some(cells) = row.as_array() else { continue };
                for (ci, cell) in cells.iter().enumerate() {
                    let Some(runs) = cell.as_array() else { continue };
                    let (text, bold, italic, underline, strike, code) = join_runs(runs);
                    if !text.trim().is_empty() {
                        units.push(Unit {
                            target: UnitTarget::TableCell { block: bi, row: ri, col: ci },
                            text,
                            bold,
                            italic,
                            underline,
                            strike,
                            code,
                        });
                    }
                }
            }
        }
    }
    units
}

fn make_run_value(text: String, u: &Unit) -> Value {
    json!([{
        "text": text,
        "bold": u.bold,
        "italic": u.italic,
        "underline": u.underline,
        "strike": u.strike,
        "code": u.code,
    }])
}

fn apply_translation(doc: &mut Value, unit: &Unit, translated: String) {
    let Some(blocks) = doc.get_mut("blocks").and_then(Value::as_array_mut) else {
        return;
    };
    match unit.target {
        UnitTarget::Block(bi) => {
            if let Some(blk) = blocks.get_mut(bi) {
                for key in ["Heading", "Paragraph", "Blockquote"] {
                    if let Some(obj) = blk.get_mut(key).and_then(Value::as_object_mut) {
                        obj.insert("runs".into(), make_run_value(translated, unit));
                        return;
                    }
                }
            }
        }
        UnitTarget::TableCell { block, row, col } => {
            if let Some(cell) = blocks
                .get_mut(block)
                .and_then(|b| b.get_mut("Table"))
                .and_then(|t| t.get_mut("rows"))
                .and_then(Value::as_array_mut)
                .and_then(|rows| rows.get_mut(row))
                .and_then(Value::as_array_mut)
                .and_then(|cols| cols.get_mut(col))
            {
                *cell = make_run_value(translated, unit);
            }
        }
    }
}

fn build_chunks(units: &[Unit]) -> Vec<Vec<usize>> {
    let mut chunks = Vec::new();
    let mut cur = Vec::new();
    let mut chars = 0usize;
    for (idx, u) in units.iter().enumerate() {
        let len = u.text.chars().count();
        if !cur.is_empty() && (cur.len() >= MAX_UNITS_PER_CHUNK || chars + len > MAX_CHARS_PER_CHUNK) {
            chunks.push(std::mem::take(&mut cur));
            chars = 0;
        }
        cur.push(idx);
        chars += len;
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

fn parse_numbered_reply(reply: &str) -> BTreeMap<usize, String> {
    let mut out: BTreeMap<usize, String> = BTreeMap::new();
    let mut current_id: Option<usize> = None;
    for raw_line in reply.lines() {
        let line = raw_line.trim();
        if let Some(rest) = line.strip_prefix('[') {
            if let Some(end_b) = rest.find(']') {
                if let Ok(n) = rest[..end_b].trim().parse::<usize>() {
                    let text = rest[end_b + 1..].trim().to_string();
                    out.insert(n, text);
                    current_id = Some(n);
                    continue;
                }
            }
        }
        if let Some(id) = current_id {
            if !line.is_empty() {
                if let Some(entry) = out.get_mut(&id) {
                    if !entry.is_empty() {
                        entry.push('\n');
                    }
                    entry.push_str(line);
                }
            }
        }
    }
    out
}

fn today_ymd() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    // Howard Hinnant civil-from-days algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// Translates `<dir>/novel.json` paragraph-by-paragraph into `<dir>/.tl/novel.json` and writes
/// `<dir>/.tl.json` atomically. Returns the number of translated units.
pub fn translate_dir(
    dir: &Path,
    language: &str,
    provider_label: (&str, &str),
    ask: &mut impl Ask,
    report: &mut dyn Report,
    cancel: &AtomicBool,
) -> Result<usize> {
    let src_path = dir.join("novel.json");
    let raw = std::fs::read(&src_path)
        .with_context(|| format!("cannot read {}", src_path.display()))?;
    let mut doc: Value = serde_json::from_slice(&raw)
        .with_context(|| format!("invalid novel.json in {}", dir.display()))?;

    let units = extract_units(&doc);
    let total = units.len();
    if total == 0 {
        bail!("No translatable text found in novel chapter");
    }

    let chunks = build_chunks(&units);
    let system = format!(
        "You are an expert literary translator for light novels. Translate every numbered paragraph \
into natural, idiomatic {language}. Preserve character names, honorifics, tone, and formatting. \
Keep the exact [N] prefix on every item. Output ONLY the translated [N] lines with no commentary."
    );

    let mut turns: Vec<Turn> = Vec::new();
    let mut done = 0usize;
    let mut translated_count = 0usize;
    report.progress(0, total);
    report.log(format!("Translating {total} paragraph(s) in {} batch(es) to {language}", chunks.len()));

    for (ci, chunk) in chunks.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            bail!("Translation cancelled");
        }
        let mut user = String::new();
        for &u_idx in chunk {
            user.push('[');
            user.push_str(&u_idx.to_string());
            user.push_str("] ");
            user.push_str(&units[u_idx].text);
            user.push('\n');
        }
        let reply = ask.ask_after(&system, &turns, &user)
            .with_context(|| format!("batch {}/{} failed", ci + 1, chunks.len()))?;
        let parsed = parse_numbered_reply(&reply);
        for &u_idx in chunk {
            if let Some(t) = parsed.get(&u_idx).filter(|s| !s.trim().is_empty()) {
                apply_translation(&mut doc, &units[u_idx], t.clone());
                translated_count += 1;
            }
        }
        turns.push(Turn { user, assistant: reply });
        if turns.len() > MAX_HISTORY_TURNS {
            turns.remove(0);
        }
        done += chunk.len();
        report.progress(done, total);
    }

    let tl_dir = translated_dir(dir);
    std::fs::create_dir_all(&tl_dir)?;
    let part = tl_dir.join("novel.json.part");
    let final_path = tl_dir.join("novel.json");
    std::fs::write(&part, serde_json::to_vec(&doc)?)?;
    std::fs::rename(&part, &final_path)?;

    let note = Note {
        language: language.to_string(),
        provider: provider_label.0.to_string(),
        model: provider_label.1.to_string(),
        date: today_ymd(),
        boxes: total,
        translated: translated_count,
    };
    let note_part = dir.join(".tl.json.part");
    std::fs::write(&note_part, serde_json::to_vec_pretty(&note)?)?;
    std::fs::rename(&note_part, dir.join(".tl.json"))?;
    report.log(format!("Translated {translated_count}/{total} paragraph(s)"));
    Ok(translated_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chapter::is_translated;
    use crate::provider::AskError;

    struct MockAsk {
        calls: usize,
    }

    impl Ask for MockAsk {
        fn ask(&mut self, system: &str, user: &str) -> Result<String, AskError> {
            self.ask_after(system, &[], user)
        }
        fn ask_after(&mut self, _system: &str, _earlier: &[Turn], user: &str) -> Result<String, AskError> {
            self.calls += 1;
            let mut out = String::new();
            for line in user.lines() {
                if let Some(pos) = line.find(']') {
                    let prefix = &line[..=pos];
                    let body = line[pos + 1..].trim();
                    out.push_str(&format!("{prefix} [EN] {body}\n"));
                }
            }
            Ok(out)
        }
    }

    #[test]
    fn translates_novel_blocks_preserves_dividers_and_images_and_marks_chapter_done() {
        let dir = std::env::temp_dir().join(format!("holo-tl-novel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = json!({
            "blocks": [
                { "Heading": { "level": 1, "runs": [{ "text": "第一章", "bold": true, "italic": false, "underline": false, "strike": false, "code": false }] } },
                { "Paragraph": { "runs": [{ "text": "雪が降っていた。", "bold": false, "italic": false, "underline": false, "strike": false, "code": false }] } },
                { "Blockquote": { "runs": [{ "text": "静かな夜。", "bold": false, "italic": true, "underline": false, "strike": false, "code": false }] } },
                "Divider",
                { "Image": { "url": "file:///tmp/ill.png", "alt": "cover" } },
                { "Table": { "rows": [
                    [[{ "text": "力", "bold": true, "italic": false, "underline": false, "strike": false, "code": false }]]
                ] } }
            ]
        });
        std::fs::write(dir.join("novel.json"), serde_json::to_vec(&doc).unwrap()).unwrap();

        let mut ask = MockAsk { calls: 0 };
        let cancel = AtomicBool::new(false);
        let mut last = (0usize, 0usize);
        let mut rep = |d: usize, t: usize| { last = (d, t); };
        let n = translate_dir(&dir, "English", ("Mock", "mock-1"), &mut ask, &mut rep, &cancel).unwrap();
        assert_eq!(n, 4);
        assert_eq!(last, (4, 4));
        assert!(ask.calls == 1);
        assert!(is_translated(&dir));

        let out: Value = serde_json::from_slice(&std::fs::read(dir.join(".tl/novel.json")).unwrap()).unwrap();
        assert_eq!(out["blocks"][0]["Heading"]["runs"][0]["text"], "[EN] 第一章");
        assert_eq!(out["blocks"][0]["Heading"]["runs"][0]["bold"], true);
        assert_eq!(out["blocks"][1]["Paragraph"]["runs"][0]["text"], "[EN] 雪が降っていた。");
        assert_eq!(out["blocks"][2]["Blockquote"]["runs"][0]["italic"], true);
        assert_eq!(out["blocks"][3], "Divider");
        assert_eq!(out["blocks"][4]["Image"]["url"], "file:///tmp/ill.png");
        assert_eq!(out["blocks"][5]["Table"]["rows"][0][0][0]["text"], "[EN] 力");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
