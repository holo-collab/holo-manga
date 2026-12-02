//! Runs small ONNX image models on the graphics card, any brand, through wgpu.
//!
//! A model is read once ([`Model::load`]): its weights go to the card and its steps become a
//! list of card programs. Each picture size gets a plan the first time it is seen: the size
//! of every value in between, and which card memory holds it (memory is reused as soon as a
//! value has been read for the last time). Running a plan is one batch of card work.

pub mod onnx;

use onnx::{Attr, Graph, Node, Tensor};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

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
}

impl Act {
    fn code(self) -> (u32, f32, f32) {
        match self {
            Act::None => (0, 0.0, 0.0),
            Act::Relu => (1, 0.0, 0.0),
            Act::PRelu => (2, 0.0, 0.0),
            Act::Clip(lo, hi) => (3, lo, hi),
        }
    }
}

/// One step, independent of the picture size. Values are numbered.
enum Op {
    Conv { x: usize, y: usize, w: wgpu::Buffer, b: wgpu::Buffer, slope: Option<wgpu::Buffer>, cin: usize, cout: usize, k: [usize; 2], pads: [usize; 4], group: usize, act: Act },
    Act { x: usize, y: usize, act: Act, slope: Option<wgpu::Buffer> },
    DepthToSpace { x: usize, y: usize, b: usize, dcr: bool },
    Resize { x: usize, y: usize, s: usize },
    Add { a: usize, b: usize, y: usize },
    Concat { xs: Vec<usize>, y: usize },
}

/// A size-specific plan: card memory for each value and the prepared programs.
struct Plan {
    shapes: Vec<[usize; 3]>,
    steps: Vec<Step>,
    slots: Vec<usize>,
    buffers: Vec<wgpu::Buffer>,
    staging: wgpu::Buffer,
    /// For pictures in and out as 8-bit RGBA: where they're put and taken from.
    rgba: Option<(wgpu::Buffer, wgpu::Buffer)>,
}

struct Step {
    pipeline: usize,
    bind: wgpu::BindGroup,
    groups: [u32; 3],
}

pub struct Model {
    device: wgpu::Device,
    queue: wgpu::Queue,
    ops: Vec<Op>,
    names: Vec<String>,
    input: usize,
    output: usize,
    pipelines: Vec<wgpu::ComputePipeline>,
    /// The fast convolution was built (not on DirectX 12, whose old shader compiler takes
    /// over half a minute on it).
    fast_conv: bool,
    dummy: wgpu::Buffer,
    plans: HashMap<([usize; 3], bool), Plan>,
}

const CONV: usize = 0;
const D2S: usize = 1;
const RESIZE: usize = 2;
const ADD: usize = 3;
const COPY: usize = 4;
const ACT: usize = 5;
const CONV3: usize = 6;
const CONV1: usize = 7;
const RGBA_IN: usize = 8;
const RGBA_OUT: usize = 9;

impl Model {
    /// Reads a model file and sends its weights to the card.
    pub fn load(gpu: &Gpu, bytes: &[u8]) -> Result<Model, String> {
        let g = onnx::parse(bytes)?;
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        // A program the card's compiler refuses becomes an error here, not a crash.
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let conv = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("conv"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/conv.wgsl").into()) });
        let fast_conv = gpu.backend != "Dx12";
        let tiled = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("conv_tiled"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/conv_tiled.wgsl").into()) });
        let rgba_in = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("rgba_in"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/rgba_in.wgsl").into()) });
        let rgba_out = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("rgba_out"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/rgba_out.wgsl").into()) });
        let misc = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("misc"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/misc.wgsl").into()) });
        let pipe_with = |m: &wgpu::ShaderModule, entry: &str, constants: &[(&str, f64)]| {
            let _t = Timed(entry.to_string(), std::time::Instant::now());
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: m,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                cache: None,
            })
        };
        let pipe = |m: &wgpu::ShaderModule, entry: &str| pipe_with(m, entry, &[]);
        let pipelines = vec![
            pipe(&conv, "main"), pipe(&misc, "depth_to_space"), pipe(&misc, "resize_nearest"), pipe(&misc, "add"), pipe(&misc, "copy"), pipe(&misc, "act"),
            // On DirectX 12 the plain program stands in for the fast one.
            if fast_conv { pipe_with(&tiled, "main", &[("KH", 3.0), ("KW", 3.0)]) } else { pipe(&conv, "main") },
            if fast_conv { pipe_with(&tiled, "main", &[("KH", 1.0), ("KW", 1.0)]) } else { pipe(&conv, "main") },
            pipe(&rgba_in, "main"),
            pipe(&rgba_out, "main"),
        ];
        if let Some(e) = pollster::block_on(validation.pop()).or(pollster::block_on(internal.pop())) {
            return Err(format!("the card can't build the programs: {e}"));
        }
        let dummy = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let mut m = Model { device, queue, ops: vec![], names: vec![], input: 0, output: 0, pipelines, fast_conv, dummy, plans: HashMap::new() };
        m.lower(&g)?;
        Ok(m)
    }

    fn value(&mut self, name: &str) -> usize {
        match self.names.iter().position(|n| n == name) {
            Some(i) => i,
            None => {
                self.names.push(name.to_string());
                self.names.len() - 1
            }
        }
    }

    fn upload(&self, data: &[f32]) -> wgpu::Buffer {
        let data = if data.is_empty() { &[0.0f32; 4][..] } else { data };
        self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(data), usage: wgpu::BufferUsages::STORAGE })
    }

    /// Turns the model's steps into card steps, joining each convolution with the
    /// activation that only it feeds.
    fn lower(&mut self, g: &Graph) -> Result<(), String> {
        let [input] = g.inputs.as_slice() else { return Err(format!("models with {} inputs aren't supported", g.inputs.len())) };
        let [output] = g.outputs.as_slice() else { return Err(format!("models with {} outputs aren't supported", g.outputs.len())) };
        let mut consts: HashMap<String, Tensor> = g.weights.clone();
        for n in g.nodes.iter().filter(|n| n.op == "Constant") {
            if let Some(Attr::Tensor(t)) = n.attrs.get("value") {
                consts.insert(n.outputs[0].clone(), t.clone());
            } else if let Some(v) = n.float("value_float") {
                consts.insert(n.outputs[0].clone(), Tensor { dims: vec![], data: vec![v] });
            }
        }
        let uses = |name: &str| g.nodes.iter().filter(|n| n.inputs.iter().any(|i| i == name)).count() + usize::from(name == output);
        self.input = self.value(input);
        let mut skip = vec![false; g.nodes.len()];
        for (i, n) in g.nodes.iter().enumerate() {
            if skip[i] || n.op == "Constant" {
                continue;
            }
            let get = |k: usize| -> Result<&Tensor, String> { n.inputs.get(k).and_then(|name| consts.get(name)).ok_or(format!("{}: input {k} must be stored in the model", n.name)) };
            match n.op.as_str() {
                "Conv" => {
                    let w = get(1)?;
                    let [cout, cin_g, kh, kw] = dims4(&w.dims, &n.name)?;
                    let group = n.int("group", 1) as usize;
                    if n.ints("strides").is_some_and(|s| s.iter().any(|&v| v != 1)) || n.ints("dilations").is_some_and(|s| s.iter().any(|&v| v != 1)) {
                        return Err(format!("{}: only stride 1 and dilation 1 are supported", n.name));
                    }
                    let cout_g = cout / group;
                    if group > 1 && cout_g % 4 != 0 {
                        return Err(format!("{}: groups of {cout_g} outputs aren't supported", n.name));
                    }
                    let pads = match n.ints("pads") {
                        Some([t, l, b, r]) => [*t as usize, *l as usize, *b as usize, *r as usize],
                        None => [0; 4],
                        Some(p) => return Err(format!("{}: pads {p:?}", n.name)),
                    };
                    let cout4 = cout.div_ceil(4);
                    // Weights as [cout4][cin_g][kh][kw][4 outputs].
                    let mut wt = vec![0f32; cout4 * cin_g * kh * kw * 4];
                    for o in 0..cout {
                        for c in 0..cin_g {
                            for k in 0..kh * kw {
                                wt[(((o / 4) * cin_g + c) * kh * kw + k) * 4 + o % 4] = w.data[(o * cin_g + c) * kh * kw + k];
                            }
                        }
                    }
                    let mut bias = vec![0f32; cout4 * 4];
                    if n.inputs.len() > 2 && !n.inputs[2].is_empty() {
                        bias[..cout].copy_from_slice(&get(2)?.data);
                    }
                    // The activation that only this step feeds rides along.
                    let mut out = n.outputs[0].clone();
                    let (mut act, mut slope) = (Act::None, None);
                    if uses(&out) == 1
                        && let Some((j, next)) = g.nodes.iter().enumerate().skip(i + 1).find(|(_, m)| m.inputs.first() == Some(&out))
                        && let Some(a) = activation(next, &consts)?
                    {
                        act = a;
                        if a == Act::PRelu {
                            let s = consts.get(&next.inputs[1]).ok_or(format!("{}: slope must be stored", next.name))?;
                            let mut padded = vec![0f32; cout4 * 4];
                            if s.data.len() == 1 {
                                padded[..cout].fill(s.data[0]);
                            } else {
                                padded[..cout].copy_from_slice(&s.data);
                            }
                            slope = Some(self.upload(&padded));
                        }
                        skip[j] = true;
                        out = next.outputs[0].clone();
                    }
                    let (x, y) = (self.value(&n.inputs[0]), self.value(&out));
                    let (w, b) = (self.upload(&wt), self.upload(&bias));
                    self.ops.push(Op::Conv { x, y, w, b, slope, cin: cin_g * group, cout, k: [kh, kw], pads, group, act });
                }
                "Relu" | "PRelu" | "Clip" => {
                    let act = activation(n, &consts)?.ok_or(format!("{}: unsupported activation", n.name))?;
                    let slope = if act == Act::PRelu { Some(self.upload(&get(1)?.data)) } else { None };
                    let (x, y) = (self.value(&n.inputs[0]), self.value(&n.outputs[0]));
                    self.ops.push(Op::Act { x, y, act, slope });
                }
                "DepthToSpace" => {
                    let b = n.int("blocksize", 0) as usize;
                    let dcr = n.text("mode").as_deref() != Some("CRD");
                    let (x, y) = (self.value(&n.inputs[0]), self.value(&n.outputs[0]));
                    self.ops.push(Op::DepthToSpace { x, y, b, dcr });
                }
                "Resize" | "Upsample" => {
                    if n.text("mode").as_deref().unwrap_or("nearest") != "nearest" {
                        return Err(format!("{}: only nearest-neighbour enlarging is supported", n.name));
                    }
                    let scales = n.inputs.get(if n.op == "Upsample" { 1 } else { 2 }).and_then(|s| consts.get(s)).ok_or(format!("{}: scales must be stored", n.name))?;
                    let s = match scales.data.as_slice() {
                        [1.0, 1.0, a, b] if a == b && a.fract() == 0.0 && *a >= 1.0 => *a as usize,
                        d => return Err(format!("{}: scales {d:?} aren't supported", n.name)),
                    };
                    let (x, y) = (self.value(&n.inputs[0]), self.value(&n.outputs[0]));
                    self.ops.push(Op::Resize { x, y, s });
                }
                "Add" => {
                    let (a, b, y) = (self.value(&n.inputs[0]), self.value(&n.inputs[1]), self.value(&n.outputs[0]));
                    self.ops.push(Op::Add { a, b, y });
                }
                "Concat" => {
                    if n.int("axis", 0) != 1 {
                        return Err(format!("{}: joining along axis {} isn't supported", n.name, n.int("axis", 0)));
                    }
                    let xs = n.inputs.iter().map(|i| self.value(i)).collect();
                    let y = self.value(&n.outputs[0]);
                    self.ops.push(Op::Concat { xs, y });
                }
                "Identity" => {
                    let (x, y) = (self.value(&n.inputs[0]), self.value(&n.outputs[0]));
                    self.ops.push(Op::Act { x, y, act: Act::None, slope: None });
                }
                other => return Err(format!("{}: the step {other} isn't supported yet", n.name)),
            }
        }
        self.output = self.value(output);
        Ok(())
    }

    /// Runs the model on one picture given as channels x height x width numbers.
    pub fn run(&mut self, input: &[f32], shape: [usize; 3]) -> Result<(Vec<f32>, [usize; 3]), String> {
        if input.len() != shape.iter().product::<usize>() {
            return Err(format!("{} numbers for shape {shape:?}", input.len()));
        }
        let bytes = self.go((shape, false), bytemuck::cast_slice(input))?;
        let out = bytemuck::cast_slice::<u8, f32>(&bytes).to_vec();
        Ok((out, self.plans[&(shape, false)].shapes[self.output]))
    }

    /// Runs a model that takes and gives three-channel pictures on 8-bit RGBA pixels; the
    /// card does the converting, so only bytes cross over. The alpha that comes back is opaque.
    pub fn run_rgba(&mut self, rgba: &[u8], w: usize, h: usize) -> Result<(Vec<u8>, usize, usize), String> {
        if rgba.len() != w * h * 4 {
            return Err(format!("{} bytes for {w}x{h}", rgba.len()));
        }
        let key = ([3, h, w], true);
        let out = self.go(key, rgba)?;
        let [_, oh, ow] = self.plans[&key].shapes[self.output];
        Ok((out, ow, oh))
    }

    /// Plans if needed, puts `input` in, runs, and reads the answer's bytes back.
    fn go(&mut self, key: ([usize; 3], bool), input: &[u8]) -> Result<Vec<u8>, String> {
        if !self.plans.contains_key(&key) {
            // Each plan holds card memory; pages come in a few sizes, so two are kept.
            if self.plans.len() >= 2 {
                self.plans.clear();
            }
            let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let plan = self.plan(key.0, key.1);
            if let Some(e) = pollster::block_on(validation.pop()).or(pollster::block_on(memory.pop())) {
                return Err(format!("the card couldn't prepare a {:?} picture: {e}", key.0));
            }
            self.plans.insert(key, plan?);
        }
        let plan = &self.plans[&key];
        let (into, from) = match &plan.rgba {
            Some((i, o)) => (i, o),
            None => (&plan.buffers[plan.slots[self.input]], &plan.buffers[plan.slots[self.output]]),
        };
        self.queue.write_buffer(into, 0, input);
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for s in &plan.steps {
                pass.set_pipeline(&self.pipelines[s.pipeline]);
                pass.set_bind_group(0, &s.bind, &[]);
                pass.dispatch_workgroups(s.groups[0], s.groups[1], s.groups[2]);
            }
        }
        let bytes = plan.staging.size();
        enc.copy_buffer_to_buffer(from, 0, &plan.staging, 0, bytes);
        self.queue.submit([enc.finish()]);
        let slice = plan.staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the graphics card stopped: {e}"))?;
        rx.recv().map_err(|e| e.to_string())?.map_err(|e| format!("couldn't read the answer back: {e}"))?;
        let view = slice.get_mapped_range().map_err(|e| format!("couldn't read the answer back: {e:?}"))?;
        let out = view.to_vec();
        drop(view);
        plan.staging.unmap();
        Ok(out)
    }

    /// Forgets the plans (their card memory) but keeps the weights.
    pub fn trim(&mut self) {
        self.plans.clear();
    }

    fn plan(&self, shape: [usize; 3], rgba: bool) -> Result<Plan, String> {
        let n = self.names.len();
        let mut shapes = vec![[0usize; 3]; n];
        shapes[self.input] = shape;
        let inputs_of = |op: &Op| -> Vec<usize> {
            match op {
                Op::Conv { x, .. } | Op::Act { x, .. } | Op::DepthToSpace { x, .. } | Op::Resize { x, .. } => vec![*x],
                Op::Add { a, b, .. } => vec![*a, *b],
                Op::Concat { xs, .. } => xs.clone(),
            }
        };
        let output_of = |op: &Op| match op {
            Op::Conv { y, .. } | Op::Act { y, .. } | Op::DepthToSpace { y, .. } | Op::Resize { y, .. } | Op::Add { y, .. } | Op::Concat { y, .. } => *y,
        };
        // Sizes.
        for op in &self.ops {
            let s = |v: usize| shapes[v];
            let out = match op {
                Op::Conv { x, cin, cout, k, pads, .. } => {
                    let [c, h, w] = s(*x);
                    if c != *cin {
                        return Err(format!("a step expects {cin} channels and gets {c}"));
                    }
                    let oh = (h + pads[0] + pads[2]).checked_sub(k[0] - 1).ok_or("the picture is smaller than a filter")?;
                    let ow = (w + pads[1] + pads[3]).checked_sub(k[1] - 1).ok_or("the picture is smaller than a filter")?;
                    [*cout, oh, ow]
                }
                Op::Act { x, .. } => s(*x),
                Op::DepthToSpace { x, b, .. } => {
                    let [c, h, w] = s(*x);
                    if c % (b * b) != 0 {
                        return Err(format!("{c} channels don't split into {b}x{b} blocks"));
                    }
                    [c / (b * b), h * b, w * b]
                }
                Op::Resize { x, s: k, .. } => {
                    let [c, h, w] = s(*x);
                    [c, h * k, w * k]
                }
                Op::Add { a, b, .. } => {
                    if s(*a) != s(*b) {
                        return Err(format!("adding {:?} to {:?}", s(*a), s(*b)));
                    }
                    s(*a)
                }
                Op::Concat { xs, .. } => {
                    let [_, h, w] = s(xs[0]);
                    if xs.iter().any(|&v| s(v)[1..] != [h, w]) {
                        return Err("joining pictures of different sizes".into());
                    }
                    [xs.iter().map(|&v| s(v)[0]).sum(), h, w]
                }
            };
            shapes[output_of(op)] = out;
        }
        // Memory: each value gets a slot; a slot is free again after its value's last read.
        let mut last = vec![0usize; n];
        for (i, op) in self.ops.iter().enumerate() {
            for v in inputs_of(op) {
                last[v] = i;
            }
        }
        last[self.output] = usize::MAX;
        last[self.input] = last[self.input].max(0);
        let mut slots = vec![usize::MAX; n];
        let mut sizes: Vec<usize> = vec![];
        let mut free: Vec<usize> = vec![];
        let take = |bytes: usize, free: &mut Vec<usize>, sizes: &mut Vec<usize>| -> usize {
            // The smallest free slot that's big enough, else a new one.
            if let Some(k) = free.iter().enumerate().filter(|(_, s)| sizes[**s] >= bytes).min_by_key(|(_, s)| sizes[**s]).map(|(k, _)| k) {
                return free.swap_remove(k);
            }
            sizes.push(bytes);
            sizes.len() - 1
        };
        let bytes = |v: usize| shapes[v].iter().product::<usize>().max(1) * 4;
        slots[self.input] = take(bytes(self.input), &mut free, &mut sizes);
        for (i, op) in self.ops.iter().enumerate() {
            let y = output_of(op);
            slots[y] = take(bytes(y), &mut free, &mut sizes);
            for v in inputs_of(op) {
                if last[v] == i && slots[v] != usize::MAX && !free.contains(&slots[v]) {
                    free.push(slots[v]);
                }
            }
        }
        let buffers: Vec<wgpu::Buffer> = sizes
            .iter()
            .map(|&s| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: s as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                })
            })
            .collect();
        let [oc, oh, ow] = shapes[self.output];
        if rgba && (shape[0] != 3 || oc != 3) {
            return Err(format!("RGBA pictures need three channels in and out, not {} and {oc}", shape[0]));
        }
        let storage = |size: usize| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: size.max(4) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let rgba = rgba.then(|| (storage(shape[1] * shape[2] * 4), storage(oh * ow * 4)));
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: if rgba.is_some() { (oh * ow * 4) as u64 } else { bytes(self.output) as u64 },
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        // Programs.
        let buf = |v: usize| &buffers[slots[v]];
        let mut steps = vec![];
        if let Some((pix, _)) = &rgba {
            let n = shape[1] * shape[2];
            let bind = self.bind(RGBA_IN, &[n as u32, 0, 0, 0], &[(1, pix), (3, buf(self.input))]);
            steps.push(Step { pipeline: RGBA_IN, bind, groups: spread(n) });
        }
        for op in &self.ops {
            match op {
                Op::Conv { x, y, w, b, slope, cin, cout, k, pads, group, act } => {
                    let [_, h, wd] = shapes[*x];
                    let [_, oh, ow] = shapes[*y];
                    let (code, lo, hi) = act.code();
                    let cout4 = cout.div_ceil(4);
                    let p: [u32; 16] = [
                        *cin as u32, *cout as u32, h as u32, wd as u32,
                        oh as u32, ow as u32, k[0] as u32, k[1] as u32,
                        pads[0] as u32, pads[1] as u32, (cin / group) as u32, (cout / group) as u32,
                        code, lo.to_bits(), hi.to_bits(), cout4 as u32,
                    ];
                    let slope = slope.as_ref().unwrap_or(&self.dummy);
                    // 3x3 and 1x1 filters without groups take the fast program.
                    let tiled = match k {
                        [3, 3] => Some(CONV3),
                        [1, 1] => Some(CONV1),
                        _ => None,
                    };
                    let (pipeline, groups) = if let Some(t) = tiled.filter(|_| *group == 1 && self.fast_conv) {
                        (t, [ow.div_ceil(16) as u32, oh.div_ceil(32) as u32, cout4.div_ceil(4) as u32])
                    } else {
                        (CONV, [ow.div_ceil(8) as u32, oh.div_ceil(8) as u32, cout4 as u32])
                    };
                    let bind = self.bind(pipeline, &p, &[(1, buf(*x)), (2, w), (3, b), (4, slope), (5, buf(*y))]);
                    steps.push(Step { pipeline, bind, groups });
                }
                Op::Act { x, y, act, slope } => {
                    let [c, h, w] = shapes[*y];
                    let (code, lo, hi) = act.code();
                    let p = misc_params(c * h * w, [c, h, w], 0, 0, code, 0, lo, hi);
                    let bind = self.bind(ACT, &p, &[(1, buf(*x)), (3, buf(*y)), (4, slope.as_ref().unwrap_or(&self.dummy))]);
                    steps.push(Step { pipeline: ACT, bind, groups: spread(c * h * w) });
                }
                Op::DepthToSpace { x, y, b, dcr } => {
                    let [c, h, w] = shapes[*y];
                    let p = misc_params(c * h * w, [c, h, w], *b, 0, 0, u32::from(*dcr), 0.0, 0.0);
                    let bind = self.bind(D2S, &p, &[(1, buf(*x)), (3, buf(*y))]);
                    steps.push(Step { pipeline: D2S, bind, groups: spread(c * h * w) });
                }
                Op::Resize { x, y, s } => {
                    let [c, h, w] = shapes[*y];
                    let p = misc_params(c * h * w, [c, h, w], *s, 0, 0, 0, 0.0, 0.0);
                    let bind = self.bind(RESIZE, &p, &[(1, buf(*x)), (3, buf(*y))]);
                    steps.push(Step { pipeline: RESIZE, bind, groups: spread(c * h * w) });
                }
                Op::Add { a, b, y } => {
                    let [c, h, w] = shapes[*y];
                    let p = misc_params(c * h * w, [c, h, w], 0, 0, 0, 0, 0.0, 0.0);
                    let bind = self.bind(ADD, &p, &[(1, buf(*a)), (2, buf(*b)), (3, buf(*y))]);
                    steps.push(Step { pipeline: ADD, bind, groups: spread(c * h * w) });
                }
                Op::Concat { xs, y } => {
                    let mut off = 0;
                    for &x in xs {
                        let [c, h, w] = shapes[x];
                        let p = misc_params(c * h * w, [c, h, w], 0, off, 0, 0, 0.0, 0.0);
                        let bind = self.bind(COPY, &p, &[(1, buf(x)), (3, buf(*y))]);
                        steps.push(Step { pipeline: COPY, bind, groups: spread(c * h * w) });
                        off += c * h * w;
                    }
                }
            }
        }
        if let Some((_, pix)) = &rgba {
            let n = oh * ow;
            let bind = self.bind(RGBA_OUT, &[n as u32, 0, 0, 0], &[(1, buf(self.output)), (3, pix)]);
            steps.push(Step { pipeline: RGBA_OUT, bind, groups: spread(n) });
        }
        Ok(Plan { shapes, steps, slots, buffers, staging, rgba })
    }

    fn bind(&self, pipeline: usize, params: &[u32], bufs: &[(u32, &wgpu::Buffer)]) -> wgpu::BindGroup {
        let uniform = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(params), usage: wgpu::BufferUsages::UNIFORM });
        let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }];
        entries.extend(bufs.iter().map(|(i, b)| wgpu::BindGroupEntry { binding: *i, resource: b.as_entire_binding() }));
        self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.pipelines[pipeline].get_bind_group_layout(0), entries: &entries })
    }
}

/// HOLO_INFER_TIMING=1 prints how long each program takes to build.
struct Timed(String, std::time::Instant);
impl Drop for Timed {
    fn drop(&mut self) {
        if std::env::var_os("HOLO_INFER_TIMING").is_some() {
            eprintln!("built {} in {:.0} ms", self.0, self.1.elapsed().as_secs_f64() * 1e3);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn misc_params(n: usize, [c, h, w]: [usize; 3], b: usize, off: usize, act: u32, mode: u32, lo: f32, hi: f32) -> [u32; 12] {
    [n as u32, c as u32, h as u32, w as u32, b as u32, off as u32, act, mode, lo.to_bits(), hi.to_bits(), 0, 0]
}

/// Workgroups of 256 for n numbers, over two dimensions when there are many.
fn spread(n: usize) -> [u32; 3] {
    let groups = n.div_ceil(256) as u32;
    let x = groups.min(65535);
    [x, groups.div_ceil(x.max(1)), 1]
}

fn dims4(d: &[i64], name: &str) -> Result<[usize; 4], String> {
    match d {
        [a, b, c, e] => Ok([*a as usize, *b as usize, *c as usize, *e as usize]),
        _ => Err(format!("{name}: filter weights of shape {d:?}")),
    }
}

/// An activation step, if `n` is one this engine joins onto a convolution.
fn activation(n: &Node, consts: &HashMap<String, Tensor>) -> Result<Option<Act>, String> {
    Ok(match n.op.as_str() {
        "Relu" => Some(Act::Relu),
        "PRelu" => Some(Act::PRelu),
        "Clip" => {
            let bound = |k: usize, attr: &str, default: f32| -> Result<f32, String> {
                match n.inputs.get(k).filter(|s| !s.is_empty()) {
                    Some(name) => consts.get(name).and_then(|t| t.data.first().copied()).ok_or(format!("{}: limits must be stored", n.name)),
                    None => Ok(n.float(attr).unwrap_or(default)),
                }
            };
            Some(Act::Clip(bound(1, "min", f32::MIN)?, bound(2, "max", f32::MAX)?))
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests;
