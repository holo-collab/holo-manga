//! The desktop's models on the graphics card, through holo-infer: any brand of card, on
//! Windows, Linux and Mac alike, with nothing run on the processor.

use super::{Data, Model, Output, Tensor};
use anyhow::{anyhow, Result};
use std::path::Path;
use std::time::{Duration, Instant};

pub struct Card {
    model: holo_infer::Model,
    name: String,
    inputs: Vec<String>,
    runs: u32,
    spent: Duration,
}

/// The card to use. A software stand-in is the processor in disguise, so it's refused unless
/// HOLO_INFER_ALLOW_SOFTWARE is set (tests).
fn card() -> Result<&'static holo_infer::Gpu> {
    let gpu = holo_infer::Gpu::shared().map_err(|e| anyhow!("translation needs a graphics card: {e}"))?;
    if gpu.software && std::env::var_os("HOLO_INFER_ALLOW_SOFTWARE").is_none() {
        return Err(anyhow!("translation needs a graphics card, and {} is a software stand-in", gpu.name));
    }
    Ok(gpu)
}

/// The card's name, or why there's none to use.
pub fn card_name() -> Result<String> {
    Ok(card()?.name.clone())
}

pub fn open(path: &Path) -> Result<Box<dyn Model>> {
    let gpu = card()?;
    let bytes = std::fs::read(path).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    let model = holo_infer::Model::load(gpu, &bytes).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    let inputs = model.input_names().iter().map(|s| s.to_string()).collect();
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Box::new(Card { model, name, inputs, runs: 0, spent: Duration::ZERO }))
}

impl Model for Card {
    fn run(&mut self, inputs: &[(&str, Tensor)]) -> Result<Vec<Output>> {
        let started = Instant::now();
        // The engine takes its inputs in the model's order, all as decimals.
        let mut ordered = Vec::with_capacity(self.inputs.len());
        for want in &self.inputs {
            let (_, t) = inputs.iter().find(|(n, _)| n == want).ok_or_else(|| anyhow!("{}: the input {want} is missing", self.name))?;
            let data = match &t.data {
                Data::F32(d) => d.clone(),
                Data::I64(d) => d.iter().map(|&v| v as f32).collect(),
            };
            ordered.push((data, t.shape.clone()));
        }
        let refs: Vec<(&[f32], &[usize])> = ordered.iter().map(|(d, s)| (&d[..], &s[..])).collect();
        let answers = self.model.run_answers(&refs).map_err(|e| anyhow!("{}: {e}", self.name))?;
        self.runs += 1;
        self.spent += started.elapsed();
        Ok(answers
            .into_iter()
            .map(|a| Output { shape: a.shape, data: if a.int { Data::I64(a.data.iter().map(|&v| v as i64).collect()) } else { Data::F32(a.data) } })
            .collect())
    }

    fn tally(&self) -> (String, u32, Duration) {
        (self.name.clone(), self.runs, self.spent)
    }
}
