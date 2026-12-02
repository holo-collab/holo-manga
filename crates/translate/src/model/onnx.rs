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
    open_at_level(path, true)
}

/// Opens a model without ONNX Runtime's blocked-layout rewrite, whose reordering step
/// now and then failed on pictures of changing sizes ("GetElementType is not implemented").
pub fn open_plain(path: &Path) -> Result<Box<dyn Model>> {
    open_at_level(path, false)
}

fn open_at_level(path: &Path, layout: bool) -> Result<Box<dyn Model>> {
    #[cfg(windows)]
    runtime::ready()?;
    use ort::session::builder::GraphOptimizationLevel;
    // No memory kept between runs: the pages differ in size, so ONNX Runtime's saved
    // plans and pooled memory mostly hold on to space without saving time.
    let opt = |e: ort::Error<ort::session::builder::SessionBuilder>| anyhow::anyhow!("{e}");
    let session = Session::builder()?
        .with_optimization_level(if layout { GraphOptimizationLevel::All } else { GraphOptimizationLevel::Level2 })
        .map_err(opt)?
        .with_memory_pattern(false)
        .map_err(opt)?
        .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])
        .map_err(opt)?
        .commit_from_file(path)?;
    Ok(Box::new(Onnx { session }))
}

/// Windows opens ONNX Runtime from a folder the program names, on first use.
#[cfg(windows)]
pub mod runtime {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    static DIR: OnceLock<PathBuf> = OnceLock::new();

    /// The folder holding onnxruntime.dll and the C++ runtime files it opens.
    pub fn set_dir(dir: PathBuf) {
        let _ = DIR.set(dir);
    }

    pub(super) fn ready() -> anyhow::Result<()> {
        static DONE: OnceLock<Result<(), String>> = OnceLock::new();
        DONE.get_or_init(|| {
            let dir = DIR.get().ok_or("ONNX Runtime isn't included in this build")?;
            // Windows doesn't look beside onnxruntime.dll for what it needs, but uses files
            // already open: open those first, from the same folder.
            for dll in ["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "msvcp140_1.dll"] {
                match unsafe { libloading::Library::new(dir.join(dll)) } {
                    Ok(lib) => std::mem::forget(lib),
                    Err(e) => log::warn!("{dll}: {e}"),
                }
            }
            ort::init_from(dir.join("onnxruntime.dll")).map_err(|e| format!("ONNX Runtime wouldn't open: {e}"))?.commit();
            Ok(())
        })
        .clone()
        .map_err(anyhow::Error::msg)
    }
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
