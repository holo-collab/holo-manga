//! One way to run a model, whatever is doing the running.
//!
//! On a desktop that is ONNX Runtime. On a phone it has to be TensorFlow Lite,
//! because that is the only thing that reaches the neural unit: ONNX Runtime
//! has an Android build and it was measured on 2026-09-08, but it never hands
//! the work over — 2.18 s against TensorFlow Lite's 0.076 s on the same model.
//!
//! Everything above this file is written once and works on both.

use anyhow::{bail, Result};
use std::path::Path;

#[cfg(all(feature = "card", not(target_os = "android")))]
pub mod card;
#[cfg(all(feature = "onnx", not(target_os = "android")))]
pub mod onnx;
pub mod tflite;

/// Numbers going into or coming out of a model. Two kinds cover every model
/// here: pictures and scores are decimals, word numbers and picture sizes are
/// whole.
#[derive(Clone, Debug)]
pub enum Data {
    F32(Vec<f32>),
    I64(Vec<i64>),
}

#[derive(Clone, Debug)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub data: Data,
}

impl Tensor {
    pub fn f32s(shape: Vec<usize>, data: Vec<f32>) -> Self {
        Self { shape, data: Data::F32(data) }
    }
    pub fn i64s(shape: Vec<usize>, data: Vec<i64>) -> Self {
        Self { shape, data: Data::I64(data) }
    }
}

#[derive(Clone, Debug)]
pub struct Output {
    pub shape: Vec<usize>,
    pub data: Data,
}

impl Output {
    pub fn shape(&self) -> &[usize] {
        &self.shape
    }
    /// Size of one dimension, or 0 if there is no such dimension. Saves every
    /// caller from indexing a shape that might be shorter than expected.
    pub fn dim(&self, i: usize) -> usize {
        self.shape.get(i).copied().unwrap_or(0)
    }
    pub fn f32s(&self) -> Result<&[f32]> {
        match &self.data {
            Data::F32(v) => Ok(v),
            Data::I64(_) => bail!("expected decimals from the model, got whole numbers"),
        }
    }
    pub fn i64s(&self) -> Result<&[i64]> {
        match &self.data {
            Data::I64(v) => Ok(v),
            Data::F32(_) => bail!("expected whole numbers from the model, got decimals"),
        }
    }
}

/// So a `Box<dyn Model>` can be passed straight to anything wanting a model,
/// without every caller reaching inside the box first.
impl Model for Box<dyn Model> {
    fn run(&mut self, inputs: &[(&str, Tensor)]) -> Result<Vec<Output>> {
        (**self).run(inputs)
    }
    fn fixed_len(&self, input: &str, axis: usize) -> Option<usize> {
        (**self).fixed_len(input, axis)
    }
    fn tally(&self) -> (String, u32, std::time::Duration) {
        (**self).tally()
    }
}

pub trait Model: Send {
    /// Inputs are named because ONNX addresses them that way. The TensorFlow
    /// Lite side works out which position each name is at when it opens the
    /// file.
    fn run(&mut self, inputs: &[(&str, Tensor)]) -> Result<Vec<Output>>;

    /// How long an input has to be, when it can only be one length.
    ///
    /// ONNX lets a sentence grow as it is written. A converted model cannot:
    /// its sizes are all settled before it runs, which is the price of the
    /// neural unit taking it at all. Callers that build up a sentence ask this
    /// and pad to the answer.
    fn fixed_len(&self, _input: &str, _axis: usize) -> Option<usize> {
        None
    }

    /// What this model is, how many times it has been asked, and how long it
    /// spent answering. Empty name when the backend does not keep count.
    fn tally(&self) -> (String, u32, std::time::Duration) {
        (String::new(), 0, std::time::Duration::ZERO)
    }
}

/// Open a model with whatever this build can use: ONNX Runtime when the
/// `onnx` feature is on (computers, tests), LiteRT on the processor otherwise.
pub fn open(path: &Path) -> Result<Box<dyn Model>> {
    #[cfg(all(feature = "onnx", not(target_os = "android")))]
    {
        onnx::open(path)
    }
    #[cfg(not(all(feature = "onnx", not(target_os = "android"))))]
    {
        tflite::open_at(path, tflite::Backend::Cpu)
    }
}
