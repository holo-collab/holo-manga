//! TensorFlow Lite behind the shared interface.
//!
//! This is the only way to reach a phone's neural unit, and it is fast: on a
//! Galaxy S25 Edge the balloon model takes 0.19 s there against 3.5 s on the
//! phone's processor.
//!
//! The library is opened by name while running rather than linked in, because
//! on a phone it lives inside the app's own folder and on a desktop it is
//! wherever it happened to be built. Set `MANGATL_TFLITE_LIB` to point at it;
//! without that, the plain name is used, which is what works on a phone.

// Ported from the 2021 edition, where an unsafe fn body is one unsafe block.
#![allow(unsafe_op_in_unsafe_fn)]

use super::{Data, Model, Output, Tensor};
use anyhow::{bail, Context, Result};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

type Ptr = *mut c_void;

/// Which part of the chip does the work.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Backend {
    /// The processor. Always available, and the only one on a desktop.
    Cpu,
    /// The phone's graphics chip.
    Gpu,
    /// The phone's neural unit. Fastest, and the coolest running.
    Npu,
}

/// What TensorFlow Lite calls each kind of number.
const KIND_F32: c_int = 1;
const KIND_I32: c_int = 2;
const KIND_I64: c_int = 4;

/// Everything we call, looked up once.
///
/// TensorFlow Lite registers things about itself when it loads, and closing it
/// again while any of that is still alive brings the process down — which is
/// exactly what happened the first time this was written. So it is loaded once
/// and never let go.
struct Lib {
    _lib: libloading::Library,
    model_from_file: unsafe extern "C" fn(*const c_char) -> Ptr,
    model_delete: unsafe extern "C" fn(Ptr),
    options_create: unsafe extern "C" fn() -> Ptr,
    options_threads: unsafe extern "C" fn(Ptr, c_int),
    options_add_delegate: unsafe extern "C" fn(Ptr, Ptr),
    options_delete: unsafe extern "C" fn(Ptr),
    interp_create: unsafe extern "C" fn(Ptr, Ptr) -> Ptr,
    interp_delete: unsafe extern "C" fn(Ptr),
    allocate: unsafe extern "C" fn(Ptr) -> c_int,
    input_count: unsafe extern "C" fn(Ptr) -> c_int,
    tensor_name: unsafe extern "C" fn(Ptr) -> *const c_char,
    fns: Fns,
}

// SAFETY: after loading, every field is a plain function pointer, and the
// library itself is never unloaded.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

static LIB: std::sync::OnceLock<Lib> = std::sync::OnceLock::new();

fn lib() -> Result<&'static Lib> {
    if let Some(l) = LIB.get() {
        return Ok(l);
    }
    let loaded = unsafe { load() }.with_context(|| format!("loading {}", library()))?;
    Ok(LIB.get_or_init(|| loaded))
}

unsafe fn load() -> Result<Lib> {
    unsafe {
    let lib = libloading::Library::new(library())?;
    macro_rules! sym {
        ($n:literal) => {
            *lib.get($n).with_context(|| format!("looking for {}", stringify!($n)))?
        };
    }
    Ok(Lib {
        model_from_file: sym!(b"TfLiteModelCreateFromFile"),
        model_delete: sym!(b"TfLiteModelDelete"),
        options_create: sym!(b"TfLiteInterpreterOptionsCreate"),
        options_threads: sym!(b"TfLiteInterpreterOptionsSetNumThreads"),
        options_add_delegate: sym!(b"TfLiteInterpreterOptionsAddDelegate"),
        options_delete: sym!(b"TfLiteInterpreterOptionsDelete"),
        interp_create: sym!(b"TfLiteInterpreterCreate"),
        interp_delete: sym!(b"TfLiteInterpreterDelete"),
        allocate: sym!(b"TfLiteInterpreterAllocateTensors"),
        input_count: sym!(b"TfLiteInterpreterGetInputTensorCount"),
        tensor_name: sym!(b"TfLiteTensorName"),
        fns: Fns {
            invoke: sym!(b"TfLiteInterpreterInvoke"),
            input_tensor: sym!(b"TfLiteInterpreterGetInputTensor"),
            output_tensor: sym!(b"TfLiteInterpreterGetOutputTensor"),
            output_count: sym!(b"TfLiteInterpreterGetOutputTensorCount"),
            tensor_bytes: sym!(b"TfLiteTensorByteSize"),
            tensor_kind: sym!(b"TfLiteTensorType"),
            tensor_rank: sym!(b"TfLiteTensorNumDims"),
            tensor_dim: sym!(b"TfLiteTensorDim"),
            copy_from: sym!(b"TfLiteTensorCopyFromBuffer"),
            copy_to: sym!(b"TfLiteTensorCopyToBuffer"),
        },
        _lib: lib,
    })
    }
}

struct Fns {
    invoke: unsafe extern "C" fn(Ptr) -> c_int,
    input_tensor: unsafe extern "C" fn(Ptr, c_int) -> Ptr,
    output_tensor: unsafe extern "C" fn(Ptr, c_int) -> Ptr,
    output_count: unsafe extern "C" fn(Ptr) -> c_int,
    tensor_bytes: unsafe extern "C" fn(Ptr) -> usize,
    tensor_kind: unsafe extern "C" fn(Ptr) -> c_int,
    tensor_rank: unsafe extern "C" fn(Ptr) -> c_int,
    tensor_dim: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    copy_from: unsafe extern "C" fn(Ptr, *const c_void, usize) -> c_int,
    copy_to: unsafe extern "C" fn(Ptr, *mut c_void, usize) -> c_int,
}

pub struct Lite {
    interp: Ptr,
    model: Ptr,
    /// Name of each input and the position it sits at, worked out once.
    inputs: Vec<(String, usize)>,
    fns: &'static Fns,
    /// Which model this is and how long it has spent working, so the cost of
    /// each one can be seen rather than guessed at.
    what: String,
    runs: std::cell::Cell<u32>,
    spent: std::cell::Cell<std::time::Duration>,
    /// Helpers running parts of the model elsewhere; freed after the interpreter.
    delegates: Vec<Delegate>,
}

/// A delegate and the function that frees it.
type Delegate = (Ptr, unsafe extern "C" fn(Ptr));



impl Drop for Lite {
    fn drop(&mut self) {
        let l = LIB.get().expect("the library was loaded to get here");
        unsafe {
            (l.interp_delete)(self.interp);
            for (d, free) in self.delegates.drain(..) {
                free(d);
            }
            (l.model_delete)(self.model);
        }
    }
}

// SAFETY: the interpreter is only ever used from whichever thread owns this
// value. Nothing inside is shared between threads.
unsafe impl Send for Lite {}

// The graphics chip and the neural unit are reached through delegates the app
// loads itself (see `upscale.rs` in the app crate); wiring them in here is part
// two of the translation work. Until then everything runs on the processor.
unsafe fn qnn_delegate(_model: &Path) -> Result<Delegate> {
    bail!("the neural unit is not wired up for translation")
}

/// LiteRT's graphics-chip options (`tensorflow/lite/delegates/gpu/delegate_options.h`),
/// as in the app's page sharpener.
#[repr(C)]
#[derive(Clone, Copy)]
struct GpuOptions {
    is_precision_loss_allowed: i32,
    inference_preference: i32,
    inference_priority1: i32,
    inference_priority2: i32,
    inference_priority3: i32,
    experimental_flags: i64,
    max_delegated_partitions: i32,
    serialization_dir: *const c_char,
    model_token: *const c_char,
    first_delegate_node_index: c_int,
    last_delegate_node_index: c_int,
    gpu_invoke_loop_times: c_int,
}

const GPU_SUSTAINED_SPEED: i32 = 1;

static GPU_LIB: std::sync::OnceLock<std::result::Result<libloading::Library, String>> = std::sync::OnceLock::new();

/// The graphics chip's delegate, from `libtensorflowlite_gpu_jni.so` (or
/// `MANGATL_TFLITE_GPU_LIB`). Half precision is allowed: the tracer only asks
/// whether each pixel is over one half.
unsafe fn gpu_delegate() -> Result<Delegate> {
    let lib = GPU_LIB.get_or_init(|| {
        let name = std::env::var("MANGATL_TFLITE_GPU_LIB").unwrap_or_else(|_| "libtensorflowlite_gpu_jni.so".into());
        libloading::Library::new(&name).map_err(|e| format!("{name}: {e}"))
    });
    let lib = match lib {
        Ok(l) => l,
        Err(e) => bail!("the graphics chip library is missing: {e}"),
    };
    let defaults: libloading::Symbol<unsafe extern "C" fn() -> GpuOptions> = lib.get(b"TfLiteGpuDelegateOptionsV2Default")?;
    let create: libloading::Symbol<unsafe extern "C" fn(*const GpuOptions) -> Ptr> = lib.get(b"TfLiteGpuDelegateV2Create")?;
    let free: libloading::Symbol<unsafe extern "C" fn(Ptr)> = lib.get(b"TfLiteGpuDelegateV2Delete")?;
    let mut o = defaults();
    o.is_precision_loss_allowed = 1;
    o.inference_preference = GPU_SUSTAINED_SPEED;
    let d = create(&o);
    if d.is_null() {
        bail!("the graphics chip would not start");
    }
    Ok((d, *free))
}

fn library() -> String {
    std::env::var("MANGATL_TFLITE_LIB")
        .unwrap_or_else(|_| "libtensorflowlite_jni.so".to_string())
}

pub fn open_at(model: &Path, backend: Backend) -> Result<Box<dyn Model>> {
    unsafe { open_inner(model, backend) }
        .with_context(|| format!("opening {}", model.display()))
}

unsafe fn open_inner(model: &Path, backend: Backend) -> Result<Box<dyn Model>> {
    let l = lib()?;
    let path = CString::new(model.to_string_lossy().as_bytes())?;
    let m = (l.model_from_file)(path.as_ptr());
    if m.is_null() {
        // Say which of the two it is. A missing file means the models were
        // never fetched; a file that is there but shut means it was put in
        // place by something other than the app — copying one across on the
        // phone leaves it readable only by whoever copied it, and the app
        // then reports a model it can plainly see as unreadable.
        match std::fs::File::open(model) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                bail!("there is no model file here — download the models in Settings")
            }
            Err(_) => bail!(
                "the model file is here but the app is not allowed to read it;                  download the models in Settings so the app writes them itself"
            ),
            Ok(_) => bail!("the model file could not be read"),
        }
    }
    let opts = (l.options_create)();
    (l.options_threads)(opts, 8);
    let mut delegates: Vec<Delegate> = Vec::new();
    let free_all = |ds: &mut Vec<Delegate>| {
        for (d, free) in ds.drain(..) {
            free(d);
        }
    };
    if backend == Backend::Npu {
        match qnn_delegate(model) {
            Ok(d) => {
                (l.options_add_delegate)(opts, d.0);
                delegates.push(d);
            }
            Err(e) => {
                (l.options_delete)(opts);
                (l.model_delete)(m);
                return Err(e);
            }
        }
        // Then the graphics chip, for whatever the neural unit would not take.
        // Anything neither of them wants runs on the processor, because that
        // is the only thing left — so this is what keeps a model that is 97%
        // suited to the neural unit from having its last 3% on the slowest
        // chip in the phone. It is offered, not required: a phone whose
        // graphics libraries are missing simply carries on without it.
        // Off unless asked for. Qualcomm warn that a delegate keeping a cache
        // and one not keeping a cache should not be mixed in the same process,
        // and the cache is worth far more than the last few operations: the
        // models take minutes to prepare and seconds to run.
        if std::env::var("MANGATL_ALSO_GPU").is_ok()
            && let Ok(d) = gpu_delegate() {
                (l.options_add_delegate)(opts, d.0);
                delegates.push(d);
            }
    } else if backend == Backend::Gpu {
        match gpu_delegate() {
            Ok(d) => {
                (l.options_add_delegate)(opts, d.0);
                delegates.push(d);
            }
            Err(e) => {
                (l.options_delete)(opts);
                (l.model_delete)(m);
                return Err(e);
            }
        }
    }

    let interp = (l.interp_create)(m, opts);
    // The interpreter copies what it needs out of the options.
    (l.options_delete)(opts);
    if interp.is_null() {
        free_all(&mut delegates);
        (l.model_delete)(m);
        bail!("the model was refused");
    }
    if (l.allocate)(interp) != 0 {
        (l.interp_delete)(interp);
        free_all(&mut delegates);
        (l.model_delete)(m);
        bail!("the tensors could not be sized");
    }
    let mut inputs = Vec::new();
    for i in 0..(l.input_count)(interp) {
        let t = (l.fns.input_tensor)(interp, i);
        let name = CStr::from_ptr((l.tensor_name)(t)).to_string_lossy().into_owned();
        inputs.push((name, i as usize));
    }
    Ok(Box::new(Lite {
        interp,
        model: m,
        inputs,
        fns: &l.fns,
        what: model
            .file_stem()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_else(|| "model".into()),
        runs: std::cell::Cell::new(0),
        spent: std::cell::Cell::new(std::time::Duration::ZERO),
        delegates,
    }))
}

/// Turn a picture from one colour arrangement to the other.
///
/// The engine hands over pictures the way ONNX wants them — all the reds, then
/// all the greens, then all the blues. A converted model usually wants each
/// pixel's three colours together instead. Same numbers, different order.
fn regroup_colours(src: &[f32], c: usize, h: usize, w: usize, to_pixels_first: bool) -> Vec<f32> {
    let mut out = vec![0f32; src.len()];
    for ch in 0..c {
        for y in 0..h {
            for x in 0..w {
                let planes = (ch * h + y) * w + x;
                let pixels = (y * w + x) * c + ch;
                if to_pixels_first {
                    out[pixels] = src[planes];
                } else {
                    out[planes] = src[pixels];
                }
            }
        }
    }
    out
}

impl Lite {
    unsafe fn shape_of(&self, t: Ptr) -> Vec<usize> {
        (0..(self.fns.tensor_rank)(t))
            .map(|d| (self.fns.tensor_dim)(t, d) as usize)
            .collect()
    }
}

impl Model for Lite {
    fn fixed_len(&self, input: &str, axis: usize) -> Option<usize> {
        let idx = self
            .inputs
            .iter()
            .find(|(n, _)| n == input || n.ends_with(input))
            .map(|(_, i)| *i)?;
        unsafe {
            let t = (self.fns.input_tensor)(self.interp, idx as c_int);
            self.shape_of(t).get(axis).copied()
        }
    }

    fn tally(&self) -> (String, u32, std::time::Duration) {
        (self.what.clone(), self.runs.get(), self.spent.get())
    }

    fn run(&mut self, inputs: &[(&str, Tensor)]) -> Result<Vec<Output>> {
        unsafe {
            for (name, given) in inputs {
                let idx = self
                    .inputs
                    .iter()
                    .find(|(n, _)| n == name || n.ends_with(name))
                    .map(|(_, i)| *i)
                    .with_context(|| {
                        format!(
                            "the model has no input called {name}; it has {:?}",
                            self.inputs.iter().map(|(n, _)| n).collect::<Vec<_>>()
                        )
                    })?;
                let tensor = (self.fns.input_tensor)(self.interp, idx as c_int);
                let wants = self.shape_of(tensor);
                let want_bytes = (self.fns.tensor_bytes)(tensor);

                let owned;
                let (ptr, len) = match &given.data {
                    Data::F32(v) => {
                        // A four-sided picture whose colours are grouped the
                        // other way round is the one case worth handling: it
                        // is how converted models nearly always come out.
                        let v = if wants.len() == 4
                            && given.shape.len() == 4
                            && wants[3] == given.shape[1]
                            && wants[1] == given.shape[2]
                        {
                            owned = regroup_colours(
                                v, given.shape[1], given.shape[2], given.shape[3], true);
                            &owned
                        } else {
                            v
                        };
                        (v.as_ptr() as *const c_void, v.len() * 4)
                    }
                    Data::I64(v) => {
                        // Converters often narrow whole numbers to 32 bits.
                        if (self.fns.tensor_kind)(tensor) == KIND_I32 {
                            let small: Vec<i32> = v.iter().map(|&x| x as i32).collect();
                            let bytes = small.len() * 4;
                            if bytes != want_bytes {
                                bail!("input {name} wants {want_bytes} bytes, given {bytes}");
                            }
                            if (self.fns.copy_from)(tensor, small.as_ptr() as *const c_void, bytes) != 0 {
                                bail!("input {name} was not accepted");
                            }
                            continue;
                        }
                        (v.as_ptr() as *const c_void, v.len() * 8)
                    }
                };
                if len != want_bytes {
                    bail!("input {name} wants {want_bytes} bytes, given {len}");
                }
                if (self.fns.copy_from)(tensor, ptr, len) != 0 {
                    bail!("input {name} was not accepted");
                }
            }

            let began = std::time::Instant::now();
            let answer = (self.fns.invoke)(self.interp);
            self.runs.set(self.runs.get() + 1);
            self.spent.set(self.spent.get() + began.elapsed());
            if answer != 0 {
                bail!("the model failed to run");
            }

            let n = (self.fns.output_count)(self.interp);
            let mut out = Vec::with_capacity(n as usize);
            for i in 0..n {
                let t = (self.fns.output_tensor)(self.interp, i);
                let shape = self.shape_of(t);
                let bytes = (self.fns.tensor_bytes)(t);
                let data = match (self.fns.tensor_kind)(t) {
                    KIND_F32 => {
                        let mut v = vec![0f32; bytes / 4];
                        if (self.fns.copy_to)(t, v.as_mut_ptr() as *mut c_void, bytes) != 0 {
                            bail!("could not read output {i}");
                        }
                        Data::F32(v)
                    }
                    KIND_I64 => {
                        let mut v = vec![0i64; bytes / 8];
                        if (self.fns.copy_to)(t, v.as_mut_ptr() as *mut c_void, bytes) != 0 {
                            bail!("could not read output {i}");
                        }
                        Data::I64(v)
                    }
                    KIND_I32 => {
                        let mut v = vec![0i32; bytes / 4];
                        if (self.fns.copy_to)(t, v.as_mut_ptr() as *mut c_void, bytes) != 0 {
                            bail!("could not read output {i}");
                        }
                        Data::I64(v.into_iter().map(|x| x as i64).collect())
                    }
                    other => bail!("output {i} is a kind of number we do not handle: {other}"),
                };
                out.push(Output { shape, data });
            }
            Ok(out)
        }
    }
}
