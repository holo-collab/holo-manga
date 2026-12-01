//! Try the translation on a chapter folder from a computer.
//!
//!     translate_folder <chapter dir> <ja|zh|ko> [--fake] [--provider-file <json>] [--language <name>] [--pages <n>]
//!
//! `--fake` answers every box with a placeholder sentence and sends nothing
//! anywhere. Otherwise the provider file says where to send the words:
//!
//!     {"kind": "openai" | "anthropic" | "gemini", "address": "https://...",
//!      "key_file": "/path/to/key", "model": "..."}
//!
//! The models come from `HOLO_TL_ASSETS` (see `holo_translate::assets`).
//! Results land in `<chapter dir>/.tl/`.

use anyhow::{Context, Result, bail};
use holo_translate::chapter::{self, Options};
use holo_translate::lines::Script;
use holo_translate::page::Models;
use holo_translate::provider::{self, Ask, AskError, Http, Kind, Provider};
use holo_translate::reader::Reader;
use holo_translate::model;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

/// Answers every box with a sentence about as long as a real line would be.
struct Fake;

impl Ask for Fake {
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

fn provider_from(path: &PathBuf) -> Result<Provider> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?)?;
    let kind = match v["kind"].as_str().unwrap_or("") {
        "openai" => Kind::OpenAi,
        "anthropic" => Kind::Anthropic,
        "gemini" => Kind::Gemini,
        k => bail!("unknown provider kind {k:?}"),
    };
    let key_file = v["key_file"].as_str().context("provider file needs key_file")?;
    let key = std::fs::read_to_string(key_file).with_context(|| format!("cannot read {key_file}"))?.trim().to_string();
    Ok(Provider {
        kind,
        address: v["address"].as_str().unwrap_or("").to_string(),
        key,
        model: v["model"].as_str().context("provider file needs model")?.to_string(),
    })
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        bail!("usage: translate_folder <chapter dir> <ja|zh|ko> [--fake] [--provider-file <json>] [--language <name>] [--pages <n>]");
    }
    let dir = PathBuf::from(&args[0]);
    let (script, reader, dict) = match args[1].as_str() {
        "ja" => (Script::Japanese, "ja_manga.onnx", "ja.dict.txt"),
        "zh" => (Script::Chinese, "v6small.onnx", "zh.dict.txt"),
        "ko" => (Script::Korean, "ko.onnx", "ko.dict.txt"),
        s => bail!("unknown script {s:?}: use ja, zh or ko"),
    };
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let fake = args.iter().any(|a| a == "--fake");
    let language = flag("--language").unwrap_or_else(|| "English".into());
    let pages_per_request = flag("--pages").map(|p| p.parse()).transpose()?.unwrap_or(4);

    // Look the service up before any model is opened (see provider::Http).
    let (mut ask, label): (Box<dyn Ask + Send>, (String, String)) = if fake {
        (Box::new(Fake), ("fake".into(), "fake".into()))
    } else {
        let file = flag("--provider-file").context("give --fake or --provider-file <json>")?;
        let p = provider_from(&PathBuf::from(file))?;
        eprintln!("checking {p:?}");
        provider::check(&p).map_err(|e| anyhow::anyhow!("{e}"))?;
        let label = (format!("{:?}", p.kind), p.model.clone());
        (Box::new(Http::new(p).map_err(|e| anyhow::anyhow!("{e}"))?), label)
    };

    let m = holo_translate::assets().join("models");
    let mut models = Models {
        sorter: model::open(&m.join("v4s_float_0514.onnx"))?,
        tracer: model::open(&m.join("ctm384.onnx"))?,
        reader: Reader::open(model::open(&m.join(reader))?, &m.join(dict))?,
    };
    let opts = Options { language, script, pages_per_request };
    let started = std::time::Instant::now();
    let note = chapter::translate(
        &dir,
        &mut models,
        ask.as_mut(),
        (&label.0, &label.1),
        &opts,
        &mut |done, total| eprintln!("read page {done} of {total}"),
        &AtomicBool::new(false),
    )?;
    eprintln!("done in {:.1} s", started.elapsed().as_secs_f32());
    println!("{}", serde_json::to_string_pretty(&note)?);
    Ok(())
}
