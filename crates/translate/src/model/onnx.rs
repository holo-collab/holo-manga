//! ONNX Runtime behind the shared interface.
//!
//! The desktop path, and the answer the phone path is checked against.

use super::{Data, Model, Output, Tensor};
use anyhow::Result;
use ort::session::Session;
use ort::value::Tensor as OrtTensor;
use std::path::Path;

pub struct Onnx {
    session: Session,
}

pub fn open(path: &Path) -> Result<Box<dyn Model>> {
    Ok(Box::new(Onnx { session: Session::builder()?.commit_from_file(path)? }))
}

impl Model for Onnx {
    fn run(&mut self, inputs: &[(&str, Tensor)]) -> Result<Vec<Output>> {
        let mut vals: Vec<(&str, ort::value::DynValue)> = Vec::with_capacity(inputs.len());
        for (name, t) in inputs {
            let v = match &t.data {
                Data::F32(d) => OrtTensor::from_array((t.shape.clone(), d.clone()))?.into_dyn(),
                Data::I64(d) => OrtTensor::from_array((t.shape.clone(), d.clone()))?.into_dyn(),
            };
            vals.push((*name, v));
        }
        let out = self.session.run(vals)?;
        let mut result = Vec::with_capacity(out.len());
        for i in 0..out.len() {
            let v = &out[i];
            // Decimals for everything except the detector's labels.
            if let Ok((s, d)) = v.try_extract_tensor::<f32>() {
                result.push(Output {
                    shape: s.iter().map(|&x| x as usize).collect(),
                    data: Data::F32(d.to_vec()),
                });
            } else {
                let (s, d) = v.try_extract_tensor::<i64>()?;
                result.push(Output {
                    shape: s.iter().map(|&x| x as usize).collect(),
                    data: Data::I64(d.to_vec()),
                });
            }
        }
        Ok(result)
    }
}
