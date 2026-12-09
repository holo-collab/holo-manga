//! Runs ONNX models on the graphics card, any brand, through wgpu.
//!
//! A model is read once ([`Model::load`]): its convolution weights go to the card packed for
//! the card's programs, and each convolution takes along the activation that only it feeds.
//! Each set of input sizes gets a plan the first time it is seen ([`plan`]): the size of every
//! value in between, small shape arithmetic worked out on the processor, the card programs in
//! order, and which card memory holds each value (memory is reused as soon as a value has been
//! read for the last time). Running a plan is one batch of card work.

pub mod onnx;
mod plan;

use onnx::{Attr, Node, Tensor};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

static PAUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How many times the app was sent to the background (a run that straddles one may have been cut short).
static BACKGROUNDED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The phone app says it left the front (`true`) or came back (`false`). While paused, no work is
/// sent to the card: the system does not let a background app use it, and work sent anyway never
/// finishes. Work in flight when the app leaves is made again once it is back.
pub fn pause(on: bool) {
    if on {
        BACKGROUNDED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    PAUSED.store(on, std::sync::atomic::Ordering::SeqCst);
}

fn wait_foreground() {
    while PAUSED.load(std::sync::atomic::Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// The graphics card the models run on.
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub name: String,
    /// No real card: the processor stands in (slow).
    pub software: bool,
    /// The graphics system used: Vulkan, DirectX 12 or Metal.
    pub backend: String,
}

impl Gpu {
    /// One card for the whole program, started the first time it's asked for; every model
    /// shares it.
    pub fn shared() -> Result<&'static Gpu, String> {
        static GPU: std::sync::OnceLock<Result<Gpu, String>> = std::sync::OnceLock::new();
        GPU.get_or_init(Gpu::new).as_ref().map_err(|e| e.clone())
    }

    /// The strongest card on the computer. WGPU_BACKEND=vulkan|dx12|metal picks the graphics
    /// system, as it does for the app's drawing.
    pub fn new() -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no graphics card found: {e}"))?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("holo-infer"),
            required_features: wgpu::Features::empty(),
            required_limits: adapter.limits(),
            experimental_features: Default::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: Default::default(),
        }))
        .map_err(|e| format!("the graphics card wouldn't start: {e}"))?;
        // Errors outside a scope are logged rather than ending the program.
        device.on_uncaptured_error(std::sync::Arc::new(|e: wgpu::Error| log::warn!("graphics card: {e}")));
        Ok(Gpu { device, queue, name: info.name, software: info.device_type == wgpu::DeviceType::Cpu, backend: format!("{:?}", info.backend) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    None,
    Relu,
    PRelu,
    Clip(f32, f32),
    Sigmoid,
    HardSigmoid(f32, f32),
}

impl Act {
    fn code(self) -> (u32, f32, f32) {
        match self {
            Act::None => (0, 0.0, 0.0),
            Act::Relu => (1, 0.0, 0.0),
            Act::PRelu => (2, 0.0, 0.0),
            Act::Clip(lo, hi) => (3, lo, hi),
            Act::Sigmoid => (4, 0.0, 0.0),
            Act::HardSigmoid(a, b) => (5, a, b),
        }
    }
}

/// A number tensor known on the processor: a stored weight, or shape arithmetic.
#[derive(Clone, Debug)]
struct Host {
    dims: Vec<usize>,
    data: Vec<f32>,
    int: bool,
}

/// One step of the model, with its values numbered.
struct Step {
    node: Node,
    ins: Vec<Option<usize>>,
    outs: Vec<usize>,
}

/// A convolution's weights, packed for the card when the model is read.
struct ConvPrep {
    w: wgpu::Buffer,
    b: wgpu::Buffer,
    slope: Option<wgpu::Buffer>,
    act: Act,
    /// Where the answer goes: the convolution's own output, or its activation's.
    out: usize,
    cin_g: usize,
    cout: usize,
    k: [usize; 2],
    group: usize,
    /// Weights four output channels to a vec4 (else one at a time, in the file's order).
    vec4: bool,
    /// 1x1 filters without groups also as a plain [cout][cin] matrix, for the matrix program.
    plain: Option<wgpu::Buffer>,
}

/// The card programs: one module per file.
const CONV: usize = 0;
const TILED: usize = 1;
const OPS: usize = 2;
const RGBA_IN: usize = 3;
const RGBA_OUT: usize = 4;

type Key = (Vec<Vec<usize>>, bool);

/// Card memory the kept plans of one model may hold.
const PLAN_BUDGET: u64 = 512 << 20;

/// Numbers with their shape.
pub type Tensors = Vec<(Vec<f32>, Vec<usize>)>;

/// One of a model's answers.
pub struct Answer {
    pub data: Vec<f32>,
    pub shape: Vec<usize>,
    /// The model gives whole numbers here (stored as decimals, exact below 2^24).
    pub int: bool,
}

pub struct Model {
    device: wgpu::Device,
    queue: wgpu::Queue,
    steps: Vec<Step>,
    names: Vec<String>,
    consts: Vec<Option<Arc<Host>>>,
    /// Big stored weights live only on the card (in `stored`): their shape and whole-number kind.
    big: Vec<Option<(Vec<usize>, bool)>>,
    inputs: Vec<usize>,
    outputs: Vec<usize>,
    convs: HashMap<usize, ConvPrep>,
    /// The fast convolution is used (not on DirectX 12, whose old shader compiler takes
    /// over half a minute on it).
    fast_conv: bool,
    dummy: wgpu::Buffer,
    modules: Vec<wgpu::ShaderModule>,
    pipes: Mutex<HashMap<String, wgpu::ComputePipeline>>,
    /// Stored weights sent to the card the first time a plan needs them.
    stored: Mutex<HashMap<usize, wgpu::Buffer>>,
    /// Each plan with when it was last used.
    plans: HashMap<Key, (plan::Plan, u64)>,
    tick: u64,
}

impl Model {
    /// Reads a model file and sends its convolution weights to the card.
    pub fn load(gpu: &Gpu, bytes: &[u8]) -> Result<Model, String> {
        let g = onnx::parse(bytes)?;
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = |label: &str, src: &str| device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(src.into()) });
        let modules = vec![
            module("conv", include_str!("shaders/conv.wgsl")),
            module("conv_tiled", include_str!("shaders/conv_tiled.wgsl")),
            module("ops", include_str!("shaders/ops.wgsl")),
            module("rgba_in", include_str!("shaders/rgba_in.wgsl")),
            module("rgba_out", include_str!("shaders/rgba_out.wgsl")),
        ];
        if let Some(e) = pollster::block_on(validation.pop()) {
            return Err(format!("the card can't read the programs: {e}"));
        }
        let dummy = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let mut m = Model {
            device,
            queue,
            steps: vec![],
            names: vec![],
            consts: vec![],
            big: vec![],
            inputs: vec![],
            outputs: vec![],
            convs: HashMap::new(),
            fast_conv: gpu.backend != "Dx12",
            dummy,
            modules,
            pipes: Mutex::new(HashMap::new()),
            stored: Mutex::new(HashMap::new()),
            plans: HashMap::new(),
            tick: 0,
        };
        m.read(g)?;
        Ok(m)
    }

    /// The model's input names, in the order [`Model::run_many`] takes them.
    pub fn input_names(&self) -> Vec<&str> {
        self.inputs.iter().map(|&v| self.names[v].as_str()).collect()
    }

    fn value(&mut self, name: &str) -> usize {
        match self.names.iter().position(|n| n == name) {
            Some(i) => i,
            None => {
                self.names.push(name.to_string());
                self.consts.push(None);
                self.big.push(None);
                self.names.len() - 1
            }
        }
    }

    fn upload(&self, data: &[f32]) -> wgpu::Buffer {
        let data = if data.is_empty() { &[0.0f32; 4][..] } else { data };
        self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(data), usage: wgpu::BufferUsages::STORAGE })
    }

    /// Numbers the values, keeps the stored ones on the processor, and prepares the
    /// convolutions (each joined with the activation that only it feeds).
    fn read(&mut self, g: onnx::Graph) -> Result<(), String> {
        let mut consts: HashMap<String, Tensor> = g.weights;
        let mut nodes = vec![];
        for n in g.nodes {
            if n.op == "Constant" {
                let t = match (n.attrs.get("value"), n.attrs.get("value_float"), n.attrs.get("value_int"), n.attrs.get("value_floats"), n.attrs.get("value_ints")) {
                    (Some(Attr::Tensor(t)), ..) => t.clone(),
                    (_, Some(Attr::Float(v)), ..) => Tensor { dims: vec![], data: vec![*v], int: false },
                    (_, _, Some(Attr::Int(v)), ..) => Tensor { dims: vec![], data: vec![*v as f32], int: true },
                    (_, _, _, Some(Attr::Floats(v)), _) => Tensor { dims: vec![v.len() as i64], data: v.clone(), int: false },
                    (.., Some(Attr::Ints(v))) => Tensor { dims: vec![v.len() as i64], data: v.iter().map(|&x| x as f32).collect(), int: true },
                    _ => return Err(format!("{}: a constant of a kind that isn't supported", n.name)),
                };
                consts.insert(n.outputs[0].clone(), t);
            } else {
                nodes.push(n);
            }
        }
        for name in &g.inputs {
            let v = self.value(name);
            self.inputs.push(v);
        }
        for (name, t) in &consts {
            let v = self.value(name);
            self.consts[v] = Some(Arc::new(Host { dims: t.dims.iter().map(|&d| d as usize).collect(), data: t.data.clone(), int: t.int }));
        }
        let uses = |name: &str| nodes.iter().filter(|n| n.inputs.iter().any(|i| i == name)).count() + usize::from(g.outputs.iter().any(|o| o == name));
        let mut skip = vec![false; nodes.len()];
        let mut fused_out: HashMap<usize, String> = HashMap::new();
        let mut preps: Vec<(usize, Act, Option<Vec<f32>>)> = vec![];
        for (i, n) in nodes.iter().enumerate() {
            if n.op != "Conv" || skip[i] {
                continue;
            }
            let out = &n.outputs[0];
            let next = if uses(out) == 1
                && let Some((j, next)) = nodes.iter().enumerate().skip(i + 1).find(|(_, m)| m.inputs.first() == Some(out))
                && let Some(a) = activation(next, &consts)?
            {
                Some((j, next, a))
            } else {
                None
            };
            match next {
                // A PRelu's slopes ride along only when they're stored.
                Some((j, next, a)) if a != Act::PRelu || next.inputs.get(1).is_some_and(|s| consts.contains_key(s)) => {
                    let slope = (a == Act::PRelu).then(|| consts[&next.inputs[1]].data.clone());
                    skip[j] = true;
                    fused_out.insert(i, next.outputs[0].clone());
                    preps.push((i, a, slope));
                }
                _ => preps.push((i, Act::None, None)),
            }
        }
        for (k, n) in nodes.iter().enumerate() {
            if skip[k] {
                continue;
            }
            let ins = n.inputs.iter().map(|s| if s.is_empty() { None } else { Some(self.value(s)) }).collect();
            let outs = match fused_out.get(&k) {
                Some(o) => vec![self.value(o)],
                None => n.outputs.iter().enumerate().map(|(j, s)| if s.is_empty() { self.value(&format!("{}#unused{j}", n.name)) } else { self.value(s) }).collect(),
            };
            if let Some((_, act, slope)) = preps.iter().find(|p| p.0 == k) {
                let prep = self.prepare_conv(n, &consts, *act, slope.as_deref(), outs[0])?;
                let at = self.steps.len();
                self.convs.insert(at, prep);
            }
            self.steps.push(Step { node: n.clone(), ins, outs });
        }
        for name in &g.outputs {
            let v = self.value(name);
            self.outputs.push(v);
        }
        // Only shape arithmetic needs numbers on the processor. Big weights go to the card
        // now (or nowhere, when only a convolution reads them, already packed) and their
        // processor copy is dropped.
        let mut stored = self.stored.lock().unwrap();
        for v in 0..self.consts.len() {
            let Some(h) = self.consts[v].clone() else { continue };
            if h.data.len() <= 4096 {
                continue;
            }
            let conv_only = self.steps.iter().all(|s| !s.ins.contains(&Some(v)) || (s.node.op == "Conv" && s.ins.first() != Some(&Some(v))));
            if !conv_only {
                stored.insert(v, self.upload(&h.data));
            }
            self.big[v] = Some((h.dims.clone(), h.int));
            self.consts[v] = None;
        }
        drop(stored);
        Ok(())
    }

    fn prepare_conv(&self, n: &Node, consts: &HashMap<String, Tensor>, act: Act, slope: Option<&[f32]>, out: usize) -> Result<ConvPrep, String> {
        let w = n.inputs.get(1).and_then(|s| consts.get(s)).ok_or(format!("{}: the filter weights must be stored in the model", n.name))?;
        let [cout, cin_g, kh, kw] = match w.dims.as_slice() {
            [a, b, c, d] => [*a as usize, *b as usize, *c as usize, *d as usize],
            d => return Err(format!("{}: filter weights of shape {d:?} (only pictures are supported)", n.name)),
        };
        let group = n.int("group", 1) as usize;
        let cout_g = cout / group;
        let vec4 = group == 1 || cout_g.is_multiple_of(4);
        let cout4 = cout.div_ceil(4);
        let wt = if vec4 {
            // [cout4][cin_g][kh][kw][4 outputs].
            let mut wt = vec![0f32; cout4 * cin_g * kh * kw * 4];
            for o in 0..cout {
                for c in 0..cin_g {
                    for k in 0..kh * kw {
                        wt[(((o / 4) * cin_g + c) * kh * kw + k) * 4 + o % 4] = w.data[(o * cin_g + c) * kh * kw + k];
                    }
                }
            }
            wt
        } else {
            let mut wt = w.data.clone();
            wt.resize(wt.len().div_ceil(4) * 4, 0.0);
            wt
        };
        let mut bias = vec![0f32; cout4 * 4];
        if let Some(b) = n.inputs.get(2).filter(|s| !s.is_empty()) {
            bias[..cout].copy_from_slice(&consts.get(b).ok_or(format!("{}: the bias must be stored in the model", n.name))?.data);
        }
        let slope = slope.map(|s| {
            let mut padded = vec![0f32; cout4 * 4];
            if s.len() == 1 {
                padded[..cout].fill(s[0]);
            } else {
                padded[..cout].copy_from_slice(&s[..cout]);
            }
            self.upload(&padded)
        });
        let plain = (kh == 1 && kw == 1 && group == 1).then(|| self.upload(&w.data));
        Ok(ConvPrep { w: self.upload(&wt), b: self.upload(&bias), slope, act, out, cin_g, cout, k: [kh, kw], group, vec4, plain })
    }

    /// A card program, built the first time it's needed.
    fn pipe(&self, module: usize, entry: &str, constants: &[(&str, f64)]) -> wgpu::ComputePipeline {
        let key = format!("{module}/{entry}/{constants:?}");
        let mut pipes = self.pipes.lock().unwrap();
        if let Some(p) = pipes.get(&key) {
            return p.clone();
        }
        let started = std::time::Instant::now();
        let p = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: None,
            module: &self.modules[module],
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
            cache: None,
        });
        if std::env::var_os("HOLO_INFER_TIMING").is_some() {
            eprintln!("built {key} in {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
        }
        pipes.insert(key, p.clone());
        p
    }

    /// Runs a picture model (one input, one output, both pictures) on one picture given as
    /// channels x height x width numbers.
    pub fn run(&mut self, input: &[f32], shape: [usize; 3]) -> Result<(Vec<f32>, [usize; 3]), String> {
        let [c, h, w] = shape;
        let mut out = self.run_many(&[(input, &[1, c, h, w])])?;
        match (out.pop(), out.is_empty()) {
            (Some((data, s)), true) => match s.as_slice() {
                [1, c, h, w] => Ok((data, [*c, *h, *w])),
                s => Err(format!("the answer has shape {s:?}, not one picture")),
            },
            _ => Err("the model doesn't give one answer".into()),
        }
    }

    /// Runs the model on its inputs (numbers and their shape, in the order of
    /// [`Model::input_names`]); gives each output's numbers and shape.
    pub fn run_many(&mut self, inputs: &[(&[f32], &[usize])]) -> Result<Tensors, String> {
        Ok(self.run_answers(inputs)?.into_iter().map(|a| (a.data, a.shape)).collect())
    }

    /// As [`Model::run_many`], also saying which outputs hold whole numbers.
    pub fn run_answers(&mut self, inputs: &[(&[f32], &[usize])]) -> Result<Vec<Answer>, String> {
        if inputs.len() != self.inputs.len() {
            return Err(format!("the model takes {} inputs, not {}", self.inputs.len(), inputs.len()));
        }
        for (data, shape) in inputs {
            if data.len() != shape.iter().product::<usize>() {
                return Err(format!("{} numbers for shape {shape:?}", data.len()));
            }
        }
        let key = (inputs.iter().map(|(_, s)| s.to_vec()).collect(), false);
        let bytes: Vec<&[u8]> = inputs.iter().map(|(d, _)| bytemuck::cast_slice::<f32, u8>(d)).collect();
        let outs = self.go(&key, &bytes)?;
        let plan = &self.plans[&key].0;
        Ok(outs.into_iter().zip(&plan.outputs).map(|(b, o)| Answer { data: bytemuck::cast_slice::<u8, f32>(&b).to_vec(), shape: o.shape.clone(), int: o.int }).collect())
    }

    /// Runs a model that takes and gives three-channel pictures on 8-bit RGBA pixels; the
    /// card does the converting, so only bytes cross over. The alpha that comes back is opaque.
    pub fn run_rgba(&mut self, rgba: &[u8], w: usize, h: usize) -> Result<(Vec<u8>, usize, usize), String> {
        if rgba.len() != w * h * 4 {
            return Err(format!("{} bytes for {w}x{h}", rgba.len()));
        }
        let key = (vec![vec![1, 3, h, w]], true);
        let mut out = self.go(&key, &[rgba])?;
        let [_, _, oh, ow] = self.plans[&key].0.outputs[0].shape[..] else { return Err("the answer isn't a picture".into()) };
        Ok((out.remove(0), ow, oh))
    }

    /// Plans if needed, puts the inputs in, runs, and reads each answer's bytes back.
    fn go(&mut self, key: &Key, inputs: &[&[u8]]) -> Result<Vec<Vec<u8>>, String> {
        self.tick += 1;
        if !self.plans.contains_key(key) {
            // Each plan holds card memory. Inputs come in a few sizes (lines of text in steps
            // of 64 pixels), so up to eight are kept within a memory budget, the one used
            // longest ago going first.
            while self.plans.len() >= 8 || (!self.plans.is_empty() && self.plans.values().map(|p| p.0.bytes).sum::<u64>() > PLAN_BUDGET) {
                let oldest = self.plans.iter().min_by_key(|(_, p)| p.1).map(|(k, _)| k.clone()).unwrap();
                self.plans.remove(&oldest);
            }
            let internal = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
            let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let plan = plan::plan(self, &key.0, key.1);
            let e = pollster::block_on(validation.pop()).or(pollster::block_on(memory.pop())).or(pollster::block_on(internal.pop()));
            if let Some(e) = e {
                return Err(format!("the card couldn't prepare inputs of size {:?}: {e}", key.0));
            }
            self.plans.insert(key.clone(), (plan?, 0));
        }
        let tick = self.tick;
        let plan = &mut self.plans.get_mut(key).unwrap();
        plan.1 = tick;
        // On a phone the card is not the app's while it is in the background: work waits there, and
        // a run the system cut short by the app leaving the front is made again when it is back.
        let mut again = 0;
        loop {
            let seen = BACKGROUNDED.load(std::sync::atomic::Ordering::SeqCst);
            wait_foreground();
            match self.go_once(key, inputs) {
                Err(_) if again < 5 && BACKGROUNDED.load(std::sync::atomic::Ordering::SeqCst) != seen => {
                    again += 1;
                    wait_foreground();
                }
                r => return r,
            }
        }
    }

    /// One run of the plan: the inputs in, the card's work, the answers read back.
    fn go_once(&self, key: &Key, inputs: &[&[u8]]) -> Result<Vec<Vec<u8>>, String> {
        let plan = &self.plans[key].0;
        for (buf, data) in plan.inputs.iter().zip(inputs) {
            self.queue.write_buffer(buf, 0, data);
        }
        if std::env::var_os("HOLO_INFER_PROFILE").is_some() {
            self.profile(key);
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for s in &plan.steps {
                pass.set_pipeline(&s.pipe);
                pass.set_bind_group(0, &s.bind, &[]);
                pass.dispatch_workgroups(s.groups[0], s.groups[1], s.groups[2]);
            }
        }
        for o in &plan.outputs {
            enc.copy_buffer_to_buffer(&o.from, 0, &plan.staging, o.at, o.bytes);
        }
        self.queue.submit([enc.finish()]);
        let slice = plan.staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the graphics card stopped: {e}"))?;
        rx.recv().map_err(|e| e.to_string())?.map_err(|e| format!("couldn't read the answer back: {e}"))?;
        let view = slice.get_mapped_range().map_err(|e| format!("couldn't read the answer back: {e:?}"))?;
        let out = plan.outputs.iter().map(|o| view[o.at as usize..(o.at + o.bytes) as usize].to_vec()).collect();
        drop(view);
        plan.staging.unmap();
        Ok(out)
    }

    /// Runs each step on its own and prints where the time goes, by program.
    fn profile(&self, key: &Key) {
        let plan = &self.plans[key].0;
        let mut by: HashMap<&str, (f64, usize)> = HashMap::new();
        for s in &plan.steps {
            let t = std::time::Instant::now();
            let mut enc = self.device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&s.pipe);
                pass.set_bind_group(0, &s.bind, &[]);
                pass.dispatch_workgroups(s.groups[0], s.groups[1], s.groups[2]);
            }
            self.queue.submit([enc.finish()]);
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            let e = by.entry(&s.entry).or_default();
            e.0 += t.elapsed().as_secs_f64() * 1e3;
            e.1 += 1;
        }
        let mut v: Vec<_> = by.into_iter().collect();
        v.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
        for (name, (ms, n)) in v {
            eprintln!("{name:20} {n:4} steps {ms:8.2} ms");
        }
    }

    /// Forgets the plans (their card memory) but keeps the weights.
    pub fn trim(&mut self) {
        self.plans.clear();
    }
}

/// An activation step, if `n` is one this engine joins onto a convolution.
fn activation(n: &Node, consts: &HashMap<String, Tensor>) -> Result<Option<Act>, String> {
    Ok(match n.op.as_str() {
        "Relu" => Some(Act::Relu),
        "PRelu" => Some(Act::PRelu),
        "Sigmoid" => Some(Act::Sigmoid),
        "HardSigmoid" => Some(Act::HardSigmoid(n.float("alpha").unwrap_or(0.2), n.float("beta").unwrap_or(0.5))),
        "Clip" => {
            let bound = |k: usize, attr: &str, default: f32| -> Result<Option<f32>, String> {
                match n.inputs.get(k).filter(|s| !s.is_empty()) {
                    Some(name) => Ok(consts.get(name).and_then(|t| t.data.first().copied())),
                    None => Ok(Some(n.float(attr).unwrap_or(default))),
                }
            };
            match (bound(1, "min", f32::MIN)?, bound(2, "max", f32::MAX)?) {
                (Some(lo), Some(hi)) => Some(Act::Clip(lo, hi)),
                _ => None,
            }
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests;
